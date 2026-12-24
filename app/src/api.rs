use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Context, Result};
use futures_util::stream::{self, StreamExt};
use librespot::core::{
    authentication::Credentials, cache::Cache, config::SessionConfig, session::Session, SpotifyUri,
};
use librespot::metadata::{Metadata, Playlist, Track};
use librespot::oauth::{OAuthClientBuilder, OAuthToken};
use serde::{Deserialize, Serialize};

use crate::model::{PlaylistData, PlaylistSummary, TrackItem};

const CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
const REDIRECT_URI: &str = "http://127.0.0.1:8898/login";
const SCOPES: &[&str] = &[
    "app-remote-control",
    "playlist-modify",
    "playlist-modify-private",
    "playlist-modify-public",
    "playlist-read",
    "playlist-read-collaborative",
    "playlist-read-private",
    "streaming",
    "ugc-image-upload",
    "user-follow-modify",
    "user-follow-read",
    "user-library-modify",
    "user-library-read",
    "user-modify",
    "user-modify-playback-state",
    "user-modify-private",
    "user-personalized",
    "user-read-birthdate",
    "user-read-currently-playing",
    "user-read-email",
    "user-read-play-history",
    "user-read-playback-position",
    "user-read-playback-state",
    "user-read-private",
    "user-read-recently-played",
    "user-top-read",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: u64,
}

pub fn tokens_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("spotifast")
        .join("tokens.json")
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn to_stored(tok: &OAuthToken) -> StoredTokens {
    let remaining = tok.expires_at.saturating_duration_since(Instant::now()).as_secs();
    StoredTokens {
        access_token: tok.access_token.clone(),
        refresh_token: tok.refresh_token.clone(),
        expires_at: now_epoch() + remaining,
    }
}

