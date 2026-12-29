//! megacook — Native context-aware prompt precision assistant built with Rune.

pub mod adapters;
pub mod analyzer;
pub mod autostart;
pub mod config;
pub mod context;
pub mod doctor;
pub mod platform;
pub mod pty_wrapper;
pub mod ui;
pub mod vocab;

/// Shared GUI entry point used by both `megacook` and the Windows GUI-subsystem `megacook-gui`.
/// Enforces single-instance: if another instance is already running, asks it to open Vocab/Settings
/// (or exits silently when launched with `--background`).
pub fn run_gui_entry(background: bool, open_settings: bool) {
    let is_headless = std::env::args().any(|a| {
        a == "--snap" || a == "--script" || a == "--tree" || a == "--html"
    });
    if !is_headless && context::ipc::ping_running_instance() {
        if !background {
            let cmd = if open_settings {
                context::ipc::ControlCommand::OpenSettings
            } else {
                context::ipc::ControlCommand::OpenVocab
            };
            let _ = context::ipc::send_control_command(cmd);
        }
        return;
    }

    let mode = if open_settings {
        ui::SurfaceMode::SettingsWindow
    } else {
        ui::SurfaceMode::MainWindow
    };
    ui::run_app_with_options(mode, None, !background);
}
