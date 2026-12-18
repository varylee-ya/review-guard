//! 桌面系统通知：Windows 用通知中心，Linux 走 notify-send / D-Bus

use crate::config::NotificationConfig;

pub struct DesktopNotifier {
    title: String,
}

impl DesktopNotifier {
    pub fn new(cfg: &NotificationConfig) -> Self {
        Self {
            title: cfg.title.clone(),
        }
    }

    pub fn notify(&self, message: &str) {
        // notify-rust 在 Windows/Linux/macOS 均有对应后端
        let _ = notify_rust::Notification::new()
            .summary(&self.title)
            .body(message)
            .show();
    }
}
