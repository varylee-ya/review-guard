//! 审核任务提醒 - 主程序
//!
//! 用法：
//!   review-guard.exe                后台监测（Windows 下显示托盘图标）
//!   review-guard.exe --settings     打开设置窗口（程序内原生界面，不依赖浏览器）
//!   review-guard.exe --once         连接浏览器读取一次任务并打印（调试用）
//!   review-guard.exe --mock-server  启动本地调试用审核测试服务（默认端口 8765）
//!   review-guard.exe --config <路径> 指定配置文件
//!
//! 流程：定时刷新目标标签页 -> 注入 JS 读任务 -> 判断触发 -> 触发提示通道。

mod autostart;
mod browser;
mod cdp;
mod config;
mod detector;
mod mockserver;
mod notify;
mod ui;

use anyhow::{anyhow, Context, Result};
use cdp::{build_extract_js, CdpClient, TaskSnapshot};
use config::Config;
use detector::{Decision, Detector};
use notify::tray::{TrayHandle, TrayState};
use notify::Notifier;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Args {
    config: Option<PathBuf>,
    settings: bool,
    once: bool,
    mock_server: Option<u16>,
    help: bool,
}

fn parse_args() -> Result<Args> {
    let mut args = Args {
        config: None,
        settings: false,
        once: false,
        mock_server: None,
        help: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--settings" => args.settings = true,
            "--once" => args.once = true,
            "--mock-server" => {
                // 可选跟一个端口号：--mock-server 8766
                let port = match it.next() {
                    Some(v) if v.parse::<u16>().is_ok() => v.parse::<u16>().unwrap(),
                    Some(v) => {
                        // 不是端口号则放回不了迭代器，直接报错更清楚
                        return Err(anyhow!("--mock-server 的端口参数无效: {}", v));
                    }
                    None => 8765,
                };
                args.mock_server = Some(port);
            }
            other if other.starts_with("--mock-server=") => {
                let v = &other["--mock-server=".len()..];
                let port = v
                    .parse::<u16>()
                    .with_context(|| format!("--mock-server 的端口参数无效: {}", v))?;
                args.mock_server = Some(port);
            }
            "-h" | "--help" => args.help = true,
            "--config" => {
                let v = it.next().context("--config 需要指定配置文件路径")?;
                args.config = Some(PathBuf::from(v));
            }
            other if other.starts_with("--config=") => {
                args.config = Some(PathBuf::from(&other["--config=".len()..]));
            }
            other => return Err(anyhow!("未知参数: {}（使用 --help 查看用法）", other)),
        }
    }
    Ok(args)
}

fn print_help() {
    println!("审核任务提醒 v{}", VERSION);
    println!("用法:");
    println!("  review-guard.exe                    后台监测（Windows 显示托盘图标）");
    println!("  review-guard.exe --settings         打开设置窗口");
    println!("  review-guard.exe --once             刷新一次目标页面并打印读取结果");
    println!("  review-guard.exe --mock-server [端口] 启动本地调试用审核测试服务（默认 8765）");
    println!("  review-guard.exe --config <路径>    指定配置文件（默认：程序同目录 config.toml）");
}

