//! The frame around the content: sidebar, top bar, player bar, side panel, menus and toasts.

use std::time::Instant;

use eframe::egui::{
    self, Area, Id, Order, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, ViewportCommand,
};
use egui_phosphor::regular as icon;

use super::text::{self, Weight::*, line};
use super::widgets::{self, *};
use super::{phone, App, Menu, MenuTarget, Panel, TOP_BAR, View};
use crate::model::{Card, Command, Kind, Repeat, Status, Track};
use crate::theme::mix;

pub fn search_id() -> Id {
    Id::new("global_search")
}

fn hint(ctx: &egui::Context, right: Pos2, text: &str, app: &App, ui: &Ui) {
    if ctx.memory(|m| m.has_focus(search_id())) {
        return;
    }
    let t = &app.theme;
    let l = line(text, 11.0, Medium, t.faint);
    let w = l.width(ui.painter()) + 12.0;
    let r = Rect::from_min_size(Pos2::new(right.x - w, right.y - 10.0), Vec2::new(w, 20.0));
    ui.painter().rect_stroke(r, rounding(5.0), Stroke::new(1.0_f32, t.line), StrokeKind::Inside);
    l.center(ui.painter(), r.center());
}

/// A right click anywhere in the area, including on links and buttons inside it.
fn context_clicked(ui: &Ui, resp: &egui::Response) -> bool {
    resp.secondary_clicked() || (ui.input(|i| i.pointer.secondary_clicked()) && ui.rect_contains_pointer(resp.rect))
}

impl App {
    // ───────────── top bar ─────────────

