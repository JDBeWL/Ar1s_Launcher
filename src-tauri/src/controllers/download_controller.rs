//! 下载 command 模块
//!
//! 版本清单与版本下载的 invoke 入口，取消按操作隔离

use crate::errors::LauncherError;
use crate::models::VersionManifest;
use crate::services::download;
use crate::services::download::batch::CancelSlot;
use tauri::{Listener, Window};
static QUEUE: CancelSlot = CancelSlot::new();
static REPAIR: CancelSlot = CancelSlot::new();
static PACK: CancelSlot = CancelSlot::new();
#[derive(serde::Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum DownloadOwner {
    #[default]
    Queue,
    Pack,
    Background,
    Creation,
}

#[tauri::command]
pub async fn get_versions() -> Result<VersionManifest, LauncherError> {
    download::get_versions().await
}

#[tauri::command]
pub async fn download_version(
    version_id: String,
    mirror: Option<String>,
    window: Window,
    owner: Option<DownloadOwner>,
    java_path: Option<String>,
    operation_id: Option<String>,
) -> Result<(), LauncherError> {
    let (flag, listener) = match owner.unwrap_or_default() {
        DownloadOwner::Queue => {
            let flag = QUEUE.start()?;
            let weak = std::sync::Arc::downgrade(&flag);
            let id = window.listen("cancel-download", move |_| {
                if let Some(flag) = weak.upgrade() {
                    flag.store(true, std::sync::atomic::Ordering::Release);
                }
            });
            (flag, Some(id))
        }
        DownloadOwner::Pack => (PACK.start()?, None),
        DownloadOwner::Background => (REPAIR.start()?, None),
        DownloadOwner::Creation => (Default::default(), None),
    };
    let source = match owner.unwrap_or_default() {
        DownloadOwner::Queue => "queue",
        DownloadOwner::Pack => "pack",
        DownloadOwner::Background => "background",
        DownloadOwner::Creation => "creation",
    };
    let result = download::batch::with_progress(
        &window,
        source,
        operation_id,
        download::process_and_download_version(java_path, version_id, mirror, &window, flag),
    )
    .await;
    if let Some(id) = listener {
        window.unlisten(id);
    }
    result
}

#[tauri::command]
pub async fn cancel_download(owner: Option<DownloadOwner>) -> Result<(), LauncherError> {
    match owner.unwrap_or_default() {
        DownloadOwner::Queue => QUEUE.cancel(),
        DownloadOwner::Pack => PACK.cancel(),
        DownloadOwner::Background => REPAIR.cancel(),
        DownloadOwner::Creation => {}
    }
    Ok(())
}
