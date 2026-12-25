//! What lies over a page: menus and dialogs. On phones they come up from below and follow the finger,
//! on computers dialogs are cards in the middle.

use eframe::egui::{self, Area, Color32, Id, Key, Order, Pos2, Rect, Sense, Ui, UiBuilder, Vec2};
use egui_phosphor::regular as icon;

use super::phone::{self, tick};
use super::text::{self, Weight::*, line};
use super::widgets::{self, *};
use super::{App, MenuTarget, touch};
use crate::model::{Card, Command, DeviceKind, Kind, Track};
use crate::remote;
use crate::theme::{Theme, mix};

pub(super) type Act = Box<dyn FnOnce(&mut App)>;

/// A line of a menu.
pub(super) struct Item {
    pub icon: &'static str,
    pub label: String,
    /// A second, smaller line; phones only
    pub note: String,
    /// The current choice
    pub on: bool,
    pub act: Act,
}

impl Item {
    pub fn new(icon: &'static str, label: impl Into<String>, act: impl FnOnce(&mut App) + 'static) -> Option<Self> {
        Some(Self { icon, label: label.into(), note: String::new(), on: false, act: Box::new(act) })
    }
}

pub(super) enum Dialog {
    Menu(MenuTarget),
    Credits(Track),
    /// Choose the playlist these songs go to
    AddTo(Vec<String>),
    /// Name a new playlist that begins with these songs
    Name { tracks: Vec<String>, text: String },
    /// An artist's biography
    About(String),
    Sleep,
    /// How an iPhone gets updates without a computer
    Updates,
}

/// How far a dialog has come up, and whether it should stay.
#[derive(Default)]
pub(super) struct Raised {
    sheet: touch::Sheet,
    pub open: bool,
}

/// Draws a card over the darkened page. Returns false once it is gone.
fn raise(ctx: &egui::Context, raised: &mut Raised, height: f32, t: &Theme, phone: bool, add: impl FnOnce(&mut Ui)) -> bool {
    let k = raised.sheet.step(ctx, raised.open);
    if k <= 0.0 && !raised.open {
        return false;
    }
    let screen = ctx.screen_rect();
    let [_, top, _, bottom] = phone::insets(ctx);
    Area::new(Id::new("raised")).order(Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        let (_, back) = ui.allocate_exact_size(screen.size(), Sense::click());
        ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha((150.0 * k) as u8));
        let card = if phone {
            let h = (height + 22.0 + bottom.max(10.0)).min(screen.height() - top - 40.0);
            Rect::from_min_size(Pos2::new(screen.left(), screen.bottom() - h * k), Vec2::new(screen.width(), h))
        } else {
            let size = Vec2::new(460.0, height + 36.0).min(screen.size() - Vec2::splat(40.0));
            Rect::from_center_size(screen.center() + Vec2::new(0.0, 14.0 * (1.0 - k)), size)
        };
        if back.clicked() && back.interact_pointer_pos().is_some_and(|p| !card.contains(p)) {
            raised.open = false;
        }
        if !phone {
            ui.set_opacity(k);
        }
        let p = ui.painter();
        if phone {
            // One rounded rectangle that goes on below the screen.
            let mut r = card;
            r.max.y += 40.0;
            p.rect_filled(r, rounding(20.0), t.raised);
            let grip = Rect::from_center_size(Pos2::new(card.center().x, card.top() + 9.0), Vec2::new(38.0, 4.5));
            p.rect_filled(grip, rounding(2.0), fade(t.text, 0.25));
        } else {
            widgets::shadow(p, card, 16.0, 60, 140);
            p.rect_filled(card, rounding(16.0), t.raised);
        }
        let inner = if phone {
            Rect::from_min_max(card.min + Vec2::new(0.0, 22.0), card.max - Vec2::new(0.0, bottom.max(10.0)))
        } else {
            card.shrink2(Vec2::new(4.0, 18.0))
        };
        let mut child = ui.new_child(UiBuilder::new().id_salt("card").max_rect(inner));
        child.set_clip_rect(inner);
        add(&mut child);
        if phone {
            if let Some(d) = touch::drag_if(ui, Id::new("raised"), card, touch::Axis::Y, |total| total > 0.0) {
                let up = touch::Drag { moved: -d.moved, total: -d.total, speed: -d.speed, up: d.up };
                if let Some(open) = raised.sheet.follow(up, card.height()) {
                    raised.open = open;
                }
            }
        }
    });
    true
}

