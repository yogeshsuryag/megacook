//! 03-vocab-launcher.png — Raycast-style Vocabulary Launcher window.
//! 820 x 520pt, 18pt outer radius, 56pt search header, 348pt split list (38pt rows),
//! roomy right detail pane, and 50pt footer with floating action pill.

use super::components::{brand_mark, hairline_h, hairline_v, keycap, keycap_chord};
use super::{AppState, MainView, tokens};
use crate::vocab::Term;
use rune::el::{col, el, row, text, text_input};
use rune::El;

pub fn view_vocab_launcher(s: &AppState) -> El {
    let filtered = s.filtered_vocab_terms();
    let selected_idx = s
        .selected_vocab_index
        .min(filtered.len().saturating_sub(1));
    let selected_term = filtered.get(selected_idx).cloned();

    let mut shell = col()
        .key("vocab-launcher-root")
        .w_full()
        .h_full()
        .fill(tokens::SURFACE_LAUNCHER)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_WINDOW)
        .radius(tokens::RADIUS_WINDOW)
        // 1. Search header (56pt)
        .child(view_search_header(s))
        .child(hairline_h())
        // 2. Split body: 348pt left list + right detail pane
        .child(
            row()
                .w_full()
                .grow(tokens::GROW_ONE)
                .min_h(tokens::ZERO)
                .child(view_vocab_list(&filtered, selected_idx))
                .child(
                    el().w(tokens::BORDER_HAIRLINE)
                        .h_full()
                        .fill(tokens::BORDER_SUBTLE),
                )
                .child(view_detail_pane(s, selected_term.as_ref())),
        )
        .child(hairline_h())
        // 3. Bottom footer (50pt)
        .child(view_footer(s, selected_term.as_ref()));

    if s.vocab_actions_open {
        shell = shell.child(view_vocab_actions_bar(s, selected_term.as_ref()));
    }

    shell
}

fn view_search_header(s: &AppState) -> El {
    row()
        .key("vocab-search-header")
        .w_full()
        .h(tokens::LAUNCHER_SEARCH_H)
        .px(tokens::SPACE_20)
        .gap(tokens::SPACE_12)
        .center_y()
        .child(
            el().w(tokens::SETTINGS_NAV_ICON_SIZE)
                .h(tokens::SETTINGS_NAV_ICON_SIZE)
                .radius(tokens::RADIUS_KEYCAP)
                .fill(tokens::SURFACE_ICON_CHIP)
                .border(tokens::BORDER_HAIRLINE, tokens::BORDER_KEYCAP)
                .center()
                .child(
                    text(">_")
                        .font(tokens::FONT_KEYCAP_INLINE)
                        .color(tokens::TEXT_SECONDARY),
                ),
        )
        .child(
            el().grow(tokens::GROW_ONE)
                .min_w(tokens::ZERO)
                .child(
                    text_input(&s.search_edit, tokens::FONT_SEARCH_INPUT)
                        .key("vocab-search-input")
                        .label("Search vocabulary")
                        .single_line()
                        .w_full()
                        .color(tokens::TEXT_PRIMARY)
                        .placeholder("Search vocabulary...", tokens::TEXT_MUTED)
                        .on_edit(|st: &mut AppState| &mut st.search_edit),
                ),
        )
        .child(
            row()
                .key("vocab-new-term-btn")
                .gap(tokens::SPACE_8)
                .px(tokens::SPACE_8)
                .py(tokens::SPACE_4)
                .radius(tokens::RADIUS_ROW)
                .hover_fill(tokens::SURFACE_HOVER)
                .center_y()
                .child(
                    text("New Term")
                        .font(tokens::FONT_CATEGORY)
                        .color(tokens::TEXT_MUTED),
                )
                .child(keycap_chord("ctrl+n"))
                .on_press(|st: &mut AppState| {
                    st.open_new_vocab_form();
                }),
        )
}

