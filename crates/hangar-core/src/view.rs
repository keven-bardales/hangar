use crate::config::ViewRecord;
use crate::pr::PrState;
use crate::status::State;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

/// How the session list is ordered. `Attention` is the default: whatever asks for the user comes
/// first and nothing else moves, because a card that walks around while he reads it costs more
/// than the order it was trying to show.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sort {
    #[default]
    Attention,
    ByState,
    Project,
    Title,
    Started,
}

impl Sort {
    pub const ALL: [Sort; 5] =
        [Sort::Attention, Sort::ByState, Sort::Project, Sort::Title, Sort::Started];

    /// The name shown in the interface, which is in Spanish.
    pub fn label(self) -> &'static str {
        match self {
            Sort::Attention => "atención",
            Sort::ByState => "estado",
            Sort::Project => "proyecto",
            Sort::Title => "título",
            Sort::Started => "orden de apertura",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Sort::Attention => "attention",
            Sort::ByState => "state",
            Sort::Project => "project",
            Sort::Title => "title",
            Sort::Started => "started",
        }
    }

    /// `activity` was the old default, which ordered by the agent's last redraw. A saved view or
    /// config still holding it reads as `Attention` instead of falling back to the default.
    pub fn from_slug(text: &str) -> Option<Sort> {
        let text = text.trim();
        if text == "activity" {
            return Some(Sort::Attention);
        }
        Sort::ALL.into_iter().find(|sort| sort.slug() == text)
    }
}

/// What the list is split into. `None` is one flat list.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Grouping {
    #[default]
    None,
    ByState,
    ByPr,
    ByProject,
}

impl Grouping {
    pub const ALL: [Grouping; 4] =
        [Grouping::None, Grouping::ByState, Grouping::ByPr, Grouping::ByProject];

    /// The name shown in the interface, which is in Spanish.
    pub fn label(self) -> &'static str {
        match self {
            Grouping::None => "Ninguno",
            Grouping::ByState => "Estado",
            Grouping::ByPr => "PR",
            Grouping::ByProject => "Proyecto",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Grouping::None => "none",
            Grouping::ByState => "state",
            Grouping::ByPr => "pr",
            Grouping::ByProject => "project",
        }
    }

    pub fn from_slug(text: &str) -> Option<Grouping> {
        Grouping::ALL.into_iter().find(|g| g.slug() == text.trim())
    }
}

/// How urgently a state wants the user: the order groups and the `ByState` sort both use.
fn urgency(state: State) -> u8 {
    match state {
        State::NeedsYou => 0,
        State::Working => 1,
        State::Done => 2,
        State::Paused => 3,
    }
}

fn pr_rank(pr: Option<PrState>) -> u8 {
    match pr {
        Some(PrState::Open) => 0,
        Some(PrState::Draft) => 1,
        Some(PrState::Merged) => 2,
        Some(PrState::Closed) => 3,
        None => 4,
    }
}

fn pr_group_title(pr: Option<PrState>) -> String {
    match pr {
        Some(state) => format!("PR {}", state.label()),
        None => "Sin PR".to_string(),
    }
}

/// What the sidebar is currently showing: `None` in a filter means "everything".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    /// The projects the list shows; empty means every project.
    pub projects: Vec<PathBuf>,
    /// Projects left out of the list, whatever else is chosen: "everything but these".
    pub hide_projects: Vec<PathBuf>,
    /// The states the sidebar is showing. Empty means every state, which is what it opens with.
    pub states: Vec<State>,
    /// Also show whatever has something unread, whichever state it is in. It belongs to the same
    /// group of alternatives as `states`: a view of *te necesita* and *trabajando* needs the
    /// session that finished while the user was looking elsewhere, and does not need the ten he
    /// already read.
    pub unread: bool,
    pub sort: Sort,
    pub group: Grouping,
    /// Hide sessions sitting on the repo's main worktree, which is usually not where work happens.
    pub hide_default_branch: bool,
    /// Hide sessions whose worktree has no branch checked out.
    pub hide_detached: bool,
    /// Attention mode: show only the sessions waiting for the user, in the order he should get to
    /// them. It replaces the state toggles rather than stacking on them, because "should I be
    /// in this conversation" is not a state: a session that finished and is still waiting for
    /// an answer is `Done`, and a restored one nobody has opened is `Done` too.
    pub only_waiting: bool,
}

/// One session reduced to what filtering, grouping and ordering need, so all three can be tested
/// without a terminal or a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub state: State,
    pub title: String,
    pub project: Option<PathBuf>,
    pub project_name: String,
    pub activity_ms: u64,
    pub started_ms: u64,
    /// When the session entered `NeedsYou`, or `None` while it is in any other state.
    pub needs_you_since: Option<u64>,
    /// Whether the notification list still holds something from this session that the user has not
    /// read. Opening the session is what reads it.
    pub unread: bool,
    pub is_default_branch: bool,
    pub is_detached: bool,
    pub pr: Option<PrState>,
    /// A session restored from the config that nobody has opened, so it holds no agent. It
    /// reads as `Done` because nothing is happening in it, which is not the same as finished.
    pub asleep: bool,
    /// How long ago anything moved in it. The absolute stamp is `activity_ms`; this is the
    /// difference, taken where the clock is, so everything here stays a pure function.
    pub idle_ms: u64,
    /// When the user last typed into it. Compared with `activity_ms` it answers the only question
    /// the states cannot: whether the agent spoke last, and so whether the ball is in his court.
    pub typed_ms: u64,
    /// How long ago anything was said in it, from the transcript's modification time, or
    /// `u64::MAX` when there is no conversation yet. Unlike `idle_ms` this survives a restart,
    /// which is what makes "lo que estoy trabajando ahora" answerable at all.
    pub quiet_ms: u64,
}

/// A run of sessions under one heading. `title` is `None` when nothing is grouped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: Option<String>,
    pub ids: Vec<String>,
}

fn keep(candidate: &Candidate, filters: &Filters) -> bool {
    if !filters.projects.is_empty()
        && !candidate.project.as_ref().is_some_and(|p| filters.projects.contains(p))
    {
        return false;
    }
    if candidate.project.as_ref().is_some_and(|p| filters.hide_projects.contains(p)) {
        return false;
    }
    // Attention mode asks a different question from the state toggles, so it answers instead of
    // them: a session is kept when it is work he has in hand, whatever state that happens to be.
    if filters.only_waiting {
        if !in_hand(candidate) {
            return false;
        }
        if filters.hide_default_branch && candidate.is_default_branch {
            return false;
        }
        return !(filters.hide_detached && candidate.is_detached);
    }
    // The state toggles and `sin leer` are alternatives in one group: a session is kept when it
    // matches any of them, and with none of them chosen nothing is hidden.
    if !filters.states.is_empty() || filters.unread {
        let by_state = filters.states.contains(&candidate.state);
        let by_unread = filters.unread && candidate.unread;
        if !by_state && !by_unread {
            return false;
        }
    }
    if filters.hide_default_branch && candidate.is_default_branch {
        return false;
    }
    if filters.hide_detached && candidate.is_detached {
        return false;
    }
    true
}

/// How recently something has to have been said for a session to count as work in hand.
///
/// Eight hours is what the user asked for: "todo lo que ha tenido actividad las ultimas 8 horas".
/// It is a working day, so the list holds what he touched today and not yesterday's. A session
/// that is working or asking is in hand whatever its age, because that is happening now, and a
/// paused one is never in hand: pausing it is how he takes it out of the list.
pub const ACTIVE_WINDOW_MS: u64 = 8 * 60 * 60 * 1000;

