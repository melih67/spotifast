//! Everything about the Soloist process: finding, starting, stopping and talking to it.
//!
//! Soloist is Spotify's official headless player. It is driven through a local WebSocket whose
//! address it writes to its data directory.

use std::path::{Path, PathBuf};
use std::process::{Command as Proc, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

use crate::model::{AudioDevice, Link, Player, QueueEntry, Repeat, Settings, Status, Track};

const INTEGRATOR: &str = "spotifast";
/// Soloist builds stop working this many days after their build date.
const BUILD_LIFETIME_DAYS: i64 = 90;

type Ws = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

pub enum LinkEvent {
    Up,
    Down,
    Frame(Value),
    Failed(String),
}

enum Control {
    Send(Value),
    Restart(Box<Settings>),
    Stop(oneshot::Sender<()>),
}

/// Handle to the background task that keeps a connection to Soloist alive.
#[derive(Clone)]
pub struct SoloistLink(mpsc::UnboundedSender<Control>);

impl SoloistLink {
    pub fn start(settings: Settings) -> (Self, mpsc::UnboundedReceiver<LinkEvent>) {
        let (ctl_tx, ctl_rx) = mpsc::unbounded_channel();
        let (evt_tx, evt_rx) = mpsc::unbounded_channel();
        tokio::spawn(run(settings, ctl_rx, evt_tx));
        (Self(ctl_tx), evt_rx)
    }

    pub fn command(&self, name: &str, mut args: Value) {
        args["type"] = "command".into();
        args["command"] = name.into();
        let _ = self.0.send(Control::Send(args));
    }

    pub fn restart(&self, settings: Settings) {
        let _ = self.0.send(Control::Restart(Box::new(settings)));
    }

    pub async fn stop(&self) {
        let (tx, rx) = oneshot::channel();
        if self.0.send(Control::Stop(tx)).is_ok() {
            let _ = rx.await;
        }
    }
}

async fn run(
    mut settings: Settings,
    mut ctl: mpsc::UnboundedReceiver<Control>,
    events: mpsc::UnboundedSender<LinkEvent>,
) {
    let mut failures = 0u32;
    'connect: loop {
        let ws = match connect_or_spawn(&settings).await {
            Ok(ws) => ws,
            Err(e) => {
                log::error!("audio engine: {e:#}");
                let _ = events.send(LinkEvent::Failed(format!("{e}")));
                failures += 1;
                let retry = tokio::time::sleep(Duration::from_secs(2 << failures.min(4)));
                tokio::pin!(retry);
                loop {
                    tokio::select! {
                        _ = &mut retry => continue 'connect,
                        c = ctl.recv() => match c {
                            Some(Control::Send(_)) => {}
                            Some(Control::Restart(s)) => { settings = *s; continue 'connect }
                            Some(Control::Stop(done)) => { let _ = done.send(()); return }
                            None => return,
                        }
                    }
                }
            }
        };
        failures = 0;
        let _ = events.send(LinkEvent::Up);
        let (mut sink, mut stream) = ws.split();
        loop {
            tokio::select! {
                msg = stream.next() => match msg {
                    Some(Ok(Message::Text(t))) => {
                        if let Ok(v) = serde_json::from_str(t.as_str()) {
                            let _ = events.send(LinkEvent::Frame(v));
                        }
                    }
                    Some(Ok(Message::Ping(p))) => { let _ = sink.send(Message::Pong(p)).await; }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                        log::warn!("lost the connection to Soloist, reconnecting");
                        let _ = events.send(LinkEvent::Down);
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        continue 'connect;
                    }
                    Some(Ok(_)) => {}
                },
                c = ctl.recv() => match c {
                    Some(Control::Send(v)) => {
                        if let Err(e) = sink.send(Message::Text(v.to_string().into())).await {
                            log::warn!("soloist command failed: {e}");
                        }
                    }
                    Some(Control::Restart(s)) => {
                        settings = *s;
                        let _ = events.send(LinkEvent::Down);
                        terminate().await;
                        continue 'connect;
                    }
                    Some(Control::Stop(done)) => {
                        if is_ours() {
                            terminate().await;
                        }
                        let _ = done.send(());
                        return;
                    }
                    None => return,
                }
            }
        }
    }
}

