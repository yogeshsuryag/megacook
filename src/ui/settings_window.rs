//! 04-settings.png — Raycast-style Settings window.
//! 860 x 616pt, 18pt outer radius, 10pt outer padding, 224pt floating inset sidebar,
//! grouped 12pt cards with hairline dividers, plain-language descriptions, and real
//! persisted controls.

use super::components::{brand_mark, hairline_h, hairline_v, keycap_chord, toggle_switch};
use super::{AppState, MainView, SettingsSection, tokens};
use crate::config::KNOWN_AGENTS;
use rune::el::{col, el, row, text};
use rune::El;

pub fn view_settings_window(s: &AppState) -> El {
    row()
        .key("settings-window-root")
        .w_full()
        .h_full()
        .padding(tokens::SPACE_10)
        .fill(tokens::SURFACE_WINDOW)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_WINDOW)
        .radius(tokens::RADIUS_WINDOW)
        .child(view_sidebar(s))
        .child(view_main_pane(s))
}

fn view_sidebar(s: &AppState) -> El {
    let primary_items: &[(SettingsSection, &str, &str)] = &[
        (SettingsSection::General, "☼", "General"),
        (SettingsSection::GhostSuggestions, "≡", "Ghost Suggestions"),
        (SettingsSection::Agents, "▣", "Agents"),
        (SettingsSection::Vocabulary, "▤", "Vocabulary"),
        (SettingsSection::AiProvider, "✦", "AI Provider"),
    ];
    let secondary_items: &[(SettingsSection, &str, &str)] = &[
        (SettingsSection::Privacy, "⛨", "Privacy"),
        (SettingsSection::About, "ⓘ", "About"),
    ];

    let mut side = col()
        .key("settings-sidebar")
        .w(tokens::SETTINGS_SIDEBAR_W)
        .h_full()
        .padding(tokens::SPACE_10)
        .gap(tokens::SPACE_4)
        .radius(tokens::RADIUS_CARD)
        .fill(tokens::SURFACE_SIDEBAR)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_SUBTLE)
        .child(
            row()
                .w_full()
                .px(tokens::SPACE_10)
                .pt(tokens::SPACE_8)
                .pb(tokens::SPACE_12)
                .gap(tokens::SPACE_8)
                .center_y()
                .child(brand_mark())
                .child(
                    text("megacook")
                        .font(tokens::FONT_SIDEBAR_BRAND)
                        .color(tokens::TEXT_PRIMARY),
                ),
        );

    for &(section, glyph, label) in primary_items {
        side = side.child(sidebar_item(section, glyph, label, s.settings_section == section));
    }

    side = side.child(
        el().w_full()
            .px(tokens::SPACE_8)
            .py(tokens::SPACE_8)
            .child(hairline_h()),
    );

    for &(section, glyph, label) in secondary_items {
        side = side.child(sidebar_item(section, glyph, label, s.settings_section == section));
    }

    side
}

fn sidebar_item(section: SettingsSection, glyph: &str, label: &str, selected: bool) -> El {
    let row_bg = if selected {
        tokens::SURFACE_SELECTED
    } else {
        tokens::TRANSPARENT
    };
    let icon_bg = if selected {
        tokens::SURFACE_ICON_CHIP_SELECTED
    } else {
        tokens::SURFACE_ICON_CHIP
    };
    let fg = if selected {
        tokens::TEXT_PRIMARY
    } else {
        tokens::TEXT_SECONDARY
    };
    let font = if selected {
        tokens::FONT_SIDEBAR_NAV_SELECTED
    } else {
        tokens::FONT_SIDEBAR_NAV
    };

    row()
        .key(format!("settings-nav-{label}"))
        .w_full()
        .h(tokens::SETTINGS_NAV_ROW_H)
        .px(tokens::SPACE_10)
        .gap(tokens::SPACE_10)
        .radius(tokens::RADIUS_ROW)
        .fill(row_bg)
        .hover_fill(tokens::SURFACE_HOVER)
        .center_y()
        .child(
            el().w(tokens::SETTINGS_NAV_ICON_SIZE)
                .h(tokens::SETTINGS_NAV_ICON_SIZE)
                .radius(tokens::RADIUS_KEYCAP)
                .fill(icon_bg)
                .center()
                .child(text(glyph).font(tokens::FONT_KEYCAP).color(fg)),
        )
        .child(text(label).font(font).color(fg))
        .on_press(move |st: &mut AppState| {
            st.select_settings_section(section);
        })
}

