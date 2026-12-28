//! 应用主逻辑：悬浮窗 / 设置模式切换、托盘、后台轮询调度

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{ViewportCommand, WindowLevel};

use crate::api::DeviceData;
use crate::autostart;
use crate::capture::{self, CaptureEvent};
use crate::config::Config;
use crate::poll::{self, Cmd, Event};
use crate::snap::Snap;
use crate::theme;
use crate::token;
use crate::tray::{Tray, TrayAction};
use crate::ui_floating::{self, Row};
use crate::ui_settings::{self, Action as SettingsAction, SettingsArgs, SettingsDraft, SettingsUiState};
use crate::win;

pub struct App {
    config: Config,
    config_dirty: bool,
    last_config_save: Instant,

    /// 设置窗口（独立子窗口，与悬浮窗同时存在）
    settings_open: bool,
    /// 设置窗口首次渲染时的目标位置（points，仅首帧下发）
    settings_pos: Option<egui::Pos2>,
    /// 设置窗口目标位置（物理像素，子窗口自校正用）
    settings_phys: Option<(f32, f32)>,
    /// 设置窗口磨玻璃已应用（窗口每次打开重建，需重新应用）
    settings_glass_done: bool,
    draft: SettingsDraft,
    settings_ui: SettingsUiState,

    devices: Vec<DeviceData>,
    prev_online: HashMap<String, bool>,
    hint: Option<String>,
    status_line: Option<(String, Instant)>,

    worker: poll::Worker,
    tray: Option<Tray>,

    start_minimized: bool,
    window_visible: bool,
    exit_confirmed: bool,

    hwnd: Option<isize>,
    pos_checked: bool,

    last_fetch: Option<Instant>,
    fetch_pending: bool,
    pos_save_timer: Instant,

    snap: Snap,
    capture_tx: std::sync::mpsc::Sender<CaptureEvent>,
    capture_rx: std::sync::mpsc::Receiver<CaptureEvent>,
    capturing: bool,
    capture_log: String,
    power_alert_triggered: HashSet<String>,

