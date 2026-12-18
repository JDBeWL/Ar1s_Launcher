//! 光影包安装与更新
//!
//! 与资源包安装同源，但 Modrinth 上光影包挂在 `iris` / `optifine` 两个 loader 下，
//! 一个包通常两个都标。这里按实例实际装的光影加载器挑 loader，落盘位置是实例的 `shaderpacks` 目录。

use crate::errors::LauncherError;
use crate::models::DownloadJob;
use crate::models::modpack::*;
use crate::services::{config, download, launcher, modrinth};
use crate::utils::file_utils;
use log::info;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};

/// Modrinth 给光影包标的两个 loader；搜索时两个一起传，等于「Iris 或 OptiFine 能用的」
const SHADER_LOADERS: [&str; 2] = ["iris", "optifine"];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledShaderPack {
    pub version_id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    pub file_name: String,
}

/// 一个本地文件对应的可更新版本
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaderPackUpdate {
    pub file_name: String,
    pub version_id: String,
    pub project_id: String,
    pub version_number: String,
}

struct PackContext {
    game_dir: PathBuf,
    packs_dir: PathBuf,
    game_version: String,
}

pub struct ShaderPackInstaller {
    modrinth: modrinth::ModrinthService,
}

static INSTALLER: std::sync::LazyLock<ShaderPackInstaller> =
    std::sync::LazyLock::new(ShaderPackInstaller::new);

pub fn get_installer() -> &'static ShaderPackInstaller {
    &INSTALLER
}

impl ShaderPackInstaller {
    fn new() -> Self {
        Self {
            modrinth: modrinth::ModrinthService::new(),
        }
    }

    pub async fn search_cf(
        &self,
        instance_name: &str,
        query: Option<String>,
        limit: Option<u32>,
        offset: Option<u32>,
        sort_by: Option<String>,
    ) -> Result<ModrinthSearchResponse, LauncherError> {
        let context = resolve_context(instance_name).await?;
        crate::services::curseforge::catalog::search(
            &context.game_version,
            None,
            query,
            limit,
            offset,
            sort_by,
        )
        .await
    }

    pub async fn install_cf(
        &self,
        instance_name: String,
        project_id: String,
    ) -> Result<InstalledShaderPack, LauncherError> {
        let context = resolve_context(&instance_name).await?;
        let version = crate::services::curseforge::catalog::shader_version(
            &project_id,
            &context.game_version,
        )
        .await?;
        install_version(&instance_name, &context.packs_dir, version).await
    }

    pub async fn search(
        &self,
        instance_name: &str,
        query: Option<String>,
        limit: Option<u32>,
        offset: Option<u32>,
        sort_by: Option<String>,
    ) -> Result<ModrinthSearchResponse, LauncherError> {
        let context = resolve_context(instance_name).await?;
        self.modrinth
            .search_projects_with_loader_mode(
                "shader",
                query,
                Some(vec![context.game_version]),
                Some(loaders()),
                None,
                limit,
                offset,
                sort_by,
                true,
            )
            .await
    }

    pub async fn get_versions(
        &self,
        instance_name: &str,
        project_id: &str,
    ) -> Result<Vec<ModrinthModpackVersion>, LauncherError> {
        let context = resolve_context(instance_name).await?;
        self.modrinth
            .get_project_versions(
                project_id,
                Some(vec![context.game_version]),
                Some(loaders()),
            )
            .await
    }

    pub async fn install(
        &self,
        instance_name: String,
        project_id: String,
        version_id: Option<String>,
    ) -> Result<InstalledShaderPack, LauncherError> {
        let context = resolve_context(&instance_name).await?;
        let version = match version_id.filter(|id| !id.trim().is_empty()) {
            Some(id) => self.modrinth.get_version(&id).await?,
            None => self
                .modrinth
                .get_project_versions(
                    &project_id,
                    Some(vec![context.game_version.clone()]),
                    Some(loaders()),
                )
                .await?
                .into_iter()
                .next()
                .ok_or_else(|| {
                    LauncherError::Custom("该光影包没有适配此实例版本的文件".to_string())
                })?,
        };

        install_version(&instance_name, &context.packs_dir, version).await
    }

    /// 用本地文件的 sha1 反查最新版本；已是最新的文件不会出现在结果里
    pub async fn check_updates(
        &self,
        instance_name: String,
    ) -> Result<Vec<ShaderPackUpdate>, LauncherError> {
        let context = resolve_context(&instance_name).await?;
        let files = list_local_packs(&context.packs_dir);
        if files.is_empty() {
            return Ok(Vec::new());
        }

        // 并行分片算哈希：串行循环只用得上一个核；指纹没变的文件沿用上次结论
        let (hashes, by_hash) =
            tokio::task::spawn_blocking(move || file_utils::sha1_index_cached(&files))
                .await
                .map_err(|e| LauncherError::Custom(format!("计算光影包哈希失败: {}", e)))?;

        let versions = self
            .modrinth
            .check_updates(hashes, vec![context.game_version.clone()], loaders())
            .await?;

        let mut updates = Vec::new();
        for (hash, version) in versions {
            let Some(file_name) = by_hash.get(&hash) else {
                continue;
            };
            let already_latest = version
                .files
                .iter()
                .any(|file| file.hashes.sha1.eq_ignore_ascii_case(hash.as_str()));
            if already_latest {
                continue;
            }
            updates.push(ShaderPackUpdate {
                file_name: file_name.clone(),
                version_id: version.id,
                project_id: version.project_id,
                version_number: version.version_number,
            });
        }

        updates.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        Ok(updates)
    }

