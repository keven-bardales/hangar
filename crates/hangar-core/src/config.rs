use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// A saved session. In `config.json` it also carries `agent`, the same value as `run` under
/// the name agents other than Claude Code are known by; `run` stays, so an older daemon, the
/// GTK window and the phone read the record as before.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(from = "PaneRecordFile", into = "PaneRecordFile")]
pub struct PaneRecord {
    pub id: String,
    pub cwd: PathBuf,
    pub name: Option<String>,
    /// Pausing is the user's decision, so it outlives a restart while the agent's own state does not.
    pub paused: bool,
    /// Marked unread by hand. His own mark, so like pausing it outlives a restart; the
    /// notifications that also make a session unread do not.
    pub unread: bool,
    /// Claude Code's own session id, reported by a hook, so reopening Hangar resumes this exact
    /// conversation instead of whichever one was last in the folder.
    pub claude_session: Option<String>,
    /// Whether he was last reading this session as a conversation instead of as a terminal.
    /// His choice, like pausing, so it outlives a restart.
    pub chatting: bool,
    /// The pull requests, tickets and artifacts this session holds, so the search finds a
    /// sleeping session after a restart without reading its transcript again.
    pub links: LinkRecord,
    /// What it runs, when it is not the configured agent command: `shell` for an empty
    /// terminal, or the id of an agent of `agent::Registry` (`claude`, `codex`, `opencode`...); see
    /// `pane::start_command`. Written by the daemon.
    pub run: Option<String>,
}

/// [`PaneRecord`] as `config.json` and the daemon's messages hold it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct PaneRecordFile {
    id: String,
    cwd: PathBuf,
    name: Option<String>,
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    unread: bool,
    #[serde(default)]
    claude_session: Option<String>,
    #[serde(default)]
    chatting: bool,
    #[serde(default, skip_serializing_if = "LinkRecord::is_empty")]
    links: LinkRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<String>,
    /// The agent it runs, the same as `run`. A record that has only this one, written by a
    /// later program, still runs that agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
}

impl From<PaneRecordFile> for PaneRecord {
    fn from(f: PaneRecordFile) -> PaneRecord {
        PaneRecord {
            id: f.id,
            cwd: f.cwd,
            name: f.name,
            paused: f.paused,
            unread: f.unread,
            claude_session: f.claude_session,
            chatting: f.chatting,
            links: f.links,
            run: f.run.or(f.agent),
        }
    }
}

impl From<PaneRecord> for PaneRecordFile {
    fn from(r: PaneRecord) -> PaneRecordFile {
        PaneRecordFile {
            agent: r.run.clone(),
            id: r.id,
            cwd: r.cwd,
            name: r.name,
            paused: r.paused,
            unread: r.unread,
            claude_session: r.claude_session,
            chatting: r.chatting,
            links: r.links,
            run: r.run,
        }
    }
}

impl PaneRecord {
    /// The agent this session runs, by its `agent::Registry` id: `None` for the configured
    /// command's Claude Code, `shell` for an empty terminal.
    pub fn agent(&self) -> Option<&str> {
        self.run.as_deref()
    }
}

/// A session's links, and how far its transcript has been read for them.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LinkRecord {
    /// Attached by an agent with `hangar link`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached: Vec<String>,
    /// Collected from the Claude transcript.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub found: Vec<String>,
    /// Bytes of the transcript already read, so the next scan starts there.
    #[serde(default)]
    pub read: u64,
    /// The Claude session id `read` counts in; another conversation is read from the start.
    #[serde(default)]
    pub session: Option<String>,
}

impl LinkRecord {
    pub fn is_empty(&self) -> bool {
        *self == LinkRecord::default()
    }
}

/// A filter and sort combination. With a name it is one of the user's saved views; the unnamed one
/// is whatever the sidebar is showing right now, kept so a restart does not reset it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ViewRecord {
    #[serde(default)]
    pub name: String,
    /// The project the view shows, or the first of them when it shows several: a Hangar that
    /// reads only this field then shows part of the view, never a project it left out.
    #[serde(default)]
    pub project: Option<PathBuf>,
    /// A `State` slug, from when the filter took one state. Read when `states` is empty so a
    /// config written by an older version keeps its filter; never written again.
    #[serde(default)]
    pub state: Option<String>,
    /// The `State` slugs the view filters by. Empty means every state.
    #[serde(default)]
    pub states: Vec<String>,
    /// Whether the view also keeps whatever has something unread, whichever state it is in.
    #[serde(default)]
    pub unread: bool,
    /// A `Sort` slug; an empty or unknown one falls back to the default sort.
    #[serde(default)]
    pub sort: String,
    /// A `Grouping` slug; an empty or unknown one means no grouping.
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub hide_default_branch: bool,
    #[serde(default)]
    pub hide_detached: bool,
    /// Attention mode: only the sessions waiting for the user, in the order he should reach them.
    #[serde(default)]
    pub only_waiting: bool,
    /// A pull request state slug ("open", "draft", "merged", "closed") or "none" for sessions
    /// with no pull request; empty means any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pr: String,
    /// Projects left out of the list: "everything but these".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide_projects: Vec<PathBuf>,
    /// The projects the view shows besides `project`, when it shows several.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_projects: Vec<PathBuf>,
}

impl ViewRecord {
    /// Every project the view shows, each once; none means every project.
    pub fn chosen_projects(&self) -> Vec<PathBuf> {
        let mut chosen: Vec<PathBuf> = Vec::new();
        for project in self.project.iter().chain(&self.more_projects) {
            if !chosen.contains(project) {
                chosen.push(project.clone());
            }
        }
        chosen
    }

    /// Whether this is the saved view `name` that shows exactly `projects`. The same name
    /// over other projects is another view, so a caller that may name only some of a view's
    /// projects cannot reach it.
    pub fn is_view(&self, name: &str, projects: &[PathBuf]) -> bool {
        self.name == name && self.chosen_projects() == projects
    }

    /// Makes the view show these projects: the first in `project`, the others beside it.
    pub fn choose_projects(&mut self, chosen: &[PathBuf]) {
        self.project = chosen.first().cloned();
        self.more_projects = chosen.iter().skip(1).cloned().collect();
    }
}

/// A session put off by hand from the queue of waiting sessions: it leaves the queue and the
/// attention row until `until_ms` or until its state is no longer `state`, whichever is first.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnoozeRecord {
    /// Milliseconds since the epoch.
    pub until_ms: u64,
    /// The `State` slug it had when it was put off.
    #[serde(default)]
    pub state: String,
}

/// "No molestar": while it is set, notices wait and only the event log keeps them.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuietRecord {
    /// When it ends, in milliseconds since the epoch; `None` lasts until it is turned off.
    #[serde(default)]
    pub until_ms: Option<u64>,
}

impl QuietRecord {
    pub fn active(&self, now_ms: u64) -> bool {
        self.until_ms.is_none_or(|until| now_ms < until)
    }
}

/// The phone client's server: whether it runs, where it listens and the token it requires.
///
/// The token is written here on first start and nowhere else; `hangar phone` prints the link
/// that carries it. An empty one means the server has not run yet.
///
/// Off unless turned on: a config saved before this default changed already says `"enabled":
/// true`, because every save writes the field, so a phone set up then keeps working.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhoneRecord {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_phone_port")]
    pub port: u16,
    #[serde(default)]
    pub token: String,
    /// The phones paired with a code, each with a token of its own, kept only as its SHA-256.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<DeviceRecord>,
    /// Origins allowed to call the API from another page, such as `expo start --web` on
    /// `http://localhost:8081`. Empty, which is the default, sends no CORS header at all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dev_origins: Vec<String>,
    /// The key that signs the notices sent to a closed app; made on the first start.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub push_key: String,
    /// The phones that asked for those notices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub push: Vec<PushRecord>,
    /// The session of "Mi computadora", the agent of the home folder the phone opens first.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub computer: String,
}

