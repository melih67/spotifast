use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use anyhow::{Result, anyhow};
use librespot::core::{authentication::Credentials, cache::Cache, config::SessionConfig, session::Session};
use librespot::metadata::{Playlist, Track, Metadata};
use librespot::oauth::OAuthToken;
use serde::Deserialize;

#[derive(Deserialize)]
struct StoredTokens { access_token: String, refresh_token: String, expires_at: u64 }

#[tokio::main]
async fn main() -> Result<()> {
    let st: StoredTokens = serde_json::from_slice(&std::fs::read(dirs::config_dir().unwrap().join("spotifast/tokens.json"))?)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    println!("token expires in {}s", st.expires_at.saturating_sub(now));
    let session_config = SessionConfig::default();
    let cache_dir = dirs::cache_dir().unwrap().join("spotifast");
    let cache = Cache::new(Some(cache_dir.clone()), Some(cache_dir.clone()), Some(cache_dir.join("files")), None)?;
    let session = Session::new(session_config, Some(cache));
    session.connect(Credentials::with_access_token(st.access_token), false).await.map_err(|e| anyhow!("connect: {e}"))?;
    println!("username={} country={:?}", session.username(), session.get_user_attribute("country"));

    // Try Web API token from token_provider (keymaster) to see if API works with it
    match session.token_provider().get_token("user-read-private,playlist-read-private,user-library-read").await {
        Ok(t) => {
            println!("token_provider token len={} scopes={:?}", t.access_token.len(), t.scopes);
            let http = reqwest::Client::new();
            match http.get("https://api.spotify.com/v1/me").bearer_auth(&t.access_token).send().await {
                Ok(r) => { let s = r.status(); let b = r.text().await.unwrap_or_default(); println!("WEBAPI(token_provider): {s} {}", &b.chars().take(200).collect::<String>()); }
                Err(e) => println!("WEBAPI err {e}"),
            }
        }
        Err(e) => println!("token_provider error: {e}"),
    }

    println!("\n=== rootlist ===");
    match session.spclient().get_rootlist(0, Some(200)).await {
        Ok(bytes) => {
            let s = String::from_utf8_lossy(&bytes);
            println!("rootlist bytes={} preview={}", bytes.len(), &s.chars().take(1500).collect::<String>());
        }
        Err(e) => println!("rootlist err: {e}"),
    }

    println!("\n=== search context ===");
    match session.spclient().get_context("spotify:search:blok3").await {
        Ok(ctx) => {
            println!("context debug: {:#?}", ctx);
        }
        Err(e) => println!("search err: {e}"),
    }

    println!("\n=== collection context ===");
    let uri = format!("spotify:user:{}:collection", session.username());
    match session.spclient().get_context(&uri).await {
        Ok(ctx) => println!("collection context: {:#?}", ctx),
        Err(e) => println!("collection err: {e}"),
    }
    Ok(())
}
