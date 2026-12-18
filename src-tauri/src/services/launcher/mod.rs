//! Minecraft 启动流程模块
//!
//! 串起 token 刷新、隔离目录、natives 解压、classpath、参数拼装、Java 匹配与进程监控

mod arguments;
mod classpath;
pub mod crash_diagnosis;
pub mod isolation;
pub mod java;
pub mod java_requirement;
mod natives;
mod overrides;
mod process;
pub(crate) mod version_json;

use crate::errors::LauncherError;
use crate::models::LaunchOptions;
use crate::services::config::{
    acquire_auth_lock, load_config, reload_config_from_disk, update_config_async,
};
use crate::services::memory::{is_memory_setting_safe, plan_auto_memory, runtime_args};
use crate::utils::file_utils;
use log::{info, warn};
use std::path::PathBuf;
use tauri::Emitter;

pub use classpath::find_library_jar;

fn append_jvm(
    final_args: &mut Vec<String>,
    jvm_args: Vec<String>,
    lwjgl_lib_path: &str,
    explicit_gc: bool,
) {
    final_args.extend([
        format!("-Djava.library.path={}", lwjgl_lib_path),
        format!("-Dorg.lwjgl.librarypath={}", lwjgl_lib_path),
        "-Dfile.encoding=UTF-8".to_string(),
        "-Dorg.lwjgl.openal.mapping.use=false".to_string(),
    ]);
    if jvm_args
        .iter()
        .any(|a| a.starts_with("-Djava.library.path="))
    {
        final_args.retain(|a| !a.starts_with("-Djava.library.path="));
    }
    let has_dump = final_args
        .iter()
        .any(|a| a.starts_with("-XX:HeapDumpPath="));
    let has_native = final_args
        .iter()
        .any(|a| a == "--enable-native-access=ALL-UNNAMED");
    final_args.extend(
        jvm_args
            .into_iter()
            .filter(|a| {
                !(has_dump && a.starts_with("-XX:HeapDumpPath=")
                    || has_native && a == "--enable-native-access=ALL-UNNAMED")
            })
            .filter(|arg| !explicit_gc || !crate::services::memory::is_collector(arg)),
    );
}
#[test]
fn jvm_preserves_repeated_exports_and_user_dump() {
    let mut args = vec![
        "-XX:HeapDumpPath=user".into(),
        "--enable-native-access=ALL-UNNAMED".into(),
    ];
    append_jvm(
        &mut args,
        [
            "-Djava.library.path=profile",
            "-XX:HeapDumpPath=other",
            "--enable-native-access=ALL-UNNAMED",
            "--add-exports",
            "a",
            "--add-exports",
            "b",
        ]
        .map(String::from)
        .into(),
        "fallback",
        false,
    );
    for key in [
        "-Djava.library.path=",
        "-XX:HeapDumpPath=",
        "--enable-native-access=",
    ] {
        assert_eq!(args.iter().filter(|a| a.starts_with(key)).count(), 1);
    }
    assert!(args.contains(&"-Djava.library.path=profile".to_owned()));
    assert_eq!(args.iter().filter(|a| *a == "--add-exports").count(), 2);
}

fn ensure_classpath(args: &mut Vec<String>, classpath: String) {
    if !args.iter().any(|a| {
        matches!(a.as_str(), "-cp" | "-classpath" | "--class-path")
            || a.starts_with("--class-path=")
    }) {
        args.extend(["-cp".into(), classpath]);
    }
}

#[test]
fn classpath_only_added_when_missing() {
    let mut args = Vec::new();
    ensure_classpath(&mut args, "a.jar".into());
    ensure_classpath(&mut args, "a.jar".into());
    assert_eq!(args, ["-cp", "a.jar"]);
}

