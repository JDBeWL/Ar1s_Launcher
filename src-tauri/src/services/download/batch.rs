//! 批量下载调度
//!
//! 按配置线程数限并发，按校验指纹跳过未变的文件，
//! 退避重试并响应取消

use super::file::download_file;
use super::http::get_http_client;
use super::state::DownloadState;
use crate::errors::LauncherError;
use crate::models::{DownloadJob, DownloadProgress, DownloadStatus};
use crate::services::config::load_config;
use log::{debug, info, warn};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tauri::async_runtime;
use tauri::{Emitter, Window};
use tokio::sync::Mutex;

tokio::task_local! { static PROGRESS: (String,String); }

fn progress_context() -> (String, String) {
    PROGRESS.with(Clone::clone)
}

pub(crate) async fn with_progress<T>(
    window: &Window,
    owner: &str,
    id: Option<String>,
    future: impl Future<Output = T>,
) -> T {
    let id = id.unwrap_or_else(crate::utils::file_utils::unique_suffix);
    struct Activity<'a> {
        window: &'a Window,
        owner: &'a str,
        id: &'a str,
    }
    impl Activity<'_> {
        fn emit(&self, active: bool) {
            let _ = self.window.emit(
                "download-activity",
                serde_json::json!({"owner":self.owner,"operation_id":self.id,"active":active}),
            );
        }
    }
    impl Drop for Activity<'_> {
        fn drop(&mut self) {
            self.emit(false);
        }
    }
    let activity = Activity {
        window,
        owner,
        id: &id,
    };
    activity.emit(true);
    PROGRESS.scope((owner.into(), id.clone()), future).await
}

#[tokio::test]
async fn concurrent_progress_scopes_do_not_leak() {
    let task = async || {
        tokio::task::yield_now().await;
        progress_context()
    };
    let a = ("background".into(), "first".into());
    let b = ("background".into(), "second".into());
    let result = tokio::join!(
        PROGRESS.scope(a.clone(), task()),
        PROGRESS.scope(b.clone(), task())
    );
    assert_eq!(result, (a, b));
    assert!(PROGRESS.try_with(Clone::clone).is_err());
}

// 每个取消入口只持有当前任务的弱引用，旧任务退出后取消状态随之失效。
#[derive(Default)]
pub(crate) struct CancelSlot(std::sync::Mutex<std::sync::Weak<AtomicBool>>);
impl CancelSlot {
    pub(crate) const fn new() -> Self {
        Self(std::sync::Mutex::new(std::sync::Weak::new()))
    }
    pub(crate) fn start(&self) -> Result<Arc<AtomicBool>, LauncherError> {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if current.upgrade().is_some() {
            return Err(LauncherError::Busy("已有同类下载任务正在运行".into()));
        }
        let flag = Arc::new(AtomicBool::new(false));
        *current = Arc::downgrade(&flag);
        Ok(flag)
    }
    pub(crate) fn current(&self) -> Option<Arc<AtomicBool>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).upgrade()
    }
    pub(crate) fn cancel(&self) {
        if let Some(flag) = self.current() {
            flag.store(true, Ordering::Release);
        }
    }
}

pub(super) fn check_cancelled(cancel: &AtomicBool) -> Result<(), LauncherError> {
    if cancel.load(Ordering::Acquire) {
        Err(LauncherError::Cancelled)
    } else {
        Ok(())
    }
}

pub(super) async fn download_batch(
    game_dir: &std::path::Path,
    jobs: Vec<DownloadJob>,
    window: &Window,
    global_cancel: Arc<AtomicBool>,
    staging: Option<(&std::path::Path, &std::path::Path)>,
) -> Result<(), LauncherError> {
    let batch = run_batch(game_dir, jobs, window, global_cancel, staging);
    if PROGRESS.try_with(|_| ()).is_ok() {
        batch.await
    } else {
        with_progress(window, "internal", None, batch).await
    }
}

fn batch_lock_dir(
    game_dir: &std::path::Path,
    jobs: &[DownloadJob],
) -> Result<std::path::PathBuf, LauncherError> {
    if jobs.iter().any(|job| !job.path.starts_with(game_dir)) {
        return Err(LauncherError::Custom(
            "下载目标与当前任务的游戏目录不一致".into(),
        ));
    }
    Ok(crate::services::instance::lock_dir(game_dir))
}