    /// 右键菜单子窗口状态
    ctx_menu_open: bool,
    /// 菜单目标位置（物理像素，子窗口自校正用）
    ctx_menu_phys: Option<(f32, f32)>,
    /// 菜单子窗口是否获得过焦点（避免首帧误判失焦而关闭）
    ctx_menu_ever_focused: bool,
    ctx_menu_pos: Option<egui::Pos2>,
    /// 菜单打开时收到隐藏请求，延迟一帧执行
    pending_hide: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, config: Config, start_minimized: bool) -> Self {
        theme::apply_theme(&cc.egui_ctx, &config.theme);

        let worker = poll::spawn(
            config.token.clone(),
            config.refresh_token.clone(),
            config.client_id.clone(),
        );

        let draft = SettingsDraft::from_config(&config);
        let snap = Snap::from_config(&config);
        let (capture_tx, capture_rx) = std::sync::mpsc::channel();
        Self {
            config,
            config_dirty: false,
            last_config_save: Instant::now(),
            settings_open: false,
            settings_pos: None,
            settings_phys: None,
            settings_glass_done: false,
            draft,
            settings_ui: SettingsUiState::default(),
            devices: Vec::new(),
            prev_online: HashMap::new(),
            hint: None,
            status_line: None,
            worker,
            tray: None,
            start_minimized,
            window_visible: !start_minimized,
            exit_confirmed: false,
            hwnd: None,
            pos_checked: false,
            last_fetch: None,
            fetch_pending: false,
            pos_save_timer: Instant::now(),
            snap,
            capture_tx,
            capture_rx,
            capturing: false,
            capture_log: String::new(),
            power_alert_triggered: HashSet::new(),
            ctx_menu_open: false,
            ctx_menu_pos: None,
            ctx_menu_phys: None,
            ctx_menu_ever_focused: false,
            pending_hide: false,
        }
    }

    // ───────────────────────────── logic ─────────────────────────────

    fn ensure_tray(&mut self, ctx: &egui::Context) {
        if self.tray.is_none() {
            match Tray::create(ctx) {
                Ok(t) => {
                    let (online, total) = self.online_counts();
                    let mut t = t;
                    t.update_status(online, total);
                    self.tray = Some(t);
                }
                Err(e) => eprintln!("[tray] {e}"),
            }
        }
    }

    fn online_counts(&self) -> (usize, usize) {
        let total = self.devices.len();
        let online = self.devices.iter().filter(|d| d.online).count();
        (online, total)
    }

    fn handle_tray_actions(&mut self, ctx: &egui::Context) {
        let actions = self
            .tray
            .as_ref()
            .map(|t| t.poll_actions())
            .unwrap_or_default();
        for action in actions {
            self.apply_tray_action(ctx, action);
        }
    }

    fn apply_tray_action(&mut self, ctx: &egui::Context, action: TrayAction) {
        match action {
            TrayAction::Toggle => {
                if self.window_visible {
                    if self.ctx_menu_open {
                        // 菜单还开着：先关菜单，下一帧再隐藏，避免子窗口残留
                        self.ctx_menu_open = false;
                        self.pending_hide = true;
                    } else {
                        self.set_visible(ctx, false);
                    }
                } else {
                    self.set_visible(ctx, true);
                }
            }
            TrayAction::Find => {
                self.set_visible(ctx, true);
                self.snap.on_drag_start(ctx, &mut self.config);
                if let Some(cmd) = ViewportCommand::center_on_screen(ctx) {
                    ctx.send_viewport_cmd(cmd);
                }
            }
            TrayAction::Refresh => {
                self.request_fetch();
            }
            TrayAction::Settings => {
                self.set_visible(ctx, true);
                self.open_settings(ctx);
            }
            TrayAction::Quit => {
                self.ctx_menu_open = false;
                self.quit(ctx);
            }
        }
    }

    fn set_visible(&mut self, ctx: &egui::Context, visible: bool) {
        self.window_visible = visible;
        if visible {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.exit_confirmed = true;
        self.save_config_if_dirty(true);
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.exit_confirmed {
                // 放行退出
            } else {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                if self.window_visible {
                    self.set_visible(ctx, false);
                }
            }
        }
    }

    fn request_fetch(&mut self) {
        if self.config.token.trim().is_empty() {
            self.hint = Some("⚠ 右键打开设置，配置 Token".into());
            return;
        }
        let _ = self.worker.cmd_tx.send(Cmd::Fetch);
        self.last_fetch = Some(Instant::now());
        self.fetch_pending = true;
    }

    fn sync_auth(&mut self) {
        let _ = self.worker.cmd_tx.send(Cmd::SetAuth {
            token: self.config.token.clone(),
            refresh_token: self.config.refresh_token.clone(),
            client_id: self.config.client_id.clone(),
        });
    }

    fn handle_worker_events(&mut self) {
        while let Ok(evt) = self.worker.evt_rx.try_recv() {
            match evt {
                Event::Fetched { devices } => {
                    self.fetch_pending = false;
                    self.hint = None;
                    self.on_fetched(devices);
                    if self.settings_open {
                        self.settings_ui.token_msg = "✓ 连接成功".into();
                        self.settings_ui.device_status =
                            format!("找到 {} 个设备", self.devices.len());
                    }
                }
                Event::FetchFailed {
                    message,
                    auth_expired,
                } => {
                    self.fetch_pending = false;
                    if self.config.token.trim().is_empty() {
                        self.hint = Some("⚠ 右键打开设置，配置 Token".into());
                    } else {
                        self.hint = Some(format!("⚠ {message}"));
                    }
                    if auth_expired {
                        // 尝试自动刷新
                        let _ = self.worker.cmd_tx.send(Cmd::RefreshToken);
                    }
                    if self.settings_open {
                        self.settings_ui.token_msg = format!("✗ {message}");
                        if self.settings_ui.device_status == "加载中…" {
                            self.settings_ui.device_status = "加载失败".into();
                        }
                    }
                }
                Event::TokenRefreshed {
                    access_token,
                    refresh_token,
                } => {
                    self.config.token = access_token;
                    if let Some(r) = refresh_token {
                        self.config.refresh_token = r;
                    }
                    self.save_config_if_dirty(false);
                    self.mark_dirty();
                    self.sync_auth();
                    if self.settings_open {
                        self.settings_ui.token_msg = "✓ Token 已自动刷新".into();
                        self.draft.token = self.config.token.clone();
                    }
                    self.request_fetch();
                }
                Event::TokenRefreshFailed { message } => {
                    if self.settings_open {
                        self.settings_ui.token_msg = format!("✗ {message}");
                    } else {
                        self.status_line = Some((format!("Token 刷新失败: {message}"), Instant::now()));
                    }
                }
            }
        }
    }

    fn on_fetched(&mut self, devices: Vec<DeviceData>) {
        // 状态变化检测
        let mut prev = std::mem::take(&mut self.prev_online);
        if self.config.notify_on_status_change {
            for d in &devices {
                if let Some(was) = prev.get(&d.sn) {
                    if *was != d.online {
                        let text = format!(
                            "「{}」{}",
                            d.name,
                            if d.online { "已上线" } else { "已离线" }
                        );
                        self.status_line = Some((text, Instant::now()));
                    }
                }
            }
        }
        prev.clear();
        for d in &devices {
            prev.insert(d.sn.clone(), d.online);
        }
        self.prev_online = prev;

        // 与上一轮合并：实时/日用电接口偶发失败时沿用旧值，避免闪0
        let mut merged = devices;
        for new in &mut merged {
            if let Some(prev) = self.devices.iter().find(|d| d.sn == new.sn) {
                if !new.live_ok {
                    new.power_w = prev.power_w;
                    new.current_a = prev.current_a;
                    new.voltage_v = prev.voltage_v;
                    new.switch_state = prev.switch_state;
                } else if new.switch_state.is_none() {
                    new.switch_state = prev.switch_state;
                }
                if !new.daily_ok {
                    new.daily_kwh = prev.daily_kwh;
                    new.daily_duration = prev.daily_duration;
                }
            }
        }
        self.devices = merged;

        if self.devices.is_empty() && !self.config.token.is_empty() {
            self.hint = Some("无设备数据，请检查 Token 或网络".into());
        }

        let (online, total) = self.online_counts();
        if let Some(tray) = self.tray.as_mut() {
            tray.update_status(online, total);
        }

        self.check_power_alerts();
    }

    /// 功率低告警：低于阈值提醒一次，恢复前不重复
    fn check_power_alerts(&mut self) {
        if !self.config.power_alert_enabled {
            return;
        }
        let thresholds: HashMap<String, f64> = self
            .config
            .devices
            .iter()
            .map(|d| (d.id.clone(), d.power_alert_threshold))
            .collect();
        let mut fired: Vec<(String, f64, f64)> = Vec::new(); // (name, power, threshold)
        for d in &self.devices {
            if !d.online {
                continue;
            }
            let th = thresholds.get(&d.sn).copied().unwrap_or(10.0);
            if d.power_w < th {
                if self.power_alert_triggered.insert(d.sn.clone()) {
                    fired.push((d.name.clone(), d.power_w, th));
                }
            } else {
                self.power_alert_triggered.remove(&d.sn);
            }
        }
        for (name, power, th) in fired {
            let msg = format!("「{name}」功率 {power:.2}W 低于阈值 {th:.1}W");
            self.status_line = Some((format!("⚠ {msg}"), Instant::now()));
            if let Some(tray) = &self.tray {
                tray.notify("功率告警", &msg, true);
            }
        }
    }

    fn handle_capture_events(&mut self) {
        while let Ok(evt) = self.capture_rx.try_recv() {
            match evt {
                CaptureEvent::Log(m) => self.capture_log = m,
                CaptureEvent::Done(res) => {
                    self.capturing = false;
                    match res {
                        Some(c) => {
                            let at = Config::normalize_token(&c.access_token);
                            if !at.is_empty() {
                                self.config.token = at;
                            }
                            if !c.refresh_token.is_empty() {
                                self.config.refresh_token = c.refresh_token;
                            }
                            if !c.client_id.is_empty() {
                                self.config.client_id = c.client_id;
                            }
                            self.mark_dirty();
                            self.save_config_if_dirty(true);
                            self.sync_auth();
                            self.draft.token = self.config.token.clone();
                            self.capture_log = "✅ Token 已捕获并保存".into();
                            if self.settings_open {
                                self.settings_ui.token_msg = "✓ Token 已自动捕获".into();
                            }
                            self.request_fetch();
                        }
                        None => {
                            self.capture_log = "❌ 未捕获到，请重试或手动粘贴".into();
                        }
                    }
                }
            }
        }
    }

    /// 启动 CDP 抓取线程（auto=true 先拉起 Chrome）
    fn start_capture(&mut self, auto: bool) {
        if self.capturing {
            return;
        }
        self.capturing = true;
        self.capture_log.clear();
        let tx = self.capture_tx.clone();
        std::thread::spawn(move || {
            if auto {
                if !capture::is_chrome_running() {
                    let _ = tx.send(CaptureEvent::Log("启动 Chrome 浏览器…".into()));
                    if let Err(e) = capture::launch_chrome() {
                        let _ = tx.send(CaptureEvent::Log(format!("❌ {e}")));
                        let _ = tx.send(CaptureEvent::Done(None));
                        return;
                    }
                    let mut ok = false;
                    for _ in 0..20 {
                        std::thread::sleep(Duration::from_millis(500));
                        if capture::is_chrome_running() {
                            ok = true;
                            break;
                        }
                    }
                    if !ok {
                        let _ = tx.send(CaptureEvent::Log("❌ Chrome 启动超时".into()));
                        let _ = tx.send(CaptureEvent::Done(None));
                        return;
                    }
                }
                let _ = tx.send(CaptureEvent::Log(
                    "已连接 Chrome，等待登录并捕获（最长 2 分钟）…".into(),
                ));
                let res = capture::capture(Duration::from_secs(120), |m| {
                    let _ = tx.send(CaptureEvent::Log(m));
                });
                let _ = tx.send(CaptureEvent::Done(res));
            } else {
                if !capture::is_chrome_running() {
                    let _ = tx.send(CaptureEvent::Log(
                        "❌ 未检测到调试模式 Chrome，请先点「自动抓取」".into(),
                    ));
                    let _ = tx.send(CaptureEvent::Done(None));
                    return;
                }
                let _ = tx.send(CaptureEvent::Log("手动抓取中（15 秒）…".into()));
                let res = capture::capture(Duration::from_secs(15), |m| {
                    let _ = tx.send(CaptureEvent::Log(m));
                });
                let _ = tx.send(CaptureEvent::Done(res));
            }
        });
    }

    fn save_config_if_dirty(&mut self, force: bool) {
        if self.config_dirty && (force || self.last_config_save.elapsed() > Duration::from_secs(2))
        {
            if let Err(e) = self.config.save() {
                eprintln!("[config] 保存失败: {e}");
            }
            self.config_dirty = false;
            self.last_config_save = Instant::now();
        }
    }

    fn mark_dirty(&mut self) {
        self.config_dirty = true;
    }

    // ───────────────────────────── settings ─────────────────────────────

    fn open_settings(&mut self, ctx: &egui::Context) {
        if self.settings_open {
            // 已打开：前置聚焦
            ctx.send_viewport_cmd_to(settings_viewport_id(), ViewportCommand::Focus);
            return;
        }
        self.draft = SettingsDraft::from_config(&self.config);
        self.settings_ui = SettingsUiState::default();
        self.ctx_menu_open = false;
        self.settings_open = true;
        // 子窗口关闭即销毁，重新打开需要重新应用磨玻璃
        self.settings_glass_done = false;

        // 目标位置：悬浮窗居中，夹在其所在工作区内
        let ppp = ctx.pixels_per_point();
        if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
            let center = r.center();
            let mut pos = egui::pos2(center.x - 235.0, center.y - 280.0);
            let (cx, cy) = ((center.x * ppp) as i32, (center.y * ppp) as i32);
            let (wl, wt, wr, wb) = win::work_area_at(cx, cy);
            let (wl, wt, wr, wb) = (
                wl as f32 / ppp,
                wt as f32 / ppp,
                wr as f32 / ppp,
                wb as f32 / ppp,
            );
            pos.x = pos.x.clamp(wl, (wr - 470.0).max(wl));
            pos.y = pos.y.clamp(wt, (wb - 560.0).max(wt));
            self.settings_pos = Some(pos);
            self.settings_phys = Some((pos.x * ppp, pos.y * ppp));
        } else {
            self.settings_pos = None;
            self.settings_phys = None;
        }
    }

    fn close_settings(&mut self, ctx: &egui::Context) {
        self.settings_open = false;
        self.settings_pos = None;
        self.settings_phys = None;
        // 保存：config.theme 已同步为草稿值 → 保持新主题；
        // 取消/返回：config.theme 未变 → 回滚实时预览到已保存的偏好
        theme::apply_theme(ctx, &self.config.theme);
    }

    /// 以独立子窗口渲染设置界面（与悬浮窗并存）
    fn render_settings_viewport(&mut self, ctx: &egui::Context) {
        let builder = {
            let b = egui::ViewportBuilder::default()
                .with_title(SETTINGS_TITLE)
                .with_decorations(false)
                .with_transparent(true)
                .with_resizable(false)
                .with_taskbar(false)
                .with_inner_size(egui::vec2(470.0, 560.0));
            // 位置仅首帧下发，之后交由用户拖动
            match self.settings_pos.take() {
                Some(p) => b.with_position(p),
                None => b,
            }
        };

        let token_valid = token::is_token_valid(&self.draft.token);
        let token_expiry = token::token_expiry(&self.draft.token);
        let has_refresh = !self.config.refresh_token.is_empty();
        let capturing = self.capturing;
        let capture_log = &self.capture_log;
        let opacity = self.config.window_opacity as f32;
        let mut target_phys = self.settings_phys;
        let mut attempts = 0u32;
        let mut actions = Vec::new();
        let mut close = false;

        ctx.show_viewport_immediate(settings_viewport_id(), builder, |ui, _| {
            // 位置自校正（跨屏/异 DPI 首帧可能落错位置）
            if let Some(target) = target_phys {
                if let Some(r) = ui.ctx().input(|i| i.viewport().outer_rect) {
                    let ppp = ui.ctx().pixels_per_point();
                    let cur = (r.min.x * ppp, r.min.y * ppp);
                    let dx = (cur.0 - target.0).abs();
                    let dy = (cur.1 - target.1).abs();
                    if dx <= 4.0 && dy <= 4.0 {
                        target_phys = None;
                    } else if attempts < 6 {
                        attempts += 1;
                        ui.ctx().send_viewport_cmd(ViewportCommand::OuterPosition(
                            egui::pos2(target.0 / ppp, target.1 / ppp),
                        ));
                    } else {
                        target_phys = None;
                    }
                }
            }

            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = true;
            }

            let args = SettingsArgs {
                draft: &mut self.draft,
                state: &mut self.settings_ui,
                devices: &self.devices,
                token_valid,
                token_expiry,
                has_refresh_token: has_refresh,
                capturing,
                capture_log,
                opacity,
            };
            actions = ui_settings::show(ui, args);
        });

        // 收敛（或放弃）后写回：否则每帧都以打开时的位置为目标重新校正，
        // 窗口一拖走就被拉回悬浮窗中心，设置页永远无法拖动
        self.settings_phys = target_phys;

        // 与悬浮窗统一：设置窗口也应用磨玻璃（亚克力模糊 + 圆角）。
        // 子窗口 HWND 无公开 API，按标题查找；每个打开周期只应用一次。
        if !self.settings_glass_done {
            if let Some(h) = win::find_window_by_title(SETTINGS_TITLE) {
                win::apply_glass(h);
                self.settings_glass_done = true;
            }
        }

        if close {
            self.close_settings(ctx);
        }
        if !actions.is_empty() {
            self.handle_settings_actions(ctx, actions);
        }
    }

    fn save_settings(&mut self, ctx: &egui::Context) {
        self.draft.apply_to(&mut self.config);
        if !self.devices.is_empty() || !self.config.devices.is_empty() {
            self.draft.apply_devices(&mut self.config, &self.devices);
        }
        self.mark_dirty();
        self.save_config_if_dirty(true);
        self.sync_auth();

        // 外观/吸边等开关可能已更改
        let snap_enabled = self.config.snap_enabled;
        self.snap.set_enabled(ctx, &mut self.config, snap_enabled);
        self.power_alert_triggered.clear();

        if let Err(e) = autostart::set_auto_start(self.config.auto_start) {
            self.status_line = Some((format!("设置自启动失败: {e}"), Instant::now()));
        }

        self.apply_window_options(ctx);
        self.request_fetch();
        self.close_settings(ctx);
    }

    fn apply_window_options(&mut self, ctx: &egui::Context) {
        // 置顶
        let level = if self.config.window_always_on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        };
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
    }

    fn handle_settings_actions(&mut self, ctx: &egui::Context, actions: Vec<SettingsAction>) {
        for action in actions {
            match action {
                SettingsAction::Close => self.close_settings(ctx),
                SettingsAction::Save => self.save_settings(ctx),
                SettingsAction::ResetDefaults => {
                    let visible = self.draft.visible.clone();
                    let token = self.draft.token.clone();
                    self.draft = SettingsDraft::to_defaults();
                    self.draft.visible = visible;
                    self.draft.token = token;
                    // 外观随草稿实时预览
                    theme::apply_theme(ctx, &self.draft.theme);
                }
                SettingsAction::RefreshDevices => {
                    // 保存草稿中的 token，确保请求可用
                    let t = Config::normalize_token(&self.draft.token);
                    if !t.is_empty() && t != self.config.token {
                        self.config.token = t;
                        self.mark_dirty();
                        self.sync_auth();
                    }
                    self.request_fetch();
                }
                SettingsAction::TestToken => {
                    let t = Config::normalize_token(&self.draft.token);
                    if t.is_empty() {
                        self.settings_ui.token_msg = "✗ 请先粘贴 Token".into();
                    } else {
                        self.config.token = t;
                        self.mark_dirty();
                        self.save_config_if_dirty(true);
                        self.sync_auth();
                        self.settings_ui.token_msg = "测试中…".into();
                        self.request_fetch();
                    }
                }
                SettingsAction::RefreshToken => {
                    let t = Config::normalize_token(&self.draft.token);
                    if !t.is_empty() {
                        self.config.token = t;
                        self.sync_auth();
                    }
                    self.settings_ui.token_msg = "刷新中…".into();
                    let _ = self.worker.cmd_tx.send(Cmd::RefreshToken);
                }
                SettingsAction::StartAutoCapture => self.start_capture(true),
                SettingsAction::StartManualCapture => self.start_capture(false),
                SettingsAction::ClearData => {
                    self.config.reset_to_default();
                    self.mark_dirty();
                    self.save_config_if_dirty(true);
                    theme::apply_theme(ctx, &self.config.theme);
                    self.devices.clear();
                    self.prev_online.clear();
                    self.hint = Some("⚠ 右键打开设置，配置 Token".into());
                    self.draft = SettingsDraft::from_config(&self.config);
                    self.settings_ui = SettingsUiState::default();
                    self.sync_auth();
                    if let Some(tray) = self.tray.as_mut() {
                        tray.update_status(0, 0);
                    }
                    self.status_line = Some(("已清除所有数据".into(), Instant::now()));
                }
            }
        }
    }

    // ───────────────────────────── eframe hooks ─────────────────────────────
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 启动即最小化：eframe 首帧后会强制 set_visible(true)，
        // 因此在首帧 logic 里立刻最小化，窗口不会真正呈现
        if self.start_minimized {
            self.start_minimized = false;
            self.window_visible = false;
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }

        self.ensure_tray(ctx);
        self.handle_tray_actions(ctx);
        self.handle_close_request(ctx);
        self.handle_worker_events();
        self.handle_capture_events();

        // 轮询调度
        if !self.config.token.trim().is_empty() {
            let interval = Duration::from_secs(self.config.poll_interval.clamp(3, 300));
            let due = self
                .last_fetch
                .map_or(true, |t| t.elapsed() >= interval);
            let stuck = self.fetch_pending
                && self
                    .last_fetch
                    .map_or(false, |t| t.elapsed() > Duration::from_secs(60));
            if due || stuck {
                self.request_fetch();
            }
        }

        // 状态提示过期
        if let Some((_, t)) = &self.status_line {
            if t.elapsed() > Duration::from_secs(6) {
                self.status_line = None;
            }
        }

        // 位置保存去抖
        if self.config_dirty && self.pos_save_timer.elapsed() > Duration::from_secs(2) {
            self.save_config_if_dirty(false);
            self.pos_save_timer = Instant::now();
        }

        // 吸边：动画推进 + 悬停弹出/缩回
        let win_rect = ctx.input(|i| i.viewport().outer_rect);
        self.snap.tick(ctx, win_rect);

        // 悬浮窗隐藏但设置窗口仍打开时，保持渲染以免设置界面冻结
        if self.settings_open && !self.window_visible {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }

        // 保持事件循环活跃（隐藏时也如此，托盘事件依赖它）；
        // 吸边激活时提高轮询频率以保证悬停响应
        let cadence = if self.snap.is_active() {
            Duration::from_millis(100)
        } else {
            Duration::from_millis(300)
        };
        ctx.request_repaint_after(cadence);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // HWND / 圆角 / 透明度（首次）
        if self.hwnd.is_none() {
            if let Some(hwnd) = win::hwnd_of(frame) {
                self.hwnd = Some(hwnd);
                // 磨玻璃背景模糊 + 圆角
                win::apply_glass(hwnd);
            }
        }

        self.handle_close_request(&ctx);

        // 持久化窗口位置
        if !self.pos_checked {
            self.pos_checked = true;
            if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                let (vx, vy, vw, vh) = win::virtual_screen_bounds();
                let c = r.center();
                let outside = (c.x as i32) < vx
                    || (c.x as i32) > vx + vw
                    || (c.y as i32) < vy
                    || (c.y as i32) > vy + vh;
                if outside {
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(
                        egui::pos2(vx as f32 + 100.0, vy as f32 + 100.0),
                    ));
                }
            }
        }

        // 持久化窗口位置
        if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
            let pos = [r.min.x as f64, r.min.y as f64];
            if (pos[0] - self.config.window_position[0]).abs() > 0.5
                || (pos[1] - self.config.window_position[1]).abs() > 0.5
            {
                self.config.window_position = pos;
                self.mark_dirty();
            }
            // 恢复上次的吸边状态（首帧）
            self.snap.restore_if_needed(&ctx, &mut self.config, r);
        }

        // ── 悬浮窗（常驻，与设置窗口同时存在） ──
        {
            // 菜单打开期间收到的“隐藏”延迟到本帧执行：
            // 本帧先让菜单子窗口因未被请求而销毁，帧末再隐藏主窗口
            let hide_now = std::mem::take(&mut self.pending_hide);

                let rows = self.build_rows();
                let hint = self.hint.clone().or_else(|| {
                    if self.config.token.trim().is_empty() {
                        Some("⚠ 右键打开设置，配置 Token".to_string())
                    } else {
                        None
                    }
                });
                let status = self.status_line.as_ref().map(|(m, _)| m.clone());
                // 收起状态传 Some（遮住内容只露玻璃边）；弹出后传 None（正常显示）
                let snap_edge = if self.snap.popped {
                    None
                } else {
                    self.snap.edge
                };
                let opacity = self.config.window_opacity as f32;
                let action = ui_floating::show(
                    ui,
                    &rows,
                    hint.as_deref(),
                    status.as_deref(),
                    snap_edge,
                    opacity,
                );

                // 菜单关闭判定：曾获得焦点后又失焦，或点击了主窗口
                if self.ctx_menu_open {
                    let menu_id = ui_floating::ctx_menu_viewport_id();
                    let child_focused = ctx
                        .input(|i| i.raw.viewports.get(&menu_id).and_then(|v| v.focused));
                    if child_focused == Some(true) {
                        self.ctx_menu_ever_focused = true;
                    }
                    if self.ctx_menu_ever_focused && child_focused == Some(false) {
                        self.ctx_menu_open = false;
                    }
                    let parent_clicked = ctx
                        .input(|i| i.pointer.primary_clicked() || i.pointer.secondary_clicked());
                    if parent_clicked {
                        self.ctx_menu_open = false;
                    }
                }

                match action {
                    Some(ui_floating::Action::OpenContextMenu) => {
                        let ppp = ctx.pixels_per_point();
                        let (cx, cy) = win::cursor_pos_physical();
                        let mut pos = egui::pos2(cx as f32 / ppp, cy as f32 / ppp);
                        // 贴近屏幕右/下缘时内收，避免菜单超出工作区
                        let (wl, wt, wr, wb) = win::work_area_at(cx, cy);
                        let (wl, wt, wr, wb) = (
                            wl as f32 / ppp,
                            wt as f32 / ppp,
                            wr as f32 / ppp,
                            wb as f32 / ppp,
                        );
                        pos.x = pos.x.clamp(wl, (wr - 170.0).max(wl));
                        pos.y = pos.y.clamp(wt, (wb - 170.0).max(wt));
                        self.ctx_menu_pos = Some(pos);
                        // 目标物理坐标（已夹入工作区）：供子窗口按自身 DPI 自校正（副屏关键）
                        self.ctx_menu_phys = Some((pos.x * ppp, pos.y * ppp));
                        self.ctx_menu_ever_focused = false;
                        self.ctx_menu_open = true;
                    }
                    Some(ui_floating::Action::DragStarted) => {
                        self.snap.on_drag_start(&ctx, &mut self.config);
                    }
                    Some(ui_floating::Action::DragEnded) => {
                        if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
                            self.snap.on_drag_end(&ctx, &mut self.config, rect);
                        }
                    }
                    None => {}
                }

                // 渲染右键菜单（独立子窗口，不受悬浮窗裁剪）
                if self.ctx_menu_open {
                    let pos = self.ctx_menu_pos.unwrap_or(egui::pos2(100.0, 100.0));
                    let builder = egui::ViewportBuilder::default()
                        .with_position(pos)
                        .with_decorations(false)
                        .with_transparent(true)
                        .with_always_on_top()
                        .with_taskbar(false)
                        .with_resizable(false);
                    let mut picked: Option<&'static str> = None;
                    let mut target_phys = self.ctx_menu_phys;
                    let mut attempts = 0u32;
                    let close = ctx.show_viewport_immediate(
                        ui_floating::ctx_menu_viewport_id(),
                        builder,
                        |ui, _| {
                            // 位置自校正：egui 用子窗口自身 DPI 换算坐标，
                            // 首次创建可能落错位置（跨屏/异 DPI），按物理目标拉回
                            if let Some(target) = target_phys {
                                if let Some(r) =
                                    ui.ctx().input(|i| i.viewport().outer_rect)
                                {
                                    let ppp = ui.ctx().pixels_per_point();
                                    let cur = (r.min.x * ppp, r.min.y * ppp);
                                    let dx = (cur.0 - target.0).abs();
                                    let dy = (cur.1 - target.1).abs();
                                    if dx <= 4.0 && dy <= 4.0 {
                                        target_phys = None;
                                    } else if attempts < 6 {
                                        attempts += 1;
                                        ui.ctx().send_viewport_cmd(
                                            ViewportCommand::OuterPosition(egui::pos2(
                                                target.0 / ppp,
                                                target.1 / ppp,
                                            )),
                                        );
                                    } else {
                                        target_phys = None;
                                    }
                                }
                            }
                            ui_floating::ctx_menu_contents(ui, &mut picked)
                        },
                    );
                    if close || picked.is_some() {
                        self.ctx_menu_open = false;
                    }
                    if let Some(p) = picked {
                        let ta = match p {
                            "find" => TrayAction::Find,
                            "toggle" => TrayAction::Toggle,
                            "settings" => TrayAction::Settings,
                            "quit" => TrayAction::Quit,
                            _ => TrayAction::Refresh,
                        };
                        self.apply_tray_action(&ctx, ta);
                    }
                }
                if !self.ctx_menu_open {
                    self.ctx_menu_phys = None;
                }

                if hide_now {
                    self.set_visible(&ctx, false);
                }
        }

        // ── 设置窗口（独立子窗口，与悬浮窗同时存在） ──
        if self.settings_open {
            self.render_settings_viewport(&ctx);
        }

        self.save_config_if_dirty(false);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_config_if_dirty(true);
        // 托盘图标随 Drop 移除
    }
}

