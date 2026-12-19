//! 启动器业务服务。
//!
//! 负责配置持久化、外部服务访问和实例生命周期管理，供 Tauri 命令层调用。

pub mod cf_modpack_format;
pub mod config;
pub mod curseforge;
pub mod diagnostics;
pub mod download;
pub mod file_verification;
pub mod http_client;
pub mod instance;
pub mod instance_logs;
pub mod instance_settings;
pub mod java;
pub mod java_runtime;
pub mod launcher;
pub mod loaders;
pub mod memory;
pub mod microsoft_auth;
pub mod mod_installer;
pub mod modpack_exporter;
pub mod modpack_format;
pub mod modpack_installer;
pub mod modrinth;
mod pack_install;
pub mod proxy;
pub mod resourcepack;
pub mod resourcepack_installer;
pub mod saves;
pub mod screenshots;
pub mod shaderpack;
pub mod shaderpack_installer;
pub mod wallpaper;
