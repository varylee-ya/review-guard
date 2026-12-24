//! Windows 原生设置窗口（纯 Win32 控件，不依赖浏览器或网页）
//!
//! 打开方式：
//!   - 托盘图标右键菜单「打开设置」
//!   - 命令行 `review-guard.exe --settings`
//!
//! 保存后写回 config.toml，运行中的监控循环检测到文件变化后自动热加载。

use crate::config::{Config, ExtractMode, LedConfig, SoundConfig, TriggerMode, EFFECTS};
use crate::notify::serial;
use anyhow::{anyhow, Result};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::{HWND, HINSTANCE, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, EndPaint, FillRect, FrameRect, GetSysColorBrush, InvalidateRect,
    SelectObject, SetBkMode, SetTextColor, UpdateWindow, BITMAPINFO, BI_RGB, COLOR_BTNFACE,
    COLOR_BTNSHADOW, DIB_RGB_COLORS, HDC, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, ReleaseCapture, SetCapture};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetDlgItem, GetMessageW,
    GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, IsWindow, LoadCursorW, LoadIconW,
    LoadImageW, MessageBoxW, PostQuitMessage, RegisterClassExW, SendMessageW, SetDlgItemTextW,
    SetForegroundWindow, ShowWindow, SystemParametersInfoW, TranslateMessage,
    WNDCLASSEXW, BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON,
    BS_PUSHBUTTON, CB_ADDSTRING, CB_FINDSTRINGEXACT, CB_GETCOUNT, CB_GETCURSEL, CB_GETLBTEXT,
    CB_GETLBTEXTLEN, CB_RESETCONTENT, CB_SETCURSEL, CBS_DROPDOWNLIST, CS_HREDRAW, CS_VREDRAW,
    EN_CHANGE, ES_AUTOHSCROLL, IDC_ARROW, IMAGE_ICON, LR_DEFAULTCOLOR, MB_ICONERROR,
    MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MSG, SM_CXSCREEN, SM_CYSCREEN, SPI_GETWORKAREA,
    SW_HIDE, SW_RESTORE, SW_SHOW, WM_CAPTURECHANGED, WM_CLOSE, WM_COMMAND, WM_CREATE,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_SETFONT, WS_CAPTION, WS_CHILD, WS_GROUP, WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP,
    WS_VISIBLE, WS_VSCROLL,
};

const CLASS_NAME: &str = "ReviewGuardSettingsWnd";
const ADV_CLASS_NAME: &str = "ReviewGuardAdvancedWnd";
/// 设置窗口客户区尺寸（逻辑像素，实际按 DPI 缩放）
const WIN_W: i32 = 940;
const WIN_H: i32 = 624;
const ADV_W: i32 = 572;
const ADV_H: i32 = 352;

// ── 主窗口控件 ID ──
const ID_CHK_SOUND: i32 = 1001;
const ID_CHK_NOTIFY: i32 = 1002;
const ID_CHK_TRAY: i32 = 1003;
const ID_CHK_SERIAL: i32 = 1004;
const ID_RADIO_ANY: i32 = 1005;
const ID_RADIO_NEW: i32 = 1006;
const ID_CHK_SCREENSAVER: i32 = 1007;
const ID_CHK_WAKE_SCREEN: i32 = 1008;
const ID_CHK_AUTOLAUNCH: i32 = 1009;
const ID_INTERVAL: i32 = 1010;
const ID_START_URL: i32 = 1016;
const ID_BROWSER_KIND: i32 = 1017;
const ID_CHK_HIDE_WINDOW: i32 = 1018;
const ID_CHK_AUTOSTART: i32 = 1019;
const ID_LED_COUNT: i32 = 1020;
const ID_BRIGHT: i32 = 1021;
const ID_EFFECT_NEW: i32 = 1022;
const ID_EFFECT_TASK: i32 = 1023;
const ID_COLOR_NEW: i32 = 1024;
const ID_COLOR_TASK: i32 = 1025;
const ID_SPEED: i32 = 1026;
const ID_SERIAL_PORT: i32 = 1027;
const ID_BAUD: i32 = 1028;
const ID_PREV_NEW: i32 = 1029;
const ID_PREV_TASK: i32 = 1030;
const ID_SOUND_FILE: i32 = 1040;
const ID_VOLUME: i32 = 1041;
const ID_NOTIF_TITLE: i32 = 1042;
const ID_BROWSE_SOUND: i32 = 1043;
const ID_TEST_SOUND: i32 = 1044;
const ID_NEW_LIGHT_SECS: i32 = 1045;
const ID_SAVE: i32 = 1050;
const ID_CANCEL: i32 = 1051;
const ID_RESET: i32 = 1052;
const ID_ADVANCED: i32 = 1053;
const ID_STATUS: i32 = 1060;
const ID_FOOTER: i32 = 1061;
/// 设置页底部署名文字颜色：低饱和蓝灰（COLORREF 0x00BBGGRR = RGB(95,110,125)）
const FOOTER_COLOR: u32 = 0x007D6E5F;
const FOOTER_TEXT: &str =
    "作者：延安市养老保险经办处 李异  ，发现BUG或者有意见建议请微信varylee";

// ── 高级设置窗口控件 ID ──
const ADV_ID_CHK_KEYWORD: i32 = 1101;
const ADV_ID_KEYWORD: i32 = 1102;
const ADV_ID_CHK_SELECTOR: i32 = 1103;
const ADV_ID_SELECTOR: i32 = 1104;
const ADV_ID_IDATTR: i32 = 1105;
const ADV_ID_STATEFILE: i32 = 1106;
const ADV_ID_CDPPORT: i32 = 1107;
const ADV_ID_OK: i32 = 1110;
const ADV_ID_CANCEL: i32 = 1111;

/// 浏览器下拉框：显示文本与配置值一一对应
const BROWSER_LABELS: [&str; 3] = ["自动选择（推荐）", "Google Chrome", "Microsoft Edge"];
const BROWSER_KINDS: [&str; 3] = ["auto", "chrome", "edge"];

const STATUS_HINT: &str = "修改后点击「保存设置」，运行中的程序会自动重新加载配置";

/// 串口下拉中「未选择」占位项的文本
const PORT_PLACEHOLDER: &str = "(未选择)";
/// 波特率下拉候选（常见串口速率，当前配置值不在其中时会自动补入）
const BAUD_RATES: [u32; 8] = [9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600];
/// 程序图标资源 ID（见 scripts/embed_icon.py 注入到 exe 的 RT_GROUP_ICON）
const APP_ICON_RES_ID: usize = 1;

const EDIT_STYLE: u32 = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (ES_AUTOHSCROLL as u32);
const CHK_STYLE: u32 = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_AUTOCHECKBOX as u32);
const RADIO_STYLE: u32 = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_AUTORADIOBUTTON as u32);
const BTN_STYLE: u32 = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_PUSHBUTTON as u32);
const LABEL_STYLE: u32 = WS_CHILD | WS_VISIBLE;
/// 静态文本水平居中（Win32 SS_CENTER = 0x1）
const SS_CENTER_STYLE: u32 = 0x0000_0001;
const COMBO_STYLE: u32 = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | (CBS_DROPDOWNLIST as u32);
/// RGB 输入框宽度（逻辑像素）：刚好容纳 "255,160,0" 这类文本
const COLOR_EDIT_W: i32 = 80;
/// 色条统一尺寸（逻辑像素）：亮度条、色相条、饱和度条共用
const BAR_W: i32 = 188;
const BAR_H: i32 = 24;
/// 各调节条（自绘渐变 + 可拖动标尺）在右列的纵坐标（逻辑像素），横坐标统一为 BAR_X
const BAR_X: i32 = 718;
const BAR_Y_BRIGHT: i32 = 38;
const BAR_Y_HUE_NEW: i32 = 128;
const BAR_Y_SAT_NEW: i32 = 158;
const BAR_Y_HUE_TASK: i32 = 188;
const BAR_Y_SAT_TASK: i32 = 218;
/// 拖动中的调节条标识（存入 WinState::drag_bar；0 表示未拖动）
const BAR_BRIGHT: u8 = 1;
const BAR_HUE_NEW: u8 = 2;
const BAR_SAT_NEW: u8 = 3;
const BAR_HUE_TASK: u8 = 4;
const BAR_SAT_TASK: u8 = 5;

/// 颜色 / 亮度状态：h 色相 0~360，s 饱和度 0~1，v 明度 0~1
#[derive(Clone, Copy)]
struct Hsv {
    h: f64,
    s: f64,
    v: f64,
}

#[derive(Debug, Clone)]
struct AdvFields {
    use_url_keyword: bool,
    url_keyword: String,
    extract_mode: ExtractMode,
    task_selector: String,
    task_id_attr: String,
    state_file: String,
    cdp_port: u16,
}

impl Default for AdvFields {
    fn default() -> Self {
        Self {
            use_url_keyword: false,
            url_keyword: String::new(),
            extract_mode: ExtractMode::Auto,
            task_selector: "auto".to_string(),
            task_id_attr: String::new(),
            state_file: "review-state.json".to_string(),
            cdp_port: 9222,
        }
    }
}

impl AdvFields {
    fn from_cfg(c: &Config) -> Self {
        Self {
            use_url_keyword: c.browser.use_url_keyword,
            url_keyword: c.browser.url_keyword.clone(),
            extract_mode: c.monitor.extract_mode,
            task_selector: c.monitor.task_selector.clone(),
            task_id_attr: c.monitor.task_id_attr.clone(),
            state_file: c.monitor.state_file.clone(),
            cdp_port: c.browser.cdp_port,
        }
    }
}

struct WinState {
    cfg_path: PathBuf,
    cfg: Config,
    font: isize,
    adv: AdvFields,
    /// 界面缩放比例（DPI / 96）
    scale: f64,
    /// 窗口所在显示器的 DPI
    dpi: u32,
    /// 两行颜色（新任务 / 有任务）的色相、饱和度、明度；valid 为 false 时隐藏标尺
    hsv_new: Hsv,
    hsv_task: Hsv,
    valid_new: bool,
    valid_task: bool,
    /// 全局亮度 0~100（与「亮度」输入框同步）；valid 为 false 时隐藏标尺
    bright: u8,
    bright_valid: bool,
    /// 正在拖动的调节条（0 无，BAR_* 常量）
    drag_bar: u8,
}

