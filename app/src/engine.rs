//! The background half of the app: turns UI commands into Soloist and metadata calls and
//! reports state back as events.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::{Mutex, mpsc};
use tokio::task::JoinHandle;

use crate::api::Api;
use crate::model::{Feed, Kind, Card, Command, Event, Library, Page, Player, Settings, Status};
use crate::os::media::MediaControls;
use crate::remote::{self, RemoteLink};
use crate::soloist::{self, LinkEvent, SoloistLink, Update};
use crate::{auth, spectrum, store};

/// A cached page younger than this is shown without refetching.
const PAGE_FRESH_SECS: u64 = 120;

/// Sends events to the UI and wakes it up.
#[derive(Clone)]
pub struct Events {
    tx: std::sync::mpsc::Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Events {
    pub fn new(tx: std::sync::mpsc::Sender<Event>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self { tx, wake: Arc::new(wake) }
    }

    pub fn emit(&self, e: Event) {
        let _ = self.tx.send(e);
        (self.wake)();
    }

    fn toast(&self, text: impl Into<String>) {
        self.emit(Event::Toast { text: text.into(), error: false });
    }

    fn error(&self, text: impl Into<String>) {
        self.emit(Event::Toast { text: text.into(), error: true });
    }
}

/// The metadata session, connected on demand and replaced when it dies.
#[derive(Clone)]
pub struct Session {
    api: Arc<Mutex<Option<Arc<Api>>>>,
    events: Events,
}

impl Session {
    pub async fn get(&self) -> Result<Arc<Api>> {
        let mut slot = self.api.lock().await;
        if let Some(api) = slot.as_ref().filter(|a| a.is_alive()) {
            return Ok(api.clone());
        }
        match Api::connect().await {
            Ok(api) => {
                let api = Arc::new(api);
                *slot = Some(api.clone());
                self.events.emit(Event::Session(None));
                Ok(api)
            }
            Err(e) => {
                *slot = None;
                self.events.emit(Event::Session(Some(format!("{e}"))));
                Err(e)
            }
        }
    }

    pub async fn reset(&self) {
        *self.api.lock().await = None;
    }
}

/// Start the engine. The task finishes after `Command::Shutdown`, once Soloist has stopped.
pub fn spawn(rt: &Handle, settings: Settings, events: Events) -> (mpsc::UnboundedSender<Command>, JoinHandle<()>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let task = rt.spawn(run(settings, tx.clone(), rx, events));
    (tx, task)
}

/// The player behind the app: Soloist on this computer, or a device controlled over Connect.
#[derive(Clone)]
enum Link {
    Local(SoloistLink),
    Remote(RemoteLink),
}

impl Link {
    fn command(&self, name: &str, args: serde_json::Value) {
        match self {
            Link::Local(l) => l.command(name, args),
            Link::Remote(l) => l.command(name, args),
        }
    }

    fn restart(&self, settings: Settings) {
        match self {
            Link::Local(l) => l.restart(settings),
            Link::Remote(l) => l.command("reconnect", json!({})),
        }
    }

