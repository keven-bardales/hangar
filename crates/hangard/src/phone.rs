//! The phone client's server, run by the daemon when a window is its client: the same HTTP
//! server and page the in-process window serves (`hangar_core::phone`, `docs/phone.md`), fed
//! from the daemon's sessions, screens and transcripts, and whose actions reach the daemon's
//! terminals.
//!
//! The daemon's 500 ms tick publishes a copy of what the phone reads and drains the queue of
//! what it asked for. The server's threads touch a session only through [`Running`], for what
//! cannot wait for the tick.

use crate::daemon::{self, Daemon, cursor_line, screen_text, visible_text};
use crate::live::Live;
use hangar_core::accounts::Pin;
use hangar_core::chats;
use hangar_core::config::{PhoneRecord, PushRecord, ViewRecord};
use hangar_core::phone::{self as server, Act, Shared};
use hangar_core::pr::PrState;
use hangar_core::push;
use hangar_core::status::State;
use hangar_core::tailscale;
use hangar_core::terminal::drawn::{self, Drawn};
use hangar_core::view::{self, Candidate};
use hangar_proto::{PhoneAction, PhoneDevice, PhoneState};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

/// How long what Tailscale said is trusted before it is asked again.
const TAILSCALE_FRESH: Duration = Duration::from_secs(10);

/// How many lines of a terminal a card carries when the screen is the only way to see what
/// a session is doing.
const TAIL_LINES: usize = 24;

/// The running server: what it shares with its thread, and the port it got.
pub struct Phone {
    pub shared: Arc<Shared>,
    pub port: u16,
    /// The standing order of each list in attention mode, by view name ("" is the window's own).
    queues: Mutex<Queues>,
    /// The key that signs the notices for closed apps.
    push_key: String,
}

type Queues = HashMap<String, view::Queue>;

