//! The protocol between `hangard`, the daemon that owns every Hangar terminal, and the clients
//! that draw them. This page is the reference for anyone writing a new client, in Rust or in
//! any other language.
//!
//! # Where the daemon listens
//!
//! A local socket, one per state folder (see [`Endpoint`]):
//!
//! - Linux and macOS: a Unix domain socket at `<state>/hangard.sock`, where `<state>` is
//!   `~/.local/state/hangar` (or `<profile>/state` for `hangard --profile <profile>`). When
//!   that path is longer than a socket address holds (103 bytes on macOS, 107 on Linux), the
//!   socket is `/tmp/hangar-<uid>/<hash>.sock` instead, `<hash>` as for a Windows profile
//!   below. That folder is mode 0700; daemon and client refuse it when it is a link, belongs
//!   to another user or others can open it.
//! - Windows: the named pipe `\\.\pipe\hangard-<sid>` for the real state folder, and
//!   `\\.\pipe\hangard-<sid>-<hash>` for a profile, so a trial profile never answers for the
//!   real one. [`Endpoint::for_state`] builds the name:
//!   - `<sid>` is the user's security identifier as text (`S-1-5-21-...`). Only when it cannot
//!     be read is it the `USERNAME` environment variable (else `USER`, else empty) instead,
//!     with every character that is not an ASCII letter, digit or `-` replaced by `_`.
//!     Daemons before this naming used the user name; [`Endpoint::legacy`] gives that name so
//!     a client still reaches one that kept running across an update.
//!   - The pipe admits only the user and SYSTEM, and a client checks that the process serving
//!     it runs as its own user before sending anything ([`check_daemon_owner`]).
//!   - `<hash>` is the 64-bit FNV-1a (offset basis `0xcbf29ce484222325`, prime
//!     `0x100000001b3`) of the state folder's path as UTF-8 bytes, written as 16 lowercase hex
//!     digits. The path is the folder given to `--profile` made absolute the way
//!     `std::path::absolute` does (on Windows `/` becomes `\`, while links and short names such
//!     as `ALEXMO~1` stay as written), joined with `state`. The same folder spelled two ways
//!     names two pipes, so a client takes it from `HANGAR_PROFILE`, which the daemon sets to
//!     that absolute folder in every session it starts.
//!
//! # Frames
//!
//! Everything on the socket is a frame: a 4-byte little-endian length, then that many bytes of
//! payload. A payload is never empty and never longer than [`MAX_FRAME`]; a reader that sees
//! a longer length closes the connection, because the stream can no longer be trusted.
//!
//! The first payload byte says what follows:
//!
//! | Byte | Name             | Direction        | Rest of the payload                        |
//! | ---- | ---------------- | ---------------- | ------------------------------------------ |
//! | `0`  | [`KIND_MESSAGE`] | both             | one JSON object, UTF-8                     |
//! | `1`  | [`KIND_OUTPUT`]  | daemon to client | session id, then what the program wrote    |
//! | `2`  | [`KIND_INPUT`]   | client to daemon | session id, then the bytes to type         |
//!
//! In output and input frames the session id is one length byte followed by the id in UTF-8,
//! and every byte after it is terminal data, untouched. Terminal data never goes through JSON,
//! so the hot path does no encoding.
//!
//! # Messages
//!
//! JSON messages carry a `"type"` field in kebab-case naming the variant, and the variant's
//! fields beside it: `{"type":"attach","id":3,"session":"18f2a","cols":120,"rows":40}`.
//! A client sends [`ClientMessage`]s and receives [`DaemonMessage`]s; each variant below is
//! documented with when it is sent and what answers it.
//!
//! Requests that expect an answer carry an `id` the client picks; the daemon answers each with
//! exactly one [`DaemonMessage::Done`] (or [`DaemonMessage::Sessions`] for a list) carrying
//! the same `id`. Answers can arrive in any order, between other messages.
//!
//! # A session, from a client's side
//!
//! 1. Connect, send [`ClientMessage::Hello`] with [`PROTOCOL`], and wait for
//!    [`DaemonMessage::Welcome`]. A [`DaemonMessage::Refused`] ends the connection.
//! 2. Send [`ClientMessage::List`] for every session. The daemon also sends an unrequested
//!    [`DaemonMessage::Sessions`] whenever the list changes. Beside the list, each session's
//!    saved record ([`SessionRecord`], the `panes[]` entry of `config.json`) says what a
//!    window restores: the Claude Code conversation it resumes, the unread mark, whether it
//!    was left on its conversation, and its links. A window changes the mark, the
//!    conversation flag and the links with [`ClientMessage::Update`].
//! 3. Send [`ClientMessage::Attach`] for each session to draw. The daemon answers
//!    [`DaemonMessage::Attached`], then output frames holding the session's screen and
//!    scrollback rendered as escape sequences, then the program's live output. A client keeps
//!    its own terminal emulator, resets it on `Attached` and feeds it every output frame of
//!    that session, so its grid matches the daemon's without replaying the history. The size
//!    in `Attached` is the one the snapshot behind it was drawn at. A
//!    [`DaemonMessage::Resized`] for the session can still arrive before that `Attached`, when
//!    another client resized the terminal at the moment this one attached; it is older than
//!    the `Attached`, so a client that applies both in the order they came ends at the right
//!    size, and one that drops a `Resized` for a session it has no `Attached` for yet loses
//!    nothing. Waking a sleeping session sends every attached client a `Resized` with the size
//!    the terminal started at, before its first output.
//! 4. Type with input frames, resize with [`ClientMessage::Resize`]. When several clients are
//!    attached to one session, the terminal takes the size of the last one that typed in it,
//!    and every client attached to it hears the new size in a [`DaemonMessage::Resized`]: a
//!    client resizes its own emulator to it, so its grid keeps matching the daemon's even when
//!    its window shows another size. A `Resize` the terminal does not take, because another
//!    client typed last or the terminal already has that size, is answered with
//!    [`DaemonMessage::Redraw`] at the terminal's size and a fresh snapshot: a client resizes
//!    its own emulator before the daemon hears the size, and that grid would otherwise keep
//!    the shape the program never drew for.
//! 5. Closing the connection detaches everything. Every program keeps running in the daemon.
//!    A client that is done but whose process goes on sends [`ClientMessage::Goodbye`]: the
//!    daemon then closes its end, which is what ends a read blocked on the socket.
//!
//! # A client that falls behind
//!
//! The daemon never waits for a client: the program's output and the other clients go on at
//! full speed. What waits for one client is bounded (8 MiB of frames in this daemon). When a
//! session's output would pass that, the daemon drops what it still had of that session for
//! the client and drops its output from then on. Once the client has read everything left,
//! it gets [`DaemonMessage::Redraw`] for the session, then a fresh snapshot as after
//! `Attached`, then live output again: a client resets its emulator on `Redraw` exactly as on
//! `Attached`. Messages are never dropped; a client whose unread messages alone pass twice the
//! bound gets a [`DaemonMessage::Bye`] and nothing after it.
//!
//! # Who writes `config.json`
//!
//! While a daemon runs it is the only process that writes its `config.json`. A window keeps
//! its own copy for its settings (filters, views, icons, font, ticket links) and saves with
//! [`ClientMessage::SaveConfig`], which the daemon merges field by field into its copy
//! before writing, so neither side overwrites what the other saved.
//!
//! # Stopping the daemon
//!
//! [`ClientMessage::Stop`] (what `hangard stop` sends) stops the daemon. The daemon is what
//! keeps every program alive, so it refuses while any session is awake unless the request
//! says `force`; forced, it saves `config.json`, ends every running program (each session
//! comes back asleep, its conversation resumable, on the next start), answers the request,
//! sends every client a [`DaemonMessage::Bye`] and exits. Sleeping sessions lose nothing.
//! For the few seconds it takes the goodbyes to be written it still listens, and answers a
//! new hello with `Bye` (`"hangard is stopping"`) instead of `Welcome`: a client then waits
//! and connects again, to the next daemon.
//!
//! # One daemon per state folder
//!
//! A daemon holds an exclusive lock on `<state>/hangard.lock` for as long as it runs and takes
//! it before it binds the socket or writes anything, so of two daemons started at once on one
//! folder the loser exits without touching `config.json`.
//!
//! # What a session's card shows beside its state
//!
//! Each [`DaemonMessage::Sessions`] carries, beside the list and the records, one
//! [`SessionDetail`] per session in the list's order: the `📍 Estado` and `⏭️ Te necesito
//! para` lines of the agent's last reply, its pull request with checks and review decision
//! (looked up with `gh` every 90 seconds per worktree, and at once for a new one), how much
//! of its context window it used and what it cost (from the status line copy in
//! `<state>/statusline/<Claude session id>.json`, else from the transcript), the Portless
//! servers of its worktree, and until when it is put off. It also carries "No molestar"
//! ([`QuietRecord`]) when it is on.
//!
//! # Putting a session off, and "No molestar"
//!
//! [`ClientMessage::Snooze`] takes a session out of the queue of sessions waiting for the user
//! (its `waiting` and `attention` are `None`) until a time or until its state changes,
//! whichever comes first. [`ClientMessage::SetQuiet`] turns "No molestar" on or off: while it
//! is on, no event asks a client for a toast, a desktop notification or a phone notice
//! (`notify` is false and `held` true), and the event log still records everything.
//!
//! # The event log
//!
//! The daemon records what changed in each session with its time: it started asking for
//! the user, it finished, its pull request changed, its `📍 Estado` changed. The last
//! [`EVENTS_KEPT`] events are kept in `<state>/events.json`, so they survive a restart.
//! [`ClientMessage::Events`] asks for the ones after a time; every new one is also sent to
//! every client as it happens, in a [`DaemonMessage::Events`] with no `id`. Each [`LogEvent`]
//! has a `seq` that only grows, so a client merges both without duplicates.
//!
//! # What a card's menu and the new-session dialogs ask for
//!
//! [`ClientMessage::Mark`] sets a session's state by hand, the "Marcar como" menu.
//! [`ClientMessage::RemoveWorktree`] closes the sessions of a session's worktree and removes it,
//! with the checks `hangar close --worktree` makes. [`ClientMessage::New`] opens a session in a
//! folder, in a new worktree of a configured repository ("Nuevo worktree"), or in a new free
//! chat ("Nuevo chat libre"). Each is answered with [`DaemonMessage::Done`]; the new-session
//! answer's message is the session's id, and the next [`DaemonMessage::Sessions`] lists it.
//!
//! # The phone server
//!
//! The daemon runs the phone client's server (`docs/phone.md`) when `phone.enabled` is set in
//! `config.json`, and owns its token. [`ClientMessage::Phone`] asks for the settings, the token
//! and the port it listens on; it is what `hangar phone` sends.
//! [`ClientMessage::PhoneControl`] turns the server on or off without restarting the daemon,
//! makes a pairing code, disconnects a device, publishes the port with `tailscale serve`, or
//! only asks; each is answered with [`DaemonMessage::PhoneState`], which the window's
//! "Conectar teléfono" screen and `hangar phone on|off|pair|devices|revoke|serve` read.
//!
//! # Files, review and code
//!
//! [`ClientMessage::Code`] carries one [`CodeRequest`] about a session's worktree: quick open
//! over every file git keeps, the explorer's rows, a file's text, a wait for changes on disk,
//! the "Revisión" view of what the session changed (with viewed marks kept per session), and
//! the language servers' definition, references, hover, outline and rename. It is answered
//! with [`DaemonMessage::Code`] carrying the same `id` and a [`CodeAnswer`], or a failed
//! [`DaemonMessage::Done`] when it cannot be answered. The daemon owns what is costly to
//! start: a worktree's index and watcher start on its first request and stop when no session
//! works there any more; a language server starts on the first request for its language in a
//! worktree and stops after [`LANGUAGE_IDLE_SECS`] without requests, or with the worktree's
//! last session. The [`code`] module documents every request, the paths and the positions.
//!
//! # Is the daemon still there
//!
//! [`ClientMessage::Ping`] is answered at once with [`DaemonMessage::Pong`]. A client that
//! pings every second notices a daemon that stopped answering long before the socket fails.
//!
//! A client that says `window: true` in its hello is a window: the daemon hands it the
//! `hangar` CLI requests that change what is on screen ([`DaemonMessage::Ui`] and
//! [`DaemonMessage::Shot`]), and the window answers each with [`ClientMessage::Answer`].

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub mod code;
#[cfg(windows)]
mod owner;
mod socket;

