//! Connects a window to `hangard`, the daemon that owns every Hangar terminal.
//!
//! A [`Client`] keeps one connection to the daemon on background threads: it says hello,
//! reconnects with a growing delay when the daemon goes away, and attaches again to every
//! session it was showing. Each attached session is a [`Screen`]: an `alacritty_terminal`
//! grid fed with the bytes the program wrote, which the window draws and reads.
//!
//! Nothing here knows about a toolkit. The window receives [`Event`]s on a channel and drains
//! it when the `wake` callback given to [`Client::start`] says something arrived; a GTK window
//! drains it on its main loop, the GPU client on its own.
//!
//! The daemon's event log and the round trip of its pings are kept here rather than sent as
//! [`Event`]s: [`Client::log_after`] reads the events as they arrive (the `wake` callback is
//! called for each batch), and [`Client::latency`] and [`Client::since_pong`] say whether the
//! daemon still answers.
//!
//! Questions about files, reviews and code ([`Client::code`]) are not [`Event`]s either: each
//! returns a channel that receives its one answer, so the caller waits for it where it
//! asked, on a worker thread, without the window's event loop knowing about it.

use alacritty_terminal::grid::{Dimensions, Scroll};
use hangar_core::config::Config;
use hangar_core::control::{Request, Snapshot};
pub use hangar_proto::code;
use hangar_proto::{
    ClientMessage, CodeAnswer, CodeRequest, DaemonMessage, EVENTS_KEPT, Endpoint, Frame, PROTOCOL,
    read_frame, write_frame,
};
pub use hangar_proto::{
    LinkRecord, LogEvent, PhoneAction, PhoneSettings, PhoneState, PrStatus, QuietRecord, Route,
    RunsReport, SessionDetail, SessionRecord, Usage, What,
};
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{GenericFilePath, GenericNamespaced, Stream};
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

pub use hangar_core::terminal::session::{Notice, Notify, Remote, Session, Size};

/// The first wait before connecting again, doubled after every failure.
const FIRST_RETRY: Duration = Duration::from_millis(100);

/// The longest wait between two attempts, so a restarted daemon is found within this.
const LAST_RETRY: Duration = Duration::from_secs(2);

/// How often a connected client pings the daemon.
pub const PING_EVERY: Duration = Duration::from_secs(1);

/// What clears a terminal and its history before an attach snapshot is drawn into it.
const RESET: &[u8] = b"\x1bc\x1b[3J";

/// The size a screen starts at before the window has measured it.
const FIRST_SIZE: (u16, u16) = (80, 24);

/// How long a screen's size must stay put before the daemon hears it. Dragging an edge changes
/// the size every frame, and each size the daemon hears resizes the program's terminal, which
/// then redraws everything; a burst of those can overflow the client's queue.
const RESIZE_SETTLE: Duration = Duration::from_millis(100);

/// How long a screen that was scrolled up when it reset keeps its place while the snapshot
/// and the output after it arrive, unless the user scrolls first.
const KEEP_PLACE: Duration = Duration::from_secs(2);

/// What a new session runs; see [`Client::new_session_with`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    /// The agent command in `config.json`, what every other way of opening runs.
    Configured,
    /// One of the agents Hangar knows: `claude`, `codex`, `gemini` or `opencode`.
    Agent(String),
    /// An empty terminal: a shell and nothing in it.
    Shell,
}

impl Run {
    fn wire(self) -> Option<String> {
        match self {
            Run::Configured => None,
            Run::Agent(name) => Some(name),
            Run::Shell => Some(hangar_core::pane::SHELL.into()),
        }
    }
}

/// What the window hears about. Terminal output is not here: it goes into the [`Screen`]s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The hello was accepted, after the first connection or a reconnection.
    Connected {
        daemon: String,
    },
    /// The connection ended or could not be made; the client keeps trying.
    Disconnected {
        reason: String,
    },
    /// The daemon refused the hello, for instance for speaking another protocol.
    Refused {
        reason: String,
    },
    /// Every session. `id` is the [`Client::list`] it answers, `None` for an update.
    /// `records` holds each session's saved record: its Claude Code conversation, unread
    /// mark, conversation flag and links. `details` holds, in the same order, each one's
    /// Estado and need lines, pull request, context and local servers, and until when it is
    /// put off; `quiet` is "No molestar" while it is on.
    Sessions {
        id: Option<u64>,
        snapshot: Snapshot,
        records: Vec<SessionRecord>,
        details: Vec<SessionDetail>,
        quiet: Option<QuietRecord>,
    },
    /// The answer to the request with this `id`. For [`Client::new_session`] the message is
    /// the new session's id.
    Done {
        id: u64,
        ok: bool,
        message: String,
    },
    /// The screen was reset and the daemon's snapshot of the session follows.
    Attached {
        session: String,
        asleep: bool,
    },
    Exited {
        session: String,
    },
    Title {
        session: String,
        title: String,
    },
    Bell {
        session: String,
    },
    /// The program in `session` wrote `text` to the clipboard with OSC 52, as Claude Code's
    /// `/copy` does. Every attached client hears it; only the window that has the keyboard on
    /// that session should copy. Clipboard reads (OSC 52 `?`) are refused and raise nothing.
    Copy {
        session: String,
        text: String,
    },
    /// The daemon's terminal for the session changed size, because another client typed into
    /// it or the attach found it at another size. The screen was already resized to match and
    /// redrawn; a window that lays out by the terminal's size reads it again.
    Resized {
        session: String,
        cols: u16,
        rows: u16,
    },
    /// The client fell behind on the session's output: the screen was reset and a fresh
    /// snapshot follows, exactly as after [`Event::Attached`].
    Redraw {
        session: String,
    },
    /// A `hangar` CLI request for the window (`show`, `next`, `open`, `filter`, `view`), to
    /// carry out and answer with [`Client::answer`].
    Ui(Request),
    /// `hangar shot` asks the window to photograph itself into this file.
    Shot(PathBuf),
    /// Another client saved settings; this is the whole config as the daemon now has it, for
    /// a running window to take without a restart.
    ConfigChanged(serde_json::Value),
    /// Why `config.json` is not the config in use, or `None` once it is again; see
    /// [`DaemonMessage::ConfigProblem`].
    ConfigProblem(Option<String>),
    /// The heavy commands agents run and the machine's memory: the answer to
    /// [`Client::runs`] with its `id`, or `None` for a change while following them.
    Runs {
        id: Option<u64>,
        report: RunsReport,
    },
}

/// How the client introduces itself.
#[derive(Clone, Debug)]
pub struct Options {
    /// The program's name, for the daemon's log.
    pub client: String,
    /// Whether this client is a window, which receives [`Event::Ui`] and [`Event::Shot`].
    pub window: bool,
}

/// The daemon's endpoint for the roots this process uses: the profile named by
/// `HANGAR_PROFILE` (absolute, as `hangard --profile` was given it), or the real ones.
pub fn endpoint() -> Endpoint {
    let state = hangar_core::config::state_dir();
    let real = hangar_core::config::active_profile().is_none();
    Endpoint::for_state(state, real, &user())
}

fn user() -> String {
    hangar_proto::env_user()
}

/// Connects to the daemon on `endpoint`, or on its old pipe name when a daemon from before an
/// update still runs there. A daemon run by another user is refused before anything is sent,
/// since on Windows anyone could have created the pipe first.
pub fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
    let stream = match connect_to(endpoint) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => match endpoint.legacy(&user()) {
            Some(old) => connect_to(&old)?,
            None => return Err(e),
        },
        other => other?,
    };
    hangar_proto::check_daemon_owner(stream.peer_creds().ok().and_then(|creds| creds.pid()))?;
    Ok(stream)
}

