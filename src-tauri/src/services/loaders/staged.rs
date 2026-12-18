//! 加载器只在一次性的游戏目录里运行。原版目录、安装器配置和用户实例互相隔离。
use super::{LoaderType, artifacts, forge, install_loader};
use crate::{
    LauncherError,
    services::instance,
    utils::{file_utils, minecraft},
};
use serde_json::{Value, json};
use std::{fs, path::Path, sync::atomic::AtomicBool, time::Duration};

/// 原版 JAR 必须复制：安装器或处理器改写它时，不能污染其他实例。
pub(super) async fn stage_game(
    root: &Path,
    mc: &str,
    shared: bool,
    copy_jar: bool,
) -> Result<tempfile::TempDir, LauncherError> {
    let source = if shared {
        minecraft::core_dir(root, mc)?
    } else {
        file_utils::version_dir(&root.join("versions"), mc)?
    };
    let base = root.join(".ar1s/temp");
    let mc = mc.to_owned();
    tokio::task::spawn_blocking(move || {
        fs::create_dir_all(&base)?;
        let temp = tempfile::Builder::new()
            .prefix("loader-")
            .tempdir_in(base)?;
        let dest = temp.path().join("versions").join(&mc);
        fs::create_dir_all(&dest)?;
        let profile = format!("{mc}.json");
        fs::copy(source.join(&profile), dest.join(profile))?;
        if copy_jar {
            let jar = format!("{mc}.jar");
            fs::copy(source.join(&jar), dest.join(jar))?;
        }
        Ok(temp)
    })
    .await?
}

pub(crate) async fn install_shared(
    loader: Option<&LoaderType>,
    root: &Path,
    name: &str,
    mc: &str,
    cancel: Option<&AtomicBool>,
) -> Result<(), LauncherError> {
    file_utils::validate_instance_name_or_error(name)?;
    file_utils::validate_version_id_or_error(mc)?;
    forge::check_cancelled(cancel)?;
    let Some(loader) = loader else {
        return write_profile(root, name, mc, json!({"type":"release"}));
    };
    if loader.mc_version() != mc || name.eq_ignore_ascii_case(mc) {
        return Err(LauncherError::Custom(
            "加载器与基础版本或实例名不匹配".into(),
        ));
    }
    let forge_family = matches!(
        loader,
        LoaderType::Forge { .. } | LoaderType::NeoForge { .. }
    );
    let stage = stage_game(root, mc, true, forge_family).await?;
    install_loader(loader, name, stage.path(), cancel).await?;
    forge::check_cancelled(cancel)?;
    let lock = if forge_family {
        Some(
            crate::utils::file_lock::acquire_async(
                &instance::lock_dir(root).join("download.lock"),
                Duration::from_secs(2),
            )
            .await?,
        )
    } else {
        None
    };
    forge::check_cancelled(cancel)?;
    let root = root.to_owned();
    let name = name.to_owned();
    let mc = mc.to_owned();
    tokio::task::spawn_blocking(move || {
        let _lock = lock;
        publish(&root, &name, &mc, stage.path())
    })
    .await??;
    forge::check_cancelled(cancel)
}

fn publish(root: &Path, name: &str, mc: &str, stage: &Path) -> Result<(), LauncherError> {
    let file = stage
        .join("versions")
        .join(name)
        .join(format!("{name}.json"));
    let profile: Value = serde_json::from_slice(&fs::read(file)?)?;
    if profile["mainClass"]
        .as_str()
        .is_none_or(|s| s.trim().is_empty())
        || ["inheritsFrom", "jar"]
            .iter()
            .any(|k| profile[*k].as_str().is_some_and(|id| id != mc))
    {
        return Err(LauncherError::Custom(format!(
            "加载器配置无效或与 Minecraft {mc} 不匹配"
        )));
    }
    artifacts::publish_installed(root, stage, &profile, mc)?;
    write_profile(root, name, mc, profile)
}

