//! 版本目录识别与版本号比较

use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub(crate) fn snapshot_version_dirs(versions_dir: &Path) -> std::io::Result<HashSet<String>> {
    fs::read_dir(versions_dir)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect()
}

/// 官方安装器可能使用与标准名称不同的版本目录，写入前也要检查实际的 profile id。
pub(crate) fn installer_profile_id(installer: &Path) -> Option<String> {
    let mut archive = zip::ZipArchive::new(fs::File::open(installer).ok()?).ok()?;
    for name in ["version.json", "install_profile.json"] {
        if let Ok(entry) = archive.by_name(name)
            && let Ok(json) = serde_json::from_reader::<_, Value>(entry)
            && let Some(id) = json["id"]
                .as_str()
                .or_else(|| json["versionInfo"]["id"].as_str())
                .or_else(|| json["version"].as_str())
        {
            return Some(id.to_owned());
        }
    }
    None
}

/// 先认预期 id，再认“安装后新出现的、以本版本为父的 Forge 目录”
pub(crate) fn find_installed_loader_dir(
    versions_dir: &Path,
    before: &HashSet<String>,
    expected_id: &str,
    mc_version: &str,
) -> Option<String> {
    let expected_json = versions_dir
        .join(expected_id)
        .join(format!("{}.json", expected_id));
    if !before.contains(expected_id) && expected_json.is_file() {
        return Some(expected_id.to_string());
    }

    let entries = fs::read_dir(versions_dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if before.contains(&name) {
            continue;
        }

        let Ok(content) = fs::read_to_string(entry.path().join(format!("{}.json", name))) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&content) else {
            continue;
        };

        let same_base = json["inheritsFrom"].as_str() == Some(mc_version)
            || json["id"]
                .as_str()
                .is_some_and(|id| id.starts_with(mc_version));
        let is_forge = json["libraries"].as_array().is_some_and(|libs| {
            libs.iter().any(|lib| {
                lib["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with("net.minecraftforge"))
            })
        });

        if same_base && is_forge {
            return Some(name);
        }
    }

    None
}

pub(crate) fn is_new_forge(mc_version: &str) -> bool {
    crate::utils::minecraft::parse_mc_version(mc_version)
        .is_some_and(|(major, minor)| major > 1 || (major == 1 && minor >= 13))
}

/// 安装器写入 versions 目录的 id，后续目录重命名依赖它
pub(crate) fn get_forge_version_id(mc_version: &str, forge_version: &str) -> String {
    format!("{}-forge-{}", mc_version, forge_version)
}

pub(crate) fn compare_forge_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| -> Vec<u32> { s.split('.').filter_map(|p| p.parse().ok()).collect() };

    let a_parts = parse(a);
    let b_parts = parse(b);

    for i in 0..std::cmp::max(a_parts.len(), b_parts.len()) {
        let a_num = a_parts.get(i).unwrap_or(&0);
        let b_num = b_parts.get(i).unwrap_or(&0);
        match a_num.cmp(b_num) {
            std::cmp::Ordering::Equal => continue,
            ord => return ord,
        }
    }
    std::cmp::Ordering::Equal
}