impl Phone {
    /// Starts the server on loopback, on `port` (0 takes any free one, for a test), with the
    /// paired devices and CORS origins of `record`, serving `phone-web/` when there is one.
    /// Refuses an empty token, which is what a failed random source leaves.
    pub fn start(record: &PhoneRecord, port: u16) -> std::io::Result<Phone> {
        if record.token.trim().is_empty() {
            let why = "the phone client needs a token and there is none";
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, why));
        }
        let shared = Shared::new(record.token.clone());
        shared.set_devices(record.devices.clone());
        shared.set_dev_origins(record.dev_origins.clone());
        let public = push::public_key(&record.push_key).unwrap_or_default();
        shared.set_push(public, record.push.clone());
        shared.set_web(server::web_root());
        let port = server::listen(shared.clone(), port)?;
        let push_key = record.push_key.clone();
        Ok(Phone { shared, port, queues: Mutex::default(), push_key })
    }

    /// Closes the listener; a phone asking after this gets no answer. The pairings and
    /// revocations still in the queue are written first, so none is lost with the server.
    pub fn stop(&self, daemon: &Daemon) {
        self.shared.stop(self.port);
        let acts = self.shared.take_acts();
        let (devices, rest): (Vec<Act>, Vec<Act>) = acts.into_iter().partition(|act| {
            matches!(
                act,
                Act::Paired { .. }
                    | Act::Revoked { .. }
                    | Act::Seen { .. }
                    | Act::Lock { .. }
                    | Act::Push { .. }
                    | Act::PushOff { .. }
            )
        });
        for act in devices {
            self.apply_device(daemon, act);
        }
        self.shared.requeue(rest);
    }

    /// Writes one device change into `config.json`, in the order the server made them. A
    /// pairing is written only while the device is still accepted: checked under the daemon's
    /// lock, which a revocation from a client takes after taking the device off the server.
    fn apply_device(&self, daemon: &Daemon, act: Act) {
        let mut inner = daemon.lock();
        let phone = &mut inner.config.phone;
        let devices = &mut phone.devices;
        match act {
            Act::Paired { device } => {
                if !self.shared.has_device(&device.id) || devices.iter().any(|d| d.id == device.id)
                {
                    return;
                }
                devices.push(device);
            }
            Act::Revoked { device } => {
                phone.forget(&device);
            }
            Act::Push { record } => {
                if !record.device.is_empty() && !self.shared.has_device(&record.device) {
                    return;
                }
                server::replace_push(&mut phone.push, record);
            }
            Act::PushOff { endpoint } => phone.push.retain(|p| p.endpoint != endpoint),
            Act::Seen { device, at_ms } => match devices.iter_mut().find(|d| d.id == device) {
                Some(record) => record.last_seen = record.last_seen.max(at_ms),
                None => return,
            },
            Act::Lock { device, lock } => match devices.iter_mut().find(|d| d.id == device) {
                Some(record) => record.lock = lock,
                None => return,
            },
            _ => return,
        }
        inner.persist();
    }

    /// Publishes what the phone reads, from the list the daemon just built.
    pub fn publish(&self, daemon: &Daemon, candidates: &[Candidate]) {
        let shared = &self.shared;
        let watched = shared.watched();
        let reading = watched.as_ref().map(|w| w.session.as_str());
        let mut queues = self.queues.lock().unwrap_or_else(PoisonError::into_inner);
        let found = daemon.phone_view(candidates, reading, &mut queues);
        drop(queues);
        shared.publish(found.sessions);
        shared.publish_views(found.views);
        shared.publish_desktop(found.desktop);
        shared.publish_computer(found.computer);
        shared.publish_worktrees(found.worktrees);
        shared.publish_chats(found.chats);
        if let (Some(watch), Some(live)) = (watched, found.watched) {
            let text = screen_text(&live.term.lock(), watch.rows as i64);
            shared.publish_screen(watch.session, text);
        }
        let notices = daemon
            .lock()
            .inbox
            .items()
            .iter()
            .map(|item| server::Notice {
                session: item.pane.clone(),
                summary: item.summary(),
                project: item.project.clone(),
                state: item.state.slug(),
                at_ms: item.at_ms,
                read: item.read,
            })
            .collect();
        shared.publish_notices(notices);
        shared.published();
        self.ring(daemon, hangar_core::ids::now_ms());
    }

    /// Sends the notices whose wait is over to the phones that asked for them.
    fn ring(&self, daemon: &Daemon, now_ms: u64) {
        let rings = daemon.take_rings(now_ms);
        let phones = self.shared.push_records();
        if rings.is_empty() || phones.is_empty() {
            return;
        }
        let badge = self.badge();
        let mut out = Vec::new();
        for ring in rings {
            let message = ring.message(badge);
            let asked = ring.state == State::NeedsYou;
            out.extend(
                phones.iter().filter(|p| asked || p.all).map(|p| (p.clone(), message.clone())),
            );
        }
        self.send(out);
    }

    /// The sessions with something for him, which is the number on the app's icon.
    fn badge(&self) -> usize {
        let needs = State::NeedsYou.slug();
        self.shared.sessions().iter().filter(|s| s.state == needs || s.unread).count()
    }

    /// Hands notices to the push services on a thread of its own: each one is a request that
    /// may take seconds, and the tick must not wait for it.
    fn send(&self, out: Vec<(PushRecord, push::Message)>) {
        if out.is_empty() {
            return;
        }
        let (shared, key) = (self.shared.clone(), self.push_key.clone());
        crate::files::background("phone notices", move || {
            for (to, message) in out {
                match push::send(&key, &to, &message, hangar_core::ids::now_ms() / 1_000) {
                    push::Sent::Yes => {}
                    push::Sent::Gone => shared.drop_push(&to.endpoint),
                    push::Sent::Failed(why) => {
                        eprintln!("hangard: a notice did not reach the phone: {why}");
                    }
                }
            }
        });
    }

    /// Carries out what the phone asked for since the last tick.
    pub fn deliver(&self, daemon: &Arc<Daemon>) {
        let acts = self.shared.take_acts();
        if acts.is_empty() {
            return;
        }
        let now = hangar_core::ids::now_ms();
        let mut waiting = Vec::new();
        for act in acts {
            match act {
                Act::Say(mut say) => {
                    let live = daemon.lock().entry(&say.session).map(|e| e.live.clone());
                    let Some(live) = live else { continue };
                    let Some(live) = live else {
                        let typed = (!say.text.trim().is_empty()).then(|| (say.text.clone(), true));
                        // With a recorded account the wake types the message itself once
                        // Claude is ready; otherwise it waits here for the agent to start.
                        match daemon.wake(&say.session, typed, Pin::Ask) {
                            Ok(None) | Err(_) => continue,
                            Ok(Some(_)) if say.text.trim().is_empty() => continue,
                            Ok(Some(_)) => {}
                        }
                        say.not_before_ms = now + server::wake_grace_ms();
                        waiting.push(Act::Say(say));
                        continue;
                    };
                    if say.not_before_ms > now {
                        waiting.push(Act::Say(say));
                        continue;
                    }
                    if !say.text.trim().is_empty() {
                        daemon::type_into(&live, say.text, true);
                    }
                }
                Act::Unread { session, unread } => {
                    let _ = daemon.edit(&session, |r| r.unread = unread);
                }
                Act::Pause { session, paused } => {
                    let _ = daemon.edit(&session, |r| r.paused = paused);
                }
                Act::Rename { session, name } => {
                    let name = (!name.trim().is_empty()).then_some(name);
                    let _ = daemon.edit(&session, |r| r.name = name);
                }
                Act::Close { session } => {
                    let _ = daemon.close(&session);
                }
                Act::Keys { session, bytes } => {
                    let live = daemon.lock().entry(&session).and_then(|e| e.live.clone());
                    // Only a running terminal gets keys; a sleeping one has no prompt yet.
                    if let Some(live) = live {
                        live.write(bytes);
                    }
                }
                Act::Open { worktree, prompt } => {
                    let id = hangar_core::ids::new_id();
                    let pin = Some(Pin::Ask);
                    match daemon.open_prompted(id, worktree, None, pin, None, Some(prompt)) {
                        Ok(opened) => daemon.follow(&opened.pane, opened.typed, true),
                        Err(e) => {
                            eprintln!("hangard: the phone asked for a session and it failed: {e}");
                        }
                    }
                }
                Act::Branch { repo, branch, prompt } => {
                    let daemon = daemon.clone();
                    crate::files::background("phone worktree", move || {
                        match daemon.new_worktree(&repo, &branch, None, None, false) {
                            Ok(id) => first_message(&daemon, &id, prompt),
                            Err(e) => {
                                eprintln!(
                                    "hangard: the phone asked for a worktree and it failed: {e}"
                                );
                            }
                        }
                    });
                }
                Act::NewChat { name, prompt } => match daemon.new_chat(&name, None, false) {
                    Ok(id) => first_message(daemon, &id, prompt),
                    Err(e) => {
                        eprintln!("hangard: the phone asked for a free chat and it failed: {e}");
                    }
                },
                Act::OpenChat { path } => {
                    if let Err(e) = daemon.open_chat(path) {
                        eprintln!("hangard: the phone asked for a free chat and it failed: {e}");
                    }
                }
                act @ (Act::Paired { .. }
                | Act::Revoked { .. }
                | Act::Seen { .. }
                | Act::Lock { .. }
                | Act::Push { .. }
                | Act::PushOff { .. }) => self.apply_device(daemon, act),
                Act::PushTest { endpoint } => {
                    let to =
                        self.shared.push_records().into_iter().find(|p| p.endpoint == endpoint);
                    let message = push::Message {
                        title: "Hangar".into(),
                        body: "Los avisos llegan a este teléfono.".into(),
                        path: "/".into(),
                        tag: "hangar-test".into(),
                        badge: self.badge(),
                    };
                    self.send(to.into_iter().map(|to| (to, message.clone())).collect());
                }
                Act::Fork { session, id } => {
                    if let Err(e) = daemon.fork(&session, id) {
                        eprintln!("hangard: the phone asked for a fork and it failed: {e}");
                    }
                }
                Act::Terminal { id, folder } => {
                    let run = Some(hangar_core::pane::SHELL.to_string());
                    let opened = daemon::chosen_pin(&id, None)
                        .and_then(|pin| daemon.open_running(id, folder, None, Some(pin), run));
                    if let Err(e) = opened {
                        eprintln!("hangard: the phone asked for a terminal and it failed: {e}");
                    }
                }
                Act::WithAccount { session, id, account } => {
                    let folder = daemon.lock().entry(&session).map(|e| e.record.cwd.clone());
                    let Some(folder) = folder else { continue };
                    let opened = daemon::chosen_pin(&id, Some(&account))
                        .and_then(|pin| daemon.open(id, folder, None, Some(pin)));
                    if let Err(e) = opened {
                        eprintln!("hangard: the phone asked for an account and it failed: {e}");
                    }
                }
                Act::Computer { id, prompt } => {
                    let home = hangar_core::config::home();
                    let name = Some("Mi computadora".to_string());
                    let pin = Some(Pin::Ask);
                    match daemon.open_prompted(id, home, name, pin, None, Some(prompt)) {
                        Ok(opened) => {
                            daemon.follow(&opened.pane, opened.typed, true);
                            let mut inner = daemon.lock();
                            inner.config.phone.computer = opened.pane;
                            inner.persist();
                        }
                        Err(e) => {
                            eprintln!(
                                "hangard: the phone asked for the computer and it failed: {e}"
                            );
                        }
                    }
                }
                Act::ReadNotices => daemon.lock().inbox.mark_all_read(),
                Act::ClearNotices => daemon.lock().inbox.clear(),
            }
        }
        self.shared.requeue(waiting);
    }
}