fn view_main_pane(s: &AppState) -> El {
    let body = match s.settings_section {
        SettingsSection::General => view_general_section(s),
        SettingsSection::GhostSuggestions => view_ghost_section(s),
        SettingsSection::Agents => view_agents_section(s),
        SettingsSection::Vocabulary => view_vocab_section(s),
        SettingsSection::AiProvider => view_ai_section(s),
        SettingsSection::Privacy => view_privacy_section(s),
        SettingsSection::About => view_about_section(s),
    };

    col()
        .key("settings-main-pane")
        .grow(tokens::GROW_ONE)
        .min_w(tokens::ZERO)
        .h_full()
        .pl(tokens::SPACE_24)
        .pr(tokens::SPACE_20)
        .pb(tokens::SPACE_16)
        .child(view_main_header(s))
        .child(
            body.grow(tokens::GROW_ONE)
                .min_h(tokens::ZERO)
                .scroll(rune::ScrollSpec::default()),
        )
}

fn view_main_header(s: &AppState) -> El {
    let can_back = s.settings_history_index > 0;
    let can_fwd = s.settings_history_index + 1 < s.settings_history.len();

    row()
        .key("settings-main-header")
        .w_full()
        .h(tokens::SETTINGS_HEADER_H)
        .pb(tokens::SPACE_8)
        .center_y()
        .child(
            row()
                .gap(tokens::SPACE_12)
                .center_y()
                .child(
                    row()
                        .h(tokens::SETTINGS_NAV_ARROWS_H)
                        .px(tokens::SPACE_4)
                        .radius(tokens::RADIUS_PILL)
                        .fill(tokens::SURFACE_NAV_PILL)
                        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_SUBTLE)
                        .center_y()
                        .child(
                            el().key("settings-nav-back")
                                .w(tokens::SETTINGS_NAV_ARROW_W)
                                .h(tokens::SETTINGS_NAV_ARROW_H)
                                .center()
                                .child(
                                    text("‹")
                                        .font(tokens::FONT_ROW_LABEL)
                                        .color(if can_back {
                                            tokens::TEXT_SECONDARY
                                        } else {
                                            tokens::TEXT_DIM
                                        }),
                                )
                                .on_press(|st: &mut AppState| {
                                    st.settings_nav_back();
                                }),
                        )
                        .child(hairline_v(tokens::SETTINGS_NAV_ARROW_SEP_H))
                        .child(
                            el().key("settings-nav-fwd")
                                .w(tokens::SETTINGS_NAV_ARROW_W)
                                .h(tokens::SETTINGS_NAV_ARROW_H)
                                .center()
                                .child(
                                    text("›")
                                        .font(tokens::FONT_ROW_LABEL)
                                        .color(if can_fwd {
                                            tokens::TEXT_SECONDARY
                                        } else {
                                            tokens::TEXT_DIM
                                        }),
                                )
                                .on_press(|st: &mut AppState| {
                                    st.settings_nav_forward();
                                }),
                        ),
                )
                .child(
                    text(s.settings_section.title())
                        .font(tokens::FONT_HEADER_TITLE)
                        .color(tokens::TEXT_PRIMARY),
                ),
        )
        .child(el().grow(tokens::GROW_ONE))
        .child(toggle_switch(
            "settings-master-toggle",
            s.settings_store.settings.observing,
            |st: &mut AppState| {
                st.toggle_observing();
            },
        ))
}

