//! A session's conversation, read as turns instead of as a terminal.
//!
//! Claude Code writes every session to `~/.claude/projects/<cwd with every character other
//! than a letter or digit turned into a dash>/<session id>.jsonl`, one JSON object per line: what the user typed, what the agent
//! answered, every tool call and every tool result. Hangar already records each pane's session
//! id, so a pane joins to its transcript by that id.
//!
//! That file is what makes a phone client possible. Scraping the terminal gives a picture of a
//! terminal, boxes and redraws and all; this gives the conversation, and a conversation is what
//! reads well on a phone.
//!
//! GTK-free, so the filtering below is unit tested against the shapes the file really holds.

use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How much of a tool's argument is worth showing beside its name.
const ARGUMENT_WIDTH: usize = 48;

/// The fields of a tool call worth showing, in the order they are looked for.
const ARGUMENT_FIELDS: [&str; 6] =
    ["command", "file_path", "path", "pattern", "description", "prompt"];

/// How much of a thought, of a call's arguments and of a tool's answer travels with a turn.
///
/// A tool's answer can be a whole file, and the phone asks for the turns on every poll, so
/// these are what keeps a conversation a conversation instead of a copy of the transcript.
/// Anything clipped ends in `…`.
const THINKING_CHARS: usize = 2_000;
const INPUT_CHARS: usize = 800;
const RESULT_CHARS: usize = 1_200;

/// How much of the end of a transcript is read to find the turns asked for, and the most it
/// will ever read before answering with what it found.
///
/// Two megabytes hold far more than the sixty turns a client asks for; the cap is there for a
/// transcript whose lines are enormous, so a widening cannot walk back through 180 MB.
const TAIL_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TAIL_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Speaker {
    User,
    Agent,
}

/// One thing said, with whatever the agent did to say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub speaker: Speaker,
    /// The timestamp exactly as the transcript wrote it, which is ISO 8601 in UTC.
    pub at: String,
    pub text: String,
    /// What the agent thought and ran, in the order it happened, to be read only when asked.
    pub steps: Vec<Step>,
}

/// A background command or subagent that ended, as its `<task-notification>` line says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    /// What the notification's summary quotes, else the whole summary.
    pub title: String,
    pub failed: bool,
}

/// One thing the agent did inside a turn.
///
/// Neither of these is said to anybody, which is why they stay closed: the thinking is the
/// agent talking to itself, and a tool call is the machine answering itself. They are kept
/// because when something went wrong they are the only place that says what happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// What the agent thought before it answered.
    Thinking(String),
    Tool(Tool),
}

/// One tool call: what was asked of it, and what it answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tool {
    pub name: String,
    /// `Bash(cargo test)`, the one line a closed row shows.
    pub summary: String,
    /// The call's arguments as formatted JSON.
    pub input: String,
    /// What the tool answered, empty while the transcript holds no answer yet.
    pub result: String,
    /// Whether that answer was an error.
    pub failed: bool,
    /// The transcript's `tool_use_id`, which is how the answer finds this call again.
    pub id: String,
}

/// The folders a transcript can live in: `projects` of every Claude account's config folder.
fn roots() -> Vec<PathBuf> {
    crate::accounts::config_dirs().iter().map(|dir| dir.join("projects")).collect()
}

/// Characters of a finished background task's name.
const ENDED_CHARS: usize = 160;

/// The file holding this session's conversation, or `None` when no profile has it.
pub fn transcript(session_id: &str, cwd: &Path) -> Option<PathBuf> {
    transcript_in(&roots(), session_id, cwd)
}

/// How long a session whose transcript was not found anywhere waits before every profile
/// folder is searched for it again. The daemon asks for each session twice a second, and a
/// search reads hundreds of folders while it holds the lock every keystroke waits on.
pub const SEARCH_AGAIN_AFTER: Duration = Duration::from_secs(30);

/// When each session's last full search found nothing, keyed by its roots and id.
static MISSES: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

/// The same lookup against given roots, so it can be tested without touching a real profile.
///
/// The folder is the working directory with every character other than an ASCII letter or digit
/// turned into a dash, which is how Claude Code names it. A session that moved worktrees would not be found that way, so a miss falls
/// back to looking for the id in every folder, at most once every [`SEARCH_AGAIN_AFTER`].
pub fn transcript_in(roots: &[PathBuf], session_id: &str, cwd: &Path) -> Option<PathBuf> {
    let mut misses = MISSES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let misses = misses.get_or_insert_with(HashMap::new);
    find_transcript(roots, session_id, cwd, misses, Instant::now())
}

fn find_transcript(
    roots: &[PathBuf],
    session_id: &str,
    cwd: &Path,
    misses: &mut HashMap<String, Instant>,
    now: Instant,
) -> Option<PathBuf> {
    let slug = crate::platform::project_slug(&cwd.to_string_lossy());
    let file = format!("{session_id}.jsonl");
    for root in roots {
        let direct = root.join(&slug).join(&file);
        if direct.is_file() {
            return Some(direct);
        }
    }
    let key = format!("{roots:?}{session_id}");
    if misses.get(&key).is_some_and(|at| now.duration_since(*at) < SEARCH_AGAIN_AFTER) {
        return None;
    }
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else { continue };
        for entry in entries.flatten() {
            let candidate = entry.path().join(&file);
            if candidate.is_file() {
                misses.remove(&key);
                return Some(candidate);
            }
        }
    }
    misses.insert(key, now);
    None
}

