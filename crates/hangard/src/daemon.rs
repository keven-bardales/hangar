//! The daemon's sessions: which exist, which run a program, who watches them, and what the
//! `hangar` CLI and the clients ask of them.
//!
//! One `Mutex<Inner>` holds the state. A terminal's grid has its own lock, taken by its reader
//! thread while it parses; nothing here takes a grid lock while holding `Inner`, and the
//! terminal threads never take `Inner` (their notices arrive through a channel), so the two
//! locks are never waited for in opposite orders. Inside a terminal the grid's lock comes
//! before its size's (see `Live::resize`).

use crate::events::{self, Log};
use crate::live::{self, Live, Notice};
use crate::outbox::Outbox;
use crate::render;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::Term;
use hangar_core::accounts::{self, Pin};
use hangar_core::agent::{AgentProfile, CommandShell, Registry, ScreenDialect, TranscriptKind};
use hangar_core::claude_trust::{self, Granted};
use hangar_core::config::{
    BACKEND_ENV, Config, PROFILE_ENV, PaneRecord, QuietRecord, SnoozeRecord,
};
use hangar_core::control::{self, Launching, Sighting, Step};
use hangar_core::git::RepoInfo;
use hangar_core::ids::now_ms;
use hangar_core::notify::{Inbox, Notification};
use hangar_core::pane::{self as rules, Reading};
use hangar_core::portless::{self, Route};
use hangar_core::pr::PrStatus;
use hangar_core::speech::turn::Source;
use hangar_core::status::{self, State};
use hangar_core::terminal::session::{Size, text_between};
use hangar_core::usage::{self, Usage};
use hangar_core::view::{self, Candidate};
use hangar_proto::{
    DaemonMessage, LogEvent, OUTPUT_CHUNK, PhoneSettings, Request, SessionDetail, Snapshot,
    TurnInfo, What,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// Why a session does not start once the daemon accepted a stop.
pub const STOPPING: &str = "hangard is stopping";

/// How often at most a session's transcript is read again for its footer and its usage, so a
/// session writing every second costs one read per this.
/// What `hangar lid on` answers. On Windows a program can only stop sleep from inactivity;
/// closing the lid follows the power options.
#[cfg(not(windows))]
const LID_ON: &str = "cerrar la tapa ya no suspende la máquina";
#[cfg(windows)]
const LID_ON: &str = concat!(
    "la máquina no se suspende por inactividad; cerrar la tapa la suspende salvo que en ",
    "Opciones de energía elijas \"No hacer nada\""
);

const FOOTER_EVERY_MS: u64 = 5_000;

/// How long after typing a message its Enter goes, so Claude Code takes it as one prompt.
pub const ENTER_DELAY: Duration = Duration::from_millis(300);

/// What a client's writer thread sends: a message, or terminal output for one session.
pub enum Out {
    Message(Box<DaemonMessage>),
    Output(String, Vec<u8>),
}

impl Out {
    pub fn message(message: DaemonMessage) -> Out {
        Out::Message(Box::new(message))
    }
}

/// One session, asleep or running.
pub struct Entry {
    pub record: PaneRecord,
    /// What its shell runs when it wakes.
    pub command: String,
    pub live: Option<Arc<Live>>,
    pub title: String,
    bell_ms: u64,
    started_ms: u64,
    was_working: bool,
    typed_ms: u64,
    needs_you_since: u64,
    pub(crate) transcript: Option<PathBuf>,
    /// The size each attached client shows it at.
    sizes: HashMap<u64, Size>,
    /// The client that typed into it last, whose size the terminal takes.
    typist: Option<u64>,
    /// The state the last snapshot found, to log its changes.
    last_state: Option<State>,
    footer: Footer,
    /// What the user typed, for the request a screen read turn answers.
    typed: hangar_core::speech::turn::Typed,
    /// A turn that ended and waits for its text.
    turn_watch: hangar_core::speech::turn::Watch,
    /// The last turn published, for the windows to read aloud.
    turn: Option<TurnInfo>,
    /// Opened with a conversation id it has not started yet, so its first start runs
    /// `command` (`--session-id`) rather than trying to resume a conversation not written.
    fresh: bool,
}

/// What the session's transcript and status line copy said, and when they were read.
#[derive(Default)]
struct Footer {
    transcript_modified: Option<SystemTime>,
    statusline_modified: Option<SystemTime>,
    read_ms: u64,
    /// Whether the transcript was read once, so the first reading is not logged as a change.
    read: bool,
    need: Option<String>,
    estado: Option<String>,
    from_transcript: Option<Usage>,
    from_statusline: Option<Usage>,
    /// The transcript's last reply.
    reply: Option<hangar_core::speech::turn::Reply>,
}

impl Entry {
    /// What it was doing at the last survey.
    pub fn last_state(&self) -> Option<State> {
        self.last_state
    }

    /// What the phone shows of the session beside its state.
    pub fn about_for_phone(
        &self,
        titles: &hangar_core::artifacts::Store,
    ) -> hangar_core::phone::About {
        let footer = &self.footer;
        let usage = footer.from_statusline.as_ref().or(footer.from_transcript.as_ref());
        let links = &self.record.links;
        let all: Vec<String> = links.attached.iter().chain(&links.found).cloned().collect();
        let artifacts = titles
            .shared(&self.record.id, &all)
            .into_iter()
            .filter(|info| {
                hangar_core::session_links::parse(&info.url)
                    .is_some_and(|l| l.kind == hangar_core::session_links::Kind::Artifact)
            })
            .map(|info| hangar_core::phone::Link {
                label: info.title.unwrap_or_else(|| "Artifact".into()),
                url: info.url,
            })
            .collect();
        hangar_core::phone::About {
            shell: !rules::runs_agent(self.record.run.as_deref()),
            need: footer.need.clone(),
            line: footer.estado.clone(),
            model: usage.and_then(|u| u.model.clone()),
            context: usage.and_then(|u| u.context_percent),
            artifacts,
        }
    }

    /// [`Entry::wake_command_in`] with the built-in agents.
    #[cfg(test)]
    pub fn wake_command(&self, base: &str) -> String {
        self.wake_command_in(hangar_core::agent::Registry::builtin(), base)
    }

    /// What its shell runs when it wakes now, with the agents of `registry`, the config's. A
    /// conversation id reported after the session was restored or opened wins over the
    /// command it was given then, so the right conversation resumes; see
    /// [`rules::wake_command_in`].
    pub fn wake_command_in(&self, registry: &Registry, base: &str) -> String {
        match self.record.claude_session.as_deref() {
            Some(_) if self.fresh => self.command.clone(),
            Some(id) => {
                rules::wake_command_in(registry, base, self.record.run.as_deref(), Some(id))
            }
            None => self.command.clone(),
        }
    }

    pub fn new(record: PaneRecord, command: String) -> Entry {
        Entry {
            record,
            command,
            live: None,
            title: String::new(),
            bell_ms: 0,
            started_ms: now_ms(),
            was_working: false,
            typed_ms: 0,
            needs_you_since: 0,
            transcript: None,
            sizes: HashMap::new(),
            typist: None,
            last_state: None,
            footer: Footer::default(),
            typed: Default::default(),
            turn_watch: Default::default(),
            turn: None,
            fresh: false,
        }
    }

    /// The size the terminal should have: the last typist's, else any watcher's.
    fn wanted_size(&self) -> Option<Size> {
        self.typist
            .and_then(|c| self.sizes.get(&c).copied())
            .or_else(|| self.sizes.values().next().copied())
    }
}

/// The sessions a config's `panes[]` holds, asleep, with the command each wakes with.
/// A session whose folder is gone is dropped, as the window does.
/// How a new session `id` starts: on the `~/.claude-accounts.json` profile the user chose,
/// recorded so it wakes on that account later whatever the folder rules say, or asking as
/// before when none was chosen. An unknown profile is refused with the known ones.
pub fn chosen_pin(id: &str, account: Option<&str>) -> Result<Pin, String> {
    let Some(profile) = account else { return Ok(Pin::Ask) };
    let home = hangar_core::config::home();
    let account = accounts::Rules::load(&home).named_account(profile, &home)?;
    accounts::record(id, &account).map_err(|e| format!("no pude abrir la sesión: {e}"))?;
    Ok(Pin::Account(account))
}

pub fn restore(config: &Config) -> Vec<Entry> {
    let registry = config.registry();
    let mut continued: HashSet<PathBuf> = HashSet::new();
    config
        .panes
        .iter()
        .filter(|record| record.cwd.exists())
        .map(|record| {
            let run = record.run.as_deref();
            // An empty terminal takes no folder's conversation from the agents beside it.
            let first = rules::runs_agent(run) && continued.insert(record.cwd.clone());
            let id = record.claude_session.as_deref();
            let command = rules::start_command_in(&registry, &config.command, run, id, first);
            Entry::new(record.clone(), command)
        })
        .collect()
}

struct Client {
    tx: Arc<Outbox>,
    window: bool,
    attached: HashSet<String>,
    /// The session this window has on screen, as its last `Showing` said.
    showing: Option<String>,
    /// Whether it asked to hear every change of the heavy commands' runs.
    runs: bool,
    /// When the user last used this window, counted by `Inner::uses`.
    used: u64,
}

/// The window `hangar show` and the other screen requests go to: the one the user used
/// last, so a session opens where he is looking; the newest one when none was used yet.
fn current_window(windows: impl Iterator<Item = (u64, u64)>) -> Option<u64> {
    windows.max_by_key(|&(id, used)| (used, id)).map(|(id, _)| id)
}

/// A session Hangar started, followed until Claude Code in it takes its first prompt.
struct Follow {
    pane: String,
    prompt: Option<String>,
    enter: bool,
    progress: Launching,
}

pub struct Inner {
    pub config: Config,
    pub sessions: Vec<Entry>,
    clients: HashMap<u64, Client>,
    next_client: u64,
    /// Counts the windows' `Showing` messages, to tell which window was used last.
    uses: u64,
    follows: Vec<Follow>,
    /// Forwarded window requests waiting for an answer, by request id: the client and the
    /// deadline.
    pending_ui: HashMap<String, (u64, u64)>,
    published: (String, u64),
    pub repos: Vec<RepoInfo>,
    log: Log,
    /// Each worktree's pull request, from the last lookup.
    pub prs: HashMap<PathBuf, PrStatus>,
    /// The worktrees looked up at least once, so a first answer is not logged as a change.
    prs_asked: HashSet<PathBuf>,
    /// Every Portless route with its worktree.
    routes: Vec<(PathBuf, Route)>,
    /// Each repository's `origin` URL, for the links the phone shows.
    pub remotes: HashMap<PathBuf, String>,
    /// What a session asked or finished while the user looked elsewhere, as the window's bell
    /// lists it: kept from the event log for the phone's notices.
    pub inbox: Inbox,
    /// The notices on their way to phones whose app is closed; see `crate::phone::Ring`.
    pub rings: Vec<crate::phone::Ring>,
    /// The "☕" hold that keeps the machine running with the lid closed, while it is on.
    /// Off whenever the daemon starts; dropping it lets go.
    lid: Option<hangar_core::awake::Hold>,
    /// Link titles and artifact copies read from the transcripts; see `crate::titles`.
    pub titles: crate::titles::Titles,
    /// Why `config.json` is not the config in use, while it is not; see
    /// [`hangar_proto::DaemonMessage::ConfigProblem`].
    config_problem: Option<String>,
}

/// A running session's conversation, and when its terminal started.
pub struct Running {
    pub session: String,
    pub claude: String,
    pub cwd: PathBuf,
    pub started_ms: u64,
}

pub struct Daemon {
    inner: Mutex<Inner>,
    /// The profile folder, when the daemon runs on one.
    pub profile: Option<PathBuf>,
    notices: Sender<(String, Notice)>,
    /// Set once a stop was accepted: no program starts after it.
    stopping: AtomicBool,
    /// The phone client's server while it listens; turned on and off at runtime.
    pub phone: Mutex<Option<Arc<crate::phone::Phone>>>,
    /// What Tailscale said last and when, so the setup screen's polling does not run it
    /// every time.
    pub tailscale: Mutex<Option<(std::time::Instant, hangar_core::tailscale::Status)>>,
    /// File indexes, reviews and language servers; see `hangar_proto::code`.
    pub code: Arc<crate::code::Code>,
    /// The heavy commands agents run through the machine's queue; see `crate::runs`.
    pub runs: crate::runs::Runs,
}

impl Daemon {
    /// The daemon for `config`, with every saved session asleep, and the thread that hands
    /// terminal notices on to the clients.
    pub fn new(config: Config, profile: Option<PathBuf>) -> Arc<Daemon> {
        let sessions = restore(&config);
        let mut config = config;
        // The daemon owns the phone's token: `hangar phone` asks it rather than writing one.
        if config.phone.token.trim().is_empty() {
            config.phone.token = hangar_core::phone::new_token();
        }
        let (notices, rx) = mpsc::channel();
        let daemon = Arc::new(Daemon {
            inner: Mutex::new(Inner {
                config,
                sessions,
                clients: HashMap::new(),
                next_client: 1,
                uses: 0,
                follows: Vec::new(),
                pending_ui: HashMap::new(),
                published: (String::new(), 0),
                repos: Vec::new(),
                log: Log::load(events::file_in(hangar_core::config::state_dir())),
                prs: HashMap::new(),
                prs_asked: HashSet::new(),
                routes: Vec::new(),
                remotes: HashMap::new(),
                inbox: Inbox::default(),
                rings: Vec::new(),
                lid: None,
                titles: crate::titles::Titles::load(hangar_core::config::state_dir()),
                config_problem: hangar_core::config::load_problem(),
            }),
            profile,
            notices,
            stopping: AtomicBool::new(false),
            phone: Mutex::new(None),
            tailscale: Mutex::new(None),
            code: crate::code::Code::new(hangar_core::config::state_dir().join("review")),
            runs: crate::runs::Runs::new(
                hangar_core::runs::queue_dir(),
                hangar_core::config::state_dir(),
            ),
        });
        daemon.lock().persist();
        let weak = Arc::downgrade(&daemon);
        let spawned = std::thread::Builder::new()
            .name("hangard notices".into())
            .spawn(move || pass_notices(weak, rx));
        if let Err(e) = spawned {
            eprintln!("hangard: no thread for terminal notices: {e}");
        }
        daemon
    }

    /// The state, even after a thread panicked holding it: one broken request must not take
    /// every session down.
    /// A hold or a wait past [`crate::held::SLOW_LOCK`] is logged with the caller's place.
    #[track_caller]
    pub fn lock(&self) -> crate::held::Held<'_, Inner> {
        crate::held::lock(&self.inner, "state")
    }

    /// Takes a new client, or `None` once a stop was accepted. A stop is accepted holding the
    /// same lock, so no client slips in after the goodbyes were handed out.
    pub fn add_client(&self, tx: Arc<Outbox>, window: bool) -> Option<u64> {
        let mut inner = self.lock();
        if self.stopping.load(Ordering::Acquire) {
            return None;
        }
        let id = inner.next_client;
        inner.next_client += 1;
        inner.clients.insert(
            id,
            Client { tx, window, attached: HashSet::new(), showing: None, runs: false, used: 0 },
        );
        Some(id)
    }

    /// Forgets a client that closed: it stops watching, and what it was asked is answered.
    pub fn drop_client(&self, client: u64) {
        let (lives, unanswered) = {
            let mut inner = self.lock();
            let attached = inner
                .clients
                .remove(&client)
                .map(|c| {
                    c.tx.shut();
                    c.attached
                })
                .unwrap_or_default();
            let mut lives = Vec::new();
            for entry in inner.sessions.iter_mut().filter(|e| attached.contains(&e.record.id)) {
                entry.sizes.remove(&client);
                if entry.typist == Some(client) {
                    entry.typist = None;
                }
                lives.extend(entry.live.clone());
            }
            let unanswered: Vec<String> = inner
                .pending_ui
                .iter()
                .filter(|(_, (c, _))| *c == client)
                .map(|(id, _)| id.clone())
                .collect();
            for id in &unanswered {
                inner.pending_ui.remove(id);
            }
            (lives, unanswered)
        };
        for live in lives {
            live.unsubscribe(client);
        }
        for id in unanswered {
            reply(&id, false, "la ventana se cerró antes de contestar");
        }
    }

    /// Starts sending `client` every change of the runs, or stops.
    pub fn follow_runs(&self, client: u64, on: bool) {
        if let Some(c) = self.lock().clients.get_mut(&client) {
            c.runs = on;
        }
    }

    /// Whether any client follows the runs.
    pub fn runs_followed(&self) -> bool {
        self.lock().clients.values().any(|c| c.runs)
    }

    /// Sends `message` to every client that follows the runs.
    pub fn push_runs(&self, message: DaemonMessage) {
        for client in self.lock().clients.values().filter(|c| c.runs) {
            client.tx.send(Out::message(message.clone()));
        }
    }

    /// Each session as a run names it: its id, which is its pane's `HANGAR_PANE_ID`, its
    /// title and its folder's name.
    pub fn run_sessions(&self) -> Vec<hangar_core::runs::RunSession> {
        self.lock()
            .sessions
            .iter()
            .map(|e| hangar_core::runs::RunSession {
                id: e.record.id.clone(),
                title: rules::label(e.record.name.as_deref(), &e.title),
                folder: e
                    .record
                    .cwd
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            })
            .collect()
    }

    /// The runs as `hangar runs` and a window asking for them get them.
    pub fn runs_message(&self, id: u64) -> DaemonMessage {
        let sessions = self.run_sessions();
        DaemonMessage::Runs { id: Some(id), report: self.runs.report(&sessions) }
    }

    pub fn send(&self, client: u64, message: DaemonMessage) {
        if let Some(c) = self.lock().clients.get(&client) {
            c.tx.send(Out::message(message));
        }
    }

    /// Starts sending a session's output to a client, its current screen first.
    pub fn attach(
        &self,
        client: u64,
        id: u64,
        session: &str,
        cols: u16,
        rows: u16,
    ) -> Result<(), String> {
        let size = size_of(cols, rows);
        let (live, tx, title) = {
            let mut inner = self.lock();
            let tx = inner.clients.get(&client).map(|c| c.tx.clone()).ok_or("sin cliente")?;
            let entry = inner.entry_mut(session).ok_or(control::NOT_FOUND_SESSION)?;
            entry.sizes.insert(client, size);
            let (live, title) = (entry.live.clone(), entry.title.clone());
            if let Some(c) = inner.clients.get_mut(&client) {
                c.attached.insert(session.to_string());
            }
            (live, tx, title)
        };
        let Some(live) = live else {
            let attached = DaemonMessage::Attached {
                id,
                session: session.to_string(),
                cols,
                rows,
                asleep: true,
            };
            tx.send(Out::message(attached));
            return Ok(());
        };
        // This client hears the size in its `Attached`, so only the others get a notice and
        // no `Resized` reaches it before the attach it answers.
        if self.lock().entry(session).is_some_and(|e| e.typist.is_none()) {
            self.apply_size(session, &live, size, Some(client));
        }
        subscribe(&live, client, session, tx, Some(First::Attached(id)), &title);
        Ok(())
    }

    pub fn detach(&self, client: u64, session: &str) {
        let live = {
            let mut inner = self.lock();
            if let Some(c) = inner.clients.get_mut(&client) {
                c.attached.remove(session);
            }
            let Some(entry) = inner.entry_mut(session) else { return };
            entry.sizes.remove(&client);
            if entry.typist == Some(client) {
                entry.typist = None;
            }
            entry.live.clone()
        };
        if let Some(live) = live {
            live.unsubscribe(client);
        }
    }

    /// The conversations of the running sessions.
    pub fn conversations(&self) -> Vec<Running> {
        let inner = self.lock();
        inner
            .sessions
            .iter()
            .filter(|entry| entry.live.is_some())
            .filter_map(|entry| {
                Some(Running {
                    session: entry.record.id.clone(),
                    claude: entry.record.claude_session.clone()?,
                    cwd: entry.record.cwd.clone(),
                    started_ms: entry.started_ms,
                })
            })
            .collect()
    }

    /// The terminal a key for `session` is written to, while its program runs.
    pub fn terminal(&self, session: &str) -> Option<Arc<Live>> {
        self.lock().entry(session).and_then(|e| e.live.clone())
    }

    /// Notes what a client typed into a session once it was written to its terminal
    /// (`crate::typing`): that client becomes the typist, whose size the terminal takes.
    pub fn typed(&self, client: u64, session: &str, bytes: &[u8]) {
        let asked = std::time::Instant::now();
        let (live, size) = {
            let mut inner = self.lock();
            hangar_core::latency::log(
                "hangard",
                "typing waited for the state lock",
                asked.elapsed(),
            );
            let Some(entry) = inner.entry_mut(session) else { return };
            entry.typist = Some(client);
            entry.typed_ms = now_ms();
            entry.bell_ms = 0;
            entry.typed.feed(bytes);
            (entry.live.clone(), entry.sizes.get(&client).copied())
        };
        if let (Some(live), Some(size)) = (live, size) {
            self.apply_size(session, &live, size, None);
        }
    }

    /// A client resizes its own grid before the daemon hears the size, so a size the terminal
    /// does not take (another client typed last, or it already had that size) leaves that
    /// grid reshaped with nothing redrawing it: a pane shrunk and grown back draws black. That
    /// client gets the screen again at the terminal's size.
    pub fn resize(&self, client: u64, session: &str, cols: u16, rows: u16) {
        let size = size_of(cols, rows);
        let (live, typist) = {
            let mut inner = self.lock();
            let Some(entry) = inner.entry_mut(session) else { return };
            entry.sizes.insert(client, size);
            (entry.live.clone(), entry.typist.is_none_or(|typist| typist == client))
        };
        let Some(live) = live else { return };
        if !typist || !self.apply_size(session, &live, size, None) {
            self.redraw(client, &[session.to_string()]);
        }
    }

    /// Gives a running session's terminal `size`, and tells every client watching it but
    /// `except` when the size changed, so each client's grid keeps the daemon's shape. True
    /// when the size changed.
    fn apply_size(&self, session: &str, live: &Live, size: Size, except: Option<u64>) -> bool {
        let watchers = self.watchers(session, except);
        let notice = DaemonMessage::Resized {
            session: session.to_string(),
            cols: size.cols as u16,
            rows: size.rows as u16,
        };
        let mut changed = false;
        live.resize(size, || {
            changed = true;
            for tx in &watchers {
                tx.send(Out::message(notice.clone()));
            }
        });
        changed
    }

    /// Gives a terminal the phone's size, unless a window has it open: that one decides.
    pub fn fit_for_phone(&self, session: &str, cols: u16, rows: u16) -> bool {
        let live = {
            let inner = self.lock();
            if inner.clients.values().any(|c| c.attached.contains(session)) {
                return false;
            }
            inner.entry(session).and_then(|e| e.live.clone())
        };
        live.is_some_and(|live| {
            self.apply_size(session, &live, size_of(cols, rows), None);
            true
        })
    }

    /// The outboxes of every client attached to a session, but `except`.
    fn watchers(&self, session: &str, except: Option<u64>) -> Vec<Arc<Outbox>> {
        let inner = self.lock();
        inner
            .clients
            .iter()
            .filter(|(id, c)| Some(**id) != except && c.attached.contains(session))
            .map(|(_, c)| c.tx.clone())
            .collect()
    }

    /// Sends a client that fell behind a fresh snapshot of each session it lost output of.
    pub fn redraw(&self, client: u64, sessions: &[String]) {
        for session in sessions {
            let found = {
                let inner = self.lock();
                let tx = inner
                    .clients
                    .get(&client)
                    .filter(|c| c.attached.contains(session))
                    .map(|c| c.tx.clone());
                let live =
                    inner.entry(session).and_then(|e| Some((e.live.clone()?, e.title.clone())));
                tx.zip(live)
            };
            let Some((tx, (live, title))) = found else {
                if let Some(c) = self.lock().clients.get(&client) {
                    c.tx.redrawn(session);
                }
                continue;
            };
            subscribe(&live, client, session, tx, Some(First::Redraw), &title);
        }
    }

    /// Starts a sleeping session. A session Hangar recorded an account for always starts on
    /// it; `unrecorded` is how one without a record starts (`Pin::Ask` for the user, who answers
    /// the account question himself, `Pin::Folder` for an agent).
    ///
    /// With a pinned start `text` is typed once Claude is ready and `None` comes back; with
    /// `Pin::Ask`, or a session already running, `text` comes back untouched.
    pub fn wake(
        self: &Arc<Self>,
        session: &str,
        text: Option<(String, bool)>,
        unrecorded: Pin,
    ) -> Result<Option<(String, bool)>, String> {
        let running = self
            .lock()
            .entry(session)
            .map(|e| e.live.as_ref().map(|l| !l.exited.load(Ordering::Acquire)));
        match running {
            None => return Err(control::NOT_FOUND_SESSION.into()),
            Some(Some(true)) => return Ok(text),
            // The program ended: its last screen goes, so `start` runs it again, resuming the
            // same conversation when it had one.
            Some(Some(false)) => {
                if let Some(entry) = self.lock().entry_mut(session) {
                    entry.live = None;
                }
            }
            Some(None) => {}
        }
        let home = hangar_core::config::home();
        let recorded = accounts::recorded_account(&accounts::recorded_dir(), session, &home);
        let pin = recorded.map(Pin::Account).unwrap_or(unrecorded);
        self.start(session, &pin)?;
        if pin == Pin::Ask {
            // The account question stays the user's; the trust dialog of a folder Hangar made
            // does not.
            if self.made_by_hangar(session) {
                self.follow(session, None, false);
            }
            return Ok(text);
        }
        let (prompt, enter) = match text {
            Some((text, enter)) => (Some(text), enter),
            None => (None, true),
        };
        self.follow(session, prompt, enter);
        Ok(None)
    }

    /// Runs a session's shell, once, and hands every attached client its output.
    pub fn start(self: &Arc<Self>, session: &str, pin: &Pin) -> Result<(), String> {
        if self.stopping.load(Ordering::Acquire) {
            return Err(STOPPING.into());
        }
        let (cwd, command, size, browser_view) = {
            let mut inner = self.lock();
            let base = inner.config.command.clone();
            let registry = inner.config.registry();
            let browser_view = inner.config.browser_view;
            let entry = inner.entry_mut(session).ok_or(control::NOT_FOUND_SESSION)?;
            if entry.live.is_some() {
                return Ok(());
            }
            let command = entry.wake_command_in(&registry, &base);
            entry.fresh = false;
            (entry.record.cwd.clone(), command, entry.wanted_size(), browser_view)
        };
        // A state file left by an earlier session with this id would be read as this one's.
        status::clear(session);
        if self.made_by_hangar(session) {
            grant_trust(&cwd, pin);
        }
        let mut launch = rules::launch(session, &cwd, &command, pin, &[])
            .map_err(|e| format!("no pude arrancar la sesión: {e}"))?;
        hangar_core::pane::with_browser_port(&mut launch.env, browser_view, || {
            hangar_core::browser::mcp_config(hangar_core::config::state_dir())
        });
        if let Some(profile) = &self.profile {
            launch.env.push((PROFILE_ENV.into(), profile.to_string_lossy().into_owned()));
            // A window opened from inside the session is then a client of this daemon too:
            // the window honors the profile only beside this mark.
            launch.env.push((BACKEND_ENV.into(), "daemon".into()));
        }
        let notices = self.notices.clone();
        let id = session.to_string();
        let notify: live::Notify = Arc::new(move |notice| {
            let _ = notices.send((id.clone(), notice));
        });
        let live = Live::start(launch, size.unwrap_or(live::DEFAULT_SIZE), notify)
            .map_err(|e| format!("no pude arrancar la sesión: {e}"))?;
        let live = Arc::new(live);
        let watchers: Vec<(u64, Arc<Outbox>)> = {
            let mut inner = self.lock();
            let Some(entry) = inner.entry_mut(session) else { return Ok(()) };
            if entry.live.is_some() {
                // Another wake won the race; this one's shell ends with `live`.
                hangar_core::platform::process::hang_up(live.pid);
                return Ok(());
            }
            entry.live = Some(live.clone());
            entry.started_ms = now_ms();
            inner
                .clients
                .iter()
                .filter(|(_, c)| c.attached.contains(session))
                .map(|(id, c)| (*id, c.tx.clone()))
                .collect()
        };
        // Each watcher attached while it slept drew it at its own size; the terminal took one
        // size for all, which every watcher hears before the first byte drawn at it.
        for (client, tx) in watchers {
            subscribe(&live, client, session, tx, Some(First::Resized), "");
        }
        let (code, id) = (self.code.clone(), session.to_string());
        crate::files::background("start commit", move || code.record_start(&id, &cwd));
        Ok(())
    }

    /// Every session's id and folder, for the file and language requests.
    pub fn code_sessions(&self) -> Vec<crate::code::SessionAt> {
        let inner = self.lock();
        inner
            .sessions
            .iter()
            .map(|e| crate::code::SessionAt { id: e.record.id.clone(), cwd: e.record.cwd.clone() })
            .collect()
    }

    /// Whether `session` runs in a folder Hangar made itself, the only ones whose trust dialog
    /// it answers: see `control::made_by_hangar`.
    fn made_by_hangar(&self, session: &str) -> bool {
        self.launching(session).trust
    }

    /// How a start of `session` is followed: past the trust dialog only in a folder Hangar
    /// made, whoever asked for the start.
    ///
    /// Claude Code's input box is read for Claude Code, a still screen for an agent whose
    /// screen Hangar cannot read, which never gets a key.
    fn launching(&self, session: &str) -> Launching {
        let screen = self.agent_of(session).map_or(ScreenDialect::Generic, |p| p.screen);
        // The check reads the disk, so it runs after the lock is let go.
        let found = {
            let inner = self.lock();
            inner.entry(session).map(|e| (e.record.cwd.clone(), inner.config.clone()))
        };
        match found {
            Some((cwd, config)) => Launching::in_folder(now_ms(), &cwd, &config, screen),
            None => Launching::for_screen(now_ms(), false, screen),
        }
    }

    /// Holds `text` for a session until Claude Code in it can take it, pressing no key on the
    /// way: the start's own follow, if any, is the one that answers a dialog.
    pub fn queue(&self, session: &str, text: String, enter: bool) {
        let progress = Launching::queued(now_ms());
        let pane = session.to_string();
        self.lock().follows.push(Follow { pane, prompt: Some(text), enter, progress });
    }

    /// Follows a starting session until Claude Code in it can take `prompt`.
    pub fn follow(&self, session: &str, prompt: Option<String>, enter: bool) {
        let prompt = prompt.filter(|p| !p.trim().is_empty());
        let progress = self.launching(session);
        self.lock().follows.push(Follow { pane: session.to_string(), prompt, enter, progress });
    }

    /// The agent a session runs, `None` for an empty terminal.
    fn agent_of(&self, session: &str) -> Option<AgentProfile> {
        let inner = self.lock();
        let run = inner.entry(session).and_then(|e| e.record.run.clone());
        inner.config.registry().for_run(&inner.config.command, run.as_deref())
    }

    /// Adds a session in `folder` running the configured agent, and starts it on `pin` when
    /// one is given.
    pub fn open(
        self: &Arc<Self>,
        id: String,
        folder: PathBuf,
        name: Option<String>,
        pin: Option<Pin>,
    ) -> Result<String, String> {
        self.open_running(id, folder, name, pin, None)
    }

    /// [`Daemon::open`] running `run` instead of the configured agent command; see
    /// [`hangar_proto::ClientMessage::New`].
    pub fn open_running(
        self: &Arc<Self>,
        id: String,
        folder: PathBuf,
        name: Option<String>,
        pin: Option<Pin>,
        run: Option<String>,
    ) -> Result<String, String> {
        self.open_prompted(id, folder, name, pin, run, None).map(|opened| opened.pane)
    }

    /// [`Daemon::open_running`] with a first message: on the command line of an agent that
    /// takes one, left in [`Opened::typed`] for Claude Code, and otherwise not sent at all.
    pub fn open_prompted(
        self: &Arc<Self>,
        id: String,
        folder: PathBuf,
        name: Option<String>,
        pin: Option<Pin>,
        run: Option<String>,
        prompt: Option<String>,
    ) -> Result<Opened, String> {
        // No agent named: the one the settings chose, or Claude Code by `command`.
        let run = run.or_else(|| self.lock().config.default_run());
        if let Some(run) = &run {
            self.lock().config.registry().check_run(run)?;
        }
        let (configured, registry) = {
            let inner = self.lock();
            (inner.config.command.clone(), inner.config.registry())
        };
        let (mut command, mut claude) = first_command_in(&registry, &configured, run.as_deref());
        let profile = registry.for_run(&configured, run.as_deref());
        let prompt = prompt.filter(|p| !p.trim().is_empty());
        let (mut typed, mut undelivered) = (None, None);
        if let (Some(prompt), Some(profile)) = (prompt, &profile) {
            match first_message(profile, &prompt, command_shell()) {
                FirstMessage::Typed => typed = Some(prompt),
                FirstMessage::OnCommandLine(with_prompt) => {
                    // A conversation id chosen for the plain start does not reach this one.
                    (command, claude) = (with_prompt, None);
                }
                FirstMessage::Undelivered(why) => undelivered = Some(why),
            }
        }
        let pane = self.open_with(id, folder, name, pin, command, run, claude)?;
        Ok(Opened { pane, typed, undelivered })
    }

    /// "Bifurcar": the session `id` in `session`'s folder resuming its conversation as a copy under a
    /// new id, started at once; see [`hangar_proto::ClientMessage::Fork`].
    pub fn fork(self: &Arc<Self>, session: &str, id: String) -> Result<String, String> {
        let (folder, name, run, from, configured, registry) = {
            let inner = self.lock();
            let entry =
                inner.entry(session).ok_or_else(|| control::NOT_FOUND_SESSION.to_string())?;
            let record = &entry.record;
            let from = record.claude_session.clone().ok_or_else(|| {
                "esta sesión todavía no tiene conversación para bifurcar".to_string()
            })?;
            (
                record.cwd.clone(),
                record.name.clone(),
                record.run.clone(),
                from,
                inner.config.command.clone(),
                inner.config.registry(),
            )
        };
        let profile = registry
            .for_run(&configured, run.as_deref())
            .ok_or_else(|| "una terminal vacía no tiene conversación para bifurcar".to_string())?;
        let (command, claude) = profile
            .fork(&from, &rules::conversation_id())
            .ok_or_else(|| format!("{} no permite bifurcar una conversación", profile.name))?;
        let name = name.map(|n| format!("{n} (bifurcada)"));
        self.open_with(id, folder, name, Some(Pin::Ask), command, run, claude)
    }

    /// [`Daemon::open`] with the command its shell runs the first time and the conversation
    /// id that command gives Claude Code, when it gives one.
    // One private call per way of opening; a struct would only rename these arguments.
    #[allow(clippy::too_many_arguments)]
    fn open_with(
        self: &Arc<Self>,
        id: String,
        folder: PathBuf,
        name: Option<String>,
        pin: Option<Pin>,
        command: String,
        run: Option<String>,
        claude: Option<String>,
    ) -> Result<String, String> {
        if !folder.is_dir() {
            return Err(control::NOT_FOUND_FOLDER.into());
        }
        {
            let mut inner = self.lock();
            if inner.entry(&id).is_some() {
                return Err("ya hay una sesión con ese id".into());
            }
            let record = PaneRecord {
                id: id.clone(),
                cwd: folder,
                name: name.filter(|n| !n.trim().is_empty()),
                paused: false,
                unread: false,
                claude_session: claude,
                chatting: false,
                links: Default::default(),
                run,
            };
            let fresh = record.claude_session.is_some();
            inner.sessions.push(Entry { fresh, ..Entry::new(record, command) });
            inner.persist();
        }
        if let Some(pin) = pin {
            self.start(&id, &pin)?;
        }
        Ok(id)
    }

    /// "Nuevo worktree": a worktree of one of the configured repositories on `branch`, and a
    /// session in it. Runs git, which fetches, so it is called off the client's thread.
    pub fn new_worktree(
        self: &Arc<Self>,
        repo: &Path,
        branch: &str,
        name: Option<String>,
        account: Option<&str>,
        asleep: bool,
    ) -> Result<String, String> {
        let workspaces = {
            let inner = self.lock();
            if !inner.config.repos.iter().any(|r| r == repo) {
                return Err(control::NOT_FOUND_PROJECT.into());
            }
            inner.config.workspaces_dir.clone()
        };
        let id = hangar_core::ids::new_id();
        // Checked before git makes anything, so an unknown account leaves no worktree behind.
        let pin = chosen_pin(&id, account)?;
        let folder = hangar_core::git::add_worktree(repo, &workspaces, branch)
            .map_err(|e| format!("no pude crear el worktree: {e}"))?;
        crate::files::refill_spare(repo.to_path_buf(), workspaces);
        let id = self.open(id, folder, name, (!asleep).then_some(pin))?;
        // Hangar made the worktree, so it answers the trust dialog as it does for a chat.
        if !asleep {
            self.follow(&id, None, false);
        }
        Ok(id)
    }

    /// "Nuevo chat libre": a free chat folder named after `name`, and a session in it.
    pub fn new_chat(
        self: &Arc<Self>,
        name: &str,
        account: Option<&str>,
        asleep: bool,
    ) -> Result<String, String> {
        let base = self.lock().config.chats_dir.clone();
        let id = hangar_core::ids::new_id();
        // A chosen account decides the chats folder and is recorded, so the session wakes on it
        // later whatever the folder rules say; without one the wrapper asks, as before.
        let (dir, pin) = match account {
            Some(profile) => {
                let home = hangar_core::config::home();
                let rules = accounts::Rules::load(&home);
                let (account, dir) = rules.chat_place(&base, profile, &home)?;
                accounts::record(&id, &account)
                    .map_err(|e| format!("no pude abrir el chat: {e}"))?;
                (dir, Pin::Account(account))
            }
            None => (base, Pin::Ask),
        };
        let folder = hangar_core::chats::create(&dir, name).map_err(|e| e.to_string())?;
        let name = Some(name.trim().to_string());
        let id = self.open(id, folder, name, (!asleep).then_some(pin))?;
        // Claude Code has never seen a folder made just now and asks whether to trust it;
        // Hangar made it, so it answers. The account question before it stays the user's.
        if !asleep {
            self.follow(&id, None, false);
        }
        Ok(id)
    }

    /// Opens an existing free chat on its latest conversation, or finds the session already
    /// open on it.
    pub fn open_chat(self: &Arc<Self>, folder: PathBuf) -> Result<String, String> {
        let (open, command) = {
            let inner = self.lock();
            let open = inner.sessions.iter().find(|e| e.record.cwd == folder);
            let command = &inner.config.command;
            (open.map(|e| e.record.id.clone()), format!("{command} --continue || {command}"))
        };
        if let Some(id) = open {
            return Ok(id);
        }
        let name = folder.file_name().map(|n| hangar_core::chats::title(&n.to_string_lossy()));
        // A chat in another account's chats folder reopens on that account, which the folder
        // rules alone would not give it.
        let home = hangar_core::config::home();
        let base = self.lock().config.chats_dir.clone();
        let pin = match accounts::Rules::load(&home).chat_account(&base, &folder, &home) {
            Some(account) if account != accounts::Account::from_config_dir(None, &home) => {
                Pin::Account(account)
            }
            _ => Pin::Ask,
        };
        self.open_with(hangar_core::ids::new_id(), folder, name, Some(pin), command, None, None)
    }

    /// Marks a session's state by hand; see [`hangar_proto::ClientMessage::Mark`].
    pub fn mark(&self, session: &str, state: &str) -> Result<(), String> {
        let state =
            State::from_slug(state).ok_or_else(|| format!("no conozco el estado {state}"))?;
        self.edit(session, |r| r.paused = state == State::Paused)?;
        // Pausing sticks; the other three are an override the agent's next report corrects.
        if state != State::Paused {
            status::report(session, state).map_err(|e| format!("no pude marcarla: {e}"))?;
        }
        Ok(())
    }

    /// Ends a session's program and takes it off the list.
    pub fn close(&self, session: &str) -> Result<(), String> {
        let live = {
            let mut inner = self.lock();
            let at = inner
                .sessions
                .iter()
                .position(|e| e.record.id == session)
                .ok_or(control::NOT_FOUND_SESSION)?;
            let entry = inner.sessions.remove(at);
            inner.config.snoozes.remove(session);
            inner.follows.retain(|f| f.pane != session);
            for client in inner.clients.values_mut() {
                client.attached.remove(session);
            }
            inner.persist();
            entry.live
        };
        status::clear(session);
        self.code.forget(session);
        if let Some(live) = live {
            hangar_core::platform::process::hang_up(live.pid);
        }
        Ok(())
    }

    /// Whether a session may be closed for an agent: asleep, ended or finished, and not
    /// being started.
    pub fn closable(&self, session: &str) -> Result<(), String> {
        let snapshot = self.snapshot();
        let state = snapshot.sessions.iter().find(|s| s.id == session).map(|s| s.state.clone());
        let inner = self.lock();
        let entry = inner.entry(session).ok_or(control::NOT_FOUND_SESSION)?;
        let live = entry.live.as_ref().is_some_and(|l| !l.exited.load(Ordering::Acquire));
        let starting = inner.follows.iter().any(|f| f.pane == session);
        if (live && state.as_deref() != Some(State::Done.slug())) || starting {
            return Err("solo cierro sesiones terminadas o dormidas: esa sigue abierta".into());
        }
        Ok(())
    }

    /// Changes a session's saved record and writes the config.
    pub fn edit(&self, session: &str, change: impl FnOnce(&mut PaneRecord)) -> Result<(), String> {
        let mut inner = self.lock();
        let entry = inner.entry_mut(session).ok_or(control::NOT_FOUND_SESSION)?;
        change(&mut entry.record);
        if entry.record.paused {
            status::clear(session);
        }
        inner.persist();
        Ok(())
    }

    /// Types into a session for the `hangar` CLI or the phone. A sleeping one is woken on the
    /// folder's account and the text waits for Claude; one still starting queues it.
    pub fn type_text(
        self: &Arc<Self>,
        session: &str,
        text: String,
        enter: bool,
    ) -> Result<String, String> {
        let (live, starting) = {
            let inner = self.lock();
            let entry = inner.entry(session).ok_or(control::NOT_FOUND_SESSION)?;
            (entry.live.clone(), inner.follows.iter().any(|f| f.pane == session))
        };
        if let Some(agent) = self.agent_of(session).filter(|p| p.screen != ScreenDialect::Claude) {
            return self.type_into_other_agent(session, &agent.name, live, starting, text, enter);
        }
        if starting {
            self.queue(session, text, enter);
            return Ok("la sesión está arrancando: le escribo cuando Claude esté listo".into());
        }
        if let Some(live) = live {
            // Enter on the trust dialog picks "No, exit": the text waits until it is gone.
            let dialog =
                hangar_core::context::trust_dialog(&visible_text(&live.term.lock())).is_some();
            if dialog {
                self.queue(session, text, enter);
                return Ok("Claude pregunta si confía en la carpeta: le escribo después".into());
            }
            type_into(&live, text, enter);
            return Ok(String::new());
        }
        self.wake(session, Some((text, enter)), Pin::Folder)?;
        Ok("la sesión dormía: la desperté y le escribo cuando Claude esté listo".into())
    }

    /// [`Daemon::type_text`] for an agent whose screen Hangar cannot read: typed only into one
    /// that already runs and shows no trust dialog, never into one that is starting up.
    fn type_into_other_agent(
        self: &Arc<Self>,
        session: &str,
        name: &str,
        live: Option<Arc<Live>>,
        starting: bool,
        text: String,
        enter: bool,
    ) -> Result<String, String> {
        let Some(live) = live.filter(|l| !l.exited.load(Ordering::Acquire)) else {
            self.wake(session, None, Pin::Folder)?;
            return Err(format!(
                "la sesión dormía: la desperté, pero {}: mandalo cuando esté lista",
                not_typed(name)
            ));
        };
        let asking = control::generic_trust_dialog(&visible_text(&live.term.lock()));
        if starting || asking {
            return Err(format!(
                "{name} está arrancando: {}: mandalo cuando esté listo",
                not_typed(name)
            ));
        }
        type_into(&live, text, enter);
        Ok(String::new())
    }

    /// The last `lines` rows of a session's terminal, its scrollback included.
    pub fn screen(&self, session: &str, lines: u32) -> Result<String, String> {
        let live = self.lock().entry(session).ok_or(control::NOT_FOUND_SESSION)?.live.clone();
        let live = live.ok_or("la sesión está dormida: no tiene terminal todavía")?;
        let term = live.term.lock();
        Ok(screen_text(&term, lines as i64).trim_end().to_string())
    }

    /// Hands a window a CLI request that changes what is on screen. With no window the
    /// command hears so at once.
    pub fn forward(&self, request: Request) {
        let mut inner = self.lock();
        let Some(window) = inner.current_window() else {
            drop(inner);
            return reply(&request.id, false, "no hay ninguna ventana abierta");
        };
        inner.pending_ui.insert(request.id.clone(), (window, request.deadline_ms));
        if let Some(client) = inner.clients.get(&window) {
            client.tx.send(Out::message(DaemonMessage::Ui { request }));
        }
    }

    /// Puts a session the CLI just opened on the window, in the caller's turn. Nobody waits for
    /// the window's answer: the command was already answered with the session's id.
    pub fn show_on_window(&self, session: &str, caller: Option<String>, deadline_ms: u64) {
        // The window must list the session before it is asked to show it.
        self.publish();
        let inner = self.lock();
        let Some(client) = inner.current_window().and_then(|w| inner.clients.get(&w)) else {
            return;
        };
        let request = control::Request {
            id: format!("show-{session}"),
            caller,
            deadline_ms,
            account: None,
            action: control::Action::Show { session: session.to_string() },
        };
        client.tx.send(Out::message(DaemonMessage::Ui { request }));
    }

    /// Passes a window's answer on to the command waiting for it.
    pub fn answer(&self, client: u64, request: &str, ok: bool, message: &str) {
        let asked = self.lock().pending_ui.remove(request);
        match asked {
            Some((window, _)) if window == client => reply(request, ok, message),
            Some(other) => {
                self.lock().pending_ui.insert(request.to_string(), other);
            }
            None => {}
        }
    }

    /// The window the user used last, for a `hangar shot`.
    pub fn window(&self) -> Option<Arc<Outbox>> {
        let inner = self.lock();
        inner.current_window().and_then(|w| inner.clients.get(&w)).map(|c| c.tx.clone())
    }

    /// Stops serving: refused while a session is awake unless `force`. Accepted, it ends
    /// every running program, saves `config.json` and gives every client's outbox, so the
    /// caller can answer, say goodbye and exit.
    pub fn stop(&self, force: bool) -> Result<Vec<Arc<Outbox>>, String> {
        let mut inner = self.lock();
        let awake: Vec<String> = inner
            .sessions
            .iter()
            .filter(|e| e.live.as_ref().is_some_and(|l| !l.exited.load(Ordering::Acquire)))
            .map(|e| e.record.id.clone())
            .collect();
        if !awake.is_empty() && !force {
            return Err(format!(
                "{} session(s) are awake ({}) and stopping the daemon ends their programs; \
                 run `hangard stop --force` to stop anyway",
                awake.len(),
                awake.join(", ")
            ));
        }
        self.stopping.store(true, Ordering::Release);
        // Stopping lets the machine sleep with the lid closed again.
        inner.lid = None;
        inner.follows.clear();
        inner.persist();
        for entry in &inner.sessions {
            if let Some(live) = &entry.live {
                hangar_core::platform::process::hang_up(live.pid);
            }
        }
        Ok(inner.clients.values().map(|c| c.tx.clone()).collect())
    }

    /// Every session as `hangar sessions` shows them.
    pub fn snapshot(&self) -> Snapshot {
        self.survey().0
    }

    /// The list `hangar sessions` reads, and the candidates it was ordered from, which the
    /// phone's list is built from too.
    pub fn survey(&self) -> (Snapshot, Vec<Candidate>) {
        let now = now_ms();
        let lid = self.lock().lid.is_some();
        let readings: Vec<(String, Option<Arc<Live>>)> =
            self.lock().sessions.iter().map(|e| (e.record.id.clone(), e.live.clone())).collect();
        // The screens are read outside `Inner`; see the module comment.
        let mut screens: HashMap<String, (String, u64, bool)> = HashMap::new();
        // So are the hooks' state files: a slow disk must not hold every client's request.
        let reports: HashMap<String, (Option<State>, Option<u64>)> = readings
            .iter()
            .map(|(id, _)| (id.clone(), (status::reported(id), status::reported_age_ms(id))))
            .collect();
        for (id, live) in &readings {
            if let Some(live) = live {
                let term = live.term.lock();
                screens.insert(
                    id.clone(),
                    (
                        visible_text(&term),
                        live.last_output_ms.load(Ordering::Acquire),
                        live.exited.load(Ordering::Acquire),
                    ),
                );
            }
        }
        let mut inner = self.lock();
        let inner = &mut *inner;
        if inner.config.quiet.as_ref().is_some_and(|q| !q.active(now)) {
            inner.config.quiet = None;
            inner.persist();
        }
        let quiet = inner.config.quiet.is_some();
        let active = inner.active();
        let mut snoozes = std::mem::take(&mut inner.config.snoozes);
        let snoozed_before = snoozes.len();
        let mut happened: Vec<LogEvent> = Vec::new();
        let chats_dir = inner.config.chats_dir.clone();
        let mut owners: HashMap<PathBuf, (String, Option<String>, bool, PathBuf)> = HashMap::new();
        for repo in &inner.repos {
            for tree in &repo.worktrees {
                owners.insert(
                    tree.path.clone(),
                    (repo.name.clone(), tree.branch.clone(), tree.is_main, repo.path.clone()),
                );
            }
        }
        let mut candidates = Vec::new();
        let mut folders = Vec::new();
        let registry = inner.config.registry();
        let command = &inner.config.command;
        for entry in inner.sessions.iter_mut() {
            let id = entry.record.id.clone();
            let screen = screens.get(&id);
            // A session added since the files were read is read on the next survey.
            let (reported, reported_age) = reports.get(&id).copied().unwrap_or((None, None));
            let says = screen.is_some_and(|(text, _, _)| rules::waits_for_background_agents(text));
            let waiting =
                reported == Some(State::Done) && rules::background_running(says, reported_age);
            let last_output = screen.map(|(_, at, _)| *at).unwrap_or(0);
            let state = rules::decide(Reading {
                paused: entry.record.paused,
                exited: screen.is_some_and(|(_, _, exited)| *exited),
                held: None,
                reported: rules::settle_report(reported, waiting),
                quiet_for_ms: now.saturating_sub(last_output),
                was_working: entry.was_working,
                bell: entry.bell_ms > 0,
            });
            entry.was_working = state == State::Working;
            let before = entry.last_state.replace(state);
            let source = turn_source(entry, registry.for_run(command, entry.record.run.as_deref()));
            publish_turn(entry, source, before, state, screen, now);
            let what = match state {
                State::NeedsYou => What::Asked { need: entry.footer.need.clone() },
                _ => What::Finished { estado: entry.footer.estado.clone() },
            };
            let on_screen = active.as_deref() == Some(id.as_str());
            if before
                .is_some_and(|before| hangar_core::notify::worth_telling(before, state, on_screen))
            {
                happened.push(LogEvent {
                    at_ms: now,
                    session: id.clone(),
                    title: rules::label(entry.record.name.as_deref(), &entry.title),
                    what,
                    notify: !quiet,
                    held: quiet,
                    ..LogEvent::default()
                });
            }
            let snoozed = snoozes.get(&id).is_some_and(|s| {
                now < s.until_ms && (s.state.is_empty() || s.state == state.slug())
            });
            if !snoozed {
                snoozes.remove(&id);
            }
            match state {
                State::NeedsYou if entry.needs_you_since == 0 => entry.needs_you_since = now,
                State::NeedsYou => {}
                _ => entry.needs_you_since = 0,
            }
            let owner = owners.get(&entry.record.cwd);
            let project_name = owner
                .map(|(name, ..)| name.clone())
                .or_else(|| {
                    hangar_core::chats::is_any_chat(&chats_dir, &entry.record.cwd)
                        .then(|| hangar_core::chats::GROUP.to_string())
                })
                .unwrap_or_else(|| {
                    entry
                        .record
                        .cwd
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                });
            let branch = owner.and_then(|(_, branch, ..)| branch.clone());
            let activity = last_output.max(entry.started_ms);
            candidates.push(Candidate {
                id,
                state,
                title: rules::label(entry.record.name.as_deref(), &entry.title),
                project: owner.map(|(.., repo)| repo.clone()),
                project_name,
                activity_ms: activity,
                started_ms: entry.started_ms,
                needs_you_since: (entry.needs_you_since > 0).then_some(entry.needs_you_since),
                unread: entry.record.unread,
                is_default_branch: owner.is_some_and(|(_, _, main, _)| *main),
                is_detached: branch.as_deref() == Some("(detached)"),
                pr: None,
                asleep: entry.live.is_none(),
                idle_ms: now.saturating_sub(activity),
                typed_ms: entry.typed_ms,
                quiet_ms: last_message_ms(entry)
                    .map(|at| now.saturating_sub(at))
                    .unwrap_or(u64::MAX),
            });
            folders.push((entry.record.cwd.clone(), branch.unwrap_or_default()));
        }
        let snoozes_changed = snoozes.len() != snoozed_before;
        inner.config.snoozes = snoozes;
        if snoozes_changed {
            inner.persist();
        }
        for event in &mut happened {
            event.project = candidates
                .iter()
                .find(|c| c.id == event.session)
                .map(|c| c.project_name.clone())
                .unwrap_or_default();
        }
        inner.log_all(happened);
        // A session put off by hand leaves the queue of waiting sessions until it is due.
        let queued: Vec<Candidate> = candidates
            .iter()
            .filter(|c| !inner.config.snoozes.contains_key(&c.id))
            .cloned()
            .collect();
        let order: HashMap<String, (usize, &'static str)> = view::waiting_order(&queued)
            .into_iter()
            .enumerate()
            .map(|(rank, (candidate, why))| (candidate.id.clone(), (rank, why.label())))
            .collect();
        let sessions = candidates
            .iter()
            .zip(folders)
            .map(|(candidate, (folder, branch))| {
                let waiting = order.get(&candidate.id);
                control::Session {
                    id: candidate.id.clone(),
                    name: candidate.title.clone(),
                    project: candidate.project_name.clone(),
                    folder,
                    branch,
                    state: candidate.state.slug().to_string(),
                    waiting: waiting.map(|(_, why)| why.to_string()),
                    attention: waiting.map(|(rank, _)| *rank),
                    asleep: candidate.asleep,
                }
            })
            .collect();
        let snapshot =
            Snapshot { written_ms: 0, active, sessions, writer: Some("hangard".into()), lid };
        (snapshot, candidates)
    }

    /// Merges a window's save into the config and writes it; see
    /// [`hangar_proto::ClientMessage::SaveConfig`].
    pub fn save_config(
        &self,
        client: u64,
        base: &serde_json::Value,
        theirs: &serde_json::Value,
    ) -> Result<(), String> {
        let mut inner = self.lock();
        let ours = serde_json::to_value(&inner.config).map_err(|e| e.to_string())?;
        let merged = hangar_core::config::merge_settings(&ours, base, theirs)?;
        let config: Config = serde_json::from_value(merged)
            .map_err(|e| format!("the window sent a config that does not read: {e}"))?;
        inner.config = config;
        inner.persist();
        let now = serde_json::to_value(&inner.config).ok().filter(|now| *now != ours);
        if let Some(config) = now {
            inner.config_changed(&config, Some(client));
        }
        Ok(())
    }

    /// Runs on a `config.json` edited by hand: every top-level field that differs between
    /// `base`, the last good file, and `theirs`, the edited one, replaces the daemon's, as a
    /// window's save does. The file is written again only when it lacks what the daemon
    /// holds: the sessions, or saves held while it did not read.
    pub fn take_config_edit(
        &self,
        base: Option<&serde_json::Value>,
        theirs: &serde_json::Value,
    ) -> Result<(), String> {
        let mut inner = self.lock();
        let ours = serde_json::to_value(&inner.config).map_err(|e| e.to_string())?;
        let merged = hangar_core::config::merge_settings(&ours, base.unwrap_or(&ours), theirs)?;
        let config: Config = serde_json::from_value(merged).map_err(|e| e.to_string())?;
        inner.config = config;
        let held = inner.config_problem.is_some();
        hangar_core::config::hold_saves(false);
        let now = serde_json::to_value(&inner.config).map_err(|e| e.to_string())?;
        let on_disk = serde_json::from_value::<Config>(theirs.clone())
            .ok()
            .and_then(|read| serde_json::to_value(read).ok());
        if held || on_disk.as_ref() != Some(&now) {
            inner.persist();
        }
        if now != ours {
            inner.config_changed(&now, None);
        }
        drop(inner);
        self.set_config_problem(None);
        Ok(())
    }

    /// Says to every window why `config.json` is not in use, or that it is again.
    pub fn set_config_problem(&self, problem: Option<String>) {
        let mut inner = self.lock();
        if inner.config_problem == problem {
            return;
        }
        inner.config_problem = problem.clone();
        for client in inner.clients.values().filter(|c| c.window) {
            let message = DaemonMessage::ConfigProblem { problem: problem.clone() };
            client.tx.send(Out::message(message));
        }
    }

    /// What a window hears as it connects: a config problem it would not know of otherwise.
    pub fn greet(&self, client: u64) {
        let inner = self.lock();
        let (Some(c), Some(problem)) = (inner.clients.get(&client), &inner.config_problem) else {
            return;
        };
        if c.window {
            let message = DaemonMessage::ConfigProblem { problem: Some(problem.clone()) };
            c.tx.send(Out::message(message));
        }
    }

    /// A window says which session it has on screen.
    /// It also says the user is using that window, since a window sends it when he opens a
    /// session in it or brings it to the front.
    pub fn set_showing(&self, client: u64, session: Option<String>) {
        let mut inner = self.lock();
        inner.uses += 1;
        let used = inner.uses;
        if let Some(c) = inner.clients.get_mut(&client) {
            c.showing = session.clone();
            c.used = used;
        }
        // Opening it on the computer is reading it, so the phone neither rings nor lists it.
        if let Some(session) = session {
            inner.rings.retain(|ring| ring.session != session);
            inner.inbox.mark_read(&session);
        }
    }

    /// Every session's saved record, in the list's order.
    pub fn records(&self) -> Vec<PaneRecord> {
        self.lock().sessions.iter().map(|e| e.record.clone()).collect()
    }

    /// What each session's card shows beside its state, in the list's order.
    pub fn details(&self) -> Vec<SessionDetail> {
        let inner = self.lock();
        inner
            .sessions
            .iter()
            .map(|entry| {
                let id = &entry.record.id;
                let footer = &entry.footer;
                SessionDetail {
                    session: id.clone(),
                    snoozed_until: inner.config.snoozes.get(id).map(|s| s.until_ms),
                    estado: footer.estado.clone(),
                    need: footer.need.clone(),
                    pr: inner.prs.get(&entry.record.cwd).cloned(),
                    usage: footer
                        .from_statusline
                        .clone()
                        .or_else(|| footer.from_transcript.clone()),
                    servers: inner
                        .routes
                        .iter()
                        .filter(|(folder, _)| portless::same_folder(folder, &entry.record.cwd))
                        .map(|(_, route)| route.clone())
                        .collect(),
                    links: {
                        let links = &entry.record.links;
                        let all: Vec<String> =
                            links.attached.iter().chain(&links.found).cloned().collect();
                        inner.titles.store.shared(id, &all)
                    },
                    turn: entry.turn.clone(),
                }
            })
            .collect()
    }

    /// Starts the phone client's server when `config.json` says so. A port somebody else
    /// holds only costs the phone: the daemon says so and serves everything else.
    pub fn start_phone(self: &Arc<Self>) {
        if self.lock().config.phone.enabled
            && let Err(e) = self.phone_on()
        {
            eprintln!("hangard: {e}");
        }
    }

    /// The process id of a session's running program: `Err` for an unknown or sleeping one.
    pub fn session_pid(&self, session: &str) -> Result<u32, String> {
        let inner = self.lock();
        let entry = inner.entry(session).ok_or_else(|| format!("no hay una sesión {session}"))?;
        match entry.live.as_ref().map(|live| live.pid) {
            Some(pid) if pid > 0 => Ok(pid as u32),
            Some(_) => Err("no sé qué proceso corre esta sesión".into()),
            None => Err("la sesión está dormida".into()),
        }
    }

    /// The phone server's settings, for `hangar phone`.
    pub fn phone_settings(&self) -> PhoneSettings {
        let record = self.lock().config.phone.clone();
        PhoneSettings {
            enabled: record.enabled,
            port: record.port,
            token: record.token,
            listening: self.phone().map(|phone| phone.port),
        }
    }

    /// "No molestar", while it is on.
    pub fn quiet(&self) -> Option<QuietRecord> {
        self.lock().config.quiet.clone()
    }

    /// The whole list as a client receives it: `id` is the request it answers, if any.
    pub fn sessions_message(&self, id: Option<u64>) -> DaemonMessage {
        let mut snapshot = self.snapshot();
        snapshot.written_ms = now_ms();
        DaemonMessage::Sessions {
            id,
            snapshot,
            records: self.records(),
            details: self.details(),
            quiet: self.quiet(),
        }
    }

    /// Keeps the machine running with the lid closed, or lets it go; see
    /// [`hangar_proto::ClientMessage::Lid`]. Taking the hold runs `systemd-inhibit` on Linux.
    pub fn set_lid(&self, on: bool) -> Result<String, String> {
        if !on {
            self.lock().lid = None;
            return Ok("la tapa vuelve a suspender la máquina".into());
        }
        if self.lock().lid.is_some() {
            return Ok(LID_ON.into());
        }
        let hold = hangar_core::awake::hold_lid().map_err(|e| format!("no se pudo: {e:#}"))?;
        self.lock().lid = Some(hold);
        Ok(LID_ON.into())
    }

    /// Puts a session off; see [`hangar_proto::ClientMessage::Snooze`].
    pub fn snooze(&self, session: &str, until: u64) -> Result<(), String> {
        let mut inner = self.lock();
        let state = inner.entry(session).ok_or(control::NOT_FOUND_SESSION)?.last_state;
        if until <= now_ms() {
            inner.config.snoozes.remove(session);
        } else {
            let state = state.map(|s| s.slug().to_string()).unwrap_or_default();
            inner
                .config
                .snoozes
                .insert(session.to_string(), SnoozeRecord { until_ms: until, state });
        }
        inner.persist();
        Ok(())
    }

    /// Turns "No molestar" on until `until` (or until turned off), or off.
    pub fn set_quiet(&self, on: bool, until: Option<u64>) {
        let mut inner = self.lock();
        inner.config.quiet = on.then_some(QuietRecord { until_ms: until });
        inner.persist();
    }

    /// The logged events after `since`.
    pub fn events_since(&self, since: u64) -> Vec<LogEvent> {
        self.lock().log.since(since)
    }

    /// The worktrees whose pull request is worth asking for: every session's folder but the
    /// main worktrees, which hold the default branch.
    pub fn pr_worktrees(&self) -> Vec<PathBuf> {
        let inner = self.lock();
        let main: HashSet<&PathBuf> = inner
            .repos
            .iter()
            .flat_map(|r| r.worktrees.iter().filter(|t| t.is_main).map(|t| &t.path))
            .collect();
        let mut wanted: Vec<PathBuf> = Vec::new();
        for entry in &inner.sessions {
            if !main.contains(&entry.record.cwd) && !wanted.contains(&entry.record.cwd) {
                wanted.push(entry.record.cwd.clone());
            }
        }
        wanted
    }

    /// Takes a lookup of `asked`'s pull requests, logging what changed in each since the last.
    pub fn set_prs(&self, asked: &[PathBuf], found: HashMap<PathBuf, PrStatus>) {
        let now = now_ms();
        let mut inner = self.lock();
        let mut happened = Vec::new();
        for folder in asked {
            let before = inner.prs.get(folder).cloned();
            let after = found.get(folder).cloned();
            let first = inner.prs_asked.insert(folder.clone());
            if let Some(after) = &after
                && !first
                && before.as_ref().is_none_or(|b| changed(b, after))
                && let Some(entry) = inner.sessions.iter().find(|e| &e.record.cwd == folder)
            {
                happened.push(LogEvent {
                    at_ms: now,
                    session: entry.record.id.clone(),
                    title: rules::label(entry.record.name.as_deref(), &entry.title),
                    what: What::Pr {
                        before: before.clone().map(Box::new),
                        now: Box::new(after.clone()),
                    },
                    ..LogEvent::default()
                });
            }
            match after {
                Some(after) => inner.prs.insert(folder.clone(), after),
                None => inner.prs.remove(folder),
            };
        }
        let asked: HashSet<&PathBuf> = asked.iter().collect();
        inner.prs.retain(|folder, _| asked.contains(folder));
        inner.prs_asked.retain(|folder| asked.contains(folder));
        inner.log_all(happened);
    }

    /// Takes the Portless routes with their worktrees.
    pub fn set_routes(&self, routes: Vec<(PathBuf, Route)>) {
        self.lock().routes = routes;
    }

    /// Reads again, at most every [`FOOTER_EVERY_MS`], the footer and the context of each
    /// session whose transcript or status line copy changed. Files are read outside the
    /// state's lock.
    pub fn refresh_footers(&self) {
        let now = now_ms();
        let statuslines = usage::statusline_dir();
        type Wanted = (String, Option<String>, Option<PathBuf>, u64, Option<u64>);
        let wanted: Vec<Wanted> = self
            .lock()
            .sessions
            .iter()
            .map(|e| {
                let transcript = e.transcript.clone();
                let ended = e.turn_watch.ended();
                (
                    e.record.id.clone(),
                    e.record.claude_session.clone(),
                    transcript,
                    e.footer.read_ms,
                    ended,
                )
            })
            .collect();
        for (id, claude, transcript, read_ms, ended) in wanted {
            let Some(claude) = claude else { continue };
            let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
            let line_file = usage::statusline_file(&statuslines, &claude);
            let line_modified = modified(&line_file);
            let transcript_modified = transcript.as_deref().and_then(modified);
            let (seen_line, seen_transcript) = {
                let inner = self.lock();
                let Some(entry) = inner.entry(&id) else { continue };
                (entry.footer.statusline_modified, entry.footer.transcript_modified)
            };
            let line = (line_modified != seen_line)
                .then(|| line_modified.and_then(|_| usage::read_statusline(&statuslines, &claude)));
            let due = now.saturating_sub(read_ms) >= FOOTER_EVERY_MS;
            // A turn that ended waits for its reply, so it is read at once, once.
            let waiting = ended.is_some_and(|ended| read_ms < ended);
            let read = ((due && transcript_modified != seen_transcript) || waiting)
                .then(|| transcript.as_deref().map(read_footer))
                .flatten();
            let mut inner = self.lock();
            let Some(entry) = inner.entry_mut(&id) else { continue };
            if let Some(line) = line {
                entry.footer.statusline_modified = line_modified;
                entry.footer.from_statusline = line;
            }
            let Some((need, estado, from_transcript, reply)) = read else { continue };
            let footer = &mut entry.footer;
            let logged = footer.read && estado.is_some() && estado != footer.estado;
            footer.transcript_modified = transcript_modified;
            footer.read_ms = now;
            footer.read = true;
            footer.need = need;
            footer.estado = estado.clone();
            footer.from_transcript = from_transcript;
            footer.reply = reply;
            if let (true, Some(text)) = (logged, estado) {
                let event = LogEvent {
                    at_ms: now,
                    session: id.clone(),
                    title: rules::label(entry.record.name.as_deref(), &entry.title),
                    what: What::Estado { text },
                    ..LogEvent::default()
                };
                inner.log_all(vec![event]);
            }
        }
    }

    /// Writes `sessions.json` when it changed or as a heartbeat, and tells every client
    /// when the list, a saved record, a session's details or "No molestar" changed.
    pub fn publish(&self) {
        self.publish_timed(&mut crate::files::TickTimes::default());
    }

    /// [`Daemon::publish`], timing each of its parts into `times` as `publish/<part>`.
    pub fn publish_timed(&self, times: &mut crate::files::TickTimes) {
        let mut lap = crate::files::Lap::start();
        let (mut snapshot, candidates) = self.survey();
        lap.end(times, "publish/survey");
        if let Some(phone) = self.phone() {
            phone.publish(self, &candidates);
        }
        lap.end(times, "publish/phone");
        let records = self.records();
        let details = self.details();
        let quiet = self.quiet();
        let Ok(body) = serde_json::to_string(&(&snapshot, &records, &details, &quiet)) else {
            return;
        };
        lap.end(times, "publish/gather");
        let now = now_ms();
        let changed = {
            let inner = self.lock();
            if inner.published.0 == body
                && now.saturating_sub(inner.published.1) < control::HEARTBEAT_MS
            {
                return;
            }
            inner.published.0 != body
        };
        snapshot.written_ms = now;
        // Written by the saves thread: the clients hear of a change whatever the disk does.
        match serde_json::to_vec(&snapshot) {
            Ok(bytes) => {
                crate::saves::queue(control::snapshot_path(), bytes, crate::saves::Flush::Plain)
            }
            Err(e) => eprintln!("hangard: could not write the session list: {e}"),
        }
        lap.end(times, "publish/sessions.json");
        let mut inner = self.lock();
        inner.published = (body, now);
        if changed {
            for client in inner.clients.values() {
                let message = DaemonMessage::Sessions {
                    id: None,
                    snapshot: snapshot.clone(),
                    records: records.clone(),
                    details: details.clone(),
                    quiet: quiet.clone(),
                };
                client.tx.send(Out::message(message));
            }
        }
        drop(inner);
        lap.end(times, "publish/send");
    }

    /// Walks each starting session past Claude Code's folder trust dialog, when it may, and
    /// types its prompt once Claude waits for one. Only the first follow of a session acts on
    /// a tick, so a second message never overtakes the first.
    pub fn drive_follows(&self) {
        let now = now_ms();
        let follows = std::mem::take(&mut self.lock().follows);
        if follows.is_empty() {
            return;
        }
        let mut keep = Vec::new();
        let mut seen = HashSet::new();
        for mut follow in follows {
            let found =
                self.lock().entry(&follow.pane).and_then(|e| Some((e.live.clone()?, e.started_ms)));
            let Some((live, started)) = found else { continue };
            if !seen.insert(follow.pane.clone()) {
                keep.push(follow);
                continue;
            }
            let (screen, cursor) = {
                let term = live.term.lock();
                (visible_text(&term), cursor_line(&term))
            };
            let sighting = Sighting {
                screen: &screen,
                cursor_line: &cursor,
                reported: status::reported(&follow.pane).is_some(),
                exited: live.exited.load(Ordering::Acquire),
            };
            match follow.progress.step(&sighting, now) {
                Step::Wait => keep.push(follow),
                Step::Press(keys) => {
                    eprintln!(
                        "hangard: session {} answered the trust dialog by keys after {} ms",
                        follow.pane,
                        now.saturating_sub(started)
                    );
                    live.write(keys.to_vec());
                    keep.push(follow);
                }
                Step::GiveUp => {
                    if follow.prompt.is_some() {
                        eprintln!(
                            "hangard: session {} ended, refused its folder or never got ready; its first message was not typed",
                            follow.pane
                        );
                    }
                }
                // Only Claude Code's readiness is read from its screen; another agent's is a
                // guess, and a guess must never answer a dialog such as a folder trust prompt.
                Step::Ready if follow.progress.screen != ScreenDialect::Claude => {
                    if follow.prompt.is_some() {
                        eprintln!(
                            "hangard: session {} runs an agent whose screen Hangar cannot read; nothing was typed",
                            follow.pane
                        );
                    }
                }
                Step::Ready => {
                    // Text queued for a session running for long says nothing about its start.
                    let took = now.saturating_sub(started);
                    if took < control::LAUNCH_GIVE_UP_MS {
                        eprintln!(
                            "hangard: session {} ready for text {took} ms after start",
                            follow.pane
                        );
                    }
                    if let Some(text) = follow.prompt.take() {
                        type_into(&live, text, follow.enter);
                    }
                }
            }
        }
        let mut inner = self.lock();
        let added = std::mem::take(&mut inner.follows);
        keep.extend(added);
        inner.follows = keep;
    }

    /// Answers forwarded requests whose window never did.
    pub fn expire_forwards(&self) {
        let now = now_ms();
        let expired: Vec<String> = {
            let mut inner = self.lock();
            let ids: Vec<String> = inner
                .pending_ui
                .iter()
                .filter(|(_, (_, deadline))| now > *deadline)
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                inner.pending_ui.remove(id);
            }
            ids
        };
        for id in expired {
            reply(&id, false, "se acabó el tiempo esperando la ventana");
        }
    }
}

