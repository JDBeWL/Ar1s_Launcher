//! CurseForge 手动下载待办复查。
//!
//! 仅在显式复查时移除已核实的条目。之后更新或删除文件不会重新生成待办。

use super::{acquire_instance_lock, get_dirs};
use crate::errors::LauncherError;
use crate::services::{config, curseforge::CfManualFile};
use crate::utils::file_utils;
use std::{collections::HashMap, fs, path::Path};

/// 在实例锁内核验并保存剩余待办，返回仍未通过校验的条目。
/// 平台未提供文件名时，`file_names` 使用下载页 URL 映射到用户指定的本地文件名。
pub async fn check_manual_downloads(
    name: String,
    file_names: HashMap<String, String>,
) -> Result<Vec<CfManualFile>, LauncherError> {
    let (game, versions) = get_dirs()?;
    let dir = file_utils::instance_dir(&versions, &name)?;
    let lock = acquire_instance_lock(&game).await?;
    if !config::is_version_isolated() {
        return Err(LauncherError::Custom(
            "请先开启版本隔离，再检查整合包文件".into(),
        ));
    }
    tokio::task::spawn_blocking(move || {
        let _lock = lock;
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
    let count = files.len();
    let mut pending = Vec::new();
    for file in files {
        // 平台提供的真实文件名优先，只有占位标识可以由用户补充。
        let name = if file.name.starts_with("projectID ") && file.name.contains(" / fileID ") {
            file_names.get(&file.url).map(String::as_str).unwrap_or("")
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
        if !verified {
            pending.push(file);
        }
    }
    if pending.len() != count {
        json["manual_downloads"] = serde_json::to_value(&pending)?;
        let mut staged = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(staged.as_file_mut(), &json)?;
        staged.persist(&meta).map_err(|e| e.error)?;
    }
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
    fs::write(&jar, b"newer").unwrap();
    assert_eq!(check_pending(dir, &HashMap::new()).unwrap().len(), 2);
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(meta).unwrap()).unwrap();
    assert_eq!(saved["minecraft"], "1.12.2");
}
