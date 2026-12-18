//! 开机自动启动（登录系统后自动运行本程序）
//!
//! - Windows：写入当前用户注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，
//!   值名 `ReviewGuard`，不需要管理员权限；关闭时删除该值。
//! - Linux：写入 `~/.config/autostart/review-guard.desktop`，关闭时删除该文件。
//! - 其他平台：空操作。
//!
//! 启动项里的命令行指向当前 exe 与配置文件；程序被移动位置后，下次正常启动会自动更新。

use anyhow::Result;
use std::path::{Path, PathBuf};

/// 启动项名称（注册表值名 / autostart 文件名）
const ENTRY_NAME: &str = "ReviewGuard";

/// 生成写入启动项的命令行：`"exe"`，若使用了非默认配置文件则附带 `--config "..."`
fn command_line(exe: &Path, cfg: &Path) -> String {
    let mut cmd = format!("\"{}\"", exe.display());
    if !same_path(cfg, &crate::config::Config::default_path()) {
        cmd.push_str(&format!(" --config \"{}\"", cfg.display()));
    }
    cmd
}

fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// 按配置启用/关闭开机启动。程序自身的 exe 路径取当前进程。
pub fn sync_current(enabled: bool, cfg_path: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    // 解析为绝对路径；canonicalize 在 Windows 上会带 `\\?\` 前缀，需要去掉后写入启动项
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let exe = strip_verbatim(exe);
    sync(enabled, &exe, cfg_path)
}

/// 去掉 Windows canonicalize 返回的 `\\?\` 扩展路径前缀
fn strip_verbatim(p: PathBuf) -> PathBuf {
    if let Some(s) = p.to_str() {
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            if rest.len() >= 2 && rest.as_bytes()[1] == b':' {
                return PathBuf::from(rest);
            }
            if let Some(unc) = rest.strip_prefix(r"UNC\") {
                return PathBuf::from(format!(r"\\{}", unc));
            }
        }
    }
    p
}

#[cfg(windows)]
pub fn sync(enabled: bool, exe: &Path, cfg: &Path) -> Result<()> {
    use anyhow::anyhow;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };

    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe {
        let mut key: HKEY = 0;
        let sub = wide(RUN_KEY);
        let rc = RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key);
        if rc != ERROR_SUCCESS {
            return Err(anyhow!("打开开机启动注册表项失败（错误码 {}）", rc));
        }
        let name = wide(ENTRY_NAME);
        let res = if enabled {
            let cmd = command_line(exe, cfg);
            let data: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
            let rc = RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * std::mem::size_of::<u16>()) as u32,
            );
            if rc == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(anyhow!("写入开机启动项失败（错误码 {}）", rc))
            }
        } else {
            let rc = RegDeleteValueW(key, name.as_ptr());
            if rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(anyhow!("删除开机启动项失败（错误码 {}）", rc))
            }
        };
        RegCloseKey(key);
        res
    }
}

#[cfg(target_os = "linux")]
pub fn sync(enabled: bool, exe: &Path, cfg: &Path) -> Result<()> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("无法获取 HOME 目录"))?;
    let dir = home.join(".config").join("autostart");
    let file = dir.join(format!("{}.desktop", ENTRY_NAME.to_ascii_lowercase()));
    if enabled {
        std::fs::create_dir_all(&dir)?;
        let cmd = command_line(exe, cfg);
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=审核任务提醒\nComment=审核任务监测与提醒\nExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            cmd
        );
        std::fs::write(&file, content)?;
    } else if file.exists() {
        std::fs::remove_file(&file)?;
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn sync(_enabled: bool, _exe: &Path, _cfg: &Path) -> Result<()> {
    Ok(())
}
