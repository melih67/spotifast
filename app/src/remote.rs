//! Remote control: follows and steers playback on any of the account's Spotify Connect devices.
//!
//! Phones use this instead of Soloist, which Spotify does not offer for them. It takes the same
//! commands as `SoloistLink`, so the rest of the app does not care which one is behind it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use futures_util::StreamExt;
use librespot_core::dealer::protocol::Message as DealerMessage;
use librespot_protocol::connect::{
    Capabilities, Cluster, ClusterUpdate, Device, DeviceInfo, MemberType, PutStateReason, PutStateRequest,
};
use librespot_protocol::devices::DeviceType;
use protobuf::{Message, MessageField};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::api::Api;
use crate::engine::Session;
use crate::model::{AudioDevice, DeviceKind, Link, Player, QueueEntry, Repeat, Status, Track};
use crate::soloist::LinkEvent;
use crate::webplayer;

/// Queue entries to show; Spotify sends about this many
const QUEUE: usize = 50;

/// Stands for the player inside this app where a device is asked for
pub const HERE: &str = "here";

/// Whether this app controls other players instead of running its own.
pub fn enabled() -> bool {
    // The variable is for trying the phone version on a computer.
    crate::os::MOBILE || std::env::var_os("SPOTIFAST_REMOTE").is_some()
}

/// `SPOTIFAST_REMOTE=look` only watches: trying the interface then cannot disturb anyone's music.
pub fn look_only() -> bool {
    std::env::var_os("SPOTIFAST_REMOTE").is_some_and(|v| v == "look")
}

#[derive(Clone)]
pub struct RemoteLink(mpsc::UnboundedSender<(String, Value)>);

/// What the account's devices are doing.
pub struct State {
    pub player: Player,
    pub queue: Vec<QueueEntry>,
    pub devices: Vec<AudioDevice>,
    /// Device commands go to
    pub target: Option<String>,
}

impl RemoteLink {
    pub fn start(session: Session) -> (Self, mpsc::UnboundedReceiver<LinkEvent>) {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (evt_tx, evt_rx) = mpsc::unbounded_channel();
        tokio::spawn(run(session, cmd_rx, evt_tx));
        (Self(cmd_tx), evt_rx)
    }

    pub fn command(&self, name: &str, args: Value) {
        let _ = self.0.send((name.to_string(), args));
    }
}

async fn run(
    session: Session,
    mut commands: mpsc::UnboundedReceiver<(String, Value)>,
    events: mpsc::UnboundedSender<LinkEvent>,
) {
    let mut wait = 1;
    let mut view = View::default();
    loop {
        // Until the user has signed in this fails quickly; the UI shows the sign-in page meanwhile.
        if let Ok(api) = session.get().await {
            match follow(&api, &mut view, &mut commands, &events).await {
                Ok(()) => return,
                Err(e) => log::warn!("remote control: {e:#}"),
            }
            let _ = events.send(LinkEvent::Down);
            session.reset().await;
        }
        let pause = tokio::time::sleep(Duration::from_secs(wait));
        tokio::pin!(pause);
        loop {
            tokio::select! {
                _ = &mut pause => break,
                c = commands.recv() => match c {
                    // Signing in or pressing play must not wait for the next attempt.
                    Some((name, _)) if name == "reconnect" => break,
                    Some((name, args)) if name == "play_on" => {
                        view.errand = Some(view.errand(&args));
                        break;
                    }
                    Some(_) => {}
                    None => return,
                }
            }
        }
        wait = (wait * 2).min(15);
    }
}

