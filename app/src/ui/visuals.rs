//! Music-driven visuals for the Now Playing view, coloured from the artwork.

use std::f32::consts::{PI, TAU};
use std::time::Instant;

use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2, ecolor::Hsva};

use super::widgets::rounding;
use crate::images;
use crate::spectrum::{self, BANDS, Frame};
use crate::theme::mix;

struct Spark {
    pos: Vec2,
    velocity: Vec2,
    life: f32,
    size: f32,
    tint: f32,
}

pub struct Visuals {
    pub frame: Frame,
    last: Instant,
    /// Runs faster when the music is louder, so motion follows energy
    flow: f32,
    spin: f32,
    beats: u32,
    sparks: Vec<Spark>,
    peaks: [f32; BANDS],
    seed: u32,
}

impl Default for Visuals {
    fn default() -> Self {
        Self {
            frame: Frame::default(),
            last: Instant::now(),
            flow: 0.0,
            spin: 0.0,
            beats: 0,
            sparks: Vec::new(),
            peaks: [0.0; BANDS],
            seed: 0x9e37_79b9,
        }
    }
}

/// Light that adds to what is behind it instead of covering it.
fn glow(c: Color32, strength: f32) -> Color32 {
    let k = strength.clamp(0.0, 1.0);
    let f = |v: u8| (v as f32 * k) as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), 0)
}

/// Artwork colours raised to full brightness for use as light.
fn vivid(c: Color32) -> Color32 {
    let mut h = Hsva::from(c);
    h.v = 1.0;
    // Muted covers still have a character; exaggerate it, but leave true greys alone.
    if h.s > 0.12 {
        h.s = h.s.powf(0.4).clamp(0.72, 0.94);
    }
    h.into()
}

/// Band level at a fractional position 0..1.
fn at(bands: &[f32; BANDS], x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0) * (BANDS - 1) as f32;
    let i = (x as usize).min(BANDS - 2);
    let t = x - i as f32;
    let t = t * t * (3.0 - 2.0 * t);
    bands[i] + (bands[i + 1] - bands[i]) * t
}

