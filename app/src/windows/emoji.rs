//! Emoji from Segoe UI Emoji, drawn by Direct2D because the font stores them as coloured shapes.

use eframe::egui::ColorImage;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1CreateFactory, ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_METRICS, DWriteCreateFactory, IDWriteFactory,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Result, w};

pub struct EmojiFont {
    d2d: ID2D1Factory,
    text: IDWriteFactory,
    imaging: IWICImagingFactory,
}

impl EmojiFont {
    pub fn load() -> Option<Self> {
        // SAFETY: COM is set up by `prepare`; the results are owned.
        let load = || unsafe {
            Ok::<_, windows::core::Error>(Self {
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                text: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                imaging: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
            })
        };
        load().inspect_err(|e| log::warn!("no colour emoji: {e}")).ok()
    }

    pub fn render(&self, seq: &str, height: u32) -> Option<ColorImage> {
        self.draw(seq, height).inspect_err(|e| log::warn!("emoji: {e}")).ok()
    }

    fn draw(&self, seq: &str, height: u32) -> Result<ColorImage> {
        let chars: Vec<u16> = seq.encode_utf16().collect();
        // SAFETY: all buffers outlive the calls that use them and have the sizes passed along.
        unsafe {
            let format = self.text.CreateTextFormat(
                w!("Segoe UI Emoji"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                // The font's lines are a third taller than its size.
                height as f32 * 0.75,
                w!("en-us"),
            )?;
            let layout = self.text.CreateTextLayout(&chars, &format, 4096.0, 4096.0)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let width = (m.width.ceil() as u32).clamp(1, height * 4);

            let bitmap = self.imaging.CreateBitmap(width, height, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let target = self.d2d.CreateWicBitmapRenderTarget(&bitmap, &D2D1_RENDER_TARGET_PROPERTIES::default())?;
            let white = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
            let brush = target.CreateSolidColorBrush(&white, None)?;
            let top = (height as f32 - m.height) * 0.5;
            let area = D2D_RECT_F { left: 0.0, top, right: 4096.0, bottom: 4096.0 };
            target.BeginDraw();
            target.Clear(None);
            let color = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
            target.DrawText(&chars, &format, &area, &brush, color, DWRITE_MEASURING_MODE_NATURAL);
            target.EndDraw(None, None)?;

            let mut pixels = vec![0u8; (width * height * 4) as usize];
            bitmap.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
            pixels.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
            Ok(ColorImage::from_rgba_premultiplied([width as usize, height as usize], &pixels))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Colour emoji only exist on a real Windows; Wine draws nothing, so CI runs this one.
    #[test]
    #[ignore = "needs Segoe UI Emoji"]
    fn emoji_are_drawn_in_colour() {
        crate::os::prepare(false);
        let image = EmojiFont::load().unwrap().render("🔥", 128).unwrap();
        let coloured = image.pixels.iter().filter(|p| p.a() > 200 && p.r() > p.b().saturating_add(60)).count();
        assert!(coloured > 1500, "{coloured} coloured pixels in {:?}", image.size);
        assert_eq!(image.pixels[0].a(), 0, "background is transparent");
    }
}
