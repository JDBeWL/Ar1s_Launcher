use super::lock_dir;
use super::maintenance::prune_stale_run_locks;
use super::mods::{parse_mods_toml, read_mod_metadata};
use super::scan::get_instances_sync;
use std::fs;
use std::io::Write;

fn parse_mods_toml_name(text: &str) -> Option<String> {
    parse_mods_toml(text).name
}

/// 锁必须放在实例目录之外，否则 Windows 上目录内有打开的文件就无法重命名/删除实例
#[test]
fn test_run_locks_live_outside_instance_dirs() {
    let game = tempfile::TempDir::new().unwrap();
    let versions = game.path().join("versions");
    let instance = versions.join("1.20.1");
    fs::create_dir_all(&instance).unwrap();

    let lock_root = lock_dir(game.path());
    assert_eq!(lock_root, game.path().join(".ar1s"));
    assert!(!lock_root.starts_with(&versions));
    assert!(!instance.join(".natives.lock").exists());
}

#[test]
fn test_prune_removes_run_locks_of_deleted_instances_only() {
    let game = tempfile::TempDir::new().unwrap();
    let versions = game.path().join("versions");
    fs::create_dir_all(versions.join("still-here")).unwrap();

    let lock_root = lock_dir(game.path());
    fs::create_dir_all(&lock_root).unwrap();
    fs::write(lock_root.join("run-still-here.lock"), b"").unwrap();
    fs::write(lock_root.join("run-gone.lock"), b"").unwrap();
    fs::write(lock_root.join("instances.lock"), b"").unwrap();

    prune_stale_run_locks(game.path(), &versions);

    assert!(lock_root.join("run-still-here.lock").exists());
    assert!(!lock_root.join("run-gone.lock").exists());
    assert!(lock_root.join("instances.lock").exists());
}

/// 有游戏进程持有共享锁时，清理逻辑绝不能把它的锁文件删掉
#[test]
fn test_prune_never_removes_a_held_run_lock() {
    let game = tempfile::TempDir::new().unwrap();
    let versions = game.path().join("versions");
    fs::create_dir_all(&versions).unwrap();
    let lock_root = lock_dir(game.path());
    fs::create_dir_all(&lock_root).unwrap();

    let path = lock_root.join("run-orphan.lock");
    let held = crate::utils::file_lock::acquire_shared(&path, std::time::Duration::from_millis(50))
        .expect("持有共享锁");

    // 实例目录不存在，但锁仍被持有：不能删
    prune_stale_run_locks(game.path(), &versions);
    assert!(path.exists(), "正在运行的实例的锁不能被清掉");

    drop(held);
    assert!(!path.exists(), "持有者释放后文件自动消失");
}

#[test]
fn test_prune_is_a_noop_without_lock_dir() {
    let game = tempfile::TempDir::new().unwrap();
    let versions = game.path().join("versions");
    fs::create_dir_all(&versions).unwrap();

    prune_stale_run_locks(game.path(), &versions);
}

#[test]
fn test_migrate_moves_resume_state_and_drops_old_locks() {
    let game = tempfile::TempDir::new().unwrap();
    let versions = game.path().join("versions");
    let instance = versions.join("1.20.1");
    fs::create_dir_all(&instance).unwrap();
    fs::write(instance.join(".natives.lock"), b"").unwrap();

    let legacy = game.path().join(".download_state");
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("1.20.1.json"), r#"{"completed_files":{}}"#).unwrap();
    fs::write(legacy.join("download.lock"), b"").unwrap();
    fs::write(legacy.join("run-1.20.1.lock"), b"").unwrap();

    super::migrate_legacy_state(game.path(), &versions);

    // 续传状态要搬过去，否则已经下好的文件会重下
    let migrated = lock_dir(game.path()).join("download_state/1.20.1.json");
    assert!(migrated.exists());
    assert!(!legacy.exists());
    assert!(!instance.join(".natives.lock").exists());
}

/// 关闭隔离后，实例卡片上的模组数必须来自共享根目录，
/// 而不是实例目录里那些根本不会被加载的旧文件
#[test]
fn test_shared_mode_counts_mods_from_game_root() {
    let game = tempfile::TempDir::new().unwrap();
    let versions = game.path().join("versions");
    let instance = versions.join("1.20.1-Forge");
    fs::create_dir_all(&instance).unwrap();
    fs::write(
        instance.join("1.20.1-Forge.json"),
        r#"{"id":"1.20.1-Forge","inheritsFrom":"1.20.1","mainClass":"cpw.mods.bootstraplauncher.BootstrapLauncher"}"#,
    )
    .unwrap();

    // 实例目录里残留一个模组，共享目录里有两个
    fs::create_dir_all(instance.join("mods")).unwrap();
    fs::write(instance.join("mods/stale.jar"), b"x").unwrap();
    fs::create_dir_all(game.path().join("mods")).unwrap();
    for name in ["a.jar", "b.jar"] {
        fs::write(game.path().join("mods").join(name), b"x").unwrap();
    }

    let isolated = get_instances_sync(&versions, true).unwrap();
    assert_eq!(isolated[0].mod_count, Some(1), "隔离时应看实例目录");

    let shared = get_instances_sync(&versions, false).unwrap();
    assert_eq!(shared[0].mod_count, Some(2), "关闭隔离时应看根目录");
}

