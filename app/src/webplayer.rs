//! Sound on the iPhone itself. Spotify's website contains a complete player, which this keeps out of sight
//! inside the app. The page is Spotify's own and unchanged: the user signs in to it once, it fetches and
//! decodes the music like in Safari, and it appears among the account's devices, where `remote.rs` steers it.

#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;

pub const HOME: &str = "https://open.spotify.com/";
pub const SIGN_IN: &str = "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F";
/// Reports how the page is doing whenever that changes. It only looks: the player announces its device in
/// the address of a request, and Spotify's page marks its buttons with these names.
pub const REPORTER: &str = r#"(() => {
  let id = '', last = '';
  const look = list => list.forEach(e => {
    const m = /connect-state\/v1\/devices\/hobs_([0-9a-z]+)/i.exec(e.name);
    if (m) id = m[1];
  });
  new PerformanceObserver(l => look(l.getEntries())).observe({type: 'resource', buffered: true});
  const has = name => !!document.querySelector(`[data-testid="${name}"]`);
  setInterval(() => {
    const now = JSON.stringify({
      host: location.host, id, signed_in: has('user-widget-link'), signed_out: has('login-button'),
      playing: navigator.mediaSession?.playbackState === 'playing',
      decoder: typeof WebKitMediaKeys === 'function' && WebKitMediaKeys.isTypeSupported('com.apple.fps.1_0', 'audio/mp4'),
    });
    if (now !== last) webkit.messageHandlers.spotifast.postMessage(last = now);
  }, 400);
})()"#;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Off,
    Loading,
    SignedOut,
    Ready,
    Failed(String),
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Report {
    host: String,
    /// How the player's device id begins
    id: String,
    signed_in: bool,
    signed_out: bool,
    playing: bool,
    /// Whether this system can decode Spotify's songs in a page
    decoder: bool,
}

struct Player {
    state: State,
    report: Report,
    since: Option<Instant>,
}

static PLAYER: Mutex<Player> = Mutex::new(Player {
    state: State::Off,
    report: Report { host: String::new(), id: String::new(), signed_in: false, signed_out: false, playing: false, decoder: false },
    since: None,
});

fn player() -> std::sync::MutexGuard<'static, Player> {
    PLAYER.lock().unwrap_or_else(|e| e.into_inner())
}

/// `SPOTIFAST_PLAYER=out|ready|failed` pretends to have one, to try the interface on a computer.
fn pretend() -> Option<String> {
    if cfg!(target_os = "ios") { None } else { std::env::var("SPOTIFAST_PLAYER").ok() }
}

pub fn available() -> bool {
    cfg!(target_os = "ios") || pretend().is_some()
}

pub fn state() -> State {
    const PATIENCE: Duration = Duration::from_secs(45);
    match pretend().as_deref() {
        Some("out") => return State::SignedOut,
        Some("ready") => return State::Ready,
        Some(_) => return State::Failed("Spotify's player could not be loaded".into()),
        None => {}
    }
    let p = player();
    match &p.state {
        State::Loading if p.since.is_some_and(|t| t.elapsed() > PATIENCE) => {
            State::Failed("Spotify's player does not answer".into())
        }
        s => s.clone(),
    }
}

/// Whether the page itself says that it makes sound.
pub fn playing() -> bool {
    player().report.playing
}

pub fn set(state: State) {
    let mut p = player();
    if p.state != state {
        log::info!("web player: {state:?}");
        p.since = Some(Instant::now());
        p.state = state;
        p.report = Report::default();
    }
}

/// Take in what the page says about itself. Returns whether it is now ready to play.
pub fn heard(json: &str) -> bool {
    let Ok(report) = serde_json::from_str::<Report>(json) else { return false };
    let mut p = player();
    let waited = p.since.map_or(Duration::ZERO, |t| t.elapsed());
    let state = judge(&report, waited);
    log::info!(
        "web player: {state:?} on {}, known device: {}, decoder: {}, playing: {}",
        report.host, !report.id.is_empty(), report.decoder, report.playing
    );
    p.report = report;
    if p.state != state {
        p.since = Some(Instant::now());
        p.state = state;
    }
    p.state == State::Ready
}

fn judge(r: &Report, waited: Duration) -> State {
    if r.host != "open.spotify.com" || r.signed_out {
        return if r.host.ends_with("spotify.com") { State::SignedOut } else { State::Loading };
    }
    match (r.signed_in, r.id.is_empty()) {
        (_, false) => State::Ready,
        // The device is then recognised by its name alone.
        (true, true) if waited > Duration::from_secs(12) => State::Ready,
        _ => State::Loading,
    }
}

/// Whether a device of the account is the player in this app.
pub fn is_own(id: &str, name: &str) -> bool {
    if !available() {
        return false;
    }
    let p = player();
    match p.report.id.as_str() {
        "" => p.state == State::Ready && name.starts_with("Web Player ("),
        known => id.starts_with(known),
    }
}

#[cfg(target_os = "ios")]
pub use crate::os::web::{close, open, restart, show, shown};

#[cfg(not(target_os = "ios"))]
mod elsewhere {
    pub fn open() {}
    pub fn restart() {}
    pub fn show(_: &str) -> bool {
        false
    }
    pub fn shown() -> bool {
        false
    }
    pub fn close() {}
}
#[cfg(not(target_os = "ios"))]
pub use elsewhere::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn judges_the_page() {
        let read = |s: &str| serde_json::from_str::<Report>(s).unwrap();
        let state = |s: &str| judge(&read(s), Duration::from_secs(1));
        assert_eq!(state(r#"{"host":""}"#), State::Loading);
        assert_eq!(state(r#"{"host":"accounts.spotify.com"}"#), State::SignedOut);
        assert_eq!(state(r#"{"host":"open.spotify.com"}"#), State::Loading);
        assert_eq!(state(r#"{"host":"open.spotify.com","signed_out":true}"#), State::SignedOut);
        assert_eq!(state(r#"{"host":"open.spotify.com","signed_in":true}"#), State::Loading);
        assert_eq!(state(r#"{"host":"open.spotify.com","signed_in":true,"id":"ab12"}"#), State::Ready);
        let nameless = read(r#"{"host":"open.spotify.com","signed_in":true}"#);
        assert_eq!(judge(&nameless, Duration::from_secs(20)), State::Ready);
    }
}
