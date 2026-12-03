//! Heavy commands agents run on this machine: tests, builds, installs, browser runs.
//!
//! A machine-wide queue outside Hangar (`heavy-queue.mjs`, a Claude Code hook) lets one heavy
//! command run at a time. It keeps its state in a folder, `~/.cache/claude-heavy-queue` unless
//! `HEAVY_QUEUE_DIR` names another:
//!
//! - `slot.json`: the command running now, `{pid, command, kind, mb, cwd, pane, since}`. `pid`
//!   is the shell that runs it; the command is a descendant of that shell.
//! - `tickets/<15-digit epoch ms>-<pid>.json`: the commands waiting, in arrival order, each
//!   `{pid, command, kind, mb, cwd, pane, queuePid, since}`. The pid in the name is the queue
//!   process that waits; older tickets are empty files.
//!
//! A run ends when its shell exits; nobody writes an end record. This module reads that folder
//! (never writing or deleting there), follows each run from queued to finished in a
//! [`Tracker`], measures the memory of a running command's whole process tree and of the
//! machine, and keeps the last finished runs so they can be shown after a restart.

use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

pub mod system;

/// How many finished runs are kept, in memory and on disk.
pub const KEEP_FINISHED: usize = 50;
/// A ticket older than this no longer waits: the queue gives up after 15 minutes, plus margin.
/// Process ids get reused, so an old ticket of a live pid is not trusted.
pub const MAX_TICKET_MS: u64 = 20 * 60 * 1000;
/// A slot held longer than this is stale for the queue too.
pub const MAX_HOLD_MS: u64 = 2 * 60 * 60 * 1000;
/// The file under a profile's state folder that keeps the finished runs.
pub const HISTORY_FILE: &str = "runs.json";

/// The queue's folder: `HEAVY_QUEUE_DIR`, else `~/.cache/claude-heavy-queue`.
pub fn queue_dir() -> PathBuf {
    match std::env::var_os("HEAVY_QUEUE_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => crate::config::home().join(".cache").join("claude-heavy-queue"),
    }
}

/// What a slot or a ticket says about a command. Every field may be missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// The shell that runs the command, when the file says.
    pub pid: Option<u32>,
    pub command: String,
    /// The estimated memory class, such as `cargo-test`.
    pub kind: Option<String>,
    /// The estimated peak memory in MB.
    pub mb: Option<u64>,
    pub cwd: Option<String>,
    /// `HANGAR_PANE_ID` of the agent's pane, which is its Hangar session id.
    pub pane: Option<String>,
    /// When it was queued (a ticket) or began running (the slot), in epoch ms.
    pub since_ms: Option<u64>,
}

impl Request {
    /// Reads a slot or ticket body. `None` for an empty or broken file.
    pub fn parse(text: &str) -> Option<Request> {
        let value: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
        let object = value.as_object()?;
        let number = |key: &str| object.get(key).and_then(serde_json::Value::as_u64);
        let string = |key: &str| {
            object
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
                .filter(|s| !s.is_empty())
        };
        Some(Request {
            pid: number("pid").and_then(|pid| u32::try_from(pid).ok()).filter(|pid| *pid > 0),
            command: string("command").unwrap_or_default(),
            kind: string("kind"),
            mb: number("mb"),
            cwd: string("cwd"),
            pane: string("pane"),
            since_ms: number("since"),
        })
    }
}

/// A command waiting its turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    /// The file name without `.json`, which is also its place in the queue.
    pub name: String,
    pub queued_ms: u64,
    /// The queue process that waits, alive as long as the ticket counts.
    pub queue_pid: u32,
    pub request: Request,
}

/// The queue as the folder holds it, stale entries already left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Queue {
    /// The command running now. Its `since_ms` is always set.
    pub slot: Option<Request>,
    /// The commands waiting, first in line first.
    pub tickets: Vec<Ticket>,
}

impl Queue {
    pub fn is_empty(&self) -> bool {
        self.slot.is_none() && self.tickets.is_empty()
    }
}

/// `<15-digit epoch ms>-<pid>.json` as its time and pid.
pub fn parse_ticket_name(name: &str) -> Option<(u64, u32)> {
    let stem = name.strip_suffix(".json")?;
    let (since, pid) = stem.split_once('-')?;
    Some((since.parse().ok()?, pid.parse().ok()?))
}

