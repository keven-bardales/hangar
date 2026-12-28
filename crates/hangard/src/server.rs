//! The local socket: one thread reading each client and one writing to it.

use crate::daemon::Daemon;
use crate::outbox::{Next, Outbox, QUEUE_BYTES};
use hangar_core::accounts::Pin;
use hangar_proto::{
    ClientMessage, DaemonMessage, Endpoint, Frame, PROTOCOL, read_frame, write_frame,
};
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, Listener, ListenerOptions, Name, Stream,
};
use std::io::{self, Write};
use std::sync::Arc;
use std::time::Duration;

/// Why a new session was refused when the request named more than one place, or none whole.
const NEW_IN_ONE_PLACE: &str =
    "una sesión nueva va en una carpeta, en un repositorio con su rama o en un chat libre";

/// Another agent or an empty terminal opens beside a session, so only in a folder.
const RUN_IN_A_FOLDER: &str =
    "otro agente o una terminal vacía se abren en una carpeta, como la de una sesión";

/// How long a stop waits for its answer and the goodbyes to be written before the process ends.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// How long a new connection has to send its hello before it is closed, so connections that
/// never speak cannot pile up threads. Once a client said hello it is never timed out.
const HELLO_DEADLINE: Duration = Duration::from_secs(5);

fn name(endpoint: &Endpoint) -> io::Result<Name<'_>> {
    match endpoint {
        Endpoint::Socket(path) => path.as_os_str().to_fs_name::<GenericFilePath>(),
        Endpoint::Pipe(pipe) => pipe.as_str().to_ns_name::<GenericNamespaced>(),
    }
}

/// Connects to a daemon, which is how the daemon itself finds out another one is running. A
/// daemon on the pipe's old name still counts, and one run by another user is refused.
pub fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
    endpoint.check()?;
    let stream = match Stream::connect(name(endpoint)?) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            match endpoint.legacy(&hangar_proto::env_user()) {
                Some(old) => Stream::connect(name(&old)?)?,
                None => return Err(e),
            }
        }
        other => other?,
    };
    hangar_proto::check_daemon_owner(stream.peer_creds().ok().and_then(|creds| creds.pid()))?;
    Ok(stream)
}

/// Listens on `endpoint`. Only called while holding the state folder's lock, so a socket file
/// in the way was left by a daemon that died, and replacing it takes nothing from anyone. On
/// Windows the pipe must be new (a pipe another user made first is an error, not shared) and
/// admits only this user and SYSTEM.
pub fn listen(endpoint: &Endpoint) -> io::Result<Listener> {
    endpoint.prepare()?;
    let options = ListenerOptions::new().name(name(endpoint)?).try_overwrite(true);
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        use interprocess::os::windows::security_descriptor::SecurityDescriptor;
        let sddl = widestring::U16CString::from_str(hangar_proto::pipe_security()?)
            .map_err(io::Error::other)?;
        options.security_descriptor(SecurityDescriptor::deserialize(&sddl)?)
    };
    options.create_sync()
}

/// Listens on `endpoint` and, on Windows, also on the pipe's name from before pipes were named
/// by SID, so a window or `hangar` command from an older version still reaches this daemon. The
/// old name gets the same descriptor and first-instance rule; failing to get it is only logged.
pub fn listen_all(endpoint: &Endpoint) -> io::Result<Vec<Listener>> {
    let mut listeners = vec![listen(endpoint)?];
    if let Some(old) = endpoint.legacy(&hangar_proto::env_user()) {
        match listen(&old) {
            Ok(listener) => listeners.push(listener),
            Err(e) => eprintln!("hangard: older clients cannot reach this daemon on {old:?}: {e}"),
        }
    }
    Ok(listeners)
}

/// Serves every client of every listener until the process ends.
pub fn serve_all(daemon: Arc<Daemon>, listeners: Vec<Listener>) -> io::Result<()> {
    let mut listeners = listeners.into_iter();
    let Some(first) = listeners.next() else { return Ok(()) };
    for listener in listeners {
        let daemon = daemon.clone();
        let spawned = std::thread::Builder::new()
            .name("hangard old pipe".into())
            .spawn(move || serve(daemon, listener));
        if let Err(e) = spawned {
            eprintln!("hangard: no thread for the old pipe name: {e}");
        }
    }
    serve(daemon, first)
}