/// The daemon's terminals, for the server's threads. It holds the daemon weakly: the daemon
/// holds the server.
struct Running(Weak<Daemon>);

impl Running {
    fn live(&self, session: &str) -> Option<Arc<Live>> {
        let live = self.0.upgrade()?.terminal(session)?;
        (!live.exited.load(Ordering::Acquire)).then_some(live)
    }
}

impl server::Terminals for Running {
    fn text(&self, session: &str) -> Option<String> {
        Some(visible_text(&self.live(session)?.term.lock()))
    }

    fn write(&self, session: &str, bytes: &[u8]) -> bool {
        let live = self.live(session);
        if let Some(live) = &live {
            live.write(bytes.to_vec());
        }
        live.is_some()
    }

    fn drawn(&self, session: &str, rows: usize) -> Option<Drawn> {
        Some(drawn::draw(&self.live(session)?.term.lock(), rows))
    }

    fn stamp(&self, session: &str) -> Option<u64> {
        Some(self.live(session)?.last_output_ms.load(Ordering::Acquire))
    }

    fn fit(&self, session: &str, cols: u16, rows: u16) -> bool {
        self.0.upgrade().is_some_and(|daemon| daemon.fit_for_phone(session, cols, rows))
    }
}

/// Leaves the phone's request for a session just made, whose start answers its own dialogs.
fn first_message(daemon: &Daemon, session: &str, prompt: String) {
    if !prompt.is_empty() {
        daemon.queue(session, prompt, true);
    }
}