    pub async fn update(
        &self,
        instance_name: String,
        file_name: String,
        version_id: String,
    ) -> Result<InstalledShaderPack, LauncherError> {
        let context = resolve_context(&instance_name).await?;
        fs::create_dir_all(&context.packs_dir)?;

        file_utils::validate_file_name_or_error(&file_name)?;
        let old_path = context.packs_dir.join(&file_name);
        if !old_path.is_file() {
            return Err(LauncherError::Custom(format!(
                "光影包文件不存在: {}",
                file_name
            )));
        }

        let version = self.modrinth.get_version(&version_id).await?;

        // 先下到临时目录，成功后再替换；下载失败不会把旧版本删掉
        // staging 每次更新独立（并发更新互不踩），作用域结束整体清掉，失败路径也不留半截文件
        let staging = context.game_dir.join("temp").join(format!(
            "shaderpack-staging-{}",
            file_utils::unique_suffix()
        ));
        fs::create_dir_all(&staging)?;
        let _staging_guard = file_utils::TempPathGuard(staging.clone());
        let staged_name = download_version(&version, &staging).await?;
        let staged_path = staging.join(&staged_name);
        let final_path = context.packs_dir.join(&staged_name);

        let _lock = crate::services::instance::acquire_instance_lock(&context.game_dir).await?;
        let root = launcher::isolation::content_root_for(&context.game_dir, &instance_name);
        if root.join("shaderpacks") != context.packs_dir
            || Path::new(&config::load_config()?.game_dir) != context.game_dir
        {
            return Err(LauncherError::Custom(
                "下载期间游戏目录或隔离设置已变更".into(),
            ));
        }
        file_utils::commit_pack_update(&old_path, &staged_path, &final_path, || {
            crate::services::shaderpack::rename_selection(&root, &file_name, &staged_name)
        })?;

        info!("光影包更新: {} -> {}", file_name, staged_name);

        Ok(InstalledShaderPack {
            version_id: version.id,
            project_id: version.project_id,
            name: version.name,
            version_number: version.version_number,
            file_name: staged_name,
        })
    }
}

fn loaders() -> Vec<String> {
    SHADER_LOADERS.iter().map(|name| name.to_string()).collect()
}

/// 光影包只要知道 MC 版本就能筛选，加载器维度统一按 iris + optifine 处理
async fn resolve_context(instance_name: &str) -> Result<PackContext, LauncherError> {
    let info = crate::services::instance::get_instance_info(instance_name).await?;

    let game_version = info
        .game_version
        .filter(|version| !version.is_empty())
        .ok_or_else(|| LauncherError::Custom("无法确定实例的 Minecraft 版本".to_string()))?;

    let config = config::load_config()?;
    let game_dir = PathBuf::from(&config.game_dir);
    let packs_dir =
        launcher::isolation::content_root_for(&game_dir, instance_name).join("shaderpacks");

    Ok(PackContext {
        game_dir,
        packs_dir,
        game_version,
    })
}

async fn install_version(
    instance_name: &str,
    target: &Path,
    version: ModrinthModpackVersion,
) -> Result<InstalledShaderPack, LauncherError> {
    fs::create_dir_all(target)?;
    let file_name = download_version(&version, target).await?;
    info!(
        "实例 {} 安装光影包 {} ({})",
        instance_name, version.name, file_name
    );
    Ok(InstalledShaderPack {
        version_id: version.id,
        project_id: version.project_id,
        name: version.name,
        version_number: version.version_number,
        file_name,
    })
}

async fn download_version(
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

/// shaderpacks 目录下的 zip，返回绝对路径与文件名
fn list_local_packs(packs_dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = fs::read_dir(packs_dir) else {
        return Vec::new();
    };

    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let file_name = path.file_name()?.to_str()?.to_string();
            file_name
                .to_ascii_lowercase()
                .ends_with(".zip")
                .then_some((path, file_name))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{SHADER_LOADERS, list_local_packs};
    use std::fs;

    #[test]
    fn test_list_local_packs_only_returns_zips() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::write(dir.path().join("a.zip"), b"a").unwrap();
        fs::write(dir.path().join("B.ZIP"), b"b").unwrap();
        fs::write(dir.path().join("notes.txt"), b"c").unwrap();
        fs::create_dir(dir.path().join("unzipped")).unwrap();

        let mut names: Vec<String> = list_local_packs(dir.path())
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        names.sort();
        assert_eq!(names, vec!["B.ZIP".to_string(), "a.zip".to_string()]);
    }

    #[test]
    fn test_list_local_packs_tolerates_missing_directory() {
        assert!(list_local_packs(std::path::Path::new("does-not-exist")).is_empty());
    }

    #[tokio::test]
    #[ignore = "downloads one public shader ZIP into a temporary directory"]
    async fn live_cf_shader_install() {
        let dir = tempfile::tempdir().unwrap();
        let version = crate::services::curseforge::catalog::shader_version("627557", "26.4")
            .await
            .unwrap();
        let hash = version.files[0].hashes.sha1.clone();
        let installed = super::install_version("test", dir.path(), version)
            .await
            .unwrap();
        let path = dir.path().join(installed.file_name);
        assert_eq!(crate::utils::file_utils::sha1_file(&path).unwrap(), hash);
        assert!(zip::ZipArchive::new(std::fs::File::open(path).unwrap()).is_ok());
    }

    #[test]
    fn test_shader_loaders_cover_both_mods() {
        assert!(SHADER_LOADERS.contains(&"iris"));
        assert!(SHADER_LOADERS.contains(&"optifine"));
    }
}
