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
use crate::config::DeviceRecord;
use crate::pairing::{self, Pairing, Refused};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The port the server listens on when the config does not name one.
pub const DEFAULT_PORT: u16 = 4477;

/// How many turns a chat request gets when it does not ask for a number, and the most it can.
const DEFAULT_TURNS: usize = 60;
const MAX_TURNS: usize = 400;

/// A request is a tap or a typed message, so the whole head and body fit in a few kilobytes.
const MAX_HEAD_LINES: usize = 64;
const MAX_LINE: u64 = 8 * 1024;
const MAX_BODY: u64 = 64 * 1024;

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
}

/// One of his saved views, as a chip the phone can apply.
///
/// Grouping and sorting are left behind: the phone has one flat list in one order. What travels
/// is what decides whether a session is in the view or not.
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
    /// Open a new session on a worktree, the same as `+ sesión` does.
    Open { worktree: PathBuf },
    /// Create a worktree on a new branch and open a session on it, as `+ worktree` does.
    Branch { repo: PathBuf, branch: String },
    /// Create a free chat called this and open its session, as "Nuevo chat libre" does.
    NewChat { name: String },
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
}

/// What the server thread shares with the window, and the only thing it does.
pub struct Shared {
    token: String,
    sessions: Mutex<Vec<Session>>,
    worktrees: Mutex<Vec<Worktree>>,
    chats: Mutex<Vec<Chat>>,
    notices: Mutex<Vec<Notice>>,
    views: Mutex<Vec<View>>,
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
    outbox: Mutex<VecDeque<Act>>,
    /// The paired phones, each with its token's hash, accepted beside `token`.
    devices: Mutex<Vec<DeviceRecord>>,
    /// The pairing codes made and the wrong tries of the last minute.
    pairing: Mutex<Pairing>,
    /// Origins allowed to call the API from another page (`phone.dev_origins`).
    dev_origins: Mutex<Vec<String>>,
    /// The folder of the phone app's web build, served instead of the embedded page.
    web: Mutex<Option<PathBuf>>,
    /// Set by [`Shared::stop`]: the listener closes at its next connection.
    stopped: AtomicBool,
}

/// How long an index is trusted before it is built again.
const INDEX_FRESH_MS: u64 = 120_000;

/// How long the window keeps reading a terminal after the phone last asked for it. A phone that
/// walked away stops costing anything within a few ticks.
const WATCH_FRESH_MS: u64 = 15_000;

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
            watch: Mutex::new(None),
            screen: Mutex::new((String::new(), String::new())),
            index: Mutex::new(None),
            outbox: Mutex::new(VecDeque::new()),
            devices: Mutex::new(Vec::new()),
            pairing: Mutex::new(Pairing::default()),
            dev_origins: Mutex::new(Vec::new()),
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
            outbox.retain(|act| !matches!(act, Act::Paired { device: d } if d.id == device));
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

    /// Whether `device` may still call the API.
    pub fn has_device(&self, device: &str) -> bool {
        self.devices.lock().is_ok_and(|held| held.iter().any(|d| d.id == device))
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
        Ok(request) => answer(shared, &request),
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
    /// The `Origin` header, which decides the CORS headers for `phone.dev_origins`.
    pub origin: Option<String>,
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
}

