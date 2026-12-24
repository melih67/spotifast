//! Diagnostic: asks the local Soloist device to play a context starting at a given track,
//! using the same connect-state command the official remotes send.
use anyhow::{Result, anyhow};
use librespot::core::{authentication::Credentials, cache::Cache, config::SessionConfig, session::Session};
use reqwest::Method;

#[tokio::main]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let a: Vec<String> = std::env::args().collect();
    let (device, context, track) = (&a[1], &a[2], &a[3]);
    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dirs::config_dir().unwrap().join("spotifast/tokens.json"))?)?;
    let cache = Cache::new(Some(std::env::temp_dir().join("spotifast-probe")), None::<std::path::PathBuf>, None, None)?;
    let session = Session::new(SessionConfig::default(), Some(cache));
    match v["access_token"].as_str() {
        Some(t) if session.connect(Credentials::with_access_token(t), false).await.is_ok() => {}
        _ => return Err(anyhow!("connect failed (token expired?)")),
    }
    let me = session.device_id().to_string();
    let body = serde_json::json!({"command": {
        "endpoint": "play",
        "context": {"uri": context, "url": format!("context://{context}"), "metadata": {}},
        "play_origin": {"feature_identifier": "playlist", "feature_version": "spotifast"},
        "options": {"skip_to": {"track_uri": track}, "player_options_override": {}, "license": "premium"},
        "logging_params": {}
    }});
    for from in [me.as_str(), device.as_str()] {
        let ep = format!("/connect-state/v1/player/command/from/{from}/to/{device}");
        let r = session
            .spclient()
            .request_as_json(&Method::POST, &ep, None, Some(&body.to_string()))
            .await;
        match r {
            Ok(b) => { println!("ok (from self={}): {}", from == me, String::from_utf8_lossy(&b)); return Ok(()); }
            Err(e) => println!("err (from self={}): {e}", from == me),
        }
    }
    Ok(())
}
