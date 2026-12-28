//! Claude Code's record of the folders a person trusted, written by Hangar for the folders it
//! made itself, so Claude Code starts there without asking.
//!
//! Claude Code keeps that record in its global config file, `~/.claude.json`, or
//! `$CLAUDE_CONFIG_DIR/.claude.json` for another account, as
//! `projects["<folder>"].hasTrustDialogAccepted`. Its own "workspace has not been trusted"
//! message tells the user to set that field by hand, so writing it is a supported way in.
//! The folder's own entry is written, never a parent's: a trusted parent hides the dialog but
//! Claude Code still drops the folder's project settings, which it matches by exact path.
//!
//! Running Claude Code processes rewrite the same file whole (a temporary file renamed into
//! place), so the write here reads, changes one field, writes its own temporary file, and
//! renames it in only if the file still holds what was read; otherwise it starts over.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How many times a write starts over because Claude Code changed the file meanwhile.
const ATTEMPTS: u32 = 3;

/// One write at a time from this process, so two starts never rename over each other.
static WRITING: Mutex<()> = Mutex::new(());

/// What [`grant`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Granted {
    /// The folder was trusted already; the file was not touched.
    Already,
    /// The trust was written.
    Written,
    /// The account has no config file yet, so Claude Code has never run with it; nothing written.
    NoConfig,
}

/// The global config file of the account whose config folder is `config_dir`. The personal
/// account, `~/.claude`, keeps it beside that folder, as Claude Code does with no
/// `CLAUDE_CONFIG_DIR`.
pub fn config_file(config_dir: &Path, home: &Path) -> PathBuf {
    let personal = home.join(".claude");
    match crate::platform::same_place(config_dir, &personal) {
        true => home.join(".claude.json"),
        false => config_dir.join(".claude.json"),
    }
}

/// The key Claude Code files `folder` under in `projects`: the path with forward slashes on
/// Windows, as it writes them (`C:/Users/me/chats/x`).
pub fn project_key(folder: &Path, os: crate::platform::Os) -> String {
    let text = folder.to_string_lossy();
    match os {
        crate::platform::Os::Unix => text.into_owned(),
        crate::platform::Os::Windows => {
            let key =
                crate::platform::native_path(&text, os).trim_end_matches('\\').replace('\\', "/");
            // Claude Code writes the drive letter in capitals; another spelling is another folder.
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(drive), Some(':')) => format!("{}{}", drive.to_ascii_uppercase(), &key[1..]),
                _ => key,
            }
        }
    }
}

/// Marks `folder` trusted in the config file `file`, keeping every other field as it was.
pub fn grant(file: &Path, folder: &Path) -> Result<Granted> {
    let key = project_key(folder, crate::platform::Os::CURRENT);
    let _held = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    for _ in 0..ATTEMPTS {
        let before = match std::fs::read(file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Granted::NoConfig),
            Err(e) => return Err(e).with_context(|| format!("no pude leer {}", file.display())),
        };
        let Some(after) = trusted(&before, &key)? else { return Ok(Granted::Already) };
        if replace_if_unchanged(file, &before, &after)? {
            return Ok(Granted::Written);
        }
    }
    bail!("{} cambió mientras lo escribía", file.display())
}

/// The config text `text` with `key` trusted, or `None` when it already is.
fn trusted(text: &[u8], key: &str) -> Result<Option<Vec<u8>>> {
    let mut config: serde_json::Value =
        serde_json::from_slice(text).context("el config de Claude Code no es JSON")?;
    let Some(root) = config.as_object_mut() else {
        bail!("el config de Claude Code no es un objeto")
    };
    let projects = root.entry("projects").or_insert_with(|| serde_json::json!({}));
    let Some(projects) = projects.as_object_mut() else { bail!("`projects` no es un objeto") };
    let entry = projects.entry(key.to_string()).or_insert_with(|| serde_json::json!({}));
    let Some(entry) = entry.as_object_mut() else { bail!("el proyecto {key} no es un objeto") };
    if entry.get("hasTrustDialogAccepted") == Some(&serde_json::Value::Bool(true)) {
        return Ok(None);
    }
    entry.insert("hasTrustDialogAccepted".into(), serde_json::Value::Bool(true));
    let mut bytes = serde_json::to_vec_pretty(&config)?;
    bytes.push(b'\n');
    Ok(Some(bytes))
}

