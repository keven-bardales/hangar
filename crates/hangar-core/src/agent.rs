//! The coding agents a session can run, described as data so a new one is a config entry and
//! not a code change: how to start it, resume it and fork it, how its screen tells it is
//! ready, and what it can do. `docs/agents.md` describes the profiles and the `"agents"`
//! array of `config.json` that adds or overrides them.
//!
//! GTK-free, so every command line built here is unit tested.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Stands for the program in a launch template: the profile's `program`, or the configured
/// command for the agent `config.json`'s `command` runs.
pub const PROGRAM: &str = "{program}";
/// Stands for a conversation id in a launch template: the one resumed, or the one forked.
pub const ID: &str = "{id}";
/// Stands for the id Hangar chooses for a fork's copy, in `fork_with_id`.
pub const NEW: &str = "{new}";
/// Stands for a session's first message, quoted, in `prompt`.
pub const PROMPT: &str = "{prompt}";

/// The shell that reads a launch command, which decides how a first message is quoted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandShell {
    Bash,
    PowerShell,
}

/// How a profile starts, resumes and forks a conversation. `None` means the agent cannot, and
/// Hangar starts it plainly instead.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Templates {
    /// A new conversation.
    pub fresh: String,
    /// A new conversation under an id Hangar chose, so the chat follows its transcript at once.
    #[serde(default)]
    pub fresh_with_id: Option<String>,
    /// The conversation `{id}`.
    #[serde(default)]
    pub resume_id: Option<String>,
    /// The folder's latest conversation.
    #[serde(default)]
    pub resume_last: Option<String>,
    /// A copy of conversation `{id}` that goes on on its own.
    #[serde(default)]
    pub fork: Option<String>,
    /// The same copy under the id `{new}` Hangar chose.
    #[serde(default)]
    pub fork_with_id: Option<String>,
    /// A new conversation that starts with the message `{prompt}`. Hangar never types into an
    /// agent whose screen it cannot read, so without this a first message is not delivered.
    #[serde(default)]
    pub prompt: Option<String>,
}

/// How an agent keeps separate accounts apart: the variable naming its config folder, and the
/// folder it uses when the variable is unset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountStyle {
    pub env: String,
    pub default_dir: String,
}

/// Where an agent writes its conversation, so the chat view can read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TranscriptKind {
    /// Claude Code's JSON lines under its config folder.
    Claude,
    #[default]
    None,
}

/// How an agent reports its state to Hangar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HookKind {
    /// Claude Code's hooks running `hangar status` and `hangar session-id`.
    Claude,
    #[default]
    None,
}

/// How an agent's screen is read while it starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScreenDialect {
    /// Claude Code's input box, trust dialog and the account wrapper's question.
    Claude,
    /// Nothing known: it is ready once its screen has stayed still for a while.
    #[default]
    Generic,
}

/// The shape a profile's conversation ids have, checked before one goes on a command line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IdShape {
    /// A UUID, Claude Code's session id. Needs no quoting.
    Uuid,
    /// Letters, digits, `.`, `_` and `-`, quoted on the command line all the same.
    #[default]
    Token,
}

/// What an agent can do beyond running in a terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    pub fork: bool,
    pub rewind: bool,
    pub voice: bool,
    pub statusline: bool,
    pub slash: bool,
    pub artifacts: bool,
    pub image_paste: bool,
}

/// One coding agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProfile {
    /// What `run` in a session's record and `hangar new --agent` name it by.
    pub id: String,
    pub name: String,
    pub glyph: String,
    /// The command that starts it.
    pub program: String,
    /// The names its running processes have, `.exe` left out.
    pub process_names: Vec<String>,
    pub launch: Templates,
    pub account: Option<AccountStyle>,
    pub transcript: TranscriptKind,
    pub hooks: HookKind,
    pub screen: ScreenDialect,
    pub ids: IdShape,
    pub capabilities: Capabilities,
}

/// A template with only the program in it.
fn plain() -> Templates {
    Templates { fresh: PROGRAM.into(), ..Templates::default() }
}

fn some(text: &str) -> Option<String> {
    Some(text.to_string())
}

