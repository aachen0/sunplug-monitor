//! 系统托盘：图标状态变色、右键菜单、事件轮询

use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub enum TrayAction {
    Toggle,
    Find,
    Refresh,
    Settings,
    Quit,
}

/// 托盘图标固定 GUID：用于 NIM_MODIFY 定位图标（发气泡通知）
const TRAY_GUID: u128 = 0x9f3c2a10_7b64_4e8d_a2c5_1f0e6d8b9a41;

enum RawMsg {
    Click,
    Menu(&'static str),
}

pub struct Tray {
    icon: TrayIcon,
    rx: Receiver<RawMsg>,
    tooltip: String,
}

impl Tray {
    /// 必须在事件循环线程内调用（eframe 的 logic 阶段）
    pub fn create(ctx: &egui::Context) -> Result<Self, String> {
        let show = MenuItem::with_id("toggle", "显示 / 隐藏悬浮窗", true, None);
        let find = MenuItem::with_id("find", "找到窗口", true, None);
        let refresh = MenuItem::with_id("refresh", "刷新数据", true, None);
        let settings = MenuItem::with_id("settings", "设置", true, None);
        let quit = MenuItem::with_id("quit", "退出", true, None);
        let sep1 = PredefinedMenuItem::separator();
        let sep2 = PredefinedMenuItem::separator();

        let menu = Menu::with_items(&[
            &show,
            &find,
            &sep1,
            &refresh,
            &settings,
            &sep2,
            &quit,
        ])
        .map_err(|e| format!("创建托盘菜单失败: {e}"))?;

        let icon = make_icon(Color::Green);
        let tooltip = "向日葵监控".to_string();
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon(icon)
            .with_tooltip(&tooltip)
            .with_guid(TRAY_GUID)
            .build()
            .map_err(|e| format!("创建托盘图标失败: {e}"))?;

        // 事件 → channel + 唤醒 UI 线程
        let (tx, rx) = channel::<RawMsg>();
        let tx_menu = tx.clone();
        let ctx_click = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tx.send(RawMsg::Click);
            }
            ctx_click.request_repaint();
        }));

        let ctx_menu = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            let id = event.id();
            let mapped = if id == "toggle" {
                Some("toggle")
            } else if id == "find" {
                Some("find")
            } else if id == "refresh" {
                Some("refresh")
            } else if id == "settings" {
                Some("settings")
            } else if id == "quit" {
                Some("quit")
            } else {
                None
            };
            if let Some(m) = mapped {
                let _ = tx_menu.send(RawMsg::Menu(m));
            }
            ctx_menu.request_repaint();
        })));

        Ok(Self {
            icon: tray,
            rx,
            tooltip,
        })
    }

    /// 取出待处理的托盘动作
    pub fn poll_actions(&self) -> Vec<TrayAction> {
        let mut out = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                RawMsg::Click => out.push(TrayAction::Toggle),
                RawMsg::Menu(id) => match id {
                    "toggle" => out.push(TrayAction::Toggle),
                    "find" => out.push(TrayAction::Find),
                    "refresh" => out.push(TrayAction::Refresh),
                    "settings" => out.push(TrayAction::Settings),
                    "quit" => out.push(TrayAction::Quit),
                    _ => {}
                },
            }
        }
        out
    }

    /// 根据在线情况更新图标颜色与提示
    pub fn update_status(&mut self, online: usize, total: usize) {
        let (color, text) = if total == 0 {
            (Color::Gray, "向日葵监控 - 暂无设备".to_string())
        } else if online == total {
            (
                Color::Green,
                format!("向日葵监控 - {online}/{total} 在线"),
            )
        } else if online > 0 {
            (
                Color::Yellow,
                format!("向日葵监控 - {online}/{total} 在线"),
            )
        } else {
            (Color::Red, "向日葵监控 - 全部离线".to_string())
        };
        if text != self.tooltip {
            let _ = self.icon.set_tooltip(Some(text.clone()));
            self.tooltip = text;
        }
        if let Ok(icon) = make_icon_result(color) {
            let _ = self.icon.set_icon(Some(icon));
        }
    }

    /// 系统通知（功率告警等）：
    /// 先试托盘气泡（Win10/11 会转为 Toast），失败时回退到
    /// Windows 真正的系统通知（进操作中心的 Toast）。
    pub fn notify(&self, title: &str, body: &str, warning: bool) {
        if !show_balloon(&self.icon, title, body, warning) {
            toast_system_notification(title, body);
        }
    }
}

