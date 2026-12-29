//! `megacook doctor` — diagnostic checks for hooks, permissions, accessibility, display, and AI providers.

use crate::adapters::detect_all_status;
use crate::analyzer::ai::detect_agent_clis;
use crate::config::{SettingsStore, default_settings_path};
use crate::platform::probe_accessibility_status;
use crate::vocab::{VocabStore, default_vocab_path};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckState {
    Ok,
    Warn,
    Fail,
}

#[derive(Clone, Debug, Serialize)]
pub struct DoctorCheck {
    pub name: String,
    pub state: CheckState,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DoctorReport {
    pub platform: String,
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn has_failures(&self) -> bool {
        self.checks.iter().any(|c| c.state == CheckState::Fail)
    }

    pub fn format_human(&self) -> String {
        let mut out = format!("megacook doctor ({})\n\n", self.platform);
        for c in &self.checks {
            let tag = match c.state {
                CheckState::Ok => "[OK]  ",
                CheckState::Warn => "[WARN]",
                CheckState::Fail => "[FAIL]",
            };
            out.push_str(&format!("{tag} {:<22} {}\n", c.name, c.detail));
            if let Some(ref fix) = c.fix {
                out.push_str(&format!("       -> {fix}\n"));
            }
        }
        out
    }
}

pub fn run_doctor(project_scope: bool) -> DoctorReport {
    let mut checks = Vec::new();

    // 1. Settings & Vocabulary store
    let settings_path = default_settings_path();
    let settings_store = SettingsStore::load_from(settings_path.clone());
    let enabled_count = settings_store
        .settings
        .enabled_agents
        .values()
        .filter(|&&v| v)
        .count();
    checks.push(DoctorCheck {
        name: "Settings".to_string(),
        state: CheckState::Ok,
        detail: format!(
            "{} ({} agents enabled, accept: {})",
            settings_path.display(),
            enabled_count,
            settings_store.settings.shortcuts.accept.label()
        ),
        fix: None,
    });

    let vocab_path = default_vocab_path();
    let vocab = VocabStore::load_default();
    checks.push(DoctorCheck {
        name: "Vocabulary".to_string(),
        state: CheckState::Ok,
        detail: format!("{} terms loaded ({})", vocab.terms().len(), vocab_path.display()),
        fix: None,
    });

    // 2. Display server & overlay capability
    checks.push(check_display_session());

    // 3. OS Accessibility / permissions
    let (a11y_ok, a11y_detail) = probe_accessibility_status();
    checks.push(DoctorCheck {
        name: "Accessibility".to_string(),
        state: if a11y_ok {
            CheckState::Ok
        } else {
            CheckState::Warn
        },
        detail: a11y_detail,
        fix: if a11y_ok {
            None
        } else {
            Some(accessibility_fix_hint().to_string())
        },
    });

    // 4. Connected agent hooks & prompt skill
    let statuses = detect_all_status(project_scope);
    let installed_hooks = statuses.iter().filter(|s| s.hook_configured).count();
    let installed_skills = statuses.iter().filter(|s| s.skill_configured).count();
    let detected_agents = statuses.iter().filter(|s| s.installed_on_system).count();
    checks.push(DoctorCheck {
        name: "Agent hooks & skills".to_string(),
        state: if installed_hooks > 0 || installed_skills > 0 {
            CheckState::Ok
        } else {
            CheckState::Warn
        },
        detail: format!(
            "{detected_agents}/{} agents detected, {installed_hooks} hooks installed, {installed_skills} skills installed",
            statuses.len()
        ),
        fix: if installed_hooks == 0 && installed_skills == 0 {
            Some("Run: megacook install --agent all".to_string())
        } else {
            None
        },
    });

    // 5. AI provider CLI availability
    let clis = detect_agent_clis();
    checks.push(DoctorCheck {
        name: "AI providers".to_string(),
        state: if clis.is_empty() {
            CheckState::Warn
        } else {
            CheckState::Ok
        },
        detail: if clis.is_empty() {
            "No coding agent CLI found on PATH (offline vocabulary still works)".to_string()
        } else {
            clis.iter()
                .map(|c| c.label.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        },
        fix: if clis.is_empty() {
            Some("Install codex, opencode, grok, agy, or cursor-agent to enable context-aware AI proposals.".to_string())
        } else {
            None
        },
    });

    DoctorReport {
        platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        checks,
    }
}

fn check_display_session() -> DoctorCheck {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            DoctorCheck {
                name: "Display / Overlay".to_string(),
                state: CheckState::Ok,
                detail: "Wayland (Hyprland) — Rune uses zwlr_layer_shell_v1 for click-through overlays".to_string(),
                fix: Some("Optional Hyprland blur rule: layerrule = blur, megacook".to_string()),
            }
        } else if std::env::var_os("SWAYSOCK").is_some() {
            DoctorCheck {
                name: "Display / Overlay".to_string(),
                state: CheckState::Ok,
                detail: "Wayland (Sway) — swaymsg active-window detection + zwlr_layer_shell_v1".to_string(),
                fix: None,
            }
        } else if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
            let desktop_l = desktop.to_lowercase();
            if desktop_l.contains("kde") || desktop_l.contains("plasma") {
                let has_kdotool = std::process::Command::new("kdotool")
                    .arg("--version")
                    .output()
                    .is_ok_and(|o| o.status.success());
                DoctorCheck {
                    name: "Display / Overlay".to_string(),
                    state: if has_kdotool { CheckState::Ok } else { CheckState::Warn },
                    detail: if has_kdotool {
                        "Wayland (KDE Plasma) — kdotool active-window detection + AT-SPI2".to_string()
                    } else {
                        "Wayland (KDE Plasma) — using AT-SPI2 active-frame fallback (install kdotool for faster window detection)".to_string()
                    },
                    fix: if has_kdotool {
                        None
                    } else {
                        Some("Optional: install kdotool for native KDE Wayland active-window queries; CLI agents work via shims regardless.".to_string())
                    },
                }
            } else {
                DoctorCheck {
                    name: "Display / Overlay".to_string(),
                    state: CheckState::Warn,
                    detail: format!(
                        "Wayland ({}) — compositor does not expose active window directly; using AT-SPI2 active-frame fallback",
                        if desktop.is_empty() { "generic" } else { desktop.as_str() }
                    ),
                    fix: Some("On GNOME Wayland, ensure accessibility is enabled (gsettings set org.gnome.desktop.interface toolkit-accessibility true) and launch Electron editors with --force-renderer-accessibility; CLI agents work natively via shims.".to_string()),
                }
            }
        } else if std::env::var_os("DISPLAY").is_some() {
            DoctorCheck {
                name: "Display / Overlay".to_string(),
                state: CheckState::Ok,
                detail: "X11 session — override-redirect click-through overlay supported".to_string(),
                fix: None,
            }
        } else {
            DoctorCheck {
                name: "Display / Overlay".to_string(),
                state: CheckState::Warn,
                detail: "No WAYLAND_DISPLAY or DISPLAY set (headless/SSH session)".to_string(),
                fix: Some("Run megacook inside a desktop session for the floating overlay; CLI commands work headlessly.".to_string()),
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        DoctorCheck {
            name: "Display / Overlay".to_string(),
            state: CheckState::Ok,
            detail: "macOS — non-activating NSPanel overlay supported".to_string(),
            fix: None,
        }
    }
    #[cfg(target_os = "windows")]
    {
        DoctorCheck {
            name: "Display / Overlay".to_string(),
            state: CheckState::Ok,
            detail: "Windows — topmost WS_EX_NOACTIVATE click-through overlay supported".to_string(),
            fix: None,
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        DoctorCheck {
            name: "Display / Overlay".to_string(),
            state: CheckState::Warn,
            detail: "Unsupported desktop platform".to_string(),
            fix: None,
        }
    }
}

fn accessibility_fix_hint() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        "Ensure at-spi2-core is running; for Electron editors launch with --force-renderer-accessibility."
    }
    #[cfg(target_os = "macos")]
    {
        "Enable megacook under System Settings -> Privacy & Security -> Accessibility."
    }
    #[cfg(target_os = "windows")]
    {
        "Ensure Windows UI Automation is available and not blocked by elevation mismatch."
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        "Check OS accessibility permissions."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_produces_all_core_diagnostic_checks() {
        let report = run_doctor(false);
        let names: Vec<&str> = report.checks.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"Settings"));
        assert!(names.contains(&"Vocabulary"));
        assert!(names.contains(&"Display / Overlay"));
        assert!(names.contains(&"Accessibility"));
        assert!(names.contains(&"Agent hooks & skills"));
        assert!(names.contains(&"AI providers"));
        let human = report.format_human();
        assert!(human.contains("megacook doctor"));
        let json = serde_json::to_string(&report).expect("serialize doctor report");
        assert!(json.contains("Accessibility"));
    }
}
