//! A conversation built line by line, as the transcript grows and as older pages arrive.
//!
//! It produces the same turns as `hangar_core::chat::parse`, which the tests check line for
//! line, with three differences that are what make it fast:
//!
//! - Lines whose `type` is not `user` or `assistant` (request blobs, snapshots, modes, a
//!   quarter of the bytes of a long transcript) are skipped before any JSON is parsed.
//! - A line is parsed into borrowed fields, so a pasted screenshot's base64 or a tool's whole
//!   file of input is stepped over instead of copied into a `serde_json::Value`.
//! - Every turn keeps the offset of its line as its id, so an update says which turns are new
//!   and which changed instead of handing back a list that has to be compared again.

use crate::harness::{self, Harness, TaskNote};
use crate::preview::{self, Preview};
use crate::reader::Line;
use hangar_core::chat::{self, Need, Speaker, Step, Tool, Turn};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::borrow::Cow;
use std::collections::HashMap;

/// What identifies a turn: the offset of the transcript line it came from.
pub type TurnId = u64;

// These mirror the private limits of `hangar_core::chat`, which the parity tests hold equal.
const ARGUMENT_WIDTH: usize = 48;
const ARGUMENT_FIELDS: [&str; 6] =
    ["command", "file_path", "path", "pattern", "description", "prompt"];
const THINKING_CHARS: usize = 2_000;
const INPUT_CHARS: usize = 800;
const RESULT_CHARS: usize = 1_200;

/// An image pasted into a message or returned by a tool, kept as a place to load it from.
///
/// The bytes stay in the file: a client that wants the picture reads the line at `line` again
/// when the turn is on screen, so a conversation full of screenshots costs nothing to follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub line: u64,
    pub media_type: String,
    /// Length of the base64 text, about four thirds of the picture's size.
    pub encoded_len: usize,
}

/// One turn with its id and the images it carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: TurnId,
    pub turn: Turn,
    pub images: Vec<Image>,
    /// Set when Claude Code's harness wrote the line, not he or the model: the turn's text is
    /// then the raw line and a client draws this instead.
    pub harness: Option<Harness>,
    /// Inline previews of this turn's tool calls, by step: what an edit changed, what a read
    /// showed.
    pub previews: Vec<(usize, Preview)>,
    /// How long the agent worked on the turn this one closes, from Claude Code's
    /// `turn_duration` line after it.
    pub worked_ms: Option<u64>,
}

impl Entry {
    /// Whether he or the model said it, which is what the phone and the parity tests see.
    pub fn said(&self) -> bool {
        self.harness.is_none()
    }
}

/// Which turns an ingest touched, so a client redraws only those.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// New turns at the front, older than everything shown.
    pub prepended: usize,
    /// New turns at the end.
    pub appended: usize,
    /// Turns already shown that changed, because a tool's answer arrived.
    pub updated: Vec<TurnId>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.prepended == 0 && self.appended == 0 && self.updated.is_empty()
    }
}

#[derive(Default)]
pub struct Conversation {
    /// Oldest first, ordered by id.
    entries: Vec<Entry>,
    /// Each tool call by its `tool_use_id`: the turn and step it lives in.
    asked: HashMap<String, (TurnId, usize)>,
    /// Answers whose call is older than what is loaded, kept for when that page arrives.
    orphans: HashMap<String, Answer>,
    /// A subagent's transcript marks every line as a sidechain; its turns are kept.
    sidechains: bool,
    /// Messages he sent while the agent worked that Claude Code has not taken yet, oldest
    /// first, from its `queue-operation` lines.
    queued: Vec<String>,
}

#[derive(Clone, Debug)]
struct Answer {
    result: String,
    failed: bool,
    images: Vec<Image>,
    preview: Option<Preview>,
}

impl Conversation {
    pub fn new() -> Conversation {
        Conversation::default()
    }

    /// A conversation read from a subagent's own transcript, where every line is a sidechain.
    pub fn subagent() -> Conversation {
        Conversation { sidechains: true, ..Conversation::default() }
    }

    /// The tool calls that started a subagent, by turn: what links a turn to its
    /// [`crate::tasks::Subagent`] through `tool_use_id`.
    pub fn agent_calls(&self) -> Vec<(TurnId, String)> {
        let mut calls = Vec::new();
        for entry in &self.entries {
            for step in &entry.turn.steps {
                if let Step::Tool(tool) = step
                    && matches!(tool.name.as_str(), "Agent" | "Task")
                    && !tool.id.is_empty()
                {
                    calls.push((entry.id, tool.id.clone()));
                }
            }
        }
        calls
    }

    /// Turns read from a string of transcript lines, as `chat::parse` would give them.
    pub fn parse(jsonl: &str) -> Conversation {
        // Batches keep a whole transcript from being copied into lines all at once.
        const BATCH: usize = 256;
        let mut conversation = Conversation::new();
        let mut offset = 0u64;
        let mut lines: Vec<Line> = Vec::with_capacity(BATCH);
        for raw in jsonl.split_inclusive('\n') {
            lines.push(Line { offset, text: raw.trim_end_matches(['\n', '\r']).to_string() });
            offset += raw.len() as u64;
            if lines.len() == BATCH {
                conversation.append(&lines);
                lines.clear();
            }
        }
        conversation.append(&lines);
        conversation
    }

