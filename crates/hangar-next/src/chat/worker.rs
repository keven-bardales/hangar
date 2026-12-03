//! The threads that read a conversation for the window, one per conversation on screen: a
//! session's (with its subagents, background commands and status line), a subagent's, or the
//! tail of a background command's output. Each polls every `POLL` and sends only what changed;
//! nothing here runs on the window's thread.

use hangar_chat::{
    Activity, Follower, Step, Subagent, TaskNote, TaskStatus, Update, background_in, ending,
    subagents_of,
};
use iced::futures::SinkExt;
use iced::futures::channel::mpsc;
use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant, SystemTime};

use super::media;
use super::status::{self, Status};

/// How often a transcript is polled when no file watcher could be started, and while it waits
/// for the transcript to exist. An idle poll is one `stat`.
const POLL: Duration = Duration::from_millis(150);
/// With a watcher on the transcript's folder, a change wakes the thread at once; this poll
/// only catches what the watcher missed (Windows can drop the last write's event).
const SAFETY_POLL: Duration = Duration::from_millis(500);
/// How often a transcript that does not exist yet is looked for in every project folder, in
/// case the session moved worktrees. The two expected places are checked on every `POLL`.
const SEARCH_EVERY: Duration = Duration::from_secs(10);
/// How often the subagents, background commands and the status line are read again.
const TASKS_EVERY: Duration = Duration::from_secs(2);
/// Turns read when a conversation opens, and the most kept while it grows.
const OPEN_TURNS: usize = 80;
const KEEP_TURNS: usize = 400;
/// Bytes and lines of a background command's output that its tail shows.
const OUTPUT_BYTES: u64 = 64 * 1024;
const OUTPUT_LINES: usize = 400;
/// A command whose output changed this recently is still running, as far as the tail can tell.
/// Used only when Claude Code has not said it ended.
const RUNNING_WITHIN: Duration = Duration::from_secs(15);

/// What a thread reads.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub enum Source {
    Session { transcript: PathBuf, cwd: PathBuf, claude: Option<String>, statusline: PathBuf },
    Subagent { transcript: PathBuf, cwd: PathBuf },
    Output { path: PathBuf },
}

/// Which conversation of which session a thread feeds; also the subscription's identity.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Watch {
    pub session: String,
    pub source: Source,
}

/// A command the agent left running in the background.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub id: String,
    pub output: PathBuf,
    /// The `Bash(...)` line of the call that started it.
    pub summary: String,
    pub running: bool,
    /// When the call that started it was made, as the transcript writes it.
    pub started: String,
    /// The notification that said it ended.
    pub ended: Option<TaskNote>,
}

/// A subagent as the strip shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub info: Subagent,
    pub running: bool,
    /// The notification that said it ended.
    pub ended: Option<TaskNote>,
    /// The `name` the `Agent` call gave it, when the loaded turns hold that call.
    pub name: Option<String>,
    /// What its own transcript says it did and does now.
    pub activity: Activity,
}

/// Subagent transcripts already read, by path, with the size and time they had then: a
/// transcript is read again only once it changed.
type Readings = HashMap<PathBuf, (u64, Option<SystemTime>, Activity)>;

/// How a finished task ended: its notification's status, or completed when only a
/// subagent's meta file said it finished.
pub fn status_of(ended: Option<&TaskNote>) -> TaskStatus {
    ended.map_or(TaskStatus::Completed, |note| note.status.clone())
}

/// What a thread sends the window.
#[derive(Clone, Debug)]
pub enum Event {
    /// Where to send requests, once the thread started.
    Ready(Requests),
    Update(Arc<Update>),
    Tasks {
        agents: Vec<Agent>,
        commands: Vec<Command>,
    },
    Status(Option<Status>),
    Output(String),
    /// The conversation cannot be read; said in Spanish.
    Failed(String),
}

