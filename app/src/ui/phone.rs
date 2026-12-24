//! The layout for phones, signing in with a code, and steering with a TV remote.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{
    self, Color32, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;

use super::text::{Weight::*, line};
use super::widgets::{self, *};
use super::{App, Panel, View, shell};
use crate::model::{Command, Track, Visual};
use crate::theme::mix;
use crate::{images, os, remote};

/// Below this width the phone layout is used; computers never get this narrow.
const PHONE_WIDTH: f32 = 700.0;
const TABS: f32 = 58.0;
const MINI: f32 = 62.0;

static PHONE: AtomicBool = AtomicBool::new(false);

/// Page margin.
pub fn pad() -> f32 {
    if PHONE.load(Ordering::Relaxed) { 16.0 } else { 28.0 }
}

/// Whether the app is used with fingers, which cannot hover and scroll by dragging.
pub fn touch() -> bool {
    remote::enabled() && !os::is_tv()
}

/// Start here with a TV remote, when it is nowhere else yet.
pub fn focus_first(ui: &Ui, resp: &egui::Response) {
    if os::is_tv() && ui.memory(|m| m.focused().is_none()) {
        resp.request_focus();
    }
}

impl App {
    /// Choose between the layouts; returns the part of the screen that is free to use.
    pub(super) fn fit(&mut self, ctx: &egui::Context) -> Rect {
        let [left, top, right, bottom] = os::insets(ctx);
        let screen = ctx.screen_rect();
        self.phone = screen.width() < PHONE_WIDTH;
        PHONE.store(self.phone, Ordering::Relaxed);
        // Wide screens show the library in the sidebar instead.
        if !self.phone && self.view == View::Library {
            self.view = View::Home;
        }
        Rect::from_min_max(screen.min + Vec2::new(left, top), screen.max - Vec2::new(right, bottom))
    }

    pub(super) fn phone_layout(&mut self, ui: &mut Ui, area: Rect) {
        let t = self.theme;
        ui.painter().rect_filled(ui.max_rect(), 0.0, t.base);
        let tabs = Rect::from_min_max(Pos2::new(area.left(), area.bottom() - TABS), area.max);
        let mut bottom = tabs.top();
        let mut mini = None;
        if self.current().is_some() {
            bottom -= MINI + 6.0;
            mini = Some(Rect::from_min_max(Pos2::new(area.left() + 8.0, bottom + 3.0), Pos2::new(area.right() - 8.0, tabs.top() - 3.0)));
        }
        let mut top = area.top();
        let mut region = |ui: &mut Ui, name: &str, rect: Rect, f: &mut dyn FnMut(&mut Self, &mut Ui)| {
            let mut child = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
            child.set_clip_rect(rect.intersect(ui.clip_rect()));
            f(self, &mut child);
        };
        let header = Rect::from_min_size(area.min, Vec2::new(area.width(), 56.0));
        region(ui, "header", header, &mut |a, ui| {
            if a.phone_header(ui) {
                top += 56.0;
            }
        });
        let content = Rect::from_min_max(Pos2::new(area.left(), top), Pos2::new(area.right(), bottom));
        region(ui, "content", content, &mut |a, ui| {
            ui.painter().rect_filled(content, 0.0, t.surface);
            match a.panel {
                Some(_) => a.side_panel(ui),
                None => a.content(ui),
            }
        });
        if let Some(rect) = mini {
            region(ui, "mini", rect, &mut |a, ui| a.mini_player(ui));
        }
        region(ui, "tabs", tabs, &mut |a, ui| a.tab_bar(ui));
    }

    /// Back button and search field. False when the view does without a header.
    fn phone_header(&mut self, ui: &mut Ui) -> bool {
        let t = self.theme;
        let r = ui.max_rect();
        if self.panel.is_some() {
            return false;
        }
        match &self.view {
            View::Search => {
                let field = r.shrink2(Vec2::new(16.0, 6.0));
                self.search_field(ui, field);
                true
            }
            View::Page(_) => {
                let b = IconButton::new(icon::ARROW_LEFT, "Back", t.text).size(22.0);
                if b.show(ui, Pos2::new(r.left() + 28.0, r.center().y), "back", &t).clicked() {
                    self.go_back();
                }
                true
            }
            View::Library => {
                line("Your Library", 24.0, Display, t.text).left(ui.painter(), Pos2::new(r.left() + 16.0, r.center().y));
                true
            }
            _ => false,
        }
    }