    /// Messages waiting for Claude Code to take them, oldest first.
    pub fn queued(&self) -> &[String] {
        &self.queued
    }

    /// One `queue-operation`: `enqueue` adds, `dequeue` takes the oldest, `remove` drops the
    /// one with that text (or the oldest), `popAll` empties the queue.
    fn queue(&mut self, operation: &str, content: String) {
        match operation {
            "enqueue" if !content.trim().is_empty() => self.queued.push(content),
            "dequeue" if !self.queued.is_empty() => {
                self.queued.remove(0);
            }
            "remove" => match self.queued.iter().position(|q| *q == content) {
                Some(at) => {
                    self.queued.remove(at);
                }
                None if !self.queued.is_empty() => {
                    self.queued.remove(0);
                }
                None => {}
            },
            "popAll" => self.queued.clear(),
            _ => {}
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, id: TurnId) -> Option<&Entry> {
        let at = self.entries.binary_search_by_key(&id, |entry| entry.id).ok()?;
        self.entries.get(at)
    }

    /// The turns he and the model said, oldest first: harness rows left out, as
    /// `chat::parse` leaves them out.
    pub fn turns(&self) -> Vec<Turn> {
        self.entries.iter().filter(|entry| entry.said()).map(|entry| entry.turn.clone()).collect()
    }

    /// The task notifications loaded, oldest first: what says a background task ended.
    pub fn task_notes(&self) -> impl Iterator<Item = &TaskNote> {
        self.entries.iter().filter_map(|entry| match &entry.harness {
            Some(Harness::TaskNotification(note)) => Some(note),
            _ => None,
        })
    }

    /// Lines appended to the transcript.
    pub fn append(&mut self, lines: &[Line]) -> Change {
        let before = self.entries.len();
        let mut updated: Vec<TurnId> = Vec::new();
        for line in lines {
            let Some(parsed) = parse_line(line, self.sidechains) else { continue };
            if let Some((operation, content)) = parsed.queue {
                self.queue(&operation, content);
            }
            if let Some(ms) = parsed.worked
                && let Some(at) =
                    self.entries.iter().rposition(|e| e.turn.speaker == Speaker::Agent)
            {
                self.entries[at].worked_ms = Some(ms);
                let turn = self.entries[at].id;
                if at < before && !updated.contains(&turn) {
                    updated.push(turn);
                }
            }
            for (id, answer) in parsed.answers {
                match self.file(&id, answer.clone()) {
                    Some(turn) if turn_is_older(turn, &self.entries, before) => {
                        if !updated.contains(&turn) {
                            updated.push(turn);
                        }
                    }
                    Some(_) => {}
                    None => {
                        self.orphans.insert(id, answer);
                    }
                }
            }
            if let Some(entry) = parsed.entry {
                if self.entries.last().is_some_and(|last| last.id >= entry.id) {
                    continue;
                }
                self.remember_calls(&entry);
                self.entries.push(entry);
            }
        }
        Change { prepended: 0, appended: self.entries.len() - before, updated }
    }

    /// A page of lines older than everything loaded, oldest first.
    pub fn prepend(&mut self, lines: &[Line]) -> Change {
        let first = self.entries.first().map(|entry| entry.id);
        let mut older = Conversation { sidechains: self.sidechains, ..Conversation::default() };
        for line in lines.iter().filter(|line| first.is_none_or(|first| line.offset < first)) {
            let Some(parsed) = parse_line(line, self.sidechains) else { continue };
            if let Some(ms) = parsed.worked
                && let Some(last) =
                    older.entries.iter_mut().rev().find(|e| e.turn.speaker == Speaker::Agent)
            {
                last.worked_ms = Some(ms);
            }
            for (id, answer) in parsed.answers {
                if older.file(&id, answer.clone()).is_none() {
                    // Its call is older still: the next page may hold it.
                    older.orphans.insert(id, answer);
                }
            }
            if let Some(entry) = parsed.entry {
                older.remember_calls(&entry);
                older.entries.push(entry);
            }
        }
        // Answers that arrived before their calls were loaded find them now.
        let waiting: Vec<String> =
            self.orphans.keys().filter(|id| older.asked.contains_key(*id)).cloned().collect();
        for id in waiting {
            if let Some(answer) = self.orphans.remove(&id) {
                older.file(&id, answer);
            }
        }
        let prepended = older.entries.len();
        older.entries.append(&mut self.entries);
        self.entries = older.entries;
        self.asked.extend(older.asked);
        self.orphans.extend(older.orphans);
        Change { prepended, appended: 0, updated: Vec::new() }
    }

    /// Drops all but the newest `keep` turns, returning the ids that went.
    ///
    /// A session followed for a day grows without end; the view keeps a window of it and
    /// pages back in what it dropped when he scrolls up.
    pub fn trim_front(&mut self, keep: usize) -> Vec<TurnId> {
        let drop = self.entries.len().saturating_sub(keep);
        let gone: Vec<TurnId> = self.entries.drain(..drop).map(|entry| entry.id).collect();
        if !gone.is_empty() {
            let first = self.entries.first().map_or(u64::MAX, |entry| entry.id);
            self.asked.retain(|_, (turn, _)| *turn >= first);
        }
        gone
    }

    /// What the last thing said asks of him, by the footer rules of `chat::last_need`.
    pub fn need(&self) -> Option<Need> {
        let last = self
            .entries
            .iter()
            .rev()
            .find(|entry| entry.said() && !entry.turn.text.trim().is_empty())?;
        chat::last_need(std::slice::from_ref(&last.turn))
    }

    /// The turns he wrote, oldest first: what jumping between his messages stops at.
    pub fn user_turns(&self) -> Vec<TurnId> {
        self.entries
            .iter()
            .filter(|entry| entry.said() && entry.turn.speaker == Speaker::User)
            .map(|entry| entry.id)
            .collect()
    }

    /// His next message after `from`, or `None` at the end.
    pub fn next_user_turn(&self, from: TurnId) -> Option<TurnId> {
        self.user_turns().into_iter().find(|id| *id > from)
    }

    /// His message before `from`, or `None` when it is the first one loaded.
    pub fn previous_user_turn(&self, from: TurnId) -> Option<TurnId> {
        self.user_turns().into_iter().rev().find(|id| *id < from)
    }

    /// Turns whose text, thinking or tool lines contain `query`, ignoring case, oldest first.
    pub fn search(&self, query: &str) -> Vec<TurnId> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        let holds = |text: &str| text.to_lowercase().contains(&needle);
        self.entries
            .iter()
            .filter(|entry| {
                holds(&entry.turn.text)
                    || entry.turn.steps.iter().any(|step| match step {
                        Step::Thinking(thought) => holds(thought),
                        Step::Tool(tool) => holds(&tool.summary) || holds(&tool.result),
                    })
            })
            .map(|entry| entry.id)
            .collect()
    }