/// Whether the folder holds anything at all, without reading a file: a run needs a slot or a
/// ticket, so an empty folder costs one stat and one directory listing.
pub fn has_entries(dir: &Path) -> bool {
    dir.join("slot.json").exists()
        || std::fs::read_dir(dir.join("tickets"))
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(false)
}

/// Reads the queue in `dir`. `alive` says whether a process id still runs. Tickets are read
/// before the slot: the queue takes the slot before it removes the ticket, so a run is never
/// missed between the two. Nothing in the folder is written or removed.
pub fn read_queue(dir: &Path, now_ms: u64, alive: &dyn Fn(u32) -> bool) -> Queue {
    let mut names: Vec<String> = std::fs::read_dir(dir.join("tickets"))
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .filter(|n| n.ends_with(".json"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let tickets = names
        .into_iter()
        .filter_map(|name| {
            let (queued_ms, queue_pid) = parse_ticket_name(&name)?;
            if now_ms.saturating_sub(queued_ms) >= MAX_TICKET_MS || !alive(queue_pid) {
                return None;
            }
            let text = std::fs::read_to_string(dir.join("tickets").join(&name)).unwrap_or_default();
            let request = Request::parse(&text).unwrap_or_default();
            let name = name.trim_end_matches(".json").to_string();
            Some(Ticket { name, queued_ms, queue_pid, request })
        })
        .collect();
    let slot = read_slot(&dir.join("slot.json"), now_ms, alive);
    Queue { slot, tickets }
}

fn read_slot(path: &Path, now_ms: u64, alive: &dyn Fn(u32) -> bool) -> Option<Request> {
    let text = std::fs::read_to_string(path).ok()?;
    // An empty slot is one being written: the next reading sees it whole.
    let mut request = Request::parse(&text)?;
    let pid = request.pid?;
    let since = match request.since_ms {
        Some(since) => since,
        None => modified_ms(path)?,
    };
    if now_ms.saturating_sub(since) >= MAX_HOLD_MS || !alive(pid) {
        return None;
    }
    request.since_ms = Some(since);
    Some(request)
}

fn modified_ms(path: &Path) -> Option<u64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

/// Where a run is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunState {
    /// Waiting behind other commands.
    #[default]
    Queued,
    /// First in line with nothing running: the queue waits until the machine has room.
    WaitingMemory,
    Running,
    /// It ran and its shell ended.
    Finished,
    /// It left the queue without running: it gave up waiting, or its shell was closed.
    Left,
}

impl RunState {
    /// The word the window and `hangar runs` show.
    pub fn label(self) -> &'static str {
        match self {
            RunState::Queued => "en cola",
            RunState::WaitingMemory => "esperando memoria",
            RunState::Running => "corriendo",
            RunState::Finished => "terminó",
            RunState::Left => "salió de la cola",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, RunState::Queued | RunState::WaitingMemory | RunState::Running)
    }
}

/// The Hangar session a run belongs to, as it was when the run was last seen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSession {
    pub id: String,
    pub title: String,
    /// The session's folder name.
    #[serde(default)]
    pub folder: String,
}

/// One heavy command, from the moment it was queued until its shell ended.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Stable for the run's life: its ticket's name, or `<pid>-<started>` without one.
    pub id: String,
    #[serde(default)]
    pub state: RunState,
    /// Its place in the queue, 1 for the first, while queued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    pub command: String,
    /// The shell that runs it.
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub kind: Option<String>,
    /// The queue's estimate of its peak memory, in MB.
    #[serde(default)]
    pub estimate_mb: Option<u64>,
    #[serde(default)]
    pub cwd: Option<String>,
    /// `HANGAR_PANE_ID` of the agent that ran it.
    #[serde(default)]
    pub pane: Option<String>,
    #[serde(default)]
    pub session: Option<RunSession>,
    /// When it was queued, in epoch ms; `None` when it was first seen already running.
    #[serde(default)]
    pub queued_ms: Option<u64>,
    /// When it began running.
    #[serde(default)]
    pub started_ms: Option<u64>,
    /// When its shell was found gone, or it left the queue.
    #[serde(default)]
    pub ended_ms: Option<u64>,
    /// Its process tree's memory at the last measure, in MB, while it runs.
    #[serde(default)]
    pub memory_mb: Option<u64>,
    /// The most its process tree was measured at, in MB.
    #[serde(default)]
    pub peak_mb: Option<u64>,
    /// The ticket it came from, to follow it while it waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
}

