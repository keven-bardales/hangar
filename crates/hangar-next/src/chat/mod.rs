//! Chat mode: a session read as its conversation while Claude Code keeps running in its real
//! terminal in the daemon, so switching back loses nothing.
//!
//! The turns come from `hangar_chat`'s follower on a worker thread ([`worker`]), which sends
//! updates that name exactly which turns to add or redraw. [`Thread`] holds what one
//! conversation shows (the session's own, or one of its subagents'), and the window draws
//! only the turns near the viewport ([`list`]).

pub mod attach;
pub mod clock;
pub mod code;
pub mod components;
pub mod failure;
pub mod history;
pub mod hover;
pub mod list;
pub mod markup;
pub mod media;
pub mod prompt;
pub mod push;
pub mod select;
pub mod side;
pub mod slash;
pub mod smooth;
pub mod status;
pub mod todos;
pub mod voice;
pub mod worker;

use hangar_chat::{Need, Speaker, Step, TurnId, Update, View};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

/// The height a turn is given before it was ever drawn, per line of text it holds.
const LINE_HEIGHT: f32 = 21.0;
/// What a turn takes besides its lines: its speaker row and the spacing around it.
const TURN_CHROME: f32 = 46.0;
/// Characters that fit on one line of the 820 px column.
const LINE_CHARS: usize = 100;
/// The closed row of a run of tool-only turns, before it was ever drawn.
const TOOLS_ROW: f32 = 44.0;
/// The lines a folded message is given before it was ever drawn.
const FOLDED_ESTIMATE: usize = hangar_chat::window::FOLDED_LINES + 1;
/// A harness row closed, before it was ever drawn.
const HARNESS_ROW: f32 = 34.0;
/// How many tool names the closed row of a run names.
const TOOLS_NAMED: usize = 3;

/// One conversation as the window shows it.
#[derive(Debug, Default)]
pub struct Thread {
    /// Oldest first.
    pub turns: Vec<View>,
    /// Whether the transcript's first line is loaded, so nothing older is left.
    pub at_start: bool,
    pub need: Option<Need>,
    /// Turns whose tool calls and thoughts are open.
    pub open: HashSet<TurnId>,
    /// Single steps opened inside an open turn: its arguments and answer.
    pub open_steps: HashSet<(TurnId, usize)>,
    /// The height each turn had when it was last drawn.
    pub heights: HashMap<TurnId, f32>,
    /// Long messages shown whole instead of their opening.
    pub unfolded: HashSet<TurnId>,
    /// Turns folded down to their head line.
    pub collapsed: HashSet<TurnId>,
    /// The last message, as [`Thread::open_last`] last saw it.
    last_seen: Option<TurnId>,
    /// Whether that message was opened for him and he has not touched its fold since, so it
    /// folds back once a newer one takes its place.
    opened_for_him: bool,
    /// Replies to a finished background task already folded once, so a poll does not fold
    /// again what he opened.
    notice_replies: HashSet<TurnId>,
    /// Inline previews opened, by turn and step.
    pub open_previews: HashSet<(TurnId, usize)>,
    /// Long code blocks shown whole, by turn and block.
    pub open_code: HashSet<(TurnId, usize)>,
    /// Code blocks drawn on long lines that scroll sideways instead of wrapping.
    pub nowrap_code: HashSet<(TurnId, usize)>,
    /// Runs of tool-only turns shown open, by their first turn.
    pub open_tools: HashSet<TurnId>,
    /// The height each run had when it was last drawn, by its first turn.
    pub tools_heights: HashMap<TurnId, f32>,
    /// An older page was asked for and has not arrived.
    pub paging: bool,
    /// The first update arrived.
    pub loaded: bool,
    /// How long the agent worked on each turn, in milliseconds, when Claude Code said.
    pub worked: HashMap<TurnId, u64>,
    /// His messages waiting for Claude Code to take them, oldest first.
    pub queued: Vec<String>,
    /// Bumped by every change [`Thread::items`] reads that a length does not show.
    generation: u64,
    /// The last answer of [`Thread::items`], kept while nothing it reads changed.
    cached: RefCell<Option<Cached>>,
    /// How many times [`Thread::items`] worked its answer out instead of reusing it.
    pub computed: Cell<u64>,
}

#[derive(Debug)]
struct Cached {
    key: (u64, usize, usize, usize, usize),
    items: Vec<Item>,
    heights: Vec<f32>,
}

impl Thread {
    /// How many messages (his, and the agent's with words) came after `turn`: what the pill
    /// back to the end counts while he reads further up.
    pub fn messages_after(&self, turn: TurnId) -> usize {
        self.turns
            .iter()
            .rev()
            .take_while(|v| v.id > turn)
            .filter(|v| v.harness.is_none() && !v.turn.text.trim().is_empty())
            .count()
    }

    /// A turn's drawn height, as the list measured it.
    pub fn set_height(&mut self, turn: TurnId, height: f32) {
        if self.heights.insert(turn, height) != Some(height) {
            self.generation += 1;
        }
    }

    /// A run's drawn height, by its first turn.
    pub fn set_tools_height(&mut self, first: TurnId, height: f32) {
        if self.tools_heights.insert(first, height) != Some(height) {
            self.generation += 1;
        }
    }

    /// Changes whenever a turn arrives, goes, opens or closes, or changes height.
    pub fn version(&self) -> (u64, usize, usize, usize, usize) {
        self.items_key()
    }

    fn items_key(&self) -> (u64, usize, usize, usize, usize) {
        let lengths = (self.turns.len(), self.heights.len(), self.tools_heights.len());
        (self.generation, lengths.0, lengths.1, lengths.2, self.open_tools.len())
    }