/// Serves every client of `listener` until the process ends.
pub fn serve(daemon: Arc<Daemon>, listener: Listener) -> io::Result<()> {
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(e) => {
                eprintln!("hangard: a client could not connect: {e}");
                continue;
            }
        };
        let daemon = daemon.clone();
        let spawned = std::thread::Builder::new()
            .name("hangard client".into())
            .spawn(move || serve_client(daemon, stream));
        if let Err(e) = spawned {
            eprintln!("hangard: no thread for a client: {e}");
        }
    }
    Ok(())
}

fn serve_client(daemon: Arc<Daemon>, stream: Stream) {
    let stream = Arc::new(stream);
    let mut reader: &Stream = &stream;
    let window = match read_hello(&stream, HELLO_DEADLINE) {
        Ok(Some(Frame::Message(ClientMessage::Hello { protocol, window, .. })))
            if protocol == PROTOCOL =>
        {
            window
        }
        Ok(Some(Frame::Message(ClientMessage::Hello { protocol, .. }))) => {
            let reason = format!("this daemon speaks protocol {PROTOCOL}, not {protocol}");
            return refuse(&stream, reason);
        }
        _ => return refuse(&stream, "the first message must be a hello".into()),
    };
    let outbox = Outbox::new(QUEUE_BYTES);
    // A daemon that accepted a stop still listens for a few seconds while it says goodbye; a
    // client that arrives then is told so instead of being welcomed into a daemon about to go.
    let Some(client) = daemon.add_client(outbox.clone(), window) else {
        let bye = DaemonMessage::Bye { reason: crate::daemon::STOPPING.into() };
        let _ = write_frame(&mut &*stream, &Frame::Message(bye));
        return;
    };
    let welcome =
        DaemonMessage::Welcome { protocol: PROTOCOL, daemon: env!("CARGO_PKG_VERSION").into() };
    if write_frame(&mut &*stream, &Frame::Message(welcome)).is_err() {
        daemon.drop_client(client);
        return;
    }
    let out = stream.clone();
    let writing = daemon.clone();
    let writer = std::thread::Builder::new().name("hangard client out".into()).spawn(move || {
        loop {
            match outbox.next() {
                Next::Frame(bytes) => {
                    if (&*out).write_all(&bytes).and_then(|()| (&*out).flush()).is_err() {
                        // Nothing reaches this client any more: stop holding its output.
                        outbox.shut();
                        return;
                    }
                }
                Next::CaughtUp(sessions) => writing.redraw(client, &sessions),
                Next::Closed => return,
            }
        }
    });
    if let Err(e) = writer {
        eprintln!("hangard: no thread to write to a client: {e}");
        daemon.drop_client(client);
        return;
    }
    daemon.greet(client);
    let (finding, noting) = (daemon.clone(), daemon.clone());
    let typing = crate::typing::Typing::new(
        move |session: &str| finding.terminal(session),
        move |session: &str, bytes: Vec<u8>| noting.typed(client, session, &bytes),
    );
    let mut typing = match typing {
        Ok(typing) => typing,
        Err(e) => {
            eprintln!("hangard: no thread for a client's keys: {e}");
            daemon.drop_client(client);
            return;
        }
    };
    loop {
        match read_frame::<_, ClientMessage>(&mut reader) {
            Ok(Some(Frame::Message(ClientMessage::Goodbye))) => break,
            Ok(Some(Frame::Message(message))) => handle(&daemon, client, message),
            Ok(Some(Frame::Input { session, bytes })) => typing.key(&session, bytes),
            Ok(Some(Frame::Output { .. })) => {}
            Ok(None) => break,
            Err(e) => {
                eprintln!("hangard: dropped a client: {e}");
                break;
            }
        }
    }
    typing.finish();
    daemon.drop_client(client);
}