/// How coarse the recency clock is when it orders the list.
///
/// This is the whole answer to the cards walking around. Ordering by the exact moment something
/// was last said means every message an agent writes lifts its card over the others, several
/// times a minute, under the pointer. Rounding the age down to five-minute steps makes every
/// session that spoke in the last five minutes equal, so they keep the order they were opened
/// in and nothing moves while he reads. A card only changes place when its age crosses a step,
/// or when a session that had been quiet for over five minutes speaks again, which is news.
pub const RECENCY_STEP_MS: u64 = 5 * 60 * 1000;

/// An age in the coarse steps the order uses, newest first because smaller is more recent.
fn recency(ms_ago: u64) -> u64 {
    ms_ago / RECENCY_STEP_MS
}

/// How long a working session can go without anything moving before it is treated as stuck.
///
/// Claude Code redraws its spinner continuously while it works, so silence this long means it
/// is not working: it is waiting on something the hooks never saw, usually a prompt of its own.
pub const STALLED_MS: u64 = 10 * 60 * 1000;

/// Why a session is waiting for the user, in the order he should get to them.
///
/// This is the question the state toggles cannot answer. A session that finished is `Done`
/// whether it is waiting for his answer or he already gave it; a restored session nobody has
/// opened is `Done` as well. What tells those apart is who spoke last, and that is `typed_ms`
/// against `activity_ms`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Waiting {
    /// The agent asked him something.
    Asked,
    /// It finished and he has not written anything since, so the ball is in his court.
    Finished,
    /// Something happened in it that he has not read.
    Unread,
    /// It says it is working, but nothing has moved for `STALLED_MS`.
    Stalled,
    /// Work restored from a previous run that nobody has opened yet.
    Asleep,
}

impl Waiting {
    /// The name shown in the interface, which is in Spanish.
    pub fn label(self) -> &'static str {
        match self {
            Waiting::Asked => "te necesita",
            Waiting::Finished => "terminó, sin contestar",
            Waiting::Unread => "sin leer",
            Waiting::Stalled => "trabada",
            Waiting::Asleep => "dormida",
        }
    }

    /// The stable spelling the phone's chip reads, so both sides rank the same way.
    pub fn slug(self) -> &'static str {
        match self {
            Waiting::Asked => "asked",
            Waiting::Finished => "finished",
            Waiting::Unread => "unread",
            Waiting::Stalled => "stalled",
            Waiting::Asleep => "asleep",
        }
    }

    /// Its place in the ladder, which is both the order and the grouping.
    pub fn rank(self) -> u8 {
        match self {
            Waiting::Asked => 0,
            Waiting::Finished => 1,
            Waiting::Unread => 2,
            Waiting::Stalled => 3,
            Waiting::Asleep => 4,
        }
    }
}

/// Whether a session is work the user has in hand right now.
///
/// The state alone cannot say it: after a restart every pane's own clock reads a few minutes
/// old, and `listo` covers both the session he finished with yesterday and the one that
/// answered him a minute ago. So it is the state for what is happening now, and the last thing
/// said for everything else. A paused session is never in hand: pausing it is him deciding to
/// leave it.
pub fn in_hand(candidate: &Candidate) -> bool {
    if candidate.state == State::Paused {
        return false;
    }
    matches!(candidate.state, State::Working | State::NeedsYou)
        || candidate.quiet_ms < ACTIVE_WINDOW_MS
}

/// Whether a session is waiting for the user, and why, or `None` when it is not.
///
/// A paused session never waits for him: pausing it is him deciding to leave it. Nor does one
/// that finished and already got his answer, which is the whole point of reading `typed_ms`.
pub fn waiting_for(candidate: &Candidate) -> Option<Waiting> {
    if candidate.state == State::Paused {
        return None;
    }
    if candidate.state == State::NeedsYou {
        return Some(Waiting::Asked);
    }
    if candidate.unread {
        return Some(Waiting::Unread);
    }
    if candidate.asleep {
        return Some(Waiting::Asleep);
    }
    if candidate.state == State::Done {
        // The agent spoke after he did, so nobody has answered it.
        return (candidate.typed_ms < candidate.activity_ms).then_some(Waiting::Finished);
    }
    if candidate.state == State::Working && candidate.idle_ms >= STALLED_MS {
        return Some(Waiting::Stalled);
    }
    None
}

/// Where a session sits under `Attention`: the ladder of `Waiting`, most recent first inside
/// each rung, and everything that is not waiting for him at the bottom.
///
/// The stamp is reversed inside the key rather than compared backwards, so the whole key is one
/// `Ord` and the sort below stays a single comparison.
fn attention_key(candidate: &Candidate) -> (u8, u64, std::cmp::Reverse<u64>) {
    match waiting_for(candidate) {
        Some(Waiting::Asked) => {
            // The moment it asked is frozen, so comparing it exactly moves nothing.
            (0, 0, std::cmp::Reverse(candidate.needs_you_since.unwrap_or(candidate.activity_ms)))
        }
        Some(reason) => (reason.rank(), recency(candidate.idle_ms), std::cmp::Reverse(0)),
        // Not waiting for him at all: below every rung, and the opening order decides.
        None => (5, 0, std::cmp::Reverse(0)),
    }
}

/// Where a session sits in attention mode: its state, and then how recently it spoke.
///
/// The user's words: "el sort principal es sortear por estado, las que me necesita[n] el estado te
/// necesita iria arriba siempre y luego las que estan trabajando y de ultimo las que estan en el
/// estado listo [...] encima de eso dentro de cada grupo se aplica un segundo sorting que es por
/// actividad". So it is the state, nothing else: a session that finished and has not been
/// answered is `listo`, and belongs under everything that is working, however pressing the
/// corner of its card says it is. Answering a session makes it work, and working is the middle
/// group, which is the point: "ahorita escribo o contesto y el trabajando se va hasta abajo".
fn in_hand_key(candidate: &Candidate) -> (u8, u64) {
    let group = match candidate.state {
        State::NeedsYou => 0,
        State::Working => 1,
        // Paused never reaches here: `in_hand` is how pausing takes a session out of the list.
        _ => 2,
    };
    (group, recency(candidate.quiet_ms))
}

fn ordered(mut kept: Vec<&Candidate>, sort: Sort) -> Vec<&Candidate> {
    // Every order breaks its ties on the order sessions were opened in, which never changes.
    // Ordering by the agent's activity is what made rows jump: Claude Code redraws its spinner
    // continuously, so two working sessions swapped places several times a second, under the
    // pointer, and a right click that focused a pane was enough to lift it to the top.
    kept.sort_by(|a, b| {
        let opened = a.started_ms.cmp(&b.started_ms).then(a.id.cmp(&b.id));
        match sort {
            Sort::Attention => attention_key(a).cmp(&attention_key(b)).then(opened),
            Sort::ByState => urgency(a.state).cmp(&urgency(b.state)).then(opened),
            Sort::Project => {
                a.project_name.to_lowercase().cmp(&b.project_name.to_lowercase()).then(opened)
            }
            Sort::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(opened),
            Sort::Started => opened,
        }
    });
    kept
}