impl PhoneRecord {
    /// Takes a device out, with its notices. Whether it was there.
    pub fn forget(&mut self, device: &str) -> bool {
        let before = self.devices.len();
        self.devices.retain(|d| d.id != device);
        self.push.retain(|p| p.device != device);
        self.devices.len() != before
    }
}

/// Where a phone's notices go when its app is closed, as its browser handed it over.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PushRecord {
    /// Its address at the push service of Apple, Google, Mozilla or Microsoft.
    pub endpoint: String,
    /// The phone's public key and secret, both base64url, which only it can decrypt with.
    pub p256dh: String,
    pub auth: String,
    /// The paired device it belongs to; empty when it came with the owner's token.
    #[serde(default)]
    pub device: String,
    /// The address the phone opens the app with, which a tapped notice goes back to.
    pub origin: String,
    /// Also when an agent finishes, and not only when it needs him.
    #[serde(default)]
    pub all: bool,
}

impl Default for PhoneRecord {
    fn default() -> PhoneRecord {
        PhoneRecord {
            enabled: false,
            port: default_phone_port(),
            token: String::new(),
            devices: Vec::new(),
            dev_origins: Vec::new(),
            push_key: String::new(),
            push: Vec::new(),
            computer: String::new(),
        }
    }
}

/// One paired phone. The token itself is never written down: a stolen config gives no way in.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceRecord {
    pub id: String,
    pub name: String,
    /// The SHA-256 of the device's token, as lowercase hex.
    pub token_sha256: String,
    /// When it was paired, in milliseconds since the epoch.
    #[serde(default)]
    pub created: u64,
    /// When it last called the API, in milliseconds since the epoch, kept to the minute.
    #[serde(default)]
    pub last_seen: u64,
    /// The key it proves who holds it with, when it asks for Face ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<LockRecord>,
}

/// The public half of a phone's Face ID key; see [`crate::unlock`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockRecord {
    /// The credential's id, in base64url as the browser names it.
    pub credential: String,
    /// The key, an uncompressed P-256 point in base64url.
    pub key: String,
    /// The address the app was open at, the only one the key works for.
    pub origin: String,
}

fn default_phone_port() -> u16 {
    crate::phone::DEFAULT_PORT
}

/// The local speech to text engine, for the microphone in the conversation.
///
/// Empty paths mean the ones under the data folder, which is where `docs/voice.md` installs
/// them. The microphone only appears when both the binary and the model are really there, so
/// a Hangar without them behaves exactly as before.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VoiceRecord {
    #[serde(default)]
    pub binary: Option<PathBuf>,
    #[serde(default)]
    pub model: Option<PathBuf>,
    /// What it listens for, as whisper names it. Empty lets it guess.
    #[serde(default)]
    pub language: Option<String>,
}

impl VoiceRecord {
    /// Where the engine is, whether he named it or not.
    pub fn binary(&self) -> PathBuf {
        self.binary.clone().unwrap_or_else(|| voice_dir().join(WHISPER))
    }

    pub fn model(&self) -> PathBuf {
        self.model.clone().unwrap_or_else(|| voice_dir().join("whisper.cpp/models/ggml-small.bin"))
    }

    pub fn language(&self) -> String {
        self.language.clone().unwrap_or_else(|| "es".into())
    }

    /// Whether dictation can actually run: both pieces on disk, and something to record with.
    pub fn ready(&self) -> bool {
        self.binary().is_file() && self.model().is_file()
    }
}

#[cfg(not(windows))]
const WHISPER: &str = "whisper.cpp/build/bin/whisper-cli";
#[cfg(windows)]
const WHISPER: &str = "whisper.cpp/build/bin/whisper-cli.exe";

/// A folder under the home. Linux may move it with XDG. Windows has folders of its own for this,
/// but the hooks and `claude-sync` look in the same place on every machine, so Hangar does too.
fn under_home(system: Option<PathBuf>, rest: &str) -> PathBuf {
    match crate::platform::Os::CURRENT {
        crate::platform::Os::Unix => system.unwrap_or_else(|| home().join(rest)),
        crate::platform::Os::Windows => home().join(rest),
    }
}

/// Where the engine is installed when the config does not say otherwise.
pub fn voice_dir() -> PathBuf {
    under_home(dirs::data_dir(), ".local/share").join("hangar/voz")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub repos: Vec<PathBuf>,
    /// New worktrees go to `<workspaces_dir>/<repo>/<name>`, the same layout Orca uses,
    /// so both apps see the same worktrees.
    pub workspaces_dir: PathBuf,
    pub command: String,
    /// Pango font description, e.g. "JetBrains Mono 11".
    #[serde(default = "default_font")]
    pub font: String,
    /// Kept so a config written by an older version still loads; the sidebar no longer has a
    /// tree to expand.
    #[serde(default)]
    pub expanded: BTreeSet<PathBuf>,
    /// The icon shown for each project, an emoji or a couple of letters, keyed by repo path.
    #[serde(default)]
    pub icons: BTreeMap<PathBuf, String>,
    /// A picture the user chose as a project's logo, keyed by repo path: a square PNG under
    /// `<config>/logos/` written by `logo::install`. It wins over everything else.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub logos: BTreeMap<PathBuf, PathBuf>,
    /// A ticket prefix mapped to the URL of its tracker, with `{key}` standing for the key,
    /// for example `ABC` to `https://tracker.example.com/browse/{key}`. Empty by default and
    /// filled in by hand: a prefix with no entry gets no link, because guessing a tracker's
    /// URL gets it wrong, and the real hosts are nobody's business but the owner's.
    #[serde(default)]
    pub ticket_links: BTreeMap<String, String>,
    /// Coding agents added to the built-in ones, or changes to one of them by its `id`; see
    /// `docs/agents.md`.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "tolerant_agents")]
    pub agents: Vec<crate::agent::ProfilePatch>,
    /// The user's saved views, in the order he put them in.
    #[serde(default)]
    pub views: Vec<ViewRecord>,
    /// Sessions pinned to the top of the list, by session id.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pinned: BTreeSet<String>,
    /// What the sidebar is filtered and sorted by right now.
    #[serde(default)]
    pub filters: ViewRecord,
    #[serde(default)]
    pub panes: Vec<PaneRecord>,
    #[serde(default)]
    pub phone: PhoneRecord,
    /// The local speech to text engine, if there is one.
    #[serde(default)]
    pub voice: VoiceRecord,
    /// Spoken replies: the switches, the voice and the summarizer; see `docs/voice.md`.
    #[serde(default, skip_serializing_if = "crate::speech::SpeechRecord::is_default")]
    pub speech: crate::speech::SpeechRecord,
    /// Where free chats live, one folder per chat. Never a repository, so no git flow sees them.
    #[serde(default = "default_chats_dir")]
    pub chats_dir: PathBuf,
    /// Sessions put off by hand, by session id. Written only by the daemon.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub snoozes: BTreeMap<String, SnoozeRecord>,
    /// "No molestar", when it is on. Written only by the daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet: Option<QuietRecord>,
    /// Chat mode's own settings, `"chat": {"density": "compacta"}`.
    #[serde(default, skip_serializing_if = "ChatRecord::is_default")]
    pub chat: ChatRecord,
    /// "Ver el navegador de los agentes": sessions started from now on make the browser their
    /// Playwright MCP server launches open a local DevTools port, which the browser view
    /// watches and any other program on this machine could drive. Off unless chosen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub browser_view: bool,
    /// The terminal's own settings, `"terminal": {"allow_clipboard_write": true}`.
    #[serde(default, skip_serializing_if = "TerminalRecord::is_default")]
    pub terminal: TerminalRecord,
    /// The window's colours: `"dark"` (the default, also when empty) or `"light"`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub theme: String,
    /// The agent a new session runs when none is named: an `id` of [`Config::registry`].
    /// Unset, or `claude`, it is Claude Code started by `command`, as it always was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<String>,
    /// Top-level keys this version does not know, written back as they were so a config
    /// shared with a newer Hangar or edited by hand loses nothing on a save.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// How the terminal treats what programs ask of it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TerminalRecord {
    /// Programs may set the clipboard with OSC 52, as `tmux` and `nvim` do over SSH. Off by
    /// default; read when Hangar starts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_clipboard_write: bool,
}

