//! The phone client: a small HTTP server inside Hangar, and the page it serves.
//!
//! The user reads and answers his sessions from his phone. The data lives on this machine, so the
//! page is served by the same binary that holds it: no copy of a conversation leaves the
//! laptop, and the only way in is the tailnet (see `docs/phone.md`).
//!
//! Three rules shape what is here. The listener binds loopback and nothing else, so reaching it
//! takes Tailscale and not an open port. Every `/api` route needs the token in the config, so a
//! page served to the wrong device shows nothing. And the main thread is never blocked: the
//! window publishes a snapshot of its sessions here, this thread answers from that snapshot and
//! from the transcripts on disk, and a message typed on the phone waits in a queue that the
//! 500 ms tick drains.
//!
//! GTK-free: `answer` is a function from a request to a reply, so every route is unit tested
//! without a socket or a window.

use crate::chat::{self, Speaker};
use crate::config::{DeviceRecord, LockRecord, PushRecord, VoiceRecord};
use crate::pairing::{self, Pairing, Refused};
use crate::permission_mode::{self, Stuck};
use crate::speech::play::Stop;
use crate::speech::provider::{Transcribe, Whisper};
use crate::terminal::drawn::Drawn;
use crate::unlock::{self, Unlocks};
use crate::view::Group;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// The port the server listens on when the config does not name one.
pub const DEFAULT_PORT: u16 = 4477;

/// How many turns a chat request gets when it does not ask for a number, and the most it can.
const DEFAULT_TURNS: usize = 60;
const MAX_TURNS: usize = 400;

/// A request is a tap or a typed message, so the whole head and body fit in a few kilobytes.
const MAX_HEAD_LINES: usize = 64;
const MAX_LINE: u64 = 8 * 1024;
const MAX_BODY: u64 = 64 * 1024;
/// Shorter answers fit in one packet as they are.
const MIN_GZIP: usize = 1024;

/// A photo from a phone, as base64, before it is refused. Four megabytes of image, about.
const MAX_IMAGE_BODY: u64 = 12 * 1024 * 1024;

/// A phone on a sleeping connection must not hold a thread forever.
const IO_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a message waits for a woken session's agent before it is typed anyway.
const WAKE_GRACE_MS: u64 = 6_000;

/// Somewhere a session points at: its ticket, its pull request, its repository.
///
/// The window works these out already, for the card that hovers over a session, so they travel
/// in the snapshot instead of being derived twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub label: String,
    pub url: String,
}

/// The pull request the window found for this worktree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pr {
    pub number: u64,
    /// `pr-open`, `pr-draft`, `pr-merged` or `pr-closed`, the same slug the window styles with.
    pub state: &'static str,
    /// What that state is called in Spanish, so the page does not translate it a second time.
    pub label: &'static str,
    pub url: String,
    pub title: String,
    pub checks: crate::pr::Checks,
    /// A [`crate::pr::PrStatus::review`].
    pub review: Option<String>,
}

/// One of his saved views, as a chip the phone can apply.
///
/// `groups` is the view as the window draws it, already filtered, ordered and grouped. The rest
/// is what a phone app from before `groups` filters with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub name: String,
    /// `status::State` slugs. Empty means every state, which is what the sidebar opens with.
    pub states: Vec<&'static str>,
    /// Also keep whatever has something unread, whichever state it is in.
    pub unread: bool,
    /// The project it is pinned to, by name, because that is what the phone has on a card.
    pub project: Option<String>,
    /// Hide sessions sitting on the repository's main worktree.
    pub hide_main: bool,
    /// Hide sessions whose worktree has no branch checked out.
    pub hide_detached: bool,
    pub groups: Vec<Group>,
}

/// One entry of the notifications panel, as `Ctrl+Shift+I` lists it on the desktop.
///
/// The window keeps the inbox; this is a copy of it, so the phone shows the same fifty lines
/// and tapping one opens the session it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The session it came from, so a tap can go there.
    pub session: String,
    /// The one line the desktop list shows, for example `Te necesita: hangar`.
    pub summary: String,
    pub project: String,
    /// A `status::State` slug, the same four the cards use.
    pub state: &'static str,
    pub at_ms: u64,
    pub read: bool,
}

/// One session, as the phone needs to see it.
///
/// The transcript is not resolved here: finding one can mean listing every project folder of
/// both profiles, and this is rebuilt twice a second. The server resolves it when a chat is
/// actually asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub project: String,
    pub branch: String,
    /// A `status::State` slug: `working`, `needs-you`, `done` or `paused`.
    pub state: &'static str,
    pub unread: bool,
    /// A session restored from the config that nobody has opened yet, so it holds no agent.
    pub asleep: bool,
    /// Milliseconds since its screen last changed.
    pub idle_ms: u64,
    pub cwd: PathBuf,
    pub claude_session: Option<String>,
    /// The last lines on the terminal, filled only when they are the only way to see what is
    /// happening: a session with no transcript yet, or one stopped on a prompt of its own.
    pub screen: String,
    /// Stopped on the account question the `claude` wrapper asks before starting, which only
    /// the terminal shows and only a key answers.
    pub account: bool,
    /// Whether its worktree is the repository's main checkout, which a saved view can hide.
    pub main: bool,
    /// Why it is waiting for him, as a `view::Waiting` slug, or nothing when it is not waiting.
    /// Worked out by the window so the phone's attention chip and the sidebar agree exactly.
    pub waiting: Option<&'static str>,
    /// Its rung on that ladder, which is the reason the chip shows on the card.
    pub waiting_rank: u8,
    /// Whether it is work he has in hand right now, by `view::in_hand`. The window decides it,
    /// so the `atención` chip and the sidebar's attention mode hold exactly the same sessions.
    pub in_hand: bool,
    /// How long ago anything was said in it, so the chip can order by it. `null` when there is
    /// no conversation yet.
    pub quiet_ms: Option<u64>,
    /// Its pull request, when the window's scan found one for this worktree.
    pub pr: Option<Pr>,
    /// Its ticket, pull request and repository links, as the hover card lists them.
    pub links: Vec<Link>,
    pub about: About,
}

/// What the desktop's card and hover tell of a session beyond its state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// The question the agent's last message ends with.
    pub need: Option<String>,
    /// The line the agent reports its progress in.
    pub line: Option<String>,
    pub model: Option<String>,
    /// How full the context window is, 0 to 100.
    pub context: Option<u8>,
    /// The artifacts it made, by title.
    pub artifacts: Vec<Link>,
    /// An empty terminal, with no agent in it.
    pub shell: bool,
}

/// A subagent of a session, or a background agent it started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Helper {
    pub id: String,
    /// What it was asked, or its type when nobody said.
    pub name: String,
    pub kind: Option<String>,
    /// `running`, `finished`, `failed` or `stopped`.
    pub state: &'static str,
    /// Its newest step in one line.
    pub doing: Option<String>,
    pub tools: usize,
    pub started_ms: u64,
    /// When it last wrote anything.
    pub last_ms: u64,
    /// The subagent that started it, when it was not the session's own agent.
    pub parent: Option<String>,
    /// It waits for a subagent of its own.
    pub waiting: bool,
}

/// A working subagent that wrote nothing for this long is counted as quiet: it may be on a long
/// command, or stuck.
const QUIET_MS: u64 = 15 * 60_000;

impl Helper {
    fn running(&self) -> bool {
        self.state == "running"
    }

    fn quiet(&self, now_ms: u64) -> bool {
        self.running() && !self.waiting && now_ms.saturating_sub(self.last_ms) >= QUIET_MS
    }
}

/// One worktree the phone can start a session in, as the desktop's picker lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub repo: String,
    /// The repository this worktree belongs to, which is where a new branch is created.
    pub repo_path: PathBuf,
    pub dir: String,
    pub branch: String,
    pub path: PathBuf,
    pub main: bool,
    /// True when a session is already open on it, so the phone can say so.
    pub taken: bool,
}

/// One free chat the phone can open, as the window's palette lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chat {
    /// Its folder name, which is also how a new name is checked for being taken.
    pub name: String,
    pub title: String,
    pub path: PathBuf,
    /// True when a session is already open on it.
    pub taken: bool,
}

/// Something the phone asked to type into a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Say {
    pub session: String,
    pub text: String,
    /// Not before this moment, in `now_ms` terms. A session that had to be woken first gets a
    /// few seconds so the message lands in the agent's prompt and not in a bash shell.
    pub not_before_ms: u64,
}

/// Something the phone asked Hangar to do, drained by the 500 ms tick.
///
/// Everything the phone changes goes through here: the server thread owns no pane and never
/// touches a widget, so a tap becomes an entry in this queue and the window applies it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Type a message into the session's terminal, waking it first when it is asleep.
    Say(Say),
    /// Set or clear his own unread mark, the same one `U` sets on the desktop.
    Unread { session: String, unread: bool },
    /// Put a session on hold or take it off hold, the same as `Ctrl+Shift+P` does.
    Pause { session: String, paused: bool },
    /// Open a new session on a worktree, the same as `+ sesión` does. `prompt` is its first
    /// message, here and in the next two; empty for none.
    Open { worktree: PathBuf, prompt: String },
    /// Create a worktree on a new branch and open a session on it, as `+ worktree` does.
    Branch { repo: PathBuf, branch: String, prompt: String },
    /// Create a free chat called this and open its session, as "Nuevo chat libre" does.
    NewChat { name: String, prompt: String },
    /// Open a session on an existing free chat, or show the one already open.
    OpenChat { path: PathBuf },
    /// Rename a session, as `Ctrl+Shift+R` does. An empty name goes back to the automatic one.
    Rename { session: String, name: String },
    /// Close a session, which hangs up its shell. Asked for twice on the phone before it gets here.
    Close { session: String },
    /// Mark every notification read, as the panel's own button does.
    ReadNotices,
    /// Empty the notifications panel.
    ClearNotices,
    /// A key, for the prompts that are not text: Enter on the account question, Escape, the
    /// arrows of a menu, Ctrl+C. Typed into the terminal exactly as these bytes.
    Keys { session: String, bytes: Vec<u8> },
    /// A phone paired with a code; the record goes into `config.json`.
    Paired { device: DeviceRecord },
    /// A device was disconnected from the API; it leaves `config.json`.
    Revoked { device: String },
    /// A device called the API at `at_ms`, written at most once a minute.
    Seen { device: String, at_ms: u64 },
    /// A phone asked for the notices of a closed app, or changed which ones.
    Push { record: PushRecord },
    /// A phone turned them off, or its push service says the address is dead.
    PushOff { endpoint: String },
    /// "Probar": one notice now, to this phone only.
    PushTest { endpoint: String },
    /// "Bifurcar": the session `id`, going on from a copy of this one's conversation.
    Fork { session: String, id: String },
    /// A new conversation, the session `id`, in this one's folder on another Claude account.
    WithAccount { session: String, id: String, account: String },
    /// Ask that phone for Face ID from now on, or stop asking.
    Lock { device: String, lock: Option<LockRecord> },
    /// An empty terminal in `folder`, as the session `id`.
    Terminal { id: String, folder: PathBuf },
    /// Open "Mi computadora", an agent in the home folder, as the session `id`.
    Computer { id: String, prompt: String },
}

/// The running terminals, for what cannot wait for the window's next tick. A session that
/// sleeps has none.
pub trait Terminals: Send + Sync {
    /// Everything on its screen.
    fn text(&self, session: &str) -> Option<String>;
    /// Types these bytes. False when it is not running.
    fn write(&self, session: &str, bytes: &[u8]) -> bool;
    /// Its last `rows` rows, with their colors.
    fn drawn(&self, session: &str, rows: usize) -> Option<Drawn>;
    /// When it last wrote anything, in milliseconds since the epoch.
    fn stamp(&self, session: &str) -> Option<u64>;
    /// Gives an empty terminal nobody has open on the computer this size. False when it kept
    /// its own.
    fn fit(&self, session: &str, cols: u16, rows: u16) -> bool;
}

/// What the server thread shares with the window, and the only thing it does.
pub struct Shared {
    token: String,
    sessions: Mutex<Vec<Session>>,
    worktrees: Mutex<Vec<Worktree>>,
    chats: Mutex<Vec<Chat>>,
    notices: Mutex<Vec<Notice>>,
    views: Mutex<Vec<View>>,
    /// The list as the window's sidebar has it now: its filters, order, groups and pins.
    desktop: Mutex<Vec<Group>>,
    /// Counts the daemon's publishes, so a held request wakes at each one.
    pulse: (Mutex<u64>, Condvar),
    /// How many requests are held open, waiting for something to change.
    holding: AtomicUsize,
    /// Downloads being read or sent; see [`MAX_DOWNLOADS`].
    downloading: Arc<AtomicUsize>,
    /// When a test notice was last asked for.
    push_tested_ms: AtomicU64,
    /// Which session's terminal the phone is reading, so the window only pays for that one.
    watch: Mutex<Option<Watching>>,
    /// The last terminal text the window published, and whose it is.
    screen: Mutex<(String, String)>,
    /// The symbol index of the last worktree asked about, and when it was built.
    ///
    /// Building one is thousands of file reads, so the first tap on a name pays for it and the
    /// rest are instant. Only one is kept: a monorepo's index is not small, and following code
    /// happens inside one worktree at a time.
    index: Mutex<Option<(PathBuf, u64, Arc<crate::symbols::Index>)>>,
    evidence: Mutex<Vec<Evidence>>,
    downloads: Mutex<Option<Downloads>>,
    outbox: Mutex<VecDeque<Act>>,
    /// The paired phones, each with its token's hash, accepted beside `token`.
    devices: Mutex<Vec<DeviceRecord>>,
    /// The pairing codes made and the wrong tries of the last minute.
    pairing: Mutex<Pairing>,
    /// Origins allowed to call the API from another page (`phone.dev_origins`).
    dev_origins: Mutex<Vec<String>>,
    /// The phones that get notices with the app closed, and the public key they subscribe with.
    push: Mutex<(String, Vec<PushRecord>)>,
    /// The session of "Mi computadora", while it is on the list.
    computer: Mutex<Option<String>>,
    /// The subagents of each session that has any, by session.
    helpers: Mutex<Vec<(String, Vec<Helper>)>>,
    terminals: Mutex<Option<Arc<dyn Terminals>>>,
    unlocks: Mutex<Unlocks>,
    /// The folder of the phone app's web build, served instead of the embedded page.
    web: Mutex<Option<PathBuf>>,
    /// The dictation engine, from `voice`.
    voice: Mutex<VoiceRecord>,
    /// Held while an agent's mode is being changed.
    pressing: Mutex<()>,
    /// Held while a recording is turned into words: the engine takes most of the processor.
    listening: Mutex<()>,
    /// Set by [`Shared::stop`]: the listener closes at its next connection.
    stopped: AtomicBool,
}

/// How long an index is trusted before it is built again.
const INDEX_FRESH_MS: u64 = 120_000;

/// How long the window keeps reading a terminal after the phone last asked for it. A phone that
/// walked away stops costing anything within a few ticks.
const WATCH_FRESH_MS: u64 = 15_000;

/// How many turns back a session's screenshots and videos are looked for.
const EVIDENCE_TURNS: usize = 2_000;

/// A session asked about, its transcript's time then, and the files it named.
type Evidence = (String, Option<std::time::SystemTime>, Arc<Vec<crate::evidence::File>>);

/// The same for the files its messages name by their whole path.
type Downloads = (String, Option<std::time::SystemTime>, Arc<Vec<crate::evidence::Download>>);

/// The most rows of a live terminal the phone may ask for.
const MAX_LIVE_ROWS: usize = 600;

/// How many sessions' files are kept, the last asked about at the end.
const EVIDENCE_KEPT: usize = 8;

/// The most terminal lines the phone can ask for at once.
const MAX_SCREEN_ROWS: usize = 400;

/// A terminal the phone is reading, which is the only one the window reads for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    pub session: String,
    pub rows: usize,
}

/// The same, plus when the phone last asked, which is what makes the interest expire.
#[derive(Clone, Debug)]
struct Watching {
    session: String,
    rows: usize,
    asked_ms: u64,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or(0)
}

impl Shared {
    pub fn new(token: String) -> Arc<Shared> {
        Arc::new(Shared {
            token,
            sessions: Mutex::new(Vec::new()),
            worktrees: Mutex::new(Vec::new()),
            chats: Mutex::new(Vec::new()),
            notices: Mutex::new(Vec::new()),
            views: Mutex::new(Vec::new()),
            desktop: Mutex::new(Vec::new()),
            pulse: (Mutex::new(0), Condvar::new()),
            holding: AtomicUsize::new(0),
            downloading: Arc::default(),
            push_tested_ms: AtomicU64::new(0),
            watch: Mutex::new(None),
            screen: Mutex::new((String::new(), String::new())),
            index: Mutex::new(None),
            evidence: Mutex::new(Vec::new()),
            downloads: Mutex::new(None),
            outbox: Mutex::new(VecDeque::new()),
            devices: Mutex::new(Vec::new()),
            pairing: Mutex::new(Pairing::default()),
            dev_origins: Mutex::new(Vec::new()),
            push: Mutex::default(),
            computer: Mutex::default(),
            helpers: Mutex::default(),
            terminals: Mutex::new(None),
            unlocks: Mutex::default(),
            voice: Mutex::new(VoiceRecord::default()),
            pressing: Mutex::new(()),
            listening: Mutex::new(()),
            web: Mutex::new(None),
            stopped: AtomicBool::new(false),
        })
    }

    /// The paired devices the API accepts, as `config.json` lists them.
    pub fn set_devices(&self, devices: Vec<DeviceRecord>) {
        if let Ok(mut held) = self.devices.lock() {
            *held = devices;
        }
    }

    /// The paired devices, with the `last_seen` this server noticed.
    pub fn devices(&self) -> Vec<DeviceRecord> {
        self.devices.lock().map(|held| held.clone()).unwrap_or_default()
    }

    /// Takes a device's access away at once; the caller removes it from the config. A pairing
    /// of it still waiting in the queue is dropped, so it cannot write the device back.
    pub fn revoke(&self, device: &str) -> bool {
        if let Ok(mut outbox) = self.outbox.lock() {
            outbox.retain(|act| match act {
                Act::Paired { device: d } => d.id != device,
                Act::Lock { device: d, .. } => d != device,
                Act::Push { record } => record.device != device,
                _ => true,
            });
        }
        if let Ok(mut held) = self.push.lock() {
            held.1.retain(|record| record.device != device);
        }
        match self.devices.lock() {
            Ok(mut held) => {
                let before = held.len();
                held.retain(|d| d.id != device);
                held.len() != before
            }
            Err(_) => false,
        }
    }

    /// The key phones subscribe with, and the ones that already did.
    pub fn set_push(&self, public_key: String, records: Vec<PushRecord>) {
        if let Ok(mut held) = self.push.lock() {
            *held = (public_key, records);
        }
    }

    /// The phones that get notices with the app closed.
    pub fn push_records(&self) -> Vec<PushRecord> {
        self.push.lock().map(|held| held.1.clone()).unwrap_or_default()
    }

    /// Stops sending to an address, for good: the caller's config follows through the queue.
    pub fn drop_push(&self, endpoint: &str) {
        if let Ok(mut held) = self.push.lock() {
            held.1.retain(|record| record.endpoint != endpoint);
        }
        self.enqueue(Act::PushOff { endpoint: endpoint.to_string() });
    }

    /// Whether `device` may still call the API.
    pub fn has_device(&self, device: &str) -> bool {
        self.devices.lock().is_ok_and(|held| held.iter().any(|d| d.id == device))
    }

    fn lock_of(&self, device: &str) -> Option<LockRecord> {
        let held = self.devices.lock().ok()?;
        held.iter().find(|d| d.id == device)?.lock.clone()
    }

    fn set_lock(&self, device: &str, lock: Option<LockRecord>) {
        if let Ok(mut held) = self.devices.lock()
            && let Some(found) = held.iter_mut().find(|d| d.id == device)
        {
            found.lock = lock.clone();
        }
        self.enqueue(Act::Lock { device: device.to_string(), lock });
    }

    /// The origins that get CORS headers, from `phone.dev_origins`.
    pub fn set_dev_origins(&self, origins: Vec<String>) {
        if let Ok(mut held) = self.dev_origins.lock() {
            *held = origins;
        }
    }

    /// Serves the web build in `root` instead of the embedded page, or the page again with
    /// `None`.
    pub fn set_web(&self, root: Option<PathBuf>) {
        if let Ok(mut held) = self.web.lock() {
            *held = root;
        }
    }

    /// The engine that turns a phone's recordings into words.
    pub fn set_voice(&self, voice: VoiceRecord) {
        if let Ok(mut held) = self.voice.lock() {
            *held = voice;
        }
    }

    fn voice(&self) -> VoiceRecord {
        self.voice.lock().map(|held| held.clone()).unwrap_or_default()
    }

    fn web(&self) -> Option<PathBuf> {
        self.web.lock().ok().and_then(|held| held.clone())
    }

    /// A new pairing code, valid ten minutes. `None` without randomness.
    pub fn start_pairing(&self, now_ms: u64) -> Option<pairing::Code> {
        self.pairing.lock().ok()?.start(now_ms)
    }

    /// The pairing codes still remembered, oldest first, with the device that used each.
    pub fn pairings(&self, now_ms: u64) -> Vec<pairing::Code> {
        self.pairing.lock().map(|mut held| held.codes(now_ms)).unwrap_or_default()
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Closes the listener: no connection is answered after this one.
    pub fn stop(&self, port: u16) {
        self.stopped.store(true, Ordering::Release);
        // `accept` blocks, so a connection of our own wakes it to see the flag.
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], port)),
            Duration::from_millis(500),
        );
    }

    /// Called by the window on every refresh. A poisoned lock means a reader panicked, which
    /// cannot be fixed from here and must not take the window down with it.
    pub fn publish(&self, sessions: Vec<Session>) {
        if let Ok(mut held) = self.sessions.lock() {
            *held = sessions;
        }
    }

    /// Called by the window with the worktrees of every repository it knows.
    pub fn publish_worktrees(&self, worktrees: Vec<Worktree>) {
        if let Ok(mut held) = self.worktrees.lock() {
            *held = worktrees;
        }
    }

    /// Called by the window with every free chat folder.
    pub fn publish_chats(&self, chats: Vec<Chat>) {
        if let Ok(mut held) = self.chats.lock() {
            *held = chats;
        }
    }

    pub fn chats(&self) -> Vec<Chat> {
        self.chats.lock().map(|held| held.clone()).unwrap_or_default()
    }

    /// Called by the window whenever its inbox changes.
    pub fn publish_notices(&self, notices: Vec<Notice>) {
        if let Ok(mut held) = self.notices.lock() {
            *held = notices;
        }
    }

    /// Called by the window with his saved views, in the order he created them.
    pub fn publish_views(&self, views: Vec<View>) {
        if let Ok(mut held) = self.views.lock() {
            *held = views;
        }
    }

    /// Called with the list as the window's sidebar shows it.
    pub fn publish_desktop(&self, groups: Vec<Group>) {
        if let Ok(mut held) = self.desktop.lock() {
            *held = groups;
        }
    }

    /// Called with the session of "Mi computadora", or nothing while there is none.
    pub fn publish_computer(&self, session: Option<String>) {
        if let Ok(mut held) = self.computer.lock() {
            *held = session;
        }
    }

    pub fn publish_helpers(&self, helpers: Vec<(String, Vec<Helper>)>) {
        if let Ok(mut held) = self.helpers.lock() {
            *held = helpers;
        }
    }

    fn helpers(&self) -> Vec<(String, Vec<Helper>)> {
        self.helpers.lock().map(|held| held.clone()).unwrap_or_default()
    }

    /// That session, the one still waiting in the queue included, so a second tap opens it
    /// instead of another.
    fn computer(&self) -> Option<String> {
        let open = self.computer.lock().ok().and_then(|held| held.clone());
        open.or_else(|| {
            let outbox = self.outbox.lock().ok()?;
            outbox.iter().find_map(|act| match act {
                Act::Computer { id, .. } => Some(id.clone()),
                _ => None,
            })
        })
    }

    fn desktop(&self) -> Vec<Group> {
        self.desktop.lock().map(|held| held.clone()).unwrap_or_default()
    }

    /// Wakes every held request, once everything of one publish is in place.
    pub fn published(&self) {
        if let Ok(mut count) = self.pulse.0.lock() {
            *count += 1;
        }
        self.pulse.1.notify_all();
    }

    /// Sleeps until the next publish, or `most`.
    fn until_published(&self, most: Duration) {
        if let Ok(count) = self.pulse.0.lock() {
            let _ = self.pulse.1.wait_timeout(count, most);
        }
    }

    pub fn views(&self) -> Vec<View> {
        self.views.lock().map(|held| held.clone()).unwrap_or_default()
    }

    pub fn notices(&self) -> Vec<Notice> {
        self.notices.lock().map(|held| held.clone()).unwrap_or_default()
    }

    /// Writes down that the phone is reading this terminal, which is what makes the window read it.
    fn watch(&self, session: &str, rows: usize) {
        if let Ok(mut held) = self.watch.lock() {
            *held = Some(Watching { session: session.to_string(), rows, asked_ms: now_ms() });
        }
    }

    fn screen(&self) -> (String, String) {
        self.screen.lock().map(|held| held.clone()).unwrap_or_default()
    }

    /// The terminal the window should be reading, or nothing when the phone stopped asking.
    pub fn watched(&self) -> Option<Watch> {
        let held = self.watch.lock().ok()?;
        let watch = held.as_ref()?;
        (now_ms().saturating_sub(watch.asked_ms) < WATCH_FRESH_MS)
            .then(|| Watch { session: watch.session.clone(), rows: watch.rows })
    }

    /// Called by the window with the text of the terminal the phone is reading.
    pub fn publish_screen(&self, session: String, text: String) {
        if let Ok(mut held) = self.screen.lock() {
            *held = (session, text);
        }
    }

    /// The symbol index of one worktree, from the cache when it is still fresh.
    fn symbols(&self, root: &Path) -> Arc<crate::symbols::Index> {
        let now = now_ms();
        if let Ok(held) = self.index.lock()
            && let Some((cached, built, index)) = held.as_ref()
            && cached == root
            && now.saturating_sub(*built) < INDEX_FRESH_MS
        {
            return index.clone();
        }
        // Built outside the lock: this is thousands of file reads, and a second request for the
        // same worktree may as well wait for its own copy rather than block on this one.
        let files = crate::files::walk(root, 20_000);
        let index = Arc::new(crate::symbols::Index::build(&files));
        if let Ok(mut held) = self.index.lock() {
            *held = Some((root.to_path_buf(), now, index.clone()));
        }
        index
    }

    pub fn worktrees(&self) -> Vec<Worktree> {
        self.worktrees.lock().map(|held| held.clone()).unwrap_or_default()
    }

    pub fn sessions(&self) -> Vec<Session> {
        self.sessions.lock().map(|held| held.clone()).unwrap_or_default()
    }

    fn session(&self, id: &str) -> Option<Session> {
        self.sessions().into_iter().find(|session| session.id == id)
    }

    /// Everything waiting to be applied, in the order it was asked for.
    pub fn take_acts(&self) -> Vec<Act> {
        match self.outbox.lock() {
            Ok(mut outbox) => outbox.drain(..).collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Puts back what could not be applied yet, before anything that arrived meanwhile.
    pub fn requeue(&self, waiting: Vec<Act>) {
        if let Ok(mut outbox) = self.outbox.lock() {
            for act in waiting.into_iter().rev() {
                outbox.push_front(act);
            }
        }
    }

    /// Gives the server the running terminals. Without them the phone changes no agent's mode.
    pub fn set_terminals(&self, terminals: Arc<dyn Terminals>) {
        if let Ok(mut held) = self.terminals.lock() {
            *held = Some(terminals);
        }
    }

    fn terminals(&self) -> Option<Arc<dyn Terminals>> {
        self.terminals.lock().ok().and_then(|held| held.clone())
    }

    /// Whether a key for this session is still waiting to be typed.
    fn typing(&self, id: &str) -> bool {
        self.outbox.lock().is_ok_and(|outbox| {
            outbox.iter().any(|act| matches!(act, Act::Keys { session, .. } if session == id))
        })
    }

    fn enqueue(&self, act: Act) -> bool {
        match self.outbox.lock() {
            Ok(mut outbox) => {
                outbox.push_back(act);
                true
            }
            Err(_) => false,
        }
    }
}

/// Starts the server on its own thread, loopback only.
///
/// Returns the port it got, or the error, so the caller can say so in the log instead of the
/// window failing to open over a port somebody else holds. Refuses an empty token, which is
/// what a failed random source leaves, so no caller can serve the phone unprotected.
pub fn listen(shared: Arc<Shared>, port: u16) -> std::io::Result<u16> {
    if shared.token.trim().is_empty() {
        let why = "no token: the system gave no randomness to make one, so the phone stays off";
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, why));
    }
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(address)?;
    let bound = listener.local_addr()?.port();
    std::thread::Builder::new().name("hangar-phone".into()).spawn(move || {
        for stream in listener.incoming() {
            if shared.stopped.load(Ordering::Acquire) {
                break;
            }
            let Ok(stream) = stream else { continue };
            let shared = shared.clone();
            // A browser opens connections ahead of asking for anything, so one that never
            // speaks must not hold up the next request.
            let _ = std::thread::Builder::new()
                .name("hangar-phone-conn".into())
                .spawn(move || serve_one(&shared, stream));
        }
    })?;
    Ok(bound)
}

