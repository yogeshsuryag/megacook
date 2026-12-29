//! Compact, unobtrusive Grammarly-style non-focus-stealing floating suggestion overlay.
//! Renders the active agent + chat context strip, score badge, AI toggle, and up to 3 actionable
//! suggestions with safe modifier shortcuts (Ctrl/Cmd+Alt+Enter) and + Add to vocab.

use crate::analyzer::{Suggestion, SuggestionSource};
use crate::ui::{AppState, shortcut_label, theme};
use rune::{Cx, El, col, el, row, spacer, text};

pub fn view_overlay(s: &AppState, cx: &mut Cx<AppState>) -> El {
    view_overlay_inner(s, cx, false)
}

pub fn view_overlay_embedded(s: &AppState, cx: &mut Cx<AppState>) -> El {
    view_overlay_inner(s, cx, true)
}

fn view_overlay_inner(s: &AppState, _: &mut Cx<AppState>, from_composer: bool) -> El {
    let status_dot_color = if s.privacy.observing {
        theme::EMERALD
    } else {
        theme::TEXT_MUTED
    };
    let status_label = if !s.privacy.observing {
        "Paused".to_string()
    } else if let Some(ref agent) = s.active_agent {
        agent.clone()
    } else {
        "Listening".to_string()
    };

    let score_color = match s.analysis.score {
        90..=100 => theme::EMERALD,
        70..=89 => theme::AMBER,
        _ => theme::CORAL,
    };

    let mut header = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(el().size(7.0, 7.0).radius(4.0).fill(status_dot_color))
        .child(text("megacook").font(theme::FONT_LABEL).color(theme::AMBER))
        .child(
            text(status_label)
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_SECONDARY),
        );

    if s.ai_loading {
        header = header.child(
            text("· AI...")
                .font(theme::FONT_CAPTION)
                .color(theme::SKY),
        );
    }

    header = header
        .child(spacer())
        .child(
            el().px(7.0)
                .py(2.0)
                .radius(99.0)
                .fill(score_color.alpha(0.15))
                .border(1.0, score_color.alpha(0.35))
                .child(
                    text(format!("{} · {}", s.analysis.score, s.analysis.grade))
                        .font(theme::FONT_CAPTION)
                        .color(score_color),
                ),
        )
        .child(
            el().key(if from_composer {
                "composer-ai-toggle"
            } else {
                "overlay-ai-toggle"
            })
            .px(7.0)
            .py(2.0)
            .radius(5.0)
            .fill(if s.ai_enabled {
                theme::SKY_SOFT
            } else {
                theme::SURFACE_RAISED
            })
            .border(
                1.0,
                if s.ai_enabled {
                    theme::SKY.alpha(0.4)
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
        );

    if !from_composer {
        header = header.child(
            el().key("overlay-pause-btn")
                .px(7.0)
                .py(2.0)
                .radius(5.0)
                .fill(theme::SURFACE_RAISED)
                .border(1.0, theme::BORDER)
                .child(
                    text(if s.privacy.observing { "Pause" } else { "Resume" })
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_SECONDARY),
                )
                .on_press(|s: &mut AppState| {
                    s.toggle_observing();
                }),
        );
    }

    let ctx_strip = s
        .active_context
        .as_ref()
        .and_then(|c| c.short_topic())
        .map(|topic| {
            row()
                .w_full()
                .px(8.0)
                .py(4.0)
                .radius(6.0)
                .fill(theme::SURFACE)
                .border(1.0, theme::BORDER)
                .gap(6.0)
                .center_y()
                .child(text("CTX").font(theme::FONT_CAPTION).color(theme::SKY))
                .child(
                    text(topic)
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_SECONDARY)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
        });

    let visible = s.visible_suggestions();
    let mut cards = col().w_full().gap(6.0);
    if !s.privacy.observing && !from_composer {
        cards = cards.child(
            el().w_full()
                .padding(10.0)
                .radius(8.0)
                .fill(theme::SURFACE)
                .border(1.0, theme::BORDER)
                .child(
                    text("Observation is paused.")
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_SECONDARY),
                ),
        );
    } else if visible.is_empty() {
        cards = cards.child(
            el().w_full()
                .padding(10.0)
                .radius(8.0)
                .fill(theme::SURFACE)
                .border(1.0, theme::BORDER)
                .child(
                    text(if s.draft.trim().is_empty() {
                        "Type a prompt to see precision suggestions."
                    } else {
                        "Prompt looks sharp — no vague phrases detected."
                    })
                    .font(theme::FONT_CAPTION)
                    .color(if s.draft.trim().is_empty() {
                        theme::TEXT_SECONDARY
                    } else {
                        theme::EMERALD
                    }),
                ),
        );
    } else {
        for (idx, sug) in visible.into_iter().take(3).enumerate() {
            cards = cards.child(suggestion_card(
                sug,
                idx,
                idx == s.selected_suggestion,
                from_composer,
            ));
        }
    }

    let mut root = col()
        .key(if from_composer {
            "composer-overlay-panel"
        } else {
            "megacook-overlay-root"
        })
        .w_full()
        .h_full()
        .padding(10.0)
        .gap(8.0)
        .radius(12.0)
        .fill(theme::OVERLAY_BG)
        .border(1.0, theme::BORDER_STRONG)
        .child(header);

    if let Some(strip) = ctx_strip {
        root = root.child(strip);
    }

    root = root.child(cards);

    if let Some(ref toast) = s.status_toast {
        root = root.child(
            text(toast.clone())
                .font(theme::FONT_CAPTION)
                .color(theme::EMERALD),
        );
    }

    let footer_hint = if from_composer {
        "Click Accept to rewrite the Composer draft."
    } else {
        "Accept applies only if the same input field is still active."
    };

    root.child(
        row()
            .w_full()
            .center_y()
            .child(
                text(if from_composer {
                    footer_hint.to_string()
                } else {
                    format!(
                        "{} Accept · {} Dismiss · {} +Vocab",
                        shortcut_label("accept"),
                        shortcut_label("dismiss"),
                        shortcut_label("add")
                    )
                })
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
            ),
    )
}

