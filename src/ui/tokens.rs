//! Single source of truth for all megacook v2 design tokens.
//!
//! Visual language: Raycast (dark translucent surfaces, fine 1px light edges,
//! keyboard-first lists, floating action pills, grouped settings) + Cotypist
//! (quiet inline ghost text at the caret).
//!
//! Typography uses Inter (bundled natively by Rune via `embedded-fonts`,
//! SIL OFL-1.1 — see `THIRD_PARTY_LICENSES.md`) with OpenType features
//! `cv02`, `cv03`, `cv04`, `cv11`, plus monospace for terminal context.
//!
//! `tests/design_lint.rs` enforces that UI code under `src/ui/` uses ONLY
//! these tokens and never introduces raw colors, spacing, radii, or `TextStyle`s.

use rune::tok::{Family, OpticalSize};
use rune::{Color, TextStyle};

/// Fast, accurate sRGB -> linear light conversion (Rune paints in linear sRGB).
const fn lin(c: u8) -> f32 {
    let x = c as f32 / 255.0;
    x * (x * (x * 0.305_306_02 + 0.682_171_1) + 0.012_522_878)
}

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color {
        r: lin(r),
        g: lin(g),
        b: lin(b),
        a,
    }
}

pub const fn white_alpha(a: f32) -> Color {
    Color {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a,
    }
}

pub const fn black_alpha(a: f32) -> Color {
    Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a,
    }
}

// ---------------------------------------------------------------------------
// 1. Color Palette (Dark Neutral)
// ---------------------------------------------------------------------------

pub const TRANSPARENT: Color = black_alpha(0.0);

/// Raycast launcher body: rgba(21, 21, 23, 0.86) (#151517)
pub const SURFACE_LAUNCHER: Color = rgba(21, 21, 23, 0.90);
/// Settings main pane: #141416
pub const SURFACE_WINDOW: Color = rgba(20, 20, 22, 1.0);
/// Settings floating inset sidebar: #212124
pub const SURFACE_SIDEBAR: Color = rgba(33, 33, 36, 1.0);
/// Settings grouped inset card: #1b1b1e
pub const SURFACE_CARD: Color = rgba(27, 27, 30, 1.0);
/// Fallback ghost strip & action menu: rgba(28, 28, 31, 0.95)
pub const SURFACE_POPOVER: Color = rgba(28, 28, 31, 0.95);
/// Bottom floating action pill: rgba(34, 34, 37, 0.90)
pub const SURFACE_PILL: Color = rgba(34, 34, 37, 0.92);
/// Neutral grey selection (never blue): rgba(255, 255, 255, 0.11)
pub const SURFACE_SELECTED: Color = white_alpha(0.11);
/// Subtle hover fill: rgba(255, 255, 255, 0.06)
pub const SURFACE_HOVER: Color = white_alpha(0.06);
/// Keycap fill: rgba(255, 255, 255, 0.075)
pub const SURFACE_KEYCAP: Color = white_alpha(0.075);
/// Sidebar nav icon chip (idle / selected)
pub const SURFACE_ICON_CHIP: Color = white_alpha(0.07);
pub const SURFACE_ICON_CHIP_SELECTED: Color = white_alpha(0.14);
/// Header nav arrows pill
pub const SURFACE_NAV_PILL: Color = white_alpha(0.05);
/// Form input surface
pub const SURFACE_INPUT: Color = rgba(16, 16, 18, 1.0);
/// Toggle switch off track & knob
pub const SURFACE_TOGGLE_OFF: Color = white_alpha(0.18);
pub const SURFACE_TOGGLE_KNOB: Color = white_alpha(0.96);

/// Fine 1px light outer window edge: rgba(255, 255, 255, 0.145)
pub const BORDER_WINDOW: Color = white_alpha(0.145);
/// Internal hairlines, card dividers, sidebar edge: rgba(255, 255, 255, 0.075)
pub const BORDER_SUBTLE: Color = white_alpha(0.075);
/// Keycap 1px border: rgba(255, 255, 255, 0.11)
pub const BORDER_KEYCAP: Color = white_alpha(0.11);

/// Primary labels, active terms, typed prompt: rgba(255, 255, 255, 0.92)
pub const TEXT_PRIMARY: Color = white_alpha(0.92);
/// Body prose, detail meaning, replaced phrases: rgba(255, 255, 255, 0.74)
pub const TEXT_SECONDARY: Color = white_alpha(0.74);
/// Categories, descriptions, placeholders, section labels: rgba(255, 255, 255, 0.42)
pub const TEXT_MUTED: Color = white_alpha(0.42);
/// Keycap ink: rgba(255, 255, 255, 0.64)
pub const TEXT_KEYCAP: Color = white_alpha(0.64);
/// Inline ghost replacement text (~38% of primary ink): rgba(255, 255, 255, 0.35)
pub const TEXT_GHOST: Color = white_alpha(0.35);
/// Dimmed icon / disabled arrow
pub const TEXT_DIM: Color = white_alpha(0.24);
/// Quiet 1.5px underline under detected vague phrase: rgba(255, 255, 255, 0.34)
pub const UNDERLINE_VAGUE: Color = white_alpha(0.34);