impl App {
    pub(super) fn show_dialog(&mut self, dialog: Dialog) {
        if let Dialog::Credits(track) = &dialog {
            if !self.credits.contains_key(&track.uri) {
                self.send(Command::LoadCredits(track.uri.clone()));
            }
        }
        self.focus_name = matches!(dialog, Dialog::Name { .. });
        self.dialog = Some(dialog);
        self.raised.open = true;
    }

    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        if self.phone {
            if let Some(menu) = self.menu.take() {
                tick();
                self.show_dialog(Dialog::Menu(menu.target));
            }
        }
        let Some(mut dialog) = self.dialog.take() else { return };
        let mut raised = std::mem::take(&mut self.raised);
        let phone = self.phone;
        let t = self.theme;
        let limit = ctx.screen_rect().height() * if phone { 0.86 } else { 0.8 };
        let mut act: Option<Act> = None;
        let stays = match &mut dialog {
            Dialog::Menu(target) => {
                let items = self.menu_items(ctx, target);
                let head = match target {
                    MenuTarget::Devices => 66.0,
                    _ => 82.0,
                };
                let row = 54.0;
                let h = head + items.iter().map(|i| if i.is_some() { row } else { 13.0 }).sum::<f32>();
                raise(ctx, &mut raised, h.min(limit), &t, true, |ui| act = self.menu_sheet(ui, target, items, head, row))
            }
            Dialog::Credits(track) => raise(ctx, &mut raised, limit.min(560.0), &t, phone, |ui| act = self.credits_card(ui, track)),
            Dialog::AddTo(tracks) => raise(ctx, &mut raised, limit.min(620.0), &t, phone, |ui| act = self.playlist_card(ui, tracks)),
            Dialog::Name { tracks, text } => {
                // Above the keyboard, which covers the lower half of a phone.
                let h = if phone { limit } else { 170.0 };
                raise(ctx, &mut raised, h, &t, phone, |ui| act = self.name_card(ui, tracks, text))
            }
            Dialog::About(uri) => raise(ctx, &mut raised, limit.min(700.0), &t, phone, |ui| act = self.about_card(ui, uri)),
            Dialog::Sleep => raise(ctx, &mut raised, 76.0 + 48.0 * 6.0, &t, phone, |ui| act = self.sleep_card(ui)),
            Dialog::Updates => raise(ctx, &mut raised, 350.0, &t, phone, |ui| act = self.updates_card(ui)),
        };
        if act.is_some() {
            raised.open = false;
        }
        self.raised = raised;
        if stays {
            self.dialog = Some(dialog);
        }
        if let Some(act) = act {
            tick();
            act(self);
        }
    }

    /// Whether Escape or the back button had something to close.
    pub(super) fn close_dialog(&mut self) -> bool {
        self.dialog.is_some() && std::mem::take(&mut self.raised.open)
    }

    fn menu_sheet(&mut self, ui: &mut Ui, target: &MenuTarget, items: Vec<Option<Item>>, head: f32, row: f32) -> Option<Act> {
        let t = self.theme;
        let r = ui.max_rect();
        let p = ui.painter().clone();
        let art = Rect::from_min_size(r.min + Vec2::new(20.0, 6.0), Vec2::splat(52.0));
        let w = r.width() - 112.0;
        let two = |title: &str, sub: &str| {
            line(title, 15.5, Semi, t.text).max(w).left(&p, Pos2::new(art.right() + 14.0, art.center().y - 10.0));
            line(sub, 13.0, Regular, t.sub).max(w).left(&p, Pos2::new(art.right() + 14.0, art.center().y + 11.0));
        };
        match target {
            MenuTarget::Track { track, .. } => {
                cover(ui, art, track.cover.as_deref(), CoverShape::Rounded(6.0), false, &t);
                two(&track.title, &track.artist_line());
            }
            MenuTarget::Card(c) => {
                let shape = if c.kind.is_round() { CoverShape::Circle } else { CoverShape::Rounded(6.0) };
                cover(ui, art, c.cover.as_deref(), shape, c.kind == Kind::Liked, &t);
                two(&c.name, if c.subtitle.is_empty() { c.kind.label() } else { &c.subtitle });
            }
            MenuTarget::Devices => {
                line("Where should it play?", 20.0, Display, t.text).left(&p, Pos2::new(r.left() + 20.0, r.top() + 20.0));
                let about = match crate::webplayer::available() {
                    true => "On this phone, or on another device that you steer from here.",
                    false => "Spotifast is the remote. The sound comes from one of these.",
                };
                line(about, 12.5, Regular, t.sub)
                    .max(r.width() - 40.0)
                    .left(&p, Pos2::new(r.left() + 20.0, r.top() + 44.0));
            }
        }
        let body = Rect::from_min_max(Pos2::new(r.left(), r.top() + head - 8.0), r.max);
        let mut ui = ui.new_child(UiBuilder::new().id_salt("items").max_rect(body));
        ui.set_clip_rect(body);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut act = None;
        let total: f32 = items.iter().map(|i| if i.is_some() { row } else { 13.0 }).sum();
        let list = |ui: &mut Ui| {
            for (i, item) in items.into_iter().enumerate() {
                let w = ui.available_width();
                let Some(item) = item else {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 13.0), Sense::hover());
                    ui.painter().hline(r.left() + 20.0..=r.right() - 20.0, r.center().y, egui::Stroke::new(1.0_f32, t.line));
                    continue;
                };
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, row), Sense::hover());
                let resp = hit(ui, r, ("item", i), &item.label);
                if resp.is_pointer_button_down_on() {
                    ui.painter().rect_filled(r.shrink2(Vec2::new(8.0, 1.0)), rounding(10.0), fade(t.text, 0.08));
                }
                let color = if item.on { t.accent } else { t.text };
                let p = ui.painter();
                glyph(p, Pos2::new(r.left() + 34.0, r.center().y), item.icon, 22.0, if item.on { t.accent } else { t.sub }, item.on);
                let x = r.left() + 62.0;
                let w = r.right() - x - 20.0;
                if item.note.is_empty() {
                    line(&item.label, 15.5, Medium, color).max(w).left(p, Pos2::new(x, r.center().y));
                } else {
                    line(&item.label, 15.5, Medium, color).max(w).left(p, Pos2::new(x, r.center().y - 9.0));
                    line(&item.note, 12.0, Regular, t.sub).max(w).left(p, Pos2::new(x, r.center().y + 11.0));
                }
                if resp.clicked() {
                    act = Some(item.act);
                }
            }
        };
        if total > body.height() + 1.0 {
            touch::scroll("menu").in_sheet().show(&mut ui, list);
        } else {
            list(&mut ui);
        }
        act
    }

    /// Title and close button of a dialog; returns the rest of it.
    fn card_head(&mut self, ui: &mut Ui, title: &str, sub: &str) -> (Rect, bool) {
        let t = self.theme;
        let r = ui.max_rect();
        let y = r.top() + 16.0;
        line(title, 19.0, Display, t.text).max(r.width() - 80.0).left(ui.painter(), Pos2::new(r.left() + 20.0, y));
        if !sub.is_empty() {
            line(sub, 13.0, Regular, t.sub).max(r.width() - 80.0).left(ui.painter(), Pos2::new(r.left() + 20.0, y + 23.0));
        }
        let close = IconButton::new(icon::X, "Close", t.sub).size(17.0);
        let closed = close.show(ui, Pos2::new(r.right() - 26.0, y), "close", &t).clicked();
        (Rect::from_min_max(Pos2::new(r.left(), r.top() + if sub.is_empty() { 42.0 } else { 62.0 }), r.max), closed)
    }

    fn credits_card(&mut self, ui: &mut Ui, track: &Track) -> Option<Act> {
        let t = self.theme;
        let (body, closed) = self.card_head(ui, "Credits", &format!("{} • {}", track.title, track.artist_line()));
        if closed {
            return Some(Box::new(|_| {}));
        }
        let Some(credits) = self.credits.get(&track.uri).cloned() else {
            spinner(ui.painter(), body.center(), 12.0, t.sub);
            return None;
        };
        if credits.roles.is_empty() {
            line("Spotify has no credits for this song.", 14.0, Regular, t.sub).center(ui.painter(), body.center());
            return None;
        }
        let mut act: Option<Act> = None;
        let mut ui = ui.new_child(UiBuilder::new().id_salt("credits").max_rect(body));
        ui.set_clip_rect(body);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        touch::scroll("credits").in_sheet().show(&mut ui, |ui| {
            let w = ui.available_width();
            for (role, people) in &credits.roles {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
                line(role, 13.0, Semi, t.sub).max(w - 40.0).left(ui.painter(), Pos2::new(r.left() + 20.0, r.center().y + 4.0));
                for (i, who) in people.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
                    let l = line(&who.name, 15.0, Medium, t.text).max(w - 40.0);
                    let at = Pos2::new(r.left() + 20.0, r.center().y);
                    if Kind::of(&who.uri).is_none() {
                        l.left(ui.painter(), at);
                    } else if link(ui, at, l, ("credit", role, i), t.accent).clicked() {
                        let uri = who.uri.clone();
                        act = Some(Box::new(move |a: &mut App| a.open_uri(&uri)));
                    }
                }
            }
            if !credits.source.is_empty() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 50.0), Sense::hover());
                line(&format!("Source: {}", credits.source), 12.0, Regular, t.faint).max(w - 40.0).left(ui.painter(), Pos2::new(r.left() + 20.0, r.center().y));
            }
        });
        act
    }

    /// Playlists that take songs.
    fn own_playlists(&self) -> Vec<Card> {
        let me = &self.library.display_name;
        self.library.playlists.iter().filter(|p| &p.subtitle == me || self.pages.get(&p.uri).is_some_and(|p| p.editable)).cloned().collect()
    }

    fn playlist_card(&mut self, ui: &mut Ui, tracks: &[String]) -> Option<Act> {
        let t = self.theme;
        let songs = text::count(tracks.len(), "song");
        let (body, closed) = self.card_head(ui, "Add to playlist", &songs);
        if closed {
            return Some(Box::new(|_| {}));
        }
        let lists = self.own_playlists();
        let mut act: Option<Act> = None;
        let mut ui = ui.new_child(UiBuilder::new().id_salt("lists").max_rect(body));
        ui.set_clip_rect(body);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        touch::scroll("lists").in_sheet().show(&mut ui, |ui| {
            let w = ui.available_width();
            let row = |ui: &mut Ui, id: usize, name: &str| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 60.0), Sense::hover());
                let resp = hit(ui, r.shrink2(Vec2::new(8.0, 1.0)), ("list", id), name);
                let h = hover_t(ui, &resp);
                ui.painter().rect_filled(resp.rect, rounding(10.0), fade(t.text, 0.07 * h));
                (r, resp.clicked())
            };
            let (r, clicked) = row(ui, 0, "New playlist");
            let art = Rect::from_min_size(Pos2::new(r.left() + 20.0, r.center().y - 22.0), Vec2::splat(44.0));
            ui.painter().rect_filled(art, rounding(6.0), t.hover);
            glyph(ui.painter(), art.center(), icon::PLUS, 20.0, t.text, false);
            line("New playlist", 15.0, Semi, t.text).left(ui.painter(), Pos2::new(art.right() + 14.0, r.center().y));
            if clicked {
                let tracks = tracks.to_vec();
                act = Some(Box::new(move |a: &mut App| a.show_dialog(Dialog::Name { tracks, text: String::new() })));
            }
            for (i, c) in lists.iter().enumerate() {
                let (r, clicked) = row(ui, i + 1, &c.name);
                let art = Rect::from_min_size(Pos2::new(r.left() + 20.0, r.center().y - 22.0), Vec2::splat(44.0));
                cover(ui, art, c.cover.as_deref(), CoverShape::Rounded(6.0), false, &t);
                let x = art.right() + 14.0;
                line(&c.name, 15.0, Medium, t.text).max(r.right() - x - 20.0).left(ui.painter(), Pos2::new(x, r.center().y - 9.0));
                line(&text::count(c.count as usize, "song"), 12.5, Regular, t.sub).left(ui.painter(), Pos2::new(x, r.center().y + 10.0));
                if clicked {
                    let (playlist, name, tracks) = (c.uri.clone(), c.name.clone(), tracks.to_vec());
                    act = Some(Box::new(move |a: &mut App| a.send(Command::AddToPlaylist { playlist, name, tracks })));
                }
            }
        });
        act
    }

    fn name_card(&mut self, ui: &mut Ui, tracks: &[String], text: &mut String) -> Option<Act> {
        let t = self.theme;
        let (body, closed) = self.card_head(ui, "New playlist", "");
        if closed {
            return Some(Box::new(|_| {}));
        }
        let id = Id::new("playlist_name");
        let field = Rect::from_min_size(body.min + Vec2::new(20.0, 6.0), Vec2::new(body.width() - 40.0, 44.0));
        let resp = text_field(ui, field, id, text, Field { icon: "", hint: "Give it a name", size: 16.0, bg: t.hover }, &t);
        if std::mem::take(&mut self.focus_name) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let name = text.trim().to_string();
        let create = button(ui, Pos2::new(field.right(), field.bottom() + 34.0), "Create", !name.is_empty(), &t);
        let entered = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if (create.clicked() || entered) && !name.is_empty() {
            let tracks = tracks.to_vec();
            return Some(Box::new(move |a: &mut App| a.send(Command::CreatePlaylist { name, tracks })));
        }
        None
    }

    fn about_card(&mut self, ui: &mut Ui, uri: &str) -> Option<Act> {
        let t = self.theme;
        let page = self.pages.get(uri).cloned()?;
        let info = page.artist.as_ref()?;
        let (body, closed) = self.card_head(ui, &page.name, &format!("{} followers", text::thousands(info.followers)));
        if closed {
            return Some(Box::new(|_| {}));
        }
        let mut ui = ui.new_child(UiBuilder::new().id_salt("about").max_rect(body));
        ui.set_clip_rect(body);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        touch::scroll("about").in_sheet().show(&mut ui, |ui| {
            let w = ui.available_width();
            if let Some(url) = &info.header {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, w * 0.5), Sense::hover());
                wide_picture(ui, r.shrink2(Vec2::new(20.0, 4.0)), url, 12.0, &t);
                ui.add_space(8.0);
            }
            let galley = ui.painter().layout(info.about.clone(), text::font(14.5, Regular), mix(t.sub, t.text, 0.6), w - 40.0);
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, galley.size().y + 14.0), Sense::hover());
            ui.painter().galley(r.min + Vec2::new(20.0, 0.0), galley, t.text);
            if !info.cities.is_empty() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
                line("Where people listen", 15.5, Semi, t.text).left(ui.painter(), Pos2::new(r.left() + 20.0, r.center().y));
                let most = info.cities.iter().map(|c| c.1).max().unwrap_or(1).max(1) as f32;
                for (city, listeners) in &info.cities {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 38.0), Sense::hover());
                    let p = ui.painter();
                    line(city, 13.5, Medium, t.text).max(w - 160.0).left(p, Pos2::new(r.left() + 20.0, r.top() + 12.0));
                    line(&text::thousands(*listeners), 12.5, Num, t.sub).right(p, Pos2::new(r.right() - 20.0, r.top() + 12.0));
                    let bar = Rect::from_min_size(Pos2::new(r.left() + 20.0, r.top() + 24.0), Vec2::new(w - 40.0, 4.0));
                    p.rect_filled(bar, rounding(2.0), fade(t.text, 0.1));
                    let len = bar.width() * *listeners as f32 / most;
                    p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(len, 4.0)), rounding(2.0), t.accent);
                }
            }
            if !info.links.is_empty() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 56.0), Sense::hover());
                let mut x = r.left() + 20.0;
                for l in &info.links {
                    let name = capitalized(&l.name);
                    let c = chip(ui, Pos2::new(x, r.center().y), &name, false, &t);
                    if c.clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&l.uri));
                    }
                    x = c.rect.right() + 8.0;
                }
            }
            ui.add_space(16.0);
        });
        None
    }

    fn sleep_card(&mut self, ui: &mut Ui) -> Option<Act> {
        let t = self.theme;
        let left = self.sleep.and_then(|at| at.checked_duration_since(std::time::Instant::now()));
        let sub = match left {
            Some(d) => format!("The music stops in {} min", d.as_secs().div_ceil(60)),
            None => "The music stops by itself after".into(),
        };
        let (body, closed) = self.card_head(ui, "Sleep timer", &sub);
        if closed {
            return Some(Box::new(|_| {}));
        }
        let choices = [("Off", 0u64), ("15 minutes", 15), ("30 minutes", 30), ("45 minutes", 45), ("1 hour", 60), ("2 hours", 120)];
        for (i, (label, minutes)) in choices.into_iter().enumerate() {
            let r = Rect::from_min_size(body.min + Vec2::new(8.0, i as f32 * 48.0), Vec2::new(body.width() - 16.0, 46.0));
            let resp = hit(ui, r, ("sleep", i), label);
            let h = hover_t(ui, &resp);
            ui.painter().rect_filled(r, rounding(10.0), fade(t.text, 0.07 * h));
            line(label, 15.0, Medium, t.text).left(ui.painter(), Pos2::new(r.left() + 12.0, r.center().y));
            if resp.clicked() {
                return Some(Box::new(move |a: &mut App| {
                    let wait = std::time::Duration::from_secs(minutes * 60);
                    a.sleep = (minutes > 0).then(|| std::time::Instant::now() + wait);
                    a.send(Command::Sleep((minutes > 0).then_some(wait)));
                    a.toast(if minutes > 0 { format!("The music stops in {label}") } else { "Sleep timer off".into() }, false);
                }));
            }
        }
        None
    }

    fn updates_card(&mut self, ui: &mut Ui) -> Option<Act> {
        const STEPS: &str = "iOS lets no app replace itself. SideStore, a free app store for apps like this one, can: \
            it signs each version with your own Apple account, right on the iPhone.\n\n\
            1.  Connect the iPhone to a computer once and install SideStore with iloader.\n\
            2.  Get LocalDevVPN from the App Store and switch it on when SideStore asks.\n\
            3.  Come back and tap Update again.\n\n\
            SideStore also renews the app, so it does not stop after 7 days.";
        let t = self.theme;
        let (body, closed) = self.card_head(ui, "Updates on an iPhone", "Set up once, then no computer is needed");
        if closed {
            return Some(Box::new(|_| {}));
        }
        let galley = ui.painter().layout(STEPS.into(), text::font(14.5, Regular), mix(t.sub, t.text, 0.6), body.width() - 40.0);
        ui.painter().galley(body.min + Vec2::new(20.0, 4.0), galley, t.text);
        let guide = widgets::button(ui, Pos2::new(body.right() - 20.0, body.bottom() - 24.0), "Show the guide", true, &t);
        guide.clicked().then(|| -> Act {
            Box::new(|a| a.open_link = Some("https://github.com/melih67/spotifast#updating-on-an-iphone".into()))
        })
    }

    // ───────────── what menus offer ─────────────

    pub(super) fn menu_items(&self, ctx: &egui::Context, target: &MenuTarget) -> Vec<Option<Item>> {
        let mut items: Vec<Option<Item>> = Vec::new();
        let share = |uri: &str| {
            let url = web_link(uri);
            if phone::CAN_SHARE {
                return Item::new(icon::SHARE_NETWORK, "Share", move |a| phone::share(a, &url));
            }
            let ctx = ctx.clone();
            Item::new(icon::LINK, "Copy link", move |a| {
                ctx.copy_text(url);
                a.toast("Link copied", false);
            })
        };
        match target {
            MenuTarget::Devices => {
                let inside = crate::webplayer::available();
                if inside {
                    let mut item = Item::new(icon::DEVICE_MOBILE_SPEAKER, "This phone", |a| {
                        let play = a.wanted.take();
                        a.play_here(play);
                    });
                    if let Some(i) = &mut item {
                        i.on = self.devices.iter().any(|d| d.own && d.active);
                        i.note = if i.on { "Playing here".into() } else { String::new() };
                    }
                    items.push(item);
                } else if !crate::os::is_tv() && !self.devices.iter().any(|d| d.active && d.kind == DeviceKind::Phone) {
                    let mut item = Item::new(icon::DEVICE_MOBILE_SPEAKER, "This phone", |a| a.play_on(None));
                    if let Some(i) = &mut item {
                        i.note = "Opens Spotify for a moment, which makes the sound".into();
                    }
                    items.push(item);
                }
                for d in self.devices.iter().filter(|d| !(inside && d.own)) {
                    let id = d.id.clone();
                    let ic = match d.kind {
                        DeviceKind::Phone => icon::DEVICE_MOBILE_SPEAKER,
                        DeviceKind::Computer => icon::DESKTOP,
                        DeviceKind::Tv => icon::TELEVISION_SIMPLE,
                        DeviceKind::Speaker => icon::SPEAKER_HIGH,
                    };
                    let mut item = Item::new(ic, &d.name, move |a| a.play_on(Some(id)));
                    if let Some(i) = &mut item {
                        i.on = d.active;
                        i.note = if d.active { "Playing here".into() } else { String::new() };
                    }
                    items.push(item);
                }
            }
            MenuTarget::Track { track, context } => {
                let uri = track.uri.clone();
                if !self.phone {
                    let (tr, cx) = (track.clone(), context.clone());
                    items.push(Item::new(icon::PLAY, "Play", move |a| a.play_track(&tr, cx.as_deref())));
                }
                let u = uri.clone();
                items.push(Item::new(icon::QUEUE, "Add to queue", move |a| a.send(Command::AddToQueue(vec![u]))));
                let u = uri.clone();
                let label = if self.liked.contains(&uri) { "Remove from Liked Songs" } else { "Save to Liked Songs" };
                items.push(Item::new(icon::HEART, label, move |a| a.toggle_like(&u)));
                let u = uri.clone();
                items.push(Item::new(icon::PLUS_CIRCLE, "Add to playlist…", move |a| a.show_dialog(Dialog::AddTo(vec![u]))));
                let page = context.as_ref().and_then(|c| self.pages.get(c)).filter(|p| p.editable && p.kind == Kind::Playlist);
                if let Some(page) = page.filter(|_| !track.uid.is_empty()) {
                    let (playlist, uid) = (page.uri.clone(), track.uid.clone());
                    items.push(Item::new(icon::MINUS_CIRCLE, "Remove from this playlist", move |a| a.remove_from(playlist, uid)));
                }
                let u = uri.clone();
                items.push(Item::new(icon::BROADCAST, "Start song radio", move |a| a.send(Command::PlayRadio(u))));
                items.push(None);
                for artist in track.artists.iter().filter(|a| !a.uri.is_empty()).take(3) {
                    let uri = artist.uri.clone();
                    let label = if track.artists.len() == 1 { "Go to artist".into() } else { format!("Go to {}", artist.name) };
                    items.push(Item::new(icon::USER, label, move |a| a.open_uri(&uri)));
                }
                if !track.album.uri.is_empty() {
                    let uri = track.album.uri.clone();
                    items.push(Item::new(icon::VINYL_RECORD, "Go to album", move |a| a.open_uri(&uri)));
                }
                let tr = track.clone();
                items.push(Item::new(icon::INFO, "Show credits", move |a| a.show_dialog(Dialog::Credits(tr))));
                items.push(None);
                if !remote::enabled() && self.is_current(&uri) {
                    items.push(Item::new(icon::MOON, "Sleep timer…", |a| a.show_dialog(Dialog::Sleep)));
                }
                items.push(share(&uri));
            }
            MenuTarget::Card(card) => {
                let uri = card.uri.clone();
                if card.kind != Kind::User {
                    let u = uri.clone();
                    items.push(Item::new(icon::PLAY, "Play", move |a| {
                        a.start(Command::Play { context: u, track: None });
                    }));
                }
                if !matches!(card.kind, Kind::Artist | Kind::User) {
                    let u = uri.clone();
                    items.push(Item::new(icon::SHUFFLE, "Shuffle play", move |a| {
                        a.start(Command::PlayShuffled(u));
                    }));
                }
                let u = uri.clone();
                items.push(Item::new(icon::ARROW_RIGHT, "Open", move |a| a.open_uri(&u)));
                if let Some(page) = self.pages.get(&uri).filter(|p| !p.tracks.is_empty() && p.tracks.len() <= 100) {
                    let uris: Vec<String> = page.tracks.iter().map(|t| t.uri.clone()).collect();
                    let all = uris.clone();
                    items.push(Item::new(icon::QUEUE, "Add all to queue", move |a| a.send(Command::AddToQueue(uris))));
                    items.push(Item::new(icon::PLUS_CIRCLE, "Add all to playlist…", move |a| a.show_dialog(Dialog::AddTo(all))));
                }
                if card.kind != Kind::Liked {
                    if self.can_save(card) {
                        let saved = self.is_saved(&uri);
                        let label = match (card.kind, saved) {
                            (Kind::Artist, true) => "Stop following",
                            (Kind::Artist, false) => "Follow",
                            (_, true) => "Remove from your library",
                            (_, false) => "Add to your library",
                        };
                        let c = card.clone();
                        let ic = if saved { icon::MINUS_CIRCLE } else { icon::PLUS_CIRCLE };
                        items.push(Item::new(ic, label, move |a| a.set_saved(&c, !saved)));
                    }
                    items.push(None);
                    items.push(share(&uri));
                }
            }
        }
        items
    }

    pub(super) fn is_saved(&self, uri: &str) -> bool {
        let l = &self.library;
        [&l.playlists, &l.albums, &l.artists].into_iter().flatten().any(|c| c.uri == uri)
    }

    /// Whether it makes sense to offer saving; one's own playlists are always in the library.
    pub(super) fn can_save(&self, card: &Card) -> bool {
        let own = card.kind == Kind::Playlist
            && (card.subtitle == self.library.display_name || self.pages.get(&card.uri).is_some_and(|p| p.editable));
        !own && matches!(card.kind, Kind::Playlist | Kind::Album | Kind::Artist)
    }

    pub(super) fn set_saved(&mut self, card: &Card, saved: bool) {
        // Shown at once; the library is read again after Spotify has taken note.
        let l = std::sync::Arc::make_mut(&mut self.library);
        let list = match card.kind {
            Kind::Album => &mut l.albums,
            Kind::Artist => &mut l.artists,
            _ => &mut l.playlists,
        };
        list.retain(|c| c.uri != card.uri);
        if saved {
            list.insert(0, card.clone());
        }
        tick();
        self.send(Command::SetSaved { uri: card.uri.clone(), saved });
    }

    fn remove_from(&mut self, playlist: String, uid: String) {
        if let Some(page) = self.pages.get_mut(&playlist) {
            std::sync::Arc::make_mut(page).tracks.retain(|t| t.uid != uid);
        }
        self.send(Command::RemoveFromPlaylist { playlist, uid });
    }
}