/// 设置子窗口标题（同时用于按标题查找 HWND 应用磨玻璃）
const SETTINGS_TITLE: &str = "向日葵监控 - 设置";

fn settings_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("sunplug-settings")
}

impl App {
    fn build_rows(&self) -> Vec<Row> {
        let cfg = &self.config;
        let mut rows = Vec::new();

        let configured: Vec<&crate::config::DeviceConfig> =
            cfg.devices.iter().filter(|d| d.visible).collect();

        if !configured.is_empty() {
            for dc in configured {
                let data = self.devices.iter().find(|d| d.sn == dc.id);
                let (name, online, metrics) = match data {
                    Some(d) => (d.name.clone(), d.online, metrics_text(d, cfg)),
                    None => (
                        if dc.name.is_empty() {
                            format!("设备_{}", dc.id)
                        } else {
                            dc.name.clone()
                        },
                        false,
                        "离线".to_string(),
                    ),
                };
                rows.push(Row {
                    name,
                    online,
                    metrics,
                });
            }
        } else {
            for d in &self.devices {
                rows.push(Row {
                    name: d.name.clone(),
                    online: d.online,
                    metrics: metrics_text(d, cfg),
                });
            }
        }
        rows
    }
}

fn metrics_text(d: &DeviceData, cfg: &Config) -> String {
    if !d.online {
        return "离线".to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    if cfg.show_power {
        parts.push(format!("{:.2}W", d.power_w));
    }
    if cfg.show_current {
        parts.push(format!("{:.3}A", d.current_a));
    }
    if cfg.show_voltage {
        parts.push(format!("{:.1}V", d.voltage_v));
    }
    if cfg.show_kwh {
        parts.push(format!("{:.3}kWh", d.daily_kwh));
    }
    if parts.is_empty() {
        "在线".to_string()
    } else {
        parts.join("  ")
    }
}
