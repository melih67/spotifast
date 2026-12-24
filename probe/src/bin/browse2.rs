use std::time::{SystemTime, UNIX_EPOCH};
use anyhow::{Result, anyhow};
use librespot::core::{authentication::Credentials, cache::Cache, config::SessionConfig, session::Session};
use librespot::core::SpotifyUri;
use librespot::metadata::{Metadata, Playlist, Track};
use serde::Deserialize;

#[derive(Deserialize)]
struct StoredTokens { access_token: String, #[allow(dead_code)] refresh_token: String, expires_at: u64 }

#[tokio::main]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let st: StoredTokens = serde_json::from_slice(&std::fs::read(dirs::config_dir().unwrap().join("spotifast/tokens.json"))?)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    println!("token expires in {}s", st.expires_at.saturating_sub(now));
    let cache_dir = dirs::cache_dir().unwrap().join("spotifast");
    let cache = Cache::new(Some(cache_dir.clone()), Some(cache_dir.clone()), Some(cache_dir.join("files")), None)?;
    let session = Session::new(SessionConfig::default(), Some(cache));
    session.connect(Credentials::with_access_token(st.access_token), false).await.map_err(|e| anyhow!("connect: {e}"))?;
    let user = session.username();
    println!("user={user}");

    println!("\n=== rootlist json ===");
    let endpoint = format!("/playlist/v2/user/{user}/rootlist?decorate=revision,attributes,length,owner,capabilities,status_code&from=0&length=200");
    match session.spclient().request_as_json(&reqwest::Method::GET, &endpoint, None, None).await {
        Ok(bytes) => { let s=String::from_utf8_lossy(&bytes); println!("len={} preview={}", bytes.len(), &s.chars().take(1200).collect::<String>()); }
        Err(e) => println!("json rootlist err: {e}"),
    }

    println!("\n=== rootlist protobuf decode attempt ===");
    // just reuse get_rootlist and inspect first 100 bytes hex
    if let Ok(b) = session.spclient().get_rootlist(0, Some(200)).await {
        println!("len={} first64={:02x?}", b.len(), &b[..b.len().min(64)]);
    }

    println!("\n=== search context pages ===");
    if let Ok(ctx) = session.spclient().get_context("spotify:search:blok3").await {
        println!("pages={} uri={:?}", ctx.pages.len(), ctx.uri);
        for (i,p) in ctx.pages.iter().enumerate() {
            println!("page {i}: tracks={} metadata={:?}", p.tracks.len(), p.metadata);
            for t in p.tracks.iter().take(3) { println!("  track uri={:?} meta={:?}", t.uri, t.metadata); }
        }
    }

    println!("\n=== playlist get ===");
    let pl_uri = "spotify:playlist:37i9dQZF1E8Ley0ZWyBnoK";
    match Playlist::get(&session, &SpotifyUri::from_uri(pl_uri)?).await {
        Ok(pl) => {
            println!("name={:?} desc={:?} tracks={} len={:?}", pl.name(), pl.attributes.description, pl.tracks().len(), pl.length);
            println!("picture={} picture_sizes={:?}", pl.attributes.picture.len(), pl.attributes.picture_sizes.0.iter().map(|p| (p.target_name.clone(), p.url.clone())).collect::<Vec<_>>());
            let uris: Vec<_> = pl.tracks().take(2).cloned().collect();
            for uri in uris {
                match Track::get(&session, &uri).await {
                    Ok(t) => println!("TRACK {} | {} | artists={:?} | album={} | dur={} | explicit={} | covers={:?}", uri.to_uri()?, t.name, t.artists.0.iter().map(|a| a.name.clone()).collect::<Vec<_>>(), t.album.name, t.duration, t.is_explicit, t.album.covers.0.iter().map(|i| (i.width, i.height, i.id.to_base16().unwrap_or_default())).collect::<Vec<_>>()),
                    Err(e) => println!("track err: {e}"),
                }
            }
        }
        Err(e) => println!("playlist err: {e}"),
    }

    println!("\n=== playlist context ===");
    if let Ok(ctx) = session.spclient().get_context(pl_uri).await {
        println!("pages={} meta={:?}", ctx.pages.len(), ctx.metadata);
        for p in ctx.pages.iter() {
            println!("page meta={:?} tracks={}", p.metadata, p.tracks.len());
            for t in p.tracks.iter().take(2) { println!("  uri={:?} meta_keys={:?}", t.uri, t.metadata.keys().collect::<Vec<_>>()); }
        }
    }
    Ok(())
}
