//! 主题：磨玻璃（glassmorphism）风格，支持「跟随系统 / 深色 / 浅色」
//!
//! - 系统级模糊：Win11 亚克力 / Win10 SetWindowCompositionAttribute（win.rs）
//! - 界面级玻璃：半透明白色分层填充、发丝描边、柔和阴影（本文件 + 各 UI）
//! - 悬浮窗始终使用下方的固定深色玻璃配色

use egui::{Color32, CornerRadius, Stroke, ThemePreference, Visuals};

pub const THEME_SYSTEM: &str = "system";
pub const THEME_DARK: &str = "dark";
pub const THEME_LIGHT: &str = "light";

pub fn preference_from(name: &str) -> ThemePreference {
    match name {
        THEME_DARK => ThemePreference::Dark,
        THEME_LIGHT => ThemePreference::Light,
        _ => ThemePreference::System,
    }
}

/// 应用外观偏好：设置主题偏好并填充 Dark/Light 两套 visuals
pub fn apply_theme(ctx: &egui::Context, theme_name: &str) {
    let preference = preference_from(theme_name);
    ctx.options_mut(|o| {
        o.theme_preference = preference;
    });
    ctx.set_visuals_of(egui::Theme::Dark, build_visuals(true));
    ctx.set_visuals_of(egui::Theme::Light, build_visuals(false));

    // 关闭标签文本选中（悬浮窗拖动与文本选择冲突）
    for t in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(t, |s| {
            s.interaction.selectable_labels = false;
            s.interaction.multi_widget_text_select = false;
        });
    }
}

/// 按透明度系数缩放颜色 alpha（窗口透明度设置）
pub fn scale_alpha(c: Color32, k: f32) -> Color32 {
    let a = (c.a() as f32 * k.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn glass(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn build_visuals(dark: bool) -> Visuals {
    let mut visuals = if dark { Visuals::dark() } else { Visuals::light() };
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    if dark {
        // 玻璃底：半透明深色，背后亚克力模糊透出
        visuals.window_fill = glass(30, 31, 38, 210);
        visuals.panel_fill = glass(255, 255, 255, 10);
        // 卡片/输入框：更亮一层的白色蒙层
        visuals.extreme_bg_color = glass(255, 255, 255, 16);
        visuals.text_edit_bg_color = Some(glass(0, 0, 0, 70));
        // 发丝描边（玻璃边缘高光）
        visuals.window_stroke = Stroke::new(1.0, glass(255, 255, 255, 42));
        // 控件底色：白色蒙层
        visuals.widgets.noninteractive.bg_fill = glass(255, 255, 255, 24);
        visuals.widgets.noninteractive.bg_stroke =
            Stroke::new(1.0, glass(255, 255, 255, 28));
        visuals.widgets.inactive.weak_bg_fill = glass(255, 255, 255, 42);
        visuals.widgets.inactive.bg_stroke =
            Stroke::new(1.0, glass(255, 255, 255, 55));
        visuals.widgets.hovered.weak_bg_fill = glass(255, 255, 255, 72);
        visuals.widgets.hovered.bg_stroke =
            Stroke::new(1.0, glass(255, 255, 255, 90));
        visuals.widgets.active.weak_bg_fill = glass(255, 255, 255, 95);
        visuals.selection.bg_fill = Color32::from_rgb(59, 130, 246);
    } else {
        visuals.window_fill = glass(250, 250, 252, 215);
        visuals.panel_fill = glass(255, 255, 255, 90);
        visuals.extreme_bg_color = glass(255, 255, 255, 150);
        visuals.text_edit_bg_color = Some(glass(255, 255, 255, 160));
        visuals.window_stroke = Stroke::new(1.0, glass(255, 255, 255, 160));
        visuals.widgets.noninteractive.bg_fill = glass(0, 0, 0, 18);
        visuals.widgets.noninteractive.bg_stroke =
            Stroke::new(1.0, glass(0, 0, 0, 30));
        visuals.widgets.inactive.weak_bg_fill = glass(255, 255, 255, 140);
        visuals.widgets.inactive.bg_stroke =
            Stroke::new(1.0, glass(0, 0, 0, 40));
        visuals.widgets.hovered.weak_bg_fill = glass(255, 255, 255, 200);
        visuals.widgets.hovered.bg_stroke =
            Stroke::new(1.0, glass(0, 0, 0, 55));
        visuals.widgets.active.weak_bg_fill = glass(235, 240, 255, 230);
        visuals.selection.bg_fill = Color32::from_rgb(37, 99, 235);
    }
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);

    // 玻璃卡片阴影
    visuals.window_shadow = egui::Shadow {
        offset: [0, 3],
        blur: 12,
        spread: 0,
        color: if dark {
            Color32::from_rgba_unmultiplied(0, 0, 0, 90)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 50)
        },
    };
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: if dark {
            Color32::from_rgba_unmultiplied(0, 0, 0, 110)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 60)
        },
    };
    visuals
}

// ── 悬浮窗固定深色玻璃配色（与主题偏好无关） ──

pub const TEXT: Color32 = Color32::from_rgb(240, 240, 245);
pub const TEXT_DIM: Color32 = Color32::from_rgb(150, 150, 160);
pub const GREEN: Color32 = Color32::from_rgb(74, 222, 128);
pub const RED: Color32 = Color32::from_rgb(248, 113, 113);
pub const AMBER: Color32 = Color32::from_rgb(251, 191, 36);
pub const ACCENT: Color32 = Color32::from_rgb(59, 130, 246);

/// 悬浮窗玻璃底色（更深、更透，突出亚克力模糊）
pub fn bg() -> Color32 {
    Color32::from_rgba_unmultiplied(30, 31, 38, 178)
}

/// 悬浮窗发丝描边
pub fn border() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, 46)
}

/// 顶部高光线颜色
pub fn highlight() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, 70)
}
