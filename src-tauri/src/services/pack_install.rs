//! 资源包与光影包的下载和安装。
//!
//! 普通安装复用内容相同的文件，拒绝覆盖同名的本地修改。更新由各自的安装服务处理。

use crate::errors::LauncherError;
use crate::models::DownloadJob;
use crate::models::modpack::*;
use crate::services::{config, download, launcher};
use crate::utils::file_utils;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};

/// 下载版本的主文件，未标记主文件时选择第一个文件。返回实际文件名，供调用方定位暂存结果。
pub(super) async fn download_version(
    version: &ModrinthModpackVersion,
    target_dir: &Path,
) -> Result<String, LauncherError> {
    let file = version
        .files
        .iter()
        .find(|file| file.primary)
        .or_else(|| version.files.first())
        .ok_or_else(|| {
            LauncherError::Custom(format!("版本 {} 没有可下载的文件", version.version_number))
        })?;

    file_utils::validate_file_name_or_error(&file.filename)?;

    let job = DownloadJob {
        url: file.url.clone(),
        fallback_urls: Vec::new(),
        path: target_dir.join(&file.filename),
        size: file.size,
        hash: (!file.hashes.sha1.trim().is_empty()).then(|| file.hashes.sha1.clone()),
    };

    let http = download::get_http_client();
    let state = Arc::new(AtomicBool::new(true));
    let cancel = Arc::new(AtomicBool::new(false));
    let downloaded = Arc::new(AtomicU64::new(0));
    let since_last = Arc::new(AtomicU64::new(0));

    download::download_file(
        &http,
        &job,
        &file.url,
        &state,
        &cancel,
        &downloaded,
        &since_last,
    )
    .await?;

    Ok(file.filename.clone())
}

/// 在游戏目录内暂存下载内容，取得实例锁后才提交到目标目录。
/// 如果下载期间游戏目录、隔离路径或实例状态已不符合预期，则放弃提交。
pub(super) async fn install_pack(
    instance: &str,
    game: &Path,
    packs: &Path,
    folder: &str,
    version: &ModrinthModpackVersion,
) -> Result<String, LauncherError> {
    let staging = tempfile::tempdir_in(game)?;
    let name = download_version(version, staging.path()).await?;
    let _lock = crate::services::instance::acquire_instance_lock(game).await?;
    let _run = crate::services::instance::lock_content(game, instance, packs).await?;
    let config = config::load_config()?;
    let root = launcher::isolation::content_root(&config, game, instance);
    if Path::new(&config.game_dir) != game
        || root.join(folder) != packs
        || !game
            .join("versions")
            .join(instance)
            .join(format!("{instance}.json"))
            .is_file()
    {
        return Err(LauncherError::Custom(
            "下载期间实例、游戏目录或隔离设置已变更".into(),
        ));
    }
    fs::create_dir_all(packs)?;
    publish_pack(&staging.path().join(&name), &packs.join(&name))?;
    Ok(name)
}

/// 使用不可覆盖的提交操作，防止检查完成后其他进程新建的同名文件被替换。
fn publish_pack(staged: &Path, target: &Path) -> Result<(), LauncherError> {
    if target.is_file() && file_utils::sha1_file(staged)? == file_utils::sha1_file(target)? {
        return Ok(());
    }
    tempfile::TempPath::try_from_path(staged)?
        .persist_noclobber(target)
        .map_err(|e| {
            LauncherError::Custom(format!(
                "无法安装 {}，请检查是否有同名文件: {}",
                target.display(),
                e.error
            ))
        })?;
    Ok(())
}

#[test]
fn ordinary_pack_install_preserves_local_edits_and_reuses_identical_files() {
    let d = tempfile::tempdir().unwrap();
    for kind in ["resourcepacks", "shaderpacks"] {
        let dir = d.path().join(kind);
        fs::create_dir(&dir).unwrap();
        let target = dir.join("pack.zip");
        let staged = d.path().join("new.zip");
        fs::write(&staged, b"user").unwrap();
        publish_pack(&staged, &target).unwrap();
        fs::write(&staged, b"user").unwrap();
        publish_pack(&staged, &target).unwrap();
        fs::write(&staged, b"new").unwrap();
        assert!(publish_pack(&staged, &target).is_err());
        assert_eq!(fs::read(target).unwrap(), b"user");
    }
}
