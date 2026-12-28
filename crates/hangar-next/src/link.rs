//! The connection to `hangard`, through the shared `hangar-client` crate: it says hello,
//! reconnects with a growing delay, attaches again to every session on screen and keeps one
//! terminal grid per attached session. The window reaches it only through [`DaemonLink`], so
//! a test or another transport can stand in for it.

use hangar_client::{Client, LogEvent, Notify, Options, Session};
use hangar_core::config::Config;
use hangar_proto::Endpoint;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

pub use hangar_client::Event;

/// Everything the window asks of the daemon. Sizes travel with the terminal itself: resizing
/// the [`Session`] an attach returned tells the daemon.
pub trait DaemonLink: Send + Sync {
    fn list(&self);
    /// Starts showing `session`; `notify` hears when its grid changed, from another thread.
    fn attach(&self, session: &str, cols: u16, rows: u16, notify: Notify) -> Arc<Session>;
    fn detach(&self, session: &str);
    fn wake(&self, session: &str);
    fn input(&self, session: &str, bytes: &[u8]);
    fn rename(&self, session: &str, name: &str);
    fn pause(&self, session: &str, paused: bool);
    fn close(&self, session: &str);
    /// Marks a session unread by hand, or read.
    fn mark(&self, session: &str, unread: bool);
    /// Tells the daemon which config this window loaded, which its saves are compared with.
    fn config_loaded(&self, config: &Config);
    /// Saves the window's settings (views, filters, icons, projects); the daemon writes them.
    fn save_config(&self, config: &Config);
    /// Opens another session in `folder`, asleep or running, called `name` and on the
    /// `~/.claude-accounts.json` profile `account` when given; the answer to the returned
    /// request names the new session.
    fn new_session(
        &self,
        folder: PathBuf,
        name: Option<String>,
        account: Option<&str>,
        asleep: bool,
    ) -> u64;
    /// A new tab in `folder` running the config's agent, another agent or an empty shell.
    fn new_tab(&self, folder: PathBuf, run: hangar_client::Run) -> u64;
    /// "☕": the daemon keeps the machine running with the lid closed, or lets it go.
    fn set_lid(&self, on: bool) -> u64;
    /// "Bifurcar": a new session resuming this one's conversation as a copy; the answer to the
    /// returned request names it. 0 when the link cannot.
    fn fork_session(&self, _session: &str) -> u64 {
        0
    }
    /// "Nuevo worktree": a worktree of `repo` on `branch` with a session in it, on the
    /// profile `account` when one was chosen.
    fn new_worktree(&self, repo: PathBuf, branch: &str, account: Option<&str>) -> u64;
    /// "Nuevo chat libre": a chat folder called `name` with a session in it, of the
    /// `~/.claude-accounts.json` profile `account` when one was chosen.
    fn new_chat(&self, name: &str, account: Option<&str>) -> u64;
    /// "Marcar como": a session's state by hand, by its slug.
    fn mark_state(&self, session: &str, state: &str) -> u64;
    /// "Borrar el worktree…": closes the worktree's sessions and removes it, refused when git
    /// says work would be lost.
    fn remove_worktree(&self, session: &str) -> u64;
    /// Keeps whether the session was left on its conversation, across restarts.
    fn set_chatting(&self, session: &str, chatting: bool);
    /// Answers a `hangar` CLI request the daemon handed this window.
    fn answer(&self, request: &str, ok: bool, message: &str);
    /// Tells the daemon which session is on screen, so its finishing there is not news.
    fn showing(&self, _session: Option<&str>) {}
    /// Puts a session off until `until_ms` or until its state changes; 0 brings it back.
    /// The daemon keeps it in `config.json`, so it outlives this window and the daemon.
    fn snooze(&self, session: &str, until_ms: u64);
    /// Turns "No molestar" on until `until_ms` (`None`: until turned off), or off.
    fn set_quiet(&self, on: bool, until_ms: Option<u64>);
    /// Asks for the daemon's logged events after `since_ms`; they land in the log.
    fn events(&self, since_ms: u64);
    /// The logged events heard of with a `seq` above `seq`, oldest first.
    fn log_after(&self, seq: u64) -> Vec<LogEvent>;
    /// The round trip of the last answered ping.
    fn latency(&self) -> Option<Duration>;
    /// How long since the daemon last answered, `None` while not connected.
    fn since_pong(&self) -> Option<Duration>;
    /// Stops reconnecting; the programs keep running in the daemon.
    fn stop(&self);
    /// One request about a worktree's files or code; the channel gets exactly one reply.
    fn code(&self, request: hangar_proto::code::CodeRequest) -> Receiver<hangar_client::CodeReply>;
    /// Changes or reads the phone server; at most one reply, none from an older daemon.
    fn phone_control(
        &self,
        _action: hangar_proto::PhoneAction,
    ) -> Receiver<hangar_client::PhoneReply> {
        channel().1
    }
    /// The browsers the session's tools started; at most one reply, none from an older daemon.
    fn browsers(&self, _session: &str) -> Receiver<hangar_client::BrowsersReply> {
        channel().1
    }
    /// Asks for the heavy commands agents run and every change after, as `Event::Runs`.
    fn follow_runs(&self) {}
}