/// Puts `after` in place of `file` only if `file` still holds `before`; false when it changed.
fn replace_if_unchanged(file: &Path, before: &[u8], after: &[u8]) -> Result<bool> {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".hangar-{}.tmp", std::process::id()));
    let partial = file.with_file_name(name);
    std::fs::write(&partial, after)
        .with_context(|| format!("no pude escribir {}", partial.display()))?;
    let unchanged = std::fs::read(file).map(|now| now == before).unwrap_or(false);
    if !unchanged {
        let _ = std::fs::remove_file(&partial);
        return Ok(false);
    }
    if let Err(e) = std::fs::rename(&partial, file) {
        let _ = std::fs::remove_file(&partial);
        return Err(e).with_context(|| format!("no pude reemplazar {}", file.display()));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Os;

    /// A folder of its own under the system's temporary folder, removed by the caller.
    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hangar-trust-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read(file: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
    }

    #[test]
    fn a_new_folder_is_trusted_and_the_rest_of_the_file_stays() {
        let dir = scratch("new");
        let file = dir.join(".claude.json");
        let folder = dir.join("chats").join("demo");
        let text = r#"{"userID": "abc", "numStartups": 12,
            "projects": {"/other": {"hasTrustDialogAccepted": false, "allowedTools": ["Bash"]}}}"#;
        std::fs::write(&file, text).unwrap();

        assert_eq!(grant(&file, &folder).unwrap(), Granted::Written);

        let config = read(&file);
        let key = project_key(&folder, Os::CURRENT);
        assert_eq!(config["projects"][&key]["hasTrustDialogAccepted"], true);
        assert_eq!(config["userID"], "abc");
        assert_eq!(config["numStartups"], 12);
        assert_eq!(config["projects"]["/other"]["hasTrustDialogAccepted"], false);
        assert_eq!(config["projects"]["/other"]["allowedTools"][0], "Bash");
        let left: Vec<_> =
            std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "no temporary file stays behind: {left:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_seen_but_not_trusted_keeps_its_other_fields() {
        let dir = scratch("seen");
        let file = dir.join(".claude.json");
        let folder = dir.join("wt");
        let key = project_key(&folder, Os::CURRENT);
        let config = serde_json::json!({"projects": {key.clone(): {
            "hasTrustDialogAccepted": false, "lastCost": 1.5}}});
        std::fs::write(&file, config.to_string()).unwrap();

        assert_eq!(grant(&file, &folder).unwrap(), Granted::Written);

        let config = read(&file);
        assert_eq!(config["projects"][&key]["hasTrustDialogAccepted"], true);
        assert_eq!(config["projects"][&key]["lastCost"], 1.5);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_trusted_folder_leaves_the_file_byte_for_byte() {
        let dir = scratch("already");
        let file = dir.join(".claude.json");
        let folder = dir.join("wt");
        let key = project_key(&folder, Os::CURRENT);
        let text =
            format!("{{\"projects\":{{{key:?}:{{\"hasTrustDialogAccepted\":true}}}},\"z\":1}}");
        std::fs::write(&file, &text).unwrap();

        assert_eq!(grant(&file, &folder).unwrap(), Granted::Already);

        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_account_that_never_ran_gets_no_file() {
        let dir = scratch("none");
        let file = dir.join(".claude.json");

        assert_eq!(grant(&file, &dir.join("wt")).unwrap(), Granted::NoConfig);

        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_is_not_json_is_left_alone() {
        let dir = scratch("broken");
        let file = dir.join(".claude.json");
        std::fs::write(&file, "{ half").unwrap();

        assert!(grant(&file, &dir.join("wt")).is_err());

        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ half");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_changed_while_writing_is_not_overwritten() {
        let dir = scratch("race");
        let file = dir.join(".claude.json");
        std::fs::write(&file, r#"{"projects": {}}"#).unwrap();

        let changed = replace_if_unchanged(&file, br#"{"old": 1}"#, br#"{"new": 1}"#).unwrap();

        assert!(!changed);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"projects": {}}"#);
        let left: Vec<_> =
            std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "no temporary file stays behind: {left:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keys_are_spelled_as_claude_code_spells_them() {
        let windows = project_key(Path::new(r"C:\Users\me\hangar-chats\demo\"), Os::Windows);
        assert_eq!(windows, "C:/Users/me/hangar-chats/demo");
        let verbatim =
            project_key(Path::new(r"\\?\C:\Users\me\orca\workspaces\app\wt"), Os::Windows);
        assert_eq!(verbatim, "C:/Users/me/orca/workspaces/app/wt");
        assert_eq!(project_key(Path::new("/home/me/chats/demo"), Os::Unix), "/home/me/chats/demo");
        let lower = project_key(Path::new(r"c:\Users\me\orca\workspaces\app\wt"), Os::Windows);
        assert_eq!(lower, "C:/Users/me/orca/workspaces/app/wt");
    }

    #[test]
    fn a_grant_keeps_the_order_of_keys_and_the_digits_of_numbers() {
        let dir = scratch("order");
        let file = dir.join(".claude.json");
        let text = r#"{"zeta": 1, "alpha": 2, "lastCost": 0.1234567890123456789, "projects": {}}"#;
        std::fs::write(&file, text).unwrap();

        assert_eq!(grant(&file, &dir.join("demo")).unwrap(), Granted::Written);

        let after = std::fs::read_to_string(&file).unwrap();
        let zeta = after.find("\"zeta\"").unwrap();
        let alpha = after.find("\"alpha\"").unwrap();
        assert!(zeta < alpha, "keys keep their order: {after}");
        let cost: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(read(&file)["lastCost"], cost["lastCost"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_personal_account_keeps_its_file_beside_its_folder() {
        let home = Path::new("/h");
        assert_eq!(config_file(&home.join(".claude"), home), home.join(".claude.json"));
        assert_eq!(
            config_file(&home.join(".claude-work"), home),
            home.join(".claude-work").join(".claude.json")
        );
    }
}