#[test]
fn batch_uses_original_root_after_settings_change() {
    let root = tempfile::tempdir().unwrap();
    let original = root.path().join("first");
    let changed = root.path().join("second");
    let jobs = [DownloadJob {
        path: original.join("libraries/example.jar"),
        size: 1,
        url: "demo".into(),
        hash: None,
        fallback_urls: vec![],
    }];
    assert_eq!(
        batch_lock_dir(&original, &jobs).unwrap(),
        original.join(".ar1s")
    );
    assert!(batch_lock_dir(&changed, &jobs).is_err());
}

async fn run_batch(
    game_dir: &std::path::Path,
    jobs: Vec<DownloadJob>,
    window: &Window,
    global_cancel: Arc<AtomicBool>,
    staging: Option<(&std::path::Path, &std::path::Path)>,
) -> Result<(), LauncherError> {
    check_cancelled(&global_cancel)?;
    let expected = jobs.len() as u64;
    let config = load_config()?;
    // 旧配置或手改配置可能是 0 或超过上限；Semaphore::new(0) 会让所有任务永久等许可
    let threads = (config.download_threads as usize).clamp(
        crate::services::config::MIN_DOWNLOAD_THREADS as usize,
        crate::services::config::MAX_DOWNLOAD_THREADS as usize,
    );

    let http = get_http_client();

    let lock_dir = batch_lock_dir(game_dir, &jobs)?;
    let state_dir = lock_dir.join("download_state");
    let state_file = state_dir.join(manifest_name(&jobs, staging));

    // 共享 assets/libraries 的目标路径是全局的，按版本加锁挡不住两个版本写同一个 .part；
    // 同一游戏目录同一时间只允许一个下载任务
    let _download_lock = crate::utils::file_lock::acquire_async(
        &lock_dir.join("download.lock"),
        std::time::Duration::from_secs(2),
    )
    .await?;

    std::fs::create_dir_all(&state_dir)?;
    let total_size: u64 = jobs.iter().map(|j| j.size).sum();
    let mut filtered_jobs = jobs;
    order_jobs_for_dispatch(&mut filtered_jobs);

    let download_state = Arc::new(Mutex::new(
        DownloadState::load_from_file(&state_file).unwrap_or_default(),
    ));

    let state = Arc::new(AtomicBool::new(true));
    let error_occurred = Arc::new(tokio::sync::Mutex::new(None::<String>));

    // 已在盘上的文件先单独核一遍，不占下载槽位
    let verified = preverify_existing(&filtered_jobs, &state, &global_cancel).await;

    if !state.load(Ordering::Acquire) || global_cancel.load(Ordering::Acquire) {
        crate::utils::file_utils::flush_verify_cache();
        emit_cancelled_progress(window, 0, total_size);
        return Err(LauncherError::Cancelled);
    }

    let (completed_count, resumed_bytes) = {
        let mut snapshot = download_state.lock().await;
        filter_verified(&mut filtered_jobs, &verified, &mut snapshot)
    };

    crate::utils::disk_space::ensure_space_for_download(game_dir, &filtered_jobs)?;
    // 预校验这一轮算出来的指纹必须落盘，下次才能跳过读盘
    crate::utils::file_utils::flush_verify_cache();

    if filtered_jobs.is_empty() {
        let _ = std::fs::remove_file(&state_file);
        // 全都已经在盘上且校验通过，没有要下的
        check_cancelled(&global_cancel)?;
        emit_completed_progress(window, total_size, total_size);
        return Ok(());
    }

    info!(
        "Resuming download - {} files completed, {} remaining, {} bytes resumed",
        completed_count,
        filtered_jobs.len(),
        resumed_bytes
    );

    let files_downloaded = Arc::new(AtomicU64::new(completed_count));
    let bytes_downloaded = Arc::new(AtomicU64::new(resumed_bytes));
    let bytes_since_last = Arc::new(AtomicU64::new(0));

    let reporter_handle = spawn_progress_reporter(
        bytes_downloaded.clone(),
        bytes_since_last.clone(),
        state.clone(),
        window.clone(),
        total_size,
    );

    let saver_done = Arc::new(tokio::sync::Notify::new());
    let state_saver_handle = spawn_state_saver(
        download_state.clone(),
        state_file.clone(),
        state.clone(),
        saver_done.clone(),
    );

    // 大文件单独限流：几个几百 MB 的 jar 会长期占住槽位，小文件只能干等；分成两个池子
    let large_slots = (threads / 4).max(1).min(threads);
    let small_slots = threads.saturating_sub(large_slots).max(1);
    let large_semaphore = Arc::new(tokio::sync::Semaphore::new(large_slots));
    let small_semaphore = Arc::new(tokio::sync::Semaphore::new(small_slots));
    let mut handles = vec![];

    for job in filtered_jobs {
        if !state.load(Ordering::Acquire) || global_cancel.load(Ordering::Acquire) {
            break;
        }

        // 许可在任务内部获取：在这里 await 的话，大文件池满了会卡住整个派发循环，
        // 后面的小文件连排队的机会都没有
        let semaphore = if is_large_file(&job) {
            large_semaphore.clone()
        } else {
            small_semaphore.clone()
        };

        let global_cancel_clone = global_cancel.clone();
        let handle = spawn_download_task(
            job,
            http.clone(),
            state.clone(),
            global_cancel_clone,
            files_downloaded.clone(),
            bytes_downloaded.clone(),
            bytes_since_last.clone(),
            error_occurred.clone(),
            download_state.clone(),
            semaphore,
        );
        handles.push(handle);
    }

    let mut task_panics = 0usize;
    for handle in handles {
        if let Err(e) = handle.await {
            task_panics += 1;
            warn!("下载任务异常终止: {}", e);
        }
    }

    state.store(false, Ordering::Release);
    saver_done.notify_one();
    let reporter_result = reporter_handle.await;
    let saver_result = state_saver_handle.await;

    // 序列化在锁内完成，落盘放到锁外 + 阻塞线程：`fs::write` 可能卡在磁盘上，
    // 攥着 tokio 锁写文件会把所有等着 mark_completed 的下载任务一起拖住
    let pending_json = {
        let mut state = download_state.lock().await;
        if state.dirty {
            let json = state.to_json().ok();
            if json.is_some() {
                state.mark_saved();
            }
            json
        } else {
            None
        }
    };
    if let Some(json) = pending_json {
        // 后面「全部成功则删掉状态文件」还要用，这里给闭包一份自己的
        let write_target = state_file.clone();
        if let Err(e) =
            tokio::task::spawn_blocking(move || std::fs::write(&write_target, json)).await
        {
            warn!("Failed to write final state file: {}", e);
        }
    }

    reporter_result?;
    saver_result?;

    // 这一轮校验过的文件指纹落盘，下次安装同一版本可跳过整盘哈希
    crate::utils::file_utils::flush_verify_cache();

    if global_cancel.load(Ordering::Acquire) {
        emit_cancelled_progress(window, bytes_downloaded.load(Ordering::Relaxed), total_size);
        return Err(LauncherError::Cancelled);
    }

    if task_panics > 0 {
        return Err(LauncherError::Custom(format!(
            "{} 个下载任务异常终止",
            task_panics
        )));
    }

    let error_message = {
        let error_guard = error_occurred.lock().await;
        error_guard.clone()
    };

    if let Some(error_msg) = error_message {
        emit_error_progress(
            window,
            bytes_downloaded.load(Ordering::Relaxed),
            total_size,
            &error_msg,
        );
        return Err(LauncherError::Custom(error_msg));
    }

    let failed_list: Vec<String> = {
        let state = download_state.lock().await;
        state.failed_files.iter().cloned().collect()
    };
    if !failed_list.is_empty() {
        let _ = window.emit(
            "download-summary",
            &serde_json::json!({
                "status": "partial",
                "failed_count": failed_list.len(),
                "failed": failed_list,
            }),
        );
    }

    ensure_complete(
        &global_cancel,
        expected,
        files_downloaded.load(Ordering::Relaxed),
        failed_list.len(),
    )?;
    {
        let _ = std::fs::remove_file(&state_file);
        if let Ok(entries) = std::fs::read_dir(&state_dir)
            && entries.count() == 0
        {
            let _ = std::fs::remove_dir(&state_dir);
        }
    }

    emit_completed_progress(window, bytes_downloaded.load(Ordering::Relaxed), total_size);

    Ok(())
}