fn save_tokens(t: &StoredTokens) -> Result<()> {
    let p = tokens_path();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&p, serde_json::to_vec_pretty(t)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Full browser OAuth login (opens the system browser, waits for the localhost callback).
pub async fn interactive_login() -> Result<StoredTokens> {
    let tok = tokio::task::spawn_blocking(move || {
        let client = OAuthClientBuilder::new(CLIENT_ID, REDIRECT_URI, SCOPES.to_vec())
            .open_in_browser()
            .build()
            .map_err(|e| anyhow!("oauth client: {e}"))?;
        client.get_access_token().map_err(|e| anyhow!("oauth flow: {e}"))
    })
    .await
    .map_err(|e| anyhow!("login task failed: {e}"))??;
    let stored = to_stored(&tok);
    save_tokens(&stored)?;
    Ok(stored)
}

async fn refresh_tokens(refresh_token: String) -> Result<StoredTokens> {
    let tok = tokio::task::spawn_blocking(move || {
        let client = OAuthClientBuilder::new(CLIENT_ID, REDIRECT_URI, SCOPES.to_vec())
            .build()
            .map_err(|e| anyhow!("oauth client: {e}"))?;
        client
            .refresh_token(&refresh_token)
            .map_err(|e| anyhow!("token refresh: {e}"))
    })
    .await
    .map_err(|e| anyhow!("refresh task failed: {e}"))??;
    let stored = to_stored(&tok);
    save_tokens(&stored)?;
    Ok(stored)
}

pub async fn ensure_tokens() -> Result<StoredTokens> {
    let existing = std::fs::read(tokens_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<StoredTokens>(&b).ok());
    match existing {
        Some(t) if t.expires_at > now_epoch() + 90 => Ok(t),
        Some(t) => refresh_tokens(t.refresh_token).await,
        None => interactive_login().await,
    }
}

pub struct SpotifyApi {
    pub session: Session,
    pub username: String,
}

impl SpotifyApi {
    /// Connect a metadata-only librespot session. Playback is handled by Soloist, not librespot.
    pub async fn connect() -> Result<Self> {
        let tokens = ensure_tokens().await?;
        let cache_dir = dirs::cache_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("spotifast")
            .join("librespot");
        std::fs::create_dir_all(&cache_dir)?;
        let cache = Cache::new(
            Some(cache_dir.clone()),
            Some(cache_dir.clone()),
            Some(cache_dir.join("files")),
            None,
        )
        .context("create librespot cache")?;
        let session = Session::new(SessionConfig::default(), Some(cache));
        session
            .connect(Credentials::with_access_token(tokens.access_token), false)
            .await
            .map_err(|e| anyhow!("Spotify session connect failed: {e}"))?;
        let username = session.username().to_string();
        Ok(Self { session, username })
    }

    pub async fn load_library(&self) -> Result<Vec<PlaylistSummary>> {
        let user = &self.username;
        let endpoint = format!(
            "/playlist/v2/user/{user}/rootlist?decorate=revision,attributes,length,owner,capabilities,status_code&from=0&length=200"
        );
        let bytes = self
            .session
            .spclient()
            .request_as_json(&reqwest::Method::GET, &endpoint, None, None)
            .await
            .map_err(|e| anyhow!("rootlist request failed: {e}"))?;
        let v: serde_json::Value = serde_json::from_slice(&bytes)?;
        let mut uris: Vec<String> = Vec::new();
        if let Some(items) = v["contents"]["items"].as_array() {
            for it in items {
                if let Some(uri) = it["uri"].as_str() {
                    if uri.starts_with("spotify:playlist:") && !uris.iter().any(|u| u == uri) {
                        uris.push(uri.to_string());
                    }
                }
            }
        }
        let session = self.session.clone();
        let summaries: Vec<Option<PlaylistSummary>> = stream::iter(uris)
            .map(move |uri| {
                let session = session.clone();
                async move { playlist_summary(&session, &uri).await }
            })
            .buffered(6)
            .collect()
            .await;
        Ok(summaries.into_iter().flatten().collect())
    }

    pub async fn load_playlist(&self, uri: &str) -> Result<PlaylistData> {
        let pl_uri = SpotifyUri::from_uri(uri).map_err(|_| anyhow!("invalid playlist uri"))?;
        let pl = Playlist::get(&self.session, &pl_uri)
            .await
            .map_err(|e| anyhow!("playlist fetch failed: {e}"))?;
        let uris: Vec<SpotifyUri> = pl
            .contents
            .items
            .iter()
            .map(|i| i.id.clone())
            .filter(|u| matches!(u, SpotifyUri::Track { .. }))
            .collect();
        let tracks = self.collect_tracks(uris, None).await;
        let cover_url = best_picture(&pl);
        let is_spotify = uri.starts_with("spotify:playlist:37i9dQZF1");
        Ok(PlaylistData {
            uri: uri.to_string(),
            name: pl.attributes.name.clone(),
            description: pl.attributes.description.clone(),
            cover_url,
            tracks,
            is_liked: false,
            owner: if is_spotify { "Spotify".into() } else { "Playlist".into() },
        })
    }

    pub async fn load_liked(&self) -> Result<PlaylistData> {
        let uri = format!("spotify:user:{}:collection", self.username);
        let ctx = self
            .session
            .spclient()
            .get_context(&uri)
            .await
            .map_err(|e| anyhow!("liked songs fetch failed: {e}"))?;
        let uris: Vec<SpotifyUri> = ctx
            .pages
            .iter()
            .flat_map(|p| p.tracks.iter())
            .filter_map(|t| t.uri.as_deref())
            .filter_map(|s| SpotifyUri::from_uri(s).ok())
            .filter(|u| matches!(u, SpotifyUri::Track { .. }))
            .collect();
        let tracks = self.collect_tracks(uris, None).await;
        Ok(PlaylistData {
            uri,
            name: "Liked Songs".into(),
            description: String::new(),
            cover_url: None,
            tracks,
            is_liked: true,
            owner: "You".into(),
        })
    }

    pub async fn search(&self, query: &str) -> Result<Vec<TrackItem>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let encoded = urlencoding::encode(q).replace("%20", "+");
        let uri = format!("spotify:search:{encoded}");
        let ctx = self
            .session
            .spclient()
            .get_context(&uri)
            .await
            .map_err(|e| anyhow!("search failed: {e}"))?;
        let uris: Vec<SpotifyUri> = ctx
            .pages
            .iter()
            .flat_map(|p| p.tracks.iter())
            .filter_map(|t| t.uri.as_deref())
            .filter_map(|s| SpotifyUri::from_uri(s).ok())
            .filter(|u| matches!(u, SpotifyUri::Track { .. }))
            .collect();
        Ok(self.collect_tracks(uris, Some(30)).await)
    }

    async fn collect_tracks(&self, uris: Vec<SpotifyUri>, limit: Option<usize>) -> Vec<TrackItem> {
        let mut uris = uris;
        if let Some(limit) = limit {
            uris.truncate(limit);
        }
        let session = self.session.clone();
        stream::iter(uris)
            .map(move |uri| {
                let session = session.clone();
                async move {
                    // Retry transient failures, especially when several fetches run at once.
                    for attempt in 0..3u8 {
                        if let Some(item) = track_item(&session, uri.clone()).await {
                            return Some(item);
                        }
                        if attempt < 2 {
                            tokio::time::sleep(Duration::from_millis(250 + 350 * attempt as u64)).await;
                        }
                    }
                    log::warn!("could not fetch metadata for {uri:?}");
                    None
                }
            })
            .buffered(16)
            .filter_map(|x| async move { x })
            .collect()
            .await
    }
}