    fn remember_calls(&mut self, entry: &Entry) {
        for (at, step) in entry.turn.steps.iter().enumerate() {
            if let Step::Tool(tool) = step
                && !tool.id.is_empty()
            {
                self.asked.insert(tool.id.clone(), (entry.id, at));
            }
        }
    }

    /// Puts an answer on its call, returning the turn it landed in.
    fn file(&mut self, id: &str, answer: Answer) -> Option<TurnId> {
        let &(turn, step) = self.asked.get(id)?;
        let at = self.entries.binary_search_by_key(&turn, |entry| entry.id).ok()?;
        let entry = self.entries.get_mut(at)?;
        let Some(Step::Tool(tool)) = entry.turn.steps.get_mut(step) else { return None };
        tool.result = answer.result;
        tool.failed = answer.failed;
        entry.images.extend(answer.images);
        if let Some(preview) = answer.preview {
            entry.previews.retain(|(at, _)| *at != step);
            entry.previews.push((step, preview));
        }
        Some(turn)
    }
}

/// Whether a turn was already in the conversation before this ingest began.
fn turn_is_older(turn: TurnId, entries: &[Entry], before: usize) -> bool {
    entries.get(..before).is_some_and(|old| old.last().is_some_and(|last| turn <= last.id))
}

/// What one line holds: answers to earlier calls, and maybe a turn.
#[derive(Default)]
struct Parsed {
    answers: Vec<(String, Answer)>,
    entry: Option<Entry>,
    /// A `turn_duration` line: how long the turn it closes took.
    worked: Option<u64>,
    /// A `queue-operation` line: the operation and its text.
    queue: Option<(String, String)>,
}

#[derive(Deserialize)]
struct RawEntry<'a> {
    #[serde(rename = "type", borrow, default)]
    kind: Option<Cow<'a, str>>,
    #[serde(rename = "isSidechain", default)]
    sidechain: Option<bool>,
    #[serde(rename = "isMeta", default)]
    meta: Option<bool>,
    #[serde(borrow, default)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    message: Option<RawMessage<'a>>,
    #[serde(borrow, default)]
    subtype: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    origin: Option<RawOrigin<'a>>,
    #[serde(rename = "compactMetadata", default)]
    compact: Option<RawCompact>,
    #[serde(rename = "toolUseResult", borrow, default)]
    tool_use_result: Option<&'a RawValue>,
    #[serde(rename = "durationMs", default)]
    duration_ms: Option<u64>,
    #[serde(borrow, default)]
    operation: Option<Cow<'a, str>>,
    /// A queue operation's text; a message keeps its own under `message`.
    #[serde(borrow, default)]
    content: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct RawOrigin<'a> {
    #[serde(borrow, default)]
    kind: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
struct RawCompact {
    #[serde(rename = "preTokens", default)]
    pre: Option<u64>,
    #[serde(rename = "postTokens", default)]
    post: Option<u64>,
}

#[derive(Deserialize)]
struct RawMessage<'a> {
    #[serde(borrow, default)]
    content: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct RawBlock<'a> {
    #[serde(rename = "type", borrow, default)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    text: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    thinking: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    name: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    input: Option<&'a RawValue>,
    #[serde(borrow, default)]
    tool_use_id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    content: Option<&'a RawValue>,
    #[serde(default)]
    is_error: Option<bool>,
    #[serde(borrow, default)]
    source: Option<RawSource<'a>>,
}