/// Mirror playback until the connection breaks (an error) or the app closes.
async fn follow(
    api: &Api,
    view: &mut View,
    commands: &mut mpsc::UnboundedReceiver<(String, Value)>,
    events: &mpsc::UnboundedSender<LinkEvent>,
) -> Result<()> {
    let session = &api.session;
    let fail = |e: librespot_core::Error| anyhow!("{e}");
    let mut ids = session
        .dealer()
        .listen_for("hm://pusher/v1/connections/", |m: DealerMessage| {
            Ok(m.headers.get("Spotify-Connection-Id").cloned().unwrap_or_default())
        })
        .map_err(fail)?;
    let mut updates = session
        .dealer()
        .listen_for("hm://connect-state/v1/cluster", DealerMessage::from_raw::<ClusterUpdate>)
        .map_err(fail)?;
    session.dealer().start().await.map_err(fail)?;
    let _ = events.send(LinkEvent::Up);

    let mut check = tokio::time::interval(Duration::from_secs(5));
    let mut checked = chrono::Utc::now();
    loop {
        tokio::select! {
            id = ids.next() => {
                let id = id.ok_or_else(|| anyhow!("connection closed"))?.map_err(fail)?;
                session.set_connection_id(&id);
                let bytes = session.spclient().put_connect_state_request(&hello(session.device_id())).await.map_err(fail)?;
                view.show(api, Cluster::parse_from_bytes(&bytes)?, events).await;
                view.run_errand(api, events).await;
            }
            update = updates.next() => {
                let mut update = update.ok_or_else(|| anyhow!("connection closed"))?.map_err(fail)?;
                // Only the newest of several waiting updates matters.
                while let Ok(Some(next)) = tokio::time::timeout(Duration::ZERO, updates.next()).await {
                    update = next.map_err(fail)?;
                }
                view.show(api, update.cluster.unwrap_or_default(), events).await;
                view.run_errand(api, events).await;
            }
            // Not everything that is waited for announces itself.
            _ = tokio::time::sleep(Duration::from_secs(1)), if view.errand.is_some() => view.run_errand(api, events).await,
            _ = check.tick() => {
                // Phones freeze apps in the background; whatever happened meanwhile was missed.
                let now = chrono::Utc::now();
                if session.is_invalid() || (now - checked).num_seconds() > 30 {
                    return Err(anyhow!("session ended"));
                }
                checked = now;
            }
            command = commands.recv() => {
                let Some((name, args)) = command else {
                    let _ = session.spclient().delete_connect_state_request().await;
                    return Ok(());
                };
                if name == "play_on" {
                    view.errand = Some(view.errand(&args));
                    view.run_errand(api, events).await;
                    continue;
                }
                if let Err(e) = view.command(api, &name, &args).await {
                    log::warn!("{name}: {e:#}");
                    let _ = events.send(LinkEvent::Notice(e.to_string()));
                }
            }
        }
    }
}

/// Registers this app as a controller that cannot play and stays out of other apps' device lists.
fn hello(id: &str) -> PutStateRequest {
    let capabilities = Capabilities {
        hidden: true,
        is_observable: true,
        needs_full_player_state: true,
        supported_types: vec!["audio/track".into(), "audio/episode".into()],
        ..Default::default()
    };
    let info = DeviceInfo {
        name: "Spotifast".into(),
        device_id: id.into(),
        capabilities: MessageField::some(capabilities),
        ..Default::default()
    };
    PutStateRequest {
        member_type: MemberType::CONNECT_STATE.into(),
        put_state_reason: PutStateReason::NEW_DEVICE.into(),
        device: MessageField::some(Device { device_info: MessageField::some(info), ..Default::default() }),
        ..Default::default()
    }
}

#[derive(Default)]
struct View {
    cluster: Cluster,
    tracks: HashMap<String, Track>,
    /// Device the user picked while nothing was playing anywhere
    chosen: Option<String>,
    errand: Option<Errand>,
}

/// Something to play on a device that may not be there yet, like the Spotify app that is just being opened.
struct Errand {
    /// None for a phone, whichever appears
    device: Option<String>,
    /// Phones that were there before Spotify was opened; one that appears is more likely the right one.
    known: Vec<String>,
    /// Context, song and shuffle, or null to go on with what is playing
    play: Value,
    since: Instant,
    last: Option<(Step, Instant)>,
    failed: u32,
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Wait,
    Transfer(String),
    Play(String),
    Resume(String),
    Done(String),
}

