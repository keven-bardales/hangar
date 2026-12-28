//! What the client reads from disk beside the daemon's session list, until the protocol carries
//! it: the config (saved views, filters, icons, ticket links, repositories, each session's
//! unread mark and links), each session's Claude transcript (when it last spoke, its last
//! reply and that reply's footer), project logos and pull requests. Everything here is read
//! only; it runs on a thread of its own so the window never waits on a disk or on `gh`.

use hangar_core::chat::{self, Need, Speaker, Turn};
use hangar_core::config::{Config, PaneRecord, ViewRecord};
use hangar_core::pr::{Pr, PrState};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How many turns of a transcript are read for the hover card and the footer.
const TURNS: usize = 12;
/// How much of the last message the hover card's "Lo último" shows.
const LAST_CHARS: usize = 520;
/// The side of a project logo, in pixels, once scaled for the card.
pub const LOGO_SIDE: usize = 24;
/// How often pull requests are asked of `gh`, as the GTK window does.
const PR_EVERY: Duration = Duration::from_secs(90);

/// The settings the sidebar reads from `config.json`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub repos: Vec<PathBuf>,
    pub views: Vec<ViewRecord>,
    /// Sessions pinned to the top of the list.
    pub pinned: std::collections::BTreeSet<String>,
    pub filters: ViewRecord,
    pub icons: BTreeMap<PathBuf, String>,
    pub ticket_links: BTreeMap<String, String>,
    pub command: String,
    pub chats_dir: PathBuf,
    /// The terminal font, a Pango description such as "JetBrains Mono 11".
    pub font: String,
    pub workspaces_dir: PathBuf,
    pub chat: hangar_core::config::ChatRecord,
    /// `"dark"`, `"light"`, or empty for the default.
    pub theme: String,
}

impl Settings {
    /// The settings the window reads from `config`.
    pub fn from_config(config: &Config) -> Settings {
        Settings {
            repos: config.repos.clone(),
            views: config.views.clone(),
            pinned: config.pinned.clone(),
            filters: config.filters.clone(),
            icons: config.icons.clone(),
            ticket_links: config.ticket_links.clone(),
            command: config.command.clone(),
            chats_dir: config.chats_dir.clone(),
            font: config.font.clone(),
            workspaces_dir: config.workspaces_dir.clone(),
            chat: config.chat.clone(),
            theme: config.theme.clone(),
        }
    }
}

/// What a session's files say about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    /// Marked unread by hand.
    pub unread: bool,
    pub links: Vec<String>,
    /// The ones of `links` attached by hand with `hangar link`.
    pub attached: Vec<String>,
    /// How long ago its transcript last changed, `None` with no conversation yet.
    pub quiet_ms: Option<u64>,
    /// The footer's "⏭️ Te necesito para" of the agent's last reply.
    pub need: Option<Need>,
    /// The footer's "📍 Estado" of the agent's last reply.
    pub estado: Option<String>,
    /// The opening of the last thing said.
    pub last: Option<String>,
    /// The same, as the blocks of its markdown, for the hover card's "Lo último".
    pub last_blocks: Vec<hangar_chat::md::Block>,
    /// The folder is the repository's main checkout, not a linked worktree.
    pub main_checkout: bool,
    /// The Claude Code session it runs, as its hook last reported it.
    pub claude_session: Option<String>,
    /// That session's transcript, which chat mode follows.
    pub transcript: Option<PathBuf>,
}

/// A project logo: a picture scaled to `LOGO_SIDE`, as straight RGBA, or an SVG's bytes,
/// which the card draws at any size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Logo {
    Pixels(Vec<u8>),
    Svg(Vec<u8>),
}

impl Logo {
    /// Reads a logo file: an SVG by its name, anything else as a PNG.
    pub fn from_file(path: &Path, bytes: Vec<u8>) -> Option<Logo> {
        let svg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"));
        match svg {
            true => is_svg(&bytes).then_some(Logo::Svg(bytes)),
            false => decode_logo(&bytes, LOGO_SIDE),
        }
    }
}

/// Whether the bytes look like an SVG document, so a broken file draws letters instead.
fn is_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_lowercase();
    head.contains("<svg")
}