    async fn stop(&self) {
        if let Link::Local(l) = self {
            l.stop().await;
        }
    }
}

struct Engine {
    settings: Settings,
    link: Link,
    session: Session,
    events: Events,
    player: Player,
    device: Option<String>,
    /// Position to resume from once a restarted Soloist is back.
    resume: Option<u64>,
    /// The sign-in in progress; a new one replaces it
    login: Option<tokio::task::JoinHandle<()>>,
    sleep: Option<tokio::task::JoinHandle<()>>,
    /// Track whose analysis was last asked for
    analysed: Option<String>,
}

async fn run(
    settings: Settings,
    cmd_tx: mpsc::UnboundedSender<Command>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    events: Events,
) {
    let session = Session { api: Default::default(), events: events.clone() };
    let (link, mut updates) = if remote::enabled() {
        let (link, updates) = RemoteLink::start(session.clone());
        (Link::Remote(link), updates)
    } else {
        let (link, updates) = SoloistLink::start(settings.clone());
        (Link::Local(link), updates)
    };
    let raise = events.clone();
    let media = MediaControls::new(cmd_tx, Arc::new(move || raise.emit(Event::Raise))).await;

    load_library(session.clone(), events.clone(), true);

    let mut e = Engine {
        player: Player { volume: settings.volume, ..Default::default() },
        settings,
        link,
        session,
        events,
        device: None,
        resume: None,
        analysed: None,
        login: None,
        sleep: None,
    };
    let mut visuals = tokio::time::interval(Duration::from_millis(500));
    let mut resync = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            Some(ev) = updates.recv() => {
                e.on_link(ev);
                spectrum::follow(&e.player);
                if let Some(m) = &media {
                    m.update(&e.player).await;
                }
            }
            cmd = commands.recv() => match cmd {
                Some(Command::Shutdown) | None => {
                    e.link.stop().await;
                    return;
                }
                Some(c) => e.on_command(c),
            },
            _ = visuals.tick(), if spectrum::needs_analysis() => e.analyse(),
            _ = resync.tick() => {
                if e.player.connected && e.player.is_playing() {
                    e.link.command("get_state", json!({}));
                }
            }
        }
    }
}

impl Engine {
    fn publish(&self) {
        self.events.emit(Event::Player(self.player.clone()));
    }

    fn on_link(&mut self, ev: LinkEvent) {
        match ev {
            LinkEvent::Up if matches!(self.link, Link::Remote(_)) => {
                self.player.connected = true;
                self.player.logged_in = true;
                self.publish();
            }
            LinkEvent::Up => {
                self.player.connected = true;
                self.device = soloist::device_id();
                if self.device.is_none() {
                    log::warn!("Connect device id unknown; playing from a chosen track is limited");
                }
                // Everything else has to wait until Soloist reports that it is signed in.
                self.link.command("get_auth_state", json!({}));
                self.publish();
            }
            LinkEvent::Down => {
                self.player.connected = false;
                self.player.logged_in = false;
                self.player.position_ms = self.player.live_position_ms();
                self.player.status = Status::Idle;
                self.publish();
            }
            LinkEvent::Failed(msg) => {
                self.player.connected = false;
                self.events.emit(Event::EngineError(msg));
                self.publish();
            }
            LinkEvent::Notice(text) => self.events.error(text),
            LinkEvent::Arrived(name) => self.events.toast(format!("Playing on {name}")),
            LinkEvent::Remote(state) => {
                self.device = state.target;
                self.player = state.player;
                self.publish();
                self.events.emit(Event::Queue(state.queue));
                self.events.emit(Event::Devices(state.devices));
            }
            LinkEvent::Frame(v) => {
                let context = self.player.context.as_ref().map(|c| c.uri.clone());
                let was_logged_in = self.player.logged_in;
                match soloist::apply(&v, &mut self.player) {
                    Update::Player => self.publish(),
                    Update::Queue(q) => self.events.emit(Event::Queue(q)),
                    Update::Error(m) if m.contains("requires authentication") => {
                        self.events.toast("Still connecting to Spotify, try again in a moment");
                    }
                    Update::Error(m) => {
                        log::warn!("soloist: {m}");
                        self.events.error(format!("Playback: {m}"));
                    }
                    Update::Nothing => {}
                }
                // Soloist restores its last session by itself, paused.
                if self.player.logged_in && self.player.track.is_some() {
                    if let Some(position_ms) = self.resume.take() {
                        self.link.command("activate", json!({}));
                        self.link.command("play", json!({}));
                        if self.player.position_ms.abs_diff(position_ms) > 2500 {
                            self.link.command("seek", json!({"position_ms": position_ms}));
                        }
                    }
                }
                let signed_in = self.player.logged_in && !was_logged_in;
                if signed_in || self.player.context.as_ref().map(|c| &c.uri) != context.as_ref() {
                    self.link.command("get_queue", json!({"limit": 50}));
                }
            }
        }
    }

