//! Minecraft 实例启动流程。
//!
//! 根据账户、实例设置和版本元数据构建启动环境，在创建 JVM 进程后将运行锁移交给监控线程。

mod arguments;
mod classpath;
pub mod crash_diagnosis;
pub mod isolation;
pub mod java;
pub mod java_requirement;
mod natives;
mod overrides;
mod process;
pub(crate) use process::monitoring;
pub(crate) mod version_json;

use crate::errors::LauncherError;
use crate::models::LaunchOptions;
use crate::services::config::{for_game_dir, reload_config_from_disk, update_config_async};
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

fn apply_launch_language(
    game: &std::path::Path,
    working: &std::path::Path,
    name: &str,
    lang: &str,
) -> Result<(), LauncherError> {
    crate::services::instance::sessions::ensure_idle(game, (working != game).then_some(name))?;
    crate::utils::minecraft::set_game_language(working, lang)?;
    Ok(())
}

#[test]
fn additional_launch_leaves_active_options_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path();
    let dir = game.join("versions/Sky");
    std::fs::create_dir_all(&dir).unwrap();
    for shared in [false, true] {
        let (working, name) = if shared {
            (game, "Other")
        } else {
            (dir.as_path(), "Sky")
        };
        let path = working.join("options.txt");
        std::fs::write(&path, "lang:en_us").unwrap();
        let session =
            crate::services::instance::sessions::Marker::register(&dir, shared, std::process::id())
                .unwrap();
        assert!(matches!(
            apply_launch_language(game, working, name, "zh_cn"),
            Err(LauncherError::Busy(_))
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "lang:en_us");
        session.finish();
        apply_launch_language(game, working, name, "zh_cn").unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "lang:zh_cn");
    }
}