impl TerminalRecord {
    fn is_default(&self) -> bool {
        *self == TerminalRecord::default()
    }
}

/// How chat mode is drawn.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatRecord {
    /// `"cómoda"` (the default) or `"compacta"`: less padding, one line per tool row and
    /// notification, previews closed, the footer and the strip on one row.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub density: String,
    /// The rails beside the reading column (his messages, and what the conversation changed),
    /// hidden from the chat header: `"chat": {"hide_rails": true}`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_rails: bool,
    /// A Claude Code session opens in its terminal instead of its conversation:
    /// `"chat": {"terminal_first": true}`. Off, the conversation is where a session opens.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal_first: bool,
    /// Where a session opens: `"chat"` (the default) or `"terminal"`. Set, it wins over
    /// `terminal_first`, which older configs still carry.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub default_view: String,
}

impl ChatRecord {
    fn is_default(&self) -> bool {
        *self == ChatRecord::default()
    }

    /// Whether a session whose conversation can be read opens as that conversation.
    pub fn opens_in_chat(&self) -> bool {
        match self.default_view.trim().to_ascii_lowercase().as_str() {
            "terminal" => false,
            "chat" => true,
            _ => !self.terminal_first,
        }
    }

    pub fn compact(&self) -> bool {
        matches!(self.density.trim(), "compacta" | "compact")
    }
}

/// The icon for a project, the user's if he set one and the first letter of its name otherwise.
pub fn project_icon(icons: &BTreeMap<PathBuf, String>, repo: &Path, name: &str) -> String {
    if let Some(icon) = icons.get(repo).map(|i| i.trim()).filter(|i| !i.is_empty()) {
        return icon.to_string();
    }
    name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "·".into())
}

/// What a project is drawn with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectMark {
    Picture(PathBuf),
    Text(String),
}

/// What draws a project, best first: the logo the user chose, the emoji or letters he typed, the
/// picture found on its own (`discovered`: a committed logo or the owner's avatar), and last
/// the first letter of its name. A choice made by hand always beats a found one.
pub fn project_mark(
    config: &Config,
    repo: &Path,
    name: &str,
    discovered: Option<&Path>,
) -> ProjectMark {
    if let Some(logo) = config.logos.get(repo).filter(|logo| logo.is_file()) {
        return ProjectMark::Picture(logo.clone());
    }
    if let Some(icon) = config.icons.get(repo).map(|i| i.trim()).filter(|i| !i.is_empty()) {
        return ProjectMark::Text(icon.to_string());
    }
    match discovered {
        Some(found) => ProjectMark::Picture(found.to_path_buf()),
        None => ProjectMark::Text(project_icon(&config.icons, repo, name)),
    }
}

/// `"agents"` entry by entry: one Hangar cannot read is skipped with a warning, so a typo in one
/// agent never costs the rest of the config, which would otherwise fall back to the seed.
fn tolerant_agents<'de, D>(deserializer: D) -> Result<Vec<crate::agent::ProfilePatch>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let entries = match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Array(entries) => entries,
        _ => {
            eprintln!("hangar: config.json \"agents\" is not a list; ignored");
            return Ok(Vec::new());
        }
    };
    let mut agents = Vec::new();
    for (at, entry) in entries.into_iter().enumerate() {
        match serde_json::from_value::<crate::agent::ProfilePatch>(entry) {
            Ok(agent) if !agent.id.trim().is_empty() => agents.push(agent),
            Ok(_) => eprintln!("hangar: config.json agent {at} has no \"id\"; ignored"),
            Err(e) => eprintln!("hangar: config.json agent {at} is not valid ({e}); ignored"),
        }
    }
    Ok(agents)
}

impl Config {
    /// Every agent a session may run: the built-in ones with this config's `agents`.
    pub fn registry(&self) -> crate::agent::Registry {
        crate::agent::Registry::with(&self.agents)
    }

    pub fn path() -> PathBuf {
        config_dir().join("config.json")
    }

    /// The config in `config.json`, or defaults when there is none or it cannot be used. Only
    /// the process that owns the file ([`own_config_file`]) writes a first one, and sets aside
    /// one it cannot read; any other process leaves the file alone and never saves over it.
    pub fn load_or_seed() -> Config {
        let owner = OWNS_FILE.load(Ordering::Acquire);
        let path = Self::path();
        let (config, loaded) = load_at(&path, owner);
        let problem = match &loaded {
            Loaded::Read | Loaded::Missing => None,
            Loaded::SetAside(aside) => Some(format!(
                "{} no se pudo leer y Hangar arrancó con la config de fábrica. El archivo \
                 quedó en {}: arreglalo y volvé a ponerle config.json",
                path.display(),
                aside.display()
            )),
            Loaded::Unusable => Some(format!(
                "{} no se pudo leer y Hangar arrancó con la config de fábrica, sin tocar el \
                 archivo",
                path.display()
            )),
        };
        *lock_problem() = problem;
        match loaded {
            Loaded::Read | Loaded::SetAside(_) => {}
            Loaded::Missing if owner => config.save(),
            Loaded::Missing => {}
            Loaded::Unusable => SAVES_BLOCKED.store(true, Ordering::Release),
        }
        config
    }

    fn seed() -> Config {
        let home = home();
        Config {
            repos: seed_repos(&[home.join("orca"), home.join("code")]),
            workspaces_dir: home.join("orca").join("workspaces"),
            command: "claude".into(),
            font: default_font(),
            expanded: BTreeSet::new(),
            icons: BTreeMap::new(),
            logos: BTreeMap::new(),
            ticket_links: BTreeMap::new(),
            agents: Vec::new(),
            voice: VoiceRecord::default(),
            speech: crate::speech::SpeechRecord::default(),
            views: Vec::new(),
            pinned: BTreeSet::new(),
            filters: ViewRecord::default(),
            panes: Vec::new(),
            phone: PhoneRecord::default(),
            chats_dir: default_chats_dir(),
            snoozes: BTreeMap::new(),
            quiet: None,
            chat: ChatRecord::default(),
            browser_view: false,
            terminal: TerminalRecord::default(),
            theme: String::new(),
            default_agent: None,
            extra: serde_json::Map::new(),
        }
    }

    /// The defaults a config starts with, for `hangar config unset` and "Restablecer".
    pub fn defaults() -> Config {
        Config::seed()
    }

    /// The agent a new session runs when none is named, as `run` names it: `None` for
    /// Claude Code started by `command`. An id the registry does not have counts as unset.
    pub fn default_run(&self) -> Option<String> {
        let id = self.default_agent.as_deref().map(str::trim).filter(|id| !id.is_empty())?;
        match id {
            "claude" => None,
            id if self.registry().check_run(id).is_ok() => Some(id.to_string()),
            _ => None,
        }
    }

