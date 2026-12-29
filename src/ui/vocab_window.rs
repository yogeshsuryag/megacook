//! Main megacook desktop window:
//! - Vocabulary browser with live search, category filters, and inline Add/Edit/Delete
//! - Agents & Hooks status dashboard with one-click Install / Uninstall and Hyprland bind guide
//! - Native Composer with a real editable text input, live offline + AI suggestions, and one-click Apply.

use crate::adapters::{detect_all_status, install_agent, uninstall_agent};
use crate::ui::overlay::view_overlay_embedded;
use crate::ui::{ActiveTab, AppState, VocabFilter, theme};
use crate::vocab::{Category, Term};
use rune::{Cx, El, col, el, row, spacer, text, text_input};

pub fn view_main_window(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let top_bar = row()
        .w_full()
        .h(52.0)
        .px(18.0)
        .gap(12.0)
        .center_y()
        .fill(theme::SURFACE)
        .border(1.0, theme::BORDER)
        .child(text("megacook").font(theme::FONT_TITLE).color(theme::AMBER))
        .child(
            el().px(8.0)
                .py(2.0)
                .radius(99.0)
                .fill(theme::AMBER_SOFT)
                .child(
                    text(format!("{} terms", s.vocab.terms().len()))
                        .font(theme::FONT_CAPTION)
                        .color(theme::AMBER),
                ),
        )
        .child(spacer())
        .child(tab_button("Vocabulary", ActiveTab::Vocabulary, s.active_tab))
        .child(tab_button("Agents & Hooks", ActiveTab::Agents, s.active_tab))
        .child(tab_button("Composer", ActiveTab::Composer, s.active_tab))
        .child(
            el().key("main-ai-btn")
                .px(10.0)
                .py(5.0)
                .radius(6.0)
                .fill(if s.ai_enabled {
                    theme::SKY_SOFT
                } else {
                    theme::SURFACE_RAISED
                })
                .border(
                    1.0,
                    if s.ai_enabled {
                        theme::SKY.alpha(0.45)
                    } else {
                        theme::BORDER
                    },
                )
                .child(
                    text(if s.ai_enabled { "AI On" } else { "AI Off" })
                        .font(theme::FONT_CAPTION)
                        .color(if s.ai_enabled {
                            theme::SKY
                        } else {
                            theme::TEXT_MUTED
                        }),
                )
                .on_press(|s: &mut AppState| {
                    s.toggle_ai();
                }),
        )
        .child(
            el().key("main-pause-btn")
                .px(10.0)
                .py(5.0)
                .radius(6.0)
                .fill(if s.privacy.observing {
                    theme::EMERALD_SOFT
                } else {
                    theme::SURFACE_RAISED
                })
                .border(
                    1.0,
                    if s.privacy.observing {
                        theme::EMERALD.alpha(0.45)
                    } else {
                        theme::BORDER
                    },
                )
                .child(
                    text(if s.privacy.observing {
                        "Observing"
                    } else {
                        "Paused"
                    })
                    .font(theme::FONT_CAPTION)
                    .color(if s.privacy.observing {
                        theme::EMERALD
                    } else {
                        theme::TEXT_SECONDARY
                    }),
                )
                .on_press(|s: &mut AppState| {
                    s.toggle_observing();
                }),
        );

    let body = match s.active_tab {
        ActiveTab::Vocabulary => view_vocab_tab(s),
        ActiveTab::Agents => view_agents_tab(s),
        ActiveTab::Composer => view_composer_tab(s, cx),
    };

    let mut root = col()
        .key("megacook-main-root")
        .w_full()
        .h_full()
        .fill(theme::BG)
        .child(top_bar)
        .child(el().w_full().grow(1.0).padding(18.0).child(body));

    if let Some(ref toast) = s.status_toast {
        root = root.child(
            row()
                .w_full()
                .px(18.0)
                .py(8.0)
                .fill(theme::SURFACE)
                .border(1.0, theme::BORDER)
                .child(
                    text(toast.clone())
                        .font(theme::FONT_CAPTION)
                        .color(theme::EMERALD),
                ),
        );
    }

    root
}

