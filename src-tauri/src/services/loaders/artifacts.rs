//! Forge 系通过 libraryDirectory 在运行时读取的非 classpath 文件。
use super::{LoaderType, install_loader};
use crate::{
    LauncherError,
    services::{instance, launcher::version_json},
    utils::file_utils,
};
use serde_json::Value;
use std::{fs, path::Path, sync::atomic::AtomicBool};

const KEY: &str = "ar1sRuntime";
fn valid(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(&b))
}
pub(crate) fn generated(path: &str, url: Option<&str>) -> bool {
    url.is_some_and(|u| u.trim().is_empty())
        && path.ends_with(".jar")
        && (path.starts_with("net/minecraftforge/forge/")
            || path.starts_with("net/neoforged/neoforge/")
            || path.starts_with("net/neoforged/minecraft-client-patched/")
            || path.starts_with("net/minecraft/client/"))
}

pub(crate) fn record(
    root: &Path,
    id: &str,
    installer: &Path,
    loader: LoaderType,
) -> Result<(), LauncherError> {
    let path = root.join("versions").join(id).join(format!("{id}.json"));
    let mut json: Value = serde_json::from_slice(&fs::read(&path)?)?;
    let mut zip = zip::ZipArchive::new(fs::File::open(installer)?)?;
    let profile: Value = serde_json::from_reader(zip.by_name("install_profile.json")?)?;
    let mut files = std::collections::BTreeMap::<String, Option<String>>::new();
    for key in ["PATCHED", "MC_EXTRA"] {
        if let Some(coord) = profile["data"][key]["client"]
            .as_str()
            .and_then(|v| v.strip_prefix('[')?.strip_suffix(']'))
            && let Some(p) = crate::utils::minecraft::maven_name_to_path(coord, None, "jar")
        {
            let hash = profile["data"][format!("{key}_SHA")]["client"]
                .as_str()
                .and_then(|h| file_utils::parse_sha1(h.trim_matches('\'')));
            files.insert(p, hash);
        }
    }
    for (runtime, src) in [(false, &profile), (true, &json)] {
        for file in crate::utils::library::resolve_library_files(src) {
            let p = file.relative_path;
            if (p.ends_with("-universal.jar")
                && (p.starts_with("net/minecraftforge/forge/")
                    || p.starts_with("net/neoforged/neoforge/")))
                || (runtime && generated(&p, file.url.as_deref()))
                || files.contains_key(&p)
            {
                let hash = files.entry(p).or_default();
                if file.sha1.is_some() {
                    *hash = file.sha1;
                }
            }
        }
    }
    let mut entries = serde_json::Map::new();
    for (p, hash) in files {
        let f = root.join("libraries").join(&p);
        if !file_utils::is_safe_relative_path(&p)
            || !intact(&f)
            || hash.as_ref().is_some_and(|h| {
                !file_utils::sha1_file(&f).is_ok_and(|actual| actual.eq_ignore_ascii_case(h))
            })
        {
            return Err(LauncherError::Custom(format!("安装器产物缺失或损坏：{p}")));
        }
        let digest = match hash {
            Some(h) => h,
            None => crate::services::java_runtime::sha256_file(&f)?,
        };
        entries.insert(p, Value::String(digest));
    }
    if !entries.is_empty() {
        json[KEY] = serde_json::json!({"loader":loader,"files":entries});
        let mut stage = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        serde_json::to_writer_pretty(&mut stage, &json)?;
        stage.persist(path).map_err(|e| e.error)?;
    }
    Ok(())
}