/// An agent Hangar knows nothing about beyond its program: started plainly, never resumed.
fn generic(id: &str, name: &str, glyph: &str, program: &str) -> AgentProfile {
    AgentProfile {
        id: id.into(),
        name: name.into(),
        glyph: glyph.into(),
        program: program.into(),
        process_names: vec![program.into()],
        launch: plain(),
        account: None,
        transcript: TranscriptKind::None,
        hooks: HookKind::None,
        screen: ScreenDialect::Generic,
        ids: IdShape::Token,
        capabilities: Capabilities::default(),
    }
}

/// Claude Code, the agent `config.json`'s `command` runs.
fn claude() -> AgentProfile {
    AgentProfile {
        launch: Templates {
            fresh: PROGRAM.into(),
            fresh_with_id: some("{program} --session-id {id}"),
            resume_id: some("{program} --resume {id}"),
            resume_last: some("{program} --continue"),
            fork: some("{program} --resume {id} --fork-session"),
            fork_with_id: some("{program} --resume {id} --fork-session --session-id {new}"),
            prompt: None,
        },
        account: Some(AccountStyle {
            env: "CLAUDE_CONFIG_DIR".into(),
            default_dir: "~/.claude".into(),
        }),
        transcript: TranscriptKind::Claude,
        hooks: HookKind::Claude,
        screen: ScreenDialect::Claude,
        ids: IdShape::Uuid,
        capabilities: Capabilities {
            fork: true,
            rewind: true,
            voice: true,
            statusline: true,
            slash: true,
            artifacts: true,
            image_paste: true,
        },
        ..generic("claude", "Claude Code", "✳", "claude")
    }
}

/// OpenCode, whose `--continue`, `--session` and `--fork` its `--help` lists (1.19).
fn opencode() -> AgentProfile {
    AgentProfile {
        launch: Templates {
            resume_id: some("{program} --session {id}"),
            resume_last: some("{program} --continue"),
            fork: some("{program} --session {id} --fork"),
            prompt: some("{program} --prompt {prompt}"),
            ..plain()
        },
        capabilities: Capabilities { fork: true, ..Capabilities::default() },
        ..generic("opencode", "OpenCode", "◈", "opencode")
    }
}

/// The agents Hangar knows without any config, Claude Code first. Only flags read from an
/// agent's own `--help` are filled in; the rest start plainly until someone checks them.
pub fn builtin() -> Vec<AgentProfile> {
    vec![
        claude(),
        AgentProfile {
            launch: Templates { prompt: some("{program} {prompt}"), ..plain() },
            ..generic("codex", "Codex", "⬢", "codex")
        },
        AgentProfile {
            launch: Templates { prompt: some("{program} -i {prompt}"), ..plain() },
            ..generic("gemini", "Gemini", "✦", "gemini")
        },
        opencode(),
        generic("qwen", "Qwen Code", "◇", "qwen"),
        generic("kimi", "Kimi Code", "◐", "kimi"),
        generic("aider", "Aider", "▲", "aider"),
        AgentProfile {
            process_names: vec!["cursor-agent".into(), "cursor".into()],
            ..generic("cursor-agent", "Cursor", "▰", "cursor-agent")
        },
        generic("copilot", "Copilot", "◉", "copilot"),
        generic("goose", "Goose", "◆", "goose"),
        generic("amp", "Amp", "▶", "amp"),
    ]
}

/// One entry of `config.json`'s `"agents"`: a new agent, or changes to the one with the same
/// `id`. Fields left out keep the built-in value; an empty launch template turns that way of
/// launching off.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfilePatch {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glyph: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_names: Option<Vec<String>>,
    #[serde(skip_serializing_if = "LaunchPatch::is_empty")]
    pub launch: LaunchPatch,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenDialect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ids: Option<IdShape>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
}

/// The launch templates a [`ProfilePatch`] changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fresh: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fresh_with_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_last: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fork: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fork_with_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
}

impl LaunchPatch {
    fn is_empty(&self) -> bool {
        self == &LaunchPatch::default()
    }
}

/// `patch` over `slot`: unchanged when absent, turned off when empty.
fn patch_slot(slot: &mut Option<String>, patch: &Option<String>) {
    if let Some(text) = patch {
        *slot = (!text.trim().is_empty()).then(|| text.clone());
    }
}