/// The sessions the sidebar shows, grouped and ordered the way it shows them.
pub fn select(candidates: &[Candidate], filters: &Filters) -> Vec<Group> {
    let kept: Vec<&Candidate> = candidates.iter().filter(|c| keep(c, filters)).collect();

    // Attention mode carries its own order: one flat list in three tiers, what needs an answer
    // from him first, then what is working, then everything else that is still recent. A sort
    // by title or project would undo that, and headings would repeat what each card's corner
    // already says.
    if filters.only_waiting {
        let mut members = kept;
        members.sort_by(|a, b| {
            in_hand_key(a)
                .cmp(&in_hand_key(b))
                .then(a.started_ms.cmp(&b.started_ms))
                .then(a.id.cmp(&b.id))
        });
        return vec![Group {
            title: None,
            ids: members.into_iter().map(|c| c.id.clone()).collect(),
        }];
    }

    // A key that sorts the groups, and the heading each one carries.
    let mut buckets: Vec<(u8, String, Vec<&Candidate>)> = Vec::new();
    for candidate in kept {
        let (rank, title) = match filters.group {
            Grouping::None => (0, String::new()),
            Grouping::ByState => (urgency(candidate.state), candidate.state.label().to_string()),
            Grouping::ByPr => (pr_rank(candidate.pr), pr_group_title(candidate.pr)),
            Grouping::ByProject => (0, candidate.project_name.clone()),
        };
        match buckets.iter_mut().find(|(_, t, _)| *t == title) {
            Some((_, _, members)) => members.push(candidate),
            None => buckets.push((rank, title, vec![candidate])),
        }
    }
    buckets.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));

    buckets
        .into_iter()
        .map(|(_, title, members)| Group {
            title: (filters.group != Grouping::None).then_some(title),
            ids: ordered(members, filters.sort).into_iter().map(|c| c.id.clone()).collect(),
        })
        .collect()
}

/// The extra window a session's notifications belong to: the first, by the order given, whose
/// filters show it. `None` leaves them to the first window, so a session that no extra window
/// shows still reaches the user.
pub fn notifying_window<'a>(
    candidate: &Candidate,
    windows: &'a [(String, Filters)],
) -> Option<&'a str> {
    windows.iter().find(|(_, filters)| keep(candidate, filters)).map(|(name, _)| name.as_str())
}

/// Every visible session id, flat, in the order the sidebar shows them.
pub fn flat(candidates: &[Candidate], filters: &Filters) -> Vec<String> {
    select(candidates, filters).into_iter().flat_map(|g| g.ids).collect()
}

/// How long ago something happened, for the corner of a card: "ahora", "hace 3 min", "hace 2 h".
pub fn humanize_age(ms_ago: u64) -> String {
    let seconds = ms_ago / 1000;
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    match (seconds, minutes, hours, days) {
        (s, _, _, _) if s < 45 => "ahora".to_string(),
        (_, m, _, _) if m < 60 => format!("hace {} min", m.max(1)),
        (_, _, h, _) if h < 24 => format!("hace {h} h"),
        (_, _, _, d) if d < 7 => format!("hace {d} d"),
        (_, _, _, d) => format!("hace {} sem", d / 7),
    }
}

/// Every session waiting for the user, in the order he should get to them, whatever the filters
/// hide: the ladder of `Waiting`, then inside each rung the one that asked or moved most
/// recently (in steps of `RECENCY_STEP_MS`), and between equals the session opened first.
/// `hangar next` reads it.
pub fn waiting_order(candidates: &[Candidate]) -> Vec<(&Candidate, Waiting)> {
    let mut waiting: Vec<(&Candidate, Waiting)> =
        candidates.iter().filter_map(|c| waiting_for(c).map(|w| (c, w))).collect();
    waiting.sort_by(|(a, _), (b, _)| {
        attention_key(a)
            .cmp(&attention_key(b))
            .then(a.started_ms.cmp(&b.started_ms))
            .then(a.id.cmp(&b.id))
    });
    waiting
}

/// The session that most recently started asking for the user, whatever the filters hide.
pub fn most_recent_needing_you(candidates: &[Candidate]) -> Option<&Candidate> {
    candidates
        .iter()
        .filter(|c| c.state == State::NeedsYou)
        .max_by_key(|c| c.needs_you_since.unwrap_or(c.activity_ms))
}

/// What hovering a card's status line opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Peek {
    /// The session is already on screen, so there is nothing to preview.
    Nothing,
    /// The session's own terminal, live, which he can scroll and type into.
    Live,
    /// The text card: a sleeping or finished session has no process to show.
    Text,
}

/// Which preview a card opens. Only a session with a shell running has a live terminal worth
/// showing; the one on screen is already in front of him.
pub fn peek_for(is_active: bool, started: bool, exited: bool) -> Peek {
    match (is_active, started && !exited) {
        (true, _) => Peek::Nothing,
        (false, true) => Peek::Live,
        (false, false) => Peek::Text,
    }
}

/// The smallest live preview, in pixels: about 60 columns by 14 rows at the default font, the
/// least Claude Code's input box and a few lines above it need to be usable.
pub const PEEK_MIN: (i32, i32) = (480, 280);
/// The largest, so a 4K window does not get a preview the eye has to travel across.
pub const PEEK_MAX: (i32, i32) = (1600, 1100);
/// Share of the room beside the sidebar the preview takes, across and down. Less than all of
/// it, so the session on screen still shows around the edges and the preview reads as a peek.
const PEEK_SHARE: (f64, f64) = (0.85, 0.8);
/// Space kept between the preview and the window's edges.
const PEEK_GAP: i32 = 24;

/// How big the live preview is, from the window's size and the sidebar's width. It hangs to
/// the right of the sidebar, so only the room beside it counts across.
pub fn peek_size(window_width: i32, window_height: i32, sidebar_width: i32) -> (i32, i32) {
    if window_width <= 0 || window_height <= 0 {
        return PEEK_MIN;
    }
    let fit = |room: i32, share: f64, min: i32, max: i32| {
        let room = room.max(0);
        let wanted = (f64::from(room) * share).round() as i32;
        wanted.clamp(min.min(room), max).min(room)
    };
    let room_across = window_width - sidebar_width - PEEK_GAP;
    let room_down = window_height - 2 * PEEK_GAP;
    let width = fit(room_across, PEEK_SHARE.0, PEEK_MIN.0, PEEK_MAX.0);
    // Down is measured against the whole window: the preview slides along the sidebar, so it
    // is not limited to the room below the card it came from.
    let height = fit(window_height, PEEK_SHARE.1, PEEK_MIN.1, PEEK_MAX.1).min(room_down.max(0));
    (width, height)
}

/// The filters a saved view or the config's current ones stand for. A record of an older
/// Hangar with one `state` reads as a list of one.
pub fn filters_from(record: &ViewRecord) -> Filters {
    let states: Vec<State> = match record.states.is_empty() {
        true => record.state.as_deref().and_then(State::from_slug).into_iter().collect(),
        false => record.states.iter().filter_map(|slug| State::from_slug(slug)).collect(),
    };
    Filters {
        projects: record.chosen_projects(),
        hide_projects: record.hide_projects.clone(),
        states,
        unread: record.unread,
        sort: Sort::from_slug(&record.sort).unwrap_or_default(),
        group: Grouping::from_slug(&record.group).unwrap_or_default(),
        hide_default_branch: record.hide_default_branch,
        hide_detached: record.hide_detached,
        only_waiting: record.only_waiting,
    }
}

