//! Pure, unit-tested overlay geometry and DPI coordinate conversion for megacook v2.
//!
//! Computes exact logical window rectangles and local element offsets for:
//! 1. Inline Ghost Mode (optional underline from actual OS range bounds + ghost text/keycap
//!    starting at the caret's right edge, plus optional action menu above the caret line).
//! 2. Fallback Ghost Strip + Action Menu (anchored STRIP_GAP above the host input's top edge,
//!    accounting for the window's inner padding and dynamic height so the strip never drifts).

use super::tokens;
use crate::platform::ScreenRect;

/// Display geometry in desktop physical pixels plus scale factor (mirrors rune::Display).
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayMetrics {
    pub id: Option<rune::DisplayId>,
    pub x_px: f32,
    pub y_px: f32,
    pub width_px: f32,
    pub height_px: f32,
    pub scale: f32,
    pub primary: bool,
}

impl DisplayMetrics {
    pub fn from_rune_display(d: &rune::Display) -> Self {
        let scale = if d.scale.is_finite() && d.scale > 0.0 {
            d.scale as f32
        } else {
            1.0
        };
        Self {
            id: d.id.clone(),
            x_px: d.position.0 as f32,
            y_px: d.position.1 as f32,
            width_px: d.size.0 as f32,
            height_px: d.size.1 as f32,
            scale,
            primary: d.primary,
        }
    }

    pub fn fallback_primary() -> Self {
        Self {
            id: None,
            x_px: 0.0,
            y_px: 0.0,
            width_px: 1920.0,
            height_px: 1080.0,
            scale: 1.0,
            primary: true,
        }
    }

    pub fn logical_width(&self) -> f32 {
        (self.width_px / self.scale.max(0.5)).max(320.0)
    }

    pub fn logical_height(&self) -> f32 {
        (self.height_px / self.scale.max(0.5)).max(240.0)
    }

    pub fn contains_point(&self, x: f32, y: f32, coords_are_physical: bool) -> bool {
        if coords_are_physical {
            x >= self.x_px
                && x < self.x_px + self.width_px
                && y >= self.y_px
                && y < self.y_px + self.height_px
        } else {
            let lx = self.x_px / self.scale.max(0.5);
            let ly = self.y_px / self.scale.max(0.5);
            x >= lx && x < lx + self.logical_width() && y >= ly && y < ly + self.logical_height()
        }
    }
}

/// Result of converting an OS accessibility rect into logical points relative to its display.
#[derive(Clone, Debug, PartialEq)]
pub struct LogicalDisplayRect {
    pub rect: ScreenRect,
    pub display_id: Option<rune::DisplayId>,
    pub display_w: f32,
    pub display_h: f32,
    pub scale: f32,
}

/// Convert an OS accessibility ScreenRect into logical points relative to the containing display.
/// - Linux (AT-SPI2) and Windows (UIA): physical desktop pixels (coords_are_physical = true).
/// - macOS (AXUIElement): global logical points (coords_are_physical = false).
pub fn accessibility_rect_to_logical(
    rect: &ScreenRect,
    displays: &[DisplayMetrics],
    coords_are_physical: bool,
) -> LogicalDisplayRect {
    let fallback = DisplayMetrics::fallback_primary();
    let display = displays
        .iter()
        .find(|d| d.contains_point(rect.x, rect.y, coords_are_physical))
        .or_else(|| displays.iter().find(|d| d.primary))
        .or_else(|| displays.first())
        .unwrap_or(&fallback);

    let scale = if display.scale.is_finite() && display.scale > 0.0 {
        display.scale
    } else {
        1.0
    };

    let logical = if coords_are_physical {
        ScreenRect {
            x: (rect.x - display.x_px) / scale,
            y: (rect.y - display.y_px) / scale,
            width: rect.width / scale,
            height: rect.height / scale,
        }
    } else {
        ScreenRect {
            x: rect.x - (display.x_px / scale),
            y: rect.y - (display.y_px / scale),
            width: rect.width,
            height: rect.height,
        }
    };

    LogicalDisplayRect {
        rect: logical,
        display_id: display.id.clone(),
        display_w: display.logical_width(),
        display_h: display.logical_height(),
        scale,
    }
}