/// How long a notice waits before it goes to a closed phone: enough for him to answer or open
/// the session on the computer, which makes it pointless.
const RING_WAIT_MS: u64 = 8_000;

/// The most notices kept waiting while no phone server takes them.
const MAX_RINGS: usize = 50;

/// Something a session did, on its way to a closed phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ring {
    pub session: String,
    pub title: String,
    pub project: String,
    pub state: State,
    /// What it asks for, or how it ended, in the agent's own words.
    pub said: Option<String>,
    pub at_ms: u64,
}

impl Ring {
    fn message(&self, badge: usize) -> push::Message {
        let title = match self.state {
            State::NeedsYou => format!("Te necesita: {}", self.title),
            _ => format!("Terminó: {}", self.title),
        };
        push::Message {
            title,
            body: self.said.clone().unwrap_or_else(|| self.project.clone()),
            path: format!("/session/{}", self.session),
            tag: self.session.clone(),
            badge,
        }
    }
}

/// Adds one, in the place of what the same session said before.
pub fn add_ring(rings: &mut Vec<Ring>, ring: Ring) {
    rings.retain(|held| held.session != ring.session);
    rings.push(ring);
    let extra = rings.len().saturating_sub(MAX_RINGS);
    rings.drain(..extra);
}

/// Takes out the ones that waited long enough, leaving out those whose session moved on
/// (`state` says how each one is now): he answered, or it went back to work.
fn due(rings: &mut Vec<Ring>, now_ms: u64, state: impl Fn(&str) -> Option<State>) -> Vec<Ring> {
    let ready = |ring: &Ring| now_ms.saturating_sub(ring.at_ms) >= RING_WAIT_MS;
    let (done, waiting) = std::mem::take(rings).into_iter().partition(ready);
    *rings = waiting;
    let mut done: Vec<Ring> = done;
    done.retain(|ring| state(&ring.session) == Some(ring.state));
    done
}