struct AdvState {
    owner: HWND,
    font: isize,
    fields: AdvFields,
}

thread_local! {
    static STATE: RefCell<Option<WinState>> = RefCell::new(None);
    static ADV_STATE: RefCell<Option<AdvState>> = RefCell::new(None);
    /// 当前界面的 DPI 缩放比例（仅 UI 线程使用，供 add() 统一缩放坐标）
    static UI_SCALE: Cell<f64> = Cell::new(1.0);
}

/// 当前打开的设置窗口句柄（0 表示未打开），用于重复点击托盘时激活已有窗口
static OPEN_HWND: AtomicIsize = AtomicIsize::new(0);
/// 正在创建窗口的标记，避免连续点击弹出多个窗口
static OPENING: AtomicBool = AtomicBool::new(false);
/// 当前高级设置窗口句柄
static ADV_HWND: AtomicIsize = AtomicIsize::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn px(v: i32, scale: f64) -> i32 {
    (v as f64 * scale).round() as i32
}

/// 按当前界面缩放比例换算控件矩形（逻辑像素 -> 物理像素）
fn scaled_rect(x: i32, y: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let s = UI_SCALE.with(|c| c.get());
    (px(x, s), px(y, s), px(w, s), px(h, s))
}

/// 主显示器工作区（物理像素，已扣除任务栏）
unsafe fn work_area() -> (i32, i32, i32, i32) {
    let mut rc: RECT = std::mem::zeroed();
    let ok = SystemParametersInfoW(
        SPI_GETWORKAREA,
        0,
        &mut rc as *mut RECT as *mut c_void,
        0,
    );
    if ok != 0 && rc.right > rc.left && rc.bottom > rc.top {
        (rc.left, rc.top, rc.right, rc.bottom)
    } else {
        (
            0,
            0,
            GetSystemMetrics(SM_CXSCREEN),
            GetSystemMetrics(SM_CYSCREEN),
        )
    }
}

/// 给定客户区尺寸（逻辑像素）与 DPI，计算包含标题栏/边框的整窗尺寸（物理像素）
unsafe fn outer_size(client_w: i32, client_h: i32, style: u32, scale: f64, dpi: u32) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: px(client_w, scale),
        bottom: px(client_h, scale),
    };
    let _ = AdjustWindowRectExForDpi(&mut rc, style, 0, 0, dpi);
    ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1))
}

/// 声明 DPI 感知并计算界面缩放比例：
/// 正常情况下 = 显示器 DPI / 96（125%→1.25，200%→2.0）；
/// 若按该比例生成的窗口超出屏幕工作区（小屏 + 高缩放），等比缩小到刚好放下。
unsafe fn dpi_scale_for(client_w: i32, client_h: i32, style: u32) -> (f64, u32) {
    // 已是 DPI 感知进程时再次调用会失败，可忽略
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let dpi = match GetDpiForSystem() {
        0 => 96,
        d => d,
    };
    let mut scale = (dpi as f64 / 96.0).max(1.0);
    let (wl, wt, wr, wb) = work_area();
    let (aw, ah) = ((wr - wl) as f64, (wb - wt) as f64);
    for _ in 0..6 {
        let (ww, wh) = outer_size(client_w, client_h, style, scale, dpi);
        if ww as f64 <= aw && wh as f64 <= ah {
            break;
        }
        let k = ((aw - 8.0) / ww as f64).min((ah - 8.0) / wh as f64);
        let next = (scale * k * 0.995).max(0.6);
        let done = (next - scale).abs() < 0.003;
        scale = next;
        if done {
            break;
        }
    }
    (scale, dpi)
}

/// 解析 "R,G,B" 文本为 COLORREF（0x00BBGGRR）；格式不合法返回 None
fn parse_rgb(s: &str) -> Option<u32> {
    let mut vals: Vec<u8> = Vec::new();
    for part in s.split(|c: char| c == ',' || c == '，' || c == ';' || c == '；' || c.is_whitespace()) {
        let t = part.trim();
        if t.is_empty() {
            continue;
        }
        let v: i32 = t.parse().ok()?;
        vals.push(v.clamp(0, 255) as u8);
    }
    if vals.len() == 3 {
        Some(vals[0] as u32 | ((vals[1] as u32) << 8) | ((vals[2] as u32) << 16))
    } else {
        None
    }
}

/// HSV 转 RGB（h 0~360，s/v 0~1）
fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (u8, u8, u8) {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let hp = h / 60.0;
    let c = v * s;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    (
        ((r + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((g + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((b + m).clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// COLORREF 转 HSV；灰色（无彩色）或纯黑时沿用 prev_h，避免色相跳回红色
fn rgb_to_hsv(cref: u32, prev_h: f64) -> Hsv {
    let r = (cref & 0xFF) as f64 / 255.0;
    let g = ((cref >> 8) & 0xFF) as f64 / 255.0;
    let b = ((cref >> 16) & 0xFF) as f64 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let s = if max <= 0.0 { 0.0 } else { d / max };
    let h = if d <= 0.0 {
        prev_h
    } else if max == r {
        60.0 * (((g - b) / d) % 6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    Hsv { h: ((h % 360.0) + 360.0) % 360.0, s, v: max }
}

/// 调节条槽位 -> 窗口客户区矩形（物理像素）
unsafe fn bar_rect(slot: u8) -> RECT {
    let y = match slot {
        BAR_BRIGHT => BAR_Y_BRIGHT,
        BAR_HUE_NEW => BAR_Y_HUE_NEW,
        BAR_SAT_NEW => BAR_Y_SAT_NEW,
        BAR_HUE_TASK => BAR_Y_HUE_TASK,
        _ => BAR_Y_SAT_TASK,
    };
    let (x, y, w, h) = scaled_rect(BAR_X, y, BAR_W, BAR_H);
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

fn in_rect(rc: &RECT, x: i32, y: i32) -> bool {
    x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
}

unsafe fn hit_bar(x: i32, y: i32) -> Option<u8> {
    for slot in [BAR_BRIGHT, BAR_HUE_NEW, BAR_SAT_NEW, BAR_HUE_TASK, BAR_SAT_TASK] {
        let rc = bar_rect(slot);
        if in_rect(&rc, x, y) {
            return Some(slot);
        }
    }
    None
}

/// 按物理横坐标换算标尺在色条内的比例（0~1）
unsafe fn bar_t(slot: u8, x: i32) -> f64 {
    let rc = bar_rect(slot);
    let scale = UI_SCALE.with(|c| c.get());
    let bw = px(1, scale).max(1);
    let iw = (rc.right - rc.left) - 2 * bw;
    if iw <= 1 {
        return 0.0;
    }
    ((x - (rc.left + bw)) as f64 / (iw - 1) as f64).clamp(0.0, 1.0)
}

/// 失效某条色条；色相条会同时影响本行的饱和度条渐变，一并重绘
unsafe fn invalidate_bar_row(hwnd: HWND, slot: u8) {
    if hwnd == 0 {
        return;
    }
    let pair = match slot {
        BAR_HUE_NEW => Some((BAR_HUE_NEW, BAR_SAT_NEW)),
        BAR_HUE_TASK => Some((BAR_HUE_TASK, BAR_SAT_TASK)),
        _ => None,
    };
    if let Some((a, b)) = pair {
        let ra = bar_rect(a);
        InvalidateRect(hwnd, &ra, 0);
        let rb = bar_rect(b);
        InvalidateRect(hwnd, &rb, 0);
    } else {
        let rc = bar_rect(slot);
        InvalidateRect(hwnd, &rc, 0);
    }
}

/// RGB 输入框内容变化：解析成功则更新 HSV（沿用旧色相），失败则隐藏该行标尺
unsafe fn sync_color_from_edit(hwnd: HWND, edit_id: i32, is_new: bool) {
    let parsed = parse_rgb(&get_text(hwnd, edit_id));
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            let (hsv, valid) = if is_new {
                (&mut st.hsv_new, &mut st.valid_new)
            } else {
                (&mut st.hsv_task, &mut st.valid_task)
            };
            if let Some(cref) = parsed {
                *hsv = rgb_to_hsv(cref, hsv.h);
                *valid = true;
            } else {
                *valid = false;
            }
        }
    });
    invalidate_bar_row(hwnd, if is_new { BAR_HUE_NEW } else { BAR_HUE_TASK });
}

/// 亮度输入框内容变化：解析成功更新亮度条，失败隐藏标尺
unsafe fn sync_bright_from_edit(hwnd: HWND) {
    let parsed = get_text(hwnd, ID_BRIGHT).trim().parse::<i64>().ok();
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            if let Some(v) = parsed {
                st.bright = v.clamp(0, 100) as u8;
                st.bright_valid = true;
            } else {
                st.bright_valid = false;
            }
        }
    });
    invalidate_bar_row(hwnd, BAR_BRIGHT);
}

/// 点击或拖动某条调节条：按横向比例更新对应参数，并写回同步的输入框
unsafe fn pick_bar(hwnd: HWND, slot: u8, x: i32) {
    let t = bar_t(slot, x);
    match slot {
        BAR_BRIGHT => {
            let val = (t * 100.0).round() as u8;
            set_text(hwnd, ID_BRIGHT, &val.to_string());
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.bright = val;
                    st.bright_valid = true;
                }
            });
            invalidate_bar_row(hwnd, slot);
        }
        BAR_HUE_NEW | BAR_SAT_NEW | BAR_HUE_TASK | BAR_SAT_TASK => {
            let is_new = matches!(slot, BAR_HUE_NEW | BAR_SAT_NEW);
            let is_hue = matches!(slot, BAR_HUE_NEW | BAR_HUE_TASK);
            let cur = STATE.with(|s| match s.borrow().as_ref() {
                Some(st) => {
                    let h = if is_new { st.hsv_new } else { st.hsv_task };
                    let ok = if is_new { st.valid_new } else { st.valid_task };
                    // 输入框内容无效时按默认纯色起步
                    if ok {
                        h
                    } else {
                        Hsv { h: h.h, s: 1.0, v: 1.0 }
                    }
                }
                None => Hsv { h: 0.0, s: 1.0, v: 1.0 },
            });
            let mut nv = cur;
            if is_hue {
                nv.h = t * 360.0;
            } else {
                nv.s = t;
            }
            let (r, g, b) = hsv_to_rgb(nv.h, nv.s, nv.v);
            let edit_id = if is_new { ID_COLOR_NEW } else { ID_COLOR_TASK };
            set_text(hwnd, edit_id, &format!("{},{},{}", r, g, b));
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    if is_new {
                        st.hsv_new = nv;
                        st.valid_new = true;
                    } else {
                        st.hsv_task = nv;
                        st.valid_task = true;
                    }
                }
            });
            invalidate_bar_row(hwnd, if is_new { BAR_HUE_NEW } else { BAR_HUE_TASK });
        }
        _ => {}
    }
    UpdateWindow(hwnd);
}

