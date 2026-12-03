//! `hangar config`: reads and changes `config.json` by setting name, with the rules the
//! window's settings screen follows (`hangar_core::settings`). While `hangard` runs it owns
//! the file, so a change goes through it; with no daemon the file is written here, whole and
//! atomically.

use hangar_core::config::{self, Config};
use hangar_core::settings::{self, Found};
use serde_json::Value;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "usage:
  hangar config path              print where config.json is
  hangar config list [--json]     every setting with its value and its default
  hangar config get <key> [--json]
  hangar config set <key> <value> change a setting, checked as the settings screen checks it
  hangar config unset <key>       put a setting back to its default
  hangar config edit              open config.json in $VISUAL or $EDITOR and check it on close
  hangar config agents list
  hangar config agents add <id> <command...> [--name <name>]
  hangar config agents remove <id>
keys are dotted, like appearance.theme; docs/config.md lists them all";

pub const VOICE_USAGE: &str = "usage: hangar voice on|off [<id|query>]
  with no session, turns reading turns aloud on or off for every session;
  with one, only for that session (the global switch still has to be on)";

/// `hangar voice on|off [session]`: the switches of reading turns aloud.
pub fn voice(args: &[String]) -> u8 {
    let (on, session) = match args.split_first() {
        Some((word, rest)) if word == "on" || word == "off" => (word == "on", rest.join(" ")),
        _ => {
            eprintln!("{VOICE_USAGE}");
            return 2;
        }
    };
    let result = match session.trim() {
        "" => change(|doc| settings::set(doc, &settings::find("speech.enabled")?, &on.to_string())),
        query => hangar_core::control::cli::session_id(query)
            .and_then(|id| change(|doc| set_muted(doc, &id, !on))),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// Adds `session` to the sessions read in silence, or takes it out.
fn set_muted(doc: &mut Value, session: &str, muted: bool) -> Result<(), String> {
    let mut config = settings::read(doc)?;
    match muted {
        true => _ = config.speech.muted.insert(session.to_string()),
        false => _ = config.speech.muted.remove(session),
    }
    let speech = serde_json::to_value(&config.speech).map_err(|e| e.to_string())?;
    let fields = doc.as_object_mut().ok_or("config.json no es un objeto JSON")?;
    match config.speech.is_default() {
        true => _ = fields.remove("speech"),
        false => _ = fields.insert("speech".into(), speech),
    }
    Ok(())
}

/// `hangar config ...`.
pub fn run(args: &[String]) -> u8 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["path"] => {
            println!("{}", Config::path().display());
            Ok(())
        }
        ["list"] => list(false),
        ["list", "--json"] => list(true),
        ["get", key] => get(key, false),
        ["get", key, "--json"] | ["get", "--json", key] => get(key, true),
        ["set", key, value @ ..] if !value.is_empty() => set(key, &value.join(" ")),
        ["unset", key] => change(|doc| settings::unset(doc, &settings::find(key)?)),
        ["edit"] => edit(),
        ["agents"] | ["agents", "list"] => agents(),
        ["agents", "add", id, rest @ ..] => add_agent(id, rest),
        ["agents", "remove", id] => remove_agent(id),
        ["-h" | "--help" | "help"] | [] => {
            println!("{USAGE}");
            return 0;
        }
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            if message == USAGE { 2 } else { 1 }
        }
    }
}

/// The text of `config.json` and its JSON: the defaults when there is no file yet.
fn read_file(path: &Path) -> Result<(Option<String>, Value), String> {
    match std::fs::read_to_string(path) {
        Ok(text) => match settings::check_text(&text, None) {
            Ok((doc, _)) => Ok((Some(text), doc)),
            // A value an older Hangar accepted is still read; only a file that does not load
            // stops here.
            Err(problem) => match serde_json::from_str::<Config>(&text) {
                Ok(_) => serde_json::from_str(&text)
                    .map(|doc| (Some(text), doc))
                    .map_err(|e| e.to_string()),
                Err(_) => Err(format!(
                    "{problem}\nArreglalo con `hangar config edit` antes de cambiar nada"
                )),
            },
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let doc = serde_json::to_value(Config::defaults()).map_err(|e| e.to_string())?;
            Ok((None, doc))
        }
        Err(e) => Err(format!("no pude leer {}: {e}", path.display())),
    }
}