fn view_vocab_list(terms: &[Term], selected_idx: usize) -> El {
    let mut items = col()
        .key("vocab-list-items")
        .w_full()
        .px(tokens::SPACE_8)
        .pb(tokens::SPACE_12)
        .gap(tokens::SPACE_2);

    if terms.is_empty() {
        items = items.child(
            el().w_full()
                .px(tokens::SPACE_12)
                .py(tokens::SPACE_16)
                .child(
                    text("No matching terms")
                        .font(tokens::FONT_CATEGORY)
                        .color(tokens::TEXT_MUTED),
                ),
        );
    } else {
        for (idx, term) in terms.iter().enumerate() {
            let is_selected = idx == selected_idx;
            let row_bg = if is_selected {
                tokens::SURFACE_SELECTED
            } else {
                tokens::TRANSPARENT
            };
            let title_color = if is_selected {
                tokens::TEXT_PRIMARY
            } else {
                tokens::TEXT_SECONDARY
            };

            items = items.child(
                row()
                    .key(format!("vocab-row-{}", term.id))
                    .w_full()
                    .h(tokens::LAUNCHER_ROW_H)
                    .px(tokens::SPACE_12)
                    .gap(tokens::SPACE_8)
                    .radius(tokens::RADIUS_ROW)
                    .fill(row_bg)
                    .hover_fill(tokens::SURFACE_HOVER)
                    .center_y()
                    .child(
                        text(&term.term)
                            .font(tokens::FONT_ROW_LABEL)
                            .color(title_color)
                            .grow(tokens::GROW_ONE)
                            .min_w(tokens::ZERO)
                            .truncate(),
                    )
                    .child(
                        text(term.category.label())
                            .font(tokens::FONT_CATEGORY)
                            .color(tokens::TEXT_MUTED),
                    )
                    .on_press(move |st: &mut AppState| {
                        st.selected_vocab_index = idx;
                        st.show_vocab_form = false;
                        st.vocab_actions_open = false;
                    }),
            );
        }
    }

    col()
        .key("vocab-list-pane")
        .w(tokens::LAUNCHER_LIST_W)
        .h_full()
        .child(
            el().w_full()
                .px(tokens::SPACE_16)
                .pt(tokens::SPACE_14)
                .pb(tokens::SPACE_8)
                .child(
                    text("Vocabulary")
                        .font(tokens::FONT_SECTION_LABEL)
                        .color(tokens::TEXT_MUTED),
                ),
        )
        .child(
            items
                .grow(tokens::GROW_ONE)
                .min_h(tokens::ZERO)
                .scroll(rune::ScrollSpec::default()),
        )
}

fn view_detail_pane(s: &AppState, term: Option<&Term>) -> El {
    if s.show_vocab_form {
        return view_vocab_form(s);
    }

    let Some(term) = term else {
        return el()
            .grow(tokens::GROW_ONE)
            .h_full()
            .center()
            .child(
                text("Select a term to inspect its meaning and examples.")
                    .font(tokens::FONT_CATEGORY)
                    .color(tokens::TEXT_MUTED),
            );
    };

    let source_label = if term.builtin {
        format!("{} · Poteto 43", term.category.label())
    } else {
        format!("{} · Personal", term.category.label())
    };

    let replaces_text = if term.replaces.is_empty() {
        "No automatic trigger phrases yet".to_string()
    } else {
        term.replaces.join(", ")
    };

    let mut content = col()
        .key("vocab-detail-pane")
        .grow(tokens::GROW_ONE)
        .min_w(tokens::ZERO)
        .h_full()
        .px(tokens::SPACE_28)
        .py(tokens::SPACE_24)
        .gap(tokens::SPACE_16)
        .child(
            col()
                .w_full()
                .gap(tokens::SPACE_4)
                .child(
                    text(&term.term)
                        .font(tokens::FONT_DETAIL_TITLE)
                        .color(tokens::TEXT_PRIMARY),
                )
                .child(
                    text(source_label)
                        .font(tokens::FONT_CATEGORY)
                        .color(tokens::TEXT_MUTED),
                ),
        )
        .child(
            text(&term.meaning)
                .font(tokens::FONT_BODY)
                .color(tokens::TEXT_SECONDARY)
                .w_full()
                .wrap(),
        )
        .child(hairline_h())
        .child(
            col()
                .w_full()
                .gap(tokens::SPACE_6)
                .child(
                    text("Replaces")
                        .font(tokens::FONT_SECTION_LABEL)
                        .color(tokens::TEXT_MUTED),
                )
                .child(
                    text(replaces_text)
                        .font(tokens::FONT_BODY)
                        .color(tokens::TEXT_SECONDARY)
                        .w_full()
                        .wrap(),
                ),
        );

    if !term.example_before.trim().is_empty() || !term.example_after.trim().is_empty() {
        let mut ex_col = col().w_full().gap(tokens::SPACE_6).child(
            text("Example")
                .font(tokens::FONT_SECTION_LABEL)
                .color(tokens::TEXT_MUTED),
        );
        if !term.example_before.trim().is_empty() {
            ex_col = ex_col.child(
                text(&term.example_before)
                    .font(tokens::FONT_BODY)
                    .color(tokens::TEXT_MUTED)
                    .w_full()
                    .wrap(),
            );
        }
        if !term.example_after.trim().is_empty() {
            ex_col = ex_col.child(
                text(&term.example_after)
                    .font(tokens::FONT_BODY)
                    .color(tokens::TEXT_PRIMARY)
                    .w_full()
                    .wrap(),
            );
        }
        content = content.child(hairline_h()).child(ex_col);
    }

    if let Some(ref toast) = s.status_toast {
        content = content.child(el().grow(tokens::GROW_ONE)).child(
            text(toast)
                .font(tokens::FONT_DESCRIPTION)
                .color(tokens::TEXT_MUTED),
        );
    }

    content
}

