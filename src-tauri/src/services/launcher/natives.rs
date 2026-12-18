//! Natives 库解压逻辑
//!
//! 按 OS 与 ${arch} 选 natives jar 解压到版本目录供 java.library.path，校验缓存后复用

use crate::errors::LauncherError;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// 解压 natives 并返回目录
///
/// 锁必须异步获取：`file_lock::acquire` 是 `thread::sleep` 轮询，放在 async fn 里
/// 会把一个 tokio worker 原地睡满整个超时（另一个实例正在解压时最坏 30 秒），
/// 期间所有其他 command 一起卡住
pub async fn extract_natives(
    version_json: &serde_json::Value,
    game_dir: &Path,
    natives_dir: &Path,
    libraries_base_dir: &Path,
    current_os: &str,
    window: &tauri::Window,
) -> Result<PathBuf, LauncherError> {
    // 同一实例多开时只能有一个进程在解压，否则第二个进程会读到写了一半的文件。
    // 锁不能放在实例目录里：Windows 上目录内有打开的文件就重命名不了，
    // 会挡住删除/重命名实例，所以统一放到游戏目录的锁目录
    let lock_path = crate::services::instance::lock_dir(game_dir).join("natives.lock");
    let _natives_lock =
        crate::utils::file_lock::acquire_async(&lock_path, std::time::Duration::from_secs(30))
            .await?;

    let version_json = version_json.clone();
    let natives_dir = natives_dir.to_path_buf();
    let libraries_base_dir = libraries_base_dir.to_path_buf();
    let current_os = current_os.to_string();
    let window = window.clone();

    tokio::task::spawn_blocking(move || {
        let emit = |event: &str, msg: String| {
            let _ = tauri::Emitter::emit(&window, event, msg);
        };
        extract_natives_sync(
            &version_json,
            &natives_dir,
            &libraries_base_dir,
            &current_os,
            &emit,
        )
    })
    .await
    .map_err(|e| LauncherError::Custom(format!("Natives 解压任务异常终止: {}", e)))?
}

/// 同步解压实现，调用方负责加锁并放进阻塞线程池
fn extract_natives_sync(
    version_json: &serde_json::Value,
    natives_dir: &Path,
    libraries_base_dir: &Path,
    current_os: &str,
    emit: &impl Fn(&str, String),
) -> Result<PathBuf, LauncherError> {
    let natives_dir = natives_dir.to_owned();
    emit(
        "log-debug",
        format!("Natives目录: {}", natives_dir.display()),
    );

    let mut jobs = Vec::new();
    let mut signature = Vec::new();
    for lib in version_json["libraries"].as_array().into_iter().flatten() {
        if lib.get("natives").is_none() {
            continue;
        }
        let profile = serde_json::json!({"libraries":[lib]});
        for file in crate::utils::library::resolve_library_files(&profile)
            .into_iter()
            .filter(|file| file.is_native)
        {
            if !crate::utils::file_utils::is_safe_relative_path(&file.relative_path) {
                return Err(LauncherError::Custom("原生库路径无效".into()));
            }
            let path = libraries_base_dir.join(file.relative_path);
            let meta = fs::metadata(&path)?;
            signature.push((path.clone(), meta.len(), meta.modified()?, lib));
            jobs.push((path, lib));
        }
    }
    let extracted = jobs.len();
    if jobs.is_empty() {
        fs::create_dir_all(&natives_dir)?;
        return Ok(natives_dir);
    }
    let fingerprint =
        crate::utils::file_utils::sha1_hex(&serde_json::to_vec(&(current_os, signature))?);
    let marker = natives_dir.join(".ar1s-natives.json");
    if let Ok(bytes) = fs::read(&marker)
        && let Ok((key, files)) =
            serde_json::from_slice::<(String, Vec<(String, u64, String)>)>(&bytes)
        && key == fingerprint
        && files.iter().all(|(name, size, hash)| {
            crate::utils::file_utils::is_safe_relative_path(name)
                && crate::utils::file_utils::verify_file(&natives_dir.join(name), Some(hash), *size)
                    .unwrap_or(false)
        })
    {
        return Ok(natives_dir);
    }
    // 全部解压成功后才替换旧目录，失败时保留上次可用的文件。
    let stage = tempfile::tempdir_in(
        natives_dir
            .parent()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?,
    )?;
    let fresh = stage.path().join("fresh");
    fs::create_dir(&fresh)?;
    for (path, lib) in jobs {
        extract_native_jar(&path, &fresh, lib)?;
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(&fresh)? {
        let entry = entry?;
        files.push((
            entry.file_name().to_string_lossy().into_owned(),
            entry.metadata()?.len(),
            crate::utils::file_utils::sha1_file(&entry.path())?,
        ));
    }
    fs::write(
        fresh.join(".ar1s-natives.json"),
        serde_json::to_vec(&(fingerprint, files))?,
    )?;
    let old = stage.path().join("old");
    if natives_dir.try_exists()? {
        fs::rename(&natives_dir, &old)?;
    }
    if let Err(error) = fs::rename(&fresh, &natives_dir) {
        if old.exists() && fs::rename(&old, &natives_dir).is_err() {
            let _ = stage.keep();
        }
        return Err(error.into());
    }

    // 逐库、逐条 emit 会在启动瞬间刷出上百个 IPC 事件；汇总成一条，
    // 排障需要的「解压了几个库 / 目录里有什么」都还在
    emit(
        "log-debug",
        format!(
            "Natives 解压完成：{} 个库 -> {}",
            extracted,
            natives_dir.display()
        ),
    );
    log_natives_dir_contents(&natives_dir, emit);

    Ok(natives_dir)
}

fn extract_native_jar(
    lib_path: &Path,
    natives_dir: &Path,
    lib: &serde_json::Value,
) -> Result<(), LauncherError> {
    let file = fs::File::open(lib_path)?;
    let mut archive = zip::ZipArchive::new(file)?;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let entry_name = file.name()?.to_string();

        if should_exclude_entry(&entry_name, lib) {
            continue;
        }

        if entry_name.ends_with('/') {
            continue;
        }

        // 取出最后一段文件名，避免嵌套目录
        let file_stem = Path::new(&entry_name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&entry_name);

        let outpath = natives_dir.join(file_stem);

        if let Some(p) = outpath.parent()
            && !p.exists()
        {
            fs::create_dir_all(p)?;
        }

        let mut outfile = fs::File::create(&outpath)?;
        io::copy(&mut file, &mut outfile)?;
    }

    Ok(())
}

