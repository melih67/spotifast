//! The black area around the camera, brought to life: next to a notch or island it shows the cover and
//! the music moving, and it grows for a moment when the song changes, for messages, or when touched.
//! Phones without either get the same as a card that comes down from the top.

use std::time::{Duration, Instant};

use eframe::egui::{Area, Color32, Context, Id, Order, Pos2, Rect, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;

use super::phone::{self, Cutout, tick};
use super::text::{Weight::*, line};
use super::widgets::*;
use super::{App, touch};
use crate::model::{Command, Track};
use crate::theme::mix;

/// Room for the cover and the moving bars beside the camera; the clock and battery are further out
const EAR: f32 = 34.0;
const SONG: Duration = Duration::from_millis(4200);
const TOUCHED: Duration = Duration::from_secs(6);

#[derive(Default)]
pub(super) struct Island {
    grown: touch::Sheet,
    until: Option<Instant>,
    /// The song it last grew for
    song: String,
    /// Shown instead of the song
    note: Option<(String, bool)>,
}

impl Island {
    pub fn say(&mut self, text: &str, error: bool) {
        self.note = Some((text.to_string(), error));
        self.until = Some(Instant::now() + if error { Duration::from_secs(6) } else { Duration::from_millis(3000) });
    }

    /// Whether messages have a place here, on phones held upright.
    pub fn exists(ctx: &Context) -> bool {
        phone::insets(ctx)[1] > 0.0 || !matches!(phone::cutout(ctx), Cutout::None)
    }
}

impl App {
    pub(super) fn show_island(&mut self, ctx: &Context) {
        let screen = ctx.screen_rect();
        if screen.width() > screen.height() {
            return;
        }
        let track = self.current().cloned();
        let now = Instant::now();
        // Grow for a new song, but not for the one that was playing when the app was opened.
        if let Some(t) = track.as_ref().filter(|t| !t.title.is_empty() && t.uri != self.island.song) {
            let first = std::mem::replace(&mut self.island.song, t.uri.clone()).is_empty();
            if !first && !self.fullscreen && self.is_playing() {
                self.island.note = None;
                self.island.until = Some(now + SONG);
            }
        }
        let open = self.island.until.is_some_and(|until| until > now);
        if !open {
            self.island.until = None;
        }
        let k = self.island.grown.step(ctx, open);
        if k == 0.0 && !open {
            self.island.note = None;
        }
        if let Some(until) = self.island.until {
            ctx.request_repaint_after(until.saturating_duration_since(now));
        }

        // Behind the Now Playing view the ears would only repeat what it shows.
        let quiet = self.sheet.at > 0.02 || self.current().is_none() || !(self.is_playing() || k > 0.0);
        let ears = 1.0 - ctx.animate_bool_with_time(Id::new("ears"), quiet, 0.25);
        let [_, top, _, _] = phone::insets(ctx);
        let cx = screen.center().x;
        let around = |w: f32, y: f32, h: f32| Rect::from_min_size(Pos2::new(cx - w * 0.5, screen.top() + y), Vec2::new(w, h));
        let (small, radius) = match phone::cutout(ctx) {
            // The notch hangs from the edge of the screen; its rounding above does not show.
            Cutout::Notch { width, height } => {
                let r = around(width + 2.0 * EAR * ears, -20.0, 20.0 + height);
                (r, 17.0)
            }
            Cutout::Island { width, height, top } => (around(width + 2.0 * EAR * ears, top, height), height * 0.5),
            Cutout::None => (around(120.0, -50.0, 40.0), 20.0),
        };
        let note = self.island.note.is_some();
        let big = {
            let y = if small.top() < 0.0 && !matches!(phone::cutout(ctx), Cutout::None) { -20.0 } else { small.top().max(top + 4.0) };
            let content = if note { 46.0 } else { 92.0 };
            let w = (screen.width() - 16.0).min(420.0);
            let below = match phone::cutout(ctx) {
                Cutout::None => 0.0,
                Cutout::Notch { .. } => top - 8.0 - y,
                Cutout::Island { height, .. } => if note { height } else { 14.0 },
            };
            around(w, y, below + content + 6.0)
        };
        if k <= 0.0 && ears <= 0.01 {
            return;
        }
        let r = Rect::from_min_max(small.min.lerp(big.min, k), small.max.lerp(big.max, k));
        let round = egui_lerp(radius, 30.0, k);
        // Whoever touches something else is done with it.
        if !note && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p))) {
            self.island.until = None;
            ctx.request_repaint();
        }
        Area::new(Id::new("island")).order(Order::Foreground).fixed_pos(r.min).constrain(false).show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(r.size(), Sense::click());
            let p = ui.painter().with_clip_rect(screen);
            if k > 0.0 {
                shadow(&p, r, round, 40, (120.0 * k) as u8);
            }
            p.rect_filled(r, rounding(round), Color32::BLACK);
            let t = self.theme.on_artwork();
            let calm = 1.0 - (k * 2.5).min(1.0);
            if let Some(track) = track.as_ref().filter(|_| calm > 0.0 && ears > 0.3) {
                let y = small.max.y - (small.height().min(34.0)) * 0.5 - 1.0;
                let a = calm * ((ears - 0.3) / 0.7);
                ui.set_opacity(a);
                let art = Rect::from_center_size(Pos2::new(r.left() + EAR * 0.5 + 3.0, y), Vec2::splat(22.0));
                cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(5.0), false, &t);
                let color = track.cover.as_deref().and_then(crate::images::color).map_or(t.accent, |c| mix(c, Color32::WHITE, 0.35));
                self.animate |= self.is_playing();
                equalizer(ui.painter(), Pos2::new(r.right() - EAR * 0.5 - 3.0, y), fade(color, a), self.is_playing());
                ui.set_opacity(1.0);
            }
            let full = ((k - 0.45) / 0.55).clamp(0.0, 1.0);
            if full > 0.0 {
                ui.set_opacity(full);
                let h = if note { 46.0 } else { 92.0 };
                let area = Rect::from_min_max(Pos2::new(r.left(), r.bottom() - h - 4.0), Pos2::new(r.right(), r.bottom() - 4.0));
                let mut child = ui.new_child(eframe::egui::UiBuilder::new().max_rect(area));
                child.set_clip_rect(r.intersect(screen));
                match (&self.island.note.clone(), &track) {
                    (Some((text, error)), _) => {
                        let (ic, c) = if *error { (icon::WARNING_CIRCLE, t.danger) } else { (icon::CHECK_CIRCLE, t.accent) };
                        let l = line(text, 14.0, Medium, t.text).max(area.width() - 74.0);
                        let w = l.width(child.painter()) + 28.0;
                        let x = area.center().x - w * 0.5;
                        glyph(child.painter(), Pos2::new(x + 9.0, area.center().y), ic, 19.0, c, true);
                        l.left(child.painter(), Pos2::new(x + 28.0, area.center().y));
                    }
                    (None, Some(track)) => self.island_song(&mut child, area, track),
                    _ => {}
                }
                ui.set_opacity(1.0);
            }
            if let Some(d) = touch::drag_if(ui, Id::new("island"), r, touch::Axis::Y, |total| total < 0.0 || k < 0.5) {
                if d.up {
                    // Pushed back up, or pulled down to see more.
                    self.island.until = (d.total > 0.0).then(|| Instant::now() + TOUCHED);
                }
            }
            if resp.clicked() {
                tick();
                if k > 0.5 && !note {
                    self.island.until = None;
                    self.fullscreen = true;
                } else if track.is_some() {
                    self.island.note = None;
                    self.island.until = Some(Instant::now() + TOUCHED);
                }
            }
        });
    }

    fn island_song(&mut self, ui: &mut Ui, r: Rect, track: &Track) {
        let t = self.theme.on_artwork();
        let p = ui.painter().clone();
        let art = Rect::from_min_size(Pos2::new(r.left() + 16.0, r.top() + 8.0), Vec2::splat(58.0));
        cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(12.0), false, &t);
        let x = art.right() + 13.0;
        let w = r.right() - x - 132.0;
        let y = art.center().y;
        line(&track.title, 15.0, Semi, t.text).max(w).left(&p, Pos2::new(x, y - 10.0));
        line(&track.artist_line(), 13.0, Regular, t.sub).max(w).left(&p, Pos2::new(x, y + 10.0));
        let button = |ic, label, size: f32| {
            let mut b = IconButton::new(ic, label, t.text).size(size);
            b.fill = true;
            b
        };
        let toggle = if self.is_playing() { icon::PAUSE } else { icon::PLAY };
        let mut again = false;
        for (x, b, command) in [
            (116.0, button(icon::SKIP_BACK, "Previous", 21.0), Command::Prev),
            (72.0, button(toggle, "Play or pause", 28.0), Command::TogglePlay),
            (28.0, button(icon::SKIP_FORWARD, "Next", 21.0), Command::Next),
        ] {
            if b.show(ui, Pos2::new(r.right() - x, y), b.label, &t).clicked() {
                tick();
                match command {
                    Command::TogglePlay => self.toggle(),
                    other => self.send(other),
                }
                again = true;
            }
        }
        if again {
            self.island.until = Some(Instant::now() + TOUCHED);
        }
        let done = (self.position_ms() as f32 / track.duration_ms.max(1) as f32).min(1.0);
        let bar = Rect::from_min_max(Pos2::new(art.left() + 2.0, r.bottom() - 13.0), Pos2::new(r.right() - 18.0, r.bottom() - 10.0));
        p.rect_filled(bar, rounding(1.5), fade(t.text, 0.2));
        p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * done, 3.0)), rounding(1.5), t.text);
    }
}

fn egui_lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}