fn serve_one(shared: &Shared, mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let reply = match read_request(&stream) {
        Ok(request) => {
            let mut reply = answer(shared, &request);
            if request.gzip {
                reply.compress();
            }
            reply
        }
        Err(_) => Reply::text("400 Bad Request", "no pude leer el pedido"),
    };
    let _ = stream.write_all(&reply.wire());
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
}

/// What the router reads off the wire.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub method: String,
    /// The path with no query string, for example `/api/sessions`.
    pub path: String,
    /// The query string as it arrived, without the `?`.
    pub query: String,
    pub body: String,
    /// The token, from the `X-Hangar-Token` header or the `t` query parameter.
    pub token: Option<String>,
    /// What an unlocked phone was given, from the `X-Hangar-Unlock` header or the `u` query
    /// parameter, which a picture's address carries.
    pub unlock: Option<String>,
    /// The `Origin` header, which decides the CORS headers for `phone.dev_origins`.
    pub origin: Option<String>,
    /// The `Range` header, which a video player sends.
    pub range: Option<String>,
    /// The `If-None-Match` header: the copy the phone already has.
    pub known: Option<String>,
    /// The phone takes a compressed answer (`Accept-Encoding`).
    pub gzip: bool,
}

#[cfg(test)]
impl Request {
    fn get(path: &str) -> Request {
        let (path, query) = split_query(path);
        Request { method: "GET".into(), path, query, ..Request::default() }
    }

    fn with_token(mut self, token: &str) -> Request {
        self.token = Some(token.to_string());
        self
    }
}

impl Request {
    fn param(&self, name: &str) -> Option<String> {
        self.query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| unescape(value))
    }
}

/// Percent decoding, because a path in a query string arrives as `src%2Fmain.rs`.
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        i += 3;
                    }
                    None => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One answer, built in full before anything is written to the socket.
pub struct Reply {
    pub status: &'static str,
    pub kind: &'static str,
    pub body: Vec<u8>,
    /// The `Content-Security-Policy` sent with it; only the page has one.
    pub policy: Option<String>,
    /// `Cache-Control`: `no-store` unless a file of the web build says otherwise.
    pub cache: &'static str,
    /// Any other header, such as CORS or `Service-Worker-Allowed`.
    pub headers: Vec<(&'static str, String)>,
    /// Kept until the answer was sent, for one of the few downloads allowed at once.
    turn: Option<Turn>,
}

/// One place in a count, given back when dropped.
struct Turn(Arc<AtomicUsize>);

impl Turn {
    fn take(count: &Arc<AtomicUsize>, most: usize) -> Option<Turn> {
        let turn = Turn(count.clone());
        (count.fetch_add(1, Ordering::AcqRel) < most).then_some(turn)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Reply {
    fn new(status: &'static str, kind: &'static str, body: Vec<u8>) -> Reply {
        Reply {
            status,
            kind,
            body,
            policy: None,
            cache: "no-store",
            headers: Vec::new(),
            turn: None,
        }
    }

    /// The value of one of the extra headers.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The page, with a fresh nonce on its one script and a policy that runs nothing else: text
    /// an agent wrote that slips past the page's escaping still cannot run, load or send out.
    fn page() -> Reply {
        let nonce = new_token();
        let html = PAGE.replacen("<script>", &format!("<script nonce=\"{nonce}\">"), 1);
        let mut reply = Reply::file("text/html; charset=utf-8", &html);
        reply.policy = Some(format!(
            "default-src 'self'; script-src 'nonce-{nonce}'; style-src 'self' 'unsafe-inline'; \
             img-src 'self' data: blob:; connect-src 'self'; worker-src 'self'; \
             manifest-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; \
             frame-ancestors 'none'"
        ));
        reply
    }

    fn text(status: &'static str, body: &str) -> Reply {
        Reply::new(status, "text/plain; charset=utf-8", body.as_bytes().to_vec())
    }

    fn file(kind: &'static str, body: &str) -> Reply {
        Reply::new("200 OK", kind, body.as_bytes().to_vec())
    }

    fn json(status: &'static str, body: &Value) -> Reply {
        Reply::new(status, "application/json; charset=utf-8", body.to_string().into_bytes())
    }

    /// Compresses the body when it is text long enough to be worth it. A picture or a video is
    /// already compressed, and part of a file must stay the bytes that were asked for.
    fn compress(&mut self) {
        let text = ["text/", "application/json", "application/javascript", "application/manifest"]
            .iter()
            .any(|kind| self.kind.starts_with(kind))
            || matches!(self.kind, "image/svg+xml" | "font/ttf");
        if !text || self.body.len() < MIN_GZIP || !self.status.starts_with("200") {
            return;
        }
        let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(5));
        let Ok(body) = out.write_all(&self.body).and_then(|()| out.finish()) else { return };
        if body.len() < self.body.len() {
            self.body = body;
            self.headers.push(("Content-Encoding", "gzip".into()));
            self.headers.push(("Vary", "Accept-Encoding".into()));
        }
    }

    #[cfg(test)]
    fn as_json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }

    fn wire(&self) -> Vec<u8> {
        let mut head = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: {}\r\nConnection: close\r\n",
            self.status,
            self.kind,
            self.body.len(),
            self.cache
        );
        for (name, value) in &self.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        // A picture is never read as a page, and the token in a picture's address never
        // travels to another site in a `Referer`.
        head.push_str("X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n");
        if let Some(policy) = &self.policy {
            head.push_str(&format!("Content-Security-Policy: {policy}\r\n"));
        }
        head.push_str("\r\n");
        let mut wire = head.into_bytes();
        wire.extend_from_slice(&self.body);
        wire
    }
}

/// The whole server, as a function. Every route is decided here and nothing else touches a socket.
///
/// CORS headers go only to an origin listed in `phone.dev_origins`, which is empty unless he
/// develops the phone app against this server; every other page gets none.
pub fn answer(shared: &Shared, request: &Request) -> Reply {
    let allowed = request.origin.as_deref().filter(|origin| {
        shared.dev_origins.lock().map(|held| held.iter().any(|a| a == origin)).unwrap_or(false)
    });
    if request.method == "OPTIONS" {
        let Some(origin) = allowed else {
            return Reply::text("404 Not Found", "no existe");
        };
        let mut reply = Reply::new("204 No Content", "text/plain; charset=utf-8", Vec::new());
        reply.headers.extend(cors(origin));
        reply.headers.push(("Access-Control-Allow-Methods", "GET, POST, DELETE, OPTIONS".into()));
        let taken = "Content-Type, X-Hangar-Token, X-Hangar-Unlock";
        reply.headers.push(("Access-Control-Allow-Headers", taken.into()));
        reply.headers.push(("Access-Control-Max-Age", "600".into()));
        return reply;
    }
    let mut reply = route(shared, request);
    if let Some(origin) = allowed {
        reply.headers.extend(cors(origin));
    }
    reply
}

fn cors(origin: &str) -> [(&'static str, String); 2] {
    [("Access-Control-Allow-Origin", origin.to_string()), ("Vary", "Origin".to_string())]
}

/// Who a request comes from: the owner's master token, or one paired device.
enum Caller {
    Owner,
    Device(String),
}

fn route(shared: &Shared, request: &Request) -> Reply {
    if !request.path.starts_with("/api/") {
        if request.method == "GET"
            && let Some(root) = shared.web()
        {
            return web_reply(&root, &request.path);
        }
        // The page, its manifest and its icon carry no data, so they are served to whoever
        // asks: the token lives in the link he opens once, not in the HTML.
        return match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/") | ("GET", "/index.html") => Reply::page(),
            ("GET", "/sw.js") => {
                Reply::file("application/javascript; charset=utf-8", SERVICE_WORKER)
            }
            ("GET", "/manifest.webmanifest") => {
                Reply::file("application/manifest+json; charset=utf-8", MANIFEST)
            }
            ("GET", "/icon.svg") => Reply::file("image/svg+xml", ICON),
            _ => Reply::text("404 Not Found", "no existe"),
        };
    }
    // The one route without a token: it is how a phone gets one.
    if request.method == "POST" && request.path == "/api/pair" {
        return pair_reply(shared, request);
    }
    // The header is what the page sends on every call; the query parameter is how the link he
    // opens the first time carries it.
    let offered = request.token.clone().or_else(|| request.param("t")).unwrap_or_default();
    let caller = if same_token(&offered, &shared.token) {
        Caller::Owner
    } else if let Some(device) = device_calling(shared, &offered, now_ms()) {
        Caller::Device(device)
    } else {
        return Reply::json("401 Unauthorized", &json!({"error": "token inválido"}));
    };
    let rest = &request.path["/api/".len()..];
    if !unlocked(shared, &caller, request) && !open_to_locked(&caller, request, rest) {
        return locked_reply();
    }
    match (request.method.as_str(), rest) {
        ("GET", "lock") => lock_state_reply(shared, &caller, request),
        ("POST", "lock") => lock_reply(shared, &caller, request),
        ("POST", "terminals") => terminal_reply(shared, &caller, request),
        ("GET", "sessions") => still_paired(
            shared,
            &caller,
            request,
            when_changed(shared, request, HOLD_STEP, || sessions_reply(shared, request)),
        ),
        ("GET", "worktrees") => {
            Reply::json("200 OK", &json!({"worktrees": worktrees_json(shared)}))
        }
        ("GET", "agents") => helpers_reply(shared, request),
        ("GET", "notices") => notices_reply(shared),
        ("POST", "notices") => notices_act_reply(shared, request),
        ("POST", "sessions") => open_reply(shared, request),
        ("POST", "worktrees") => branch_reply(shared, request),
        ("GET", "chats") => Reply::json("200 OK", &json!({"chats": chats_json(shared)})),
        ("POST", "chats") => new_chat_reply(shared, request),
        ("POST", "chats/open") => open_chat_reply(shared, request),
        ("POST", "computer") => computer_reply(shared, request),
        ("GET", "info") => Reply::json(
            "200 OK",
            &json!({
                "version": env!("CARGO_PKG_VERSION"),
                "api": 1,
                "host": host_name(),
                "dictation": shared.voice().ready(),
            }),
        ),
        ("POST", "dictate") => dictate_reply(shared, request),
        ("GET", "devices") => devices_reply(shared, &caller),
        ("GET", "push") => push_state_reply(shared, request),
        ("POST", "push") => push_reply(shared, &caller, request),
        ("DELETE", rest) if rest.starts_with("devices/") => {
            revoke_reply(shared, &rest["devices/".len()..])
        }
        _ => match session_route(rest) {
            // A shell runs whatever reaches it, so these are typing too when there is no agent.
            Some((id, "say" | "image" | "upload" | "key" | "choose"))
                if request.method == "POST"
                    && shared.session(id).is_some_and(|session| session.about.shell)
                    && !may_type(shared, &caller, request) =>
            {
                no_typing()
            }
            Some((id, "chat")) if request.method == "GET" => {
                // Reading a transcript is what costs, so a held request reads it only when the
                // file or the session moved.
                let seen = std::cell::RefCell::new(None);
                let look = || {
                    let stamp = chat_stamp(shared, id);
                    if stamp.is_some() && *seen.borrow() == stamp {
                        return Fresh::Same(Reply::json("200 OK", &json!({"same": true})));
                    }
                    *seen.borrow_mut() = stamp;
                    chat_reply(shared, id, request)
                };
                let reply = when_changed(shared, request, HOLD_STEP, look);
                still_paired(shared, &caller, request, reply)
            }
            Some((id, "live")) if request.method == "GET" => {
                let drawn = std::cell::Cell::new(None);
                let look = || live_reply(shared, id, request, &drawn);
                let reply = when_changed(shared, request, LIVE_STEP, look);
                still_paired(shared, &caller, request, reply)
            }
            Some((id, "type")) if request.method == "POST" => {
                type_reply(shared, &caller, id, request)
            }
            Some((id, "fit")) if request.method == "POST" => {
                fit_reply(shared, &caller, id, request)
            }
            Some((id, "say")) if request.method == "POST" => say_reply(shared, id, request),
            Some((id, "wake")) if request.method == "POST" => wake_reply(shared, id),
            Some((id, "unread")) if request.method == "POST" => unread_reply(shared, id, request),
            Some((id, "pause")) if request.method == "POST" => pause_reply(shared, id, request),
            Some((id, "image")) if request.method == "POST" => image_reply(shared, id, request),
            Some((id, "upload")) if request.method == "POST" => upload_reply(shared, id, request),
            Some((id, "commands")) if request.method == "GET" => commands_reply(shared, id),
            Some((id, "find")) if request.method == "GET" => find_reply(shared, id, request),
            Some((id, "rename")) if request.method == "POST" => rename_reply(shared, id, request),
            Some((id, "close")) if request.method == "POST" => close_reply(shared, id),
            Some((id, "key")) if request.method == "POST" => key_reply(shared, id, request),
            Some((id, "agent")) if request.method == "GET" => agent_reply(shared, id),
            Some((id, "mode")) if request.method == "POST" => mode_reply(shared, id, request),
            Some((id, "fork")) if request.method == "POST" => fork_reply(shared, id),
            Some((id, "account")) if request.method == "POST" => account_reply(shared, id, request),
            Some((id, "choose")) if request.method == "POST" => choose_reply(shared, id, request),
            Some((id, "evidence")) if request.method == "GET" => evidence_reply(shared, id),
            Some((id, "download")) if request.method == "GET" => {
                download_reply(shared, id, request)
            }
            Some((id, "media")) if request.method == "GET" => media_reply(shared, id, request),
            Some((id, "tree")) if request.method == "GET" => tree_reply(shared, id, request),
            Some((id, "file")) if request.method == "GET" => file_reply(shared, id, request),
            Some((id, "picture")) if request.method == "GET" => picture_reply(shared, id, request),
            Some((id, "save")) if request.method == "POST" => save_reply(shared, id, request),
            Some((id, "define")) if request.method == "GET" => define_reply(shared, id, request),
            Some((id, "screen")) if request.method == "GET" => screen_reply(shared, id, request),
            Some((id, "grep")) if request.method == "GET" => grep_reply(shared, id, request),
            Some((id, "changes")) if request.method == "GET" => changes_reply(shared, id),
            Some((id, "commits")) if request.method == "GET" => commits_reply(shared, id, request),
            Some((id, "patch")) if request.method == "GET" => patch_reply(shared, id, request),
            _ => Reply::text("404 Not Found", "no existe"),
        },
    }
}

/// The device whose token is `offered`, noting when it was last seen at most once a minute.
fn device_calling(shared: &Shared, offered: &str, now: u64) -> Option<String> {
    let seen = {
        let mut held = shared.devices.lock().ok()?;
        let id = pairing::device_of(&held, offered)?.id.clone();
        let device = held.iter_mut().find(|device| device.id == id)?;
        let due = now.saturating_sub(device.last_seen) >= pairing::SEEN_EVERY_MS;
        if due {
            device.last_seen = now;
        }
        (id, due)
    };
    if seen.1 {
        shared.enqueue(Act::Seen { device: seen.0.clone(), at_ms: now });
    }
    Some(seen.0)
}

/// `POST /api/pair`: a pairing code and a name in, a token of the phone's own out.
fn pair_reply(shared: &Shared, request: &Request) -> Reply {
    let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
    let Some(code) = body["code"].as_str() else {
        return Reply::json("400 Bad Request", &json!({"error": "falta el código"}));
    };
    let name = pairing::clean_name(body["name"].as_str().unwrap_or_default());
    let token = new_token();
    let Some(id) = pairing::new_device_id().filter(|_| !token.is_empty()) else {
        let why = "el sistema no dio aleatoriedad para un token";
        return Reply::json("503 Service Unavailable", &json!({"error": why}));
    };
    let now = now_ms();
    let paired = pairing::Paired { device: id.clone(), name: name.clone() };
    let redeemed = match shared.pairing.lock() {
        Ok(mut held) => held.redeem(code, now, paired),
        Err(_) => return Reply::json("500 Internal Server Error", &json!({"error": "error"})),
    };
    match redeemed {
        Ok(()) => {
            let device = DeviceRecord {
                id: id.clone(),
                name,
                token_sha256: pairing::token_hash(&token),
                created: now,
                last_seen: now,
                lock: None,
            };
            if let Ok(mut held) = shared.devices.lock() {
                held.push(device.clone());
            }
            shared.enqueue(Act::Paired { device });
            Reply::json("200 OK", &json!({"token": token, "device": id}))
        }
        Err(Refused::Wrong) => {
            Reply::json("401 Unauthorized", &json!({"error": "código incorrecto"}))
        }
        Err(Refused::Gone) => {
            Reply::json("410 Gone", &json!({"error": "el código ya se usó o venció"}))
        }
        Err(Refused::TooMany) => Reply::json(
            "429 Too Many Requests",
            &json!({"error": "demasiados intentos, esperá un minuto"}),
        ),
    }
}

/// `GET /api/devices`: the paired phones, with the one asking marked `current`.
fn devices_reply(shared: &Shared, caller: &Caller) -> Reply {
    let list: Vec<Value> = shared
        .devices()
        .iter()
        .map(|device| {
            let current = matches!(caller, Caller::Device(id) if *id == device.id);
            json!({
                "id": device.id,
                "name": device.name,
                "created": device.created,
                "last_seen": device.last_seen,
                "current": current,
            })
        })
        .collect();
    Reply::json("200 OK", &Value::Array(list))
}

/// `GET /api/push?endpoint=`: the key to subscribe with, and what that address gets now.
fn push_state_reply(shared: &Shared, request: &Request) -> Reply {
    let endpoint = request.param("endpoint").unwrap_or_default();
    let (key, records) = shared.push.lock().map(|held| held.clone()).unwrap_or_default();
    let mine = records.iter().find(|record| record.endpoint == endpoint);
    Reply::json(
        "200 OK",
        &json!({"key": key, "on": mine.is_some(), "all": mine.is_some_and(|record| record.all)}),
    )
}

/// `POST /api/push`: `{"do": "on"}` with the browser's subscription, `off` or `test`.
fn push_reply(shared: &Shared, caller: &Caller, request: &Request) -> Reply {
    let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
    let text = |name: &str| body[name].as_str().unwrap_or_default().to_string();
    let endpoint = text("endpoint");
    let known = shared.push_records().iter().any(|record| record.endpoint == endpoint);
    match body["do"].as_str() {
        Some("on") => {
            let device = match caller {
                Caller::Device(id) => id.clone(),
                Caller::Owner => String::new(),
            };
            let record = PushRecord {
                endpoint,
                p256dh: text("p256dh"),
                auth: text("auth"),
                device,
                origin: text("origin"),
                all: body["all"].as_bool().unwrap_or(false),
            };
            if !crate::push::valid(&record) {
                let error = json!({"error": "esa suscripción no es de un servicio de avisos"});
                return Reply::json("400 Bad Request", &error);
            }
            if let Ok(mut held) = shared.push.lock() {
                replace_push(&mut held.1, record.clone());
            }
            shared.enqueue(Act::Push { record });
            Reply::json("200 OK", &json!({"on": true}))
        }
        Some("off") => {
            shared.drop_push(&endpoint);
            Reply::json("200 OK", &json!({"on": false}))
        }
        Some("test") if known => {
            let now = now_ms();
            let last = shared.push_tested_ms.swap(now, Ordering::AcqRel);
            if now.saturating_sub(last) < PUSH_TEST_EVERY_MS {
                let error = json!({"error": "ya va uno en camino, esperá unos segundos"});
                return Reply::json("429 Too Many Requests", &error);
            }
            shared.enqueue(Act::PushTest { endpoint });
            Reply::json("200 OK", &json!({"asked": true}))
        }
        Some("test") => {
            let error = json!({"error": "este teléfono no tiene los avisos activados"});
            Reply::json("409 Conflict", &error)
        }
        _ => Reply::json("400 Bad Request", &json!({"error": "pedí `on`, `off` o `test`"})),
    }
}

/// Between two test notices: each one is a request to a push service on its own thread.
const PUSH_TEST_EVERY_MS: u64 = 5_000;

/// The most phones that get notices.
const MAX_PUSH: usize = 20;

/// Puts `record` in the place of the same address or the same device's last one: a browser that
/// subscribes again leaves its old address behind.
pub fn replace_push(records: &mut Vec<PushRecord>, record: PushRecord) {
    records.retain(|held| {
        held.endpoint != record.endpoint
            && (record.device.is_empty() || held.device != record.device)
    });
    records.push(record);
    let extra = records.len().saturating_sub(MAX_PUSH);
    records.drain(..extra);
}

/// `DELETE /api/devices/:id`: any token may disconnect any device, its own included.
fn revoke_reply(shared: &Shared, id: &str) -> Reply {
    if !shared.revoke(id) {
        return Reply::json("404 Not Found", &json!({"error": "no existe ese dispositivo"}));
    }
    shared.enqueue(Act::Revoked { device: id.to_string() });
    Reply::json("200 OK", &json!({"ok": true}))
}

/// This machine's name, for `/api/info`.
pub fn host_name() -> String {
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(unix)]
    let name = {
        let mut buffer = [0u8; 256];
        // SAFETY: the pointer and length describe one live buffer, and the result is read only
        // up to its first zero, which gethostname writes when it succeeds.
        let ok = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } == 0;
        ok.then(|| {
            let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
            String::from_utf8_lossy(&buffer[..end]).into_owned()
        })
    };
    name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "hangar".into())
}

/// The folder of the phone app's web build: `HANGAR_PHONE_WEB`, or `phone-web` beside the
/// running program. `None` when neither is a folder, which serves the embedded page.
pub fn web_root() -> Option<PathBuf> {
    let asked = std::env::var_os("HANGAR_PHONE_WEB").filter(|v| !v.is_empty()).map(PathBuf::from);
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("phone-web")));
    let root = asked.or(beside).filter(|dir| dir.is_dir())?;
    crate::platform::canonicalize(root).ok()
}

/// The biggest file of the web build served; a bundle is a few megabytes.
const MAX_WEB_FILE: u64 = 64 * 1024 * 1024;

/// One file of the web build, with `index.html` for any path that names no file, so the
/// app's own router decides what a deep link shows.
fn web_reply(root: &Path, path: &str) -> Reply {
    let not_found = || Reply::text("404 Not Found", "no existe");
    // `+` is a plus in a path, not a space.
    let path = unescape(&path.replace('+', "%2B"));
    let refused = path.contains(['\\', '\0', ':'])
        || path.starts_with("//")
        || path.split('/').any(|part| part == ".." || part == "." || part.starts_with('.'))
        // `~` is how Windows spells an 8.3 short name, which can name a hidden file without
        // its dot.
        || (cfg!(windows) && path.contains('~'));
    let relative = path.strip_prefix('/').unwrap_or(&path);
    if refused || crate::links::remote(Path::new(relative)) {
        return not_found();
    }
    let mut found = (!relative.is_empty()).then(|| inside(root, relative)).flatten();
    if found.as_ref().is_some_and(|f| f.is_dir()) {
        found = inside(root, &format!("{}/index.html", relative.trim_end_matches('/')));
    }
    let last = relative.rsplit('/').next().unwrap_or_default();
    let file = match found.filter(|f| f.is_file()) {
        Some(file) => file,
        None if last.contains('.') => return not_found(),
        None => match inside(root, "index.html") {
            Some(index) => index,
            None => return not_found(),
        },
    };
    // The request's own spelling was checked above; the file it resolved to is checked too,
    // since another spelling of a name (a short name, a link) can reach a hidden file.
    if hidden_inside(root, &file) {
        return not_found();
    }
    let too_big = std::fs::metadata(&file).map(|m| m.len() > MAX_WEB_FILE).unwrap_or(true);
    let Some(bytes) = (!too_big).then(|| std::fs::read(&file).ok()).flatten() else {
        return not_found();
    };
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let mut reply = Reply::new("200 OK", web_kind(&extension), bytes);
    reply.cache = if relative.starts_with("_expo/static/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    if name == "sw.js" {
        reply.headers.push(("Service-Worker-Allowed", "/".into()));
    }
    if extension == "html" {
        reply.policy = Some(WEB_POLICY.into());
    }
    if extension == "svg" {
        reply.policy = Some(SVG_POLICY.into());
    }
    reply
}

