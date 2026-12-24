use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Persistent user settings, stored at ~/.config/spotifast/settings.json
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Theme preset id (see theme::PRESETS)
    pub theme: String,
    /// Optional accent override in "#RRGGBB" form
    pub custom_accent: Option<String>,
    /// UI zoom factor (0.8 .. 1.3)
    pub ui_scale: f32,
    /// Initial volume passed to Soloist (0-100)
    pub volume: u8,
    /// Loudness normalisation passed to Soloist: auto|off|quiet|normal|loud
    pub normalization: String,
    /// Spotify Connect device name
    pub device_name: String,
    /// Show the quality pill in the player bar
    pub show_quality: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "spotify".into(),
            custom_accent: None,
            ui_scale: 1.0,
            volume: 70,
            normalization: "auto".into(),
            device_name: "Spotifast".into(),
            show_quality: true,
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("spotifast")
            .join("settings.json")
    }

    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(data) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(p, data);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct NowPlaying {
    pub uri: String,
    pub title: String,
    pub artists: String,
    pub album: Option<String>,
    pub cover_url: Option<String>,
    pub duration_ms: u64,
}

#[derive(Clone, Debug)]
pub struct PlayerSnapshot {
    pub logged_in: bool,
    pub is_active: bool,
    pub device_name: String,
    /// idle | playing | paused | buffering
    pub status: String,
    pub track: Option<NowPlaying>,
    pub context_name: Option<String>,
    pub position_ms: u64,
    pub timestamp_ms: i64,
    pub speed: f64,
    pub volume: u8,
    pub shuffle: bool,
    /// off | context | track
    pub repeat: String,
    pub quality_tier: String,
    pub source_bit_depth: Option<u8>,
}

impl Default for PlayerSnapshot {
    fn default() -> Self {
        Self {
            logged_in: false,
            is_active: false,
            device_name: "Spotifast".into(),
            status: "idle".into(),
            track: None,
            context_name: None,
            position_ms: 0,
            timestamp_ms: 0,
            speed: 0.0,
            volume: 70,
            shuffle: false,
            repeat: "off".into(),
            quality_tier: "unknown".into(),
            source_bit_depth: None,
        }
    }
}

impl PlayerSnapshot {
    pub fn is_playing(&self) -> bool {
        self.status == "playing"
    }

    /// Interpolate playback position locally from Soloist's position anchor.
    pub fn live_position_ms(&self) -> u64 {
        let dur = self.track.as_ref().map(|t| t.duration_ms).unwrap_or(0);
        if self.timestamp_ms <= 0 {
            return self.position_ms.min(dur.max(self.position_ms));
        }
        let now = chrono::Utc::now().timestamp_millis();
        let delta = (now - self.timestamp_ms).max(0) as f64 * self.speed.max(0.0);
        let pos = self.position_ms as f64 + delta;
        if dur > 0 {
            pos.clamp(0.0, dur as f64) as u64
        } else {
            pos.max(0.0) as u64
        }
    }

    pub fn quality_label(&self) -> String {
        match self.quality_tier.as_str() {
            "lossless" => match self.source_bit_depth {
                Some(d) => format!("Lossless · {d}-bit"),
                None => "Lossless".into(),
            },
            "very_high" => "Very high · 320 kbps".into(),
            "high" => "High · 160 kbps".into(),
            "normal" => "Normal · 96 kbps".into(),
            "low" => "Low".into(),
            _ => "—".into(),
        }
    }

    pub fn quality_short(&self) -> String {
        match self.quality_tier.as_str() {
            "lossless" => match self.source_bit_depth {
                Some(d) => format!("FLAC · {d}-bit"),
                None => "LOSSLESS".into(),
            },
            "very_high" => "320 kbps".into(),
            "high" => "160 kbps".into(),
            "normal" => "96 kbps".into(),
            "low" => "Low".into(),
            _ => "".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackItem {
    pub uri: String,
    pub title: String,
    pub artists: String,
    pub album: String,
    pub cover_url: Option<String>,
    pub duration_ms: u32,
    pub explicit: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaylistSummary {
    pub uri: String,
    pub name: String,
    pub description: String,
    pub track_count: u32,
    pub cover_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaylistData {
    pub uri: String,
    pub name: String,
    pub description: String,
    pub cover_url: Option<String>,
    pub tracks: Vec<TrackItem>,
    pub is_liked: bool,
    pub owner: String,
}

#[derive(Clone, Debug, Default)]
pub struct QueueEntry {
    pub uri: String,
    pub title: String,
    pub artists: String,
    pub cover_url: Option<String>,
}

pub enum Command {
    PlayUri(String),
    Pause,
    Resume,
    Next,
    Prev,
    Seek(u64),
    SetVolume(u8),
    SetShuffle(bool),
    SetRepeat(String),
    AddToQueue(String),
    Activate,
    GetQueue,
    ReloadLibrary,
    LoadPlaylist { uri: String, liked: bool },
    Search(String),
    Login,
    Shutdown,
}

pub enum Event {
    Player(PlayerSnapshot),
    Queue(Vec<QueueEntry>),
    Library { playlists: Vec<PlaylistSummary>, username: String },
    Playlist(PlaylistData),
    SearchResults { query: String, tracks: Vec<TrackItem> },
    Toast { text: String, error: bool },
}
