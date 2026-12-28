//! 设置面板（同一窗口内切换到设置模式）

use std::collections::HashMap;

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, ViewportCommand,
};

use crate::api::DeviceData;
use crate::config::{Config, DeviceConfig};
use crate::theme::{self, ACCENT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Token,
    Device,
    Display,
    Advanced,
}

impl Default for Tab {
    fn default() -> Self {
        Tab::Token
    }
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Token, Tab::Device, Tab::Display, Tab::Advanced];
    fn label(self) -> &'static str {
        match self {
            Tab::Token => "Token",
            Tab::Device => "设备",
            Tab::Display => "显示",
            Tab::Advanced => "高级",
        }
    }
}

/// 设置草稿：打开时从 Config 拷贝，保存时写回
#[derive(Debug, Clone)]
pub struct SettingsDraft {
    pub token: String,
    pub show_power: bool,
    pub show_current: bool,
    pub show_voltage: bool,
    pub show_kwh: bool,
    pub opacity: f64,
    pub always_on_top: bool,
    pub poll_interval: u64,
    pub auto_start: bool,
    pub notify_on_status_change: bool,
    pub theme: String,
    pub snap_enabled: bool,
    pub power_alert_enabled: bool,
    /// 设备功率告警阈值 (W)
    pub thresholds: HashMap<String, f64>,
    pub visible: HashMap<String, bool>,
}

impl SettingsDraft {
    pub fn from_config(cfg: &Config) -> Self {
        Self {
            token: cfg.token.clone(),
            show_power: cfg.show_power,
            show_current: cfg.show_current,
            show_voltage: cfg.show_voltage,
            show_kwh: cfg.show_kwh,
            opacity: cfg.window_opacity,
            always_on_top: cfg.window_always_on_top,
            poll_interval: cfg.poll_interval,
            auto_start: cfg.auto_start,
            notify_on_status_change: cfg.notify_on_status_change,
            theme: cfg.theme.clone(),
            snap_enabled: cfg.snap_enabled,
            power_alert_enabled: cfg.power_alert_enabled,
            thresholds: cfg
                .devices
                .iter()
                .map(|d| (d.id.clone(), d.power_alert_threshold))
                .collect(),
            visible: cfg
                .devices
                .iter()
                .map(|d| (d.id.clone(), d.visible))
                .collect(),
        }
    }

    pub fn to_defaults() -> Self {
        Self::from_config(&Config::default())
    }

    pub fn apply_to(&self, cfg: &mut Config) {
        let token = Config::normalize_token(&self.token);
        if !token.is_empty() {
            cfg.token = token;
        }
        cfg.show_power = self.show_power;
        cfg.show_current = self.show_current;
        cfg.show_voltage = self.show_voltage;
        cfg.show_kwh = self.show_kwh;
        cfg.window_opacity = self.opacity.clamp(0.5, 1.0);
        cfg.window_always_on_top = self.always_on_top;
        cfg.poll_interval = self.poll_interval.clamp(3, 300);
        cfg.auto_start = self.auto_start;
        cfg.notify_on_status_change = self.notify_on_status_change;
        cfg.snap_enabled = self.snap_enabled;
        cfg.power_alert_enabled = self.power_alert_enabled;
        cfg.theme = if matches!(
            self.theme.as_str(),
            theme::THEME_SYSTEM | theme::THEME_DARK | theme::THEME_LIGHT
        ) {
            self.theme.clone()
        } else {
            theme::THEME_SYSTEM.to_string()
        };
    }

