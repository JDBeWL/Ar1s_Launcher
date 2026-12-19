//! 整合包安装计划的执行与回滚。
//!
//! 解压并复制覆盖文件后，并行安装清单文件和游戏核心。两项都成功后才写入实例元数据。

use super::plan::{InstallTargets, ModpackPlan};
use super::progress::progress_emitter;
use super::{
    MAX_EXTRACTED_BYTES, ModpackInstallProgress, ModpackInstaller, check_cancelled, get_cancel_flag,
};
use crate::errors::LauncherError;
use crate::services::modpack_format::{self, ModrinthDependencies, ModrinthIndexFile};
use crate::services::{config, download, instance, loaders};
use crate::utils::file_utils::{self};
use log::{info, warn};
use std::fs;
use std::path::Path;
use tauri::Emitter;

fn validate_pack_name(name: &str, mc: &str) -> Result<(), LauncherError> {
    if name.eq_ignore_ascii_case(mc) {
        return Err(LauncherError::Custom("整合包实例不能与基础版本同名".into()));
    }
    Ok(())
}

#[test]
fn rejects_self_inheriting_pack() {
    assert!(validate_pack_name("24W10A", "24w10a").is_err());
    assert!(validate_pack_name("Sky", "1.20.1").is_ok());
}

impl ModpackInstaller {
    pub(super) async fn install_plan(
        &self,
        plan: &ModpackPlan,
        manual: &[crate::services::curseforge::CfManualFile],
        instance_name: &str,
        targets: &InstallTargets,
        window: &tauri::Window,
    ) -> Result<(), LauncherError> {
        validate_pack_name(instance_name, &plan.index.dependencies.minecraft)?;
        let send_progress = progress_emitter(window);

        // 解压 overrides 和下载清单文件都要写盘；先按「还缺多少」预检一次，
        // 免得解压到一半才发现没空间，留下半成品目录
        let missing_bytes = plan
            .index
            .files
            .iter()
            .filter(|file| modpack_format::is_client_file(file))
            .map(|file| {
                let existing = fs::metadata(targets.content_root.join(&file.path))
                    .map(|meta| meta.len())
                    .unwrap_or(0);
                file.file_size.unwrap_or(0).saturating_sub(existing)
            })
            .sum::<u64>()
            .saturating_add(
                fs::metadata(&plan.archive_path)
                    .map(|meta| meta.len())
                    .unwrap_or(0),
            );
        crate::utils::disk_space::ensure_free_space(&targets.game_dir, missing_bytes)?;

        send_progress(35, "解压整合包...", false);
        check_cancelled()?;

        fs::create_dir_all(&targets.temp_dir)?;
        let extraction = tempfile::tempdir_in(&targets.temp_dir)?;

        // 解压是纯同步阻塞活，几百 MB 的包会占住 async worker 几十秒：
        // 期间进度心跳和取消响应都会跟着卡住，必须挪到阻塞线程池
        let archive = plan.archive_path.clone();
        let extract_dir = extraction.path().to_owned();
        tokio::task::spawn_blocking(move || {
            modpack_format::extract_archive(&archive, &extract_dir, MAX_EXTRACTED_BYTES)
        })
        .await
        .map_err(|e| LauncherError::Custom(format!("解压任务异常终止: {}", e)))?
        .map_err(|e| LauncherError::Custom(format!("解压整合包失败: {}", e)))?;

        send_progress(45, "处理整合包配置...", false);
        check_cancelled()?;

        reserve_instance(targets)?;

        send_progress(50, "复制整合包文件...", false);
        check_cancelled()?;

        let extract_dir = extraction.path().to_owned();
        let content_root = targets.content_root.clone();
        let custom = plan.cf_overrides.clone();
        tokio::task::spawn_blocking(move || {
            copy_overrides(&extract_dir, &content_root, custom.as_deref())
        })
        .await
        .map_err(|e| LauncherError::Custom(format!("复制任务异常终止: {}", e)))??;

        let client_files: Vec<ModrinthIndexFile> = plan
            .index
            .files
            .iter()
            .filter(|file| modpack_format::is_client_file(file))
            .cloned()
            .collect();

        send_progress(55, "下载模组文件与游戏核心...", false);
        check_cancelled()?;

        // 两个分支会同时上报进度。文件传输和核心安装共享同一阶段，完成后再统一推进。
        let mods_future = self.download_modpack_files(&client_files, &targets.content_root, window);
        let core_future = self.install_game_and_loader(
            &plan.index.dependencies,
            instance_name,
            &targets.game_dir,
            window,
        );

        // 等待两个写入分支都退出后再传播错误，避免回滚与仍在执行的写入竞争。
        let (mods_result, core_result) = tokio::join!(mods_future, core_future);
        // 两个分支都失败时优先返回核心或加载器错误。
        core_result?;
        mods_result?;

        if plan.source == "curseforge" {
            let root = targets.content_root.clone();
            tokio::task::spawn_blocking(move || place_cf_resource_packs(&root, &client_files))
                .await
                .map_err(|e| LauncherError::Custom(format!("识别整合包资源文件失败: {}", e)))??;
        }

        send_progress(90, "创建实例配置...", false);
        check_cancelled()?;

        let instance_config = serde_json::json!({
            "id": instance_name,
            "name": plan.display_name,
            "type": "modpack",
            "source": plan.source,
            "modpack_id": plan.modpack_id,
            "modpack_version": plan.version_label,
            "minecraft": plan.index.dependencies.minecraft,
            "loader": plan.index.dependencies.loader_slug(),
            "icon_url": plan.icon_url,
            "loaders": plan.loaders,
            "manual_downloads": manual,
            "created": chrono::Utc::now().to_rfc3339(),
        });

        let config_path = targets.instance_dir.join("instance.json");
        fs::write(config_path, serde_json::to_string_pretty(&instance_config)?)?;

        instance::save_profile_backup(&targets.instance_dir, instance_name)?;
        let _ = tokio::task::spawn_blocking(move || extraction.close()).await;
        check_cancelled()?;
        // 只有撤销预留成功后才允许扫描、启动并通知前端刷新。
        fs::remove_file(&targets.marker)?;

        send_progress(
            100,
            if manual.is_empty() {
                "整合包安装完成！"
            } else {
                "等待手动下载文件"
            },
            false,
        );
        info!("整合包 {} 安装完成", instance_name);

        if let Ok(game_dir_str) = config::get_game_dir() {
            let _ = window.emit("game-dir-changed", &game_dir_str);
        }

        Ok(())
    }