fn view_vocab_form(s: &AppState) -> El {
    let heading = if s.editing_term_id.is_some() {
        "Edit Term"
    } else {
        "New Term"
    };

    col()
        .key("vocab-form-pane")
        .grow(tokens::GROW_ONE)
        .min_w(tokens::ZERO)
        .h_full()
        .px(tokens::SPACE_28)
        .py(tokens::SPACE_24)
        .gap(tokens::SPACE_14)
        .child(
            text(heading)
                .font(tokens::FONT_DETAIL_TITLE)
                .color(tokens::TEXT_PRIMARY),
        )
        .child(
            col()
                .w_full()
                .gap(tokens::SPACE_6)
                .child(
                    text("Term")
                        .font(tokens::FONT_SECTION_LABEL)
                        .color(tokens::TEXT_MUTED),
                )
                .child(
                    el().w_full()
                        .px(tokens::SPACE_12)
                        .py(tokens::SPACE_8)
                        .radius(tokens::RADIUS_ROW)
                        .fill(tokens::SURFACE_INPUT)
                        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_SUBTLE)
                        .child(
                            text_input(&s.vocab_term_edit, tokens::FONT_BODY)
                                .key("vocab-form-term")
                                .label("Term")
                                .single_line()
                                .w_full()
                                .color(tokens::TEXT_PRIMARY)
                                .placeholder("e.g. idempotency", tokens::TEXT_MUTED)
                                .on_edit(|st: &mut AppState| &mut st.vocab_term_edit),
                        ),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(tokens::SPACE_6)
                .child(
                    text("Meaning")
                        .font(tokens::FONT_SECTION_LABEL)
                        .color(tokens::TEXT_MUTED),
                )
                .child(
                    el().w_full()
                        .px(tokens::SPACE_12)
                        .py(tokens::SPACE_8)
                        .radius(tokens::RADIUS_ROW)
                        .fill(tokens::SURFACE_INPUT)
                        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_SUBTLE)
                        .child(
                            text_input(&s.vocab_meaning_edit, tokens::FONT_BODY)
                                .key("vocab-form-meaning")
                                .label("Meaning")
                                .single_line()
                                .w_full()
                                .color(tokens::TEXT_PRIMARY)
                                .placeholder("What this term instructs the coding agent to do", tokens::TEXT_MUTED)
                                .on_edit(|st: &mut AppState| &mut st.vocab_meaning_edit),
                        ),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(tokens::SPACE_6)
                .child(
                    text("Replaces (comma-separated vague phrases)")
                        .font(tokens::FONT_SECTION_LABEL)
                        .color(tokens::TEXT_MUTED),
                )
                .child(
                    el().w_full()
                        .px(tokens::SPACE_12)
                        .py(tokens::SPACE_8)
                        .radius(tokens::RADIUS_ROW)
                        .fill(tokens::SURFACE_INPUT)
                        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_SUBTLE)
                        .child(
                            text_input(&s.vocab_replaces_edit, tokens::FONT_BODY)
                                .key("vocab-form-replaces")
                                .label("Replaces")
                                .single_line()
                                .w_full()
                                .color(tokens::TEXT_PRIMARY)
                                .placeholder("safe to run twice, don't duplicate on retry", tokens::TEXT_MUTED)
                                .on_edit(|st: &mut AppState| &mut st.vocab_replaces_edit),
                        ),
                ),
        )
        .child(
            row()
                .gap(tokens::SPACE_8)
                .pt(tokens::SPACE_8)
                .child(
                    el().key("vocab-form-save")
                        .px(tokens::SPACE_14)
                        .py(tokens::SPACE_8)
                        .radius(tokens::RADIUS_ROW)
                        .fill(tokens::SURFACE_SELECTED)
                        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_KEYCAP)
                        .hover_fill(tokens::SURFACE_ICON_CHIP_SELECTED)
                        .child(
                            text("Save Term")
                                .font(tokens::FONT_SETTING_LABEL)
                                .color(tokens::TEXT_PRIMARY),
                        )
                        .on_press(|st: &mut AppState| {
                            st.save_vocab_form();
                        }),
                )
                .child(
                    el().key("vocab-form-cancel")
                        .px(tokens::SPACE_14)
                        .py(tokens::SPACE_8)
                        .radius(tokens::RADIUS_ROW)
                        .fill(tokens::TRANSPARENT)
                        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_SUBTLE)
                        .hover_fill(tokens::SURFACE_HOVER)
                        .child(
                            text("Cancel")
                                .font(tokens::FONT_SETTING_LABEL)
                                .color(tokens::TEXT_SECONDARY),
                        )
                        .on_press(|st: &mut AppState| {
                            st.show_vocab_form = false;
                            st.editing_term_id = None;
                        }),
                ),
        )
}