fn should_exclude_entry(entry_name: &str, lib: &serde_json::Value) -> bool {
    let Some(extract_rules) = lib.get("extract") else {
        return false;
    };

    let Some(exclude) = extract_rules.get("exclude").and_then(|e| e.as_array()) else {
        return false;
    };

    exclude
        .iter()
        .any(|v| entry_name.starts_with(v.as_str().unwrap_or("")))
}

fn log_natives_dir_contents(natives_dir: &Path, emit: &impl Fn(&str, String)) {
    if !natives_dir.exists() {
        return;
    }

    if let Ok(entries) = fs::read_dir(natives_dir) {
        let names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();

        emit(
            "log-debug",
            format!("natives 目录内容: [{}]", names.join(", ")),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_native_retry_rebuilds_after_partial_failure() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let create_jar = |name: &str| {
            let mut z =
                zip::ZipWriter::new(fs::File::create(dir.join(format!("{name}.jar"))).unwrap());
            z.start_file(
                format!("{name}.dll"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            z.write_all(b"fixture").unwrap();
            z.finish().unwrap();
        };
        let os = crate::utils::minecraft::get_mc_os_name();
        let lib = |name: &str| {
            serde_json::json!({
                "natives":{(os):"natives-windows"},
                "downloads":{"classifiers":{"natives-windows":{"path":format!("{name}.jar")}}}
            })
        };
        let profile = serde_json::json!({"libraries":[lib("a"),lib("b")]});
        create_jar("a");
        fs::write(dir.join("b.jar"), b"bad").unwrap();
        let extract = || extract_natives_sync(&profile, &dir.join("natives"), dir, os, &|_, _| {});
        assert!(extract().is_err());
        create_jar("b");
        let natives = extract().unwrap();
        assert!(natives.join("a.dll").exists());
        fs::remove_file(natives.join("a.dll")).unwrap();
        assert!(extract().unwrap().join("a.dll").exists());
        assert!(
            natives.join("b.dll").exists(),
            "重试返回成功，但 b.dll 仍然缺失"
        );
    }

    #[test]
    fn review_native_without_classifier_path() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let os = crate::utils::minecraft::get_mc_os_name();
        let profile = serde_json::json!({"libraries":[{
            "name":"org.example:x:1",
            "natives":{(os):"platform"},
            "downloads":{"classifiers":{"platform":{"url":"https://example.invalid/x.jar"}}}
        }]});
        let file = crate::utils::library::resolve_library_files(&profile)
            .pop()
            .unwrap();
        let jar = dir.join(&file.relative_path);
        fs::create_dir_all(jar.parent().unwrap()).unwrap();
        let mut z = zip::ZipWriter::new(fs::File::create(&jar).unwrap());
        z.start_file("x.dll", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"fixture").unwrap();
        z.finish().unwrap();
        let res = extract_natives_sync(&profile, &dir.join("natives"), dir, os, &|_, _| {});
        assert!(
            res.is_ok(),
            "解析得到的文件 {:?} 已存在，解压却返回 {:?}",
            file.relative_path,
            res
        );
    }
}
