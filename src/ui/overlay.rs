//! Ghost suggestion surfaces for megacook v2:
//! 1. Inline Ghost Mode (01-ghost-inline.png): click-through transparent overlay that draws ONLY
//!    an optional 1.5pt underline (when real OS range bounds exist), faint ghost replacement text
//!    sized from the caret height, and a compact accept keycap starting at the caret's right edge.
//!    When the action menu is opened in inline mode, the 248pt Raycast menu appears above the
//!    caret line with regional hit-testing so the menu is clickable while the ghost line stays
//!    click-through.
//! 2. Fallback Ghost Strip + Action Menu (02-fallback-strip-and-menu.png): 36pt floating strip
//!    anchored STRIP_GAP above the prompt for terminals / hosts without usable caret bounds,
//!    plus the 248pt Raycast action menu opening above the strip.

use super::components::{hairline_h, hairline_v, inline_keycap, keycap, keycap_chord};
use super::overlay_geometry::{
    InlineOverlayLayout, compute_fallback_strip_rect, compute_inline_ghost_layout,
};
use super::{AppState, tokens};
use crate::analyzer::Suggestion;
use crate::platform::{OverlayDisplayMode, ScreenRect};
use rune::el::{col, el, row, text};
use rune::{AppHandle, El};

/// Snapshot pushed from AppState into the native Rune OverlaySpec<LiveOverlayState> surface.
#[derive(Clone)]
pub struct LiveOverlayState {
    pub suggestion: Option<Suggestion>,
    pub mode: OverlayDisplayMode,
    pub inline_layout: Option<InlineOverlayLayout>,
    pub action_menu_open: bool,
    pub action_menu_selected: usize,
    pub show_tab_keycap: bool,
    pub accept_keycap: String,
    pub accept_accelerator: String,
    pub action_menu_accelerator: String,
    pub add_to_vocab_accelerator: String,
    pub dismiss_accelerator: String,
    pub app_handle: Option<AppHandle<AppState>>,
}

impl LiveOverlayState {
    pub fn empty(app_handle: Option<AppHandle<AppState>>) -> Self {
        Self {
            suggestion: None,
            mode: OverlayDisplayMode::FallbackStrip,
            inline_layout: None,
            action_menu_open: false,
            action_menu_selected: 0,
            show_tab_keycap: true,
            accept_keycap: "Tab".to_string(),
            accept_accelerator: "tab".to_string(),
            action_menu_accelerator: "ctrl+alt+k".to_string(),
            add_to_vocab_accelerator: "ctrl+alt+a".to_string(),
            dismiss_accelerator: "ctrl+alt+backspace".to_string(),
            app_handle,
        }
    }

    pub fn from_app_state(
        s: &AppState,
        inline_layout: Option<InlineOverlayLayout>,
        app_handle: Option<AppHandle<AppState>>,
    ) -> Self {
        Self {
            suggestion: s.active_suggestion(),
            mode: s.effective_overlay_mode(),
            inline_layout,
            action_menu_open: s.action_menu_open,
            action_menu_selected: s.action_menu_selected,
            show_tab_keycap: s.settings_store.settings.show_tab_keycap,
            accept_keycap: s.effective_accept_keycap().to_string(),
            accept_accelerator: s.effective_accept_accelerator().to_string(),
            action_menu_accelerator: s.settings_store.settings.shortcuts.action_menu.clone(),
            add_to_vocab_accelerator: s.settings_store.settings.shortcuts.add_to_vocab.clone(),
            dismiss_accelerator: s.effective_dismiss_accelerator().to_string(),
            app_handle,
        }
    }
}

