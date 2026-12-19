//! 版本资源整合与下载
//!
//! 解析版本继承关系并下载客户端、依赖库和资源。元数据按来源优先级分批并发请求，
//! 文件下载优先使用成功返回元数据的源。

use super::batch::{check_cancelled, download_batch};
use super::http::get_http_client;
use super::source::{self as download_sources, DownloadSource};
use crate::errors::LauncherError;
use crate::models::{DownloadJob, VersionManifest};
use crate::services::config::{self, load_config};
use crate::services::file_verification::{AssetIndex, parse_asset_index};
use crate::services::instance;
use crate::utils::{file_utils, minecraft};
use log::{info, warn};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::AtomicBool};
use tauri::{Emitter, Window};

/// 只补这份版本 JSON 自己声明的库（不递归父版本），供加载器装完后补齐
///
/// Fabric/Quilt 的「安装」只写一份 profile、库文件没人下；Forge/NeoForge 已下过自己那批，这里按在位跳过
pub async fn ensure_declared_libraries(
    game_dir: &Path,
    version_json: &serde_json::Value,
    window: &Window,
    cancel: Arc<AtomicBool>,
) -> Result<(), LauncherError> {
    let config = load_config()?;
    let libraries_base_dir = game_dir.join("libraries");
    let source = DownloadSource::from_setting(config.download_mirror.as_deref());

    let mut downloads = Vec::new();
    collect_libraries(version_json, &libraries_base_dir, source, &mut downloads)?;

    if downloads.is_empty() {
        return Ok(());
    }

    info!("补下载加载器库文件: {} 个", downloads.len());
    download_batch(game_dir, downloads, window, cancel, None).await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VersionDownloadScope {
    Full(crate::services::java::JavaArch),
    Core,
}

/// 根据本次启动选定的 JVM 架构准备版本文件，确保修复和启动选择相同的原生库。
pub async fn process_and_download_version(
    java_path: Option<String>,
    expected_game_dir: Option<String>,
    version_id: String,
    mirror: Option<String>,
    window: &Window,
    cancel: Arc<AtomicBool>,
) -> Result<(), LauncherError> {
    let config = config::for_game_dir(expected_game_dir.as_deref())?;
    let root = crate::services::launcher::java::resolve_game_dir(&config.game_dir);
    let id = version_id.clone();
    let arch = tokio::task::spawn_blocking(move || {
        crate::services::launcher::java::preflight_arch(&config, &id, java_path.as_deref())
    })
    .await??;
    download_version(
        root,
        version_id,
        mirror,
        window,
        VersionDownloadScope::Full(arch),
        cancel,
    )
    .await
}

/// 只准备加载器安装和启动校验需要的原版核心：版本 JSON + client jar
pub async fn ensure_version_core(
    game_dir: &Path,
    version_id: String,
    mirror: Option<String>,
    window: &Window,
    cancel: Arc<AtomicBool>,
) -> Result<(), LauncherError> {
    download_version(
        game_dir.to_owned(),
        version_id,
        mirror,
        window,
        VersionDownloadScope::Core,
        cancel,
    )
    .await
}

/// 在 `.ar1s` 中准备共享的原版核心并返回版本元数据，不额外创建可见实例。
pub async fn ensure_shared_core(
    root: &Path,
    mc: &str,
    mirror: Option<&str>,
    window: &Window,
    cancel: Arc<AtomicBool>,
) -> Result<serde_json::Value, LauncherError> {
    let source = DownloadSource::from_setting(mirror);
    prepare_shared_core(
        root,
        mc,
        source,
        &cancel,
        async || {
            let (json, _, selected) = fetch_version_json(&get_http_client(), mc, source).await?;
            Ok((json, selected))
        },
        async |job| download_batch(root, vec![job], window, cancel.clone(), None).await,
    )
    .await
}

async fn prepare_shared_core(
    root: &Path,
    mc: &str,
    source: DownloadSource,
    cancel: &AtomicBool,
    fetch: impl AsyncFnOnce() -> Result<(serde_json::Value, DownloadSource), LauncherError>,
    download: impl AsyncFnOnce(DownloadJob) -> Result<(), LauncherError>,
) -> Result<serde_json::Value, LauncherError> {
    check_cancelled(cancel)?;
    let dir = minecraft::core_dir(root, mc)?;
    let (profile, source, publish) = match minecraft::read_core(root, mc) {
        Ok(json) => (json, source, false),
        Err(_) => {
            let (json, source) = fetch().await?;
            if !minecraft::core_manifest_valid(&json, mc) {
                return Err(LauncherError::Custom(format!("无效的原版核心配置：{mc}")));
            }
            (json, source, true)
        }
    };
    check_cancelled(cancel)?;
    fs::create_dir_all(&dir)?;
    let job = client_job(&profile, &dir, mc, source)?;
    if !verified_client(job.clone()).await? {
        // 只复用与官方清单摘要一致的客户端。既不修改旧实例，也不继承其自定义参数。
        let existing = root.join("versions").join(mc).join(format!("{mc}.jar"));
        let target = job.clone();
        let reused =
            tokio::task::spawn_blocking(move || reuse_client(&existing, &target)).await??;
        check_cancelled(cancel)?;
        if !reused {
            download(job.clone()).await?;
        }
        if !verified_client(job).await? {
            return Err(LauncherError::Custom(format!("共享客户端 {mc} 缺失或损坏")));
        }
    }
    check_cancelled(cancel)?;
    if publish {
        let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer(&mut tmp, &profile)?;
        tmp.persist(dir.join(format!("{mc}.json")))
            .map_err(|e| e.error)?;
    }
    Ok(profile)
}

fn reuse_client(existing: &Path, target: &DownloadJob) -> Result<bool, LauncherError> {
    let Some(hash) = target.hash.as_deref() else {
        return Ok(false);
    };
    if !file_utils::verify_file(existing, Some(hash), target.size).unwrap_or(false) {
        return Ok(false);
    }
    let mut copy = tempfile::NamedTempFile::new_in(target.path.parent().unwrap())?;
    std::io::copy(&mut fs::File::open(existing)?, &mut copy)?;
    if !file_utils::verify_file(copy.path(), Some(hash), target.size)? {
        return Ok(false);
    }
    copy.persist(&target.path).map_err(|e| e.error)?;
    Ok(true)
}

async fn download_version(
    game_dir: PathBuf,
    version_id: String,
    mirror: Option<String>,
    window: &Window,
    scope: VersionDownloadScope,
    cancel: Arc<AtomicBool>,
) -> Result<(), LauncherError> {
    let mut visited = std::collections::HashSet::new();

    // 核心下载的调用方已持锁，加载器修复会自行重新加锁。
    let guard = match scope {
        VersionDownloadScope::Full(_) => {
            Some(crate::services::instance::acquire_instance_lock(&game_dir).await?)
        }
        VersionDownloadScope::Core => None,
    };
    download_version_inner(
        version_id.clone(),
        mirror,
        window,
        scope,
        &mut visited,
        &game_dir,
        &cancel,
    )
    .await?;
    check_cancelled(&cancel)?;
    drop(guard);
    if let VersionDownloadScope::Full(arch) = scope {
        crate::services::loaders::artifacts::repair(&game_dir, &version_id, &cancel).await?;
        tokio::task::spawn_blocking(move || confirm_inherited_files(&game_dir, &version_id, arch))
            .await??;
    }
    check_cancelled(&cancel)
}

fn confirm_inherited_files(
    game_dir: &Path,
    id: &str,
    arch: crate::services::java::JavaArch,
) -> Result<(), LauncherError> {
    let missing = crate::services::file_verification::validate_for_arch(game_dir, id, arch)?;
    if let Some(first) = missing.first() {
        return Err(LauncherError::Custom(format!(
            "版本 {id} 仍有 {} 个文件需要修复，{first}",
            missing.len()
        )));
    }
    Ok(())
}

async fn download_version_inner(
    version_id: String,
    mirror: Option<String>,
    window: &Window,
    scope: VersionDownloadScope,
    visited: &mut std::collections::HashSet<String>,
    game_dir: &Path,
    cancel: &Arc<AtomicBool>,
) -> Result<(), LauncherError> {
    check_cancelled(cancel)?;
    // 环形继承链（A 继承 B、B 又继承 A）会让下面的递归永不终止，按已处理的版本 id 去重
    file_utils::validate_version_id_or_error(&version_id)?;
    if visited.len() > minecraft::MAX_INHERITS_DEPTH {
        return Err(LauncherError::Custom("版本继承链过深".into()));
    }
    if !visited.insert(version_id.clone()) {
        return Err(LauncherError::Custom(format!(
            "版本继承链存在循环: {} 重复出现",
            version_id
        )));
    }

    let source = mirror
        .as_deref()
        .map(|value| DownloadSource::from_setting(Some(value)))
        .unwrap_or(DownloadSource::Official);

    let version_dir = file_utils::version_dir(&game_dir.join("versions"), &version_id)?;
    let _run = instance::acquire_run_lock(game_dir, &version_id).await?;
    instance::ensure_installed(&version_dir)?;

    // 全新版本只在下载完成后发布，任一阶段失败都由 TempDir 清理自己的文件。
    let target = version_dir;
    let staging = stage_version(&target)?;
    let version_dir = staging.as_ref().map_or(target.as_path(), |dir| dir.path());

    let client = get_http_client();

    // 整合包/mod 加载器版本：本地 JSON 存在且有 inheritsFrom
    let local_version_json_path = version_dir.join(format!("{}.json", version_id));
    let existing = if staging.is_none() {
        load_or_repair_profile(
            game_dir,
            &version_id,
            &local_version_json_path,
            scope,
            cancel,
            async |mc| {
                let (profile, _, _) = fetch_version_json(&client, mc, source).await?;
                Ok(profile)
            },
        )
        .await?
    } else {
        None
    };
    let has_profile = existing.is_some();
    let (mut version_json, text, download_source) = if let Some(mut local_json) = existing {
        if scope == VersionDownloadScope::Core {
            check_base_identity(game_dir, &version_id, &local_json)?;
        }
        if let Some(inherits_from) = local_json["inheritsFrom"].as_str() {
            file_utils::validate_version_id_or_error(inherits_from)?;
            info!("版本 {} 继承自 {}", version_id, inherits_from);
            if let Some(mc) = minecraft::shared_core(&local_json) {
                let mut core =
                    ensure_shared_core(game_dir, mc, mirror.as_deref(), window, cancel.clone())
                        .await?;
                if let VersionDownloadScope::Full(arch) = scope {
                    crate::services::launcher::adapt_java_arch(&mut core, arch);
                    let jobs = collect_dependencies(&client, &core, game_dir, source).await?;
                    if !jobs.is_empty() {
                        download_batch(game_dir, jobs, window, cancel.clone(), None).await?;
                    }
                }
            } else {
                Box::pin(download_version_inner(
                    inherits_from.to_string(),
                    mirror.clone(),
                    window,
                    scope,
                    visited,
                    game_dir,
                    cancel,
                ))
                .await?;
            }

            check_cancelled(cancel)?;
            if let VersionDownloadScope::Full(arch) = scope {
                crate::services::launcher::adapt_java_arch(&mut local_json, arch);
                let jobs = collect_dependencies(&client, &local_json, game_dir, source).await?;
                if !jobs.is_empty() {
                    download_batch(game_dir, jobs, window, cancel.clone(), None).await?;
                }
            }
            return check_cancelled(cancel);
        }

        // 有些外部实例只提供本地客户端或显式 jar 引用。已有客户端通过校验时，
        // 补库和资源不应因缺少客户端下载地址而中断，也不能写错同名 JAR。
        if let VersionDownloadScope::Full(arch) = scope
            && needs_local_client(&local_json, &version_id)
        {
            verify_local_client(&local_json, game_dir).await?;
            crate::services::launcher::adapt_java_arch(&mut local_json, arch);
            let jobs = collect_dependencies(&client, &local_json, game_dir, source).await?;
            if !jobs.is_empty() {
                download_batch(game_dir, jobs, window, cancel.clone(), None).await?;
            }
            return check_cancelled(cancel);
        }
        (local_json, String::new(), source)
    } else {
        let (profile, _, source) = fetch_version_json(&client, &version_id, source).await?;
        if !minecraft::core_manifest_valid(&profile, &version_id) {
            return Err(LauncherError::Custom(format!(
                "无效的原版核心配置：{version_id}"
            )));
        }
        let text = serde_json::to_string(&profile)?;
        (profile, text, source)
    };

    let core = client_job(&version_json, version_dir, &version_id, download_source)?;
    // 旧安装在写入 JSON 前退出时可能只剩 JAR，不能把恰好同名的其他文件覆盖掉。
    if !has_profile && staging.is_none() && core.path.try_exists()? {
        verify_orphan(&core).await?;
    }
    let mut downloads = vec![core.clone()];
    if let VersionDownloadScope::Full(arch) = scope {
        crate::services::launcher::adapt_java_arch(&mut version_json, arch);
        downloads
            .extend(collect_dependencies(&client, &version_json, game_dir, download_source).await?);
    }
    let mapping = staging.as_ref().map(|dir| (dir.path(), target.as_path()));
    download_batch(game_dir, downloads, window, cancel.clone(), mapping).await?;
    check_cancelled(cancel)?;
    if !has_profile {
        publish_version(staging, &target, &version_id, &text, core, cancel).await?;
        if let Err(e) = instance::save_profile_backup(&target, &version_id) {
            warn!("无法保存版本配置备份：{e}");
        }
    }
    if let Ok(game_dir_str) = config::get_game_dir() {
        let _ = window.emit("game-dir-changed", &game_dir_str);
    }
    Ok(())
}

/// 读取已有配置。优先保留本地修改，其次用安装时的快照，最后尝试按已知原版版本号修复。
async fn load_or_repair_profile(
    root: &Path,
    id: &str,
    path: &Path,
    scope: VersionDownloadScope,
    cancel: &AtomicBool,
    fetch: impl AsyncFnOnce(&str) -> Result<serde_json::Value, LauncherError>,
) -> Result<Option<serde_json::Value>, LauncherError> {
    let dir = path.parent().unwrap();
    let original = match fs::read(path) {
        Ok(data) => Some(data),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let parsed = original
        .as_deref()
        .and_then(|data| serde_json::from_slice::<serde_json::Value>(data).ok());
    if parsed
        .as_ref()
        .is_some_and(|v| instance::profile_intact(dir, id, v))
    {
        return Ok(parsed);
    }
    if scope == VersionDownloadScope::Core {
        return if original.is_none() {
            Ok(None)
        } else {
            Err(LauncherError::Custom(
                "已有版本配置损坏，请先修复实例".into(),
            ))
        };
    }
    let custom = parsed.as_ref().is_some_and(instance::custom_profile);
    // 修正缺失或错位的 id，禁止借用其他同名客户端。保留已有加载器与启动参数。
    let restored = parsed
        .filter(|v| v.is_object() && v["id"] != id)
        .map(|mut v| {
            v["id"] = serde_json::json!(id);
            v
        })
        .filter(|v| instance::profile_intact(dir, id, v));
    let profile = if let Some(json) = restored {
        json
    } else if let Some(json) = instance::read_profile_backup(dir, id)? {
        json
    } else if original.is_none() && !dir.join("instance.json").try_exists()? {
        return Ok(None);
    } else {
        if custom {
            return Err(LauncherError::Custom(
                "自定义版本配置损坏，缺少备份，已保留原文件。请重新安装对应的加载器".into(),
            ));
        }
        let mc = vanilla_repair_id(root, id)?;
        check_cancelled(cancel)?;
        let mut json = fetch(&mc).await?;
        if !minecraft::core_manifest_valid(&json, &mc) {
            return Err(LauncherError::Custom(format!("无效的原版核心配置：{mc}")));
        }
        json["id"] = serde_json::json!(id);
        let job = client_job(&json, dir, id, DownloadSource::Official)?;
        if job.path.try_exists()? {
            verify_orphan(&job).await?;
        }
        json
    };
    replace_profile(path, original.as_deref(), &profile, cancel)?;
    Ok(Some(profile))
}

/// 没有本地快照的旧版实例仅允许恢复可确认身份的原版。禁止用原版覆盖加载器。
fn vanilla_repair_id(root: &Path, id: &str) -> Result<String, LauncherError> {
    let versions = root.join("versions");
    let dir = file_utils::version_dir(&versions, id)?;
    let metadata = dir.join("instance.json");
    let client = instance::client_version(&versions, id);
    if metadata.try_exists()? {
        let meta: serde_json::Value = serde_json::from_slice(&fs::read(metadata)?)?;
        if meta["type"] == "modpack"
            || meta["loader"].is_string()
            || meta["modpack_id"].is_string()
            || !dir.join(format!("{id}.jar")).is_file()
        {
            return Err(LauncherError::Custom(
                "缺少加载器配置备份，请重新安装对应的整合包或加载器".into(),
            ));
        }
        if let Some(mc) = meta["minecraft"].as_str() {
            file_utils::validate_version_id_or_error(mc)?;
            if client.as_deref().is_some_and(|v| v != mc) {
                return Err(LauncherError::Custom(
                    "客户端与实例版本不匹配，已保留原文件".into(),
                ));
            }
            return Ok(mc.to_owned());
        }
    }
    Ok(client.unwrap_or_else(|| id.to_owned()))
}

fn replace_profile(
    path: &Path,
    original: Option<&[u8]>,
    json: &serde_json::Value,
    cancel: &AtomicBool,
) -> Result<(), LauncherError> {
    check_cancelled(cancel)?;
    let dir = path.parent().unwrap();
    let mut stage = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut stage, json)?;
    if let Some(old) = original {
        // 保留损坏的原件，便于找回自定义参数。不要覆盖下载过程中已经变化的配置。
        if fs::read(path)? != old {
            return Err(LauncherError::Custom("版本配置已改变，请重新检查".into()));
        }
        let mut backup = tempfile::Builder::new()
            .prefix("damaged-")
            .suffix(".json")
            .tempfile_in(dir)?;
        backup.write_all(old)?;
        backup.keep().map_err(|e| e.error)?;
        check_cancelled(cancel)?;
        stage.persist(path).map_err(|e| e.error)?;
    } else {
        stage.persist_noclobber(path).map_err(|e| e.error)?;
    }
    Ok(())
}

fn needs_local_client(profile: &serde_json::Value, id: &str) -> bool {
    profile["downloads"]["client"]["url"].as_str().is_none()
        || profile["jar"].as_str().is_some_and(|jar| jar != id)
}

async fn verify_local_client(
    profile: &serde_json::Value,
    game: &Path,
) -> Result<(), LauncherError> {
    let (id, path) = minecraft::client_jar(profile, game)?;
    let client = &profile["downloads"]["client"];
    let own = profile["id"] == id;
    let hash = client["sha1"].as_str().filter(|_| own).map(str::to_owned);
    let size = client["size"].as_u64().filter(|_| own).unwrap_or(0);
    if !tokio::task::spawn_blocking(move || file_utils::verify_file(&path, hash.as_deref(), size))
        .await??
    {
        return Err(LauncherError::Custom(format!(
            "本地客户端 {id} 缺失或损坏，版本配置未提供可用的下载地址"
        )));
    }
    Ok(())
}

async fn verify_orphan(core: &DownloadJob) -> Result<(), LauncherError> {
    if core.hash.is_none() || !verified_client(core.clone()).await? {
        return Err(LauncherError::Custom(
            "目录中存在无法确认来源的同名 JAR，已保留原文件".into(),
        ));
    }
    Ok(())
}

async fn verified_client(core: DownloadJob) -> Result<bool, LauncherError> {
    tokio::task::spawn_blocking(move || {
        file_utils::verify_file(&core.path, core.hash.as_deref(), core.size)
    })
    .await?
}

/// 新安装与已有目录补 JSON 共用提交前校验。取消或核心缺失时绝不发布版本。
/// 校验客户端并确认任务未取消后才发布版本描述。
/// 新目录整体重命名，已有目录仅补入缺失的 JSON，避免覆盖其他进程创建的版本。
async fn publish_version(
    staging: Option<tempfile::TempDir>,
    target: &Path,
    id: &str,
    text: &str,
    core: DownloadJob,
    cancel: &AtomicBool,
) -> Result<(), LauncherError> {
    check_cancelled(cancel)?;
    if !verified_client(core).await? {
        return Err(LauncherError::Custom(format!("版本 {id} 客户端缺失或损坏")));
    }
    let name = format!("{id}.json");
    if let Some(dir) = staging {
        fs::write(dir.path().join(name), text)?;
        if target.try_exists()? {
            return Err(LauncherError::Custom("版本目录已存在".into()));
        }
        check_cancelled(cancel)?;
        fs::rename(dir.path(), target)?;
    } else {
        let mut profile = tempfile::NamedTempFile::new_in(target)?;
        profile.write_all(text.as_bytes())?;
        check_cancelled(cancel)?;
        profile
            .persist_noclobber(target.join(name))
            .map_err(|e| e.error)?;
    }
    Ok(())
}

fn stage_version(target: &Path) -> std::io::Result<Option<tempfile::TempDir>> {
    if target.try_exists()? {
        return Ok(None);
    }
    let parent = target.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    tempfile::Builder::new()
        .prefix(".download-")
        .tempdir_in(parent)
        .map(Some)
}

/// 同一批下载源并发请求，全部失败后再尝试下一批。返回解析结果、原始文本和实际命中的源。
async fn fetch_version_json(
    client: &reqwest::Client,
    version_id: &str,
    source: DownloadSource,
) -> Result<(serde_json::Value, String, DownloadSource), LauncherError> {
    let (primary, fallback) = source.manifest_batches();

    if let Some(result) = race_version_sources(client, version_id, primary).await {
        return Ok(result);
    }
    if let Some(result) = race_version_sources(client, version_id, fallback).await {
        return Ok(result);
    }

    Err(LauncherError::Custom(format!(
        "无法从任何下载源获取版本 {}",
        version_id
    )))
}

async fn race_version_sources(
    client: &reqwest::Client,
    version_id: &str,
    sources: Vec<(DownloadSource, String)>,
) -> Option<(serde_json::Value, String, DownloadSource)> {
    if sources.is_empty() {
        return None;
    }

    let mut tasks = tokio::task::JoinSet::new();
    for (candidate, manifest_url) in sources {
        let client = client.clone();
        let version_id = version_id.to_string();
        tasks.spawn(async move {
            let result =
                fetch_version_json_from(&client, &version_id, candidate, &manifest_url).await;
            (manifest_url, candidate, result)
        });
    }

    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok((_url, candidate, Ok((json, text)))) => {
                tasks.abort_all();
                return Some((json, text, candidate));
            }
            Ok((url, _candidate, Err(error))) => {
                warn!("从 {} 获取版本 {} 失败: {}", url, version_id, error)
            }
            Err(e) => warn!("获取版本 {} 的元数据任务异常终止: {}", version_id, e),
        }
    }

    None
}