impl View {
    fn devices(&self) -> Vec<AudioDevice> {
        let mut all: Vec<AudioDevice> = self
            .cluster
            .device
            .iter()
            .filter(|(_, d)| d.can_play && !d.capabilities.hidden && d.capabilities.is_controllable)
            .map(|(id, d)| (id, d, webplayer::is_own(id, &d.name)))
            .map(|(id, d, own)| AudioDevice {
                id: id.clone(),
                name: if own { "This phone".into() } else { d.name.clone() },
                own,
                kind: if own { DeviceKind::Phone } else { match d.device_type.enum_value_or_default() {
                    DeviceType::COMPUTER | DeviceType::CHROMEBOOK => DeviceKind::Computer,
                    DeviceType::SMARTPHONE | DeviceType::TABLET | DeviceType::SMARTWATCH => DeviceKind::Phone,
                    DeviceType::TV | DeviceType::STB | DeviceType::GAME_CONSOLE | DeviceType::CAST_VIDEO => DeviceKind::Tv,
                    _ => DeviceKind::Speaker,
                } },
                active: *id == self.cluster.active_device_id,
            })
            .collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all
    }

    fn errand(&self, args: &Value) -> Errand {
        let phones = self.devices().into_iter().filter(|d| d.kind == DeviceKind::Phone);
        Errand {
            device: args["device"].as_str().map(str::to_string),
            known: phones.map(|d| d.id).collect(),
            play: args["play"].clone(),
            since: Instant::now(),
            last: None,
            failed: 0,
        }
    }

    /// What brings the errand further, given what the devices are doing.
    fn next_step(&self, errand: &Errand) -> Step {
        const SETTLE: Duration = Duration::from_secs(4);
        let devices = self.devices();
        let device = match &errand.device {
            Some(id) if id == HERE => devices.iter().find(|d| d.own),
            Some(id) => devices.iter().find(|d| &d.id == id),
            None => {
                let phones = || devices.iter().filter(|d| d.kind == DeviceKind::Phone);
                let old = || phones().find(|d| d.active).or_else(|| phones().next());
                phones().find(|d| !errand.known.contains(&d.id)).or_else(|| old().filter(|_| errand.since.elapsed() > SETTLE))
            }
        };
        let Some(id) = device.map(|d| d.id.clone()) else { return Step::Wait };
        let active = &self.cluster.active_device_id;
        match (errand.play.is_null(), active.is_empty()) {
            _ if !active.is_empty() && *active != id => Step::Transfer(id),
            (false, _) => Step::Play(id),
            (true, true) => Step::Resume(id),
            (true, false) => Step::Done(id),
        }
    }

    async fn run_errand(&mut self, api: &Api, events: &mpsc::UnboundedSender<LinkEvent>) {
        // Another app has to be opened by the user first; the player in this one is there already.
        let patience = Duration::from_secs(if self.errand.as_ref().is_some_and(|e| e.device.is_some()) { 25 } else { 120 });
        /// Before asking for the same thing again
        const AGAIN: Duration = Duration::from_secs(4);
        let Some(mut errand) = self.errand.take() else { return };
        if errand.since.elapsed() > patience || errand.failed > 5 {
            let text = match errand.device.as_deref() {
                Some(HERE) => "Spotify's player did not start the song. Restart it in Settings",
                Some(_) => "That device did not answer",
                None => "Spotify did not take over. Press play in the Spotify app once, then come back",
            };
            let _ = events.send(LinkEvent::Notice(text.into()));
            return;
        }
        let step = self.next_step(&errand);
        if step == Step::Wait || errand.last.as_ref().is_some_and(|(s, at)| *s == step && at.elapsed() < AGAIN) {
            self.errand = Some(errand);
            return;
        }
        let result = match &step {
            Step::Transfer(to) => api.transfer(&self.cluster.active_device_id, to).await,
            Step::Play(on) => {
                let p = &errand.play;
                api.play(on, p["context"].as_str().unwrap_or_default(), p["track"].as_str(), p["shuffle"].as_bool()).await
            }
            Step::Resume(on) => self.resume(api, on).await,
            Step::Wait | Step::Done(_) => Ok(()),
        };
        match (&step, result) {
            (_, Err(e)) => {
                log::warn!("{step:?}: {e:#}");
                errand.failed += 1;
            }
            // Once it is there the song, if there is one to start, comes next.
            (Step::Transfer(_), Ok(())) => {}
            (Step::Play(id) | Step::Resume(id) | Step::Done(id), Ok(())) => {
                self.chosen = Some(id.clone());
                // Nothing to announce when the music simply starts here.
                if let Some(d) = self.devices().into_iter().find(|d| &d.id == id && !d.own) {
                    let _ = events.send(LinkEvent::Arrived(d.name));
                }
                return;
            }
            (Step::Wait, Ok(())) => {}
        }
        errand.last = Some((step, Instant::now()));
        self.errand = Some(errand);
    }

