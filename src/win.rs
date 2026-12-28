//! Windows 原生窗口细节：磨玻璃背景模糊、圆角、光标/显示器工作区
//!
//! 磨玻璃背景：优先 Win11 官方 `DWMWA_SYSTEMBACKDROP_TYPE`（亚克力），
//! 失败时回退 Win10 起可用的 `SetWindowCompositionAttribute` 亚克力模糊。
//! 不使用 WS_EX_LAYERED（会干扰 DWM 背景模糊），透明度由界面绘制 alpha 控制。

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: u32 = 2;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    /// DWMSBT_TRANSIENTWINDOW = 亚克力（Acrylic）
    const DWMSBT_TRANSIENTWINDOW: u32 = 3;

    // SetWindowCompositionAttribute（未公开 API，Win10 1803+ 广泛可用）
    const WCA_ACCENT_POLICY: u32 = 19;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: i32 = 4;

    #[repr(C)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct RECT {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MONITORINFO {
        cb_size: u32,
        rc_monitor: RECT,
        rc_work: RECT,
        dw_flags: u32,
    }

    #[repr(C)]
    struct ACCENT_POLICY {
        accent_state: i32,
        accent_flags: i32,
        /// 0xAABBGGRR（alpha 在最高字节）
        gradient_color: u32,
        animation_id: u32,
    }

    #[repr(C)]
    struct WCA_DATA {
        attribute: u32,
        data: *mut c_void,
        size: usize,
    }

    type SetWcaFn = unsafe extern "system" fn(isize, *mut WCA_DATA) -> i32;

    const MONITOR_DEFAULTTONEAREST: u32 = 2;

    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(nIndex: i32) -> i32;
        fn GetCursorPos(lpPoint: *mut POINT) -> i32;
        fn MonitorFromPoint(pt: POINT, dwFlags: u32) -> isize;
        fn GetMonitorInfoW(hMonitor: isize, lpmi: *mut MONITORINFO) -> i32;
        fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
        fn FindWindowW(lpClassName: *const u16, lpWindowName: *const u16) -> isize;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetProcAddress(hModule: isize, lpProcName: *const i8) -> *mut c_void;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dwAttribute: u32,
            pvAttribute: *const u32,
            cbAttribute: u32,
        ) -> i32;
    }

    /// 从 eframe Frame 中取出 HWND
    pub fn hwnd_of(frame: &eframe::Frame) -> Option<isize> {
        let handle = frame.window_handle().ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
            _ => None,
        }
    }

    /// 磨玻璃背景模糊 + 圆角（一体应用，旧系统上均无副作用）
    pub fn apply_glass(hwnd: isize) {
        apply_rounded_corners(hwnd);
        apply_backdrop(hwnd);
    }

    /// Win11 圆角
    fn apply_rounded_corners(hwnd: isize) {
        unsafe {
            let pref: u32 = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &pref as *const u32,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    /// 背景亚克力模糊：先试 Win11 官方 API，失败回退 SetWindowCompositionAttribute
    fn apply_backdrop(hwnd: isize) {
        unsafe {
            let backdrop: u32 = DWMSBT_TRANSIENTWINDOW;
            let hr = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &backdrop as *const u32,
                std::mem::size_of::<u32>() as u32,
            );
            if hr >= 0 {
                return; // Win11 官方亚克力生效
            }

            // Win10 回退：SetWindowCompositionAttribute 亚克力
            let mut name: Vec<u16> = "user32.dll".encode_utf16().collect();
            name.push(0);
            let module = GetModuleHandleW(name.as_ptr());
            if module == 0 {
                return;
            }
            let proc =
                GetProcAddress(module, b"SetWindowCompositionAttribute\0".as_ptr() as *const i8);
            if proc.is_null() {
                return;
            }
            let set_wca: SetWcaFn = std::mem::transmute(proc);
            // 亚克力：半透明深色底（rgba(43,43,50,190) → 0xAABBGGRR）
            let mut accent = ACCENT_POLICY {
                accent_state: ACCENT_ENABLE_ACRYLICBLURBEHIND,
                accent_flags: 2,
                gradient_color: 0xBE32_2B2B,
                animation_id: 0,
            };
            let mut data = WCA_DATA {
                attribute: WCA_ACCENT_POLICY,
                data: &mut accent as *mut ACCENT_POLICY as *mut c_void,
                size: std::mem::size_of::<ACCENT_POLICY>(),
            };
            let _ = set_wca(hwnd, &mut data);
        }
    }

    /// 按窗口标题查找顶层窗口（精确匹配），用于给子窗口应用磨玻璃
    pub fn find_window_by_title(title: &str) -> Option<isize> {
        let mut w: Vec<u16> = title.encode_utf16().collect();
        w.push(0);
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), w.as_ptr());
            (hwnd != 0).then_some(hwnd)
        }
    }

    /// 虚拟屏幕边界（覆盖所有显示器），用于校验窗口位置
    pub fn virtual_screen_bounds() -> (i32, i32, i32, i32) {
        // SM_XVIRTUALSCREEN=76, SM_YVIRTUALSCREEN=77,
        // SM_CXVIRTUALSCREEN=78, SM_CYVIRTUALSCREEN=79
        unsafe {
            (
                GetSystemMetrics(76),
                GetSystemMetrics(77),
                GetSystemMetrics(78),
                GetSystemMetrics(79),
            )
        }
    }

    /// 光标位置（物理像素，全局坐标）
    pub fn cursor_pos_physical() -> (i32, i32) {
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut pt);
        }
        (pt.x, pt.y)
    }

    /// 指定点所在显示器的工作区（排除任务栏），物理像素
    /// 返回 (left, top, right, bottom)
    pub fn work_area_at(px: i32, py: i32) -> (i32, i32, i32, i32) {
        unsafe {
            let mon = MonitorFromPoint(POINT { x: px, y: py }, MONITOR_DEFAULTTONEAREST);
            if mon == 0 {
                return virtual_screen_bounds();
            }
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cb_size = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut info) == 0 {
                return virtual_screen_bounds();
            }
            let r = info.rc_work;
            (r.left, r.top, r.right, r.bottom)
        }
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
pub fn hwnd_of(_: &eframe::Frame) -> Option<isize> {
    None
}
#[cfg(not(windows))]
pub fn apply_glass(_: isize) {}
#[cfg(not(windows))]
pub fn find_window_by_title(_: &str) -> Option<isize> {
    None
}
#[cfg(not(windows))]
pub fn virtual_screen_bounds() -> (i32, i32, i32, i32) {
    (0, 0, 1920, 1080)
}
#[cfg(not(windows))]
pub fn cursor_pos_physical() -> (i32, i32) {
    (0, 0)
}
#[cfg(not(windows))]
pub fn work_area_at(_: i32, _: i32) -> (i32, i32, i32, i32) {
    (0, 0, 1920, 1080)
}
