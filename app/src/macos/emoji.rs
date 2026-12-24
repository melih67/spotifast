//! Emoji from Apple Color Emoji, drawn by Core Text. Also used on iOS.

use std::ffi::{c_char, c_void};

use eframe::egui::ColorImage;

type Ref = *const c_void;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFStringCreateWithBytes(alloc: Ref, bytes: *const c_char, len: isize, encoding: u32, external: u8) -> Ref;
    fn CFDictionaryCreate(
        alloc: Ref, keys: *const Ref, values: *const Ref, n: isize, key_calls: Ref, value_calls: Ref,
    ) -> Ref;
    fn CFAttributedStringCreate(alloc: Ref, text: Ref, attributes: Ref) -> Ref;
    fn CFRelease(object: Ref);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> Ref;
    fn CGBitmapContextCreate(
        data: *mut c_void, width: usize, height: usize, bits: usize, stride: usize, space: Ref, info: u32,
    ) -> Ref;
    fn CGContextSetTextPosition(context: Ref, x: f64, y: f64);
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    static kCTFontAttributeName: Ref;
    fn CTFontCreateWithName(name: Ref, size: f64, matrix: *const c_void) -> Ref;
    fn CTLineCreateWithAttributedString(text: Ref) -> Ref;
    fn CTLineGetTypographicBounds(line: Ref, ascent: *mut f64, descent: *mut f64, leading: *mut f64) -> f64;
    fn CTLineDraw(line: Ref, context: Ref);
}

const UTF8: u32 = 0x0800_0100;
/// RGBA with premultiplied alpha
const PIXELS: u32 = 1 | (4 << 12);

/// A Core Foundation object owned by us.
struct Owned(Ref);

impl Owned {
    fn new(object: Ref) -> Option<Self> {
        (!object.is_null()).then_some(Self(object))
    }

    fn text(s: &str) -> Option<Self> {
        // SAFETY: the bytes are copied during the call.
        Self::new(unsafe { CFStringCreateWithBytes(std::ptr::null(), s.as_ptr().cast(), s.len() as isize, UTF8, 0) })
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: not null, and released once.
        unsafe { CFRelease(self.0) }
    }
}

pub struct EmojiFont;

impl EmojiFont {
    pub fn load() -> Option<Self> {
        Some(Self)
    }

    pub fn render(&self, seq: &str, height: u32) -> Option<ColorImage> {
        let none = std::ptr::null();
        let h = height as usize;
        // SAFETY: every object is checked and stays alive until the end, as does the pixel buffer,
        // whose size matches what the context is told.
        unsafe {
            let (name, text) = (Owned::text("AppleColorEmoji")?, Owned::text(seq)?);
            let font = Owned::new(CTFontCreateWithName(name.0, height as f64 * 0.8, none))?;
            let attributes = Owned::new(CFDictionaryCreate(
                none,
                &kCTFontAttributeName,
                &font.0,
                1,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            ))?;
            let text = Owned::new(CFAttributedStringCreate(none, text.0, attributes.0))?;
            let line = Owned::new(CTLineCreateWithAttributedString(text.0))?;
            let (mut ascent, mut descent, mut leading) = (0.0, 0.0, 0.0);
            let width = CTLineGetTypographicBounds(line.0, &mut ascent, &mut descent, &mut leading);
            let w = (width.ceil() as usize).clamp(1, h * 4);

            let mut pixels = vec![0u8; w * h * 4];
            let space = Owned::new(CGColorSpaceCreateDeviceRGB())?;
            let context =
                Owned::new(CGBitmapContextCreate(pixels.as_mut_ptr().cast(), w, h, 8, w * 4, space.0, PIXELS))?;
            CGContextSetTextPosition(context.0, 0.0, (h as f64 - ascent - descent) * 0.5 + descent);
            CTLineDraw(line.0, context.0);
            drop(context);
            Some(ColorImage::from_rgba_premultiplied([w, h], &pixels))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_are_drawn_in_colour() {
        let image = EmojiFont::load().unwrap().render("🔥", 128).unwrap();
        let coloured = image.pixels.iter().filter(|p| p.a() > 200 && p.r() > p.b().saturating_add(60)).count();
        assert!(coloured > 1500, "{coloured} coloured pixels in {:?}", image.size);
        assert_eq!(image.pixels[0].a(), 0, "background is transparent");
        let flag = EmojiFont.render("🇹🇷", 128).unwrap();
        assert!(flag.size[0] < 200, "a flag is one picture, not two letters: {:?}", flag.size);
    }
}
