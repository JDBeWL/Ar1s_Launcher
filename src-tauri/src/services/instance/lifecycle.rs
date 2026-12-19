//! 实例生命周期：删除、重命名、打开目录、启动

use super::scan::find_real_minecraft_version;
use super::{acquire_instance_lock, acquire_run_lock, get_dirs};
use crate::errors::LauncherError;
use crate::models::LaunchOptions;
use crate::services::{config, launcher};
use crate::utils::file_utils::{self, validate_new_instance_name};
use log::{info, warn};
use serde_json::Value;
use std::fs;
use std::path::Path;
use tauri::Window;

#[derive(serde::Serialize, Default)]
pub struct DeletionInfo {
    /// 由目录路径及其文件系统身份生成，删除时用于核对用户确认的目标。
    pub target: String,
    pub worlds: usize,
    pub backups: usize,
    pub bytes: u64,
}

/// 读取删除确认信息。调用方须将返回的 `target` 原样传给 `delete_instance`。
pub fn get_deletion_info(name: &str) -> Result<DeletionInfo, LauncherError> {
    let versions = Path::new(&config::reload_config_from_disk()?.game_dir).join("versions");
    deletion_info_in(&file_utils::instance_dir(&versions, name)?)
}

pub(crate) fn directory_target(dir: &Path) -> Result<String, LauncherError> {
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() {
        return Err(LauncherError::Custom("实例目录无效，请刷新列表".into()));
    }
    let path = dir.canonicalize()?;
    #[cfg(unix)]
    let identity = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(unix))]
    let identity = meta.created()?;
    Ok(file_utils::sha1_hex(
        format!("{path:?}:{identity:?}").as_bytes(),
    ))
}

/// 与删除范围保持一致。即使关闭隔离，也只统计实例目录里的本地存档和备份。
pub(super) fn deletion_info_in(dir: &Path) -> Result<DeletionInfo, LauncherError> {
    let mut info = DeletionInfo {
        target: directory_target(dir)?,
        ..Default::default()
    };
    let worlds = dir.join("saves");
    let backups = dir.join(".ar1s/save-backups");
    let mut pending = vec![dir.to_owned()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                info.bytes = info.bytes.saturating_add(entry.metadata()?.len());
                if folder.parent() == Some(&worlds) && entry.file_name() == "level.dat" {
                    info.worlds += 1;
                }
                if folder.parent() == Some(&backups)
                    && entry
                        .path()
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
                {
                    info.backups += 1;
                }
            }
        }
    }
    Ok(info)
}

/// 删除已确认的实例目录，包括目录内的存档和备份。共享内容目录不在删除范围内。
///
/// # Errors
///
/// 无法独占实例、仍被其他版本引用、游戏目录或目标标识已改变时拒绝删除。
/// 递归删除过程中发生 I/O 错误时，已删除的内容不会回滚。
pub async fn delete_instance(instance_name: String, target: String) -> Result<(), LauncherError> {
    let (game_dir, versions_dir) = get_dirs()?;
    let _instance_lock = acquire_instance_lock(&game_dir).await?;
    let instance_dir = file_utils::instance_dir(&versions_dir, &instance_name)?;

    if !instance_dir.exists() {
        return Err(LauncherError::Custom(format!(
            "实例 '{}' 不存在",
            instance_name
        )));
    }

    let run_lock = acquire_run_lock(&game_dir, &instance_name)
        .await
        .map_err(|e| match e {
            LauncherError::Busy(_) => LauncherError::Custom(format!(
                "实例 '{}' 正在运行或正在被修改，无法删除",
                instance_name
            )),
            other => other,
        })?;

    ensure_unreferenced(&versions_dir, &instance_name)?;
    // 等待锁和用户确认期间可能切换游戏目录，或在原路径创建了另一个同名实例。
    let current = config::reload_config_from_disk()?;
    if Path::new(&current.game_dir) != game_dir || directory_target(&instance_dir)? != target {
        return Err(LauncherError::Custom(
            "实例目录已变更，请刷新后重新确认删除".into(),
        ));
    }
    let dir_to_delete = instance_dir.clone();
    tokio::task::spawn_blocking(move || fs::remove_dir_all(&dir_to_delete))
        .await
        .map_err(|e| LauncherError::Custom(format!("删除实例失败: {}", e)))?
        .map_err(|e| LauncherError::Custom(format!("删除实例失败: {}", e)))?;

    let _ = config::remove_instance_last_played(&instance_name);
    drop(run_lock);

    info!("实例 {} 已删除", instance_name);
    Ok(())
}