    pub(super) fn top_bar(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let t = self.theme;
        let y = rect.center().y;
        let ctx = ui.ctx().clone();

        // The empty parts of the bar move the window.
        if !self.settings.system_titlebar {
            let drag = ui.interact(rect, ui.id().with("titlebar"), Sense::CLICK | Sense::DRAG);
            if drag.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if drag.double_clicked() {
                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
            }
        }

        let mut x = rect.left() + 18.0;
        let nav = |ui: &Ui, x: f32, icon, label, on, id| {
            IconButton::new(icon, label, t.sub).size(18.0).enabled(on).show(ui, Pos2::new(x, y), id, &t)
        };
        if nav(ui, x, icon::CARET_LEFT, "Back", !self.back.is_empty(), "back").clicked() {
            self.navigate(false);
        }
        x += 34.0;
        if nav(ui, x, icon::CARET_RIGHT, "Forward", !self.forward.is_empty(), "forward").clicked() {
            self.navigate(true);
        }
        x += 30.0;

        // Window controls and settings, from the right edge
        let mut right = rect.right() - 24.0;
        if !self.settings.system_titlebar && !crate::remote::enabled() && !crate::os::NATIVE_BUTTONS {
            let button = |ui: &Ui, x: f32, icon, label| {
                IconButton::new(icon, label, t.sub).size(16.0).show(ui, Pos2::new(x, y), label, &t).clicked()
            };
            if button(ui, right, icon::X, "Close") {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            let (i, l) = if max { (icon::CORNERS_IN, "Restore") } else { (icon::SQUARE, "Maximize") };
            if button(ui, right - 34.0, i, l) {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
            }
            if button(ui, right - 68.0, icon::MINUS, "Minimize") {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            right -= 98.0;
            ui.painter().vline(right, y - 9.0..=y + 9.0, Stroke::new(1.0_f32, t.line));
            right -= 24.0;
        }
        let gear = IconButton::new(icon::GEAR_SIX, "Settings", t.sub).on(self.view == View::Settings, t.accent);
        if gear.show(ui, Pos2::new(right, y), "settings", &t).clicked() {
            self.open(View::Settings);
        }
        right -= 28.0;

        if self.session_error.is_some() {
            let l = line("Offline", 12.0, Medium, t.danger);
            let w = l.width(ui.painter()) + 38.0;
            let r = Rect::from_min_size(Pos2::new(right - w, y - 14.0), Vec2::new(w, 28.0));
            let resp = hit(ui, r, "offline", "Library offline, retry");
            ui.painter().rect_filled(r, rounding(14.0), fade(t.danger, 0.14));
            glyph(ui.painter(), Pos2::new(r.left() + 16.0, y), icon::CLOUD_SLASH, 14.0, t.danger, false);
            l.left(ui.painter(), Pos2::new(r.left() + 28.0, y));
            let why = self.session_error.clone().unwrap_or_default();
            if tooltip(resp, &format!("{why}. Click to retry."), &t).clicked() {
                self.send(Command::ReloadLibrary);
            }
            right -= w + 12.0;
        }

        let w = (right - x - 16.0).min(440.0);
        let field = Rect::from_min_size(Pos2::new(x, y - 20.0), Vec2::new(w, 40.0));
        let f = Field { icon: icon::MAGNIFYING_GLASS, hint: "Search songs, artists, albums", size: 13.5, bg: t.raised };
        let mut value = std::mem::take(&mut self.search.text);
        let resp = text_field(ui, field, search_id(), &mut value, f, &t);
        self.search.text = value;
        if self.search.text.is_empty() && !crate::remote::enabled() {
            hint(&ctx, Pos2::new(field.right() - 12.0, y), &super::keys("Ctrl K"), self, ui);
        }
        if resp.changed() {
            self.search.edited = Some(Instant::now());
        }
        if resp.gained_focus() && self.view != View::Search {
            self.open(View::Search);
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            self.submit_search(true);
        }
    }

    // ───────────── sidebar ─────────────

    pub(super) fn sidebar(&mut self, ui: &mut Ui, compact: bool) {
        let rect = ui.max_rect();
        let t = self.theme;
        let p = ui.painter().clone();

        // Brand, leaving room for buttons drawn by the system
        let native = crate::os::NATIVE_BUTTONS;
        let x = if compact { rect.center().x } else { rect.left() + if native { 100.0 } else { 33.0 } };
        let mark = Rect::from_center_size(Pos2::new(x, rect.top() + TOP_BAR * 0.5), Vec2::splat(32.0));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        if !(native && compact) {
            p.image(self.logo[0].id(), mark, uv, t.accent);
            p.image(self.logo[1].id(), mark, uv, t.on_accent);
        }
        if !compact {
            line("Spotifast", 17.0, Display, t.text).left(&p, Pos2::new(mark.right() + 11.0, mark.center().y));
        }

        let mut y = rect.top() + TOP_BAR + 2.0;
        for (label, ic, view) in
            [("Home", icon::HOUSE, View::Home), ("Search", icon::MAGNIFYING_GLASS, View::Search)]
        {
            let row = Rect::from_min_size(Pos2::new(rect.left() + 10.0, y), Vec2::new(rect.width() - 20.0, 40.0));
            let resp = hit(ui, row, label, label);
            let active = self.view == view;
            let c = mix(if active { t.text } else { t.sub }, t.text, hover_t(ui, &resp));
            if active {
                p.rect_filled(row, rounding(8.0), t.raised);
            }
            let cx = if compact { row.center().x } else { row.left() + 23.0 };
            glyph(&p, Pos2::new(cx, row.center().y), ic, 21.0, c, active);
            if !compact {
                line(label, 14.0, Semi, c).left(&p, Pos2::new(row.left() + 47.0, row.center().y));
            }
            if resp.clicked() {
                self.open(view.clone());
                if view == View::Search {
                    ui.memory_mut(|m| m.request_focus(search_id()));
                }
            }
            y += 42.0;
        }
        y += 14.0;

        self.library_section(ui, rect, y, compact);
    }

    /// The library: heading, tabs, filter and list, from `y` down.
    pub(super) fn library_section(&mut self, ui: &mut Ui, rect: Rect, mut y: f32, compact: bool) {
        let t = self.theme;
        let p = ui.painter().clone();
        if compact {
            p.hline(rect.left() + 20.0..=rect.right() - 20.0, y - 6.0, Stroke::new(1.0_f32, t.line));
        } else {
            let cy = y + 10.0;
            if !self.phone {
                line("Your Library", 13.0, Semi, t.sub).left(&p, Pos2::new(rect.left() + 20.0, cy));
                let b = IconButton::new(icon::SIDEBAR_SIMPLE, "Collapse sidebar", t.faint).size(16.0);
                if b.show(ui, Pos2::new(rect.right() - 25.0, cy), "collapse", &t).clicked() {
                    self.settings.compact_sidebar = true;
                    self.settings_changed();
                }
                y += 30.0;
            }
            let labels = ["Playlists", "Albums", "Artists"];
            if let Some(i) = chips(ui, Pos2::new(rect.left() + 16.0, y + 15.0), &labels, self.library_tab, &t) {
                self.library_tab = i;
            }
            y += 40.0;
            let field = Rect::from_min_size(Pos2::new(rect.left() + 14.0, y), Vec2::new(rect.width() - 28.0, 32.0));
            let f = Field { icon: icon::FUNNEL_SIMPLE, hint: "Filter", size: 12.5, bg: t.base };
            let mut value = std::mem::take(&mut self.library_filter);
            text_field(ui, field, Id::new("library_filter"), &mut value, f, &t);
            self.library_filter = value;
            y += 38.0;
        }

        let library = self.library.clone();
        let (tab, filter) =
            if compact { (0, String::new()) } else { (self.library_tab, self.library_filter.to_lowercase()) };
        let mut cards: Vec<Card> = Vec::new();
        if tab == 0 {
            if let Some(uri) = &self.liked_uri {
                cards.push(Card {
                    uri: uri.clone(),
                    kind: Kind::Liked,
                    name: "Liked Songs".into(),
                    count: self.pages.get(uri).map(|p| p.tracks.len() as u32).unwrap_or(0),
                    ..Default::default()
                });
            }
        }
        cards.extend([&library.playlists, &library.albums, &library.artists][tab].iter().cloned());
        cards.retain(|c| filter.is_empty() || c.name.to_lowercase().contains(&filter));

        let area = Rect::from_min_max(Pos2::new(rect.left(), y), rect.max);
        if cards.is_empty() {
            let msg = match (filter.is_empty(), library.username.is_empty(), tab) {
                (false, ..) => "No matches",
                (_, true, _) if self.session_error.is_some() => "Library unavailable",
                (_, true, _) => "Loading…",
                (.., 1) => "No saved albums",
                (.., 2) => "No followed artists",
                _ => "No playlists yet",
            };
            line(msg, 12.5, Regular, t.faint).max(rect.width() - 30.0).left(&p, Pos2::new(rect.left() + 20.0, y + 20.0));
            return;
        }
        let row_h = if compact { 58.0 } else { 56.0 };
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("library").max_rect(area));
        ui.set_clip_rect(area);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ScrollArea::vertical().id_salt(("library", tab)).auto_shrink([false, false]).drag_to_scroll(phone::touch()).show_rows(
            &mut ui,
            row_h,
            cards.len(),
            |ui, range| {
                for c in &cards[range] {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
                    self.library_row(ui, r, c, compact);
                }
            },
        );
    }

    fn library_row(&mut self, ui: &Ui, r: Rect, c: &Card, compact: bool) {
        let t = self.theme;
        let row = r.shrink2(Vec2::new(10.0, 1.0));
        let resp = hit(ui, row, &c.uri, &c.name);
        let p = ui.painter();
        let open = self.view == View::Page(c.uri.clone());
        let h = hover_t(ui, &resp);
        if open || h > 0.0 {
            p.rect_filled(row, rounding(8.0), if open { t.raised } else { fade(t.raised, h * 0.8) });
        }
        let art_x = if compact { row.center().x - 22.0 } else { row.left() + 7.0 };
        let art = Rect::from_min_size(Pos2::new(art_x, row.center().y - 21.0), Vec2::splat(42.0));
        let shape = if c.kind == Kind::Artist { CoverShape::Circle } else { CoverShape::Rounded(5.0) };
        cover(ui, art, c.cover.as_deref(), shape, c.kind == Kind::Liked, &t);
        let live = self.is_context(&c.uri);
        if !compact {
            let x = art.right() + 11.0;
            let w = row.right() - x - if live { 32.0 } else { 8.0 };
            let name = if live { t.accent } else { t.text };
            line(&c.name, 13.5, Medium, name).max(w).left(p, Pos2::new(x, row.center().y - 9.0));
            let sub = match c.kind {
                Kind::Artist => "Artist".to_string(),
                Kind::Liked => text::count(c.count as usize, "song"),
                Kind::Album => c.subtitle.clone(),
                Kind::Playlist if c.count == 0 => c.subtitle.clone(),
                Kind::Playlist => format!("{} • {}", c.subtitle, text::count(c.count as usize, "song")),
            };
            line(&sub, 12.0, Regular, t.sub).max(w).left(p, Pos2::new(x, row.center().y + 9.5));
            if live {
                let playing = self.is_playing();
                self.animate |= playing;
                equalizer(p, Pos2::new(row.right() - 18.0, row.center().y), t.accent, playing);
            }
        }
        if resp.clicked() {
            self.open_uri(&c.uri);
        }
        if resp.double_clicked() {
            self.play_context(&c.uri);
        }
        self.card_menu(ui, &resp, c);
        if compact {
            tooltip(resp, &c.name, &t);
        }
    }

    // ───────────── player bar ─────────────

    pub(super) fn player_bar(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let t = self.theme;
        let p = ui.painter().clone();
        let y = rect.center().y;
        let side = ((rect.width() - 560.0) * 0.5).clamp(200.0, 420.0);

        // Track
        let art = Rect::from_min_size(Pos2::new(rect.left() + 14.0, y - 29.0), Vec2::splat(58.0));
        if let Some(track) = self.current().cloned() {
            cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(6.0), false, &t);
            let resp = hit(ui, art, "art", "Open Now Playing");
            let h = hover_t(ui, &resp);
            if h > 0.0 {
                p.rect_filled(art, rounding(6.0), egui::Color32::from_black_alpha((130.0 * h) as u8));
                glyph(&p, art.center(), icon::ARROWS_OUT_SIMPLE, 20.0, fade(egui::Color32::WHITE, h), false);
            }
            if tooltip(resp, "Now Playing (F11)", &t).clicked() {
                self.fullscreen = true;
            }
            let x = art.right() + 13.0;
            let w = rect.left() + side - x - 34.0;
            let title = line(&track.title, 14.0, Semi, t.text).max(w);
            let tw = title.width(&p);
            let resp = link(ui, Pos2::new(x, y - 10.0), title, "title", t.text);
            if resp.clicked() {
                self.open_uri(&track.album.uri);
            }
            self.track_menu(ui, &resp, &track, None);
            self.artist_links(ui, Pos2::new(x, y + 10.5), w, &track, 12.5, t.sub);
            let sub_w = line(&track.artist_line(), 12.5, Regular, t.sub).max(w).width(&p);
            self.heart(ui, Pos2::new(x + tw.max(sub_w).min(w) + 22.0, y), &track.uri, 19.0, true);
        } else {
            p.rect_filled(art, rounding(6.0), t.raised);
            glyph(&p, art.center(), icon::MUSIC_NOTES, 22.0, t.faint, false);
            let x = art.right() + 13.0;
            let (a, b) = match (self.player.connected, self.engine_error.is_some()) {
                (_, true) => ("Audio engine stopped", "Open Home for details"),
                (false, _) if !crate::remote::enabled() => ("Starting the audio engine…", "This takes a moment"),
                _ => ("Nothing playing", "Pick a song to start"),
            };
            line(a, 14.0, Semi, t.text).max(side - 90.0).left(&p, Pos2::new(x, y - 10.0));
            line(b, 12.5, Regular, t.sub).max(side - 90.0).left(&p, Pos2::new(x, y + 10.5));
        }

        self.transport(ui, Pos2::new(rect.center().x, y), (rect.width() - side * 2.0 - 40.0).clamp(240.0, 620.0));

        // Volume and panels, from the right edge
        let mut x = rect.right() - 22.0;
        let full = IconButton::new(icon::ARROWS_OUT_SIMPLE, "Now Playing", t.sub).size(18.0);
        if full.show(ui, Pos2::new(x - 4.0, y), "full", &t).clicked() {
            self.fullscreen = true;
        }
        x -= 30.0;
        x = self.volume(ui, Pos2::new(x, y), 92.0, "volume");
        for (panel, ic, label) in
            [(Panel::Queue, icon::QUEUE, "Queue"), (Panel::Lyrics, icon::MICROPHONE_STAGE, "Lyrics")]
        {
            let b = IconButton::new(ic, label, t.sub).size(19.0).on(self.panel == Some(panel), t.accent);
            if b.show(ui, Pos2::new(x - 14.0, y), label, &t).clicked() {
                self.toggle_panel(panel);
            }
            x -= 36.0;
        }
        if crate::remote::enabled() {
            let b = IconButton::new(icon::DEVICES, "Choose a device", t.sub).size(19.0);
            if b.show(ui, Pos2::new(x - 14.0, y), "devices", &t).clicked() {
                self.open_device_menu(Pos2::new(x - 120.0, y - 24.0));
            }
        }
        if self.settings.show_quality && rect.width() > 1150.0 && self.current().is_some() {
            self.quality_pill(ui, Pos2::new(x - 6.0, y));
        }
    }

