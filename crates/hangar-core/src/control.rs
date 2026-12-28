//! How an agent drives Hangar from its own terminal.
//!
//! The `hangar` binary run from a session (`hangar sessions`, `show`, `next`, `send`, `new`,
//! `link`) talks to the running window through files under `~/.local/state/hangar/control/`,
//! the same shape `hangar shot` and `hangar rename` already use:
//!
//! - the window writes `sessions.json`, a snapshot of every session, on each refresh where
//!   something changed and at least every `HEARTBEAT_MS`;
//! - a command that needs the window writes `requests/<id>.json` and waits for
//!   `replies/<id>.json`, which the window writes on its 500 ms tick.
//!
//! Requests that change what is on screen pass through `turn::Turns` first. Which sessions a
//! caller may see is decided on the command line side by `accounts`.
//!
//! GTK-free so the protocol, the lookup and the order are unit tested.

pub mod cli;

use crate::accounts::{Account, Resolver};
use crate::config::ViewRecord;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The window's answers when what a request names is missing. A caller of another account gets
/// exactly the same answer, so nothing it reads tells the two apart.
pub const NOT_FOUND_SESSION: &str = "no encontré esa sesión";
pub const NOT_FOUND_FOLDER: &str = "esa carpeta no existe";
pub const NOT_FOUND_PROJECT: &str = "no encontré ese proyecto";

/// What `hangar close-session` prints once the session is closed.
pub const SESSION_CLOSED: &str = "sesión cerrada; su worktree y su conversación quedan";

/// What the in-process window answers to a request only `hangard` carries out.
pub const NEEDS_DAEMON: &str =
    "eso lo hace hangard: esta ventana corre sus propias sesiones y no lo tiene";

/// What a conversation view says while a new session waits for Claude Code to write its
/// transcript, which it does at the first prompt.
pub const WAITING_FOR_CLAUDE: &str = "Esperando a Claude Code…";

/// What it says when the transcript of a session that started long ago is not there.
pub const NO_TRANSCRIPT: &str = "no encontré la transcripción de esta sesión";

/// How long after a session started a missing transcript still means Claude Code has not been
/// given its first prompt yet.
pub const FIRST_PROMPT_GRACE_MS: u64 = 30 * 60 * 1000;

/// When the session with this id started, for the ids `ids::new_id` makes (nanoseconds since
/// 1970 in hex); `None` for any other id.
pub fn started_ms(session: &str) -> Option<u64> {
    let nanos = u128::from_str_radix(session, 16).ok()?;
    u64::try_from(nanos / 1_000_000).ok()
}

/// Whether a session whose transcript is missing still waits for its first prompt: it started
/// less than [`FIRST_PROMPT_GRACE_MS`] ago (a clock a minute behind counts as now).
pub fn awaits_first_prompt(session: &str, now_ms: u64) -> bool {
    started_ms(session).is_some_and(|started| {
        started <= now_ms.saturating_add(60_000)
            && now_ms.saturating_sub(started) < FIRST_PROMPT_GRACE_MS
    })
}

/// What to say for a session whose transcript does not exist: [`WAITING_FOR_CLAUDE`] while it
/// is new, [`NO_TRANSCRIPT`] after.
pub fn missing_transcript_note(session: &str, now_ms: u64) -> &'static str {
    match awaits_first_prompt(session, now_ms) {
        true => WAITING_FOR_CLAUDE,
        false => NO_TRANSCRIPT,
    }
}

/// The programs `hangar outside` opens a session's folder in, in the order of
/// `platform::outside_programs`.
pub const OUTSIDE: [&str; 3] = ["code", "files", "terminal"];

/// How often the window rewrites the snapshot when nothing changed, so a command can tell a
/// running window from one that closed.
pub const HEARTBEAT_MS: u64 = 5_000;

/// A snapshot older than this means the window is not running.
pub const STALE_MS: u64 = 15_000;

pub fn dir() -> PathBuf {
    crate::config::state_dir().join("control")
}

pub fn snapshot_path() -> PathBuf {
    dir().join("sessions.json")
}

pub fn requests_dir() -> PathBuf {
    dir().join("requests")
}

pub fn replies_dir() -> PathBuf {
    dir().join("replies")
}

/// Every session as the window sees it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    pub written_ms: u64,
    /// The session on screen.
    pub active: Option<String>,
    pub sessions: Vec<Session>,
    /// Who wrote it: `None` for the window, `hangard` for the daemon. Lets the daemon tell a
    /// live window, which it must not run beside, from its own last heartbeat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writer: Option<String>,
    /// Whether the "☕" hold keeps the machine running with the lid closed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lid: bool,
}

/// Writes the snapshot whole and then renames it, so a command never reads half of it.
pub fn write_snapshot(snapshot: &Snapshot) -> std::io::Result<()> {
    let text = serde_json::to_string(snapshot).map_err(std::io::Error::other)?;
    let path = snapshot_path();
    let partial = path.with_extension("json.tmp");
    std::fs::create_dir_all(dir())?;
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, &path)
}

/// Whether `id` may name a file in Hangar's state folders: letters, digits and dashes only, so
/// an id taken from a request or the environment never climbs out of its folder.
pub fn is_safe_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Answers request `id` for the command waiting on `replies/<id>.json`. An id that could name a
/// file outside that folder is refused.
pub fn write_reply(id: &str, ok: bool, message: &str) -> std::io::Result<()> {
    if !is_safe_id(id) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "unsafe request id"));
    }
    let reply = Reply { ok, message: message.to_string() };
    let text = serde_json::to_string(&reply).map_err(std::io::Error::other)?;
    let dir = replies_dir();
    let partial = dir.join(format!(".{id}"));
    std::fs::create_dir_all(&dir)?;
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, dir.join(format!("{id}.json")))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub name: String,
    pub project: String,
    pub folder: PathBuf,
    #[serde(default)]
    pub branch: String,
    /// A `status::State` slug: working, needs-you, done or paused.
    pub state: String,
    /// Why it waits for the user (a `view::Waiting` label), when it does.
    #[serde(default)]
    pub waiting: Option<String>,
    /// Its place in the order the user should get to waiting sessions, 0 first.
    #[serde(default)]
    pub attention: Option<usize>,
    #[serde(default)]
    pub asleep: bool,
}