    /// Applies a follower's update, in the order it names.
    pub fn apply(&mut self, update: Update) {
        self.generation += 1;
        if update.reset {
            self.worked.clear();
        }
        for turn in &update.dropped {
            self.worked.remove(turn);
        }
        self.worked.extend(update.worked.iter().copied());
        if let Some(queued) = update.queued.clone() {
            self.queued = queued;
        }
        if update.reset {
            self.turns.clear();
            self.heights.clear();
            self.open.clear();
            self.open_steps.clear();
            self.open_previews.clear();
            self.open_code.clear();
            self.nowrap_code.clear();
            self.unfolded.clear();
            self.last_seen = None;
            self.opened_for_him = false;
            self.collapsed.clear();
            self.notice_replies.clear();
            self.open_tools.clear();
            self.tools_heights.clear();
        }
        if !update.dropped.is_empty() {
            let gone: HashSet<TurnId> = update.dropped.iter().copied().collect();
            self.turns.retain(|turn| !gone.contains(&turn.id));
            self.heights.retain(|id, _| !gone.contains(id));
        }
        if !update.prepended.is_empty() {
            self.paging = false;
            let known: HashSet<TurnId> = self.turns.iter().map(|t| t.id).collect();
            let older: Vec<View> =
                update.prepended.into_iter().filter(|v| !known.contains(&v.id)).collect();
            self.turns.splice(0..0, older);
        }
        for view in update.updated {
            if let Some(at) = self.index_of(view.id) {
                self.turns[at] = view;
            }
        }
        for view in update.appended {
            match self.index_of(view.id) {
                Some(at) => self.turns[at] = view,
                None => self.turns.push(view),
            }
        }
        if update.need.is_some() || update.reset {
            self.need = update.need;
        }
        self.at_start = update.at_start;
        self.loaded = true;
        self.fold_notice_replies();
        self.open_last();
    }

    /// Folds the agent's answer to a finished subagent or background command to its first
    /// line, so it does not push aside the conversation he is having; the notice row above it
    /// still tells him it finished.
    fn fold_notice_replies(&mut self) {
        // One pass: a stretch of agent turns answers a notice when the turn before it is one.
        let mut after_notice = false;
        let mut fold = Vec::new();
        for view in &self.turns {
            if !agent(view) {
                after_notice =
                    matches!(view.harness, Some(hangar_chat::Harness::TaskNotification(_)));
                continue;
            }
            if after_notice
                && !view.turn.text.trim().is_empty()
                && !self.notice_replies.contains(&view.id)
            {
                fold.push(view.id);
            }
        }
        for id in fold {
            self.notice_replies.insert(id);
            self.collapsed.insert(id);
            self.heights.remove(&id);
        }
    }

    /// Shows the last message whole, since it is the one he reads, and folds back the one it
    /// replaced unless he folded or opened it himself.
    fn open_last(&mut self) {
        let last = self
            .last_said()
            .map(|at| &self.turns[at])
            .filter(|t| !t.folded.is_empty())
            .map(|t| t.id);
        if last == self.last_seen {
            return;
        }
        if let Some(old) = self.last_seen
            && self.opened_for_him
            && self.unfolded.remove(&old)
        {
            self.heights.remove(&old);
        }
        self.last_seen = last;
        self.opened_for_him = last.is_some_and(|id| self.unfolded.insert(id));
        if let Some(id) = last {
            self.heights.remove(&id);
        }
    }

    pub fn index_of(&self, id: TurnId) -> Option<usize> {
        self.turns.binary_search_by_key(&id, |turn| turn.id).ok()
    }

    /// Each turn's height, measured or estimated, oldest first.
    pub fn heights(&self) -> Vec<f32> {
        self.turns
            .iter()
            .map(|turn| {
                let whole = self.unfolded.contains(&turn.id);
                self.heights.get(&turn.id).copied().unwrap_or_else(|| estimate_as(turn, whole))
            })
            .collect()
    }

    /// What the list draws, oldest first, with each one's height, measured or estimated.
    pub fn items(&self) -> (Vec<Item>, Vec<f32>) {
        let key = self.items_key();
        if let Some(cached) = self.cached.borrow().as_ref()
            && cached.key == key
        {
            return (cached.items.clone(), cached.heights.clone());
        }
        let (items, heights) = self.work_out_items();
        self.computed.set(self.computed.get() + 1);
        let answer = (items.clone(), heights.clone());
        *self.cached.borrow_mut() = Some(Cached { key, items, heights });
        answer
    }

    fn work_out_items(&self) -> (Vec<Item>, Vec<f32>) {
        let items = items(&self.turns);
        let turns = self.heights();
        let heights = items
            .iter()
            .map(|item| match *item {
                Item::Turn(at) => turns[at],
                Item::Tools { first, last, .. } => {
                    let id = self.turns[first].id;
                    self.tools_heights.get(&id).copied().unwrap_or_else(|| {
                        if self.open_tools.contains(&id) {
                            TOOLS_ROW + turns[first..=last].iter().sum::<f32>()
                        } else {
                            TOOLS_ROW
                        }
                    })
                }
            })
            .collect();
        (items, heights)
    }

    /// Opens the run of tool-only turns that holds the turn, so a search hit or a jump to it
    /// shows it.
    pub fn reveal(&mut self, turn: TurnId) {
        let Some(at) = self.index_of(turn) else { return };
        // A hit inside a folded message has to be seen, so its folds open too.
        self.collapsed.remove(&turn);
        if !self.turns[at].folded.is_empty() {
            self.unfolded.insert(turn);
        }
        self.heights.remove(&turn);
        for item in items(&self.turns) {
            if let Item::Tools { first, .. } = item
                && item.holds(at)
            {
                let id = self.turns[first].id;
                if self.open_tools.insert(id) {
                    self.tools_heights.remove(&id);
                }
            }
        }
    }