/// Reads the first frame, giving up after `deadline`; later reads wait as long as they need.
fn read_hello(stream: &Stream, deadline: Duration) -> io::Result<Option<Frame<ClientMessage>>> {
    #[cfg(unix)]
    {
        stream.set_recv_timeout(Some(deadline))?;
        let read = read_frame(&mut &*stream);
        stream.set_recv_timeout(None)?;
        read
    }
    #[cfg(windows)]
    {
        // Named pipes have no read timeout here, so a watchdog cancels the pending read.
        use std::os::windows::io::{AsHandle, AsRawHandle};
        use std::sync::{Condvar, Mutex};
        #[derive(PartialEq)]
        enum Hello {
            Waiting,
            Read,
            Expired,
        }
        let Stream::NamedPipe(pipe) = stream;
        let handle = pipe.as_handle().as_raw_handle() as usize;
        let state = Arc::new((Mutex::new(Hello::Waiting), Condvar::new()));
        let watching = state.clone();
        std::thread::Builder::new().name("hangard hello".into()).spawn(move || {
            let (lock, woken) = &*watching;
            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            let (mut guard, _) = woken
                .wait_timeout_while(guard, deadline, |hello| *hello == Hello::Waiting)
                .unwrap_or_else(|e| e.into_inner());
            if *guard == Hello::Waiting {
                *guard = Hello::Expired;
                // SAFETY: the stream outlives this call: its reader holds it while the state is
                // `Waiting`, and the cancel runs under the lock it takes before moving on.
                unsafe {
                    windows_sys::Win32::System::IO::CancelIoEx(handle as _, std::ptr::null())
                };
            }
        })?;
        let read = read_frame(&mut &*stream);
        let (lock, woken) = &*state;
        let mut hello = lock.lock().unwrap_or_else(|e| e.into_inner());
        if *hello == Hello::Expired {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no hello in time"));
        }
        *hello = Hello::Read;
        woken.notify_one();
        read
    }
}

fn refuse(stream: &Stream, reason: String) {
    let _ = write_frame(&mut &*stream, &Frame::Message(DaemonMessage::Refused { reason }));
}

