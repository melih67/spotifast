//! The layout for phones, and signing in with a code.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{
    self, Color32, Key, Pos2, Rect, Sense, Ui, UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;

use super::text::{Weight::*, line};
use super::widgets::{self, *};
use super::{App, Panel, View, shell, touch};
use crate::model::{Command, DeviceKind, Track, Visual};
use crate::theme::mix;
use crate::{images, os, remote, webplayer};

/// Below this width the phone layout is used; computers never get this narrow.
const PHONE_WIDTH: f32 = 700.0;
const TABS: f32 = 58.0;
const MINI: f32 = 62.0;

static PHONE: AtomicBool = AtomicBool::new(false);

/// Page margin.
pub fn pad() -> f32 {
    if PHONE.load(Ordering::Relaxed) { 16.0 } else { 28.0 }
}

/// Space covered by the camera and the system's bars: left, top, right, bottom. On a computer
/// `SPOTIFAST_SCREEN=notch` or `island` pretends to be such a phone, for trying the layout, and
/// `computer` has the remote control used with a mouse.
pub fn insets(ctx: &egui::Context) -> [f32; 4] {
    match pretend() {
        Some("none") => [0.0, 20.0, 0.0, 0.0],
        Some("computer") => [0.0; 4],
        Some(_) => [0.0, 47.0, 0.0, 34.0],
        None => os::insets(ctx),
    }
}

fn pretend() -> Option<&'static str> {
    static SCREEN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    SCREEN.get_or_init(|| std::env::var("SPOTIFAST_SCREEN").ok()).as_deref()
}

/// What the camera takes from the top of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cutout {
    None,
    Notch { width: f32, height: f32 },
    Island { width: f32, height: f32, top: f32 },
}

pub fn cutout(ctx: &egui::Context) -> Cutout {
    const ISLAND: Cutout = Cutout::Island { width: 126.0, height: 37.0, top: 11.0 };
    match pretend() {
        Some("island") => return ISLAND,
        Some("none" | "computer") => return Cutout::None,
        Some(_) => return Cutout::Notch { width: 162.0, height: 34.0 },
        None => {}
    }
    #[cfg(target_os = "ios")]
    {
        let zoom = ctx.zoom_factor();
        let scaled = |v: f32| v / zoom;
        return match os::notch_width() {
            // Phones with an island leave more room above than any with a notch.
            _ if insets(ctx)[1] >= scaled(54.0) => {
                Cutout::Island { width: scaled(126.0), height: scaled(37.0), top: scaled(11.0) }
            }
            Some(width) if insets(ctx)[1] > scaled(30.0) => Cutout::Notch { width: scaled(width), height: scaled(33.0) },
            _ => Cutout::None,
        };
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = ctx;
        Cutout::None
    }
}

/// A light tap from the phone, for things that happen under a finger.
pub fn tick() {
    #[cfg(target_os = "ios")]
    os::tick();
}

/// Whether the system has a menu for sending links to people and apps.
pub const CAN_SHARE: bool = cfg!(target_os = "ios");

pub fn share(app: &mut App, url: &str) {
    #[cfg(target_os = "ios")]
    if os::share(url) {
        return;
    }
    let _ = url;
    app.toast("This phone cannot share links", true);
}

/// A sideways push through the songs.
#[derive(Default)]
pub(super) struct Swipe {
    /// Where the picture is, 0 at rest
    at: f32,
    held: bool,
}

/// Whether the app is used with fingers, which cannot hover and scroll by dragging.
pub fn touch() -> bool {
    if pretend() == Some("computer") {
        return false;
    }
    remote::enabled() && !os::is_tv()
}

impl App {
    /// Choose between the layouts; returns the part of the screen that is free to use.
    pub(super) fn fit(&mut self, ctx: &egui::Context) -> Rect {
        let [left, top, right, bottom] = insets(ctx);
        let screen = ctx.screen_rect();
        self.phone = screen.width() < PHONE_WIDTH && !os::is_tv();
        PHONE.store(self.phone, Ordering::Relaxed);
        // Wide screens show the library in the sidebar instead.
        if !self.phone && !os::is_tv() && self.view == View::Library {
            self.view = View::Home;
        }
        Rect::from_min_max(screen.min + Vec2::new(left, top), screen.max - Vec2::new(right, bottom))
    }