impl Inner {
    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.sessions.iter().find(|e| e.record.id == id)
    }

    pub fn entry_mut(&mut self, id: &str) -> Option<&mut Entry> {
        self.sessions.iter_mut().find(|e| e.record.id == id)
    }

    /// The session on screen: what the window CLI requests go to shows.
    fn active(&self) -> Option<String> {
        self.current_window().and_then(|w| self.clients.get(&w)).and_then(|c| c.showing.clone())
    }

    fn current_window(&self) -> Option<u64> {
        current_window(self.clients.iter().filter(|(_, c)| c.window).map(|(id, c)| (*id, c.used)))
    }

    /// Records events in the log and sends them to every client as they happen.
    fn log_all(&mut self, happened: Vec<LogEvent>) {
        if happened.is_empty() {
            return;
        }
        let events: Vec<LogEvent> = happened.into_iter().map(|e| self.log.push(e)).collect();
        for event in &events {
            let state = match event.what {
                What::Asked { .. } => State::NeedsYou,
                What::Finished { .. } => State::Done,
                _ => continue,
            };
            if event.notify {
                let said = match &event.what {
                    What::Asked { need } => need.clone(),
                    What::Finished { estado } => estado.clone(),
                    _ => None,
                };
                let ring = crate::phone::Ring {
                    session: event.session.clone(),
                    title: event.title.clone(),
                    project: event.project.clone(),
                    state,
                    said,
                    at_ms: event.at_ms,
                };
                crate::phone::add_ring(&mut self.rings, ring);
            }
            self.inbox.push(Notification {
                pane: event.session.clone(),
                title: event.title.clone(),
                project: event.project.clone(),
                state,
                at_ms: event.at_ms,
                read: false,
            });
        }
        for client in self.clients.values() {
            let message = DaemonMessage::Events { id: None, events: events.clone() };
            client.tx.send(Out::message(message));
        }
    }

    /// Tells every client but `except` the config the daemon now runs on.
    fn config_changed(&self, config: &serde_json::Value, except: Option<u64>) {
        for (_, other) in self.clients.iter().filter(|(id, _)| Some(**id) != except) {
            let message = DaemonMessage::ConfigChanged { config: config.clone() };
            other.tx.send(Out::message(message));
        }
    }

    /// Writes every session into `config.json`, in the window's format.
    pub fn persist(&mut self) {
        self.config.panes = self.sessions.iter().map(|e| e.record.clone()).collect();
        self.config.save();
    }
}

