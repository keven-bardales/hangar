//! The "/" list of the chat box: Claude Code's own commands, and the commands and skills of
//! the session's Claude Code profile, its plugins and its project, read from disk (never
//! written) the way Claude Code finds them.
//!
//! - `<profile>/commands/**/*.md` and `<project>/.claude/commands/**/*.md`: the file's path
//!   without `.md`, folders joined with `:`.
//! - `<profile>/skills/<name>/SKILL.md` and `<project>/.claude/skills/<name>/SKILL.md`, unless
//!   its front matter says `user-invocable: false`.
//! - Each plugin of `<profile>/plugins/installed_plugins.json` that `settings.json` does not
//!   turn off, as `<plugin>:<command>` and `<plugin>:<skill>`.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// How many rows the list shows at once.
pub const SHOWN: usize = 8;
/// How deep a commands folder is walked.
const DEPTH: usize = 4;
/// The longest description a row carries.
const DESCRIPTION: usize = 110;

/// Where a command comes from, which the row says beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    ClaudeCode,
    Command,
    Skill,
    Project,
    Plugin(String),
}

impl Origin {
    pub fn label(&self) -> String {
        match self {
            Origin::ClaudeCode => "Claude Code".into(),
            Origin::Command => "comando".into(),
            Origin::Skill => "skill".into(),
            Origin::Project => "del proyecto".into(),
            Origin::Plugin(name) => format!("plugin {name}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// Without the `/`.
    pub name: String,
    pub description: String,
    pub origin: Origin,
}

/// Claude Code's own commands.
const BUILT_IN: &[(&str, &str)] = &[
    ("add-dir", "Agregar otra carpeta de trabajo"),
    ("agents", "Ver y crear subagentes"),
    ("bashes", "Ver los comandos que corren en segundo plano"),
    ("bug", "Reportar un error de Claude Code"),
    ("clear", "Borrar la conversación y empezar de cero"),
    ("compact", "Resumir la conversación para liberar contexto"),
    ("config", "Abrir la configuración"),
    ("context", "Ver cuánto contexto se usa"),
    ("cost", "Ver el costo y la duración de la sesión"),
    ("doctor", "Revisar la instalación de Claude Code"),
    ("exit", "Salir de Claude Code"),
    ("export", "Exportar la conversación"),
    ("help", "Ver la ayuda"),
    ("hooks", "Configurar los hooks"),
    ("ide", "Conectar con el editor"),
    ("init", "Crear el CLAUDE.md del proyecto"),
    ("install-github-app", "Instalar la app de GitHub"),
    ("login", "Iniciar sesión"),
    ("logout", "Cerrar la sesión"),
    ("mcp", "Ver los servidores MCP"),
    ("memory", "Editar la memoria (CLAUDE.md)"),
    ("model", "Cambiar de modelo"),
    ("output-style", "Cambiar el estilo de respuesta"),
    ("permissions", "Ver y cambiar los permisos"),
    ("plugin", "Administrar los plugins"),
    ("pr-comments", "Traer los comentarios de un pull request"),
    ("release-notes", "Ver las novedades"),
    ("resume", "Retomar otra conversación"),
    ("review", "Revisar un pull request"),
    ("rewind", "Volver la conversación a un punto anterior"),
    ("security-review", "Revisar la seguridad de los cambios"),
    ("status", "Ver el estado de la sesión"),
    ("statusline", "Configurar la barra de estado"),
    ("terminal-setup", "Configurar Shift+Enter en la terminal"),
    ("todos", "Ver la lista de tareas"),
    ("usage", "Ver el uso del plan"),
    ("vim", "Modo vim en el cuadro de texto"),
];

pub fn built_in() -> Vec<Command> {
    BUILT_IN
        .iter()
        .map(|(name, description)| Command {
            name: (*name).into(),
            description: (*description).into(),
            origin: Origin::ClaudeCode,
        })
        .collect()
}

/// The Claude Code profiles a session may use: the one its transcript lives in
/// (`<profile>/projects/<folder>/<id>.jsonl`), else every `.claude*` folder in the home.
pub fn profiles(transcript: Option<&Path>, home: &Path) -> Vec<PathBuf> {
    if let Some(profile) = transcript.and_then(profile_of) {
        return vec![profile];
    }
    let Ok(entries) = std::fs::read_dir(home) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".claude"))
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    found.sort();
    found
}

fn profile_of(transcript: &Path) -> Option<PathBuf> {
    let projects = transcript.parent()?.parent()?;
    (projects.file_name()? == "projects").then(|| projects.parent().map(Path::to_path_buf))?
}

/// Every command the box can offer for a session in `cwd`, each name once: the project's
/// first, then the profile's, its plugins' and Claude Code's own.
pub fn discover(profiles: &[PathBuf], cwd: &Path) -> Vec<Command> {
    let mut all = Vec::new();
    let project = cwd.join(".claude");
    commands_in(&project.join("commands"), "", Origin::Project, &mut all);
    skills_in(&project.join("skills"), "", Origin::Project, &mut all);
    for profile in profiles {
        commands_in(&profile.join("commands"), "", Origin::Command, &mut all);
        skills_in(&profile.join("skills"), "", Origin::Skill, &mut all);
    }
    for profile in profiles {
        for (plugin, root) in plugins(profile, cwd) {
            let origin = Origin::Plugin(plugin.clone());
            let prefix = format!("{plugin}:");
            commands_in(&root.join("commands"), &prefix, origin.clone(), &mut all);
            skills_in(&root.join("skills"), &prefix, origin, &mut all);
        }
    }
    all.extend(built_in());
    let mut seen = std::collections::HashSet::new();
    all.retain(|c| seen.insert(c.name.clone()));
    all
}

fn commands_in(dir: &Path, prefix: &str, origin: Origin, out: &mut Vec<Command>) {
    walk(dir, prefix, &origin, 0, out);
}

fn walk(dir: &Path, prefix: &str, origin: &Origin, depth: usize, out: &mut Vec<Command>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() && depth < DEPTH {
            walk(&path, &format!("{prefix}{name}:"), origin, depth + 1, out);
        } else if let Some(stem) = name.strip_suffix(".md") {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let (front, body) = front_matter(&text);
            let description = field(&front, "description").unwrap_or_else(|| {
                body.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").into()
            });
            out.push(Command {
                name: format!("{prefix}{stem}"),
                description: clip(&description),
                origin: origin.clone(),
            });
        }
    }
}