fn ensure_complete(
    cancel: &AtomicBool,
    expected: u64,
    completed: u64,
    failed: usize,
) -> Result<(), LauncherError> {
    check_cancelled(cancel)?;
    if failed != 0 || completed != expected {
        return Err(LauncherError::Custom(format!(
            "下载未完成：已完成 {completed}/{expected}，失败 {failed}"
        )));
    }
    Ok(())
}

/// 大文件先派发，尾部由大量小文件收尾，避免最后几个大文件把并发槽拖住
fn order_jobs_for_dispatch(jobs: &mut [DownloadJob]) {
    jobs.sort_by_key(|job| std::cmp::Reverse(job.size));
}

// 以排序后的清单隔离任务，同一批次调整调度顺序不影响续传。
fn manifest_name(
    jobs: &[DownloadJob],
    staging: Option<(&std::path::Path, &std::path::Path)>,
) -> String {
    use sha2::{Digest, Sha256};
    let mut entries: Vec<_> = jobs
        .iter()
        .map(|job| {
            let mut hash = Sha256::new();
            // 只有临时版本目录里的任务改用最终路径，库和资源仍按实际路径区分。
            let logical = staging.and_then(|(dir, target)| {
                job.path
                    .strip_prefix(dir)
                    .ok()
                    .map(|relative| target.join(relative))
            });
            for field in [
                logical
                    .as_ref()
                    .unwrap_or(&job.path)
                    .as_os_str()
                    .as_encoded_bytes(),
                job.url.as_bytes(),
                job.hash.as_deref().unwrap_or_default().as_bytes(),
            ] {
                hash.update((field.len() as u64).to_le_bytes());
                hash.update(field);
            }
            hash.update(job.size.to_le_bytes());
            hash.finalize()
        })
        .collect();
    entries.sort_unstable();
    let mut hash = Sha256::new();
    for entry in entries {
        hash.update(entry);
    }
    format!(
        "{}.json",
        crate::utils::file_utils::digest_to_hex(&hash.finalize())
    )
}

