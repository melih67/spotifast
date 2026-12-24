//! Diagnostic: what a remote control can see. Read-only; prints no names, ids or tokens.
use anyhow::{Result, anyhow};
use futures_util::StreamExt;
use librespot_core::{authentication::Credentials, cache::Cache, config::SessionConfig, session::Session, dealer::protocol::Message as DealerMessage};
use librespot_protocol::connect::{Capabilities, Cluster, ClusterUpdate, Device, DeviceInfo, MemberType, PutStateReason, PutStateRequest};
use protobuf::{Message, MessageField};
use reqwest::Method;

fn show(tag: &str, c: &Cluster) {
    let p = &c.player_state;
    println!("{tag}: active={} devices={:?}", !c.active_device_id.is_empty(),
        c.device.values().map(|d| (format!("{:?}", d.device_type), d.can_play, d.volume, d.capabilities.is_controllable, d.capabilities.hidden)).collect::<Vec<_>>());
    println!("   playing={} paused={} pos={} ts={} dur={} speed={} next={} prev={} opts={}/{}/{}", p.is_playing, p.is_paused,
        p.position_as_of_timestamp, p.timestamp, p.duration, p.playback_speed, p.next_tracks.len(), p.prev_tracks.len(),
        p.options.shuffling_context, p.options.repeating_context, p.options.repeating_track);
    println!("   track metadata keys={:?}", p.track.metadata.keys().collect::<Vec<_>>());
    println!("   next[0] keys={:?} provider={:?}", p.next_tracks.first().map(|t| t.metadata.keys().collect::<Vec<_>>()), p.next_tracks.first().map(|t| &t.provider));
}

#[tokio::main]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(dirs::config_dir().unwrap().join("spotifast/tokens.json"))?)?;
    let cache = Cache::new(Some(std::env::temp_dir().join("spotifast-probe")), None::<std::path::PathBuf>, None, None)?;
    let session = Session::new(SessionConfig::default(), Some(cache));
    let mut ids = session.dealer().listen_for("hm://pusher/v1/connections/", |m: DealerMessage| {
        Ok(m.headers.get("Spotify-Connection-Id").cloned().unwrap_or_default())
    }).map_err(|e| anyhow!("{e}"))?;
    let mut updates = session.dealer().listen_for("hm://connect-state/v1/cluster", |m: DealerMessage| {
        librespot_core::dealer::protocol::Message::from_raw::<ClusterUpdate>(m)
    }).map_err(|e| anyhow!("{e}"))?;
    session.connect(Credentials::with_access_token(v["access_token"].as_str().unwrap()), false).await.map_err(|e| anyhow!("connect: {e}"))?;
    session.dealer().start().await.map_err(|e| anyhow!("dealer: {e}"))?;
    let id = tokio::time::timeout(std::time::Duration::from_secs(10), ids.next()).await?.ok_or(anyhow!("no id"))?.map_err(|e| anyhow!("{e}"))?;
    println!("connection id: {} chars", id.len());
    session.set_connection_id(&id);
    let request = PutStateRequest {
        member_type: MemberType::CONNECT_STATE.into(),
        put_state_reason: PutStateReason::NEW_DEVICE.into(),
        device: MessageField::some(Device {
            device_info: MessageField::some(DeviceInfo {
                name: "Spotifast remote".into(), device_id: session.device_id().into(), can_play: false,
                capabilities: MessageField::some(Capabilities { can_be_player: false, hidden: true, is_observable: true, needs_full_player_state: true, supported_types: vec!["audio/track".into()], ..Default::default() }),
                ..Default::default() }),
            ..Default::default() }),
        ..Default::default()
    };
    let bytes = session.spclient().put_connect_state_request(&request).await.map_err(|e| anyhow!("put: {e}"))?;
    let cluster = Cluster::parse_from_bytes(&bytes)?;
    show("initial", &cluster);
    let track = cluster.player_state.track.uri.rsplit(':').next().unwrap_or("").to_string();
    for ep in [format!("/audio-attributes/v1/audio-analysis/{track}?format=json"), format!("/audio-attributes/v1/audio-features/{track}?format=json")] {
        match session.spclient().request_as_json(&Method::GET, &ep, None, None).await {
            Ok(b) => { let j: serde_json::Value = serde_json::from_slice(&b).unwrap_or_default();
                println!("{} -> {} bytes, keys {:?}, segments {:?}", &ep[..34], b.len(), j.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()), j["segments"].as_array().map(|a| (a.len(), a.get(5).cloned()))) }
            Err(e) => println!("{} -> {e}", &ep[..34]),
        }
    }
    if let Ok(Some(Ok(u))) = tokio::time::timeout(std::time::Duration::from_secs(12), updates.next()).await { show("update", &u.cluster) } else { println!("no update within 12 s") }
    let _ = session.spclient().delete_connect_state_request().await;
    Ok(())
}