fn suggestion_card(sug: Suggestion, idx: usize, selected: bool, from_composer: bool) -> El {
    let sug_id_accept = sug.id.clone();
    let sug_id_dismiss = sug.id.clone();
    let sug_for_add = sug.clone();

    let border_col = if selected {
        theme::AMBER.alpha(0.5)
    } else {
        theme::BORDER
    };

    let source_badge = match sug.source {
        SuggestionSource::Offline => ("Vocab", theme::AMBER, theme::AMBER_SOFT),
        SuggestionSource::Ai => ("AI", theme::SKY, theme::SKY_SOFT),
    };

    // Clean phrase pills — no literal backticks!
    let top_row = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            el().px(6.0)
                .py(2.0)
                .radius(4.0)
                .fill(theme::CORAL.alpha(0.12))
                .child(
                    text(sug.vague_phrase.clone())
                        .font(theme::FONT_CAPTION)
                        .color(theme::CORAL),
                ),
        )
        .child(
            text("→")
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
        )
        .child(
            el().px(6.0)
                .py(2.0)
                .radius(4.0)
                .fill(theme::AMBER_SOFT)
                .child(
                    text(sug.suggested_term.clone())
                        .font(theme::FONT_LABEL)
                        .color(theme::AMBER),
                ),
        )
        .child(spacer())
        .child(
            el().px(6.0)
                .py(2.0)
                .radius(4.0)
                .fill(source_badge.2)
                .child(
                    text(source_badge.0)
                        .font(theme::FONT_CAPTION)
                        .color(source_badge.1),
                ),
        );

    let key_prefix = if from_composer { "comp" } else { "ovl" };
    let mut actions = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            el().key(format!("{key_prefix}-accept-{idx}"))
                .px(9.0)
                .py(3.0)
                .radius(5.0)
                .fill(theme::EMERALD_SOFT)
                .border(1.0, theme::EMERALD.alpha(0.45))
                .child(
                    text("Accept")
                        .font(theme::FONT_CAPTION)
                        .color(theme::EMERALD),
                )
                .on_press(move |s: &mut AppState| {
                    s.accept_suggestion_from(&sug_id_accept, from_composer);
                }),
        )
        .child(
            el().key(format!("{key_prefix}-dismiss-{idx}"))
                .px(7.0)
                .py(3.0)
                .radius(5.0)
                .fill(theme::SURFACE_RAISED)
                .border(1.0, theme::BORDER)
                .child(
                    text("Dismiss")
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_SECONDARY),
                )
                .on_press(move |s: &mut AppState| {
                    s.dismiss_suggestion(&sug_id_dismiss);
                }),
        );

    if sug.is_new_term {
        actions = actions.child(
            el().key(format!("{key_prefix}-add-vocab-{idx}"))
                .px(8.0)
                .py(3.0)
                .radius(5.0)
                .fill(theme::SKY_SOFT)
                .border(1.0, theme::SKY.alpha(0.45))
                .child(
                    text("+ Add to vocab")
                        .font(theme::FONT_CAPTION)
                        .color(theme::SKY),
                )
                .on_press(move |s: &mut AppState| {
                    s.add_suggested_term_to_vocab(&sug_for_add);
                }),
        );
    }

    col()
        .key(format!("{key_prefix}-card-{idx}"))
        .w_full()
        .padding(8.0)
        .gap(5.0)
        .radius(8.0)
        .fill(theme::SURFACE)
        .border(1.0, border_col)
        .child(top_row)
        .child(
            text(sug.reason)
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_SECONDARY)
                .w_full()
                .wrap(),
        )
        .child(actions)
}
