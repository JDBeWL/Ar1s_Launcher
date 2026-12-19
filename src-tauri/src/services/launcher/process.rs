//! 游戏进程监控与退出诊断。
//!
//! 跟踪子进程状态，采集标准输出和错误输出，并在退出后结合本次运行的报告记录启动结果。

use super::crash_diagnosis::{self, LaunchContext};
use crate::errors::LauncherError;
use crate::services::instance::sessions::Marker;
use crate::services::instance_logs::{self, LaunchFinish};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tauri::Emitter;

// 正常关窗保留管道读取、运行锁和退出归档，最后一局收尾后再退出。
static MONITORS: AtomicUsize = AtomicUsize::new(0);
pub(crate) fn monitoring() -> bool {
    MONITORS.load(Ordering::SeqCst) > 0
}

struct Monitor;
impl Monitor {
    fn start() -> Self {
        MONITORS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}
impl Drop for Monitor {
    fn drop(&mut self) {
        MONITORS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// 超过此时长仅发出提醒，监控线程仍需等待进程退出。
const MAX_GAME_RUNTIME: Duration = Duration::from_secs(24 * 60 * 60);

/// 子进程退出后，其后代仍可能持有管道写端，因此只在有限时间内等待输出读取结束。
const READER_DRAIN_WAIT: Duration = Duration::from_secs(2);

/// 限制每次运行保留的日志正文大小，避免长期运行的游戏持续占用更多内存。
const MAX_CAPTURED_BYTES: usize = 4 * 1024 * 1024;

/// 保留能放入剩余容量的完整日志行，另行统计超出容量的行数。
pub struct OutputCapture {
    lines: Vec<String>,
    bytes: usize,
    cap: usize,
    dropped: usize,
}

impl Default for OutputCapture {
    fn default() -> Self {
        Self::with_cap(MAX_CAPTURED_BYTES)
    }
}

impl OutputCapture {
    pub fn with_cap(cap: usize) -> Self {
        Self {
            lines: Vec::new(),
            bytes: 0,
            cap,
            dropped: 0,
        }
    }

    pub fn push(&mut self, line: String) {
        if self.bytes + line.len() > self.cap {
            self.dropped += 1;
            return;
        }
        self.bytes += line.len();
        self.lines.push(line);
    }

    /// 返回已收集的输出，超出容量时在末尾附加丢弃的行数。
    pub fn finish(&self) -> Vec<String> {
        let mut out = self.lines.clone();
        if self.dropped > 0 {
            out.push(format!(
                "… 输出达到 {} 字节上限，另有 {} 行未收集",
                self.cap, self.dropped
            ));
        }
        out
    }
}

/// 生成供日志和事件使用的参数视图，遮蔽独立或内联传递的访问令牌与会话凭据。
fn redacted_args(args: &[String]) -> Vec<&str> {
    let mut out = Vec::with_capacity(args.len());
    let mut mask_next = false;

    for arg in args {
        if mask_next {
            out.push("***");
            mask_next = false;
        } else if arg == "--accessToken" || arg == "--session" {
            out.push(arg);
            mask_next = true;
        } else if arg.starts_with("token:") || arg.starts_with("--session=") {
            out.push("***");
        } else if arg.starts_with("--accessToken=") {
            out.push("--accessToken=***");
        } else {
            out.push(arg);
        }
    }

    out
}

struct LaunchHistory {
    marker: Option<Marker>,
    _monitor: Monitor,
    instance_dir: PathBuf,
    record_id: Option<i64>,
    started_at_ms: i64,
}

fn finish_launch_history(
    history: &LaunchHistory,
    output: &[String],
    exit_code: Option<i32>,
    duration_secs: u64,
    crash_report: Option<String>,
) {
    let Some(record_id) = history.record_id else {
        return;
    };
    instance_logs::record_launch_finished(LaunchFinish {
        instance_dir: history.instance_dir.clone(),
        output,
        history_id: record_id,
        started_at_ms: history.started_at_ms,
        exit_code,
        duration_secs,
        crash_report,
    });
}

/// 创建游戏进程并将运行锁移交给后台监控线程，成功返回时游戏窗口可能尚未出现。
/// 如果无法登记仍在运行的进程，则尝试终止并回收该子进程后返回错误。
pub fn spawn_and_monitor_process(
    java_path: &str,
    final_args: Vec<String>,
    working_dir: &Path,
    instance_dir: PathBuf,
    launch_ctx: LaunchContext,
    window: tauri::Window,
    run_lock: crate::services::instance::RunLocks,
) -> Result<(), LauncherError> {
    let mut command = Command::new(java_path);
    if cfg!(windows)
        && final_args
            .iter()
            .map(|a| a.encode_utf16().count() + 3)
            .sum::<usize>()
            > 30000
        && let Some(i) = final_args
            .iter()
            .position(|a| matches!(a.as_str(), "-cp" | "-classpath" | "--class-path"))
        && let Some(cp) = final_args.get(i + 1)
    {
        command
            .env("CLASSPATH", cp)
            .args(&final_args[..i])
            .args(&final_args[i + 2..]);
    } else {
        command.args(&final_args);
    }
    command.current_dir(working_dir);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }

    let display_command = format!("{} {}", java_path, redacted_args(&final_args).join(" "));
    let _ = window.emit("log-debug", format!("最终启动命令: {}", display_command));
    window.emit("launch-command", display_command)?;

    let monitor = Monitor::start();
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let pid = child.id();
    let marker = match Marker::register(&instance_dir, run_lock.1.is_some(), pid) {
        Ok(marker) => Some(marker),
        Err(_) if child.try_wait()?.is_some() => None,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    };
    let _ = window.emit("log-debug", format!("游戏进程已启动，PID: {}", pid));

    // 进程创建后，即使窗口无法接收事件也要继续监控并持有运行锁。
    let _ = window.emit(
        "minecraft-launched",
        format!("游戏进程已启动，PID: {}", pid),
    );

    // Windows 可通过进程窗口判断就绪状态。其他平台在进程创建后即报告 running。
    emit_process(
        &window,
        pid,
        &launch_ctx.version_id,
        if cfg!(windows) { "waiting" } else { "running" },
    );
    let started_at_ms = super::now_millis();
    let history = LaunchHistory {
        marker,
        _monitor: monitor,
        record_id: instance_logs::record_launch_started(&instance_dir, started_at_ms),
        instance_dir,
        started_at_ms,
    };

    spawn_monitor_thread(
        child,
        window,
        pid,
        working_dir.to_path_buf(),
        history,
        launch_ctx,
        run_lock,
    );

    Ok(())
}

fn emit_process(window: &tauri::Window, pid: u32, instance: &str, state: &str) {
    let _ = window.emit(
        "minecraft-process",
        serde_json::json!({"pid":pid, "instance":instance, "state":state}),
    );
}

#[cfg(windows)]
fn has_game_window(pid: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
        },
    };
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
        let mut owner = 0;
        // SAFETY: EnumWindows calls synchronously with the address of our stack-local target.
        unsafe {
            let target = &mut *(data as *mut u32);
            GetWindowThreadProcessId(hwnd, &mut owner);
            if owner == *target && IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
                *target = 0;
                return 0;
            }
        }
        1
    }
    let mut target = pid;
    // SAFETY: EnumWindows 同步调用 visit，target 在整个枚举期间有效，回调不会保留其地址。
    unsafe {
        EnumWindows(Some(visit), (&mut target as *mut u32) as LPARAM);
    }
    target == 0
}

