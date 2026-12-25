//! Artwork: downloaded at the size it is shown, cached on disk, decoded off the UI thread.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions, ecolor::Hsva};
use image::imageops::FilterType;

const WORKERS: usize = 8;
const DISK_LIMIT: u64 = 200 * 1024 * 1024;
const MAX_TEXTURES: usize = 500;
/// Requests nobody has asked for in this long were scrolled past; skip them.
const STALE: Duration = Duration::from_millis(1500);

/// Rendering of an image: exact pixel size, or a heavily blurred backdrop.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Variant {
    Pixels(u32),
    /// Uncropped, with this width
    Whole(u32),
    Blur,
}

type Key = (String, Variant);

#[derive(Clone)]
pub struct Art {
    pub texture: TextureHandle,
    /// Most characteristic colour of the image
    pub color: Color32,
    /// Its second most characteristic colour
    pub second: Color32,
    ready: Instant,
}

impl Art {
    /// 0..1 while the image fades in.
    pub fn opacity(&self, ctx: &egui::Context) -> f32 {
        let t = self.ready.elapsed().as_secs_f32() / 0.18;
        if t < 1.0 {
            ctx.request_repaint();
        }
        t.min(1.0)
    }
}

enum State {
    Queued,
    Ready(Art),
    /// Failed; may be retried after the given time
    Failed(Instant),
}

struct Entry {
    state: State,
    used: Instant,
}

struct Cache {
    entries: Mutex<HashMap<Key, Entry>>,
    /// Newest last. Workers take from the end so what is on screen now loads first.
    queue: Mutex<Vec<Key>>,
    notify: tokio::sync::Notify,
    ctx: egui::Context,
    http: reqwest::Client,
}

static CACHE: OnceLock<Arc<Cache>> = OnceLock::new();

fn dir() -> PathBuf {
    crate::store::cache_dir().join("images")
}

pub fn init(rt: &tokio::runtime::Handle, ctx: egui::Context) {
    let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap_or_default();
    let cache = Arc::new(Cache {
        entries: Default::default(),
        queue: Default::default(),
        notify: Default::default(),
        ctx,
        http,
    });
    if CACHE.set(cache.clone()).is_err() {
        return;
    }
    rt.spawn_blocking(|| {
        let _ = std::fs::create_dir_all(dir());
        crate::store::prune_dir(&dir(), DISK_LIMIT);
    });
    for _ in 0..WORKERS {
        rt.spawn(worker(cache.clone()));
    }
}

/// Artwork `points` wide, or None while it loads.
pub fn get(ctx: &egui::Context, url: &str, points: f32) -> Option<Art> {
    // Rounded so that fractional layout differences do not cause separate decodes.
    let px = ((points * ctx.pixels_per_point()).ceil() as u32).next_multiple_of(4).clamp(16, 1280);
    request((url.to_string(), Variant::Pixels(px)))
}

/// The picture with the shape it has, instead of a square cut out of it.
pub fn whole(ctx: &egui::Context, url: &str, points: f32) -> Option<Art> {
    let px = ((points * ctx.pixels_per_point()).ceil() as u32).next_multiple_of(4).clamp(16, 1600);
    request((url.to_string(), Variant::Whole(px)))
}

/// A soft, blurred version for use as a backdrop.
pub fn blurred(url: &str) -> Option<Art> {
    request((url.to_string(), Variant::Blur))
}

/// The image's characteristic colour, loading it if necessary.
pub fn color(url: &str) -> Option<Color32> {
    blurred(url).map(|a| a.color)
}