async fn fetch_version_json_from(
    client: &reqwest::Client,
    version_id: &str,
    source: DownloadSource,
    manifest_url: &str,
) -> Result<(serde_json::Value, String), LauncherError> {
    let manifest: VersionManifest = client
        .get(manifest_url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let version = manifest
        .versions
        .iter()
        .find(|v| v.id == version_id)
        .ok_or_else(|| {
            LauncherError::localized(
                "version_not_found",
                format!("版本 {} 不存在", version_id),
                vec![version_id.to_string()],
            )
        })?;

    let version_json_url = download_sources::version_json_url(&version.url, source);
    let text = client
        .get(&version_json_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let version_json: serde_json::Value = serde_json::from_str(&text)
        .or_else(|_| serde_json::from_str(text.trim_start_matches('\u{feff}')))
        .map_err(|_| LauncherError::Custom(format!("无法解析版本JSON for {}", version_id)))?;

    Ok((version_json, text))
}

/// 子版本也能单独声明资源索引。与校验器一样，逐层处理索引、对象和库。
async fn collect_dependencies(
    client: &reqwest::Client,
    version_json: &serde_json::Value,
    game_dir: &Path,
    source: DownloadSource,
) -> Result<Vec<DownloadJob>, LauncherError> {
    let mut downloads = Vec::new();
    if let Some(job) = crate::services::file_verification::log_config(game_dir, version_json) {
        downloads.push(job);
    }
    collect_assets(
        client,
        version_json,
        &game_dir.join("assets"),
        source,
        &mut downloads,
    )
    .await?;
    collect_libraries(
        version_json,
        &game_dir.join("libraries"),
        source,
        &mut downloads,
    )?;
    Ok(downloads)
}

fn client_job(
    version_json: &serde_json::Value,
    version_dir: &Path,
    version_id: &str,
    source: DownloadSource,
) -> Result<DownloadJob, LauncherError> {
    let client_info = &version_json["downloads"]["client"];
    let client_url = client_info["url"]
        .as_str()
        .ok_or_else(|| LauncherError::Custom("无法获取客户端下载URL".to_string()))?;
    let client_size = client_info["size"].as_u64().unwrap_or(0);
    let client_hash = client_info["sha1"].as_str().map(|h| h.to_string());
    let client_jar_path = version_dir.join(format!("{}.jar", version_id));

    let urls = download_sources::client_jar_urls(source, Some(client_url), client_hash.as_deref());
    let Some(primary_url) = urls.first() else {
        return Err(LauncherError::Custom("无法构造客户端下载地址".to_string()));
    };

    Ok(DownloadJob::new(
        primary_url.clone(),
        urls.into_iter().skip(1).collect(),
        client_jar_path,
        client_size,
        client_hash,
    ))
}

async fn collect_assets(
    client: &reqwest::Client,
    version_json: &serde_json::Value,
    assets_base_dir: &Path,
    source: DownloadSource,
    downloads: &mut Vec<DownloadJob>,
) -> Result<(), LauncherError> {
    let Some(assets_index_id) =
        crate::services::file_verification::asset_index_id(&version_json["assetIndex"])?
    else {
        return Ok(());
    };
    let indexes = assets_base_dir.join("indexes");
    fs::create_dir_all(&indexes)?;
    let assets_index_path = indexes.join(format!("{assets_index_id}.json"));
    let descriptor = version_json["assetIndex"].clone();
    let path = assets_index_path.clone();
    let local = tokio::task::spawn_blocking(move || {
        fs::read(path)
            .ok()
            .and_then(|bytes| parse_asset_index(&bytes, &descriptor))
    })
    .await
    .map_err(|e| LauncherError::Custom(format!("读取资源索引失败: {e}")))?;
    let index = match local {
        Some(index) => index,
        None => {
            download_asset_index(
                client,
                &version_json["assetIndex"],
                assets_index_id,
                source,
                &assets_index_path,
            )
            .await?
        }
    };

    let objects_dir = assets_base_dir.join("objects");
    let jobs = tokio::task::spawn_blocking(move || {
        let mut jobs = Vec::new();
        collect_asset_objects(index, &objects_dir, source, &mut jobs);
        jobs
    })
    .await
    .map_err(|e| LauncherError::Custom(format!("生成资源任务失败: {e}")))?;
    downloads.extend(jobs);
    Ok(())
}

fn store_asset_index(
    bytes: &[u8],
    descriptor: &serde_json::Value,
    target: &Path,
) -> Result<AssetIndex, LauncherError> {
    let index = parse_asset_index(bytes, descriptor)
        .ok_or_else(|| LauncherError::Custom("资源索引校验失败".into()))?;
    let dir = target
        .parent()
        .ok_or_else(|| LauncherError::Custom("资源索引路径无效".into()))?;
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    staged.write_all(bytes)?;
    staged.persist(target).map_err(|e| e.error)?;
    Ok(index)
}

async fn download_asset_index(
    client: &reqwest::Client,
    descriptor: &serde_json::Value,
    index_id: &str,
    source: DownloadSource,
    target: &Path,
) -> Result<AssetIndex, LauncherError> {
    let urls = download_sources::asset_index_urls(
        source,
        descriptor["url"].as_str(),
        descriptor["sha1"].as_str(),
        index_id,
    );
    let mut last_error = None;
    for url in urls {
        let result = async {
            let bytes = client
                .get(url)
                .send()
                .await?
                .error_for_status()?
                .bytes()
                .await?;
            let target = target.to_owned();
            let descriptor = descriptor.clone();
            tokio::task::spawn_blocking(move || store_asset_index(&bytes, &descriptor, &target))
                .await
                .map_err(|e| LauncherError::Custom(format!("保存资源索引失败: {e}")))?
        }
        .await;
        match result {
            Ok(index) => return Ok(index),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| LauncherError::Custom("无法获取资源索引".into())))
}

fn collect_asset_objects(
    index: AssetIndex,
    objects_dir: &Path,
    source: DownloadSource,
    downloads: &mut Vec<DownloadJob>,
) {
    for (hash, size) in index {
        let prefix = &hash[..2];
        let urls = download_sources::asset_object_urls(source, prefix, &hash);
        let Some(primary_url) = urls.first() else {
            continue;
        };

        downloads.push(DownloadJob::new(
            primary_url.clone(),
            urls.into_iter().skip(1).collect(),
            objects_dir.join(prefix).join(&hash),
            size,
            Some(hash),
        ));
    }
}

fn collect_libraries(
    version_json: &serde_json::Value,
    libraries_base_dir: &Path,
    source: DownloadSource,
    downloads: &mut Vec<DownloadJob>,
) -> Result<(), LauncherError> {
    fs::create_dir_all(libraries_base_dir)?;

    for file in crate::utils::library::resolve_library_files(version_json) {
        // relative_path 可能来自镜像返回的 downloads.artifact.path，
        // 带穿越段的值会让 join 逃出 libraries/，校验不过直接跳过
        if !file_utils::is_safe_relative_path(&file.relative_path) {
            warn!("库文件路径可疑，已跳过: {}", file.relative_path);
            continue;
        }

        if crate::services::loaders::artifacts::generated(&file.relative_path, file.url.as_deref())
        {
            continue;
        }
        let target_path = libraries_base_dir.join(&file.relative_path);

        // maven 回退路径才按“文件已在位”跳过；官方 artifact 的续传/校验交给下载状态
        if file.from_maven
            && file_utils::verify_file(&target_path, file.sha1.as_deref(), file.size)?
        {
            continue;
        }

        let urls = download_sources::library_urls(source, &file.relative_path, file.url.as_deref());
        let Some(primary_url) = urls.first() else {
            continue;
        };

        downloads.push(DownloadJob::new(
            primary_url.clone(),
            urls.into_iter().skip(1).collect(),
            target_path,
            file.size,
            file.sha1,
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn local_client_without_url_allows_dependency_repair_only_for_valid_archives() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path();
        let dir = game.join("versions/local");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("local.jar");
        for json in [
            serde_json::json!({"id":"local","mainClass":"Main"}),
            serde_json::json!({"id":"alias","jar":"local","mainClass":"Main","downloads":{"client":{"url":"other"}}}),
        ] {
            assert!(super::needs_local_client(
                &json,
                json["id"].as_str().unwrap()
            ));
            std::fs::write(&path, "broken").unwrap();
            assert!(super::verify_local_client(&json, game).await.is_err());
            std::fs::write(&path, crate::utils::file_utils::test_jar_bytes()).unwrap();
            super::verify_local_client(&json, game).await.unwrap();
        }
    }

    #[tokio::test]
    async fn profile_repair_preserves_loader_and_refuses_an_unverified_replacement() {
        use super::*;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join("versions/Sky");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Sky.json");
        let scope = VersionDownloadScope::Full(crate::services::java::JavaArch::Unknown);
        let cancel = AtomicBool::new(false);
        let never_fetch = async |_: &str| -> Result<serde_json::Value, LauncherError> {
            panic!("应复用本地配置")
        };
        fs::write(
            &path,
            r#"{"inheritsFrom":"1.20.1","mainClass":"Loader","custom":1}"#,
        )
        .unwrap();
        let repaired = load_or_repair_profile(root, "Sky", &path, scope, &cancel, &never_fetch)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(repaired["id"], "Sky");
        assert_eq!(repaired["custom"], 1);
        instance::save_profile_backup(&dir, "Sky").unwrap();
        // 丢失子版本的主类后，仍可从父版本取得原版主类，但加载器不会工作。
        for broken in [
            r#"{"id":"Sky","inheritsFrom":"1.20.1"}"#,
            r#"{"id":"Sky","mainClass":"Loader"}"#,
            r#"{"id":"Sky","inheritsFrom":"1.20.1","mainClass":"Loader","arguments":{"game":"bad"}}"#,
        ] {
            fs::write(&path, broken).unwrap();
            let restored = load_or_repair_profile(root, "Sky", &path, scope, &cancel, &never_fetch)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(restored, repaired);
        }
        fs::write(&path, b"{").unwrap();
        let stopped = AtomicBool::new(true);
        assert!(
            load_or_repair_profile(root, "Sky", &path, scope, &stopped, &never_fetch)
                .await
                .unwrap_err()
                .is_cancelled()
        );
        assert_eq!(fs::read(&path).unwrap(), b"{");
        load_or_repair_profile(root, "Sky", &path, scope, &cancel, &never_fetch)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap(),
            repaired
        );
        fs::remove_file(instance::profile_backup(&dir)).unwrap();
        let partial = br#"{"id":"Sky","inheritsFrom":"1.20.1","mainClass":""}"#;
        fs::write(&path, partial).unwrap();
        assert!(
            load_or_repair_profile(root, "Sky", &path, scope, &cancel, &never_fetch)
                .await
                .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), partial);
        fs::write(&path, b"{").unwrap();
        fs::write(
            dir.join("instance.json"),
            r#"{"minecraft":"1.20.1","type":"modpack"}"#,
        )
        .unwrap();
        assert!(
            load_or_repair_profile(root, "Sky", &path, scope, &cancel, &never_fetch)
                .await
                .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), b"{");
    }

    #[tokio::test]
    async fn corrupt_vanilla_profile_is_replaced_only_after_validation() {
        use super::*;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join("versions/1.20.1");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("1.20.1.json");
        let scope = VersionDownloadScope::Full(crate::services::java::JavaArch::Unknown);
        let cancel = AtomicBool::new(false);
        let bytes = file_utils::test_jar_bytes();
        fs::write(dir.join("1.20.1.jar"), &bytes).unwrap();
        fs::write(&path, b"{").unwrap();
        let profile = json!({"id":"1.20.1","mainClass":"Main","downloads":{"client":{
            "url":"https://example.invalid/client.jar","sha1":file_utils::sha1_hex(&bytes),"size":bytes.len()
        }}});
        let run = async |value: serde_json::Value| {
            load_or_repair_profile(root, "1.20.1", &path, scope, &cancel, async |mc| {
                assert_eq!(mc, "1.20.1");
                Ok(value)
            })
            .await
        };
        assert!(run(json!({"id":"other"})).await.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{");
        run(profile).await.unwrap();
        assert!(
            crate::services::file_verification::validate_files(root, "1.20.1")
                .unwrap()
                .is_empty()
        );
        assert!(fs::read_dir(&dir).unwrap().flatten().any(|entry| {
            entry.file_name().to_string_lossy().starts_with("damaged-")
                && fs::read(entry.path()).unwrap() == b"{"
        }));
    }

    #[test]
    fn failed_install_can_retry_without_removing_existing_data() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("versions/1.20.1");
        for partial in [false, true] {
            let dir = super::stage_version(&target).unwrap().unwrap();
            if partial {
                std::fs::write(dir.path().join("client.part"), "partial").unwrap();
            }
            drop(dir);
            assert_eq!(
                std::fs::read_dir(target.parent().unwrap()).unwrap().count(),
                0
            );
        }
        std::fs::create_dir_all(target.join("saves")).unwrap();
        assert!(super::stage_version(&target).unwrap().is_none());
        assert!(target.join("saves").exists());
    }

    use super::{collect_asset_objects, collect_libraries};
    use crate::services::download::source::{
        BMCL_BASE, DownloadSource, HKMC_EO_BASE, HKMC_MAIN_BASE,
    };
    use crate::utils::minecraft::get_mc_os_name;
    use serde_json::json;

    #[tokio::test]
    async fn retry_preserves_unrecognized_orphan_jar() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("base.jar");
        std::fs::write(&path, b"keep").unwrap();
        let mut job =
            crate::models::DownloadJob::new("url".into(), Vec::new(), path.clone(), 4, None);
        assert!(super::verify_orphan(&job).await.is_err());
        job.hash = Some(crate::utils::file_utils::sha1_hex(b"data"));
        assert!(super::verify_orphan(&job).await.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");
        job.hash = Some(crate::utils::file_utils::sha1_hex(b"keep"));
        super::verify_orphan(&job).await.unwrap();
    }

    #[tokio::test]
    async fn only_a_complete_uncancelled_client_can_publish() {
        use std::sync::atomic::AtomicBool;
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("versions/base");
        let profile = json!({"id":"base","downloads":{"client":{"url":"https://example.invalid/client","size":4,"sha1":crate::utils::file_utils::sha1_hex(b"data")}}});
        for (bytes, cancelled) in [
            (None, false),
            (Some(b"oops"), false),
            (Some(b"data"), true),
            (Some(b"data"), false),
        ] {
            let stage = super::stage_version(&target).unwrap().unwrap();
            let job = super::client_job(&profile, stage.path(), "base", DownloadSource::Official)
                .unwrap();
            if let Some(data) = bytes {
                std::fs::write(&job.path, data).unwrap();
            }
            let result = super::publish_version(
                Some(stage),
                &target,
                "base",
                &profile.to_string(),
                job,
                &AtomicBool::new(cancelled),
            )
            .await;
            let ok = !cancelled && bytes == Some(b"data");
            if cancelled {
                assert!(result.as_ref().unwrap_err().is_cancelled());
            }
            assert_eq!(result.is_ok(), ok);
            assert_eq!(target.exists(), ok);
            assert_eq!(
                std::fs::read_dir(target.parent().unwrap()).unwrap().count(),
                usize::from(ok)
            );
        }
        assert!(target.join("base.json").is_file());
        assert_eq!(std::fs::read(target.join("base.jar")).unwrap(), b"data");
    }

    #[tokio::test]
    async fn inherited_profile_repairs_its_own_index_objects_and_libraries() {
        use std::fs;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for sub in ["versions/child", "versions/base", "assets/indexes"] {
            fs::create_dir_all(root.join(sub)).unwrap();
        }
        fs::write(
            root.join("versions/base/base.json"),
            r#"{"id":"base","mainClass":"Main","assetIndex":{"id":"parent"}}"#,
        )
        .unwrap();
        fs::write(
            root.join("versions/base/base.jar"),
            crate::utils::file_utils::test_jar_bytes(),
        )
        .unwrap();
        fs::write(root.join("assets/indexes/parent.json"), r#"{"objects":{}}"#).unwrap();
        let hash = crate::utils::file_utils::sha1_hex(b"data");
        let index = json!({"objects":{"sound":{"hash":hash,"size":4}}}).to_string();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/custom.json", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{index}",
                index.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        let profile = json!({"id":"child","inheritsFrom":"base","assetIndex":{"id":"custom","url":url},
            "libraries":[{"downloads":{"artifact":{"path":"lib.jar","size":4,"sha1":hash}}}]});
        fs::write(root.join("versions/child/child.json"), profile.to_string()).unwrap();
        assert!(
            super::confirm_inherited_files(root, "child", crate::services::java::JavaArch::Unknown)
                .is_err()
        );
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        let jobs = super::collect_dependencies(&client, &profile, root, DownloadSource::Official)
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(jobs.len(), 2);
        assert!(root.join("assets/indexes/custom.json").is_file());
        assert!(
            super::confirm_inherited_files(root, "child", crate::services::java::JavaArch::Unknown)
                .is_err()
        );
        for job in jobs {
            fs::create_dir_all(job.path.parent().unwrap()).unwrap();
            fs::write(job.path, b"data").unwrap();
        }
        super::confirm_inherited_files(root, "child", crate::services::java::JavaArch::Unknown)
            .unwrap();
        assert!(
            super::collect_dependencies(
                &client,
                &json!({"inheritsFrom":"base"}),
                root,
                DownloadSource::Official
            )
            .await
            .unwrap()
            .is_empty()
        );
        assert!(
            super::collect_dependencies(
                &client,
                &json!({"assetIndex":{"id":"missing"}}),
                root,
                DownloadSource::Official
            )
            .await
            .is_err()
        );
    }

    #[test]
    fn test_asset_objects_become_download_jobs() {
        let dir = tempfile::tempdir().unwrap();
        let objects = dir.path().join("objects");
        let index = json!({
            "objects": {
                "minecraft/sounds/a.ogg": {
                    "hash": "0123456789012345678901234567890123456789",
                    "size": 1234
                }
            }
        });

        let mut jobs = Vec::new();
        let parsed =
            super::parse_asset_index(&serde_json::to_vec(&index).unwrap(), &json!({})).unwrap();
        collect_asset_objects(parsed, &objects, DownloadSource::HkmcMain, &mut jobs);

        assert_eq!(jobs.len(), 1);
        // 首选 MC 光速主线路，EO 与 BMCL 作为备用，官方资源站兜底
        assert_eq!(
            jobs[0].url,
            format!(
                "{}/assets/01/0123456789012345678901234567890123456789",
                HKMC_MAIN_BASE
            )
        );
        assert_eq!(
            jobs[0].fallback_urls[0],
            format!(
                "{}/assets/01/0123456789012345678901234567890123456789",
                HKMC_EO_BASE
            )
        );
        assert_eq!(
            jobs[0].fallback_urls[1],
            format!(
                "{}/assets/01/0123456789012345678901234567890123456789",
                BMCL_BASE
            )
        );
        assert_eq!(
            jobs[0].fallback_urls.last().unwrap(),
            "https://resources.download.minecraft.net/01/0123456789012345678901234567890123456789"
        );
        assert!(
            jobs[0]
                .path
                .ends_with("01/0123456789012345678901234567890123456789")
        );
        assert_eq!(jobs[0].size, 1234);
    }

    #[test]
    fn corrupt_index_is_replaced_only_after_validation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("17.json");
        std::fs::write(&path, "old").unwrap();
        let invalid = br#"{"objects":{"a":{"hash":"x","size":1}}}"#;
        assert!(super::store_asset_index(invalid, &json!({}), &path).is_err());
        let valid = br#"{"objects":{}}"#;
        assert!(super::store_asset_index(valid, &json!({"sha1":"wrong"}), &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        super::store_asset_index(
            valid,
            &json!({"sha1":crate::utils::file_utils::sha1_hex(valid)}),
            &path,
        )
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), valid);
    }

    #[test]
    fn empty_maven_jar_is_queued_for_repair() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("com/example/tool/1.0/tool-1.0.jar");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"").unwrap();
        let mut jobs = vec![];
        collect_libraries(
            &json!({"libraries":[{"name":"com.example:tool:1.0"}]}),
            dir.path(),
            DownloadSource::Official,
            &mut jobs,
        )
        .unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].path, path);
    }

    fn current_os() -> &'static str {
        get_mc_os_name()
    }

    fn native_classifier() -> String {
        format!("natives-{}", current_os())
    }

    fn run(
        version: &serde_json::Value,
        source: DownloadSource,
    ) -> (Vec<crate::models::DownloadJob>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let libraries = dir.path().join("libraries");
        let mut jobs = Vec::new();
        collect_libraries(version, &libraries, source, &mut jobs).unwrap();
        (jobs, dir)
    }

    #[test]
    fn test_collect_keeps_common_and_native_jars() {
        let classifier = native_classifier();
        let main = "com/example/native/1.0/native-1.0.jar";
        let native = format!("com/example/native/1.0/native-1.0-{classifier}.jar");
        let version = json!({
            "libraries": [{
                "name": "com.example:native:1.0",
                "natives": { current_os(): classifier },
                "downloads": {
                    "artifact": { "path": main, "url": format!("https://libraries.minecraft.net/{main}") },
                    "classifiers": {
                        classifier: { "path": native, "url": format!("https://libraries.minecraft.net/{native}") }
                    }
                }
            }]
        });

        let (jobs, _dir) = run(&version, DownloadSource::Official);

        assert_eq!(jobs.len(), 2);
        assert!(jobs.iter().any(|j| j.path.ends_with(main)));
        assert!(jobs.iter().any(|j| j.path.ends_with(&native)));
    }

    #[test]
    fn test_classifiers_only_library_has_no_main_job() {
        let classifier = native_classifier();
        let native =
            format!("org/lwjgl/lwjgl/lwjgl-platform/2.9.2/lwjgl-platform-2.9.2-{classifier}.jar");
        let version = json!({
            "libraries": [{
                "name": "org.lwjgl.lwjgl:lwjgl-platform:2.9.2",
                "natives": { current_os(): classifier },
                "downloads": {
                    "classifiers": {
                        classifier: { "path": native, "url": format!("https://libraries.minecraft.net/{native}") }
                    }
                }
            }]
        });

        let (jobs, _dir) = run(&version, DownloadSource::Official);

        assert_eq!(jobs.len(), 1);
        assert!(jobs[0].url.ends_with(&native));
        assert!(
            !jobs[0].url.ends_with("lwjgl-platform-2.9.2.jar"),
            "只有 classifiers 的库不该被拼出主 jar：{}",
            jobs[0].url
        );
    }

    #[test]
    fn test_declared_url_uses_mirror_with_official_fallback() {
        let path = "com/example/tool/1.0/tool-1.0.jar";
        let official = format!("https://libraries.minecraft.net/{path}");
        let version = json!({
            "libraries": [{
                "name": "com.example:tool:1.0",
                "downloads": { "artifact": { "path": path, "url": official } }
            }]
        });

        let (jobs, _dir) = run(&version, DownloadSource::HkmcMain);

        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].url, format!("{}/maven/{path}", HKMC_MAIN_BASE));
        assert_eq!(
            jobs[0].fallback_urls.last().map(String::as_str),
            Some(official.as_str())
        );
    }

    #[test]
    fn test_maven_fallback_uses_mirror_maven() {
        let version = json!({
            "libraries": [{
                "name": "com.example:tool:1.0",
                "url": "https://libraries.minecraft.net/"
            }]
        });

        let (jobs, _dir) = run(&version, DownloadSource::Bmcl);

        assert_eq!(jobs.len(), 1);
        assert_eq!(
            jobs[0].url,
            format!("{}/maven/com/example/tool/1.0/tool-1.0.jar", BMCL_BASE)
        );
        assert_eq!(
            jobs[0].fallback_urls.last().map(String::as_str),
            Some("https://libraries.minecraft.net/com/example/tool/1.0/tool-1.0.jar")
        );

        let (jobs, _dir) = run(&version, DownloadSource::Official);
        assert_eq!(
            jobs[0].url,
            "https://libraries.minecraft.net/com/example/tool/1.0/tool-1.0.jar"
        );
        // 官方优先时镜像作为备用，首选源不可用仍能回退
        assert_eq!(
            jobs[0].fallback_urls[0],
            format!("{}/maven/com/example/tool/1.0/tool-1.0.jar", BMCL_BASE)
        );
    }
}

