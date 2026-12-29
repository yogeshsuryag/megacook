//! Grammarly-style non-focus-stealing floating suggestion overlay.
//! Renders the active agent + chat context pill, score badge, and up to 3 actionable
//! suggestions with one-keystroke Accept (Tab/Enter), Dismiss (Esc), and + Add to Vocab (A).

use crate::analyzer::{Suggestion, SuggestionSource};
use crate::ui::theme;
use crate::ui::AppState;
use rune::{Cx, El, col, el, row, spacer, text};

pub fn view_overlay(s: &AppState, _: &mut Cx<AppState>) -> El {
    let status_dot_color = if s.privacy.observing {
        theme::EMERALD
    } else {
        theme::TEXT_MUTED
    };
    let status_label = if !s.privacy.observing {
        "Paused".to_string()
    } else if let Some(ref agent) = s.active_agent {
        format!("Observing · {agent}")
    } else {
        "Observing · waiting for agent".to_string()
    };

    let score_color = match s.analysis.score {
        90..=100 => theme::EMERALD,
        70..=89 => theme::AMBER,
        _ => theme::CORAL,
    };

    // Header row
    let header = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            el().size(8.0, 8.0)
                .radius(4.0)
                .fill(status_dot_color),
        )
        .child(
            text("megacook")
                .font(theme::FONT_LABEL)
                .color(theme::AMBER),
        )
        .child(
            text(status_label)
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_SECONDARY),
        )
        .child(spacer())
        .child(
            el().px(8.0)
                .py(3.0)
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
            el().key("overlay-pause-btn")
                .px(8.0)
                .py(3.0)
                .radius(6.0)
                .fill(theme::SURFACE_RAISED)
                .border(1.0, theme::BORDER)
                .child(
                    text(if s.privacy.observing { "Pause" } else { "Resume" })
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_SECONDARY),
                )
                .on_press(|s: &mut AppState| {
                    s.privacy.observing = !s.privacy.observing;
                }),
        );

    // Active chat context strip
    let ctx_text = s
        .active_context
        .as_ref()
        .and_then(|c| c.short_topic())
        .map(|topic| format!("Chat context: {topic}"))
        .unwrap_or_else(|| "Chat context: listening to local sessions & hooks".to_string());

    let ctx_strip = row()
        .w_full()
        .px(10.0)
        .py(5.0)
        .radius(6.0)
        .fill(theme::SURFACE)
        .border(1.0, theme::BORDER)
        .gap(6.0)
        .center_y()
        .child(
            text("CTX")
                .font(theme::FONT_CAPTION)
                .color(theme::SKY),
        )
        .child(
            text(ctx_text)
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_SECONDARY)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );

    // Suggestions list
    let mut cards = col().w_full().gap(8.0);
    if !s.privacy.observing {
        cards = cards.child(
            el().w_full()
                .padding(14.0)
                .radius(10.0)
                .fill(theme::SURFACE)
                .border(1.0, theme::BORDER)
                .child(
                    text("Observation is paused. No inputs are being read.")
                        .font(theme::FONT_BODY)
                        .color(theme::TEXT_SECONDARY),
                ),
        );
    } else if s.visible_suggestions().is_empty() {
        cards = cards.child(
            el().w_full()
                .padding(14.0)
                .radius(10.0)
                .fill(theme::SURFACE)
                .border(1.0, theme::BORDER)
                .child(
                    text("Prompt looks sharp — no vague phrases detected.")
                        .font(theme::FONT_BODY)
                        .color(theme::EMERALD),
                ),
        );
    } else {
        for (idx, sug) in s.visible_suggestions().into_iter().take(3).enumerate() {
            let selected = idx == s.selected_suggestion;
            cards = cards.child(suggestion_card(sug, idx, selected));
        }
    }

    // Status toast if present
    let footer_left = if let Some(ref toast) = s.status_toast {
        text(toast.clone())
            .font(theme::FONT_CAPTION)
            .color(theme::EMERALD)
    } else {
        text("Tab Accept in place  ·  Esc Dismiss  ·  A Add novel term")
            .font(theme::FONT_CAPTION)
            .color(theme::TEXT_MUTED)
    };

    let footer = row()
        .w_full()
        .center_y()
        .child(footer_left)
        .child(spacer())
        .child(
            text(format!("{} terms", s.vocab.terms().len()))
                .font(theme::FONT_CAPTION)
                .color(theme::TEXT_MUTED),
        );

    col()
        .w_full()
        .h_full()
        .padding(14.0)
        .gap(10.0)
        .radius(14.0)
        .fill(theme::OVERLAY_BG)
        .border(1.0, theme::BORDER_STRONG)
        .child(header)
        .child(ctx_strip)
        .child(cards)
        .child(spacer())
        .child(footer)
}

fn suggestion_card(sug: Suggestion, idx: usize, selected: bool) -> El {
    let sug_id_accept = sug.id.clone();
    let sug_id_dismiss = sug.id.clone();
    let sug_for_add = sug.clone();

    let border_col = if selected {
        theme::AMBER.alpha(0.65)
    } else {
        theme::BORDER
    };

    let mut top_row = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            el().px(7.0)
                .py(2.0)
                .radius(5.0)
                .fill(theme::CORAL_SOFT)
                .child(
                    text(sug.vague_phrase.clone())
                        .font(theme::FONT_CAPTION)
                        .color(theme::CORAL),
                ),
        )
        .child(
            text("→")
                .font(theme::FONT_LABEL)
                .color(theme::TEXT_MUTED),
        )
        .child(
            el().px(8.0)
                .py(2.0)
                .radius(5.0)
                .fill(theme::AMBER_SOFT)
                .child(
                    text(sug.suggested_term.clone())
                        .font(theme::FONT_LABEL)
                        .color(theme::AMBER),
                ),
        );

    if sug.is_new_term {
        top_row = top_row.child(
            el().px(6.0)
                .py(2.0)
                .radius(99.0)
                .fill(theme::SKY_SOFT)
                .child(
                    text("NEW AI TERM")
                        .font(theme::FONT_CAPTION)
                        .color(theme::SKY),
                ),
        );
    } else if sug.source == SuggestionSource::Ai {
        top_row = top_row.child(
            el().px(6.0)
                .py(2.0)
                .radius(99.0)
                .fill(theme::SURFACE_RAISED)
                .child(
                    text("AI")
                        .font(theme::FONT_CAPTION)
                        .color(theme::TEXT_SECONDARY),
                ),
        );
    }

    let mut actions = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            el().key(format!("accept-{idx}"))
                .px(10.0)
                .py(4.0)
                .radius(6.0)
                .fill(theme::EMERALD_SOFT)
                .border(1.0, theme::EMERALD.alpha(0.45))
                .child(
                    text(if selected { "Accept (Tab)" } else { "Accept" })
                        .font(theme::FONT_CAPTION)
                        .color(theme::EMERALD),
                )
                .on_press(move |s: &mut AppState| {
                    s.accept_suggestion(&sug_id_accept);
                }),
        )
        .child(
            el().key(format!("dismiss-{idx}"))
                .px(8.0)
                .py(4.0)
                .radius(6.0)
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
            el().key(format!("add-vocab-{idx}"))
                .px(9.0)
                .py(4.0)
                .radius(6.0)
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
        .key(format!("card-{idx}"))
        .w_full()
        .padding(10.0)
        .gap(6.0)
        .radius(10.0)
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
