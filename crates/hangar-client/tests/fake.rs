//! The client against a fake daemon on a scratch endpoint, which plays the daemon's side of
//! the protocol by hand.

use hangar_client::{Client, Event, LogEvent, Options, QuietRecord, SessionDetail, What};
use hangar_core::control::{Action, Request, Session as SessionInfo, Snapshot};
use hangar_proto::{ClientMessage, DaemonMessage, Endpoint, Frame, read_frame, write_frame};
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, Listener, ListenerOptions, Stream,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);

struct Scratch {
    dir: PathBuf,
    endpoint: Endpoint,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("hangar-client-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let endpoint = Endpoint::for_state(&dir, false, "test");
    Scratch { dir, endpoint }
}

fn listen(endpoint: &Endpoint) -> Arc<Listener> {
    endpoint.prepare().unwrap();
    let name = match endpoint {
        Endpoint::Socket(path) => path.as_os_str().to_fs_name::<GenericFilePath>().unwrap(),
        Endpoint::Pipe(pipe) => pipe.as_str().to_ns_name::<GenericNamespaced>().unwrap(),
    };
    Arc::new(ListenerOptions::new().name(name).try_overwrite(true).create_sync().unwrap())
}

/// One connection the fake daemon accepted. It is read on the test's thread, so dropping
/// the peer closes the connection, as a daemon that dies does.
struct Peer {
    stream: Stream,
}

impl Peer {
    fn send(&self, message: DaemonMessage) {
        write_frame(&mut &self.stream, &Frame::Message(message)).unwrap();
    }

    fn output(&self, session: &str, bytes: &[u8]) {
        let frame: Frame<DaemonMessage> =
            Frame::Output { session: session.into(), bytes: bytes.to_vec() };
        write_frame(&mut &self.stream, &frame).unwrap();
    }

    /// Reads until the client closes its end.
    fn drain(&self) {
        let mut reader: &Stream = &self.stream;
        while let Ok(Some(_)) = read_frame::<_, ClientMessage>(&mut reader) {}
    }

    /// The first frame `pick` accepts, skipping the others.
    fn expect<T>(&self, what: &str, mut pick: impl FnMut(Frame<ClientMessage>) -> Option<T>) -> T {
        let mut reader: &Stream = &self.stream;
        while let Ok(Some(frame)) = read_frame::<_, ClientMessage>(&mut reader) {
            if let Some(found) = pick(frame) {
                return found;
            }
        }
        panic!("the client closed the connection without sending {what}");
    }
}

fn accept(listener: &Arc<Listener>) -> Peer {
    let (tx, rx) = mpsc::channel();
    let listening = listener.clone();
    std::thread::spawn(move || {
        let _ = tx.send(listening.accept());
    });
    let stream = rx.recv_timeout(WAIT).expect("the client connects").unwrap();
    Peer { stream }
}

/// Accepts the client and welcomes it, as a real daemon does.
fn welcome(listener: &Arc<Listener>) -> Peer {
    let peer = accept(listener);
    peer.expect("its hello", |f| match f {
        Frame::Message(ClientMessage::Hello { client, window, .. }) => {
            assert_eq!((client.as_str(), window), ("test", true));
            Some(())
        }
        _ => None,
    });
    peer.send(DaemonMessage::Welcome { protocol: hangar_proto::PROTOCOL, daemon: "fake".into() });
    peer
}

fn start(endpoint: &Endpoint) -> (Client, Receiver<Event>) {
    let options = Options { client: "test".into(), window: true };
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
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("never saw {what}");
}

#[test]
fn a_save_the_daemon_never_answered_goes_again_to_the_next_daemon() {
    let scratch = scratch("unanswered");
    let listener = listen(&scratch.endpoint);
    let (client, _rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    let config = |font: &str| -> hangar_core::config::Config {
        serde_json::from_value(serde_json::json!({
            "repos": [], "workspaces_dir": "", "command": "x", "font": font
        }))
        .unwrap()
    };
    client.config_loaded(&config("Mono 11"));
    client.save_config(&config("Mono 14"));
    peer.expect("the save", |f| {
        matches!(f, Frame::Message(ClientMessage::SaveConfig { .. })).then_some(())
    });
    drop(peer);

    let next = welcome(&listener);
    // Read on another thread: without the fix nothing more is sent and the read never returns.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let font = next.expect("the save again", |f| match f {
            Frame::Message(ClientMessage::SaveConfig { config, .. }) => {
                config["font"].as_str().map(str::to_string)
            }
            _ => None,
        });
        let _ = tx.send(font);
    });
    let font = rx.recv_timeout(WAIT).expect("the unanswered save reaches the next daemon");
    assert_eq!(font, "Mono 14");
    client.stop();
}