/// The window as it was left: its size, whether it was maximized, the session list's width.
/// Kept under the state folder, beside what "Mientras no estabas" marked seen.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WindowRecord {
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub sidebar: Option<f32>,
    /// "Modo enfoque": only the session on screen.
    #[serde(default)]
    pub focus_mode: bool,
    /// The main area's panes: their splits, sessions, the pinned one and the focused one.
    #[serde(default)]
    pub panes: Option<SavedPanes>,
    /// The letter on this window's icon and title, such as "P".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<char>,
    /// An extra window's session filter; the first window keeps its own in `config.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<hangar_core::config::ViewRecord>,
    /// How big the whole window draws, when not its natural size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f32>,
}

/// The main area's panes as `window.json` keeps them.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SavedPanes {
    Pane {
        #[serde(default)]
        session: Option<String>,
        #[serde(default)]
        pinned: bool,
        #[serde(default)]
        focused: bool,
        /// The view of its session it shows; none for the terminal.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<SavedView>,
        /// The document open in its tab strip.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<SavedDocument>,
    },
    Split {
        vertical: bool,
        ratio: f32,
        a: Box<SavedPanes>,
        b: Box<SavedPanes>,
    },
}

/// A view of a session other than its terminal, as a pane of `window.json` keeps it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "view", rename_all = "lowercase")]
pub enum SavedView {
    Chat,
    Code,
    Commits,
    Artifacts,
    PullRequests,
    Review { base: hangar_proto::code::ReviewBase },
}

/// A document or artifact open in a pane's viewer: whose it is and its path or URL.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedDocument {
    pub session: String,
    pub url: String,
}

impl WindowRecord {
    /// What was kept, or nothing kept for a missing or broken file.
    pub fn read(path: &Path) -> WindowRecord {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Writes it whole, through a file beside it, so a crash never leaves half a file.
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let fresh = path.with_extension("json.new");
        std::fs::write(&fresh, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&fresh, path)
    }
}

/// One reading of everything above.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub settings: Settings,
    pub sessions: HashMap<String, Extra>,
    /// Keyed by repository path.
    pub logos: HashMap<PathBuf, Logo>,
    /// The pull request of each session's branch, keyed by folder; filled by [`Prs`].
    pub prs: HashMap<PathBuf, Pr>,
    /// Every session's folder, for [`Prs`] to ask about.
    pub folders: Vec<PathBuf>,
    /// The whole config as read, which a save through the daemon starts from.
    pub config: Option<serde_json::Value>,
    /// The sessions with a notification he has not read: they read as unread for as long as
    /// the window runs, apart from his own mark, which is saved.
    pub notified: std::collections::HashSet<String>,
    /// The states he set by hand ("Marcar como"), with when: they stand over what the
    /// transcript says until something new is written in it.
    pub marked: HashMap<String, (hangar_core::status::State, u64)>,
    /// The sessions a chat message just went to, with when Enter was pressed: they read as
    /// working until the daemon says so itself, which waits on Claude Code's hook.
    pub prompted: HashMap<String, u64>,
    /// Where `config.json` does not read, while it does not: everything above is then from
    /// the last reading that worked.
    pub config_problem: Option<String>,
}

/// Asks `gh` for the pull request of each folder's branch, remembering which account answered,
/// as the GTK window does every `PR_EVERY`.
#[derive(Default)]
pub struct Prs {
    accounts: HashMap<PathBuf, PathBuf>,
}

impl Prs {
    pub const EVERY: Duration = PR_EVERY;

    pub fn scan(&mut self, folders: &[PathBuf]) -> HashMap<PathBuf, Pr> {
        let scan = hangar_core::pr::scan(folders, &hangar_core::pr::accounts(), &self.accounts);
        self.accounts.extend(scan.answered_by);
        scan.prs
    }
}