impl ProfilePatch {
    /// Whether the patch can be used: an id `run` can carry, the same rule as a pane's id.
    fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id != crate::pane::SHELL
            && self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    }

    fn apply(&self, profile: &mut AgentProfile) {
        let set = |slot: &mut String, value: &Option<String>| {
            if let Some(value) = value.as_ref().filter(|v| !v.trim().is_empty()) {
                *slot = value.clone();
            }
        };
        set(&mut profile.name, &self.name);
        set(&mut profile.glyph, &self.glyph);
        set(&mut profile.program, &self.program);
        set(&mut profile.launch.fresh, &self.launch.fresh);
        let launch = &mut profile.launch;
        patch_slot(&mut launch.fresh_with_id, &self.launch.fresh_with_id);
        patch_slot(&mut launch.resume_id, &self.launch.resume_id);
        patch_slot(&mut launch.resume_last, &self.launch.resume_last);
        patch_slot(&mut launch.fork, &self.launch.fork);
        patch_slot(&mut launch.fork_with_id, &self.launch.fork_with_id);
        patch_slot(&mut launch.prompt, &self.launch.prompt);
        if let Some(names) = &self.process_names {
            profile.process_names = names.clone();
        }
        if let Some(account) = &self.account {
            profile.account = Some(account.clone());
        }
        if let Some(screen) = self.screen {
            profile.screen = screen;
        }
        if let Some(ids) = self.ids {
            profile.ids = ids;
        }
        if let Some(capabilities) = self.capabilities {
            profile.capabilities = capabilities;
        }
    }
}

/// Every agent a session may run: the built-in ones with `config.json`'s changes and additions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registry(Vec<AgentProfile>);

impl Registry {
    /// The built-in agents, shared so asking for them costs nothing after the first time.
    pub fn builtin() -> &'static Registry {
        static BUILTIN: OnceLock<Registry> = OnceLock::new();
        BUILTIN.get_or_init(|| Registry(builtin()))
    }

    /// The built-in agents changed and extended by `patches`. A patch with an id `run` cannot
    /// carry is skipped; a new agent with no `program` runs its id.
    pub fn with(patches: &[ProfilePatch]) -> Registry {
        let mut profiles = builtin();
        for patch in patches.iter().filter(|p| p.valid()) {
            match profiles.iter_mut().find(|p| p.id == patch.id) {
                Some(profile) => patch.apply(profile),
                None => {
                    let mut profile = generic(&patch.id, &patch.id, "▸", &patch.id);
                    patch.apply(&mut profile);
                    if patch.process_names.is_none() {
                        profile.process_names = vec![first_word(&profile.program).to_string()];
                    }
                    profiles.push(profile);
                }
            }
        }
        Registry(profiles)
    }

    pub fn all(&self) -> &[AgentProfile] {
        &self.0
    }

    pub fn get(&self, id: &str) -> Option<&AgentProfile> {
        self.0.iter().find(|p| p.id == id)
    }

    /// Whether `run` is something a session may run: an empty terminal or one of these agents.
    pub fn check_run(&self, run: &str) -> Result<(), String> {
        match run == crate::pane::SHELL || self.get(run).is_some() {
            true => Ok(()),
            false => {
                let ids: Vec<&str> = self.0.iter().map(|p| p.id.as_str()).collect();
                Err(format!(
                    "no conozco «{run}»: {} o uno de {}",
                    crate::pane::SHELL,
                    ids.join(", ")
                ))
            }
        }
    }

    /// What a session runs: `None` for an empty terminal. Without `run` it is Claude Code
    /// started by the configured command, as it always was; an agent the registry no longer
    /// has starts plainly by its name.
    pub fn for_run(&self, configured: &str, run: Option<&str>) -> Option<AgentProfile> {
        match run {
            Some(crate::pane::SHELL) => None,
            None => Some(self.configured(configured)),
            Some(id) => Some(self.get(id).cloned().unwrap_or_else(|| generic(id, id, "▸", id))),
        }
    }

    /// The agent `config.json`'s `command` runs: Claude Code, started by that command.
    pub fn configured(&self, command: &str) -> AgentProfile {
        let claude = self.get("claude").cloned().unwrap_or_else(claude);
        AgentProfile { program: command.to_string(), ..claude }
    }

    /// The agent a command line runs, for the cards' glyph: the program's file name, without
    /// its folder or Windows suffix, equal to an agent's id or one of its process names.
    pub fn for_command(&self, command: &str) -> Option<&AgentProfile> {
        let stems = program_stems(command);
        self.0.iter().find(|p| {
            std::iter::once(&p.id)
                .chain(&p.process_names)
                .any(|name| stems.iter().any(|stem| stem.eq_ignore_ascii_case(name)))
        })
    }
}

