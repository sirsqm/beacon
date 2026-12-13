//! Beacon application entry point.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tracing_subscriber::EnvFilter;

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    if let Err(error) = beacon_ui::run() {
        tracing::error!("failed to start Beacon: {error}");
        eprintln!("failed to start Beacon: {error}");
        std::process::exit(1);
    }
}
