//! 模组安装与更新
//!
//! 按实例的游戏版本和加载器筛选 Modrinth 与 CurseForge 文件。
//! Modrinth 安装可选补齐必需依赖，更新检查通过 SHA-1 识别已重命名的模组。

mod files;
mod plan;

use crate::errors::LauncherError;
use crate::models::DownloadJob;
use crate::models::modpack::*;
use crate::services::{config, curseforge, instance, launcher, modrinth};
use crate::utils::file_utils;
use log::info;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::task::JoinSet;

/// 一次安装最多补多少个依赖，防止作者写坏依赖链把磁盘塞满
const MAX_INSTALLED_MODS: usize = 64;

/// 一次安装/更新所在的实例环境
#[derive(Clone)]
struct ModContext {
    concurrency: usize,
    game_dir: PathBuf,
    mods_dir: PathBuf,
    game_version: String,
    /// Modrinth 的加载器 id：forge / fabric / quilt / neoforge
    loader: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMod {
    pub version_id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    pub file_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModInstallResult {
    pub installed: Vec<InstalledMod>,
}

/// 一个本地文件对应的可更新版本
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdate {
    pub target: String,
    pub expected_sha1: String,
    /// 本地文件名（可能带 .disabled 后缀）
    pub file_name: String,
    pub version_id: String,
    pub project_id: String,
    pub version_number: String,
}

pub struct ModInstaller {
    modrinth: modrinth::ModrinthService,
    cf: curseforge::CurseForgeService,
}

static INSTALLER: std::sync::LazyLock<ModInstaller> = std::sync::LazyLock::new(ModInstaller::new);

pub fn get_installer() -> &'static ModInstaller {
    &INSTALLER
}

impl ModInstaller {
    fn new() -> Self {
        Self {
            modrinth: modrinth::ModrinthService::new(),
            cf: curseforge::CurseForgeService::new(),
        }
    }

    pub async fn search_mods(
        &self,
        instance_name: &str,
        query: Option<String>,
        limit: Option<u32>,
        offset: Option<u32>,
        sort_by: Option<String>,
    ) -> Result<ModrinthSearchResponse, LauncherError> {
        let context = resolve_context(instance_name).await?;
        self.modrinth
            .search_projects(
                "mod",
                query,
                Some(vec![context.game_version]),
                Some(vec![context.loader]),
                None,
                limit,
                offset,
                sort_by,
            )
            .await
    }

    /// CurseForge 模组搜索：同样按实例版本与加载器过滤，结果转成 Modrinth 同构
    pub async fn search_cf_mods(
        &self,
        instance_name: &str,
        query: Option<String>,
        limit: Option<u32>,
        offset: Option<u32>,
        sort_by: Option<String>,
    ) -> Result<ModrinthSearchResponse, LauncherError> {
        let context = resolve_context(instance_name).await?;
        let result = self
            .cf
            .search(
                curseforge::CfResource::Mods,
                query.clone(),
                Some(vec![context.game_version.clone()]),
                Some(vec![context.loader.clone()]),
                None,
                limit,
                offset,
                sort_by.clone(),
            )
            .await;
        // 麦块的项目索引有时落后于文件库。保持版本和加载器限制，改查独立索引。
        match result {
            Ok(page) if page.total_hits > 0 || !page.hits.is_empty() => Ok(page),
            _ => {
                curseforge::catalog::search(
                    &context.game_version,
                    Some(&context.loader),
                    query,
                    limit,
                    offset,
                    sort_by,
                )
                .await
            }
        }
    }

    /// CurseForge 模组的文件列表（文件即版本），带实例版本过滤
    pub async fn get_cf_mod_versions(
        &self,
        instance_name: &str,
        project_id: &str,
    ) -> Result<Vec<ModrinthModpackVersion>, LauncherError> {
        let context = resolve_context(instance_name).await?;
        let files = self
            .cf
            .get_files(
                curseforge::CfResource::Mods,
                project_id,
                Some(&context.game_version),
            )
            .await?;
        Ok(
            compatible_cf_files(&files, &context.loader, &context.game_version)
                .into_iter()
                .map(curseforge::CurseForgeService::file_to_modrinth_version)
                .collect(),
        )
    }

