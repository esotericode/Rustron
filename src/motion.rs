//! Motion that never restarts, and frame times without jitter.
use std::time::{Duration, Instant};

/// How quickly the menu settles. About 90% of the way in 140 ms.
pub const RATE: f64 = 28.;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spring {
    pub at: f64,
    pub speed: f64,
}
impl Spring {
    pub fn new(at: f64) -> Self {
        Self { at, speed: 0. }
    }
    /// Go somewhere immediately, without animating.
    pub fn snap(&mut self, at: f64) {
        *self = Self::new(at);
    }
    /// Displace the position and keep the speed.
    pub fn shift(&mut self, by: f64, limit: f64) {
        self.at = (self.at + by).clamp(-limit, limit);
    }
    pub fn step(&mut self, target: f64, dt: f64, instant: bool) -> bool {
        self.step_at(RATE, target, dt, instant)
    }
    /// Advance a critically damped spring. This is the exact solution, so the
    /// path is the same at any frame rate and a late frame cannot overshoot.
    /// Returns whether anything moved.
    pub fn step_at(&mut self, rate: f64, target: f64, dt: f64, instant: bool) -> bool {
        if self.at == target && self.speed == 0. {
            return false;
        }
        let x = self.at - target;
        let j = (self.speed + rate * x) * dt;
        let decay = (-rate * dt).exp();
        self.at = target + (x + j) * decay;
        self.speed = (self.speed - rate * j) * decay;
        if instant || ((self.at - target).abs() < 0.0005 && self.speed.abs() < 0.02) {
            self.snap(target);
        }
        true
    }
}

/// Turns the times at which frames start into the times at which the screen
/// shows them. The processor wakes a little early or late, but a screen
/// refreshes evenly. Moving by the measured time would show as tiny stutters.
pub struct Pacer {
    period: f64,
    last: Option<Instant>,
    /// Measured time that has not been animated yet.
    debt: f64,
    misses: u32,
}
impl Pacer {
    pub fn new(hz: f32) -> Self {
        let hz = if (20. ..=500.).contains(&hz) { hz } else { 60. };
        Self {
            period: 1. / hz as f64,
            last: None,
            debt: 0.,
            misses: 0,
        }
    }
    /// The menu came to rest. The next frame has no previous one.
    pub fn rest(&mut self) {
        self.last = None;
        self.debt = 0.;
    }
    pub fn step(&mut self, now: Instant) -> f64 {
        let Some(last) = self.last.replace(now) else {
            return self.period;
        };
        self.advance((now - last).min(Duration::from_millis(250)).as_secs_f64())
    }
    fn advance(&mut self, elapsed: f64) -> f64 {
        self.debt += elapsed;
        let frames = (self.debt / self.period).round();
        let off = (self.debt - frames * self.period).abs() / self.period;
        // The screen does not run at the rate it reports, or nothing waits for it.
        self.misses = if frames < 1. || off > 0.4 {
            (self.misses + 2).min(40)
        } else {
            self.misses.saturating_sub(1)
        };
        let dt = if self.misses > 20 {
            self.debt
        } else {
            frames * self.period
        };
        self.debt -= dt;
        dt.min(0.05)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_path_at_any_frame_rate() {
        let run = |fps: usize| {
            let mut s = Spring::new(1.);
            for _ in 0..fps / 10 {
                s.step(0., 1. / fps as f64, false);
            }
            s.at
        };
        assert!((run(60) - run(240)).abs() < 1e-9);
        assert!(run(60) > 0. && run(60) < 0.3);
    }
    #[test]
    fn settles_exactly_and_stops() {
        let mut s = Spring::new(3.);
        let frames = (0..200).take_while(|_| s.step(0., 1. / 60., false)).count();
        assert!(frames < 40, "{frames}");
        assert_eq!(s, Spring::default());
    }
    #[test]
    fn jitter_is_removed_and_time_is_kept() {
        let mut p = Pacer::new(60.);
        let (mut real, mut shown) = (0., 0.);
        for i in 0..600 {
            let jitter = [0.002, -0.003, 0.001, 0., 0.0025, -0.0025][i % 6];
            // One missed refresh in between.
            let elapsed = if i == 300 { 2. / 60. } else { 1. / 60. + jitter };
            real += elapsed;
            let dt = p.advance(elapsed);
            shown += dt;
            let frames = dt * 60.;
            assert!((frames - frames.round()).abs() < 1e-6 && frames > 0.5, "{frames}");
        }
        assert!((real - shown).abs() < 0.01);
    }
    #[test]
    fn an_unknown_refresh_rate_falls_back_to_real_time() {
        let mut p = Pacer::new(60.);
        let shown: Vec<f64> = (0..200).map(|_| p.advance(1. / 144.)).collect();
        assert!(shown[150..].iter().all(|dt| (dt - 1. / 144.).abs() < 1e-6));
        assert!((shown.iter().sum::<f64>() - 200. / 144.).abs() < 0.01);
    }
}
