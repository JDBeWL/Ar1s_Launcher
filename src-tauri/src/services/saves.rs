//! 存档扫描、备份、恢复与导入
//!
//! 存档目录随版本隔离设置变化，备份始终保存在实例内的 `.ar1s/save-backups`。
//! 写入或替换世界前需独占对应的存档目录。

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::TimeZone;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::errors::LauncherError;
use crate::models::{SaveBackupInfo, SaveBackupKind, SaveImportSummary, SaveInfo};
use crate::services::launcher::isolation;
use crate::services::{config, instance};
use crate::utils::file_utils;

pub(crate) const BACKUP_MANIFEST: &str = "ar1s-backup.json";
const MAX_ICON_BYTES: u64 = 512 * 1024;
pub(crate) const MAX_EXTRACT_BYTES: u64 = 16 * 1024 * 1024 * 1024;

struct SaveContext {
    isolated: bool,
    game_dir: PathBuf,
    saves_dir: PathBuf,
    backups_dir: PathBuf,
    instance_dir: PathBuf,
}

fn save_context(instance_name: &str) -> Result<SaveContext, LauncherError> {
    context_for(instance_name, config::load_config()?.as_ref())
}

fn context_for(
    instance_name: &str,
    config: &crate::models::GameConfig,
) -> Result<SaveContext, LauncherError> {
    let game_dir = PathBuf::from(&config.game_dir);
    let instance_dir = file_utils::instance_dir(&game_dir.join("versions"), instance_name)?;
    let saves_dir = isolation::content_root(config, &game_dir, instance_name).join("saves");
    let backups_dir = instance_dir.join(".ar1s").join("save-backups");
    Ok(SaveContext {
        isolated: config.version_isolation,
        game_dir,
        saves_dir,
        backups_dir,
        instance_dir,
    })
}

pub(crate) fn is_safe_world_name(name: &str) -> bool {
    if name.is_empty() || name.contains(['\0', '/', '\\']) {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

pub fn list_saves(instance_name: &str) -> Result<Vec<SaveInfo>, LauncherError> {
    let context = save_context(instance_name)?;
    list_saves_in(&context.saves_dir)
}

pub(crate) fn list_saves_in(saves_dir: &Path) -> Result<Vec<SaveInfo>, LauncherError> {
    if !saves_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut saves = Vec::new();
    for entry in fs::read_dir(saves_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let folder = entry.file_name().to_string_lossy().to_string();
        if !is_safe_world_name(&folder) {
            continue;
        }
        let world_dir = entry.path();
        let level_dat = world_dir.join("level.dat");
        if !level_dat.is_file() {
            continue;
        }

        let meta = read_level_meta(&level_dat);
        let last_played = meta.last_played.or_else(|| file_mtime_ms(&level_dat));
        let display_name = meta.name.unwrap_or_else(|| folder.clone());

        saves.push(SaveInfo {
            folder,
            display_name,
            last_played,
            size: dir_size(&world_dir).unwrap_or(0),
            icon_data_url: read_icon(&world_dir.join("icon.png")),
        });
    }

    saves.sort_by(|a, b| {
        b.last_played
            .unwrap_or(0)
            .cmp(&a.last_played.unwrap_or(0))
            .then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
    });
    Ok(saves)
}

struct LevelMeta {
    name: Option<String>,
    last_played: Option<i64>,
}

fn read_level_meta(level_dat: &Path) -> LevelMeta {
    let result = (|| -> Option<LevelMeta> {
        let bytes = fs::read(level_dat).ok()?;
        let parsed = if bytes.starts_with(&[0x1f, 0x8b]) {
            let mut decoder = GzDecoder::new(bytes.as_slice());
            let mut decompressed = Vec::new();
            decoder.read_to_end(&mut decompressed).ok()?;
            fastnbt::from_bytes::<fastnbt::Value>(&decompressed).ok()?
        } else {
            fastnbt::from_bytes::<fastnbt::Value>(&bytes).ok()?
        };

        let fastnbt::Value::Compound(root) = parsed else {
            return None;
        };
        let data = match root.get("Data") {
            Some(fastnbt::Value::Compound(data)) => data,
            _ => &root,
        };

        let name = match data.get("LevelName") {
            Some(fastnbt::Value::String(value)) => Some(value.clone()),
            _ => None,
        };
        let last_played = match data.get("LastPlayed") {
            Some(fastnbt::Value::Long(value)) => Some(*value),
            _ => None,
        };
        Some(LevelMeta { name, last_played })
    })();

    result.unwrap_or(LevelMeta {
        name: None,
        last_played: None,
    })
}

fn file_mtime_ms(path: &Path) -> Option<i64> {
    fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_millis() as i64)
}

fn dir_size(dir: &Path) -> io::Result<u64> {
    let mut total = 0u64;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            total = total.saturating_add(dir_size(&entry.path())?);
        } else if file_type.is_file() {
            total = total.saturating_add(entry.metadata()?.len());
        }
    }
    Ok(total)
}