/// The policy of the web build's page. An Expo export loads its scripts from files and inlines
/// none; React Native Web writes its styles into the page, and pictures come as `blob:` or
/// `data:` addresses.
const WEB_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; \
    media-src 'self' blob:; connect-src 'self'; worker-src 'self' blob:; manifest-src 'self'; \
    object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

/// An SVG opened on its own is a document that could run script; this one runs nothing.
const SVG_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

/// Whether `file`, a resolved path, has a part starting with `.` below `root`. Both sides are
/// resolved again, so a short or linked spelling of either compares as the real name.
fn hidden_inside(root: &Path, file: &Path) -> bool {
    let (Ok(base), Ok(real)) =
        (crate::platform::canonicalize(root), crate::platform::canonicalize(file))
    else {
        return true;
    };
    match real.strip_prefix(&base) {
        Ok(below) => {
            below.components().any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
        }
        Err(_) => true,
    }
}

/// The `Content-Type` of a file of the web build, by its extension.
fn web_kind(extension: &str) -> &'static str {
    match extension {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "webmanifest" => "application/manifest+json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// `sessions/<id>/<action>` split into the id and the action.
fn session_route(rest: &str) -> Option<(&str, &str)> {
    let rest = rest.strip_prefix("sessions/")?;
    let (id, action) = rest.split_once('/')?;
    (!id.is_empty() && !action.contains('/')).then_some((id, action))
}

/// How long a request may be held, under the 30 s after which proxies give up on one.
const MAX_WAIT_S: u64 = 20;

/// The longest a held request sleeps between looks. A transcript grows without a publish.
const HOLD_STEP: Duration = Duration::from_millis(300);

/// The same for a terminal, where what he types must show at once.
const LIVE_STEP: Duration = Duration::from_millis(50);

/// Requests held at once; past this one is answered straight away, as without `?wait=`.
const MAX_HOLDING: usize = 16;

/// An answer that may be what the phone already has.
enum Fresh {
    Changed(Reply),
    Same(Reply),
}

/// Answers at once when the phone's copy (`?known=`) is old. When it is current and the phone
/// asked to `?wait=`, holds the request until something changes, so news reaches the phone when
/// it happens and not at its next poll.
fn when_changed(
    shared: &Shared,
    request: &Request,
    step: Duration,
    look: impl Fn() -> Fresh,
) -> Reply {
    let same = match look() {
        Fresh::Changed(reply) => return reply,
        Fresh::Same(reply) => reply,
    };
    let wait = request.param("wait").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    if wait == 0 {
        return same;
    }
    if shared.holding.fetch_add(1, Ordering::AcqRel) >= MAX_HOLDING {
        shared.holding.fetch_sub(1, Ordering::AcqRel);
        return same;
    }
    let until = Instant::now() + Duration::from_secs(wait.min(MAX_WAIT_S));
    let reply = loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || shared.stopped.load(Ordering::Acquire) {
            break same;
        }
        shared.until_published(left.min(step));
        if let Fresh::Changed(reply) = look() {
            break reply;
        }
    };
    shared.holding.fetch_sub(1, Ordering::AcqRel);
    reply
}

/// `reply`, unless the phone that asked was disconnected or closed its lock while its request
/// was held.
fn still_paired(shared: &Shared, caller: &Caller, request: &Request, reply: Reply) -> Reply {
    match caller {
        Caller::Device(id) if !shared.has_device(id) => {
            Reply::json("401 Unauthorized", &json!({"error": "token inválido"}))
        }
        _ if !unlocked(shared, caller, request) => locked_reply(),
        _ => reply,
    }
}

/// Whether this phone may go on: it asks for no Face ID, or it already gave it.
fn unlocked(shared: &Shared, caller: &Caller, request: &Request) -> bool {
    match caller {
        Caller::Device(id) => shared.lock_of(id).is_none() || granted(shared, id, request),
        Caller::Owner => true,
    }
}

fn granted(shared: &Shared, device: &str, request: &Request) -> bool {
    let offered = request.unlock.clone().or_else(|| request.param("u")).unwrap_or_default();
    shared.unlocks.lock().is_ok_and(|held| held.is_open(device, &offered, now_ms()))
}

/// What a locked phone may still ask: to be unlocked, and to be forgotten.
fn open_to_locked(caller: &Caller, request: &Request, rest: &str) -> bool {
    let itself = |id: &String| request.method == "DELETE" && rest == format!("devices/{id}");
    rest == "lock" || matches!(caller, Caller::Device(id) if itself(id))
}

fn locked_reply() -> Reply {
    Reply::json("423 Locked", &json!({"error": "Hangar está bloqueado en este teléfono"}))
}

/// Whether this phone may type anything in a terminal, which is as much as sitting at the
/// computer: only a paired one, with its lock on and open.
fn may_type(shared: &Shared, caller: &Caller, request: &Request) -> bool {
    matches!(caller, Caller::Device(id) if shared.lock_of(id).is_some() && granted(shared, id, request))
}

fn no_typing() -> Reply {
    let why = "para escribir en la terminal activá Face ID en Ajustes";
    Reply::json("403 Forbidden", &json!({"error": why}))
}

/// `GET /api/lock`: whether this phone asks for Face ID, and with which key.
fn lock_state_reply(shared: &Shared, caller: &Caller, request: &Request) -> Reply {
    let lock = match caller {
        Caller::Device(id) => shared.lock_of(id),
        Caller::Owner => None,
    };
    Reply::json(
        "200 OK",
        &json!({
            "on": lock.is_some(),
            "unlocked": unlocked(shared, caller, request),
            "credential": lock.map(|lock| lock.credential),
        }),
    )
}

/// `POST /api/lock`: `challenge`, `on`, `open`, `close` and `off`; see [`crate::unlock`].
fn lock_reply(shared: &Shared, caller: &Caller, request: &Request) -> Reply {
    let Caller::Device(device) = caller else {
        let why = "este teléfono entró con el enlace viejo: emparejalo de nuevo con un código";
        return Reply::json("403 Forbidden", &json!({"error": why}));
    };
    let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
    let text = |name: &str| body[name].as_str().unwrap_or_default();
    let answer = unlock::Answer {
        credential: text("credential"),
        client_data: text("clientData"),
        auth_data: text("authData"),
        signature: text("signature"),
    };
    let now = now_ms();
    let Ok(mut unlocks) = shared.unlocks.lock() else {
        return Reply::json("500 Internal Server Error", &json!({"error": "error"}));
    };
    let refused = || {
        let why = "no pude comprobar que sos vos, probá de nuevo";
        Reply::json("403 Forbidden", &json!({"error": why}))
    };
    let lock = shared.lock_of(device);
    let offered = request.unlock.clone().unwrap_or_default();
    let open = lock.is_none() || unlocks.is_open(device, &offered, now);
    match (text("do"), lock) {
        ("challenge", _) => match unlocks.challenge(device, now) {
            Some(word) => Reply::json("200 OK", &json!({"challenge": word, "device": device})),
            None => {
                let why = "el sistema no dio aleatoriedad para la pregunta";
                Reply::json("503 Service Unavailable", &json!({"error": why}))
            }
        },
        // Changing the key or taking it away needs the one there is.
        ("on" | "off", _) if !open => locked_reply(),
        ("on", _) => {
            let page = request.origin.as_deref().unwrap_or_default();
            match unlock::made(&answer, page) {
                Some((record, challenge)) if unlocks.answered(device, &challenge, now) => {
                    unlocks.close(device);
                    shared.set_lock(device, Some(record));
                    Reply::json("200 OK", &json!({"grant": unlocks.grant(device, now)}))
                }
                _ => refused(),
            }
        }
        ("open", Some(lock)) => match unlock::signed(&lock, &answer) {
            Some(challenge) if unlocks.answered(device, &challenge, now) => {
                Reply::json("200 OK", &json!({"grant": unlocks.grant(device, now)}))
            }
            _ => refused(),
        },
        ("close", _) => {
            unlocks.close(device);
            Reply::json("200 OK", &json!({"unlocked": false}))
        }
        ("off", _) => {
            unlocks.close(device);
            shared.set_lock(device, None);
            Reply::json("200 OK", &json!({"on": false}))
        }
        _ => Reply::json("400 Bad Request", &json!({"error": "pedido desconocido"})),
    }
}

/// Output this recent may still be followed by more in the same millisecond, so it is read
/// again.
const SETTLED_MS: u64 = 200;

/// The session's terminal as it is drawn. `drawn` keeps the moment of the last look, so a held
/// request reads the grid again only after the program wrote something.
fn live_reply(
    shared: &Shared,
    id: &str,
    request: &Request,
    drawn: &std::cell::Cell<Option<u64>>,
) -> Fresh {
    let Some(session) = shared.session(id) else {
        let error = json!({"error": "no hay una sesión con ese id"});
        return Fresh::Changed(Reply::json("404 Not Found", &error));
    };
    let same = || Fresh::Same(Reply::json("200 OK", &json!({"same": true})));
    let terminals = shared.terminals();
    let stamp = terminals.as_ref().and_then(|terminals| terminals.stamp(&session.id));
    if let Some(wrote) = stamp
        && drawn.get() == stamp
        && now_ms().saturating_sub(wrote) > SETTLED_MS
    {
        return same();
    }
    drawn.set(stamp);
    let rows = request.param("n").and_then(|n| n.parse::<usize>().ok()).unwrap_or(200);
    let rows = rows.clamp(20, MAX_LIVE_ROWS);
    let screen = terminals.and_then(|terminals| terminals.drawn(&session.id, rows));
    let mut body = screen.as_ref().map_or_else(|| json!({"lines": []}), Drawn::json);
    body["asleep"] = Value::Bool(screen.is_none());
    body["shell"] = Value::Bool(session.about.shell);
    let version = fingerprint(&body);
    if request.param("known").as_deref() == Some(version.as_str()) {
        return same();
    }
    body["version"] = Value::String(version);
    Fresh::Changed(Reply::json("200 OK", &body))
}

/// `POST /api/sessions/:id/type`: the text as it is, with Enter where a line ends.
fn type_reply(shared: &Shared, caller: &Caller, id: &str, request: &Request) -> Reply {
    if !may_type(shared, caller, request) {
        return no_typing();
    }
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
    let text = body["text"].as_str().unwrap_or_default().replace("\r\n", "\r").replace('\n', "\r");
    if text.is_empty() {
        return Reply::json("400 Bad Request", &json!({"error": "no hay nada que escribir"}));
    }
    let typed = shared.terminals().is_some_and(|t| t.write(&session.id, text.as_bytes()));
    if !typed {
        return Reply::json("409 Conflict", &json!({"error": "la terminal no está corriendo"}));
    }
    Reply::json("200 OK", &json!({"typed": true}))
}

/// `POST /api/sessions/:id/fit`: an empty terminal at the size of the phone's screen.
fn fit_reply(shared: &Shared, caller: &Caller, id: &str, request: &Request) -> Reply {
    if !may_type(shared, caller, request) {
        return no_typing();
    }
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
    let size = |name: &str, most: u64| body[name].as_u64().filter(|n| (10..=most).contains(n));
    let (Some(cols), Some(rows)) = (size("cols", 400), size("rows", 200)) else {
        return Reply::json("400 Bad Request", &json!({"error": "medida inválida"}));
    };
    let fitted = session.about.shell
        && shared.terminals().is_some_and(|t| t.fit(&session.id, cols as u16, rows as u16));
    Reply::json("200 OK", &json!({"fitted": fitted}))
}

/// `POST /api/terminals`: an empty terminal in a session's folder, or in the home folder.
fn terminal_reply(shared: &Shared, caller: &Caller, request: &Request) -> Reply {
    if !may_type(shared, caller, request) {
        return no_typing();
    }
    let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
    let folder = match body["session"].as_str() {
        Some(id) => match shared.session(id) {
            Some(session) => session.cwd,
            None => {
                let error = json!({"error": "no hay una sesión con ese id"});
                return Reply::json("404 Not Found", &error);
            }
        },
        None => crate::config::home(),
    };
    let made = crate::ids::new_id();
    shared.enqueue(Act::Terminal { id: made.clone(), folder });
    Reply::json("200 OK", &json!({"session": made}))
}

/// The list, its views and the bell's count. The version leaves out what moves on its own, the
/// idle times and each terminal's tail, or every look would be a change.
fn sessions_reply(shared: &Shared, request: &Request) -> Fresh {
    let mut body = json!({
        "sessions": sessions_json(shared),
        "notices": shared.notices().iter().filter(|notice| !notice.read).count(),
        "views": views_json(&shared.views()),
        "desktop": groups_json(&shared.desktop()),
        "computer": shared.computer(),
    });
    let mut steady = body.clone();
    for session in steady["sessions"].as_array_mut().into_iter().flatten() {
        for moving in ["idleMs", "quietMs", "screen"] {
            session[moving] = Value::Null;
        }
    }
    let version = fingerprint(&steady);
    if request.param("known").as_deref() == Some(version.as_str()) {
        return Fresh::Same(Reply::json("200 OK", &json!({"same": true, "version": version})));
    }
    body["version"] = Value::String(version);
    Fresh::Changed(Reply::json("200 OK", &body))
}

fn groups_json(groups: &[Group]) -> Vec<Value> {
    groups.iter().map(|group| json!({"title": group.title, "ids": group.ids})).collect()
}

fn sessions_json(shared: &Shared) -> Vec<Value> {
    let (helpers, now) = (shared.helpers(), now_ms());
    shared
        .sessions()
        .iter()
        .map(|session| {
            json!({
                "id": session.id,
                "title": session.title,
                "project": session.project,
                "branch": session.branch,
                "state": session.state,
                "unread": session.unread,
                "asleep": session.asleep,
                "idleMs": session.idle_ms,
                "hasChat": session.claude_session.is_some(),
                "shell": session.about.shell,
                "cwd": session.cwd.to_string_lossy(),
                "screen": session.screen,
                "account": session.account,
                "main": session.main,
                "waiting": session.waiting,
                "waitingRank": session.waiting_rank,
                "inHand": session.in_hand,
                "quietMs": session.quiet_ms,
                "pr": session.pr.as_ref().map(pr_json),
                "links": links_json(&session.links),
                "question": question_json(session),
                "need": session.about.need,
                "line": session.about.line,
                "model": session.about.model,
                "context": session.about.context,
                "agents": helpers_at_work(&helpers, &session.id, now),
            })
        })
        .collect()
}

/// How many subagents of a session work, since when, and how many of them are quiet. Nothing
/// when none does. What moves all the time is left out: this is in every version of the list.
fn helpers_at_work(helpers: &[(String, Vec<Helper>)], session: &str, now_ms: u64) -> Option<Value> {
    let (_, mine) = helpers.iter().find(|(id, _)| id == session)?;
    let working: Vec<&Helper> = mine.iter().filter(|h| h.running()).collect();
    let since = working.iter().map(|h| h.started_ms).min()?;
    let quiet = working.iter().filter(|h| h.quiet(now_ms)).count();
    Some(json!({"running": working.len(), "sinceMs": since, "quiet": quiet}))
}

/// `GET /api/agents`: the subagents at work and the last ones to end, of every session or of
/// the one in `?session=`. `nowMs` is this computer's clock, which the ages are counted from.
fn helpers_reply(shared: &Shared, request: &Request) -> Reply {
    let only = request.param("session");
    let now = now_ms();
    let agents: Vec<Value> = shared
        .helpers()
        .iter()
        .filter(|(session, _)| only.as_ref().is_none_or(|only| only == session))
        .flat_map(|(session, mine)| mine.iter().map(move |helper| (session, helper)))
        .map(|(session, helper)| {
            json!({
                "session": session,
                "id": helper.id,
                "name": helper.name,
                "kind": helper.kind,
                "state": helper.state,
                "doing": helper.doing,
                "tools": helper.tools,
                "startedMs": helper.started_ms,
                "lastMs": helper.last_ms,
                "parent": helper.parent,
                "waiting": helper.waiting,
                "quiet": helper.quiet(now),
            })
        })
        .collect();
    Reply::json("200 OK", &json!({"nowMs": now, "agents": agents}))
}

fn pr_json(pr: &Pr) -> Value {
    json!({
        "number": pr.number,
        "state": pr.state,
        "label": pr.label,
        "url": pr.url,
        "title": pr.title,
        "review": pr.review,
        "checks": {
            "passing": pr.checks.passing,
            "failing": pr.checks.failing,
            "running": pr.checks.running,
            "failed": pr.checks.failed,
        },
    })
}

/// The numbered question on its terminal. The account question has its own answers.
fn question_of(session: &Session) -> Option<crate::choices::Question> {
    let asks = session.state == "needs-you" && !session.account && !session.asleep;
    asks.then(|| crate::choices::question(&session.screen)).flatten()
}

fn question_json(session: &Session) -> Option<Value> {
    question_of(session).map(|asked| {
        let options: Vec<Value> = asked
            .options
            .iter()
            .map(|option| json!({"digit": option.digit, "label": option.label}))
            .collect();
        json!({"text": asked.text, "options": options})
    })
}

fn views_json(views: &[View]) -> Vec<Value> {
    views
        .iter()
        .map(|view| {
            json!({
                "name": view.name,
                "states": view.states,
                "unread": view.unread,
                "project": view.project,
                "hideMain": view.hide_main,
                "hideDetached": view.hide_detached,
                "groups": groups_json(&view.groups),
            })
        })
        .collect()
}

fn links_json(links: &[Link]) -> Vec<Value> {
    links.iter().map(|link| json!({"label": link.label, "url": link.url})).collect()
}

fn worktrees_json(shared: &Shared) -> Vec<Value> {
    shared
        .worktrees()
        .iter()
        .map(|tree| {
            json!({
                "repo": tree.repo,
                "repoPath": tree.repo_path.to_string_lossy(),
                "dir": tree.dir,
                "branch": tree.branch,
                "path": tree.path.to_string_lossy(),
                "main": tree.main,
                "taken": tree.taken,
            })
        })
        .collect()
}

fn chats_json(shared: &Shared) -> Vec<Value> {
    shared
        .chats()
        .iter()
        .map(|chat| {
            json!({
                "name": chat.name,
                "title": chat.title,
                "path": chat.path.to_string_lossy(),
                "taken": chat.taken,
            })
        })
        .collect()
}

/// Creates a free chat, as "Nuevo chat libre" does on the desktop.
///
/// Only the name travels: the window turns it into a folder under its own chats folder, so the
/// phone never names a path. A taken name is refused here so the phone hears why at once.
fn new_chat_reply(shared: &Shared, request: &Request) -> Reply {
    let name = serde_json::from_str::<Value>(&request.body)
        .ok()
        .and_then(|body| body["name"].as_str().map(|n| n.trim().to_string()))
        .unwrap_or_default();
    let Some(folder) = crate::chats::slug(&name) else {
        return Reply::json("400 Bad Request", &json!({"error": "falta un nombre con letras"}));
    };
    if shared.chats().iter().any(|chat| chat.name == folder) {
        return Reply::json("409 Conflict", &json!({"error": "ya existe un chat con ese nombre"}));
    }
    if !shared.enqueue(Act::NewChat { name: name.clone(), prompt: first_message(request) }) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json("200 OK", &json!({"creating": name, "asked": asked_for(request)}))
}

/// What the new session is asked to do, sent once its agent can read it.
fn first_message(request: &Request) -> String {
    let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
    body["prompt"].as_str().unwrap_or_default().trim().to_string()
}

/// Tells the phone its first message is on its way, which a Hangar from before it cannot say.
fn asked_for(request: &Request) -> bool {
    !first_message(request).is_empty()
}

/// Opens an existing free chat. Like a worktree, it has to be one the window published.
fn open_chat_reply(shared: &Shared, request: &Request) -> Reply {
    let asked = serde_json::from_str::<Value>(&request.body)
        .ok()
        .and_then(|body| body["path"].as_str().map(str::to_string))
        .unwrap_or_default();
    let Some(chat) = shared.chats().into_iter().find(|c| c.path.to_string_lossy() == asked) else {
        return Reply::json("404 Not Found", &json!({"error": "ese chat no está en la lista"}));
    };
    if !shared.enqueue(Act::OpenChat { path: chat.path.clone() }) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json("200 OK", &json!({"opening": chat.path.to_string_lossy()}))
}

/// Opens a session on a worktree, the same as `+ sesión` on the desktop.
///
/// The path has to be one the window published. A request that names any other directory is
/// refused here: this route starts a shell, and the phone does not get to choose where.
fn open_reply(shared: &Shared, request: &Request) -> Reply {
    let asked = serde_json::from_str::<Value>(&request.body)
        .ok()
        .and_then(|body| body["worktree"].as_str().map(str::to_string))
        .unwrap_or_default();
    let Some(tree) = shared.worktrees().into_iter().find(|t| t.path.to_string_lossy() == asked)
    else {
        return Reply::json("404 Not Found", &json!({"error": "ese worktree no está en la lista"}));
    };
    if !shared.enqueue(Act::Open { worktree: tree.path.clone(), prompt: first_message(request) }) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json(
        "200 OK",
        &json!({"opening": tree.path.to_string_lossy(), "asked": asked_for(request)}),
    )
}

/// What the agent of the home folder is told about files, with his first message.
const COMPUTER_FILES: &str = "(Te escribo desde el teléfono. Cuando te pida un archivo, \
escribí su ruta completa en la respuesta: Hangar me lo ofrece para descargar.)";

/// `POST /api/computer`: "Mi computadora", the one session in the home folder. Answers with its
/// id, whether it was open or this opens it, and the message goes to it either way.
fn computer_reply(shared: &Shared, request: &Request) -> Reply {
    let prompt = first_message(request);
    let asked = !prompt.is_empty();
    if let Some(id) = shared.computer() {
        if asked {
            let say = Say { session: id.clone(), text: prompt, not_before_ms: 0 };
            shared.enqueue(Act::Say(say));
        }
        return Reply::json("200 OK", &json!({"session": id, "asked": asked}));
    }
    let id = crate::ids::new_id();
    let prompt = if asked { format!("{prompt}\n\n{COMPUTER_FILES}") } else { prompt };
    if !shared.enqueue(Act::Computer { id: id.clone(), prompt }) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json("200 OK", &json!({"session": id, "asked": asked}))
}

/// Creates a worktree on a new branch and opens a session on it, as `+ worktree` does.
///
/// Like opening a session, the repository has to be one the window published: this ends in
/// `git worktree add`, and the phone does not get to name the directory it runs in.
fn branch_reply(shared: &Shared, request: &Request) -> Reply {
    let Ok(body) = serde_json::from_str::<Value>(&request.body) else {
        return Reply::json("400 Bad Request", &json!({"error": "el cuerpo no es json"}));
    };
    let repo = body["repo"].as_str().unwrap_or_default().to_string();
    let branch = body["branch"].as_str().unwrap_or_default().trim().to_string();
    if branch.is_empty() {
        return Reply::json("400 Bad Request", &json!({"error": "falta el nombre de la rama"}));
    }
    // git itself would refuse most of these, but a branch name is about to become a path.
    if branch.starts_with('-') || branch.contains("..") || branch.contains(char::is_whitespace) {
        return Reply::json("400 Bad Request", &json!({"error": "ese nombre de rama no sirve"}));
    }
    let Some(tree) = shared.worktrees().into_iter().find(|t| t.repo_path.to_string_lossy() == repo)
    else {
        return Reply::json("404 Not Found", &json!({"error": "ese repo no está en la lista"}));
    };
    if !shared.enqueue(Act::Branch {
        repo: tree.repo_path.clone(),
        branch: branch.clone(),
        prompt: first_message(request),
    }) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json(
        "200 OK",
        &json!({"creating": branch, "repo": tree.repo, "asked": asked_for(request)}),
    )
}

/// The notifications panel: the same fifty lines the desktop keeps, newest first.
fn notices_reply(shared: &Shared) -> Reply {
    let notices = shared.notices();
    let items: Vec<Value> = notices
        .iter()
        .map(|notice| {
            json!({
                "session": notice.session,
                "summary": notice.summary,
                "project": notice.project,
                "state": notice.state,
                "atMs": notice.at_ms,
                "read": notice.read,
            })
        })
        .collect();
    Reply::json(
        "200 OK",
        &json!({
            "notices": items,
            "unread": notices.iter().filter(|notice| !notice.read).count(),
        }),
    )
}

/// What the panel's buttons do: mark everything read, or empty it.
fn notices_act_reply(shared: &Shared, request: &Request) -> Reply {
    let Ok(body) = serde_json::from_str::<Value>(&request.body) else {
        return Reply::json("400 Bad Request", &json!({"error": "el cuerpo no es json"}));
    };
    let act = match body["do"].as_str() {
        Some("read") => Act::ReadNotices,
        Some("clear") => Act::ClearNotices,
        _ => {
            return Reply::json("400 Bad Request", &json!({"error": "pedí `read` o `clear`"}));
        }
    };
    if !shared.enqueue(act) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json("200 OK", &json!({"asked": body["do"]}))
}

/// What a conversation's answer is made from: the session, and its transcript's size and time.
fn chat_stamp(shared: &Shared, id: &str) -> Option<(String, Option<(u64, SystemTime)>)> {
    let session = shared.session(id)?;
    let file = session
        .claude_session
        .as_deref()
        .and_then(|claude| chat::transcript(claude, &session.cwd))
        .and_then(|path| std::fs::metadata(path).ok())
        .and_then(|file| Some((file.len(), file.modified().ok()?)));
    Some((chat_head(&session).to_string(), file))
}

/// What a conversation's answer says of its session, before the turns.
fn chat_head(session: &Session) -> Value {
    json!({
        "id": session.id,
        "title": session.title,
        "project": session.project,
        "branch": session.branch,
        "state": session.state,
        "asleep": session.asleep,
        // What the terminal is showing, for the prompts that never reach a transcript: which
        // account to use, or a permission question.
        "screen": session.screen,
        "account": session.account,
        "links": links_json(&session.links),
        "pr": session.pr.as_ref().map(pr_json),
        "question": question_json(session),
    })
}

