//! Playlist, album, artist and Liked Songs pages: header, sortable track table, discography.

use std::sync::Arc;

use eframe::egui::{self, Color32, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use egui_phosphor::regular as icon;

use super::text::{self, Weight::*, line};
use super::widgets::{self, *};
use super::phone::{self, pad};
use super::sheets::{Dialog, wide_picture};
use super::{App, List, Menu, MenuTarget, Sort, touch};
use crate::images;
use crate::model::{ArtistInfo, Card, Command, Kind, Page, Track};
use crate::theme::mix;

const PINNED: f32 = 58.0;
const COLUMN_HEAD: f32 = 34.0;
const ARTIST_TOP: usize = 5;
const NARROW: f32 = 520.0;

/// Horizontal positions of the table columns for a given row rectangle.
struct Columns {
    /// Phones have no room for numbers and times
    narrow: bool,
    number: f32,
    art: Option<f32>,
    title: f32,
    title_w: f32,
    album: Option<(f32, f32)>,
    added: Option<f32>,
    heart: f32,
    time: f32,
    more: f32,
}

impl Columns {
    fn new(row: Rect, kind: Kind, has_dates: bool) -> Self {
        let w = row.width();
        if w < NARROW {
            let art = (kind != Kind::Album).then_some(row.left() + 8.0);
            let title = art.map_or(row.left() + 40.0, |a| a + 54.0);
            let (more, heart) = (row.right() - 18.0, row.right() - 56.0);
            let (number, time) = (row.left() + 18.0, heart);
            let title_w = heart - 20.0 - title;
            return Self { narrow: true, number, art, title, title_w, album: None, added: None, heart, time, more };
        }
        let (more, time, heart) = (row.right() - 20.0, row.right() - 44.0, row.right() - 106.0);
        let number = row.left() + 24.0;
        let art = (kind != Kind::Album).then_some(row.left() + 50.0);
        let title = art.map_or(row.left() + 54.0, |a| a + 54.0);
        let mut end = heart - 26.0;
        let added = (has_dates && w > 860.0).then(|| end - 104.0);
        end = added.map_or(end, |a| a - 16.0);
        let wide = w > 640.0 && matches!(kind, Kind::Playlist | Kind::Liked | Kind::Artist);
        let split = title + (end - title) * 0.56;
        let album = wide.then(|| (split, end - split));
        let title_w = album.map_or(end, |a| a.0 - 16.0) - title;
        Self { narrow: false, number, art, title, title_w, album, added, heart, time, more }
    }
}

fn compute_order(page: &Page, list: &List) -> Vec<usize> {
    let words: Vec<String> = list.filter.to_lowercase().split_whitespace().map(str::to_string).collect();
    let mut order: Vec<usize> = (0..page.tracks.len())
        .filter(|&i| {
            if words.is_empty() {
                return true;
            }
            let t = &page.tracks[i];
            let hay = format!("{} {} {}", t.title, t.artist_line(), t.album.name).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect();
    let tr = |i: &usize| &page.tracks[*i];
    match list.sort {
        Sort::Default => {}
        Sort::Title => order.sort_by_cached_key(|i| tr(i).title.to_lowercase()),
        Sort::Artist => order.sort_by_cached_key(|i| tr(i).artist_line().to_lowercase()),
        Sort::Album => order.sort_by_cached_key(|i| tr(i).album.name.to_lowercase()),
        Sort::Added => order.sort_by_key(|i| tr(i).added_at),
        Sort::Duration => order.sort_by_key(|i| tr(i).duration_ms),
    }
    if list.descending {
        order.reverse();
    }
    order
}

impl App {
    pub(super) fn page(&mut self, ui: &mut Ui, uri: &str) {
        let t = self.theme;
        let rect = ui.max_rect();
        let Some(page) = self.pages.get(uri).cloned() else {
            match self.page_errors.get(uri).cloned() {
                Some(e) => {
                    widgets::message(ui, rect.center(), icon::WARNING_CIRCLE, "This page could not be loaded", &e, &t);
                    if button(ui, rect.center() + Vec2::new(52.0, 76.0), "Try again", true, &t).clicked() {
                        self.page_errors.remove(uri);
                        self.send(Command::LoadPage(uri.to_string()));
                    }
                }
                None => skeleton(ui, rect, &t),
            }
            return;
        };

        let basis = (Arc::as_ptr(&page) as usize, self.list.filter.clone(), self.list.sort, self.list.descending);
        if self.list.basis != basis {
            self.list.order = compute_order(&page, &self.list);
            self.list.basis = basis;
        }
        let artist = page.kind == Kind::Artist;
        let expanded = self.expanded_shelves.contains(uri);
        let visible = match artist {
            true if !expanded => self.list.order.len().min(ARTIST_TOP),
            _ => self.list.order.len(),
        };

        let row_h = if self.settings.compact_rows { 44.0 } else { 56.0 };
        let cover_size = if rect.width() < 700.0 || rect.height() < 520.0 { 150.0 } else { 204.0 };
        let stacked = rect.width() < NARROW;
        let cover_size = if stacked { 196.0 } else { cover_size };
        let lead = self.lead;
        let header_h = lead + if stacked { cover_size + 206.0 } else { cover_size + 56.0 + 82.0 };
        let column_h = if artist { 48.0 } else { COLUMN_HEAD + 8.0 };
        let table_h = visible as f32 * row_h;
        let more_h = if artist && page.tracks.len() > ARTIST_TOP { 44.0 } else { 0.0 };
        let grid = super::pages::Grid::new(rect.width() - pad() * 2.0);
        let releases: Vec<_> = page.releases.iter().filter(|r| self.in_artist_tab(&r.group)).cloned().collect();
        let disco_h = if page.releases.is_empty() {
            0.0
        } else {
            100.0 + releases.len().div_ceil(grid.columns) as f32 * (grid.height + 8.0)
        };
        let total = header_h + column_h + table_h + more_h + disco_h + 28.0;

        let color = page.cover.as_deref().and_then(images::color);
        let tint = match (page.kind, color) {
            (Kind::Liked, _) => t.wash(t.accent),
            (_, Some(c)) => t.wash(c),
            _ => t.raised,
        };
        // Ease in so the header does not flash when the artwork arrives.
        let k = ui.ctx().animate_bool_with_time(Id::new(("tint", uri)), color.is_some() || page.kind == Kind::Liked, 0.25);
        let tint = mix(t.raised, tint, k);

        let moved = self.list_keys(ui, &page, visible);

        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let tail_id = Id::new(("tail", uri));
        let tail_h = ui.ctx().data(|d| d.get_temp::<f32>(tail_id)).unwrap_or(0.0);
        let total = total + tail_h;
        let out = touch::scroll(("page", uri)).refresh(false).show_viewport(ui, |ui, view| {
            ui.set_height(total);
            let origin = ui.min_rect().min;
            let w = rect.width();
            let head = Rect::from_min_size(origin, Vec2::new(w, header_h));
            if view.min.y < header_h + 180.0 {
                let area = Rect::from_min_size(origin, Vec2::new(w, header_h + 150.0));
                // Pulled down, the page begins below the top of the screen.
                let above = Rect::from_min_max(Pos2::new(area.left(), area.top() - 500.0), Pos2::new(area.right(), area.top()));
                if !(stacked && page.artist.as_ref().is_some_and(|a| a.header.is_some())) {
                    ui.painter().rect_filled(above, 0.0, tint);
                    widgets::wash(ui.painter(), area, tint, t.surface);
                }
            }
            if view.min.y < header_h {
                self.page_header(ui, head, &page, cover_size);
            }

            let table = Rect::from_min_size(
                Pos2::new(origin.x + pad() - 8.0, origin.y + header_h + column_h),
                Vec2::new(w - pad() * 2.0 + 16.0, table_h),
            );
            let has_dates = page.tracks.iter().any(|t| t.added_at > 0);
            if artist {
                line("Popular", 20.0, Display, t.text)
                    .left(ui.painter(), Pos2::new(origin.x + pad(), table.top() - 26.0));
            } else {
                let r = Rect::from_min_size(
                    Pos2::new(table.left(), table.top() - column_h),
                    Vec2::new(table.width(), COLUMN_HEAD),
                );
                self.column_head(ui, r, page.kind, has_dates, "inline");
            }

            if let Some(pos) = moved {
                let top = table.top() + pos as f32 * row_h - PINNED - COLUMN_HEAD;
                let size = Vec2::new(1.0, row_h * 2.0 + PINNED + COLUMN_HEAD);
                ui.scroll_to_rect(Rect::from_min_size(Pos2::new(table.left(), top), size), None);
            }

            // Only the rows on screen are laid out, so list length does not matter.
            let first = ((view.min.y - header_h - column_h) / row_h).floor().max(0.0) as usize;
            let last = (((view.max.y - header_h - column_h) / row_h).ceil().max(0.0) as usize).min(visible);
            for pos in first..last {
                let i = self.list.order[pos];
                let r = Rect::from_min_size(
                    Pos2::new(table.left(), table.top() + pos as f32 * row_h),
                    Vec2::new(table.width(), row_h),
                );
                let context = Some(page.uri.as_str());
                self.track_row(ui, r, &page.tracks[i], pos, i + 1, page.kind, context, has_dates);
            }
            if visible == 0 {
                let msg = if page.tracks.is_empty() { "There is nothing here yet." } else { "No songs match your filter." };
                line(msg, 14.0, Regular, t.sub).center(ui.painter(), Pos2::new(rect.center().x, table.top() + 14.0));
            }

            let mut y = table.bottom();
            if more_h > 0.0 {
                let label = if expanded { "Show less" } else { "Show more" };
                let l = line(label, 13.0, Semi, t.sub);
                if link(ui, Pos2::new(origin.x + pad(), y + 22.0), l, "more", t.text).clicked()
                    && !self.expanded_shelves.remove(uri)
                {
                    self.expanded_shelves.insert(uri.to_string());
                }
                y += more_h;
            }
            if disco_h > 0.0 {
                line("Discography", 20.0, Display, t.text).left(ui.painter(), Pos2::new(origin.x + pad(), y + 34.0));
                let tabs = ["All", "Albums", "Singles & EPs", "Compilations"];
                if let Some(i) = chips(ui, Pos2::new(origin.x + pad(), y + 74.0), &tabs, self.artist_tab, &t) {
                    self.artist_tab = i;
                }
                y += 100.0;
                for (i, r) in releases.iter().enumerate() {
                    let cell = grid.cell(Pos2::new(origin.x + pad(), y), i);
                    let sub = if r.year > 0 { format!("{} • {}", r.year, r.group) } else { r.group.clone() };
                    self.card(ui, cell, &r.card, &sub);
                }
                y += releases.len().div_ceil(grid.columns) as f32 * (grid.height + 8.0);
            }
            if let Some(info) = page.artist.as_ref().filter(|_| y < ui.clip_rect().bottom() + 600.0) {
                let area = Rect::from_min_size(Pos2::new(origin.x, y), Vec2::new(w, 10.0));
                let mut child = ui.new_child(egui::UiBuilder::new().id_salt("tail").max_rect(area));
                child.spacing_mut().item_spacing = Vec2::ZERO;
                self.artist_tail(&mut child, &page, info);
                let h = child.min_rect().height();
                if (h - tail_h).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(tail_id, h));
                    ui.ctx().request_repaint();
                }
            }
        });

        // Once the header has scrolled away, keep the title, controls and column names in reach.
        if out.refresh {
            self.send(Command::ReloadPage(uri.to_string()));
        }
        let scrolled = out.offset;
        self.begins_with(tint, scrolled);
        let pinned = ui.ctx().animate_bool_with_time(Id::new(("pinned", uri)), scrolled > header_h - PINNED - lead - if lead > 0.0 { 70.0 } else { 0.0 }, 0.12);
        if pinned > 0.0 {
            self.pinned_header(ui, rect, &page, tint, pinned);
        }
    }

    /// Arrow keys select, Enter plays. Returns the newly selected row.
    fn list_keys(&mut self, ui: &Ui, page: &Page, rows: usize) -> Option<usize> {
        use egui::{Key, Modifiers};
        if rows == 0 || self.menu.is_some() || self.fullscreen || ui.ctx().memory(|m| m.focused().is_some()) {
            return None;
        }
        let pressed = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if pressed(Key::Enter) {
            if let Some(&i) = self.list.selected.and_then(|s| self.list.order.get(s)) {
                self.play_track(&page.tracks[i], Some(&page.uri));
            }
        }
        let step = pressed(Key::ArrowDown) as isize - pressed(Key::ArrowUp) as isize;
        if step == 0 {
            return None;
        }
        let next = self.list.selected.map_or(0, |s| s.saturating_add_signed(step).min(rows - 1));
        self.list.selected = Some(next);
        Some(next)
    }

    fn in_artist_tab(&self, group: &str) -> bool {
        match self.artist_tab {
            1 => group == "Album",
            2 => group == "Single" || group == "EP",
            3 => group == "Compilation",
            _ => true,
        }
    }

    fn page_header(&mut self, ui: &mut Ui, head: Rect, page: &Page, size: f32) {
        let t = self.theme;
        let p = ui.painter().clone();
        let stacked = head.width() < NARROW;
        let left = if stacked { head.center().x - size * 0.5 } else { head.left() + pad() };
        let art = Rect::from_min_size(Pos2::new(left, head.top() + self.lead + if stacked { 24.0 } else { 32.0 }), Vec2::splat(size));
        let shape = if page.kind == Kind::Artist { CoverShape::Circle } else { CoverShape::Rounded(8.0) };
        let radius = if page.kind == Kind::Artist { size * 0.5 } else { 8.0 };
        let photo = page.artist.as_ref().and_then(|a| a.header.as_deref()).filter(|_| stacked);
        if let Some(url) = photo {
            // As wide as the screen; it grows when the page is pulled down.
            let top = head.top().min(ui.clip_rect().top());
            let r = Rect::from_min_max(Pos2::new(head.left(), top), Pos2::new(head.right(), art.bottom() + 50.0));
            wide_picture(ui, r, url, 0.0, &t);
            let low = Rect::from_min_max(Pos2::new(r.left(), r.bottom() - 190.0), r.max + Vec2::new(0.0, 1.0));
            widgets::gradient_v(&p, low, Color32::TRANSPARENT, t.surface);
        } else {
            widgets::shadow(&p, art, radius, 36, if t.dark { 120 } else { 60 });
            cover(ui, art, page.cover.as_deref(), shape, page.kind == Kind::Liked, &t);
        }

        let (x, w) = match stacked {
            true => (head.left() + pad(), head.width() - pad() * 2.0),
            false => (art.right() + 26.0, head.right() - art.right() - 26.0 - pad()),
        };
        let title_size =
            [64.0, 52.0, 42.0, 34.0, 28.0].into_iter().find(|s| line(&page.name, *s, Display, t.text).width(&p) <= w);
        let title_size = title_size.unwrap_or(28.0).min(if stacked { 34.0 } else { size * 0.32 });
        let has_desc = !page.description.is_empty() && !stacked;

        // Stack upwards from the bottom edge of the cover.
        let mut y = if stacked { art.bottom() + 78.0 } else { art.bottom() - 12.0 };
        let mut mx = x;
        let by = if page.kind == Kind::Artist { &[][..] } else { &page.by[..] };
        for (i, b) in by.iter().enumerate() {
            if i > 0 {
                mx += line(", ", 13.5, Semi, t.text).left(&p, Pos2::new(mx, y));
            }
            let l = line(&b.name, 13.5, Semi, t.text).max(w * 0.6);
            if Kind::of(&b.uri).is_some() {
                let r = link(ui, Pos2::new(mx, y), l, ("by", i), t.text);
                if r.clicked() {
                    self.open_uri(&b.uri);
                }
                mx = r.rect.right();
            } else {
                mx += l.left(&p, Pos2::new(mx, y));
            }
        }
        let mut meta = Vec::new();
        if let Some(y) = page.year {
            meta.push(y.to_string());
        }
        if let Some(info) = page.artist.as_ref().filter(|a| a.monthly_listeners > 0) {
            meta.push(format!("{} monthly listeners", text::thousands(info.monthly_listeners)));
            if info.rank > 0 {
                meta.push(format!("#{} in the world", info.rank));
            }
        } else if page.kind == Kind::Artist {
            meta.push(text::count(page.releases.len(), "release"));
        } else {
            meta.push(text::count(page.tracks.len(), "song"));
            meta.push(text::total_time(page.tracks.iter().map(|t| t.duration_ms).sum()));
        }
        let meta = if by.is_empty() { meta.join("  •  ") } else { format!("  •  {}", meta.join("  •  ")) };
        let soft = mix(t.sub, t.text, 0.35);
        line(&meta, 13.5, Regular, soft).max(head.right() - pad() - mx).left(&p, Pos2::new(mx, y));
        y -= 26.0;
        if has_desc {
            line(&page.description, 13.0, Regular, soft).max(w).left(&p, Pos2::new(x, y));
            y -= 26.0;
        }
        y -= title_size * 0.5 - 4.0;
        let name_w = line(&page.name, title_size, Display, t.text).max(w - 34.0).left(&p, Pos2::new(x - title_size * 0.04, y));
        if page.artist.as_ref().is_some_and(|a| a.verified) {
            glyph(&p, Pos2::new(x + name_w + 18.0, y + title_size * 0.06), icon::SEAL_CHECK, 22.0, t.accent, true);
        }
        y -= title_size * 0.5 + 12.0;
        if !stacked {
            line(page.kind.label(), 13.0, Semi, t.text).left(&p, Pos2::new(x, y));
        }

        // Actions
        let y = head.bottom() - 40.0;
        let live = self.is_context(&page.uri) && self.is_playing();
        if play_button(ui, Pos2::new(head.left() + pad() + 26.0, y), 52.0, live, "play_page", (t.accent, t.on_accent)).clicked() {
            self.play_context(&page.uri);
        }
        let mut x = head.left() + pad() + 82.0;
        let mut action = |ui: &Ui, ic, label| {
            let r = IconButton::new(ic, label, t.sub).size(23.0).show(ui, Pos2::new(x, y), label, &t);
            x += 44.0;
            r.clicked()
        };
        if page.kind != Kind::Artist && action(ui, icon::SHUFFLE, "Shuffle play") {
            self.start(Command::PlayShuffled(page.uri.clone()));
        }
        let card = Card {
            uri: page.uri.clone(),
            kind: page.kind,
            name: page.name.clone(),
            subtitle: page.by.first().map(|b| b.name.clone()).unwrap_or_default(),
            cover: page.cover.clone(),
            count: page.tracks.len() as u32,
        };
        if self.can_save(&card) {
            let saved = self.is_saved(&page.uri);
            let label = match (page.kind, saved) {
                (Kind::Artist, true) => "Stop following",
                (Kind::Artist, false) => "Follow",
                (_, true) => "Remove from your library",
                (_, false) => "Add to your library",
            };
            let b = IconButton::new(if saved { icon::CHECK_CIRCLE } else { icon::PLUS_CIRCLE }, label, t.sub).size(25.0);
            if b.on(saved, t.accent).show(ui, Pos2::new(x, y), "save", &t).clicked() {
                self.set_saved(&card, !saved);
            }
            x += 44.0;
        }
        let mut action = |ui: &Ui, ic, label| {
            let r = IconButton::new(ic, label, t.sub).size(23.0).show(ui, Pos2::new(x, y), label, &t);
            x += 44.0;
            r.clicked()
        };
        if (1..=100).contains(&page.tracks.len()) && action(ui, icon::QUEUE, "Add all to queue") {
            self.send(Command::AddToQueue(page.tracks.iter().map(|t| t.uri.clone()).collect()));
        }
        if action(ui, icon::DOTS_THREE, "More") {
            let at = Pos2::new(x - 60.0, y + 16.0);
            self.menu = Some(Menu { pos: at, target: MenuTarget::Card(card), opened: std::time::Instant::now() });
        }
        if page.kind != Kind::Artist && page.tracks.len() > 8 {
            let field = Rect::from_min_size(Pos2::new(head.right() - pad() - 220.0, y - 18.0), Vec2::new(220.0, 36.0));
            if field.left() > x {
                self.filter_field(ui, field, "header");
            }
        }
    }

    fn filter_field(&mut self, ui: &mut Ui, rect: Rect, id: &str) {
        let t = self.theme;
        let f = Field { icon: icon::MAGNIFYING_GLASS, hint: "Find in this list", size: 13.0, bg: mix(t.raised, t.surface, 0.2) };
        let mut value = std::mem::take(&mut self.list.filter);
        text_field(ui, rect, Id::new(("list_filter", id)), &mut value, f, &t);
        self.list.filter = value;
    }

    fn pinned_header(&mut self, ui: &mut Ui, rect: Rect, page: &Page, tint: Color32, k: f32) {
        let t = self.theme;
        let artist = page.kind == Kind::Artist;
        // Phones have the back button here already, so the play button changes sides.
        let lead = self.lead;
        let small = lead > 0.0 || rect.width() < NARROW;
        let columns = !artist && !small;
        let h = lead + PINNED + if columns { COLUMN_HEAD } else { 0.0 };
        let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), h));
        ui.interact(bar, ui.id().with("pinned"), Sense::CLICK);
        ui.set_opacity(k);
        let p = ui.painter().clone();
        p.rect_filled(bar, 0.0, mix(tint, t.surface, 0.55));
        if columns {
            p.rect_filled(Rect::from_min_max(Pos2::new(bar.left(), bar.top() + PINNED), bar.max), 0.0, t.surface);
        }
        p.hline(bar.x_range(), bar.bottom(), Stroke::new(1.0_f32, t.line));
        let y = bar.top() + lead + PINNED * 0.5;
        if small {
            let live = self.is_context(&page.uri) && self.is_playing();
            let at = Pos2::new(bar.right() - pad() - 19.0, y);
            if play_button(ui, at, 38.0, live, "play_pinned", (t.accent, t.on_accent)).clicked() {
                self.play_context(&page.uri);
            }
            line(&page.name, 17.0, Display, t.text).max(at.x - bar.left() - 92.0).left(&p, Pos2::new(bar.left() + 56.0, y));
            ui.set_opacity(1.0);
            return;
        }
        let live = self.is_context(&page.uri) && self.is_playing();
        if play_button(ui, Pos2::new(bar.left() + pad() + 18.0, y), 38.0, live, "play_pinned", (t.accent, t.on_accent)).clicked() {
            self.play_context(&page.uri);
        }
        let filter = !artist && page.tracks.len() > 8 && bar.width() > 620.0;
        let w = bar.width() - pad() * 2.0 - 52.0 - if filter { 240.0 } else { 0.0 };
        line(&page.name, 18.0, Display, t.text).max(w).left(&p, Pos2::new(bar.left() + pad() + 50.0, y));
        if filter {
            let field = Rect::from_min_size(Pos2::new(bar.right() - pad() - 220.0, y - 17.0), Vec2::new(220.0, 34.0));
            self.filter_field(ui, field, "pinned");
        }
        if columns {
            let r = Rect::from_min_size(
                Pos2::new(bar.left() + pad() - 8.0, bar.top() + PINNED),
                Vec2::new(bar.width() - pad() * 2.0 + 16.0, COLUMN_HEAD),
            );
            self.column_head(ui, r, page.kind, page.tracks.iter().any(|t| t.added_at > 0), "pinned");
        }
        ui.set_opacity(1.0);
    }

    fn column_head(&mut self, ui: &Ui, r: Rect, kind: Kind, has_dates: bool, id: &str) {
        let t = self.theme;
        let c = Columns::new(r, kind, has_dates);
        let y = r.center().y;
        let p = ui.painter();
        if !c.narrow {
            line("#", 12.0, Num, t.sub).center(p, Pos2::new(c.number, y));
        }
        let heads = [
            Some((if c.narrow { r.left() + 8.0 } else { c.title }, "Title", Sort::Title)),
            c.album.map(|a| (a.0, "Album", Sort::Album)),
            c.added.map(|x| (x, "Date added", Sort::Added)),
        ];
        for (x, label, sort) in heads.into_iter().flatten() {
            // The title column cycles through artist as well, which has no column of its own.
            let on = self.list.sort == sort || (sort == Sort::Title && self.list.sort == Sort::Artist);
            let shown = if on && self.list.sort == Sort::Artist { "Artist" } else { label };
            let l = line(shown, 12.0, Medium, if on { t.text } else { t.sub });
            let resp = link(ui, Pos2::new(x, y), l, (id, label), t.text);
            if on {
                let ic = if self.list.descending { icon::CARET_DOWN } else { icon::CARET_UP };
                glyph(p, Pos2::new(resp.rect.right() + 10.0, y), ic, 11.0, t.accent, false);
            }
            if tooltip(resp, "Sort", &t).clicked() {
                self.sort_by(sort);
            }
        }
        if !c.narrow {
            let clock = Rect::from_center_size(Pos2::new(c.time - 12.0, y), Vec2::splat(24.0));
            let resp = hit(ui, clock, (id, "duration"), "Sort by duration");
            let on = self.list.sort == Sort::Duration;
            glyph(p, clock.center(), icon::CLOCK, 15.0, if on { t.accent } else { mix(t.sub, t.text, hover_t(ui, &resp)) }, false);
            if resp.clicked() {
                self.sort_by(Sort::Duration);
            }
        }
        p.hline(r.x_range().shrink(8.0), r.bottom(), Stroke::new(1.0_f32, fade(t.text, 0.09)));
    }

    /// Ascending, then descending, then back to the original order.
    fn sort_by(&mut self, sort: Sort) {
        let l = &mut self.list;
        (l.sort, l.descending) = match (l.sort == sort, l.descending) {
            (true, false) => (sort, true),
            (true, true) if sort == Sort::Title => (Sort::Artist, false),
            (true, true) => (Sort::Default, false),
            (false, false) if l.sort == Sort::Artist && sort == Sort::Title => (Sort::Artist, true),
            (false, true) if l.sort == Sort::Artist && sort == Sort::Title => (Sort::Default, false),
            _ => (sort, false),
        };
        l.selected = None;
    }

    /// Songs can be pushed aside: to the right to queue them, to the left to like them. Returns where
    /// the row is now.
    fn row_swipe(&mut self, ui: &Ui, r: Rect, id: Id, track: &Track) -> Rect {
        const FAR: f32 = 70.0;
        if !touch::enabled() || !track.uri.starts_with("spotify:track:") {
            return r;
        }
        let ctx = ui.ctx();
        let drag = touch::drag(ui, id.with("swipe"), r, touch::Axis::X);
        let shift = match drag {
            Some(d) if !d.up => {
                // It gives way less and less beyond the point where it does something.
                let far = d.total.abs();
                let x = d.total.signum() * if far > FAR { FAR + (far - FAR) * 0.25 } else { far };
                let was = ctx.animate_value_with_time(id.with("at"), x, 0.0);
                let _ = was;
                let passed = far > FAR;
                if ctx.data_mut(|m| std::mem::replace(m.get_temp_mut_or_default::<bool>(id.with("far")), passed)) != passed {
                    phone::tick();
                }
                x
            }
            _ => ctx.animate_value_with_time(id.with("at"), 0.0, 0.16),
        };
        if let Some(d) = drag.filter(|d| d.up && d.total.abs() > FAR) {
            ctx.data_mut(|m| m.insert_temp(id.with("far"), false));
            if d.total > 0.0 {
                self.send(Command::AddToQueue(vec![track.uri.clone()]));
            } else {
                self.toggle_like(&track.uri);
            }
        }
        if shift.abs() > 0.5 {
            let t = self.theme;
            let k = (shift.abs() / FAR).min(1.0);
            let color = mix(t.hover, t.accent, if k >= 1.0 { 1.0 } else { 0.0 });
            let p = ui.painter();
            p.rect_filled(r, rounding(6.0), color);
            let (ic, x) = if shift > 0.0 { (icon::QUEUE, r.left() + 30.0) } else { (icon::HEART, r.right() - 30.0) };
            let c = if k >= 1.0 { t.on_accent } else { t.text };
            let liked = shift < 0.0 && self.liked.contains(&track.uri);
            glyph(p, Pos2::new(x, r.center().y), ic, 18.0 + 5.0 * k, fade(c, k), liked);
            let moved = r.translate(Vec2::new(shift, 0.0));
            p.rect_filled(moved, rounding(6.0), t.surface);
            return moved;
        }
        r
    }

    /// Below an artist's music: who they are and what goes with them.
    fn artist_tail(&mut self, ui: &mut Ui, page: &Page, info: &ArtistInfo) {
        let t = self.theme;
        let w = ui.available_width();
        for s in &info.shelves {
            self.shelf(ui, &s.title, &s.cards);
        }
        if !info.concerts.is_empty() {
            self.heading(ui, "On tour");
            for (i, c) in info.concerts.iter().take(6).enumerate() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 60.0), Sense::hover());
                let r = r.shrink2(Vec2::new(pad() - 8.0, 1.0));
                let resp = hit(ui, r, ("concert", i), &c.title);
                let h = hover_t(ui, &resp);
                let p = ui.painter();
                p.rect_filled(r, rounding(8.0), fade(t.text, 0.07 * h));
                let day = Rect::from_min_size(Pos2::new(r.left() + 8.0, r.center().y - 22.0), Vec2::splat(44.0));
                p.rect_filled(day, rounding(8.0), t.raised);
                let date = chrono::NaiveDate::parse_from_str(c.date.get(..10).unwrap_or(""), "%Y-%m-%d").ok();
                if let Some(d) = date {
                    line(&d.format("%b").to_string(), 10.5, Semi, t.accent).center(p, day.center() - Vec2::new(0.0, 10.0));
                    line(&d.format("%-d").to_string(), 17.0, Display, t.text).center(p, day.center() + Vec2::new(0.0, 7.0));
                }
                let x = day.right() + 12.0;
                line(&c.title, 14.0, Medium, t.text).max(r.right() - x - 8.0).left(p, Pos2::new(x, r.center().y - 9.5));
                line(&c.place, 12.5, Regular, t.sub).max(r.right() - x - 8.0).left(p, Pos2::new(x, r.center().y + 10.0));
                if resp.clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(super::sheets::web_link(&c.uri)));
                }
            }
        }
        if info.about.is_empty() {
            return;
        }
        self.heading(ui, "About");
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 260.0), Sense::hover());
        let card = r.shrink2(Vec2::new(pad(), 4.0));
        let card = Rect::from_min_size(card.min, Vec2::new(card.width().min(560.0), card.height()));
        let resp = hit(ui, card, "about", "About the artist");
        if let Some(url) = info.header.as_deref().or(page.cover.as_deref()) {
            wide_picture(ui, card, url, 14.0, &t);
        }
        let p = ui.painter();
        p.rect_filled(card, rounding(14.0), Color32::from_black_alpha(120));
        let x = card.left() + 18.0;
        let inner = card.width() - 36.0;
        if info.rank > 0 {
            line(&format!("#{} in the world", info.rank), 13.0, Semi, Color32::WHITE).left(p, Pos2::new(x, card.top() + 24.0));
        }
        let listeners = format!("{} monthly listeners", text::thousands(info.monthly_listeners));
        line(&listeners, 16.0, Semi, Color32::WHITE).max(inner).left(p, Pos2::new(x, card.bottom() - 78.0));
        let mut job = egui::text::LayoutJob::simple(info.about.clone(), text::font(13.0, Regular), Color32::from_white_alpha(215), inner);
        job.wrap.max_rows = 3;
        let galley = p.layout_job(job);
        p.galley(Pos2::new(x, card.bottom() - 62.0), galley, Color32::WHITE);
        if resp.clicked() {
            self.show_dialog(Dialog::About(page.uri.clone()));
        }
        ui.add_space(10.0);
    }

    /// `slot` identifies the row on screen, `number` is what the first column shows.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn track_row(
        &mut self, ui: &Ui, r: Rect, track: &Track, slot: usize, number: usize, kind: Kind, context: Option<&str>, has_dates: bool,
    ) {
        let t = self.theme;
        let id = ui.id().with(("row", slot, &track.uri));
        let r = self.row_swipe(ui, r, id, track);
        let c = Columns::new(r, kind, has_dates);
        let y = r.center().y;
        let resp = ui.interact(r, id, Sense::click());
        let resp = labelled(resp, egui::WidgetType::Button, &format!("{} by {}", track.title, track.artist_line()));
        let touch = phone::touch();
        let hovered = !touch && ui.rect_contains_pointer(r) && self.menu.is_none();
        let selected = !touch && self.list.selected == Some(slot);
        let p = ui.painter();
        if hovered || selected || (touch && resp.is_pointer_button_down_on()) {
            p.rect_filled(r, rounding(6.0), fade(t.text, if selected { 0.11 } else { 0.07 }));
        }

        let current = self.is_current(&track.uri);
        let playing = current && self.is_playing();
        let num = Rect::from_center_size(Pos2::new(c.number, y), Vec2::new(40.0, r.height()));
        let play = if hovered { Some(hit(ui, num, (slot, "play"), if playing { "Pause" } else { "Play" })) } else { None };
        if hovered {
            glyph(p, num.center(), if playing { icon::PAUSE } else { icon::PLAY }, 16.0, t.text, true);
        } else if c.narrow && c.art.is_some() {
            // The accent-coloured title marks the current song.
        } else if current {
            self.animate |= playing;
            equalizer(p, num.center(), t.accent, playing);
        } else {
            line(&number.to_string(), 13.5, Num, t.sub).center(p, num.center());
        }

        let small = r.height() < 50.0;
        if let Some(x) = c.art {
            let s = if small { 34.0 } else { 42.0 };
            let art = Rect::from_min_size(Pos2::new(x, y - s * 0.5), Vec2::splat(s));
            cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(4.0), false, &t);
        }
        let color = if current { t.accent } else { t.text };
        let (ty, ay) = if small { (y - 8.5, y + 9.0) } else { (y - 10.0, y + 10.5) };
        line(&track.title, 14.0, Medium, color).max(c.title_w).left(p, Pos2::new(c.title, ty));
        let mut ax = c.title;
        if track.explicit {
            let e = Rect::from_center_size(Pos2::new(ax + 7.5, ay), Vec2::splat(15.0));
            p.rect_filled(e, rounding(3.0), fade(t.sub, 0.35));
            line("E", 9.5, Semi, t.text).center(p, e.center());
            ax += 21.0;
        }
        let sub = if hovered { mix(t.sub, t.text, 0.5) } else { t.sub };
        if track.plays > 0 && context.is_some() {
            line(&text::thousands(track.plays), 12.5, Num, sub).max(c.title_w - (ax - c.title)).left(p, Pos2::new(ax, ay));
        } else if touch {
            // A finger aiming for the row must not land on an artist; the menu leads there.
            line(&track.artist_line(), 12.5, Regular, sub).max(c.title_w - (ax - c.title)).left(p, Pos2::new(ax, ay));
        } else {
            self.artist_links(ui, Pos2::new(ax, ay), c.title_w - (ax - c.title), track, 12.5, sub);
        }
        if let Some((x, w)) = c.album {
            let l = line(&track.album.name, 13.0, Regular, sub).max(w);
            if link(ui, Pos2::new(x, y), l, (slot, "album"), t.text).clicked() {
                self.open_uri(&track.album.uri);
            }
        }
        if let Some(x) = c.added {
            let when = text::added(track.added_at, chrono::Local::now());
            line(&when, 13.0, Regular, sub).left(p, Pos2::new(x, y));
        }
        self.heart(ui, Pos2::new(c.heart, y), &track.uri, 17.0, hovered);
        if !c.narrow {
            line(&text::time(track.duration_ms), 13.0, Num, sub).right(p, Pos2::new(c.time, y));
        }
        if hovered || touch {
            let b = IconButton::new(icon::DOTS_THREE, "More", t.sub).size(20.0);
            if b.show(ui, Pos2::new(c.more, y), (slot, "more"), &t).clicked() {
                self.open_track_menu(Pos2::new(c.more, y + 14.0), track, context);
            }
        }

        if play.is_some_and(|p| p.clicked()) || resp.double_clicked() || (touch && resp.clicked()) {
            self.play_track(track, context);
        } else if resp.clicked() {
            self.list.selected = Some(slot);
        }
        self.track_menu(ui, &resp, track, context);
    }
}

