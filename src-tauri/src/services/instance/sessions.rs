//! 启动器异常退出后，用游戏进程自身的 PID 和启动时间补足文件锁。
//! 标记在共享运行锁内发布。普通写入需独占运行锁，多开启动时在启动锁内复查。
use crate::errors::LauncherError;
use std::{
    fs,
    path::{Path, PathBuf},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(serde::Serialize, serde::Deserialize)]
struct Session {
    instance: String,
    shared: bool,
    pid: u32,
    started: u64,
}

fn start_time(pid: u32) -> Result<Option<u64>, LauncherError> {
    let mut system =
        System::new().map_err(|e| LauncherError::Custom(format!("无法检查游戏进程: {e}")))?;
    let pid = Pid::from_u32(pid);
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    Ok(system.process(pid).map(|p| p.start_time()))
}

pub(crate) struct Marker(PathBuf);
impl Marker {
    pub(crate) fn register(instance: &Path, shared: bool, pid: u32) -> Result<Self, LauncherError> {
        let root = instance
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| LauncherError::Custom("无效的实例路径".into()))?;
        let dir = super::lock_dir(root).join("running");
        fs::create_dir_all(&dir)?;
        let started =
            start_time(pid)?.ok_or_else(|| LauncherError::Custom("无法确认游戏进程状态".into()))?;
        let session = Session {
            instance: instance
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            shared,
            pid,
            started,
        };
        let path = dir.join(format!(
            "{}.json",
            crate::utils::file_utils::unique_suffix()
        ));
        let tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(tmp.as_file(), &session)?;
        tmp.persist_noclobber(&path).map_err(|e| e.error)?;
        Ok(Self(path))
    }

    // 仅在确认游戏退出后移除。监控失败时保留，下一次独占操作会复查。
    pub(crate) fn finish(self) {
        let _ = fs::remove_file(self.0);
    }
}

pub(crate) fn ensure_idle(root: &Path, instance: Option<&str>) -> Result<(), LauncherError> {
    let dir = super::lock_dir(root).join("running");
    if !dir.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let bytes = match fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            result => result?,
        };
        let session: Session = serde_json::from_slice(&bytes)?;
        let relevant = match instance {
            Some(name) => {
                name == session.instance
                    || (cfg!(windows) && name.to_lowercase() == session.instance.to_lowercase())
            }
            None => session.shared,
        };
        if !relevant {
            continue;
        }
        if start_time(session.pid)? == Some(session.started) {
            return Err(LauncherError::Busy(format!(
                "实例 {} 的游戏进程仍在运行",
                session.instance
            )));
        }
        let _ = fs::remove_file(path);
    }
    Ok(())
}

#[tokio::test]
async fn orphan_game_blocks_writes_until_process_exit() {
    use super::{acquire_run_lock, acquire_run_shared_lock, acquire_save_lock};
    use std::process::{Command, Stdio};
    if std::env::var_os("AR1S_SESSION_TEST_CHILD").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(15));
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let instance = root.join("versions/Sky");
    fs::create_dir_all(&instance).unwrap();
    let locks = acquire_run_shared_lock(root, "Sky", false).await.unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("orphan_game_blocks_writes")
        .env("AR1S_SESSION_TEST_CHILD", "1")
        .current_dir(root)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let marker = Marker::register(&instance, true, child.id()).unwrap();
    drop(locks);
    assert!(matches!(
        acquire_run_lock(root, "Sky").await,
        Err(LauncherError::Busy(_))
    ));
    assert!(matches!(
        acquire_save_lock(root, "Other", false).await,
        Err(LauncherError::Busy(_))
    ));
    assert!(acquire_save_lock(root, "Other", true).await.is_ok());
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(acquire_save_lock(root, "Sky", false).await.is_ok());
    assert!(!marker.0.exists());
}