fn section_heading(title: &str) -> El {
    el().w_full()
        .pt(tokens::SPACE_4)
        .pb(tokens::SPACE_8)
        .pl(tokens::SPACE_2)
        .child(
            text(title)
                .font(tokens::FONT_SECTION_HEADING)
                .color(tokens::TEXT_PRIMARY),
        )
}

fn grouped_card(rows: Vec<El>) -> El {
    let mut card = col()
        .w_full()
        .radius(tokens::RADIUS_CARD)
        .fill(tokens::SURFACE_CARD)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_SUBTLE);

    let last = rows.len().saturating_sub(1);
    for (idx, r) in rows.into_iter().enumerate() {
        card = card.child(r);
        if idx < last {
            card = card.child(hairline_h());
        }
    }
    card
}

fn setting_row(label: &str, description: &str, control: El) -> El {
    row()
        .w_full()
        .px(tokens::SPACE_16)
        .py(tokens::SPACE_8)
        .gap(tokens::SPACE_16)
        .center_y()
        .child(
            col()
                .grow(tokens::GROW_ONE)
                .min_w(tokens::ZERO)
                .gap(tokens::SPACE_2)
                .child(
                    text(label)
                        .font(tokens::FONT_SETTING_LABEL)
                        .color(tokens::TEXT_PRIMARY),
                )
                .child(
                    text(description)
                        .font(tokens::FONT_DESCRIPTION)
                        .color(tokens::TEXT_MUTED)
                        .w_full()
                        .wrap(),
                ),
        )
        .child(control)
}

fn value_button<S: 'static>(
    key: &'static str,
    value: &str,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    row()
        .key(key)
        .px(tokens::SPACE_10)
        .py(tokens::SPACE_6)
        .gap(tokens::SPACE_6)
        .radius(tokens::RADIUS_ROW)
        .fill(tokens::SURFACE_KEYCAP)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_SUBTLE)
        .hover_fill(tokens::SURFACE_SELECTED)
        .center_y()
        .child(
            text(value)
                .font(tokens::FONT_CATEGORY)
                .color(tokens::TEXT_PRIMARY),
        )
        .child(
            text("⌄")
                .font(tokens::FONT_DESCRIPTION)
                .color(tokens::TEXT_MUTED),
        )
        .on_press(on_press)
}

/// 04-settings.png default section: Connected Agents + Behavior.
fn view_agents_section(s: &AppState) -> El {
    let mut agent_rows = Vec::new();
    for desc in KNOWN_AGENTS {
        let enabled = s.settings_store.settings.is_agent_enabled(desc.id);
        let id_owned = desc.id;
        let toggle_key: &'static str = match desc.id {
            "cursor" => "agent-toggle-cursor",
            "codex" => "agent-toggle-codex",
            "grok-build" => "agent-toggle-grok-build",
            "opencode" => "agent-toggle-opencode",
            "t3code" => "agent-toggle-t3code",
            "antigravity" => "agent-toggle-antigravity",
            _ => "agent-toggle-other",
        };
        agent_rows.push(setting_row(
            desc.label,
            desc.description,
            toggle_switch(toggle_key, enabled, move |st: &mut AppState| {
                st.toggle_agent_enabled(id_owned);
            }),
        ));
    }

    let accept_label = s.settings_store.settings.shortcuts.accept.label();
    let behavior_rows = vec![
        setting_row(
            "Accept Shortcut",
            "Key used to accept an inline or fallback ghost suggestion",
            value_button("behavior-accept-shortcut", accept_label, |st: &mut AppState| {
                st.cycle_accept_shortcut();
            }),
        ),
        setting_row(
            "Chat Context",
            "Read recent messages from connected agents to propose new terms",
            toggle_switch(
                "behavior-chat-context",
                s.settings_store.settings.chat_context_enabled,
                |st: &mut AppState| {
                    st.toggle_chat_context();
                },
            ),
        ),
    ];

    col()
        .w_full()
        .gap(tokens::SPACE_12)
        .child(
            col()
                .w_full()
                .child(section_heading("Connected Agents"))
                .child(grouped_card(agent_rows)),
        )
        .child(
            col()
                .w_full()
                .child(section_heading("Behavior"))
                .child(grouped_card(behavior_rows)),
        )
}

