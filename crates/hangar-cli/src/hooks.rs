//! `hangar hooks install|remove`: the Claude Code hooks that report a session's state to
//! Hangar (`docs/hooks.md`), written into the user's `settings.json` by the installer.
//!
//! Merged, never replaced: the user's own hooks stay, an entry already there is not added
//! twice, and removing takes out only these commands.

use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// Each hook: the Claude Code event, its matcher, and the command it runs.
/// The session-name hook is not here: its command is the script's full path, see
/// `session_name_command`.
pub const HOOKS: [(&str, Option<&str>, &str); 5] = [
    ("SessionStart", None, "hangar status done || true"),
    ("UserPromptSubmit", None, "hangar status working || true"),
    ("PreToolUse", None, "hangar status working || true"),
    (
        "Notification",
        Some("permission_prompt|elicitation_dialog|elicitation_url_dialog|agent_needs_input"),
        "hangar status needs-you || true",
    ),
    ("Stop", None, "hangar status done || true"),
];

/// Whether any entry of `event` already runs `command`.
fn has(groups: &[Value], command: &str) -> bool {
    groups.iter().any(|group| {
        group["hooks"]
            .as_array()
            .is_some_and(|hooks| hooks.iter().any(|h| h["command"].as_str() == Some(command)))
    })
}

/// The script that names sessions, as every package installs it beside `hangar`.
const SESSION_NAME: &str = "hangar-session-name";

/// The session-name script installed with this `hangar`: beside it, or in the app bundle's
/// `Resources` on macOS. None when running from a build folder.
pub fn session_name_script() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let folder = exe.parent()?;
    let bundled = folder.parent().map(|contents| contents.join("Resources").join(SESSION_NAME));
    std::iter::once(folder.join(SESSION_NAME)).chain(bundled).find(|p| p.is_file())
}

/// The hook command that runs `script` by its full path: a bare name would run whatever
/// program by that name comes first on `PATH`. Single-quoted for the shell Claude Code runs
/// hooks in, with forward slashes, which Git Bash reads on Windows too.
pub fn session_name_command(script: &Path) -> String {
    session_name_command_for(script, cfg!(target_os = "macos"))
}

/// On a Mac without the Command Line Tools, `/usr/bin/python3` is a stub that opens Apple's
/// install dialog each time it runs, which would be on every prompt. Neither `command -v` nor
/// `xcode-select -p` opens it, so this checks for a real python3 before running the script.
const MACOS_PYTHON_CHECK: &str =
    r#"{ [ "$(command -v python3)" != /usr/bin/python3 ] || xcode-select -p >/dev/null 2>&1; }"#;

fn session_name_command_for(script: &Path, macos: bool) -> String {
    let text = script.to_string_lossy();
    // canonicalize spells Windows paths as \\?\C:\..., which Git Bash cannot run.
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text).replace('\\', "/");
    let run = format!("'{}' || true", text.replace('\'', r"'\''"));
    if macos { format!("{MACOS_PYTHON_CHECK} && {run}") } else { run }
}

