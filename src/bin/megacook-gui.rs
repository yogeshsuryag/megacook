//! GUI-subsystem launcher for megacook.
//! On Windows this uses `windows_subsystem = "windows"` so Start Menu and Login autostart
//! never flash a console window, while `megacook.exe` remains a full console CLI.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let background = args.iter().any(|a| a == "--background" || a == "-b");
    let open_settings = args.iter().any(|a| a == "settings" || a == "--settings");
    megacook::run_gui_entry(background, open_settings);
}
