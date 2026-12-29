//! Cross-platform OS accessibility reader, verified in-place text applier, and strict privacy allowlist.
//!
//! Privacy invariants:
//! - Only observes explicitly allowlisted coding-agent apps (allowlist checked BEFORE reading any text).
//! - Only polls while observation is enabled (atomic pause flag stops reads immediately).
//! - Refuses password / secure text fields at the OS accessibility layer.
//! - Verified Accept only writes back to the exact same allowlisted app/field if it still holds the expected draft.
//! - Zero keystroke logging, zero telemetry, drafts live in memory only.

pub mod agents;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

use crate::config::{AppSettings, GhostModePreference, KNOWN_AGENTS};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq)]
pub struct ScreenRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ScreenRect {
    pub fn is_valid(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FocusedDraft {
    pub app_name: String,
    pub agent_id: String,
    pub window_title: String,
    pub text: String,
    /// Bounding rectangle of the input widget itself (used to anchor the fallback strip).
    pub anchor: Option<ScreenRect>,
    /// Per-character / caret rectangle in screen coordinates when the host exposes text bounds.
    /// Unavailable in GPU terminals (Ghostty, Kitty, Alacritty, WezTerm, Windows Terminal).
    pub caret_bounds: Option<ScreenRect>,
    /// Caret position as a Unicode scalar (char) offset within `text`, when exposed by the OS.
    pub caret_offset: Option<usize>,
    pub can_replace_in_place: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum OverlayDisplayMode {
    /// Inline underline + faint ghost text directly at the caret bounds.
    InlineGhost(ScreenRect),
    /// Compact 36pt floating strip anchored above the prompt (or bottom edge).
    FallbackStrip,
}

/// Returns true only when the caret is at the end of `text` or at the end of its current line
/// (immediately before `'\n'` or `'\r'`), so inline ghost text will never overlap existing text.
pub fn is_caret_at_line_end(text: &str, caret_offset: Option<usize>) -> bool {
    let Some(offset) = caret_offset else {
        return false;
    };
    match text.chars().nth(offset) {
        None | Some('\n') | Some('\r') => true,
        Some(_) => false,
    }
}

/// Returns true when a screen rect reported by OS accessibility looks usable for window placement.
/// On Wayland, AT-SPI2 frequently returns window-relative or `(0, 0)` coordinates; those are
/// rejected so megacook falls back to the bottom-edge strip placement.
pub fn is_usable_screen_rect(rect: &ScreenRect, is_wayland: bool) -> bool {
    if !rect.is_valid()
        || !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
    {
        return false;
    }
    if rect.height < 4.0 || rect.width > 10_000.0 || rect.height > 10_000.0 {
        return false;
    }
    if is_wayland && (rect.x < 0.0 || rect.y < 0.0 || (rect.x <= 0.5 && rect.y <= 0.5)) {
        return false;
    }
    true
}

/// Decide between inline ghost text and the fallback strip based on user preference,
/// terminal detection, caret-at-line-end check, and usable screen coordinates.
pub fn is_terminal_app_name(app_name: &str) -> bool {
    let app_l = app_name.to_lowercase();
    app_l == "pty-wrapper" || TERMINAL_APPS.iter().any(|t| app_l.contains(t))
}

pub fn select_overlay_mode(
    focused: Option<&FocusedDraft>,
    preference: GhostModePreference,
) -> OverlayDisplayMode {
    let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    select_overlay_mode_for_env(focused, preference, is_wayland)
}

pub fn select_overlay_mode_for_env(
    focused: Option<&FocusedDraft>,
    preference: GhostModePreference,
    is_wayland: bool,
) -> OverlayDisplayMode {
    if preference == GhostModePreference::FallbackStripOnly {
        return OverlayDisplayMode::FallbackStrip;
    }
    if let Some(draft) = focused {
        let is_terminal_app = is_terminal_app_name(&draft.app_name);
        if !is_terminal_app
            && is_caret_at_line_end(&draft.text, draft.caret_offset)
            && let Some(ref rect) = draft.caret_bounds
            && is_usable_screen_rect(rect, is_wayland)
        {
            return OverlayDisplayMode::InlineGhost(rect.clone());
        }
    }
    OverlayDisplayMode::FallbackStrip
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
    /// Cheap, non-accessibility check of whether the currently focused foreground window
    /// belongs to an enabled coding agent. Gates OS accessibility polling.
    fn foreground_agent(&self, _policy: &PrivacyPolicy) -> Option<String> {
        Some("mock".to_string())
    }
    fn read_focused_draft(&self, policy: &PrivacyPolicy) -> Option<FocusedDraft>;
    fn apply_text_in_place_verified(
        &self,
        policy: &PrivacyPolicy,
        target: &ObservedTarget,
        new_text: &str,
    ) -> Result<(), String>;

    /// Query the screen-space bounding rectangle of the character range `char_start..char_end`
    /// in the focused input when the OS accessibility backend supports range bounds.
    fn read_range_bounds(
        &self,
        _policy: &PrivacyPolicy,
        _target: &ObservedTarget,
        _char_start: usize,
        _char_end: usize,
    ) -> Option<ScreenRect> {
        None
    }
}

pub struct OsPlatformBackend;

impl PlatformBackend for OsPlatformBackend {
    fn foreground_agent(&self, policy: &PrivacyPolicy) -> Option<String> {
        foreground_agent(policy)
    }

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

    fn read_range_bounds(
        &self,
        policy: &PrivacyPolicy,
        target: &ObservedTarget,
        char_start: usize,
        char_end: usize,
    ) -> Option<ScreenRect> {
        read_range_bounds(policy, target, char_start, char_end)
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
                "com.todesktop.230313mzl4w4u92".to_string(),
                "codex".to_string(),
                "com.openai.codex".to_string(),
                "opencode".to_string(),
                "ai.opencode.desktop".to_string(),
                "grok".to_string(),
                "grok-build".to_string(),
                "grok build".to_string(),
                "antigravity".to_string(),
                "agy".to_string(),
                "com.google.antigravity".to_string(),
                "t3code".to_string(),
                "t3 code".to_string(),
                "com.t3tools.t3code".to_string(),
            ],
            include_terminals: false,
        }
    }
}

pub const TERMINAL_APPS: &[&str] = &[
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
    /// Build an active PrivacyPolicy strictly from persisted AppSettings.
    pub fn from_settings(settings: &AppSettings) -> Self {
        let mut allowed_apps = Vec::new();
        let mut any_terminal_agent_enabled = false;
        for desc in KNOWN_AGENTS {
            if settings.is_agent_enabled(desc.id) {
                for pat in desc.match_patterns {
                    allowed_apps.push((*pat).to_string());
                }
                if desc.is_terminal_agent {
                    any_terminal_agent_enabled = true;
                }
            }
        }
        Self {
            observing: settings.observing,
            allowed_apps,
            include_terminals: settings.include_terminals && any_terminal_agent_enabled,
        }
    }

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
            for desc in KNOWN_AGENTS {
                let enabled = desc
                    .match_patterns
                    .iter()
                    .any(|p| self.allowed_apps.iter().any(|a| a.eq_ignore_ascii_case(p)));
                if enabled && desc.match_patterns.iter().any(|p| title_l.contains(p)) {
                    return Some(desc.id.to_string());
                }
            }
        }
        None
    }
}