pub use code::{CodeAnswer, CodeRequest};
pub use hangar_core::config::{LinkRecord, PaneRecord as SessionRecord, QuietRecord};
pub use hangar_core::control::{Request, Session as SessionInfo, Snapshot};
pub use hangar_core::portless::Route;
pub use hangar_core::pr::{Checks, PrStatus};
pub use hangar_core::runs::{Machine, Run, RunSession, RunState, RunsReport};
pub use hangar_core::session_links::LinkInfo;
pub use hangar_core::usage::{Limit, Usage};

/// The protocol version. A daemon refuses a hello that names another one.
pub const PROTOCOL: u32 = 1;

/// The largest payload a frame may carry. A session's scrollback is sent in many frames, so
/// this only has to hold one chunk, with room to spare.
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

/// How much terminal data one output frame carries at most when the daemon splits a large
/// write, such as the snapshot sent on attach.
pub const OUTPUT_CHUNK: usize = 64 * 1024;

pub const KIND_MESSAGE: u8 = 0;
pub const KIND_OUTPUT: u8 = 1;
pub const KIND_INPUT: u8 = 2;

/// How long a language server runs without a request before the daemon stops it.
pub const LANGUAGE_IDLE_SECS: u64 = 15 * 60;

/// How many events the daemon keeps in its log.
pub const EVENTS_KEPT: usize = 500;

/// What the daemon knows of a session beyond its state, for its card and hover card.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionDetail {
    pub session: String,
    /// Put off until then, in milliseconds since the epoch; see [`ClientMessage::Snooze`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<u64>,
    /// The `📍 Estado` line of the agent's last reply: where the work stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estado: Option<String>,
    /// The `⏭️ Te necesito para` line of the agent's last reply as a card shows it:
    /// `te necesita: <what>` or `no te necesita`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub need: Option<String>,
    /// The pull request of the branch checked out in the session's worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrStatus>,
    /// Context, cost and rate limits; `usage.source` says where they were read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// The Portless servers that run from the session's worktree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<Route>,
    /// Titles of the session's links and the artifacts' files, read by the daemon from the
    /// transcript. Apart from the saved record, so a window that saves an older record
    /// cannot erase them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkInfo>,
    /// The agent's last finished turn, for the window to read aloud (`docs/voice.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnInfo>,
}

/// A turn the agent finished: what it answered and what it was asked.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TurnInfo {
    /// Changes once per turn and never repeats in a session.
    pub id: String,
    /// When it ended, in milliseconds since the epoch.
    pub at_ms: u64,
    /// The answer as the agent wrote it, cut to a few thousand characters.
    pub text: String,
    /// The user's message the turn answered, when known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asked: String,
}

/// A browser a session's tools started, as [`DaemonMessage::Browsers`] lists it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BrowserInfo {
    pub pid: u32,
    /// The program: `chrome`, `msedge`, `chromium`.
    pub program: String,
    /// The local DevTools port, at `127.0.0.1`; `None` when the browser opened none, as one
    /// Playwright drives over a pipe does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The browser's WebSocket path, `/devtools/browser/<id>`, when Chrome wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws_path: Option<String>,
    #[serde(default)]
    pub headless: bool,
}

