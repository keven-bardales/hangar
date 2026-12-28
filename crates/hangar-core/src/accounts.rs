//! Which Claude account a session belongs to.
//!
//! The user runs two Claude accounts that belong to separate organisations, and a command an agent
//! runs must never show it sessions of the other one. `~/.claude-cli.sh` picks the account per
//! folder (`byPath`, then `byOrg` from the git remote, then `default`) and exports
//! `CLAUDE_CONFIG_DIR` for the real `claude` process, so an account is identified here by that
//! config folder. The rules below are the same ones the wrapper applies; keep them in step.
//!
//! GTK-free so the resolver and the filter are unit tested.

use crate::platform::process::{self, Processes};
use crate::platform::{self, Os};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// One Claude account, named by the config folder its `claude` process runs with.
///
/// Two spellings of one folder are one account: Windows ignores case, and Git Bash writes
/// `/c/Users` for `C:\Users`.
#[derive(Clone, Debug)]
pub struct Account(PathBuf);

impl Account {
    fn key(&self) -> String {
        platform::path_key(&self.0.to_string_lossy(), Os::CURRENT)
    }
}

impl PartialEq for Account {
    fn eq(&self, other: &Account) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Account {}

impl std::hash::Hash for Account {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

impl Account {
    /// The account a `CLAUDE_CONFIG_DIR` value stands for; empty or unset is the personal one,
    /// `~/.claude`, which is what Claude Code itself does.
    pub fn from_config_dir(value: Option<&str>, home: &Path) -> Account {
        let value = value.map(str::trim).unwrap_or_default();
        if value.is_empty() {
            return Account(home.join(".claude"));
        }
        Account(normalize(value, home))
    }

    pub fn dir(&self) -> &Path {
        &self.0
    }
}

fn normalize(value: &str, home: &Path) -> PathBuf {
    PathBuf::from(platform::normalize(value, &home.to_string_lossy(), Os::CURRENT))
}

/// `~/.claude-accounts.json`, as `~/.claude-cli.sh` reads it.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Rules {
    #[serde(default)]
    default: Option<String>,
    #[serde(default)]
    profiles: BTreeMap<String, String>,
    #[serde(default, rename = "byPath")]
    by_path: BTreeMap<String, String>,
    #[serde(default, rename = "byOrg")]
    by_org: BTreeMap<String, String>,
}

impl Rules {
    /// A missing or broken file means personal everywhere, the wrapper's own safe fallback.
    pub fn parse(text: &str) -> Rules {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn load(home: &Path) -> Rules {
        fs::read_to_string(home.join(".claude-accounts.json"))
            .map(|text| Rules::parse(&text))
            .unwrap_or_default()
    }

    fn default_profile(&self) -> String {
        self.default.clone().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| "personal".into())
    }

    /// The account a profile name launches with. An unknown profile, like `personal: ""`, is
    /// the personal account.
    pub fn profile_account(&self, profile: &str, home: &Path) -> Account {
        Account::from_config_dir(self.profiles.get(profile).map(String::as_str), home)
    }

    /// Whether `profile` is one of the file's profile names.
    pub fn has_profile(&self, profile: &str) -> bool {
        self.profiles.contains_key(profile)
    }

    /// The account of a profile the user named, refused with the file's profiles when it is
    /// not one of them.
    pub fn named_account(&self, profile: &str, home: &Path) -> Result<Account, String> {
        if self.has_profile(profile) {
            return Ok(self.profile_account(profile, home));
        }
        let known: Vec<&str> = self.profiles.keys().map(String::as_str).collect();
        Err(match known.is_empty() {
            true => format!(
                "no conozco la cuenta «{profile}»: ~/.claude-accounts.json no nombra ninguna"
            ),
            false => format!("no conozco la cuenta «{profile}». Cuentas: {}", known.join(", ")),
        })
    }

    /// The account a new session opens with when `caller` asks for `profile`: any known one for
    /// the user, only its own for an agent, so an agent never starts work on the other
    /// organisation's account. An agent is told no more than for a profile that does not
    /// exist, so the refusal names no other account.
    pub fn chosen_account(
        &self,
        profile: &str,
        caller: Option<&Account>,
        home: &Path,
    ) -> Result<Account, String> {
        let Some(caller) = caller else { return self.named_account(profile, home) };
        match self.has_profile(profile) && &self.profile_account(profile, home) == caller {
            true => Ok(caller.clone()),
            false => Err(format!("no conozco la cuenta «{profile}»")),
        }
    }

    /// The profile the folder rules give `folder`, when one of the file's profiles is that
    /// account.
    pub fn folder_profile(&self, folder: &Path, org: Option<&str>, home: &Path) -> Option<String> {
        self.profile_of(&self.for_folder(folder, org, home), home)
    }

    /// The profiles "Nuevo chat libre" offers, the personal account's first; empty when the
    /// file names fewer than two, since then there is nothing to choose.
    pub fn chat_choices(&self, home: &Path) -> Vec<String> {
        if self.profiles.len() < 2 {
            return Vec::new();
        }
        let personal = Account::from_config_dir(None, home);
        let mut names: Vec<String> = self.profiles.keys().cloned().collect();
        names.sort_by_key(|name| self.profile_account(name, home) != personal);
        names
    }

    /// The account and the chats folder of a free chat the user opened on `profile`, given
    /// the personal chats folder `base`; an unknown profile is refused rather than guessed.
    pub fn chat_place(
        &self,
        base: &Path,
        profile: &str,
        home: &Path,
    ) -> Result<(Account, PathBuf), String> {
        if !self.has_profile(profile) {
            return Err(format!("no conozco la cuenta «{profile}» de ~/.claude-accounts.json"));
        }
        let account = self.profile_account(profile, home);
        let dir = self.chats_dir(base, &account, home);
        Ok((account, dir))
    }

    /// The account whose chats folder holds the free chat `folder`, given the personal chats
    /// folder `base`; none for a folder outside every chats folder.
    pub fn chat_account(&self, base: &Path, folder: &Path, home: &Path) -> Option<Account> {
        let parent = folder.parent()?;
        let key = |path: &Path| platform::path_key(&path.to_string_lossy(), Os::CURRENT);
        self.profiles
            .keys()
            .map(|profile| self.profile_account(profile, home))
            .find(|account| key(&self.chats_dir(base, account, home)) == key(parent))
    }

