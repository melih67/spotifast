use eframe::egui::Color32;

use crate::model::Settings;

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub dark: bool,
    pub bg: Color32,
    pub sidebar: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub divider: Color32,
    pub input: Color32,
    pub danger: Color32,
    pub shadow: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const PRESETS: &[Theme] = &[
    Theme {
        id: "spotify",
        name: "Spotify Green",
        description: "The classic dark look with signature green.",
        dark: true,
        bg: rgb(0x121212),
        sidebar: rgb(0x080808),
        panel: rgb(0x181818),
        card: rgb(0x1d1d1d),
        card_hover: rgb(0x2a2a2a),
        text: rgb(0xffffff),
        muted: rgb(0xb3b3b3),
        accent: rgb(0x1db954),
        accent_text: rgb(0x03170a),
        divider: rgb(0x2b2b2b),
        input: rgb(0x242424),
        danger: rgb(0xf15e6d),
        shadow: rgb(0x000000),
    },
    Theme {
        id: "midnight",
        name: "Midnight Violet",
        description: "Deep indigo with an electric violet accent.",
        dark: true,
        bg: rgb(0x0b1020),
        sidebar: rgb(0x070b16),
        panel: rgb(0x111a33),
        card: rgb(0x16223f),
        card_hover: rgb(0x1f2e54),
        text: rgb(0xeaf0ff),
        muted: rgb(0x8fa0c2),
        accent: rgb(0x7c5cff),
        accent_text: rgb(0xffffff),
        divider: rgb(0x243458),
        input: rgb(0x15203a),
        danger: rgb(0xff6b81),
        shadow: rgb(0x03060d),
    },
    Theme {
        id: "amoled",
        name: "AMOLED Black",
        description: "Pitch black panels, minimum glow, maximum contrast.",
        dark: true,
        bg: rgb(0x000000),
        sidebar: rgb(0x000000),
        panel: rgb(0x0a0a0a),
        card: rgb(0x101010),
        card_hover: rgb(0x1d1d1d),
        text: rgb(0xffffff),
        muted: rgb(0x969696),
        accent: rgb(0x1ed760),
        accent_text: rgb(0x001a08),
        divider: rgb(0x1f1f1f),
        input: rgb(0x141414),
        danger: rgb(0xff4d6d),
        shadow: rgb(0x000000),
    },
    Theme {
        id: "ember",
        name: "Ember",
        description: "Warm charcoal with a sunset amber accent.",
        dark: true,
        bg: rgb(0x140f0c),
        sidebar: rgb(0x0e0a08),
        panel: rgb(0x1d1511),
        card: rgb(0x271b15),
        card_hover: rgb(0x37251c),
        text: rgb(0xfff3e8),
        muted: rgb(0xbfa592),
        accent: rgb(0xff8a2a),
        accent_text: rgb(0x1a0d02),
        divider: rgb(0x3b2a20),
        input: rgb(0x2a1d16),
        danger: rgb(0xff5d5d),
        shadow: rgb(0x080504),
    },
    Theme {
        id: "ocean",
        name: "Deep Ocean",
        description: "Cold abyss blues with a cyan glow.",
        dark: true,
        bg: rgb(0x071318),
        sidebar: rgb(0x051015),
        panel: rgb(0x0b1d24),
        card: rgb(0x102830),
        card_hover: rgb(0x173a45),
        text: rgb(0xe6faff),
        muted: rgb(0x87aeb8),
        accent: rgb(0x22d3ee),
        accent_text: rgb(0x03161a),
        divider: rgb(0x1d3d47),
        input: rgb(0x10272f),
        danger: rgb(0xff6b81),
        shadow: rgb(0x020709),
    },
    Theme {
        id: "rose",
        name: "Neon Rose",
        description: "Moody plum with a hot pink accent.",
        dark: true,
        bg: rgb(0x170b12),
        sidebar: rgb(0x11070d),
        panel: rgb(0x21101a),
        card: rgb(0x2b1622),
        card_hover: rgb(0x3b1f30),
        text: rgb(0xffeff6),
        muted: rgb(0xc39aae),
        accent: rgb(0xff4d8d),
        accent_text: rgb(0x1a0310),
        divider: rgb(0x3f2334),
        input: rgb(0x2b1724),
        danger: rgb(0xff6b6b),
        shadow: rgb(0x070305),
    },
    Theme {
        id: "light",
        name: "Paper White",
        description: "A clean light theme for bright rooms.",
        dark: false,
        bg: rgb(0xf4f4f6),
        sidebar: rgb(0xe9e9ed),
        panel: rgb(0xffffff),
        card: rgb(0xffffff),
        card_hover: rgb(0xf0f0f4),
        text: rgb(0x141416),
        muted: rgb(0x686873),
        accent: rgb(0x128a43),
        accent_text: rgb(0xffffff),
        divider: rgb(0xdadade),
        input: rgb(0xececef),
        danger: rgb(0xd3334a),
        shadow: rgb(0x000000),
    },
];

pub fn preset(id: &str) -> Theme {
    PRESETS
        .iter()
        .copied()
        .find(|t| t.id == id)
        .unwrap_or(PRESETS[0])
}

pub fn parse_hex(input: &str) -> Option<Color32> {
    let s = input.trim().trim_start_matches('#');
    if s.len() != 6 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub fn to_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

fn luminance(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

/// Resolve a theme preset plus the user's custom accent override.
pub fn resolve(settings: &Settings) -> Theme {
    let mut t = preset(&settings.theme);
    if let Some(hex) = settings.custom_accent.as_deref() {
        if let Some(accent) = parse_hex(hex) {
            t.accent = accent;
            t.accent_text = if luminance(accent) > 0.62 {
                Color32::from_rgb(0x0c, 0x0c, 0x0c)
            } else {
                Color32::from_rgb(0xff, 0xff, 0xff)
            };
        }
    }
    t
}