/// The phone server as the daemon runs it (`docs/phone.md`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PhoneSettings {
    /// `phone.enabled` in `config.json`.
    pub enabled: bool,
    /// `phone.port`, the port to publish with `tailscale serve`.
    pub port: u16,
    /// The token every `/api` route asks for.
    pub token: String,
    /// The port the server listens on, `None` when it is off or could not listen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listening: Option<u16>,
}

/// What a client asks of the phone server through [`ClientMessage::PhoneControl`].
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum PhoneAction {
    /// Only the state.
    Status,
    /// Turns the server on or off now, and in `config.json`.
    Enable { on: bool },
    /// A new pairing code; it is the last of [`PhoneState::pairings`].
    Pair,
    /// Disconnects a paired device.
    Revoke { device: String },
    /// Runs `tailscale serve --bg <port>`.
    Serve,
}

/// One paired phone, without its token's hash.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PhoneDevice {
    pub id: String,
    pub name: String,
    /// Milliseconds since the epoch.
    pub created: u64,
    pub last_seen: u64,
}

/// The phone server, its Tailscale and its devices, as the setup screen shows them.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PhoneState {
    /// `phone.enabled` in `config.json`.
    pub enabled: bool,
    /// `phone.port`.
    pub port: u16,
    /// The port it listens on, `None` when off or when it could not listen.
    #[serde(default)]
    pub listening: Option<u16>,
    /// Whether it serves a `phone-web/` build instead of the embedded page.
    #[serde(default)]
    pub web: bool,
    #[serde(default)]
    pub tailscale: hangar_core::tailscale::Status,
    /// The address a pairing link starts with: the Tailscale one when the port is published,
    /// `http://127.0.0.1:<port>` otherwise.
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub devices: Vec<PhoneDevice>,
    /// The pairing codes made recently, oldest first, with the device that used each.
    #[serde(default)]
    pub pairings: Vec<hangar_core::pairing::Code>,
}

fn is_empty_path(path: &Path) -> bool {
    path.as_os_str().is_empty()
}

/// One change the daemon recorded.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LogEvent {
    /// Grows by one per event, across restarts.
    pub seq: u64,
    /// When it happened, in milliseconds since the epoch.
    pub at_ms: u64,
    pub session: String,
    /// The session's title and project then, so the entry reads well after it closed.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub project: String,
    pub what: What,
    /// Whether a client should raise a toast, a desktop notification or a phone notice for
    /// it. False for every event while "No molestar" is on.
    #[serde(default)]
    pub notify: bool,
    /// It would have notified, and "No molestar" held it.
    #[serde(default)]
    pub held: bool,
}

/// What happened, in `{"kind": ...}` form.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum What {
    /// The session started asking for the user. `need` is its `⏭️` line, when it has one.
    Asked {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        need: Option<String>,
    },
    /// The session finished working. `estado` is its `📍 Estado` line, when it has one.
    Finished {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        estado: Option<String>,
    },
    /// The `📍 Estado` line changed.
    Estado { text: String },
    /// The pull request changed: its state, its failing checks or its review decision.
    /// `before` is what it was, `None` for a pull request that just appeared.
    Pr {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<Box<PrStatus>>,
        now: Box<PrStatus>,
    },
    /// What a newer daemon recorded and this reader does not know.
    #[default]
    #[serde(other)]
    Other,
}