/// What a command asks the window to do.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Action {
    /// Put a session on screen.
    Show {
        session: String,
    },
    /// Open a new session with this id, in a folder or in a new worktree of a repository.
    New {
        id: String,
        folder: Option<PathBuf>,
        repo: Option<PathBuf>,
        branch: Option<String>,
        name: Option<String>,
        /// Typed into the session once Claude itself is ready.
        prompt: Option<String>,
        background: bool,
        /// What to answer the account wrapper's `Account?` question with; empty is Enter.
        account: String,
        /// What it runs instead of the configured agent command: `shell` for an empty
        /// terminal, or a known agent (`agent::Registry`). Only in an existing folder.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run: Option<String>,
    },
    /// Type into a session, and submit it when `enter`.
    Send {
        session: String,
        text: String,
        enter: bool,
    },
    /// The last lines of a session's terminal.
    Screen {
        session: String,
        lines: u32,
    },
    /// Attach pull requests, tickets or artifacts to a session, for the search to find it by.
    Link {
        session: String,
        links: Vec<String>,
    },
    /// Add a repository to the projects Hangar knows.
    AddProject {
        repo: PathBuf,
    },
    /// Take a repository off that list. Nothing on disk is touched.
    RemoveProject {
        repo: PathBuf,
    },
    /// Change a project's emoji or letters, or with `image` its logo; empty and no image goes
    /// back to its own icon.
    Icon {
        repo: PathBuf,
        icon: String,
        /// A picture to make its logo, read by whoever carries the request out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image: Option<PathBuf>,
    },
    Pause {
        session: String,
        paused: bool,
    },
    /// Mark a session read, its notices included, or unread.
    Mark {
        session: String,
        unread: bool,
    },
    Rename {
        session: String,
        name: String,
    },
    /// Close a session that is not working, keeping its worktree and conversation.
    Close {
        session: String,
    },
    /// Fast-forward a session's worktree onto the remote default branch.
    Update {
        session: String,
    },
    /// Put a session on screen with a file, a file's patch or all its changes open.
    Open {
        session: String,
        what: Target,
    },
    /// Filter the session list.
    Filter {
        record: ViewRecord,
    },
    /// Keep a named view of the session list.
    SaveView {
        record: ViewRecord,
    },
    /// Keep the machine awake with the lid closed, or stop.
    Lid {
        on: bool,
    },
    /// What the daemon knows of these sessions beyond their state: the Estado and need lines,
    /// the pull request, the context and the local servers. Sessions the caller may not see
    /// are left out of the answer.
    Detail {
        sessions: Vec<String>,
    },
    /// The logged events after `since_ms`, waiting up to `wait_ms` for one when there are none.
    Events {
        since_ms: u64,
        #[serde(default)]
        wait_ms: u64,
    },
    /// A session's pull request, its checks and its review.
    Pr {
        session: String,
    },
    /// The images, screenshots and documents a session's conversation shared.
    Media {
        session: String,
    },
    /// A session's subagents and the commands it left running in the background.
    Tasks {
        session: String,
    },
    /// What a session changed, file by file, with the files marked viewed: `base` is
    /// `session`, `uncommitted` or `branch`.
    Review {
        session: String,
        base: String,
    },
    /// Where the name at `line` and `column` (both from 0, the column in bytes) of a file of a
    /// session's worktree is defined, asked of the daemon's language server.
    Definition {
        session: String,
        path: PathBuf,
        line: u32,
        column: u32,
    },
    /// Report a state for a session by hand: working, needs-you or done.
    SetState {
        session: String,
        state: String,
    },
    /// Put a session off until `until_ms`; 0 brings it back now.
    Snooze {
        session: String,
        until_ms: u64,
    },
    /// Close the sessions of a session's worktree and remove it, with `hangar close
    /// --worktree`'s checks.
    RemoveWorktree {
        session: String,
        force: bool,
    },
    /// Start a sleeping session; its saved conversation resumes.
    Wake {
        session: String,
    },
    /// Forget the saved view of this name that shows exactly these projects: `project` and
    /// `more_projects` as its `ViewRecord` holds them.
    DeleteView {
        name: String,
        project: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        more_projects: Vec<PathBuf>,
    },
    /// Open a session's folder in one of [`OUTSIDE`].
    Outside {
        session: String,
        program: String,
    },
    /// "No molestar" on until `until_ms` (or until turned off), or off.
    Quiet {
        on: bool,
        until_ms: Option<u64>,
    },
    /// A second `hangar-next` started for this profile: bring the window to the front and run
    /// the options it was started with (`--open`, `--type`, `--view`, `--leader`). Only the user's
    /// own launches raise it; an agent's start a window of their own.
    Raise {
        #[serde(default)]
        args: Vec<String>,
    },
    /// Show a presentation over the whole window; with `add`, its slides join the one on
    /// screen. `at` is the slide to show, from 0.
    Present {
        deck: crate::present::Deck,
        #[serde(default)]
        add: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<usize>,
    },
    /// An action a newer program sent that this one does not know; answered as not done.
    #[serde(other)]
    Unknown,
}

/// What `hangar open` and `hangar diff` show. Paths are inside the session's folder.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Target {
    File {
        path: PathBuf,
        line: Option<i32>,
    },
    Diff {
        path: PathBuf,
    },
    Changes,
    Branch,
    /// The session's conversation view.
    Chat,
    /// The session's file tree.
    Files,
}

impl Action {
    /// Whether doing this changes what is on screen, and so has to wait its turn.
    pub fn changes_screen(&self) -> bool {
        match self {
            Action::Show { .. }
            | Action::Open { .. }
            | Action::Filter { .. }
            | Action::Present { .. }
            | Action::Close { .. } => true,
            Action::New { background, .. } => !background,
            Action::Send { .. }
            | Action::Screen { .. }
            | Action::Link { .. }
            | Action::AddProject { .. }
            | Action::RemoveProject { .. }
            | Action::Icon { .. }
            | Action::Pause { .. }
            | Action::Mark { .. }
            | Action::Rename { .. }
            | Action::Update { .. }
            | Action::SaveView { .. }
            | Action::Lid { .. }
            | Action::Detail { .. }
            | Action::Events { .. }
            | Action::Pr { .. }
            | Action::Media { .. }
            | Action::Tasks { .. }
            | Action::Review { .. }
            | Action::Definition { .. }
            | Action::SetState { .. }
            | Action::Snooze { .. }
            | Action::RemoveWorktree { .. }
            | Action::Wake { .. }
            | Action::DeleteView { .. }
            | Action::Outside { .. }
            | Action::Quiet { .. }
            | Action::Raise { .. }
            | Action::Unknown => false,
        }
    }

    /// The session it acts on, when it acts on an existing one.
    pub fn session(&self) -> Option<&str> {
        match self {
            Action::Show { session }
            | Action::Send { session, .. }
            | Action::Screen { session, .. }
            | Action::Link { session, .. }
            | Action::Pause { session, .. }
            | Action::Mark { session, .. }
            | Action::Rename { session, .. }
            | Action::Close { session }
            | Action::Update { session }
            | Action::Open { session, .. }
            | Action::Pr { session }
            | Action::Media { session }
            | Action::Tasks { session }
            | Action::Review { session, .. }
            | Action::Definition { session, .. }
            | Action::SetState { session, .. }
            | Action::Snooze { session, .. }
            | Action::RemoveWorktree { session, .. }
            | Action::Wake { session }
            | Action::Outside { session, .. } => Some(session),
            Action::New { .. }
            | Action::AddProject { .. }
            | Action::RemoveProject { .. }
            | Action::Icon { .. }
            | Action::Filter { .. }
            | Action::Present { .. }
            | Action::SaveView { .. }
            | Action::Lid { .. }
            | Action::Detail { .. }
            | Action::Events { .. }
            | Action::DeleteView { .. }
            | Action::Quiet { .. }
            | Action::Raise { .. }
            | Action::Unknown => None,
        }
    }