/// The last `keep` turns of a transcript, read from the end of the file.
///
/// Reading the whole file is what this used to do, and it is what made the conversation
/// expensive: his transcripts reach 54 MB inside Hangar and 180 MB outside it, and the last
/// turn alone cost 0.10 s and 80 MB of memory, on every poll. The last few megabytes hold the
/// last few turns, so that is all that is read; a window that does not hold `keep` turns is
/// widened rather than guessed at.
pub fn read(path: &Path, keep: usize) -> io::Result<Vec<Turn>> {
    read_within(path, keep, TAIL_BYTES).map(|(turns, _)| turns)
}

/// The same turns, each with the background work whose end it is the first to answer.
pub fn read_with_ends(path: &Path, keep: usize) -> io::Result<Vec<(Turn, Option<Ended>)>> {
    let (turns, mut ends) = read_within(path, keep, TAIL_BYTES)?;
    Ok(turns.into_iter().enumerate().map(|(at, turn)| (turn, ends.remove(&at))).collect())
}

/// Turns, and by a turn's place, the background work that ended right before it.
type Parsed = (Vec<Turn>, HashMap<usize, Ended>);

/// The same read with the window given, so the widening can be tested on a small file.
fn read_within(path: &Path, keep: usize, window: u64) -> io::Result<Parsed> {
    let length = fs::metadata(path)?.len();
    let mut window = window.max(1);
    loop {
        let (text, whole) = tail(path, length, window)?;
        let (mut turns, mut ends) = parse_with_ends(&text);
        if turns.len() >= keep || whole || window >= MAX_TAIL_BYTES {
            let extra = turns.len().saturating_sub(keep);
            if extra > 0 {
                turns.drain(..extra);
                ends = ends
                    .into_iter()
                    .filter_map(|(at, end)| Some((at.checked_sub(extra)?, end)))
                    .collect();
            }
            return Ok((turns, ends));
        }
        window = (window * 4).min(MAX_TAIL_BYTES);
    }
}

/// The last `window` bytes of a file from the first line boundary inside them.
///
/// Returns whether that was the whole file, which is what stops the widening. The cut lands
/// mid-line and often mid-character: the partial first line is dropped, and what is left is
/// read lossily, because a transcript is JSON per line and a half line is not one.
pub(crate) fn tail(path: &Path, length: u64, window: u64) -> io::Result<(String, bool)> {
    if length <= window {
        return Ok((fs::read_to_string(path)?, true));
    }
    let mut file = fs::File::open(path)?;
    file.seek(SeekFrom::Start(length - window))?;
    let mut bytes = Vec::with_capacity(window as usize + 1);
    file.read_to_end(&mut bytes)?;
    let start = bytes.iter().position(|byte| *byte == b'\n').map_or(bytes.len(), |at| at + 1);
    Ok((String::from_utf8_lossy(&bytes[start..]).into_owned(), false))
}

/// Every turn in a transcript, oldest first.
///
/// Three quarters of the lines are not a turn: request blobs, snapshots, cost lines. A line
/// that survives is something one of the two of them said, plus what the agent did to say it.
///
/// A tool's answer is written on a later line than the call, under his role, so it is filed
/// back onto the call that asked for it. One pass, and no line is kept after it is read: a
/// transcript of this project reaches tens of megabytes, and holding them all parsed would
/// cost more memory than the window has to spare.
pub fn parse(jsonl: &str) -> Vec<Turn> {
    parse_with_ends(jsonl).0
}

fn parse_with_ends(jsonl: &str) -> Parsed {
    let mut turns: Vec<Turn> = Vec::new();
    let mut ends = HashMap::new();
    let mut ended = None;
    let mut asked: HashMap<String, (usize, usize)> = HashMap::new();
    for line in jsonl.lines() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
        file_answers(&entry, &mut turns, &asked);
        let Some(parsed) = turn(&entry) else {
            ended = ended_task(&entry).or(ended);
            continue;
        };
        // His own message in between makes the answer about that.
        if let Some(end) = ended.take().filter(|_| parsed.speaker == Speaker::Agent) {
            ends.insert(turns.len(), end);
        }
        for (at, step) in parsed.steps.iter().enumerate() {
            if let Step::Tool(tool) = step
                && !tool.id.is_empty()
            {
                asked.insert(tool.id.clone(), (turns.len(), at));
            }
        }
        turns.push(parsed);
    }
    (turns, ends)
}

/// The end of a background task, when `entry` is the notification of one.
fn ended_task(entry: &Value) -> Option<Ended> {
    if entry["type"].as_str() != Some("user") || entry["isSidechain"].as_bool() == Some(true) {
        return None;
    }
    let content = &entry["message"]["content"];
    let text = content.as_str().or_else(|| content[0]["text"].as_str())?.trim();
    if !text.starts_with("<task-notification>") {
        return None;
    }
    let inner = |tag: &str| {
        let (_, rest) = text.split_once(&format!("<{tag}>"))?;
        Some(rest.split_once(&format!("</{tag}>"))?.0.trim())
    };
    let summary = inner("summary").unwrap_or_default();
    let quoted = summary.split_once('"').and_then(|(_, rest)| rest.rsplit_once('"'));
    let title = quoted.map_or(summary, |(inside, _)| inside.trim());
    let failed = matches!(inner("status"), Some("failed" | "killed"));
    Some(Ended { title: clip(title, ENDED_CHARS), failed })
}