fn request(key: Key) -> Option<Art> {
    let cache = CACHE.get()?;
    let now = Instant::now();
    let mut entries = cache.entries.lock().unwrap();
    if let Some(e) = entries.get_mut(&key) {
        e.used = now;
        match &e.state {
            State::Ready(art) => return Some(art.clone()),
            State::Queued => return None,
            State::Failed(retry) if now < *retry => return None,
            State::Failed(_) => e.state = State::Queued,
        }
    } else {
        if entries.len() > MAX_TEXTURES {
            let mut ages: Vec<_> = entries
                .iter()
                .filter(|(_, e)| !matches!(e.state, State::Queued))
                .map(|(k, e)| (e.used, k.clone()))
                .collect();
            ages.sort_by_key(|a| a.0);
            for (_, k) in ages.into_iter().take(MAX_TEXTURES / 4) {
                entries.remove(&k);
            }
        }
        entries.insert(key.clone(), Entry { state: State::Queued, used: now });
    }
    drop(entries);
    cache.queue.lock().unwrap().push(key);
    cache.notify.notify_one();
    None
}

async fn worker(cache: Arc<Cache>) {
    loop {
        let key = cache.queue.lock().unwrap().pop();
        let Some(key) = key else {
            cache.notify.notified().await;
            continue;
        };
        {
            let mut entries = cache.entries.lock().unwrap();
            if entries.get(&key).is_none_or(|e| e.used.elapsed() > STALE) {
                entries.remove(&key);
                continue;
            }
        }
        let state = match load(&cache.http, &key).await {
            Ok((image, (color, second))) => {
                let name = format!("{}#{}", key.0, if key.1 == Variant::Blur { "blur" } else { "art" });
                let texture = cache.ctx.load_texture(name, image, TextureOptions::LINEAR);
                State::Ready(Art { texture, color, second, ready: Instant::now() })
            }
            Err(e) => {
                log::debug!("artwork {}: {e:#}", key.0);
                State::Failed(Instant::now() + Duration::from_secs(30))
            }
        };
        if let Some(e) = cache.entries.lock().unwrap().get_mut(&key) {
            e.state = state;
        }
        cache.ctx.request_repaint();
    }
}

/// Spotify encodes the size in the image id; pick the smallest file that is large enough.
fn sized_url(url: &str, px: u32) -> String {
    const FAMILIES: [&[(u32, &str)]; 2] = [
        &[(64, "ab67616d00004851"), (300, "ab67616d00001e02"), (640, "ab67616d0000b273")],
        &[(160, "ab6761610000f178"), (320, "ab67616100005174"), (640, "ab6761610000e5eb")],
    ];
    for family in FAMILIES {
        if let Some((_, current)) = family.iter().find(|(_, id)| url.contains(id)) {
            // Tolerate slight upscaling rather than jump to a file four times the size.
            let best = family.iter().find(|(size, _)| size * 11 / 10 >= px).unwrap_or(&family[2]);
            return url.replace(current, best.1);
        }
    }
    url.to_string()
}

async fn fetch(http: &reqwest::Client, url: &str) -> anyhow::Result<Vec<u8>> {
    let name: String = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    // Long URLs differ at the end (mosaics), so keep the tail within the file name limit.
    let path = dir().join(&name[name.len().saturating_sub(200)..]);
    if let Ok(bytes) = tokio::fs::read(&path).await {
        return Ok(bytes);
    }
    let bytes = http.get(url).send().await?.error_for_status()?.bytes().await?.to_vec();
    if image::guess_format(&bytes).is_ok() {
        let _ = crate::store::write_atomic(&path, &bytes);
    }
    Ok(bytes)
}

async fn load(http: &reqwest::Client, key: &Key) -> anyhow::Result<(ColorImage, (Color32, Color32))> {
    let px = match key.1 {
        Variant::Pixels(px) | Variant::Whole(px) => px,
        Variant::Blur => 64,
    };
    let sized = sized_url(&key.0, px);
    let bytes = match fetch(http, &sized).await {
        Ok(b) => b,
        Err(_) if sized != key.0 => fetch(http, &key.0).await?,
        Err(e) => return Err(e),
    };
    let variant = key.1;
    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes)?.into_rgb8();
        let side = img.width().min(img.height());
        let (x, y) = ((img.width() - side) / 2, (img.height() - side) / 2);
        let square = image::imageops::crop_imm(&img, x, y, side, side).to_image();
        let color = palette(&square);
        if let Variant::Whole(px) = variant {
            let (w, h) = img.dimensions();
            let img = if px < w { image::imageops::resize(&img, px, (h * px / w).max(1), FilterType::Triangle) } else { img };
            let size = [img.width() as usize, img.height() as usize];
            return Ok((ColorImage::from_rgb(size, img.as_raw()), color));
        }
        let out = match variant {
            Variant::Pixels(px) if px < side => image::imageops::resize(&square, px, px, FilterType::Lanczos3),
            Variant::Pixels(_) | Variant::Whole(_) => square,
            Variant::Blur => {
                let small = image::imageops::resize(&square, 32, 32, FilterType::Triangle);
                let soft = image::imageops::blur(&small, 4.0);
                image::imageops::resize(&soft, 128, 128, FilterType::CatmullRom)
            }
        };
        let size = [out.width() as usize, out.height() as usize];
        Ok((ColorImage::from_rgb(size, out.as_raw()), color))
    })
    .await?
}