    pub(super) fn phone_layout(&mut self, ui: &mut Ui, area: Rect) {
        let t = self.theme;
        ui.painter().rect_filled(ui.max_rect(), 0.0, t.base);
        // First, so that it wins over rows that go sideways.
        let edge = self.edge_swipe(ui, area);
        // The page's colour goes on behind the clock and the buttons above it.
        let strip = self.strip.take().unwrap_or(if self.panel.is_some() { t.base } else { t.surface });
        let above = Rect::from_min_max(ui.max_rect().min, Pos2::new(ui.max_rect().right(), area.top() + 57.0));
        ui.painter().rect_filled(above, 0.0, strip);
        let tabs = Rect::from_min_max(Pos2::new(area.left(), area.bottom() - TABS), area.max);
        let mut bottom = tabs.top();
        let mut mini = None;
        if self.current().is_some() {
            bottom -= MINI + 6.0;
            mini = Some(Rect::from_min_max(Pos2::new(area.left() + 8.0, bottom + 3.0), Pos2::new(area.right() - 8.0, tabs.top() - 3.0)));
        }
        let mut top = area.top();
        let header = Rect::from_min_size(area.min, Vec2::new(area.width(), 56.0));
        // Pages begin behind the clock; only their back button stays in place.
        let over = self.panel.is_none() && matches!(self.view, View::Page(_) | View::Feed(_));
        self.lead = if over { area.top() - ui.max_rect().top() } else { 0.0 };
        let lead = self.lead;
        let mut region = |ui: &mut Ui, name: &str, rect: Rect, f: &mut dyn FnMut(&mut Self, &mut Ui)| {
            let mut child = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
            child.set_clip_rect(rect.intersect(ui.clip_rect()));
            f(self, &mut child);
        };
        if over {
            top -= lead;
        } else {
            region(ui, "header", header, &mut |a, ui| {
                if a.phone_header(ui) {
                    top += 56.0;
                }
            });
        }
        let content = Rect::from_min_max(Pos2::new(area.left(), top), Pos2::new(area.right(), bottom));
        region(ui, "content", content, &mut |a, ui| {
            ui.painter().rect_filled(content, 0.0, t.surface);
            match a.panel {
                Some(_) => a.side_panel(ui),
                None => a.content(ui),
            }
        });
        if over {
            region(ui, "header", header, &mut |a, ui| {
                a.phone_header(ui);
            });
        }
        if let Some(rect) = mini {
            region(ui, "mini", rect, &mut |a, ui| a.mini_player(ui));
        }
        region(ui, "tabs", tabs, &mut |a, ui| a.tab_bar(ui));
        if let Some((k, y)) = edge {
            let c = Pos2::new(area.left() - 24.0 + 54.0 * k, y);
            let p = ui.painter();
            p.circle_filled(c, 21.0, mix(t.raised, t.text, if k >= 1.0 { 1.0 } else { 0.12 }));
            glyph(p, c, icon::CARET_LEFT, 20.0, if k >= 1.0 { t.base } else { t.text }, false);
        }
    }

    /// Pushing in from the left edge goes back, as everywhere on iPhones. Android does this itself.
    fn edge_swipe(&mut self, ui: &Ui, area: Rect) -> Option<(f32, f32)> {
        const FAR: f32 = 76.0;
        if cfg!(target_os = "android") || (self.back.is_empty() && self.panel.is_none()) {
            return None;
        }
        let edge = Rect::from_min_size(area.min, Vec2::new(24.0, area.height()));
        let d = touch::drag_if(ui, ui.id().with("edge"), edge, touch::Axis::X, |total| total > 0.0)?;
        if d.up {
            if d.total > FAR || d.speed > 500.0 {
                tick();
                self.go_back();
            }
            return None;
        }
        let y = ui.input(|i| i.pointer.latest_pos()).map_or(area.center().y, |p| p.y);
        Some(((d.total / FAR).clamp(0.0, 1.0), y))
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
            View::Page(_) | View::Feed(_) => {
                // Readable on any picture behind it.
                ui.painter().circle_filled(Pos2::new(r.left() + 28.0, r.center().y), 17.0, fade(t.base, 0.45));
                let b = IconButton::new(icon::ARROW_LEFT, "Back", t.text).size(20.0);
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
        if self.close_dialog() {
            return true;
        }
        if std::mem::take(&mut self.device_menu) || self.menu.take().is_some() || self.panel.take().is_some() || std::mem::take(&mut self.fullscreen) {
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
                tick();
                let again = on || self.view == view;
                self.panel = None;
                if view == View::Search && again {
                    self.focus_search(ui.ctx());
                }
                self.open(view);
            }
        }
    }

    /// Open the keyboard for the search field. What is in it is selected, so typing replaces it.
    fn focus_search(&mut self, ctx: &egui::Context) {
        use egui::text::{CCursor, CCursorRange};
        let id = shell::search_id();
        ctx.memory_mut(|m| m.request_focus(id));
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        let end = CCursor::new(self.search.text.chars().count());
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
        egui::TextEdit::store_state(ctx, id, state);
    }

    /// The device that makes the sound.
    fn sounding(&self) -> Option<&crate::model::AudioDevice> {
        self.devices.iter().find(|d| d.active)
    }

