//! The client against the real `hangard` on a scratch profile: a session it wakes keeps
//! running after its client goes, and the next client finds its screen.

use hangar_client::{Client, Event, Options};
use hangar_proto::Endpoint;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const MARKER: &str = "HANGAR-CLIENT-E2E";
const WAIT: Duration = Duration::from_secs(90);

struct Scratch {
    root: PathBuf,
    daemon: Option<Child>,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// `hangard` sits beside this test's folder in the target directory once the workspace is
/// built, which `cargo test --workspace` does before running anything.
fn hangard() -> PathBuf {
    let exe = std::env::current_exe().expect("the test knows where it runs");
    let name = format!("hangard{}", std::env::consts::EXE_SUFFIX);
    // The test sits a few folders below the profile's folder, how many depends on cargo.
    let found = exe.ancestors().skip(1).map(|dir| dir.join(&name)).find(|path| path.is_file());
    found.unwrap_or_else(|| {
        panic!("no {name} above {}: build it with cargo build -p hangard", exe.display())
    })
}

fn start(endpoint: &Endpoint) -> (Client, Receiver<Event>) {
    let options = Options { client: "e2e".into(), window: false };
    Client::start(endpoint.clone(), options, || ()).unwrap()
}

fn event<T>(rx: &Receiver<Event>, what: &str, mut pick: impl FnMut(Event) -> Option<T>) -> T {
    let until = Instant::now() + WAIT;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(event) => {
                if let Some(found) = pick(event) {
                    return found;
                }
            }
            Err(_) => break,
        }
    }
    panic!("never heard {what}");
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + WAIT;
    while Instant::now() < until {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("never saw {what}");
}

/// Whether the latest list says `session` is asleep.
fn asleep(rx: &Receiver<Event>, client: &Client, session: &str) -> bool {
    let asked = client.list();
    event(rx, "the list", |e| match e {
        Event::Sessions { id: Some(id), snapshot, .. } if id == asked => {
            let listed = snapshot.sessions.iter().find(|s| s.id == session).cloned();
            Some(listed.expect("the saved session is listed").asleep)
        }
        _ => None,
    })
}

