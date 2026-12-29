//! Linux accessibility & active-window integration (Wayland/Hyprland/Sway + X11).
//! - Active window detection: Hyprland (`hyprctl activewindow -j`), Sway (`swaymsg -t get_tree`), or X11 (`xdotool`).
//! - Allowlist checked BEFORE connecting to AT-SPI2 or reading any text.
//! - Live draft reading & in-place replacement: AT-SPI2 over D-Bus (`zbus`), refusing password fields.
//! - Clipboard/paste fallback: `wl-copy`/`wl-paste`/`wtype` on Wayland, `xclip`/`xdotool` on X11.

use super::{FocusedDraft, ObservedTarget, PrivacyPolicy, ScreenRect};
use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedObjectPath;

const ATSPI_REGISTRY: &str = "org.a11y.atspi.Registry";
const ATSPI_ROOT: &str = "/org/a11y/atspi/accessible/root";
const ATSPI_ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const ATSPI_TEXT: &str = "org.a11y.atspi.Text";
const ATSPI_EDITABLE_TEXT: &str = "org.a11y.atspi.EditableText";
const ATSPI_COMPONENT: &str = "org.a11y.atspi.Component";
const ROLE_PASSWORD_TEXT: u32 = 39;
const STATE_FOCUSED: u32 = 11;

struct ActiveWindowInfo {
    app_name: String,
    window_title: String,
}