#[test]
fn a_setting_put_back_before_the_daemon_answers_still_reaches_the_daemon() {
    let scratch = scratch("revert");
    let listener = listen(&scratch.endpoint);
    let (client, _rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    let config = |font: &str| -> hangar_core::config::Config {
        serde_json::from_value(serde_json::json!({
            "repos": [], "workspaces_dir": "", "command": "x", "font": font
        }))
        .unwrap()
    };
    client.config_loaded(&config("Mono 11"));

    let first = client.save_config(&config("Mono 14"));
    let sent = peer.expect("the first save", |f| match f {
        Frame::Message(ClientMessage::SaveConfig { id, config, .. }) => Some((id, config)),
        _ => None,
    });
    assert_eq!((sent.0, sent.1["font"].as_str()), (first, Some("Mono 14")));

    // Put back before the daemon answered: the copy equals the base the client still holds.
    client.save_config(&config("Mono 11"));
    peer.send(DaemonMessage::Done { id: first, ok: true, message: String::new() });

    // Read on another thread: without the fix nothing more is sent and the read never returns.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let font = peer.expect("the put-back save", |f| match f {
            Frame::Message(ClientMessage::SaveConfig { config, .. }) => {
                config["font"].as_str().map(str::to_string)
            }
            _ => None,
        });
        let _ = tx.send(font);
    });
    let font = rx.recv_timeout(WAIT).expect("the put-back save reaches the daemon");
    assert_eq!(font, "Mono 11");
    client.stop();
}

#[test]
fn a_welcomed_client_lists_the_sessions() {
    let scratch = scratch("hello");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    assert!(client.connected());
    let asked = client.list();
    let id = peer.expect("the list request", |f| match f {
        Frame::Message(ClientMessage::List { id }) if id == asked => Some(id),
        _ => None,
    });
    let snapshot = Snapshot {
        sessions: vec![SessionInfo { id: "a".into(), name: "one".into(), ..Default::default() }],
        ..Default::default()
    };
    let record = hangar_client::SessionRecord {
        id: "a".into(),
        cwd: "/w".into(),
        name: None,
        paused: false,
        unread: true,
        claude_session: Some("c0ffee".into()),
        chatting: true,
        links: Default::default(),
        run: None,
    };
    let detail = SessionDetail {
        session: "a".into(),
        estado: Some("tests verdes".into()),
        snoozed_until: Some(9),
        ..SessionDetail::default()
    };
    let quiet = Some(QuietRecord { until_ms: None });
    peer.send(DaemonMessage::Sessions {
        id: Some(id),
        snapshot: snapshot.clone(),
        records: vec![record.clone()],
        details: vec![detail.clone()],
        quiet: quiet.clone(),
    });
    let (listed, records, details, heard_quiet) = event(&rx, "the list", |e| match e {
        Event::Sessions { id: Some(got), snapshot, records, details, quiet } if got == asked => {
            Some((snapshot, records, details, quiet))
        }
        _ => None,
    });
    assert_eq!(listed, snapshot);
    assert_eq!(records, vec![record]);
    assert_eq!((details, heard_quiet), (vec![detail], quiet));
    let marked = client.update("a", Some(false), Some(true), None);
    let sent = peer.expect("the update", |f| match f {
        Frame::Message(ClientMessage::Update { id, session, unread, chatting, links })
            if id == marked =>
        {
            Some((session, unread, chatting, links))
        }
        _ => None,
    });
    assert_eq!(sent, ("a".into(), Some(false), Some(true), None));
    client.stop();
}