fn list(json: bool) -> Result<(), String> {
    let (_, doc) = read_file(&Config::path())?;
    let rows = settings::list(&doc);
    if json {
        let out: Vec<Value> = rows
            .iter()
            .map(|row| {
                serde_json::json!({
                    "key": row.name,
                    "value": row.value,
                    "default": row.default,
                    "set": row.set,
                    "applies": row.applies.slug(),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?);
        return Ok(());
    }
    let width = rows.iter().map(|r| r.name.chars().count()).max().unwrap_or(0);
    for row in rows {
        // A list of folders would fill the screen; `get` and `--json` give it whole.
        let value = match row.value.as_array() {
            Some(items) if items.len() > 3 => {
                format!("{} carpetas (hangar config get {})", items.len(), row.name)
            }
            _ => settings::show(&row.value),
        };
        let mark = match row.set {
            true => format!("   (por defecto: {})", settings::show(&row.default)),
            false => "   (por defecto)".to_string(),
        };
        println!("{:width$}  {value}{mark}", row.name);
    }
    Ok(())
}

fn get(key: &str, json: bool) -> Result<(), String> {
    let found = settings::find(key)?;
    let (_, doc) = read_file(&Config::path())?;
    let value = settings::get(&doc, &found);
    match json {
        true => println!("{value}"),
        false => println!("{}", settings::show(&value)),
    }
    Ok(())
}

fn set(key: &str, value: &str) -> Result<(), String> {
    let found = settings::find(key)?;
    change(|doc| settings::set(doc, &found, value))?;
    let (_, doc) = read_file(&Config::path())?;
    if let Found::Key(key) = &found {
        println!(
            "{} = {} ({})",
            key.name,
            settings::show(&settings::get(&doc, &found)),
            key.applies.label()
        );
    }
    Ok(())
}

/// Applies `edit` to the config and saves it: through the daemon when one runs, else into
/// the file.
fn change(edit: impl FnOnce(&mut Value) -> Result<(), String>) -> Result<(), String> {
    let path = Config::path();
    let (_, before) = read_file(&path)?;
    let mut after = before.clone();
    edit(&mut after)?;
    if after == before {
        return Ok(());
    }
    save(&path, &before, &after, None)
}

/// Saves `after`, changed from `before`. `text` is the user's own text of `after`, written as
/// it is when no daemon runs.
fn save(path: &Path, before: &Value, after: &Value, text: Option<&str>) -> Result<(), String> {
    match hangar_client::save_settings(&hangar_client::endpoint(), before, after) {
        Ok(answer) => answer.map_err(|e| format!("hangard no lo guardó: {e}")),
        Err(_) => {
            let pretty;
            let bytes = match text {
                Some(text) => text.as_bytes(),
                None => {
                    pretty = serde_json::to_string_pretty(after).map_err(|e| e.to_string())?;
                    pretty.as_bytes()
                }
            };
            config::write_atomic(path, bytes)
                .map_err(|e| format!("no pude escribir {}: {e}", path.display()))
        }
    }
}

/// `hangar config edit`: the user edits a copy beside `config.json`; it replaces the config
/// only when it reads and follows every rule, so the real file never holds a broken edit.
fn edit() -> Result<(), String> {
    let path = Config::path();
    let (text, before) = read_file(&path)?;
    let original = match text {
        Some(text) => text,
        None => serde_json::to_string_pretty(&before).map_err(|e| e.to_string())?,
    };
    let copy = path.with_file_name("config.edit.json");
    config::write_atomic(&copy, original.as_bytes())
        .map_err(|e| format!("no pude preparar {}: {e}", copy.display()))?;
    loop {
        open_editor(&copy)?;
        let edited = std::fs::read_to_string(&copy)
            .map_err(|e| format!("no pude leer {}: {e}", copy.display()))?;
        if edited == original {
            let _ = std::fs::remove_file(&copy);
            println!("sin cambios");
            return Ok(());
        }
        match settings::check_text(&edited, Some(&before)) {
            Ok((after, _)) => {
                save(&path, &before, &after, Some(&edited))?;
                let _ = std::fs::remove_file(&copy);
                println!("guardado en {}", path.display());
                return Ok(());
            }
            Err(problem) => {
                eprintln!("{problem}");
                if !ask_again() {
                    return Err(format!(
                        "config.json quedó como estaba; tu versión está en {}",
                        copy.display()
                    ));
                }
            }
        }
    }
}

fn ask_again() -> bool {
    if !std::io::stdin().is_terminal() {
        return false;
    }
    eprint!("¿Volver a editarlo? [S/n] ");
    let mut answer = String::new();
    let _ = std::io::stdin().read_line(&mut answer);
    !matches!(answer.trim().to_lowercase().as_str(), "n" | "no")
}

/// The editor command: `$VISUAL`, then `$EDITOR`, then the system's own, which waits.
fn editor_command() -> Vec<String> {
    let named = ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.trim().is_empty());
    if let Some(command) = named {
        return split_command(&command);
    }
    let fallback: &[&str] = if cfg!(windows) {
        &["notepad"]
    } else if cfg!(target_os = "macos") {
        &["open", "-W", "-t"]
    } else if hangar_core::agent::installed("nano") {
        &["nano"]
    } else {
        &["vi"]
    };
    fallback.iter().map(|s| s.to_string()).collect()
}

/// An editor setting as a program and its arguments: a value that names a file is that one
/// program even with spaces in its path, and quotes keep words together, as in
/// `"C:\Program Files\Editor\editor.exe" --wait`.
fn split_command(value: &str) -> Vec<String> {
    let value = value.trim();
    if Path::new(value).is_file() {
        return vec![value.to_string()];
    }
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut started = false;
    for c in value.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

fn open_editor(file: &Path) -> Result<(), String> {
    let command = editor_command();
    let (program, args) = command.split_first().ok_or("no hay editor")?;
    let status = editor_process(program, args, file)
        .status()
        .map_err(|e| format!("no pude abrir el editor «{program}»: {e}"))?;
    match status.success() {
        true => Ok(()),
        false => Err(format!("el editor «{program}» terminó con error ({status})")),
    }
}

/// The process that opens `file` in `program`; on Windows a script such as `code.cmd` runs
/// through `cmd /C`.
fn editor_process(program: &str, args: &[String], file: &Path) -> std::process::Command {
    #[cfg(windows)]
    {
        let script = Path::new(program)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
        if script {
            use std::os::windows::process::CommandExt;
            // cmd drops the outer pair of quotes of what follows /C, so the whole line gets
            // one more pair and each part keeps its own, spaces in the paths included.
            let mut line = format!("\"{program}\"");
            for arg in args.iter().map(String::as_str).chain([&*file.to_string_lossy()]) {
                line.push_str(&format!(" \"{arg}\""));
            }
            let mut command = std::process::Command::new("cmd");
            command.arg("/C").raw_arg(format!("\"{line}\""));
            return command;
        }
    }
    let mut command = std::process::Command::new(PathBuf::from(program));
    command.args(args).arg(file);
    command
}

fn agents() -> Result<(), String> {
    let (_, doc) = read_file(&Config::path())?;
    let config = settings::read(&doc)?;
    let registry = config.registry();
    let default = config.default_run().unwrap_or_else(|| "claude".into());
    for profile in registry.all() {
        let builtin = hangar_core::agent::Registry::builtin().get(&profile.id).is_some();
        let changed = config.agents.iter().any(|a| a.id == profile.id);
        let origin = match (builtin, changed) {
            (true, false) => "incluido",
            (true, true) => "incluido, cambiado",
            (false, _) => "agregado",
        };
        let program = match profile.id.as_str() {
            "claude" => config.command.as_str(),
            _ => profile.program.as_str(),
        };
        let found = match hangar_core::agent::installed(program) {
            true => "instalado",
            false => "no está en el PATH",
        };
        let star = if profile.id == default { "*" } else { " " };
        let accounts = profile
            .account
            .as_ref()
            .map(|a| format!(", cuentas por {}", a.env))
            .unwrap_or_default();
        println!(
            "{star} {:14} {:12} {program}   ({origin}, {found}{accounts})",
            profile.id, profile.name
        );
    }
    println!("* el agente por defecto (agents.default)");
    Ok(())
}

fn add_agent(id: &str, rest: &[&str]) -> Result<(), String> {
    let (mut program, mut name): (Vec<&str>, Option<String>) = (Vec::new(), None);
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match *word {
            "--name" => {
                name = Some(words.next().ok_or("falta el nombre después de --name")?.to_string())
            }
            other => program.push(other),
        }
    }
    let program = program.join(" ");
    change(|doc| settings::add_agent(doc, id, &program, name.as_deref()))?;
    println!("listo: `hangar new --agent {id}` lo abre");
    Ok(())
}

fn remove_agent(id: &str) -> Result<(), String> {
    let mut removed = false;
    change(|doc| settings::remove_agent(doc, id).map(|r| removed = r))?;
    match removed {
        true => println!("listo: {id} ya no tiene cambios en config.json"),
        false => println!("config.json no tenía nada de {id}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muting_a_session_adds_it_and_unmuting_takes_the_section_away() {
        let mut doc = serde_json::json!({"repos": [], "workspaces_dir": "/w", "command": "claude"});
        let before = doc.clone();
        set_muted(&mut doc, "abc", true).unwrap();
        assert_eq!(doc["speech"]["muted"], serde_json::json!(["abc"]));
        set_muted(&mut doc, "abc", false).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn an_editor_setting_keeps_quoted_words_and_a_path_with_spaces_together() {
        assert_eq!(split_command("code --wait"), ["code", "--wait"]);
        assert_eq!(
            split_command(r#""C:\Program Files\Ed\ed.exe" --wait"#),
            [r"C:\Program Files\Ed\ed.exe", "--wait"]
        );
        let dir = std::env::temp_dir().join(format!("hangar editor {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("my editor.sh");
        std::fs::write(&script, "").unwrap();
        let named = script.to_string_lossy().into_owned();
        assert_eq!(split_command(&named), [named]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_command_prints_the_usage_with_exit_2() {
        assert_eq!(run(&["frobnicate".to_string()]), 2);
        assert_eq!(run(&["set".to_string(), "appearance.theme".to_string()]), 2);
    }
}