    /// The answer when what it names is missing, or belongs to another account.
    pub fn not_found(&self) -> &'static str {
        match self {
            Action::New { folder: None, repo: Some(_), .. }
            | Action::RemoveProject { .. }
            | Action::Icon { .. }
            | Action::Filter { .. } => NOT_FOUND_PROJECT,
            Action::New { .. } | Action::AddProject { .. } => NOT_FOUND_FOLDER,
            _ => NOT_FOUND_SESSION,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    /// The pane the command was run from, if any.
    pub caller: Option<String>,
    /// When the window gives up on it, in ms since the epoch.
    pub deadline_ms: u64,
    /// The config folder of the agent that asked, or `None` for the user, who may act on anything.
    #[serde(default)]
    pub account: Option<PathBuf>,
    pub action: Action,
}

impl Request {
    /// Who holds the screen for this request in `turn::Turns`.
    pub fn holder(&self) -> String {
        self.caller.clone().unwrap_or_else(|| "terminal".into())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Reply {
    pub ok: bool,
    pub message: String,
}

/// Whether the caller of `request` may act on what it names. `session_folder` is the folder of
/// the session it names, `None` when there is no such session; `chats_base` is the personal
/// chats folder.
pub fn allowed(
    resolver: &Resolver,
    request: &Request,
    session_folder: Option<&Path>,
    chats_base: &Path,
) -> bool {
    let Some(dir) = &request.account else { return true };
    let caller = Account::from_config_dir(Some(&dir.to_string_lossy()), &resolver.home);
    match &request.action {
        Action::New { folder: Some(folder), .. } => resolver.may_open(&caller, folder, chats_base),
        Action::New { repo: Some(repo), .. } => resolver.for_folder(repo) == caller,
        Action::New { .. } => false,
        Action::AddProject { repo }
        | Action::RemoveProject { repo }
        | Action::Icon { repo, .. } => resolver.for_folder(repo) == caller,
        // A view names every project it shows; one of another account refuses the whole view.
        Action::Filter { record } | Action::SaveView { record } => {
            record.chosen_projects().iter().all(|repo| resolver.for_folder(repo) == caller)
        }
        // The daemon deletes only the view that shows exactly the projects named here, so a
        // view with a project of another account is out of the caller's reach.
        Action::DeleteView { project, more_projects, .. } => {
            project.iter().chain(more_projects).all(|repo| resolver.for_folder(repo) == caller)
        }
        // These name nothing that belongs to an account; the daemon leaves the sessions
        // and events of other accounts out of `Detail` and `Events` itself.
        Action::Lid { .. }
        | Action::Detail { .. }
        | Action::Events { .. }
        | Action::Quiet { .. } => true,
        // A presentation shows the user files the agent can already read, and none of
        // another account's sessions.
        Action::Present { .. } => true,
        action => match (action.session(), session_folder) {
            (Some(session), Some(folder)) => resolver.account_of(session, folder) == caller,
            _ => false,
        },
    }
}

/// Whether the caller of `request` may see the session `session` working in `folder`: what
/// `Detail` and `Events` answer with is cut to these.
pub fn may_see(resolver: &Resolver, request: &Request, session: &str, folder: &Path) -> bool {
    let Some(dir) = &request.account else { return true };
    let caller = Account::from_config_dir(Some(&dir.to_string_lossy()), &resolver.home);
    resolver.account_of(session, folder) == caller
}

/// Why a session lookup found nothing to act on.
#[derive(Debug, PartialEq, Eq)]
pub enum Lookup<'a> {
    Found(&'a Session),
    NotFound,
    Ambiguous(Vec<&'a Session>),
}

/// Whether a session matches a search: every word appears in its id, name, project, branch
/// or folder, ignoring case.
pub fn matches(session: &Session, query: &str) -> bool {
    let haystack = format!(
        "{} {} {} {} {}",
        session.id,
        session.name,
        session.project,
        session.branch,
        session.folder.display()
    )
    .to_lowercase();
    query.split_whitespace().all(|word| haystack.contains(&word.to_lowercase()))
}

/// A session by its exact id, or else by a search that matches exactly one.
pub fn find<'a>(sessions: &'a [Session], query: &str) -> Lookup<'a> {
    if let Some(exact) = sessions.iter().find(|s| s.id == query) {
        return Lookup::Found(exact);
    }
    let hits: Vec<&Session> = sessions.iter().filter(|s| matches(s, query)).collect();
    match hits.len() {
        0 => Lookup::NotFound,
        1 => Lookup::Found(hits[0]),
        _ => Lookup::Ambiguous(hits),
    }
}

/// The waiting session the user should see next, leaving out the ones in `skip` (the session
/// already on screen and the caller's own).
pub fn next<'a>(sessions: &'a [Session], skip: &[&str]) -> Option<&'a Session> {
    sessions
        .iter()
        .filter(|s| !skip.contains(&s.id.as_str()))
        .filter_map(|s| s.attention.map(|rank| (rank, s)))
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, s)| s)
}

/// Where the free chat called `name` lives inside `chats_dir`, using the same folder names the
/// palette and the phone give chats.
pub fn chat_folder(chats_dir: &Path, name: &str) -> Option<PathBuf> {
    crate::chats::slug(name).map(|slug| chats_dir.join(slug))
}

/// Whether `folder` is one Hangar made itself: a worktree git lists for one of `repos`, right
/// under `<workspaces_dir>/<repo name>`, or a free chat of any account, right under its chats
/// folder. Paths are compared once resolved, so `..`, letter case on Windows or a `\\?\`
/// prefix name the same folder, and a folder that does not exist is never one.
pub fn made_by_hangar(
    folder: &Path,
    repos: &[PathBuf],
    workspaces_dir: &Path,
    chats_dir: &Path,
) -> bool {
    let Ok(folder) = crate::platform::canonicalize(folder) else { return false };
    let Some(parent) = folder.parent() else { return false };
    let worktree = repos.iter().any(|repo| {
        let holder = workspaces_dir.join(crate::git::repo_name(repo));
        same_folder(parent, &holder) && registered_worktree(&folder, repo)
    });
    worktree || crate::chats::list_all(chats_dir).iter().any(|chat| same_folder(&folder, chat))
}

/// Whether two paths name the same existing folder.
fn same_folder(a: &Path, b: &Path) -> bool {
    let (Ok(a), Ok(b)) = (crate::platform::canonicalize(a), crate::platform::canonicalize(b))
    else {
        return false;
    };
    match crate::platform::Os::CURRENT == crate::platform::Os::Windows {
        true => a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase(),
        false => a == b,
    }
}

/// Whether `folder` is a worktree of `repo`: its `.git` file points into the repository's
/// `.git/worktrees`, which is what `git worktree add` writes and `git worktree list` reads.
fn registered_worktree(folder: &Path, repo: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(folder.join(".git")) else { return false };
    let Some(gitdir) = text.lines().find_map(|l| l.strip_prefix("gitdir:")) else {
        return false;
    };
    let gitdir = folder.join(gitdir.trim());
    let Some(holder) = gitdir.parent() else { return false };
    same_folder(holder, &repo.join(".git").join("worktrees"))
}

/// How long a started session gets to reach a prompt before Hangar stops waiting for it.
pub const LAUNCH_GIVE_UP_MS: u64 = 180_000;

/// How long Claude must have been ready before the prompt is typed, so it lands in the input
/// box and not in the middle of the welcome screen being drawn.
pub const READY_SETTLE_MS: u64 = 1_500;

/// How long after a key to the trust dialog the next one waits, so it acts on the redrawn
/// dialog and not on the one the key already changed.
pub const TRUST_KEY_GAP_MS: u64 = 1_200;