#[test]
fn test_base_and_loader_versions_are_both_listed() {
    let game = tempfile::TempDir::new().unwrap();
    let versions = game.path().join("versions");

    fs::create_dir_all(versions.join("test-base")).unwrap();
    fs::write(
        versions.join("test-base/test-base.json"),
        r#"{"id":"test-base","mainClass":"net.minecraft.client.main.Main"}"#,
    )
    .unwrap();

    fs::create_dir_all(versions.join("test-forge")).unwrap();
    fs::write(
        versions.join("test-forge/test-forge.json"),
        r#"{"id":"test-forge","inheritsFrom":"test-base","mainClass":"cpw.mods.bootstraplauncher.BootstrapLauncher"}"#,
    )
    .unwrap();

    let list = get_instances_sync(&versions, true).unwrap();

    assert_eq!(list.len(), 2);
    assert_eq!(
        list.iter()
            .find(|instance| instance.id == "test-base")
            .unwrap()
            .required_by,
        ["test-forge"]
    );
    assert!(list.iter().any(|instance| instance.id == "test-forge"));
}

#[test]
fn forge_library_uses_loader_version_even_with_a_branch_suffix() {
    for (coordinate, expected) in [
        ("forge:1.7.10-10.13.4.1614-1.7.10", "10.13.4.1614"),
        ("forge:1.8.9-11.15.1.2318-1.8.9", "11.15.1.2318"),
        ("forge:1.12.2-14.23.5.2847", "14.23.5.2847"),
        ("fmlloader:1.20.1-47.4.0", "47.4.0"),
    ] {
        let json = serde_json::json!({
            "libraries": [{"name": format!("net.minecraftforge:{coordinate}")}]
        });
        let (loader, version) = super::descriptor::parse_loader_from_libraries(&json);
        assert_eq!(loader.as_deref(), Some("Forge"));
        assert_eq!(version.as_deref(), Some(expected));
    }
}

#[test]
fn test_mods_toml_name_survives_table_headers() {
    let text = "modLoader=\"javafml\"\nloaderVersion=\"[47,)\"\nlicense=\"MIT\"\n\n[[mods]]\nmodId=\"examplemod\"\nversion=\"1.0\"\ndisplayName=\"示例模组\"\n";
    assert_eq!(parse_mods_toml_name(text).as_deref(), Some("示例模组"));
}

#[test]
fn test_mods_toml_name_falls_back_to_mod_id() {
    let text = "[[mods]]\nmodId=\"examplemod\"\n";
    assert_eq!(parse_mods_toml_name(text).as_deref(), Some("examplemod"));
}

#[test]
fn test_mods_toml_name_skips_empty_display_name() {
    let text = "[[mods]]\nmodId=\"examplemod\"\ndisplayName=\"\"\n";
    assert_eq!(parse_mods_toml_name(text).as_deref(), Some("examplemod"));
}

/// Forge MDK 模板到处是 `#mandatory`，行内注释不能被当成名字的一部分
#[test]
fn test_mods_toml_name_strips_inline_comment() {
    let text = "[[mods]] #mandatory\nmodId = \"opack2reload\" #mandatory\ndisplayName = \"0Pack2Reload\" #mandatory\n";
    assert_eq!(parse_mods_toml_name(text).as_deref(), Some("0Pack2Reload"));
}

#[test]
fn test_mods_toml_name_keeps_hash_inside_quotes() {
    let text = "[[mods]]\nmodId=\"examplemod\"\ndisplayName=\"Mod #1\" #mandatory\n";
    assert_eq!(parse_mods_toml_name(text).as_deref(), Some("Mod #1"));
}

