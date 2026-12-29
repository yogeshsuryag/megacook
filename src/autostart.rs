//! Cross-platform Launch-at-Login management (Linux XDG autostart, macOS LaunchAgent,
//! Windows HKCU\Software\Microsoft\Windows\CurrentVersion\Run via Rune's native login_item).

#[cfg(not(target_os = "windows"))]
use std::path::PathBuf;

pub const APP_ID: &str = "tech.hacx.megacook";

#[cfg(target_os = "linux")]
pub fn linux_autostart_path() -> PathBuf {
    let base = dirs::config_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".config"));
    base.join("autostart").join("megacook.desktop")
}

#[cfg(target_os = "macos")]
pub fn macos_launch_agent_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{APP_ID}.plist"))
}

#[cfg(not(target_os = "windows"))]
fn preferred_gui_exe() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = dirs::home_dir() {
            let bundle_exe = home.join("Applications/megacook.app/Contents/MacOS/megacook");
            if bundle_exe.is_file() {
                return bundle_exe;
            }
        }
    }
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("megacook"))
}

/// Enable or disable Launch at Login for megacook (launches hidden with `--background`).
pub fn set_launch_at_login(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let path = linux_autostart_path();
        if !enabled {
            if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|e| format!("Failed to remove {}: {e}", path.display()))?;
            }
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
        }
        let exe = preferred_gui_exe();
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=megacook\nComment=Context-aware prompt precision assistant for coding agents\nExec=\"{}\" --background\nIcon=megacook\nTerminal=false\nX-GNOME-Autostart-enabled=true\nCategories=Development;Utility;\n",
            exe.display()
        );
        std::fs::write(&path, content)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let path = macos_launch_agent_path();
        if !enabled {
            if path.exists() {
                let _ = std::process::Command::new("launchctl")
                    .args(["unload", "-w"])
                    .arg(&path)
                    .status();
                std::fs::remove_file(&path)
                    .map_err(|e| format!("Failed to remove {}: {e}", path.display()))?;
            }
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
        }
        let exe = preferred_gui_exe();
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{APP_ID}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
    <string>--background</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <false/>
  <key>ProcessType</key>
  <string>Interactive</string>
</dict>
</plist>
"#,
            exe.display()
        );
        std::fs::write(&path, plist)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let opts = rune::login_item::LoginItemOptions::default()
            .app_id(APP_ID)
            .arg("--background");
        rune::login_item::set_enabled_with(enabled, &opts)
            .map(|_| ())
            .map_err(|e| format!("Failed to update Windows login item: {e}"))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = enabled;
        Ok(())
    }
}

/// Query whether Launch at Login is currently configured.
pub fn is_launch_at_login_enabled() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux_autostart_path().is_file()
    }
    #[cfg(target_os = "macos")]
    {
        macos_launch_agent_path().is_file()
    }
    #[cfg(target_os = "windows")]
    {
        let opts = rune::login_item::LoginItemOptions::default().app_id(APP_ID);
        matches!(
            rune::login_item::status_with(&opts),
            rune::login_item::LoginItemStatus::Enabled
        )
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        false
    }
}