fn chat_reply(shared: &Shared, id: &str, request: &Request) -> Fresh {
    let Some(session) = shared.session(id) else {
        let error = json!({"error": "no hay una sesión con ese id"});
        return Fresh::Changed(Reply::json("404 Not Found", &error));
    };
    let keep = request
        .param("n")
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(DEFAULT_TURNS)
        .clamp(1, MAX_TURNS);
    let head = chat_head(&session);
    let Some(claude) = session.claude_session.as_deref() else {
        return unchanged_or(
            with_turns(&head, Vec::new(), "esta sesión todavía no reportó su id de Claude Code"),
            request.param("known").as_deref(),
        );
    };
    let Some(path) = chat::transcript(claude, &session.cwd) else {
        // A new session has its id before Claude Code writes the file at the first prompt.
        let note = crate::control::missing_transcript_note(&session.id, crate::ids::now_ms());
        return unchanged_or(
            with_turns(&head, Vec::new(), note),
            request.param("known").as_deref(),
        );
    };
    let body = match chat::read_with_ends(&path, keep) {
        Ok(turns) => with_turns(&head, turns_json(&turns), ""),
        Err(e) => with_turns(&head, Vec::new(), &format!("no pude leer la transcripción: {e}")),
    };
    unchanged_or(body, request.param("known").as_deref())
}

/// The conversation, or only its fingerprint when the phone already holds this exact version.
///
/// The phone asks every two seconds while an agent works, and most answers are the same 60
/// turns again. Sending the fingerprint back instead saves the transfer over mobile data and
/// the parse on the phone.
fn unchanged_or(mut body: Value, known: Option<&str>) -> Fresh {
    let version = fingerprint(&body);
    if known == Some(version.as_str()) {
        return Fresh::Same(Reply::json("200 OK", &json!({"same": true, "version": version})));
    }
    if let Some(map) = body.as_object_mut() {
        map.insert("version".into(), Value::String(version));
    }
    Fresh::Changed(Reply::json("200 OK", &body))
}

fn fingerprint(body: &Value) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    body.to_string().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn with_turns(head: &Value, turns: Vec<Value>, note: &str) -> Value {
    let mut body = head.clone();
    if let Some(map) = body.as_object_mut() {
        map.insert("turns".into(), Value::Array(turns));
        map.insert("note".into(), Value::String(note.to_string()));
    }
    body
}

fn turns_json(turns: &[(chat::Turn, Option<chat::Ended>)]) -> Vec<Value> {
    turns
        .iter()
        .map(|(turn, ended)| {
            let mut said = json!({
                "who": match turn.speaker { Speaker::User => "user", Speaker::Agent => "agent" },
                "at": turn.at,
                "text": turn.text,
                "steps": turn.steps.iter().map(step_json).collect::<Vec<Value>>(),
            });
            if let Some(ended) = ended {
                said["notice"] = json!({"title": ended.title, "failed": ended.failed});
            }
            said
        })
        .collect()
}

/// One step of a turn: what the agent thought, or a tool with its arguments and its answer.
///
/// `chat.rs` already clipped every one of these, so what travels is bounded even when the
/// tool read a whole file.
fn step_json(step: &chat::Step) -> Value {
    match step {
        chat::Step::Thinking(thought) => json!({"kind": "thinking", "text": thought}),
        chat::Step::Tool(tool) => json!({
            "kind": "tool",
            "name": tool.name,
            "summary": tool.summary,
            "input": tool.input,
            "result": tool.result,
            "failed": tool.failed,
        }),
    }
}

fn say_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let text = serde_json::from_str::<Value>(&request.body)
        .ok()
        .and_then(|body| body["text"].as_str().map(str::to_string))
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Reply::json("400 Bad Request", &json!({"error": "no hay nada que enviar"}));
    }
    // A sleeping session has no agent, only a shell waiting to be started, and typing a message
    // into a bash prompt runs it as a command. So it is woken first and the message waits.
    let waking = session.asleep;
    let say = Say { session: session.id, text, not_before_ms: 0 };
    if !shared.enqueue(Act::Say(say)) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json("200 OK", &json!({"sent": !waking, "waking": waking}))
}

/// How many hits a search from the phone brings back. More than this is a search to narrow.
const MAX_HITS: usize = 120;

/// A file whose name says it holds a secret, which this server will not read.
///
/// The conversations already live on this machine, but a key does not become his to carry
/// around because the page is behind a token: these are never served, by name, whoever asks.
pub(crate) fn is_secret(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == ".env" || lower.starts_with(".env.") {
        return !lower.ends_with(".example") && !lower.ends_with(".sample");
    }
    lower.ends_with(".env")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.ends_with(".p12")
        || lower.ends_with(".keystore")
        || lower.starts_with("id_rsa")
        || lower.starts_with("id_ed25519")
        || lower.starts_with("id_ecdsa")
        || lower.starts_with("id_dsa")
        || [".pfx", ".jks", ".ppk", ".kdbx"].iter().any(|end| lower.ends_with(end))
        || SECRET_NAMES.contains(&lower.as_str())
}

/// Names that say secret by themselves. The last ones are where a browser keeps passwords and
/// open sessions.
const SECRET_NAMES: &[&str] = &[
    ".netrc",
    "_netrc",
    ".npmrc",
    ".pypirc",
    ".pgpass",
    ".git-credentials",
    "credentials",
    "credentials.json",
    ".credentials.json",
    ".claude.json",
    ".envrc",
    "auth.json",
    "credentials.toml",
    "credentials.db",
    "access_tokens.db",
    "application_default_credentials.json",
    "login data",
    "cookies",
    "logins.json",
    "key4.db",
    "cookies.sqlite",
];

/// Folders whose files are all kept back, whatever their names.
const SECRET_FOLDERS: &[&str] = &[".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker"];

/// [`is_secret`] for a whole path: also everything in the folders that hold keys, and Hangar's
/// own settings, which hold the token of this server.
pub(crate) fn holds_secrets(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    let parts: Vec<String> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    let github = parts.windows(2).any(|pair| pair[0] == ".config" && pair[1] == "gh")
        || parts.iter().any(|part| part == "github cli");
    let kept = github || parts.iter().any(|part| SECRET_FOLDERS.contains(&part.as_str()));
    let hangar = crate::platform::canonicalize(crate::config::config_dir());
    kept || is_secret(&name) || hangar.is_ok_and(|dir| path.starts_with(dir))
}

/// Whether a session works in the whole home folder, where searching every file would take
/// minutes and his agent does it better.
fn is_home(root: &Path) -> bool {
    crate::platform::canonicalize(crate::config::home()).is_ok_and(|home| home == root)
}

const NO_HOME_SEARCH: &str = "en la carpeta personal no se busca desde acá: pedíselo al agente";

/// Where a request points inside the session's worktree, or nothing when it points outside it.
///
/// Both sides are resolved through the file system before they are compared, so a symbolic
/// link or a `..` cannot walk out of the worktree, which is the whole point of the check.
fn inside(root: &Path, asked: &str) -> Option<PathBuf> {
    // On Windows the whole paths Hangar's own pages name start with a drive, not a slash, and
    // `join` would walk to them; the check below still refuses the ones outside.
    let asked = asked.trim_start_matches('/');
    let joined = if asked.is_empty() { root.to_path_buf() } else { root.join(asked) };
    let real = crate::platform::canonicalize(&joined).ok()?;
    let base = crate::platform::canonicalize(root).ok()?;
    real.starts_with(&base).then_some(real)
}

/// What the worktree holds at a path: the folders and files, as the desktop's tree shows them.
fn tree_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let asked = request.param("path").unwrap_or_default();
    let Some(dir) = inside(&session.cwd, &asked) else {
        return Reply::json("404 Not Found", &json!({"error": "esa ruta no está en el worktree"}));
    };
    if !dir.is_dir() {
        return Reply::json("400 Bad Request", &json!({"error": "eso no es una carpeta"}));
    }
    let root = crate::platform::canonicalize(&session.cwd).unwrap_or_else(|_| session.cwd.clone());
    let changed = crate::files::changes(&root);
    let marks = crate::files::change_marks(&dir, &changed);
    let entries: Vec<Value> = crate::files::read_dir(&dir)
        .iter()
        .map(|entry| {
            let change = marks.get(&entry.path).or_else(|| changed.get(&entry.path));
            json!({
                "name": entry.name,
                "dir": entry.is_dir,
                "path": web_path(entry.path.strip_prefix(&root).unwrap_or(&entry.path)),
                "change": change.map(|c| c.mark()).unwrap_or(""),
                "secret": !entry.is_dir && holds_secrets(&entry.path),
            })
        })
        .collect();
    Reply::json(
        "200 OK",
        &json!({
            "root": root.to_string_lossy(),
            "path": web_path(dir.strip_prefix(&root).unwrap_or(Path::new(""))),
            "entries": entries,
        }),
    )
}

/// What a file looked like when it was read: its modification time and its length.
///
/// The phone sends this back when it saves, and a save whose stamp no longer matches is
/// refused. Otherwise a tab left open on the phone would quietly overwrite whatever the agent
/// wrote in the meantime, which is the one mistake in an editor nobody can undo.
fn stamp(path: &Path) -> String {
    let Ok(meta) = std::fs::metadata(path) else { return String::new() };
    let millis = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|since| since.as_millis())
        .unwrap_or(0);
    format!("{millis}-{}", meta.len())
}

/// One file, as text, for reading code on the phone.
fn file_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let asked = request.param("path").unwrap_or_default();
    let Some(file) = inside(&session.cwd, &asked) else {
        return Reply::json("404 Not Found", &json!({"error": "esa ruta no está en el worktree"}));
    };
    let name = file_name(&file);
    if holds_secrets(&file) {
        return Reply::json("403 Forbidden", &json!({"error": "ese archivo guarda secretos"}));
    }
    match crate::files::readable(&file) {
        Ok(text) => {
            let root =
                crate::platform::canonicalize(&session.cwd).unwrap_or_else(|_| session.cwd.clone());
            Reply::json(
                "200 OK",
                &json!({
                    "path": web_path(file.strip_prefix(&root).unwrap_or(&file)),
                    "name": name,
                    "lines": text.lines().count(),
                    "stamp": stamp(&file),
                    "writable": !std::fs::metadata(&file)
                        .map(|meta| meta.permissions().readonly())
                        .unwrap_or(true),
                    "text": text,
                }),
            )
        }
        Err(e) => Reply::json("200 OK", &json!({"name": name, "text": "", "error": e})),
    }
}

/// Writes a file the phone edited, the same `Ctrl+S` the desktop editor does.
///
/// Four things have to hold before anything is written: the path is inside the worktree, the
/// name does not say it holds secrets, the file already exists (this route edits, it never
/// creates), and the stamp from the read still matches what is on disk. The window picks the
/// new text up on its own: its 500 ms tick already asks the open editor to re-read a file that
/// changed underneath it.
fn save_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let Ok(body) = serde_json::from_str::<Value>(&request.body) else {
        return Reply::json("400 Bad Request", &json!({"error": "el cuerpo no es json"}));
    };
    let asked = body["path"].as_str().unwrap_or_default();
    let Some(file) = inside(&session.cwd, asked) else {
        return Reply::json("404 Not Found", &json!({"error": "esa ruta no está en el worktree"}));
    };
    if holds_secrets(&file) {
        return Reply::json("403 Forbidden", &json!({"error": "ese archivo guarda secretos"}));
    }
    if !file.is_file() {
        return Reply::json("400 Bad Request", &json!({"error": "eso no es un archivo"}));
    }
    let Some(text) = body["text"].as_str() else {
        return Reply::json("400 Bad Request", &json!({"error": "no hay texto que guardar"}));
    };
    let on_disk = stamp(&file);
    match body["stamp"].as_str() {
        Some(sent) if sent == on_disk => {}
        Some(_) => {
            return Reply::json(
                "409 Conflict",
                &json!({"error": "el archivo cambió en disco", "stamp": on_disk}),
            );
        }
        None => {
            return Reply::json("400 Bad Request", &json!({"error": "falta el sello del archivo"}));
        }
    }
    if let Err(e) = std::fs::write(&file, text) {
        return Reply::json(
            "500 Internal Server Error",
            &json!({"error": format!("no se pudo guardar: {e}")}),
        );
    }
    Reply::json("200 OK", &json!({"saved": true, "stamp": stamp(&file)}))
}

/// The session's terminal, as many lines of it as were asked for.
///
/// Only the window can read a terminal, so this cannot answer by itself: it writes down which
/// session the phone is reading and hands back the text the window published on its last tick.
/// So the first call after opening a terminal is a tick behind, and the page polls anyway.
/// Nobody pays for a terminal nobody is looking at: the interest expires in fifteen seconds.
fn screen_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let rows = request
        .param("n")
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(120)
        .clamp(1, MAX_SCREEN_ROWS);
    shared.watch(&session.id, rows);
    let (whose, text) = shared.screen();
    let mine = whose == session.id;
    Reply::json(
        "200 OK",
        &json!({
            "session": session.id,
            "rows": rows,
            "asleep": session.asleep,
            // False on the first call, because the window has not read this one yet.
            "ready": mine,
            "text": if mine { text } else { String::new() },
        }),
    )
}

/// Where a name is defined, the desktop's `F12`.
///
/// Not a compiler and not a language server: the same index the window builds, which finds
/// where a name is written and what was written above it. Several files can define the same
/// name, so every match comes back and the phone lists them.
fn define_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let name = request.param("name").unwrap_or_default();
    let name = name.trim();
    if name.is_empty() {
        return Reply::json("200 OK", &json!({"name": "", "definitions": []}));
    }
    let root = crate::platform::canonicalize(&session.cwd).unwrap_or_else(|_| session.cwd.clone());
    if is_home(&root) {
        return Reply::json("200 OK", &json!({"name": name, "definitions": []}));
    }
    let index = shared.symbols(&root);
    let found: Vec<Value> = index
        .lookup(name)
        .iter()
        .filter(|def| !holds_secrets(&def.path))
        .map(|def| {
            json!({
                "path": web_path(def.path.strip_prefix(&root).unwrap_or(&def.path)),
                "line": def.line,
                "kind": def.kind,
                "signature": def.signature,
                "doc": def.doc,
            })
        })
        .collect();
    Reply::json("200 OK", &json!({"name": name, "definitions": found}))
}

/// A path as the phone's page splits it, which is with `/` on every system.
fn web_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    match crate::platform::Os::CURRENT {
        crate::platform::Os::Windows => text.replace('\\', "/"),
        crate::platform::Os::Unix => text.into_owned(),
    }
}

/// The desktop's search, run over the session's worktree.
fn grep_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let needle = request.param("q").unwrap_or_default();
    if needle.trim().is_empty() {
        return Reply::json("200 OK", &json!({"hits": [], "truncated": false}));
    }
    let root = crate::platform::canonicalize(&session.cwd).unwrap_or_else(|_| session.cwd.clone());
    if is_home(&root) {
        let body = json!({"hits": [], "truncated": false, "error": NO_HOME_SEARCH});
        return Reply::json("200 OK", &body);
    }
    let query = crate::search::Query { needle, ..crate::search::Query::default() };
    match crate::search::run(&root, &query, MAX_HITS) {
        Ok(results) => {
            let hits: Vec<Value> = results
                .hits
                .iter()
                .filter(|hit| !holds_secrets(&hit.path))
                .map(|hit| {
                    json!({
                        "path": web_path(hit.path.strip_prefix(&root).unwrap_or(&hit.path)),
                        "line": hit.line,
                        "text": hit.text.trim_end(),
                    })
                })
                .collect();
            Reply::json("200 OK", &json!({"hits": hits, "truncated": results.truncated}))
        }
        Err(e) => Reply::json("200 OK", &json!({"hits": [], "truncated": false, "error": e})),
    }
}

/// How many commits the phone lists, and how much of a patch it is sent.
const MAX_COMMITS: usize = 40;
const MAX_PATCH_LINES: usize = 1_200;

/// Where the branch started, so a change list says what this branch did and not what the repo has.
fn branch_base(root: &Path) -> Option<String> {
    let base = crate::vcs::default_branch(root)?;
    crate::vcs::merge_base(root, &base)
}

/// The changed files the phone may see, which leaves the secrets out.
fn shown_changes(
    changes: &[crate::vcs::FileChange],
) -> impl Iterator<Item = &crate::vcs::FileChange> {
    changes.iter().filter(|change| !holds_secrets(&change.path))
}

fn changes_json(changes: &[crate::vcs::FileChange], root: &Path) -> Vec<Value> {
    shown_changes(changes)
        .map(|change| {
            json!({
                "path": web_path(change.path.strip_prefix(root).unwrap_or(&change.path)),
                "status": change.status.mark(),
                "untracked": change.status == crate::files::Change::Untracked,
            })
        })
        .collect()
}

/// What this branch changed: committed and still in the working tree, the way the desktop shows it.
fn changes_reply(shared: &Shared, id: &str) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let root = crate::platform::canonicalize(&session.cwd).unwrap_or_else(|_| session.cwd.clone());
    let Some(base) = branch_base(&root) else {
        return Reply::json("200 OK", &json!({"files": [], "note": "no encontré la rama base"}));
    };
    let files = crate::vcs::branch_files(&root, &base);
    let counts = crate::vcs::branch_counts(&root, &base);
    let mut listed = changes_json(&files, &root);
    for (file, change) in listed.iter_mut().zip(shown_changes(&files)) {
        let count = counts.get(&change.path).copied().or_else(|| {
            let new = change.status == crate::files::Change::Untracked;
            let text = new.then(|| crate::files::readable(&change.path).ok()).flatten()?;
            Some((text.lines().count(), 0))
        });
        if let (Some((added, removed)), Some(file)) = (count, file.as_object_mut()) {
            file.insert("added".into(), added.into());
            file.insert("removed".into(), removed.into());
        }
    }
    Reply::json(
        "200 OK",
        &json!({
            "branch": crate::vcs::head_branch(&root),
            "files": listed,
        }),
    )
}

/// The branch's commits, newest first, or the files of one of them with `?sha=`.
fn commits_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let root = crate::platform::canonicalize(&session.cwd).unwrap_or_else(|_| session.cwd.clone());
    if let Some(sha) = request.param("sha").filter(|sha| is_sha(sha)) {
        let files = crate::vcs::commit_files(&root, &sha);
        let head = crate::vcs::log_one(&root, &sha);
        return Reply::json(
            "200 OK",
            &json!({
                "sha": sha,
                "subject": head.as_ref().map(|c| c.subject.clone()).unwrap_or_default(),
                "author": head.as_ref().map(|c| c.author.clone()).unwrap_or_default(),
                "when": head.as_ref().map(|c| c.when.clone()).unwrap_or_default(),
                "files": changes_json(&files, &root),
            }),
        );
    }
    let commits: Vec<Value> = crate::vcs::log(&root, MAX_COMMITS)
        .iter()
        .map(|commit| {
            json!({
                "sha": commit.sha,
                "short": commit.short,
                "subject": commit.subject,
                "author": commit.author,
                "when": commit.when,
            })
        })
        .collect();
    Reply::json("200 OK", &json!({"branch": crate::vcs::head_branch(&root), "commits": commits}))
}

/// One file's diff: of the branch, or of the commit named by `?sha=`.
fn patch_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let root = crate::platform::canonicalize(&session.cwd).unwrap_or_else(|_| session.cwd.clone());
    let asked = request.param("path").unwrap_or_default();
    if holds_secrets(Path::new(&asked)) {
        return Reply::json("403 Forbidden", &json!({"error": "ese archivo guarda secretos"}));
    }
    let file = (!asked.is_empty()).then(|| PathBuf::from(&asked));
    let patch = match request.param("sha").filter(|sha| is_sha(sha)) {
        Some(sha) => crate::vcs::commit_patch(&root, &sha, file.as_deref(), 3),
        None => {
            let Some(base) = branch_base(&root) else {
                return Reply::json("200 OK", &json!({"patch": "", "note": "no hay rama base"}));
            };
            let untracked = request.param("new").as_deref() == Some("1");
            crate::vcs::branch_patch(&root, &base, file.as_deref(), 3, untracked)
        }
    };
    let prepared = crate::vcs::prepare_patch(patch, MAX_PATCH_LINES, crate::vcs::MAX_PATCH_BYTES);
    Reply::json(
        "200 OK",
        &json!({"path": asked, "patch": prepared.text, "truncated": prepared.truncated}),
    )
}

/// A commit this server will pass to git: hex and nothing else.
fn is_sha(text: &str) -> bool {
    !text.is_empty() && text.len() <= 40 && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// A photo or a screenshot from the phone, saved and handed to the agent as a path.
///
/// Claude Code reads an image when it is given its path, so the file lands in Hangar's state
/// directory and the message that reaches the terminal names it. The bytes never leave this
/// machine, and they are only ever written under that one directory.
fn image_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let Ok(body) = serde_json::from_str::<Value>(&request.body) else {
        return Reply::json("400 Bad Request", &json!({"error": "el cuerpo no es json"}));
    };
    let Some(bytes) = body["data"].as_str().and_then(from_base64) else {
        return Reply::json("400 Bad Request", &json!({"error": "no pude leer la imagen"}));
    };
    let Some(kind) = image_kind(&bytes) else {
        return Reply::json(
            "415 Unsupported Media Type",
            &json!({"error": "eso no es una imagen"}),
        );
    };
    let path = match save_image(&bytes, kind) {
        Ok(path) => path,
        Err(e) => {
            return Reply::json(
                "500 Internal Server Error",
                &json!({ "error": format!("no pude guardarla: {e}") }),
            );
        }
    };
    let caption = body["text"].as_str().unwrap_or("").trim();
    let text = attached(caption, &path, true, "desde el teléfono");
    let waking = session.asleep;
    let say = Say { session: session.id, text, not_before_ms: 0 };
    if !shared.enqueue(Act::Say(say)) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json(
        "200 OK",
        &json!({"sent": !waking, "waking": waking, "path": path.display().to_string()}),
    )
}

/// `POST /api/dictate`: a WAV the phone recorded, as words. For the phones whose browser cannot
/// listen by itself, such as an iPhone with the app on its home screen. Nothing is kept.
fn dictate_reply(shared: &Shared, request: &Request) -> Reply {
    let voice = shared.voice();
    if !voice.ready() {
        let error = json!({"error": "el motor de dictado no está instalado en la computadora"});
        return Reply::json("503 Service Unavailable", &error);
    }
    let body = serde_json::from_str::<Value>(&request.body).unwrap_or_default();
    let recorded = body["data"].as_str().and_then(from_base64);
    let Some(wav) = recorded.filter(|bytes| bytes.starts_with(b"RIFF")) else {
        return Reply::json("400 Bad Request", &json!({"error": "no pude leer la grabación"}));
    };
    let _one = shared.listening.lock();
    let failed = |e: String| {
        eprintln!("hangar: phone dictation: {e}");
        let error = json!({"error": "no pude pasar la grabación a texto"});
        Reply::json("500 Internal Server Error", &error)
    };
    let path = match save_upload(&wav, "dictado.wav") {
        Ok(path) => path,
        Err(e) => return failed(e.to_string()),
    };
    let language = voice.language();
    let engine = Whisper { dictation: voice };
    let heard = engine.transcribe(&path, &language, &Stop::default());
    let _ = std::fs::remove_file(&path);
    match heard {
        Ok(text) => Reply::json("200 OK", &json!({"text": spoken(&text)})),
        Err(e) => failed(format!("{e:#}")),
    }
}

/// What was said, without the engine's own notes such as `[BLANK_AUDIO]` or `(música)`.
fn spoken(heard: &str) -> String {
    let mut out = String::new();
    let mut rest = heard;
    while let Some(at) = rest.find(['[', '(']) {
        let close = if rest[at..].starts_with('[') { ']' } else { ')' };
        let Some(end) = rest[at..].find(close) else { break };
        out.push_str(&rest[..at]);
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Any other file from the phone: a log, a CSV, a PDF, a recording.
///
/// Same shape as an image: it is written under Hangar's state directory and the agent is told
/// where it is. The name it keeps is its own, stripped of anything that is not a name.
fn upload_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let Ok(body) = serde_json::from_str::<Value>(&request.body) else {
        return Reply::json("400 Bad Request", &json!({"error": "el cuerpo no es json"}));
    };
    let Some(bytes) = body["data"].as_str().and_then(from_base64) else {
        return Reply::json("400 Bad Request", &json!({"error": "no pude leer el archivo"}));
    };
    let name = safe_name(body["name"].as_str().unwrap_or("archivo"));
    let path = match save_upload(&bytes, &name) {
        Ok(path) => path,
        Err(e) => {
            return Reply::json(
                "500 Internal Server Error",
                &json!({ "error": format!("no pude guardarlo: {e}") }),
            );
        }
    };
    let caption = body["text"].as_str().unwrap_or("").trim();
    let text = attached(caption, &path, false, "desde el teléfono");
    let waking = session.asleep;
    if !shared.enqueue(Act::Say(Say { session: session.id, text, not_before_ms: 0 })) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json(
        "200 OK",
        &json!({"sent": !waking, "waking": waking, "path": path.display().to_string()}),
    )
}

/// What an agent is told when a file is sent to it: the path, which is what it can read.
///
/// Claude Code opens an image given as a path, so nothing is pasted into the terminal but the
/// path itself. The path goes last so the agent reads the sentence and then the file it refers
/// to. Both clients say it the same way, or the same attachment would read as two things.
pub fn attached(caption: &str, path: &Path, image: bool, from: &str) -> String {
    let shown = path.display();
    let caption = caption.trim();
    match (caption.is_empty(), image) {
        (true, true) => format!("Mirá esta imagen que te mando {from}: {shown}"),
        (true, false) => format!("Te mando un archivo {from}: {shown}"),
        (false, true) => format!("{caption}\n\nImagen adjunta: {shown}"),
        (false, false) => format!("{caption}\n\nArchivo adjunto: {shown}"),
    }
}

/// A file name and nothing else: no directories, no surprises, never empty.
fn safe_name(asked: &str) -> String {
    let base = asked.rsplit(['/', '\\']).next().unwrap_or(asked);
    let cleaned: String = base
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' })
        .take(80)
        .collect();
    let cleaned = cleaned.trim_matches(['-', '.']).to_string();
    if cleaned.is_empty() { "archivo".into() } else { cleaned }
}

pub fn save_upload(bytes: &[u8], name: &str) -> std::io::Result<PathBuf> {
    let dir = crate::config::state_dir().join("phone-uploads");
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis())
        .unwrap_or_default();
    let path = dir.join(format!("{stamp}-{name}"));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// The keys a phone has no way to type, and what each one sends.
///
/// An allow-list on purpose: this writes raw bytes into a terminal, so only the ones that
/// answer a prompt are here, and nothing that could be assembled into something else.
const KEYS: &[(&str, &[u8])] = &[
    ("enter", b"\r"),
    ("esc", b"\x1b"),
    ("up", b"\x1b[A"),
    ("down", b"\x1b[B"),
    ("left", b"\x1b[D"),
    ("right", b"\x1b[C"),
    ("tab", b"\t"),
    ("shift-tab", b"\x1b[Z"),
    ("ctrl-c", b"\x03"),
    ("space", b" "),
];

/// The bytes one of the named keys sends, or `None` when that name is not one of them.
///
/// The desktop's conversation pane offers the same keys, and both clients send exactly these
/// bytes: a second table somewhere else is a second thing to get wrong.
pub fn key_bytes(name: &str) -> Option<&'static [u8]> {
    KEYS.iter().find(|(key, _)| *key == name).map(|(_, bytes)| *bytes)
}

