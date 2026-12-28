//! Starts the real `hangard` on a scratch profile and drives it as a client and as the
//! `hangar` CLI would.

use hangar_core::control::{Action, Reply, Request};
use hangar_proto::{
    ClientMessage, DaemonMessage, Endpoint, Frame, LogEvent, PROTOCOL, QuietRecord, SessionDetail,
    Snapshot, What, read_frame, write_frame,
};
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{GenericFilePath, GenericNamespaced, Stream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MARKER: &str = "HANGARD-E2E-MARKER";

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

fn connect(endpoint: &Endpoint) -> std::io::Result<Stream> {
    let name = match endpoint {
        Endpoint::Socket(path) => path.as_os_str().to_fs_name::<GenericFilePath>()?,
        Endpoint::Pipe(pipe) => pipe.as_str().to_ns_name::<GenericNamespaced>()?,
    };
    Stream::connect(name)
}

/// Every frame the daemon sends, read on a thread so the test can wait with a deadline.
fn frames(stream: std::sync::Arc<Stream>) -> mpsc::Receiver<Frame<DaemonMessage>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader: &Stream = &stream;
        while let Ok(Some(frame)) = read_frame::<_, DaemonMessage>(&mut reader) {
            if tx.send(frame).is_err() {
                return;
            }
        }
    });
    rx
}

/// Waits for the first frame `pick` accepts, gathering the session's output on the way.
fn wait_for<T>(
    rx: &mpsc::Receiver<Frame<DaemonMessage>>,
    output: &mut String,
    what: &str,
    mut pick: impl FnMut(&Frame<DaemonMessage>, &str) -> Option<T>,
) -> T {
    let until = Instant::now() + Duration::from_secs(90);
    while Instant::now() < until {
        let Ok(frame) = rx.recv_timeout(Duration::from_millis(200)) else { continue };
        if let Frame::Output { bytes, .. } = &frame {
            output.push_str(&String::from_utf8_lossy(bytes));
        }
        if let Some(found) = pick(&frame, output) {
            return found;
        }
    }
    panic!("never saw {what}; output so far: {output:?}");
}

fn send(stream: &Stream, frame: Frame<ClientMessage>) {
    write_frame(&mut &*stream, &frame).expect("the daemon takes the frame");
}