/// Where a session stands in "solo lo que te espera", top first: it needs his answer or a
/// decision, it works, it finished and he has not read it, it finished and he has. The state
/// is the card's, so a reply that asks him is already `NeedsYou` and his own mark wins.
pub fn queue_group(state: State, unread: bool) -> u8 {
    match state {
        State::NeedsYou => 0,
        State::Working => 1,
        _ if unread => 2,
        _ => 3,
    }
}

/// How long a session that left a group keeps its place there: a state that flickers back
/// within it returns to where it was instead of the bottom.
pub const QUEUE_HOLD_MS: u64 = 120_000;

/// The order of "solo lo que te espera" as a queue: inside each [`queue_group`] the session
/// that came into it first stays first, and one coming in goes to the bottom. Nothing else
/// moves a card, so activity never reshuffles the list.
#[derive(Debug, Default)]
pub struct Queue {
    /// Each listed session's group and the turn it came into it.
    seen: HashMap<String, (u8, u64)>,
    /// The places sessions left lately, by session and group, with when they left.
    left: HashMap<(String, u8), (u64, u64)>,
    next: u64,
}

impl Queue {
    /// `ids` in queue order at `now_ms`. `place` gives a session's group and how long it has
    /// been quiet, which orders the ones coming in at once: the one quiet longest has waited
    /// longest.
    pub fn arrange(
        &mut self,
        ids: &[String],
        place: impl Fn(&str) -> (u8, u64),
        now_ms: u64,
    ) -> Vec<String> {
        self.seen.retain(|id, _| ids.contains(id));
        self.left.retain(|_, (_, at)| now_ms.saturating_sub(*at) < QUEUE_HOLD_MS);
        let mut coming: Vec<(&String, u8, u64)> = Vec::new();
        for id in ids {
            let (group, quiet) = place(id);
            match self.seen.get(id).copied() {
                Some((was, _)) if was == group => {}
                Some((was, stamp)) => {
                    self.left.insert((id.clone(), was), (stamp, now_ms));
                    coming.push((id, group, quiet));
                }
                None => coming.push((id, group, quiet)),
            }
        }
        coming.sort_by_key(|(_, _, quiet)| std::cmp::Reverse(*quiet));
        for (id, group, _) in coming {
            let back = self.left.remove(&(id.clone(), group)).map(|(stamp, _)| stamp);
            let stamp = back.unwrap_or_else(|| {
                self.next += 1;
                self.next
            });
            self.seen.insert(id.clone(), (group, stamp));
        }
        let mut ordered = ids.to_vec();
        ordered.sort_by_key(|id| self.seen.get(id).copied());
        ordered
    }
}

/// The pull request filters "Opciones" offers: slug and label. "none" keeps the sessions with
/// no pull request.
pub const PR_FILTERS: [(&str, &str); 5] = [
    ("open", "abierto"),
    ("draft", "borrador"),
    ("merged", "integrado"),
    ("closed", "cerrado"),
    ("none", "sin PR"),
];

/// Whether a session whose pull request is in state `pr` passes the PR filter `filter`; an
/// empty filter passes everything.
pub fn pr_passes(filter: &str, pr: Option<&str>) -> bool {
    match (filter, pr) {
        ("", _) => true,
        ("none", pr) => pr.is_none(),
        (filter, pr) => pr == Some(filter),
    }
}

/// What the window adds to [`select`]'s order: the PR filter drops what `keep` refuses, and
/// pinned sessions go first, as their own "Fijadas" group when the list is grouped. Attention
/// mode keeps its own order, so pins wait outside it.
pub fn narrow(
    groups: Vec<Group>,
    keep: impl Fn(&str) -> bool,
    pinned: &std::collections::BTreeSet<String>,
    pins: bool,
) -> Vec<Group> {
    let mut groups: Vec<Group> = groups
        .into_iter()
        .map(|g| Group { title: g.title, ids: g.ids.into_iter().filter(|id| keep(id)).collect() })
        .filter(|g| !g.ids.is_empty())
        .collect();
    if !pins || pinned.is_empty() {
        return groups;
    }
    let mut first = Vec::new();
    for group in &mut groups {
        first.extend(group.ids.iter().filter(|id| pinned.contains(*id)).cloned());
        group.ids.retain(|id| !pinned.contains(id));
    }
    if first.is_empty() {
        return groups;
    }
    let grouped = groups.iter().any(|g| g.title.is_some());
    groups.retain(|g| !g.ids.is_empty());
    match (grouped, groups.first_mut()) {
        (false, Some(only)) => {
            first.append(&mut only.ids);
            only.ids = first;
        }
        (false, None) => groups.push(Group { title: None, ids: first }),
        (true, _) => groups.insert(0, Group { title: Some("Fijadas".into()), ids: first }),
    }
    groups
}

/// Puts the `pinned` sessions first whatever the list keeps, for attention mode: he pins what
/// he focuses on, so it stays on top even when the list would leave it out.
pub fn pins_first(groups: &mut Vec<Group>, pinned: Vec<String>) {
    if pinned.is_empty() {
        return;
    }
    for group in groups.iter_mut() {
        group.ids.retain(|id| !pinned.contains(id));
    }
    match groups.first_mut() {
        Some(group) => {
            group.ids.splice(0..0, pinned);
        }
        None => groups.push(Group { title: None, ids: pinned }),
    }
}