    // ───────────── where the music plays ─────────────

    /// Start playing something. Asks first when nothing is ready to play, or when the sound would come
    /// from a device elsewhere without anyone having said so. Returns false then.
    pub(super) fn start(&mut self, play: Command) -> bool {
        if webplayer::available() && touch() {
            // This phone, unless the user has moved the music elsewhere.
            if !self.sounding().is_some_and(|d| d.own || self.place_known) {
                let ready = webplayer::state() == webplayer::State::Ready;
                self.play_here(Some(play));
                return ready;
            }
            self.send(play);
            return true;
        }
        let known = self.place_known || self.sounding().is_some_and(|d| d.kind == DeviceKind::Phone);
        if touch() && !remote::look_only() && !(known && self.sounding().is_some()) {
            self.wanted = Some(play);
            self.open_device_menu(Pos2::ZERO);
            return false;
        }
        self.send(play);
        true
    }

    /// Play something with the player inside the app, or go on with the current song.
    pub(super) fn play_here(&mut self, play: Option<Command>) {
        self.wanted = play;
        self.place_known = false;
        self.here = true;
        self.asked = false;
        webplayer::open();
        if webplayer::state() == webplayer::State::Loading {
            self.toast("Starting the player…", false);
        }
        self.go_on_here();
    }

    /// Start what is wanted once the player is ready for it.
    pub(super) fn go_on_here(&mut self) {
        use webplayer::State;
        let state = webplayer::state();
        if state == State::Ready && !self.settings.web_player {
            self.settings.web_player = true;
            self.settings_changed();
        }
        if !self.here {
            return;
        }
        self.here = false;
        match state {
            State::Ready => {
                let play = self.wanted.take().map(Box::new);
                self.send(Command::PlayOn { device: Some(remote::HERE.into()), play });
            }
            State::SignedOut if webplayer::shown() => self.here = true,
            State::SignedOut if !self.asked && webplayer::show("") => {
                self.asked = true;
                self.here = true;
            }
            State::SignedOut => {
                self.wanted = None;
                self.toast("Sign in to Spotify to hear music on this phone", true);
            }
            State::Failed(why) => {
                self.wanted = None;
                self.toast(why, true);
            }
            State::Off | State::Loading => self.here = true,
        }
    }

    /// `None` is this phone. Only Spotify's own app is given the music, so that is opened for a moment;
    /// it goes on playing in the background while this app is used.
    pub(super) fn play_on(&mut self, device: Option<String>) {
        self.place_known = true;
        let play = self.wanted.take();
        if device.is_none() {
            let uri = match &play {
                Some(Command::Play { track: Some(track), .. }) => track.clone(),
                Some(Command::Play { context, .. } | Command::PlayShuffled(context)) => context.clone(),
                _ => self.current().map(|t| t.uri.clone()).unwrap_or_default(),
            };
            let link = if uri.is_empty() { "https://open.spotify.com".into() } else { super::sheets::web_link(&uri) };
            self.open_link = Some(link);
            #[cfg(target_os = "ios")]
            os::keep_running();
        }
        self.send(Command::PlayOn { device, play: play.map(Box::new) });
    }

    /// Push the current song aside for the next one. Returns how far to draw it from its place.
    fn song_swipe(&mut self, ui: &Ui, id: &str, rect: Rect) -> f32 {
        let far = (rect.width() * 0.24).min(110.0);
        if let Some(d) = touch::drag(ui, ui.id().with(id), rect, touch::Axis::X) {
            self.swipe.held = !d.up;
            self.swipe.at = d.total;
            if d.up && (d.total.abs() > far || d.speed.abs() > 700.0) && d.speed * d.total >= 0.0 {
                tick();
                let next = d.total < 0.0;
                if next {
                    // Shown at once instead of when the player answers.
                    if let Some(e) = self.queue.first() {
                        self.pending = Some((e.track.clone(), std::time::Instant::now()));
                    }
                }
                self.send(if next { Command::Next } else { Command::Prev });
                // The new song comes in from the other side.
                self.swipe.at = if next { rect.width() * 0.6 } else { -rect.width() * 0.6 };
            }
        }
        if !self.swipe.held && self.swipe.at != 0.0 {
            let dt = ui.input(|i| i.stable_dt).min(0.05);
            self.swipe.at *= (-dt * 14.0).exp();
            if self.swipe.at.abs() < 0.5 {
                self.swipe.at = 0.0;
            }
            ui.ctx().request_repaint();
        }
        self.swipe.at
    }

