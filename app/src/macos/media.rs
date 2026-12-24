//! Media keys, Control Centre and the lock screen.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use souvlaki::{MediaControlEvent as Pressed, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
use tokio::sync::mpsc::UnboundedSender;

use crate::model::{Command, Player, Status};

pub struct MediaControls(Mutex<(souvlaki::MediaControls, Player)>);

impl MediaControls {
    pub async fn new(cmd: UnboundedSender<Command>, raise: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        let config = PlatformConfig { dbus_name: "spotifast", display_name: "Spotifast", hwnd: None };
        let mut controls = souvlaki::MediaControls::new(config).ok()?;
        let handler = move |event| {
            let command = match event {
                Pressed::Play => Command::Resume,
                Pressed::Pause | Pressed::Stop => Command::Pause,
                Pressed::Toggle => Command::TogglePlay,
                Pressed::Next => Command::Next,
                Pressed::Previous => Command::Prev,
                Pressed::SetPosition(at) => Command::Seek(at.0.as_millis() as u64),
                Pressed::Raise => return raise(),
                _ => return,
            };
            let _ = cmd.send(command);
        };
        if let Err(e) = controls.attach(handler) {
            log::warn!("media keys unavailable: {e}");
            return None;
        }
        Some(Self(Mutex::new((controls, Player::default()))))
    }

    /// Publish the new state, touching only what changed.
    pub async fn update(&self, new: &Player) {
        let mut state = self.0.lock().unwrap();
        let old = std::mem::replace(&mut state.1, new.clone());
        let controls = &mut state.0;
        if old.track != new.track {
            let track = new.track.as_ref();
            let artists = track.map(|t| t.artist_line()).unwrap_or_default();
            let _ = controls.set_metadata(MediaMetadata {
                title: track.map(|t| t.title.as_str()),
                album: track.map(|t| t.album.name.as_str()),
                artist: Some(&artists),
                cover_url: track.and_then(|t| t.cover.as_deref()),
                duration: track.map(|t| Duration::from_millis(t.duration_ms)),
            });
        }
        let jumped = old.live_position_ms().abs_diff(new.live_position_ms()) > 1500;
        if old.track != new.track || old.status != new.status || jumped {
            let progress = Some(MediaPosition(Duration::from_millis(new.live_position_ms())));
            let _ = controls.set_playback(match new.status {
                Status::Playing | Status::Buffering => MediaPlayback::Playing { progress },
                Status::Paused => MediaPlayback::Paused { progress },
                Status::Idle => MediaPlayback::Stopped,
            });
        }
    }
}