    /// Start the last song where it was left, on a device while none is active.
    async fn resume(&self, api: &Api, device: &str) -> Result<()> {
        let s = &self.cluster.player_state;
        let position = s.position_as_of_timestamp.max(0) as u64;
        match (s.track.uri.as_str(), s.context_uri.as_str()) {
            ("", _) => Err(anyhow!("Pick a song to start")),
            (track, "") => api.play_from(device, track, None, None, position).await,
            (track, context) => api.play_from(device, context, Some(track), None, position).await,
        }
    }

    fn target(&self) -> Option<String> {
        let devices = self.devices();
        let known = |id: &String| devices.iter().any(|d| &d.id == id);
        Some(self.cluster.active_device_id.clone())
            .filter(known)
            .or_else(|| self.chosen.clone().filter(known))
            .or_else(|| devices.iter().find(|d| d.own).map(|d| d.id.clone()))
            .or_else(|| devices.first().map(|d| d.id.clone()))
    }

    fn keep_song(&mut self, cluster: Cluster) {
        let before = std::mem::replace(&mut self.cluster, cluster);
        // A player that stops being active takes its song with it. Keep it, so play can go on from there.
        if self.cluster.player_state.track.uri.is_empty() && !before.player_state.track.uri.is_empty() {
            let mut state = before.player_state.unwrap_or_default();
            if !state.is_paused && state.is_playing {
                let since = chrono::Utc::now().timestamp_millis() - state.timestamp;
                state.position_as_of_timestamp += since.clamp(0, state.duration);
            }
            state.is_paused = true;
            self.cluster.player_state = MessageField::some(state);
        }
    }

    async fn show(&mut self, api: &Api, cluster: Cluster, events: &mpsc::UnboundedSender<LinkEvent>) {
        self.keep_song(cluster);
        // At once with what is known, then again when names and covers of new songs are in.
        let _ = events.send(LinkEvent::Remote(Box::new(self.state())));
        let state = &self.cluster.player_state;
        let wanted: Vec<(String, i64)> = std::iter::once(&state.track.uri)
            .chain(state.next_tracks.iter().take(QUEUE).map(|t| &t.uri))
            .filter(|u| !self.tracks.contains_key(*u))
            .map(|u| (u.clone(), 0))
            .collect();
        if wanted.is_empty() {
            return;
        }
        if self.tracks.len() > 2000 {
            self.tracks.clear();
        }
        match api.tracks(wanted).await {
            Ok(found) => {
                self.tracks.extend(found.into_iter().map(|t| (t.uri.clone(), t)));
                let _ = events.send(LinkEvent::Remote(Box::new(self.state())));
            }
            Err(e) => log::warn!("remote track names: {e:#}"),
        }
    }

    fn state(&self) -> State {
        let c = &self.cluster;
        let target = self.target();
        let volume = target.as_ref().and_then(|t| c.device.get(t)).map_or(0, |d| d.volume);
        State {
            player: player_from(c, &self.tracks, volume),
            queue: queue_from(c, &self.tracks),
            devices: self.devices(),
            target,
        }
    }