fn skills_in(dir: &Path, prefix: &str, origin: Origin, out: &mut Vec<Command>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Ok(text) = std::fs::read_to_string(entry.path().join("SKILL.md")) else { continue };
        let (front, _) = front_matter(&text);
        if field(&front, "user-invocable").is_some_and(|v| v == "false") {
            continue;
        }
        let folder = entry.file_name().to_string_lossy().into_owned();
        let name = field(&front, "name").unwrap_or(folder);
        out.push(Command {
            name: format!("{prefix}{name}"),
            description: clip(&field(&front, "description").unwrap_or_default()),
            origin: origin.clone(),
        });
    }
}

/// Each plugin's name and folder, for the plugins installed for this user or for a project
/// that holds `cwd`, unless `settings.json` turns it off.
fn plugins(profile: &Path, cwd: &Path) -> Vec<(String, PathBuf)> {
    let read = |name: &str| -> Value {
        std::fs::read_to_string(profile.join(name))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null)
    };
    let installed = read("plugins/installed_plugins.json");
    let settings = read("settings.json");
    let Some(plugins) = installed.get("plugins").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (key, installs) in plugins {
        if settings.pointer(&format!("/enabledPlugins/{}", key.replace('/', "~1")))
            == Some(&Value::Bool(false))
        {
            continue;
        }
        let name = key.split('@').next().unwrap_or(key).to_string();
        let applies = |install: &&Value| match install.get("scope").and_then(Value::as_str) {
            Some("project") | Some("local") => install
                .get("projectPath")
                .and_then(Value::as_str)
                .is_some_and(|project| cwd.starts_with(project)),
            _ => true,
        };
        let root = installs
            .as_array()
            .into_iter()
            .flatten()
            .find(applies)
            .and_then(|i| i.get("installPath").and_then(Value::as_str));
        if let Some(root) = root {
            out.push((name, PathBuf::from(root)));
        }
    }
    out.sort();
    out
}

/// The `key: value` lines between the two `---` at the top, and the text after them.
fn front_matter(text: &str) -> (Vec<(String, String)>, &str) {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text.strip_prefix("---") else { return (Vec::new(), text) };
    let Some(end) = rest.find("\n---") else { return (Vec::new(), text) };
    let fields = rest[..end]
        .lines()
        .filter(|line| !line.starts_with([' ', '\t']))
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| {
            let value = value.trim().trim_matches(['"', '\'']);
            (key.trim().to_string(), value.to_string())
        })
        .collect();
    let body = rest[end + 4..].trim_start_matches(['-', '\r', '\n']);
    (fields, body)
}

fn field(fields: &[(String, String)], key: &str) -> Option<String> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).filter(|v| !v.is_empty())
}

fn clip(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    let mut cut: String = line.chars().take(DESCRIPTION).collect();
    if cut.len() < line.len() {
        cut.push('…');
    }
    cut
}