/// Whether a pull request changed in a way worth logging: its state, its review decision,
/// its failing checks, or its checks finishing.
fn changed(before: &PrStatus, after: &PrStatus) -> bool {
    let key = |p: &PrStatus| {
        (p.state.clone(), p.review.clone(), p.checks.failed.clone(), p.checks.running == 0)
    };
    before.number != after.number || key(before) != key(after)
}

/// What [`read_footer`] reads.
type FooterReading =
    (Option<String>, Option<String>, Option<Usage>, Option<hangar_core::speech::turn::Reply>);

/// The need and Estado lines of a transcript's last reply, the context it used, and the reply.
fn read_footer(path: &Path) -> FooterReading {
    let turns = hangar_core::chat::read(path, 2).unwrap_or_default();
    let need = hangar_core::chat::last_need(&turns).map(|n| n.label());
    let reply = hangar_core::speech::turn::transcript_reply(&turns);
    (need, hangar_core::chat::last_estado(&turns), usage::read_transcript(path), reply)
}

/// How long a Claude turn that ended waits for its reply in the transcript before it is
/// dropped, so a turn with no words does not hold the next one.
const REPLY_WAIT_MS: u64 = 30_000;

/// Where a session's turns are read from. An agent that keeps a transcript is never read from
/// its screen, not even before its transcript exists: Claude Code writes it only after the
/// first message, and until then the screen holds its welcome (folder, model, tips).
fn turn_source(entry: &Entry, agent: Option<AgentProfile>) -> Source {
    let keeps = agent.is_some_and(|a| a.transcript == TranscriptKind::Claude);
    match keeps || entry.transcript.is_some() {
        true => Source::Transcript,
        false => Source::Screen,
    }
}