    /// 安装指定的 CurseForge 文件。省略 `file_id` 时选择首个兼容文件。
    /// 此路径只安装所选模组，即使通过 SHA-1 找到 Modrinth 下载源也不解析其依赖。
    pub async fn install_cf_mod(
        &self,
        instance_name: String,
        project_id: String,
        file_id: Option<String>,
    ) -> Result<ModInstallResult, LauncherError> {
        let context = resolve_context(&instance_name).await?;
        let files = self
            .cf
            .get_files(
                curseforge::CfResource::Mods,
                &project_id,
                Some(&context.game_version),
            )
            .await?;

        let compatible = compatible_cf_files(&files, &context.loader, &context.game_version);
        let selected = match file_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            Some(id) => compatible
                .into_iter()
                .find(|file| file.id.to_string() == id)
                .ok_or_else(|| {
                    LauncherError::localized(
                        "mod_file_not_found",
                        "未找到指定的模组文件",
                        Vec::new(),
                    )
                })?,
            None => compatible
                .into_iter()
                .next()
                .ok_or_else(no_compatible_file)?,
        };

        let matches =
            curseforge::match_modrinth_files(std::slice::from_ref(selected), &self.modrinth).await;
        let mut urls = selected.download_urls(&matches).into_iter();
        let url = urls.next().ok_or_else(|| {
            LauncherError::Custom(
                "未找到可自动下载的同一文件，请在 CurseForge 页面手动下载".to_string(),
            )
        })?;
        files::validate_jar_name(&selected.file_name)?;
        let file_name = selected.file_name.clone();
        let job = DownloadJob {
            url,
            fallback_urls: urls.collect(),
            path: context.mods_dir.join(&file_name),
            size: selected.file_length,
            hash: (!selected.sha1.trim().is_empty()).then(|| selected.sha1.trim().to_owned()),
        };
        files::install(&context, &instance_name, vec![job]).await?;

        info!("实例 {} 安装 CurseForge 模组 {}", instance_name, file_name);
        Ok(ModInstallResult {
            installed: vec![InstalledMod {
                version_id: selected.id.to_string(),
                project_id: selected.project_id.to_string(),
                name: selected.display_name.clone(),
                version_number: selected.display_name.clone(),
                file_name,
            }],
        })
    }

    pub async fn get_mod_versions(
        &self,
        instance_name: &str,
        project_id: &str,
    ) -> Result<Vec<ModrinthModpackVersion>, LauncherError> {
        let context = resolve_context(instance_name).await?;
        self.modrinth
            .get_project_versions(
                project_id,
                Some(vec![context.game_version]),
                Some(vec![context.loader]),
            )
            .await
    }

    pub async fn install_mod(
        &self,
        instance_name: String,
        project_id: String,
        version_id: Option<String>,
        install_dependencies: bool,
    ) -> Result<ModInstallResult, LauncherError> {
        let context = resolve_context(&instance_name).await?;
        let versions =
            plan::resolve(&context, project_id, version_id, install_dependencies).await?;
        let mut jobs = Vec::with_capacity(versions.len());
        let mut installed = Vec::with_capacity(versions.len());
        for version in versions {
            let (file_name, job) = files::version_job(&version, &context.mods_dir)?;
            jobs.push(job);
            installed.push(InstalledMod {
                version_id: version.id,
                project_id: version.project_id,
                name: version.name,
                version_number: version.version_number,
                file_name,
            });
        }
        let added = files::install(&context, &instance_name, jobs).await?;
        // 保留主模组作为通知标题，依赖数量只统计本次新增的文件。
        let mut first = true;
        installed.retain(|item| std::mem::take(&mut first) || added.contains(&item.file_name));

        info!(
            "实例 {} 安装模组 {} 个（含依赖）",
            instance_name,
            installed.len()
        );
        Ok(ModInstallResult { installed })
    }