fn read_icon(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_ICON_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupManifest {
    #[serde(default)]
    isolated: Option<bool>,
    format: u32,
    folder: String,
    name: String,
    created_at: i64,
    kind: SaveBackupKind,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn clamp_retention(value: u32) -> u32 {
    value.clamp(
        crate::models::MIN_SAVE_BACKUP_RETENTION,
        crate::models::MAX_SAVE_BACKUP_RETENTION,
    )
}

fn validate_backup_file_name(file_name: &str) -> Result<(), LauncherError> {
    if file_name.is_empty()
        || !file_name.ends_with(".zip")
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains("..")
    {
        return Err(LauncherError::Custom("备份文件名无效".to_string()));
    }
    Ok(())
}

pub fn list_backups(
    instance_name: &str,
) -> Result<Vec<instance::Targeted<SaveBackupInfo>>, LauncherError> {
    let context = save_context(instance_name)?;
    let target = instance::directory_target(&context.instance_dir)?;
    Ok(list_backups_in(&context.backups_dir)?
        .into_iter()
        .map(|value| instance::Targeted {
            target: target.clone(),
            value,
        })
        .collect())
}

fn checked_context(instance_name: &str, target: &str) -> Result<SaveContext, LauncherError> {
    let context = context_for(instance_name, config::reload_config_from_disk()?.as_ref())?;
    instance::check_target(&instance::directory_target(&context.instance_dir)?, target)?;
    Ok(context)
}

pub(crate) fn list_backups_in(backups_dir: &Path) -> Result<Vec<SaveBackupInfo>, LauncherError> {
    if !backups_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut backups = Vec::new();
    for world_entry in fs::read_dir(backups_dir)? {
        let world_entry = world_entry?;
        if !world_entry.file_type()?.is_dir() {
            continue;
        }
        let world = world_entry.file_name().to_string_lossy().to_string();
        if !is_safe_world_name(&world) {
            continue;
        }

        for file_entry in fs::read_dir(world_entry.path())? {
            let file_entry = file_entry?;
            if !file_entry.file_type()?.is_file() {
                continue;
            }
            let file_name = file_entry.file_name().to_string_lossy().to_string();
            if validate_backup_file_name(&file_name).is_err() {
                continue;
            }
            let Some(manifest) = read_backup_manifest(&file_entry.path()) else {
                log::warn!(
                    "跳过无法读取 manifest 的备份: {}",
                    file_entry.path().display()
                );
                continue;
            };
            if manifest.format != 1 {
                log::warn!(
                    "跳过不受支持的备份格式 {}: {}",
                    manifest.format,
                    file_entry.path().display()
                );
                continue;
            }
            backups.push(SaveBackupInfo {
                isolated: manifest.isolated,
                world: world.clone(),
                file_name,
                display_name: manifest.name,
                created_at: manifest.created_at,
                size: file_entry.metadata().map(|meta| meta.len()).unwrap_or(0),
                kind: manifest.kind,
            });
        }
    }

    backups.sort_by_key(|backup| std::cmp::Reverse(backup.created_at));
    Ok(backups)
}

pub async fn backup_save(
    instance_name: &str,
    world: &str,
) -> Result<SaveBackupInfo, LauncherError> {
    if !is_safe_world_name(world) {
        return Err(LauncherError::Custom("存档文件夹名无效".to_string()));
    }
    let context = save_context(instance_name)?;
    let retention = clamp_retention(config::load_config()?.save_backup_retention);

    let run_lock =
        instance::lock_content(&context.game_dir, instance_name, &context.saves_dir).await?;

    let world = world.to_string();
    tokio::task::spawn_blocking(move || {
        let _run = run_lock;
        create_backup_at(
            &context.saves_dir,
            &context.backups_dir,
            &world,
            SaveBackupKind::Manual,
            now_ms(),
            retention,
        )
    })
    .await
    .map_err(|error| LauncherError::Custom(format!("备份任务异常终止: {}", error)))?
}

pub(crate) fn create_backup_at(
    saves_dir: &Path,
    backups_dir: &Path,
    world: &str,
    kind: SaveBackupKind,
    now_ms: i64,
    retention: u32,
) -> Result<SaveBackupInfo, LauncherError> {
    let backup = write_backup_at(saves_dir, backups_dir, world, kind, now_ms)?;
    prune_auto_backups(&backups_dir.join(world), retention, &backup.file_name)?;
    Ok(backup)
}

// 备份位于实例的 .ar1s/save-backups 下，共享世界位于游戏根目录。
fn backup_isolated(saves: &Path, backups: &Path) -> bool {
    backups.parent().and_then(Path::parent) == saves.parent()
}
fn write_backup_at(
    saves_dir: &Path,
    backups_dir: &Path,
    world: &str,
    kind: SaveBackupKind,
    now_ms: i64,
) -> Result<SaveBackupInfo, LauncherError> {
    if !is_safe_world_name(world) {
        return Err(LauncherError::Custom("存档文件夹名无效".to_string()));
    }
    let world_dir = saves_dir.join(world);
    let level_dat = world_dir.join("level.dat");
    if !level_dat.is_file() {
        return Err(LauncherError::Custom(format!(
            "存档 '{}' 不存在或缺少 level.dat",
            world
        )));
    }

    let display_name = read_level_meta(&level_dat)
        .name
        .unwrap_or_else(|| world.to_string());
    let world_backups = backups_dir.join(world);
    fs::create_dir_all(&world_backups)?;

    let created = chrono::Local
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(chrono::Local::now);
    let base = format!(
        "{}-{:03}-{}",
        created.format("%Y%m%d-%H%M%S"),
        now_ms.rem_euclid(1000),
        kind.as_str()
    );
    let mut file_name = format!("{}.zip", base);
    let mut counter = 1;
    while world_backups.join(&file_name).exists() {
        file_name = format!("{}-{}.zip", base, counter);
        counter += 1;
    }
    let final_path = world_backups.join(&file_name);
    let temp_path = world_backups.join(format!(".tmp-{}.zip", file_utils::unique_suffix()));

    let isolated = Some(backup_isolated(saves_dir, backups_dir));
    let manifest = BackupManifest {
        isolated,
        format: 1,
        folder: world.to_string(),
        name: display_name.clone(),
        created_at: now_ms,
        kind,
    };

    let result = write_backup_zip(&world_dir, &temp_path, &manifest)
        .and_then(|_| fs::rename(&temp_path, &final_path).map_err(LauncherError::Io));
    if let Err(error) = result {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }

    let size = fs::metadata(&final_path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    Ok(SaveBackupInfo {
        isolated,
        world: world.to_string(),
        file_name,
        display_name,
        created_at: now_ms,
        size,
        kind,
    })
}

fn valid_world_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(':')
        && !path.split('/').any(|part| part == "..")
}
fn write_backup_zip(
    world_dir: &Path,
    zip_path: &Path,
    manifest: &BackupManifest,
) -> Result<(), LauncherError> {
    let file = File::create(zip_path)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    zip.start_file(BACKUP_MANIFEST, options)?;
    zip.write_all(serde_json::to_string_pretty(manifest)?.as_bytes())?;
    let mut remaining = MAX_EXTRACT_BYTES;
    append_dir_to_zip(&mut zip, world_dir, world_dir, options, &mut remaining)?;
    zip.finish()?.sync_all()?;
    Ok(())
}

fn append_dir_to_zip(
    zip: &mut ZipWriter<File>,
    root: &Path,
    current: &Path,
    options: SimpleFileOptions,
    remaining: &mut u64,
) -> Result<(), LauncherError> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map_err(|error| LauncherError::Custom(format!("计算备份相对路径失败: {}", error)))?
            .to_string_lossy()
            .replace('\\', "/");
        if !valid_world_path(&relative) {
            return Err(LauncherError::Custom(format!(
                "无法完整备份存档路径: {relative}"
            )));
        }

        if file_type.is_dir() {
            append_dir_to_zip(zip, root, &path, options, remaining)?;
        } else if file_type.is_file() {
            zip.start_file(relative, options)?;
            let input = io::BufReader::with_capacity(1024 * 1024, File::open(&path)?);
            let copied = io::copy(&mut input.take(*remaining + 1), zip)?;
            *remaining = remaining.checked_sub(copied).ok_or_else(|| {
                LauncherError::Custom("存档超过可恢复的 16 GiB 上限，未替换原存档或轮换备份".into())
            })?;
        }
    }
    Ok(())
}