/// Whether this Mac can run the session-name script: a python3 on PATH that is not Apple's
/// stub. Always true elsewhere, where the script's wrapper or shebang finds Python.
fn has_real_python() -> bool {
    if !cfg!(target_os = "macos") {
        return true;
    }
    let check = format!(r#"[ -n "$(command -v python3)" ] && {MACOS_PYTHON_CHECK}"#);
    std::process::Command::new("/bin/sh")
        .args(["-c", &check])
        .status()
        .is_ok_and(|status| status.success())
}

/// Whether `command` runs a session-name script, this install's or one written before.
fn is_session_name(command: &str) -> bool {
    command == "hangar-session-name || true"
        || command.ends_with(&format!("/{SESSION_NAME}' || true"))
}

/// Adds the hooks `settings` lacks and returns how many it changed. With the session-name
/// `script`, its hook replaces one that runs the script another way, such as by bare name.
pub fn install(settings: &mut Value, script: Option<&Path>) -> Result<usize, String> {
    let root = settings.as_object_mut().ok_or("settings.json no es un objeto")?;
    let hooks = root.entry("hooks").or_insert_with(|| Value::Object(Map::new()));
    let hooks = hooks.as_object_mut().ok_or("\"hooks\" en settings.json no es un objeto")?;
    let mut added = 0;
    for (event, matcher, command) in HOOKS {
        let groups = hooks.entry(event).or_insert_with(|| Value::Array(Vec::new()));
        let groups = groups.as_array_mut().ok_or(format!("\"{event}\" no es una lista"))?;
        if has(groups, command) {
            continue;
        }
        let mut group = json!({ "hooks": [{ "type": "command", "command": command }] });
        if let Some(matcher) = matcher {
            group["matcher"] = json!(matcher);
        }
        groups.push(group);
        added += 1;
    }
    if let Some(script) = script {
        let command = session_name_command(script);
        let groups = hooks.entry("UserPromptSubmit").or_insert_with(|| Value::Array(Vec::new()));
        let groups = groups.as_array_mut().ok_or("\"UserPromptSubmit\" no es una lista")?;
        for group in groups.iter_mut() {
            if let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                let before = list.len();
                list.retain(|h| {
                    h["command"].as_str().is_none_or(|c| c == command || !is_session_name(c))
                });
                added += before - list.len();
            }
        }
        groups.retain(|g| g["hooks"].as_array().is_none_or(|l| !l.is_empty()));
        if !has(groups, &command) {
            groups.push(json!({ "hooks": [{ "type": "command", "command": command }] }));
            added += 1;
        }
    }
    Ok(added)
}

/// Takes out every hook that runs one of these commands, and the entries and events it leaves
/// empty, and returns how many it took out.
pub fn remove(settings: &mut Value) -> usize {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else { return 0 };
    let ours = |h: &Value| {
        h["command"]
            .as_str()
            .is_some_and(|c| is_session_name(c) || HOOKS.iter().any(|(_, _, ours)| c == *ours))
    };
    let mut removed = 0;
    for groups in hooks.values_mut() {
        let Some(groups) = groups.as_array_mut() else { continue };
        for group in groups.iter_mut() {
            if let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                let before = list.len();
                list.retain(|h| !ours(h));
                removed += before - list.len();
            }
        }
        groups.retain(|g| g["hooks"].as_array().is_none_or(|l| !l.is_empty()));
    }
    hooks.retain(|_, groups| groups.as_array().is_none_or(|g| !g.is_empty()));
    if removed > 0
        && hooks.is_empty()
        && let Some(root) = settings.as_object_mut()
    {
        root.remove("hooks");
    }
    removed
}

/// Adds the hooks to the settings file at `path`, saying how many it added.
pub fn install_at(path: &Path) -> Result<String, String> {
    let script = session_name_script();
    edit(path, |s| install(s, script.as_deref())).map(|n| match n {
        0 => format!("los hooks de Hangar ya estaban en {}", path.display()),
        n => format!("agregué {n} hooks de Hangar a {}", path.display()),
    })
}

/// How many of the state hooks `settings` already runs, of how many there are, for the
/// window's settings screen.
pub fn installed(settings: &Value) -> (usize, usize) {
    let present = HOOKS
        .iter()
        .filter(|(event, _, command)| {
            settings["hooks"][*event].as_array().is_some_and(|groups| has(groups, command))
        })
        .count();
    (present, HOOKS.len())
}

/// The hooks of the settings file Claude Code reads by default, with that file, or why it
/// cannot be read.
pub fn installed_default() -> Result<(usize, usize, PathBuf), String> {
    let path = default_settings_path();
    let settings = match std::fs::read_to_string(&path) {
        Ok(text) if text.trim().is_empty() => Value::Object(Map::new()),
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| format!("{} no es JSON válido: {e}", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Object(Map::new()),
        Err(e) => return Err(format!("no pude leer {}: {e}", path.display())),
    };
    let (present, total) = installed(&settings);
    Ok((present, total, path))
}

/// The settings file Claude Code reads with no `--settings`: `$CLAUDE_CONFIG_DIR`'s, else
/// `~/.claude`'s.
pub fn default_settings_path() -> PathBuf {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| hangar_core::config::home().join(".claude"));
    dir.join("settings.json")
}

