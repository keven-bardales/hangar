//! Timings of the path from a key or a wheel notch to the frame that answers it, written to
//! stderr when `HANGAR_TRACE_LATENCY=1`. The daemon, the client and the window each log their
//! own stretch; with the variable unset every call is one load of a cached flag.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The variable that turns the timings on.
pub const ENV: &str = "HANGAR_TRACE_LATENCY";

/// Whether this process logs its timings.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var(ENV).is_ok_and(|v| v == "1"))
}

/// Writes one timing as `<who>: latency <stage> <ms> ms`.
pub fn log(who: &str, stage: &str, took: Duration) {
    if on() {
        eprintln!("{who}: latency {stage} {:.2} ms", took.as_secs_f64() * 1000.0);
    }
}

/// Microseconds since this process first asked, plus one, so 0 can mean "no moment".
fn stamp() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64 + 1
}

/// A moment kept until something answers it: the first event of a run sets it, later ones
/// leave it, and the answer takes it, so a burst of keys is timed from its first key.
pub struct Mark(AtomicU64);

impl Mark {
    pub const fn new() -> Mark {
        Mark(AtomicU64::new(0))
    }

    /// Keeps now, unless a moment is already waiting; nothing while timings are off.
    pub fn set(&self) {
        if on() {
            let _ = self.0.compare_exchange(0, stamp(), Ordering::AcqRel, Ordering::Acquire);
        }
    }

    /// How long ago the waiting moment was, and forgets it.
    pub fn take(&self) -> Option<Duration> {
        match self.0.swap(0, Ordering::AcqRel) {
            0 => None,
            at => Some(Duration::from_micros(stamp().saturating_sub(at))),
        }
    }
}

impl Default for Mark {
    fn default() -> Mark {
        Mark::new()
    }
}

/// Set when output answering a key reaches the window's client; taken by the next frame.
pub static ECHOED: Mark = Mark::new();

/// Set when a wheel notch reaches the window's update; taken by the next frame.
pub static WHEELED: Mark = Mark::new();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_taken_once() {
        let mark = Mark(AtomicU64::new(stamp()));
        assert!(mark.take().is_some());
        assert!(mark.take().is_none());
    }
}