    pub(super) fn search_field(&mut self, ui: &mut Ui, field: Rect) {
        let t = self.theme;
        let f = Field { icon: icon::MAGNIFYING_GLASS, hint: "Search songs, artists, albums", size: 15.0, bg: t.raised };
        let mut value = std::mem::take(&mut self.search.text);
        let resp = text_field(ui, field, shell::search_id(), &mut value, f, &t);
        self.search.text = value;
        if resp.changed() {
            self.search.edited = Some(std::time::Instant::now());
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.submit_search(true);
        }
    }

    /// What Android's back button and the arrow in the header do. False when there is nowhere to go.
    pub(super) fn go_back(&mut self) -> bool {
        if self.menu.take().is_some() || self.panel.take().is_some() || std::mem::take(&mut self.fullscreen) {
            return true;
        }
        if !self.back.is_empty() {
            self.navigate(false);
            return true;
        }
        if self.view != View::Home {
            self.view = View::Home;
            return true;
        }
        false
    }

    fn tab_bar(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let r = ui.max_rect();
        let tabs = [
            ("Home", icon::HOUSE, View::Home),
            ("Search", icon::MAGNIFYING_GLASS, View::Search),
            ("Library", icon::STACK, View::Library),
            ("Settings", icon::GEAR_SIX, View::Settings),
        ];
        let w = r.width() / tabs.len() as f32;
        for (i, (label, ic, view)) in tabs.into_iter().enumerate() {
            let cell = Rect::from_min_size(r.min + Vec2::new(i as f32 * w, 0.0), Vec2::new(w, r.height()));
            let resp = hit(ui, cell, label, label);
            let on = self.view == view && self.panel.is_none();
            let c = if on { t.text } else { t.sub };
            glyph(ui.painter(), Pos2::new(cell.center().x, cell.top() + 21.0), ic, 24.0, c, on);
            line(label, 10.5, Medium, c).center(ui.painter(), Pos2::new(cell.center().x, cell.top() + 43.0));
            if resp.clicked() {
                self.panel = None;
                self.open(view);
            }
        }
    }