/// 在持有实例目录锁和原实例运行锁期间重命名实例。已有目标目录不会被覆盖。
pub async fn rename_instance(old_name: String, new_name: String) -> Result<(), LauncherError> {
    validate_new_instance_name(&new_name)?;

    let (game_dir, versions_dir) = get_dirs()?;
    let _instance_lock = acquire_instance_lock(&game_dir).await?;
    let old_dir = file_utils::instance_dir(&versions_dir, &old_name)?;
    let new_dir = file_utils::instance_dir(&versions_dir, &new_name)?;

    if !old_dir.exists() {
        return Err(LauncherError::Custom(format!(
            "原实例 '{}' 不存在",
            old_name
        )));
    }
    if new_dir.exists() {
        return Err(LauncherError::Custom(format!(
            "目标实例名 '{}' 已存在",
            new_name
        )));
    }

    let run_lock = acquire_run_lock(&game_dir, &old_name)
        .await
        .map_err(|e| match e {
            LauncherError::Busy(_) => LauncherError::Custom(format!(
                "实例 '{}' 正在运行或正在被修改，无法重命名",
                old_name
            )),
            other => other,
        })?;

    rename_instance_files(&versions_dir, &old_name, &new_name)?;
    let _ = config::rename_instance_last_played(&old_name, &new_name);
    drop(run_lock);
    Ok(())
}

/// 原 JSON 保留到目录改名成功。新文件只允许创建，不覆盖用户已有的同名文件。
fn write_new_json(dir: &Path, path: &Path, json: &Value) -> Result<(), LauncherError> {
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut temp, json)?;
    temp.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

fn ensure_unreferenced(versions: &Path, id: &str) -> Result<(), LauncherError> {
    for entry in fs::read_dir(versions)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == id || super::installing(&entry.path()) {
            continue;
        }
        let Some(profile) = super::profile::scan_profile(&entry.path(), &name)? else {
            continue;
        };
        if crate::utils::minecraft::shared_core(&profile).is_some() {
            continue;
        }
        if ["inheritsFrom", "jar"].iter().any(|key| {
            profile[*key]
                .as_str()
                .is_some_and(|parent| parent.eq_ignore_ascii_case(id))
        }) {
            return Err(LauncherError::Custom(format!(
                "实例 {name} 依赖 {id}，无法重命名或删除该基础版本"
            )));
        }
    }
    Ok(())
}

pub(super) fn rename_instance_files(
    versions: &Path,
    old: &str,
    new: &str,
) -> Result<(), LauncherError> {
    ensure_unreferenced(versions, old)?;
    let dir = versions.join(old);
    let dest = versions.join(new);
    let old_json = dir.join(format!("{old}.json"));
    let new_json = dir.join(format!("{new}.json"));
    let old_jar = dir.join(format!("{old}.jar"));
    let new_jar = dir.join(format!("{new}.jar"));
    let meta = dir.join("instance.json");
    let mut json: Value = serde_json::from_slice(&fs::read(&old_json)?)
        .map_err(|e| LauncherError::Custom(format!("版本 JSON 解析失败: {e}")))?;
    let mc = find_real_minecraft_version(old, &json, versions);
    let object = json
        .as_object_mut()
        .ok_or_else(|| LauncherError::Custom("版本 JSON 格式无效".into()))?;
    object.insert("id".into(), Value::String(new.into()));
    let has_jar = old_jar.try_exists()?;
    if has_jar && object.get("jar").and_then(Value::as_str) == Some(old) {
        object.insert("jar".into(), Value::String(new.into()));
    }
    if new_jar.try_exists()? {
        return Err(LauncherError::Custom("目标 JAR 文件已存在".into()));
    }
    let create_meta = !meta.try_exists()? && mc.is_some();
    write_new_json(&dir, &new_json, &json)?;
    let mut meta_created = false;
    let mut jar_moved = false;
    let result = (|| -> Result<(), LauncherError> {
        if create_meta {
            write_new_json(&dir, &meta, &serde_json::json!({ "minecraft": mc }))?;
            meta_created = true;
        }
        if has_jar {
            fs::rename(&old_jar, &new_jar)?;
            jar_moved = true;
        }
        // 校验到提交之间，外部程序也可能创建同名目标，Windows 的 rename 可能覆盖它。
        if dest.try_exists()? {
            return Err(LauncherError::Custom(format!("目标实例名 '{new}' 已存在")));
        }
        fs::rename(&dir, &dest)?;
        Ok(())
    })();
    if let Err(error) = result {
        let rollback = jar_moved.then(|| fs::rename(&new_jar, &old_jar));
        if meta_created {
            let _ = fs::remove_file(&meta);
        }
        let _ = fs::remove_file(&new_json);
        if let Some(Err(reason)) = rollback {
            return Err(LauncherError::Custom(format!(
                "重命名失败: {error}，还原 JAR 失败: {reason}"
            )));
        }
        return Err(error);
    }
    if let Err(error) = fs::remove_file(dest.join(format!("{old}.json"))) {
        warn!("实例已改名，清理旧版本 JSON 失败: {error}");
    }
    Ok(())
}

