//! 窗口吸边：拖到屏幕边缘吸附隐藏，悬停指示条弹出
//!
//! 坐标约定：egui 的点（points）为逻辑坐标；Win32 API 返回物理像素，
//! 通过 `pixels_per_point` 换算。

use std::time::Instant;

use egui::{Pos2, Rect, Vec2, ViewportCommand};

use crate::config::Config;
use crate::win;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
}

impl Edge {
    pub fn as_str(self) -> &'static str {
        match self {
            Edge::Left => "left",
            Edge::Right => "right",
            Edge::Top => "top",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "left" => Some(Edge::Left),
            "right" => Some(Edge::Right),
            "top" => Some(Edge::Top),
            _ => None,
        }
    }
}

struct Anim {
    from: Pos2,
    to: Pos2,
    start: Instant,
}

const ANIM_DURATION: f32 = 0.15;

pub struct Snap {
    pub enabled: bool,
    pub threshold: f32,
    pub indicator: f32,
    /// 当前吸附的边缘（None = 未吸附）
    pub edge: Option<Edge>,
    /// 是否已弹出（完全在屏幕内）
    pub popped: bool,
    anim: Option<Anim>,
    restore_done: bool,
}

impl Snap {
    pub fn from_config(cfg: &Config) -> Self {
        Self {
            enabled: cfg.snap_enabled,
            threshold: cfg.snap_threshold as f32,
            indicator: 12.0,
            edge: cfg.snap_edge.as_deref().and_then(Edge::from_str),
            popped: false,
            anim: None,
            restore_done: false,
        }
    }

    /// 更新启用状态；关闭时若仍在吸附则立即清除
    pub fn set_enabled(&mut self, ctx: &egui::Context, cfg: &mut Config, enabled: bool) {
        self.enabled = enabled;
        if !enabled && self.edge.is_some() {
            self.edge = None;
            self.popped = false;
            self.anim = None;
            cfg.snap_edge = None;
            if let Some(p) = current_pos(ctx) {
                cfg.window_position = [p.x as f64, p.y as f64];
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.edge.is_some()
    }

    /// 拖动开始：清除吸附状态
    pub fn on_drag_start(&mut self, ctx: &egui::Context, cfg: &mut Config) {
        if self.edge.is_some() {
            self.edge = None;
            self.popped = false;
            self.anim = None;
            cfg.snap_edge = None;
            if let Some(p) = current_pos(ctx) {
                cfg.window_position = [p.x as f64, p.y as f64];
            }
        }
    }

    /// 拖动结束：光标靠近屏幕边缘则吸附
    pub fn on_drag_end(&mut self, ctx: &egui::Context, cfg: &mut Config, win: Rect) {
        if !self.enabled {
            return;
        }
        let ppp = ctx.pixels_per_point();
        let (cx, cy) = win::cursor_pos_physical();
        let (wx, wy, wr, wb) = win::work_area_at(cx, cy);
        let (wl, wt) = (wx as f32 / ppp, wy as f32 / ppp);
        let wr = wr as f32 / ppp;
        let _ = wb;

        let cursor = cursor_logical(ctx);
        let edge = if cursor.x >= wr - self.threshold {
            Some(Edge::Right)
        } else if cursor.x <= wl + self.threshold {
            Some(Edge::Left)
        } else if cursor.y <= wt + self.threshold {
            Some(Edge::Top)
        } else {
            None
        };

        if let Some(edge) = edge {
            self.snap_to(ctx, cfg, edge, win, true);
        }
    }

    fn snap_to(
        &mut self,
        ctx: &egui::Context,
        cfg: &mut Config,
        edge: Edge,
        win: Rect,
        animate: bool,
    ) {
        let ppp = ctx.pixels_per_point();
        let center = win.center();
        let (px, py) = ((center.x * ppp) as i32, (center.y * ppp) as i32);
        let (wl, wt, wr, _wb) = win::work_area_at(px, py);
        let (wl, wt, wr) = (wl as f32 / ppp, wt as f32 / ppp, wr as f32 / ppp);

        let target = match edge {
            Edge::Right => Pos2::new(wr - self.indicator, win.min.y),
            Edge::Left => Pos2::new(wl - (win.width() - self.indicator), win.min.y),
            Edge::Top => Pos2::new(win.min.x, wt - (win.height() - self.indicator)),
        };

        let first = self.edge.is_none();
        self.edge = Some(edge);
        self.popped = false;

        if animate {
            let from = current_pos(ctx).unwrap_or(win.min);
            self.anim = Some(Anim {
                from,
                to: target,
                start: Instant::now(),
            });
        } else {
            self.anim = None;
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(target));
        }

        if first {
            cfg.snap_edge = Some(edge.as_str().to_string());
        }
        cfg.window_position = [target.x as f64, target.y as f64];
    }

    /// 启动后恢复上次的吸附状态
    pub fn restore_if_needed(
        &mut self,
        ctx: &egui::Context,
        cfg: &mut Config,
        win: Rect,
    ) {
        if self.restore_done {
            return;
        }
        self.restore_done = true;
        if !self.enabled {
            self.edge = None;
            return;
        }
        if let Some(edge) = self.edge {
            self.snap_to(ctx, cfg, edge, win, false);
        }
    }

    /// 每帧驱动：动画推进 + 悬停弹出/缩回
    pub fn tick(&mut self, ctx: &egui::Context, win: Option<Rect>) {
        // 设置中关闭了吸边 → 清除
        if !self.enabled && self.edge.is_some() {
            self.edge = None;
            self.popped = false;
            self.anim = None;
        }

        // 动画
        if let Some(anim) = &self.anim {
            let t = anim.start.elapsed().as_secs_f32() / ANIM_DURATION;
            if t >= 1.0 {
                let to = anim.to;
                self.anim = None;
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(to));
            } else {
                let e = 1.0 - (1.0 - t).powi(3); // ease-out cubic
                let pos = anim.from + (anim.to - anim.from) * e;
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
                ctx.request_repaint();
            }
        }

        let (Some(edge), Some(rect)) = (self.edge, win) else {
            return;
        };
        if self.anim.is_some() {
            return; // 动画期间不处理悬停
        }

        let cursor = cursor_logical(ctx);
        if !self.popped {
            if strip_rect(rect, edge, self.indicator).contains(cursor) {
                self.popped = true;
                let target = pop_target(ctx, rect, edge, self.indicator);
                let from = current_pos(ctx).unwrap_or(rect.min);
                self.anim = Some(Anim {
                    from,
                    to: target,
                    start: Instant::now(),
                });
                ctx.request_repaint();
            }
        } else if !rect.contains(cursor) {
            self.popped = false;
            let target = snap_target(ctx, rect, edge, self.indicator);
            let from = current_pos(ctx).unwrap_or(rect.min);
            self.anim = Some(Anim {
                from,
                to: target,
                start: Instant::now(),
            });
            ctx.request_repaint();
        }
    }
}

