//! A lock guard that logs where a lock was held, or waited for, long enough to stall the
//! daemon: every client request and the tick take the daemon's state lock, so one holder that
//! does slow work under it freezes all of them, and the log has to say which one it was.

use std::ops::{Deref, DerefMut};
use std::panic::Location;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a lock may be held, or waited for, before the log names the place. A tuning
/// choice: a key typed in the window waits this long at most before it is noticed.
pub const SLOW_LOCK: Duration = Duration::from_millis(500);

/// A held lock that remembers where and when it was taken.
pub struct Held<'a, T> {
    guard: MutexGuard<'a, T>,
    name: &'static str,
    at: &'static Location<'static>,
    since: Instant,
}

/// Takes `mutex` for the caller, even after a thread panicked holding it, and logs a wait
/// longer than [`SLOW_LOCK`] with the caller's place.
#[track_caller]
pub fn lock<'a, T>(mutex: &'a Mutex<T>, name: &'static str) -> Held<'a, T> {
    let at = Location::caller();
    let asked = Instant::now();
    let guard = mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let since = Instant::now();
    if let Some(line) = note(name, Slow::Waited, since.duration_since(asked), at) {
        eprintln!("{line}");
    }
    Held { guard, name, at, since }
}

/// What a slow lock line says happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slow {
    /// The place waited this long for the lock.
    Waited,
    /// The place held the lock this long.
    Held,
}

/// The log line for a lock `took` long at `at`, once it passed [`SLOW_LOCK`].
pub fn note(name: &str, slow: Slow, took: Duration, at: &Location) -> Option<String> {
    if took < SLOW_LOCK {
        return None;
    }
    let (ms, file, line) = (took.as_millis(), at.file(), at.line());
    Some(match slow {
        Slow::Waited => format!("hangard: waited {ms} ms for the {name} lock at {file}:{line}"),
        Slow::Held => format!("hangard: the {name} lock was held {ms} ms from {file}:{line}"),
    })
}

impl<T> Drop for Held<'_, T> {
    fn drop(&mut self) {
        if let Some(line) = note(self.name, Slow::Held, self.since.elapsed(), self.at) {
            eprintln!("{line}");
        }
    }
}

impl<T> Deref for Held<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> DerefMut for Held<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_held_or_waited_for_past_the_limit_is_named_with_its_place() {
        let at = Location::caller();
        let place = format!("{}:{}", at.file(), at.line());
        let quick = SLOW_LOCK - Duration::from_millis(1);
        assert_eq!(note("state", Slow::Held, quick, at), None);
        assert_eq!(
            note("state", Slow::Held, Duration::from_millis(4_210), at),
            Some(format!("hangard: the state lock was held 4210 ms from {place}"))
        );
        assert_eq!(
            note("state", Slow::Waited, Duration::from_millis(9_000), at),
            Some(format!("hangard: waited 9000 ms for the state lock at {place}"))
        );
    }

    #[test]
    fn the_guard_reads_and_writes_the_value_and_lets_go_when_dropped() {
        let mutex = Mutex::new(1);
        {
            let mut held = lock(&mutex, "test");
            *held += 1;
            assert_eq!(held.at.file(), file!(), "the place is the caller's");
        }
        assert_eq!(*mutex.try_lock().expect("let go"), 2);
    }
}
