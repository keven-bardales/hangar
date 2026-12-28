//! What the sidebar shows, built from the daemon's session list and what the client read from
//! disk: one card per session, filtered, sorted and grouped by `hangar_core::view` exactly as
//! the GTK window does, and the attention row. No drawing here, so the rules are tested on
//! plain data.

use hangar_core::config::ViewRecord;
use hangar_core::status::State;
use hangar_core::view::{self, Candidate, Filters};
pub use hangar_core::view::{PR_FILTERS, Queue, filters_from, narrow, pr_passes, queue_group};
use hangar_proto::SessionInfo;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::local::{self, Extra, Local};

/// One session card. A row whose value is missing is left out: a card never shows an empty
/// row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub id: String,
    pub state: State,
    /// "●", "◉", "○" or "⏸".
    pub glyph: &'static str,
    /// The state's name, the glyph's tooltip.
    pub state_label: &'static str,
    pub title: String,
    pub project: String,
    /// The repository the folder belongs to, for its icon.
    pub repo: Option<PathBuf>,
    pub folder: PathBuf,
    /// "⎇ <branch>", or "⎇ (sin rama)" when there is none.
    pub branch: String,
    /// The bare branch name, for "Copiar".
    pub branch_name: String,
    /// The folder is the repository's main checkout: the card says "principal".
    pub principal: bool,
    /// The bottom-right status line: the waiting reason, else the age.
    pub status: String,
    /// The status line is a waiting reason drawn in the "te necesita" colour.
    pub status_urgent: bool,
    pub asleep: bool,
    pub selected: bool,
    /// The agent's glyph ("✳" Claude Code, "⬢" Codex...) and name, for its tooltip.
    pub agent: (&'static str, &'static str),
    pub unread: bool,
    pub pr: Option<Pr>,
    /// The second footer line: "te necesita: <what>" or "no te necesita".
    pub need: Option<String>,
    /// The first footer line, `📍 Estado: ...`, without its label.
    pub estado: Option<String>,
    /// The opening of the last thing said, for the hover card.
    pub last: Option<String>,
    /// "hace 3 min", from the transcript, for the hover card.
    pub age: Option<String>,
    pub links: Vec<String>,
    /// The ones attached by hand with `hangar link`.
    pub attached: Vec<String>,
    /// What the daemon knows of those links: titles, and the artifacts' files.
    pub link_info: Vec<hangar_proto::LinkInfo>,
    /// Snoozed in the bandeja until this time, in milliseconds since the epoch.
    pub snoozed_until: Option<u64>,
    /// The pull request's CI once it ended: passed or failed. `None` while it runs.
    pub ci: Option<bool>,
    /// The Portless servers of its worktree: name, whether it answers, and its route URL.
    pub servers: Vec<(String, bool, String)>,
    /// 1 to 9 in sidebar order: Alt+N opens it.
    pub number: Option<usize>,
    /// Pinned to the top of the list with "Fijar arriba".
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pr {
    pub number: u64,
    /// "open", "draft", "merged" or "closed".
    pub state: String,
    /// "abierto", "borrador"... as the tooltip says it.
    pub label: String,
    pub url: String,
    /// The names of the checks that failed, from the daemon.
    pub failed: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// "<title> (N)", or `None` when nothing is grouped.
    pub heading: Option<String>,
    pub cards: Vec<Card>,
}

/// The sidebar's content for one session list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sidebar {
    /// Every session, and the cards the filters leave of them.
    pub count: usize,
    pub shown: usize,
    /// The id, title and project of the session that most recently asked, ignoring filters.
    pub attention: Option<(String, String, String)>,
    pub groups: Vec<Group>,
}

/// Free chats have no project; the window groups them under this heading.
const CHATS: &str = "chats";

/// Picks the glyph and name for a session from the command it runs, from the agents Hangar
/// knows (`hangar_core::agent`).
pub fn agent_badge(command: &str) -> (&'static str, &'static str) {
    match hangar_core::agent::Registry::builtin().for_command(command) {
        Some(profile) => (profile.glyph.as_str(), profile.name.as_str()),
        None => ("▸", "agente"),
    }
}

/// How long a finished reply's transcript has to stay still before its footer outweighs the
/// daemon saying the session works.
pub const ENDED_QUIET_MS: u64 = 30_000;

/// A session's state as the card shows it: the daemon's word, corrected by the transcript.
/// A reply that ended with a footer and was followed by nothing is not work under way, and
/// one whose footer names something for him is waiting for him.
pub fn state_of(session: &SessionInfo, local: &Local) -> State {
    let reported = State::from_slug(&session.state).unwrap_or(State::Done);
    let extra = local.sessions.get(&session.id);
    if let Some(marked) = local.marked.get(&session.id).and_then(|m| by_hand(*m, reported, now())) {
        return marked;
    }
    if local.prompted.get(&session.id).is_some_and(|at| prompted(*at, reported, now())) {
        return State::Working;
    }
    let need = extra.and_then(|e| e.need.as_ref());
    let still = extra.and_then(|e| e.quiet_ms).is_some_and(|q| q >= ENDED_QUIET_MS);
    corrected(reported, need, still)
}

fn state_slug_differs(session: &SessionInfo, state: State) -> bool {
    session.state != state.slug()
}

fn now() -> u64 {
    hangar_core::ids::now_ms()
}

/// How long after his mark the daemon's word is not yet read as the session working again:
/// the mark itself takes a moment to reach it.
pub const MARK_SETTLE_MS: u64 = 20_000;

/// The state he set by hand at `at`, until the session works or asks again (`reported`, the
/// daemon's word): he picks a conversation back up by writing in it. A pause stays.
pub fn by_hand((state, at): (State, u64), reported: State, now: u64) -> Option<State> {
    let settling = now.saturating_sub(at) < MARK_SETTLE_MS;
    let resumed = matches!(reported, State::Working | State::NeedsYou);
    (state == State::Paused || settling || !resumed).then_some(state)
}

/// How long a message sent from the chat makes its session read as working without the daemon
/// saying so: Claude Code's hook reports in a few seconds, and one that never does is not left
/// showing work that is not happening.
pub const PROMPTED_MS: u64 = 30_000;

/// Whether a session a chat message went to at `at` still reads as working on the window's
/// word: until the daemon reports it working or asking (`reported`), a pause he set, or
/// [`PROMPTED_MS`].
pub fn prompted(at: u64, reported: State, now: u64) -> bool {
    let answered = matches!(reported, State::Working | State::NeedsYou | State::Paused);
    !answered && now.saturating_sub(at) < PROMPTED_MS
}