#[test]
fn test_mods_toml_name_reads_literal_strings_and_escapes() {
    // 单引号是字面串，不处理转义
    let text = "[[mods]]\nmodId='examplemod'\ndisplayName='Literal \\\" Name'\n";
    assert_eq!(
        parse_mods_toml_name(text).as_deref(),
        Some("Literal \\\" Name")
    );

    // 双引号串里的转义要还原
    let text = "[[mods]]\nmodId=\"examplemod\"\ndisplayName=\"A \\\"quoted\\\" mod\"\n";
    assert_eq!(
        parse_mods_toml_name(text).as_deref(),
        Some("A \"quoted\" mod")
    );
}

#[test]
fn test_mods_toml_name_reads_single_line_multiline_string() {
    let text = "[[mods]]\nmodId=\"examplemod\"\ndisplayName=\"\"\"Example\"\"\"\n";
    assert_eq!(parse_mods_toml_name(text).as_deref(), Some("Example"));
}

/// description 的多行正文里可能写着看起来像键值的行，不能拿来当名字
#[test]
fn test_mods_toml_name_ignores_multiline_description_body() {
    let text = "[[mods]]\nmodId=\"examplemod\"\ndisplayName=\"Example\"\ndescription='''\nmodId=\"bogus\"\ndisplayName=\"Bogus\"\n'''\n";
    assert_eq!(parse_mods_toml_name(text).as_deref(), Some("Example"));
}

#[test]
fn test_mods_toml_name_skips_commented_out_display_name() {
    let text = "[[mods]]\nmodId=\"examplemod\"\n#displayName=\"Bogus\" #optional\n";
    assert_eq!(parse_mods_toml_name(text).as_deref(), Some("examplemod"));
}

/// 未跑资源处理的构建会把 `${mod_name}` 原样打进 jar，不能拿来当展示名
#[test]
fn test_mods_toml_name_skips_unresolved_placeholders() {
    let text = "modId=\"compactmekanismmachines\"\nversion=\"${mod_version}\"\ndisplayName=\"${mod_name}\"\n";
    assert_eq!(
        parse_mods_toml_name(text).as_deref(),
        Some("compactmekanismmachines")
    );

    let text = "modId=\"${mod_id}\"\ndisplayName=\"${mod_name}\"\n";
    assert_eq!(parse_mods_toml_name(text), None);
}

fn write_metadata_jar(path: &std::path::Path, forge: &str, neoforge: Option<&str>) {
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("META-INF/mods.toml", options).unwrap();
    zip.write_all(forge.as_bytes()).unwrap();
    if let Some(neoforge) = neoforge {
        zip.start_file("META-INF/neoforge.mods.toml", options)
            .unwrap();
        zip.write_all(neoforge.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

/// NeoForge 只读 neoforge.mods.toml；同包残留的 Forge 模板不应抢先
#[test]
fn test_mod_metadata_prefers_neoforge_manifest() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("mod.jar");
    write_metadata_jar(
        &path,
        "modId=\"compactmekanismmachines\"\ndisplayName=\"${mod_name}\"\n",
        Some("modId=\"compactmekanismmachines\"\ndisplayName=\"Compact Mekanism Machines\"\n"),
    );

    assert_eq!(
        read_mod_metadata(&path).name.as_deref(),
        Some("Compact Mekanism Machines")
    );
}

#[test]
fn test_mod_metadata_ignores_placeholder_only_metadata() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("mod.jar");
    write_metadata_jar(
        &path,
        "modId=\"${mod_id}\"\ndisplayName=\"${mod_name}\"\n",
        None,
    );

    let metadata = read_mod_metadata(&path);
    assert!(metadata.name.is_none() && metadata.ids.is_empty());
}

#[tokio::test]
async fn shared_world_is_locked_across_instances_until_the_last_game_exits() {
    let temp = tempfile::tempdir().unwrap();
    let game = temp.path();
    let a = super::acquire_run_shared_lock(game, "A", false)
        .await
        .unwrap();
    let b = super::acquire_run_shared_lock(game, "B", false)
        .await
        .unwrap();
    drop(a);
    // 隔离目录与共享目录互不影响。
    drop(super::acquire_save_lock(game, "C", true).await.unwrap());
    assert!(matches!(
        super::acquire_save_lock(game, "C", false).await,
        Err(crate::errors::LauncherError::Busy(_))
    ));
    drop(b);
    let restore = super::acquire_save_lock(game, "C", false).await.unwrap();
    assert!(
        crate::utils::file_lock::acquire_shared(
            &super::shared_content_lock(game),
            std::time::Duration::from_millis(50)
        )
        .is_err()
    );
    drop(restore);
    assert!(
        super::acquire_run_shared_lock(game, "A", false)
            .await
            .is_ok()
    );
}

#[test]
fn rename_rejects_invalid_json_and_rolls_back_failed_directory_move() {
    use super::lifecycle::rename_instance_files;
    let tmp = tempfile::tempdir().unwrap();
    let versions = tmp.path();
    let dir = versions.join("1.20.1");
    fs::create_dir(&dir).unwrap();
    let path = dir.join("1.20.1.json");
    fs::write(&path, "{").unwrap();
    fs::write(dir.join("1.20.1.jar"), b"client").unwrap();
    assert!(rename_instance_files(versions, "1.20.1", "Sky").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{");
    let original = r#"{ "id": "1.20.1" }"#;
    fs::write(&path, original).unwrap();
    let dest = versions.join("Sky");
    fs::write(&dest, "occupied").unwrap();
    assert!(rename_instance_files(versions, "1.20.1", "Sky").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert_eq!(fs::read(dir.join("1.20.1.jar")).unwrap(), b"client");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    assert_eq!(fs::read_to_string(&dest).unwrap(), "occupied");
    fs::remove_file(dest).unwrap();
    fs::write(dir.join("Sky.json"), "unrelated").unwrap();
    assert!(rename_instance_files(versions, "1.20.1", "Sky").is_err());
    assert_eq!(
        fs::read_to_string(dir.join("Sky.json")).unwrap(),
        "unrelated"
    );
    fs::remove_file(dir.join("Sky.json")).unwrap();
    rename_instance_files(versions, "1.20.1", "Sky").unwrap();
    let list = get_instances_sync(versions, true).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].version, "Sky");
    assert_eq!(list[0].game_version.as_deref(), Some("1.20.1"));
    assert!(versions.join("Sky/Sky.jar").exists());
    assert!(!versions.join("Sky/1.20.1.json").exists());
}

#[test]
fn deletion_counts_only_files_in_the_target_instance() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("versions/Sky");
    for path in [
        "saves/Local/level.dat",
        ".ar1s/save-backups/Local/first.zip",
        ".ar1s/save-backups/Old/second.zip",
        "mods/tool.jar",
    ] {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"data").unwrap();
    }
    fs::create_dir_all(temp.path().join("saves/Shared")).unwrap();
    fs::write(temp.path().join("saves/Shared/level.dat"), b"shared").unwrap();
    let info = super::lifecycle::deletion_info_in(&dir).unwrap();
    assert_eq!((info.worlds, info.backups, info.bytes), (1, 2, 16));
}