fn tab_button(label: &str, tab: ActiveTab, current: ActiveTab) -> El {
    let active = tab == current;
    el().key(format!("tab-{label}"))
        .px(12.0)
        .py(6.0)
        .radius(6.0)
        .fill(if active {
            theme::SURFACE_RAISED
        } else {
            theme::BG.alpha(0.0)
        })
        .border(
            1.0,
            if active {
                theme::BORDER_STRONG
            } else {
                theme::BG.alpha(0.0)
            },
        )
        .child(
            text(label)
                .font(theme::FONT_LABEL)
                .color(if active {
                    theme::TEXT
                } else {
                    theme::TEXT_SECONDARY
                }),
        )
        .on_press(move |s: &mut AppState| {
            s.active_tab = tab;
        })
}

fn filter_pill(label: &str, filter: VocabFilter, current: VocabFilter) -> El {
    let active = filter == current;
    el().key(format!("filter-{label}"))
        .px(10.0)
        .py(5.0)
        .radius(99.0)
        .fill(if active {
            theme::AMBER_SOFT
        } else {
            theme::SURFACE
        })
        .border(
            1.0,
            if active {
                theme::AMBER.alpha(0.5)
            } else {
                theme::BORDER
            },
        )
        .child(
            text(label)
                .font(theme::FONT_CAPTION)
                .color(if active {
                    theme::AMBER
                } else {
                    theme::TEXT_SECONDARY
                }),
        )
        .on_press(move |s: &mut AppState| {
            s.vocab_filter = filter;
        })
}

fn view_vocab_tab(s: &AppState) -> El {
    let cat = match s.vocab_filter {
        VocabFilter::All => None,
        VocabFilter::Engineering => Some(Category::Engineering),
        VocabFilter::GameDesign => Some(Category::GameDesign),
        VocabFilter::Custom => Some(Category::Custom),
    };
    let filtered: Vec<Term> = s
        .vocab
        .filter(&s.search_edit.text, cat.as_ref())
        .into_iter()
        .cloned()
        .collect();

    let search_box = el()
        .w(210.0)
        .px(10.0)
        .py(5.0)
        .radius(6.0)
        .fill(theme::SURFACE)
        .border(1.0, theme::BORDER)
        .child(
            text_input(&s.search_edit, theme::FONT_CAPTION)
                .key("vocab-search-input")
                .label("Search vocabulary")
                .single_line()
                .w_full()
                .color(theme::TEXT)
                .placeholder("Search terms...", theme::TEXT_MUTED)
                .on_edit(|s: &mut AppState| &mut s.search_edit),
        );

    let filters = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(filter_pill("All (43+)", VocabFilter::All, s.vocab_filter))
        .child(filter_pill(
            "Engineering (16)",
            VocabFilter::Engineering,
            s.vocab_filter,
        ))
        .child(filter_pill(
            "Game Design (27)",
            VocabFilter::GameDesign,
            s.vocab_filter,
        ))
        .child(filter_pill("Custom / AI", VocabFilter::Custom, s.vocab_filter))
        .child(spacer())
        .child(search_box)
        .child(
            el().key("vocab-new-btn")
                .px(10.0)
                .py(5.0)
                .radius(6.0)
                .fill(theme::AMBER_SOFT)
                .border(1.0, theme::AMBER.alpha(0.45))
                .child(
                    text("+ New Term")
                        .font(theme::FONT_CAPTION)
                        .color(theme::AMBER),
                )
                .on_press(|s: &mut AppState| {
                    s.open_new_vocab_form();
                }),
        );

    let mut page = col().w_full().h_full().gap(12.0).child(filters);

    if s.show_vocab_form {
        page = page.child(view_vocab_form(s));
    }

    let mut list = col().w_full().gap(8.0);
    for (idx, term) in filtered.into_iter().take(12).enumerate() {
        let cat_color = match term.category {
            Category::Engineering => theme::AMBER,
            Category::GameDesign => theme::SKY,
            Category::Custom => theme::EMERALD,
        };
        let replaces = if term.replaces.is_empty() {
            String::new()
        } else {
            format!("Replaces: {}", term.replaces.join(", "))
        };
        let term_for_edit = term.clone();
        let id_for_del = term.id.clone();

        list = list.child(
            col()
                .key(format!("vocab-row-{idx}"))
                .w_full()
                .padding(11.0)
                .gap(4.0)
                .radius(9.0)
                .fill(theme::SURFACE)
                .border(1.0, theme::BORDER)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(8.0)
                        .child(
                            text(term.term.clone())
                                .font(theme::FONT_LABEL)
                                .color(theme::TEXT),
                        )
                        .child(
                            el().px(7.0)
                                .py(2.0)
                                .radius(4.0)
                                .fill(cat_color.alpha(0.14))
                                .child(
                                    text(term.category.label())
                                        .font(theme::FONT_CAPTION)
                                        .color(cat_color),
                                ),
                        )
                        .child(spacer())
                        .child(
                            el().key(format!("vocab-edit-{idx}"))
                                .px(7.0)
                                .py(2.0)
                                .radius(4.0)
                                .fill(theme::SURFACE_RAISED)
                                .border(1.0, theme::BORDER)
                                .child(
                                    text("Edit")
                                        .font(theme::FONT_CAPTION)
                                        .color(theme::TEXT_SECONDARY),
                                )
                                .on_press(move |s: &mut AppState| {
                                    s.open_edit_vocab_form(&term_for_edit);
                                }),
                        )
                        .child(
                            el().key(format!("vocab-del-{idx}"))
                                .px(7.0)
                                .py(2.0)
                                .radius(4.0)
                                .fill(theme::SURFACE_RAISED)
                                .border(1.0, theme::BORDER)
                                .child(
                                    text("Delete")
                                        .font(theme::FONT_CAPTION)
                                        .color(theme::CORAL),
                                )
                                .on_press(move |s: &mut AppState| {
                                    s.delete_vocab_term(&id_for_del);
                                }),
                        ),
                )
                .child(
                    text(term.meaning)
                        .font(theme::FONT_BODY)
                        .color(theme::TEXT_SECONDARY)
                        .w_full()
                        .wrap(),
                )
                .child(
                    text(replaces)
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                ),
        );
    }

    page.child(list)
}