/// The marks still standing, for the daemon's list: one whose session works or asks again
/// is spent.
pub fn standing_marks(
    marked: &HashMap<String, (State, u64)>,
    sessions: &[SessionInfo],
    now: u64,
) -> HashMap<String, (State, u64)> {
    marked
        .iter()
        .filter(|(id, mark)| {
            sessions.iter().find(|s| s.id == **id).is_some_and(|s| {
                let reported = State::from_slug(&s.state).unwrap_or(State::Done);
                by_hand(**mark, reported, now).is_some()
            })
        })
        .map(|(id, mark)| (id.clone(), *mark))
        .collect()
}

/// [`state_of`]'s rule on its own: the reported state, the last reply's footer when the agent
/// spoke last, and whether the transcript has been still since.
pub fn corrected(reported: State, need: Option<&hangar_core::chat::Need>, still: bool) -> State {
    use hangar_core::chat::Need;
    match (reported, need) {
        (State::Working, Some(Need::Something(_))) if still => State::NeedsYou,
        (State::Working, Some(Need::Nothing)) if still => State::Done,
        (State::Done, Some(Need::Something(_))) => State::NeedsYou,
        (state, _) => state,
    }
}

/// The most of a session's name or project a card, a tab or a header draws. A name made of
/// a whole pasted prompt was laid out at full length every frame, and thousands of characters
/// took seconds.
pub const NAME_MAX: usize = 200;

/// `text` cut to [`NAME_MAX`] characters, the last one an ellipsis.
fn shortened(text: &str) -> String {
    if text.chars().nth(NAME_MAX).is_none() {
        return text.to_string();
    }
    let kept: String = text.chars().take(NAME_MAX - 1).collect();
    format!("{kept}…")
}

fn title_of(session: &SessionInfo) -> String {
    if session.name.trim().is_empty() { "claude".into() } else { shortened(&session.name) }
}

fn project_name(session: &SessionInfo) -> String {
    match session.project.trim() {
        "" => CHATS.to_string(),
        name => shortened(name),
    }
}

/// The repository a session's project names, from the config's list.
fn repo_of(session: &SessionInfo, local: &Local) -> Option<PathBuf> {
    let name = session.project.trim();
    if name.is_empty() {
        return None;
    }
    let repos = &local.settings.repos;
    repos
        .iter()
        .find(|r| session.folder.starts_with(r))
        .or_else(|| repos.iter().find(|r| hangar_core::git::repo_name(r) == name))
        .cloned()
}

/// The project a free chat counts under for the project filter: the chats folder, so "solo
/// los chats libres" and "todo menos los chats" are one more project in the list.
fn chat_project(session: &SessionInfo, local: &Local) -> Option<PathBuf> {
    let chats = &local.settings.chats_dir;
    let inside = !chats.as_os_str().is_empty() && Path::new(&session.folder).starts_with(chats);
    inside.then(|| chats.clone())
}

fn is_detached(branch: &str) -> bool {
    matches!(branch.trim(), "(detached)" | "HEAD")
}

/// The sessions as `hangar_core::view` reads them. The daemon already decided why each one
/// waits and in which order he should get to them, so the fields `view::waiting_for` reads are
/// set to give back that same answer; the order sessions were opened in is the daemon's list
/// order, which is the config's.
pub fn candidates(sessions: &[SessionInfo], local: &Local) -> Vec<Candidate> {
    sessions
        .iter()
        .enumerate()
        .map(|(at, s)| {
            let extra = local.sessions.get(&s.id).cloned().unwrap_or_default();
            let waiting = s.waiting.as_deref().unwrap_or_default();
            let state = state_of(s, local);
            // A session he marked by hand is one he means to come back to: it stays in "solo lo
            // que te espera" however old its conversation, below what waits for him.
            let quiet = match local.marked.contains_key(&s.id) {
                true => 0,
                false => extra.quiet_ms.unwrap_or(u64::MAX),
            };
            let idle_ms = match (state, waiting) {
                (State::Working, "trabada") => quiet.max(view::STALLED_MS),
                (State::Working, _) => 0,
                _ => extra.quiet_ms.unwrap_or(0),
            };
            let finished = waiting == "terminó, sin contestar";
            Candidate {
                id: s.id.clone(),
                state,
                title: title_of(s),
                project: repo_of(s, local).or_else(|| chat_project(s, local)),
                project_name: project_name(s),
                activity_ms: u64::from(finished),
                started_ms: at as u64,
                // Asked sessions keep the daemon's order: its first is the most recent.
                needs_you_since: s.attention.map(|n| u64::MAX / 2 - n as u64),
                unread: extra.unread || waiting == "sin leer" || local.notified.contains(&s.id),
                is_default_branch: extra.main_checkout,
                is_detached: is_detached(&s.branch),
                pr: local.prs.get(&s.folder).map(|pr| pr.state),
                asleep: s.asleep,
                idle_ms,
                typed_ms: 0,
                quiet_ms: quiet,
            }
        })
        .collect()
}

pub fn card(session: &SessionInfo, local: &Local, selected: Option<&str>) -> Card {
    let state = state_of(session, local);
    let extra: Extra = local.sessions.get(&session.id).cloned().unwrap_or_default();
    let branch_name = session.branch.trim().to_string();
    let branch = match branch_name.as_str() {
        "" => "(sin rama)".to_string(),
        branch => branch.to_string(),
    };
    let age = extra.quiet_ms.map(view::humanize_age);
    let status = match (&session.waiting, session.asleep) {
        // The transcript says it waits for him, whatever reason the daemon gave.
        _ if state == State::NeedsYou => "te necesita".to_string(),
        // Finished by his hand or by its footer: the daemon's reason no longer holds.
        _ if state == State::Done && state_slug_differs(session, state) => {
            age.clone().unwrap_or_default()
        }
        (Some(waiting), _) => waiting.clone(),
        (None, true) => "dormida".to_string(),
        (None, false) => age.clone().unwrap_or_default(),
    };
    let status_urgent = matches!(status.as_str(), "te necesita" | "trabada");
    let pr = local.prs.get(&session.folder).map(|pr| Pr {
        number: pr.number,
        state: local::pr_slug(pr.state).into(),
        label: pr.state.label().into(),
        url: pr.url.clone(),
        failed: Vec::new(),
    });
    // The footer is about a reply that finished; a working session's is stale.
    let stopped = matches!(state, State::Done | State::NeedsYou);
    Card {
        id: session.id.clone(),
        state,
        glyph: state.dot(),
        state_label: state.label(),
        title: title_of(session),
        project: shortened(&session.project),
        repo: repo_of(session, local),
        folder: session.folder.clone(),
        branch,
        branch_name,
        principal: extra.main_checkout,
        status,
        status_urgent,
        asleep: session.asleep,
        selected: selected == Some(session.id.as_str()),
        agent: agent_badge(&local.settings.command),
        unread: extra.unread
            || session.waiting.as_deref() == Some("sin leer")
            || local.notified.contains(&session.id),
        pr,
        need: extra.need.filter(|_| stopped).map(|need| need.label()),
        estado: extra.estado.filter(|_| stopped),
        last: extra.last,
        age,
        links: extra.links,
        attached: extra.attached,
        link_info: Vec::new(),
        snoozed_until: None,
        ci: None,
        servers: Vec::new(),
        number: None,
        pinned: local.settings.pinned.contains(&session.id),
    }
}

