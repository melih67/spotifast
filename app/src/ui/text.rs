//! Typography: embedded Inter weights, fallbacks for other scripts, colour emoji, and
//! single-line text that truncates by width.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect, TextureHandle,
    TextureOptions, Vec2,
    text::{LayoutJob, TextWrapping},
};
use ttf_parser::{GlyphId, gsub::SubstitutionSubtable};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weight {
    Regular,
    Medium,
    Semi,
    /// Tight, heavy cut for titles
    Display,
    /// Tabular digits for times and counts
    Num,
}

use Weight::*;

impl Weight {
    fn family(self) -> FontFamily {
        FontFamily::Name(
            match self {
                Regular => "regular",
                Medium => "medium",
                Semi => "semi",
                Display => "display",
                Num => "num",
            }
            .into(),
        )
    }
}

pub fn font(size: f32, weight: Weight) -> FontId {
    FontId::new(size, weight.family())
}

pub fn icon_font(size: f32, fill: bool) -> FontId {
    FontId::new(size, FontFamily::Name(if fill { "icon-fill" } else { "icon" }.into()))
}

/// System fonts for scripts Inter lacks, loaded the first time one is needed.
const SCRIPT_FONTS: &[&str] = &[
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoNaskhArabic-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansHebrew-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansThai-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansGeorgian-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansArmenian-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansMath-Regular.ttf",
];

const EMOJI_FONTS: &[&str] =
    &["/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf", "/usr/share/fonts/noto/NotoColorEmoji.ttf"];

pub fn install(ctx: &egui::Context, with_scripts: bool) {
    let mut defs = FontDefinitions::default();
    let builtin = defs.families[&FontFamily::Proportional].clone();
    let mut add = |name: &str, data: FontData| {
        defs.font_data.insert(name.into(), Arc::new(data));
    };
    add("regular", FontData::from_static(include_bytes!("../../assets/fonts/Inter-Regular.ttf")));
    add("medium", FontData::from_static(include_bytes!("../../assets/fonts/Inter-Medium.ttf")));
    add("semi", FontData::from_static(include_bytes!("../../assets/fonts/Inter-SemiBold.ttf")));
    add("display", FontData::from_static(include_bytes!("../../assets/fonts/Inter-Display.ttf")));
    add("num", FontData::from_static(include_bytes!("../../assets/fonts/Inter-Num.ttf")));
    add("icon", egui_phosphor::Variant::Regular.font_data());
    add("icon-fill", egui_phosphor::Variant::Fill.font_data());
    let mut fallback = Vec::new();
    if with_scripts {
        for path in SCRIPT_FONTS {
            if let Ok(bytes) = std::fs::read(path) {
                add(path, FontData::from_owned(bytes));
                fallback.push(path.to_string());
            }
        }
    }
    fallback.extend(builtin);
    for name in ["regular", "medium", "semi", "display", "num"] {
        let mut chain = vec![name.to_string()];
        chain.extend(fallback.iter().cloned());
        defs.families.insert(FontFamily::Name(name.into()), chain);
    }
    for name in ["icon", "icon-fill"] {
        defs.families.insert(FontFamily::Name(name.into()), vec![name.into(), "regular".into()]);
    }
    let mut chain = vec!["regular".to_string(), "icon".into()];
    chain.extend(fallback);
    defs.families.insert(FontFamily::Proportional, chain);
    ctx.set_fonts(defs);
}

// ───────────── emoji ─────────────

struct EmojiFont {
    face: ttf_parser::Face<'static>,
    textures: HashMap<(u16, bool), Option<TextureHandle>>,
}

#[derive(Default)]
struct State {
    emoji: Option<Option<EmojiFont>>,
    scripts_loaded: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

impl EmojiFont {
    fn load() -> Option<Self> {
        let bytes = EMOJI_FONTS.iter().find_map(|p| std::fs::read(p).ok())?;
        // Lives as long as the process; ttf-parser borrows it.
        let face = ttf_parser::Face::parse(Box::leak(bytes.into_boxed_slice()), 0).ok()?;
        Some(Self { face, textures: HashMap::new() })
    }

    /// The glyph for a sequence, applying ligatures (flags, skin tones, ZWJ families).
    fn glyph(&self, seq: &str) -> Option<GlyphId> {
        let glyphs: Vec<GlyphId> =
            seq.chars().filter(|c| *c != '\u{fe0f}').filter_map(|c| self.face.glyph_index(c)).collect();
        let first = *glyphs.first()?;
        if glyphs.len() == 1 {
            return Some(first);
        }
        let gsub = self.face.tables().gsub?;
        for lookup in gsub.lookups {
            for sub in lookup.subtables.into_iter::<SubstitutionSubtable>() {
                let SubstitutionSubtable::Ligature(l) = sub else { continue };
                let Some(set) = l.coverage.get(first).and_then(|i| l.ligature_sets.get(i)) else { continue };
                for lig in set {
                    let n = lig.components.len() as usize;
                    if n + 1 == glyphs.len() && (0..n).all(|i| lig.components.get(i as u16) == Some(glyphs[i + 1])) {
                        return Some(lig.glyph);
                    }
                }
            }
        }
        Some(first)
    }

