//! 先解析完整的必需依赖，再允许下载。项目接口已返回文件和依赖，无需按版本重复查询。

use super::{MAX_INSTALLED_MODS, ModContext, files, no_compatible_file, run_bounded};
use crate::errors::LauncherError;
use crate::models::modpack::ModrinthModpackVersion as Version;
use crate::services::modrinth::ModrinthService;
use crate::utils::file_utils;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Request {
    Project(String),
    Version(String),
}

pub(super) async fn resolve(
    context: &ModContext,
    project_id: String,
    version_id: Option<String>,
    dependencies: bool,
) -> Result<Vec<Version>, LauncherError> {
    let root = match version_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        Some(id) => Request::Version(id.to_owned()),
        None => Request::Project(project_id),
    };
    let local = Arc::new(OnceLock::new());
    resolve_with(context, root.clone(), dependencies, |request| {
        let context = context.clone();
        let local = local.clone();
        let is_root = request == root;
        async move {
            let service = ModrinthService::new();
            match request {
                Request::Version(id) => service.get_version(&id).await,
                Request::Project(id) => {
                    let versions = service
                        .get_project_versions(
                            &id,
                            Some(vec![context.game_version]),
                            Some(vec![context.loader]),
                        )
                        .await?;
                    if is_root || versions.len() < 2 {
                        return versions.into_iter().next().ok_or_else(no_compatible_file);
                    }
                    tokio::task::spawn_blocking(move || {
                        select_dependency(&context.mods_dir, &local, versions)
                    })
                    .await?
                }
            }
        }
    })
    .await
}

// 未固定版本时优先复用本地兼容版本，包括改过文件名的依赖。
fn select_dependency(
    mods_dir: &Path,
    local: &OnceLock<files::EnabledMods>,
    mut versions: Vec<Version>,
) -> Result<Version, LauncherError> {
    let local = local.get_or_init(|| files::EnabledMods::scan(mods_dir));
    for (index, version) in versions.iter().enumerate() {
        let Some(file) = files::primary_file(version) else {
            continue;
        };
        let hash = file.hashes.sha1.trim();
        if hash.is_empty() {
            continue;
        }
        let present = if file.size > 0 {
            local.contains(file.size, hash)
        } else {
            // 缺少大小时沿用同名文件校验，避免为一个候选遍历所有 JAR 的内容。
            files::validate_jar_name(&file.filename)?;
            file_utils::verify_file(&mods_dir.join(&file.filename), Some(hash), 0)?
        };
        if present {
            return Ok(versions.swap_remove(index));
        }
    }
    versions.into_iter().next().ok_or_else(no_compatible_file)
}

pub(super) fn ensure_compatible(
    context: &ModContext,
    version: &Version,
) -> Result<(), LauncherError> {
    if (!version.game_versions.is_empty() && !version.game_versions.contains(&context.game_version))
        || (!version.loaders.is_empty()
            && !version
                .loaders
                .iter()
                .any(|l| l.eq_ignore_ascii_case(&context.loader)))
    {
        return Err(no_compatible_file());
    }
    Ok(())
}