    /// Fetch what the visuals need when they cannot listen to the music itself.
    fn analyse(&mut self) {
        let Some(uri) = self.player.track.as_ref().map(|t| t.uri.clone()) else { return };
        if !spectrum::wanted() || self.analysed.as_ref() == Some(&uri) {
            return;
        }
        self.analysed = Some(uri.clone());
        let session = self.session.clone();
        tokio::spawn(async move {
            match async { session.get().await?.analysis(&uri).await }.await {
                Ok(a) => spectrum::set_analysis(uri, a),
                Err(e) => log::warn!("{uri}: {e:#}"),
            }
        });
    }

    /// Start a context through Connect, which can begin at any track; fall back to Soloist's own
    /// `play`, which cannot.
    fn play(&self, context: String, track: Option<String>, shuffle: Option<bool>) {
        let (session, link, device) = (self.session.clone(), self.link.clone(), self.device.clone());
        let events = self.events.clone();
        if !self.player.is_active {
            link.command("activate", json!({}));
        }
        tokio::spawn(async move {
            let via_connect = async {
                let device = device.ok_or_else(|| anyhow::anyhow!("no device id"))?;
                session.get().await?.play(&device, &context, track.as_deref(), shuffle).await
            };
            if let Err(e) = via_connect.await {
                log::warn!("Connect play failed, using the local API: {e:#}");
                if let Some(s) = shuffle {
                    link.command("set_shuffle", json!({"enabled": s}));
                }
                if context.contains(":user:") && track.is_none() {
                    events.error("Could not start playback");
                }
                link.command("play", json!({"uri": track.unwrap_or(context)}));
            }
        });
    }

