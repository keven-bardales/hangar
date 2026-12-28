//! The event log: what changed in each session and when, kept in `<state>/events.json` so a
//! client that was away, or a daemon that restarted, still has it.

use hangar_proto::{EVENTS_KEPT, LogEvent};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// The log's file in a state folder.
pub fn file_in(state: &Path) -> PathBuf {
    state.join("events.json")
}

pub struct Log {
    path: PathBuf,
    items: VecDeque<LogEvent>,
    next_seq: u64,
}

impl Log {
    /// The log saved at `path`, or an empty one when there is none or it does not read.
    pub fn load(path: PathBuf) -> Log {
        let items: VecDeque<LogEvent> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let next_seq = items.iter().map(|e| e.seq).max().map_or(1, |seq| seq + 1);
        Log { path, items, next_seq }
    }

    /// Records an event, numbering it, drops the oldest past [`EVENTS_KEPT`] and saves.
    pub fn push(&mut self, mut event: LogEvent) -> LogEvent {
        event.seq = self.next_seq;
        self.next_seq += 1;
        self.items.push_back(event.clone());
        while self.items.len() > EVENTS_KEPT {
            self.items.pop_front();
        }
        self.save();
        event
    }

    /// The events after `since`, in milliseconds since the epoch, oldest first.
    pub fn since(&self, since: u64) -> Vec<LogEvent> {
        self.items.iter().filter(|e| e.at_ms > since).cloned().collect()
    }

    /// Hands the log to the writer thread: it is saved under the state's lock, which must not
    /// wait for the disk.
    fn save(&self) {
        match serde_json::to_vec(&self.items) {
            Ok(bytes) => {
                crate::saves::queue(self.path.clone(), bytes, crate::saves::Flush::Durable)
            }
            Err(e) => {
                eprintln!("hangard: could not save the event log {}: {e}", self.path.display())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hangar_proto::What;

    fn event(at_ms: u64) -> LogEvent {
        LogEvent {
            at_ms,
            session: "a".into(),
            what: What::Finished { estado: None },
            ..LogEvent::default()
        }
    }

    #[test]
    fn the_log_is_numbered_bounded_and_read_back_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("hangard-events-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut log = Log::load(file_in(&dir));
        for at in 1..=(EVENTS_KEPT as u64 + 3) {
            log.push(event(at));
        }
        let since = log.since(EVENTS_KEPT as u64);
        assert!(crate::saves::flush(std::time::Duration::from_secs(10)), "saved");
        assert_eq!(since.iter().map(|e| e.at_ms).collect::<Vec<_>>(), vec![501, 502, 503]);
        let pushed = Log::load(file_in(&dir)).push(event(999));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(log.since(0).len(), EVENTS_KEPT);
        assert_eq!(log.since(0)[0].seq, 4, "the oldest fell off");
        assert_eq!(pushed.seq, EVENTS_KEPT as u64 + 4, "numbers keep growing after a restart");
    }
}
