//! Emoji from Noto Color Emoji, which stores them as pictures.

use eframe::egui::ColorImage;
use ttf_parser::{GlyphId, gsub::SubstitutionSubtable};

const FONTS: &[&str] = &[
    "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/google-noto-color-emoji-fonts/NotoColorEmoji.ttf",
    // Android, which uses this module too
    "/system/fonts/NotoColorEmoji.ttf",
];

pub struct EmojiFont(ttf_parser::Face<'static>);

impl EmojiFont {
    pub fn load() -> Option<Self> {
        let bytes = FONTS.iter().find_map(|p| std::fs::read(p).ok())?;
        // Lives as long as the process; ttf-parser borrows it.
        ttf_parser::Face::parse(Box::leak(bytes.into_boxed_slice()), 0).ok().map(Self)
    }

    pub fn render(&self, seq: &str, height: u32) -> Option<ColorImage> {
        let raster = self.0.glyph_raster_image(self.glyph(seq)?, 128)?;
        let img = image::load_from_memory(raster.data).ok()?.into_rgba8();
        let width = img.width() * height / img.height();
        let img = image::imageops::resize(&img, width, height, image::imageops::FilterType::Triangle);
        Some(ColorImage::from_rgba_unmultiplied([width as usize, height as usize], img.as_raw()))
    }

    /// The glyph for a sequence, applying ligatures (flags, skin tones, ZWJ families).
    fn glyph(&self, seq: &str) -> Option<GlyphId> {
        let glyphs: Vec<GlyphId> =
            seq.chars().filter(|c| *c != '\u{fe0f}').filter_map(|c| self.0.glyph_index(c)).collect();
        let first = *glyphs.first()?;
        if glyphs.len() == 1 {
            return Some(first);
        }
        let gsub = self.0.tables().gsub?;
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
}