/// Estimated height of the Raycast action menu for row_count rows (2 or 3).
pub fn estimated_action_menu_height(row_count: usize) -> f32 {
    let rows = row_count.clamp(1, 4) as f32;
    tokens::MENU_PAD * 2.0
        + rows * tokens::MENU_ROW_H
        + (rows - 1.0) * tokens::SPACE_2
        + tokens::SPACE_4
        + tokens::BORDER_HAIRLINE * 3.0
}

/// Computed logical window rectangle and local element coordinates for Inline Ghost Mode.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineOverlayLayout {
    /// Logical window rectangle relative to the target display's top-left.
    pub window_rect: ScreenRect,
    /// Optional 1.5pt underline rectangle in overlay-local coordinates, present ONLY when real
    /// phrase range bounds were supplied and lie on the same line as the caret.
    pub underline_local: Option<ScreenRect>,
    /// Top-left (x, y) in overlay-local coordinates where the ghost replacement text + keycap
    /// begin (aligned to the caret's right edge and caret line top).
    pub ghost_origin_local: (f32, f32),
    /// Caret line height in logical points, used to scale the ghost font and row height.
    pub caret_height: f32,
    /// Top-left (x, y) in overlay-local coordinates for the action menu when open.
    pub menu_origin_local: Option<(f32, f32)>,
}

/// Compute the exact window rectangle and local coordinates for Inline Ghost Mode.
pub fn compute_inline_ghost_layout(
    caret_logical: &ScreenRect,
    phrase_logical: Option<&ScreenRect>,
    action_menu_open: bool,
    menu_row_count: usize,
    display_w: f32,
    display_h: f32,
) -> InlineOverlayLayout {
    let caret_h = caret_logical.height.clamp(12.0, 48.0);
    let caret_right = caret_logical.x + caret_logical.width.max(0.0);
    let caret_top = caret_logical.y;
    let line_h = caret_h.max(tokens::KEYCAP_INLINE_H);

    // Accept phrase bounds only if valid and on the same visual line to the left of the caret.
    let valid_phrase = phrase_logical.filter(|p| {
        p.is_valid()
            && p.x < caret_right
            && (p.y - caret_top).abs() <= caret_h.max(18.0)
    });

    let raw_left = match valid_phrase {
        Some(p) => p.x.min(caret_right),
        None => caret_right,
    };

    let ghost_span = tokens::GHOST_OVERLAY_W;
    let raw_right = (caret_right + ghost_span).max(raw_left + tokens::MENU_W + tokens::SPACE_12);
    let mut win_w = (raw_right - raw_left).min(display_w.max(tokens::MENU_W));

    let bottom_pad = tokens::UNDERLINE_THICKNESS + tokens::SPACE_4;
    let menu_h = if action_menu_open {
        estimated_action_menu_height(menu_row_count)
    } else {
        0.0
    };
    let top_extra = if action_menu_open {
        menu_h + tokens::MENU_GAP + tokens::SPACE_6
    } else {
        0.0
    };

    let raw_top = caret_top - top_extra;
    let win_h = (top_extra + line_h + bottom_pad).min(display_h.max(line_h + bottom_pad));

    // Clamp window to display bounds.
    let max_x = (display_w - win_w).max(0.0);
    let max_y = (display_h - win_h).max(0.0);
    let win_x = raw_left.clamp(0.0, max_x);
    let win_y = raw_top.clamp(0.0, max_y);
    win_w = win_w.min((display_w - win_x).max(tokens::MENU_W.min(display_w)));

    let ghost_x = (caret_right - win_x).max(0.0);
    let ghost_y = (caret_top - win_y).max(0.0);

    let underline_local = valid_phrase.map(|p| ScreenRect {
        x: (p.x - win_x).max(0.0),
        y: (p.y + p.height - win_y).max(0.0),
        width: p.width.min((win_w - (p.x - win_x).max(0.0)).max(0.0)),
        height: tokens::UNDERLINE_THICKNESS,
    });

    let menu_origin_local = action_menu_open.then(|| {
        let menu_x = ghost_x.min((win_w - tokens::MENU_W).max(0.0));
        let menu_y = (ghost_y - tokens::MENU_GAP - menu_h).max(0.0);
        (menu_x, menu_y)
    });

    InlineOverlayLayout {
        window_rect: ScreenRect {
            x: win_x,
            y: win_y,
            width: win_w,
            height: win_h,
        },
        underline_local,
        ghost_origin_local: (ghost_x, ghost_y),
        caret_height: caret_h,
        menu_origin_local,
    }
}