    fn texture(&mut self, ctx: &egui::Context, seq: &str, px: f32) -> Option<TextureHandle> {
        let glyph = self.glyph(seq)?;
        let large = px > 40.0;
        if let Some(t) = self.textures.get(&(glyph.0, large)) {
            return t.clone();
        }
        let texture = self.face.glyph_raster_image(glyph, 128).and_then(|r| {
            let img = image::load_from_memory(r.data).ok()?.into_rgba8();
            let h = if large { img.height() } else { 40 };
            let w = img.width() * h / img.height();
            let img = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
            let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
            Some(ctx.load_texture(format!("emoji-{}", glyph.0), ci, TextureOptions::LINEAR))
        });
        self.textures.insert((glyph.0, large), texture.clone());
        texture
    }
}

fn is_emoji(c: char) -> bool {
    matches!(c as u32,
        0x1f000..=0x1faff | 0x231a..=0x231b | 0x23e9..=0x23f3 | 0x25fd..=0x25fe | 0x2600..=0x2604 | 0x260e
        | 0x2614..=0x2615 | 0x2620 | 0x2622..=0x2623 | 0x262e..=0x262f | 0x2638..=0x263a | 0x2648..=0x2653
        | 0x2660 | 0x2663 | 0x2665..=0x2666 | 0x2668 | 0x267b | 0x267f | 0x2692..=0x269c | 0x26a0..=0x26a1
        | 0x26aa..=0x26ab | 0x26bd..=0x26be | 0x26c4..=0x26c5 | 0x26ce | 0x26d4 | 0x26ea | 0x26f2..=0x26fd
        | 0x2702 | 0x2705 | 0x2708..=0x270d | 0x2728 | 0x2734 | 0x274c | 0x2753..=0x2757 | 0x2763..=0x2764
        | 0x2795..=0x2797 | 0x27b0 | 0x2b05..=0x2b07 | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55)
}

fn is_joined(c: char) -> bool {
    matches!(c as u32, 0xfe0f | 0x200d | 0x1f3fb..=0x1f3ff | 0xe0020..=0xe007f)
}

/// Split text into plain runs and single emoji.
fn runs(text: &str) -> Vec<(bool, &str)> {
    let mut out: Vec<(bool, &str)> = Vec::new();
    let mut start = 0;
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if !is_emoji(c) {
            continue;
        }
        if start < i {
            out.push((false, &text[start..i]));
        }
        let flag = |c: char| ('\u{1f1e6}'..='\u{1f1ff}').contains(&c);
        if flag(c) && it.peek().is_some_and(|n| flag(n.1)) {
            it.next();
        } else {
            let mut prev = c;
            while let Some(&(_, n)) = it.peek() {
                if !is_joined(n) && !(prev == '\u{200d}') {
                    break;
                }
                prev = n;
                it.next();
            }
        }
        let end = it.peek().map(|n| n.0).unwrap_or(text.len());
        out.push((true, &text[i..end]));
        start = end;
    }
    if start < text.len() {
        out.push((false, &text[start..]));
    }
    out
}

/// Scripts that need the system fallback fonts.
fn needs_scripts(text: &str) -> bool {
    text.chars().any(|c| {
        let c = c as u32;
        c >= 0x530 && !matches!(c, 0x1e00..=0x23ff | 0x2500..=0x27bf | 0xe000..=0xf8ff | 0xfe0f) && c < 0x1f000
            || (0x1d400..=0x1d7ff).contains(&c)
    })
}

// ───────────── painting ─────────────

/// A single line of text, truncated with an ellipsis at `max_width`.
#[derive(Clone, Copy)]
pub struct Line<'a> {
    pub text: &'a str,
    pub size: f32,
    pub weight: Weight,
    pub color: Color32,
    pub max_width: f32,
}

pub fn line(text: &str, size: f32, weight: Weight, color: Color32) -> Line<'_> {
    Line { text, size, weight, color, max_width: f32::INFINITY }
}