#[test]
fn a_refused_hello_is_told_to_the_window() {
    let scratch = scratch("refused");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = accept(&listener);
    peer.expect("its hello", |f| {
        matches!(f, Frame::Message(ClientMessage::Hello { .. })).then_some(())
    });
    peer.send(DaemonMessage::Refused { reason: "this daemon speaks protocol 9, not 1".into() });
    let reason = event(&rx, "the refusal", |e| match e {
        Event::Refused { reason } => Some(reason),
        _ => None,
    });
    assert!(reason.contains("protocol 9"), "{reason}");
    assert!(!client.connected());
    client.stop();
}

#[test]
fn a_request_sent_while_disconnected_fails_instead_of_hanging() {
    let scratch = scratch("offline");
    let (client, rx) = start(&scratch.endpoint);
    let asked = client.wake("a");
    let (ok, message) = event(&rx, "the failure", |e| match e {
        Event::Done { id, ok, message } if id == asked => Some((ok, message)),
        _ => None,
    });
    assert!(!ok && !message.is_empty());
    client.stop();
}

#[test]
fn an_attach_draws_the_snapshot_then_live_output_and_types_and_resizes() {
    let scratch = scratch("attach");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    let screen = client.attach("s1", 40, 10, None);
    let (cols, rows) = peer.expect("the attach", |f| match f {
        Frame::Message(ClientMessage::Attach { session, cols, rows, .. }) if session == "s1" => {
            Some((cols, rows))
        }
        _ => None,
    });
    assert_eq!((cols, rows), (40, 10));
    // Something drawn before the attach answer is what the reset must wipe.
    screen.session().feed(b"stale\r\n");
    peer.send(DaemonMessage::Attached {
        id: 1,
        session: "s1".into(),
        cols: 40,
        rows: 10,
        asleep: false,
    });
    peer.output("s1", b"from the snapshot\r\n");
    peer.output("s1", b"\x1b]0;titled\x07live output");
    event(&rx, "the attach", |e| matches!(e, Event::Attached { asleep: false, .. }).then_some(()));
    wait_until("the live output", || screen.text().contains("live output"));
    let text = screen.text();
    assert!(text.starts_with("from the snapshot\nlive output"), "{text:?}");
    assert!(!text.contains("stale"), "{text:?}");
    assert_eq!(screen.title(), "titled");
    assert_eq!(screen.text_between(0, 0, true), "from the snapshot\n");

    screen.session().write(&b"typed\r"[..]);
    let typed = peer.expect("the input", |f| match f {
        Frame::Input { session, bytes } if session == "s1" => Some(bytes),
        _ => None,
    });
    assert_eq!(typed, b"typed\r");
    client.resize("s1", 100, 30);
    let size = peer.expect("the resize", |f| match f {
        Frame::Message(ClientMessage::Resize { session, cols, rows }) if session == "s1" => {
            Some((cols, rows))
        }
        _ => None,
    });
    assert_eq!(size, (100, 30));

    peer.send(DaemonMessage::Exited { session: "s1".into() });
    event(&rx, "the exit", |e| matches!(e, Event::Exited { .. }).then_some(()));
    assert!(screen.exited());
    client.stop();
}

