//! 下载只写独立暂存目录，所有文件校验通过后才在实例锁内提交。

use super::{ModContext, run_bounded};
use crate::errors::LauncherError;
use crate::models::{
    DownloadJob,
    modpack::{ModrinthFile, ModrinthModpackVersion},
};
use crate::services::{download, instance};
use crate::utils::{disk_space, file_utils, verify_cache};
use std::collections::{HashMap, HashSet};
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

/// 依赖可能已被改名。只对同大小的已启用 JAR 校验内容，避免每次安装都读完整个模组目录。
#[derive(Default)]
pub(super) struct EnabledMods {
    by_size: HashMap<u64, Vec<PathBuf>>,
}

impl EnabledMods {
    pub(super) fn scan(dir: &Path) -> Self {
        let mut mods = Self::default();
        let Ok(entries) = fs::read_dir(dir) else {
            return mods;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "jar")
                && let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                mods.by_size.entry(meta.len()).or_default().push(path);
            }
        }
        mods
    }

    pub(super) fn contains(&self, size: u64, sha1: &str) -> bool {
        self.by_size.get(&size).is_some_and(|paths| {
            paths
                .iter()
                .any(|path| file_utils::verify_file(path, Some(sha1), size).unwrap_or(false))
        })
    }
}

/// 安装不覆盖不同内容的文件，也不旁路用户的禁用设置。更新另走备份与替换流程。
fn missing_jobs(jobs: &[DownloadJob], staging: &Path) -> Result<Vec<DownloadJob>, LauncherError> {
    let mut names = HashSet::new();
    let mut missing = Vec::new();
    let mut local = None;
    for (index, job) in jobs.iter().enumerate() {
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
        let staged = staging.join(name);
        // 首项是用户选择的主模组。只复用依赖，保留主模组原有的冲突提示。
        // 下载前与提交时各建一次索引，防止下载期间被删除或禁用的依赖仍被复用。
        if index > 0
            && let Some(hash) = job.hash.as_deref()
            && let Some(mods_dir) = job.path.parent()
        {
            let size = if job.size > 0 {
                job.size
            } else {
                staged.metadata().map(|meta| meta.len()).unwrap_or(0)
            };
            if size > 0
                && local
                    .get_or_insert_with(|| EnabledMods::scan(mods_dir))
                    .contains(size, hash)
            {
                continue;
            }
        }
        missing.push(DownloadJob {
            path: staged,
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
    let run = instance::lock_content(&context.game_dir, instance_name, &context.mods_dir).await?;
    context.check_target(instance_name)?;
    let mods_dir = context.mods_dir.clone();
    tokio::task::spawn_blocking(move || {
        let _locks = (lock, run);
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

fn mod_id_conflict(id: &str, first: &str, second: &str) -> LauncherError {
    LauncherError::localized(
        "mod_id_conflict",
        format!(
            "模组 {id} 同时出现在 {first} 和 {second} 中，已取消安装。请检查模组列表或使用检查更新。"
        ),
        vec![id.into(), first.into(), second.into()],
    )
}

/// 在实例锁内、发布第一个文件前同时检查本批次和本地（含禁用）的模组。
fn check_mod_ids(mods_dir: &Path, pending: &[DownloadJob]) -> Result<(), LauncherError> {
    let mut incoming = HashMap::new();
    for job in pending {
        let name = job.path.file_name().unwrap_or_default().to_string_lossy();
        for id in instance::read_mod_metadata(&job.path).ids {
            if let Some(previous) = incoming.insert(id.clone(), name.clone())
                && previous != name
            {
                return Err(mod_id_conflict(&id, &previous, &name));
            }
        }
    }
    if !incoming.is_empty() {
        for (path, name) in super::list_local_mods(mods_dir)? {
            for id in instance::read_mod_metadata(&path).ids {
                if let Some(new_name) = incoming.get(&id) {
                    return Err(mod_id_conflict(&id, &name, new_name));
                }
            }
        }
    }
    Ok(())
}

/// 提交前统一检查模组 ID。中途发生文件冲突时仅回滚本次已发布的文件，保留原有内容。
fn commit(mods_dir: &Path, pending: &[DownloadJob]) -> Result<(), LauncherError> {
    check_mod_ids(mods_dir, pending)?;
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

    fn write_jar(path: &Path, id: &str, version: &str) {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        let manifest = serde_json::json!({"id": id, "name": "Sample", "version": version});
        zip.write_all(manifest.to_string().as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn skips_verified_files_and_refuses_name_or_disabled_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let staging = staging_dir(dir.path()).unwrap();
        let mut jobs = [job(dir.path(), "a.jar"), job(dir.path(), "b.jar")];
        jobs[1].hash = Some(file_utils::sha1_hex(b"zip"));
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
    fn renamed_dependency_is_reused_only_while_enabled_and_verified() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        fs::create_dir(&mods).unwrap();
        let staging = staging_dir(dir.path()).unwrap();
        let local = mods.join("My API.jar");
        let disabled = mods.join("My API.jar.disabled");
        write_jar(&local, "api", "1");
        let original = fs::read(&local).unwrap();
        let mut dependency = job(&mods, "api-1.jar");
        dependency.size = original.len() as u64;
        dependency.hash = Some(file_utils::sha1_hex(&original));
        let mut jobs = [job(&mods, "main.jar"), dependency];
        let missing = missing_jobs(&jobs, staging.path()).unwrap();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].path, staging.path().join("main.jar"));
        write_jar(&missing[0].path, "main", "1");

        // 即使改名后的文件大小相同，也必须匹配 SHA-1。
        jobs[1].hash = Some(file_utils::sha1_hex(b"other"));
        assert_eq!(missing_jobs(&jobs, staging.path()).unwrap().len(), 2);
        jobs[1].hash = Some(file_utils::sha1_hex(&original));
        fs::rename(&local, &disabled).unwrap();
        let pending = missing_jobs(&jobs, staging.path()).unwrap();
        assert_eq!(pending.len(), 2);
        fs::write(&pending[1].path, &original).unwrap();
        assert_eq!(
            commit(&mods, &pending).unwrap_err().code(),
            "mod_id_conflict"
        );
        assert!(!mods.join("main.jar").exists());

        fs::rename(&disabled, &local).unwrap();
        let pending = missing_jobs(&jobs, staging.path()).unwrap();
        commit(&mods, &pending).unwrap();
        assert!(mods.join("main.jar").is_file());
        assert!(!mods.join("api-1.jar").exists());
        assert_eq!(fs::read(&local).unwrap(), original);
    }

    #[test]
    fn multiline_fabric_manifest_cannot_bypass_id_check() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let staging = staging_dir(dir.path()).unwrap();
        let renamed = dir.path().join("My Mod.jar");
        let mut zip = zip::ZipWriter::new(fs::File::create(&renamed).unwrap());
        zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(
            br#"{"id":"sample","description":"Line one
Line two"}"#,
        )
        .unwrap();
        drop(zip.finish().unwrap());
        let new = job(staging.path(), "sample-2.jar");
        write_jar(&new.path, "sample", "2");
        assert_eq!(
            commit(dir.path(), &[new]).unwrap_err().code(),
            "mod_id_conflict"
        );
        assert!(!dir.path().join("sample-2.jar").exists());
    }

    #[test]
    fn refuses_duplicate_ids_before_publishing_any_mod() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        fs::create_dir(&mods).unwrap();
        let staging = staging_dir(dir.path()).unwrap();
        let first = job(staging.path(), "dependency.jar");
        let second = job(staging.path(), "sample-2.jar");
        write_jar(&first.path, "dependency", "1");
        write_jar(&second.path, "sample", "2");
        let old = mods.join("renamed.jar");
        write_jar(&old, "sample", "1");
        let original = fs::read(&old).unwrap();
        let jobs = [first, second];
        for path in [&old, &mods.join("renamed.jar.disabled")] {
            if *path != old {
                fs::rename(&old, path).unwrap();
            }
            assert_eq!(commit(&mods, &jobs).unwrap_err().code(), "mod_id_conflict");
            assert_eq!(fs::read(path).unwrap(), original);
            assert_eq!(fs::read_dir(&mods).unwrap().count(), 1);
        }
        let other = dir.path().join("other");
        let third = job(staging.path(), "duplicate.jar");
        write_jar(&third.path, "sample", "3");
        assert_eq!(
            commit(&other, &[jobs[1].clone(), third])
                .unwrap_err()
                .code(),
            "mod_id_conflict"
        );
        // 展示名相同但 ID 不同可以共存。
        commit(&other, &jobs).unwrap();
        assert_eq!(fs::read_dir(other).unwrap().count(), 2);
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