// ───────────── process ─────────────

pub fn binary() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    candidates.extend(std::env::var_os("SPOTIFAST_SOLOIST_BIN").map(PathBuf::from));
    candidates.extend(dirs::data_local_dir().map(|d| d.join("spotifast/bin/soloist")));
    candidates.extend(dirs::home_dir().map(|h| h.join(".local/bin/soloist")));
    candidates.push("/usr/local/bin/soloist".into());
    candidates.into_iter().find(|p| p.is_file())
}

fn data_dir() -> Option<PathBuf> {
    match std::env::var("STATE_DIRECTORY") {
        Ok(d) if !d.is_empty() => d.split(':').next().map(PathBuf::from),
        _ => dirs::data_local_dir().map(|d| d.join("soloist")),
    }
}

/// PID of the running daemon, verified so a recycled PID is never mistaken for it.
/// Process id of the running daemon.
pub fn pid() -> Option<i32> {
    let pid: i32 = std::fs::read_to_string(data_dir()?.join("soloist.pid")).ok()?.trim().parse().ok()?;
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    exe.file_name()?.to_str()?.starts_with("soloist").then_some(pid)
}

/// Whether the running daemon was started by Spotifast (this run or an earlier one).
fn is_ours() -> bool {
    pid()
        .and_then(|p| std::fs::read(format!("/proc/{p}/cmdline")).ok())
        .is_some_and(|c| c.split(|b| *b == 0).any(|a| a == INTEGRATOR.as_bytes()))
}

/// Ask Soloist to exit and wait for it, so its session state is flushed.
async fn terminate() {
    let Some(pid) = pid() else { return };
    // SAFETY: plain signal to a process verified above to be Soloist.
    unsafe { libc::kill(pid, libc::SIGTERM) };
    for _ in 0..50 {
        // Reaps it when it is our child; harmless (ECHILD) when it is not.
        // SAFETY: a null status pointer is allowed.
        unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) };
        if !Path::new(&format!("/proc/{pid}")).exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    log::warn!("Soloist did not exit in time, killing it");
    // SAFETY: as above.
    unsafe {
        libc::kill(pid, libc::SIGKILL);
        libc::waitpid(pid, std::ptr::null_mut(), 0);
    }
}

async fn try_connect() -> Option<Ws> {
    let dir = data_dir()?;
    let addr = std::fs::read_to_string(dir.join("ws.addr")).ok()?;
    let port = std::fs::read_to_string(dir.join("ws.port")).ok()?;
    let url = format!("ws://{}:{}", addr.trim(), port.trim());
    match tokio::time::timeout(Duration::from_millis(600), connect_async(url)).await {
        Ok(Ok((ws, _))) => Some(ws),
        _ => None,
    }
}

pub fn log_path() -> PathBuf {
    crate::store::cache_dir().join("soloist.log")
}