/// Used ONLY on active boolean toggle switches in Settings: #2f7cf6
pub const ACCENT_TOGGLE: Color = rgba(47, 124, 246, 1.0);

/// Subtle dark shadow tint for floating popovers and windows
pub const SHADOW_COLOR: Color = black_alpha(0.55);

// ---------------------------------------------------------------------------
// 2. Typography (Inter + JetBrains Mono)
// ---------------------------------------------------------------------------

const INTER_FEATURES: &str = "'cv02' 1, 'cv03' 1, 'cv04' 1, 'cv11' 1";

const fn inter(size: f32, weight: f32, line_height: f32) -> TextStyle {
    TextStyle {
        size,
        weight,
        family: Family::Sans,
        line_height,
        tracking: 0.0,
        variations: "",
        features: INTER_FEATURES,
        optical_size: OpticalSize::FontDefault,
        italic: false,
    }
}

pub const FONT_SEARCH_INPUT: TextStyle = inter(17.0, 400.0, 20.4);
pub const FONT_DETAIL_TITLE: TextStyle = inter(19.0, 600.0, 23.75);
pub const FONT_HEADER_TITLE: TextStyle = inter(14.5, 600.0, 18.85);
pub const FONT_INLINE_GHOST: TextStyle = inter(14.5, 400.0, 23.2);

/// Dynamically size inline ghost text from the host editor's caret height in logical points.
pub fn font_inline_ghost_for_caret(caret_height: f32) -> TextStyle {
    let h = if caret_height.is_finite() && caret_height > 0.0 {
        caret_height
    } else {
        GHOST_CARET_H
    };
    let size = (h * 0.78).clamp(11.0, 28.0);
    inter(size, 400.0, h.max(16.0))
}
pub const FONT_ROW_LABEL: TextStyle = inter(13.5, 500.0, 17.55);
pub const FONT_BODY: TextStyle = inter(13.5, 400.0, 21.87);
pub const FONT_SETTING_LABEL: TextStyle = inter(13.0, 500.0, 16.9);
pub const FONT_SIDEBAR_BRAND: TextStyle = inter(13.5, 600.0, 17.5);
pub const FONT_SIDEBAR_NAV: TextStyle = inter(13.0, 450.0, 16.9);
pub const FONT_SIDEBAR_NAV_SELECTED: TextStyle = inter(13.0, 500.0, 16.9);
pub const FONT_SECTION_HEADING: TextStyle = inter(13.0, 600.0, 16.9);
pub const FONT_CATEGORY: TextStyle = inter(12.5, 400.0, 17.5);
pub const FONT_SECTION_LABEL: TextStyle = inter(12.0, 500.0, 17.4);
pub const FONT_DESCRIPTION: TextStyle = inter(12.0, 400.0, 17.4);
pub const FONT_KEYCAP: TextStyle = inter(11.0, 500.0, 11.0);
pub const FONT_KEYCAP_INLINE: TextStyle = inter(10.5, 500.0, 10.5);
pub const FONT_MONO: TextStyle = TextStyle {
    size: 13.0,
    weight: 400.0,
    family: Family::Mono,
    line_height: 18.5,
    tracking: 0.0,
    variations: "",
    features: "",
    optical_size: OpticalSize::FontDefault,
    italic: false,
};

// ---------------------------------------------------------------------------
// 3. Spacing Scale (4pt base grid + Raycast half-step measurements)
// ---------------------------------------------------------------------------

pub const ZERO: f32 = 0.0;
pub const GROW_ONE: f32 = 1.0;

pub const SPACE_2: f32 = 2.0;
pub const SPACE_4: f32 = 4.0;
pub const SPACE_6: f32 = 6.0;
pub const SPACE_8: f32 = 8.0;
pub const SPACE_10: f32 = 10.0;
pub const SPACE_12: f32 = 12.0;
pub const SPACE_14: f32 = 14.0;
pub const SPACE_16: f32 = 16.0;
pub const SPACE_20: f32 = 20.0;
pub const SPACE_24: f32 = 24.0;
pub const SPACE_28: f32 = 28.0;
pub const SPACE_32: f32 = 32.0;

// ---------------------------------------------------------------------------
// 4. Radii & Strokes
// ---------------------------------------------------------------------------

pub const RADIUS_KEYCAP_INLINE: f32 = 4.0;
pub const RADIUS_KEYCAP: f32 = 5.0;
pub const RADIUS_MENU_ROW: f32 = 7.0;
pub const RADIUS_ROW: f32 = 8.0;
pub const RADIUS_STRIP: f32 = 10.0;
pub const RADIUS_CARD: f32 = 12.0;
pub const RADIUS_WINDOW: f32 = 18.0;
pub const RADIUS_PILL: f32 = 999.0;

