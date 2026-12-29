//! Ghost suggestion surfaces for megacook v2:
//! 1. Inline Ghost Mode (01-ghost-inline.png): click-through transparent overlay with a subtle
//!    1.5pt underline beneath the matched vague phrase, faint ghost replacement text after the
//!    caret, and a compact Tab keycap.
//! 2. Fallback Ghost Strip + Action Menu (02-fallback-strip-and-menu.png): 36pt floating strip
//!    for terminals / hosts without character coordinates, plus the 248pt Raycast action menu.

use super::components::{hairline_h, hairline_v, inline_keycap, keycap, keycap_chord};
use super::{AppState, tokens};
use crate::analyzer::Suggestion;
use crate::platform::OverlayDisplayMode;
use rune::el::{col, el, row, text};
use rune::El;

/// Main entry point for the floating overlay surface (automatically chooses inline ghost
/// vs fallback strip based on character/caret bounds and user preference).
pub fn view_overlay(s: &AppState, _cx: &mut rune::Cx<AppState>) -> El {
    let Some(sug) = s.active_suggestion() else {
        return el().w_full().h_full().fill(tokens::TRANSPARENT);
    };

    match s.effective_overlay_mode() {
        OverlayDisplayMode::InlineGhost(_) => view_inline_ghost_overlay(s, &sug),
        OverlayDisplayMode::FallbackStrip => view_fallback_strip_overlay(s, &sug),
    }
}

/// 01-ghost-inline.png — Click-through transparent inline ghost overlay.
/// Renders the subtle 1.5pt underline under the vague phrase and faint ghost text + Tab keycap
/// immediately to the right of the caret.
pub fn view_inline_ghost_overlay(s: &AppState, sug: &Suggestion) -> El {
    let accept_label = s.effective_accept_keycap();

    let mut ghost_row = row()
        .key("inline-ghost-row")
        .gap(tokens::SPACE_6)
        .center_y()
        // Vague phrase underline indicator (subtle 1.5pt line aligned with the host phrase)
        .child(
            col()
                .gap(tokens::SPACE_2)
                .child(
                    text(&sug.vague_phrase)
                        .font(tokens::FONT_INLINE_GHOST)
                        .color(tokens::TEXT_PRIMARY),
                )
                .child(
                    el().w_full()
                        .h(tokens::UNDERLINE_THICKNESS)
                        .fill(tokens::UNDERLINE_VAGUE),
                ),
        )
        // Caret hair marker
        .child(
            el().w(tokens::GHOST_CARET_W)
                .h(tokens::GHOST_CARET_H)
                .fill(tokens::TEXT_PRIMARY),
        )
        // Faint Cotypist-style ghost replacement text
        .child(
            text(&sug.suggested_term)
                .font(tokens::FONT_INLINE_GHOST)
                .color(tokens::TEXT_GHOST),
        );

    if s.settings_store.settings.show_tab_keycap {
        ghost_row = ghost_row.child(inline_keycap(accept_label));
    }

    el().key("inline-ghost-root")
        .w_full()
        .h_full()
        .px(tokens::SPACE_12)
        .py(tokens::SPACE_8)
        .fill(tokens::TRANSPARENT)
        .center_y()
        .child(ghost_row)
}

