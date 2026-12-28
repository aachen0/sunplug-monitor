//! 向日葵硬件状态监测 - Windows 悬浮窗（Rust 版）
//!
//! GUI 子系统：双击运行不弹出控制台窗口。
#![windows_subsystem = "windows"]

mod api;
mod app;
mod autostart;
mod capture;
mod config;
mod poll;
mod snap;
mod theme;
mod token;
mod tray;
mod ui_floating;
mod ui_settings;
mod win;

fn main() -> eframe::Result {
    let start_minimized = std::env::args().any(|a| a == "--minimize");
    let config = config::Config::load();

    let viewport = egui::ViewportBuilder::default()
        .with_title("向日葵监控")
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_inner_size(egui::vec2(230.0, 96.0))
        .with_position(egui::pos2(
            config.window_position[0] as f32,
            config.window_position[1] as f32,
        ))
        .with_always_on_top_if(config.window_always_on_top);

    let options = eframe::NativeOptions {
        viewport,
        centered: false,
        ..Default::default()
    };

    eframe::run_native(
        "sunplug-monitor",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, config, start_minimized)))),
    )
}

/// 便捷扩展：按配置决定是否置顶
trait WithAlwaysOnTopIf {
    fn with_always_on_top_if(self, yes: bool) -> egui::ViewportBuilder;
}

impl WithAlwaysOnTopIf for egui::ViewportBuilder {
    fn with_always_on_top_if(self, yes: bool) -> egui::ViewportBuilder {
        if yes {
            self.with_always_on_top()
        } else {
            self
        }
    }
}