fn filter_verified(
    jobs: &mut Vec<DownloadJob>,
    verified: &std::collections::HashSet<usize>,
    snapshot: &mut DownloadState,
) -> (u64, u64) {
    // 以当前清单的磁盘校验重建状态；Range 被接受后 file.rs 会计入真实偏移。
    snapshot.reset();
    let mut bytes = 0;
    let mut index = 0;
    jobs.retain(|job| {
        let done = verified.contains(&index);
        index += 1;
        if done {
            snapshot.mark_completed(job.url.clone());
            bytes += job.size;
        }
        !done
    });
    (verified.len() as u64, bytes)
}

/// 预校验：把已在盘上的文件先核一遍，通过的从待下载列表里拿掉
///
/// 不占下载槽位——几百个资源文件里若有大半已存在，混在下载里等于用槽位做纯读盘。
/// 核不过的留在列表里交给 `download_file` 重下，那种情况会多算一遍哈希，但损坏文件本来就是少数
async fn preverify_existing(
    jobs: &[DownloadJob],
    state: &Arc<AtomicBool>,
    global_cancel: &Arc<AtomicBool>,
) -> std::collections::HashSet<usize> {
    let candidates: Vec<_> = jobs
        .iter()
        .cloned()
        .enumerate()
        .filter(|(_, job)| job.path.is_file())
        .collect();

    if candidates.is_empty() {
        return std::collections::HashSet::new();
    }

    // 只用来读盘算哈希，与下载槽位无关；并行度过高反而互相抢 IO
    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4)
        .clamp(1, 4);

    // 分片大小按并行度切，但同时只保留 workers 个哈希任务在跑
    let mut chunks = candidates
        .chunks(candidates.len().div_ceil(workers).max(1))
        .map(|chunk| chunk.to_vec());
    let mut tasks = tokio::task::JoinSet::new();
    let mut verified = std::collections::HashSet::new();

    loop {
        while tasks.len() < workers {
            if !state.load(Ordering::Acquire) || global_cancel.load(Ordering::Acquire) {
                tasks.abort_all();
                debug!("预校验已取消，跳过剩余文件");
                return verified;
            }
            let Some(chunk) = chunks.next() else { break };
            tasks.spawn_blocking(move || {
                chunk
                    .into_iter()
                    .filter(|(_, job)| {
                        crate::utils::file_utils::verify_file(
                            &job.path,
                            job.hash.as_deref(),
                            job.size,
                        )
                        .unwrap_or(false)
                    })
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>()
            });
        }

        // 各分片独立跑完，不能因为一个失败就丢掉其他分片的结果
        match tasks.join_next().await {
            Some(Ok(indices)) => verified.extend(indices),
            Some(Err(e)) => warn!("预校验任务异常终止: {}", e),
            None => break,
        }
    }
    debug!("预校验通过 {} 个已在盘上的文件", verified.len());
    verified
}