    fn mini_player(&mut self, ui: &mut Ui) {
        let Some(track) = self.current().cloned() else { return };
        let t = self.theme;
        let r = ui.max_rect();
        let p = ui.painter().clone();
        let color = track.cover.as_deref().and_then(images::color).map_or(t.raised, |c| mix(t.wash(c), t.raised, 0.35));
        p.rect_filled(r, rounding(10.0), color);
        let open = hit(ui, r, "open", "Open Now Playing");
        if let Some(d) = touch::drag_if(ui, ui.id().with("lift"), r, touch::Axis::Y, |total| total < 0.0) {
            let up = touch::Drag { moved: -d.moved, total: -d.total, speed: -d.speed, up: d.up };
            if let Some(open) = self.sheet.follow(up, ui.ctx().screen_rect().height()) {
                self.fullscreen = open;
            }
        }
        let shift = if self.sheet.at > 0.0 { 0.0 } else { self.song_swipe(ui, "mini_swipe", r) };
        let art = Rect::from_min_size(r.min + Vec2::splat(8.0), Vec2::splat(r.height() - 16.0));
        cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(5.0), false, &t);
        let y = r.center().y;
        let x = art.right() + 11.0;
        let w = r.right() - x - 104.0;
        let words = p.with_clip_rect(Rect::from_min_max(Pos2::new(x - 4.0, r.top()), Pos2::new(x + w + 4.0, r.bottom())));
        let k = 1.0 - (shift.abs() / 140.0).min(0.8);
        let soft = mix(t.sub, t.text, 0.55);
        let x = x + shift * 0.8;
        match self.sounding().filter(|d| d.kind != DeviceKind::Phone).map(|d| d.name.clone()) {
            // The sound comes from elsewhere, which must not be a surprise.
            Some(device) => {
                let song = format!("{} • {}", track.title, track.artist_line());
                line(&song, 14.0, Semi, fade(t.text, k)).max(w).left(&words, Pos2::new(x, y - 9.5));
                let accent = fade(mix(t.accent, t.text, 0.15), k);
                glyph(&words, Pos2::new(x + 7.0, y + 9.5), icon::SPEAKER_HIGH, 14.0, accent, true);
                line(&device, 12.5, Medium, accent).max(w - 18.0).left(&words, Pos2::new(x + 18.0, y + 9.5));
            }
            None => {
                line(&track.title, 14.0, Semi, fade(t.text, k)).max(w).left(&words, Pos2::new(x, y - 9.5));
                line(&track.artist_line(), 12.5, Regular, fade(soft, k)).max(w).left(&words, Pos2::new(x, y + 9.5));
            }
        }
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
            tick();
            self.toggle();
        } else if open.clicked() {
            self.fullscreen = true;
        }
    }

    // ───────────── now playing ─────────────

    pub(super) fn now_playing_phone(&mut self, ui: &mut Ui, rect: Rect) {
        let t = self.theme;
        let [_, inset_top, _, inset_bottom] = insets(ui.ctx());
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
            let (name, c) = match self.sounding() {
                Some(d) => (d.name.clone(), t.accent),
                None => ("Choose where to play".to_string(), t.sub),
            };
            let l = line(&name, 13.0, Medium, c).max(rect.width() * 0.42);
            let hit_area = Rect::from_min_size(Pos2::new(left - 6.0, low - 20.0), Vec2::new(l.width(&p) + 40.0, 40.0));
            glyph(&p, Pos2::new(left + 9.0, low), icon::DEVICES, 20.0, c, false);
            l.left(&p, Pos2::new(left + 27.0, low));
            if hit(ui, hit_area, "devices", "Choose a device").clicked() {
                self.open_device_menu(Pos2::new(left, low - 20.0));
            }
            let more = IconButton::new(icon::DOTS_THREE, "More", t.sub).size(26.0);
            if more.show(ui, Pos2::new(rect.right() - side - 102.0, low), "ph_more", &t).clicked() {
                self.open_track_menu(Pos2::ZERO, track, None);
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
        center.x += self.song_swipe(ui, "picture_swipe", r);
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
        let label = match (os::is_tv(), webplayer::available()) {
            (true, _) => "Get a new code",
            (_, true) => "Sign in",
            _ => "Open in browser",
        };
        let w = line(label, 13.0, Semi, t.text).width(&p) + 32.0;
        let resp = button(ui, Pos2::new(x + w * 0.5, y + 126.0), label, true, &t);
        if os::is_tv() {
            self.tv_adopt(ui, &resp);
        }
        if resp.clicked() {
            if os::is_tv() {
                self.send(Command::Login);
            } else if !webplayer::show(&pairing.link) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&pairing.link));
            }
        }
        true
    }

    /// The library as a page of its own.
    pub(super) fn library_view(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        ui.allocate_rect(rect, Sense::hover());
        self.library_section(ui, rect, rect.top() + 4.0, false);
    }
}
