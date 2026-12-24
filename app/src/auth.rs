//! OAuth (browser PKCE) and token storage for the metadata session.

use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow};
use librespot_oauth::{OAuthClientBuilder, OAuthToken};
use serde::{Deserialize, Serialize};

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

// No Debug derive: these must never end up in a log line.
#[derive(Clone, Serialize, Deserialize)]
pub struct StoredTokens {
    pub access_token: String,
    refresh_token: String,
    expires_at: u64,
}

fn tokens_path() -> PathBuf {
    crate::store::config_dir().join("tokens.json")
}

fn now_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn store(tok: &OAuthToken) -> Result<StoredTokens> {
    use std::io::Write;

    let remaining = tok.expires_at.saturating_duration_since(Instant::now()).as_secs();
    let stored = StoredTokens {
        access_token: tok.access_token.clone(),
        refresh_token: tok.refresh_token.clone(),
        expires_at: now_epoch() + remaining,
    };
    let path = tokens_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Created readable by the user only (on Windows the profile folder already is) and renamed
    // into place, so an interrupted write cannot lose the refresh token.
    let tmp = path.with_extension("json.new");
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(&stored)?)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, &path)?;
    Ok(stored)
}

/// Full browser OAuth login (opens the system browser, waits for the localhost callback).
pub async fn interactive_login() -> Result<()> {
    let tok = tokio::task::spawn_blocking(|| {
        OAuthClientBuilder::new(CLIENT_ID, REDIRECT_URI, SCOPES.to_vec())
            .open_in_browser()
            .build()
            .and_then(|c| c.get_access_token())
            .map_err(|e| anyhow!("{e}"))
    })
    .await??;
    store(&tok).map(|_| ())
}

/// A valid access token, refreshed when it is about to expire. Never opens a browser.
pub async fn access_token() -> Result<StoredTokens> {
    let stored: StoredTokens = std::fs::read(tokens_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| anyhow!("not signed in"))?;
    if stored.expires_at > now_epoch() + 90 {
        return Ok(stored);
    }
    let tok = tokio::task::spawn_blocking(move || {
        OAuthClientBuilder::new(CLIENT_ID, REDIRECT_URI, SCOPES.to_vec())
            .build()
            .and_then(|c| c.refresh_token(&stored.refresh_token))
            .map_err(|e| anyhow!("token refresh failed: {e}"))
    })
    .await??;
    store(&tok)
}