/// What he is typing as a command: the box holds `/` and one word, nothing after it yet.
pub fn typed(draft: &str) -> Option<&str> {
    let rest = draft.strip_prefix('/')?;
    (!rest.contains(char::is_whitespace)).then_some(rest)
}

/// The commands that match what he typed, the ones that start with it first, then the ones
/// that hold it, ignoring case.
pub fn matching<'a>(all: &'a [Command], typed: &str) -> Vec<&'a Command> {
    let needle = typed.to_lowercase();
    let starts = all.iter().filter(|c| c.name.to_lowercase().starts_with(&needle));
    let holds = all.iter().filter(|c| {
        let name = c.name.to_lowercase();
        !name.starts_with(&needle) && name.contains(&needle)
    });
    starts.chain(holds).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hangar-next-slash-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn commands_skills_plugins_and_the_project_are_found_once_each() {
        let root = scratch("find");
        let profile = root.join(".claude");
        let project = root.join("work");
        write(
            profile.join("commands/retomar.md"),
            "---\ndescription: Retomar dónde quedamos\n---\nRama: x",
        );
        write(profile.join("commands/git/sync.md"), "Sincronizar la rama\n");
        write(
            profile.join("skills/branch-pr/SKILL.md"),
            "---\nname: branch-pr\ndescription: \"Create PRs\"\n---\n",
        );
        write(profile.join("skills/hidden/SKILL.md"), "---\nuser-invocable: false\n---\n");
        let plugin = root.join("cache/code-review/1.0.1");
        write(
            plugin.join("commands/code-review.md"),
            "---\ndescription: Code review a pull request\n---\n",
        );
        write(
            plugin.join("skills/frontend/SKILL.md"),
            "---\nname: frontend\ndescription: Design\n---\n",
        );
        let off = root.join("cache/off/1.0");
        write(off.join("commands/nope.md"), "x");
        let elsewhere = root.join("cache/other/1.0");
        write(elsewhere.join("commands/there.md"), "x");
        let installed = serde_json::json!({ "version": 2, "plugins": {
            "code-review@official": [{ "scope": "user", "installPath": plugin }],
            "off@official": [{ "scope": "user", "installPath": off }],
            "other@official": [{ "scope": "project", "projectPath": root.join("not-here"), "installPath": elsewhere }],
        }});
        write(profile.join("plugins/installed_plugins.json"), &installed.to_string());
        write(profile.join("settings.json"), r#"{"enabledPlugins":{"off@official":false}}"#);
        write(project.join(".claude/commands/retomar.md"), "La del proyecto\n");

        let found = discover(std::slice::from_ref(&profile), &project);
        let named = |name: &str| found.iter().find(|c| c.name == name).cloned();
        let retomar = named("retomar").unwrap();
        assert_eq!(
            (retomar.origin, retomar.description.as_str()),
            (Origin::Project, "La del proyecto")
        );
        assert_eq!(named("git:sync").unwrap().description, "Sincronizar la rama");
        assert_eq!(named("branch-pr").unwrap().description, "Create PRs");
        assert!(named("hidden").is_none(), "a skill only the model may use is left out");
        let review = named("code-review:code-review").unwrap();
        assert_eq!(review.origin, Origin::Plugin("code-review".into()));
        assert!(named("code-review:frontend").is_some());
        assert!(named("off:nope").is_none(), "a plugin turned off is left out");
        assert!(named("other:there").is_none(), "a plugin of another project is left out");
        assert_eq!(named("clear").unwrap().origin, Origin::ClaudeCode);
        assert_eq!(found.iter().filter(|c| c.name == "retomar").count(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_profile_is_the_one_the_transcript_lives_in() {
        let root = scratch("profiles");
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        std::fs::create_dir_all(root.join(".claude-work")).unwrap();
        std::fs::write(root.join(".claude.json"), "{}").unwrap();
        let transcript = root.join(".claude-work/projects/C--w/abc.jsonl");
        assert_eq!(profiles(Some(&transcript), &root), [root.join(".claude-work")]);
        assert_eq!(profiles(None, &root), [root.join(".claude"), root.join(".claude-work")]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_he_types_narrows_the_list() {
        assert_eq!(typed("/cle"), Some("cle"));
        assert_eq!(typed("/"), Some(""));
        assert_eq!(typed("/clear ahora"), None, "past the word it is an argument");
        assert_eq!(typed("hola /x"), None);
        let all = built_in();
        let names: Vec<&str> = matching(&all, "re").iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names[..4], ["release-notes", "resume", "review", "rewind"]);
        assert!(names[4..].contains(&"security-review"), "a name that holds it comes after");
        assert_eq!(matching(&all, "").len(), all.len());
        assert_eq!(matching(&all, "CLEAR")[0].name, "clear");
    }
}