fn handle(daemon: &Arc<Daemon>, client: u64, message: ClientMessage) {
    let done = |id: u64, result: Result<String, String>| {
        let (ok, message) = match result {
            Ok(message) => (true, message),
            Err(message) => (false, message),
        };
        daemon.send(client, DaemonMessage::Done { id, ok, message });
    };
    match message {
        ClientMessage::Hello { .. } | ClientMessage::Goodbye => {}
        ClientMessage::List { id } => {
            let message = daemon.sessions_message(Some(id));
            daemon.send(client, message);
        }
        ClientMessage::Snooze { id, session, until } => {
            done(id, daemon.snooze(&session, until).map(|_| String::new()))
        }
        ClientMessage::SetQuiet { id, on, until } => {
            daemon.set_quiet(on, until);
            done(id, Ok(String::new()))
        }
        ClientMessage::Events { id, since } => {
            let events = daemon.events_since(since);
            daemon.send(client, DaemonMessage::Events { id: Some(id), events });
        }
        ClientMessage::Ping { id } => daemon.send(client, DaemonMessage::Pong { id }),
        ClientMessage::Runs { id, follow } => {
            if follow {
                daemon.follow_runs(client, true);
            }
            daemon.send(client, daemon.runs_message(id));
        }
        ClientMessage::Code { id, request } => {
            // Git, the disk and language servers can take seconds; the client's other
            // requests go on meanwhile.
            let daemon = daemon.clone();
            crate::files::background("code", move || {
                let sessions = daemon.code_sessions();
                let answer = match request {
                    hangar_proto::CodeRequest::Artifact { session, url } => {
                        crate::titles::artifact_text(&daemon, &session, &url)
                    }
                    request => daemon.code.handle(request, &sessions),
                };
                let message = match answer {
                    Ok(answer) => DaemonMessage::Code { id, answer },
                    Err(message) => DaemonMessage::Done { id, ok: false, message },
                };
                daemon.send(client, message);
            });
        }
        ClientMessage::Attach { id, session, cols, rows } => {
            if let Err(e) = daemon.attach(client, id, &session, cols, rows) {
                done(id, Err(e));
            }
        }
        ClientMessage::Detach { id, session } => {
            daemon.detach(client, &session);
            done(id, Ok(String::new()));
        }
        ClientMessage::Resize { session, cols, rows } => {
            daemon.resize(client, &session, cols, rows)
        }
        ClientMessage::Wake { id, session } => {
            done(id, daemon.wake(&session, None, Pin::Ask).map(|_| String::new()))
        }
        ClientMessage::Lid { id, on } => done(id, daemon.set_lid(on)),
        ClientMessage::Fork { id, session } => {
            done(id, daemon.fork(&session, hangar_core::ids::new_id()))
        }
        ClientMessage::New { id, folder, name, asleep, repo, branch, chat, account, run } => {
            let elsewhere = !folder.as_os_str().is_empty();
            match (repo, branch, chat) {
                (None, None, None) => {
                    let id_new = hangar_core::ids::new_id();
                    let opened =
                        crate::daemon::chosen_pin(&id_new, account.as_deref()).and_then(|pin| {
                            let pin = (!asleep).then_some(pin);
                            daemon.open_running(id_new, folder, name, pin, run)
                        });
                    done(id, opened)
                }
                _ if run.is_some() => done(id, Err(RUN_IN_A_FOLDER.into())),
                (Some(repo), Some(branch), None) if !elsewhere => {
                    // `git worktree add` fetches first; the client's other requests go on.
                    let daemon = daemon.clone();
                    crate::files::background("new worktree", move || {
                        let made =
                            daemon.new_worktree(&repo, &branch, name, account.as_deref(), asleep);
                        let (ok, message) = match made {
                            Ok(message) => (true, message),
                            Err(message) => (false, message),
                        };
                        daemon.send(client, DaemonMessage::Done { id, ok, message });
                    });
                }
                (None, None, Some(chat)) if !elsewhere => {
                    done(id, daemon.new_chat(&chat, account.as_deref(), asleep))
                }
                _ => done(id, Err(NEW_IN_ONE_PLACE.into())),
            }
        }
        ClientMessage::Mark { id, session, state } => {
            done(id, daemon.mark(&session, &state).map(|_| String::new()))
        }
        ClientMessage::RemoveWorktree { id, session, force } => {
            let answering = daemon.clone();
            crate::files::remove_worktree(daemon, &session, force, move |result| {
                let (ok, message) = match result {
                    Ok(message) => (true, message),
                    Err(message) => (false, message),
                };
                answering.send(client, DaemonMessage::Done { id, ok, message });
            });
        }
        ClientMessage::Browsers { id, session } => {
            // Reading every process's command line takes tens of milliseconds on Windows.
            let daemon = daemon.clone();
            crate::files::background("browsers", move || {
                let message = browsers_of(&daemon, &session, id);
                daemon.send(client, message);
            });
        }
        ClientMessage::Phone { id } => {
            daemon.send(client, DaemonMessage::Phone { id, settings: daemon.phone_settings() })
        }
        ClientMessage::PhoneControl { id, action } => {
            // Tailscale is a program that can take seconds to answer.
            let daemon = daemon.clone();
            crate::files::background("phone", move || {
                let (state, error) = daemon.phone_control(action);
                daemon.send(client, DaemonMessage::PhoneState { id, state, error });
            });
        }
        ClientMessage::Close { id, session } => {
            done(id, daemon.close(&session).map(|_| String::new()))
        }
        ClientMessage::Rename { id, session, name } => {
            let name = (!name.trim().is_empty()).then_some(name);
            done(id, daemon.edit(&session, |r| r.name = name).map(|_| String::new()))
        }
        ClientMessage::Pause { id, session, paused } => {
            done(id, daemon.edit(&session, |r| r.paused = paused).map(|_| String::new()))
        }
        ClientMessage::Update { id, session, unread, chatting, links } => {
            let edited = daemon.edit(&session, |r| {
                r.unread = unread.unwrap_or(r.unread);
                r.chatting = chatting.unwrap_or(r.chatting);
                if let Some(links) = links {
                    r.links = links;
                }
            });
            done(id, edited.map(|_| String::new()))
        }
        ClientMessage::SaveConfig { id, base, config } => {
            done(id, daemon.save_config(client, &base, &config).map(|_| String::new()))
        }
        ClientMessage::Showing { session } => daemon.set_showing(client, session),
        // A newer client's request this daemon does not know.
        ClientMessage::Unknown => {}
        ClientMessage::Stop { id, force } => stop(daemon, client, id, force),
        ClientMessage::Answer { request, ok, message } => {
            daemon.answer(client, &request, ok, &message)
        }
    }
}

/// The answer to a [`ClientMessage::Browsers`]: the browsers under the session's program.
pub fn browsers_of(daemon: &Daemon, session: &str, id: u64) -> DaemonMessage {
    let pid = match daemon.session_pid(session) {
        Ok(pid) => pid,
        Err(error) => {
            return DaemonMessage::Browsers { id, browsers: Vec::new(), error: Some(error) };
        }
    };
    let processes = hangar_core::platform::process::system();
    let browsers = hangar_core::browser::under(&processes, pid)
        .into_iter()
        .map(|found| hangar_proto::BrowserInfo {
            pid: found.pid,
            program: found.program,
            port: found.port,
            ws_path: found.ws_path,
            headless: found.headless,
        })
        .collect();
    DaemonMessage::Browsers { id, browsers, error: None }
}

