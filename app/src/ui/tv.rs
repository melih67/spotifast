//! The layout for televisions: big, seen from afar, and steered with a remote.
//!
//! Everything selectable registers itself as a [`Target`] while it is drawn. Arrows then pick the
//! next one from that list, so a row that has not been scrolled to yet can be reached too.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Event, Id, Key, Pos2, Rangef, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};
use egui_phosphor::regular as icon;

use super::text::{self, Weight::*, line};
use super::widgets::{self, *};
use super::{App, View, shell};
use crate::images;
use crate::model::{Card, Command, Kind, Page, Repeat, Track, Visual};
use crate::theme::{PRESETS, mix};

/// Televisions may cut off the edges of the picture.
const SIDE: f32 = 48.0;
const EDGE: f32 = 27.0;
const BAR: f32 = 44.0;
const CARD: f32 = 152.0;
const CARD_GAP: f32 = 24.0;
/// A card with its two lines of text
const CARD_H: f32 = CARD + 50.0;
const SHELF_HEAD: f32 = 42.0;
const SHELF_H: f32 = SHELF_HEAD + CARD_H + 14.0;
const ROW_H: f32 = 60.0;
const ARTIST_TOP: usize = 5;
const LINGER: Duration = Duration::from_secs(5);

/// Where on the screen a target is; decides how arrows move between targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zone {
    Bar,
    /// One of several rows below each other, scrolling sideways on their own
    Row(usize),
    /// The left column of a page
    Side,
    /// A list or grid
    List,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    id: Id,
    rect: Rect,
    zone: Zone,
}

#[derive(Default)]
pub struct Tv {
    targets: Vec<Target>,
    /// What was selected last, per screen
    seen: HashMap<String, Id>,
    /// The same for every zone of a screen
    last: HashMap<(String, Zone), Id>,
    scroll: HashMap<Id, f32>,
    /// Colour of the selected artwork, which tints the background
    hint: Option<Color32>,
    /// Start typing as soon as the search field is there
    edit: bool,
    library_tab: usize,
}

