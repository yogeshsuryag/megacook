//! Native Vocabulary, Agents & Hooks, and Live Composer window for megacook.

use crate::ui::overlay::view_overlay;
use crate::ui::theme;
use crate::ui::{ActiveTab, AppState, VocabFilter};
use crate::vocab::Category;
use rune::{Cx, El, ScrollSpec, col, el, row, spacer, text};

pub fn view_main_window(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let sidebar = view_sidebar(s);
    let content = match s.active_tab {
        ActiveTab::Vocabulary => view_vocab_tab(s),
        ActiveTab::Agents => view_agents_tab(s),
        ActiveTab::Composer => view_composer_tab(s, cx),
    };

    row()
        .w_full()
        .h_full()
        .fill(theme::BG)
        .child(sidebar)
        .child(el().w(1.0).h_full().fill(theme::BORDER))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .padding(22.0)
                .gap(16.0)
                .child(content),
        )
}

fn view_sidebar(s: &AppState) -> El {
    let status_color = if s.privacy.observing {
        theme::EMERALD
    } else {
        theme::TEXT_MUTED
    };

    let nav_btn = |key: &str, label: String, tab: ActiveTab, active: bool| {
        el().key(key.to_string())
            .w_full()
            .px(12.0)
            .py(9.0)
            .radius(8.0)
            .fill(if active { theme::AMBER_SOFT } else { theme::BG })
            .border(
                1.0,
                if active {
                    theme::AMBER.alpha(0.45)
                } else {
                    theme::BG
                },
            )
            .child(
                text(label)
                    .font(theme::FONT_LABEL)
                    .color(if active {
                        theme::AMBER
                    } else {
                        theme::TEXT_SECONDARY
                    }),
            )
            .on_press(move |s: &mut AppState| {
                s.active_tab = tab;
            })
    };

    let detected_count = s
        .agent_statuses
        .iter()
        .filter(|a| a.installed_on_system)
        .count();

    col()
        .w(226.0)
        .h_full()
        .padding(16.0)
        .gap(12.0)
        .fill(theme::SURFACE)
        .child(
            row()
                .center_y()
                .gap(8.0)
                .child(el().size(10.0, 10.0).radius(5.0).fill(theme::AMBER))
                .child(text("megacook").font(theme::FONT_TITLE).color(theme::TEXT)),
        )
        .child(
            text("Native prompt precision")
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
        )
        .child(
            el().key("sidebar-observe-toggle")
                .w_full()
                .px(12.0)
                .py(9.0)
                .radius(8.0)
                .fill(status_color.alpha(0.12))
                .border(1.0, status_color.alpha(0.35))
                .child(
                    row()
                        .center_y()
                        .gap(8.0)
                        .child(el().size(8.0, 8.0).radius(4.0).fill(status_color))
                        .child(
                            text(if s.privacy.observing {
                                "Observing Active"
                            } else {
                                "Observation Paused"
                            })
                            .font(theme::FONT_CAPTION)
                            .color(status_color),
                        ),
                )
                .on_press(|s: &mut AppState| {
                    s.privacy.observing = !s.privacy.observing;
                }),
        )
        .child(nav_btn(
            "nav-vocab",
            format!("Vocabulary ({})", s.vocab.terms().len()),
            ActiveTab::Vocabulary,
            s.active_tab == ActiveTab::Vocabulary,
        ))
        .child(nav_btn(
            "nav-agents",
            format!("Agents & Hooks ({detected_count}/6)"),
            ActiveTab::Agents,
            s.active_tab == ActiveTab::Agents,
        ))
        .child(nav_btn(
            "nav-composer",
            "Live Composer".to_string(),
            ActiveTab::Composer,
            s.active_tab == ActiveTab::Composer,
        ))
        .child(spacer())
        .child(
            col()
                .w_full()
                .padding(12.0)
                .gap(5.0)
                .radius(8.0)
                .fill(theme::SURFACE_RAISED)
                .border(1.0, theme::BORDER)
                .child(
                    text("PRIVACY BOUNDARY")
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                )
                .child(
                    text("Allowlisted agents only. No password fields. Drafts stay in RAM.")
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_SECONDARY)
                        .w_full()
                        .wrap(),
                )
                .child(
                    text(format!("Accepted: {}", s.vocab.accepted_count()))
                        .font(theme::FONT_CAPTION)
                        .color(theme::EMERALD),
                ),
        )
}

