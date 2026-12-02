//! DeckelLink desktop application (egui).
//!
//! Safety rules as in the Python version: nothing is sent automatically, every transfer is
//! confirmed immediately before it starts, simulation and real operation are visually
//! distinct, port I/O runs only in worker threads, originals are never modified.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing))]

pub mod app;
pub mod app_extra;
pub mod applog;
pub mod backup_app;
pub mod help_app;
pub mod lib_app;
pub mod logic;
pub mod prog_app;
pub mod run_app;
pub mod sim_app;
pub mod smoke;
pub mod theme;
pub mod tool_app;
pub mod tool_cam;
pub mod ui;
pub mod ui_cam;
pub mod ui_extra;
pub mod ui_help;
pub mod ui_lib;
pub mod ui_run;
pub mod ui_sim;
pub mod ui_tool3d;
pub mod ui_tools;
pub mod worker;

use deckellink_core::appdata::AppPaths;

/// eframe adapter around [`app::DeckelApp`].
#[derive(Debug)]
pub struct EframeApp {
    pub app: app::DeckelApp,
}

impl EframeApp {
    pub fn new(ctx: &egui::Context, paths: AppPaths) -> Self {
        Self { app: app::DeckelApp::new(ctx.clone(), paths) }
    }
}

impl eframe::App for EframeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui::show(&mut self.app, ui);
        self.app.update();
    }
}