/// What a client sends.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ClientMessage {
    /// The first message on a connection. `client` names the program, for the daemon's log.
    /// `window` asks for the requests that change what is on screen.
    Hello {
        protocol: u32,
        client: String,
        #[serde(default)]
        window: bool,
    },
    /// Every session. Answered with [`DaemonMessage::Sessions`] carrying this `id`.
    List {
        id: u64,
    },
    /// Start receiving a session's output, at this size. Answered with
    /// [`DaemonMessage::Attached`] and the snapshot, or a failed [`DaemonMessage::Done`] when
    /// there is no such session. A sleeping session can be attached to: its output starts
    /// arriving when it wakes.
    Attach {
        id: u64,
        session: String,
        cols: u16,
        rows: u16,
    },
    /// Stop receiving a session's output. The program keeps running.
    Detach {
        id: u64,
        session: String,
    },
    /// This client now shows the session at this size. Not answered.
    Resize {
        session: String,
        cols: u16,
        rows: u16,
    },
    /// Start a sleeping session's program: its saved conversation resumes.
    Wake {
        id: u64,
        session: String,
    },
    /// Open a session running the configured agent, in one of three places. Starts at once
    /// unless `asleep`. The answer's message is the new session's id.
    ///
    /// - `folder`: an existing folder ("+ sesión").
    /// - `repo` and `branch` ("Nuevo worktree"): one of the repositories in `config.json`
    ///   (`repos`) gets a worktree at `<workspaces_dir>/<repo name>/<last part of branch>` on
    ///   `branch`, a new branch from the remote's default one unless it exists, the same
    ///   `git worktree add` the window runs. It fetches first, so the answer can take seconds.
    /// - `chat` ("Nuevo chat libre"): a free chat folder named after it is made under
    ///   `chats_dir`, refused when one already has that name, and the session takes `chat` as
    ///   its name; the daemon answers Claude Code's folder trust question, since it made the
    ///   folder. `account` names the profile of `~/.claude-accounts.json` the chat belongs to:
    ///   it lives in that account's chats folder and its session runs with that account.
    ///   Without it the account is left to the wrapper's question, or on Windows to the folder.
    ///
    /// Exactly one of the three; `folder` is left empty for the other two.
    ///
    /// In a `folder` or a new worktree, `account` runs the session on that profile whatever
    /// the folder rules say, and the daemon records it so the session wakes on it later; an
    /// unknown profile is refused before anything is made. Without it the session starts as
    /// before.
    ///
    /// `run` picks what the session runs instead of the configured agent command (`command`
    /// in `config.json`): `"shell"` an empty terminal, or a known agent's program, `"claude"`,
    /// `"codex"`, `"gemini"` or `"opencode"`; anything else is refused. It is kept in the
    /// session's record (`run`), so the session wakes and comes back after a restart running
    /// the same thing: an empty terminal stays an empty shell and never resumes a
    /// conversation, and only Claude Code's conversation is resumed.
    New {
        id: u64,
        #[serde(default, skip_serializing_if = "is_empty_path")]
        folder: PathBuf,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        asleep: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chat: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run: Option<String>,
    },
    /// "Bifurcar" in the chat: a new session in `session`'s folder that resumes its Claude
    /// Code conversation as a copy (`claude --resume <id> --fork-session --session-id <new>`),
    /// so the copy goes on on its own and the original stays as it was. Refused for a session
    /// that runs no Claude Code or has no conversation id yet. Answered with
    /// [`DaemonMessage::Done`] whose message is the new session's id.
    Fork {
        id: u64,
        session: String,
    },
    /// Holds the machine running with the lid closed ("☕"), or lets it go: a
    /// `handle-lid-switch` inhibitor on Linux, a no-sleep request on Windows, where closing
    /// the lid still follows the power options. Off whenever the daemon starts, and let go on
    /// stop. Answered with [`DaemonMessage::Done`]; [`Snapshot::lid`] says whether it is on.
    Lid {
        id: u64,
        on: bool,
    },
    /// Marks a session's state by hand, as the window's "Marcar como" menu does. `state` is a
    /// state slug: `paused` puts it on hold, kept in `config.json`; `working` ("trabajando"),
    /// `needs-you` ("te necesita") or `done` ("listo") takes it off hold and reports that
    /// state for it, until the agent's next report replaces it. Answered with
    /// [`DaemonMessage::Done`], failed for an unknown state.
    Mark {
        id: u64,
        session: String,
        state: String,
    },
    /// Closes every session in this session's worktree and removes the worktree, as
    /// `hangar close --worktree` does: refused for a repository's main checkout, for a folder
    /// in no repository of `config.json`, and, unless `force`, while it has uncommitted,
    /// untracked or unpushed work. Its branch is deleted when it was merged. Answered with
    /// [`DaemonMessage::Done`] once git is finished, which can take seconds.
    RemoveWorktree {
        id: u64,
        session: String,
        #[serde(default)]
        force: bool,
    },
    /// The phone server's settings and where it listens. Answered with
    /// [`DaemonMessage::Phone`]. The daemon owns the token: it writes one into `config.json`
    /// on start when there is none.
    Phone {
        id: u64,
    },
    /// Changes or reads the phone server; see [`PhoneAction`]. Answered with
    /// [`DaemonMessage::PhoneState`]; a daemon older than this request ignores it.
    PhoneControl {
        id: u64,
        action: PhoneAction,
    },
    /// The browsers the session's tools started, found in its process tree, and the DevTools
    /// port each opened, for the browser view (`docs/browser-view.md`). The daemon starts and
    /// ends no browser. Answered with [`DaemonMessage::Browsers`]; a daemon older than this
    /// request ignores it, so a client gives up waiting after a few seconds.
    Browsers {
        id: u64,
        session: String,
    },
    /// End a session's program and take it off the list. Its conversation and folder stay.
    Close {
        id: u64,
        session: String,
    },
    /// Rename a session; an empty name goes back to the terminal's title.
    Rename {
        id: u64,
        session: String,
        name: String,
    },
    Pause {
        id: u64,
        session: String,
        paused: bool,
    },
    /// Changes what a window keeps about a session in its saved record: each field that is
    /// set replaces the record's, each one left out stays. Answered with
    /// [`DaemonMessage::Done`]; the next [`DaemonMessage::Sessions`] carries the new record.
    Update {
        id: u64,
        session: String,
        /// Marked unread by hand.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unread: Option<bool>,
        /// Left on its conversation view instead of its terminal.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chatting: Option<bool>,
        /// Its pull requests, tickets and artifacts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        links: Option<LinkRecord>,
    },
    /// Saves a window's settings into `config.json`, which only the daemon writes. `config`
    /// is the window's whole copy and `base` the copy it started from (what it loaded, or
    /// what its last accepted save sent). Every top-level field that differs between the
    /// two replaces the daemon's; the others keep the daemon's value, so a window's stale
    /// copy never undoes what another client or the daemon saved. `panes` is always the
    /// daemon's own. Answered with [`DaemonMessage::Done`], failed when `config` does not
    /// read as a config.
    SaveConfig {
        id: u64,
        base: serde_json::Value,
        config: serde_json::Value,
    },
    /// Stop the daemon. Refused with a failed [`DaemonMessage::Done`] while any session is
    /// awake, unless `force`: then every running program ends first. On success the daemon
    /// saves `config.json`, answers, sends [`DaemonMessage::Bye`] to every client and exits.
    Stop {
        id: u64,
        #[serde(default)]
        force: bool,
    },
    /// Puts a session off until `until`, in milliseconds since the epoch, or until its state
    /// changes; `until` 0 or in the past brings it back now. Kept in `config.json`
    /// (`snoozes`). Answered with [`DaemonMessage::Done`].
    Snooze {
        id: u64,
        session: String,
        until: u64,
    },
    /// Turns "No molestar" on until `until` (milliseconds since the epoch; `None` until it is
    /// turned off), or off with `on: false`. Kept in `config.json` (`quiet`). Answered with
    /// [`DaemonMessage::Done`]; the next [`DaemonMessage::Sessions`] carries it.
    SetQuiet {
        id: u64,
        on: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<u64>,
    },
    /// The logged events that happened after `since`, in milliseconds since the epoch, oldest
    /// first. Answered with [`DaemonMessage::Events`] carrying this `id`.
    Events {
        id: u64,
        since: u64,
    },
    /// Answered at once with [`DaemonMessage::Pong`] carrying this `id`.
    Ping {
        id: u64,
    },
    /// The heavy commands agents run through the machine's queue, answered with
    /// [`DaemonMessage::Runs`] carrying this `id`. With `follow`, the daemon also sends this
    /// client every change after it, until the connection ends.
    Runs {
        id: u64,
        #[serde(default)]
        follow: bool,
    },
    /// A question about a worktree's files, a session's review or the code under a cursor;
    /// see [`code`]. Answered with [`DaemonMessage::Code`] carrying this `id`, or a failed
    /// [`DaemonMessage::Done`].
    Code {
        id: u64,
        request: CodeRequest,
    },
    /// The client is closing this connection. The daemon detaches it and closes its end, which
    /// is what ends a client's blocked read, so a program that makes and stops many clients
    /// keeps no thread or handle of them. Not answered.
    Goodbye,
    /// A window's answer to a [`DaemonMessage::Ui`] request, which the daemon passes on to the
    /// `hangar` command waiting for it.
    Answer {
        request: String,
        ok: bool,
        message: String,
    },
    /// The session a window has on screen, `None` for none. The daemon writes it as
    /// `active` in `sessions.json` and does not count a session finishing there as worth
    /// telling, since the user is looking at it. Not answered.
    Showing {
        #[serde(default)]
        session: Option<String>,
    },
    /// What a newer client sent and this daemon does not know; ignored, not a broken link.
    #[serde(other)]
    Unknown,
}

/// What the daemon sends.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum DaemonMessage {
    /// The hello was accepted. `daemon` is the daemon's version.
    Welcome { protocol: u32, daemon: String },
    /// The hello was refused, and why. The daemon closes the connection after it.
    Refused { reason: String },
    /// The answer to the request with this `id`. `message` says why when `ok` is false.
    Done { id: u64, ok: bool, message: String },
    /// Every session, as `hangar sessions` sees them. `id` is the [`ClientMessage::List`] it
    /// answers, or `None` when the daemon sends it because something changed. `records`
    /// holds each session's saved record, in the list's order; a daemon older than this
    /// field sends none.
    Sessions {
        #[serde(default)]
        id: Option<u64>,
        snapshot: Snapshot,
        #[serde(default)]
        records: Vec<SessionRecord>,
        /// Each session's [`SessionDetail`], in the list's order.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        details: Vec<SessionDetail>,
        /// "No molestar", while it is on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quiet: Option<QuietRecord>,
    },
    /// Logged events, oldest first: the answer to [`ClientMessage::Events`] with its `id`, or
    /// with `id` `None` the ones that just happened.
    Events {
        #[serde(default)]
        id: Option<u64>,
        events: Vec<LogEvent>,
    },
    /// The answer to [`ClientMessage::Ping`].
    Pong { id: u64 },
    /// The heavy commands and the machine's memory: the answer to [`ClientMessage::Runs`]
    /// with its `id`, or `None` for a change sent to a client that follows them.
    Runs {
        #[serde(default)]
        id: Option<u64>,
        report: RunsReport,
    },
    /// The answer to [`ClientMessage::Phone`].
    Phone { id: u64, settings: PhoneSettings },
    /// The answer to [`ClientMessage::PhoneControl`]: the state after the action, and why the
    /// action failed when it did.
    PhoneState {
        id: u64,
        state: PhoneState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// The answer to [`ClientMessage::Code`].
    Code { id: u64, answer: CodeAnswer },
    /// The answer to [`ClientMessage::Browsers`]: outermost browser first, empty when the
    /// session started none. `error` says why there is no list, such as an unknown or
    /// sleeping session.
    Browsers {
        id: u64,
        #[serde(default)]
        browsers: Vec<BrowserInfo>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Attached to a session at this size. Output frames for it follow: first the snapshot of
    /// its screen and scrollback, then live output. `asleep` says no program runs yet.
    Attached { id: u64, session: String, cols: u16, rows: u16, asleep: bool },
    /// The session's terminal changed size, because a client typed into it or was the only
    /// one watching. Sent to every client attached to the session, so each resizes its own
    /// emulator to match; output after it is drawn for this size.
    Resized { session: String, cols: u16, rows: u16 },
    /// This client fell behind on the session's output and the daemon dropped what it had not
    /// sent. Reset the emulator to this size: a fresh snapshot of the screen follows, then
    /// live output, exactly as after [`DaemonMessage::Attached`].
    Redraw { session: String, cols: u16, rows: u16 },
    /// The daemon is ending this connection, and why: it is stopping, or this client stopped
    /// reading for too long. Nothing follows it.
    Bye { reason: String },
    /// The session's program ended. Its terminal keeps what it showed.
    Exited { session: String },
    /// The program set the terminal's title.
    Title { session: String, title: String },
    /// The program rang the bell.
    Bell { session: String },
    /// A `hangar` CLI request that changes what is on screen (`show`, `next`, `open`,
    /// `filter`, `view`), for the window to carry out and answer with
    /// [`ClientMessage::Answer`] naming `request.id`. Only sent to windows.
    Ui { request: Request },
    /// `hangar shot` asks the window to photograph itself into `target`. No answer: the
    /// command waits for the file. Only sent to windows.
    Shot { target: PathBuf },
    /// Another client saved settings: the whole `config.json` as the daemon now has it, so a
    /// running window takes them without a restart. Not sent to the client that saved.
    ConfigChanged { config: serde_json::Value },
    /// `config.json` is not the config the daemon runs on: it could not be read when the
    /// daemon started, or a hand edit does not read. `problem` says what and where, for the
    /// window's notice; `None` once a good file is back. Sent to windows as they connect and
    /// whenever it changes.
    ConfigProblem {
        #[serde(default)]
        problem: Option<String>,
    },
    /// What a newer daemon sent and this client does not know; ignored, not a broken link.
    #[serde(other)]
    Unknown,
}

/// One frame, typed. `M` is [`ClientMessage`] or [`DaemonMessage`] depending on the side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame<M> {
    Message(M),
    Output { session: String, bytes: Vec<u8> },
    Input { session: String, bytes: Vec<u8> },
}