    /// Where the free chats of `account` live, given the personal chats folder `base`:
    /// `base` itself for the personal account, `<base>-<profile>` for another.
    pub fn chats_dir(&self, base: &Path, account: &Account, home: &Path) -> PathBuf {
        if account == &Account::from_config_dir(None, home) {
            return base.to_path_buf();
        }
        let profile = self.profile_of(account, home).or_else(|| {
            account.dir().file_name().map(|n| n.to_string_lossy().trim_start_matches('.').into())
        });
        crate::chats::dir_for(base, profile.as_deref())
    }

    /// Every Claude Code config folder the file names: the personal one first, then each
    /// profile's, once each.
    pub fn config_dirs(&self, home: &Path) -> Vec<PathBuf> {
        let mut found = vec![Account::from_config_dir(None, home)];
        for dir in self.profiles.values() {
            let account = Account::from_config_dir(Some(dir), home);
            if !found.contains(&account) {
                found.push(account);
            }
        }
        found.into_iter().map(|account| account.0).collect()
    }

    /// The profile name the wrapper's `Account?` question accepts for an account.
    pub fn profile_of(&self, account: &Account, home: &Path) -> Option<String> {
        self.profiles.keys().find(|name| &self.profile_account(name, home) == account).cloned()
    }

    /// The account the wrapper picks for a folder: the longest `byPath` prefix, then the git
    /// remote's owner in `byOrg` (case-insensitive), then `default`.
    pub fn for_folder(&self, folder: &Path, org: Option<&str>, home: &Path) -> Account {
        let best = self
            .by_path
            .iter()
            .map(|(base, profile)| (normalize(base, home), profile))
            .filter(|(base, _)| {
                platform::is_under(&folder.to_string_lossy(), &base.to_string_lossy(), Os::CURRENT)
            })
            .max_by_key(|(base, _)| base.as_os_str().len());
        if let Some((_, profile)) = best {
            return self.profile_account(profile, home);
        }
        if let Some(org) = org {
            let found = self
                .by_org
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(org))
                .map(|(_, profile)| profile);
            if let Some(profile) = found {
                return self.profile_account(profile, home);
            }
        }
        self.profile_account(&self.default_profile(), home)
    }
}

/// The Claude Code config folders of this machine, where transcripts, skills and commands are
/// looked for. Read once: a profile added to `~/.claude-accounts.json` is seen after a restart.
pub fn config_dirs() -> &'static [PathBuf] {
    static DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    DIRS.get_or_init(|| {
        let home = crate::config::home();
        Rules::load(&home).config_dirs(&home)
    })
}

/// The owner in a git remote URL, the second-to-last path segment, as the wrapper takes it:
/// `git@github.com:Org/repo.git` and `https://github.com/Org/repo` both give `Org`.
pub fn org_from_remote(url: &str) -> Option<String> {
    let clean = url.trim().trim_end_matches(".git").replace(':', "/");
    let segments: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
    (segments.len() >= 2).then(|| segments[segments.len() - 2].to_string())
}

/// The profile the folder rules give each of `folders` that has one, by running git for each
/// remote: for a thread, never the window's.
pub fn folder_profiles(folders: Vec<PathBuf>) -> HashMap<PathBuf, String> {
    let home = crate::config::home();
    let rules = Rules::load(&home);
    folders
        .into_iter()
        .filter_map(|folder| {
            let profile = rules.folder_profile(&folder, remote_org(&folder).as_deref(), &home)?;
            Some((folder, profile))
        })
        .collect()
}

