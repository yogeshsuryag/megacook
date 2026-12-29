//! Cross-platform OS accessibility reader, in-place text applier, and strict privacy allowlist.
//!
//! Privacy invariants:
//! - Only observes explicitly allowlisted coding-agent apps.
//! - Only polls while observation is enabled (easy one-click/hotkey pause).
//! - Refuses password / secure text fields at the OS accessibility layer.
//! - Zero keystroke logging, zero telemetry, drafts live in memory only.

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq)]
pub struct ScreenRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct FocusedDraft {
    pub app_name: String,
    pub agent_id: String,
    pub window_title: String,
    pub text: String,
    pub anchor: Option<ScreenRect>,
    pub can_replace_in_place: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrivacyPolicy {
    pub observing: bool,
    pub allowed_apps: Vec<String>,
    pub include_terminals: bool,
}

impl Default for PrivacyPolicy {
    fn default() -> Self {
        Self {
            observing: true,
            allowed_apps: vec![
                "cursor".to_string(),
                "codex".to_string(),
                "opencode".to_string(),
                "grok".to_string(),
                "antigravity".to_string(),
                "agy".to_string(),
                "t3code".to_string(),
                "t3 code".to_string(),
            ],
            include_terminals: false,
        }
    }
}

const TERMINAL_APPS: &[&str] = &[
    "ghostty",
    "kitty",
    "alacritty",
    "wezterm",
    "foot",
    "iterm2",
    "terminal",
    "windowsterminal",
    "wt",
];

impl PrivacyPolicy {
    /// Returns the matched agent id if `app_name` or `window_title` is allowlisted.
    pub fn match_allowed_agent(&self, app_name: &str, window_title: &str) -> Option<String> {
        if !self.observing {
            return None;
        }
        let app_l = app_name.to_lowercase();
        let title_l = window_title.to_lowercase();

        for allowed in &self.allowed_apps {
            let needle = allowed.to_lowercase();
            if app_l.contains(&needle) || title_l.contains(&needle) {
                return Some(infer_agent_id(&needle, &app_l, &title_l));
            }
        }

        if self.include_terminals && TERMINAL_APPS.iter().any(|t| app_l.contains(t)) {
            if title_l.contains("codex") {
                return Some("codex".to_string());
            }
            if title_l.contains("opencode") {
                return Some("opencode".to_string());
            }
            if title_l.contains("grok") {
                return Some("grok-build".to_string());
            }
            if title_l.contains("agy") || title_l.contains("antigravity") {
                return Some("antigravity".to_string());
            }
            if title_l.contains("cursor") {
                return Some("cursor".to_string());
            }
        }
        None
    }
}

fn infer_agent_id(matched: &str, app_l: &str, title_l: &str) -> String {
    let combined = format!("{matched} {app_l} {title_l}");
    if combined.contains("cursor") {
        "cursor".to_string()
    } else if combined.contains("codex") {
        "codex".to_string()
    } else if combined.contains("opencode") {
        "opencode".to_string()
    } else if combined.contains("grok") {
        "grok-build".to_string()
    } else if combined.contains("antigravity") || combined.contains("agy") {
        "antigravity".to_string()
    } else if combined.contains("t3") {
        "t3code".to_string()
    } else {
        matched.to_string()
    }
}

/// Read the currently focused prompt draft from an allowlisted coding-agent app.
pub fn read_focused_draft(policy: &PrivacyPolicy) -> Option<FocusedDraft> {
    if !policy.observing {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        linux::read_focused_draft(policy)
    }
    #[cfg(target_os = "macos")]
    {
        macos::read_focused_draft(policy)
    }
    #[cfg(target_os = "windows")]
    {
        windows::read_focused_draft(policy)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

/// Apply the improved prompt text in place inside the focused coding-agent input.
pub fn apply_text_in_place(new_text: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::apply_text_in_place(new_text)
    }
    #[cfg(target_os = "macos")]
    {
        macos::apply_text_in_place(new_text)
    }
    #[cfg(target_os = "windows")]
    {
        windows::apply_text_in_place(new_text)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = new_text;
        Err("Unsupported platform".to_string())
    }
}

/// Read clipboard text for the terminal CLI Composer overlay fallback.
pub fn read_clipboard_text() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        linux::read_clipboard_text()
    }
    #[cfg(target_os = "macos")]
    {
        macos::read_clipboard_text()
    }
    #[cfg(target_os = "windows")]
    {
        windows::read_clipboard_text()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

/// Copy text to clipboard (and optionally paste back in Composer mode).
pub fn write_clipboard_text(text: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::write_clipboard_text(text)
    }
    #[cfg(target_os = "macos")]
    {
        macos::write_clipboard_text(text)
    }
    #[cfg(target_os = "windows")]
    {
        windows::write_clipboard_text(text)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = text;
        Err("Unsupported platform".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_allowlist_blocks_non_agent_apps_and_respects_pause() {
        let mut policy = PrivacyPolicy::default();
        assert_eq!(
            policy.match_allowed_agent("Cursor", "main.rs - Cursor"),
            Some("cursor".to_string())
        );
        assert_eq!(policy.match_allowed_agent("1Password", "Vault"), None);
        assert_eq!(policy.match_allowed_agent("Firefox", "Bank Login"), None);

        policy.observing = false;
        assert_eq!(policy.match_allowed_agent("Cursor", "main.rs - Cursor"), None);
    }
}