fn wait_for_file(path: &Path) -> String {
    let until = Instant::now() + Duration::from_secs(30);
    while Instant::now() < until {
        if let Ok(text) = std::fs::read_to_string(path) {
            return text;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("{} never appeared", path.display());
}

/// A scratch profile whose sessions run `command`, outside the worktree, removed on drop.
fn profile(test: &str, command: &str) -> (Scratch, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("hangard-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let scratch = Scratch { root: root.clone(), daemon: None };
    let (profile, folder) = (root.join("profile"), root.join("work"));
    std::fs::create_dir_all(profile.join("config")).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let config = serde_json::json!({
        "repos": [],
        "workspaces_dir": root.join("workspaces"),
        "command": command,
        "chats_dir": root.join("chats"),
        // A test daemon must never answer on the phone's real port.
        "phone": {"enabled": false},
    });
    std::fs::write(profile.join("config/config.json"), config.to_string()).unwrap();
    (scratch, profile, folder)
}

fn hangard(profile: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hangard"));
    command.args(args).arg("--profile").arg(profile);
    // Never write the real home's Claude Code config from a test.
    command.env("HANGAR_NO_CLAUDE_TRUST", "1");
    command
}

fn start_daemon(profile: &Path) -> Child {
    hangard(profile, &[]).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap()
}

fn endpoint_of(profile: &Path) -> Endpoint {
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    Endpoint::for_state(&profile.join("state"), false, &user)
}

fn wait_connect(endpoint: &Endpoint) -> std::sync::Arc<Stream> {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        match connect(endpoint) {
            Ok(stream) => return std::sync::Arc::new(stream),
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => panic!("the daemon never listened on {endpoint:?}: {e}"),
        }
    }
}

/// A connected client past its hello, with a thread reading what the daemon sends.
fn client(endpoint: &Endpoint) -> (std::sync::Arc<Stream>, mpsc::Receiver<Frame<DaemonMessage>>) {
    let stream = wait_connect(endpoint);
    let rx = frames(stream.clone());
    hello(&stream);
    wait_for(&rx, &mut String::new(), "the welcome", |f, _| {
        matches!(f, Frame::Message(DaemonMessage::Welcome { .. })).then_some(())
    });
    (stream, rx)
}

fn hello(stream: &Stream) {
    let hello = ClientMessage::Hello { protocol: PROTOCOL, client: "e2e".into(), window: false };
    send(stream, Frame::Message(hello));
}

fn new_session(
    stream: &Stream,
    rx: &mpsc::Receiver<Frame<DaemonMessage>>,
    folder: &Path,
    id: u64,
) -> String {
    let new = ClientMessage::New {
        id,
        folder: folder.into(),
        name: None,
        asleep: false,
        repo: None,
        branch: None,
        chat: None,
        account: None,
        run: None,
    };
    send(stream, Frame::Message(new));
    wait_for(rx, &mut String::new(), "the new session", |f, _| match f {
        Frame::Message(DaemonMessage::Done { id: got, ok, message }) if *got == id => {
            assert!(ok, "{message}");
            Some(message.clone())
        }
        _ => None,
    })
}

fn attach(stream: &Stream, session: &str, id: u64, cols: u16, rows: u16) {
    let attach = ClientMessage::Attach { id, session: session.into(), cols, rows };
    send(stream, Frame::Message(attach));
}

fn type_line(stream: &Stream, session: &str, line: &str) {
    let bytes = format!("{line}\r").into_bytes();
    send(stream, Frame::Input { session: session.into(), bytes });
}

fn wait_exit(child: &mut Child, within: Duration) -> Option<std::process::ExitStatus> {
    let until = Instant::now() + within;
    while Instant::now() < until {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

fn stderr_of(child: &mut Child) -> String {
    let mut text = String::new();
    if let Some(mut err) = child.stderr.take() {
        let _ = std::io::Read::read_to_string(&mut err, &mut text);
    }
    text
}

/// What the operating system says the process holds in memory, in bytes.
fn resident_bytes(pid: u32) -> Option<u64> {
    if cfg!(windows) {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let field = text.trim().rsplit("\",\"").next()?;
        let kb: String = field.chars().filter(|c| c.is_ascii_digit()).collect();
        return kb.parse::<u64>().ok().map(|kb| kb * 1024);
    }
    if cfg!(target_os = "macos") {
        return hangar_core::runs::system::process_bytes(pid);
    }
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: String = line.chars().filter(|c| c.is_ascii_digit()).collect();
    kb.parse::<u64>().ok().map(|kb| kb * 1024)
}

#[test]
fn every_attached_client_hears_the_size_the_last_typist_gave_the_terminal() {
    let (mut scratch, profile, folder) = profile("resize", &format!("echo {MARKER}"));
    scratch.daemon = Some(start_daemon(&profile));
    let endpoint = endpoint_of(&profile);
    let (a, a_rx) = client(&endpoint);
    let session = new_session(&a, &a_rx, &folder, 1);
    attach(&a, &session, 2, 100, 30);
    let mut a_out = String::new();
    wait_for(&a_rx, &mut a_out, "the marker", |_, out| out.contains(MARKER).then_some(()));
    type_line(&a, &session, "echo a-typed");
    wait_for(&a_rx, &mut a_out, "A's echo", |_, out| out.contains("a-typed\r").then_some(()));

    let (b, b_rx) = client(&endpoint);
    attach(&b, &session, 1, 80, 20);
    let mut b_out = String::new();
    let attached = wait_for(&b_rx, &mut b_out, "B attached", |f, _| match f {
        Frame::Message(DaemonMessage::Attached { cols, rows, .. }) => Some((*cols, *rows)),
        _ => None,
    });
    assert_eq!(attached, (100, 30), "A typed last, so the terminal keeps A's size");

    type_line(&b, &session, "echo b-typed");
    let resized = wait_for(&a_rx, &mut a_out, "the resize notice", |f, _| match f {
        Frame::Message(DaemonMessage::Resized { session: s, cols, rows }) if *s == session => {
            Some((*cols, *rows))
        }
        _ => None,
    });
    assert_eq!(resized, (80, 20), "A hears B's size once B types");

    type_line(&a, &session, "echo a-again");
    // B hears every change too: first its own size, then A's when A types again.
    let mut heard = Vec::new();
    wait_for(&b_rx, &mut b_out, "the resize back", |f, _| match f {
        Frame::Message(DaemonMessage::Resized { cols, rows, .. }) => {
            heard.push((*cols, *rows));
            (heard.last() == Some(&(100, 30))).then_some(())
        }
        _ => None,
    });
    assert_eq!(heard, vec![(80, 20), (100, 30)]);
}

/// The first `redraw` notice for `session`, gathering output on the way.
fn redraw_of(
    rx: &mpsc::Receiver<Frame<DaemonMessage>>,
    session: &str,
    output: &mut String,
) -> (u16, u16) {
    wait_for(rx, output, "the redraw", |f, _| match f {
        Frame::Message(DaemonMessage::Redraw { session: s, cols, rows }) if s == session => {
            Some((*cols, *rows))
        }
        _ => None,
    })
}

#[test]
fn a_resize_the_terminal_does_not_take_sends_that_client_the_screen_again() {
    let (mut scratch, profile, folder) = profile("resize-redraw", &format!("echo {MARKER}"));
    scratch.daemon = Some(start_daemon(&profile));
    let endpoint = endpoint_of(&profile);
    let (a, a_rx) = client(&endpoint);
    let session = new_session(&a, &a_rx, &folder, 1);
    attach(&a, &session, 2, 100, 30);
    let mut a_out = String::new();
    wait_for(&a_rx, &mut a_out, "the marker", |_, out| out.contains(MARKER).then_some(()));
    type_line(&a, &session, "echo a-typed");
    wait_for(&a_rx, &mut a_out, "A's echo", |_, out| out.contains("a-typed\r").then_some(()));

    // A window that shrank its grid and grew it back asks for the size the terminal has.
    let same = ClientMessage::Resize { session: session.clone(), cols: 100, rows: 30 };
    send(&a, Frame::Message(same));
    let mut redrawn = String::new();
    assert_eq!(redraw_of(&a_rx, &session, &mut redrawn), (100, 30));
    wait_for(&a_rx, &mut redrawn, "the screen again", |_, out| {
        out.contains("a-typed").then_some(())
    });

    // A window that did not type last keeps the typist's size and gets the screen at it.
    let (b, b_rx) = client(&endpoint);
    attach(&b, &session, 1, 100, 30);
    wait_for(&b_rx, &mut String::new(), "B attached", |f, _| {
        matches!(f, Frame::Message(DaemonMessage::Attached { .. })).then_some(())
    });
    let other = ClientMessage::Resize { session: session.clone(), cols: 80, rows: 20 };
    send(&b, Frame::Message(other));
    assert_eq!(redraw_of(&b_rx, &session, &mut String::new()), (100, 30));
}

#[test]
fn a_client_that_never_reads_keeps_the_daemon_small_while_another_gets_the_whole_flood() {
    let (mut scratch, profile, folder) = profile("flood", &format!("echo {MARKER}"));
    scratch.daemon = Some(start_daemon(&profile));
    let pid = scratch.daemon.as_ref().map(Child::id).unwrap_or_default();
    let endpoint = endpoint_of(&profile);
    let (reading, rx) = client(&endpoint);
    let session = new_session(&reading, &rx, &folder, 1);
    attach(&reading, &session, 2, 100, 30);
    let mut out = String::new();
    wait_for(&rx, &mut out, "the marker", |_, o| o.contains(MARKER).then_some(()));

    // The stuck client says hello, attaches, and never reads a byte again.
    let stuck = wait_connect(&endpoint);
    hello(&stuck);
    attach(&stuck, &session, 1, 100, 30);
    std::thread::sleep(Duration::from_secs(1));
    let before = resident_bytes(pid).expect("the daemon's memory can be read");

    type_line(
        &reading,
        &session,
        "head -c 60000000 /dev/zero | tr '\\0' x; echo; echo FLOOD-$((1+1))-END",
    );
    let until = Instant::now() + Duration::from_secs(300);
    let (mut tail, mut got, mut peak) = (String::new(), 0usize, before);
    let mut sampled = Instant::now();
    loop {
        assert!(Instant::now() < until, "the reading client never saw the end; got {got} bytes");
        if sampled.elapsed() > Duration::from_millis(250) {
            peak = peak.max(resident_bytes(pid).unwrap_or(0));
            sampled = Instant::now();
        }
        let Ok(frame) = rx.recv_timeout(Duration::from_millis(200)) else { continue };
        if let Frame::Output { bytes, .. } = frame {
            got += bytes.len();
            tail.push_str(&String::from_utf8_lossy(&bytes));
            if tail.contains("FLOOD-2-END") {
                break;
            }
            let keep = tail.len().saturating_sub(64);
            tail = tail[tail.floor_char_boundary(keep)..].to_string();
        }
    }
    peak = peak.max(resident_bytes(pid).unwrap_or(0));
    let grew = peak.saturating_sub(before);
    assert!(
        grew < 48 * 1024 * 1024,
        "the daemon grew by {} MiB while a client did not read ({got} bytes went to the other)",
        grew / (1024 * 1024)
    );
    drop(stuck);
}

#[test]
fn a_daemon_that_finds_the_state_locked_leaves_without_writing_config_json() {
    let (mut scratch, profile, _) = profile("locked", "echo hi");
    let state = profile.join("state");
    std::fs::create_dir_all(&state).unwrap();
    let lock = std::fs::File::create(state.join("hangard.lock")).unwrap();
    lock.try_lock().unwrap();
    let config = profile.join("config/config.json");
    let (bytes, modified) =
        (std::fs::read(&config).unwrap(), std::fs::metadata(&config).unwrap().modified().unwrap());

    let mut loser = start_daemon(&profile);
    let status = wait_exit(&mut loser, Duration::from_secs(30));
    if status.is_none() {
        scratch.daemon = Some(loser);
        panic!("a daemon ran beside the one holding the lock");
    }
    assert!(status.is_some_and(|s| !s.success()));
    let err = stderr_of(&mut loser);
    assert!(err.contains("another hangard already serves"), "{err}");
    assert_eq!(std::fs::read(&config).unwrap(), bytes, "config.json was rewritten");
    assert_eq!(std::fs::metadata(&config).unwrap().modified().unwrap(), modified);
    drop(lock);
}

#[test]
fn of_two_daemons_started_at_once_one_serves_and_the_other_leaves() {
    let (mut scratch, profile, _) = profile("race", "echo hi");
    let mut both = vec![start_daemon(&profile), start_daemon(&profile)];
    let until = Instant::now() + Duration::from_secs(30);
    let (at, status) = loop {
        let ended = both.iter_mut().enumerate().find_map(|(at, d)| Some((at, d.try_wait().ok()??)));
        if let Some(ended) = ended {
            break ended;
        }
        if Instant::now() > until {
            scratch.daemon = both.pop();
            panic!("neither daemon gave way");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut loser = both.remove(at);
    scratch.daemon = both.pop();
    assert!(!status.success());
    let err = stderr_of(&mut loser);
    assert!(err.contains("another hangard already serves"), "{err}");
    let (_stream, _rx) = client(&endpoint_of(&profile));
    std::thread::sleep(Duration::from_millis(500));
    let winner = scratch.daemon.as_mut().map(|d| d.try_wait());
    assert!(matches!(winner, Some(Ok(None))), "the winner keeps serving");
}

#[test]
fn stop_refuses_while_a_session_is_awake_and_force_stops_and_keeps_config_json() {
    let (mut scratch, profile, folder) = profile("stop", &format!("echo {MARKER}"));
    scratch.daemon = Some(start_daemon(&profile));
    let endpoint = endpoint_of(&profile);
    let (stream, rx) = client(&endpoint);
    let session = new_session(&stream, &rx, &folder, 1);
    attach(&stream, &session, 2, 100, 30);
    wait_for(&rx, &mut String::new(), "the marker", |_, o| o.contains(MARKER).then_some(()));

    let refused = hangard(&profile, &["stop"]).output().unwrap();
    assert!(!refused.status.success());
    let err = String::from_utf8_lossy(&refused.stderr);
    assert!(err.contains("awake") && err.contains("--force"), "{err}");
    let daemon = scratch.daemon.as_mut().unwrap();
    assert!(matches!(daemon.try_wait(), Ok(None)), "a refused stop leaves the daemon running");

    let forced = hangard(&profile, &["stop", "--force"]).output().unwrap();
    let said = String::from_utf8_lossy(&forced.stderr);
    assert!(forced.status.success(), "{said}");
    wait_for(&rx, &mut String::new(), "the goodbye", |f, _| {
        matches!(f, Frame::Message(DaemonMessage::Bye { .. })).then_some(())
    });
    let status = wait_exit(daemon, Duration::from_secs(15)).expect("the daemon exits");
    assert!(status.success());
    let saved = std::fs::read_to_string(profile.join("config/config.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).expect("config.json is whole");
    let panes = saved["panes"].as_array().expect("the sessions are saved");
    assert!(panes.iter().any(|p| p["id"] == session.as_str()), "{saved}");
    assert!(connect(&endpoint).is_err(), "nothing answers after the stop");
}

#[test]
fn a_client_sees_a_session_s_output_types_into_it_and_the_cli_renames_it() {
    let root = std::env::temp_dir().join(format!("hangard-e2e-{}", std::process::id()));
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
    });
    std::fs::write(profile.join("config/config.json"), config.to_string()).unwrap();

    let daemon = Command::new(env!("CARGO_BIN_EXE_hangard"))
        .arg("--profile")
        .arg(&profile)
        .env("HANGAR_NO_CLAUDE_TRUST", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    scratch.daemon = Some(daemon);
    let state = profile.join("state");
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let endpoint = Endpoint::for_state(&state, false, &user);
    let until = Instant::now() + Duration::from_secs(30);
    let stream = loop {
        match connect(&endpoint) {
            Ok(stream) => break std::sync::Arc::new(stream),
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => panic!("the daemon never listened on {endpoint:?}: {e}"),
        }
    };
    let rx = frames(stream.clone());
    let mut output = String::new();
    send(
        &stream,
        Frame::Message(ClientMessage::Hello {
            protocol: PROTOCOL,
            client: "e2e".into(),
            window: false,
        }),
    );
    wait_for(&rx, &mut output, "the welcome", |f, _| {
        matches!(f, Frame::Message(DaemonMessage::Welcome { .. })).then_some(())
    });

    send(
        &stream,
        Frame::Message(ClientMessage::New {
            id: 1,
            folder: folder.clone(),
            name: Some("e2e".into()),
            asleep: false,
            repo: None,
            branch: None,
            chat: None,
            account: None,
            run: None,
        }),
    );
    let session = wait_for(&rx, &mut output, "the new session", |f, _| match f {
        Frame::Message(DaemonMessage::Done { id: 1, ok, message }) => {
            assert!(ok, "{message}");
            Some(message.clone())
        }
        _ => None,
    });
    send(
        &stream,
        Frame::Message(ClientMessage::Attach {
            id: 2,
            session: session.clone(),
            cols: 100,
            rows: 30,
        }),
    );
    wait_for(&rx, &mut output, "the marker", |_, out| out.contains(MARKER).then_some(()));

    send(
        &stream,
        Frame::Input { session: session.clone(), bytes: b"echo typed-$((40+2))\r".to_vec() },
    );
    wait_for(&rx, &mut output, "the typed command's answer", |_, out| {
        out.contains("typed-42").then_some(())
    });

    let request = Request {
        id: "e2e-rename".into(),
        caller: None,
        deadline_ms: hangar_core::ids::now_ms() + 60_000,
        account: None,
        action: Action::Rename { session: session.clone(), name: "renamed".into() },
    };
    let requests = state.join("control/requests");
    std::fs::create_dir_all(&requests).unwrap();
    std::fs::write(requests.join(".e2e-rename"), serde_json::to_string(&request).unwrap()).unwrap();
    std::fs::rename(requests.join(".e2e-rename"), requests.join("e2e-rename.json")).unwrap();
    let reply = wait_for_file(&state.join("control/replies/e2e-rename.json"));
    let reply: Reply = serde_json::from_str(&reply).unwrap();
    assert!(reply.ok, "{}", reply.message);

    send(&stream, Frame::Message(ClientMessage::List { id: 3 }));
    let snapshot: Snapshot = wait_for(&rx, &mut output, "the list", |f, _| match f {
        Frame::Message(DaemonMessage::Sessions { id: Some(3), snapshot, .. }) => {
            Some(snapshot.clone())
        }
        _ => None,
    });
    let listed = snapshot.sessions.iter().find(|s| s.id == session).expect("the session is listed");
    assert_eq!((listed.name.as_str(), listed.asleep), ("renamed", false));
    let saved = std::fs::read_to_string(profile.join("config/config.json")).unwrap();
    assert!(saved.contains("\"renamed\""), "the rename reaches config.json: {saved}");

    send(&stream, Frame::Message(ClientMessage::Close { id: 4, session }));
    wait_for(&rx, &mut output, "the close", |f, _| {
        matches!(f, Frame::Message(DaemonMessage::Done { id: 4, ok: true, .. })).then_some(())
    });
}

/// The list and each session's details, as the daemon answers request `id`.
fn list(
    stream: &Stream,
    rx: &mpsc::Receiver<Frame<DaemonMessage>>,
    id: u64,
) -> (Snapshot, Vec<SessionDetail>, Option<QuietRecord>) {
    send(stream, Frame::Message(ClientMessage::List { id }));
    wait_for(rx, &mut String::new(), "the list", |f, _| match f {
        Frame::Message(DaemonMessage::Sessions {
            id: Some(got), snapshot, details, quiet, ..
        }) if *got == id => Some((snapshot.clone(), details.clone(), quiet.clone())),
        _ => None,
    })
}

/// What a list shows, for [`list_until`] to look at.
type Listed<'a> = (&'a Snapshot, &'a [SessionDetail], &'a Option<QuietRecord>);

/// Asks for the list until `pick` accepts it, as the daemon's tick catches up.
fn list_until<T>(
    stream: &Stream,
    rx: &mpsc::Receiver<Frame<DaemonMessage>>,
    what: &str,
    mut pick: impl FnMut(Listed) -> Option<T>,
) -> T {
    let until = Instant::now() + Duration::from_secs(60);
    let mut id = 1000;
    while Instant::now() < until {
        id += 1;
        let (snapshot, details, quiet) = list(stream, rx, id);
        if let Some(found) = pick((&snapshot, &details, &quiet)) {
            return found;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("the list never showed {what}");
}

/// Reports a state for a session, as its Claude Code hook does.
fn report(profile: &Path, session: &str, state: &str) {
    let dir = profile.join("state/status");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(session), state).unwrap();
}

fn asleep_session(
    stream: &Stream,
    rx: &mpsc::Receiver<Frame<DaemonMessage>>,
    folder: &Path,
) -> String {
    let name = Some("dormida".into());
    let new = ClientMessage::New {
        id: 1,
        folder: folder.into(),
        name,
        asleep: true,
        repo: None,
        branch: None,
        chat: None,
        account: None,
        run: None,
    };
    send(stream, Frame::Message(new));
    wait_for(rx, &mut String::new(), "the new session", |f, _| match f {
        Frame::Message(DaemonMessage::Done { id: 1, ok, message }) => {
            assert!(ok, "{message}");
            Some(message.clone())
        }
        _ => None,
    })
}

/// A session's state and its place in the queue of sessions waiting for the user.
fn state_of(snapshot: &Snapshot, session: &str) -> Option<(String, Option<usize>)> {
    let s = snapshot.sessions.iter().find(|s| s.id == session)?;
    Some((s.state.clone(), s.attention))
}

fn is_in(snapshot: &Snapshot, session: &str, state: &str) -> bool {
    state_of(snapshot, session).is_some_and(|(s, _)| s == state)
}

fn request(
    stream: &Stream,
    rx: &mpsc::Receiver<Frame<DaemonMessage>>,
    message: ClientMessage,
    id: u64,
) {
    send(stream, Frame::Message(message));
    wait_for(rx, &mut String::new(), "the answer", |f, _| match f {
        Frame::Message(DaemonMessage::Done { id: got, ok, message }) if *got == id => {
            assert!(ok, "{message}");
            Some(())
        }
        _ => None,
    })
}

fn events(
    stream: &Stream,
    rx: &mpsc::Receiver<Frame<DaemonMessage>>,
    id: u64,
    since: u64,
) -> Vec<LogEvent> {
    send(stream, Frame::Message(ClientMessage::Events { id, since }));
    wait_for(rx, &mut String::new(), "the events", |f, _| match f {
        Frame::Message(DaemonMessage::Events { id: Some(got), events }) if *got == id => {
            Some(events.clone())
        }
        _ => None,
    })
}

/// The first event the daemon pushes on its own.
fn pushed(rx: &mpsc::Receiver<Frame<DaemonMessage>>) -> LogEvent {
    wait_for(rx, &mut String::new(), "a pushed event", |f, _| match f {
        Frame::Message(DaemonMessage::Events { id: None, events }) => events.first().cloned(),
        _ => None,
    })
}

#[test]
fn a_snoozed_session_leaves_the_queue_and_comes_back_when_due() {
    let (mut scratch, profile, folder) = profile("snooze", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &folder);
    report(&profile, &session, "needs-you");
    list_until(&stream, &rx, "the session asking", |(snap, _, _)| {
        (state_of(snap, &session) == Some(("needs-you".into(), Some(0)))).then_some(())
    });

    let until = hangar_core::ids::now_ms() + 3_000;
    request(&stream, &rx, ClientMessage::Snooze { id: 2, session: session.clone(), until }, 2);
    let (snapshot, details, _) = list(&stream, &rx, 3);
    assert_eq!(state_of(&snapshot, &session), Some(("needs-you".into(), None)), "out of the queue");
    let detail = details.iter().find(|d| d.session == session).expect("its details");
    assert_eq!(detail.snoozed_until, Some(until));
    let saved = std::fs::read_to_string(profile.join("config/config.json")).unwrap();
    assert!(saved.contains("\"snoozes\""), "the snooze survives a restart: {saved}");

    list_until(&stream, &rx, "the session back in the queue", |(snap, details, _)| {
        let back = state_of(snap, &session) == Some(("needs-you".into(), Some(0)));
        let cleared = details.iter().any(|d| d.session == session && d.snoozed_until.is_none());
        (back && cleared).then_some(())
    });
}

#[test]
fn events_after_a_time_are_exactly_the_later_changes_and_survive_a_restart() {
    let (mut scratch, profile, folder) = profile("events", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let endpoint = endpoint_of(&profile);
    let (stream, rx) = client(&endpoint);
    let session = asleep_session(&stream, &rx, &folder);
    report(&profile, &session, "working");
    list_until(&stream, &rx, "it working", |(snap, _, _)| {
        is_in(snap, &session, "working").then_some(())
    });
    report(&profile, &session, "needs-you");
    let asked = pushed(&rx);
    assert_eq!(asked.what, What::Asked { need: None });
    assert_eq!((asked.session.as_str(), asked.title.as_str()), (session.as_str(), "dormida"));
    assert!(asked.notify && !asked.held);
    std::thread::sleep(Duration::from_millis(20));

    report(&profile, &session, "working");
    list_until(&stream, &rx, "it working again", |(snap, _, _)| {
        is_in(snap, &session, "working").then_some(())
    });
    report(&profile, &session, "done");
    list_until(&stream, &rx, "it done", |(snap, _, _)| is_in(snap, &session, "done").then_some(()));
    let later = events(&stream, &rx, 5, asked.at_ms);
    assert_eq!(later.len(), 1, "{later:?}");
    assert_eq!(later[0].what, What::Finished { estado: None });
    assert!(later[0].seq > asked.seq);
    let all = events(&stream, &rx, 6, 0);
    assert_eq!(all.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![asked.seq, later[0].seq]);

    let stopped = hangard(&profile, &["stop"]).output().unwrap();
    assert!(stopped.status.success(), "{}", String::from_utf8_lossy(&stopped.stderr));
    let daemon = scratch.daemon.as_mut().unwrap();
    assert!(wait_exit(daemon, Duration::from_secs(15)).is_some(), "the daemon stops");
    scratch.daemon = Some(start_daemon(&profile));
    let (again, again_rx) = client(&endpoint);
    assert_eq!(events(&again, &again_rx, 7, 0), all, "the log outlives the daemon");
}

#[test]
fn quiet_holds_the_notice_the_log_keeps_it_and_a_ping_is_answered() {
    let (mut scratch, profile, folder) = profile("quiet", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    send(&stream, Frame::Message(ClientMessage::Ping { id: 77 }));
    wait_for(&rx, &mut String::new(), "the pong", |f, _| {
        matches!(f, Frame::Message(DaemonMessage::Pong { id: 77 })).then_some(())
    });

    let session = asleep_session(&stream, &rx, &folder);
    list_until(&stream, &rx, "it settled", |(snap, _, _)| {
        is_in(snap, &session, "done").then_some(())
    });
    let until = hangar_core::ids::now_ms() + 600_000;
    request(&stream, &rx, ClientMessage::SetQuiet { id: 2, on: true, until: Some(until) }, 2);
    let (_, _, quiet) = list(&stream, &rx, 3);
    assert_eq!(quiet, Some(QuietRecord { until_ms: Some(until) }));

    report(&profile, &session, "needs-you");
    let held = pushed(&rx);
    assert_eq!(held.what, What::Asked { need: None });
    assert!(!held.notify && held.held, "quiet holds the notice: {held:?}");
    assert_eq!(events(&stream, &rx, 4, 0), vec![held], "the log keeps it");

    request(&stream, &rx, ClientMessage::SetQuiet { id: 5, on: false, until: None }, 5);
    let (_, _, quiet) = list(&stream, &rx, 6);
    assert_eq!(quiet, None);
}

/// A `gh` that prints `json` whatever it is asked.
fn fake_gh(dir: &Path, json: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let answer = dir.join("pr.json");
    std::fs::write(&answer, json).unwrap();
    if cfg!(windows) {
        let gh = dir.join("gh.cmd");
        std::fs::write(&gh, format!("@type \"{}\"\r\n", answer.display())).unwrap();
        return gh;
    }
    let gh = dir.join("gh");
    std::fs::write(&gh, format!("#!/bin/sh\ncat '{}'\n", answer.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    gh
}

const PR_JSON: &str = r#"{"number":87,"state":"OPEN","isDraft":false,"url":"https://x/pull/87",
    "title":"Add currency","reviewDecision":"APPROVED","statusCheckRollup":[
    {"__typename":"CheckRun","name":"test","status":"COMPLETED","conclusion":"FAILURE"},
    {"__typename":"CheckRun","name":"lint","status":"COMPLETED","conclusion":"SUCCESS"}]}"#;

const STATUSLINE: &str = r#"{"saved_ms":5,"data":{"model":{"display_name":"Opus 5.5"},
    "cost":{"total_cost_usd":1.5},"context_window":{"context_window_size":200000,
    "used_percentage":12,"current_usage":{"input_tokens":4,"cache_read_input_tokens":20000}}}}"#;

#[test]
fn a_session_carries_its_pull_request_checks_review_and_status_line_context() {
    let (mut scratch, profile, folder) = profile("details", "echo hi");
    let gh = fake_gh(&scratch.root.join("bin"), PR_JSON);
    let mut paths = vec![scratch.root.join("bin")];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    let daemon = hangard(&profile, &[])
        .env("HANGAR_GH", &gh)
        .env("PATH", std::env::join_paths(paths).unwrap())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    scratch.daemon = Some(daemon);
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &folder);
    let state = profile.join("state");
    std::fs::create_dir_all(state.join("claude-session")).unwrap();
    std::fs::create_dir_all(state.join("statusline")).unwrap();
    std::fs::write(state.join("statusline/c0ffee.json"), STATUSLINE).unwrap();
    std::fs::write(state.join("claude-session").join(&session), "c0ffee").unwrap();

    let detail = list_until(&stream, &rx, "the pull request and the context", |(_, details, _)| {
        let d = details.iter().find(|d| d.session == session)?;
        (d.pr.is_some() && d.usage.is_some()).then(|| d.clone())
    });
    let pr = detail.pr.unwrap();
    assert_eq!(
        (pr.number, pr.state.as_str(), pr.review.as_deref()),
        (87, "open", Some("approved"))
    );
    assert_eq!((pr.checks.passing, pr.checks.failing), (1, 1));
    assert_eq!(pr.checks.failed, vec!["test".to_string()]);
    let usage = detail.usage.unwrap();
    assert_eq!(usage.source, "statusline");
    assert_eq!(
        (usage.context_tokens, usage.context_percent, usage.cost_cents),
        (Some(20004), Some(12), Some(150))
    );
}

/// The first `resized` notice for `session`, gathering output on the way.
fn resized_of(
    rx: &mpsc::Receiver<Frame<DaemonMessage>>,
    session: &str,
    output: &mut String,
) -> (u16, u16) {
    wait_for(rx, output, "the resize notice", |f, _| match f {
        Frame::Message(DaemonMessage::Resized { session: s, cols, rows }) if s == session => {
            Some((*cols, *rows))
        }
        _ => None,
    })
}

#[test]
fn waking_a_session_tells_every_attached_client_the_size_the_terminal_took() {
    let (mut scratch, profile, folder) = profile("wake-size", &format!("echo {MARKER}"));
    scratch.daemon = Some(start_daemon(&profile));
    let endpoint = endpoint_of(&profile);
    let (a, a_rx) = client(&endpoint);
    let session = asleep_session(&a, &a_rx, &folder);
    attach(&a, &session, 2, 100, 30);
    let (b, b_rx) = client(&endpoint);
    attach(&b, &session, 1, 80, 20);
    for rx in [&a_rx, &b_rx] {
        wait_for(rx, &mut String::new(), "the asleep attach", |f, _| {
            matches!(f, Frame::Message(DaemonMessage::Attached { asleep: true, .. })).then_some(())
        });
    }
    // The notice can come before the wake's answer, so the answer is not waited for first.
    send(&a, Frame::Message(ClientMessage::Wake { id: 3, session: session.clone() }));
    let (mut a_out, mut b_out) = (String::new(), String::new());
    let a_size = resized_of(&a_rx, &session, &mut a_out);
    let b_size = resized_of(&b_rx, &session, &mut b_out);
    assert_eq!(a_size, b_size, "both clients hear the one size the terminal has");
    assert!([(100, 30), (80, 20)].contains(&a_size), "{a_size:?}");
    assert!(!a_out.contains(MARKER) && !b_out.contains(MARKER), "the size comes first");
}

#[test]
fn a_client_that_connects_while_the_daemon_stops_is_told_goodbye() {
    let (mut scratch, profile, folder) = profile("goodbye", &format!("echo {MARKER}"));
    scratch.daemon = Some(start_daemon(&profile));
    let endpoint = endpoint_of(&profile);
    let (reading, rx) = client(&endpoint);
    let session = new_session(&reading, &rx, &folder, 1);
    attach(&reading, &session, 2, 100, 30);
    let mut out = String::new();
    wait_for(&rx, &mut out, "the marker", |_, o| o.contains(MARKER).then_some(()));
    // A client that never reads keeps the stop waiting for its queue for a few seconds.
    let stuck = wait_connect(&endpoint);
    hello(&stuck);
    attach(&stuck, &session, 1, 100, 30);
    type_line(&reading, &session, r"head -c 60000000 /dev/zero | tr '\0' x");
    let mut got = 0usize;
    wait_for(&rx, &mut String::new(), "a few megabytes", |f, _| {
        if let Frame::Output { bytes, .. } = f {
            got += bytes.len();
        }
        (got > 12 * 1024 * 1024).then_some(())
    });

    send(&reading, Frame::Message(ClientMessage::Stop { id: 9, force: true }));
    wait_for(&rx, &mut String::new(), "the stop's answer", |f, _| {
        matches!(f, Frame::Message(DaemonMessage::Done { id: 9, ok: true, .. })).then_some(())
    });
    let late = connect(&endpoint).expect("the daemon still listens during its grace");
    hello(&late);
    let first = read_frame::<_, DaemonMessage>(&mut &late).expect("an answer to the hello");
    match first {
        Some(Frame::Message(DaemonMessage::Bye { reason })) => {
            assert!(reason.contains("stopping"), "{reason}")
        }
        other => panic!("a late client is told goodbye, not {other:?}"),
    }
    drop(stuck);
}

/// The answer to request `id`: whether it worked, and its message.
fn answer(rx: &mpsc::Receiver<Frame<DaemonMessage>>, id: u64) -> (bool, String) {
    wait_for(rx, &mut String::new(), "the answer", |f, _| match f {
        Frame::Message(DaemonMessage::Done { id: got, ok, message }) if *got == id => {
            Some((*ok, message.clone()))
        }
        _ => None,
    })
}

#[test]
fn a_session_marked_by_hand_takes_the_state_and_pausing_is_saved() {
    let (mut scratch, profile, folder) = profile("mark", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &folder);
    let mark = |id: u64, state: &str| ClientMessage::Mark {
        id,
        session: session.clone(),
        state: state.into(),
    };
    request(&stream, &rx, mark(2, "needs-you"), 2);
    list_until(&stream, &rx, "it asking", |(snap, _, _)| {
        is_in(snap, &session, "needs-you").then_some(())
    });
    request(&stream, &rx, mark(3, "paused"), 3);
    list_until(&stream, &rx, "it paused", |(snap, _, _)| {
        is_in(snap, &session, "paused").then_some(())
    });
    let saved = std::fs::read_to_string(profile.join("config/config.json")).unwrap();
    assert!(saved.contains("\"paused\": true"), "pausing is kept in config.json: {saved}");
    request(&stream, &rx, mark(4, "working"), 4);
    list_until(&stream, &rx, "it working", |(snap, _, _)| {
        is_in(snap, &session, "working").then_some(())
    });
    send(&stream, Frame::Message(mark(5, "sideways")));
    let (ok, message) = answer(&rx, 5);
    assert!(!ok && !message.is_empty(), "an unknown state is refused: {message}");
}

/// Runs git in `dir` with a fixed author, failing the test when it fails.
fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A scratch profile whose config knows one repository with one commit, and that repository.
fn profile_with_repo(test: &str) -> (Scratch, PathBuf, PathBuf) {
    let (scratch, profile, _) = profile(test, "echo hi");
    let repo = scratch.root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("readme.md"), "hi\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let config_file = profile.join("config/config.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config_file).unwrap()).unwrap();
    config["repos"] = serde_json::json!([repo]);
    std::fs::write(&config_file, config.to_string()).unwrap();
    (scratch, profile, repo)
}

#[test]
fn removing_a_worktree_refuses_pending_work_without_force_and_removes_it_with_force() {
    let (mut scratch, profile, repo) = profile_with_repo("remove-tree");
    let tree = scratch.root.join("tree");
    git(&repo, &["worktree", "add", "-q", "-b", "feat", tree.to_str().unwrap()]);
    std::fs::write(tree.join("pending.txt"), "not committed\n").unwrap();
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &tree);

    // The daemon learns the repository's worktrees within a few seconds of starting.
    let until = Instant::now() + Duration::from_secs(60);
    let (ok, message) = loop {
        let id = hangar_core::ids::now_ms();
        let remove = ClientMessage::RemoveWorktree { id, session: session.clone(), force: false };
        send(&stream, Frame::Message(remove));
        let (ok, message) = answer(&rx, id);
        if !message.contains("no repository") || Instant::now() > until {
            break (ok, message);
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    assert!(!ok, "pending work is refused without force: {message}");
    assert!(tree.join("pending.txt").exists(), "nothing was removed");

    let remove = ClientMessage::RemoveWorktree { id: 7, session: session.clone(), force: true };
    send(&stream, Frame::Message(remove));
    let (ok, message) = answer(&rx, 7);
    assert!(ok, "{message}");
    assert!(!tree.exists(), "the worktree is gone");
    let (snapshot, _, _) = list(&stream, &rx, 8);
    assert!(snapshot.sessions.iter().all(|s| s.id != session), "its session closed");
}

/// `hangar close-session` says it closed the session, so an agent sees something happened.
#[test]
fn hangar_close_session_says_the_session_closed() {
    let (mut scratch, profile, folder) = profile("close-session", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &folder);
    let reply = ask(&profile, None, Action::Close { session: session.clone() });
    assert!(reply.ok, "{}", reply.message);
    assert_eq!(reply.message, hangar_core::control::SESSION_CLOSED);
    let (snapshot, _, _) = list(&stream, &rx, 9);
    assert!(snapshot.sessions.iter().all(|s| s.id != session), "its session closed");
}

#[test]
fn a_new_worktree_and_a_new_free_chat_each_open_a_session() {
    let (mut scratch, profile, repo) = profile_with_repo("new-kinds");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let worktree = ClientMessage::New {
        id: 1,
        folder: PathBuf::new(),
        name: None,
        asleep: true,
        repo: Some(repo.clone()),
        branch: Some("feat-x".into()),
        chat: None,
        account: None,
        run: None,
    };
    send(&stream, Frame::Message(worktree));
    let (ok, in_tree) = answer(&rx, 1);
    assert!(ok, "{in_tree}");
    let made = scratch.root.join("workspaces/repo/feat-x");
    assert!(made.join("readme.md").exists(), "the worktree is checked out at {}", made.display());

    let chat = ClientMessage::New {
        id: 2,
        folder: PathBuf::new(),
        name: None,
        asleep: true,
        repo: None,
        branch: None,
        chat: Some("Mi chat".into()),
        account: None,
        run: None,
    };
    send(&stream, Frame::Message(chat));
    let (ok, in_chat) = answer(&rx, 2);
    assert!(ok, "{in_chat}");
    assert!(scratch.root.join("chats/mi-chat").is_dir());

    let (snapshot, _, _) = list(&stream, &rx, 3);
    let folder_of = |id: &str| {
        snapshot
            .sessions
            .iter()
            .find(|s| s.id == id)
            .map(|s| (std::fs::canonicalize(&s.folder).unwrap(), s.name.clone()))
    };
    assert_eq!(folder_of(&in_tree).map(|f| f.0), Some(std::fs::canonicalize(&made).unwrap()));
    let (folder, name) = folder_of(&in_chat).expect("the chat's session is listed");
    assert_eq!(folder, std::fs::canonicalize(scratch.root.join("chats/mi-chat")).unwrap());
    assert_eq!(name, "Mi chat");

    let unknown = ClientMessage::New {
        id: 4,
        folder: PathBuf::new(),
        name: None,
        asleep: true,
        repo: Some(scratch.root.join("elsewhere")),
        branch: Some("b".into()),
        chat: None,
        account: None,
        run: None,
    };
    send(&stream, Frame::Message(unknown));
    assert!(!answer(&rx, 4).0, "a repository Hangar does not know is refused");
}

/// A folder session and a new worktree take an account, refused when
/// `~/.claude-accounts.json` does not name it; without one they open as before.
#[test]
fn a_new_session_s_account_must_be_a_known_profile() {
    let (mut scratch, profile, repo) = profile_with_repo("new-account");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    // No machine names a profile like this, so the refusal does not depend on its file.
    let nobody = "no-such-account-e2e".to_string();
    let new = |id: u64, folder: PathBuf, repo: Option<PathBuf>, account: Option<String>| {
        ClientMessage::New {
            id,
            folder,
            name: None,
            asleep: true,
            branch: repo.as_ref().map(|_| "feat-acct".to_string()),
            repo,
            chat: None,
            account,
            run: None,
        }
    };
    send(&stream, Frame::Message(new(1, repo.clone(), None, Some(nobody.clone()))));
    let (ok, said) = answer(&rx, 1);
    assert!(!ok && said.contains("no conozco la cuenta"), "{said}");

    send(&stream, Frame::Message(new(2, PathBuf::new(), Some(repo.clone()), Some(nobody))));
    let (ok, said) = answer(&rx, 2);
    assert!(!ok && said.contains("no conozco la cuenta"), "{said}");
    let made = scratch.root.join("workspaces/repo/feat-acct");
    assert!(!made.exists(), "a refused account leaves no worktree behind");

    send(&stream, Frame::Message(new(3, repo.clone(), None, None)));
    let (ok, said) = answer(&rx, 3);
    assert!(ok, "without an account a folder opens as before: {said}");
}

/// One HTTP request to the phone server on `port`: the status line and the body.
fn http(port: u16, method: &str, path: &str, token: Option<&str>, body: &str) -> (String, String) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let token = token.map(|t| format!("X-Hangar-Token: {t}\r\n")).unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{token}Content-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    let status = reply.lines().next().unwrap_or_default().to_string();
    let body = reply.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
    (status, body)
}

#[test]
fn the_daemon_lists_a_session_s_browsers_and_says_why_when_it_cannot() {
    let (mut scratch, profile, folder) = profile("browsers", &format!("echo {MARKER}"));
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let ask = |id: u64, session: &str| {
        send(&stream, Frame::Message(ClientMessage::Browsers { id, session: session.into() }));
        wait_for(&rx, &mut String::new(), "the browsers", |f, _| match f {
            Frame::Message(DaemonMessage::Browsers { id: got, browsers, error }) if *got == id => {
                Some((browsers.clone(), error.clone()))
            }
            _ => None,
        })
    };
    let (none, error) = ask(1, "nope");
    assert!(none.is_empty());
    assert!(error.is_some_and(|e| e.contains("nope")));
    let session = new_session(&stream, &rx, &folder, 2);
    let (browsers, error) = ask(3, &session);
    assert_eq!((browsers, error), (Vec::new(), None), "a shell that started no browser");
}

#[test]
fn the_phone_lists_sessions_with_the_token_and_what_it_says_reaches_the_terminal() {
    let (mut scratch, profile, folder) = profile("phone", &format!("echo {MARKER}"));
    let config_file = profile.join("config/config.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config_file).unwrap()).unwrap();
    config["phone"] = serde_json::json!({"enabled": true, "port": 0});
    std::fs::write(&config_file, config.to_string()).unwrap();
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    send(&stream, Frame::Message(ClientMessage::Phone { id: 1 }));
    let settings = wait_for(&rx, &mut String::new(), "the phone settings", |f, _| match f {
        Frame::Message(DaemonMessage::Phone { id: 1, settings }) => Some(settings.clone()),
        _ => None,
    });
    assert_eq!(settings.token.len(), 64, "the daemon wrote a token: {settings:?}");
    let port = settings.listening.expect("the phone server listens");
    let saved = std::fs::read_to_string(&config_file).unwrap();
    assert!(saved.contains(&settings.token), "the token is in config.json");

    let session = new_session(&stream, &rx, &folder, 2);
    attach(&stream, &session, 3, 100, 30);
    let mut out = String::new();
    wait_for(&rx, &mut out, "the marker", |_, o| o.contains(MARKER).then_some(()));

    let (refused, _) = http(port, "GET", "/api/sessions", None, "");
    assert!(refused.contains("401"), "no token, no sessions: {refused}");
    let (wrong, _) = http(port, "GET", "/api/sessions", Some("nope"), "");
    assert!(wrong.contains("401"), "{wrong}");
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let (status, body) = http(port, "GET", "/api/sessions", Some(&settings.token), "");
        assert!(status.contains("200"), "{status}");
        if body.contains(&session) {
            break;
        }
        assert!(Instant::now() < until, "the phone never listed the session: {body}");
        std::thread::sleep(Duration::from_millis(250));
    }

    let path = format!("/api/sessions/{session}/say");
    let said = r#"{"text":"echo phone-$((6*7))"}"#;
    let (status, body) = http(port, "POST", &path, Some(&settings.token), said);
    assert!(status.contains("200"), "{status} {body}");
    wait_for(&rx, &mut out, "the phone's message typed", |_, o| {
        o.contains("phone-42").then_some(())
    });

    // The live terminal draws the same grid, and a held request answers when it changes.
    let live = |query: &str| {
        let path = format!("/api/sessions/{session}/live?n=100{query}");
        let (status, body) = http(port, "GET", &path, Some(&settings.token), "");
        assert!(status.contains("200"), "{status} {body}");
        serde_json::from_str::<serde_json::Value>(&body).unwrap()
    };
    let drawn = live("");
    assert!(drawn["lines"].to_string().contains("phone-42"), "{drawn}");
    assert_eq!((&drawn["cols"], &drawn["asleep"]), (&100.into(), &false.into()));
    let version = drawn["version"].as_str().unwrap().to_string();
    let (status, _) = http(port, "POST", &path, Some(&settings.token), r#"{"text":"echo again"}"#);
    assert!(status.contains("200"), "{status}");
    let changed = live(&format!("&known={version}&wait=15"));
    assert!(changed["lines"].is_array(), "news before the wait is over: {changed}");

    // The old link's token is not a phone with Face ID, so it types nothing by itself.
    for (what, body) in [("type", r#"{"text":"ls"}"#), ("fit", r#"{"cols":40,"rows":30}"#)] {
        let path = format!("/api/sessions/{session}/{what}");
        assert!(http(port, "POST", &path, Some(&settings.token), body).0.contains("403"));
    }
}

#[test]
fn the_phone_turns_on_pairs_a_code_and_a_revoked_device_is_locked_out() {
    use hangar_proto::{PhoneAction, PhoneState};
    let (mut scratch, profile, _folder) = profile("pairing", &format!("echo {MARKER}"));
    let config_file = profile.join("config/config.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config_file).unwrap()).unwrap();
    config["phone"] = serde_json::json!({"enabled": false, "port": 0});
    std::fs::write(&config_file, config.to_string()).unwrap();
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let control = |id: u64, action: PhoneAction| -> (PhoneState, Option<String>) {
        send(&stream, Frame::Message(ClientMessage::PhoneControl { id, action }));
        wait_for(&rx, &mut String::new(), "the phone state", |f, _| match f {
            Frame::Message(DaemonMessage::PhoneState { id: got, state, error }) if *got == id => {
                Some((state.clone(), error.clone()))
            }
            _ => None,
        })
    };
    let (off, _) = control(1, PhoneAction::Status);
    assert_eq!((off.enabled, off.listening), (false, None));
    let (_, refused) = control(2, PhoneAction::Pair);
    assert!(refused.is_some(), "no code while the server is off");

    let (on, error) = control(3, PhoneAction::Enable { on: true });
    assert_eq!(error, None);
    let port = on.listening.expect("on without restarting the daemon");
    let (paired, _) = control(4, PhoneAction::Pair);
    let code = paired.pairings.last().expect("a code").code.clone();
    assert!(paired.base.starts_with("http"));

    let body = r#"{"code":"WRONGWRO","name":"Pixel"}"#;
    assert!(http(port, "POST", "/api/pair", None, body).0.contains("401"));
    let body = format!(r#"{{"code":"{code}","name":"Pixel"}}"#);
    let (status, reply) = http(port, "POST", "/api/pair", None, &body);
    assert!(status.contains("200"), "{status} {reply}");
    let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
    let token = reply["token"].as_str().unwrap().to_string();
    let device = reply["device"].as_str().unwrap().to_string();
    assert!(http(port, "POST", "/api/pair", None, &body).0.contains("410"), "used once");
    let (status, info) = http(port, "GET", "/api/info", Some(&token), "");
    assert!(status.contains("200") && info.contains("\"api\":1"), "{status} {info}");

    // The tick writes the device into config.json, with the hash and never the token.
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let saved = std::fs::read_to_string(&config_file).unwrap();
        if saved.contains(&device) {
            assert!(!saved.contains(&token), "the token itself is not saved");
            assert!(saved.contains(&hangar_core::pairing::token_hash(&token)));
            break;
        }
        assert!(Instant::now() < until, "the device never reached config.json");
        std::thread::sleep(Duration::from_millis(250));
    }
    let (listed, _) = control(5, PhoneAction::Status);
    assert_eq!(listed.devices.len(), 1);
    assert_eq!(listed.pairings.last().unwrap().paired.as_ref().unwrap().name, "Pixel");

    let (_, error) = control(6, PhoneAction::Revoke { device: device.clone() });
    assert_eq!(error, None);
    assert!(http(port, "GET", "/api/info", Some(&token), "").0.contains("401"));
    let saved = std::fs::read_to_string(&config_file).unwrap();
    assert!(!saved.contains(&device), "revoked in config.json too");

    let (off, _) = control(7, PhoneAction::Enable { on: false });
    assert_eq!((off.enabled, off.listening), (false, None));
    std::thread::sleep(Duration::from_millis(300));
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err(), "the port closed");
}

#[test]
fn a_revoke_right_after_a_pairing_wins_and_stopping_keeps_what_was_queued() {
    use hangar_proto::{PhoneAction, PhoneState};
    let (mut scratch, profile, _folder) = profile("revoking", &format!("echo {MARKER}"));
    let config_file = profile.join("config/config.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config_file).unwrap()).unwrap();
    config["phone"] = serde_json::json!({"enabled": false, "port": 0});
    std::fs::write(&config_file, config.to_string()).unwrap();
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let mut next = 0;
    let mut control = |action: PhoneAction| -> (PhoneState, Option<String>) {
        next += 1;
        let id = next;
        send(&stream, Frame::Message(ClientMessage::PhoneControl { id, action }));
        wait_for(&rx, &mut String::new(), "the phone state", |f, _| match f {
            Frame::Message(DaemonMessage::PhoneState { id: got, state, error }) if *got == id => {
                Some((state.clone(), error.clone()))
            }
            _ => None,
        })
    };
    let pair = |control: &mut dyn FnMut(PhoneAction) -> (PhoneState, Option<String>)| {
        let (state, _) = control(PhoneAction::Pair);
        let port = state.listening.unwrap();
        let code = state.pairings.last().unwrap().code.clone();
        let body = format!(r#"{{"code":"{code}","name":"Pixel"}}"#);
        let (status, reply) = http(port, "POST", "/api/pair", None, &body);
        assert!(status.contains("200"), "{status} {reply}");
        let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
        (
            port,
            reply["token"].as_str().unwrap().to_string(),
            reply["device"].as_str().unwrap().to_string(),
        )
    };
    let saved = || std::fs::read_to_string(&config_file).unwrap();

    control(PhoneAction::Enable { on: true });
    // Revoked by a client before the daemon's tick wrote the pairing: it stays revoked.
    let (port, token, first) = pair(&mut control);
    control(PhoneAction::Revoke { device: first.clone() });
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(!saved().contains(&first), "the queued pairing did not write it back");
    assert!(http(port, "GET", "/api/info", Some(&token), "").0.contains("401"));

    // Paired, then the server turned off before the tick: the device is kept.
    let (_, _, second) = pair(&mut control);
    control(PhoneAction::Enable { on: false });
    assert!(saved().contains(&second), "a pairing queued at stop is written");

    // Revoked from the phone, then the server turned off before the tick: it stays revoked
    // after the server comes back.
    let (state, _) = control(PhoneAction::Enable { on: true });
    let port = state.listening.unwrap();
    let (_, token, third) = pair(&mut control);
    let path = format!("/api/devices/{third}");
    assert!(http(port, "DELETE", &path, Some(&token), "").0.contains("200"));
    control(PhoneAction::Enable { on: false });
    assert!(!saved().contains(&third), "a revocation queued at stop is written");
    let (state, _) = control(PhoneAction::Enable { on: true });
    let port = state.listening.unwrap();
    assert!(http(port, "GET", "/api/info", Some(&token), "").0.contains("401"));
}

/// Leaves a control request the way the `hangar` CLI does, for `account` (`None` is the user),
/// and waits for the daemon's reply.
fn ask(profile: &Path, account: Option<&Path>, action: Action) -> Reply {
    let id = hangar_core::ids::new_id();
    let request = Request {
        id: id.clone(),
        caller: None,
        deadline_ms: hangar_core::ids::now_ms() + 60_000,
        account: account.map(Path::to_path_buf),
        action,
    };
    let control = profile.join("state/control");
    let requests = control.join("requests");
    std::fs::create_dir_all(&requests).unwrap();
    let partial = requests.join(format!(".{id}"));
    std::fs::write(&partial, serde_json::to_string(&request).unwrap()).unwrap();
    std::fs::rename(&partial, requests.join(format!("{id}.json"))).unwrap();
    let reply = control.join(format!("replies/{id}.json"));
    let text = wait_for_file(&reply);
    let _ = std::fs::remove_file(&reply);
    serde_json::from_str(&text).unwrap()
}

const GREEN_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
<rect width="40" height="20" fill="#00ff00"/></svg>"##;

#[test]
fn an_image_becomes_the_project_logo_and_clearing_the_icon_removes_it() {
    let (mut scratch, profile, repo) = profile_with_repo("logo");
    scratch.daemon = Some(start_daemon(&profile));
    client(&endpoint_of(&profile));
    let files = scratch.root.join("pictures");
    std::fs::create_dir_all(&files).unwrap();
    let (png, svg, text, big) =
        (files.join("a.png"), files.join("a.svg"), files.join("a.txt"), files.join("b.png"));
    std::fs::write(&png, hangar_core::logo::square_png(GREEN_SVG).unwrap()).unwrap();
    std::fs::write(&svg, GREEN_SVG).unwrap();
    std::fs::write(&text, "not a picture").unwrap();
    let mut huge = std::fs::read(&png).unwrap();
    huge.resize(hangar_core::logo::MAX_BYTES as usize + 1, 0);
    std::fs::write(&big, huge).unwrap();
    let icon = |icon: &str, image: Option<&Path>| Action::Icon {
        repo: repo.clone(),
        icon: icon.into(),
        image: image.map(Path::to_path_buf),
    };
    let config_file = profile.join("config/config.json");
    let logo = hangar_core::logo::file_for(&profile.join("config/logos"), &repo);

    for picture in [&png, &svg] {
        let reply = ask(&profile, None, icon("", Some(picture)));
        assert!(reply.ok, "{}", reply.message);
        assert_eq!(reply.message, "logo de repo cambiado");
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&config_file).unwrap()).unwrap();
        let named = saved["logos"][repo.to_string_lossy().as_ref()].as_str().map(PathBuf::from);
        assert_eq!(named.as_ref(), Some(&logo), "config.json names the logo: {saved}");
        let bytes = std::fs::read(&logo).unwrap();
        assert!(bytes.starts_with(b"\x89PNG"), "kept as a PNG");
    }
    for refused in [&text, &big] {
        let reply = ask(&profile, None, icon("", Some(refused)));
        assert!(!reply.ok);
        assert_eq!(reply.message, hangar_core::logo::REFUSED);
    }
    assert!(logo.is_file(), "a refused picture leaves the logo as it was");

    let reply = ask(&profile, None, icon("", None));
    assert!(reply.ok, "{}", reply.message);
    let saved = std::fs::read_to_string(&config_file).unwrap();
    assert!(!saved.contains("\"logos\""), "clearing forgets the logo: {saved}");
    assert!(!logo.exists(), "and deletes its file");
}

#[test]
fn agent_commands_refuse_another_account_s_session_as_if_it_were_missing() {
    let (mut scratch, profile, folder) = profile("agent-accounts", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &folder);
    let (mine, theirs) = (scratch.root.join("acct-work"), scratch.root.join("acct-other"));
    let recorded = profile.join("state/control/accounts");
    std::fs::create_dir_all(&recorded).unwrap();
    std::fs::write(recorded.join(&session), mine.display().to_string()).unwrap();
    // A change is logged against the state a tick already saw, so one has to see it first.
    list_until(&stream, &rx, "it listed", |(snap, _, _)| state_of(snap, &session));
    std::thread::sleep(Duration::from_millis(1_200));
    report(&profile, &session, "needs-you");
    list_until(&stream, &rx, "it asking", |(snap, _, _)| {
        is_in(snap, &session, "needs-you").then_some(())
    });

    let s = || session.clone();
    for action in [
        Action::Pr { session: s() },
        Action::Media { session: s() },
        Action::Tasks { session: s() },
        Action::Review { session: s(), base: "session".into() },
        Action::Definition { session: s(), path: folder.join("a.rs"), line: 0, column: 0 },
        Action::SetState { session: s(), state: "done".into() },
        Action::Snooze { session: s(), until_ms: 0 },
        Action::RemoveWorktree { session: s(), force: true },
        Action::Wake { session: s() },
        Action::Outside { session: s(), program: "code".into() },
        Action::Detail { sessions: vec![s()] },
    ] {
        let reply = ask(&profile, Some(&theirs), action.clone());
        assert!(!reply.ok, "{action:?} was let through: {}", reply.message);
        assert_eq!(reply.message, hangar_core::control::NOT_FOUND_SESSION, "{action:?}");
    }
    let events = Action::Events { since_ms: 0, wait_ms: 0 };
    let reply = ask(&profile, Some(&theirs), events.clone());
    assert_eq!(reply.message, "Sin eventos.", "another account's events are left out");
    // The log catches up with the state on the daemon's tick.
    let until = Instant::now() + Duration::from_secs(30);
    let own = loop {
        let reply = ask(&profile, Some(&mine), events.clone());
        if reply.message.contains(&session) || Instant::now() > until {
            break reply.message;
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    assert!(own.contains(&session), "its own are listed: {own}");
    let reply = ask(&profile, Some(&theirs), events);
    assert_eq!(reply.message, "Sin eventos.", "and still not another account's");
    let reply = ask(&profile, Some(&mine), Action::Detail { sessions: vec![s()] });
    assert!(reply.ok && reply.message.starts_with(&session), "{}", reply.message);
    let reply = ask(&profile, Some(&mine), Action::SetState { session: s(), state: "done".into() });
    assert!(reply.ok, "{}", reply.message);
}

#[test]
fn the_daemon_answers_an_agent_s_reads_and_changes_of_a_session() {
    let (mut scratch, profile, folder) = profile("agent-reads", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &folder);
    let s = || session.clone();
    let since = hangar_core::ids::now_ms();

    let detail = ask(&profile, None, Action::Detail { sessions: vec![s(), "gone".into()] });
    assert!(detail.ok && detail.message.contains("carpeta: "), "{}", detail.message);
    let pr = ask(&profile, None, Action::Pr { session: s() });
    assert!(pr.ok && pr.message.contains("no tiene pull request"), "{}", pr.message);
    for action in [Action::Media { session: s() }, Action::Tasks { session: s() }] {
        let reply = ask(&profile, None, action);
        assert_eq!(reply.message, "esa sesión todavía no tiene conversación");
    }

    let reply = ask(&profile, None, Action::SetState { session: s(), state: "needs-you".into() });
    assert!(reply.ok, "{}", reply.message);
    list_until(&stream, &rx, "it asking", |(snap, _, _)| {
        is_in(snap, &session, "needs-you").then_some(())
    });
    let paused = ask(&profile, None, Action::SetState { session: s(), state: "paused".into() });
    assert!(!paused.ok, "pausing is hangar pause: {}", paused.message);
    let until = Instant::now() + Duration::from_secs(30);
    let logged = loop {
        let reply = ask(&profile, None, Action::Events { since_ms: since, wait_ms: 0 });
        if reply.message.contains("te necesita") || Instant::now() > until {
            break reply.message;
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    assert!(logged.contains(&session) && logged.contains("te necesita"), "{logged}");
    let started = Instant::now();
    let later = hangar_core::ids::now_ms() + 60_000;
    let none = ask(&profile, None, Action::Events { since_ms: later, wait_ms: 1_500 });
    assert_eq!(none.message, "Sin eventos.");
    assert!(started.elapsed() >= Duration::from_millis(1_400), "it waited for one");

    let snooze = ask(&profile, None, Action::Snooze { session: s(), until_ms: later });
    assert!(snooze.ok && snooze.message.starts_with("pospuesta hasta las"), "{}", snooze.message);
    let detail = ask(&profile, None, Action::Detail { sessions: vec![s()] });
    assert!(detail.message.contains("pospuesta hasta las"), "{}", detail.message);
    let back = ask(&profile, None, Action::Snooze { session: s(), until_ms: 0 });
    assert_eq!(back.message, "ya no está pospuesta");

    let wake = ask(&profile, None, Action::Wake { session: s() });
    assert_eq!((wake.ok, wake.message.as_str()), (true, "la desperté"));
    list_until(&stream, &rx, "it awake", |(snap, _, _)| {
        snap.sessions.iter().any(|x| x.id == session && !x.asleep).then_some(())
    });
    let again = ask(&profile, None, Action::Wake { session: s() });
    assert_eq!(again.message, "esa sesión ya estaba despierta");

    let bogus = ask(&profile, None, Action::Outside { session: s(), program: "bogus".into() });
    assert!(!bogus.ok && bogus.message.contains("no conozco"), "{}", bogus.message);

    let record = hangar_core::config::ViewRecord { name: "mías".into(), ..Default::default() };
    assert!(ask(&profile, None, Action::SaveView { record }).ok);
    let delete =
        || Action::DeleteView { name: "mías".into(), project: None, more_projects: Vec::new() };
    let deleted = ask(&profile, None, delete());
    assert_eq!((deleted.ok, deleted.message.as_str()), (true, "borré la vista «mías»"));
    assert!(!ask(&profile, None, delete()).ok, "a deleted view is gone");
    // A view of two projects is deleted by naming both, never by its first alone.
    let (first, other) = (std::path::PathBuf::from("/w/uno"), std::path::PathBuf::from("/w/dos"));
    let record = hangar_core::config::ViewRecord {
        name: "dos".into(),
        project: Some(first.clone()),
        more_projects: vec![other.clone()],
        ..Default::default()
    };
    assert!(ask(&profile, None, Action::SaveView { record }).ok);
    let by = |more_projects: Vec<std::path::PathBuf>| Action::DeleteView {
        name: "dos".into(),
        project: Some(first.clone()),
        more_projects,
    };
    assert!(!ask(&profile, None, by(Vec::new())).ok, "its first project does not name it");
    assert!(ask(&profile, None, by(vec![other.clone()])).ok);

    let quiet = ask(&profile, None, Action::Quiet { on: true, until_ms: None });
    assert_eq!(quiet.message, "No molestar encendido hasta que lo apagues");
    list_until(&stream, &rx, "quiet on", |(_, _, quiet)| quiet.is_some().then_some(()));
    assert!(ask(&profile, None, Action::Quiet { on: false, until_ms: None }).ok);
    list_until(&stream, &rx, "quiet off", |(_, _, quiet)| quiet.is_none().then_some(()));
}

#[test]
fn an_agent_reviews_a_worktree_asks_for_a_definition_and_removes_it() {
    let (mut scratch, profile, repo) = profile_with_repo("agent-review");
    let tree = scratch.root.join("tree");
    git(&repo, &["worktree", "add", "-q", "-b", "feat", tree.to_str().unwrap()]);
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &tree);
    let s = || session.clone();
    let review = || Action::Review { session: s(), base: "uncommitted".into() };

    let clean = ask(&profile, None, review());
    assert_eq!((clean.ok, clean.message.as_str()), (true, "Sin cambios para revisar."));
    std::fs::write(tree.join("readme.md"), "hi\nthere\n").unwrap();
    let changed = ask(&profile, None, review());
    assert!(changed.ok, "{}", changed.message);
    assert!(changed.message.contains("1 archivos cambiados"), "{}", changed.message);
    assert!(changed.message.contains("readme.md  +1 -0"), "{}", changed.message);
    let unknown = ask(&profile, None, Action::Review { session: s(), base: "ayer".into() });
    assert!(!unknown.ok);

    let place = |path: PathBuf| Action::Definition { session: s(), path, line: 0, column: 0 };
    let none = ask(&profile, None, place(tree.join("readme.md")));
    assert!(!none.ok && !none.message.is_empty(), "no server reads markdown: {}", none.message);

    // The daemon learns the repository's worktrees within a few seconds of starting.
    let until = Instant::now() + Duration::from_secs(60);
    let refused = loop {
        let reply = ask(&profile, None, Action::RemoveWorktree { session: s(), force: false });
        if !reply.message.contains("no repository") || Instant::now() > until {
            break reply;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    assert!(!refused.ok, "pending work is refused: {}", refused.message);
    assert!(tree.exists());
    let removed = ask(&profile, None, Action::RemoveWorktree { session: s(), force: true });
    assert!(removed.ok, "{}", removed.message);
    assert!(!tree.exists(), "the worktree is gone");
}

/// Whether the session list says the lid is held, asked until it says `on`.
fn lid_until(stream: &Stream, rx: &mpsc::Receiver<Frame<DaemonMessage>>, on: bool) {
    let what = if on { "the lid held" } else { "the lid let go" };
    list_until(stream, rx, what, |(snap, _, _)| (snap.lid == on).then_some(()));
}

#[test]
fn the_daemon_holds_the_lid_for_the_cli_with_no_window_and_lets_go_on_stop() {
    let (mut scratch, profile, _) = profile("lid", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let held = ask(&profile, None, Action::Lid { on: true });
    if !held.ok && held.message.contains("systemd-inhibit") {
        eprintln!("skipped: this machine has no logind to hold the lid ({})", held.message);
        return;
    }
    assert!(held.ok, "no window is needed: {}", held.message);
    lid_until(&stream, &rx, true);
    // The file is rewritten on the daemon's next tick.
    let file = profile.join("state/control/sessions.json");
    let until = Instant::now() + Duration::from_secs(15);
    let written = loop {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        if text.contains("\"lid\":true") || Instant::now() > until {
            break text;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(written.contains("\"lid\":true"), "the CLI's list says so too: {written}");

    send(&stream, Frame::Message(ClientMessage::Lid { id: 7, on: false }));
    assert!(answer(&rx, 7).0, "a client turns it off");
    lid_until(&stream, &rx, false);
    assert!(ask(&profile, None, Action::Lid { on: true }).ok);
    lid_until(&stream, &rx, true);

    let stopped = hangard(&profile, &["stop"]).output().unwrap();
    assert!(stopped.status.success(), "{}", String::from_utf8_lossy(&stopped.stderr));
    let daemon = scratch.daemon.as_mut().unwrap();
    assert!(wait_exit(daemon, Duration::from_secs(15)).is_some_and(|s| s.success()));
    if cfg!(unix) {
        let out = Command::new("systemd-inhibit").arg("--list").output().unwrap();
        let listed = String::from_utf8_lossy(&out.stdout);
        assert!(
            !listed.lines().any(|l| l.starts_with("Hangar") && l.contains("handle-lid-switch")),
            "the inhibitor ends with the daemon: {listed}"
        );
    }
    // A daemon that starts again starts with it off, whatever the last one held.
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let (snapshot, _, _) = list(&stream, &rx, 9);
    assert!(!snapshot.lid);
}

#[test]
fn a_session_beside_another_runs_an_empty_shell_or_the_agent_it_was_given() {
    let (mut scratch, profile, folder) = profile("run", &format!("echo {MARKER}"));
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let new = |id: u64, run: &str, asleep: bool| ClientMessage::New {
        id,
        folder: folder.clone(),
        name: None,
        asleep,
        repo: None,
        branch: None,
        chat: None,
        account: None,
        run: Some(run.into()),
    };
    send(&stream, Frame::Message(new(1, "shell", false)));
    let (ok, shell) = answer(&rx, 1);
    assert!(ok, "{shell}");
    attach(&stream, &shell, 2, 100, 30);
    type_line(&stream, &shell, "echo shell-$((2+3))");
    let mut out = String::new();
    wait_for(&rx, &mut out, "the shell's answer", |_, o| o.contains("shell-5").then_some(()));
    assert!(!out.contains(MARKER), "an empty terminal runs no agent: {out:?}");

    send(&stream, Frame::Message(new(3, "codex", true)));
    let (ok, codex) = answer(&rx, 3);
    assert!(ok, "{codex}");
    send(&stream, Frame::Message(new(4, "vim", true)));
    let (ok, refused) = answer(&rx, 4);
    assert!(!ok && refused.contains("vim"), "{refused}");
    send(&stream, Frame::Message(ClientMessage::List { id: 5 }));
    let records = wait_for(&rx, &mut String::new(), "the records", |f, _| match f {
        Frame::Message(DaemonMessage::Sessions { id: Some(5), records, .. }) => {
            Some(records.clone())
        }
        _ => None,
    });
    let run_of = |id: &str| records.iter().find(|r| r.id == id).and_then(|r| r.run.clone());
    assert_eq!(run_of(&shell).as_deref(), Some("shell"));
    assert_eq!(run_of(&codex).as_deref(), Some("codex"));

    let prompted = ask(
        &profile,
        None,
        Action::New {
            id: "p1".into(),
            folder: Some(folder.clone()),
            repo: None,
            branch: None,
            name: None,
            prompt: Some("hola".into()),
            background: true,
            account: String::new(),
            run: Some("shell".into()),
        },
    );
    assert!(!prompted.ok && prompted.message.contains("--prompt"), "{}", prompted.message);

    // Restored after a restart, the empty terminal is still one.
    let forced = hangard(&profile, &["stop", "--force"]).output().unwrap();
    assert!(forced.status.success());
    let daemon = scratch.daemon.as_mut().unwrap();
    assert!(wait_exit(daemon, Duration::from_secs(15)).is_some());
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    send(&stream, Frame::Message(ClientMessage::Wake { id: 6, session: shell.clone() }));
    assert!(answer(&rx, 6).0);
    attach(&stream, &shell, 7, 100, 30);
    type_line(&stream, &shell, "echo back-$((3+4))");
    let mut out = String::new();
    wait_for(&rx, &mut out, "the restored shell", |_, o| o.contains("back-7").then_some(()));
    assert!(!out.contains(MARKER), "it wakes as an empty shell: {out:?}");
}

#[test]
fn link_titles_survive_a_window_that_saves_an_older_record_and_artifacts_are_served() {
    let (mut scratch, profile, folder) = profile("titles", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &folder);
    if let Some(mut daemon) = scratch.daemon.take() {
        let _ = daemon.kill();
        let _ = daemon.wait();
    }
    // What hangard saved from a transcript: a title and its copy of the artifact's file.
    let copy = scratch.root.join("palettes.html");
    std::fs::write(&copy, "<h1>Paletas</h1>").unwrap();
    let url = "https://claude.ai/artifact/k6yx";
    let store = serde_json::json!({"sessions": {session.clone(): {"session": "c1", "read": 0,
        "info": [{"url": url, "title": "LaPotra palettes", "source": "artifact", "copy": copy}]}}});
    std::fs::write(profile.join("state").join("links.json"), store.to_string()).unwrap();
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let titled = |details: &[SessionDetail]| {
        details.iter().find(|d| d.session == session).and_then(|d| d.links.first().cloned())
    };
    let (_, details, _) = list(&stream, &rx, 2);
    assert_eq!(titled(&details).and_then(|i| i.title).as_deref(), Some("LaPotra palettes"));

    // A window built before titles existed saves the record whole, with no titles in it.
    let record = hangar_proto::LinkRecord { found: vec![url.into()], ..Default::default() };
    let update = ClientMessage::Update {
        id: 3,
        session: session.clone(),
        unread: None,
        chatting: None,
        links: Some(record),
    };
    send(&stream, Frame::Message(update));
    assert!(answer(&rx, 3).0);
    let (_, details, _) = list(&stream, &rx, 4);
    assert_eq!(titled(&details).and_then(|i| i.title).as_deref(), Some("LaPotra palettes"));

    let ask = |id: u64, url: &str| {
        let request =
            hangar_proto::CodeRequest::Artifact { session: session.clone(), url: url.into() };
        send(&stream, Frame::Message(ClientMessage::Code { id, request }));
        wait_for(&rx, &mut String::new(), "the artifact", |f, _| match f {
            Frame::Message(DaemonMessage::Code { id: got, answer }) if *got == id => {
                Some(Ok(answer.clone()))
            }
            Frame::Message(DaemonMessage::Done { id: got, message, .. }) if *got == id => {
                Some(Err(message.clone()))
            }
            _ => None,
        })
    };
    match ask(5, url) {
        Ok(hangar_proto::CodeAnswer::Text { text, .. }) => assert_eq!(text, "<h1>Paletas</h1>"),
        other => panic!("the artifact's text, not {other:?}"),
    }
    assert!(ask(6, "https://claude.ai/artifact/other").is_err(), "only its own artifacts");
}

fn window_client(profile: &Path) -> (std::sync::Arc<Stream>, mpsc::Receiver<Frame<DaemonMessage>>) {
    let stream = wait_connect(&endpoint_of(profile));
    let rx = frames(stream.clone());
    let hello = ClientMessage::Hello { protocol: PROTOCOL, client: "e2e".into(), window: true };
    send(&stream, Frame::Message(hello));
    wait_for(&rx, &mut String::new(), "the welcome", |f, _| {
        matches!(f, Frame::Message(DaemonMessage::Welcome { .. })).then_some(())
    });
    (stream, rx)
}

/// The session a window shows is `active` in the list, and finishing there is not logged as
/// worth telling: the user is looking at it.
#[test]
fn the_session_on_screen_is_active_and_finishing_there_is_not_news() {
    let (mut scratch, profile, folder) = profile("active", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = window_client(&profile);
    let session = asleep_session(&stream, &rx, &folder);
    send(&stream, Frame::Message(ClientMessage::Showing { session: Some(session.clone()) }));
    report(&profile, &session, "working");
    list_until(&stream, &rx, "it working", |(snap, _, _)| {
        is_in(snap, &session, "working").then_some(())
    });
    report(&profile, &session, "done");
    let snapshot = list_until(&stream, &rx, "it done", |(snap, _, _)| {
        is_in(snap, &session, "done").then(|| snap.clone())
    });
    assert_eq!(snapshot.active.as_deref(), Some(session.as_str()));
    // The file is rewritten on the daemon's next tick.
    let (file, wanted) =
        (profile.join("state/control/sessions.json"), format!("\"active\":\"{session}\""));
    let until = Instant::now() + Duration::from_secs(15);
    let written = loop {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        if text.contains(&wanted) || Instant::now() > until {
            break text;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(written.contains(&wanted), "{written}");
    let logged = events(&stream, &rx, 5, 0);
    assert!(logged.iter().all(|e| e.what != What::Finished { estado: None }), "{logged:?}");
}

/// A pull request or issue linked to a session gets its title from `gh`, so every client
/// names it `#12 · title` instead of a number.
#[test]
fn linked_pull_requests_and_issues_get_their_titles_from_gh() {
    let (mut scratch, profile, folder) = profile("gh-titles", "echo hi");
    let gh = fake_gh(&scratch.root.join("bin"), r#"{"title":"Totals are off by one"}"#);
    let daemon = hangard(&profile, &[])
        .env("HANGAR_GH", &gh)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    scratch.daemon = Some(daemon);
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &folder);
    let issue = "https://github.com/acme/web/issues/12";
    let linked =
        ask(&profile, None, Action::Link { session: session.clone(), links: vec![issue.into()] });
    assert!(linked.ok, "{}", linked.message);
    let title = list_until(&stream, &rx, "the issue's title", |(_, details, _)| {
        let detail = details.iter().find(|d| d.session == session)?;
        detail.links.iter().find(|l| l.url == issue).and_then(|l| l.title.clone())
    });
    assert_eq!(title, "Totals are off by one");
}

/// `hangar close` from inside a pane is answered "ok" and the session goes after a short grace.
#[test]
fn hangar_close_answers_ok_and_closes_the_session_after_a_grace() {
    let (mut scratch, profile, folder) = profile("close", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let session = asleep_session(&stream, &rx, &folder);
    let requests = profile.join("state/close");
    std::fs::create_dir_all(&requests).unwrap();
    std::fs::write(requests.join(&session), "session").unwrap();
    let reply = wait_for_file(&profile.join("state/close-reply").join(&session));
    assert!(reply.starts_with("ok\n"), "{reply}");
    list_until(&stream, &rx, "the session gone", |(snap, _, _)| {
        snap.sessions.iter().all(|s| s.id != session).then_some(())
    });
}

/// A window hears the settings another client saved, with the whole config as it now is.
#[test]
fn settings_one_client_saves_reach_the_other_clients() {
    let (mut scratch, profile, _) = profile("config-changed", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (window, window_rx) = window_client(&profile);
    let (saver, saver_rx) = client(&endpoint_of(&profile));
    let save = ClientMessage::SaveConfig {
        id: 1,
        base: serde_json::json!({}),
        config: serde_json::json!({"font": "Mono 15"}),
    };
    send(&saver, Frame::Message(save));
    assert!(answer(&saver_rx, 1).0);
    let font = wait_for(&window_rx, &mut String::new(), "the new settings", |f, _| match f {
        Frame::Message(DaemonMessage::ConfigChanged { config }) => {
            config.get("font").and_then(|f| f.as_str()).map(String::from)
        }
        _ => None,
    });
    assert_eq!(font, "Mono 15");
    drop(window);
}

/// A `config.json` edited by hand reaches the windows; one that does not read keeps the last
/// good config, is not written over, and the windows hear where it is wrong.
#[test]
fn settings_a_hand_edit_reaches_the_windows_and_a_broken_one_is_kept_out() {
    let (mut scratch, profile, _) = profile("config-hand-edit", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (window, rx) = window_client(&profile);
    let file = profile.join("config/config.json");
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    doc["theme"] = "light".into();
    std::fs::write(&file, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    let theme = wait_for(&rx, &mut String::new(), "the edited theme", |f, _| match f {
        Frame::Message(DaemonMessage::ConfigChanged { config }) => {
            config.get("theme").and_then(|t| t.as_str()).map(String::from)
        }
        _ => None,
    });
    assert_eq!(theme, "light");

    let broken = "{\n  \"repos\": [],\n  \"theme\": \"light\",\n}";
    std::fs::write(&file, broken).unwrap();
    let problem = wait_for(&rx, &mut String::new(), "the problem", |f, _| match f {
        Frame::Message(DaemonMessage::ConfigProblem { problem }) => problem.clone(),
        _ => None,
    });
    assert!(problem.contains("línea 4"), "{problem}");
    // A save while the file is broken does not write over the user's text.
    let (saver, saver_rx) = client(&endpoint_of(&profile));
    let save = ClientMessage::SaveConfig {
        id: 1,
        base: serde_json::json!({}),
        config: serde_json::json!({"font": "Mono 15"}),
    };
    send(&saver, Frame::Message(save));
    assert!(answer(&saver_rx, 1).0);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);

    std::fs::write(&file, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    wait_for(&rx, &mut String::new(), "the problem gone", |f, _| match f {
        Frame::Message(DaemonMessage::ConfigProblem { problem: None }) => Some(()),
        _ => None,
    });
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["font"], "Mono 15", "the held save is written once the file reads");
    assert_eq!(saved["theme"], "light");
    drop(window);
}

/// Putting back by hand the very file the daemon last wrote, after breaking it, clears the
/// notice: the daemon does not mistake it for its own write.
#[test]
fn settings_putting_back_the_daemons_own_file_clears_the_problem() {
    let (mut scratch, profile, _) = profile("config-put-back", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (window, rx) = window_client(&profile);
    let (saver, saver_rx) = client(&endpoint_of(&profile));
    let save = ClientMessage::SaveConfig {
        id: 1,
        base: serde_json::json!({}),
        config: serde_json::json!({"font": "Mono 14"}),
    };
    send(&saver, Frame::Message(save));
    assert!(answer(&saver_rx, 1).0);
    let file = profile.join("config/config.json");
    let written = wait_for_file(&file);
    assert!(written.contains("Mono 14"));
    std::fs::write(&file, "{ \"repos\": [], ").unwrap();
    wait_for(&rx, &mut String::new(), "the problem", |f, _| match f {
        Frame::Message(DaemonMessage::ConfigProblem { problem: Some(_) }) => Some(()),
        _ => None,
    });
    std::fs::write(&file, &written).unwrap();
    wait_for(&rx, &mut String::new(), "the problem gone", |f, _| match f {
        Frame::Message(DaemonMessage::ConfigProblem { problem: None }) => Some(()),
        _ => None,
    });
    drop(window);
}

/// A session whose program ended starts it again when woken, instead of keeping the dead screen.
#[test]
fn waking_a_session_whose_program_ended_starts_it_again() {
    let (mut scratch, profile, folder) = profile("rewake", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let (stream, rx) = client(&endpoint_of(&profile));
    let new = ClientMessage::New {
        id: 1,
        folder: folder.clone(),
        name: None,
        asleep: false,
        repo: None,
        branch: None,
        chat: None,
        account: None,
        run: Some("shell".into()),
    };
    send(&stream, Frame::Message(new));
    let (ok, shell) = answer(&rx, 1);
    assert!(ok, "{shell}");
    attach(&stream, &shell, 2, 100, 30);
    type_line(&stream, &shell, "exit");
    wait_for(&rx, &mut String::new(), "the shell's end", |f, _| match f {
        Frame::Message(DaemonMessage::Exited { session }) if *session == shell => Some(()),
        _ => None,
    });
    send(&stream, Frame::Message(ClientMessage::Wake { id: 3, session: shell.clone() }));
    assert!(answer(&rx, 3).0);
    type_line(&stream, &shell, "echo again-$((1+1))");
    let mut out = String::new();
    wait_for(&rx, &mut out, "the shell started again", |_, o| o.contains("again-2").then_some(()));
}

/// `hangar new` puts the new session on the window, in the caller's turn, unless
/// `--background`.
#[test]
fn hangar_new_shows_the_session_on_the_window_unless_background() {
    let (mut scratch, profile, folder) = profile("new-shows", "echo hi");
    scratch.daemon = Some(start_daemon(&profile));
    let stream = wait_connect(&endpoint_of(&profile));
    let rx = frames(stream.clone());
    let hello = ClientMessage::Hello { protocol: PROTOCOL, client: "e2e".into(), window: true };
    send(&stream, Frame::Message(hello));
    wait_for(&rx, &mut String::new(), "the welcome", |f, _| {
        matches!(f, Frame::Message(DaemonMessage::Welcome { .. })).then_some(())
    });
    let new = |background: bool| Action::New {
        id: hangar_core::ids::new_id(),
        folder: Some(folder.clone()),
        repo: None,
        branch: None,
        name: None,
        prompt: None,
        background,
        account: String::new(),
        run: Some("shell".into()),
    };
    let hidden = ask(&profile, None, new(true));
    assert!(hidden.ok, "{}", hidden.message);
    let shown = ask(&profile, None, new(false));
    assert!(shown.ok, "{}", shown.message);
    let mut listed = Vec::new();
    let (asked, was_listed) =
        wait_for(&rx, &mut String::new(), "a Show for the window", |f, _| match f {
            Frame::Message(DaemonMessage::Sessions { snapshot, .. }) => {
                listed = snapshot.sessions.iter().map(|s| s.id.clone()).collect();
                None
            }
            Frame::Message(DaemonMessage::Ui { request }) => match &request.action {
                Action::Show { session } => Some((session.clone(), listed.contains(session))),
                _ => None,
            },
            _ => None,
        });
    assert_eq!(asked, shown.message, "only the session opened without --background");
    assert!(was_listed, "the window got a list holding the session before the Show");
}