    fn on_command(&mut self, cmd: Command) {
        let (session, events) = (self.session.clone(), self.events.clone());
        let harmless = matches!(
            cmd,
            Command::ReloadLibrary
                | Command::LoadPage(_)
                | Command::ReloadPage(_)
                | Command::LoadFeed(_)
                | Command::LoadCredits(_)
                | Command::LoadLyrics(_)
                | Command::LoadRecent
                | Command::LoadDevices
                | Command::Search(_)
                | Command::CheckUpdate { .. }
        );
        if remote::look_only() && !harmless {
            events.toast("Only looking (SPOTIFAST_REMOTE=look)");
            return;
        }
        match cmd {
            Command::Play { context, track } => self.play(context, track, None),
            Command::PlayShuffled(context) => self.play(context, None, Some(true)),
            Command::TogglePlay if self.player.is_playing() => self.link.command("pause", json!({})),
            Command::TogglePlay | Command::Resume => {
                if !self.player.is_active {
                    self.link.command("activate", json!({}));
                }
                self.link.command("play", json!({}));
            }
            Command::Pause => self.link.command("pause", json!({})),
            Command::Next => self.link.command("skip_next", json!({})),
            Command::Prev => self.link.command("skip_prev", json!({})),
            Command::Seek(ms) => self.link.command("seek", json!({"position_ms": ms})),
            Command::SetVolume(v) => self.link.command("set_volume", json!({"volume": v.min(100)})),
            Command::SetShuffle(on) => self.link.command("set_shuffle", json!({"enabled": on})),
            Command::SetRepeat(mode) => {
                for (name, args) in soloist::repeat_commands(mode) {
                    self.link.command(name, args);
                }
            }
            Command::AddToQueue(uris) => {
                for uri in &uris {
                    self.link.command("add_to_queue", json!({"uri": uri}));
                }
                self.link.command("get_queue", json!({"limit": 50}));
                events.toast(match uris.len() {
                    1 => "Added to queue".to_string(),
                    n => format!("Added {n} songs to queue"),
                });
            }
            Command::SkipTo { uri, uid } => {
                let device = self.device.clone();
                let link = self.link.clone();
                tokio::spawn(async move {
                    let via_connect = async {
                        let device = device.ok_or_else(|| anyhow::anyhow!("no device id"))?;
                        session.get().await?.skip_to(&device, &uri, &uid).await
                    };
                    if let Err(e) = via_connect.await {
                        log::warn!("skip to queue entry failed: {e:#}");
                        link.command("play", json!({"uri": uri}));
                    }
                });
            }
            Command::Sleep(after) => {
                if let Some(old) = self.sleep.take() {
                    old.abort();
                }
                let link = self.link.clone();
                self.sleep = after.map(|wait| {
                    tokio::spawn(async move {
                        tokio::time::sleep(wait).await;
                        link.command("pause", json!({}));
                        events.toast("Good night. The sleep timer stopped the music");
                    })
                });
            }
            Command::PlayRadio(track) => {
                let device = self.device.clone();
                tokio::spawn(async move {
                    let run = async {
                        let api = session.get().await?;
                        let playlist = api.radio(&track).await?;
                        let device = device.ok_or_else(|| anyhow::anyhow!("the player is not ready"))?;
                        api.play(&device, &playlist, None, None).await
                    };
                    match run.await {
                        Ok(()) => events.toast("Playing song radio"),
                        Err(e) => events.error(format!("Could not start radio: {e}")),
                    }
                });
            }
            Command::SetLiked { uri, liked } => {
                tokio::spawn(async move {
                    let result = async { session.get().await?.set_liked(&uri, liked).await }.await;
                    match result {
                        Ok(()) => {
                            events.toast(if liked { "Added to Liked Songs" } else { "Removed from Liked Songs" });
                            // The collection context lags a moment behind the write.
                            tokio::time::sleep(Duration::from_secs(3)).await;
                            refresh_liked(&session, &events).await;
                        }
                        Err(e) => {
                            events.error(format!("{e}"));
                            // Re-send the unchanged list so the heart flips back.
                            if let Some(page) = store::load::<Page>("liked") {
                                events.emit(Event::Page(Arc::new(page)));
                            }
                        }
                    }
                });
            }
            Command::SetSaved { uri, saved } => {
                tokio::spawn(async move {
                    let kind = Kind::of(&uri).unwrap_or_default();
                    match async { session.get().await?.set_saved(&uri, saved).await }.await {
                        Ok(()) => {
                            events.toast(match (kind, saved) {
                                (Kind::Artist | Kind::User, true) => "Following",
                                (Kind::Artist | Kind::User, false) => "No longer following",
                                (_, true) => "Added to your library",
                                (_, false) => "Removed from your library",
                            });
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            refresh_library(&session, &events).await;
                        }
                        Err(e) => {
                            events.error(format!("Spotify did not save that: {e}"));
                            refresh_library(&session, &events).await;
                        }
                    }
                });
            }
            Command::CreatePlaylist { name, tracks } => {
                tokio::spawn(async move {
                    let made = async {
                        let api = session.get().await?;
                        let uri = api.create_playlist(&name).await?;
                        if !tracks.is_empty() {
                            api.add_to_playlist(&uri, &tracks).await?;
                        }
                        anyhow::Ok(())
                    };
                    match made.await {
                        Ok(()) => events.toast(format!("Created “{name}”")),
                        Err(e) => events.error(format!("Could not create the playlist: {e}")),
                    }
                    refresh_library(&session, &events).await;
                });
            }
            Command::AddToPlaylist { playlist, name, tracks } => {
                tokio::spawn(async move {
                    match async { session.get().await?.add_to_playlist(&playlist, &tracks).await }.await {
                        Ok(()) => {
                            events.toast(format!("Added to {name}"));
                            reload_page(playlist, &session, &events).await;
                        }
                        Err(e) => events.error(format!("Could not add to {name}: {e}")),
                    }
                });
            }
            Command::RemoveFromPlaylist { playlist, uid } => {
                tokio::spawn(async move {
                    match async { session.get().await?.remove_from_playlist(&playlist, &uid).await }.await {
                        Ok(()) => events.toast("Removed from this playlist"),
                        Err(e) => events.error(format!("Could not remove the song: {e}")),
                    }
                    reload_page(playlist, &session, &events).await;
                });
            }
            Command::ReloadLibrary => load_library(session, events, false),
            Command::ReloadPage(uri) => {
                tokio::spawn(async move { reload_page(uri, &session, &events).await });
            }
            Command::LoadFeed(key) => {
                tokio::spawn(load_feed(key, session, events));
            }
            Command::LoadCredits(uri) => {
                tokio::spawn(async move {
                    match async { session.get().await?.credits(&uri).await }.await {
                        Ok(c) => events.emit(Event::Credits(c)),
                        Err(e) => {
                            events.error(format!("No credits for this song: {e}"));
                            events.emit(Event::Credits(crate::model::Credits { uri, ..Default::default() }));
                        }
                    }
                });
            }
            Command::LoadPage(uri) => {
                tokio::spawn(load_page(uri, session, events));
            }
            Command::LoadLyrics(uri) => {
                tokio::spawn(async move {
                    let result = async { session.get().await?.lyrics(&uri).await }.await;
                    let lyrics = result.unwrap_or_else(|e| {
                        log::warn!("{e:#}");
                        None
                    });
                    events.emit(Event::Lyrics { uri, lyrics });
                });
            }
            Command::LoadRecent => {
                tokio::spawn(async move {
                    if let (Ok(api), Some(lib)) = (session.get().await, store::load::<Library>("library")) {
                        load_recent(&api, &lib, &events).await;
                    }
                });
            }
            Command::PlayOn { device, play } => {
                let play = match play.map(|p| *p) {
                    Some(Command::Play { context, track }) => json!({"context": context, "track": track}),
                    Some(Command::PlayShuffled(context)) => json!({"context": context, "shuffle": true}),
                    _ => serde_json::Value::Null,
                };
                self.link.command("play_on", json!({"device": device, "play": play}));
            }
            Command::CheckUpdate { asked } => {
                tokio::spawn(async move {
                    match crate::update::latest().await {
                        Ok(release) => {
                            store::save("release", &release);
                            if asked && !release.is_newer() {
                                events.toast("You have the newest version");
                            }
                            events.emit(Event::Update(release));
                        }
                        Err(e) => {
                            log::warn!("looking for a new version: {e:#}");
                            if asked {
                                events.error("Could not look for a new version. Check your connection");
                            }
                        }
                    }
                });
            }
            Command::Transfer(to) => self.link.command("transfer", json!({"to": to})),
            // These arrive by themselves from a remote connection.
            Command::LoadDevices if remote::enabled() => {}
            Command::LoadDevices => {
                tokio::task::spawn_blocking(move || events.emit(Event::Devices(crate::os::audio_devices())));
            }
            Command::Search(query) => {
                tokio::spawn(async move {
                    match async { session.get().await?.search(&query).await }.await {
                        Ok(r) => events.emit(Event::Search(r)),
                        Err(e) => {
                            events.error(format!("Search failed: {e}"));
                            events.emit(Event::Search(crate::model::SearchResults { query, ..Default::default() }));
                        }
                    }
                });
            }
            Command::Login => {
                if let Some(old) = self.login.take() {
                    old.abort();
                }
                let link = self.link.clone();
                self.login = Some(tokio::spawn(async move {
                    let result = if remote::enabled() {
                        let done = auth::pairing_login(|p| events.emit(Event::Pairing(Some(p)))).await;
                        events.emit(Event::Pairing(None));
                        done
                    } else {
                        events.toast("Continue in your browser to sign in");
                        auth::interactive_login(|url| {
                            if let Err(e) = webbrowser::open(&url) {
                                log::warn!("browser: {e}");
                                events.error("No browser could be opened");
                            }
                        })
                        .await
                    };
                    match result {
                        Ok(()) => {
                            session.reset().await;
                            link.command("reconnect", json!({}));
                            load_library(session, events, false);
                        }
                        Err(e) => events.error(format!("Sign-in failed: {e}")),
                    }
                }));
            }
            Command::RestartEngine(settings) => {
                self.resume = self.player.is_playing().then(|| self.player.live_position_ms());
                self.player.track = None;
                self.settings = Settings { volume: self.player.volume, ..*settings };
                self.link.restart(self.settings.clone());
                events.toast("Restarting the audio engine…");
            }
            Command::Shutdown => {}
        }
    }
}