    /// 按当前抓取到的设备列表重建 config.devices（保留未出现设备的旧配置）
    pub fn apply_devices(&self, cfg: &mut Config, devices: &[DeviceData]) {
        let mut merged: Vec<DeviceConfig> = Vec::new();
        for d in devices {
            let prev = cfg.devices.iter().find(|x| x.id == d.sn);
            merged.push(DeviceConfig {
                id: d.sn.clone(),
                name: d.name.clone(),
                visible: self.visible.get(&d.sn).copied().unwrap_or(true),
                power_alert_threshold: self
                    .thresholds
                    .get(&d.sn)
                    .copied()
                    .or_else(|| prev.map(|p| p.power_alert_threshold))
                    .unwrap_or(10.0),
            });
        }
        for old in &cfg.devices {
            if !merged.iter().any(|m| m.id == old.id) {
                let mut o = old.clone();
                if let Some(v) = self.visible.get(&old.id) {
                    o.visible = *v;
                }
                merged.push(o);
            }
        }
        cfg.devices = merged;
    }
}

/// 面板内的临时 UI 状态
#[derive(Debug, Default)]
pub struct SettingsUiState {
    pub tab: Tab,
    pub show_token: bool,
    pub confirm_clear: bool,
    pub device_status: String,
    pub token_msg: String,
}

pub enum Action {
    Close,
    Save,
    ResetDefaults,
    RefreshDevices,
    TestToken,
    RefreshToken,
    ClearData,
    StartAutoCapture,
    StartManualCapture,
}

pub struct SettingsArgs<'a> {
    pub draft: &'a mut SettingsDraft,
    pub state: &'a mut SettingsUiState,
    pub devices: &'a [DeviceData],
    pub token_valid: bool,
    pub token_expiry: Option<i64>,
    pub has_refresh_token: bool,
    pub capturing: bool,
    pub capture_log: &'a str,
    /// 玻璃底透明度系数（0.5–1.0）
    pub opacity: f32,
}

// ── 主题自适应颜色 ──

fn dim(ui: &egui::Ui) -> Color32 {
    ui.visuals().weak_text_color()
}

fn success(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(74, 222, 128)
    } else {
        Color32::from_rgb(22, 163, 74)
    }
}

fn warn(ui: &egui::Ui) -> Color32 {
    ui.visuals().warn_fg_color
}

fn error(ui: &egui::Ui) -> Color32 {
    ui.visuals().error_fg_color
}

pub fn show(ui: &mut egui::Ui, args: SettingsArgs<'_>) -> Vec<Action> {
    let mut actions = Vec::new();
    let ctx = ui.ctx().clone();
    let rect = ui.available_rect_before_wrap();

    let SettingsArgs {
        draft,
        state,
        devices,
        token_valid,
        token_expiry,
        has_refresh_token,
        capturing,
        capture_log,
        opacity,
    } = args;

    // 玻璃窗口背景 + 拖动
    let bg = ui.interact(rect, ui.scope_id().with("settings_bg"), Sense::click_and_drag());
    if bg.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let fill = theme::scale_alpha(ui.style().visuals.window_fill, opacity);
    let edge = theme::scale_alpha(ui.style().visuals.window_stroke.color, opacity);
    ui.painter().rect(
        rect,
        CornerRadius::same(10),
        fill,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    // 顶部高光线
    ui.painter().hline(
        (rect.min.x + 10.0)..=(rect.max.x - 10.0),
        rect.min.y + 1.0,
        Stroke::new(
            1.0,
            theme::scale_alpha(Color32::from_rgba_unmultiplied(255, 255, 255, 70), opacity),
        ),
    );

    Frame::new()
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);

            // ── 标题栏 ──
            ui.horizontal(|ui| {
                if ui
                    .add(egui::Button::new(RichText::new("← 返回").size(13.0)).frame(false))
                    .clicked()
                {
                    actions.push(Action::Close);
                }
                ui.label(RichText::new("设置").size(15.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("向日葵监控").size(11.0).color(dim(ui)));
                });
            });
            ui.separator();

            // ── 选项卡 ──
            ui.horizontal(|ui| {
                for tab in Tab::ALL {
                    let selected = state.tab == tab;
                    let text = RichText::new(tab.label())
                        .size(13.0)
                        .color(if selected {
                            ui.visuals().text_color()
                        } else {
                            dim(ui)
                        });
                    if ui.selectable_label(selected, text).clicked() {
                        state.tab = tab;
                        state.confirm_clear = false;
                    }
                }
            });

            // ── 内容 ──
            ScrollArea::vertical()
                .id_salt("settings_scroll")
                .max_height(400.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    match state.tab {
                        Tab::Token => token_tab(
                            ui,
                            draft,
                            state,
                            token_valid,
                            token_expiry,
                            has_refresh_token,
                            capturing,
                            capture_log,
                            &mut actions,
                        ),
                        Tab::Device => device_tab(ui, draft, state, devices, &mut actions),
                        Tab::Display => display_tab(ui, draft),
                        Tab::Advanced => advanced_tab(ui, draft, state, &mut actions),
                    }
                });

            ui.add_space(6.0);
            ui.separator();

            // ── 底部按钮 ──
            ui.horizontal(|ui| {
                if ui
                    .add(egui::Button::new(RichText::new("恢复默认").size(13.0)))
                    .clicked()
                {
                    actions.push(Action::ResetDefaults);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("保存").size(13.0).strong())
                                .fill(ACCENT),
                        )
                        .clicked()
                    {
                        actions.push(Action::Save);
                    }
                    if ui
                        .add(egui::Button::new(RichText::new("取消").size(13.0)))
                        .clicked()
                    {
                        actions.push(Action::Close);
                    }
                });
            });
        });

    actions
}

