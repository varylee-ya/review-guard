//! 屏幕相关提示通道：打断屏幕保护 / 打断屏幕省电（亮起屏幕）
//!
//! 由提醒触发时调用（具体时机由触发模式决定：
//!   any = 每次检测到有待审核任务；new = 只有出现新增待审核任务）。
//!
//! Windows 下通过模拟键鼠输入退出屏幕保护并唤醒显示器，同时重置系统空闲计时。
//! 注意：Windows 的锁屏界面（Win+L）出于安全设计，无法被模拟输入绕过，
//! 本功能只负责普通屏幕保护与显示器熄屏/省电状态。

/// 打断屏幕保护：模拟一次鼠标微移 + Shift 按键，退出正在运行的屏幕保护程序
pub fn dismiss_screensaver() {
    #[cfg(windows)]
    unsafe {
        // 只有屏保确实在运行、或已有一段时间无操作时才模拟输入，避免用户正常操作时鼠标抖动
        if screensaver_running() || idle_secs() >= IDLE_TRIGGER_SECS {
            jiggle_mouse();
            tap_shift();
        }
    }
    #[cfg(not(windows))]
    {
        run_quiet("xdg-screensaver", &["reset"]);
        run_quiet("xdotool", &["mousemove_relative", "--", "1", "0"]);
        run_quiet("xdotool", &["mousemove_relative", "--", "-1", "0"]);
    }
}

/// 打断屏幕省电：唤醒显示器并重置显示器/系统空闲计时，随后模拟输入确保黑屏被点亮
pub fn wake_screen() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Power::{
            SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
        };
        // 强制显示器保持点亮并重置空闲计时，再恢复默认（不长期霸占电源状态）
        SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
        SetThreadExecutionState(ES_CONTINUOUS);
        // 显示器可能已经熄屏：长时间无操作/屏保时模拟一次微小鼠标移动，确保屏幕被唤醒
        if screensaver_running() || idle_secs() >= IDLE_TRIGGER_SECS {
            jiggle_mouse();
        }
    }
    #[cfg(not(windows))]
    {
        run_quiet("xset", &["dpms", "force", "on"]);
        run_quiet("xdotool", &["mousemove_relative", "--", "1", "0"]);
        run_quiet("xdotool", &["mousemove_relative", "--", "-1", "0"]);
    }
}

/// 超过该秒数无键鼠输入，才认为用户已离开、屏幕可能处于屏保/熄屏状态
#[cfg(windows)]
const IDLE_TRIGGER_SECS: u64 = 20;

/// 屏幕保护程序当前是否正在运行
#[cfg(windows)]
unsafe fn screensaver_running() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETSCREENSAVERRUNNING,
    };
    let mut running: i32 = 0;
    let ok = SystemParametersInfoW(
        SPI_GETSCREENSAVERRUNNING,
        0,
        &mut running as *mut i32 as *mut std::ffi::c_void,
        0,
    );
    ok != 0 && running != 0
}

/// 距离上次键鼠输入经过的秒数（获取失败时返回极大值，按“可能黑屏”处理）
#[cfg(windows)]
unsafe fn idle_secs() -> u64 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut lii = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if GetLastInputInfo(&mut lii) == 0 {
        return u64::MAX;
    }
    let elapsed_ms = GetTickCount().wrapping_sub(lii.dwTime);
    (elapsed_ms / 1000) as u64
}

#[cfg(windows)]
unsafe fn jiggle_mouse() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT,
    };
    let mv = |dx: i32| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy: 0,
                mouseData: 0,
                dwFlags: MOUSEEVENTF_MOVE,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [mv(2), mv(-2)];
    SendInput(
        inputs.len() as u32,
        inputs.as_ptr(),
        std::mem::size_of::<INPUT>() as i32,
    );
}

#[cfg(windows)]
unsafe fn tap_shift() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_SHIFT,
    };
    let key = |flags: u32| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_SHIFT,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [key(0), key(KEYEVENTF_KEYUP)];
    SendInput(
        inputs.len() as u32,
        inputs.as_ptr(),
        std::mem::size_of::<INPUT>() as i32,
    );
}

#[cfg(not(windows))]
fn run_quiet(cmd: &str, args: &[&str]) {
    let _ = std::process::Command::new(cmd)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}
