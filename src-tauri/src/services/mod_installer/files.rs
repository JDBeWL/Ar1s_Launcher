//! 下载只写独立暂存目录，所有文件校验通过后才在实例锁内提交。

use super::{ModContext, run_bounded};
use crate::errors::LauncherError;
use crate::models::{
    DownloadJob,
    modpack::{ModrinthFile, ModrinthModpackVersion},
};
use crate::services::{download, instance};
use crate::utils::{disk_space, file_utils, verify_cache};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::Duration;

pub(super) fn validate_jar_name(name: &str) -> Result<(), LauncherError> {
    file_utils::validate_file_name_or_error(name)?;
    if !name.ends_with(".jar") {
        return Err(LauncherError::Custom(format!("模组文件不是 jar: {name}")));
    }
    Ok(())
}

pub(super) fn primary_file(version: &ModrinthModpackVersion) -> Option<&ModrinthFile> {
    version
        .files
        .iter()
        .find(|file| file.primary)
        .or_else(|| version.files.first())
}

pub(super) fn version_job(
    version: &ModrinthModpackVersion,
    target: &Path,
) -> Result<(String, DownloadJob), LauncherError> {
    let file = primary_file(version).ok_or_else(|| {
        LauncherError::Custom(format!("版本 {} 没有可下载的文件", version.version_number))
    })?;
    validate_jar_name(&file.filename)?;
    let hash = file.hashes.sha1.trim();
    Ok((
        file.filename.clone(),
        DownloadJob {
            url: file.url.clone(),
            fallback_urls: Vec::new(),
            path: target.join(&file.filename),
            size: file.size,
            hash: (!hash.is_empty()).then(|| hash.to_owned()),
        },
    ))
}

pub(super) fn staging_dir(game_dir: &Path) -> Result<tempfile::TempDir, LauncherError> {
    let parent = game_dir.join("temp");
    fs::create_dir_all(&parent)?;
    Ok(tempfile::Builder::new()
        .prefix("mod-staging-")
        .tempdir_in(parent)?)
}

pub(super) fn file_conflict(path: &Path) -> LauncherError {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    LauncherError::localized(
        "mod_file_conflict",
        format!("已有同名或已禁用的模组文件，请先检查 {name}"),
        vec![name],
    )
}

/// 安装不覆盖不同内容的文件，也不旁路用户的禁用设置。更新另走备份与替换流程。
fn missing_jobs(jobs: &[DownloadJob], staging: &Path) -> Result<Vec<DownloadJob>, LauncherError> {
    let mut names = HashSet::new();
    let mut missing = Vec::new();
    for job in jobs {
        let name = job
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| file_conflict(&job.path))?;
        if !names.insert(name.to_lowercase()) {
            return Err(file_conflict(&job.path));
        }
        let disabled = job.path.with_file_name(format!("{name}.disabled"));
        if disabled.try_exists()? {
            return Err(file_conflict(&disabled));
        }
        if job.path.try_exists()? {
            if job.path.is_file()
                && job.hash.is_some()
                && file_utils::verify_file(&job.path, job.hash.as_deref(), job.size)?
            {
                continue;
            }
            return Err(file_conflict(&job.path));
        }
        missing.push(DownloadJob {
            path: staging.join(name),
            ..job.clone()
        });
    }
    Ok(missing)
}

pub(super) async fn install(
    context: &ModContext,
    instance_name: &str,
    jobs: Vec<DownloadJob>,
) -> Result<HashSet<String>, LauncherError> {
    let staging = staging_dir(&context.game_dir)?;
    let (jobs, staging, mut missing) = tokio::task::spawn_blocking(move || {
        let missing = missing_jobs(&jobs, staging.path())?;
        disk_space::ensure_space_for_download(staging.path(), &missing)?;
        Ok::<_, LauncherError>((jobs, staging, missing))
    })
    .await??;

    // 先发大文件，减少最后只剩一个大文件时的空闲连接。
    missing.sort_by_key(|job| std::cmp::Reverse(job.size));
    run_bounded(missing, context.concurrency, download_mod_file).await?;

    let lock = instance::acquire_instance_lock(&context.game_dir).await?;
    context.check_target(instance_name)?;
    let mods_dir = context.mods_dir.clone();
    tokio::task::spawn_blocking(move || {
        let _lock = lock;
        let pending = missing_jobs(&jobs, staging.path())?;
        commit(&mods_dir, &pending)?;
        Ok(pending
            .iter()
            .filter_map(|job| job.path.file_name()?.to_str().map(str::to_owned))
            .collect())
    })
    .await?
}

pub(super) fn publish(staged: &Path, target: &Path) -> std::io::Result<()> {
    tempfile::TempPath::try_from_path(staged)?
        .persist_noclobber(target)
        .map_err(|err| err.error)
}

fn commit(mods_dir: &Path, pending: &[DownloadJob]) -> Result<(), LauncherError> {
    fs::create_dir_all(mods_dir)?;
    let mut added: Vec<PathBuf> = Vec::new();
    for job in pending {
        let target = mods_dir.join(job.path.file_name().expect("validated jar name"));
        if let Err(error) = publish(&job.path, &target) {
            for path in added.iter().rev() {
                if let Err(rollback) = fs::remove_file(path) {
                    log::error!("无法回滚模组 {}: {rollback}", path.display());
                }
            }
            return Err(LauncherError::Custom(format!(
                "安装 {} 失败: {error}",
                target.display()
            )));
        }
        if let Some(hash) = job.hash.as_deref()
            && let Ok(meta) = fs::metadata(&target)
        {
            verify_cache::remember(&target, &meta, Some(hash), Some(hash));
        }
        added.push(target);
    }
    Ok(())
}