    async fn install_game_and_loader(
        &self,
        deps: &ModrinthDependencies,
        instance_name: &str,
        game_dir: &Path,
        window: &tauri::Window,
    ) -> Result<(), LauncherError> {
        let mc_version = &deps.minecraft;
        info!("安装 Minecraft {}", mc_version);
        let cancel = get_cancel_flag();

        let config = config::load_config()?;
        let core_result = download::ensure_shared_core(
            game_dir,
            mc_version,
            config.download_mirror.as_deref(),
            window,
            cancel.clone(),
        )
        .await;
        // 下载被取消时错误文案来自下载模块，这里统一成安装取消
        check_cancelled()?;
        core_result?;

        let loader = deps.loader();
        if loader.is_some() {
            // 安装加载器时清单文件仍可能在下载，此处上报阶段提示，两个分支都结束后再进入配置阶段。
            let _ = window.emit(
                "modpack-install-progress",
                ModpackInstallProgress {
                    progress: 74,
                    message: "安装加载器...".to_string(),
                    indeterminate: true,
                },
            );
        }

        let result = loaders::install_shared(
            loader.as_ref(),
            game_dir,
            instance_name,
            mc_version,
            Some(cancel.as_ref()),
        )
        .await;
        check_cancelled()?;
        result?;

        // 加载器安装器只负责自己的文件；Fabric/Quilt 的 profile 库需要在这里补
        let instance_json = fs::read_to_string(
            game_dir
                .join("versions")
                .join(instance_name)
                .join(format!("{}.json", instance_name)),
        )
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
        if let Some(json) = instance_json
            && let Err(e) =
                download::ensure_declared_libraries(game_dir, &json, window, cancel.clone()).await
        {
            if e.is_cancelled() {
                return Err(e);
            }
            warn!("加载器库文件没补全，首次启动前可能需要修复: {}", e);
        }
        // 补库沿用本次整合包的取消状态，这里按整合包标志统一收口
        check_cancelled()?;

        Ok(())
    }
}

