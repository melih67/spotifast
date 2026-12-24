use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as ProcCommand, Stdio};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

use crate::api::{self, SpotifyApi};
use crate::model::{
    Command, Event, NowPlaying, PlaylistSummary, PlayerSnapshot, QueueEntry, Settings,
};
use crate::model::Event as Ev;

type EventTx = std::sync::mpsc::Sender<Event>;
type Wake = Arc<dyn Fn() + Send + Sync>;
type WsSink = futures_util::stream::SplitSink<WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>, Message>;

pub struct EngineHandle {
    cmd_tx: tokio::sync::mpsc::UnboundedSender<Command>,
}

impl EngineHandle {
    pub fn send(&self, cmd: Command) {
        let _ = self.cmd_tx.send(cmd);
    }
}

/// Starts the background engine thread and returns a command handle plus an event receiver.
pub fn spawn(settings: Settings, wake: impl Fn() + Send + Sync + 'static) -> (EngineHandle, std::sync::mpsc::Receiver<Event>) {
    let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let (evt_tx, evt_rx) = std::sync::mpsc::channel();
    let wake: Wake = Arc::new(wake);
    std::thread::Builder::new()
        .name("spotifast-engine".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = evt_tx.send(Ev::Toast { text: format!("Failed to start runtime: {e}"), error: true });
                    return;
                }
            };
            rt.block_on(async move {
                if let Err(e) = run_engine(settings, cmd_rx, evt_tx.clone(), wake.clone()).await {
                    log::error!("engine stopped: {e:#}");
                    emit(&evt_tx, &wake, Ev::Toast { text: format!("Playback engine error: {e}"), error: true });
                }
            });
        })
        .expect("spawn engine thread");
    (EngineHandle { cmd_tx }, evt_rx)
}

fn emit(tx: &EventTx, wake: &Wake, ev: Event) {
    let _ = tx.send(ev);
    wake();
}

fn send_toast(tx: &EventTx, wake: &Wake, text: impl Into<String>, error: bool) {
    emit(tx, wake, Event::Toast { text: text.into(), error });
}

fn soloist_bin() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("SPOTIFAST_SOLOIST_BIN") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(d) = dirs::data_local_dir() {
        candidates.push(d.join("spotifast/bin/soloist"));
    }
    if let Some(h) = dirs::home_dir() {
        candidates.push(h.join(".local/bin/soloist"));
    }
    candidates.push(PathBuf::from("/usr/local/bin/soloist"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("soloist"));
            candidates.push(dir.join("../../../vendor/soloist/soloist"));
            candidates.push(dir.join("../../vendor/soloist/soloist"));
        }
    }
    candidates.into_iter().find(|p| p.exists())
}

fn soloist_data_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("STATE_DIRECTORY") {
        if !d.is_empty() {
            return Some(PathBuf::from(d.split(':').next().unwrap_or(&d)));
        }
    }
    dirs::data_local_dir().map(|d| d.join("soloist"))
}

fn ws_url_from_files() -> Option<String> {
    let dir = soloist_data_dir()?;
    let addr = std::fs::read_to_string(dir.join("ws.addr")).ok()?;
    let port = std::fs::read_to_string(dir.join("ws.port")).ok()?;
    let addr = addr.trim();
    let port = port.trim();
    if addr.is_empty() || port.is_empty() {
        return None;
    }
    Some(format!("ws://{addr}:{port}"))
}

async fn try_connect(timeout: Duration) -> Option<WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>> {
    let url = ws_url_from_files()?;
    match tokio::time::timeout(timeout, connect_async(url.as_str())).await {
        Ok(Ok((ws, _))) => Some(ws),
        _ => None,
    }
}

