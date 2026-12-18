//! 非 Windows 平台的设置向导（终端交互）
//!
//! 逐项询问配置值，直接回车保持当前值；完成后校验并写回 config.toml。

use crate::config::{Config, ExtractMode, TriggerMode, EFFECTS};
use anyhow::Result;
use std::io::{self, Write};
use std::path::PathBuf;

pub fn run_settings(cfg_path: PathBuf) -> Result<()> {
    let mut cfg = Config::load_or_create(&cfg_path)?;
    println!("=== 审核任务提醒 · 设置（终端模式）===");
    println!("逐项回车保持当前值；布尔项输入 y / n\n");

    println!("--- 提示方式 ---");
    cfg.alerts.sound.enabled = ask_bool("声音提示", cfg.alerts.sound.enabled);
    cfg.alerts.notification.enabled = ask_bool("桌面系统通知", cfg.alerts.notification.enabled);
    #[cfg(windows)]
    {
        cfg.alerts.tray.enabled = ask_bool("托盘图标高亮", cfg.alerts.tray.enabled);
    }
    #[cfg(not(windows))]
    {
        // 非 Windows 无托盘功能（Linux 静态版不依赖 GTK）
        cfg.alerts.tray.enabled = false;
    }
    cfg.alerts.serial.enabled = ask_bool("ESP32 灯带", cfg.alerts.serial.enabled);
    cfg.alerts.screensaver.enabled = ask_bool("打断屏幕保护", cfg.alerts.screensaver.enabled);
    cfg.alerts.wake_screen.enabled =
        ask_bool("打断屏幕省电（亮起屏幕）", cfg.alerts.wake_screen.enabled);

    println!("\n--- 提醒规则与监测 ---");
    cfg.monitor.refresh_interval_secs = ask_u64("刷新间隔（秒）", cfg.monitor.refresh_interval_secs);
    let mode_cur = matches!(cfg.monitor.trigger_mode, TriggerMode::Any);
    cfg.monitor.trigger_mode = if ask_bool("有任务就提醒（否则：有新增任务才提醒）", mode_cur) {
        TriggerMode::Any
    } else {
        TriggerMode::New
    };
    cfg.browser.start_url = ask_str("审核页地址（启动时自动打开）", &cfg.browser.start_url);
    cfg.browser.auto_launch = ask_bool("调试端口未开时自动启动浏览器", cfg.browser.auto_launch);
    cfg.browser.browser = ask_str("自动启动的浏览器（auto / chrome / edge）", &cfg.browser.browser);
    cfg.browser.profile_dir = ask_str("调试浏览器用户目录", &cfg.browser.profile_dir);
    cfg.ui.hide_window = ask_bool("启动后隐藏程序窗口", cfg.ui.hide_window);
    cfg.ui.autostart = ask_bool("开机自动启动（登录系统后自动运行本程序）", cfg.ui.autostart);
    // 高级项：保留原值，直接回车即可
    let manual_sel = ask_bool(
        "手动指定任务选择器（否则自动识别页面任务列表）",
        matches!(cfg.monitor.extract_mode, ExtractMode::Selector),
    );
    if manual_sel {
        cfg.monitor.extract_mode = ExtractMode::Selector;
        cfg.monitor.task_selector = ask_str("任务选择器（CSS）", &cfg.monitor.task_selector);
        cfg.monitor.task_id_attr = ask_str("任务 ID 属性（留空自动）", &cfg.monitor.task_id_attr);
    } else {
        cfg.monitor.extract_mode = ExtractMode::Auto;
        cfg.monitor.task_selector = "auto".to_string();
    }
    let manual_kw = ask_bool("按 URL 关键字匹配标签页（否则自动匹配审核页/第一个页面）", cfg.browser.use_url_keyword);
    cfg.browser.use_url_keyword = manual_kw;
    if manual_kw {
        cfg.browser.url_keyword = ask_str("页面 URL 关键字", &cfg.browser.url_keyword);
    } else {
        cfg.browser.url_keyword.clear();
    }
    cfg.monitor.state_file = ask_str("状态文件", &cfg.monitor.state_file);
    cfg.browser.cdp_port = ask_u64("浏览器调试端口", cfg.browser.cdp_port as u64).min(65535) as u16;

    println!("\n--- ESP32 灯带（可用灯效：{}）---", effect_choices());
    cfg.led.count = ask_u64("灯珠数量", cfg.led.count as u64) as usize;
    cfg.led.brightness = ask_u64("亮度（0-100）", cfg.led.brightness as u64).min(100) as u8;
    cfg.led.effect_new = ask_str("新任务灯效", &cfg.led.effect_new);
    cfg.led.effect_task = ask_str("有任务灯效", &cfg.led.effect_task);
    cfg.led.new_color = ask_str("新任务颜色 R,G,B", &cfg.led.new_color);
    cfg.led.task_color = ask_str("有任务颜色 R,G,B", &cfg.led.task_color);
    cfg.led.step_delay_ms = ask_u64("帧间隔（毫秒）", cfg.led.step_delay_ms);
    cfg.serial.port = ask_str("串口（如 COM3 / /dev/ttyACM0）", &cfg.serial.port);
    cfg.serial.baud_rate = ask_u64("波特率", cfg.serial.baud_rate as u64) as u32;

    println!("\n--- 声音与通知 ---");
    cfg.alerts.sound.file = ask_str("音频文件（留空用内置提示音）", &cfg.alerts.sound.file);
    cfg.alerts.sound.volume = ask_f64("音量（0~1）", cfg.alerts.sound.volume).clamp(0.0, 1.0);
    let title = ask_str("通知标题", &cfg.alerts.notification.title);
    cfg.alerts.notification.title = if title.trim().is_empty() {
        "审核任务提醒".to_string()
    } else {
        title
    };

    cfg.base_dir = cfg_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    cfg.validate()?;
    cfg.save(&cfg_path)?;
    if let Err(e) = crate::autostart::sync_current(cfg.ui.autostart, &cfg_path) {
        eprintln!("[开机启动] 同步启动项失败: {}", e);
    }
    println!("\n已保存到 {}，运行中的程序会自动重新加载配置。", cfg_path.display());
    Ok(())
}