fn retryable(error: &LauncherError) -> bool {
    let LauncherError::Http(error) = error else {
        return false;
    };
    error.is_timeout()
        || error.is_connect()
        || error.is_body()
        || error.status().is_some_and(|status| {
            status.is_server_error()
                || status == reqwest::StatusCode::TOO_MANY_REQUESTS
                || status == reqwest::StatusCode::REQUEST_TIMEOUT
        })
}

pub(super) async fn download_mod_file(job: DownloadJob) -> Result<(), LauncherError> {
    let http = download::get_http_client();
    let state = Arc::new(AtomicBool::new(true));
    let cancel = Arc::new(AtomicBool::new(false));
    let downloaded = Arc::new(AtomicU64::new(0));
    let since_last = Arc::new(AtomicU64::new(0));
    let mut attempt = 0;
    loop {
        match download::download_file(
            &http,
            &job,
            job.url_for_attempt(attempt),
            &state,
            &cancel,
            &downloaded,
            &since_last,
        )
        .await
        {
            Err(error) if attempt < 2 && retryable(&error) => {
                log::warn!("模组下载失败，将重试 {}: {error}", job.path.display());
                tokio::time::sleep(Duration::from_millis(500 << attempt)).await;
                attempt += 1;
            }
            Ok(()) if job.hash.is_none() => {
                // 部分 CurseForge 条目没有 SHA-1，至少确认拿到可读的 JAR。
                return tokio::task::spawn_blocking(move || {
                    zip::ZipArchive::new(fs::File::open(job.path)?)?;
                    Ok(())
                })
                .await?;
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    fn job(dir: &Path, name: &str) -> DownloadJob {
        DownloadJob::new(
            "".into(),
            vec![],
            dir.join(name),
            3,
            Some(file_utils::sha1_hex(b"jar")),
        )
    }

    #[test]
    fn skips_verified_files_and_refuses_name_or_disabled_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let staging = staging_dir(dir.path()).unwrap();
        let jobs = [job(dir.path(), "a.jar"), job(dir.path(), "b.jar")];
        fs::write(&jobs[0].path, b"jar").unwrap();
        let missing = missing_jobs(&jobs, staging.path()).unwrap();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].path, staging.path().join("b.jar"));
        fs::write(dir.path().join("b.jar.disabled"), b"jar").unwrap();
        assert!(missing_jobs(&jobs, staging.path()).is_err());
        assert!(
            missing_jobs(&[jobs[0].clone(), job(dir.path(), "A.jar")], staging.path()).is_err()
        );
        fs::write(&jobs[0].path, b"other").unwrap();
        assert!(missing_jobs(&jobs[..1], staging.path()).is_err());
        assert_eq!(fs::read(&jobs[0].path).unwrap(), b"other");
        assert!(validate_jar_name("bad.exe").is_err());
        assert!(validate_jar_name("../outside.jar").is_err());
    }

    #[test]
    fn late_collision_rolls_back_only_new_files() {
        let dir = tempfile::tempdir().unwrap();
        let staging = staging_dir(dir.path()).unwrap();
        let mods = dir.path().join("mods");
        let jobs = [job(staging.path(), "a.jar"), job(staging.path(), "b.jar")];
        for job in &jobs {
            fs::write(&job.path, b"jar").unwrap();
        }
        fs::create_dir(&mods).unwrap();
        fs::write(mods.join("b.jar"), b"local").unwrap();
        assert!(commit(&mods, &jobs).is_err());
        assert!(!mods.join("a.jar").exists());
        assert_eq!(fs::read(mods.join("b.jar")).unwrap(), b"local");
    }

    #[tokio::test]
    async fn retries_transient_http_failure_and_commits_verified_file() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mod.jar", server.local_addr().unwrap());
        let responses = tokio::spawn(async move {
            for status in ["503 Service Unavailable", "200 OK"] {
                let (stream, _) = server.accept().await.unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                while reader.read_line(&mut line).await.unwrap() > 0 && !line.trim().is_empty() {
                    line.clear();
                }
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: 3\r\nConnection: close\r\n\r\njar"
                );
                reader
                    .get_mut()
                    .write_all(response.as_bytes())
                    .await
                    .unwrap();
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let staging = staging_dir(dir.path()).unwrap();
        let mods = dir.path().join("mods");
        let mut task = job(staging.path(), "mod.jar");
        task.url = url;
        tokio::time::timeout(Duration::from_secs(5), download_mod_file(task.clone()))
            .await
            .unwrap()
            .unwrap();
        responses.await.unwrap();
        assert!(!mods.exists());
        commit(&mods, &[task]).unwrap();
        assert_eq!(fs::read(mods.join("mod.jar")).unwrap(), b"jar");
    }

    #[tokio::test]
    async fn failure_does_not_wait_for_a_stalled_earlier_task() {
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            run_bounded(vec![0, 1, 2], 2, |index| async move {
                match index {
                    0 => std::future::pending::<Result<(), LauncherError>>().await,
                    1 => Err(LauncherError::Custom("failed".into())),
                    _ => panic!("should not queue more downloads"),
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(result.unwrap_err().to_string(), "failed");
    }
}
