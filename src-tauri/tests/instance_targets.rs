use ar1s_launcher_lib::services::{config, instance, instance_settings, saves};
use std::{env, fs, process::Command};

#[tokio::test]
async fn stale_operations_cannot_retarget_matching_files() {
    // 配置根目录由可执行文件位置决定。子进程只接触临时目录里的合成数据。
    let exe = env::current_exe().unwrap();
    if env::var_os("AR1S_TARGET_TEST_ROOT").is_none() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = tmp.path().join("probe.exe");
        fs::copy(&exe, &runner).unwrap();
        let status = Command::new(runner)
            .current_dir(tmp.path())
            .env("AR1S_TARGET_TEST_ROOT", tmp.path())
            .arg("--nocapture")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let tmp = std::path::PathBuf::from(env::var_os("AR1S_TARGET_TEST_ROOT").unwrap());
    assert_eq!(config::init_storage(), tmp);
    assert!(!tmp.join("ar1s.json").exists());
    let root = tmp.join("A");
    let dir = root.join("versions/Sky");
    fs::create_dir_all(dir.join("saves/World")).unwrap();
    fs::create_dir_all(dir.join("mods")).unwrap();
    fs::create_dir_all(root.join("mods")).unwrap();
    fs::write(
        tmp.join("ar1s.json"),
        serde_json::json!({"game_dir":root,"version_isolation":true}).to_string(),
    )
    .unwrap();
    fs::write(
        dir.join("Sky.json"),
        r#"{"id":"Sky","mainClass":"net.fabricmc.loader.impl.launch.knot.KnotClient"}"#,
    )
    .unwrap();
    let other = tmp.join("B");
    let expected = other.to_str().unwrap();
    let error = ar1s_launcher_lib::services::file_verification::validate_version_files_sync(
        "Sky".into(),
        None,
        Some(expected),
    )
    .unwrap_err();
    assert_eq!(error.code(), "target_changed");
    let error = instance::check_manual_downloads("Sky".into(), Default::default(), Some(expected))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "target_changed");
    let marker = dir.join(".install-123-456");
    fs::write(&marker, b"").unwrap();
    let installing = ar1s_launcher_lib::utils::file_lock::acquire(
        &root.join(".ar1s/instances.lock"),
        std::time::Duration::ZERO,
    )
    .unwrap();
    assert!(!instance::check_instance_name_available("Sky", None).is_valid);
    assert!(config::get_game_dir_info().unwrap().versions.is_empty());
    drop(installing);
    assert!(instance::check_instance_name_available("Sky", None).is_valid);
    assert!(dir.join("Sky.json").is_file());
    fs::remove_file(marker).unwrap();
    assert!(!instance::check_instance_name_available("Sky", None).is_valid);
    fs::write(dir.join("mods/test.jar"), "local").unwrap();
    fs::write(root.join("mods/test.jar"), "shared").unwrap();
    // 真实文件锁与模拟游戏进程共用一个临时游戏目录。
    let held = ar1s_launcher_lib::utils::file_lock::acquire_shared(
        &root.join(".ar1s/run-Sky.lock"),
        std::time::Duration::ZERO,
    )
    .unwrap();
    let active = instance::get_instance_mods("Sky".into()).unwrap().remove(0);
    fs::create_dir_all(dir.join("resourcepacks")).unwrap();
    fs::create_dir_all(dir.join("shaderpacks")).unwrap();
    for name in ["resourcepacks/demo.zip", "shaderpacks/demo.zip"] {
        fs::write(dir.join(name), "original").unwrap();
    }
    assert_eq!(
        instance::set_mod_enabled("Sky".into(), active.file_name, false, active.target)
            .await
            .unwrap_err()
            .code(),
        "content_in_use"
    );
    assert_eq!(
        ar1s_launcher_lib::services::resourcepack::delete_resource_pack(
            "Sky".into(),
            "demo.zip".into()
        )
        .await
        .unwrap_err()
        .code(),
        "content_in_use"
    );
    assert_eq!(
        ar1s_launcher_lib::services::shaderpack::delete_shader_pack(
            "Sky".into(),
            "demo.zip".into()
        )
        .await
        .unwrap_err()
        .code(),
        "content_in_use"
    );
    drop(held);
    assert_eq!(
        fs::read(dir.join("resourcepacks/demo.zip")).unwrap(),
        b"original"
    );
    assert_eq!(
        fs::read(dir.join("shaderpacks/demo.zip")).unwrap(),
        b"original"
    );
    let selected = instance::get_instance_mods("Sky".into()).unwrap().remove(0);
    config::save_config_key("versionIsolation".into(), "false".into()).unwrap();
    // 更新检查返回的旧目录身份必须在联网及自动备份之前被拒绝。
    let changed = ar1s_launcher_lib::services::mod_installer::get_installer()
        .update_mod(
            "Sky".into(),
            "test.jar".into(),
            "unused".into(),
            "unused".into(),
            selected.target.clone(),
            Some("batch".into()),
        )
        .await
        .unwrap_err();
    assert_eq!(changed.code(), "target_changed");
    // 新目录下连目标子目录都没有时也应停止批次，不能把它当成普通下载失败。
    for folder in ["resourcepacks", "shaderpacks"] {
        assert!(!root.join(folder).exists());
    }
    let changed = ar1s_launcher_lib::services::resourcepack_installer::get_installer()
        .update(
            "Sky".into(),
            "demo.zip".into(),
            "unused".into(),
            "unused".into(),
            "old".into(),
        )
        .await
        .unwrap_err();
    assert_eq!(changed.code(), "target_changed");
    assert!(
        instance::delete_instance_mod(
            "Sky".into(),
            selected.file_name.clone(),
            selected.target.clone()
        )
        .await
        .is_err()
    );
    assert!(
        instance::set_mod_enabled(
            "Sky".into(),
            selected.file_name.clone(),
            false,
            selected.target.clone()
        )
        .await
        .is_err()
    );
    assert_eq!(fs::read(dir.join("mods/test.jar")).unwrap(), b"local");
    assert_eq!(fs::read(root.join("mods/test.jar")).unwrap(), b"shared");
    config::save_config_key("versionIsolation".into(), "true".into()).unwrap();
    instance::delete_instance_mod("Sky".into(), selected.file_name, selected.target)
        .await
        .unwrap();
    assert!(!dir.join("mods/test.jar").exists());

    fs::write(dir.join("saves/World/level.dat"), "old").unwrap();
    let backup = saves::backup_save("Sky", "World").await.unwrap();
    let target = saves::list_backups("Sky").unwrap().remove(0).target;
    let file = &backup.file_name;
    let held = ar1s_launcher_lib::utils::file_lock::acquire_shared(
        &root.join(".ar1s/run-Sky.lock"),
        std::time::Duration::ZERO,
    )
    .unwrap();
    assert!(
        saves::delete_backup("Sky", "World", file, &target)
            .await
            .is_err()
    );
    drop(held);
    let relative = std::path::Path::new(".ar1s/save-backups/World").join(file);
    let dest = tmp.join("B");
    let other = dest.join("versions/Sky");
    for copy in [root.join("versions/Copy"), other.clone()] {
        fs::create_dir_all(copy.join("saves/World")).unwrap();
        fs::create_dir_all(copy.join(".ar1s/save-backups/World")).unwrap();
        fs::copy(dir.join(&relative), copy.join(&relative)).unwrap();
        fs::write(copy.join("saves/World/level.dat"), "new").unwrap();
    }
    let check = async |name: &str, path: &std::path::Path| {
        assert!(
            saves::restore_backup(true, false, name, "World", file, &target)
                .await
                .is_err()
        );
        assert!(
            saves::delete_backup(name, "World", file, &target)
                .await
                .is_err()
        );
        assert_eq!(
            fs::read(path.join("saves/World/level.dat")).unwrap(),
            b"new"
        );
        assert_eq!(
            fs::read(path.join(&relative)).unwrap(),
            fs::read(dir.join(&relative)).unwrap()
        );
    };
    check("Copy", &root.join("versions/Copy")).await;
    let mut draft = instance_settings::load_draft("Sky").unwrap();
    draft.value.memory_mb = Some(8192);
    fs::write(other.join("instance-settings.json"), r#"{"memoryMb":2048}"#).unwrap();
    config::update_config(|c| {
        c.game_dir = dest.to_string_lossy().into_owned();
        Ok(())
    })
    .unwrap();
    check("Sky", &other).await;
    assert!(
        instance_settings::save("Sky", draft.value.clone(), &draft.target)
            .await
            .is_err()
    );
    assert_eq!(
        instance_settings::load("Sky").unwrap().memory_mb,
        Some(2048)
    );
    assert!(
        instance_settings::save("Missing", draft.value.clone(), &draft.target)
            .await
            .is_err()
    );
    assert!(!dest.join("versions/Missing").exists());
    config::update_config(|c| {
        c.game_dir = root.to_string_lossy().into_owned();
        Ok(())
    })
    .unwrap();
    instance_settings::save("Sky", draft.value, &draft.target)
        .await
        .unwrap();
    assert_eq!(
        instance_settings::load("Sky").unwrap().memory_mb,
        Some(8192)
    );
    saves::restore_backup(true, false, "Sky", "World", file, &target)
        .await
        .unwrap();
    saves::delete_backup("Sky", "World", file, &target)
        .await
        .unwrap();
    assert!(!dir.join(relative).exists());
}
