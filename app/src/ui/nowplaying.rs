//! The full-window Now Playing view and synced lyrics.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Ui, UiBuilder, Vec2,
    epaint::RectShape,
};
use egui_phosphor::regular as icon;

use super::text::{self, Weight::*, line};
use super::widgets::{self, *};
use super::{App, Panel, touch};
use crate::images;
use crate::model::{Command, Track, Visual};
use crate::theme::mix;

/// How long a manual scroll suspends following along.
const FOLLOW_PAUSE: Duration = Duration::from_secs(4);
const CONTROLS_LINGER: Duration = Duration::from_millis(2600);

impl App {
    /// Lyrics for the current track, following playback when they are time-synced.
    pub(super) fn lyrics_view(&mut self, ui: &mut Ui, size: f32, pad: f32) {
        let t = self.theme;
        let rect = ui.max_rect();
        let Some(track) = self.current().cloned() else {
            line("Play something to see its lyrics.", 13.5, Regular, t.sub).center(ui.painter(), rect.center());
            return;
        };
        if self.lyrics_requested.insert(track.uri.clone()) {
            self.lyrics_active = None;
            self.send(Command::LoadLyrics(track.uri.clone()));
        }
        let lyrics = match self.lyrics.get(&track.uri) {
            None => return spinner(ui.painter(), rect.center(), 14.0, t.sub),
            Some(None) => {
                let p = ui.painter();
                glyph(p, rect.center() - Vec2::new(0.0, 30.0), icon::MICROPHONE_SLASH, 32.0, t.faint, false);
                line("No lyrics for this song", 14.0, Medium, t.sub).center(p, rect.center() + Vec2::new(0.0, 8.0));
                return;
            }
            Some(Some(l)) => l.clone(),
        };

        // Lines light up slightly early, which reads as being on time.
        let now = self.position_ms() + 180;
        let active = if lyrics.synced { lyrics.lines.iter().rposition(|l| l.0 <= now) } else { None };
        let touched = touch::is_down(ui.ctx()) || ui.input(|i| i.raw_scroll_delta.y != 0.0);
        if ui.rect_contains_pointer(rect) && touched {
            self.lyrics_touched = Some(Instant::now());
        }
        let follow = self.lyrics_touched.is_none_or(|at| at.elapsed() > FOLLOW_PAUSE);
        let moved = active != self.lyrics_active;
        if follow {
            self.lyrics_active = active;
        }
        if lyrics.synced && self.player.is_playing() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }

        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut seek = None;
        touch::scroll(("lyrics", &track.uri, size as i32)).in_sheet().show(ui, |ui| {
            ui.add_space(if lyrics.synced { rect.height() * 0.3 } else { 12.0 });
            for (i, (at, words)) in lyrics.lines.iter().enumerate() {
                let on = active == Some(i);
                let k = ui.ctx().animate_bool_with_time(ui.id().with((&track.uri, i)), on, 0.22);
                let rest = match active {
                    Some(a) if i < a => fade(t.text, 0.42),
                    _ if lyrics.synced => fade(t.text, 0.34),
                    _ => t.text,
                };
                let words = if words.is_empty() { "♪" } else { words };
                let galley =
                    ui.painter().layout(words.to_string(), text::font(size, Display), Color32::PLACEHOLDER, rect.width() - pad * 2.0);
                let (r, _) =
                    ui.allocate_exact_size(Vec2::new(rect.width(), galley.size().y + size * 0.72), Sense::hover());
                if on && moved && follow {
                    ui.scroll_to_rect(r, Some(Align::Center));
                }
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let mut color = mix(rest, t.text, k);
                if lyrics.synced {
                    let resp = ui.interact(r, ui.id().with(("line", i)), Sense::click());
                    if resp.hovered() {
                        color = mix(color, t.text, 0.6);
                    }
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        seek = Some(*at);
                    }
                }
                let at = Pos2::new(r.left() + pad, r.center().y - galley.size().y * 0.5);
                ui.painter().galley(at, galley, color);
            }
            if !lyrics.provider.is_empty() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(rect.width(), 60.0), Sense::hover());
                line(&format!("Lyrics provided by {}", lyrics.provider), 11.5, Regular, fade(t.text, 0.4))
                    .left(ui.painter(), Pos2::new(r.left() + pad, r.center().y));
            }
            ui.add_space(if lyrics.synced { rect.height() * 0.4 } else { 20.0 });
        });
        if let Some(ms) = seek {
            self.lyrics_touched = None;
            self.seek(ms);
        }
    }

    pub(super) fn now_playing(&mut self, ui: &mut Ui, open: f32) {
        let screen = ui.max_rect();
        // A sheet under a finger follows it exactly, and has its own easing otherwise.
        let away = if self.phone { 1.0 - open } else { (1.0 - open) * (1.0 - open) };
        let rect = screen.translate(Vec2::new(0.0, away * screen.height()));
        let mut ui = ui.new_child(UiBuilder::new().id_salt("now_playing").max_rect(rect));
        let ui = &mut ui;
        ui.interact(rect, ui.id().with("bg"), if self.phone { Sense::CLICK } else { Sense::CLICK | Sense::DRAG });

        let normal = self.theme;
        self.theme = normal.on_artwork();
        if self.phone {
            self.now_playing_phone(ui, rect);
            if let Some(d) = touch::drag_if(ui, ui.id().with("sheet"), rect, touch::Axis::Y, |total| total > 0.0) {
                let up = touch::Drag { moved: -d.moved, total: -d.total, speed: -d.speed, up: d.up };
                if let Some(open) = self.sheet.follow(up, screen.height()) {
                    self.fullscreen = open;
                }
            }
        } else {
            self.now_playing_contents(ui, rect);
        }
        self.theme = normal;
    }

    fn now_playing_contents(&mut self, ui: &mut Ui, rect: Rect) {
        let t = self.theme;
        let track = self.current().cloned();
        let visual = self.settings.visual;
        let playing = self.is_playing();
        let art = self.backdrop(ui, rect, track.as_ref());
        let body = Rect::from_min_max(
            Pos2::new(rect.left(), rect.top() + 64.0),
            Pos2::new(rect.right(), rect.bottom() - 116.0),
        );

        // Over a visual, the controls leave when the pointer rests.
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_down()) {
            self.pointer_moved = Instant::now();
        }
        let idle = visual != Visual::Lyrics && playing && self.pointer_moved.elapsed() > CONTROLS_LINGER;
        let controls = ctx.animate_bool_with_time(ui.id().with("controls"), !idle, 0.35);
        if idle {
            ctx.set_cursor_icon(CursorIcon::None);
        }

        match &track {
            None => widgets::message(ui, rect.center(), icon::MUSIC_NOTES, "Nothing playing", "Pick a song to start.", &t),
            Some(track) => {
                if self.lyrics_requested.insert(track.uri.clone()) {
                    self.send(Command::LoadLyrics(track.uri.clone()));
                }
                if visual == Visual::Lyrics {
                    self.cover_and_lyrics(ui, body, track);
                } else {
                    let colors = art.map_or((t.accent, t.text), |a| (a.color, a.second));
                    if self.visuals.step(playing) {
                        ctx.request_repaint();
                    }
                    self.stage(ui, rect, body, track, colors);
                }
            }
        }

        if controls <= 0.0 {
            return;
        }
        ui.set_opacity(controls);
        let p = ui.painter().clone();
        let y = rect.top() + 34.0;
        let close = IconButton::new(icon::CARET_DOWN, "Close (Esc)", t.text).size(22.0);
        if close.show(ui, Pos2::new(rect.left() + 36.0, y), "close", &t).clicked() {
            self.fullscreen = false;
        }
        let names = ["Lyrics", "Halo", "Spectrum", "Aurora"];
        if let Some(i) = segmented(ui, Pos2::new(rect.right() - 28.0, y), &names, visual as usize, "visual", &t) {
            self.settings.visual = Visual::ALL[i];
            self.settings_changed();
        }
        if let Some(c) = self.player.context.clone().filter(|c| !c.name.is_empty() && rect.width() > 1000.0) {
            line("Playing from", 11.5, Regular, t.sub).center(&p, Pos2::new(rect.center().x, y - 9.0));
            line(&c.name, 13.5, Semi, t.text).max(300.0).center(&p, Pos2::new(rect.center().x, y + 9.0));
        }
        let foot = Pos2::new(rect.center().x, rect.bottom() - 58.0);
        self.transport(ui, foot, (rect.width() * 0.5).clamp(320.0, 760.0));
        let left = self.volume(ui, Pos2::new(rect.right() - 36.0, foot.y), 100.0, "np_volume");
        let queue = IconButton::new(icon::QUEUE, "Queue", t.sub).size(19.0);
        if queue.show(ui, Pos2::new(left - 12.0, foot.y), "np_queue", &t).clicked() {
            self.fullscreen = false;
            self.panel = Some(Panel::Queue);
        }
        line(&self.player.quality_short(), 12.0, Medium, t.sub).left(&p, Pos2::new(rect.left() + 36.0, foot.y));
        ui.set_opacity(1.0);
    }

    /// The artwork, blurred and darkened, behind everything.
    pub(super) fn backdrop(&self, ui: &Ui, rect: Rect, track: Option<&Track>) -> Option<images::Art> {
        let p = ui.painter();
        p.rect_filled(rect, 0.0, self.theme.base);
        let art = track.and_then(|t| t.cover.as_deref()).and_then(images::blurred)?;
        // Crop the square backdrop to the window's aspect ratio.
        let (w, h) = (rect.width(), rect.height());
        let (u, v) = if w > h { (0.5, 0.5 * h / w) } else { (0.5 * w / h, 0.5) };
        let uv = Rect::from_min_max(Pos2::new(0.5 - u, 0.5 - v), Pos2::new(0.5 + u, 0.5 + v));
        // Visuals need a darker room.
        let strength = if self.settings.visual == Visual::Lyrics { 150.0 } else { 78.0 };
        let tint = Color32::from_white_alpha((strength * art.opacity(ui.ctx())) as u8);
        p.add(RectShape::filled(rect, 0.0, tint).with_texture(art.texture.id(), uv));
        widgets::gradient_v(p, rect, Color32::from_black_alpha(70), Color32::from_black_alpha(170));
        Some(art)
    }

    fn cover_and_lyrics(&mut self, ui: &mut Ui, body: Rect, track: &Track) {
        let t = self.theme;
        let has_lyrics = !matches!(self.lyrics.get(&track.uri), Some(None));
        let split = has_lyrics && body.width() > 980.0;
        let k = ui.ctx().animate_bool_with_time(ui.id().with("split"), split, 0.2);
        let cx = egui::lerp(body.center().x..=body.left() + body.width() * 0.29, k);
        let size = (body.height() - 118.0).min(body.width() * if split { 0.42 } else { 0.7 }).clamp(120.0, 620.0);
        let top = body.center().y - (size + 92.0) * 0.5;
        let art = Rect::from_min_size(Pos2::new(cx - size * 0.5, top), Vec2::splat(size));
        widgets::shadow(ui.painter(), art, 12.0, 60, 130);
        cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(12.0), false, &t);

        let title = line(&track.title, 27.0, Display, t.text).max(size - 44.0);
        if link(ui, Pos2::new(art.left(), art.bottom() + 38.0), title, "np_title", t.text).clicked() {
            self.open_uri(&track.album.uri);
        }
        self.artist_links(ui, Pos2::new(art.left(), art.bottom() + 70.0), size - 44.0, track, 15.5, t.sub);
        self.heart(ui, Pos2::new(art.right() - 14.0, art.bottom() + 40.0), &track.uri, 25.0, true);

        if split {
            let area = Rect::from_min_max(Pos2::new(body.left() + body.width() * 0.56, body.top()), body.max);
            let mut child = ui.new_child(UiBuilder::new().id_salt("np_lyrics").max_rect(area));
            child.set_clip_rect(area);
            self.lyrics_view(&mut child, (body.width() / 46.0).clamp(24.0, 38.0), 16.0);
        }
    }

    /// A visual with the song's title and the line being sung.
    pub(super) fn stage(&mut self, ui: &mut Ui, screen: Rect, body: Rect, track: &Track, colors: (Color32, Color32)) {
        let t = self.theme;
        let (cx, w) = (body.center().x, body.width() * 0.8);
        // Title, artists and lyric line
        const TEXT: f32 = 128.0;
        let picture = Rect::from_min_max(body.min, Pos2::new(body.right(), body.bottom() - TEXT));
        let mut title_y = picture.bottom() + 26.0;
        match self.settings.visual {
            Visual::Halo => {
                let radius = (picture.height() * 0.5 / 1.72).min(body.width() * 0.22);
                self.visuals.halo(ui, picture.center(), radius, track.cover.as_deref(), colors);
            }
            visual => {
                let size = (picture.height() * if visual == Visual::Aurora { 0.62 } else { 0.40 }).min(420.0);
                let mut center = Pos2::new(cx, picture.top() + size * 0.5 + 12.0);
                if visual == Visual::Aurora {
                    self.visuals.aurora(ui.painter(), screen, colors);
                    center.y = picture.center().y;
                } else {
                    title_y = center.y + size * 0.5 + 40.0;
                    let area = Rect::from_min_max(Pos2::new(screen.left(), title_y + 86.0), Pos2::new(screen.right(), body.bottom() + 24.0));
                    self.visuals.spectrum(ui.painter(), area, colors);
                }
                let art = Rect::from_center_size(center, Vec2::splat(size * (1.0 + 0.02 * self.visuals.frame.bass)));
                widgets::shadow(ui.painter(), art, 12.0, 60, 130);
                // Request one fixed size while the drawn size pulses.
                match track.cover.as_deref().and_then(|u| images::get(ui.ctx(), u, size)) {
                    Some(a) => {
                        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                        let tint = Color32::from_white_alpha((255.0 * a.opacity(ui.ctx())) as u8);
                        ui.painter().add(RectShape::filled(art, rounding(12.0), tint).with_texture(a.texture.id(), uv));
                    }
                    None => cover(ui, art, None, CoverShape::Rounded(12.0), false, &t),
                }
            }
        }

        let title = line(&track.title, 28.0, Display, t.text).max(w);
        let half = title.width(ui.painter()) * 0.5;
        if link(ui, Pos2::new(cx - half, title_y), title, "stage_title", t.text).clicked() {
            self.open_uri(&track.album.uri);
        }
        if !crate::os::is_tv() {
            self.heart(ui, Pos2::new(cx + half + 26.0, title_y), &track.uri, 22.0, true);
        }
        let half = line(&track.artist_line(), 15.5, Regular, t.sub).max(w).width(ui.painter()) * 0.5;
        self.artist_links(ui, Pos2::new(cx - half, title_y + 30.0), w, track, 15.5, t.sub);

        if let Some(Some(l)) = self.lyrics.get(&track.uri).filter(|_| self.is_playing()) {
            let now = self.position_ms() + 180;
            if let Some(i) = l.lines.iter().rposition(|l| l.0 <= now).filter(|_| l.synced) {
                let age = (now - l.lines[i].0) as f32 / 1000.0;
                let words = line(&l.lines[i].1, 18.0, Semi, fade(t.text, (age * 5.0).min(0.92))).max(w);
                words.center(ui.painter(), Pos2::new(cx, title_y + 66.0));
            }
        }
    }
}