#[test]
fn a_program_that_writes_the_clipboard_raises_a_copy_event_for_its_session() {
    let scratch = scratch("copy");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let noticed = heard.clone();
    let notify: hangar_client::Notify = Box::new(move |notice| {
        if let hangar_client::Notice::Copy(text) = notice {
            noticed.lock().unwrap().push(text);
        }
    });
    // Clipboard writes are off unless the config the window loaded allows them.
    client.config_loaded(
        &serde_json::from_value(serde_json::json!({
            "repos": [], "workspaces_dir": "", "command": "x",
            "terminal": {"allow_clipboard_write": true}
        }))
        .unwrap(),
    );
    let _screen = client.attach("s1", 40, 10, Some(notify));
    peer.send(DaemonMessage::Attached {
        id: 1,
        session: "s1".into(),
        cols: 40,
        rows: 10,
        asleep: false,
    });
    // "hola" in base64; a read request (`?`) is refused, so it raises nothing.
    peer.output("s1", b"\x1b]52;c;?\x07\x1b]52;c;aG9sYQ==\x07");
    let copied = event(&rx, "the copy", |e| match e {
        Event::Copy { session, text } => Some((session, text)),
        _ => None,
    });
    assert_eq!(copied, ("s1".to_string(), "hola".to_string()));
    // The window's own notify still hears it, as before.
    assert_eq!(*heard.lock().unwrap(), vec!["hola".to_string()]);
    client.stop();
}

#[test]
fn after_the_daemon_restarts_the_client_reconnects_and_attaches_again() {
    let scratch = scratch("restart");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let first = welcome(&listener);
    event(&rx, "the first connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    client.attach("s1", 80, 24, None);
    first.expect("the first attach", |f| {
        matches!(f, Frame::Message(ClientMessage::Attach { .. })).then_some(())
    });
    drop(first);
    drop(listener);
    event(&rx, "the disconnection", |e| matches!(e, Event::Disconnected { .. }).then_some(()));
    assert!(!client.connected());

    let listener = listen(&scratch.endpoint);
    let second = welcome(&listener);
    event(&rx, "the reconnection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    let session = second.expect("the attach again", |f| match f {
        Frame::Message(ClientMessage::Attach { session, .. }) => Some(session),
        _ => None,
    });
    assert_eq!(session, "s1");
    second.expect("a fresh list", |f| {
        matches!(f, Frame::Message(ClientMessage::List { .. })).then_some(())
    });
    client.stop();
}

#[test]
fn a_window_receives_the_cli_requests_and_answers_them() {
    let scratch = scratch("ui");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    let request = Request {
        id: "r1".into(),
        caller: None,
        deadline_ms: u64::MAX,
        account: None,
        action: Action::Show { session: "s1".into() },
    };
    peer.send(DaemonMessage::Ui { request: request.clone() });
    let got = event(&rx, "the request", |e| match e {
        Event::Ui(request) => Some(request),
        _ => None,
    });
    assert_eq!(got, request);
    peer.send(DaemonMessage::Shot { target: "/tmp/shot.png".into() });
    let target = event(&rx, "the shot", |e| match e {
        Event::Shot(target) => Some(target),
        _ => None,
    });
    assert_eq!(target, PathBuf::from("/tmp/shot.png"));
    client.answer("r1", true, "shown");
    let answer = peer.expect("the answer", |f| match f {
        Frame::Message(ClientMessage::Answer { request, ok, message }) => {
            Some((request, ok, message))
        }
        _ => None,
    });
    assert_eq!(answer, ("r1".into(), true, "shown".into()));
    client.stop();
}

/// Attaches `session` at 40x10 and answers the attach, returning the screen.
fn attached(
    client: &Client,
    rx: &Receiver<Event>,
    peer: &Peer,
    session: &str,
) -> Arc<hangar_client::Screen> {
    let screen = client.attach(session, 40, 10, None);
    peer.expect("the attach", |f| {
        matches!(f, Frame::Message(ClientMessage::Attach { .. })).then_some(())
    });
    peer.send(DaemonMessage::Attached {
        id: 1,
        session: session.into(),
        cols: 40,
        rows: 10,
        asleep: false,
    });
    event(rx, "the attach", |e| matches!(e, Event::Attached { .. }).then_some(()));
    screen
}