/// The "📍 Estado" line of one reply, without its label, or `None` when it has none. Read the
/// way `chat::need_in` reads the line below it: among the last lines, tolerating emphasis.
pub fn estado_in(text: &str) -> Option<String> {
    const LABEL: &str = "estado";
    text.lines().map(str::trim).filter(|l| !l.is_empty()).rev().take(4).find_map(|line| {
        let rest = line.trim_start_matches(['>', '*', ' ']).strip_prefix('\u{1F4CD}')?;
        let rest = rest.trim_start_matches('\u{FE0F}').trim_start_matches(['*', ' ', '\u{A0}']);
        let head = rest.get(..LABEL.len())?;
        if !head.eq_ignore_ascii_case(LABEL) {
            return None;
        }
        let value = rest[LABEL.len()..]
            .trim_start_matches([':', '*', ' ', '\u{A0}'])
            .trim_end_matches(['*', ' '])
            .trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// The opening of the last non-empty turn, cut at `LAST_CHARS` on a character boundary.
pub fn last_said(turns: &[Turn]) -> Option<String> {
    let last = turns.iter().rev().find(|t| !t.text.trim().is_empty())?;
    let text = last.text.trim();
    let mut cut: String = text.chars().take(LAST_CHARS).collect();
    if cut.len() < text.len() {
        cut.push('…');
    }
    let who = match last.speaker {
        Speaker::Agent => "el agente",
        Speaker::User => "vos",
    };
    Some(format!("{who}: {cut}"))
}

/// The opening of the last message as markdown blocks, cut where [`last_said`] cuts it.
pub fn last_blocks(turns: &[Turn]) -> Vec<hangar_chat::md::Block> {
    let Some(last) = turns.iter().rev().find(|t| !t.text.trim().is_empty()) else {
        return Vec::new();
    };
    let text = last.text.trim();
    let mut cut: String = text.chars().take(LAST_CHARS).collect();
    if cut.len() < text.len() {
        cut.push('…');
    }
    hangar_chat::md::blocks(&cut)
}

/// The Claude session a pane runs: what its hook last reported, else what the config kept.
fn claude_session(pane: &PaneRecord, state: &Path) -> Option<String> {
    let reported = std::fs::read_to_string(state.join("claude-session").join(&pane.id)).ok();
    reported
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| pane.claude_session.clone())
}

fn age_ms(time: SystemTime) -> u64 {
    SystemTime::now().duration_since(time).map_or(0, |d| d.as_millis() as u64)
}

/// The cache folder `src/icon.rs` downloads avatars into.
fn icon_cache() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from)
    };
    base.unwrap_or_else(|| hangar_core::config::home().join(".cache")).join("hangar").join("icons")
}

/// Where projects usually keep a logo, best first; the same list `src/icon.rs` searches.
const LOGOS: &[&str] = &[
    ".github/logo.png",
    ".github/logo.svg",
    "logo.png",
    "logo.svg",
    "icon.png",
    "icon.svg",
    "public/logo.png",
    "public/logo.svg",
    "public/icon.png",
    "public/favicon.svg",
    "public/favicon.png",
    "public/apple-touch-icon.png",
    "src/assets/logo.png",
    "src/assets/logo.svg",
    "assets/logo.png",
    "assets/icon.png",
    "static/logo.png",
    "static/favicon.png",
    "app/icon.png",
    "app/apple-icon.png",
];

/// The owner of a repository's `origin`, from both shapes of GitHub remote.
pub fn owner(remote: &str) -> Option<String> {
    let url = remote.trim();
    let tail = url.rsplit_once(':').map(|(_, t)| t).unwrap_or(url);
    let parts: Vec<&str> = tail.trim_end_matches(".git").trim_matches('/').split('/').collect();
    let owner = parts.get(parts.len().checked_sub(2)?)?;
    (!owner.is_empty() && !owner.contains("://")).then(|| owner.to_string())
}

/// A committed logo, else the owner's avatar when the GTK window already downloaded it. This
/// client downloads nothing itself.
fn logo_file(repo: &Path) -> Option<PathBuf> {
    if let Some(found) = LOGOS.iter().map(|name| repo.join(name)).find(|p| p.is_file()) {
        return Some(found);
    }
    let remote = hangar_core::git::remote_url(repo)?;
    let cached = icon_cache().join(format!("{}.png", owner(&remote)?));
    cached.is_file().then_some(cached)
}

/// Decodes a PNG and scales it to `side` by sampling, so the card draws a few hundred cells.
pub fn decode_logo(bytes: &[u8], side: usize) -> Option<Logo> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let channels = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => return None,
    };
    let mut rgba = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let at = ((y * h / side) * w + x * w / side) * channels;
            let px = buffer.get(at..at + channels)?;
            let (r, g, b, a) = match channels {
                4 => (px[0], px[1], px[2], px[3]),
                3 => (px[0], px[1], px[2], 255),
                2 => (px[0], px[0], px[0], px[1]),
                _ => (px[0], px[0], px[0], 255),
            };
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    Some(Logo::Pixels(rgba))
}