/// 绘制竖向标尺（白芯黑边），t 为 0~1 的位置
unsafe fn draw_marker(hdc: HDC, rc: &RECT, bw: i32, t: f64, scale: f64) {
    let iw = (rc.right - rc.left) - 2 * bw;
    if iw <= 1 {
        return;
    }
    let outer = px(2, scale).max(2);
    let inner = (outer - 1).max(1);
    let pos = rc.left + bw + (t.clamp(0.0, 1.0) * (iw - 1) as f64).round() as i32;
    let lo = rc.left + bw + outer;
    let hi = (rc.right - bw - 1 - outer).max(lo);
    let pos = pos.clamp(lo, hi);
    let mk = |x0: i32, x1: i32| RECT {
        left: x0.clamp(rc.left, rc.right),
        top: rc.top,
        right: x1.clamp(rc.left, rc.right),
        bottom: rc.bottom,
    };
    let black = CreateSolidBrush(0x0000_0000);
    if black != 0 {
        let r = mk(pos - outer, pos + outer + 1);
        FillRect(hdc, &r, black);
        DeleteObject(black);
    }
    let white = CreateSolidBrush(0x00FF_FFFF);
    if white != 0 {
        let r = mk(pos - inner, pos + inner + 1);
        FillRect(hdc, &r, white);
        DeleteObject(white);
    }
}

/// 画一条调节条：按列生成渐变位图 + 标尺 + 边框
unsafe fn draw_bar(
    hdc: HDC,
    rc: RECT,
    bw: i32,
    scale: f64,
    marker: Option<f64>,
    color_at: &dyn Fn(f64) -> (u8, u8, u8),
) {
    let iw = (rc.right - rc.left) - 2 * bw;
    let ih = (rc.bottom - rc.top) - 2 * bw;
    if iw > 0 && ih > 0 {
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of_val(&bmi.bmiHeader) as u32;
        bmi.bmiHeader.biWidth = iw;
        bmi.bmiHeader.biHeight = -ih; // 自顶向下
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(0, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
        if bmp != 0 && !bits.is_null() {
            let data = bits as *mut u8;
            for x in 0..iw {
                let t = if iw > 1 { x as f64 / (iw - 1) as f64 } else { 0.0 };
                let (r, g, b) = color_at(t);
                for y in 0..ih {
                    let off = ((y * iw + x) * 4) as usize;
                    *data.add(off) = b;
                    *data.add(off + 1) = g;
                    *data.add(off + 2) = r;
                    *data.add(off + 3) = 255;
                }
            }
            let mem = CreateCompatibleDC(hdc);
            if mem != 0 {
                let old = SelectObject(mem, bmp);
                BitBlt(hdc, rc.left + bw, rc.top + bw, iw, ih, mem, 0, 0, SRCCOPY);
                SelectObject(mem, old);
                DeleteDC(mem);
            }
            DeleteObject(bmp);
        }
    }
    if let Some(t) = marker {
        draw_marker(hdc, &rc, bw, t, scale);
    }
    let edge = GetSysColorBrush(COLOR_BTNSHADOW);
    if edge != 0 {
        FrameRect(hdc, &rc, edge);
    }
}

/// 绘制全部 5 条调节条：亮度（黑→白）、两行颜色各自的色相条与饱和度条
unsafe fn paint_bars(hdc: HDC) {
    let scale = UI_SCALE.with(|c| c.get());
    let bw = px(1, scale).max(1);
    let (hs_n, ok_n, hs_t, ok_t, bright, ok_b) = STATE.with(|s| match s.borrow().as_ref() {
        Some(st) => (
            st.hsv_new,
            st.valid_new,
            st.hsv_task,
            st.valid_task,
            st.bright,
            st.bright_valid,
        ),
        None => (
            Hsv { h: 0.0, s: 1.0, v: 1.0 },
            false,
            Hsv { h: 0.0, s: 1.0, v: 1.0 },
            false,
            0,
            false,
        ),
    });
    draw_bar(
        hdc,
        bar_rect(BAR_BRIGHT),
        bw,
        scale,
        if ok_b { Some(bright as f64 / 100.0) } else { None },
        &|t| {
            let c = (t * 255.0).round() as u8;
            (c, c, c)
        },
    );
    draw_bar(
        hdc,
        bar_rect(BAR_HUE_NEW),
        bw,
        scale,
        if ok_n { Some(hs_n.h / 360.0) } else { None },
        &|t| hsv_to_rgb(t * 360.0, 1.0, 1.0),
    );
    draw_bar(
        hdc,
        bar_rect(BAR_SAT_NEW),
        bw,
        scale,
        if ok_n { Some(hs_n.s) } else { None },
        &|t| hsv_to_rgb(hs_n.h, t, hs_n.v),
    );
    draw_bar(
        hdc,
        bar_rect(BAR_HUE_TASK),
        bw,
        scale,
        if ok_t { Some(hs_t.h / 360.0) } else { None },
        &|t| hsv_to_rgb(t * 360.0, 1.0, 1.0),
    );
    draw_bar(
        hdc,
        bar_rect(BAR_SAT_TASK),
        bw,
        scale,
        if ok_t { Some(hs_t.s) } else { None },
        &|t| hsv_to_rgb(hs_t.h, t, hs_t.v),
    );
}

// ───────────────────────── 对外入口 ─────────────────────────

/// 在当前线程运行设置窗口（阻塞直到窗口关闭）。
/// 命令行 `--settings` 使用此入口。
pub fn run_settings(cfg_path: PathBuf) -> Result<()> {
    let cfg = Config::load_or_create(&cfg_path)?;
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        if hinst == 0 {
            return Err(anyhow!("获取模块句柄失败"));
        }
        let cls = wide(CLASS_NAME);
        // 窗口图标取自 exe 内嵌资源；若资源缺失（开发期未注入图标）则为 0，系统用默认图标
        let icon_res = APP_ICON_RES_ID as *const u16;
        let hicon = LoadIconW(hinst, icon_res);
        let hicon_sm = LoadImageW(hinst, icon_res, IMAGE_ICON, 16, 16, LR_DEFAULTCOLOR) as isize;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: hicon,
            hCursor: LoadCursorW(0, IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as usize as isize,
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: if hicon_sm != 0 { hicon_sm } else { hicon },
        };
        // 同一进程内重复打开时类已注册，RegisterClassExW 返回 0 属正常
        RegisterClassExW(&wc);

        // 按显示器 DPI 缩放整个界面；窗口尺寸按“包含标题栏和边框”反推，避免底部被裁掉
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let (scale, dpi) = dpi_scale_for(WIN_W, WIN_H, style);
        UI_SCALE.with(|c| c.set(scale));

        let face = wide("Microsoft YaHei UI");
        let font = CreateFontW(
            -px(13, scale), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
        );

        STATE.with(|s| {
            *s.borrow_mut() = Some(WinState {
                cfg_path: cfg_path.clone(),
                cfg: cfg.clone(),
                font,
                adv: AdvFields::from_cfg(&cfg),
                scale,
                dpi,
                hsv_new: Hsv { h: 0.0, s: 1.0, v: 1.0 },
                hsv_task: Hsv { h: 0.0, s: 1.0, v: 1.0 },
                valid_new: false,
                valid_task: false,
                bright: 0,
                bright_valid: false,
                drag_bar: 0,
            })
        });

        let (ww, wh) = outer_size(WIN_W, WIN_H, style, scale, dpi);
        let (wl, wt, wr, wb) = work_area();
        let x = wl + ((wr - wl - ww) / 2).max(0);
        let y = wt + ((wb - wt - wh) / 2).max(0);

        let title = wide("审核任务提醒 · 设置");
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            ww,
            wh,
            0,
            0,
            hinst,
            std::ptr::null(),
        );
        if hwnd == 0 {
            STATE.with(|s| *s.borrow_mut() = None);
            if font != 0 {
                DeleteObject(font);
            }
            return Err(anyhow!("创建设置窗口失败"));
        }

        OPEN_HWND.store(hwnd as isize, Ordering::SeqCst);
        ShowWindow(hwnd, SW_SHOW);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// 隐藏本进程独占的控制台窗口（双击 exe 启动时生效；从 cmd 启动时不隐藏父窗口）
pub fn hide_console_if_owned() {
    unsafe {
        use windows_sys::Win32::System::Console::{
            FreeConsole, GetConsoleProcessList, GetConsoleWindow, SetStdHandle, STD_ERROR_HANDLE,
            STD_OUTPUT_HANDLE,
        };
        let hwnd = GetConsoleWindow();
        let mut pids = [0u32; 4];
        let n = GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32);
        // 仅当只有本进程附着在该控制台时才隐藏，避免把用户的 cmd / 批处理窗口一起隐藏
        if n != 1 {
            return;
        }
        // 经典 conhost：GetConsoleWindow 返回的就是可见窗口
        if hwnd != 0 {
            ShowWindow(hwnd, SW_HIDE);
        }
        // Win11 默认的 Windows Terminal（ConPTY）下，GetConsoleWindow 拿到的不是屏幕上那个
        // 终端窗口，ShowWindow 不起作用。把 stdout/stderr 改绑到 NUL 防止后续 println! 写失败，
        // 再释放本进程独占的控制台：conhost 窗口 / Windows Terminal 标签页会随之关闭。
        if let Ok(null) = std::fs::OpenOptions::new().write(true).open("NUL") {
            use std::os::windows::io::AsRawHandle;
            let h = null.as_raw_handle() as isize;
            SetStdHandle(STD_OUTPUT_HANDLE, h);
            SetStdHandle(STD_ERROR_HANDLE, h);
            std::mem::forget(null);
        }
        FreeConsole();
    }
}