fn card(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    let visuals = ui.style().visuals.clone();
    Frame::new()
        .fill(visuals.extreme_bg_color)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .stroke(Stroke::new(1.0, visuals.window_stroke.color))
        .shadow(visuals.popup_shadow)
        .show(ui, |ui| {
            ui.label(RichText::new(title).size(12.5).strong());
            ui.add_space(4.0);
            add(ui);
        });
}

// ── Token ──

#[allow(clippy::too_many_arguments)]
fn token_tab(
    ui: &mut egui::Ui,
    draft: &mut SettingsDraft,
    state: &mut SettingsUiState,
    token_valid: bool,
    token_expiry: Option<i64>,
    has_refresh_token: bool,
    capturing: bool,
    capture_log: &str,
    actions: &mut Vec<Action>,
) {
    card(ui, "自动抓取", |ui| {
        ui.label(
            RichText::new("启动 Chrome 登录向日葵，程序自动捕获 Token")
                .size(12.0)
                .color(dim(ui)),
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !capturing,
                    egui::Button::new(RichText::new("打开登录页并自动抓取").size(12.5).strong())
                        .fill(ACCENT),
                )
                .clicked()
            {
                actions.push(Action::StartAutoCapture);
            }
            if ui
                .add_enabled(
                    !capturing,
                    egui::Button::new(RichText::new("手动抓取已打开的 Chrome").size(12.5)),
                )
                .clicked()
            {
                actions.push(Action::StartManualCapture);
            }
            if capturing {
                ui.spinner();
            }
        });
        if !capture_log.is_empty() {
            ui.label(RichText::new(capture_log).size(11.5).color(warn(ui)));
        }
    });

    card(ui, "Token 状态", |ui| {
        if draft.token.trim().is_empty() {
            ui.label(RichText::new("未设置").size(12.5).color(dim(ui)));
        } else if token_valid {
            ui.horizontal(|ui| {
                ui.label(RichText::new("有效").size(12.5).color(success(ui)));
                if let Some(exp) = token_expiry {
                    let dt = chrono::DateTime::from_timestamp(exp, 0)
                        .map(|d| d.with_timezone(&chrono::Local))
                        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!("过期于 {dt}")).size(11.5).color(dim(ui)),
                    );
                }
            });
        } else {
            ui.label(
                RichText::new("无效或已过期（可尝试刷新）")
                    .size(12.5)
                    .color(error(ui)),
            );
        }
    });

    card(ui, "Token", |ui| {
        ui.horizontal(|ui| {
            // 右对齐放置：先放「显示」按钮占住右侧，输入框吃剩余宽度。
            // 不能反过来用 desired_width(INFINITY) 再加按钮——输入框会占满整行，
            // 把按钮挤出内容区，ScrollArea 随内容扩张会连带撑大 max_rect、顶崩整个布局。
            let mut toggle = false;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let toggle_text = if state.show_token { "隐藏" } else { "显示" };
                if ui
                    .add(
                        egui::Button::new(RichText::new(toggle_text).size(11.5).color(dim(ui)))
                            .frame(false),
                    )
                    .clicked()
                {
                    toggle = true;
                }
                ui.add(
                    egui::TextEdit::singleline(&mut draft.token)
                        .password(!state.show_token)
                        .hint_text("粘贴 JWT Token 或包含 access_token 的 JSON")
                        .desired_width(f32::INFINITY),
                );
            });
            if toggle {
                state.show_token = !state.show_token;
            }
        });

        ui.horizontal(|ui| {
            if ui
                .add(egui::Button::new(RichText::new("测试连接").size(12.5)).fill(ACCENT))
                .clicked()
            {
                actions.push(Action::TestToken);
            }
            if ui
                .add_enabled(
                    has_refresh_token,
                    egui::Button::new(RichText::new("刷新 Token").size(12.5)),
                )
                .clicked()
            {
                actions.push(Action::RefreshToken);
            }
        });

        if !state.token_msg.is_empty() {
            ui.label(RichText::new(&state.token_msg).size(11.5).color(warn(ui)));
        }
    });

    ui.label(
        RichText::new(
            "获取方式：登录向日葵官网后按 F12 打开开发者工具，在 Network 中复制任意请求 Authorization: Bearer 后的 Token 粘贴到上方。",
        )
        .size(11.5)
        .color(dim(ui)),
    );
}

