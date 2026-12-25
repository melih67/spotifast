//! The window: application state, navigation, input handling and layout. The views live in the
//! submodules as further `impl App` blocks.

mod feeds;
mod island;
mod nowplaying;
mod pace;
mod pages;
mod phone;
mod settings;
mod sheets;
mod shell;
mod text;
mod touch;
mod tracks;
mod tv;
mod visuals;
mod widgets;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Key, Modifiers, PointerButton, Pos2, Rect, ResizeDirection, Stroke, Ui,
    UiBuilder, Vec2, ViewportCommand,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::model::{
    AudioDevice, Card, Command, Credits, Event, Feed, Kind, Library, Lyrics, Page, Player, QueueEntry, Repeat, SearchResults,
    Settings, Status, Track, Visual,
};
use crate::soloist::Setup;
use crate::theme::Theme;
use crate::{images, os, remote, webplayer};

pub const TOP_BAR: f32 = 60.0;
const PLAYER_BAR: f32 = 88.0;
const GAP: f32 = 8.0;
const RADIUS: f32 = 12.0;
const PANEL: f32 = 340.0;

#[derive(Clone, Debug, PartialEq)]
pub enum View {
    Home,
    Search,
    Page(String),
    /// A page of shelves, see `Feed`
    Feed(String),
    Settings,
    /// Phones and televisions only
    Library,
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Queue,
    Lyrics,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Sort {
    #[default]
    Default,
    Title,
    Artist,
    Album,
    Added,
    Duration,
}

/// Filter and ordering of the track list on screen. The order is recomputed only when one of
/// its inputs changes.
#[derive(Default)]
struct List {
    uri: String,
    filter: String,
    sort: Sort,
    descending: bool,
    selected: Option<usize>,
    order: Vec<usize>,
    /// Inputs `order` was computed from
    basis: (usize, String, Sort, bool),
}

#[derive(Default)]
struct Search {
    text: String,
    submitted: String,
    edited: Option<Instant>,
    results: Option<Arc<SearchResults>>,
    loading: bool,
    tab: usize,
    history: Vec<String>,
}

enum MenuTarget {
    Track { track: Track, context: Option<String> },
    Card(Card),
    Devices,
}

struct Menu {
    pos: Pos2,
    target: MenuTarget,
    opened: Instant,
}

struct Toast {
    text: String,
    error: bool,
    at: Instant,
}

pub struct App {
    /// Tile and mark of the logo as white masks, tinted when drawn
    logo: [egui::TextureHandle; 2],
    settings: Settings,
    /// Audio settings Soloist is currently running with
    applied: Settings,
    unsaved: Option<Instant>,
    theme: Theme,
    styled: Option<(Theme, f32)>,
    cmd: UnboundedSender<Command>,
    events: Receiver<Event>,

    player: Player,
    /// A track the user just started; shown until Soloist confirms it
    pending: Option<(Track, Instant)>,
    /// Local volume changes win over Soloist's echo of older ones until then
    volume_hold: Option<Instant>,
    seek_hold: Option<(u64, Instant)>,
    muted_from: Option<u8>,
    queue: Vec<QueueEntry>,

    library: Arc<Library>,
    recent: Vec<Card>,
    pages: HashMap<String, Arc<Page>>,
    /// Being fetched again
    feed_loading: HashSet<String>,
    page_errors: HashMap<String, String>,
    feeds: HashMap<String, Arc<Feed>>,
    feed_errors: HashMap<String, String>,
    credits: HashMap<String, Arc<Credits>>,
    liked_uri: Option<String>,
    liked: HashSet<String>,
    lyrics: HashMap<String, Option<Arc<Lyrics>>>,
    lyrics_requested: HashSet<String>,
    lyrics_active: Option<usize>,
    /// When the user last scrolled the lyrics; auto-scroll pauses for a while after
    lyrics_touched: Option<Instant>,
    devices: Vec<AudioDevice>,
    build: Option<(String, i64)>,