/// What the phone reads, built under the daemon's lock.
pub struct Found {
    pub sessions: Vec<server::Session>,
    pub views: Vec<server::View>,
    /// The list as the window's sidebar shows it.
    pub desktop: Vec<view::Group>,
    /// The session of "Mi computadora", while it is open.
    pub computer: Option<String>,
    pub worktrees: Vec<server::Worktree>,
    pub chats: Vec<server::Chat>,
    /// The terminal of the session the phone is reading, when it runs.
    pub watched: Option<Arc<crate::live::Live>>,
}

impl Daemon {
    /// The notices to send to closed phones now.
    fn take_rings(&self, now_ms: u64) -> Vec<Ring> {
        let mut inner = self.lock();
        let mut rings = std::mem::take(&mut inner.rings);
        let found = due(&mut rings, now_ms, |id| inner.entry(id).and_then(|e| e.last_state()));
        inner.rings = rings;
        found
    }

    /// The phone's copy of every session, view, worktree and free chat. `candidates` is the
    /// list [`Daemon::survey`] just built; `watched` the session whose terminal is read.
    pub fn phone_view(
        &self,
        candidates: &[Candidate],
        watched: Option<&str>,
        queues: &mut Queues,
    ) -> Found {
        let now = hangar_core::ids::now_ms();
        // The chats folders and the screens are read outside the state's lock, as `survey`
        // does: a slow disk or a busy terminal must not hold every client's request.
        let (chats_dir, running): (PathBuf, Vec<(String, Arc<Live>, bool)>) = {
            let inner = self.lock();
            let running = candidates
                .iter()
                .filter_map(|candidate| {
                    let entry = inner.entry(&candidate.id)?;
                    // A new session has its id before its first prompt; the transcript is
                    // what says the conversation started.
                    let wanted = entry.transcript.is_none() || candidate.state == State::NeedsYou;
                    Some((candidate.id.clone(), entry.live.clone()?, wanted))
                })
                .collect();
            (inner.config.chats_dir.clone(), running)
        };
        let found_chats = chats::list_all(&chats_dir);
        // The screen is read only for a started session, and the tail only when it is the one
        // way to see what happens: no conversation yet, or a question of its own.
        let screens: HashMap<String, (bool, String)> = running
            .iter()
            .map(|(id, live, wanted)| {
                let term = live.term.lock();
                let account = hangar_core::context::is_account_prompt(&cursor_line(&term));
                let tail = (*wanted || account)
                    .then(|| hangar_core::context::block(&visible_text(&term), TAIL_LINES));
                (id.clone(), (account, tail.unwrap_or_default()))
            })
            .collect();
        let inner = self.lock();
        let templates = inner.config.ticket_links.clone();
        let tree_of = |cwd: &PathBuf| {
            inner
                .repos
                .iter()
                .find_map(|repo| repo.worktrees.iter().find(|t| &t.path == cwd).map(|t| (repo, t)))
        };
        let mut sessions = Vec::new();
        for candidate in candidates {
            let Some(entry) = inner.entry(&candidate.id) else { continue };
            let owner = tree_of(&entry.record.cwd);
            let branch = owner.and_then(|(_, tree)| tree.branch.clone()).unwrap_or_default();
            let pr = inner.prs.get(&entry.record.cwd);
            let remote = owner
                .and_then(|(repo, _)| inner.remotes.get(&repo.path))
                .filter(|url| !url.is_empty());
            let links = hangar_core::links::links(
                &format!("{} {branch}", candidate.title),
                &templates,
                pr.map(|p| (p.number, p.url.as_str())),
                remote.map(String::as_str),
            )
            .into_iter()
            .map(|link| server::Link { label: link.label, url: link.url })
            .collect();
            let (account, tail) = screens.get(&candidate.id).cloned().unwrap_or_default();
            let waiting = view::waiting_for(candidate);
            sessions.push(server::Session {
                id: candidate.id.clone(),
                title: candidate.title.clone(),
                project: candidate.project_name.clone(),
                branch,
                state: candidate.state.slug(),
                unread: candidate.unread,
                asleep: entry.live.is_none(),
                idle_ms: now.saturating_sub(candidate.activity_ms),
                cwd: entry.record.cwd.clone(),
                claude_session: entry.record.claude_session.clone(),
                screen: tail,
                account,
                main: owner.is_some_and(|(_, tree)| tree.is_main),
                waiting: waiting.map(view::Waiting::slug),
                waiting_rank: waiting.map(view::Waiting::rank).unwrap_or(9),
                in_hand: view::in_hand(candidate),
                quiet_ms: (candidate.quiet_ms != u64::MAX).then_some(candidate.quiet_ms),
                pr: pr.and_then(|p| {
                    let state = PrState::from_slug(&p.state)?;
                    Some(server::Pr {
                        number: p.number,
                        state: state.css_class(),
                        label: state.label(),
                        url: p.url.clone(),
                        title: p.title.clone(),
                        checks: p.checks.clone(),
                        review: p.review.clone(),
                    })
                }),
                links,
                about: entry.about_for_phone(&inner.titles.store),
            });
        }
        // The survey leaves pull requests out; a view can filter by them.
        let listed: Vec<Candidate> = candidates
            .iter()
            .map(|candidate| {
                let mut listed = candidate.clone();
                listed.pr = inner
                    .entry(&candidate.id)
                    .and_then(|entry| inner.prs.get(&entry.record.cwd))
                    .and_then(|pr| PrState::from_slug(&pr.state));
                listed
            })
            .collect();
        let pinned = &inner.config.pinned;
        queues.retain(|name, _| {
            name.is_empty() || inner.config.views.iter().any(|v| &v.name == name)
        });
        let mut arranged = |name: &str, record: &ViewRecord| {
            let queue = queues.entry(name.to_string()).or_default();
            view::arranged(&listed, record, pinned, queue, now)
        };
        let desktop = arranged("", &inner.config.filters);
        let views = inner
            .config
            .views
            .iter()
            .map(|record| server::View {
                name: record.name.clone(),
                states: view_states(record),
                unread: record.unread,
                project: record.project.as_ref().and_then(|repo| {
                    inner.repos.iter().find(|r| &r.path == repo).map(|r| r.name.clone())
                }),
                hide_main: record.hide_default_branch,
                hide_detached: record.hide_detached,
                groups: arranged(&record.name, record),
            })
            .collect();
        let open: HashSet<&PathBuf> = inner.sessions.iter().map(|e| &e.record.cwd).collect();
        let worktrees = inner
            .repos
            .iter()
            .flat_map(|repo| {
                repo.worktrees.iter().map(|tree| server::Worktree {
                    repo: repo.name.clone(),
                    repo_path: repo.path.clone(),
                    dir: tree
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    branch: tree.branch.clone().unwrap_or_default(),
                    path: tree.path.clone(),
                    main: tree.is_main,
                    taken: open.contains(&tree.path),
                })
            })
            .collect();
        let chats = found_chats
            .into_iter()
            .map(|path| {
                let name =
                    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                server::Chat { title: chats::title(&name), name, taken: open.contains(&path), path }
            })
            .collect();
        let watched = watched.and_then(|id| inner.entry(id)).and_then(|e| e.live.clone());
        let computer = Some(inner.config.phone.computer.clone())
            .filter(|id| sessions.iter().any(|session: &server::Session| &session.id == id));
        Found { sessions, views, desktop, computer, worktrees, chats, watched }
    }
}