#[test]
fn legacy_vanilla_version_is_recovered_from_the_client_and_survives_rename() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let dir = root.join("Sky");
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("Sky.json"),
        r#"{"id":"Sky","mainClass":"net.minecraft.client.main.Main"}"#,
    )
    .unwrap();
    let file = fs::File::create(dir.join("Sky.jar")).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file("version.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(br#"{"id":"1.20.1"}"#).unwrap();
    drop(zip.finish().unwrap());
    let list = get_instances_sync(root, true).unwrap();
    assert_eq!(list[0].game_version.as_deref(), Some("1.20.1"));
    super::lifecycle::rename_instance_files(root, "Sky", "NewSky").unwrap();
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("NewSky/instance.json")).unwrap()).unwrap();
    assert_eq!(metadata["minecraft"], "1.20.1");
}

#[test]
fn scan_follows_numeric_loader_parent_and_recovers_metadata_on_parse_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for (name, content) in [
        ("Sky", r#"{"id":"Sky","inheritsFrom":"1.20.1-Fabric"}"#),
        (
            "1.20.1-Fabric",
            r#"{"id":"1.20.1-Fabric","inheritsFrom":"1.20.1"}"#,
        ),
        ("Damaged", "{"),
    ] {
        let dir = root.join(name);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(format!("{name}.json")), content).unwrap();
    }
    fs::write(
        root.join("Damaged/instance.json"),
        r#"{"minecraft":"1.21.1"}"#,
    )
    .unwrap();
    let instances = get_instances_sync(root, true).unwrap();
    for (name, expected) in [("Sky", "1.20.1"), ("Damaged", "1.21.1")] {
        let instance = instances.iter().find(|item| item.name == name).unwrap();
        assert_eq!(instance.game_version.as_deref(), Some(expected));
    }
}