    fn quality_pill(&self, ui: &Ui, right: Pos2) {
        let label = self.player.quality_short();
        if label.is_empty() {
            return;
        }
        let t = self.theme;
        let c = if self.player.is_lossless() { t.accent } else { t.sub };
        let l = line(&label, 11.0, Semi, c);
        let w = l.width(ui.painter()) + 18.0;
        let r = Rect::from_min_size(Pos2::new(right.x - w, right.y - 11.0), Vec2::new(w, 22.0));
        ui.painter().rect_filled(r, rounding(6.0), fade(c, 0.12));
        l.center(ui.painter(), r.center());
    }

    /// Volume slider ending at `right`; returns the left edge.
    pub(super) fn volume(&mut self, ui: &Ui, right: Pos2, w: f32, id: &str) -> f32 {
        let t = self.theme;
        let bar = Rect::from_min_max(Pos2::new(right.x - w, right.y - 12.0), Pos2::new(right.x, right.y + 12.0));
        let out = slider(ui, bar, id, self.player.volume as f32 / 100.0, "Volume", &t);
        if let Some(v) = out.value {
            self.set_volume((v * 100.0).round() as u8);
        }
        let ic = match self.player.volume {
            0 => icon::SPEAKER_SIMPLE_X,
            1..=33 => icon::SPEAKER_SIMPLE_NONE,
            34..=66 => icon::SPEAKER_SIMPLE_LOW,
            _ => icon::SPEAKER_SIMPLE_HIGH,
        };
        let c = Pos2::new(bar.left() - 22.0, right.y);
        let mute = IconButton::new(ic, if self.player.volume == 0 { "Unmute" } else { "Mute" }, t.sub).size(19.0);
        if mute.show(ui, c, (id, "mute"), &t).clicked() {
            self.toggle_mute();
        }
        let wheel_area = bar.expand2(Vec2::new(40.0, 14.0));
        if ui.rect_contains_pointer(wheel_area) {
            let dy = ui.input(|i| i.raw_scroll_delta.y);
            if dy != 0.0 {
                self.set_volume((self.player.volume as i32 + if dy > 0.0 { 4 } else { -4 }).clamp(0, 100) as u8);
            }
        }
        tooltip(out.resp, &format!("Volume {}%", self.player.volume), &t);
        c.x - 18.0
    }