/// 01-ghost-inline.png standalone headless scene (places the inline ghost overlay inside a
/// dark prompt frame so headless verification clearly inspects underline, ghost ink, and Tab keycap).
pub fn view_ghost_inline_scene(s: &AppState) -> El {
    let Some(sug) = s.active_suggestion() else {
        return el().w_full().h_full().fill(tokens::SURFACE_WINDOW);
    };
    let accept_label = s.effective_accept_keycap();

    let prefix = s
        .draft
        .get(..sug.start)
        .unwrap_or("Before refactoring checkout.ts,
audit it for ");

    let (line1, line2_prefix) = match prefix.rsplit_once('\n') {
        Some((before, after)) => (before, after.trim_end()),
        None => ("", prefix.trim_end()),
    };

    let mut prompt_line = row()
        .gap(tokens::SPACE_6)
        .center_y()
        .child(
            text(line2_prefix)
                .font(tokens::FONT_INLINE_GHOST)
                .color(tokens::TEXT_PRIMARY),
        )
        .child(
            col()
                .gap(tokens::SPACE_2)
                .child(
                    text(&sug.vague_phrase)
                        .font(tokens::FONT_INLINE_GHOST)
                        .color(tokens::TEXT_PRIMARY),
                )
                .child(
                    el().w_full()
                        .h(tokens::UNDERLINE_THICKNESS)
                        .fill(tokens::UNDERLINE_VAGUE),
                ),
        )
        .child(
            el().w(tokens::GHOST_CARET_W)
                .h(tokens::GHOST_CARET_H)
                .fill(tokens::TEXT_PRIMARY),
        )
        .child(
            text(&sug.suggested_term)
                .font(tokens::FONT_INLINE_GHOST)
                .color(tokens::TEXT_GHOST),
        );

    if s.settings_store.settings.show_tab_keycap {
        prompt_line = prompt_line.child(inline_keycap(accept_label));
    }

    el().key("ghost-inline-scene")
        .w_full()
        .h_full()
        .fill(tokens::SURFACE_WINDOW)
        .center()
        .padding(tokens::SPACE_24)
        .child(
            col()
                .w(tokens::STRIP_W)
                .padding(tokens::SPACE_16)
                .gap(tokens::SPACE_12)
                .radius(tokens::RADIUS_CARD)
                .fill(tokens::SURFACE_CARD)
                .border(tokens::BORDER_HAIRLINE, tokens::BORDER_WINDOW)
                .child(
                    text(line1)
                        .font(tokens::FONT_INLINE_GHOST)
                        .color(tokens::TEXT_PRIMARY),
                )
                .child(prompt_line)
                .child(
                    row()
                        .w_full()
                        .pt(tokens::SPACE_4)
                        .center_y()
                        .child(
                            text("Agent  checkout.ts")
                                .font(tokens::FONT_DESCRIPTION)
                                .color(tokens::TEXT_MUTED),
                        )
                        .child(el().grow(tokens::GROW_ONE))
                        .child(keycap("↑")),
                ),
        )
}

/// 02-fallback-strip-and-menu.png — Compact 36pt fallback ghost strip with optional floating
/// 248pt Raycast action menu anchored 8pt above the strip's right edge.
pub fn view_fallback_strip_overlay(s: &AppState, sug: &Suggestion) -> El {
    let mut stack = col()
        .key("fallback-strip-stack")
        .w_full()
        .gap(tokens::MENU_GAP)
        .items_end();

    if s.action_menu_open {
        stack = stack.child(view_action_menu(s, sug));
    }

    stack = stack.child(view_strip_bar(s, sug));

    el().key("fallback-strip-root")
        .w_full()
        .h_full()
        .padding(tokens::SPACE_12)
        .fill(tokens::TRANSPARENT)
        .justify_end()
        .child(stack)
}

/// Headless scene wrapper for 02-fallback-strip-and-menu.png.
pub fn view_fallback_strip_scene(s: &AppState) -> El {
    let Some(sug) = s.active_suggestion() else {
        return el().w_full().h_full().fill(tokens::SURFACE_WINDOW);
    };

    let mut stack = col()
        .w(tokens::STRIP_W)
        .gap(tokens::MENU_GAP)
        .items_end();

    if s.action_menu_open {
        stack = stack.child(view_action_menu(s, &sug));
    }
    stack = stack.child(view_strip_bar(s, &sug));

    el().key("fallback-strip-scene")
        .w_full()
        .h_full()
        .fill(tokens::SURFACE_WINDOW)
        .center()
        .padding(tokens::SPACE_24)
        .child(stack)
}

fn view_strip_bar(s: &AppState, sug: &Suggestion) -> El {
    let accept_accel = s.effective_accept_accelerator();
    let menu_accel = s.settings_store.settings.shortcuts.action_menu.clone();

    row()
        .key("fallback-strip-bar")
        .w_full()
        .h(tokens::STRIP_H)
        .px(tokens::SPACE_12)
        .gap(tokens::SPACE_10)
        .radius(tokens::RADIUS_STRIP)
        .fill(tokens::SURFACE_POPOVER)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_WINDOW)
        .shadow(tokens::SHADOW_POPOVER_Y, tokens::SHADOW_POPOVER_BLUR, tokens::SHADOW_COLOR)
        .center_y()
        // Left: old phrase -> new term
        .child(
            row()
                .grow(tokens::GROW_ONE)
                .min_w(tokens::ZERO)
                .gap(tokens::SPACE_8)
                .center_y()
                .child(
                    text(&sug.vague_phrase)
                        .font(tokens::FONT_SETTING_LABEL)
                        .color(tokens::TEXT_MUTED)
                        .truncate(),
                )
                .child(
                    text("→")
                        .font(tokens::FONT_SETTING_LABEL)
                        .color(tokens::TEXT_MUTED),
                )
                .child(
                    text(&sug.suggested_term)
                        .font(tokens::FONT_ROW_LABEL)
                        .color(tokens::TEXT_PRIMARY)
                        .truncate(),
                ),
        )
        // Right: Replace [Tab] | Actions [Ctrl][Alt][K]
        .child(
            row()
                .key("strip-replace-btn")
                .gap(tokens::SPACE_6)
                .px(tokens::SPACE_6)
                .py(tokens::SPACE_2)
                .radius(tokens::RADIUS_KEYCAP)
                .hover_fill(tokens::SURFACE_HOVER)
                .center_y()
                .child(
                    text("Replace")
                        .font(tokens::FONT_CATEGORY)
                        .color(tokens::TEXT_SECONDARY),
                )
                .child(keycap_chord(accept_accel))
                .on_press(|st: &mut AppState| {
                    st.accept_top();
                }),
        )
        .child(hairline_v(tokens::STRIP_DIVIDER_H))
        .child(
            row()
                .key("strip-actions-btn")
                .gap(tokens::SPACE_6)
                .px(tokens::SPACE_6)
                .py(tokens::SPACE_2)
                .radius(tokens::RADIUS_KEYCAP)
                .hover_fill(tokens::SURFACE_HOVER)
                .center_y()
                .child(
                    text("Actions")
                        .font(tokens::FONT_CATEGORY)
                        .color(tokens::TEXT_SECONDARY),
                )
                .child(keycap_chord(&menu_accel))
                .on_press(|st: &mut AppState| {
                    st.toggle_action_menu();
                }),
        )
}

