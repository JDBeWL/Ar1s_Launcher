//! CurseForge 手动下载待办复查。
//!
//! 分次复查时保留已匹配的文件，全部通过后不再跟踪用户对模组的修改。

use super::acquire_instance_lock;
use crate::errors::LauncherError;
use crate::services::{config, curseforge::CfManualFile};
use crate::utils::file_utils;
use std::{collections::HashMap, fs, path::Path};

/// 手动下载清单只包含必需项。预检和直接启动都以磁盘上的复查结果为准。
pub(crate) fn ensure_ready(dir: &Path) -> Result<(), LauncherError> {
    ensure_launchable(dir, true)
}

pub(crate) fn ensure_launchable(dir: &Path, isolated: bool) -> Result<(), LauncherError> {
    super::ensure_installed(dir)?;
    let path = dir.join("instance.json");
    if !path.try_exists()? {
        return Ok(());
    }
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
    if !isolated && json["source"] == "curseforge" && json["type"] == "modpack" {
        return Err(LauncherError::localized(
            "pack_requires_isolation",
            "请开启版本隔离，游戏才能加载该整合包的必需文件",
            vec![],
        ));
    }
    if let Some(pending) = json.get_mut("manual_downloads") {
        let files: Vec<CfManualFile> = serde_json::from_value(pending.take())?;
        if !files.is_empty() {
            return Err(LauncherError::localized(
                "manual_downloads_pending",
                format!(
                    "尚有 {} 个必需文件未确认，请在实例详情中下载并复查",
                    files.len()
                ),
                vec![files.len().to_string()],
            ));
        }
    }
    Ok(())
}

/// 在实例锁内核验并保存剩余待办，返回仍未通过校验的条目。
/// 平台未提供文件名时，`file_names` 使用下载页 URL 映射到用户指定的本地文件名。
pub async fn check_manual_downloads(
    name: String,
    file_names: HashMap<String, String>,
    expected_game_dir: Option<&str>,
) -> Result<Vec<CfManualFile>, LauncherError> {
    let cfg = config::for_game_dir(expected_game_dir)?;
    let game = Path::new(&cfg.game_dir);
    let versions = game.join("versions");
    let dir = file_utils::instance_dir(&versions, &name)?;
    let lock = acquire_instance_lock(game).await?;
    let run = super::acquire_run_lock(game, &name).await?;
    super::ensure_installed(&dir)?;
    if !config::for_game_dir(Some(&cfg.game_dir))?.version_isolation {
        return Err(LauncherError::Custom(
            "请先开启版本隔离，再检查整合包文件".into(),
        ));
    }
    tokio::task::spawn_blocking(move || {
        let _locks = (lock, run);
        check_pending(&dir, &file_names)
    })
    .await
    .map_err(|e| LauncherError::Custom(e.to_string()))?
}

fn check_pending(
    dir: &Path,
    file_names: &HashMap<String, String>,
) -> Result<Vec<CfManualFile>, LauncherError> {
    let meta = dir.join("instance.json");
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&meta)?)?;
    let files: Vec<CfManualFile> = serde_json::from_value(json["manual_downloads"].take())?;
    if files.is_empty() {
        return Ok(files);
    }
    // 待办全部清空前也要核对上次通过的条目，防止同一个 JAR 被多次指派或中途移走。
    let previous: Vec<(CfManualFile, String)> = match json.get_mut("manual_verified") {
        Some(value) => serde_json::from_value(value.take())?,
        None => Vec::new(),
    };
    let mut matched = Vec::new();
    let mut used = std::collections::HashSet::new();
    let mut pending = Vec::new();
    for (file, prior_name) in previous
        .into_iter()
        .chain(files.into_iter().map(|file| (file, String::new())))
    {
        // 平台提供的真实文件名优先，只有占位标识可以由用户补充。
        let name = if file.name.starts_with("projectID ") && file.name.contains(" / fileID ") {
            file_names
                .get(&file.url)
                .map(String::as_str)
                .unwrap_or(&prior_name)
        } else {
            &file.name
        };
        if file_utils::validate_file_name_or_error(name).is_err()
            || (name != file.name && !file_utils::archive_path(Path::new(name)))
        {
            pending.push(file);
            continue;
        }
        let hash = (!file.sha1.is_empty()).then_some(file.sha1.as_str());
        // CurseForge 清单未区分资源包和模组，ZIP 也可能已被放入 resourcepacks。
        let verified = file_utils::verify_file(&dir.join("mods").join(name), hash, file.size)?
            || (name.to_ascii_lowercase().ends_with(".zip")
                && file_utils::verify_file(
                    &dir.join("resourcepacks").join(name),
                    hash,
                    file.size,
                )?);
        if verified && used.insert(name.to_lowercase()) {
            let name = name.to_owned();
            matched.push((file, name));
        } else {
            pending.push(file);
        }
    }
    json["manual_downloads"] = serde_json::to_value(&pending)?;
    if pending.is_empty() {
        json.as_object_mut().unwrap().remove("manual_verified");
    } else {
        json["manual_verified"] = serde_json::to_value(matched)?;
    }
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(staged.as_file_mut(), &json)?;
    staged.persist(&meta).map_err(|e| e.error)?;
    Ok(pending)
}

