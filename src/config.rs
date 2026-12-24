//! 配置定义、加载与保存
//!
//! 默认配置文件为可执行文件同目录下的 config.toml。
//! 首次运行若不存在会自动写出一份默认配置；之后可通过程序内置的设置窗口
//! （托盘菜单「打开设置」或命令行 `--settings`）修改，也可直接编辑文件。

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 支持的灯带灯效（名称 -> 中文说明）。名称需与 ESP32 固件保持一致。
#[allow(dead_code)]
pub const EFFECTS: &[(&str, &str)] = &[
    ("rainbow", "彩虹流动"),
    ("rainbow_chase", "彩虹跑马灯"),
    ("rainbow_comet", "彩虹流星"),
    ("gradient", "双色渐变流动"),
    ("confetti", "随机彩纸"),
    ("random", "随机彩色"),
    ("rainbow_solid", "随机彩色常亮"),
    ("rainbow_sparkle", "随机彩色星光闪烁"),
    ("rainbow_blink", "随机彩色闪烁"),
    ("comet", "流星拖尾"),
    ("breath", "呼吸"),
    ("pulse", "脉冲波浪"),
    ("chase", "跑马灯"),
    ("blink", "闪烁"),
    ("sparkle", "星光闪烁"),
    ("solid", "常亮"),
    ("stack", "任务计数条"),
    ("off", "熄灭"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub browser: BrowserConfig,
    pub monitor: MonitorConfig,
    pub alerts: AlertsConfig,
    pub serial: SerialConfig,
    pub led: LedConfig,
    /// 程序界面相关（启动后是否隐藏控制台窗口、是否开机启动）
    pub ui: UiConfig,
    /// 配置文件所在目录，用于解析相对路径（不写入配置文件）
    #[serde(skip)]
    pub base_dir: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            browser: BrowserConfig::default(),
            monitor: MonitorConfig::default(),
            alerts: AlertsConfig::default(),
            serial: SerialConfig::default(),
            led: LedConfig::default(),
            ui: UiConfig::default(),
            base_dir: PathBuf::from("."),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserConfig {
    /// CDP 调试端口，浏览器需以 --remote-debugging-port=<port> 启动
    pub cdp_port: u16,
    /// 目标页面 URL 关键字，用于从多个标签页中定位审核页；留空则取第一个页面标签
    pub url_keyword: String,
    /// 审核页地址。程序启动时自动以调试模式启动浏览器并打开此地址；
    /// 留空则只打开浏览器，由用户手动进入审核页（打开的第一个页面即作为任务页）。
    pub start_url: String,
    /// 启动程序时，若调试端口尚未开启，是否自动以调试模式启动浏览器
    pub auto_launch: bool,
    /// 自动启动的浏览器："auto"（优先 Chrome，其次 Edge）、"chrome"、"edge"
    pub browser: String,
    /// 调试浏览器用户目录（相对配置文件目录或绝对路径），用于保留登录状态
    pub profile_dir: String,
    /// 是否按 url_keyword 匹配标签页；false（默认）= 自动选中审核页或第一个普通页面
    pub use_url_keyword: bool,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            cdp_port: 9222,
            url_keyword: String::new(),
            start_url: "http://10.190.137.52:30009/sso/login".to_string(),
            auto_launch: true,
            browser: "auto".to_string(),
            profile_dir: "chrome-profile".to_string(),
            use_url_keyword: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorConfig {
    /// 刷新间隔（秒）
    pub refresh_interval_secs: u64,
    /// 任务识别方式：auto（自动识别任务列表，默认）/ selector（手动指定 CSS 选择器）
    pub extract_mode: ExtractMode,
    /// 单个任务项的 CSS 选择器（仅 extract_mode = selector 时使用）
    pub task_selector: String,
    /// 任务唯一 ID 的属性名；若为空则用任务文本内容作为 ID
    pub task_id_attr: String,
    /// 触发模式：any（每次检测到有任务就提示）或 new（有新增任务才提示）
    pub trigger_mode: TriggerMode,
    /// 状态持久化文件路径（保存已提示的任务 ID 集合）
    pub state_file: String,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            refresh_interval_secs: 60,
            extract_mode: ExtractMode::Auto,
            task_selector: "auto".to_string(),
            task_id_attr: String::new(),
            trigger_mode: TriggerMode::New,
            state_file: "review-state.json".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TriggerMode {
    /// 每次检测到有任务就提示
    Any,
    /// 仅当出现从未提示过的新任务时提示
    New,
}

impl Default for TriggerMode {
    fn default() -> Self {
        Self::New
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtractMode {
    /// 自动识别页面上的任务列表（无需填写选择器）
    Auto,
    /// 手动指定 CSS 选择器
    Selector,
}

impl Default for ExtractMode {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// 启动后隐藏程序自身的控制台窗口（只保留托盘图标）
    pub hide_window: bool,
    /// 开机自动启动（登录系统后自动运行本程序）
    pub autostart: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            hide_window: true,
            autostart: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertsConfig {
    pub sound: SoundConfig,
    pub notification: NotificationConfig,
    pub tray: TrayAlertConfig,
    pub serial: SerialAlertConfig,
    /// 打断屏幕保护：提醒时模拟输入退出屏幕保护
    pub screensaver: ScreenSaverConfig,
    /// 打断屏幕省电：提醒时唤醒显示器并重置空闲休眠计时
    pub wake_screen: WakeScreenConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundConfig {
    pub enabled: bool,
    /// 音频文件路径（wav / mp3）；留空则使用内置提示音
    pub file: String,
    /// 音量 0.0 ~ 1.0
    pub volume: f64,
}

impl Default for SoundConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            file: String::new(),
            volume: 0.8,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationConfig {
    pub enabled: bool,
    pub title: String,
}

impl Default for NotificationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            title: "审核任务提醒".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TrayAlertConfig {
    /// 有任务时托盘图标是否高亮
    pub enabled: bool,
}

impl Default for TrayAlertConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SerialAlertConfig {
    /// 是否启用 ESP32 灯带提示
    pub enabled: bool,
}

impl Default for SerialAlertConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenSaverConfig {
    /// 是否启用「打断屏幕保护」
    pub enabled: bool,
}

impl Default for ScreenSaverConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WakeScreenConfig {
    /// 是否启用「打断屏幕省电」（亮起屏幕）
    pub enabled: bool,
}

impl Default for WakeScreenConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SerialConfig {
    /// 串口设备名。Windows 如 COM3，Linux 如 /dev/ttyACM0
    pub port: String,
    pub baud_rate: u32,
    /// 串口重连间隔（秒）
    pub reconnect_interval_secs: u64,
}

impl Default for SerialConfig {
    fn default() -> Self {
        Self {
            port: String::new(),
            baud_rate: 115_200,
            reconnect_interval_secs: 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LedConfig {
    /// 灯珠数量（20cm / 60 颗每米 = 12 颗）
    pub count: usize,
    /// 出现新任务时的灯效
    pub effect_new: String,
    /// 有任务待处理（非新增时刻）的灯效
    pub effect_task: String,
    /// 有任务时的颜色 "R,G,B"，每通道 0-255
    pub task_color: String,
    /// 新任务时的颜色 "R,G,B"
    pub new_color: String,
    /// 动画帧间隔（毫秒），越小越快
    pub step_delay_ms: u64,
    /// 整体亮度 0-100
    pub brightness: u8,
    /// 新任务提醒灯自动熄灭时间（秒）；0 表示不自动熄灭（保持到任务清空）
    pub new_light_secs: u64,
}

impl Default for LedConfig {
    fn default() -> Self {
        Self {
            count: 12,
            effect_new: "rainbow".to_string(),
            effect_task: "breath".to_string(),
            task_color: "255,0,0".to_string(),
            new_color: "255,160,0".to_string(),
            step_delay_ms: 60,
            brightness: 70,
            new_light_secs: 10,
        }
    }
}

impl Config {
    /// 从指定路径加载，并把配置所在目录记为 base_dir
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("读取配置文件失败: {}", path.display()))?;
        let mut cfg: Config = toml::from_str(&text)
            .with_context(|| format!("解析配置文件失败: {}", path.display()))?;
        cfg.base_dir = path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        cfg.validate()?;
        Ok(cfg)
    }

    /// 加载配置；文件不存在时写出默认配置并返回
    pub fn load_or_create(path: &Path) -> Result<Self> {
        if !path.exists() {
            let cfg = Config {
                base_dir: path
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from(".")),
                ..Config::default()
            };
            if let Some(dir) = path.parent() {
                if !dir.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(dir);
                }
            }
            cfg.save(path)?;
            println!("[配置] 未找到配置文件，已生成默认配置: {}", path.display());
            return Ok(cfg);
        }
        Config::load(path)
    }

    /// 写回配置文件（设置窗口保存时调用）
    pub fn save(&self, path: &Path) -> Result<()> {
        let body = toml::to_string(self).context("序列化配置失败")?;
        let text = format!(
            "# 审核任务提醒配置文件\n# 可通过程序内置设置窗口修改，也可手动编辑后重启/等待自动热加载\n\n{}",
            body
        );
        std::fs::write(path, text)
            .with_context(|| format!("写入配置文件失败: {}", path.display()))
    }

    /// 校验关键字段
    pub fn validate(&self) -> Result<()> {
        if self.browser.cdp_port == 0 {
            return Err(anyhow!("browser.cdp_port 不能为 0"));
        }
        if self.monitor.refresh_interval_secs == 0 {
            return Err(anyhow!("monitor.refresh_interval_secs 必须大于 0"));
        }
        if matches!(self.monitor.extract_mode, ExtractMode::Selector)
            && self.monitor.task_selector.trim().is_empty()
        {
            return Err(anyhow!("手动指定选择器时 monitor.task_selector 不能为空"));
        }
        if self.led.count == 0 || self.led.count > 300 {
            return Err(anyhow!("led.count 需在 1~300 之间"));
        }
        if self.led.step_delay_ms < 10 || self.led.step_delay_ms > 2000 {
            return Err(anyhow!("led.step_delay_ms 需在 10~2000 之间"));
        }
        if self.led.brightness > 100 {
            return Err(anyhow!("led.brightness 需在 0~100 之间"));
        }
        if self.led.new_light_secs > 86_400 {
            return Err(anyhow!("led.new_light_secs 需在 0~86400 之间（0 表示不自动熄灭）"));
        }
        Ok(())
    }

    /// 默认配置文件路径：可执行文件同目录下的 config.toml
    pub fn default_path() -> PathBuf {
        exe_dir().join("config.toml")
    }

    /// 解析相对路径（相对配置文件所在目录）
    pub fn resolve(&self, p: &str) -> PathBuf {
        let path = PathBuf::from(p);
        if path.is_absolute() {
            path
        } else {
            self.base_dir.join(path)
        }
    }

    /// 若自动启动浏览器，其用户目录路径
    pub fn browser_profile_dir(&self) -> PathBuf {
        let raw = self.browser.profile_dir.trim();
        let p = if raw.is_empty() { "chrome-profile" } else { raw };
        self.resolve(p)
    }

    /// 状态文件路径
    pub fn state_path(&self) -> PathBuf {
        self.resolve(&self.monitor.state_file)
    }
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}
