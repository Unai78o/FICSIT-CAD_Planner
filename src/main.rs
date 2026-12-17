#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod blueprint;
mod game_data;
mod optimizer;
mod router;
mod updater;

use app::PlannerApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1380.0, 860.0])
            .with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "FICSIT CAD · Satisfactory Factory Planner & Optimizer",
        options,
        Box::new(|cc| Ok(Box::new(PlannerApp::new(cc)))),
    )
}