async fn connect_or_spawn(settings: &Settings) -> Result<Ws> {
    if let Some(ws) = try_connect().await {
        log::info!("connected to the running Soloist daemon");
        return Ok(ws);
    }
    // A daemon without a reachable socket holds the data directory lock.
    if is_ours() {
        terminate().await;
    } else if pid().is_some() {
        bail!("Soloist is already running without its WebSocket API");
    }
    ensure_lossless_prefs();
    let bin = binary().ok_or_else(|| anyhow!("Soloist is not installed (see README)"))?;
    if let Some(dir) = data_dir() {
        let _ = std::fs::remove_file(dir.join("ws.port"));
        let _ = std::fs::remove_file(dir.join("ws.addr"));
    }
    let _ = std::fs::create_dir_all(crate::store::cache_dir());
    let log_file = std::fs::File::create(log_path())?;
    let mut cmd = Proc::new(&bin);
    cmd.args(["-n", &settings.device_name, "--integrator-name", INTEGRATOR, "--ws", "127.0.0.1:0"])
        .args(["--initial-volume", &settings.volume.min(100).to_string()])
        .args(["--volume-normalization", &settings.normalization])
        .stdin(Stdio::null())
        .stdout(log_file.try_clone()?)
        .stderr(log_file);
    if let Some(dev) = &settings.audio_device {
        cmd.args(["--audio-device", dev]);
    }
    if settings.exclusive_audio {
        cmd.arg("--exclusive");
    }
    let mut child = cmd.spawn().with_context(|| format!("could not start {}", bin.display()))?;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Some(ws) = try_connect().await {
            log::info!("started Soloist");
            return Ok(ws);
        }
        if let Ok(Some(status)) = child.try_wait() {
            bail!("Soloist exited at startup ({status}), see {}", log_path().display());
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    bail!("Soloist did not open its control socket, see {}", log_path().display())
}

/// First line in the daemon's log containing `needle`. Follows the daemon's stdout, so it works
/// for one we did not start too.
fn log_line(needle: &str) -> Option<String> {
    use std::io::{BufRead, BufReader};
    let target = std::fs::read_link(format!("/proc/{}/fd/1", pid()?)).ok()?;
    let file = std::fs::File::open(&target).ok().filter(|f| f.metadata().is_ok_and(|m| m.is_file()))?;
    BufReader::new(file).lines().take(400).map_while(|l| l.ok()).find(|l| l.contains(needle))
}

/// The Connect device id of the running daemon; the WebSocket API does not expose it.
pub fn device_id() -> Option<String> {
    let line = log_line("device_id=")?;
    let id: String = line.split("device_id=").nth(1)?.chars().take_while(|c| !c.is_whitespace()).collect();
    (!id.is_empty()).then_some(id)
}

/// (version, days until the build expires)
pub fn build_info() -> Option<(String, i64)> {
    let out = Proc::new(binary()?).arg("--version").stdin(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    parse_build_info(&text, chrono::Utc::now().date_naive())
}

fn parse_build_info(text: &str, today: chrono::NaiveDate) -> Option<(String, i64)> {
    let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == '(' || c == ')').collect();
    let version = words.iter().find(|w| w.split('.').count() >= 3 && w.chars().all(|c| c.is_ascii_digit() || c == '.'))?;
    let built = words.iter().find_map(|w| chrono::NaiveDate::parse_from_str(w, "%Y%m%d").ok().filter(|_| w.len() == 8))?;
    Some((version.to_string(), BUILD_LIFETIME_DAYS - (today - built).num_days()))
}

/// Output devices as (PipeWire node name, description).
pub fn audio_devices() -> Vec<AudioDevice> {
    let Ok(out) = Proc::new("pactl").args(["-f", "json", "list", "sinks"]).stdin(Stdio::null()).output() else {
        return Vec::new();
    };
    let sinks: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap_or_default();
    sinks
        .iter()
        .filter_map(|s| {
            Some(AudioDevice { id: s["name"].as_str()?.into(), name: s["description"].as_str()?.into() })
        })
        .collect()
}

/// Select lossless streaming for a fresh install.
///
/// Soloist has no option for this, but on first run it migrates the bitrate from `prefs` into
/// its playback settings. Writing the lossless value before that happens makes it stick.
fn ensure_lossless_prefs() {
    let Some(users) = data_dir().map(|d| d.join("settings/Users")) else { return };
    for entry in std::fs::read_dir(users).into_iter().flatten().flatten() {
        let prefs = entry.path().join("prefs");
        let Ok(text) = std::fs::read_to_string(&prefs) else { continue };
        if text.contains("audio.non_metered_quality_migrated_to_playback_settings=true")
            || text.contains("audio.play_bitrate_enumeration=5")
        {
            continue;
        }
        let mut lines: Vec<&str> = text
            .lines()
            .filter(|l| {
                !l.starts_with("audio.play_bitrate_enumeration=")
                    && !l.starts_with("audio.play_bitrate_non_metered_enumeration=")
                    && !l.starts_with("audio.play_bitrate_non_metered_migrated=")
            })
            .collect();
        lines.push("audio.play_bitrate_enumeration=5");
        lines.push("audio.play_bitrate_non_metered_enumeration=5");
        if crate::store::write_atomic(&prefs, (lines.join("\n") + "\n").as_bytes()).is_ok() {
            log::info!("configured Soloist for lossless audio");
        }
    }
}

// ───────────── messages ─────────────

fn name_of(entity: &Value) -> Option<&str> {
    entity.pointer("/decorations/identity/name").and_then(Value::as_str)
}

fn parse_link(entity: &Value) -> Option<Link> {
    let uri = entity["uri"].as_str().filter(|u| !u.is_empty())?;
    Some(Link { uri: uri.into(), name: name_of(entity).unwrap_or("").into() })
}

fn parse_track(item: &Value) -> Option<Track> {
    let uri = item["uri"].as_str().filter(|u| !u.is_empty())?;
    let d = &item["decorations"];
    let cover = d["visual_identity"]["cover"].as_array().and_then(|all| {
        ["xlarge", "large", "default"]
            .iter()
            .find_map(|want| all.iter().find(|c| c["size"] == *want))
            .or(all.first())
            .and_then(|c| c["url"].as_str())
    });
    let parent = &d["parent"]["entity"];
    Some(Track {
        uri: uri.into(),
        title: name_of(item).unwrap_or("Unknown title").into(),
        artists: d["creators"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let e = &c["entity"];
                Some(Link { uri: e["uri"].as_str().unwrap_or("").into(), name: name_of(e)?.into() })
            })
            .collect(),
        album: Link {
            uri: parent["uri"].as_str().unwrap_or("").into(),
            name: name_of(parent).unwrap_or("").into(),
        },
        cover: cover.map(str::to_string),
        duration_ms: d["playback"]["duration_ms"].as_u64().unwrap_or(0),
        explicit: d["playback"]["content_ratings"].as_array().is_some_and(|r| r.iter().any(|x| x == "explicit")),
        added_at: 0,
    })
}