/// The settings file Claude Code reads: `--settings`, else [`default_settings_path`].
fn settings_path(args: &[String]) -> Result<PathBuf, String> {
    match args {
        [] => Ok(default_settings_path()),
        [flag, path] if flag == "--settings" => Ok(PathBuf::from(path)),
        _ => Err(USAGE.into()),
    }
}

const USAGE: &str = "usage: hangar hooks install|remove [--settings <settings.json>]";

/// How many `settings.json.bak-hangar-*` copies are kept: each install or removal writes one,
/// and every copy may hold the API keys in the file's `env`.
const BACKUPS_KEPT: usize = 3;

const BACKUP_PREFIX: &str = "settings.json.bak-hangar-";

/// Reads `path`, applies `change` and writes it back after a copy of the old file, only when
/// something changed. A file that is not valid JSON is left alone.
fn edit(
    path: &Path,
    change: impl FnOnce(&mut Value) -> Result<usize, String>,
) -> Result<usize, String> {
    // A settings.json linked from a dotfiles folder stays a link: the file it points to changes.
    let linked = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    let target = linked.then(|| std::fs::canonicalize(path).ok()).flatten();
    let path = target.as_deref().unwrap_or(path);
    let old = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("no pude leer {}: {e}", path.display())),
    };
    let mut settings = match old.as_deref().map(str::trim) {
        None | Some("") => json!({}),
        Some(text) => serde_json::from_str(text)
            .map_err(|e| format!("{} no es JSON válido, no lo toqué: {e}", path.display()))?,
    };
    let changed = change(&mut settings)?;
    if changed == 0 {
        return Ok(0);
    }
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("no pude crear {}: {e}", parent.display()))?;
    let permissions = std::fs::metadata(path).ok().map(|m| m.permissions());
    if let Some(old) = &old {
        let stamp = hangar_core::ids::now_ms();
        // Two edits in the same millisecond get the next free name.
        let saved = (stamp..stamp + 100).find_map(|n| {
            match write_new(&parent.join(format!("{BACKUP_PREFIX}{n}")), old, permissions.clone()) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                other => Some(other),
            }
        });
        saved
            .unwrap_or_else(|| Err(std::io::ErrorKind::AlreadyExists.into()))
            .map_err(|e| format!("no pude guardar la copia: {e}"))?;
        prune_backups(parent);
    }
    let text = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    // Written beside it and renamed over it, so Claude Code never reads a half-written file.
    let temp = parent.join(format!(
        ".settings.json.hangar-{}-{}",
        std::process::id(),
        hangar_core::ids::now_ms()
    ));
    let written = write_new(
        &temp,
        &format!(
            "{text}
"
        ),
        permissions,
    )
    .and_then(|()| std::fs::rename(&temp, path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("no pude escribir {}: {e}", path.display()));
    }
    Ok(changed)
}

/// Creates `path`, which must not exist, readable only by its owner until it gets
/// `permissions`, the ones of the file it copies: settings.json may hold API keys.
fn write_new(
    path: &Path,
    text: &str,
    permissions: Option<std::fs::Permissions>,
) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    if let Some(permissions) = permissions {
        std::fs::set_permissions(path, permissions)?;
    }
    Ok(())
}

/// Deletes all but the newest `BACKUPS_KEPT` copies in `folder`. Best effort: a copy that
/// cannot be deleted only costs disk.
fn prune_backups(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut backups: Vec<(u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let stamp = name.to_str()?.strip_prefix(BACKUP_PREFIX)?.parse().ok()?;
            Some((stamp, entry.path()))
        })
        .collect();
    backups.sort_unstable_by_key(|(stamp, _)| std::cmp::Reverse(*stamp));
    for (_, old) in backups.into_iter().skip(BACKUPS_KEPT) {
        let _ = std::fs::remove_file(old);
    }
}