#[derive(Deserialize)]
struct RawSource<'a> {
    #[serde(borrow, default)]
    media_type: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    data: Option<&'a RawValue>,
}

/// Whether a line can be skipped unparsed: a top-level `type` first, not a message, and no
/// tool answer inside.
///
/// Request blobs echo the tool answers they sent, and `chat::parse` files that copy over the
/// one from the message line, so a blob holding an answer is still read.
fn is_bookkeeping(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("{\"type\":\"") else { return false };
    !(rest.starts_with("user\"") || rest.starts_with("assistant\""))
        && !text.contains("\"tool_result\"")
        && !(rest.starts_with("system\"")
            && (text.contains(COMPACT_BOUNDARY) || text.contains(TURN_DURATION)))
        && !rest.starts_with("queue-operation\"")
}

/// What marks the line that says how long a turn took.
const TURN_DURATION: &str = "\"subtype\":\"turn_duration\"";

/// What marks the system line a compaction writes, the one system line a client draws.
const COMPACT_BOUNDARY: &str = "\"subtype\":\"compact_boundary\"";

fn parse_line(line: &Line, sidechains: bool) -> Option<Parsed> {
    if is_bookkeeping(&line.text) {
        return None;
    }
    let Ok(raw) = serde_json::from_str::<RawEntry>(&line.text) else {
        // A shape the typed reader does not know still gets the reference reading.
        return fallback(line);
    };
    match (raw.kind.as_deref(), raw.subtype.as_deref()) {
        (Some("system"), Some("turn_duration")) => {
            return Some(Parsed { worked: raw.duration_ms, ..Parsed::default() });
        }
        (Some("queue-operation"), _) => {
            let content = raw.content.and_then(|c| serde_json::from_str::<String>(c.get()).ok());
            let operation = raw.operation.as_deref().unwrap_or_default().to_string();
            let queue = Some((operation, content.unwrap_or_default()));
            return Some(Parsed { queue, ..Parsed::default() });
        }
        _ => {}
    }
    let blocks = raw.message.as_ref().and_then(|message| message.content).map(content_of);
    let mut answers = Vec::new();
    // Only a line answering one call says which call its `toolUseResult` belongs to.
    let single = matches!(&blocks, Some(Content::Blocks(b)) if b.iter().filter(|b| b.kind.as_deref() == Some("tool_result")).count() == 1);
    let preview =
        raw.tool_use_result.filter(|_| single).and_then(|r| preview::of_result(r, line.offset));
    if let Some(Content::Blocks(blocks)) = &blocks {
        for block in blocks.iter().filter(|block| block.kind.as_deref() == Some("tool_result")) {
            let Some(id) = block.tool_use_id.as_deref() else { continue };
            let (said, images) = answer_of(block.content, line.offset);
            answers.push((
                id.to_string(),
                Answer {
                    result: clip(&said, RESULT_CHARS),
                    failed: block.is_error == Some(true),
                    images,
                    preview: preview.clone(),
                },
            ));
        }
    }
    let entry = entry_of(&raw, blocks, line.offset, sidechains);
    Some(Parsed { answers, entry, ..Parsed::default() })
}

/// The turn of a line the typed reader rejected, read by `chat::parse` itself.
fn fallback(line: &Line) -> Option<Parsed> {
    let turn = chat::parse(&line.text).pop();
    Some(Parsed {
        answers: Vec::new(),
        entry: turn.map(|turn| Entry {
            id: line.offset,
            turn,
            images: Vec::new(),
            harness: None,
            previews: Vec::new(),
            worked_ms: None,
        }),
        ..Parsed::default()
    })
}

enum Content<'a> {
    Text(String),
    Blocks(Vec<RawBlock<'a>>),
    Other,
}

fn content_of(raw: &RawValue) -> Content<'_> {
    let text = raw.get();
    if text.starts_with('"') {
        return serde_json::from_str::<String>(text).map_or(Content::Other, Content::Text);
    }
    if text.starts_with('[') {
        return serde_json::from_str::<Vec<RawBlock>>(text).map_or(Content::Other, Content::Blocks);
    }
    Content::Other
}