/// The owner of a folder's `origin`, by running git.
pub fn remote_org(folder: &Path) -> Option<String> {
    let output = crate::platform::command("git")
        .arg("-C")
        .arg(folder)
        .args(["config", "--get", "remote.origin.url"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    org_from_remote(&String::from_utf8_lossy(&output.stdout))
}

/// The pane id and config folder a process environment carries, from `/proc/<pid>/environ`.
pub fn read_environ(bytes: &[u8]) -> (Option<String>, Option<String>) {
    let (mut pane, mut dir) = (None, None);
    for entry in bytes.split(|b| *b == 0) {
        let entry = String::from_utf8_lossy(entry);
        if let Some(value) = entry.strip_prefix("HANGAR_PANE_ID=") {
            pane = Some(value.to_string());
        } else if let Some(value) = entry.strip_prefix("CLAUDE_CONFIG_DIR=") {
            dir = Some(value.to_string());
        }
    }
    (pane, dir)
}

/// The account of every running `claude` process inside a Hangar pane, by pane id.
///
/// This is the account the session really uses, the answer to the wrapper's question
/// included, so it wins over the folder rules whenever the agent is running.
pub fn live_accounts(home: &Path) -> HashMap<String, Account> {
    live_accounts_in(&process::system(), home)
}

pub fn live_accounts_in(processes: &impl Processes, home: &Path) -> HashMap<String, Account> {
    let mut found = HashMap::new();
    for process in processes.all().into_iter().filter(|p| p.name == "claude") {
        let Some(environ) = processes.environ(process.pid) else { continue };
        if let (Some(pane), dir) = read_environ(&environ) {
            found.insert(pane, Account::from_config_dir(dir.as_deref(), home));
        }
    }
    found
}

/// Where Hangar remembers the account a session was launched with, when it chose one itself.
pub fn recorded_dir() -> PathBuf {
    crate::config::state_dir().join("control/accounts")
}

pub fn record(pane: &str, account: &Account) -> std::io::Result<()> {
    let dir = recorded_dir();
    fs::create_dir_all(&dir)?;
    fs::write(dir.join(pane), account.dir().display().to_string())
}

/// The account Hangar recorded for a session when it launched it, if it recorded one.
pub fn recorded_account(recorded: &Path, pane: &str, home: &Path) -> Option<Account> {
    let dir = fs::read_to_string(recorded.join(pane)).ok()?;
    Some(Account::from_config_dir(Some(dir.trim()), home))
}

/// How the `claude` wrapper in a pane picks its account when the pane starts.
///
/// The wrapper asks `Account?` before Claude Code starts. Anything typed at the pane before
/// that question is answered is read as the answer, so a session Hangar starts for an agent
/// never shows the question: it is told the account up front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pin {
    /// The wrapper asks, as in any terminal. Only for sessions the user is looking at.
    Ask,
    /// The folder's account, without asking: what Enter on the question picks.
    Folder,
    /// This account, whatever the folder rules say.
    Account(Account),
}

impl Pin {
    /// The pin for a profile name of `~/.claude-accounts.json`; empty or unknown is the
    /// folder's account.
    pub fn for_profile(rules: &Rules, profile: &str, home: &Path) -> Pin {
        match rules.profiles.contains_key(profile) {
            true => Pin::Account(rules.profile_account(profile, home)),
            false => Pin::Folder,
        }
    }

    /// Shell text to run before the pane's command and after it.
    ///
    /// `Account` replaces the wrapper for this one command with what the wrapper itself runs
    /// once it has an answer (`_cc_exec` in `~/.bashrc`): the real `claude` at lower CPU
    /// priority with that config folder. The shell the pane falls back to is a new `bash -i`,
    /// which reads `~/.bashrc` again and gets the wrapper back. `Folder` exports the wrapper's
    /// own skip switch, and drops it before that shell so the user's next `claude` asks again.
    ///
    /// Git Bash may come without `nice`, so there the priority is left alone.
    pub fn shell(&self, home: &Path, os: Os) -> (String, String) {
        match self {
            Pin::Ask => (String::new(), String::new()),
            Pin::Folder => {
                ("export CLAUDE_ACCOUNT_YES=1; ".into(), "unset CLAUDE_ACCOUNT_YES; ".into())
            }
            Pin::Account(account) => {
                let config = match account == &Account::from_config_dir(None, home) {
                    true => "unset CLAUDE_CONFIG_DIR".to_string(),
                    false => format!(
                        "export CLAUDE_CONFIG_DIR={}; mkdir -p \"$CLAUDE_CONFIG_DIR\"",
                        shell_quote(&account.dir().to_string_lossy())
                    ),
                };
                let run = match os {
                    Os::Unix => "command nice -n 10 claude",
                    Os::Windows => "command claude",
                };
                // Without the wrapper, a `claude` typed later takes what the shell left behind has.
                let after = match os {
                    Os::Unix => String::new(),
                    Os::Windows => format!("{config}; "),
                };
                (format!("claude() {{ ( {config}; {run} \"$@\" ); }}; "), after)
            }
        }
    }

    /// The same for Windows PowerShell, where there is no wrapper to ask: the pin is always an
    /// account, and it stays set for the shell left behind.
    pub fn powershell(&self, home: &Path) -> String {
        match self {
            Pin::Account(account) if account != &Account::from_config_dir(None, home) => format!(
                "$env:CLAUDE_CONFIG_DIR = {}; ",
                platform::powershell_quote(&account.dir().to_string_lossy())
            ),
            _ => "Remove-Item Env:CLAUDE_CONFIG_DIR -ErrorAction SilentlyContinue; ".into(),
        }
    }

    /// The pin a session really starts with.
    ///
    /// On Windows it is always an account. The wrapper there can be missing, not sourced, without
    /// `jq`, or comparing `/c/work` with a rule written `C:\work`, and each of those starts a work
    /// folder as personal. Hangar's own rules decide instead, so work and personal never cross.
    pub fn safe(self, os: Os, folder: impl Fn() -> Account) -> Pin {
        match self {
            Pin::Ask | Pin::Folder if os == Os::Windows => Pin::Account(folder()),
            pin => pin,
        }
    }
}

/// `text` as one single-quoted shell word.
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Works out the account of any session: its running `claude` process first, then the account
/// Hangar recorded when it launched it, then the folder rules.
pub struct Resolver {
    pub home: PathBuf,
    pub rules: Rules,
    pub live: HashMap<String, Account>,
    pub recorded: PathBuf,
    orgs: std::cell::RefCell<HashMap<PathBuf, Option<String>>>,
    org_of: fn(&Path) -> Option<String>,
}

impl Resolver {
    /// The real machine: the rules file, `/proc` and git.
    pub fn system() -> Resolver {
        let home = crate::config::home();
        Resolver {
            rules: Rules::load(&home),
            live: live_accounts(&home),
            recorded: recorded_dir(),
            home,
            orgs: Default::default(),
            org_of: remote_org,
        }
    }

    #[cfg(test)]
    pub fn fixed(
        home: &Path,
        rules: Rules,
        live: HashMap<String, Account>,
        recorded: &Path,
    ) -> Self {
        fn no_org(_: &Path) -> Option<String> {
            None
        }
        Resolver {
            home: home.to_path_buf(),
            rules,
            live,
            recorded: recorded.to_path_buf(),
            orgs: Default::default(),
            org_of: no_org,
        }
    }

    pub fn for_folder(&self, folder: &Path) -> Account {
        let org = self
            .orgs
            .borrow_mut()
            .entry(folder.to_path_buf())
            .or_insert_with(|| (self.org_of)(folder))
            .clone();
        self.rules.for_folder(folder, org.as_deref(), &self.home)
    }

    /// Where the free chats of `account` live, given the personal chats folder `base`.
    pub fn chats_dir(&self, base: &Path, account: &Account) -> PathBuf {
        self.rules.chats_dir(base, account, &self.home)
    }

    /// Whether `caller` may open a session in `folder`: a free chat only in its own chats folder,
    /// anything else when the wrapper would give it the caller's account.
    pub fn may_open(&self, caller: &Account, folder: &Path, chats_base: &Path) -> bool {
        if crate::chats::is_any_chat(chats_base, folder) {
            return crate::chats::is_chat(&self.chats_dir(chats_base, caller), folder);
        }
        &self.for_folder(folder) == caller
    }

    /// [`Resolver::may_open`] for a session `caller` opens on the account `chosen`, already
    /// checked to be its own: then any folder, since the session runs on that account whatever
    /// the folder rules say.
    pub fn may_open_as(
        &self,
        caller: &Account,
        chosen: Option<&Account>,
        folder: &Path,
        chats_base: &Path,
    ) -> bool {
        match chosen {
            Some(chosen) => chosen == caller,
            None => self.may_open(caller, folder, chats_base),
        }
    }

    pub fn account_of(&self, pane: &str, folder: &Path) -> Account {
        if let Some(account) = self.live.get(pane) {
            return account.clone();
        }
        if let Ok(text) = fs::read_to_string(self.recorded.join(pane)) {
            return Account::from_config_dir(Some(text.trim()), &self.home);
        }
        self.for_folder(folder)
    }
}

/// An agent running a command: the account and pane of the `claude` process above it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub account: Account,
    pub pane: Option<String>,
}