/// The whole list a `record` of filters shows, in the window's order: its filters, its pull
/// request filter, the pins and, in attention mode, the `queue`. The phone draws this, so both
/// screens agree without the phone repeating the rules.
pub fn arranged(
    candidates: &[Candidate],
    record: &ViewRecord,
    pinned: &BTreeSet<String>,
    queue: &mut Queue,
    now_ms: u64,
) -> Vec<Group> {
    let filters = filters_from(record);
    let find = |id: &str| candidates.iter().find(|c| c.id == id);
    let mut groups = narrow(
        select(candidates, &filters),
        |id| pr_passes(&record.pr, find(id).and_then(|c| c.pr).map(PrState::slug)),
        pinned,
        !filters.only_waiting,
    );
    if filters.only_waiting {
        let place =
            |id: &str| find(id).map_or((3, 0), |c| (queue_group(c.state, c.unread), c.quiet_ms));
        for group in &mut groups {
            group.ids = queue.arrange(&group.ids, place, now_ms);
        }
        let here = candidates.iter().filter(|c| pinned.contains(&c.id));
        pins_first(&mut groups, here.map(|c| c.id.clone()).collect());
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_notifies_in_the_first_extra_window_that_shows_it_or_else_the_first_window() {
        let phase = candidate("p", State::NeedsYou, "pagos", "/w/portal", 1);
        let api = candidate("a", State::NeedsYou, "monitor", "/w/api", 1);
        let only = |project: &str| Filters {
            projects: vec![PathBuf::from(project)],
            only_waiting: true,
            ..Filters::default()
        };
        let windows =
            vec![("2".to_string(), only("/w/portal")), ("3".to_string(), Filters::default())];
        assert_eq!(notifying_window(&phase, &windows), Some("2"));
        assert_eq!(notifying_window(&api, &windows), Some("3"), "window 3 shows every project");
        assert_eq!(notifying_window(&api, &windows[..1]), None, "no extra window shows it");
        assert_eq!(notifying_window(&phase, &[]), None);
    }

    #[test]
    fn the_shared_list_applies_the_pull_request_filter_pins_and_attention_queue() {
        let mut open = candidate("a", State::Done, "a", "/r", 1);
        open.pr = Some(PrState::Open);
        let list = [
            open,
            candidate("b", State::Working, "b", "/r", 2),
            candidate("c", State::NeedsYou, "c", "/r", 3),
        ];
        let ids = |record: &ViewRecord, pinned: &[&str]| -> Vec<String> {
            let pinned = pinned.iter().map(|id| id.to_string()).collect();
            let groups = arranged(&list, record, &pinned, &mut Queue::default(), 1_000);
            groups.into_iter().flat_map(|group| group.ids).collect()
        };
        let mut record = ViewRecord { pr: "open".into(), ..ViewRecord::default() };
        assert_eq!(ids(&record, &[]), ["a"]);
        record.pr = String::new();
        assert_eq!(ids(&record, &["b"])[0], "b", "a pinned session goes first");
        record.only_waiting = true;
        assert_eq!(ids(&record, &["b"])[0], "b", "and in attention mode, whatever its state");
        assert!(ids(&record, &[]).contains(&"c".to_string()));
    }

    /// `activity` is a step on an arbitrary scale: a session with a higher one was opened later
    /// and moved later, which is all any order here needs.
    fn candidate(id: &str, state: State, title: &str, project: &str, activity: u64) -> Candidate {
        let activity = activity * 5_000;
        Candidate {
            id: id.into(),
            state,
            title: title.into(),
            project: Some(PathBuf::from(project)),
            project_name: project.into(),
            activity_ms: activity,
            started_ms: activity,
            needs_you_since: (state == State::NeedsYou).then_some(activity),
            unread: false,
            is_default_branch: false,
            is_detached: false,
            pr: None,
            asleep: false,
            idle_ms: 0,
            // Nobody has typed into it, so a finished one is still waiting for an answer.
            typed_ms: 0,
            // Said something a minute ago, so it counts as work in hand unless a test says not.
            quiet_ms: 60_000,
        }
    }

    fn attention() -> Filters {
        Filters { only_waiting: true, ..Filters::default() }
    }

    fn sample() -> Vec<Candidate> {
        vec![
            candidate("a", State::Done, "zeta", "runway", 100),
            candidate("b", State::NeedsYou, "alfa", "hangar", 300),
            candidate("c", State::Working, "mid", "runway", 200),
            candidate("d", State::Paused, "beta", "hangar", 400),
        ]
    }

    #[test]
    fn a_paused_session_is_never_waiting_for_him() {
        let mut one = candidate("a", State::Paused, "zeta", "runway", 100);
        one.unread = true;
        assert_eq!(waiting_for(&one), None, "pausarla es decidir dejarla");
    }

    #[test]
    fn a_finished_session_stops_waiting_once_he_answers_it() {
        let mut one = candidate("a", State::Done, "zeta", "runway", 100);
        assert_eq!(waiting_for(&one), Some(Waiting::Finished));
        // He wrote after the agent's last move, so the ball is no longer in his court.
        one.typed_ms = one.activity_ms + 1;
        assert_eq!(waiting_for(&one), None);
    }

    #[test]
    fn a_sleeping_session_waits_even_though_it_reads_as_done() {
        let mut one = candidate("a", State::Done, "zeta", "runway", 100);
        one.asleep = true;
        one.typed_ms = one.activity_ms + 1;
        assert_eq!(
            waiting_for(&one),
            Some(Waiting::Asleep),
            "trabajo restaurado que nadie abrió sigue esperándolo"
        );
    }

    #[test]
    fn a_working_session_only_counts_once_nothing_has_moved_for_a_long_time() {
        let mut one = candidate("a", State::Working, "zeta", "runway", 100);
        assert_eq!(waiting_for(&one), None);
        one.idle_ms = STALLED_MS - 1;
        assert_eq!(waiting_for(&one), None);
        one.idle_ms = STALLED_MS;
        assert_eq!(waiting_for(&one), Some(Waiting::Stalled));
    }

    #[test]
    fn work_in_hand_is_what_is_happening_now_plus_what_was_said_recently() {
        let mut old_done = candidate("a", State::Done, "zeta", "runway", 100);
        old_done.quiet_ms = ACTIVE_WINDOW_MS;
        assert!(!in_hand(&old_done), "terminada y sin hablar en dos horas: no está en mano");

        let mut just_answered = candidate("b", State::Done, "zeta", "runway", 100);
        just_answered.quiet_ms = 3 * 60 * 1000;
        assert!(in_hand(&just_answered), "habló hace tres minutos, aunque diga listo");

        let mut old_working = candidate("c", State::Working, "zeta", "runway", 100);
        old_working.quiet_ms = u64::MAX;
        assert!(in_hand(&old_working), "lo que está pasando ahora no necesita una fecha");

        let mut paused = candidate("d", State::Paused, "zeta", "runway", 100);
        paused.quiet_ms = 0;
        assert!(!in_hand(&paused), "pausarla es decidir dejarla, por reciente que sea");
    }

    #[test]
    fn attention_mode_keeps_what_is_in_hand_and_groups_it_by_state() {
        let mut asked = candidate("asked", State::NeedsYou, "a", "hangar", 100);
        asked.quiet_ms = 8 * 60 * 1000;
        let mut working = candidate("working", State::Working, "b", "hangar", 200);
        working.quiet_ms = 0;
        let mut answered = candidate("answered", State::Done, "c", "hangar", 300);
        answered.quiet_ms = 3 * 60 * 1000;
        let mut yesterday = candidate("yesterday", State::Done, "d", "hangar", 400);
        yesterday.quiet_ms = 9 * 60 * 60 * 1000;
        let mut unread_but_old = candidate("old-unread", State::Done, "e", "hangar", 500);
        unread_but_old.unread = true;
        unread_but_old.quiet_ms = 25 * 60 * 60 * 1000;
        let mut paused = candidate("paused", State::Paused, "f", "hangar", 600);
        paused.quiet_ms = 0;
        let mut sleeping = candidate("sleeping", State::Done, "g", "hangar", 700);
        sleeping.asleep = true;
        sleeping.quiet_ms = 25 * 60 * 60 * 1000;

        let all = vec![
            yesterday.clone(),
            unread_but_old.clone(),
            paused.clone(),
            sleeping.clone(),
            asked.clone(),
            answered.clone(),
            working.clone(),
        ];

        assert_eq!(
            flat(&all, &attention()),
            ["asked", "working", "answered"],
            "solo lo de ahora: te necesita, después trabajando, después listo"
        );

        // One flat list: headings would split three rows for nothing.
        let groups = select(&all, &attention());
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].title, None);
    }

    #[test]
    fn attention_mode_ignores_the_state_toggles_and_the_chosen_sort() {
        let mut finished = candidate("finished", State::Done, "zzz", "hangar", 100);
        finished.quiet_ms = 10 * 60 * 1000;
        let mut asked = candidate("asked", State::NeedsYou, "aaa", "hangar", 200);
        asked.quiet_ms = 60 * 1000;
        let all = vec![finished, asked];
        // Only `trabajando` chosen, and ordered by title: neither should change the mode.
        let filters = Filters {
            only_waiting: true,
            states: vec![State::Working],
            sort: Sort::Title,
            ..Filters::default()
        };
        assert_eq!(flat(&all, &filters), ["asked", "finished"]);
    }

    #[test]
    fn attention_mode_still_honours_hiding_the_main_worktree() {
        let mut main = candidate("main", State::NeedsYou, "a", "hangar", 100);
        main.is_default_branch = true;
        let other = candidate("other", State::NeedsYou, "b", "hangar", 200);
        let all = vec![main, other];
        let filters = Filters { only_waiting: true, hide_default_branch: true, ..attention() };
        assert_eq!(flat(&all, &filters), ["other"]);
    }

    #[test]
    fn puts_what_needs_you_first_and_leaves_the_rest_in_opening_order() {
        assert_eq!(flat(&sample(), &Filters::default()), ["b", "a", "c", "d"]);
    }

    #[test]
    fn without_grouping_there_is_one_group_and_no_heading() {
        let groups = select(&sample(), &Filters::default());
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].title, None);
    }

    #[test]
    fn the_state_order_puts_what_needs_you_first_and_pauses_last() {
        let filters = Filters { sort: Sort::ByState, ..Filters::default() };
        assert_eq!(flat(&sample(), &filters), ["b", "c", "a", "d"]);
    }

    #[test]
    fn orders_by_project_then_by_opening_order() {
        let filters = Filters { sort: Sort::Project, ..Filters::default() };
        assert_eq!(flat(&sample(), &filters), ["b", "d", "a", "c"]);
    }

    #[test]
    fn orders_by_title_and_by_opening_order() {
        let by_title = Filters { sort: Sort::Title, ..Filters::default() };
        assert_eq!(flat(&sample(), &by_title), ["b", "d", "c", "a"]);
        let by_start = Filters { sort: Sort::Started, ..Filters::default() };
        assert_eq!(flat(&sample(), &by_start), ["a", "c", "b", "d"]);
    }

    #[test]
    fn filters_by_several_states_at_once() {
        // Four states selected is every state, so it reads the same as no filter at all.
        let every = Filters { states: State::ALL.to_vec(), ..Filters::default() };
        assert_eq!(flat(&sample(), &every), flat(&sample(), &Filters::default()));

        let busy_or_waiting =
            Filters { states: vec![State::NeedsYou, State::Working], ..Filters::default() };
        assert_eq!(flat(&sample(), &busy_or_waiting), ["b", "c"]);

        let only_paused = Filters { states: vec![State::Paused], ..Filters::default() };
        assert_eq!(flat(&sample(), &only_paused), ["d"]);

        let nothing_chosen = Filters { states: Vec::new(), ..Filters::default() };
        assert_eq!(flat(&sample(), &nothing_chosen).len(), 4, "no state chosen hides nothing");
    }

    #[test]
    fn shows_what_is_unread_beside_the_states_chosen() {
        // `a` is done and unread: it finished while the user was looking at another session.
        let mut sessions = sample();
        sessions[0].unread = true;

        let working_or_asking =
            Filters { states: vec![State::NeedsYou, State::Working], ..Filters::default() };
        assert_eq!(flat(&sessions, &working_or_asking), ["b", "c"], "done is filtered out");

        let plus_unread = Filters { unread: true, ..working_or_asking };
        assert_eq!(flat(&sessions, &plus_unread), ["b", "a", "c"], "the unread one comes back");

        // Opening it reads it, and then the same view stops showing it.
        sessions[0].unread = false;
        assert_eq!(flat(&sessions, &plus_unread), ["b", "c"]);
    }

    #[test]
    fn unread_on_its_own_hides_everything_that_is_read() {
        let mut sessions = sample();
        sessions[3].unread = true;
        let only_unread = Filters { unread: true, ..Filters::default() };
        assert_eq!(flat(&sessions, &only_unread), ["d"]);

        let nothing_unread = Filters { unread: true, ..Filters::default() };
        assert!(flat(&sample(), &nothing_unread).is_empty(), "nothing unread shows nothing");
    }

    #[test]
    fn hidden_projects_leave_the_list_and_the_rest_stays() {
        let runway = PathBuf::from("runway");
        let filters = Filters { hide_projects: vec![runway.clone()], ..Filters::default() };
        assert_eq!(flat(&sample(), &filters), ["b", "d"]);
        let both = vec![runway, PathBuf::from("hangar")];
        let filters = Filters { hide_projects: both, ..Filters::default() };
        assert!(flat(&sample(), &filters).is_empty(), "hiding every project hides everything");
    }

    #[test]
    fn several_chosen_projects_show_together_and_the_rest_stays_out() {
        let mut all = sample();
        all.push(candidate("e", State::Done, "otra", "atlas", 500));
        let mut loose = candidate("f", State::Done, "suelta", "x", 600);
        loose.project = None;
        all.push(loose);
        let chosen = vec![PathBuf::from("runway"), PathBuf::from("atlas")];
        let filters = Filters { projects: chosen.clone(), ..Filters::default() };
        let mut shown = flat(&all, &filters);
        shown.sort();
        assert_eq!(shown, ["a", "c", "e"], "hangar and the session with no project stay out");
        // A chosen project he also left out stays out.
        let filters = Filters {
            projects: chosen,
            hide_projects: vec![PathBuf::from("atlas")],
            states: vec![State::Working],
            ..Filters::default()
        };
        assert_eq!(flat(&all, &filters), ["c"], "the other filters still apply");
    }

    #[test]
    fn filters_by_project_and_by_state_together() {
        let filters = Filters { projects: vec![PathBuf::from("runway")], ..Filters::default() };
        assert_eq!(flat(&sample(), &filters), ["a", "c"]);

        let filters = Filters { states: vec![State::NeedsYou], ..Filters::default() };
        assert_eq!(flat(&sample(), &filters), ["b"]);
    }

    #[test]
    fn groups_by_state_in_urgency_order() {
        let filters = Filters { group: Grouping::ByState, ..Filters::default() };
        let groups = select(&sample(), &filters);
        let seen: Vec<_> =
            groups.iter().map(|g| (g.title.clone().unwrap(), g.ids.clone())).collect();
        assert_eq!(
            seen,
            [
                ("te necesita".to_string(), vec!["b".to_string()]),
                ("trabajando".to_string(), vec!["c".to_string()]),
                ("listo".to_string(), vec!["a".to_string()]),
                ("en pausa".to_string(), vec!["d".to_string()]),
            ]
        );
    }

    #[test]
    fn groups_by_project_and_sorts_inside_each_group() {
        let filters = Filters { group: Grouping::ByProject, ..Filters::default() };
        let groups = select(&sample(), &filters);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].title.as_deref(), Some("hangar"));
        assert_eq!(groups[0].ids, ["b", "d"]);
        assert_eq!(groups[1].title.as_deref(), Some("runway"));
        assert_eq!(groups[1].ids, ["a", "c"]);
    }

    #[test]
    fn groups_by_pr_with_sessions_without_one_last() {
        let mut sessions = sample();
        sessions[0].pr = Some(PrState::Merged);
        sessions[1].pr = Some(PrState::Open);
        let filters = Filters { group: Grouping::ByPr, ..Filters::default() };
        let titles: Vec<_> =
            select(&sessions, &filters).iter().map(|g| g.title.clone().unwrap()).collect();
        assert_eq!(titles, ["PR abierto", "PR integrado", "Sin PR"]);
    }

    #[test]
    fn hides_the_default_branch_and_detached_heads() {
        let mut sessions = sample();
        sessions[0].is_default_branch = true;
        sessions[2].is_detached = true;

        let filters = Filters { hide_default_branch: true, ..Filters::default() };
        assert_eq!(flat(&sessions, &filters), ["b", "c", "d"]);

        let filters = Filters { hide_detached: true, ..Filters::default() };
        assert_eq!(flat(&sessions, &filters), ["b", "a", "d"]);

        let filters =
            Filters { hide_default_branch: true, hide_detached: true, ..Filters::default() };
        assert_eq!(flat(&sessions, &filters), ["b", "d"]);
    }

    #[test]
    fn finds_what_needs_you_even_when_the_filter_hides_it() {
        let sessions = sample();
        assert_eq!(most_recent_needing_you(&sessions).unwrap().id, "b");

        let quiet: Vec<Candidate> =
            sessions.into_iter().filter(|c| c.state != State::NeedsYou).collect();
        assert!(most_recent_needing_you(&quiet).is_none());
    }

    #[test]
    fn the_next_session_follows_the_attention_ladder_and_skips_the_rest() {
        let mut asleep = candidate("asleep", State::Done, "x", "p", 50);
        asleep.asleep = true;
        let mut answered = candidate("answered", State::Done, "x", "p", 60);
        answered.typed_ms = answered.activity_ms + 1;
        let sessions = vec![
            asleep,
            candidate("finished", State::Done, "x", "p", 70),
            candidate("asked", State::NeedsYou, "x", "p", 80),
            answered,
            candidate("paused", State::Paused, "x", "p", 90),
        ];
        let order: Vec<(&str, Waiting)> =
            waiting_order(&sessions).into_iter().map(|(c, w)| (c.id.as_str(), w)).collect();
        assert_eq!(
            order,
            [
                ("asked", Waiting::Asked),
                ("finished", Waiting::Finished),
                ("asleep", Waiting::Asleep)
            ]
        );
    }

    #[test]
    fn prefers_the_session_that_asked_last() {
        let mut sessions = sample();
        sessions.push(Candidate {
            // Later than every session in `sample()`, on the same scale as `candidate`.
            needs_you_since: Some(900 * 5_000),
            ..candidate("e", State::NeedsYou, "later", "hangar", 50)
        });
        assert_eq!(most_recent_needing_you(&sessions).unwrap().id, "e");
    }

    #[test]
    fn says_how_long_ago_in_the_largest_unit_that_fits() {
        assert_eq!(humanize_age(0), "ahora");
        assert_eq!(humanize_age(44_000), "ahora");
        assert_eq!(humanize_age(45_000), "hace 1 min");
        assert_eq!(humanize_age(3 * 60_000), "hace 3 min");
        assert_eq!(humanize_age(59 * 60_000), "hace 59 min");
        assert_eq!(humanize_age(2 * 3_600_000), "hace 2 h");
        assert_eq!(humanize_age(3 * 86_400_000), "hace 3 d");
        assert_eq!(humanize_age(14 * 86_400_000), "hace 2 sem");
    }

    #[test]
    fn slugs_round_trip() {
        for sort in Sort::ALL {
            assert_eq!(Sort::from_slug(sort.slug()), Some(sort));
        }
        for group in Grouping::ALL {
            assert_eq!(Grouping::from_slug(group.slug()), Some(group));
        }
        assert_eq!(Sort::from_slug("nope"), None);
        assert_eq!(Grouping::from_slug("nope"), None);
    }
}