#[derive(Debug)]
pub enum Request {
    /// Page in at least this many older turns.
    Older(usize),
    /// The watcher saw the transcript change.
    Changed,
    /// The window was minimized (true) or shown again: a paused thread reads nothing, its
    /// file watcher is let go, and on resume it reads what was appended meanwhile, keeping
    /// every turn the window already has.
    Pause(bool),
}

/// The window's end of a thread's request channel.
#[derive(Clone, Debug)]
pub struct Requests(std_mpsc::Sender<Request>);

impl Requests {
    pub fn older(&self, want: usize) {
        let _ = self.0.send(Request::Older(want));
    }

    pub fn pause(&self, paused: bool) {
        let _ = self.0.send(Request::Pause(paused));
    }
}

/// A subscription's stream for `watch`, which runs its thread until the window lets it go.
pub fn stream(watch: &Watch) -> impl iced::futures::Stream<Item = (Watch, Event)> + use<> {
    let watch = watch.clone();
    iced::stream::channel(16, async move |sender| {
        let named = watch.clone();
        let spawned = std::thread::Builder::new()
            .name("hangar-next chat".into())
            .spawn(move || run(named, sender));
        if let Err(e) = spawned {
            eprintln!("hangar-next: could not start the chat thread: {e}");
        }
        std::future::pending::<()>().await;
    })
}

type Out = mpsc::Sender<(Watch, Event)>;

fn send(out: &mut Out, watch: &Watch, event: Event) -> bool {
    iced::futures::executor::block_on(out.send((watch.clone(), event))).is_ok()
}

fn run(watch: Watch, mut out: Out) {
    let (requests, incoming) = std_mpsc::channel();
    if !send(&mut out, &watch, Event::Ready(Requests(requests.clone()))) {
        return;
    }
    match &watch.source {
        Source::Output { path } => tail(&watch, path, &incoming, &mut out),
        Source::Session { transcript, cwd, claude, .. } => {
            // A session Hangar just started has its id before Claude Code writes the file.
            let Some(found) = wait_for(transcript, claude.as_deref(), cwd, &incoming, &out) else {
                return;
            };
            follow(&watch, &found, cwd, &requests, &incoming, &mut out)
        }
        Source::Subagent { transcript, cwd } => {
            follow(&watch, transcript, cwd, &requests, &incoming, &mut out)
        }
    }
}

/// The two places a session's transcript is written: under the personal and the work
/// profile, in the folder Claude Code names after the working directory.
fn expected(transcript: &Path) -> [PathBuf; 2] {
    let home = hangar_core::config::home();
    let tail = |root: &str| match (
        transcript.parent().and_then(Path::file_name),
        transcript.file_name(),
    ) {
        (Some(slug), Some(file)) => home.join(root).join("projects").join(slug).join(file),
        _ => transcript.to_path_buf(),
    };
    [tail(".claude"), tail(".claude-work")]
}

/// Waits, one `stat` per expected place every [`POLL`], for a session's transcript to exist,
/// and returns where it is; `None` when the window let the conversation go first.
fn wait_for(
    transcript: &Path,
    claude: Option<&str>,
    cwd: &Path,
    incoming: &std_mpsc::Receiver<Request>,
    out: &Out,
) -> Option<PathBuf> {
    if transcript.is_file() {
        return Some(transcript.to_path_buf());
    }
    let places = expected(transcript);
    let mut searched = Instant::now();
    loop {
        if out.is_closed() {
            return None;
        }
        if transcript.is_file() {
            return Some(transcript.to_path_buf());
        }
        if let Some(found) = places.iter().find(|p| p.is_file()) {
            return Some(found.clone());
        }
        if searched.elapsed() >= SEARCH_EVERY {
            searched = Instant::now();
            if let Some(found) = claude.and_then(|id| hangar_core::chat::transcript(id, cwd)) {
                return Some(found);
            }
        }
        // Paging asks have nothing to page yet; the wait is what matters.
        if let Ok(Request::Pause(true)) = incoming.recv_timeout(POLL) {
            paused_until_resumed(incoming, out)?;
        }
    }
}

