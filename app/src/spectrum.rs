//! Live analysis of what Spotifast is playing, for the visuals.
//!
//! Soloist plays through the system mixer, so its output can be read back from there (see `tap` in
//! the `linux` and `windows` modules). Only the stream that belongs to the Soloist process is tapped, never a microphone or another app, and
//! only while a visual is on screen. Nothing is stored.

use std::f32::consts::PI;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::analysis::Analysis;
use crate::model::{Player, Status};

pub const BANDS: usize = 48;
pub const RATE: f32 = 44_100.0;
const FFT: usize = 2048;
/// Samples per analysis step, 60 per second
pub const HOP: usize = 735;
const LOWEST: f32 = 40.0;
const HIGHEST: f32 = 14_000.0;

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Loudness per band from low to high, 0..1
    pub bands: [f32; BANDS],
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    /// Jumps to 1 on a beat and fades
    pub beat: f32,
    pub beats: u32,
}

impl Default for Frame {
    fn default() -> Self {
        Self { bands: [0.0; BANDS], bass: 0.0, mid: 0.0, treble: 0.0, beat: 0.0, beats: 0 }
    }
}

pub struct Tap {
    frame: Mutex<(Frame, Instant)>,
    wanted: Mutex<Instant>,
    wake: tokio::sync::Notify,
}

static TAP: OnceLock<Arc<Tap>> = OnceLock::new();
/// What is playing and its analysis, for systems where the sound cannot be read back
static SONG: Mutex<Option<Song>> = Mutex::new(None);

struct Song {
    player: Player,
    /// With the track it belongs to
    analysis: Option<(String, Analysis)>,
}

/// Whether the visuals work from Spotify's analysis instead of the sound itself.
pub fn needs_analysis() -> bool {
    !crate::os::tap::AVAILABLE || crate::remote::enabled()
}

/// Whether a visual is on screen.
pub fn wanted() -> bool {
    TAP.get().is_some_and(|t| t.wanted())
}

pub fn follow(player: &Player) {
    if needs_analysis() {
        let mut song = SONG.lock().unwrap();
        let analysis = song.take().and_then(|s| s.analysis);
        *song = Some(Song { player: player.clone(), analysis });
    }
}

pub fn set_analysis(uri: String, analysis: Analysis) {
    if let Some(song) = SONG.lock().unwrap().as_mut() {
        song.analysis = Some((uri, analysis));
    }
}

pub fn init(rt: &tokio::runtime::Handle) {
    let now = Instant::now();
    let tap = Arc::new(Tap {
        frame: Mutex::new((Frame::default(), now)),
        wanted: Mutex::new(now),
        wake: Default::default(),
    });
    if TAP.set(tap.clone()).is_ok() {
        rt.spawn(run(tap));
    }
}

/// The latest analysis. Calling this keeps the tap open for another moment.
pub fn frame() -> Frame {
    let Some(tap) = TAP.get() else { return Frame::default() };
    *tap.wanted.lock().unwrap() = Instant::now() + Duration::from_secs(1);
    tap.wake.notify_one();
    let (mut frame, at) = *tap.frame.lock().unwrap();
    // Without new audio (paused, between songs) everything settles to zero.
    let fade = (-(at.elapsed().as_secs_f32() - 0.08).max(0.0) * 5.0).exp();
    if fade < 1.0 {
        frame.bands.iter_mut().for_each(|b| *b *= fade);
        for v in [&mut frame.bass, &mut frame.mid, &mut frame.treble, &mut frame.beat] {
            *v *= fade;
        }
    }
    frame
}

impl Tap {
    /// Whether a visual is on screen; the capture stops when it is not.
    pub fn wanted(&self) -> bool {
        *self.wanted.lock().unwrap() > Instant::now()
    }

    /// Analyse one step of `HOP` mono samples and publish the result.
    pub fn feed(&self, analyzer: &mut Analyzer, samples: impl Iterator<Item = f32>) {
        analyzer.push(samples);
        *self.frame.lock().unwrap() = (analyzer.frame, Instant::now());
    }
}