/// 超过阈值的算大文件，单独用一个较小的池子限流
const LARGE_FILE_BYTES: u64 = 8 * 1024 * 1024;

fn is_large_file(job: &DownloadJob) -> bool {
    job.size >= LARGE_FILE_BYTES
}

fn spawn_progress_reporter(
    bytes_downloaded: Arc<AtomicU64>,
    bytes_since_last: Arc<AtomicU64>,
    state: Arc<AtomicBool>,
    window: Window,
    total_size: u64,
) -> tauri::async_runtime::JoinHandle<()> {
    let (owner, operation_id) = progress_context();
    let report_interval = Duration::from_millis(200);

    async_runtime::spawn(async move {
        while state.load(Ordering::Acquire) {
            tokio::time::sleep(report_interval).await;
            if !state.load(Ordering::Acquire) {
                break;
            }

            let current_bytes = bytes_downloaded.load(Ordering::Relaxed);
            let bytes_since = bytes_since_last.swap(0, Ordering::Relaxed);

            if bytes_since == 0 {
                continue;
            }

            let speed = (bytes_since as f64 / 1024.0) / report_interval.as_secs_f64();
            let progress_percent = if total_size > 0 {
                (current_bytes as f64 / total_size as f64 * 100.0).round() as u8
            } else {
                0
            };

            let progress = DownloadProgress {
                owner: owner.clone(),
                operation_id: operation_id.clone(),
                bytes_downloaded: current_bytes,
                total_bytes: total_size,
                speed,
                status: DownloadStatus::Downloading,
                percent: progress_percent,
                error: None,
            };
            let _ = window.emit("download-progress", &progress);
        }
    })
}