/// 与创建、重命名和删除实例共用目录锁。调用方需要持锁至安装完成或回滚结束。
pub(super) async fn acquire_install_lock(
    targets: &InstallTargets,
) -> Result<crate::utils::file_lock::FileLock, LauncherError> {
    crate::utils::file_lock::acquire_async(
        &crate::services::instance::lock_dir(&targets.game_dir).join("instances.lock"),
        std::time::Duration::from_secs(2),
    )
    .await
}

pub(super) async fn ensure_instance_free(
    targets: &InstallTargets,
    instance_name: &str,
) -> Result<(), LauncherError> {
    instance::recover_interrupted(&targets.game_dir, &targets.instance_dir, instance_name).await?;
    if targets.instance_dir.try_exists()? {
        return Err(LauncherError::Custom(format!(
            "名为 '{}' 的实例已存在，请使用其他名称",
            instance_name
        )));
    }
    Ok(())
}

/// 先在 versions 外创建预留标记，避免创建目录和标记之间退出留下无主空目录。
fn reserve_instance(targets: &InstallTargets) -> Result<(), LauncherError> {
    fs::create_dir_all(targets.game_dir.join("versions"))?;
    let root = instance::lock_dir(&targets.game_dir);
    fs::create_dir_all(&root)?;
    let stage = tempfile::tempdir_in(root)?;
    fs::File::create_new(stage.path().join(targets.marker.file_name().unwrap()))?;
    if targets.instance_dir.try_exists()? {
        return Err(LauncherError::Custom("实例目录已存在".into()));
    }
    fs::rename(stage.path(), &targets.instance_dir)?;
    Ok(())
}

/// 只回滚自己持有的目录。先移出 versions，递归删除失败也不会留下可启动的半成品。
pub(super) async fn finalize_install<T>(
    targets: &InstallTargets,
    result: Result<T, LauncherError>,
) -> Result<T, LauncherError> {
    if result.is_err() && targets.marker.is_file() {
        match instance::move_incomplete(&targets.game_dir, &targets.instance_dir) {
            Ok(dir) => {
                if let Err(e) = tokio::task::spawn_blocking(move || fs::remove_dir_all(dir)).await?
                {
                    warn!("清理安装临时文件失败: {e}");
                }
            }
            Err(e) => warn!("清理实例目录失败: {e}"),
        }
    }
    result
}

/// CF 清单没有目标路径。只检查本次下载的 ZIP，避免改动 overrides 里的文件。
pub(super) fn place_cf_resource_packs(
    root: &Path,
    files: &[ModrinthIndexFile],
) -> Result<(), LauncherError> {
    let packs = root.join("resourcepacks");
    for file in files {
        let Some(name) = file.path.strip_prefix("mods/") else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".zip") {
            continue;
        }
        file_utils::validate_file_name_or_error(name)?;
        let source = root.join(&file.path);
        let Ok(archive) = zip::ZipArchive::new(fs::File::open(&source)?) else {
            continue;
        };
        if archive.index_for_name("pack.mcmeta").is_none()
            || !archive
                .file_names()
                .flatten()
                .any(|path| path.starts_with("assets/"))
            || [
                "fabric.mod.json",
                "quilt.mod.json",
                "META-INF/mods.toml",
                "META-INF/neoforge.mods.toml",
                "mcmod.info",
            ]
            .iter()
            .any(|marker| archive.index_for_name(marker).is_some())
        {
            continue;
        }
        drop(archive);
        let target = packs.join(name);
        if !target.try_exists()? {
            fs::create_dir_all(&packs)?;
            fs::rename(source, target)?;
        }
    }
    Ok(())
}

