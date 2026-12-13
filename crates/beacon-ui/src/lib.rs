//! Beacon desktop user interface.
//!
//! The UI is a thin layer over the command and project crates. Every edit is
//! dispatched as a [`beacon_command::Command`], which keeps the desktop shell
//! and future AI/MCP automation on the same code path.

#![forbid(unsafe_code)]

mod app;
mod demo;
mod theme;
mod timeline_view;

use eframe::egui;

/// Runs the Beacon desktop application.
///
/// # Errors
///
/// Returns an error when the window or GPU backend cannot be initialized.
pub fn run() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Beacon")
            .with_app_id("beacon")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1024.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Beacon",
        options,
        Box::new(|cc| Ok(Box::new(app::BeaconApp::new(cc)))),
    )
}