fn skeleton(ui: &Ui, rect: Rect, t: &crate::theme::Theme) {
    let p = ui.painter();
    let time = ui.input(|i| i.time) as f32;
    let c = fade(t.text, 0.05 + 0.02 * (time * 4.0).sin());
    let block = |x: f32, y: f32, w: f32, h: f32, r: f32| {
        p.rect_filled(Rect::from_min_size(rect.min + Vec2::new(x, y), Vec2::new(w, h)), rounding(r), c);
    };
    block(pad(), 32.0, 204.0, 204.0, 8.0);
    block(pad() + 230.0, 130.0, (rect.width() * 0.4).min(420.0), 44.0, 8.0);
    block(pad() + 230.0, 206.0, 190.0, 14.0, 5.0);
    block(pad(), 262.0, 52.0, 52.0, 26.0);
    let mut y = 372.0;
    while y < rect.height() {
        block(pad() + 44.0, y, 42.0, 42.0, 4.0);
        block(pad() + 98.0, y + 5.0, 210.0, 12.0, 5.0);
        block(pad() + 98.0, y + 25.0, 130.0, 10.0, 5.0);
        y += 56.0;
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Link;

    fn page() -> Page {
        let track = |title: &str, artist: &str, at| Track {
            title: title.into(),
            artists: vec![Link { uri: String::new(), name: artist.into() }],
            added_at: at,
            ..Default::default()
        };
        Page { tracks: vec![track("Beta", "Zed", 3), track("alpha", "Yan", 1), track("Gamma", "alpha", 2)], ..Default::default() }
    }

    #[test]
    fn filters_and_sorts() {
        let mut list = List::default();
        assert_eq!(compute_order(&page(), &list), [0, 1, 2]);
        list.filter = "ALPHA".into();
        assert_eq!(compute_order(&page(), &list), [1, 2]);
        list.filter.clear();
        list.sort = Sort::Title;
        assert_eq!(compute_order(&page(), &list), [1, 0, 2]);
        list.sort = Sort::Added;
        list.descending = true;
        assert_eq!(compute_order(&page(), &list), [0, 2, 1]);
    }

    #[test]
    fn columns_never_overlap() {
        for w in [420.0, 600.0, 700.0, 900.0, 1500.0] {
            for kind in [Kind::Album, Kind::Playlist, Kind::Artist] {
                let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, 56.0));
                let c = Columns::new(r, kind, true);
                assert!(c.title_w > 90.0, "{w} {kind:?} {}", c.title_w);
                let mut edge = c.title + c.title_w;
                for (x, w) in c.album.into_iter().chain(c.added.map(|x| (x, 90.0))) {
                    assert!(x >= edge);
                    edge = x + w;
                }
                assert!(edge <= c.heart);
            }
        }
    }
}
