//! The settings page.

use eframe::egui::{self, Color32, CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use egui_phosphor::regular as icon;

use super::{App, phone};
use super::text::{Weight::*, line};
use super::widgets::*;
use crate::model::Command;
use crate::webplayer::{self, State};
use crate::theme::{self, PRESETS, Theme, mix};

const ACCENTS: [u32; 8] = [0x1ed760, 0x2fcbe8, 0x5b8cff, 0x8f80ff, 0xff6398, 0xff5c5c, 0xff9544, 0xf5d547];
const NORMALIZATION: [(&str, &str); 5] =
    [("auto", "Auto"), ("off", "Off"), ("quiet", "Quiet"), ("normal", "Normal"), ("loud", "Loud")];

const SHORTCUTS: [(&str, &str); 16] = [
    ("Space", "Play or pause"),
    ("Ctrl K", "Search"),
    ("Ctrl →  /  Ctrl ←", "Next / previous song"),
    ("→  /  ←", "Seek 5 seconds"),
    ("Ctrl ↑  /  Ctrl ↓", "Volume"),
    ("M", "Mute"),
    ("S", "Shuffle"),
    ("R", "Repeat"),
    ("L", "Save to Liked Songs"),
    ("Q", "Queue"),
    ("T", "Lyrics"),
    ("F11", "Now Playing"),
    ("V", "Next visual"),
    ("↑  /  ↓  /  Enter", "Choose and play a song"),
    ("Alt ←  /  Alt →", "Back / forward"),
    ("Ctrl ,", "Settings"),
];

/// A group of rows sharing one rounded card.
struct Group {
    left: f32,
    width: f32,
    theme: Theme,
}

impl Group {
    fn title(&self, ui: &mut Ui, text: &str) {
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::hover());
        line(text, 17.0, Display, self.theme.text).left(ui.painter(), Pos2::new(self.left, r.bottom() - 17.0));
    }

    /// Paint one row; `edge` says whether it is the first and/or last. Returns the point where
    /// a right-aligned control goes.
    fn row(&self, ui: &mut Ui, label: &str, detail: &str, control: f32, edge: (bool, bool)) -> Pos2 {
        let t = &self.theme;
        let h = if detail.is_empty() { 54.0 } else { 66.0 };
        let r = self.space(ui, h, edge);
        let p = ui.painter();
        let w = r.width() - 36.0 - control - 16.0;
        let x = r.left() + 18.0;
        if detail.is_empty() {
            line(label, 14.0, Medium, t.text).max(w).left(p, Pos2::new(x, r.center().y));
        } else {
            line(label, 14.0, Medium, t.text).max(w).left(p, Pos2::new(x, r.center().y - 10.0));
            line(detail, 12.5, Regular, t.sub).max(w).left(p, Pos2::new(x, r.center().y + 11.0));
        }
        Pos2::new(r.right() - 18.0, r.center().y)
    }

    fn space(&self, ui: &mut Ui, h: f32, (first, last): (bool, bool)) -> Rect {
        let (a, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        let r = Rect::from_min_size(Pos2::new(self.left, a.top()), Vec2::new(self.width, h));
        let (n, s) = (if first { 12 } else { 0 }, if last { 12 } else { 0 });
        ui.painter().rect_filled(r, CornerRadius { nw: n, ne: n, sw: s, se: s }, self.theme.raised);
        if !first {
            ui.painter().hline(r.x_range().shrink(18.0), r.top(), Stroke::new(1.0_f32, self.theme.line));
        }
        r
    }
}

impl App {
    pub(super) fn settings_view(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let before = self.settings.clone();
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        super::touch::scroll("settings").show(ui, |ui| {
            let full = ui.max_rect();
            let width = (full.width() - phone::pad() * 2.0).min(800.0);
            let g = Group { left: full.center().x - width * 0.5, width, theme: t };
            let (r, _) = ui.allocate_exact_size(Vec2::new(full.width(), 74.0), Sense::hover());
            line("Settings", 29.0, Display, t.text).left(ui.painter(), Pos2::new(g.left, r.center().y + 6.0));

            self.appearance(ui, &g);
            let remote = crate::remote::enabled();
            if !remote {
                self.playback(ui, &g);
            } else if webplayer::available() {
                self.own_player(ui, &g);
            }
            self.account(ui, &g);
            self.updates(ui, &g);

            if !remote {
                g.title(ui, "Keyboard shortcuts");
            }
            for (i, pair) in SHORTCUTS.chunks(2).enumerate().filter(|_| !remote) {
                let r = g.space(ui, 44.0, (i == 0, i + 1 == SHORTCUTS.len() / 2));
                for (j, (keys, what)) in pair.iter().enumerate() {
                    let left = r.left() + 18.0 + j as f32 * r.width() * 0.5;
                    let right = r.left() + (j as f32 + 1.0) * r.width() * 0.5 - 18.0;
                    let y = r.center().y;
                    line(what, 13.0, Regular, t.text).max(right - left).left(ui.painter(), Pos2::new(left, y));
                    let keys = super::keys(keys);
                    let l = line(&keys, 11.5, Semi, t.sub);
                    let w = l.width(ui.painter()) + 16.0;
                    let key = Rect::from_min_size(Pos2::new(right - w, y - 12.0), Vec2::new(w, 24.0));
                    ui.painter().rect_filled(key, rounding(6.0), t.hover);
                    l.center(ui.painter(), key.center());
                }
            }

            let (r, _) = ui.allocate_exact_size(Vec2::new(full.width(), 84.0), Sense::hover());
            let player = if remote { "" } else { "Playback by Spotify Soloist, " };
            let about = format!(
                "Spotifast {}  •  {player}metadata by librespot  •  Not affiliated with Spotify",
                env!("CARGO_PKG_VERSION")
            );
            line(&about, 12.0, Regular, t.faint).max(g.width).left(ui.painter(), Pos2::new(g.left, r.center().y));
        });
        if self.settings != before {
            self.settings_changed();
        }
    }

    fn appearance(&mut self, ui: &mut Ui, g: &Group) {
        let t = self.theme;
        g.title(ui, "Appearance");
        let columns = if self.phone { 2 } else { 4 };
        let (gap, h) = (10.0, 104.0);
        let w = (g.width - 36.0 - gap * (columns - 1) as f32) / columns as f32;
        let rows = PRESETS.len().div_ceil(columns) as f32;
        let area = g.space(ui, rows * (h + gap) + 26.0, (true, false));
        for (i, preset) in PRESETS.iter().enumerate() {
            let min = area.min
                + Vec2::new(18.0 + (i % columns) as f32 * (w + gap), 18.0 + (i / columns) as f32 * (h + gap));
            let r = Rect::from_min_size(min, Vec2::new(w, h));
            if self.theme_tile(ui, r, preset) {
                self.settings.theme = preset.id.into();
            }
        }

        let at = g.row(ui, "Match album art", "Take the accent colour from the song that is playing", 60.0, (false, false));
        if toggle(ui, at, self.settings.adaptive_accent, "Match album art", &t) {
            self.settings.adaptive_accent = !self.settings.adaptive_accent;
        }
        if !self.settings.adaptive_accent {
            let (label, detail) = if self.phone { ("", "") } else { ("Accent colour", "Pick one, or type any hex value") };
            let at = g.row(ui, label, detail, 380.0, (false, false));
            self.accent_picker(ui, at);
        }

        let at = g.row(ui, "Interface size", "", if self.phone { 190.0 } else { 260.0 }, (false, false));
        let label = format!("{:.0}%", self.settings.ui_scale * 100.0);
        line(&label, 13.0, Num, t.sub).right(ui.painter(), at);
        let bar = Rect::from_min_max(at - Vec2::new(if self.phone { 170.0 } else { 234.0 }, 11.0), at + Vec2::new(-54.0, 11.0));
        // Applied on release: rescaling under the pointer would make the handle run away.
        let id = Id::new("ui_scale_drag");
        let held: Option<f32> = ui.data(|d| d.get_temp(id));
        let out = slider(ui, bar, "ui_scale", held.unwrap_or((self.settings.ui_scale - 0.8) / 0.6), "Interface size", &t);
        if let Some(v) = out.value {
            ui.data_mut(|d| d.insert_temp(id, v));
        }
        if out.resp.drag_stopped() || out.resp.clicked() {
            if let Some(v) = ui.data_mut(|d| d.remove_temp::<f32>(id)) {
                self.settings.ui_scale = ((0.8 + v * 0.6) * 20.0).round() / 20.0;
            }
        }

        let flag = |ui: &mut Ui, label: &str, detail: &str, value: bool, last: bool| -> bool {
            let at = g.row(ui, label, detail, 60.0, (false, last));
            if toggle(ui, at, value, label, &t) { !value } else { value }
        };
        let remote = crate::remote::enabled();
        self.settings.compact_rows =
            flag(ui, "Compact track lists", "Fit more songs on screen", self.settings.compact_rows, remote);
        if remote {
            return;
        }
        self.settings.compact_sidebar =
            flag(ui, "Compact sidebar", "Show artwork only", self.settings.compact_sidebar, false);
        self.settings.show_quality =
            flag(ui, "Show audio quality", "Display the stream quality in the player bar", self.settings.show_quality, crate::os::NATIVE_BUTTONS);
        if crate::os::NATIVE_BUTTONS {
            return;
        }
        let system = flag(ui, "System title bar", "Use your desktop's window decorations", self.settings.system_titlebar, true);
        if system != self.settings.system_titlebar {
            self.settings.system_titlebar = system;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Decorations(system));
        }
    }

    fn accent_picker(&mut self, ui: &mut Ui, at: Pos2) {
        let t = self.theme;
        let field = Rect::from_min_size(at - Vec2::new(96.0, 16.0), Vec2::new(96.0, 32.0));
        let mut value = std::mem::take(&mut self.accent_input);
        let f = Field { icon: "", hint: "#RRGGBB", size: 12.5, bg: t.hover };
        let changed = text_field(ui, field, Id::new("accent_hex"), &mut value, f, &t).changed();
        self.accent_input = value;
        if changed {
            if self.accent_input.trim().is_empty() {
                self.settings.custom_accent = None;
            } else if let Some(c) = theme::parse_hex(&self.accent_input) {
                self.settings.custom_accent = Some(theme::to_hex(c));
            }
        }
        for (i, hex) in ACCENTS.iter().rev().enumerate() {
            let c = Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, *hex as u8);
            let center = Pos2::new(field.left() - 24.0 - i as f32 * 30.0, at.y);
            let r = Rect::from_center_size(center, Vec2::splat(28.0));
            let name = theme::to_hex(c);
            let resp = hit(ui, r, ("accent", hex), &name);
            let on = self.settings.custom_accent.as_deref() == Some(name.as_str());
            if on {
                ui.painter().circle_stroke(center, 12.5, Stroke::new(2.0_f32, t.text));
            }
            ui.painter().circle_filled(center, if on { 8.5 } else { 9.5 + hover_t(ui, &resp) }, c);
            if resp.clicked() {
                // Picking the active one again returns to the theme's own accent.
                self.settings.custom_accent = (!on).then(|| name.clone());
                self.accent_input = self.settings.custom_accent.clone().unwrap_or_default();
            }
        }
    }

    /// A miniature of the app in the preset's colours; returns whether it was clicked.
    fn theme_tile(&self, ui: &Ui, r: Rect, preset: &Theme) -> bool {
        let t = self.theme;
        let resp = hit(ui, r, ("theme", preset.id), preset.name);
        let on = self.settings.theme == preset.id;
        let p = ui.painter();
        let shot = Rect::from_min_max(r.min, Pos2::new(r.right(), r.bottom() - 26.0));
        p.rect_filled(shot, rounding(8.0), preset.base);
        let content = Rect::from_min_max(shot.min + Vec2::new(shot.width() * 0.28, 9.0), shot.max - Vec2::new(8.0, 19.0));
        p.rect_filled(content, rounding(4.0), preset.surface);
        for i in 0..3 {
            let y = shot.top() + 14.0 + i as f32 * 11.0;
            let bar = Rect::from_min_size(Pos2::new(shot.left() + 9.0, y), Vec2::new(shot.width() * 0.28 - 18.0, 4.0));
            p.rect_filled(bar, rounding(2.0), if i == 0 { preset.text } else { preset.faint });
        }
        let cell = (content.width() - 20.0) / 3.0;
        for i in 0..3 {
            let min = content.min + Vec2::new(5.0 + i as f32 * (cell + 5.0), 6.0);
            let size = Vec2::new(cell, content.height() - 12.0);
            p.rect_filled(Rect::from_min_size(min, size), rounding(3.0), if i == 0 { preset.accent } else { preset.hover });
        }
        let y = shot.bottom() - 9.5;
        p.hline(shot.left() + 24.0..=shot.right() - 24.0, y, Stroke::new(3.0_f32, preset.line));
        p.hline(shot.left() + 24.0..=shot.center().x, y, Stroke::new(3.0_f32, preset.accent));
        let edge = if on { Stroke::new(2.0_f32, t.accent) } else { Stroke::new(1.0_f32, mix(t.line, t.sub, hover_t(ui, &resp))) };
        p.rect_stroke(shot, rounding(8.0), edge, StrokeKind::Outside);
        let c = if on { t.text } else { t.sub };
        line(preset.name, 12.5, if on { Semi } else { Medium }, c).center(p, Pos2::new(r.center().x, r.bottom() - 10.0));
        resp.clicked()
    }

    fn playback(&mut self, ui: &mut Ui, g: &Group) {
        let t = self.theme;
        g.title(ui, "Playback");
        let quality = match self.player.quality_short() {
            q if q.is_empty() => "Shown while a song is playing".to_string(),
            q => q,
        };
        let at = g.row(ui, "Streaming quality", "Set to lossless; Spotify picks the best version of each song", 180.0, (true, false));
        let c = if self.player.is_lossless() { t.accent } else { t.sub };
        line(&quality, 13.0, Semi, c).right(ui.painter(), at);

        let at = g.row(ui, "Output device", "Where the audio engine sends sound", 330.0, (false, false));
        self.device_picker(ui, at);

        let at = g.row(ui, "Exclusive output", "Bypass the system mixer; other apps go silent on this device", 60.0, (false, false));
        if toggle(ui, at, self.settings.exclusive_audio, "Exclusive output", &t) {
            self.settings.exclusive_audio = !self.settings.exclusive_audio;
        }

        let at = g.row(ui, "Volume normalization", "Even out loudness between songs", 340.0, (false, false));
        let names = NORMALIZATION.map(|n| n.1);
        let selected = NORMALIZATION.iter().position(|n| n.0 == self.settings.normalization).unwrap_or(0);
        if let Some(i) = segmented(ui, at, &names, selected, "normalization", &t) {
            self.settings.normalization = NORMALIZATION[i].0.into();
        }

        let at = g.row(ui, "Device name", "How this computer appears in Spotify Connect", 220.0, (false, false));
        let field = Rect::from_min_size(at - Vec2::new(200.0, 17.0), Vec2::new(200.0, 34.0));
        let mut name = self.settings.device_name.clone();
        let f = Field { icon: "", hint: "Spotifast", size: 13.0, bg: t.hover };
        if text_field(ui, field, Id::new("device_name"), &mut name, f, &t).changed() {
            self.settings.device_name = name.chars().filter(|c| !c.is_control()).take(40).collect();
        }

        let engine = match &self.build {
            Some((v, days)) if *days > 0 => format!("Soloist {v}, needs an update in {days} days"),
            Some((v, _)) => format!("Soloist {v} has expired; install a new build (see README)"),
            None => "Soloist is not installed (see README)".into(),
        };
        let s = &self.settings;
        let a = &self.applied;
        let stale = (&s.audio_device, s.exclusive_audio, &s.normalization, &s.device_name)
            != (&a.audio_device, a.exclusive_audio, &a.normalization, &a.device_name);
        let detail = if stale { "Restart to apply your changes; playback resumes where it was" } else { engine.as_str() };
        let at = g.row(ui, "Audio engine", detail, 130.0, (false, true));
        if button(ui, at, if stale { "Apply" } else { "Restart" }, stale, &t).clicked() {
            if self.settings.device_name.trim().is_empty() {
                self.settings.device_name = "Spotifast".into();
            }
            self.applied = self.settings.clone();
            self.send(Command::RestartEngine(Box::new(self.settings.clone())));
        }
    }

    fn device_picker(&mut self, ui: &mut Ui, at: Pos2) {
        let t = self.theme;
        let mut options = vec![(None, "System default".to_string())];
        options.extend(self.devices.iter().map(|d| (Some(d.id.clone()), d.name.clone())));
        let current = &self.settings.audio_device;
        let label = options.iter().find(|o| &o.0 == current).map_or("Disconnected device", |o| o.1.as_str());
        let r = Rect::from_min_size(at - Vec2::new(310.0, 17.0), Vec2::new(310.0, 34.0));
        let resp = hit(ui, r, "device", "Output device");
        ui.painter().rect_filled(r, rounding(9.0), mix(t.hover, t.text, 0.06 * hover_t(ui, &resp)));
        line(label, 13.0, Medium, t.text).max(r.width() - 48.0).left(ui.painter(), Pos2::new(r.left() + 14.0, r.center().y));
        glyph(ui.painter(), Pos2::new(r.right() - 18.0, r.center().y), icon::CARET_DOWN, 13.0, t.sub, false);
        let opened = resp.clicked();
        if opened {
            self.device_menu = !self.device_menu;
            self.send(Command::LoadDevices);
        }
        if !self.device_menu {
            return;
        }
        let h = options.len() as f32 * 36.0 + 12.0;
        let menu = Rect::from_min_size(Pos2::new(r.left(), r.bottom() + 6.0), Vec2::new(r.width(), h));
        let mut picked = None;
        egui::Area::new(Id::new("device_menu")).order(egui::Order::Foreground).fixed_pos(menu.min).show(ui.ctx(), |ui| {
            ui.allocate_exact_size(menu.size(), Sense::click());
            let p = ui.painter().clone();
            shadow(&p, menu, 10.0, 28, 110);
            p.rect_filled(menu, rounding(10.0), t.raised);
            p.rect_stroke(menu, rounding(10.0), Stroke::new(1.0_f32, t.line), StrokeKind::Inside);
            for (i, (id, name)) in options.iter().enumerate() {
                let row = Rect::from_min_size(menu.min + Vec2::new(6.0, 6.0 + i as f32 * 36.0), Vec2::new(menu.width() - 12.0, 36.0));
                let resp = hit(ui, row, ("device", i), name);
                if resp.hovered() {
                    p.rect_filled(row, rounding(6.0), t.hover);
                }
                line(name, 13.0, Medium, t.text).max(row.width() - 48.0).left(&p, Pos2::new(row.left() + 12.0, row.center().y));
                if id == &self.settings.audio_device {
                    glyph(&p, Pos2::new(row.right() - 16.0, row.center().y), icon::CHECK, 15.0, t.accent, false);
                }
                if resp.clicked() {
                    picked = Some(id.clone());
                }
            }
        });
        let outside = ui.input(|i| {
            i.pointer.any_pressed() && !i.pointer.interact_pos().is_some_and(|p| menu.contains(p) || r.contains(p))
        });
        if let Some(id) = picked {
            self.settings.audio_device = id;
            self.device_menu = false;
        } else if outside {
            self.device_menu = false;
        }
    }

    fn own_player(&mut self, ui: &mut Ui, g: &Group) {
        let t = self.theme;
        g.title(ui, "Playback");
        let state = webplayer::state();
        let detail = match &state {
            State::Off => "Starts with the first song",
            State::Loading => "Starting…",
            State::SignedOut => "Sign in once to hear music here",
            State::Ready if webplayer::playing() => "Playing",
            State::Ready => "Ready",
            State::Failed(why) => why,
        };
        let at = g.row(ui, "Music on this phone", detail, 130.0, (true, true));
        let out = state == State::SignedOut;
        if button(ui, at, if out { "Sign in" } else { "Restart" }, out, &t).clicked() {
            if out {
                webplayer::show("");
            } else {
                webplayer::restart();
            }
        }
    }

    fn updates(&mut self, ui: &mut Ui, g: &Group) {
        let t = self.theme;
        g.title(ui, "Updates");
        let new = self.release.clone().filter(|r| r.is_newer());
        let detail = match &new {
            Some(r) => format!("Version {} is out", r.version),
            None => format!("You have version {}", env!("CARGO_PKG_VERSION")),
        };
        let at = g.row(ui, "Spotifast", &detail, 130.0, (true, true));
        match new {
            Some(release) => {
                if button(ui, at, "Update", true, &t).clicked() && !crate::update::install(&release, ui.ctx()) {
                    self.show_dialog(super::sheets::Dialog::Updates);
                }
            }
            None => {
                if button(ui, at, "Check now", false, &t).clicked() {
                    self.send(Command::CheckUpdate { asked: true });
                }
            }
        }
    }

    fn account(&mut self, ui: &mut Ui, g: &Group) {
        let t = self.theme;
        g.title(ui, "Account and library");
        let l = self.library.clone();
        let (name, detail) = match (l.username.is_empty(), &self.session_error) {
            (_, Some(e)) => ("Library unavailable".to_string(), e.clone()),
            (true, _) => ("Connecting…".into(), "Loading your library".into()),
            _ => (l.display_name.clone(), {
                let liked = self.liked_uri.as_ref().and_then(|u| self.pages.get(u)).map_or(0, |p| p.tracks.len());
                format!("{} playlists, {liked} liked songs", l.playlists.len())
            }),
        };
        let at = g.row(ui, &name, &detail, 130.0, (true, false));
        if button(ui, at, "Refresh", false, &t).clicked() {
            self.send(Command::ReloadLibrary);
            self.toast("Refreshing your library…", false);
        }
        let at = g.row(ui, "Sign in again", "Use this if the library stays unavailable", 130.0, (false, true));
        if button(ui, at, "Sign in", false, &t).clicked() {
            self.send(Command::Login);
        }
    }
}