fn main() -> Result<()> {
    let args = parse_args()?;
    if args.help {
        print_help();
        return Ok(());
    }

    // 本地调试用模拟审核服务：不读取配置，直接启动 HTTP 服务
    if let Some(port) = args.mock_server {
        return mockserver::run(port);
    }

    let cfg_path = args.config.clone().unwrap_or_else(Config::default_path);
    let cfg = Config::load_or_create(&cfg_path)?;

    // 单实例保护：正常监测模式只允许运行一个实例；--once / --settings / --help / --mock-server 不占用实例锁
    if !args.once && !args.settings && !args.help && args.mock_server.is_none()
        && !ui::acquire_single_instance()
    {
        println!("[启动] 程序已在运行，本次启动已退出（只允许一个实例）");
        ui::notify_already_running();
        return Ok(());
    }

    // 开机自动启动：按配置同步系统启动项（程序移动位置后自动更新路径）。
    // --settings 只在保存设置时同步，--once / --help / --mock-server 不改动系统设置。
    if !args.once && !args.settings && !args.help && args.mock_server.is_none() {
        if let Err(e) = autostart::sync_current(cfg.ui.autostart, &cfg_path) {
            eprintln!("[开机启动] 同步启动项失败: {}", e);
        }
    }

    // 按设置隐藏程序自己的控制台窗口（只保留托盘图标）。
    // 只隐藏本进程独占的控制台；从 cmd / 批处理启动时共享父窗口，不会误隐藏。
    // --once / --help 需要看控制台输出，始终不隐藏。
    if cfg.ui.hide_window && !args.once && !args.help {
        ui::hide_console_if_owned();
    }

    // 仅打开设置窗口：程序内原生界面，关闭窗口即退出
    if args.settings {
        ui::run_settings(cfg_path)?;
        return Ok(());
    }

    // 调试模式：只读一次
    if args.once {
        let rt = tokio::runtime::Runtime::new()?;
        rt.block_on(once_mode(&cfg))?;
        return Ok(());
    }

    println!("=== 审核任务提醒 v{} ===", VERSION);
    println!("[配置] 已加载 {}", cfg_path.display());
    println!(
        "[配置] 刷新间隔 {}s | 触发模式 {:?} | CDP 端口 {} | 提示方式: 声音={} 通知={} 托盘={} 灯带={}",
        cfg.monitor.refresh_interval_secs,
        cfg.monitor.trigger_mode,
        cfg.browser.cdp_port,
        cfg.alerts.sound.enabled,
        cfg.alerts.notification.enabled,
        cfg.alerts.tray.enabled,
        cfg.alerts.serial.enabled,
    );

    let (tray_tx, tray_rx) = std::sync::mpsc::channel::<TrayState>();
    let tray_handle = TrayHandle::new(tray_tx);

    // 监控逻辑放后台线程，主线程留给托盘事件循环（winit 要求主线程）
    let monitor_path = cfg_path.clone();
    let monitor_cfg = cfg.clone();
    let monitor = std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[错误] 创建异步运行时失败: {}", e);
                std::process::exit(1);
            }
        };
        rt.block_on(monitor_loop(monitor_path, monitor_cfg, tray_handle));
    });

    #[cfg(target_os = "windows")]
    {
        if let Err(e) = notify::tray::run(tray_rx, cfg_path.clone()) {
            eprintln!("[托盘] 启动失败: {}，程序继续在后台运行", e);
            let _ = monitor.join();
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        drop(tray_rx);
        let _ = monitor.join();
    }
    Ok(())
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

/// 监控主循环：定时刷新、读取、判断、提示；配置文件变化时自动热加载
async fn monitor_loop(cfg_path: PathBuf, mut cfg: Config, tray: TrayHandle) {
    let mut notifier = Notifier::new(&cfg, Some(tray));
    let mut detector = Detector::new(&cfg);
    println!("[状态] 已加载 {} 个历史任务 ID", detector.prompted_count());

    let mut js = build_extract_js(
        cfg.monitor.extract_mode,
        &cfg.monitor.task_selector,
        &cfg.monitor.task_id_attr,
    );
    let mut client: Option<CdpClient> = None;
    let mut last_mtime = file_mtime(&cfg_path);
    let mut waiting_login = false;

    loop {
        // 配置热加载：设置窗口保存后自动生效
        let mtime = file_mtime(&cfg_path);
        if mtime.is_some() && mtime != last_mtime {
            last_mtime = mtime;
            match Config::load(&cfg_path) {
                Ok(new_cfg) => {
                    let browser_changed = new_cfg.browser.cdp_port != cfg.browser.cdp_port
                        || new_cfg.browser.url_keyword != cfg.browser.url_keyword
                        || new_cfg.browser.use_url_keyword != cfg.browser.use_url_keyword
                        || new_cfg.browser.start_url != cfg.browser.start_url
                        || new_cfg.browser.auto_launch != cfg.browser.auto_launch
                        || new_cfg.browser.browser != cfg.browser.browser
                        || new_cfg.browser.profile_dir != cfg.browser.profile_dir;
                    if new_cfg.monitor.extract_mode != cfg.monitor.extract_mode
                        || new_cfg.monitor.task_selector != cfg.monitor.task_selector
                        || new_cfg.monitor.task_id_attr != cfg.monitor.task_id_attr
                    {
                        js = build_extract_js(
                            new_cfg.monitor.extract_mode,
                            &new_cfg.monitor.task_selector,
                            &new_cfg.monitor.task_id_attr,
                        );
                        waiting_login = false;
                    }
                    detector.set_mode(new_cfg.monitor.trigger_mode);
                    notifier.reload(&new_cfg);
                    if browser_changed {
                        client = None;
                    }
                    if new_cfg.ui.autostart != cfg.ui.autostart {
                        if let Err(e) = autostart::sync_current(new_cfg.ui.autostart, &cfg_path) {
                            eprintln!("[开机启动] 同步启动项失败: {}", e);
                        }
                    }
                    println!("[配置] 检测到变更，已重新加载");
                    cfg = new_cfg;
                }
                Err(e) => eprintln!("[配置] 重新加载失败，继续使用旧配置: {}", e),
            }
        }

        let interval = Duration::from_secs(cfg.monitor.refresh_interval_secs.max(1));

        if client.is_none() {
            // 调试端口未开时按设置自动启动浏览器（浏览器可选、独立用户目录）
            if let Err(e) = browser::ensure_browser(&cfg).await {
                eprintln!("[浏览器] {}", e);
                eprintln!("[浏览器] {} 秒后重试...", interval.as_secs());
                sleep_with_tick(interval, &notifier).await;
                continue;
            }
            let keyword = if cfg.browser.use_url_keyword {
                cfg.browser.url_keyword.trim()
            } else {
                ""
            };
            match CdpClient::connect(cfg.browser.cdp_port, keyword, &cfg.browser.start_url).await {
                Ok(c) => {
                    println!("[CDP] 已连接目标标签页");
                    waiting_login = false;
                    client = Some(c);
                }
                Err(e) => {
                    eprintln!("[CDP] 连接失败: {}", e);
                    eprintln!("[CDP] {} 秒后重试...", interval.as_secs());
                    sleep_with_tick(interval, &notifier).await;
                    continue;
                }
            }
        }

        match run_once(
            client.as_mut().unwrap(),
            &js,
            &mut detector,
            &notifier,
            &mut waiting_login,
        )
        .await
        {
            Ok(()) => {}
            Err(e) => {
                eprintln!("[监测] 本轮出错: {}", e);
                eprintln!("[监测] 判定 CDP 连接失效，将重新连接");
                client = None;
                sleep_with_tick(interval, &notifier).await;
                continue;
            }
        }

        sleep_with_tick(interval, &notifier).await;
    }
}

/// 分段休眠：休眠期间持续调用 notifier.tick()，保证新任务提醒灯能按秒级精度自动熄灭
async fn sleep_with_tick(total: Duration, notifier: &Notifier) {
    const STEP: Duration = Duration::from_millis(200);
    let deadline = tokio::time::Instant::now() + total;
    loop {
        notifier.tick();
        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        tokio::time::sleep((deadline - now).min(STEP)).await;
    }
    notifier.tick();
}

async fn run_once(
    client: &mut CdpClient,
    js: &str,
    detector: &mut Detector,
    notifier: &Notifier,
    waiting_login: &mut bool,
) -> Result<()> {
    // 登录/扫码页不刷新，避免打断手动登录；进入审核页后自动恢复监测
    if page_looks_like_login(client).await {
        if !*waiting_login {
            println!("[监测] 检测到页面处于登录状态，暂停刷新，等待手动登录并进入审核页...");
        }
        *waiting_login = true;
        notifier.set_idle();
        return Ok(());
    }
    if *waiting_login {
        println!("[监测] 已离开登录页，恢复监测");
        *waiting_login = false;
    }

    let value: Value = client
        .refresh_and_extract(js)
        .await
        .context("刷新或提取任务失败")?;

    // 浏览器错误页（网页打不开）：本轮不判定任务、不触发提醒，也不清空当前灯带/托盘状态
    if value.get("neterr").and_then(|x| x.as_bool()).unwrap_or(false) {
        println!("[监测] 页面暂无法访问（浏览器错误页），本轮不计任务、不触发提醒");
        return Ok(());
    }

    let snap = parse_snapshot(&value)?;
    println!("[监测] 当前任务数: {}", snap.count);

    let decision = detector.decide(&snap);
    match &decision {
        Decision::Skip(reason) => {
            println!("[监测] {}", reason);
            if snap.count == 0 {
                notifier.set_idle();
            } else {
                notifier.steady(snap.count);
            }
        }
        Decision::Alert { .. } => notifier.alert(&decision),
    }
    Ok(())
}

/// 粗略判断当前页面是否停留在登录/扫码登录界面（用于暂停刷新）
async fn page_looks_like_login(client: &mut CdpClient) -> bool {
    const JS: &str = r#"(function(){
      try {
        var u = (location.href || '').toLowerCase();
        if (/(^|[/.?#&_-])(login|signin|sign-in|passport|sso|auth)([/.?#&_-]|$)/.test(u)) return true;
        var pws = document.querySelectorAll('input[type="password"]');
        for (var i = 0; i < pws.length; i++) {
          var e = pws[i];
          var st = window.getComputedStyle(e);
          if (st.display === 'none' || st.visibility === 'hidden') continue;
          var r = e.getBoundingClientRect();
          if (r.width > 1 && r.height > 1) return true;
        }
        return false;
      } catch (e) { return false; }
    })()"#;
    client.any_frame_matches(JS).await
}

/// --once：刷新一次页面并打印读取结果，不触发提示
async fn once_mode(cfg: &Config) -> Result<()> {
    let js = build_extract_js(
        cfg.monitor.extract_mode,
        &cfg.monitor.task_selector,
        &cfg.monitor.task_id_attr,
    );
    println!("[测试] 连接 CDP 端口 {} ...", cfg.browser.cdp_port);
    browser::ensure_browser(cfg).await?;
    let keyword = if cfg.browser.use_url_keyword {
        cfg.browser.url_keyword.trim()
    } else {
        ""
    };
    let mut client = CdpClient::connect(cfg.browser.cdp_port, keyword, &cfg.browser.start_url).await?;
    let value: Value = client
        .refresh_and_extract(&js)
        .await
        .context("刷新或提取任务失败")?;
    let snap = parse_snapshot(&value)?;
    println!("[测试] 读取到 {} 条任务:", snap.count);
    for id in &snap.ids {
        println!("  - {}", id);
    }
    Ok(())
}

/// 把 Runtime.evaluate 返回的值解析为 TaskSnapshot
fn parse_snapshot(v: &Value) -> Result<TaskSnapshot> {
    let obj = v
        .as_object()
        .ok_or_else(|| anyhow!("任务提取脚本返回值不是对象，实际为: {}", v))?;

    let count = obj
        .get("count")
        .and_then(|x| x.as_u64())
        .ok_or_else(|| anyhow!("返回值缺少数字字段 count"))? as usize;

    let ids: Vec<String> = obj
        .get("ids")
        .and_then(|x| x.as_array())
        .ok_or_else(|| anyhow!("返回值缺少数组字段 ids"))?
        .iter()
        .map(|x| x.as_str().unwrap_or("").to_string())
        .collect();

    Ok(TaskSnapshot { ids, count })
}