    fn mini_player(&mut self, ui: &mut Ui) {
        let Some(track) = self.current().cloned() else { return };
        let t = self.theme;
        let r = ui.max_rect();
        let p = ui.painter().clone();
        let color = track.cover.as_deref().and_then(images::color).map_or(t.raised, |c| mix(t.wash(c), t.raised, 0.35));
        p.rect_filled(r, rounding(10.0), color);
        let open = hit(ui, r, "open", "Open Now Playing");
        let art = Rect::from_min_size(r.min + Vec2::splat(8.0), Vec2::splat(r.height() - 16.0));
        cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(5.0), false, &t);
        let y = r.center().y;
        let x = art.right() + 11.0;
        let w = r.right() - x - 104.0;
        line(&track.title, 14.0, Semi, t.text).max(w).left(&p, Pos2::new(x, y - 9.5));
        line(&track.artist_line(), 12.5, Regular, mix(t.sub, t.text, 0.55)).max(w).left(&p, Pos2::new(x, y + 9.5));
        self.heart(ui, Pos2::new(r.right() - 74.0, y), &track.uri, 22.0, true);
        let ic = if self.is_playing() { icon::PAUSE } else { icon::PLAY };
        let mut b = IconButton::new(ic, "Play or pause", t.text).size(25.0);
        b.fill = true;
        let toggle = b.show(ui, Pos2::new(r.right() - 30.0, y), "toggle", &t);
        let done = self.position_ms() as f32 / track.duration_ms.max(1) as f32;
        let bar = Rect::from_min_max(Pos2::new(r.left() + 10.0, r.bottom() - 2.5), Pos2::new(r.right() - 10.0, r.bottom() - 0.5));
        p.rect_filled(bar, rounding(1.0), fade(t.text, 0.18));
        p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * done.min(1.0), 2.0)), rounding(1.0), t.text);
        if toggle.clicked() {
            self.send(Command::TogglePlay);
        } else if open.clicked() {
            self.fullscreen = true;
        }
    }

    // ───────────── now playing ─────────────

    pub(super) fn now_playing_phone(&mut self, ui: &mut Ui, rect: Rect) {
        let t = self.theme;
        let [_, inset_top, _, inset_bottom] = os::insets(ui.ctx());
        let track = self.current().cloned();
        let art = self.backdrop(ui, rect, track.as_ref());
        let side = 24.0;
        let y = rect.top() + inset_top + 30.0;
        let p = ui.painter().clone();

        if let Some(track) = &track {
            if self.lyrics_requested.insert(track.uri.clone()) {
                self.send(Command::LoadLyrics(track.uri.clone()));
            }
            let foot = rect.bottom() - inset_bottom;
            let title_y = foot - 236.0;
            let picture = Rect::from_min_max(Pos2::new(rect.left(), y + 36.0), Pos2::new(rect.right(), title_y - 34.0));
            let colors = art.map_or((t.accent, t.text), |a| (a.color, a.second));
            self.phone_picture(ui, rect, picture, track, colors);

            // Title
            let w = rect.width() - side * 2.0 - 46.0;
            let left = rect.left() + side;
            let title = line(&track.title, 23.0, Display, t.text).max(w);
            if link(ui, Pos2::new(left, title_y), title, "ph_title", t.text).clicked() {
                self.open_uri(&track.album.uri);
                self.fullscreen = false;
            }
            self.artist_links(ui, Pos2::new(left, title_y + 28.0), w, track, 16.0, t.sub);
            self.heart(ui, Pos2::new(rect.right() - side - 13.0, title_y + 12.0), &track.uri, 27.0, true);

            // Controls
            let bar = Rect::from_min_max(Pos2::new(left, title_y + 54.0), Pos2::new(rect.right() - side, title_y + 78.0));
            self.seek_bar(ui, bar, true);
            let scale = ((rect.width() - 80.0) / 240.0).clamp(1.2, 1.6);
            self.transport_buttons(ui, Pos2::new(rect.center().x, title_y + 138.0), scale);

            // Where it plays, lyrics and queue
            let low = foot - 28.0;
            let ids: Vec<&str> = self.devices.iter().map(|d| d.name.as_str()).collect();
            let name = if ids.len() == 1 { ids[0].to_string() } else { "Devices".to_string() };
            let l = line(&name, 13.0, Medium, t.sub).max(rect.width() * 0.45);
            let hit_area = Rect::from_min_size(Pos2::new(left - 6.0, low - 20.0), Vec2::new(l.width(&p) + 40.0, 40.0));
            glyph(&p, Pos2::new(left + 9.0, low), icon::DEVICES, 20.0, t.sub, false);
            l.left(&p, Pos2::new(left + 27.0, low));
            if hit(ui, hit_area, "devices", "Choose a device").clicked() {
                self.open_device_menu(Pos2::new(left, low - 20.0));
            }
            let words = IconButton::new(icon::MICROPHONE_STAGE, "Lyrics", t.sub).size(22.0).on(self.words, t.accent);
            if words.show(ui, Pos2::new(rect.right() - side - 56.0, low), "ph_lyrics", &t).clicked() {
                self.words = !self.words;
            }
            let queue = IconButton::new(icon::QUEUE, "Queue", t.sub).size(22.0);
            if queue.show(ui, Pos2::new(rect.right() - side - 10.0, low), "ph_queue", &t).clicked() {
                self.fullscreen = false;
                self.panel = Some(Panel::Queue);
            }
        } else {
            widgets::message(ui, rect.center(), icon::MUSIC_NOTES, "Nothing playing", "Pick a song to start.", &t);
        }

        let close = IconButton::new(icon::CARET_DOWN, "Close", t.text).size(24.0);
        if close.show(ui, Pos2::new(rect.left() + 30.0, y), "ph_close", &t).clicked() {
            self.fullscreen = false;
        }
        let names = ["Cover", "Halo", "Spectrum", "Aurora"];
        let visual = self.settings.visual as usize;
        if let Some(i) = segmented(ui, Pos2::new(rect.right() - 16.0, y), &names, visual, "ph_visual", &t) {
            self.settings.visual = Visual::ALL[i];
            self.words = false;
            self.settings_changed();
        }
    }

    /// The upper part: cover, visual or lyrics.
    fn phone_picture(&mut self, ui: &mut Ui, screen: Rect, r: Rect, track: &Track, colors: (Color32, Color32)) {
        let t = self.theme;
        if self.words {
            let mut child = ui.new_child(UiBuilder::new().id_salt("ph_words").max_rect(r));
            child.set_clip_rect(r);
            self.lyrics_view(&mut child, 25.0, 24.0);
            return;
        }
        let visual = self.settings.visual;
        if visual != Visual::Lyrics && self.visuals.step(self.is_playing()) {
            ui.ctx().request_repaint();
        }
        let mut size = (r.width() - 48.0).min(r.height());
        let mut center = r.center();
        match visual {
            Visual::Lyrics => {}
            Visual::Halo => {
                let radius = (r.width() * 0.29).min(r.height() * 0.29);
                self.visuals.halo(ui, center, radius, track.cover.as_deref(), colors);
                return;
            }
            Visual::Aurora => {
                self.visuals.aurora(ui.painter(), screen, colors);
                size *= 0.72;
            }
            Visual::Spectrum => {
                size *= 0.7;
                center.y = r.top() + size * 0.5 + 6.0;
                let area = Rect::from_min_max(Pos2::new(r.left(), center.y + size * 0.5 + 10.0), Pos2::new(r.right(), r.bottom() + 14.0));
                self.visuals.spectrum(ui.painter(), area, colors);
            }
        }
        let art = Rect::from_center_size(center, Vec2::splat(size));
        widgets::shadow(ui.painter(), art, 12.0, 50, 130);
        cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(12.0), false, &t);
    }

    // ───────────── signing in with a code ─────────────

    /// Shown instead of the sign-in button once Spotify has given out a code.
    pub(super) fn pairing_code(&mut self, ui: &mut Ui) -> bool {
        let Some(pairing) = self.pairing_code.clone() else { return false };
        let t = self.theme;
        let c = ui.max_rect().center();
        let p = ui.painter().clone();
        let wide = !self.phone;
        // A white margin is part of the QR code; phones do not find it without.
        let side = 190.0;
        let at = if wide { Pos2::new(c.x - 190.0, c.y) } else { Pos2::new(c.x, c.y - 90.0) };
        let square = Rect::from_center_size(at, Vec2::splat(side));
        p.rect_filled(square, rounding(12.0), Color32::WHITE);
        if let Ok(code) = qrcode::QrCode::new(pairing.link.as_bytes()) {
            let n = code.width();
            let cell = (side - 28.0) / n as f32;
            for (i, dark) in code.to_colors().into_iter().enumerate() {
                if dark == qrcode::Color::Dark {
                    let min = square.min + Vec2::new(14.0 + (i % n) as f32 * cell, 14.0 + (i / n) as f32 * cell);
                    p.rect_filled(Rect::from_min_size(min, Vec2::splat(cell + 0.3)), 0.0, Color32::BLACK);
                }
            }
        }
        let x = if wide { c.x + 90.0 } else { c.x };
        let y = if wide { c.y - 62.0 } else { c.y + 40.0 };
        line("Sign in to Spotify", 22.0, Display, t.text).center(&p, Pos2::new(x, y));
        line(&format!("Go to {} and enter", pairing.address), 14.0, Regular, t.sub).center(&p, Pos2::new(x, y + 32.0));
        line(&pairing.code, 38.0, Display, t.accent).center(&p, Pos2::new(x, y + 74.0));
        let label = if os::is_tv() { "Get a new code" } else { "Open in browser" };
        let w = line(label, 13.0, Semi, t.text).width(&p) + 32.0;
        let resp = button(ui, Pos2::new(x + w * 0.5, y + 126.0), label, true, &t);
        focus_first(ui, &resp);
        if resp.clicked() {
            if os::is_tv() {
                self.send(Command::Login);
            } else {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&pairing.link));
            }
        }
        true
    }

    // ───────────── TV remote ─────────────

    /// egui moves the focus with the arrows, but only from something that has it already.
    pub(super) fn tv_input(ctx: &egui::Context, input: &mut egui::RawInput) {
        if ctx.memory(|m| m.focused()).is_some() {
            return;
        }
        for event in &mut input.events {
            if let egui::Event::Key { key, .. } = event {
                if matches!(key, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight) {
                    *key = Key::Tab;
                }
            }
        }
    }

    /// Arrows move between everything that can be pressed, OK presses it.
    pub(super) fn tv_keys(&mut self, ctx: &egui::Context) {
        let focused = ctx.memory(|m| m.focused());
        // Without the pointer, playback is the only thing OK can mean here.
        if self.fullscreen && focused.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            self.send(Command::TogglePlay);
        }
    }

    /// Outline what the remote is on.
    pub(super) fn tv_focus(&self, ctx: &egui::Context) {
        let Some(id) = ctx.memory(|m| m.focused()) else { return };
        let Some(resp) = ctx.read_response(id) else { return };
        if ctx.data(|d| d.get_temp(editing())) == Some(id) {
            return; // Text fields draw a border of their own.
        }
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("tv_focus")));
        let r = resp.rect.expand(3.0);
        p.rect_stroke(r, rounding((r.height() * 0.5).min(10.0)), Stroke::new(2.5_f32, self.theme.text), StrokeKind::Outside);
    }

    /// The library as a page of its own.
    pub(super) fn library_view(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        ui.allocate_rect(rect, Sense::hover());
        self.library_section(ui, rect, rect.top() + 4.0, false);
    }
}