fn parse_status(v: &Value) -> Option<Status> {
    Some(match v["status"].as_str()? {
        "playing" => Status::Playing,
        "paused" => Status::Paused,
        "buffering" => Status::Buffering,
        _ => Status::Idle,
    })
}

fn apply_position(pos: &Value, p: &mut Player) {
    if let Some(ms) = pos["position_ms"].as_u64() {
        p.position_ms = ms;
    }
    if let Some(ts) = pos["timestamp_ms"].as_i64() {
        p.timestamp_ms = ts;
    }
    if let Some(s) = pos["speed"].as_f64() {
        p.speed = s;
    }
}

fn apply_options(o: &Value, p: &mut Player) {
    if let Some(s) = o["shuffle"].as_bool() {
        p.shuffle = s;
    }
    match o["repeat"].as_str() {
        Some("context") => p.repeat = Repeat::Context,
        Some("track") => p.repeat = Repeat::Track,
        Some(_) => p.repeat = Repeat::Off,
        None => {}
    }
}

fn parse_queue(v: &Value) -> Vec<QueueEntry> {
    v["upcoming"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            Some(QueueEntry {
                uid: e["uid"].as_str().unwrap_or("").into(),
                source: e["source"].as_str().unwrap_or("context").into(),
                track: parse_track(&e["item"])?,
            })
        })
        .collect()
}

pub enum Update {
    Player,
    Queue(Vec<QueueEntry>),
    Error(String),
    Nothing,
}