impl Line<'_> {
    pub fn max(mut self, width: f32) -> Self {
        self.max_width = width.max(0.0);
        self
    }

    fn galley(&self, p: &Painter, text: &str, width: f32) -> Arc<egui::Galley> {
        let mut job = LayoutJob::simple_singleline(text.into(), font(self.size, self.weight), self.color);
        job.wrap = TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, ..Default::default() };
        p.layout_job(job)
    }

    /// Lay out from `left`, painting only if `paint`. Returns the width used.
    fn run(&self, p: &Painter, left: Pos2, paint: bool) -> f32 {
        STATE.with_borrow_mut(|st| {
            if !st.scripts_loaded && needs_scripts(self.text) {
                st.scripts_loaded = true;
                install(p.ctx(), true);
                p.ctx().request_repaint();
            }
        });
        let draw = |g: Arc<egui::Galley>, x: f32| {
            let w = g.size().x;
            if paint {
                p.galley(Pos2::new(x, left.y - g.size().y * 0.5), g, self.color);
            }
            w
        };
        if !self.text.chars().any(is_emoji) {
            return draw(self.galley(p, self.text, self.max_width), left.x);
        }
        let mut x = left.x;
        let right = left.x + self.max_width;
        for (emoji, text) in runs(self.text) {
            if !emoji {
                x += draw(self.galley(p, text, right - x), x);
                continue;
            }
            let h = self.size * if self.size > 24.0 { 0.96 } else { 1.18 };
            let texture = STATE.with_borrow_mut(|st| {
                let font = st.emoji.get_or_insert_with(EmojiFont::load).as_mut()?;
                font.texture(p.ctx(), text, h * p.ctx().pixels_per_point())
            });
            let Some(texture) = texture else {
                x += draw(self.galley(p, text, right - x), x);
                continue;
            };
            let w = h * texture.aspect_ratio();
            if x + w > right {
                draw(self.galley(p, "…", f32::INFINITY), x);
                return right - left.x;
            }
            if paint {
                let rect = Rect::from_center_size(Pos2::new(x + w * 0.5, left.y), Vec2::new(w, h));
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                let alpha = self.color.a();
                p.image(texture.id(), rect, uv, Color32::from_white_alpha(alpha));
            }
            x += w + self.size * 0.08;
        }
        (x - left.x).min(self.max_width)
    }

    pub fn width(&self, p: &Painter) -> f32 {
        self.run(p, Pos2::ZERO, false)
    }

    /// Paint with the left edge and vertical centre at `pos`; returns the width used.
    pub fn left(&self, p: &Painter, pos: impl Into<Pos2>) -> f32 {
        self.run(p, pos.into(), true)
    }

    pub fn right(&self, p: &Painter, pos: impl Into<Pos2>) -> f32 {
        let pos = pos.into();
        let w = self.width(p);
        self.run(p, Pos2::new(pos.x - w, pos.y), true)
    }

    pub fn center(&self, p: &Painter, pos: impl Into<Pos2>) -> f32 {
        let pos = pos.into();
        let w = self.width(p);
        self.run(p, Pos2::new(pos.x - w * 0.5, pos.y), true)
    }
}

pub fn time(ms: u64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

pub fn total_time(ms: u64) -> String {
    let min = (ms + 30_000) / 60_000;
    match min / 60 {
        0 => format!("{min} min"),
        h => format!("{h} hr {} min", min % 60),
    }
}

pub fn count(n: usize, one: &str) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{out} {one}{}", if n == 1 { "" } else { "s" })
}

/// "3 days ago" for recent dates, the date itself for older ones.
pub fn added(at: i64, now: chrono::DateTime<chrono::Local>) -> String {
    let Some(t) = (at > 0).then(|| chrono::DateTime::from_timestamp(at, 0)).flatten() else {
        return String::new();
    };
    let t = t.with_timezone(&chrono::Local);
    match (now.date_naive() - t.date_naive()).num_days() {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        d @ 2..=6 => format!("{d} days ago"),
        d @ 7..=29 => count((d / 7) as usize, "week") + " ago",
        _ => t.format("%-d %b %Y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_emoji_runs() {
        assert_eq!(runs("plain"), vec![(false, "plain")]);
        assert_eq!(runs("🕺💃"), vec![(true, "🕺"), (true, "💃")]);
        assert_eq!(runs("a ❤️ b"), vec![(false, "a "), (true, "❤️"), (false, " b")]);
        assert_eq!(runs("🇹🇷!"), vec![(true, "🇹🇷"), (false, "!")]);
        assert_eq!(runs("👨‍👩‍👧x"), vec![(true, "👨‍👩‍👧"), (false, "x")]);
        assert_eq!(runs("👍🏽"), vec![(true, "👍🏽")]);
    }

    #[test]
    fn formats() {
        assert_eq!(time(65_000), "1:05");
        assert_eq!(time(3_725_000), "1:02:05");
        assert_eq!(total_time(8_100_000), "2 hr 15 min");
        assert_eq!(count(1, "song"), "1 song");
        assert_eq!(count(12_876, "song"), "12,876 songs");
    }

    #[test]
    fn script_detection() {
        assert!(!needs_scripts("Dedublüman – Şımarık Привет αβγ 🎉"));
        assert!(needs_scripts("東京"));
        assert!(needs_scripts("مرحبا"));
    }
}