impl Run {
    fn from_request(id: String, request: &Request) -> Run {
        let mut run = Run { id, ..Run::default() };
        run.fill(request);
        run
    }

    /// Takes what `request` says and the run does not know yet; a ticket's body can be written
    /// after its name.
    fn fill(&mut self, request: &Request) {
        if self.command.is_empty() {
            self.command = request.command.clone();
        }
        self.pid = self.pid.or(request.pid);
        self.kind = self.kind.take().or_else(|| request.kind.clone());
        self.estimate_mb = self.estimate_mb.or(request.mb);
        self.cwd = self.cwd.take().or_else(|| request.cwd.clone());
        self.pane = self.pane.take().or_else(|| request.pane.clone());
    }

    /// How long it waited in the queue, up to `now_ms` while it still waits.
    pub fn waited_ms(&self, now_ms: u64) -> Option<u64> {
        let queued = self.queued_ms?;
        let until = self.started_ms.or(self.ended_ms).unwrap_or(now_ms);
        Some(until.saturating_sub(queued))
    }

    /// How long it ran, up to `now_ms` while it still runs.
    pub fn ran_ms(&self, now_ms: u64) -> Option<u64> {
        let started = self.started_ms?;
        Some(self.ended_ms.unwrap_or(now_ms).saturating_sub(started))
    }

    /// Its state in words, with its place while queued: `en cola #2`.
    pub fn state_text(&self) -> String {
        match (self.state, self.position) {
            (RunState::Queued, Some(n)) => format!("en cola #{n}"),
            (state, _) => state.label().to_string(),
        }
    }

    /// How long it waited and ran: `esperó 1 min 2 s · corre 3 min 0 s`.
    pub fn time_text(&self, now_ms: u64) -> String {
        let mut parts = Vec::new();
        if let Some(waited) = self.waited_ms(now_ms).filter(|w| *w >= 1000) {
            let verb = if self.state.is_active() && self.started_ms.is_none() {
                "espera"
            } else {
                "esperó"
            };
            parts.push(format!("{verb} {}", format_duration(waited)));
        }
        if let Some(ran) = self.ran_ms(now_ms) {
            let verb = if self.state == RunState::Running { "corre" } else { "duró" };
            parts.push(format!("{verb} {}", format_duration(ran)));
        }
        parts.join(" · ")
    }

    /// Its memory against the estimate: `2,1 GB · pico 2,5 GB de 2,0 GB estimados`.
    pub fn memory_text(&self) -> String {
        let mut parts = Vec::new();
        if self.state == RunState::Running
            && let Some(now) = self.memory_mb
        {
            parts.push(format_mb(now));
        }
        if let Some(peak) = self.peak_mb {
            parts.push(format!("pico {}", format_mb(peak)));
        }
        let estimate = self.estimate_mb.map(|mb| format!("{} estimados", format_mb(mb)));
        match (parts.is_empty(), estimate) {
            (true, Some(estimate)) => estimate,
            (false, Some(estimate)) => format!("{} de {estimate}", parts.join(" · ")),
            (_, None) => parts.join(" · "),
        }
    }

    /// Who ran it: its session's title, else the folder it ran in.
    pub fn who(&self) -> String {
        if let Some(session) = &self.session {
            return session.title.clone();
        }
        let folder = self.cwd.as_deref().unwrap_or_default();
        folder.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or("").to_string()
    }
}

/// The machine's memory and processor, when they can be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub total_mb: u64,
    /// Memory programs can still take without swapping.
    pub available_mb: u64,
    /// Processor use since the previous sample, 0 to 100; `None` on the first sample.
    #[serde(default)]
    pub cpu_percent: Option<u8>,
}

impl Machine {
    pub fn used_mb(&self) -> u64 {
        self.total_mb.saturating_sub(self.available_mb)
    }
}

/// What `hangar runs` and the window's "Corridas" show.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunsReport {
    /// Running first, then the queue in order, then finished, newest first.
    pub runs: Vec<Run>,
    #[serde(default)]
    pub machine: Option<Machine>,
    /// When the report was made, in epoch ms.
    #[serde(default)]
    pub at_ms: u64,
}