fn read_backup_manifest(path: &Path) -> Option<BackupManifest> {
    let file = File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let mut entry = archive.by_name(BACKUP_MANIFEST).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

/// 仅轮换同一世界、相同隔离来源和相同类型的非手动备份，保留本次新建的快照。
fn prune_auto_backups(
    world_backups: &Path,
    retention: u32,
    protected: &str,
) -> Result<(), LauncherError> {
    let retention = clamp_retention(retention) as usize;
    let mut automatic = Vec::new();

    let Some(current) = read_backup_manifest(&world_backups.join(protected)) else {
        return Ok(());
    };
    if current.isolated.is_none() || current.kind == SaveBackupKind::Manual {
        return Ok(());
    }
    for entry in fs::read_dir(world_backups)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().to_string();
        if validate_backup_file_name(&file_name).is_err() {
            continue;
        }
        let Some(manifest) = read_backup_manifest(&entry.path()) else {
            continue;
        };
        if manifest.isolated == current.isolated && manifest.kind == current.kind {
            automatic.push((file_name == protected, manifest.created_at, entry.path()));
        }
    }

    // 设备时间可能回拨，优先保护刚创建的备份，再按时间排序。
    automatic.sort_by_key(|entry| std::cmp::Reverse((entry.0, entry.1)));
    for (_, _, path) in automatic.into_iter().skip(retention) {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

pub async fn delete_backup(
    instance_name: &str,
    world: &str,
    file_name: &str,
    target: &str,
) -> Result<(), LauncherError> {
    if !is_safe_world_name(world) {
        return Err(LauncherError::Custom("存档文件夹名无效".to_string()));
    }
    validate_backup_file_name(file_name)?;
    let context = checked_context(instance_name, target)?;
    let _run = instance::acquire_run_lock(&context.game_dir, instance_name).await?;
    // 备份放在实例目录内。等恢复和自动备份退出后，再核对用户确认过的目录。
    instance::check_target(&instance::directory_target(&context.instance_dir)?, target)?;
    instance::ensure_installed(&context.instance_dir)?;
    let path = context.backups_dir.join(world).join(file_name);
    if !path.is_file() {
        return Err(LauncherError::Custom(format!(
            "备份文件不存在: {}",
            file_name
        )));
    }
    fs::remove_file(path)?;
    Ok(())
}

/// 切换隔离设置会改变恢复目标。允许跨目录恢复也不能跳过对用户已确认目标的核对。
fn restore_allowed(
    source: Option<bool>,
    current: bool,
    expected: bool,
    allow_transfer: bool,
) -> bool {
    current == expected && (source == Some(current) || allow_transfer)
}

#[test]
fn restore_requires_matching_destination_and_explicit_transfer() {
    assert!(restore_allowed(Some(true), true, true, false));
    for source in [None, Some(false)] {
        assert!(!restore_allowed(source, true, true, false));
        assert!(restore_allowed(source, true, true, true));
        assert!(!restore_allowed(source, false, true, true));
    }
}

/// 将指定备份恢复到同名世界。来源未知或与当前隔离模式不同时需要 `allow_transfer`。
///
/// 先在临时目录解压并检查 `level.dat`。替换前为完整的旧世界创建快照，
/// 缺少 `level.dat` 的旧目录则单独保留，供用户手动恢复。
///
/// # Errors
///
/// 目标隔离模式与 `expected_isolation` 不符、备份无效或存档被占用时拒绝恢复。
/// 新目录替换失败时尝试还原旧目录，若还原也失败，错误信息包含保留路径。
pub async fn restore_backup(
    expected_isolation: bool,
    allow_transfer: bool,
    instance_name: &str,
    world: &str,
    file_name: &str,
    target: &str,
) -> Result<(), LauncherError> {
    if !is_safe_world_name(world) {
        return Err(LauncherError::Custom("存档文件夹名无效".to_string()));
    }
    validate_backup_file_name(file_name)?;

    let context = checked_context(instance_name, target)?;
    let backup_path = context.backups_dir.join(world).join(file_name);
    let manifest = read_backup_manifest(&backup_path)
        .ok_or_else(|| LauncherError::Custom("备份文件损坏或缺少 manifest".to_string()))?;
    if !restore_allowed(
        manifest.isolated,
        context.isolated,
        expected_isolation,
        allow_transfer,
    ) {
        return Err(LauncherError::Custom(
            "存档来源或隔离设置已改变，请刷新后重新确认".into(),
        ));
    }
    if manifest.format != 1 {
        return Err(LauncherError::Custom(format!(
            "不支持的备份格式: {}",
            manifest.format
        )));
    }
    if manifest.folder != world {
        return Err(LauncherError::Custom("备份与目标存档不匹配".to_string()));
    }

    let retention = clamp_retention(config::load_config()?.save_backup_retention);
    let run_lock =
        instance::lock_content(&context.game_dir, instance_name, &context.saves_dir).await?;

    let current = checked_context(instance_name, target)?;
    if current.saves_dir != context.saves_dir {
        return Err(LauncherError::Custom("存档目录已改变，请刷新后重试".into()));
    }
    tokio::task::spawn_blocking(move || {
        let _run = run_lock;
        restore_world(
            &context.saves_dir,
            &context.backups_dir,
            &manifest.folder,
            &backup_path,
            retention,
        )
    })
    .await
    .map_err(|error| LauncherError::Custom(format!("恢复任务异常终止: {}", error)))?
}

fn restore_world(
    saves_dir: &Path,
    backups_dir: &Path,
    world: &str,
    backup_path: &Path,
    retention: u32,
) -> Result<(), LauncherError> {
    // 先验证备份内容，避免无效的恢复请求产生额外快照或改变原存档。
    fs::create_dir_all(saves_dir)?;
    let temp = tempfile::Builder::new()
        .prefix(".restore-")
        .tempdir_in(saves_dir)?;
    extract_world_zip(backup_path, temp.path())?;
    if !temp.path().join("level.dat").is_file() {
        return Err(LauncherError::Custom(
            "备份内容缺少 level.dat，已中止恢复".into(),
        ));
    }

    let target = saves_dir.join(world);
    let old = saves_dir.join(format!(".old-{}", file_utils::unique_suffix()));
    let had_old = target.try_exists()?;
    let snapshot = if had_old && !target.join("level.dat").try_exists()? {
        // 不完整的世界无法正常打包，保留原目录供手动找回。
        fs::rename(&target, &old)?;
        None
    } else if had_old {
        let snapshot = write_backup_at(
            saves_dir,
            backups_dir,
            world,
            SaveBackupKind::PreRestore,
            now_ms(),
        )?;
        fs::rename(&target, &old)?;
        Some(snapshot)
    } else {
        None
    };
    if let Err(error) = fs::rename(temp.path(), &target) {
        if had_old {
            fs::rename(&old, &target).map_err(|rollback| {
                LauncherError::Custom(format!(
                    "恢复失败: {error}，原存档保留在 {}，回滚失败: {rollback}",
                    old.display()
                ))
            })?;
        }
        return Err(error.into());
    }
    if had_old && snapshot.is_none() {
        log::warn!("损坏的存档已保留在 {}", old.display());
    }
    if let Some(snapshot) = snapshot {
        let _ = fs::remove_dir_all(&old);
        if let Err(error) =
            prune_auto_backups(&backups_dir.join(world), retention, &snapshot.file_name)
        {
            log::warn!("恢复完成，清理旧备份失败: {error}");
        }
    }
    Ok(())
}

pub(crate) fn extract_world_zip(zip_path: &Path, target_dir: &Path) -> Result<(), LauncherError> {
    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut declared_total = 0u64;

    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        if entry.name()?.as_ref() == BACKUP_MANIFEST {
            continue;
        }
        let Some(relative) = entry.enclosed_name() else {
            return Err(LauncherError::Custom("备份包含不安全的路径".to_string()));
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        if relative.is_empty() {
            continue;
        }
        if !valid_world_path(&relative) {
            return Err(LauncherError::Custom(format!(
                "备份包含不安全的路径: {}",
                relative
            )));
        }
        declared_total = declared_total.saturating_add(entry.size());
        if declared_total > MAX_EXTRACT_BYTES {
            return Err(LauncherError::Custom(
                "备份解压后体积超过上限，已中止".to_string(),
            ));
        }
    }

    drop(archive);
    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)?;
    fs::create_dir_all(target_dir)?;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        if entry.name()?.as_ref() == BACKUP_MANIFEST {
            continue;
        }
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        if relative.is_empty() || !valid_world_path(&relative) {
            continue;
        }
        let out_path = target_dir.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output = File::create(&out_path)?;
        io::copy(&mut entry, &mut output)?;
    }
    Ok(())
}

