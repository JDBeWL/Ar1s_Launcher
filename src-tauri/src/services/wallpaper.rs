//! 只从系统查询桌面背景。前端只能传上次的版本号，不能指定文件路径。

use image::{ImageReader, Limits};
use serde::Serialize;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::BufReader;
use std::path::{Path, PathBuf};

const SAMPLE_SIZE: u32 = 64;

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum WallpaperUpdate {
    Unavailable,
    Unchanged,
    Updated { revision: String, pixels: Vec<u8> },
}

pub fn current(known_revision: Option<&str>) -> WallpaperUpdate {
    desktop_image()
        .and_then(|path| sample(&path, known_revision))
        .unwrap_or(WallpaperUpdate::Unavailable)
}

fn sample(path: &Path, known_revision: Option<&str>) -> Option<WallpaperUpdate> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 128 * 1024 * 1024 {
        return None;
    }

    // 幻灯片可能反复写入同一个缓存文件，不能只比较路径。
    let mut hasher = DefaultHasher::new();
    (path, meta.len(), meta.modified().ok()?).hash(&mut hasher);
    let revision = format!("{:016x}", hasher.finish());
    if Some(revision.as_str()) == known_revision {
        return Some(WallpaperUpdate::Unchanged);
    }

    // 暂时无法打开文件时仍允许重试，只有解码失败才缓存，文件变化立即失效。
    let file = File::open(path).ok()?;
    static FAILURE: DecodeFailure = std::sync::Mutex::new(None);
    let pixels = cached_decode(&FAILURE, &revision, || decode(file))?;
    Some(WallpaperUpdate::Updated { revision, pixels })
}

type DecodeFailure = std::sync::Mutex<Option<(String, std::time::Instant)>>;

fn cached_decode(
    failure: &DecodeFailure,
    revision: &str,
    decode: impl FnOnce() -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    use std::time::{Duration, Instant};
    if failure
        .lock()
        .ok()?
        .as_ref()
        .is_some_and(|(key, at)| key == revision && at.elapsed() < Duration::from_secs(60))
    {
        return None;
    }
    let pixels = decode();
    if pixels.is_none() {
        *failure.lock().ok()? = Some((revision.to_owned(), Instant::now()));
    }
    pixels
}

fn decode(file: File) -> Option<Vec<u8>> {
    // Windows 的 TranscodedWallpaper 没有扩展名，按文件头解码。
    let mut reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let pixels = reader
        .decode()
        .ok()?
        .thumbnail_exact(SAMPLE_SIZE, SAMPLE_SIZE)
        .into_rgba8()
        .into_raw();
    Some(pixels)
}

#[cfg(windows)]
fn desktop_image() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::MAX_PATH;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETDESKWALLPAPER, SystemParametersInfoW,
    };

    let mut buffer = [0u16; MAX_PATH as usize];
    // SAFETY: SPI_GETDESKWALLPAPER 只写入提供的 UTF-16 缓冲区，长度以字符为单位。
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buffer.len() as u32,
            buffer.as_mut_ptr().cast(),
            0,
        )
    };
    let end = buffer.iter().position(|&c| c == 0)?;
    (ok != 0 && end > 0).then(|| PathBuf::from(OsString::from_wide(&buffer[..end])))
}

#[cfg(target_os = "macos")]
fn desktop_image() -> Option<PathBuf> {
    // 直接查询 AppKit，避免让 Finder 或 System Events 弹出自动化授权框。
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e",
            "ObjC.import('AppKit'); $.NSWorkspace.sharedWorkspace.desktopImageURLForScreen($.NSScreen.mainScreen).path.js"])
        .output().ok()?;
    let path = PathBuf::from(std::str::from_utf8(&output.stdout).ok()?.trim_end());
    (output.status.success() && path.is_absolute()).then_some(path)
}

#[cfg(target_os = "linux")]
fn desktop_image() -> Option<PathBuf> {
    fn setting(schema: &str, key: &str) -> Option<String> {
        let output = std::process::Command::new("gsettings")
            .args(["get", schema, key])
            .output()
            .ok()?;
        let value = std::str::from_utf8(&output.stdout)
            .ok()?
            .trim()
            .trim_matches('\'');
        (output.status.success() && !value.is_empty()).then(|| value.to_owned())
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .ok()?
        .to_ascii_lowercase();
    let schema = if desktop.contains("cinnamon") {
        "org.cinnamon.desktop.background"
    } else if desktop.contains("gnome") || desktop.contains("unity") {
        "org.gnome.desktop.background"
    } else {
        return None;
    };
    let dark =
        setting("org.gnome.desktop.interface", "color-scheme").as_deref() == Some("prefer-dark");
    let uri = if dark {
        setting(schema, "picture-uri-dark")
    } else {
        None
    }
    .or_else(|| setting(schema, "picture-uri"))?;
    tauri::Url::parse(&uri).ok()?.to_file_path().ok()
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn desktop_image() -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgb, RgbImage};

    #[cfg(windows)]
    #[test]
    #[ignore = "requires a Windows session with a desktop wallpaper"]
    fn live_desktop_sample() {
        assert!(desktop_image().is_some(), "no desktop wallpaper path");
        let WallpaperUpdate::Updated { revision, pixels } = current(None) else {
            panic!("the desktop image could not be decoded");
        };
        assert_eq!(pixels.len(), 64 * 64 * 4);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] >= 128)
        );
        assert!(matches!(
            current(Some(&revision)),
            WallpaperUpdate::Unchanged
        ));
    }

    #[test]
    fn detect_same_path_replacement_and_skip_unchanged_images() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("TranscodedWallpaper");
        let write = |color| {
            RgbImage::from_pixel(128, 128, Rgb(color))
                .save_with_format(&path, ImageFormat::Bmp)
                .unwrap();
        };
        write([12, 120, 224]);
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let WallpaperUpdate::Updated { revision, pixels } = sample(&path, None).unwrap() else {
            panic!("expected a new wallpaper");
        };
        assert_eq!(pixels.len(), (SAMPLE_SIZE * SAMPLE_SIZE * 4) as usize);
        assert_eq!(&pixels[..4], &[12, 120, 224, 255]);
        assert!(matches!(
            sample(&path, Some(&revision)),
            Some(WallpaperUpdate::Unchanged)
        ));
        // 两张 BMP 的路径和大小相同，显式推进修改时间，避免依赖文件系统的时间精度。
        write([180, 32, 44]);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified + std::time::Duration::from_secs(3))
            .unwrap();
        let Some(WallpaperUpdate::Updated { pixels, .. }) = sample(&path, Some(&revision)) else {
            panic!("expected an updated wallpaper");
        };
        assert_eq!(&pixels[..4], &[180, 32, 44, 255]);
    }

    #[test]
    fn failed_decode_is_skipped_until_revision_changes() {
        let failure = DecodeFailure::default();
        assert!(cached_decode(&failure, "bad", || None).is_none());
        assert!(cached_decode(&failure, "bad", || panic!("unexpected decode")).is_none());
        assert_eq!(
            cached_decode(&failure, "new", || Some(vec![1])),
            Some(vec![1])
        );
    }

    #[test]
    fn missing_or_invalid_image_is_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.jpg");
        assert!(sample(&path, None).is_none());
        fs::write(&path, b"not an image").unwrap();
        assert!(sample(&path, None).is_none());
    }
}