    /// 用本地文件的 sha1 反查最新版本；已是最新的文件不会出现在结果里
    pub async fn check_updates(
        &self,
        instance_name: String,
    ) -> Result<crate::models::UpdateReport<ModUpdate>, LauncherError> {
        let context = resolve_context(&instance_name).await?;
        let files = list_local_mods(&context.mods_dir)?;
        let total = files.len();
        if total == 0 {
            return Ok(crate::models::UpdateReport {
                total,
                matched: 0,
                updates: Vec::new(),
            });
        }

        // 哈希是 CPU 密集活，扔到阻塞线程池并按核数并行分片；
        // 指纹没变的文件直接沿用上次算出的内容哈希，不必重读
        let target = crate::services::instance::directory_target(&context.mods_dir)?;
        let (hashes, by_hash) =
            tokio::task::spawn_blocking(move || file_utils::sha1_index_cached(&files))
                .await
                .map_err(|e| LauncherError::Custom(format!("计算模组哈希失败: {}", e)))?;

        let versions = self
            .modrinth
            .check_updates(
                hashes,
                vec![context.game_version.clone()],
                vec![context.loader.clone()],
            )
            .await?;

        let mut matched = 0;
        let mut updates = Vec::new();
        for (hash, version) in versions {
            let Some(file_name) = by_hash.get(&hash) else {
                continue;
            };
            matched += 1;

            // 已是最新的文件也会被返回，靠版本内的 sha1 判断是否真的需要更新
            let already_latest = version
                .files
                .iter()
                .any(|file| file.hashes.sha1.eq_ignore_ascii_case(hash.as_str()));
            if already_latest {
                continue;
            }

            updates.push(ModUpdate {
                target: target.clone(),
                expected_sha1: hash,
                file_name: file_name.clone(),
                version_id: version.id,
                project_id: version.project_id,
                version_number: version.version_number,
            });
        }

        updates.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        Ok(crate::models::UpdateReport {
            total,
            matched,
            updates,
        })
    }

    pub async fn update_mod(
        &self,
        instance_name: String,
        file_name: String,
        version_id: String,
        expected_sha1: String,
        target: String,
        batch_id: Option<String>,
    ) -> Result<InstalledMod, LauncherError> {
        instance::check_update_target(&instance_name, "mods", &target)?;
        let context = resolve_context(&instance_name).await?;
        crate::services::instance::check_target(
            &crate::services::instance::directory_target(&context.mods_dir)?,
            &target,
        )?;
        files::validate_jar_name(file_name.strip_suffix(".disabled").unwrap_or(&file_name))?;
        let old_path = context.mods_dir.join(&file_name);
        if !old_path.is_file() {
            return Err(LauncherError::Custom(format!(
                "模组文件不存在: {}",
                file_name
            )));
        }
        let was_disabled = file_name.ends_with(".disabled");

        let version = self.modrinth.get_version(&version_id).await?;

        plan::ensure_compatible(&context, &version)?;
        let staging = files::staging_dir(&context.game_dir)?;
        let (staged_name, job) = files::version_job(&version, staging.path())?;
        let staged_path = job.path.clone();
        files::download_mod_file(job).await?;

        let final_name = if was_disabled {
            format!("{}.disabled", staged_name)
        } else {
            staged_name.clone()
        };
        let final_path = context.mods_dir.join(&final_name);

        // 备份到替换全程持锁，禁用自动备份时也必须拒绝修改运行中的实例。
        let _instance_lock = instance::acquire_instance_lock(&context.game_dir).await?;
        let _run =
            instance::lock_content(&context.game_dir, &instance_name, &context.mods_dir).await?;
        instance::check_target(&instance::directory_target(&context.mods_dir)?, &target)?;
        crate::services::saves::auto_backup_before_update(
            &instance_name,
            batch_id,
            &context.mods_dir,
        )
        .await?;
        context.check_target(&instance_name)?;
        replace_mod_update_target(&old_path, &staged_path, &final_path, &expected_sha1)?;

        info!("模组更新: {} -> {}", file_name, final_name);

        Ok(InstalledMod {
            version_id: version.id,
            project_id: version.project_id,
            name: version.name,
            version_number: version.version_number,
            file_name: final_name,
        })
    }
}