#[cfg(test)]
mod in_hand_order_tests {
    use super::*;

    /// Everything here is set per test; what matters is that nothing is waiting for him by
    /// default, so each test says for itself which tier its sessions belong to.
    fn session(id: &str, state: State, started_ms: u64, quiet_ms: u64) -> Candidate {
        Candidate {
            id: id.into(),
            state,
            title: id.into(),
            project: Some(PathBuf::from("runway")),
            project_name: "runway".into(),
            activity_ms: started_ms,
            started_ms,
            needs_you_since: (state == State::NeedsYou).then_some(started_ms),
            unread: false,
            is_default_branch: false,
            is_detached: false,
            pr: None,
            asleep: false,
            idle_ms: 0,
            // The agent spoke after he did, so a finished session still waits for an answer.
            typed_ms: 0,
            quiet_ms,
        }
    }

    fn attention() -> Filters {
        Filters { only_waiting: true, ..Filters::default() }
    }

    #[test]
    fn two_working_sessions_do_not_swap_places_every_time_one_speaks() {
        let mut first = session("first", State::Working, 1_000, 4 * 60_000);
        let second = session("second", State::Working, 2_000, 60_000);
        let order = flat(&[first.clone(), second.clone()], &attention());
        assert_eq!(order, ["first", "second"], "el orden de apertura decide entre dos recientes");

        // The first agent writes its transcript, which is what used to lift it to the top.
        first.quiet_ms = 0;
        assert_eq!(
            flat(&[first.clone(), second.clone()], &attention()),
            order,
            "hablar dentro del mismo paso de recencia no mueve la tarjeta"
        );
    }