fn view_general_section(s: &AppState) -> El {
    let rows = vec![
        setting_row(
            "Live Observation",
            "Watch focused prompt boxes in enabled coding agents",
            toggle_switch(
                "general-observing-toggle",
                s.settings_store.settings.observing,
                |st: &mut AppState| {
                    st.toggle_observing();
                },
            ),
        ),
        setting_row(
            "Launch at login",
            "Start megacook quietly in the background when you sign in",
            toggle_switch(
                "general-launch-at-login",
                s.settings_store.settings.launch_at_login,
                |st: &mut AppState| {
                    st.toggle_launch_at_login();
                },
            ),
        ),
        setting_row(
            "Vocabulary Launcher",
            "Browse, search, and edit your precision terms",
            value_button("general-open-vocab", "Open", |st: &mut AppState| {
                st.open_main_view(MainView::Vocabulary);
            }),
        ),
    ];

    let open_hotkey_label = s.settings_store.settings.shortcuts.open_launcher.clone();
    let shortcut_rows = vec![
        setting_row(
            "Open Vocabulary",
            "Global hotkey to open or focus the megacook window from anywhere",
            value_button(
                "general-open-launcher-hotkey",
                &open_hotkey_label,
                |st: &mut AppState| {
                    st.cycle_open_launcher_shortcut();
                },
            ),
        ),
        setting_row(
            "Accept suggestion",
            "Replaces the underlined phrase only while a suggestion is visible",
            keycap_chord(s.effective_accept_accelerator()),
        ),
        setting_row(
            "Action menu",
            "Opens Replace, Add to vocab, and Dismiss actions",
            keycap_chord(&s.settings_store.settings.shortcuts.action_menu),
        ),
        setting_row(
            "Add to vocabulary",
            "Saves a newly proposed term to your personal list",
            keycap_chord(&s.settings_store.settings.shortcuts.add_to_vocab),
        ),
        setting_row(
            "Dismiss suggestion",
            "Clears the active suggestion without changing your prompt",
            keycap_chord(&s.settings_store.settings.shortcuts.dismiss),
        ),
    ];

    col()
        .w_full()
        .gap(tokens::SPACE_16)
        .child(
            col()
                .w_full()
                .child(section_heading("General"))
                .child(grouped_card(rows)),
        )
        .child(
            col()
                .w_full()
                .child(section_heading("Shortcuts"))
                .child(grouped_card(shortcut_rows)),
        )
}

fn view_ghost_section(s: &AppState) -> El {
    let debounce_label = format!("{} ms", s.settings_store.settings.debounce_ms);
    let rows = vec![
        setting_row(
            "Display Mode",
            "Use inline ghost text where supported, or always show the compact strip",
            value_button(
                "ghost-mode-btn",
                s.settings_store.settings.ghost_mode.label(),
                |st: &mut AppState| {
                    st.cycle_ghost_mode();
                },
            ),
        ),
        setting_row(
            "Typing Pause",
            "Wait briefly after you stop typing before showing a ghost suggestion",
            value_button("ghost-debounce-btn", &debounce_label, |st: &mut AppState| {
                st.cycle_debounce();
            }),
        ),
        setting_row(
            "Show Tab Keycap",
            "Display a quiet keycap hint beside inline ghost text",
            toggle_switch(
                "ghost-keycap-toggle",
                s.settings_store.settings.show_tab_keycap,
                |st: &mut AppState| {
                    st.toggle_show_tab_keycap();
                },
            ),
        ),
        setting_row(
            "Escape Dismisses",
            "Clear a visible suggestion when pressing Esc",
            toggle_switch(
                "ghost-esc-toggle",
                s.settings_store.settings.shortcuts.escape_dismisses,
                |st: &mut AppState| {
                    st.toggle_escape_dismisses();
                },
            ),
        ),
    ];

    col()
        .w_full()
        .child(section_heading("Ghost Suggestions"))
        .child(grouped_card(rows))
}