/// View function for the native Rune OverlaySpec<LiveOverlayState> surface (layer-shell on
/// Wayland, override-redirect on X11, NSPanel on macOS, WS_EX_NOACTIVATE on Windows).
pub fn view_live_overlay(ov: &LiveOverlayState, _cx: &mut rune::Cx<LiveOverlayState>) -> El {
    let Some(ref sug) = ov.suggestion else {
        return el().w_full().h_full().fill(tokens::TRANSPARENT);
    };

    match ov.mode {
        OverlayDisplayMode::InlineGhost(ref caret) => {
            let layout = ov.inline_layout.clone().unwrap_or_else(|| {
                let rows = if sug.is_new_term { 3 } else { 2 };
                compute_inline_ghost_layout(caret, None, ov.action_menu_open, rows, 1920.0, 1080.0)
            });
            let menu = ov.action_menu_open.then(|| {
                view_action_menu_generic(
                    sug,
                    &ov.accept_accelerator,
                    &ov.add_to_vocab_accelerator,
                    &ov.dismiss_accelerator,
                    ov.action_menu_selected,
                    |st: &mut LiveOverlayState| {
                        if let Some(ref ah) = st.app_handle {
                            ah.update(|a, _tx| {
                                a.action_menu_open = false;
                                a.accept_top();
                            });
                        }
                    },
                    |st: &mut LiveOverlayState| {
                        if let Some(ref ah) = st.app_handle {
                            ah.update(|a, _tx| {
                                a.action_menu_open = false;
                                a.add_top_to_vocab();
                            });
                        }
                    },
                    |st: &mut LiveOverlayState| {
                        if let Some(ref ah) = st.app_handle {
                            ah.update(|a, _tx| {
                                a.action_menu_open = false;
                                a.dismiss_top();
                            });
                        }
                    },
                )
            });
            render_inline_ghost(sug, &layout, &ov.accept_keycap, ov.show_tab_keycap, menu)
        }
        OverlayDisplayMode::FallbackStrip => {
            let menu = ov.action_menu_open.then(|| {
                view_action_menu_generic(
                    sug,
                    &ov.accept_accelerator,
                    &ov.add_to_vocab_accelerator,
                    &ov.dismiss_accelerator,
                    ov.action_menu_selected,
                    |st: &mut LiveOverlayState| {
                        if let Some(ref ah) = st.app_handle {
                            ah.update(|a, _tx| {
                                a.action_menu_open = false;
                                a.accept_top();
                            });
                        }
                    },
                    |st: &mut LiveOverlayState| {
                        if let Some(ref ah) = st.app_handle {
                            ah.update(|a, _tx| {
                                a.action_menu_open = false;
                                a.add_top_to_vocab();
                            });
                        }
                    },
                    |st: &mut LiveOverlayState| {
                        if let Some(ref ah) = st.app_handle {
                            ah.update(|a, _tx| {
                                a.action_menu_open = false;
                                a.dismiss_top();
                            });
                        }
                    },
                )
            });
            let strip = view_strip_bar_generic(
                sug,
                &ov.accept_accelerator,
                &ov.action_menu_accelerator,
                |st: &mut LiveOverlayState| {
                    if let Some(ref ah) = st.app_handle {
                        ah.update(|a, _tx| a.accept_top());
                    }
                },
                |st: &mut LiveOverlayState| {
                    if let Some(ref ah) = st.app_handle {
                        ah.update(|a, _tx| a.toggle_action_menu());
                    }
                },
            );
            wrap_fallback_strip(strip, menu)
        }
    }
}

/// Main entry point for AppState-driven overlay rendering (used by overlay-only mode, tests,
/// and composited headless screenshots).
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
/// Draws ONLY:
/// - An optional 1.5pt underline when real phrase range bounds exist
/// - Faint ghost replacement text sized from the caret height + optional accept keycap,
///   starting at the caret's right edge and aligned to the caret line
/// - Optional Raycast action menu above the caret line when action_menu_open is true.
pub fn view_inline_ghost_overlay(s: &AppState, sug: &Suggestion) -> El {
    let layout = s.cached_inline_layout.clone().unwrap_or_else(|| {
        let caret = match s.effective_overlay_mode() {
            OverlayDisplayMode::InlineGhost(r) => r,
            OverlayDisplayMode::FallbackStrip => ScreenRect {
                x: 0.0,
                y: 0.0,
                width: tokens::GHOST_CARET_W,
                height: tokens::GHOST_CARET_H,
            },
        };
        let rows = if sug.is_new_term { 3 } else { 2 };
        compute_inline_ghost_layout(
            &caret,
            s.last_phrase_bounds.as_ref(),
            s.action_menu_open,
            rows,
            1920.0,
            1080.0,
        )
    });

    let menu = s.action_menu_open.then(|| view_action_menu_app(s, sug));
    render_inline_ghost(
        sug,
        &layout,
        s.effective_accept_keycap(),
        s.settings_store.settings.show_tab_keycap,
        menu,
    )
}

