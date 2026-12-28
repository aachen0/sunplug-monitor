//! 悬浮窗紧凑视图：设备状态列表（操作入口为右键菜单 / 托盘）

use egui::{
    Align, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, StrokeKind,
    ViewportCommand,
};

use crate::theme::{self, GREEN, RED, TEXT, TEXT_DIM};

pub enum Action {
    /// 右键点击，请求弹出原生右键菜单
    OpenContextMenu,
    DragStarted,
    DragEnded,
}

pub struct Row {
    pub name: String,
    pub online: bool,
    pub metrics: String,
}

/// 绘制悬浮窗内容；返回用户动作。
/// `hint` 为需要居中提示的信息（如未配置 Token）。
/// `status` 为底部的临时状态提示（无提示时不占位）。
/// `snap_edge` 非空且处于收起状态时，只露出干净玻璃边（不绘制内容）。
/// `opacity` 为玻璃底透明度系数（0.5–1.0）。
pub fn show(
    ui: &mut egui::Ui,
    rows: &[Row],
    hint: Option<&str>,
    status: Option<&str>,
    snap_edge: Option<crate::snap::Edge>,
    opacity: f32,
) -> Option<Action> {
    let mut action = None;
    let ctx = ui.ctx().clone();
    let rect = ui.available_rect_before_wrap();

    // 背景交互：拖动 + 右键请求菜单
    let bg = ui.interact(rect, ui.scope_id().with("float_bg"), Sense::click_and_drag());
    if bg.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        action = Some(Action::DragStarted);
    }
    if bg.drag_stopped() {
        action = Some(Action::DragEnded);
    }
    if bg.secondary_clicked() {
        action = Some(Action::OpenContextMenu);
    }

    let fill = theme::scale_alpha(theme::bg(), opacity);
    let edge = theme::scale_alpha(theme::border(), opacity);

    // 玻璃背景铺满窗口（窗口尚未贴合内容时也不会露出透明缝隙）
    ui.painter().rect(
        rect,
        CornerRadius::same(10),
        fill,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    // 顶部高光线（玻璃上缘反光）
    ui.painter().hline(
        (rect.min.x + 8.0)..=(rect.max.x - 8.0),
        rect.min.y + 1.0,
        Stroke::new(1.0, theme::scale_alpha(theme::highlight(), opacity)),
    );

    Frame::new()
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);

            if !rows.is_empty() {
                for row in rows {
                    ui.horizontal(|ui| {
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
                        let color = if row.online { GREEN } else { RED };
                        ui.painter().circle_filled(dot_rect.center(), 3.5, color);

                        ui.label(
                            RichText::new(&row.name)
                                .size(12.0)
                                .strong()
                                .color(TEXT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(&row.metrics)
                                    .size(12.0)
                                    .color(if row.online { GREEN } else { TEXT_DIM }),
                            );
                        });
                    });
                }
            } else if let Some(hint) = hint {
                ui.vertical_centered(|ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new(hint).size(12.0).color(theme::AMBER));
                    ui.add_space(4.0);
                });
            }

            // 临时状态提示（仅在有内容时显示）
            if let Some(status) = status {
                let (sep_rect, _) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().hline(
                    sep_rect.x_range(),
                    sep_rect.center().y,
                    Stroke::new(1.0, theme::border()),
                );
                ui.horizontal(|ui| {
                    ui.label(RichText::new(status).size(11.0).color(theme::AMBER));
                });
            }
        });

    // 吸边收起状态：重新铺一层干净玻璃，遮住内容（不绘制蓝色拉块）
    if snap_edge.is_some() {
        ui.painter().rect(
            rect,
            CornerRadius::same(10),
            fill,
            Stroke::new(1.0, edge),
            StrokeKind::Inside,
        );
        ui.painter().hline(
            (rect.min.x + 8.0)..=(rect.max.x - 8.0),
            rect.min.y + 1.0,
            Stroke::new(1.0, theme::scale_alpha(theme::highlight(), opacity)),
        );
    }

    // 自适应窗口尺寸：
    // 不能用 min_rect().x —— 行内的 right_to_left 布局会把 min_rect 撑到整个窗口宽度，
    // 导致窗口永远无法收缩；宽度按文本实测计算。
    let mut desired_w = 0.0_f32;
    let body_font = egui::TextStyle::Body.resolve(ui.style());
    let small_font = egui::TextStyle::Small.resolve(ui.style());
    let measure = |text: &str, font: egui::FontId| -> f32 {
        ui.painter()
            .layout_no_wrap(text.to_string(), font, egui::Color32::WHITE)
            .size()
            .x
    };
    for row in rows {
        let w = 8.0 + 6.0 + measure(&row.name, body_font.clone()) + 6.0
            + measure(&row.metrics, body_font.clone());
        desired_w = desired_w.max(w);
    }
    if let Some(h) = hint {
        desired_w = desired_w.max(measure(h, small_font.clone()));
    }
    if let Some(s) = status {
        desired_w = desired_w.max(measure(s, small_font.clone()));
    }
    desired_w += 20.0 + 18.0; // Frame 左右留白 + 呼吸空间

    let desired = egui::vec2(
        desired_w.clamp(170.0, 380.0),
        ui.min_rect().size().y.max(46.0),
    );
    if let Some(ir) = ctx.input(|i| i.viewport().inner_rect) {
        let d = ir.size() - desired;
        if d.x.abs() > 1.0 || d.y.abs() > 1.0 {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(desired));
        }
    }

    action
}

