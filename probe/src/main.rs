use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow};
use librespot::connect::{ConnectConfig, LoadRequest, LoadRequestOptions, Spirc};
use librespot::core::authentication::Credentials;
use librespot::core::cache::Cache;
use librespot::core::config::SessionConfig;
use librespot::core::session::Session;
use librespot::oauth::{OAuthClientBuilder, OAuthToken};
use librespot::playback::audio_backend;
use librespot::playback::config::{AudioFormat, Bitrate, PlayerConfig};
use librespot::playback::mixer::{self, MixerConfig};
use librespot::playback::player::{Player, PlayerEvent};
use serde::{Deserialize, Serialize};

const CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
const SCOPES: &[&str] = &[
    "app-remote-control", "playlist-modify", "playlist-modify-private", "playlist-modify-public",
    "playlist-read", "playlist-read-collaborative", "playlist-read-private", "streaming",
    "ugc-image-upload", "user-follow-modify", "user-follow-read", "user-library-modify",
    "user-library-read", "user-modify", "user-modify-playback-state", "user-modify-private",
    "user-personalized", "user-read-birthdate", "user-read-currently-playing", "user-read-email",
    "user-read-play-history", "user-read-playback-position", "user-read-playback-state",
    "user-read-private", "user-read-recently-played", "user-top-read",
];

#[derive(Serialize, Deserialize, Clone, Debug)]
struct StoredTokens {
    access_token: String,
    refresh_token: String,
    expires_at: u64,
}

fn tokens_path() -> PathBuf {
    dirs::config_dir().unwrap().join("spotifast/tokens.json")
}