/// 批量导入世界目录或 ZIP，重名时分配新目录名。
/// 返回已导入的目录名和跳过的源路径，个别来源失败不会撤销其他已成功的导入。
pub async fn import_saves(
    instance_name: &str,
    source_paths: &[String],
) -> Result<SaveImportSummary, LauncherError> {
    let context = save_context(instance_name)?;
    let run_lock =
        instance::lock_content(&context.game_dir, instance_name, &context.saves_dir).await?;

    let sources = source_paths.to_vec();
    tokio::task::spawn_blocking(move || {
        let _run = run_lock;
        fs::create_dir_all(&context.saves_dir)?;
        let mut summary = SaveImportSummary {
            imported: Vec::new(),
            skipped: Vec::new(),
        };

        for source in sources {
            let source_path = PathBuf::from(&source);
            if source_path == context.saves_dir {
                summary.skipped.push(source.clone());
                continue;
            }
            if source_path.is_dir() {
                let worlds = discover_world_dirs(&source_path);
                if worlds.is_empty() {
                    summary.skipped.push(source.clone());
                    continue;
                }
                for world in worlds {
                    match copy_world_dir(&world, &context.saves_dir) {
                        Ok(name) => summary.imported.push(name),
                        Err(error) => {
                            log::warn!("导入存档 {} 失败: {}", world.display(), error);
                            summary.skipped.push(world.to_string_lossy().to_string());
                        }
                    }
                }
            } else if source_path.is_file()
                && source_path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
            {
                match import_world_zip(&source_path, &context.saves_dir) {
                    Ok(name) => summary.imported.push(name),
                    Err(error) => {
                        log::warn!("导入存档 zip {} 失败: {}", source, error);
                        summary.skipped.push(source.clone());
                    }
                }
            } else {
                summary.skipped.push(source.clone());
            }
        }

        Ok(summary)
    })
    .await
    .map_err(|error| LauncherError::Custom(format!("导入任务异常终止: {}", error)))?
}

fn discover_world_dirs(root: &Path) -> Vec<PathBuf> {
    if root.join("level.dat").is_file() {
        return vec![root.to_path_buf()];
    }
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|file_type| file_type.is_dir()))
        .map(|entry| entry.path())
        .filter(|path| path.join("level.dat").is_file())
        .collect()
}

fn copy_world_dir(source: &Path, saves_dir: &Path) -> Result<String, LauncherError> {
    let base = source
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "world".to_string());
    let target = unique_world_target(saves_dir, &base);

    if let Err(error) = file_utils::copy_dir_all(source, &target) {
        let _ = fs::remove_dir_all(&target);
        return Err(LauncherError::Io(error));
    }
    Ok(target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "world".to_string()))
}