/// 准备并启动游戏进程，不等待游戏窗口就绪或进程退出。
///
/// 启动后通过 `minecraft-process` 报告状态。写入最近启动记录失败只记录警告。
///
/// # Errors
///
/// 身份验证、实例加锁、运行环境准备或进程创建失败时返回错误。
pub async fn launch_minecraft(
    options: LaunchOptions,
    expected_game_dir: &str,
    window: tauri::Window,
) -> Result<(), LauncherError> {
    let emit = |event: &str, msg: String| {
        let _ = window.emit(event, msg);
    };

    let started = std::time::Instant::now();
    let mut options = options;
    file_utils::validate_version_id_or_error(&options.version)?;

    if options.auth_type.as_deref() == Some("microsoft") {
        // 与账户设置共用认证锁和刷新逻辑，禁止用过期凭据静默启动。
        crate::controllers::auth_controller::refresh_microsoft_auth()
            .await
            .map_err(|_| {
                LauncherError::localized(
                    "launch_auth_failed",
                    "Microsoft 认证失败，请检查网络或重新登录。",
                    Vec::new(),
                )
            })?;
        let cfg = reload_config_from_disk()?;
        if !matches!(cfg.auth_type, crate::models::AuthType::Microsoft)
            || cfg.ms_access_token.is_none()
            || cfg.ms_expires_at.unwrap_or_default() <= chrono::Utc::now().timestamp()
        {
            return Err(LauncherError::Custom(
                "Microsoft 登录状态已更改，请重新登录".into(),
            ));
        }
        options.username = cfg
            .ms_username
            .clone()
            .ok_or_else(|| LauncherError::Custom("缺少 Microsoft 玩家名".into()))?;
        options.uuid = cfg.ms_uuid.clone();
        options.access_token = cfg.ms_access_token.clone();
    }
    let uuid = if options.auth_type.as_deref() == Some("microsoft") {
        options
            .uuid
            .clone()
            .ok_or_else(|| LauncherError::Custom("缺少 Microsoft UUID".into()))?
    } else {
        java::generate_offline_uuid(&options.username)
    };

    info!("[Launch] 认证完成 +{}ms", started.elapsed().as_millis());
    let config = (*for_game_dir(Some(expected_game_dir))?).clone();
    let effective = overrides::resolve_overrides(&config, &options);
    // 记录选择来源，区别用户显式指定的 JVM 和自动匹配或全局配置提供的候选。
    let explicit_java = effective.java_path.is_some();

    let game_dir = java::resolve_game_dir(&config.game_dir);
    file_utils::validate_java_root(&game_dir)?;
    if cfg!(windows) && options.version.contains(';') {
        return Err(LauncherError::Custom("实例名称包含分号，请先重命名".into()));
    }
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

    crate::services::instance::ensure_launchable(&version_dir, config.version_isolation)?;
    emit("log-debug", format!("尝试启动版本: {}", options.version));
    emit("log-debug", format!("游戏目录: {}", game_dir.display()));

    // 递归解析父版本会同步读取多个文件，交由阻塞线程池执行。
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

        // 关闭隔离后游戏改用共享目录，实例目录中仍存在的模组不会被加载。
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
    // 兼容性分析需要从多个模组 JAR 中采样 class 版本，避免阻塞异步执行线程。
    let (profile, version_json) = {
        let version = options.version.clone();
        let game_dir = game_dir.clone();
        tokio::task::spawn_blocking(move || {
            let profile =
                java_requirement::analyze_profile(&version, &game_dir, Some(&version_json), true);
            (profile, version_json)
        })
        .await
        .map_err(|e| LauncherError::Custom(format!("模组扫描任务异常终止: {}", e)))?
    };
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
        // 缓存未命中时，收集候选需要扫描安装目录并启动 JVM 探测进程。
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

    let java_path_for_detect = java_path.clone();
    let probe = tokio::task::spawn_blocking(move || {
        crate::services::java::probe_java(&java_path_for_detect)
    })
    .await
    .map_err(|e| LauncherError::Custom(format!("Java 版本探测任务异常终止: {}", e)))?;

    let mut java_version = probe.as_ref().and_then(|p| p.version);
    let mut java_arch = probe.map_or(java::JavaArch::Unknown, |p| p.arch);
    // 仅在实例需求和 JVM 版本均已确定时检查兼容性。临时指定或实例固定的 JVM 只提示风险。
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
        } else if version_json["inheritsFrom"].as_str().is_none() {
            let mut json = version_json;
            adapt_java_arch(&mut json, java_arch);
            json
        } else {
            // 继承链必须在合并前应用架构规则。
            version_json::load_for_java(&root, &id, java_arch)?
        };
        let broken = crate::services::loaders::artifacts::check_profile(&root, &json);
        if !broken.is_empty() {
            return Err(LauncherError::Custom(format!(
                "加载器文件缺失或损坏，请修复实例：{}",
                broken.join(", ")
            )));
        }
        Ok(std::sync::Arc::new(json))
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

    // 旧版 LaunchWrapper 可能递归查找依赖，类路径预检在阻塞线程池执行。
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

    // 构造参数时需读取客户端 JAR，识别调试界面的版本显示方式。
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

    // Forge 使用首次出现的窗口尺寸参数，版本规则已注入的参数不能重复追加。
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

    // 多开共享运行锁。串行执行“检查会话、写语言、登记新进程”，避免两个窗口同时看到空目录。
    let start_lock = crate::utils::file_lock::acquire_async(
        &crate::services::instance::lock_dir(&game_dir).join("launch.lock"),
        std::time::Duration::from_secs(2),
    )
    .await?;
    if let Some(lang) = crate::services::config::game_language(&config)
        && let Err(e) = apply_launch_language(&game_dir, &working_dir, &options.version, lang)
    {
        emit("log-warning", format!("本次跳过游戏语言设置: {}", e));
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
    drop(start_lock);
    info!("[Launch] 进程创建成功 +{}ms", started.elapsed().as_millis());
    // 启动记录不回写身份，避免覆盖期间发生的账户切换。
    let launch_root = config.game_dir.clone();
    let launch_stamp = now_millis();
    let launch_version = options.version.clone();
    if let Err(error) = update_config_async(move |config| {
        if config.game_dir != launch_root {
            return Ok(());
        }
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
            serde_json::json!({"id":"base","mainClass":"Main","libraries":[{"name":"org.ow2.asm:asm:9.5"}]}),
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