    view: View,
    back: Vec<View>,
    forward: Vec<View>,
    search: Search,
    list: List,
    library_tab: usize,
    library_filter: String,
    panel: Option<Panel>,
    fullscreen: bool,
    visuals: visuals::Visuals,
    /// Last pointer movement over a visual; the controls hide after a while without any
    pointer_moved: Instant,
    expanded_shelves: HashSet<String>,
    artist_tab: usize,
    home_tint: Option<Color32>,
    menu: Option<Menu>,
    device_menu: bool,
    dialog: Option<sheets::Dialog>,
    raised: sheets::Raised,
    /// The dialog for a new playlist has just been opened
    focus_name: bool,
    /// The Now Playing view of phones, which can be dragged
    sheet: touch::Sheet,
    island: island::Island,
    swipe: phone::Swipe,
    /// What to play once there is a device for it
    wanted: Option<Command>,
    /// A page to open outside of the app
    open_link: Option<String>,
    /// The user has said where the music should play
    place_known: bool,
    /// The player inside the app is to go on with `wanted` once it is ready
    here: bool,
    /// Spotify's sign-in page for it has been shown
    asked: bool,
    warmed: bool,
    release: Option<crate::update::Release>,
    /// When the library was asked for again
    reload: Option<Instant>,
    /// When the sleep timer ends
    sleep: Option<Instant>,
    toasts: Vec<Toast>,
    accent_input: String,

    session_error: Option<String>,
    engine_error: Option<String>,
    pairing_code: Option<crate::auth::Pairing>,
    tv: tv::Tv,
    has_island: bool,
    /// How much of the page is behind the clock and the back button
    lead: f32,
    /// Colour at the top of the page, for what is above it on phones
    strip: Option<Color32>,
    /// Whether the phone layout is in use
    phone: bool,
    /// Whether the phone's Now Playing view shows the lyrics
    words: bool,
    /// First-time setup of Soloist, and when it was last checked
    setup: Option<(Setup, Instant)>,
    started: Instant,
    pace: pace::Pace,
    /// Set by views that need a steady frame rate this frame
    animate: bool,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        settings: Settings,
        cmd: UnboundedSender<Command>,
        events: Receiver<Event>,
    ) -> Self {
        text::install(&cc.egui_ctx, false);
        let theme = Theme::resolve(&settings, None);
        let mask = |name: &str, png: &[u8]| {
            let img = image::load_from_memory(png).expect("bundled image").into_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
            cc.egui_ctx.load_texture(name, img, egui::TextureOptions::LINEAR)
        };
        Self {
            logo: [
                mask("logo-tile", include_bytes!("../../assets/logo-tile.png")),
                mask("logo-mark", include_bytes!("../../assets/logo-mark.png")),
            ],
            accent_input: settings.custom_accent.clone().unwrap_or_default(),
            applied: settings.clone(),
            player: Player { volume: settings.volume, ..Default::default() },
            settings,
            unsaved: None,
            theme,
            styled: None,
            cmd,
            events,
            pending: None,
            volume_hold: None,
            seek_hold: None,
            muted_from: None,
            queue: Vec::new(),
            library: Default::default(),
            recent: Vec::new(),
            pages: HashMap::new(),
            feed_loading: HashSet::new(),
            page_errors: HashMap::new(),
            feeds: HashMap::new(),
            feed_errors: HashMap::new(),
            credits: HashMap::new(),
            liked_uri: None,
            liked: HashSet::new(),
            lyrics: HashMap::new(),
            lyrics_requested: HashSet::new(),
            lyrics_active: None,
            lyrics_touched: None,
            devices: Vec::new(),
            build: None,
            view: View::Home,
            back: Vec::new(),
            forward: Vec::new(),
            search: Search { history: crate::store::load("searches").unwrap_or_default(), ..Default::default() },
            list: List::default(),
            library_tab: 0,
            library_filter: String::new(),
            panel: None,
            fullscreen: false,
            visuals: Default::default(),
            pointer_moved: Instant::now(),
            expanded_shelves: HashSet::new(),
            artist_tab: 0,
            home_tint: None,
            menu: None,
            device_menu: false,
            dialog: None,
            raised: Default::default(),
            focus_name: false,
            sheet: Default::default(),
            island: Default::default(),
            swipe: Default::default(),
            wanted: None,
            open_link: None,
            place_known: false,
            here: false,
            asked: false,
            warmed: false,
            release: crate::store::load("release"),
            reload: None,
            sleep: None,
            toasts: Vec::new(),
            session_error: None,
            engine_error: None,
            setup: None,
            pairing_code: None,
            tv: Default::default(),
            has_island: false,
            strip: None,
            lead: 0.0,
            phone: false,
            words: false,
            started: Instant::now(),
            pace: Default::default(),
            animate: false,
        }
    }

    // ───────────── state changes ─────────────

