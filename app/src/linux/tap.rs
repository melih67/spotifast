//! Reads back Soloist's stream from PipeWire or PulseAudio.

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::spectrum::{Analyzer, HOP, Tap};

async fn pactl(what: &str) -> Vec<Value> {
    let out = Command::new("pactl").args(["-f", "json", "list", what]).stdin(Stdio::null()).output().await;
    out.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or_default()
}

/// Mixer index of the playback stream owned by process `pid`.
fn find_stream(pid: &str, clients: &[Value], inputs: &[Value]) -> Option<u64> {
    let number = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok());
    let ours: Vec<u64> = clients
        .iter()
        .filter(|c| c["properties"]["application.process.id"].as_str() == Some(pid))
        .filter_map(|c| number(&c["index"]))
        .collect();
    let input = inputs.iter().find(|i| number(&i["client"]).is_some_and(|c| ours.contains(&c)))?;
    number(&input["index"])
}

pub const AVAILABLE: bool = true;

/// Feed `tap` with what process `pid` is playing until nobody is watching or the stream ends.
pub async fn listen(tap: &Arc<Tap>, pid: u32) -> Result<()> {
    let (clients, inputs) = tokio::join!(pactl("clients"), pactl("sink-inputs"));
    let stream = find_stream(&pid.to_string(), &clients, &inputs).context("nothing is playing")?;
    let mut child = Command::new("parec")
        .arg(format!("--monitor-stream={stream}"))
        .args(["--format=float32le", "--rate=44100", "--channels=1", "--latency-msec=15"])
        .args(["--client-name=Spotifast", "--stream-name=Visuals"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut out = child.stdout.take().expect("piped");
    let mut analyzer = Analyzer::default();
    let mut bytes = [0u8; HOP * 4];
    while tap.wanted() {
        // Paused streams deliver nothing; look the stream up again, as a new song may replace it.
        match tokio::time::timeout(Duration::from_secs(1), out.read_exact(&mut bytes)).await {
            Err(_) => break,
            Ok(r) => r?,
        };
        let samples = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        tap.feed(&mut analyzer, samples);
    }
    let _ = child.kill().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_our_stream_is_tapped() {
        let client = |i: &str, pid: &str| json!({"index": i, "properties": {"application.process.id": pid}});
        let clients = [client("5", "100"), client("6", "200")];
        let inputs = [json!({"index": 50, "client": "5"}), json!({"index": 60, "client": "6"})];
        assert_eq!(find_stream("200", &clients, &inputs), Some(60));
        assert_eq!(find_stream("300", &clients, &inputs), None);
    }
}