fn connect_to(endpoint: &Endpoint) -> io::Result<Stream> {
    endpoint.check()?;
    let name = match endpoint {
        Endpoint::Socket(path) => path.as_os_str().to_fs_name::<GenericFilePath>()?,
        Endpoint::Pipe(pipe) => pipe.as_str().to_ns_name::<GenericNamespaced>()?,
    };
    Stream::connect(name)
}

/// Asks the daemon on `endpoint` for the phone server's settings and token, on a connection
/// of its own that it closes after. An error when no daemon answers there.
pub fn phone(endpoint: &Endpoint) -> io::Result<PhoneSettings> {
    let stream = connect(endpoint)?;
    let mut io = &stream;
    let hello =
        ClientMessage::Hello { protocol: PROTOCOL, client: "hangar phone".into(), window: false };
    write_frame(&mut io, &Frame::Message(hello))?;
    write_frame(&mut io, &Frame::Message(ClientMessage::Phone { id: 1 }))?;
    let found = loop {
        match read_frame::<_, DaemonMessage>(&mut io)? {
            Some(Frame::Message(DaemonMessage::Phone { id: 1, settings })) => break settings,
            Some(Frame::Message(
                DaemonMessage::Refused { reason } | DaemonMessage::Bye { reason },
            )) => return Err(io::Error::other(reason)),
            Some(_) => {}
            None => return Err(io::Error::other("el daemon cerró la conexión sin contestar")),
        }
    };
    let _ = write_frame(&mut io, &Frame::Message(ClientMessage::Goodbye));
    Ok(found)
}

/// Sends one [`PhoneAction`] to the daemon on `endpoint`, on a connection of its own that it
/// closes after, and returns the state after it and why the action failed, if it did. An
/// error when no daemon answers, or when it is too old to know the request.
pub fn phone_control(
    endpoint: &Endpoint,
    action: PhoneAction,
) -> io::Result<(PhoneState, Option<String>)> {
    let stream = connect(endpoint)?;
    let mut io = &stream;
    let hello =
        ClientMessage::Hello { protocol: PROTOCOL, client: "hangar phone".into(), window: false };
    write_frame(&mut io, &Frame::Message(hello))?;
    write_frame(&mut io, &Frame::Message(ClientMessage::PhoneControl { id: 1, action }))?;
    // The daemon answers from a thread of its own, since Tailscale can take seconds, so a
    // ping cannot tell an older daemon apart; the CLI and the daemon ship together.
    let found = loop {
        match read_frame::<_, DaemonMessage>(&mut io)? {
            Some(Frame::Message(DaemonMessage::PhoneState { id: 1, state, error })) => {
                break (state, error);
            }
            Some(Frame::Message(
                DaemonMessage::Refused { reason } | DaemonMessage::Bye { reason },
            )) => return Err(io::Error::other(reason)),
            Some(_) => {}
            None => return Err(io::Error::other("el daemon cerró la conexión sin contestar")),
        }
    };
    let _ = write_frame(&mut io, &Frame::Message(ClientMessage::Goodbye));
    Ok(found)
}

/// Saves settings through the daemon on `endpoint`, which owns `config.json`, on a
/// connection of its own: `config` is the whole changed config and `base` the one it was
/// changed from, as [`ClientMessage::SaveConfig`] takes them. The outer error means no daemon
/// answered there, so the caller may write the file itself; the inner one is the daemon's
/// refusal.
pub fn save_settings(
    endpoint: &Endpoint,
    base: &serde_json::Value,
    config: &serde_json::Value,
) -> io::Result<Result<(), String>> {
    let stream = connect(endpoint)?;
    let mut io = &stream;
    let hello =
        ClientMessage::Hello { protocol: PROTOCOL, client: "hangar config".into(), window: false };
    write_frame(&mut io, &Frame::Message(hello))?;
    let save = ClientMessage::SaveConfig { id: 1, base: base.clone(), config: config.clone() };
    write_frame(&mut io, &Frame::Message(save))?;
    let answer = loop {
        match read_frame::<_, DaemonMessage>(&mut io)? {
            Some(Frame::Message(DaemonMessage::Done { id: 1, ok, message })) => {
                break if ok { Ok(()) } else { Err(message) };
            }
            Some(Frame::Message(
                DaemonMessage::Refused { reason } | DaemonMessage::Bye { reason },
            )) => return Err(io::Error::other(reason)),
            Some(_) => {}
            None => return Err(io::Error::other("el daemon cerró la conexión sin contestar")),
        }
    };
    let _ = write_frame(&mut io, &Frame::Message(ClientMessage::Goodbye));
    Ok(answer)
}

/// Asks the daemon on `endpoint` for the heavy commands agents run, on a connection of its
/// own that it closes after. An error when no daemon answers there, or when it is too old to
/// know the question and `within` passes.
pub fn runs(endpoint: &Endpoint, within: Duration) -> io::Result<RunsReport> {
    let stream = connect(endpoint)?;
    let mut io = &stream;
    let hello =
        ClientMessage::Hello { protocol: PROTOCOL, client: "hangar runs".into(), window: false };
    write_frame(&mut io, &Frame::Message(hello))?;
    write_frame(&mut io, &Frame::Message(ClientMessage::Runs { id: 1, follow: false }))?;
    // An older daemon ignores the question: a ping after it shows the answer never comes.
    write_frame(&mut io, &Frame::Message(ClientMessage::Ping { id: 2 }))?;
    let started = Instant::now();
    let found = loop {
        if started.elapsed() > within {
            return Err(io::Error::other("el daemon no contestó a tiempo"));
        }
        match read_frame::<_, DaemonMessage>(&mut io)? {
            Some(Frame::Message(DaemonMessage::Runs { id: Some(1), report })) => break report,
            Some(Frame::Message(DaemonMessage::Pong { id: 2 })) => {
                return Err(io::Error::other("este hangard es anterior a las corridas"));
            }
            Some(Frame::Message(
                DaemonMessage::Refused { reason } | DaemonMessage::Bye { reason },
            )) => return Err(io::Error::other(reason)),
            Some(_) => {}
            None => return Err(io::Error::other("el daemon cerró la conexión sin contestar")),
        }
    };
    let _ = write_frame(&mut io, &Frame::Message(ClientMessage::Goodbye));
    Ok(found)
}

/// Output answering a key, which a window draws without waiting out the pace it keeps for
/// streaming output.
#[derive(Default)]
pub struct Echoes {
    came: Mutex<bool>,
    woken: Condvar,
}

impl Echoes {
    /// Output came back for a screen that was typed into.
    pub fn arrived(&self) {
        *lock(&self.came) = true;
        self.woken.notify_all();
    }

    /// Waits `pause`, or until an echo arrives; true when one did, which it then forgets.
    pub fn pause(&self, pause: Duration) -> bool {
        let until = Instant::now() + pause;
        let mut came = lock(&self.came);
        while !*came {
            let Some(left) = until.checked_duration_since(Instant::now()) else { break };
            came = self.woken.wait_timeout(came, left).map_or_else(|e| e.into_inner().0, |w| w.0);
        }
        std::mem::take(&mut *came)
    }
}

/// One attached session as the window sees it: its grid, title, bell and exit.
pub struct Screen {
    id: String,
    session: Arc<Session>,
    state: Arc<Mutex<ScreenState>>,
    /// The size the window draws the session at, which is what it attaches with.
    wanted: Arc<Mutex<(u16, u16)>>,
    /// The size the screen is being resized to because the daemon said so, which must not be
    /// sent back to the daemon as this window's own size.
    echo: Arc<Mutex<Option<(u16, u16)>>>,
    /// Where the user was reading when a reset cleared the history, kept until the snapshot
    /// has rebuilt it.
    place: Arc<Mutex<Option<Place>>>,
    /// When the oldest key typed into it since its last output was sent, for the timings.
    typed: hangar_core::latency::Mark,
    /// A key was typed into it and no output came back since.
    awaiting: AtomicBool,
}