/// Follows a session's state for its turns and publishes the one that ended once its text is
/// known: Claude's reply from its transcript, any other agent's screen once it is quiet.
fn publish_turn(
    entry: &mut Entry,
    source: Source,
    before: Option<State>,
    state: State,
    screen: Option<&(String, u64, bool)>,
    now: u64,
) {
    use hangar_core::speech::turn::screen_reply;
    entry.turn_watch.observe(source, before, state, now);
    let Some(ended) = entry.turn_watch.ended() else { return };
    // The voice notes Hangar adds are for the agent; the request is what he wrote.
    let asked = hangar_core::speech::conversation::strip(&entry.typed.last).to_string();
    let text = match source {
        Source::Screen => {
            let Some((visible, last_output, _)) = screen else { return };
            if !entry.turn_watch.screen_ready(now.saturating_sub(*last_output)) {
                return;
            }
            entry.turn_watch.take();
            screen_reply(visible, &asked)
        }
        Source::Transcript => {
            let reply = entry.footer.reply.clone().filter(|_| entry.footer.read_ms >= ended);
            let fresh = reply.filter(|r| entry.turn.as_ref().is_none_or(|t| t.id != r.at));
            match fresh {
                Some(reply) => {
                    entry.turn_watch.take();
                    entry.turn = Some(TurnInfo {
                        id: reply.at,
                        at_ms: ended,
                        text: reply.text,
                        asked: reply.asked,
                    });
                    return;
                }
                None if now.saturating_sub(ended) > REPLY_WAIT_MS => {
                    entry.turn_watch.take();
                    return;
                }
                None => return,
            }
        }
    };
    if !text.trim().is_empty() {
        entry.turn = Some(TurnInfo { id: ended.to_string(), at_ms: ended, text, asked });
    }
}

