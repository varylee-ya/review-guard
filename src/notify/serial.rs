//! ESP32 串口通讯
//!
//! 协议（换行结尾的纯文本）：
//!   PC -> ESP32:
//!     PING\n                                     心跳
//!     CFG:<count>:<speed>:<brightness>:<R,G,B>:<R,G,B>\n  灯珠数/帧间隔/亮度/两种颜色
//!     NEW:<count>:<effect>\n                     有新任务
//!     TASK:<count>:<effect>\n                    有任务待处理
//!     TEST:<effect>[:new|task]\n                设置窗口预览灯效（4 秒后自动恢复；可选颜色角色）
//!     CLEAR\n                                    无任务 -> 全黑
//!     OFF\n                                      手动关闭 -> 全黑
//!   ESP32 -> PC:
//!     OK:<msg>\n / READY\n
//!
//! 串口断线后按配置间隔重连；重连成功后自动重发 CFG 与当前灯效状态。
//! 线程每 5 秒发一次 PING 心跳，ESP32 端超过 60 秒收不到任何指令会自动全黑。

use crate::config::{LedConfig, SerialConfig};
use anyhow::{Context, Result};
use serialport::{ClearBuffer, SerialPort};
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub enum LightCommand {
    New { count: usize, effect: String },
    Task { count: usize, effect: String },
    Clear,
    #[allow(dead_code)]
    Off,
    /// 设置窗口预览灯效（不改变当前灯效状态）；附带界面上未保存的灯带参数，
    /// 预览时先下发 CFG 再发 TEST，使数量/亮度/颜色/帧间隔立即生效。
    /// role="new" 用新任务颜色，role="task" 用有任务颜色。
    Preview {
        effect: String,
        led: LedConfig,
        role: String,
    },
}

/// 当前活跃串口线程的指令发送端，供设置窗口预览复用（避免重复打开被占用的串口）
static PREVIEW_TX: std::sync::Mutex<Option<Sender<LightCommand>>> = std::sync::Mutex::new(None);

/// 通过运行中的串口线程发送预览指令（含当前界面灯带参数与颜色角色）；没有活跃串口线程时返回 false
pub fn send_preview(effect: &str, led: &LedConfig, role: &str) -> bool {
    if let Ok(guard) = PREVIEW_TX.lock() {
        if let Some(tx) = guard.as_ref() {
            return tx
                .send(LightCommand::Preview {
                    effect: effect.to_string(),
                    led: led.clone(),
                    role: role.to_string(),
                })
                .is_ok();
        }
    }
    false
}

pub struct SerialBridge {
    tx: Sender<LightCommand>,
}

impl SerialBridge {
    /// 创建串口桥接。port 为空时返回一个丢弃指令的空实现（不报错）。
    pub fn start(cfg: &SerialConfig, led: &LedConfig) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<LightCommand>();
        if cfg.port.trim().is_empty() {
            return Ok(Self { tx });
        }

        // 记录发送端供设置窗口预览使用
        if let Ok(mut guard) = PREVIEW_TX.lock() {
            *guard = Some(tx.clone());
        }

        let port = cfg.port.trim().to_string();
        let baud = cfg.baud_rate;
        let reconnect = Duration::from_secs(cfg.reconnect_interval_secs.max(1));
        let led_cfg = led.clone();

        std::thread::spawn(move || {
            serial_loop(&port, baud, reconnect, &led_cfg, rx);
        });

        Ok(Self { tx })
    }

    pub fn send(&self, cmd: LightCommand) {
        let _ = self.tx.send(cmd);
    }
}

/// 仅保留字母数字下划线，避免灯效名破坏协议
fn sanitize_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

fn cfg_line(led: &LedConfig) -> String {
    format!(
        "CFG:{}:{}:{}:{}:{}\n",
        led.count,
        led.step_delay_ms,
        led.brightness,
        sanitize_color(&led.task_color),
        sanitize_color(&led.new_color),
    )
}

fn sanitize_color(c: &str) -> String {
    let parts: Vec<&str> = c.split(',').map(|s| s.trim()).collect();
    if parts.len() == 3 && parts.iter().all(|p| p.parse::<u8>().is_ok()) {
        parts.join(",")
    } else {
        "255,255,255".to_string()
    }
}

fn state_line(cmd: &LightCommand) -> String {
    match cmd {
        LightCommand::New { count, effect } => {
            format!("NEW:{}:{}\n", count, sanitize_name(effect))
        }
        LightCommand::Task { count, effect } => {
            format!("TASK:{}:{}\n", count, sanitize_name(effect))
        }
        LightCommand::Clear => "CLEAR\n".to_string(),
        LightCommand::Off => "OFF\n".to_string(),
        LightCommand::Preview { effect, role, .. } => format!(
            "TEST:{}:{}\n",
            sanitize_name(effect),
            sanitize_name(role)
        ),
    }
}

