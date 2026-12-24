use eframe::egui::{Color32, ecolor::Hsva};

use crate::model::Settings;

/// Colour tokens. Every colour in the UI comes from here or from artwork.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    /// Window backdrop: sidebar, title bar, player bar
    pub base: Color32,
    /// The content surface
    pub surface: Color32,
    /// Cards, inputs, menus
    pub raised: Color32,
    /// Hovered or selected surfaces
    pub hover: Color32,
    /// Hairlines and empty slider tracks
    pub line: Color32,
    pub text: Color32,
    /// Secondary text
    pub sub: Color32,
    /// Tertiary text and disabled icons
    pub faint: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[allow(clippy::too_many_arguments)]
const fn dark(
    id: &'static str, name: &'static str,
    base: u32, surface: u32, raised: u32, hover: u32, line: u32,
    text: u32, sub: u32, faint: u32, accent: u32, on_accent: u32,
) -> Theme {
    Theme {
        id, name, dark: true,
        base: rgb(base), surface: rgb(surface), raised: rgb(raised), hover: rgb(hover), line: rgb(line),
        text: rgb(text), sub: rgb(sub), faint: rgb(faint), accent: rgb(accent), on_accent: rgb(on_accent),
        danger: rgb(0xff6476),
    }
}

pub const PRESETS: &[Theme] = &[
    dark("spotify", "Evergreen", 0x090a0a, 0x121413, 0x1c1f1e, 0x282c2a, 0x2a2e2c, 0xf4f6f5, 0xa5ada9, 0x6b7370, 0x1ed760, 0x04140a),
    dark("midnight", "Midnight", 0x070912, 0x0f1220, 0x191d30, 0x252b45, 0x262c46, 0xeef1fc, 0x9ca6c6, 0x626c8f, 0x8f80ff, 0x0c0726),
    dark("graphite", "Graphite", 0x0e0e0f, 0x171718, 0x222224, 0x2f2f32, 0x303033, 0xf5f5f6, 0xa8a8ad, 0x6f6f75, 0xf0f0f2, 0x121214),
    dark("amoled", "Pitch Black", 0x000000, 0x050505, 0x131313, 0x202020, 0x202020, 0xffffff, 0x9d9d9d, 0x626262, 0x1ed760, 0x04140a),
    dark("ember", "Ember", 0x0c0907, 0x16110d, 0x221a15, 0x32261d, 0x31261e, 0xf9f2ea, 0xb8a798, 0x7d6e61, 0xff9544, 0x1e0e02),
    dark("ocean", "Deep Ocean", 0x050c0f, 0x0a1519, 0x132229, 0x1d323b, 0x1d3038, 0xe9f6f9, 0x93adb6, 0x5b727b, 0x2fcbe8, 0x021519),
    dark("rose", "Rosewood", 0x0e080b, 0x180f14, 0x25181f, 0x36232d, 0x33222b, 0xfbeff4, 0xbba0ad, 0x7e6673, 0xff6398, 0x210510),
    Theme {
        id: "light",
        name: "Paper",
        dark: false,
        base: rgb(0xeceef1),
        surface: rgb(0xffffff),
        raised: rgb(0xf1f3f5),
        hover: rgb(0xe4e7eb),
        line: rgb(0xdfe2e7),
        text: rgb(0x15171b),
        sub: rgb(0x5a606b),
        faint: rgb(0x9299a4),
        accent: rgb(0x0f8a45),
        on_accent: rgb(0xffffff),
        danger: rgb(0xcf2f46),
    },
];

pub fn parse_hex(input: &str) -> Option<Color32> {
    let s = input.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(s, 16).ok().map(rgb)
}

pub fn to_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

/// Relative luminance (WCAG).
fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_premultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

/// An artwork colour at full strength, for accents and light.
pub fn vivid(c: Color32) -> Color32 {
    let mut h = Hsva::from(c);
    h.v = 1.0;
    // Muted covers still have a character; exaggerate it, but leave true greys alone.
    if h.s > 0.12 {
        h.s = h.s.powf(0.4).clamp(0.72, 0.94);
    }
    h.into()
}

impl Theme {
    /// The user's preset with their accent, or one taken from artwork, applied.
    pub fn resolve(settings: &Settings, artwork: Option<Color32>) -> Self {
        let mut t = PRESETS.iter().copied().find(|t| t.id == settings.theme).unwrap_or(PRESETS[0]);
        let custom = settings.custom_accent.as_deref().and_then(parse_hex);
        match artwork.filter(|_| settings.adaptive_accent) {
            Some(c) => t.set_accent(t.legible(vivid(c))),
            None => {
                if let Some(c) = custom {
                    t.set_accent(c);
                }
            }
        }
        t
    }

    fn set_accent(&mut self, c: Color32) {
        self.accent = c;
        let (black, white) = (rgb(0x0c0d0e), Color32::WHITE);
        self.on_accent = if contrast(c, black) >= contrast(c, white) { black } else { white };
    }

    /// Shift an artwork colour until it reads clearly on this theme's surface.
    fn legible(&self, c: Color32) -> Color32 {
        let mut h = Hsva::from(c);
        for _ in 0..24 {
            let c = Color32::from(h);
            if contrast(c, self.surface) >= 5.0 {
                return c;
            }
            if self.dark {
                if h.v < 1.0 { h.v = (h.v + 0.06).min(1.0) } else { h.s = (h.s - 0.06).max(0.0) }
            } else {
                h.v = (h.v - 0.06).max(0.0);
            }
        }
        self.text
    }

    /// Always dark, for use on darkened artwork.
    pub fn on_artwork(&self) -> Self {
        Self {
            base: Color32::from_rgb(12, 12, 13),
            sub: Color32::from_white_alpha(175),
            faint: Color32::from_white_alpha(110),
            line: Color32::from_white_alpha(50),
            accent: if self.dark { self.accent } else { Color32::WHITE },
            ..PRESETS.iter().copied().find(|t| t.id == "graphite").unwrap_or(PRESETS[0])
        }
    }

    /// Backdrop colour for a page header, derived from its artwork.
    pub fn wash(&self, artwork: Color32) -> Color32 {
        let mut h = Hsva::from(artwork);
        if self.dark {
            // Values are in linear light: these are roughly 32% and 48% in sRGB terms.
            h.v = h.v.clamp(0.08, 0.2);
            h.s = h.s.min(0.9);
        } else {
            h.v = 0.86;
            h.s = h.s.min(0.4);
        }
        h.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_readable() {
        for t in PRESETS {
            for bg in [t.base, t.surface, t.raised] {
                assert!(contrast(t.text, bg) >= 10.0, "{} text", t.id);
                assert!(contrast(t.sub, bg) >= 4.5, "{} sub {}", t.id, contrast(t.sub, bg));
            }
            assert!(contrast(t.on_accent, t.accent) >= 4.4, "{} accent {}", t.id, contrast(t.on_accent, t.accent));
        }
    }

    #[test]
    fn artwork_accents_stay_legible() {
        for t in PRESETS {
            for c in [0x000000, 0x101040, 0x7f0000, 0xffffff, 0x00ff00, 0x555555] {
                assert!(contrast(t.legible(rgb(c)), t.surface) >= 4.5, "{} {c:06x}", t.id);
            }
        }
    }

    #[test]
    fn hex() {
        assert_eq!(parse_hex("#1DB954"), Some(rgb(0x1db954)));
        assert_eq!(to_hex(rgb(0x1db954)), "#1DB954");
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("+12345"), None);
    }
}
