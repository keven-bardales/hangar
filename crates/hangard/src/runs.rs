//! The heavy commands agents run through the machine's queue (`hangar_core::runs`): read every
//! [`POLL`], measured while they run, kept after they end in the profile's state folder, and
//! sent to the clients that follow them.

use crate::daemon::Daemon;
use hangar_core::ids::now_ms;
use hangar_core::runs::system::{self, Cpu, Probe};
use hangar_core::runs::{self, Machine, RunSession, RunsReport, Tracker};
use hangar_proto::DaemonMessage;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// How often the queue's folder is read. An empty folder costs a stat and a listing.
pub const POLL: Duration = Duration::from_secs(2);
/// While nothing runs, the machine's memory and processor reach followers at most this often,
/// so an idle window is not redrawn every reading.
const IDLE_MACHINE_EVERY_MS: u64 = 10_000;

pub struct Runs {
    state: Mutex<State>,
}

struct State {
    dir: PathBuf,
    history: PathBuf,
    tracker: Tracker,
    cpu: Cpu,
    machine: Option<Machine>,
    /// What followers last got, as compared, and when.
    sent: Option<(String, u64)>,
}

impl Runs {
    /// The runs of the queue in `dir`, with the finished ones kept under `state_dir`.
    pub fn new(dir: PathBuf, state_dir: &Path) -> Runs {
        let history = state_dir.join(runs::HISTORY_FILE);
        let tracker = Tracker::new(runs::load_history(&history));
        let state = State { dir, history, tracker, cpu: Cpu::default(), machine: None, sent: None };
        Runs { state: Mutex::new(state) }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Everything known now, each run named with its session from `sessions`.
    pub fn report(&self, sessions: &[RunSession]) -> RunsReport {
        let mut state = self.lock();
        if state.machine.is_none() {
            let machine = system::machine(&mut state.cpu);
            state.machine = machine;
        }
        let mut report = state.tracker.report(now_ms(), state.machine);
        runs::attach_sessions(&mut report.runs, sessions);
        report
    }

    /// Reads the folder once and returns the report followers should get now, if any.
    fn poll(&self, sessions: &[RunSession], followed: bool) -> Option<RunsReport> {
        let now = now_ms();
        let mut state = self.lock();
        let machine = system::machine(&mut state.cpu);
        state.machine = machine;
        let busy = state.tracker.busy() || runs::has_entries(&state.dir);
        let mut ended = Vec::new();
        if busy {
            let probe = Probe::take();
            let queue = runs::read_queue(&state.dir, now, &|pid| probe.alive(pid));
            // Named before they can end, so a finished run keeps its session's name.
            state.tracker.attach_sessions(sessions);
            ended = state.tracker.observe(&queue, now);
            state.tracker.measure(&|pid| probe.tree_mb(pid));
            state.tracker.attach_sessions(sessions);
        }
        if !ended.is_empty()
            && let Err(e) = runs::save_history(&state.history, state.tracker.finished())
        {
            eprintln!("hangard: could not keep the finished runs: {e}");
        }
        if !followed {
            state.sent = None;
            return None;
        }
        let mut report = state.tracker.report(now, state.machine);
        runs::attach_sessions(&mut report.runs, sessions);
        let compared = compared(&report);
        let (runs_changed, last_at) = match &state.sent {
            Some((before, at)) => (runs_part(before) != runs_part(&compared), *at),
            None => (true, 0),
        };
        let machine_changed = state.sent.as_ref().is_none_or(|(before, _)| *before != compared);
        let due = runs_changed
            || (machine_changed
                && (state.tracker.busy() || now.saturating_sub(last_at) >= IDLE_MACHINE_EVERY_MS));
        if !due {
            return None;
        }
        state.sent = Some((compared, now));
        Some(report)
    }
}

/// What decides whether followers hear of a reading: the runs as they are, and the machine
/// rounded to 100 MB and 5 % so its small moves do not count.
fn compared(report: &RunsReport) -> String {
    let runs = serde_json::to_string(&report.runs).unwrap_or_default();
    let machine = report
        .machine
        .map(|m| format!("{}/{}", m.available_mb / 100, m.cpu_percent.unwrap_or(0) / 5))
        .unwrap_or_default();
    format!("{machine}\n{runs}")
}

fn runs_part(compared: &str) -> &str {
    compared.split_once('\n').map_or("", |(_, runs)| runs)
}

/// Reads the queue every [`POLL`] for as long as the daemon runs.
pub fn keep_watching(daemon: &Arc<Daemon>) {
    loop {
        let sessions = daemon.run_sessions();
        let followed = daemon.runs_followed();
        if let Some(report) = daemon.runs.poll(&sessions, followed) {
            daemon.push_runs(DaemonMessage::Runs { id: None, report });
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hangard-runs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("queue").join("tickets")).unwrap();
        dir
    }

    #[test]
    fn a_reading_reaches_followers_only_when_it_changes_and_a_run_is_kept_on_disk() {
        let dir = scratch("poll");
        let runs = Runs::new(dir.join("queue"), &dir.join("state"));
        // This test's own process plays the shell, so it is alive for the probe.
        let me = std::process::id();
        let since = now_ms();
        let slot = format!(r#"{{"pid":{me},"command":"cargo test","pane":"p1","since":{since}}}"#);
        std::fs::write(dir.join("queue").join("slot.json"), slot).unwrap();
        let sessions =
            vec![RunSession { id: "p1".into(), title: "Login".into(), folder: "w".into() }];

        assert!(runs.poll(&sessions, false).is_none(), "nobody follows");
        let first = runs.poll(&sessions, true).expect("a follower gets the first reading");
        assert_eq!(first.runs[0].command, "cargo test");
        assert_eq!(first.runs[0].session.as_ref().unwrap().title, "Login");

        std::fs::remove_file(dir.join("queue").join("slot.json")).unwrap();
        let ended = runs.poll(&sessions, true).expect("the end of a run is news");
        assert_eq!(ended.runs[0].state, hangar_core::runs::RunState::Finished);
        assert!(runs.poll(&sessions, true).is_none(), "nothing changed since");

        let kept = runs::load_history(&dir.join("state").join(runs::HISTORY_FILE));
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].session.as_ref().unwrap().title, "Login");
        let restarted = Runs::new(dir.join("queue"), &dir.join("state"));
        assert_eq!(restarted.report(&[]).runs.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
