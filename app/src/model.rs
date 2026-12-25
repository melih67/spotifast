use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Persistent user settings, stored at ~/.config/spotifast/settings.json
/// The Now Playing view's stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visual {
    #[default]
    Lyrics,
    Halo,
    Spectrum,
    Aurora,
}

impl Visual {
    pub const ALL: [Self; 4] = [Self::Lyrics, Self::Halo, Self::Spectrum, Self::Aurora];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Theme preset id (see theme::PRESETS)
    pub theme: String,
    /// Optional accent override in "#RRGGBB" form
    pub custom_accent: Option<String>,
    /// Take the accent colour from the current track's artwork
    pub adaptive_accent: bool,
    /// UI zoom factor (0.8 .. 1.4)
    pub ui_scale: f32,
    /// Initial volume passed to Soloist (0-100)
    pub volume: u8,
    /// Loudness normalisation passed to Soloist: auto|off|quiet|normal|loud
    pub normalization: String,
    /// Spotify Connect device name
    pub device_name: String,
    /// Output device (PipeWire node name or Windows endpoint id), None = follow the system default
    pub audio_device: Option<String>,
    /// Ask for exclusive access to the output device
    pub exclusive_audio: bool,
    /// Show the quality pill in the player bar
    pub show_quality: bool,
    /// Use the window manager's title bar instead of the integrated one
    pub system_titlebar: bool,
    /// Collapse the sidebar to artwork only
    pub compact_sidebar: bool,
    /// Tighter track rows
    pub compact_rows: bool,
    /// What the Now Playing view shows
    pub visual: Visual,
    /// The player inside the app has been signed in to; start it with the app
    pub web_player: bool,
    /// Last window size in points
    pub window: Option<[f32; 2]>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "spotify".into(),
            custom_accent: None,
            adaptive_accent: false,
            ui_scale: 1.0,
            volume: 70,
            normalization: "auto".into(),
            device_name: "Spotifast".into(),
            audio_device: None,
            exclusive_audio: false,
            show_quality: true,
            system_titlebar: false,
            compact_sidebar: false,
            compact_rows: false,
            visual: Visual::default(),
            web_player: false,
            window: None,
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        crate::store::config_dir().join("settings.json")
    }

    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(data) = serde_json::to_vec_pretty(self) {
            if let Err(e) = crate::store::write_atomic(&Self::path(), &data) {
                log::warn!("could not save settings: {e}");
            }
        }
    }
}

/// A named reference to another Spotify entity (artist, album, ...).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub uri: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub uri: String,
    pub title: String,
    pub artists: Vec<Link>,
    pub album: Link,
    pub cover: Option<String>,
    pub duration_ms: u64,
    pub explicit: bool,
    /// Unix seconds, 0 when unknown
    #[serde(default)]
    pub added_at: i64,
    /// How often it was played, 0 when unknown
    #[serde(default)]
    pub plays: u64,
    /// Identifies the entry in a playlist, which may hold a song twice
    #[serde(default)]
    pub uid: String,
}

impl Track {
    pub fn artist_line(&self) -> String {
        self.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Playlist,
    Liked,
    Album,
    Artist,
    /// A person
    User,
}

impl Kind {
    pub fn of(uri: &str) -> Option<Self> {
        let mut parts = uri.split(':').skip(1);
        match parts.next()? {
            "playlist" => Some(Kind::Playlist),
            "album" => Some(Kind::Album),
            "artist" => Some(Kind::Artist),
            "user" if uri.ends_with(":collection") => Some(Kind::Liked),
            "user" if parts.next().is_some_and(|name| !name.is_empty()) && parts.next().is_none() => Some(Kind::User),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Playlist | Kind::Liked => "Playlist",
            Kind::Album => "Album",
            Kind::Artist => "Artist",
            Kind::User => "Profile",
        }
    }

    /// Shown with a round picture.
    pub fn is_round(self) -> bool {
        matches!(self, Kind::Artist | Kind::User)
    }
}

/// Anything shown as a cover plus two lines of text: a playlist, album or artist.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub uri: String,
    pub kind: Kind,
    pub name: String,
    pub subtitle: String,
    pub cover: Option<String>,
    /// Number of tracks when known
    #[serde(default)]
    pub count: u32,
}