/// Compute the exact logical window rectangle for the Fallback Ghost Strip (+ optional Action Menu).
///
/// The fallback strip view is bottom-aligned (justify_end) inside a container with
/// STRIP_WIN_PAD (12pt) padding on all sides, so the strip bar's bottom sits at
/// win_h - STRIP_WIN_PAD. Placing win_y = anchor.y - STRIP_GAP - win_h + STRIP_WIN_PAD
/// puts the strip bar's bottom exactly STRIP_GAP (9pt) above anchor.y, and opens the
/// action menu MENU_GAP (8pt) above the strip when action_menu_open is true.
pub fn compute_fallback_strip_rect(
    anchor_logical: &ScreenRect,
    action_menu_open: bool,
    menu_row_count: usize,
    display_w: f32,
    display_h: f32,
) -> ScreenRect {
    let pad = tokens::STRIP_WIN_PAD;
    let margin = tokens::OVERLAY_EDGE_MARGIN;

    let max_win_w = (display_w - margin * 2.0).max(320.0);
    let win_w = (tokens::STRIP_W + pad * 2.0).min(max_win_w);

    let content_h = if action_menu_open {
        tokens::STRIP_H + tokens::MENU_GAP + estimated_action_menu_height(menu_row_count)
    } else {
        tokens::STRIP_H
    };
    let win_h = (content_h + pad * 2.0).min((display_h - margin * 2.0).max(tokens::STRIP_H + pad * 2.0));

    let desired_x = anchor_logical.x - pad;
    let desired_y = anchor_logical.y - tokens::STRIP_GAP - win_h + pad;

    let max_x = (display_w - win_w - margin).max(margin);
    let max_y = (display_h - win_h - margin).max(margin);

    ScreenRect {
        x: desired_x.clamp(margin, max_x),
        y: desired_y.clamp(margin, max_y),
        width: win_w,
        height: win_h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn dpi_scaling_and_multi_monitor_conversion_work() {
        let displays = vec![
            DisplayMetrics {
                id: None,
                x_px: 0.0,
                y_px: 0.0,
                width_px: 2560.0,
                height_px: 1440.0,
                scale: 2.0,
                primary: true,
            },
            DisplayMetrics {
                id: None,
                x_px: 2560.0,
                y_px: 0.0,
                width_px: 2880.0,
                height_px: 1620.0,
                scale: 1.5,
                primary: false,
            },
        ];

        let r1 = accessibility_rect_to_logical(
            &ScreenRect { x: 800.0, y: 400.0, width: 200.0, height: 36.0 },
            &displays,
            true,
        );
        assert!(approx(r1.rect.x, 400.0));
        assert!(approx(r1.rect.y, 200.0));
        assert!(approx(r1.rect.width, 100.0));
        assert!(approx(r1.rect.height, 18.0));
        assert!(approx(r1.display_w, 1280.0));

        let r2 = accessibility_rect_to_logical(
            &ScreenRect { x: 2860.0, y: 300.0, width: 150.0, height: 30.0 },
            &displays,
            true,
        );
        assert!(approx(r2.rect.x, 200.0));
        assert!(approx(r2.rect.y, 200.0));
        assert!(approx(r2.rect.width, 100.0));
        assert!(approx(r2.rect.height, 20.0));
        assert!(approx(r2.display_w, 1920.0));

        let r3 = accessibility_rect_to_logical(
            &ScreenRect { x: 400.0, y: 200.0, width: 100.0, height: 18.0 },
            &displays,
            false,
        );
        assert!(approx(r3.rect.x, 400.0));
        assert!(approx(r3.rect.y, 200.0));
        assert!(approx(r3.rect.height, 18.0));
    }

    #[test]
    fn inline_ghost_without_phrase_bounds_starts_at_caret_right_edge() {
        let caret = ScreenRect { x: 320.0, y: 240.0, width: 1.5, height: 18.0 };
        let layout = compute_inline_ghost_layout(&caret, None, false, 2, 1920.0, 1080.0);
        assert!(layout.underline_local.is_none());
        assert!(layout.menu_origin_local.is_none());
        assert!(approx(layout.window_rect.x, 321.5));
        assert!(approx(layout.window_rect.y, 240.0));
        assert!(approx(layout.ghost_origin_local.0, 0.0));
        assert!(approx(layout.ghost_origin_local.1, 0.0));
        assert!(layout.window_rect.height < 40.0);
    }

    #[test]
    fn inline_ghost_with_phrase_bounds_aligns_underline_and_ghost_text() {
        let phrase = ScreenRect { x: 240.0, y: 240.0, width: 80.0, height: 18.0 };
        let caret = ScreenRect { x: 320.0, y: 240.0, width: 1.5, height: 18.0 };
        let layout = compute_inline_ghost_layout(&caret, Some(&phrase), false, 3, 1920.0, 1080.0);
        assert!(approx(layout.window_rect.x, 240.0));
        assert!(approx(layout.window_rect.y, 240.0));
        let ul = layout.underline_local.expect("underline present");
        assert!(approx(ul.x, 0.0));
        assert!(approx(ul.y, 18.0));
        assert!(approx(ul.width, 80.0));
        assert!(approx(ul.height, tokens::UNDERLINE_THICKNESS));
        assert!(approx(layout.ghost_origin_local.0, 81.5));
        assert!(approx(layout.ghost_origin_local.1, 0.0));
    }

    #[test]
    fn inline_ghost_action_menu_expands_upward_without_moving_ghost_line() {
        let caret = ScreenRect { x: 320.0, y: 400.0, width: 1.5, height: 18.0 };
        let layout = compute_inline_ghost_layout(&caret, None, true, 3, 1920.0, 1080.0);
        assert!(approx(layout.window_rect.y + layout.ghost_origin_local.1, 400.0));
        let (mx, my) = layout.menu_origin_local.expect("menu origin present");
        assert!(mx >= 0.0);
        assert!(my < layout.ghost_origin_local.1);
    }

    #[test]
    fn fallback_strip_sits_just_above_anchor_and_menu_opens_above_it() {
        let anchor = ScreenRect { x: 120.0, y: 600.0, width: 720.0, height: 64.0 };
        let closed = compute_fallback_strip_rect(&anchor, false, 3, 1920.0, 1080.0);
        let pad = tokens::STRIP_WIN_PAD;
        let closed_strip_bottom = closed.y + closed.height - pad;
        assert!(approx(closed_strip_bottom, anchor.y - tokens::STRIP_GAP));
        assert!(approx(closed.x + pad, anchor.x));

        let open = compute_fallback_strip_rect(&anchor, true, 3, 1920.0, 1080.0);
        let open_strip_bottom = open.y + open.height - pad;
        assert!(approx(open_strip_bottom, anchor.y - tokens::STRIP_GAP));
        assert!(open.height > closed.height);
        assert!(open.y < closed.y);
    }

    #[test]
    fn fallback_strip_clamps_to_display_edges() {
        let anchor = ScreenRect { x: 1100.0, y: 20.0, width: 300.0, height: 40.0 };
        let rect = compute_fallback_strip_rect(&anchor, true, 3, 1280.0, 720.0);
        assert!(rect.x >= tokens::OVERLAY_EDGE_MARGIN);
        assert!(rect.y >= tokens::OVERLAY_EDGE_MARGIN);
        assert!(rect.x + rect.width <= 1280.0 - tokens::OVERLAY_EDGE_MARGIN + 0.01);
        assert!(rect.y + rect.height <= 720.0 - tokens::OVERLAY_EDGE_MARGIN + 0.01);
    }
}