    async fn command(&mut self, api: &Api, name: &str, args: &Value) -> Result<()> {
        if name == "transfer" {
            let to = args["to"].as_str().unwrap_or_default().to_string();
            self.chosen = Some(to.clone());
            if self.cluster.active_device_id.is_empty() || self.cluster.active_device_id == to {
                return Ok(());
            }
            return api.transfer(&self.cluster.active_device_id, &to).await;
        }
        let set = |endpoint: &str, value: &Value| json!({"endpoint": endpoint, "value": value});
        let command = match name {
            "pause" => json!({"endpoint": "pause"}),
            "play" if args["uri"].is_null() => json!({"endpoint": "resume"}),
            "skip_next" => json!({"endpoint": "skip_next"}),
            "skip_prev" => json!({"endpoint": "skip_prev"}),
            "seek" => set("seek_to", &args["position_ms"]),
            "set_shuffle" => set("set_shuffling_context", &args["enabled"]),
            "set_repeat_context" => set("set_repeating_context", &args["enabled"]),
            "set_repeat_track" => set("set_repeating_track", &args["enabled"]),
            "add_to_queue" => json!({"endpoint": "add_to_queue", "track": {
                "uri": args["uri"], "provider": "queue", "metadata": {"is_queued": "true"}}}),
            "set_volume" | "play" => Value::Null,
            // Soloist housekeeping without a counterpart: updates arrive by themselves.
            _ => return Ok(()),
        };
        let device = self.target().ok_or_else(|| anyhow!("Open Spotify on a device first"))?;
        if name == "play" && args["uri"].is_null() && self.cluster.active_device_id.is_empty() {
            return self.resume(api, &device).await;
        }
        match name {
            "set_volume" => api.set_device_volume(&device, args["volume"].as_u64().unwrap_or(0) as u32).await,
            "play" => api.play(&device, args["uri"].as_str().unwrap_or_default(), None, None).await,
            _ => api.player_command(&device, command).await,
        }
    }
}

fn player_from(c: &Cluster, tracks: &HashMap<String, Track>, volume: u32) -> Player {
    let s = &c.player_state;
    // The buffering flag is left out: players do not always announce that it is over.
    let status = match (s.track.uri.is_empty(), s.is_playing && !s.is_paused) {
        (true, _) => Status::Idle,
        (_, true) => Status::Playing,
        _ => Status::Paused,
    };
    let track = (!s.track.uri.is_empty()).then(|| {
        tracks.get(&s.track.uri).cloned().unwrap_or_else(|| Track {
            uri: s.track.uri.clone(),
            duration_ms: s.duration.max(0) as u64,
            ..Default::default()
        })
    });
    let name = s.context_metadata.get("context_description").cloned().unwrap_or_default();
    Player {
        connected: true,
        logged_in: true,
        is_active: !c.active_device_id.is_empty(),
        status,
        track,
        context: (!s.context_uri.is_empty()).then(|| Link { uri: s.context_uri.clone(), name }),
        position_ms: s.position_as_of_timestamp.max(0) as u64,
        timestamp_ms: s.timestamp,
        speed: if s.playback_speed > 0.0 { s.playback_speed } else { 1.0 },
        volume: ((volume * 100 + 32767) / 65535).min(100) as u8,
        shuffle: s.options.shuffling_context,
        repeat: match (s.options.repeating_track, s.options.repeating_context) {
            (true, _) => Repeat::Track,
            (_, true) => Repeat::Context,
            _ => Repeat::Off,
        },
        ..Default::default()
    }
}

fn queue_from(c: &Cluster, tracks: &HashMap<String, Track>) -> Vec<QueueEntry> {
    let upcoming = c.player_state.next_tracks.iter().take(QUEUE);
    upcoming
        .filter_map(|t| {
            Some(QueueEntry { uid: t.uid.clone(), source: t.provider.clone(), track: tracks.get(&t.uri)?.clone() })
        })
        .collect()
}

impl Api {
    /// `percent` is 0..=100.
    async fn set_device_volume(&self, device: &str, percent: u32) -> Result<()> {
        let ep = format!("/connect-state/v1/connect/volume/from/{}/to/{device}", self.session.device_id());
        let body = json!({"volume": percent.min(100) * 65535 / 100}).to_string();
        self.session.spclient().request_as_json(&Method::PUT, &ep, None, Some(&body)).await.map_err(|e| anyhow!("{e}"))?;
        Ok(())
    }