/// 托盘在非 Windows 平台未启用，这里不提供界面入口（留空实现，便于跨平台编译）
pub fn open_settings_window(_cfg_path: PathBuf) {}

fn effect_choices() -> String {
    EFFECTS
        .iter()
        .map(|(n, _)| *n)
        .collect::<Vec<_>>()
        .join(" / ")
}

fn ask_str(prompt: &str, cur: &str) -> String {
    print!("{} [{}]: ", prompt, cur);
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    let t = s.trim().to_string();
    if t.is_empty() {
        cur.to_string()
    } else {
        t
    }
}

fn ask_bool(prompt: &str, cur: bool) -> bool {
    let hint = if cur { "Y/n" } else { "y/N" };
    print!("{} [{}]: ", prompt, hint);
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    match s.trim().to_lowercase().as_str() {
        "y" | "yes" | "是" | "1" => true,
        "n" | "no" | "否" | "0" => false,
        _ => cur,
    }
}

fn ask_u64(prompt: &str, cur: u64) -> u64 {
    loop {
        print!("{} [{}]: ", prompt, cur);
        let _ = io::stdout().flush();
        let mut s = String::new();
        let _ = io::stdin().read_line(&mut s);
        let t = s.trim();
        if t.is_empty() {
            return cur;
        }
        match t.parse::<u64>() {
            Ok(v) => return v,
            Err(_) => println!("  需要非负整数，请重新输入（直接回车保持当前值）"),
        }
    }
}

fn ask_f64(prompt: &str, cur: f64) -> f64 {
    loop {
        print!("{} [{}]: ", prompt, cur);
        let _ = io::stdout().flush();
        let mut s = String::new();
        let _ = io::stdin().read_line(&mut s);
        let t = s.trim();
        if t.is_empty() {
            return cur;
        }
        match t.parse::<f64>() {
            Ok(v) => return v,
            Err(_) => println!("  需要数字，请重新输入（直接回车保持当前值）"),
        }
    }
}