/// Reads the config at `config`; a missing or broken file reads as empty settings.
/// The config in `config.json`: `Err(None)` when there is none, `Err(Some(why))` when it
/// does not read, with the line and column.
fn read_config(config: &Path) -> Result<Config, Option<String>> {
    let text = std::fs::read_to_string(config.join("config.json")).map_err(|_| None)?;
    serde_json::from_str(&text).map_err(|e| {
        let said = e.to_string();
        let said = said.rfind(" at line ").map_or(said.as_str(), |cut| &said[..cut]);
        Some(format!("config.json, línea {}, columna {}: {said}", e.line(), e.column()))
    })
}

/// The transcript reading one session keeps between rounds, so a file that did not move is
/// not read again.
#[derive(Default)]
struct Seen {
    path: Option<PathBuf>,
    session: Option<String>,
    modified: Option<SystemTime>,
    turns: Vec<Turn>,
}

/// Where a profile keeps its copies of transcripts: one folder per Claude account, named as
/// the account's config folder without its dot (`claude/projects` for `~/.claude`).
fn copies_of(profile: &Path) -> Vec<PathBuf> {
    hangar_core::accounts::config_dirs()
        .iter()
        .filter_map(|dir| dir.file_name())
        .map(|name| profile.join(name.to_string_lossy().trim_start_matches('.')).join("projects"))
        .collect()
}

/// Reads everything every `every`, handing each changed reading to `send` until it says stop.
pub struct Reader {
    config: PathBuf,
    state: PathBuf,
    /// A profile's own copies of transcripts, looked in before the real Claude Code folders,
    /// so a trial profile can show copies instead of live conversations.
    transcripts: Vec<PathBuf>,
    seen: HashMap<String, Seen>,
    /// The picture each repository has of its own (a committed logo or the owner's avatar),
    /// looked for once, since finding the avatar asks git for the remote.
    found: HashMap<PathBuf, Option<PathBuf>>,
    /// The picture drawn for each repository, the file it came from and when that file
    /// changed, so a logo set with `hangar icon --image` shows without a restart.
    pictures: HashMap<PathBuf, (PathBuf, Option<SystemTime>, Option<Logo>)>,
    /// The last config that read, used while a hand edit does not.
    last_good: Option<Config>,
}

impl Reader {
    pub fn new(profile: Option<&Path>) -> Reader {
        let roots = hangar_core::config::roots(profile);
        let transcripts = profile.map(copies_of).unwrap_or_default();
        Reader {
            config: roots.config,
            state: roots.state,
            transcripts,
            seen: HashMap::new(),
            found: HashMap::new(),
            pictures: HashMap::new(),
            last_good: None,
        }
    }

    /// One round: every file read again when it changed.
    pub fn read(&mut self) -> Local {
        let (config, config_problem) = match read_config(&self.config) {
            Ok(config) => {
                self.last_good = Some(config.clone());
                (config, None)
            }
            Err(Some(problem)) => match &self.last_good {
                Some(good) => (good.clone(), Some(problem)),
                None => return Local { config_problem: Some(problem), ..Local::default() },
            },
            Err(None) => return Local::default(),
        };
        let settings = Settings::from_config(&config);
        let mut sessions = HashMap::new();
        for pane in &config.panes {
            sessions.insert(pane.id.clone(), self.extra(pane));
        }
        self.seen.retain(|id, _| sessions.contains_key(id));
        let mut logos = HashMap::new();
        for repo in &config.repos {
            let found = self.found.entry(repo.clone()).or_insert_with(|| logo_file(repo));
            let name = hangar_core::git::repo_name(repo);
            // His logo, then his emoji or letters, then the found picture, then a letter.
            let mark = hangar_core::config::project_mark(&config, repo, &name, found.as_deref());
            let hangar_core::config::ProjectMark::Picture(path) = mark else {
                self.pictures.remove(repo);
                continue;
            };
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            let fresh =
                self.pictures.get(repo).is_none_or(|(p, m, _)| *p != path || *m != modified);
            if fresh {
                let logo =
                    std::fs::read(&path).ok().and_then(|bytes| Logo::from_file(&path, bytes));
                self.pictures.insert(repo.clone(), (path, modified, logo));
            }
            if let Some((_, _, Some(logo))) = self.pictures.get(repo) {
                logos.insert(repo.clone(), logo.clone());
            }
        }
        let folders = config.panes.iter().map(|p| p.cwd.clone()).collect();
        let config = serde_json::to_value(&config).ok();
        let notified = Default::default();
        Local {
            settings,
            sessions,
            logos,
            prs: HashMap::new(),
            folders,
            config,
            notified,
            marked: HashMap::new(),
            prompted: HashMap::new(),
            config_problem,
        }
    }