fn plan(root: &Path, json: &Value) -> Option<(LoaderType, Vec<String>)> {
    if let Ok(loader) = serde_json::from_value::<LoaderType>(json[KEY]["loader"].clone())
        && matches!(
            loader,
            LoaderType::Forge { .. } | LoaderType::NeoForge { .. }
        )
        && valid(loader.mc_version())
        && valid(loader.loader_version())
        && let Some(files) = json[KEY]["files"].as_object()
        && !files.is_empty()
        && files
            .keys()
            .all(|p| file_utils::is_safe_relative_path(p) && p.ends_with(".jar"))
    {
        return Some((loader, files.keys().cloned().collect()));
    }
    let args = json["arguments"]["game"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let arg = |key: &str| args.windows(2).find(|w| w[0] == key)?.get(1)?.as_str();
    let mc = arg("--fml.mcVersion")
        .or_else(|| json["jar"].as_str())
        .or_else(|| json["inheritsFrom"].as_str())?;
    if !valid(mc) {
        return None;
    }
    if let Some(v) = arg("--fml.neoForgeVersion").filter(|v| valid(v)) {
        let mut paths = vec![format!(
            "net/neoforged/neoforge/{v}/neoforge-{v}-universal.jar"
        )];
        if crate::utils::minecraft::parse_mc_version(mc).is_some_and(|(major, minor)| {
            root.join(format!("libraries/net/neoforged/minecraft-client-patched/{v}/minecraft-client-patched-{v}.jar")).is_file() || major >= 26
                || (major == 1
                    && minor == 21
                    && mc
                        .split('.')
                        .nth(2)
                        .and_then(|p| p.parse::<u32>().ok())
                        .is_some_and(|p| p >= 11))
        }) {
            paths.push(format!(
                "net/neoforged/minecraft-client-patched/{v}/minecraft-client-patched-{v}.jar"
            ));
        } else {
            paths.push(format!(
                "net/neoforged/neoforge/{v}/neoforge-{v}-client.jar"
            ));
        }
        if paths[1].ends_with("-client.jar")
            && let Some(mcp) = arg("--fml.neoFormVersion").filter(|s| valid(s))
        {
            paths.push(format!(
                "net/minecraft/client/{mc}-{mcp}/client-{mc}-{mcp}-extra.jar"
            ));
        }
        return Some((
            LoaderType::NeoForge {
                mc_version: mc.into(),
                loader_version: v.into(),
            },
            paths,
        ));
    }
    let libs = crate::utils::library::resolve_library_files(json);
    let prefix = format!("net/minecraftforge/forge/{mc}-");
    let declared = libs.iter().find_map(|f| {
        f.relative_path
            .strip_prefix(&prefix)?
            .split_once('/')
            .map(|(v, _)| v)
    });
    let v = arg("--fml.forgeVersion")
        .or(declared)
        .filter(|v| valid(v))?;
    let mut paths: Vec<_> = libs
        .iter()
        .filter(|f| generated(&f.relative_path, f.url.as_deref()))
        .map(|f| f.relative_path.clone())
        .collect();
    if arg("--fml.forgeVersion").is_none() {
        return (!paths.is_empty()).then(|| {
            (
                LoaderType::Forge {
                    mc_version: mc.into(),
                    loader_version: v.into(),
                },
                paths,
            )
        });
    }
    for kind in ["client", "universal"] {
        let p = format!("net/minecraftforge/forge/{mc}-{v}/forge-{mc}-{v}-{kind}.jar");
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    if let Some(mcp) = arg("--fml.mcpVersion").filter(|s| valid(s)) {
        paths.push(format!(
            "net/minecraft/client/{mc}-{mcp}/client-{mc}-{mcp}-extra.jar"
        ));
    }
    Some((
        LoaderType::Forge {
            mc_version: mc.into(),
            loader_version: v.into(),
        },
        paths,
    ))
}

// 同一进程的预检和启动共享已通过 CRC 校验的指纹，失败不缓存。
use crate::utils::file_utils::intact_jar as intact;
fn verified(path: &Path, json: &Value, p: &str) -> bool {
    let hash = json[KEY]["files"][p].as_str().or_else(|| {
        json["libraries"].as_array()?.iter().find_map(|l| {
            let a = &l["downloads"]["artifact"];
            (a["path"] == p).then(|| a["sha1"].as_str()).flatten()
        })
    });
    if let Some(digest) = hash {
        if digest.len() == 64 {
            return crate::services::java_runtime::sha256_file(path)
                .is_ok_and(|h| h.eq_ignore_ascii_case(digest));
        }
        return digest.len() == 40
            && file_utils::sha1_file(path).is_ok_and(|h| h.eq_ignore_ascii_case(digest));
    }
    intact(path)
}
fn required(root: &Path, id: &str) -> Result<Option<(LoaderType, Vec<String>)>, LauncherError> {
    let json = version_json::load_and_merge_version_json(root, id)?;
    Ok(check(root, &json))
}
fn check(root: &Path, json: &Value) -> Option<(LoaderType, Vec<String>)> {
    plan(root, json).map(|(loader, mut files)| {
        files.retain(|p| !verified(&root.join("libraries").join(p), json, p));
        (loader, files)
    })
}
pub(crate) fn check_profile(root: &Path, json: &Value) -> Vec<String> {
    check(root, json)
        .map(|(_, files)| files)
        .unwrap_or_default()
}
pub(crate) fn missing(root: &Path, id: &str) -> Result<Vec<String>, LauncherError> {
    Ok(required(root, id)?
        .map(|(_, files)| files)
        .unwrap_or_default())
}

/// 在独立游戏目录运行同版本安装器，仅发布已校验的缺件，旧配置只增补清单。
pub(crate) async fn repair(
    root: &Path,
    id: &str,
    cancel: &AtomicBool,
) -> Result<(), LauncherError> {
    let dir = root.to_owned();
    let name = id.to_owned();
    let Some((loader, files)) =
        tokio::task::spawn_blocking(move || required(&dir, &name)).await??
    else {
        return Ok(());
    };
    if files.is_empty() {
        return Ok(());
    }
    super::forge::check_cancelled(Some(cancel))?;
    let _guard = instance::acquire_instance_lock(root).await?;
    let _run = instance::acquire_run_lock(root, id).await?;
    let profile_path = root.join("versions").join(id).join(format!("{id}.json"));
    let initial = fs::read(&profile_path)?;
    let original = version_json::load_and_merge_version_json(root, id)?;
    if !plan(root, &original).is_some_and(|(l, _)| {
        l.name() == loader.name()
            && l.mc_version() == loader.mc_version()
            && l.loader_version() == loader.loader_version()
    }) {
        return Err(LauncherError::Custom("实例版本已改变，请重试".into()));
    }
    let temp = super::staged::stage_game(
        root,
        loader.mc_version(),
        crate::utils::minecraft::shared_core(&original) == Some(loader.mc_version()),
        true,
    )
    .await?;
    install_loader(&loader, "Ar1sRepair", temp.path(), Some(cancel)).await?;
    let _lock = crate::utils::file_lock::acquire_async(
        &instance::lock_dir(root).join("download.lock"),
        std::time::Duration::from_secs(2),
    )
    .await?;
    super::forge::check_cancelled(Some(cancel))?;
    let root = root.to_owned();
    tokio::task::spawn_blocking(move || {
        let _locks = (_guard, _run, _lock);
        let fresh = version_json::load_and_merge_version_json(temp.path(), "Ar1sRepair")?;
        let mut expected = original;
        let migrate = expected[KEY].is_null() && !fresh[KEY].is_null();
        if migrate {
            expected[KEY] = fresh[KEY].clone();
        }
        let pending = check_profile(&root, &expected);
        if fs::read(&profile_path)? != initial {
            return Err(LauncherError::Custom("实例配置已改变，已放弃修复".into()));
        }
        publish_checked(&root, &temp.path().join("libraries"), &pending, &expected)?;
        if migrate {
            let mut profile: Value = serde_json::from_slice(&initial)?;
            if profile["arguments"]["game"].as_array().is_some_and(|a| {
                a.iter()
                    .any(|x| x == "--fml.neoForgeVersion" || x == "--fml.forgeVersion")
            }) || profile["libraries"].as_array().is_some_and(|a| {
                a.iter().any(|l| {
                    l["name"]
                        .as_str()
                        .is_some_and(|n| n.starts_with("net.minecraftforge:forge:"))
                })
            }) {
                profile[KEY] = expected[KEY].clone();
                let mut stage = tempfile::NamedTempFile::new_in(profile_path.parent().unwrap())?;
                serde_json::to_writer_pretty(&mut stage, &profile)?;
                if fs::read(&profile_path)? != initial {
                    return Err(LauncherError::Custom("实例配置已改变，未写入清单".into()));
                }
                stage.persist(profile_path).map_err(|e| e.error)?;
            }
        }
        Ok(())
    })
    .await?
}

/// 只发布运行时会用到的文件。处理器的输入、安装器和临时目录里的其他文件均不外移。
pub(super) fn publish_installed(
    root: &Path,
    stage: &Path,
    profile: &Value,
    mc: &str,
) -> Result<(), LauncherError> {
    let source = stage.join("libraries");
    let mut paths = std::collections::BTreeSet::new();
    if let Some((_, runtime)) = plan(stage, profile) {
        paths.extend(runtime);
    }
    // 普通库可能仍待下载，交给补库步骤；生成物则必须已经在临时目录中。
    for lib in crate::utils::library::resolve_library_files(profile) {
        let p = lib.relative_path;
        if file_utils::is_safe_relative_path(&p) && p.ends_with(".jar") && source.join(&p).is_file()
        {
            paths.insert(p);
        }
    }
    if profile["mainClass"] == "net.minecraft.launchwrapper.Launch" {
        // 旧 Forge 还会依赖没有写进 versionInfo 的预置库。
        for p in super::forge::legacy_preloads(mc) {
            if source.join(&p).is_file() {
                paths.insert(p);
            }
        }
    }
    if paths.is_empty() {
        return Ok(());
    }
    publish_checked(
        root,
        &source,
        &paths.into_iter().collect::<Vec<_>>(),
        profile,
    )
}

#[cfg(test)]
fn publish(root: &Path, source: &Path, files: &[String]) -> Result<(), LauncherError> {
    publish_checked(root, source, files, &Value::Null)
}
fn publish_checked(
    root: &Path,
    source: &Path,
    files: &[String],
    json: &Value,
) -> Result<(), LauncherError> {
    for p in files {
        if !file_utils::is_safe_relative_path(p)
            || !intact(&source.join(p))
            || !verified(&source.join(p), json, p)
        {
            return Err(LauncherError::Custom(format!("安装器未生成有效文件 {p}")));
        }
    }
    let backups = tempfile::tempdir_in(root)?;
    let mut changed = Vec::new();
    let result = (|| -> Result<(), LauncherError> {
        for (i, p) in files.iter().enumerate() {
            let target = root.join("libraries").join(p);
            if verified(&target, json, p) {
                continue;
            }
            fs::create_dir_all(target.parent().unwrap())?;
            let backup = if target.try_exists()? {
                let copy = backups.path().join(i.to_string());
                fs::copy(&target, &copy)?;
                Some(copy)
            } else {
                None
            };
            file_utils::replace_file_atomically(&source.join(p), &target)?;
            changed.push((target, backup));
        }
        Ok(())
    })();
    if let Err(err) = result {
        for (path, backup) in changed.into_iter().rev() {
            let restored = match backup {
                Some(old) => file_utils::replace_file_atomically(&old, &path),
                None => fs::remove_file(&path).map_err(LauncherError::from),
            };
            if let Err(e) = restored {
                return Err(LauncherError::Custom(format!(
                    "{err}；回滚失败 {e}，备份保留于 {}",
                    backups.keep().display()
                )));
            }
        }
        return Err(err);
    }
    Ok(())
}

#[tokio::test]
async fn cancelled_repair_never_replaces_the_profile() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().join("versions/Pack");
    fs::create_dir_all(&d).unwrap();
    let profile = d.join("Pack.json");
    let data = r#"{"id":"Pack","arguments":{"game":["--fml.mcVersion","1.20.1","--fml.forgeVersion","47.4.28","--fml.mcpVersion","20230612.114412"]}}"#;
    fs::write(&profile, data).unwrap();
    let files = missing(dir.path(), "Pack").unwrap();
    assert_eq!(files.len(), 3);
    assert!(files.iter().any(|p| p.ends_with("-extra.jar")));
    assert!(
        repair(dir.path(), "Pack", &AtomicBool::new(true))
            .await
            .unwrap_err()
            .is_cancelled()
    );
    assert_eq!(fs::read_to_string(profile).unwrap(), data);
    assert!(!dir.path().join("libraries").exists());
}

#[test]
fn incomplete_repair_never_publishes_partial_output() {
    let root = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    let path = root.path().join("libraries/a.jar");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "original").unwrap();
    let mut zip = zip::ZipWriter::new(fs::File::create(source.path().join("a.jar")).unwrap());
    zip.start_file("A.class", zip::write::SimpleFileOptions::default())
        .unwrap();
    drop(zip.finish().unwrap());
    let jobs = ["a.jar".into(), "b.jar".into()];
    assert!(publish(root.path(), source.path(), &jobs).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"original");
    fs::copy(source.path().join("a.jar"), source.path().join("b.jar")).unwrap();
    publish(root.path(), source.path(), &jobs).unwrap();
    assert!(intact(&path));
    fs::write(&path, "truncated").unwrap();
    assert!(!intact(&path));
}