#[test]
fn a_woken_session_outlives_its_client_and_the_next_one_sees_its_screen() {
    let root = std::env::temp_dir().join(format!("hangar-client-e2e-{}", std::process::id()));
    let mut scratch = Scratch { root: root.clone(), daemon: None };
    let (profile, folder) = (root.join("profile"), root.join("work"));
    std::fs::create_dir_all(profile.join("config")).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let config = serde_json::json!({
        "repos": [],
        "workspaces_dir": root.join("workspaces"),
        "command": format!("echo {MARKER}"),
        "chats_dir": root.join("chats"),
        "phone": {"enabled": false},
        "panes": [{"id": "saved", "cwd": folder, "name": "saved"}],
    });
    std::fs::write(profile.join("config/config.json"), config.to_string()).unwrap();
    let daemon = Command::new(hangard())
        .arg("--profile")
        .arg(&profile)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    scratch.daemon = Some(daemon);
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let endpoint = Endpoint::for_state(&profile.join("state"), false, &user);

    let (first, rx) = start(&endpoint);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    assert!(asleep(&rx, &first, "saved"), "a saved session starts asleep");
    let screen = first.attach("saved", 100, 30, None);
    event(&rx, "the attach", |e| matches!(e, Event::Attached { asleep: true, .. }).then_some(()));
    let woke = first.wake("saved");
    event(&rx, "the wake", |e| match e {
        Event::Done { id, ok, message } if id == woke => {
            assert!(ok, "{message}");
            Some(())
        }
        _ => None,
    });
    wait_until("the marker", || screen.text().contains(MARKER));
    first.stop();
    drop(rx);

    let (second, rx) = start(&endpoint);
    event(&rx, "the second connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    assert!(!asleep(&rx, &second, "saved"), "the session kept running");
    let again = second.attach("saved", 100, 30, None);
    event(&rx, "the second attach", |e| {
        matches!(e, Event::Attached { asleep: false, .. }).then_some(())
    });
    wait_until("the marker in the snapshot", || again.text().contains(MARKER));
    second.stop();
}

/// The saved record of `session` in the latest list.
fn record(rx: &Receiver<Event>, client: &Client, session: &str) -> hangar_client::SessionRecord {
    let asked = client.list();
    event(rx, "the list", |e| match e {
        Event::Sessions { id: Some(id), records, .. } if id == asked => {
            Some(records.into_iter().find(|r| r.id == session).expect("the record is listed"))
        }
        _ => None,
    })
}

#[test]
fn the_reported_conversation_resumes_and_window_marks_are_saved() {
    let root = std::env::temp_dir().join(format!("hangar-client-resume-{}", std::process::id()));
    let mut scratch = Scratch { root: root.clone(), daemon: None };
    let (profile, folder) = (root.join("profile"), root.join("work"));
    std::fs::create_dir_all(profile.join("config")).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    // A fake `claude` that prints the arguments it was started with.
    let config = serde_json::json!({
        "repos": [],
        "workspaces_dir": root.join("workspaces"),
        "command": "echo HANGAR-ARGS",
        "chats_dir": root.join("chats"),
        "phone": {"enabled": false},
        "panes": [{"id": "saved", "cwd": folder, "name": "saved"}],
    });
    let config_file = profile.join("config/config.json");
    std::fs::write(&config_file, config.to_string()).unwrap();
    let daemon = Command::new(hangard())
        .arg("--profile")
        .arg(&profile)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    scratch.daemon = Some(daemon);
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let endpoint = Endpoint::for_state(&profile.join("state"), false, &user);

    let (first, rx) = start(&endpoint);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    assert_eq!(record(&rx, &first, "saved").claude_session, None);
    // What Claude Code's hook writes once the conversation has an id.
    let reported = profile.join("state/claude-session");
    std::fs::create_dir_all(&reported).unwrap();
    std::fs::write(reported.join("saved"), "c0ffee\n").unwrap();
    wait_until("the reported conversation in the list", || {
        record(&rx, &first, "saved").claude_session.as_deref() == Some("c0ffee")
    });
    let marked = first.update("saved", Some(true), Some(true), None);
    event(&rx, "the update", |e| match e {
        Event::Done { id, ok, message } if id == marked => {
            assert!(ok, "{message}");
            Some(())
        }
        _ => None,
    });
    let saved = record(&rx, &first, "saved");
    assert!(saved.unread && saved.chatting, "{saved:?}");
    let on_disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config_file).unwrap()).unwrap();
    let pane = &on_disk["panes"][0];
    assert_eq!(
        (&pane["claude_session"], &pane["unread"], &pane["chatting"]),
        (&serde_json::json!("c0ffee"), &serde_json::json!(true), &serde_json::json!(true))
    );
    first.stop();
    drop(rx);

    let (second, rx) = start(&endpoint);
    event(&rx, "the second connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    let screen = second.attach("saved", 100, 30, None);
    event(&rx, "the attach", |e| matches!(e, Event::Attached { asleep: true, .. }).then_some(()));
    let woke = second.wake("saved");
    event(&rx, "the wake", |e| match e {
        Event::Done { id, ok, message } if id == woke => {
            assert!(ok, "{message}");
            Some(())
        }
        _ => None,
    });
    wait_until("the resumed conversation", || {
        screen.text().contains("HANGAR-ARGS --resume c0ffee")
    });
    second.stop();
}

/// The answer to request `asked`, which must succeed.
fn done(rx: &Receiver<Event>, asked: u64, what: &str) {
    event(rx, what, |e| match e {
        Event::Done { id, ok, message } if id == asked => {
            assert!(ok, "{what}: {message}");
            Some(())
        }
        _ => None,
    });
}

#[test]
fn a_window_s_saved_view_survives_the_daemon_s_later_saves_and_a_stale_window() {
    let root = std::env::temp_dir().join(format!("hangar-client-config-{}", std::process::id()));
    let mut scratch = Scratch { root: root.clone(), daemon: None };
    let (profile, folder) = (root.join("profile"), root.join("work"));
    std::fs::create_dir_all(profile.join("config")).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let config = serde_json::json!({
        "repos": [],
        "workspaces_dir": root.join("workspaces"),
        "command": format!("echo {MARKER}"),
        "chats_dir": root.join("chats"),
        "phone": {"enabled": false},
        "panes": [{"id": "saved", "cwd": folder, "name": "saved"}],
    });
    let config_file = profile.join("config/config.json");
    std::fs::write(&config_file, config.to_string()).unwrap();
    let loaded: hangar_core::config::Config = serde_json::from_value(config).unwrap();
    let daemon = Command::new(hangard())
        .arg("--profile")
        .arg(&profile)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    scratch.daemon = Some(daemon);
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let endpoint = Endpoint::for_state(&profile.join("state"), false, &user);
    let on_disk = || -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(&config_file).unwrap()).unwrap()
    };

    let (window, rx) = start(&endpoint);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    window.config_loaded(&loaded);
    let mut mine = loaded.clone();
    mine.views.push(hangar_core::config::ViewRecord { name: "mine".into(), ..Default::default() });
    done(&rx, window.save_config(&mine), "the saved view");
    assert_eq!(on_disk()["views"][0]["name"], "mine");

    // What `hangar rename-session` writes; the daemon saves the config again for it.
    let renames = profile.join("state/rename");
    std::fs::create_dir_all(&renames).unwrap();
    std::fs::write(renames.join("saved"), "renamed").unwrap();
    wait_until("the rename in config.json", || on_disk()["panes"][0]["name"] == "renamed");
    assert_eq!(on_disk()["views"][0]["name"], "mine", "the daemon's save kept the view");

    // A second window that loaded the config before the view was saved changes a filter.
    let (stale, rx2) = start(&endpoint);
    event(&rx2, "the second connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    stale.config_loaded(&loaded);
    let mut filtered = loaded.clone();
    filtered.filters.unread = true;
    done(&rx2, stale.save_config(&filtered), "the stale window's filter");
    let saved = on_disk();
    assert_eq!(saved["filters"]["unread"], true);
    assert_eq!(saved["views"][0]["name"], "mine", "the stale copy kept the view");
    assert_eq!(saved["panes"][0]["name"], "renamed", "a window never writes the sessions");
    window.stop();
    stale.stop();
}

