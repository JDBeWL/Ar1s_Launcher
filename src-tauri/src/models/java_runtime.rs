//! 托管 Java 的安装状态与下载事件。
//!
//! `feature` 标识 Java 主版本，在线发行版本与本机探测结果分别返回。

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ManagedJavaState {
    NotInstalled,
    Installed,
    /// 目录已存在，但无法运行 Java 或探测到的主版本与目录不符。
    Broken,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaDownloadOption {
    pub feature: u32,
    pub release_name: String,
    pub package_name: String,
    pub size: u64,
    pub state: ManagedJavaState,
    pub installed_version: Option<String>,
    /// 托管目录中预期的可执行文件路径。损坏的安装也会提供此值。
    pub installed_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JavaDownloadPhase {
    Downloading,
    Extracting,
    Completed,
    Cancelled,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaDownloadProgress {
    pub feature: u32,
    pub phase: JavaDownloadPhase,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    /// 压缩包传输速率，单位为 KiB/s。
    pub speed: f64,
    /// 压缩包的下载百分比，校验及解压期间为 100。安装结果由 `phase` 表示。
    pub percent: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
