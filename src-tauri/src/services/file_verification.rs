//! 启动预检和修复下载共用大小、SHA-1 和文件指纹缓存。

use crate::errors::LauncherError;
use crate::services::config::load_config;
use crate::utils::{file_utils, library::resolve_library_files, minecraft::find_jar_version};
use serde_json::Value;
use std::{collections::HashSet, fs, path::Path};

// 按内容哈希去重，同一个资源可能被多个逻辑名称引用。
pub(crate) type AssetIndex = std::collections::BTreeMap<String, u64>;

/// 本地索引和新下载的索引采用同一校验标准，错误页面和残缺对象不能落盘或进入缓存。
pub(crate) fn parse_asset_index(bytes: &[u8], descriptor: &Value) -> Option<AssetIndex> {
    if descriptor["size"]
        .as_u64()
        .is_some_and(|size| size > 0 && size != bytes.len() as u64)
        || descriptor["sha1"]
            .as_str()
            .is_some_and(|hash| !file_utils::verify_sha1(bytes, hash))
    {
        return None;
    }
    let index: Value = serde_json::from_slice(bytes).ok()?;
    let objects = index["objects"].as_object()?;
    objects
        .values()
        .map(|obj| {
            let hash = obj["hash"].as_str()?;
            if hash.len() != 40 {
                return None;
            }
            Some((
                file_utils::parse_sha1(hash)?,
                obj["size"].as_u64().unwrap_or(0),
            ))
        })
        .collect()
}

pub(crate) fn asset_index_id(descriptor: &Value) -> Result<Option<&str>, LauncherError> {
    if descriptor.is_null() {
        return Ok(None);
    }
    let id = descriptor["id"]
        .as_str()
        .ok_or_else(|| LauncherError::Custom("无法获取资源索引ID".into()))?;
    file_utils::validate_file_name_or_error(id)?;
    Ok(Some(id))
}

/// 只接入具有可验证摘要的官方日志配置；旧配置缺失时沿用游戏默认日志。
pub(crate) fn log_config(root: &Path, json: &Value) -> Option<crate::models::DownloadJob> {
    let client = &json["logging"]["client"];
    let file = &client["file"];
    let id = file["id"].as_str()?;
    file_utils::validate_file_name_or_error(id).ok()?;
    let sha = file["sha1"].as_str()?;
    let url = file["url"].as_str()?;
    if client["type"] != "log4j2-xml"
        || client["argument"] != "-Dlog4j.configurationFile=${path}"
        || !id.ends_with(".xml")
        || sha.len() != 40
        || !sha.bytes().all(|b| b.is_ascii_hexdigit())
        || !url.starts_with("https://")
    {
        return None;
    }
    Some(crate::models::DownloadJob::new(
        url.into(),
        vec![],
        root.join("assets/log_configs").join(id),
        file["size"].as_u64().unwrap_or_default(),
        Some(sha.into()),
    ))
}
#[test]
fn logging_config_requires_hash_and_simple_filename() {
    let mut json = serde_json::json!({"logging":{"client":{"type":"log4j2-xml","argument":"-Dlog4j.configurationFile=${path}","file":{"id":"client.xml","url":"https://example.invalid/client.xml","sha1":"a".repeat(40)}}}});
    assert!(
        log_config(Path::new("."), &json)
            .unwrap()
            .path
            .ends_with("assets/log_configs/client.xml")
    );
    json["logging"]["client"]["file"]["id"] = "../other.xml".into();
    assert!(log_config(Path::new("."), &json).is_none());
}

fn check_assets(
    game_dir: &Path,
    descriptor: &Value,
    checked: &mut HashSet<String>,
    missing: &mut Vec<String>,
) -> Result<(), LauncherError> {
    let Some(id) = asset_index_id(descriptor)? else {
        return Ok(());
    };
    let assets = game_dir.join("assets");
    let path = assets.join("indexes").join(format!("{id}.json"));
    let Some(index) = fs::read(&path)
        .ok()
        .and_then(|bytes| parse_asset_index(&bytes, descriptor))
    else {
        missing.push(format!("资源索引缺失或损坏: {}", path.display()));
        return Ok(());
    };
    let objects_dir = assets.join("objects");
    for (hash, size) in index {
        if !checked.insert(hash.clone()) {
            continue;
        }
        let path = objects_dir.join(&hash[..2]).join(&hash);
        if !file_utils::verify_file(&path, Some(&hash), size)? {
            missing.push(format!("资源缺失或损坏: {}", path.display()));
        }
    }
    Ok(())
}