/// The names the program of `command` may have: a quoted path is one, and an unquoted one that
/// holds spaces could end at any of the first few words, as `C:\Program Files\x\codex.exe` does.
fn program_stems(command: &str) -> Vec<String> {
    let stem = |path: &str| {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let lower = name.to_ascii_lowercase();
        let cut = [".exe", ".cmd", ".bat"].iter().find_map(|s| lower.strip_suffix(s).map(str::len));
        name[..cut.unwrap_or(name.len())].to_string()
    };
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        return vec![stem(rest.split('"').next().unwrap_or(rest))];
    }
    let mut stems = Vec::new();
    let mut end = 0;
    for word in command.split(' ').take(8) {
        end += word.len();
        stems.push(stem(&command[..end]));
        end += 1;
    }
    stems
}

fn first_word(command: &str) -> &str {
    command.split_whitespace().next().unwrap_or(command)
}

/// Whether `program`'s first word is a program in `PATH`, with the suffixes Windows runs.
pub fn installed(program: &str) -> bool {
    let program = first_word(program);
    let Some(path) = std::env::var_os("PATH") else { return false };
    let names: Vec<String> = match cfg!(windows) {
        true => ["", ".exe", ".cmd", ".bat"].iter().map(|s| format!("{program}{s}")).collect(),
        false => vec![program.to_string()],
    };
    std::env::split_paths(&path).any(|dir| names.iter().any(|name| runnable(&dir.join(name))))
}

fn runnable(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// The conversation id `id` as it goes on this agent's command line, or `None` when it is not
/// an id at all. Claude Code's UUIDs go as they are, so its commands stay what they always
/// were; any other agent's id is single-quoted, which bash and PowerShell read the same way.
fn quoted(profile: &AgentProfile, id: &str) -> Option<String> {
    if !crate::pane::is_safe_conversation_id(id) {
        return None;
    }
    Some(match profile.ids {
        IdShape::Uuid => id.to_string(),
        IdShape::Token => format!("'{id}'"),
    })
}

/// `prompt` as one quoted word for `shell`, or why it cannot travel safely as one argument:
/// it is empty, starts like an option, or holds a control character other than a newline or
/// tab. For PowerShell also a `||`, which Hangar's translation of `||` chains would split, a
/// double quote, which Windows PowerShell 5.1 does not escape for a native program so the
/// argument splits in several, and a closing backslash, which escapes the quote it adds.
pub fn quote_prompt(prompt: &str, shell: CommandShell) -> Result<String, &'static str> {
    if prompt.trim().is_empty() {
        return Err("está vacío");
    }
    // `--` before the message would end the options for most parsers, but an agent's own
    // parser is not known here, so a message that looks like an option is not sent at all.
    if prompt.trim_start().starts_with('-') {
        return Err("empieza con «-» y el agente lo leería como una opción");
    }
    if prompt.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err("tiene caracteres de control");
    }
    Ok(match shell {
        CommandShell::Bash => format!("'{}'", prompt.replace('\'', r"'\''")),
        CommandShell::PowerShell if prompt.contains("||") => {
            return Err("tiene «||», que la sesión de PowerShell partiría");
        }
        CommandShell::PowerShell if prompt.contains('"') => {
            return Err("tiene comillas dobles, que Windows PowerShell parte en varios argumentos");
        }
        CommandShell::PowerShell if prompt.ends_with('\\') => {
            return Err("termina en «\\», que Windows lee como comillas");
        }
        CommandShell::PowerShell => {
            let mut quoted = String::from("'");
            for c in prompt.chars() {
                // PowerShell reads every one of these as a single quote, doubled to stay text.
                if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
                    quoted.push(c);
                }
                quoted.push(c);
            }
            quoted.push('\'');
            quoted
        }
    })
}

impl AgentProfile {
    /// A new conversation that starts with `prompt`, or `None` when this agent takes no first
    /// message on its command line or `prompt` cannot be quoted for `shell`.
    pub fn with_prompt(&self, prompt: &str, shell: CommandShell) -> Option<String> {
        self.prompt_command(prompt, shell).ok()
    }

    /// [`AgentProfile::with_prompt`], saying why the message cannot go when it cannot.
    pub fn prompt_command(&self, prompt: &str, shell: CommandShell) -> Result<String, String> {
        let name = &self.name;
        let template = self
            .launch
            .prompt
            .as_deref()
            .ok_or_else(|| format!("{name} no recibe un primer mensaje al arrancar"))?;
        let quoted = quote_prompt(prompt, shell).map_err(|why| format!("el mensaje {why}"))?;
        // The message goes in last, so a placeholder written inside it stays text.
        Ok(self.fill(template, None, None).replace(PROMPT, &quoted))
    }