impl DaemonLink for Client {
    fn list(&self) {
        Client::list(self);
    }

    fn attach(&self, session: &str, cols: u16, rows: u16, notify: Notify) -> Arc<Session> {
        Client::attach(self, session, cols, rows, Some(notify)).session().clone()
    }

    fn detach(&self, session: &str) {
        Client::detach(self, session);
    }

    fn wake(&self, session: &str) {
        Client::wake(self, session);
    }

    fn input(&self, session: &str, bytes: &[u8]) {
        Client::input(self, session, bytes);
    }

    fn rename(&self, session: &str, name: &str) {
        Client::rename(self, session, name);
    }

    fn pause(&self, session: &str, paused: bool) {
        Client::pause(self, session, paused);
    }

    fn close(&self, session: &str) {
        Client::close(self, session);
    }

    fn mark(&self, session: &str, unread: bool) {
        Client::update(self, session, Some(unread), None, None);
    }

    fn config_loaded(&self, config: &Config) {
        Client::config_loaded(self, config);
    }

    fn save_config(&self, config: &Config) {
        Client::save_config(self, config);
    }

    fn new_session(
        &self,
        folder: PathBuf,
        name: Option<String>,
        account: Option<&str>,
        asleep: bool,
    ) -> u64 {
        Client::new_session(self, folder, name, account, asleep)
    }

    fn new_worktree(&self, repo: PathBuf, branch: &str, account: Option<&str>) -> u64 {
        Client::new_worktree(self, repo, branch, None, account, false)
    }

    fn new_tab(&self, folder: PathBuf, run: hangar_client::Run) -> u64 {
        Client::new_session_with(self, folder, None, false, run)
    }

    fn set_lid(&self, on: bool) -> u64 {
        Client::set_lid(self, on)
    }

    fn fork_session(&self, session: &str) -> u64 {
        Client::fork(self, session)
    }

    fn new_chat(&self, name: &str, account: Option<&str>) -> u64 {
        Client::new_chat(self, name, account, false)
    }

    fn mark_state(&self, session: &str, state: &str) -> u64 {
        Client::mark(self, session, state)
    }

    fn remove_worktree(&self, session: &str) -> u64 {
        Client::remove_worktree(self, session, false)
    }

    fn set_chatting(&self, session: &str, chatting: bool) {
        Client::update(self, session, None, Some(chatting), None);
    }

    fn answer(&self, request: &str, ok: bool, message: &str) {
        Client::answer(self, request, ok, message);
    }

    fn showing(&self, session: Option<&str>) {
        Client::showing(self, session);
    }

    fn snooze(&self, session: &str, until_ms: u64) {
        Client::snooze(self, session, until_ms);
    }

    fn set_quiet(&self, on: bool, until_ms: Option<u64>) {
        Client::set_quiet(self, on, until_ms);
    }

    fn events(&self, since_ms: u64) {
        Client::events(self, since_ms);
    }

    fn follow_runs(&self) {
        Client::runs(self, true);
    }

    fn log_after(&self, seq: u64) -> Vec<LogEvent> {
        Client::log_after(self, seq)
    }

    fn latency(&self) -> Option<Duration> {
        Client::latency(self)
    }

    fn since_pong(&self) -> Option<Duration> {
        Client::since_pong(self)
    }

    fn stop(&self) {
        Client::stop(self);
    }

    fn code(&self, request: hangar_proto::code::CodeRequest) -> Receiver<hangar_client::CodeReply> {
        Client::code(self, request)
    }

    fn browsers(&self, session: &str) -> Receiver<hangar_client::BrowsersReply> {
        Client::browsers(self, session)
    }

    fn phone_control(
        &self,
        action: hangar_proto::PhoneAction,
    ) -> Receiver<hangar_client::PhoneReply> {
        Client::phone_control(self, action)
    }
}