async fn load_recent(api: &Api, library: &Library, events: &Events) {
    match api.recent(library).await {
        Ok(cards) => {
            store::save("recent", &cards);
            events.emit(Event::Recent(cards));
        }
        Err(e) => log::warn!("{e:#}"),
    }
}

/// Load the library, recently played and Liked Songs, showing cached copies first.
fn load_library(session: Session, events: Events, use_cache: bool) {
    tokio::spawn(async move {
        let cached = store::load::<Library>("library");
        if use_cache {
            if let Some(lib) = &cached {
                events.emit(Event::Library(Arc::new(lib.clone())));
            }
            if let Some(cards) = store::load::<Vec<Card>>("recent") {
                events.emit(Event::Recent(cards));
            }
            if let Some(page) = store::load::<Page>("liked") {
                events.emit(Event::Page(Arc::new(page)));
            }
        }
        // `get` reports a failure to the UI itself.
        let Ok(api) = session.get().await else { return };
        let library = async {
            match api.library(cached.as_ref()).await {
                Ok(lib) => {
                    store::save("library", &lib);
                    events.emit(Event::Library(Arc::new(lib.clone())));
                    load_recent(&api, &lib, &events).await;
                }
                Err(e) => {
                    log::warn!("library: {e:#}");
                    events.error(format!("Could not refresh your library: {e}"));
                }
            }
        };
        tokio::join!(library, refresh_liked(&session, &events));
        if !use_cache {
            events.toast("Library updated");
        }
    });
}