/// Keys sent to one trust dialog before Hangar leaves it alone: two moves and an Enter are
/// enough for both versions of it, the rest is room for a redraw that came late.
pub const TRUST_MAX_KEYS: u32 = 6;

/// How long Claude Code's "didn't start" line must stay on screen with no dialog under it
/// before the prompt is dropped: the start command's fallback may draw the dialog again.
pub const REFUSED_SETTLE_MS: u64 = 5_000;

/// How long the screen of an agent Hangar cannot read must stay still, after it first drew
/// something, before its card counts it as ready. Long enough for a welcome screen that
/// draws in pieces.
pub const QUIET_READY_MS: u64 = 3_000;

/// Words other agents show while they ask whether to trust a folder: Codex's "Do you trust the
/// contents of this directory?" and "allow Codex to work in this folder", Gemini's "Do you
/// trust this folder?".
const TRUST_DIALOG_WORDS: &[&str] =
    &["do you trust", "trust this folder", "trust the contents", "to work in this folder"];

/// Whether an agent Hangar cannot read is asking to trust its folder.
pub fn generic_trust_dialog(screen: &str) -> bool {
    let screen = screen.to_lowercase();
    TRUST_DIALOG_WORDS.iter().any(|words| screen.contains(words))
}

/// The down arrow, as a terminal sends it.
pub const KEY_DOWN: &[u8] = b"\x1b[B";

/// What a starting session shows, read once per tick.
pub struct Sighting<'a> {
    /// Every row of its screen.
    pub screen: &'a str,
    /// The row the cursor is on, where the account wrapper asks its question.
    pub cursor_line: &'a str,
    /// Whether the agent's hook has reported a state yet.
    pub reported: bool,
    /// Whether the session's terminal has ended.
    pub exited: bool,
}

/// What to do with a starting session on this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// Send these bytes; they answer the folder trust dialog.
    Press(&'static [u8]),
    /// Claude Code waits for a prompt: type it now.
    Ready,
    /// It never got there; drop it without typing anything.
    GiveUp,
}

/// A session Hangar started, followed until Claude Code in it can take a first prompt.
///
/// Nothing is ever typed on a guess. The prompt goes in only once Claude Code's input box is
/// on screen, or its hook reported a state with no dialog in the way, and has stayed so for
/// `READY_SETTLE_MS`. The account question is never answered here: a session started for an
/// agent is started with its account (`accounts::Pin`), so the question only appears in front
/// of the user, who answers it himself.
#[derive(Clone, Debug)]
pub struct Launching {
    pub started_ms: u64,
    /// Whether this session may get past Claude Code's folder trust dialog on its own.
    pub trust: bool,
    /// How its screen says it is ready: Claude Code's, or any other agent's.
    pub screen: crate::agent::ScreenDialect,
    ready_since: Option<u64>,
    refused_since: Option<u64>,
    trust_key_ms: Option<u64>,
    trust_keys: u32,
    /// For an agent read by [`ScreenDialect::Generic`]: the screen last seen, by its hash, and
    /// since when it has not changed.
    ///
    /// [`ScreenDialect::Generic`]: crate::agent::ScreenDialect::Generic
    still: Option<(u64, u64)>,
}

impl Launching {
    pub fn new(started_ms: u64, trust: bool) -> Self {
        Launching::for_screen(started_ms, trust, crate::agent::ScreenDialect::Claude)
    }

    /// A session whose agent's screen is read as `screen` says.
    pub fn for_screen(started_ms: u64, trust: bool, screen: crate::agent::ScreenDialect) -> Self {
        Launching {
            started_ms,
            trust,
            screen,
            ready_since: None,
            refused_since: None,
            trust_key_ms: None,
            trust_keys: 0,
            still: None,
        }
    }

    /// Follows a session started in `folder`, read as `screen` says. Claude Code passes the
    /// trust dialog on its own only when Hangar made the folder (see [`made_by_hangar`]);
    /// another agent never gets a key.
    pub fn in_folder(
        started_ms: u64,
        folder: &Path,
        config: &crate::config::Config,
        screen: crate::agent::ScreenDialect,
    ) -> Self {
        let made = screen == crate::agent::ScreenDialect::Claude
            && made_by_hangar(folder, &config.repos, &config.workspaces_dir, &config.chats_dir);
        Launching::for_screen(started_ms, made, screen)
    }

    /// Follows a session only to hold text until Claude Code can take it; it never presses a
    /// key, since whatever looks like a dialog in a running session may be something else.
    pub fn queued(started_ms: u64) -> Self {
        Launching::new(started_ms, false)
    }

    pub fn step(&mut self, seen: &Sighting, now: u64) -> Step {
        if seen.exited {
            return Step::GiveUp;
        }
        if self.screen == crate::agent::ScreenDialect::Generic {
            if now.saturating_sub(self.started_ms) > LAUNCH_GIVE_UP_MS {
                return Step::GiveUp;
            }
            return self.step_generic(seen, now);
        }
        if let Some(trust) = crate::context::trust_dialog(seen.screen) {
            self.ready_since = None;
            self.refused_since = None;
            if !self.trust || self.trust_keys >= TRUST_MAX_KEYS {
                // The dialog is the user's to answer; the prompt waits for him however long.
                self.started_ms = now;
                return Step::Wait;
            }
            let resting =
                self.trust_key_ms.is_some_and(|at| now.saturating_sub(at) < TRUST_KEY_GAP_MS);
            if resting {
                return Step::Wait;
            }
            self.trust_key_ms = Some(now);
            self.trust_keys += 1;
            return match trust {
                crate::context::Trust::OnYes => Step::Press(b"\r"),
                crate::context::Trust::Elsewhere => Step::Press(KEY_DOWN),
            };
        }
        if now.saturating_sub(self.started_ms) > LAUNCH_GIVE_UP_MS {
            return Step::GiveUp;
        }
        // A dialog with anything drawn under its hint is not understood: never ready.
        let ready = !crate::context::is_account_prompt(seen.cursor_line)
            && !crate::context::dialog_drawn(seen.screen)
            && (seen.reported || crate::context::input_box_ready(seen.screen));
        if !ready {
            self.ready_since = None;
            if !crate::context::trust_refused(seen.screen) {
                self.refused_since = None;
                return Step::Wait;
            }
            let since = *self.refused_since.get_or_insert(now);
            return match now.saturating_sub(since) >= REFUSED_SETTLE_MS {
                true => Step::GiveUp,
                false => Step::Wait,
            };
        }
        let since = *self.ready_since.get_or_insert(now);
        match now.saturating_sub(since) >= READY_SETTLE_MS {
            true => Step::Ready,
            false => Step::Wait,
        }
    }