/// 吸附状态下可见的指示条区域（窗口坐标系）
pub fn strip_rect(rect: Rect, edge: Edge, indicator: f32) -> Rect {
    match edge {
        Edge::Right => Rect::from_min_size(rect.min, Vec2::new(indicator, rect.height())),
        Edge::Left => Rect::from_min_size(
            Pos2::new(rect.max.x - indicator, rect.min.y),
            Vec2::new(indicator, rect.height()),
        ),
        Edge::Top => Rect::from_min_size(
            Pos2::new(rect.min.x, rect.max.y - indicator),
            Vec2::new(rect.width(), indicator),
        ),
    }
}

/// 吸附目标位置（窗口大部分在屏幕外，只露指示条）
fn snap_target(ctx: &egui::Context, rect: Rect, edge: Edge, indicator: f32) -> Pos2 {
    let ppp = ctx.pixels_per_point();
    let center = rect.center();
    let (wl, wt, wr, _wb) = win::work_area_at((center.x * ppp) as i32, (center.y * ppp) as i32);
    let (wl, wt, wr) = (wl as f32 / ppp, wt as f32 / ppp, wr as f32 / ppp);
    match edge {
        Edge::Right => Pos2::new(wr - indicator, rect.min.y),
        Edge::Left => Pos2::new(wl - (rect.width() - indicator), rect.min.y),
        Edge::Top => Pos2::new(rect.min.x, wt - (rect.height() - indicator)),
    }
}

/// 弹出目标位置（完全在屏幕内，贴着同一条边）
fn pop_target(ctx: &egui::Context, rect: Rect, edge: Edge, _indicator: f32) -> Pos2 {
    let ppp = ctx.pixels_per_point();
    let center = rect.center();
    let (wl, wt, wr, _) = win::work_area_at((center.x * ppp) as i32, (center.y * ppp) as i32);
    let (wl, wt, wr) = (wl as f32 / ppp, wt as f32 / ppp, wr as f32 / ppp);
    match edge {
        Edge::Right => Pos2::new(wr - rect.width(), rect.min.y),
        Edge::Left => Pos2::new(wl, rect.min.y),
        Edge::Top => Pos2::new(rect.min.x, wt),
    }
}

fn cursor_logical(ctx: &egui::Context) -> Pos2 {
    let ppp = ctx.pixels_per_point();
    let (x, y) = win::cursor_pos_physical();
    Pos2::new(x as f32 / ppp, y as f32 / ppp)
}

fn current_pos(ctx: &egui::Context) -> Option<Pos2> {
    ctx.input(|i| i.viewport().outer_rect).map(|r| r.min)
}