// ── 设备 ──

fn device_tab(
    ui: &mut egui::Ui,
    draft: &mut SettingsDraft,
    state: &mut SettingsUiState,
    devices: &[DeviceData],
    actions: &mut Vec<Action>,
) {
    ui.horizontal(|ui| {
        if ui
            .add(
                egui::Button::new(RichText::new("刷新设备列表").size(12.5).strong())
                    .fill(ACCENT),
            )
            .clicked()
        {
            state.device_status = "加载中…".into();
            actions.push(Action::RefreshDevices);
        }
        if !state.device_status.is_empty() {
            ui.label(RichText::new(&state.device_status).size(11.5).color(dim(ui)));
        }
    });

    card(ui, "功率告警", |ui| {
        ui.checkbox(&mut draft.power_alert_enabled, "启用功率低告警");
        ui.label(
            RichText::new("低于阈值时弹出提醒；功率恢复前同一设备不重复提醒。")
                .size(11.5)
                .color(dim(ui)),
        );
    });

    if devices.is_empty() {
        ui.label(
            RichText::new("暂无设备数据，请先在 Token 页配置并测试连接")
                .size(12.0)
                .color(dim(ui)),
        );
    } else {
        for d in devices {
            let visuals = ui.style().visuals.clone();
            Frame::new()
                .fill(visuals.extreme_bg_color)
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let visible = draft.visible.entry(d.sn.clone()).or_insert(true);
                        ui.checkbox(visible, "");
                        ui.label(RichText::new(&d.name).size(12.5).strong());
                        ui.label(
                            RichText::new(format!("SN {}", d.sn)).size(10.5).color(dim(ui)),
                        );
                        if draft.power_alert_enabled {
                            let th = draft
                                .thresholds
                                .entry(d.sn.clone())
                                .or_insert(10.0);
                            ui.label(
                                RichText::new("阈值").size(10.5).color(dim(ui)),
                            );
                            ui.add(
                                egui::DragValue::new(th)
                                    .range(0.1..=10000.0)
                                    .suffix(" W")
                                    .fixed_decimals(1),
                            );
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if d.online {
                                ui.label(RichText::new("在线").size(11.5).color(success(ui)));
                            } else {
                                ui.label(RichText::new("离线").size(11.5).color(dim(ui)));
                            }
                        });
                    });
                });
        }
    }
}

