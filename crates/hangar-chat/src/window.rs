//! What a client draws: a window of the conversation, tail first, with each turn already
//! parsed into markdown blocks and a one-line summary of its tool calls.
//!
//! A `Follower` owns the reader and the model and runs on a worker thread. Every call
//! returns an `Update` that names exactly which turns to add at the top, add at the bottom or
//! redraw, so the UI thread builds widgets and does nothing else.

use crate::harness::Harness;
use crate::md::{self, Block};
use crate::model::{Change, Conversation, Entry, Image, TurnId};
use crate::preview::Preview;
use crate::reader::{Poll, TranscriptReader};
use hangar_core::chat::{Need, Step, Turn};
use std::borrow::Cow;
use std::io;
use std::path::{Path, PathBuf};

/// The first read of a transcript, widened until it holds the turns asked for.
const TAIL_BYTES: u64 = 256 * 1024;

/// The most a first read or a page of history walks back before answering with what it has.
const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// What a picture is called, which is how a message naming one is recognised.
const PICTURE_SUFFIX: [&str; 6] = [".png", ".jpg", ".jpeg", ".webp", ".gif", ".heic"];

/// How many pictures one message shows.
const PICTURES: usize = 8;

/// The closed row of a turn's tool calls and thoughts, counted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepsLine {
    pub tools: usize,
    pub thoughts: usize,
    pub failed: usize,
    /// Calls the transcript holds no answer for yet.
    pub waiting: usize,
    /// The last call's own line, `Bash(cargo test)`.
    pub last: Option<String>,
}

impl StepsLine {
    pub fn of(steps: &[Step]) -> Option<StepsLine> {
        if steps.is_empty() {
            return None;
        }
        let mut line = StepsLine::default();
        for step in steps {
            match step {
                Step::Thinking(_) => line.thoughts += 1,
                Step::Tool(tool) => {
                    line.tools += 1;
                    line.failed += usize::from(tool.failed);
                    line.waiting += usize::from(tool.result.is_empty() && !tool.failed);
                    line.last = Some(tool.summary.clone());
                }
            }
        }
        Some(line)
    }

    /// `3 herramientas · 1 pensamiento · 1 falló`, as the closed row reads.
    pub fn label(&self) -> String {
        let parts = [
            count(self.tools, "herramienta", "herramientas"),
            count(self.thoughts, "pensamiento", "pensamientos"),
            count(self.failed, "falló", "fallaron"),
        ];
        parts.into_iter().flatten().collect::<Vec<String>>().join(" · ")
    }
}

fn count(how_many: usize, one: &str, many: &str) -> Option<String> {
    match how_many {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{how_many} {many}")),
    }
}

/// One turn ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub id: TurnId,
    pub turn: Turn,
    pub blocks: Vec<Block>,
    pub steps: Option<StepsLine>,
    /// Images the message names that exist in the worktree, checked here and not on the UI
    /// thread.
    pub pictures: Vec<PathBuf>,
    /// Images inside the transcript line, loaded only when shown.
    pub images: Vec<Image>,
    /// What Claude Code's harness wrote, drawn as a compact row instead of a turn.
    pub harness: Option<Harness>,
    /// Inline previews of the tool calls, by step.
    pub previews: Vec<(usize, Preview)>,
    /// How many lines the message has.
    pub lines: usize,
    /// The blocks of its first [`FOLDED_LINES`] lines, when it has at least [`FOLD_FROM`]:
    /// what shows while it is folded. Empty when it is short enough to show whole.
    pub folded: Vec<Block>,
}

/// A message folds only from this many lines, so opening it always shows at least double.
pub const FOLD_FROM: usize = 24;
/// The lines a folded message shows.
pub const FOLDED_LINES: usize = 12;

/// The blocks of a message's first lines, its open code fence closed so the cut does not
/// swallow the rest; empty when the message is short.
fn folded_blocks(text: &str) -> Vec<Block> {
    if text.lines().count() < FOLD_FROM {
        return Vec::new();
    }
    let mut head: String = text.lines().take(FOLDED_LINES).collect::<Vec<_>>().join("\n");
    if head.matches("```").count() % 2 == 1 {
        head.push_str("\n```");
    }
    md::blocks(&head)
}