    /// What `hangar icon` and the window's icon prompt leave for `repo`: the logo when one was
    /// installed, else the emoji or letters, which also drop the logo so the last choice is the
    /// one shown; an empty icon and no logo clears both. Answers the logo file the project no
    /// longer uses, for the caller to delete.
    pub fn apply_icon(
        &mut self,
        repo: &Path,
        icon: &str,
        logo: Option<PathBuf>,
    ) -> Option<PathBuf> {
        let icon = icon.trim();
        match logo {
            Some(logo) => {
                self.logos.insert(repo.to_path_buf(), logo.clone()).filter(|o| o != &logo)
            }
            None => {
                match icon.is_empty() {
                    true => self.icons.remove(repo),
                    false => self.icons.insert(repo.to_path_buf(), icon.to_string()),
                };
                self.logos.remove(repo)
            }
        }
    }

    /// Adds a repository to the list, or says why it cannot.
    pub fn add_repo(&mut self, path: &Path) -> Result<(), String> {
        if !path.join(".git").exists() {
            return Err(format!(
                "{} no es un repositorio git.\nElegí la carpeta que tiene el .git adentro.",
                path.display()
            ));
        }
        if self.repos.iter().any(|r| r == path) {
            return Err(format!("{} ya está en la lista.", crate::git::repo_name(path)));
        }
        self.repos.push(path.to_path_buf());
        self.repos.sort();
        Ok(())
    }

    pub fn save(&self) {
        if let Some(saver) = SAVER.get() {
            return saver(self);
        }
        if SAVES_BLOCKED.load(Ordering::Acquire) {
            eprintln!("hangar: config.json was not saved: it could not be read when this started");
            return;
        }
        if SAVES_HELD.load(Ordering::Acquire) {
            // The user's half-finished edit is on disk; it is not written over.
            return;
        }
        let path = Self::path();
        if PANES_KEPT.load(Ordering::Acquire) {
            return self.save_to(&path, true);
        }
        self.save_to(&path, false);
    }

    /// Writes the config to `path`. With `keep_panes` the sessions already in the file are
    /// written back instead of this copy's, because another process owns them.
    fn save_to(&self, path: &Path, keep_panes: bool) {
        let kept;
        let config = match keep_panes {
            true => {
                let mut copy = self.clone();
                copy.panes = fs::read_to_string(path)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Config>(&text).ok())
                    .map(|on_disk| on_disk.panes)
                    .unwrap_or_default();
                kept = copy;
                &kept
            }
            false => self,
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(config)
            && write_atomic(path, text.as_bytes()).is_ok()
        {
            let mut written = lock_written();
            if written.len() == WRITES_REMEMBERED {
                written.pop_front();
            }
            written.push_back(text.into_bytes());
        }
    }
}

/// Why this process runs on a config other than the one in `config.json`, when it does:
/// the file could not be read when it started. For the window's notice.
pub fn load_problem() -> Option<String> {
    lock_problem().clone()
}

fn lock_problem() -> std::sync::MutexGuard<'static, Option<String>> {
    static PROBLEM: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    PROBLEM.lock().unwrap_or_else(|e| e.into_inner())
}

/// How many of its own latest writes a process remembers: a watcher that reads the file
/// between two quick saves still knows the first as its own.
const WRITES_REMEMBERED: usize = 8;

fn lock_written() -> std::sync::MutexGuard<'static, std::collections::VecDeque<Vec<u8>>> {
    static WRITTEN: std::sync::Mutex<std::collections::VecDeque<Vec<u8>>> =
        std::sync::Mutex::new(std::collections::VecDeque::new());
    WRITTEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether `bytes` are one of this process's latest writes of `config.json`, so a watcher
/// tells its own saves from an edit made by hand or by another program.
pub fn written_by_this_process(bytes: &[u8]) -> bool {
    lock_written().iter().any(|written| written == bytes)
}

/// Set while `config.json` holds an edit that does not read: saves wait instead of writing
/// over the user's text, and the config in memory stays the last good one.
static SAVES_HELD: AtomicBool = AtomicBool::new(false);

/// Holds every later `save` (`true`) or lets them write again (`false`); see [`SAVES_HELD`].
pub fn hold_saves(held: bool) {
    SAVES_HELD.store(held, Ordering::Release);
}

/// Writes a file whole, flushes it to disk and then renames it into place, so neither a reader
/// nor a power cut ever leaves half of it.
///
/// On Unix the file is readable by its owner only: `config.json` holds the phone's token.
/// Windows keeps the folder's permissions, which are already the user's own.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    // A temporary file left by an older version keeps its mode through `open`.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    std::io::Write::write_all(&mut file, bytes)?;
    // On disk before the rename, or a power cut can leave the new name pointing at nothing.
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)?;
    // The rename itself is durable once its folder is; Windows has no handle for that.
    #[cfg(unix)]
    if let Some(parent) = path.parent()
        && let Ok(dir) = fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// Creates this process's config and state folders private to the user (`0700` on Unix) and
/// tightens them when an older version left them open to others. Only these two folders: what
/// is inside keeps its own mode, and no other folder is touched.
pub fn make_roots_private() {
    let roots = resolved_roots();
    for dir in [&roots.config, &roots.state] {
        if let Err(e) = make_private(dir) {
            eprintln!("hangar: could not make {} private: {e}", dir.display());
        }
    }
}

fn make_private(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    fs::create_dir_all(dir)
}

/// Set by the process that owns `config.json`, the daemon; see [`own_config_file`].
static OWNS_FILE: AtomicBool = AtomicBool::new(false);

/// Set when this process could not use the config file it found, so its defaults never
/// replace what is on disk.
static SAVES_BLOCKED: AtomicBool = AtomicBool::new(false);

/// Makes this process the owner of `config.json`: it writes a first config when there is none
/// and moves an unreadable one aside. Only `hangard` calls it, before loading.
pub fn own_config_file() {
    OWNS_FILE.store(true, Ordering::Release);
}

/// What loading the config file found.
#[derive(Debug, PartialEq)]
enum Loaded {
    Read,
    /// No file: the defaults are a first config.
    Missing,
    /// The file could not be parsed and was renamed to this path, bytes untouched.
    SetAside(PathBuf),
    /// The file could not be read or parsed and stays where it is.
    Unusable,
}

/// Reads of `config.json` before giving up on it: an editor, antivirus or backup tool on
/// Windows can hold the file for a moment, and giving up means running on defaults.
const READ_ATTEMPTS: u32 = 3;

/// Calls `read` until it succeeds, says the file does not exist, or has failed
/// [`READ_ATTEMPTS`] times, waiting a little longer after each failure.
fn read_retrying(mut read: impl FnMut() -> std::io::Result<Vec<u8>>) -> std::io::Result<Vec<u8>> {
    let mut attempt = 1;
    loop {
        match read() {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound && attempt < READ_ATTEMPTS => {
                std::thread::sleep(std::time::Duration::from_millis(50 * u64::from(attempt)));
                attempt += 1;
            }
            done => return done,
        }
    }
}

fn load_at(path: &Path, owner: bool) -> (Config, Loaded) {
    let bytes = match read_retrying(|| fs::read(path)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (Config::seed(), Loaded::Missing);
        }
        Err(e) => {
            eprintln!(
                "hangar: could not read {}: {e}; using defaults and leaving the file as it is",
                path.display()
            );
            return (Config::seed(), Loaded::Unusable);
        }
    };
    let error = match serde_json::from_slice::<Config>(&bytes) {
        Ok(config) => return (config, Loaded::Read),
        Err(e) => e,
    };
    if !owner {
        eprintln!(
            "hangar: {} is not valid ({error}); using defaults and leaving the file as it is",
            path.display()
        );
        return (Config::seed(), Loaded::Unusable);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".broken-{stamp}"));
    let aside = path.with_file_name(name);
    match fs::rename(path, &aside) {
        Ok(()) => {
            eprintln!(
                "hangar: {} is not valid ({error}); it was moved to {} and Hangar starts with \
                 defaults. Fix it and move it back to keep your projects and sessions",
                path.display(),
                aside.display()
            );
            (Config::seed(), Loaded::SetAside(aside))
        }
        Err(e) => {
            eprintln!(
                "hangar: {} is not valid ({error}) and could not be moved aside ({e}); using \
                 defaults and leaving the file as it is",
                path.display()
            );
            (Config::seed(), Loaded::Unusable)
        }
    }
}