/// How far up the process tree to look for `claude` before giving up.
const MAX_ANCESTORS: usize = 64;

/// Who runs a command, from the tree of `processes` starting at `pid`.
///
/// A command with a `claude` process among its ancestors is that agent's, and its account is
/// the `CLAUDE_CONFIG_DIR` that process started with, which nothing typed on the command line
/// can change. `claudecode` (`CLAUDECODE=1`) marks an agent whose `claude` was not found; its
/// account then comes from `config_dir`. Anything else is the user, who sees every session.
pub fn agent_caller(
    processes: &impl Processes,
    pid: u32,
    claudecode: bool,
    config_dir: Option<&str>,
    home: &Path,
) -> Option<Agent> {
    let mut current = pid;
    for _ in 0..MAX_ANCESTORS {
        if current <= 1 {
            break;
        }
        let Some(process) = processes.one(current) else { break };
        if process.name == "claude" {
            let environ = processes.environ(current).unwrap_or_default();
            let (pane, config) = read_environ(&environ);
            return Some(Agent {
                account: Account::from_config_dir(config.as_deref(), home),
                pane: pane.filter(|p| !p.is_empty()),
            });
        }
        // Windows keeps the pid of a parent that ended, and may have given it to this process.
        if process.parent == current {
            break;
        }
        current = process.parent;
    }
    claudecode.then(|| Agent { account: Account::from_config_dir(config_dir, home), pane: None })
}

/// Programs that run Hangar's panes. The process right below the topmost of them is a pane's
/// own shell, started with that pane's `HANGAR_PANE_ID`.
const HOSTS: [&str; 3] = ["hangard", "hangar-next", "hangar"];

/// Programs a person types commands into. A command whose only ancestors inside the pane are
/// these was typed by the user; any other program among them ran it for itself.
const SHELLS: [&str; 12] = [
    "bash",
    "sh",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "tcsh",
    "nu",
    "pwsh",
    "powershell",
    "cmd",
    "login",
];

/// The pane whose agent runs `pid`, for agents Hangar cannot recognize by name: Codex, Gemini,
/// OpenCode and the rest, often running as `node`.
///
/// The pane is the `HANGAR_PANE_ID` the pane's own shell started with, the process right below
/// the topmost Hangar host, so a variable set on the way down cannot name another pane, and a
/// copy of a host's program started inside the pane counts as one more program, not a host.
/// It is an agent's pane when any process between the command and that shell is not a shell.
///
/// `own_pane` is the `HANGAR_PANE_ID` this process inherited. A tree that cannot be read, or
/// that reaches no host, is no pane when it is unset. When it is set, the command was started
/// inside that pane and then cut off from it (`setsid`, `nohup` after the shell ended,
/// `cmd /c start`), so it counts as that pane's agent: guessing the user would hand it his rights.
pub fn pane_agent(processes: &impl Processes, pid: u32, own_pane: Option<&str>) -> Option<String> {
    let cut_off = || own_pane.filter(|p| crate::control::is_safe_id(p)).map(str::to_string);
    let Some(me) = processes.one(pid) else { return cut_off() };
    let mut chain: Vec<process::Process> = Vec::new();
    let mut root = None;
    let mut current = me.parent;
    for _ in 0..MAX_ANCESTORS {
        if current <= 1 {
            break;
        }
        let Some(process) = processes.one(current) else { break };
        if HOSTS.contains(&process.name.as_str()) {
            root = Some(chain.len());
        }
        let parent = process.parent;
        chain.push(process);
        // Windows keeps the pid of a parent that ended, and may have given it to this process.
        if parent == current {
            break;
        }
        current = parent;
    }
    let Some(root) = root else { return cut_off() };
    let inside = &chain[..root];
    let shell = inside.last()?;
    let (pane, _) = read_environ(&processes.environ(shell.pid)?);
    let pane = pane.filter(|p| !p.is_empty())?;
    inside.iter().any(|p| !SHELLS.contains(&p.name.as_str())).then_some(pane)
}

/// Programs that may run in a pane without being its agent: shells, the `hangar` command
/// itself and Windows' console hosts.
const NOT_AN_AGENT: &[&str] = &["hangar", "conhost", "openconsole"];

/// Whether the agent of a pane whose terminal runs `root` is still running: some process in
/// that tree is neither a shell nor the `hangar` command. Once the agent exits, the shell left
/// behind is the user's. A pane with no running terminal, or a tree that cannot be read, counts
/// as still running the agent, so an unknown state never hands out the user's rights.
pub fn pane_agent_running(processes: &impl Processes, root: Option<u32>) -> bool {
    let Some(root) = root else { return true };
    let all = processes.all();
    if !all.iter().any(|p| p.pid == root) {
        return true;
    }
    let mut tree = vec![root];
    let mut at = 0;
    while at < tree.len() {
        let parent = tree[at];
        tree.extend(all.iter().filter(|p| p.parent == parent && p.pid != parent).map(|p| p.pid));
        at += 1;
        if tree.len() > 4096 {
            return true;
        }
    }
    all.iter().filter(|p| tree.contains(&p.pid)).any(|p| {
        // Windows reports some names in another case than the program file has.
        let name = p.name.to_ascii_lowercase();
        !SHELLS.contains(&name.as_str()) && !NOT_AN_AGENT.contains(&name.as_str())
    })
}