/// 单实例保护：创建命名互斥量，若已存在同名的运行中实例则返回 false。
/// 成功获取时故意不关闭句柄，进程运行期间一直持有锁，进程退出由系统自动释放。
pub fn acquire_single_instance() -> bool {
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let name = wide("Local\\ReviewGuardSingleInstance");
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if h == 0 {
            // 创建失败（极端异常）时放行，避免程序无法启动
            return true;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(h);
            return false;
        }
        true
    }
}

/// 已有实例运行时提示用户：弹出消息框，点击「确定」后关闭
pub fn notify_already_running() {
    // 双击启动时先隐藏本进程的黑色控制台窗口，只保留提示框
    hide_console_if_owned();
    unsafe {
        let text = wide("审核任务提醒已在运行，无需重复启动。\n\n如需修改设置，请右键点击右下角托盘图标，选择「打开设置」。");
        let cap = wide("审核任务提醒");
        MessageBoxW(0, text.as_ptr(), cap.as_ptr(), MB_OK | MB_ICONINFORMATION);
    }
}

/// 在后台线程打开设置窗口（托盘菜单调用，不阻塞托盘事件循环）。
/// 窗口已打开时将其激活到前台，不重复创建。
pub fn open_settings_window(cfg_path: PathBuf) {
    unsafe {
        let existing = OPEN_HWND.load(Ordering::SeqCst);
        if existing != 0 && IsWindow(existing as HWND) != 0 {
            let h = existing as HWND;
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
            return;
        }
        if OPENING.swap(true, Ordering::SeqCst) {
            return;
        }
        std::thread::spawn(move || {
            if let Err(e) = run_settings(cfg_path) {
                let text = wide(&format!("打开设置窗口失败：{}", e));
                let cap = wide("审核任务提醒");
                MessageBoxW(0, text.as_ptr(), cap.as_ptr(), MB_OK | MB_ICONERROR);
            }
            OPENING.store(false, Ordering::SeqCst);
        });
    }
}

// ───────────────────────── 高级设置窗口 ─────────────────────────

unsafe fn open_advanced(owner: HWND) {
    let existing = ADV_HWND.load(Ordering::SeqCst);
    if existing != 0 && IsWindow(existing as HWND) != 0 {
        ShowWindow(existing as HWND, SW_RESTORE);
        SetForegroundWindow(existing as HWND);
        return;
    }
    let fields = STATE.with(|s| match s.borrow().as_ref() {
        Some(st) => st.adv.clone(),
        None => AdvFields::default(),
    });
    let hinst = GetModuleHandleW(std::ptr::null());
    if hinst == 0 {
        return;
    }
    let icon_res = APP_ICON_RES_ID as *const u16;
    let hicon = LoadIconW(hinst, icon_res);
    let cls = wide(ADV_CLASS_NAME);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(adv_wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: hicon,
        hCursor: LoadCursorW(0, IDC_ARROW),
        hbrBackground: (COLOR_BTNFACE + 1) as usize as isize,
        lpszMenuName: std::ptr::null(),
        lpszClassName: cls.as_ptr(),
        hIconSm: LoadImageW(hinst, icon_res, IMAGE_ICON, 16, 16, LR_DEFAULTCOLOR) as isize,
    };
    RegisterClassExW(&wc);

    let face = wide("Microsoft YaHei UI");
    let (scale, dpi) = STATE
        .with(|s| {
            s.borrow()
                .as_ref()
                .map(|st| (st.scale, st.dpi))
                .unwrap_or((1.0, 96))
        });
    UI_SCALE.with(|c| c.set(scale));
    let font = CreateFontW(
        -px(13, scale), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
    );
    ADV_STATE.with(|s| {
        *s.borrow_mut() = Some(AdvState {
            owner,
            font,
            fields,
        })
    });

    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let (ww, wh) = outer_size(ADV_W, ADV_H, style, scale, dpi);
    let (wl, wt, wr, wb) = work_area();
    let x = wl + ((wr - wl - ww) / 2).max(0);
    let y = wt + ((wb - wt - wh) / 2).max(0);
    let title = wide("审核任务提醒 · 高级设置");
    let hwnd = CreateWindowExW(
        0,
        cls.as_ptr(),
        title.as_ptr(),
        style,
        x,
        y,
        ww,
        wh,
        owner,
        0,
        hinst,
        std::ptr::null(),
    );
    if hwnd == 0 {
        let font = ADV_STATE
            .with(|s| s.borrow_mut().take().map(|st| st.font).unwrap_or(0));
        if font != 0 {
            DeleteObject(font);
        }
        return;
    }
    ADV_HWND.store(hwnd as isize, Ordering::SeqCst);
    // 打开高级设置期间禁用主设置窗口（模态效果）
    EnableWindow(owner, 0);
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
}

unsafe fn build_adv_controls(hwnd: HWND, hinst: HINSTANCE, font: isize) {
    add(hwnd, "BUTTON", "按 URL 关键字匹配标签页（不勾选：自动使用审核页或第一个页面）", CHK_STYLE, 24, 16, 520, 22, ADV_ID_CHK_KEYWORD, hinst, font);
    add(hwnd, "STATIC", "URL 关键字", LABEL_STYLE, 24, 48, 140, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 176, 44, 370, 24, ADV_ID_KEYWORD, hinst, font);
    add(hwnd, "STATIC", "留空则与审核页地址一致；一般无需勾选此项", LABEL_STYLE, 176, 72, 370, 20, 0, hinst, font);

    add(hwnd, "BUTTON", "手动指定任务选择器（不勾选：自动识别页面任务列表）", CHK_STYLE, 24, 104, 520, 22, ADV_ID_CHK_SELECTOR, hinst, font);
    add(hwnd, "STATIC", "CSS 选择器", LABEL_STYLE, 24, 136, 140, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 176, 132, 370, 24, ADV_ID_SELECTOR, hinst, font);
    add(hwnd, "STATIC", "任务 ID 属性", LABEL_STYLE, 24, 168, 140, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 176, 164, 370, 24, ADV_ID_IDATTR, hinst, font);
    add(hwnd, "STATIC", "例：li[data-task-id] / .task-item；ID 属性留空则用任务文本作为 ID", LABEL_STYLE, 176, 192, 370, 20, 0, hinst, font);

    add(hwnd, "STATIC", "状态文件", LABEL_STYLE, 24, 228, 140, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 176, 224, 370, 24, ADV_ID_STATEFILE, hinst, font);
    add(hwnd, "STATIC", "浏览器调试端口", LABEL_STYLE, 24, 260, 140, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 176, 256, 100, 24, ADV_ID_CDPPORT, hinst, font);
    add(hwnd, "STATIC", "默认 9222，改端口后需同步启动脚本", LABEL_STYLE, 286, 260, 260, 20, 0, hinst, font);

    add(hwnd, "BUTTON", "确定", BTN_STYLE, 344, 304, 96, 30, ADV_ID_OK, hinst, font);
    add(hwnd, "BUTTON", "取消", BTN_STYLE, 452, 304, 96, 30, ADV_ID_CANCEL, hinst, font);
}

unsafe fn fill_adv_controls(hwnd: HWND, f: &AdvFields) {
    set_check(hwnd, ADV_ID_CHK_KEYWORD, f.use_url_keyword);
    set_text(hwnd, ADV_ID_KEYWORD, &f.url_keyword);
    set_check(hwnd, ADV_ID_CHK_SELECTOR, matches!(f.extract_mode, ExtractMode::Selector));
    set_text(hwnd, ADV_ID_SELECTOR, &f.task_selector);
    set_text(hwnd, ADV_ID_IDATTR, &f.task_id_attr);
    set_text(hwnd, ADV_ID_STATEFILE, &f.state_file);
    set_text(hwnd, ADV_ID_CDPPORT, &f.cdp_port.to_string());
}

unsafe fn save_advanced(hwnd: HWND) -> bool {
    let port_raw = get_text(hwnd, ADV_ID_CDPPORT);
    let port: u16 = match port_raw.trim().parse::<u16>() {
        Ok(v) if v > 0 => v,
        _ => {
            msg_box(
                hwnd,
                &format!(
                    "「浏览器调试端口」需要填写 1~65535 的整数（当前：{}）",
                    port_raw.trim()
                ),
                MB_OK | MB_ICONWARNING,
            );
            return false;
        }
    };
    let use_kw = is_checked(hwnd, ADV_ID_CHK_KEYWORD);
    let kw = get_text(hwnd, ADV_ID_KEYWORD).trim().to_string();
    if use_kw && kw.is_empty() {
        msg_box(
            hwnd,
            "勾选「按 URL 关键字匹配标签页」后，请填写 URL 关键字；或取消勾选改用自动匹配。",
            MB_OK | MB_ICONWARNING,
        );
        return false;
    }
    let manual_sel = is_checked(hwnd, ADV_ID_CHK_SELECTOR);
    let selector = get_text(hwnd, ADV_ID_SELECTOR).trim().to_string();
    if manual_sel && selector.is_empty() {
        msg_box(
            hwnd,
            "勾选「手动指定任务选择器」后，请填写 CSS 选择器；或取消勾选改用自动识别。",
            MB_OK | MB_ICONWARNING,
        );
        return false;
    }
    let mut state_file = get_text(hwnd, ADV_ID_STATEFILE).trim().to_string();
    if state_file.is_empty() {
        state_file = "review-state.json".to_string();
    }
    let fields = AdvFields {
        use_url_keyword: use_kw,
        url_keyword: kw,
        extract_mode: if manual_sel {
            ExtractMode::Selector
        } else {
            ExtractMode::Auto
        },
        task_selector: if manual_sel {
            selector
        } else {
            "auto".to_string()
        },
        task_id_attr: get_text(hwnd, ADV_ID_IDATTR).trim().to_string(),
        state_file,
        cdp_port: port,
    };
    let owner = ADV_STATE
        .with(|s| s.borrow().as_ref().map(|st| st.owner).unwrap_or(0));
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.adv = fields;
        }
    });
    if owner != 0 {
        set_status(owner, "高级设置已更新，点击「保存设置」后生效");
    }
    true
}