fn import_world_zip(source: &Path, saves_dir: &Path) -> Result<String, LauncherError> {
    let file = File::open(source)?;
    let mut archive = ZipArchive::new(file)?;

    let mut declared_total = 0u64;
    let mut roots = BTreeSet::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        let name = entry.name()?.replace('\\', "/");
        declared_total = declared_total.saturating_add(entry.size());
        if declared_total > MAX_EXTRACT_BYTES {
            return Err(LauncherError::Custom(
                "压缩包解压后体积超过上限，已中止".to_string(),
            ));
        }
        if name == "level.dat" {
            roots.insert(String::new());
            continue;
        }
        if let Some(prefix) = name.strip_suffix("/level.dat")
            && !prefix.is_empty()
            && !prefix.contains('/')
        {
            roots.insert(prefix.to_string());
        }
    }

    if roots.is_empty() {
        return Err(LauncherError::Custom(
            "压缩包里没有找到 level.dat".to_string(),
        ));
    }
    if roots.len() > 1 {
        return Err(LauncherError::Custom(
            "压缩包里包含多个存档，请分开导入".to_string(),
        ));
    }

    let prefix = roots.into_iter().next().unwrap_or_default();
    let base = if prefix.is_empty() {
        source
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "world".to_string())
    } else {
        prefix.clone()
    };
    let target = unique_world_target(saves_dir, &base);
    let temp = saves_dir.join(format!(".import-{}", file_utils::unique_suffix()));
    fs::create_dir_all(&temp)?;

    let result = (|| -> Result<(), LauncherError> {
        let file = File::open(source)?;
        let mut archive = ZipArchive::new(file)?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index)?;
            let name = entry.name()?.replace('\\', "/");
            if name == BACKUP_MANIFEST {
                continue;
            }
            let relative = if prefix.is_empty() {
                name.as_str()
            } else {
                match name.strip_prefix(&format!("{}/", prefix)) {
                    Some(rest) => rest,
                    None => continue,
                }
            };
            if relative.is_empty() {
                continue;
            }
            if !file_utils::is_safe_relative_path(relative) {
                return Err(LauncherError::Custom(format!(
                    "压缩包包含不安全的路径: {}",
                    relative
                )));
            }
            let out_path = temp.join(relative);
            if entry.is_dir() {
                fs::create_dir_all(&out_path)?;
                continue;
            }
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut output = File::create(&out_path)?;
            io::copy(&mut entry, &mut output)?;
        }
        if !temp.join("level.dat").is_file() {
            return Err(LauncherError::Custom(
                "压缩包内容缺少 level.dat".to_string(),
            ));
        }
        fs::rename(&temp, &target)?;
        Ok(())
    })();

    if let Err(error) = result {
        let _ = fs::remove_dir_all(&temp);
        return Err(error);
    }

    Ok(target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "world".to_string()))
}

fn unique_world_target(saves_dir: &Path, base: &str) -> PathBuf {
    let base = sanitize_world_folder(base);
    let mut candidate = base.clone();
    let mut counter = 1;
    while saves_dir.join(&candidate).exists() {
        candidate = format!("{}-{}", base, counter);
        counter += 1;
    }
    saves_dir.join(candidate)
}

fn sanitize_world_folder(name: &str) -> String {
    let mut sanitized: String = name
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                )
            {
                '_'
            } else {
                character
            }
        })
        .collect();
    sanitized = sanitized.trim().trim_matches('.').to_string();
    if sanitized.is_empty() {
        "world".to_string()
    } else {
        sanitized
    }
}

/// 启用自动备份时，在更新文件前备份当前存档。备份失败会返回错误以中止更新。
/// 相同批次的连续调用可复用最近一次成功的备份，前提是存档和备份目录均未变化。
pub(crate) async fn auto_backup_before_update(
    instance_name: &str,
    batch_id: Option<String>,
    mods_dir: &Path,
) -> Result<(), LauncherError> {
    // 更新流程已取得实例和内容目录的独占锁，备份与文件提交使用同一份目录快照。
    let config = config::reload_config_from_disk()?;
    let context = context_for(instance_name, &config)?;
    if context.saves_dir.parent() != mods_dir.parent() {
        return Err(LauncherError::localized(
            "target_changed",
            "更新目录已改变，请刷新后重试",
            vec![],
        ));
    }
    if !config.save_auto_backup {
        return Ok(());
    }
    let retention = clamp_retention(config.save_backup_retention);
    tokio::task::spawn_blocking(move || {
        backup_update_batch(&context, batch_id, now_ms(), retention)
    })
    .await
    .map_err(|error| LauncherError::Custom(format!("自动备份任务异常终止: {}", error)))?
}

#[derive(PartialEq)]
struct BackupBatch {
    id: String,
    saves: PathBuf,
    backups: PathBuf,
}

// 调用方已持有存档锁。只记住最近一次成功的批量备份，单独更新始终备份。
fn backup_update_batch(
    context: &SaveContext,
    batch_id: Option<String>,
    now: i64,
    retention: u32,
) -> Result<(), LauncherError> {
    static LAST_BATCH: std::sync::Mutex<Option<BackupBatch>> = std::sync::Mutex::new(None);
    let batch = batch_id.filter(|id| !id.is_empty()).map(|id| BackupBatch {
        id,
        saves: context.saves_dir.clone(),
        backups: context.backups_dir.clone(),
    });
    if batch.is_some() && *LAST_BATCH.lock().unwrap() == batch {
        return Ok(());
    }
    backup_worlds(&context.saves_dir, &context.backups_dir, now, retention)?;
    *LAST_BATCH.lock().unwrap() = batch;
    Ok(())
}

fn list_world_folders(saves_dir: &Path) -> Result<Vec<String>, LauncherError> {
    if !saves_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut worlds = Vec::new();
    for entry in fs::read_dir(saves_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let folder = entry.file_name().to_string_lossy().to_string();
        if is_safe_world_name(&folder) && entry.path().join("level.dat").is_file() {
            worlds.push(folder);
        }
    }
    Ok(worlds)
}