    /// Transport buttons above a seek bar.
    pub(super) fn transport(&mut self, ui: &Ui, center: Pos2, width: f32) {
        self.transport_buttons(ui, center - Vec2::new(0.0, 13.0), 1.0);
        let half = width * 0.5 - 46.0;
        let y = center.y + 23.0;
        self.seek_bar(ui, Rect::from_min_max(Pos2::new(center.x - half, y - 9.0), Pos2::new(center.x + half, y + 9.0)), false);
    }

    pub(super) fn transport_buttons(&mut self, ui: &Ui, center: Pos2, scale: f32) {
        let t = self.theme;
        let has = self.current().is_some();
        let at = |dx: f32| Pos2::new(center.x + dx * scale, center.y);

        let b = IconButton::new(icon::SHUFFLE, "Shuffle", t.sub).size(18.0 * scale).enabled(has);
        let b = if self.player.shuffle { IconButton { color: t.accent, ..b } } else { b };
        if b.show(ui, at(-100.0), "shuffle", &t).clicked() {
            self.toggle_shuffle();
        }
        let mut b = IconButton::new(icon::SKIP_BACK, "Previous", t.text).size(20.0 * scale).enabled(has);
        b.fill = true;
        if b.show(ui, at(-54.0), "prev", &t).clicked() {
            self.send(Command::Prev);
        }
        if self.pending.is_some() || self.player.status == Status::Buffering {
            spinner(ui.painter(), at(0.0), 22.5 * scale, t.text);
        }
        let colors = if has { (t.text, t.base) } else { (t.hover, t.faint) };
        if play_button(ui, at(0.0), 38.0 * scale, self.is_playing(), "play", colors).clicked() && has {
            self.send(Command::TogglePlay);
        }
        let mut b = IconButton::new(icon::SKIP_FORWARD, "Next", t.text).size(20.0 * scale).enabled(has);
        b.fill = true;
        if b.show(ui, at(54.0), "next", &t).clicked() {
            self.send(Command::Next);
        }
        let (ic, label) = match self.player.repeat {
            Repeat::Off => (icon::REPEAT, "Repeat"),
            Repeat::Context => (icon::REPEAT, "Repeat all"),
            Repeat::Track => (icon::REPEAT_ONCE, "Repeat one"),
        };
        let color = if self.player.repeat == Repeat::Off { t.sub } else { t.accent };
        if IconButton::new(ic, label, color).size(18.0 * scale).enabled(has).show(ui, at(100.0), "repeat", &t).clicked() {
            self.cycle_repeat();
        }

    }