fn check_base_identity(
    root: &Path,
    id: &str,
    json: &serde_json::Value,
) -> Result<(), LauncherError> {
    let actual =
        crate::services::instance::find_real_minecraft_version(id, json, &root.join("versions"));
    if crate::services::instance::client_version(&root.join("versions"), id)
        .is_some_and(|jar| jar != id)
        || json["inheritsFrom"].is_string()
        || actual.as_deref() != Some(id)
        || json["id"] != id
    {
        return Err(LauncherError::Custom(format!(
            "基础版本 {id} 已被其他实例占用，请先重命名该实例"
        )));
    }
    Ok(())
}
#[test]
fn core_rejects_version_alias() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("versions/1.21.1");
    fs::create_dir_all(&base).unwrap();
    let profile = serde_json::json!({"id":"1.21.1"});
    assert!(check_base_identity(dir.path(), "1.21.1", &profile).is_ok());
    fs::write(base.join("instance.json"), r#"{"minecraft":"1.20.1"}"#).unwrap();
    assert!(check_base_identity(dir.path(), "1.21.1", &profile).is_err());
}

#[test]
fn regression_alias_with_metadata() {
    use std::io::Write;
    let root = tempfile::tempdir().unwrap();
    let base = root.path().join("versions/1.21.1");
    fs::create_dir_all(&base).unwrap();
    let mut jar = zip::ZipWriter::new(fs::File::create(base.join("1.21.1.jar")).unwrap());
    jar.start_file("version.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    jar.write_all(br#"{"id":"1.20.1"}"#).unwrap();
    drop(jar.finish().unwrap());
    let profile = serde_json::json!({"id":"1.21.1"});
    assert!(check_base_identity(root.path(), "1.21.1", &profile).is_err());
    fs::write(base.join("instance.json"), r#"{"minecraft":"1.21.1"}"#).unwrap();
    assert!(
        check_base_identity(root.path(), "1.21.1", &profile).is_err(),
        "metadata hid conflicting jar"
    );
}

#[test]
fn legacy_client_reuse_checks_hash_and_isolates_user_files() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("client.jar");
    let target = dir.path().join("shared.jar");
    let bytes = file_utils::test_jar_bytes();
    let job = DownloadJob::new(
        "url".into(),
        vec![],
        target.clone(),
        bytes.len() as u64,
        Some(file_utils::sha1_hex(&bytes)),
    );
    fs::write(&original, vec![0u8; bytes.len()]).unwrap();
    assert!(!reuse_client(&original, &job).unwrap());
    assert!(!target.exists());
    fs::write(&original, &bytes).unwrap();
    assert!(reuse_client(&original, &job).unwrap());
    fs::write(target, b"changed cache").unwrap();
    assert_eq!(fs::read(original).unwrap(), bytes);
}

#[tokio::test]
async fn shared_core_downloads_once_and_repairs_without_publishing_a_version() {
    use std::cell::Cell;
    let root = tempfile::tempdir().unwrap();
    let mc = "1.12.2";
    let source = DownloadSource::Official;
    let cancel = AtomicBool::new(false);
    let client = file_utils::test_jar_bytes();
    let json = serde_json::json!({"id":mc,"mainClass":"Main","downloads":{"client":{
        "url":"https://example.invalid/client.jar","sha1":file_utils::sha1_hex(&client),"size":client.len()
    }}});
    let dir = minecraft::core_dir(root.path(), mc).unwrap();
    let jar = dir.join("1.12.2.jar");
    let meta = dir.join("1.12.2.json");
    let requests = Cell::new(0);
    let downloads = Cell::new(0);
    let fetch = async || {
        requests.set(requests.get() + 1);
        Ok((json.clone(), source))
    };
    let download = async |job: DownloadJob| {
        assert_eq!(job.path, jar);
        downloads.set(downloads.get() + 1);
        fs::write(job.path, &client)?;
        Ok(())
    };
    let run = async || {
        prepare_shared_core(root.path(), mc, source, &cancel, &fetch, &download)
            .await
            .unwrap()
    };
    assert_eq!(run().await, json);
    assert_eq!(run().await, json);
    assert_eq!((requests.get(), downloads.get()), (1, 1));
    fs::write(&jar, b"corrupt").unwrap();
    run().await;
    assert_eq!((requests.get(), downloads.get()), (1, 2));
    fs::write(&meta, b"{").unwrap();
    run().await;
    assert_eq!((requests.get(), downloads.get()), (2, 2));
    assert_eq!(minecraft::read_core(root.path(), mc).unwrap(), json);
    assert!(!root.path().join("versions").exists());
}