fn backup_worlds(
    saves: &Path,
    backups: &Path,
    now: i64,
    retention: u32,
) -> Result<(), LauncherError> {
    for world in list_world_folders(saves)? {
        create_backup_at(saves, backups, &world, SaveBackupKind::Auto, now, retention)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_enforces_restore_budget() {
        let dir = tempfile::tempdir().unwrap();
        let output = tempfile::NamedTempFile::new().unwrap();
        fs::write(dir.path().join("level.dat"), b"1234").unwrap();
        let mut zip = ZipWriter::new(output.reopen().unwrap());
        assert!(
            append_dir_to_zip(
                &mut zip,
                dir.path(),
                dir.path(),
                SimpleFileOptions::default(),
                &mut 3
            )
            .is_err()
        );
        assert!(!valid_world_path("a/../b"));
    }
    fn write_level_dat(path: &Path, name: &str, last_played: i64) {
        let mut nbt = Vec::new();
        nbt.push(10);
        nbt.extend_from_slice(&0u16.to_be_bytes());
        nbt.push(10);
        nbt.extend_from_slice(&4u16.to_be_bytes());
        nbt.extend_from_slice(b"Data");
        nbt.push(8);
        nbt.extend_from_slice(&9u16.to_be_bytes());
        nbt.extend_from_slice(b"LevelName");
        nbt.extend_from_slice(&(name.len() as u16).to_be_bytes());
        nbt.extend_from_slice(name.as_bytes());
        nbt.push(4);
        nbt.extend_from_slice(&10u16.to_be_bytes());
        nbt.extend_from_slice(b"LastPlayed");
        nbt.extend_from_slice(&last_played.to_be_bytes());
        nbt.push(0);
        nbt.push(0);

        let mut encoder = flate2::write::GzEncoder::new(
            File::create(path).unwrap(),
            flate2::Compression::default(),
        );
        encoder.write_all(&nbt).unwrap();
        encoder.finish().unwrap();
    }

    fn make_world(saves_dir: &Path, folder: &str, name: &str, last_played: i64, icon: bool) {
        let world = saves_dir.join(folder);
        fs::create_dir_all(world.join("region")).unwrap();
        write_level_dat(&world.join("level.dat"), name, last_played);
        fs::write(world.join("region/r.0.0.mca"), vec![0u8; 2048]).unwrap();
        if icon {
            fs::write(world.join("icon.png"), b"PNG").unwrap();
        }
    }

    #[test]
    fn lists_only_valid_worlds_and_sorts_by_last_played() {
        let dir = tempfile::TempDir::new().unwrap();
        let saves_dir = dir.path();
        make_world(saves_dir, "world-a", "Alpha", 1_000, true);
        make_world(saves_dir, "world-b", "Beta", 2_000, false);
        fs::create_dir_all(saves_dir.join("not-a-world")).unwrap();

        let saves = list_saves_in(saves_dir).unwrap();
        assert_eq!(saves.len(), 2);
        assert_eq!(saves[0].folder, "world-b");
        assert_eq!(saves[0].display_name, "Beta");
        assert_eq!(saves[0].last_played, Some(2_000));
        assert!(saves[0].icon_data_url.is_none());
        assert_eq!(saves[1].folder, "world-a");
        assert!(
            saves[1]
                .icon_data_url
                .as_deref()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        assert!(saves[1].size >= 2048);
    }

    #[test]
    fn corrupt_level_dat_falls_back_to_folder_and_mtime() {
        let dir = tempfile::TempDir::new().unwrap();
        let world = dir.path().join("broken");
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("level.dat"), b"not nbt").unwrap();

        let saves = list_saves_in(dir.path()).unwrap();
        assert_eq!(saves.len(), 1);
        assert_eq!(saves[0].display_name, "broken");
        assert!(saves[0].last_played.is_some());
    }

    #[test]
    fn rejects_unsafe_world_names() {
        assert!(is_safe_world_name("world"));
        assert!(is_safe_world_name("我的世界"));
        assert!(!is_safe_world_name(".."));
        assert!(!is_safe_world_name("a/b"));
        assert!(!is_safe_world_name("a/"));
        assert!(!is_safe_world_name("a/."));
        assert!(!is_safe_world_name("a\\b"));
        assert!(!is_safe_world_name(""));
    }

    #[test]
    fn backup_round_trip_lists_and_deletes() {
        let dir = tempfile::TempDir::new().unwrap();
        let saves_dir = dir.path().join("saves");
        let backups_dir = dir.path().join("instance/.ar1s/save-backups");
        fs::create_dir_all(&saves_dir).unwrap();
        make_world(&saves_dir, "world-a", "Alpha", 1_000, true);

        let info = create_backup_at(
            &saves_dir,
            &backups_dir,
            "world-a",
            SaveBackupKind::Manual,
            1_760_000_000_000,
            3,
        )
        .unwrap();
        assert_eq!(info.world, "world-a");
        assert_eq!(info.display_name, "Alpha");
        assert!(info.size > 0);

        let listed = list_backups_in(&backups_dir).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].file_name, info.file_name);
        assert_eq!(listed[0].kind, SaveBackupKind::Manual);

        fs::remove_file(backups_dir.join("world-a").join(&info.file_name)).unwrap();
        assert!(list_backups_in(&backups_dir).unwrap().is_empty());
    }

    #[test]
    fn retention_keeps_newest_auto_backups_and_all_manual() {
        let dir = tempfile::TempDir::new().unwrap();
        let saves_dir = dir.path().join("saves");
        let backups_dir = dir.path().join("instance/.ar1s/save-backups");
        fs::create_dir_all(&saves_dir).unwrap();
        make_world(&saves_dir, "world-a", "Alpha", 1_000, false);

        for index in 0..5 {
            create_backup_at(
                &saves_dir,
                &backups_dir,
                "world-a",
                SaveBackupKind::Auto,
                1_760_000_000_000 + index,
                2,
            )
            .unwrap();
        }
        create_backup_at(
            &saves_dir,
            &backups_dir,
            "world-a",
            SaveBackupKind::Manual,
            1_760_000_000_100,
            2,
        )
        .unwrap();

        let listed = list_backups_in(&backups_dir).unwrap();
        let auto = listed
            .iter()
            .filter(|backup| backup.kind == SaveBackupKind::Auto)
            .count();
        let manual = listed
            .iter()
            .filter(|backup| backup.kind == SaveBackupKind::Manual)
            .count();
        assert_eq!(auto, 2);
        assert_eq!(manual, 1);
    }

    #[test]
    fn retention_protects_snapshot_even_with_equal_or_future_timestamps() {
        let temp = tempfile::tempdir().unwrap();
        let saves = temp.path().join("saves");
        let backups = temp.path().join("backups");
        make_world(&saves, "world", "Current", 100, false);
        for stamp in [200, 100] {
            write_backup_at(&saves, &backups, "world", SaveBackupKind::PreRestore, stamp).unwrap();
        }
        let snapshot = create_backup_at(
            &saves,
            &backups,
            "world",
            SaveBackupKind::PreRestore,
            100,
            1,
        )
        .unwrap();
        let remaining = list_backups_in(&backups).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].file_name, snapshot.file_name);
    }

    #[test]
    fn restore_oldest_auto_backup_at_retention_one_preserves_current_world() {
        assert_restore_protects_snapshot(100);
    }

    #[test]
    fn restore_future_auto_backup_at_retention_one_preserves_current_world() {
        assert_restore_protects_snapshot(now_ms() + 86_400_000);
    }

    fn assert_restore_protects_snapshot(created_at: i64) {
        let temp = tempfile::tempdir().unwrap();
        let saves = temp.path().join("saves");
        let backups = temp.path().join("backups");
        make_world(&saves, "world", "Before", 100, false);
        let chosen = create_backup_at(
            &saves,
            &backups,
            "world",
            SaveBackupKind::Auto,
            created_at,
            1,
        )
        .unwrap();
        let source = backups.join("world").join(chosen.file_name);
        let level = saves.join("world/level.dat");
        write_level_dat(&level, "Current", 200);
        restore_world(&saves, &backups, "world", &source, 1).unwrap();
        assert_eq!(read_level_meta(&level).name.as_deref(), Some("Before"));
        let remaining = list_backups_in(&backups).unwrap();
        assert_eq!(remaining.len(), 2);
        assert!(source.exists());
        assert!(
            remaining
                .iter()
                .any(|b| b.kind == SaveBackupKind::PreRestore && b.display_name == "Current")
        );
    }

    #[test]
    fn invalid_restore_does_not_rotate_backups_or_leave_a_partial_world() {
        let temp = tempfile::tempdir().unwrap();
        let saves = temp.path().join("saves");
        let backups = temp.path().join("backups");
        make_world(&saves, "world", "Current", 100, false);
        let chosen =
            create_backup_at(&saves, &backups, "world", SaveBackupKind::Auto, 100, 1).unwrap();
        let source = backups.join("world").join(chosen.file_name);
        ZipWriter::new(File::create(&source).unwrap())
            .finish()
            .unwrap();
        assert!(restore_world(&saves, &backups, "world", &source, 1).is_err());
        assert!(source.exists());
        assert_eq!(fs::read_dir(backups.join("world")).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&saves).unwrap().count(), 1);
        assert_eq!(
            read_level_meta(&saves.join("world/level.dat"))
                .name
                .as_deref(),
            Some("Current")
        );
    }

    #[test]
    fn extract_round_trip_restores_files() {
        let dir = tempfile::TempDir::new().unwrap();
        let saves_dir = dir.path().join("saves");
        let backups_dir = dir.path().join("instance/.ar1s/save-backups");
        fs::create_dir_all(&saves_dir).unwrap();
        make_world(&saves_dir, "world-a", "Alpha", 1_000, false);

        create_backup_at(
            &saves_dir,
            &backups_dir,
            "world-a",
            SaveBackupKind::Manual,
            1_760_000_000_000,
            3,
        )
        .unwrap();

        fs::write(saves_dir.join("world-a/region/r.0.0.mca"), vec![1u8; 4]).unwrap();
        let before = fs::read(saves_dir.join("world-a/region/r.0.0.mca")).unwrap();

        let backup_name = list_backups_in(&backups_dir).unwrap()[0].file_name.clone();
        let backup_path = backups_dir.join("world-a").join(&backup_name);
        let temp = saves_dir.join(".test-restore");
        extract_world_zip(&backup_path, &temp).unwrap();
        assert!(temp.join("level.dat").is_file());
        let restored = fs::read(temp.join("region/r.0.0.mca")).unwrap();
        assert_ne!(before, restored);

        let target = saves_dir.join("world-a");
        fs::remove_dir_all(&target).unwrap();
        fs::rename(&temp, &target).unwrap();
        assert_eq!(fs::read(target.join("region/r.0.0.mca")).unwrap(), restored);
    }

    #[test]
    fn extract_rejects_path_traversal() {
        let dir = tempfile::TempDir::new().unwrap();
        let zip_path = dir.path().join("evil.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let options = SimpleFileOptions::default();
            zip.start_file("../evil.txt", options).unwrap();
            zip.write_all(b"evil").unwrap();
            zip.finish().unwrap();
        }

        let result = extract_world_zip(&zip_path, &dir.path().join("out"));
        assert!(result.is_err());
        assert!(!dir.path().join("evil.txt").exists());
    }

    #[test]
    fn import_folder_renames_collision() {
        let dir = tempfile::TempDir::new().unwrap();
        let saves_dir = dir.path().join("saves");
        fs::create_dir_all(&saves_dir).unwrap();
        make_world(&saves_dir, "world-a", "Alpha", 1_000, false);

        let source = dir.path().join("incoming");
        make_world(dir.path(), "incoming", "Incoming", 2_000, false);

        let imported = copy_world_dir(&source, &saves_dir).unwrap();
        assert_eq!(imported, "incoming");
        let imported_again = copy_world_dir(&source, &saves_dir).unwrap();
        assert_eq!(imported_again, "incoming-1");
        assert!(saves_dir.join("incoming").join("level.dat").is_file());
        assert!(saves_dir.join("incoming-1").join("level.dat").is_file());
        assert!(saves_dir.join("incoming-1/region/r.0.0.mca").is_file());
    }

    #[test]
    fn sanitize_world_folder_removes_unsafe_chars() {
        assert_eq!(sanitize_world_folder("my/world"), "my_world");
        assert_eq!(sanitize_world_folder("..."), "world");
        assert_eq!(sanitize_world_folder("  "), "world");
        assert_eq!(sanitize_world_folder("正常世界"), "正常世界");
    }

    #[test]
    fn import_zip_world_extracts_prefixed_entries() {
        let dir = tempfile::TempDir::new().unwrap();
        let saves_dir = dir.path().join("saves");
        fs::create_dir_all(&saves_dir).unwrap();

        let level_source = dir.path().join("level.dat");
        write_level_dat(&level_source, "Zip World", 3_000);
        let level_bytes = fs::read(&level_source).unwrap();

        let zip_path = dir.path().join("world.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let options = SimpleFileOptions::default();
            zip.start_file("my-world/level.dat", options).unwrap();
            zip.write_all(&level_bytes).unwrap();
            zip.start_file("my-world/region/r.0.0.mca", options)
                .unwrap();
            zip.write_all(&[0u8; 16]).unwrap();
            zip.finish().unwrap();
        }

        let imported = import_world_zip(&zip_path, &saves_dir).unwrap();
        assert_eq!(imported, "my-world");
        assert!(saves_dir.join("my-world/level.dat").is_file());
        assert!(saves_dir.join("my-world/region/r.0.0.mca").is_file());
    }

    #[test]
    fn automatic_backups_are_created_for_each_world() {
        let dir = tempfile::TempDir::new().unwrap();
        let saves_dir = dir.path().join("saves");
        let backups_dir = dir.path().join("instance/.ar1s/save-backups");
        fs::create_dir_all(&saves_dir).unwrap();
        make_world(&saves_dir, "world-a", "Alpha", 1_000, false);
        make_world(&saves_dir, "world-b", "Beta", 2_000, false);

        for world in list_world_folders(&saves_dir).unwrap() {
            create_backup_at(
                &saves_dir,
                &backups_dir,
                &world,
                SaveBackupKind::Auto,
                1_760_000_000_000,
                3,
            )
            .unwrap();
        }

        let backups = list_backups_in(&backups_dir).unwrap();
        assert_eq!(backups.len(), 2);
        assert!(
            backups
                .iter()
                .all(|backup| backup.kind == SaveBackupKind::Auto)
        );
    }

    #[test]
    fn review_pre_restore_snapshot_preserves_all_world_data() {
        let root = tempfile::tempdir().unwrap();
        let saves = root.path().join("saves");
        let backups = root.path().join("backups");
        let world = saves.join("world");
        fs::create_dir_all(world.join("datapacks")).unwrap();
        fs::write(world.join("level.dat"), b"original").unwrap();
        let a =
            create_backup_at(&saves, &backups, "world", SaveBackupKind::Manual, 100, 2).unwrap();
        fs::write(world.join("level.dat"), b"current").unwrap();
        fs::write(world.join("datapacks/v1..v2.zip"), b"content").unwrap();
        restore_world(
            &saves,
            &backups,
            "world",
            &backups.join("world").join(a.file_name),
            2,
        )
        .unwrap();
        let pre = list_backups_in(&backups)
            .unwrap()
            .into_iter()
            .find(|b| b.kind == SaveBackupKind::PreRestore)
            .unwrap();
        restore_world(
            &saves,
            &backups,
            "world",
            &backups.join("world").join(pre.file_name),
            2,
        )
        .unwrap();
        assert_eq!(fs::read(world.join("level.dat")).unwrap(), b"current");
        assert!(
            world.join("datapacks/v1..v2.zip").exists(),
            "两次恢复都返回成功，但存档中的文件丢失"
        );
    }
}