/// The most prominent colourful hue (or the average, for near-monochrome images) and a clearly
/// different companion to it.
fn palette(img: &image::RgbImage) -> (Color32, Color32) {
    const BINS: usize = 24;
    let small = image::imageops::thumbnail(img, 40, 40);
    let mut bins = [(0.0f32, [0.0f32; 3]); BINS];
    let mut avg = [0.0f32; 3];
    for p in small.pixels() {
        let c = Color32::from_rgb(p[0], p[1], p[2]);
        let h = Hsva::from(c);
        let rgb = [p[0] as f32, p[1] as f32, p[2] as f32];
        // Saturated mid-bright pixels define how a cover "feels"; near-black and white do not.
        let weight = h.s * h.s * (h.v * (1.35 - h.v)).max(0.0);
        let bin = &mut bins[((h.h * BINS as f32) as usize).min(BINS - 1)];
        bin.0 += weight;
        for i in 0..3 {
            bin.1[i] += rgb[i] * weight;
            avg[i] += rgb[i];
        }
    }
    let n = (small.width() * small.height()).max(1) as f32;
    let color = |c: [f32; 3]| Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8);
    let best = (0..BINS).max_by(|a, b| bins[*a].0.total_cmp(&bins[*b].0)).unwrap();
    if bins[best].0 / n <= 0.004 {
        let grey = color(avg.map(|v| v / n));
        return (grey, grey);
    }
    let of = |i: usize| color(bins[i].1.map(|v| v / bins[i].0));
    let distance = |i: usize| best.abs_diff(i).min(BINS - best.abs_diff(i));
    let other = (0..BINS)
        .filter(|&i| distance(i) >= 3 && bins[i].0 > bins[best].0 * 0.04)
        .max_by(|a, b| bins[*a].0.total_cmp(&bins[*b].0));
    let first = of(best);
    let second = other.map(of).unwrap_or_else(|| {
        let mut h = Hsva::from(first);
        h.h = (h.h + 0.11).fract();
        h.into()
    });
    (first, second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_fitting_file() {
        let url = "https://i.scdn.co/image/ab67616d0000b273d55cc116abf2fe8ab2e0d227";
        assert!(sized_url(url, 48).contains("ab67616d00004851"));
        assert!(sized_url(url, 200).contains("ab67616d00001e02"));
        assert!(sized_url(url, 900).contains("ab67616d0000b273"));
        assert_eq!(sized_url("https://mosaic.scdn.co/640/abc", 48), "https://mosaic.scdn.co/640/abc");
    }

    #[test]
    fn colourful_minority_beats_dark_background() {
        let mut img = image::RgbImage::from_pixel(100, 100, image::Rgb([12, 12, 14]));
        for y in 30..70 {
            for x in 30..70 {
                img.put_pixel(x, y, image::Rgb([220, 40, 40]));
            }
        }
        let (c, second) = palette(&img);
        assert!(c.r() > 150 && c.g() < 90, "{c:?}");
        assert_ne!(c, second);
        let (grey, _) = palette(&image::RgbImage::from_pixel(50, 50, image::Rgb([128, 128, 128])));
        assert_eq!((grey.r(), grey.g()), (128, 128));
    }
}
