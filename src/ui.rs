//! 程序内设置界面（不依赖浏览器，也没有本地 HTTP 服务）
//!
//! - Windows：原生 Win32 设置窗口。托盘菜单「打开设置」或命令行
//!   `review-guard.exe --settings` 都会打开它；保存后写回 config.toml，
//!   运行中的监控循环会自动热加载。
//! - 其他平台：终端交互式设置向导（`review-guard.exe --settings`）。

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::{
    acquire_single_instance, hide_console_if_owned, notify_already_running, open_settings_window,
    run_settings,
};

#[cfg(not(windows))]
mod term;
#[cfg(not(windows))]
pub use term::{open_settings_window, run_settings};

/// 非 Windows 平台暂不做单实例限制
#[cfg(not(windows))]
pub fn acquire_single_instance() -> bool {
    true
}

/// 非 Windows 平台没有独立控制台窗口，隐藏窗口为空操作
#[cfg(not(windows))]
pub fn hide_console_if_owned() {}

/// 非 Windows 平台重复启动时仍只在终端打印提示
#[cfg(not(windows))]
pub fn notify_already_running() {}
