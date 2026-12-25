//! Pages made of shelves: genres, new releases, friends, people and statistics.

use eframe::egui::{Color32, Pos2, Rect, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;

use super::pages::Grid;
use super::phone::pad;
use super::text::{self, Weight::*, line};
use super::widgets::{self, *};
use super::{App, View, touch};
use crate::model::{Activity, Card, Command, Genre, Kind, Person, Shelf};
use crate::theme::mix;
use crate::images;

const CARD_GAP: f32 = 4.0;
/// Songs listed before "Show all"
const SONGS: usize = 10;

/// A friend who listened to something this recently is listening now.
const NOW: i64 = 15 * 60;

impl App {
    pub(super) fn feed_view(&mut self, ui: &mut Ui, key: &str) {
        let t = self.theme;
        let rect = ui.max_rect();
        let Some(feed) = self.feeds.get(key).cloned() else {
            match self.feed_errors.get(key).cloned() {
                Some(e) => {
                    widgets::message(ui, rect.center(), icon::WARNING_CIRCLE, "This page could not be loaded", &e, &t);
                    if button(ui, rect.center() + Vec2::new(52.0, 76.0), "Try again", true, &t).clicked() {
                        self.load_feed(key);
                    }
                }
                None => spinner(ui.painter(), rect.center(), 14.0, t.sub),
            }
            return;
        };
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let busy = self.feed_loading.contains(key);
        let out = touch::scroll(("feed", key)).refresh(busy).show(ui, |ui| {
            let w = ui.available_width();
            match &feed.person {
                Some(p) => self.person_header(ui, p),
                None => {
                    if self.lead > 0.0 {
                        ui.add_space(self.lead + 50.0);
                    }
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, if self.lead > 0.0 { 56.0 } else { 76.0 }), Sense::hover());
                    line(&feed.title, 29.0, Display, t.text)
                        .max(w - pad() * 2.0)
                        .left(ui.painter(), Pos2::new(r.left() + pad(), r.center().y + 4.0));
                }
            }
            if let Some(period) = key.strip_prefix("top:").and_then(|p| p.parse().ok()) {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::hover());
                let tabs = ["Last 4 weeks", "Last 6 months", "All time"];
                if let Some(i) = chips(ui, Pos2::new(r.left() + pad(), r.center().y - 4.0), &tabs, period, &t) {
                    // Another period of the same page, not a step to go back from.
                    self.view = View::Feed(format!("top:{i}"));
                    self.entered();
                }
            }
            if key == "friends" {
                self.activity(ui, &feed.activity);
            }
            for s in &feed.shelves {
                self.shelf(ui, &s.title, &s.cards);
                self.songs(ui, s);
            }
            if !feed.genres.is_empty() {
                if !feed.shelves.is_empty() {
                    self.heading(ui, "Explore more");
                }
                self.genre_grid(ui, &feed.genres);
            }
            if feed.shelves.is_empty() && feed.genres.is_empty() && feed.activity.is_empty() && key != "friends" {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 120.0), Sense::hover());
                line("There is nothing here yet.", 14.0, Regular, t.sub).center(ui.painter(), r.center());
            }
            ui.add_space(24.0);
        });
        if let Some(p) = &feed.person {
            let tint = p.card.cover.as_deref().and_then(images::color).map_or(t.raised, |c| t.wash(c));
            self.begins_with(tint, out.offset);
        }
        if self.lead > 0.0 {
            // The title follows into the bar with the back button.
            let k = ((out.offset - 60.0) / 40.0).clamp(0.0, 1.0);
            if k > 0.0 {
                let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), self.lead + 56.0));
                ui.interact(bar, ui.id().with("bar"), Sense::CLICK);
                ui.painter().rect_filled(bar, 0.0, fade(mix(t.raised, t.surface, 0.55), k));
                let at = Pos2::new(bar.center().x, bar.bottom() - 28.0);
                line(&feed.title, 16.0, Semi, fade(t.text, k)).max(rect.width() - 130.0).center(ui.painter(), at);
            }
        }
        if out.refresh {
            self.load_feed(key);
        }
    }

    pub(super) fn load_feed(&mut self, key: &str) {
        self.feed_errors.remove(key);
        self.feed_loading.insert(key.to_string());
        self.send(Command::LoadFeed(key.to_string()));
    }

    pub(super) fn heading(&self, ui: &mut Ui, title: &str) {
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 48.0), Sense::hover());
        line(title, 20.0, Display, self.theme.text)
            .max(r.width() - pad() * 2.0)
            .left(ui.painter(), Pos2::new(r.left() + pad(), r.center().y + 5.0));
    }

    fn songs(&mut self, ui: &mut Ui, shelf: &Shelf) {
        if shelf.tracks.is_empty() {
            return;
        }
        self.heading(ui, &shelf.title);
        let t = self.theme;
        let w = ui.available_width();
        let key = format!("songs {}", shelf.title);
        let all = self.expanded_shelves.contains(&key);
        for (i, tr) in shelf.tracks.iter().take(if all { usize::MAX } else { SONGS }).enumerate() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 56.0), Sense::hover());
            if ui.is_rect_visible(r) {
                self.track_row(ui, r.shrink2(Vec2::new(pad() - 8.0, 0.0)), tr, i, i + 1, Kind::Artist, None, false);
            }
        }
        if shelf.tracks.len() > SONGS {
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::hover());
            let l = line(if all { "Show less" } else { "Show all" }, 13.0, Semi, t.sub);
            if link(ui, Pos2::new(r.left() + pad(), r.center().y), l, &key, t.text).clicked()
                && !self.expanded_shelves.remove(&key)
            {
                self.expanded_shelves.insert(key);
            }
        }
    }

    pub(super) fn genre_grid(&mut self, ui: &mut Ui, genres: &[Genre]) {
        const GAP: f32 = 10.0;
        const HEIGHT: f32 = 92.0;
        let w = ui.available_width() - pad() * 2.0;
        let columns = ((w + GAP) / (190.0 + GAP)).floor().max(2.0) as usize;
        let cell = (w - GAP * (columns - 1) as f32) / columns as f32;
        let rows = genres.len().div_ceil(columns) as f32;
        let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), rows * (HEIGHT + GAP)), Sense::hover());
        for (i, g) in genres.iter().enumerate() {
            let min = area.min + Vec2::new(pad() + (i % columns) as f32 * (cell + GAP), (i / columns) as f32 * (HEIGHT + GAP));
            let r = Rect::from_min_size(min, Vec2::new(cell, HEIGHT));
            if !ui.is_rect_visible(r) {
                continue;
            }
            let resp = hit(ui, r, ("genre", &g.uri), &g.name);
            let [red, green, blue] = g.color;
            let color = Color32::from_rgb(red, green, blue);
            let color = mix(color, Color32::WHITE, 0.08 * hover_t(ui, &resp));
            let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
            p.rect_filled(r, rounding(9.0), color);
            if let Some(url) = &g.cover {
                // Leans out of the corner, as on the sleeve of a record.
                let side = 66.0;
                let center = Pos2::new(r.right() - 20.0, r.bottom() - 22.0);
                if let Some(art) = images::get(ui.ctx(), url, side) {
                    tilted(&p, center, side, 0.42, art.texture.id(), art.opacity(ui.ctx()));
                }
            }
            line(&g.name, 15.0, Semi, Color32::WHITE)
                .max(cell - 24.0)
                .left(&p, Pos2::new(r.left() + 12.0, r.top() + 21.0));
            if resp.clicked() {
                self.open(View::Feed(g.uri.clone()));
            }
        }
    }

    // ───────────── people ─────────────

    fn person_header(&mut self, ui: &mut Ui, person: &Person) {
        let t = self.theme;
        let w = ui.available_width();
        let narrow = w < 560.0;
        let side = if narrow { 116.0 } else { 150.0 };
        let lead = self.lead;
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, lead + side + if narrow { 142.0 } else { 56.0 }), Sense::hover());
        let c = &person.card;
        let tint = c.cover.as_deref().and_then(images::color).map_or(t.raised, |c| t.wash(c));
        let above = Rect::from_min_max(Pos2::new(r.left(), r.top() - 400.0), Pos2::new(r.right(), r.top()));
        ui.painter().rect_filled(above, 0.0, tint);
        widgets::wash(ui.painter(), Rect::from_min_size(r.min, Vec2::new(w, r.height() + 90.0)), tint, t.surface);
        let x = if narrow { r.center().x - side * 0.5 } else { r.left() + pad() };
        let art = Rect::from_min_size(Pos2::new(x, r.top() + lead + 24.0), Vec2::splat(side));
        cover(ui, art, c.cover.as_deref(), CoverShape::Circle, false, &t);
        let p = ui.painter().clone();
        let numbers = format!(
            "{}  •  {} following",
            text::count(person.followers as usize, "follower"),
            text::thousands(person.following)
        );
        let label = if person.is_followed { "Following" } else { "Follow" };
        let width = line(label, 13.0, Semi, t.text).width(&p) + 32.0;
        let button_at;
        if narrow {
            line(&c.name, 28.0, Display, t.text).max(w - 32.0).center(&p, Pos2::new(r.center().x, art.bottom() + 30.0));
            line(&numbers, 13.5, Regular, t.sub).center(&p, Pos2::new(r.center().x, art.bottom() + 58.0));
            button_at = Pos2::new(r.center().x + width * 0.5, art.bottom() + 94.0);
        } else {
            let x = art.right() + 26.0;
            line("Profile", 13.0, Semi, t.text).left(&p, Pos2::new(x, art.top() + 20.0));
            line(&c.name, 42.0, Display, t.text).max(r.right() - pad() - x).left(&p, Pos2::new(x, art.top() + 56.0));
            line(&numbers, 13.5, Regular, t.sub).left(&p, Pos2::new(x, art.top() + 94.0));
            button_at = Pos2::new(x + width, art.top() + 128.0);
        }
        if !person.is_me && button(ui, button_at, label, !person.is_followed, &t).clicked() {
            let follow = !person.is_followed;
            self.send(Command::SetSaved { uri: c.uri.clone(), saved: follow });
            if let Some(feed) = self.feeds.get_mut(&c.uri) {
                let feed = std::sync::Arc::make_mut(feed);
                if let Some(p) = &mut feed.person {
                    p.is_followed = follow;
                    p.followers = if follow { p.followers + 1 } else { p.followers.saturating_sub(1) };
                }
            }
        }
    }

    /// What friends listen to, newest first.
    fn activity(&mut self, ui: &mut Ui, all: &[Activity]) {
        let t = self.theme;
        let w = ui.available_width();
        if all.is_empty() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 112.0), Sense::hover());
            let card = r.shrink2(Vec2::new(pad(), 6.0));
            ui.painter().rect_filled(card, rounding(12.0), t.raised);
            glyph(ui.painter(), Pos2::new(card.left() + 32.0, card.center().y), icon::USERS_THREE, 28.0, t.sub, false);
            let x = card.left() + 62.0;
            let w = card.right() - x - 14.0;
            line("Nobody shares what they play right now", 14.0, Semi, t.text).max(w).left(ui.painter(), Pos2::new(x, card.center().y - 20.0));
            line("Friends you follow appear here once they switch on", 12.5, Regular, t.sub).max(w).left(ui.painter(), Pos2::new(x, card.center().y + 3.0));
            line("“Listening activity” in Spotify's settings.", 12.5, Regular, t.sub).max(w).left(ui.painter(), Pos2::new(x, card.center().y + 21.0));
            return;
        }
        let now = chrono::Utc::now().timestamp();
        for (i, a) in all.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 78.0), Sense::hover());
            if !ui.is_rect_visible(r) {
                continue;
            }
            let row = r.shrink2(Vec2::new(pad() - 8.0, 2.0));
            let resp = hit(ui, row, ("activity", i), &format!("{} listens to {}", a.friend.name, a.track.title));
            let h = hover_t(ui, &resp);
            ui.painter().rect_filled(row, rounding(8.0), fade(t.text, 0.07 * h));
            let face = Rect::from_min_size(Pos2::new(row.left() + 8.0, row.center().y - 24.0), Vec2::splat(48.0));
            cover(ui, face, a.friend.cover.as_deref(), CoverShape::Circle, false, &t);
            let live = now - a.at < NOW;
            let p = ui.painter().clone();
            if live {
                let dot = face.right_bottom() - Vec2::splat(7.0);
                p.circle_filled(dot, 7.5, t.surface);
                p.circle_filled(dot, 5.0, t.accent);
            }
            let art = Rect::from_min_size(Pos2::new(row.right() - 56.0, row.center().y - 24.0), Vec2::splat(48.0));
            cover(ui, art, a.track.cover.as_deref(), CoverShape::Rounded(5.0), false, &t);
            let x = face.right() + 12.0;
            let w = art.left() - x - 12.0;
            let when = if live { "now".to_string() } else { text::ago(now - a.at) };
            let since = line(&when, 12.0, Medium, if live { t.accent } else { t.sub });
            let sw = since.width(&p);
            since.right(&p, Pos2::new(art.left() - 12.0, row.center().y - 20.0));
            line(&a.friend.name, 14.0, Semi, t.text).max(w - sw - 10.0).left(&p, Pos2::new(x, row.center().y - 20.0));
            let song = format!("{} • {}", a.track.title, a.track.artist_line());
            line(&song, 13.0, Regular, mix(t.sub, t.text, 0.5)).max(w).left(&p, Pos2::new(x, row.center().y));
            let from = if a.context.name.is_empty() { &a.track.album.name } else { &a.context.name };
            line(from, 12.0, Regular, t.sub).max(w).left(&p, Pos2::new(x, row.center().y + 19.0));
            if hit(ui, face, ("face", i), &a.friend.name).clicked() {
                self.open_uri(&a.friend.uri);
            } else if resp.clicked() {
                let context = Some(a.context.uri.as_str()).filter(|u| Kind::of(u).is_some_and(|k| k != Kind::User));
                self.play_track(&a.track, context);
            }
            self.track_menu(ui, &resp, &a.track, None);
        }
        ui.add_space(12.0);
    }

    // ───────────── shelves ─────────────

    /// A titled row of cards: it goes sideways under a finger, and opens up on a computer.
    pub(super) fn shelf(&mut self, ui: &mut Ui, title: &str, cards: &[Card]) {
        if cards.is_empty() {
            return;
        }
        let t = self.theme;
        let w = ui.available_width();
        let subtitle = |c: &Card| match c.kind {
            Kind::Playlist | Kind::Liked if !c.subtitle.is_empty() => format!("By {}", c.subtitle),
            Kind::User => String::new(),
            _ => c.subtitle.clone(),
        };
        if super::phone::touch() {
            self.heading(ui, title);
            let side = if self.phone { (w / 2.55).clamp(132.0, 190.0) } else { 190.0 };
            let height = side + 46.0;
            let (area, _) = ui.allocate_exact_size(Vec2::new(w, height + 8.0), Sense::hover());
            if !ui.is_rect_visible(area) {
                return;
            }
            let mut child = ui.new_child(eframe::egui::UiBuilder::new().id_salt(("row", title)).max_rect(area));
            touch::row("cards").show_viewport(&mut child, |ui, _| {
                let min = ui.min_rect().min + Vec2::new(pad() - 10.0, 0.0);
                ui.set_width(cards.len() as f32 * (side + CARD_GAP) + (pad() - 10.0) * 2.0);
                ui.set_height(height);
                for (i, c) in cards.iter().enumerate() {
                    let r = Rect::from_min_size(min + Vec2::new(i as f32 * (side + CARD_GAP), 0.0), Vec2::new(side, height));
                    self.card(ui, r, c, &subtitle(c));
                }
            });
            return;
        }
        let grid = Grid::new(w - pad() * 2.0);
        let (head, _) = ui.allocate_exact_size(Vec2::new(w, 48.0), Sense::hover());
        let y = head.center().y + 5.0;
        line(title, 20.0, Display, t.text).max(w - pad() * 2.0 - 90.0).left(ui.painter(), Pos2::new(head.left() + pad(), y));
        let mut open = self.expanded_shelves.contains(title);
        if cards.len() > grid.columns {
            let l = line(if open { "Show less" } else { "Show all" }, 12.5, Semi, t.sub);
            let x = head.right() - pad() - l.width(ui.painter());
            if link(ui, Pos2::new(x, y), l, ("all", title), t.text).clicked() {
                open = !open;
                if !self.expanded_shelves.remove(title) {
                    self.expanded_shelves.insert(title.to_string());
                }
            }
        }
        let shown = if open { cards.len() } else { cards.len().min(grid.columns) };
        let rows = shown.div_ceil(grid.columns) as f32;
        let (area, _) = ui.allocate_exact_size(Vec2::new(w, rows * (grid.height + CARD_GAP) + 10.0), Sense::hover());
        for (i, c) in cards[..shown].iter().enumerate() {
            self.card(ui, grid.cell(area.min + Vec2::new(pad(), 0.0), i), c, &subtitle(c));
        }
    }
}

/// A picture turned by `angle`.
fn tilted(p: &eframe::egui::Painter, center: Pos2, side: f32, angle: f32, texture: eframe::egui::TextureId, opacity: f32) {
    use eframe::egui::{Mesh, Shape, epaint::Vertex};
    let (sin, cos) = angle.sin_cos();
    let mut mesh = Mesh::with_texture(texture);
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        let v = Vec2::new(x - 0.5, y - 0.5) * side;
        mesh.vertices.push(Vertex {
            pos: center + Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos),
            uv: Pos2::new(x, y),
            color: Color32::from_white_alpha((opacity * 255.0) as u8),
        });
    }
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    p.add(Shape::mesh(mesh));
}