    fn fill(&self, template: &str, id: Option<&str>, new: Option<&str>) -> String {
        let mut text = template.replace(PROGRAM, &self.program);
        if let Some(id) = id {
            text = text.replace(ID, id);
        }
        if let Some(new) = new {
            text = text.replace(NEW, new);
        }
        text
    }

    fn with_id(&self, template: &Option<String>, id: &str) -> Option<String> {
        let id = quoted(self, id)?;
        template.as_deref().map(|t| self.fill(t, Some(&id), None))
    }

    /// A plain start.
    pub fn fresh(&self) -> String {
        self.fill(&self.launch.fresh, None, None)
    }

    /// What brings a saved session back: the conversation it reported, else the folder's latest
    /// when it is the folder's first session, each falling back to a plain start, so a stale id
    /// never leaves an empty shell.
    pub fn restore(&self, id: Option<&str>, first_in_folder: bool) -> String {
        let last = self.launch.resume_last.as_deref().map(|t| self.fill(t, None, None));
        let mut steps = Vec::new();
        match id.and_then(|id| self.with_id(&self.launch.resume_id, id)) {
            Some(resume) => steps.extend([Some(resume), last]),
            None if first_in_folder => steps.push(last),
            None => {}
        }
        steps.push(Some(self.fresh()));
        steps.into_iter().flatten().collect::<Vec<_>>().join(" || ")
    }

    /// A new conversation under `id`, falling back to a plain start; `None` when the agent
    /// cannot be given an id.
    pub fn fresh_with_id(&self, id: &str) -> Option<String> {
        let start = self.with_id(&self.launch.fresh_with_id, id)?;
        Some(format!("{start} || {}", self.fresh()))
    }

    /// What a session with conversation `id` runs when it wakes: that conversation resumed,
    /// else a new one under the same id, else [`AgentProfile::restore`].
    pub fn wake(&self, id: Option<&str>) -> String {
        let resumed = id.and_then(|id| Some((id, self.with_id(&self.launch.resume_id, id)?)));
        match resumed {
            Some((id, resume)) => match self.fresh_with_id(id) {
                Some(fresh) => format!("{resume} || {fresh}"),
                None => format!("{resume} || {}", self.fresh()),
            },
            None => self.restore(id, false),
        }
    }

    /// A copy of conversation `from` that goes on on its own, and the id Hangar chose for the
    /// copy when the agent takes one. `None` when the agent cannot fork.
    pub fn fork(&self, from: &str, new: &str) -> Option<(String, Option<String>)> {
        let from = quoted(self, from)?;
        let plain = self.launch.fork.as_deref().map(|t| self.fill(t, Some(&from), None));
        let chosen = quoted(self, new).and_then(|new_q| {
            let t = self.launch.fork_with_id.as_deref()?;
            Some((self.fill(t, Some(&from), Some(&new_q)), new.to_string()))
        });
        match (chosen, plain) {
            (Some((with_id, new)), Some(plain)) => {
                Some((format!("{with_id} || {plain}"), Some(new)))
            }
            (Some((with_id, new)), None) => Some((with_id, Some(new))),
            (None, Some(plain)) => Some((plain, None)),
            (None, None) => None,
        }
    }

    /// Whether a conversation id this agent reported has the shape its ids have.
    pub fn valid_id(&self, id: &str) -> bool {
        match self.ids {
            IdShape::Uuid => crate::pane::is_claude_session_id(id),
            IdShape::Token => crate::pane::is_safe_conversation_id(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> &'static Registry {
        Registry::builtin()
    }

    #[test]
    fn every_builtin_agent_has_a_unique_id_a_program_and_a_glyph() {
        let ids: Vec<&str> = registry().all().iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "claude",
                "codex",
                "gemini",
                "opencode",
                "qwen",
                "kimi",
                "aider",
                "cursor-agent",
                "copilot",
                "goose",
                "amp"
            ]
        );
        for profile in registry().all() {
            assert!(!profile.program.is_empty() && !profile.glyph.is_empty(), "{}", profile.id);
            assert!(profile.launch.fresh.contains(PROGRAM), "{}", profile.id);
            assert!(!profile.process_names.is_empty(), "{}", profile.id);
        }
    }