/// Apply one WebSocket event to the player state.
pub fn apply(v: &Value, p: &mut Player) -> Update {
    let active = |p: &mut Player| {
        if let Some(a) = v["is_active"].as_bool() {
            p.is_active = a;
        }
    };
    match v["type"].as_str().unwrap_or("") {
        "auth_state" => {
            p.logged_in = v["logged_in"].as_bool().unwrap_or(false);
            active(p);
        }
        "playback_state" => {
            p.status = parse_status(v).unwrap_or(p.status);
            p.track = parse_track(&v["item"]).or(p.track.take());
            p.context = parse_link(&v["context"]);
            apply_position(&v["position"], p);
            if let Some(vol) = v["volume"].as_u64() {
                p.volume = vol.min(100) as u8;
            }
            active(p);
            apply_options(&v["options"], p);
            let q = &v["audio_quality"];
            if let Some(t) = q["tier"].as_str() {
                p.quality_tier = t.into();
                p.bit_depth = q["source_bit_depth"].as_u64().map(|d| d as u8);
            }
        }
        "track_changed" => {
            let Some(t) = parse_track(&v["item"]) else { return Update::Nothing };
            // Metadata refinements of the current track arrive here too; only a different
            // track restarts the clock.
            if p.track.as_ref().is_none_or(|old| old.uri != t.uri) {
                p.position_ms = 0;
                p.timestamp_ms = chrono::Utc::now().timestamp_millis();
            }
            p.track = Some(t);
        }
        "playback_changed" => {
            let Some(s) = parse_status(v) else { return Update::Nothing };
            p.position_ms = p.live_position_ms();
            p.timestamp_ms = chrono::Utc::now().timestamp_millis();
            p.speed = if s == Status::Playing { 1.0 } else { 0.0 };
            p.status = s;
        }
        "volume_changed" => match v["volume"].as_u64() {
            Some(vol) => p.volume = vol.min(100) as u8,
            None => return Update::Nothing,
        },
        "device_changed" => active(p),
        "context_changed" => p.context = parse_link(&v["context"]),
        "options_changed" => apply_options(&v["options"], p),
        "position_sync" => apply_position(&v["position"], p),
        "queue_changed" => return Update::Queue(parse_queue(v)),
        "error" => return Update::Error(v["message"].as_str().unwrap_or("unknown error").into()),
        _ => return Update::Nothing,
    }
    Update::Player
}

pub fn repeat_commands(mode: Repeat) -> [(&'static str, Value); 2] {
    let (track, context) = (mode == Repeat::Track, mode == Repeat::Context);
    [
        ("set_repeat_track", json!({ "enabled": track })),
        ("set_repeat_context", json!({ "enabled": context })),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(uri: &str, pos: u64) -> Value {
        json!({"type": "playback_state", "status": "playing",
            "item": {"uri": uri, "decorations": {"identity": {"name": "T"}, "playback": {"duration_ms": 200000}}},
            "context": {"uri": "spotify:playlist:x", "decorations": {"identity": {"name": "P"}}},
            "audio_quality": {"tier": "lossless", "source_bit_depth": 24},
            "position": {"position_ms": pos, "timestamp_ms": 1, "speed": 0.0},
            "volume": 55, "is_active": true, "options": {"shuffle": true, "repeat": "track"}})
    }

    #[test]
    fn playback_state_is_applied() {
        let mut p = Player::default();
        assert!(matches!(apply(&state("spotify:track:a", 5000), &mut p), Update::Player));
        assert_eq!(p.status, Status::Playing);
        assert_eq!(p.volume, 55);
        assert_eq!(p.repeat, Repeat::Track);
        assert!(p.shuffle && p.is_lossless());
        assert_eq!(p.quality_short(), "Lossless 24-bit");
        assert_eq!(p.context.unwrap().name, "P");
    }

    #[test]
    fn same_track_keeps_its_position() {
        let mut p = Player::default();
        apply(&state("spotify:track:a", 5000), &mut p);
        apply(&json!({"type": "track_changed", "item": {"uri": "spotify:track:a", "decorations": {}}}), &mut p);
        assert_eq!(p.position_ms, 5000);
        apply(&json!({"type": "track_changed", "item": {"uri": "spotify:track:b", "decorations": {}}}), &mut p);
        assert_eq!(p.position_ms, 0);
    }

    #[test]
    fn build_expiry() {
        let day = chrono::NaiveDate::from_ymd_opt(2027, 1, 3).unwrap();
        let text = "soloist 2.1.1.10 build 1798092070 (20261224) (gf827bc67b2) (linux/x86_64)";
        assert_eq!(parse_build_info(text, day), Some(("2.1.1.10".into(), 80)));
        assert_eq!(parse_build_info("nonsense", day), None);
    }
}