fn view_footer(s: &AppState, selected: Option<&Term>) -> El {
    let menu_accel = s.settings_store.settings.shortcuts.action_menu.clone();
    let term_to_copy = selected.map(|t| t.term.clone()).unwrap_or_default();

    row()
        .key("vocab-footer")
        .w_full()
        .h(tokens::LAUNCHER_FOOTER_H)
        .px(tokens::SPACE_16)
        .center_y()
        // Left: brand mark + megacook + quiet Settings switch
        .child(
            row()
                .gap(tokens::SPACE_10)
                .center_y()
                .child(brand_mark())
                .child(
                    text("megacook")
                        .font(tokens::FONT_CATEGORY)
                        .color(tokens::TEXT_MUTED),
                )
                .child(
                    el().key("vocab-open-settings-btn")
                        .px(tokens::SPACE_8)
                        .py(tokens::SPACE_4)
                        .radius(tokens::RADIUS_KEYCAP)
                        .hover_fill(tokens::SURFACE_HOVER)
                        .child(
                            text("Settings")
                                .font(tokens::FONT_DESCRIPTION)
                                .color(tokens::TEXT_MUTED),
                        )
                        .on_press(|st: &mut AppState| {
                            st.open_main_view(MainView::Settings);
                        }),
                ),
        )
        .child(el().grow(tokens::GROW_ONE))
        // Right: floating action pill (34pt height, 999pt radius)
        .child(
            row()
                .key("vocab-action-pill")
                .h(tokens::PILL_H)
                .pl(tokens::SPACE_14)
                .pr(tokens::SPACE_10)
                .gap(tokens::SPACE_10)
                .radius(tokens::RADIUS_PILL)
                .fill(tokens::SURFACE_PILL)
                .border(tokens::BORDER_HAIRLINE, tokens::BORDER_KEYCAP)
                .center_y()
                .child(
                    row()
                        .key("vocab-copy-term-btn")
                        .gap(tokens::SPACE_8)
                        .center_y()
                        .child(
                            text("Copy Term")
                                .font(tokens::FONT_SETTING_LABEL)
                                .color(tokens::TEXT_PRIMARY),
                        )
                        .child(keycap("↵"))
                        .on_press(move |st: &mut AppState| {
                            if !term_to_copy.is_empty() {
                                st.copy_term_to_clipboard(&term_to_copy);
                            }
                        }),
                )
                .child(hairline_v(tokens::STRIP_DIVIDER_H))
                .child(
                    row()
                        .key("vocab-actions-btn")
                        .gap(tokens::SPACE_6)
                        .center_y()
                        .child(
                            text("Actions")
                                .font(tokens::FONT_CATEGORY)
                                .color(tokens::TEXT_SECONDARY),
                        )
                        .child(keycap_chord(&menu_accel))
                        .on_press(|st: &mut AppState| {
                            st.vocab_actions_open = !st.vocab_actions_open;
                        }),
                ),
        )
}