    /// Move playback from one device to another.
    async fn transfer(&self, from: &str, to: &str) -> Result<()> {
        let ep = format!("/connect-state/v1/connect/transfer/from/{from}/to/{to}");
        let body = json!({"transfer_options": {"restore_paused": "restore"}}).to_string();
        self.session.spclient().request_as_json(&Method::POST, &ep, None, Some(&body)).await.map_err(|e| anyhow!("{e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use librespot_protocol::player::{PlayerState, ProvidedTrack};

    fn device(name: &str, playable: bool) -> DeviceInfo {
        let capabilities = Capabilities { is_controllable: playable, ..Default::default() };
        let capabilities = MessageField::some(capabilities);
        DeviceInfo { name: name.into(), can_play: playable, volume: 32768, capabilities, ..Default::default() }
    }

    fn view(active: &str) -> View {
        let song = |uri: &str| ProvidedTrack { uri: uri.into(), uid: "u1".into(), provider: "context".into(), ..Default::default() };
        let state = PlayerState {
            track: MessageField::some(song("spotify:track:a")),
            next_tracks: vec![song("spotify:track:b"), song("spotify:track:unknown")],
            is_playing: true,
            is_paused: true,
            position_as_of_timestamp: 5000,
            duration: 90_000,
            ..Default::default()
        };
        let mut cluster = Cluster { player_state: MessageField::some(state), ..Default::default() };
        cluster.active_device_id = active.into();
        cluster.device.insert("pc".into(), device("PC", true));
        cluster.device.insert("tv".into(), device("TV", true));
        cluster.device.insert("watch".into(), device("A watch", false));
        let b = Track { uri: "spotify:track:b".into(), title: "B".into(), ..Default::default() };
        View { cluster, tracks: HashMap::from([(b.uri.clone(), b)]), ..Default::default() }
    }

    #[test]
    fn mirrors_the_active_device() {
        let s = view("tv").state();
        // Spotify reports a paused song as playing and paused at once.
        assert_eq!(s.player.status, Status::Paused);
        assert_eq!((s.player.volume, s.player.position_ms), (50, 5000));
        assert_eq!(s.player.track.unwrap().duration_ms, 90_000);
        assert_eq!(s.queue.len(), 1, "songs without a name yet are left out");
        assert_eq!(s.target.as_deref(), Some("tv"));
    }

    #[test]
    fn keeps_the_song_when_its_player_leaves() {
        let mut v = view("tv");
        let state = v.cluster.player_state.clone();
        let mut gone = Cluster { player_state: MessageField::some(PlayerState::default()), ..Default::default() };
        gone.device = v.cluster.device.clone();
        v.keep_song(gone);
        assert_eq!(v.cluster.player_state.track, state.track);
        let s = v.state();
        assert_eq!((s.player.status, s.player.is_active, s.player.position_ms), (Status::Paused, false, 5000));
    }

    #[test]
    fn hands_the_song_to_the_phone_once_it_appears() {
        let mut v = view("pc");
        let song = json!({"device": null, "play": {"context": "spotify:album:x"}});
        let errand = v.errand(&song);
        assert_eq!(v.next_step(&errand), Step::Wait);
        let mut phone = device("iPhone", true);
        phone.device_type = DeviceType::SMARTPHONE.into();
        v.cluster.device.insert("phone".into(), phone);
        assert_eq!(v.next_step(&errand), Step::Transfer("phone".into()));
        v.cluster.active_device_id = "phone".into();
        assert_eq!(v.next_step(&errand), Step::Play("phone".into()));
        // One that was listed before may be asleep: wait whether another appears.
        let mut late = v.errand(&song);
        assert_eq!(v.next_step(&late), Step::Wait);
        late.since -= Duration::from_secs(5);
        assert_eq!(v.next_step(&late), Step::Play("phone".into()));
        // Without a song the music only moves.
        let moved = v.errand(&json!({"device": "tv"}));
        assert_eq!(v.next_step(&moved), Step::Transfer("tv".into()));
        v.cluster.active_device_id = "tv".into();
        assert_eq!(v.next_step(&moved), Step::Done("tv".into()));
        v.cluster.active_device_id.clear();
        assert_eq!(v.next_step(&moved), Step::Resume("tv".into()));
    }

    #[test]
    fn picks_a_device_that_can_play() {
        let mut v = view("");
        assert_eq!(v.devices().iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["PC", "TV"]);
        assert_eq!(v.target().as_deref(), Some("pc"));
        v.chosen = Some("tv".into());
        assert_eq!(v.target().as_deref(), Some("tv"));
        v.chosen = Some("gone".into());
        assert_eq!(v.target().as_deref(), Some("pc"));
        v.cluster.device.clear();
        assert_eq!(v.target(), None);
    }
}