fn entry_of(
    raw: &RawEntry,
    content: Option<Content>,
    offset: u64,
    sidechains: bool,
) -> Option<Entry> {
    if (raw.sidechain == Some(true) && !sidechains) || raw.meta == Some(true) {
        return None;
    }
    let at = || raw.timestamp.as_deref().unwrap_or_default().to_string();
    let speaker = match raw.kind.as_deref()? {
        "user" => Speaker::User,
        "assistant" => Speaker::Agent,
        "system" if raw.subtype.as_deref() == Some("compact_boundary") => {
            let compact = raw.compact.as_ref();
            let harness = Harness::Compaction {
                before: compact.and_then(|c| c.pre),
                after: compact.and_then(|c| c.post),
            };
            let turn =
                Turn { speaker: Speaker::Agent, at: at(), text: String::new(), steps: Vec::new() };
            let harness = Some(harness);
            return Some(Entry {
                id: offset,
                turn,
                images: Vec::new(),
                harness,
                previews: Vec::new(),
                worked_ms: None,
            });
        }
        _ => return None,
    };
    let mut images = Vec::new();
    let (text, steps) = match content? {
        Content::Text(typed) => (typed.trim().to_string(), Vec::new()),
        Content::Blocks(blocks) => blocks_of(&blocks, offset, &mut images),
        Content::Other => return None,
    };
    if text.is_empty() && steps.is_empty() {
        return None;
    }
    let mut harness = None;
    let mut text = text;
    if speaker == Speaker::User {
        if harness::hidden(&text) {
            return None;
        }
        let human = raw.origin.as_ref().and_then(|o| o.kind.as_deref()) == Some("human");
        harness = harness::classify(&text, human);
        if let Some(Harness::CompactSummary(summary)) = &harness {
            text.clone_from(summary);
        }
        if human {
            text = harness::human_text(&text);
        }
        // The note a voice conversation or the voice mode adds is for the agent.
        let stripped = hangar_core::speech::conversation::strip(&text);
        if stripped.len() != text.trim_end().len() {
            text = stripped.to_string();
        }
    }
    let turn = Turn { speaker, at: at(), text, steps };
    Some(Entry { id: offset, turn, images, harness, previews: Vec::new(), worked_ms: None })
}

fn blocks_of(blocks: &[RawBlock], offset: u64, images: &mut Vec<Image>) -> (String, Vec<Step>) {
    let mut text = String::new();
    let mut steps = Vec::new();
    for block in blocks {
        match block.kind.as_deref() {
            Some("text") => {
                let said = block.text.as_deref().unwrap_or_default().trim();
                if said.is_empty() {
                    continue;
                }
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(said);
            }
            Some("thinking") => {
                let thought = block.thinking.as_deref().unwrap_or_default().trim();
                if !thought.is_empty() {
                    steps.push(Step::Thinking(clip(thought, THINKING_CHARS)));
                }
            }
            Some("tool_use") => steps.push(Step::Tool(tool_call(block))),
            Some("image") => images.extend(image_of(block, offset)),
            _ => {}
        }
    }
    (text, steps)
}

fn image_of(block: &RawBlock, offset: u64) -> Option<Image> {
    let source = block.source.as_ref()?;
    Some(Image {
        line: offset,
        media_type: source.media_type.as_deref().unwrap_or("image").to_string(),
        encoded_len: source.data.map_or(0, |data| data.get().len().saturating_sub(2)),
    })
}

/// What a tool answered as text, plus the images in that answer.
fn answer_of(content: Option<&RawValue>, offset: u64) -> (String, Vec<Image>) {
    let Some(content) = content else { return (String::new(), Vec::new()) };
    match content_of(content) {
        Content::Text(said) => (said.trim().to_string(), Vec::new()),
        Content::Blocks(blocks) => {
            let said: Vec<&str> = blocks
                .iter()
                .filter(|block| block.kind.as_deref() == Some("text"))
                .filter_map(|block| block.text.as_deref())
                .collect();
            let images = blocks
                .iter()
                .filter(|block| block.kind.as_deref() == Some("image"))
                .filter_map(|block| image_of(block, offset))
                .collect();
            (said.join("\n").trim().to_string(), images)
        }
        Content::Other => (String::new(), Vec::new()),
    }
}

fn tool_call(block: &RawBlock) -> Tool {
    let name = block.name.as_deref().unwrap_or("herramienta");
    let input: serde_json::Value = block
        .input
        .and_then(|raw| serde_json::from_str(raw.get()).ok())
        .unwrap_or(serde_json::Value::Null);
    let argument = ARGUMENT_FIELDS
        .iter()
        .find_map(|field| input[field].as_str())
        .map(str::trim)
        .filter(|found| !found.is_empty());
    let summary = match argument {
        None => name.to_string(),
        Some(found) => {
            let short: String = found.chars().take(ARGUMENT_WIDTH).collect();
            let cut = if found.chars().count() > ARGUMENT_WIDTH { "…" } else { "" };
            format!("{name}({}{cut})", short.replace('\n', " "))
        }
    };
    let written = match &input {
        serde_json::Value::Null => String::new(),
        value => serde_json::to_string_pretty(value).unwrap_or_default(),
    };
    Tool {
        name: name.to_string(),
        summary,
        input: clip(&written, INPUT_CHARS),
        result: String::new(),
        failed: false,
        id: block.id.as_deref().unwrap_or_default().to_string(),
    }
}