fn view_action_menu(s: &AppState, sug: &Suggestion) -> El {
    let accept_accel = s.effective_accept_accelerator();
    let add_accel = s.settings_store.settings.shortcuts.add_to_vocab.clone();
    let dismiss_label = if s.settings_store.settings.shortcuts.escape_dismisses {
        "esc"
    } else {
        s.settings_store.settings.shortcuts.dismiss.as_str()
    };

    let mut menu = col()
        .key("fallback-action-menu")
        .w(tokens::MENU_W)
        .padding(tokens::SPACE_6)
        .gap(tokens::SPACE_2)
        .radius(tokens::RADIUS_CARD)
        .fill(tokens::SURFACE_POPOVER)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_WINDOW)
        .shadow(tokens::SHADOW_POPOVER_Y, tokens::SHADOW_POPOVER_BLUR, tokens::SHADOW_COLOR);

    if !sug.reason.trim().is_empty() {
        menu = menu
            .child(
                el().w_full()
                    .px(tokens::SPACE_8)
                    .py(tokens::SPACE_6)
                    .child(
                        text(&sug.reason)
                            .font(tokens::FONT_DESCRIPTION)
                            .color(tokens::TEXT_MUTED)
                            .w_full()
                            .wrap(),
                    ),
            )
            .child(hairline_h());
    }

    // Row 0: Replace
    menu = menu.child(
        action_menu_row(
            "menu-replace",
            "✓",
            "Replace",
            accept_accel,
            s.action_menu_selected == 0,
        )
        .on_press(|st: &mut AppState| {
            st.action_menu_open = false;
            st.accept_top();
        }),
    );

    // Row 1: Add to vocab (shown for novel AI-proposed terms)
    if sug.is_new_term {
        menu = menu.child(
            action_menu_row(
                "menu-add-vocab",
                "+",
                "Add to vocab",
                &add_accel,
                s.action_menu_selected == 1,
            )
            .on_press(|st: &mut AppState| {
                st.action_menu_open = false;
                st.add_top_to_vocab();
            }),
        );
    }

    // Last row: Dismiss
    let dismiss_idx = if sug.is_new_term { 2 } else { 1 };
    menu = menu.child(
        action_menu_row(
            "menu-dismiss",
            "×",
            "Dismiss",
            dismiss_label,
            s.action_menu_selected == dismiss_idx,
        )
        .on_press(|st: &mut AppState| {
            st.action_menu_open = false;
            st.dismiss_top();
        }),
    );

    menu
}

fn action_menu_row(
    key: &'static str,
    glyph: &str,
    label: &str,
    accel: &str,
    selected: bool,
) -> El {
    let bg = if selected {
        tokens::SURFACE_SELECTED
    } else {
        tokens::TRANSPARENT
    };
    let fg = if selected {
        tokens::TEXT_PRIMARY
    } else {
        tokens::TEXT_SECONDARY
    };

    row()
        .key(key)
        .w_full()
        .h(tokens::MENU_ROW_H)
        .px(tokens::SPACE_8)
        .gap(tokens::SPACE_8)
        .radius(tokens::RADIUS_MENU_ROW)
        .fill(bg)
        .hover_fill(tokens::SURFACE_SELECTED)
        .center_y()
        .child(
            el().w(tokens::MENU_ICON_W)
                .center()
                .child(text(glyph).font(tokens::FONT_SETTING_LABEL).color(fg)),
        )
        .child(
            text(label)
                .font(tokens::FONT_ROW_LABEL)
                .color(fg)
                .grow(tokens::GROW_ONE),
        )
        .child(keycap_chord(accel))
}
