//! The MVSD `AutoCut` window.

#![forbid(unsafe_code)]
// no console behind the window
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod audio_window;
mod length_window;
mod player;
mod session;
mod theme;
mod titlebar;
mod viewer;
mod widgets;

use std::path::PathBuf;
use std::process::ExitCode;

use eframe::egui;
use mvsd_autocut_core::paths::AppDirs;

/// The usual folders, or those under `MVSD_DATA_DIR` for trials that must not
/// consume a real montage number.
fn data_dirs() -> mvsd_autocut_core::Result<AppDirs> {
    match std::env::var_os("MVSD_DATA_DIR").map(PathBuf::from) {
        Some(root) => Ok(AppDirs {
            config: root.join("config"),
            cache: root.join("cache"),
        }),
        None => AppDirs::locate(),
    }
}

fn main() -> ExitCode {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MVSD AutoCut")
            .with_decorations(false)
            .with_transparent(true)
            // Fits a 1080p screen scaled to 125 %, above the taskbar.
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([1100.0, 660.0])
            .with_drag_and_drop(true)
            .with_icon(icon()),
        centered: true,
        ..Default::default()
    };
    // A folder given on the command line, or dropped on the executable, is opened.
    let folder = std::env::args_os().nth(1).map(PathBuf::from);
    let result = data_dirs().map_err(|e| e.to_string()).and_then(|dirs| {
        eframe::run_native(
            "MVSD AutoCut",
            options,
            Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx, dirs, folder)))),
        )
        .map_err(|e| e.to_string())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // There may be no console: a dialog is the only place left.
            rfd::MessageDialog::new()
                .set_title("MVSD AutoCut")
                .set_description(error)
                .show();
            ExitCode::FAILURE
        }
    }
}

/// Side of the logo carried by the program, in pixels.
pub const LOGO_SIDE: u16 = 128;
/// The logo as raw RGBA, made from the same drawing as the icon of the executable.
pub const LOGO: &[u8] = include_bytes!("../../../assets/logo128.rgba");

fn icon() -> egui::IconData {
    egui::IconData {
        rgba: LOGO.to_vec(),
        width: LOGO_SIDE.into(),
        height: LOGO_SIDE.into(),
    }
}