/// The agent running this process, or `None` when the user runs it.
pub fn current_agent(home: &Path) -> Option<Agent> {
    current_agent_with(home, |pane| {
        let folder = std::env::current_dir().unwrap_or_default();
        Resolver::system().account_of(pane, &folder)
    })
}

/// [`current_agent`], with `pane_account` giving the account of a pane whose agent is not
/// Claude Code: the one Hangar recorded for it, else its folder's.
pub fn current_agent_with(home: &Path, pane_account: impl Fn(&str) -> Account) -> Option<Agent> {
    let claudecode = std::env::var("CLAUDECODE").is_ok_and(|v| v.trim() == "1");
    let config_dir = std::env::var("CLAUDE_CONFIG_DIR").ok();
    let processes = process::system();
    let pid = std::process::id();
    agent_caller(&processes, pid, claudecode, config_dir.as_deref(), home).or_else(|| {
        let own = std::env::var("HANGAR_PANE_ID").ok();
        let pane = pane_agent(&processes, pid, own.as_deref())?;
        Some(Agent { account: pane_account(&pane), pane: Some(pane) })
    })
}

/// Keeps only the items the caller may see: all of them for the user, the same account otherwise.
pub fn visible<T>(
    items: Vec<T>,
    caller: Option<&Account>,
    account_of: impl Fn(&T) -> Account,
) -> Vec<T> {
    match caller {
        None => items,
        Some(caller) => items.into_iter().filter(|item| &account_of(item) == caller).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::process::{ProcDir, parse_stat};

    const RULES: &str = r#"{
        "default": "personal",
        "profiles": { "personal": "", "work": "/h/.claude-work" },
        "byPath": { "~/code/client": "work", "~/code/client/mine": "personal" },
        "byOrg": { "AcmeVentures": "work" }
    }"#;

    fn home() -> PathBuf {
        PathBuf::from("/h")
    }

    fn personal() -> Account {
        Account(PathBuf::from("/h/.claude"))
    }

    fn work() -> Account {
        Account(PathBuf::from("/h/.claude-work"))
    }

    #[test]
    fn empty_or_unset_config_dir_is_personal() {
        assert_eq!(Account::from_config_dir(None, &home()), personal());
        assert_eq!(Account::from_config_dir(Some(""), &home()), personal());
        assert_eq!(Account::from_config_dir(Some("~/.claude/"), &home()), personal());
        assert_eq!(Account::from_config_dir(Some("/h/.claude-work"), &home()), work());
    }

    #[test]
    fn folder_takes_the_longest_path_rule_first() {
        let rules = Rules::parse(RULES);
        assert_eq!(rules.for_folder(Path::new("/h/code/client/app"), None, &home()), work());
        assert_eq!(rules.for_folder(Path::new("/h/code/client/mine/x"), None, &home()), personal());
        // A path rule beats the org of the remote.
        let org = Some("AcmeVentures");
        assert_eq!(rules.for_folder(Path::new("/h/code/client/mine"), org, &home()), personal());
        // A sibling whose name only starts the same is not inside the rule.
        assert_eq!(rules.for_folder(Path::new("/h/code/clientele"), None, &home()), personal());
    }

    #[test]
    fn folder_falls_back_to_the_org_then_the_default() {
        let rules = Rules::parse(RULES);
        let other = Path::new("/h/orca/repo");
        assert_eq!(rules.for_folder(other, Some("acmeventures"), &home()), work());
        assert_eq!(rules.for_folder(other, Some("someone"), &home()), personal());
        assert_eq!(rules.for_folder(other, None, &home()), personal());
        let work_default =
            Rules::parse(r#"{"default":"work","profiles":{"work":"~/.claude-work"}}"#);
        assert_eq!(work_default.for_folder(other, None, &home()), work());
    }

    #[test]
    fn the_config_folders_are_the_personal_one_then_each_profiles_once() {
        let rules = Rules::parse(
            r#"{"profiles": {"personal": "", "acme": "~/.claude-acme", "same": "/h/.claude-acme/"}}"#,
        );
        let dirs = rules.config_dirs(&home());
        assert_eq!(dirs, [PathBuf::from("/h/.claude"), PathBuf::from("/h/.claude-acme")]);
        // No rules file: the personal folder alone.
        assert_eq!(Rules::parse("not json").config_dirs(&home()), [PathBuf::from("/h/.claude")]);
    }

    #[test]
    fn missing_or_broken_rules_are_personal() {
        let rules = Rules::parse("not json");
        assert_eq!(rules.for_folder(Path::new("/h/x"), Some("AcmeVentures"), &home()), personal());
    }

    #[test]
    fn profile_names_answer_the_wrappers_question() {
        let rules = Rules::parse(RULES);
        assert_eq!(rules.profile_of(&work(), &home()).as_deref(), Some("work"));
        assert_eq!(rules.profile_of(&personal(), &home()).as_deref(), Some("personal"));
    }

    #[test]
    fn org_is_the_owner_segment_of_the_remote() {
        assert_eq!(org_from_remote("git@github.com:Org/repo.git\n").as_deref(), Some("Org"));
        assert_eq!(org_from_remote("https://github.com/Org/repo").as_deref(), Some("Org"));
        assert_eq!(org_from_remote("repo"), None);
    }

    #[test]
    fn on_windows_the_folder_account_is_always_pinned() {
        for pin in [Pin::Ask, Pin::Folder] {
            assert_eq!(pin.clone().safe(Os::Unix, work), pin);
            assert_eq!(pin.safe(Os::Windows, work), Pin::Account(work()));
        }
        let chosen = Pin::Account(personal());
        assert_eq!(chosen.clone().safe(Os::Windows, work), chosen);
    }

    #[test]
    fn each_shell_is_given_exactly_one_account() {
        let (before, after) = Pin::Account(work()).shell(&home(), Os::Windows);
        assert!(after.starts_with("export CLAUDE_CONFIG_DIR='/h/.claude-work'"));
        assert!(before.contains("export CLAUDE_CONFIG_DIR='/h/.claude-work'"));
        assert!(before.contains("command claude \"$@\"") && !before.contains("nice"));
        assert_eq!(
            Pin::Account(work()).powershell(&home()),
            "$env:CLAUDE_CONFIG_DIR = '/h/.claude-work'; "
        );
        let personal = Pin::Account(personal()).powershell(&home());
        assert!(personal.starts_with("Remove-Item Env:CLAUDE_CONFIG_DIR"));
    }

    #[test]
    fn running_agents_give_their_account_by_pane() {
        struct Fake;
        impl Processes for Fake {
            fn all(&self) -> Vec<process::Process> {
                [(1, "claude"), (2, "claude"), (3, "bash")]
                    .map(|(pid, name)| process::Process { pid, parent: 0, name: name.into() })
                    .into()
            }
            fn one(&self, _: u32) -> Option<process::Process> {
                None
            }
            fn environ(&self, pid: u32) -> Option<Vec<u8>> {
                Some(match pid {
                    1 => b"HANGAR_PANE_ID=a\0CLAUDE_CONFIG_DIR=/h/.claude-work\0".to_vec(),
                    2 => b"HANGAR_PANE_ID=b\0".to_vec(),
                    _ => b"HANGAR_PANE_ID=c\0".to_vec(),
                })
            }
        }
        let live = live_accounts_in(&Fake, &home());
        assert_eq!(live.get("a"), Some(&work()));
        assert_eq!(live.get("b"), Some(&personal()));
        assert_eq!(live.get("c"), None);
    }

    #[test]
    fn environ_gives_the_pane_and_the_config_dir() {
        let bytes = b"PATH=/bin\0HANGAR_PANE_ID=abc\0CLAUDE_CONFIG_DIR=/h/.claude-work\0";
        let (pane, dir) = read_environ(bytes);
        assert_eq!(pane.as_deref(), Some("abc"));
        assert_eq!(dir.as_deref(), Some("/h/.claude-work"));
        assert_eq!(read_environ(b"PATH=/bin\0"), (None, None));
    }

    #[test]
    fn a_running_agent_wins_over_the_record_and_the_folder() {
        let scratch = std::env::temp_dir().join(format!("hangar-accounts-{}", std::process::id()));
        fs::create_dir_all(&scratch).unwrap();
        fs::write(scratch.join("recorded"), "/h/.claude-work").unwrap();
        let live = HashMap::from([("live".to_string(), work())]);
        let resolver = Resolver::fixed(&home(), Rules::parse(RULES), live, &scratch);
        let plain = Path::new("/h/orca/repo");
        assert_eq!(resolver.account_of("live", plain), work());
        assert_eq!(resolver.account_of("recorded", plain), work());
        assert_eq!(resolver.account_of("asleep", plain), personal());
        assert_eq!(resolver.account_of("asleep", Path::new("/h/code/client")), work());
        fs::remove_dir_all(&scratch).unwrap();
    }

    /// A fake `/proc` with one directory per `(pid, name, parent, environ)`.
    fn fake_proc(tag: &str, procs: &[(u32, &str, u32, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("hangar-proc-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (pid, name, parent, environ) in procs {
            let dir = root.join(pid.to_string());
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("stat"), format!("{pid} ({name}) S {parent} 1 1 0 -1")).unwrap();
            fs::write(dir.join("environ"), environ.replace(' ', "\0")).unwrap();
        }
        root
    }

    #[test]
    fn a_woken_session_gets_the_account_it_was_opened_with() {
        let scratch = std::env::temp_dir().join(format!("hangar-recorded-{}", std::process::id()));
        fs::create_dir_all(&scratch).unwrap();
        fs::write(scratch.join("chat"), "/h/.claude-work\n").unwrap();
        fs::write(scratch.join("mine"), "/h/.claude").unwrap();
        assert_eq!(recorded_account(&scratch, "chat", &home()), Some(work()));
        assert_eq!(recorded_account(&scratch, "mine", &home()), Some(personal()));
        assert_eq!(recorded_account(&scratch, "unknown", &home()), None);
        fs::remove_dir_all(&scratch).unwrap();
    }

    #[test]
    fn a_profile_name_pins_its_account_and_anything_else_the_folders() {
        let rules = Rules::parse(RULES);
        assert_eq!(Pin::for_profile(&rules, "work", &home()), Pin::Account(work()));
        assert_eq!(Pin::for_profile(&rules, "personal", &home()), Pin::Account(personal()));
        assert_eq!(Pin::for_profile(&rules, "", &home()), Pin::Folder);
        assert_eq!(Pin::for_profile(&rules, "gone", &home()), Pin::Folder);
    }

    #[test]
    fn a_pinned_session_starts_claude_without_the_question() {
        assert_eq!(Pin::Ask.shell(&home(), Os::Unix), (String::new(), String::new()));

        // The wrapper's own switch, gone again before the shell the user is left with.
        let (before, after) = Pin::Folder.shell(&home(), Os::Unix);
        assert_eq!(before, "export CLAUDE_ACCOUNT_YES=1; ");
        assert_eq!(after, "unset CLAUDE_ACCOUNT_YES; ");

        let (before, after) = Pin::Account(work()).shell(&home(), Os::Unix);
        assert_eq!(
            before,
            "claude() { ( export CLAUDE_CONFIG_DIR='/h/.claude-work'; \
             mkdir -p \"$CLAUDE_CONFIG_DIR\"; command nice -n 10 claude \"$@\" ); }; "
        );
        assert!(after.is_empty());

        // The personal account is Claude Code's default folder, so the variable goes.
        let (before, _) = Pin::Account(personal()).shell(&home(), Os::Unix);
        assert_eq!(
            before,
            "claude() { ( unset CLAUDE_CONFIG_DIR; command nice -n 10 claude \"$@\" ); }; "
        );
    }

    #[test]
    fn a_config_folder_with_a_quote_stays_one_shell_word() {
        assert_eq!(shell_quote("/h/it's"), "'/h/it'\\''s'");
    }

    #[test]
    fn free_chats_of_each_account_live_in_its_own_folder() {
        let resolver = Resolver::fixed(&home(), Rules::parse(RULES), HashMap::new(), &home());
        let base = Path::new("/h/hangar-chats");
        assert_eq!(resolver.chats_dir(base, &personal()), base);
        assert_eq!(resolver.chats_dir(base, &work()), Path::new("/h/hangar-chats-work"));
        let other = Account(PathBuf::from("/h/.claude-labs"));
        assert_eq!(resolver.chats_dir(base, &other), Path::new("/h/hangar-chats-claude-labs"));
    }

    #[test]
    fn an_unknown_account_is_refused_with_the_known_ones() {
        let rules = Rules::parse(RULES);
        assert_eq!(rules.named_account("work", &home()), Ok(work()));
        let refused = rules.named_account("labs", &home()).unwrap_err();
        assert_eq!(refused, "no conozco la cuenta «labs». Cuentas: personal, work");
        let none = Rules::default().named_account("work", &home()).unwrap_err();
        assert!(none.contains("no nombra ninguna"), "{none}");
    }

    #[test]
    fn a_person_may_choose_any_known_account() {
        let rules = Rules::parse(RULES);
        assert_eq!(rules.chosen_account("work", None, &home()), Ok(work()));
        assert_eq!(rules.chosen_account("personal", None, &home()), Ok(personal()));
        assert!(rules.chosen_account("labs", None, &home()).is_err());
    }

    #[test]
    fn an_agent_may_choose_only_its_own_account() {
        let rules = Rules::parse(RULES);
        assert_eq!(rules.chosen_account("personal", Some(&personal()), &home()), Ok(personal()));
        let refused = rules.chosen_account("work", Some(&personal()), &home()).unwrap_err();
        let unknown = rules.chosen_account("labs", Some(&personal()), &home()).unwrap_err();
        // The other account is refused like one that does not exist, naming no other.
        assert_eq!(refused, "no conozco la cuenta «work»");
        assert_eq!(unknown, "no conozco la cuenta «labs»");
    }

    #[test]
    fn an_agent_on_its_own_account_may_open_a_folder_of_the_other_one() {
        let resolver = Resolver::fixed(&home(), Rules::parse(RULES), HashMap::new(), &home());
        let base = Path::new("/h/hangar-chats");
        let client = Path::new("/h/code/client/app");
        assert!(resolver.may_open_as(&personal(), Some(&personal()), client, base));
        assert!(!resolver.may_open_as(&personal(), Some(&work()), client, base));
        // Without a chosen account the folder rules decide, as before.
        assert!(!resolver.may_open_as(&personal(), None, client, base));
        assert!(resolver.may_open_as(&work(), None, client, base));
        assert!(resolver.may_open_as(&personal(), None, Path::new("/h/code/mine"), base));
    }

    #[test]
    fn a_folder_s_profile_is_the_one_its_rules_give() {
        let rules = Rules::parse(RULES);
        let profile = |path: &str| rules.folder_profile(Path::new(path), None, &home());
        assert_eq!(profile("/h/code/client/app").as_deref(), Some("work"));
        assert_eq!(profile("/h/code/other").as_deref(), Some("personal"));
    }

    #[test]
    fn a_new_free_chat_offers_the_personal_account_first() {
        let rules = Rules::parse(
            r#"{ "default": "work", "profiles": { "aa": "/h/.claude-aa", "personal": "", "work": "/h/.claude-work" } }"#,
        );
        assert_eq!(rules.chat_choices(&home()), ["personal", "aa", "work"]);
        let one = Rules::parse(r#"{ "profiles": { "personal": "" } }"#);
        assert!(one.chat_choices(&home()).is_empty());
        assert!(Rules::default().chat_choices(&home()).is_empty());
    }

    #[test]
    fn a_free_chat_of_an_account_lives_in_that_account_s_chats_folder() {
        let rules = Rules::parse(RULES);
        let base = Path::new("/h/hangar-chats");
        assert_eq!(rules.chat_place(base, "personal", &home()), Ok((personal(), base.into())));
        assert_eq!(
            rules.chat_place(base, "work", &home()),
            Ok((work(), PathBuf::from("/h/hangar-chats-work")))
        );
        assert!(rules.chat_place(base, "labs", &home()).is_err());
        let chat = |path: &str| rules.chat_account(base, Path::new(path), &home());
        assert_eq!(chat("/h/hangar-chats-work/plan"), Some(work()));
        assert_eq!(chat("/h/hangar-chats/plan"), Some(personal()));
        assert_eq!(chat("/h/code/plan"), None);
    }

    #[test]
    fn stat_gives_the_name_and_the_parent_even_with_odd_names() {
        assert_eq!(parse_stat("42 (claude) S 7 1 1"), Some(("claude".into(), 7)));
        assert_eq!(parse_stat("42 (a (b) c) R 9 1"), Some(("a (b) c".into(), 9)));
        assert_eq!(parse_stat("garbage"), None);
    }

    #[test]
    fn a_claude_ancestor_makes_the_caller_an_agent_of_its_account() {
        let proc = fake_proc(
            "agent",
            &[
                (100, "hangar", 90, "CLAUDE_CONFIG_DIR= HANGAR_PANE_ID=fake"),
                (90, "bash", 80, ""),
                (80, "claude", 70, "HANGAR_PANE_ID=p1 CLAUDE_CONFIG_DIR=/h/.claude-work"),
                (70, "bash", 1, ""),
            ],
        );
        // What the command line sets for the hangar process itself changes nothing.
        let agent = agent_caller(&ProcDir(&proc), 100, false, Some(""), &home()).unwrap();
        assert_eq!(agent, Agent { account: work(), pane: Some("p1".into()) });
        fs::remove_dir_all(&proc).unwrap();
    }

    #[test]
    fn a_claude_without_a_config_dir_is_personal() {
        let proc = fake_proc("personal", &[(100, "hangar", 80, ""), (80, "claude", 1, "")]);
        let agent =
            agent_caller(&ProcDir(&proc), 100, false, Some("/h/.claude-work"), &home()).unwrap();
        assert_eq!(agent.account, personal());
        fs::remove_dir_all(&proc).unwrap();
    }

    #[test]
    fn no_claude_above_is_the_user_unless_claudecode_says_agent() {
        let proc = fake_proc("user", &[(100, "hangar", 90, ""), (90, "bash", 1, "")]);
        assert_eq!(
            agent_caller(&ProcDir(&proc), 100, false, Some("/h/.claude-work"), &home()),
            None
        );
        let agent =
            agent_caller(&ProcDir(&proc), 100, true, Some("/h/.claude-work"), &home()).unwrap();
        assert_eq!(agent, Agent { account: work(), pane: None });
        // A tree that cannot be read is the user too, never a crash.
        assert_eq!(
            agent_caller(&ProcDir(Path::new("/nonexistent")), 100, false, None, &home()),
            None
        );
        fs::remove_dir_all(&proc).unwrap();
    }

    #[test]
    fn any_program_between_a_command_and_its_pane_shell_makes_it_that_pane_s_agent() {
        let proc = fake_proc(
            "pane-agent",
            &[
                (100, "hangar", 90, "HANGAR_PANE_ID=p1"),
                (90, "bash", 80, "HANGAR_PANE_ID=p1"),
                (80, "node", 70, "HANGAR_PANE_ID=p1"),
                (70, "bash", 60, "HANGAR_PANE_ID=p1"),
                (60, "hangard", 1, ""),
            ],
        );
        assert_eq!(pane_agent(&ProcDir(&proc), 100, Some("p1")).as_deref(), Some("p1"));
        fs::remove_dir_all(&proc).unwrap();
    }

    #[test]
    fn a_command_typed_in_a_pane_s_shell_is_the_user_s() {
        let proc = fake_proc(
            "pane-user",
            &[
                (100, "hangar", 90, "HANGAR_PANE_ID=p1"),
                (90, "bash", 70, "HANGAR_PANE_ID=p1"),
                (70, "pwsh", 60, "HANGAR_PANE_ID=p1"),
                (60, "hangar-next", 1, ""),
            ],
        );
        assert_eq!(pane_agent(&ProcDir(&proc), 100, Some("p1")), None);
        fs::remove_dir_all(&proc).unwrap();
    }

    #[test]
    fn an_agent_cannot_name_another_pane_or_pose_as_the_host() {
        let proc = fake_proc(
            "pane-forged",
            &[
                (100, "hangar", 90, "HANGAR_PANE_ID=p2"),
                (90, "bash", 85, "HANGAR_PANE_ID=p2"),
                // A copy of a shell renamed after a host, started by the agent.
                (85, "hangar-next", 80, "HANGAR_PANE_ID=p2"),
                (80, "codex", 70, "HANGAR_PANE_ID=p1"),
                (70, "bash", 60, "HANGAR_PANE_ID=p1"),
                (60, "hangard", 1, ""),
            ],
        );
        assert_eq!(pane_agent(&ProcDir(&proc), 100, Some("p1")).as_deref(), Some("p1"));
        fs::remove_dir_all(&proc).unwrap();
    }

    #[test]
    fn outside_any_pane_there_is_no_pane_agent() {
        let proc = fake_proc(
            "pane-none",
            &[(100, "hangar", 90, ""), (90, "bash", 80, ""), (80, "node", 1, "HANGAR_PANE_ID=p1")],
        );
        assert_eq!(pane_agent(&ProcDir(&proc), 100, None), None);
        assert_eq!(pane_agent(&ProcDir(Path::new("/nonexistent")), 100, None), None);
        fs::remove_dir_all(&proc).unwrap();
    }

    #[test]
    fn a_command_cut_off_from_its_pane_is_still_that_pane_s_agent() {
        // The agent ran `setsid hangar ...` and exited: the chain ends at init, no host.
        let proc = fake_proc(
            "pane-orphan",
            &[(100, "hangar", 90, "HANGAR_PANE_ID=p1"), (90, "sh", 1, "HANGAR_PANE_ID=p1")],
        );
        assert_eq!(pane_agent(&ProcDir(&proc), 100, Some("p1")).as_deref(), Some("p1"));
        assert_eq!(
            pane_agent(&ProcDir(Path::new("/nonexistent")), 100, Some("p1")).as_deref(),
            Some("p1")
        );
        // A pane id that could leave its folder names no pane.
        assert_eq!(pane_agent(&ProcDir(&proc), 100, Some("../p1")), None);
        fs::remove_dir_all(&proc).unwrap();
    }

    #[test]
    fn a_pane_runs_its_agent_until_only_shells_are_left() {
        let running = fake_proc(
            "alive-agent",
            &[
                (50, "hangard", 1, ""),
                (60, "bash", 50, ""),
                (70, "node", 60, ""),
                (80, "bash", 70, ""),
                (90, "hangar", 80, ""),
            ],
        );
        assert!(pane_agent_running(&ProcDir(&running), Some(60)));
        let exited = fake_proc(
            "alive-shell",
            &[
                (50, "hangard", 1, ""),
                (60, "bash", 50, ""),
                (61, "node", 50, ""),
                (80, "bash", 60, ""),
                (90, "hangar", 80, ""),
                // Windows reports process names in lower case.
                (95, "openconsole", 60, ""),
                (96, "Conhost", 60, ""),
            ],
        );
        assert!(!pane_agent_running(&ProcDir(&exited), Some(60)));
        // No terminal, or one that cannot be found, keeps the agent's account.
        assert!(pane_agent_running(&ProcDir(&exited), None));
        assert!(pane_agent_running(&ProcDir(&exited), Some(999)));
        fs::remove_dir_all(&running).unwrap();
        fs::remove_dir_all(&exited).unwrap();
    }

    #[test]
    fn filter_hides_other_accounts_entirely() {
        let items = vec![("a", personal()), ("b", work()), ("c", personal())];
        let account_of = |item: &(&str, Account)| item.1.clone();
        let mine = visible(items.clone(), Some(&personal()), account_of);
        assert_eq!(mine.iter().map(|i| i.0).collect::<Vec<_>>(), ["a", "c"]);
        let theirs = visible(items.clone(), Some(&work()), account_of);
        assert_eq!(theirs.iter().map(|i| i.0).collect::<Vec<_>>(), ["b"]);
        assert_eq!(visible(items, None, account_of).len(), 3);
    }
}
