//! 版本清单与下载命令。
//!
//! 按调用来源管理取消请求，进度事件另带操作 ID，供前端过滤上一次请求的延迟事件。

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
    expected_game_dir: Option<String>,
) -> Result<(), LauncherError> {
    let (flag, listener) = match owner.unwrap_or_default() {
        DownloadOwner::Queue => {
            let flag = QUEUE.start()?;
            // 兼容队列的取消事件。捕获本次任务的弱引用，避免旧监听器取消后续任务。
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
        download::process_and_download_version(
            java_path,
            expected_game_dir,
            version_id,
            mirror,
            &window,
            flag,
        ),
    )
    .await;
    if let Some(id) = listener {
        window.unlisten(id);
    }
    result
}

/// 向指定来源的当前任务发送取消信号，默认作用于下载队列。返回成功不代表任务已退出。
#[tauri::command]
pub async fn cancel_download(owner: Option<DownloadOwner>) -> Result<(), LauncherError> {
    match owner.unwrap_or_default() {
        DownloadOwner::Queue => QUEUE.cancel(),
        DownloadOwner::Pack => PACK.cancel(),
        DownloadOwner::Background => REPAIR.cancel(),
        // 创建实例时的版本下载未注册独立取消入口。
        DownloadOwner::Creation => {}
    }
    Ok(())
}