    #[test]
    fn claude_builds_the_commands_hangar_always_built() {
        let claude = registry().for_run("claude-x", None).unwrap();
        assert_eq!(
            claude.restore(Some("a"), false),
            "claude-x --resume a || claude-x --continue || claude-x"
        );
        assert_eq!(claude.restore(None, true), "claude-x --continue || claude-x");
        assert_eq!(claude.restore(None, false), "claude-x");
        assert_eq!(
            claude.wake(Some("a")),
            "claude-x --resume a || claude-x --session-id a || claude-x"
        );
        assert_eq!(
            claude.fork("abc", "n1").unwrap(),
            (
                "claude-x --resume abc --fork-session --session-id n1 || claude-x --resume abc --fork-session".into(),
                Some("n1".into())
            )
        );
        assert_eq!(claude.fresh_with_id("n1").unwrap(), "claude-x --session-id n1 || claude-x");
    }

    #[test]
    fn another_agent_resumes_with_its_own_flags_and_a_quoted_id() {
        let opencode = registry().for_run("claude", Some("opencode")).unwrap();
        assert_eq!(
            opencode.restore(Some("ses_1"), true),
            "opencode --session 'ses_1' || opencode --continue || opencode"
        );
        assert_eq!(opencode.restore(None, true), "opencode --continue || opencode");
        assert_eq!(opencode.restore(None, false), "opencode");
        assert_eq!(opencode.wake(Some("ses_1")), "opencode --session 'ses_1' || opencode");
        assert_eq!(opencode.fresh_with_id("x"), None, "OpenCode takes no id of Hangar's");
        assert_eq!(
            opencode.fork("ses_1", "n1").unwrap(),
            ("opencode --session 'ses_1' --fork".into(), None)
        );
    }

    #[test]
    fn an_agent_without_flags_starts_plainly_and_cannot_fork() {
        let codex = registry().for_run("claude", Some("codex")).unwrap();
        assert_eq!(codex.restore(Some("a"), true), "codex");
        assert_eq!(codex.wake(Some("a")), "codex");
        assert_eq!(codex.fork("a", "b"), None);
        assert_eq!(registry().for_run("claude", Some(crate::pane::SHELL)), None);
        let gone = registry().for_run("claude", Some("mine")).unwrap();
        assert_eq!(gone.restore(None, true), "mine");
    }