/// The states a saved view keeps, as the window reads them: `state` held one before the view
/// took several, and a record still carrying it reads as a list of one.
fn view_states(record: &ViewRecord) -> Vec<&'static str> {
    let slugs: Vec<&str> = match record.states.is_empty() {
        true => record.state.as_deref().into_iter().collect(),
        false => record.states.iter().map(String::as_str).collect(),
    };
    slugs.into_iter().filter_map(State::from_slug).map(State::slug).collect()
}

impl Daemon {
    /// The phone server while it listens.
    pub fn phone(&self) -> Option<Arc<Phone>> {
        self.phone.lock().ok().and_then(|held| held.clone())
    }

    /// Starts the phone server when it is not running.
    pub fn phone_on(self: &Arc<Self>) -> Result<(), String> {
        let Ok(mut held) = self.phone.lock() else {
            return Err("the phone server's lock is poisoned".into());
        };
        if held.is_some() {
            return Ok(());
        }
        let (record, voice) = {
            let mut inner = self.lock();
            if inner.config.phone.push_key.is_empty()
                && let Some(key) = push::new_key()
            {
                inner.config.phone.push_key = key;
                inner.persist();
            }
            (inner.config.phone.clone(), inner.config.voice.clone())
        };
        match Phone::start(&record, record.port) {
            Ok(phone) => {
                phone.shared.set_voice(voice);
                phone.shared.set_terminals(Arc::new(Running(Arc::downgrade(self))));
                eprintln!("hangard: the phone client listens on 127.0.0.1:{}", phone.port);
                crate::crews::follow(self, &phone.shared);
                *held = Some(Arc::new(phone));
                Ok(())
            }
            Err(e) => {
                Err(format!("the phone client could not listen on 127.0.0.1:{}: {e}", record.port))
            }
        }
    }

