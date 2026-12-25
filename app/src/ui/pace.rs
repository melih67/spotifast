//! Measures how smoothly things move, for the log.

use std::time::Duration;

/// A longer pause between two frames means that nothing moved in between.
const PAUSE: Duration = Duration::from_millis(100);
const WORTH_REPORTING: Duration = Duration::from_millis(800);

#[derive(Default)]
pub struct Pace {
    last: Option<Duration>,
    moved: Duration,
    frames: u32,
    slowest: Duration,
    work: f32,
}

impl Pace {
    /// Count a frame drawn at `now`. `moving` tells whether the next one follows at once, `work` how
    /// long the previous one took to make in seconds. Answers when a movement has ended.
    pub fn frame(&mut self, now: Duration, moving: bool, work: f32) -> Option<String> {
        if let Some(gap) = self.last.map(|last| now.saturating_sub(last)).filter(|gap| *gap < PAUSE) {
            self.moved += gap;
            self.frames += 1;
            self.slowest = self.slowest.max(gap);
            self.work += work;
        }
        self.last = moving.then_some(now);
        if moving && self.moved < Duration::from_secs(5) {
            return None;
        }
        let done = std::mem::replace(self, Self { last: self.last, ..Self::default() });
        (done.moved >= WORTH_REPORTING).then(|| {
            let seconds = done.moved.as_secs_f32();
            format!(
                "moved for {seconds:.1} s at {:.0} frames per second, {:.1} ms of work each, longest gap {:.0} ms",
                done.frames as f32 / seconds,
                done.work * 1000.0 / done.frames as f32,
                done.slowest.as_secs_f32() * 1000.0
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_the_rate_of_a_movement() {
        let mut pace = Pace::default();
        let at = |i: u32| Duration::from_secs(1) + Duration::from_secs(1) * i / 120;
        for i in 0..120 {
            assert_eq!(pace.frame(at(i), true, 0.002), None);
        }
        let report = pace.frame(at(120), false, 0.002).unwrap();
        assert!(report.starts_with("moved for 1.0 s at 120 frames per second, 2.0 ms"), "{report}");
        // Standing still is not a slow movement.
        assert_eq!(pace.frame(at(300), true, 0.002), None);
        assert_eq!(pace.frame(at(301), false, 0.002), None);
    }
}