fn infer_agent_id(matched: &str, app_l: &str, title_l: &str) -> String {
    let combined = format!("{matched} {app_l} {title_l}");
    if combined.contains("cursor") || combined.contains("com.todesktop.230313mzl4w4u92") {
        "cursor".to_string()
    } else if combined.contains("codex") || combined.contains("com.openai.codex") {
        "codex".to_string()
    } else if combined.contains("opencode") || combined.contains("ai.opencode.desktop") {
        "opencode".to_string()
    } else if combined.contains("grok") {
        "grok-build".to_string()
    } else if combined.contains("antigravity") || combined.contains("agy") || combined.contains("com.google.antigravity") {
        "antigravity".to_string()
    } else if combined.contains("t3") || combined.contains("com.t3tools.t3code") {
        "t3code".to_string()
    } else {
        matched.to_string()
    }
}

/// Cheap foreground-window check (zero OS accessibility calls) returning the matched agent ID
/// if the active foreground window belongs to an enabled coding agent.
pub fn foreground_agent(policy: &PrivacyPolicy) -> Option<String> {
    if !policy.observing {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        linux::foreground_agent(policy)
    }
    #[cfg(target_os = "macos")]
    {
        macos::foreground_agent(policy)
    }
    #[cfg(target_os = "windows")]
    {
        windows::foreground_agent(policy)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        None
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

/// Query screen bounds for a character range in the currently focused allowlisted input.
pub fn read_range_bounds(
    policy: &PrivacyPolicy,
    target: &ObservedTarget,
    char_start: usize,
    char_end: usize,
) -> Option<ScreenRect> {
    if !policy.observing || char_end <= char_start {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        linux::read_range_bounds(policy, target, char_start, char_end)
    }
    #[cfg(target_os = "macos")]
    {
        macos::read_range_bounds(policy, target, char_start, char_end)
    }
    #[cfg(target_os = "windows")]
    {
        windows::read_range_bounds(policy, target, char_start, char_end)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (target, char_start, char_end);
        None
    }
}

/// Read plain text from the OS clipboard (used by Composer fallback for terminal CLIs).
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

/// Write plain text to the OS clipboard.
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

/// Lightweight accessibility availability probe for `megacook doctor`.
pub fn probe_accessibility_status() -> (bool, String) {
    #[cfg(target_os = "linux")]
    {
        linux::probe_accessibility_status()
    }
    #[cfg(target_os = "macos")]
    {
        macos::probe_accessibility_status()
    }
    #[cfg(target_os = "windows")]
    {
        windows::probe_accessibility_status()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        (false, "Unsupported OS".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_allowlist_blocks_non_agent_apps_and_respects_pause() {
        let mut policy = PrivacyPolicy::default();
        assert_eq!(policy.match_allowed_agent("firefox", "Bank Login"), None);
        assert_eq!(policy.match_allowed_agent("1password", "Vault"), None);
        assert_eq!(
            policy.match_allowed_agent("Cursor", "megacook - Cursor"),
            Some("cursor".to_string())
        );
        assert_eq!(
            policy.match_allowed_agent("ghostty", "codex ~/Projects/app"),
            Some("codex".to_string())
        );

        policy.observing = false;
        assert_eq!(policy.match_allowed_agent("Cursor", "megacook"), None);
    }

    #[test]
    fn per_agent_settings_enable_and_disable_observation() {
        let mut settings = AppSettings::default();
        settings.set_agent_enabled("cursor", false);
        settings.set_agent_enabled("t3code", true);
        let policy = PrivacyPolicy::from_settings(&settings);
        assert_eq!(policy.match_allowed_agent("Cursor", "hacx - Cursor"), None);
        assert_eq!(
            policy.match_allowed_agent("t3code", "t3code — main"),
            Some("t3code".to_string())
        );
    }

    #[test]
    fn ghost_vs_fallback_selection_uses_bounds_and_respects_terminals() {
        let cursor_with_bounds = FocusedDraft {
            app_name: "Cursor".into(),
            agent_id: "cursor".into(),
            window_title: "hacx".into(),
            text: "audit for hidden assumptions".into(),
            anchor: Some(ScreenRect {
                x: 400.0,
                y: 500.0,
                width: 420.0,
                height: 80.0,
            }),
            caret_bounds: Some(ScreenRect {
                x: 610.0,
                y: 530.0,
                width: 2.0,
                height: 20.0,
            }),
            caret_offset: Some("audit for hidden assumptions".chars().count()),
            can_replace_in_place: true,
        };
        assert!(matches!(
            select_overlay_mode(Some(&cursor_with_bounds), GhostModePreference::Auto),
            OverlayDisplayMode::InlineGhost(_)
        ));
        assert_eq!(
            select_overlay_mode(
                Some(&cursor_with_bounds),
                GhostModePreference::FallbackStripOnly
            ),
            OverlayDisplayMode::FallbackStrip
        );

        let ghostty_terminal = FocusedDraft {
            app_name: "ghostty".into(),
            agent_id: "codex".into(),
            window_title: "codex — ~/Projects/renderer".into(),
            text: "realistic bounced lighting".into(),
            anchor: None,
            caret_bounds: Some(ScreenRect {
                x: 100.0,
                y: 100.0,
                width: 2.0,
                height: 18.0,
            }),
            caret_offset: Some("realistic bounced lighting".chars().count()),
            can_replace_in_place: false,
        };
        // GPU terminals always use the fallback strip.
        assert_eq!(
            select_overlay_mode(Some(&ghostty_terminal), GhostModePreference::Auto),
            OverlayDisplayMode::FallbackStrip
        );

        // Mid-line caret must fall back to the strip so ghost text never overlaps existing text.
        let cursor_mid_line = FocusedDraft {
            caret_offset: Some(4),
            ..cursor_with_bounds.clone()
        };
        assert_eq!(
            select_overlay_mode_for_env(Some(&cursor_mid_line), GhostModePreference::Auto, false),
            OverlayDisplayMode::FallbackStrip
        );

        // End of a non-final line (before '\n') allows inline ghost text.
        let cursor_multiline_eol = FocusedDraft {
            text: "fast enough\nnext line".into(),
            caret_offset: Some("fast enough".chars().count()),
            ..cursor_with_bounds.clone()
        };
        assert!(matches!(
            select_overlay_mode_for_env(Some(&cursor_multiline_eol), GhostModePreference::Auto, false),
            OverlayDisplayMode::InlineGhost(_)
        ));

        // PTY-wrapped CLI sessions (e.g. megacook run grok) always use the fallback strip,
        // while GUI desktop apps (e.g. Grok Build desktop app with caret bounds) can use inline ghost.
        let grok_pty = FocusedDraft {
            app_name: "pty-wrapper".into(),
            agent_id: "grok-build".into(),
            ..cursor_with_bounds.clone()
        };
        assert_eq!(
            select_overlay_mode_for_env(Some(&grok_pty), GhostModePreference::Auto, false),
            OverlayDisplayMode::FallbackStrip
        );
        let grok_gui = FocusedDraft {
            app_name: "Grok Build".into(),
            agent_id: "grok-build".into(),
            ..cursor_with_bounds.clone()
        };
        assert!(matches!(
            select_overlay_mode_for_env(Some(&grok_gui), GhostModePreference::Auto, false),
            OverlayDisplayMode::InlineGhost(_)
        ));

        // Unusable (0, 0) Wayland AT-SPI coordinates fall back to the strip.
        let wayland_zero = FocusedDraft {
            caret_bounds: Some(ScreenRect {
                x: 0.0,
                y: 0.0,
                width: 1.5,
                height: 18.0,
            }),
            ..cursor_with_bounds.clone()
        };
        assert_eq!(
            select_overlay_mode_for_env(Some(&wayland_zero), GhostModePreference::Auto, true),
            OverlayDisplayMode::FallbackStrip
        );

        let cursor_without_bounds = FocusedDraft {
            caret_bounds: None,
            ..cursor_with_bounds
        };
        assert_eq!(
            select_overlay_mode(Some(&cursor_without_bounds), GhostModePreference::Auto),
            OverlayDisplayMode::FallbackStrip
        );
    }

    #[test]
    fn observed_target_rejects_mismatched_app_or_changed_draft() {
        let draft = FocusedDraft {
            app_name: "Cursor".into(),
            agent_id: "cursor".into(),
            window_title: "proj".into(),
            text: "fix this bug".into(),
            anchor: None,
            caret_bounds: None,
            caret_offset: None,
            can_replace_in_place: true,
        };
        let target = ObservedTarget::from_focused(&draft);
        assert!(target.matches(&draft));

        let mut changed_draft = draft.clone();
        changed_draft.text = "fix this bug now".into();
        assert!(!target.matches(&changed_draft));

        let mut changed_app = draft;
        changed_app.app_name = "Slack".into();
        assert!(!target.matches(&changed_app));
    }
}