/// The daemon's endpoint for the real state folder, or for `profile` when one is given, the
/// same way `hangard` computes it.
pub fn endpoint(profile: Option<&Path>) -> Endpoint {
    let state: PathBuf = hangar_core::config::roots(profile).state;
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    Endpoint::for_state(&state, profile.is_none(), &user)
}

/// Where the client looks for the daemon, said so a window started on the wrong profile shows
/// it: the socket's path or the pipe's name.
pub fn describe(endpoint: &Endpoint) -> String {
    match endpoint {
        Endpoint::Socket(path) => path.display().to_string(),
        Endpoint::Pipe(pipe) => pipe.clone(),
    }
}

/// A wake-up from the client's threads: something arrived on the event channel, or a grid
/// changed. Many wake-ups between two batches cost one batch.
pub type Wake = Sender<()>;

/// A started client: the client, its events, a wake-up sender and the wake-ups to wait on.
pub type Started = (Arc<Client>, Receiver<Event>, Wake, Receiver<()>);

/// Starts the shared client as a window, so `hangar show`, `hangar filter` and `hangar shot`
/// reach this client. Returns the client, its events and the wake-ups to wait on.
pub fn start(endpoint: Endpoint) -> std::io::Result<Started> {
    let (wake, woken) = channel::<()>();
    let tell = wake.clone();
    let options = Options { client: "hangar-next".into(), window: true };
    let (client, events) = Client::start(endpoint, options, move || {
        let _ = tell.send(());
    })?;
    Ok((Arc::new(client), events, wake, woken))
}

/// What one wait produced: the events that arrived, or the end of the client.
#[derive(Debug, PartialEq, Eq)]
pub enum Batch {
    /// Events since the last batch; empty when only grids changed.
    Events(Vec<Event>),
    /// Nothing happened for `idle`; the caller checks whether anyone still listens.
    Idle,
    /// Every sender is gone.
    Ended,
}

/// The shortest time between two batches: streaming output then costs at most one update, one
/// view and one redraw per frame of a 120 Hz screen, however fast it arrives.
pub const FRAME: Duration = Duration::from_millis(8);

/// [`next_batch`], but never sooner than [`FRAME`] after the previous batch was handed over;
/// what arrives meanwhile waits in the channels and travels in the next one. `pause` waits
/// out that time, and may end it early for output that answers a key.
pub fn next_paced(
    events: &Receiver<Event>,
    woken: &Receiver<()>,
    idle: Duration,
    last: &mut Option<std::time::Instant>,
    pause: impl Fn(Duration),
) -> Batch {
    if let Some(at) = *last {
        pause(FRAME.saturating_sub(at.elapsed()));
    }
    let batch = next_batch(events, woken, idle);
    if matches!(batch, Batch::Events(_)) {
        *last = Some(std::time::Instant::now());
    }
    batch
}