fn pass_notices(daemon: std::sync::Weak<Daemon>, rx: Receiver<(String, Notice)>) {
    for (session, notice) in rx {
        let Some(daemon) = daemon.upgrade() else { return };
        let mut inner = daemon.lock();
        let message = match notice {
            Notice::Title(title) => {
                if let Some(entry) = inner.entry_mut(&session) {
                    entry.title = title.clone();
                }
                DaemonMessage::Title { session: session.clone(), title }
            }
            Notice::Bell => {
                if let Some(entry) = inner.entry_mut(&session) {
                    entry.bell_ms = now_ms();
                }
                DaemonMessage::Bell { session: session.clone() }
            }
            Notice::Exited => DaemonMessage::Exited { session: session.clone() },
        };
        for client in inner.clients.values().filter(|c| c.attached.contains(&session)) {
            client.tx.send(Out::message(message.clone()));
        }
    }
}

/// The message a subscription starts with, carrying the size the grid has at that moment.
enum First {
    /// Answers the attach request with this id.
    Attached(u64),
    Redraw,
    Resized,
}

/// Sends `first` (when given) and the session's current screen to a client, then everything
/// the program writes after, with nothing lost or repeated between the two.
///
/// The size in `first` is read from the grid under its lock, which every resize also holds,
/// so it is the size of the snapshot behind it; a `Resized` queued for this client before it
/// is stale by then and harmless.
fn subscribe(
    live: &Live,
    client: u64,
    session: &str,
    tx: Arc<Outbox>,
    first: Option<First>,
    title: &str,
) {
    let sink_tx = tx.clone();
    let id = session.to_string();
    live.subscribe(
        client,
        |term| {
            tx.redrawn(session);
            let (cols, rows) = (term.columns() as u16, term.screen_lines() as u16);
            let session_id = session.to_string();
            let message = first.map(|first| match first {
                First::Attached(id) => {
                    DaemonMessage::Attached { id, session: session_id, cols, rows, asleep: false }
                }
                First::Redraw => DaemonMessage::Redraw { session: session_id, cols, rows },
                First::Resized => DaemonMessage::Resized { session: session_id, cols, rows },
            });
            if let Some(message) = message {
                tx.send(Out::message(message));
            }
            for chunk in render::attach_snapshot(term, title).chunks(OUTPUT_CHUNK) {
                tx.send_snapshot(session, chunk.to_vec());
            }
        },
        Box::new(move |bytes| sink_tx.send(Out::Output(id.clone(), bytes.to_vec()))),
    );
}

