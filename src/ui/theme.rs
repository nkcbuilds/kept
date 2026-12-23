//! Colours, type and sizes, measured from the reference recording: one flat charcoal surface
//! for every pane, hairline dividers, white for the active control, system blue for the
//! selection and system colours for collections.

use rune::{Color, TextStyle};

/// The surface every pane shares.
pub fn bg() -> Color {
    Color::srgb(0x1d1d1d)
}
/// Menus, dialogs and popovers.
pub fn raised() -> Color {
    Color::srgb(0x262626)
}
/// Inputs and inactive segmented controls.
pub fn field() -> Color {
    Color::srgb(0x2a2a2a)
}
/// Square toolbar buttons and the inactive pill.
pub fn button_bg() -> Color {
    Color::srgb(0x363636)
}
/// Hairline dividers.
pub fn line() -> Color {
    Color::srgb(0x2b2b2b)
}
/// Stronger outline, for fields and cards on the raised surface.
pub fn line_strong() -> Color {
    Color::srgb(0x383838)
}
pub fn hover() -> Color {
    Color::srgba(0xffffff0c)
}
/// The selected sidebar row.
pub fn active() -> Color {
    Color::srgb(0x2c2c2c)
}
pub fn text() -> Color {
    Color::srgb(0xf2f2f2)
}
pub fn muted() -> Color {
    Color::srgb(0x8e8e8e)
}
pub fn faint() -> Color {
    Color::srgb(0x666666)
}
pub fn label() -> Color {
    Color::srgb(0x7a7a7a)
}
pub fn accent() -> Color {
    Color::srgb(0x2687ff)
}
pub fn like() -> Color {
    Color::srgb(0xff375f)
}
pub fn star() -> Color {
    Color::srgb(0xffcc00)
}
pub fn danger() -> Color {
    Color::srgb(0xff453a)
}
pub fn ok() -> Color {
    Color::srgb(0x30d158)
}
pub fn white() -> Color {
    Color::srgb(0xffffff)
}
pub fn black() -> Color {
    Color::srgb(0x111111)
}
/// Placeholder behind a tile while its thumbnail loads.
pub fn tile_bg() -> Color {
    Color::srgb(0x262626)
}
/// Link and note cards without a preview.
pub fn card() -> Color {
    Color::srgb(0xffffff)
}
/// The faint outline on dark tiles.
pub fn tile_line() -> Color {
    Color::srgba(0xffffff12)
}

pub use crate::library::COLLECTION_COLORS;

pub const SIDEBAR_W: f32 = 234.0;
pub const INSPECTOR_W: f32 = 290.0;
pub const TITLEBAR_H: f32 = 52.0;
pub const GAP: f32 = 12.0;
pub const TILE_R: f32 = 6.0;

pub const BODY: TextStyle = TextStyle::new(13.0, 400.0);
pub const BODY_M: TextStyle = TextStyle::new(13.0, 500.0);
pub const NAV: TextStyle = TextStyle::new(14.0, 450.0);
pub const NAV_M: TextStyle = TextStyle::new(14.0, 550.0);
pub const SMALL: TextStyle = TextStyle::new(12.0, 400.0);
pub const SMALL_M: TextStyle = TextStyle::new(12.0, 550.0);
pub const TINY: TextStyle = TextStyle::new(11.0, 500.0);
pub const LABEL: TextStyle = TextStyle::new(10.5, 550.0);
pub const TITLE: TextStyle = TextStyle::new(14.0, 600.0);
pub const STAT: TextStyle = TextStyle::new(15.0, 600.0);
pub const HEAD: TextStyle = TextStyle::new(19.0, 700.0);

pub fn hex_color(hex: &str) -> Color {
    let h = hex.trim().trim_start_matches('#');
    u32::from_str_radix(h, 16).map(Color::srgb).unwrap_or(Color::srgb(0x808080))
}

/// Lighten (amount > 0) or darken (amount < 0) an sRGB hex colour, for gradients.
pub fn shade(rgb: u32, amount: f32) -> Color {
    let ch = |shift: u32| {
        let c = ((rgb >> shift) & 0xff) as f32;
        let v = if amount >= 0.0 { c + (255.0 - c) * amount } else { c * (1.0 + amount) };
        v.round().clamp(0.0, 255.0) as u32
    };
    Color::srgb((ch(16) << 16) | (ch(8) << 8) | ch(0))
}

pub fn parse_hex(hex: &str) -> Option<u32> {
    let h = hex.trim().trim_start_matches('#');
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten()
}