async fn connect_or_spawn_soloist(
    settings: &Settings,
    child_slot: &mut Option<Child>,
    evt_tx: &EventTx,
    wake: &Wake,
) -> Result<WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>> {
    // Reuse a running Soloist if its WebSocket API is reachable.
    if let Some(ws) = try_connect(Duration::from_millis(600)).await {
        log::info!("connected to existing Soloist daemon");
        return Ok(ws);
    }
    // If we still hold a child that died, clear it.
    if let Some(c) = child_slot.as_mut() {
        if let Ok(Some(_)) = c.try_wait() {
            *child_slot = None;
        }
    }
    api::ensure_lossless_prefs();
    let bin = soloist_bin().ok_or_else(|| {
        anyhow!("Soloist binary not found. Install it at ~/.local/share/spotifast/bin/soloist or set SPOTIFAST_SOLOIST_BIN")
    })?;
    if let Some(dir) = soloist_data_dir() {
        let _ = std::fs::remove_file(dir.join("ws.port"));
        let _ = std::fs::remove_file(dir.join("ws.addr"));
    }
    let log_path = dirs::cache_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("spotifast");
    let _ = std::fs::create_dir_all(&log_path);
    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path.join("soloist.log"))
        .ok();
    let mut cmd = ProcCommand::new(&bin);
    cmd.arg("-n")
        .arg(&settings.device_name)
        .arg("--integrator-name")
        .arg("spotifast")
        .arg("--ws")
        .arg("127.0.0.1:0")
        .arg("--initial-volume")
        .arg(settings.volume.min(100).to_string())
        .arg("--volume-normalization")
        .arg(&settings.normalization)
        .stdin(Stdio::null());
    if let Some(f) = log_file {
        let f2 = f.try_clone().ok();
        cmd.stdout(Stdio::from(f));
        if let Some(f2) = f2 {
            cmd.stderr(Stdio::from(f2));
        }
    } else {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    let child = cmd.spawn().with_context(|| format!("spawn Soloist at {}", bin.display()))?;
    *child_slot = Some(child);
    for _ in 0..80 {
        tokio::time::sleep(Duration::from_millis(150)).await;
        if let Some(ws) = try_connect(Duration::from_millis(500)).await {
            log::info!("started Soloist daemon");
            return Ok(ws);
        }
    }
    send_toast(evt_tx, wake, "Could not connect to the Soloist audio engine (see ~/.cache/spotifast/soloist.log)", true);
    Err(anyhow!("timed out waiting for Soloist WebSocket API"))
}

#[derive(Serialize, Deserialize)]
struct LibraryCache {
    username: String,
    playlists: Vec<PlaylistSummary>,
}

fn library_cache_path() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("spotifast")
        .join("library.json")
}

fn save_library_cache(username: &str, playlists: &[PlaylistSummary]) {
    let p = library_cache_path();
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let cache = LibraryCache { username: username.to_string(), playlists: playlists.to_vec() };
    if let Ok(bytes) = serde_json::to_vec(&cache) {
        let _ = std::fs::write(p, bytes);
    }
}