/// Types text, then the carriage return that submits it a moment later, so Claude Code reads
/// a message with line breaks as one prompt.
pub(crate) fn type_into(live: &Arc<Live>, text: String, enter: bool) {
    live.write(text.into_bytes());
    if enter {
        let live = live.clone();
        let spawned = std::thread::Builder::new().name("hangard enter".into()).spawn(move || {
            std::thread::sleep(ENTER_DELAY);
            live.write(b"\r".to_vec());
        });
        if let Err(e) = spawned {
            eprintln!("hangard: could not press Enter: {e}");
        }
    }
}

pub fn reply(id: &str, ok: bool, message: &str) {
    if let Err(e) = control::write_reply(id, ok, message) {
        eprintln!("hangard: could not answer request {id}: {e}");
    }
}

/// Records Claude Code's trust of `cwd`, a folder Hangar made, before Claude Code starts there,
/// so its trust dialog never shows. A pinned account's config is the one Claude Code reads; with
/// the wrapper still to choose, every account's is written. When a write does not land, the
/// start's follow still answers the dialog from the screen.
/// Set, the daemon leaves Claude Code's config files alone, for tests that run it.
pub const NO_TRUST_ENV: &str = "HANGAR_NO_CLAUDE_TRUST";

fn grant_trust(cwd: &Path, pin: &Pin) {
    // Tests run the daemon against a scratch profile but the real home folder.
    if std::env::var_os(NO_TRUST_ENV).is_some() {
        return;
    }
    // Claude Code keys the folder by its real path, not a junction or another spelling.
    let cwd = &std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let home = hangar_core::config::home();
    let dirs: Vec<PathBuf> = match pin {
        Pin::Account(account) => vec![account.dir().to_path_buf()],
        Pin::Ask | Pin::Folder => accounts::config_dirs().to_vec(),
    };
    for dir in dirs {
        let file = claude_trust::config_file(&dir, &home);
        match claude_trust::grant(&file, cwd) {
            Ok(Granted::Written) => {
                eprintln!("hangard: trusted {} in {}", cwd.display(), file.display())
            }
            Ok(Granted::Already | Granted::NoConfig) => {}
            Err(e) => eprintln!("hangard: could not trust {}: {e:#}", cwd.display()),
        }
    }
}