/// 毫秒时间戳，与 config::update_instance_last_played 用的是同一套口径
fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub async fn launch_minecraft(
    options: LaunchOptions,
    window: tauri::Window,
) -> Result<(), LauncherError> {
    let emit = |event: &str, msg: String| {
        let _ = window.emit(event, msg);
    };

    let started = std::time::Instant::now();
    let mut options = options;
    file_utils::validate_version_id_or_error(&options.version)?;

    if options.auth_type.as_deref() == Some("microsoft") {
        // token 刷新只走这一个入口：调用方手里的 token 可能早于别的进程刚完成的轮换
        options.access_token = None;

        // 多实例同时启动时只允许一个刷新，后到的实例直接复用轮换后的 token
        let auth_lock = match acquire_auth_lock().await {
            Ok(lock) => Some(lock),
            Err(e) => {
                warn!("获取 token 刷新锁失败: {}", e);
                None
            }
        };
        let cfg = reload_config_from_disk()?;

        if cfg.auth_type == crate::models::AuthType::Microsoft {
            let expires_at = cfg.ms_expires_at.unwrap_or(0);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let needs_refresh = now >= expires_at - 60;

            options.access_token = cfg.ms_access_token.clone();
            if options.uuid.is_none() {
                options.uuid = cfg.uuid.clone();
            }
            if let Some(username) = cfg.username.clone().filter(|name| !name.trim().is_empty()) {
                options.username = username;
            }

            if needs_refresh && auth_lock.is_some() {
                if let Some(refresh_token) = cfg.ms_refresh_token.clone() {
                    match crate::services::microsoft_auth::refresh_and_authenticate(&refresh_token)
                        .await
                    {
                        Ok(auth_result) => {
                            // 网络请求期间另一个实例可能已经刷新过；token 变了就不要覆盖
                            let applied = update_config_async({
                                let auth = auth_result.clone();
                                move |save_cfg| {
                                    if save_cfg.ms_refresh_token.as_deref()
                                        != Some(refresh_token.as_str())
                                    {
                                        return Ok(false);
                                    }
                                    save_cfg.ms_access_token = Some(auth.access_token.clone());
                                    save_cfg.ms_refresh_token = Some(auth.refresh_token.clone());
                                    save_cfg.ms_expires_at = Some(auth.expires_at);
                                    save_cfg.username = Some(auth.username.clone());
                                    save_cfg.uuid = Some(auth.uuid.clone());
                                    save_cfg.skin_url = auth.skin_url.clone();
                                    Ok(true)
                                }
                            })
                            .await?;

                            if applied {
                                options.access_token = Some(auth_result.access_token);
                                options.username = auth_result.username;
                                if options.uuid.is_none() {
                                    options.uuid = Some(auth_result.uuid);
                                }
                                info!("Microsoft token 刷新成功");
                            } else {
                                let current = reload_config_from_disk()?;
                                options.access_token = current.ms_access_token.clone();
                                if options.uuid.is_none() {
                                    options.uuid = current.uuid.clone();
                                }
                                if let Some(username) = current
                                    .username
                                    .clone()
                                    .filter(|name| !name.trim().is_empty())
                                {
                                    options.username = username;
                                }
                                info!("另一个实例已完成 Microsoft token 刷新");
                            }
                        }
                        Err(e) => {
                            warn!("Microsoft token 刷新失败: {}, 将使用旧 token", e);
                        }
                    }
                } else {
                    warn!("未找到 refresh_token，无法刷新 Microsoft token");
                }
            } else if needs_refresh {
                warn!("token 已过期，但刷新锁被占用，沿用旧 token 启动");
            }
        } else {
            warn!("配置中的登录方式不是 Microsoft，跳过 token 刷新");
        }
    }

    let uuid = if options.auth_type.as_deref() == Some("microsoft") {
        options
            .uuid
            .clone()
            .unwrap_or_else(|| java::generate_offline_uuid(&options.username))
    } else {
        java::generate_offline_uuid(&options.username)
    };

    info!("[Launch] 认证完成 +{}ms", started.elapsed().as_millis());
    let config = (*load_config()?).clone();
    let effective = overrides::resolve_overrides(&config, &options);
    // 实例设置或本次临时指定的 Java 是用户的明确选择，后续闸门不能再替他换掉
    let explicit_java = effective.java_path.is_some();

    let game_dir = java::resolve_game_dir(&config.game_dir);
    let version_dir = file_utils::version_dir(&game_dir.join("versions"), &options.version)?;

    // 共享运行锁贯穿启动准备和游戏进程：同一实例可多开，但删除/重命名必须等全部退出
    let run_lock = crate::services::instance::acquire_run_shared_lock(
        &game_dir,
        &options.version,
        config.version_isolation,
    )
    .await
    .map_err(|e| match e {
        LauncherError::Busy(_) => LauncherError::localized(
            "instance_locked",
            format!(
                "实例 '{}' 正在被删除或重命名，请稍后再启动",
                options.version
            ),
            vec![options.version.clone()],
        ),
        other => other,
    })?;

    emit("log-debug", format!("尝试启动版本: {}", options.version));
    emit("log-debug", format!("游戏目录: {}", game_dir.display()));

    // 版本 JSON 要沿 inheritsFrom 递归读盘解析，是纯同步活
    let legacy_root = isolation::content_root_of(&config, &game_dir, &version_dir);
    let (version_json, loader_warning) = {
        let game_dir_clone = game_dir.clone();
        let version = options.version.clone();
        tokio::task::spawn_blocking(move || {
            let json = version_json::load_and_merge_version_json(&game_dir_clone, &version)?;
            prepare_legacy_assets(&game_dir_clone, &json, &legacy_root)?;
            let warning = crate::services::loaders::quilt::launch_warning(&json, &game_dir_clone);
            Ok::<_, LauncherError>((json, warning))
        })
        .await
        .map_err(|e| LauncherError::Custom(format!("读取版本 JSON 任务异常终止: {}", e)))??
    };

    if let Some(message) = loader_warning {
        emit("log-warning", message);
    }

    let libraries_base_dir = game_dir.join("libraries");
    let assets_base_dir = game_dir.join("assets");

    emit(
        "log-debug",
        format!("库文件目录: {}", libraries_base_dir.display()),
    );
    emit(
        "log-debug",
        format!("资源文件目录: {}", assets_base_dir.display()),
    );

    // Minecraft 版本 JSON 用 "osx" 而非 Rust 的 "macos"
    let current_os = if std::env::consts::OS == "macos" {
        "osx"
    } else {
        std::env::consts::OS
    };

    let content_root = isolation::prepare_content_root(&config, &game_dir, &options.version)?;
    if !config.version_isolation {
        emit(
            "log-warning",
            format!(
                "版本隔离已关闭：游戏工作目录是 {}，所有实例共用同一份 mods / 存档 / 配置",
                content_root.display()
            ),
        );

        // 关掉隔离后实例目录里的内容不会再生效，明确指出来，免得以为模组丢了
        let stale_mods = version_dir.join("mods");
        let stale_count = java_requirement::list_mod_files(&stale_mods).len();
        if stale_count > 0 {
            emit(
                "log-warning",
                format!(
                    "实例目录下的 {} 个模组不会被加载（{}），需要的话请移到 {}/mods",
                    stale_count,
                    stale_mods.display(),
                    content_root.display()
                ),
            );
        }

        let stale_saves = version_dir.join("saves");
        let has_saves = std::fs::read_dir(&stale_saves)
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(false);
        if has_saves {
            emit(
                "log-warning",
                format!(
                    "该实例的存档在 {}，关闭隔离后游戏读不到；请把世界文件夹移到 {}/saves",
                    stale_saves.display(),
                    content_root.display()
                ),
            );
        }
    }

    info!("[Launch] 版本配置完成 +{}ms", started.elapsed().as_millis());
    // 判据要打开 mods 下每个 jar 抽样读 class 版本，大型实例是秒级纯同步读盘
    let prepare_profile = async {
        let version = options.version.clone();
        let game_dir = game_dir.clone();
        let merged = version_json.clone();
        tokio::task::spawn_blocking(move || {
            java_requirement::analyze_profile(&version, &game_dir, Some(&merged), true)
        })
        .await
        .map_err(|e| LauncherError::Custom(format!("模组扫描任务异常终止: {}", e)))
    };

    let profile = prepare_profile.await?;
    let mut java_path = if let Some(ref override_path) = effective.java_path {
        if options.override_java_path.is_some() {
            emit(
                "log-info",
                format!("使用临时指定的 Java: {}", override_path),
            );
        } else {
            emit("log-info", format!("使用实例指定 Java: {}", override_path));
        }
        crate::services::java::resolve_java_exe(override_path)
            .to_string_lossy()
            .into_owned()
    } else if config.auto_match_java {
        // 候选装配可能触发全盘扫描 + 起 JVM 子进程探测（冷缓存时秒级），不能占着 async worker
        let profile_for_match = profile.clone();
        let matched =
            tokio::task::spawn_blocking(move || java::auto_match_java(&profile_for_match))
                .await
                .map_err(|e| LauncherError::Custom(format!("Java 自动匹配任务异常终止: {}", e)))?;
        if let Some(matched) = matched {
            emit(
                "log-info",
                format!("自动匹配 Java: {} (版本 {})", matched.path, matched.version),
            );
            if let Some(ref warning) = matched.warning {
                emit("log-warning", warning.clone());
            }
            matched.path
        } else {
            emit(
                "log-warning",
                "自动匹配 Java 失败，使用配置中的 Java 路径".to_string(),
            );
            java::resolve_java_path(&config)?
        }
    } else {
        java::resolve_java_path(&config)?
    };

    // 单次 JVM 子进程探测，冷缓存约几百毫秒，进阻塞池
    let java_path_for_detect = java_path.clone();
    let probe = tokio::task::spawn_blocking(move || {
        crate::services::java::probe_java(&java_path_for_detect)
    })
    .await
    .map_err(|e| LauncherError::Custom(format!("Java 版本探测任务异常终止: {}", e)))?;

    let mut java_version = probe.as_ref().and_then(|p| p.version);
    let mut java_arch = probe.map_or(java::JavaArch::Unknown, |p| p.arch);
    // 三条分支选出来的 Java 都要过同一道判据；版本 JSON 读不到时不硬拦。
    // 显式指定的 Java 只警告不自动换：用户知道这份能跑，闸门替他换掉等于设置没生效
    if profile.resolved
        && let Some(ver) = java_version
        && !java_requirement::java_allowed(&profile.requirement, ver)
    {
        if explicit_java {
            let text = format!(
                "实例指定 Java {} 不在判据允许区间（要求 Java {}{}），按你的选择继续启动；若启动失败，请更换 Java 或取消实例级固定",
                ver,
                profile.requirement.min,
                match profile.requirement.hard_max {
                    Some(max) => format!("~{}", max),
                    None => "+".to_string(),
                }
            );
            log::warn!("{}", text);
            emit("log-warning", text);
        } else {
            let config_for_candidates = config.clone();
            let candidates = tokio::task::spawn_blocking(move || {
                java::collect_candidates(&config_for_candidates)
            })
            .await
            .map_err(|e| LauncherError::Custom(format!("Java 候选扫描任务异常终止: {}", e)))?;

            match java::resolve_gate(
                &profile,
                (java_path.as_str(), ver),
                options.force_java_mismatch,
                &candidates,
            ) {
                // 用户已经在弹窗里点过“仍用当前 Java”：这里再替他换一份，等于那个选项没生效
                java::JavaGate::KeepCurrent(report) => {
                    emit(
                        "log-warning",
                        format!(
                            "按你的选择继续用 Java {} 启动（{}），风险自负：\n{}",
                            ver, java_path, report
                        ),
                    );
                }
                java::JavaGate::SwitchTo(better) => {
                    emit(
                        "log-warning",
                        format!(
                            "{} 实例要求 Java {}{}，当前 Java {} 不满足，已换成 Java {} ({})",
                            profile.loader.label(),
                            profile.requirement.min,
                            match profile.requirement.hard_max {
                                Some(max) => format!("~{}", max),
                                None => "+".to_string(),
                            },
                            ver,
                            better.version,
                            better.path
                        ),
                    );
                    java_arch = candidates
                        .iter()
                        .find(|c| c.path == better.path)
                        .map_or(java::JavaArch::Unknown, |c| c.arch);
                    java_path = better.path;
                    java_version = Some(better.version);
                }
                java::JavaGate::Refuse(report) => {
                    emit("log-error", report.clone());
                    return Err(LauncherError::Custom(report));
                }
            }
        }
    }

    emit("log-debug", format!("使用的Java路径: {}", java_path));
    if let Some(v) = java_version {
        emit("log-debug", format!("检测到Java版本: {}", v));
    } else {
        emit(
            "log-warning",
            "无法检测Java版本，将使用默认JVM参数".to_string(),
        );
    }

    let root = game_dir.clone();
    let id = options.version.clone();
    let version_json = tokio::task::spawn_blocking(move || {
        let json = if java_arch == java::JavaArch::Unknown {
            version_json
        } else {
            version_json::load_for_java(&root, &id, java_arch)?
        };
        let broken = crate::services::loaders::artifacts::check_profile(&root, &json);
        if !broken.is_empty() {
            return Err(LauncherError::Custom(format!(
                "加载器文件缺失或损坏，请修复实例：{}",
                broken.join(", ")
            )));
        }
        Ok(json)
    })
    .await??;
    if java_arch != java::JavaArch::Unknown
        && (java_arch == java::JavaArch::Bits32) != cfg!(target_pointer_width = "32")
    {
        crate::services::download::ensure_declared_libraries(
            &game_dir,
            &version_json,
            &window,
            Default::default(),
        )
        .await?;
    }
    let native_target = version_dir.join(match java_arch {
        java::JavaArch::Bits32 => "natives-32",
        java::JavaArch::Bits64 => "natives-64",
        java::JavaArch::Unknown => "natives",
    });
    let prepare_natives = natives::extract_natives(
        &version_json,
        &game_dir,
        &native_target,
        &libraries_base_dir,
        current_os,
        &window,
    );

    // classpath 要为每个库 stat 一次，LaunchWrapper 预检还会整树递归找 jar，同样是同步活
    let prepare_classpath = async {
        let version_json = version_json.clone();
        let libraries_base_dir = libraries_base_dir.clone();
        let version_dir = version_dir.clone();
        let version = options.version.clone();
        let window = window.clone();
        tokio::task::spawn_blocking(move || -> Result<(Vec<PathBuf>, String), LauncherError> {
            let emit = |event: &str, msg: String| {
                let _ = tauri::Emitter::emit(&window, event, msg);
            };
            let mut classpath = classpath::build_classpath(
                &version_json,
                &libraries_base_dir,
                &version_dir,
                &version,
                &emit,
            )?;

            let main_class = version_json["mainClass"]
                .as_str()
                .filter(|name| !name.trim().is_empty())
                .ok_or_else(|| {
                    LauncherError::Custom(format!(
                        "实例 '{}' 及其父版本的配置中找不到有效的 'mainClass' 字段",
                        version
                    ))
                })?
                .to_string();

            if main_class == "net.minecraft.launchwrapper.Launch" {
                classpath::precheck_launchwrapper_libraries(
                    &mut classpath,
                    &libraries_base_dir,
                    &emit,
                )?;
            }

            Ok((classpath, main_class))
        })
        .await
        .map_err(|e| LauncherError::Custom(format!("构建 classpath 任务异常终止: {}", e)))?
    };

    let (natives, paths) = tokio::join!(prepare_natives, prepare_classpath);
    let natives_dir = natives?;
    let (classpath, main_class) = paths?;
    info!(
        "[Launch] 本地库、类路径和模组分析完成 +{}ms",
        started.elapsed().as_millis()
    );
    let main_class = main_class.as_str();

    let assets_index = version_json["assetIndex"]["id"]
        .as_str()
        .unwrap_or(&options.version);

    // build_arguments 与后面的 --width/--height 兜底都只读 options，这里统一换成生效值
    options.window_width = effective.window_width;
    options.window_height = effective.window_height;

    // build_arguments 会打开多个 jar 判 F3 实现、读 classpath 文件，也是同步活
    let (jvm_args, game_args_vec) = {
        let version_json = version_json.clone();
        let config = config.clone();
        let natives_dir = natives_dir.clone();
        let options_clone = LaunchOptions {
            version: options.version.clone(),
            username: options.username.clone(),
            memory: options.memory,
            window_width: options.window_width,
            window_height: options.window_height,
            fullscreen: options.fullscreen,
            auth_type: options.auth_type.clone(),
            access_token: options.access_token.clone(),
            uuid: options.uuid.clone(),
            override_java_path: options.override_java_path.clone(),
            instance_settings: options.instance_settings.clone(),
            force_java_mismatch: options.force_java_mismatch,
        };
        let uuid = uuid.clone();
        let version_dir = version_dir.clone();
        let game_dir = game_dir.clone();
        let assets_base_dir = assets_base_dir.clone();
        let assets_index = assets_index.to_string();
        let classpath = classpath.clone();
        let window = window.clone();
        tokio::task::spawn_blocking(move || {
            let emit = |event: &str, msg: String| {
                let _ = tauri::Emitter::emit(&window, event, msg);
            };
            arguments::build_arguments(
                &version_json,
                &config,
                &options_clone,
                &uuid,
                &version_dir,
                &natives_dir,
                &game_dir,
                &assets_base_dir,
                &assets_index,
                &classpath,
                &emit,
            )
        })
        .await
        .map_err(|e| LauncherError::Custom(format!("构建启动参数任务异常终止: {}", e)))?
    };

    let lwjgl_lib_path = natives_dir.to_string_lossy().to_string();
    let memory_mb = if let Some(memory) = effective.memory_mb {
        emit("log-info", format!("使用实例指定内存: {} MB", memory));
        memory
    } else if config.auto_memory_enabled {
        let plan = plan_auto_memory(
            &profile.base_version_id,
            profile.loader != java_requirement::LoaderKind::Vanilla,
            profile.mod_files.len(),
            java_arch == java::JavaArch::Bits32,
            &content_root,
            &crate::services::memory::get_system_memory(),
        );
        emit(
            "log-info",
            plan.describe(&profile.base_version_id, profile.loader.label()),
        );
        // 只有实例需求都没满足才值得警告；低于 4GB 默认目标但够用时不打扰
        let need = plan.pack_target_mb.unwrap_or(plan.need_mb);
        if need > plan.memory_mb {
            emit(
                "log-warning",
                format!(
                    "按实例规模约需 {} MB，但当前可用内存最多分配 {} MB；若卡顿或内存不足，请关闭其他程序或在设置中改用手动内存",
                    need, plan.memory_mb
                ),
            );
        }
        plan.memory_mb
    } else {
        options.memory.unwrap_or(2048)
    };

    if let Err(e) = is_memory_setting_safe(memory_mb) {
        emit("log-warning", format!("内存设置警告: {}", e));
    }

    let mut final_args = runtime_args(
        memory_mb,
        config.auto_memory_enabled && effective.memory_mb.is_none(),
        java_version,
        java_arch,
        &effective.jvm_advanced,
    );
    let collector = final_args
        .iter()
        .find(|arg| crate::services::memory::is_collector(arg));
    let explicit_gc = collector.is_some();
    emit(
        "log-info",
        format!(
            "GC 策略 {:?}，生效参数 {}",
            effective.jvm_advanced.gc_strategy,
            collector.map_or("JVM 默认", String::as_str)
        ),
    );

    append_jvm(&mut final_args, jvm_args, &lwjgl_lib_path, explicit_gc);
    let classpath_str = final_args
        .windows(2)
        .find(|pair| matches!(pair[0].as_str(), "-cp" | "-classpath" | "--class-path"))
        .map(|pair| pair[1].clone())
        .unwrap_or_else(|| {
            classpath
                .iter()
                .map(|p| p.to_string_lossy())
                .collect::<Vec<_>>()
                .join(if cfg!(windows) { ";" } else { ":" })
        });
    emit("log-debug", format!("Classpath 共 {} 项", classpath.len()));
    ensure_classpath(&mut final_args, classpath_str);
    final_args.push(main_class.to_string());
    final_args.extend(game_args_vec);

    // 版本 JSON 的 has_custom_resolution 规则可能已注入 --width/--height；Forge 只取第一个 --width，重复传参会让用户设置被占位符挤掉
    let has_arg = |flag: &str| final_args.iter().any(|a| a == flag);
    let width_present = has_arg("--width");
    let height_present = has_arg("--height");

    if !width_present && let Some(width) = options.window_width.or(config.window_width) {
        final_args.push("--width".to_string());
        final_args.push(width.to_string());
    }
    if !height_present && let Some(height) = options.window_height.or(config.window_height) {
        final_args.push("--height".to_string());
        final_args.push(height.to_string());
    }

    // 未替换的 ${...} 占位符会让游戏直接崩溃，这里提前告警
    if final_args.iter().any(|a| {
        [
            "${auth_",
            "${classpath}",
            "${library_directory}",
            "${game_directory}",
            "${natives_directory}",
        ]
        .iter()
        .any(|key| a.contains(*key))
    }) {
        return Err(LauncherError::Custom(
            "关键启动参数未解析，请检查实例配置".into(),
        ));
    }
    if let Some(unresolved) = final_args.iter().find(|a| a.contains("${")) {
        emit(
            "log-warning",
            format!("启动参数中检测到未替换的占位符: {}", unresolved),
        );
    }
    if options.fullscreen.unwrap_or(config.fullscreen) {
        final_args.push("--fullscreen".to_string());
    }

    let working_dir = isolation::content_root_of(&config, &game_dir, &version_dir);

    if let Some(ref lang) = config.language
        && let Err(e) = crate::utils::minecraft::set_game_language(&working_dir, lang)
    {
        emit("log-warning", format!("无法设置游戏语言: {}", e));
    }

    info!(
        "[Launch] Java 和启动参数就绪 +{}ms",
        started.elapsed().as_millis()
    );
    let launch_ctx = crash_diagnosis::LaunchContext {
        version_id: options.version.clone(),
        loader: profile.loader.label().to_string(),
        declared_java: profile.declared_java,
        used_java_path: java_path.clone(),
        used_java_version: java_version,
        memory_mb,
        mod_files: profile.mod_files,
        runtime_secs: None,
    };

    process::spawn_and_monitor_process(
        &java_path,
        final_args,
        &working_dir,
        version_dir.clone(),
        launch_ctx,
        window,
        run_lock,
    )?;
    info!("[Launch] 进程创建成功 +{}ms", started.elapsed().as_millis());
    // 用户名、UUID、上次启动时间与「上次选择的版本」都在同一个配置文件里，
    // 合成一次读改写：分三次 update_config 就是三次整文件读盘 + 三次全量写 + 三次 icacls 派生
    let launch_stamp = now_millis();
    let launch_version = options.version.clone();
    let launch_username = options.username.clone();
    let launch_uuid = uuid.clone();
    if let Err(error) = update_config_async(move |config| {
        config.username = Some(launch_username);
        config.uuid = Some(launch_uuid);
        config
            .instance_last_played
            .insert(launch_version.clone(), launch_stamp);
        config.last_selected_version = Some(launch_version);
        Ok(())
    })
    .await
    {
        warn!("游戏已启动，记录启动信息失败: {error}");
    }
    Ok(())
}

