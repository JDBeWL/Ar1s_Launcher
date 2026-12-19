//! 创建原版或带加载器的实例，区分默认原版目录和独立命名的实例。

use super::acquire_instance_lock;
use crate::errors::LauncherError;
use crate::services::{
    config, download,
    loaders::{self, LoaderType},
};
use crate::utils::file_utils::{self, validate_new_instance_name};
use log::warn;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::Path;
use tauri::{Emitter, Window};

#[derive(Clone, Serialize)]
struct InstallProgress {
    progress: u8,
    message: String,
    indeterminate: bool,
}

/// 准备基础核心和实例文件，按需安装加载器。
///
/// 加载器实例不能与基础版本同名。加载器安装失败时清理新建实例目录，
/// 仅加载器依赖补齐失败时保留实例并记录警告，后续启动前仍需校验文件。
pub async fn create_instance(
    new_instance_name: String,
    base_version_id: String,
    loader: Option<LoaderType>,
    expected_game_dir: Option<&str>,
    window: &Window,
) -> Result<(), LauncherError> {
    validate_new_instance_name(&new_instance_name)?;
    if loader.is_some() && new_instance_name.eq_ignore_ascii_case(&base_version_id) {
        return Err(LauncherError::Custom("加载器实例不能与基础版本同名".into()));
    }

    let config = config::for_game_dir(expected_game_dir)?;
    let game_dir = std::path::PathBuf::from(&config.game_dir);
    let versions_dir = game_dir.join("versions");
    file_utils::validate_java_root(&game_dir)?;
    let _instance_lock = acquire_instance_lock(&game_dir).await?;
    let vanilla_default = loader.is_none() && new_instance_name == base_version_id;
    let source_dir = if vanilla_default {
        file_utils::version_dir(&versions_dir, &base_version_id)?
    } else {
        crate::utils::minecraft::core_dir(&game_dir, &base_version_id)?
    };
    let dest_dir = file_utils::instance_dir(&versions_dir, &new_instance_name)?;

    let send_progress = |progress: u8, message: &str, indeterminate: bool| {
        let _ = window.emit(
            "instance-install-progress",
            InstallProgress {
                progress,
                message: message.to_string(),
                indeterminate,
            },
        );
    };

    super::recover_interrupted(&game_dir, &dest_dir, &new_instance_name).await?;
    if dest_dir.try_exists()?
        && !(loader.is_none()
            && source_dir == dest_dir
            && retryable_core(&dest_dir, &base_version_id)?)
    {
        return Err(LauncherError::localized(
            "instance_exists",
            format!("实例 '{}' 已存在", new_instance_name),
            vec![new_instance_name.clone()],
        ));
    }

    send_progress(5, "检查基础版本...", false);

    // 先核实版本 JSON 和客户端 JAR，完整的原版库与资源由创建后的校验流程补齐。
    send_progress(10, "准备基础版本核心...", true);
    if vanilla_default {
        download::ensure_version_core(
            &game_dir,
            base_version_id.clone(),
            config.download_mirror.clone(),
            window,
            Default::default(),
        )
        .await?;
    } else {
        download::ensure_shared_core(
            &game_dir,
            &base_version_id,
            config.download_mirror.as_deref(),
            window,
            Default::default(),
        )
        .await?;
        fs::create_dir_all(&versions_dir)?;
    }

    if !source_dir.exists() {
        return Err(LauncherError::Custom(format!(
            "基础版本 '{}' 准备后仍未找到",
            base_version_id
        )));
    }

    send_progress(30, "准备实例文件...", false);
    let dest = dest_dir.clone();
    let name = new_instance_name.clone();
    let vanilla = loader.is_none();
    let base = base_version_id.clone();
    tokio::task::spawn_blocking(move || {
        prepare_instance_files(&source_dir, &dest, &base, &name, vanilla)
    })
    .await
    .map_err(|e| LauncherError::Custom(format!("准备实例文件失败: {}", e)))??;

    if let Some(ref loader_type) = loader {
        let new_json_path = dest_dir.join(format!("{}.json", new_instance_name));
        send_progress(60, &format!("安装 {} 加载器...", loader_type.name()), true);

        if let Err(e) = loaders::install_shared(
            Some(loader_type),
            &game_dir,
            &new_instance_name,
            &base_version_id,
            None,
        )
        .await
        {
            cleanup_new_directory(&dest_dir);
            return Err(e);
        }

        // Fabric 和 Quilt 的安装步骤提供版本描述，仍需单独获取其中声明的依赖库。
        send_progress(65, "补全加载器文件...", true);
        match fs::read_to_string(&new_json_path)
            .ok()
            .and_then(|content| serde_json::from_str::<Value>(&content).ok())
        {
            Some(json) => {
                if let Err(e) = download::ensure_declared_libraries(
                    &game_dir,
                    &json,
                    window,
                    Default::default(),
                )
                .await
                {
                    warn!("加载器库文件没补全，首次启动前可能需要「修复实例」: {}", e);
                }
            }
            None => warn!("读不到实例 JSON，跳过加载器库补全"),
        }
    }

    if !vanilla_default && let Err(e) = super::save_profile_backup(&dest_dir, &new_instance_name) {
        warn!("无法保存实例版本配置备份：{e}");
    }
    send_progress(100, "实例创建完成！", false);

    if let Ok(game_dir_str) = config::get_game_dir() {
        let _ = window.emit("game-dir-changed", &game_dir_str);
    }

    Ok(())
}

