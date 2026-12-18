//! Mod 加载器 command 模块
//!
//! 四种加载器版本查询的 invoke 入口，Fabric/Quilt/NeoForge 收敛成统一的 LoaderVersionInfo

use crate::errors::LauncherError;
use crate::services::loaders::{
    fabric,
    forge::{self, ForgeVersion},
    neoforge, quilt,
};
use serde::Serialize;

/// 四种加载器统一成这一种结构返回
#[derive(Debug, Clone, Serialize)]
pub struct LoaderVersionInfo {
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stable: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AvailableLoaders {
    pub forge: Option<bool>,
    pub fabric: Option<bool>,
    pub quilt: Option<bool>,
    pub neoforge: Option<bool>,
}

#[tauri::command]
pub async fn get_forge_versions(
    minecraft_version: String,
) -> Result<Vec<ForgeVersion>, LauncherError> {
    forge::get_forge_versions(&minecraft_version).await
}

#[tauri::command]
pub async fn get_fabric_versions(
    minecraft_version: String,
) -> Result<Vec<LoaderVersionInfo>, LauncherError> {
    let versions = fabric::get_fabric_versions(&minecraft_version).await?;
    Ok(versions
        .into_iter()
        .map(|v| LoaderVersionInfo {
            version: v.version,
            stable: Some(v.stable),
        })
        .collect())
}

#[tauri::command]
pub async fn get_quilt_versions(
    minecraft_version: String,
) -> Result<Vec<LoaderVersionInfo>, LauncherError> {
    let versions = quilt::get_quilt_versions(&minecraft_version).await?;
    Ok(versions
        .into_iter()
        .map(|v| LoaderVersionInfo {
            version: v.version,
            stable: Some(v.stable),
        })
        .collect())
}

#[tauri::command]
pub async fn get_neoforge_versions(
    minecraft_version: String,
) -> Result<Vec<LoaderVersionInfo>, LauncherError> {
    let versions = neoforge::get_neoforge_versions(&minecraft_version).await?;
    Ok(versions
        .into_iter()
        .map(|v| LoaderVersionInfo {
            version: v.version,
            stable: Some(v.stable),
        })
        .collect())
}

#[tauri::command]
pub async fn get_available_loaders(
    minecraft_version: String,
) -> Result<AvailableLoaders, LauncherError> {
    let (forge_result, fabric_result, quilt_result, neoforge_result) = tokio::join!(
        forge::get_forge_versions(&minecraft_version),
        fabric::get_fabric_versions(&minecraft_version),
        quilt::get_quilt_versions(&minecraft_version),
        neoforge::get_neoforge_versions(&minecraft_version),
    );

    Ok(AvailableLoaders {
        forge: availability(forge_result),
        fabric: availability(fabric_result),
        quilt: availability(quilt_result),
        neoforge: availability(neoforge_result),
    })
}

// 只有成功返回的空列表才能表示没有可用版本。其他加载器查询成功时仍可安装。
fn availability<T>(versions: Result<Vec<T>, LauncherError>) -> Option<bool> {
    versions.ok().map(|list| !list.is_empty())
}

#[test]
fn failed_query_is_not_unsupported() {
    assert_eq!(availability(Ok(vec![1])), Some(true));
    assert_eq!(availability::<i32>(Ok(vec![])), Some(false));
    assert_eq!(
        availability::<i32>(Err(LauncherError::Custom("offline".into()))),
        None
    );
}
