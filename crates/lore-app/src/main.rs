#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod catalog_worker;
mod images;
mod inspection_worker;
mod logging;
#[cfg(test)]
mod profiling;
mod search_worker;
mod startup;
mod theme;
mod views;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result {
    logging::install();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([1000.0, 640.0])
            .with_title("Lore"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    let result = eframe::run_native(
        "Lore",
        options,
        Box::new(|cc| Ok(Box::new(app::LoreApp::new(cc)?))),
    );
    if let Err(error) = &result {
        tracing::error!(%error, "Lore could not start");
    }
    result
}