pub const BORDER_HAIRLINE: f32 = 1.0;
pub const UNDERLINE_THICKNESS: f32 = 1.5;

// ---------------------------------------------------------------------------
// 5. Component Geometry (Raycast & Cotypist measured dimensions)
// ---------------------------------------------------------------------------

/// Launcher window (03-vocab-launcher.png)
pub const LAUNCHER_W: f32 = 820.0;
pub const LAUNCHER_H: f32 = 520.0;
pub const LAUNCHER_SEARCH_H: f32 = 56.0;
pub const LAUNCHER_FOOTER_H: f32 = 50.0;
pub const LAUNCHER_LIST_W: f32 = 348.0;
pub const LAUNCHER_ROW_H: f32 = 38.0;
pub const PILL_H: f32 = 34.0;
pub const BRAND_MARK_SIZE: f32 = 20.0;
pub const BRAND_TILE_BG: Color = rgba(0x4A, 0x04, 0x11, 1.0);
pub const BRAND_TILE_BORDER: Color = rgba(0xFF, 0x8F, 0xA0, 0.20);
pub const BRAND_BODY_CORAL: Color = rgba(0xFF, 0x38, 0x58, 1.0);
pub const BRAND_WHITE: Color = rgba(0xFF, 0xFF, 0xFF, 1.0);
pub const BRAND_HAT_W: f32 = 8.0;
pub const BRAND_HAT_H: f32 = 3.5;
pub const BRAND_HAT_RADIUS: f32 = 2.0;
pub const BRAND_HAT_GAP: f32 = 0.5;
pub const BRAND_BODY_SIZE: f32 = 9.5;
pub const BRAND_BODY_RADIUS: f32 = 2.5;
pub const BRAND_EYE_W: f32 = 1.5;
pub const BRAND_EYE_H: f32 = 3.8;
pub const BRAND_EYE_RADIUS: f32 = 1.0;
pub const BRAND_EYE_GAP: f32 = 1.5;

/// Settings window (04-settings.png)
pub const SETTINGS_W: f32 = 860.0;
pub const SETTINGS_H: f32 = 616.0;
pub const SETTINGS_SIDEBAR_W: f32 = 224.0;
pub const SETTINGS_HEADER_H: f32 = 46.0;
pub const SETTINGS_NAV_ROW_H: f32 = 34.0;
pub const SETTINGS_NAV_ICON_SIZE: f32 = 20.0;
pub const SETTINGS_NAV_ARROWS_H: f32 = 26.0;
pub const SETTINGS_NAV_ARROW_W: f32 = 22.0;
pub const SETTINGS_NAV_ARROW_H: f32 = 20.0;
pub const SETTINGS_NAV_ARROW_SEP_H: f32 = 12.0;
pub const TOGGLE_W: f32 = 38.0;
pub const TOGGLE_H: f32 = 22.0;
pub const TOGGLE_KNOB: f32 = 18.0;

/// Fallback ghost strip & action menu (02-fallback-strip-and-menu.png)
pub const STRIP_H: f32 = 36.0;
pub const STRIP_W: f32 = 720.0;
pub const STRIP_GAP: f32 = 9.0;
pub const STRIP_WIN_PAD: f32 = SPACE_12;
pub const STRIP_DIVIDER_H: f32 = 16.0;
pub const MENU_W: f32 = 248.0;
pub const MENU_ROW_H: f32 = 34.0;
pub const MENU_GAP: f32 = 8.0;
pub const MENU_ICON_W: f32 = 16.0;
pub const MENU_PAD: f32 = SPACE_6;
pub const OVERLAY_EDGE_MARGIN: f32 = SPACE_16;

/// Inline ghost overlay (01-ghost-inline.png)
pub const GHOST_OVERLAY_W: f32 = 420.0;
pub const GHOST_OVERLAY_H: f32 = 44.0;
pub const GHOST_CARET_W: f32 = 1.5;
pub const GHOST_CARET_H: f32 = 18.0;
pub const GHOST_MIN_LINE_H: f32 = 20.0;

/// Keycaps
pub const KEYCAP_MIN_W: f32 = 21.0;
pub const KEYCAP_H: f32 = 21.0;
pub const KEYCAP_INLINE_H: f32 = 18.0;

/// Popover elevation shadow (y offset & blur radius in points)
pub const SHADOW_POPOVER_Y: f32 = 12.0;
pub const SHADOW_POPOVER_BLUR: f32 = 32.0;

/// All spacing scale values exported for `tests/design_lint.rs` scale verification.
pub const SPACING_SCALE: &[f32] = &[
    ZERO, SPACE_2, SPACE_4, SPACE_6, SPACE_8, SPACE_10, SPACE_12, SPACE_14, SPACE_16, SPACE_20,
    SPACE_24, SPACE_28, SPACE_32,
];
