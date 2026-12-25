//! Home, search and the card grids they share.

use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;

use super::text::{Weight::*, line};
use super::widgets::{self, *};
use super::phone::{self, pad};
use super::{App, View, touch};
use crate::model::{Card, Command, Kind};
use crate::soloist::{self, Setup};
use crate::theme::{Theme, mix};
use crate::{images, os};

const CARD_GAP: f32 = 4.0;
const CARD_PAD: f32 = 10.0;

/// Equal-width card columns that fill the available width.
pub struct Grid {
    pub columns: usize,
    pub width: f32,
    pub height: f32,
}

impl Grid {
    pub fn new(available: f32) -> Self {
        // Cards bleed into the page margin so their artwork, not their padding, aligns with it.
        let available = available + 2.0 * CARD_PAD;
        let columns = (((available + CARD_GAP) / (190.0 + CARD_GAP)).floor() as usize).max(2);
        let width = (available - CARD_GAP * (columns - 1) as f32) / columns as f32;
        Self { columns, width, height: width + 46.0 }
    }

    pub fn cell(&self, origin: Pos2, i: usize) -> Rect {
        let (col, row) = ((i % self.columns) as f32, (i / self.columns) as f32);
        Rect::from_min_size(
            Pos2::new(origin.x - CARD_PAD + col * (self.width + CARD_GAP), origin.y + row * (self.height + CARD_GAP)),
            Vec2::new(self.width, self.height),
        )
    }
}

impl App {
    pub(super) fn card(&mut self, ui: &Ui, r: Rect, c: &Card, subtitle: &str) {
        if !ui.is_rect_visible(r) {
            return;
        }
        let t = self.theme;
        let resp = hit(ui, r, ("card", &c.uri, r.left() as i32), &c.name);
        let over = !phone::touch() && ui.rect_contains_pointer(r) && self.menu.is_none();
        let h = ui.ctx().animate_bool_with_time(resp.id.with("over"), over, 0.12);
        let p = ui.painter();
        if h > 0.0 {
            p.rect_filled(r, rounding(10.0), fade(t.text, 0.07 * h));
        }
        let art = Rect::from_min_size(r.min + Vec2::splat(CARD_PAD), Vec2::splat(r.width() - 2.0 * CARD_PAD));
        let circle = c.kind.is_round();
        let shape = if circle { CoverShape::Circle } else { CoverShape::Rounded(7.0) };
        cover(ui, art, c.cover.as_deref(), shape, c.kind == Kind::Liked, &t);
        let live = self.is_context(&c.uri);
        let w = art.width();
        let color = if live { t.accent } else { t.text };
        line(&c.name, 14.0, Semi, color).max(w).left(p, Pos2::new(art.left(), art.bottom() + 17.0));
        line(subtitle, 12.5, Regular, t.sub).max(w).left(p, Pos2::new(art.left(), art.bottom() + 36.0));

        let playing = live && self.is_playing();
        let show = if playing { 1.0 } else { h };
        if show > 0.0 && c.kind != Kind::User {
            let at = art.right_bottom() - Vec2::new(29.0, 29.0 - 6.0 * (1.0 - show));
            widgets::shadow(p, Rect::from_center_size(at, Vec2::splat(42.0)), 21.0, 16, (110.0 * show) as u8);
            let colors = (fade(t.accent, show), fade(t.on_accent, show));
            if play_button(ui, at, 44.0, playing, ("fab", &c.uri, r.left() as i32), colors).clicked() {
                self.play_context(&c.uri);
                return;
            }
        }
        if resp.clicked() {
            self.open_uri(&c.uri);
        }
        self.card_menu(ui, &resp, c);
    }

    // ───────────── home ─────────────

