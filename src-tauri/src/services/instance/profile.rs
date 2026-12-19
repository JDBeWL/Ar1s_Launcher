//! 版本配置修复。保存启动器创建的原始配置，避免把加载器或整合包重建成原版。
use crate::{LauncherError, utils::minecraft};
use minecraft::profile_fields_valid as valid_profile;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn profile_backup(dir: &Path) -> PathBuf {
    dir.join(".ar1s/version-profile.json")
}

/// 两个实例列表使用同一规则。旧版改名原版即使丢了 JSON，也能凭实例元数据和客户端进入修复。
pub(crate) fn visible_instance(dir: &Path, id: &str) -> bool {
    !super::installing(dir)
        && (dir.join(format!("{id}.json")).is_file()
            || profile_backup(dir).is_file()
            || (dir.join(format!("{id}.jar")).is_file()
                && super::scan::read_instance_metadata(dir).is_some()))
}

/// 扫描和依赖保护共用。损坏的子配置仍能从快照找回父版本，避免修复之前误删它。
/// 启动和预检必须读取实际配置，不能用这份回退结果替代校验。
pub(super) fn scan_profile(dir: &Path, id: &str) -> Result<Option<Value>, LauncherError> {
    let current = match fs::read(dir.join(format!("{id}.json"))) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if current.as_ref().is_some_and(valid_profile) {
        return Ok(current);
    }
    Ok(read_profile_backup(dir, id).ok().flatten().or(current))
}

/// 已管理实例即使仍是合法 JSON，也可能只剩 id、主类，或丢失加载器而悄悄启动原版。
/// 只核对安装时已有的关键结构，保留本地新增和调整过的参数。
pub(crate) fn profile_intact(dir: &Path, id: &str, json: &Value) -> bool {
    if !valid_profile(json) || json["id"] != id {
        return false;
    }
    let Ok(Some(original)) = read_profile_backup(dir, id) else {
        return true;
    };
    let preserved = |path: &str| {
        let Some(old) = original.pointer(path).filter(|v| !v.is_null()) else {
            return true;
        };
        let Some(current) = json.pointer(path).filter(|v| !v.is_null()) else {
            return false;
        };
        !old.as_array().is_some_and(|a| !a.is_empty())
            || current.as_array().is_some_and(|a| !a.is_empty())
    };
    [
        "/mainClass",
        "/inheritsFrom",
        "/jar",
        "/ar1sSharedCore",
        "/libraries",
        "/assetIndex",
        "/downloads/client/url",
        "/downloads/client/sha1",
        "/arguments/game",
        "/arguments/jvm",
        "/minecraftArguments",
        "/ar1sRuntime",
    ]
    .iter()
    .all(|path| preserved(path))
}

/// 旧版实例可能没有 instance.json。即使损坏的配置还能解析，也不能丢弃它的加载器。
pub(crate) fn custom_profile(json: &Value) -> bool {
    [
        "inheritsFrom",
        "jar",
        "ar1sSharedCore",
        "ar1sRuntime",
        "patches",
    ]
    .iter()
    .any(|key| !json[*key].is_null())
        || super::descriptor::parse_loader_from_libraries(json)
            .0
            .is_some()
        || super::descriptor::parse_fml_arguments(json).0.is_some()
}

pub(crate) fn save_profile_backup(dir: &Path, id: &str) -> Result<(), LauncherError> {
    let profile: Value = serde_json::from_slice(&fs::read(dir.join(format!("{id}.json")))?)?;
    if !valid_profile(&profile) || profile["id"] != id {
        return Err(LauncherError::Custom(format!("版本 {id} 配置无效")));
    }
    let path = profile_backup(dir);
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut stage = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut stage, &profile)?;
    stage.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// 同一实例可能已经改名。只改自身的 id 和自引用，不改父版本或共享核心。
pub(crate) fn read_profile_backup(dir: &Path, id: &str) -> Result<Option<Value>, LauncherError> {
    let path = profile_backup(dir);
    if !path.try_exists()? {
        return Ok(None);
    }
    let mut json: Value = serde_json::from_slice(&fs::read(path)?)?;
    if !valid_profile(&json) {
        return Err(LauncherError::Custom(
            "备份的版本配置已损坏，请重新安装实例".into(),
        ));
    }
    if json["jar"] == json["id"] && minecraft::shared_core(&json).is_none() {
        json["jar"] = Value::String(id.to_owned());
    }
    json["id"] = Value::String(id.to_owned());
    Ok(Some(json))
}

#[test]
fn restored_loader_keeps_its_core_after_rename() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let original = serde_json::json!({"id":"Sky","mainClass":"Loader","inheritsFrom":"1.21","jar":"1.21","ar1sSharedCore":"1.21"});
    fs::write(dir.join("Sky.json"), original.to_string()).unwrap();
    save_profile_backup(dir, "Sky").unwrap();
    fs::write(dir.join("Sky.json"), "{").unwrap();
    let restored = read_profile_backup(dir, "New").unwrap().unwrap();
    assert_eq!(restored["id"], "New");
    assert_eq!(restored["mainClass"], "Loader");
    assert_eq!(minecraft::shared_core(&restored), Some("1.21"));
}
