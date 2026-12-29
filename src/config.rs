//! Persistent user settings for megacook.
//! Stored at `~/.config/megacook/settings.json` (or OS config directory).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Canonical agent metadata used by Settings, PrivacyPolicy, PTY Wrapper, and Doctor.
pub struct AgentDescriptor {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub default_enabled: bool,
    /// True if this agent has a terminal CLI/TUI form supported by `megacook run`.
    pub is_terminal_agent: bool,
    /// True if this agent has a GUI desktop/web form observed via OS accessibility.
    pub has_gui: bool,
    /// CLI executable names for `megacook run` and optional shell shims.
    pub cli_binaries: &'static [&'static str],
    pub match_patterns: &'static [&'static str],
}

pub const KNOWN_AGENTS: &[AgentDescriptor] = &[
    AgentDescriptor {
        id: "cursor",
        label: "Cursor",
        description: "Inline ghost in Cursor IDE · PTY wrapper for cursor-agent CLI",
        default_enabled: true,
        is_terminal_agent: true,
        has_gui: true,
        cli_binaries: &["cursor-agent", "agent"],
        match_patterns: &["cursor", "com.todesktop.230313mzl4w4u92"],
    },
    AgentDescriptor {
        id: "codex",
        label: "Codex",
        description: "Inline ghost in Codex desktop app · PTY wrapper for codex CLI",
        default_enabled: true,
        is_terminal_agent: true,
        has_gui: true,
        cli_binaries: &["codex"],
        match_patterns: &["codex", "com.openai.codex"],
    },
    AgentDescriptor {
        id: "grok-build",
        label: "Grok Build",
        description: "Inline ghost in Grok Build app · PTY wrapper for grok CLI",
        default_enabled: true,
        is_terminal_agent: true,
        has_gui: true,
        cli_binaries: &["grok"],
        match_patterns: &["grok", "grok-build", "grok build"],
    },
    AgentDescriptor {
        id: "opencode",
        label: "opencode",
        description: "Inline ghost in OpenCode desktop · PTY wrapper for opencode TUI",
        default_enabled: true,
        is_terminal_agent: true,
        has_gui: true,
        cli_binaries: &["opencode"],
        match_patterns: &["opencode", "ai.opencode.desktop"],
    },
    AgentDescriptor {
        id: "t3code",
        label: "t3code",
        description: "Inline ghost suggestions in T3 Code desktop and web apps",
        default_enabled: true,
        is_terminal_agent: false,
        has_gui: true,
        cli_binaries: &[],
        match_patterns: &["t3code", "t3 code", "com.t3tools.t3code"],
    },
    AgentDescriptor {
        id: "antigravity",
        label: "Antigravity",
        description: "Inline ghost in Antigravity IDE · PTY wrapper for agy CLI",
        default_enabled: true,
        is_terminal_agent: true,
        has_gui: true,
        cli_binaries: &["agy"],
        match_patterns: &["antigravity", "agy", "com.google.antigravity"],
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum GhostModePreference {
    /// Inline ghost text when character coordinates are available, fallback strip in terminals.
    #[default]
    Auto,
    /// Always use the compact fallback strip above the prompt.
    FallbackStripOnly,
    /// Prefer inline ghost text whenever coordinates are available (still falls back if unavailable).
    InlinePreferred,
}

impl GhostModePreference {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::FallbackStripOnly => "Fallback strip only",
            Self::InlinePreferred => "Inline when available",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::FallbackStripOnly,
            Self::FallbackStripOnly => Self::InlinePreferred,
            Self::InlinePreferred => Self::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum AcceptShortcut {
    #[default]
    Tab,
    CtrlAltEnter,
}

impl AcceptShortcut {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tab => "Tab",
            Self::CtrlAltEnter => {
                if cfg!(target_os = "macos") {
                    "Cmd+Alt+Enter"
                } else {
                    "Ctrl+Alt+Enter"
                }
            }
        }
    }

    pub fn accelerator(self) -> &'static str {
        match self {
            Self::Tab => "tab",
            Self::CtrlAltEnter => {
                if cfg!(target_os = "macos") {
                    "cmd+alt+enter"
                } else {
                    "ctrl+alt+enter"
                }
            }
        }
    }

    pub fn fallback_accelerator() -> &'static str {
        if cfg!(target_os = "macos") {
            "cmd+alt+enter"
        } else {
            "ctrl+alt+enter"
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Tab => Self::CtrlAltEnter,
            Self::CtrlAltEnter => Self::Tab,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutConfig {
    #[serde(default)]
    pub accept: AcceptShortcut,
    #[serde(default = "default_action_menu_shortcut")]
    pub action_menu: String,
    #[serde(default = "default_add_vocab_shortcut")]
    pub add_to_vocab: String,
    #[serde(default = "default_dismiss_shortcut")]
    pub dismiss: String,
    #[serde(default)]
    pub escape_dismisses: bool,
    #[serde(default = "default_open_launcher_shortcut")]
    pub open_launcher: String,
}

fn default_open_launcher_shortcut() -> String {
    // Ctrl+Alt+M avoids macOS Cmd+Alt+M (Minimize All) and Windows Alt+Space (window menu).
    "ctrl+alt+m".to_string()
}

fn default_action_menu_shortcut() -> String {
    if cfg!(target_os = "macos") {
        "cmd+alt+k".to_string()
    } else {
        "ctrl+alt+k".to_string()
    }
}

fn default_add_vocab_shortcut() -> String {
    if cfg!(target_os = "macos") {
        "cmd+alt+a".to_string()
    } else {
        "ctrl+alt+a".to_string()
    }
}

fn default_dismiss_shortcut() -> String {
    if cfg!(target_os = "macos") {
        "cmd+alt+backspace".to_string()
    } else {
        "ctrl+alt+backspace".to_string()
    }
}

fn default_true() -> bool {
    true
}

fn default_debounce_ms() -> u64 {
    250
}

fn default_ai_provider() -> String {
    "auto".to_string()
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            accept: AcceptShortcut::Tab,
            action_menu: default_action_menu_shortcut(),
            add_to_vocab: default_add_vocab_shortcut(),
            dismiss: default_dismiss_shortcut(),
            escape_dismisses: false,
            open_launcher: default_open_launcher_shortcut(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_true")]
    pub observing: bool,
    #[serde(default)]
    pub ghost_mode: GhostModePreference,
    #[serde(default = "default_debounce_ms")]
    pub debounce_ms: u64,
    #[serde(default = "default_true")]
    pub show_tab_keycap: bool,
    #[serde(default = "default_enabled_agents")]
    pub enabled_agents: BTreeMap<String, bool>,
    #[serde(default = "default_true")]
    pub include_terminals: bool,
    #[serde(default)]
    pub shortcuts: ShortcutConfig,
    #[serde(default = "default_true")]
    pub chat_context_enabled: bool,
    #[serde(default = "default_true")]
    pub ai_enabled: bool,
    #[serde(default = "default_ai_provider")]
    pub ai_provider: String,
    #[serde(default = "default_true")]
    pub launch_at_login: bool,
    #[serde(default)]
    pub unwrapped_cli_notice_shown: bool,
}

pub fn default_enabled_agents() -> BTreeMap<String, bool> {
    KNOWN_AGENTS
        .iter()
        .map(|a| (a.id.to_string(), a.default_enabled))
        .collect()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            observing: true,
            ghost_mode: GhostModePreference::Auto,
            debounce_ms: 250,
            show_tab_keycap: true,
            enabled_agents: default_enabled_agents(),
            include_terminals: true,
            shortcuts: ShortcutConfig::default(),
            chat_context_enabled: true,
            ai_enabled: true,
            ai_provider: "auto".to_string(),
            launch_at_login: true,
            unwrapped_cli_notice_shown: false,
        }
    }
}

impl AppSettings {
    pub fn is_agent_enabled(&self, id: &str) -> bool {
        self.enabled_agents.get(id).copied().unwrap_or(false)
    }

    pub fn set_agent_enabled(&mut self, id: &str, enabled: bool) {
        self.enabled_agents.insert(id.to_string(), enabled);
    }

    pub fn cycle_debounce(&mut self) {
        self.debounce_ms = match self.debounce_ms {
            0..=150 => 250,
            151..=300 => 400,
            301..=500 => 600,
            _ => 150,
        };
    }

    pub fn ensure_known_agents(&mut self) {
        for desc in KNOWN_AGENTS {
            self.enabled_agents
                .entry(desc.id.to_string())
                .or_insert(desc.default_enabled);
        }
    }
}

pub fn default_settings_path() -> PathBuf {
    crate::vocab::config_dir().join("settings.json")
}

#[derive(Clone, Debug)]
pub struct SettingsStore {
    path: Option<PathBuf>,
    pub settings: AppSettings,
}

impl SettingsStore {
    pub fn load_default() -> Self {
        Self::load_from(default_settings_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut settings = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<AppSettings>(&raw).ok())
            .unwrap_or_default();
        settings.ensure_known_agents();
        Self {
            path: Some(path),
            settings,
        }
    }

    pub fn in_memory() -> Self {
        Self {
            path: None,
            settings: AppSettings::default(),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(ref path) = self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create settings dir: {e}"))?;
        }
        let body = serde_json::to_string_pretty(&self.settings)
            .map_err(|e| format!("serialize settings: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, body).map_err(|e| format!("write settings tmp: {e}"))?;
        fs::rename(&tmp, path).map_err(|e| format!("rename settings: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_and_persist_agent_toggles() {
        let dir = std::env::temp_dir().join(format!("megacook-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");

        let mut store = SettingsStore::load_from(path.clone());
        for desc in KNOWN_AGENTS {
            assert!(
                store.settings.is_agent_enabled(desc.id),
                "expected agent {} to be enabled by default",
                desc.id
            );
        }
        assert!(!store.settings.shortcuts.escape_dismisses);

        store.settings.set_agent_enabled("cursor", false);
        store.settings.set_agent_enabled("t3code", true);
        store.settings.shortcuts.accept = AcceptShortcut::CtrlAltEnter;
        store.settings.chat_context_enabled = false;
        store.settings.ghost_mode = GhostModePreference::FallbackStripOnly;
        store.settings.debounce_ms = 400;
        store.save().expect("save settings");

        let reloaded = SettingsStore::load_from(path);
        assert!(!reloaded.settings.is_agent_enabled("cursor"));
        assert!(reloaded.settings.is_agent_enabled("t3code"));
        assert_eq!(reloaded.settings.shortcuts.accept, AcceptShortcut::CtrlAltEnter);
        assert!(!reloaded.settings.chat_context_enabled);
        assert_eq!(
            reloaded.settings.ghost_mode,
            GhostModePreference::FallbackStripOnly
        );
        assert_eq!(reloaded.settings.debounce_ms, 400);

        let _ = fs::remove_dir_all(&dir);
    }
}
