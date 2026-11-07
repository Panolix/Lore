#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod images;
mod theme;
mod views;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1320.0, 840.0])
            .with_min_inner_size([1100.0, 700.0])
            .with_title("Folio"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "Folio",
        options,
        Box::new(|cc| Ok(Box::new(app::FolioApp::new(cc)))),
    )
}