static PANES_KEPT: AtomicBool = AtomicBool::new(false);

/// Where a save goes instead of the file, in a process that does not own `config.json`.
pub type Saver = Box<dyn Fn(&Config) + Send + Sync>;

static SAVER: OnceLock<Saver> = OnceLock::new();

/// Makes every later `save` hand the config to `saver` instead of writing the file, for a
/// window whose config belongs to `hangard`: the daemon is then the only writer of
/// `config.json`, and merges what the window changed into its own copy. Set once.
pub fn send_saves_to(saver: Saver) -> Result<(), String> {
    SAVER.set(saver).map_err(|_| "saves already go elsewhere".to_string())
}

/// The fields of `config.json` that only the daemon writes, whatever a window sends. `phone`
/// is among them because the daemon runs the phone server and owns its token.
const DAEMON_FIELDS: &[&str] = &["panes", "snoozes", "quiet", "phone"];

/// Folds a window's save into the daemon's config: every top-level field the window changed
/// between `base`, the config its copy came from, and `theirs`, the copy it saves, replaces
/// the daemon's; every other field keeps the daemon's value, so a stale copy never undoes
/// what another window or the daemon saved since. `panes` always stays the daemon's.
pub fn merge_settings(
    ours: &serde_json::Value,
    base: &serde_json::Value,
    theirs: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let (Some(ours_fields), Some(base), Some(theirs)) =
        (ours.as_object(), base.as_object(), theirs.as_object())
    else {
        return Err("a config is a JSON object".into());
    };
    let mut merged = ours_fields.clone();
    for key in base.keys().chain(theirs.keys()) {
        if DAEMON_FIELDS.contains(&key.as_str()) || base.get(key) == theirs.get(key) {
            continue;
        }
        match theirs.get(key) {
            Some(value) => merged.insert(key.clone(), value.clone()),
            None => merged.remove(key),
        };
    }
    Ok(serde_json::Value::Object(merged))
}

/// Makes every later `save` keep the sessions already written in `config.json`, for a window
/// whose sessions belong to `hangard`: the window still saves its own settings, and the
/// daemon stays the only writer of `panes`.
pub fn keep_saved_panes() {
    PANES_KEPT.store(true, Ordering::Release);
}

fn default_chats_dir() -> PathBuf {
    home().join("hangar-chats")
}

fn default_font() -> String {
    "JetBrains Mono 11".into()
}

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

pub fn config_dir() -> PathBuf {
    resolved_roots().config.clone()
}

/// Names a profile folder in a program's environment, so the `hangar` command run inside a
/// session of `hangard --profile <dir>` reports to that profile and not to the real roots.
/// The window honors it only beside [`BACKEND_ENV`] set to `daemon`; see
/// [`ignore_profile_env`].
pub const PROFILE_ENV: &str = "HANGAR_PROFILE";

/// Picks where a window's sessions run: `daemon` makes it a client of `hangard`. A profile's
/// daemon sets it, with [`PROFILE_ENV`], in every session it starts.
pub const BACKEND_ENV: &str = "HANGAR_BACKEND";

/// Where Hangar keeps its config and its state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roots {
    pub config: PathBuf,
    pub state: PathBuf,
}

/// The roots for a profile folder, `<dir>/config` and `<dir>/state`, or the real ones.
pub fn roots(profile: Option<&Path>) -> Roots {
    match profile {
        Some(dir) => Roots { config: dir.join("config"), state: dir.join("state") },
        None => Roots {
            config: under_home(dirs::config_dir(), ".config").join("hangar"),
            state: under_home(dirs::state_dir(), ".local/state").join("hangar"),
        },
    }
}

static PROFILE: OnceLock<PathBuf> = OnceLock::new();
static ROOTS: OnceLock<Roots> = OnceLock::new();

/// Makes this process use a profile's roots instead of the real ones. Only the daemon calls
/// it, once, before anything reads a path; after that the roots are fixed and it fails.
pub fn use_profile(dir: &Path) -> Result<(), String> {
    if ROOTS.get().is_some() {
        return Err("the roots were already in use".into());
    }
    PROFILE.set(dir.to_path_buf()).map_err(|_| "a profile was already chosen".to_string())
}

static PROFILE_ENV_IGNORED: AtomicBool = AtomicBool::new(false);

/// Makes this process ignore `HANGAR_PROFILE`, for a window that runs its own sessions: such
/// a window started from a shell that happens to carry the variable must keep the real
/// roots, not quietly open a trial profile's config. Only before anything read a path.
pub fn ignore_profile_env() -> Result<(), String> {
    if ROOTS.get().is_some() {
        return Err("the roots were already in use".into());
    }
    PROFILE_ENV_IGNORED.store(true, Ordering::Release);
    Ok(())
}

/// The profile a process runs on, from what `use_profile` set and the value of
/// `HANGAR_PROFILE`, which counts only when `honor_env`.
pub fn profile_from(
    chosen: Option<PathBuf>,
    env: Option<std::ffi::OsString>,
    honor_env: bool,
) -> Option<PathBuf> {
    chosen.or_else(|| env.filter(|v| honor_env && !v.is_empty()).map(PathBuf::from))
}

/// The profile this process runs on: the one `use_profile` set, else `HANGAR_PROFILE` unless
/// `ignore_profile_env` was called.
pub fn active_profile() -> Option<PathBuf> {
    let honor_env = !PROFILE_ENV_IGNORED.load(Ordering::Acquire);
    profile_from(PROFILE.get().cloned(), std::env::var_os(PROFILE_ENV), honor_env)
}

fn resolved_roots() -> &'static Roots {
    ROOTS.get_or_init(|| roots(active_profile().as_deref()))
}

/// The three state directories, resolved once.
///
/// The tick asks for them per pane, and resolving one walks the environment and allocates a
/// `PathBuf` every time, so they are built on first use and handed out as references after.
struct StateDirs {
    state: PathBuf,
    session_id: PathBuf,
    rename: PathBuf,
}

fn state_dirs() -> &'static StateDirs {
    static DIRS: OnceLock<StateDirs> = OnceLock::new();
    DIRS.get_or_init(|| {
        let state = resolved_roots().state.clone();
        StateDirs { session_id: state.join("claude-session"), rename: state.join("rename"), state }
    })
}

pub fn state_dir() -> &'static Path {
    &state_dirs().state
}

/// Agents report their Claude Code session id here (see `hangar session-id`).
pub fn session_id_dir() -> &'static Path {
    &state_dirs().session_id
}

/// Agents rename their pane by writing a file here (see `hangar rename`).
pub fn rename_dir() -> &'static Path {
    &state_dirs().rename
}

/// Where an agent leaves a request for Hangar to photograph its own window.
///
/// Same shape as the renames: a file per request, picked up by the tick and removed. GNOME
/// refuses a screenshot to anything but itself, so the window photographing itself is the
/// only capture that works on this machine without a dialog in the way.
pub fn shot_dir() -> PathBuf {
    state_dirs().state.join("shot")
}