    #[test]
    fn the_window_is_eight_hours_of_having_said_something() {
        let seven = session("seven", State::Done, 1_000, 7 * 60 * 60 * 1000);
        let nine = session("nine", State::Done, 2_000, 9 * 60 * 60 * 1000);
        assert_eq!(flat(&[seven, nine], &attention()), ["seven"]);
    }

    #[test]
    fn needs_you_first_then_working_then_every_other_state() {
        // Each one speaks at a different moment, so only the tiers can explain the order.
        let mut asked = session("asked", State::NeedsYou, 1_000, 60 * 60_000);
        asked.needs_you_since = Some(500);
        let working = session("working", State::Working, 2_000, 30 * 60_000);
        let mut answered = session("answered", State::Done, 3_000, 0);
        // He already answered it, so it is not waiting for him: it is just recent.
        answered.typed_ms = answered.activity_ms + 1;

        let all = vec![answered, working, asked];
        assert_eq!(flat(&all, &attention()), ["asked", "working", "answered"]);
    }

    #[test]
    fn inside_a_tier_what_spoke_more_recently_comes_first() {
        let fresh = session("fresh", State::Working, 9_000, 60_000);
        let older = session("older", State::Working, 1_000, 40 * 60_000);
        assert_eq!(
            flat(&[older.clone(), fresh.clone()], &attention()),
            ["fresh", "older"],
            "aunque la vieja se abrió primero"
        );
    }

    /// An hour of three agents working, tick by tick, which is the thing the user is tired of.
    ///
    /// Each one writes its transcript on its own rhythm, a few seconds apart, exactly as Claude
    /// Code does. Ordering by the exact moment of the last line reorders the list hundreds of
    /// times an hour; the coarse step leaves it alone, because all three spoke within it.
    #[test]
    fn an_hour_of_three_agents_talking_never_reorders_the_list() {
        let rhythms = [("a", 7_000), ("b", 11_000), ("c", 13_000)];
        let mut steady = 0;
        let mut exact = 0;
        let (mut last_steady, mut last_exact) = (Vec::new(), Vec::new());
        // The window's own tick, twice a second, for an hour.
        for tick in 0..7_200u64 {
            let now = tick * 500;
            let sessions: Vec<Candidate> = rhythms
                .iter()
                .enumerate()
                .map(|(at, (id, period))| {
                    let spoke = now - now % period;
                    session(id, State::Working, at as u64 * 1_000, now - spoke)
                })
                .collect();

            let order = flat(&sessions, &attention());
            if !last_steady.is_empty() && order != last_steady {
                steady += 1;
            }
            last_steady = order;

            // What the list used to do: the exact age of the last line decided.
            let mut by_exact: Vec<&Candidate> = sessions.iter().collect();
            by_exact.sort_by_key(|c| (c.quiet_ms, c.started_ms));
            let order: Vec<String> = by_exact.iter().map(|c| c.id.clone()).collect();
            if !last_exact.is_empty() && order != last_exact {
                exact += 1;
            }
            last_exact = order;
        }
        assert_eq!(steady, 0, "la lista no se movió en una hora");
        assert!(exact > 500, "el orden exacto se movía todo el tiempo: {exact} veces");
    }

