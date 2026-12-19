//! 实例生命周期与运行时访问控制。
//!
//! 目录变更按游戏目录串行执行，运行锁保护正在使用的实例。
//! 关闭版本隔离时，还需协调多个实例对共享内容目录的访问。

mod create;
mod descriptor;
mod lifecycle;
mod maintenance;
mod manual;
pub use manual::check_manual_downloads;
mod mods;
pub(crate) use mods::read_mod_metadata;
mod profile;
pub(crate) use manual::{ensure_launchable, ensure_ready};
pub(crate) use profile::{
    custom_profile, profile_intact, read_profile_backup, save_profile_backup, visible_instance,
};
mod scan;
pub(crate) mod sessions;
pub(crate) use scan::{client_version, find_real_minecraft_version};

pub use create::create_instance;
pub(crate) use lifecycle::directory_target;

/// 将目录身份与读出的数据一同返回，写入时只接受原目标。
#[derive(serde::Serialize)]
pub struct Targeted<T> {
    pub target: String,
    #[serde(flatten)]
    pub value: T,
}

pub(crate) fn check_target(actual: &str, expected: &str) -> Result<(), LauncherError> {
    if actual != expected {
        return Err(target_changed());
    }
    Ok(())
}

fn target_changed() -> LauncherError {
    LauncherError::localized("target_changed", "操作目标已改变，请刷新后重试", vec![])
}

/// 更新报告中的目录若已消失或换成不含同名实例的游戏目录，整批任务也要立即停止。
pub(crate) fn check_update_target(
    name: &str,
    folder: &str,
    expected: &str,
) -> Result<(), LauncherError> {
    let cfg = config::reload_config_from_disk()?;
    let game = Path::new(&cfg.game_dir);
    let dir = crate::utils::file_utils::instance_dir(&game.join("versions"), name)?;
    if !dir.is_dir() || installing(&dir) {
        return Err(target_changed());
    }
    let content = crate::services::launcher::isolation::content_root(&cfg, game, name);
    let actual = directory_target(&content.join(folder)).map_err(|_| target_changed())?;
    check_target(&actual, expected)
}

pub use lifecycle::{
    DeletionInfo, delete_instance, get_deletion_info, launch_instance, open_instance_folder,
    rename_instance,
};
pub(crate) use maintenance::{ensure_installed, installing, move_incomplete};

/// 在实例目录锁内二次确认，只迁出中断安装的目录，不删除其中任何用户文件。
pub(crate) async fn recover_interrupted(
    game: &Path,
    dir: &Path,
    name: &str,
) -> Result<(), LauncherError> {
    if installing(dir) {
        let _run = acquire_run_lock(game, name).await?;
        if installing(dir) {
            let saved = move_incomplete(game, dir)?;
            log::warn!("上次整合包安装中断，原文件保留在 {}", saved.display());
        }
    }
    Ok(())
}
pub use maintenance::{migrate_legacy_state, migrate_legacy_state_once, prune_stale_run_locks};
pub use mods::{ModInfo, delete_instance_mod, get_instance_mods, set_mod_enabled};
pub use scan::{get_instance_info, get_instances};

use crate::errors::LauncherError;
use crate::services::config;
use crate::utils::file_lock::{self, FileLock};
use crate::utils::file_utils::{InstanceNameValidation, validate_instance_name};
use std::path::{Path, PathBuf};
use std::time::Duration;

const INSTANCE_LOCK_TIMEOUT: Duration = Duration::from_secs(2);

fn get_dirs() -> Result<(PathBuf, PathBuf), LauncherError> {
    let config = config::load_config()?;
    let game_dir = PathBuf::from(&config.game_dir);
    let versions_dir = game_dir.join("versions");
    Ok((game_dir, versions_dir))
}

/// 实例及下载相关的锁放在游戏目录下的 `.ar1s/` 中。
pub(crate) fn lock_dir(game_dir: &Path) -> PathBuf {
    game_dir.join(".ar1s")
}

/// 实例目录的创建/删除/重命名/整合包安装跨进程串行；嵌套下载另用 download.lock
pub(crate) async fn acquire_instance_lock(
    game_dir: &Path,
) -> Result<crate::utils::file_lock::FileLock, LauncherError> {
    crate::utils::file_lock::acquire_async(
        &lock_dir(game_dir).join("instances.lock"),
        INSTANCE_LOCK_TIMEOUT,
    )
    .await
}

/// 运行锁位于实例目录外，避免在 Windows 上持锁重命名时被目录内的打开句柄阻塞。
fn run_lock_path(game_dir: &Path, instance_name: &str) -> PathBuf {
    lock_dir(game_dir).join(format!("run-{}.lock", instance_name))
}