/// What a card stands for.
enum Item<'a> {
    Card(&'a Card),
    Track(&'a Track),
}

fn key(id: impl Hash) -> Id {
    Id::new(("tv", id))
}

fn gap(a: Rangef, b: Rangef) -> f32 {
    (b.min - a.max).max(a.min - b.max).max(0.0)
}

/// How far `to` is in a direction, and how far off to the side. None when it does not lie there.
fn distance(from: Rect, to: Rect, direction: Key) -> Option<(f32, f32)> {
    // Rows of a list touch, and selected things grow a little.
    const SLACK: f32 = 8.0;
    let vertical = matches!(direction, Key::ArrowUp | Key::ArrowDown);
    let ahead = match direction {
        Key::ArrowDown => to.top() - from.bottom(),
        Key::ArrowUp => from.top() - to.bottom(),
        Key::ArrowRight => to.left() - from.right(),
        _ => from.left() - to.right(),
    };
    let aside = match vertical {
        true => gap(from.x_range(), to.x_range()) * 3.0 + (to.left() - from.left()).abs() * 0.1,
        false => gap(from.y_range(), to.y_range()) * 3.0 + (to.center().y - from.center().y).abs() * 0.1,
    };
    (ahead > -SLACK).then_some((ahead.max(0.0), aside))
}

fn next(from: Target, all: &[Target], direction: Key) -> Option<Target> {
    let near = |fits: &dyn Fn(&Target) -> bool| {
        let near = all.iter().filter(|t| t.id != from.id && fits(t));
        near.filter_map(|t| Some((*t, distance(from.rect, t.rect, direction)?))).collect::<Vec<_>>()
    };
    let nearest = |fits: &dyn Fn(&Target) -> bool| {
        near(fits).into_iter().min_by(|a, b| (a.1.0 + a.1.1).total_cmp(&(b.1.0 + b.1.1))).map(|n| n.0)
    };
    let column = |z: Zone| matches!(z, Zone::Side | Zone::List);
    if matches!(direction, Key::ArrowUp | Key::ArrowDown) {
        if column(from.zone) {
            if let Some(t) = nearest(&|t| t.zone == from.zone) {
                return Some(t);
            }
        }
        // The closest zone first: a short row must not be skipped for a longer one behind it.
        let other = |t: &Target| t.zone != from.zone && !(column(from.zone) && column(t.zone));
        let closest = |fits: &dyn Fn(&Target) -> bool| {
            near(fits).into_iter().min_by(|a, b| a.1.0.total_cmp(&b.1.0)).map(|n| n.0.zone)
        };
        let zone = closest(&|t| other(t) && t.zone != Zone::Bar).or_else(|| closest(&other))?;
        return nearest(&|t| t.zone == zone);
    }
    // Buttons inside a list row come first, and lead back to their row.
    let inside = |outer: Rect, inner: Rect| outer.expand(1.0).contains_rect(inner) && outer.width() > inner.width();
    if direction == Key::ArrowRight {
        if let Some(t) = all.iter().find(|t| t.id != from.id && t.zone == from.zone && inside(from.rect, t.rect)) {
            return Some(*t);
        }
    }
    nearest(&|t| t.zone == from.zone && gap(from.rect.y_range(), t.rect.y_range()) == 0.0)
        .or_else(|| all.iter().find(|t| t.id != from.id && inside(t.rect, from.rect)).copied())
        .or_else(|| nearest(&|t| t.zone != from.zone && column(from.zone) && column(t.zone)))
}

impl App {
    // ───────────── selecting ─────────────

    /// Name of what is on screen, to come back to the same place later.
    fn tv_screen(&self) -> String {
        match &self.view {
            _ if self.device_menu => "devices".into(),
            _ if self.fullscreen => "playing".into(),
            View::Page(uri) => uri.clone(),
            view => format!("{view:?}"),
        }
    }

    /// Turn arrow keys into moves of the selection before anything else sees them.
    pub(super) fn tv_input(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let screen = self.tv_screen();
        input.events.retain(|event| {
            let Event::Key { key: pressed_key, pressed, .. } = event else { return true };
            if *pressed {
                self.pointer_moved = Instant::now();
            }
            let sideways = matches!(pressed_key, Key::ArrowLeft | Key::ArrowRight);
            if !sideways && !matches!(pressed_key, Key::ArrowUp | Key::ArrowDown) {
                return true;
            }
            let mut focused = ctx.memory(|m| m.focused());
            if focused == Some(shell::search_id()) {
                if sideways {
                    return true; // moves the cursor
                }
                focused = Some(key("search"));
            }
            if !*pressed {
                return false;
            }
            if sideways && focused == Some(key("seek")) {
                let (at, end) = (self.position_ms(), self.current().map_or(0, |t| t.duration_ms));
                let to = if *pressed_key == Key::ArrowLeft { at.saturating_sub(10_000) } else { (at + 10_000).min(end) };
                self.seek(to);
                return false;
            }
            let from = self.tv.targets.iter().find(|t| Some(t.id) == focused).copied();
            let to = match from {
                Some(from) => next(from, &self.tv.targets, *pressed_key).map(|to| {
                    // Coming from elsewhere, return to what was selected there before.
                    let before = match from.zone {
                        Zone::Bar if to.zone != Zone::Bar => self.tv.seen.get(&screen),
                        zone if zone != to.zone => self.tv.last.get(&(screen.clone(), to.zone)),
                        _ => None,
                    };
                    before.copied().filter(|b| self.tv.targets.iter().any(|t| t.id == *b)).unwrap_or(to.id)
                }),
                None => self.tv.targets.iter().find(|t| t.zone != Zone::Bar).or(self.tv.targets.first()).map(|t| t.id),
            };
            if let Some(to) = to {
                ctx.memory_mut(|m| m.request_focus(to));
            }
            false
        });
    }

    /// Something selectable. Returns the response and how far its selection is animated.
    fn tv_item(&mut self, ui: &Ui, rect: Rect, id: Id, zone: Zone, label: &str) -> (egui::Response, f32) {
        self.tv.targets.push(Target { id, rect, zone });
        let resp = labelled(ui.interact(rect, id, Sense::click()), egui::WidgetType::Button, label);
        let k = ui.ctx().animate_bool_with_time(id, resp.has_focus(), 0.12);
        (resp, k)
    }

    /// Make a button of the shared views selectable.
    pub(super) fn tv_adopt(&mut self, ui: &Ui, resp: &egui::Response) {
        self.tv.targets.push(Target { id: resp.id, rect: resp.rect, zone: Zone::List });
        if resp.has_focus() {
            let r = resp.rect.expand(3.0);
            let ring = Stroke::new(2.5_f32, self.theme.text);
            ui.painter().rect_stroke(r, rounding(r.height() * 0.5), ring, StrokeKind::Outside);
        }
    }

    /// Always have something selected, preferably what was selected here before.
    fn tv_settle(&mut self, ctx: &egui::Context) {
        // Only what has been drawn may be selected; a view just opened comes with the next frame.
        if self.tv.edit && self.tv.targets.iter().any(|t| t.id == key("search")) {
            self.tv.edit = false;
            ctx.memory_mut(|m| m.request_focus(shell::search_id()));
            return;
        }
        let screen = self.tv_screen();
        let focused = ctx.memory(|m| m.focused());
        if let Some(t) = self.tv.targets.iter().find(|t| Some(t.id) == focused) {
            if t.zone != Zone::Bar {
                self.tv.seen.insert(screen.clone(), t.id);
                self.tv.last.insert((screen, t.zone), t.id);
            }
            return;
        }
        if focused == Some(shell::search_id()) && self.view == View::Search && !self.fullscreen {
            return;
        }
        let before = self.tv.seen.get(&screen).and_then(|s| self.tv.targets.iter().find(|t| t.id == *s));
        if let Some(t) = before.or_else(|| self.tv.targets.iter().find(|t| t.zone != Zone::Bar)) {
            ctx.memory_mut(|m| m.request_focus(t.id));
            ctx.request_repaint();
        }
    }

    /// Scroll just far enough to show `range`; returns the animated position.
    fn tv_follow(&mut self, ui: &Ui, id: Id, range: Option<Rangef>, view: f32, total: f32) -> f32 {
        let to = self.tv.scroll.entry(id).or_default();
        if let Some(r) = range {
            *to = if r.min < *to { r.min } else { to.max(r.max - view) };
        }
        *to = to.clamp(0.0, (total - view).max(0.0));
        ui.ctx().animate_value_with_time(id, *to, 0.18)
    }

    // ───────────── layout ─────────────

    pub(super) fn tv_layout(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let screen = ui.max_rect();
        self.tv.targets.clear();
        ui.painter().rect_filled(screen, 0.0, t.base);
        let open = ui.ctx().animate_bool_with_time(Id::new("fullscreen"), self.fullscreen, 0.2);
        if open < 1.0 {
            let tint = self.home_tint.unwrap_or(t.raised);
            widgets::wash(ui.painter(), Rect::from_min_size(screen.min, Vec2::new(screen.width(), 420.0)), tint, t.base);
            let body = Rect::from_min_max(Pos2::new(screen.left(), screen.top() + EDGE + BAR + 14.0), screen.max);
            let mut child = ui.new_child(UiBuilder::new().id_salt("tv_body").max_rect(body));
            child.set_clip_rect(body);
            self.tv_view(&mut child, body);
            self.tv_bar(ui, screen);
            let hint = self.tv.hint.take().map(|c| t.wash(c));
            if let Some(to) = hint {
                self.drift(ui, to);
            }
        }
        if open > 0.0 {
            self.tv.targets.clear();
            ui.set_opacity(open);
            self.tv_playing(ui, screen);
            ui.set_opacity(1.0);
        }
        if self.device_menu {
            self.tv.targets.clear();
            self.tv_devices(ui, screen);
        }
        self.tv_settle(ui.ctx());
    }

    fn tv_view(&mut self, ui: &mut Ui, body: Rect) {
        let signed_out = self.library.username.is_empty() && self.session_error.is_some();
        if self.view != View::Settings && (self.engine_error.is_some() || signed_out) {
            if self.engine_error.is_some() { self.content(ui) } else { self.signed_out(ui) }
            return;
        }
        match self.view.clone() {
            View::Home => self.tv_home(ui, body),
            View::Search => self.tv_search(ui, body),
            View::Library => self.tv_library(ui, body),
            View::Page(uri) => self.tv_page(ui, body, &uri),
            View::Feed(key) => self.tv_feed(ui, body, &key),
            View::Settings => self.tv_settings(ui, body),
        }
    }

    /// The menu, and what is playing.
    fn tv_bar(&mut self, ui: &Ui, screen: Rect) {
        let t = self.theme;
        let p = ui.painter().clone();
        let y = screen.top() + EDGE + BAR * 0.5;
        let mark = Rect::from_center_size(Pos2::new(screen.left() + SIDE + 17.0, y), Vec2::splat(34.0));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        p.image(self.logo[0].id(), mark, uv, t.accent);
        p.image(self.logo[1].id(), mark, uv, t.on_accent);

        let mut x = mark.right() + 18.0;
        let views =
            [("Home", View::Home), ("Search", View::Search), ("Library", View::Library), ("Settings", View::Settings)];
        for (label, view) in views {
            let on = self.view == view;
            let w = line(label, 16.0, Semi, t.text).width(&p) + 34.0;
            let r = Rect::from_min_size(Pos2::new(x, y - 19.0), Vec2::new(w, 38.0));
            let id = key(("tab", label));
            let (resp, k) = self.tv_item(ui, r, id, Zone::Bar, label);
            p.rect_filled(r, rounding(19.0), mix(fade(t.text, if on { 0.14 } else { 0.0 }), t.text, k));
            line(label, 16.0, Semi, mix(if on { t.text } else { t.sub }, t.base, k)).center(&p, r.center());
            // Pages belong to no tab; the menu is then entered at the start.
            if on || (view == View::Home && matches!(self.view, View::Page(_))) {
                let screen = self.tv_screen();
                self.tv.last.insert((screen, Zone::Bar), id);
            }
            if resp.clicked() {
                self.tv.edit = view == View::Search && self.search.text.is_empty() && self.session_error.is_none();
                self.open(view);
            }
            x = r.right() + 4.0;
        }

        let mut right = screen.right() - SIDE;
        if let Some(track) = self.current().cloned() {
            let title = line(&track.title, 14.0, Semi, t.text).max(170.0);
            let by = track.artist_line();
            let by = line(&by, 12.0, Regular, t.sub).max(170.0);
            let w = title.width(&p).max(by.width(&p)) + 34.0 + 5.0 + 11.0 + 42.0;
            let r = Rect::from_min_size(Pos2::new(right - w, y - 22.0), Vec2::new(w, 44.0));
            let (resp, k) = self.tv_item(ui, r, key("open"), Zone::Bar, "Now playing");
            p.rect_filled(r, rounding(10.0), mix(fade(t.text, 0.10), t.text, k));
            let art = Rect::from_min_size(r.min + Vec2::splat(5.0), Vec2::splat(34.0));
            cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(6.0), false, &t);
            text::Line { color: mix(t.text, t.base, k), ..title }.left(&p, Pos2::new(art.right() + 11.0, y - 8.5));
            text::Line { color: mix(t.sub, t.base, k), ..by }.left(&p, Pos2::new(art.right() + 11.0, y + 9.0));
            let playing = self.is_playing();
            self.animate |= playing;
            equalizer(&p, Pos2::new(r.right() - 21.0, y), mix(t.accent, t.base, k), playing);
            if resp.clicked() {
                self.fullscreen = true;
            }
            right = r.left() - 12.0;
        }
        if self.session_error.is_none() && self.tv_round(ui, Pos2::new(right - 22.0, y), 22.0, icon::DEVICES, "Play on", Zone::Bar, false) {
            self.device_menu = true;
        }
    }

    /// A round button; `on` marks something switched on.
    #[allow(clippy::too_many_arguments)]
    fn tv_round(&mut self, ui: &Ui, center: Pos2, radius: f32, ic: &str, label: &str, zone: Zone, on: bool) -> bool {
        let t = self.theme;
        let r = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
        let (resp, k) = self.tv_item(ui, r, key(("round", label)), zone, label);
        let p = ui.painter();
        p.circle_filled(center, radius * (1.0 + 0.06 * k), mix(fade(t.text, 0.10), t.text, k));
        let c = if on { t.accent } else { t.text };
        glyph(p, center, ic, radius * 0.95, mix(c, t.base, k), on || matches!(ic, icon::PLAY | icon::PAUSE));
        if on && k < 0.5 {
            p.circle_filled(center + Vec2::new(0.0, radius * 0.72), 2.0, t.accent);
        }
        resp.clicked()
    }

    /// A pill with a label and icon. Returns whether it was pressed and its right edge.
    fn tv_pill(&mut self, ui: &Ui, left: Pos2, ic: &str, label: &str, zone: Zone, primary: bool) -> (bool, f32) {
        let t = self.theme;
        let p = ui.painter();
        let l = line(label, 15.0, Semi, t.text);
        let lead = if ic.is_empty() { 20.0 } else { 44.0 };
        let r = Rect::from_min_size(Pos2::new(left.x, left.y - 21.0), Vec2::new(l.width(p) + lead + 20.0, 42.0));
        let (resp, k) = self.tv_item(ui, r, key(("pill", label)), zone, label);
        let (bg, fg) = if primary { (t.accent, t.on_accent) } else { (fade(t.text, 0.12), t.text) };
        let fg = mix(fg, t.base, k);
        p.rect_filled(r, rounding(21.0), mix(bg, t.text, k));
        if k > 0.0 {
            // The accent can be as white as a selected button is.
            p.rect_stroke(r.expand(3.0), rounding(24.0), Stroke::new(2.5_f32, fade(t.text, k)), StrokeKind::Outside);
        }
        if !ic.is_empty() {
            glyph(p, Pos2::new(r.left() + 28.0, r.center().y), ic, 18.0, fg, true);
        }
        text::Line { color: fg, ..l }.left(p, Pos2::new(r.left() + lead, r.center().y));
        (resp.clicked(), r.right())
    }

    // ───────────── cards ─────────────

    fn tv_card(&mut self, ui: &Ui, min: Pos2, id: Id, zone: Zone, item: &Item) {
        let t = self.theme;
        let (uri, name, url, kind) = match item {
            Item::Card(c) => (&c.uri, &c.name, c.cover.as_deref(), Some(c.kind)),
            Item::Track(tr) => (&tr.uri, &tr.title, tr.cover.as_deref(), None),
        };
        let r = Rect::from_min_size(min, Vec2::new(CARD, CARD_H));
        let (resp, k) = self.tv_item(ui, r, id, zone, name);
        if resp.has_focus() {
            self.tv.hint = if kind == Some(Kind::Liked) { Some(t.accent) } else { url.and_then(images::color) };
        }
        if ui.is_rect_visible(r) {
            let p = ui.painter();
            let art = Rect::from_min_size(min, Vec2::splat(CARD)).expand(5.0 * k);
            let (shape, radius) = match kind {
                Some(Kind::Artist) => (CoverShape::Circle, art.width() * 0.5),
                _ => (CoverShape::Rounded(9.0), 9.0),
            };
            if k > 0.0 {
                widgets::shadow(p, art, radius, 30, (130.0 * k) as u8);
            }
            cover_sized(ui, art, CARD, url, shape, kind == Some(Kind::Liked), &t);
            if k > 0.0 {
                p.rect_stroke(art, rounding(radius), Stroke::new(3.0_f32, fade(t.text, k)), StrokeKind::Outside);
            }
            let live = if kind.is_some() { self.is_context(uri) } else { self.is_current(uri) };
            let by;
            let sub = match item {
                Item::Card(c) if c.kind == Kind::Playlist && !c.subtitle.is_empty() => {
                    by = format!("By {}", c.subtitle);
                    &by
                }
                Item::Card(c) => &c.subtitle,
                Item::Track(tr) => {
                    by = tr.artist_line();
                    &by
                }
            };
            let y = min.y + CARD + 21.0;
            let mut w = CARD;
            if live {
                let playing = self.is_playing();
                self.animate |= playing;
                equalizer(p, Pos2::new(r.right() - 9.0, y), t.accent, playing);
                w -= 26.0;
            }
            let c = if live { t.accent } else { mix(mix(t.sub, t.text, 0.6), t.text, k) };
            line(name, 15.0, Semi, c).max(w).left(p, Pos2::new(min.x, y));
            line(sub, 12.5, Regular, t.sub).max(CARD).left(p, Pos2::new(min.x, y + 20.0));
        }
        if resp.clicked() {
            match item {
                Item::Card(c) => self.open_uri(&c.uri),
                Item::Track(tr) => self.tv_play(tr, None),
            }
        }
    }

    fn tv_play(&mut self, track: &Track, context: Option<&str>) {
        if self.is_current(&track.uri) {
            self.fullscreen = true;
        } else {
            self.play_track(track, context);
        }
    }

    /// Titled rows of cards below each other. `first` is the zone number of the first one.
    fn tv_shelves(&mut self, ui: &Ui, area: Rect, name: &str, first: usize, shelves: &[(&str, Vec<Item>)]) {
        let t = self.theme;
        let focused = ui.memory(|m| m.focused());
        let shelves: Vec<_> = shelves.iter().filter(|s| !s.1.is_empty()).collect();
        let card = |row: &str, i: usize| key((name, row, i));
        let selected = |row: &(&str, Vec<Item>)| (0..row.1.len()).find(|i| Some(card(row.0, *i)) == focused);
        let at = shelves.iter().position(|s| selected(s).is_some());
        // The selected row sits at the top, with the next one peeking in below.
        let range = at.map(|i| Rangef::new(i as f32 * SHELF_H, i as f32 * SHELF_H + area.height()));
        let total = shelves.len() as f32 * SHELF_H + EDGE;
        let y = area.top() - self.tv_follow(ui, key((name, "y")), range, area.height(), total);
        for (n, shelf) in shelves.into_iter().enumerate() {
            let top = y + n as f32 * SHELF_H;
            let step = CARD + CARD_GAP;
            let view = area.width() - SIDE * 2.0;
            let range = selected(shelf).map(|i| Rangef::new(i as f32 * step - 60.0, i as f32 * step + CARD + 60.0));
            let total = shelf.1.len() as f32 * step - CARD_GAP;
            let x = area.left() + SIDE - self.tv_follow(ui, key((name, shelf.0, "x")), range, view, total);
            line(shelf.0, 19.0, Display, t.text).left(ui.painter(), Pos2::new(area.left() + SIDE, top + 18.0));
            for (i, item) in shelf.1.iter().enumerate() {
                let min = Pos2::new(x + i as f32 * step, top + SHELF_HEAD);
                self.tv_card(ui, min, card(shelf.0, i), Zone::Row(first + n), item);
            }
        }
    }

    // ───────────── screens ─────────────

    fn tv_home(&mut self, ui: &Ui, body: Rect) {
        let library = self.library.clone();
        let mut recent = self.recent.clone();
        recent.truncate(20);
        if let Some(c) = self.liked_card().filter(|c| !recent.iter().any(|r| r.uri == c.uri)) {
            recent.insert(0, c);
        }
        if library.username.is_empty() && self.recent.is_empty() {
            spinner(ui.painter(), body.center(), 18.0, self.theme.sub);
            return;
        }
        let playlists = |spotify: bool| {
            let of = library.playlists.iter().filter(move |p| (p.subtitle == "Spotify") == spotify);
            of.map(Item::Card).collect::<Vec<_>>()
        };
        let home = self.feeds.get("home").cloned();
        let mut shelves = vec![("Jump back in", recent.iter().map(Item::Card).collect())];
        match &home {
            Some(home) => shelves.extend(home.shelves.iter().map(|s| (s.title.as_str(), s.cards.iter().map(Item::Card).collect()))),
            None => shelves.push(("Made for you", playlists(true))),
        }
        shelves.extend([
            ("Your playlists", playlists(false)),
            ("Albums", library.albums.iter().map(Item::Card).collect()),
            ("Artists", library.artists.iter().map(Item::Card).collect()),
        ]);
        self.tv_shelves(ui, body, "home", 0, &shelves);
    }

    fn tv_feed(&mut self, ui: &Ui, body: Rect, key: &str) {
        let Some(feed) = self.feeds.get(key).cloned() else {
            match self.feed_errors.get(key) {
                Some(e) => widgets::message(ui, body.center(), icon::WARNING_CIRCLE, "This page could not be loaded", e, &self.theme),
                None => spinner(ui.painter(), body.center(), 18.0, self.theme.sub),
            }
            return;
        };
        let shelves: Vec<_> = feed.shelves.iter().map(|s| (s.title.as_str(), s.cards.iter().map(Item::Card).collect())).collect();
        self.tv_shelves(ui, body, key, 0, &shelves);
    }

    fn tv_search(&mut self, ui: &mut Ui, body: Rect) {
        let t = self.theme;
        let field = Rect::from_min_size(Pos2::new(body.left() + SIDE, body.top() + 4.0), Vec2::new(body.width() - SIDE * 2.0, 50.0));
        let (resp, k) = self.tv_item(ui, field, key("search"), Zone::Row(0), "Search");
        self.search_field(ui, field);
        if k > 0.0 {
            ui.painter().rect_stroke(field, rounding(20.0), Stroke::new(3.0_f32, fade(t.text, k)), StrokeKind::Outside);
        }
        if resp.clicked() {
            self.tv.edit = true;
        }
        let area = Rect::from_min_max(Pos2::new(body.left(), field.bottom() + 14.0), body.max);
        let mut child = ui.new_child(UiBuilder::new().id_salt("tv_results").max_rect(area));
        child.set_clip_rect(area);
        let ui = &child;
        if self.search.text.trim().is_empty() {
            if self.search.history.is_empty() {
                let detail = "Songs, artists, albums and playlists appear as you type.";
                widgets::message(ui, area.center(), icon::MAGNIFYING_GLASS, "Search all of Spotify", detail, &t);
                return;
            }
            line("Recent searches", 19.0, Display, t.text).left(ui.painter(), Pos2::new(field.left(), area.top() + 18.0));
            for (i, q) in self.search.history.clone().iter().take(6).enumerate() {
                let r = Rect::from_min_size(Pos2::new(field.left(), area.top() + 44.0 + i as f32 * 52.0), Vec2::new(field.width(), 48.0));
                if self.tv_row(ui, r, key(("history", i)), icon::CLOCK_COUNTER_CLOCKWISE, q, "") {
                    self.search.text = q.clone();
                    self.submit_search(true);
                }
            }
            return;
        }
        let Some(results) = self.search.results.clone() else {
            spinner(ui.painter(), area.center(), 16.0, t.sub);
            return;
        };
        let shelves = [
            ("Songs", results.tracks.iter().map(Item::Track).collect::<Vec<_>>()),
            ("Artists", results.artists.iter().map(Item::Card).collect()),
            ("Albums", results.albums.iter().map(Item::Card).collect()),
            ("Playlists", results.playlists.iter().map(Item::Card).collect()),
        ];
        if shelves.iter().all(|s| s.1.is_empty()) {
            let title = format!("No results for “{}”", results.query);
            widgets::message(ui, area.center(), icon::MAGNIFYING_GLASS, &title, "Check the spelling or try fewer words.", &t);
            return;
        }
        self.tv_shelves(ui, area, "results", 1, &shelves);
    }

    fn tv_library(&mut self, ui: &mut Ui, body: Rect) {
        let t = self.theme;
        let library = self.library.clone();
        let liked = self.liked_card();
        let cards: Vec<Item> = match self.tv.library_tab {
            0 => liked.iter().chain(&library.playlists).map(Item::Card).collect(),
            1 => library.albums.iter().map(Item::Card).collect(),
            _ => library.artists.iter().map(Item::Card).collect(),
        };
        let area = Rect::from_min_max(Pos2::new(body.left(), body.top() + 58.0), body.max);
        if cards.is_empty() {
            line("There is nothing here yet.", 15.0, Regular, t.sub).center(ui.painter(), area.center());
        }
        let mut child = ui.new_child(UiBuilder::new().id_salt("tv_grid").max_rect(area));
        child.set_clip_rect(area);
        let name = format!("library{}", self.tv.library_tab);
        let height = self.tv_grid_height(area, cards.len());
        let range = self.tv_grid_range(&child, area, &name, cards.len());
        let y = area.top() - self.tv_follow(ui, key((&name, "y")), range, area.height(), height + EDGE);
        self.tv_grid(&child, Rect::from_min_size(Pos2::new(area.left(), y), area.size()), area, &name, &cards);

        let mut x = body.left() + SIDE;
        for (i, label) in ["Playlists", "Albums", "Artists"].into_iter().enumerate() {
            let on = self.tv.library_tab == i;
            let (pressed, right) = self.tv_pill(ui, Pos2::new(x, body.top() + 26.0), "", label, Zone::Row(0), on);
            if pressed {
                self.tv.library_tab = i;
            }
            x = right + 10.0;
        }
    }

    fn tv_columns(area: Rect) -> usize {
        (((area.width() - SIDE * 2.0 + CARD_GAP) / (CARD + CARD_GAP) + 0.02) as usize).max(1)
    }

    fn tv_grid_height(&self, area: Rect, cards: usize) -> f32 {
        cards.div_ceil(Self::tv_columns(area)) as f32 * (CARD_H + 16.0) + 10.0
    }

    /// Where the selected card's row is, measured from the top of the grid.
    fn tv_grid_range(&self, ui: &Ui, area: Rect, name: &str, cards: usize) -> Option<Rangef> {
        let focused = ui.memory(|m| m.focused())?;
        let i = (0..cards).find(|i| key((name, *i)) == focused)?;
        let top = (i / Self::tv_columns(area)) as f32 * (CARD_H + 16.0);
        Some(Rangef::new(top, top + CARD_H + 60.0))
    }

    /// Cards in columns, drawn from the top left of `r` as far as `view` reaches.
    fn tv_grid(&mut self, ui: &Ui, r: Rect, view: Rect, name: &str, cards: &[Item]) {
        let columns = Self::tv_columns(r);
        for (i, item) in cards.iter().enumerate() {
            let min = r.min
                + Vec2::new(SIDE + (i % columns) as f32 * (CARD + CARD_GAP), 8.0 + (i / columns) as f32 * (CARD_H + 16.0));
            // One more row in both directions, for the arrows to go to
            if min.y > view.top() - CARD_H * 2.5 && min.y < view.bottom() + CARD_H * 1.5 {
                self.tv_card(ui, min, key((name, i)), Zone::List, item);
            }
        }
    }

    fn tv_page(&mut self, ui: &mut Ui, body: Rect, uri: &str) {
        let t = self.theme;
        let Some(page) = self.pages.get(uri).cloned() else {
            match self.page_errors.get(uri).cloned() {
                None => spinner(ui.painter(), body.center(), 18.0, t.sub),
                Some(e) => {
                    widgets::message(ui, body.center(), icon::WARNING_CIRCLE, "This page could not be loaded", &e, &t);
                    if self.tv_pill(ui, body.center() + Vec2::new(-52.0, 82.0), "", "Try again", Zone::List, true).0 {
                        self.page_errors.remove(uri);
                        self.send(Command::LoadPage(uri.to_string()));
                    }
                }
            }
            return;
        };
        self.tv.hint = if page.kind == Kind::Liked { Some(t.accent) } else { page.cover.as_deref().and_then(images::color) };
        const COLUMN: f32 = 232.0;
        self.tv_about(ui, Rect::from_min_size(body.min + Vec2::new(SIDE, 6.0), Vec2::new(COLUMN, body.height())), &page);

        let area = Rect::from_min_max(Pos2::new(body.left() + SIDE + COLUMN + 26.0, body.top()), Pos2::new(body.right() - SIDE + 14.0, body.bottom()));
        let mut child = ui.new_child(UiBuilder::new().id_salt("tv_tracks").max_rect(area));
        child.set_clip_rect(area);
        let ui = &child;
        let artist = page.kind == Kind::Artist;
        let rows = if artist { page.tracks.len().min(ARTIST_TOP) } else { page.tracks.len() };
        let cards: Vec<Item> = page.releases.iter().map(|r| Item::Card(&r.card)).collect();
        let grid_name = format!("releases {uri}");
        // The grid brings the margin of the whole screen, of which the rows need only a little.
        let grid = area.translate(Vec2::new(14.0 - SIDE, 0.0));
        let grid = Rect::from_min_max(grid.min, Pos2::new(area.right() - 14.0 + SIDE, grid.bottom()));
        let head = if cards.is_empty() { 0.0 } else { 54.0 };
        let list_h = rows as f32 * ROW_H;
        let grid_h = if cards.is_empty() { 0.0 } else { self.tv_grid_height(grid, cards.len()) };

        let focused = ui.memory(|m| m.focused());
        let row = |i: usize, part: &str| key((uri, i, part));
        let selected = focused.and_then(|f| (0..rows).find(|i| row(*i, "row") == f || row(*i, "heart") == f));
        let range = match selected {
            Some(i) => Some(Rangef::new((i as f32 - 2.0) * ROW_H, (i as f32 + 3.0) * ROW_H + EDGE)),
            None => self.tv_grid_range(ui, grid, &grid_name, cards.len()).map(|r| Rangef::new(list_h + r.min - 10.0, list_h + head + r.max)),
        };
        let y = area.top() - self.tv_follow(ui, key((uri, "y")), range, area.height(), list_h + head + grid_h + EDGE);
        let near = selected.unwrap_or(0);
        for i in 0..rows {
            let r = Rect::from_min_size(Pos2::new(area.left(), y + i as f32 * ROW_H), Vec2::new(area.width(), ROW_H));
            // While scrolling, the selection may be ahead of what is on screen.
            if r.intersects(area.expand(ROW_H * 2.0)) || i.abs_diff(near) <= 2 {
                let context = (!artist).then_some(page.uri.as_str());
                self.tv_track(ui, r, &page, i, (row(i, "row"), row(i, "heart")), context);
            }
        }
        if rows == 0 && cards.is_empty() {
            line("There is nothing here yet.", 15.0, Regular, t.sub).center(ui.painter(), area.center());
        }
        if !cards.is_empty() {
            line("Discography", 19.0, Display, t.text).left(ui.painter(), Pos2::new(area.left() + 14.0, y + list_h + 30.0));
            let at = Rect::from_min_size(Pos2::new(grid.left(), y + list_h + head), grid.size());
            self.tv_grid(ui, at, area, &grid_name, &cards);
        }
    }

    /// Cover, name and buttons of a page.
    fn tv_about(&mut self, ui: &Ui, r: Rect, page: &Page) {
        let t = self.theme;
        let p = ui.painter();
        let art = Rect::from_min_size(r.min, Vec2::splat(208.0));
        let (shape, radius) = if page.kind == Kind::Artist { (CoverShape::Circle, 104.0) } else { (CoverShape::Rounded(10.0), 10.0) };
        widgets::shadow(p, art, radius, 36, 120);
        cover(ui, art, page.cover.as_deref(), shape, page.kind == Kind::Liked, &t);
        let fits = |text: &str, size: f32| line(text, size, Display, t.text).width(p) <= r.width();
        let mut y = art.bottom() + 34.0;
        match [30.0, 26.0, 22.0].into_iter().find(|s| fits(&page.name, *s)) {
            Some(size) => {
                line(&page.name, size, Display, t.text).left(p, Pos2::new(r.left(), y));
            }
            None => {
                let breaks = page.name.match_indices(' ').map(|b| b.0);
                let at = breaks.filter(|b| fits(&page.name[..*b], 22.0)).last().unwrap_or(0);
                for part in [&page.name[..at], page.name[at..].trim_start()].into_iter().filter(|p| !p.is_empty()) {
                    line(part, 22.0, Display, t.text).max(r.width()).left(p, Pos2::new(r.left(), y));
                    y += 27.0;
                }
                y -= 27.0;
            }
        }
        let soft = mix(t.sub, t.text, 0.35);
        let by: Vec<&str> = page.by.iter().map(|b| b.name.as_str()).collect();
        let by = if page.kind == Kind::Artist { "Artist".to_string() } else { by.join(", ") };
        line(&by, 15.0, Medium, soft).max(r.width()).left(p, Pos2::new(r.left(), y + 30.0));
        let songs = page.tracks.iter().map(|t| t.duration_ms).sum();
        let mut meta = match page.kind {
            Kind::Artist => text::count(page.releases.len(), "release"),
            _ => format!("{}  •  {}", text::count(page.tracks.len(), "song"), text::total_time(songs)),
        };
        if let Some(year) = page.year {
            meta = format!("{year}  •  {meta}");
        }
        line(&meta, 13.0, Regular, t.sub).max(r.width()).left(p, Pos2::new(r.left(), y + 53.0));

        let y = y + 96.0;
        let playing = self.is_context(&page.uri) && self.is_playing();
        let (ic, label) = if playing { (icon::PAUSE, "Pause") } else { (icon::PLAY, "Play") };
        let (play, right) = self.tv_pill(ui, Pos2::new(r.left(), y), ic, label, Zone::Side, true);
        if play {
            self.play_context(&page.uri);
        }
        if page.kind != Kind::Artist && self.tv_round(ui, Pos2::new(right + 33.0, y), 21.0, icon::SHUFFLE, "Shuffle play", Zone::Side, false) {
            self.send(Command::PlayShuffled(page.uri.clone()));
        }
    }

    fn tv_track(&mut self, ui: &Ui, r: Rect, page: &Page, i: usize, ids: (Id, Id), context: Option<&str>) {
        let t = self.theme;
        let track = &page.tracks[i];
        let (resp, k) = self.tv_item(ui, r, ids.0, Zone::List, &track.title);
        let y = r.center().y;
        let p = ui.painter();
        if ui.is_rect_visible(r) {
            p.rect_filled(r.shrink2(Vec2::new(0.0, 1.0)), rounding(11.0), fade(t.text, k));
        }
        let heart = Pos2::new(r.right() - 34.0, y);
        let liked = self.liked.contains(&track.uri);
        let area = Rect::from_center_size(heart, Vec2::splat(40.0));
        let (like, h) = self.tv_item(ui, area, ids.1, Zone::List, if liked { "Remove from Liked Songs" } else { "Save to Liked Songs" });
        if ui.is_rect_visible(r) {
            let live = self.is_current(&track.uri);
            let (strong, soft) = (if live { t.accent } else { t.text }, mix(t.sub, t.base, k));
            let mut x = r.left() + 14.0;
            if page.kind == Kind::Album {
                line(&(i + 1).to_string(), 15.0, Num, soft).center(p, Pos2::new(x + 14.0, y));
                x += 42.0;
            } else {
                let art = Rect::from_min_size(Pos2::new(x, y - 22.0), Vec2::splat(44.0));
                cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(6.0), false, &t);
                x += 58.0;
            }
            let end = heart.x - 30.0;
            let time = line(&text::time(track.duration_ms), 14.0, Num, soft).right(p, Pos2::new(end, y));
            let mut w = end - time - 16.0 - x;
            if live {
                let playing = self.is_playing();
                self.animate |= playing;
                equalizer(p, Pos2::new(end - time - 24.0, y), mix(t.accent, t.base, k), playing);
                w -= 30.0;
            }
            line(&track.title, 16.0, Semi, mix(strong, t.base, k)).max(w).left(p, Pos2::new(x, y - 10.0));
            line(&track.artist_line(), 13.0, Regular, soft).max(w).left(p, Pos2::new(x, y + 11.0));
            p.circle_filled(heart, 20.0, fade(t.text, h));
            let c = if liked { t.accent } else { t.faint };
            glyph(p, heart, icon::HEART, 20.0, mix(c, t.base, h.max(k)), liked);
        }
        if like.clicked() {
            self.toggle_like(&track.uri);
        } else if resp.clicked() {
            self.tv_play(track, context);
        }
    }

    /// A row with an icon, a label and something at its end.
    fn tv_row(&mut self, ui: &Ui, r: Rect, id: Id, ic: &str, label: &str, end: &str) -> bool {
        let t = self.theme;
        let (resp, k) = self.tv_item(ui, r, id, Zone::List, label);
        let p = ui.painter();
        p.rect_filled(r, rounding(12.0), mix(fade(t.text, 0.07), t.text, k));
        let y = r.center().y;
        glyph(p, Pos2::new(r.left() + 28.0, y), ic, 20.0, mix(t.sub, t.base, k), false);
        let used = line(end, 14.0, Medium, mix(t.sub, t.base, k)).max(r.width() * 0.5).right(p, Pos2::new(r.right() - 20.0, y));
        line(label, 16.0, Medium, mix(t.text, t.base, k)).max(r.width() - 90.0 - used).left(p, Pos2::new(r.left() + 54.0, y));
        resp.clicked()
    }

    fn tv_settings(&mut self, ui: &Ui, body: Rect) {
        let t = self.theme;
        let before = self.settings.clone();
        let left = body.left() + SIDE;
        let p = ui.painter();
        line("Theme", 19.0, Display, t.text).left(p, Pos2::new(left, body.top() + 18.0));
        let focused = ui.memory(|m| m.focused());
        let (w, step) = (132.0, 148.0);
        let at = PRESETS.iter().position(|t| Some(key(("theme", t.id))) == focused);
        let range = at.map(|i| Rangef::new(i as f32 * step - 60.0, i as f32 * step + w + 60.0));
        let total = PRESETS.len() as f32 * step - (step - w);
        let x = left - self.tv_follow(ui, key("themes"), range, body.width() - SIDE * 2.0, total);
        for (i, preset) in PRESETS.iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(x + i as f32 * step, body.top() + 44.0), Vec2::new(w, 76.0));
            let (resp, k) = self.tv_item(ui, r, key(("theme", preset.id)), Zone::Row(0), preset.name);
            let on = self.settings.theme == preset.id;
            p.rect_filled(r, rounding(11.0), preset.base);
            let inner = Rect::from_min_max(r.min + Vec2::new(12.0, 12.0), r.max - Vec2::new(12.0, 12.0));
            p.rect_filled(inner, rounding(6.0), preset.hover);
            p.circle_filled(inner.left_center() + Vec2::new(22.0, 0.0), 11.0, preset.accent);
            for (n, length) in [(-7.0, 44.0), (7.0, 28.0)] {
                let bar = Rect::from_min_size(inner.left_center() + Vec2::new(44.0, n - 2.5), Vec2::new(length, 5.0));
                p.rect_filled(bar, rounding(2.5), if n < 0.0 { preset.text } else { preset.sub });
            }
            let ring = if k > 0.0 { Stroke::new(3.0_f32, fade(t.text, k)) } else { Stroke::new(1.0_f32, t.line) };
            p.rect_stroke(r, rounding(11.0), ring, StrokeKind::Outside);
            let c = if on { t.accent } else { mix(t.sub, t.text, k) };
            line(preset.name, 14.0, Semi, c).center(p, Pos2::new(r.center().x, r.bottom() + 20.0));
            if resp.clicked() {
                self.settings.theme = preset.id.into();
            }
        }

        let mut y = body.top() + 164.0;
        let mut row = |app: &mut Self, ic, label: &str, end: &str| {
            let r = Rect::from_min_size(Pos2::new(left, y), Vec2::new(body.width() - SIDE * 2.0, 50.0));
            y += 56.0;
            app.tv_row(ui, r, key(("setting", label)), ic, label, end)
        };
        let on = if self.settings.adaptive_accent { "On" } else { "Off" };
        if row(self, icon::PALETTE, "Take colours from the album art", on) {
            self.settings.adaptive_accent = !self.settings.adaptive_accent;
        }
        if row(self, icon::ARROWS_CLOCKWISE, "Refresh library", "") {
            self.send(Command::ReloadLibrary);
            self.toast("Refreshing your library…", false);
        }
        let name = self.library.display_name.clone();
        if row(self, icon::USER_CIRCLE, if name.is_empty() { "Sign in" } else { "Sign in again" }, &name) {
            self.session_error = Some("not signed in".into());
            self.library = Default::default();
            self.send(Command::Login);
            self.open(View::Home);
        }
        let about = format!("Spotifast {}  •  metadata by librespot  •  Not affiliated with Spotify", env!("CARGO_PKG_VERSION"));
        line(&about, 12.5, Regular, t.faint).left(p, Pos2::new(left, y + 14.0));
        if self.settings != before {
            self.settings_changed();
        }
    }

    /// Where the music plays. Slides over whatever is open.
    fn tv_devices(&mut self, ui: &Ui, screen: Rect) {
        let t = self.theme;
        let p = ui.painter();
        p.rect_filled(screen, 0.0, Color32::from_black_alpha(150));
        let r = Rect::from_min_max(Pos2::new(screen.right() - 420.0, screen.top()), screen.max);
        p.rect_filled(r, 0.0, t.raised);
        let left = r.left() + 32.0;
        line("Play on", 26.0, Display, t.text).left(p, Pos2::new(left, r.top() + EDGE + 24.0));
        let mut y = r.top() + EDGE + 64.0;
        for d in self.devices.clone() {
            let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(r.right() - SIDE - left, 54.0));
            y += 62.0;
            if self.tv_row(ui, row, key(("device", &d.id)), icon::SPEAKER_HIGH, &d.name, "") {
                self.send(Command::Transfer(d.id));
                self.device_menu = false;
            }
        }
        if self.devices.is_empty() {
            for text in ["No player is on right now. Open Spotifast", "or Spotify on a computer, phone or speaker", "and it appears here by itself."] {
                line(text, 14.5, Regular, t.sub).left(p, Pos2::new(left, y + 6.0));
                y += 24.0;
            }
            if self.tv_pill(ui, Pos2::new(left, y + 30.0), "", "Close", Zone::List, false).0 {
                self.device_menu = false;
            }
        }
    }

    // ───────────── now playing ─────────────

    fn tv_playing(&mut self, ui: &mut Ui, rect: Rect) {
        let normal = self.theme;
        self.theme = normal.on_artwork();
        self.tv_playing_contents(ui, rect);
        self.theme = normal;
    }

    fn tv_playing_contents(&mut self, ui: &mut Ui, rect: Rect) {
        let t = self.theme;
        let track = self.current().cloned();
        let art = self.backdrop(ui, rect, track.as_ref());
        let Some(track) = track else {
            widgets::message(ui, rect.center(), icon::MUSIC_NOTES, "Nothing playing", "Pick a song to start.", &t);
            return;
        };
        if self.lyrics_requested.insert(track.uri.clone()) {
            self.send(Command::LoadLyrics(track.uri.clone()));
        }
        let visual = self.settings.visual;
        let playing = self.is_playing();
        let left = rect.left() + SIDE;
        let right = rect.right() - SIDE;
        let bar_y = rect.bottom() - EDGE - 76.0;
        let body = Rect::from_min_max(Pos2::new(left, rect.top() + EDGE + 6.0), Pos2::new(right, bar_y - 22.0));
        if visual == Visual::Lyrics {
            self.tv_cover_and_lyrics(ui, body, &track);
        } else {
            let colors = art.map_or((t.accent, t.text), |a| (a.color, a.second));
            if self.visuals.step(playing) {
                ui.ctx().request_repaint();
            }
            self.stage(ui, rect, body, &track, colors);
        }

        // Visuals get the screen to themselves after a while.
        let idle = visual != Visual::Lyrics && playing && !self.device_menu && self.pointer_moved.elapsed() > LINGER;
        let shown = ui.ctx().animate_bool_with_time(Id::new("tv_controls"), !idle, 0.4);
        let mut child = ui.new_child(UiBuilder::new().id_salt("tv_controls").max_rect(rect));
        child.multiply_opacity(shown);
        let ui = &child;
        let p = ui.painter();

        let y = rect.bottom() - EDGE - 28.0;
        let c = rect.center().x;
        let (ic, label) = if playing { (icon::PAUSE, "Pause") } else { (icon::PLAY, "Play") };
        // One id for both states, or the selection would be lost with every press.
        let r = Rect::from_center_size(Pos2::new(c, y), Vec2::splat(56.0));
        let (resp, k) = self.tv_item(ui, r, key("toggle"), Zone::Row(1), label);
        p.circle_filled(r.center(), 28.0 + 3.0 * k, mix(fade(t.text, 0.16), t.text, k));
        glyph(p, r.center(), ic, 25.0, mix(t.text, t.base, k), true);
        if self.pending.is_some() {
            spinner(p, r.center(), 33.0, t.text);
        }
        if resp.clicked() {
            self.send(Command::TogglePlay);
        }
        let zone = Zone::Row(1);
        if self.tv_round(ui, Pos2::new(c - 68.0, y), 23.0, icon::SKIP_BACK, "Previous", zone, false) {
            self.send(Command::Prev);
        }
        if self.tv_round(ui, Pos2::new(c + 68.0, y), 23.0, icon::SKIP_FORWARD, "Next", zone, false) {
            self.send(Command::Next);
        }
        if self.tv_round(ui, Pos2::new(c - 128.0, y), 23.0, icon::SHUFFLE, "Shuffle", zone, self.player.shuffle) {
            self.toggle_shuffle();
        }
        let repeat = if self.player.repeat == Repeat::Track { icon::REPEAT_ONCE } else { icon::REPEAT };
        if self.tv_round(ui, Pos2::new(c + 128.0, y), 23.0, repeat, "Repeat", zone, self.player.repeat != Repeat::Off) {
            self.cycle_repeat();
        }
        let liked = self.liked.contains(&track.uri);
        if self.tv_round(ui, Pos2::new(left + 23.0, y), 23.0, icon::HEART, "Like", zone, liked) {
            self.toggle_like(&track.uri);
        }
        if self.tv_round(ui, Pos2::new(right - 23.0, y), 23.0, icon::DEVICES, "Play on", zone, false) {
            self.device_menu = true;
        }
        if self.tv_round(ui, Pos2::new(right - 81.0, y), 23.0, icon::SPARKLE, "Change visual", zone, false) {
            self.settings.visual = Visual::ALL[(visual as usize + 1) % Visual::ALL.len()];
            self.settings_changed();
        }
        let names = ["Lyrics", "Halo", "Spectrum", "Aurora"];
        line(names[self.settings.visual as usize], 13.0, Medium, t.sub).right(p, Pos2::new(right - 116.0, y));

        // Position; left and right move through the song while it is selected.
        let bar = Rect::from_min_max(Pos2::new(left + 56.0, bar_y - 3.0), Pos2::new(right - 56.0, bar_y + 3.0));
        let (_, k) = self.tv_item(ui, bar.expand2(Vec2::new(0.0, 9.0)), key("seek"), Zone::Row(0), "Position");
        let bar = bar.expand2(Vec2::new(0.0, k * 1.5));
        let at = self.position_ms().min(track.duration_ms);
        let done = at as f32 / track.duration_ms.max(1) as f32;
        p.rect_filled(bar, rounding(bar.height() * 0.5), fade(t.text, 0.22));
        let end = bar.left() + bar.width() * done;
        p.rect_filled(Rect::from_min_max(bar.min, Pos2::new(end, bar.bottom())), rounding(bar.height() * 0.5), t.text);
        if k > 0.0 {
            p.circle_filled(Pos2::new(end, bar_y), 10.0 * k, t.text);
        }
        line(&text::time(at), 14.0, Num, t.sub).left(p, Pos2::new(left, bar_y));
        line(&text::time(track.duration_ms), 14.0, Num, t.sub).right(p, Pos2::new(right, bar_y));
    }

    fn tv_cover_and_lyrics(&mut self, ui: &mut Ui, body: Rect, track: &Track) {
        let t = self.theme;
        let words = !matches!(self.lyrics.get(&track.uri), Some(None));
        let k = ui.ctx().animate_bool_with_time(Id::new("tv_split"), words, 0.25);
        let size = (body.height() - 84.0).min(300.0);
        let x = egui::lerp(body.center().x - size * 0.5..=body.left(), k);
        let art = Rect::from_min_size(Pos2::new(x, body.top()), Vec2::splat(size));
        widgets::shadow(ui.painter(), art, 12.0, 60, 130);
        cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(12.0), false, &t);
        let p = ui.painter();
        let by = track.artist_line();
        let title = line(&track.title, 25.0, Display, t.text);
        let by = line(&by, 16.0, Regular, t.sub);
        if !words {
            title.max(body.width()).center(p, Pos2::new(art.center().x, art.bottom() + 34.0));
            by.max(body.width()).center(p, Pos2::new(art.center().x, art.bottom() + 63.0));
        } else {
            title.max(size + 20.0).left(p, Pos2::new(x, art.bottom() + 34.0));
            by.max(size + 20.0).left(p, Pos2::new(x, art.bottom() + 63.0));
            let area = Rect::from_min_max(Pos2::new(body.left() + size + 56.0, body.top()), body.max);
            let mut child = ui.new_child(UiBuilder::new().id_salt("tv_lyrics").max_rect(area));
            child.set_clip_rect(area);
            self.lyrics_view(&mut child, 29.0, 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str, zone: Zone, x: f32, y: f32, w: f32, h: f32) -> Target {
        Target { id: Id::new(name), zone, rect: Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)) }
    }

    fn go(all: &[Target], from: &str, direction: Key) -> Option<Id> {
        let from = *all.iter().find(|t| t.id == Id::new(from)).unwrap();
        next(from, all, direction).map(|t| t.id)
    }

    #[test]
    fn rows_of_cards() {
        let card = |name: &str, row: usize, x: f32, y: f32| at(name, Zone::Row(row), x, y, 150.0, 200.0);
        let all = [
            at("tab", Zone::Bar, 100.0, 27.0, 80.0, 38.0),
            // The first row is scrolled away.
            card("a", 0, 48.0, -130.0),
            card("b1", 1, 48.0, 126.0),
            card("b5", 1, 744.0, 126.0),
            card("short", 2, 48.0, 390.0),
            card("d5", 3, 744.0, 650.0),
        ];
        let id = |name: &str| Some(Id::new(name));
        assert_eq!(go(&all, "b1", Key::ArrowUp), id("a"));
        assert_eq!(go(&all, "a", Key::ArrowDown), id("b1"));
        assert_eq!(go(&all, "b5", Key::ArrowDown), id("short"));
        assert_eq!(go(&all, "b1", Key::ArrowRight), id("b5"));
        assert_eq!(go(&all, "b1", Key::ArrowLeft), None);
        assert_eq!(go(&all, "d5", Key::ArrowDown), None);
        let top = [all[0], at("b1", Zone::Row(1), 48.0, 126.0, 150.0, 200.0)];
        assert_eq!(go(&top, "b1", Key::ArrowUp), id("tab"));
    }

    #[test]
    fn page_with_a_list() {
        let row = |name: &str, y: f32| at(name, Zone::List, 306.0, y, 620.0, 60.0);
        let heart = |name: &str, y: f32| at(name, Zone::List, 872.0, y + 10.0, 40.0, 40.0);
        let all = [
            at("tab", Zone::Bar, 100.0, 27.0, 80.0, 38.0),
            at("play", Zone::Side, 48.0, 400.0, 100.0, 42.0),
            at("shuffle", Zone::Side, 160.0, 400.0, 42.0, 42.0),
            row("r1", 85.0),
            heart("h1", 85.0),
            row("r2", 145.0),
            heart("h2", 145.0),
            row("r6", 385.0),
            at("card1", Zone::List, 320.0, 500.0, 150.0, 200.0),
            at("card2", Zone::List, 496.0, 500.0, 150.0, 200.0),
        ];
        let id = |name: &str| Some(Id::new(name));
        assert_eq!(go(&all, "r1", Key::ArrowDown), id("r2"));
        assert_eq!(go(&all, "r1", Key::ArrowRight), id("h1"));
        assert_eq!(go(&all, "h1", Key::ArrowDown), id("h2"));
        assert_eq!(go(&all, "h1", Key::ArrowLeft), id("r1"));
        assert_eq!(go(&all, "r1", Key::ArrowUp), id("tab"));
        assert_eq!(go(&all, "r2", Key::ArrowLeft), id("shuffle"));
        assert_eq!(go(&all, "play", Key::ArrowRight), id("shuffle"));
        assert_eq!(go(&all, "shuffle", Key::ArrowRight), id("r6"));
        assert_eq!(go(&all, "play", Key::ArrowUp), id("tab"));
        assert_eq!(go(&all, "play", Key::ArrowDown), None);
        assert_eq!(go(&all, "r6", Key::ArrowDown), id("card1"));
        assert_eq!(go(&all, "card1", Key::ArrowRight), id("card2"));
    }
}