fn render_inline_ghost(
    sug: &Suggestion,
    layout: &InlineOverlayLayout,
    accept_label: &str,
    show_keycap: bool,
    menu: Option<El>,
) -> El {
    let ghost_font = tokens::font_inline_ghost_for_caret(layout.caret_height);
    let line_h = layout.caret_height.max(tokens::KEYCAP_INLINE_H);
    let (gx, gy) = layout.ghost_origin_local;

    let mut ghost_row = row()
        .key("inline-ghost-row")
        .absolute(gx, gy)
        .h(line_h)
        .gap(tokens::SPACE_6)
        .center_y()
        .child(
            text(&sug.suggested_term)
                .font(ghost_font)
                .color(tokens::TEXT_GHOST),
        );

    if show_keycap {
        ghost_row = ghost_row.child(inline_keycap(accept_label));
    }

    let mut root = el()
        .key("inline-ghost-root")
        .w_full()
        .h_full()
        .fill(tokens::TRANSPARENT);

    if let Some(ref ul) = layout.underline_local {
        let ul_w = ul.width;
        let ul_h = ul.height;
        root = root.child(
            el().key("inline-ghost-underline")
                .absolute(ul.x, ul.y)
                .w(ul_w)
                .h(ul_h)
                .fill(tokens::UNDERLINE_VAGUE),
        );
    }

    root = root.child(ghost_row);

    if let (Some(menu_el), Some((mx, my))) = (menu, layout.menu_origin_local) {
        root = root.child(el().key("inline-ghost-menu-wrap").absolute(mx, my).child(menu_el));
    }

    root
}

/// 02-fallback-strip-and-menu.png — Compact 36pt fallback ghost strip with optional floating
/// 248pt Raycast action menu anchored 8pt above the strip's right edge.
pub fn view_fallback_strip_overlay(s: &AppState, sug: &Suggestion) -> El {
    let menu = s.action_menu_open.then(|| view_action_menu_app(s, sug));
    let strip = view_strip_bar_generic(
        sug,
        s.effective_accept_accelerator(),
        &s.settings_store.settings.shortcuts.action_menu,
        |st: &mut AppState| st.accept_top(),
        |st: &mut AppState| st.toggle_action_menu(),
    );
    wrap_fallback_strip(strip, menu)
}

fn wrap_fallback_strip(strip: El, menu: Option<El>) -> El {
    let mut stack = col()
        .key("fallback-strip-stack")
        .w_full()
        .gap(tokens::MENU_GAP)
        .items_end();

    if let Some(m) = menu {
        stack = stack.child(m);
    }
    stack = stack.child(strip);

    el().key("fallback-strip-root")
        .w_full()
        .h_full()
        .padding(tokens::STRIP_WIN_PAD)
        .fill(tokens::TRANSPARENT)
        .justify_end()
        .child(stack)
}

