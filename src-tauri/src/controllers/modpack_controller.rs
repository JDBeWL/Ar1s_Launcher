//! 整合包命令。
//!
//! 提供 Modrinth 在线安装、两种本地包格式的预览与导入，以及实例导出和安装取消入口。

use crate::errors::LauncherError;
use crate::models::modpack::*;
use crate::services::curseforge::CfManualFile;
use crate::services::modpack_exporter;
use crate::services::modpack_installer::{self, LocalModpackPreview};

#[tauri::command]
pub async fn search_modrinth_modpacks(
    query: Option<String>,
    game_versions: Option<Vec<String>>,
    loaders: Option<Vec<String>>,
    categories: Option<Vec<String>>,
    limit: Option<u32>,
    offset: Option<u32>,
    sort_by: Option<String>,
) -> Result<ModrinthSearchResponse, LauncherError> {
    modpack_installer::get_installer()
        .search_modpacks(
            query,
            game_versions,
            loaders,
            categories,
            limit,
            offset,
            sort_by,
        )
        .await
}

#[tauri::command]
pub async fn get_modrinth_modpack_versions(
    project_id: String,
    game_versions: Option<Vec<String>>,
    loaders: Option<Vec<String>>,
) -> Result<Vec<ModrinthModpackVersion>, LauncherError> {
    modpack_installer::get_installer()
        .get_modpack_versions(&project_id, game_versions, loaders)
        .await
}

#[tauri::command]
pub async fn install_modrinth_modpack(
    operation_id: Option<String>,
    options: ModpackInstallOptions,
    window: tauri::Window,
) -> Result<(), LauncherError> {
    crate::services::download::batch::with_progress(
        &window,
        "pack",
        operation_id,
        modpack_installer::get_installer().install_modrinth_modpack(options, &window),
    )
    .await
}

/// 根据本地压缩包内的清单生成预览，支持 Modrinth 和 CurseForge 格式。
#[tauri::command]
pub async fn preview_local_modpack(
    file_path: String,
) -> Result<LocalModpackPreview, LauncherError> {
    modpack_installer::get_installer()
        .preview_local_modpack(file_path)
        .await
}

/// 导入成功后返回尚需手动下载的文件，前端据此决定是否进入补齐流程。
#[tauri::command]
pub async fn install_local_modpack(
    operation_id: Option<String>,
    options: LocalModpackInstallOptions,
    window: tauri::Window,
) -> Result<Vec<CfManualFile>, LauncherError> {
    crate::services::download::batch::with_progress(
        &window,
        "pack",
        operation_id,
        modpack_installer::get_installer().install_local_modpack(options, &window),
    )
    .await
}

#[tauri::command]
pub async fn export_modpack(
    instance_name: String,
    options: ModpackExportOptions,
) -> Result<ModpackExportResult, LauncherError> {
    modpack_exporter::export_modpack(instance_name, options).await
}

#[tauri::command]
pub fn cancel_modpack_install() -> Result<(), LauncherError> {
    modpack_installer::set_modpack_cancel_flag();
    Ok(())
}
