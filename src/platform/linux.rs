//! Linux accessibility & active-window integration (Wayland/Hyprland/Sway + X11).
//! - Active window detection: Hyprland (`hyprctl activewindow -j`), Sway (`swaymsg -t get_tree`), or X11 (`xdotool`).
//! - Allowlist checked BEFORE connecting to AT-SPI2 or reading any text.
//! - Focused editable lookup: validates cached accessible first, prefers matching active app,
//!   uses AT-SPI2 Collection interface when available, and walks Electron/Chromium trees up to
//!   depth 24 / 200 children without stopping at non-text focused containers.
//! - Live draft reading, caret/range bounds, and in-place replacement via AT-SPI2 (`zbus`),
//!   refusing password fields, with clipboard-preserving paste fallback.

use super::{FocusedDraft, ObservedTarget, PrivacyPolicy, ScreenRect};
use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedObjectPath;

const ATSPI_REGISTRY: &str = "org.a11y.atspi.Registry";
const ATSPI_ROOT: &str = "/org/a11y/atspi/accessible/root";
const ATSPI_ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const ATSPI_TEXT: &str = "org.a11y.atspi.Text";
const ATSPI_EDITABLE_TEXT: &str = "org.a11y.atspi.EditableText";
const ATSPI_COMPONENT: &str = "org.a11y.atspi.Component";
const ATSPI_COLLECTION: &str = "org.a11y.atspi.Collection";
const ROLE_PASSWORD_TEXT: u32 = 39;
const STATE_ACTIVE: u32 = 1;
const STATE_EDITABLE: u32 = 8;
const STATE_FOCUSED: u32 = 11;
const MAX_WALK_DEPTH: usize = 24;
const MAX_WALK_CHILDREN: usize = 200;

#[derive(Clone)]
struct CachedFocused {
    app_name: String,
    bus_name: String,
    path: OwnedObjectPath,
}

