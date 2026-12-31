//! Colors of the interface.

use super::canvas::{Color, rgb};
use crate::system;

/// Name and its shades for dark and light surfaces. "system" follows Windows.
pub const ACCENTS: [(&str, u32, u32); 6] = [
    ("system", 0, 0),
    ("blue", 0x8ab4ff, 0x2451c4),
    ("violet", 0xb09aff, 0x6741d9),
    ("teal", 0x4ecbc4, 0x0b7285),
    ("orange", 0xff9e64, 0xb54708),
    ("pink", 0xff8fb8, 0xb8246b),
];

/// Resolves the configured accent for a dark or light surface.
pub fn accent(name: &str, dark: bool) -> u32 {
    if let Some((_, on_dark, on_light)) = ACCENTS[1..].iter().find(|a| a.0 == name) {
        return if dark { *on_dark } else { *on_light };
    }
    let custom = name.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok());
    custom.unwrap_or_else(|| system::accent_shade(dark))
}

/// Colors that carry meaning, also used by the tray icon.
pub fn charge(dark: bool) -> u32 {
    if dark { 0x58d3a4 } else { 0x0b7a55 }
}

pub fn warn(dark: bool) -> u32 {
    if dark { 0xffb454 } else { 0x9a5b00 }
}

#[derive(Clone)]
pub struct Palette {
    pub dark: bool,
    pub background: Color,
    pub card: Color,
    pub raised: Color,
    pub line: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub charge: Color,
    pub warn: Color,
}

impl Palette {
    pub fn background_solid(&self) -> Color {
        Color { a: 1.0, ..self.background }
    }

    pub fn new(dark: bool, accent: u32, transparent: bool) -> Palette {
        let alpha = if transparent { 0.82 } else { 1.0 };
        let pick = |on_dark: u32, on_light: u32| rgb(if dark { on_dark } else { on_light }, 1.0);
        Palette {
            dark,
            background: rgb(if dark { 0x1c1f23 } else { 0xeef1f4 }, alpha),
            card: pick(0x272b31, 0xffffff),
            raised: pick(0x3a4048, 0xdde2e8),
            line: pick(0x383e46, 0xd3d9e0),
            text: pick(0xf2f4f6, 0x1b1f24),
            muted: pick(0xaab3bd, 0x56606b),
            accent: rgb(accent, 1.0),
            on_accent: rgb(on(accent), 1.0),
            charge: rgb(charge(dark), 1.0),
            warn: rgb(warn(dark), 1.0),
        }
    }
}

/// Readable text color over an accent.
fn on(accent: u32) -> u32 {
    let luma = (accent >> 16 & 0xff) * 3 + (accent >> 8 & 0xff) * 6 + (accent & 0xff);
    if luma > 1300 { 0x0b1622 } else { 0xffffff }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_resolve_presets_and_custom_colors() {
        assert_eq!(accent("teal", true), 0x4ecbc4);
        assert_eq!(accent("teal", false), 0x0b7285);
        assert_eq!(accent("#ff8800", true), 0xff8800);
    }

    #[test]
    fn preset_accents_get_contrasting_text() {
        for (name, on_dark, on_light) in &ACCENTS[1..] {
            assert_eq!(on(*on_dark), 0x0b1622, "{name}");
            assert_eq!(on(*on_light), 0xffffff, "{name}");
        }
    }
}
