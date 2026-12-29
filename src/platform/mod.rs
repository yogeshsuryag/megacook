//! Cross-platform OS accessibility reader, verified in-place text applier, and strict privacy allowlist.
//!
//! Privacy invariants:
//! - Only observes explicitly allowlisted coding-agent apps (allowlist checked BEFORE reading any text).
//! - Only polls while observation is enabled (atomic pause flag stops reads immediately).
//! - Refuses password / secure text fields at the OS accessibility layer.
//! - Verified Accept only writes back to the exact same allowlisted app/field if it still holds the expected draft.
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

#[derive(Clone, Debug, PartialEq)]
pub struct FocusedDraft {
    pub app_name: String,
    pub agent_id: String,
    pub window_title: String,
    pub text: String,
    pub anchor: Option<ScreenRect>,
    pub can_replace_in_place: bool,
}

/// Identity + snapshot of the allowlisted field a draft came from, used to guard Accept writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedTarget {
    pub agent_id: String,
    pub app_name: String,
    pub window_title: String,
    pub expected_draft: String,
}

impl ObservedTarget {
    pub fn from_focused(focused: &FocusedDraft) -> Self {
        Self {
            agent_id: focused.agent_id.clone(),
            app_name: focused.app_name.clone(),
            window_title: focused.window_title.clone(),
            expected_draft: focused.text.clone(),
        }
    }

    pub fn matches(&self, current: &FocusedDraft) -> bool {
        self.agent_id == current.agent_id
            && self.app_name == current.app_name
            && self.expected_draft == current.text
    }
}

/// Abstraction over OS accessibility so integration tests can drive the live pipeline with a fake source.
pub trait PlatformBackend: Send + Sync {
    fn read_focused_draft(&self, policy: &PrivacyPolicy) -> Option<FocusedDraft>;
    fn apply_text_in_place_verified(
        &self,
        policy: &PrivacyPolicy,
        target: &ObservedTarget,
        new_text: &str,
    ) -> Result<(), String>;
}

pub struct OsPlatformBackend;

impl PlatformBackend for OsPlatformBackend {
    fn read_focused_draft(&self, policy: &PrivacyPolicy) -> Option<FocusedDraft> {
        read_focused_draft(policy)
    }

    fn apply_text_in_place_verified(
        &self,
        policy: &PrivacyPolicy,
        target: &ObservedTarget,
        new_text: &str,
    ) -> Result<(), String> {
        apply_text_in_place_verified(policy, target, new_text)
    }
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

/// Replace the currently focused allowlisted input field ONLY if it still belongs to `target`
/// and still contains `target.expected_draft`. Never writes into an arbitrary focused field.
pub fn apply_text_in_place_verified(
    policy: &PrivacyPolicy,
    target: &ObservedTarget,
    new_text: &str,
) -> Result<(), String> {
    if !policy.observing {
        return Err("Observation is paused; refused to modify focused field.".to_string());
    }
    let Some(current) = read_focused_draft(policy) else {
        return Err("No allowlisted coding-agent input is currently focused.".to_string());
    };
    if !target.matches(&current) {
        return Err(
            "Focused app or draft changed since the suggestion was generated; skipped write."
                .to_string(),
        );
    }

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
            policy.match_allowed_agent("Cursor", "hacx - Cursor").as_deref(),
            Some("cursor")
        );
        assert_eq!(
            policy.match_allowed_agent("1Password", "Vault").as_deref(),
            None
        );
        assert_eq!(
            policy.match_allowed_agent("Firefox", "Bank Login").as_deref(),
            None
        );
        assert_eq!(
            policy.match_allowed_agent("ghostty", "codex - ~/Projects").as_deref(),
            Some("codex")
        );
        assert_eq!(
            policy.match_allowed_agent("ghostty", "bash").as_deref(),
            None
        );

        policy.observing = false;
        assert_eq!(
            policy.match_allowed_agent("Cursor", "hacx - Cursor"),
            None
        );
    }

    #[test]
    fn observed_target_rejects_mismatched_app_or_changed_draft() {
        let focused = FocusedDraft {
            app_name: "Cursor".to_string(),
            agent_id: "cursor".to_string(),
            window_title: "hacx - Cursor".to_string(),
            text: "don't guess".to_string(),
            anchor: None,
            can_replace_in_place: true,
        };
        let target = ObservedTarget::from_focused(&focused);
        assert!(target.matches(&focused));

        let mut changed_text = focused.clone();
        changed_text.text = "something else".to_string();
        assert!(!target.matches(&changed_text));

        let mut changed_app = focused.clone();
        changed_app.app_name = "Slack".to_string();
        assert!(!target.matches(&changed_app));
    }
}
