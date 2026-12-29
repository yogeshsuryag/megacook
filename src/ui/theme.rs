//! Native dark design tokens for megacook (Anomaly / Hex inspired).
//! Rune paints in linear sRGB, so we convert sRGB hex values to linear light.

use rune::tok::type_;
use rune::{Color, TextStyle};

const fn lin(c: u8) -> f32 {
    let x = c as f32 / 255.0;
    // Fast, accurate sRGB -> linear approximation (x^2.2 via x*x*x*0.305 + x*x*0.682 + x*0.0125)
    x * (x * (x * 0.305_306_02 + 0.682_171_1) + 0.012_522_878)
}

pub const fn hex(rgb: u32, a: f32) -> Color {
    Color {
        r: lin(((rgb >> 16) & 0xFF) as u8),
        g: lin(((rgb >> 8) & 0xFF) as u8),
        b: lin((rgb & 0xFF) as u8),
        a,
    }
}

pub const BG: Color = hex(0x0B0D12, 1.0);
pub const SURFACE: Color = hex(0x13161E, 1.0);
pub const SURFACE_RAISED: Color = hex(0x1B1F2A, 1.0);
pub const OVERLAY_BG: Color = hex(0x10131A, 0.97);
pub const BORDER: Color = hex(0x252B38, 1.0);
pub const BORDER_STRONG: Color = hex(0x363E52, 1.0);

pub const TEXT: Color = hex(0xF3F5F9, 1.0);
pub const TEXT_SECONDARY: Color = hex(0xA4AEC2, 1.0);
pub const TEXT_MUTED: Color = hex(0x6D778C, 1.0);

pub const AMBER: Color = hex(0xF7A828, 1.0);
pub const AMBER_SOFT: Color = hex(0xF7A828, 0.14);
pub const EMERALD: Color = hex(0x32D583, 1.0);
pub const EMERALD_SOFT: Color = hex(0x32D583, 0.14);
pub const CORAL: Color = hex(0xF97066, 1.0);
pub const CORAL_SOFT: Color = hex(0xF97066, 0.14);
pub const SKY: Color = hex(0x7EA0FF, 1.0);
pub const SKY_SOFT: Color = hex(0x7EA0FF, 0.16);

pub const FONT_TITLE: TextStyle = type_::TITLE;
pub const FONT_BODY: TextStyle = type_::BODY;
pub const FONT_LABEL: TextStyle = type_::LABEL;
pub const FONT_CAPTION: TextStyle = TextStyle {
    size: 11.5,
    ..type_::BODY
};