fn spawn_state_saver(
    download_state: Arc<Mutex<DownloadState>>,
    state_file: std::path::PathBuf,
    running: Arc<AtomicBool>,
    done: Arc<tokio::sync::Notify>,
) -> tauri::async_runtime::JoinHandle<()> {
    let save_interval = Duration::from_secs(30);

    async_runtime::spawn(async move {
        while running.load(Ordering::Acquire) {
            tokio::select! {
                _ = done.notified() => break,
                _ = tokio::time::sleep(save_interval) => {}
            }
            if !running.load(Ordering::Acquire) {
                break;
            }

            // 同上：锁内只序列化，落盘在锁外
            let pending_json = {
                let mut state = download_state.lock().await;
                if state.dirty {
                    let json = state.to_json().ok();
                    if json.is_some() {
                        state.mark_saved();
                    }
                    json
                } else {
                    None
                }
            };

            let Some(json) = pending_json else { continue };
            let target = state_file.clone();
            match tokio::task::spawn_blocking(move || std::fs::write(&target, json)).await {
                Ok(Ok(())) => debug!("Download state saved to {}", state_file.display()),
                Ok(Err(e)) => warn!("Failed to save download state: {}", e),
                Err(e) => warn!("Download state save task failed: {}", e),
            }
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn spawn_download_task(
    job: DownloadJob,
    http: reqwest::Client,
    state: Arc<AtomicBool>,
    global_cancel: Arc<AtomicBool>,
    files_downloaded: Arc<AtomicU64>,
    bytes_downloaded: Arc<AtomicU64>,
    bytes_since_last: Arc<AtomicU64>,
    error_occurred: Arc<tokio::sync::Mutex<Option<String>>>,
    download_state: Arc<Mutex<DownloadState>>,
    semaphore: Arc<tokio::sync::Semaphore>,
) -> tauri::async_runtime::JoinHandle<Result<(), LauncherError>> {
    async_runtime::spawn(async move {
        if !state.load(Ordering::Acquire) || global_cancel.load(Ordering::Acquire) {
            return Ok::<(), LauncherError>(());
        }

        {
            let mut state = download_state.lock().await;
            state.start_download(job.url.clone(), job.path.clone());
        }

        let mut current_job_error: Option<LauncherError> = None;
        let mut job_succeeded = false;

        const MAX_JOB_RETRIES: usize = 5;
        for retry in 0..MAX_JOB_RETRIES {
            if !state.load(Ordering::Acquire) || global_cancel.load(Ordering::Acquire) {
                break;
            }

            // 许可逐次重试各自申请：以前在循环外拿一次，一个持续失败的文件会
            // 连着槽位睡满 1+2+4+8=15 秒退避，小文件池很容易被几个坏文件整个占死
            let permit = match semaphore.clone().acquire_owned().await {
                Ok(permit) => permit,
                Err(_) => break,
            };
            if !state.load(Ordering::Acquire) || global_cancel.load(Ordering::Acquire) {
                drop(permit);
                break;
            }

            // 每次重试从候选链的下一个源开始：首个源持续坏掉时不会每次都先等它超时，
            // download_file 内部还会继续尝试其余备用地址
            let current_url = job.url_for_attempt(retry);

            let attempt_str = if retry == 0 {
                "attempt 1".to_string()
            } else {
                format!("retry {}/{}", retry, MAX_JOB_RETRIES - 1)
            };
            debug!("Downloading file: {} ({})", current_url, attempt_str);

            let result = download_file(
                &http,
                &job,
                current_url,
                &state,
                &global_cancel,
                &bytes_downloaded,
                &bytes_since_last,
            )
            .await;
            // 先还槽位再决定要不要退避，退避期间不再占着并发名额
            drop(permit);

            match result {
                Ok(_) => {
                    files_downloaded.fetch_add(1, Ordering::Relaxed);
                    current_job_error = None;
                    job_succeeded = true;
                    break;
                }
                Err(e) => {
                    if e.is_cancelled() {
                        break;
                    }
                    warn!("Download failed: {} ({}) - {}", current_url, attempt_str, e);
                    current_job_error = Some(e);
                    if retry < MAX_JOB_RETRIES - 1 {
                        let backoff = Duration::from_secs(1 << retry);
                        debug!("Waiting {:?} before next attempt", backoff);
                        tokio::time::sleep(backoff).await;
                    }
                }
            }
        }

        {
            let mut state = download_state.lock().await;
            if job_succeeded {
                state.mark_completed(job.url.clone());
            } else {
                state.mark_failed(job.url.clone());
                if let Some(e) = current_job_error {
                    let mut error_guard = error_occurred.lock().await;
                    if error_guard.is_none() {
                        *error_guard = Some(e.to_string());
                    }
                }
            }
            state.finish_download(&job.url);
        }

        Ok::<(), LauncherError>(())
    })
}

fn emit_cancelled_progress(window: &Window, bytes: u64, total: u64) {
    let percent = if total > 0 {
        (bytes as f64 / total as f64 * 100.0).round() as u8
    } else {
        0
    };

    let (owner, operation_id) = progress_context();
    let _ = window.emit(
        "download-progress",
        &DownloadProgress {
            owner,
            operation_id,
            bytes_downloaded: bytes,
            total_bytes: total,
            speed: 0.0,
            status: DownloadStatus::Cancelled,
            percent,
            error: None,
        },
    );
}

fn emit_error_progress(window: &Window, bytes: u64, total: u64, error_msg: &str) {
    let percent = if total > 0 {
        (bytes as f64 / total as f64 * 100.0).round() as u8
    } else {
        0
    };

    let (owner, operation_id) = progress_context();
    let _ = window.emit(
        "download-progress",
        &DownloadProgress {
            owner,
            operation_id,
            bytes_downloaded: bytes,
            total_bytes: total,
            speed: 0.0,
            status: DownloadStatus::Error,
            percent,
            error: Some(error_msg.to_string()),
        },
    );
}

fn emit_completed_progress(window: &Window, bytes: u64, total: u64) {
    let (owner, operation_id) = progress_context();
    let _ = window.emit(
        "download-progress",
        &DownloadProgress {
            owner,
            operation_id,
            bytes_downloaded: bytes,
            total_bytes: total,
            speed: 0.0,
            status: DownloadStatus::Completed,
            percent: 100,
            error: None,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{CancelSlot, order_jobs_for_dispatch};
    use crate::models::DownloadJob;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;
    fn job(size: u64) -> DownloadJob {
        DownloadJob {
            url: format!("https://example.com/{size}"),
            fallback_urls: Vec::new(),
            path: PathBuf::from(format!("{size}.jar")),
            size,
            hash: None,
        }
    }

    #[tokio::test]
    async fn resume_checks_each_target_even_for_identical_urls() {
        let dir = tempfile::tempdir().unwrap();
        let mut jobs = vec![job(3); 4];
        for (i, data) in ["abc", "abd", "a"].iter().enumerate() {
            jobs[i].path = dir.path().join(i.to_string());
            std::fs::write(&jobs[i].path, data).unwrap();
            jobs[i].hash = Some("a9993e364706816aba3e25717850c26c9cd0d89d".into());
        }
        jobs[3].path = dir.path().join("missing");
        let verified = super::preverify_existing(
            &jobs,
            &super::Arc::new(super::AtomicBool::new(true)),
            &super::Arc::new(super::AtomicBool::new(false)),
        )
        .await;
        let mut snapshot = super::DownloadState::new();
        snapshot.mark_completed(jobs[0].url.clone());
        snapshot.mark_completed("stale".into());
        snapshot.mark_failed("previous".into());
        snapshot.update_partial("stale".into(), 999);
        assert_eq!(
            super::filter_verified(&mut jobs, &verified, &mut snapshot),
            (1, 3)
        );
        assert!(!snapshot.is_completed("stale"));
        assert!(snapshot.failed_files.is_empty());
        assert!(snapshot.partial_downloads.is_empty());
        assert_eq!(jobs.len(), 3);
        assert_eq!(jobs[0].path, dir.path().join("1"));
    }

    #[test]
    fn manifest_is_stable_and_scoped_to_content_and_target() {
        let mut jobs = vec![job(1), job(2)];
        let name = super::manifest_name(&jobs, None);
        jobs.reverse();
        assert_eq!(name, super::manifest_name(&jobs, None));
        jobs[0].hash = Some("changed".into());
        assert_ne!(name, super::manifest_name(&jobs, None));
        jobs[0].hash = None;
        jobs[0].path = "other.jar".into();
        assert_ne!(name, super::manifest_name(&jobs, None));
    }

    #[test]
    fn retries_share_manifest_only_for_the_same_final_target() {
        let versions = tempfile::tempdir().unwrap();
        let target = versions.path().join("1.20.1");
        let key = |dest: &std::path::Path| {
            let stage = tempfile::tempdir_in(versions.path()).unwrap();
            let mut client = job(1024);
            client.path = stage.path().join("1.20.1.jar");
            super::manifest_name(&[client, job(3)], Some((stage.path(), dest)))
        };
        let mut installed = job(1024);
        installed.path = target.join("1.20.1.jar");
        let expected = super::manifest_name(&[installed, job(3)], None);
        assert_eq!(key(&target), expected);
        assert_eq!(key(&target), expected);
        assert_ne!(key(&versions.path().join("alias")), expected);
    }

    #[test]
    fn cancelled_or_partially_dispatched_batch_cannot_succeed() {
        let flag = super::AtomicBool::new(false);
        assert!(super::ensure_complete(&flag, 1, 0, 0).is_err());
        assert!(super::ensure_complete(&flag, 1, 1, 1).is_err());
        assert!(super::ensure_complete(&flag, 1, 1, 0).is_ok());
        flag.store(true, Ordering::Release);
        for completed in [0, 1] {
            assert!(
                super::ensure_complete(&flag, 1, completed, 0)
                    .unwrap_err()
                    .is_cancelled()
            );
        }
    }

    #[test]
    fn cancellation_is_scoped_to_one_operation() {
        let a = CancelSlot::new();
        let b = CancelSlot::new();
        let active = a.start().unwrap();
        let other = b.start().unwrap();
        let nested = a.current().unwrap();
        a.cancel();
        assert!(a.start().is_err());
        assert!(nested.load(Ordering::Acquire));
        assert!(!other.load(Ordering::Acquire));
        drop(active);
        drop(nested);
        assert!(!a.start().unwrap().load(Ordering::Acquire));
    }
    #[test]
    fn test_order_jobs_dispatches_largest_first() {
        let mut jobs = vec![job(10), job(500), job(0), job(100)];
        order_jobs_for_dispatch(&mut jobs);
        let sizes: Vec<u64> = jobs.iter().map(|job| job.size).collect();
        assert_eq!(sizes, vec![500, 100, 10, 0]);
    }
}