#[test]
fn separate_backup_scopes_and_recover_partial_world() {
    let t = tempfile::tempdir().unwrap();
    let local = t.path().join("versions/A/saves");
    let shared = t.path().join("saves");
    let backups = t.path().join("versions/A/.ar1s/save-backups");
    for (root, data) in [(&local, "local"), (&shared, "shared")] {
        fs::create_dir_all(root.join("world")).unwrap();
        fs::write(root.join("world/level.dat"), data).unwrap();
        create_backup_at(root, &backups, "world", SaveBackupKind::Auto, 100, 1).unwrap();
    }
    let all = list_backups_in(&backups).unwrap();
    assert_eq!(all.len(), 2);

    let src = all.iter().find(|b| b.isolated == Some(true)).unwrap();
    assert!(all.iter().any(|b| b.isolated == Some(false)));
    fs::rename(
        local.join("world/level.dat"),
        local.join("world/level.dat_old"),
    )
    .unwrap();
    restore_world(
        &local,
        &backups,
        "world",
        &backups.join("world").join(&src.file_name),
        1,
    )
    .unwrap();
    assert_eq!(fs::read(local.join("world/level.dat")).unwrap(), b"local");
    assert!(
        fs::read_dir(local)
            .unwrap()
            .flatten()
            .any(|e| e.path().join("level.dat_old").exists())
    );
}