impl View {
    fn of(entry: &Entry, cwd: &Path) -> View {
        let said = &entry.turn.text;
        // The pictures show inline, so the `[Image #4]` the box wrote beside them is noise.
        let shown = if entry.images.is_empty() {
            Cow::Borrowed(said.as_str())
        } else {
            without_image_marks(said)
        };
        let blocks = match &entry.harness {
            Some(harness) => harness_blocks(harness),
            None => md::blocks(&shown),
        };
        // A long paste draws as a card, so its first lines are never what a fold shows.
        let carded = blocks.iter().any(|block| {
            matches!(block, Block::Code { language, body }
                if language == crate::harness::PASTED && crate::pasted::card(body).is_some())
        });
        View {
            id: entry.id,
            turn: entry.turn.clone(),
            blocks,
            steps: StepsLine::of(&entry.turn.steps),
            pictures: if entry.harness.is_some() { Vec::new() } else { pictures_in(said, cwd) },
            images: entry.images.clone(),
            harness: entry.harness.clone(),
            previews: entry.previews.clone(),
            lines: shown.lines().count(),
            folded: if entry.harness.is_some() || carded {
                Vec::new()
            } else {
                folded_blocks(&shown)
            },
        }
    }
}

/// What a harness row shows when opened, as markdown: a subagent's answer, a compaction's
/// summary. Command output is drawn as written, so it has none.
fn harness_blocks(harness: &Harness) -> Vec<Block> {
    match harness {
        Harness::TaskNotification(note) if !note.result.is_empty() => md::blocks(&note.result),
        Harness::CompactSummary(summary) => md::blocks(summary),
        _ => Vec::new(),
    }
}

/// A message with its `[Image #N]` marks taken out.
fn without_image_marks(text: &str) -> Cow<'_, str> {
    if !text.contains("[Image #") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("[Image #") {
        out.push_str(&rest[..at]);
        let after = &rest[at + "[Image #".len()..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && after[digits..].starts_with(']') {
            rest = &after[digits + 1..];
        } else {
            out.push_str("[Image #");
            rest = after;
        }
    }
    out.push_str(rest);
    Cow::Owned(out.trim().to_string())
}

/// What changed, in the order a client applies it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Update {
    /// Start over: everything shown belongs to a file that is gone or rewritten.
    pub reset: bool,
    /// Turns dropped from the top, oldest first, to keep the window bounded.
    pub dropped: Vec<TurnId>,
    /// Older turns to put above everything, oldest first.
    pub prepended: Vec<View>,
    /// Turns already shown to draw again.
    pub updated: Vec<View>,
    /// New turns at the bottom, oldest first.
    pub appended: Vec<View>,
    /// The footer's "Te necesito para", when the last reply carries one.
    pub need: Option<Need>,
    /// Whether the first line of the file is loaded, so there is nothing more to page in.
    pub at_start: bool,
    /// How long the agent worked on each turn of this update that says so, in milliseconds.
    pub worked: Vec<(TurnId, u64)>,
    /// The messages waiting for Claude Code to take them, when the lines read said anything;
    /// `None` leaves the queue as it was.
    pub queued: Option<Vec<String>>,
}

impl Update {
    pub fn is_empty(&self) -> bool {
        !self.reset
            && self.dropped.is_empty()
            && self.prepended.is_empty()
            && self.updated.is_empty()
            && self.appended.is_empty()
            && self.queued.is_none()
            && self.worked.is_empty()
    }
}

pub struct Follower {
    path: PathBuf,
    cwd: PathBuf,
    reader: TranscriptReader,
    conversation: Conversation,
    /// How many turns stay loaded while following the end.
    keep: usize,
    /// Whether this is a subagent's own transcript, whose lines are all sidechains.
    subagent: bool,
}

impl Follower {
    /// Opens a transcript at its end with at least `want` turns, or the whole file if it has
    /// fewer. `keep` bounds how many turns stay loaded while it grows.
    pub fn open(
        path: &Path,
        cwd: &Path,
        want: usize,
        keep: usize,
    ) -> io::Result<(Follower, Update)> {
        Follower::open_as(path, cwd, want, keep, false)
    }

    /// The same, for a subagent's transcript from [`crate::tasks::subagents_of`].
    pub fn open_subagent(
        path: &Path,
        cwd: &Path,
        want: usize,
        keep: usize,
    ) -> io::Result<(Follower, Update)> {
        Follower::open_as(path, cwd, want, keep, true)
    }