/// Lays the daemon's view of a session over its card: its pull request with the CI mark,
/// its servers and its snooze. The daemon looks the pull request up for every client, so its
/// answer wins over the window's own.
pub fn apply_detail(card: &mut Card, detail: &hangar_proto::SessionDetail, now_ms: u64) {
    // An empty answer (no number, no page) is no pull request.
    if let Some(pr) = detail.pr.as_ref().filter(|pr| pr.number > 0 && !pr.url.is_empty()) {
        card.pr = Some(Pr {
            number: pr.number,
            state: pr.state.clone(),
            label: crate::context::state_label(&pr.state).into(),
            url: pr.url.clone(),
            failed: pr.checks.failed.clone(),
        });
        card.ci = crate::context::ci_mark(&pr.checks);
    }
    card.servers =
        detail.servers.iter().map(|s| (s.name.clone(), s.alive, s.url.clone())).collect();
    card.link_info = detail.links.clone();
    // The session's own pull request is named by the title the daemon looked up.
    if let Some(pr) = detail.pr.as_ref().filter(|pr| !pr.url.is_empty() && !pr.title.is_empty()) {
        let canonical = hangar_core::session_links::parse(&pr.url).map(|l| l.canonical);
        let url = canonical.unwrap_or_else(|| pr.url.clone());
        // Keep the state and checks hangard asked gh for; only the title is set here.
        match card.link_info.iter_mut().find(|i| i.url == url) {
            Some(info) => {
                info.title = Some(pr.title.clone());
                info.source = "gh".into();
            }
            None => card.link_info.push(hangar_proto::LinkInfo {
                url,
                title: Some(pr.title.clone()),
                source: "gh".into(),
                ..hangar_proto::LinkInfo::default()
            }),
        }
    }
    // With no pull request on its branch, the one the session opened is its own: an open one
    // first, then the newest.
    if card.pr.is_none() {
        let opened = card
            .link_info
            .iter()
            .filter(|i| i.created)
            .filter_map(|i| Some((i, hangar_core::session_links::parse(&i.url)?)))
            // A published artifact is the session's own too, but not a pull request.
            .filter(|(_, l)| l.kind == hangar_core::session_links::Kind::PullRequest)
            .map(|(i, l)| {
                let number = l.identity.rsplit('#').next().and_then(|n| n.parse().ok());
                (i, number.unwrap_or(0))
            })
            .min_by_key(|(i, number)| {
                let waiting = matches!(i.state.as_deref(), Some("open" | "draft") | None);
                (!waiting, std::cmp::Reverse(*number))
            });
        if let Some((info, number)) = opened {
            let state = info.state.clone().unwrap_or_else(|| "open".into());
            card.pr = Some(Pr {
                number,
                label: crate::context::state_label(&state).into(),
                state,
                url: info.url.clone(),
                failed: Vec::new(),
            });
            card.ci = info.checks.as_ref().and_then(crate::context::ci_mark);
        }
    }
    card.snoozed_until = detail.snoozed_until.filter(|until| *until > now_ms);
}

/// The record a saved view, or the config's current filters, keep for a set of filters.
pub fn record_from(name: &str, filters: &Filters) -> ViewRecord {
    let mut record = ViewRecord {
        name: name.to_string(),
        project: None,
        state: None,
        states: filters.states.iter().map(|s| s.slug().to_string()).collect(),
        unread: filters.unread,
        sort: filters.sort.slug().to_string(),
        group: filters.group.slug().to_string(),
        hide_default_branch: filters.hide_default_branch,
        hide_detached: filters.hide_detached,
        only_waiting: filters.only_waiting,
        pr: String::new(),
        hide_projects: filters.hide_projects.clone(),
        more_projects: Vec::new(),
    };
    record.choose_projects(&filters.projects);
    record
}

/// Keeps the order the list had while the pointer is over it or a hover card is open: cards
/// that left are dropped, new ones go at the end of their group (or a new group), and nothing
/// else moves.
pub fn hold(previous: &[view::Group], fresh: &[view::Group]) -> Vec<view::Group> {
    let alive: HashMap<&str, &Option<String>> =
        fresh.iter().flat_map(|g| g.ids.iter().map(move |id| (id.as_str(), &g.title))).collect();
    let mut kept: Vec<view::Group> = previous
        .iter()
        .map(|g| view::Group {
            title: g.title.clone(),
            ids: g.ids.iter().filter(|id| alive.contains_key(id.as_str())).cloned().collect(),
        })
        .collect();
    for group in fresh {
        for id in &group.ids {
            if kept.iter().any(|g| g.ids.contains(id)) {
                continue;
            }
            match kept.iter_mut().find(|g| g.title == group.title) {
                Some(g) => g.ids.push(id.clone()),
                None => {
                    kept.push(view::Group { title: group.title.clone(), ids: vec![id.clone()] })
                }
            }
        }
    }
    kept.retain(|g| !g.ids.is_empty());
    kept
}

/// A session's [`queue_group`] and how long it has been quiet, from the daemon's list and
/// what the window read of its transcript.
pub fn queue_place(sessions: &[SessionInfo], local: &Local, id: &str) -> (u8, u64) {
    let Some(session) = sessions.iter().find(|s| s.id == id) else { return (3, 0) };
    let extra = local.sessions.get(id);
    let unread = extra.is_some_and(|e| e.unread)
        || session.waiting.as_deref() == Some("sin leer")
        || local.notified.contains(id);
    let quiet = extra.and_then(|e| e.quiet_ms).unwrap_or(0);
    (queue_group(state_of(session, local), unread), quiet)
}