/// Blocks a paused thread until the window resumes it; `None` when the window let it go.
fn paused_until_resumed(incoming: &std_mpsc::Receiver<Request>, out: &Out) -> Option<()> {
    loop {
        match incoming.recv_timeout(SAFETY_POLL * 4) {
            Ok(Request::Pause(false)) => return Some(()),
            // Changes and paging wait for the window to be shown again.
            Ok(_) | Err(std_mpsc::RecvTimeoutError::Timeout) => {
                if out.is_closed() {
                    return None;
                }
            }
            Err(std_mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// Wakes the thread with [`Request::Changed`] whenever the transcript's folder reports a
/// change to that file. `None` when the platform's watcher (ReadDirectoryChangesW, inotify,
/// FSEvents) could not start; the thread then polls every [`POLL`].
fn watch_file(transcript: &Path, wake: &std_mpsc::Sender<Request>) -> Option<RecommendedWatcher> {
    let folder = transcript.parent()?;
    let name = transcript.file_name()?.to_os_string();
    let wake = wake.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // A folder holds every conversation of one working directory; only this one matters.
        let ours = event.map_or(true, |e| e.paths.iter().any(|p| p.file_name() == Some(&name)));
        if ours {
            let _ = wake.send(Request::Changed);
        }
    })
    .ok()?;
    watcher.watch(folder, RecursiveMode::NonRecursive).ok()?;
    Some(watcher)
}

fn follow(
    watch: &Watch,
    transcript: &Path,
    cwd: &Path,
    wake: &std_mpsc::Sender<Request>,
    incoming: &std_mpsc::Receiver<Request>,
    out: &mut Out,
) {
    let subagent = matches!(watch.source, Source::Subagent { .. });
    // Held for its thread: dropping it stops the file events.
    let mut _watcher = watch_file(transcript, wake);
    let every = if _watcher.is_some() { SAFETY_POLL } else { POLL };
    let mut follower = loop {
        let opened = if subagent {
            Follower::open_subagent(transcript, cwd, OPEN_TURNS, KEEP_TURNS)
        } else {
            Follower::open(transcript, cwd, OPEN_TURNS, KEEP_TURNS)
        };
        match opened {
            Ok((follower, first)) => {
                if !send(out, watch, Event::Update(Arc::new(first))) {
                    return;
                }
                break follower;
            }
            Err(e) => {
                let said = format!("No pude leer la transcripción: {e}");
                if !send(out, watch, Event::Failed(said)) {
                    return;
                }
                std::thread::sleep(TASKS_EVERY);
            }
        }
    };
    let mut tasks_at: Option<Instant> = None;
    let mut last_tasks = None;
    let mut readings = Readings::new();
    let mut last_status = None;
    loop {
        if out.is_closed() {
            return;
        }
        let update = match incoming.recv_timeout(every) {
            Ok(Request::Pause(true)) => {
                // The watcher's thread goes too, so a minimized window costs nothing.
                _watcher = None;
                if paused_until_resumed(incoming, out).is_none() {
                    return;
                }
                _watcher = watch_file(transcript, wake);
                follower.poll()
            }
            Ok(Request::Pause(false)) => continue,
            Ok(Request::Older(want)) => follower.older(want),
            Ok(Request::Changed) | Err(std_mpsc::RecvTimeoutError::Timeout) => follower.poll(),
            // The window dropped its end: the stream goes with it, checked above next round.
            Err(std_mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(POLL);
                follower.poll()
            }
        };
        let changed = match update {
            Ok(update) if update.is_empty() => false,
            Ok(update) => {
                if !send(out, watch, Event::Update(Arc::new(update))) {
                    return;
                }
                true
            }
            Err(e) => {
                if !send(out, watch, Event::Failed(format!("No pude leer la transcripción: {e}")))
                {
                    return;
                }
                false
            }
        };
        let Source::Session { claude, statusline, .. } = &watch.source else { continue };
        if !changed && tasks_at.is_some_and(|at| at.elapsed() < TASKS_EVERY) {
            continue;
        }
        tasks_at = Some(Instant::now());
        let agents = agents(transcript, &follower, &mut readings);
        let commands = commands(&follower);
        let tasks = (agents, commands);
        if last_tasks.as_ref() != Some(&tasks) {
            let (agents, commands) = tasks.clone();
            if !send(out, watch, Event::Tasks { agents, commands }) {
                return;
            }
            last_tasks = Some(tasks);
        }
        let status = status::read(statusline, claude.as_deref(), transcript);
        if last_status.as_ref() != Some(&status) {
            if !send(out, watch, Event::Status(status.clone())) {
                return;
            }
            last_status = Some(status);
        }
    }
}

/// The session's subagents, running ones first, each with what it is doing.
fn agents(transcript: &Path, follower: &Follower, readings: &mut Readings) -> Vec<Agent> {
    let notes = || follower.conversation().task_notes();
    let mut agents: Vec<Agent> = subagents_of(transcript)
        .unwrap_or_default()
        .into_iter()
        .map(|info| {
            let ended = ending(notes(), &info.agent_id, info.tool_use_id.as_deref()).cloned();
            let name = info.tool_use_id.as_deref().and_then(|call| name_of(follower, call));
            let activity = activity(&info.transcript, readings);
            Agent { running: !info.finished && ended.is_none(), ended, name, activity, info }
        })
        .collect();
    readings.retain(|path, _| agents.iter().any(|a| a.info.transcript == *path));
    agents.sort_by_key(|agent| !agent.running);
    agents
}

/// The name the parent's `Agent` call `call` gave its subagent.
fn name_of(follower: &Follower, call: &str) -> Option<String> {
    follower.conversation().entries().iter().rev().find_map(|entry| {
        entry.turn.steps.iter().find_map(|step| match step {
            Step::Tool(tool) if tool.id == call => hangar_chat::subagents::name_in(&tool.input),
            _ => None,
        })
    })
}

/// A subagent's activity, read again only when its transcript changed since the last time.
fn activity(path: &Path, readings: &mut Readings) -> Activity {
    let meta = std::fs::metadata(path).ok();
    let now = meta.as_ref().map(|m| (m.len(), m.modified().ok()));
    if let (Some((len, at)), Some((seen_len, seen_at, seen))) = (now, readings.get(path))
        && (len, at) == (*seen_len, *seen_at)
    {
        return seen.clone();
    }
    let read = hangar_chat::subagents::activity_of(path).unwrap_or_default();
    if let Some((len, at)) = now {
        readings.insert(path.to_path_buf(), (len, at, read.clone()));
    }
    read
}

/// The background commands the loaded turns started, newest first, running ones first.
fn commands(follower: &Follower) -> Vec<Command> {
    let mut found: Vec<Command> = Vec::new();
    for entry in follower.conversation().entries().iter().rev() {
        for step in entry.turn.steps.iter().rev() {
            let Step::Tool(tool) = step else { continue };
            let Some(background) = background_in(&tool.result) else { continue };
            if found.iter().any(|c| c.id == background.id) {
                continue;
            }
            let notes = follower.conversation().task_notes();
            let ended = ending(notes, &background.id, Some(&tool.id)).cloned();
            let running = ended.is_none()
                && std::fs::metadata(&background.output)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|at| SystemTime::now().duration_since(at).ok())
                    .is_some_and(|age| age < RUNNING_WITHIN);
            found.push(Command {
                id: background.id,
                output: background.output,
                summary: tool.summary.clone(),
                running,
                started: entry.turn.at.clone(),
                ended,
            });
        }
    }
    found.sort_by_key(|command| !command.running);
    found
}

/// Sends the end of an output file whenever it changes.
fn tail(watch: &Watch, path: &Path, incoming: &std_mpsc::Receiver<Request>, out: &mut Out) {
    let mut seen: Option<(u64, Option<SystemTime>)> = None;
    loop {
        if out.is_closed() {
            return;
        }
        // Requests only page conversations; an output tail has nothing older to give.
        if let Ok(Request::Pause(true)) = incoming.recv_timeout(POLL * 2)
            && paused_until_resumed(incoming, out).is_none()
        {
            return;
        }
        let meta = std::fs::metadata(path).ok();
        let now = meta.as_ref().map(|m| (m.len(), m.modified().ok()));
        if now == seen {
            continue;
        }
        seen = now;
        let event = match read_end(path) {
            Ok(bytes) => Event::Output(media::output_tail(&bytes, OUTPUT_LINES)),
            Err(e) => Event::Failed(format!("No pude leer la salida: {e}")),
        };
        if !send(out, watch, event) {
            return;
        }
    }
}

fn read_end(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(OUTPUT_BYTES)))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::futures::StreamExt;

    /// Runs a thread for `watch` and hands its events over a channel that can time out.
    fn start(watch: Watch) -> std_mpsc::Receiver<Event> {
        let (tx, mut rx) = mpsc::channel(64);
        std::thread::spawn(move || run(watch, tx));
        let (events_tx, events) = std_mpsc::channel();
        std::thread::spawn(move || {
            while let Some((_, event)) = iced::futures::executor::block_on(rx.next()) {
                if events_tx.send(event).is_err() {
                    return;
                }
            }
        });
        events
    }

    fn line(text: &str) -> String {
        serde_json::json!({"type":"user","timestamp":"t","message":{"role":"user","content":text}})
            .to_string()
            + "\n"
    }

    /// The first conversation event, skipping tasks and status.
    fn next_update(events: &std_mpsc::Receiver<Event>, within: Duration) -> Option<Event> {
        let until = Instant::now() + within;
        loop {
            let left = until.checked_duration_since(Instant::now())?;
            match events.recv_timeout(left).ok()? {
                event @ (Event::Update(_) | Event::Failed(_)) => return Some(event),
                _ => continue,
            }
        }
    }

    #[test]
    fn a_transcript_not_written_yet_is_waited_for_without_an_error() {
        let dir = std::env::temp_dir().join(format!("hangar-next-wait-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let transcript = dir.join("fresh.jsonl");
        let _ = std::fs::remove_file(&transcript);
        let watch = Watch {
            session: "p1".into(),
            source: Source::Session {
                transcript: transcript.clone(),
                cwd: dir.clone(),
                claude: Some("fresh".into()),
                statusline: dir.join("statusline"),
            },
        };
        let events = start(watch);
        assert!(matches!(events.recv_timeout(Duration::from_secs(5)), Ok(Event::Ready(_))));
        let early = next_update(&events, Duration::from_millis(600));
        assert!(early.is_none(), "nothing to say before the file exists: {early:?}");

        std::fs::write(&transcript, line("hola")).unwrap();
        let opened = Instant::now();
        let first = next_update(&events, Duration::from_secs(3));
        assert!(matches!(first, Some(Event::Update(_))), "{first:?}");
        assert!(opened.elapsed() < Duration::from_millis(1000), "{:?}", opened.elapsed());

        // A line appended later reaches the window without waiting for a slow poll.
        let mut file = std::fs::OpenOptions::new().append(true).open(&transcript).unwrap();
        std::io::Write::write_all(&mut file, line("seguí").as_bytes()).unwrap();
        drop(file);
        let appended = Instant::now();
        let next = next_update(&events, Duration::from_secs(3));
        assert!(matches!(next, Some(Event::Update(_))), "{next:?}");
        eprintln!("appended line reached the window after {:?}", appended.elapsed());
        assert!(appended.elapsed() < SAFETY_POLL + Duration::from_millis(300));
        drop(events);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_paused_thread_reads_nothing_and_resumes_without_starting_over() {
        let dir = std::env::temp_dir().join(format!("hangar-next-pause-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let transcript = dir.join("paused.jsonl");
        std::fs::write(&transcript, line("hola")).unwrap();
        let watch = Watch {
            session: "p2".into(),
            source: Source::Session {
                transcript: transcript.clone(),
                cwd: dir.clone(),
                claude: Some("paused".into()),
                statusline: dir.join("statusline"),
            },
        };
        let events = start(watch);
        let Ok(Event::Ready(requests)) = events.recv_timeout(Duration::from_secs(5)) else {
            panic!("the thread starts");
        };
        assert!(matches!(next_update(&events, Duration::from_secs(3)), Some(Event::Update(_))));
        requests.pause(true);
        std::thread::sleep(Duration::from_millis(200));
        let mut file = std::fs::OpenOptions::new().append(true).open(&transcript).unwrap();
        std::io::Write::write_all(&mut file, line("seguí").as_bytes()).unwrap();
        drop(file);
        let early = next_update(&events, SAFETY_POLL * 3);
        assert!(early.is_none(), "a paused thread reads nothing: {early:?}");
        requests.pause(false);
        let Some(Event::Update(update)) = next_update(&events, Duration::from_secs(3)) else {
            panic!("the appended line arrives on resume");
        };
        assert!(!update.reset, "resuming keeps what the window has");
        assert_eq!(update.appended.len(), 1, "only the line appended meanwhile");
        drop(events);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Measures what an idle poll costs: `cargo test -p hangar-next idle_poll_cost --
    /// --ignored --nocapture`. The numbers are recorded in docs/chat-experience.md.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn idle_poll_cost() {
        let dir = std::env::temp_dir().join(format!("hangar-next-cost-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sessions = 8;
        let mut followers: Vec<Follower> = (0..sessions)
            .map(|i| {
                let path = dir.join(format!("s{i}.jsonl"));
                std::fs::write(&path, line("hola").repeat(200)).unwrap();
                Follower::open(&path, &dir, OPEN_TURNS, KEEP_TURNS).unwrap().0
            })
            .collect();
        let rounds = 2000;
        let started = Instant::now();
        for _ in 0..rounds {
            for follower in &mut followers {
                assert!(follower.poll().unwrap().is_empty());
            }
        }
        let each = started.elapsed() / (rounds * sessions);
        eprintln!("idle poll: {each:?} each; {sessions} sessions every {POLL:?} cost {:?}/s", {
            each * sessions * (1000 / POLL.as_millis() as u32)
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn background_commands_come_from_the_loaded_turns() {
        let dir = std::env::temp_dir().join(format!("hangar-next-worker-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let output = dir.join("b1.output");
        std::fs::write(&output, "building\n").unwrap();
        let answer = format!(
            "Command running in background with ID: b1. Output is being written to: {}. You \
             will be notified",
            output.display()
        );
        let lines = [
            r#"{"type":"assistant","timestamp":"t1","message":{"role":"assistant","content":[{"type":"tool_use","id":"x","name":"Bash","input":{"command":"cargo build","run_in_background":true}}]}}"#.to_string(),
            serde_json::json!({"type":"user","timestamp":"t2","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"x","content":answer}]}}).to_string(),
        ];
        let transcript = dir.join("s.jsonl");
        std::fs::write(&transcript, lines.join("\n") + "\n").unwrap();
        let (follower, _) = Follower::open(&transcript, &dir, 10, 10).unwrap();
        let found = commands(&follower);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "b1");
        assert_eq!(found[0].output, output);
        assert!(found[0].running, "its output was written just now");
        assert!(found[0].summary.starts_with("Bash"));
        assert_eq!(found[0].started, "t1");
        assert!(agents(&transcript, &follower, &mut Readings::new()).is_empty());

        let done = serde_json::json!({"type":"user","message":{"content":"<task-notification>
<task-id>b1</task-id>
<tool-use-id>x</tool-use-id>
<status>completed</status>
<summary>Background command \"cargo build\" completed</summary>
</task-notification>"}})
        .to_string();
        std::fs::write(
            &transcript,
            lines.join(
                "
",
            ) + "
" + &done + "
",
        )
        .unwrap();
        std::fs::write(
            &output,
            "still writing
",
        )
        .unwrap();
        let (follower, _) = Follower::open(&transcript, &dir, 10, 10).unwrap();
        let found = commands(&follower);
        assert!(!found[0].running, "Claude Code said it ended, the fresh output does not matter");
        assert_eq!(status_of(found[0].ended.as_ref()), TaskStatus::Completed);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_subagent_with_a_notification_is_not_running_even_before_its_meta_says_so() {
        let dir = std::env::temp_dir().join(format!("hangar-next-agents-{}", std::process::id()));
        let folder = dir.join("s").join("subagents");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("agent-a1.jsonl"), "").unwrap();
        std::fs::write(folder.join("agent-a1.meta.json"), r#"{"toolUseId":"toolu_9"}"#).unwrap();
        let transcript = dir.join("s.jsonl");
        let failed = serde_json::json!({"type":"user","message":{"content":"<task-notification>
<task-id>a1</task-id>
<status>failed</status>
</task-notification>"}})
        .to_string();
        std::fs::write(&transcript, "").unwrap();
        let (follower, _) = Follower::open(&transcript, &dir, 10, 10).unwrap();
        assert!(agents(&transcript, &follower, &mut Readings::new())[0].running);
        std::fs::write(
            &transcript,
            failed
                + "
",
        )
        .unwrap();
        let (follower, _) = Follower::open(&transcript, &dir, 10, 10).unwrap();
        let found = agents(&transcript, &follower, &mut Readings::new());
        assert!(!found[0].running);
        assert!(status_of(found[0].ended.as_ref()).failed());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_subagent_carries_its_calls_name_and_what_its_transcript_says_it_does() {
        let dir = std::env::temp_dir().join(format!("hangar-next-named-{}", std::process::id()));
        let folder = dir.join("s").join("subagents");
        std::fs::create_dir_all(&folder).unwrap();
        let own = folder.join("agent-a1.jsonl");
        let read = r#"{"type":"assistant","timestamp":"2026-12-02T14:46:00.000Z","message":{"content":[{"type":"tool_use","id":"r1","name":"Read","input":{"file_path":"src/app/chat.rs"}}]}}"#;
        std::fs::write(&own, format!("{read}\n")).unwrap();
        std::fs::write(folder.join("agent-a1.meta.json"), r#"{"toolUseId":"toolu_9"}"#).unwrap();
        let call = r#"{"type":"assistant","timestamp":"t1","message":{"content":[{"type":"tool_use","id":"toolu_9","name":"Agent","input":{"description":"Map the chat","name":"mapper","subagent_type":"Explore","prompt":"go"}}]}}"#;
        let transcript = dir.join("s.jsonl");
        std::fs::write(&transcript, format!("{call}\n")).unwrap();
        let (follower, _) = Follower::open(&transcript, &dir, 10, 10).unwrap();
        let mut readings = Readings::new();
        let found = agents(&transcript, &follower, &mut readings);
        assert_eq!(found[0].name.as_deref(), Some("mapper"));
        assert_eq!(found[0].activity.doing.as_deref(), Some("Read · app/chat.rs"));
        assert_eq!(found[0].activity.tools, 1);

        let grep = read.replace(
            r#""name":"Read","input":{"file_path":"src/app/chat.rs"}"#,
            r#""name":"Grep","input":{"pattern":"card_view"}"#,
        );
        std::fs::write(&own, format!("{read}\n{grep}\n")).unwrap();
        let found = agents(&transcript, &follower, &mut readings);
        assert_eq!(found[0].activity.doing.as_deref(), Some("Grep · card_view"), "read again");
        assert_eq!(found[0].activity.tools, 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
