//! `hangar config` against a scratch profile with no daemon, so it writes the file itself.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Profile {
        let dir = std::env::temp_dir().join(format!("hangar-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config")).unwrap();
        Profile(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("config").join("config.json")
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hangar-cli"));
        command.arg("config").args(args).env("HANGAR_PROFILE", &self.0);
        command.env_remove("VISUAL").env_remove("EDITOR");
        command
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

const BASE: &str = r#"{
  "repos": [],
  "workspaces_dir": "/w",
  "command": "claude-wrapper",
  "mine": {"kept": true}
}"#;

#[test]
fn set_then_get_writes_only_that_key_and_keeps_the_rest() {
    let profile = Profile::new("set");
    write(&profile.file(), BASE);
    let set = profile.run(&["set", "appearance.theme", "light"]);
    assert!(set.status.success(), "{set:?}");
    assert_eq!(stdout(&profile.run(&["get", "appearance.theme"])), "light");
    assert_eq!(stdout(&profile.run(&["get", "appearance.theme", "--json"])), "\"light\"");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(profile.file()).unwrap()).unwrap();
    assert_eq!(saved["theme"], "light");
    assert_eq!(saved["command"], "claude-wrapper", "the wrapper stays");
    assert_eq!(saved["mine"]["kept"], true, "an unknown key stays");

    let unset = profile.run(&["unset", "appearance.theme"]);
    assert!(unset.status.success());
    assert_eq!(stdout(&profile.run(&["get", "appearance.theme"])), "dark");
}

#[test]
fn a_wrong_value_or_key_is_refused_and_the_file_is_untouched() {
    let profile = Profile::new("refused");
    write(&profile.file(), BASE);
    let wrong = profile.run(&["set", "appearance.theme", "purple"]);
    assert_eq!(wrong.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("dark, light"));
    let unknown = profile.run(&["get", "appearance.nope"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert_eq!(std::fs::read_to_string(profile.file()).unwrap(), BASE);
}

#[test]
fn list_json_names_every_key_with_its_default() {
    let profile = Profile::new("list");
    write(&profile.file(), BASE);
    let list = profile.run(&["list", "--json"]);
    let rows: serde_json::Value = serde_json::from_slice(&list.stdout).unwrap();
    let theme = rows.as_array().unwrap().iter().find(|r| r["key"] == "appearance.theme").unwrap();
    assert_eq!(
        (&theme["value"], &theme["default"], &theme["set"]),
        (&"dark".into(), &"dark".into(), &false.into())
    );
    let command = rows.as_array().unwrap().iter().find(|r| r["key"] == "agents.command").unwrap();
    assert_eq!(command["value"], "claude-wrapper");
    assert_eq!(command["applies"], "new-sessions");
}

#[test]
fn a_config_that_does_not_read_is_never_changed() {
    let profile = Profile::new("broken");
    write(&profile.file(), "{ \"repos\": [], ");
    let set = profile.run(&["set", "appearance.theme", "light"]);
    assert_eq!(set.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&set.stderr).contains("hangar config edit"));
    assert_eq!(std::fs::read_to_string(profile.file()).unwrap(), "{ \"repos\": [], ");
}

#[test]
fn agents_are_added_and_removed() {
    let profile = Profile::new("agents");
    write(&profile.file(), BASE);
    let add = profile.run(&["agents", "add", "mine", "my-agent", "--fast", "--name", "Mi agente"]);
    assert!(add.status.success(), "{add:?}");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(profile.file()).unwrap()).unwrap();
    assert_eq!(saved["agents"][0]["program"], "my-agent --fast");
    assert_eq!(saved["agents"][0]["name"], "Mi agente");
    assert!(stdout(&profile.run(&["agents", "list"])).contains("my-agent --fast"));
    assert!(profile.run(&["set", "agents.default", "mine"]).status.success());
    assert!(profile.run(&["agents", "remove", "mine"]).status.success());
    assert_eq!(stdout(&profile.run(&["get", "agents.default"])), "claude");
}

#[cfg(unix)]
#[test]
fn edit_keeps_a_valid_change_and_refuses_an_invalid_one() {
    use std::os::unix::fs::PermissionsExt;
    let profile = Profile::new("edit");
    write(&profile.file(), BASE);
    let script = profile.0.join("editor.sh");
    let make = |body: &str| {
        write(&script, &format!("#!/bin/sh\n{body}\n"));
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    // BSD sed on macOS needs an argument after -i and GNU sed refuses one, so no -i.
    make(
        r#"sed 's/"command": "claude-wrapper"/"command": "edited"/' "$1" > "$1.new" && mv "$1.new" "$1""#,
    );
    let good = profile.command(&["edit"]).env("EDITOR", &script).output().unwrap();
    assert!(good.status.success(), "{good:?}");
    assert_eq!(stdout(&profile.run(&["get", "agents.command"])), "edited");

    let before = std::fs::read_to_string(profile.file()).unwrap();
    make(r#"printf '{"repos": 5' > "$1""#);
    let bad = profile.command(&["edit"]).env("EDITOR", &script).output().unwrap();
    assert_eq!(bad.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("línea 1"));
    assert_eq!(std::fs::read_to_string(profile.file()).unwrap(), before);
}