/// How long a new state has to last before the sidebar shows it, unless it asks for him or he
/// paused it: a state that flips back and forth every redraw never moves a card.
pub const STEADY_MS: u64 = 15_000;

/// The states the sidebar shows: a session's state changes on screen once the daemon has
/// reported the new one for [`STEADY_MS`], or at once when it starts asking for him or is
/// paused. Until then the card keeps the state, reason and rank it showed.
#[derive(Debug, Default)]
pub struct Steady {
    /// Per session: what is shown (state, waiting, attention), and a different state the
    /// daemon reports with what came with it and since when.
    held: HashMap<String, (Shown, Option<(Shown, u64)>)>,
}

/// What a card shows of the daemon's word on a session.
type Shown = (String, Option<String>, Option<usize>);

fn shown_of(session: &SessionInfo) -> Shown {
    (session.state.clone(), session.waiting.clone(), session.attention)
}

fn show(session: &mut SessionInfo, shown: &Shown) {
    session.state = shown.0.clone();
    session.waiting = shown.1.clone();
    session.attention = shown.2;
}

impl Steady {
    /// Takes the daemon's list at `now_ms` and rewrites each session to what the sidebar
    /// shows.
    pub fn apply(&mut self, sessions: &mut [SessionInfo], now_ms: u64) {
        self.held.retain(|id, _| sessions.iter().any(|s| s.id == *id));
        for session in sessions.iter_mut() {
            let reported = shown_of(session);
            let at_once = matches!(session.state.as_str(), "needs-you" | "paused");
            let entry = self.held.entry(session.id.clone()).or_insert((reported.clone(), None));
            if entry.0.0 == reported.0 || at_once {
                *entry = (reported, None);
            } else {
                let since = match &entry.1 {
                    Some((pending, since)) if pending.0 == reported.0 => *since,
                    _ => now_ms,
                };
                entry.1 = Some((reported, since));
                if now_ms.saturating_sub(since) >= STEADY_MS {
                    let (pending, _) = entry.1.take().expect("set above");
                    entry.0 = pending;
                }
            }
            show(session, &entry.0);
        }
    }

    /// Shows the states that have lasted long enough by now; whether any changed.
    pub fn ripen(&mut self, sessions: &mut [SessionInfo], now_ms: u64) -> bool {
        let mut changed = false;
        for session in sessions.iter_mut() {
            let Some(entry) = self.held.get_mut(&session.id) else { continue };
            let ripe = entry
                .1
                .as_ref()
                .is_some_and(|(_, since)| now_ms.saturating_sub(*since) >= STEADY_MS);
            if ripe {
                let (pending, _) = entry.1.take().expect("checked above");
                entry.0 = pending;
                show(session, &entry.0);
                changed = true;
            }
        }
        changed
    }
}

/// The groups `view::select` gives, the free chats under "chats" when grouping by project.
pub fn order(sessions: &[SessionInfo], local: &Local, filters: &Filters) -> Vec<view::Group> {
    view::select(&candidates(sessions, local), filters)
}

/// Whether this window tells the user about session `pane`: an extra window (`me`) about the
/// sessions it is the first to show, the first window about every other one.
pub fn notifies_here(
    pane: &str,
    sessions: &[SessionInfo],
    local: &Local,
    windows: &[(String, Filters)],
    me: Option<&str>,
) -> bool {
    let all = candidates(sessions, local);
    let Some(candidate) = all.iter().find(|c| c.id == pane) else { return me.is_none() };
    view::notifying_window(candidate, windows) == me
}

/// The cards for an order, numbered 1 to 9 in sidebar order.
pub fn sidebar(
    sessions: &[SessionInfo],
    local: &Local,
    order: &[view::Group],
    selected: Option<&str>,
) -> Sidebar {
    let by_id: HashMap<&str, &SessionInfo> = sessions.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut groups: Vec<Group> = order
        .iter()
        .map(|g| {
            let cards: Vec<Card> = g
                .ids
                .iter()
                .filter_map(|id| by_id.get(id.as_str()))
                .map(|s| card(s, local, selected))
                .collect();
            let heading = g.title.as_ref().map(|t| format!("{t} ({})", cards.len()));
            Group { heading, cards }
        })
        .filter(|g| !g.cards.is_empty())
        .collect();
    let cards = groups.iter_mut().flat_map(|g| g.cards.iter_mut());
    for (n, card) in cards.take(9).enumerate() {
        card.number = Some(n + 1);
    }
    let candidates = candidates(sessions, local);
    let attention = view::most_recent_needing_you(&candidates).and_then(|c| {
        let session = by_id.get(c.id.as_str())?;
        Some((c.id.clone(), title_of(session), session.project.clone()))
    });
    let shown = groups.iter().map(|g| g.cards.len()).sum();
    Sidebar { count: sessions.len(), shown, attention, groups }
}

impl Sidebar {
    /// The number beside "Sesiones": "2 de 54" while filters hide some, so a short list
    /// never looks like lost sessions.
    pub fn heading_count(&self) -> String {
        match self.shown < self.count {
            true => format!("{} de {}", self.shown, self.count),
            false => self.count.to_string(),
        }
    }
}

/// Every card id in sidebar order.
pub fn ids(sidebar: &Sidebar) -> Vec<String> {
    sidebar.groups.iter().flat_map(|g| g.cards.iter().map(|c| c.id.clone())).collect()
}

/// The projects the options' list shows for what was typed: the chosen ones first, so they
/// stay in sight whatever the search and the scroll, then every other whose name holds the
/// text, in the config's order.
pub fn project_choices(repos: &[PathBuf], needle: &str, chosen: &[PathBuf]) -> Vec<PathBuf> {
    let needle = needle.trim().to_lowercase();
    let matches = |repo: &PathBuf| {
        needle.is_empty() || hangar_core::git::repo_name(repo).to_lowercase().contains(&needle)
    };
    let first = repos.iter().filter(|r| chosen.contains(r));
    first.chain(repos.iter().filter(|r| !chosen.contains(r) && matches(r))).cloned().collect()
}

/// A project a filter can choose: its name, its folder for a tooltip, and the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectChoice {
    pub name: String,
    pub tip: String,
    pub path: PathBuf,
}