/// 将覆盖文件复制到实例内容目录，保留包内的相对路径。
fn copy_overrides(
    extract_dir: &Path,
    content_root: &Path,
    custom: Option<&str>,
) -> Result<(), LauncherError> {
    let name = custom
        .unwrap_or(modpack_format::OVERRIDES_DIR)
        .replace('\\', "/");
    let name = name.trim_end_matches('/');
    if !file_utils::is_safe_relative_path(name)
        || name.split('/').any(|part| part.is_empty() || part == ".")
    {
        return Err(LauncherError::Custom("整合包覆盖目录无效".into()));
    }
    if name != modpack_format::OVERRIDES_DIR && !extract_dir.join(name).is_dir() {
        return Err(LauncherError::Custom(format!(
            "找不到清单指定的覆盖目录 {name}"
        )));
    }
    for name in [name, modpack_format::CLIENT_OVERRIDES_DIR] {
        let dir = extract_dir.join(name);
        if dir.exists() {
            info!("复制 {} 目录到实例", name);
            file_utils::copy_dir_all(&dir, content_root)?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn interrupted_pack_can_retry_without_losing_old_files() {
    let temp = tempfile::tempdir().unwrap();
    let config = crate::models::GameConfig {
        game_dir: temp.path().to_string_lossy().into_owned(),
        version_isolation: true,
        ..Default::default()
    };
    let targets = super::plan::build_targets(&config, "Pack").unwrap();
    let _held = acquire_install_lock(&targets).await.unwrap();
    reserve_instance(&targets).unwrap();
    let dir = &targets.instance_dir;
    fs::write(dir.join("Pack.json"), r#"{"id":"Pack","mainClass":"Main"}"#).unwrap();
    fs::write(dir.join("user-data"), "keep").unwrap();
    assert!(instance::ensure_ready(dir).is_err());
    let next = super::plan::build_targets(&config, "Pack").unwrap();
    ensure_instance_free(&next, "Pack").await.unwrap();
    assert!(!dir.exists());
    let saved = fs::read_dir(temp.path().join(".ar1s/interrupted"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(fs::read(saved.join("user-data")).unwrap(), b"keep");
    reserve_instance(&next).unwrap();
    fs::remove_file(&next.marker).unwrap();
    fs::write(dir.join(".install-not-a-marker"), b"").unwrap();
    assert!(ensure_instance_free(&targets, "Pack").await.is_err());
    assert!(dir.is_dir());
}

#[tokio::test]
async fn regression_install_other_writer() {
    let d = tempfile::tempdir().unwrap();
    let v = d.path().join("versions/1.21.1");
    let targets = InstallTargets {
        game_dir: d.path().to_owned(),
        instance_dir: v.clone(),
        content_root: v.clone(),
        temp_dir: d.path().join("temp"),
        marker: v.join(".install-test"),
    };
    let _held = acquire_install_lock(&targets).await.unwrap();
    ensure_instance_free(&targets, "1.21.1").await.unwrap();
    fs::create_dir_all(&v).unwrap();
    fs::write(v.join("1.21.1.json"), "another installation").unwrap();
    assert!(reserve_instance(&targets).is_err());
    let err: Result<(), _> = Err(LauncherError::Cancelled);
    assert!(finalize_install(&targets, err).await.is_err());
    assert!(v.join("1.21.1.json").exists(), "cleaned other writer");
}

#[tokio::test]
async fn rollback_only_removes_own_reservation() {
    let d = tempfile::tempdir().unwrap();
    let v = d.path().join("versions/Pack");
    let targets = InstallTargets {
        game_dir: d.path().to_owned(),
        instance_dir: v.clone(),
        content_root: v.clone(),
        temp_dir: d.path().join("temp"),
        marker: v.join(".install-test"),
    };
    reserve_instance(&targets).unwrap();
    fs::write(v.join("partial.jar"), "partial").unwrap();
    let result: Result<(), _> = Err(LauncherError::Cancelled);
    assert!(finalize_install(&targets, result).await.is_err());
    assert!(!v.exists());
    reserve_instance(&targets).unwrap();
    fs::remove_file(&targets.marker).unwrap();
    finalize_install(&targets, Ok(())).await.unwrap();
    assert!(v.exists() && !targets.marker.exists());
}

#[test]
fn custom_overrides_copy_only_manifest_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let out = root.join("out");
    fs::create_dir_all(root.join("custom/config")).unwrap();
    fs::write(root.join("custom/config/example.toml"), b"custom").unwrap();
    fs::create_dir_all(root.join("overrides")).unwrap();
    fs::write(root.join("overrides/ignored"), b"default").unwrap();
    copy_overrides(root, &out, Some("custom/")).unwrap();
    assert_eq!(
        fs::read(out.join("config/example.toml")).unwrap(),
        b"custom"
    );
    assert!(!out.join("ignored").exists());
    for name in ["../other", "/root", ".", "missing", "custom/./config"] {
        assert!(copy_overrides(root, &out, Some(name)).is_err());
    }
}