    pub fn toggle_tools(&mut self, first: TurnId) {
        if !self.open_tools.remove(&first) {
            self.open_tools.insert(first);
        }
        // The drawn height belongs to the other state now.
        self.tools_heights.remove(&first);
    }

    pub fn toggle(&mut self, id: TurnId) {
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
    }

    /// Folds a turn down to its head line, or opens it again.
    pub fn toggle_collapsed(&mut self, id: TurnId) {
        if !self.collapsed.remove(&id) {
            self.collapsed.insert(id);
        }
        self.heights.remove(&id);
    }

    /// Shows a long message whole, or its opening again.
    pub fn toggle_unfolded(&mut self, id: TurnId) {
        if self.last_seen == Some(id) {
            self.opened_for_him = false;
        }
        if !self.unfolded.remove(&id) {
            self.unfolded.insert(id);
        }
        self.heights.remove(&id);
    }

    /// "Ajustar" on a code block: its long lines wrap, or scroll sideways.
    pub fn toggle_wrap(&mut self, id: TurnId, block: usize) {
        if !self.nowrap_code.remove(&(id, block)) {
            self.nowrap_code.insert((id, block));
        }
        self.heights.remove(&id);
    }

    /// Shows a long code block whole, or its opening again.
    pub fn toggle_code(&mut self, id: TurnId, block: usize) {
        if !self.open_code.remove(&(id, block)) {
            self.open_code.insert((id, block));
        }
        self.heights.remove(&id);
    }

    /// "Plegar todo" folds every turn to its head; "Desplegar todo" opens them all.
    pub fn fold_all(&mut self, fold: bool) {
        self.collapsed.clear();
        if fold {
            let said = self.turns.iter().filter(|t| t.harness.is_none()).map(|t| t.id);
            self.collapsed.extend(said);
        }
        self.heights.clear();
    }

    /// Opens or closes an inline preview, saying whether it is open now.
    pub fn toggle_preview(&mut self, id: TurnId, step: usize) -> bool {
        if self.open_previews.remove(&(id, step)) {
            return false;
        }
        self.open_previews.insert((id, step));
        true
    }

    pub fn toggle_step(&mut self, id: TurnId, step: usize) {
        if !self.open_steps.remove(&(id, step)) {
            self.open_steps.insert((id, step));
        }
    }

    /// His message after the turn at `from` (or before it, when `forward` is false).
    pub fn user_turn(&self, from: usize, forward: bool) -> Option<usize> {
        let his = |at: &usize| {
            let view = &self.turns[*at];
            view.harness.is_none() && view.turn.speaker == Speaker::User
        };
        if forward {
            (from + 1..self.turns.len()).find(his)
        } else {
            (0..from.min(self.turns.len())).rev().find(his)
        }
    }

    /// The "📍 Estado" of the agent's last reply.
    pub fn estado(&self) -> Option<String> {
        let last = &self.turns[self.last_said()?];
        (last.turn.speaker == Speaker::Agent)
            .then(|| crate::local::estado_in(&last.turn.text))
            .flatten()
    }
}

/// The most marks the minimap draws; longer conversations share a mark between turns.
pub const MINIMAP_MARKS: usize = 120;

/// What a mark of the minimap stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarkKind {
    Plain,
    His,
    Failed,
}

/// One mark of the conversation's minimap: the first turn it stands for, how tall it is
/// against the others, and what it shows (a failure over his message over anything else).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MiniMark {
    pub turn: TurnId,
    pub weight: f32,
    pub kind: MarkKind,
}

impl Thread {
    /// The minimap of what is loaded, oldest first, at most [`MINIMAP_MARKS`] marks.
    pub fn minimap(&self) -> Vec<MiniMark> {
        let (items, heights) = self.items();
        let per = items.len().div_ceil(MINIMAP_MARKS).max(1);
        let kind_of = |at: usize| {
            let view = &self.turns[at];
            let failed = |step: &Step| matches!(step, Step::Tool(tool) if tool.failed);
            if view.turn.steps.iter().any(failed) {
                MarkKind::Failed
            } else if view.turn.speaker == Speaker::User && view.harness.is_none() {
                MarkKind::His
            } else {
                MarkKind::Plain
            }
        };
        let mut marks: Vec<MiniMark> = Vec::new();
        for (chunk, sizes) in items.chunks(per).zip(heights.chunks(per)) {
            let Some(first) = chunk.first() else { continue };
            let start = match *first {
                Item::Turn(at) | Item::Tools { first: at, .. } => at,
            };
            let kind = chunk
                .iter()
                .flat_map(|item| match *item {
                    Item::Turn(at) => at..=at,
                    Item::Tools { first, last, .. } => first..=last,
                })
                .map(kind_of)
                .max()
                .unwrap_or(MarkKind::Plain);
            let weight = sizes.iter().sum::<f32>().max(1.0);
            marks.push(MiniMark { turn: self.turns[start].id, weight, kind });
        }
        marks
    }
}

/// One row of the conversation as the list draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// The turn at this index.
    Turn(usize),
    /// The work of one agent turn, from `first` to `last` included: its tool calls, thoughts
    /// and the messages between them, drawn as one "Trabajó 1m 36s" row that opens, as T3
    /// Code's work log does. `answer` is the turn drawn under it, the reply that closed it.
    Tools { first: usize, last: usize, answer: Option<usize> },
}

impl Item {
    pub fn first(self) -> usize {
        match self {
            Item::Turn(at) => at,
            Item::Tools { first, .. } => first,
        }
    }