/// 仅重试原版核心残留。只有 JAR 时，下载层还会核对官方哈希，拒绝覆盖未知文件。
pub(super) fn retryable_core(dir: &Path, id: &str) -> Result<bool, LauncherError> {
    if !dir.symlink_metadata()?.is_dir() {
        return Ok(false);
    }
    let profile = dir.join(format!("{id}.json"));
    let mut has_profile = false;
    let mut has_jar = false;
    let jar = dir.join(format!("{id}.jar"));
    let partial = download::part_path(&jar);
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            return Ok(false);
        }
        let path = entry.path();
        if path == profile {
            has_profile = true;
        } else if path == jar {
            has_jar = true;
        } else if path != partial && path != jar.with_extension("part") {
            return Ok(false);
        }
    }
    if !has_profile {
        return Ok(true);
    }
    if has_jar {
        return Ok(false);
    }
    let Ok(json) = serde_json::from_slice::<Value>(&fs::read(profile)?) else {
        return Ok(false);
    };
    Ok(json["id"].as_str() == Some(id)
        && json.get("inheritsFrom").is_none()
        && json["downloads"]["client"]["url"].is_string())
}

fn cleanup_new_directory(dir: &Path) {
    if let Err(error) = fs::remove_dir_all(dir) {
        warn!("清理新建实例目录 {} 失败: {}", dir.display(), error);
    }
}

fn prepare_instance_files(
    source: &Path,
    dest: &Path,
    base: &str,
    name: &str,
    vanilla: bool,
) -> Result<(), LauncherError> {
    // 默认原版实例已经由核心下载创建，不能复制到自身或在失败时清理它。
    if source == dest {
        return Ok(());
    }
    fs::create_dir(dest)?;
    let result = write_instance_files(source, dest, base, name, vanilla);
    if result.is_err() {
        cleanup_new_directory(dest);
    }
    result
}

