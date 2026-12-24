//! The full-window Now Playing view and synced lyrics.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CursorIcon, Pos2, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2,
    epaint::RectShape,
};
use egui_phosphor::regular as icon;

use super::text::{self, Weight::*, line};
use super::widgets::{self, *};
use super::{App, Panel};
use crate::images;
use crate::model::Command;
use crate::theme::{PRESETS, Theme, mix};

/// How long a manual scroll suspends following along.
const FOLLOW_PAUSE: Duration = Duration::from_secs(4);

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
        if ui.rect_contains_pointer(rect) && ui.input(|i| i.raw_scroll_delta.y != 0.0) {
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
        ScrollArea::vertical().id_salt(("lyrics", &track.uri, size as i32)).auto_shrink([false, false]).show(ui, |ui| {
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
        let rect = screen.translate(Vec2::new(0.0, (1.0 - open) * (1.0 - open) * screen.height()));
        let mut ui = ui.new_child(UiBuilder::new().id_salt("now_playing").max_rect(rect));
        let ui = &mut ui;
        ui.interact(rect, ui.id().with("bg"), Sense::click_and_drag());

        // Always dark: it sits on darkened artwork whatever the theme.
        let normal = self.theme;
        self.theme = Theme {
            base: Color32::from_rgb(12, 12, 13),
            sub: Color32::from_white_alpha(175),
            faint: Color32::from_white_alpha(110),
            line: Color32::from_white_alpha(50),
            accent: if normal.dark { normal.accent } else { Color32::WHITE },
            ..PRESETS.iter().copied().find(|t| t.id == "graphite").unwrap_or(PRESETS[0])
        };
        self.now_playing_contents(ui, rect);
        self.theme = normal;
    }

    fn now_playing_contents(&mut self, ui: &mut Ui, rect: Rect) {
        let t = self.theme;
        let track = self.current().cloned();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, t.base);
        if let Some(art) = track.as_ref().and_then(|t| t.cover.as_deref()).and_then(images::blurred) {
            // Crop the square backdrop to the window's aspect ratio.
            let (w, h) = (rect.width(), rect.height());
            let (u, v) = if w > h { (0.5, 0.5 * h / w) } else { (0.5 * w / h, 0.5) };
            let uv = Rect::from_min_max(Pos2::new(0.5 - u, 0.5 - v), Pos2::new(0.5 + u, 0.5 + v));
            let tint = Color32::from_white_alpha((150.0 * art.opacity(ui.ctx())) as u8);
            p.add(RectShape::filled(rect, 0.0, tint).with_texture(art.texture.id(), uv));
            widgets::gradient_v(&p, rect, Color32::from_black_alpha(70), Color32::from_black_alpha(170));
        }

        let y = rect.top() + 34.0;
        let close = IconButton::new(icon::CARET_DOWN, "Close (Esc)", t.text).size(22.0);
        if close.show(ui, Pos2::new(rect.left() + 36.0, y), "close", &t).clicked() {
            self.fullscreen = false;
        }
        if let Some(c) = self.player.context.clone().filter(|c| !c.name.is_empty()) {
            line("Playing from", 11.5, Regular, t.sub).center(&p, Pos2::new(rect.center().x, y - 9.0));
            line(&c.name, 13.5, Semi, t.text).max(400.0).center(&p, Pos2::new(rect.center().x, y + 9.0));
        }
        let Some(track) = track else {
            widgets::message(ui, rect.center(), icon::MUSIC_NOTES, "Nothing playing", "Pick a song to start.", &t);
            return;
        };

        if self.lyrics_requested.insert(track.uri.clone()) {
            self.send(Command::LoadLyrics(track.uri.clone()));
        }
        let has_lyrics = !matches!(self.lyrics.get(&track.uri), Some(None));
        let split = has_lyrics && rect.width() > 980.0;
        let k = ui.ctx().animate_bool_with_time(ui.id().with("split"), split, 0.2);
        let body = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 64.0), Pos2::new(rect.right(), rect.bottom() - 116.0));
        let cx = egui::lerp(body.center().x..=body.left() + body.width() * 0.29, k);
        let size = (body.height() - 118.0).min(body.width() * if split { 0.42 } else { 0.7 }).clamp(120.0, 620.0);
        let top = body.center().y - (size + 92.0) * 0.5;
        let art = Rect::from_min_size(Pos2::new(cx - size * 0.5, top), Vec2::splat(size));
        widgets::shadow(&p, art, 12.0, 60, 130);
        cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(12.0), false, &t);

        let title = line(&track.title, 27.0, Display, t.text).max(size - 44.0);
        let r = link(ui, Pos2::new(art.left(), art.bottom() + 38.0), title, "np_title", t.text);
        if r.clicked() {
            self.open_uri(&track.album.uri);
            self.fullscreen = false;
        }
        self.artist_links(ui, Pos2::new(art.left(), art.bottom() + 70.0), size - 44.0, &track, 15.5, t.sub);
        self.heart(ui, Pos2::new(art.right() - 14.0, art.bottom() + 40.0), &track.uri, 25.0, true);

        if split {
            let area = Rect::from_min_max(Pos2::new(body.left() + body.width() * 0.56, body.top()), body.max);
            let mut child = ui.new_child(UiBuilder::new().id_salt("np_lyrics").max_rect(area));
            child.set_clip_rect(area);
            self.lyrics_view(&mut child, (rect.width() / 46.0).clamp(24.0, 38.0), 16.0);
        }

        let foot = Pos2::new(rect.center().x, rect.bottom() - 58.0);
        self.transport(ui, foot, (rect.width() * 0.5).clamp(320.0, 760.0));
        let left = self.volume(ui, Pos2::new(rect.right() - 36.0, foot.y), 100.0, "np_volume");
        let queue = IconButton::new(icon::QUEUE, "Queue", t.sub).size(19.0);
        if queue.show(ui, Pos2::new(left - 12.0, foot.y), "np_queue", &t).clicked() {
            self.fullscreen = false;
            self.panel = Some(Panel::Queue);
        }
        let quality = self.player.quality_short();
        line(&quality, 12.0, Medium, t.sub).left(&p, Pos2::new(rect.left() + 36.0, foot.y));
    }
}