    pub fn holds(self, at: usize) -> bool {
        match self {
            Item::Turn(this) => this == at,
            Item::Tools { first, last, .. } => (first..=last).contains(&at),
        }
    }
}

/// A turn the model wrote, not he nor Claude Code's harness.
fn agent(view: &View) -> bool {
    view.turn.speaker == Speaker::Agent && view.harness.is_none()
}

/// Whether the agent turn at `at` belongs to its answer to a finished background task
/// rather than to something he said: the first turn before its stretch is a notice.
fn answers_notice(turns: &[View], at: usize) -> bool {
    if !agent(&turns[at]) {
        return false;
    }
    let before = turns[..at].iter().rev().find(|view| !agent(view));
    before
        .is_some_and(|view| matches!(view.harness, Some(hangar_chat::Harness::TaskNotification(_))))
}

impl Thread {
    /// The last message his conversation is about: his, or the agent's with words, leaving
    /// out harness rows and answers to finished background tasks.
    fn last_said(&self) -> Option<usize> {
        (0..self.turns.len()).rev().find(|&at| {
            let view = &self.turns[at];
            view.harness.is_none()
                && !view.turn.text.trim().is_empty()
                && !answers_notice(&self.turns, at)
        })
    }
}

/// The turns as rows. Each stretch of the agent's turns between two of his becomes its work,
/// folded into one row whenever it ran a tool or thought, and the reply that ends it with
/// text, drawn under the fold. A stretch whose last turn says nothing is still working: all
/// of it is the fold.
pub fn items(turns: &[View]) -> Vec<Item> {
    let mut out = Vec::with_capacity(turns.len());
    let mut at = 0;
    while at < turns.len() {
        if !agent(&turns[at]) {
            out.push(Item::Turn(at));
            at += 1;
            continue;
        }
        let mut end = at;
        while end + 1 < turns.len() && agent(&turns[end + 1]) {
            end += 1;
        }
        let answer = (!turns[end].turn.text.trim().is_empty()).then_some(end);
        let work = match answer {
            Some(_) if end == at => None,
            Some(_) => Some(end - 1),
            None => Some(end),
        };
        if let Some(last) = work {
            if turns[at..=last].iter().any(|view| !view.turn.steps.is_empty()) {
                out.push(Item::Tools { first: at, last, answer });
            } else {
                out.extend((at..=last).map(Item::Turn));
            }
        }
        out.extend(answer.map(Item::Turn));
        at = end + 1;
    }
    out
}

impl Thread {
    /// How long the work of a fold took, in milliseconds: Claude Code's own count when it
    /// wrote one, else from his message before it to the fold's reply, or its last turn.
    pub fn work_ms(&self, first: usize, last: usize, answer: Option<usize>) -> Option<u64> {
        let end = answer.unwrap_or(last);
        let said = (first..=end).filter_map(|at| self.turns.get(at));
        if let Some(ms) = said.clone().find_map(|view| self.worked.get(&view.id)) {
            return Some(*ms);
        }
        let start = self.work_start(first)?;
        let end = clock::parse(&self.turns.get(end)?.turn.at)?;
        u64::try_from(end - start).ok().map(|seconds| seconds * 1000)
    }

    /// When the work of a fold began, in seconds since the epoch: his message before it, or
    /// its first turn when nothing of his is loaded.
    pub fn work_start(&self, first: usize) -> Option<i64> {
        let before = first.checked_sub(1).and_then(|at| self.turns.get(at));
        let his = before.filter(|view| view.turn.speaker == Speaker::User);
        let from = his.or_else(|| self.turns.get(first))?;
        clock::parse(&from.turn.at)
    }

    /// Whether the fold is the newest thing in the conversation and Claude Code has not said
    /// how long it took, which it writes once the turn ends.
    pub fn work_open(&self, first: usize, last: usize, answer: Option<usize>) -> bool {
        let end = answer.unwrap_or(last);
        end + 1 == self.turns.len()
            && !(first..=end)
                .filter_map(|at| self.turns.get(at))
                .any(|view| self.worked.contains_key(&view.id))
    }
}

/// What the closed row of a run says: `8 herramientas · Bash ×6 · Read ×2`, the names most
/// used first, and the failures.
pub fn tools_label(turns: &[View]) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    let (mut total, mut failed) = (0, 0);
    for step in turns.iter().flat_map(|view| &view.turn.steps) {
        let Step::Tool(tool) = step else { continue };
        total += 1;
        failed += usize::from(tool.failed);
        match counts.iter_mut().find(|(name, _)| *name == tool.name) {
            Some((_, n)) => *n += 1,
            None => counts.push((tool.name.clone(), 1)),
        }
    }
    // A stable sort keeps the first used ahead among equals.
    counts.sort_by_key(|count| std::cmp::Reverse(count.1));
    let mut parts = vec![match total {
        1 => "1 herramienta".to_string(),
        n => format!("{n} herramientas"),
    }];
    parts.extend(counts.iter().take(TOOLS_NAMED).map(|(name, n)| format!("{name} ×{n}")));
    if counts.len() > TOOLS_NAMED {
        parts.push(format!("+{} más", counts.len() - TOOLS_NAMED));
    }
    match failed {
        0 => {}
        1 => parts.push("1 falló".into()),
        n => parts.push(format!("{n} fallaron")),
    }
    parts.join(" · ")
}