/// 01-ghost-inline.png headless verification scene.
/// Composites the REAL live view_overlay(s, cx) at the exact coordinates computed by
/// compute_inline_ghost_layout over a simulated dark host prompt box to prove alignment.
pub fn view_ghost_inline_scene(s: &AppState, cx: &mut rune::Cx<AppState>) -> El {
    let Some(sug) = s.active_suggestion() else {
        return el().w_full().h_full().fill(tokens::SURFACE_WINDOW);
    };

    let prefix = s
        .draft
        .get(..sug.start)
        .unwrap_or("Before refactoring checkout.ts,\naudit it for ");
    let (line1, line2_prefix) = match prefix.rsplit_once('\n') {
        Some((before, after)) => (before, after),
        None => ("", prefix),
    };

    let scene_w = tokens::LAUNCHER_W;
    let scene_h = tokens::LAUNCHER_H;
    let prompt_w = tokens::STRIP_W;
    let prompt_x = (scene_w - prompt_w) * 0.5;
    let prompt_y = (scene_h - 140.0) * 0.5;

    let caret = match s.effective_overlay_mode() {
        OverlayDisplayMode::InlineGhost(r) => r,
        OverlayDisplayMode::FallbackStrip => ScreenRect {
            x: prompt_x + 210.0,
            y: prompt_y + 46.0,
            width: tokens::GHOST_CARET_W,
            height: tokens::GHOST_CARET_H,
        },
    };
    let rows = if sug.is_new_term { 3 } else { 2 };
    let layout = s.cached_inline_layout.clone().unwrap_or_else(|| {
        compute_inline_ghost_layout(
            &caret,
            s.last_phrase_bounds.as_ref(),
            s.action_menu_open,
            rows,
            scene_w,
            scene_h,
        )
    });

    // Simulated host prompt box (renders ONLY the user's own text + real host caret).
    let host_prompt = col()
        .key("simulated-host-prompt")
        .absolute(prompt_x, prompt_y)
        .w(prompt_w)
        .px(tokens::SPACE_20)
        .py(tokens::SPACE_16)
        .gap(tokens::SPACE_6)
        .radius(tokens::RADIUS_WINDOW)
        .fill(tokens::SURFACE_CARD)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_WINDOW)
        .shadow(
            tokens::SHADOW_POPOVER_Y,
            tokens::SHADOW_POPOVER_BLUR,
            tokens::SHADOW_COLOR,
        )
        .child(
            text(line1)
                .font(tokens::FONT_INLINE_GHOST)
                .color(tokens::TEXT_PRIMARY),
        )
        .child(
            row()
                .h(tokens::GHOST_CARET_H)
                .center_y()
                .child(
                    text(line2_prefix)
                        .font(tokens::FONT_INLINE_GHOST)
                        .color(tokens::TEXT_PRIMARY),
                )
                .child(
                    text(&sug.vague_phrase)
                        .font(tokens::FONT_INLINE_GHOST)
                        .color(tokens::TEXT_PRIMARY),
                )
                .child(
                    el().w(tokens::GHOST_CARET_W)
                        .h(tokens::GHOST_CARET_H)
                        .fill(tokens::TEXT_PRIMARY),
                ),
        )
        .child(
            row()
                .w_full()
                .pt(tokens::SPACE_8)
                .center_y()
                .child(
                    text("Agent  checkout.ts")
                        .font(tokens::FONT_DESCRIPTION)
                        .color(tokens::TEXT_MUTED),
                )
                .child(el().grow(tokens::GROW_ONE))
                .child(keycap("↑")),
        );

    let wr = &layout.window_rect;
    let ov_w = wr.width;
    let ov_h = wr.height;
    let composited_overlay = el()
        .key("composited-live-inline-overlay")
        .absolute(wr.x, wr.y)
        .w(ov_w)
        .h(ov_h)
        .child(view_overlay(s, cx));

    el().key("ghost-inline-scene")
        .w_full()
        .h_full()
        .fill(tokens::SURFACE_WINDOW)
        .child(host_prompt)
        .child(composited_overlay)
}

/// 02-fallback-strip-and-menu.png headless verification scene.
/// Composites the REAL live view_overlay(s, cx) at the exact coordinates computed by
/// compute_fallback_strip_rect above a simulated terminal prompt box.
pub fn view_fallback_strip_scene(s: &AppState, cx: &mut rune::Cx<AppState>) -> El {
    let Some(_sug) = s.active_suggestion() else {
        return el().w_full().h_full().fill(tokens::SURFACE_WINDOW);
    };

    let scene_w = tokens::LAUNCHER_W;
    let scene_h = tokens::LAUNCHER_H;
    let anchor = s.last_anchor.clone().unwrap_or(ScreenRect {
        x: (scene_w - tokens::STRIP_W) * 0.5,
        y: scene_h - 140.0,
        width: tokens::STRIP_W,
        height: 84.0,
    });
    let rows = if s.active_suggestion().is_some_and(|x| x.is_new_term) {
        3
    } else {
        2
    };
    let win_rect = compute_fallback_strip_rect(&anchor, s.action_menu_open, rows, scene_w, scene_h);

    let host_w = anchor.width;
    let host_h = anchor.height;
    let simulated_terminal = col()
        .key("simulated-terminal-prompt")
        .absolute(anchor.x, anchor.y)
        .w(host_w)
        .h(host_h)
        .px(tokens::SPACE_16)
        .py(tokens::SPACE_12)
        .gap(tokens::SPACE_6)
        .radius(tokens::RADIUS_CARD)
        .fill(tokens::SURFACE_CARD)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_SUBTLE)
        .child(
            text("codex  ~/Projects/renderer")
                .font(tokens::FONT_DESCRIPTION)
                .color(tokens::TEXT_MUTED),
        )
        .child(
            text(format!("> {}", s.draft))
                .font(tokens::FONT_MONO)
                .color(tokens::TEXT_PRIMARY)
                .truncate(),
        );

    let ov_w = win_rect.width;
    let ov_h = win_rect.height;
    let composited_overlay = el()
        .key("composited-live-strip-overlay")
        .absolute(win_rect.x, win_rect.y)
        .w(ov_w)
        .h(ov_h)
        .child(view_overlay(s, cx));

    el().key("fallback-strip-scene")
        .w_full()
        .h_full()
        .fill(tokens::SURFACE_WINDOW)
        .child(simulated_terminal)
        .child(composited_overlay)
}

