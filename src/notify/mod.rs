//! 提示通道聚合入口
//!
//! 各通道是否启用由配置决定（设置窗口多选）：声音、桌面通知、托盘高亮、ESP32 灯带、
//! 打断屏幕保护、打断屏幕省电（亮起屏幕）。

pub mod desktop;
pub mod power;
pub mod serial;
pub mod sound;

/// 系统托盘：仅 Windows 提供（Linux 依赖 GTK3/libappindicator，静态单文件构建裁掉）
#[cfg(windows)]
pub mod tray;

#[cfg(not(windows))]
pub mod tray {
    //! 非 Windows 下的占位实现：保留接口，不做任何事
    use anyhow::Result;
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, Sender};

    #[allow(dead_code)]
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

    pub fn run(_rx: Receiver<TrayState>, _cfg_path: PathBuf) -> Result<()> {
        Ok(())
    }
}

use crate::config::{Config, TriggerMode};
use crate::detector::Decision;
use std::time::{Duration, Instant};
use desktop::DesktopNotifier;
use serial::{LightCommand, SerialBridge};
use sound::SoundPlayer;
use tray::{TrayHandle, TrayState};

pub struct Notifier {
    cfg: Config,
    sound: Option<SoundPlayer>,
    desktop: Option<DesktopNotifier>,
    serial: Option<SerialBridge>,
    tray: Option<TrayHandle>,
    /// new 模式下本次运行是否已提醒过新任务（决定平稳状态是否保持新任务灯效）
    new_alert_active: std::cell::Cell<bool>,
    /// new 模式下新任务提醒灯的自动熄灭时刻（None = 不自动熄灭）
    new_light_deadline: std::cell::Cell<Option<Instant>>,
}

impl Notifier {
    pub fn new(cfg: &Config, tray: Option<TrayHandle>) -> Self {
        let mut n = Self {
            cfg: cfg.clone(),
            sound: None,
            desktop: None,
            serial: None,
            tray,
            new_alert_active: std::cell::Cell::new(false),
            new_light_deadline: std::cell::Cell::new(None),
        };
        n.reload_channels(cfg);
        n
    }

    /// 配置热加载：按新配置重建各提示通道（托盘句柄保持不变）
    pub fn reload(&mut self, cfg: &Config) {
        self.cfg = cfg.clone();
        self.reload_channels(cfg);
    }

    fn reload_channels(&mut self, cfg: &Config) {
        self.sound = if cfg.alerts.sound.enabled {
            match SoundPlayer::new(&cfg.alerts.sound, &cfg.base_dir) {
                Ok(p) => Some(p),
                Err(e) => {
                    eprintln!("[提醒] 声音通道初始化失败，已跳过: {}", e);
                    None
                }
            }
        } else {
            None
        };

        self.desktop = if cfg.alerts.notification.enabled {
            Some(DesktopNotifier::new(&cfg.alerts.notification))
        } else {
            None
        };

        // 重新赋值会丢弃旧 SerialBridge，其线程收到通道断开后退出
        self.serial = if cfg.alerts.serial.enabled {
            match SerialBridge::start(&cfg.serial, &cfg.led) {
                Ok(s) => Some(s),
                Err(e) => {
                    eprintln!("[提醒] 串口通道初始化失败，已跳过: {}", e);
                    None
                }
            }
        } else {
            None
        };
    }