/// 右键菜单所属的独立子窗口 viewport id
pub fn ctx_menu_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("sunplug-ctx-menu")
}

/// 右键菜单内容（渲染在独立子窗口中，不受悬浮窗裁剪）。
/// 返回 true 表示应关闭菜单（选中项或按了 Esc）。
pub fn ctx_menu_contents(ui: &mut egui::Ui, picked: &mut Option<&'static str>) -> bool {
    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let visuals = ui.style().visuals.clone();

    // 宽度按最长菜单项实测，避免过宽
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut text_w = 0.0_f32;
    for t in ["找到窗口", "最小化到托盘", "打开设置", "退出"] {
        let w = ui
            .painter()
            .layout_no_wrap(t.to_string(), font.clone(), egui::Color32::WHITE)
            .size()
            .x;
        text_w = text_w.max(w);
    }
    let btn_w = text_w + 22.0;

    // 分隔线必须固定为内容宽度：ui.separator() 会按 available 宽度分配，
    // 把 min_rect 撑到当前窗口宽度，子窗口宽度就永远收缩不下来。
    let sep = |ui: &mut egui::Ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(btn_w, 6.0), Sense::hover());
        ui.painter().hline(
            rect.x_range(),
            rect.center().y,
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
    };

    egui::Frame::new()
        .fill(visuals.window_fill)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(6, 5))
        .stroke(Stroke::new(1.0, visuals.window_stroke.color))
        .show(ui, |ui| {
            let h = 26.0;
            if ui
                .add_sized([btn_w, h], egui::Button::new("找到窗口").frame(false))
                .clicked()
            {
                *picked = Some("find");
            }
            if ui
                .add_sized([btn_w, h], egui::Button::new("最小化到托盘").frame(false))
                .clicked()
            {
                *picked = Some("toggle");
            }
            sep(ui);
            if ui
                .add_sized([btn_w, h], egui::Button::new("打开设置").frame(false))
                .clicked()
            {
                *picked = Some("settings");
            }
            sep(ui);
            if ui
                .add_sized([btn_w, h], egui::Button::new("退出").frame(false))
                .clicked()
            {
                *picked = Some("quit");
            }
        });

    // 让子窗口贴合菜单内容
    let size = ui.min_rect().size();
    let ctx = ui.ctx().clone();
    let needs_resize = match ctx.input(|i| i.viewport().inner_rect) {
        None => true,
        Some(r) => {
            let d = r.size() - size;
            d.x.abs() > 1.0 || d.y.abs() > 1.0
        }
    };
    if needs_resize {
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
    }

    esc || picked.is_some()
}