/// An update the window received behind an `Arc`, taken back whole: a message has to be
/// cloneable, an `Update` is not, and the window is its only holder.
pub fn owned(update: std::sync::Arc<Update>) -> Update {
    std::sync::Arc::try_unwrap(update).unwrap_or_else(|shared| Update {
        reset: shared.reset,
        dropped: shared.dropped.clone(),
        prepended: shared.prepended.clone(),
        updated: shared.updated.clone(),
        appended: shared.appended.clone(),
        need: shared.need.clone(),
        at_start: shared.at_start,
        worked: shared.worked.clone(),
        queued: shared.queued.clone(),
    })
}

/// [`estimate_as`] for a message as it first shows, folded when it folds.
#[cfg(test)]
pub fn estimate(view: &View) -> f32 {
    estimate_as(view, false)
}

/// A height for a turn never drawn: its lines of text at the column's width, all of them
/// when it is shown `whole`, only the opening when its fold is closed.
pub fn estimate_as(view: &View, whole: bool) -> f32 {
    if view.harness.is_some() {
        return HARNESS_ROW;
    }
    let lines: usize =
        view.turn.text.lines().map(|line| line.chars().count().div_ceil(LINE_CHARS).max(1)).sum();
    // A folded message shows its opening and the line that opens it.
    let lines = if view.folded.is_empty() || whole { lines } else { lines.min(FOLDED_ESTIMATE) };
    let steps = if view.steps.is_some() { 1 } else { 0 };
    let pictures = (view.pictures.len() + view.images.len()).min(1) * 8;
    TURN_CHROME + (lines + steps + pictures) as f32 * LINE_HEIGHT
}

/// Turns whose text, thinking or tool lines contain `query`, ignoring case, oldest first:
/// the same rule as `hangar_chat::Conversation::search`, over the turns loaded here.
pub fn search(turns: &[View], query: &str) -> Vec<TurnId> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let holds = |text: &str| text.to_lowercase().contains(&needle);
    turns
        .iter()
        .filter(|view| {
            holds(&view.turn.text)
                || view.turn.steps.iter().any(|step| match step {
                    Step::Thinking(thought) => holds(thought),
                    Step::Tool(tool) => holds(&tool.summary) || holds(&tool.result),
                })
        })
        .map(|view| view.id)
        .collect()
}

/// Search in the conversation: the query, its hits and which one is current.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Search {
    pub query: String,
    pub hits: Vec<TurnId>,
    pub at: usize,
}

impl Search {
    /// Runs the query again over `turns`, staying on the same hit when it is still there and
    /// starting from the newest otherwise.
    pub fn refresh(&mut self, turns: &[View]) {
        let current = self.current();
        self.hits = search(turns, &self.query);
        self.at = current
            .and_then(|id| self.hits.iter().position(|hit| *hit == id))
            .unwrap_or(self.hits.len().saturating_sub(1));
    }

    pub fn current(&self) -> Option<TurnId> {
        self.hits.get(self.at).copied()
    }

    /// Enter goes to the older hit, Shift+Enter to the newer one, wrapping.
    pub fn step(&mut self, older: bool) -> Option<TurnId> {
        if self.hits.is_empty() {
            return None;
        }
        let len = self.hits.len();
        self.at = if older { (self.at + len - 1) % len } else { (self.at + 1) % len };
        self.current()
    }