/// The user's saved playlists, albums and artists.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub username: String,
    pub display_name: String,
    pub avatar: Option<String>,
    pub playlists: Vec<Card>,
    pub albums: Vec<Card>,
    pub artists: Vec<Card>,
}

/// A full playlist, album or artist page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub uri: String,
    pub kind: Kind,
    pub name: String,
    pub description: String,
    /// Playlist owner, or the album's artists
    pub by: Vec<Link>,
    pub cover: Option<String>,
    /// Release year for albums
    pub year: Option<i32>,
    pub tracks: Vec<Track>,
    /// Discography, artists only
    #[serde(default)]
    pub releases: Vec<Release>,
    /// Whether the user may add and remove songs
    #[serde(default)]
    pub editable: bool,
    #[serde(default)]
    pub artist: Option<ArtistInfo>,
}

/// What an artist's page says besides the music.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArtistInfo {
    pub monthly_listeners: u64,
    pub followers: u64,
    /// Place among the most played artists of the world, 0 when not among them
    pub rank: u32,
    pub verified: bool,
    pub about: String,
    pub header: Option<String>,
    /// Where most listeners are
    pub cities: Vec<(String, u64)>,
    pub links: Vec<Link>,
    pub concerts: Vec<Concert>,
    pub shelves: Vec<Shelf>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Concert {
    pub uri: String,
    pub title: String,
    pub place: String,
    pub date: String,
}

/// A titled row of covers or songs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shelf {
    pub title: String,
    pub cards: Vec<Card>,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

/// A page made of shelves: home, a genre, a person, statistics and so on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Feed {
    /// "home", "browse", "new", "friends", "top:0" to "top:2", or the URI of a person or genre
    pub key: String,
    pub title: String,
    pub shelves: Vec<Shelf>,
    #[serde(default)]
    pub person: Option<Person>,
    #[serde(default)]
    pub genres: Vec<Genre>,
    #[serde(default)]
    pub activity: Vec<Activity>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub card: Card,
    pub followers: u64,
    pub following: u64,
    pub is_followed: bool,
    pub is_me: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Genre {
    pub uri: String,
    pub name: String,
    pub color: [u8; 3],
    pub cover: Option<String>,
}