#[test]
fn pending_downloads_survive_rescan_and_rename() {
    let temp = tempfile::tempdir().unwrap();
    let versions = temp.path().join("versions");
    let dir = versions.join("Pack");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("Pack.json"),
        r#"{"id":"Pack","inheritsFrom":"1.16.5"}"#,
    )
    .unwrap();
    fs::write(
        dir.join("instance.json"),
        r#"{"minecraft":"1.16.5","manual_downloads":[{"name":"mod.jar","url":"page"}]}"#,
    )
    .unwrap();
    super::lifecycle::rename_instance_files(&versions, "Pack", "Renamed").unwrap();
    let list = super::scan::get_instances_sync(&versions, true).unwrap();
    assert_eq!(list[0].name, "Renamed");
    assert_eq!(list[0].manual_downloads[0].name, "mod.jar");
    assert_eq!(
        serde_json::to_value(&list[0]).unwrap()["manualDownloads"][0]["url"],
        "page"
    );
}

#[test]
fn unnamed_download_requires_a_valid_local_file() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("mods")).unwrap();
    fs::write(
        dir.join("instance.json"),
        r#"{"manual_downloads":[{"name":"projectID 1 / fileID 2","url":"page"}]}"#,
    )
    .unwrap();
    assert!(ensure_ready(dir).is_err());
    let mut names = HashMap::from([("page".into(), "../instance.json".into())]);
    assert_eq!(check_pending(dir, &names).unwrap().len(), 1);
    names.insert("page".into(), "item.jar".into());
    fs::write(dir.join("mods/item.jar"), b"invalid").unwrap();
    assert_eq!(check_pending(dir, &names).unwrap().len(), 1);
    let file = fs::File::create(dir.join("mods/item.jar")).unwrap();
    let mut archive = zip::ZipWriter::new(file);
    archive
        .start_file("mod.info", zip::write::SimpleFileOptions::default())
        .unwrap();
    std::io::Write::write_all(&mut archive, b"data").unwrap();
    archive.finish().unwrap();
    assert!(check_pending(dir, &names).unwrap().is_empty());
    ensure_ready(dir).unwrap();
}

#[test]
fn one_jar_cannot_clear_two_manual_downloads_across_rechecks() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir(dir.join("mods")).unwrap();
    fs::write(dir.join("mods/a.jar"), file_utils::test_jar_bytes()).unwrap();
    fs::write(
        dir.join("instance.json"),
        r#"{"source":"curseforge","type":"modpack","manual_downloads":[
        {"name":"projectID 11 / fileID 1","url":"one"},
        {"name":"projectID 22 / fileID 2","url":"two"}
    ]}"#,
    )
    .unwrap();
    for url in ["one", "two"] {
        let names = HashMap::from([(url.to_string(), "a.jar".to_owned())]);
        let pending = check_pending(dir, &names).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].url, "two");
        assert!(ensure_ready(dir).is_err());
    }
    fs::write(dir.join("mods/b.jar"), file_utils::test_jar_bytes()).unwrap();
    let names = HashMap::from([("two".to_owned(), "b.jar".to_owned())]);
    assert!(check_pending(dir, &names).unwrap().is_empty());
    ensure_ready(dir).unwrap();
    assert_eq!(
        ensure_launchable(dir, false).unwrap_err().code(),
        "pack_requires_isolation"
    );
    assert!(
        !fs::read_to_string(dir.join("instance.json"))
            .unwrap()
            .contains("manual_verified")
    );
}

#[test]
fn check_preserves_metadata_and_only_retires_verified_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("mods")).unwrap();
    let jar = dir.join("mods/demo.jar");
    fs::write(&jar, b"valid").unwrap();
    let hash = file_utils::sha1_file(&jar).unwrap();
    let meta = dir.join("instance.json");
    fs::write(
        &meta,
        serde_json::json!({
            "minecraft": "1.12.2",
            "manual_downloads": [
                {"name":"demo.jar","url":"page","sha1":hash,"size":5},
                {"name":"missing.jar","url":"page2"},
                {"name":"../instance.json","url":"page3"}
            ]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(&jar, b"wrong").unwrap();
    assert_eq!(check_pending(dir, &HashMap::new()).unwrap().len(), 3);
    fs::write(&jar, b"valid").unwrap();
    let pending = check_pending(dir, &HashMap::new()).unwrap();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0].url, "page2");
    fs::write(&jar, b"wrong").unwrap();
    assert_eq!(check_pending(dir, &HashMap::new()).unwrap().len(), 3);
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(meta).unwrap()).unwrap();
    assert_eq!(saved["minecraft"], "1.12.2");
}