    pub(super) fn home(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let library = self.library.clone();
        if library.username.is_empty() && self.session_error.is_some() {
            self.signed_out(ui);
            return;
        }
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut tiles = self.recent.clone();
        if let Some(liked) = self.liked_card().filter(|l| !tiles.iter().any(|c| c.uri == l.uri)) {
            tiles.insert(0, liked);
        }
        for p in &library.playlists {
            if tiles.len() >= 8 {
                break;
            }
            if !tiles.iter().any(|c| c.uri == p.uri) {
                tiles.push(p.clone());
            }
        }
        let mut hovered: Option<Card> = None;

        let busy = self.feed_loading.contains("home") && self.feeds.contains_key("home") && self.started.elapsed().as_secs() > 8;
        let out = touch::scroll("home").refresh(busy).show(ui, |ui| {
            let w = ui.available_width();
            let columns = ((w - pad() * 2.0) / 250.0).floor().clamp(2.0, 4.0) as usize;
            let rows = tiles.len().min(8).div_ceil(columns);
            const CHIPS: f32 = 44.0;
            let head_h = 78.0 + CHIPS + rows as f32 * 66.0 + 10.0;
            let (head, _) = ui.allocate_exact_size(Vec2::new(w, head_h), Sense::hover());
            let tint = self.home_tint.unwrap_or(t.raised);
            let above = Rect::from_min_max(Pos2::new(head.left(), head.top() - 400.0), Pos2::new(head.right(), head.top()));
            ui.painter().rect_filled(above, 0.0, tint);
            widgets::wash(ui.painter(), Rect::from_min_size(head.min, Vec2::new(w, 330.0)), tint, t.surface);

            let greeting = match chrono::Timelike::hour(&chrono::Local::now()) {
                5..=11 => "Good morning",
                12..=17 => "Good afternoon",
                _ => "Good evening",
            };
            let name = library.display_name.split_whitespace().next().unwrap_or("");
            let hello = if name.is_empty() { greeting.to_string() } else { format!("{greeting}, {name}") };
            line(&hello, 29.0, Display, t.text)
                .max(w - pad() * 2.0)
                .left(ui.painter(), Pos2::new(head.left() + pad(), head.top() + 43.0));

            let places = [("New releases", "new"), ("Friends", "friends"), ("Your top music", "top:0")];
            let names = places.map(|p| p.0);
            if let Some(i) = chips(ui, Pos2::new(head.left() + pad(), head.top() + 88.0), &names, usize::MAX, &t) {
                self.open(View::Feed(places[i].1.into()));
            }

            let tw = (w - pad() * 2.0 - 10.0 * (columns - 1) as f32) / columns as f32;
            for (i, c) in tiles.iter().take(rows * columns).take(8).enumerate() {
                let min = Pos2::new(
                    head.left() + pad() + (i % columns) as f32 * (tw + 10.0),
                    head.top() + 78.0 + CHIPS + (i / columns) as f32 * 66.0,
                );
                if self.tile(ui, Rect::from_min_size(min, Vec2::new(tw, 56.0)), c) {
                    hovered = Some(c.clone());
                }
            }

            if library.username.is_empty() && self.recent.is_empty() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 160.0), Sense::hover());
                spinner(ui.painter(), r.center(), 14.0, t.sub);
                return;
            }
            let (made, own): (Vec<Card>, Vec<Card>) =
                library.playlists.iter().cloned().partition(|p| p.subtitle == "Spotify");
            let recent: Vec<Card> = self.recent.iter().skip(8).cloned().collect();
            match self.feeds.get("home").cloned() {
                Some(home) => {
                    for s in &home.shelves {
                        self.shelf(ui, &s.title, &s.cards);
                    }
                }
                None => self.shelf(ui, "Made for you", &made),
            }
            self.shelf(ui, "Recently played", &recent);
            self.shelf(ui, "Your playlists", &own);
            self.shelf(ui, "Saved albums", &library.albums);
            self.shelf(ui, "Artists you follow", &library.artists);
            ui.add_space(20.0);
        });

        self.begins_with(self.home_tint.unwrap_or(t.raised), out.offset);
        if out.refresh {
            self.send(Command::LoadRecent);
            self.load_feed("home");
        }

        // The backdrop drifts towards the artwork under the pointer.
        let source = hovered.or_else(|| tiles.first().cloned());
        let target = source.and_then(|c| match c.kind {
            Kind::Liked => Some(t.accent),
            _ => c.cover.as_deref().and_then(images::color),
        });
        if let Some(target) = target.map(|c| t.wash(c)) {
            self.drift(ui, target);
        }
    }

    /// Move the backdrop's colour a little closer to `target`.
    pub(super) fn drift(&mut self, ui: &Ui, target: Color32) {
        let from = self.home_tint.unwrap_or(self.theme.raised);
        let next = mix(from, target, 1.0 - (-ui.input(|i| i.stable_dt).min(0.1) * 7.0).exp());
        let distance = |a: Color32, b: Color32| {
            a.r().abs_diff(b.r()) as u32 + a.g().abs_diff(b.g()) as u32 + a.b().abs_diff(b.b()) as u32
        };
        // `mix` rounds, so the last few steps would never complete on their own.
        let settled = next == from || distance(next, target) < 6;
        self.home_tint = Some(if settled { target } else { next });
        if !settled {
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn liked_card(&self) -> Option<Card> {
        let uri = self.liked_uri.clone()?;
        Some(Card { uri, kind: Kind::Liked, name: "Liked Songs".into(), ..Default::default() })
    }

    /// A wide shortcut tile; returns whether it is hovered.
    fn tile(&mut self, ui: &Ui, r: Rect, c: &Card) -> bool {
        let t = self.theme;
        let resp = hit(ui, r, ("tile", &c.uri), &c.name);
        let over = !phone::touch() && ui.rect_contains_pointer(r) && self.menu.is_none();
        let h = ui.ctx().animate_bool_with_time(resp.id.with("over"), over, 0.12);
        let p = ui.painter();
        p.rect_filled(r, rounding(7.0), fade(t.text, 0.08 + 0.08 * h));
        let art = Rect::from_min_size(r.min, Vec2::splat(r.height()));
        let shape = if c.kind.is_round() { CoverShape::Circle } else { CoverShape::Rounded(7.0) };
        let inset = if c.kind == Kind::Artist { 4.0 } else { 0.0 };
        cover(ui, art.shrink(inset), c.cover.as_deref(), shape, c.kind == Kind::Liked, &t);
        let live = self.is_context(&c.uri);
        let playing = live && self.is_playing();
        let room = if over || live { 52.0 } else { 12.0 };
        let (size, gap) = if self.phone { (13.0, 10.0) } else { (14.0, 13.0) };
        let room = if self.phone && live { 42.0 } else { room };
        line(&c.name, size, Semi, if live { t.accent } else { t.text })
            .max(r.right() - art.right() - gap - room)
            .left(p, Pos2::new(art.right() + gap, r.center().y));
        let at = Pos2::new(r.right() - 28.0, r.center().y);
        if over {
            let colors = (fade(t.accent, h), fade(t.on_accent, h));
            if play_button(ui, at, 36.0, playing, ("tile_play", &c.uri), colors).clicked() {
                self.play_context(&c.uri);
                return true;
            }
        } else if live {
            self.animate |= playing;
            equalizer(p, at, t.accent, playing);
        }
        if resp.clicked() {
            self.open_uri(&c.uri);
        }
        self.card_menu(ui, &resp, c);
        over
    }

    // ───────────── search ─────────────

    pub(super) fn search_view(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let rect = ui.max_rect();
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if self.search.text.trim().is_empty() {
            self.search_history(ui);
            return;
        }
        let Some(results) = self.search.results.clone() else {
            spinner(ui.painter(), rect.center(), 16.0, t.sub);
            return;
        };
        if self.search.loading {
            let at = Pos2::new(rect.right() - pad() - 8.0, rect.top() + 36.0);
            spinner(ui.painter(), at, 8.0, t.sub);
        }
        let empty = results.tracks.is_empty()
            && results.people.is_empty()
            && results.artists.is_empty()
            && results.albums.is_empty()
            && results.playlists.is_empty();
        if empty {
            let title = format!("No results for “{}”", results.query);
            widgets::message(ui, rect.center(), icon::MAGNIFYING_GLASS, &title, "Check the spelling or try fewer words.", &t);
            return;
        }
        let tabs = ["All", "Songs", "Artists", "Albums", "Playlists", "People"];
        let line_of_tabs = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 16.0), Pos2::new(rect.right(), rect.top() + 56.0));
        if let Some(i) = chip_row(ui, line_of_tabs, &tabs, self.search.tab, &t) {
            self.search.tab = i;
        }
        let area = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 64.0), rect.max);
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("results").max_rect(area));
        ui.set_clip_rect(area);
        let tab = self.search.tab;
        touch::scroll(("results", &results.query, tab)).show(&mut ui, |ui| {
            let w = ui.available_width();
            let grid_of = |app: &mut Self, ui: &mut Ui, cards: &[Card]| {
                let grid = Grid::new(w - pad() * 2.0);
                let h = cards.len().div_ceil(grid.columns) as f32 * (grid.height + CARD_GAP) + 20.0;
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
                for (i, c) in cards.iter().enumerate() {
                    app.card(ui, grid.cell(r.min + Vec2::new(pad(), 0.0), i), c, &c.subtitle);
                }
            };
            match tab {
                1 => self.result_tracks(ui, &results.tracks, usize::MAX),
                2 => grid_of(self, ui, &results.artists),
                3 => grid_of(self, ui, &results.albums),
                4 => grid_of(self, ui, &results.playlists),
                5 => grid_of(self, ui, &results.people),
                _ => {
                    match results.top.clone().filter(|_| w > 760.0) {
                        Some(top) => {
                            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 48.0 + 4.0 * 56.0 + 8.0), Sense::hover());
                            let y = r.top() + 24.0;
                            let split = r.left() + pad() + (w * 0.36).min(400.0);
                            line("Top result", 20.0, Display, t.text).left(ui.painter(), Pos2::new(r.left() + pad(), y));
                            line("Songs", 20.0, Display, t.text).left(ui.painter(), Pos2::new(split + 30.0, y));
                            let card = Rect::from_min_max(Pos2::new(r.left() + pad(), r.top() + 48.0), Pos2::new(split, r.bottom() - 8.0));
                            self.top_result(ui, card, &top);
                            for (i, tr) in results.tracks.iter().take(4).enumerate() {
                                let min = Pos2::new(split + 16.0, r.top() + 48.0 + i as f32 * 56.0);
                                let row = Rect::from_min_max(min, Pos2::new(r.right() - pad() + 8.0, min.y + 56.0));
                                self.track_row(ui, row, tr, i, i + 1, Kind::Artist, None, false);
                            }
                        }
                        None => {
                            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::hover());
                            line("Songs", 20.0, Display, t.text)
                                .left(ui.painter(), Pos2::new(r.left() + pad(), r.center().y));
                            self.result_tracks(ui, &results.tracks, 5);
                        }
                    }
                    self.shelf(ui, "Artists", &results.artists);
                    self.shelf(ui, "Albums", &results.albums);
                    self.shelf(ui, "Playlists", &results.playlists);
                    self.shelf(ui, "People", &results.people);
                    ui.add_space(16.0);
                }
            }
        });
    }

    fn result_tracks(&mut self, ui: &mut Ui, tracks: &[crate::model::Track], limit: usize) {
        let w = ui.available_width();
        for (i, tr) in tracks.iter().take(limit).enumerate() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 56.0), Sense::hover());
            self.track_row(ui, r.shrink2(Vec2::new(pad() - 8.0, 0.0)), tr, i, i + 1, Kind::Artist, None, false);
        }
        ui.add_space(16.0);
    }

    fn top_result(&mut self, ui: &Ui, r: Rect, c: &Card) {
        let t = self.theme;
        let resp = hit(ui, r, "top_result", &c.name);
        let over = !phone::touch() && ui.rect_contains_pointer(r);
        let h = ui.ctx().animate_bool_with_time(resp.id.with("over"), over, 0.12);
        let p = ui.painter();
        p.rect_filled(r, rounding(10.0), mix(t.raised, t.hover, h));
        let art = Rect::from_min_size(r.min + Vec2::splat(20.0), Vec2::splat(104.0));
        let shape = if c.kind.is_round() { CoverShape::Circle } else { CoverShape::Rounded(7.0) };
        cover(ui, art, c.cover.as_deref(), shape, false, &t);
        let w = r.width() - 40.0;
        line(&c.name, 28.0, Display, t.text).max(w).left(p, Pos2::new(art.left(), art.bottom() + 34.0));
        let sub = if c.kind == Kind::Artist { "Artist".into() } else { format!("{} • {}", c.kind.label(), c.subtitle) };
        line(&sub, 13.0, Regular, t.sub).max(w - 60.0).left(p, Pos2::new(art.left(), art.bottom() + 63.0));
        let playing = self.is_context(&c.uri) && self.is_playing();
        let show = if playing { 1.0 } else { h };
        if show > 0.0 && c.kind != Kind::User {
            let colors = (fade(t.accent, show), fade(t.on_accent, show));
            let at = r.right_bottom() - Vec2::splat(42.0);
            if play_button(ui, at, 48.0, playing, "top_play", colors).clicked() {
                self.play_context(&c.uri);
                return;
            }
        }
        if resp.clicked() {
            self.open_uri(&c.uri);
        }
        self.card_menu(ui, &resp, c);
    }

    /// Before anything is typed: what was searched before, and everything there is to browse.
    fn search_history(&mut self, ui: &mut Ui) {
        const SHOWN: usize = 6;
        let t = self.theme;
        let genres = self.feeds.get("browse").cloned();
        let history = self.search.history.clone();
        let (mut remove, mut clear) = (None, false);
        touch::scroll("search start").show(ui, |ui| {
            let w = ui.available_width();
            if !history.is_empty() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 56.0), Sense::hover());
                let y = r.center().y + 4.0;
                line("Recent searches", 20.0, Display, t.text).left(ui.painter(), Pos2::new(r.left() + pad(), y));
                let l = line("Clear", 12.5, Semi, t.sub);
                let x = r.right() - pad() - l.width(ui.painter());
                clear = link(ui, Pos2::new(x, y), l, "clear_history", t.text).clicked();
            }
            for (i, q) in history.iter().take(SHOWN).enumerate() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 46.0), Sense::hover());
                let r = r.shrink2(Vec2::new(pad() - 8.0, 0.0));
                let resp = hit(ui, r, ("history", i), q);
                if resp.is_pointer_button_down_on() || (!phone::touch() && ui.rect_contains_pointer(r)) {
                    ui.painter().rect_filled(r, rounding(6.0), fade(t.text, 0.07));
                }
                glyph(ui.painter(), Pos2::new(r.left() + 22.0, r.center().y), icon::CLOCK_COUNTER_CLOCKWISE, 18.0, t.sub, false);
                line(q, 14.0, Medium, t.text).max(r.width() - 110.0).left(ui.painter(), Pos2::new(r.left() + 46.0, r.center().y));
                let b = IconButton::new(icon::X, "Remove", t.faint).size(14.0);
                if b.show(ui, Pos2::new(r.right() - 24.0, r.center().y), ("forget", i), &t).clicked() {
                    remove = Some(i);
                } else if resp.clicked() {
                    self.search.text = q.clone();
                    self.submit_search(true);
                }
            }
            match &genres {
                Some(browse) => {
                    self.heading(ui, "Browse all");
                    self.genre_grid(ui, &browse.genres);
                }
                None if history.is_empty() => {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 260.0), Sense::hover());
                    let detail = "Songs, artists, albums, playlists and people appear as you type.";
                    widgets::message(ui, r.center(), icon::MAGNIFYING_GLASS, "Search all of Spotify", detail, &t);
                }
                None => {}
            }
            ui.add_space(20.0);
        });
        if let Some(i) = remove {
            self.search.history.remove(i);
        }
        if clear {
            self.search.history.clear();
        }
        if clear || remove.is_some() {
            crate::store::save("searches", &self.search.history);
        }
    }

    // ───────────── onboarding ─────────────

    pub(super) fn signed_out(&mut self, ui: &mut Ui) {
        if self.pairing_code(ui) {
            return;
        }
        let t = self.theme;
        let c = ui.max_rect().center();
        let why = self.session_error.clone().unwrap_or_default();
        let first = why == "not signed in";
        let (title, detail) = if first {
            let detail = if crate::remote::enabled() {
                "Sign in with a code on Spotify's own site."
            } else {
                "Your browser opens Spotify's own sign-in page. Spotifast never sees your password."
            };
            ("Sign in to see your library", detail)
        } else {
            ("Your library is unavailable", why.as_str())
        };
        widgets::message(ui, c, icon::USER_CIRCLE, title, detail, &t);
        let label = if first { "Sign in with Spotify" } else { "Try again" };
        let w = line(label, 13.0, Semi, t.text).width(ui.painter()) + 32.0;
        let resp = button(ui, c + Vec2::new(w * 0.5, 78.0), label, true, &t);
        if crate::os::is_tv() {
            self.tv_adopt(ui, &resp);
        }
        if resp.clicked() {
            self.send(if first { Command::Login } else { Command::ReloadLibrary });
        }
    }

    /// Guide through installing Soloist and its API key. False when neither is the problem.
    pub(super) fn soloist_setup(&mut self, ui: &mut Ui) -> bool {
        const EVERY: Duration = Duration::from_secs(1);
        let before = self.setup.map(|s| s.0);
        if self.setup.is_none_or(|s| s.1.elapsed() >= EVERY) {
            self.setup = Some((soloist::setup(), Instant::now()));
        }
        let step = self.setup.map_or(Setup::Done, |s| s.0);
        if step == Setup::Done {
            if before.is_some_and(|b| b != Setup::Done) {
                self.engine_error = None;
                self.send(Command::RestartEngine(Box::new(self.settings.clone())));
                return true;
            }
            return false;
        }
        // Continue by itself once the user has done their part elsewhere.
        ui.ctx().request_repaint_after(EVERY);

        let manual = format!("{} setup-api-key", soloist::binary().unwrap_or_default().display());
        let (title, detail, steps, link, url, action) = match step {
            Setup::Install => (
                "Add Spotify's player",
                "Spotifast plays music through Soloist, a free download from Spotify.",
                [
                    "Download Soloist for your system and unpack it".to_string(),
                    format!("Move {} into the folder that opens below", os::SOLOIST),
                    "Come back here; Spotifast continues by itself".to_string(),
                ],
                "Download page",
                "https://developer.spotify.com/documentation/soloist/reference/downloads-and-updates",
                "Open folder",
            ),
            _ => (
                "Add your Soloist key",
                "Spotify gives every Premium account its own free key. It stays on this computer.",
                [
                    "Create a Soloist API key on Spotify's site and copy it".to_string(),
                    if cfg!(target_os = "macos") {
                        "Choose “Enter key”, paste it in the window that opens and press Enter".to_string()
                    } else if cfg!(windows) {
                        "Choose “Enter key”, paste it with a right click and press Enter".to_string()
                    } else {
                        "Run the copied command in a terminal and paste the key".to_string()
                    },
                    "Come back here; Spotifast continues by itself".to_string(),
                ],
                "Get a key",
                "https://developer.spotify.com/dashboard/soloist",
                if cfg!(any(windows, target_os = "macos")) { "Enter key" } else { "Copy command" },
            ),
        };
        let t = self.theme;
        let c = ui.max_rect().center();
        let p = ui.painter();
        glyph(p, c - Vec2::new(0.0, 150.0), icon::SPEAKER_HIGH, 44.0, t.accent, false);
        line(title, 24.0, Display, t.text).center(p, c - Vec2::new(0.0, 98.0));
        line(detail, 14.0, Regular, t.sub).center(p, c - Vec2::new(0.0, 68.0));
        numbered(p, c - Vec2::new(0.0, 20.0), &steps, &t);
        let y = c.y + 122.0;
        let width = |label| line(label, 13.0, Semi, t.text).width(ui.painter()) + 32.0;
        let left = c.x - (width(link) + 12.0 + width(action)) * 0.5;
        let (first, second) = (left + width(link), left + width(link) + 12.0 + width(action));
        if button(ui, Pos2::new(first, y), link, true, &t).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        if button(ui, Pos2::new(second, y), action, false, &t).clicked() {
            if step == Setup::Install {
                let _ = std::fs::create_dir_all(soloist::install_dir());
                os::open_folder(&soloist::install_dir());
            } else if !soloist::binary().is_some_and(|b| os::enter_api_key(&b)) {
                ui.ctx().copy_text(manual);
            }
        }
        true
    }

    /// Soloist runs but has no Spotify account yet; that is done from another Spotify app.
    pub(super) fn pairing(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let rect = ui.max_rect();
        let c = rect.center();
        let p = ui.painter();
        glyph(p, c - Vec2::new(0.0, 130.0), icon::SPEAKER_HIGH, 44.0, t.accent, false);
        line("Connect the player to your account", 24.0, Display, t.text).center(p, c - Vec2::new(0.0, 74.0));
        let device = format!("Open the device list and choose “{}”", self.settings.device_name);
        let steps = ["Open Spotify on your phone, on the same Wi-Fi", "Start playing any song", &device];
        numbered(p, c - Vec2::new(0.0, 24.0), &steps.map(String::from), &t);
        line("You only need to do this once.", 13.0, Regular, t.sub).center(p, c + Vec2::new(0.0, 118.0));
    }
}

/// Numbered instructions, centred as a block, with the first line at `top`.
fn numbered(p: &egui::Painter, top: Pos2, steps: &[String], t: &Theme) {
    let width = steps.iter().map(|s| line(s, 14.5, Regular, t.text).width(p)).fold(0.0, f32::max) + 41.0;
    for (i, s) in steps.iter().enumerate() {
        let at = Pos2::new(top.x - width * 0.5 + 13.0, top.y + i as f32 * 42.0);
        p.circle_filled(at, 13.0, t.raised);
        line(&(i + 1).to_string(), 13.0, Semi, t.text).center(p, at);
        line(s, 14.5, Regular, t.text).left(p, at + Vec2::new(28.0, 0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_fills_width() {
        for w in [400.0, 760.0, 1010.0, 1900.0] {
            let g = Grid::new(w);
            let last = g.cell(Pos2::ZERO, g.columns - 1);
            assert!((last.right() - CARD_PAD - w).abs() < 0.1, "{w}: {}", last.right());
            assert!(g.width >= 170.0);
        }
    }
}