/// Where an agent asks Hangar to close its own session, and maybe delete its worktree.
///
/// The tick acts on the request at once, with no confirmation window: the agent runs it only
/// when the user said so or nothing is pending, and Hangar itself refuses to delete a worktree
/// that still holds work (see `hangar close` and `git::check_worktree_close`).
pub fn close_dir() -> PathBuf {
    state_dirs().state.join("close")
}

/// Where Hangar answers a `hangar close` request, one file per pane, so the agent learns
/// whether it was refused and why.
pub fn close_reply_dir() -> PathBuf {
    state_dirs().state.join("close-reply")
}

/// What `hangar close` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseRequest {
    /// Close the calling session; its worktree stays.
    Session,
    /// Close every session in the worktree and delete it. `force` skips the pending-work check.
    Worktree { force: bool },
}

impl CloseRequest {
    /// Reads `hangar close` options: none, `--worktree`, or `--worktree --force`.
    pub fn from_args(args: &[String]) -> Result<Self, String> {
        let (mut worktree, mut force) = (false, false);
        for arg in args {
            match arg.as_str() {
                "--worktree" => worktree = true,
                "--force" => force = true,
                other => return Err(format!("unknown option: {other}")),
            }
        }
        match (worktree, force) {
            (false, true) => Err("--force only applies to --worktree".into()),
            (false, false) => Ok(Self::Session),
            (true, force) => Ok(Self::Worktree { force }),
        }
    }

    /// The text written in the request file.
    pub fn encode(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Worktree { force: false } => "worktree",
            Self::Worktree { force: true } => "worktree force",
        }
    }

    /// `None` for text no version of `hangar close` writes, so Hangar refuses rather than guess.
    pub fn decode(text: &str) -> Option<Self> {
        match text.trim() {
            "session" => Some(Self::Session),
            "worktree" => Some(Self::Worktree { force: false }),
            "worktree force" => Some(Self::Worktree { force: true }),
            _ => None,
        }
    }
}

/// Hangar's answer to a close request: `ok` or `refused` on the first line, then the message.
pub fn encode_close_reply(done: bool, message: &str) -> String {
    format!("{}\n{message}", if done { "ok" } else { "refused" })
}

/// Tells the `hangar close` waiting in pane `id` what happened. Written whole and then
/// renamed, so the waiting command never reads half an answer.
pub fn write_close_reply(id: &str, done: bool, message: &str) -> std::io::Result<()> {
    let dir = close_reply_dir();
    let partial = dir.join(format!(".{id}.partial"));
    fs::create_dir_all(&dir)?;
    fs::write(&partial, encode_close_reply(done, message))?;
    fs::rename(&partial, dir.join(id))
}

/// The answer's verdict and message, or `None` while the file is half written.
pub fn decode_close_reply(text: &str) -> Option<(bool, String)> {
    let (verdict, message) = text.split_once('\n')?;
    let done = match verdict {
        "ok" => true,
        "refused" => false,
        _ => return None,
    };
    Some((done, message.trim().to_string()))
}

fn seed_repos(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut repos = Vec::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else { continue };
        let mut found: Vec<PathBuf> =
            entries.flatten().map(|e| e.path()).filter(|p| is_main_checkout(p)).collect();
        found.sort();
        repos.extend(found);
    }
    repos
}