#[test]
fn batch_updates_keep_the_previous_snapshot_and_retry_failed_backups() {
    let temp = tempfile::tempdir().unwrap();
    let context = SaveContext {
        isolated: true,
        instance_dir: temp.path().into(),
        game_dir: temp.path().into(),
        saves_dir: temp.path().join("saves"),
        backups_dir: temp.path().join("backups"),
    };
    let world = context.saves_dir.join("World");
    fs::create_dir_all(&world).unwrap();
    fs::write(world.join("level.dat"), "old").unwrap();
    fs::write(&context.backups_dir, "blocked").unwrap();
    let batch = |id: &str, now| backup_update_batch(&context, Some(id.into()), now, 3);
    assert!(batch("first", 1000).is_err());
    fs::remove_file(&context.backups_dir).unwrap();
    batch("first", 2000).unwrap();
    fs::write(world.join("level.dat"), "current").unwrap();
    for now in [3000, 4000, 5000] {
        batch("second", now).unwrap();
    }
    let items = list_backups_in(&context.backups_dir).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.iter().any(|item| item.created_at == 2000));
    assert!(items.iter().any(|item| item.created_at == 3000));
    for now in [6000, 7000] {
        backup_update_batch(&context, None, now, 3).unwrap();
        assert!(
            list_backups_in(&context.backups_dir)
                .unwrap()
                .iter()
                .any(|item| item.created_at == now)
        );
    }
}

#[test]
fn regression_same_world_updated() {
    let d = tempfile::tempdir().unwrap();
    let saves = d.path().join("saves");
    let backups = d.path().join(".ar1s/save-backups");
    fs::create_dir_all(saves.join("World")).unwrap();
    fs::write(saves.join("World/level.dat"), "old").unwrap();
    create_backup_at(&saves, &backups, "World", SaveBackupKind::Auto, 1000, 3).unwrap();
    fs::write(saves.join("World/level.dat"), "new").unwrap();
    let now = 1000 + 9 * 60 * 1000;
    backup_worlds(&saves, &backups, now, 3).unwrap();
    let items = list_backups_in(&backups).unwrap();
    assert_eq!(items.len(), 2);
    let path = backups.join("World").join(
        &items
            .iter()
            .find(|b| b.created_at == now)
            .unwrap()
            .file_name,
    );
    restore_world(&saves, &backups, "World", &path, 3).unwrap();
    assert_eq!(fs::read(saves.join("World/level.dat")).unwrap(), b"new");
}