/// Answers a stop request and, when it is accepted, says goodbye to every client and ends the
/// process once they were written to, or after [`STOP_GRACE`].
fn stop(daemon: &Arc<Daemon>, client: u64, id: u64, force: bool) {
    let outboxes = match daemon.stop(force) {
        Ok(outboxes) => outboxes,
        Err(message) => return daemon.send(client, DaemonMessage::Done { id, ok: false, message }),
    };
    daemon.send(client, DaemonMessage::Done { id, ok: true, message: "stopping".into() });
    eprintln!("hangard: stopping on request; config.json is saved");
    for outbox in &outboxes {
        outbox.finish("hangard is stopping");
    }
    let spawned = std::thread::Builder::new().name("hangard stop".into()).spawn(move || {
        let until = std::time::Instant::now() + STOP_GRACE;
        for outbox in outboxes {
            outbox.wait_empty(until.saturating_duration_since(std::time::Instant::now()));
        }
        // The last frame taken may still be on its way into the socket.
        std::thread::sleep(Duration::from_millis(200));
        crate::saves::flush(STOP_GRACE);
        std::process::exit(0);
    });
    if spawned.is_err() {
        std::process::exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Instant;

    /// A state folder of its own for each test, which on Unix also holds the socket; the name
    /// stays short because macOS limits a socket path to 104 bytes.
    fn scratch_state(what: &str) -> PathBuf {
        let micros = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_micros() % 1_000_000_000)
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("hd-{what}-{}-{micros}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pair(what: &str) -> (Stream, Stream) {
        let endpoint = Endpoint::for_state(&scratch_state(what), false, "test");
        let listener = listen(&endpoint).unwrap();
        let accepting = std::thread::spawn(move || listener.accept());
        let client = connect(&endpoint).unwrap();
        (client, accepting.join().unwrap().unwrap())
    }

    #[test]
    fn a_connection_that_never_says_hello_is_dropped_at_the_deadline() {
        let (_client, server) = pair("silent");
        let started = Instant::now();
        let read = read_hello(&server, Duration::from_millis(300));
        assert!(read.is_err(), "{read:?}");
        assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    }

    #[test]
    fn a_client_that_said_hello_may_stay_quiet_for_longer_than_the_deadline() {
        let (client, server) = pair("hello");
        let hello = ClientMessage::Hello { protocol: PROTOCOL, client: "t".into(), window: false };
        write_frame(&mut &client, &Frame::Message(hello.clone())).unwrap();
        let read = read_hello(&server, Duration::from_millis(200)).unwrap();
        assert_eq!(read, Some(Frame::Message(hello)));
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            write_frame(&mut &client, &Frame::Message(ClientMessage::Goodbye)).unwrap();
            client
        });
        let next = read_frame::<_, ClientMessage>(&mut &server).unwrap();
        assert_eq!(next, Some(Frame::Message(ClientMessage::Goodbye)));
        drop(later.join().unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn a_pipe_someone_made_first_is_refused_and_the_owner_connects() {
        let endpoint = Endpoint::for_state(&scratch_state("first"), false, "test");
        let listener = listen(&endpoint).unwrap();
        assert!(listen(&endpoint).is_err(), "a second daemon must not share the pipe");
        let accepting = std::thread::spawn(move || listener.accept().map(drop));
        // Held until the accept returns: a client gone before it makes the accept wait on.
        let _client = connect(&endpoint).unwrap();
        accepting.join().unwrap().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_client_from_before_the_sid_name_reaches_a_new_daemon() {
        let user = hangar_proto::env_user();
        let endpoint = Endpoint::for_state(&scratch_state("old-client"), false, &user);
        let old = endpoint.legacy(&user).expect("the SID names the pipe, not the user");
        let mut listeners = listen_all(&endpoint).unwrap();
        assert_eq!(listeners.len(), 2, "the old name is served too");
        let legacy = listeners.pop().unwrap();
        let accepting = std::thread::spawn(move || legacy.accept().map(drop));
        // An older client knows only the old name and connects to it directly.
        let _client = Stream::connect(name(&old).unwrap()).unwrap();
        accepting.join().unwrap().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_daemon_on_the_old_pipe_name_is_still_reached() {
        let user = hangar_proto::env_user();
        let endpoint = Endpoint::for_state(&scratch_state("legacy"), false, &user);
        let old = endpoint.legacy(&user).expect("the SID names the pipe, not the user");
        let listener = listen(&old).unwrap();
        let accepting = std::thread::spawn(move || listener.accept().map(drop));
        let _client = connect(&endpoint).unwrap();
        accepting.join().unwrap().unwrap();
    }
}
