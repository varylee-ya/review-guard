//! 系统托盘图标（主线程运行）
//!
//! 托盘菜单提供「打开设置」（程序内原生窗口）「退出」。主监控逻辑在后台线程运行，
//! 通过 channel 发送状态，托盘线程切换图标与提示文字。
//! 说明：托盘事件循环必须在主线程创建（winit 限制），目前仅在 Windows 启用。

use crate::ui;
use anyhow::Result;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, TrayIcon, TrayIconBuilder,
};
use winit::event_loop::{ControlFlow, EventLoopBuilder};

pub enum TrayState {
    Idle,
    Alert(usize),
}

#[derive(Clone)]
pub struct TrayHandle {
    tx: Sender<TrayState>,
}

impl TrayHandle {
    pub fn new(tx: Sender<TrayState>) -> Self {
        Self { tx }
    }

    pub fn set(&self, state: TrayState) {
        let _ = self.tx.send(state);
    }
}

/// 32x32 托盘图标（RGBA 原始字节，由 scripts/gen_icon.py 生成）：
/// 空闲 = 蓝紫底白铃铛，告警 = 红橙底白铃铛
const TRAY_IDLE_RGBA: &[u8] = include_bytes!("../../assets/tray_idle.rgba");
const TRAY_ALERT_RGBA: &[u8] = include_bytes!("../../assets/tray_alert.rgba");

fn make_icon(alert: bool) -> Result<Icon> {
    let bytes = if alert { TRAY_ALERT_RGBA } else { TRAY_IDLE_RGBA };
    if bytes.len() != 32 * 32 * 4 {
        anyhow::bail!("托盘图标数据长度异常：{}（应为 4096）", bytes.len());
    }
    Icon::from_rgba(bytes.to_vec(), 32, 32)
        .map_err(|e| anyhow::anyhow!("创建托盘图标失败: {}", e))
}

/// 在主线程运行托盘事件循环（阻塞直到退出）
pub fn run(rx: Receiver<TrayState>, cfg_path: PathBuf) -> Result<()> {
    let event_loop = EventLoopBuilder::<TrayState>::with_user_event().build()?;
    event_loop.set_control_flow(ControlFlow::Wait);

    let idle_icon = make_icon(false)?;
    let alert_icon = make_icon(true)?;

    let settings_item = MenuItem::with_id("open_settings", "打开设置", true, None);
    let quit_item = MenuItem::with_id("quit", "退出", true, None);
    let menu = Menu::with_items(&[&settings_item, &quit_item])?;

    let tray: TrayIcon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("审核任务提醒：空闲")
        .with_icon(idle_icon.clone())
        .build()?;

    let settings_id = settings_item.id().clone();
    let quit_id = quit_item.id().clone();
    let cfg_path_for_menu = cfg_path.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == settings_id {
            ui::open_settings_window(cfg_path_for_menu.clone());
        } else if event.id == quit_id {
            std::process::exit(0);
        }
    }));

    // 把主线程之外发来的状态转成 winit 用户事件
    let proxy = event_loop.create_proxy();
    std::thread::spawn(move || {
        for state in rx {
            if proxy.send_event(state).is_err() {
                break;
            }
        }
    });

    event_loop.run(move |event, _window_target| {
        if let winit::event::Event::UserEvent(state) = event {
            match state {
                TrayState::Idle => {
                    let _ = tray.set_icon(Some(idle_icon.clone()));
                    let _ = tray.set_tooltip(Some("审核任务提醒：空闲"));
                }
                TrayState::Alert(n) => {
                    let _ = tray.set_icon(Some(alert_icon.clone()));
                    let _ = tray.set_tooltip(Some(&format!("审核任务提醒：{} 条待处理", n)));
                }
            }
        }
    })?;
    Ok(())
}