fn view_vocab_form(s: &AppState) -> El {
    let title = if s.editing_term_id.is_some() {
        "Edit vocabulary term"
    } else {
        "Add new vocabulary term"
    };

    col()
        .key("vocab-form")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(10.0)
        .fill(theme::SURFACE_RAISED)
        .border(1.0, theme::AMBER.alpha(0.45))
        .child(text(title).font(theme::FONT_LABEL).color(theme::AMBER))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    el().w(220.0)
                        .px(8.0)
                        .py(6.0)
                        .radius(6.0)
                        .fill(theme::SURFACE)
                        .border(1.0, theme::BORDER)
                        .child(
                            text_input(&s.vocab_term_edit, theme::FONT_BODY)
                                .key("vocab-term-field")
                                .label("Term")
                                .single_line()
                                .w_full()
                                .color(theme::TEXT)
                                .placeholder("Term (e.g. global illumination)", theme::TEXT_MUTED)
                                .on_edit(|s: &mut AppState| &mut s.vocab_term_edit),
                        ),
                )
                .child(
                    el().grow(1.0)
                        .px(8.0)
                        .py(6.0)
                        .radius(6.0)
                        .fill(theme::SURFACE)
                        .border(1.0, theme::BORDER)
                        .child(
                            text_input(&s.vocab_replaces_edit, theme::FONT_BODY)
                                .key("vocab-replaces-field")
                                .label("Vague phrases replaced")
                                .single_line()
                                .w_full()
                                .color(theme::TEXT)
                                .placeholder(
                                    "Replaces (comma-separated, e.g. bounced lighting, soft light)",
                                    theme::TEXT_MUTED,
                                )
                                .on_edit(|s: &mut AppState| &mut s.vocab_replaces_edit),
                        ),
                ),
        )
        .child(
            el().w_full()
                .px(8.0)
                .py(6.0)
                .radius(6.0)
                .fill(theme::SURFACE)
                .border(1.0, theme::BORDER)
                .child(
                    text_input(&s.vocab_meaning_edit, theme::FONT_BODY)
                        .key("vocab-meaning-field")
                        .label("Meaning")
                        .single_line()
                        .w_full()
                        .color(theme::TEXT)
                        .placeholder("Meaning / why this term sharpens prompts", theme::TEXT_MUTED)
                        .on_edit(|s: &mut AppState| &mut s.vocab_meaning_edit),
                ),
        )
        .child(
            row()
                .gap(8.0)
                .child(
                    el().key("vocab-form-save")
                        .px(12.0)
                        .py(5.0)
                        .radius(6.0)
                        .fill(theme::EMERALD_SOFT)
                        .border(1.0, theme::EMERALD.alpha(0.45))
                        .child(
                            text("Save Term")
                                .font(theme::FONT_CAPTION)
                                .color(theme::EMERALD),
                        )
                        .on_press(|s: &mut AppState| {
                            s.save_vocab_form();
                        }),
                )
                .child(
                    el().key("vocab-form-cancel")
                        .px(10.0)
                        .py(5.0)
                        .radius(6.0)
                        .fill(theme::SURFACE)
                        .border(1.0, theme::BORDER)
                        .child(
                            text("Cancel")
                                .font(theme::FONT_CAPTION)
                                .color(theme::TEXT_SECONDARY),
                        )
                        .on_press(|s: &mut AppState| {
                            s.show_vocab_form = false;
                            s.editing_term_id = None;
                        }),
                ),
        )
}