fn serial_loop(
    port_name: &str,
    baud: u32,
    reconnect: Duration,
    led: &LedConfig,
    rx: Receiver<LightCommand>,
) {
    // 最近一次下发的灯效指令，重连后补发
    let mut last_state: Option<String> = None;

    loop {
        match open_port(port_name, baud) {
            Ok(mut port) => {
                println!("[串口] 已连接 {}", port_name);
                // 握手 + 下发灯带参数 + 补发当前灯效
                let mut init = format!("PING\n{}", cfg_line(led));
                if let Some(s) = &last_state {
                    init.push_str(s);
                }
                if let Err(e) = port.write_all(init.as_bytes()).and_then(|_| port.flush()) {
                    eprintln!("[串口] 初始化写入失败: {}", e);
                    std::thread::sleep(reconnect);
                    continue;
                }

                let mut last_beat = Instant::now();
                let mut connected = true;
                while connected {
                    match rx.recv_timeout(Duration::from_millis(150)) {
                        Ok(cmd) => {
                            // 预览指令：先下发界面当前参数（CFG），再预览灯效；
                            // 不改变 last_state，4 秒后固件自动恢复原灯效
                            if let LightCommand::Preview { effect, led, role } = &cmd {
                                let line = format!(
                                    "{}TEST:{}:{}\n",
                                    cfg_line(led),
                                    sanitize_name(effect),
                                    sanitize_name(role)
                                );
                                if let Err(e) = port.write_all(line.as_bytes()).and_then(|_| port.flush()) {
                                    eprintln!("[串口] 预览指令写入失败: {}", e);
                                    connected = false;
                                }
                                continue;
                            }
                            let line = state_line(&cmd);
                            // 状态未变化时跳过重复写入；心跳仍会继续
                            if last_state.as_deref() != Some(line.as_str()) {
                                last_state = Some(line.clone());
                                if let Err(e) =
                                    port.write_all(line.as_bytes()).and_then(|_| port.flush())
                                {
                                    eprintln!("[串口] 写入失败，准备重连: {}", e);
                                    connected = false;
                                    continue;
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => return, // 程序退出或配置重载
                    }

                    if last_beat.elapsed() >= HEARTBEAT_INTERVAL {
                        if let Err(e) = port.write_all(b"PING\n").and_then(|_| port.flush()) {
                            eprintln!("[串口] 心跳写入失败，准备重连: {}", e);
                            connected = false;
                            continue;
                        }
                        last_beat = Instant::now();
                    }

                    // 读取 ESP32 应答，防止缓冲区堆积
                    let mut buf = [0u8; 128];
                    match port.read(&mut buf) {
                        Ok(0) => {}
                        Ok(n) => {
                            let s = String::from_utf8_lossy(&buf[..n]);
                            print!("[ESP32] {}", s);
                            let _ = std::io::Write::flush(&mut std::io::stdout());
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                        Err(e) => {
                            eprintln!("[串口] 读取失败，准备重连: {}", e);
                            connected = false;
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!(
                    "[串口] 打开 {} 失败: {}，{} 秒后重试",
                    port_name,
                    e,
                    reconnect.as_secs()
                );
            }
        }
        std::thread::sleep(reconnect);
    }
}

fn open_port(name: &str, baud: u32) -> Result<Box<dyn SerialPort>> {
    let port = serialport::new(name, baud)
        .timeout(Duration::from_millis(60))
        .open()
        .with_context(|| format!("打开串口 {} 失败", name))?;
    let _ = port.clear(ClearBuffer::All);
    Ok(port)
}

/// 设置窗口「预览灯效」：临时打开串口发送 CFG + TEST，用完即关
/// role="new" 用新任务颜色，role="task" 用有任务颜色
pub fn preview_effect(
    serial: &SerialConfig,
    led: &LedConfig,
    effect: &str,
    role: &str,
) -> Result<()> {
    let port_name = serial.port.trim();
    if port_name.is_empty() {
        return Err(anyhow::anyhow!("未配置串口，无法预览灯效"));
    }
    let mut port = open_port(port_name, serial.baud_rate)?;
    let payload = format!(
        "{}TEST:{}:{}\n",
        cfg_line(led),
        sanitize_name(effect),
        sanitize_name(role)
    );
    port.write_all(payload.as_bytes())?;
    port.flush()?;
    Ok(())
}