/// One key into the session's terminal, for what text cannot answer.
fn key_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let asked = serde_json::from_str::<Value>(&request.body)
        .ok()
        .and_then(|body| body["key"].as_str().map(str::to_string))
        .unwrap_or_default();
    let Some(bytes) = key_bytes(&asked) else {
        return Reply::json("400 Bad Request", &json!({"error": "esa tecla no está permitida"}));
    };
    if session.asleep {
        return Reply::json("409 Conflict", &json!({"error": "la sesión está dormida"}));
    }
    shared.enqueue(Act::Keys { session: session.id, bytes: bytes.to_vec() });
    Reply::json("200 OK", &json!({"sent": asked}))
}

/// The modes the app offers. `dontAsk` is for scripts: it is shown when on, never offered.
const MODES: &[&str] = &["default", "acceptEdits", "plan", "auto", "bypassPermissions"];

/// Between two looks at the terminal while its mode changes.
const MODE_STEP: Duration = Duration::from_millis(60);

/// The other accounts of `~/.claude-accounts.json`; empty with only one.
fn account_names() -> Vec<String> {
    let home = crate::config::home();
    crate::accounts::Rules::load(&home).chat_choices(&home)
}

/// What a session's agent runs with, for the sheet that changes it.
fn agent_reply(shared: &Shared, id: &str) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let screen = shared.terminals().and_then(|terminals| terminals.text(&session.id));
    Reply::json(
        "200 OK",
        &json!({
            "asleep": session.asleep,
            "model": session.about.model,
            "mode": screen.as_deref().and_then(permission_mode::read),
            "modes": MODES,
            "accounts": account_names(),
            "fork": session.claude_session.is_some(),
        }),
    )
}

/// Changes the permission mode by pressing Shift+Tab until the terminal says it.
fn mode_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
    let Some(wanted) = MODES.iter().find(|mode| body["mode"].as_str() == Some(mode)) else {
        return Reply::json("400 Bad Request", &json!({"error": "no conozco ese modo"}));
    };
    let refused = |why: &str| Reply::json("409 Conflict", &json!({"error": why}));
    let Some(terminals) = shared.terminals().filter(|_| !session.asleep) else {
        return refused("la sesión está dormida");
    };
    let key = key_bytes("shift-tab").unwrap_or_default();
    // Two phones pressing at once would go past each other's mode.
    let Ok(_turn) = shared.pressing.lock() else {
        return refused("no pude cambiar el modo");
    };
    let changed = permission_mode::switch(
        wanted,
        || terminals.text(&session.id),
        || {
            terminals.write(&session.id, key);
        },
        || std::thread::sleep(MODE_STEP),
    );
    match changed {
        Ok(()) => Reply::json("200 OK", &json!({"mode": wanted})),
        Err(Stuck::Hidden) => refused("primero respondé lo que pregunta en su terminal"),
        Err(Stuck::NotOffered) => refused("este agente no ofrece ese modo"),
        Err(Stuck::Deaf) => refused("la terminal no respondió, probá de nuevo"),
    }
}

fn fork_reply(shared: &Shared, id: &str) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    if session.claude_session.is_none() {
        let why = "esta sesión todavía no tiene conversación para bifurcar";
        return Reply::json("409 Conflict", &json!({"error": why}));
    }
    let made = crate::ids::new_id();
    shared.enqueue(Act::Fork { session: session.id, id: made.clone() });
    Reply::json("200 OK", &json!({"session": made}))
}

/// Claude Code does not resume a conversation of another account, so this starts a new one.
fn account_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
    let asked = body["account"].as_str().unwrap_or_default();
    let Some(account) = account_names().into_iter().find(|name| name == asked) else {
        return Reply::json("400 Bad Request", &json!({"error": "no conozco esa cuenta"}));
    };
    let made = crate::ids::new_id();
    shared.enqueue(Act::WithAccount { session: session.id, id: made.clone(), account });
    Reply::json("200 OK", &json!({"session": made}))
}

/// One of the answers of the numbered question on its terminal, by its digit.
///
/// The label travels too: a question that changed since the phone drew it must not get the
/// answer meant for the last one.
fn choose_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
    let chosen = question_of(&session).and_then(|asked| {
        asked.options.into_iter().find(|option| {
            body["digit"].as_u64() == Some(u64::from(option.digit))
                && body["label"].as_str() == Some(option.label.as_str())
        })
    });
    let Some(chosen) = chosen.filter(|_| !shared.typing(&session.id)) else {
        let error = json!({"error": "la pregunta cambió, mirala de nuevo"});
        return Reply::json("409 Conflict", &error);
    };
    shared.enqueue(Act::Keys { session: session.id, bytes: vec![b'0' + chosen.digit] });
    Reply::json("200 OK", &json!({"sent": chosen.label}))
}

/// The files its conversation names, read again only when the transcript grew.
fn evidence_of(shared: &Shared, session: &Session) -> Arc<Vec<crate::evidence::File>> {
    let transcript =
        session.claude_session.as_deref().and_then(|claude| chat::transcript(claude, &session.cwd));
    let Some(path) = transcript else { return Arc::default() };
    let grown = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    if let Ok(held) = shared.evidence.lock()
        && let Some((_, _, files)) =
            held.iter().find(|(id, at, _)| *id == session.id && *at == grown)
    {
        return files.clone();
    }
    let turns = chat::read(&path, EVIDENCE_TURNS).unwrap_or_default();
    let files = Arc::new(crate::evidence::files(&turns, &session.cwd));
    if let Ok(mut held) = shared.evidence.lock() {
        held.retain(|(id, _, _)| *id != session.id);
        held.push((session.id.clone(), grown, files.clone()));
        if held.len() > EVIDENCE_KEPT {
            held.remove(0);
        }
    }
    files
}

/// The files its messages name by their whole path, read again only when the transcript grew.
fn downloads_of(shared: &Shared, session: &Session) -> Arc<Vec<crate::evidence::Download>> {
    let transcript =
        session.claude_session.as_deref().and_then(|claude| chat::transcript(claude, &session.cwd));
    let Some(path) = transcript else { return Arc::default() };
    let grown = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    if let Ok(held) = shared.downloads.lock()
        && let Some((id, at, files)) = held.as_ref()
        && *id == session.id
        && *at == grown
    {
        return files.clone();
    }
    let turns = chat::read(&path, EVIDENCE_TURNS).unwrap_or_default();
    let files = Arc::new(crate::evidence::downloads(&turns));
    if let Ok(mut held) = shared.downloads.lock() {
        *held = Some((session.id.clone(), grown, files.clone()));
    }
    files
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn at_ms(time: SystemTime) -> u64 {
    let since = time.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(0)
}

/// `GET .../evidence`: the screenshots, videos and PDFs the session produced, the files its
/// messages name, and its artifacts.
fn evidence_reply(shared: &Shared, id: &str) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let files: Vec<Value> = evidence_of(shared, &session)
        .iter()
        .map(|file| {
            json!({
                "path": web_path(&file.path),
                "name": file_name(&file.path),
                "kind": file.kind,
                "atMs": at_ms(file.modified),
            })
        })
        .collect();
    let downloads: Vec<Value> = downloads_of(shared, &session)
        .iter()
        .map(|file| {
            json!({
                "path": web_path(&file.path),
                "name": file_name(&file.path),
                "bytes": file.bytes,
                "atMs": at_ms(file.modified),
            })
        })
        .collect();
    let artifacts = links_json(&session.about.artifacts);
    Reply::json("200 OK", &json!({"files": files, "downloads": downloads, "artifacts": artifacts}))
}

/// The biggest file handed over, since the phone holds all of it in memory.
const MAX_DOWNLOAD: u64 = 100 * 1024 * 1024;

/// Downloads at once, since each one is whole in memory until it was sent.
const MAX_DOWNLOADS: usize = 2;

/// `GET .../download?path=`: a file the conversation names, for him to keep or send on. Only
/// one of the listed ones, so no request reaches the rest of the disk.
fn download_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let asked = request.param("path").unwrap_or_default();
    let (named, media) = (downloads_of(shared, &session), evidence_of(shared, &session));
    let mut paths = named.iter().map(|f| &f.path).chain(media.iter().map(|f| &f.path));
    let Some(path) = paths.find(|path| web_path(path) == asked) else {
        let error = json!({"error": "ese archivo no es de esta sesión"});
        return Reply::json("404 Not Found", &error);
    };
    let bytes = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    if bytes > MAX_DOWNLOAD {
        let error = json!({"error": "pesa más de 100 MB, es mucho para mandarlo al teléfono"});
        return Reply::json("413 Payload Too Large", &error);
    }
    let Some(turn) = Turn::take(&shared.downloading, MAX_DOWNLOADS) else {
        let error = json!({"error": "ya hay dos descargas en curso, esperá a que terminen"});
        return Reply::json("429 Too Many Requests", &error);
    };
    // What was a file when the list was made may be a link to a key by now.
    let same = crate::platform::canonicalize(path).is_ok_and(|real| real == *path);
    let read = (same && !holds_secrets(path)).then(|| std::fs::read(path).ok()).flatten();
    let Some(bytes) = read else {
        return Reply::json("404 Not Found", &json!({"error": "no pude leerlo"}));
    };
    let mut reply = Reply::new("200 OK", "application/octet-stream", bytes);
    let name = escaped(&file_name(path));
    reply.headers.push(("Content-Disposition", format!("attachment; filename*=UTF-8''{name}")));
    reply.turn = Some(turn);
    reply
}

/// Percent-encodes a file name for a header (RFC 5987).
fn escaped(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'_' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// `GET .../media?path=`: one of those files. A player asks for a video in ranges, and Safari
/// plays nothing from a server that ignores them.
fn media_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let asked = request.param("path").unwrap_or_default();
    // A file already listed is served from that list: a working agent's transcript grows all the
    // time, and reading it again for each picture of a list is what made them slow.
    let listed = |files: &[crate::evidence::File]| {
        files.iter().find(|file| web_path(&file.path) == asked).map(|file| file.path.clone())
    };
    let held = shared.evidence.lock().ok().and_then(|held| {
        held.iter().find(|(id, _, _)| *id == session.id).and_then(|(_, _, files)| listed(files))
    });
    let Some(path) = held.or_else(|| listed(&evidence_of(shared, &session))) else {
        let error = json!({"error": "ese archivo no es de esta sesión"});
        return Reply::json("404 Not Found", &error);
    };
    let copy = PhoneCopy::of(&path, request);
    if let Some(reply) = copy.already_there(request) {
        return reply;
    }
    if let Some((bytes, mime)) = copy.width.and_then(|width| crate::thumbs::smaller(&path, width)) {
        return copy.keep(Reply::new("200 OK", mime, bytes));
    }
    let range = request.range.as_deref();
    let Some(part) = crate::evidence::part(&path, range) else {
        return Reply::json("416 Range Not Satisfiable", &json!({"error": "no pude leerlo"}));
    };
    let status = if range.is_some() { "206 Partial Content" } else { "200 OK" };
    let last = (part.from + part.bytes.len() as u64).saturating_sub(1);
    let mut reply = Reply::new(status, part.mime, part.bytes);
    reply.headers.push(("Accept-Ranges", "bytes".into()));
    if range.is_some() {
        let place = format!("bytes {}-{last}/{}", part.from, part.whole);
        reply.headers.push(("Content-Range", place));
    }
    copy.keep(reply)
}

/// How long the phone may use its own copy of a picture, a video or a PDF without asking.
const KEEP_COPY: &str = "private, max-age=2592000, immutable";
/// The phone keeps a copy and asks whether it is still the same one.
const ASK_FIRST: &str = "private, no-cache";

/// What a file of a session needs so the phone never downloads it twice, nor bigger than the
/// `w` pixels it draws.
struct PhoneCopy {
    width: Option<u32>,
    tag: String,
    cache: &'static str,
}

impl PhoneCopy {
    fn of(path: &Path, request: &Request) -> PhoneCopy {
        let meta = std::fs::metadata(path).ok();
        let at = meta
            .as_ref()
            .and_then(|m| m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |at| at.as_millis());
        let size = meta.map_or(0, |m| m.len());
        let width = request.param("w").and_then(|w| w.parse().ok());
        // `v` is the file's time as the phone was told it, so that address never changes.
        let named = at > 0 && request.param("v").is_some_and(|v| v == at.to_string());
        PhoneCopy {
            width,
            tag: format!("\"{at:x}-{size:x}-{}\"", width.unwrap_or(0)),
            cache: if named { KEEP_COPY } else { ASK_FIRST },
        }
    }

    /// The answer to a phone whose copy is still good.
    fn already_there(&self, request: &Request) -> Option<Reply> {
        let known = request.known.as_deref()?;
        // A proxy marks a tag as weak when it changes how the answer is packed.
        let same = known.split(',').any(|one| one.trim().trim_start_matches("W/") == self.tag);
        same.then(|| self.keep(Reply::text("304 Not Modified", "")))
    }

    fn keep(&self, mut reply: Reply) -> Reply {
        if reply.status.starts_with(['2', '3']) {
            reply.cache = self.cache;
            reply.headers.push(("ETag", self.tag.clone()));
        }
        reply
    }
}

/// One picture the conversation names, as bytes the page can draw.
///
/// A photo from the phone, a screenshot pasted into the box and a picture an agent took all
/// live under Hangar's state folder, and the files a message names live in the worktree: those
/// two places and nothing else. The desktop draws them straight off disk; the page needs them
/// served, and an `<img>` cannot carry a header, so this is one of the routes the token
/// travels on as `?t=`.
fn picture_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let asked = request.param("path").unwrap_or_default();
    let Some(file) =
        inside(&session.cwd, &asked).or_else(|| inside(crate::config::state_dir(), &asked))
    else {
        return Reply::json("404 Not Found", &json!({"error": "esa imagen no está donde debería"}));
    };
    let copy = PhoneCopy::of(&file, request);
    if let Some(reply) = copy.already_there(request) {
        return reply;
    }
    if let Some((bytes, mime)) = copy.width.and_then(|width| crate::thumbs::smaller(&file, width)) {
        return copy.keep(Reply::new("200 OK", mime, bytes));
    }
    let Ok(bytes) = std::fs::read(&file) else {
        return Reply::json("404 Not Found", &json!({"error": "no pude leerla"}));
    };
    let Some(kind) = image_kind(&bytes) else {
        return Reply::json(
            "415 Unsupported Media Type",
            &json!({"error": "eso no es una imagen"}),
        );
    };
    // Only what the sniffing recognised, so nothing else is ever served from those folders.
    let mime = match kind {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "heic" => "image/heic",
        _ => "application/octet-stream",
    };
    copy.keep(Reply::new("200 OK", mime, bytes))
}

/// A file by name, the way `F1` finds one on the desktop: fuzzy, over the whole worktree.
fn find_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let needle = request.param("q").unwrap_or_default();
    if needle.trim().is_empty() {
        return Reply::json("200 OK", &json!({"files": []}));
    }
    let root = crate::platform::canonicalize(&session.cwd).unwrap_or_else(|_| session.cwd.clone());
    if is_home(&root) {
        return Reply::json("200 OK", &json!({"files": [], "error": NO_HOME_SEARCH}));
    }
    let candidates: Vec<crate::files::Candidate> = crate::files::walk(&root, 20_000)
        .into_iter()
        .map(|path| crate::files::Candidate::new(path, &root))
        .collect();
    let files: Vec<Value> = crate::files::rank_prepared(&candidates, &needle, 40)
        .iter()
        .filter(|candidate| !holds_secrets(Path::new(&candidate.shown)))
        .map(|candidate| json!({"path": candidate.shown}))
        .collect();
    Reply::json("200 OK", &json!({"files": files}))
}

/// The name on the card, which is his and not the agent's.
fn rename_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let name = serde_json::from_str::<Value>(&request.body)
        .ok()
        .and_then(|body| body["name"].as_str().map(|name| name.trim().to_string()))
        .unwrap_or_default();
    if name.chars().count() > 80 {
        return Reply::json("400 Bad Request", &json!({"error": "ese nombre es muy largo"}));
    }
    shared.enqueue(Act::Rename { session: session.id, name: name.clone() });
    Reply::json("200 OK", &json!({"name": name}))
}

/// Closes a session. The phone asks twice before calling this; the shell is hung up for good.
fn close_reply(shared: &Shared, id: &str) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    shared.enqueue(Act::Close { session: session.id });
    Reply::json("200 OK", &json!({"closed": true}))
}

/// The slash commands the phone offers: Claude Code's own, plus his skills and commands.
///
/// Read from disk on every request, because he adds a skill and expects it to be there. A
/// skill is a folder with a `SKILL.md`; a command is a markdown file. Both are invoked by name.
fn commands_reply(shared: &Shared, id: &str) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let found: Vec<Value> = commands(&session.cwd)
        .into_iter()
        .map(|command| json!({"name": command.name, "what": command.what, "where": command.whose}))
        .collect();
    Reply::json("200 OK", &json!({"commands": found}))
}

/// One thing a session can be asked for by name: a Claude Code command, a skill of his, or a
/// command the project ships.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// With its slash, the way it is typed: `/loop`.
    pub name: String,
    pub what: String,
    /// Where it comes from, for the line under the name.
    pub whose: &'static str,
}

/// Every command a session in this worktree accepts, built-ins first and his own after.
///
/// This reads four directories, so it belongs off the main thread. Both clients call it: the
/// phone turns it into JSON and the conversation pane lists it in a popover.
pub fn commands(cwd: &Path) -> Vec<Command> {
    let mut found: Vec<Command> = BUILT_IN_COMMANDS
        .iter()
        .map(|(name, what)| Command {
            name: (*name).to_string(),
            what: (*what).to_string(),
            whose: "Claude Code",
        })
        .collect();
    for home in crate::accounts::config_dirs() {
        collect_commands(home, "tuyos", &mut found);
    }
    collect_commands(&cwd.join(".claude"), "del proyecto", &mut found);
    found
}

/// Claude Code's own slash commands, the ones worth having under a thumb.
const BUILT_IN_COMMANDS: &[(&str, &str)] = &[
    ("/clear", "empieza la conversación de cero"),
    ("/compact", "resume lo hablado y sigue"),
    ("/context", "qué está ocupando la ventana"),
    ("/cost", "cuánto va gastado"),
    ("/model", "cambia de modelo"),
    ("/status", "versión, cuenta y conexión"),
    ("/resume", "retoma una conversación anterior"),
    ("/agents", "los subagentes disponibles"),
    ("/skills", "las skills cargadas"),
    ("/memory", "edita la memoria del proyecto"),
    ("/permissions", "qué puede hacer sin preguntar"),
    ("/review", "revisa un pull request"),
    ("/init", "escribe el CLAUDE.md del repo"),
    ("/doctor", "revisa la instalación"),
    ("/help", "la lista completa"),
];

fn collect_commands(dir: &Path, whose: &'static str, found: &mut Vec<Command>) {
    if let Ok(entries) = std::fs::read_dir(dir.join("skills")) {
        for entry in entries.flatten() {
            if !entry.path().join("SKILL.md").is_file() {
                continue;
            }
            let name = format!("/{}", entry.file_name().to_string_lossy());
            if found.iter().any(|c| c.name == name) {
                continue;
            }
            found.push(Command { name, what: "skill".into(), whose });
        }
    }
    if let Ok(entries) = std::fs::read_dir(dir.join("commands")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let Some(name) = path.file_stem().map(|n| format!("/{}", n.to_string_lossy())) else {
                continue;
            };
            if found.iter().any(|c| c.name == name) {
                continue;
            }
            found.push(Command { name, what: "comando".into(), whose });
        }
    }
}

/// What the first bytes say the image is, which is what names the file.
///
/// A phone sends whatever its camera produced and a browser can mislabel it, so the extension
/// comes from the content and anything unrecognised is refused rather than written.
pub fn image_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if bytes.starts_with(b"GIF8") {
        return Some("gif");
    }
    if bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    // HEIC and friends: an ISO base media file whose brand says what it holds.
    if bytes.len() > 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if matches!(brand, b"heic" | b"heix" | b"hevc" | b"mif1" | b"avif") {
            return Some("heic");
        }
    }
    None
}

pub fn save_image(bytes: &[u8], kind: &'static str) -> std::io::Result<PathBuf> {
    let dir = crate::config::state_dir().join("phone-images");
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis())
        .unwrap_or_default();
    let path = dir.join(format!("{stamp}.{kind}"));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Base64 as the page sends it, without a crate for sixty lines of table lookup.
fn from_base64(text: &str) -> Option<Vec<u8>> {
    // A data URL arrives as `data:image/png;base64,....`; only the payload matters.
    let payload = text.rsplit_once(',').map(|(_, rest)| rest).unwrap_or(text);
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let mut out = Vec::with_capacity(payload.len() / 4 * 3);
    let mut held: u32 = 0;
    let mut bits = 0;
    for c in payload.bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        let six = value(c)?;
        held = (held << 6) | six;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((held >> bits) & 0xFF) as u8);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// His own unread mark, set from the phone the same way `U` sets it on the desktop.
///
/// Opening a conversation clears it, so the list he comes back to only shows what he has not
/// read. The body says which way: `{"unread": true}` to keep it for later.
fn unread_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let unread = serde_json::from_str::<Value>(&request.body)
        .ok()
        .and_then(|body| body["unread"].as_bool())
        .unwrap_or(true);
    shared.enqueue(Act::Unread { session: session.id, unread });
    Reply::json("200 OK", &json!({"unread": unread}))
}

/// On hold or off hold, which is how he tells Hangar a session is not waiting on him.
fn pause_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let paused = serde_json::from_str::<Value>(&request.body)
        .ok()
        .and_then(|body| body["paused"].as_bool())
        .unwrap_or(session.state != "paused");
    shared.enqueue(Act::Pause { session: session.id, paused });
    Reply::json("200 OK", &json!({"paused": paused}))
}

fn wake_reply(shared: &Shared, id: &str) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    // An empty message is the one thing that wakes a session without typing anything into it.
    let say = Say { session: session.id, text: String::new(), not_before_ms: 0 };
    shared.enqueue(Act::Say(say));
    Reply::json("200 OK", &json!({"waking": true}))
}

/// How long a message that had to wake its session waits before it is typed.
pub fn wake_grace_ms() -> u64 {
    WAKE_GRACE_MS
}

fn split_query(target: &str) -> (String, String) {
    match target.split_once('?') {
        Some((path, query)) => (path.to_string(), query.to_string()),
        None => (target.to_string(), String::new()),
    }
}

fn read_request(stream: &TcpStream) -> std::io::Result<Request> {
    use std::io::{Error, ErrorKind};
    let mut reader = BufReader::new(stream);
    let mut head: Vec<String> = Vec::new();
    loop {
        let mut line = String::new();
        if (&mut reader).take(MAX_LINE).read_line(&mut line)? == 0 {
            break;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        head.push(line.trim_end().to_string());
        if head.len() > MAX_HEAD_LINES {
            return Err(Error::new(ErrorKind::InvalidData, "too many headers"));
        }
    }
    let Some(start) = head.first() else {
        return Err(Error::new(ErrorKind::UnexpectedEof, "empty request"));
    };
    let mut parts = start.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let (path, query) = split_query(&target);
    let header = |name: &str| {
        head.iter().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim().to_string())
        })
    };
    let length = header("content-length").and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
    // Everything here is a tap or a typed line and fits in a few kilobytes; a photo is the one
    // thing that does not, so only its own route is allowed to be large.
    let ceiling =
        if ["/image", "/upload", "/save", "/dictate"].iter().any(|big| path.ends_with(big)) {
            MAX_IMAGE_BODY
        } else {
            MAX_BODY
        };
    let mut body = String::new();
    if length > 0 {
        reader.take(length.min(ceiling)).read_to_string(&mut body)?;
    }
    let token = header("x-hangar-token");
    let unlock = header("x-hangar-unlock");
    let origin = header("origin");
    let range = header("range");
    let known = header("if-none-match");
    let gzip = header("accept-encoding").is_some_and(|said| takes_gzip(&said));
    Ok(Request { method, path, query, body, token, unlock, origin, range, known, gzip })
}

/// Whether an `Accept-Encoding` header takes gzip, which `gzip;q=0` does not.
fn takes_gzip(said: &str) -> bool {
    said.split(',').any(|one| {
        let (name, weight) = one.split_once(';').unwrap_or((one, ""));
        let refused = weight.trim().strip_prefix("q=").and_then(|q| q.trim().parse::<f32>().ok());
        name.trim().eq_ignore_ascii_case("gzip") && refused != Some(0.0)
    })
}

/// A new token: 32 bytes of randomness as hex, or empty when the system's random source cannot
/// be read. An empty token matches nothing and the phone server does not start with one, so a
/// failure leaves the phone off instead of guarded by a token made from the clock.
pub fn new_token() -> String {
    token_from(crate::platform::random)
}

fn token_from(random: impl FnOnce(&mut [u8]) -> bool) -> String {
    let mut bytes = [0u8; 32];
    if random(&mut bytes) {
        return hex(&bytes);
    }
    eprintln!("hangar: the system's random source could not be read; no token was made");
    String::new()
}