impl Reply {
    fn new(status: &'static str, kind: &'static str, body: Vec<u8>) -> Reply {
        Reply { status, kind, body, policy: None, cache: "no-store", headers: Vec::new() }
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
        reply.headers.push(("Access-Control-Allow-Headers", "Content-Type, X-Hangar-Token".into()));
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
    match (request.method.as_str(), rest) {
        ("GET", "sessions") => Reply::json(
            "200 OK",
            &json!({
                "sessions": sessions_json(shared),
                // The bell's count rides along, so the page does not poll a second route for it.
                "notices": shared.notices().iter().filter(|notice| !notice.read).count(),
                // His saved views, which become chips beside the built-in filters.
                "views": views_json(&shared.views()),
            }),
        ),
        ("GET", "worktrees") => {
            Reply::json("200 OK", &json!({"worktrees": worktrees_json(shared)}))
        }
        ("GET", "notices") => notices_reply(shared),
        ("POST", "notices") => notices_act_reply(shared, request),
        ("POST", "sessions") => open_reply(shared, request),
        ("POST", "worktrees") => branch_reply(shared, request),
        ("GET", "chats") => Reply::json("200 OK", &json!({"chats": chats_json(shared)})),
        ("POST", "chats") => new_chat_reply(shared, request),
        ("POST", "chats/open") => open_chat_reply(shared, request),
        ("GET", "info") => Reply::json(
            "200 OK",
            &json!({"version": env!("CARGO_PKG_VERSION"), "api": 1, "host": host_name()}),
        ),
        ("GET", "devices") => devices_reply(shared, &caller),
        ("DELETE", rest) if rest.starts_with("devices/") => {
            revoke_reply(shared, &rest["devices/".len()..])
        }
        _ => match session_route(rest) {
            Some((id, "chat")) if request.method == "GET" => chat_reply(shared, id, request),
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

fn sessions_json(shared: &Shared) -> Vec<Value> {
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
                "cwd": session.cwd.to_string_lossy(),
                "screen": session.screen,
                "account": session.account,
                "main": session.main,
                "waiting": session.waiting,
                "waitingRank": session.waiting_rank,
                "inHand": session.in_hand,
                "quietMs": session.quiet_ms,
                "pr": session.pr.as_ref().map(|pr| {
                    json!({
                        "number": pr.number,
                        "state": pr.state,
                        "label": pr.label,
                        "url": pr.url,
                    })
                }),
                "links": links_json(&session.links),
            })
        })
        .collect()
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
    if !shared.enqueue(Act::NewChat { name: name.clone() }) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json("200 OK", &json!({"creating": name}))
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
    if !shared.enqueue(Act::Open { worktree: tree.path.clone() }) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json("200 OK", &json!({"opening": tree.path.to_string_lossy()}))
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
    if !shared.enqueue(Act::Branch { repo: tree.repo_path.clone(), branch: branch.clone() }) {
        return Reply::json("500 Internal Server Error", &json!({"error": "la cola está trabada"}));
    }
    Reply::json("200 OK", &json!({"creating": branch, "repo": tree.repo}))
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

fn chat_reply(shared: &Shared, id: &str, request: &Request) -> Reply {
    let Some(session) = shared.session(id) else {
        return Reply::json("404 Not Found", &json!({"error": "no hay una sesión con ese id"}));
    };
    let keep = request
        .param("n")
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(DEFAULT_TURNS)
        .clamp(1, MAX_TURNS);
    let head = json!({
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
        "pr": session.pr.as_ref().map(|pr| {
            json!({"number": pr.number, "state": pr.state, "label": pr.label, "url": pr.url})
        }),
    });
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
    let body = match chat::read(&path, keep) {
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
fn unchanged_or(mut body: Value, known: Option<&str>) -> Reply {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    body.to_string().hash(&mut hasher);
    let version = format!("{:016x}", hasher.finish());
    if known == Some(version.as_str()) {
        return Reply::json("200 OK", &json!({"same": true, "version": version}));
    }
    if let Some(map) = body.as_object_mut() {
        map.insert("version".into(), Value::String(version));
    }
    Reply::json("200 OK", &body)
}

fn with_turns(head: &Value, turns: Vec<Value>, note: &str) -> Value {
    let mut body = head.clone();
    if let Some(map) = body.as_object_mut() {
        map.insert("turns".into(), Value::Array(turns));
        map.insert("note".into(), Value::String(note.to_string()));
    }
    body
}

fn turns_json(turns: &[chat::Turn]) -> Vec<Value> {
    turns
        .iter()
        .map(|turn| {
            json!({
                "who": match turn.speaker { Speaker::User => "user", Speaker::Agent => "agent" },
                "at": turn.at,
                "text": turn.text,
                "steps": turn.steps.iter().map(step_json).collect::<Vec<Value>>(),
            })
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
    lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.ends_with(".p12")
        || lower.ends_with(".keystore")
        || lower.starts_with("id_rsa")
        || lower.starts_with("id_ed25519")
        || lower == ".netrc"
        || lower == ".npmrc"
        || lower == "credentials"
}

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
                "secret": !entry.is_dir && is_secret(&entry.name),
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
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if is_secret(&name) {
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
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if is_secret(&name) {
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
    let index = shared.symbols(&root);
    let found: Vec<Value> = index
        .lookup(name)
        .iter()
        .filter(|def| {
            !def.path.file_name().map(|n| is_secret(&n.to_string_lossy())).unwrap_or(false)
        })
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
    let query = crate::search::Query { needle, ..crate::search::Query::default() };
    match crate::search::run(&root, &query, MAX_HITS) {
        Ok(results) => {
            let hits: Vec<Value> = results
                .hits
                .iter()
                .filter(|hit| {
                    !hit.path.file_name().map(|n| is_secret(&n.to_string_lossy())).unwrap_or(false)
                })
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

fn changes_json(changes: &[crate::vcs::FileChange], root: &Path) -> Vec<Value> {
    changes
        .iter()
        .filter(|change| {
            !change.path.file_name().map(|name| is_secret(&name.to_string_lossy())).unwrap_or(false)
        })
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
    Reply::json(
        "200 OK",
        &json!({
            "branch": crate::vcs::head_branch(&root),
            "files": changes_json(&files, &root),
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
    let name = Path::new(&asked).file_name().map(|n| n.to_string_lossy().into_owned());
    if name.as_deref().map(is_secret).unwrap_or(false) {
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
    Reply::new("200 OK", mime, bytes)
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
    let candidates: Vec<crate::files::Candidate> = crate::files::walk(&root, 20_000)
        .into_iter()
        .map(|path| crate::files::Candidate::new(path, &root))
        .collect();
    let files: Vec<Value> = crate::files::rank_prepared(&candidates, &needle, 40)
        .iter()
        .filter(|candidate| !is_secret(candidate.shown.rsplit('/').next().unwrap_or("")))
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
    let homes = [crate::config::home().join(".claude"), crate::config::home().join(".claude-work")];
    for home in &homes {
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
        if path.ends_with("/image") || path.ends_with("/upload") || path.ends_with("/save") {
            MAX_IMAGE_BODY
        } else {
            MAX_BODY
        };
    let mut body = String::new();
    if length > 0 {
        reader.take(length.min(ceiling)).read_to_string(&mut body)?;
    }
    let token = header("x-hangar-token");
    let origin = header("origin");
    Ok(Request { method, path, query, body, token, origin })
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
        assert_eq!(shared.take_acts(), vec![Act::NewChat { name: "Demos con audio".into() }]);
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
            },
            View {
                name: "ave".into(),
                states: Vec::new(),
                unread: false,
                project: Some("web-backoffice".into()),
                hide_main: false,
                hide_detached: true,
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
            }),
            links: vec![
                Link { label: "FS-107".into(), url: "https://jira/FS-107".into() },
                Link { label: "PR #12".into(), url: "https://github.com/k/hangar/pull/12".into() },
            ],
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
        std::fs::remove_dir_all(&root).unwrap();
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
        let json = turns_json(&[turn]);
        let steps = json[0]["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["kind"], "thinking");
        assert_eq!(steps[0]["text"], "a ver");
        assert_eq!(steps[1]["kind"], "tool");
        assert_eq!(steps[1]["summary"], "Bash(cargo test)");
        assert_eq!(steps[1]["result"], "193 passed");
        assert_eq!(steps[1]["failed"], false);
        assert!(steps[1].get("id").is_none(), "the join key is not the page's business");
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
            vec![Act::Open { worktree: PathBuf::from("/home/k/code/hangar") }]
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

        make.body = r#"{"repo":"/home/k/code/hangar","branch":"alex/phone"}"#.into();
        assert_eq!(answer(&shared, &make).status, "200 OK");
        assert_eq!(
            shared.take_acts(),
            vec![Act::Branch {
                repo: PathBuf::from("/home/k/code/hangar"),
                branch: "alex/phone".into()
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
}