fn replace_mod_update_target(
    old_path: &Path,
    staged_path: &Path,
    final_path: &Path,
    expected_sha1: &str,
) -> Result<(), LauncherError> {
    if !old_path.is_file() {
        return Err(LauncherError::Custom(format!(
            "模组文件不存在或已被操作，更新已取消: {}",
            old_path.display()
        )));
    }
    file_utils::verify_update_source(old_path, expected_sha1)?;
    let alternate = if final_path.extension().is_some_and(|ext| ext == "disabled") {
        final_path.with_extension("")
    } else {
        final_path.with_extension("jar.disabled")
    };
    if alternate.try_exists()? {
        return Err(files::file_conflict(&alternate));
    }
    if old_path == final_path {
        return file_utils::replace_file_atomically(staged_path, final_path);
    }
    if final_path.try_exists()? {
        return Err(files::file_conflict(final_path));
    }
    // 旧文件被游戏占用时撤销新文件，避免同时加载两个版本。
    files::publish(staged_path, final_path)?;
    if let Err(error) = fs::remove_file(old_path) {
        fs::remove_file(final_path)?;
        return Err(error.into());
    }
    Ok(())
}

/// 依赖解析的并发上限：再多也只会把 Modrinth 的速率限制撞得更狠
const MAX_CONCURRENT_RESOLVES: usize = 8;

/// 从文件列表里挑实例加载器对应的变体；只有所有文件都没带 loader 标签时才保留原列表
///
/// CF 的 versions 不接受 loader 过滤，fabric 与 forge 变体混在同一列表里，
/// 直接取第一个会给 Forge 实例装上 Fabric 包
fn compatible_cf_files<'a>(
    files: &'a [curseforge::CfFile],
    loader: &str,
    game_version: &str,
) -> Vec<&'a curseforge::CfFile> {
    let matching = files
        .iter()
        .filter(|file| file.game_versions.iter().any(|tag| tag == game_version));
    let tagged = matching.clone().any(|file| {
        file.game_versions.iter().any(|tag| {
            ["Fabric", "Forge", "Quilt", "NeoForge"]
                .iter()
                .any(|known| tag.eq_ignore_ascii_case(known))
        })
    });
    matching
        .filter(|file| {
            !tagged
                || file
                    .game_versions
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(loader))
        })
        .collect()
}

fn no_compatible_file() -> LauncherError {
    LauncherError::localized(
        "mod_no_compatible_file",
        "该模组没有适配此实例版本与加载器的文件",
        Vec::new(),
    )
}

/// 按完成顺序处理错误，按输入顺序返回结果。出错时等其余任务退出再清理暂存目录。
async fn run_bounded<T, U, F>(
    items: Vec<T>,
    limit: usize,
    run: impl Fn(T) -> F,
) -> Result<Vec<U>, LauncherError>
where
    F: Future<Output = Result<U, LauncherError>> + Send + 'static,
    U: Send + 'static,
{
    let mut tasks = JoinSet::new();
    let mut results = Vec::with_capacity(items.len());
    let mut pending = items.into_iter().enumerate();
    loop {
        while tasks.len() < limit {
            let Some((index, item)) = pending.next() else {
                break;
            };
            let work = run(item);
            tasks.spawn(async move { work.await.map(|value| (index, value)) });
        }
        let Some(joined) = tasks.join_next().await else {
            break;
        };
        match joined
            .map_err(LauncherError::from)
            .and_then(|result| result)
        {
            Ok(item) => results.push(item),
            Err(error) => {
                tasks.shutdown().await;
                return Err(error);
            }
        }
    }
    results.sort_unstable_by_key(|(index, _)| *index);
    Ok(results.into_iter().map(|(_, value)| value).collect())
}

impl ModContext {
    fn check_target(&self, instance_name: &str) -> Result<(), LauncherError> {
        let config = config::load_config()?;
        let root = Path::new(&config.game_dir);
        if root != self.game_dir
            || !root.join("versions").join(instance_name).is_dir()
            || launcher::isolation::content_root(&config, root, instance_name).join("mods")
                != self.mods_dir
        {
            return Err(LauncherError::Custom(
                "实例目录已变更，请重新安装模组".into(),
            ));
        }
        Ok(())
    }
}