    /// Seek bar with the times beside it, or `below` it.
    pub(super) fn seek_bar(&mut self, ui: &Ui, bar: Rect, below: bool) {
        let t = self.theme;
        let has = self.current().is_some();
        let dur = self.current().map(|t| t.duration_ms).unwrap_or(0);
        let y = bar.center().y;
        let pos = self.position_ms();
        let out = slider(ui, bar, "seek", if dur > 0 { pos as f32 / dur as f32 } else { 0.0 }, "Position", &t);
        let mut shown = pos;
        if let Some(v) = out.value.filter(|_| dur > 0) {
            shown = (v as f64 * dur as f64) as u64;
            // Only commit on release: Soloist would otherwise stutter through every step.
            if out.resp.drag_stopped() || out.resp.clicked() {
                self.seek(shown);
            }
        }
        let p = ui.painter();
        let c = if has { t.sub } else { t.faint };
        if below {
            line(&text::time(shown), 12.0, Num, c).left(p, Pos2::new(bar.left(), y + 20.0));
            line(&text::time(dur), 12.0, Num, c).right(p, Pos2::new(bar.right(), y + 20.0));
            return;
        }
        line(&text::time(shown), 11.5, Num, c).right(p, Pos2::new(bar.left() - 10.0, y));
        line(&text::time(dur), 11.5, Num, c).left(p, Pos2::new(bar.right() + 10.0, y));
    }

    /// Heart button; when `subtle` an unsaved track shows only an outline.
    pub(super) fn heart(&mut self, ui: &Ui, center: Pos2, uri: &str, size: f32, subtle: bool) {
        if !uri.starts_with("spotify:track:") || (!subtle && !self.liked.contains(uri)) {
            return;
        }
        let t = self.theme;
        let liked = self.liked.contains(uri);
        let label = if liked { "Remove from Liked Songs" } else { "Save to Liked Songs" };
        let b = IconButton::new(icon::HEART, label, t.sub).size(size).on(liked, t.accent);
        if b.show(ui, center, ("heart", uri), &t).clicked() {
            self.toggle_like(uri);
        }
    }