fn size_of(cols: u16, rows: u16) -> Size {
    Size { cols: cols.max(2) as usize, rows: rows.max(1) as usize, cell_w: 8, cell_h: 16 }
}

/// When the conversation last moved, from its transcript's modification time.
fn last_message_ms(entry: &mut Entry) -> Option<u64> {
    if entry.transcript.is_none() {
        let session = entry.record.claude_session.as_deref()?;
        entry.transcript = hangar_core::chat::transcript(session, &entry.record.cwd);
    }
    let modified = std::fs::metadata(entry.transcript.as_ref()?).ok()?.modified().ok()?;
    modified.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
}

/// The row the cursor is on, counted from the oldest line kept.
fn cursor_row<T>(term: &Term<T>) -> i64 {
    term.grid().history_size() as i64 + term.grid().cursor.point.line.0 as i64
}

/// Every row of the screen the cursor is on.
pub fn visible_text<T>(term: &Term<T>) -> String {
    let (row, rows) = (cursor_row(term), term.screen_lines() as i64);
    text_between(term, (row - rows).max(0), row + rows, true)
}

/// The line the cursor is on, where a shell or a prompt waits for an answer.
pub fn cursor_line<T>(term: &Term<T>) -> String {
    let row = cursor_row(term);
    text_between(term, row, row + 1, false).trim_end_matches('\n').to_string()
}

/// The last `rows` lines up to the cursor, the scrollback included.
pub fn screen_text<T>(term: &Term<T>, rows: i64) -> String {
    let row = cursor_row(term);
    text_between(term, (row - rows.max(1)).max(0), row + 1, true)
}

/// A session [`Daemon::open_prompted`] added.
pub struct Opened {
    pub pane: String,
    /// The first message to type once Claude Code is ready.
    pub typed: Option<String>,
    /// Why the first message was not sent, when the agent could not take it safely.
    pub undelivered: Option<String>,
}