/// How many threads the process runs now.
fn threads(pid: u32) -> usize {
    if cfg!(windows) {
        let asked = format!("(Get-Process -Id {pid}).Threads.Count");
        let out = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &asked])
            .output()
            .expect("powershell answers");
        return String::from_utf8_lossy(&out.stdout).trim().parse().expect("a thread count");
    }
    if cfg!(target_os = "macos") {
        // One line per thread after the header.
        let out = Command::new("ps").args(["-M", "-p", &pid.to_string()]).output().unwrap();
        return String::from_utf8_lossy(&out.stdout).lines().count().saturating_sub(1);
    }
    std::fs::read_dir(format!("/proc/{pid}/task")).expect("the process is there").count()
}

#[test]
fn forty_clients_started_and_stopped_in_one_process_leave_the_daemon_as_it_was() {
    let root = std::env::temp_dir().join(format!("hangar-client-many-{}", std::process::id()));
    let mut scratch = Scratch { root: root.clone(), daemon: None };
    let profile = root.join("profile");
    std::fs::create_dir_all(profile.join("config")).unwrap();
    let config = serde_json::json!({
        "repos": [], "workspaces_dir": root.join("workspaces"), "command": "echo hi",
        "chats_dir": root.join("chats"),
        "phone": {"enabled": false},
    });
    std::fs::write(profile.join("config/config.json"), config.to_string()).unwrap();
    let daemon = Command::new(hangard())
        .arg("--profile")
        .arg(&profile)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = daemon.id();
    scratch.daemon = Some(daemon);
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let endpoint = Endpoint::for_state(&profile.join("state"), false, &user);

    let (probe, rx) = start(&endpoint);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    let before = threads(pid);
    for _ in 0..40 {
        let (client, rx) = start(&endpoint);
        event(&rx, "a connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
        client.stop();
    }
    // Each connection costs the daemon two threads, so a leak shows as about eighty.
    wait_until("the daemon back to its threads", || threads(pid) <= before + 4);
    probe.stop();
}

#[test]
fn the_phone_token_hangar_phone_reads_survives_the_daemon_s_next_save() {
    let root = std::env::temp_dir().join(format!("hangar-client-phone-{}", std::process::id()));
    let mut scratch = Scratch { root: root.clone(), daemon: None };
    let (profile, folder) = (root.join("profile"), root.join("work"));
    std::fs::create_dir_all(profile.join("config")).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let config = serde_json::json!({
        "repos": [], "workspaces_dir": root.join("workspaces"), "command": "echo hi",
        "chats_dir": root.join("chats"), "phone": {"enabled": false},
        "panes": [{"id": "saved", "cwd": folder, "name": "saved"}],
    });
    let config_file = profile.join("config/config.json");
    std::fs::write(&config_file, config.to_string()).unwrap();
    let daemon = Command::new(hangard())
        .arg("--profile")
        .arg(&profile)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    scratch.daemon = Some(daemon);
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let endpoint = Endpoint::for_state(&profile.join("state"), false, &user);
    let (window, rx) = start(&endpoint);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));

    let settings = hangar_client::phone(&endpoint).expect("the daemon answers `hangar phone`");
    assert_eq!(settings.token.len(), 64, "{settings:?}");
    assert_eq!(settings.listening, None, "the server is off in this config");
    let token_on_disk = || -> String {
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&config_file).unwrap()).unwrap();
        saved["phone"]["token"].as_str().unwrap_or_default().to_string()
    };
    assert_eq!(token_on_disk(), settings.token);
    done(&rx, window.rename("saved", "renamed"), "the rename the daemon saves");
    assert_eq!(token_on_disk(), settings.token, "the daemon's save keeps the token");
    assert_eq!(hangar_client::phone(&endpoint).unwrap().token, settings.token, "and so does it");
    window.stop();
}