/// What a friend is or was listening to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    pub friend: Card,
    pub track: Track,
    pub context: Link,
    /// Unix seconds
    pub at: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Credits {
    pub uri: String,
    /// Role such as "Producer", and who had it
    pub roles: Vec<(String, Vec<Link>)>,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub card: Card,
    pub year: i32,
    /// "Album", "Single", "EP" or "Compilation"
    pub group: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchResults {
    pub query: String,
    pub top: Option<Card>,
    pub tracks: Vec<Track>,
    pub artists: Vec<Card>,
    pub albums: Vec<Card>,
    pub playlists: Vec<Card>,
    pub people: Vec<Card>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lyrics {
    pub synced: bool,
    /// (start in ms, line)
    pub lines: Vec<(u64, String)>,
    pub provider: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QueueEntry {
    pub uid: String,
    /// context | queue | autoplay
    pub source: String,
    pub track: Track,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    /// Whether the music comes out of it
    pub active: bool,
    /// Whether it is the player inside this app
    pub own: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeviceKind {
    #[default]
    Speaker,
    Computer,
    Phone,
    Tv,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    Context,
    Track,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Playing,
    Paused,
    Buffering,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    /// Whether the WebSocket to Soloist is up
    pub connected: bool,
    pub logged_in: bool,
    pub is_active: bool,
    pub status: Status,
    pub track: Option<Track>,
    pub context: Option<Link>,
    pub position_ms: u64,
    pub timestamp_ms: i64,
    pub speed: f64,
    pub volume: u8,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub quality_tier: String,
    pub bit_depth: Option<u8>,
}

impl Player {
    pub fn is_playing(&self) -> bool {
        matches!(self.status, Status::Playing | Status::Buffering)
    }

    pub fn duration_ms(&self) -> u64 {
        self.track.as_ref().map(|t| t.duration_ms).unwrap_or(0)
    }

    /// Interpolate the playback position from Soloist's last position anchor.
    pub fn live_position_ms(&self) -> u64 {
        let mut pos = self.position_ms as f64;
        if self.timestamp_ms > 0 && self.status == Status::Playing {
            let elapsed = (chrono::Utc::now().timestamp_millis() - self.timestamp_ms).max(0);
            pos += elapsed as f64 * self.speed.max(0.0);
        }
        match self.duration_ms() {
            0 => pos as u64,
            dur => (pos as u64).min(dur),
        }
    }

    pub fn is_lossless(&self) -> bool {
        self.quality_tier == "lossless"
    }

    /// Short label for the quality pill; empty when unknown.
    pub fn quality_short(&self) -> String {
        match (self.quality_tier.as_str(), self.bit_depth) {
            ("lossless", Some(d)) => format!("Lossless {d}-bit"),
            ("lossless", None) => "Lossless".into(),
            ("very_high", _) => "320 kbps".into(),
            ("high", _) => "160 kbps".into(),
            ("normal", _) => "96 kbps".into(),
            ("low", _) => "Low".into(),
            _ => String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Command {
    /// Play a context, optionally starting at one of its tracks.
    Play { context: String, track: Option<String> },
    TogglePlay,
    Pause,
    Resume,
    Next,
    Prev,
    Seek(u64),
    SetVolume(u8),
    SetShuffle(bool),
    /// Start a context with shuffle switched on.
    PlayShuffled(String),
    SetRepeat(Repeat),
    AddToQueue(Vec<String>),
    /// Skip ahead to an entry of the current queue.
    SkipTo { uri: String, uid: String },
    PlayRadio(String),
    /// Pause after this long; None calls it off.
    Sleep(Option<std::time::Duration>),
    SetLiked { uri: String, liked: bool },
    /// Save or drop an album or playlist, follow or leave an artist or person.
    SetSaved { uri: String, saved: bool },
    CreatePlaylist { name: String, tracks: Vec<String> },
    AddToPlaylist { playlist: String, name: String, tracks: Vec<String> },
    RemoveFromPlaylist { playlist: String, uid: String },
    ReloadLibrary,
    LoadPage(String),
    /// The same without looking at the cache.
    ReloadPage(String),
    LoadFeed(String),
    LoadCredits(String),
    LoadLyrics(String),
    LoadRecent,
    LoadDevices,
    /// Play this, or go on with the current song, on a device. None is this phone once Spotify is open,
    /// `remote::HERE` the player inside the app.
    PlayOn { device: Option<String>, play: Option<Box<Command>> },
    /// Continue playback on another device (remote control only).
    Transfer(String),
    Search(String),
    /// Look for a new version; `asked` says whether the user wants to hear that there is none.
    CheckUpdate { asked: bool },
    Login,
    /// Restart Soloist with new audio settings, resuming where playback was.
    RestartEngine(Box<Settings>),
    Shutdown,
}

pub enum Event {
    Player(Player),
    Queue(Vec<QueueEntry>),
    Library(Arc<Library>),
    Page(Arc<Page>),
    PageFailed { uri: String, error: String },
    Feed(Arc<Feed>),
    FeedFailed { key: String, error: String },
    Credits(Credits),
    Search(SearchResults),
    Lyrics { uri: String, lyrics: Option<Lyrics> },
    Recent(Vec<Card>),
    Devices(Vec<AudioDevice>),
    /// Metadata session state: None while healthy, otherwise why it is unavailable.
    Session(Option<String>),
    EngineError(String),
    /// A code to sign in with, shown until the library arrives
    Pairing(Option<crate::auth::Pairing>),
    Update(crate::update::Release),
    Raise,
    /// A URI, link or view name handed over by a second launch
    Open(String),
    Toast { text: String, error: bool },
}
