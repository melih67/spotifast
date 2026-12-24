use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Pos2, Rect, RichText,
    ScrollArea, Sense, Shape, Stroke, StrokeKind, Vec2,
};

use crate::engine::{self, EngineHandle};
use crate::model::{
    Command, Event, PlaylistData, PlaylistSummary, PlayerSnapshot, QueueEntry, Settings, TrackItem,
};
use crate::theme::{self, Theme};

fn cr(n: u8) -> CornerRadius {
    CornerRadius::same(n)
}

/// Remove HTML markup, decode common entities, strip emoji/variation selectors that the
/// built-in fonts cannot render, and collapse whitespace.
fn clean_text(s: &str) -> String {
    let mut no_tags = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        if ch == '<' {
            in_tag = true;
            continue;
        }
        if ch == '>' && in_tag {
            in_tag = false;
            continue;
        }
        if !in_tag {
            no_tags.push(ch);
        }
    }
    let decoded = no_tags
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    let mut out = String::new();
    let mut last_space = false;
    for ch in decoded.chars() {
        let cp = ch as u32;
        let drop = (0x1F000..=0x1FAFF).contains(&cp)
            || (0x2600..=0x27BF).contains(&cp)
            || (0xFE00..=0xFE0F).contains(&cp)
            || (0x1F1E6..=0x1F1FF).contains(&cp)
            || cp == 0x200D
            || cp == 0x20E3
            || cp == 0x2B50
            || cp == 0x2B06
            || cp == 0x2B07
            || cp == 0x2B05
            || cp == 0x2B06;
        if drop {
            continue;
        }
        if ch.is_whitespace() {
            if !last_space && !out.is_empty() {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    out.trim().to_string()
}

fn truncate(s: &str, max_chars: usize) -> String {
    let cleaned = clean_text(s);
    if cleaned.is_empty() {
        return "Untitled".to_string();
    }
    if cleaned.chars().count() <= max_chars {
        cleaned
    } else if max_chars <= 1 {
        "…".to_string()
    } else {
        let mut out: String = cleaned.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    }
}

fn fmt_time(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn fmt_total(ms: u64) -> String {
    let mins = ms / 60000;
    let hours = mins / 60;
    if hours > 0 {
        format!("{hours} hr {} min", mins % 60)
    } else {
        format!("{mins} min")
    }
}

fn draw_play(p: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let h = size * 0.5;
    let pts = vec![
        Pos2::new(c.x - h * 0.62, c.y - h),
        Pos2::new(c.x + h * 0.92, c.y),
        Pos2::new(c.x - h * 0.62, c.y + h),
    ];
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn draw_pause(p: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let h = size * 0.5;
    let w = size * 0.22;
    let gap = size * 0.16;
    p.rect_filled(
        Rect::from_min_max(Pos2::new(c.x - gap - w, c.y - h), Pos2::new(c.x - gap, c.y + h)),
        cr(2),
        color,
    );
    p.rect_filled(
        Rect::from_min_max(Pos2::new(c.x + gap, c.y - h), Pos2::new(c.x + gap + w, c.y + h)),
        cr(2),
        color,
    );
}

fn draw_prev(p: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let h = size * 0.5;
    let pts = vec![
        Pos2::new(c.x + h * 0.55, c.y - h),
        Pos2::new(c.x - h * 0.75, c.y),
        Pos2::new(c.x + h * 0.55, c.y + h),
    ];
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    let x = c.x + h * 0.75;
    p.rect_filled(
        Rect::from_min_max(Pos2::new(x, c.y - h), Pos2::new(x + h * 0.22, c.y + h)),
        cr(1),
        color,
    );
}

fn draw_next(p: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let h = size * 0.5;
    let pts = vec![
        Pos2::new(c.x - h * 0.55, c.y - h),
        Pos2::new(c.x + h * 0.75, c.y),
        Pos2::new(c.x - h * 0.55, c.y + h),
    ];
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    let x = c.x - h * 0.97;
    p.rect_filled(
        Rect::from_min_max(Pos2::new(x, c.y - h), Pos2::new(x + h * 0.22, c.y + h)),
        cr(1),
        color,
    );
}

fn draw_home_icon(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let h = s * 0.5;
    let roof = vec![
        Pos2::new(c.x, c.y - h * 0.95),
        Pos2::new(c.x + h, c.y - h * 0.05),
        Pos2::new(c.x - h, c.y - h * 0.05),
    ];
    p.add(Shape::convex_polygon(roof, color, Stroke::NONE));
    p.rect_filled(
        Rect::from_min_max(Pos2::new(c.x - h * 0.68, c.y - h * 0.05), Pos2::new(c.x + h * 0.68, c.y + h * 0.88)),
        cr(1),
        color,
    );
    let door = theme_rect(c, h * 0.2, h * 0.44);
    p.rect_filled(door, cr(1), Color32::from_black_alpha(110));
}

fn theme_rect(c: Pos2, half_w: f32, h: f32) -> Rect {
    Rect::from_min_max(Pos2::new(c.x - half_w, c.y + h * 0.88 - h), Pos2::new(c.x + half_w, c.y + h * 0.88))
}

fn draw_search_icon(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let r = s * 0.30;
    let center = Pos2::new(c.x - s * 0.07, c.y - s * 0.07);
    p.circle_stroke(center, r, Stroke::new(1.9, color));
    let start = Pos2::new(center.x + r * 0.72, center.y + r * 0.72);
    let end = Pos2::new(c.x + s * 0.42, c.y + s * 0.42);
    p.line_segment([start, end], Stroke::new(2.1, color));
}

fn draw_queue_icon(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    for i in 0..3 {
        let y = c.y - s * 0.28 + i as f32 * s * 0.28;
        let x1 = c.x - s * 0.42;
        let x2 = c.x + s * 0.42 - if i == 2 { s * 0.25 } else { 0.0 };
        p.line_segment([Pos2::new(x1, y), Pos2::new(x2, y)], Stroke::new(2.0, color));
    }
    draw_play(p, Pos2::new(c.x + s * 0.32, c.y + s * 0.0), s * 0.42, color);
}

fn draw_volume_icon(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let h = s * 0.5;
    let pts = vec![
        Pos2::new(c.x - h * 0.9, c.y - h * 0.30),
        Pos2::new(c.x - h * 0.45, c.y - h * 0.30),
        Pos2::new(c.x + h * 0.05, c.y - h * 0.80),
        Pos2::new(c.x + h * 0.05, c.y + h * 0.80),
        Pos2::new(c.x - h * 0.45, c.y + h * 0.30),
        Pos2::new(c.x - h * 0.9, c.y + h * 0.30),
    ];
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    p.circle_stroke(Pos2::new(c.x + h * 0.25, c.y), h * 0.55, Stroke::new(1.7, color));
    p.circle_stroke(Pos2::new(c.x + h * 0.25, c.y), h * 0.95, Stroke::new(1.7, color));
}

fn draw_gear_icon(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let outer = s * 0.42;
    let inner = s * 0.17;
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let p1 = Pos2::new(c.x + a.cos() * outer * 0.78, c.y + a.sin() * outer * 0.78);
        let p2 = Pos2::new(c.x + a.cos() * outer * 1.18, c.y + a.sin() * outer * 1.18);
        p.line_segment([p1, p2], Stroke::new(3.0, color));
    }
    p.circle_filled(c, outer, color);
    p.circle_filled(c, inner, Color32::from_black_alpha(230));
}

fn draw_heart(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let r = s * 0.30;
    p.circle_filled(Pos2::new(c.x - r * 0.62, c.y - r * 0.25), r, color);
    p.circle_filled(Pos2::new(c.x + r * 0.62, c.y - r * 0.25), r, color);
    let pts = vec![
        Pos2::new(c.x - r * 1.42, c.y + r * 0.05),
        Pos2::new(c.x + r * 1.42, c.y + r * 0.05),
        Pos2::new(c.x, c.y + r * 1.75),
    ];
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn draw_back_arrow(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let w = s * 0.42;
    let h = s * 0.36;
    let stroke = Stroke::new(2.0, color);
    p.line_segment([Pos2::new(c.x + w, c.y), Pos2::new(c.x - w, c.y)], stroke);
    p.line_segment([Pos2::new(c.x - w + h * 0.72, c.y - h * 0.72), Pos2::new(c.x - w, c.y)], stroke);
    p.line_segment([Pos2::new(c.x - w, c.y), Pos2::new(c.x - w + h * 0.72, c.y + h * 0.72)], stroke);
}

fn draw_shuffle_icon(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let w = s * 0.48;
    let h = s * 0.34;
    let stroke = Stroke::new(2.0, color);
    // two crossing paths
    let l1 = [Pos2::new(c.x - w, c.y + h * 0.7), Pos2::new(c.x + w - 5.0, c.y - h * 0.7)];
    let l2 = [Pos2::new(c.x - w, c.y - h * 0.7), Pos2::new(c.x + w - 5.0, c.y + h * 0.7)];
    p.line_segment(l1, stroke);
    p.line_segment(l2, stroke);
    for end_y in [c.y - h * 0.7, c.y + h * 0.7] {
        let tip = Pos2::new(c.x + w, end_y);
        p.line_segment([tip, Pos2::new(tip.x - 7.0, end_y - 5.5)], stroke);
        p.line_segment([tip, Pos2::new(tip.x - 7.0, end_y + 5.5)], stroke);
    }
}

fn draw_repeat_icon(p: &egui::Painter, c: Pos2, s: f32, color: Color32, one: bool) {
    let w = s * 0.46;
    let h = s * 0.34;
    let stroke = Stroke::new(2.0, color);
    // top edge with arrow on the right
    p.line_segment([Pos2::new(c.x - w, c.y - h), Pos2::new(c.x + w - 2.0, c.y - h)], stroke);
    p.line_segment([Pos2::new(c.x + w - 8.0, c.y - h - 5.0), Pos2::new(c.x + w, c.y - h)], stroke);
    p.line_segment([Pos2::new(c.x + w, c.y - h), Pos2::new(c.x + w - 8.0, c.y - h + 5.0)], stroke);
    // right connector
    p.line_segment([Pos2::new(c.x + w, c.y - h + 1.0), Pos2::new(c.x + w, c.y + h * 0.2)], stroke);
    // bottom edge with arrow on the left
    p.line_segment([Pos2::new(c.x - w + 2.0, c.y + h), Pos2::new(c.x + w, c.y + h)], stroke);
    p.line_segment([Pos2::new(c.x - w + 8.0, c.y + h - 5.0), Pos2::new(c.x - w, c.y + h)], stroke);
    p.line_segment([Pos2::new(c.x - w, c.y + h), Pos2::new(c.x - w + 8.0, c.y + h + 5.0)], stroke);
    // left connector
    p.line_segment([Pos2::new(c.x - w, c.y - h * 0.2), Pos2::new(c.x - w, c.y + h - 1.0)], stroke);
    if one {
        p.text(c, Align2::CENTER_CENTER, "1", FontId::proportional(s * 0.42), color);
    }
}

fn draw_close_icon(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let h = s * 0.34;
    let stroke = Stroke::new(1.8, color);
    p.line_segment([Pos2::new(c.x - h, c.y - h), Pos2::new(c.x + h, c.y + h)], stroke);
    p.line_segment([Pos2::new(c.x - h, c.y + h), Pos2::new(c.x + h, c.y - h)], stroke);
}

fn paint_cover(ui: &egui::Ui, rect: Rect, url: Option<&str>, theme: &Theme, radius: u8, liked: bool) {
    let p = ui.painter();
    if liked {
        p.rect_filled(rect, cr(radius), theme.accent);
        draw_heart(p, rect.center(), rect.height() * 0.34, theme.accent_text);
        return;
    }
    if let Some(url) = url {
        if !url.is_empty() {
            egui::Image::new(url)
                .fit_to_exact_size(rect.size())
                .paint_at(ui, rect);
            return;
        }
    }
    p.rect_filled(rect, cr(radius), theme.card);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        "♪",
        FontId::proportional((rect.height() * 0.38).max(12.0)),
        theme.muted,
    );
}

#[derive(Clone, PartialEq)]
enum View {
    Home,
    Search,
    Liked,
    Playlist(String),
    Settings,
}

pub struct App {
    settings: Settings,
    theme: Theme,
    engine: EngineHandle,
    events: Receiver<Event>,
    player: PlayerSnapshot,
    playlists: Vec<PlaylistSummary>,
    username: String,
    view: View,
    history: Vec<View>,
    playlist_cache: HashMap<String, PlaylistData>,
    liked_uri: Option<String>,
    liked_loading: bool,
    loading_playlist: Option<String>,
    search_query: String,
    search_results: Option<Vec<TrackItem>>,
    searching: bool,
    queue: Vec<QueueEntry>,
    show_queue: bool,
    toast: Option<(String, bool, Instant)>,
    theme_hex_input: String,
    applied_scale: f32,
    started_at: Instant,
    seek_preview: Option<u64>,
    search_focus_requested: bool,
    settings_volume: u8,
    settings_volume_norm: String,
    settings_device_name: String,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        let ctx = cc.egui_ctx.clone();
        let (engine, events) = engine::spawn(settings.clone(), move || ctx.request_repaint());
        let theme = theme::resolve(&settings);
        let hex = settings
            .custom_accent
            .clone()
            .unwrap_or_else(|| theme::to_hex(theme.accent));
        let scale = settings.ui_scale.clamp(0.8, 1.3);
        cc.egui_ctx.set_zoom_factor(scale);
        let mut app = Self {
            settings_volume: settings.volume,
            settings_volume_norm: settings.normalization.clone(),
            settings_device_name: settings.device_name.clone(),
            settings,
            theme,
            engine,
            events,
            player: PlayerSnapshot::default(),
            playlists: Vec::new(),
            username: String::new(),
            view: View::Home,
            history: Vec::new(),
            playlist_cache: HashMap::new(),
            liked_uri: None,
            liked_loading: false,
            loading_playlist: None,
            search_query: String::new(),
            search_results: None,
            searching: false,
            queue: Vec::new(),
            show_queue: false,
            toast: None,
            theme_hex_input: hex,
            applied_scale: scale,
            started_at: Instant::now(),
            seek_preview: None,
            search_focus_requested: false,
        };
        app.apply_style(&cc.egui_ctx);
        app
    }

    fn apply_style(&self, ctx: &egui::Context) {
        let t = &self.theme;
        let mut visuals = if t.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        visuals.panel_fill = t.bg;
        visuals.window_fill = t.panel;
        visuals.window_stroke = Stroke::new(1.0, t.divider);
        visuals.extreme_bg_color = t.input;
        visuals.faint_bg_color = t.card;
        visuals.override_text_color = Some(t.text);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.divider);
        visuals.widgets.inactive.bg_fill = t.card;
        visuals.widgets.inactive.weak_bg_fill = t.card;
        visuals.widgets.hovered.bg_fill = t.card_hover;
        visuals.widgets.hovered.weak_bg_fill = t.card_hover;
        visuals.widgets.active.bg_fill = t.card_hover;
        visuals.widgets.active.weak_bg_fill = t.card_hover;
        visuals.selection.bg_fill = t.accent.gamma_multiply(0.35);
        visuals.selection.stroke = Stroke::new(1.0, t.accent);
        visuals.popup_shadow = egui::epaint::Shadow::NONE;
        visuals.window_shadow = egui::epaint::Shadow::NONE;
        ctx.set_visuals(visuals);
        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(10.0, 5.0);
        style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        style.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
        style.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(13.0));
        ctx.set_style(style);
    }

    fn send(&self, cmd: Command) {
        self.engine.send(cmd);
    }

    fn save_settings(&mut self) {
        self.settings.save();
    }

    fn set_toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some((text.into(), error, Instant::now()));
    }

    fn handle_event(&mut self, ev: Event) {
        match ev {
            Event::Player(p) => self.player = p,
            Event::Queue(q) => self.queue = q,
            Event::Library { playlists, username } => {
                self.playlists = playlists;
                self.username = username;
            }
            Event::Playlist(p) => {
                if p.is_liked {
                    self.liked_uri = Some(p.uri.clone());
                    self.liked_loading = false;
                }
                if self.loading_playlist.as_deref() == Some(p.uri.as_str()) {
                    self.loading_playlist = None;
                }
                self.playlist_cache.insert(p.uri.clone(), p);
            }
            Event::SearchResults { query, tracks } => {
                if query == self.search_query.trim() {
                    self.search_results = Some(tracks);
                    self.searching = false;
                }
            }
            Event::Toast { text, error } => self.set_toast(text, error),
        }
    }

    fn open_view(&mut self, view: View) {
        if view == self.view {
            self.ensure_view_loaded();
            return;
        }
        self.history.push(self.view.clone());
        if self.history.len() > 40 {
            self.history.remove(0);
        }
        self.view = view;
        self.ensure_view_loaded();
    }

    fn go_back(&mut self) {
        if let Some(prev) = self.history.pop() {
            self.view = prev;
            self.ensure_view_loaded();
        }
    }

    fn ensure_view_loaded(&mut self) {
        match self.view.clone() {
            View::Liked => {
                if self.liked_uri.is_none() && !self.liked_loading {
                    self.liked_loading = true;
                    self.send(Command::LoadPlaylist { uri: "liked".into(), liked: true });
                }
            }
            View::Playlist(uri) => {
                if !self.playlist_cache.contains_key(&uri) && self.loading_playlist.as_deref() != Some(uri.as_str()) {
                    self.loading_playlist = Some(uri.clone());
                    self.send(Command::LoadPlaylist { uri, liked: false });
                }
            }
            View::Search => {
                self.search_focus_requested = true;
            }
            _ => {}
        }
    }

    fn liked_data(&self) -> Option<&PlaylistData> {
        self.liked_uri.as_ref().and_then(|u| self.playlist_cache.get(u))
    }

    fn page_title(&self) -> String {
        match &self.view {
            View::Home => "Home".into(),
            View::Search => "Search".into(),
            View::Liked => "Liked Songs".into(),
            View::Playlist(uri) => self
                .playlist_cache
                .get(uri)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "Playlist".into()),
            View::Settings => "Settings".into(),
        }
    }

    fn submit_search(&mut self) {
        let q = self.search_query.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.searching = true;
        self.search_results = None;
        self.send(Command::Search(q));
    }

    fn toggle_play(&mut self) {
        if self.player.is_playing() {
            self.send(Command::Pause);
        } else {
            self.send(Command::Resume);
        }
    }

    fn open_playlist_uri(&mut self, uri: &str) {
        if self.liked_uri.as_deref() == Some(uri) {
            self.open_view(View::Liked);
        } else {
            self.open_view(View::Playlist(uri.to_string()));
        }
    }

    fn paint_icon_button(
        ui: &egui::Ui,
        rect: Rect,
        id: impl std::hash::Hash,
        theme: &Theme,
        draw: impl FnOnce(&egui::Painter, Pos2, f32, Color32),
        color: Color32,
        hover_bg: Option<Color32>,
    ) -> egui::Response {
        let resp = ui.interact(rect, ui.id().with(id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let p = ui.painter();
        if let Some(bg) = hover_bg {
            if resp.hovered() {
                p.circle_filled(rect.center(), rect.width().min(rect.height()) * 0.5, bg);
            }
        }
        draw(p, rect.center(), rect.width().min(rect.height()) * 0.62, color);
        let _ = theme;
        resp
    }

    fn update(&mut self, ctx: &egui::Context) {
        self.apply_style(ctx);
        while let Ok(ev) = self.events.try_recv() {
            self.handle_event(ev);
        }
        if let Some((_, _, t)) = &self.toast {
            if t.elapsed() > Duration::from_secs(5) {
                self.toast = None;
            }
        }
        let scale = self.settings.ui_scale.clamp(0.8, 1.3);
        if (scale - self.applied_scale).abs() > 0.001 {
            ctx.set_zoom_factor(scale);
            self.applied_scale = scale;
        }

        // Keyboard: space toggles playback when no text field is focused.
        if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            self.toggle_play();
        }

        egui::TopBottomPanel::top("topbar")
            .exact_height(54.0)
            .show(ctx, |ui| self.top_bar(ui));
        egui::TopBottomPanel::bottom("playerbar")
            .exact_height(98.0)
            .show(ctx, |ui| self.player_bar(ui));
        if self.show_queue {
            egui::SidePanel::right("queue_panel")
                .exact_width(300.0)
                .resizable(false)
                .show(ctx, |ui| self.queue_panel(ui));
        }
        egui::SidePanel::left("sidebar")
            .exact_width(256.0)
            .resizable(false)
            .show(ctx, |ui| self.sidebar(ui));
        egui::CentralPanel::default().show(ctx, |ui| {
            if !self.player.logged_in && self.started_at.elapsed() > Duration::from_millis(1500) {
                self.welcome_view(ui);
            } else {
                match self.view.clone() {
                    View::Home => self.home_view(ui),
                    View::Search => self.search_view(ui),
                    View::Liked => self.liked_view(ui),
                    View::Playlist(uri) => self.playlist_view(ui, &uri),
                    View::Settings => self.settings_view(ui),
                }
            }
        });

        // Toast overlay
        if let Some((text, error, _)) = self.toast.clone() {
            let screen = ctx.screen_rect();
            egui::Area::new(egui::Id::new("spotifast_toast"))
                .order(egui::Order::Foreground)
                .fixed_pos(Pos2::new(screen.center().x - 280.0, screen.top() + 64.0))
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(560.0, 40.0), Sense::hover());
                    let p = ui.painter();
                    let bg = if error { self.theme.danger } else { self.theme.accent };
                    let fg = if error { Color32::WHITE } else { self.theme.accent_text };
                    p.rect_filled(rect, cr(10), bg);
                    p.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        truncate(&text, 86),
                        FontId::proportional(14.0),
                        fg,
                    );
                });
        }

        let repaint = if self.player.is_playing() || self.searching { 50 } else { 250 };
        ctx.request_repaint_after(Duration::from_millis(repaint));
    }

    // ───────────────────────── Top bar ─────────────────────────

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0, self.theme.bg);
        p.line_segment(
            [Pos2::new(rect.left(), rect.bottom() - 0.5), Pos2::new(rect.right(), rect.bottom() - 0.5)],
            Stroke::new(1.0, self.theme.divider),
        );

        let back_rect = Rect::from_center_size(Pos2::new(rect.left() + 32.0, rect.center().y), Vec2::splat(34.0));
        let enabled = !self.history.is_empty();
        let resp = ui.interact(back_rect, ui.id().with("nav_back"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if resp.hovered() && enabled {
            p.circle_filled(back_rect.center(), 17.0, self.theme.card);
        }
        let color = if enabled { self.theme.text } else { self.theme.muted.gamma_multiply(0.5) };
        draw_back_arrow(&p, back_rect.center(), 18.0, color);
        if resp.clicked() && enabled {
            self.go_back();
        }

        let title = self.page_title();
        p.text(
            Pos2::new(rect.left() + 62.0, rect.center().y),
            Align2::LEFT_CENTER,
            truncate(&title, 60),
            FontId::proportional(16.0),
            self.theme.muted,
        );

        // Settings button
        let gear_rect = Rect::from_center_size(Pos2::new(rect.right() - 34.0, rect.center().y), Vec2::splat(36.0));
        let gear = Self::paint_icon_button(
            ui,
            gear_rect,
            "top_gear",
            &self.theme,
            draw_gear_icon,
            if matches!(self.view, View::Settings) { self.theme.accent } else { self.theme.muted },
            Some(self.theme.card),
        );
        if gear.on_hover_text("Settings").clicked() {
            self.open_view(View::Settings);
        }

        // Quality / connection pills on the right
        let mut right = rect.right() - 62.0;
        if self.player.logged_in && self.settings.show_quality {
            let label = self.player.quality_short();
            if !label.is_empty() {
                let w = 84.0 + (label.len() as f32 * 2.0);
                let pill = Rect::from_center_size(Pos2::new(right - w * 0.5, rect.center().y), Vec2::new(w, 26.0));
                p.rect_filled(pill, cr(13), self.theme.accent.gamma_multiply(0.16));
                p.rect_stroke(pill, cr(13), Stroke::new(1.0, self.theme.accent.gamma_multiply(0.55)), StrokeKind::Inside);
                p.text(pill.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.0), self.theme.accent);
                right -= w + 10.0;
            }
        }
        if self.player.logged_in && !self.player.is_active {
            let label = "Not active";
            let pill = Rect::from_center_size(Pos2::new(right - 45.0, rect.center().y), Vec2::new(86.0, 26.0));
            p.rect_filled(pill, cr(13), self.theme.card);
            p.text(pill.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.0), self.theme.muted);
            let resp = ui.interact(pill, ui.id().with("activate_pill"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.on_hover_text("Make Spotifast the active Spotify Connect device").clicked() {
                self.send(Command::Activate);
            }
        }
    }

    // ───────────────────────── Sidebar ─────────────────────────

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0, self.theme.sidebar);
        let t = self.theme;

        ui.add_space(14.0);
        // Brand
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            ui.painter().rect_filled(r, cr(9), t.accent);
            draw_play(ui.painter(), r.center() + Vec2::new(1.0, 0.0), 13.0, t.accent_text);
            ui.add_space(2.0);
            ui.label(RichText::new("Spotifast").size(21.0).color(t.text));
        });
        ui.add_space(12.0);

        let mut action: Option<View> = None;
        // Nav items
        if self.nav_row(ui, "Home", matches!(self.view, View::Home), |p, c, s, col| draw_home_icon(p, c, s, col)) {
            action = Some(View::Home);
        }
        if self.nav_row(ui, "Search", matches!(self.view, View::Search), |p, c, s, col| draw_search_icon(p, c, s, col)) {
            action = Some(View::Search);
        }
        if let Some(v) = action.take() {
            self.open_view(v);
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(22.0);
            let (hr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width() - 16.0, 1.0), Sense::hover());
            ui.painter().rect_filled(hr, 0, t.divider);
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            ui.label(RichText::new("YOUR LIBRARY").size(11.0).color(t.muted));
        });
        ui.add_space(4.0);

        // Liked songs
        {
            let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 48.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let inner = Rect::from_min_size(row.min + Vec2::new(12.0, 4.0), Vec2::new(row.width() - 24.0, 40.0));
            if resp.hovered() || matches!(self.view, View::Liked) {
                ui.painter().rect_filled(inner, cr(8), t.card);
            }
            let cover = Rect::from_min_size(Pos2::new(inner.left() + 4.0, inner.top()), Vec2::splat(36.0));
            paint_cover(ui, cover, None, &t, 6, true);
            ui.painter().text(
                Pos2::new(cover.right() + 10.0, inner.center().y - 7.0),
                Align2::LEFT_CENTER,
                "Liked Songs",
                FontId::proportional(14.0),
                t.text,
            );
            let sub = self
                .liked_data()
                .map(|d| format!("Playlist • {} songs", d.tracks.len()))
                .unwrap_or_else(|| "Playlist".into());
            ui.painter().text(
                Pos2::new(cover.right() + 10.0, inner.center().y + 9.0),
                Align2::LEFT_CENTER,
                sub,
                FontId::proportional(12.0),
                t.muted,
            );
            if resp.clicked() {
                self.open_view(View::Liked);
            }
        }
        ui.add_space(2.0);

        // Playlists
        let avail_h = (ui.available_height() - 10.0).max(80.0);
        let playlists = self.playlists.clone();
        let current_view = self.view.clone();
        let mut clicked_uri: Option<String> = None;
        ScrollArea::vertical()
            .id_salt("sidebar_playlists")
            .auto_shrink([false, false])
            .max_height(avail_h)
            .show(ui, |ui| {
                for pl in &playlists {
                    let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let inner = Rect::from_min_size(row.min + Vec2::new(12.0, 4.0), Vec2::new(row.width() - 24.0, 44.0));
                    let selected = matches!(&current_view, View::Playlist(u) if u == &pl.uri);
                    if resp.hovered() || selected {
                        ui.painter().rect_filled(inner, cr(8), t.card);
                    }
                    let cover = Rect::from_min_size(Pos2::new(inner.left() + 4.0, inner.top() + 2.0), Vec2::splat(40.0));
                    paint_cover(ui, cover, pl.cover_url.as_deref(), &t, 5, false);
                    let name = if selected { t.accent } else { t.text };
                    ui.painter().text(
                        Pos2::new(cover.right() + 10.0, inner.center().y - 8.0),
                        Align2::LEFT_CENTER,
                        truncate(&pl.name, 23),
                        FontId::proportional(14.0),
                        name,
                    );
                    ui.painter().text(
                        Pos2::new(cover.right() + 10.0, inner.center().y + 9.0),
                        Align2::LEFT_CENTER,
                        format!("Playlist • {} songs", pl.track_count),
                        FontId::proportional(12.0),
                        t.muted,
                    );
                    if resp.clicked() {
                        clicked_uri = Some(pl.uri.clone());
                    }
                }
                if playlists.is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        ui.label(RichText::new("Loading playlists…").size(12.0).color(t.muted));
                    });
                }
                ui.add_space(8.0);
            });
        if let Some(uri) = clicked_uri {
            self.open_view(View::Playlist(uri));
        }
    }

    fn nav_row(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        active: bool,
        draw: impl FnOnce(&egui::Painter, Pos2, f32, Color32),
    ) -> bool {
        let t = self.theme;
        let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let inner = Rect::from_min_size(row.min + Vec2::new(12.0, 2.0), Vec2::new(row.width() - 24.0, 34.0));
        let p = ui.painter();
        if active || resp.hovered() {
            p.rect_filled(inner, cr(8), if active { t.card } else { t.card.gamma_multiply(0.6) });
        }
        let color = if active { t.text } else { t.muted };
        draw(p, Pos2::new(inner.left() + 18.0, inner.center().y), 18.0, if active { t.accent } else { color });
        p.text(
            Pos2::new(inner.left() + 42.0, inner.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(15.0),
            color,
        );
        resp.clicked()
    }

    // ───────────────────────── Player bar ─────────────────────────

    fn player_bar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let p = ui.painter().clone();
        let t = self.theme;
        p.rect_filled(rect, 0, t.panel);
        p.line_segment(
            [Pos2::new(rect.left(), rect.top() + 0.5), Pos2::new(rect.right(), rect.top() + 0.5)],
            Stroke::new(1.0, t.divider),
        );

        // Left: cover + track info
        let cover = Rect::from_min_size(Pos2::new(rect.left() + 18.0, rect.center().y - 28.0), Vec2::splat(56.0));
        if let Some(tr) = &self.player.track {
            paint_cover(ui, cover, tr.cover_url.as_deref(), &t, 7, false);
            p.text(
                Pos2::new(cover.right() + 12.0, cover.center().y - 9.0),
                Align2::LEFT_CENTER,
                truncate(&tr.title, 34),
                FontId::proportional(14.0),
                t.text,
            );
            let sub = if self.settings.show_quality && !self.player.quality_tier.eq("unknown") {
                format!("{}  ·  {}", truncate(&tr.artists, 30), self.player.quality_short())
            } else {
                truncate(&tr.artists, 40)
            };
            p.text(
                Pos2::new(cover.right() + 12.0, cover.center().y + 9.0),
                Align2::LEFT_CENTER,
                sub,
                FontId::proportional(12.0),
                t.muted,
            );
        } else {
            paint_cover(ui, cover, None, &t, 7, false);
            p.text(
                Pos2::new(cover.right() + 12.0, cover.center().y - 9.0),
                Align2::LEFT_CENTER,
                "Nothing playing",
                FontId::proportional(14.0),
                t.text,
            );
            p.text(
                Pos2::new(cover.right() + 12.0, cover.center().y + 9.0),
                Align2::LEFT_CENTER,
                "Pick a song to start listening",
                FontId::proportional(12.0),
                t.muted,
            );
        }

        // Center controls
        let cx = rect.center().x;
        let controls_y = rect.top() + 31.0;
        let accent = t.accent;
        let muted = t.muted;
        let playing = self.player.is_playing();
        let has_track = self.player.track.is_some();

        // Play/pause (drawn first so buttons overlap axis)
        let play_rect = Rect::from_center_size(Pos2::new(cx, controls_y), Vec2::splat(42.0));
        let play_resp = ui.interact(play_rect, ui.id().with("player_play"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let circle = if play_resp.hovered() { accent.gamma_multiply(1.12) } else { accent };
        p.circle_filled(Pos2::new(cx, controls_y), 19.0, circle);
        if playing {
            draw_pause(&p, Pos2::new(cx, controls_y), 15.0, t.accent_text);
        } else {
            draw_play(&p, Pos2::new(cx + 1.5, controls_y), 15.0, t.accent_text);
        }
        if play_resp.clicked() && has_track {
            self.toggle_play();
        }

        let prev_resp = Self::paint_icon_button(ui, Rect::from_center_size(Pos2::new(cx - 78.0, controls_y), Vec2::splat(34.0)), "player_prev", &t, draw_prev, if has_track { t.text } else { muted.gamma_multiply(0.5) }, Some(t.card));
        if prev_resp.on_hover_text("Previous").clicked() && has_track {
            self.send(Command::Prev);
        }
        let next_resp = Self::paint_icon_button(ui, Rect::from_center_size(Pos2::new(cx + 78.0, controls_y), Vec2::splat(34.0)), "player_next", &t, draw_next, if has_track { t.text } else { muted.gamma_multiply(0.5) }, Some(t.card));
        if next_resp.on_hover_text("Next").clicked() && has_track {
            self.send(Command::Next);
        }

        // Shuffle
        let shuffle_on = self.player.shuffle;
        let sh_rect = Rect::from_center_size(Pos2::new(cx - 132.0, controls_y), Vec2::splat(32.0));
        let sh_resp = ui.interact(sh_rect, ui.id().with("player_shuffle"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if sh_resp.hovered() {
            p.circle_filled(sh_rect.center(), 15.0, t.card);
        }
        draw_shuffle_icon(&p, sh_rect.center(), 18.0, if shuffle_on { accent } else { muted });
        if sh_resp.on_hover_text("Shuffle").clicked() {
            self.send(Command::SetShuffle(!shuffle_on));
        }
        if shuffle_on {
            p.circle_filled(Pos2::new(sh_rect.center().x, sh_rect.bottom() + 1.0), 2.2, accent);
        }

        // Repeat
        let repeat_mode = self.player.repeat.clone();
        let rp_rect = Rect::from_center_size(Pos2::new(cx + 132.0, controls_y), Vec2::splat(32.0));
        let rp_resp = ui.interact(rp_rect, ui.id().with("player_repeat"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if rp_resp.hovered() {
            p.circle_filled(rp_rect.center(), 15.0, t.card);
        }
        draw_repeat_icon(&p, rp_rect.center(), 18.0, if repeat_mode == "off" { muted } else { accent }, repeat_mode == "track");
        if repeat_mode != "off" {
            p.circle_filled(Pos2::new(rp_rect.center().x, rp_rect.bottom() + 1.0), 2.2, accent);
        }
        if rp_resp.on_hover_text("Repeat: off -> all -> one").clicked() {
            let next = match repeat_mode.as_str() {
                "off" => "context",
                "context" => "track",
                _ => "off",
            };
            self.send(Command::SetRepeat(next.to_string()));
        }

        // Progress bar
        let dur = self.player.track.as_ref().map(|tr| tr.duration_ms).unwrap_or(0);
        let pos_ms = self.seek_preview.unwrap_or_else(|| self.player.live_position_ms());
        let bar_w = (rect.width() - 700.0).clamp(260.0, 560.0);
        let bar_left = cx - bar_w * 0.5;
        let bar_y = rect.top() + 68.0;
        let track_rect = Rect::from_min_max(Pos2::new(bar_left, bar_y - 7.0), Pos2::new(bar_left + bar_w, bar_y + 7.0));
        let seek_resp = ui.interact(track_rect, ui.id().with("seek_bar"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
        let ratio = if dur > 0 { (pos_ms as f32 / dur as f32).clamp(0.0, 1.0) } else { 0.0 };
        p.rect_filled(Rect::from_min_max(Pos2::new(bar_left, bar_y - 2.0), Pos2::new(bar_left + bar_w, bar_y + 2.0)), cr(2), t.divider);
        if ratio > 0.0 {
            p.rect_filled(Rect::from_min_max(Pos2::new(bar_left, bar_y - 2.0), Pos2::new(bar_left + bar_w * ratio, bar_y + 2.0)), cr(2), if seek_resp.hovered() || seek_resp.dragged() { accent } else { t.text.gamma_multiply(0.85) });
        }
        if seek_resp.hovered() || seek_resp.dragged() {
            p.circle_filled(Pos2::new(bar_left + bar_w * ratio, bar_y), 5.5, t.text);
        }
        if dur > 0 {
            if seek_resp.dragged() || seek_resp.clicked() {
                if let Some(ptr) = seek_resp.interact_pointer_pos() {
                    let r = ((ptr.x - bar_left) / bar_w).clamp(0.0, 1.0);
                    let ms = (r as f64 * dur as f64) as u64;
                    self.seek_preview = Some(ms);
                    if seek_resp.drag_stopped() || seek_resp.clicked() {
                        self.seek_preview = None;
                        self.send(Command::Seek(ms));
                    }
                }
            }
        } else if self.seek_preview.is_some() {
            self.seek_preview = None;
        }
        p.text(Pos2::new(bar_left - 10.0, bar_y), Align2::RIGHT_CENTER, fmt_time(pos_ms), FontId::proportional(11.0), t.muted);
        p.text(Pos2::new(bar_left + bar_w + 10.0, bar_y), Align2::LEFT_CENTER, fmt_time(dur), FontId::proportional(11.0), t.muted);

        // Right: queue + volume
        let right = rect.right() - 18.0;
        let q_rect = Rect::from_center_size(Pos2::new(right - 150.0, controls_y), Vec2::splat(34.0));
        let q_resp = ui.interact(q_rect, ui.id().with("player_queue"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if q_resp.hovered() || self.show_queue {
            p.circle_filled(q_rect.center(), 16.0, t.card);
        }
        draw_queue_icon(&p, q_rect.center(), 17.0, if self.show_queue { accent } else { muted });
        if q_resp.on_hover_text("Queue").clicked() {
            self.show_queue = !self.show_queue;
            if self.show_queue {
                self.send(Command::GetQueue);
            }
        }
        let vol_icon_rect = Rect::from_center_size(Pos2::new(right - 104.0, controls_y), Vec2::splat(28.0));
        let vol_color = if self.player.volume == 0 { muted.gamma_multiply(0.6) } else { muted };
        draw_volume_icon(&p, vol_icon_rect.center(), 19.0, vol_color);
        let vol_left = right - 86.0;
        let vol_w = 86.0;
        let vol_rect = Rect::from_min_max(Pos2::new(vol_left, controls_y - 8.0), Pos2::new(vol_left + vol_w, controls_y + 8.0));
        let vol_resp = ui.interact(vol_rect, ui.id().with("volume_bar"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
        let v_ratio = (self.player.volume as f32 / 100.0).clamp(0.0, 1.0);
        p.rect_filled(Rect::from_min_max(Pos2::new(vol_left, controls_y - 2.0), Pos2::new(vol_left + vol_w, controls_y + 2.0)), cr(2), t.divider);
        if v_ratio > 0.0 {
            p.rect_filled(Rect::from_min_max(Pos2::new(vol_left, controls_y - 2.0), Pos2::new(vol_left + vol_w * v_ratio, controls_y + 2.0)), cr(2), t.text.gamma_multiply(if vol_resp.hovered() || vol_resp.dragged() { 1.0 } else { 0.8 }));
        }
        if vol_resp.hovered() || vol_resp.dragged() {
            p.circle_filled(Pos2::new(vol_left + vol_w * v_ratio, controls_y), 5.0, t.text);
        }
        if vol_resp.dragged() || vol_resp.clicked() {
            if let Some(ptr) = vol_resp.interact_pointer_pos() {
                let v = (((ptr.x - vol_left) / vol_w).clamp(0.0, 1.0) * 100.0).round() as u8;
                if v != self.player.volume {
                    self.player.volume = v;
                    self.send(Command::SetVolume(v));
                }
            }
        }
    }

    // ───────────────────────── Queue panel ─────────────────────────

    fn queue_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.theme;
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.label(RichText::new("Queue").size(20.0).color(t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                let (xr, xresp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                let xresp = xresp.on_hover_cursor(CursorIcon::PointingHand);
                if xresp.hovered() {
                    ui.painter().circle_filled(xr.center(), 13.0, t.card);
                }
                draw_close_icon(ui.painter(), xr.center(), 15.0, t.muted);
                if xresp.clicked() {
                    self.show_queue = false;
                }
            });
        });
        ui.add_space(4.0);
        if let Some(tr) = self.player.track.clone() {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.label(RichText::new("NOW PLAYING").size(11.0).color(t.accent));
            });
            let _ = self.queue_row(ui, &tr.uri, &tr.title, &tr.artists, tr.cover_url.as_deref(), true, 1);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.label(RichText::new("NEXT UP").size(11.0).color(t.muted));
        });
        let upcoming = self.queue.clone();
        let mut play_uri: Option<String> = None;
        if upcoming.is_empty() {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.label(RichText::new("Nothing queued yet.").size(13.0).color(t.muted));
            });
        } else {
            ScrollArea::vertical().id_salt("queue_scroll").auto_shrink([false, false]).show(ui, |ui| {
                for (i, q) in upcoming.iter().enumerate() {
                    if let Some(uri) = self.queue_row(ui, &q.uri, &q.title, &q.artists, q.cover_url.as_deref(), false, i + 10) {
                        play_uri = Some(uri);
                    }
                }
                ui.add_space(12.0);
            });
        }
        if let Some(uri) = play_uri {
            self.send(Command::PlayUri(uri));
        }
    }

    fn queue_row(&self, ui: &mut egui::Ui, uri: &str, title: &str, artists: &str, cover_url: Option<&str>, current: bool, idx: usize) -> Option<String> {
        let t = self.theme;
        let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let inner = Rect::from_min_size(row.min + Vec2::new(12.0, 3.0), Vec2::new(row.width() - 24.0, 52.0));
        if resp.hovered() {
            ui.painter().rect_filled(inner, cr(8), t.card);
        }
        let cover = Rect::from_min_size(Pos2::new(inner.left() + 4.0, inner.top() + 4.0), Vec2::splat(44.0));
        paint_cover(ui, cover, cover_url, &t, 5, false);
        ui.painter().text(
            Pos2::new(cover.right() + 10.0, inner.center().y - 8.0),
            Align2::LEFT_CENTER,
            truncate(title, 24),
            FontId::proportional(13.5),
            if current { t.accent } else { t.text },
        );
        ui.painter().text(
            Pos2::new(cover.right() + 10.0, inner.center().y + 9.0),
            Align2::LEFT_CENTER,
            truncate(artists, 26),
            FontId::proportional(12.0),
            t.muted,
        );
        let _ = idx;
        if resp.clicked() && !current {
            return Some(uri.to_string());
        }
        None
    }

    // ───────────────────────── Home ─────────────────────────

    fn home_view(&mut self, ui: &mut egui::Ui) {
        let t = self.theme;
        let mut open_uri: Option<String> = None;
        ScrollArea::vertical().id_salt("home_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(26.0);
            ui.horizontal(|ui| {
                ui.add_space(28.0);
                let hour = chrono::Local::now().format("%H").to_string().parse::<u32>().unwrap_or(12);
                let greeting = match hour {
                    0..=5 => "Good night",
                    6..=11 => "Good morning",
                    12..=17 => "Good afternoon",
                    _ => "Good evening",
                };
                ui.label(RichText::new(greeting).size(32.0).color(t.text));
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(28.0);
                let quality = self.player.quality_label();
                let subtitle = if self.player.quality_tier == "lossless" {
                    format!("Native desktop client · {quality} · Powered by Spotify Soloist")
                } else {
                    "Native desktop client · Powered by Spotify Soloist".to_string()
                };
                ui.label(RichText::new(subtitle).size(13.5).color(t.muted));
            });
            ui.add_space(22.0);
            ui.horizontal(|ui| {
                ui.add_space(28.0);
                ui.label(RichText::new("Jump back in").size(21.0).color(t.text));
            });
            ui.add_space(10.0);

            let liked = self.liked_data().cloned();
            let playlists = self.playlists.clone();
            let mut cards: Vec<(String, String, String, Option<String>, u32, bool)> = Vec::new();
            cards.push((
                "liked".into(),
                "Liked Songs".into(),
                liked.as_ref()
                    .map(|d| format!("{} songs", d.tracks.len()))
                    .unwrap_or_else(|| "Your favourites".into()),
                None,
                0,
                true,
            ));
            for pl in &playlists {
                cards.push((
                    pl.uri.clone(),
                    pl.name.clone(),
                    pl.description.clone(),
                    pl.cover_url.clone(),
                    pl.track_count,
                    false,
                ));
            }
            ui.horizontal_wrapped(|ui| {
                ui.add_space(20.0);
                for (uri, name, desc, cover, count, is_liked) in &cards {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(184.0, 254.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let p = ui.painter();
                    let bg = if resp.hovered() { t.card_hover } else { t.card };
                    p.rect_filled(rect, cr(10), bg);
                    let cover_rect = Rect::from_min_size(rect.min + Vec2::new(12.0, 12.0), Vec2::splat(160.0));
                    paint_cover(ui, cover_rect, cover.as_deref(), &t, 6, *is_liked);
                    if resp.hovered() {
                        let c = Pos2::new(cover_rect.right() - 24.0, cover_rect.bottom() - 24.0);
                        p.circle_filled(c, 20.0, t.accent);
                        draw_play(p, c + Vec2::new(1.5, 0.0), 15.0, t.accent_text);
                    }
                    p.text(Pos2::new(rect.left() + 14.0, cover_rect.bottom() + 22.0), Align2::LEFT_CENTER, truncate(name, 21), FontId::proportional(15.0), t.text);
                    let sub = if !desc.is_empty() && !*is_liked {
                        truncate(desc, 24)
                    } else if *count > 0 {
                        format!("Playlist · {} songs", count)
                    } else {
                        desc.clone()
                    };
                    p.text(Pos2::new(rect.left() + 14.0, cover_rect.bottom() + 42.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), t.muted);
                    if resp.clicked() {
                        open_uri = Some(uri.clone());
                    }
                    ui.add_space(2.0);
                }
            });
            ui.add_space(26.0);
        });
        if let Some(uri) = open_uri {
            if uri == "liked" {
                self.open_view(View::Liked);
            } else {
                self.open_view(View::Playlist(uri));
            }
        }
    }

    // ───────────────────────── Search ─────────────────────────

    fn search_view(&mut self, ui: &mut egui::Ui) {
        let t = self.theme;
        let mut submit = false;
        let mut suggestion: Option<String> = None;
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            ui.add_space(28.0);
            ui.label(RichText::new("Search").size(30.0).color(t.text));
        });
        ui.add_space(14.0);
        let bar_h = 46.0;
        let avail_w = ui.available_width() - 56.0;
        ui.horizontal(|ui| {
            ui.add_space(28.0);
            let (bar, _) = ui.allocate_exact_size(Vec2::new(avail_w, bar_h), Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(bar, cr(23), t.input);
            draw_search_icon(&p, Pos2::new(bar.left() + 22.0, bar.center().y), 18.0, t.muted);
            let text_rect = Rect::from_min_size(Pos2::new(bar.left() + 44.0, bar.center().y - 13.0), Vec2::new(bar.width() - 140.0, 26.0));
            let resp = ui.put(
                text_rect,
                egui::TextEdit::singleline(&mut self.search_query)
                    .frame(false)
                    .hint_text(RichText::new("What do you want to play?").color(t.muted))
                    .font(FontId::proportional(16.0))
                    .desired_width(text_rect.width()),
            );
            if self.search_focus_requested {
                resp.request_focus();
                self.search_focus_requested = false;
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                submit = true;
            }
            let btn = Rect::from_center_size(Pos2::new(bar.right() - 52.0, bar.center().y), Vec2::new(86.0, 32.0));
            let bresp = ui.interact(btn, ui.id().with("search_btn"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            p.rect_filled(btn, cr(16), if bresp.hovered() { t.accent.gamma_multiply(1.08) } else { t.accent });
            p.text(btn.center(), Align2::CENTER_CENTER, "Search", FontId::proportional(14.0), t.accent_text);
            if bresp.clicked() {
                submit = true;
            }
        });
        ui.add_space(16.0);
        if submit {
            self.submit_search();
        }
        let query = self.search_query.trim().to_string();
        ScrollArea::vertical().id_salt("search_scroll").auto_shrink([false, false]).show(ui, |ui| {
            if self.searching {
                ui.add_space(24.0);
                ui.horizontal(|ui| {
                    ui.add_space(28.0);
                    ui.label(RichText::new("Searching Spotify…").size(14.0).color(t.muted));
                });
            } else if let Some(results) = self.search_results.clone() {
                ui.horizontal(|ui| {
                    ui.add_space(28.0);
                    ui.label(RichText::new(format!("Tracks for \"{}\"", truncate(&query, 40))).size(19.0).color(t.text));
                });
                ui.add_space(8.0);
                if results.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(28.0);
                        ui.label(RichText::new("No tracks found. Try a different search.").size(14.0).color(t.muted));
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - 20.0).max(100.0));
                            for (i, tr) in results.iter().enumerate() {
                                let current = self.player.track.as_ref().map(|p| p.uri == tr.uri).unwrap_or(false);
                                if self.track_row(ui, i, tr, current, self.player.is_playing()) {
                                    self.send(Command::PlayUri(tr.uri.clone()));
                                }
                            }
                        });
                    });
                }
                ui.add_space(24.0);
            } else {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(28.0);
                    ui.label(RichText::new("Try searching for an artist, song or album").size(14.0).color(t.muted));
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(28.0);
                    for s in ["BLOK3", "Dedublüman", "Ati242", "Semicenk", "Motive", "House Mix"] {
                        if self.chip(ui, s) {
                            suggestion = Some(s.to_string());
                        }
                    }
                });
            }
            ui.add_space(20.0);
        });
        if let Some(s) = suggestion {
            self.search_query = s;
            self.submit_search();
        }
    }

    fn chip(&self, ui: &mut egui::Ui, label: &str) -> bool {
        let t = self.theme;
        let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), t.text);
        let size = Vec2::new(galley.size().x + 26.0, 32.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let p = ui.painter();
        p.rect_filled(rect, cr(16), if resp.hovered() { t.card_hover } else { t.card });
        p.galley(rect.center() - galley.size() * 0.5, galley, t.text);
        resp.clicked()
    }

    // ───────────────────────── Track row ─────────────────────────

    fn track_row(&self, ui: &mut egui::Ui, idx: usize, tr: &TrackItem, current: bool, is_playing: bool) -> bool {
        let t = self.theme;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect, cr(6), t.card_hover.gamma_multiply(0.75));
        }
        let idx_color = if current { t.accent } else { t.muted };
        if current {
            if is_playing {
                // tiny equalizer bars
                for (i, h) in [6.0f32, 11.0, 8.0, 13.0].iter().enumerate() {
                    let x = rect.left() + 16.0 + i as f32 * 4.0;
                    p.rect_filled(Rect::from_min_max(Pos2::new(x, rect.center().y + 7.0 - h), Pos2::new(x + 2.5, rect.center().y + 7.0)), cr(1), t.accent);
                }
            } else {
                draw_pause(p, Pos2::new(rect.left() + 22.0, rect.center().y), 11.0, t.accent);
            }
        } else {
            p.text(Pos2::new(rect.left() + 22.0, rect.center().y), Align2::CENTER_CENTER, (idx + 1).to_string(), FontId::proportional(13.0), idx_color);
        }
        let title_color = if current { t.accent } else { t.text };
        let text_x = rect.left() + 48.0;
        let show_album = rect.width() > 760.0;
        let album_x = rect.left() + rect.width() * 0.56;
        let album_w = rect.width() * 0.30;
        p.text(Pos2::new(text_x, rect.center().y - 9.0), Align2::LEFT_CENTER, truncate(&tr.title, if show_album { 46 } else { 62 }), FontId::proportional(14.5), title_color);
        let mut artist = tr.artists.clone();
        if tr.explicit {
            artist = format!("E  ·  {artist}");
        }
        p.text(Pos2::new(text_x, rect.center().y + 10.0), Align2::LEFT_CENTER, truncate(&artist, if show_album { 46 } else { 62 }), FontId::proportional(12.5), t.muted);
        if show_album {
            p.text(Pos2::new(album_x, rect.center().y), Align2::LEFT_CENTER, truncate(&tr.album, (album_w / 7.5) as usize), FontId::proportional(13.0), t.muted);
        }
        p.text(Pos2::new(rect.right() - 18.0, rect.center().y), Align2::RIGHT_CENTER, fmt_time(tr.duration_ms as u64), FontId::proportional(12.5), t.muted);
        resp.clicked()
    }

    // ───────────────────────── Playlist / Liked ─────────────────────────

    fn liked_view(&mut self, ui: &mut egui::Ui) {
        if let Some(data) = self.liked_data().cloned() {
            self.render_playlist(ui, &data);
        } else {
            self.loading_view(ui, "Loading Liked Songs…");
        }
    }

    fn playlist_view(&mut self, ui: &mut egui::Ui, uri: &str) {
        if let Some(data) = self.playlist_cache.get(uri).cloned() {
            self.render_playlist(ui, &data);
        } else {
            self.loading_view(ui, "Loading playlist…");
        }
    }

    fn loading_view(&mut self, ui: &mut egui::Ui, text: &str) {
        let t = self.theme;
        let rect = ui.max_rect();
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(16.0), t.muted);
    }

    fn render_playlist(&mut self, ui: &mut egui::Ui, pl: &PlaylistData) {
        let t = self.theme;
        let mut play_context: Option<String> = None;
        let mut play_track: Option<String> = None;
        let total_ms: u64 = pl.tracks.iter().map(|tr| tr.duration_ms as u64).sum();

        ScrollArea::vertical().id_salt(("playlist_scroll", &pl.uri)).auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width();
            // Header
            let (hdr, _) = ui.allocate_exact_size(Vec2::new(w, 262.0), Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(hdr, 0, t.panel);
            // accent wash
            p.rect_filled(Rect::from_min_max(hdr.min, Pos2::new(hdr.right(), hdr.top() + 5.0)), 0, t.accent);
            let cover = Rect::from_min_size(hdr.min + Vec2::new(30.0, 34.0), Vec2::splat(194.0));
            paint_cover(ui, cover, pl.cover_url.as_deref(), &t, 8, pl.is_liked);
            let tx = cover.right() + 28.0;
            let max_w = hdr.right() - tx - 24.0;
            p.text(Pos2::new(tx, hdr.top() + 46.0), Align2::LEFT_CENTER, if pl.is_liked { "FAVOURITES" } else { "PLAYLIST" }, FontId::proportional(12.0), t.accent);
            let title_size = if pl.name.chars().count() > 28 { 34.0 } else { 44.0 };
            let title_chars = (max_w / (title_size * 0.56)).max(12.0) as usize;
            p.text(Pos2::new(tx, hdr.top() + 92.0), Align2::LEFT_CENTER, truncate(&pl.name, title_chars), FontId::proportional(title_size), t.text);
            let desc = if pl.description.is_empty() { "Your liked songs, all in one place.".to_string() } else { pl.description.clone() };
            let desc_chars = (max_w / 6.7).max(20.0) as usize;
            p.text(Pos2::new(tx, hdr.top() + 142.0), Align2::LEFT_CENTER, truncate(&desc, desc_chars), FontId::proportional(13.0), t.muted);
            let meta = format!("{}  ·  {} songs  ·  {}", pl.owner, pl.tracks.len(), fmt_total(total_ms));
            p.text(Pos2::new(tx, hdr.top() + 166.0), Align2::LEFT_CENTER, meta, FontId::proportional(13.0), t.muted);

            // Play button
            let play_btn = Rect::from_min_size(Pos2::new(tx, hdr.top() + 190.0), Vec2::new(118.0, 42.0));
            let presp = ui.interact(play_btn, ui.id().with(("pl_play", &pl.uri)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            p.rect_filled(play_btn, cr(21), if presp.hovered() { t.accent.gamma_multiply(1.12) } else { t.accent });
            draw_play(&p, Pos2::new(play_btn.left() + 34.0, play_btn.center().y), 15.0, t.accent_text);
            p.text(Pos2::new(play_btn.left() + 54.0, play_btn.center().y), Align2::LEFT_CENTER, "Play", FontId::proportional(15.0), t.accent_text);
            if presp.clicked() {
                play_context = Some(pl.uri.clone());
            }

            // Track list header
            ui.add_space(18.0);
            let list_w = ui.available_width();
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                let (hr, _) = ui.allocate_exact_size(Vec2::new(list_w - 40.0, 34.0), Sense::hover());
                let p = ui.painter();
                p.text(Pos2::new(hr.left() + 22.0, hr.center().y), Align2::CENTER_CENTER, "#", FontId::proportional(12.0), t.muted);
                p.text(Pos2::new(hr.left() + 48.0, hr.center().y), Align2::LEFT_CENTER, "TITLE", FontId::proportional(11.5), t.muted);
                if hr.width() > 760.0 {
                    p.text(Pos2::new(hr.left() + hr.width() * 0.56, hr.center().y), Align2::LEFT_CENTER, "ALBUM", FontId::proportional(11.5), t.muted);
                }
                p.line_segment([Pos2::new(hr.left(), hr.bottom() - 0.5), Pos2::new(hr.right(), hr.bottom() - 0.5)], Stroke::new(1.0, t.divider));
            });
            ui.add_space(6.0);
            let playing_uri = self.player.track.as_ref().map(|p| p.uri.clone());
            let is_playing = self.player.is_playing();
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    ui.set_width((list_w - 40.0).max(200.0));
                    for (i, tr) in pl.tracks.iter().enumerate() {
                        let current = playing_uri.as_deref() == Some(tr.uri.as_str());
                        if self.track_row(ui, i, tr, current, is_playing) {
                            play_track = Some(tr.uri.clone());
                        }
                    }
                });
            });
            ui.add_space(30.0);
        });

        if let Some(uri) = play_context {
            self.send(Command::PlayUri(uri));
        } else if let Some(uri) = play_track {
            self.send(Command::PlayUri(uri));
        }
    }

    // ───────────────────────── Welcome / onboarding ─────────────────────────

    fn welcome_view(&mut self, ui: &mut egui::Ui) {
        let t = self.theme;
        let rect = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0, t.bg);
        let cx = rect.center().x;
        let mut activate = false;
        ui.vertical_centered(|ui| {
            ui.add_space(90.0);
            ui.label(RichText::new("Connect Spotifast").size(30.0).color(t.text));
            ui.add_space(8.0);
            ui.label(RichText::new("Starting the official Spotify Soloist audio engine…").size(14.0).color(t.muted));
            ui.add_space(26.0);
            let steps = [
                "1.  Keep Spotifast running.",
                "2.  Open Spotify on your phone or another computer on the same Wi-Fi.",
                "3.  Tap the Devices icon and pick “Spotifast”.",
                "4.  Press play on any song — audio will stream here in lossless quality.",
            ];
            for s in steps {
                ui.label(RichText::new(s).size(14.0).color(t.text));
                ui.add_space(4.0);
            }
            ui.add_space(24.0);
            let (btn, resp) = ui.allocate_exact_size(Vec2::new(260.0, 42.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect_filled(btn, cr(21), if resp.hovered() { t.accent.gamma_multiply(1.12) } else { t.accent });
            ui.painter().text(btn.center(), Align2::CENTER_CENTER, "Activate this device", FontId::proportional(15.0), t.accent_text);
            if resp.clicked() {
                activate = true;
            }
            ui.add_space(10.0);
            let elapsed = self.started_at.elapsed().as_secs();
            ui.label(RichText::new(format!("Waiting for Soloist… {elapsed}s")).size(12.0).color(t.muted));
        });
        let _ = cx;
        if activate {
            self.send(Command::Activate);
        }
    }

    // ───────────────────────── Settings ─────────────────────────

    fn settings_view(&mut self, ui: &mut egui::Ui) {
        let t = self.theme;
        let mut clicked_theme: Option<Theme> = None;
        let mut apply_accent = false;
        let mut reset_accent = false;
        let mut new_scale = self.settings.ui_scale;
        let mut new_init_vol = self.settings_volume;
        let mut new_norm = self.settings_volume_norm.clone();
        let mut new_device = self.settings_device_name.clone();
        let mut reload_library = false;
        let mut login_again = false;
        let mut toggle_quality = self.settings.show_quality;

        ScrollArea::vertical().id_salt("settings_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(26.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Settings").size(30.0).color(t.text));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Make Spotifast yours — themes, accent colours, audio and account.").size(13.5).color(t.muted));
            });
            ui.add_space(22.0);

            // Appearance
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("APPEARANCE").size(12.0).color(t.accent));
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(24.0);
                for preset in theme::PRESETS {
                    let selected = self.settings.theme == preset.id && self.settings.custom_accent.is_none();
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(184.0, 92.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let p = ui.painter();
                    p.rect_filled(rect, cr(10), preset.bg);
                    p.rect_stroke(rect, cr(10), Stroke::new(if selected { 2.5_f32 } else { 1.0_f32 }, if selected { preset.accent } else { t.divider }), StrokeKind::Inside);
                    p.circle_filled(Pos2::new(rect.left() + 26.0, rect.top() + 28.0), 10.0, preset.accent);
                    p.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 44.0, rect.top() + 22.0), Vec2::new(84.0, 12.0)), cr(4), preset.text.gamma_multiply(0.85));
                    p.text(Pos2::new(rect.left() + 16.0, rect.top() + 54.0), Align2::LEFT_CENTER, preset.name, FontId::proportional(14.0), preset.text);
                    p.text(Pos2::new(rect.left() + 16.0, rect.top() + 72.0), Align2::LEFT_CENTER, truncate(preset.description, 28), FontId::proportional(11.0), preset.text.gamma_multiply(0.62));
                    if selected {
                        p.circle_filled(Pos2::new(rect.right() - 18.0, rect.top() + 18.0), 6.0, preset.accent);
                    }
                    if resp.clicked() {
                        clicked_theme = Some(*preset);
                    }
                    ui.add_space(2.0);
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Custom accent").size(13.0).color(t.text));
                ui.add_space(6.0);
                let te = egui::TextEdit::singleline(&mut self.theme_hex_input)
                    .desired_width(96.0)
                    .font(FontId::monospace(13.0))
                    .char_limit(7);
                ui.add(te);
                let ab = ui.add(egui::Button::new(RichText::new("Apply").color(t.accent_text)).fill(t.accent).corner_radius(cr(8)));
                if ab.clicked() {
                    apply_accent = true;
                }
                let rb = ui.add(egui::Button::new(RichText::new("Reset").color(t.text)).fill(t.card).corner_radius(cr(8)));
                if rb.clicked() {
                    reset_accent = true;
                }
                ui.label(RichText::new("any #RRGGBB colour").size(12.0).color(t.muted));
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("UI scale").size(13.0).color(t.text));
                let (bar, resp) = ui.allocate_exact_size(Vec2::new(220.0, 22.0), Sense::click_and_drag());
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                let x = bar.left() + (bar.width() * ((new_scale - 0.8) / 0.5).clamp(0.0, 1.0));
                let p = ui.painter();
                p.rect_filled(Rect::from_min_max(Pos2::new(bar.left(), bar.center().y - 2.0), Pos2::new(bar.right(), bar.center().y + 2.0)), cr(2), t.divider);
                p.rect_filled(Rect::from_min_max(Pos2::new(bar.left(), bar.center().y - 2.0), Pos2::new(x, bar.center().y + 2.0)), cr(2), t.accent);
                p.circle_filled(Pos2::new(x, bar.center().y), 6.0, t.text);
                if resp.dragged() || resp.clicked() {
                    if let Some(ptr) = resp.interact_pointer_pos() {
                        let r = ((ptr.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                        new_scale = 0.8 + r * 0.5;
                        self.settings.ui_scale = new_scale;
                        self.save_settings();
                    }
                }
                ui.label(RichText::new(format!("{:.0}%", new_scale * 100.0)).size(13.0).color(t.muted));
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.checkbox(&mut toggle_quality, RichText::new("Show audio quality badge in the player").size(13.0).color(t.text));
                if toggle_quality != self.settings.show_quality {
                    self.settings.show_quality = toggle_quality;
                    self.save_settings();
                }
            });

            ui.add_space(24.0);
            // Audio
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("PLAYBACK & AUDIO").size(12.0).color(t.accent));
            });
            ui.add_space(10.0);
            self.setting_row(ui, "Audio engine", "Spotify Soloist 2.1.1 (official Spotify playback engine)");
            self.setting_row(ui, "Streaming quality", &format!("{} — lossless managed by Soloist", self.player.quality_label()));
            self.setting_row(ui, "Connection", if self.player.logged_in { if self.player.is_active { "Active Spotify Connect device" } else { "Logged in to Spotify (not the active device)" } } else { "Waiting for Soloist login" });
            self.setting_row(ui, "Device name", &format!("{} (used on next launch)", self.settings_device_name));
            self.setting_row(ui, "Volume normalization", &format!("{} (used on next launch)", self.settings_volume_norm));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Normalization").size(13.0).color(t.text));
                for opt in ["auto", "off", "quiet", "normal", "loud"] {
                    let sel = new_norm == opt;
                    let b = ui.add(egui::Button::new(RichText::new(opt).color(if sel { t.accent_text } else { t.text })).fill(if sel { t.accent } else { t.card }).corner_radius(cr(12)));
                    if b.clicked() && new_norm != opt {
                        new_norm = opt.to_string();
                        self.settings_volume_norm = new_norm.clone();
                        self.settings.normalization = new_norm.clone();
                        self.save_settings();
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Initial volume").size(13.0).color(t.text));
                let (bar, resp) = ui.allocate_exact_size(Vec2::new(200.0, 22.0), Sense::click_and_drag());
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                let x = bar.left() + bar.width() * (new_init_vol as f32 / 100.0);
                let p = ui.painter();
                p.rect_filled(Rect::from_min_max(Pos2::new(bar.left(), bar.center().y - 2.0), Pos2::new(bar.right(), bar.center().y + 2.0)), cr(2), t.divider);
                p.rect_filled(Rect::from_min_max(Pos2::new(bar.left(), bar.center().y - 2.0), Pos2::new(x, bar.center().y + 2.0)), cr(2), t.accent);
                p.circle_filled(Pos2::new(x, bar.center().y), 6.0, t.text);
                if resp.dragged() || resp.clicked() {
                    if let Some(ptr) = resp.interact_pointer_pos() {
                        let r = ((ptr.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                        new_init_vol = (r * 100.0).round() as u8;
                        self.settings.volume = new_init_vol;
                        self.save_settings();
                    }
                }
                ui.label(RichText::new(format!("{new_init_vol}% (next launch)")).size(13.0).color(t.muted));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Device name").size(13.0).color(t.text));
                let te = egui::TextEdit::singleline(&mut new_device).desired_width(180.0).font(FontId::proportional(14.0)).char_limit(32);
                ui.add(te);
                if new_device != self.settings_device_name {
                    self.settings_device_name = new_device.clone();
                    self.settings.device_name = new_device.clone();
                    self.save_settings();
                }
            });

            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("ACCOUNT & LIBRARY").size(12.0).color(t.accent));
            });
            ui.add_space(10.0);
            self.setting_row(ui, "Spotify account", if self.username.is_empty() { "Not connected" } else { &self.username });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                if ui.add(egui::Button::new(RichText::new("Refresh library").color(t.text)).fill(t.card).corner_radius(cr(8))).clicked() {
                    reload_library = true;
                }
                if ui.add(egui::Button::new(RichText::new("Re-authenticate Spotify").color(t.text)).fill(t.card).corner_radius(cr(8))).clicked() {
                    login_again = true;
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Tip: if Spotifast is missing from Spotify's device list, update the Soloist build (they expire after 90 days) and pick “Spotifast” from the Spotify app.").size(12.0).color(t.muted));
            });

            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("ABOUT").size(12.0).color(t.accent));
            });
            ui.add_space(8.0);
            self.setting_row(ui, "Spotifast", "0.1.0 — a custom native Spotify desktop client in Rust + egui.");
            self.setting_row(ui, "Playback core", "Spotify Soloist (official). Metadata via librespot SpClient; not affiliated with Spotify.");
            ui.add_space(34.0);
        });

        if let Some(preset) = clicked_theme {
            self.settings.theme = preset.id.to_string();
            self.settings.custom_accent = None;
            self.theme = theme::resolve(&self.settings);
            self.theme_hex_input = theme::to_hex(self.theme.accent);
            self.save_settings();
        }
        if apply_accent {
            if let Some(c) = theme::parse_hex(&self.theme_hex_input) {
                self.settings.custom_accent = Some(theme::to_hex(c));
                self.theme = theme::resolve(&self.settings);
                self.save_settings();
                self.set_toast("Accent colour applied", false);
            } else {
                self.set_toast("Enter a colour like #1DB954", true);
            }
        }
        if reset_accent {
            self.settings.custom_accent = None;
            self.theme = theme::resolve(&self.settings);
            self.theme_hex_input = theme::to_hex(self.theme.accent);
            self.save_settings();
        }
        let _ = new_scale;
        if reload_library {
            self.send(Command::ReloadLibrary);
            self.set_toast("Refreshing your library…", false);
        }
        if login_again {
            self.send(Command::Login);
        }
    }

    fn setting_row(&self, ui: &mut egui::Ui, label: &str, value: &str) {
        let t = self.theme;
        ui.horizontal(|ui| {
            ui.add_space(30.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new((ui.available_width() - 30.0).max(200.0), 30.0), Sense::hover());
            let p = ui.painter();
            p.text(Pos2::new(rect.left(), rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(13.5), t.text);
            p.text(Pos2::new(rect.left() + 180.0, rect.center().y), Align2::LEFT_CENTER, truncate(value, 90), FontId::proportional(13.0), t.muted);
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        App::update(self, ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.send(Command::Shutdown);
    }
}