    fn send(&self, c: Command) {
        let _ = self.cmd.send(c);
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        if self.phone && self.has_island {
            self.island.say(&text, error);
            return;
        }
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast { text, error, at: Instant::now() });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    fn settings_changed(&mut self) {
        self.unsaved = Some(Instant::now());
    }

    fn on_event(&mut self, ctx: &egui::Context, ev: Event) {
        match ev {
            Event::Player(p) => {
                let old_volume = self.player.volume;
                self.player = p;
                if self.player.connected {
                    self.engine_error = None;
                }
                if self.volume_hold.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) {
                    self.player.volume = old_volume;
                }
                if let Some((t, at)) = &self.pending {
                    let arrived = self.player.track.as_ref().is_some_and(|p| p.uri == t.uri);
                    if arrived || at.elapsed() > Duration::from_secs(6) {
                        self.pending = None;
                    }
                }
            }
            Event::Queue(q) => self.queue = q,
            Event::Library(l) => {
                self.library = l;
                self.reload = None;
                if !self.feeds.contains_key("home") && !self.feed_loading.contains("home") {
                    self.load_feed("home");
                }
            }
            Event::Recent(r) => self.recent = r,
            Event::Page(p) => {
                self.page_errors.remove(&p.uri);
                if p.kind == Kind::Liked {
                    self.liked_uri = Some(p.uri.clone());
                    self.liked = p.tracks.iter().map(|t| t.uri.clone()).collect();
                }
                self.pages.insert(p.uri.clone(), p);
            }
            Event::PageFailed { uri, error } => {
                self.page_errors.insert(uri, error);
            }
            Event::Feed(f) => {
                self.feed_errors.remove(&f.key);
                self.feed_loading.remove(&f.key);
                self.feeds.insert(f.key.clone(), f);
            }
            Event::FeedFailed { key, error } => {
                self.feed_loading.remove(&key);
                self.feed_errors.insert(key, error);
            }
            Event::Credits(c) => {
                self.credits.insert(c.uri.clone(), Arc::new(c));
            }
            Event::Search(r) => {
                if r.query == self.search.submitted {
                    self.search.loading = false;
                    self.search.results = Some(Arc::new(r));
                }
            }
            Event::Lyrics { uri, lyrics } => {
                self.lyrics.insert(uri, lyrics.map(Arc::new));
            }
            Event::Devices(d) => {
                self.devices = d;
            }
            Event::Pairing(p) => {
                // The same sign-in serves the player.
                if p.is_none() && webplayer::shown() {
                    webplayer::close();
                    webplayer::restart();
                }
                self.pairing_code = p;
            }
            Event::Update(r) => {
                if r.is_newer() && self.release.as_ref() != Some(&r) {
                    self.toast(format!("Spotifast {} is out. Get it in Settings", r.version), false);
                }
                self.release = Some(r);
            }
            Event::Session(e) => self.session_error = e,
            Event::EngineError(e) => self.engine_error = Some(e),
            Event::Raise => {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            Event::Open(target) => self.open_target(&target),
            Event::Toast { text, error } => self.toast(text, error),
        }
    }

    /// Open a Spotify URI or link, or one of the app's own views.
    fn open_target(&mut self, target: &str) {
        let uri = match target.split_once("open.spotify.com/") {
            Some((_, path)) => {
                let path = path.split('?').next().unwrap_or("");
                let parts: Vec<&str> = path.split('/').filter(|p| !p.starts_with("intl-")).collect();
                format!("spotify:{}", parts.join(":"))
            }
            None => target.to_string(),
        };
        match uri.as_str() {
            "home" => self.open(View::Home),
            "settings" => self.open(View::Settings),
            "liked" => {
                if let Some(u) = self.liked_uri.clone() {
                    self.open(View::Page(u));
                }
            }
            "nowplaying" => self.fullscreen = true,
            "queue" => self.panel = Some(Panel::Queue),
            "lyrics" => self.panel = Some(Panel::Lyrics),
            u if u.starts_with("spotify:track:") => self.send(Command::Play { context: uri, track: None }),
            u if Kind::of(u).is_some() => self.open_uri(&uri),
            _ => self.toast("That link cannot be opened here", true),
        }
    }

