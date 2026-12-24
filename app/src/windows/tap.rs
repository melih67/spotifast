//! Reads back what Soloist plays, using Windows' per-process loopback capture.

use std::collections::VecDeque;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat};

use crate::spectrum::{Analyzer, HOP, RATE, Tap};

/// Stereo 32-bit float
const FRAME_BYTES: usize = 8;

pub const AVAILABLE: bool = true;

/// Feed `tap` with what process `pid` is playing until nobody is watching.
pub async fn listen(tap: &Arc<Tap>, pid: u32) -> Result<()> {
    let tap = tap.clone();
    tokio::task::spawn_blocking(move || capture(&tap, pid).map_err(|e| anyhow!("{e}"))).await?
}

fn capture(tap: &Tap, pid: u32) -> Result<(), wasapi::WasapiError> {
    let _ = wasapi::initialize_mta();
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE as usize, 2, None);
    let mut client = AudioClient::new_application_loopback_client(pid, true)?;
    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
    client.initialize_client(&format, Direction::Capture, mode, None)?;
    let ready = client.set_get_eventhandle()?;
    let source = client.get_audiocaptureclient()?;
    client.start_stream()?;

    let mut analyzer = Analyzer::default();
    let mut queue = VecDeque::new();
    while tap.wanted() {
        // Nothing arrives while paused; start over, as Soloist may have been restarted.
        if ready.wait_for_event(1000).is_err() {
            break;
        }
        while source.get_next_packet_size()?.unwrap_or(0) > 0 {
            source.read_from_device_to_deque(&mut queue)?;
        }
        while queue.len() >= HOP * FRAME_BYTES {
            let step: Vec<u8> = queue.drain(..HOP * FRAME_BYTES).collect();
            let sample = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            tap.feed(&mut analyzer, step.chunks_exact(FRAME_BYTES).map(|f| (sample(f) + sample(&f[4..])) * 0.5));
        }
    }
    client.stop_stream()
}