use crate::services::launcher::java::{self, JavaArch};
pub fn validate_version_files_sync(
    version_id: String,
    java_path: Option<String>,
) -> Result<Vec<String>, LauncherError> {
    let config = load_config()?;
    let arch = java::preflight_arch(&config, &version_id, java_path.as_deref())?;
    let result = validate_for_arch(&java::resolve_game_dir(&config.game_dir), &version_id, arch);
    file_utils::flush_verify_cache();
    result
}

#[cfg(test)]
pub(crate) fn validate_files(
    game_dir: &Path,
    version_id: &str,
) -> Result<Vec<String>, LauncherError> {
    validate_for_arch(game_dir, version_id, JavaArch::Unknown)
}
pub(crate) fn validate_for_arch(
    game_dir: &Path,
    version_id: &str,
    arch: JavaArch,
) -> Result<Vec<String>, LauncherError> {
    let versions = game_dir.join("versions");
    let mut missing = Vec::new();
    let mut chain = Vec::new();
    let mut visited = HashSet::new();
    let mut id = version_id.to_owned();
    loop {
        if !visited.insert(id.clone()) {
            return Err(LauncherError::Custom(format!("版本继承链存在循环: {id}")));
        }
        let path = file_utils::version_dir(&versions, &id)?.join(format!("{id}.json"));
        if !path.is_file() {
            missing.push(format!("版本 JSON 文件不存在: {}", path.display()));
            break;
        }
        let json: Value = serde_json::from_slice(&fs::read(path)?)?;
        let parent = json["inheritsFrom"].as_str().map(str::to_owned);
        chain.push(json);
        let Some(parent) = parent else { break };
        id = parent;
    }

    if let Some(version) = chain.first() {
        let jar = find_jar_version(version, game_dir)?;
        let path = file_utils::version_dir(&versions, &jar)?.join(format!("{jar}.jar"));
        // 子版本的客户端通常来自父版本，不能拿子版本的下载信息去校验父 JAR。
        let client = chain
            .iter()
            .find(|v| v["id"].as_str() == Some(&jar))
            .map(|v| &v["downloads"]["client"])
            .unwrap_or(&Value::Null);
        if !file_utils::verify_file(
            &path,
            client["sha1"].as_str(),
            client["size"].as_u64().unwrap_or(0),
        )? {
            missing.push(format!("主游戏 JAR 缺失或损坏: {}", path.display()));
        }
    }

    let mut assets = HashSet::new();
    let mut libraries = HashSet::new();
    let library_dir = game_dir.join("libraries");
    for version in &chain {
        check_assets(game_dir, &version["assetIndex"], &mut assets, &mut missing)?;
    }
    if !chain.is_empty() {
        let merged =
            crate::services::launcher::version_json::load_for_java(game_dir, version_id, arch)?;
        if let Some(job) = log_config(game_dir, &merged)
            && job.path.exists()
            && !file_utils::verify_file(&job.path, job.hash.as_deref(), job.size)?
        {
            missing.push(format!("日志配置损坏: {}", job.path.display()));
        }
        missing.extend(
            crate::services::loaders::artifacts::check_profile(game_dir, &merged)
                .into_iter()
                .map(|file| format!("加载器文件缺失或损坏: {file}")),
        );
        for file in resolve_library_files(&merged) {
            if !file_utils::is_safe_relative_path(&file.relative_path)
                || !libraries.insert(file.relative_path.clone())
            {
                continue;
            }
            let path = library_dir.join(file.relative_path);
            if !file_utils::verify_file(&path, file.sha1.as_deref(), file.size)? {
                missing.push(format!("库文件缺失或损坏: {}", path.display()));
            }
        }
    }
    Ok(missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn checks_declared_index_only_and_rejects_corrupt_data() {
        let dir = tempfile::tempdir().unwrap();
        let mut missing = Vec::new();
        let mut checked = HashSet::new();
        check_assets(dir.path(), &Value::Null, &mut checked, &mut missing).unwrap();
        assert!(missing.is_empty());
        let descriptor = json!({"id":"17"});
        check_assets(dir.path(), &descriptor, &mut checked, &mut missing).unwrap();
        assert_eq!(missing.len(), 1);
        let index = br#"{"objects":{}}"#;
        assert!(parse_asset_index(index, &descriptor).is_some());
        assert!(parse_asset_index(index, &json!({"sha1":"bad"})).is_none());
        assert!(parse_asset_index(index, &json!({"size":1})).is_none());
        assert!(parse_asset_index(b"{}", &descriptor).is_none());
        assert!(parse_asset_index(br#"{"objects":{"sound":{"hash":"x"}}}"#, &descriptor).is_none());
    }

    #[test]
    fn local_modpack_changes_are_not_missing_game_files() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("versions/Pack");
        let mods = pack.join("mods");
        fs::create_dir_all(&mods).unwrap();
        fs::write(pack.join("Pack.json"), r#"{"id":"Pack"}"#).unwrap();
        fs::write(pack.join("Pack.jar"), file_utils::test_jar_bytes()).unwrap();
        fs::write(
            pack.join("instance.json"),
            r#"{"type":"modpack","source":"modrinth","modpack_version":"1.0"}"#,
        )
        .unwrap();
        fs::write(
            pack.join("modrinth.index.json"),
            r#"{"files":[{"path":"mods/removed.jar"},{"path":"mods/disabled.jar"}]}"#,
        )
        .unwrap();
        fs::write(mods.join("extra.jar"), b"added locally").unwrap();
        fs::write(mods.join("disabled.jar.disabled"), b"disabled locally").unwrap();
        fs::write(pack.join("options.txt"), b"custom").unwrap();
        assert!(validate_files(dir.path(), "Pack").unwrap().is_empty());
        assert!(!mods.join("removed.jar").exists());
        assert!(!mods.join("disabled.jar").exists());
        assert_eq!(fs::read(mods.join("extra.jar")).unwrap(), b"added locally");
        assert_eq!(
            fs::read(mods.join("disabled.jar.disabled")).unwrap(),
            b"disabled locally"
        );
        assert_eq!(fs::read(pack.join("options.txt")).unwrap(), b"custom");
    }

    #[test]
    fn inherited_client_libraries_and_unique_assets_are_verified() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for sub in [
            "versions/child",
            "versions/base",
            "libraries",
            "assets/indexes",
        ] {
            fs::create_dir_all(root.join(sub)).unwrap();
        }
        let client = root.join("versions/base/base.jar");
        let library = root.join("libraries/lib.jar");
        let hash = file_utils::sha1_hex(b"data");
        fs::write(
            root.join("versions/child/child.json"),
            r#"{"id":"child","inheritsFrom":"base"}"#,
        )
        .unwrap();
        fs::write(
            root.join("versions/base/base.json"),
            json!({
                "id":"base","downloads":{"client":{"size":4,"sha1":hash}},
                "assetIndex":{"id":"17"},
                "libraries":[{"downloads":{"artifact":{"path":"lib.jar","size":4,"sha1":hash}}}]
            })
            .to_string(),
        )
        .unwrap();
        let object = json!({"hash":hash,"size":4});
        fs::write(
            root.join("assets/indexes/17.json"),
            json!({"objects":{"a":object,"b":object}}).to_string(),
        )
        .unwrap();
        fs::write(&client, b"").unwrap();
        fs::write(&library, b"oops").unwrap();
        let invalid = validate_files(root, "child").unwrap();
        assert_eq!(invalid.len(), 3);
        fs::write(&client, b"oops").unwrap();
        fs::write(&library, b"data").unwrap();
        let asset = root.join("assets/objects").join(&hash[..2]).join(&hash);
        fs::create_dir_all(asset.parent().unwrap()).unwrap();
        fs::write(&asset, b"oops").unwrap();
        assert_eq!(validate_files(root, "child").unwrap().len(), 2);
        fs::write(&client, b"data").unwrap();
        fs::write(&asset, b"data").unwrap();
        assert!(validate_files(root, "child").unwrap().is_empty());
    }
}

#[test]
fn launch_audit_neoforge_inventory() {
    let game = tempfile::tempdir().unwrap();
    let versions = game.path().join("versions");
    for (id, profile) in [
        (
            "26.4",
            serde_json::json!({"id":"26.4","mainClass":"net.minecraft.client.main.Main"}),
        ),
        (
            "Sky",
            serde_json::json!({"id":"Sky","inheritsFrom":"26.4","mainClass":"net.neoforged.fml.startup.Client","arguments":{"game":["--fml.neoForgeVersion","26.4.0.16-beta","--fml.mcVersion","26.4","--fml.neoFormVersion","1"]}}),
        ),
    ] {
        let v = versions.join(id);
        std::fs::create_dir_all(&v).unwrap();
        std::fs::write(v.join(format!("{id}.json")), profile.to_string()).unwrap();
    }
    std::fs::write(versions.join("26.4/26.4.jar"), b"client").unwrap();
    let missing = validate_files(game.path(), "Sky").unwrap();
    assert!(
        !missing.is_empty(),
        "没有 NeoForge 本体和补丁客户端也通过了预检"
    );
}