#[test]
fn a_resize_from_the_daemon_resizes_the_screen_without_echoing_it_back() {
    let scratch = scratch("resized");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    let screen = attached(&client, &rx, &peer, "s1");
    peer.send(DaemonMessage::Resized { session: "s1".into(), cols: 100, rows: 30 });
    let size = event(&rx, "the resize", |e| match e {
        Event::Resized { session, cols, rows } if session == "s1" => Some((cols, rows)),
        _ => None,
    });
    assert_eq!(size, (100, 30));
    let grid = screen.session().size();
    assert_eq!((grid.cols, grid.rows), (100, 30));
    // The first resize the daemon hears is the window's own, not the one it announced.
    client.resize("s1", 50, 20);
    let sent = peer.expect("the window's resize", |f| match f {
        Frame::Message(ClientMessage::Resize { cols, rows, .. }) => Some((cols, rows)),
        _ => None,
    });
    assert_eq!(sent, (50, 20));
    client.stop();
}

#[test]
fn a_redraw_resets_the_screen_before_the_fresh_snapshot() {
    let scratch = scratch("redraw");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    let screen = attached(&client, &rx, &peer, "s1");
    peer.output("s1", b"half of what was lost");
    wait_until("the first output", || screen.text().contains("half"));
    peer.send(DaemonMessage::Redraw { session: "s1".into(), cols: 60, rows: 12 });
    peer.output("s1", b"fresh snapshot");
    event(&rx, "the redraw", |e| matches!(e, Event::Redraw { .. }).then_some(()));
    wait_until("the fresh snapshot", || screen.text().contains("fresh snapshot"));
    let text = screen.text();
    assert!(!text.contains("half"), "{text:?}");
    let grid = screen.session().size();
    assert_eq!((grid.cols, grid.rows), (60, 12));
    client.stop();
}

#[test]
fn a_goodbye_ends_the_connection_and_the_client_comes_back() {
    let scratch = scratch("bye");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let first = welcome(&listener);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    first.send(DaemonMessage::Bye { reason: "hangard is stopping".into() });
    let reason = event(&rx, "the disconnection", |e| match e {
        Event::Disconnected { reason } => Some(reason),
        _ => None,
    });
    assert!(reason.contains("hangard is stopping"), "{reason}");
    // Read what the client sent until it hangs up: a pipe's writer waits for its reader.
    first.drain();
    let _second = welcome(&listener);
    event(&rx, "the reconnection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    client.stop();
}

#[test]
fn snooze_quiet_events_and_ping_reach_the_daemon_and_their_answers_reach_the_window() {
    let scratch = scratch("improve");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));

    let asked = client.snooze("a", 99);
    let snoozed = peer.expect("the snooze", |f| match f {
        Frame::Message(ClientMessage::Snooze { id, session, until }) if id == asked => {
            Some((session, until))
        }
        _ => None,
    });
    assert_eq!(snoozed, ("a".to_string(), 99));
    let asked = client.set_quiet(true, None);
    peer.expect("the quiet", |f| match f {
        Frame::Message(ClientMessage::SetQuiet { id, on: true, until: None }) if id == asked => {
            Some(())
        }
        _ => None,
    });

    let logged = |seq: u64| LogEvent {
        seq,
        at_ms: seq * 10,
        session: "a".into(),
        what: What::Finished { estado: None },
        ..LogEvent::default()
    };
    let asked = client.events(5);
    let id = peer.expect("the events request", |f| match f {
        Frame::Message(ClientMessage::Events { id, since: 5 }) if id == asked => Some(id),
        _ => None,
    });
    peer.send(DaemonMessage::Events { id: Some(id), events: vec![logged(1)] });
    let said = event(&rx, "the events answer", |e| match e {
        Event::Done { id: got, ok: true, message } if got == asked => Some(message),
        _ => None,
    });
    assert_eq!(said, "1");
    peer.send(DaemonMessage::Events { id: None, events: vec![logged(1), logged(2)] });
    wait_until("the pushed event in the log", || client.log_after(0).len() == 2);
    assert_eq!(client.log_after(1), vec![logged(2)]);

    let asked = client.ping();
    let id = peer.expect("the ping", |f| match f {
        Frame::Message(ClientMessage::Ping { id }) if id == asked => Some(id),
        _ => None,
    });
    peer.send(DaemonMessage::Pong { id });
    wait_until("the latency", || client.latency().is_some());
    assert!(client.since_pong().is_some_and(|d| d < Duration::from_secs(5)));
    drop(peer);
}