fn spawn_monitor_thread(
    mut child: Child,
    window: tauri::Window,
    pid: u32,
    working_dir: std::path::PathBuf,
    history: LaunchHistory,
    launch_ctx: crash_diagnosis::LaunchContext,
    run_lock: crate::services::instance::RunLocks,
) {
    let stdout = child.stdout.take().expect("Failed to open stdout");
    let stderr = child.stderr.take().expect("Failed to open stderr");

    let captured: Arc<Mutex<OutputCapture>> = Arc::new(Mutex::new(OutputCapture::default()));

    // 读线程在管道 EOF 后各减一，监控线程等它归零再取诊断缓冲；
    // 进程秒退时管道里还压着最后几行报错，提前取走会让崩溃弹窗缺尾部输出
    let readers_remaining = Arc::new(AtomicUsize::new(2));
    spawn_output_reader(
        BufReader::new(stdout),
        captured.clone(),
        readers_remaining.clone(),
    );
    spawn_output_reader(
        BufReader::new(stderr),
        captured.clone(),
        readers_remaining.clone(),
    );

    std::thread::spawn(move || {
        let start_time = Instant::now();
        #[cfg(windows)]
        let mut waiting = true;
        let result = wait_for_game_exit(
            &mut child,
            MAX_GAME_RUNTIME,
            || {
                #[cfg(windows)]
                if waiting && has_game_window(pid) {
                    waiting = false;
                    emit_process(&window, pid, &launch_ctx.version_id, "running");
                }
            },
            || {
                let _ = window.emit(
                    "log-warning",
                    format!(
                        "游戏进程 (PID: {pid}) 运行超过 {} 小时，仍将监控至游戏退出",
                        MAX_GAME_RUNTIME.as_secs() / 3600
                    ),
                );
            },
        );

        match result {
            Ok(status) => {
                wait_for_readers(&readers_remaining, READER_DRAIN_WAIT);
                let lines = captured.lock().map(|buf| buf.finish()).unwrap_or_default();
                let elapsed = start_time.elapsed();
                handle_process_exit(
                    status,
                    &window,
                    &lines,
                    &working_dir,
                    &launch_ctx,
                    &history,
                    elapsed.as_secs(),
                );
            }
            Err(ref e) => {
                finish_launch_history(&history, &[], None, start_time.elapsed().as_secs(), None);
                let _ = window.emit("log-error", format!("监控游戏进程时出错: {}", e));
                let _ = window.emit("minecraft-error", format!("监控游戏进程时出错: {}", e));
            }
        }
        // 监控异常不代表游戏已经退出。保留会话标记，后续操作仍可核验进程身份。
        if result.is_ok()
            && let Some(marker) = history.marker
        {
            marker.finish();
        }
        // 先完成历史记录并释放运行锁，再发送监控结束事件。
        drop(run_lock);
        emit_process(&window, pid, &launch_ctx.version_id, "stopped");
    });
}