pub async fn open_instance_folder(instance_name: String) -> Result<(), LauncherError> {
    let (_, versions_dir) = get_dirs()?;
    let instance_dir = file_utils::instance_dir(&versions_dir, &instance_name)?;

    if !instance_dir.exists() {
        return Err(LauncherError::Custom(format!(
            "实例 '{}' 不存在",
            instance_name
        )));
    }

    opener::open(&instance_dir)
        .map_err(|e| LauncherError::Custom(format!("无法打开文件夹: {}", e)))?;

    Ok(())
}

/// 根据磁盘中的实例设置启动游戏。`override_java_path` 和 `force_java_mismatch` 仅作用于本次启动。
pub async fn launch_instance(
    instance_name: String,
    override_java_path: Option<String>,
    force_java_mismatch: bool,
    expected_game_dir: Option<&str>,
    window: Window,
) -> Result<(), LauncherError> {
    let config = config::for_game_dir(expected_game_dir)?;
    let versions_dir = Path::new(&config.game_dir).join("versions");
    let instance_dir = file_utils::instance_dir(&versions_dir, &instance_name)?;

    super::ensure_launchable(&instance_dir, config.version_isolation)?;
    let json_path = instance_dir.join(format!("{}.json", instance_name));
    if !json_path.exists() {
        return Err(LauncherError::Custom(format!(
            "实例 '{}' 的配置文件不存在",
            instance_name
        )));
    }

    let json_content = fs::read_to_string(&json_path)?;
    let json: Value = serde_json::from_str(&json_content).map_err(|e| {
        LauncherError::Custom(format!(
            "实例 '{}' 的配置文件格式无效: {}",
            instance_name, e
        ))
    })?;

    if !super::profile_intact(&instance_dir, &instance_name, &json) {
        return Err(LauncherError::Custom(format!(
            "实例 '{}' 的版本配置不完整，请先修复实例",
            instance_name
        )));
    }
    // 子版本可以只声明 inheritsFrom，mainClass 交给启动流程在合并父版本后校验。

    let config_last_played = config.instance_last_played.get(&instance_name).copied();
    if let Some(ts) = config_last_played
        && let Some(json_played) = json.get("lastPlayed").and_then(|v| v.as_i64())
        && json_played != ts
    {
        warn!(
            "实例 '{}' 的 lastPlayed 不一致 (config: {}, json: {}), 使用 config 值",
            instance_name, ts, json_played
        );
    }

    // 统一由启动流程在认证锁内读取并刷新 Microsoft 凭据，避免并发轮换同一刷新令牌。
    let auth_type = match config.auth_type {
        crate::models::AuthType::Microsoft => Some("microsoft".to_string()),
        crate::models::AuthType::Offline => None,
    };

    let instance_settings = Some(crate::services::instance_settings::read_from_instance_dir(
        &instance_dir,
    )?);

    if auth_type.is_none()
        && config
            .username
            .as_deref()
            .is_none_or(|name| name.trim().is_empty())
    {
        return Err(LauncherError::Custom("请先设置离线玩家名称".into()));
    }

    let launch_options = LaunchOptions {
        version: instance_name,
        username: config
            .username
            .clone()
            .unwrap_or_else(|| "Player".to_string()),
        memory: Some(config.max_memory),
        window_width: config.window_width,
        window_height: config.window_height,
        fullscreen: Some(config.fullscreen),
        auth_type,
        access_token: None,
        uuid: None,
        override_java_path,
        instance_settings,
        force_java_mismatch,
    };

    launcher::launch_minecraft(launch_options, &config.game_dir, window).await
}