/// What a project filter lists for what was typed: the free chats when there is a chats
/// folder, then the repositories as [`project_choices`] orders them. `first` are the
/// repositories that stay in sight whatever was typed.
pub fn project_list(
    repos: &[PathBuf],
    chats: &std::path::Path,
    needle: &str,
    first: &[PathBuf],
) -> Vec<ProjectChoice> {
    let mut list = Vec::new();
    if !chats.as_os_str().is_empty() && "chats libres".contains(&needle.trim().to_lowercase()) {
        list.push(ProjectChoice {
            name: "Chats libres".into(),
            tip: "Las conversaciones sin carpeta".into(),
            path: chats.to_path_buf(),
        });
    }
    list.extend(project_choices(repos, needle, first).into_iter().map(|repo| ProjectChoice {
        name: hangar_core::git::repo_name(&repo),
        tip: repo.display().to_string(),
        path: repo,
    }));
    list
}

/// The letters on a project's icon when it has no logo: the first letters of its first two
/// words ("runway-app" is "RA"), or its first two letters.
pub fn initials(project: &str) -> String {
    let words: Vec<&str> = project.split(['-', '_', ' ', '.']).filter(|w| !w.is_empty()).collect();
    let letters: String = match words.as_slice() {
        [one, two, ..] => one.chars().take(1).chain(two.chars().take(1)).collect(),
        [one] => one.chars().take(2).collect(),
        [] => String::new(),
    };
    letters.to_uppercase()
}

/// What a project's icon says: the user's emoji or letters from the config, else its initials.
pub fn icon_text(card: &Card, local: &Local) -> String {
    let chosen = card
        .repo
        .as_ref()
        .and_then(|repo| local.settings.icons.get(repo))
        .map(|i| i.trim().to_string())
        .filter(|i| !i.is_empty());
    chosen.unwrap_or_else(|| initials(&card.project))
}