fn view_vocab_section(s: &AppState) -> El {
    let total = s.vocab.terms().len();
    let custom = s.vocab.terms().iter().filter(|t| !t.builtin).count();
    let summary = format!("{total} total terms ({custom} personal)");

    let rows = vec![
        setting_row(
            "Personal Vocabulary",
            &summary,
            value_button("vocab-section-open", "Browse", |st: &mut AppState| {
                st.open_main_view(MainView::Vocabulary);
            }),
        ),
    ];

    col()
        .w_full()
        .child(section_heading("Vocabulary"))
        .child(grouped_card(rows))
}

fn view_ai_section(s: &AppState) -> El {
    let detected = crate::analyzer::ai::detect_agent_clis();
    let detected_desc = if detected.is_empty() {
        "No coding agent CLI found on PATH; offline vocabulary matching remains active".to_string()
    } else {
        format!(
            "Detected: {}",
            detected
                .iter()
                .map(|c| c.label.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };

    let rows = vec![
        setting_row(
            "AI Term Proposals",
            "Use an installed coding agent CLI to suggest context-specific terms",
            toggle_switch("ai-enabled-toggle", s.ai_enabled, |st: &mut AppState| {
                st.toggle_ai();
            }),
        ),
        setting_row(
            "Preferred Provider",
            &detected_desc,
            value_button(
                "ai-provider-cycle",
                &s.settings_store.settings.ai_provider,
                |st: &mut AppState| {
                    st.cycle_ai_provider();
                },
            ),
        ),
    ];

    col()
        .w_full()
        .child(section_heading("AI Provider"))
        .child(grouped_card(rows))
}

fn view_privacy_section(s: &AppState) -> El {
    let rows = vec![
        setting_row(
            "Observe Terminal Windows",
            "Allow Codex and opencode detection inside terminal emulators",
            toggle_switch(
                "privacy-terminals-toggle",
                s.settings_store.settings.include_terminals,
                |st: &mut AppState| {
                    st.toggle_include_terminals();
                },
            ),
        ),
        setting_row(
            "Strict Allowlist",
            "Only enabled coding agents are ever read; password fields are always skipped",
            text("Always on")
                .font(tokens::FONT_CATEGORY)
                .color(tokens::TEXT_MUTED),
        ),
        setting_row(
            "Local Processing",
            "Prompt drafts stay in memory; zero keystroke logging or telemetry",
            text("Local only")
                .font(tokens::FONT_CATEGORY)
                .color(tokens::TEXT_MUTED),
        ),
    ];

    col()
        .w_full()
        .child(section_heading("Privacy"))
        .child(grouped_card(rows))
}

fn view_about_section(_s: &AppState) -> El {
    let rows = vec![
        setting_row(
            "megacook",
            "Native prompt precision assistant built with Rust and Rune",
            text(concat!("v", env!("CARGO_PKG_VERSION")))
                .font(tokens::FONT_CATEGORY)
                .color(tokens::TEXT_MUTED),
        ),
        setting_row(
            "Typography",
            "Inter (SIL OFL 1.1, bundled via Rune embedded-fonts)",
            text("Inter")
                .font(tokens::FONT_CATEGORY)
                .color(tokens::TEXT_MUTED),
        ),
        setting_row(
            "Default Vocabulary",
            "Starts with Lauren Tan (@poteto)'s 43 engineering and game-design terms",
            text("43 terms")
                .font(tokens::FONT_CATEGORY)
                .color(tokens::TEXT_MUTED),
        ),
    ];

    col()
        .w_full()
        .child(section_heading("About"))
        .child(grouped_card(rows))
}