static FOCUSED_CACHE: Mutex<Option<CachedFocused>> = Mutex::new(None);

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

    // 3. KDE Plasma Wayland via kdotool (when installed)
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && let Ok(out) = Command::new("kdotool")
            .args(["getactivewindow", "getwindowclassname"])
            .output()
        && out.status.success()
    {
        let app = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let title = Command::new("kdotool")
            .args(["getactivewindow", "getwindowname"])
            .output()
            .ok()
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

    // 4. X11 fallback via xdotool (try _NET_ACTIVE_WINDOW first, then XGetInputFocus)
    if std::env::var_os("DISPLAY").is_some() {
        for focus_cmd in ["getactivewindow", "getwindowfocus"] {
            if let Ok(out) = Command::new("xdotool")
                .args([focus_cmd, "getwindowname"])
                .output()
                && out.status.success()
            {
                let title = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let class_out = Command::new("xdotool")
                    .args([focus_cmd, "getwindowclassname"])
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
        }
    }

    // 5. GNOME / KDE / generic Wayland fallback: shallow depth-1 AT-SPI2 active-frame check
    // (only inspects top-level windows for STATE_ACTIVE; never walks deep DOM trees).
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && let Some(info) = detect_active_window_atspi()
    {
        return Some(info);
    }

    None
}

fn detect_active_window_atspi() -> Option<ActiveWindowInfo> {
    let conn = connect_atspi()?;
    let root = Proxy::new(&conn, ATSPI_REGISTRY, ATSPI_ROOT, ATSPI_ACCESSIBLE).ok()?;
    let apps: Vec<(String, OwnedObjectPath)> = root.call("GetChildren", &()).ok()?;
    for (app_bus, app_path) in apps {
        let Ok(app_proxy) = Proxy::new(&conn, app_bus.as_str(), app_path.as_str(), ATSPI_ACCESSIBLE)
        else {
            continue;
        };
        let app_name: String = app_proxy.get_property("Name").unwrap_or_default();
        if app_name.is_empty() || app_name.eq_ignore_ascii_case("megacook") {
            continue;
        }
        let Ok(frames) = app_proxy.call::<_, _, Vec<(String, OwnedObjectPath)>>("GetChildren", &())
        else {
            continue;
        };
        for (frame_bus, frame_path) in frames.into_iter().take(16) {
            let Ok(fp) =
                Proxy::new(&conn, frame_bus.as_str(), frame_path.as_str(), ATSPI_ACCESSIBLE)
            else {
                continue;
            };
            let Ok(states) = fp.call::<_, _, Vec<u32>>("GetState", &()) else {
                continue;
            };
            if has_state(&states, STATE_ACTIVE) {
                let window_title: String = fp.get_property("Name").unwrap_or_default();
                return Some(ActiveWindowInfo {
                    app_name,
                    window_title,
                });
            }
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

fn has_state(bitmask: &[u32], state: u32) -> bool {
    let word = (state / 32) as usize;
    let bit = state % 32;
    bitmask.get(word).is_some_and(|w| (w & (1u32 << bit)) != 0)
}

fn is_valid_focused_text_node(conn: &Connection, bus_name: &str, path: &OwnedObjectPath) -> bool {
    let Ok(proxy) = Proxy::new(conn, bus_name, path.as_str(), ATSPI_ACCESSIBLE) else {
        return false;
    };
    let Ok(states) = proxy.call::<_, _, Vec<u32>>("GetState", &()) else {
        return false;
    };
    if !has_state(&states, STATE_FOCUSED) {
        return false;
    }
    let role: u32 = proxy.call("GetRole", &()).unwrap_or(0);
    if role == ROLE_PASSWORD_TEXT {
        return false;
    }
    let ifaces: Vec<String> = proxy.call("GetInterfaces", &()).unwrap_or_default();
    ifaces.iter().any(|i| i == ATSPI_TEXT)
}

/// Try AT-SPI2 `org.a11y.atspi.Collection::GetMatches` on an application root to locate a
/// focused editable text node in one D-Bus call (fast path for Chromium/Electron apps).
fn find_focused_via_collection(
    conn: &Connection,
    bus_name: &str,
    path: &OwnedObjectPath,
) -> Option<(String, OwnedObjectPath)> {
    let acc = Proxy::new(conn, bus_name, path.as_str(), ATSPI_ACCESSIBLE).ok()?;
    let ifaces: Vec<String> = acc.call("GetInterfaces", &()).unwrap_or_default();
    if !ifaces.iter().any(|i| i == ATSPI_COLLECTION) {
        return None;
    }
    let coll = Proxy::new(conn, bus_name, path.as_str(), ATSPI_COLLECTION).ok()?;
    // MatchRule: (states: ai, state_match: i, attrs: a{ss}, attr_match: i, roles: ai, role_match: i,
    //             ifaces: as, iface_match: i, invert: b)
    let state_word0: i32 = (1i32 << STATE_FOCUSED) | (1i32 << STATE_EDITABLE);
    let rule = (
        vec![state_word0],
        1i32, // MATCH_ALL
        std::collections::HashMap::<String, String>::new(),
        0i32,
        Vec::<i32>::new(),
        0i32,
        vec![ATSPI_TEXT.to_string()],
        1i32, // MATCH_ALL
        false,
    );
    let matches: Vec<(String, OwnedObjectPath)> = coll
        .call("GetMatches", &(rule, 0u32, 8i32, false))
        .ok()?;
    for (m_bus, m_path) in matches {
        if is_valid_focused_text_node(conn, &m_bus, &m_path) {
            return Some((m_bus, m_path));
        }
    }
    None
}

fn find_focused_accessible(
    conn: &Connection,
    app_hint: &str,
    title_hint: &str,
) -> Option<(String, OwnedObjectPath)> {
    // 1. Validate cached focused text accessible first (O(1) D-Bus check).
    if let Ok(guard) = FOCUSED_CACHE.lock()
        && let Some(ref cached) = *guard
        && cached.app_name.eq_ignore_ascii_case(app_hint)
        && is_valid_focused_text_node(conn, &cached.bus_name, &cached.path)
    {
        return Some((cached.bus_name.clone(), cached.path.clone()));
    }

    let root = Proxy::new(conn, ATSPI_REGISTRY, ATSPI_ROOT, ATSPI_ACCESSIBLE).ok()?;
    let apps: Vec<(String, OwnedObjectPath)> = root.call("GetChildren", &()).ok()?;
    let app_l = app_hint.to_lowercase();
    let title_l = title_hint.to_lowercase();

    // Prioritize applications whose AT-SPI Name matches the active window app/title.
    let mut matching_apps = Vec::new();
    let mut other_apps = Vec::new();
    for (bus_name, path) in apps.into_iter().take(48) {
        let name_l = Proxy::new(conn, bus_name.as_str(), path.as_str(), ATSPI_ACCESSIBLE)
            .ok()
            .and_then(|p| p.get_property::<String>("Name").ok())
            .unwrap_or_default()
            .to_lowercase();
        let matches = !name_l.is_empty()
            && ((!app_l.is_empty() && (name_l.contains(&app_l) || app_l.contains(&name_l)))
                || (!title_l.is_empty() && title_l.contains(&name_l)));
        if matches {
            matching_apps.push((bus_name, path));
        } else {
            other_apps.push((bus_name, path));
        }
    }

    for (bus_name, path) in matching_apps.into_iter().chain(other_apps) {
        if let Some(found) = find_focused_via_collection(conn, &bus_name, &path)
            .or_else(|| walk_for_focused_text(conn, &bus_name, &path, 0))
        {
            if let Ok(mut guard) = FOCUSED_CACHE.lock() {
                *guard = Some(CachedFocused {
                    app_name: app_hint.to_string(),
                    bus_name: found.0.clone(),
                    path: found.1.clone(),
                });
            }
            return Some(found);
        }
    }
    None
}

/// Depth-first walk that continues past focused containers (common in Electron/Chromium)
/// until it finds the actual focused editable/text accessible, while refusing password fields.
fn walk_for_focused_text(
    conn: &Connection,
    bus_name: &str,
    path: &OwnedObjectPath,
    depth: usize,
) -> Option<(String, OwnedObjectPath)> {
    if depth > MAX_WALK_DEPTH {
        return None;
    }
    let proxy = Proxy::new(conn, bus_name, path.as_str(), ATSPI_ACCESSIBLE).ok()?;
    let states = proxy
        .call::<_, _, Vec<u32>>("GetState", &())
        .unwrap_or_default();
    let is_focused = has_state(&states, STATE_FOCUSED);
    let is_editable = has_state(&states, STATE_EDITABLE);

    if is_focused {
        let role: u32 = proxy.call("GetRole", &()).unwrap_or(0);
        if role == ROLE_PASSWORD_TEXT {
            return None; // Hard privacy boundary: never read password fields.
        }
        let ifaces: Vec<String> = proxy.call("GetInterfaces", &()).unwrap_or_default();
        if ifaces.iter().any(|i| i == ATSPI_TEXT) && (is_editable || ifaces.iter().any(|i| i == ATSPI_EDITABLE_TEXT)) {
            return Some((bus_name.to_string(), path.clone()));
        }
        // Focused container (e.g., Electron root/document): keep walking children first,
        // falling back to this node only if it implements Text and no deeper text child is focused.
        let children: Vec<(String, OwnedObjectPath)> =
            proxy.call("GetChildren", &()).unwrap_or_default();
        for (child_bus, child_path) in children.into_iter().take(MAX_WALK_CHILDREN) {
            if let Some(found) = walk_for_focused_text(conn, &child_bus, &child_path, depth + 1) {
                return Some(found);
            }
        }
        if ifaces.iter().any(|i| i == ATSPI_TEXT) {
            return Some((bus_name.to_string(), path.clone()));
        }
        return None;
    }

    let children: Vec<(String, OwnedObjectPath)> = proxy.call("GetChildren", &()).ok()?;
    for (child_bus, child_path) in children.into_iter().take(MAX_WALK_CHILDREN) {
        if let Some(found) = walk_for_focused_text(conn, &child_bus, &child_path, depth + 1) {
            return Some(found);
        }
    }
    None
}

/// Cheap active-window check (X11/Wayland compositor query, zero AT-SPI2 D-Bus calls).
pub fn foreground_agent(policy: &PrivacyPolicy) -> Option<String> {
    let win = detect_active_window()?;
    policy.match_allowed_agent(&win.app_name, &win.window_title)
}

pub fn read_focused_draft(policy: &PrivacyPolicy) -> Option<FocusedDraft> {
    // Allowlist check happens BEFORE touching AT-SPI2.
    let win = detect_active_window()?;
    let agent_id = policy.match_allowed_agent(&win.app_name, &win.window_title)?;

    let conn = connect_atspi()?;
    let (bus_name, path) = find_focused_accessible(&conn, &win.app_name, &win.window_title)?;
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
    let (bus_name, path) = find_focused_accessible(&conn, &win.app_name, &win.window_title)?;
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

struct ClipboardRestoreGuard(Option<String>);
impl Drop for ClipboardRestoreGuard {
    fn drop(&mut self) {
        if let Some(ref prev) = self.0 {
            let _ = write_clipboard_text(prev);
        }
    }
}

fn clipboard_has_non_text() -> bool {
    let out = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        Command::new("wl-paste").arg("--list-types").output().ok()
    } else {
        Command::new("xclip")
            .args(["-selection", "clipboard", "-t", "TARGETS", "-o"])
            .output()
            .ok()
    };
    let Some(out) = out else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let targets = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
    targets.lines().any(|line| {
        let l = line.trim();
        l.starts_with("image/")
            || l == "text/uri-list"
            || l == "x-special/gnome-copied-files"
            || l == "application/x-kde-cutselection"
    })
}

fn read_node_text(conn: &Connection, bus_name: &str, path: &str) -> Option<String> {
    let text_proxy = Proxy::new(conn, bus_name, path, ATSPI_TEXT).ok()?;
    let count: i32 = text_proxy.get_property("CharacterCount").ok()?;
    if !(0..=100_000).contains(&count) {
        return None;
    }
    text_proxy.call("GetText", &(0i32, count)).ok()
}

pub fn apply_text_in_place(new_text: &str) -> Result<(), String> {
    let active = detect_active_window();
    let app_hint = active.as_ref().map(|w| w.app_name.as_str()).unwrap_or("");
    let title_hint = active.as_ref().map(|w| w.window_title.as_str()).unwrap_or("");

    let conn = connect_atspi();
    let focused_node = conn
        .as_ref()
        .and_then(|c| find_focused_accessible(c, app_hint, title_hint));

    if let (Some(c), Some((bus_name, path))) = (conn.as_ref(), focused_node.as_ref())
        && let Ok(edit) = Proxy::new(c, bus_name.as_str(), path.as_str(), ATSPI_EDITABLE_TEXT)
        && edit
            .call::<_, _, bool>("SetTextContents", &(new_text,))
            .unwrap_or(false)
    {
        // Verify the accessibility write actually updated the field.
        for _ in 0..4 {
            if read_node_text(c, bus_name, path).as_deref() == Some(new_text) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    // Never run select-all + paste on terminals or unverified targets.
    if crate::platform::is_terminal_app_name(app_hint) {
        return Err(
            "Refused select-all + paste on terminal; use `megacook run <agent>` for CLI agents."
                .to_string(),
        );
    }
    let (Some(c), Some((bus_name, path))) = (conn.as_ref(), focused_node.as_ref()) else {
        return Err(
            "No verified editable prompt input found for paste fallback.".to_string(),
        );
    };
    if clipboard_has_non_text() {
        return Err(
            "Clipboard holds non-text data (image/files); skipped paste fallback to avoid overwriting it."
                .to_string(),
        );
    }

    // RAII guard restores clipboard on BOTH success and failure.
    let _restore = ClipboardRestoreGuard(read_clipboard_text());
    write_clipboard_text(new_text)?;
    let pasted = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        Command::new("wtype")
            .args([
                "-M", "ctrl", "-k", "a", "-m", "ctrl", "-M", "ctrl", "-k", "v", "-m", "ctrl",
            ])
            .status()
            .is_ok_and(|s| s.success())
    } else if std::env::var_os("DISPLAY").is_some() {
        Command::new("xdotool")
            .args(["key", "--clearmodifiers", "ctrl+a", "ctrl+v"])
            .status()
            .is_ok_and(|s| s.success())
    } else {
        false
    };

    if !pasted {
        return Err("AT-SPI2 SetTextContents unavailable and paste helper failed.".to_string());
    }

    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(35));
        if read_node_text(c, bus_name, path).as_deref() == Some(new_text) {
            return Ok(());
        }
    }
    Err("Paste fallback did not change the focused prompt input.".to_string())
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