    fn open_as(
        path: &Path,
        cwd: &Path,
        want: usize,
        keep: usize,
        subagent: bool,
    ) -> io::Result<(Follower, Update)> {
        let mut window = TAIL_BYTES;
        let (reader, conversation) = loop {
            let (reader, lines) = TranscriptReader::open_tail(path, window)?;
            let mut conversation =
                if subagent { Conversation::subagent() } else { Conversation::new() };
            conversation.append(&lines);
            if conversation.len() >= want || reader.at_start() || window >= MAX_BYTES {
                break (reader, conversation);
            }
            window = (window * 4).min(MAX_BYTES);
        };
        let follower = Follower {
            path: path.to_path_buf(),
            cwd: cwd.to_path_buf(),
            reader,
            conversation,
            keep: keep.max(want),
            subagent,
        };
        let update = follower.everything(true);
        Ok((follower, update))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn conversation(&self) -> &Conversation {
        &self.conversation
    }

    /// What was written since the last call. Cheap when nothing was: one `stat`.
    pub fn poll(&mut self) -> io::Result<Update> {
        match self.reader.poll()? {
            Poll::Unchanged => Ok(Update { at_start: self.reader.at_start(), ..Update::default() }),
            Poll::Reset => {
                let want = self.conversation.len().clamp(1, self.keep);
                let (fresh, update) =
                    Follower::open_as(&self.path, &self.cwd, want, self.keep, self.subagent)?;
                *self = fresh;
                Ok(update)
            }
            Poll::Appended(lines) => {
                let queued = self.conversation.queued().to_vec();
                let change = self.conversation.append(&lines);
                let mut update = self.views(&change);
                if self.conversation.queued() != queued.as_slice() {
                    update.queued = Some(self.conversation.queued().to_vec());
                }
                update.dropped = self.conversation.trim_front(self.keep);
                if let Some(first) = self.conversation.entries().first() {
                    self.reader.rewind(first.id);
                }
                update.at_start = self.reader.at_start();
                Ok(update)
            }
        }
    }

    /// Pages in at least `want` older turns, or what is left of the file.
    pub fn older(&mut self, want: usize) -> io::Result<Update> {
        let mut window = TAIL_BYTES;
        let mut change = Change::default();
        while change.prepended < want && !self.reader.at_start() {
            let lines = self.reader.older(window)?;
            let page = self.conversation.prepend(&lines);
            change.prepended += page.prepended;
            window = (window * 2).min(MAX_BYTES);
        }
        self.keep = self.keep.max(self.conversation.len());
        let mut update = self.views(&change);
        update.at_start = self.reader.at_start();
        Ok(update)
    }

    fn everything(&self, reset: bool) -> Update {
        let views: Vec<View> =
            self.conversation.entries().iter().map(|entry| View::of(entry, &self.cwd)).collect();
        Update {
            reset,
            appended: views,
            need: self.conversation.need(),
            at_start: self.reader.at_start(),
            worked: worked(self.conversation.entries().iter()),
            queued: Some(self.conversation.queued().to_vec()),
            ..Update::default()
        }
    }

    fn views(&self, change: &Change) -> Update {
        let entries = self.conversation.entries();
        let view = |entry: &Entry| View::of(entry, &self.cwd);
        let shown = entries
            .iter()
            .take(change.prepended)
            .chain(entries.iter().rev().take(change.appended))
            .chain(change.updated.iter().filter_map(|id| self.conversation.get(*id)));
        Update {
            worked: worked(shown),
            prepended: entries.iter().take(change.prepended).map(view).collect(),
            appended: entries.iter().rev().take(change.appended).rev().map(view).collect(),
            updated: change
                .updated
                .iter()
                .filter_map(|id| self.conversation.get(*id))
                .map(view)
                .collect(),
            need: self.conversation.need(),
            ..Update::default()
        }
    }
}

/// The turns among `entries` that say how long the agent worked on them.
fn worked<'a>(entries: impl Iterator<Item = &'a Entry>) -> Vec<(TurnId, u64)> {
    entries.filter_map(|entry| Some((entry.id, entry.worked_ms?))).collect()
}