fn save_tokens(t: &OAuthToken) -> Result<()> {
    let rem = t.expires_at.saturating_duration_since(Instant::now()).as_secs();
    let st = StoredTokens {
        access_token: t.access_token.clone(),
        refresh_token: t.refresh_token.clone(),
        expires_at: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + rem,
    };
    let p = tokens_path();
    std::fs::create_dir_all(p.parent().unwrap())?;
    std::fs::write(&p, serde_json::to_vec_pretty(&st)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

async fn login() -> Result<OAuthToken> {
    println!("Opening browser for Spotify login... (callback http://127.0.0.1:8898/login)");
    let client = OAuthClientBuilder::new(CLIENT_ID, "http://127.0.0.1:8898/login", SCOPES.to_vec())
        .open_in_browser()
        .build()
        .map_err(|e| anyhow!("oauth client: {e}"))?;
    tokio::task::spawn_blocking(move || client.get_access_token())
        .await?
        .map_err(|e| anyhow!("oauth flow: {e}"))
}

fn artists_of(u: &librespot::metadata::audio::item::UniqueFields) -> String {
    use librespot::metadata::audio::item::UniqueFields;
    match u {
        UniqueFields::Track { artists, .. } => artists.0.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(", "),
        UniqueFields::Local { artists, .. } => artists.clone().unwrap_or_default(),
        UniqueFields::Episode { show_name, .. } => show_name.clone(),
    }
}

async fn ensure_token() -> Result<OAuthToken> {
    let p = tokens_path();
    if let Ok(data) = std::fs::read(&p) {
        if let Ok(st) = serde_json::from_slice::<StoredTokens>(&data) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
            if st.expires_at > now + 60 {
                println!("Using saved access token (expires in {}s)", st.expires_at - now);
                return Ok(OAuthToken {
                    access_token: st.access_token,
                    refresh_token: st.refresh_token,
                    expires_at: Instant::now() + Duration::from_secs(st.expires_at - now),
                    token_type: "Bearer".into(),
                    scopes: SCOPES.iter().map(|s| s.to_string()).collect(),
                });
            }
            println!("Saved token expired, refreshing...");
            let client = OAuthClientBuilder::new(CLIENT_ID, "http://127.0.0.1:8898/login", SCOPES.to_vec())
                .build()
                .map_err(|e| anyhow!("oauth client: {e}"))?;
            let rt = st.refresh_token.clone();
            let tok = tokio::task::spawn_blocking(move || client.refresh_token(&rt))
                .await?
                .map_err(|e| anyhow!("refresh: {e}"))?;
            save_tokens(&tok)?;
            return Ok(tok);
        }
    }
    let tok = login().await?;
    save_tokens(&tok)?;
    Ok(tok)
}

#[tokio::main]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("librespot=info")).init();
    let tok = ensure_token().await?;
    println!("Got access token, len={}", tok.access_token.len());

    // Web API check (non-fatal)
    let http = reqwest::Client::new();
    match http.get("https://api.spotify.com/v1/me").bearer_auth(&tok.access_token).send().await {
        Ok(resp) => {
            let status = resp.status();
            let retry = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).map(|s| s.to_string());
            let body = resp.text().await.unwrap_or_default();
            println!("WEBAPI_ME|status={status}|retry_after={retry:?}|body={}", &body.chars().take(300).collect::<String>());
        }
        Err(e) => println!("WEBAPI_ME|request error: {e}"),
    }

    let session_config = SessionConfig::default(); // keymaster client id
    let cache_dir = dirs::cache_dir().unwrap().join("spotifast");
    std::fs::create_dir_all(&cache_dir)?;
    let cache = Cache::new(Some(cache_dir.clone()), Some(cache_dir.clone()), Some(cache_dir.join("files")), None)?;
    let session = Session::new(session_config, Some(cache));
    println!("Connecting to Spotify via Spirc (it handles session.connect itself)...");

    let player_config = PlayerConfig {
        bitrate: Bitrate::Bitrate320,
        position_update_interval: Some(Duration::from_millis(1000)),
        ..Default::default()
    };
    let audio_format = AudioFormat::default();
    let backend = audio_backend::find(None).ok_or_else(|| anyhow!("no audio backend"))?;
    let mixer = mixer::find(None).ok_or_else(|| anyhow!("no mixer"))?;
    let mixer = mixer(MixerConfig::default())?;
    let player = Player::new(player_config, session.clone(), mixer.get_soft_volume(), move || backend(None, audio_format));
    let connect_config = ConnectConfig { name: "Spotifast Test".into(), device_type: librespot::core::config::DeviceType::Computer, ..Default::default() };
    let (spirc, spirc_task) = Spirc::new(connect_config, session.clone(), Credentials::with_access_token(tok.access_token.clone()), player.clone(), mixer).await.map_err(|e| anyhow!("spirc: {e}"))?;
    tokio::spawn(spirc_task);
    println!("SESSION_OK|username={}", session.username());
    let mut events = player.get_player_event_channel();
    spirc.activate()?;

    let uri = std::env::args().nth(1).unwrap_or_else(|| "spotify:track:3ff93VTp2DBbNnDEsAW8Cm".to_string());
    println!("Loading {uri} ...");
    let mut opts = LoadRequestOptions::default();
    opts.start_playing = true;
    spirc.load(LoadRequest::from_tracks(vec![uri], opts))?;
    spirc.play()?;

    let start = Instant::now();
    let mut last_pos = 0u32;
    let mut ticks = 0;
    while start.elapsed() < Duration::from_secs(25) {
        tokio::select! {
            ev = events.recv() => {
                match ev {
                    Some(PlayerEvent::TrackChanged { audio_item }) => println!("[{:>5.1}s] TRACK|{}|{}|{}ms", start.elapsed().as_secs_f32(), audio_item.name, artists_of(&audio_item.unique_fields), audio_item.duration_ms),
                    Some(PlayerEvent::Playing { position_ms, .. }) => { last_pos = position_ms; println!("[{:>5.1}s] PLAYING pos={}ms", start.elapsed().as_secs_f32(), position_ms); }
                    Some(PlayerEvent::Paused { position_ms, .. }) => println!("[{:>5.1}s] PAUSED pos={}ms", start.elapsed().as_secs_f32(), position_ms),
                    Some(PlayerEvent::PositionChanged { position_ms, .. }) => { last_pos = position_ms; println!("[{:>5.1}s] POS {}ms", start.elapsed().as_secs_f32(), position_ms); }
                    Some(PlayerEvent::PositionCorrection { position_ms, .. }) => println!("[{:>5.1}s] POSCORR {}ms", start.elapsed().as_secs_f32(), position_ms),
                    Some(PlayerEvent::Stopped { .. }) => println!("[{:>5.1}s] STOPPED", start.elapsed().as_secs_f32()),
                    Some(PlayerEvent::EndOfTrack { .. }) => println!("[{:>5.1}s] END_OF_TRACK", start.elapsed().as_secs_f32()),
                    Some(PlayerEvent::Unavailable { .. }) => println!("[{:>5.1}s] UNAVAILABLE", start.elapsed().as_secs_f32()),
                    Some(PlayerEvent::Loading { .. }) => println!("[{:>5.1}s] LOADING", start.elapsed().as_secs_f32()),
                    Some(PlayerEvent::VolumeChanged { volume }) => println!("[{:>5.1}s] VOLUME {}", start.elapsed().as_secs_f32(), volume),
                    Some(PlayerEvent::SessionConnected { .. }) => {}
                    Some(other) => println!("[{:>5.1}s] EVENT {:?}", start.elapsed().as_secs_f32(), std::mem::discriminant(&other)),
                    None => break,
                }
            }
            _ = tokio::time::sleep(Duration::from_secs(2)) => {
                ticks += 1;
                println!("[{:>5.1}s] (heartbeat, last_pos={}ms)", start.elapsed().as_secs_f32(), last_pos);
                if ticks >= 12 { break; }
            }
        }
    }
    println!("PROBE_DONE last_pos={}ms", last_pos);
    let _ = spirc.shutdown();
    Ok(())
}