fn view_strip_bar_generic<S: 'static>(
    sug: &Suggestion,
    accept_accel: &str,
    menu_accel: &str,
    on_accept: impl Fn(&mut S) + 'static,
    on_toggle_menu: impl Fn(&mut S) + 'static,
) -> El {
    row()
        .key("fallback-strip-bar")
        .hit()
        .w_full()
        .h(tokens::STRIP_H)
        .px(tokens::SPACE_12)
        .gap(tokens::SPACE_10)
        .radius(tokens::RADIUS_STRIP)
        .fill(tokens::SURFACE_POPOVER)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_WINDOW)
        .shadow(
            tokens::SHADOW_POPOVER_Y,
            tokens::SHADOW_POPOVER_BLUR,
            tokens::SHADOW_COLOR,
        )
        .center_y()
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
        .child(
            row()
                .key("strip-replace-btn")
                .gap(tokens::SPACE_6)
                .px(tokens::SPACE_6)
                .py(tokens::SPACE_2)
                .radius(tokens::RADIUS_KEYCAP)
                .hover_fill(tokens::SURFACE_HOVER)
                .center_y()
                .on_press(on_accept)
                .child(
                    text("Replace")
                        .font(tokens::FONT_SETTING_LABEL)
                        .color(tokens::TEXT_SECONDARY),
                )
                .child(keycap_chord(accept_accel)),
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
                .on_press(on_toggle_menu)
                .child(
                    text("Actions")
                        .font(tokens::FONT_SETTING_LABEL)
                        .color(tokens::TEXT_SECONDARY),
                )
                .child(keycap_chord(menu_accel)),
        )
}

fn view_action_menu_app(s: &AppState, sug: &Suggestion) -> El {
    view_action_menu_generic(
        sug,
        s.effective_accept_accelerator(),
        &s.settings_store.settings.shortcuts.add_to_vocab,
        s.effective_dismiss_accelerator(),
        s.action_menu_selected,
        |st: &mut AppState| {
            st.action_menu_open = false;
            st.accept_top();
        },
        |st: &mut AppState| {
            st.action_menu_open = false;
            st.add_top_to_vocab();
        },
        |st: &mut AppState| {
            st.action_menu_open = false;
            st.dismiss_top();
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn view_action_menu_generic<S: 'static>(
    sug: &Suggestion,
    accept_accel: &str,
    add_accel: &str,
    dismiss_accel: &str,
    selected_idx: usize,
    on_accept: impl Fn(&mut S) + 'static,
    on_add: impl Fn(&mut S) + 'static,
    on_dismiss: impl Fn(&mut S) + 'static,
) -> El {
    let mut menu = col()
        .key("overlay-action-menu")
        .hit()
        .w(tokens::MENU_W)
        .padding(tokens::MENU_PAD)
        .gap(tokens::SPACE_2)
        .radius(tokens::RADIUS_CARD)
        .fill(tokens::SURFACE_POPOVER)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_WINDOW)
        .shadow(
            tokens::SHADOW_POPOVER_Y,
            tokens::SHADOW_POPOVER_BLUR,
            tokens::SHADOW_COLOR,
        );

    menu = menu.child(
        action_menu_row(
            "menu-replace",
            "↵",
            "Replace",
            accept_accel,
            selected_idx == 0,
        )
        .on_press(on_accept),
    );

    if sug.is_new_term {
        menu = menu.child(
            action_menu_row(
                "menu-add-vocab",
                "+",
                "Add to vocab",
                add_accel,
                selected_idx == 1,
            )
            .on_press(on_add),
        );
    }

    menu = menu.child(el().py(tokens::SPACE_2).child(hairline_h()));

    let dismiss_idx = if sug.is_new_term { 2 } else { 1 };
    menu = menu.child(
        action_menu_row(
            "menu-dismiss",
            "×",
            "Dismiss",
            dismiss_accel,
            selected_idx == dismiss_idx,
        )
        .on_press(on_dismiss),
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