/// 从实例元数据里取 MC 版本与加载器，原版实例直接拒绝
async fn resolve_context(instance_name: &str) -> Result<ModContext, LauncherError> {
    let info = instance::get_instance_info(instance_name).await?;

    let loader = loader_slug(info.loader_type.as_deref()).ok_or_else(|| {
        LauncherError::Custom(
            "该实例没有安装模组加载器（Forge / Fabric / Quilt / NeoForge），无法管理模组"
                .to_string(),
        )
    })?;

    let game_version = info
        .game_version
        .filter(|version| !version.is_empty())
        .ok_or_else(|| {
            LauncherError::localized(
                "instance_version_unknown",
                "无法确定实例的 Minecraft 版本",
                Vec::new(),
            )
        })?;

    let config = config::load_config()?;
    let game_dir = PathBuf::from(&config.game_dir);
    crate::services::instance::check_target(
        &info.path,
        &game_dir
            .join("versions")
            .join(instance_name)
            .to_string_lossy(),
    )?;
    let mods_dir =
        launcher::isolation::content_root(&config, &game_dir, instance_name).join("mods");

    Ok(ModContext {
        concurrency: (config.download_threads as usize).clamp(1, MAX_CONCURRENT_RESOLVES),
        game_dir,
        mods_dir,
        game_version,
        loader: loader.to_string(),
    })
}

fn loader_slug(loader_type: Option<&str>) -> Option<&'static str> {
    match loader_type? {
        "Forge" => Some("forge"),
        "Fabric" => Some("fabric"),
        "Quilt" => Some("quilt"),
        "NeoForge" => Some("neoforge"),
        _ => None,
    }
}