async fn run(tap: Arc<Tap>) {
    let mut imagined = Frame::default();
    loop {
        if !tap.wanted() {
            tap.wake.notified().await;
            continue;
        }
        if needs_analysis() {
            if let Some(song) = SONG.lock().unwrap().as_ref() {
                if imagine(song, &mut imagined) {
                    *tap.frame.lock().unwrap() = (imagined, Instant::now());
                }
            }
            tokio::time::sleep(Duration::from_millis(16)).await;
            continue;
        }
        let Some(pid) = crate::soloist::pid() else {
            tokio::time::sleep(Duration::from_millis(400)).await;
            continue;
        };
        if let Err(e) = crate::os::tap::listen(&tap, pid).await {
            log::debug!("audio tap: {e}");
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

/// Next frame according to the analysis of the song. False while there is nothing to show.
fn imagine(song: &Song, f: &mut Frame) -> bool {
    let Some(track) = &song.player.track else { return false };
    let Some((_, a)) = song.analysis.as_ref().filter(|a| a.0 == track.uri) else { return false };
    if song.player.status != Status::Playing {
        return false;
    }
    let at = song.player.live_position_ms() as f32 / 1000.0;
    for (value, target) in f.bands.iter_mut().zip(a.bands(at)) {
        let speed = if target > *value { 0.45 } else { 0.12 };
        *value += (target - *value) * speed;
    }
    f.summarize();
    let (beats, since) = a.beat(at);
    f.beats = beats;
    f.beat = (-since * 5.0).exp();
    true
}

impl Frame {
    /// Bass, middle and treble from the bands.
    fn summarize(&mut self) {
        let mean = |r: std::ops::Range<usize>| self.bands[r.clone()].iter().sum::<f32>() / r.len() as f32;
        (self.bass, self.mid, self.treble) = (mean(0..9), mean(9..30), mean(30..BANDS));
    }
}

pub struct Analyzer {
    ring: Vec<f32>,
    frame: Frame,
    /// Recent maximum in dB, so quiet songs and low volumes still fill the range
    ceiling: f32,
    bass_mean: f32,
    since_beat: u32,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self { ring: vec![0.0; FFT], frame: Frame::default(), ceiling: -30.0, bass_mean: 0.0, since_beat: 0 }
    }
}

impl Analyzer {
    fn push(&mut self, samples: impl Iterator<Item = f32>) {
        let before = self.ring.len();
        self.ring.extend(samples);
        let new = self.ring.len() - before;
        self.ring.drain(..new);

        let mut re: Vec<f32> = self
            .ring
            .iter()
            .enumerate()
            .map(|(i, s)| s * (0.5 - 0.5 * (2.0 * PI * i as f32 / FFT as f32).cos()))
            .collect();
        let mut im = vec![0.0; FFT];
        fft(&mut re, &mut im);
        let magnitude = |bin: usize| (re[bin] * re[bin] + im[bin] * im[bin]).sqrt() * 4.0 / FFT as f32;

        let mut db = [0.0f32; BANDS];
        for (i, out) in db.iter_mut().enumerate() {
            let edge = |k: f32| LOWEST * (HIGHEST / LOWEST).powf(k / BANDS as f32) * FFT as f32 / RATE;
            let (lo, hi) = (edge(i as f32), edge(i as f32 + 1.0));
            let level = if hi - lo < 1.5 {
                // Low bands are narrower than one bin: interpolate so neighbours still differ.
                let (mid, base) = ((lo + hi) * 0.5, ((lo + hi) * 0.5).floor());
                let t = mid - base;
                magnitude(base as usize) * (1.0 - t) + magnitude(base as usize + 1) * t
            } else {
                (lo.round() as usize..=hi.round() as usize).map(magnitude).fold(0.0, f32::max)
            };
            // Music falls off towards the treble; tilt it back so all bands take part.
            let octaves = (i as f32 / BANDS as f32) * (HIGHEST / LOWEST).log2();
            *out = 20.0 * level.max(1e-7).log10() + 3.2 * octaves;
        }
        let peak = db.iter().copied().fold(f32::MIN, f32::max);
        self.ceiling = if peak > self.ceiling { peak } else { (self.ceiling - 0.05).max(peak).max(-55.0) };

        let f = &mut self.frame;
        for (value, db) in f.bands.iter_mut().zip(db) {
            let target = ((db - self.ceiling + 38.0) / 38.0).clamp(0.0, 1.0).powf(1.5);
            let speed = if target > *value { 0.55 } else { 0.13 };
            *value += (target - *value) * speed;
        }
        f.summarize();
        let bass = f.bass;

        // A beat is a sudden rise of the bass above its recent average.
        self.since_beat += 1;
        f.beat *= 0.92;
        if bass > self.bass_mean * 1.22 + 0.04 && self.since_beat > 14 {
            f.beat = 1.0;
            f.beats += 1;
            self.since_beat = 0;
        }
        self.bass_mean += (bass - self.bass_mean) * 0.045;
    }
}

/// In-place radix-2 FFT; the length must be a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let (sin, cos) = (-2.0 * PI / len as f32).sin_cos();
        for start in (0..n).step_by(len) {
            let (mut wr, mut wi) = (1.0f32, 0.0f32);
            for k in start..start + len / 2 {
                let m = k + len / 2;
                let (tr, ti) = (re[m] * wr - im[m] * wi, re[m] * wi + im[m] * wr);
                (re[m], im[m]) = (re[k] - tr, im[k] - ti);
                re[k] += tr;
                im[k] += ti;
                (wr, wi) = (wr * cos - wi * sin, wr * sin + wi * cos);
            }
        }
        len *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, volume: f32, steps: usize) -> Frame {
        let mut a = Analyzer::default();
        for s in 0..steps {
            a.push((0..HOP).map(|i| ((s * HOP + i) as f32 * hz * 2.0 * PI / RATE).sin() * volume));
        }
        a.frame
    }

    fn loudest(f: &Frame) -> usize {
        (0..BANDS).max_by(|a, b| f.bands[*a].total_cmp(&f.bands[*b])).unwrap()
    }

    #[test]
    fn tones_land_in_their_band() {
        for hz in [60.0f32, 440.0, 1000.0, 8000.0] {
            let expected = (hz / LOWEST).ln() / (HIGHEST / LOWEST).ln() * BANDS as f32;
            let got = loudest(&tone(hz, 0.5, 40)) as f32;
            assert!((got - expected).abs() <= 1.6, "{hz} Hz: band {got}, expected {expected}");
        }
    }

    #[test]
    fn adapts_to_volume_but_not_to_silence() {
        let quiet = tone(440.0, 0.02, 60);
        assert!(quiet.bands[loudest(&quiet)] > 0.8);
        assert!(tone(440.0, 0.0, 60).bands.iter().all(|b| *b < 0.01));
    }

    #[test]
    fn counts_beats() {
        let mut a = Analyzer::default();
        // Two kicks per second for four seconds
        for s in 0..240usize {
            let kick = (-((s % 30) as f32) * 0.25).exp();
            a.push((0..HOP).map(|i| ((s * HOP + i) as f32 * 70.0 * 2.0 * PI / RATE).sin() * kick * 0.6));
        }
        assert!((6..=9).contains(&a.frame.beats), "{}", a.frame.beats);
    }
}
