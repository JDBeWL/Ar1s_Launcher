//! 保护含登录凭据的配置文件与备份。
//!
//! Unix 通过权限位限制访问并向调用方返回错误。Windows 尝试调整访问控制列表，失败时记录日志。

use std::path::Path;

/// 记录本进程已处理的路径，避免频繁启动 `icacls`。
/// 路径命中仅表示此前处理过该名称，不能用于判断替换后文件的实际权限。
#[cfg(windows)]
static RESTRICTED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

/// 在 Windows 上尝试限制文件访问权限，保留当前用户、SYSTEM 和管理员的访问权。
pub fn restrict_to_current_user(path: &Path) {
    restrict_impl(path);
}

/// Unix 下把权限位设成 0600；失败返回错误，由调用方决定是否忽略
#[cfg(unix)]
pub fn set_owner_only(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
pub fn set_owner_only(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Windows 没有 unix 的 0600：收紧 DACL，只保留当前用户、SYSTEM 与管理员
#[cfg(windows)]
fn restrict_impl(path: &Path) {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    // 锁中毒时仍读取已有记录，避免重复启动权限设置进程。
    if RESTRICTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&path.to_path_buf())
    {
        return;
    }

    let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(domain), Ok(name)) if !domain.is_empty() && !name.is_empty() => {
            format!("{}\\{}", domain, name)
        }
        // 域/用户名取不到时不做任何改动，保持原有继承权限
        _ => return,
    };

    let mut command = Command::new("icacls");
    command
        .arg(path)
        .arg("/inheritance:r")
        .creation_flags(CREATE_NO_WINDOW);
    // 用户按名字给，SYSTEM 与 Administrators 用 SID，避免系统语言不同导致名称解析失败
    for grant in [
        format!("{}:F", user),
        "*S-1-5-18:F".to_string(),
        "*S-1-5-32-544:F".to_string(),
    ] {
        command.arg("/grant:r").arg(grant);
    }

    match command.output() {
        Ok(output) if output.status.success() => {
            // 只有真收紧成功才记下来；失败下回还要再试
            RESTRICTED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(path.to_path_buf());
        }
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            log::warn!("收紧配置文件权限失败: {}", stderr.trim());
        }
        Err(error) => log::warn!("无法调用 icacls 收紧配置文件权限: {}", error),
    }
}

#[cfg(not(windows))]
fn restrict_impl(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::set_owner_only;
    use std::fs;

    #[cfg(unix)]
    #[test]
    fn test_set_owner_only_strips_group_and_other_bits() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("ar1s.json");
        fs::write(&path, b"{}").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

        set_owner_only(&path).unwrap();

        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[cfg(not(unix))]
    #[test]
    fn test_set_owner_only_is_a_noop_outside_unix() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("ar1s.json");
        fs::write(&path, b"{}").unwrap();

        assert!(set_owner_only(&path).is_ok());
    }
}