impl RunsReport {
    pub fn count(&self, state: RunState) -> usize {
        self.runs.iter().filter(|r| r.state == state).count()
    }

    /// Queued runs, waiting for memory included.
    pub fn waiting(&self) -> usize {
        self.count(RunState::Queued) + self.count(RunState::WaitingMemory)
    }

    pub fn active(&self) -> bool {
        self.runs.iter().any(|r| r.state.is_active())
    }

    /// The memory every running command takes now, in MB.
    pub fn running_mb(&self) -> u64 {
        self.runs.iter().filter(|r| r.state == RunState::Running).filter_map(|r| r.memory_mb).sum()
    }

    /// The short line the sidebar shows: `1 corriendo · 2 en cola · 6,1 GB`.
    pub fn summary(&self) -> String {
        let running = self.count(RunState::Running);
        let waiting = self.waiting();
        if running == 0 && waiting == 0 {
            return "Sin corridas".into();
        }
        let mut parts = Vec::new();
        if running > 0 {
            parts.push(format!("{running} corriendo"));
        }
        if waiting > 0 {
            parts.push(format!("{waiting} en cola"));
        }
        let mb = self.running_mb();
        if mb > 0 {
            parts.push(format_mb(mb));
        }
        parts.join(" · ")
    }
}

/// Follows the queue's runs from one reading of the folder to the next.
#[derive(Clone, Debug, Default)]
pub struct Tracker {
    active: Vec<Run>,
    /// Newest first, at most [`KEEP_FINISHED`].
    finished: VecDeque<Run>,
}

impl Tracker {
    /// A tracker that remembers `finished`, newest first, as [`load_history`] gives them.
    pub fn new(finished: Vec<Run>) -> Tracker {
        let mut finished: VecDeque<Run> = finished.into();
        finished.truncate(KEEP_FINISHED);
        Tracker { active: Vec::new(), finished }
    }

    pub fn active(&self) -> &[Run] {
        &self.active
    }

    pub fn finished(&self) -> impl Iterator<Item = &Run> {
        self.finished.iter()
    }

    /// Whether something runs or waits.
    pub fn busy(&self) -> bool {
        !self.active.is_empty()
    }

    /// Takes a new reading of the queue at `now_ms` and returns the runs that ended with it.
    pub fn observe(&mut self, queue: &Queue, now_ms: u64) -> Vec<Run> {
        let mut seen: HashSet<usize> = HashSet::new();
        for ticket in &queue.tickets {
            let at = match self.active.iter().position(|r| r.ticket.as_ref() == Some(&ticket.name))
            {
                Some(at) => at,
                None => {
                    let mut run = Run::from_request(ticket.name.clone(), &ticket.request);
                    run.ticket = Some(ticket.name.clone());
                    run.queued_ms = Some(ticket.queued_ms);
                    self.active.push(run);
                    self.active.len() - 1
                }
            };
            self.active[at].fill(&ticket.request);
            seen.insert(at);
        }
        if let Some(slot) = &queue.slot {
            let started = slot.since_ms.unwrap_or(now_ms);
            let same = |r: &Run| {
                r.pid.is_some() && r.pid == slot.pid && r.started_ms.is_none_or(|s| s == started)
            };
            // A ticket written empty names no shell: the one that just left the queue, first
            // in line and queued before the slot was taken, is the one that runs.
            let unnamed = |r: &Run, seen: &HashSet<usize>, at: usize| {
                r.pid.is_none()
                    && r.started_ms.is_none()
                    && !seen.contains(&at)
                    && r.queued_ms.is_some_and(|q| q <= started)
            };
            let found = self.active.iter().position(same).or_else(|| {
                self.active
                    .iter()
                    .enumerate()
                    .find(|(at, r)| unnamed(r, &seen, *at))
                    .map(|(at, _)| at)
            });
            let at = match found {
                Some(at) => at,
                None => {
                    let pid = slot.pid.unwrap_or_default();
                    self.active.push(Run::from_request(format!("{pid}-{started}"), slot));
                    self.active.len() - 1
                }
            };
            let run = &mut self.active[at];
            run.fill(slot);
            run.started_ms = Some(started);
            seen.insert(at);
        }
        let mut ended = Vec::new();
        let mut kept = Vec::new();
        for (at, mut run) in std::mem::take(&mut self.active).into_iter().enumerate() {
            if seen.contains(&at) {
                kept.push(run);
                continue;
            }
            run.ended_ms = Some(now_ms);
            run.state = match run.started_ms {
                Some(_) => RunState::Finished,
                None => RunState::Left,
            };
            run.position = None;
            run.memory_mb = None;
            run.ticket = None;
            ended.push(run);
        }
        self.active = kept;
        for run in &ended {
            self.finished.push_front(run.clone());
        }
        self.finished.truncate(KEEP_FINISHED);
        self.set_states(queue);
        ended
    }