/// 以非阻塞方式写入诊断缓冲，锁不可用时跳过该行，保持子进程输出管道畅通。
fn push_line(captured: &Mutex<OutputCapture>, line: &str) {
    if let Ok(mut buf) = captured.lock() {
        buf.push(line.to_string());
    }
}

fn spawn_output_reader(
    reader: impl BufRead + Send + 'static,
    captured: Arc<Mutex<OutputCapture>>,
    remaining: Arc<AtomicUsize>,
) {
    std::thread::spawn(move || {
        // 读到 EOF 为止：进程秒退时管道里还压着最后几行报错，提前 break 会让崩溃弹窗没有输出
        for line in reader.split(b'\n') {
            let Ok(mut bytes) = line else { break };
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
            push_line(&captured, &String::from_utf8_lossy(&bytes));
        }
        remaining.fetch_sub(1, Ordering::SeqCst);
    });
}

fn wait_for_readers(remaining: &AtomicUsize, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while remaining.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    remaining.load(Ordering::SeqCst) == 0
}

fn wait_for_process_with_timeout(
    child: &mut Child,
    timeout: Duration,
    mut tick: impl FnMut(),
) -> Result<Option<ExitStatus>, std::io::Error> {
    let start = Instant::now();

    loop {
        match child.try_wait()? {
            Some(status) => return Ok(Some(status)),
            None => {
                tick();
                if start.elapsed() > timeout {
                    return Ok(None);
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
}

/// 到达提醒时间后继续等待。由调用者持锁直到历史写回完成。
fn wait_for_game_exit(
    child: &mut Child,
    timeout: Duration,
    tick: impl FnMut(),
    on_timeout: impl FnOnce(),
) -> Result<ExitStatus, std::io::Error> {
    match wait_for_process_with_timeout(child, timeout, tick)? {
        Some(status) => Ok(status),
        None => {
            on_timeout();
            child.wait()
        }
    }
}

/// 只认本次运行之后写下的 hs_err，上次崩溃留下的那份不能当本次证据
fn find_hs_err_log(working_dir: &Path, launched_after: SystemTime) -> Option<String> {
    if let Ok(entries) = fs::read_dir(working_dir) {
        let mut latest: Option<(std::time::SystemTime, String)> = None;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with("hs_err_pid")
                && name_str.ends_with(".log")
                && let Ok(metadata) = entry.metadata()
                && let Ok(modified) = metadata.modified()
            {
                if modified < launched_after {
                    continue;
                }
                if latest.as_ref().is_none_or(|(t, _)| modified > *t)
                    && let Ok(content) = fs::read_to_string(entry.path())
                {
                    latest = Some((modified, content));
                }
            }
        }
        return latest.map(|(_, content)| content);
    }
    None
}

/// 本次运行写下的崩溃报告。关闭看门狗会先把报告落盘，再 `System.exit(-8)`
fn find_new_crash_report(
    working_dir: &Path,
    launched_after: SystemTime,
) -> Option<(std::path::PathBuf, String)> {
    let mut latest: Option<(SystemTime, std::path::PathBuf, String)> = None;

    for entry in fs::read_dir(working_dir.join("crash-reports"))
        .ok()?
        .flatten()
    {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with("crash-") || !name_str.ends_with(".txt") {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        if modified < launched_after {
            continue;
        }
        if latest
            .as_ref()
            .is_some_and(|(time, _, _)| modified <= *time)
        {
            continue;
        }
        let path = entry.path();
        if let Ok(content) = fs::read_to_string(&path) {
            latest = Some((modified, path, content));
        }
    }

    latest.map(|(_, path, content)| (path, content))
}

/// 26.3 起客户端退出阶段卡住 15 秒，游戏会写这份报告并主动结束进程
fn is_client_shutdown_watchdog(report: &str) -> bool {
    report.contains("Watchdog (Client shutdown")
}

/// 退出码留在诊断和日志里，通知文案只给人看
fn exit_message(exit_code: Option<i32>) -> String {
    match exit_code {
        Some(0) => "游戏已退出".to_string(),
        Some(code) => format!("游戏异常退出（代码 {}）", code),
        None => "游戏已退出（状态未知）".to_string(),
    }
}

/// hs_err 全文几十 KB，报告里只留头部这些行
const HS_ERR_MAX_LINES: usize = 200;

fn handle_process_exit(
    status: ExitStatus,
    window: &tauri::Window,
    output_lines: &[String],
    working_dir: &Path,
    launch_ctx: &LaunchContext,
    history: &LaunchHistory,
    runtime_secs: u64,
) {
    let launched_at =
        SystemTime::UNIX_EPOCH + Duration::from_millis(history.started_at_ms.max(0) as u64);
    let exit_code = status.code();
    let _ = window.emit(
        "log-debug",
        format!("游戏进程退出，状态码: {:?}", exit_code),
    );

    let mut message = exit_message(exit_code);
    let mut crash_report_name = None;

    if exit_code.unwrap_or(-1) != 0 {
        // 关闭看门狗是玩家点了退出之后收尾超时，不是启动崩溃：弹“启动失败”会冤到模组
        let new_crash_report = find_new_crash_report(working_dir, launched_at);
        crash_report_name = new_crash_report
            .as_ref()
            .and_then(|(path, _)| path.file_name().and_then(|name| name.to_str()))
            .map(str::to_string);
        let shutdown_watchdog = new_crash_report
            .as_ref()
            .is_some_and(|(_, report)| is_client_shutdown_watchdog(report));

        if shutdown_watchdog {
            if let Some((path, _)) = &new_crash_report {
                let _ = window.emit(
                    "log-warning",
                    format!(
                        "游戏关闭超时，已被客户端看门狗结束（常见于模组残留的非 daemon 线程）；崩溃报告: {}",
                        path.display()
                    ),
                );
            }
            message = "游戏已退出（关闭超时，已被游戏自身的看门狗结束；通常是模组残留线程导致）"
                .to_string();
        } else {
            let hs_err = find_hs_err_log(working_dir, launched_at).map(|text| {
                let total = text.lines().count();
                let mut head = text
                    .lines()
                    .take(HS_ERR_MAX_LINES)
                    .collect::<Vec<_>>()
                    .join("\n");
                if total > HS_ERR_MAX_LINES {
                    head.push_str("\n… hs_err 其余部分见工作目录里的原文件");
                }
                head
            });

            let mut ctx = launch_ctx.clone();
            ctx.runtime_secs = Some(runtime_secs);

            let report_path = new_crash_report
                .as_ref()
                .map(|(path, _)| path.to_string_lossy().to_string());
            let report_evidence = new_crash_report.as_ref().and_then(|(_, text)| {
                report_path
                    .as_deref()
                    .map(|path| crash_diagnosis::CrashReportEvidence { path, text })
            });

            let mut diagnosis = crash_diagnosis::diagnose_with_crash_report(
                exit_code,
                output_lines,
                &ctx,
                hs_err.as_deref(),
                report_evidence,
            );
            let broken = history
                .instance_dir
                .parent()
                .and_then(Path::parent)
                .and_then(|root| {
                    crate::services::loaders::artifacts::missing(root, &ctx.version_id).ok()
                })
                .unwrap_or_default();
            if broken.is_empty() {
                attach_suggested_java(&mut diagnosis, &ctx);
            } else {
                crash_diagnosis::loader_failure(&mut diagnosis, broken);
            }
            let _ = window.emit("minecraft-crash", &diagnosis);
        }
    }

    finish_launch_history(
        history,
        output_lines,
        exit_code,
        runtime_secs,
        crash_report_name,
    );

    let _ = window.emit("minecraft-exited", message);
}

/// 只在「本次 Java 太新」的崩溃里才值得往更老的版本退
fn suggests_lower_java(diagnosis: &crash_diagnosis::CrashDiagnosis) -> bool {
    use crash_diagnosis::FindingKind;

    let points_to_newer = diagnosis.findings.iter().any(|finding| {
        matches!(
            finding.kind,
            FindingKind::JavaVersion
                | FindingKind::ClassReaderTooOld
                | FindingKind::SecurityManager
        )
    });
    let points_to_older = diagnosis
        .findings
        .iter()
        .any(|finding| finding.kind == FindingKind::ClassVersion);

    points_to_newer && !points_to_older
}

/// 判据没有允许的候选时，退而求其次找一份低于下限的 Java；仅用于展示“尝试”按钮
fn choose_lower_java<'a>(
    req: &super::java_requirement::JavaRequirement,
    candidates: &'a [super::java::JavaCandidate],
    used: u32,
) -> Option<&'a super::java::JavaCandidate> {
    if used <= req.min {
        return None;
    }

    candidates
        .iter()
        .filter(|candidate| candidate.version < req.min && candidate.version < used)
        .min_by(|a, b| {
            b.version
                .cmp(&a.version)
                .then_with(|| a.arch.rank().cmp(&b.arch.rank()))
                .then_with(|| a.is_ea.cmp(&b.is_ea))
                .then_with(|| a.path.cmp(&b.path))
        })
}

/// 为与 Java 相关的崩溃选择另一条本机 JVM 路径，优先提供符合实例要求的候选。
fn attach_suggested_java(diagnosis: &mut crash_diagnosis::CrashDiagnosis, ctx: &LaunchContext) {
    let java_related = diagnosis.findings.iter().any(|finding| {
        matches!(
            finding.kind,
            crash_diagnosis::FindingKind::JavaVersion
                | crash_diagnosis::FindingKind::ClassReaderTooOld
                | crash_diagnosis::FindingKind::ClassVersion
                | crash_diagnosis::FindingKind::SecurityManager
        )
    });
    if !java_related {
        return;
    }

    let Ok(config) = crate::services::config::load_config() else {
        return;
    };
    let game_dir = super::java::resolve_game_dir(&config.game_dir);
    let profile = super::java_requirement::analyze(&ctx.version_id, &game_dir);

    let mut candidates = super::java::collect_candidates(&config);
    candidates.retain(|candidate| candidate.path != ctx.used_java_path);

    if let Some(matched) = super::java::choose_java(&profile.requirement, &candidates) {
        diagnosis.suggested_java = Some(crash_diagnosis::SuggestedJava {
            path: matched.path,
            version: matched.version,
            below_requirement: false,
        });
        return;
    }

    // 仅在诊断指向 Java 版本过高且无兼容候选时提供低版本尝试，并标记其低于最低要求。
    if let Some(used) = ctx.used_java_version
        && suggests_lower_java(diagnosis)
        && let Some(fallback) = choose_lower_java(&profile.requirement, &candidates, used)
    {
        log::info!(
            "崩溃指向 Java 过新，额外建议尝试低于判据下限的 Java {} ({})",
            fallback.version,
            fallback.path
        );
        diagnosis.suggested_java = Some(crash_diagnosis::SuggestedJava {
            path: fallback.path.clone(),
            version: fallback.version,
            below_requirement: true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{
        OutputCapture, choose_lower_java, exit_message, find_hs_err_log, find_new_crash_report,
        is_client_shutdown_watchdog, redacted_args, wait_for_game_exit, wait_for_readers,
    };
    use crate::services::launcher::java::{JavaArch, JavaCandidate};
    use crate::services::launcher::java_requirement::JavaRequirement;
    use std::fs;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant, SystemTime};

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn cand(path: &str, version: u32, arch: JavaArch) -> JavaCandidate {
        JavaCandidate {
            path: path.to_string(),
            version,
            arch,
            is_ea: false,
            from_config: false,
        }
    }

    fn req(min: u32, target: u32) -> JavaRequirement {
        JavaRequirement {
            target,
            min,
            hard_max: None,
            reasons: Vec::new(),
        }
    }

    /// 21 没装、只装了 17 和 25，崩溃后应该建议退到 17 而不是无解
    #[test]
    fn test_lower_java_fallback_picks_the_highest_below_floor() {
        let candidates = vec![
            cand("C:/jdk8/bin/java.exe", 8, JavaArch::Bits64),
            cand("C:/jdk17/bin/java.exe", 17, JavaArch::Bits64),
            cand("C:/jdk25/bin/java.exe", 25, JavaArch::Bits64),
        ];

        let chosen = choose_lower_java(&req(21, 21), &candidates, 25).unwrap();

        assert_eq!(chosen.version, 17);
    }

    #[test]
    fn test_lower_java_fallback_only_when_current_is_above_floor() {
        let candidates = vec![cand("C:/jdk17/bin/java.exe", 17, JavaArch::Bits64)];

        assert!(choose_lower_java(&req(21, 21), &candidates, 21).is_none());
        assert!(choose_lower_java(&req(21, 21), &candidates, 17).is_none());
        assert!(choose_lower_java(&req(21, 21), &candidates, 26).is_some());
    }

    #[test]
    fn test_lower_java_fallback_prefers_64_bit() {
        let candidates = vec![
            cand("C:/jdk17-32/bin/java.exe", 17, JavaArch::Bits32),
            cand("C:/jdk17-64/bin/java.exe", 17, JavaArch::Bits64),
        ];

        let chosen = choose_lower_java(&req(21, 21), &candidates, 25).unwrap();

        assert!(chosen.path.contains("64"), "{}", chosen.path);
    }

    #[test]
    fn test_exit_message_never_leaks_debug_formatting() {
        assert_eq!(exit_message(Some(0)), "游戏已退出");
        assert_eq!(exit_message(Some(-8)), "游戏异常退出（代码 -8）");
        assert_eq!(exit_message(None), "游戏已退出（状态未知）");
        assert!(
            !exit_message(Some(0)).contains("Some"),
            "用户不该看到 Rust 的 Option 调试格式"
        );
    }

    fn write_hs_err(dir: &Path, name: &str, body: &str, age: Duration) -> std::io::Result<()> {
        let path = dir.join(name);
        fs::write(&path, body)?;
        let file = fs::OpenOptions::new().append(true).open(&path)?;
        file.set_modified(SystemTime::now() - age)
    }

    fn write_crash_report(
        dir: &Path,
        name: &str,
        body: &str,
        age: Duration,
    ) -> std::io::Result<()> {
        let reports = dir.join("crash-reports");
        fs::create_dir_all(&reports)?;
        let path = reports.join(name);
        fs::write(&path, body)?;
        let file = fs::OpenOptions::new().append(true).open(&path)?;
        file.set_modified(SystemTime::now() - age)
    }

    const SHUTDOWN_WATCHDOG_REPORT: &str = "\
---- Minecraft Crash Report ----
Description: Client shutdown from post-main

java.lang.Error: Watchdog (Client shutdown from post-main)
\tat net.minecraft.server.dedicated.ServerWatchdog.createWatchdogCrashReport(ServerWatchdog.java:83)";

    /// 26.3 的 ClientShutdownWatchdog 在关闭卡住 15 秒后写这份报告再 exit(-8)。
    /// 这是玩家点了退出之后的收尾超时，不能拿去当“启动失败”弹窗。
    #[test]
    fn test_new_shutdown_watchdog_report_is_recognized() {
        let dir = tempfile::TempDir::new().unwrap();
        write_crash_report(
            dir.path(),
            "crash-2026-10-18_22.35.26-client.txt",
            SHUTDOWN_WATCHDOG_REPORT,
            Duration::from_secs(1),
        )
        .unwrap();

        let launched = SystemTime::now() - Duration::from_secs(60);
        let (path, report) = find_new_crash_report(dir.path(), launched).expect("应当找到本次报告");
        assert!(path.ends_with("crash-2026-10-18_22.35.26-client.txt"));
        assert!(is_client_shutdown_watchdog(&report));
    }

    #[test]
    fn test_previous_crash_report_is_ignored() {
        let dir = tempfile::TempDir::new().unwrap();
        write_crash_report(
            dir.path(),
            "crash-old-client.txt",
            SHUTDOWN_WATCHDOG_REPORT,
            Duration::from_secs(3600),
        )
        .unwrap();

        let launched = SystemTime::now() - Duration::from_secs(60);
        assert_eq!(find_new_crash_report(dir.path(), launched), None);
    }

    #[test]
    fn test_launch_crash_report_is_not_mistaken_for_shutdown() {
        let dir = tempfile::TempDir::new().unwrap();
        write_crash_report(
            dir.path(),
            "crash-2026-10-18_22.35.26-client.txt",
            "---- Minecraft Crash Report ----\nDescription: Rendering overlay\n\njava.lang.NullPointerException: test",
            Duration::from_secs(1),
        )
        .unwrap();

        let launched = SystemTime::now() - Duration::from_secs(60);
        let (_, report) = find_new_crash_report(dir.path(), launched).expect("应当找到本次报告");
        assert!(!is_client_shutdown_watchdog(&report));
    }

    #[test]
    fn test_newest_crash_report_wins() {
        let dir = tempfile::TempDir::new().unwrap();
        write_crash_report(
            dir.path(),
            "crash-old-client.txt",
            "---- Minecraft Crash Report ----\nDescription: old",
            Duration::from_secs(120),
        )
        .unwrap();
        write_crash_report(
            dir.path(),
            "crash-new-client.txt",
            SHUTDOWN_WATCHDOG_REPORT,
            Duration::from_secs(1),
        )
        .unwrap();

        let launched = SystemTime::now() - Duration::from_secs(180);
        let (path, _) = find_new_crash_report(dir.path(), launched).expect("应当找到本次报告");
        assert!(path.ends_with("crash-new-client.txt"));
    }

    #[test]
    fn normal_close_waits_for_last_monitor() {
        let first = super::Monitor::start();
        let second = super::Monitor::start();
        drop(first);
        assert!(super::monitoring());
        drop(second);
        assert!(!super::monitoring());
    }

    #[test]
    fn test_run_lock_held_until_monitor_finishes() {
        let dir = tempfile::TempDir::new().unwrap();
        let lock_path = dir.path().join("run.lock");
        let lock =
            crate::utils::file_lock::acquire_shared(&lock_path, Duration::from_millis(50)).unwrap();

        #[cfg(windows)]
        let mut child = Command::new("ping")
            .args(["-n", "2", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        #[cfg(not(windows))]
        let mut child = Command::new("sleep")
            .arg("0.2")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();

        let status = wait_for_game_exit(&mut child, Duration::from_secs(10), || {}, || {}).unwrap();
        assert!(status.success());

        assert!(crate::utils::file_lock::acquire(&lock_path, Duration::ZERO).is_err());
        drop(lock);
        assert!(
            crate::utils::file_lock::acquire(&lock_path, Duration::from_millis(100)).is_ok(),
            "游戏进程已退出，运行锁仍被监控线程持有"
        );
    }

    #[test]
    fn test_find_hs_err_log_ignores_previous_runs() {
        let dir = tempfile::TempDir::new().unwrap();
        write_hs_err(
            dir.path(),
            "hs_err_pid111.log",
            "OLD",
            Duration::from_secs(3600),
        )
        .unwrap();
        write_hs_err(
            dir.path(),
            "hs_err_pid222.log",
            "FRESH",
            Duration::from_secs(1),
        )
        .unwrap();

        let launched = SystemTime::now() - Duration::from_secs(60);
        assert_eq!(
            find_hs_err_log(dir.path(), launched).as_deref(),
            Some("FRESH")
        );

        let future = SystemTime::now() + Duration::from_secs(3600);
        assert_eq!(
            find_hs_err_log(dir.path(), future),
            None,
            "上一次运行留下的 hs_err 不能当本次的证据"
        );
    }

    #[test]
    fn test_redacted_args_masks_token_after_flag() {
        let input = args(&[
            "--username",
            "Steve",
            "--accessToken",
            "SECRET",
            "--version",
            "1.20.4",
        ]);
        assert_eq!(
            redacted_args(&input),
            [
                "--username",
                "Steve",
                "--accessToken",
                "***",
                "--version",
                "1.20.4"
            ]
        );
    }

    #[test]
    fn test_redacted_args_masks_inline_token() {
        let input = args(&["--accessToken=SECRET", "--gameDir", "dir"]);
        assert_eq!(
            redacted_args(&input),
            ["--accessToken=***", "--gameDir", "dir"]
        );
        assert!(redacted_args(&Vec::new()).is_empty());
    }

    #[test]
    fn test_wait_for_readers_returns_once_both_pipes_are_drained() {
        let remaining = AtomicUsize::new(0);
        let start = Instant::now();

        assert!(wait_for_readers(&remaining, Duration::from_secs(1)));
        assert!(start.elapsed() < Duration::from_millis(200));
    }

    #[test]
    fn test_wait_for_readers_gives_up_after_the_deadline() {
        let remaining = AtomicUsize::new(1);
        let start = Instant::now();

        assert!(!wait_for_readers(&remaining, Duration::from_millis(60)));
        assert!(start.elapsed() >= Duration::from_millis(60));
    }

    #[test]
    fn test_capture_keeps_head_and_reports_the_overflow() {
        let mut cap = OutputCapture::with_cap(8);
        for _ in 0..3 {
            cap.push("abcd".to_string());
        }

        let lines = cap.finish();
        assert_eq!(lines.len(), 3, "最后一行是溢出说明");
        assert_eq!(lines[0], "abcd");
        assert!(lines[2].contains("另有 1 行未收集"));
    }

    #[test]
    fn review_timeout_keeps_run_lock_until_process_exit() {
        // 用当前测试程序模拟一个仍在运行的游戏，避免依赖 Java 和外部服务。
        const CHILD: &str = "AR1S_TEST_SLOW_GAME";
        if std::env::var_os(CHILD).is_some() {
            std::thread::sleep(Duration::from_secs(2));
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run.lock");
        let wait = Duration::from_millis(100);
        let lock = crate::utils::file_lock::acquire_shared(&path, wait).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("review_timeout_keeps_run_lock_until_process_exit")
            .env(CHILD, "1")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut warned = false;
        let status = wait_for_game_exit(
            &mut child,
            Duration::ZERO,
            || {},
            || {
                warned = true;
                assert!(matches!(
                    crate::utils::file_lock::acquire(&path, wait),
                    Err(crate::errors::LauncherError::Busy(_))
                ));
            },
        )
        .unwrap();
        assert!(warned && status.success());
        drop(lock);
        assert!(crate::utils::file_lock::acquire(&path, wait).is_ok());
    }

    #[test]
    fn review_diagnostic_tail_survives_non_utf8_line() {
        use std::sync::{Arc, Mutex};
        let captured = Arc::new(Mutex::new(OutputCapture::default()));
        let readers = Arc::new(AtomicUsize::new(1));
        let input = std::io::Cursor::new(b"start\n\xff\nCaused by: missing class\n");
        super::spawn_output_reader(input, captured.clone(), readers.clone());
        assert!(wait_for_readers(&readers, Duration::from_secs(2)));
        let lines = captured.lock().unwrap().finish();
        assert!(
            lines.iter().any(|line| line.contains("Caused by:")),
            "非 UTF-8 行之后的错误信息丢失，实际捕获 {lines:?}"
        );
    }
}