fn view_agents_tab(s: &AppState) -> El {
    let mut rows = col().w_full().gap(8.0);
    for (idx, agent) in s.agent_statuses.iter().enumerate() {
        let id_install = agent.id.clone();
        let id_uninstall = agent.id.clone();
        let badge_text = if agent.hook_configured || agent.skill_configured {
            "Configured"
        } else if agent.installed_on_system {
            "Detected"
        } else {
            "Not detected"
        };
        let badge_col = if agent.hook_configured || agent.skill_configured {
            theme::EMERALD
        } else if agent.installed_on_system {
            theme::AMBER
        } else {
            theme::TEXT_MUTED
        };

        rows = rows.child(
            row()
                .key(format!("agent-row-{idx}"))
                .w_full()
                .padding(12.0)
                .gap(12.0)
                .center_y()
                .radius(10.0)
                .fill(theme::SURFACE)
                .border(1.0, theme::BORDER)
                .child(
                    col()
                        .gap(2.0)
                        .grow(1.0)
                        .child(
                            text(agent.label.clone())
                                .font(theme::FONT_LABEL)
                                .color(theme::TEXT),
                        )
                        .child(
                            text(format!(
                                "Hook: {} · Skill: {}",
                                if agent.hook_configured { "on" } else { "off" },
                                if agent.skill_configured { "on" } else { "off" }
                            ))
                            .font(theme::FONT_CAPTION)
                            .color(theme::TEXT_SECONDARY),
                        ),
                )
                .child(
                    el().px(8.0)
                        .py(3.0)
                        .radius(99.0)
                        .fill(badge_col.alpha(0.15))
                        .child(text(badge_text).font(theme::FONT_CAPTION).color(badge_col)),
                )
                .child(
                    el().key(format!("install-btn-{idx}"))
                        .px(10.0)
                        .py(5.0)
                        .radius(6.0)
                        .fill(theme::EMERALD_SOFT)
                        .border(1.0, theme::EMERALD.alpha(0.4))
                        .child(
                            text("Install")
                                .font(theme::FONT_CAPTION)
                                .color(theme::EMERALD),
                        )
                        .on_press(move |s: &mut AppState| {
                            match install_agent(&id_install, false, false) {
                                Ok(_) => {
                                    s.agent_statuses = detect_all_status(false);
                                    s.status_toast =
                                        Some(format!("Installed hook & skill for {id_install}."));
                                }
                                Err(e) => s.status_toast = Some(e),
                            }
                        }),
                )
                .child(
                    el().key(format!("uninstall-btn-{idx}"))
                        .px(10.0)
                        .py(5.0)
                        .radius(6.0)
                        .fill(theme::SURFACE_RAISED)
                        .border(1.0, theme::BORDER)
                        .child(
                            text("Remove")
                                .font(theme::FONT_CAPTION)
                                .color(theme::TEXT_SECONDARY),
                        )
                        .on_press(move |s: &mut AppState| {
                            let _ = uninstall_agent(&id_uninstall, false, false);
                            s.agent_statuses = detect_all_status(false);
                            s.status_toast = Some(format!("Removed megacook from {id_uninstall}."));
                        }),
                ),
        );
    }

    let hyprland_card = col()
        .w_full()
        .padding(10.0)
        .gap(4.0)
        .radius(8.0)
        .fill(theme::SURFACE)
        .border(1.0, theme::BORDER)
        .child(
            text("Hyprland / Wayland Keybinds")
                .font(theme::FONT_LABEL)
                .color(theme::SKY),
        )
        .child(
            text("bind = CTRL ALT, Return, exec, megacook accept  |  bind = CTRL ALT, BackSpace, exec, megacook dismiss")
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_SECONDARY)
                .w_full()
                .wrap(),
        );

    col()
        .w_full()
        .gap(12.0)
        .child(
            text("Install fail-open context hooks and the portable megacook SKILL.md into your coding agents.")
                .font(theme::FONT_BODY)
                .color(theme::TEXT_SECONDARY),
        )
        .child(rows)
        .child(hyprland_card)
}

