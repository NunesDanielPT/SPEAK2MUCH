//! SPEAK2MUCH for Windows and Linux (the app itself lives in lib.rs).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> eframe::Result<()> {
    speak2much::run_desktop()
}