impl Visuals {
    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32
    }

    /// Advance to now. Returns whether anything is still moving.
    pub fn step(&mut self, playing: bool) -> bool {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        self.frame = spectrum::frame();
        let f = self.frame;
        let energy = (f.bass + f.mid + f.treble) / 3.0;
        if playing {
            self.flow += dt * (0.25 + energy * 1.6);
            self.spin += dt * 0.22;
        }
        for (peak, band) in self.peaks.iter_mut().zip(f.bands) {
            *peak = (*peak - dt * 0.42).max(band);
        }
        for s in &mut self.sparks {
            s.pos += s.velocity * dt;
            s.velocity *= 1.0 - 0.9 * dt;
            s.life -= dt * 0.62;
        }
        self.sparks.retain(|s| s.life > 0.0);
        playing || energy > 0.004 || !self.sparks.is_empty()
    }

    /// Bars radiating from the round, slowly turning cover.
    pub fn halo(&mut self, ui: &Ui, center: Pos2, radius: f32, cover: Option<&str>, colors: (Color32, Color32)) {
        let p = ui.painter();
        let f = self.frame;
        let (a, b) = (vivid(colors.0), vivid(colors.1));
        let r = radius * (1.0 + 0.045 * f.bass + 0.02 * f.beat);
        disc(p, center, r * (2.1 + 0.5 * f.bass), glow(a, 0.10 + 0.26 * f.bass), Color32::TRANSPARENT);

        if self.beats != f.beats {
            self.beats = f.beats;
            for _ in 0..12 {
                let angle = self.random() * TAU;
                let dir = Vec2::angled(angle);
                let speed = radius * (0.5 + self.random() * 0.9);
                let (size, tint) = (1.2 + self.random() * 2.4, self.random());
                self.sparks.push(Spark { pos: dir * r * 1.05, velocity: dir * speed, life: 1.0, size, tint });
            }
        }
        for s in &self.sparks {
            let c = mix(a, b, s.tint);
            p.circle_filled(center + s.pos, s.size * 3.0 * s.life, glow(c, 0.16 * s.life));
            p.circle_filled(center + s.pos, s.size * s.life.sqrt(), glow(c, 0.9 * s.life));
        }

        // Bass at the bottom, treble at the top, mirrored left and right.
        let count = BANDS * 2;
        let inner = r + radius * 0.075;
        let width = (TAU * inner / count as f32 * 0.52).max(1.5);
        for i in 0..count {
            let side = if i < BANDS { 1.0 } else { -1.0 };
            let k = (i % BANDS) as f32 + 0.5;
            let level = f.bands[i % BANDS];
            let dir = Vec2::angled(PI * 0.5 - side * k / BANDS as f32 * PI);
            let from = center + dir * inner;
            let to = center + dir * (inner + radius * (0.025 + 0.62 * level));
            let c = mix(a, b, k / BANDS as f32);
            p.line_segment([from, to], Stroke::new(width * 3.2, glow(c, 0.05 + 0.13 * level)));
            let solid = mix(c, Color32::WHITE, 0.12 * level);
            p.line_segment([from, to], Stroke::new(width, solid));
            p.circle_filled(from, width * 0.5, solid);
            p.circle_filled(to, width * 0.5, solid);
        }

        // Turn the artwork by rotating its texture coordinates.
        p.circle_filled(center, r, Color32::from_rgb(20, 20, 22));
        if let Some(art) = cover.and_then(|url| images::get(ui.ctx(), url, radius * 2.0)) {
            const N: usize = 96;
            let mut m = Mesh::with_texture(art.texture.id());
            let tint = Color32::from_white_alpha((255.0 * art.opacity(ui.ctx())) as u8);
            let mut vertex = |offset: Vec2, uv: Vec2| {
                m.vertices.push(eframe::egui::epaint::Vertex {
                    pos: center + offset,
                    uv: Pos2::new(0.5, 0.5) + uv * 0.5,
                    color: tint,
                });
            };
            vertex(Vec2::ZERO, Vec2::ZERO);
            for i in 0..=N {
                let angle = i as f32 / N as f32 * TAU;
                vertex(Vec2::angled(angle) * r, Vec2::angled(angle - self.spin));
            }
            for i in 1..=N as u32 {
                m.add_triangle(0, i, i + 1);
            }
            p.add(Shape::mesh(m));
        }
        // The ring also hides the hard edge of the mesh.
        p.circle_stroke(center, r, Stroke::new(2.5_f32, mix(a, Color32::WHITE, 0.3 + 0.5 * f.beat)));
    }

    /// Mirrored spectrum rising from a baseline, with peak markers and a reflection.
    pub fn spectrum(&self, p: &Painter, area: Rect, colors: (Color32, Color32)) {
        let (a, b) = (vivid(colors.0), vivid(colors.1));
        let f = &self.frame;
        let half = ((area.width() * 0.5 / 13.0) as usize).clamp(24, 90);
        let step = area.width() * 0.5 / half as f32;
        let width = step * 0.62;
        let base = area.top() + area.height() * 0.8;
        let height = base - area.top();
        disc(p, Pos2::new(area.center().x, base), area.width() * 0.42, glow(a, 0.05 + 0.2 * f.bass), Color32::TRANSPARENT);
        for i in 0..half * 2 {
            let k = if i < half { half - 1 - i } else { i - half } as f32 / (half - 1) as f32;
            let level = at(&f.bands, k);
            let x = area.left() + (i as f32 + 0.5) * step;
            let bar = |top: f32, bottom: f32| {
                Rect::from_min_max(Pos2::new(x - width * 0.5, top), Pos2::new(x + width * 0.5, bottom))
            };
            let h = (height * level).max(width * 0.5);
            let c = mix(mix(a, b, k), Color32::WHITE, 0.1 * level);
            let r = rounding(width * 0.5);
            p.rect_filled(bar(base - h, base).expand(width * 0.55), rounding(width), glow(c, 0.10 * level));
            p.rect_filled(bar(base - h, base), r, c);
            // Reflection
            p.rect_filled(bar(base + 5.0, base + 5.0 + h * 0.22), r, glow(c, 0.16));
            let y = base - (height * at(&self.peaks, k)).max(width * 0.5) - 5.0;
            p.rect_filled(bar(y - 2.5, y), rounding(1.0), super::widgets::fade(c, 0.6));
        }
    }

    /// Slow curtains of light that swell where the spectrum does.
    pub fn aurora(&self, p: &Painter, area: Rect, colors: (Color32, Color32)) {
        const LAYERS: usize = 5;
        const N: usize = 72;
        let f = &self.frame;
        let (a, b) = (vivid(colors.0), vivid(colors.1));
        for layer in 0..LAYERS {
            let l = layer as f32 / (LAYERS - 1) as f32;
            let drive = [f.bass, f.bass, f.mid, f.mid, f.treble][layer];
            let c = mix(a, b, l);
            let t = self.flow * (0.55 + 0.25 * l) + layer as f32 * 1.7;
            let mut m = Mesh::default();
            for i in 0..=N {
                let x = i as f32 / N as f32;
                let wave = (x * 5.1 + t).sin() * 0.5 + (x * 9.7 - t * 0.7).sin() * 0.3 + (x * 2.3 + t * 0.4).sin() * 0.6;
                // Each layer listens to a different stretch of the spectrum as it crosses the screen.
                let local = at(&f.bands, (x * 0.45 + l * 0.55).fract());
                let y = area.top() + area.height() * (0.40 + 0.26 * l + wave * (0.07 + 0.09 * drive));
                let up = area.height() * (0.10 + 0.34 * local + 0.10 * drive);
                let down = area.height() * (0.05 + 0.06 * drive);
                let edge = (x * PI).sin().powf(0.5);
                let light = (0.13 + 0.34 * drive + 0.22 * local) * edge;
                let px = area.left() + x * area.width();
                m.colored_vertex(Pos2::new(px, y - up), Color32::TRANSPARENT);
                m.colored_vertex(Pos2::new(px, y - up * 0.35), glow(c, light * 0.34));
                m.colored_vertex(Pos2::new(px, y), glow(mix(c, Color32::WHITE, 0.25 * local), light));
                m.colored_vertex(Pos2::new(px, y + down), Color32::TRANSPARENT);
            }
            for i in 0..N as u32 {
                for row in 0..3 {
                    let v = i * 4 + row;
                    m.add_triangle(v, v + 1, v + 4);
                    m.add_triangle(v + 1, v + 5, v + 4);
                }
            }
            p.add(Shape::mesh(m));
        }
    }
}

/// A soft round light.
fn disc(p: &Painter, center: Pos2, radius: f32, inner: Color32, outer: Color32) {
    const N: u32 = 48;
    let mut m = Mesh::default();
    m.colored_vertex(center, inner);
    // A middle ring bends the falloff; a straight one shows its edge.
    for (scale, color) in [(0.5, mix(inner, outer, 0.68)), (1.0, outer)] {
        for i in 0..N {
            m.colored_vertex(center + Vec2::angled(i as f32 / N as f32 * TAU) * radius * scale, color);
        }
    }
    for i in 0..N {
        let j = (i + 1) % N;
        m.add_triangle(0, 1 + i, 1 + j);
        m.add_triangle(1 + i, 1 + N + i, 1 + j);
        m.add_triangle(1 + j, 1 + N + i, 1 + N + j);
    }
    p.add(Shape::mesh(m));
}