fn write_instance_files(
    source: &Path,
    dest: &Path,
    base: &str,
    name: &str,
    vanilla: bool,
) -> Result<(), LauncherError> {
    // 基础版本本身也可能被玩家使用，只取原版核心。加载器自带 profile 并继承基础版本。
    if vanilla {
        let mut json: Value =
            serde_json::from_slice(&fs::read(source.join(format!("{base}.json")))?)?;
        let object = json
            .as_object_mut()
            .ok_or_else(|| LauncherError::Custom("基础版本 JSON 格式无效".into()))?;
        object.insert("id".into(), Value::String(name.to_owned()));
        object.remove("lastPlayed");
        fs::copy(
            source.join(format!("{base}.jar")),
            dest.join(format!("{name}.jar")),
        )?;
        fs::write(
            dest.join(format!("{name}.json")),
            serde_json::to_vec_pretty(&json)?,
        )?;
    }
    let metadata = serde_json::json!({ "minecraft": base });
    fs::write(
        dest.join("instance.json"),
        serde_json::to_vec_pretty(&metadata)?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_vanilla_keeps_core_and_custom_instance_only_copies_core() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("1.20.1");
        fs::create_dir_all(base.join("saves/world")).unwrap();
        fs::create_dir_all(base.join("mods")).unwrap();
        fs::write(base.join("mods/old.jar"), b"mod").unwrap();
        fs::write(base.join("saves/world/level.dat"), b"world").unwrap();
        fs::write(base.join("instance-settings.json"), "{}").unwrap();
        let json = r#"{"id":"1.20.1","lastPlayed":123,"mainClass":"Main"}"#;
        fs::write(base.join("1.20.1.json"), json).unwrap();
        fs::write(base.join("1.20.1.jar"), b"client").unwrap();
        prepare_instance_files(&base, &base, "1.20.1", "1.20.1", true).unwrap();
        assert_eq!(fs::read_to_string(base.join("1.20.1.json")).unwrap(), json);
        assert_eq!(fs::read(base.join("1.20.1.jar")).unwrap(), b"client");

        let dest = root.path().join("Sky");
        prepare_instance_files(&base, &dest, "1.20.1", "Sky", true).unwrap();
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 3);
        assert_eq!(fs::read(dest.join("Sky.jar")).unwrap(), b"client");
        let info = super::super::scan::get_instances_sync(root.path(), true)
            .unwrap()
            .into_iter()
            .find(|i| i.name == "Sky")
            .unwrap();
        assert_eq!(info.version, "Sky");
        assert_eq!(info.game_version.as_deref(), Some("1.20.1"));
        assert!(info.last_played.is_none());
        assert!(prepare_instance_files(&base, &dest, "1.20.1", "Sky", true).is_err());
        assert!(dest.join("Sky.json").exists());
    }

    #[test]
    fn retries_only_empty_or_incomplete_vanilla_core() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        assert!(retryable_core(dir, "1.20.1").unwrap());
        std::fs::write(dir.join("1.20.1.jar.part"), b"partial").unwrap();
        assert!(retryable_core(dir, "1.20.1").unwrap());
        let profile = dir.join("1.20.1.json");
        fs::write(&profile, r#"{"id":"other"}"#).unwrap();
        assert!(!retryable_core(dir, "1.20.1").unwrap());
        fs::write(
            &profile,
            r#"{"id":"1.20.1","downloads":{"client":{"url":"client"}}}"#,
        )
        .unwrap();
        assert!(retryable_core(dir, "1.20.1").unwrap());
        fs::write(dir.join("1.20.1.jar"), b"complete").unwrap();
        assert!(!retryable_core(dir, "1.20.1").unwrap());
        fs::remove_file(dir.join("1.20.1.jar")).unwrap();
        fs::create_dir(dir.join("saves")).unwrap();
        assert!(!retryable_core(dir, "1.20.1").unwrap());
        assert!(profile.exists());
        assert!(dir.join("saves").is_dir());
    }

    #[test]
    fn failed_copy_only_cleans_the_new_folder() {
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().join("Sky");
        let source = root.path().join("base");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("base.json"), "{}").unwrap();
        assert!(prepare_instance_files(&source, &dest, "base", "Sky", true).is_err());
        assert!(!dest.exists());
        assert!(source.join("base.json").exists());
    }
}