#[test]
fn checks_both_loader_families() {
    for (flag, v, mc) in [
        ("--fml.forgeVersion", "47.4.28", "1.20.1"),
        ("--fml.neoForgeVersion", "26.4.0.16-beta", "26.4"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let d = root.join("versions/Test");
        fs::create_dir_all(&d).unwrap();
        let json =
            serde_json::json!({"id":"Test","arguments":{"game":[flag,v,"--fml.mcVersion",mc]}});
        fs::write(d.join("Test.json"), json.to_string()).unwrap();
        let paths = missing(root, "Test").unwrap();
        assert_eq!(paths.len(), 2);
        for p in &paths {
            let file = root.join("libraries").join(p);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, b"bad").unwrap();
            assert!(!intact(&file));
            let mut zip = zip::ZipWriter::new(fs::File::create(file).unwrap());
            zip.start_file("sample", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.finish().unwrap();
        }
        assert!(missing(root, "Test").unwrap().is_empty());
    }
}

#[cfg(test)]
mod runtime_regression {
    use super::*;
    use std::io::Write;

    fn archive(path: &Path, name: &str, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        zip.start_file(
            name,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(bytes).unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn installer_coordinates_override_version_guess_and_detect_valid_zip_substitution() {
        for (version, coord) in [
            (
                "21.10.20-beta",
                "net.neoforged:neoforge:21.10.20-beta:client",
            ),
            (
                "21.10.64",
                "net.neoforged:minecraft-client-patched:21.10.64",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let profile = root.join("versions/Test/Test.json");
            fs::create_dir_all(profile.parent().unwrap()).unwrap();
            fs::write(&profile, br#"{"id":"Test","custom":true}"#).unwrap();
            let installer = root.join("installer.jar");
            let data = serde_json::json!({"data":{"PATCHED":{"client":format!("[{coord}]")}}});
            archive(
                &installer,
                "install_profile.json",
                data.to_string().as_bytes(),
            );
            let p = crate::utils::minecraft::maven_name_to_path(coord, None, "jar").unwrap();
            let target = root.join("libraries").join(&p);
            archive(&target, "Main.class", b"one");
            record(
                root,
                "Test",
                &installer,
                LoaderType::NeoForge {
                    mc_version: "1.21.10".into(),
                    loader_version: version.into(),
                },
            )
            .unwrap();
            let json: Value = serde_json::from_slice(&fs::read(profile).unwrap()).unwrap();
            assert_eq!(json["custom"], true);
            assert_eq!(json[KEY]["files"][&p].as_str().unwrap().len(), 64);
            assert!(missing(root, "Test").unwrap().is_empty());
            archive(&target, "Main.class", b"two");
            assert!(file_utils::check_zip(&target));
            assert_eq!(missing(root, "Test").unwrap(), std::slice::from_ref(&p));
            fs::remove_file(target).unwrap();
            assert_eq!(missing(root, "Test").unwrap(), [p]);
        }
    }

    #[test]
    fn failed_second_publish_restores_first_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = root.join("source");
        for p in ["a.jar", "blocked/b.jar"] {
            archive(&source.join(p), "A", b"ok");
        }
        let lib = root.join("libraries");
        fs::create_dir_all(&lib).unwrap();
        fs::write(lib.join("a.jar"), b"original").unwrap();
        fs::write(lib.join("blocked"), b"keep").unwrap();
        assert!(publish(root, &source, &["a.jar".into(), "blocked/b.jar".into()]).is_err());
        assert_eq!(fs::read(lib.join("a.jar")).unwrap(), b"original");
        assert_eq!(fs::read(lib.join("blocked")).unwrap(), b"keep");
    }
}