// ── 显示 ──

fn display_tab(ui: &mut egui::Ui, draft: &mut SettingsDraft) {
    card(ui, "外观", |ui| {
        ui.horizontal(|ui| {
            ui.label("主题");
            let choices = [
                (theme::THEME_SYSTEM, "跟随系统"),
                (theme::THEME_DARK, "深色"),
                (theme::THEME_LIGHT, "浅色"),
            ];
            for (val, label) in choices {
                let selected = draft.theme == val;
                if ui.selectable_label(selected, label).clicked() {
                    draft.theme = val.to_string();
                    // 选中即实时预览；返回/取消时由应用层回滚到已保存的偏好
                    theme::apply_theme(ui.ctx(), val);
                }
            }
        });
        ui.label(
            RichText::new("「跟随系统」会随 Windows 深浅色设置自动切换；悬浮窗始终为深色。")
                .size(11.5)
                .color(dim(ui)),
        );
    });

    card(ui, "显示内容", |ui| {
        ui.checkbox(&mut draft.show_power, "显示功率 (W)");
        ui.checkbox(&mut draft.show_current, "显示电流 (A)");
        ui.checkbox(&mut draft.show_voltage, "显示电压 (V)");
        ui.checkbox(&mut draft.show_kwh, "显示日用电量 (kWh)");
    });

    card(ui, "窗口", |ui| {
        ui.horizontal(|ui| {
            ui.label("透明度");
            let mut pct = (draft.opacity * 100.0).round() as i32;
            ui.add(egui::Slider::new(&mut pct, 50..=100).suffix("%"));
            draft.opacity = (pct as f64 / 100.0).clamp(0.5, 1.0);
        });
        ui.checkbox(&mut draft.always_on_top, "窗口置顶");
        ui.checkbox(&mut draft.snap_enabled, "窗口吸边");
        ui.label(
            RichText::new("开启后拖到屏幕边缘自动吸附隐藏，鼠标移到屏幕边缘自动弹出。")
                .size(11.5)
                .color(dim(ui)),
        );
    });

    ui.label(
        RichText::new("提示：拖动悬浮窗可移动位置，右键可打开菜单。")
            .size(11.5)
            .color(dim(ui)),
    );
}

// ── 高级 ──

fn advanced_tab(
    ui: &mut egui::Ui,
    draft: &mut SettingsDraft,
    state: &mut SettingsUiState,
    actions: &mut Vec<Action>,
) {
    card(ui, "数据更新", |ui| {
        ui.horizontal(|ui| {
            ui.label("更新间隔");
            let mut v = draft.poll_interval as i32;
            ui.add(egui::Slider::new(&mut v, 3..=300).suffix(" 秒"));
            draft.poll_interval = v.clamp(3, 300) as u64;
        });
    });

    card(ui, "系统", |ui| {
        ui.checkbox(&mut draft.auto_start, "开机自启动");
        ui.checkbox(&mut draft.notify_on_status_change, "设备状态变化时提示");
    });

    card(ui, "数据管理", |ui| {
        if state.confirm_clear {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("确定清除所有数据（Token、设备）？")
                        .size(12.0)
                        .color(error(ui)),
                );
                if ui.button("确认清除").clicked() {
                    state.confirm_clear = false;
                    actions.push(Action::ClearData);
                }
                if ui.button("取消").clicked() {
                    state.confirm_clear = false;
                }
            });
        } else if ui
            .add(
                egui::Button::new(RichText::new("清除所有数据").size(12.5))
                    .fill(Color32::from_rgb(220, 38, 38)),
            )
            .clicked()
        {
            state.confirm_clear = true;
        }
    });
}