    /// "3 de 12", or "sin resultados".
    pub fn label(&self) -> String {
        match (self.query.trim().is_empty(), self.hits.len()) {
            (true, _) => String::new(),
            (false, 0) => "sin resultados".into(),
            (false, n) => format!("{} de {n}", self.at + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hangar_chat::{Conversation, Follower, Tool, Turn};

    fn view(id: TurnId, speaker: Speaker, text: &str) -> View {
        View {
            id,
            turn: Turn { speaker, at: String::new(), text: text.into(), steps: Vec::new() },
            blocks: hangar_chat::md::blocks(text),
            steps: None,
            pictures: Vec::new(),
            images: Vec::new(),
            harness: None,
            previews: Vec::new(),
            lines: text.lines().count(),
            folded: Vec::new(),
        }
    }

    fn appended(views: Vec<View>) -> Update {
        Update { appended: views, ..Update::default() }
    }

    #[test]
    fn updates_add_redraw_and_drop_turns_by_id() {
        let mut thread = Thread::default();
        thread.apply(Update { reset: true, ..appended(vec![view(10, Speaker::User, "hola")]) });
        thread.apply(appended(vec![view(20, Speaker::Agent, "uno")]));
        thread.heights.insert(10, 80.0);
        thread.apply(Update {
            updated: vec![view(20, Speaker::Agent, "uno dos")],
            ..Update::default()
        });
        assert_eq!(thread.turns.iter().map(|t| t.id).collect::<Vec<_>>(), [10, 20]);
        assert_eq!(thread.turns[1].turn.text, "uno dos");
        thread.paging = true;
        thread.apply(Update {
            prepended: vec![view(1, Speaker::User, "antes"), view(10, Speaker::User, "dup")],
            at_start: true,
            ..Update::default()
        });
        assert!(!thread.paging && thread.at_start);
        assert_eq!(thread.turns.iter().map(|t| t.id).collect::<Vec<_>>(), [1, 10, 20]);
        assert_eq!(thread.turns[1].turn.text, "hola", "a prepended duplicate is not added");
        thread.apply(Update { dropped: vec![1, 10], ..Update::default() });
        assert_eq!(thread.turns.len(), 1);
        assert!(thread.heights.is_empty(), "a dropped turn forgets its height");
        thread.apply(Update { reset: true, ..appended(vec![view(5, Speaker::Agent, "x")]) });
        assert_eq!(thread.turns.len(), 1);
    }

    #[test]
    fn a_followed_transcript_maps_to_the_same_turns() {
        let dir = std::env::temp_dir().join(format!("hangar-next-thread-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        let lines = [
            r#"{"type":"user","timestamp":"t1","message":{"role":"user","content":"hola"}}"#,
            r#"{"type":"assistant","timestamp":"t2","message":{"role":"assistant","content":[{"type":"tool_use","id":"a","name":"Bash","input":{"command":"ls"}}]}}"#,
            r#"{"type":"user","timestamp":"t3","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"a","content":"src"}]}}"#,
            r#"{"type":"assistant","timestamp":"t4","message":{"role":"assistant","content":[{"type":"text","text":"listo\n\n📍 Estado: probado\n⏭️ Te necesito para: nada, sigo solo"}]}}"#,
        ];
        std::fs::write(&path, format!("{}\n{}\n", lines[0], lines[1])).unwrap();
        let (mut follower, first) = Follower::open(&path, &dir, 80, 400).unwrap();
        let mut thread = Thread::default();
        thread.apply(first);
        let waiting = thread.turns.last().and_then(|t| t.steps.clone()).unwrap();
        assert_eq!(waiting.waiting, 1);
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        use std::io::Write;
        writeln!(file, "{}\n{}", lines[2], lines[3]).unwrap();
        drop(file);
        thread.apply(follower.poll().unwrap());
        let whole = Conversation::parse(&std::fs::read_to_string(&path).unwrap());
        let ids: Vec<TurnId> = whole.entries().iter().map(|e| e.id).collect();
        assert_eq!(thread.turns.iter().map(|t| t.id).collect::<Vec<_>>(), ids);
        assert_eq!(thread.need, Some(Need::Nothing));
        assert_eq!(thread.estado().as_deref(), Some("probado"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn steps_open_and_close_one_at_a_time() {
        let mut thread = Thread::default();
        thread.toggle(7);
        thread.toggle_step(7, 2);
        assert!(thread.open.contains(&7) && thread.open_steps.contains(&(7, 2)));
        thread.toggle(7);
        thread.toggle_step(7, 2);
        assert!(thread.open.is_empty() && thread.open_steps.is_empty());
    }

    #[test]
    fn jumping_stops_only_at_his_messages() {
        let mut thread = Thread::default();
        thread.apply(appended(vec![
            view(1, Speaker::User, "a"),
            view(2, Speaker::Agent, "b"),
            view(3, Speaker::Agent, "c"),
            view(4, Speaker::User, "d"),
        ]));
        assert_eq!(thread.user_turn(0, true), Some(3));
        assert_eq!(thread.user_turn(3, true), None);
        assert_eq!(thread.user_turn(2, false), Some(0));
        assert_eq!(thread.user_turn(0, false), None);
    }

    #[test]
    fn search_finds_text_and_tool_lines_and_walks_the_hits() {
        let mut tool = view(3, Speaker::Agent, "corrí los tests");
        tool.turn.steps = vec![Step::Tool(Tool {
            name: "Bash".into(),
            summary: "Bash(cargo test)".into(),
            result: "test result: ok".into(),
            ..Tool::default()
        })];
        let turns = vec![
            view(1, Speaker::User, "agregá un Test"),
            view(2, Speaker::Agent, "nada que ver"),
            tool,
        ];
        let mut search = Search { query: "TEST".into(), ..Search::default() };
        search.refresh(&turns);
        assert_eq!(search.hits, [1, 3]);
        assert_eq!(search.current(), Some(3), "it starts at the newest hit");
        assert_eq!(search.label(), "2 de 2");
        assert_eq!(search.step(true), Some(1));
        assert_eq!(search.step(true), Some(3), "it wraps");
        assert_eq!(search.step(false), Some(1));
        search.refresh(&turns);
        assert_eq!(search.current(), Some(1), "a refresh stays on the same hit");
        search.query = "zzz".into();
        search.refresh(&turns);
        assert_eq!((search.current(), search.label().as_str()), (None, "sin resultados"));
    }

    fn tools(id: TurnId, names: &[(&str, bool)]) -> View {
        let mut turn = view(id, Speaker::Agent, "");
        turn.turn.steps = names
            .iter()
            .map(|(name, failed)| {
                Step::Tool(Tool { name: (*name).into(), failed: *failed, ..Tool::default() })
            })
            .collect();
        turn
    }

    #[test]
    fn the_work_of_each_agent_turn_folds_into_one_row_above_its_reply() {
        let mut thinking = view(5, Speaker::Agent, "");
        thinking.turn.steps = vec![Step::Thinking("hmm".into())];
        let turns = vec![
            view(1, Speaker::User, "corré los tests"),
            tools(2, &[("Bash", false)]),
            tools(3, &[("Bash", false), ("Read", false)]),
            view(4, Speaker::Agent, "Ahora miro el fallo."),
            thinking,
            view(6, Speaker::Agent, "listo"),
            view(7, Speaker::User, "gracias"),
            view(8, Speaker::Agent, "de nada"),
            view(9, Speaker::User, "y clippy?"),
            tools(10, &[("Bash", false)]),
            tools(11, &[("Grep", false)]),
        ];
        assert_eq!(
            items(&turns),
            [
                Item::Turn(0),
                Item::Tools { first: 1, last: 4, answer: Some(5) },
                Item::Turn(5),
                Item::Turn(6),
                Item::Turn(7),
                Item::Turn(8),
                Item::Tools { first: 9, last: 10, answer: None },
            ],
            "tools, thoughts and the messages between them fold; the reply stays out, a turn              with no work has no fold, and one still running is all fold"
        );
        let said = vec![
            view(1, Speaker::User, "a"),
            view(2, Speaker::Agent, "b"),
            view(3, Speaker::Agent, "c"),
        ];
        assert_eq!(
            items(&said),
            [Item::Turn(0), Item::Turn(1), Item::Turn(2)],
            "messages with no tool or thought between them stay as they are"
        );
        assert_eq!(tools_label(&turns[1..=2]), "3 herramientas · Bash ×2 · Read ×1");
        let many: Vec<View> = (0..8).map(|n| tools(n, &[("Bash", false)])).collect();
        assert_eq!(tools_label(&many), "8 herramientas · Bash ×8");
        let names = [("A", false), ("B", true), ("C", false), ("D", false)];
        assert_eq!(
            tools_label(&[tools(1, &names)]),
            "4 herramientas · A ×1 · B ×1 · C ×1 · +1 más · 1 falló"
        );
        let fold = Item::Tools { first: 1, last: 4, answer: Some(5) };
        assert!(fold.holds(2) && !fold.holds(5) && !Item::Turn(4).holds(3));
    }

    fn at(mut view: View, at: &str) -> View {
        view.turn.at = at.into();
        view
    }

    #[test]
    fn a_fold_takes_claude_codes_count_or_the_time_from_his_message_and_is_open_until_then() {
        let mut thread = Thread::default();
        thread.apply(appended(vec![
            at(view(1, Speaker::User, "corré"), "2026-11-28T14:00:00Z"),
            at(tools(2, &[("Bash", false)]), "2026-11-28T14:00:04Z"),
            at(view(3, Speaker::Agent, "listo"), "2026-11-28T14:01:36Z"),
        ]));
        assert_eq!(thread.work_ms(1, 1, Some(2)), Some(96_000), "from his message to the reply");
        assert!(thread.work_open(1, 1, Some(2)), "nothing says the turn ended");
        thread.worked.insert(3, 245_000);
        assert_eq!(thread.work_ms(1, 1, Some(2)), Some(245_000), "Claude Code's count wins");
        assert!(!thread.work_open(1, 1, Some(2)));
        assert_eq!(thread.work_start(1), clock::parse("2026-11-28T14:00:00Z"));
        thread.apply(appended(vec![view(4, Speaker::User, "otra")]));
        thread.worked.clear();
        assert!(!thread.work_open(1, 1, Some(2)), "something came after it");
        let mut bare = Thread::default();
        bare.apply(appended(vec![tools(1, &[("Bash", false)])]));
        assert_eq!(bare.work_ms(0, 0, None), None, "no times, no duration");
    }

    #[test]
    fn a_run_is_one_row_tall_until_opened_and_a_hit_inside_opens_it() {
        let mut thread = Thread::default();
        thread.apply(appended(vec![
            view(1, Speaker::User, "hola"),
            tools(2, &[("Bash", false)]),
            tools(3, &[("Bash", false)]),
        ]));
        let (items, heights) = thread.items();
        assert_eq!(items.len(), 2);
        assert_eq!(heights[1], TOOLS_ROW);
        thread.reveal(3);
        assert!(thread.open_tools.contains(&2), "the run is known by its first turn");
        let (_, heights) = thread.items();
        assert!(heights[1] > TOOLS_ROW, "open, it is as tall as its turns");
        thread.tools_heights.insert(2, 300.0);
        assert_eq!(thread.items().1[1], 300.0, "a measured run keeps its height");
        thread.toggle_tools(2);
        assert_eq!(thread.items().1[1], TOOLS_ROW, "closed again, the old height is gone");
    }

    #[test]
    fn the_minimap_marks_his_messages_and_failures_and_stays_bounded() {
        let mut thread = Thread::default();
        thread.apply(appended(vec![
            view(1, Speaker::User, "hola"),
            view(2, Speaker::Agent, "respuesta"),
            tools(3, &[("Bash", true)]),
        ]));
        let marks = thread.minimap();
        let kinds: Vec<MarkKind> = marks.iter().map(|m| m.kind).collect();
        assert_eq!(kinds, [MarkKind::His, MarkKind::Failed], "the work and its failure, one mark");
        assert_eq!(marks[1].turn, 2, "a mark jumps to its first turn");

        let many: Vec<View> = (1..=500).map(|n| view(n, Speaker::Agent, "x")).collect();
        let mut long = Thread::default();
        long.apply(appended(many));
        assert!(long.minimap().len() <= MINIMAP_MARKS, "a long conversation shares marks");
    }

    #[test]
    fn the_rows_are_worked_out_once_until_something_they_read_changes() {
        let mut thread = Thread::default();
        thread.apply(appended(vec![view(1, Speaker::User, "hola"), view(2, Speaker::Agent, "y")]));
        let first = thread.items();
        assert_eq!(thread.items(), first);
        assert_eq!(thread.computed.get(), 1, "a second frame reuses the first answer");
        thread.set_height(1, 40.0);
        thread.set_height(1, 55.0);
        assert_eq!(thread.items().1[0], 55.0, "a new measure is read");
        assert_eq!(thread.computed.get(), 2);
        thread.set_height(1, 55.0);
        let _ = thread.items();
        assert_eq!(thread.computed.get(), 2, "the same measure again changes nothing");
        thread.apply(appended(vec![view(3, Speaker::User, "otra")]));
        assert_eq!(thread.items().0.len(), 3, "an update is read");
    }

    #[test]
    fn folds_survive_polls_and_a_search_hit_opens_them() {
        let mut long = view(2, Speaker::Agent, "x");
        long.folded = hangar_chat::md::blocks("x");
        let mut thread = Thread::default();
        thread.apply(appended(vec![view(1, Speaker::User, "hola"), long.clone()]));
        thread.toggle_collapsed(1);
        thread.apply(Update { updated: vec![long], ..Update::default() });
        assert!(thread.collapsed.contains(&1), "a poll does not reopen what he folded");
        thread.reveal(2);
        assert!(thread.unfolded.contains(&2), "a hit shows the whole message");
        thread.collapsed.insert(2);
        thread.reveal(2);
        assert!(!thread.collapsed.contains(&2));
        thread.fold_all(true);
        assert_eq!(thread.collapsed.len(), 2);
        thread.fold_all(false);
        assert!(thread.collapsed.is_empty());
    }

    #[test]
    fn the_last_message_opens_whole_and_folds_back_when_a_newer_one_arrives() {
        let long = |id| {
            let mut v = view(id, Speaker::Agent, "x");
            v.folded = hangar_chat::md::blocks("x");
            v
        };
        let mut thread = Thread::default();
        thread.apply(appended(vec![long(1), long(2)]));
        assert!(thread.unfolded.contains(&2), "the last message shows whole");
        assert!(!thread.unfolded.contains(&1), "an older one keeps its fold");

        thread.toggle_unfolded(2);
        thread.apply(Update { updated: vec![long(2)], ..Update::default() });
        assert!(!thread.unfolded.contains(&2), "a poll does not reopen what he folded");

        thread.toggle_unfolded(2);
        let mut row = view(4, Speaker::User, "<task-notification>x</task-notification>");
        row.harness = Some(hangar_chat::Harness::Interrupted);
        thread.apply(appended(vec![long(3), row]));
        assert!(thread.unfolded.contains(&3), "a harness row after it is not a message");
        assert!(thread.unfolded.contains(&2), "what he opened himself stays open");

        thread.apply(appended(vec![long(5)]));
        assert!(!thread.unfolded.contains(&3), "the one opened for him folds back");
        assert!(thread.unfolded.contains(&5));
    }

    #[test]
    fn a_notification_after_the_reply_keeps_its_estado_and_is_not_his_message() {
        let mut row = view(3, Speaker::User, "<task-notification>x</task-notification>");
        row.harness = Some(hangar_chat::Harness::Interrupted);
        let mut thread = Thread::default();
        thread.apply(appended(vec![
            view(1, Speaker::User, "hola"),
            view(
                2,
                Speaker::Agent,
                "listo

📍 Estado: probado",
            ),
            row,
        ]));
        assert_eq!(thread.estado().as_deref(), Some("probado"));
        assert_eq!(thread.user_turn(0, true), None, "the row is not a stop for Alt+↓");
        assert_eq!(estimate(&thread.turns[2]), HARNESS_ROW);
    }

    fn notice(id: TurnId) -> View {
        let said = "<task-notification>\n<task-id>a1</task-id>\n<status>completed</status>\n<summary>Agent \"Build the page\" completed</summary>\n</task-notification>";
        let mut row = view(id, Speaker::User, said);
        row.harness = hangar_chat::harness::classify(said, false);
        row
    }

    fn long(id: TurnId, said: &str) -> View {
        let mut v = view(id, Speaker::Agent, said);
        v.folded = hangar_chat::md::blocks(said);
        v
    }

    #[test]
    fn the_reply_to_a_finished_task_shows_folded_to_one_line() {
        let mut thread = Thread::default();
        thread.apply(appended(vec![
            view(1, Speaker::User, "hacé la página"),
            view(2, Speaker::Agent, "lanzado\n\n📍 Estado: armando la página"),
            notice(3),
        ]));
        thread.apply(appended(vec![view(4, Speaker::Agent, "Página lista: https://x")]));
        assert!(thread.collapsed.contains(&4), "the reply to the notice folds to its line");
        assert!(!thread.collapsed.contains(&2), "his conversation stays as it was");

        thread.toggle_collapsed(4);
        thread.apply(Update {
            updated: vec![view(4, Speaker::Agent, "Página lista: https://x")],
            ..Update::default()
        });
        assert!(!thread.collapsed.contains(&4), "what he opened himself stays open");

        thread.apply(appended(vec![
            view(5, Speaker::User, "gracias"),
            view(6, Speaker::Agent, "de nada"),
        ]));
        assert!(!thread.collapsed.contains(&6), "a reply to him is not folded");
    }

    #[test]
    fn a_reply_to_a_finished_task_keeps_the_estado_and_the_open_message() {
        let mut thread = Thread::default();
        thread.apply(appended(vec![
            view(1, Speaker::User, "explicame"),
            long(2, "larga\n\n📍 Estado: explicado"),
        ]));
        assert!(thread.unfolded.contains(&2));
        thread.apply(appended(vec![notice(3), long(4, "listo\n\n📍 Estado: página lista")]));
        assert_eq!(thread.estado().as_deref(), Some("explicado"));
        assert!(thread.unfolded.contains(&2), "the message he reads stays open");
        assert!(!thread.unfolded.contains(&4));
    }

    #[test]
    fn an_opened_fold_is_estimated_whole() {
        let mut long = view(
            1,
            Speaker::Agent,
            &"línea
"
            .repeat(117),
        );
        long.folded = long.blocks.clone();
        assert!(estimate_as(&long, true) > estimate(&long) + 1000.0);
    }

    #[test]
    fn an_unmeasured_turn_gets_an_estimate_by_its_lines() {
        let short = estimate(&view(1, Speaker::User, "hola"));
        let long = estimate(&view(2, Speaker::Agent, &"x".repeat(450)));
        assert_eq!(short, TURN_CHROME + LINE_HEIGHT);
        assert_eq!(long, TURN_CHROME + 5.0 * LINE_HEIGHT);
        let mut thread = Thread::default();
        thread.apply(appended(vec![view(1, Speaker::User, "hola")]));
        assert_eq!(thread.heights(), [short]);
        thread.heights.insert(1, 33.0);
        assert_eq!(thread.heights(), [33.0]);
    }
}