fn view_vocab_tab(s: &AppState) -> El {
    let pill = |key: &str, label: &str, target: VocabFilter| {
        let active = s.vocab_filter == target;
        el().key(key.to_string())
            .px(11.0)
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
                s.vocab_filter = target;
            })
    };

    let cat_filter = match s.vocab_filter {
        VocabFilter::All => None,
        VocabFilter::Engineering => Some(Category::Engineering),
        VocabFilter::GameDesign => Some(Category::GameDesign),
        VocabFilter::Custom => Some(Category::Custom),
    };
    let filtered = s.vocab.filter(&s.search_query, cat_filter.as_ref());

    let header = row()
        .w_full()
        .center_y()
        .gap(12.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text("Personal Prompt Vocabulary")
                        .font(theme::FONT_TITLE)
                        .color(theme::TEXT),
                )
                .child(
                    text("Defaults to Lauren Tan (@poteto)'s 43 terms. Novel AI suggestions can be added with one keystroke.")
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_SECONDARY)
                        .w_full()
                        .wrap(),
                ),
        )
        .child(
            el().key("reset-defaults-btn")
                .px(11.0)
                .py(6.0)
                .radius(7.0)
                .fill(theme::SURFACE)
                .border(1.0, theme::BORDER)
                .child(
                    text("Reset poteto-43")
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_SECONDARY),
                )
                .on_press(|s: &mut AppState| {
                    let _ = s.vocab.reset_to_poteto_43();
                    s.status_toast = Some("Reset vocabulary to poteto's 43 defaults.".to_string());
                }),
        );

    let filters = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(pill("f-all", "All", VocabFilter::All))
        .child(pill("f-eng", "Engineering (16)", VocabFilter::Engineering))
        .child(pill("f-game", "Game Design (27)", VocabFilter::GameDesign))
        .child(pill("f-custom", "Custom / AI Added", VocabFilter::Custom))
        .child(spacer())
        .child(
            text(format!("Showing {} terms", filtered.len()))
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
        );

    let mut list = col().key("vocab-list").w_full().gap(8.0);
    for term in filtered {
        let cat_color = match term.category {
            Category::Engineering => theme::AMBER,
            Category::GameDesign => theme::SKY,
            Category::Custom => theme::EMERALD,
        };
        let replaces_preview = if term.replaces.is_empty() {
            "AI-matched contextually".to_string()
        } else {
            format!(
                "Replaces: {}",
                term.replaces
                    .iter()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" · ")
            )
        };
        let remove_id = term.id.clone();

        let item = col()
            .key(format!("term-{}", term.id))
            .w_full()
            .padding(12.0)
            .gap(5.0)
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
                            .radius(99.0)
                            .fill(cat_color.alpha(0.14))
                            .child(
                                text(term.category.label())
                                    .font(theme::FONT_CAPTION)
                                    .color(cat_color),
                            ),
                    )
                    .child(spacer())
                    .child(
                        el().key(format!("rm-{}", term.id))
                            .px(8.0)
                            .py(2.0)
                            .radius(5.0)
                            .fill(theme::SURFACE_RAISED)
                            .border(1.0, theme::BORDER)
                            .child(
                                text("Remove")
                                    .font(theme::FONT_CAPTION)
                                    .color(theme::TEXT_MUTED),
                            )
                            .on_press(move |s: &mut AppState| {
                                let _ = s.vocab.remove(&remove_id);
                                s.reanalyze();
                            }),
                    ),
            )
            .child(
                text(term.meaning.clone())
                    .font(theme::FONT_CAPTION)
                    .color(theme::TEXT_SECONDARY)
                    .w_full()
                    .wrap(),
            )
            .child(
                text(replaces_preview)
                    .font(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED)
                    .w_full()
                    .wrap(),
            );
        list = list.child(item);
    }

    col()
        .w_full()
        .h_full()
        .gap(12.0)
        .child(header)
        .child(filters)
        .child(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

fn view_agents_tab(s: &AppState) -> El {
    let header = col()
        .w_full()
        .gap(3.0)
        .child(
            text("Auto-Detected Coding Agents & Hooks")
                .font(theme::FONT_TITLE)
                .color(theme::TEXT),
        )
        .child(
            text("Hooks stream active chat turns over local IPC so megacook knows what you're discussing. All hooks fail open.")
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_SECONDARY)
                .w_full()
                .wrap(),
        );

    let mut list = col().w_full().gap(8.0);
    for agent in &s.agent_statuses {
        let id_install = agent.id.clone();
        let id_uninstall = agent.id.clone();
        let det_color = if agent.installed_on_system {
            theme::EMERALD
        } else {
            theme::TEXT_MUTED
        };
        let badge = |label: &str, ok: bool| {
            let c = if ok { theme::EMERALD } else { theme::TEXT_MUTED };
            el().px(7.0)
                .py(2.0)
                .radius(99.0)
                .fill(c.alpha(0.14))
                .child(text(label).font(theme::FONT_CAPTION).color(c))
        };

        let row_card = row()
            .key(format!("agent-{}", agent.id))
            .w_full()
            .padding(12.0)
            .gap(10.0)
            .center_y()
            .radius(9.0)
            .fill(theme::SURFACE)
            .border(1.0, theme::BORDER)
            .child(
                col()
                    .gap(2.0)
                    .child(
                        text(agent.label.clone())
                            .font(theme::FONT_LABEL)
                            .color(theme::TEXT),
                    )
                    .child(
                        text(if agent.installed_on_system {
                            "Detected on this machine"
                        } else {
                            "Not detected yet"
                        })
                        .font(theme::FONT_CAPTION)
                        .color(det_color),
                    ),
            )
            .child(spacer())
            .child(badge(
                if agent.hook_configured { "Hook ON" } else { "Hook OFF" },
                agent.hook_configured,
            ))
            .child(badge(
                if agent.skill_configured { "Skill ON" } else { "Skill OFF" },
                agent.skill_configured,
            ))
            .child(
                el().key(format!("install-{}", agent.id))
                    .px(10.0)
                    .py(5.0)
                    .radius(6.0)
                    .fill(theme::AMBER_SOFT)
                    .border(1.0, theme::AMBER.alpha(0.45))
                    .child(
                        text("Install")
                            .font(theme::FONT_CAPTION)
                            .color(theme::AMBER),
                    )
                    .on_press(move |s: &mut AppState| {
                        match crate::adapters::install_agent(&id_install, false, false) {
                            Ok(_) => {
                                s.agent_statuses = crate::adapters::detect_all_status(false);
                                s.status_toast = Some(format!("Installed megacook for {id_install}."));
                            }
                            Err(e) => s.status_toast = Some(e),
                        }
                    }),
            )
            .child(
                el().key(format!("uninstall-{}", agent.id))
                    .px(8.0)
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
                        let _ = crate::adapters::uninstall_agent(&id_uninstall, false, false);
                        s.agent_statuses = crate::adapters::detect_all_status(false);
                    }),
            );
        list = list.child(row_card);
    }

    col()
        .w_full()
        .h_full()
        .gap(12.0)
        .child(header)
        .child(list)
}

fn view_composer_tab(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let header = col()
        .w_full()
        .gap(3.0)
        .child(
            text("Live Prompt Composer & Terminal CLI Fallback")
                .font(theme::FONT_TITLE)
                .color(theme::TEXT),
        )
        .child(
            text("Prefills from clipboard/selection for terminal CLIs, shows live overlay suggestions, and applies replacements in one click.")
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_SECONDARY)
                .w_full()
                .wrap(),
        );

    let draft_box = col()
        .w_full()
        .padding(14.0)
        .gap(8.0)
        .radius(10.0)
        .fill(theme::SURFACE)
        .border(1.0, theme::BORDER)
        .child(
            text("CURRENT DRAFT")
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
        )
        .child(
            text(if s.draft.is_empty() {
                "(empty draft)".to_string()
            } else {
                s.draft.clone()
            })
            .font(theme::FONT_BODY)
            .color(theme::TEXT)
            .w_full()
            .wrap(),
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
                            s.status_toast = Some("Copied improved prompt to clipboard.".to_string());
                        }),
                ),
        );

    col()
        .w_full()
        .h_full()
        .gap(12.0)
        .child(header)
        .child(draft_box)
        .child(el().w_full().grow(1.0).child(view_overlay(s, cx)))
}