fn write_profile(
    root: &Path,
    name: &str,
    mc: &str,
    mut profile: Value,
) -> Result<(), LauncherError> {
    let dir = file_utils::instance_dir(&root.join("versions"), name)?;
    profile["id"] = json!(name);
    profile["inheritsFrom"] = json!(mc);
    profile["jar"] = json!(mc);
    profile["ar1sSharedCore"] = json!(mc);
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer_pretty(&mut tmp, &profile)?;
    tmp.persist_noclobber(dir.join(format!("{name}.json")))
        .map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{
        file_verification::validate_files, launcher::version_json::load_and_merge_version_json,
    };
    use std::io::Write;

    fn put(path: &Path, bytes: impl AsRef<[u8]>) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn core(root: &Path, mc: &str) {
        let dir = minecraft::core_dir(root, mc).unwrap();
        let client = file_utils::test_jar_bytes();
        let json = json!({
            "id":mc, "mainClass":"net.minecraft.client.main.Main",
            "minecraftArguments":"--username Steve",
            "downloads":{"client":{"url":"https://example.invalid/client.jar","sha1":file_utils::sha1_hex(&client),"size":client.len()}}
        });
        put(&dir.join(format!("{mc}.json")), json.to_string());
        put(&dir.join(format!("{mc}.jar")), client);
    }

    #[tokio::test]
    async fn legacy_forge_installer_uses_private_core_and_keeps_tweaker_and_libraries() {
        for (mc, version, suffix) in [
            ("1.6.4", "9.11.1.965", ""),
            ("1.7.10", "10.13.4.1614", "-1.7.10"),
            ("1.8.9", "11.15.1.2318", "-1.8.9"),
            ("1.12.2", "14.23.5.2847", ""),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            core(root, mc);
            let stage = stage_game(root, mc, true, true).await.unwrap();
            let temp = stage.path().to_owned();
            let local_jar = temp.join(format!("versions/{mc}/{mc}.jar"));
            assert_eq!(
                fs::read(&local_jar).unwrap(),
                fs::read(
                    minecraft::core_dir(root, mc)
                        .unwrap()
                        .join(format!("{mc}.jar"))
                )
                .unwrap()
            );
            fs::write(local_jar, b"installer touched this copy").unwrap();
            let coord = format!("{mc}-{version}{suffix}");
            let lib = format!("net/minecraftforge/forge/{coord}/forge-{coord}.jar");
            let profile = json!({"versionInfo":{
                "id":"old-id", "mainClass":"net.minecraft.launchwrapper.Launch",
                "minecraftArguments":"--tweakClass cpw.mods.fml.common.launcher.FMLTweaker",
                "libraries":[{"name":format!("net.minecraftforge:forge:{coord}")}]
            }});
            let installer = temp.join("installer.jar");
            let mut zip = zip::ZipWriter::new(fs::File::create(&installer).unwrap());
            zip.start_file(
                "install_profile.json",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            zip.write_all(profile.to_string().as_bytes()).unwrap();
            zip.finish().unwrap();
            for p in forge::legacy_preloads(mc).into_iter().chain([lib.clone()]) {
                put(
                    &temp.join("libraries").join(p),
                    file_utils::test_jar_bytes(),
                );
            }
            let v = forge::ForgeVersion {
                mcversion: mc.into(),
                version: version.into(),
                build: 0,
            };
            forge::manual_install_old_forge(&installer, &temp, &v, "Sky")
                .await
                .unwrap();
            fs::create_dir_all(root.join("versions/Sky")).unwrap();
            publish(root, "Sky", mc, &temp).unwrap();
            drop(stage);
            assert!(!temp.exists());
            assert!(!root.join("versions").join(mc).exists());
            let merged = load_and_merge_version_json(root, "Sky").unwrap();
            assert_eq!(minecraft::shared_core(&merged), Some(mc));
            assert!(
                merged["arguments"]["game"]
                    .to_string()
                    .contains("FMLTweaker")
            );
            assert!(validate_files(root, "Sky").unwrap().is_empty());
            for p in forge::legacy_preloads(mc).into_iter().chain([lib]) {
                assert!(root.join("libraries").join(p).is_file());
            }
        }
    }

    #[tokio::test]
    async fn shared_vanilla_pack_never_falls_back_to_an_unrelated_instance() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        core(root, "1.20.1");
        for name in ["A", "B"] {
            fs::create_dir_all(root.join("versions").join(name)).unwrap();
            install_shared(None, root, name, "1.20.1", None)
                .await
                .unwrap();
            assert!(validate_files(root, name).unwrap().is_empty());
        }
        assert_eq!(fs::read_dir(root.join("versions")).unwrap().count(), 2);
        put(
            &root.join("versions/1.20.1/1.20.1.json"),
            r#"{"id":"1.20.1","mainClass":"Unrelated"}"#,
        );
        put(&root.join("versions/1.20.1/1.20.1.jar"), b"other");
        assert_ne!(
            load_and_merge_version_json(root, "A").unwrap()["mainClass"],
            "Unrelated"
        );
        let shared = minecraft::core_dir(root, "1.20.1").unwrap();
        fs::write(shared.join("1.20.1.jar"), b"damaged").unwrap();
        assert!(!validate_files(root, "B").unwrap().is_empty());
        fs::write(shared.join("1.20.1.json"), b"{").unwrap();
        assert!(!validate_files(root, "A").unwrap().is_empty());
        core(root, "1.20.1");
        assert!(validate_files(root, "A").unwrap().is_empty());
        assert_eq!(
            fs::read(root.join("versions/1.20.1/1.20.1.jar")).unwrap(),
            b"other"
        );
    }

    #[tokio::test]
    async fn staged_modern_loaders_publish_only_verified_runtime_and_declared_libraries() {
        for (kind, mc) in [
            ("forge", "1.16.5"),
            ("neoforge", "1.21.1"),
            ("fabric", "1.20.1"),
            ("quilt", "1.20.1"),
        ] {
            let game = tempfile::tempdir().unwrap();
            let root = game.path();
            core(root, mc);
            let processor = matches!(kind, "forge" | "neoforge");
            let temp = stage_game(root, mc, true, processor).await.unwrap();
            let name = "Pack";
            fs::create_dir_all(root.join("versions/Pack")).unwrap();
            let mut profile = json!({"id":name,"inheritsFrom":mc,"mainClass":"Loader","libraries":[
                {"name":"x:test:1","downloads":{"artifact":{"path":"libs/test.jar"}}}
            ]});
            let source = temp.path().join("libraries");
            put(&source.join("libs/test.jar"), file_utils::test_jar_bytes());
            put(&source.join("unused.jar"), file_utils::test_jar_bytes());
            if processor {
                let client = file_utils::test_jar_bytes();
                profile["ar1sRuntime"] = json!({"loader":{"type":kind,"mc_version":mc,"loader_version":"1.0"},"files":{"generated/patched.jar":file_utils::sha1_hex(&client)}});
                put(
                    &temp.path().join("versions/Pack/Pack.json"),
                    profile.to_string(),
                );
                assert!(publish(root, name, mc, temp.path()).is_err());
                assert!(!root.join("versions/Pack/Pack.json").exists());
                assert!(!root.join("libraries/libs/test.jar").exists());
                put(&source.join("generated/patched.jar"), client);
            }
            put(
                &temp.path().join("versions/Pack/Pack.json"),
                profile.to_string(),
            );
            publish(root, name, mc, temp.path()).unwrap();
            drop(temp);
            assert!(validate_files(root, name).unwrap().is_empty());
            assert_eq!(
                root.join("libraries/generated/patched.jar").exists(),
                processor
            );
            assert!(!root.join("libraries/unused.jar").exists());
            assert!(!root.join("versions").join(mc).exists());
            let merged = load_and_merge_version_json(root, name).unwrap();
            assert_eq!(merged["mainClass"], "Loader");
            assert_eq!(merged["jar"], mc);
        }
    }

    #[tokio::test]
    async fn cancelled_install_does_not_publish_a_profile() {
        let game = tempfile::tempdir().unwrap();
        let root = game.path();
        fs::create_dir_all(root.join("versions/Sky")).unwrap();
        let cancel = AtomicBool::new(true);
        assert!(
            install_shared(None, root, "Sky", "1.7.10", Some(&cancel))
                .await
                .unwrap_err()
                .is_cancelled()
        );
        assert!(!root.join("versions/Sky/Sky.json").exists());
    }
}