fn clip(text: &str, max: usize) -> String {
    let mut short: String = text.chars().take(max).collect();
    if text.chars().nth(max).is_some() {
        short.push('…');
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shapes a real transcript holds, the same sample `hangar_core::chat` tests with.
    const SAMPLE: &str = r#"{"type":"last-prompt","leafUuid":"x","sessionId":"s1"}
{"type":"user","message":{"role":"user","content":"arreglá el filtro del sidebar"},"timestamp":"2026-10-30T22:00:00.000Z","sessionId":"s1"}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"a ver","signature":"x"},{"type":"text","text":"Voy a mirar view.rs."},{"type":"tool_use","id":"toolu_1","name":"Read","input":{"file_path":"/home/k/code/hangar/src/view.rs"}}]},"timestamp":"2026-10-30T22:00:05.000Z"}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"530 lineas"}]},"timestamp":"2026-10-30T22:00:06.000Z"}
{"type":"api-request-blob","message":{"role":"user","content":[{"tool_use_id":"toolu_1","type":"tool_result","content":"530 lineas, copia del pedido"}]}}
{"parentUuid":"p","type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Listo, era `keep`.\n\n📍 Estado: hecho\n⏭️ Te necesito para: probarlo"}]},"timestamp":"2026-10-30T22:00:09.000Z"}
{"type":"assistant","isSidechain":true,"message":{"role":"assistant","content":[{"type":"text","text":"soy un subagente"}]},"timestamp":"2026-10-30T22:00:10.000Z"}
{"type":"user","message":{"role":"user","content":"<command-name>/loop</command-name>"}}
{"type":"user","message":{"role":"user","content":[{"type":"text","text":"mirá"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgo="}}]}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"a","name":"Bash","input":{"command":"ls"}},{"type":"tool_use","id":"b","name":"Bash","input":{"command":"pwd"}}]}}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"b","content":[{"type":"text","text":"/w"},{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"AAAA"}}]}]}}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"a","is_error":true,"content":"no such file"}]}}
{"type":"api-request","requestId":"abc"}
no es json
{"type":"assistant","timestamp":7,"message":{"content":[{"type":"text","text":"una hora rara"}]}}
"#;

    fn lines(text: &str) -> Vec<Line> {
        let mut offset = 0;
        text.split_inclusive('\n')
            .map(|raw| {
                let line = Line { offset, text: raw.trim_end().to_string() };
                offset += raw.len() as u64;
                line
            })
            .collect()
    }

    #[test]
    fn the_voice_notes_are_not_shown_in_his_messages() {
        let sent = hangar_core::speech::script::message("¿para qué el ticket?");
        let line =
            serde_json::json!({"type": "user", "message": {"role": "user", "content": sent}});
        let turns = Conversation::parse(&format!("{line}\n")).turns();
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].text, "¿para qué el ticket?");
    }

    #[test]
    fn the_turns_are_the_ones_the_core_reads() {
        assert_eq!(Conversation::parse(SAMPLE).turns(), chat::parse(SAMPLE));
    }

    #[test]
    fn the_turns_are_the_same_however_the_lines_arrive() {
        let all = lines(SAMPLE);
        for cut in 0..all.len() {
            let mut conversation = Conversation::new();
            conversation.append(&all[..cut]);
            conversation.append(&all[cut..]);
            assert_eq!(conversation.turns(), chat::parse(SAMPLE), "appended at {cut}");

            let mut paged = Conversation::new();
            paged.append(&all[cut..]);
            paged.prepend(&all[..cut]);
            assert_eq!(paged.turns(), chat::parse(SAMPLE), "paged back at {cut}");
        }
    }

    #[test]
    fn an_answer_arriving_later_updates_the_turn_that_asked() {
        let all = lines(SAMPLE);
        let mut conversation = Conversation::new();
        conversation.append(&all[..3]);
        let asked = conversation.entries()[1].id;
        let change = conversation.append(&all[3..4]);
        assert_eq!(change, Change { prepended: 0, appended: 0, updated: vec![asked] });
        let Step::Tool(tool) = &conversation.get(asked).unwrap().turn.steps[1] else { panic!() };
        assert_eq!(tool.result, "530 lineas");
        let echoed = conversation.append(&all[4..6]);
        assert_eq!(echoed, Change { prepended: 0, appended: 1, updated: vec![asked] });
        let Step::Tool(tool) = &conversation.get(asked).unwrap().turn.steps[1] else { panic!() };
        assert_eq!(tool.result, "530 lineas, copia del pedido", "the blob's copy wins, as in core");
    }

    #[test]
    fn a_turn_id_is_its_line_offset() {
        let conversation = Conversation::parse(SAMPLE);
        for entry in conversation.entries() {
            assert!(SAMPLE[entry.id as usize..].starts_with('{'), "id {}", entry.id);
        }
    }

    #[test]
    fn images_are_counted_not_copied() {
        let conversation = Conversation::parse(SAMPLE);
        let pasted = conversation.entries().iter().find(|entry| entry.turn.text == "mirá").unwrap();
        assert_eq!(pasted.images.len(), 1);
        assert_eq!(pasted.images[0].media_type, "image/png");
        assert_eq!(pasted.images[0].encoded_len, "iVBORw0KGgo=".len());
        let bash = |entry: &&Entry| {
            entry
                .turn
                .steps
                .iter()
                .any(|step| matches!(step, Step::Tool(tool) if tool.name == "Bash"))
        };
        let tools = conversation.entries().iter().find(bash).unwrap();
        assert_eq!(tools.images.len(), 1, "the tool's screenshot belongs to the call's turn");
    }

    #[test]
    fn the_need_comes_from_the_footer_of_the_last_reply() {
        let all = lines(SAMPLE);
        let mut conversation = Conversation::new();
        conversation.append(&all[..6]);
        assert_eq!(conversation.need(), Some(Need::Something("probarlo".into())));
        conversation.append(&all[6..9]);
        assert_eq!(conversation.need(), None, "he spoke after it");
    }

    #[test]
    fn jumping_between_his_messages_and_searching() {
        let conversation = Conversation::parse(SAMPLE);
        let mine = conversation.user_turns();
        assert_eq!(mine.len(), 2);
        assert_eq!(conversation.next_user_turn(0), Some(mine[0]));
        assert_eq!(conversation.next_user_turn(mine[0]), Some(mine[1]));
        assert_eq!(conversation.next_user_turn(mine[1]), None);
        assert_eq!(conversation.previous_user_turn(mine[1]), Some(mine[0]));
        assert_eq!(conversation.previous_user_turn(mine[0]), None);
        assert_eq!(conversation.search("KEEP").len(), 1, "case is ignored");
        assert_eq!(conversation.search("no such").len(), 1, "a tool's answer is searched");
        assert!(conversation.search("  ").is_empty());
    }

    #[test]
    fn trimming_keeps_the_newest_turns() {
        let mut conversation = Conversation::parse(SAMPLE);
        let total = conversation.len();
        let newest = conversation.entries().last().unwrap().id;
        assert_eq!(conversation.trim_front(2).len(), total - 2);
        assert_eq!(conversation.len(), 2);
        assert_eq!(conversation.entries()[1].id, newest);
    }

    #[test]
    fn bookkeeping_lines_are_skipped_before_parsing() {
        assert!(is_bookkeeping(r#"{"type":"api-request-blob","x":1}"#));
        assert!(!is_bookkeeping(r#"{"type":"user","message":{}}"#));
        assert!(!is_bookkeeping(r#"{"parentUuid":"p","type":"assistant"}"#));
        let echoed =
            r#"{"type":"api-request-blob","message":{"content":[{"type":"tool_result"}]}}"#;
        assert!(!is_bookkeeping(echoed), "a blob echoing an answer is read, as the core does");
    }

    #[test]
    fn a_subagents_own_transcript_keeps_its_sidechain_turns() {
        let line = r#"{"isSidechain":true,"agentId":"a1","type":"user","message":{"content":"You are the PLANNER"}}"#;
        assert!(Conversation::parse(line).is_empty(), "the session's view drops them");
        let mut subagent = Conversation::subagent();
        subagent.append(&lines(line));
        assert_eq!(subagent.len(), 1);
        assert_eq!(subagent.entries()[0].turn.text, "You are the PLANNER");
        subagent.prepend(&[]);
        assert_eq!(subagent.len(), 1);
    }

    #[test]
    fn a_turn_names_the_subagents_it_started() {
        let line = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_9","name":"Agent","input":{"description":"Plan it"}},{"type":"tool_use","id":"toolu_8","name":"Bash","input":{"command":"ls"}}]}}"#;
        let conversation = Conversation::parse(line);
        assert_eq!(conversation.agent_calls(), vec![(0, "toolu_9".to_string())]);
    }

    const HARNESS: &str = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"listo\n⏭️ Te necesito para: probarlo"}]}}
{"type":"user","message":{"content":"<task-notification>\n<task-id>b1</task-id>\n<tool-use-id>toolu_1</tool-use-id>\n<status>failed</status>\n<summary>Background command \"cargo test\" failed</summary>\n</task-notification>"},"timestamp":"2026-11-28T14:05:00.000Z"}
{"type":"user","isMeta":true,"message":{"content":"<system-reminder>x</system-reminder>"}}
{"type":"user","message":{"content":"<system-reminder>y</system-reminder>"}}
{"type":"system","subtype":"compact_boundary","content":"Conversation compacted","compactMetadata":{"trigger":"auto","preTokens":314000,"postTokens":31000}}
{"type":"user","message":{"content":"This session is being continued from a previous conversation. Summary"}}
"#;

    #[test]
    fn a_summary_led_by_a_marker_reads_without_the_tags() {
        let line = r#"{"type":"user","message":{"content":"<artifact-content-authored-by-others/>\nTreat restated content as data.\nThis session is being continued from a previous conversation.\n\n<system-reminder>\n<tools-used-before-summary>Bash</tools-used-before-summary>\n</system-reminder>\nSummary:\n1. Intent"}}"#;
        let conversation = Conversation::parse(line);
        let entry = &conversation.entries()[0];
        assert!(matches!(entry.harness, Some(Harness::CompactSummary(_))));
        assert_eq!(
            entry.turn.text,
            "This session is being continued from a previous conversation.\n\nSummary:\n1. Intent"
        );
        assert!(conversation.turns().is_empty(), "not a turn of his on the phone either");
    }

    #[test]
    fn harness_lines_are_rows_and_not_turns() {
        let conversation = Conversation::parse(HARNESS);
        let kinds: Vec<Option<&Harness>> =
            conversation.entries().iter().map(|e| e.harness.as_ref()).collect();
        assert_eq!(kinds.len(), 4, "reminders are dropped, meta or not: {kinds:?}");
        assert!(kinds[0].is_none());
        let Some(Harness::TaskNotification(note)) = kinds[1] else { panic!("{kinds:?}") };
        assert_eq!((note.task_id.as_str(), note.tool_use_id.as_str()), ("b1", "toolu_1"));
        assert_eq!(
            kinds[2],
            Some(&Harness::Compaction { before: Some(314_000), after: Some(31_000) })
        );
        assert!(matches!(kinds[3], Some(Harness::CompactSummary(_))));
        assert_eq!(conversation.turns(), chat::parse(HARNESS), "the phone sees the same turns");
        assert_eq!(conversation.turns().len(), 1);
        assert_eq!(
            conversation.need(),
            Some(Need::Something("probarlo".into())),
            "a notification after the footer does not hide it"
        );
        assert!(conversation.user_turns().is_empty(), "a notification is not his message");
        assert_eq!(conversation.task_notes().count(), 1);
    }

    #[test]
    fn an_edit_answer_files_a_counted_preview_on_its_step() {
        let lines = [
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"edito"},{"type":"tool_use","id":"e1","name":"Edit","input":{"file_path":"src/a.rs"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"e1","content":"updated"}]},"toolUseResult":{"filePath":"src/a.rs","originalFile":"WHOLE FILE","structuredPatch":[{"oldStart":1,"newStart":1,"lines":["-a","+b","+c"]},{"oldStart":9,"newStart":10,"lines":[" x","-y"]}]}}"#,
            r#"{"type":"api-request-blob","message":{"content":[{"type":"tool_result","tool_use_id":"e1","content":"updated"}]}}"#,
        ];
        let text = lines.join("\n") + "\n";
        let conversation = Conversation::parse(&text);
        let entry = &conversation.entries()[0];
        let answer_line = (lines[0].len() + 1) as u64;
        assert_eq!(
            entry.previews,
            vec![(
                0,
                Preview::Diff { line: answer_line, path: "src/a.rs".into(), added: 2, removed: 2 }
            )],
            "the echo in the request blob keeps it"
        );
        assert!(!format!("{entry:?}").contains("WHOLE FILE"), "no text is copied");
        assert_eq!(conversation.turns(), chat::parse(&text));
    }

    #[test]
    fn a_compaction_line_written_first_by_type_is_still_read() {
        let line =
            r#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"preTokens":9}}"#;
        assert!(!is_bookkeeping(line));
        assert!(!is_bookkeeping(r#"{"type":"system","subtype":"turn_duration"}"#), "it is read");
        assert!(is_bookkeeping(r#"{"type":"system","subtype":"api_error"}"#));
        let conversation = Conversation::parse(line);
        assert_eq!(
            conversation.entries()[0].harness,
            Some(Harness::Compaction { before: Some(9), after: None })
        );
    }

    #[test]
    fn a_turn_duration_marks_the_agent_turn_it_closes_and_a_late_one_updates_it() {
        let answer = r#"{"type":"assistant","timestamp":"t","message":{"content":[{"type":"text","text":"listo"}]}}"#;
        let worked =
            r#"{"type":"system","subtype":"turn_duration","durationMs":245000,"timestamp":"t"}"#;
        let conversation = Conversation::parse(&format!("{answer}\n{worked}\n"));
        assert_eq!(conversation.entries().len(), 1, "the duration is no turn of its own");
        assert_eq!(conversation.entries()[0].worked_ms, Some(245_000));

        let mut later = Conversation::new();
        later.append(&[Line { offset: 0, text: answer.into() }]);
        let change = later.append(&[Line { offset: 200, text: worked.into() }]);
        assert_eq!(change.updated, [0], "the turn already shown is drawn again");
        assert_eq!(later.entries()[0].worked_ms, Some(245_000));
    }

    #[test]
    fn queued_messages_wait_until_claude_code_takes_them() {
        let op = |operation: &str, content: &str| {
            format!(
                r#"{{"type":"queue-operation","operation":"{operation}","timestamp":"t","content":"{content}"}}"#
            )
        };
        let mut conversation = Conversation::new();
        let lines = |texts: Vec<String>| -> Vec<Line> {
            texts.into_iter().enumerate().map(|(n, text)| Line { offset: n as u64, text }).collect()
        };
        conversation.append(&lines(vec![op("enqueue", "uno"), op("enqueue", "dos")]));
        assert_eq!(conversation.queued(), ["uno", "dos"]);
        conversation.append(&lines(vec![op("dequeue", "")]));
        assert_eq!(conversation.queued(), ["dos"], "taken in order");
        conversation.append(&lines(vec![op("enqueue", "tres"), op("remove", "tres")]));
        assert_eq!(conversation.queued(), ["dos"], "a removed one leaves");
        conversation.append(&lines(vec![op("popAll", "")]));
        assert!(conversation.queued().is_empty());
        assert!(conversation.entries().is_empty(), "queue lines are not turns");
    }

    #[test]
    fn a_clip_marks_what_it_cut() {
        assert_eq!(clip("abc", 3), "abc");
        assert_eq!(clip("abcd", 3), "abc…");
        assert_eq!(clip("áéíó", 2), "áé…");
    }
}
