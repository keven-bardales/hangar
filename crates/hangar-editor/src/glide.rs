//! Wheel notches that arrive row by row: a notch's rows are handed out over [`GLIDE`], eased
//! out, so the code and the diff move one row at a time instead of jumping three.

use std::time::{Duration, Instant};

/// How long a notch takes to arrive.
pub const GLIDE: Duration = Duration::from_millis(150);

/// The time of the first frame after a notch, handed out at once.
pub const FIRST_FRAME: Duration = Duration::from_millis(16);

/// The rows of notches still on their way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    start: Instant,
    distance: f32,
    /// Whole rows handed out so far.
    done: f32,
}

impl Glide {
    /// Adds `rows` at `now` to what `glide` still has to go; a notch the other way drops what
    /// was left.
    pub fn push(glide: &mut Option<Glide>, rows: f32, now: Instant) {
        let left = glide.map_or(0.0, |g| g.distance - g.done);
        let distance = if left * rows < 0.0 { rows } else { left + rows };
        *glide = Some(Glide { start: now, distance, done: 0.0 });
    }

    /// The whole rows due at `at`, and whether the glide has arrived.
    pub fn step(&mut self, at: Instant) -> (f32, bool) {
        let t = at.saturating_duration_since(self.start).as_secs_f32() / GLIDE.as_secs_f32();
        let t = t.clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        let want = if t >= 1.0 { self.distance } else { (self.distance * eased).round() };
        // A frame stamped before what was already handed out moves nothing rather than back.
        if want.abs() < self.done.abs() {
            return (0.0, t >= 1.0);
        }
        let step = want - self.done;
        self.done = want;
        (step, t >= 1.0)
    }
}

/// When the frame clock runs ahead of the system's, as in tests, a glide starts at the frame.
pub fn start(frame: Option<Instant>) -> Instant {
    frame.map_or(Instant::now(), |f| f.max(Instant::now()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notch_of_three_rows_arrives_one_row_at_a_time() {
        let start = Instant::now();
        let mut glide = None;
        Glide::push(&mut glide, 3.0, start);
        let mut g = glide.expect("started");
        let steps: Vec<f32> = (1..=10).map(|n| g.step(start + GLIDE * n / 10).0).collect();
        assert!(steps.iter().all(|s| *s == 0.0 || *s == 1.0), "a row at a time: {steps:?}");
        assert_eq!(steps.iter().sum::<f32>(), 3.0, "the whole notch: {steps:?}");
        assert!(steps.iter().filter(|s| **s == 1.0).count() == 3, "{steps:?}");
    }

    #[test]
    fn a_turn_starts_over() {
        let start = Instant::now();
        let mut glide = None;
        Glide::push(&mut glide, 3.0, start);
        Glide::push(&mut glide, -3.0, start);
        let (rows, done) = glide.expect("turned").step(start + GLIDE);
        assert_eq!((rows, done), (-3.0, true));
    }
}
