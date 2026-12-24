//! Desktop integration over D-Bus: media keys, the GNOME media widget, `playerctl`.

use std::sync::{Arc, Mutex};

use mpris_server::{
    LoopStatus, Metadata, PlaybackRate, PlaybackStatus, PlayerInterface, Property, RootInterface, Server, Signal,
    Time, TrackId, Volume,
    zbus::{self, fdo},
};
use tokio::sync::mpsc::UnboundedSender;

use crate::model::{Command, Player, Repeat, Status};

type Raise = Arc<dyn Fn() + Send + Sync>;

struct Iface {
    player: Arc<Mutex<Player>>,
    cmd: UnboundedSender<Command>,
    raise: Raise,
}

impl Iface {
    fn send(&self, c: Command) -> fdo::Result<()> {
        self.cmd.send(c).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    fn read<T>(&self, f: impl FnOnce(&Player) -> T) -> fdo::Result<T> {
        Ok(f(&self.player.lock().unwrap()))
    }
}

fn status(p: &Player) -> PlaybackStatus {
    match p.status {
        Status::Playing | Status::Buffering => PlaybackStatus::Playing,
        Status::Paused => PlaybackStatus::Paused,
        Status::Idle => PlaybackStatus::Stopped,
    }
}

fn loop_status(p: &Player) -> LoopStatus {
    match p.repeat {
        Repeat::Off => LoopStatus::None,
        Repeat::Context => LoopStatus::Playlist,
        Repeat::Track => LoopStatus::Track,
    }
}

fn track_id(uri: &str) -> TrackId {
    let id: String = uri.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    TrackId::try_from(format!("/dev/spotifast/{id}")).unwrap_or(TrackId::NO_TRACK)
}

fn metadata(p: &Player) -> Metadata {
    let Some(t) = &p.track else { return Metadata::new() };
    let mut m = Metadata::builder()
        .trackid(track_id(&t.uri))
        .title(t.title.clone())
        .artist(t.artists.iter().map(|a| a.name.clone()))
        .album(t.album.name.clone())
        .length(Time::from_millis(t.duration_ms as i64));
    if let Some(c) = &t.cover {
        m = m.art_url(c.clone());
    }
    m.build()
}

impl RootInterface for Iface {
    async fn raise(&self) -> fdo::Result<()> {
        (self.raise)();
        Ok(())
    }
    async fn quit(&self) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported("close the window instead".into()))
    }
    async fn can_quit(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn set_fullscreen(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
    async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn has_track_list(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn identity(&self) -> fdo::Result<String> {
        Ok("Spotifast".into())
    }
    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok("spotifast".into())
    }
    async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
        Ok(vec!["spotify".into()])
    }
    async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
        Ok(vec![])
    }
}

