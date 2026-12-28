//! SPEAK2MUCH: voice client with P2P screen sharing.
//! The same app runs on Windows/Linux (the `speak2much` program) and on Android
//! (the `speak2much-android` library, see /android).

#[macro_use]
pub mod i18n;
#[cfg(target_os = "android")]
pub mod android;
pub mod audio;
pub mod chatlog;
pub mod config;
pub mod hotkeys;
pub mod links;
pub mod net;
pub mod os;
pub mod servers;
#[cfg(not(target_os = "android"))]
pub mod stats;
pub mod stream;
pub mod tray;
pub mod ui;
pub mod updater;

use eframe::egui;
use std::sync::Arc;

/// True on phones: the layout changes (one page at a time, big buttons).
pub fn mobile() -> bool {
    cfg!(target_os = "android")
        || std::env::var("S2M_MOBILE")
            .map(|v| v == "1")
            .unwrap_or(false)
}

/// The PC app.
pub fn run_desktop() -> eframe::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    // set the NVIDIA driver profile and leave (the installer and the app run this)
    if std::env::args().any(|a| a == "--nvidia-profile") {
        std::process::exit(os::nvidia_profile_now());
    }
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
    os::nvidia_profile_once();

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
        .with_inner_size(if mobile() {
            [412.0, 860.0]
        } else {
            [1240.0, 780.0]
        })
        .with_min_inner_size(if mobile() {
            [320.0, 480.0]
        } else {
            [900.0, 580.0]
        })
        // Not see-through: on Windows a transparent window gets WS_EX_NOREDIRECTIONBITMAP
        // + DWM blur-behind, and OpenGL drawn into it flickers black while the screen is
        // being captured (going live) and the GPU is busy (watching a live). The in-game
        // overlays are their own windows, keyed on black (LWA_COLORKEY), and stay
        // see-through without it.
        .with_app_id("speak2much");
    if let Some(i) = icon {
        viewport = viewport.with_icon(Arc::new(i));
    }
    let options = eframe::NativeOptions {
        viewport,
        vsync: true,
        // window size and place, side panel widths: as they were left
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(
        "SPEAK2MUCH",
        options,
        Box::new(move |cc| Ok(Box::new(ui::app::App::new(cc, minimized)))),
    )
}