/// Files each tool answer on this line onto the call that asked for it.
fn file_answers(entry: &Value, turns: &mut [Turn], asked: &HashMap<String, (usize, usize)>) {
    let Some(blocks) = entry["message"]["content"].as_array() else { return };
    for block in blocks {
        if block["type"].as_str() != Some("tool_result") {
            continue;
        }
        let Some(id) = block["tool_use_id"].as_str() else { continue };
        let Some(&(turn, step)) = asked.get(id) else { continue };
        let Some(Step::Tool(tool)) = turns.get_mut(turn).and_then(|turn| turn.steps.get_mut(step))
        else {
            continue;
        };
        tool.result = clip(&answer_text(&block["content"]), RESULT_CHARS);
        tool.failed = block["is_error"].as_bool() == Some(true);
    }
}

/// What a tool answered, as text.
///
/// The transcript writes it as a plain string or as a list of blocks, and a block that is not
/// text is a reference or an image the conversation has no room for.
fn answer_text(content: &Value) -> String {
    match content {
        Value::String(said) => said.trim().to_string(),
        Value::Array(blocks) => {
            let said: Vec<&str> = blocks
                .iter()
                .filter(|block| block["type"].as_str() == Some("text"))
                .filter_map(|block| block["text"].as_str())
                .collect();
            said.join("\n").trim().to_string()
        }
        _ => String::new(),
    }
}

/// The first `max` characters of a text, marked with `…` when there was more.
fn clip(text: &str, max: usize) -> String {
    let mut short: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        short.push('…');
    }
    short
}

fn turn(entry: &Value) -> Option<Turn> {
    // A subagent's conversation is not this one, and a meta line is bookkeeping.
    if entry["isSidechain"].as_bool() == Some(true) || entry["isMeta"].as_bool() == Some(true) {
        return None;
    }
    let speaker = match entry["type"].as_str()? {
        "user" => Speaker::User,
        "assistant" => Speaker::Agent,
        _ => return None,
    };
    let content = &entry["message"]["content"];
    let (text, steps) = match content {
        // What he types arrives as a plain string.
        Value::String(typed) => (typed.trim().to_string(), Vec::new()),
        Value::Array(blocks) => blocks_of(blocks),
        _ => return None,
    };
    if text.is_empty() && steps.is_empty() {
        return None;
    }
    let human = entry["origin"]["kind"].as_str() == Some("human");
    if speaker == Speaker::User && !human && is_machine_prompt(&text) {
        return None;
    }
    // A spoken conversation's note is for the agent, not for the conversation he reads.
    let text = match speaker {
        Speaker::User => crate::speech::conversation::strip(&text).to_string(),
        Speaker::Agent => text,
    };
    Some(Turn {
        speaker,
        at: entry["timestamp"].as_str().unwrap_or_default().to_string(),
        text,
        steps,
    })
}

/// How the summary that opens a compacted conversation starts.
pub const COMPACT_SUMMARY: &str = "This session is being continued from a previous conversation";

/// How far into a compaction summary its opening sentence may sit, after the notes Claude
/// Code writes ahead of it for the model.
const SUMMARY_LEAD_BYTES: usize = 1_000;

/// The summary that opens a compacted conversation, as he should read it, or `None` when
/// `text` is not one.
///
/// Claude Code can open the summary with a self-closing marker such as
/// `<artifact-content-authored-by-others/>` and a note for the model, and puts a
/// `<system-reminder>` inside it; neither is meant for him, so both are dropped.
pub fn compact_summary(text: &str) -> Option<String> {
    let text = text.trim();
    let at = text.find(COMPACT_SUMMARY)?;
    if at > 0 && (at > SUMMARY_LEAD_BYTES || !starts_with_self_closing_tag(text)) {
        return None;
    }
    let mut out = String::with_capacity(text.len() - at);
    let mut rest = &text[at..];
    const OPEN: &str = "<system-reminder>";
    const CLOSE: &str = "</system-reminder>";
    while let Some(start) = rest.find(OPEN) {
        let Some(len) = rest[start..].find(CLOSE) else { break };
        out.push_str(rest[..start].trim_end());
        rest = rest[start + len + CLOSE.len()..].trim_start();
        if !rest.is_empty() {
            out.push_str("\n\n");
        }
    }
    out.push_str(rest);
    Some(out.trim().to_string())
}