unsafe extern "system" fn adv_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let hinst = GetModuleHandleW(std::ptr::null());
            let (font, fields) = ADV_STATE.with(|s| match s.borrow().as_ref() {
                Some(st) => (st.font, Some(st.fields.clone())),
                None => (0, None),
            });
            build_adv_controls(hwnd, hinst, font);
            if let Some(f) = fields {
                fill_adv_controls(hwnd, &f);
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            if code == BN_CLICKED {
                match id {
                    ADV_ID_OK => {
                        if save_advanced(hwnd) {
                            DestroyWindow(hwnd);
                        }
                    }
                    ADV_ID_CANCEL => {
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            let (font, owner) = ADV_STATE.with(|s| {
                s.borrow_mut()
                    .take()
                    .map(|st| (st.font, st.owner))
                    .unwrap_or((0, 0))
            });
            if font != 0 {
                DeleteObject(font);
            }
            ADV_HWND.store(0, Ordering::SeqCst);
            if owner != 0 && IsWindow(owner) != 0 {
                EnableWindow(owner, 1);
                SetForegroundWindow(owner);
            }
            0
        }
        WM_CTLCOLORSTATIC => {
            let hdc: HDC = wparam as HDC;
            SetBkMode(hdc, TRANSPARENT as i32);
            GetSysColorBrush(COLOR_BTNFACE) as LRESULT
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ───────────────────────── 窗口过程 ─────────────────────────

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let (hinst, font, cfg) = STATE.with(|s| match s.borrow().as_ref() {
                Some(st) => (
                    GetModuleHandleW(std::ptr::null()),
                    st.font,
                    Some(st.cfg.clone()),
                ),
                None => (GetModuleHandleW(std::ptr::null()), 0, None),
            });
            build_controls(hwnd, hinst, font);
            if let Some(c) = cfg {
                fill_controls(hwnd, &c);
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            if code == BN_CLICKED {
                match id {
                    ID_RADIO_ANY => {
                        set_check(hwnd, ID_RADIO_ANY, true);
                        set_check(hwnd, ID_RADIO_NEW, false);
                    }
                    ID_RADIO_NEW => {
                        set_check(hwnd, ID_RADIO_NEW, true);
                        set_check(hwnd, ID_RADIO_ANY, false);
                    }
                    ID_PREV_NEW => preview(hwnd, ID_EFFECT_NEW),
                    ID_PREV_TASK => preview(hwnd, ID_EFFECT_TASK),
                    ID_BROWSE_SOUND => choose_sound_file(hwnd),
                    ID_TEST_SOUND => test_sound(hwnd),
                    ID_ADVANCED => open_advanced(hwnd),
                    ID_RESET => fill_controls(hwnd, &Config::default()),
                    ID_SAVE => {
                        if save_from_controls(hwnd) {
                            DestroyWindow(hwnd);
                        }
                    }
                    ID_CANCEL => {
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
            } else if code == EN_CHANGE {
                // RGB 输入框边输入边同步标尺
                match id {
                    ID_COLOR_NEW => sync_color_from_edit(hwnd, ID_COLOR_NEW, true),
                    ID_COLOR_TASK => sync_color_from_edit(hwnd, ID_COLOR_TASK, false),
                    ID_BRIGHT => sync_bright_from_edit(hwnd),
                    _ => {}
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if hdc != 0 {
                paint_bars(hdc);
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as u16 as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
            if let Some(slot) = hit_bar(x, y) {
                STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.drag_bar = slot;
                    }
                });
                SetCapture(hwnd);
                pick_bar(hwnd, slot, x);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEMOVE => {
            let drag = STATE.with(|s| s.borrow().as_ref().map(|st| st.drag_bar).unwrap_or(0));
            if drag != 0 {
                let x = (lparam & 0xFFFF) as u16 as i16 as i32;
                pick_bar(hwnd, drag, x);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONUP => {
            let drag = STATE.with(|s| {
                s.borrow_mut()
                    .as_mut()
                    .map(|st| {
                        let d = st.drag_bar;
                        st.drag_bar = 0;
                        d
                    })
                    .unwrap_or(0)
            });
            if drag != 0 {
                let x = (lparam & 0xFFFF) as u16 as i16 as i32;
                pick_bar(hwnd, drag, x);
                ReleaseCapture();
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CAPTURECHANGED => {
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.drag_bar = 0;
                }
            });
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            let font = STATE.with(|s| {
                s.borrow_mut().take().map(|st| st.font).unwrap_or(0)
            });
            if font != 0 {
                DeleteObject(font);
            }
            OPEN_HWND.store(0, Ordering::SeqCst);
            PostQuitMessage(0);
            0
        }
        WM_CTLCOLORSTATIC => {
            let hdc: HDC = wparam as HDC;
            let ctl = lparam as HWND;
            SetBkMode(hdc, TRANSPARENT as i32);
            if ctl == GetDlgItem(hwnd, ID_FOOTER) {
                SetTextColor(hdc, FOOTER_COLOR);
            }
            GetSysColorBrush(COLOR_BTNFACE) as LRESULT
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ───────────────────────── 控件创建与读写 ─────────────────────────

unsafe fn add(
    parent: HWND,
    class: &str,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    hinst: HINSTANCE,
    font: isize,
) -> HWND {
    let cls = wide(class);
    let txt = wide(text);
    let (x, y, w, h) = scaled_rect(x, y, w, h);
    let hwnd = CreateWindowExW(
        0,
        cls.as_ptr(),
        txt.as_ptr(),
        style,
        x,
        y,
        w,
        h,
        parent,
        id as isize,
        hinst,
        std::ptr::null(),
    );
    if hwnd != 0 && font != 0 {
        SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
    }
    hwnd
}

unsafe fn build_controls(hwnd: HWND, hinst: HINSTANCE, font: isize) {
    // ── 左列：提示方式 ──
    add(hwnd, "STATIC", "提示方式（可多选）", LABEL_STYLE, 24, 14, 300, 20, 0, hinst, font);
    add(hwnd, "BUTTON", "声音提示（wav / mp3 或内置提示音）", CHK_STYLE, 40, 42, 400, 22, ID_CHK_SOUND, hinst, font);
    add(hwnd, "BUTTON", "桌面系统通知", CHK_STYLE, 40, 70, 400, 22, ID_CHK_NOTIFY, hinst, font);
    add(hwnd, "BUTTON", "托盘图标高亮（有任务时变红并显示数量）", CHK_STYLE, 40, 98, 400, 22, ID_CHK_TRAY, hinst, font);
    add(hwnd, "BUTTON", "ESP32 灯带（无任务时全黑）", CHK_STYLE, 40, 126, 400, 22, ID_CHK_SERIAL, hinst, font);
    add(hwnd, "BUTTON", "打断屏幕保护", CHK_STYLE, 40, 154, 190, 22, ID_CHK_SCREENSAVER, hinst, font);
    add(hwnd, "BUTTON", "打断屏幕省电（亮起屏幕）", CHK_STYLE, 240, 154, 230, 22, ID_CHK_WAKE_SCREEN, hinst, font);

    // ── 左列：浏览器与监测 ──
    add(hwnd, "STATIC", "浏览器与监测", LABEL_STYLE, 24, 188, 300, 20, 0, hinst, font);
    add(hwnd, "STATIC", "审核页地址", LABEL_STYLE, 24, 220, 122, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 152, 216, 270, 24, ID_START_URL, hinst, font);
    add(hwnd, "STATIC", "浏览器", LABEL_STYLE, 24, 252, 122, 20, 0, hinst, font);
    add(hwnd, "COMBOBOX", "", COMBO_STYLE, 152, 248, 170, 200, ID_BROWSER_KIND, hinst, font);
    add(hwnd, "BUTTON", "启动程序时自动打开调试浏览器并进入审核页", CHK_STYLE, 40, 280, 420, 22, ID_CHK_AUTOLAUNCH, hinst, font);
    add(hwnd, "BUTTON", "启动后隐藏程序窗口（只保留托盘图标）", CHK_STYLE, 40, 308, 420, 22, ID_CHK_HIDE_WINDOW, hinst, font);
    add(hwnd, "BUTTON", "开机自动启动（登录 Windows 后自动运行本程序）", CHK_STYLE, 40, 336, 420, 22, ID_CHK_AUTOSTART, hinst, font);

    add(hwnd, "STATIC", "提醒规则", LABEL_STYLE, 24, 364, 300, 20, 0, hinst, font);
    add(hwnd, "STATIC", "刷新间隔（秒）", LABEL_STYLE, 24, 390, 122, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 152, 386, 80, 24, ID_INTERVAL, hinst, font);
    add(hwnd, "STATIC", "新任务灯熄灭（秒）", LABEL_STYLE, 248, 390, 134, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 386, 386, 56, 24, ID_NEW_LIGHT_SECS, hinst, font);
    add(hwnd, "STATIC", "触发模式", LABEL_STYLE, 24, 418, 122, 20, 0, hinst, font);
    add(hwnd, "BUTTON", "有任务就提醒", RADIO_STYLE | WS_GROUP, 152, 416, 130, 22, ID_RADIO_ANY, hinst, font);
    add(hwnd, "BUTTON", "有新增任务才提醒", RADIO_STYLE, 288, 416, 170, 22, ID_RADIO_NEW, hinst, font);

    add(hwnd, "STATIC", "任务识别", LABEL_STYLE, 24, 444, 122, 20, 0, hinst, font);
    add(hwnd, "BUTTON", "高级设置…", BTN_STYLE, 152, 440, 110, 26, ID_ADVANCED, hinst, font);
    add(hwnd, "STATIC", "自动识别任务列表（无需填写选择器；识别不准可在高级设置中指定）", LABEL_STYLE, 24, 474, 430, 20, 0, hinst, font);

    // ── 右列：ESP32 灯带 ──
    add(hwnd, "STATIC", "ESP32 灯带（WS2812B）", LABEL_STYLE, 470, 14, 300, 20, 0, hinst, font);
    add(hwnd, "STATIC", "灯珠数量", LABEL_STYLE, 470, 42, 84, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 558, 38, 48, 24, ID_LED_COUNT, hinst, font);
    add(hwnd, "STATIC", "亮度", LABEL_STYLE, 620, 42, 40, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 664, 38, 44, 24, ID_BRIGHT, hinst, font);
    // 亮度条 (BAR_X, BAR_Y_BRIGHT, BAR_W, BAR_H) 及以下各色条均由窗口自绘（见 paint_bars）
    add(hwnd, "STATIC", "新任务灯效", LABEL_STYLE, 470, 72, 140, 20, 0, hinst, font);
    add(hwnd, "COMBOBOX", "", COMBO_STYLE, 626, 68, 160, 220, ID_EFFECT_NEW, hinst, font);
    add(hwnd, "BUTTON", "预览", BTN_STYLE, 794, 68, 70, 24, ID_PREV_NEW, hinst, font);
    add(hwnd, "STATIC", "有任务灯效", LABEL_STYLE, 470, 102, 140, 20, 0, hinst, font);
    add(hwnd, "COMBOBOX", "", COMBO_STYLE, 626, 98, 160, 220, ID_EFFECT_TASK, hinst, font);
    add(hwnd, "BUTTON", "预览", BTN_STYLE, 794, 98, 70, 24, ID_PREV_TASK, hinst, font);
    add(hwnd, "STATIC", "新任务颜色 R,G,B", LABEL_STYLE, 470, 132, 150, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 626, 128, COLOR_EDIT_W, 24, ID_COLOR_NEW, hinst, font);
    add(hwnd, "STATIC", "新任务饱和度", LABEL_STYLE, 470, 162, 150, 20, 0, hinst, font);
    add(hwnd, "STATIC", "有任务颜色 R,G,B", LABEL_STYLE, 470, 192, 150, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 626, 188, COLOR_EDIT_W, 24, ID_COLOR_TASK, hinst, font);
    add(hwnd, "STATIC", "有任务饱和度", LABEL_STYLE, 470, 222, 150, 20, 0, hinst, font);
    add(hwnd, "STATIC", "帧间隔（毫秒）", LABEL_STYLE, 470, 252, 150, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 626, 248, 70, 24, ID_SPEED, hinst, font);
    add(hwnd, "STATIC", "串口", LABEL_STYLE, 470, 282, 150, 20, 0, hinst, font);
    add(hwnd, "COMBOBOX", "", COMBO_STYLE, 626, 278, 150, 240, ID_SERIAL_PORT, hinst, font);
    add(hwnd, "STATIC", "波特率", LABEL_STYLE, 470, 312, 150, 20, 0, hinst, font);
    add(hwnd, "COMBOBOX", "", COMBO_STYLE, 626, 308, 150, 240, ID_BAUD, hinst, font);

    // ── 右列：声音与通知 ──
    add(hwnd, "STATIC", "声音与通知", LABEL_STYLE, 470, 346, 300, 20, 0, hinst, font);
    add(hwnd, "STATIC", "音频文件", LABEL_STYLE, 470, 378, 150, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 626, 374, 216, 24, ID_SOUND_FILE, hinst, font);
    add(hwnd, "BUTTON", "选择…", BTN_STYLE, 848, 374, 58, 24, ID_BROWSE_SOUND, hinst, font);
    add(hwnd, "STATIC", "留空用内置提示音，支持 wav / mp3", LABEL_STYLE, 626, 400, 290, 20, 0, hinst, font);
    add(hwnd, "STATIC", "音量（0~1）", LABEL_STYLE, 470, 428, 150, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 626, 424, 80, 24, ID_VOLUME, hinst, font);
    add(hwnd, "BUTTON", "测试声音", BTN_STYLE, 720, 424, 96, 24, ID_TEST_SOUND, hinst, font);
    add(hwnd, "STATIC", "通知标题", LABEL_STYLE, 470, 458, 150, 20, 0, hinst, font);
    add(hwnd, "EDIT", "", EDIT_STYLE, 626, 454, 280, 24, ID_NOTIF_TITLE, hinst, font);

    // ── 底部：状态与操作按钮 ──
    add(hwnd, "STATIC", STATUS_HINT, LABEL_STYLE, 24, 505, 640, 20, ID_STATUS, hinst, font);
    add(hwnd, "BUTTON", "恢复默认", BTN_STYLE, 586, 535, 96, 32, ID_RESET, hinst, font);
    add(hwnd, "BUTTON", "保存设置", BTN_STYLE, 696, 535, 96, 32, ID_SAVE, hinst, font);
    add(hwnd, "BUTTON", "取消", BTN_STYLE, 806, 535, 96, 32, ID_CANCEL, hinst, font);
    add(hwnd, "STATIC", FOOTER_TEXT, LABEL_STYLE | SS_CENTER_STYLE, 24, 580, 892, 20, ID_FOOTER, hinst, font);

    // 灯效下拉项（顺序与 EFFECTS 一致，索引即 EFFECTS 下标）
    for (_name, desc) in EFFECTS {
        let s = desc.to_string();
        let w = wide(&s);
        SendMessageW(GetDlgItem(hwnd, ID_EFFECT_NEW), CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        SendMessageW(GetDlgItem(hwnd, ID_EFFECT_TASK), CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }

    // 浏览器下拉框
    let kind_combo = GetDlgItem(hwnd, ID_BROWSER_KIND);
    for label in BROWSER_LABELS {
        combo_add(kind_combo, label);
    }

    // 串口下拉：枚举当前系统串口；波特率下拉：常见速率
    populate_port_combo(hwnd);
    let baud_combo = GetDlgItem(hwnd, ID_BAUD);
    for rate in BAUD_RATES {
        let w = wide(&rate.to_string());
        SendMessageW(baud_combo, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
}

unsafe fn set_text(hwnd: HWND, id: i32, text: &str) {
    let w = wide(text);
    SetDlgItemTextW(hwnd, id, w.as_ptr());
}

unsafe fn get_text(hwnd: HWND, id: i32) -> String {
    let h = GetDlgItem(hwnd, id);
    if h == 0 {
        return String::new();
    }
    let len = GetWindowTextLengthW(h);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

unsafe fn set_check(hwnd: HWND, id: i32, on: bool) {
    let h = GetDlgItem(hwnd, id);
    if h != 0 {
        SendMessageW(h, BM_SETCHECK, if on { 1 } else { 0 }, 0);
    }
}

unsafe fn is_checked(hwnd: HWND, id: i32) -> bool {
    let h = GetDlgItem(hwnd, id);
    h != 0 && SendMessageW(h, BM_GETCHECK, 0, 0) == 1
}

// ───────────────────────── 下拉框与文件选择 ─────────────────────────

/// 枚举本机串口：读取注册表 HKLM\HARDWARE\DEVICEMAP\SERIALCOMM（值与 USB 转串口驱动一致）
fn list_serial_ports() -> Vec<String> {
    let mut ports: Vec<String> = Vec::new();
    unsafe {
        let sub = wide("HARDWARE\\DEVICEMAP\\SERIALCOMM");
        let mut hkey: HKEY = 0;
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return ports;
        }
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let mut data_buf = [0u8; 512];
            let mut data_len = data_buf.len() as u32;
            let mut ty = 0u32;
            let r = RegEnumValueW(
                hkey,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null(),
                &mut ty,
                data_buf.as_mut_ptr(),
                &mut data_len,
            );
            if r != 0 {
                break;
            }
            idx += 1;
            let units: Vec<u16> = data_buf[..(data_len as usize) / 2 * 2]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let s = String::from_utf16_lossy(&units)
                .trim_matches('\0')
                .trim()
                .to_string();
            if !s.is_empty() && !ports.contains(&s) {
                ports.push(s);
            }
        }
        RegCloseKey(hkey);
    }
    ports.sort_by_key(|p| {
        p.trim_start_matches("COM")
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    });
    ports
}

unsafe fn combo_add(h: HWND, text: &str) -> isize {
    let w = wide(text);
    SendMessageW(h, CB_ADDSTRING, 0, w.as_ptr() as LPARAM)
}

unsafe fn combo_text_by_id(h: HWND) -> String {
    if h == 0 {
        return String::new();
    }
    let idx = SendMessageW(h, CB_GETCURSEL, 0, 0);
    if idx < 0 {
        return String::new();
    }
    let len = SendMessageW(h, CB_GETLBTEXTLEN, idx as usize, 0);
    if len < 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    SendMessageW(h, CB_GETLBTEXT, idx as usize, buf.as_mut_ptr() as LPARAM);
    String::from_utf16_lossy(&buf[..len as usize])
}

unsafe fn populate_port_combo(hwnd: HWND) {
    let h = GetDlgItem(hwnd, ID_SERIAL_PORT);
    if h == 0 {
        return;
    }
    SendMessageW(h, CB_RESETCONTENT, 0, 0);
    combo_add(h, PORT_PLACEHOLDER);
    for p in list_serial_ports() {
        combo_add(h, &p);
    }
}

unsafe fn combo_item_text(h: HWND, idx: isize) -> String {
    let len = SendMessageW(h, CB_GETLBTEXTLEN, idx as usize, 0);
    if len < 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    SendMessageW(h, CB_GETLBTEXT, idx as usize, buf.as_mut_ptr() as LPARAM);
    String::from_utf16_lossy(&buf[..len as usize])
}

/// 在下拉项中查找文本；串口名比较忽略大小写（兼容配置里手写的 com7）
unsafe fn combo_find(h: HWND, text: &str, ignore_case: bool) -> isize {
    let n = SendMessageW(h, CB_GETCOUNT, 0, 0);
    for i in 0..n {
        let s = combo_item_text(h, i);
        if (ignore_case && s.eq_ignore_ascii_case(text)) || s == text {
            return i;
        }
    }
    -1
}

unsafe fn select_port(hwnd: HWND, port: &str) {
    let h = GetDlgItem(hwnd, ID_SERIAL_PORT);
    if h == 0 {
        return;
    }
    let port = port.trim();
    let mut idx = combo_find(h, port, true);
    if idx < 0 {
        // 配置里的串口不在当前枚举结果中（设备未插入或手工填写），补入列表
        let text = if port.is_empty() { PORT_PLACEHOLDER } else { port };
        idx = combo_add(h, text);
        if idx < 0 {
            idx = 0;
        }
    }
    SendMessageW(h, CB_SETCURSEL, idx as usize, 0);
}

unsafe fn combo_port(hwnd: HWND) -> String {
    let s = combo_text_by_id(GetDlgItem(hwnd, ID_SERIAL_PORT));
    if s == PORT_PLACEHOLDER {
        String::new()
    } else {
        s
    }
}

unsafe fn select_baud(hwnd: HWND, baud: u32) {
    let h = GetDlgItem(hwnd, ID_BAUD);
    if h == 0 {
        return;
    }
    let s = baud.to_string();
    let w = wide(&s);
    let mut idx = SendMessageW(h, CB_FINDSTRINGEXACT, usize::MAX, w.as_ptr() as LPARAM);
    if idx < 0 && baud > 0 {
        idx = combo_add(h, &s);
    }
    if idx >= 0 {
        SendMessageW(h, CB_SETCURSEL, idx as usize, 0);
    }
}

unsafe fn combo_u32(hwnd: HWND, id: i32, name: &str, err: &mut Option<String>) -> u32 {
    let raw = combo_text_by_id(GetDlgItem(hwnd, id));
    match raw.trim().parse::<u32>() {
        Ok(v) => v,
        Err(_) => {
            if err.is_none() {
                *err = Some(format!("「{}」需要选择或填写一个有效数值（当前：{}）", name, raw.trim()));
            }
            0
        }
    }
}

/// 弹出系统「打开文件」对话框选择提示音（wav / mp3）
unsafe fn choose_sound_file(hwnd: HWND) {
    let mut buf = [0u16; 1024];
    let cur = get_text(hwnd, ID_SOUND_FILE);
    let cur_w = wide(&cur);
    let n = cur_w.len().min(buf.len() - 1);
    buf[..n].copy_from_slice(&cur_w[..n]);

    let mut filter: Vec<u16> = Vec::new();
    for part in [
        "音频文件 (*.wav;*.mp3)",
        "*.wav;*.mp3",
        "所有文件 (*.*)",
        "*.*",
    ] {
        filter.extend(part.encode_utf16());
        filter.push(0);
    }
    filter.push(0);

    let title = wide("选择提示音文件");
    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    if GetOpenFileNameW(&mut ofn) != 0 {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let path = String::from_utf16_lossy(&buf[..end]);
        if !path.is_empty() {
            set_text(hwnd, ID_SOUND_FILE, &path);
            set_status(hwnd, &format!("已选择音频文件：{}", path));
        }
    }
}

/// 「测试声音」：按界面上当前（尚未保存）的音频文件与音量试听一次；失败原因直接弹窗
unsafe fn test_sound(hwnd: HWND) {
    let file = get_text(hwnd, ID_SOUND_FILE).trim().to_string();
    let mut err: Option<String> = None;
    let volume = parse_f64(hwnd, ID_VOLUME, "音量", &mut err).clamp(0.0, 1.0);
    if let Some(e) = err {
        set_status(hwnd, &format!("试听失败：{}", e));
        msg_box(hwnd, &format!("试听失败：\n{}", e), MB_OK | MB_ICONWARNING);
        return;
    }
    let base_dir = STATE.with(|s| {
        s.borrow()
            .as_ref()
            .map(|st| st.cfg.base_dir.clone())
            .unwrap_or_else(|| PathBuf::from("."))
    });
    let sc = SoundConfig { enabled: true, file, volume };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(crate::notify::sound::SoundPlayer::test_play(&sc, &base_dir));
    });
    // 设备打开/文件解码失败通常很快返回；超过 600ms 视为已正常开始播放
    match rx.recv_timeout(std::time::Duration::from_millis(600)) {
        Ok(Ok(())) => set_status(hwnd, "试听完成"),
        Ok(Err(e)) => {
            set_status(hwnd, &format!("试听失败：{}", e));
            msg_box(hwnd, &format!("试听失败：\n{}", e), MB_OK | MB_ICONWARNING);
        }
        Err(_) => set_status(hwnd, "正在试听当前提示音…"),
    }
}

unsafe fn set_combo(hwnd: HWND, id: i32, effect: &str) {
    let h = GetDlgItem(hwnd, id);
    if h == 0 {
        return;
    }
    let idx = EFFECTS.iter().position(|(n, _)| *n == effect).unwrap_or(0);
    SendMessageW(h, CB_SETCURSEL, idx, 0);
}

unsafe fn combo_effect(hwnd: HWND, id: i32) -> String {
    let h = GetDlgItem(hwnd, id);
    if h == 0 {
        return String::new();
    }
    let idx = SendMessageW(h, CB_GETCURSEL, 0, 0);
    if idx < 0 || idx as usize >= EFFECTS.len() {
        return String::new();
    }
    EFFECTS[idx as usize].0.to_string()
}

unsafe fn select_browser(hwnd: HWND, kind: &str) {
    let h = GetDlgItem(hwnd, ID_BROWSER_KIND);
    if h == 0 {
        return;
    }
    let k = kind.trim().to_ascii_lowercase();
    let idx = BROWSER_KINDS
        .iter()
        .position(|x| *x == k)
        .unwrap_or(0);
    SendMessageW(h, CB_SETCURSEL, idx, 0);
}

unsafe fn combo_browser(hwnd: HWND) -> String {
    let h = GetDlgItem(hwnd, ID_BROWSER_KIND);
    if h == 0 {
        return "auto".to_string();
    }
    let idx = SendMessageW(h, CB_GETCURSEL, 0, 0);
    if idx < 0 {
        return "auto".to_string();
    }
    BROWSER_KINDS
        .get(idx as usize)
        .copied()
        .unwrap_or("auto")
        .to_string()
}

unsafe fn fill_controls(hwnd: HWND, c: &Config) {
    set_check(hwnd, ID_CHK_SOUND, c.alerts.sound.enabled);
    set_check(hwnd, ID_CHK_NOTIFY, c.alerts.notification.enabled);
    set_check(hwnd, ID_CHK_TRAY, c.alerts.tray.enabled);
    set_check(hwnd, ID_CHK_SERIAL, c.alerts.serial.enabled);
    set_check(hwnd, ID_CHK_SCREENSAVER, c.alerts.screensaver.enabled);
    set_check(hwnd, ID_CHK_WAKE_SCREEN, c.alerts.wake_screen.enabled);
    let any = matches!(c.monitor.trigger_mode, TriggerMode::Any);
    set_check(hwnd, ID_RADIO_ANY, any);
    set_check(hwnd, ID_RADIO_NEW, !any);

    set_text(hwnd, ID_INTERVAL, &c.monitor.refresh_interval_secs.to_string());
    set_text(hwnd, ID_NEW_LIGHT_SECS, &c.led.new_light_secs.to_string());
    set_text(hwnd, ID_START_URL, &c.browser.start_url);
    select_browser(hwnd, &c.browser.browser);
    set_check(hwnd, ID_CHK_AUTOLAUNCH, c.browser.auto_launch);
    set_check(hwnd, ID_CHK_HIDE_WINDOW, c.ui.hide_window);
    set_check(hwnd, ID_CHK_AUTOSTART, c.ui.autostart);

    set_text(hwnd, ID_LED_COUNT, &c.led.count.to_string());
    set_text(hwnd, ID_BRIGHT, &c.led.brightness.to_string());
    set_combo(hwnd, ID_EFFECT_NEW, &c.led.effect_new);
    set_combo(hwnd, ID_EFFECT_TASK, &c.led.effect_task);
    set_text(hwnd, ID_COLOR_NEW, &c.led.new_color);
    set_text(hwnd, ID_COLOR_TASK, &c.led.task_color);
    sync_color_from_edit(hwnd, ID_COLOR_NEW, true);
    sync_color_from_edit(hwnd, ID_COLOR_TASK, false);
    sync_bright_from_edit(hwnd);
    set_text(hwnd, ID_SPEED, &c.led.step_delay_ms.to_string());
    select_port(hwnd, &c.serial.port);
    select_baud(hwnd, c.serial.baud_rate);

    set_text(hwnd, ID_SOUND_FILE, &c.alerts.sound.file);
    set_text(hwnd, ID_VOLUME, &format!("{}", c.alerts.sound.volume));
    set_text(hwnd, ID_NOTIF_TITLE, &c.alerts.notification.title);

    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.adv = AdvFields::from_cfg(c);
        }
    });
}

unsafe fn set_status(hwnd: HWND, text: &str) {
    set_text(hwnd, ID_STATUS, text);
}

unsafe fn msg_box(hwnd: HWND, text: &str, flags: u32) {
    let t = wide(text);
    let cap = wide("审核任务提醒");
    MessageBoxW(hwnd, t.as_ptr(), cap.as_ptr(), flags);
}

// ───────────────────────── 数值解析 ─────────────────────────

unsafe fn parse_i64(hwnd: HWND, id: i32, name: &str, err: &mut Option<String>) -> i64 {
    let raw = get_text(hwnd, id);
    match raw.trim().parse::<i64>() {
        Ok(v) => v,
        Err(_) => {
            if err.is_none() {
                *err = Some(format!("「{}」需要填写整数（当前内容：{}）", name, raw.trim()));
            }
            0
        }
    }
}

unsafe fn parse_f64(hwnd: HWND, id: i32, name: &str, err: &mut Option<String>) -> f64 {
    let raw = get_text(hwnd, id);
    match raw.trim().parse::<f64>() {
        Ok(v) => v,
        Err(_) => {
            if err.is_none() {
                *err = Some(format!("「{}」需要填写数字（当前内容：{}）", name, raw.trim()));
            }
            0.0
        }
    }
}

unsafe fn read_led(hwnd: HWND, err: &mut Option<String>) -> LedConfig {
    let mut led = LedConfig::default();
    led.count = parse_i64(hwnd, ID_LED_COUNT, "灯珠数量", err).max(0) as usize;
    led.brightness = parse_i64(hwnd, ID_BRIGHT, "亮度", err).clamp(0, 255) as u8;
    led.step_delay_ms = parse_i64(hwnd, ID_SPEED, "帧间隔", err).max(0) as u64;
    led.effect_new = combo_effect(hwnd, ID_EFFECT_NEW);
    led.effect_task = combo_effect(hwnd, ID_EFFECT_TASK);
    led.new_color = get_text(hwnd, ID_COLOR_NEW).trim().to_string();
    led.task_color = get_text(hwnd, ID_COLOR_TASK).trim().to_string();
    let secs = parse_i64(hwnd, ID_NEW_LIGHT_SECS, "新任务灯熄灭（秒）", err);
    if !(0..=86_400).contains(&secs) && err.is_none() {
        *err = Some("「新任务灯熄灭（秒）」需在 0~86400 之间（0 表示不自动熄灭）".to_string());
    }
    led.new_light_secs = secs.clamp(0, 86_400) as u64;
    led
}

unsafe fn collect(hwnd: HWND) -> std::result::Result<Config, String> {
    let mut err: Option<String> = None;
    let mut cfg = Config::default();

    cfg.alerts.sound.enabled = is_checked(hwnd, ID_CHK_SOUND);
    cfg.alerts.sound.file = get_text(hwnd, ID_SOUND_FILE).trim().to_string();
    cfg.alerts.sound.volume = parse_f64(hwnd, ID_VOLUME, "音量", &mut err).clamp(0.0, 1.0);

    cfg.alerts.notification.enabled = is_checked(hwnd, ID_CHK_NOTIFY);
    let title = get_text(hwnd, ID_NOTIF_TITLE).trim().to_string();
    cfg.alerts.notification.title = if title.is_empty() {
        "审核任务提醒".to_string()
    } else {
        title
    };
    cfg.alerts.tray.enabled = is_checked(hwnd, ID_CHK_TRAY);
    cfg.alerts.serial.enabled = is_checked(hwnd, ID_CHK_SERIAL);
    cfg.alerts.screensaver.enabled = is_checked(hwnd, ID_CHK_SCREENSAVER);
    cfg.alerts.wake_screen.enabled = is_checked(hwnd, ID_CHK_WAKE_SCREEN);

    cfg.monitor.refresh_interval_secs =
        parse_i64(hwnd, ID_INTERVAL, "刷新间隔", &mut err).max(0) as u64;
    cfg.monitor.trigger_mode = if is_checked(hwnd, ID_RADIO_ANY) {
        TriggerMode::Any
    } else {
        TriggerMode::New
    };

    cfg.browser.start_url = get_text(hwnd, ID_START_URL).trim().to_string();
    cfg.browser.browser = combo_browser(hwnd);
    cfg.browser.auto_launch = is_checked(hwnd, ID_CHK_AUTOLAUNCH);
    cfg.ui.hide_window = is_checked(hwnd, ID_CHK_HIDE_WINDOW);
    cfg.ui.autostart = is_checked(hwnd, ID_CHK_AUTOSTART);

    // 高级设置（一般无需改动）：来自高级设置窗口的结果
    let adv = STATE.with(|s| match s.borrow().as_ref() {
        Some(st) => st.adv.clone(),
        None => AdvFields::default(),
    });
    cfg.browser.use_url_keyword = adv.use_url_keyword;
    cfg.browser.url_keyword = if adv.use_url_keyword {
        adv.url_keyword.trim().to_string()
    } else {
        String::new()
    };
    cfg.browser.cdp_port = adv.cdp_port;
    cfg.monitor.extract_mode = adv.extract_mode;
    cfg.monitor.task_selector = if matches!(adv.extract_mode, ExtractMode::Selector) {
        adv.task_selector.trim().to_string()
    } else {
        "auto".to_string()
    };
    cfg.monitor.task_id_attr = adv.task_id_attr.trim().to_string();
    cfg.monitor.state_file = if adv.state_file.trim().is_empty() {
        "review-state.json".to_string()
    } else {
        adv.state_file.trim().to_string()
    };

    cfg.serial.port = combo_port(hwnd);
    cfg.serial.baud_rate = combo_u32(hwnd, ID_BAUD, "波特率", &mut err).min(9_000_000);

    cfg.led = read_led(hwnd, &mut err);

    if let Some(e) = err {
        return Err(e);
    }
    Ok(cfg)
}

// ───────────────────────── 保存与预览 ─────────────────────────

macro_rules! cfg_path_of {
    () => {
        STATE.with(|s| s.borrow().as_ref().map(|st| st.cfg_path.clone()))
    };
}

unsafe fn save_from_controls(hwnd: HWND) -> bool {
    let Some(cfg_path) = cfg_path_of!() else {
        return false;
    };
    let mut cfg = match collect(hwnd) {
        Ok(c) => c,
        Err(e) => {
            set_status(hwnd, &format!("保存失败：{}", e));
            msg_box(hwnd, &format!("保存失败：\n{}", e), MB_OK | MB_ICONWARNING);
            return false;
        }
    };
    cfg.base_dir = cfg_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    if let Err(e) = cfg.validate() {
        let text = format!("配置校验失败：\n{}", e);
        set_status(hwnd, "保存失败：配置校验未通过");
        msg_box(hwnd, &text, MB_OK | MB_ICONWARNING);
        return false;
    }
    match cfg.save(&cfg_path) {
        Ok(()) => {
            // 同步系统开机启动项（注册表 Run）
            match crate::autostart::sync_current(cfg.ui.autostart, &cfg_path) {
                Ok(()) => {
                    set_status(hwnd, "已保存");
                    msg_box(
                        hwnd,
                        "已保存。运行中的程序会自动重新加载配置。",
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
                Err(e) => {
                    set_status(hwnd, "配置已保存，但开机启动设置失败");
                    msg_box(
                        hwnd,
                        &format!(
                            "配置已保存，但{}开机启动失败：\n{}",
                            if cfg.ui.autostart { "设置" } else { "取消" },
                            e
                        ),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
            true
        }
        Err(e) => {
            set_status(hwnd, "保存失败：写入配置文件出错");
            msg_box(hwnd, &format!("保存失败：\n{}", e), MB_OK | MB_ICONERROR);
            false
        }
    }
}

unsafe fn preview(hwnd: HWND, combo_id: i32) {
    let effect = combo_effect(hwnd, combo_id);
    if effect.is_empty() {
        set_status(hwnd, "请先选择要预览的灯效");
        return;
    }
    let desc = EFFECTS
        .iter()
        .find(|(n, _)| *n == effect)
        .map(|(_, d)| *d)
        .unwrap_or("");

    // 读取界面当前灯带参数（数量/亮度/颜色/帧间隔），预览时随 CFG 一并下发
    let mut err: Option<String> = None;
    let led_cfg = read_led(hwnd, &mut err);
    if let Some(e) = err {
        set_status(hwnd, &format!("预览失败：{}", e));
        msg_box(hwnd, &format!("预览失败：\n{}", e), MB_OK | MB_ICONWARNING);
        return;
    }

    // 预览「新任务灯效」时用新任务颜色，预览「有任务灯效」时用有任务颜色
    let role = if combo_id == ID_EFFECT_NEW { "new" } else { "task" };

    // 1) 若同进程的监控线程已占用串口，直接复用它发送（CFG + TEST）
    if serial::send_preview(&effect, &led_cfg, role) {
        set_status(
            hwnd,
            &format!("已发送预览：{}（{}），约 4 秒后自动恢复", effect, desc),
        );
        return;
    }

    // 2) 独立 `--settings` 模式：按界面上当前的串口/灯带参数临时打开串口发送
    let mut err: Option<String> = None;
    let serial_cfg = crate::config::SerialConfig {
        port: combo_port(hwnd),
        baud_rate: combo_u32(hwnd, ID_BAUD, "波特率", &mut err).min(9_000_000),
        reconnect_interval_secs: 5,
    };
    if let Some(e) = err {
        set_status(hwnd, &format!("预览失败：{}", e));
        msg_box(hwnd, &format!("预览失败：\n{}", e), MB_OK | MB_ICONWARNING);
        return;
    }
    match serial::preview_effect(&serial_cfg, &led_cfg, &effect, role) {
        Ok(()) => set_status(
            hwnd,
            &format!("已发送预览：{}（{}），约 4 秒后自动恢复", effect, desc),
        ),
        Err(e) => {
            set_status(hwnd, &format!("预览发送失败：{}", e));
            let text = format!(
                "预览发送失败：\n{}\n\n请检查：\n· 「ESP32 灯带」已勾选启用，串口填写正确（如 COM3）\n· 灯带已上电、USB 数据线已连接\n· 若托盘程序正在运行并占用了该串口，请从托盘菜单「打开设置」来预览",
                e
            );
            msg_box(hwnd, &text, MB_OK | MB_ICONWARNING);
        }
    }
}