/// mods 目录下的 jar（含 .disabled），返回绝对路径与文件名
fn list_local_mods(mods_dir: &Path) -> Result<Vec<(PathBuf, String)>, LauncherError> {
    if !mods_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut files = Vec::new();
    for entry in fs::read_dir(mods_dir)? {
        let path = entry?.path();
        if !path.is_file() {
            continue;
        }
        // 先转成 String 再 move path，否则 file_name 还借着 path 的字符串切片
        let Some(file_name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        if !(file_name.ends_with(".jar") || file_name.ends_with(".jar.disabled")) {
            continue;
        }
        files.push((path, file_name));
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::{compatible_cf_files, list_local_mods, loader_slug, replace_mod_update_target};
    use crate::services::curseforge::CfFile;
    use std::fs;

    fn cf_file(id: u64, name: &str, tags: &[&str]) -> CfFile {
        CfFile {
            id,
            file_name: name.to_string(),
            game_versions: tags.iter().map(|t| t.to_string()).collect(),
            ..CfFile::default()
        }
    }

    #[test]
    fn cf_does_not_combine_loader_and_version_from_different_files() {
        let files = vec![
            cf_file(1, "a.jar", &["26.3", "Fabric"]),
            cf_file(2, "b.jar", &["26.4", "NeoForge"]),
        ];
        assert_eq!(compatible_cf_files(&files, "fabric", "26.3")[0].id, 1);
        assert_eq!(compatible_cf_files(&files, "neoforge", "26.4")[0].id, 2);
        assert!(compatible_cf_files(&files, "fabric", "26.4").is_empty());
        assert!(compatible_cf_files(&files, "neoforge", "26.3").is_empty());
    }

    #[test]
    fn test_pick_loader_match_prefers_instance_loader_variant() {
        let files = vec![
            cf_file(1, "jei-fabric.jar", &["Fabric", "1.20.1"]),
            cf_file(2, "jei-forge.jar", &["Forge", "1.20.1"]),
        ];

        // 标签大小写在 CF 数据里不统一，按不区分大小写匹配
        let picked = compatible_cf_files(&files, "forge", "1.20.1")[0];
        assert_eq!(picked.file_name, "jei-forge.jar");

        let picked = compatible_cf_files(&files, "fabric", "1.20.1")[0];
        assert_eq!(picked.file_name, "jei-fabric.jar");
    }

    #[test]
    fn test_pick_loader_match_rejects_tagged_but_incompatible_files() {
        let files = vec![cf_file(1, "jei-fabric.jar", &["Fabric", "1.20.1"])];
        assert!(compatible_cf_files(&files, "neoforge", "1.20.1").is_empty());

        assert!(compatible_cf_files(&[], "forge", "1.20.1").is_empty());
    }

    #[test]
    fn test_pick_loader_match_falls_back_when_files_have_no_loader_tags() {
        let files = vec![
            cf_file(1, "jei-1.20.1.jar", &["1.20.1"]),
            cf_file(2, "jei-1.20.jar", &["1.20"]),
        ];
        let picked = compatible_cf_files(&files, "forge", "1.20.1")[0];
        assert_eq!(picked.file_name, "jei-1.20.1.jar");
    }

    #[test]
    fn test_pick_loader_match_does_not_hide_known_loader_mismatch() {
        let files = vec![
            cf_file(1, "jei-unknown.jar", &["1.20.1"]),
            cf_file(2, "jei-fabric.jar", &["Fabric", "1.20.1"]),
        ];
        assert!(compatible_cf_files(&files, "forge", "1.20.1").is_empty());
    }

    #[test]
    fn test_loader_slug_accepts_known_loaders_only() {
        assert_eq!(loader_slug(Some("Forge")), Some("forge"));
        assert_eq!(loader_slug(Some("NeoForge")), Some("neoforge"));
        assert_eq!(loader_slug(Some("None")), None);
        assert_eq!(loader_slug(None), None);
    }

    #[test]
    fn test_replace_mod_update_target_aborts_when_old_file_disappears() {
        let dir = tempfile::TempDir::new().unwrap();
        let old_path = dir.path().join("old.jar");
        let staged_path = dir.path().join("staging").join("new.jar");
        let final_path = dir.path().join("new.jar");
        fs::create_dir_all(staged_path.parent().unwrap()).unwrap();
        fs::write(&staged_path, b"new").unwrap();

        let error =
            replace_mod_update_target(&old_path, &staged_path, &final_path, "").unwrap_err();

        assert!(error.to_string().contains("模组文件不存在"));
        assert!(!final_path.exists());
        assert_eq!(fs::read(&staged_path).unwrap(), b"new");
    }

    #[test]
    fn update_preserves_disabled_state_and_rejects_existing_enabled_target() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.jar.disabled");
        let staged = dir.path().join("staged.jar");
        let target = dir.path().join("new.jar.disabled");
        let enabled = dir.path().join("new.jar");
        fs::write(&old, b"old").unwrap();
        fs::write(&staged, b"new").unwrap();
        fs::write(&enabled, b"other").unwrap();
        assert_eq!(
            replace_mod_update_target(
                &old,
                &staged,
                &target,
                &crate::utils::file_utils::sha1_hex(b"old")
            )
            .unwrap_err()
            .code(),
            "mod_file_conflict"
        );
        assert_eq!(fs::read(&old).unwrap(), b"old");
        assert_eq!(fs::read(&enabled).unwrap(), b"other");
        fs::remove_file(&enabled).unwrap();
        replace_mod_update_target(
            &old,
            &staged,
            &target,
            &crate::utils::file_utils::sha1_hex(b"old"),
        )
        .unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert!(!old.exists());
        assert!(!enabled.exists());
    }

    #[test]
    fn test_list_local_mods_only_returns_jars() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::write(dir.path().join("a.jar"), b"a").unwrap();
        fs::write(dir.path().join("b.jar.disabled"), b"b").unwrap();
        fs::write(dir.path().join("config.toml"), b"c").unwrap();
        fs::create_dir(dir.path().join("subdir")).unwrap();

        let mut names: Vec<String> = list_local_mods(dir.path())
            .unwrap()
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        names.sort();

        assert_eq!(
            names,
            vec!["a.jar".to_string(), "b.jar.disabled".to_string()]
        );
    }
}

#[test]
fn stale_mod_update_keeps_local_changes() {
    let tmp = tempfile::tempdir().unwrap();
    for file in ["a.jar", "b.jar", "c.jar.disabled"] {
        let old = tmp.path().join(file);
        let stage = tmp.path().join("staged");
        fs::write(&old, b"edited").unwrap();
        fs::write(&stage, b"new").unwrap();
        for target in [&old, &tmp.path().join("renamed.jar")] {
            assert!(
                replace_mod_update_target(&old, &stage, target, &file_utils::sha1_hex(b"old"))
                    .is_err()
            );
            assert_eq!(fs::read(&old).unwrap(), b"edited");
            assert!(stage.exists());
        }
    }
}