/// Waits for the next wake-up, swallows the ones queued behind it and takes every event.
pub fn next_batch(events: &Receiver<Event>, woken: &Receiver<()>, idle: Duration) -> Batch {
    match woken.recv_timeout(idle) {
        Ok(()) => {
            while woken.try_recv().is_ok() {}
            Batch::Events(events.try_iter().collect())
        }
        Err(RecvTimeoutError::Timeout) => Batch::Idle,
        Err(RecvTimeoutError::Disconnected) => Batch::Ended,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_wake_ups_cost_one_batch_with_every_event() {
        let (events_in, events) = channel();
        let (wake, woken) = channel();
        events_in.send(Event::Bell { session: "a".into() }).unwrap();
        events_in.send(Event::Exited { session: "a".into() }).unwrap();
        for _ in 0..50 {
            wake.send(()).unwrap();
        }
        let idle = Duration::from_millis(10);
        assert_eq!(
            next_batch(&events, &woken, idle),
            Batch::Events(vec![
                Event::Bell { session: "a".into() },
                Event::Exited { session: "a".into() }
            ])
        );
        assert_eq!(next_batch(&events, &woken, idle), Batch::Idle);
        wake.send(()).unwrap();
        assert_eq!(next_batch(&events, &woken, idle), Batch::Events(Vec::new()));
        drop(wake);
        assert_eq!(next_batch(&events, &woken, idle), Batch::Ended);
    }

    #[test]
    fn output_as_fast_as_it_comes_is_handed_over_at_most_once_a_frame() {
        let (_events_in, events) = channel::<Event>();
        let (wake, woken) = channel();
        let spam = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            while started.elapsed() < Duration::from_millis(200) {
                if wake.send(()).is_err() {
                    return;
                }
            }
        });
        let (mut last, mut batches) = (None, 0);
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_millis(200) {
            if let Batch::Events(_) =
                next_paced(&events, &woken, FRAME, &mut last, std::thread::sleep)
            {
                batches += 1;
            }
        }
        spam.join().unwrap();
        // 200 ms at one batch per 8 ms is 25; without the pacing it is thousands.
        assert!(batches <= 27, "{batches} batches in 200 ms");
        // A loaded machine can starve this thread, so the floor only proves batches flow.
        assert!(batches >= 1, "output still arrives: {batches}");
    }

    /// The window's side of a snooze, against a fake daemon that keeps it the way `hangard`
    /// does and lists it back: the bandeja leaves the session out until its time.
    #[test]
    fn a_snooze_goes_to_the_daemon_and_comes_back_in_the_session_list() {
        use hangar_proto::{ClientMessage, DaemonMessage, Frame, SessionDetail, read_frame};
        use interprocess::local_socket::prelude::*;
        use interprocess::local_socket::{GenericFilePath, GenericNamespaced, ListenerOptions};

        let dir = std::env::temp_dir().join(format!("hangar-next-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let endpoint = Endpoint::for_state(&dir, false, "test");
        endpoint.prepare().unwrap();
        let name = match &endpoint {
            Endpoint::Socket(path) => path.as_os_str().to_fs_name::<GenericFilePath>().unwrap(),
            Endpoint::Pipe(pipe) => pipe.as_str().to_ns_name::<GenericNamespaced>().unwrap(),
        };
        let listener = ListenerOptions::new().name(name).try_overwrite(true).create_sync().unwrap();
        let session = hangar_proto::SessionInfo {
            id: "a".into(),
            state: "needs-you".into(),
            attention: Some(0),
            ..Default::default()
        };
        let listed = session.clone();
        let daemon = std::thread::spawn(move || {
            let stream = listener.accept().unwrap();
            let send = |message: DaemonMessage| {
                hangar_proto::write_frame(&mut &stream, &Frame::Message(message)).unwrap();
            };
            let list = |id: Option<u64>, snoozed_until: Option<u64>| DaemonMessage::Sessions {
                id,
                snapshot: hangar_proto::Snapshot {
                    sessions: vec![listed.clone()],
                    ..Default::default()
                },
                records: Vec::new(),
                details: vec![SessionDetail {
                    session: "a".into(),
                    snoozed_until,
                    ..Default::default()
                }],
                quiet: None,
            };
            let mut reader = &stream;
            while let Ok(Some(frame)) = read_frame::<_, ClientMessage>(&mut reader) {
                match frame {
                    Frame::Message(ClientMessage::Hello { .. }) => send(DaemonMessage::Welcome {
                        protocol: hangar_proto::PROTOCOL,
                        daemon: "fake".into(),
                    }),
                    Frame::Message(ClientMessage::List { id }) => send(list(Some(id), None)),
                    Frame::Message(ClientMessage::Snooze { id, session, until }) => {
                        assert_eq!(session, "a");
                        send(DaemonMessage::Done { id, ok: true, message: String::new() });
                        send(list(None, Some(until)));
                        return until;
                    }
                    _ => {}
                }
            }
            panic!("the window closed without snoozing");
        });

        let (client, events, _wake, woken) = start(endpoint).unwrap();
        let link: &dyn DaemonLink = client.as_ref();
        let mut details = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let until = hangar_core::ids::now_ms() + 30 * 60 * 1000;
        let mut snoozed = false;
        while details.iter().all(|d: &SessionDetail| d.snoozed_until.is_none()) {
            assert!(std::time::Instant::now() < deadline, "the snooze never came back");
            if let Batch::Events(batch) = next_batch(&events, &woken, Duration::from_millis(200)) {
                for event in batch {
                    match event {
                        Event::Connected { .. } => link.list(),
                        Event::Sessions { details: got, .. } => {
                            details = got;
                            if !snoozed {
                                snoozed = true;
                                link.snooze("a", until);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        assert_eq!(daemon.join().unwrap(), until);
        let by_id = details.into_iter().map(|d| (d.session.clone(), d)).collect();
        let now = hangar_core::ids::now_ms();
        let sessions = [session];
        let put_off = crate::inbox::snoozes(&by_id, &sessions, now);
        let candidates = crate::cards::candidates(&sessions, &crate::local::Local::default());
        assert!(crate::inbox::queue(&candidates, &put_off, now).is_empty());
        link.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_profile_gets_its_own_endpoint() {
        let real = endpoint(None);
        let profile = endpoint(Some(Path::new("/tmp/hangar-profile")));
        assert_ne!(real, profile);
        assert_ne!(describe(&real), describe(&profile));
        assert!(!describe(&real).is_empty());
    }
}