    /// An agent whose screen Hangar cannot read looks ready once it drew something and then
    /// stayed still for [`QUIET_READY_MS`], never while it asks whether to trust its folder.
    /// That only marks the card: nothing is ever typed into such an agent on this guess, and
    /// nothing is pressed on its dialogs.
    fn step_generic(&mut self, seen: &Sighting, now: u64) -> Step {
        use std::hash::{Hash, Hasher};
        if seen.screen.trim().is_empty() || generic_trust_dialog(seen.screen) {
            self.still = None;
            return Step::Wait;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        seen.screen.hash(&mut hasher);
        let hash = hasher.finish();
        match self.still {
            Some((last, since)) if last == hash => {
                match now.saturating_sub(since) >= QUIET_READY_MS {
                    true => Step::Ready,
                    false => Step::Wait,
                }
            }
            _ => {
                self.still = Some((hash, now));
                Step::Wait
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, name: &str, project: &str, attention: Option<usize>) -> Session {
        Session {
            id: id.into(),
            name: name.into(),
            project: project.into(),
            folder: PathBuf::from(format!("/w/{project}/{id}")),
            branch: format!("feat/{id}"),
            state: "done".into(),
            attention,
            ..Session::default()
        }
    }

    #[test]
    fn a_reply_never_lands_outside_the_replies_folder() {
        assert!(is_safe_id("18f3a2b-0c"));
        for bad in ["", "../x", "a/b", r"a\b", "..", "a.json", "a b"] {
            assert!(!is_safe_id(bad), "{bad:?} must be refused");
        }
        let refused = write_reply("../../escape", true, "x").unwrap_err();
        assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn find_prefers_the_exact_id_then_a_single_match() {
        let sessions = vec![
            session("a1", "KEV-130 login", "hangar", None),
            session("b2", "KEV-131 tabs", "orca", None),
        ];
        assert!(matches!(find(&sessions, "b2"), Lookup::Found(s) if s.id == "b2"));
        assert!(matches!(find(&sessions, "kev-130"), Lookup::Found(s) if s.id == "a1"));
        assert!(matches!(find(&sessions, "orca tabs"), Lookup::Found(s) if s.id == "b2"));
        assert!(matches!(find(&sessions, "KEV"), Lookup::Ambiguous(hits) if hits.len() == 2));
        assert_eq!(find(&sessions, "nothing"), Lookup::NotFound);
    }

    #[test]
    fn next_takes_the_first_waiting_session_not_skipped() {
        let sessions = vec![
            session("quiet", "", "p", None),
            session("second", "", "p", Some(1)),
            session("first", "", "p", Some(0)),
        ];
        assert_eq!(next(&sessions, &[]).map(|s| s.id.as_str()), Some("first"));
        assert_eq!(next(&sessions, &["first"]).map(|s| s.id.as_str()), Some("second"));
        assert_eq!(next(&sessions, &["first", "second"]), None);
    }

    #[test]
    fn only_screen_changes_wait_their_turn() {
        assert!(Action::Show { session: "a".into() }.changes_screen());
        assert!(
            !Action::Send { session: "a".into(), text: "x".into(), enter: true }.changes_screen()
        );
        let new = |background| Action::New {
            id: "n".into(),
            folder: None,
            repo: None,
            branch: None,
            name: None,
            prompt: None,
            background,
            account: String::new(),
            run: None,
        };
        assert!(new(false).changes_screen());
        assert!(!new(true).changes_screen());
        assert!(!link("a").changes_screen());
    }

    fn link(session: &str) -> Action {
        Action::Link { session: session.into(), links: vec!["FS-519".into()] }
    }

    fn add_project(repo: &str) -> Action {
        Action::AddProject { repo: repo.into() }
    }

    #[test]
    fn a_raise_round_trips_and_an_unknown_action_still_parses() {
        let raise = request(None, Action::Raise { args: vec!["--open".into(), "2".into()] });
        let text = serde_json::to_string(&raise).unwrap();
        assert!(text.contains(r#""kind":"raise""#), "{text}");
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), raise);
        let old = r#"{"id":"r","caller":null,"deadline_ms":0,"action":{"kind":"raise"}}"#;
        let parsed: Request = serde_json::from_str(old).unwrap();
        assert_eq!(parsed.action, Action::Raise { args: Vec::new() });
        let newer =
            r#"{"id":"r","caller":null,"deadline_ms":0,"action":{"kind":"teleport","x":1}}"#;
        let parsed: Request = serde_json::from_str(newer).expect("an unknown kind parses");
        assert_eq!(parsed.action, Action::Unknown);
        assert!(!Action::Unknown.changes_screen() && Action::Unknown.session().is_none());
        assert!(!Action::Raise { args: Vec::new() }.changes_screen());
    }

    #[test]
    fn only_the_user_raises_the_window() {
        use crate::accounts::{Resolver, Rules};
        let home = Path::new("/h");
        let rules = Rules::parse(r#"{"profiles":{"personal":"","work":"/h/.claude-work"}}"#);
        let resolver = Resolver::fixed(home, rules, Default::default(), Path::new("/none"));
        let raise = Action::Raise { args: Vec::new() };
        let base = Path::new("/h/hangar-chats");
        assert!(allowed(&resolver, &request(None, raise.clone()), None, base));
        let agent = request(Some("/h/.claude-work"), raise);
        assert!(!allowed(&resolver, &agent, None, base), "an agent opens a window of its own");
    }

    #[test]
    fn an_agent_of_any_account_presents() {
        use crate::accounts::{Resolver, Rules};
        let home = Path::new("/h");
        let rules = Rules::parse(r#"{"profiles":{"personal":"","work":"/h/.claude-work"}}"#);
        let resolver = Resolver::fixed(home, rules, Default::default(), Path::new("/none"));
        let present = Action::Present { deck: Default::default(), add: false, at: None };
        let agent = request(Some("/h/.claude-work"), present);
        assert!(allowed(&resolver, &agent, None, Path::new("/h/hangar-chats")));
    }

    #[test]
    fn a_missing_transcript_waits_for_claude_only_while_the_session_is_new() {
        let now = 1_795_874_709_000;
        let id = |ms: u64| format!("{:x}", u128::from(ms) * 1_000_000 + 123);
        assert_eq!(started_ms(&id(now)), Some(now));
        assert_eq!(missing_transcript_note(&id(now - 5_000), now), WAITING_FOR_CLAUDE);
        assert_eq!(missing_transcript_note(&id(now + 2_000), now), WAITING_FOR_CLAUDE, "skew");
        let old = now - FIRST_PROMPT_GRACE_MS - 1;
        assert_eq!(missing_transcript_note(&id(old), now), NO_TRANSCRIPT);
        assert_eq!(missing_transcript_note("pane-7", now), NO_TRANSCRIPT, "not a hex id");
        assert_eq!(missing_transcript_note(&id(now + 3_600_000), now), NO_TRANSCRIPT);
    }

    #[test]
    fn requests_survive_the_round_trip_through_a_file() {
        let request = Request {
            id: "r".into(),
            caller: Some("p".into()),
            deadline_ms: 9,
            account: Some(PathBuf::from("/h/.claude-work")),
            action: Action::Send { session: "s".into(), text: "/ship KEV-130".into(), enter: true },
        };
        let text = serde_json::to_string(&request).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), request);
        assert_eq!(request.holder(), "p");
    }

    fn request(account: Option<&str>, action: Action) -> Request {
        Request {
            id: "r".into(),
            caller: None,
            deadline_ms: 0,
            account: account.map(PathBuf::from),
            action,
        }
    }

    fn new_in(folder: Option<&str>, repo: Option<&str>) -> Action {
        Action::New {
            id: "n".into(),
            folder: folder.map(PathBuf::from),
            repo: repo.map(PathBuf::from),
            branch: repo.map(|_| "b".into()),
            name: None,
            prompt: None,
            background: true,
            account: String::new(),
            run: None,
        }
    }

    #[test]
    fn the_window_lets_a_caller_act_only_on_its_own_account() {
        use crate::accounts::{Account, Resolver, Rules};
        use std::collections::HashMap;
        let home = Path::new("/h");
        let rules = Rules::parse(
            r#"{"profiles":{"personal":"","work":"/h/.claude-work"},"byPath":{"/h/work":"work"}}"#,
        );
        let work = Account::from_config_dir(Some("/h/.claude-work"), home);
        let live = HashMap::from([("w".to_string(), work)]);
        let resolver = Resolver::fixed(home, rules, live, Path::new("/nonexistent"));
        let base = Path::new("/h/hangar-chats");
        let check = |account: Option<&str>, action: Action, folder: Option<&str>| {
            allowed(&resolver, &request(account, action), folder.map(Path::new), base)
        };
        let show = |id: &str| Action::Show { session: id.into() };
        let (mine, theirs) = (Some("/h/.claude-work"), Some("/h/.claude"));
        assert!(check(mine, show("w"), Some("/h/x")));
        assert!(!check(theirs, show("w"), Some("/h/x")));
        assert!(check(mine, link("w"), Some("/h/x")));
        assert!(!check(theirs, link("w"), Some("/h/x")), "no linking another account's session");
        assert!(check(None, show("w"), Some("/h/x")), "the user sees everything");
        assert!(!check(mine, show("gone"), None));
        assert!(check(mine, new_in(None, Some("/h/work/repo")), None));
        assert!(!check(theirs, new_in(None, Some("/h/work/repo")), None));
        assert!(check(mine, new_in(Some("/h/hangar-chats-work/x"), None), None));
        assert!(!check(theirs, new_in(Some("/h/hangar-chats-work/x"), None), None));
        assert!(!check(mine, new_in(Some("/h/hangar-chats/x"), None), None));
        assert!(check(theirs, new_in(Some("/h/hangar-chats/x"), None), None));
        assert!(check(mine, add_project("/h/work/repo"), None));
        assert!(!check(theirs, add_project("/h/work/repo"), None));
        assert!(check(None, add_project("/h/work/repo"), None));
        assert!(!add_project("/h/work/repo").changes_screen());
        let (session, repo) = ("w".to_string(), PathBuf::from("/h/work/repo"));
        for action in [
            Action::RemoveProject { repo: repo.clone() },
            Action::Icon { repo: repo.clone(), icon: "x".into(), image: None },
            Action::Filter {
                record: ViewRecord { project: Some(repo.clone()), ..Default::default() },
            },
            Action::SaveView { record: ViewRecord { project: Some(repo), ..Default::default() } },
            Action::Pause { session: session.clone(), paused: true },
            Action::Mark { session: session.clone(), unread: true },
            Action::Rename { session: session.clone(), name: "n".into() },
            Action::Close { session: session.clone() },
            Action::Update { session: session.clone() },
            Action::Pr { session: session.clone() },
            Action::Media { session: session.clone() },
            Action::Tasks { session: session.clone() },
            Action::Review { session: session.clone(), base: "session".into() },
            Action::Definition {
                session: session.clone(),
                path: "a.rs".into(),
                line: 0,
                column: 0,
            },
            Action::SetState { session: session.clone(), state: "done".into() },
            Action::Snooze { session: session.clone(), until_ms: 9 },
            Action::RemoveWorktree { session: session.clone(), force: false },
            Action::Wake { session: session.clone() },
            Action::Outside { session: session.clone(), program: "code".into() },
            Action::DeleteView {
                name: "v".into(),
                project: Some("/h/work/repo".into()),
                more_projects: Vec::new(),
            },
            Action::Open { session, what: Target::Chat },
        ] {
            assert!(check(mine, action.clone(), Some("/h/x")), "{action:?}");
            assert!(!check(theirs, action.clone(), Some("/h/x")), "{action:?}");
        }
        assert!(check(theirs, Action::Filter { record: ViewRecord::default() }, None));
        // A view of several projects is theirs only when every one of them is.
        let (work_repo, home_repo) = (PathBuf::from("/h/work/repo"), PathBuf::from("/h/own"));
        let several = |first: &PathBuf, other: &PathBuf| ViewRecord {
            project: Some(first.clone()),
            more_projects: vec![other.clone()],
            ..Default::default()
        };
        let no_first = ViewRecord { more_projects: vec![work_repo.clone()], ..Default::default() };
        for record in [several(&home_repo, &work_repo), several(&work_repo, &home_repo), no_first] {
            for action in [
                Action::Filter { record: record.clone() },
                Action::SaveView { record: record.clone() },
            ] {
                assert!(!check(theirs, action.clone(), None), "{action:?}");
                assert!(check(None, action, None), "the user chooses any project");
            }
        }
        // Deleting names every project of the view, so a mixed one is nobody's to delete.
        let delete = |first: Option<&PathBuf>, more: &[PathBuf]| Action::DeleteView {
            name: "mixta".into(),
            project: first.cloned(),
            more_projects: more.to_vec(),
        };
        let (work, home) = (std::slice::from_ref(&work_repo), std::slice::from_ref(&home_repo));
        assert!(!check(mine, delete(Some(&work_repo), home), None));
        assert!(!check(theirs, delete(Some(&work_repo), home), None));
        assert!(!check(theirs, delete(None, work), None), "nor one with no first project");
        assert!(check(mine, delete(Some(&work_repo), work), None));
        assert!(check(theirs, delete(None, &[]), None), "a view of every project is anyone's");
        assert!(check(None, delete(Some(&work_repo), home), None), "the user deletes any view");
        let both_work = several(&work_repo, &PathBuf::from("/h/work/other"));
        assert!(check(mine, Action::Filter { record: both_work.clone() }, None));
        assert!(!check(theirs, Action::SaveView { record: both_work }, None));
        // These answer only with what the caller may see, so they are let through.
        assert!(check(theirs, Action::Detail { sessions: vec!["w".into()] }, None));
        assert!(check(theirs, Action::Events { since_ms: 0, wait_ms: 0 }, None));
    }

    #[test]
    fn a_refused_request_reads_like_a_missing_one() {
        assert_eq!(Action::Show { session: "s".into() }.not_found(), NOT_FOUND_SESSION);
        assert_eq!(link("s").not_found(), NOT_FOUND_SESSION);
        assert_eq!(add_project("/r").not_found(), NOT_FOUND_FOLDER);
        assert_eq!(new_in(Some("/f"), None).not_found(), NOT_FOUND_FOLDER);
        assert_eq!(new_in(None, Some("/r")).not_found(), NOT_FOUND_PROJECT);
    }

    #[test]
    fn chat_names_become_folders_inside_the_chats_dir() {
        assert_eq!(
            chat_folder(Path::new("/h/hangar-chats"), "Limpiar disco"),
            Some(PathBuf::from("/h/hangar-chats/limpiar-disco"))
        );
        assert_eq!(chat_folder(Path::new("/h/hangar-chats"), "!!"), None);
    }

    const BOX: &str = "──────────\n> \n──────────\n  ? for shortcuts\n";
    const TRUST_NO: &str = "Accessing workspace:\n ❯ No, exit\n   Yes, I trust this folder\n";
    const TRUST_YES: &str = "Accessing workspace:\n   No, exit\n ❯ Yes, I trust this folder\n";

    #[test]
    fn another_agent_asking_to_trust_its_folder_is_never_ready() {
        use crate::agent::ScreenDialect;
        let dialogs = [
            "> You are running Codex in /work\n\n  Do you trust the contents of this directory?\n  1. Yes, allow Codex to work in this folder\n",
            "Do you trust this folder?\n  1. Trust folder\n  2. Don't trust\n",
        ];
        for dialog in dialogs {
            let mut launch = Launching::for_screen(0, true, ScreenDialect::Generic);
            for now in [100, 5_000, 60_000] {
                assert_eq!(launch.step(&seen(dialog, "", false), now), Step::Wait, "{dialog}");
            }
        }
    }

    #[test]
    fn another_agent_is_ready_once_its_screen_drew_and_stayed_still() {
        use crate::agent::ScreenDialect;
        let mut launch = Launching::for_screen(0, true, ScreenDialect::Generic);
        assert_eq!(launch.step(&seen("", "", false), 100), Step::Wait, "nothing drawn yet");
        assert_eq!(
            launch.step(
                &seen(
                    "Codex
> ", "> ", false
                ),
                1_000
            ),
            Step::Wait
        );
        assert_eq!(
            launch.step(
                &seen(
                    "Codex
> ", "> ", false
                ),
                3_000
            ),
            Step::Wait
        );
        // A redraw starts the wait again.
        assert_eq!(
            launch.step(
                &seen(
                    "Codex ready
> ",
                    "> ",
                    false
                ),
                3_500
            ),
            Step::Wait
        );
        assert_eq!(
            launch.step(
                &seen(
                    "Codex ready
> ",
                    "> ",
                    false
                ),
                6_000
            ),
            Step::Wait
        );
        assert_eq!(
            launch.step(
                &seen(
                    "Codex ready
> ",
                    "> ",
                    false
                ),
                6_500
            ),
            Step::Ready
        );
        // Claude Code's dialogs mean nothing to it: no key is ever pressed.
        let mut launch = Launching::for_screen(0, true, ScreenDialect::Generic);
        let trust = "Do you trust the files in this folder?
❯ 1. Yes, proceed
  2. No, exit";
        for at in [0, 1_000, 2_000] {
            assert!(!matches!(launch.step(&seen(trust, "", false), at), Step::Press(_)));
        }
        assert_eq!(launch.step(&seen("x", "", false), LAUNCH_GIVE_UP_MS + 1), Step::GiveUp);
        assert_eq!(Launching::new(0, true).screen, ScreenDialect::Claude, "Claude Code's rule");
    }

    fn seen<'a>(screen: &'a str, cursor_line: &'a str, reported: bool) -> Sighting<'a> {
        Sighting { screen, cursor_line, reported, exited: false }
    }

    #[test]
    fn the_prompt_waits_for_the_input_box_to_stay_up() {
        let mut launch = Launching::new(0, false);
        assert_eq!(launch.step(&seen(BOX, "> ", false), 1_000), Step::Wait);
        assert_eq!(launch.step(&seen(BOX, "> ", false), 2_000), Step::Wait);
        assert_eq!(launch.step(&seen(BOX, "> ", false), 2_500), Step::Ready);
    }

    #[test]
    fn nothing_is_typed_on_a_timer() {
        // The wrapper's question never goes away: no amount of waiting makes it ready, which is
        // what typed a whole prompt into `Account?` before.
        let mut launch = Launching::new(0, true);
        let question = "  Account? ";
        for now in (0..LAUNCH_GIVE_UP_MS).step_by(500) {
            let step = launch.step(&seen("banner\n  Account? \n", question, false), now);
            assert_eq!(step, Step::Wait, "at {now} ms");
        }
        let late =
            launch.step(&seen("banner\n  Account? \n", question, false), LAUNCH_GIVE_UP_MS + 1);
        assert_eq!(late, Step::GiveUp);
    }

    #[test]
    fn a_hook_report_is_not_enough_while_a_question_is_on_screen() {
        let mut launch = Launching::new(0, false);
        assert_eq!(launch.step(&seen("", "  Account? ", true), 0), Step::Wait);
        assert_eq!(launch.step(&seen(TRUST_NO, "", true), 5_000), Step::Wait);
        assert_eq!(launch.step(&seen("", "", true), 6_000), Step::Wait);
        assert_eq!(launch.step(&seen("", "", true), 7_500), Step::Ready);
    }

    #[test]
    fn the_ready_clock_restarts_when_the_box_goes_away() {
        let mut launch = Launching::new(0, false);
        assert_eq!(launch.step(&seen(BOX, "", false), 1_000), Step::Wait);
        assert_eq!(launch.step(&seen("redrawing", "", false), 2_000), Step::Wait);
        assert_eq!(launch.step(&seen(BOX, "", false), 2_600), Step::Wait);
        assert_eq!(launch.step(&seen(BOX, "", false), 4_100), Step::Ready);
    }

    #[test]
    fn the_trust_dialog_gets_down_then_enter_one_redraw_apart() {
        let mut launch = Launching::new(0, true);
        assert_eq!(launch.step(&seen(TRUST_NO, "", false), 1_000), Step::Press(KEY_DOWN));
        // The screen has not caught up yet: no second arrow, which would move past "Yes".
        assert_eq!(launch.step(&seen(TRUST_NO, "", false), 1_500), Step::Wait);
        assert_eq!(launch.step(&seen(TRUST_YES, "", false), 2_500), Step::Press(b"\r"));
        assert_eq!(launch.step(&seen(BOX, "", false), 3_000), Step::Wait);
        assert_eq!(launch.step(&seen(BOX, "", false), 4_500), Step::Ready);
    }

    #[test]
    fn the_dialog_that_trusts_a_repository_gets_keys_and_never_the_prompt() {
        let dialog = crate::context::tests::TRUST_REPOSITORY;
        let mut cleared = Launching::new(0, true);
        assert_eq!(cleared.step(&seen(dialog, "", true), 1_000), Step::Press(KEY_DOWN));
        let mut not_cleared = Launching::new(0, false);
        for now in [0, 2_000, 4_000, 60_000] {
            assert_eq!(not_cleared.step(&seen(dialog, "", true), now), Step::Wait, "at {now} ms");
        }
    }

    fn config() -> crate::config::Config {
        let text = r#"{"repos": ["/code/webapp"], "workspaces_dir": "/orca/workspaces",
            "chats_dir": "/h/hangar-chats", "command": "claude"}"#;
        serde_json::from_str(text).expect("the test config is valid")
    }

    #[test]
    fn a_folder_hangar_did_not_make_keeps_its_dialog_and_its_prompt() {
        let dialog = crate::context::tests::TRUST_REPOSITORY;
        let mut launch = Launching::in_folder(
            0,
            Path::new("/tmp/downloaded-repo"),
            &config(),
            crate::agent::ScreenDialect::Claude,
        );
        for now in (0..2 * LAUNCH_GIVE_UP_MS).step_by(5_000) {
            assert_eq!(launch.step(&seen(dialog, "", true), now), Step::Wait, "at {now} ms");
        }
        // The user answered it: the prompt still goes in, once the input box holds.
        let after = 2 * LAUNCH_GIVE_UP_MS;
        assert_eq!(launch.step(&seen(BOX, "", true), after), Step::Wait);
        assert_eq!(launch.step(&seen(BOX, "", true), after + READY_SETTLE_MS), Step::Ready);
    }

    /// A scratch layout as Hangar makes it: a repository, one worktree of it added with
    /// `git::add_worktree`, and a chats folder; removed on drop.
    struct Made {
        root: PathBuf,
        repo: PathBuf,
        workspaces: PathBuf,
        chats: PathBuf,
        worktree: PathBuf,
    }

    impl Made {
        fn new(test: &str) -> Made {
            let root =
                std::env::temp_dir().join(format!("hangar-made-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let (repo, workspaces, chats) =
                (root.join("webapp"), root.join("workspaces"), root.join("hangar-chats"));
            std::fs::create_dir_all(&repo).expect("the test repository folder");
            let git = |args: &[&str]| {
                let out = crate::platform::command("git").args(args).current_dir(&repo).output();
                assert!(out.is_ok_and(|o| o.status.success()), "git {args:?} failed");
            };
            git(&["init", "--quiet"]);
            git(&[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "start",
            ]);
            let worktree = crate::git::add_worktree(&repo, &workspaces, "wt-1202-1455")
                .expect("the worktree could not be added");
            Made { root, repo, workspaces, chats, worktree }
        }

        fn config(&self) -> crate::config::Config {
            let mut config = config();
            config.repos = vec![self.repo.clone()];
            config.workspaces_dir = self.workspaces.clone();
            config.chats_dir = self.chats.clone();
            config
        }

        fn made(&self, folder: &Path) -> bool {
            made_by_hangar(folder, std::slice::from_ref(&self.repo), &self.workspaces, &self.chats)
        }
    }

    impl Drop for Made {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_worktree_hangar_made_gets_past_its_dialog() {
        let made = Made::new("dialog");
        let dialog = crate::context::tests::TRUST_REPOSITORY;
        let mut launch = Launching::in_folder(
            0,
            &made.worktree,
            &made.config(),
            crate::agent::ScreenDialect::Claude,
        );
        assert_eq!(launch.step(&seen(dialog, "", true), 1_000), Step::Press(KEY_DOWN));
    }

    #[test]
    fn a_dialog_left_after_the_keys_waits_for_the_user_without_giving_up() {
        let dialog = crate::context::tests::TRUST_REPOSITORY;
        let mut launch = Launching::new(0, true);
        let mut now = 0;
        while now < 2 * LAUNCH_GIVE_UP_MS {
            assert_ne!(launch.step(&seen(dialog, "", false), now), Step::GiveUp, "at {now} ms");
            now += 2_000;
        }
        assert_eq!(launch.step(&seen(BOX, "", false), now), Step::Wait);
        assert_eq!(launch.step(&seen(BOX, "", false), now + READY_SETTLE_MS), Step::Ready);
    }

    #[test]
    fn a_session_that_ended_or_was_refused_drops_its_prompt() {
        let dialog = crate::context::tests::TRUST_REPOSITORY;
        let ended = Sighting { screen: dialog, cursor_line: "", reported: false, exited: true };
        assert_eq!(Launching::queued(0).step(&ended, 1_000), Step::GiveUp);

        let refused = "Claude Code didn't start because this folder isn't trusted. Run claude                        again and choose Yes, or run it in another folder.
$ 
";
        let mut launch = Launching::queued(0);
        assert_eq!(launch.step(&seen(dialog, "", false), 1_000), Step::Wait);
        assert_eq!(
            launch.step(&seen(refused, "$ ", false), 2_000),
            Step::Wait,
            "a redraw may follow"
        );
        let again = format!("{refused}{dialog}");
        assert_eq!(
            launch.step(&seen(&again, "", false), 3_000),
            Step::Wait,
            "the fallback asks again"
        );
        assert_eq!(launch.step(&seen(refused, "$ ", false), 4_000), Step::Wait);
        assert_eq!(
            launch.step(&seen(refused, "$ ", false), 4_000 + REFUSED_SETTLE_MS),
            Step::GiveUp
        );
    }

    #[test]
    fn a_box_drawn_under_the_dialog_never_gets_the_prompt() {
        let dialog = crate::context::tests::TRUST_REPOSITORY;
        let under = format!(
            "{dialog}──────────
> 
──────────
"
        );
        let mut launch = Launching::queued(0);
        for now in [0, 2_000, 4_000, 60_000] {
            assert_eq!(launch.step(&seen(&under, "", true), now), Step::Wait, "at {now} ms");
        }
    }

    #[test]
    fn text_queued_for_a_running_session_never_presses_a_key() {
        let dialog = crate::context::tests::TRUST_REPOSITORY;
        let mut queued = Launching::queued(0);
        for now in [0, 2_000, 4_000, 60_000] {
            assert_eq!(queued.step(&seen(dialog, "", true), now), Step::Wait, "at {now} ms");
        }
    }

    #[test]
    fn hangar_made_folders_are_its_registered_worktrees_and_chats_only() {
        let made = Made::new("folders");
        assert!(made.made(&made.worktree));
        let dotted = made.worktree.join("..").join("wt-1202-1455");
        assert!(made.made(&dotted), "the same worktree through ..");
        if cfg!(windows) {
            let upper = PathBuf::from(made.worktree.to_string_lossy().to_uppercase());
            assert!(made.made(&upper), "the same worktree in other letter case");
        }

        let holder = made.worktree.parent().expect("the worktree has a parent").to_path_buf();
        let plain = holder.join("not-a-worktree");
        std::fs::create_dir_all(&plain).expect("a plain folder");
        assert!(!made.made(&plain), "a folder git does not list as a worktree");
        let deeper = made.worktree.join("src");
        std::fs::create_dir_all(&deeper).expect("a folder inside the worktree");
        assert!(!made.made(&deeper), "only the worktree itself");
        assert!(!made.made(&holder), "the folder that holds the worktrees");
        assert!(!made.made(&made.repo), "the repository itself");

        let chat = made.chats.join("limpiar-disco");
        let other = made.root.join("hangar-chats-trabajo").join("limpiar-disco");
        let nested = chat.join("src");
        for folder in [&chat, &other, &nested] {
            std::fs::create_dir_all(folder).expect("a chat folder");
        }
        assert!(made.made(&chat));
        assert!(made.made(&other), "another account's chat");
        assert!(!made.made(&nested), "only the chat folder itself");
        assert!(!made.made(&made.chats));
        assert!(!made.made(&made.root.join("downloaded-repo")));
    }

    #[test]
    fn a_session_not_cleared_to_trust_leaves_the_dialog_alone() {
        let mut launch = Launching::new(0, false);
        for now in [0, 2_000, 4_000, 60_000] {
            assert_eq!(launch.step(&seen(TRUST_NO, "", true), now), Step::Wait);
        }
    }

    #[test]
    fn the_trust_dialog_gets_a_bounded_number_of_keys() {
        let mut launch = Launching::new(0, true);
        let pressed = (0..40)
            .filter(|i| launch.step(&seen(TRUST_NO, "", false), i * 2_000) != Step::Wait)
            .count();
        assert_eq!(pressed, TRUST_MAX_KEYS as usize);
    }
}