/// A frame as the bytes that go on the socket, the length prefix included.
pub fn encode<M: Serialize>(frame: &Frame<M>) -> io::Result<Vec<u8>> {
    let mut payload = Vec::new();
    match frame {
        Frame::Message(message) => {
            payload.push(KIND_MESSAGE);
            serde_json::to_writer(&mut payload, message).map_err(io::Error::other)?;
        }
        Frame::Output { session, bytes } => data(&mut payload, KIND_OUTPUT, session, bytes)?,
        Frame::Input { session, bytes } => data(&mut payload, KIND_INPUT, session, bytes)?,
    }
    if payload.len() > MAX_FRAME {
        return Err(oversized(payload.len()));
    }
    let mut out = Vec::with_capacity(payload.len() + 4);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

fn data(payload: &mut Vec<u8>, kind: u8, session: &str, bytes: &[u8]) -> io::Result<()> {
    let id = session.as_bytes();
    let len = u8::try_from(id.len()).map_err(|_| invalid("a session id is over 255 bytes"))?;
    payload.reserve(2 + id.len() + bytes.len());
    payload.push(kind);
    payload.push(len);
    payload.extend_from_slice(id);
    payload.extend_from_slice(bytes);
    Ok(())
}

/// Writes one frame in a single write, so frames from several threads never interleave as
/// long as each holds the writer while it writes.
pub fn write_frame<W: Write, M: Serialize>(writer: &mut W, frame: &Frame<M>) -> io::Result<()> {
    writer.write_all(&encode(frame)?)?;
    writer.flush()
}

/// Reads one frame, or `None` when the other side closed the connection between frames.
pub fn read_frame<R: Read, M: DeserializeOwned>(reader: &mut R) -> io::Result<Option<Frame<M>>> {
    let mut length = [0u8; 4];
    match reader.read_exact(&mut length) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_FRAME {
        return Err(oversized(length));
    }
    if length == 0 {
        return Err(invalid("an empty frame"));
    }
    // Memory grows with the bytes that arrive, not with what the length claims.
    let mut payload = Vec::new();
    reader.take(length as u64).read_to_end(&mut payload)?;
    if payload.len() < length {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "a frame cut short"));
    }
    decode(payload).map(Some)
}

fn decode<M: DeserializeOwned>(payload: Vec<u8>) -> io::Result<Frame<M>> {
    let kind = payload[0];
    if kind == KIND_MESSAGE {
        let message = serde_json::from_slice(&payload[1..])
            .map_err(|e| invalid(&format!("an unreadable message: {e}")))?;
        return Ok(Frame::Message(message));
    }
    let len = *payload.get(1).ok_or_else(|| invalid("a data frame without its session"))? as usize;
    let id = payload.get(2..2 + len).ok_or_else(|| invalid("a session id cut short"))?;
    let session = String::from_utf8(id.to_vec()).map_err(|_| invalid("a session id not UTF-8"))?;
    let bytes = payload[2 + len..].to_vec();
    match kind {
        KIND_OUTPUT => Ok(Frame::Output { session, bytes }),
        KIND_INPUT => Ok(Frame::Input { session, bytes }),
        other => Err(invalid(&format!("a frame of unknown kind {other}"))),
    }
}

fn oversized(length: usize) -> io::Error {
    invalid(&format!("a frame of {length} bytes, over the limit of {MAX_FRAME}"))
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

/// Where a daemon serving a state folder listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// A Unix domain socket at this path.
    Socket(PathBuf),
    /// A Windows named pipe with this name, without the `\\.\pipe\` prefix.
    Pipe(String),
}

impl Endpoint {
    /// The endpoint for `state`, the folder the daemon keeps its state in. `real` says it is
    /// the user's own state folder rather than a profile's. On Windows the pipe is named after
    /// the user's SID, and after `user` only when the SID cannot be read.
    pub fn for_state(state: &Path, real: bool, user: &str) -> Endpoint {
        if cfg!(windows) {
            return Endpoint::Pipe(pipe_name(&user_tag(user), state, real));
        }
        Endpoint::Socket(socket::for_state(state))
    }

    /// Readies a socket's folder for the daemon to listen in: the short folder a state path
    /// too long for a socket uses is created private to this user, and refused when it is not.
    pub fn prepare(&self) -> io::Result<()> {
        #[cfg(unix)]
        if let Endpoint::Socket(path) = self {
            return socket::prepare(path);
        }
        Ok(())
    }

    /// Checks, before a client connects, that a socket in the short folder sits in a folder
    /// only this user can reach. `NotFound` when that folder does not exist yet.
    pub fn check(&self) -> io::Result<()> {
        #[cfg(unix)]
        if let Endpoint::Socket(path) = self {
            return socket::check(path);
        }
        Ok(())
    }

    /// Where a daemon from before pipes were named by SID listens for the same state folder,
    /// so a client can still reach one that kept running across an update. `None` on Unix and
    /// when the name is already the old one.
    pub fn legacy(&self, user: &str) -> Option<Endpoint> {
        let Endpoint::Pipe(name) = self else { return None };
        legacy_pipe(name, &user_tag(user), &sanitize(user)).map(Endpoint::Pipe)
    }
}

/// The user name the environment gives, which [`Endpoint::for_state`] and
/// [`Endpoint::legacy`] take: `USERNAME`, else `USER`, else empty.
pub fn env_user() -> String {
    std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default()
}

/// The SID on Windows when it can be read, else the user name, made safe for a pipe name.
fn user_tag(user: &str) -> String {
    #[cfg(windows)]
    if let Ok(sid) = owner::own_sid() {
        return sanitize(&sid);
    }
    sanitize(user)
}