impl Opened {
    /// The reply to `hangar new`: the session, or an error saying the message was not sent.
    pub fn answer(self) -> Result<String, String> {
        match self.undelivered {
            None => Ok(self.pane),
            Some(why) => Err(format!(
                "abrí la sesión {}, pero no le mandé el primer mensaje: {why}",
                self.pane
            )),
        }
    }
}

/// Where a new session's first message goes.
#[derive(Debug, PartialEq, Eq)]
pub enum FirstMessage {
    /// Claude Code: typed once its input box shows.
    Typed,
    /// Another agent that takes one at launch: this command starts it with the message.
    OnCommandLine(String),
    /// Another agent that cannot take it safely, and why: it starts plainly and the message is
    /// not sent, because Hangar cannot read its screen to know when typing is safe.
    Undelivered(String),
}

pub fn first_message(profile: &AgentProfile, prompt: &str, shell: CommandShell) -> FirstMessage {
    if profile.screen == ScreenDialect::Claude {
        return FirstMessage::Typed;
    }
    match profile.prompt_command(prompt, shell) {
        Ok(command) => FirstMessage::OnCommandLine(command),
        Err(why) => FirstMessage::Undelivered(format!("{why}; {}", not_typed(&profile.name))),
    }
}

/// The shell sessions start in on this machine, for quoting a first message.
fn command_shell() -> CommandShell {
    match hangar_core::platform::shell() {
        hangar_core::platform::Shell::Bash(_) => CommandShell::Bash,
        hangar_core::platform::Shell::PowerShell(_) => CommandShell::PowerShell,
    }
}

/// Why a message for an agent Hangar cannot read was not typed.
fn not_typed(name: &str) -> String {
    format!("no sé leer la pantalla de {name}, así que no le escribo nada")
}

/// What a new session's shell runs first, and the conversation id it gives Claude Code. The
/// id is stored at once, so a client follows the transcript from its first line instead of
/// waiting for the session-id hook at the first prompt.
#[cfg(test)]
fn first_command(configured: &str, run: Option<&str>) -> (String, Option<String>) {
    first_command_in(hangar_core::agent::Registry::builtin(), configured, run)
}

/// A new session's first command and the conversation id it gives the agent, from the
/// agents of `registry`, the config's.
fn first_command_in(
    registry: &Registry,
    configured: &str,
    run: Option<&str>,
) -> (String, Option<String>) {
    match rules::new_conversation_in(registry, configured, run) {
        Some((command, id)) => (command, Some(id)),
        None => (rules::start_command_in(registry, configured, run, None, false), None),
    }
}

/// A folder's sessions, for closing a worktree.
pub fn sessions_in(inner: &Inner, folder: &Path) -> Vec<String> {
    inner.sessions.iter().filter(|e| e.record.cwd == folder).map(|e| e.record.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, cwd: &Path, claude: Option<&str>) -> PaneRecord {
        PaneRecord {
            id: id.into(),
            cwd: cwd.to_path_buf(),
            name: None,
            paused: false,
            unread: false,
            claude_session: claude.map(String::from),
            chatting: false,
            links: Default::default(),
            run: None,
        }
    }

    #[test]
    fn a_conversation_reported_after_restore_is_the_one_that_resumes() {
        let folder = std::env::temp_dir();
        let restored = Entry::new(record("a", &folder, None), "claude --continue || claude".into());
        assert_eq!(restored.wake_command("claude"), "claude --continue || claude");
        let mut reported = restored;
        reported.record.claude_session = Some("c0ffee".into());
        assert_eq!(
            reported.wake_command("claude"),
            "claude --resume c0ffee || claude --session-id c0ffee || claude",
            "an id whose conversation never started starts it, not the folder's latest"
        );
    }

    #[test]
    fn a_session_opened_with_an_id_starts_it_once_then_resumes_it() {
        let folder = std::env::temp_dir();
        let (command, claude) = first_command("claude", None);
        let id = claude.clone().unwrap();
        let mut opened =
            Entry { fresh: true, ..Entry::new(record("a", &folder, claude.as_deref()), command) };
        assert_eq!(opened.wake_command("claude"), format!("claude --session-id {id} || claude"));
        opened.fresh = false;
        assert!(opened.wake_command("claude").starts_with(&format!("claude --resume {id} ")));
    }

    #[test]
    fn a_new_claude_session_knows_its_conversation_id_before_it_starts() {
        let (command, claude) = first_command("claude", None);
        let id = claude.expect("Claude Code gets an id at once");
        assert_eq!(command, format!("claude --session-id {id} || claude"));
        let (command, claude) = first_command("claude", Some("codex"));
        assert_eq!((command.as_str(), claude), ("codex", None));
        let (command, claude) = first_command("claude", Some(rules::SHELL));
        assert_eq!((command.as_str(), claude), ("", None));
    }

    #[test]
    fn a_first_message_is_typed_only_into_claude_code() {
        let agents = Registry::builtin();
        let shell = hangar_core::agent::CommandShell::Bash;
        let claude = agents.configured("claude");
        assert_eq!(first_message(&claude, "hi", shell), FirstMessage::Typed);
        let codex = agents.get("codex").unwrap();
        assert_eq!(
            first_message(codex, "hi", shell),
            FirstMessage::OnCommandLine("codex 'hi'".into())
        );
        let aider = agents.get("aider").unwrap();
        let FirstMessage::Undelivered(why) = first_message(aider, "hi", shell) else {
            panic!("Aider takes no first message")
        };
        assert!(why.contains("no recibe"), "{why}");
        // A message that would reach Codex as a flag is not sent, and `hangar new` says why.
        let flag = "--dangerously-bypass-approvals-and-sandbox";
        let FirstMessage::Undelivered(why) = first_message(codex, flag, shell) else {
            panic!("a flag must never reach the command line")
        };
        let opened = Opened { pane: "p1".into(), typed: None, undelivered: Some(why) };
        let reply = opened.answer().unwrap_err();
        assert!(reply.contains("p1") && reply.contains("opción"), "{reply}");
        assert!(!reply.contains("  "), "{reply}");
    }

    #[test]
    fn screen_requests_go_to_the_window_used_last_and_the_newest_before_any_use() {
        assert_eq!(current_window([(1, 0), (2, 0)].into_iter()), Some(2));
        assert_eq!(current_window([(1, 5), (2, 3)].into_iter()), Some(1));
        assert_eq!(current_window([(1, 5), (2, 6)].into_iter()), Some(2));
        assert_eq!(current_window(std::iter::empty()), None);
    }

    #[test]
    fn saved_sessions_come_back_asleep_with_the_window_s_commands() {
        let root = std::env::temp_dir().join(format!("hangard-restore-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let text = serde_json::json!({
            "repos": [], "workspaces_dir": "/w", "command": "claude",
            "panes": [
                record("one", &a, Some("abc")),
                record("two", &a, None),
                record("three", &b, None),
                record("gone", &root.join("missing"), None),
            ]
        });
        let config: Config = serde_json::from_value(text).unwrap();
        let restored = restore(&config);
        let got: Vec<(&str, &str, bool)> = restored
            .iter()
            .map(|e| (e.record.id.as_str(), e.command.as_str(), e.live.is_none()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("one", rules::restore_command("claude", Some("abc"), true).as_str(), true),
                ("two", rules::restore_command("claude", None, false).as_str(), true),
                ("three", rules::restore_command("claude", None, true).as_str(), true),
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn another_agents_turn_is_its_quiet_screen_after_the_last_line_typed() {
        let mut entry = Entry::new(record("a", &std::env::temp_dir(), None), "codex".into());
        entry.typed.feed(b"arregla el build\r");
        let quiet = hangar_core::control::QUIET_READY_MS;
        let screen = ("> arregla el build\nListo, el build pasa.\n>".to_string(), 1_000, false);
        publish_turn(
            &mut entry,
            Source::Screen,
            Some(State::Done),
            State::Working,
            Some(&screen),
            1_000,
        );
        publish_turn(
            &mut entry,
            Source::Screen,
            Some(State::Working),
            State::Done,
            Some(&screen),
            1_100,
        );
        assert!(entry.turn.is_none(), "the screen has not been quiet long enough");
        publish_turn(
            &mut entry,
            Source::Screen,
            Some(State::Done),
            State::Done,
            Some(&screen),
            1_000 + quiet,
        );
        let turn = entry.turn.clone().unwrap();
        assert_eq!(
            (turn.text.as_str(), turn.asked.as_str()),
            ("Listo, el build pasa.", "arregla el build")
        );
        assert_eq!(turn.id, "1100");
        publish_turn(
            &mut entry,
            Source::Screen,
            Some(State::Done),
            State::Done,
            Some(&screen),
            9_000 + quiet,
        );
        assert_eq!(entry.turn.unwrap().id, "1100", "one turn, published once");
    }

    #[test]
    fn a_screen_turn_asked_with_the_voice_note_reports_only_his_words() {
        let mut entry = Entry::new(record("a", &std::env::temp_dir(), None), "codex".into());
        let sent = hangar_core::speech::script::message("¿para qué el ticket?");
        entry.typed.feed(format!("{sent}\r").as_bytes());
        let quiet = hangar_core::control::QUIET_READY_MS;
        let screen = (format!("> {sent}\nPara cerrar el hueco.\n>"), 1_000, false);
        publish_turn(
            &mut entry,
            Source::Screen,
            Some(State::Done),
            State::Working,
            Some(&screen),
            1_000,
        );
        publish_turn(
            &mut entry,
            Source::Screen,
            Some(State::Working),
            State::Done,
            Some(&screen),
            1_100,
        );
        publish_turn(
            &mut entry,
            Source::Screen,
            Some(State::Done),
            State::Done,
            Some(&screen),
            1_000 + quiet,
        );
        let turn = entry.turn.unwrap();
        assert_eq!(
            (turn.text.as_str(), turn.asked.as_str()),
            ("Para cerrar el hueco.", "¿para qué el ticket?")
        );
    }

    #[test]
    fn a_claude_turn_waits_for_its_reply_in_the_transcript() {
        let mut entry = Entry::new(record("a", &std::env::temp_dir(), Some("c")), "claude".into());
        entry.transcript = Some(std::env::temp_dir().join("t.jsonl"));
        let reply = |at: &str| hangar_core::speech::turn::Reply {
            at: at.into(),
            text: "Hecho.".into(),
            asked: "¿Y?".into(),
        };
        entry.footer.reply = Some(reply("old"));
        entry.footer.read_ms = 500;
        publish_turn(
            &mut entry,
            Source::Transcript,
            Some(State::Working),
            State::Done,
            None,
            1_000,
        );
        assert!(entry.turn.is_none(), "the transcript was read before the turn ended");
        entry.footer.reply = Some(reply("new"));
        entry.footer.read_ms = 1_200;
        publish_turn(&mut entry, Source::Transcript, Some(State::Done), State::Done, None, 1_300);
        let turn = entry.turn.clone().unwrap();
        assert_eq!((turn.id.as_str(), turn.at_ms, turn.text.as_str()), ("new", 1_000, "Hecho."));
        publish_turn(
            &mut entry,
            Source::Transcript,
            Some(State::Working),
            State::NeedsYou,
            None,
            2_000,
        );
        assert!(entry.turn_watch.ended().is_none(), "a permission mid-turn ends nothing");
    }

    #[test]
    fn a_claude_session_starting_says_nothing_from_its_welcome_screen() {
        // Claude Code writes its transcript only after the first message, so a new session
        // has none while its welcome screen (folder, model, tips) settles.
        let mut entry = Entry::new(record("a", &std::env::temp_dir(), None), "claude".into());
        let claude = Registry::builtin().for_run("claude", None);
        let source = turn_source(&entry, claude);
        assert_eq!(source, Source::Transcript);
        let other = Registry::builtin().for_run("claude", Some("codex"));
        assert_eq!(turn_source(&entry, other), Source::Screen, "other agents keep their screen");
        let quiet = hangar_core::control::QUIET_READY_MS;
        let screen = ("Welcome to Claude Code\ncwd: C:\\code\\app\n>".to_string(), 1_000, false);
        publish_turn(&mut entry, source, Some(State::Done), State::Working, Some(&screen), 1_000);
        publish_turn(&mut entry, source, Some(State::Working), State::Done, Some(&screen), 1_100);
        publish_turn(
            &mut entry,
            source,
            Some(State::Done),
            State::Done,
            Some(&screen),
            1_000 + quiet,
        );
        assert!(entry.turn.is_none(), "only its replies are spoken");
    }
}