    fn open(&mut self, view: View) {
        self.fullscreen = false;
        if view != self.view {
            self.back.push(std::mem::replace(&mut self.view, view));
            if self.back.len() > 60 {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        self.entered();
    }

    fn open_uri(&mut self, uri: &str) {
        match Kind::of(uri) {
            Some(Kind::User) => self.open(View::Feed(uri.to_string())),
            Some(_) => self.open(View::Page(uri.to_string())),
            None => {}
        }
    }

    fn navigate(&mut self, forward: bool) {
        let (from, to) = if forward { (&mut self.forward, &mut self.back) } else { (&mut self.back, &mut self.forward) };
        if let Some(v) = from.pop() {
            to.push(std::mem::replace(&mut self.view, v));
            self.entered();
        }
    }

    /// Request whatever the current view needs.
    fn entered(&mut self) {
        self.list.selected = None;
        match &self.view {
            View::Page(uri) => {
                if self.list.uri != *uri {
                    self.list = List { uri: uri.clone(), ..Default::default() };
                    self.artist_tab = 0;
                }
                self.page_errors.remove(uri);
                self.send(Command::LoadPage(uri.clone()));
            }
            View::Settings => {
                self.send(Command::LoadDevices);
                if self.build.is_none() {
                    self.build = crate::soloist::build_info();
                }
            }
            View::Feed(key) => {
                let key = key.clone();
                self.load_feed(&key);
            }
            View::Home => {
                self.send(Command::LoadRecent);
                self.load_feed("home");
            }
            View::Search if !self.feeds.contains_key("browse") => self.load_feed("browse"),
            View::Search | View::Library => {}
        }
    }

    // ───────────── playback ─────────────

    /// The track to display: what the user just picked, or what Soloist reports.
    fn current(&self) -> Option<&Track> {
        self.pending.as_ref().map(|p| &p.0).or(self.player.track.as_ref())
    }

    fn is_current(&self, uri: &str) -> bool {
        self.current().is_some_and(|t| t.uri == uri)
    }

    fn is_playing(&self) -> bool {
        self.pending.is_some() || self.player.is_playing()
    }

    fn position_ms(&self) -> u64 {
        match (&self.pending, self.seek_hold) {
            (Some(_), _) => 0,
            (None, Some((ms, at))) if at.elapsed() < Duration::from_millis(700) => ms,
            _ => self.player.live_position_ms(),
        }
    }

    /// Whether playback currently runs from this playlist, album or artist.
    fn is_context(&self, uri: &str) -> bool {
        let Some(c) = &self.player.context else { return false };
        // Soloist reports Liked Songs as a personal playlist of that name.
        c.uri == uri || (self.liked_uri.as_deref() == Some(uri) && c.name == "Liked Songs")
    }

    /// Pause, or go on with the current song.
    /// Things that can wait until the first pages are on screen.
    fn warm_up(&mut self) {
        if self.warmed || self.started.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.warmed = true;
        // The variable is for the simulator, where nobody is signed in: `open`, or `sheet` to show the sign-in.
        let test = if cfg!(target_os = "ios") { std::env::var("SPOTIFAST_PLAYER").ok() } else { None };
        if test.as_deref() == Some("sheet") {
            webplayer::show("");
        } else if self.settings.web_player || test.is_some() {
            webplayer::open();
        }
        if !os::is_tv() && crate::store::age("release").is_none_or(|s| s > crate::update::EVERY_SECS) {
            self.send(Command::CheckUpdate { asked: false });
        }
    }

    fn toggle(&mut self) {
        if self.is_playing() {
            self.send(Command::TogglePlay);
        } else {
            self.start(Command::Resume);
        }
    }

    /// Tell what colour the page begins with, `scrolled` that far away.
    fn begins_with(&mut self, color: Color32, scrolled: f32) {
        self.strip = Some(crate::theme::mix(color, self.theme.surface, (scrolled / 160.0).clamp(0.0, 1.0)));
    }

    fn reloading(&self) -> bool {
        self.reload.is_some_and(|at| at.elapsed() < Duration::from_secs(15))
    }

    fn play_context(&mut self, uri: &str) {
        if self.is_context(uri) && self.player.track.is_some() {
            self.toggle();
        } else {
            self.start(Command::Play { context: uri.to_string(), track: None });
        }
    }

    fn play_track(&mut self, track: &Track, context: Option<&str>) {
        if self.pending.is_none() && self.is_current(&track.uri) && context.is_none_or(|c| self.is_context(c)) {
            self.toggle();
            return;
        }
        let play = match context {
            Some(c) => Command::Play { context: c.into(), track: Some(track.uri.clone()) },
            None => Command::Play { context: track.uri.clone(), track: None },
        };
        if self.start(play) {
            self.pending = Some((track.clone(), Instant::now()));
        }
    }

    fn toggle_like(&mut self, uri: &str) {
        phone::tick();
        let liked = !self.liked.contains(uri);
        if liked {
            self.liked.insert(uri.to_string());
        } else {
            self.liked.remove(uri);
        }
        self.send(Command::SetLiked { uri: uri.to_string(), liked });
    }

    fn set_volume(&mut self, v: u8) {
        let v = v.min(100);
        if v != self.player.volume {
            self.player.volume = v;
            self.volume_hold = Some(Instant::now());
            self.send(Command::SetVolume(v));
        }
    }

    fn toggle_mute(&mut self) {
        if self.player.volume > 0 {
            self.muted_from = Some(self.player.volume);
            self.set_volume(0);
        } else {
            let v = self.muted_from.take().unwrap_or(40);
            self.set_volume(v);
        }
    }

    fn seek(&mut self, ms: u64) {
        self.seek_hold = Some((ms, Instant::now()));
        self.send(Command::Seek(ms));
    }

    fn cycle_repeat(&mut self) {
        self.player.repeat = match self.player.repeat {
            Repeat::Off => Repeat::Context,
            Repeat::Context => Repeat::Track,
            Repeat::Track => Repeat::Off,
        };
        self.send(Command::SetRepeat(self.player.repeat));
    }

    fn toggle_shuffle(&mut self) {
        self.player.shuffle = !self.player.shuffle;
        self.send(Command::SetShuffle(self.player.shuffle));
    }

    fn toggle_panel(&mut self, p: Panel) {
        self.panel = if self.panel == Some(p) { None } else { Some(p) };
    }

    // ───────────── search ─────────────

    fn submit_search(&mut self, remember: bool) {
        let q = self.search.text.trim().to_string();
        self.search.edited = None;
        if q.is_empty() {
            self.search.submitted.clear();
            self.search.results = None;
            self.search.loading = false;
            return;
        }
        if remember {
            self.search.history.retain(|h| !h.eq_ignore_ascii_case(&q));
            self.search.history.insert(0, q.clone());
            self.search.history.truncate(12);
            crate::store::save("searches", &self.search.history);
        }
        if q != self.search.submitted {
            self.search.submitted = q.clone();
            self.list.selected = None;
            self.search.loading = true;
            self.send(Command::Search(q));
        }
        if self.view != View::Search {
            self.open(View::Search);
        }
    }

    // ───────────── frame ─────────────

    fn apply_style(&mut self, ctx: &egui::Context) {
        let artwork = match (&self.settings.adaptive_accent, self.current().and_then(|t| t.cover.as_deref())) {
            // Keep the old accent until the new artwork has loaded, then switch.
            (true, Some(url)) => images::color(url).or(self.styled.map(|s| s.0.accent)),
            _ => None,
        };
        self.theme = Theme::resolve(&self.settings, artwork);
        let scale = self.settings.ui_scale.clamp(0.8, 1.4);
        if self.styled == Some((self.theme, scale)) {
            return;
        }
        self.styled = Some((self.theme, scale));
        let t = &self.theme;
        ctx.set_zoom_factor(scale);
        ctx.style_mut(|s| {
            let mut v = if t.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            v.panel_fill = t.base;
            v.window_fill = t.raised;
            v.window_stroke = Stroke::new(1.0_f32, t.line);
            v.window_corner_radius = CornerRadius::same(8);
            v.menu_corner_radius = CornerRadius::same(8);
            v.extreme_bg_color = t.hover;
            v.override_text_color = Some(t.text);
            v.selection.bg_fill = widgets::fade(t.accent, 0.35);
            v.selection.stroke = Stroke::new(1.0_f32, t.text);
            v.text_cursor.stroke = Stroke::new(1.5_f32, t.accent);
            for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
                // These colours only reach the scroll bars; everything else is painted by hand.
                w.fg_stroke.color = t.sub;
                w.bg_fill = t.hover;
            }
            v.popup_shadow = egui::Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(90) };
            s.visuals = v;
            s.spacing.scroll = egui::style::ScrollStyle {
                bar_width: 9.0,
                floating_width: 4.0,
                dormant_handle_opacity: 0.25,
                ..egui::style::ScrollStyle::floating()
            };
            s.interaction.tooltip_delay = 0.45;
            s.interaction.selectable_labels = false;
            s.animation_time = 0.12;
        });
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // On a TV something is always selected, which does not mean that it takes text.
        let typing = match os::is_tv() {
            true => ctx.memory(|m| m.focused()) == Some(shell::search_id()),
            false => ctx.wants_keyboard_input(),
        };
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        const CTRL: Modifiers = if cfg!(target_os = "macos") { Modifiers::COMMAND } else { Modifiers::CTRL };
        const ALT: Modifiers = Modifiers::ALT;

        if pressed(CTRL, Key::K) || pressed(CTRL, Key::F) || (!typing && pressed(Modifiers::NONE, Key::Slash)) {
            self.fullscreen = false;
            ctx.memory_mut(|m| m.request_focus(shell::search_id()));
        }
        if pressed(CTRL, Key::Comma) {
            self.open(View::Settings);
        }
        if pressed(ALT, Key::ArrowLeft) {
            self.navigate(false);
        }
        if pressed(ALT, Key::ArrowRight) {
            self.navigate(true);
        }
        let (extra1, extra2) =
            ctx.input(|i| (i.pointer.button_pressed(PointerButton::Extra1), i.pointer.button_pressed(PointerButton::Extra2)));
        if extra1 {
            self.navigate(false);
        }
        if extra2 {
            self.navigate(true);
        }
        if pressed(Modifiers::NONE, Key::F11) {
            self.fullscreen = !self.fullscreen;
        }
        if typing {
            return;
        }
        // Android's back button arrives as Escape.
        if remote::enabled() && pressed(Modifiers::NONE, Key::Escape) && !self.go_back() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            if !self.close_dialog() && self.menu.take().is_none() && !std::mem::take(&mut self.device_menu) {
                self.fullscreen = false;
            }
        }
        if pressed(CTRL, Key::ArrowRight) {
            self.send(Command::Next);
        }
        if pressed(CTRL, Key::ArrowLeft) {
            self.send(Command::Prev);
        }
        if pressed(CTRL, Key::ArrowUp) {
            self.set_volume(self.player.volume.saturating_add(5));
        }
        if pressed(CTRL, Key::ArrowDown) {
            self.set_volume(self.player.volume.saturating_sub(5));
        }
        if self.player.track.is_none() {
            return;
        }
        // A focused button handles Space itself; it must not also toggle playback.
        if pressed(Modifiers::NONE, Key::Space) {
            ctx.memory_mut(|m| if let Some(id) = m.focused() { m.surrender_focus(id) });
            self.send(Command::TogglePlay);
        }
        // The media keys of a TV remote, see patches/egui-winit.
        for (key, command) in [(Key::F33, Command::TogglePlay), (Key::F34, Command::Next), (Key::F35, Command::Prev)] {
            if pressed(Modifiers::NONE, key) {
                self.send(command);
            }
        }
        if pressed(Modifiers::NONE, Key::ArrowRight) {
            self.seek((self.position_ms() + 5000).min(self.player.duration_ms()));
        }
        if pressed(Modifiers::NONE, Key::ArrowLeft) {
            self.seek(self.position_ms().saturating_sub(5000));
        }
        if pressed(Modifiers::NONE, Key::M) {
            self.toggle_mute();
        }
        if pressed(Modifiers::NONE, Key::S) {
            self.toggle_shuffle();
        }
        if pressed(Modifiers::NONE, Key::R) {
            self.cycle_repeat();
        }
        if pressed(Modifiers::NONE, Key::V) {
            // The first press opens the view, further ones step through the visuals.
            if std::mem::replace(&mut self.fullscreen, true) {
                let next = (self.settings.visual as usize + 1) % Visual::ALL.len();
                self.settings.visual = Visual::ALL[next];
                self.settings_changed();
            }
            self.pointer_moved = Instant::now();
        }
        if pressed(Modifiers::NONE, Key::Q) {
            self.toggle_panel(Panel::Queue);
        }
        if pressed(Modifiers::NONE, Key::T) {
            self.toggle_panel(Panel::Lyrics);
        }
        if pressed(Modifiers::NONE, Key::L) {
            if let Some(uri) = self.current().map(|t| t.uri.clone()) {
                self.toggle_like(&uri);
            }
        }
    }

    /// Resize handles for the borderless window.
    fn window_edges(&self, ctx: &egui::Context) {
        if self.settings.system_titlebar || ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let r = ctx.screen_rect();
        let (e, corner) = (5.0, 14.0);
        let (w, east) = (p.x < r.left() + e, p.x > r.right() - e);
        let (n, s) = (p.y < r.top() + e, p.y > r.bottom() - e);
        if !(w || east || n || s) {
            return;
        }
        let (cw, ce) = (p.x < r.left() + corner, p.x > r.right() - corner);
        let (cn, cs) = (p.y < r.top() + corner, p.y > r.bottom() - corner);
        use ResizeDirection::*;
        let (dir, cursor) = match (cn, cs, cw, ce) {
            (true, _, true, _) => (NorthWest, CursorIcon::ResizeNwSe),
            (true, _, _, true) => (NorthEast, CursorIcon::ResizeNeSw),
            (_, true, true, _) => (SouthWest, CursorIcon::ResizeNeSw),
            (_, true, _, true) => (SouthEast, CursorIcon::ResizeNwSe),
            _ if n => (North, CursorIcon::ResizeVertical),
            _ if s => (South, CursorIcon::ResizeVertical),
            _ if w => (West, CursorIcon::ResizeHorizontal),
            _ => (East, CursorIcon::ResizeHorizontal),
        };
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }

    fn layout(&mut self, ui: &mut Ui, screen: Rect) {
        let t = self.theme;
        ui.painter().rect_filled(ui.max_rect(), 0.0, t.base);

        let bar = Rect::from_min_max(Pos2::new(screen.left(), screen.bottom() - PLAYER_BAR), screen.max);
        let compact = self.settings.compact_sidebar || screen.width() < 940.0;
        let side_w = if compact { 72.0 } else { 264.0 };
        let sidebar = Rect::from_min_max(screen.min, Pos2::new(screen.left() + side_w, bar.top()));
        let mut content = Rect::from_min_max(
            Pos2::new(sidebar.right(), screen.top() + TOP_BAR),
            Pos2::new(screen.right() - GAP, bar.top()),
        );
        // The panel floats over the content when there is no room beside it.
        let mut panel = None;
        if self.panel.is_some() {
            let w = PANEL.min(content.width());
            panel = Some(Rect::from_min_max(Pos2::new(content.right() - w, content.top()), content.max));
            if content.width() - w - GAP >= 520.0 {
                content.max.x -= w + GAP;
            }
        }

        let mut region = |ui: &mut Ui, name: &str, rect: Rect, f: &mut dyn FnMut(&mut Self, &mut Ui)| {
            let mut child = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
            child.set_clip_rect(rect.intersect(ui.clip_rect()));
            f(self, &mut child);
        };
        region(ui, "content", content, &mut |a, ui| {
            ui.painter().rect_filled(content, 0.0, t.surface);
            a.content(ui);
            widgets::round_corners(ui.painter(), content, RADIUS, t.base);
        });
        if let Some(rect) = panel {
            if rect.left() < content.right() {
                widgets::shadow(ui.painter(), rect, RADIUS, 40, 110);
            }
            region(ui, "panel", rect, &mut |a, ui| {
                // Swallow clicks so they do not reach content underneath.
                ui.interact(rect, ui.id().with("bg"), egui::Sense::CLICK | egui::Sense::DRAG);
                ui.painter().rect_filled(rect, 0.0, t.surface);
                a.side_panel(ui);
                widgets::round_corners(ui.painter(), rect, RADIUS, t.base);
            });
        }
        region(ui, "sidebar", sidebar, &mut |a, ui| a.sidebar(ui, compact));
        let top = Rect::from_min_max(Pos2::new(sidebar.right(), screen.top()), Pos2::new(screen.right(), content.top()));
        region(ui, "top", top, &mut |a, ui| a.top_bar(ui));
        region(ui, "player", bar, &mut |a, ui| a.player_bar(ui));
    }

    fn content(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let t = self.theme;
        if let Some(e) = self.engine_error.clone().filter(|_| self.view != View::Settings) {
            if self.soloist_setup(ui) {
                return;
            }
            widgets::message(ui, rect.center(), egui_phosphor::regular::SPEAKER_SLASH, "The audio engine is not running", &e, &t);
            let at = rect.center() + Vec2::new(52.0, 76.0);
            let resp = widgets::button(ui, at, "Try again", true, &t);
            if os::is_tv() {
                self.tv_adopt(ui, &resp);
            }
            if resp.clicked() {
                self.engine_error = None;
                self.send(Command::RestartEngine(Box::new(self.settings.clone())));
            }
            return;
        }
        let waited = self.started.elapsed() > Duration::from_secs(4);
        if self.player.connected && !self.player.logged_in && waited && self.view != View::Settings {
            self.pairing(ui);
            return;
        }
        match self.view.clone() {
            // Nothing can be found or listed without an account.
            View::Search | View::Library if self.session_error.as_deref() == Some("not signed in") => self.signed_out(ui),
            View::Home => self.home(ui),
            View::Search => self.search_view(ui),
            View::Page(uri) => self.page(ui, &uri),
            View::Feed(key) => self.feed_view(ui, &key),
            View::Settings => self.settings_view(ui),
            View::Library => self.library_view(ui),
        }
    }

    fn frame(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.events.try_recv() {
            self.on_event(ctx, ev);
        }
        self.apply_style(ctx);
        self.animate = false;
        self.warm_up();
        self.go_on_here();
        let area = self.fit(ctx);
        if !remote::enabled() && !os::NATIVE_BUTTONS {
            self.window_edges(ctx);
        }
        self.shortcuts(ctx);

        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
            if os::is_tv() {
                self.tv_layout(ui);
                return;
            }
            // Slides up over the rest; the rest is skipped entirely once covered.
            let open = match self.phone {
                true => self.sheet.step(ctx, self.fullscreen),
                false => ctx.animate_bool_with_time(egui::Id::new("fullscreen"), self.fullscreen, 0.16),
            };
            touch::cover(ctx, open > 0.0);
            if open < 1.0 {
                if self.phone { self.phone_layout(ui, area) } else { self.layout(ui, area) }
            }
            touch::cover(ctx, false);
            if open > 0.0 {
                self.now_playing(ui, open);
            }
        });
        self.dialogs(ctx);
        if let Some(url) = self.open_link.take() {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
        self.show_menu(ctx);
        self.has_island = self.phone && island::Island::exists(ctx);
        if self.phone {
            self.show_island(ctx);
        }
        self.show_toasts(ctx);

        if self.search.edited.is_some_and(|t| t.elapsed() > Duration::from_millis(280)) {
            self.submit_search(false);
        }
        if self.unsaved.is_some_and(|t| t.elapsed() > Duration::from_millis(500)) {
            self.unsaved = None;
            self.settings.save();
        }
        self.schedule(ctx);
    }

    /// Ask for the next frame only as soon as something will actually have changed.
    fn schedule(&mut self, ctx: &egui::Context) {
        let mut next = None;
        let mut within = |ms: u64| next = Some(next.map_or(ms, |n: u64| n.min(ms)));
        if !ctx.input(|i| i.viewport().minimized.unwrap_or(false)) {
            if self.player.status == Status::Playing {
                within(250);
            }
            if self.animate {
                within(33);
            }
        }
        if self.here {
            within(250);
        }
        if self.unsaved.is_some() || self.search.edited.is_some() || self.pending.is_some() {
            within(150);
        }
        if !self.toasts.is_empty() {
            within(100);
        }
        if self.started.elapsed() < Duration::from_secs(5) {
            within(500);
        }
        if let Some(ms) = next {
            ctx.request_repaint_after(Duration::from_millis(ms));
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.frame(ctx);
        let moving = ctx.has_requested_repaint() || ctx.input(|i| i.any_touches());
        #[cfg(target_os = "ios")]
        if moving {
            os::moving();
        }
        if let Some(report) = self.pace.frame(self.started.elapsed(), moving, frame.info().cpu_usage.unwrap_or(0.0)) {
            log::log!(if os::MOBILE { log::Level::Info } else { log::Level::Debug }, "{report}");
        }
        let v = ctx.input(|i| i.viewport().clone());
        if v.maximized != Some(true) && v.minimized != Some(true) {
            if let Some(r) = v.inner_rect {
                if !remote::enabled() {
                    self.settings.window = Some([r.width(), r.height()]);
                }
            }
        }
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        self.theme.base.to_normalized_gamma_f32()
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if os::is_tv() {
            self.tv_input(ctx, input);
        } else if phone::touch() {
            touch::input(ctx, input);
        }
    }

    #[cfg(not(target_os = "ios"))]
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.finish();
    }

    #[cfg(target_os = "ios")]
    fn on_exit(&mut self) {
        self.finish();
    }
}

/// The name of a shortcut on this system.
fn keys(shortcut: &str) -> String {
    if cfg!(target_os = "macos") { shortcut.replace("Ctrl", "Cmd") } else { shortcut.to_string() }
}

impl App {
    fn finish(&mut self) {
        self.settings.volume = self.player.volume;
        self.settings.save();
        self.send(Command::Shutdown);
    }
}