/// `hangar hooks install|remove [--settings <file>]`.
pub fn run(args: &[String]) -> u8 {
    let result = match args.split_first() {
        Some((verb, rest)) if verb == "install" => settings_path(rest).and_then(|path| {
            if session_name_script().is_some() && !has_real_python() {
                eprintln!(
                    "no hay python3 en esta Mac, así que las sesiones no se nombran solas; \
                     xcode-select --install lo agrega, y el hook ya instalado lo usa"
                );
            }
            install_at(&path)
        }),
        Some((verb, rest)) if verb == "remove" => settings_path(rest).and_then(|path| {
            edit(&path, |s| Ok(remove(s))).map(|n| match n {
                0 => format!("no había hooks de Hangar en {}", path.display()),
                n => format!("quité {n} hooks de Hangar de {}", path.display()),
            })
        }),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(message) => {
            println!("{message}");
            0
        }
        Err(message) => {
            eprintln!("{message}");
            if message == USAGE { 2 } else { 1 }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_counts_the_state_hooks_a_settings_file_runs() {
        let mut settings = json!({});
        assert_eq!(installed(&settings), (0, HOOKS.len()));
        install(&mut settings, None).unwrap();
        assert_eq!(installed(&settings), (HOOKS.len(), HOOKS.len()));
        remove(&mut settings);
        assert_eq!(installed(&settings).0, 0);
    }

    fn commands(settings: &Value, event: &str) -> Vec<String> {
        settings["hooks"][event]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
            .filter_map(|h| h["command"].as_str().map(str::to_string))
            .collect()
    }

    #[test]
    fn installing_keeps_the_users_hooks_and_adds_each_of_ours_once() {
        let mut settings = json!({
            "model": "opus",
            "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "say listo" }] }] }
        });
        assert_eq!(install(&mut settings, Some(Path::new(SCRIPT))), Ok(6));
        assert_eq!(commands(&settings, "Stop"), ["say listo", "hangar status done || true"]);
        assert_eq!(
            commands(&settings, "UserPromptSubmit"),
            ["hangar status working || true".to_string(), ours(SCRIPT)]
        );
        assert_eq!(
            settings["hooks"]["Notification"][0]["matcher"],
            "permission_prompt|elicitation_dialog|elicitation_url_dialog|agent_needs_input"
        );
        assert_eq!(settings["model"], "opus", "the rest of the file is kept");
        assert_eq!(
            install(&mut settings, Some(Path::new(SCRIPT))),
            Ok(0),
            "a second install adds nothing"
        );
    }

    const SCRIPT: &str = "/opt/h/lib/hangar-session-name";

    /// The session-name hook this platform installs for `script`; macOS adds its python check.
    fn ours(script: &str) -> String {
        let run = format!("'{script}' || true");
        if cfg!(target_os = "macos") { format!("{MACOS_PYTHON_CHECK} && {run}") } else { run }
    }

    #[test]
    fn the_session_name_hook_runs_the_installed_script_by_its_full_path() {
        let mut settings = json!({ "hooks": { "UserPromptSubmit": [
            { "hooks": [{ "type": "command", "command": "hangar-session-name || true" }] },
            { "hooks": [{ "type": "command", "command": "'/old/hangar-session-name' || true" }] }
        ] } });
        assert_eq!(
            install(&mut settings, Some(Path::new(SCRIPT))),
            Ok(8),
            "5 added, 2 replaced by 1"
        );
        assert_eq!(
            commands(&settings, "UserPromptSubmit"),
            ["hangar status working || true".to_string(), ours(SCRIPT)],
            "no other way of running the script is left"
        );

        let mut kept = json!({ "hooks": { "UserPromptSubmit": [
            { "hooks": [{ "type": "command", "command": "hangar-session-name || true" }] }
        ] } });
        assert_eq!(install(&mut kept, None), Ok(5), "without the script, no session-name hook");
        assert_eq!(
            commands(&kept, "UserPromptSubmit"),
            ["hangar-session-name || true", "hangar status working || true"],
            "an entry the user set up by hand stays when there is nothing to replace it"
        );
        assert_eq!(remove(&mut kept), 6, "the 5 added and the one written by hand");
    }

    #[test]
    fn a_script_path_is_quoted_for_the_shell() {
        assert_eq!(
            session_name_command_for(
                Path::new("/Users/o'neil/Hangar $x/hangar-session-name"),
                false
            ),
            r"'/Users/o'\''neil/Hangar $x/hangar-session-name' || true"
        );
        assert_eq!(
            session_name_command_for(
                Path::new(r"\\?\C:\Users\a b\Hangar\bin\cli\hangar-session-name"),
                false
            ),
            "'C:/Users/a b/Hangar/bin/cli/hangar-session-name' || true"
        );
    }

    #[test]
    fn on_macos_the_hook_runs_the_script_only_with_a_real_python() {
        let script = Path::new("/Applications/Hangar.app/Contents/Resources/hangar-session-name");
        let command = session_name_command_for(script, true);
        assert_eq!(
            command,
            format!(
                "{MACOS_PYTHON_CHECK} && '/Applications/Hangar.app/Contents/Resources/\
                 hangar-session-name' || true"
            )
        );
        assert!(is_session_name(&command), "remove and reinstall still recognize it");
        assert!(!session_name_command_for(script, false).contains("xcode-select"));
    }

    #[test]
    fn removing_takes_out_only_ours_and_what_it_left_empty() {
        let mut settings = json!({
            "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "say listo" }] }] }
        });
        install(&mut settings, Some(Path::new(SCRIPT))).unwrap();
        assert_eq!(remove(&mut settings), 6);
        assert_eq!(
            settings,
            json!({ "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "say listo" }] }] } })
        );
    }

    #[test]
    fn a_settings_file_is_backed_up_written_once_and_never_touched_when_broken() {
        let dir = std::env::temp_dir().join(format!("hangar-hooks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let flag = |p: &Path| vec!["--settings".to_string(), p.display().to_string()];

        assert_eq!(run(&[vec!["install".into()], flag(&path)].concat()), 0);
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(commands(&written, "PreToolUse"), ["hangar status working || true"]);
        let backups = || {
            std::fs::read_dir(&dir)
                .unwrap()
                .filter(|e| {
                    e.as_ref()
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .starts_with("settings.json.bak")
                })
                .count()
        };
        assert_eq!(backups(), 0, "a missing file has nothing to back up");

        assert_eq!(run(&[vec!["install".into()], flag(&path)].concat()), 0);
        assert_eq!(backups(), 0, "nothing changed, nothing written");

        assert_eq!(run(&[vec!["remove".into()], flag(&path)].concat()), 0);
        assert_eq!(backups(), 1, "the file before the change is kept");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}\n");

        std::fs::write(&path, "{ roto").unwrap();
        assert_eq!(run(&[vec!["install".into()], flag(&path)].concat()), 1);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "{ roto",
            "a broken file is left alone"
        );
        assert_eq!(run(&["install".into(), "--otra".into()]), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hangar-hooks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn only_the_newest_copies_are_kept_and_no_temporary_file_is_left() {
        let dir = scratch("prune");
        let path = dir.join("settings.json");
        std::fs::write(&path, "{}").unwrap();
        let flag = vec!["--settings".to_string(), path.display().to_string()];
        for _ in 0..5 {
            assert_eq!(run(&[vec!["install".into()], flag.clone()].concat()), 0);
            assert_eq!(run(&[vec!["remove".into()], flag.clone()].concat()), 0);
        }
        let left = names(&dir);
        let backups = left.iter().filter(|n| n.starts_with(BACKUP_PREFIX)).count();
        assert_eq!(backups, BACKUPS_KEPT, "{left:?}");
        assert_eq!(left.len(), BACKUPS_KEPT + 1, "only the copies and the file: {left:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_copy_and_the_new_file_keep_a_private_files_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("mode");
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"env":{"ANTHROPIC_API_KEY":"x"}}"#).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let flag = vec!["--settings".to_string(), path.display().to_string()];
        assert_eq!(run(&[vec!["install".into()], flag].concat()), 0);
        for name in names(&dir) {
            let mode = std::fs::metadata(dir.join(&name)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_settings_file_stays_a_link() {
        let dir = scratch("link");
        let real = dir.join("dotfiles-settings.json");
        std::fs::write(&real, "{}").unwrap();
        let path = dir.join("settings.json");
        std::os::unix::fs::symlink(&real, &path).unwrap();
        let flag = vec!["--settings".to_string(), path.display().to_string()];
        assert_eq!(run(&[vec!["install".into()], flag].concat()), 0);
        assert!(std::fs::symlink_metadata(&path).unwrap().file_type().is_symlink());
        assert!(std::fs::read_to_string(&real).unwrap().contains("hangar status"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