fn load_library_cache() -> Option<LibraryCache> {
    let bytes = std::fs::read(library_cache_path()).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn spawn_library_load(api: Arc<SpotifyApi>, evt_tx: EventTx, wake: Wake) {
    tokio::spawn(async move {
        match api.load_library().await {
            Ok(playlists) => {
                save_library_cache(&api.username, &playlists);
                emit(&evt_tx, &wake, Event::Library { playlists, username: api.username.clone() });
            }
            Err(e) => {
                log::warn!("library load failed: {e:#}");
                send_toast(&evt_tx, &wake, format!("Could not refresh your library: {e}"), true);
            }
        }
        // Liked songs load after the library so we don't flood the metadata endpoint.
        match api.load_liked().await {
            Ok(data) => {
                api::save_liked_cache(&data);
                emit(&evt_tx, &wake, Event::Playlist(data));
            }
            Err(e) => log::warn!("liked songs load failed: {e:#}"),
        }
    });
}

fn spawn_liked_load(api: Arc<SpotifyApi>, evt_tx: EventTx, wake: Wake) {
    tokio::spawn(async move {
        match api.load_liked().await {
            Ok(data) => {
                api::save_liked_cache(&data);
                emit(&evt_tx, &wake, Event::Playlist(data));
            }
            Err(e) => log::warn!("liked songs load failed: {e:#}"),
        }
    });
}

async fn send_json(sink: &mut WsSink, v: Value) -> Result<(), String> {
    sink.send(Message::Text(v.to_string().into()))
        .await
        .map_err(|e| format!("websocket send failed: {e}"))
}

async fn send_cmd(sink: &mut WsSink, command: &str, extra: Value) -> Result<(), String> {
    let mut obj = json!({"type": "command", "command": command});
    if let (Some(target), Some(src)) = (obj.as_object_mut(), extra.as_object()) {
        for (k, v) in src {
            target.insert(k.clone(), v.clone());
        }
    }
    send_json(sink, obj).await
}

fn parse_item(item: &Value) -> Option<NowPlaying> {
    let uri = item.get("uri")?.as_str()?.to_string();
    if uri.is_empty() {
        return None;
    }
    let title = item
        .pointer("/decorations/identity/name")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown")
        .to_string();
    let mut artists = Vec::new();
    if let Some(creators) = item.pointer("/decorations/creators").and_then(|v| v.as_array()) {
        for c in creators {
            if let Some(name) = c.pointer("/entity/decorations/identity/name").and_then(|v| v.as_str()) {
                artists.push(name.to_string());
            }
        }
    }
    let album = item
        .pointer("/decorations/parent/entity/decorations/identity/name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let cover_url = item
        .pointer("/decorations/visual_identity/cover")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            let find_size = |want: &str| {
                arr.iter()
                    .find(|c| c.get("size").and_then(|s| s.as_str()) == Some(want))
                    .and_then(|c| c.get("url").and_then(|u| u.as_str()))
                    .map(|s| s.to_string())
            };
            find_size("large").or_else(|| find_size("xlarge")).or_else(|| find_size("default")).or_else(|| {
                arr.first().and_then(|c| c.get("url").and_then(|u| u.as_str())).map(|s| s.to_string())
            })
        });
    let duration_ms = item
        .pointer("/decorations/playback/duration_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    Some(NowPlaying {
        uri,
        title,
        artists: if artists.is_empty() { "Unknown artist".into() } else { artists.join(", ") },
        album,
        cover_url,
        duration_ms,
    })
}

fn context_name(v: &Value, ptr: &str) -> Option<String> {
    v.pointer(ptr)
        .and_then(|c| c.pointer("/decorations/identity/name"))
        .and_then(|n| n.as_str())
        .map(|s| s.to_string())
}

fn apply_position(pos: &Value, snap: &mut PlayerSnapshot) {
    if let Some(ms) = pos.get("position_ms").and_then(|v| v.as_u64()) {
        snap.position_ms = ms;
    }
    if let Some(ts) = pos.get("timestamp_ms").and_then(|v| v.as_i64()) {
        snap.timestamp_ms = ts;
    }
    if let Some(sp) = pos.get("speed").and_then(|v| v.as_f64()) {
        snap.speed = sp;
    }
}

fn apply_options(opts: &Value, snap: &mut PlayerSnapshot) {
    if let Some(sh) = opts.get("shuffle").and_then(|v| v.as_bool()) {
        snap.shuffle = sh;
    }
    if let Some(r) = opts.get("repeat").and_then(|v| v.as_str()) {
        snap.repeat = r.to_string();
    }
}

fn apply_quality(q: &Value, snap: &mut PlayerSnapshot) {
    if let Some(t) = q.get("tier").and_then(|v| v.as_str()) {
        snap.quality_tier = t.to_string();
    }
    snap.source_bit_depth = q
        .get("source_bit_depth")
        .and_then(|v| v.as_u64())
        .map(|d| d as u8);
}

fn parse_queue(v: &Value) -> Vec<QueueEntry> {
    let mut out = Vec::new();
    if let Some(arr) = v.get("upcoming").and_then(|v| v.as_array()) {
        for entry in arr {
            let Some(item) = entry.get("item") else { continue };
            let Some(np) = parse_item(item) else { continue };
            out.push(QueueEntry {
                uri: np.uri,
                title: np.title,
                artists: np.artists,
                cover_url: np.cover_url,
            });
        }
    }
    out
}