#[test]
fn review_rename_preserves_child_instance() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("versions");
    fs::create_dir_all(dir.join("1.20.1")).unwrap();
    fs::create_dir_all(dir.join("Fabric")).unwrap();
    fs::write(
        dir.join("1.20.1/1.20.1.json"),
        r#"{"id":"1.20.1","mainClass":"Main"}"#,
    )
    .unwrap();
    fs::write(
        dir.join("1.20.1/1.20.1.jar"),
        crate::utils::file_utils::test_jar_bytes(),
    )
    .unwrap();
    fs::write(
        dir.join("Fabric/Fabric.json"),
        r#"{"id":"Fabric","inheritsFrom":"1.20.1"}"#,
    )
    .unwrap();
    let validate =
        || crate::services::file_verification::validate_files(root.path(), "Fabric").unwrap();
    assert!(validate().is_empty());
    let error = super::lifecycle::rename_instance_files(&dir, "1.20.1", "Vanilla").unwrap_err();
    assert!(error.to_string().contains("Fabric"));
    assert!(validate().is_empty());
    super::save_profile_backup(&dir.join("Fabric"), "Fabric").unwrap();
    fs::remove_file(dir.join("Fabric/Fabric.json")).unwrap();
    assert!(!validate().is_empty());
    let error = super::lifecycle::rename_instance_files(&dir, "1.20.1", "Vanilla").unwrap_err();
    assert!(error.to_string().contains("Fabric"));
}

#[test]
fn review_rename_preserves_explicit_self_jar() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("versions");
    fs::create_dir_all(dir.join("Sky")).unwrap();
    fs::write(
        dir.join("Sky/Sky.json"),
        r#"{"id":"Sky","jar":"Sky","mainClass":"Main"}"#,
    )
    .unwrap();
    fs::write(
        dir.join("Sky/Sky.jar"),
        crate::utils::file_utils::test_jar_bytes(),
    )
    .unwrap();
    let validate =
        |name| crate::services::file_verification::validate_files(root.path(), name).unwrap();
    assert!(validate("Sky").is_empty());
    super::lifecycle::rename_instance_files(&dir, "Sky", "Land").unwrap();
    assert_eq!(validate("Land"), Vec::<String>::new());
}

#[tokio::test]
async fn shared_pack_does_not_lock_or_modify_existing_vanilla_instance() {
    let game = tempfile::tempdir().unwrap();
    let root = game.path();
    let versions = root.join("versions");
    fs::create_dir_all(versions.join("1.20.1/saves")).unwrap();
    fs::write(versions.join("1.20.1/saves/world"), "world").unwrap();
    fs::write(
        versions.join("1.20.1/1.20.1.json"),
        r#"{"id":"1.20.1","mainClass":"Vanilla"}"#,
    )
    .unwrap();
    fs::create_dir_all(versions.join("Sky")).unwrap();
    crate::services::loaders::install_shared(None, root, "Sky", "1.20.1", None)
        .await
        .unwrap();
    let instances = get_instances_sync(&versions, true).unwrap();
    assert_eq!(instances.len(), 2);
    assert!(
        instances
            .iter()
            .all(|instance| instance.required_by.is_empty())
    );
    assert!(
        instances
            .iter()
            .any(|i| i.name == "Sky" && i.game_version.as_deref() == Some("1.20.1"))
    );
    super::lifecycle::rename_instance_files(&versions, "1.20.1", "Original").unwrap();
    assert_eq!(
        fs::read(versions.join("Original/saves/world")).unwrap(),
        b"world"
    );
    super::lifecycle::rename_instance_files(&versions, "Sky", "Cloud").unwrap();
    let profile: serde_json::Value =
        serde_json::from_slice(&fs::read(versions.join("Cloud/Cloud.json")).unwrap()).unwrap();
    assert_eq!(
        crate::utils::minecraft::shared_core(&profile),
        Some("1.20.1")
    );
    assert!(!versions.join("1.20.1").exists());
}

#[test]
fn scan_allows_repair_of_an_old_renamed_client_without_a_profile() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("Sky");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("Sky.jar"),
        crate::utils::file_utils::test_jar_bytes(),
    )
    .unwrap();
    assert!(get_instances_sync(root.path(), true).unwrap().is_empty());
    fs::write(dir.join("instance.json"), r#"{"minecraft":"1.20.1"}"#).unwrap();
    assert_eq!(
        get_instances_sync(root.path(), true).unwrap()[0].name,
        "Sky"
    );
    fs::write(dir.join(".install-111-222"), b"").unwrap();
    assert!(get_instances_sync(root.path(), true).unwrap().is_empty());
}

#[test]
fn scan_ignores_an_uncommitted_modpack_even_after_profile_publish() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("Pack");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("Pack.json"),
        r#"{"id":"Pack","mainClass":"Loader"}"#,
    )
    .unwrap();
    let marker = dir.join(".install-123-1234567890");
    fs::write(&marker, b"").unwrap();
    assert!(get_instances_sync(root.path(), true).unwrap().is_empty());
    fs::remove_file(marker).unwrap();
    assert_eq!(get_instances_sync(root.path(), true).unwrap().len(), 1);
}