/// A line the user was reading, counted from the oldest line kept, which a snapshot writes
/// first and so stays put while the rest of it arrives.
struct Place {
    from_top: usize,
    until: Instant,
    /// Whether the view reached the line, after which any other place means the user scrolled.
    reached: bool,
}

#[derive(Default)]
struct ScreenState {
    title: String,
    bells: u64,
    exited: bool,
    asleep: bool,
    last_change_ms: u64,
    /// Set while the screen redraws for a resize, which is not output from the program.
    quiet: bool,
}

impl Screen {
    /// `copied` hears every clipboard write the program makes, for [`Event::Copy`].
    fn new(
        id: &str,
        size: (u16, u16),
        notify: Option<Notify>,
        copied: Box<dyn Fn(String) + Send + Sync>,
    ) -> Screen {
        let state = Arc::new(Mutex::new(ScreenState::default()));
        let seen = state.clone();
        let tracked: Notify = Box::new(move |notice| {
            {
                let mut state = lock(&seen);
                match &notice {
                    Notice::Redraw if state.quiet => {}
                    Notice::Redraw => state.last_change_ms = hangar_core::ids::now_ms(),
                    Notice::Title(title) => state.title = title.clone(),
                    Notice::Bell => state.bells += 1,
                    Notice::Exited => state.exited = true,
                    Notice::Copy(_) => {}
                }
            }
            if let Notice::Copy(text) = &notice {
                copied(text.clone());
            }
            if let Some(notify) = &notify {
                notify(notice);
            }
        });
        let (cols, rows) = (size.0.max(2), size.1.max(1));
        let size = Size { cols: cols.into(), rows: rows.into(), cell_w: 9, cell_h: 18 };
        Screen {
            id: id.to_string(),
            session: Arc::new(Session::new(size, tracked)),
            state,
            wanted: Arc::new(Mutex::new((cols, rows))),
            echo: Arc::new(Mutex::new(None)),
            place: Arc::new(Mutex::new(None)),
            typed: hangar_core::latency::Mark::new(),
            awaiting: AtomicBool::new(false),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// The terminal itself: its `term` is the grid to draw, and typing into it or resizing
    /// it reaches the daemon.
    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }

    pub fn title(&self) -> String {
        lock(&self.state).title.clone()
    }

    /// How many times the program rang the bell since the screen was attached.
    pub fn bells(&self) -> u64 {
        lock(&self.state).bells
    }

    pub fn exited(&self) -> bool {
        lock(&self.state).exited
    }

    /// Whether the daemon said no program runs yet, on the last attach.
    pub fn asleep(&self) -> bool {
        lock(&self.state).asleep
    }

    /// When output last arrived, in milliseconds since the epoch, 0 before any.
    pub fn last_change_ms(&self) -> u64 {
        lock(&self.state).last_change_ms
    }

    /// The cursor's row, counted from the oldest line kept.
    pub fn cursor_row(&self) -> i64 {
        let term = self.session.term.lock();
        term.grid().history_size() as i64 + term.grid().cursor.point.line.0 as i64
    }

    pub fn screen_rows(&self) -> i64 {
        self.session.size().rows as i64
    }

    /// The text of rows `first` to `last`; see `hangar_core::terminal::session::text_between`.
    pub fn text_between(&self, first: i64, last: i64, last_whole: bool) -> String {
        hangar_core::terminal::session::text_between(
            &self.session.term.lock(),
            first,
            last,
            last_whole,
        )
    }

    /// Every row from the oldest kept to the bottom of the screen.
    pub fn text(&self) -> String {
        let rows = self.cursor_row().max(0) + self.screen_rows();
        self.text_between(0, rows, true)
    }

    fn reset(&self, asleep: bool) {
        {
            let mut state = lock(&self.state);
            state.asleep = asleep;
            state.exited = false;
        }
        // Held output would otherwise swallow the reset and the snapshot after it.
        self.session.end_sync();
        let place = {
            let term = self.session.term.lock();
            let (history, offset) = (term.grid().history_size(), term.grid().display_offset());
            (offset > 0).then(|| Place {
                from_top: history - offset,
                until: Instant::now() + KEEP_PLACE,
                reached: false,
            })
        };
        *lock(&self.place) = place;
        self.session.feed(RESET);
    }

    /// Draws the program's output, keeping the line the user was reading before a reset in
    /// view while the snapshot rebuilds the history under it. True when it is the first
    /// output since a key was typed, which is most likely that key's echo.
    fn output(&self, bytes: &[u8]) -> bool {
        self.draw(bytes);
        self.awaiting.swap(false, Ordering::AcqRel)
    }

    fn draw(&self, bytes: &[u8]) {
        if let Some(took) = self.typed.take() {
            hangar_core::latency::log("hangar-client", "key sent -> first output back", took);
            hangar_core::latency::ECHOED.set();
        }
        let mut place = lock(&self.place);
        if let Some(kept) = place.as_ref() {
            let term = self.session.term.lock();
            let now = term.grid().history_size() - term.grid().display_offset();
            if Instant::now() > kept.until || (kept.reached && now != kept.from_top) {
                *place = None;
            }
        }
        self.session.feed(bytes);
        if let Some(kept) = place.as_mut() {
            let mut term = self.session.term.lock();
            let history = term.grid().history_size();
            let wanted = history.saturating_sub(kept.from_top);
            let offset = term.grid().display_offset();
            if wanted != offset {
                term.scroll_display(Scroll::Delta(wanted as i32 - offset as i32));
            }
            kept.reached = history >= kept.from_top;
        }
    }

    /// Gives the emulator the daemon's size, so the bytes that follow land on the grid they
    /// were written for, without telling the daemon this window wants that size.
    fn adopt(&self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        let size = self.session.size();
        if (size.cols, size.rows) != (cols.into(), rows.into()) {
            // The held output was written for the old size.
            self.session.end_sync();
            *lock(&self.echo) = Some((cols, rows));
            self.session.resize(Size { cols: cols.into(), rows: rows.into(), ..size });
            lock(&self.echo).take();
        }
        lock(&self.state).quiet = true;
        self.session.notice(Notice::Redraw);
        lock(&self.state).quiet = false;
    }
}

/// A screen's new size in columns and rows, or `None` to forget the one still settling.
type SizeChange = (String, Option<(u16, u16)>);

/// A connection to the daemon, shared by every clone.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    endpoint: Endpoint,
    options: Options,
    queue: Mutex<Sender<Frame<ClientMessage>>>,
    /// Sizes the window drew a screen at, sent once they settle (see [`RESIZE_SETTLE`]);
    /// `None` forgets a screen's size, for a screen that detached.
    sizes: Mutex<Sender<SizeChange>>,
    stream: Mutex<Option<Arc<Stream>>>,
    screens: Mutex<HashMap<String, Arc<Screen>>>,
    events: Mutex<Sender<Event>>,
    wake: Box<dyn Fn() + Send + Sync>,
    next_id: AtomicU64,
    stopped: AtomicBool,
    settings: Mutex<Settings>,
    /// The daemon's event log as far as this client heard it, oldest first.
    log: Mutex<Vec<LogEvent>>,
    echoes: Arc<Echoes>,
    pings: Mutex<Pings>,
    /// [`Client::code`] requests waiting for their answer, by id.
    asked: Mutex<HashMap<u64, Sender<CodeReply>>>,
    /// [`Client::browsers`] requests waiting for their answer, by id.
    browsing: Mutex<HashMap<u64, Sender<BrowsersReply>>>,
    /// [`Client::phone_control`] requests waiting for their answer, by id.
    phoning: Mutex<HashMap<u64, Sender<PhoneReply>>>,
}