/// Which of the six bright ANSI hues (9 to 14) tints a project's letters, the same for the same
/// name on every run.
pub fn tint(project: &str) -> usize {
    let hash = project.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    9 + (hash % 6) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use hangar_core::chat::Need;
    use hangar_core::view::QUEUE_HOLD_MS;

    fn session(id: &str, project: &str, state: &str, attention: Option<usize>) -> SessionInfo {
        SessionInfo {
            id: id.into(),
            name: format!("sesión {id}"),
            project: project.into(),
            folder: PathBuf::from(format!("/w/{project}/{id}")),
            state: state.into(),
            attention,
            ..Default::default()
        }
    }

    fn grouped(group: &str) -> Filters {
        filters_from(&ViewRecord { group: group.into(), ..ViewRecord::default() })
    }

    #[test]
    fn the_sessions_own_pull_request_keeps_the_state_hangard_stored() {
        let s = session("a", "hangar", "done", Some(0));
        let mut card = card(&s, &Local::default(), None);
        let url = "https://github.com/o/r/pull/7".to_string();
        let stored = hangar_proto::LinkInfo {
            url: url.clone(),
            state: Some("merged".into()),
            source: "gh".into(),
            ..hangar_proto::LinkInfo::default()
        };
        let detail = hangar_proto::SessionDetail {
            session: "a".into(),
            links: vec![stored],
            pr: Some(hangar_proto::PrStatus {
                url: url.clone(),
                title: "Fix the monitor".into(),
                state: "merged".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        apply_detail(&mut card, &detail, 0);
        let own: Vec<_> = card.link_info.iter().filter(|i| i.url == url).collect();
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].title.as_deref(), Some("Fix the monitor"));
        assert_eq!(own[0].state.as_deref(), Some("merged"), "the title does not erase the state");
    }

    #[test]
    fn without_a_branch_pull_request_the_card_shows_the_one_the_session_opened() {
        let s = session("a", "hangar", "working", Some(0));
        let mut card = card(&s, &Local::default(), None);
        let info = |n: u64, state: &str, created: bool| hangar_proto::LinkInfo {
            url: format!("https://github.com/acme/models/pull/{n}"),
            state: Some(state.into()),
            created,
            ..hangar_proto::LinkInfo::default()
        };
        let detail = hangar_proto::SessionDetail {
            session: "a".into(),
            links: vec![
                info(9, "merged", true),
                info(1213, "open", true),
                info(2000, "open", false),
            ],
            // An empty answer for the branch, as hangard gives one with no pull request.
            pr: Some(hangar_core::pr::PrStatus::default()),
            ..Default::default()
        };
        apply_detail(&mut card, &detail, 0);
        let pr = card.pr.expect("the opened pull request");
        assert_eq!(
            (pr.number, pr.state.as_str()),
            (1213, "open"),
            "open first; a mention is not its own"
        );
        // A published artifact is the session's own too, but no pull request: no "#0".
        let artifact = hangar_proto::LinkInfo {
            url: "https://claude.ai/artifact/abc".into(),
            created: true,
            ..hangar_proto::LinkInfo::default()
        };
        let mut lone = super::card(&s, &Local::default(), None);
        let only_artifact = hangar_proto::SessionDetail {
            session: "a".into(),
            links: vec![artifact],
            pr: Some(hangar_core::pr::PrStatus::default()),
            ..Default::default()
        };
        apply_detail(&mut lone, &only_artifact, 0);
        assert!(lone.pr.is_none(), "an artifact is not a pull request");
    }

    #[test]
    fn a_card_carries_every_field_the_daemon_and_the_disk_give() {
        let mut s = session("a", "hangar", "needs-you", Some(0));
        s.branch = "alex/session-daemon".into();
        s.waiting = Some("te necesita".into());
        let mut local = Local::default();
        local.settings.command = "claude --continue".into();
        local.settings.repos = vec![PathBuf::from("/w/hangar")];
        local.sessions.insert(
            "a".into(),
            Extra {
                unread: true,
                need: Some(Need::Something("probar".into())),
                estado: Some("tests verdes".into()),
                quiet_ms: Some(33 * 60 * 1000),
                main_checkout: true,
                ..Extra::default()
            },
        );
        local.prs.insert(
            s.folder.clone(),
            hangar_core::pr::Pr {
                number: 86,
                state: hangar_core::pr::PrState::Merged,
                url: "https://x/pull/86".into(),
            },
        );
        let card = card(&s, &local, Some("a"));
        assert_eq!((card.glyph, card.state_label), ("◉", "te necesita"));
        assert_eq!((card.title.as_str(), card.project.as_str()), ("sesión a", "hangar"));
        assert_eq!(card.branch, "alex/session-daemon", "the view draws the branch icon");
        assert_eq!(card.status, "te necesita");
        assert!(card.status_urgent && card.selected && card.unread && card.principal);
        assert_eq!(card.agent, ("✳", "Claude Code"));
        assert_eq!(card.need.as_deref(), Some("te necesita: probar"));
        assert_eq!(card.estado.as_deref(), Some("tests verdes"));
        assert_eq!(card.age.as_deref(), Some("hace 33 min"));
        assert_eq!(card.repo, Some(PathBuf::from("/w/hangar")));
        let pr = card.pr.unwrap();
        assert_eq!((pr.number, pr.state.as_str()), (86, "merged"));
    }

    #[test]
    fn missing_values_get_the_windows_words() {
        let mut s = session("b", "", "paused", None);
        s.name = "  ".into();
        s.asleep = true;
        let card = card(&s, &Local::default(), None);
        assert_eq!(card.title, "claude");
        assert_eq!(card.branch, "(sin rama)");
        assert_eq!(card.status, "dormida");
        assert_eq!(card.agent, ("▸", "agente"));
        assert_eq!((card.glyph, card.status_urgent, card.selected), ("⏸", false, false));
        assert!(card.pr.is_none() && card.need.is_none());
        let none = super::card(&session("c", "x", "nonsense", None), &Local::default(), None);
        assert_eq!(none.state, State::Done);
    }

    #[test]
    fn the_status_line_shows_the_age_when_nothing_waits_and_working_hides_the_footer() {
        let s = session("w", "hangar", "working", None);
        let mut local = Local::default();
        local.sessions.insert(
            "w".into(),
            Extra {
                quiet_ms: Some(10_000),
                need: Some(Need::Nothing),
                estado: Some("viejo".into()),
                ..Extra::default()
            },
        );
        let card = card(&s, &local, None);
        assert_eq!(card.status, "ahora");
        assert_eq!((card.need, card.estado), (None, None));
    }

    #[test]
    fn the_five_sorts_order_like_the_window() {
        let mut sessions = vec![
            session("1", "runway", "done", None),
            session("2", "hangar", "working", None),
            session("3", "hangar", "needs-you", Some(1)),
            session("4", "amber", "needs-you", Some(0)),
            session("5", "", "paused", None),
        ];
        sessions[0].name = "zeta".into();
        sessions[1].name = "alfa".into();
        let local = Local::default();
        let ids = |sort: &str| -> Vec<String> {
            let record = ViewRecord { sort: sort.into(), ..ViewRecord::default() };
            order(&sessions, &local, &filters_from(&record))
                .into_iter()
                .flat_map(|g| g.ids)
                .collect()
        };
        assert_eq!(ids("attention"), ["4", "3", "1", "2", "5"]);
        assert_eq!(ids("state"), ["3", "4", "2", "1", "5"]);
        assert_eq!(ids("project"), ["4", "5", "2", "3", "1"]);
        assert_eq!(ids("title"), ["2", "3", "4", "5", "1"]);
        assert_eq!(ids("started"), ["1", "2", "3", "4", "5"]);
    }

    #[test]
    fn filters_keep_the_states_unread_and_hide_the_main_checkout() {
        let sessions = vec![
            session("1", "runway", "done", None),
            session("2", "hangar", "working", None),
            session("3", "hangar", "needs-you", Some(0)),
        ];
        let mut local = Local::default();
        local.sessions.insert("1".into(), Extra { unread: true, ..Extra::default() });
        local.sessions.insert("2".into(), Extra { main_checkout: true, ..Extra::default() });
        let ids = |record: ViewRecord| -> Vec<String> {
            order(&sessions, &local, &filters_from(&record))
                .into_iter()
                .flat_map(|g| g.ids)
                .collect()
        };
        let states = vec!["needs-you".to_string()];
        assert_eq!(ids(ViewRecord { states: states.clone(), ..ViewRecord::default() }), ["3"]);
        assert_eq!(ids(ViewRecord { states, unread: true, ..ViewRecord::default() }), ["3", "1"]);
        let hidden = ids(ViewRecord { hide_default_branch: true, ..ViewRecord::default() });
        assert_eq!(hidden, ["3", "1"]);
        let old = ViewRecord { state: Some("working".into()), ..ViewRecord::default() };
        assert_eq!(ids(old), ["2"], "a view of an older Hangar keeps its one state");
    }

    #[test]
    fn a_view_record_round_trips_its_filters() {
        let record = ViewRecord {
            name: "pendientes".into(),
            states: vec!["needs-you".into(), "working".into()],
            unread: true,
            sort: "title".into(),
            group: "project".into(),
            hide_detached: true,
            only_waiting: true,
            ..ViewRecord::default()
        };
        let filters = filters_from(&record);
        assert_eq!(record_from("pendientes", &filters), record);
        assert_eq!(record_from("", &Filters::default()).sort, "attention");
    }

    #[test]
    fn grouping_by_project_puts_free_chats_under_chats_and_numbers_the_cards() {
        let sessions = vec![
            session("1", "runway", "done", None),
            session("2", "hangar", "working", None),
            session("3", "", "done", None),
        ];
        let local = Local::default();
        let groups = order(&sessions, &local, &grouped("project"));
        let bar = sidebar(&sessions, &local, &groups, Some("2"));
        let headings: Vec<_> = bar.groups.iter().map(|g| g.heading.clone().unwrap()).collect();
        assert_eq!(headings, ["chats (1)", "hangar (1)", "runway (1)"]);
        assert_eq!(bar.groups[2].cards[0].number, Some(3));
        assert!(bar.groups[1].cards[0].selected);
        let flat = order(&sessions, &local, &grouped("none"));
        assert_eq!(sidebar(&sessions, &local, &flat, None).groups[0].heading, None);
    }

    #[test]
    fn the_attention_row_names_the_most_recent_asker_whatever_the_filters() {
        let sessions = vec![
            session("1", "runway", "needs-you", Some(1)),
            session("2", "hangar", "needs-you", Some(0)),
        ];
        let local = Local::default();
        let record = ViewRecord { states: vec!["done".into()], ..ViewRecord::default() };
        let groups = order(&sessions, &local, &filters_from(&record));
        let bar = sidebar(&sessions, &local, &groups, None);
        assert!(bar.groups.is_empty());
        assert_eq!(bar.attention, Some(("2".into(), "sesión 2".into(), "hangar".into())));
        assert_eq!(sidebar(&sessions[..0], &local, &[], None).attention, None);
    }

    #[test]
    fn the_header_counts_the_cards_the_filters_leave_against_every_session() {
        let sessions = vec![
            session("1", "runway", "done", None),
            session("2", "hangar", "needs-you", Some(0)),
            session("3", "hangar", "done", None),
        ];
        let local = Local::default();
        let record = ViewRecord { states: vec!["needs-you".into()], ..ViewRecord::default() };
        let filtered =
            sidebar(&sessions, &local, &order(&sessions, &local, &filters_from(&record)), None);
        assert_eq!((filtered.shown, filtered.count), (1, 3));
        assert_eq!(filtered.heading_count(), "1 de 3");
        let all = sidebar(&sessions, &local, &order(&sessions, &local, &grouped("none")), None);
        assert_eq!((all.shown, all.heading_count()), (3, "3".to_string()));
    }

    #[test]
    fn a_prompted_session_reads_working_until_the_daemon_answers_or_the_wait_ends() {
        assert!(prompted(1_000, State::Done, 2_000), "the daemon has not heard of it yet");
        assert!(!prompted(1_000, State::Working, 2_000), "the daemon's word takes over");
        assert!(!prompted(1_000, State::NeedsYou, 2_000), "a question outranks it");
        assert!(!prompted(1_000, State::Paused, 2_000), "and so does his pause");
        assert!(!prompted(1_000, State::Done, 1_000 + PROMPTED_MS), "no hook ever reported");
    }

    #[test]
    fn his_mark_stands_until_something_new_is_said() {
        let later = 100_000 + MARK_SETTLE_MS;
        // Marked done while the daemon still says it asks: done, however long it stays so.
        assert_eq!(by_hand((State::Done, 100_000), State::Done, later * 10), Some(State::Done));
        assert_eq!(by_hand((State::Done, 100_000), State::NeedsYou, 105_000), Some(State::Done));
        // He wrote in it and it works again: the mark is spent.
        assert_eq!(by_hand((State::Done, 100_000), State::Working, later), None);
        assert_eq!(by_hand((State::Paused, 100_000), State::Working, later), Some(State::Paused));
    }

    #[test]
    fn a_reply_that_ended_says_what_the_card_is_whatever_the_daemon_says() {
        use hangar_core::chat::Need;
        let asks = Need::Something("contarme qué pasó en la ventana".into());
        assert_eq!(corrected(State::Working, Some(&asks), true), State::NeedsYou);
        assert_eq!(corrected(State::Working, Some(&Need::Nothing), true), State::Done);
        assert_eq!(corrected(State::Working, Some(&asks), false), State::Working, "still writing");
        assert_eq!(corrected(State::Working, None, true), State::Working, "he spoke last");
        assert_eq!(corrected(State::Done, Some(&asks), false), State::NeedsYou);
        assert_eq!(corrected(State::Done, Some(&Need::Nothing), true), State::Done);
        assert_eq!(corrected(State::Paused, Some(&asks), true), State::Paused);
    }

    #[test]
    fn a_state_that_flips_back_and_forth_never_reaches_the_card() {
        let session = |state: &str, waiting: Option<&str>| SessionInfo {
            id: "s".into(),
            state: state.into(),
            waiting: waiting.map(String::from),
            ..SessionInfo::default()
        };
        let mut steady = Steady::default();
        let mut list = vec![session("working", None)];
        steady.apply(&mut list, 0);
        assert_eq!(list[0].state, "working");
        // Done for a second, then working again, over and over: it stays working.
        for at in 1..30 {
            let flip = if at % 2 == 1 {
                ("done", Some("terminó, sin contestar"))
            } else {
                ("working", None)
            };
            let mut list = vec![session(flip.0, flip.1)];
            steady.apply(&mut list, at * 1_000);
            assert_eq!((list[0].state.as_str(), list[0].waiting.as_deref()), ("working", None));
            assert!(!steady.ripen(&mut list, at * 1_000 + 500));
        }
        // Done for good: shown once it lasted.
        let mut list = vec![session("done", Some("terminó, sin contestar"))];
        steady.apply(&mut list, 40_000);
        assert_eq!(list[0].state, "working");
        assert!(steady.ripen(&mut list, 40_000 + STEADY_MS));
        assert_eq!(list[0].state, "done");
        // Asking for him shows at once.
        let mut list = vec![session("needs-you", Some("te necesita"))];
        steady.apply(&mut list, 60_000);
        assert_eq!(list[0].state, "needs-you");
    }

    #[test]
    fn what_waits_for_him_comes_first_and_what_he_read_last() {
        assert_eq!(queue_group(State::NeedsYou, false), 0);
        assert_eq!(queue_group(State::Working, true), 1);
        assert_eq!(queue_group(State::Done, true), 2, "finished, needing nothing, unread");
        assert_eq!(queue_group(State::Done, false), 3, "finished and read");
    }

    #[test]
    fn the_queue_keeps_its_order_and_adds_at_the_bottom_of_each_group() {
        let ids = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut queue = Queue::default();
        let mut places: HashMap<&str, (u8, u64)> =
            HashMap::from([("a", (0, 10)), ("b", (0, 90)), ("c", (1, 5)), ("d", (3, 0))]);
        let all = ids(&["a", "b", "c", "d"]);
        // At first the one quiet longest has waited longest.
        assert_eq!(queue.arrange(&all, |id| places[id], 0), ids(&["b", "a", "c", "d"]));
        // Activity changes nothing.
        places.insert("a", (0, 0));
        places.insert("b", (0, 1));
        assert_eq!(queue.arrange(&all, |id| places[id], 1_000), ids(&["b", "a", "c", "d"]));
        // "d" asks him something: it goes under the two that asked before it.
        places.insert("d", (0, 0));
        assert_eq!(queue.arrange(&all, |id| places[id], 2_000), ids(&["b", "a", "d", "c"]));
        // "b" gets its answer and works: below "c", which was working first.
        places.insert("b", (1, 0));
        assert_eq!(queue.arrange(&all, |id| places[id], 3_000), ids(&["a", "d", "c", "b"]));
        // A new session comes in at the bottom of its group.
        places.insert("e", (1, 0));
        let more = ids(&["a", "b", "c", "d", "e"]);
        assert_eq!(queue.arrange(&more, |id| places[id], 4_000), ids(&["a", "d", "c", "b", "e"]));
        // A state that flickers back soon returns to its old place, not the bottom.
        places.insert("c", (3, 0));
        queue.arrange(&more, |id| places[id], 5_000);
        places.insert("c", (1, 0));
        assert_eq!(queue.arrange(&more, |id| places[id], 6_000), ids(&["a", "d", "c", "b", "e"]));
        // Long after, it is a new arrival.
        places.insert("c", (3, 0));
        queue.arrange(&more, |id| places[id], 7_000);
        places.insert("c", (1, 0));
        let later = 7_000 + QUEUE_HOLD_MS;
        assert_eq!(queue.arrange(&more, |id| places[id], later), ids(&["a", "d", "b", "e", "c"]));
    }

    #[test]
    fn the_list_holds_still_while_the_pointer_is_on_it() {
        let g = |title: Option<&str>, ids: &[&str]| view::Group {
            title: title.map(String::from),
            ids: ids.iter().map(|s| s.to_string()).collect(),
        };
        let previous = vec![g(Some("a"), &["1", "2", "3"]), g(Some("b"), &["4"])];
        let fresh =
            vec![g(Some("a"), &["3", "1", "5"]), g(Some("b"), &["4"]), g(Some("c"), &["6"])];
        assert_eq!(
            hold(&previous, &fresh),
            vec![g(Some("a"), &["1", "3", "5"]), g(Some("b"), &["4"]), g(Some("c"), &["6"])]
        );
        assert_eq!(hold(&[], &fresh), fresh);
    }

    #[test]
    fn project_icons_get_stable_initials_tints_and_the_configs_choice() {
        assert_eq!(initials("runway"), "RU");
        assert_eq!(initials("runway-app"), "RA");
        assert_eq!(initials("ñandú"), "ÑA");
        assert_eq!(initials(""), "");
        assert_eq!(tint("hangar"), tint("hangar"));
        assert!((9..=14).contains(&tint("runway")));
        let mut local = Local::default();
        local.settings.repos = vec![PathBuf::from("/w/hangar")];
        let card = card(&session("1", "hangar", "done", None), &local, None);
        assert_eq!(icon_text(&card, &local), "HA");
        local.settings.icons.insert(PathBuf::from("/w/hangar"), "🛩".into());
        assert_eq!(icon_text(&card, &local), "🛩");
    }

    #[test]
    fn an_unread_notification_marks_the_card_and_passes_the_unread_filter() {
        let sessions = vec![session("1", "runway", "done", None), session("2", "x", "done", None)];
        let mut local = Local::default();
        local.notified.insert("2".into());
        assert!(card(&sessions[1], &local, None).unread);
        assert!(!card(&sessions[0], &local, None).unread);
        let record =
            ViewRecord { states: vec!["working".into()], unread: true, ..ViewRecord::default() };
        let ids: Vec<String> = order(&sessions, &local, &filters_from(&record))
            .into_iter()
            .flat_map(|g| g.ids)
            .collect();
        assert_eq!(ids, ["2"]);
    }

    #[test]
    fn the_chosen_project_stays_first_and_the_search_filters_the_rest() {
        let repos: Vec<PathBuf> = ["/c/hangar", "/c/runway-web", "/c/runway-monorepo"]
            .iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(project_choices(&repos, "", &[]), repos);
        let chosen = [PathBuf::from("/c/runway-monorepo")];
        assert_eq!(
            project_choices(&repos, "", &chosen),
            [repos[2].clone(), repos[0].clone(), repos[1].clone()]
        );
        assert_eq!(
            project_choices(&repos, "HANG", &chosen),
            [repos[2].clone(), repos[0].clone()],
            "the chosen one is kept even when the search would hide it"
        );
        assert_eq!(project_choices(&repos, "web", &[]), [repos[1].clone()]);
        let two = [repos[2].clone(), repos[0].clone()];
        assert_eq!(
            project_choices(&repos, "web", &two),
            [repos[0].clone(), repos[2].clone(), repos[1].clone()],
            "every chosen one stays, in the config's order"
        );
    }

    #[test]
    fn a_project_list_puts_the_free_chats_first_when_they_match() {
        let repos = [PathBuf::from("/c/hangar"), PathBuf::from("/c/runway-web")];
        let chats = std::path::Path::new("/h/chats");
        let names = |needle: &str, chats: &std::path::Path| -> Vec<String> {
            project_list(&repos, chats, needle, &[]).into_iter().map(|c| c.name).collect()
        };
        assert_eq!(names("", chats), ["Chats libres", "hangar", "runway-web"]);
        assert_eq!(names(" Chat ", chats), ["Chats libres"]);
        assert_eq!(names("run", chats), ["runway-web"]);
        assert_eq!(
            names("", std::path::Path::new("")),
            ["hangar", "runway-web"],
            "no chats folder"
        );
        let list = project_list(&repos, chats, "run", &[]);
        assert_eq!((list[0].tip.as_str(), &list[0].path), ("/c/runway-web", &repos[1]));
    }

    #[test]
    fn a_saved_view_keeps_every_chosen_project() {
        let chosen = vec![PathBuf::from("/c/hangar"), PathBuf::from("/c/runway-web")];
        let filters = Filters { projects: chosen.clone(), ..Filters::default() };
        let record = record_from("dos", &filters);
        assert_eq!(record.project, Some(chosen[0].clone()));
        assert_eq!(filters_from(&record).projects, chosen);
        let one = ViewRecord { project: Some(chosen[1].clone()), ..ViewRecord::default() };
        assert_eq!(filters_from(&one).projects, [chosen[1].clone()], "a view of one project");
    }

    #[test]
    fn a_name_thousands_of_characters_long_is_cut_before_it_is_drawn() {
        // A 9,000-character name took 22 seconds to lay out in a debug build, every frame.
        let mut s = session("1", "hangar", "done", None);
        s.name = "abc👍déf ".repeat(1000);
        s.project = "p".repeat(5000);
        let c = card(&s, &Local::default(), None);
        assert_eq!(c.title.chars().count(), NAME_MAX);
        assert!(c.title.starts_with("abc👍déf abc") && c.title.ends_with('…'));
        assert_eq!(c.project.chars().count(), NAME_MAX);
        let short = session("2", "hangar", "done", None);
        assert_eq!(card(&short, &Local::default(), None).title, "sesión 2", "short names stay");
    }

    #[test]
    fn agents_are_named_from_the_command() {
        assert_eq!(agent_badge("codex exec").1, "Codex");
        assert_eq!(agent_badge("CLAUDE").0, "✳");
        assert_eq!(agent_badge("bash"), ("▸", "agente"));
    }
}