fn prepare_legacy_assets(
    root: &std::path::Path,
    json: &serde_json::Value,
    content: &std::path::Path,
) -> Result<(), LauncherError> {
    let Some(id) = crate::services::file_verification::asset_index_id(&json["assetIndex"])? else {
        return Ok(());
    };
    if !matches!(id, "legacy" | "pre-1.6" | "1.7.10")
        && !json["minecraftArguments"]
            .as_str()
            .is_some_and(|s| s.contains("game_assets"))
    {
        return Ok(());
    }
    let assets = root.join("assets");
    let bytes = std::fs::read(assets.join(format!("indexes/{id}.json")))?;
    crate::services::file_verification::parse_asset_index(&bytes, &json["assetIndex"])
        .ok_or_else(|| LauncherError::Custom("旧版资源索引损坏".into()))?;
    let index: serde_json::Value = serde_json::from_slice(&bytes)?;
    for (enabled, base) in [
        (
            index["virtual"] == true || id == "legacy",
            assets.join("virtual").join(id),
        ),
        (index["map_to_resources"] == true, content.join("resources")),
    ] {
        if !enabled {
            continue;
        }
        for (name, obj) in index["objects"].as_object().into_iter().flatten() {
            if !file_utils::is_safe_relative_path(name) {
                continue;
            }
            let dest = base.join(name);
            let hash = obj["hash"].as_str().unwrap();
            let managed = base.starts_with(assets.join("virtual"));
            if dest.try_exists()?
                && (!managed
                    || file_utils::verify_file(
                        &dest,
                        Some(hash),
                        obj["size"].as_u64().unwrap_or(0),
                    )?)
            {
                continue;
            }
            let parent = dest.parent().unwrap();
            std::fs::create_dir_all(parent)?;
            let mut stage = tempfile::NamedTempFile::new_in(parent)?;
            std::io::copy(
                &mut std::fs::File::open(assets.join("objects").join(&hash[..2]).join(hash))?,
                &mut stage,
            )?;
            if managed {
                stage.persist(dest).map_err(|e| e.error)?;
            } else {
                stage.persist_noclobber(dest).map_err(|e| e.error)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn adapt_java_arch(version_json: &mut serde_json::Value, java_arch: java::JavaArch) {
    if !cfg!(any(target_arch = "x86", target_arch = "x86_64"))
        || java_arch == java::JavaArch::Unknown
    {
        return;
    }
    let bits = if java_arch == java::JavaArch::Bits32 {
        "32"
    } else {
        "64"
    };
    let adapt = |arg: &mut serde_json::Value| {
        if let Some(rules) = arg.get_mut("rules").and_then(|v| v.as_array_mut()) {
            for rule in rules {
                if let Some(os) = rule.get_mut("os").and_then(|v| v.as_object_mut())
                    && let Some(arch) = os.get("arch").and_then(|v| v.as_str())
                {
                    let matches = match arch {
                        "x86" | "i386" => java_arch == java::JavaArch::Bits32,
                        "amd64" | "x86_64" => java_arch == java::JavaArch::Bits64,
                        _ => continue,
                    };
                    if matches {
                        os.remove("arch");
                    } else {
                        os.insert("name".into(), serde_json::json!("unsupported"));
                    }
                }
            }
        }
    };
    for section in ["jvm", "game"] {
        if let Some(args) = version_json
            .get_mut("arguments")
            .and_then(|a| a.get_mut(section))
            .and_then(|v| v.as_array_mut())
        {
            for arg in args {
                adapt(arg);
            }
        }
    }
    for lib in version_json
        .get_mut("libraries")
        .and_then(|v| v.as_array_mut())
        .into_iter()
        .flatten()
    {
        adapt(lib);
        if let Some(value) = lib
            .get_mut("natives")
            .and_then(|n| n.get_mut(crate::utils::minecraft::get_mc_os_name()))
            && let Some(raw) = value.as_str()
            && raw.contains("${arch}")
        {
            *value = raw.replace("${arch}", bits).into();
        }
    }
}
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[test]
fn native_classifier_matches_selected_java() {
    let os = crate::utils::minecraft::get_mc_os_name();
    for (arch, bits) in [
        (java::JavaArch::Bits32, "32"),
        (java::JavaArch::Bits64, "64"),
    ] {
        let mut json = serde_json::json!({"libraries":[{"natives":{(os):"native-${arch}"},"downloads":{"classifiers":{"native-32":{"path":"32"},"native-64":{"path":"64"}}}}]});
        adapt_java_arch(&mut json, arch);
        assert_eq!(
            crate::utils::library::resolve_library_files(&json)[0].relative_path,
            bits
        );
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[test]
fn regression_arch_merge() {
    let d = tempfile::tempdir().unwrap();
    for (id, profile) in [
        (
            "base",
            serde_json::json!({"id":"base","libraries":[{"name":"org.ow2.asm:asm:9.5"}]}),
        ),
        (
            "child",
            serde_json::json!({"id":"child","inheritsFrom":"base","libraries":[{"name":"org.ow2.asm:asm:9.6","rules":[{"action":"allow","os":{"arch":"amd64"}}]}]}),
        ),
    ] {
        let v = d.path().join("versions").join(id);
        std::fs::create_dir_all(&v).unwrap();
        std::fs::write(v.join(format!("{id}.json")), profile.to_string()).unwrap();
    }
    let profile = version_json::load_for_java(d.path(), "child", java::JavaArch::Bits32).unwrap();
    for (arch, want, forbidden) in [
        (java::JavaArch::Bits32, "asm-9.5.jar", "asm-9.6.jar"),
        (java::JavaArch::Bits64, "asm-9.6.jar", "asm-9.5.jar"),
    ] {
        let missing =
            crate::services::file_verification::validate_for_arch(d.path(), "child", arch).unwrap();
        assert!(
            missing.iter().any(|m| m.contains(want))
                && !missing.iter().any(|m| m.contains(forbidden)),
            "{missing:?}"
        );
    }
    let libs = crate::utils::library::resolve_library_files(&profile);
    assert!(
        libs.iter()
            .any(|l| l.relative_path.ends_with("asm-9.5.jar")),
        "resolved {libs:?}"
    );
}

#[test]
fn regression_virtual_assets() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let h = crate::utils::file_utils::sha1_hex(b"correct");
    let obj = root.join("assets/objects").join(&h[..2]).join(&h);
    let dest = root.join("assets/virtual/legacy/test.ogg");
    for p in [
        obj.parent().unwrap(),
        dest.parent().unwrap(),
        &root.join("assets/indexes"),
    ] {
        std::fs::create_dir_all(p).unwrap()
    }
    std::fs::write(&obj, b"correct").unwrap();
    std::fs::write(&dest, b"damaged").unwrap();
    let custom = root.join("resources/test.ogg");
    std::fs::create_dir_all(custom.parent().unwrap()).unwrap();
    std::fs::write(&custom, b"local").unwrap();
    std::fs::write(
        root.join("assets/indexes/legacy.json"),
        serde_json::json!({"virtual":true,"map_to_resources":true,"objects":{"test.ogg":{"hash":h,"size":7}}}).to_string(),
    )
    .unwrap();
    prepare_legacy_assets(
        root,
        &serde_json::json!({"assetIndex":{"id":"legacy"}}),
        root,
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(dest).unwrap(), "correct");
    assert_eq!(std::fs::read(custom).unwrap(), b"local");
}