async fn refresh_liked(session: &Session, events: &Events) {
    let result = async {
        let api = session.get().await?;
        api.page(&api.liked_uri()).await
    };
    match result.await {
        Ok(page) => {
            store::save("liked", &page);
            events.emit(Event::Page(Arc::new(page)));
        }
        Err(e) => log::warn!("liked songs: {e:#}"),
    }
}

async fn refresh_library(session: &Session, events: &Events) {
    let Ok(api) = session.get().await else { return };
    match api.library(store::load::<Library>("library").as_ref()).await {
        Ok(lib) => {
            store::save("library", &lib);
            events.emit(Event::Library(Arc::new(lib)));
        }
        Err(e) => log::warn!("library: {e:#}"),
    }
}

/// Fetch a page again after changing it.
async fn reload_page(uri: String, session: &Session, events: &Events) {
    // Reading right after writing may still answer with the old list.
    tokio::time::sleep(Duration::from_millis(700)).await;
    match async { session.get().await?.page(&uri).await }.await {
        Ok(page) => {
            store::save(&uri, &page);
            events.emit(Event::Page(Arc::new(page)));
        }
        Err(e) => log::warn!("{uri}: {e:#}"),
    }
}

/// The same for pages made of shelves. What friends listen to is never shown from the cache.
async fn load_feed(key: String, session: Session, events: Events) {
    let name = format!("feed-{key}");
    let cached = if key == "friends" { None } else { store::load::<Feed>(&name) };
    if let Some(feed) = &cached {
        events.emit(Event::Feed(Arc::new(feed.clone())));
    }
    match async { session.get().await?.feed(&key).await }.await {
        Ok(feed) => {
            store::save(&name, &feed);
            if cached.as_ref() != Some(&feed) {
                events.emit(Event::Feed(Arc::new(feed)));
            }
        }
        Err(e) => {
            log::warn!("{key}: {e:#}");
            if cached.is_none() {
                events.emit(Event::FeedFailed { key, error: format!("{e}") });
            }
        }
    }
}

/// Show the cached copy of a page at once, then refresh it if it is getting old.
async fn load_page(uri: String, session: Session, events: Events) {
    let key = if uri.ends_with(":collection") { "liked" } else { uri.as_str() };
    let cached = store::load::<Page>(key);
    if let Some(page) = &cached {
        events.emit(Event::Page(Arc::new(page.clone())));
        if store::age(key).is_some_and(|a| a < PAGE_FRESH_SECS) {
            return;
        }
    }
    match async { session.get().await?.page(&uri).await }.await {
        Ok(page) => {
            store::save(key, &page);
            if cached.as_ref() != Some(&page) {
                events.emit(Event::Page(Arc::new(page)));
            }
        }
        Err(e) => {
            log::warn!("{uri}: {e:#}");
            if cached.is_none() {
                events.emit(Event::PageFailed { uri, error: format!("{e}") });
            }
        }
    }
}