fn handle_ws_message(
    text: &str,
    player: &mut PlayerSnapshot,
    evt_tx: &EventTx,
    wake: &Wake,
    activate_if_needed: &mut bool,
    sink_tx: &tokio::sync::mpsc::UnboundedSender<String>,
) {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return };
    let Some(kind) = v.get("type").and_then(|t| t.as_str()) else { return };
    let mut changed = false;
    match kind {
        "auth_state" => {
            player.logged_in = v.get("logged_in").and_then(|b| b.as_bool()).unwrap_or(false);
            player.is_active = v.get("is_active").and_then(|b| b.as_bool()).unwrap_or(false);
            if let Some(n) = v.get("device_name").and_then(|s| s.as_str()) {
                player.device_name = n.to_string();
            }
            if player.logged_in && !player.is_active && *activate_if_needed {
                *activate_if_needed = false;
                let _ = sink_tx.send(json!({"type":"command","command":"activate"}).to_string());
            }
            changed = true;
        }
        "playback_state" => {
            if let Some(st) = v.get("status").and_then(|s| s.as_str()) {
                player.status = st.to_string();
            }
            if let Some(item) = v.get("item") {
                if let Some(np) = parse_item(item) {
                    player.track = Some(np);
                }
            }
            player.context_name = context_name(&v, "/context");
            if let Some(pos) = v.get("position") {
                apply_position(pos, player);
            }
            if let Some(vol) = v.get("volume").and_then(|x| x.as_u64()) {
                player.volume = vol.min(100) as u8;
            }
            if let Some(a) = v.get("is_active").and_then(|b| b.as_bool()) {
                player.is_active = a;
            }
            if let Some(o) = v.get("options") {
                apply_options(o, player);
            }
            if let Some(q) = v.get("audio_quality") {
                apply_quality(q, player);
            }
            changed = true;
        }
        "track_changed" => {
            if let Some(item) = v.get("item") {
                if let Some(np) = parse_item(item) {
                    player.track = Some(np);
                    player.position_ms = 0;
                    player.timestamp_ms = chrono::Utc::now().timestamp_millis();
                    changed = true;
                }
            }
        }
        "playback_changed" => {
            if let Some(st) = v.get("status").and_then(|s| s.as_str()) {
                player.status = st.to_string();
                if st == "playing" {
                    player.timestamp_ms = chrono::Utc::now().timestamp_millis();
                    if player.speed == 0.0 {
                        player.speed = 1.0;
                    }
                } else {
                    player.position_ms = player.live_position_ms();
                    player.speed = 0.0;
                }
                changed = true;
            }
        }
        "volume_changed" => {
            if let Some(vol) = v.get("volume").and_then(|x| x.as_u64()) {
                player.volume = vol.min(100) as u8;
                changed = true;
            }
        }
        "device_changed" => {
            if let Some(a) = v.get("is_active").and_then(|b| b.as_bool()) {
                player.is_active = a;
            }
            if let Some(n) = v.get("device_name").and_then(|s| s.as_str()) {
                player.device_name = n.to_string();
            }
            changed = true;
        }
        "context_changed" => {
            player.context_name = context_name(&v, "/context");
            changed = true;
        }
        "options_changed" => {
            if let Some(o) = v.get("options") {
                apply_options(o, player);
                changed = true;
            }
        }
        "position_sync" => {
            if let Some(pos) = v.get("position") {
                apply_position(pos, player);
                changed = true;
            }
        }
        "queue_changed" => {
            let entries = parse_queue(&v);
            emit(evt_tx, wake, Event::Queue(entries));
        }
        "error" => {
            let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("unknown error");
            send_toast(evt_tx, wake, format!("Playback: {msg}"), true);
        }
        _ => {}
    }
    if changed {
        emit(evt_tx, wake, Event::Player(player.clone()));
    }
}