    /// Stops the phone server when it runs.
    pub fn phone_off(&self) {
        let running = self.phone.lock().ok().and_then(|mut held| held.take());
        if let Some(phone) = running {
            phone.stop(self);
            eprintln!("hangard: the phone client stopped");
        }
    }

    /// What Tailscale says, asked again when `fresh` or when the last answer is old. Runs
    /// `tailscale`, so call it off the client's thread.
    pub fn tailscale_status(&self, fresh: bool) -> tailscale::Status {
        let kept = self.tailscale.lock().ok().and_then(|held| held.clone());
        if let Some((at, status)) = kept
            && !fresh
            && at.elapsed() < TAILSCALE_FRESH
        {
            return status;
        }
        let port = self.lock().config.phone.port;
        let status = tailscale::status(port);
        if let Ok(mut held) = self.tailscale.lock() {
            *held = Some((Instant::now(), status.clone()));
        }
        status
    }

    /// Carries out one [`PhoneAction`] and answers with the state after it.
    pub fn phone_control(self: &Arc<Self>, action: PhoneAction) -> (PhoneState, Option<String>) {
        let mut fresh = false;
        let error = match action {
            PhoneAction::Status => None,
            PhoneAction::Enable { on } => {
                {
                    let mut inner = self.lock();
                    if inner.config.phone.token.trim().is_empty() {
                        inner.config.phone.token = server::new_token();
                    }
                    inner.config.phone.enabled = on;
                    inner.persist();
                }
                match on {
                    true => self.phone_on().err(),
                    false => {
                        self.phone_off();
                        None
                    }
                }
            }
            PhoneAction::Pair => match self.phone() {
                Some(phone) => match phone.shared.start_pairing(hangar_core::ids::now_ms()) {
                    Some(_) => None,
                    None => Some("el sistema no dio aleatoriedad para un código".into()),
                },
                None => Some("el servidor del teléfono está apagado".into()),
            },
            PhoneAction::Revoke { device } => {
                // Off the server first: a pairing written after this sees it gone.
                let live = self.phone().is_some_and(|phone| phone.shared.revoke(&device));
                let removed = {
                    let mut inner = self.lock();
                    let removed = inner.config.phone.forget(&device);
                    if removed {
                        inner.persist();
                    }
                    removed
                };
                (!removed && !live).then(|| format!("no hay un dispositivo {device}"))
            }
            PhoneAction::Serve => {
                fresh = true;
                let port = self.lock().config.phone.port;
                tailscale::serve(port).err()
            }
        };
        (self.phone_state(fresh), error)
    }