    /// What he described: three groups by state, and inside each one the recency step.
    ///
    /// "cuando yo mande un prompt se moveria al grupo de sorting trabajando y lo de listo en
    /// listo y lo de me necesita en me necesita". A session that finished and has not been
    /// answered is `listo`, so it belongs under everything that is working, however long ago
    /// the working one last spoke.
    #[test]
    fn answering_a_session_moves_it_above_everything_that_is_only_done() {
        // He just wrote into it, so it works again, and it is the least recent of the three.
        let working = session("working", State::Working, 1_000, 40 * 60_000);
        // Finished a minute ago and nobody answered it: still `listo`.
        let unanswered = session("unanswered", State::Done, 2_000, 60_000);
        let mut asked = session("asked", State::NeedsYou, 3_000, 20 * 60_000);
        asked.needs_you_since = Some(3_000);

        let all = vec![unanswered, asked, working];
        assert_eq!(flat(&all, &attention()), ["asked", "working", "unanswered"]);
    }

    #[test]
    fn each_group_is_ordered_by_what_was_said_last() {
        let old_question = session("old-question", State::NeedsYou, 1_000, 30 * 60_000);
        let new_question = session("new-question", State::NeedsYou, 2_000, 60_000);
        let old_work = session("old-work", State::Working, 3_000, 30 * 60_000);
        let new_work = session("new-work", State::Working, 4_000, 60_000);
        let old_done = session("old-done", State::Done, 5_000, 30 * 60_000);
        let new_done = session("new-done", State::Done, 6_000, 60_000);
        let all = vec![old_done, new_work, old_question, new_done, old_work, new_question];
        assert_eq!(
            flat(&all, &attention()),
            ["new-question", "old-question", "new-work", "old-work", "new-done", "old-done"]
        );
    }

    #[test]
    fn pausing_a_session_takes_it_out_of_the_mode() {
        let mut one = session("one", State::Working, 1_000, 0);
        assert_eq!(flat(&[one.clone()], &attention()), ["one"]);
        one.state = State::Paused;
        assert!(flat(&[one], &attention()).is_empty(), "pausarla es sacarla de la lista");
    }
}

#[cfg(test)]
mod attention_order_tests {
    use super::*;

    fn session(id: &str, state: State, started_ms: u64, activity_ms: u64) -> Candidate {
        Candidate {
            id: id.into(),
            state,
            title: id.into(),
            project: Some(PathBuf::from("runway")),
            project_name: "runway".into(),
            activity_ms,
            started_ms,
            needs_you_since: (state == State::NeedsYou).then_some(activity_ms),
            unread: false,
            is_default_branch: false,
            is_detached: false,
            pr: None,
            asleep: false,
            idle_ms: 0,
            typed_ms: 0,
            quiet_ms: 60_000,
        }
    }

    #[test]
    fn a_session_keeps_its_place_however_busy_its_agent_is() {
        let filters = Filters::default();
        let mut first = session("a", State::Working, 1_000, 10_000);
        let mut second = session("b", State::Working, 2_000, 20_000);
        assert_eq!(flat(&[first.clone(), second.clone()], &filters), ["a", "b"]);

        // The second agent has been redrawing for a minute and the first one went quiet.
        first.activity_ms = 10_000;
        second.activity_ms = 600_000;
        assert_eq!(flat(&[first.clone(), second.clone()], &filters), ["a", "b"]);

        // One of them finished, which is not a reason to move either.
        first.state = State::Done;
        assert_eq!(flat(&[first, second], &filters), ["a", "b"]);
    }

    #[test]
    fn what_needs_you_rises_to_the_top_and_the_rest_stay_put() {
        let filters = Filters::default();
        let a = session("a", State::Working, 1_000, 10_000);
        let b = session("b", State::Working, 2_000, 20_000);
        let mut c = session("c", State::Working, 3_000, 30_000);
        assert_eq!(flat(&[a.clone(), b.clone(), c.clone()], &filters), ["a", "b", "c"]);

        c.state = State::NeedsYou;
        c.needs_you_since = Some(90_000);
        assert_eq!(flat(&[a, b, c], &filters), ["c", "a", "b"]);
    }

    #[test]
    fn the_session_that_asked_last_is_the_one_on_top() {
        let filters = Filters::default();
        let mut early = session("early", State::NeedsYou, 1_000, 10_000);
        early.needs_you_since = Some(10_000);
        let mut late = session("late", State::NeedsYou, 2_000, 20_000);
        late.needs_you_since = Some(80_000);
        assert_eq!(flat(&[early, late], &filters), ["late", "early"]);
    }

    #[test]
    fn every_other_order_breaks_its_ties_on_the_opening_order() {
        let busy = session("busy", State::Working, 2_000, 600_000);
        let quiet = session("quiet", State::Working, 1_000, 10_000);
        for sort in [Sort::ByState, Sort::Project, Sort::Title] {
            let filters = Filters { sort, ..Filters::default() };
            let seen = flat(&[busy.clone(), quiet.clone()], &filters);
            let expected = if sort == Sort::Title { ["busy", "quiet"] } else { ["quiet", "busy"] };
            assert_eq!(seen, expected, "{sort:?} did not break its tie on the opening order");
        }
    }
}

#[cfg(test)]
mod peek_tests {
    use super::*;

    #[test]
    fn the_session_on_screen_needs_no_preview() {
        assert_eq!(peek_for(true, true, false), Peek::Nothing);
        assert_eq!(peek_for(true, false, false), Peek::Nothing);
    }

    #[test]
    fn a_running_session_shows_its_live_terminal() {
        assert_eq!(peek_for(false, true, false), Peek::Live);
    }

    #[test]
    fn a_sleeping_or_finished_session_keeps_the_text_card() {
        assert_eq!(peek_for(false, false, false), Peek::Text, "asleep: no process to show");
        assert_eq!(peek_for(false, true, true), Peek::Text, "the shell exited");
    }

    #[test]
    fn the_live_preview_fills_most_of_the_space_beside_the_sidebar() {
        // 1920 x 1080 with a 320 px sidebar leaves 1576 px beside it.
        assert_eq!(peek_size(1920, 1080, 320), (1340, 864));
        // A laptop window still gets a terminal wide enough for Claude Code's frame.
        assert_eq!(peek_size(1024, 700, 300), (595, 560));
    }

    #[test]
    fn the_live_preview_never_leaves_the_window() {
        // Less room beside the sidebar than the minimum: it takes all there is.
        assert_eq!(peek_size(700, 400, 300), (376, 320));
        let (width, height) = peek_size(3840, 2160, 320);
        assert!(width <= PEEK_MAX.0 && height <= PEEK_MAX.1, "{width} x {height}");
    }

    #[test]
    fn a_window_not_measured_yet_gets_the_minimum() {
        assert_eq!(peek_size(0, 0, 0), PEEK_MIN);
    }
}