    #[test]
    fn a_first_message_goes_on_the_command_line_quoted_for_its_shell() {
        let agents = Registry::builtin();
        let codex = agents.get("codex").unwrap();
        let (bash, pwsh) = (CommandShell::Bash, CommandShell::PowerShell);
        assert_eq!(codex.with_prompt("fix it", bash).as_deref(), Some("codex 'fix it'"));
        assert_eq!(codex.with_prompt("don't", bash).as_deref(), Some(r"codex 'don'\''t'"));
        assert_eq!(codex.with_prompt("don't", pwsh).as_deref(), Some("codex 'don''t'"));
        // PowerShell also ends a string at a typographic quote.
        assert_eq!(
            codex.with_prompt("it\u{2019}s", pwsh).as_deref(),
            Some("codex 'it\u{2019}\u{2019}s'")
        );
        let gemini = agents.get("gemini").unwrap();
        assert_eq!(gemini.with_prompt("$HOME; rm", bash).as_deref(), Some("gemini -i '$HOME; rm'"));
        let opencode = agents.get("opencode").unwrap();
        assert_eq!(opencode.with_prompt("a\nb", bash).as_deref(), Some("opencode --prompt 'a\nb'"));
        // Placeholders inside the message stay text.
        assert_eq!(
            codex.with_prompt("{program} {id}", bash).as_deref(),
            Some("codex '{program} {id}'")
        );
        // What cannot travel safely is not sent at all.
        assert_eq!(codex.with_prompt("a || b", pwsh), None);
        assert_eq!(codex.with_prompt("a || b", bash).as_deref(), Some("codex 'a || b'"));
        assert_eq!(codex.with_prompt("\u{1b}[31m", bash), None);
        assert_eq!(codex.with_prompt("  ", bash), None);
        // A message that starts like an option would be read as one, whatever the shell.
        for shell in [bash, pwsh] {
            for flag in ["--dangerously-bypass-approvals-and-sandbox", " -y", "\n-x"] {
                assert_eq!(gemini.with_prompt(flag, shell), None, "{flag:?}");
                assert_eq!(codex.with_prompt(flag, shell), None, "{flag:?}");
                let refused = opencode.prompt_command(flag, shell).unwrap_err();
                assert!(refused.contains("opción"), "{refused}");
            }
            assert!(codex.with_prompt("fix a-b - c", shell).is_some());
        }
        // Windows PowerShell 5.1 re-splits double quotes, and a closing backslash escapes the
        // quote it adds, so neither reaches a native program from PowerShell.
        assert_eq!(codex.with_prompt(r#"a\" --flag \"b"#, pwsh), None);
        assert_eq!(codex.with_prompt("say \"hi\"", pwsh), None);
        assert_eq!(codex.with_prompt(r"C:\dir\", pwsh), None);
        assert!(codex.prompt_command("say \"hi\"", pwsh).unwrap_err().contains("comillas"));
        assert_eq!(codex.with_prompt("say \"hi\"", bash).as_deref(), Some("codex 'say \"hi\"'"));
        assert_eq!(codex.with_prompt(r"C:\dir\", bash).as_deref(), Some(r"codex 'C:\dir\'"));
        // An agent with no way to take one gets none; Claude Code is typed into instead.
        assert_eq!(agents.get("aider").unwrap().with_prompt("hi", bash), None);
        assert_eq!(agents.get("claude").unwrap().with_prompt("hi", bash), None);
    }

    #[test]
    fn an_id_that_is_not_one_never_reaches_any_agent_s_command() {
        let evil = "x'; rm -rf ~ #";
        for profile in registry().all() {
            assert!(!profile.restore(Some(evil), true).contains("rm"), "{}", profile.id);
            assert!(!profile.wake(Some(evil)).contains("rm"), "{}", profile.id);
            assert!(profile.fork(evil, "n").is_none(), "{}", profile.id);
        }
        let claude = registry().get("claude").unwrap();
        assert!(
            claude.valid_id("0f8e5a52-6a3b-4f7c-9d1e-2b3c4d5e6f70") && !claude.valid_id("ses_1")
        );
        assert!(registry().get("opencode").unwrap().valid_id("ses_1"));
    }

    #[test]
    fn config_entries_change_a_builtin_agent_or_add_a_new_one() {
        let patches: Vec<ProfilePatch> = serde_json::from_str(
            r#"[
                {"id": "codex", "launch": {"resume_last": "{program} resume --last"}},
                {"id": "opencode", "launch": {"fork": ""}},
                {"id": "mine", "name": "Mi agente", "program": "my-agent --fast"},
                {"id": "../bad", "program": "x"},
                {"id": "shell", "program": "x"}
            ]"#,
        )
        .unwrap();
        let registry = Registry::with(&patches);
        let codex = registry.get("codex").unwrap();
        assert_eq!(codex.restore(None, true), "codex resume --last || codex");
        assert_eq!(registry.get("opencode").unwrap().fork("a", "b"), None);
        let mine = registry.get("mine").unwrap();
        assert_eq!((mine.name.as_str(), mine.glyph.as_str()), ("Mi agente", "▸"));
        assert_eq!(mine.fresh(), "my-agent --fast");
        assert_eq!(mine.process_names, ["my-agent"]);
        assert!(registry.check_run("mine").is_ok() && registry.check_run("shell").is_ok());
        assert!(registry.get("../bad").is_none() && registry.check_run("../bad").is_err());
        assert_eq!(registry.all().len(), builtin().len() + 1);
    }

    #[test]
    fn a_command_line_names_its_agent_for_the_card() {
        let name = |c: &str| registry().for_command(c).map(|p| p.name.as_str());
        assert_eq!(name("codex exec"), Some("Codex"));
        assert_eq!(name("CLAUDE"), Some("Claude Code"));
        assert_eq!(name("cursor"), Some("Cursor"));
        assert_eq!(name("bash"), None);
        // Only the program counts, by its exact name: no part of a word or an argument.
        assert_eq!(name("example"), None);
        assert_eq!(name("bash -c ampersand"), None);
        assert_eq!(name("/usr/local/bin/amp --x"), Some("Amp"));
        assert_eq!(name(r#""C:\Program Files\AI\codex.exe" exec"#), Some("Codex"));
        assert_eq!(name(r"C:\Program Files\AI\gemini.cmd"), Some("Gemini"));
    }
}
