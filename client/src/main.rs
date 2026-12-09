//! SPEAK2MUCH: voice client with P2P screen sharing.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod audio;
mod config;
mod hotkeys;
mod links;
mod net;
mod os;
mod servers;
mod stream;
mod tray;
mod ui;
mod updater;

use eframe::egui;
use std::sync::Arc;

fn main() -> eframe::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let minimized = std::env::args().any(|a| a == "--minimized");
    // opened from an invite link: give it to the app that's already open, if any
    if let Some(link) = links::from_args() {
        if links::forward(&link) {
            return Ok(());
        }
        links::push(link);
    }
    updater::cleanup_old();
    os::register_invite_links();

    let icon = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .ok()
        .map(|i| {
            let i = i.to_rgba8();
            egui::IconData {
                width: i.width(),
                height: i.height(),
                rgba: i.into_raw(),
            }
        });
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("SPEAK2MUCH")
        .with_inner_size([1240.0, 780.0])
        .with_min_inner_size([900.0, 580.0])
        .with_app_id("speak2much")
        // the in-game overlay is a see-through window; OpenGL needs this from the start
        .with_transparent(true);
    if let Some(i) = icon {
        viewport = viewport.with_icon(Arc::new(i));
    }
    let options = eframe::NativeOptions {
        viewport,
        vsync: true,
        ..Default::default()
    };
    eframe::run_native(
        "SPEAK2MUCH",
        options,
        Box::new(move |cc| Ok(Box::new(ui::app::App::new(cc, minimized)))),
    )
}