impl PlayerInterface for Iface {
    async fn next(&self) -> fdo::Result<()> {
        self.send(Command::Next)
    }
    async fn previous(&self) -> fdo::Result<()> {
        self.send(Command::Prev)
    }
    async fn pause(&self) -> fdo::Result<()> {
        self.send(Command::Pause)
    }
    async fn play_pause(&self) -> fdo::Result<()> {
        self.send(Command::TogglePlay)
    }
    async fn stop(&self) -> fdo::Result<()> {
        self.send(Command::Pause)
    }
    async fn play(&self) -> fdo::Result<()> {
        self.send(Command::Resume)
    }
    async fn seek(&self, offset: Time) -> fdo::Result<()> {
        let now = self.read(|p| p.live_position_ms())? as i64;
        self.send(Command::Seek((now + offset.as_millis()).max(0) as u64))
    }
    async fn set_position(&self, id: TrackId, position: Time) -> fdo::Result<()> {
        // The spec asks to ignore requests meant for a track that is no longer playing.
        if self.read(|p| p.track.as_ref().is_some_and(|t| track_id(&t.uri) == id))? {
            self.send(Command::Seek(position.as_millis().max(0) as u64))?;
        }
        Ok(())
    }
    async fn open_uri(&self, uri: String) -> fdo::Result<()> {
        self.send(Command::Play { context: uri, track: None })
    }
    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        self.read(status)
    }
    async fn loop_status(&self) -> fdo::Result<LoopStatus> {
        self.read(loop_status)
    }
    async fn set_loop_status(&self, s: LoopStatus) -> zbus::Result<()> {
        let mode = match s {
            LoopStatus::None => Repeat::Off,
            LoopStatus::Playlist => Repeat::Context,
            LoopStatus::Track => Repeat::Track,
        };
        Ok(self.send(Command::SetRepeat(mode))?)
    }
    async fn rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }
    async fn set_rate(&self, _: PlaybackRate) -> zbus::Result<()> {
        Ok(())
    }
    async fn shuffle(&self) -> fdo::Result<bool> {
        self.read(|p| p.shuffle)
    }
    async fn set_shuffle(&self, on: bool) -> zbus::Result<()> {
        Ok(self.send(Command::SetShuffle(on))?)
    }
    async fn metadata(&self) -> fdo::Result<Metadata> {
        self.read(metadata)
    }
    async fn volume(&self) -> fdo::Result<Volume> {
        self.read(|p| p.volume as f64 / 100.0)
    }
    async fn set_volume(&self, v: Volume) -> zbus::Result<()> {
        Ok(self.send(Command::SetVolume((v.clamp(0.0, 1.0) * 100.0).round() as u8))?)
    }
    async fn position(&self) -> fdo::Result<Time> {
        self.read(|p| Time::from_millis(p.live_position_ms() as i64))
    }
    async fn minimum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }
    async fn maximum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }
    async fn can_go_next(&self) -> fdo::Result<bool> {
        self.read(|p| p.track.is_some())
    }
    async fn can_go_previous(&self) -> fdo::Result<bool> {
        self.read(|p| p.track.is_some())
    }
    async fn can_play(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_seek(&self) -> fdo::Result<bool> {
        self.read(|p| p.track.is_some())
    }
    async fn can_control(&self) -> fdo::Result<bool> {
        Ok(true)
    }
}

pub struct MediaControls {
    server: Server<Iface>,
    player: Arc<Mutex<Player>>,
}

impl MediaControls {
    pub async fn new(cmd: UnboundedSender<Command>, raise: Raise) -> Option<Self> {
        let player = Arc::new(Mutex::new(Player::default()));
        let iface = Iface { player: player.clone(), cmd, raise };
        match Server::new("spotifast", iface).await {
            Ok(server) => Some(Self { server, player }),
            Err(e) => {
                log::warn!("media keys unavailable: {e}");
                None
            }
        }
    }

    /// Publish the new state, announcing only what changed.
    pub async fn update(&self, new: &Player) {
        let old = std::mem::replace(&mut *self.player.lock().unwrap(), new.clone());
        let mut props = Vec::new();
        if status(&old) != status(new) {
            props.push(Property::PlaybackStatus(status(new)));
        }
        if old.track != new.track {
            props.push(Property::Metadata(metadata(new)));
            if old.track.is_some() != new.track.is_some() {
                props.extend([
                    Property::CanGoNext(new.track.is_some()),
                    Property::CanGoPrevious(new.track.is_some()),
                    Property::CanSeek(new.track.is_some()),
                ]);
            }
        }
        if old.volume != new.volume {
            props.push(Property::Volume(new.volume as f64 / 100.0));
        }
        if old.shuffle != new.shuffle {
            props.push(Property::Shuffle(new.shuffle));
        }
        if old.repeat != new.repeat {
            props.push(Property::LoopStatus(loop_status(new)));
        }
        if !props.is_empty() {
            let _ = self.server.properties_changed(props).await;
        }
        let same_track = old.track.as_ref().map(|t| &t.uri) == new.track.as_ref().map(|t| &t.uri);
        if same_track && old.live_position_ms().abs_diff(new.live_position_ms()) > 1500 {
            let position = Time::from_millis(new.live_position_ms() as i64);
            let _ = self.server.emit(Signal::Seeked { position }).await;
        }
    }
}