    fn set_states(&mut self, queue: &Queue) {
        let order: Vec<&str> = queue.tickets.iter().map(|t| t.name.as_str()).collect();
        let nothing_runs = queue.slot.is_none();
        for run in &mut self.active {
            if run.started_ms.is_some() {
                run.state = RunState::Running;
                run.position = None;
                continue;
            }
            let place = run.ticket.as_deref().and_then(|t| order.iter().position(|n| *n == t));
            run.position = place.map(|p| p as u32 + 1);
            run.state = match place {
                Some(0) if nothing_runs => RunState::WaitingMemory,
                _ => RunState::Queued,
            };
        }
    }

    /// Measures each running command's process tree with `memory_mb`, which takes the shell's
    /// pid. Returns whether a measure changed.
    pub fn measure(&mut self, memory_mb: &dyn Fn(u32) -> Option<u64>) -> bool {
        let mut changed = false;
        for run in self.active.iter_mut().filter(|r| r.state == RunState::Running) {
            let Some(pid) = run.pid else { continue };
            let now = memory_mb(pid);
            if now != run.memory_mb {
                changed = true;
            }
            run.memory_mb = now;
            if let Some(mb) = now
                && run.peak_mb.is_none_or(|peak| mb > peak)
            {
                run.peak_mb = Some(mb);
            }
        }
        changed
    }

    /// Names the session of each active run from `sessions`, matched by pane id.
    pub fn attach_sessions(&mut self, sessions: &[RunSession]) {
        attach_sessions(&mut self.active, sessions);
    }

    /// Everything, in the order the report lists it.
    pub fn report(&self, now_ms: u64, machine: Option<Machine>) -> RunsReport {
        let mut runs: Vec<Run> = self.active.clone();
        runs.sort_by_key(|r| match r.state {
            RunState::Running => (0, r.started_ms.unwrap_or_default()),
            _ => (1, u64::from(r.position.unwrap_or(u32::MAX))),
        });
        runs.extend(self.finished.iter().cloned());
        RunsReport { runs, machine, at_ms: now_ms }
    }
}

/// Names each run's Hangar session: a run whose pane is a session's id belongs to it.
pub fn attach_sessions(runs: &mut [Run], sessions: &[RunSession]) {
    for run in runs {
        let Some(pane) = run.pane.as_deref() else { continue };
        if let Some(session) = sessions.iter().find(|s| s.id == pane) {
            run.session = Some(session.clone());
        }
    }
}

/// The finished runs kept in `path`, newest first. A missing or broken file keeps none.
pub fn load_history(path: &Path) -> Vec<Run> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut runs: Vec<Run> = serde_json::from_str(&text).unwrap_or_default();
    runs.truncate(KEEP_FINISHED);
    runs
}

/// Keeps `finished`, newest first and at most [`KEEP_FINISHED`], in `path`.
pub fn save_history<'a>(
    path: &Path,
    finished: impl Iterator<Item = &'a Run>,
) -> std::io::Result<()> {
    let runs: Vec<&Run> = finished.take(KEEP_FINISHED).collect();
    let body = serde_json::to_vec_pretty(&runs).map_err(std::io::Error::other)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::config::write_atomic(path, &body)
}

/// Megabytes as people read them: `850 MB`, `6,1 GB`.
pub fn format_mb(mb: u64) -> String {
    if mb < 1024 {
        return format!("{mb} MB");
    }
    let tenths = (mb * 10 + 512) / 1024;
    format!("{},{} GB", tenths / 10, tenths % 10)
}

/// A duration as people read it: `8 s`, `3 min 12 s`, `1 h 05 min`.
pub fn format_duration(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {:02} min", seconds / 3600, seconds % 3600 / 60),
    }
}

#[cfg(test)]
mod tests;