    /// The phone server, its Tailscale and its devices.
    pub fn phone_state(&self, fresh: bool) -> PhoneState {
        let tailscale = self.tailscale_status(fresh);
        let record = self.lock().config.phone.clone();
        let phone = self.phone();
        // While it runs, the server's copy has the `last_seen` it noticed since the last tick.
        let devices = phone.as_ref().map(|p| p.shared.devices()).unwrap_or(record.devices);
        let now = hangar_core::ids::now_ms();
        PhoneState {
            enabled: record.enabled,
            port: record.port,
            listening: phone.as_ref().map(|p| p.port),
            web: server::web_root().is_some(),
            base: hangar_core::pairing::base(&tailscale, record.port),
            tailscale,
            devices: devices
                .into_iter()
                .map(|d| PhoneDevice {
                    id: d.id,
                    name: d.name,
                    created: d.created,
                    last_seen: d.last_seen,
                })
                .collect(),
            pairings: phone.map(|p| p.shared.pairings(now)).unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_does_not_start_without_a_token() {
        let refused =
            Phone::start(&PhoneRecord { token: "  ".into(), ..PhoneRecord::default() }, 0)
                .err()
                .expect("no token, no server");
        assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);
    }

    fn ring(session: &str, state: State, at_ms: u64) -> Ring {
        Ring {
            session: session.into(),
            title: "checkout".into(),
            project: "tienda".into(),
            state,
            said: Some("elegir el color".into()),
            at_ms,
        }
    }

    #[test]
    fn a_notice_waits_and_is_dropped_when_he_already_answered() {
        let mut rings = Vec::new();
        add_ring(&mut rings, ring("a", State::NeedsYou, 1_000));
        add_ring(&mut rings, ring("b", State::NeedsYou, 1_000));
        add_ring(&mut rings, ring("late", State::Done, 6_000));
        let now = |id: &str| Some(if id == "b" { State::Working } else { State::NeedsYou });
        assert!(due(&mut rings, 8_999, now).is_empty(), "too soon");
        let sent = due(&mut rings, 9_000, now);
        assert_eq!(sent.iter().map(|r| r.session.as_str()).collect::<Vec<_>>(), ["a"]);
        assert_eq!(rings.len(), 1, "the late one still waits");
        assert!(due(&mut rings, 9_500, now).is_empty(), "each one goes out once");
    }

    #[test]
    fn a_session_that_asks_twice_rings_with_its_last_words() {
        let mut rings = Vec::new();
        add_ring(&mut rings, ring("a", State::Done, 1));
        add_ring(&mut rings, ring("a", State::NeedsYou, 2));
        assert_eq!(rings.len(), 1);
        let message = rings[0].message(3);
        assert_eq!(message.title, "Te necesita: checkout");
        assert_eq!(message.body, "elegir el color");
        assert_eq!(message.path, "/session/a");
        assert_eq!(message.badge, 3);
    }

    #[test]
    fn a_saved_view_keeps_its_states_and_an_old_one_its_single_state() {
        let new = ViewRecord {
            states: vec!["needs-you".into(), "nonsense".into(), "done".into()],
            ..ViewRecord::default()
        };
        assert_eq!(view_states(&new), vec!["needs-you", "done"]);
        let old = ViewRecord { state: Some("working".into()), ..ViewRecord::default() };
        assert_eq!(view_states(&old), vec!["working"]);
        assert!(view_states(&ViewRecord::default()).is_empty());
    }
}