/// The images a message names that exist, relative paths taken from the worktree.
pub fn pictures_in(text: &str, cwd: &Path) -> Vec<PathBuf> {
    text.split_whitespace()
        .map(|word| word.trim_matches(|c: char| "`()[]{},;:\"'".contains(c)))
        .filter(|word| is_picture(word))
        .filter_map(|word| {
            let path = match Path::new(word).is_absolute() || word.starts_with('/') {
                true => PathBuf::from(word),
                false => cwd.join(word.trim_start_matches("./")),
            };
            // Looking at a share on another machine hands it the user's Windows credentials.
            (!hangar_core::links::remote(&path) && path.is_file()).then_some(path)
        })
        .take(PICTURES)
        .collect()
}

/// Whether a path names a picture by its suffix.
pub fn is_picture_path(path: &Path) -> bool {
    is_picture(&path.to_string_lossy())
}

fn is_picture(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    PICTURE_SUFFIX.iter().any(|suffix| lower.ends_with(suffix)) && !lower.starts_with("http")
}

#[cfg(test)]
mod tests {
    use super::*;
    use hangar_core::chat::{self, Speaker};
    use std::fs;
    use std::io::Write;

    #[test]
    fn a_picture_on_another_machine_is_never_looked_at() {
        let text = r"//attacker/s/a.png /??/UNC/attacker/s/b.png \\attacker\s\c.png";
        assert!(pictures_in(text, Path::new("/w")).is_empty());
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir()
                .join(format!("hangar-chat-window-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
        fn file(&self) -> PathBuf {
            self.0.join("s.jsonl")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Turn `n` of a made-up transcript, followed by a request blob as real ones have.
    fn said(n: usize) -> String {
        let (kind, text) = match n % 2 {
            0 => ("user", format!("pregunta {n}")),
            _ => ("assistant", format!("respuesta **{n}** con relleno {}", "x".repeat(300))),
        };
        let turn = format!(
            r#"{{"type":"{kind}","message":{{"content":[{{"type":"text","text":"{text}"}}]}},"timestamp":"2026-11-27T10:00:00.000Z"}}"#
        );
        let blob = r#"{"type":"api-request-blob","blob":"zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"}"#;
        format!("{turn}\n{blob}\n")
    }

    fn said_text(n: usize) -> String {
        chat::parse(&said(n)).pop().map(|turn| turn.text).unwrap_or_default()
    }

    fn transcript(scratch: &Scratch, turns: usize) -> PathBuf {
        let file = scratch.file();
        fs::write(&file, (0..turns).map(said).collect::<String>()).unwrap();
        file
    }

    fn append(path: &Path, text: &str) {
        let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn whole(path: &Path) -> Vec<Turn> {
        chat::parse(&fs::read_to_string(path).unwrap())
    }

    #[test]
    fn a_long_pasted_block_is_not_folded_to_its_first_lines() {
        let scratch = Scratch::new("pasted");
        let json = (0..40).map(|i| format!("  {{\"id\": {i}}}")).collect::<Vec<_>>();
        let json = format!("[\n{}\n]", json.join(",\n"));
        let typed = format!("mirá esto\n\n<pasted_content id=\"p1\">\n{json}\n</pasted_content>");
        let line = serde_json::json!({"type":"user","origin":{"kind":"human"},
            "timestamp":"2026-12-02T10:00:00.000Z","message":{"content":typed}});
        fs::write(scratch.file(), format!("{line}\n")).unwrap();
        let (_, update) = Follower::open(&scratch.file(), &scratch.0, 10, 200).unwrap();
        let view = update.appended.last().unwrap();
        assert!(view.lines >= crate::window::FOLD_FROM, "long enough to fold: {}", view.lines);
        assert!(view.folded.is_empty(), "its card replaces the first lines");
        let card = view.blocks.iter().find_map(|block| match block {
            Block::Code { language, body } if language == crate::harness::PASTED => {
                crate::pasted::card(body)
            }
            _ => None,
        });
        assert!(card.as_deref().is_some_and(|l| l.starts_with("JSON · 42 líneas · ")), "{card:?}");
    }

    #[test]
    fn it_opens_at_the_end_with_the_turns_asked_for() {
        let scratch = Scratch::new("open");
        let file = transcript(&scratch, 3_000);
        let (follower, update) = Follower::open(&file, &scratch.0, 40, 200).unwrap();
        assert!(update.reset);
        assert!(update.appended.len() >= 40, "{}", update.appended.len());
        assert!(update.appended.len() < 3_000, "the whole file was not read");
        assert!(!update.at_start);
        assert_eq!(update.appended.last().unwrap().turn.text, said_text(2_999));
        assert!(follower.conversation().len() >= 40);
        let first = &update.appended[0];
        assert!(!first.blocks.is_empty(), "the markdown is parsed before it reaches the UI");
    }

    #[test]
    fn a_new_turn_is_the_only_thing_an_update_carries() {
        let scratch = Scratch::new("append");
        let file = transcript(&scratch, 500);
        let (mut follower, _) = Follower::open(&file, &scratch.0, 80, 200).unwrap();
        assert!(follower.poll().unwrap().is_empty(), "nothing was written");
        append(&file, &said(500));
        let update = follower.poll().unwrap();
        assert_eq!(update.appended.len(), 1, "one new turn, not the window again");
        assert!(update.updated.is_empty() && update.prepended.is_empty() && !update.reset);
        assert_eq!(update.appended[0].turn.text, said_text(500));
    }

    #[test]
    fn a_tool_answer_redraws_only_the_turn_that_asked() {
        let scratch = Scratch::new("answer");
        let file = transcript(&scratch, 10);
        let (mut follower, _) = Follower::open(&file, &scratch.0, 5, 200).unwrap();
        append(
            &file,
            "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"tool_use\",\"id\":\"t1\",\"name\":\"Bash\",\"input\":{\"command\":\"cargo test\"}}]}}\n",
        );
        let asked = follower.poll().unwrap();
        assert_eq!(asked.appended.len(), 1);
        let steps = asked.appended[0].steps.clone().unwrap();
        assert_eq!((steps.tools, steps.waiting), (1, 1));
        assert_eq!(steps.last.as_deref(), Some("Bash(cargo test)"));

        append(
            &file,
            "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"tool_result\",\"tool_use_id\":\"t1\",\"is_error\":true,\"content\":\"falló\"}]}}\n",
        );
        let answered = follower.poll().unwrap();
        assert!(answered.appended.is_empty());
        assert_eq!(answered.updated.len(), 1);
        assert_eq!(answered.updated[0].id, asked.appended[0].id);
        let steps = answered.updated[0].steps.clone().unwrap();
        assert_eq!((steps.failed, steps.waiting), (1, 0));
        assert_eq!(steps.label(), "1 herramienta · 1 falló");
    }

    #[test]
    fn paging_back_reaches_the_first_turn_with_nothing_lost_or_repeated() {
        let scratch = Scratch::new("older");
        let file = transcript(&scratch, 1_200);
        let (mut follower, update) = Follower::open(&file, &scratch.0, 30, 100).unwrap();
        let mut shown: Vec<View> = update.appended;
        loop {
            let page = follower.older(30).unwrap();
            let mut prepended = page.prepended;
            if prepended.is_empty() {
                assert!(page.at_start);
                break;
            }
            prepended.append(&mut shown);
            shown = prepended;
        }
        let drawn: Vec<Turn> = shown.into_iter().map(|view| view.turn).collect();
        assert_eq!(drawn, whole(&file));
    }

    #[test]
    fn following_for_long_keeps_a_bounded_window_and_pages_the_rest_back() {
        let scratch = Scratch::new("bounded");
        let file = transcript(&scratch, 20);
        let (mut follower, _) = Follower::open(&file, &scratch.0, 20, 25).unwrap();
        let mut dropped = Vec::new();
        for n in 20..40 {
            append(&file, &said(n));
            dropped.extend(follower.poll().unwrap().dropped);
        }
        assert_eq!(follower.conversation().len(), 25);
        assert_eq!(dropped.len(), 15);
        let page = follower.older(1_000).unwrap();
        assert_eq!(page.prepended.len(), 15, "the dropped turns come back, once each");
        assert_eq!(page.prepended.iter().map(|view| view.id).collect::<Vec<_>>(), dropped);
        assert!(page.at_start);
        assert_eq!(follower.conversation().turns(), whole(&file));
    }

    #[test]
    fn a_rewritten_transcript_starts_the_view_over() {
        let scratch = Scratch::new("reset");
        let file = transcript(&scratch, 30);
        let (mut follower, _) = Follower::open(&file, &scratch.0, 10, 100).unwrap();
        fs::write(&file, said(0)).unwrap();
        let update = follower.poll().unwrap();
        assert!(update.reset);
        assert_eq!(update.appended.len(), 1);
        assert_eq!(update.appended[0].turn.speaker, Speaker::User);
    }

    #[test]
    fn the_footer_travels_with_every_update() {
        let scratch = Scratch::new("need");
        let file = transcript(&scratch, 2);
        let (mut follower, update) = Follower::open(&file, &scratch.0, 2, 10).unwrap();
        assert_eq!(update.need, None);
        append(
            &file,
            "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"listo\\n⏭️ Te necesito para: aprobar el PR\"}]}}\n",
        );
        assert_eq!(follower.poll().unwrap().need, Some(Need::Something("aprobar el PR".into())));
    }

    #[test]
    fn a_picture_is_shown_only_when_it_is_in_the_worktree() {
        let scratch = Scratch::new("pictures");
        fs::write(scratch.0.join("shot.png"), b"png").unwrap();
        let found = pictures_in("mirá `shot.png` y missing.png y https://x/y.png", &scratch.0);
        assert_eq!(found, vec![scratch.0.join("shot.png")]);
    }

    #[test]
    fn a_subagent_is_followed_with_its_sidechain_turns() {
        let scratch = Scratch::new("subagent");
        let file = scratch.file();
        let line = "{\"isSidechain\":true,\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"plan listo\"}]}}
";
        fs::write(&file, line).unwrap();
        let (_, session) = Follower::open(&file, &scratch.0, 5, 10).unwrap();
        assert!(session.appended.is_empty());
        let (mut follower, update) = Follower::open_subagent(&file, &scratch.0, 5, 10).unwrap();
        assert_eq!(update.appended[0].turn.text, "plan listo");
        fs::write(&file, "").unwrap();
        assert!(follower.poll().unwrap().reset);
        append(&file, line);
        let again = follower.poll().unwrap();
        assert_eq!(again.appended.len(), 1, "after a reset it is still a subagent view");
    }

    #[test]
    fn a_picture_s_mark_is_left_out_of_what_is_drawn() {
        assert_eq!(without_image_marks("mirá [Image #4] esto"), "mirá  esto");
        assert_eq!(without_image_marks("[Image #12]"), "");
        assert_eq!(without_image_marks("[Image #x] queda"), "[Image #x] queda");
        let scratch = Scratch::new("marks");
        let file = scratch.file();
        let line = "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"mirá [Image #1]\"},{\"type\":\"image\",\"source\":{\"type\":\"base64\",\"media_type\":\"image/png\",\"data\":\"AAAA\"}}]}}
";
        fs::write(&file, line).unwrap();
        let (_, update) = Follower::open(&file, &scratch.0, 5, 10).unwrap();
        let view = &update.appended[0];
        assert_eq!(view.turn.text, "mirá [Image #1]", "the turn keeps what was written");
        assert_eq!(view.blocks, md::blocks("mirá"));
    }

    #[test]
    fn a_harness_row_carries_its_kind_and_no_markdown() {
        let scratch = Scratch::new("harness");
        let file = scratch.file();
        fs::write(
            &file,
            "{\"type\":\"user\",\"message\":{\"content\":\"<bash-input>ls</bash-input>\"}}
",
        )
        .unwrap();
        let (_, update) = Follower::open(&file, &scratch.0, 5, 10).unwrap();
        let view = &update.appended[0];
        assert_eq!(view.harness, Some(Harness::Shell { input: "ls".into() }));
        assert!(view.blocks.is_empty());
    }

    #[test]
    fn a_long_message_carries_its_folded_opening_and_a_short_one_none() {
        let long: String = (1..=30).map(|n| format!("línea {n}\n")).collect();
        let blocks = folded_blocks(&long);
        assert!(!blocks.is_empty());
        let shown = format!("{blocks:?}");
        assert!(shown.contains("línea 12") && !shown.contains("línea 13"), "{shown}");
        let short: String = (1..FOLD_FROM).map(|n| format!("l{n}\n")).collect();
        assert!(folded_blocks(&short).is_empty(), "23 lines show whole");
        let fenced = format!("```\n{long}```");
        assert!(matches!(folded_blocks(&fenced).as_slice(), [Block::Code { .. }]));
    }

    #[test]
    fn the_steps_line_counts_what_happened() {
        assert_eq!(StepsLine::of(&[]), None);
        let line = StepsLine { tools: 3, thoughts: 1, ..StepsLine::default() };
        assert_eq!(line.label(), "3 herramientas · 1 pensamiento");
    }
}