fn sanitize(user: &str) -> String {
    user.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

fn pipe_name(tag: &str, state: &Path, real: bool) -> String {
    match real {
        true => format!("hangard-{tag}"),
        false => format!("hangard-{tag}-{:016x}", fnv1a(state)),
    }
}

fn legacy_pipe(name: &str, tag: &str, user: &str) -> Option<String> {
    if tag == user {
        return None;
    }
    let rest = name.strip_prefix("hangard-")?.strip_prefix(tag)?;
    Some(format!("hangard-{user}{rest}"))
}

/// Checks that the daemon at the other end of a new connection, process `pid`, runs as this
/// user. On Windows another local user could create the pipe first and read every keystroke,
/// so a daemon of anyone else is refused; on Unix the socket sits in the user's own folder.
///
/// `pid` is whatever the platform's peer credentials give (`u32` on Windows, `pid_t` on Unix);
/// one that is not a valid process id counts as unidentified, never as this user's.
pub fn check_daemon_owner<P: TryInto<u32>>(pid: Option<P>) -> io::Result<()> {
    #[cfg(windows)]
    {
        let denied = |why: String| io::Error::new(io::ErrorKind::PermissionDenied, why);
        let pid = pid
            .and_then(|pid| pid.try_into().ok())
            .ok_or_else(|| denied("the daemon's process could not be identified".into()))?;
        match owner::same_user(pid) {
            Ok(true) => Ok(()),
            Ok(false) => Err(denied(format!(
                "the daemon's pipe belongs to process {pid}, which runs as another user; \
                 refusing to connect"
            ))),
            Err(e) => Err(denied(format!("could not tell which user runs process {pid}: {e}"))),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Ok(())
    }
}

/// The security descriptor, in SDDL, for the daemon's pipe: full access for this user and
/// for SYSTEM, nothing for anyone else (the default would let Everyone read it).
#[cfg(windows)]
pub fn pipe_security() -> io::Result<String> {
    Ok(format!("D:P(A;;GA;;;{})(A;;GA;;;SY)", owner::own_sid()?))
}

pub(crate) fn fnv1a(path: &Path) -> u64 {
    path.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn round_trip<M>(frame: Frame<M>) -> Frame<M>
    where
        M: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let bytes = encode(&frame).unwrap();
        let mut reader = Cursor::new(bytes);
        let back = read_frame(&mut reader).unwrap().unwrap();
        assert_eq!(read_frame::<_, M>(&mut reader).unwrap(), None, "one frame, then a clean end");
        back
    }

    #[test]
    fn every_kind_of_frame_survives_the_socket() {
        let hello =
            ClientMessage::Hello { protocol: PROTOCOL, client: "test".into(), window: true };
        assert_eq!(round_trip(Frame::Message(hello.clone())), Frame::Message(hello));
        let output: Frame<DaemonMessage> =
            Frame::Output { session: "p 1".into(), bytes: b"\x1b[1mhi\r\n\xff".to_vec() };
        assert_eq!(round_trip(output.clone()), output);
        let input: Frame<ClientMessage> = Frame::Input { session: "18f".into(), bytes: vec![] };
        assert_eq!(round_trip(input.clone()), input);
    }

    #[test]
    fn the_phone_control_request_and_answer_have_their_documented_shape() {
        let ask = ClientMessage::PhoneControl {
            id: 2,
            action: PhoneAction::Revoke { device: "d1".into() },
        };
        assert_eq!(
            serde_json::to_value(&ask).unwrap(),
            serde_json::json!({"type": "phone-control", "id": 2,
                "action": {"do": "revoke", "device": "d1"}})
        );
        let answer: DaemonMessage = serde_json::from_value(serde_json::json!({
            "type": "phone-state", "id": 2, "state": {"enabled": true, "port": 4477}
        }))
        .unwrap();
        let DaemonMessage::PhoneState { state, error, .. } = answer else { panic!() };
        assert!(state.enabled && state.devices.is_empty() && error.is_none());
    }

    #[test]
    fn the_browsers_request_and_answer_have_their_documented_shape() {
        let ask = ClientMessage::Browsers { id: 4, session: "s".into() };
        assert_eq!(
            serde_json::to_value(&ask).unwrap(),
            serde_json::json!({"type": "browsers", "id": 4, "session": "s"})
        );
        let answer: DaemonMessage = serde_json::from_value(serde_json::json!({
            "type": "browsers", "id": 4,
            "browsers": [{"pid": 9, "program": "chrome", "port": 5100}]
        }))
        .unwrap();
        let DaemonMessage::Browsers { browsers, error, .. } = answer else { panic!() };
        assert_eq!(browsers[0].port, Some(5100));
        assert_eq!((browsers[0].ws_path.as_ref(), error), (None, None));
        // Each side reads the other's newer message as unknown, never as a broken link.
        let old: ClientMessage =
            serde_json::from_value(serde_json::json!({"type": "browsers-v2", "id": 1})).unwrap();
        assert_eq!(old, ClientMessage::Unknown);
    }

    #[test]
    fn a_window_and_a_daemon_of_different_versions_keep_their_connection() {
        use code::*;
        // A daemon from before trust answers an untrusted repository in a shape every window
        // already reads: a plain "unavailable" with a known message.
        let untrusted =
            CodeAnswer::Unavailable { server: None, install: None, message: UNTRUSTED.into() };
        assert_eq!(
            serde_json::to_value(&untrusted).unwrap(),
            serde_json::json!({"kind": "unavailable", "message": UNTRUSTED})
        );
        // A request or answer kind added later reads as unknown instead of failing the frame
        // that carries it, which would drop the whole connection and its terminals.
        let request = serde_json::json!({
            "type": "code", "id": 3,
            "request": {"kind": "trust-everything", "worktree": "/w"}
        });
        let read: ClientMessage = serde_json::from_value(request).unwrap();
        assert_eq!(read, ClientMessage::Code { id: 3, request: CodeRequest::Unknown });
        let answer: CodeAnswer =
            serde_json::from_value(serde_json::json!({"kind": "untrusted", "asked": true}))
                .unwrap();
        assert_eq!(answer, CodeAnswer::Unknown);
        // The answer to a trust request round-trips for a daemon that knows it.
        let trust = CodeRequest::Trust { worktree: "/w".into(), trust: true };
        let text = serde_json::to_value(&trust).unwrap();
        assert_eq!(text, serde_json::json!({"kind": "trust", "worktree": "/w", "trust": true}));
        assert_eq!(serde_json::from_value::<CodeRequest>(text).unwrap(), trust);
    }

    #[test]
    fn a_message_is_json_with_its_type_beside_its_fields() {
        let attach = ClientMessage::Attach { id: 3, session: "a".into(), cols: 80, rows: 24 };
        let bytes = encode(&Frame::Message(attach)).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize, bytes.len() - 4);
        assert_eq!(bytes[4], KIND_MESSAGE);
        let json: serde_json::Value = serde_json::from_slice(&bytes[5..]).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"type": "attach", "id": 3, "session": "a", "cols": 80, "rows": 24})
        );
    }

    #[test]
    fn the_resize_redraw_stop_and_bye_messages_have_their_documented_shape() {
        let json = |frame: &[u8]| serde_json::from_slice::<serde_json::Value>(&frame[5..]).unwrap();
        let resized = DaemonMessage::Resized { session: "a".into(), cols: 80, rows: 20 };
        assert_eq!(
            json(&encode(&Frame::Message(resized)).unwrap()),
            serde_json::json!({"type": "resized", "session": "a", "cols": 80, "rows": 20})
        );
        let redraw = DaemonMessage::Redraw { session: "a".into(), cols: 80, rows: 20 };
        assert_eq!(json(&encode(&Frame::Message(redraw)).unwrap())["type"], "redraw");
        let bye = DaemonMessage::Bye { reason: "stopping".into() };
        assert_eq!(
            json(&encode(&Frame::Message(bye)).unwrap()),
            serde_json::json!({"type": "bye", "reason": "stopping"})
        );
        let stop: ClientMessage = serde_json::from_str(r#"{"type":"stop","id":1}"#).unwrap();
        assert_eq!(stop, ClientMessage::Stop { id: 1, force: false });
    }

    #[test]
    fn a_detail_carries_link_titles_and_an_older_one_reads_without_them() {
        let detail = SessionDetail {
            session: "a".into(),
            links: vec![LinkInfo {
                url: "https://claude.ai/artifact/abc".into(),
                title: Some("Paletas".into()),
                ..LinkInfo::default()
            }],
            ..SessionDetail::default()
        };
        let back: SessionDetail =
            serde_json::from_value(serde_json::to_value(&detail).unwrap()).unwrap();
        assert_eq!(back, detail);
        let old: SessionDetail = serde_json::from_str(r#"{"session":"a"}"#).unwrap();
        assert!(old.links.is_empty());
    }

    #[test]
    fn records_and_updates_carry_what_a_window_restores() {
        let record = SessionRecord {
            id: "a".into(),
            cwd: "/w".into(),
            name: None,
            paused: false,
            unread: true,
            claude_session: Some("c0ffee".into()),
            chatting: true,
            links: LinkRecord::default(),
            run: None,
        };
        let sessions = DaemonMessage::Sessions {
            id: None,
            snapshot: Snapshot::default(),
            records: vec![record.clone()],
            details: Vec::new(),
            quiet: None,
        };
        assert_eq!(round_trip(Frame::Message(sessions.clone())), Frame::Message(sessions));
        let old: DaemonMessage = serde_json::from_value(serde_json::json!({
            "type": "sessions", "snapshot": Snapshot::default()
        }))
        .unwrap();
        assert!(matches!(old, DaemonMessage::Sessions { records, .. } if records.is_empty()));
        let update = ClientMessage::Update {
            id: 4,
            session: "a".into(),
            unread: Some(false),
            chatting: None,
            links: None,
        };
        let json = |frame: &[u8]| serde_json::from_slice::<serde_json::Value>(&frame[5..]).unwrap();
        assert_eq!(
            json(&encode(&Frame::Message(update.clone())).unwrap()),
            serde_json::json!({"type": "update", "id": 4, "session": "a", "unread": false})
        );
        assert_eq!(round_trip(Frame::Message(update.clone())), Frame::Message(update));
    }

    #[test]
    fn the_runs_messages_round_trip_and_an_old_request_does_not_follow() {
        let ask: ClientMessage = serde_json::from_str(r#"{"type":"runs","id":3}"#).unwrap();
        assert_eq!(ask, ClientMessage::Runs { id: 3, follow: false });
        let follow = ClientMessage::Runs { id: 4, follow: true };
        assert_eq!(round_trip(Frame::Message(follow.clone())), Frame::Message(follow));
        let run = Run {
            id: "1".into(),
            state: RunState::Running,
            command: "cargo test".into(),
            ..Run::default()
        };
        let machine = Machine { total_mb: 16, available_mb: 8, cpu_percent: None };
        let report = RunsReport { runs: vec![run], machine: Some(machine), at_ms: 5 };
        let pushed = DaemonMessage::Runs { id: None, report };
        assert_eq!(round_trip(Frame::Message(pushed.clone())), Frame::Message(pushed));
    }

    #[test]
    fn the_improvement_messages_have_their_documented_shape() {
        let json = |frame: &[u8]| serde_json::from_slice::<serde_json::Value>(&frame[5..]).unwrap();
        let snooze = ClientMessage::Snooze { id: 1, session: "a".into(), until: 9 };
        assert_eq!(
            json(&encode(&Frame::Message(snooze.clone())).unwrap()),
            serde_json::json!({"type": "snooze", "id": 1, "session": "a", "until": 9})
        );
        assert_eq!(round_trip(Frame::Message(snooze.clone())), Frame::Message(snooze));
        let quiet: ClientMessage =
            serde_json::from_str(r#"{"type":"set-quiet","id":2,"on":true}"#).unwrap();
        assert_eq!(quiet, ClientMessage::SetQuiet { id: 2, on: true, until: None });
        let events: ClientMessage =
            serde_json::from_str(r#"{"type":"events","id":3,"since":5}"#).unwrap();
        assert_eq!(events, ClientMessage::Events { id: 3, since: 5 });
        let ping = ClientMessage::Ping { id: 4 };
        assert_eq!(round_trip(Frame::Message(ping.clone())), Frame::Message(ping));
        let pong = DaemonMessage::Pong { id: 4 };
        assert_eq!(
            json(&encode(&Frame::Message(pong)).unwrap()),
            serde_json::json!({"type": "pong", "id": 4})
        );

        let event = LogEvent {
            seq: 7,
            at_ms: 10,
            session: "a".into(),
            title: "t".into(),
            project: "p".into(),
            what: What::Asked { need: Some("te necesita: aprobar".into()) },
            notify: false,
            held: true,
        };
        let logged = DaemonMessage::Events { id: None, events: vec![event.clone()] };
        let back = round_trip(Frame::Message(logged.clone()));
        assert_eq!(back, Frame::Message(logged));
        assert_eq!(
            serde_json::to_value(&event).unwrap()["what"],
            serde_json::json!({"kind": "asked", "need": "te necesita: aprobar"})
        );
        let unknown: What = serde_json::from_str(r#"{"kind":"moved","to":"x"}"#).unwrap();
        assert_eq!(unknown, What::Other);

        let sessions = DaemonMessage::Sessions {
            id: Some(1),
            snapshot: Snapshot::default(),
            records: Vec::new(),
            details: vec![SessionDetail {
                session: "a".into(),
                snoozed_until: Some(5),
                estado: Some("tests verdes".into()),
                ..SessionDetail::default()
            }],
            quiet: Some(QuietRecord { until_ms: None }),
        };
        assert_eq!(round_trip(Frame::Message(sessions.clone())), Frame::Message(sessions));
    }

    #[test]
    fn code_requests_and_answers_have_their_documented_shape() {
        use code::*;
        let json = |frame: &[u8]| serde_json::from_slice::<serde_json::Value>(&frame[5..]).unwrap();
        let query = ClientMessage::Code {
            id: 9,
            request: CodeRequest::Query {
                worktree: "/w".into(),
                text: "cart".into(),
                limit: QUERY_LIMIT,
                recent: Vec::new(),
            },
        };
        assert_eq!(
            json(&encode(&Frame::Message(query.clone())).unwrap()),
            serde_json::json!({"type": "code", "id": 9,
                "request": {"kind": "query", "worktree": "/w", "text": "cart", "limit": 50}})
        );
        let short: ClientMessage = serde_json::from_value(serde_json::json!({"type": "code",
            "id": 9, "request": {"kind": "query", "worktree": "/w", "text": "cart"}}))
        .unwrap();
        assert_eq!(short, query, "limit and recent may be left out");

        let review: ClientMessage = serde_json::from_value(serde_json::json!({"type": "code",
            "id": 1, "request": {"kind": "set-viewed", "session": "a", "path": "x.ts",
            "viewed": true, "base": {"kind": "commit", "sha": "abc"}}}))
        .unwrap();
        assert!(matches!(
            review,
            ClientMessage::Code {
                request: CodeRequest::SetViewed {
                    base: ReviewBase::Commit { .. },
                    viewed: true,
                    ..
                },
                ..
            }
        ));

        let definition = ClientMessage::Code {
            id: 2,
            request: CodeRequest::Definition {
                cursor: Cursor {
                    worktree: "/w".into(),
                    path: "a.ts".into(),
                    at: Point { line: 1, column: 22 },
                    text: None,
                },
            },
        };
        assert_eq!(
            json(&encode(&Frame::Message(definition.clone())).unwrap())["request"],
            serde_json::json!({"kind": "definition", "cursor": {"worktree": "/w",
                "path": "a.ts", "at": {"line": 1, "column": 22}}})
        );
        assert_eq!(round_trip(Frame::Message(definition.clone())), Frame::Message(definition));

        let diff = hangar_files::diff::parse(
            "diff --git a/x.ts b/x.ts\n--- a/x.ts\n+++ b/x.ts\n@@ -1 +1 @@\n-let a = 1;\n+let a = 2;\n",
        );
        let answer = DaemonMessage::Code {
            id: 1,
            answer: CodeAnswer::Review {
                base: Some("abc".into()),
                from: ReviewFrom::SessionStart,
                files: diff.into_iter().map(|diff| ReviewedFile { diff, viewed: true }).collect(),
                viewed: 1,
            },
        };
        let value = json(&encode(&Frame::Message(answer.clone())).unwrap());
        assert_eq!(value["answer"]["kind"], "review");
        assert_eq!(value["answer"]["from"], "session-start");
        let file = &value["answer"]["files"][0];
        assert_eq!(
            (&file["path"], &file["status"], &file["viewed"]),
            (&serde_json::json!("x.ts"), &serde_json::json!("modified"), &serde_json::json!(true))
        );
        assert_eq!(file["hunks"][0]["lines"][1]["kind"], "added");
        assert_eq!(file["hunks"][0]["lines"][1]["new"], 1);
        assert_eq!(round_trip(Frame::Message(answer.clone())), Frame::Message(answer));

        let missing = CodeAnswer::Unavailable {
            server: Some("typescript-language-server".into()),
            install: Some("npm install -g typescript-language-server typescript@6".into()),
            message: "not installed".into(),
        };
        assert_eq!(serde_json::to_value(&missing).unwrap()["kind"], "unavailable");
    }

    #[test]
    fn workspace_symbols_go_out_with_a_default_limit_and_come_back_found() {
        let request: CodeRequest = serde_json::from_value(serde_json::json!({
            "kind": "workspace-symbols", "worktree": "/w", "query": "cart"
        }))
        .unwrap();
        assert_eq!(
            request,
            CodeRequest::WorkspaceSymbols {
                worktree: "/w".into(),
                query: "cart".into(),
                limit: code::QUERY_LIMIT,
            }
        );
        let found = CodeAnswer::Found {
            symbols: vec![code::FoundSymbol {
                name: "Cart".into(),
                kind: 5,
                container: None,
                place: code::Place { path: "/w/a.ts".into(), span: code::Span::default() },
            }],
            index: false,
        };
        let back: CodeAnswer =
            serde_json::from_value(serde_json::to_value(&found).unwrap()).unwrap();
        assert_eq!(back, found);
        assert_eq!(serde_json::to_value(&found).unwrap()["kind"], "found");
    }

    #[test]
    fn an_oversized_frame_is_refused_before_it_is_read() {
        let mut bytes = ((MAX_FRAME + 1) as u32).to_le_bytes().to_vec();
        bytes.push(KIND_OUTPUT);
        let error = read_frame::<_, DaemonMessage>(&mut Cursor::new(bytes)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("over the limit"), "{error}");
        let huge: Frame<DaemonMessage> =
            Frame::Output { session: "a".into(), bytes: vec![0; MAX_FRAME] };
        assert_eq!(encode(&huge).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn broken_frames_are_errors_and_not_panics() {
        for payload in [vec![KIND_OUTPUT], vec![KIND_INPUT, 9, b'a'], vec![7, 0], b"\0{".to_vec()] {
            let mut bytes = (payload.len() as u32).to_le_bytes().to_vec();
            bytes.extend_from_slice(&payload);
            let read = read_frame::<_, ClientMessage>(&mut Cursor::new(bytes));
            assert_eq!(read.unwrap_err().kind(), io::ErrorKind::InvalidData, "{payload:?}");
        }
        let cut = 10u32.to_le_bytes().iter().copied().chain([KIND_MESSAGE]).collect::<Vec<_>>();
        assert!(read_frame::<_, ClientMessage>(&mut Cursor::new(cut)).is_err());
    }

    /// Hands out at most `left` bytes, then reports an end, and remembers the largest buffer it
    /// was asked to fill.
    struct Liar {
        left: usize,
        largest: usize,
    }

    impl Read for Liar {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.largest = self.largest.max(buf.len());
            let n = buf.len().min(self.left);
            buf[..n].fill(b'x');
            self.left -= n;
            Ok(n)
        }
    }

    #[test]
    fn a_length_that_lies_costs_only_the_bytes_that_arrive() {
        let mut head = Cursor::new((MAX_FRAME as u32).to_le_bytes().to_vec());
        let mut liar = Liar { left: 10, largest: 0 };
        let read = read_frame::<_, ClientMessage>(&mut (&mut head).chain(&mut liar));
        assert_eq!(read.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert!(liar.largest < 64 * 1024, "asked to fill {} bytes", liar.largest);
    }

    #[test]
    fn a_profile_never_shares_the_real_endpoint() {
        let real = Endpoint::for_state(Path::new("/h/.local/state/hangar"), true, "alex b");
        let trial = Endpoint::for_state(Path::new("/tmp/p/state"), false, "alex b");
        assert_ne!(real, trial);
        if !cfg!(windows) {
            assert_eq!(real, Endpoint::Socket("/h/.local/state/hangar/hangard.sock".into()));
        }
    }

    #[test]
    fn a_pipe_is_named_after_its_tag_and_the_profile_hash() {
        assert_eq!(pipe_name("S-1-5-21-7", Path::new("/s"), true), "hangard-S-1-5-21-7");
        let profile = pipe_name("S-1-5-21-7", Path::new("/tmp/p/state"), false);
        assert!(profile.starts_with("hangard-S-1-5-21-7-"));
        assert_eq!(profile.len(), "hangard-S-1-5-21-7-".len() + 16);
        assert_eq!(sanitize("alex b"), "alex_b");
    }

    #[test]
    fn the_legacy_pipe_swaps_the_sid_for_the_user_name() {
        let real = legacy_pipe("hangard-S-1-5-21-7", "S-1-5-21-7", "alex_b");
        assert_eq!(real.as_deref(), Some("hangard-alex_b"));
        let trial = legacy_pipe("hangard-S-1-5-21-7-00ff", "S-1-5-21-7", "alex_b");
        assert_eq!(trial.as_deref(), Some("hangard-alex_b-00ff"));
        assert_eq!(legacy_pipe("hangard-alex_b", "alex_b", "alex_b"), None);
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_pipe_carries_the_users_sid() {
        let sid = owner::own_sid().unwrap();
        assert!(sid.starts_with("S-1-5-"), "{sid}");
        let real = Endpoint::for_state(Path::new("C:/s"), true, "alex b");
        assert_eq!(real, Endpoint::Pipe(format!("hangard-{sid}")));
        assert_eq!(real.legacy("alex b"), Some(Endpoint::Pipe("hangard-alex_b".into())));
        let sddl = pipe_security().unwrap();
        assert_eq!(sddl, format!("D:P(A;;GA;;;{sid})(A;;GA;;;SY)"));
        assert!(!sddl.contains(";WD)") && !sddl.contains(";AN)"), "no Everyone, no Anonymous");
    }

    #[cfg(windows)]
    #[test]
    fn a_daemon_run_by_this_user_passes_and_anyone_elses_is_refused() {
        check_daemon_owner(Some(std::process::id())).unwrap();
        // Process 4 is the kernel's System process, owned by SYSTEM.
        let err = check_daemon_owner(Some(4)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        assert!(check_daemon_owner(None::<u32>).is_err());
        assert!(check_daemon_owner(Some(-1_i64)).is_err(), "a negative pid is not this user");
    }
}
