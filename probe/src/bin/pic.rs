use anyhow::{Result, anyhow};
use librespot::core::{authentication::Credentials, config::SessionConfig, session::Session, SpotifyUri};
use librespot::metadata::{Metadata, Playlist};
use serde::Deserialize;
#[derive(Deserialize)] struct StoredTokens { access_token: String, refresh_token: String, expires_at: u64 }
#[tokio::main]
async fn main() -> Result<()> {
    let st: StoredTokens = serde_json::from_slice(&std::fs::read(dirs::config_dir().unwrap().join("spotifast/tokens.json"))?)?;
    let session = Session::new(SessionConfig::default(), None);
    session.connect(Credentials::with_access_token(st.access_token), false).await.map_err(|e| anyhow!("connect: {e}"))?;
    for arg in std::env::args().skip(1) {
        let pl = Playlist::get(&session, &SpotifyUri::from_uri(&arg)?).await.map_err(|e| anyhow!("get: {e}"))?;
        let pic = &pl.attributes.picture;
        println!("{} name={:?} pic_len={} head={:02x?} sizes={:?}", arg, pl.attributes.name, pic.len(), &pic[..pic.len().min(16)], pl.attributes.picture_sizes.0.iter().map(|p|(&p.target_name,&p.url)).collect::<Vec<_>>());
        if pic.len() > 4 {
            std::fs::write(format!("/tmp/opencode/pic-{}.bin", arg.rsplit(':').next().unwrap()), pic)?;
        }
    }
    Ok(())
}