#[test]
fn a_stopped_client_says_goodbye_so_the_daemon_closes_the_connection() {
    let scratch = scratch("stop");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }).then_some(()));
    let (tx, said) = mpsc::channel();
    std::thread::spawn(move || {
        peer.expect("the goodbye", |f| {
            matches!(f, Frame::Message(ClientMessage::Goodbye)).then_some(())
        });
        let _ = tx.send(());
    });
    client.stop();
    said.recv_timeout(WAIT).expect("the stopped client says goodbye");
    assert!(!client.connected(), "a stopped client is not connected");
}

#[test]
fn a_frame_whose_end_never_arrives_is_drawn_when_the_window_expires_it() {
    let scratch = scratch("sync");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    let screen = attached(&client, &rx, &peer, "s1");
    peer.output("s1", b"\x1b[?2026hheld frame");
    wait_until("the held output", || screen.session().sync_deadline().is_some());
    assert!(!screen.text().contains("held frame"), "held until its time is up");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(client.expire_syncs(), None, "nothing left open");
    assert!(screen.text().contains("held frame"), "{:?}", screen.text());
    client.stop();
}

#[test]
fn a_drag_that_resizes_a_screen_many_times_tells_the_daemon_its_last_size_once() {
    let scratch = scratch("drag");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    let screen = attached(&client, &rx, &peer, "s1");
    for step in 0..30 {
        client.resize("s1", 50 + step, 20);
    }
    assert_eq!(screen.session().size().cols, 79, "the local grid follows at once");
    let mut sizes = Vec::new();
    peer.expect("the settled size", |f| match f {
        Frame::Message(ClientMessage::Resize { cols, rows, .. }) => {
            sizes.push((cols, rows));
            Some(())
        }
        _ => None,
    });
    // Any other size the drag produced would be queued before this input.
    screen.session().write(&b"after the drag"[..]);
    peer.expect("the input after the drag", |f| match f {
        Frame::Message(ClientMessage::Resize { cols, rows, .. }) => {
            sizes.push((cols, rows));
            None
        }
        Frame::Input { bytes, .. } if bytes == b"after the drag" => Some(()),
        _ => None,
    });
    assert_eq!(sizes, [(79, 20)]);
    client.stop();
}

#[test]
fn a_size_still_settling_when_its_screen_detaches_never_reaches_the_daemon() {
    let scratch = scratch("detach-size");
    let listener = listen(&scratch.endpoint);
    let (client, rx) = start(&scratch.endpoint);
    let peer = welcome(&listener);
    let _gone = attached(&client, &rx, &peer, "s1");
    let kept = attached(&client, &rx, &peer, "s2");
    client.resize("s1", 60, 20);
    client.detach("s1");
    client.resize("s2", 70, 20);
    let mut sizes = Vec::new();
    peer.expect("the kept screen's size", |f| match f {
        Frame::Message(ClientMessage::Resize { session, cols, .. }) => {
            sizes.push((session.clone(), cols));
            (session == "s2").then_some(())
        }
        _ => None,
    });
    // Anything the same settle sent is queued before this input.
    kept.session().write(&b"after"[..]);
    peer.expect("the input after the sizes", |f| match f {
        Frame::Message(ClientMessage::Resize { session, cols, .. }) => {
            sizes.push((session, cols));
            None
        }
        Frame::Input { bytes, .. } if bytes == b"after" => Some(()),
        _ => None,
    });
    assert_eq!(sizes, [("s2".to_string(), 70)]);
    client.stop();
}