    fn extra(&mut self, pane: &PaneRecord) -> Extra {
        let mut links = pane.links.attached.clone();
        links.extend(pane.links.found.iter().cloned());
        let seen = self.seen.entry(pane.id.clone()).or_default();
        let session = claude_session(pane, &self.state);
        if seen.session != session || seen.path.is_none() {
            seen.path = session.as_deref().and_then(|s| {
                chat::transcript_in(&self.transcripts, s, &pane.cwd)
                    .or_else(|| chat::transcript(s, &pane.cwd))
            });
            seen.session = session;
            seen.modified = None;
        }
        let modified =
            seen.path.as_deref().and_then(|p| std::fs::metadata(p).ok()?.modified().ok());
        if modified.is_some() && modified != seen.modified {
            seen.modified = modified;
            if let Some(path) = &seen.path {
                seen.turns = chat::read(path, TURNS).unwrap_or_default();
            }
        }
        let last_reply = seen.turns.iter().rev().find(|t| !t.text.trim().is_empty());
        let estado =
            last_reply.filter(|t| t.speaker == Speaker::Agent).and_then(|t| estado_in(&t.text));
        Extra {
            unread: pane.unread,
            attached: pane.links.attached.clone(),
            links,
            quiet_ms: modified.map(age_ms),
            need: chat::last_need(&seen.turns),
            estado,
            last: last_said(&seen.turns),
            last_blocks: last_blocks(&seen.turns),
            main_checkout: hangar_core::config::is_main_checkout(&pane.cwd),
            claude_session: seen.session.clone(),
            transcript: seen.path.clone(),
        }
    }
}

/// What the slow thread finds: pull requests, worktrees and remotes, which cost a `gh` or a
/// `git` per folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slow {
    pub prs: HashMap<PathBuf, Pr>,
    /// Project name, branch and folder of every worktree of every repository.
    pub worktrees: Vec<(String, String, PathBuf)>,
    /// The browser page of each repository's `origin`.
    pub remotes: HashMap<PathBuf, String>,
    /// Every repository with its worktrees, for "Nueva sesión".
    pub repos: Vec<crate::dialogs::Repo>,
    /// Every free chat folder of every account, for Ctrl+K's closed chats.
    pub chats: Vec<PathBuf>,
}

/// One slow round against the config in `profile`'s roots.
/// One slow round; without `prs`, only what `git` and the disk say, which is quick, so the
/// worktree picker and Ctrl+K's chats fill before `gh` has answered for every folder.
pub fn slow_round(profile: Option<&Path>, prs: Option<&mut Prs>) -> Slow {
    let roots = hangar_core::config::roots(profile);
    let Ok(config) = read_config(&roots.config) else { return Slow::default() };
    let folders: Vec<PathBuf> = config.panes.iter().map(|p| p.cwd.clone()).collect();
    let mut worktrees = Vec::new();
    let mut repos = Vec::new();
    for repo in hangar_core::git::scan(&config.repos) {
        for wt in &repo.worktrees {
            let branch = wt.branch.clone().unwrap_or_else(|| "(sin rama)".into());
            worktrees.push((repo.name.clone(), branch, wt.path.clone()));
        }
        repos.push(crate::dialogs::Repo {
            path: repo.path,
            name: repo.name,
            worktrees: repo.worktrees,
        });
    }
    let chats = hangar_core::chats::list_all(&config.chats_dir);
    let remotes = config
        .repos
        .iter()
        .filter_map(|repo| {
            let url = hangar_core::links::repo_url(&hangar_core::git::remote_url(repo)?)?;
            Some((repo.clone(), url))
        })
        .collect();
    let prs = prs.map(|prs| prs.scan(&folders)).unwrap_or_default();
    Slow { prs, worktrees, remotes, repos, chats }
}