async fn resolve_with<F>(
    context: &ModContext,
    root: Request,
    dependencies: bool,
    fetch: impl Fn(Request) -> F,
) -> Result<Vec<Version>, LauncherError>
where
    F: Future<Output = Result<Version, LauncherError>> + Send + 'static,
{
    let mut plan = Vec::new();
    let mut seen = HashSet::new();
    let mut projects = HashMap::new();
    let mut round = vec![root];

    while !round.is_empty() {
        round.retain(|request| seen.insert(request.clone()));
        if plan.len() + round.len() > MAX_INSTALLED_MODS {
            return Err(LauncherError::localized(
                "mod_dependency_limit",
                "模组依赖数量超过安装上限",
                vec![MAX_INSTALLED_MODS.to_string()],
            ));
        }
        let results = run_bounded(round, context.concurrency, &fetch).await?;
        let mut required = Vec::new();
        for version in results {
            ensure_compatible(context, &version)?;
            if !version.project_id.is_empty() {
                if let Some(previous) =
                    projects.insert(version.project_id.clone(), version.id.clone())
                {
                    if previous != version.id {
                        return Err(LauncherError::localized(
                            "mod_version_conflict",
                            format!("模组 {} 需要两个不同的版本", version.project_id),
                            vec![version.project_id, previous, version.id],
                        ));
                    }
                    continue;
                }
                seen.insert(Request::Project(version.project_id.clone()));
            }
            seen.insert(Request::Version(version.id.clone()));
            if dependencies {
                required.extend(
                    version
                        .dependencies
                        .iter()
                        .filter(|dep| dep.dependency_type == "required")
                        .cloned(),
                );
            }
            plan.push(version);
        }

        // 同层同时声明了项目和具体版本时，优先固定版本，避免再请求该项目的最新版。
        let pinned: HashSet<_> = required
            .iter()
            .filter_map(|dep| {
                dep.version_id
                    .as_deref()
                    .filter(|id| !id.trim().is_empty())?;
                dep.project_id.as_deref()
            })
            .collect();
        round = Vec::new();
        for dep in &required {
            if let Some(id) = dep
                .version_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
            {
                round.push(Request::Version(id.to_owned()));
            } else if let Some(id) = dep
                .project_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
            {
                if !pinned.contains(id) {
                    round.push(Request::Project(id.to_owned()));
                }
            } else {
                return Err(LauncherError::Custom("必需依赖缺少项目和版本信息".into()));
            }
        }
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::modpack::ModrinthDependency;
    use crate::services::curseforge::{CfFile, CurseForgeService};
    use std::cell::RefCell;
    use std::future::ready;

    fn context() -> ModContext {
        ModContext {
            concurrency: 3,
            game_dir: Default::default(),
            mods_dir: Default::default(),
            game_version: "1.20.1".into(),
            loader: "fabric".into(),
        }
    }

    fn dep(project: &str, pin: Option<&str>) -> ModrinthDependency {
        ModrinthDependency {
            project_id: Some(project.to_owned()),
            version_id: pin.map(str::to_owned),
            dependency_type: "required".into(),
        }
    }

    fn version(project: &str, id: &str, dependencies: Vec<ModrinthDependency>) -> Version {
        let mut v = CurseForgeService::file_to_modrinth_version(&CfFile::default());
        v.project_id = project.into();
        v.id = id.into();
        v.dependencies = dependencies;
        v
    }

    #[tokio::test]
    async fn resolves_diamond_cycle_and_pins_once_in_breadth_first_order() {
        let calls = RefCell::new(Vec::new());
        let plan = resolve_with(&context(), Request::Project("slug".into()), true, |req| {
            calls.borrow_mut().push(req.clone());
            let result = match req {
                Request::Project(p) if p == "slug" => version(
                    "root",
                    "r",
                    vec![
                        dep("a", None),
                        dep("b", None),
                        dep("a", None),
                        ModrinthDependency {
                            dependency_type: "optional".into(),
                            ..dep("skip", None)
                        },
                    ],
                ),
                Request::Project(p) if p == "a" => version("a", "a1", vec![dep("lib", None)]),
                Request::Project(p) if p == "b" => version("b", "b1", vec![dep("lib", Some("l1"))]),
                Request::Version(v) if v == "l1" => {
                    version("lib", "l1", vec![dep("root", None), dep("a", Some("a1"))])
                }
                other => panic!("unexpected lookup {other:?}"),
            };
            ready(Ok(result))
        })
        .await
        .unwrap();
        assert_eq!(calls.into_inner().len(), 4);
        assert_eq!(
            plan.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(),
            ["r", "a1", "b1", "l1"]
        );
    }

    #[tokio::test]
    async fn required_lookup_failure_stops_install_unless_dependencies_disabled() {
        for enabled in [true, false] {
            let result = resolve_with(&context(), Request::Version("r".into()), enabled, |req| {
                ready(match req {
                    Request::Version(_) => Ok(version("root", "r", vec![dep("lib", None)])),
                    _ => Err(LauncherError::Custom("offline".into())),
                })
            })
            .await;
            if enabled {
                assert_eq!(result.unwrap_err().to_string(), "offline");
            } else {
                assert_eq!(result.unwrap().len(), 1);
            }
        }
    }

    #[tokio::test]
    async fn rejects_conflicting_pins_and_excess_dependencies() {
        let conflict = resolve_with(&context(), Request::Project("root".into()), true, |req| {
            ready(Ok(match req {
                Request::Project(_) => {
                    version("root", "r", vec![dep("a", Some("1")), dep("a", Some("2"))])
                }
                Request::Version(id) => version("a", &id, vec![]),
            }))
        })
        .await
        .unwrap_err();
        assert_eq!(conflict.code(), "mod_version_conflict");

        let too_many = resolve_with(&context(), Request::Project("root".into()), true, |_| {
            ready(Ok(version(
                "root",
                "r",
                (0..MAX_INSTALLED_MODS)
                    .map(|i| dep(&i.to_string(), None))
                    .collect(),
            )))
        })
        .await
        .unwrap_err();
        assert_eq!(too_many.code(), "mod_dependency_limit");
    }

    #[test]
    fn unpinned_dependency_reuses_only_verified_local_version() {
        let dir = tempfile::tempdir().unwrap();
        let mut old = version("lib", "old", vec![]);
        old.files[0].filename = "lib-old.jar".into();
        old.files[0].hashes.sha1 = file_utils::sha1_hex(b"jar");
        let versions = vec![version("lib", "new", vec![]), old];
        let path = dir.path().join("lib-old.jar");
        std::fs::write(&path, b"jar").unwrap();
        let local = OnceLock::new();
        assert_eq!(
            select_dependency(dir.path(), &local, versions.clone())
                .unwrap()
                .id,
            "old"
        );
        std::fs::write(&path, b"other").unwrap();
        assert_eq!(
            select_dependency(dir.path(), &local, versions).unwrap().id,
            "new"
        );
    }

    #[test]
    fn unpinned_dependency_identifies_a_renamed_compatible_version() {
        let dir = tempfile::tempdir().unwrap();
        let mut old = version("lib", "old", vec![]);
        old.files[0].filename = "lib-old.jar".into();
        old.files[0].hashes.sha1 = file_utils::sha1_hex(b"jar");
        old.files[0].size = 3;
        let versions = vec![version("lib", "new", vec![]), old];
        let renamed = dir.path().join("My Library.jar");
        std::fs::write(&renamed, b"jar").unwrap();
        let selected = || {
            select_dependency(dir.path(), &OnceLock::new(), versions.clone())
                .unwrap()
                .id
        };
        assert_eq!(selected(), "old");
        std::fs::rename(&renamed, renamed.with_extension("jar.disabled")).unwrap();
        assert_eq!(selected(), "new");
    }

    #[test]
    fn rejects_wrong_loader_or_game_version() {
        let mut v = version("a", "a1", vec![]);
        v.loaders = vec!["Forge".into()];
        assert!(ensure_compatible(&context(), &v).is_err());
        v.loaders = vec!["Fabric".into()];
        v.game_versions = vec!["1.21".into()];
        assert!(ensure_compatible(&context(), &v).is_err());
        v.game_versions.push("1.20.1".into());
        assert!(ensure_compatible(&context(), &v).is_ok());
    }
}