fn view_composer_tab(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let header = col()
        .w_full()
        .gap(4.0)
        .child(
            text("Native Prompt Composer")
                .font(theme::FONT_TITLE)
                .color(theme::TEXT),
        )
        .child(
            text("Type or paste a prompt below for live offline + AI suggestions. Accepting updates this draft directly without touching other apps.")
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_SECONDARY)
                .w_full()
                .wrap(),
        );

    let draft_box = col()
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(10.0)
        .fill(theme::SURFACE)
        .border(1.0, theme::BORDER)
        .child(
            text("PROMPT DRAFT")
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
        )
        .child(
            el().w_full()
                .min_h(88.0)
                .padding(8.0)
                .radius(6.0)
                .fill(theme::BG)
                .border(1.0, theme::BORDER)
                .child(
                    text_input(&s.composer_edit, theme::FONT_BODY)
                        .key("composer-draft-input")
                        .label("Prompt draft")
                        .w_full()
                        .min_h(72.0)
                        .color(theme::TEXT)
                        .placeholder(
                            "Type a rough prompt here (e.g. don't guess why it's slow, fix these confusing flags)...",
                            theme::TEXT_MUTED,
                        )
                        .on_edit(|s: &mut AppState| &mut s.composer_edit)
                        .on_input_change(|s: &mut AppState, _| {
                            s.on_composer_changed();
                        }),
                ),
        )
        .child(
            row()
                .gap(8.0)
                .child(
                    el().key("composer-copy-btn")
                        .px(10.0)
                        .py(6.0)
                        .radius(6.0)
                        .fill(theme::EMERALD_SOFT)
                        .border(1.0, theme::EMERALD.alpha(0.45))
                        .child(
                            text("Copy Improved Prompt")
                                .font(theme::FONT_CAPTION)
                                .color(theme::EMERALD),
                        )
                        .on_press(|s: &mut AppState| {
                            let _ = crate::platform::write_clipboard_text(&s.draft);
                            s.status_toast =
                                Some("Copied improved prompt to clipboard.".to_string());
                        }),
                )
                .child(
                    el().key("composer-clear-btn")
                        .px(10.0)
                        .py(6.0)
                        .radius(6.0)
                        .fill(theme::SURFACE_RAISED)
                        .border(1.0, theme::BORDER)
                        .child(
                            text("Clear")
                                .font(theme::FONT_CAPTION)
                                .color(theme::TEXT_SECONDARY),
                        )
                        .on_press(|s: &mut AppState| {
                            s.composer_edit = rune::TextEdit::new("");
                            s.on_composer_changed();
                        }),
                ),
        );

    col()
        .w_full()
        .h_full()
        .gap(12.0)
        .child(header)
        .child(draft_box)
        .child(el().w_full().grow(1.0).child(view_overlay_embedded(s, cx)))
}