/// A main checkout has a `.git` directory; a linked worktree has a `.git` file.
pub fn is_main_checkout(path: &Path) -> bool {
    path.join(".git").is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_of_one_project_is_written_as_before_and_several_keep_the_first_in_project() {
        let (hangar, runway) = (PathBuf::from("/w/hangar"), PathBuf::from("/w/runway"));
        let mut view = ViewRecord::default();
        view.choose_projects(std::slice::from_ref(&hangar));
        let text = serde_json::to_string(&view).unwrap();
        assert!(text.contains(r#""project":"/w/hangar""#), "{text}");
        assert!(!text.contains("more_projects"), "one project adds no field: {text}");
        assert_eq!(view.chosen_projects(), std::slice::from_ref(&hangar));

        view.choose_projects(&[hangar.clone(), runway.clone(), hangar.clone()]);
        assert_eq!(view.project, Some(hangar.clone()), "the first stays where it was read");
        let back: ViewRecord =
            serde_json::from_str(&serde_json::to_string(&view).unwrap()).unwrap();
        assert_eq!(back.chosen_projects(), [hangar.clone(), runway.clone()], "each one once");

        let old: ViewRecord = serde_json::from_str(r#"{"project": "/w/runway"}"#).unwrap();
        assert_eq!(old.chosen_projects(), std::slice::from_ref(&runway));
        // Written by hand with no first project: the others still count.
        let loose: ViewRecord =
            serde_json::from_str(r#"{"more_projects": ["/w/runway"]}"#).unwrap();
        assert_eq!(loose.chosen_projects(), std::slice::from_ref(&runway));
        view.name = "dos".into();
        assert!(view.is_view("dos", &[hangar.clone(), runway.clone()]));
        assert!(!view.is_view("dos", std::slice::from_ref(&hangar)), "not by its first alone");
        assert!(!view.is_view("otra", &[hangar.clone(), runway.clone()]));
        assert!(loose.is_view("", std::slice::from_ref(&runway)) && !loose.is_view("", &[]));
        view.name.clear();
        view.choose_projects(&[]);
        assert_eq!(view, ViewRecord::default(), "none chosen is every project");
    }

    #[test]
    fn one_bad_agent_entry_is_skipped_and_the_rest_of_the_config_loads() {
        let text = r#"{
            "repos": [], "workspaces_dir": "/w", "command": "my-claude",
            "agents": [
                {"id": "broken", "launch": 5},
                {"name": "no id"},
                {"id": "mine", "name": "Mi agente"}
            ]
        }"#;
        let config: Config = serde_json::from_str(text).unwrap();
        assert_eq!(config.command, "my-claude");
        let ids: Vec<&str> = config.agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["mine"]);
        let text = r#"{"repos": [], "workspaces_dir": "/w", "command": "c", "agents": 5}"#;
        let config: Config = serde_json::from_str(text).unwrap();
        assert!(config.agents.is_empty());
    }

    #[test]
    fn a_record_writes_its_agent_beside_run_and_reads_either() {
        let record = |run: Option<&str>| PaneRecord {
            id: "a".into(),
            cwd: "/w".into(),
            name: None,
            paused: false,
            unread: false,
            claude_session: Some("c0ffee".into()),
            chatting: false,
            links: LinkRecord::default(),
            run: run.map(String::from),
        };
        let written = serde_json::to_value(record(Some("codex"))).unwrap();
        assert_eq!(
            (written["run"].as_str(), written["agent"].as_str()),
            (Some("codex"), Some("codex"))
        );
        assert_eq!(written["claude_session"], "c0ffee", "older readers still find the id");
        let claude = serde_json::to_value(record(None)).unwrap();
        assert!(claude.get("run").is_none() && claude.get("agent").is_none());
        // What an older program wrote, and what a later one may write with `agent` alone.
        let old: PaneRecord =
            serde_json::from_value(serde_json::json!({"id": "a", "cwd": "/w", "run": "shell"}))
                .unwrap();
        assert_eq!(old.agent(), Some("shell"));
        let later: PaneRecord = serde_json::from_value(
            serde_json::json!({"id": "a", "cwd": "/w", "agent": "opencode"}),
        )
        .unwrap();
        assert_eq!(later.run.as_deref(), Some("opencode"));
        let back: PaneRecord = serde_json::from_value(written).unwrap();
        assert_eq!(back, record(Some("codex")));
    }

    #[test]
    fn a_mark_set_by_hand_beats_one_found_on_its_own() {
        let dir = std::env::temp_dir().join(format!("hangar-mark-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (logo, found) = (dir.join("mine.png"), dir.join("committed.png"));
        std::fs::write(&logo, b"png").unwrap();
        let repo = Path::new("/w/hangar");
        let mut config: Config = serde_json::from_value(serde_json::json!({
            "repos": [repo], "workspaces_dir": "/w", "command": "claude"
        }))
        .unwrap();
        let mark =
            |config: &Config, found: Option<&Path>| project_mark(config, repo, "hangar", found);
        assert_eq!(mark(&config, None), ProjectMark::Text("H".into()));
        assert_eq!(mark(&config, Some(&found)), ProjectMark::Picture(found.clone()));
        config.icons.insert(repo.into(), "🚀".into());
        assert_eq!(mark(&config, Some(&found)), ProjectMark::Text("🚀".into()), "the emoji wins");
        config.logos.insert(repo.into(), logo.clone());
        assert_eq!(mark(&config, Some(&found)), ProjectMark::Picture(logo.clone()));
        let text = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.logos.get(repo), Some(&logo), "logos survive a save");
        std::fs::remove_file(&logo).unwrap();
        assert_eq!(
            mark(&config, None),
            ProjectMark::Text("🚀".into()),
            "a deleted logo is skipped"
        );
        let other = dir.join("other.png");
        assert_eq!(config.apply_icon(repo, "", Some(logo.clone())), None, "same file again");
        assert_eq!(config.apply_icon(repo, "", Some(other.clone())), Some(logo.clone()));
        assert_eq!(config.apply_icon(repo, "ok", None), Some(other), "an emoji drops the logo");
        assert_eq!(config.icons.get(repo).map(String::as_str), Some("ok"));
        assert_eq!(config.apply_icon(repo, " ", None), None);
        assert!(config.icons.is_empty(), "nothing clears both");
        assert!(!serde_json::to_string(&config).unwrap().contains("logos"), "empty is left out");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hangar_profile_counts_only_where_it_is_honored() {
        let env = Some(std::ffi::OsString::from("/trial"));
        assert_eq!(profile_from(None, env.clone(), true), Some(PathBuf::from("/trial")));
        assert_eq!(profile_from(None, env.clone(), false), None);
        assert_eq!(profile_from(None, Some("".into()), true), None);
        let chosen = Some(PathBuf::from("/chosen"));
        assert_eq!(profile_from(chosen.clone(), env, false), chosen);
    }

    #[test]
    fn a_window_s_save_changes_only_what_the_window_changed() {
        use serde_json::json;
        let base = json!({"font": "A 11", "views": [], "panes": [{"id": "old"}]});
        // Since the window loaded its copy, the daemon renamed a session and another window
        // changed the font.
        let ours = json!({"font": "B 12", "views": [], "panes": [{"id": "new"}]});
        let theirs = json!({"font": "A 11", "views": [{"name": "mine"}], "panes": []});
        let merged = merge_settings(&ours, &base, &theirs).unwrap();
        assert_eq!(
            merged,
            json!({"font": "B 12", "views": [{"name": "mine"}], "panes": [{"id": "new"}]})
        );
        let dropped = json!({"font": "A 11", "views": []});
        assert_eq!(
            merge_settings(&ours, &base, &dropped).unwrap()["panes"],
            json!([{"id": "new"}])
        );
        let snoozed = json!({"snoozes": {"a": {"until_ms": 9}}, "quiet": {"until_ms": null}});
        let stale = merge_settings(&snoozed, &json!({}), &json!({"snoozes": {}})).unwrap();
        assert_eq!(stale, snoozed, "a window never changes what only the daemon writes");
        let token = json!({"phone": {"token": "daemon's"}});
        let blank = json!({"phone": {"token": ""}});
        let kept = merge_settings(&token, &json!({}), &blank).unwrap();
        assert_eq!(kept, token, "the phone's token is the daemon's");
        let removed = merge_settings(&json!({"x": 1}), &json!({"x": 1}), &json!({})).unwrap();
        assert_eq!(removed, json!({}));
        assert!(merge_settings(&json!([]), &base, &theirs).is_err());
    }

    #[test]
    fn a_save_that_keeps_the_panes_writes_back_the_ones_on_disk() {
        let dir = std::env::temp_dir().join(format!("hangar-keep-panes-{}", std::process::id()));
        let path = dir.join("config.json");
        let record = |id: &str| PaneRecord {
            id: id.into(),
            cwd: dir.clone(),
            name: None,
            paused: false,
            unread: false,
            claude_session: None,
            chatting: false,
            links: LinkRecord::default(),
            run: None,
        };
        let mut config: Config =
            serde_json::from_str(r#"{"repos":[],"workspaces_dir":"/w","command":"claude"}"#)
                .unwrap();
        config.panes = vec![record("daemon")];
        config.save_to(&path, false);
        config.panes = vec![record("stale")];
        config.font = "Changed 12".into();
        config.save_to(&path, true);
        let back: Config = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(back.font, "Changed 12");
        assert_eq!(back.panes.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["daemon"]);
    }

    #[test]
    fn a_profile_puts_both_roots_inside_it_and_the_defaults_stay() {
        let profile = Path::new("/tmp/trial");
        assert_eq!(
            roots(Some(profile)),
            Roots { config: profile.join("config"), state: profile.join("state") }
        );
        let real = roots(None);
        assert_eq!(real.config, under_home(dirs::config_dir(), ".config").join("hangar"));
        assert_eq!(real.state, under_home(dirs::state_dir(), ".local/state").join("hangar"));
        if crate::platform::Os::CURRENT == crate::platform::Os::Windows {
            assert_eq!(real.state, home().join(".local/state/hangar"));
        }
    }

    #[test]
    fn a_config_without_a_chats_folder_gets_the_default_one() {
        let text = r#"{"repos": [], "workspaces_dir": "/w", "command": "claude"}"#;
        let config: Config = serde_json::from_str(text).unwrap();
        assert_eq!(config.chats_dir, home().join("hangar-chats"));
    }

    #[test]
    fn the_default_view_is_the_conversation_unless_the_config_says_terminal() {
        let chat =
            |json: serde_json::Value| -> ChatRecord { serde_json::from_value(json).unwrap() };
        assert!(chat(serde_json::json!({})).opens_in_chat());
        assert!(chat(serde_json::json!({"default_view": "chat"})).opens_in_chat());
        assert!(!chat(serde_json::json!({"default_view": "terminal"})).opens_in_chat());
        assert!(!chat(serde_json::json!({"default_view": " Terminal "})).opens_in_chat());
        assert!(!chat(serde_json::json!({"terminal_first": true})).opens_in_chat());
        let both = chat(serde_json::json!({"default_view": "chat", "terminal_first": true}));
        assert!(both.opens_in_chat(), "the newer setting wins");
        assert!(chat(serde_json::json!({"default_view": "otra"})).opens_in_chat());
        let written = serde_json::to_value(ChatRecord::default()).unwrap();
        assert_eq!(written, serde_json::json!({}), "an unset view is not written");
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn close_options_are_read_in_any_order() {
        assert_eq!(CloseRequest::from_args(&args(&[])), Ok(CloseRequest::Session));
        assert_eq!(
            CloseRequest::from_args(&args(&["--worktree"])),
            Ok(CloseRequest::Worktree { force: false })
        );
        assert_eq!(
            CloseRequest::from_args(&args(&["--force", "--worktree"])),
            Ok(CloseRequest::Worktree { force: true })
        );
    }

    #[test]
    fn force_without_worktree_and_unknown_options_are_refused() {
        assert!(CloseRequest::from_args(&args(&["--force"])).is_err());
        assert_eq!(
            CloseRequest::from_args(&args(&["--all"])),
            Err("unknown option: --all".to_string())
        );
    }

    #[test]
    fn a_close_request_survives_its_file() {
        for request in [
            CloseRequest::Session,
            CloseRequest::Worktree { force: false },
            CloseRequest::Worktree { force: true },
        ] {
            assert_eq!(CloseRequest::decode(request.encode()), Some(request));
        }
        assert_eq!(
            CloseRequest::decode("worktree\n"),
            Some(CloseRequest::Worktree { force: false })
        );
        assert_eq!(CloseRequest::decode("everything"), None);
    }

    #[test]
    fn a_close_reply_carries_its_verdict_and_message() {
        let refused = encode_close_reply(false, "the worktree still has 1 file");
        assert_eq!(
            decode_close_reply(&refused),
            Some((false, "the worktree still has 1 file".into()))
        );
        assert_eq!(
            decode_close_reply(&encode_close_reply(true, "closing")),
            Some((true, "closing".into()))
        );
        assert_eq!(
            decode_close_reply("ok"),
            None,
            "a reply cut before its message is not read yet"
        );
    }

    #[test]
    fn a_repo_is_added_once_in_order_and_only_when_it_is_git() {
        let root = std::env::temp_dir().join(format!("hangar-add-repo-{}", std::process::id()));
        let (a, b, plain) = (root.join("a"), root.join("b"), root.join("plain"));
        for dir in [a.join(".git"), b.join(".git"), plain.clone()] {
            fs::create_dir_all(dir).unwrap();
        }
        let mut config: Config =
            serde_json::from_str(r#"{"repos": [], "workspaces_dir": "/w", "command": "claude"}"#)
                .unwrap();
        assert_eq!(config.add_repo(&b), Ok(()));
        assert_eq!(config.add_repo(&a), Ok(()));
        assert_eq!(config.add_repo(&a), Err("a ya está en la lista.".into()));
        assert!(config.add_repo(&plain).unwrap_err().contains("no es un repositorio git"));
        assert_eq!(config.repos, vec![a, b]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_phone_server_is_off_in_a_new_config_and_stays_on_where_it_was_turned_on() {
        let bare = r#"{"repos": [], "workspaces_dir": "/w", "command": "claude"}"#;
        let fresh: Config = serde_json::from_str(bare).unwrap();
        assert!(!fresh.phone.enabled, "a config with no phone section");
        assert!(!PhoneRecord::default().enabled, "a seeded config");
        let on = r#"{"repos": [], "workspaces_dir": "/w", "command": "claude",
            "phone": {"enabled": true, "port": 4477, "token": "abc"}}"#;
        let kept: Config = serde_json::from_str(on).unwrap();
        assert!(kept.phone.enabled, "an owner who turned it on keeps it");
        assert_eq!(kept.phone.token, "abc");
        let off = r#"{"repos": [], "workspaces_dir": "/w", "command": "claude",
            "phone": {"enabled": false}}"#;
        assert!(!serde_json::from_str::<Config>(off).unwrap().phone.enabled);
    }

    #[test]
    fn the_clipboard_setting_survives_a_save_and_is_left_out_when_off() {
        let on = r#"{"repos": [], "workspaces_dir": "/w", "command": "claude",
            "terminal": {"allow_clipboard_write": true}}"#;
        let config: Config = serde_json::from_str(on).unwrap();
        assert!(config.terminal.allow_clipboard_write);
        let saved = serde_json::to_value(&config).unwrap();
        assert_eq!(saved["terminal"]["allow_clipboard_write"], true);
        let off: Config =
            serde_json::from_str(r#"{"repos": [], "workspaces_dir": "/w", "command": "x"}"#)
                .unwrap();
        assert!(serde_json::to_value(&off).unwrap().get("terminal").is_none());
    }

    fn scratch(what: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hangar-load-{what}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_config_that_does_not_parse_is_set_aside_with_its_bytes_not_overwritten() {
        let dir = scratch("broken");
        let path = dir.join("config.json");
        let text = r#"{"repos": [], "workspaces_dir": "/w", "command": "x",}"#;
        fs::write(&path, text).unwrap();
        let (config, loaded) = load_at(&path, true);
        assert_eq!(config.command, "claude", "defaults in memory");
        let Loaded::SetAside(aside) = loaded else { panic!("{loaded:?}") };
        assert!(aside.file_name().unwrap().to_string_lossy().starts_with("config.json.broken-"));
        assert_eq!(fs::read_to_string(&aside).unwrap(), text);
        assert!(!path.exists(), "nothing written in its place");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_process_that_does_not_own_the_file_leaves_a_broken_one_alone() {
        let dir = scratch("guest");
        let path = dir.join("config.json");
        fs::write(&path, "{,").unwrap();
        let (_, loaded) = load_at(&path, false);
        assert_eq!(loaded, Loaded::Unusable);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{,");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "no copy made either");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_config_is_seeded() {
        let dir = scratch("missing");
        let (config, loaded) = load_at(&dir.join("config.json"), true);
        assert_eq!(loaded, Loaded::Missing);
        assert_eq!(config.command, "claude");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_root_is_made_private_and_what_is_inside_keeps_its_mode() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = std::env::temp_dir().join(format!("hangar-roots-{}", std::process::id()));
        let new = dir.join("fresh").join("state");
        make_private(&new).unwrap();
        assert_eq!(mode(&new), 0o700, "a new root");
        let old = dir.join("old");
        fs::create_dir_all(&old).unwrap();
        fs::set_permissions(&old, fs::Permissions::from_mode(0o755)).unwrap();
        let inside = old.join("repo");
        fs::create_dir_all(&inside).unwrap();
        fs::set_permissions(&inside, fs::Permissions::from_mode(0o755)).unwrap();
        make_private(&old).unwrap();
        assert_eq!(mode(&old), 0o700, "an open root is tightened");
        assert_eq!(mode(&inside), 0o755, "a folder inside is left alone");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_config_another_program_holds_for_a_moment_is_read_on_a_retry() {
        use std::io::{Error, ErrorKind};
        let mut calls = 0;
        let read = read_retrying(|| {
            calls += 1;
            match calls {
                1 | 2 => Err(Error::from(ErrorKind::PermissionDenied)),
                _ => Ok(b"{}".to_vec()),
            }
        });
        assert_eq!(read.unwrap(), b"{}");
        assert_eq!(calls, 3);

        let mut calls = 0;
        let read = read_retrying(|| {
            calls += 1;
            Err(Error::from(ErrorKind::PermissionDenied))
        });
        assert!(read.is_err(), "a file that stays locked still ends in defaults");
        assert_eq!(calls, READ_ATTEMPTS);

        let mut calls = 0;
        let read = read_retrying(|| {
            calls += 1;
            Err(Error::from(ErrorKind::NotFound))
        });
        assert_eq!(read.unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(calls, 1, "a missing file is not waited for");
    }

    #[cfg(unix)]
    #[test]
    fn making_a_root_private_leaves_the_umask_that_shells_inherit() {
        let umask = || {
            let out = std::process::Command::new("sh").args(["-c", "umask"]).output().unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let before = umask();
        let dir = std::env::temp_dir().join(format!("hangar-umask-{}", std::process::id()));
        make_private(&dir.join("state")).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(umask(), before, "a terminal's shell must keep the user's umask");
    }

    #[cfg(unix)]
    #[test]
    fn a_written_file_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hangar-mode-{}", std::process::id()));
        let path = dir.join("config.json");
        write_atomic(&path, b"{}").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{mode:o}");
        write_atomic(&path, b"{\"a\": 1}").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "a rewrite keeps it private: {mode:o}");
        let _ = fs::remove_dir_all(&dir);
    }
}
