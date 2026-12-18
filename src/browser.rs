//! 自动启动调试模式的浏览器
//!
//! 程序启动时若 CDP 调试端口尚未开启，会按设置里的浏览器类型（自动 / Chrome / Edge）
//! 以 `--remote-debugging-port` + 独立用户目录方式启动浏览器，并打开审核页地址。
//! 独立用户目录用于保留登录状态，也满足 Chrome 136+ 对远程调试的 profile 要求。

use crate::cdp::cdp_reachable;
use crate::config::Config;
use anyhow::{anyhow, bail, Context, Result};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// 确保 CDP 调试浏览器可用：端口已开则直接返回 `Ok(false)`；
/// 否则按配置自动启动浏览器并等待端口就绪，返回 `Ok(true)`。
pub async fn ensure_browser(cfg: &Config) -> Result<bool> {
    let port = cfg.browser.cdp_port;
    if cdp_reachable(port).await {
        return Ok(false);
    }
    if !cfg.browser.auto_launch {
        bail!(
            "浏览器调试端口 {} 未开启，且未启用「自动启动浏览器」。请先以调试模式启动浏览器（或运行 start-chrome-windows.bat），或在设置里勾选自动启动。",
            port
        );
    }

    let (exe, label) = find_browser(&cfg.browser.browser).ok_or_else(|| {
        anyhow!(
            "没有找到可用于自动启动的浏览器（设置值：{}）。请选择 Chrome 或 Edge，或安装其中一个；也可以取消自动启动后用批处理手动启动。",
            cfg.browser.browser
        )
    })?;

    let profile = cfg.browser_profile_dir();
    std::fs::create_dir_all(&profile)
        .with_context(|| format!("创建浏览器用户目录失败: {}", profile.display()))?;

    let mut cmd = Command::new(&exe);
    cmd.arg(format!("--remote-debugging-port={}", port))
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("--no-first-run")
        .arg("--no-default-browser-check");
    let url = cfg.browser.start_url.trim();
    if !url.is_empty() {
        cmd.arg(url);
        println!("[浏览器] 正在启动 {}（端口 {}）并打开审核页: {}", label, port, url);
    } else {
        println!(
            "[浏览器] 正在启动 {}（端口 {}），未设置审核页地址，请在打开的浏览器中进入审核页",
            label, port
        );
    }
    println!("[浏览器] 程序路径: {}", exe.display());
    println!("[浏览器] 用户目录: {}", profile.display());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    // 不继承本程序的标准输入输出：避免浏览器持有控制台/管道句柄导致父进程日志管道不结束
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .with_context(|| format!("启动浏览器失败: {}", exe.display()))?;

    // 等待调试端口就绪（冷启动可能较慢，最多等待 25 秒，按实际耗时计时）
    let started = std::time::Instant::now();
    let deadline = started + Duration::from_secs(25);
    while std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(300)).await;
        if cdp_reachable(port).await {
            println!(
                "[浏览器] 调试端口已就绪（{:.1} 秒）",
                started.elapsed().as_secs_f64()
            );
            return Ok(true);
        }
    }
    bail!(
        "浏览器已启动但调试端口 {} 在 25 秒内未就绪。可能原因：已有同用户目录的浏览器实例正在运行、端口被占用，或浏览器被安全软件拦截。可运行 start-chrome-windows.bat 查看详细诊断。",
        port
    );
}

/// 按设置查找浏览器可执行文件：返回（路径，显示名称）
fn find_browser(kind: &str) -> Option<(PathBuf, String)> {
    let kind = kind.trim();
    // 允许直接填浏览器可执行文件的绝对路径（Linux 下统信浏览器等不在 PATH 时使用）
    if kind.contains('/') || kind.contains('\\') {
        let p = PathBuf::from(kind);
        if p.is_file() {
            return Some((p, "自定义浏览器".to_string()));
        }
        return None;
    }
    let kind = kind.to_ascii_lowercase();
    let want_chrome = kind.is_empty() || kind == "auto" || kind == "chrome" || kind == "chromium";
    let want_edge = kind.is_empty() || kind == "auto" || kind == "edge";

    if want_chrome {
        if let Some(p) = find_chrome() {
            return Some((p, "Chrome".to_string()));
        }
    }
    if want_edge {
        if let Some(p) = find_edge() {
            return Some((p, "Edge".to_string()));
        }
    }
    None
}

#[cfg(windows)]
fn find_chrome() -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"] {
        if let Ok(base) = std::env::var(var) {
            if !base.trim().is_empty() {
                cands.push(
                    PathBuf::from(base)
                        .join("Google")
                        .join("Chrome")
                        .join("Application")
                        .join("chrome.exe"),
                );
            }
        }
    }
    cands.into_iter().find(|p| p.is_file())
}

#[cfg(windows)]
fn find_edge() -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles", "LocalAppData"] {
        if let Ok(base) = std::env::var(var) {
            if !base.trim().is_empty() {
                cands.push(
                    PathBuf::from(base)
                        .join("Microsoft")
                        .join("Edge")
                        .join("Application")
                        .join("msedge.exe"),
                );
            }
        }
    }
    cands.into_iter().find(|p| p.is_file())
}

#[cfg(target_os = "linux")]
fn find_chrome() -> Option<PathBuf> {
    // 统信 UOS 默认浏览器 / Deepin 浏览器 / 常见 Chromium 内核浏览器
    which_any(&[
        "uos-browser",
        "uos-browser-stable",
        "org.deepin.browser",
        "deepin-browser",
        "browser",
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
    ])
    .or_else(scan_opt_apps_browser)
}

#[cfg(target_os = "linux")]
fn find_edge() -> Option<PathBuf> {
    which_any(&["microsoft-edge", "microsoft-edge-stable", "msedge"])
}

#[cfg(target_os = "linux")]
fn which_any(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// 统信/深度系浏览器常安装在 /opt/apps/<应用ID>/files/ 下，按名称含 browser 查找可执行文件
#[cfg(target_os = "linux")]
fn scan_opt_apps_browser() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/opt/apps") {
        for e in rd.flatten() {
            dirs.push(e.path().join("files"));
        }
    }
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut best: Option<PathBuf> = None;
        for f in rd.flatten() {
            let p = f.path();
            if !p.is_file() {
                continue;
            }
            let name = f.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.contains("browser") {
                continue;
            }
            // 排除明显不是启动器的文件
            if name.ends_with(".so") || name.ends_with(".json") || name.ends_with(".png") || name.ends_with(".desktop") {
                continue;
            }
            // 无扩展名或 .bin/.sh 优先级最高
            if !name.contains('.') {
                best = Some(p);
                break;
            }
            if best.is_none() {
                best = Some(p);
            }
        }
        if let Some(p) = best {
            return Some(p);
        }
    }
    None
}

#[cfg(not(any(windows, target_os = "linux")))]
fn find_chrome() -> Option<PathBuf> {
    None
}

#[cfg(not(any(windows, target_os = "linux")))]
fn find_edge() -> Option<PathBuf> {
    None
}