fn find_sway_focused(node: &Value) -> Option<ActiveWindowInfo> {
    if node.get("focused").and_then(Value::as_bool) == Some(true) {
        let app = node
            .get("app_id")
            .and_then(Value::as_str)
            .or_else(|| node.pointer("/window_properties/class").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        let title = node
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !app.is_empty() || !title.is_empty() {
            return Some(ActiveWindowInfo {
                app_name: app,
                window_title: title,
            });
        }
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node.get(key).and_then(Value::as_array) {
            for child in children {
                if let Some(found) = find_sway_focused(child) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn detect_active_window() -> Option<ActiveWindowInfo> {
    // 1. Hyprland (Omarchy Linux default)
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        && let Ok(out) = Command::new("hyprctl")
            .args(["activewindow", "-j"])
            .output()
        && out.status.success()
        && let Ok(v) = serde_json::from_slice::<Value>(&out.stdout)
    {
        let app = v
            .get("class")
            .and_then(Value::as_str)
            .or_else(|| v.get("initialClass").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        let title = v
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !app.is_empty() || !title.is_empty() {
            return Some(ActiveWindowInfo {
                app_name: app,
                window_title: title,
            });
        }
    }

    // 2. Sway
    if std::env::var_os("SWAYSOCK").is_some()
        && let Ok(out) = Command::new("swaymsg")
            .args(["-t", "get_tree"])
            .output()
        && out.status.success()
        && let Ok(v) = serde_json::from_slice::<Value>(&out.stdout)
        && let Some(info) = find_sway_focused(&v)
    {
        return Some(info);
    }

    // 3. X11 fallback via xdotool
    if std::env::var_os("DISPLAY").is_some()
        && let Ok(out) = Command::new("xdotool")
            .args(["getactivewindow", "getwindowname"])
            .output()
        && out.status.success()
    {
        let title = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let class_out = Command::new("xdotool")
            .args(["getactivewindow", "getwindowclassname"])
            .output()
            .ok();
        let app = class_out
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if !app.is_empty() || !title.is_empty() {
            return Some(ActiveWindowInfo {
                app_name: app,
                window_title: title,
            });
        }
    }

    None
}

fn connect_atspi() -> Option<Connection> {
    if let Ok(addr) = std::env::var("AT_SPI_BUS_ADDRESS")
        && !addr.trim().is_empty()
    {
        return zbus::blocking::connection::Builder::address(addr.as_str())
            .ok()?
            .build()
            .ok();
    }
    let session = Connection::session().ok()?;
    let bus_proxy = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus").ok()?;
    let addr: String = bus_proxy.call("GetAddress", &()).ok()?;
    zbus::blocking::connection::Builder::address(addr.as_str())
        .ok()?
        .build()
        .ok()
}

fn find_focused_accessible(conn: &Connection) -> Option<(String, OwnedObjectPath)> {
    let root = Proxy::new(conn, ATSPI_REGISTRY, ATSPI_ROOT, ATSPI_ACCESSIBLE).ok()?;
    let apps: Vec<(String, OwnedObjectPath)> = root.call("GetChildren", &()).ok()?;
    for (bus_name, path) in apps.into_iter().take(24) {
        if let Some(found) = walk_for_focused(conn, &bus_name, &path, 0) {
            return Some(found);
        }
    }
    None
}

fn walk_for_focused(
    conn: &Connection,
    bus_name: &str,
    path: &OwnedObjectPath,
    depth: usize,
) -> Option<(String, OwnedObjectPath)> {
    if depth > 10 {
        return None;
    }
    let proxy = Proxy::new(conn, bus_name, path.as_str(), ATSPI_ACCESSIBLE).ok()?;
    if let Ok(states) = proxy.call::<_, _, Vec<u32>>("GetState", &())
        && has_state(&states, STATE_FOCUSED)
    {
        let role: u32 = proxy.call("GetRole", &()).unwrap_or(0);
        if role == ROLE_PASSWORD_TEXT {
            return None; // Hard privacy boundary: never read password fields.
        }
        return Some((bus_name.to_string(), path.clone()));
    }
    let children: Vec<(String, OwnedObjectPath)> = proxy.call("GetChildren", &()).ok()?;
    for (child_bus, child_path) in children.into_iter().take(40) {
        if let Some(found) = walk_for_focused(conn, &child_bus, &child_path, depth + 1) {
            return Some(found);
        }
    }
    None
}

fn has_state(bitmask: &[u32], state: u32) -> bool {
    let word = (state / 32) as usize;
    let bit = state % 32;
    bitmask.get(word).is_some_and(|w| (w & (1u32 << bit)) != 0)
}

pub fn read_focused_draft(policy: &PrivacyPolicy) -> Option<FocusedDraft> {
    // Allowlist check happens BEFORE touching AT-SPI2.
    let win = detect_active_window()?;
    let agent_id = policy.match_allowed_agent(&win.app_name, &win.window_title)?;

    let conn = connect_atspi()?;
    let (bus_name, path) = find_focused_accessible(&conn)?;
    let acc_proxy = Proxy::new(&conn, bus_name.as_str(), path.as_str(), ATSPI_ACCESSIBLE).ok()?;
    let ifaces: Vec<String> = acc_proxy.call("GetInterfaces", &()).unwrap_or_default();
    if !ifaces.iter().any(|i| i == ATSPI_TEXT) {
        return None;
    }

    let text_proxy = Proxy::new(&conn, bus_name.as_str(), path.as_str(), ATSPI_TEXT).ok()?;
    let text: String = text_proxy.call("GetText", &(0i32, -1i32)).ok()?;

    let anchor = Proxy::new(&conn, bus_name.as_str(), path.as_str(), ATSPI_COMPONENT)
        .ok()
        .and_then(|comp| comp.call::<_, _, (i32, i32, i32, i32)>("GetExtents", &(0u32)).ok())
        .map(|(x, y, w, h)| ScreenRect {
            x: x as f32,
            y: y as f32,
            width: w as f32,
            height: h as f32,
        });

    let raw_caret = text_proxy.get_property::<i32>("CaretOffset").ok();
    let caret_offset = raw_caret.and_then(|o| usize::try_from(o).ok());

    let caret_bounds = raw_caret
        .and_then(|offset| {
            let probe_offset = offset.saturating_sub(1).max(0);
            let after_char = offset > 0;
            text_proxy
                .call::<_, _, (i32, i32, i32, i32)>("GetCharacterExtents", &(probe_offset, 0u32))
                .ok()
                .map(|ext| (ext, after_char))
        })
        .and_then(|((x, y, w, h), after_char)| {
            if w > 0 && h > 0 {
                let caret_x = if after_char { x + w } else { x };
                Some(ScreenRect {
                    x: caret_x as f32,
                    y: y as f32,
                    width: 1.5,
                    height: h as f32,
                })
            } else {
                None
            }
        });

    let can_replace = ifaces.iter().any(|i| i == ATSPI_EDITABLE_TEXT);

    Some(FocusedDraft {
        app_name: win.app_name,
        agent_id,
        window_title: win.window_title,
        text,
        anchor,
        caret_bounds,
        caret_offset,
        can_replace_in_place: can_replace,
    })
}

/// Query AT-SPI2 `org.a11y.atspi.Text::GetRangeExtents` for the screen-space bounds of
/// `char_start..char_end` in the currently focused allowlisted input.
pub fn read_range_bounds(
    policy: &PrivacyPolicy,
    target: &ObservedTarget,
    char_start: usize,
    char_end: usize,
) -> Option<ScreenRect> {
    let win = detect_active_window()?;
    let agent_id = policy.match_allowed_agent(&win.app_name, &win.window_title)?;
    if agent_id != target.agent_id || win.app_name != target.app_name {
        return None;
    }

    let conn = connect_atspi()?;
    let (bus_name, path) = find_focused_accessible(&conn)?;
    let text_proxy = Proxy::new(&conn, bus_name.as_str(), path.as_str(), ATSPI_TEXT).ok()?;
    let start_i32 = i32::try_from(char_start).ok()?;
    let end_i32 = i32::try_from(char_end).ok()?;
    let (x, y, w, h): (i32, i32, i32, i32) = text_proxy
        .call("GetRangeExtents", &(start_i32, end_i32, 0u32))
        .ok()?;
    if w > 0 && h > 0 {
        Some(ScreenRect {
            x: x as f32,
            y: y as f32,
            width: w as f32,
            height: h as f32,
        })
    } else {
        None
    }
}

pub fn apply_text_in_place(new_text: &str) -> Result<(), String> {
    if let Some(conn) = connect_atspi()
        && let Some((bus_name, path)) = find_focused_accessible(&conn)
        && let Ok(edit) = Proxy::new(&conn, bus_name.as_str(), path.as_str(), ATSPI_EDITABLE_TEXT)
        && edit
            .call::<_, _, bool>("SetTextContents", &(new_text,))
            .unwrap_or(false)
    {
        return Ok(());
    }

    // Fallback: copy to clipboard and trigger Ctrl+A, Ctrl+V on Wayland (wtype) or X11 (xdotool).
    write_clipboard_text(new_text)?;
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        let status = Command::new("wtype")
            .args([
                "-M", "ctrl", "-k", "a", "-m", "ctrl", "-M", "ctrl", "-k", "v", "-m", "ctrl",
            ])
            .status();
        if status.is_ok_and(|s| s.success()) {
            return Ok(());
        }
    } else if std::env::var_os("DISPLAY").is_some() {
        let status = Command::new("xdotool")
            .args(["key", "--clearmodifiers", "ctrl+a", "ctrl+v"])
            .status();
        if status.is_ok_and(|s| s.success()) {
            return Ok(());
        }
    }
    Ok(())
}

pub fn read_clipboard_text() -> Option<String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && let Ok(out) = Command::new("wl-paste").arg("--no-newline").output()
        && out.status.success()
    {
        return Some(String::from_utf8_lossy(&out.stdout).to_string());
    }
    if let Ok(out) = Command::new("xclip")
        .args(["-selection", "clipboard", "-o"])
        .output()
        && out.status.success()
    {
        return Some(String::from_utf8_lossy(&out.stdout).to_string());
    }
    None
}

pub fn write_clipboard_text(text: &str) -> Result<(), String> {
    let (bin, args): (&str, &[&str]) = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        ("wl-copy", &[])
    } else {
        ("xclip", &["-selection", "clipboard"])
    };
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn {bin}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("write clipboard: {e}"))?;
    }
    let _ = child.wait();
    Ok(())
}

pub fn probe_accessibility_status() -> (bool, String) {
    if connect_atspi().is_some() {
        (true, "AT-SPI2 accessibility bus reachable".to_string())
    } else {
        (
            false,
            "AT-SPI2 bus unreachable (start at-spi-bus-launcher or set ACCESSIBILITY_ENABLED=1)"
                .to_string(),
        )
    }
}
