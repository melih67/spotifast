//! System media controls: media keys, the volume flyout and the lock screen.

use std::sync::{Arc, Mutex, OnceLock};

use tokio::sync::mpsc::UnboundedSender;
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs, SystemMediaTransportControls,
    SystemMediaTransportControlsButton as Button, SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::core::{HSTRING, Result, factory};

use crate::model::{Command, Player, Status};

static CONTROLS: OnceLock<SystemMediaTransportControls> = OnceLock::new();

/// The controls belong to a window, so they are created with it.
pub fn attach(window: HWND) {
    let controls = || -> Result<SystemMediaTransportControls> {
        // SAFETY: `window` is the app's live main window.
        unsafe {
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?.GetForWindow(window)
        }
    };
    match controls() {
        Ok(c) => drop(CONTROLS.set(c)),
        Err(e) => log::warn!("media keys unavailable: {e}"),
    }
}

pub struct MediaControls {
    controls: SystemMediaTransportControls,
    last: Mutex<Player>,
}

fn millis(ms: u64) -> TimeSpan {
    TimeSpan { Duration: ms as i64 * 10_000 }
}

impl MediaControls {
    pub async fn new(cmd: UnboundedSender<Command>, _raise: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        let controls = CONTROLS.get()?.clone();
        match Self::connect(&controls, cmd) {
            Ok(()) => Some(Self { controls, last: Mutex::default() }),
            Err(e) => {
                log::warn!("media keys unavailable: {e}");
                None
            }
        }
    }

    fn connect(c: &SystemMediaTransportControls, cmd: UnboundedSender<Command>) -> Result<()> {
        c.SetIsPlayEnabled(true)?;
        c.SetIsPauseEnabled(true)?;
        c.SetIsNextEnabled(true)?;
        c.SetIsPreviousEnabled(true)?;
        let buttons = cmd.clone();
        c.ButtonPressed(&TypedEventHandler::<_, SystemMediaTransportControlsButtonPressedEventArgs>::new(
            move |_, args| {
                let Some(args) = args.as_ref() else { return Ok(()) };
                let command = match args.Button()? {
                    Button::Play => Command::Resume,
                    Button::Pause | Button::Stop => Command::Pause,
                    Button::Next => Command::Next,
                    Button::Previous => Command::Prev,
                    _ => return Ok(()),
                };
                let _ = buttons.send(command);
                Ok(())
            },
        ))?;
        // Missing on the oldest supported systems, where only the seek bar is lost.
        let _ = c.PlaybackPositionChangeRequested(&TypedEventHandler::<_, PlaybackPositionChangeRequestedEventArgs>::new(
            move |_, args| {
                if let Some(args) = args.as_ref() {
                    let to = args.RequestedPlaybackPosition()?.Duration.max(0) / 10_000;
                    let _ = cmd.send(Command::Seek(to as u64));
                }
                Ok(())
            },
        ));
        Ok(())
    }

    /// Publish the new state, touching only what changed.
    pub async fn update(&self, new: &Player) {
        let old = std::mem::replace(&mut *self.last.lock().unwrap(), new.clone());
        if let Err(e) = self.publish(&old, new) {
            log::debug!("media controls: {e}");
        }
    }

    fn publish(&self, old: &Player, new: &Player) -> Result<()> {
        let c = &self.controls;
        let status = |p: &Player| match p.status {
            Status::Playing | Status::Buffering => MediaPlaybackStatus::Playing,
            Status::Paused => MediaPlaybackStatus::Paused,
            Status::Idle => MediaPlaybackStatus::Stopped,
        };
        if old.track != new.track {
            c.SetIsEnabled(new.track.is_some())?;
            let display = c.DisplayUpdater()?;
            display.ClearAll()?;
            if let Some(t) = &new.track {
                display.SetType(MediaPlaybackType::Music)?;
                let music = display.MusicProperties()?;
                music.SetTitle(&HSTRING::from(&t.title))?;
                let artists: Vec<&str> = t.artists.iter().map(|a| a.name.as_str()).collect();
                music.SetArtist(&HSTRING::from(artists.join(", ")))?;
                music.SetAlbumTitle(&HSTRING::from(&t.album.name))?;
                if let Some(cover) = &t.cover {
                    let uri = Uri::CreateUri(&HSTRING::from(cover))?;
                    display.SetThumbnail(&RandomAccessStreamReference::CreateFromUri(&uri)?)?;
                }
            }
            display.Update()?;
        }
        if status(old) != status(new) {
            c.SetPlaybackStatus(status(new))?;
        }
        let jumped = old.live_position_ms().abs_diff(new.live_position_ms()) > 1500;
        if old.track != new.track || status(old) != status(new) || jumped {
            let end = new.track.as_ref().map_or(0, |t| t.duration_ms);
            let line = SystemMediaTransportControlsTimelineProperties::new()?;
            line.SetStartTime(millis(0))?;
            line.SetMinSeekTime(millis(0))?;
            line.SetPosition(millis(new.live_position_ms().min(end)))?;
            line.SetMaxSeekTime(millis(end))?;
            line.SetEndTime(millis(end))?;
            c.UpdateTimelineProperties(&line)?;
        }
        Ok(())
    }
}