async fn run_engine(
    settings: Settings,
    mut cmd_rx: UnboundedReceiver<Command>,
    evt_tx: EventTx,
    wake: Wake,
) -> Result<()> {
    // 1. Soloist audio engine
    let mut child: Option<Child> = None;
    let ws = connect_or_spawn_soloist(&settings, &mut child, &evt_tx, &wake).await?;
    let (mut sink, mut stream) = ws.split();
    let (sink_tx, mut sink_rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    emit(&evt_tx, &wake, Event::Player(PlayerSnapshot::default()));

    // 2. Metadata session (librespot SpClient, no playback)
    let mut api: Option<Arc<SpotifyApi>> = None;
    if let Some(cache) = load_library_cache() {
        emit(&evt_tx, &wake, Event::Library { playlists: cache.playlists, username: cache.username });
    }
    if let Some(cached) = api::load_liked_cache() {
        emit(&evt_tx, &wake, Event::Playlist(cached));
    }
    match SpotifyApi::connect().await {
        Ok(a) => {
            let a = Arc::new(a);
            spawn_library_load(a.clone(), evt_tx.clone(), wake.clone());
            api = Some(a);
        }
        Err(e) => {
            log::warn!("metadata session failed: {e:#}");
            send_toast(&evt_tx, &wake, format!("Spotify library unavailable: {e}"), true);
        }
    }

    let mut player = PlayerSnapshot::default();
    let mut activate_if_needed = true;
    let mut last_state_request = tokio::time::Instant::now();

    // Ask for initial state.
    let _ = send_cmd(&mut sink, "get_state", json!({})).await;
    let _ = send_cmd(&mut sink, "get_queue", json!({"limit": 15})).await;
    let _ = send_cmd(&mut sink, "activate", json!({})).await;

    loop {
        tokio::select! {
            maybe_msg = stream.next() => {
                match maybe_msg {
                    Some(Ok(Message::Text(t))) => {
                        handle_ws_message(t.as_str(), &mut player, &evt_tx, &wake, &mut activate_if_needed, &sink_tx);
                    }
                    Some(Ok(Message::Ping(p))) => {
                        let _ = sink.send(Message::Pong(p)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        send_toast(&evt_tx, &wake, "Playback engine disconnected. Restart Spotifast to reconnect.", true);
                        break;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        send_toast(&evt_tx, &wake, format!("Playback engine socket error: {e}"), true);
                        break;
                    }
                }
            }
            Some(text) = sink_rx.recv() => {
                if let Err(e) = sink.send(Message::Text(text.into())).await {
                    send_toast(&evt_tx, &wake, format!("Playback command failed: {e}"), true);
                }
            }
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break };
                match cmd {
                    Command::Shutdown => {
                        if let Some(mut c) = child.take() {
                            let _ = c.kill();
                        }
                        break;
                    }
                    Command::PlayUri(uri) => {
                        let _ = send_cmd(&mut sink, "activate", json!({})).await;
                        if let Err(e) = send_cmd(&mut sink, "play", json!({"uri": uri})).await {
                            send_toast(&evt_tx, &wake, e, true);
                        }
                    }
                    Command::Resume => { let _ = send_cmd(&mut sink, "play", json!({})).await; }
                    Command::Pause => { let _ = send_cmd(&mut sink, "pause", json!({})).await; }
                    Command::Next => { let _ = send_cmd(&mut sink, "skip_next", json!({})).await; }
                    Command::Prev => { let _ = send_cmd(&mut sink, "skip_prev", json!({})).await; }
                    Command::Seek(ms) => { let _ = send_cmd(&mut sink, "seek", json!({"position_ms": ms})).await; }
                    Command::SetVolume(v) => { let _ = send_cmd(&mut sink, "set_volume", json!({"volume": v.min(100)})).await; }
                    Command::SetShuffle(on) => { let _ = send_cmd(&mut sink, "set_shuffle", json!({"enabled": on})).await; }
                    Command::SetRepeat(mode) => {
                        match mode.as_str() {
                            "context" => {
                                let _ = send_cmd(&mut sink, "set_repeat_track", json!({"enabled": false})).await;
                                let _ = send_cmd(&mut sink, "set_repeat_context", json!({"enabled": true})).await;
                            }
                            "track" => {
                                let _ = send_cmd(&mut sink, "set_repeat_context", json!({"enabled": false})).await;
                                let _ = send_cmd(&mut sink, "set_repeat_track", json!({"enabled": true})).await;
                            }
                            _ => {
                                let _ = send_cmd(&mut sink, "set_repeat_track", json!({"enabled": false})).await;
                                let _ = send_cmd(&mut sink, "set_repeat_context", json!({"enabled": false})).await;
                            }
                        }
                    }
                    Command::AddToQueue(uri) => { let _ = send_cmd(&mut sink, "add_to_queue", json!({"uri": uri})).await; }
                    Command::Activate => {
                        let _ = send_cmd(&mut sink, "activate", json!({})).await;
                        let _ = send_cmd(&mut sink, "get_state", json!({})).await;
                        let _ = send_cmd(&mut sink, "get_auth_state", json!({})).await;
                    }
                    Command::GetQueue => { let _ = send_cmd(&mut sink, "get_queue", json!({"limit": 20})).await; }
                    Command::ReloadLibrary => {
                        if let Some(a) = api.clone() {
                            spawn_library_load(a, evt_tx.clone(), wake.clone());
                        } else {
                            match SpotifyApi::connect().await {
                                Ok(a) => {
                                    let a = Arc::new(a);
                                    spawn_library_load(a.clone(), evt_tx.clone(), wake.clone());
                                    api = Some(a);
                                }
                                Err(e) => send_toast(&evt_tx, &wake, format!("Spotify library unavailable: {e}"), true),
                            }
                        }
                    }
                    Command::LoadPlaylist { uri, liked } => {
                        if liked {
                            if let Some(cached) = api::load_liked_cache() {
                                emit(&evt_tx, &wake, Event::Playlist(cached));
                            }
                        }
                        if let Some(a) = api.clone() {
                            let tx = evt_tx.clone(); let wk = wake.clone();
                            tokio::spawn(async move {
                                let res = if liked {
                                    // If the cache exists, refresh in background without blocking the UI;
                                    // otherwise fetch now.
                                    if api::load_liked_cache().is_some() {
                                        return;
                                    }
                                    a.load_liked().await
                                } else {
                                    a.load_playlist(&uri).await
                                };
                                match res {
                                    Ok(data) => {
                                        if data.is_liked {
                                            api::save_liked_cache(&data);
                                        }
                                        emit(&tx, &wk, Event::Playlist(data));
                                    }
                                    Err(e) => send_toast(&tx, &wk, format!("Could not load playlist: {e}"), true),
                                }
                            });
                        } else {
                            send_toast(&evt_tx, &wake, "Library is not connected yet", true);
                        }
                    }
                    Command::Search(q) => {
                        if let Some(a) = api.clone() {
                            let tx = evt_tx.clone(); let wk = wake.clone();
                            tokio::spawn(async move {
                                match a.search(&q).await {
                                    Ok(tracks) => emit(&tx, &wk, Event::SearchResults { query: q, tracks }),
                                    Err(e) => send_toast(&tx, &wk, format!("Search failed: {e}"), true),
                                }
                            });
                        } else {
                            send_toast(&evt_tx, &wake, "Library is not connected yet", true);
                        }
                    }
                    Command::Login => {
                        let tx = evt_tx.clone(); let wk = wake.clone();
                        send_toast(&tx, &wk, "Opening Spotify login in your browser…", false);
                        match api::interactive_login().await {
                            Ok(_) => match SpotifyApi::connect().await {
                                Ok(a) => {
                                    let a = Arc::new(a);
                                    spawn_library_load(a.clone(), evt_tx.clone(), wake.clone());
                                    api = Some(a);
                                }
                                Err(e) => send_toast(&evt_tx, &wake, format!("Spotify login failed: {e}"), true),
                            },
                            Err(e) => send_toast(&evt_tx, &wake, format!("Spotify login failed: {e}"), true),
                        }
                    }
                }
            }
            _ = tokio::time::sleep(Duration::from_secs(25)) => {
                // Periodic resync of playback state in case an event was missed.
                if last_state_request.elapsed() >= Duration::from_secs(25) {
                    let _ = send_cmd(&mut sink, "get_state", json!({})).await;
                    last_state_request = tokio::time::Instant::now();
                }
            }
        }
    }
    Ok(())
}

#[allow(dead_code)]
fn _keep_imports(_: HashMap<String, String>, _: &Path) {}