/// Whether `offered` is the server's token, compared in a time that does not depend on where
/// they differ, so the reply's timing does not give the token away a byte at a time. An empty
/// token matches nothing.
fn same_token(offered: &str, token: &str) -> bool {
    let (a, b) = (offered.as_bytes(), token.as_bytes());
    let mut diff = u8::from(a.len() != b.len() || b.is_empty());
    for (at, byte) in b.iter().enumerate() {
        diff |= byte ^ a.get(at).copied().unwrap_or(0);
    }
    diff == 0
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

const PAGE: &str = include_str!("../../../assets/phone/index.html");
const SERVICE_WORKER: &str = include_str!("../../../assets/phone/sw.js");
const MANIFEST: &str = include_str!("../../../assets/phone/manifest.webmanifest");
const ICON: &str = include_str!("../../../assets/phone/icon.svg");

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> Arc<Shared> {
        let shared = Shared::new("secreto".into());
        shared.publish(vec![
            Session {
                id: "a1".into(),
                title: "hangar".into(),
                project: "hangar".into(),
                branch: "master".into(),
                state: "needs-you",
                unread: true,
                asleep: false,
                idle_ms: 4_000,
                cwd: PathBuf::from("/home/k/code/hangar"),
                claude_session: Some("s1".into()),
                screen: String::new(),
                account: false,
                main: false,
                waiting: None,
                waiting_rank: 9,
                in_hand: false,
                quiet_ms: None,
                pr: None,
                links: Vec::new(),
                about: About::default(),
            },
            Session {
                id: "b2".into(),
                title: "ave".into(),
                project: "web-backoffice".into(),
                branch: "fix/login".into(),
                state: "done",
                unread: false,
                asleep: true,
                idle_ms: 900_000,
                cwd: PathBuf::from("/home/k/orca/ave"),
                claude_session: None,
                screen: "¿Qué cuenta querés usar?".into(),
                account: false,
                main: false,
                waiting: None,
                waiting_rank: 9,
                in_hand: false,
                quiet_ms: None,
                pr: None,
                links: Vec::new(),
                about: About::default(),
            },
        ]);
        shared
    }

    #[test]
    fn the_page_is_served_without_a_token_and_the_data_is_not() {
        let shared = shared();
        assert_eq!(answer(&shared, &Request::get("/")).status, "200 OK");
        assert_eq!(answer(&shared, &Request::get("/manifest.webmanifest")).status, "200 OK");
        let denied = answer(&shared, &Request::get("/api/sessions"));
        assert_eq!(denied.status, "401 Unauthorized");
        let wrong = answer(&shared, &Request::get("/api/sessions").with_token("otro"));
        assert_eq!(wrong.status, "401 Unauthorized");
    }

    #[test]
    fn the_session_list_says_what_each_one_is_doing() {
        let shared = shared();
        let reply = answer(&shared, &Request::get("/api/sessions?t=secreto"));
        assert_eq!(reply.status, "200 OK");
        let body = reply.as_json().unwrap();
        let sessions = body["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0]["state"], "needs-you");
        assert_eq!(sessions[0]["unread"], true);
        assert_eq!(sessions[0]["hasChat"], true);
        assert_eq!(sessions[1]["asleep"], true);
        assert_eq!(sessions[1]["hasChat"], false, "a session with no id has no conversation yet");
    }

    #[test]
    fn a_new_session_with_no_transcript_yet_waits_for_claude_code() {
        let shared = shared();
        let mut sessions = shared.sessions();
        let fresh = crate::ids::new_id();
        let old = format!("{:x}", 1_000_000_000_000_000_000u128);
        for id in [&fresh, &old] {
            let mut session = sessions[0].clone();
            session.id = id.clone();
            session.claude_session = Some("00000000-no-such-transcript".into());
            session.cwd = PathBuf::from("/nonexistent/hangar-phone-test");
            sessions.push(session);
        }
        shared.publish(sessions);
        let note = |id: &str| {
            let path = format!("/api/sessions/{id}/chat?t=secreto");
            answer(&shared, &Request::get(&path)).as_json().unwrap()["note"].clone()
        };
        assert_eq!(note(&fresh), "Esperando a Claude Code…", "before the first prompt");
        assert_eq!(note(&old), "no encontré la transcripción de esta sesión");
    }

    #[test]
    fn a_conversation_the_phone_already_holds_comes_back_as_only_its_version() {
        let shared = shared();
        let first = answer(&shared, &Request::get("/api/sessions/b2/chat?t=secreto"));
        let version = first.as_json().unwrap()["version"].as_str().unwrap().to_string();
        assert_eq!(version.len(), 16);
        let path = format!("/api/sessions/b2/chat?t=secreto&known={version}");
        let again = answer(&shared, &Request::get(&path)).as_json().unwrap();
        assert_eq!(again["same"], true);
        assert!(again.get("turns").is_none(), "an unchanged conversation is not sent again");
        let stale = answer(&shared, &Request::get("/api/sessions/b2/chat?t=secreto&known=viejo"));
        assert!(stale.as_json().unwrap().get("turns").is_some());
    }

    #[test]
    fn a_list_the_phone_already_holds_ignores_the_clock() {
        let shared = shared();
        let first = answer(&shared, &Request::get("/api/sessions?t=secreto")).as_json().unwrap();
        let path = format!("/api/sessions?t=secreto&known={}", first["version"].as_str().unwrap());
        let mut later = shared.sessions();
        later[0].idle_ms += 60_000;
        shared.publish(later.clone());
        let same = answer(&shared, &Request::get(&path)).as_json().unwrap();
        assert_eq!(same["same"], true, "only the time moved");
        later[0].state = "working";
        shared.publish(later);
        let changed = answer(&shared, &Request::get(&path)).as_json().unwrap();
        assert_eq!(changed["sessions"][0]["state"], "working");
    }

    #[test]
    fn a_held_request_answers_when_something_changes() {
        for route in ["/api/sessions?t=secreto", "/api/sessions/b2/chat?t=secreto"] {
            let shared = shared();
            let first = answer(&shared, &Request::get(route)).as_json().unwrap();
            let path = format!("{route}&wait=20&known={}", first["version"].as_str().unwrap());
            let asking = shared.clone();
            let held = std::thread::spawn(move || {
                let started = Instant::now();
                (answer(&asking, &Request::get(&path)).as_json().unwrap(), started.elapsed())
            });
            while shared.holding.load(Ordering::Acquire) == 0 {
                std::thread::yield_now();
            }
            let mut later = shared.sessions();
            later[1].title = "otro nombre".into();
            shared.publish(later);
            shared.published();
            let (body, took) = held.join().unwrap();
            assert!(body.to_string().contains("otro nombre"), "{route}: {body}");
            assert!(took < Duration::from_secs(10), "{route} waited {took:?}");
            assert_eq!(shared.holding.load(Ordering::Acquire), 0);
        }
    }

    #[test]
    fn a_held_request_ends_when_the_server_stops_or_is_full() {
        let shared = shared();
        let first = answer(&shared, &Request::get("/api/sessions?t=secreto")).as_json().unwrap();
        let version = first["version"].as_str().unwrap();
        let path = format!("/api/sessions?t=secreto&wait=20&known={version}");
        let started = Instant::now();
        shared.holding.store(MAX_HOLDING, Ordering::Release);
        assert_eq!(answer(&shared, &Request::get(&path)).as_json().unwrap()["same"], true);
        shared.holding.store(0, Ordering::Release);
        shared.stopped.store(true, Ordering::Release);
        assert_eq!(answer(&shared, &Request::get(&path)).as_json().unwrap()["same"], true);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn the_list_carries_the_windows_order_and_each_views() {
        let shared = shared();
        let group = |title: Option<&str>, id: &str| Group {
            title: title.map(String::from),
            ids: vec![id.into()],
        };
        shared.publish_desktop(vec![group(None, "b2")]);
        shared.publish_views(vec![View {
            name: "work".into(),
            states: Vec::new(),
            unread: false,
            project: None,
            hide_main: false,
            hide_detached: false,
            groups: vec![group(Some("Listas"), "b2")],
        }]);
        let body = answer(&shared, &Request::get("/api/sessions?t=secreto")).as_json().unwrap();
        assert_eq!(body["desktop"], json!([{"title": null, "ids": ["b2"]}]));
        assert_eq!(body["views"][0]["groups"], json!([{"title": "Listas", "ids": ["b2"]}]));
    }

    #[test]
    fn a_session_without_a_transcript_answers_with_a_note_instead_of_an_error() {
        let shared = shared();
        let reply = answer(&shared, &Request::get("/api/sessions/b2/chat").with_token("secreto"));
        assert_eq!(reply.status, "200 OK");
        let body = reply.as_json().unwrap();
        assert_eq!(body["turns"].as_array().unwrap().len(), 0);
        assert!(body["note"].as_str().unwrap().contains("Claude Code"), "{body}");
    }

    #[test]
    fn an_unknown_session_is_not_found() {
        let shared = shared();
        let reply = answer(&shared, &Request::get("/api/sessions/zz/chat").with_token("secreto"));
        assert_eq!(reply.status, "404 Not Found");
    }

    fn post(path: &str, body: &str) -> Request {
        let mut request = Request::get(path).with_token("secreto");
        request.method = "POST".into();
        request.body = body.into();
        request
    }

    fn with_chats(shared: &Shared) {
        shared.publish_chats(vec![Chat {
            name: "videos".into(),
            title: "videos".into(),
            path: PathBuf::from("/home/k/hangar-chats/videos"),
            taken: false,
        }]);
    }

    #[test]
    fn the_phone_lists_the_free_chats_the_window_published() {
        let shared = shared();
        with_chats(&shared);
        let reply = answer(&shared, &Request::get("/api/chats").with_token("secreto"));
        assert_eq!(reply.status, "200 OK");
        let body = reply.as_json().unwrap();
        assert_eq!(body["chats"][0]["name"], "videos");
        assert_eq!(body["chats"][0]["path"], "/home/k/hangar-chats/videos");
        assert_eq!(body["chats"][0]["taken"], false);
    }

    #[test]
    fn a_new_free_chat_from_the_phone_waits_in_the_queue_with_its_name() {
        let shared = shared();
        with_chats(&shared);
        let reply = answer(&shared, &post("/api/chats", r#"{"name":"Demos con audio"}"#));
        assert_eq!(reply.status, "200 OK");
        assert_eq!(
            shared.take_acts(),
            vec![Act::NewChat { name: "Demos con audio".into(), prompt: String::new() }]
        );
    }

    #[test]
    fn a_free_chat_name_that_is_empty_or_taken_is_refused() {
        let shared = shared();
        with_chats(&shared);
        let empty = answer(&shared, &post("/api/chats", r#"{"name":"  ¿?  "}"#));
        assert_eq!(empty.status, "400 Bad Request");
        let taken = answer(&shared, &post("/api/chats", r#"{"name":"Videos"}"#));
        assert_eq!(taken.status, "409 Conflict");
        assert!(shared.take_acts().is_empty());
    }

    #[test]
    fn the_phone_opens_only_a_free_chat_the_window_published() {
        let shared = shared();
        with_chats(&shared);
        let open =
            answer(&shared, &post("/api/chats/open", r#"{"path":"/home/k/hangar-chats/videos"}"#));
        assert_eq!(open.status, "200 OK");
        assert_eq!(
            shared.take_acts(),
            vec![Act::OpenChat { path: PathBuf::from("/home/k/hangar-chats/videos") }]
        );
        let outside = answer(&shared, &post("/api/chats/open", r#"{"path":"/etc"}"#));
        assert_eq!(outside.status, "404 Not Found");
        assert!(shared.take_acts().is_empty());
    }

    #[test]
    fn a_free_chat_is_not_a_worktree_the_phone_can_open_or_branch() {
        let shared = shared();
        with_chats(&shared);
        let open = answer(
            &shared,
            &post("/api/sessions", r#"{"worktree":"/home/k/hangar-chats/videos"}"#),
        );
        assert_eq!(open.status, "404 Not Found");
        let branch = answer(
            &shared,
            &post("/api/worktrees", r#"{"repo":"/home/k/hangar-chats/videos","branch":"x"}"#),
        );
        assert_eq!(branch.status, "404 Not Found");
        assert!(shared.take_acts().is_empty());
    }

    #[test]
    fn what_he_types_on_the_phone_waits_in_the_queue() {
        let shared = shared();
        let mut say = Request::get("/api/sessions/a1/say").with_token("secreto");
        say.method = "POST".into();
        say.body = r#"{"text":"segui con el server"}"#.into();
        let reply = answer(&shared, &say);
        assert_eq!(reply.status, "200 OK");
        assert_eq!(reply.as_json().unwrap()["sent"], true);
        let queued = shared.take_acts();
        assert_eq!(queued.len(), 1);
        assert_eq!(
            queued[0],
            Act::Say(Say {
                session: "a1".into(),
                text: "segui con el server".into(),
                not_before_ms: 0
            })
        );
        assert!(shared.take_acts().is_empty(), "a message is handed over once");
    }

    #[test]
    fn a_sleeping_session_is_woken_instead_of_typed_into() {
        let shared = shared();
        let mut say = Request::get("/api/sessions/b2/say").with_token("secreto");
        say.method = "POST".into();
        say.body = r#"{"text":"hola"}"#.into();
        let body = answer(&shared, &say).as_json().unwrap();
        assert_eq!(body["waking"], true);
        assert_eq!(body["sent"], false, "nothing is typed into a bash prompt");
    }

    #[test]
    fn an_empty_message_is_refused() {
        let shared = shared();
        let mut say = Request::get("/api/sessions/a1/say").with_token("secreto");
        say.method = "POST".into();
        say.body = r#"{"text":"   "}"#.into();
        assert_eq!(answer(&shared, &say).status, "400 Bad Request");
        assert!(shared.take_acts().is_empty());
    }

    #[test]
    fn what_could_not_be_typed_yet_keeps_its_place_in_the_queue() {
        let shared = shared();
        let first = Say { session: "a1".into(), text: "uno".into(), not_before_ms: 10 };
        let second = Say { session: "a1".into(), text: "dos".into(), not_before_ms: 10 };
        shared.requeue(vec![Act::Say(first), Act::Say(second)]);
        let mut late = Request::get("/api/sessions/a1/say").with_token("secreto");
        late.method = "POST".into();
        late.body = r#"{"text":"tres"}"#.into();
        answer(&shared, &late);
        let order: Vec<String> = shared
            .take_acts()
            .into_iter()
            .filter_map(|act| match act {
                Act::Say(say) => Some(say.text),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["uno", "dos", "tres"]);
    }

    #[test]
    fn the_unread_mark_travels_as_an_action() {
        let shared = shared();
        let mut mark = Request::get("/api/sessions/a1/unread").with_token("secreto");
        mark.method = "POST".into();
        mark.body = r#"{"unread":false}"#.into();
        let reply = answer(&shared, &mark);
        assert_eq!(reply.status, "200 OK");
        assert_eq!(reply.as_json().unwrap()["unread"], false);
        assert_eq!(
            shared.take_acts(),
            vec![Act::Unread { session: "a1".into(), unread: false }],
            "the window applies it on the tick; the server thread owns no pane"
        );
    }

    #[test]
    fn marking_an_unknown_session_unread_is_not_found() {
        let shared = shared();
        let mut mark = Request::get("/api/sessions/zz/unread").with_token("secreto");
        mark.method = "POST".into();
        assert_eq!(answer(&shared, &mark).status, "404 Not Found");
    }

    #[test]
    fn base64_comes_back_as_the_bytes_that_went_in() {
        assert_eq!(from_base64("aG9sYQ==").unwrap(), b"hola");
        assert_eq!(from_base64("data:image/png;base64,aG9sYQ==").unwrap(), b"hola");
        assert_eq!(from_base64("aG9s\nYQ==").unwrap(), b"hola", "a phone wraps long payloads");
        assert!(from_base64("no es base64 ñ").is_none());
        assert!(from_base64("").is_none());
    }

    #[test]
    fn only_something_that_looks_like_an_image_is_written() {
        assert_eq!(image_kind(&[0x89, b'P', b'N', b'G', 13, 10]), Some("png"));
        assert_eq!(image_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(image_kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(image_kind(b"\0\0\0\x18ftypheic\0\0"), Some("heic"));
        assert_eq!(image_kind(b"#!/bin/sh\nrm -rf /"), None, "a script is not an image");
    }

    #[test]
    fn an_image_reaches_the_agent_as_a_path_it_can_read() {
        let shared = shared();
        let png = "iVBORw0KGgo="; // the PNG signature and nothing else
        let mut post = Request::get("/api/sessions/a1/image").with_token("secreto");
        post.method = "POST".into();
        post.body = format!(r#"{{"data":"{png}","text":"mirá esto"}}"#);
        let reply = answer(&shared, &post);
        assert_eq!(reply.status, "200 OK", "{}", String::from_utf8_lossy(&reply.body));
        let body = reply.as_json().unwrap();
        let path = PathBuf::from(body["path"].as_str().unwrap());
        assert!(path.starts_with(crate::config::state_dir()), "{path:?} lives with Hangar's state");
        assert_eq!(std::fs::read(&path).unwrap(), b"\x89PNG\r\n\x1a\n");
        let queued = shared.take_acts();
        match &queued[0] {
            Act::Say(say) => {
                assert!(say.text.contains("mirá esto"));
                assert!(say.text.contains(path.to_str().unwrap()), "{}", say.text);
            }
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn something_that_is_not_an_image_is_refused() {
        let shared = shared();
        let mut post = Request::get("/api/sessions/a1/image").with_token("secreto");
        post.method = "POST".into();
        post.body = r#"{"data":"IyEvYmluL3NoCg=="}"#.into();
        assert_eq!(answer(&shared, &post).status, "415 Unsupported Media Type");
        assert!(shared.take_acts().is_empty(), "nothing was queued and nothing was written");
    }

    #[test]
    fn a_query_parameter_carrying_a_path_is_decoded() {
        assert_eq!(unescape("src%2Fmain.rs"), "src/main.rs");
        assert_eq!(unescape("dos+palabras"), "dos palabras");
        assert_eq!(unescape("%C3%B1"), "ñ");
        assert_eq!(unescape("100%"), "100%", "a stray percent is kept as it is");
    }

    #[test]
    fn a_file_whose_name_says_secret_is_known_by_its_name() {
        assert!(is_secret(".env"));
        assert!(is_secret(".env.production"));
        assert!(!is_secret(".env.example"), "the example is the one he is told to read");
        assert!(is_secret("prod.env") && is_secret(".envrc") && is_secret("auth.json"));
        assert!(is_secret("server.pem") && is_secret("id_rsa") && is_secret(".npmrc"));
        assert!(!is_secret("main.rs") && !is_secret("README.md"));
    }

    #[test]
    fn the_code_routes_stay_inside_the_worktree_and_skip_secrets() {
        let root = std::env::temp_dir().join(format!("hangar-phone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join(".env"), "TOKEN=secreto\n").unwrap();
        std::fs::write(std::env::temp_dir().join("hangar-phone-outside.txt"), "afuera").unwrap();

        let shared = Shared::new("secreto".into());
        shared.publish(vec![Session {
            id: "t1".into(),
            title: "tree".into(),
            project: "p".into(),
            branch: "b".into(),
            state: "done",
            unread: false,
            asleep: false,
            idle_ms: 0,
            cwd: root.clone(),
            claude_session: None,
            screen: String::new(),
            account: false,
            main: false,
            waiting: None,
            waiting_rank: 9,
            in_hand: false,
            quiet_ms: None,
            pr: None,
            links: Vec::new(),
            about: About::default(),
        }]);

        let tree = answer(&shared, &Request::get("/api/sessions/t1/tree").with_token("secreto"));
        let body = tree.as_json().unwrap();
        let names: Vec<String> = body["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap().to_string())
            .collect();
        assert!(names.contains(&"src".to_string()) && names.contains(&".env".to_string()));
        let env = body["entries"].as_array().unwrap().iter().find(|e| e["name"] == ".env").unwrap();
        assert_eq!(env["secret"], true, "the tree says which ones it will not open");

        let file = answer(
            &shared,
            &Request::get("/api/sessions/t1/file?path=src%2Fmain.rs").with_token("secreto"),
        );
        assert_eq!(file.as_json().unwrap()["text"], "fn main() {}\n");

        let env =
            answer(&shared, &Request::get("/api/sessions/t1/file?path=.env").with_token("secreto"));
        assert_eq!(env.status, "403 Forbidden", "a secret is never served");

        let out = answer(
            &shared,
            &Request::get("/api/sessions/t1/file?path=..%2Fhangar-phone-outside.txt")
                .with_token("secreto"),
        );
        assert_eq!(out.status, "404 Not Found", "nothing above the worktree is reachable");

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_file(std::env::temp_dir().join("hangar-phone-outside.txt"));
    }

    #[test]
    fn his_saved_views_travel_with_the_session_list() {
        let shared = shared();
        shared.publish_views(vec![
            View {
                name: "pendientes".into(),
                states: vec!["needs-you", "working"],
                unread: true,
                project: None,
                hide_main: true,
                hide_detached: false,
                groups: Vec::new(),
            },
            View {
                name: "work".into(),
                states: Vec::new(),
                unread: false,
                project: Some("web-backoffice".into()),
                hide_main: false,
                hide_detached: true,
                groups: Vec::new(),
            },
        ]);

        let list = answer(&shared, &Request::get("/api/sessions").with_token("secreto"));
        let body = list.as_json().unwrap();
        let views = body["views"].as_array().unwrap();
        assert_eq!(views.len(), 2);
        assert_eq!(views[0]["name"], "pendientes");
        assert_eq!(views[0]["states"][0], "needs-you");
        assert_eq!(views[0]["unread"], true);
        assert_eq!(views[0]["hideMain"], true);
        assert_eq!(views[1]["project"], "web-backoffice");
        assert_eq!(views[1]["hideDetached"], true);
        assert_eq!(body["sessions"][0]["main"], false, "a card says which worktree it sits on");
    }

    #[test]
    fn the_subagents_at_work_are_on_the_card_and_listed_with_the_ones_that_ended() {
        let shared = shared();
        let get = |path: &str| answer(&shared, &Request::get(path).with_token("secreto"));
        let listed = get("/api/sessions").as_json().unwrap();
        assert!(listed["sessions"][0]["agents"].is_null(), "none, and nothing is said");

        let now = now_ms();
        let helper = |id: &str, state: &'static str, ago_min: u64, waiting: bool| Helper {
            id: id.into(),
            name: format!("Lane {id}"),
            kind: Some("general-purpose".into()),
            state,
            doing: Some("Bash · cargo test".into()),
            tools: 3,
            started_ms: now - 3 * 60 * 60_000,
            last_ms: now - ago_min * 60_000,
            parent: None,
            waiting,
        };
        let mine = vec![
            helper("x1", "running", 0, false),
            helper("x2", "running", 40, false),
            helper("x3", "running", 40, true),
            helper("x4", "stopped", 40, false),
        ];
        shared.publish_helpers(vec![("a1".into(), mine), ("zz".into(), Vec::new())]);
        let listed = get("/api/sessions").as_json().unwrap();
        let card = &listed["sessions"][0]["agents"];
        assert_eq!(card["running"], 3);
        assert_eq!(card["quiet"], 1, "one that waits for its own is not stuck");
        assert_eq!(card["sinceMs"], now - 3 * 60 * 60_000);

        let all = get("/api/agents").as_json().unwrap();
        assert_eq!(all["agents"].as_array().unwrap().len(), 4);
        assert_eq!(all["agents"][1]["quiet"], true);
        assert_eq!(all["agents"][3]["quiet"], false, "one that ended is not quiet");
        assert_eq!(all["agents"][0]["session"], "a1");
        let other = get("/api/agents?session=zz").as_json().unwrap();
        assert_eq!(other["agents"].as_array().unwrap().len(), 0);
        assert_eq!(answer(&shared, &Request::get("/api/agents")).status, "401 Unauthorized");
    }

    #[test]
    fn a_paired_phone_asks_for_notices_and_loses_them_with_its_access() {
        let shared = shared();
        shared.set_push("publica".into(), Vec::new());
        shared.set_devices(vec![DeviceRecord {
            id: "d1".into(),
            token_sha256: pairing::token_hash("t1"),
            last_seen: now_ms(),
            ..DeviceRecord::default()
        }]);
        let endpoint = "https://web.push.apple.com/abc";
        let body = |all: bool| {
            json!({
                "do": "on",
                "endpoint": endpoint,
                "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
                "auth": "BTBZMqHH6r4Tts7J_aSIgg",
                "origin": "https://pc.tail.ts.net",
                "all": all,
            })
            .to_string()
        };
        let ask = |body: &str| answer(&shared, &post("/api/push", body).with_token("t1")).status;
        let test = json!({"do": "test", "endpoint": endpoint}).to_string();
        assert_eq!(ask(&test), "409 Conflict", "nothing to try yet");
        assert_eq!(ask(&body(false)), "200 OK");
        assert_eq!(ask(&body(true)), "200 OK");
        assert_eq!(ask(&test), "200 OK");
        let records = shared.push_records();
        assert_eq!(records.len(), 1, "asking again replaces the last one");
        assert_eq!((records[0].device.as_str(), records[0].all), ("d1", true));
        let state = Request::get(&format!("/api/push?endpoint={endpoint}")).with_token("t1");
        let state = answer(&shared, &state).as_json().unwrap();
        assert_eq!((&state["key"], &state["on"]), (&json!("publica"), &json!(true)));

        let evil = body(true).replace("web.push.apple.com", "10.0.0.1");
        assert_eq!(ask(&evil), "400 Bad Request");

        assert!(shared.revoke("d1"));
        assert!(shared.push_records().is_empty());
        let left = shared.take_acts();
        assert!(!left.iter().any(|act| matches!(act, Act::Push { .. })), "{left:?}");
    }

    #[test]
    fn my_computer_opens_once_and_then_takes_messages() {
        let shared = shared();
        let ask = |prompt: &str| {
            let body = json!({"prompt": prompt}).to_string();
            answer(&shared, &post("/api/computer", &body)).as_json().unwrap()
        };
        let first = ask("buscame el CV");
        let id = first["session"].as_str().unwrap().to_string();
        assert_eq!(first["asked"], true);
        assert_eq!(ask("")["session"], id.as_str(), "a second tap waits for the same one");
        let acts = shared.take_acts();
        let [Act::Computer { id: opened, prompt }] = acts.as_slice() else { panic!("{acts:?}") };
        assert_eq!(*opened, id);
        assert!(prompt.starts_with("buscame el CV\n\n") && prompt.contains("ruta completa"));
        shared.publish_computer(Some(id.clone()));
        let list = answer(&shared, &Request::get("/api/sessions").with_token("secreto")).as_json();
        assert_eq!(list.unwrap()["computer"], id.as_str());
        assert_eq!(ask("y mandamelo")["session"], id.as_str());
        let acts = shared.take_acts();
        assert!(matches!(&acts[..], [Act::Say(say)] if say.text == "y mandamelo"), "{acts:?}");
    }

    #[test]
    fn whole_folders_and_known_files_are_kept_back() {
        for path in ["/home/a/.ssh/config", "/home/a/.aws/x.txt", "/a/.claude/.credentials.json"] {
            assert!(holds_secrets(Path::new(path)), "{path}");
        }
        assert!(holds_secrets(Path::new("/a/clave.KDBX")) && holds_secrets(Path::new("/a/.env")));
        assert!(!holds_secrets(Path::new("/home/a/CV.pdf")));
        assert_eq!(escaped("CV añ (1).pdf"), "CV%20a%C3%B1%20%281%29.pdf");
    }

    #[test]
    fn asking_for_a_terminal_tells_the_window_to_read_it() {
        let shared = shared();

        // Nobody has asked yet, so the window reads nothing.
        assert_eq!(shared.watched(), None);

        let first =
            answer(&shared, &Request::get("/api/sessions/a1/screen?n=300").with_token("secreto"));
        let body = first.as_json().unwrap();
        assert_eq!(body["rows"], 300);
        assert_eq!(body["ready"], false, "the window has not read this one yet");
        assert_eq!(body["text"], "");
        assert_eq!(shared.watched(), Some(Watch { session: "a1".into(), rows: 300 }));

        // What the window publishes on its next tick is what the next call hands back.
        shared.publish_screen("a1".into(), "$ cargo test\nok\n".into());
        let second =
            answer(&shared, &Request::get("/api/sessions/a1/screen").with_token("secreto"));
        let body = second.as_json().unwrap();
        assert_eq!(body["ready"], true);
        assert_eq!(body["text"], "$ cargo test\nok\n");
        assert_eq!(body["rows"], 120, "without `n` it is the default screenful");

        // Another session's terminal is not served from the one that was read.
        let other = answer(&shared, &Request::get("/api/sessions/b2/screen").with_token("secreto"));
        let body = other.as_json().unwrap();
        assert_eq!(body["ready"], false);
        assert_eq!(body["text"], "");

        // More than the ceiling is clamped, not refused.
        let huge =
            answer(&shared, &Request::get("/api/sessions/a1/screen?n=99999").with_token("secreto"));
        assert_eq!(huge.as_json().unwrap()["rows"], MAX_SCREEN_ROWS);

        let missing =
            answer(&shared, &Request::get("/api/sessions/zz/screen").with_token("secreto"));
        assert_eq!(missing.status, "404 Not Found");
    }

    #[test]
    fn a_name_is_looked_up_in_the_worktrees_own_index() {
        let root = std::env::temp_dir().join(format!("hangar-phone-def-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/lib.rs"),
            "/// Adds two numbers.\npub fn sumar(a: u32, b: u32) -> u32 {\n    a + b\n}\n",
        )
        .unwrap();

        let shared = Shared::new("secreto".into());
        shared.publish(vec![Session {
            id: "d1".into(),
            title: "def".into(),
            project: "p".into(),
            branch: "b".into(),
            state: "done",
            unread: false,
            asleep: false,
            idle_ms: 0,
            cwd: root.clone(),
            claude_session: None,
            screen: String::new(),
            account: false,
            main: false,
            waiting: None,
            waiting_rank: 9,
            in_hand: false,
            quiet_ms: None,
            pr: None,
            links: Vec::new(),
            about: About::default(),
        }]);

        let found = answer(
            &shared,
            &Request::get("/api/sessions/d1/define?name=sumar").with_token("secreto"),
        );
        let body = found.as_json().unwrap();
        let first = &body["definitions"][0];
        assert_eq!(first["path"], "src/lib.rs");
        assert_eq!(first["line"], 2, "lines are counted from 1, as an editor numbers them");
        assert_eq!(first["kind"], "fn");
        assert!(first["doc"].as_str().unwrap().contains("Adds two numbers"));

        // The second lookup comes off the cache; nothing about the answer changes.
        let again = answer(
            &shared,
            &Request::get("/api/sessions/d1/define?name=sumar").with_token("secreto"),
        );
        assert_eq!(again.as_json().unwrap()["definitions"][0]["line"], 2);

        let nothing = answer(
            &shared,
            &Request::get("/api/sessions/d1/define?name=restar").with_token("secreto"),
        );
        assert_eq!(nothing.as_json().unwrap()["definitions"].as_array().unwrap().len(), 0);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_notifications_panel_travels_and_its_buttons_come_back_as_actions() {
        let shared = shared();
        shared.publish_notices(vec![
            Notice {
                session: "a1".into(),
                summary: "Te necesita: hangar".into(),
                project: "hangar".into(),
                state: "needs-you",
                at_ms: 1_000,
                read: false,
            },
            Notice {
                session: "b2".into(),
                summary: "Terminó: ave".into(),
                project: "web-backoffice".into(),
                state: "done",
                at_ms: 500,
                read: true,
            },
        ]);

        let panel = answer(&shared, &Request::get("/api/notices").with_token("secreto"));
        let body = panel.as_json().unwrap();
        assert_eq!(body["notices"].as_array().unwrap().len(), 2);
        assert_eq!(body["notices"][0]["summary"], "Te necesita: hangar");
        assert_eq!(body["unread"], 1);

        let list = answer(&shared, &Request::get("/api/sessions").with_token("secreto"));
        assert_eq!(list.as_json().unwrap()["notices"], 1, "the bell's count rides on the list");

        let mut read = Request::get("/api/notices").with_token("secreto");
        read.method = "POST".into();
        read.body = r#"{"do":"read"}"#.into();
        assert_eq!(answer(&shared, &read).status, "200 OK");

        let mut clear = Request::get("/api/notices").with_token("secreto");
        clear.method = "POST".into();
        clear.body = r#"{"do":"clear"}"#.into();
        assert_eq!(answer(&shared, &clear).status, "200 OK");

        let mut nonsense = Request::get("/api/notices").with_token("secreto");
        nonsense.method = "POST".into();
        nonsense.body = r#"{"do":"borrar todo"}"#.into();
        assert_eq!(answer(&shared, &nonsense).status, "400 Bad Request");

        assert_eq!(shared.take_acts(), vec![Act::ReadNotices, Act::ClearNotices]);
    }

    #[test]
    fn the_list_carries_the_pull_request_and_the_links_the_window_found() {
        let shared = Shared::new("secreto".into());
        shared.publish(vec![Session {
            id: "p1".into(),
            title: "feature".into(),
            project: "hangar".into(),
            branch: "feature/phone".into(),
            state: "working",
            unread: false,
            asleep: false,
            idle_ms: 0,
            cwd: PathBuf::from("/home/k/code/hangar"),
            claude_session: None,
            screen: String::new(),
            account: false,
            main: false,
            waiting: None,
            waiting_rank: 9,
            in_hand: false,
            quiet_ms: None,
            pr: Some(Pr {
                number: 12,
                state: "pr-open",
                label: "abierto",
                url: "https://github.com/k/hangar/pull/12".into(),
                title: "Pagos".into(),
                checks: crate::pr::Checks { passing: 3, failing: 1, ..Default::default() },
                review: None,
            }),
            links: vec![
                Link { label: "FS-107".into(), url: "https://jira/FS-107".into() },
                Link { label: "PR #12".into(), url: "https://github.com/k/hangar/pull/12".into() },
            ],
            about: About::default(),
        }]);

        let list = answer(&shared, &Request::get("/api/sessions").with_token("secreto"));
        let one = &list.as_json().unwrap()["sessions"][0];
        assert_eq!(one["pr"]["number"], 12);
        assert_eq!(one["pr"]["state"], "pr-open");
        assert_eq!(one["pr"]["label"], "abierto");
        assert_eq!(one["links"][0]["label"], "FS-107");

        let chat = answer(&shared, &Request::get("/api/sessions/p1/chat").with_token("secreto"));
        let body = chat.as_json().unwrap();
        assert_eq!(body["pr"]["number"], 12, "the conversation shows them too");
        assert_eq!(body["links"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_picture_is_served_from_the_worktree_and_the_state_folder_and_nowhere_else() {
        let root = std::env::temp_dir().join(format!("hangar-pic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("docs")).unwrap();
        // The smallest thing `image_kind` calls a png.
        std::fs::write(root.join("docs/captura.png"), [0x89, b'P', b'N', b'G', 13, 10, 26, 10])
            .unwrap();
        std::fs::write(root.join("docs/notas.md"), "no soy una imagen").unwrap();
        let shared = Shared::new("secreto".into());
        shared.publish(vec![Session {
            id: "p1".into(),
            title: "una".into(),
            project: "hangar".into(),
            branch: "main".into(),
            state: "working",
            unread: false,
            asleep: false,
            idle_ms: 0,
            cwd: root.clone(),
            claude_session: None,
            screen: String::new(),
            account: false,
            main: false,
            waiting: None,
            waiting_rank: 9,
            in_hand: false,
            quiet_ms: None,
            pr: None,
            links: vec![],
            about: About::default(),
        }]);

        let ask = |path: &str| {
            let target = format!("/api/sessions/p1/picture?path={path}");
            answer(&shared, &Request::get(&target).with_token("secreto"))
        };
        let served = ask("docs/captura.png");
        assert_eq!(served.status, "200 OK");
        assert_eq!(served.kind, "image/png");
        assert_eq!(
            ask("docs/notas.md").status,
            "415 Unsupported Media Type",
            "a file that is not an image is never served from here"
        );
        assert_eq!(
            ask("../../etc/hosts").status,
            "404 Not Found",
            "nothing outside the worktree or the state folder"
        );
        assert_eq!(served.cache, "private, no-cache", "the phone keeps it, and asks if it changed");
        let tag = served.header("ETag").unwrap().to_string();
        let again = |path: &str| {
            let target = format!("/api/sessions/p1/picture?path={path}");
            let request = Request { known: Some(tag.clone()), ..Request::get(&target) };
            answer(&shared, &request.with_token("secreto"))
        };
        let same = again("docs/captura.png");
        assert_eq!(same.status, "304 Not Modified");
        assert!(same.body.is_empty());
        assert_eq!(again("../../etc/hosts").status, "404 Not Found", "a tag opens nothing");
        let picture = image::RgbImage::from_fn(1200, 600, |x, y| {
            image::Rgb([((x * 7919) ^ (y * 4729)) as u8; 3])
        });
        picture.save(root.join("docs/grande.png")).unwrap();
        assert_eq!(again("docs/grande.png").status, "200 OK", "another file, another tag");
        let small = ask("docs/grande.png&w=480");
        assert_eq!(small.kind, "image/jpeg");
        assert_eq!(image::load_from_memory(&small.body).unwrap().width(), 480);
        assert_eq!(ask("docs/notas.md&w=480").status, "415 Unsupported Media Type");
        let at = std::fs::metadata(root.join("docs/grande.png")).unwrap().modified().unwrap();
        let at = at.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
        assert!(ask(&format!("docs/grande.png&w=480&v={at}")).cache.contains("immutable"));
        assert_eq!(ask("docs/grande.png&w=480&v=1").cache, "private, no-cache");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_long_answer_is_compressed_only_for_who_takes_it() {
        assert!(takes_gzip("gzip, deflate, br"));
        assert!(takes_gzip("br;q=1.0, GZIP;q=0.8"));
        assert!(!takes_gzip("gzip;q=0, br"));
        assert!(!takes_gzip("identity"));

        let said = "la misma línea otra vez\n".repeat(200);
        let mut reply = Reply::json("200 OK", &json!({"text": said}));
        let whole = reply.body.clone();
        reply.compress();
        assert_eq!(reply.header("Content-Encoding"), Some("gzip"));
        assert!(reply.body.len() * 5 < whole.len());
        let mut back = Vec::new();
        flate2::read::GzDecoder::new(reply.body.as_slice()).read_to_end(&mut back).unwrap();
        assert_eq!(back, whole, "it opens to the same bytes");

        let mut short = Reply::json("200 OK", &json!({"same": true}));
        let mut picture = Reply::new("200 OK", "image/png", vec![0; 9000]);
        let mut part = Reply::new("206 Partial Content", "text/plain", vec![b'a'; 9000]);
        for reply in [&mut short, &mut picture, &mut part] {
            reply.compress();
            assert_eq!(reply.header("Content-Encoding"), None);
        }
    }

    #[test]
    fn dictation_says_whether_the_engine_is_there_and_drops_its_notes() {
        let shared = Shared::new("secreto".into());
        shared.set_voice(VoiceRecord {
            binary: Some("/no/such/engine".into()),
            ..VoiceRecord::default()
        });
        let info = answer(&shared, &Request::get("/api/info").with_token("secreto"));
        assert_eq!(info.as_json().unwrap()["dictation"], false);
        let mut ask = Request::get("/api/dictate").with_token("secreto");
        ask.method = "POST".into();
        assert_eq!(answer(&shared, &ask).status, "503 Service Unavailable");
        ask.token = None;
        assert_eq!(answer(&shared, &ask).status, "401 Unauthorized");

        assert_eq!(spoken("[BLANK_AUDIO]"), "");
        assert_eq!(spoken("(música) Subí el límite  a diez"), "Subí el límite a diez");
        assert_eq!(spoken("el caso (sin cerrar"), "el caso (sin cerrar");
    }

    /// `HANGAR_WAV=<a WAV in base64> cargo test -p hangar-core dictation_real -- --ignored --nocapture`.
    #[test]
    #[ignore = "runs the installed dictation engine on the WAV HANGAR_WAV names"]
    fn dictation_real_engine_hears_a_recording() {
        let Ok(wav) = std::env::var("HANGAR_WAV") else { return };
        let shared = Shared::new("secreto".into());
        let mut ask = Request::get("/api/dictate").with_token("secreto");
        ask.method = "POST".into();
        ask.body = json!({"data": std::fs::read_to_string(wav).unwrap().trim()}).to_string();
        let started = std::time::Instant::now();
        let reply = answer(&shared, &ask);
        assert_eq!(reply.status, "200 OK");
        let text = reply.as_json().unwrap()["text"].as_str().unwrap().to_string();
        println!("{:?}: {text}", started.elapsed());
        assert!(!text.is_empty());
    }

    #[test]
    fn a_turn_travels_with_its_thinking_and_each_tool_s_answer() {
        let turn = chat::Turn {
            speaker: Speaker::Agent,
            at: "2026-11-02T10:00:00.000Z".into(),
            text: "Listo".into(),
            steps: vec![
                chat::Step::Thinking("a ver".into()),
                chat::Step::Tool(chat::Tool {
                    name: "Bash".into(),
                    summary: "Bash(cargo test)".into(),
                    input: "{\n  \"command\": \"cargo test\"\n}".into(),
                    result: "193 passed".into(),
                    failed: false,
                    id: "toolu_1".into(),
                }),
            ],
        };
        let again = turn.clone();
        let json = turns_json(&[(turn, None)]);
        let steps = json[0]["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["kind"], "thinking");
        assert_eq!(steps[0]["text"], "a ver");
        assert_eq!(steps[1]["kind"], "tool");
        assert_eq!(steps[1]["summary"], "Bash(cargo test)");
        assert_eq!(steps[1]["result"], "193 passed");
        assert_eq!(steps[1]["failed"], false);
        assert!(steps[1].get("id").is_none(), "the join key is not the page's business");
        assert!(json[0].get("notice").is_none());

        let ended = chat::Ended { title: "cargo test".into(), failed: true };
        let json = turns_json(&[(again, Some(ended))]);
        assert_eq!(json[0]["notice"], json!({"title": "cargo test", "failed": true}));
    }

    #[test]
    fn a_file_is_saved_only_with_the_stamp_it_was_read_with() {
        let root = std::env::temp_dir().join(format!("hangar-phone-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join(".env"), "TOKEN=secreto\n").unwrap();

        let shared = Shared::new("secreto".into());
        shared.publish(vec![Session {
            id: "w1".into(),
            title: "save".into(),
            project: "p".into(),
            branch: "b".into(),
            state: "done",
            unread: false,
            asleep: false,
            idle_ms: 0,
            cwd: root.clone(),
            claude_session: None,
            screen: String::new(),
            account: false,
            main: false,
            waiting: None,
            waiting_rank: 9,
            in_hand: false,
            quiet_ms: None,
            pr: None,
            links: Vec::new(),
            about: About::default(),
        }]);

        let read = answer(
            &shared,
            &Request::get("/api/sessions/w1/file?path=src%2Fmain.rs").with_token("secreto"),
        );
        let body = read.as_json().unwrap();
        let stamp = body["stamp"].as_str().unwrap().to_string();
        assert!(!stamp.is_empty(), "every read carries the stamp a save needs");
        assert_eq!(body["writable"], true);

        let mut save = Request::get("/api/sessions/w1/save").with_token("secreto");
        save.method = "POST".into();
        save.body = json!({"path": "src/main.rs", "text": "fn main() { go() }\n", "stamp": stamp})
            .to_string();
        let reply = answer(&shared, &save);
        assert_eq!(reply.status, "200 OK");
        assert_eq!(
            std::fs::read_to_string(root.join("src/main.rs")).unwrap(),
            "fn main() { go() }\n"
        );

        // The same stamp again: the file moved under it, so the write is refused.
        let stale = answer(&shared, &save);
        assert_eq!(stale.status, "409 Conflict", "a stale tab never overwrites the agent");
        assert_eq!(
            std::fs::read_to_string(root.join("src/main.rs")).unwrap(),
            "fn main() { go() }\n"
        );

        let mut secret = Request::get("/api/sessions/w1/save").with_token("secreto");
        secret.method = "POST".into();
        secret.body = json!({"path": ".env", "text": "TOKEN=otro\n", "stamp": ""}).to_string();
        assert_eq!(answer(&shared, &secret).status, "403 Forbidden");
        assert_eq!(std::fs::read_to_string(root.join(".env")).unwrap(), "TOKEN=secreto\n");

        let mut new_file = Request::get("/api/sessions/w1/save").with_token("secreto");
        new_file.method = "POST".into();
        new_file.body = json!({"path": "src/nuevo.rs", "text": "", "stamp": ""}).to_string();
        assert_eq!(
            answer(&shared, &new_file).status,
            "404 Not Found",
            "this route edits what exists; it does not create files"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_session_only_opens_on_a_worktree_the_window_published() {
        let shared = shared();
        shared.publish_worktrees(vec![Worktree {
            repo: "hangar".into(),
            repo_path: PathBuf::from("/home/k/code/hangar"),
            dir: "wt-1".into(),
            branch: "feature".into(),
            path: PathBuf::from("/home/k/code/hangar"),
            main: false,
            taken: false,
        }]);
        let listed = answer(&shared, &Request::get("/api/worktrees").with_token("secreto"));
        assert_eq!(listed.as_json().unwrap()["worktrees"][0]["branch"], "feature");

        let mut open = Request::get("/api/sessions").with_token("secreto");
        open.method = "POST".into();
        open.body = r#"{"worktree":"/etc"}"#.into();
        assert_eq!(answer(&shared, &open).status, "404 Not Found", "anywhere else is refused");
        assert!(shared.take_acts().is_empty());

        open.body = r#"{"worktree":"/home/k/code/hangar"}"#.into();
        assert_eq!(answer(&shared, &open).status, "200 OK");
        assert_eq!(
            shared.take_acts(),
            vec![Act::Open {
                worktree: PathBuf::from("/home/k/code/hangar"),
                prompt: String::new()
            }]
        );
    }

    #[test]
    fn a_branch_is_only_created_in_a_repository_the_window_published() {
        let shared = shared();
        shared.publish_worktrees(vec![Worktree {
            repo: "hangar".into(),
            repo_path: PathBuf::from("/home/k/code/hangar"),
            dir: "master".into(),
            branch: "master".into(),
            path: PathBuf::from("/home/k/code/hangar"),
            main: true,
            taken: false,
        }]);
        let mut make = Request::get("/api/worktrees").with_token("secreto");
        make.method = "POST".into();
        make.body = r#"{"repo":"/etc","branch":"feature/x"}"#.into();
        assert_eq!(answer(&shared, &make).status, "404 Not Found");

        make.body = r#"{"repo":"/home/k/code/hangar","branch":"  "}"#.into();
        assert_eq!(answer(&shared, &make).status, "400 Bad Request");

        make.body = r#"{"repo":"/home/k/code/hangar","branch":"../escape"}"#.into();
        assert_eq!(answer(&shared, &make).status, "400 Bad Request", "no path tricks");

        make.body =
            r#"{"repo":"/home/k/code/hangar","branch":"alex/phone","prompt":" Arreglá el total "}"#
                .into();
        assert_eq!(answer(&shared, &make).status, "200 OK");
        assert_eq!(
            shared.take_acts(),
            vec![Act::Branch {
                repo: PathBuf::from("/home/k/code/hangar"),
                branch: "alex/phone".into(),
                prompt: "Arreglá el total".into(),
            }]
        );
    }

    #[test]
    fn a_session_with_no_transcript_shows_what_the_terminal_is_asking() {
        let shared = shared();
        let reply = answer(&shared, &Request::get("/api/sessions/b2/chat").with_token("secreto"));
        let body = reply.as_json().unwrap();
        assert_eq!(body["screen"], "¿Qué cuenta querés usar?");
    }

    #[test]
    fn an_uploaded_name_cannot_be_a_path() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("notas de ayer.txt"), "notas-de-ayer.txt");
        assert_eq!(safe_name("C:\\temp\\x.log"), "x.log");
        assert_eq!(safe_name("..."), "archivo");
        assert_eq!(safe_name(""), "archivo");
    }

    #[test]
    fn the_command_list_has_claude_codes_own_and_whatever_is_on_disk() {
        let shared = shared();
        let reply =
            answer(&shared, &Request::get("/api/sessions/a1/commands").with_token("secreto"));
        assert_eq!(reply.status, "200 OK");
        let body = reply.as_json().unwrap();
        let names: Vec<String> = body["commands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_string())
            .collect();
        assert!(names.contains(&"/compact".to_string()), "{names:?}");
        assert!(names.iter().all(|n| n.starts_with('/')));
    }

    #[test]
    fn renaming_and_closing_travel_as_actions() {
        let shared = shared();
        let mut rename = Request::get("/api/sessions/a1/rename").with_token("secreto");
        rename.method = "POST".into();
        rename.body = r#"{"name":"  PR 144 REVIEW  "}"#.into();
        assert_eq!(answer(&shared, &rename).status, "200 OK");

        let mut close = Request::get("/api/sessions/a1/close").with_token("secreto");
        close.method = "POST".into();
        assert_eq!(answer(&shared, &close).status, "200 OK");

        assert_eq!(
            shared.take_acts(),
            vec![
                Act::Rename { session: "a1".into(), name: "PR 144 REVIEW".into() },
                Act::Close { session: "a1".into() },
            ]
        );
    }

    #[test]
    fn only_the_keys_on_the_list_reach_the_terminal() {
        let shared = shared();
        let mut key = Request::get("/api/sessions/a1/key").with_token("secreto");
        key.method = "POST".into();
        key.body = r#"{"key":"rm -rf"}"#.into();
        assert_eq!(answer(&shared, &key).status, "400 Bad Request");
        assert!(shared.take_acts().is_empty());

        key.body = r#"{"key":"enter"}"#.into();
        assert_eq!(answer(&shared, &key).status, "200 OK");
        assert_eq!(
            shared.take_acts(),
            vec![Act::Keys { session: "a1".into(), bytes: b"\r".to_vec() }]
        );

        let mut asleep = Request::get("/api/sessions/b2/key").with_token("secreto");
        asleep.method = "POST".into();
        asleep.body = r#"{"key":"enter"}"#.into();
        assert_eq!(answer(&shared, &asleep).status, "409 Conflict", "a bash prompt is not a menu");
    }

    #[test]
    fn a_token_is_sixty_four_hex_characters() {
        let token = new_token();
        assert_eq!(token.len(), 64, "{token}");
        assert!(token.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(token, new_token(), "two runs do not get the same token");
    }

    #[test]
    fn the_window_s_phone_server_does_not_start_without_a_token() {
        let refused = listen(Shared::new(String::new()), 0).unwrap_err();
        assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn no_randomness_means_no_token() {
        assert_eq!(token_from(|_| false), "");
        assert!(!same_token("", ""), "an empty token opens nothing");
    }

    #[test]
    fn a_reply_says_how_long_it_is() {
        let reply = Reply::text("200 OK", "hola");
        let wire = String::from_utf8(reply.wire()).unwrap();
        assert!(wire.starts_with("HTTP/1.1 200 OK\r\n"), "{wire}");
        assert!(wire.contains("Content-Length: 4\r\n"), "{wire}");
        assert!(wire.ends_with("\r\n\r\nhola"), "{wire}");
    }

    /// The value of one header in a reply as it goes on the wire.
    fn header(wire: &str, name: &str) -> Option<String> {
        let head = wire.split("\r\n\r\n").next()?;
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim().to_string())
        })
    }

    /// The linkifier is JavaScript, so its cases live in `assets/phone/inline.test.js`. This
    /// runs them where `node` is installed and says so where it is not.
    #[test]
    fn the_page_linkifies_without_letting_text_add_attributes() {
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/phone/inline.test.js");
        let Ok(run) = std::process::Command::new("node").arg(&script).output() else {
            eprintln!("skipped: no node on PATH to run {}", script.display());
            return;
        };
        assert!(
            run.status.success(),
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    }

    #[test]
    fn a_token_matches_only_itself_whatever_its_length() {
        assert!(same_token("secreto", "secreto"));
        assert!(!same_token("secret", "secreto"), "a prefix");
        assert!(!same_token("secretox", "secreto"), "longer");
        assert!(!same_token("secretO", "secreto"), "one byte off");
        assert!(!same_token("", "secreto"));
        assert!(!same_token("", ""), "no token configured lets nobody in");
    }

    #[test]
    fn the_page_runs_only_its_own_script() {
        let shared = shared();
        let wire = String::from_utf8(answer(&shared, &Request::get("/")).wire()).unwrap();
        let policy = header(&wire, "Content-Security-Policy").expect("the page sends a policy");
        let script = policy
            .split(';')
            .map(str::trim)
            .find(|part| part.starts_with("script-src"))
            .expect("the policy names where scripts may come from");
        assert!(!script.contains("'unsafe-inline'"), "{policy}");
        let nonce = script
            .split_whitespace()
            .find_map(|source| source.strip_prefix("'nonce-")?.strip_suffix('\''))
            .expect("the page's own script is allowed by a nonce");
        assert!(nonce.len() >= 32, "{nonce}");
        let tag = format!("<script nonce=\"{nonce}\">");
        assert!(wire.contains(&tag), "the page's script carries the same nonce");
        for part in ["connect-src 'self'", "frame-ancestors 'none'", "base-uri 'none'"] {
            assert!(policy.contains(part), "{part} in {policy}");
        }
        assert_eq!(header(&wire, "X-Content-Type-Options").as_deref(), Some("nosniff"));
        assert_eq!(header(&wire, "Referrer-Policy").as_deref(), Some("no-referrer"));

        let again = String::from_utf8(answer(&shared, &Request::get("/")).wire()).unwrap();
        assert_ne!(
            header(&again, "Content-Security-Policy"),
            Some(policy),
            "every load of the page gets a new nonce"
        );
    }

    /// The page has no JavaScript test runner, so this pins the source of its escaping: text
    /// from an agent lands inside quoted attributes (`href="…"`), where `"` and `'` must not
    /// survive, and links must not open a `javascript:` URL.
    #[test]
    fn the_page_escapes_quotes_and_refuses_script_links() {
        let start = PAGE.find("function escape(").expect("the page defines escape");
        let body = &PAGE[start..start + PAGE[start..].find("\n      }").unwrap()];
        for entity in ["&quot;", "&#39;", "&amp;", "&lt;", "&gt;"] {
            assert!(body.contains(entity), "escape writes {entity}: {body}");
        }
        assert!(PAGE.contains("function safeUrl("), "links go through safeUrl");
        assert!(PAGE.contains("safeUrl(link.url)"), "the chat's links are checked");
        for unescaped in [
            "'<span class=\"state ' + session.state",
            "'<span class=\"pr ' + session.pr.state",
            "'<span class=\"' + chat.state",
            "'<span class=\"state ' + notice.state",
        ] {
            assert!(!PAGE.contains(unescaped), "{unescaped} reaches the page unescaped");
        }
    }

    fn pair(shared: &Shared, code: &str) -> Reply {
        let mut request = Request::get("/api/pair");
        request.method = "POST".into();
        request.body = json!({"code": code, "name": "Pixel"}).to_string();
        answer(shared, &request)
    }

    #[test]
    fn a_code_pairs_a_phone_whose_token_then_opens_the_api() {
        let shared = shared();
        let code = shared.start_pairing(now_ms()).unwrap().code;
        let reply = pair(&shared, &code);
        assert_eq!(reply.status, "200 OK");
        let body = reply.as_json().unwrap();
        let token = body["token"].as_str().unwrap().to_string();
        let device = body["device"].as_str().unwrap().to_string();
        assert_eq!(token.len(), 64);
        let info = answer(&shared, &Request::get("/api/info").with_token(&token));
        assert_eq!(info.status, "200 OK");
        let info = info.as_json().unwrap();
        assert_eq!(info["api"], 1);
        assert!(info["host"].as_str().is_some_and(|h| !h.is_empty()));
        // The config gets the hash, never the token.
        let acts = shared.take_acts();
        let Some(Act::Paired { device: record }) = acts.first() else { panic!("{acts:?}") };
        assert_eq!(record.id, device);
        assert_eq!(record.token_sha256, pairing::token_hash(&token));
        assert_ne!(record.token_sha256, token);
        assert_eq!(shared.pairings(now_ms())[0].paired.as_ref().unwrap().name, "Pixel");
        // The list marks the caller.
        let list = answer(&shared, &Request::get("/api/devices").with_token(&token));
        let list = list.as_json().unwrap();
        assert_eq!(list[0]["id"], device.as_str());
        assert_eq!(list[0]["current"], true);
        let owner = answer(&shared, &Request::get("/api/devices").with_token("secreto"));
        assert_eq!(owner.as_json().unwrap()[0]["current"], false, "the master token still works");
    }

    #[test]
    fn a_wrong_expired_or_used_code_is_refused() {
        let shared = shared();
        assert_eq!(pair(&shared, "ABCDEFGH").status, "401 Unauthorized");
        let old = shared.start_pairing(now_ms() - pairing::CODE_TTL_MS - 1).unwrap().code;
        assert_eq!(pair(&shared, &old).status, "410 Gone", "expired");
        let code = shared.start_pairing(now_ms()).unwrap().code;
        assert_eq!(pair(&shared, &code).status, "200 OK");
        assert_eq!(pair(&shared, &code).status, "410 Gone", "used");
        let mut empty = Request::get("/api/pair");
        empty.method = "POST".into();
        assert_eq!(answer(&shared, &empty).status, "400 Bad Request");
    }

    #[test]
    fn five_wrong_codes_in_a_minute_get_429() {
        let shared = shared();
        let code = shared.start_pairing(now_ms()).unwrap().code;
        for _ in 0..4 {
            assert_eq!(pair(&shared, "ZZZZZZZZ").status, "401 Unauthorized");
        }
        assert_eq!(pair(&shared, "ZZZZZZZZ").status, "401 Unauthorized");
        assert_eq!(pair(&shared, &code).status, "429 Too Many Requests");
    }

    #[test]
    fn a_revoked_device_gets_401_and_the_master_token_keeps_working() {
        let shared = shared();
        let code = shared.start_pairing(now_ms()).unwrap().code;
        let body = pair(&shared, &code).as_json().unwrap();
        let (token, device) = (body["token"].as_str().unwrap(), body["device"].as_str().unwrap());
        let mut delete = Request::get(&format!("/api/devices/{device}")).with_token(token);
        delete.method = "DELETE".into();
        assert_eq!(answer(&shared, &delete).status, "200 OK");
        assert_eq!(answer(&shared, &delete).status, "401 Unauthorized", "its token is gone");
        assert!(shared.take_acts().contains(&Act::Revoked { device: device.into() }));
        let master = answer(&shared, &Request::get("/api/sessions").with_token("secreto"));
        assert_eq!(master.status, "200 OK");
        let mut unknown = Request::get("/api/devices/dnope").with_token("secreto");
        unknown.method = "DELETE".into();
        assert_eq!(answer(&shared, &unknown).status, "404 Not Found");
    }

    #[test]
    fn a_revoke_drops_the_pairing_still_waiting_in_the_queue() {
        let shared = shared();
        let code = shared.start_pairing(now_ms()).unwrap().code;
        let device =
            pair(&shared, &code).as_json().unwrap()["device"].as_str().unwrap().to_string();
        assert!(shared.revoke(&device));
        assert!(!shared.has_device(&device));
        let left = shared.take_acts();
        assert!(
            !left.iter().any(|act| matches!(act, Act::Paired { .. })),
            "the pairing cannot write the device back: {left:?}"
        );
    }

    #[test]
    fn a_device_from_the_config_is_seen_at_most_once_a_minute() {
        let shared = shared();
        let now = now_ms();
        shared.set_devices(vec![DeviceRecord {
            id: "d1".into(),
            name: "Pixel".into(),
            token_sha256: pairing::token_hash("t1"),
            created: 1,
            last_seen: 1,
            lock: None,
        }]);
        assert_eq!(device_calling(&shared, "t1", now).as_deref(), Some("d1"));
        assert_eq!(device_calling(&shared, "t1", now + 1_000).as_deref(), Some("d1"));
        let seen: Vec<Act> = shared.take_acts();
        assert_eq!(seen, vec![Act::Seen { device: "d1".into(), at_ms: now }]);
        assert!(device_calling(&shared, "t2", now).is_none());
    }

    #[test]
    fn cors_goes_only_to_a_listed_origin() {
        let shared = shared();
        let mut asked = Request::get("/api/sessions").with_token("secreto");
        asked.origin = Some("http://localhost:8081".into());
        assert_eq!(answer(&shared, &asked).header("Access-Control-Allow-Origin"), None);
        shared.set_dev_origins(vec!["http://localhost:8081".into()]);
        let reply = answer(&shared, &asked);
        assert_eq!(reply.header("Access-Control-Allow-Origin"), Some("http://localhost:8081"));
        let mut preflight = Request::get("/api/sessions");
        preflight.method = "OPTIONS".into();
        preflight.origin = Some("http://localhost:8081".into());
        let reply = answer(&shared, &preflight);
        assert_eq!(reply.status, "204 No Content");
        assert!(reply.header("Access-Control-Allow-Headers").unwrap().contains("X-Hangar-Token"));
        preflight.origin = Some("https://evil.example".into());
        let reply = answer(&shared, &preflight);
        assert_eq!(reply.status, "404 Not Found");
        assert_eq!(reply.header("Access-Control-Allow-Origin"), None);
    }

    #[test]
    fn the_web_build_is_served_with_its_types_and_nothing_outside_it() {
        let base = std::env::temp_dir().join(format!("hangar-web-{}", std::process::id()));
        let root = base.join("phone-web");
        std::fs::create_dir_all(root.join("_expo/static/js")).unwrap();
        std::fs::write(root.join("index.html"), "<html>app</html>").unwrap();
        std::fs::write(root.join("sw.js"), "self.x=1").unwrap();
        std::fs::write(root.join("_expo/static/js/entry-1.js"), "run()").unwrap();
        std::fs::write(root.join("manifest.webmanifest"), "{}").unwrap();
        std::fs::write(root.join("icon.png"), [137u8, 80, 78, 71]).unwrap();
        std::fs::write(root.join(".secret"), "no").unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/config"), "no").unwrap();
        std::fs::write(root.join("logo.svg"), "<svg/>").unwrap();
        std::fs::write(base.join("outside.txt"), "afuera").unwrap();
        let shared = shared();
        shared.set_web(Some(crate::platform::canonicalize(&root).unwrap()));
        let get = |path: &str| answer(&shared, &Request::get(path));

        let page = get("/");
        assert_eq!((page.status, page.kind), ("200 OK", "text/html; charset=utf-8"));
        assert_eq!(page.body, b"<html>app</html>");
        assert!(page.policy.as_deref().unwrap().contains("script-src 'self'"));
        let worker = get("/sw.js");
        assert_eq!(worker.header("Service-Worker-Allowed"), Some("/"));
        assert_eq!(worker.cache, "no-cache");
        assert!(worker.kind.starts_with("application/javascript"));
        let bundle = get("/_expo/static/js/entry-1.js");
        assert!(bundle.cache.contains("immutable"));
        assert!(get("/manifest.webmanifest").kind.starts_with("application/manifest+json"));
        assert_eq!(get("/icon.png").kind, "image/png");
        // A deep link of the app's router gets the page; a missing file does not.
        assert_eq!(get("/sessions/abc").body, b"<html>app</html>");
        assert_eq!(get("/missing.js").status, "404 Not Found");
        // Nothing outside the folder, no hidden files, no listing.
        for path in [
            "/../outside.txt",
            "/%2e%2e/outside.txt",
            "/..%2Foutside.txt",
            "/..%5Coutside.txt",
            "//server/share/x.js",
            "/C:/Windows/win.ini",
            "/.secret",
        ] {
            let reply = get(path);
            assert_ne!(reply.body, b"afuera", "{path}");
            assert_ne!(reply.body, b"no", "{path}");
            assert!(reply.status == "404 Not Found" || reply.body == b"<html>app</html>", "{path}");
        }
        assert_eq!(get("/_expo/static").body, b"<html>app</html>", "a folder is not listed");
        // Windows gives a hidden file an 8.3 short name without the dot; asking by it must not
        // reach the file. Only checked where the volume made short names.
        for (short, real) in [("SECRET~1", ".secret"), ("GIT~1/config", ".git/config")] {
            if std::fs::metadata(root.join(short)).is_ok() {
                let reply = get(&format!("/{short}"));
                assert_ne!(reply.body, b"no", "{short} reached {real}");
            }
        }
        // A picture is not a page: an SVG cannot run anything.
        let svg = get("/logo.svg");
        assert_eq!(svg.kind, "image/svg+xml");
        let policy = svg.policy.as_deref().unwrap_or_default();
        assert!(policy.contains("default-src 'none'") && policy.contains("sandbox"), "{policy}");
        // The API still needs its token with the web build in place.
        assert_eq!(get("/api/sessions").status, "401 Unauthorized");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn without_a_web_build_the_embedded_page_is_served() {
        let shared = shared();
        let page = answer(&shared, &Request::get("/"));
        assert_eq!(page.status, "200 OK");
        assert!(page.policy.as_deref().unwrap().contains("nonce-"));
        assert_eq!(answer(&shared, &Request::get("/nothing")).status, "404 Not Found");
    }

    #[test]
    fn a_stopped_server_closes_its_port() {
        let shared = shared();
        let port = listen(shared.clone(), 0).unwrap();
        shared.stop(port);
        std::thread::sleep(Duration::from_millis(200));
        let reached = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], port)));
        assert!(reached.is_err(), "the port is closed");
    }

    #[test]
    fn a_numbered_question_is_answered_once_and_only_while_it_is_asked() {
        let shared = shared();
        let mut sessions = shared.sessions();
        sessions[0].screen = "¿Sigo?\n❯ 1. Sí\n  2. No".into();
        shared.publish(sessions.clone());
        let list = answer(&shared, &Request::get("/api/sessions").with_token("secreto"));
        let one = &list.as_json().unwrap()["sessions"][0];
        assert_eq!(one["question"]["text"], "¿Sigo?");
        assert_eq!(one["question"]["options"][1], json!({"digit": 2, "label": "No"}));

        let choose = |body: &str| {
            answer(&shared, &post("/api/sessions/a1/choose", body).with_token("secreto")).status
        };
        assert_eq!(choose(r#"{"digit": 1, "label": "Borrar todo"}"#), "409 Conflict");
        assert_eq!(choose(r#"{"digit": 2, "label": "No"}"#), "200 OK");
        assert_eq!(choose(r#"{"digit": 2, "label": "No"}"#), "409 Conflict", "a double tap");
        let acts = shared.take_acts();
        assert_eq!(acts, [Act::Keys { session: "a1".into(), bytes: b"2".to_vec() }]);

        sessions[0].state = "working";
        shared.publish(sessions);
        assert_eq!(choose(r#"{"digit": 2, "label": "No"}"#), "409 Conflict");
    }

    /// A terminal whose Shift+Tab goes round three modes, or that shows a question.
    struct FakeTerminal {
        asks: bool,
        pressed: AtomicUsize,
    }

    impl Terminals for FakeTerminal {
        fn text(&self, session: &str) -> Option<String> {
            let modes = ["⏸ manual mode on", "⏵⏵ accept edits on", "⏸ plan mode on"];
            let mode = modes[self.pressed.load(Ordering::Relaxed) % modes.len()];
            (session == "a1").then(|| if self.asks { "1. Yes".into() } else { mode.into() })
        }

        fn write(&self, _: &str, bytes: &[u8]) -> bool {
            assert_eq!(bytes, b"\x1b[Z");
            self.pressed.fetch_add(1, Ordering::Relaxed);
            true
        }

        fn drawn(&self, _: &str, _: usize) -> Option<Drawn> {
            None
        }

        fn stamp(&self, _: &str) -> Option<u64> {
            None
        }

        fn fit(&self, _: &str, _: u16, _: u16) -> bool {
            false
        }
    }

    /// An empty terminal that shows what was typed into it.
    #[derive(Default)]
    struct Echo {
        typed: Mutex<String>,
        looks: AtomicUsize,
    }

    impl Terminals for Echo {
        fn text(&self, _: &str) -> Option<String> {
            None
        }

        fn write(&self, session: &str, bytes: &[u8]) -> bool {
            self.typed.lock().unwrap().push_str(std::str::from_utf8(bytes).unwrap());
            session == "a1"
        }

        fn drawn(&self, session: &str, _: usize) -> Option<Drawn> {
            self.looks.fetch_add(1, Ordering::Relaxed);
            let run = crate::terminal::drawn::Run {
                text: self.typed.lock().unwrap().clone(),
                ..Default::default()
            };
            let found = Drawn { cols: 80, lines: vec![vec![run]], cursor: Some((0, 2)) };
            (session == "a1").then_some(found)
        }

        fn stamp(&self, _: &str) -> Option<u64> {
            Some(self.typed.lock().unwrap().len() as u64)
        }

        fn fit(&self, _: &str, _: u16, _: u16) -> bool {
            true
        }
    }

    /// A paired phone, the token `t1`, and what it sends once unlocked.
    fn with_phone(lock: bool) -> (Arc<Shared>, unlock::phone::Phone, String) {
        let shared = shared();
        shared.set_devices(vec![DeviceRecord {
            id: "d1".into(),
            token_sha256: pairing::token_hash("t1"),
            last_seen: now_ms(),
            ..DeviceRecord::default()
        }]);
        let phone = unlock::phone::Phone::default();
        let mut grant = String::new();
        if lock {
            let made = phone.make(&challenge(&shared));
            grant = lock_call(&shared, &made, "").as_json().unwrap()["grant"]
                .as_str()
                .unwrap()
                .to_string();
            shared.take_acts();
        }
        (shared, phone, grant)
    }

    fn lock_call(shared: &Shared, body: &Value, grant: &str) -> Reply {
        let mut ask = post("/api/lock", &body.to_string()).with_token("t1");
        ask.origin = Some(unlock::phone::ORIGIN.into());
        ask.unlock = Some(grant.into());
        answer(shared, &ask)
    }

    fn challenge(shared: &Shared) -> String {
        let reply = lock_call(shared, &json!({"do": "challenge"}), "").as_json().unwrap();
        reply["challenge"].as_str().unwrap().to_string()
    }

    #[test]
    fn a_phone_with_its_lock_on_gets_nothing_until_it_opens() {
        let (shared, phone, grant) = with_phone(true);
        let get = |path: &str, grant: &str| {
            let mut ask = Request::get(path).with_token("t1");
            ask.unlock = (!grant.is_empty()).then(|| grant.to_string());
            answer(&shared, &ask)
        };
        for path in ["/api/sessions", "/api/sessions/a1/chat", "/api/devices", "/api/info"] {
            assert_eq!(get(path, "").status, "423 Locked", "{path}");
            assert_eq!(get(path, "other").status, "423 Locked", "{path}");
            assert_eq!(get(path, &grant).status, "200 OK", "{path}");
        }
        assert_eq!(get(&format!("/api/devices?u={grant}"), "").status, "200 OK");
        let state = get("/api/lock", "").as_json().unwrap();
        assert_eq!(state, json!({"on": true, "unlocked": false, "credential": "Y3JlZA"}));
        // His own link is not a phone's, and has no lock.
        let owner = Request::get("/api/devices").with_token("secreto");
        assert_eq!(answer(&shared, &owner).status, "200 OK");

        assert_eq!(lock_call(&shared, &json!({"do": "close"}), "").status, "200 OK");
        assert_eq!(get("/api/devices", &grant).status, "423 Locked");
        let body = phone.sign(&challenge(&shared));
        let again = lock_call(&shared, &body, "").as_json().unwrap();
        assert_eq!(get("/api/devices", again["grant"].as_str().unwrap()).status, "200 OK");
        assert_eq!(lock_call(&shared, &body, "").status, "403 Forbidden", "it serves once");
    }

    #[test]
    fn a_lock_is_only_changed_from_inside() {
        let (shared, phone, grant) = with_phone(true);
        for body in [json!({"do": "off"}), phone.make(&challenge(&shared))] {
            assert_eq!(lock_call(&shared, &body, "").status, "423 Locked");
        }
        assert!(shared.take_acts().is_empty());
        assert_eq!(lock_call(&shared, &json!({"do": "off"}), &grant).status, "200 OK");
        assert_eq!(shared.take_acts(), [Act::Lock { device: "d1".into(), lock: None }]);
        assert_eq!(
            answer(&shared, &Request::get("/api/devices").with_token("t1")).status,
            "200 OK"
        );
        let mut owner = post("/api/lock", r#"{"do": "challenge"}"#).with_token("secreto");
        owner.origin = Some(unlock::phone::ORIGIN.into());
        assert_eq!(answer(&shared, &owner).status, "403 Forbidden");
    }

    #[test]
    fn a_locked_phone_may_only_be_forgotten() {
        let (shared, ..) = with_phone(true);
        let mut ask = Request::get("/api/devices/other").with_token("t1");
        ask.method = "DELETE".into();
        assert_eq!(answer(&shared, &ask).status, "423 Locked");
        ask.path = "/api/devices/d1".into();
        assert_eq!(answer(&shared, &ask).status, "200 OK");
    }

    #[test]
    fn typing_in_a_terminal_needs_the_lock_on_and_open() {
        let send = |shared: &Shared, path: &str, body: &str, token: &str, grant: &str| {
            let mut ask = post(path, body).with_token(token);
            ask.unlock = Some(grant.into());
            answer(shared, &ask).status
        };
        let asks = [
            ("/api/sessions/a1/type", r#"{"text": "ls\n"}"#),
            ("/api/sessions/a1/fit", r#"{"cols": 40, "rows": 30}"#),
            ("/api/terminals", "{}"),
        ];
        let (bare, ..) = with_phone(false);
        for (path, body) in asks {
            assert_eq!(send(&bare, path, body, "t1", ""), "403 Forbidden", "{path}");
            assert_eq!(send(&bare, path, body, "secreto", ""), "403 Forbidden", "{path}");
        }
        assert!(bare.take_acts().is_empty());

        let (shared, _, grant) = with_phone(true);
        let echo = Arc::new(Echo::default());
        shared.set_terminals(echo.clone());
        for (path, body) in asks {
            assert_eq!(send(&shared, path, body, "t1", ""), "423 Locked", "{path}");
            assert_eq!(send(&shared, path, body, "t1", &grant), "200 OK", "{path}");
        }
        assert_eq!(*echo.typed.lock().unwrap(), "ls\r");
        let acts = shared.take_acts();
        assert!(
            matches!(&acts[..], [Act::Terminal { folder, .. }] if *folder == crate::config::home())
        );
    }

    #[test]
    fn a_turn_is_given_back_when_its_answer_is_gone() {
        let count = Arc::new(AtomicUsize::new(0));
        let held = (Turn::take(&count, 2), Turn::take(&count, 2));
        assert!(held.0.is_some() && held.1.is_some());
        assert!(Turn::take(&count, 2).is_none());
        drop(held);
        assert!(Turn::take(&count, 2).is_some());
        assert_eq!(count.load(Ordering::Acquire), 0);
    }

    #[test]
    fn a_message_to_an_empty_terminal_is_typing_too() {
        for (lock, expected) in [(false, "403 Forbidden"), (true, "200 OK")] {
            let (shared, _, grant) = with_phone(lock);
            let mut sessions = shared.sessions();
            for session in &mut sessions {
                session.about.shell = true;
                session.asleep = false;
            }
            let id = sessions[0].id.clone();
            shared.publish(sessions);
            for (what, body) in [("say", r#"{"text": "ls"}"#), ("key", r#"{"key": "enter"}"#)] {
                let mut ask = post(&format!("/api/sessions/{id}/{what}"), body).with_token("t1");
                ask.unlock = Some(grant.clone());
                assert_eq!(answer(&shared, &ask).status, expected, "{what}");
            }
            assert_eq!(shared.take_acts().is_empty(), !lock);
        }
    }

    #[test]
    fn a_held_terminal_is_read_again_only_after_it_writes() {
        let shared = shared();
        let echo = Arc::new(Echo::default());
        shared.set_terminals(echo.clone());
        let ask = |query: &str| {
            let path = format!("/api/sessions/a1/live{query}");
            answer(&shared, &Request::get(&path).with_token("secreto")).as_json().unwrap()
        };
        echo.write("a1", b"$ ");
        let first = ask("");
        assert_eq!(first["lines"], json!([["$ "]]));
        assert_eq!((&first["asleep"], &first["cursor"]), (&json!(false), &json!([0, 2])));
        let version = first["version"].as_str().unwrap();
        echo.looks.store(0, Ordering::Relaxed);
        assert_eq!(ask(&format!("?known={version}&wait=1"))["same"], true);
        assert_eq!(echo.looks.load(Ordering::Relaxed), 1);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(150));
                echo.write("a1", b"ls");
            });
            assert_eq!(ask(&format!("?known={version}&wait=5"))["lines"], json!([["$ ls"]]));
        });
    }

    #[test]
    fn the_phone_reads_and_changes_an_agents_mode() {
        let shared = shared();
        let fake = Arc::new(FakeTerminal { asks: false, pressed: AtomicUsize::new(0) });
        shared.set_terminals(fake.clone());
        let mode = || {
            let ask = Request::get("/api/sessions/a1/agent").with_token("secreto");
            answer(&shared, &ask).as_json().unwrap()["mode"].clone()
        };
        let change = |id: &str, body: &str| {
            let path = format!("/api/sessions/{id}/mode");
            answer(&shared, &post(&path, body).with_token("secreto")).status
        };
        assert_eq!(mode(), "default");
        assert_eq!(change("a1", r#"{"mode": "plan"}"#), "200 OK");
        assert_eq!((mode(), fake.pressed.load(Ordering::Relaxed)), (json!("plan"), 2));
        assert_eq!(change("a1", r#"{"mode": "auto"}"#), "409 Conflict");
        assert_eq!(change("a1", r#"{"mode": "rm"}"#), "400 Bad Request");
        assert_eq!(change("b2", r#"{"mode": "plan"}"#), "409 Conflict");
    }

    #[test]
    fn a_question_on_the_terminal_is_never_answered_by_a_mode() {
        let shared = shared();
        let fake = Arc::new(FakeTerminal { asks: true, pressed: AtomicUsize::new(0) });
        shared.set_terminals(fake.clone());
        let ask = post("/api/sessions/a1/mode", r#"{"mode": "plan"}"#).with_token("secreto");
        assert_eq!(answer(&shared, &ask).status, "409 Conflict");
        assert_eq!(fake.pressed.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_fork_says_which_session_it_will_be() {
        let shared = shared();
        let fork = |id: &str| {
            answer(&shared, &post(&format!("/api/sessions/{id}/fork"), "").with_token("secreto"))
        };
        let made = fork("a1").as_json().unwrap()["session"].as_str().unwrap().to_string();
        assert_eq!(shared.take_acts(), [Act::Fork { session: "a1".into(), id: made }]);
        assert_eq!(fork("b2").status, "409 Conflict");
        let account = post("/api/sessions/a1/account", r#"{"account": "ninguna"}"#);
        assert_eq!(answer(&shared, &account.with_token("secreto")).status, "400 Bad Request");
        assert!(shared.take_acts().is_empty());
    }

    #[test]
    fn a_file_the_session_never_named_is_not_served() {
        let shared = shared();
        let ask = Request::get("/api/sessions/a1/media?path=C:/x.png").with_token("secreto");
        assert_eq!(answer(&shared, &ask).status, "404 Not Found");
        let list = Request::get("/api/sessions/a1/evidence").with_token("secreto");
        let body = answer(&shared, &list).as_json().unwrap();
        assert_eq!(body, json!({"files": [], "downloads": [], "artifacts": []}));
    }
}