fn view_vocab_actions_bar(s: &AppState, selected: Option<&Term>) -> El {
    let edit_term = selected.cloned();
    let delete_id = selected.filter(|t| !t.builtin).map(|t| t.id.clone());
    let _ = s;

    let mut bar = row()
        .key("vocab-actions-popover")
        .w_full()
        .px(tokens::SPACE_16)
        .py(tokens::SPACE_8)
        .gap(tokens::SPACE_8)
        .fill(tokens::SURFACE_POPOVER)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_SUBTLE)
        .center_y()
        .child(el().grow(tokens::GROW_ONE))
        .child(
            el().key("vocab-act-new")
                .px(tokens::SPACE_10)
                .py(tokens::SPACE_4)
                .radius(tokens::RADIUS_KEYCAP)
                .fill(tokens::SURFACE_KEYCAP)
                .hover_fill(tokens::SURFACE_SELECTED)
                .child(
                    text("New Term")
                        .font(tokens::FONT_DESCRIPTION)
                        .color(tokens::TEXT_PRIMARY),
                )
                .on_press(|st: &mut AppState| {
                    st.vocab_actions_open = false;
                    st.open_new_vocab_form();
                }),
        );

    if let Some(term) = edit_term {
        bar = bar.child(
            el().key("vocab-act-edit")
                .px(tokens::SPACE_10)
                .py(tokens::SPACE_4)
                .radius(tokens::RADIUS_KEYCAP)
                .fill(tokens::SURFACE_KEYCAP)
                .hover_fill(tokens::SURFACE_SELECTED)
                .child(
                    text("Edit Term")
                        .font(tokens::FONT_DESCRIPTION)
                        .color(tokens::TEXT_PRIMARY),
                )
                .on_press(move |st: &mut AppState| {
                    st.vocab_actions_open = false;
                    st.open_edit_vocab_form(&term);
                }),
        );
    }

    if let Some(id) = delete_id {
        bar = bar.child(
            el().key("vocab-act-delete")
                .px(tokens::SPACE_10)
                .py(tokens::SPACE_4)
                .radius(tokens::RADIUS_KEYCAP)
                .fill(tokens::SURFACE_KEYCAP)
                .hover_fill(tokens::SURFACE_SELECTED)
                .child(
                    text("Delete Custom Term")
                        .font(tokens::FONT_DESCRIPTION)
                        .color(tokens::TEXT_SECONDARY),
                )
                .on_press(move |st: &mut AppState| {
                    st.vocab_actions_open = false;
                    st.delete_vocab_term(&id);
                }),
        );
    }

    bar.child(
        el().key("vocab-act-settings")
            .px(tokens::SPACE_10)
            .py(tokens::SPACE_4)
            .radius(tokens::RADIUS_KEYCAP)
            .fill(tokens::SURFACE_KEYCAP)
            .hover_fill(tokens::SURFACE_SELECTED)
            .child(
                text("Open Settings")
                    .font(tokens::FONT_DESCRIPTION)
                    .color(tokens::TEXT_SECONDARY),
            )
            .on_press(|st: &mut AppState| {
                st.vocab_actions_open = false;
                st.open_main_view(MainView::Settings);
            }),
    )
}