/// Whether `text` opens with a `<name/>` marker.
fn starts_with_self_closing_tag(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('<') else { return false };
    let Some(end) = rest.find("/>") else { return false };
    let tag = &rest[..end];
    !tag.is_empty() && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Whether a user turn was written by the tooling rather than by the user.
///
/// The transcript files a compaction summary, a slash command and a hook's output under his
/// role, and a chat that shows a two thousand word summary as something he said is a chat
/// nobody can read.
fn is_machine_prompt(text: &str) -> bool {
    is_harness_text(text)
}

/// Whether a `user` line's text was written by Claude Code's harness: a notification, a
/// command echo, shell mode, an interruption, a compaction summary, or any text that is one
/// `<tag>…</tag>`, so a tag added in a later release is not taken for his words.
///
/// `hangar_chat::harness` reads these into rows; this decides which texts are not his, for
/// the phone and the clients alike.
pub fn is_harness_text(text: &str) -> bool {
    const PREFIXES: [&str; 3] = [
        COMPACT_SUMMARY,
        "Caveat: The messages below were generated by the user while running local commands",
        "[Request interrupted by user",
    ];
    let text = text.trim();
    if PREFIXES.iter().any(|prefix| text.starts_with(prefix)) || compact_summary(text).is_some() {
        return true;
    }
    let Some(rest) = text.strip_prefix('<') else { return false };
    let Some(end) = rest.find('>') else { return false };
    let tag = &rest[..end];
    !tag.is_empty()
        && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && text.ends_with('>')
        && text.contains(&format!("</{tag}>"))
}

/// What was said in a block list, and what the agent did between saying it.
///
/// A `tool_result` block here is the other half of a call made earlier, so it is left to
/// `file_answers`, which knows which call it belongs to.
fn blocks_of(blocks: &[Value]) -> (String, Vec<Step>) {
    let mut text = String::new();
    let mut steps = Vec::new();
    for block in blocks {
        match block["type"].as_str() {
            Some("text") => {
                let said = block["text"].as_str().unwrap_or_default().trim();
                if said.is_empty() {
                    continue;
                }
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(said);
            }
            Some("thinking") => {
                let thought = block["thinking"].as_str().unwrap_or_default().trim();
                if !thought.is_empty() {
                    steps.push(Step::Thinking(clip(thought, THINKING_CHARS)));
                }
            }
            Some("tool_use") => steps.push(Step::Tool(tool_call(block))),
            _ => {}
        }
    }
    (text, steps)
}

/// A tool call: the line that names it, and the arguments it was given.
fn tool_call(block: &Value) -> Tool {
    let name = block["name"].as_str().unwrap_or("herramienta");
    let input = &block["input"];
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
            // A command with newlines in it would break the one line it gets.
            format!("{name}({}{cut})", short.replace('\n', " "))
        }
    };
    let written = match input {
        Value::Null => String::new(),
        value => serde_json::to_string_pretty(value).unwrap_or_default(),
    };
    Tool {
        name: name.to_string(),
        summary,
        input: clip(&written, INPUT_CHARS),
        result: String::new(),
        failed: false,
        id: block["id"].as_str().unwrap_or_default().to_string(),
    }
}

/// What the agent's last reply says it needs from the user.
///
/// Every reply in his profiles ends with a two-line footer, `📍 Estado: …` and
/// `⏭️ Te necesito para: …`; the second line is what tells him from the sidebar whether a
/// finished session is worth going into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    /// He has to do this, in the agent's words.
    Something(String),
    /// The agent said it needs nothing, as in "nada, sigo solo".
    Nothing,
}

impl Need {
    /// The line a card shows, which is in Spanish.
    pub fn label(&self) -> String {
        match self {
            Need::Something(what) => format!("te necesita: {what}"),
            Need::Nothing => "no te necesita".to_string(),
        }
    }
}

/// How many of a reply's last non-empty lines are searched for the footer, so a footer quoted
/// in the middle of an answer is not mistaken for this reply's own.
const FOOTER_LINES: usize = 3;

/// The footer's "Te necesito para" line in one reply, or `None` when the reply has none.
pub fn need_in(text: &str) -> Option<Need> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .rev()
        .take(FOOTER_LINES)
        .find_map(need_line)
}

/// One line read as the footer's "Te necesito para", tolerating the spacing, the emoji's
/// variation selector and the markdown emphasis agents put around it.
fn need_line(line: &str) -> Option<Need> {
    const LABEL: &str = "te necesito para";
    let rest = line.trim_start_matches(['>', '*', ' ']).strip_prefix('\u{23ED}')?;
    let rest = rest.trim_start_matches('\u{FE0F}').trim_start_matches(['*', ' ', '\u{A0}']);
    let head = rest.get(..LABEL.len())?;
    if !head.eq_ignore_ascii_case(LABEL) {
        return None;
    }
    let value = rest[LABEL.len()..]
        .trim_start_matches([':', '*', ' ', '\u{A0}'])
        .trim_end_matches(['*', ' '])
        .trim();
    if value.is_empty() {
        return None;
    }
    let lower = value.to_lowercase();
    let says_nothing = lower
        .strip_prefix("nada")
        .is_some_and(|after| !after.starts_with(|c: char| c.is_alphanumeric()));
    Some(if says_nothing { Need::Nothing } else { Need::Something(value.to_string()) })
}

/// What the last thing said asks of the user, or `None` when he spoke last or the agent's last
/// reply carries no footer.
pub fn last_need(turns: &[Turn]) -> Option<Need> {
    let last = turns.iter().rev().find(|turn| !turn.text.trim().is_empty())?;
    match last.speaker {
        Speaker::Agent => need_in(&last.text),
        Speaker::User => None,
    }
}