#[cfg(windows)]
fn show_balloon(tray: &TrayIcon, title: &str, body: &str, warning: bool) -> bool {
    use windows_sys::core::GUID;
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_GUID, NIF_INFO, NIIF_INFO, NIIF_WARNING, NIM_MODIFY,
        NOTIFYICONDATAW,
    };

    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = tray.window_handle();
    nid.uFlags = NIF_GUID | NIF_INFO;
    nid.guidItem = GUID::from_u128(TRAY_GUID);
    nid.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
    copy_wide(&mut nid.szInfoTitle, title);
    copy_wide(&mut nid.szInfo, body);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) != 0 }
}

/// Windows 系统通知（Toast）：通过 PowerShell WinRT 发送，
/// 使用 PowerShell 自带的 AUMID，免去为未打包应用注册快捷方式。
#[cfg(windows)]
fn toast_system_notification(title: &str, body: &str) {
    use base64::Engine;

    let t = xml_escape(title);
    let b = xml_escape(body);
    // PowerShell AUMID（系统注册，可直接用于 Toast）
    const PS_AUMID: &str =
        "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe";

    let script = format!(
        r#"[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom, ContentType = WindowsRuntime] | Out-Null
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml('<toast><visual><binding template="ToastGeneric"><text>{t}</text><text>{b}</text></binding></visual></toast>')
$toast = New-Object Windows.UI.Notifications.ToastNotification $xml
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{PS_AUMID}').Show($toast)
"#,
        t = t,
        b = b,
        PS_AUMID = PS_AUMID
    );

    // UTF-16LE + Base64，避免命令行转义问题
    let utf16: Vec<u16> = script.encode_utf16().collect();
    let mut bytes = Vec::with_capacity(utf16.len() * 2);
    for u in utf16 {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);

    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-EncodedCommand",
            &encoded,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

#[cfg(windows)]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(windows)]
fn copy_wide(dst: &mut [u16], s: &str) {
    let wide: Vec<u16> = s.encode_utf16().collect();
    let n = wide.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&wide[..n]);
    dst[n] = 0;
}

#[cfg(not(windows))]
fn show_balloon(_: &TrayIcon, _: &str, _: &str, _: bool) -> bool {
    false
}

#[cfg(not(windows))]
fn toast_system_notification(_: &str, _: &str) {}

enum Color {
    Green,
    Yellow,
    Red,
    Gray,
}

fn color_rgb(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Green => (74, 222, 128),
        Color::Yellow => (251, 191, 36),
        Color::Red => (248, 113, 113),
        Color::Gray => (120, 120, 130),
    }
}

fn make_icon(c: Color) -> Icon {
    make_icon_result(c).unwrap_or_else(|_| {
        Icon::from_rgba(vec![0; 4 * 4 * 4], 4, 4).expect("fallback icon")
    })
}

fn make_icon_result(c: Color) -> Result<Icon, tray_icon::BadIcon> {
    const S: usize = 64;
    let (cr, cg, cb) = color_rgb(c);
    // 闪电多边形（基于 32x32 设计坐标，放大到 S）
    let k = S as f32 / 32.0;
    let bolt = [
        (19.0, 3.0),
        (10.0, 18.0),
        (15.0, 18.0),
        (13.0, 29.0),
        (22.0, 13.0),
        (17.0, 13.0),
    ]
    .map(|(x, y)| (x * k, y * k));

    let cx = S as f32 / 2.0;
    let cy = S as f32 / 2.0;
    let radius = S as f32 * 0.46;

    let mut rgba = vec![0u8; S * S * 4];
    const N: usize = 4; // 每边采样数
    for y in 0..S {
        for x in 0..S {
            let mut disc = 0usize;
            let mut boltn = 0usize;
            for sy in 0..N {
                for sx in 0..N {
                    let px = x as f32 + (sx as f32 + 0.5) / N as f32;
                    let py = y as f32 + (sy as f32 + 0.5) / N as f32;
                    let in_disc = (px - cx).powi(2) + (py - cy).powi(2) <= radius * radius;
                    if in_disc {
                        disc += 1;
                        if point_in_poly(px, py, &bolt) {
                            boltn += 1;
                        }
                    }
                }
            }
            if disc == 0 {
                continue;
            }
            let t = boltn as f32 / disc as f32;
            let r = (cr as f32 * (1.0 - t) + 255.0 * t).round() as u8;
            let g = (cg as f32 * (1.0 - t) + 255.0 * t).round() as u8;
            let b = (cb as f32 * (1.0 - t) + 255.0 * t).round() as u8;
            let a = (disc as f32 / (N * N) as f32 * 255.0).round() as u8;
            let i = (y * S + x) * 4;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = a;
        }
    }
    Icon::from_rgba(rgba, S as u32, S as u32)
}

fn point_in_poly(x: f32, y: f32, poly: &[(f32, f32)]) -> bool {
    let n = poly.len();
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if (yi > y) != (yj > y) {
            let x_cross = (xj - xi) * (y - yi) / (yj - yi) + xi;
            if x < x_cross {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}
