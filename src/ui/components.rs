//! Shared Raycast/Cotypist primitives built strictly from `tokens`.

use super::tokens;
use rune::el::{col, el, row, text};
use rune::El;

/// Standard Raycast keycap (21pt height, 5pt radius).
pub fn keycap(label: &str) -> El {
    el().min_w(tokens::KEYCAP_MIN_W)
        .h(tokens::KEYCAP_H)
        .px(tokens::SPACE_6)
        .radius(tokens::RADIUS_KEYCAP)
        .fill(tokens::SURFACE_KEYCAP)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_KEYCAP)
        .center()
        .child(
            text(label)
                .font(tokens::FONT_KEYCAP)
                .color(tokens::TEXT_KEYCAP),
        )
}

/// Compact inline ghost keycap (18pt height, 4pt radius).
pub fn inline_keycap(label: &str) -> El {
    el().h(tokens::KEYCAP_INLINE_H)
        .px(tokens::SPACE_6)
        .radius(tokens::RADIUS_KEYCAP_INLINE)
        .fill(tokens::SURFACE_KEYCAP)
        .border(tokens::BORDER_HAIRLINE, tokens::BORDER_KEYCAP)
        .center()
        .child(
            text(label)
                .font(tokens::FONT_KEYCAP_INLINE)
                .color(tokens::TEXT_KEYCAP),
        )
}

/// Render a chord string like `"ctrl+alt+k"` or `"tab"` as individual Raycast keycaps.
pub fn keycap_chord(accelerator: &str) -> El {
    let mut r = row().gap(tokens::SPACE_4).center_y();
    for part in accelerator.split('+') {
        let lower = part.trim().to_ascii_lowercase();
        let label = match lower.as_str() {
            "ctrl" | "control" => "Ctrl",
            "alt" | "option" | "opt" => {
                if cfg!(target_os = "macos") {
                    "Opt"
                } else {
                    "Alt"
                }
            }
            "cmd" | "super" | "meta" | "command" => "Cmd",
            "shift" => "Shift",
            "tab" => "Tab",
            "enter" | "return" => "↵",
            "escape" | "esc" => "Esc",
            "backspace" | "bksp" => "Bksp",
            "k" => "K",
            "a" => "A",
            "n" => "N",
            other => other,
        };
        r = r.child(keycap(label));
    }
    r
}

/// Horizontal 1px subtle hairline divider.
pub fn hairline_h() -> El {
    el().w_full()
        .h(tokens::BORDER_HAIRLINE)
        .fill(tokens::BORDER_SUBTLE)
}

/// Vertical 1px subtle hairline divider of a given height token.
pub fn hairline_v(height: f32) -> El {
    el().w(tokens::BORDER_HAIRLINE)
        .h(height)
        .fill(tokens::BORDER_SUBTLE)
}

/// Raycast/macOS-style boolean toggle switch — the ONLY place `ACCENT_TOGGLE` blue appears.
pub fn toggle_switch<S: 'static>(
    key: &'static str,
    on: bool,
    on_toggle: impl Fn(&mut S) + 'static,
) -> El {
    let track_fill = if on {
        tokens::ACCENT_TOGGLE
    } else {
        tokens::SURFACE_TOGGLE_OFF
    };

    let knob = el()
        .w(tokens::TOGGLE_KNOB)
        .h(tokens::TOGGLE_KNOB)
        .radius(tokens::RADIUS_PILL)
        .fill(tokens::SURFACE_TOGGLE_KNOB);

    let mut track = row()
        .key(key)
        .w(tokens::TOGGLE_W)
        .h(tokens::TOGGLE_H)
        .px(tokens::SPACE_2)
        .radius(tokens::RADIUS_PILL)
        .fill(track_fill)
        .center_y()
        .on_press(on_toggle);

    if on {
        track = track.child(el().grow(tokens::GROW_ONE)).child(knob);
    } else {
        track = track.child(knob).child(el().grow(tokens::GROW_ONE));
    }
    track
}

/// megacook brand mark: dark maroon circle with coral-red character, white eyes, and white chef's hat.
pub fn brand_mark() -> El {
    el().w(tokens::BRAND_MARK_SIZE)
        .h(tokens::BRAND_MARK_SIZE)
        .radius(tokens::RADIUS_PILL)
        .fill(tokens::BRAND_TILE_BG)
        .border(tokens::BORDER_HAIRLINE, tokens::BRAND_TILE_BORDER)
        .center()
        .child(
            col()
                .center()
                .gap(tokens::BRAND_HAT_GAP)
                .child(
                    el().w(tokens::BRAND_HAT_W)
                        .h(tokens::BRAND_HAT_H)
                        .radius(tokens::BRAND_HAT_RADIUS)
                        .fill(tokens::BRAND_WHITE),
                )
                .child(
                    el().w(tokens::BRAND_BODY_SIZE)
                        .h(tokens::BRAND_BODY_SIZE)
                        .radius(tokens::BRAND_BODY_RADIUS)
                        .fill(tokens::BRAND_BODY_CORAL)
                        .center()
                        .child(
                            row()
                                .gap(tokens::BRAND_EYE_GAP)
                                .pl(tokens::SPACE_2)
                                .child(
                                    el().w(tokens::BRAND_EYE_W)
                                        .h(tokens::BRAND_EYE_H)
                                        .radius(tokens::BRAND_EYE_RADIUS)
                                        .fill(tokens::BRAND_WHITE),
                                )
                                .child(
                                    el().w(tokens::BRAND_EYE_W)
                                        .h(tokens::BRAND_EYE_H)
                                        .radius(tokens::BRAND_EYE_RADIUS)
                                        .fill(tokens::BRAND_WHITE),
                                ),
                        ),
                ),
        )
}
