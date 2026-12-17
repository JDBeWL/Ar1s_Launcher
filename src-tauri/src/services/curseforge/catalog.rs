//! MCIM 的 CurseForge v1 索引。实例模组缺索引时备用，光影包使用独立分类。
use super::{CfFile, CfResource, CurseForgeService, http_client};
use crate::errors::LauncherError;
use crate::models::modpack::{ModrinthModpack, ModrinthModpackVersion, ModrinthSearchResponse};
use serde_json::Value;

const SEARCH: &str = "https://mod.mcimirror.top/curseforge/v1/mods/search";
const MODS: u64 = 6;
const SHADERS: u64 = 6552;

fn loader_id(loader: &str) -> Result<u8, LauncherError> {
    match loader {
        "forge" => Ok(1),
        "fabric" => Ok(4),
        "quilt" => Ok(5),
        "neoforge" => Ok(6),
        _ => Err(LauncherError::Custom(format!("未知的模组加载器 {loader}"))),
    }
}

pub async fn search(
    version: &str,
    loader: Option<&str>,
    query: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
    sort: Option<String>,
) -> Result<ModrinthSearchResponse, LauncherError> {
    let class = if loader.is_some() { MODS } else { SHADERS };
    let text = query.as_deref().unwrap_or_default().trim();
    let order = match sort.as_deref() {
        Some("updated") => 3,
        Some("newest") => 11,
        Some("downloads") => 6,
        _ if text.is_empty() => 6,
        _ => 1,
    };
    let mut request = http_client::get_client()
        .get(SEARCH)
        .query(&[
            ("gameId", 432),
            ("classId", class),
            ("sortField", order),
            ("pageSize", limit.unwrap_or(20).clamp(1, 50) as u64),
            ("index", offset.unwrap_or_default() as u64),
        ])
        .query(&[("gameVersion", version), ("sortOrder", "desc")]);
    if let Some(loader) = loader {
        request = request.query(&[("modLoaderType", loader_id(loader)?)]);
    }
    if !text.is_empty() {
        request = request.query(&[("searchFilter", text)]);
    }
    let body: Value = request.send().await?.error_for_status()?.json().await?;
    parse_page(&body, version, loader)
}

fn parse_page(
    body: &Value,
    version: &str,
    loader: Option<&str>,
) -> Result<ModrinthSearchResponse, LauncherError> {
    let class = if loader.is_some() { MODS } else { SHADERS };
    let items = body["data"]
        .as_array()
        .ok_or_else(|| LauncherError::Custom("CurseForge 搜索响应缺少项目列表".into()))?;
    let hits: Vec<_> = items
        .iter()
        .filter(|hit| hit["classId"] == class && hit["gameId"] == 432)
        .filter_map(|hit| {
            Some(ModrinthModpack {
                // 文件接口接受数字 ID。不同分类可能重名，不能使用 slug 查光影包。
                slug: hit["id"].as_u64()?.to_string(),
                title: hit["name"].as_str()?.to_owned(),
                description: hit["summary"].as_str().unwrap_or_default().into(),
                icon_url: hit["logo"]["thumbnailUrl"].as_str().map(str::to_owned),
                author: hit["authors"][0]["name"]
                    .as_str()
                    .unwrap_or("CurseForge")
                    .into(),
                downloads: hit["downloadCount"].as_u64().unwrap_or_default(),
                date_created: hit["dateCreated"].as_str().unwrap_or_default().into(),
                date_modified: hit["dateModified"].as_str().unwrap_or_default().into(),
                latest_version: String::new(),
                game_versions: vec![version.into()],
                loaders: loader.into_iter().map(str::to_owned).collect(),
                categories: vec![],
            })
        })
        .collect();
    let total_hits = body["pagination"]["totalCount"]
        .as_u64()
        .unwrap_or(hits.len() as u64) as u32;
    Ok(ModrinthSearchResponse { hits, total_hits })
}

fn shader_file(files: &[CfFile], id: u64, version: &str) -> Option<ModrinthModpackVersion> {
    files
        .iter()
        .filter(|f| {
            f.project_id == id
                && f.game_versions.iter().any(|v| v == version)
                && f.file_name.to_ascii_lowercase().ends_with(".zip")
                && f.sha1.len() == 40
                && f.sha1.bytes().all(|b| b.is_ascii_hexdigit())
                && f.download_url
                    .starts_with("https://mediafilez.forgecdn.net/files/")
        })
        .max_by_key(|f| f.id)
        .map(CurseForgeService::file_to_modrinth_version)
}

pub async fn shader_version(
    project: &str,
    version: &str,
) -> Result<ModrinthModpackVersion, LauncherError> {
    let id = project
        .parse::<u64>()
        .map_err(|_| LauncherError::Custom("无效的 CurseForge 项目 ID".into()))?;
    let files = CurseForgeService::new()
        .get_files(CfResource::Mods, project, Some(version))
        .await?;
    shader_file(&files, id, version)
        .ok_or_else(|| LauncherError::Custom("该光影包没有适配当前版本的可下载 ZIP 文件".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn separate_classes_and_preserve_pagination() {
        let body = json!({"data":[{"id":12,"classId":6552,"gameId":432,"name":"Shader"},{"id":15,"classId":6,"gameId":432,"name":"Mod"}],"pagination":{"totalCount":37}});
        let page = parse_page(&body, "26.4", None).unwrap();
        assert_eq!(page.total_hits, 37);
        assert_eq!(page.hits.len(), 1);
        assert_eq!(page.hits[0].slug, "12");
        let mods = parse_page(&body, "26.3", Some("fabric")).unwrap();
        assert_eq!(mods.hits[0].slug, "15");
        assert_eq!(loader_id("fabric").unwrap(), 4);
        assert_eq!(loader_id("neoforge").unwrap(), 6);
        assert!(loader_id("iris").is_err());
    }

    #[test]
    fn shader_must_match_project_version_and_archive() {
        let mut file = CfFile {
            project_id: 42,
            game_versions: vec!["26.4".into()],
            file_name: "a.zip".into(),
            sha1: "a".repeat(40),
            download_url: "https://mediafilez.forgecdn.net/files/1/2/a.zip".into(),
            ..Default::default()
        };
        assert!(shader_file(std::slice::from_ref(&file), 42, "26.4").is_some());
        assert!(shader_file(std::slice::from_ref(&file), 42, "26.3").is_none());
        assert!(shader_file(std::slice::from_ref(&file), 43, "26.4").is_none());
        file.file_name = "mod.jar".into();
        assert!(shader_file(&[file], 42, "26.4").is_none());
    }

    #[tokio::test]
    #[ignore = "requires public CurseForge mirrors"]
    async fn live_cf_catalog() {
        for v in ["26.3", "26.4", "1.21.1"] {
            if v != "1.21.1" {
                let mods = search(v, Some("fabric"), Some("jei".into()), Some(5), None, None)
                    .await
                    .unwrap();
                assert!(mods.hits.iter().any(|m| m.slug == "238222"));
                let files = CurseForgeService::new()
                    .get_files(CfResource::Mods, "238222", Some(v))
                    .await
                    .unwrap();
                assert!(files.iter().any(|f| f.game_versions.iter().any(|t| t == v)
                    && f.game_versions.iter().any(|t| t == "Fabric")));
            }
            let shaders = search(v, None, Some("complementary".into()), Some(5), None, None)
                .await
                .unwrap();
            let hit = shaders.hits.iter().find(|m| m.slug == "627557").unwrap();
            shader_version(&hit.slug, v).await.unwrap();
        }
    }
}