pub(super) fn web_link(uri: &str) -> String {
    let mut parts = uri.split(':').skip(1);
    format!("https://open.spotify.com/{}/{}", parts.next().unwrap_or(""), parts.next().unwrap_or(""))
}

fn capitalized(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut chars = lower.chars();
    chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
}

/// A picture cropped to `r`.
pub(super) fn wide_picture(ui: &Ui, r: Rect, url: &str, radius: f32, t: &Theme) {
    use eframe::epaint::RectShape;
    let p = ui.painter();
    p.rect_filled(r, rounding(radius), t.hover);
    if let Some(art) = crate::images::whole(ui.ctx(), url, r.width()) {
        let [w, h] = art.texture.size();
        let (want, have) = (r.width() / r.height(), w as f32 / h.max(1) as f32);
        let half = if have > want { Vec2::new(0.5 * want / have, 0.5) } else { Vec2::new(0.5, 0.5 * have / want) };
        // Faces are rather in the upper part.
        let middle = Pos2::new(0.5, half.y + (0.5 - half.y) * 0.7);
        let uv = Rect::from_min_max(middle - half, middle + half);
        let tint = Color32::from_white_alpha((art.opacity(ui.ctx()) * 255.0) as u8);
        p.add(RectShape::filled(r, rounding(radius), tint).with_texture(art.texture.id(), uv));
    }
}