async fn playlist_summary(session: &Session, uri: &str) -> Option<PlaylistSummary> {
    let pl_uri = SpotifyUri::from_uri(uri).ok()?;
    let mut pl_opt = None;
    for attempt in 0..3u8 {
        if let Ok(pl) = Playlist::get(session, &pl_uri).await {
            pl_opt = Some(pl);
            break;
        }
        if attempt < 2 {
            tokio::time::sleep(Duration::from_millis(250 + 350 * attempt as u64)).await;
        }
    }
    let pl = match pl_opt {
        Some(pl) => pl,
        None => {
            log::warn!("could not load playlist summary {uri}");
            return None;
        }
    };
    let mut cover_url = best_picture(&pl);
    if cover_url.is_none() {
        if let Some(first) = pl.contents.items.iter().map(|i| &i.id).find(|u| matches!(u, SpotifyUri::Track { .. })) {
            if let Ok(t) = Track::get(session, first).await {
                cover_url = track_cover(&t);
            }
        }
    }
    Some(PlaylistSummary {
        uri: uri.to_string(),
        name: pl.attributes.name.clone(),
        description: pl.attributes.description.clone(),
        track_count: pl.length.max(0) as u32,
        cover_url,
    })
}

fn track_cover(t: &Track) -> Option<String> {
    t.album
        .covers
        .0
        .iter()
        .max_by_key(|img| img.width * img.height)
        .and_then(|img| img.id.to_base16().ok())
        .map(|hex| format!("https://i.scdn.co/image/{hex}"))
}

pub fn liked_cache_path() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("spotifast")
        .join("liked.json")
}

pub fn load_liked_cache() -> Option<PlaylistData> {
    let bytes = std::fs::read(liked_cache_path()).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_liked_cache(data: &PlaylistData) {
    let p = liked_cache_path();
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec(data) {
        let _ = std::fs::write(p, bytes);
    }
}

fn best_picture(pl: &Playlist) -> Option<String> {
    let sizes = &pl.attributes.picture_sizes.0;
    if let Some(pick) = sizes
        .iter()
        .find(|p| p.target_name == "large")
        .or_else(|| sizes.iter().find(|p| p.target_name == "default"))
        .or_else(|| sizes.first())
    {
        if !pick.url.is_empty() {
            return Some(pick.url.clone());
        }
    }
    // Older/user playlists store the image file id (often 20 bytes) as raw bytes.
    let raw = &pl.attributes.picture;
    if raw.len() >= 16 && raw.len() <= 32 {
        let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        return Some(format!("https://i.scdn.co/image/{hex}"));
    }
    None
}

async fn track_item(session: &Session, uri: SpotifyUri) -> Option<TrackItem> {
    let uri_string = uri.to_uri().ok()?;
    let t = Track::get(session, &uri).await.ok()?;
    let artists = t
        .artists
        .0
        .iter()
        .map(|a| a.name.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let cover = track_cover(&t);
    Some(TrackItem {
        uri: uri_string,
        title: t.name,
        artists,
        album: t.album.name,
        cover_url: cover,
        duration_ms: t.duration.max(0) as u32,
        explicit: t.is_explicit,
    })
}

/// Ensure Soloist is configured for lossless streaming.
///
/// Soloist migrates `audio.play_bitrate_non_metered_enumeration` out of `prefs` after the first
/// run. If the migration marker is absent, we can set the enum to 5 (Lossless) so Soloist
/// migrates it into its playback settings. Does nothing if already migrated.
pub fn ensure_lossless_prefs() {
    let Some(data_dir) = dirs::data_local_dir() else { return };
    let settings = data_dir.join("soloist").join("settings").join("Users");
    let Ok(entries) = std::fs::read_dir(&settings) else { return };
    for entry in entries.flatten() {
        let prefs = entry.path().join("prefs");
        let Ok(text) = std::fs::read_to_string(&prefs) else { continue };
        let migrated = text.lines().any(|l| {
            l.trim() == "audio.non_metered_quality_migrated_to_playback_settings=true"
        });
        if migrated || text.contains("audio.play_bitrate_enumeration=5") {
            continue;
        }
        let mut out: Vec<String> = text
            .lines()
            .filter(|l| {
                let l = l.trim();
                l != "audio.non_metered_quality_migrated_to_playback_settings=true"
                    && l != "audio.play_bitrate_non_metered_migrated=true"
                    && !l.starts_with("audio.play_bitrate_enumeration=")
                    && !l.starts_with("audio.play_bitrate_non_metered_enumeration=")
            })
            .map(|s| s.to_string())
            .collect();
        out.push("audio.play_bitrate_enumeration=5".into());
        out.push("audio.play_bitrate_non_metered_enumeration=5".into());
        let _ = std::fs::write(&prefs, out.join("\n") + "\n");
        log::info!("Spotifast: configured Soloist for lossless audio");
    }
}

/// Accepts Duration for future use; refreshes tokens when they are close to expiry.
#[allow(dead_code)]
pub async fn refresh_if_needed(_within: Duration) -> Result<StoredTokens> {
    ensure_tokens().await
}