/// The answer to one phone request: the state after it, and why the action failed if it did.
pub type PhoneReply = Result<(PhoneState, Option<String>), String>;

/// The answer to one [`Client::browsers`] request: the session's browsers, or why there is no
/// list.
pub type BrowsersReply = Result<Vec<hangar_proto::BrowserInfo>, String>;

/// The answer to one [`Client::code`] request: the daemon's answer, or why there is none.
pub type CodeReply = Result<CodeAnswer, String>;

#[derive(Default)]
struct Pings {
    /// Pings on their way, by id, with when each left.
    sent: HashMap<u64, Instant>,
    latency: Option<Duration>,
    /// When the last pong, or the welcome, arrived.
    heard: Option<Instant>,
}

/// What the client knows of the window's config, to save only what the window changed.
#[derive(Default)]
struct Settings {
    /// What the daemon last accepted from this window, or what the window loaded.
    base: Option<serde_json::Value>,
    /// The window's latest copy.
    wanted: Option<serde_json::Value>,
    /// Saves on their way, by request id, with the copy each one carries.
    sending: HashMap<u64, serde_json::Value>,
    /// `terminal.allow_clipboard_write` of the config the window loaded; none before it loads,
    /// when a screen keeps what `config.json` said when the process started.
    clipboard_write: Option<bool>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A thread that panicked holding the lock left plain data behind; it is still usable.
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Inner {
    fn emit(&self, event: Event) {
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        if lock(&self.events).send(event).is_ok() {
            (self.wake)();
        }
    }

    fn queue(&self, frame: Frame<ClientMessage>) {
        let _ = lock(&self.queue).send(frame);
    }

    /// Hands a [`Client::code`] request its answer; false when `id` is no such request.
    fn answer_code(&self, id: u64, reply: CodeReply) -> bool {
        match lock(&self.asked).remove(&id) {
            Some(tx) => {
                let _ = tx.send(reply);
                true
            }
            None => false,
        }
    }

    /// Fails every [`Client::code`] request still waiting, when the connection is lost.
    fn fail_code(&self, reason: &str) {
        let waiting: Vec<Sender<CodeReply>> = lock(&self.asked).drain().map(|(_, tx)| tx).collect();
        for tx in waiting {
            let _ = tx.send(Err(reason.to_string()));
        }
        let browsing: Vec<Sender<BrowsersReply>> =
            lock(&self.browsing).drain().map(|(_, tx)| tx).collect();
        for tx in browsing {
            let _ = tx.send(Err(reason.to_string()));
        }
        let phoning: Vec<Sender<PhoneReply>> =
            lock(&self.phoning).drain().map(|(_, tx)| tx).collect();
        for tx in phoning {
            let _ = tx.send(Err(reason.to_string()));
        }
    }

    /// Answers a request that could not be sent.
    fn fail(&self, id: u64, message: String) {
        if let Some(tx) = lock(&self.phoning).remove(&id) {
            let _ = tx.send(Err(message.clone()));
        }
        if let Some(tx) = lock(&self.browsing).remove(&id) {
            let _ = tx.send(Err(message));
            return;
        }
        if !self.answer_code(id, Err(message.clone())) {
            self.settle_settings(id, false);
            self.emit(Event::Done { id, ok: false, message });
        }
    }

    fn id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn screen(&self, session: &str) -> Option<Arc<Screen>> {
        lock(&self.screens).get(session).cloned()
    }

    /// Sends the window's latest config as request `id`, when it differs from the base.
    fn send_settings(&self, id: u64) -> bool {
        self.send_settings_when(id, false)
    }

    /// [`Inner::send_settings`], and with `idle` only when no save waits for its answer: a save
    /// made just before the welcome was already written to this connection.
    fn send_settings_when(&self, id: u64, idle: bool) -> bool {
        let frame = {
            let mut settings = lock(&self.settings);
            let (Some(base), Some(wanted)) = (settings.base.clone(), settings.wanted.clone())
            else {
                return false;
            };
            if base == wanted || (idle && !settings.sending.is_empty()) {
                return false;
            }
            settings.sending.insert(id, wanted.clone());
            Frame::Message(ClientMessage::SaveConfig { id, base, config: wanted })
        };
        self.queue(frame);
        true
    }

    /// Settles a save: an accepted one becomes the base the next save is compared with.
    fn settle_settings(&self, id: u64, ok: bool) {
        let resend = {
            let mut settings = lock(&self.settings);
            match settings.sending.remove(&id) {
                Some(sent) if ok => {
                    settings.base = Some(sent);
                    // A save made while this one was in flight may equal the old base, so it
                    // was never sent; against the new base it is a change the daemon lacks.
                    settings.sending.is_empty() && settings.wanted != settings.base
                }
                _ => false,
            }
        };
        if resend {
            let id = self.id();
            self.send_settings(id);
        }
    }

    /// Adds events to the log, skipping the ones it holds already, in `seq` order.
    fn merge_log(&self, events: Vec<LogEvent>) -> usize {
        let mut log = lock(&self.log);
        let mut new = 0;
        for event in events {
            if !log.iter().any(|e| e.seq == event.seq) {
                log.push(event);
                new += 1;
            }
        }
        log.sort_by_key(|e| e.seq);
        let extra = log.len().saturating_sub(EVENTS_KEPT);
        log.drain(..extra);
        new
    }

    fn attach_frame(&self, screen: &Screen) -> Frame<ClientMessage> {
        let (cols, rows) = *lock(&screen.wanted);
        Frame::Message(ClientMessage::Attach {
            id: self.id(),
            session: screen.id.clone(),
            cols,
            rows,
        })
    }
}

impl Client {
    /// Starts connecting to `endpoint` on background threads and returns at once. `wake` is
    /// called, from those threads, every time an event is put on the returned channel.
    pub fn start(
        endpoint: Endpoint,
        options: Options,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<(Client, Receiver<Event>)> {
        let (queue, frames) = mpsc::channel();
        let (sizes, settling) = mpsc::channel();
        let (events, received) = mpsc::channel();
        let inner = Arc::new(Inner {
            endpoint,
            options,
            queue: Mutex::new(queue),
            sizes: Mutex::new(sizes),
            stream: Mutex::new(None),
            screens: Mutex::new(HashMap::new()),
            events: Mutex::new(events),
            wake: Box::new(wake),
            next_id: AtomicU64::new(1),
            stopped: AtomicBool::new(false),
            settings: Mutex::new(Settings::default()),
            log: Mutex::new(Vec::new()),
            pings: Mutex::new(Pings::default()),
            echoes: Arc::default(),
            asked: Mutex::new(HashMap::new()),
            browsing: Mutex::new(HashMap::new()),
            phoning: Mutex::new(HashMap::new()),
        });
        let writing = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("hangar-client out".into())
            .spawn(move || write_loop(writing, frames))?;
        let connecting = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("hangar-client in".into())
            .spawn(move || connect_loop(connecting))?;
        let resizing = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("hangar-client resize".into())
            .spawn(move || resize_loop(resizing, settling))?;
        let pinging = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("hangar-client ping".into())
            .spawn(move || ping_loop(pinging))?;
        Ok((Client { inner }, received))
    }

    /// Whether the hello was accepted on the current connection.
    pub fn connected(&self) -> bool {
        !self.inner.stopped.load(Ordering::Acquire) && lock(&self.inner.stream).is_some()
    }

    /// Asks for every session; answered with [`Event::Sessions`] carrying the returned id.
    pub fn list(&self) -> u64 {
        let id = self.inner.id();
        self.inner.queue(Frame::Message(ClientMessage::List { id }));
        id
    }

    /// Starts showing `session`. The screen keeps receiving its output, across daemon
    /// restarts, until [`Client::detach`]. `notify` hears what the terminal raises, on the
    /// client's thread, for a window to redraw.
    pub fn attach(
        &self,
        session: &str,
        cols: u16,
        rows: u16,
        notify: Option<Notify>,
    ) -> Arc<Screen> {
        let size = if cols == 0 || rows == 0 { FIRST_SIZE } else { (cols, rows) };
        let weak = Arc::downgrade(&self.inner);
        let id = session.to_string();
        let copied = Box::new(move |text: String| {
            if let Some(inner) = weak.upgrade() {
                inner.emit(Event::Copy { session: id.clone(), text });
            }
        });
        let screen = Arc::new(Screen::new(session, size, notify, copied));
        if let Some(allowed) = lock(&self.inner.settings).clipboard_write {
            screen.session.allow_clipboard_write(allowed);
        }
        let weak = Arc::downgrade(&self.inner);
        let id = session.to_string();
        let (wanted, echo) = (screen.wanted.clone(), screen.echo.clone());
        let link: hangar_core::terminal::session::Link = Box::new(move |remote| {
            let Some(inner) = weak.upgrade() else { return };
            let frame = match remote {
                Remote::Input(bytes) => Frame::Input { session: id.clone(), bytes },
                Remote::Resize(size) => {
                    let (cols, rows) = (size.cols as u16, size.rows as u16);
                    if *lock(&echo) == Some((cols, rows)) {
                        return;
                    }
                    *lock(&wanted) = (cols, rows);
                    let _ = lock(&inner.sizes).send((id.clone(), Some((cols, rows))));
                    return;
                }
            };
            inner.queue(frame);
        });
        // A new screen never ran a child and was never linked.
        let _ = screen.session.link(link);
        lock(&self.inner.screens).insert(session.to_string(), screen.clone());
        self.inner.queue(self.inner.attach_frame(&screen));
        screen
    }

    pub fn screen(&self, session: &str) -> Option<Arc<Screen>> {
        self.inner.screen(session)
    }

    /// Draws every screen's synchronized update that outlived its time, for a program that went
    /// quiet in the middle of a frame, and says how long until the next open one is due.
    pub fn expire_syncs(&self) -> Option<Duration> {
        let screens: Vec<Arc<Screen>> = lock(&self.inner.screens).values().cloned().collect();
        let now = Instant::now();
        screens
            .iter()
            .filter_map(|screen| {
                screen.session.expire_sync();
                screen.session.sync_deadline()
            })
            .map(|at| at.saturating_duration_since(now))
            .min()
    }

    /// Stops showing `session`; its program keeps running in the daemon.
    pub fn detach(&self, session: &str) -> u64 {
        lock(&self.inner.screens).remove(session);
        // The daemon would keep it as the size of a client no longer attached.
        let _ = lock(&self.inner.sizes).send((session.to_string(), None));
        self.request(|id| ClientMessage::Detach { id, session: session.into() })
    }

    /// Types into a session, attached or not.
    pub fn input(&self, session: &str, bytes: &[u8]) {
        if let Some(screen) = self.inner.screen(session) {
            screen.typed.set();
            screen.awaiting.store(true, Ordering::Release);
        }
        self.inner.queue(Frame::Input { session: session.into(), bytes: bytes.to_vec() });
    }

    pub fn resize(&self, session: &str, cols: u16, rows: u16) {
        match self.inner.screen(session) {
            Some(screen) => {
                let size = Size { cols: cols.into(), rows: rows.into(), ..screen.session.size() };
                screen.session.resize(size);
            }
            None => self.inner.queue(Frame::Message(ClientMessage::Resize {
                session: session.into(),
                cols,
                rows,
            })),
        }
    }

    pub fn wake(&self, session: &str) -> u64 {
        self.request(|id| ClientMessage::Wake { id, session: session.into() })
    }

    /// Opens a session in `folder`; the answer's message is its id. `account` is a profile of
    /// `~/.claude-accounts.json` it runs on whatever the folder rules say.
    pub fn new_session(
        &self,
        folder: PathBuf,
        name: Option<String>,
        account: Option<&str>,
        asleep: bool,
    ) -> u64 {
        self.request(|id| ClientMessage::New {
            id,
            folder,
            name,
            asleep,
            repo: None,
            branch: None,
            chat: None,
            account: account.map(str::to_string),
            run: None,
        })
    }

    /// "Nuevo worktree": a worktree of `repo`, one of the configured repositories, on
    /// `branch`, with a session in it. The answer's message is the session's id; it can take
    /// seconds, since git fetches first. `account` is as for [`Client::new_session`].
    pub fn new_worktree(
        &self,
        repo: PathBuf,
        branch: &str,
        name: Option<String>,
        account: Option<&str>,
        asleep: bool,
    ) -> u64 {
        self.request(|id| ClientMessage::New {
            id,
            folder: PathBuf::new(),
            name,
            asleep,
            repo: Some(repo),
            branch: Some(branch.into()),
            chat: None,
            account: account.map(str::to_string),
            run: None,
        })
    }

    /// "Nuevo chat libre": a free chat called `name`, with a session in it. The answer's
    /// message is the session's id. `account` is a profile of `~/.claude-accounts.json`.
    pub fn new_chat(&self, name: &str, account: Option<&str>, asleep: bool) -> u64 {
        self.request(|id| ClientMessage::New {
            id,
            folder: PathBuf::new(),
            name: None,
            asleep,
            repo: None,
            branch: None,
            chat: Some(name.into()),
            account: account.map(str::to_string),
            run: None,
        })
    }

    /// A session in `folder` running `run` rather than the configured agent command: another
    /// agent, or an empty terminal, beside a session in the same worktree. The answer's
    /// message is the new session's id.
    pub fn new_session_with(
        &self,
        folder: PathBuf,
        name: Option<String>,
        asleep: bool,
        run: Run,
    ) -> u64 {
        self.request(|id| ClientMessage::New {
            id,
            folder,
            name,
            asleep,
            repo: None,
            branch: None,
            chat: None,
            account: None,
            run: run.wire(),
        })
    }

    /// "Bifurcar": a new session that resumes `session`'s conversation as a copy; the
    /// answer's message is the new session's id.
    pub fn fork(&self, session: &str) -> u64 {
        self.request(|id| ClientMessage::Fork { id, session: session.into() })
    }

    /// Keeps the machine running with the lid closed ("☕"), or stops; the next
    /// [`Event::Sessions`] says in `snapshot.lid` whether it is on.
    pub fn set_lid(&self, on: bool) -> u64 {
        self.request(|id| ClientMessage::Lid { id, on })
    }

    /// Marks a session's state by hand: `working`, `needs-you`, `done` or `paused`, as the
    /// card's "Marcar como" menu does.
    pub fn mark(&self, session: &str, state: &str) -> u64 {
        self.request(|id| ClientMessage::Mark { id, session: session.into(), state: state.into() })
    }

    /// Closes the sessions in `session`'s worktree and removes it; `force` discards pending
    /// work. Refused, with the reason in the answer, when git says work would be lost.
    pub fn remove_worktree(&self, session: &str, force: bool) -> u64 {
        self.request(|id| ClientMessage::RemoveWorktree { id, session: session.into(), force })
    }

    pub fn close(&self, session: &str) -> u64 {
        lock(&self.inner.screens).remove(session);
        self.request(|id| ClientMessage::Close { id, session: session.into() })
    }

    /// Renames a session; an empty name goes back to the terminal's title.
    pub fn rename(&self, session: &str, name: &str) -> u64 {
        self.request(|id| ClientMessage::Rename { id, session: session.into(), name: name.into() })
    }

    pub fn pause(&self, session: &str, paused: bool) -> u64 {
        self.request(|id| ClientMessage::Pause { id, session: session.into(), paused })
    }

    /// Changes what the session's saved record keeps for a window; `None` leaves a field.
    pub fn update(
        &self,
        session: &str,
        unread: Option<bool>,
        chatting: Option<bool>,
        links: Option<LinkRecord>,
    ) -> u64 {
        self.request(|id| ClientMessage::Update {
            id,
            session: session.into(),
            unread,
            chatting,
            links,
        })
    }

    /// Tells the client which config the window loaded, which its saves are compared with.
    /// Its terminal settings reach every screen, attached already or later.
    pub fn config_loaded(&self, config: &Config) {
        let value = serde_json::to_value(config).ok();
        let allowed = config.terminal.allow_clipboard_write;
        {
            let mut settings = lock(&self.inner.settings);
            settings.base = value.clone();
            settings.wanted = value;
            settings.clipboard_write = Some(allowed);
        }
        for screen in lock(&self.inner.screens).values() {
            screen.session.allow_clipboard_write(allowed);
        }
    }

    /// Saves the window's settings through the daemon, which writes `config.json`. Only the
    /// fields the window changed since [`Client::config_loaded`] or its last accepted save
    /// are taken; one that could not be sent goes again with the next save or reconnection.
    /// Answered with [`Event::Done`] carrying the returned id.
    pub fn save_config(&self, config: &Config) -> u64 {
        let id = self.inner.id();
        let value = match serde_json::to_value(config) {
            Ok(value) => value,
            Err(e) => {
                self.inner.emit(Event::Done { id, ok: false, message: e.to_string() });
                return id;
            }
        };
        lock(&self.inner.settings).wanted = Some(value);
        self.inner.send_settings(id);
        id
    }

    /// Puts a session off until `until_ms` or until its state changes; 0 brings it back.
    /// Answered with [`Event::Done`].
    pub fn snooze(&self, session: &str, until_ms: u64) -> u64 {
        self.request(|id| ClientMessage::Snooze { id, session: session.into(), until: until_ms })
    }

    /// Turns "No molestar" on until `until_ms` (`None`: until turned off), or off.
    /// Answered with [`Event::Done`]; the next [`Event::Sessions`] carries it.
    pub fn set_quiet(&self, on: bool, until_ms: Option<u64>) -> u64 {
        self.request(|id| ClientMessage::SetQuiet { id, on, until: until_ms })
    }

    /// Asks for the logged events after `since_ms`. They land in the client's log, read with
    /// [`Client::log_after`]; the answer is an [`Event::Done`] whose message is how many
    /// were new.
    pub fn events(&self, since_ms: u64) -> u64 {
        self.request(|id| ClientMessage::Events { id, since: since_ms })
    }

    /// Asks for the heavy commands agents run; with `follow`, every change after it arrives
    /// as an [`Event::Runs`] too. A reconnection forgets it, so ask again on
    /// [`Event::Connected`]. An older daemon does not answer.
    pub fn runs(&self, follow: bool) -> u64 {
        self.request(|id| ClientMessage::Runs { id, follow })
    }

    /// The logged events this client heard of with a `seq` above `seq`, oldest first; 0 for
    /// all. New ones arrive on their own while connected.
    pub fn log_after(&self, seq: u64) -> Vec<LogEvent> {
        lock(&self.inner.log).iter().filter(|e| e.seq > seq).cloned().collect()
    }

    /// Pings the daemon now; the client also does every [`PING_EVERY`] while connected.
    pub fn ping(&self) -> u64 {
        let id = self.inner.id();
        lock(&self.inner.pings).sent.insert(id, Instant::now());
        self.inner.queue(Frame::Message(ClientMessage::Ping { id }));
        id
    }

    /// Where output answering a key is announced, for a window that paces output.
    pub fn echoes(&self) -> Arc<Echoes> {
        self.inner.echoes.clone()
    }

    /// The round trip of the last answered ping, `None` before the first.
    pub fn latency(&self) -> Option<Duration> {
        lock(&self.inner.pings).latency
    }

    /// How long since the daemon last answered, `None` while not connected. Past two or three
    /// [`PING_EVERY`] the daemon is silent even if the connection still looks open.
    pub fn since_pong(&self) -> Option<Duration> {
        if !self.connected() {
            return None;
        }
        lock(&self.inner.pings).heard.map(|at| at.elapsed())
    }

    /// Asks the daemon about a worktree's files, a session's review or the code under a
    /// cursor (see [`code`]). The returned channel receives exactly one reply: the daemon's
    /// [`CodeAnswer`], or why there is none (the daemon refused, or the connection was lost
    /// before it answered). Call it from a worker thread and wait there, or poll the channel
    /// from a window's loop.
    pub fn code(&self, request: CodeRequest) -> Receiver<CodeReply> {
        let (tx, rx) = mpsc::channel();
        let id = self.inner.id();
        lock(&self.inner.asked).insert(id, tx);
        self.inner.queue(Frame::Message(ClientMessage::Code { id, request }));
        rx
    }

    /// [`Client::code`], waiting up to `within` for the reply. A [`code::CodeRequest::Watch`]
    /// waits as long as it asked, so give it more than its `wait_ms`.
    pub fn code_within(&self, request: CodeRequest, within: Duration) -> CodeReply {
        match self.code(request).recv_timeout(within) {
            Ok(reply) => reply,
            Err(_) => Err("el daemon no contestó a tiempo".into()),
        }
    }

    /// Asks the daemon which browsers a session's tools started and their DevTools ports. The
    /// returned channel receives at most one reply; a daemon older than the request never
    /// answers, so wait with a timeout.
    pub fn browsers(&self, session: &str) -> Receiver<BrowsersReply> {
        let (tx, rx) = mpsc::channel();
        let id = self.inner.id();
        lock(&self.inner.browsing).insert(id, tx);
        self.inner.queue(Frame::Message(ClientMessage::Browsers { id, session: session.into() }));
        rx
    }

    /// Changes or reads the phone server. The channel receives at most one reply; a daemon
    /// older than the request never answers, so wait with a timeout.
    pub fn phone_control(&self, action: PhoneAction) -> Receiver<PhoneReply> {
        let (tx, rx) = mpsc::channel();
        let id = self.inner.id();
        lock(&self.inner.phoning).insert(id, tx);
        self.inner.queue(Frame::Message(ClientMessage::PhoneControl { id, action }));
        rx
    }

    /// Answers an [`Event::Ui`] request.
    pub fn answer(&self, request: &str, ok: bool, message: &str) {
        self.inner.queue(Frame::Message(ClientMessage::Answer {
            request: request.into(),
            ok,
            message: message.into(),
        }));
    }

    /// Tells the daemon which session this window has on screen, `None` for none.
    pub fn showing(&self, session: Option<&str>) {
        let session = session.map(String::from);
        self.inner.queue(Frame::Message(ClientMessage::Showing { session }));
    }

    /// Stops reconnecting and sending events, and closes the connection: the daemon is told
    /// goodbye and closes its end, which ends the read this client's thread is blocked in, so
    /// its threads and handle go with it. The programs keep running in the daemon.
    pub fn stop(&self) {
        self.inner.stopped.store(true, Ordering::Release);
        lock(&self.inner.screens).clear();
        self.inner.fail_code("el cliente se detuvo");
        // Sent by the writer thread, after anything still queued, so no frame is cut in two.
        self.inner.queue(Frame::Message(ClientMessage::Goodbye));
    }

    fn request(&self, message: impl FnOnce(u64) -> ClientMessage) -> u64 {
        let id = self.inner.id();
        self.inner.queue(Frame::Message(message(id)));
        id
    }
}

/// The id of a request that expects an answer, so a frame that could not be sent is answered
/// with a failure instead of never.
fn request_id(frame: &Frame<ClientMessage>) -> Option<u64> {
    match frame {
        Frame::Message(
            ClientMessage::List { id }
            | ClientMessage::Detach { id, .. }
            | ClientMessage::Wake { id, .. }
            | ClientMessage::New { id, .. }
            | ClientMessage::Fork { id, .. }
            | ClientMessage::Close { id, .. }
            | ClientMessage::Rename { id, .. }
            | ClientMessage::Pause { id, .. }
            | ClientMessage::Update { id, .. }
            | ClientMessage::Snooze { id, .. }
            | ClientMessage::SetQuiet { id, .. }
            | ClientMessage::Events { id, .. }
            | ClientMessage::Mark { id, .. }
            | ClientMessage::RemoveWorktree { id, .. }
            | ClientMessage::Code { id, .. }
            | ClientMessage::Browsers { id, .. }
            | ClientMessage::PhoneControl { id, .. }
            | ClientMessage::SaveConfig { id, .. }
            | ClientMessage::Lid { id, .. },
        ) => Some(*id),
        _ => None,
    }
}

fn write_loop(inner: Weak<Inner>, frames: Receiver<Frame<ClientMessage>>) {
    for frame in frames {
        let Some(inner) = inner.upgrade() else { return };
        let stream = lock(&inner.stream).clone();
        let sent = match &stream {
            Some(stream) => write_frame(&mut &**stream, &frame).map_err(|e| e.to_string()),
            None => Err("Hangar no está conectado al daemon".to_string()),
        };
        if matches!(frame, Frame::Message(ClientMessage::Goodbye)) {
            lock(&inner.stream).take();
            continue;
        }
        // Attaching while disconnected is not lost: the screen is attached again on connect.
        if let (Err(message), Some(id)) = (sent, request_id(&frame)) {
            inner.fail(id, message);
        }
    }
}

/// Sends each screen's last size once no size changed for [`RESIZE_SETTLE`]. It ends with the
/// client, whose sender it waits on.
fn resize_loop(weak: Weak<Inner>, sizes: Receiver<SizeChange>) {
    use std::sync::mpsc::RecvTimeoutError;
    let mut waiting: HashMap<String, (u16, u16)> = HashMap::new();
    let mut changed = Instant::now();
    loop {
        let next = match waiting.is_empty() {
            true => sizes.recv().map_err(|_| RecvTimeoutError::Disconnected),
            false => sizes.recv_timeout(RESIZE_SETTLE.saturating_sub(changed.elapsed())),
        };
        match next {
            Ok((session, Some(size))) => {
                waiting.insert(session, size);
                changed = Instant::now();
            }
            Ok((session, None)) => {
                waiting.remove(&session);
            }
            Err(RecvTimeoutError::Timeout) => {
                let Some(inner) = weak.upgrade() else { return };
                for (session, (cols, rows)) in waiting.drain() {
                    inner.queue(Frame::Message(ClientMessage::Resize { session, cols, rows }));
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn ping_loop(weak: Weak<Inner>) {
    loop {
        std::thread::sleep(PING_EVERY);
        let Some(inner) = weak.upgrade() else { return };
        if inner.stopped.load(Ordering::Acquire) {
            return;
        }
        if lock(&inner.stream).is_none() {
            continue;
        }
        let id = inner.id();
        {
            let mut pings = lock(&inner.pings);
            // A ping never answered is not waited for forever.
            pings.sent.retain(|_, at| at.elapsed() < PING_EVERY * 30);
            pings.sent.insert(id, Instant::now());
        }
        inner.queue(Frame::Message(ClientMessage::Ping { id }));
    }
}

fn connect_loop(weak: Weak<Inner>) {
    let mut delay = FIRST_RETRY;
    let mut told = false;
    loop {
        let Some(inner) = weak.upgrade() else { return };
        if inner.stopped.load(Ordering::Acquire) {
            return;
        }
        let reason = match session(&inner, &mut delay) {
            Ok(reason) => reason,
            Err(e) => e.to_string(),
        };
        inner.fail_code(&reason);
        // The daemon that went away never answers its saves; the next connection sends again.
        lock(&inner.settings).sending.clear();
        if lock(&inner.stream).take().is_some() || !told {
            inner.emit(Event::Disconnected { reason });
            told = true;
        }
        drop(inner);
        std::thread::sleep(delay);
        delay = (delay * 2).min(LAST_RETRY);
    }
}

/// One connection, from hello to its end. Returns why it ended.
fn session(inner: &Arc<Inner>, delay: &mut Duration) -> io::Result<String> {
    let stream = Arc::new(connect(&inner.endpoint)?);
    let hello = ClientMessage::Hello {
        protocol: PROTOCOL,
        client: inner.options.client.clone(),
        window: inner.options.window,
    };
    write_frame(&mut &*stream, &Frame::Message(hello))?;
    let mut reader: &Stream = &stream;
    match read_frame::<_, DaemonMessage>(&mut reader)? {
        Some(Frame::Message(DaemonMessage::Welcome { daemon, .. })) => {
            *delay = FIRST_RETRY;
            lock(&inner.pings).heard = Some(Instant::now());
            *lock(&inner.stream) = Some(stream.clone());
            inner.emit(Event::Connected { daemon });
        }
        Some(Frame::Message(DaemonMessage::Refused { reason })) => {
            *delay = LAST_RETRY;
            inner.emit(Event::Refused { reason: reason.clone() });
            return Ok(reason);
        }
        // A daemon that is stopping says goodbye instead; the next one will welcome us.
        Some(Frame::Message(DaemonMessage::Bye { reason })) => {
            return Ok(format!("el daemon cerró la conexión: {reason}"));
        }
        _ => return Ok("el daemon no contestó el saludo".into()),
    }
    let screens: Vec<Arc<Screen>> = lock(&inner.screens).values().cloned().collect();
    for screen in screens {
        inner.queue(inner.attach_frame(&screen));
    }
    inner.queue(Frame::Message(ClientMessage::List { id: inner.id() }));
    // A save that could not reach the daemon while it was away goes now.
    inner.send_settings_when(inner.id(), true);
    loop {
        if inner.stopped.load(Ordering::Acquire) {
            return Ok("detenido".into());
        }
        match read_frame::<_, DaemonMessage>(&mut reader)? {
            Some(Frame::Message(DaemonMessage::Bye { reason })) => {
                return Ok(format!("el daemon cerró la conexión: {reason}"));
            }
            Some(frame) => handle(inner, frame),
            None => return Ok("el daemon cerró la conexión".into()),
        }
    }
}

fn handle(inner: &Inner, frame: Frame<DaemonMessage>) {
    let message = match frame {
        Frame::Output { session, bytes } => {
            if let Some(screen) = inner.screen(&session)
                && screen.output(&bytes)
            {
                inner.echoes.arrived();
            }
            return;
        }
        Frame::Input { .. } => return,
        Frame::Message(message) => message,
    };
    let event = match message {
        // A goodbye ends the connection before it gets here.
        DaemonMessage::Welcome { .. }
        | DaemonMessage::Refused { .. }
        | DaemonMessage::Bye { .. } => {
            return;
        }
        DaemonMessage::Done { id, ok, message } => {
            if !ok && inner.answer_code(id, Err(message.clone())) {
                return;
            }
            inner.settle_settings(id, ok);
            Event::Done { id, ok, message }
        }
        DaemonMessage::Code { id, answer } => {
            inner.answer_code(id, Ok(answer));
            return;
        }
        DaemonMessage::PhoneState { id, state, error } => {
            if let Some(tx) = lock(&inner.phoning).remove(&id) {
                let _ = tx.send(Ok((state, error)));
            }
            return;
        }
        DaemonMessage::Browsers { id, browsers, error } => {
            let reply = match error {
                Some(error) => Err(error),
                None => Ok(browsers),
            };
            if let Some(tx) = lock(&inner.browsing).remove(&id) {
                let _ = tx.send(reply);
            }
            return;
        }
        DaemonMessage::Sessions { id, snapshot, records, details, quiet } => {
            Event::Sessions { id, snapshot, records, details, quiet }
        }
        DaemonMessage::Events { id, events } => {
            let new = inner.merge_log(events);
            match id {
                Some(id) => Event::Done { id, ok: true, message: new.to_string() },
                None => {
                    (inner.wake)();
                    return;
                }
            }
        }
        // Only `hangar phone` asks, over a connection of its own; see [`phone`].
        DaemonMessage::Phone { .. } => return,
        DaemonMessage::Pong { id } => {
            let mut pings = lock(&inner.pings);
            let now = Instant::now();
            pings.heard = Some(now);
            if let Some(sent) = pings.sent.remove(&id) {
                pings.latency = Some(now.duration_since(sent));
            }
            return;
        }
        DaemonMessage::Attached { session, asleep, cols, rows, .. } => {
            if let Some(screen) = inner.screen(&session) {
                screen.reset(asleep);
                // A sleeping session's terminal has no size yet: the window's is the one used.
                if !asleep {
                    screen.adopt(cols, rows);
                }
            }
            Event::Attached { session, asleep }
        }
        DaemonMessage::Resized { session, cols, rows } => {
            if let Some(screen) = inner.screen(&session) {
                screen.adopt(cols, rows);
            }
            Event::Resized { session, cols, rows }
        }
        DaemonMessage::Redraw { session, cols, rows } => {
            if let Some(screen) = inner.screen(&session) {
                screen.reset(false);
                screen.adopt(cols, rows);
            }
            Event::Redraw { session }
        }
        DaemonMessage::Exited { session } => {
            if let Some(screen) = inner.screen(&session) {
                screen.session.notice(Notice::Exited);
            }
            Event::Exited { session }
        }
        DaemonMessage::Title { session, title } => {
            if let Some(screen) = inner.screen(&session) {
                screen.session.notice(Notice::Title(title.clone()));
            }
            Event::Title { session, title }
        }
        // The screen rings on its own: the bell's byte reaches it with the output.
        DaemonMessage::Bell { session } => Event::Bell { session },
        DaemonMessage::Ui { request } => Event::Ui(request),
        DaemonMessage::Shot { target } => Event::Shot(target),
        DaemonMessage::ConfigChanged { config } => Event::ConfigChanged(config),
        DaemonMessage::ConfigProblem { problem } => Event::ConfigProblem(problem),
        DaemonMessage::Runs { id, report } => Event::Runs { id, report },
        // A newer daemon's message this client does not know.
        DaemonMessage::Unknown => return,
    };
    inner.emit(event);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_output_after_a_key_is_its_echo() {
        let screen = detached();
        assert!(!screen.output(b"working"), "output nobody typed for");
        screen.awaiting.store(true, Ordering::Release);
        assert!(screen.output(b"x"), "the key's echo");
        assert!(!screen.output(b"more"), "only the first output answers the key");
    }

    #[test]
    fn a_pause_ends_when_an_echo_arrives() {
        let echoes = Arc::new(Echoes::default());
        let started = Instant::now();
        assert!(!echoes.pause(Duration::from_millis(30)), "no echo came");
        assert!(started.elapsed() >= Duration::from_millis(30));
        let sender = echoes.clone();
        let echo = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            sender.arrived();
        });
        let started = Instant::now();
        assert!(echoes.pause(Duration::from_secs(30)), "the echo ends the pause");
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
        echo.join().unwrap();
        assert!(!echoes.pause(Duration::ZERO), "an echo ends one pause only");
    }

    /// Begins a synchronized update, as Claude Code does around every frame.
    const BEGIN_SYNC: &[u8] = b"\x1b[?2026h";

    fn detached() -> Screen {
        Screen::new("s1", (20, 4), None, Box::new(|_| ()))
    }

    #[test]
    fn a_reset_draws_the_snapshot_even_inside_an_unfinished_synchronized_update() {
        let screen = detached();
        screen.session.feed(&[BEGIN_SYNC, b"A"].concat());
        screen.reset(false);
        screen.session.feed(b"snap");
        assert_eq!(screen.text_between(0, 0, true), "snap\n");
    }

    #[test]
    fn an_adopted_size_applies_after_the_held_output_written_for_the_old_one() {
        let screen = detached();
        screen.session.feed(&[BEGIN_SYNC, b"A"].concat());
        screen.adopt(30, 6);
        assert_eq!(screen.text_between(0, 0, true), "A\n");
        assert_eq!(screen.session.size().cols, 30);
    }

    #[test]
    fn the_same_size_again_leaves_a_frame_in_progress_held() {
        let screen = detached();
        screen.session.feed(&[BEGIN_SYNC, b"A"].concat());
        screen.adopt(20, 4);
        assert_eq!(
            screen.text_between(0, 0, true),
            "
",
            "the frame is not cut short"
        );
        assert!(screen.session.sync_deadline().is_some());
    }

    fn lines(from: usize, to: usize) -> Vec<u8> {
        (from..to).map(|n| format!("line {n}\r\n")).collect::<String>().into_bytes()
    }

    /// The first row on screen.
    fn top_row(screen: &Screen) -> String {
        let term = screen.session.term.lock();
        let row = term.grid().history_size() as i64 - term.grid().display_offset() as i64;
        drop(term);
        screen.text_between(row, row, true)
    }

    #[test]
    fn a_reset_keeps_the_line_being_read_when_the_snapshot_rebuilds_the_history() {
        let screen = detached();
        screen.output(&lines(0, 40));
        screen.session.term.lock().scroll_display(Scroll::Delta(10));
        let reading = top_row(&screen);
        screen.reset(false);
        for chunk in lines(0, 40).chunks(25) {
            screen.output(chunk);
        }
        assert_eq!(top_row(&screen), reading);
        screen.output(&lines(40, 45));
        assert_eq!(top_row(&screen), reading, "new output does not move it either");
    }

    #[test]
    fn a_reset_at_the_bottom_stays_at_the_bottom() {
        let screen = detached();
        screen.output(&lines(0, 40));
        screen.reset(false);
        screen.output(&lines(0, 40));
        assert_eq!(screen.session.term.lock().grid().display_offset(), 0);
    }

    #[test]
    fn scrolling_after_a_reset_lets_the_kept_place_go() {
        let screen = detached();
        screen.output(&lines(0, 40));
        screen.session.term.lock().scroll_display(Scroll::Delta(10));
        screen.reset(false);
        screen.output(&lines(0, 40));
        screen.session.term.lock().scroll_display(Scroll::Bottom);
        screen.output(&lines(40, 45));
        assert_eq!(screen.session.term.lock().grid().display_offset(), 0);
    }
}
