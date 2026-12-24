//! Drives the visuals from Spotify's own analysis of a song, for systems where the sound itself
//! cannot be read back: phones, which only control another player, and macOS.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::spectrum::BANDS;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Segment {
    start: f32,
    /// Seconds until the loudest point
    attack: f32,
    /// Loudness in dB at the start and at the loudest point
    from: f32,
    peak: f32,
    /// Strength of the twelve notes, 0..1
    notes: [f32; 12],
    /// How bright the sound is; negative is dull
    brightness: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Analysis {
    segments: Vec<Segment>,
    beats: Vec<f32>,
    /// Loudest segment in dB
    ceiling: f32,
}

impl Analysis {
    pub fn parse(v: &Value) -> Option<Self> {
        let number = |v: &Value| v.as_f64().unwrap_or(0.0) as f32;
        let segments: Vec<Segment> = v["segments"]
            .as_array()?
            .iter()
            .map(|s| Segment {
                start: number(&s["start"]),
                attack: number(&s["loudness_max_time"]).max(0.01),
                from: number(&s["loudness_start"]),
                peak: number(&s["loudness_max"]),
                notes: std::array::from_fn(|i| number(&s["pitches"][i])),
                brightness: number(&s["timbre"][1]),
            })
            .collect();
        let beats = v["beats"].as_array()?.iter().map(|b| number(&b["start"])).collect();
        let ceiling = segments.iter().map(|s| s.peak).fold(f32::MIN, f32::max);
        (!segments.is_empty()).then_some(Self { segments, beats, ceiling })
    }

    /// Beats passed at `at` seconds, and the time since the last one.
    pub fn beat(&self, at: f32) -> (u32, f32) {
        let passed = self.beats.partition_point(|b| *b <= at);
        (passed as u32, passed.checked_sub(1).map_or(f32::MAX, |i| at - self.beats[i]))
    }

    /// Band levels (0..1) at `at` seconds: the notes being played, spread over the octaves and
    /// weighted by how bright and how loud the moment is.
    pub fn bands(&self, at: f32) -> [f32; BANDS] {
        let i = self.segments.partition_point(|s| s.start <= at);
        let Some(s) = i.checked_sub(1).map(|i| &self.segments[i]) else { return [0.0; BANDS] };
        let next = self.segments.get(i);
        let since = at - s.start;
        let loud = if since < s.attack {
            s.from + (s.peak - s.from) * since / s.attack
        } else {
            let end = next.map_or(s.start + 1.0, |n| n.start);
            let left = ((at - s.start - s.attack) / (end - s.start - s.attack).max(0.01)).min(1.0);
            s.peak + (next.map_or(-60.0, |n| n.from) - s.peak) * left
        };
        let level = ((loud - self.ceiling + 32.0) / 32.0).clamp(0.0, 1.0);
        let (_, since_beat) = self.beat(at);
        let kick = (-since_beat * 9.0).exp();
        let tilt = (s.brightness / 160.0).clamp(-1.0, 1.0);
        std::array::from_fn(|b| {
            let x = b as f32 / (BANDS - 1) as f32;
            // Eight octaves across the bands, so neighbours show different notes.
            let note = x * 8.0 * 12.0 % 12.0;
            let (lo, t) = (note as usize % 12, note.fract());
            let tone = s.notes[lo] * (1.0 - t) + s.notes[(lo + 1) % 12] * t;
            let shape = 1.0 - (x - 0.35 - 0.22 * tilt).abs() * 0.75;
            let bass = kick * (1.0 - x * 4.5).max(0.0);
            (level * (0.25 + 0.75 * tone * tone) * shape + bass * level * 0.75).clamp(0.0, 1.0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn song() -> Analysis {
        let mut c = [0.1; 12];
        c[0] = 1.0;
        let segment = |start: f32, loud: f32| json!({"start": start, "loudness_start": loud - 10.0, "loudness_max": loud,
            "loudness_max_time": 0.1, "pitches": c, "timbre": [0, 20, 0]});
        let v = json!({"segments": [segment(0.0, -40.0), segment(1.0, -5.0)], "beats": [{"start": 0.5}, {"start": 1.0}]});
        Analysis::parse(&v).unwrap()
    }

    #[test]
    fn louder_moments_are_taller() {
        let a = song();
        let sum = |at: f32| a.bands(at).iter().sum::<f32>();
        assert!(sum(1.1) > sum(0.2) + 3.0, "{} {}", sum(1.1), sum(0.2));
        assert!(a.bands(1.1).iter().all(|b| (0.0..=1.0).contains(b)));
        assert_eq!(a.bands(-1.0), [0.0; BANDS]);
        assert!(sum(60.0) < 0.01, "silent after the end");
    }

    #[test]
    fn counts_beats() {
        let a = song();
        assert_eq!(a.beat(0.2).0, 0);
        assert_eq!(a.beat(0.6).0, 1);
        let (n, since) = a.beat(1.25);
        assert!(n == 2 && (since - 0.25).abs() < 1e-4);
    }

    #[test]
    fn rejects_other_answers() {
        assert!(Analysis::parse(&json!({"error": "not found"})).is_none());
    }
}