    /// Comma-separated artist names, each opening its artist page.
    pub(super) fn artist_links(&mut self, ui: &Ui, left: Pos2, max: f32, track: &Track, size: f32, color: egui::Color32) {
        let t = self.theme;
        let mut x = left.x;
        let right = left.x + max;
        for (i, a) in track.artists.iter().enumerate() {
            if i > 0 {
                x += line(", ", size, Regular, color).left(ui.painter(), Pos2::new(x, left.y));
            }
            if x >= right - 12.0 {
                break;
            }
            let l = line(&a.name, size, Regular, color).max(right - x);
            if a.uri.is_empty() {
                x += l.left(ui.painter(), Pos2::new(x, left.y));
                continue;
            }
            let r = link(ui, Pos2::new(x, left.y), l, ("artist", &track.uri, i, left.x as i32, left.y as i32), t.text);
            if r.clicked() {
                self.open_uri(&a.uri);
            }
            x = r.rect.right();
        }
    }

    // ───────────── side panel ─────────────

    pub(super) fn side_panel(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let t = self.theme;
        let Some(panel) = self.panel else { return };
        let y = rect.top() + 30.0;
        let tabs = ["Queue", "Lyrics"];
        if let Some(i) = chips(ui, Pos2::new(rect.left() + 16.0, y), &tabs, panel as usize, &t) {
            self.panel = Some([Panel::Queue, Panel::Lyrics][i]);
        }
        let close = IconButton::new(icon::X, "Close panel", t.sub).size(16.0);
        if close.show(ui, Pos2::new(rect.right() - 24.0, y), "close", &t).clicked() {
            self.panel = None;
        }
        let body = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 56.0), rect.max);
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("body").max_rect(body));
        ui.set_clip_rect(body);
        match panel {
            Panel::Queue => self.queue_list(&mut ui),
            Panel::Lyrics => self.lyrics_view(&mut ui, 19.0, 20.0),
        }
    }

    fn queue_list(&mut self, ui: &mut Ui) {
        let t = self.theme;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let queue = self.queue.clone();
        ScrollArea::vertical().id_salt("queue").auto_shrink([false, false]).drag_to_scroll(phone::touch()).show(ui, |ui| {
            let heading = |ui: &mut Ui, label: &str| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::hover());
                line(label, 13.0, Semi, t.text)
                    .max(r.width() - 32.0)
                    .left(ui.painter(), Pos2::new(r.left() + 16.0, r.center().y + 3.0));
            };
            if let Some(track) = self.current().cloned() {
                heading(ui, "Now playing");
                self.queue_row(ui, &track, "current", None);
            }
            let from = self.player.context.as_ref().map(|c| c.name.clone()).filter(|n| !n.is_empty());
            let mut last = String::new();
            for (i, e) in queue.iter().enumerate() {
                if e.source != last {
                    last = e.source.clone();
                    match last.as_str() {
                        "queue" => heading(ui, "Next in queue"),
                        "autoplay" => heading(ui, "Recommended next"),
                        _ => heading(ui, &from.as_ref().map_or("Next up".into(), |n| format!("Next from {n}"))),
                    }
                }
                self.queue_row(ui, &e.track, &format!("{i}{}", e.uid), Some(&e.uid));
            }
            if queue.is_empty() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 60.0), Sense::hover());
                line("Songs you queue appear here.", 13.0, Regular, t.sub)
                    .left(ui.painter(), Pos2::new(r.left() + 16.0, r.center().y));
            }
            ui.add_space(12.0);
        });
    }

    /// `uid` is set for upcoming entries, which can be skipped to.
    fn queue_row(&mut self, ui: &mut Ui, track: &Track, id: &str, uid: Option<&str>) {
        let t = self.theme;
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::hover());
        if !ui.is_rect_visible(r) {
            return;
        }
        let row = r.shrink2(Vec2::new(8.0, 0.0));
        let resp = hit(ui, row, ("queue", id), &track.title);
        let h = hover_t(ui, &resp);
        let p = ui.painter();
        p.rect_filled(row, rounding(8.0), fade(t.raised, h));
        let art = Rect::from_min_size(Pos2::new(row.left() + 8.0, row.center().y - 20.0), Vec2::splat(40.0));
        cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(4.0), false, &t);
        if h > 0.0 && uid.is_some() {
            p.rect_filled(art, rounding(4.0), egui::Color32::from_black_alpha((130.0 * h) as u8));
            glyph(p, art.center(), icon::PLAY, 16.0, fade(egui::Color32::WHITE, h), true);
        }
        let x = art.right() + 11.0;
        let w = row.right() - x - 10.0;
        let c = if uid.is_none() { t.accent } else { t.text };
        line(&track.title, 13.5, Medium, c).max(w).left(p, Pos2::new(x, row.center().y - 9.0));
        line(&track.artist_line(), 12.0, Regular, t.sub).max(w).left(p, Pos2::new(x, row.center().y + 9.5));
        if let Some(uid) = uid.filter(|_| resp.clicked()) {
            self.pending = Some((track.clone(), Instant::now()));
            self.send(Command::SkipTo { uri: track.uri.clone(), uid: uid.to_string() });
        }
        self.track_menu(ui, &resp, track, None);
    }

    // ───────────── menus ─────────────

    pub(super) fn track_menu(&mut self, ui: &Ui, resp: &egui::Response, track: &Track, context: Option<&str>) {
        if context_clicked(ui, resp) {
            let pos = ui.input(|i| i.pointer.interact_pos()).unwrap_or(resp.rect.left_bottom());
            self.open_track_menu(pos, track, context);
        }
    }

    pub(super) fn open_track_menu(&mut self, pos: Pos2, track: &Track, context: Option<&str>) {
        let target = MenuTarget::Track { track: track.clone(), context: context.map(str::to_string) };
        self.menu = Some(Menu { pos, target, opened: Instant::now() });
    }

    pub(super) fn card_menu(&mut self, ui: &Ui, resp: &egui::Response, card: &Card) {
        if context_clicked(ui, resp) {
            let pos = ui.input(|i| i.pointer.interact_pos()).unwrap_or(resp.rect.left_bottom());
            self.menu = Some(Menu { pos, target: MenuTarget::Card(card.clone()), opened: Instant::now() });
        }
    }

    pub(super) fn show_menu(&mut self, ctx: &egui::Context) {
        let Some(menu) = self.menu.take() else { return };
        let t = self.theme;

        type Act = Box<dyn FnOnce(&mut App)>;
        let mut items: Vec<Option<(&str, String, Act)>> = Vec::new();
        let mut item = |icon, label: &str, act: Act| items.push(Some((icon, label.to_string(), act)));
        let link_of = |uri: &str| {
            let mut parts = uri.split(':').skip(1);
            format!("https://open.spotify.com/{}/{}", parts.next().unwrap_or(""), parts.next().unwrap_or(""))
        };
        let copy = |uri: &str| -> Act {
            let (url, ctx) = (link_of(uri), ctx.clone());
            Box::new(move |a| {
                ctx.copy_text(url);
                a.toast("Link copied", false);
            })
        };
        match &menu.target {
            MenuTarget::Devices => {
                for d in &self.devices {
                    let id = d.id.clone();
                    item(icon::SPEAKER_HIGH, &d.name, Box::new(move |a| a.send(Command::Transfer(id))));
                }
                if self.devices.is_empty() {
                    let ctx = ctx.clone();
                    item(icon::ARROW_SQUARE_OUT, "Open the Spotify app", Box::new(move |_| {
                        ctx.open_url(egui::OpenUrl::new_tab("https://open.spotify.com"));
                    }));
                }
            }
            MenuTarget::Track { track, context } => {
                let tr = track.clone();
                let cx = context.clone();
                item(icon::PLAY, "Play", Box::new(move |a| a.play_track(&tr, cx.as_deref())));
                let uri = track.uri.clone();
                item(icon::QUEUE, "Add to queue", Box::new(move |a| a.send(Command::AddToQueue(vec![uri]))));
                let uri = track.uri.clone();
                let label = if self.liked.contains(&uri) { "Remove from Liked Songs" } else { "Save to Liked Songs" };
                item(icon::HEART, label, Box::new(move |a| a.toggle_like(&uri)));
                let uri = track.uri.clone();
                item(icon::BROADCAST, "Start song radio", Box::new(move |a| a.send(Command::PlayRadio(uri))));
                items.push(None);
                for artist in track.artists.iter().filter(|a| !a.uri.is_empty()).take(3) {
                    let uri = artist.uri.clone();
                    let label = if track.artists.len() == 1 { "Go to artist".into() } else { format!("Go to {}", artist.name) };
                    items.push(Some((icon::USER, label, Box::new(move |a| a.open_uri(&uri)))));
                }
                if !track.album.uri.is_empty() {
                    let uri = track.album.uri.clone();
                    items.push(Some((icon::VINYL_RECORD, "Go to album".into(), Box::new(move |a| a.open_uri(&uri)))));
                }
                items.push(None);
                items.push(Some((icon::LINK, "Copy song link".into(), copy(&track.uri))));
            }
            MenuTarget::Card(card) => {
                let uri = card.uri.clone();
                item(icon::PLAY, "Play", Box::new(move |a| a.send(Command::Play { context: uri, track: None })));
                if card.kind != Kind::Artist {
                    let uri = card.uri.clone();
                    item(icon::SHUFFLE, "Shuffle play", Box::new(move |a| a.send(Command::PlayShuffled(uri))));
                }
                let uri = card.uri.clone();
                item(icon::ARROW_RIGHT, "Open", Box::new(move |a| a.open_uri(&uri)));
                if let Some(page) = self.pages.get(&card.uri).filter(|p| !p.tracks.is_empty() && p.tracks.len() <= 100) {
                    let uris = page.tracks.iter().map(|t| t.uri.clone()).collect();
                    item(icon::QUEUE, "Add all to queue", Box::new(move |a| a.send(Command::AddToQueue(uris))));
                }
                if card.kind != Kind::Liked {
                    items.push(None);
                    items.push(Some((icon::LINK, "Copy link".into(), copy(&card.uri))));
                }
            }
        }

        let height: f32 = items.iter().map(|i| if i.is_some() { 36.0 } else { 9.0 }).sum::<f32>() + 12.0;
        let size = Vec2::new(244.0, height);
        let screen = ctx.screen_rect().shrink(8.0);
        let min = Pos2::new(
            menu.pos.x.min(screen.right() - size.x),
            if menu.pos.y + size.y > screen.bottom() { (menu.pos.y - size.y).max(screen.top()) } else { menu.pos.y },
        );
        let rect = Rect::from_min_size(min, size);
        let mut action: Option<Act> = None;
        Area::new(Id::new("menu")).order(Order::Foreground).fixed_pos(min).show(ctx, |ui| {
            let (_, bg) = ui.allocate_exact_size(size, Sense::click());
            let p = ui.painter().clone();
            widgets::shadow(&p, rect, 10.0, 28, 110);
            p.rect_filled(rect, rounding(10.0), t.raised);
            p.rect_stroke(rect, rounding(10.0), Stroke::new(1.0_f32, t.line), StrokeKind::Inside);
            let _ = bg;
            let mut y = rect.top() + 6.0;
            for entry in items {
                let Some((ic, label, act)) = entry else {
                    p.hline(rect.left() + 12.0..=rect.right() - 12.0, y + 4.0, Stroke::new(1.0_f32, t.line));
                    y += 9.0;
                    continue;
                };
                let r = Rect::from_min_size(Pos2::new(rect.left() + 6.0, y), Vec2::new(rect.width() - 12.0, 36.0));
                let resp = hit(ui, r, ("menu", y as i32), &label);
                if resp.hovered() {
                    p.rect_filled(r, rounding(6.0), t.hover);
                }
                glyph(&p, Pos2::new(r.left() + 18.0, r.center().y), ic, 17.0, t.sub, false);
                line(&label, 13.0, Medium, t.text)
                    .max(r.width() - 46.0)
                    .left(&p, Pos2::new(r.left() + 36.0, r.center().y));
                if resp.clicked() {
                    action = Some(act);
                }
                y += 36.0;
            }
        });
        if let Some(act) = action {
            act(self);
            return;
        }
        // Any press elsewhere dismisses it, including the wheel moving what is underneath.
        let outside = ctx.input(|i| {
            let pressed = i.pointer.any_pressed() && !i.pointer.interact_pos().is_some_and(|p| rect.contains(p));
            pressed || i.raw_scroll_delta.y != 0.0
        });
        if !outside || menu.opened.elapsed().as_millis() < 50 {
            self.menu = Some(menu);
        }
    }

    pub(super) fn open_device_menu(&mut self, pos: Pos2) {
        self.menu = Some(Menu { pos, target: MenuTarget::Devices, opened: Instant::now() });
    }

    pub(super) fn show_toasts(&mut self, ctx: &egui::Context) {
        const LIFE: f32 = 3.6;
        self.toasts.retain(|t| t.at.elapsed().as_secs_f32() < if t.error { LIFE * 1.8 } else { LIFE });
        if self.toasts.is_empty() {
            return;
        }
        let t = self.theme;
        let screen = ctx.screen_rect();
        let p = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::new("toasts")));
        let mut y = screen.bottom() - if self.phone { 170.0 } else { 116.0 };
        for toast in self.toasts.iter().rev() {
            let age = toast.at.elapsed().as_secs_f32();
            let life = if toast.error { LIFE * 1.8 } else { LIFE };
            let a = (age / 0.14).min((life - age) / 0.3).clamp(0.0, 1.0);
            if a < 1.0 {
                ctx.request_repaint();
            }
            let l = line(&toast.text, 13.0, Medium, fade(t.base, a)).max((screen.width() - 90.0).min(560.0));
            let w = l.width(&p) + 54.0;
            let r = Rect::from_center_size(Pos2::new(screen.center().x, y + (1.0 - a) * 8.0), Vec2::new(w, 40.0));
            widgets::shadow(&p, r, 20.0, 18, (90.0 * a) as u8);
            p.rect_filled(r, rounding(20.0), fade(t.text, a));
            let (ic, c) = if toast.error { (icon::WARNING_CIRCLE, t.danger) } else { (icon::CHECK_CIRCLE, mix(t.accent, t.base, 0.35)) };
            glyph(&p, Pos2::new(r.left() + 22.0, r.center().y), ic, 18.0, fade(c, a), true);
            l.left(&p, Pos2::new(r.left() + 38.0, r.center().y));
            y -= 48.0;
        }
    }
}