/// The footer's `📍 Estado` line in one reply: where the work stands, in the agent's words.
/// `None` when the reply has none. Read the way [`need_in`] reads the line below it.
pub fn estado_in(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .rev()
        .take(FOOTER_LINES)
        .find_map(estado_line)
}

fn estado_line(line: &str) -> Option<String> {
    const LABEL: &str = "estado";
    let rest = line.trim_start_matches(['>', '*', ' ']).strip_prefix('\u{1F4CD}')?;
    let rest = rest.trim_start_matches('\u{FE0F}').trim_start_matches(['*', ' ', '\u{A0}']);
    let head = rest.get(..LABEL.len())?;
    if !head.eq_ignore_ascii_case(LABEL) {
        return None;
    }
    let after = &rest[LABEL.len()..];
    if after.starts_with(|c: char| c.is_alphanumeric()) {
        return None;
    }
    let value = after.trim_start_matches([':', '*', ' ', '\u{A0}']).trim_end_matches(['*', ' ']);
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// Where the agent's last reply says the work stands, or `None` when the user spoke last or the
/// reply carries no `📍 Estado` line; the same rule as [`last_need`].
pub fn last_estado(turns: &[Turn]) -> Option<String> {
    let last = turns.iter().rev().find(|turn| !turn.text.trim().is_empty())?;
    match last.speaker {
        Speaker::Agent => estado_in(&last.text),
        Speaker::User => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_to_finished_background_work_says_what_finished() {
        use serde_json::json;
        let user = |text: &str| {
            json!({"type": "user", "timestamp": "t", "message": {"content": text}}).to_string()
        };
        let agent = |text: &str| {
            let content = json!([{"type": "text", "text": text}]);
            json!({"type": "assistant", "timestamp": "t", "message": {"content": content}})
                .to_string()
        };
        let note = |status: &str| {
            user(&format!(
                "<task-notification>\n<task-id>b1</task-id>\n<status>{status}</status>\n\
                 <summary>Background command \"cargo test\" ended</summary>\n</task-notification>"
            ))
        };
        let lines = [
            user("corré las pruebas"),
            agent("Van"),
            note("completed"),
            agent("Pasaron"),
            agent("Sigo"),
            note("failed"),
            user("¿y?"),
            agent("Falló una"),
            note("killed"),
            agent("La cortaron"),
        ];
        let (turns, ends) = parse_with_ends(&lines.join("\n"));
        assert_eq!(turns.len(), 7);
        let ended = |failed| Ended { title: "cargo test".into(), failed };
        assert_eq!(ends, HashMap::from([(2, ended(false)), (6, ended(true))]));

        let path = std::env::temp_dir().join(format!("hangar-ends-{}.jsonl", std::process::id()));
        fs::write(&path, lines.join("\n")).unwrap();
        let last = read_with_ends(&path, 2).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(last.iter().map(|(_, end)| end.is_some()).collect::<Vec<_>>(), [false, true]);
    }

    fn turn(speaker: Speaker, text: &str) -> Turn {
        Turn { speaker, at: String::new(), text: text.to_string(), steps: Vec::new() }
    }

    #[test]
    fn the_footer_line_is_what_the_card_shows() {
        let reply = "Listo, integrado.\n\n📍 Estado: #181 integrado, evidencia publicada\n\
                     ⏭️  Te necesito para: probar /connect/<código> en staging en un iPhone real";
        assert_eq!(
            need_in(reply),
            Some(Need::Something(
                "probar /connect/<código> en staging en un iPhone real".to_string()
            ))
        );
    }

    #[test]
    fn the_footer_is_found_with_one_space_and_no_variation_selector() {
        let reply = "📍 Estado: hecho\n⏭ Te necesito para: revisar el PR";
        assert_eq!(need_in(reply), Some(Need::Something("revisar el PR".to_string())));
        let selector = "📍 Estado: hecho\n\u{23ED}\u{FE0F} Te necesito para: revisar el PR\n";
        assert_eq!(need_in(selector), Some(Need::Something("revisar el PR".to_string())));
    }

    #[test]
    fn nothing_to_do_reads_as_no_need() {
        let reply = "📍 Estado: tests verdes\n⏭️ Te necesito para: nada, sigo solo";
        assert_eq!(need_in(reply), Some(Need::Nothing));
        assert_eq!(need_in("⏭️ Te necesito para: Nada."), Some(Need::Nothing));
        assert_eq!(Need::Nothing.label(), "no te necesita");
        assert_eq!(Need::Something("x".to_string()).label(), "te necesita: x");
    }

    #[test]
    fn a_reply_without_a_footer_has_no_need() {
        assert_eq!(need_in("Terminé el cambio, los tests pasan."), None);
        assert_eq!(need_in(""), None);
        assert_eq!(need_in("⏭️ Te necesito para:   "), None);
    }

    #[test]
    fn a_footer_quoted_mid_reply_is_not_this_replys_footer() {
        let reply = "El formato es:\n⏭️ Te necesito para: algo\n\nY sigue.\nMás texto.\nFin.";
        assert_eq!(need_in(reply), None);
    }

    #[test]
    fn the_estado_line_is_read_beside_the_need_from_real_footers() {
        let reply = "Listo, integrado.\n\n📍 Estado: #181 integrado, evidencia publicada\n\
                     ⏭️  Te necesito para: probar /connect/<código> en staging en un iPhone real";
        assert_eq!(estado_in(reply).as_deref(), Some("#181 integrado, evidencia publicada"));
        assert!(matches!(need_in(reply), Some(Need::Something(_))));

        let accents = "**📍 Estado:** migración lista, ¿falta la revisión? sí\n\
                       ⏭️ Te necesito para: nada, sigo solo";
        assert_eq!(estado_in(accents).as_deref(), Some("migración lista, ¿falta la revisión? sí"));
        assert_eq!(need_in(accents), Some(Need::Nothing));

        let selector =
            "📍\u{FE0F} estado:\u{A0}tests verdes ✅, falta el PR\n⏭ Te necesito para: x";
        assert_eq!(estado_in(selector).as_deref(), Some("tests verdes ✅, falta el PR"));

        let without = "Terminé el cambio.\n⏭️ Te necesito para: aprobar";
        assert_eq!(estado_in(without), None);
        assert_eq!(need_in(without), Some(Need::Something("aprobar".to_string())));
        assert_eq!(estado_in("📍 Estado:   "), None);
        assert_eq!(estado_in("📍 Estados: no es el pie"), None);
        let quoted = "El pie es:\n📍 Estado: algo\n\nY sigue.\nMás.\nFin.";
        assert_eq!(estado_in(quoted), None);
    }

    #[test]
    fn the_estado_comes_from_the_agents_last_reply_only_like_the_need() {
        let footer = "📍 Estado: hecho\n⏭️ Te necesito para: aprobar";
        let answered = [turn(Speaker::Agent, footer), turn(Speaker::User, "dale")];
        assert_eq!((last_estado(&answered), last_need(&answered)), (None, None));
        let finished = [turn(Speaker::User, "hacelo"), turn(Speaker::Agent, footer)];
        assert_eq!(last_estado(&finished).as_deref(), Some("hecho"));
        assert_eq!(last_need(&finished), Some(Need::Something("aprobar".to_string())));
    }

    #[test]
    fn the_need_comes_from_the_agents_last_reply_only() {
        let footer = "📍 Estado: hecho\n⏭️ Te necesito para: aprobar";
        let answered = [turn(Speaker::Agent, footer), turn(Speaker::User, "dale")];
        assert_eq!(last_need(&answered), None);
        let finished = [
            turn(Speaker::User, "hacelo"),
            turn(Speaker::Agent, footer),
            turn(Speaker::Agent, "   "),
        ];
        assert_eq!(last_need(&finished), Some(Need::Something("aprobar".to_string())));
        let older = [turn(Speaker::Agent, footer), turn(Speaker::Agent, "Sin pie esta vez.")];
        assert_eq!(last_need(&older), None);
    }

    /// The shapes a real transcript holds, one per line, with the content shortened.
    const SAMPLE: &str = r#"
{"type":"user","message":{"role":"user","content":"arreglá el filtro del sidebar"},"timestamp":"2026-10-30T22:00:00.000Z","sessionId":"s1"}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"a ver","signature":"x"},{"type":"text","text":"Voy a mirar view.rs."},{"type":"tool_use","id":"toolu_1","name":"Read","input":{"file_path":"/home/k/code/hangar/src/view.rs"}}]},"timestamp":"2026-10-30T22:00:05.000Z"}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"530 lineas"}]},"timestamp":"2026-10-30T22:00:06.000Z"}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Listo, era `keep`."}]},"timestamp":"2026-10-30T22:00:09.000Z"}
{"type":"assistant","isSidechain":true,"message":{"role":"assistant","content":[{"type":"text","text":"soy un subagente"}]},"timestamp":"2026-10-30T22:00:10.000Z"}
{"type":"api-request","requestId":"abc"}
no es json
"#;

    #[test]
    fn a_spoken_message_shows_without_the_note_for_the_agent() {
        let sent = crate::speech::conversation::message("¿y los tests?");
        let line = serde_json::json!({
            "type": "user",
            "message": {"role": "user", "content": sent},
            "timestamp": "2026-12-03T10:00:00.000Z",
        });
        let turns = parse(&line.to_string());
        assert_eq!(turns[0].text, "¿y los tests?");
    }

    #[test]
    fn keeps_what_was_said_and_drops_the_machinery() {
        let turns = parse(SAMPLE);
        assert_eq!(turns.len(), 3, "{turns:#?}");
        assert_eq!(turns[0].speaker, Speaker::User);
        assert_eq!(turns[0].text, "arreglá el filtro del sidebar");
        assert_eq!(turns[1].speaker, Speaker::Agent);
        assert_eq!(turns[1].text, "Voy a mirar view.rs.", "the thinking is not said out loud");
        assert_eq!(turns[2].text, "Listo, era `keep`.");
        assert_eq!(turns[2].at, "2026-10-30T22:00:09.000Z");
    }

    #[test]
    fn a_turn_keeps_what_it_thought_and_what_it_ran_in_order() {
        let turns = parse(SAMPLE);
        let steps = &turns[1].steps;
        assert_eq!(steps.len(), 2, "{steps:#?}");
        assert_eq!(steps[0], Step::Thinking("a ver".into()));
        let Step::Tool(tool) = &steps[1] else { panic!("{steps:#?}") };
        assert_eq!(tool.name, "Read");
        assert_eq!(tool.summary, "Read(/home/k/code/hangar/src/view.rs)");
        assert_eq!(
            tool.input, "{\n  \"file_path\": \"/home/k/code/hangar/src/view.rs\"\n}",
            "the arguments are formatted, which is what makes them readable"
        );
        assert_eq!(tool.result, "530 lineas", "the answer came on a later line, under his role");
        assert!(!tool.failed);
    }

    #[test]
    fn an_answer_is_filed_on_the_call_that_asked_for_it() {
        let lines = [
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"a","name":"Bash","input":{"command":"ls"}},{"type":"tool_use","id":"b","name":"Bash","input":{"command":"pwd"}}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"b","content":[{"type":"text","text":"/w"}]}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"a","is_error":true,"content":"no such file"}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"nobody","content":"huérfano"}]}}"#,
        ];
        let turns = parse(&lines.join("\n"));
        assert_eq!(turns.len(), 1, "an answer is not a turn of its own: {turns:#?}");
        let tools: Vec<&Tool> = turns[0]
            .steps
            .iter()
            .map(|step| match step {
                Step::Tool(tool) => tool,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!((tools[0].result.as_str(), tools[0].failed), ("no such file", true));
        assert_eq!(
            (tools[1].result.as_str(), tools[1].failed),
            ("/w", false),
            "answers arrive out of order and each one knows its call"
        );
    }

    #[test]
    fn a_thought_and_an_answer_are_clipped_instead_of_travelling_whole() {
        let long = "x".repeat(THINKING_CHARS + 50);
        let lines = [
            format!(
                r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"thinking","thinking":"{long}"}},{{"type":"tool_use","id":"a","name":"Read","input":{{"file_path":"/w/f"}}}}]}}}}"#
            ),
            format!(
                r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"a","content":"{}"}}]}}}}"#,
                "y".repeat(RESULT_CHARS + 50)
            ),
        ];
        let turns = parse(&lines.join("\n"));
        let Step::Thinking(thought) = &turns[0].steps[0] else { panic!() };
        assert_eq!(thought.chars().count(), THINKING_CHARS + 1);
        assert!(thought.ends_with('…'));
        let Step::Tool(tool) = &turns[0].steps[1] else { panic!() };
        assert_eq!(tool.result.chars().count(), RESULT_CHARS + 1);
        assert!(tool.result.ends_with('…'));
    }

    #[test]
    fn what_the_tooling_writes_under_his_name_is_not_his() {
        let lines = [
            r#"{"type":"user","message":{"role":"user","content":"This session is being continued from a previous conversation that ran out of context."}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<command-name>/loop</command-name>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"esto sí lo escribí yo"}}"#,
        ];
        let turns = parse(&lines.join("\n"));
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].text, "esto sí lo escribí yo");
    }

    #[test]
    fn notifications_shell_mode_and_interruptions_are_not_his_either() {
        let lines = [
            r#"{"type":"user","message":{"content":"<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n</task-notification>"}}"#,
            r#"{"type":"user","message":{"content":"<command-message>loop</command-message>\n<command-name>/loop</command-name>"}}"#,
            r#"{"type":"user","message":{"content":"<bash-input>ls</bash-input>"}}"#,
            r#"{"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#,
            r#"{"type":"user","origin":{"kind":"human"},"message":{"content":"<b>x</b>"}}"#,
            r#"{"type":"user","message":{"content":"<b>negrita</b> en medio"}}"#,
        ];
        let said: Vec<String> = parse(&lines.join("\n")).into_iter().map(|t| t.text).collect();
        assert_eq!(said, ["<b>x</b>", "<b>negrita</b> en medio"]);
        assert!(is_harness_text("<new-tag>x</new-tag>"));
        assert!(!is_harness_text("<3 gracias"));
    }

    #[test]
    fn a_tool_result_is_not_something_he_said() {
        let only_results = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"ok"}]}}"#;
        assert!(parse(only_results).is_empty());
    }

    #[test]
    fn a_long_command_is_cut_to_one_line() {
        let long = "cargo test --all-targets -- --nocapture\nand more and more and more and more";
        let block = serde_json::json!({"type":"tool_use","name":"Bash","input":{"command":long}});
        let line = tool_call(&block).summary;
        assert!(line.starts_with("Bash(cargo test --all-targets"), "{line}");
        assert!(line.ends_with("…)"), "{line}");
        assert!(!line.contains('\n'));
    }

    #[test]
    fn a_tool_with_nothing_worth_showing_is_just_its_name() {
        let block = serde_json::json!({"type":"tool_use","name":"TodoWrite","input":{"todos":[]}});
        assert_eq!(tool_call(&block).summary, "TodoWrite");
    }

    #[test]
    fn only_the_last_turns_are_read() {
        let dir = std::env::temp_dir().join(format!("hangar-chat-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s1.jsonl");
        fs::write(&file, SAMPLE).unwrap();

        let all = read(&file, 10).unwrap();
        assert_eq!(all.len(), 3);
        let last = read(&file, 2).unwrap();
        assert_eq!(last.len(), 2);
        assert_eq!(last[0].text, "Voy a mirar view.rs.");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_end_of_a_long_transcript_is_read() {
        let dir = std::env::temp_dir().join(format!("hangar-tail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s1.jsonl");
        let line = |n: usize| {
            format!(
                r#"{{"type":"user","message":{{"role":"user","content":"mensaje {n} con relleno para que la linea pese {}"}},"timestamp":"2026-11-02T10:00:00.000Z"}}"#,
                "x".repeat(200)
            )
        };
        let body: String = (0..400).map(line).collect::<Vec<String>>().join("\n") + "\n";
        fs::write(&file, &body).unwrap();

        // A window of a few hundred bytes holds the last lines and cuts one in half.
        let (turns, _) = read_within(&file, 3, 900).unwrap();
        assert_eq!(turns.len(), 3, "{turns:#?}");
        assert_eq!(
            turns[2].text,
            format!("mensaje 399 con relleno para que la linea pese {}", "x".repeat(200))
        );
        assert!(
            turns.iter().all(|turn| !turn.text.contains("mensaje 0 ")),
            "the start of the file was never read"
        );

        // More turns than the window holds: it widens instead of answering short.
        let (widened, _) = read_within(&file, 40, 900).unwrap();
        assert_eq!(widened.len(), 40);

        // The whole file is the ceiling, and asking for more than it holds is not an error.
        let (everything, _) = read_within(&file, 10_000, 900).unwrap();
        assert_eq!(everything.len(), 400);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_window_that_cuts_a_line_in_half_drops_that_line_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("hangar-cut-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s1.jsonl");
        // An accent on the boundary: the window can land mid-character, not only mid-line.
        let said = |text: &str| {
            format!(
                r#"{{"type":"user","message":{{"role":"user","content":"{text}"}},"timestamp":"2026-11-02T10:00:00.000Z"}}"#
            )
        };
        fs::write(
            &file,
            format!("{}\n{}\n", said("arregláme el filtro"), said("y ahora el orden")),
        )
        .unwrap();
        let length = fs::metadata(&file).unwrap().len();

        for window in 1..length {
            let (turns, _) = read_within(&file, 1, window).unwrap();
            assert_eq!(turns.len(), 1, "window {window} of {length}: {turns:#?}");
            assert_eq!(turns[0].text, "y ahora el orden", "window {window} of {length}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_transcript_is_found_by_its_folder_and_then_by_its_id() {
        let dir = std::env::temp_dir().join(format!("hangar-roots-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (personal, work) = (dir.join("personal"), dir.join("work"));
        let cwd = Path::new("/home/k/orca/web-backoffice");
        let slug = "-home-k-orca-web-backoffice";
        fs::create_dir_all(personal.join(slug)).unwrap();
        fs::create_dir_all(work.join("-somewhere-else")).unwrap();
        fs::write(personal.join(slug).join("s1.jsonl"), "").unwrap();
        fs::write(work.join("-somewhere-else").join("s2.jsonl"), "").unwrap();
        let roots = vec![personal.clone(), work.clone()];

        assert_eq!(
            transcript_in(&roots, "s1", cwd),
            Some(personal.join(slug).join("s1.jsonl")),
            "the folder is the working directory with dashes"
        );
        assert_eq!(
            transcript_in(&roots, "s2", cwd),
            Some(work.join("-somewhere-else").join("s2.jsonl")),
            "a session that moved is still found by its id, in either profile"
        );
        assert_eq!(transcript_in(&roots, "nope", cwd), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_transcript_found_nowhere_is_searched_for_again_only_after_a_while() {
        let dir = std::env::temp_dir().join(format!("hangar-misses-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("projects");
        let cwd = Path::new("/home/k/orca/web-backoffice");
        let slug = "-home-k-orca-web-backoffice";
        fs::create_dir_all(root.join("-moved")).unwrap();
        let roots = vec![root.clone()];
        let mut misses = HashMap::new();
        let start = Instant::now();
        assert_eq!(find_transcript(&roots, "s1", cwd, &mut misses, start), None);

        fs::write(root.join("-moved").join("s1.jsonl"), "").unwrap();
        let soon = start + Duration::from_secs(1);
        assert_eq!(
            find_transcript(&roots, "s1", cwd, &mut misses, soon),
            None,
            "the folders are not read again so soon"
        );
        let later = start + SEARCH_AGAIN_AFTER;
        assert_eq!(
            find_transcript(&roots, "s1", cwd, &mut misses, later),
            Some(root.join("-moved").join("s1.jsonl"))
        );

        fs::create_dir_all(root.join(slug)).unwrap();
        fs::write(root.join(slug).join("s2.jsonl"), "").unwrap();
        assert_eq!(find_transcript(&roots, "s3", cwd, &mut misses, start), None);
        assert_eq!(
            find_transcript(&roots, "s2", cwd, &mut misses, soon),
            Some(root.join(slug).join("s2.jsonl")),
            "the session's own folder is always looked in"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