/// The pull request state a card draws, by the slug the card keeps.
pub fn pr_slug(state: PrState) -> &'static str {
    match state {
        PrState::Open => "open",
        PrState::Draft => "draft",
        PrState::Merged => "merged",
        PrState::Closed => "closed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(speaker: Speaker, text: &str) -> Turn {
        Turn { speaker, at: String::new(), text: text.into(), steps: Vec::new() }
    }

    #[test]
    fn the_estado_line_is_read_beside_the_need() {
        let reply =
            "Listo.\n\n📍 Estado: tests verdes, falta el PR\n⏭️ Te necesito para: nada, sigo solo";
        assert_eq!(estado_in(reply).as_deref(), Some("tests verdes, falta el PR"));
        assert_eq!(estado_in("**📍 Estado:** *integrado*").as_deref(), Some("integrado"));
        assert_eq!(estado_in("📍 Estado:"), None);
        assert_eq!(estado_in("sin pie"), None);
        let long = format!("📍 Estado: viejo\n{}", "línea\n".repeat(5));
        assert_eq!(estado_in(&long), None, "only the footer's own lines count");
    }

    #[test]
    fn the_last_thing_said_names_who_and_is_cut() {
        let turns = vec![turn(Speaker::User, "hola"), turn(Speaker::Agent, &"x".repeat(600))];
        let last = last_said(&turns).unwrap();
        assert!(last.starts_with("el agente: xxx"));
        assert!(last.ends_with('…'));
        assert_eq!(last.chars().count(), "el agente: ".chars().count() + LAST_CHARS + 1);
        assert_eq!(last_said(&[turn(Speaker::User, "ok")]).as_deref(), Some("vos: ok"));
        assert_eq!(last_said(&[]), None);
    }

    #[test]
    fn the_last_message_is_also_read_as_markdown() {
        let turns = [turn(Speaker::Agent, "## Hecho\n\n- **uno**\n- dos")];
        let blocks = last_blocks(&turns);
        assert!(matches!(blocks.first(), Some(hangar_chat::md::Block::Heading { .. })));
        assert!(
            matches!(blocks.get(1), Some(hangar_chat::md::Block::Bullets(items)) if items.len() == 2)
        );
        assert!(last_blocks(&[]).is_empty());
    }

    #[test]
    fn the_owner_comes_from_both_remote_shapes() {
        assert_eq!(owner("git@github.com:example-org/app.git").as_deref(), Some("example-org"));
        assert_eq!(owner("https://github.com/acme/shop.git").as_deref(), Some("acme"));
        assert_eq!(owner("nonsense"), None);
    }

    #[test]
    fn a_logo_is_scaled_by_sampling() {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let red = [255, 0, 0, 255];
            let blue = [0, 0, 255, 255];
            let pixels: Vec<u8> = [red, blue, blue, red].concat();
            writer.write_image_data(&pixels).unwrap();
        }
        let Some(Logo::Pixels(rgba)) = decode_logo(&bytes, 4) else { panic!("not decoded") };
        assert_eq!(rgba.len(), 4 * 4 * 4);
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&rgba[8..12], &[0, 0, 255, 255], "the top right quarter is blue");
        assert_eq!(decode_logo(b"not a png", 4), None);
    }

    #[test]
    fn an_svg_logo_is_kept_as_drawn_and_a_broken_one_is_dropped() {
        let svg = br#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg"/>"#.to_vec();
        let path = Path::new("repo/public/logo.svg");
        assert_eq!(Logo::from_file(path, svg.clone()), Some(Logo::Svg(svg)));
        assert_eq!(Logo::from_file(path, b"not one".to_vec()), None);
        assert_eq!(Logo::from_file(Path::new("logo.png"), b"<svg".to_vec()), None);
    }

    #[test]
    fn a_repository_with_an_svg_logo_gets_it_after_the_pngs_before_it() {
        let dir = std::env::temp_dir().join(format!("hangar-next-svg-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("public")).unwrap();
        std::fs::write(dir.join("public/logo.svg"), "<svg/>").unwrap();
        std::fs::write(dir.join("public/icon.png"), "png").unwrap();
        assert_eq!(logo_file(&dir), Some(dir.join("public/logo.svg")));
        std::fs::write(dir.join("logo.png"), "png").unwrap();
        assert_eq!(logo_file(&dir), Some(dir.join("logo.png")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_window_keeps_its_size_and_the_lists_width_between_starts() {
        let dir = std::env::temp_dir().join(format!("hangar-next-window-{}", std::process::id()));
        let path = dir.join("hangar-next").join("window.json");
        assert_eq!(WindowRecord::read(&path), WindowRecord::default());
        let kept = WindowRecord {
            width: Some(1200.0),
            height: Some(800.0),
            maximized: true,
            sidebar: Some(420.0),
            focus_mode: true,
            badge: Some('P'),
            filters: Some(hangar_core::config::ViewRecord {
                project: Some("/w/hangar".into()),
                ..Default::default()
            }),
            zoom: Some(1.3),
            panes: Some(SavedPanes::Split {
                vertical: true,
                ratio: 0.4,
                a: Box::new(SavedPanes::Pane {
                    session: Some("a".into()),
                    pinned: true,
                    focused: false,
                    view: Some(SavedView::Review {
                        base: hangar_proto::code::ReviewBase::Uncommitted,
                    }),
                    document: Some(SavedDocument { session: "a".into(), url: "/w/plan.md".into() }),
                }),
                b: Box::new(SavedPanes::Pane {
                    session: None,
                    pinned: false,
                    focused: true,
                    view: None,
                    document: None,
                }),
            }),
        };
        kept.write(&path).unwrap();
        assert_eq!(WindowRecord::read(&path), kept);
        std::fs::write(&path, "{ broken").unwrap();
        assert_eq!(WindowRecord::read(&path), WindowRecord::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_logo_he_chose_wins_and_shows_again_when_its_file_changes() {
        let dir = std::env::temp_dir().join(format!("hangar-next-mark-{}", std::process::id()));
        let repo = dir.join("repo");
        std::fs::create_dir_all(repo.join("public")).unwrap();
        std::fs::write(repo.join("public/logo.svg"), "<svg/>").unwrap();
        std::fs::create_dir_all(dir.join("config")).unwrap();
        let mine = dir.join("mine.svg");
        std::fs::write(&mine, "<svg id='a'/>").unwrap();
        let write_config = |logos: serde_json::Value, icons: serde_json::Value| {
            let config = serde_json::json!({
                "repos": [repo], "workspaces_dir": "", "command": "echo", "font": "",
                "panes": [], "logos": logos, "icons": icons
            });
            std::fs::write(dir.join("config/config.json"), config.to_string()).unwrap();
        };
        let mut reader = Reader::new(Some(&dir));
        write_config(serde_json::json!({}), serde_json::json!({}));
        assert_eq!(reader.read().logos[&repo], Logo::Svg(b"<svg/>".to_vec()), "the found one");
        write_config(serde_json::json!({}), serde_json::json!({ repo.to_str().unwrap(): "🛩" }));
        assert!(!reader.read().logos.contains_key(&repo), "his emoji beats a found picture");
        write_config(serde_json::json!({ repo.to_str().unwrap(): mine }), serde_json::json!({}));
        assert_eq!(reader.read().logos[&repo], Logo::Svg(b"<svg id='a'/>".to_vec()));
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&mine, "<svg id='b'/>").unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options().write(true).open(&mine).unwrap().set_modified(later).unwrap();
        assert_eq!(reader.read().logos[&repo], Logo::Svg(b"<svg id='b'/>".to_vec()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_profile_with_no_config_reads_as_empty() {
        let dir = std::env::temp_dir().join(format!("hangar-next-local-{}", std::process::id()));
        let mut reader = Reader::new(Some(&dir));
        assert_eq!(reader.read(), Local::default());
    }

    #[test]
    fn a_profile_reads_its_own_copy_of_a_transcript() {
        let dir = std::env::temp_dir().join(format!("hangar-next-copy-{}", std::process::id()));
        let copies = dir.join("claude/projects/copies");
        std::fs::create_dir_all(&copies).unwrap();
        std::fs::create_dir_all(dir.join("config")).unwrap();
        let id = "00000000-copy-test";
        std::fs::write(copies.join(format!("{id}.jsonl")), "").unwrap();
        let config = serde_json::json!({
            "repos": [], "workspaces_dir": "", "command": "echo", "font": "",
            "panes": [{ "id": "p1", "cwd": dir, "name": null, "claude_session": id }]
        });
        std::fs::write(dir.join("config/config.json"), config.to_string()).unwrap();
        let local = Reader::new(Some(&dir)).read();
        let extra = &local.sessions["p1"];
        assert_eq!(extra.claude_session.as_deref(), Some(id));
        assert_eq!(extra.transcript.as_deref(), Some(copies.join(format!("{id}.jsonl")).as_path()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