/// 始终锁住实例本身，关闭隔离时再锁住共享工作目录。切换隔离设置也不会丢掉实例保护。
pub(crate) type RunLocks = (FileLock, Option<FileLock>);

fn shared_content_lock(game_dir: &Path) -> PathBuf {
    lock_dir(game_dir).join("shared-content.lock")
}

/// 按实例、共享内容目录的顺序取得共享锁，调用方需在游戏进程运行期间持有返回值。
pub(crate) async fn acquire_run_shared_lock(
    game_dir: &Path,
    instance_name: &str,
    isolated: bool,
) -> Result<RunLocks, LauncherError> {
    let instance = file_lock::acquire_shared_async(
        &run_lock_path(game_dir, instance_name),
        INSTANCE_LOCK_TIMEOUT,
    )
    .await?;
    let content = if isolated {
        None
    } else {
        Some(
            file_lock::acquire_shared_async(&shared_content_lock(game_dir), INSTANCE_LOCK_TIMEOUT)
                .await?,
        )
    };
    Ok((instance, content))
}

/// 写入前按实际内容目录取得运行锁。等待期间切换目录或隔离模式时终止提交。
pub(crate) async fn lock_content(
    game: &Path,
    name: &str,
    folder: &Path,
) -> Result<RunLocks, LauncherError> {
    let dir = crate::utils::file_utils::instance_dir(&game.join("versions"), name)?;
    let isolated = folder.parent() != Some(game);
    let locks = acquire_save_lock(game, name, isolated)
        .await
        .map_err(|err| match err {
            LauncherError::Busy(_) => LauncherError::localized(
                "content_in_use",
                "游戏正在使用这些文件，请先退出游戏",
                vec![],
            ),
            other => other,
        })?;
    let cfg = config::reload_config_from_disk()?;
    check_target(&cfg.game_dir, &game.to_string_lossy())?;
    let root = crate::services::launcher::isolation::content_root(&cfg, game, name);
    if folder.parent() != Some(&root) || !dir.is_dir() {
        return Err(LauncherError::localized(
            "target_changed",
            "实例目录或隔离设置已改变，请刷新后重试",
            vec![],
        ));
    }
    ensure_installed(&dir)?;
    Ok(locks)
}

/// 为存档操作独占实例。未隔离时还需独占共享目录，检查是否有其他实例仍在使用它。
pub(crate) async fn acquire_save_lock(
    game_dir: &Path,
    instance_name: &str,
    isolated: bool,
) -> Result<RunLocks, LauncherError> {
    let instance = acquire_run_lock(game_dir, instance_name).await?;
    let content = if isolated {
        None
    } else {
        Some(file_lock::acquire_async(&shared_content_lock(game_dir), INSTANCE_LOCK_TIMEOUT).await?)
    };
    if !isolated {
        sessions::ensure_idle(game_dir, None)?;
    }
    Ok((instance, content))
}

/// 独占实例后再检查游戏会话，防止启动器异常退出释放文件锁后误删仍在运行的实例。
pub(crate) async fn acquire_run_lock(
    game_dir: &Path,
    instance_name: &str,
) -> Result<crate::utils::file_lock::FileLock, LauncherError> {
    let lock = crate::utils::file_lock::acquire_async(
        &run_lock_path(game_dir, instance_name),
        INSTANCE_LOCK_TIMEOUT,
    )
    .await?;
    sessions::ensure_idle(game_dir, Some(instance_name))?;
    Ok(lock)
}

pub fn check_instance_name_available(
    name: &str,
    vanilla_base: Option<&str>,
) -> InstanceNameValidation {
    let validation = validate_instance_name(name);
    if !validation.is_valid {
        return validation;
    }

    if let Ok((game, versions_dir)) = get_dirs() {
        let instance_dir = versions_dir.join(name);
        // 名称检查只读。安装任务仍持有锁时，不能把它当作异常中断。
        let retry_pack = installing(&instance_dir)
            && file_lock::acquire(&lock_dir(&game).join("instances.lock"), Duration::ZERO)
                .is_ok_and(|_lock| installing(&instance_dir));
        if instance_dir.exists()
            && !retry_pack
            && !(vanilla_base == Some(name)
                && create::retryable_core(&instance_dir, name).unwrap_or(false))
        {
            return InstanceNameValidation {
                is_valid: false,
                error_message: Some(format!("名为 '{}' 的实例已存在，请使用其他名称", name)),
            };
        }
    }

    InstanceNameValidation {
        is_valid: true,
        error_message: None,
    }
}

#[cfg(test)]
pub(crate) use profile::profile_backup;
#[cfg(test)]
mod tests;