    /// 触发一次提醒（决定提示内容与灯效）
    pub fn alert(&self, decision: &Decision) {
        let (new_count, task_count) = match decision {
            Decision::Alert {
                new_count,
                task_count,
            } => (*new_count, *task_count),
            Decision::Skip(_) => return,
        };

        let message = match self.cfg.monitor.trigger_mode {
            TriggerMode::Any => format!("当前有 {} 条待审核任务", task_count),
            TriggerMode::New => {
                if new_count >= task_count {
                    format!("新增 {} 条待审核任务", new_count)
                } else {
                    format!("新增 {} 条待审核任务，当前共 {} 条", new_count, task_count)
                }
            }
        };
        println!("[提醒] {}", message);

        // 打断屏幕保护 / 打断屏幕省电：只在提醒触发时执行
        // （any 模式=每次检测到有待审核任务；new 模式=只有新增待审核任务）
        if self.cfg.alerts.screensaver.enabled {
            power::dismiss_screensaver();
            println!("[提醒] 已打断屏幕保护");
        }
        if self.cfg.alerts.wake_screen.enabled {
            power::wake_screen();
            println!("[提醒] 已打断屏幕省电，亮起屏幕");
        }

        if let Some(p) = &self.sound {
            if let Err(e) = p.play() {
                eprintln!("[提醒] 声音播放失败: {}", e);
            }
        }

        if let Some(n) = &self.desktop {
            n.notify(&message);
        }

        if let Some(s) = &self.serial {
            let cmd = match self.cfg.monitor.trigger_mode {
                TriggerMode::New => LightCommand::New {
                    count: new_count,
                    effect: self.cfg.led.effect_new.clone(),
                },
                TriggerMode::Any => LightCommand::Task {
                    count: task_count,
                    effect: self.cfg.led.effect_task.clone(),
                },
            };
            s.send(cmd);
        }
        // new 模式：新任务提醒点亮后保持「新任务灯效」，按配置时间自动熄灭；
        // any 模式不算 new 提醒，灯效由「有任务」逻辑维持
        match self.cfg.monitor.trigger_mode {
            TriggerMode::New => {
                self.new_alert_active.set(true);
                let secs = self.cfg.led.new_light_secs;
                self.new_light_deadline.set(if secs == 0 {
                    None
                } else {
                    Some(Instant::now() + Duration::from_secs(secs))
                });
            }
            TriggerMode::Any => {
                self.new_alert_active.set(false);
                self.new_light_deadline.set(None);
            }
        }

        self.update_tray(task_count);
    }

    /// 有任务但没有新触发的平稳状态：托盘保持高亮；
    /// - any 模式：灯带切到「有任务」灯效；
    /// - new 模式：不点亮「有任务」灯效——已提醒过新任务时保持「新任务」灯效，
    ///   本次运行尚未提醒过新任务（如刚启动、或从 any 切换过来）时确保灯带熄灭
    pub fn steady(&self, task_count: usize) {
        self.tick();
        if let Some(s) = &self.serial {
            match self.cfg.monitor.trigger_mode {
                TriggerMode::Any => s.send(LightCommand::Task {
                    count: task_count,
                    effect: self.cfg.led.effect_task.clone(),
                }),
                TriggerMode::New => {
                    if !self.new_alert_active.get() {
                        s.send(LightCommand::Clear);
                    }
                }
            }
        }
        self.update_tray(task_count);
    }

    /// 定时检查：new 模式下新任务提醒灯到达熄灭时间后自动全黑（托盘高亮不受影响）
    pub fn tick(&self) {
        if !matches!(self.cfg.monitor.trigger_mode, TriggerMode::New) {
            return;
        }
        let Some(deadline) = self.new_light_deadline.get() else {
            return;
        };
        if Instant::now() < deadline {
            return;
        }
        self.new_light_deadline.set(None);
        self.new_alert_active.set(false);
        if let Some(s) = &self.serial {
            s.send(LightCommand::Clear);
        }
    }

    /// 无任务：灯带全黑，托盘恢复空闲
    pub fn set_idle(&self) {
        self.new_alert_active.set(false);
        self.new_light_deadline.set(None);
        if let Some(t) = &self.tray {
            t.set(TrayState::Idle);
        }
        if let Some(s) = &self.serial {
            s.send(LightCommand::Clear);
        }
    }

    fn update_tray(&self, task_count: usize) {
        if let Some(t) = &self.tray {
            if self.cfg.alerts.tray.enabled {
                t.set(TrayState::Alert(task_count));
            } else {
                t.set(TrayState::Idle);
            }
        }
    }
}
