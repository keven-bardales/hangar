//! Chat mode in the main area: the focused session read as its conversation, with a box that
//! types into its terminal the way the GTK conversation view does. The terminal stays attached
//! underneath, so Ctrl+Shift+H goes back to it with nothing lost.

use hangar_chat::links::{self, Site};
use hangar_chat::md::{Block, PATH_LINK};
use hangar_chat::{DiffLine, Harness, Mark, Need, Preview, Speaker, Step, TurnId, View};
use hangar_core::platform::recorder::Recorder;
use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::text_editor::{Binding, KeyPress};
use iced::widget::{
    Space, button, column, container, image, mouse_area, responsive, rich_text, row, rule,
    scrollable, sensor, span, stack, text, text_editor, text_input, tooltip,
};
use iced::{Border, Color, Element, Font, Length, Task, font, keyboard};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[path = "../chat/panels.rs"]
mod panels;
#[path = "chat_side.rs"]
mod rails;
#[path = "subagents.rs"]
mod subagents;

use super::shell::{fill, hover_tip, icon_flat, subtle_rule, tip_box, tip_box_owned};
use super::{App, Message, UI_MEDIUM, UI_STRONG, background, color, later};
use crate::chat::hover::SYMBOL_LINK;
use crate::chat::markup::{self, Piece};
use crate::chat::select::{self, Gesture, LineKey, Selectable};
use crate::chat::smooth::Verdict;
use crate::chat::status::{Source as StatusSource, Status};
use crate::chat::voice;
use crate::chat::worker::{Agent, Command, Event, Requests, Source, Watch};
use crate::chat::{
    Item, Search, Thread, attach, clock, code, components, list, media, owned, prompt, side, slash,
    tools_label,
};
use crate::controls;
use crate::icons::{self, Icon};
use crate::terminal_view::MONO;
use crate::tokens::Theme as Palette;
use crate::typography as ty;
use iced::widget::text::LineHeight;

/// The media panel's width beside the turns, as `media.rs` draws it.
const MEDIA_PANEL: f32 = 300.0;
/// The tallest the spoken presentation above the box grows; a taller visual scrolls.
const PRESENTATION_HEIGHT: f32 = 420.0;
/// How far above and below the viewport turns are still drawn. Every turn drawn is laid out
/// and painted on every scroll frame, so the margin is as small as scrolling a frame or two
/// ahead of the list's report allows.
pub(super) const OVERDRAW: f32 = 300.0;
/// How far the list scrolls before it reports, which rebuilds the whole window: a third of
/// the margin, so what scrolls into view was already drawn.
const REPORT_EVERY: f32 = OVERDRAW / 3.0;
/// The viewport assumed before the list first reports its size.
const FIRST_VIEWPORT: f32 = 900.0;
/// Older turns paged in when the top comes near.
const PAGE: usize = 40;
/// How close to the oldest loaded turn paging starts.
const NEAR_TOP: f32 = 400.0;
/// The most of a tool's answer drawn when it is opened.
const ANSWER_CHARS: usize = 6_000;
/// How long the pointer rests on a link before its popover opens.
const HOVER_DELAY: Duration = Duration::from_millis(500);
/// Lines a path's popover shows around its target.
const HOVER_AROUND: u32 = 4;
/// The most lines of a diff drawn inline; the rest opens in the editor.
const DIFF_LINES: usize = 300;
/// The lines of a read shown inline.
const FILE_LINES: usize = 12;
/// A code block longer than this folds to its opening, as a long message does.
const CODE_FOLD_FROM: usize = 20;
/// The lines a folded code block shows.
const CODE_FOLDED: usize = 12;
/// Pictures a turn draws as thumbnails; the rest wait behind "+N más".
const TURN_PICTURES: usize = 8;
/// The minimap's width beside the list.
const MINIMAP_WIDTH: f32 = 10.0;
/// "En esta conversación" opened as a panel, when the pane is too narrow for the rails.
const RAIL_PANEL: f32 = 280.0;
/// The most a dictation records before it stops itself.
const RECORDING: Duration = Duration::from_secs(180);
/// The room between the blocks of a message, T3 Code's 0.65 rem.
const BLOCK_GAP: f32 = 10.0;
/// The room above a heading that follows another block.
const HEADING_ABOVE: f32 = 20.0;
/// The column a list's markers take.
const LIST_INDENT: f32 = 20.0;
/// The line of a code block, looser than a label so long code reads.
const CODE_LINE: LineHeight = LineHeight::Relative(1.375);
/// How long the terminal is given to draw each step of a `/rewind`.
const REWIND_WAIT: Duration = Duration::from_millis(900);
/// The pause between the arrows that walk `/rewind`'s list and the Enter that picks.
const REWIND_KEY: Duration = Duration::from_millis(200);
/// Claude Code reads a burst as a paste and keeps a CR inside it as text, so the CR that
/// submits comes on its own a moment later, as the GTK window does.
const ENTER_DELAY: Duration = Duration::from_millis(300);
/// How often the prompt is read while Claude Code has not shown all of a message yet.
const ECHO_POLL: Duration = Duration::from_millis(100);
/// How long the prompt is read that often: nearly every message shows within it.
const ECHO_WAIT: Duration = Duration::from_secs(5);
/// How often the prompt is read after [`ECHO_WAIT`], while a message still has not shown.
const ECHO_POLL_SLOW: Duration = Duration::from_millis(500);
/// The longest wait for the prompt to show a message before it is given up on. No Enter is
/// pressed meanwhile, so waiting is safe: a daemon busy with many sessions hands over a long
/// paste and the screen that shows it many seconds late.
pub(super) const ECHO_WAIT_MAX: Duration = Duration::from_secs(60);
/// How often the screen is read while a message waits to be typed.
const READY_POLL: Duration = Duration::from_millis(200);
/// The longest a message waits to be typed while its session wakes, a dialog is on screen or
/// an earlier message is still on its way.
pub(super) const READY_WAIT: Duration = Duration::from_secs(120);
/// The longest a message waits for the input box of a session that is awake and asks nothing;
/// after it the message is typed anyway, as when no screen can be read.
pub(super) const BOX_WAIT: Duration = Duration::from_secs(30);
/// How old a message still waiting to be typed is when the clock settles it: past the longest
/// its own looks wait, [`READY_WAIT`] then [`BOX_WAIT`].
const TYPE_OVERDUE: Duration = Duration::from_secs(160);
/// How old a typed message still not let go is when the clock gives up on it: past the
/// longest wait to be typed, [`ECHO_WAIT_MAX`] and every Enter retry.
const SEND_OVERDUE: Duration = Duration::from_secs(360);
/// How long after Enter the prompt is first looked at again; each later look waits twice as
/// long, up to [`ENTER_CHECK_MAX`], for a Claude Code too busy to read the key at once.
const ENTER_CHECK: Duration = Duration::from_millis(1000);
/// The longest wait between two Enters, so one pressed after a busy spell comes soon after it.
const ENTER_CHECK_MAX: Duration = Duration::from_secs(8);
/// How many more times Enter is pressed while the message stays in the prompt. Together they
/// cover about 90 seconds: Claude Code ignores Enter while its Stop hooks run after a reply, and
/// a hook may take a minute.
pub(super) const ENTER_RETRIES: u8 = 12;
/// How many times a message that did not go is sent again on its own before he is asked.
pub(super) const AUTO_RETRIES: u8 = 3;
/// The wait before the first of those retries; each later one waits three times longer.
const RETRY_FIRST: Duration = Duration::from_secs(5);

/// How long to wait before sending a message again on its own for the `done` + 1th time.
pub(super) fn retry_wait(done: u8) -> Duration {
    RETRY_FIRST.saturating_mul(3u32.saturating_pow(u32::from(done)))
}

/// How long to wait before looking at the prompt again after Enter number `retried` + 2.
pub(super) fn enter_wait(retried: u8) -> Duration {
    let doubled = ENTER_CHECK.saturating_mul(2u32.saturating_pow(u32::from(retried) + 1));
    doubled.min(ENTER_CHECK_MAX)
}
/// How many rows at the bottom of the screen hold Claude Code's prompt, a long message
/// wrapped over many rows included.
const PROMPT_ROWS: usize = 40;

/// What a message types into Claude Code's prompt, to find it there before and after Enter.
pub(super) fn typed_for(
    said: &str,
    staged: &[PathBuf],
    pasted: usize,
) -> crate::chat::prompt::Typed {
    let name = |p: &&PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned());
    let (pictures, files): (Vec<&PathBuf>, Vec<&PathBuf>) =
        staged.iter().partition(|p| crate::app::terminal::paste::is_picture(p));
    let pictures = pictures.iter().filter_map(name).collect();
    let files = files.iter().filter_map(name).collect();
    let mut typed = crate::chat::prompt::Typed::new(said, pictures, files);
    typed.pasted = pasted;
    typed
}

/// The wait before Enter, longer for a long message: the terminal hands Claude Code a long
/// paste in pieces, and an Enter that arrives among them is read as part of it.
fn enter_delay(bytes: usize) -> Duration {
    ENTER_DELAY + Duration::from_millis((bytes as u64 / 40).min(1200))
}

/// The empty box, as T3 Code's "Ask anything" with what it can do. Hangar has no "@" file
/// picker, so only "/" is named; Ctrl+V pastes a picture.
pub const PLACEHOLDER: &str = "Escribí lo que quieras · / comandos";

/// The keys of the row under the box: what they send and what they are called.
const KEY_ROW: [(&str, &str, &[u8]); 6] = [
    ("Esc", "Interrumpir al agente", b"\x1b"),
    ("Enter", "Enter solo, para una pregunta que lo espera", b"\r"),
    ("⇧Tab", "Cambiar de modo", b"\x1b[Z"),
    ("↑", "Mover la selección", b"\x1b[A"),
    ("↓", "Mover la selección", b"\x1b[B"),
    ("Ctrl+C", "Cortar lo que está corriendo", b"\x03"),
];

/// Which conversation of a session is open in chat mode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Open {
    #[default]
    Session,
    /// A subagent, by its agent id.
    Agent(String),
    /// A background command's output, by its id.
    Output(String),
}

/// Where the list is scrolled, from the bottom, as the list last said.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    pub offset: f32,
    pub viewport: f32,
    pub content: f32,
}

/// The turn he reads while away from the end, so turns that arrive or change height below it
/// do not move it on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Kept in the subagent's conversation rather than the session's.
    sub: bool,
    /// The first turn of the row at the top of the list.
    turn: TurnId,
    /// The height from that row's top to the end of the conversation.
    to_end: f32,
    /// The thread's version this was worked out on.
    version: (u64, usize, usize, usize, usize),
    /// The height of the cards under the turns, part of `to_end`.
    cards: f32,
}

/// Closer to the end than this, the list follows the conversation instead of keeping a turn.
const AT_END: f32 = 1.0;

/// A picture inside a transcript line: the file, the line's byte offset, which image of that
/// line, and its encoded length.
pub type ImageKey = (PathBuf, u64, usize, usize);

#[derive(Clone, Debug)]
pub enum Picture {
    Loading,
    Ready(image::Handle),
    Failed,
}

/// The most pictures kept decoded; the least recently drawn go first past it.
const PICTURES_KEPT: usize = 48;

/// Pictures read out of transcripts, by where they are, holding at most [`PICTURES_KEPT`]: a
/// long session's screenshots would otherwise all stay decoded in memory.
#[derive(Debug, Default)]
pub struct PictureCache {
    entries: HashMap<ImageKey, (Picture, std::cell::Cell<u64>)>,
    tick: std::cell::Cell<u64>,
}

impl PictureCache {
    fn touch(&self) -> u64 {
        let now = self.tick.get() + 1;
        self.tick.set(now);
        now
    }

    /// The picture, marked as just used.
    pub fn get(&self, key: &ImageKey) -> Option<&Picture> {
        let (picture, used) = self.entries.get(key)?;
        used.set(self.touch());
        Some(picture)
    }

    pub fn contains_key(&self, key: &ImageKey) -> bool {
        self.entries.contains_key(key)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Keeps `picture`, dropping the least recently used finished ones past the limit. A
    /// picture still loading stays, so its answer has somewhere to land.
    pub fn insert(&mut self, key: ImageKey, picture: Picture) {
        let now = self.touch();
        self.entries.insert(key, (picture, std::cell::Cell::new(now)));
        while self.entries.len() > PICTURES_KEPT {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, (p, _))| !matches!(p, Picture::Loading))
                .min_by_key(|(_, (_, used))| used.get())
                .map(|(k, _)| k.clone());
            match oldest {
                Some(key) => self.entries.remove(&key),
                None => break,
            };
        }
    }
}

/// One session's chat mode.
#[derive(Default)]
pub struct ChatSession {
    pub on: bool,
    pub main: Thread,
    pub requests: Option<Requests>,
    pub failed: Option<String>,
    pub agents: Vec<Agent>,
    pub commands: Vec<Command>,
    pub status: Option<Status>,
    pub open: Open,
    /// The open subagent's conversation.
    pub sub: Thread,
    pub sub_requests: Option<Requests>,
    pub sub_failed: Option<String>,
    /// The open command's output.
    pub output: String,
    pub draft: text_editor::Content,
    pub search: Option<Search>,
    pub scroll: Scroll,
    pub copied: Option<TurnId>,
    /// Which of his earlier prompts Up brought back into the box, newest 0.
    pub recall: Option<usize>,
    /// "Editar" on an earlier message of his: the box holds its words, and sending goes back
    /// to it with `/rewind` first.
    pub rewind: Option<crate::chat::history::Rewind>,
    /// A `/rewind` under way, with the edited words it sends once the terminal is back there.
    pub rewinding: Option<(crate::chat::history::Rewind, String)>,
    /// The newest turn he saw on his last visit to this conversation, read once when it loads:
    /// "Nuevo desde tu última visita" goes above the turn after it.
    pub visit_mark: Option<TurnId>,
    /// The visit mark was read for the transcript now loaded.
    pub visit_read: bool,
    /// The newest turn last written as seen.
    pub seen_saved: Option<TurnId>,
    /// Drafts he set aside, newest last, kept in the state folder.
    pub stash: Vec<String>,
    pub stash_loaded: bool,
    /// The list of set-aside drafts is open above the box.
    pub stash_open: bool,
    /// The picture viewer shows its picture zoomable, dragged around instead of closed.
    pub zoomed: bool,
    /// The model and effort pickers are open above the box.
    pub pickers_open: bool,
    /// "Push" is running, and what the last one answered.
    pub pushing: bool,
    pub pushed: Option<Result<String, String>>,
    /// The newest turn when he scrolled away from the end, while he is away: the pill back to
    /// the end counts the messages after it.
    pub left_end: Option<TurnId>,
    /// The turn he reads away from the end; `None` at the end or right after a jump.
    pub place: Option<Place>,
    /// The code block whose "Copiar" was pressed last, which shows a check mark.
    pub copied_code: Option<(TurnId, usize)>,
    /// When the last key went to the trust dialog, and the screen it was pressed on.
    pub trust_keyed_ms: u64,
    pub trust_seen: Vec<String>,
    pub note: Option<String>,
    /// The "/" list's commands, read once per session; `None` until read.
    pub slash: Option<Vec<slash::Command>>,
    pub slash_reading: bool,
    /// The highlighted row of the "/" list.
    pub slash_at: usize,
    /// Esc closed the list for what is typed now.
    pub slash_closed: bool,
    /// Failed background tasks he opened, by id: they leave the strip once seen.
    pub seen_failed: std::collections::HashSet<String>,
    /// The list of finished background tasks is open above the strip.
    pub finished_open: bool,
    /// Inline previews read back from the transcript, by file and line.
    pub previews: HashMap<PreviewKey, Loaded>,
    /// What is selected in the conversation, across lines and turns.
    pub selection: Option<Selection>,
    /// The button is down: moving over a line extends the selection.
    pub selecting: bool,
    /// What the last Ctrl+C put on the clipboard.
    pub last_copy: Option<String>,
    /// The link the pointer rests on, and what its popover shows once it is ready.
    pub hover: Option<Hover>,
    /// The turn the pointer is over, which Ctrl+E folds.
    pub pointed: Option<TurnId>,
    /// The row of keys for the agent is shown under the box.
    pub keys_open: bool,
    /// The box is drawn tall, to read and scroll a long prompt.
    pub box_tall: bool,
    /// Space held in the empty box: Claude Code's dictation, read back from its input line.
    pub voice: Option<crate::chat::voice::Voice>,
    /// Names in code already looked up, by name, for this session.
    pub symbols: HashMap<String, HoverBody>,
    /// The captures and the pull request drawn under the turns.
    pub work: super::chat_work::Reading,
    /// The media panel is open beside the turns.
    pub media_open: bool,
    /// Everything the conversation shared, once read; `None` until the panel first opens.
    pub media: Option<Vec<hangar_chat::media::Shared>>,
    /// The pictures the viewer walks through, and which one it shows.
    pub gallery: Vec<super::media::Pic>,
    pub gallery_at: Option<usize>,
    /// The viewer's picture is still being read out of the transcript.
    pub gallery_wait: Option<ImageKey>,
    /// "En esta conversación" is open as a panel, on a pane too narrow for the rails.
    pub rail_open: bool,
    /// The "Subagentes" sidebar is open beside the turns.
    pub subagents_open: bool,
    /// The sections of the rails he folded, by [`RailSection`].
    pub rail_folded: std::collections::HashSet<RailSection>,
    /// What he sent that the transcript has not shown yet, drawn at once as "enviando…".
    pub sending: Vec<Sending>,
    /// Copies of the files and pictures he attached, shown above the box until the message
    /// goes; sending pastes them into Claude Code after his words.
    pub staged: Vec<PathBuf>,
    /// Long text he pasted, shown above the box as a chip named by what it holds instead of
    /// filling the box; sending pastes it into Claude Code after his words.
    pub pasted: Vec<Pasted>,
    /// The unsent box kept from an earlier run was put back, or there was none.
    pub draft_restored: bool,
    /// What the box held when it was last written to the state folder.
    pub draft_saved: Option<super::chat_draft::Draft>,
    /// When the view first found no transcript to read, for "Iniciando Claude Code…" to turn
    /// into "Claude Code espera en la terminal" after [`STARTING`].
    pub starting_since: std::cell::Cell<Option<u64>>,
}

/// Text he pasted that was too long for the box, kept whole until the message goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pasted {
    pub text: std::sync::Arc<String>,
    /// "JSON · 4.312 líneas · 69 KB", from [`hangar_chat::pasted::label`].
    pub label: String,
}

/// A message he sent, shown before Claude Code writes it to the transcript, as T3 Code's
/// optimistic messages are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sending {
    pub said: String,
    /// The newest turn when it was sent: only a turn after it can be this message.
    pub after: Option<TurnId>,
    pub at_ms: u64,
    /// The names of the files sent with it, which Claude Code adds to his words as
    /// `[Image #N]` or the file.
    pub files: Vec<String>,
    /// The long pastes and the files that go after his words, kept to type them once Claude
    /// Code is ready, to type them again and to copy them.
    pub pasted: Vec<Pasted>,
    pub staged: Vec<PathBuf>,
    pub phase: Phase,
    /// The milliseconds it waited on a screen with no input box and no dialog.
    pub box_waited: u64,
    /// When it was last sent on its way, by him or by a retry: the clock's waits count from it.
    pub tried_ms: u64,
    /// How many times it was sent again on its own after it did not go.
    pub auto_retries: u8,
    /// When it is sent again on its own, while it did not go and retries are left.
    pub retry_ms: Option<u64>,
}

/// How far a sent message got on its way into Claude Code's prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Not typed yet: its session wakes or starts, a dialog is on screen, or an earlier
    /// message is still on its way.
    Waiting,
    /// Typed into the prompt; Enter goes once the prompt shows it whole.
    Typed,
    /// Enter was pressed, and the prompt is watched until it lets the message go.
    Entered,
    /// The prompt let it go; the transcript does not show it yet.
    Sent,
    /// Given up on, for the reason its bubble gives.
    Failed(Unsent),
}

/// Why a message was given up on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsent {
    /// Claude Code's prompt holds it: it never showed whole there, or stayed after every Enter.
    Kept,
    /// It was never typed: Claude Code did not show its input box in time.
    NotTyped,
    /// It was never typed: a dialog stayed on the terminal's screen.
    Asked,
    /// It was never typed: an earlier message is still in the prompt, or on its way there.
    Behind,
}

impl Unsent {
    /// What the bubble says under the message.
    fn note(self) -> &'static str {
        match self {
            Unsent::Kept => UNSENT,
            Unsent::NotTyped => {
                "No se pudo enviar: Claude Code no mostró su cuadro de texto. Revisa la terminal o reintenta."
            }
            Unsent::Asked => {
                "No se pudo enviar: Claude Code espera una respuesta. Contéstala y reintenta."
            }
            Unsent::Behind => {
                "No se pudo enviar: hay un mensaje anterior sin enviar en la terminal. Reintenta ese primero."
            }
        }
    }
}

impl Sending {
    /// A message with nothing attached, waiting to be typed.
    pub fn new(said: &str, after: Option<TurnId>, at_ms: u64) -> Sending {
        Sending {
            said: said.to_string(),
            after,
            at_ms,
            files: Vec::new(),
            pasted: Vec::new(),
            staged: Vec::new(),
            phase: Phase::Waiting,
            box_waited: 0,
            tried_ms: at_ms,
            auto_retries: 0,
            retry_ms: None,
        }
    }

    pub fn failed(&self) -> bool {
        matches!(self.phase, Phase::Failed(_))
    }

    /// Not typed yet, typed and not yet let go by the prompt, or to be sent again on its own.
    pub fn on_its_way(&self) -> bool {
        matches!(self.phase, Phase::Waiting | Phase::Typed | Phase::Entered) || self.retrying()
    }

    /// It did not go, and the chat sends it again on its own before asking him.
    pub fn retrying(&self) -> bool {
        self.failed() && self.retry_ms.is_some()
    }

    /// Whether the bubble still shows: always while the message is on its way or failed, so
    /// his words are never lost, and for [`SENDING_KEPT_MS`] once the prompt let it go.
    fn kept(&self, now_ms: u64) -> bool {
        self.phase != Phase::Sent || now_ms < self.tried_ms + SENDING_KEPT_MS
    }

    /// What typing it puts in the prompt, to find it there.
    fn typed(&self) -> crate::chat::prompt::Typed {
        let mut typed = typed_for(&self.said, &self.staged, self.pasted.len());
        typed.sent_at = self.at_ms;
        typed
    }

    /// His words and every long paste, as "Copiar" puts them on the clipboard.
    pub(super) fn copied(&self) -> String {
        let pastes = self.pasted.iter().map(|p| p.text.as_str());
        let parts: Vec<&str> =
            std::iter::once(self.said.as_str()).chain(pastes).filter(|p| !p.is_empty()).collect();
        parts.join("\n\n")
    }
}

/// How long a sent message waits as "enviando…" before it is given up on: a message Claude
/// Code takes as a command or a keypress never shows as his message.
const SENDING_KEPT_MS: u64 = 120_000;
/// Under a sent message Claude Code's prompt kept after every Enter.
const UNSENT: &str =
    "No se pudo enviar: el mensaje quedó escrito en la terminal. Presiona Enter ahí o reintenta.";
/// How long Claude Code is given to start before the view says it waits in the terminal.
const STARTING: u64 = 10_000;
/// The room the list's own note takes under "Claude Code espera en la terminal".
const STARTING_NOTE: f32 = 24.0;

impl ChatSession {
    /// Drops what the transcript or Claude Code's queue now shows as his.
    pub(super) fn settle_sending(&mut self, now_ms: u64) {
        let thread = &self.main;
        let queued = &thread.queued;
        self.sending.retain(|sent| {
            let said = unpasted(&sent.said);
            let shown =
                thread.turns.iter().rev().take_while(|v| Some(v.id) > sent.after).any(|view| {
                    let words = unpasted(&his_words(view));
                    let same = match sent.files.is_empty() {
                        // A message typed twice into the prompt went out as one doubled turn.
                        true => words == said || (said.len() >= HELD_IN && words.contains(&said)),
                        // Claude Code puts the pictures' placeholders after his words.
                        false => words.starts_with(&said),
                    };
                    view.turn.speaker == Speaker::User && same
                });
            let waiting = queued.iter().any(|q| unpasted(q) == said);
            !shown && !waiting && sent.kept(now_ms)
        });
    }
}

/// How long, without whitespace, a message is before a longer turn of his that holds it
/// counts as it: shorter words show up inside other messages by chance.
const HELD_IN: usize = 32;

/// Text compared the way the transcript keeps it: line ends of one kind, no outer space.
fn same_text(said: &str) -> String {
    said.replace("\r\n", "\n").trim().to_string()
}

/// Text compared with what Claude Code kept: a long paste comes back wrapped in tags, which
/// the transcript reader turns into a block, so fences and spacing do not count.
fn unpasted(said: &str) -> String {
    let fence = format!("```{}", hangar_chat::harness::PASTED);
    hangar_chat::harness::human_text(said)
        .replace(&fence, "")
        .replace("```", "")
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{200B}')
        .collect()
}

/// What a turn of his says: a slash command or shell command as he typed it.
fn his_words(view: &View) -> String {
    match &view.harness {
        Some(Harness::SlashCommand { name, args }) if args.is_empty() => name.clone(),
        Some(Harness::SlashCommand { name, args }) => format!("{name} {args}"),
        Some(Harness::Shell { input }) => format!("! {input}"),
        _ => same_text(&view.turn.text),
    }
}

/// A section of the rails that folds to its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RailSection {
    Messages,
    /// The agent's task list, from its newest `TodoWrite`.
    Todos,
    Files,
    Tasks,
    /// The session's artifacts and documents.
    Artifacts,
    Links,
}

/// A selection from where the button went down to where it is now, as `(line, byte)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: (LineKey, usize),
    pub focus: (LineKey, usize),
}

impl Selection {
    pub fn at(key: LineKey, at: usize) -> Selection {
        Selection { anchor: (key, at), focus: (key, at) }
    }

    fn ordered(&self) -> ((LineKey, usize), (LineKey, usize)) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }

    /// The bytes of a line of `len` bytes it covers, if any.
    pub fn within(&self, key: LineKey, len: usize) -> Option<(usize, usize)> {
        let (start, end) = self.ordered();
        if key < start.0 || key > end.0 {
            return None;
        }
        let from = if key == start.0 { start.1.min(len) } else { 0 };
        let to = if key == end.0 { end.1.min(len) } else { len };
        (from < to).then_some((from, to))
    }
}

/// The pointer resting on a link, and its popover once the delay passed.
#[derive(Clone, Debug, PartialEq)]
pub struct Hover {
    pub key: LineKey,
    pub link: String,
    pub ready: bool,
    pub body: Option<HoverBody>,
}

/// What a popover shows.
#[derive(Clone, Debug, PartialEq)]
pub enum HoverBody {
    /// The lines around a path's target, numbered, with the line it names.
    Lines {
        path: PathBuf,
        first: u32,
        target: Option<u32>,
        lines: Vec<String>,
    },
    /// A web address.
    Address(String),
    Missing(String),
    /// A name in code, found where it is defined.
    Symbol(crate::chat::hover::Found),
    /// A name in code no touched file defines, or no language server answered for.
    Unknown(String),
}

/// Where a preview's text is: the transcript and the byte offset of its line.
pub type PreviewKey = (PathBuf, u64);

/// A preview's text once read.
#[derive(Clone, Debug)]
pub enum Loaded {
    Loading,
    Diff(Vec<Vec<DiffLine>>),
    File(u32, Vec<String>),
    Failed,
}

impl ChatSession {
    /// The commands the "/" list shows for what the box holds, or nothing when it is closed.
    pub fn slash_rows(&self) -> Vec<&slash::Command> {
        let draft = self.draft.text();
        match (&self.slash, slash::typed(draft.trim_end_matches('\n'))) {
            (Some(all), Some(typed)) if !self.slash_closed => slash::matching(all, typed),
            _ => Vec::new(),
        }
    }
}

impl ChatSession {
    pub(super) fn thread(&self) -> &Thread {
        match self.open {
            Open::Session | Open::Output(_) => &self.main,
            Open::Agent(_) => &self.sub,
        }
    }

    fn thread_mut(&mut self) -> &mut Thread {
        match self.open {
            Open::Session | Open::Output(_) => &mut self.main,
            Open::Agent(_) => &mut self.sub,
        }
    }

    /// The height of the cards under the turns.
    fn cards_height(&self) -> f32 {
        match self.open {
            Open::Session => self.work.work.height(),
            _ => 0.0,
        }
    }

    /// How far the list is scrolled from the end of the turns, which the cards push up.
    pub(super) fn turns_offset(&self) -> f32 {
        self.scroll.offset - self.cards_height()
    }

    /// The turn at the top of the list where it last scrolled, unless it is at the end.
    fn place_now(&self) -> Option<Place> {
        if self.scroll.offset <= AT_END {
            return None;
        }
        let thread = self.thread();
        let (items, heights) = thread.items();
        let row = list::top_visible(&heights, self.turns_offset(), viewport_of(self.scroll))?;
        let cards = self.cards_height();
        let turn = thread.turns.get(items.get(row)?.first())?.id;
        Some(Place {
            sub: matches!(self.open, Open::Agent(_)),
            turn,
            to_end: list::to_end(&heights, row) + cards,
            version: thread.version(),
            cards,
        })
    }

    /// How far the list must scroll so the kept turn stays where it was, once the turns or
    /// their heights changed; the place is kept up to date or dropped when its turn is gone.
    fn keep_place(&mut self) -> Option<f32> {
        let place = self.place?;
        let thread = self.thread();
        if place.sub != matches!(self.open, Open::Agent(_)) {
            self.place = None;
            return None;
        }
        let version = thread.version();
        let cards = self.cards_height();
        if version == place.version && cards == place.cards {
            return None;
        }
        let to_end = thread.index_of(place.turn).and_then(|at| {
            let (items, heights) = thread.items();
            let row = items.iter().position(|item| item.holds(at))?;
            Some(list::to_end(&heights, row) + cards)
        });
        let Some(to_end) = to_end else {
            self.place = None;
            return None;
        };
        let grown = to_end - place.to_end;
        self.place = Some(Place { to_end, version, cards, ..place });
        if grown.abs() < 0.5 {
            return None;
        }
        self.scroll.offset = (self.scroll.offset + grown).max(0.0);
        Some(grown)
    }

    fn requests(&self) -> Option<&Requests> {
        match self.open {
            Open::Agent(_) => self.sub_requests.as_ref(),
            _ => self.requests.as_ref(),
        }
    }
}

/// The microphone while it records.
pub struct Dictation {
    pub target: Spoken,
    pub recorder: Recorder,
    pub wav: PathBuf,
    pub seq: u64,
    pub started_ms: u64,
    /// Started by holding F8: releasing it stops, the microphone button does not.
    pub held: bool,
}

/// Where dictated words land: a conversation's box, the hover card's reply, the bandeja's
/// reply, or a terminal's input, typed and never sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spoken {
    Chat(String),
    Peek(String),
    Bandeja,
    Terminal(String),
}

impl Spoken {
    /// Where the pill says the words go.
    pub fn place(&self) -> &'static str {
        match self {
            Spoken::Chat(_) => "a la conversación",
            Spoken::Peek(_) => "a la respuesta de la tarjeta",
            Spoken::Bandeja => "a la respuesta de la bandeja",
            Spoken::Terminal(_) => "a la terminal, sin enviar",
        }
    }
}

#[derive(Clone, Debug)]
pub enum ChatMsg {
    Event(Watch, Event),
    Edit(String, text_editor::Action),
    Send(String),
    Keys(String, &'static [u8]),
    Enter(String),
    Measured(String, bool, TurnId, f32),
    Scrolled(String, Scroll),
    ToggleTurn(String, TurnId),
    ToggleStep(String, TurnId, usize),
    /// Opens or closes a run of tool-only turns, by its first turn.
    ToggleTools(String, TurnId),
    MeasuredTools(String, bool, TurnId, f32),
    Copy(String, TurnId),
    SearchOpen,
    SearchInput(String),
    SearchStep(bool),
    SearchClose,
    JumpUser(bool),
    End,
    Open(String, Open),
    Link(String, String),
    OpenFile(PathBuf),
    LoadImage(ImageKey),
    ImageLoaded(ImageKey, Option<image::Handle>),
    View(Option<image::Handle>),
    Mic(String),
    MicTimeout(u64),
    Commands(String, Vec<slash::Command>),
    /// Moves the highlighted row of the "/" list.
    SlashMove(String, i32),
    /// Puts the command of this row, or the highlighted one, in the box.
    SlashPick(String, Option<usize>),
    SlashClose(String),
    /// The pointer did something on a selectable line.
    Gesture(String, Gesture),
    /// The pointer rested on a link long enough for its popover.
    HoverReady(String, LineKey, String),
    HoverLoaded(String, String, HoverBody),
    /// Folds a turn down to its head line, or opens it.
    Collapse(String, TurnId),
    /// Shows a long message whole, or its opening again.
    Unfold(String, TurnId),
    /// Shows a long code block whole, or its opening again: turn and block.
    ToggleCode(String, TurnId, usize),
    /// "Copiar" on a code block's header: its whole text to the clipboard.
    CopyCode(String, TurnId, usize),
    /// "Ajustar" on a code block's header: its long lines wrap, or scroll sideways.
    WrapCode(String, TurnId, usize),
    /// "Ver como diagrama" on a mermaid block: a page that draws it, opened in the browser.
    Diagram(String, TurnId, usize),
    /// "Reintentar" on a failed request: what he said last, sent again.
    Retry(String),
    /// Up (older) or Down in the box: his earlier prompts.
    Recall(String, bool),
    /// "Editar" under a message of his: its words into the box, to send through `/rewind`.
    EditOld(String, TurnId),
    /// The next step of a `/rewind` under way, once the terminal had time to draw.
    RewindStep(String, u8),
    /// While Claude Code's prompt does not show all of a sent message yet: read again, and
    /// Enter once it does (`chat::prompt::echoed`), with the milliseconds waited so far.
    EnterWhenShown(String, crate::chat::prompt::Typed, u64),
    /// A while after Enter: pressed again, up to [`ENTER_RETRIES`] times, while the prompt
    /// still holds the message (`chat::prompt::unsent`), with the retries made so far.
    EnterCheck(String, crate::chat::prompt::Typed, u8),
    /// While Claude Code cannot take the message sent at this time yet: look again, with the
    /// milliseconds waited so far.
    TypeWhenReady(String, u64, u64),
    /// "Reintentar", "Copiar" and "Descartar" under a message that did not go, by its time.
    Resend(String, u64),
    CopySent(String, u64),
    Discard(String, u64),
    /// "Confiar en la carpeta" (true) or "No confiar" on Claude Code's trust dialog, with the
    /// arrows pressed so far.
    Trust(String, bool, u8),
    /// "Bifurcar": a new session going on from this conversation as a copy.
    Fork(String),
    /// "Push" in the right rail, and its answer.
    Push(String),
    Pushed(String, Result<String, String>),
    /// "Ampliar" in the picture viewer: zoom and pan the picture, or fit it again.
    Zoom,
    /// The model and effort pickers above the box, and a choice of them: the command sent.
    TogglePickers(String),
    Command(String, String),
    /// "Guardar borrador": the box's words set aside; the list of them; one taken back.
    Stash(String),
    ToggleStash(String),
    Unstash(String, usize),
    /// A choice of what Claude Code waits on in the terminal: the key that picks it and its
    /// words, checked against the screen again before the key is sent.
    Pick(String, char, String),
    /// The pointer went over a turn.
    Pointed(String, TurnId),
    /// Shows or hides the row of keys for the agent under the box.
    ToggleKeys(String),
    /// Makes the box tall enough to read a long prompt, or back to its usual size.
    ToggleTall(String),
    /// What the session's work produced was read.
    WorkRead(String, Box<super::chat_work::Work>),
    /// Time to read it again.
    WorkDue(String),
    /// Ctrl+C in the box while the conversation has a selection and the box has none.
    CopySelection(String),
    /// Space in the box, pressed or repeated by the keyboard.
    VoiceKey(String),
    /// Space press number `u64` may have become a hold: still down, Claude Code's voice mode
    /// gets a steady run of spaces.
    VoiceHold(String, u64),
    /// Space went up: the dictation's real end, which a pause in the key repeat is not.
    VoiceUp(String),
    /// Reads Claude Code's input line again while it transcribes.
    VoicePoll(String),
    /// A minimap mark: scrolls to its turn.
    JumpTo(String, TurnId),
    /// "Responder" under an answer: the whole answer, as a quote, into the box.
    Reply(String, TurnId),
    /// "Escuchar" under an answer: reads it aloud, or "Detener" stops it.
    Listen(String, TurnId),
    /// The media button: the panel of what the conversation shared.
    ToggleMedia(String),
    /// Shows or hides the rails beside the column, saved with the chat settings.
    ToggleRails,
    /// Opens or closes "En esta conversación" as a panel, when the rails do not fit.
    ToggleRailPanel(String),
    /// Opens or closes the "Subagentes" sidebar.
    ToggleSubagents(String),
    /// Folds a section of the rails to its title, or opens it.
    FoldRail(String, RailSection),
    MediaRead(String, Vec<hangar_chat::media::Shared>),
    /// Opens the viewer on picture `at` of these pictures.
    Gallery(String, Vec<super::media::Pic>, usize),
    /// Left (-1), Right or Space (+1) in the viewer.
    GalleryStep(i32),
    /// A document, video or path of the media panel.
    OpenShared(String, PathBuf),
    /// "Plegar todo" (true) or "Desplegar todo" (false).
    FoldAll(bool),
    /// Opens or closes the preview of a tool call: its diff, or the lines it read.
    TogglePreview(String, TurnId, usize),
    PreviewLoaded(String, PreviewKey, Loaded),
    /// Scrolls to the turn whose call has this `tool_use_id`.
    GoToCall(String, String),
    /// Opens or closes the list of finished background tasks.
    ToggleFinished(String),
    /// The "/" button: starts a command in the box, which opens the list.
    SlashOpen(String),
    /// The clip button: ask for a file to hand the agent.
    Attach(String),
    Picked(String, Result<Option<PathBuf>, String>),
    /// The copy of a file or picture is ready: it waits above the box until the message goes.
    Attached(String, Result<(PathBuf, bool), String>),
    /// "×" on an attached file above the box, by its place in the row.
    Unstage(String, usize),
    /// Ctrl+V in the box: a picture or copied files on the clipboard are attached, text goes
    /// into the box.
    Paste(String),
    PasteText(String, Option<String>),
    /// "×" on a long paste above the box, by its place in the row.
    Unpaste(String, usize),
    /// A long paste's chip or card: its text opens in the code viewer from a file under
    /// `<state>/pastes`.
    PreviewPaste(String, std::sync::Arc<String>),
    /// What went wrong, for the line under the box.
    Noted(String, String),
    /// A path the agent of a session named, at its line and column when it gave them.
    OpenAt(String, PathBuf, Option<u32>, Option<u32>),
    Dictated(Spoken, Result<String, String>),
    /// The dictation folder was made, for this target, held or clicked.
    DictateFolder(Spoken, bool, Result<PathBuf, String>),
    /// A `hangar` component's widget asked for something: a fold, a picture, a link.
    Visual(components::Msg),
}

fn to_app(message: ChatMsg) -> Message {
    Message::Chat(message)
}

/// What a conversation adds to its session's header, from [`App::chat_bar`].
pub(super) struct ChatBar<'a> {
    /// The model, the context and the use, as chips.
    pub chips: Element<'a, Message>,
    /// The pane's width, which decides whether the rails fit beside the reading column.
    pub pane_width: f32,
}

/// The reading column inside the list.
pub fn column_id(session: &str) -> iced::widget::Id {
    iced::widget::Id::from(format!("chat-column-{session}"))
}

/// The box and its buttons, in the same column as the list.
pub fn composer_id(session: &str) -> iced::widget::Id {
    iced::widget::Id::from(format!("chat-composer-{session}"))
}

/// The box's model and effort button, apart from the activity bar's settings button, which
/// draws the same icon.
pub fn model_button_id(session: &str) -> iced::widget::Id {
    iced::widget::Id::from(format!("chat-model-{session}"))
}

/// The rail of his messages, left of the column.
pub fn outline_id(session: &str) -> iced::widget::Id {
    iced::widget::Id::from(format!("chat-outline-{session}"))
}

/// "En esta conversación", right of the column or as a panel.
pub fn rail_id(session: &str) -> iced::widget::Id {
    iced::widget::Id::from(format!("chat-rail-{session}"))
}

/// `el` in the reading column, centred in what is left of the width once the panels right of
/// the list (`reserved`) are taken, so it lines up with the list's column.
fn in_column<'a>(
    el: Element<'a, Message>,
    cols: side::Columns,
    reserved: f32,
) -> Element<'a, Message> {
    let centred = container(container(el).width(cols.column)).center_x(Length::Fill);
    if reserved > 0.0 { row![centred, Space::new().width(reserved)].into() } else { centred.into() }
}

/// The background tasks' list, laid over the bottom of the messages in the reading column so
/// opening it never pushes the list up; a long one scrolls.
fn tasks_popover<'a>(
    listed: Element<'a, Message>,
    cols: side::Columns,
    p: &'a Palette,
) -> Element<'a, Message> {
    let listed = scrollable(container(listed).padding([4.0, side::GUTTER]).width(Length::Fill))
        .height(Length::Shrink);
    let panel = container(listed).max_height(TASKS_POPOVER).width(Length::Fill).style(move |_| {
        container::Style {
            background: fill(color(p.bg.elevated)),
            border: Border { color: color(p.border.subtle), width: 1.0, radius: 8.0.into() },
            shadow: iced::Shadow {
                color: Color { a: 0.3, ..Color::BLACK },
                offset: iced::Vector::new(0.0, 2.0),
                blur_radius: 10.0,
            },
            ..container::Style::default()
        }
    });
    let placed = column![Space::new().height(Length::Fill), panel].height(Length::Fill);
    container(container(placed).width(cols.column).padding([0, 8]))
        .center_x(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The tallest the background tasks' list grows over the messages before it scrolls.
const TASKS_POPOVER: f32 = 280.0;

/// The widest the strip of background tasks grows beside the footer, so neither wraps.
const STRIP_WIDTH: f32 = 340.0;

/// The tasks shown as their own chip in the strip; the rest fold into "+N".
const STRIP_CHIPS: usize = 2;

/// The characters of a task's name a chip shows.
const CHIP_CHARS: usize = 28;

/// `said` cut to `most` characters, with an ellipsis when it was longer.
fn shortened(said: &str, most: usize) -> String {
    match said.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &said[..at]),
        None => said.to_string(),
    }
}

/// The text of a turn, his bubble's or the agent's answer.
pub fn said_id(turn: TurnId) -> iced::widget::Id {
    iced::widget::Id::from(format!("chat-said-{turn}"))
}

fn list_id(session: &str) -> iced::widget::Id {
    iced::widget::Id::from(format!("chat-list-{session}"))
}

pub fn box_id(session: &str) -> iced::widget::Id {
    iced::widget::Id::from(format!("chat-box-{session}"))
}

const SEARCH_ID: &str = "chat-search";

impl App {
    /// Whether the session shows as its conversation.
    pub(super) fn chat_on(&self, id: &str) -> bool {
        self.chats.get(id).is_some_and(|c| c.on)
    }

    /// Ctrl+Shift+H: the focused session between its terminal and its conversation.
    pub(super) fn toggle_chat(&mut self) -> Task<Message> {
        let Some(id) = self.focused().map(String::from) else {
            self.set_notice("Abrí una sesión para leerla como conversación");
            return Task::none();
        };
        let on = !self.chat_on(&id);
        // Kept, so a restart opens it the way he left it.
        self.save_mode(
            &id,
            if on { super::modes::Mode::Chat } else { super::modes::Mode::Terminal },
        );
        if !on {
            self.chats.entry(id.clone()).or_default().on = false;
            self.send(|l| l.set_chatting(&id, false));
            return Task::none();
        }
        self.enter_chat(&id)
    }

    /// Shows a session as its conversation, its box ready to type in.
    pub(super) fn enter_chat(&mut self, id: &str) -> Task<Message> {
        Task::batch([self.chat_ready(id), iced::widget::operation::focus(box_id(id))])
    }

    /// Reads a session as its conversation: its draft, its transcript, its "/" list.
    pub(super) fn chat_ready(&mut self, id: &str) -> Task<Message> {
        self.chats.entry(id.to_string()).or_default().on = true;
        self.restore_draft(id);
        self.send(|l| l.set_chatting(id, true));
        let branch = self.chat_read_branch(id);
        Task::batch([self.read_commands(id), branch, self.chat_read_work(id)])
    }

    /// Types `typed` where a session's box has its cursor.
    pub(super) fn type_into_box(&mut self, id: &str, typed: char) {
        if let Some(chat) = self.chats.get_mut(id) {
            chat.draft.perform(text_editor::Action::Edit(text_editor::Edit::Insert(typed)));
        }
    }

    /// Puts `line` at the end of a session's box, a blank line after anything already there.
    pub(super) fn add_to_box(&mut self, id: &str, line: &str) {
        if let Some(chat) = self.chats.get_mut(id) {
            quote_into_box(chat, line);
        }
    }

    /// Reads the "/" list's commands for a session once, off the window's thread.
    fn read_commands(&mut self, id: &str) -> Task<Message> {
        let transcript = self.local.sessions.get(id).and_then(|e| e.transcript.clone());
        let cwd = self.session(id).map(|s| s.folder.clone()).unwrap_or_default();
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        if chat.slash.is_some() || chat.slash_reading {
            return Task::none();
        }
        chat.slash_reading = true;
        let id = id.to_string();
        background(move || {
            let home = hangar_core::config::home();
            let profiles = slash::profiles(transcript.as_deref(), &home);
            to_app(ChatMsg::Commands(id, slash::discover(&profiles, &cwd)))
        })
    }

    fn state_dir(&self) -> PathBuf {
        hangar_core::config::roots(self.profile.as_deref()).state
    }

    /// The conversations the window needs read now: each session in chat mode on screen, and
    /// the subagent or output it has open.
    pub(super) fn chat_watches(&self) -> Vec<Watch> {
        let statusline =
            hangar_core::config::roots(self.profile.as_deref()).state.join("statusline");
        let mut watches = Vec::new();
        for (_, slot) in self.panes.iter() {
            let Some(id) = slot.session.as_deref() else { continue };
            // A pane beside another view of the session keeps its conversation live too.
            let kept = slot.view == Some(super::panes::View::Chat);
            let Some(chat) = self.chats.get(id).filter(|c| c.on || kept) else { continue };
            let Some(session) = self.session(id) else { continue };
            let cwd = session.folder.clone();
            let extra = self.local.sessions.get(id);
            // The daemon's record carries the id Hangar chose at start, so the watch begins
            // with the session instead of after the local read finds it.
            let Some(claude) = self.claude_id(id) else { continue };
            let transcript = extra.and_then(|e| e.transcript.clone()).unwrap_or_else(|| {
                // Where Claude Code will write it; the reader waits for the file there.
                let slug = hangar_core::platform::project_slug(&cwd.to_string_lossy());
                let file = format!("{claude}.jsonl");
                hangar_core::config::home().join(".claude/projects").join(slug).join(file)
            });
            watches.push(Watch {
                session: id.to_string(),
                source: Source::Session {
                    transcript,
                    cwd: cwd.clone(),
                    claude: Some(claude),
                    statusline: statusline.clone(),
                },
            });
            let source = match &chat.open {
                Open::Session => None,
                Open::Agent(agent) => chat
                    .agents
                    .iter()
                    .find(|a| a.info.agent_id == *agent)
                    .map(|a| Source::Subagent { transcript: a.info.transcript.clone(), cwd }),
                Open::Output(command) => chat
                    .commands
                    .iter()
                    .find(|c| c.id == *command)
                    .map(|c| Source::Output { path: c.output.clone() }),
            };
            if let Some(source) = source {
                watches.push(Watch { session: id.to_string(), source });
            }
        }
        watches.dedup();
        watches
    }

    /// A session's Claude Code conversation id: the one the hook reported last (after /clear
    /// it changes), else the one the daemon chose when it started the session.
    pub(super) fn claude_id(&self, id: &str) -> Option<String> {
        let reported = self.local.sessions.get(id).and_then(|e| e.claude_session.clone());
        reported.or_else(|| self.records.get(id).and_then(|r| r.claude_session.clone()))
    }

    pub(super) fn chat_message(&mut self, message: ChatMsg) -> Task<Message> {
        let task = self.chat_handle(message);
        Task::batch([task, self.chat_keep_places()])
    }

    /// Scrolls each list away from its end by what changed below the turn he reads, so that
    /// turn stays where it is on screen.
    fn chat_keep_places(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        for (id, chat) in self.chats.iter_mut().filter(|(_, chat)| chat.on) {
            if let Some(grown) = chat.keep_place() {
                let by = AbsoluteOffset { x: 0.0, y: grown };
                tasks.push(iced::widget::operation::scroll_by(list_id(id), by));
            }
        }
        Task::batch(tasks)
    }

    fn chat_handle(&mut self, message: ChatMsg) -> Task<Message> {
        match message {
            ChatMsg::Event(watch, event) => return self.chat_event(watch, event),
            ChatMsg::Edit(id, action) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let editing = action.is_edit();
                chat.draft.perform(action);
                if editing {
                    chat.recall = None;
                    chat.slash_at = 0;
                    if slash::typed(&chat.draft.text()).is_none() {
                        chat.slash_closed = false;
                    }
                }
                if chat.draft.text().starts_with('/') {
                    return self.read_commands(&id);
                }
            }
            ChatMsg::Commands(id, commands) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.slash = Some(commands);
                    chat.slash_reading = false;
                }
                return self.chat_script_step(&id);
            }
            ChatMsg::SlashMove(id, by) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    let rows = chat.slash_rows().len().min(slash::SHOWN);
                    if rows > 0 {
                        let at = chat.slash_at as i32 + by;
                        chat.slash_at = at.rem_euclid(rows as i32) as usize;
                    }
                }
            }
            ChatMsg::SlashPick(id, row) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let picked =
                    chat.slash_rows().get(row.unwrap_or(chat.slash_at)).map(|c| c.name.clone());
                if let Some(name) = picked {
                    chat.draft = text_editor::Content::with_text(&format!("/{name} "));
                    chat.draft.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                    chat.slash_at = 0;
                }
                return iced::widget::operation::focus(box_id(&id));
            }
            ChatMsg::SlashOpen(id) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.draft = text_editor::Content::with_text("/");
                    chat.draft.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                    chat.slash_closed = false;
                    chat.slash_at = 0;
                }
                let focus = iced::widget::operation::focus(box_id(&id));
                return Task::batch([focus, self.read_commands(&id)]);
            }
            ChatMsg::SlashClose(id) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.slash_closed = true;
                }
            }
            ChatMsg::Attach(id) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.note = Some("eligiendo un archivo…".into());
                }
                return background(move || to_app(ChatMsg::Picked(id, attach::pick_file())));
            }
            ChatMsg::Picked(id, picked) => match picked {
                Ok(Some(path)) => {
                    let state = self.state_dir();
                    return background(move || {
                        let saved = attach::save_file(&state, &path)
                            .map_err(|e| format!("no pude copiar ese archivo: {e}"));
                        to_app(ChatMsg::Attached(id, saved))
                    });
                }
                Ok(None) => {
                    if let Some(chat) = self.chats.get_mut(&id) {
                        chat.note = None;
                    }
                }
                Err(e) => {
                    if let Some(chat) = self.chats.get_mut(&id) {
                        chat.note = Some(e);
                    }
                }
            },
            ChatMsg::Attached(id, saved) => match saved {
                Ok((path, _)) => {
                    let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                    chat.staged.push(path);
                    chat.note = None;
                    return iced::widget::operation::focus(box_id(&id));
                }
                Err(e) => {
                    if let Some(chat) = self.chats.get_mut(&id) {
                        chat.note = Some(e);
                    }
                }
            },
            ChatMsg::Paste(id) => {
                let state = self.state_dir();
                return background(move || match attach::clipboard_picture() {
                    Some(png) => {
                        let saved =
                            attach::save_clip(&state, &png).map(|path| (path, true)).map_err(|e| {
                                format!("no pude guardar la imagen del portapapeles: {e}")
                            });
                        to_app(ChatMsg::Attached(id, saved))
                    }
                    // Files copied in the file manager are attached the way picked ones are.
                    None => match attach::clipboard_files() {
                        files if !files.is_empty() => Message::PasteFiles(id, files),
                        _ => to_app(ChatMsg::PasteText(id, None)),
                    },
                });
            }
            ChatMsg::Unpaste(id, at) => {
                if let Some(chat) = self.chats.get_mut(&id)
                    && at < chat.pasted.len()
                {
                    chat.pasted.remove(at);
                }
            }
            ChatMsg::PreviewPaste(id, text) => {
                let state = self.state_dir();
                return background(move || match attach::save_paste(&state, &text) {
                    Ok(path) => to_app(ChatMsg::OpenAt(id, path, None, None)),
                    Err(e) => to_app(ChatMsg::Noted(id, format!("no pude abrir lo pegado: {e}"))),
                });
            }
            ChatMsg::Noted(id, note) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.note = Some(note);
                }
            }
            ChatMsg::Unstage(id, at) => {
                if let Some(chat) = self.chats.get_mut(&id)
                    && at < chat.staged.len()
                {
                    chat.staged.remove(at);
                }
            }
            ChatMsg::PasteText(id, None) => {
                return iced::clipboard::read().map(move |text| {
                    to_app(ChatMsg::PasteText(id.clone(), Some(text.unwrap_or_default())))
                });
            }
            ChatMsg::PasteText(id, Some(text)) => {
                if let Some(chat) = self.chats.get_mut(&id)
                    && hangar_chat::pasted::is_long(&text)
                {
                    let text = text.replace("\r\n", "\n");
                    let label = hangar_chat::pasted::label(&text);
                    chat.pasted.push(Pasted { text: std::sync::Arc::new(text), label });
                } else if let Some(chat) = self.chats.get_mut(&id)
                    && !text.is_empty()
                {
                    let edit = text_editor::Edit::Paste(std::sync::Arc::new(text));
                    chat.draft.perform(text_editor::Action::Edit(edit));
                }
            }
            // A Markdown or HTML file opens formatted, with "Código" for its source.
            ChatMsg::OpenAt(id, path, None, None)
                if hangar_core::session_links::is_document_path(&path.to_string_lossy()) =>
            {
                return self.open_document(&id, &path);
            }
            ChatMsg::OpenAt(id, path, line, column) => {
                return self.open_file(Some(&id), &path, line, column, false);
            }
            ChatMsg::Send(id) => return self.chat_send(&id),
            ChatMsg::Keys(id, bytes) => {
                if self.session(&id).is_some_and(|s| s.asleep) {
                    self.send(|l| l.wake(&id));
                }
                self.send(|l| l.input(&id, bytes));
            }
            ChatMsg::Enter(id) => self.send(|l| l.input(&id, b"\r")),
            ChatMsg::EnterWhenShown(id, typed, waited) => {
                let lines = self.prompt_rows(&id);
                let shown = crate::chat::prompt::echoed(&lines, &typed);
                if !shown && Duration::from_millis(waited) < ECHO_WAIT_MAX {
                    let poll = match Duration::from_millis(waited) < ECHO_WAIT {
                        true => ECHO_POLL,
                        false => ECHO_POLL_SLOW,
                    };
                    let waited = waited + poll.as_millis() as u64;
                    return later(poll, to_app(ChatMsg::EnterWhenShown(id, typed, waited)));
                }
                // A blind Enter could answer a dialog that took the box's place.
                if !shown {
                    self.not_sent(&id, typed.sent_at, Unsent::Kept);
                    return Task::none();
                }
                self.send(|l| l.input(&id, b"\r"));
                self.set_phase(&id, &typed, Phase::Entered);
                self.prompted(&id);
                return later(ENTER_CHECK, to_app(ChatMsg::EnterCheck(id, typed, 0)));
            }
            ChatMsg::TypeWhenReady(id, at_ms, waited) => {
                return self.chat_type_when_ready(&id, at_ms, waited);
            }
            ChatMsg::Resend(id, at_ms) => return self.chat_resend(&id, at_ms),
            ChatMsg::CopySent(id, at_ms) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let Some(sent) = chat.sending.iter().find(|s| s.at_ms == at_ms) else {
                    return Task::none();
                };
                let copied = sent.copied();
                chat.note = Some("Mensaje copiado".into());
                return iced::clipboard::write(copied);
            }
            ChatMsg::Discard(id, at_ms) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.sending.retain(|s| s.at_ms != at_ms || !s.failed());
                }
            }
            ChatMsg::Trust(id, accept, step) => return self.chat_trust(&id, accept, step),
            ChatMsg::EnterCheck(id, typed, retried) => {
                let lines = self.prompt_rows(&id);
                if crate::chat::prompt::unsent(&lines, &typed) != Some(true) {
                    self.set_phase(&id, &typed, Phase::Sent);
                    return Task::none();
                }
                if retried < ENTER_RETRIES {
                    self.send(|l| l.input(&id, b"\r"));
                    return later(
                        enter_wait(retried),
                        to_app(ChatMsg::EnterCheck(id, typed, retried + 1)),
                    );
                }
                // Left where it is: pressing on could submit it twice once Claude Code catches up.
                self.not_sent(&id, typed.sent_at, Unsent::Kept);
            }
            ChatMsg::Measured(id, sub, turn, height) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    let thread = if sub { &mut chat.sub } else { &mut chat.main };
                    thread.set_height(turn, height);
                }
            }
            ChatMsg::Scrolled(id, scroll) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.scroll = scroll;
                    chat.place = chat.place_now();
                    // Leaving the end keeps the newest turn then, which the pill counts from.
                    if scroll.offset <= panels::BACK_AT_END {
                        chat.left_end = None;
                    } else if scroll.offset > panels::AWAY_FROM_END
                        && chat.left_end.is_none()
                        && chat.open == Open::Session
                    {
                        chat.left_end = chat.main.turns.last().map(|v| v.id);
                    }
                    let thread = chat.thread();
                    let near =
                        list::near_top(scroll.content, scroll.offset, scroll.viewport, NEAR_TOP);
                    if near && !thread.at_start && !thread.paging && thread.loaded {
                        if let Some(requests) = chat.requests() {
                            requests.older(PAGE);
                        }
                        chat.thread_mut().paging = true;
                    }
                }
            }
            ChatMsg::ToggleTurn(id, turn) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.thread_mut().toggle(turn);
                }
            }
            ChatMsg::ToggleStep(id, turn, step) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.thread_mut().toggle_step(turn, step);
                }
            }
            ChatMsg::ToggleTools(id, first) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.thread_mut().toggle_tools(first);
                }
            }
            ChatMsg::MeasuredTools(id, sub, first, height) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    let thread = if sub { &mut chat.sub } else { &mut chat.main };
                    thread.set_tools_height(first, height);
                }
            }
            ChatMsg::Gesture(id, gesture) => return self.chat_gesture(&id, gesture),
            ChatMsg::HoverReady(id, key, link) => {
                let cwd = self.session(&id).map(|s| s.folder.clone()).unwrap_or_default();
                if let Some(name) = link.strip_prefix(SYMBOL_LINK) {
                    return self.symbol_hover(&id, key, &link, name.to_string(), cwd);
                }
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let Some(hover) = chat.hover.as_mut().filter(|h| h.key == key && h.link == link)
                else {
                    return Task::none();
                };
                hover.ready = true;
                let Some(written) = link.strip_prefix(PATH_LINK).map(str::to_string) else {
                    hover.body = Some(HoverBody::Address(link));
                    return Task::none();
                };
                return background(move || {
                    let body = hover_lines(&written, &cwd);
                    to_app(ChatMsg::HoverLoaded(id, link, body))
                });
            }
            ChatMsg::HoverLoaded(id, link, body) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                // A name's answer is kept for the session even if he moved on meanwhile.
                if let Some(name) = link.strip_prefix(SYMBOL_LINK) {
                    chat.symbols.insert(name.to_string(), body.clone());
                }
                if let Some(hover) = chat.hover.as_mut().filter(|h| h.link == link) {
                    hover.body = Some(body);
                }
                return Task::none();
            }
            ChatMsg::Collapse(id, turn) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.thread_mut().toggle_collapsed(turn);
                }
                return Task::none();
            }
            ChatMsg::Unfold(id, turn) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.thread_mut().toggle_unfolded(turn);
                }
                return Task::none();
            }
            ChatMsg::Pick(id, key, label) => return self.chat_pick(&id, key, &label),
            ChatMsg::Zoom => {
                if let Some(chat) = self.focused_chat_mut() {
                    chat.zoomed = !chat.zoomed;
                }
            }
            ChatMsg::TogglePickers(id) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.pickers_open = !chat.pickers_open;
                }
            }
            ChatMsg::Command(id, command) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.pickers_open = false;
                }
                return self.chat_command(&id, command);
            }
            ChatMsg::Recall(id, older) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let prompts = crate::chat::history::prompts(&chat.main);
                let at = crate::chat::history::step(prompts.len(), chat.recall, older);
                chat.recall = at;
                let said = at.and_then(|at| prompts.get(at)).map(String::as_str).unwrap_or("");
                chat.draft = text_editor::Content::with_text(said);
                chat.draft.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
            }
            ChatMsg::EditOld(id, turn) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let Some(said) = chat.main.index_of(turn).and_then(|at| chat.main.turns.get(at))
                else {
                    return Task::none();
                };
                let said = said.turn.text.trim().to_string();
                chat.rewind = Some(crate::chat::history::Rewind {
                    turn,
                    label: crate::chat::history::rewind_label(&said),
                    lines: said.lines().count().max(1),
                });
                chat.draft = text_editor::Content::with_text(&said);
                chat.note = Some(
                    "Editás un mensaje anterior: al enviar, /rewind vuelve la conversación a ese punto"
                        .into(),
                );
                return iced::widget::operation::focus(box_id(&id));
            }
            ChatMsg::RewindStep(id, step) => return self.chat_rewind_step(&id, step),
            ChatMsg::Fork(id) => {
                let asked = self.daemon().map(|link| link.fork_session(&id)).unwrap_or(0);
                if asked != 0 {
                    self.pending.insert(asked, super::Pending::Show);
                }
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.note = Some(match asked {
                        0 => "No pude bifurcar: sin conexión con hangard".into(),
                        _ => "Bifurcando la conversación en una sesión nueva…".into(),
                    });
                }
            }
            ChatMsg::Push(id) => {
                let Some(folder) = self.session(&id).map(|s| s.folder.clone()) else {
                    return Task::none();
                };
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                if chat.pushing {
                    return Task::none();
                }
                chat.pushing = true;
                chat.pushed = None;
                return background(move || {
                    to_app(ChatMsg::Pushed(id, crate::chat::push::push(&folder)))
                });
            }
            ChatMsg::Pushed(id, result) => {
                if let Some(folder) = self.session(&id).map(|s| s.folder.clone()) {
                    // The branch is read again, so "adelante" counts what is left.
                    self.branches.remove(&folder);
                }
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.pushing = false;
                    chat.pushed = Some(result);
                }
                return self.chat_read_branch(&id);
            }
            ChatMsg::Stash(id) => {
                let dir = self.state_dir();
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let said = chat.draft.text().trim_end().to_string();
                if said.trim().is_empty() {
                    return Task::none();
                }
                load_stash(chat, &dir, &id);
                chat.stash.push(said);
                chat.draft = text_editor::Content::new();
                save_stash(&chat.stash, &dir, &id);
            }
            ChatMsg::ToggleStash(id) => {
                let dir = self.state_dir();
                if let Some(chat) = self.chats.get_mut(&id) {
                    load_stash(chat, &dir, &id);
                    chat.stash_open = !chat.stash_open && !chat.stash.is_empty();
                }
            }
            ChatMsg::Unstash(id, at) => {
                let dir = self.state_dir();
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                if at >= chat.stash.len() {
                    return Task::none();
                }
                let said = chat.stash.remove(at);
                // What was in the box is set aside in its place, so nothing typed is lost.
                let typed = chat.draft.text().trim_end().to_string();
                if !typed.trim().is_empty() {
                    chat.stash.insert(at, typed);
                }
                chat.draft = text_editor::Content::with_text(&said);
                chat.stash_open = false;
                save_stash(&chat.stash, &dir, &id);
                return iced::widget::operation::focus(box_id(&id));
            }
            ChatMsg::Retry(id) => {
                let said =
                    self.chats.get(&id).and_then(|c| crate::chat::failure::last_said(&c.main));
                if let Some(said) = said {
                    return self.chat_command(&id, said);
                }
            }
            ChatMsg::Diagram(id, turn, block) => {
                let Some(chat) = self.chats.get(&id) else { return Task::none() };
                let Some(source) = code_body(chat.thread(), turn, block) else {
                    return Task::none();
                };
                let file = self.state_dir().join("hangar-next").join("diagrams").join(format!(
                    "{}-{turn}-{block}.html",
                    self.claude_id(&id).unwrap_or_else(|| id.clone())
                ));
                return background(move || {
                    let page = code::mermaid_page(&source);
                    let written = file
                        .parent()
                        .map_or(Ok(()), std::fs::create_dir_all)
                        .and_then(|()| std::fs::write(&file, page));
                    match written.and_then(|()| media::open_with_system(&file)) {
                        Ok(()) => Message::Ignore,
                        Err(e) => Message::Notice(Some(format!("No pude abrir el diagrama: {e}"))),
                    }
                });
            }
            ChatMsg::WrapCode(id, turn, block) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.thread_mut().toggle_wrap(turn, block);
                }
                return Task::none();
            }
            ChatMsg::CopyCode(id, turn, block) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let Some(body) = code_body(chat.thread(), turn, block) else {
                    return Task::none();
                };
                chat.copied_code = Some((turn, block));
                return iced::clipboard::write(body);
            }
            ChatMsg::ToggleCode(id, turn, block) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.thread_mut().toggle_code(turn, block);
                }
                return Task::none();
            }
            ChatMsg::JumpTo(id, turn) => {
                if self.focused() != Some(id.as_str()) {
                    return Task::none();
                }
                return self.chat_scroll_to(Some(turn));
            }
            ChatMsg::Reply(id, turn) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let thread = chat.thread();
                let said = thread.index_of(turn).map(|at| thread.turns[at].turn.text.clone());
                let Some(said) = said.filter(|s| !s.trim().is_empty()) else {
                    return Task::none();
                };
                quote_into_box(chat, &quote(&said));
                return iced::widget::operation::focus(box_id(&id));
            }
            ChatMsg::ToggleMedia(id) => return self.toggle_media(&id),
            ChatMsg::ToggleRails => {
                let hide = !self.local.settings.chat.hide_rails;
                self.local.settings.chat.hide_rails = hide;
                self.save(|config| config.chat.hide_rails = hide);
                return Task::none();
            }
            ChatMsg::ToggleRailPanel(id) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.rail_open = !chat.rail_open;
                }
                return Task::none();
            }
            ChatMsg::ToggleSubagents(id) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.subagents_open = !chat.subagents_open;
                }
                return Task::none();
            }
            ChatMsg::FoldRail(id, section) => {
                if let Some(chat) = self.chats.get_mut(&id)
                    && !chat.rail_folded.remove(&section)
                {
                    chat.rail_folded.insert(section);
                }
                return Task::none();
            }
            ChatMsg::MediaRead(id, shared) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.media = Some(shared);
                }
                return Task::none();
            }
            ChatMsg::Gallery(id, pics, at) => return self.show_picture(&id, pics, at),
            ChatMsg::GalleryStep(step) => return self.gallery_step(step),
            ChatMsg::OpenShared(id, path) => return self.open_shared(&id, path),
            ChatMsg::ToggleKeys(id) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.keys_open = !chat.keys_open;
                }
                return Task::none();
            }
            ChatMsg::WorkRead(id, work) => self.chat_work_read(&id, *work),
            ChatMsg::WorkDue(id) => return self.chat_work_due(&id),
            ChatMsg::ToggleTall(id) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.box_tall = !chat.box_tall;
                }
                return Task::none();
            }
            ChatMsg::CopySelection(id) => return self.chat_copy_selection(&id),
            ChatMsg::VoiceKey(id) => return self.voice_key(&id),
            ChatMsg::VoiceHold(id, seq) => return self.voice_hold(&id, seq),
            ChatMsg::VoiceUp(id) => return self.voice_up(&id),
            ChatMsg::VoicePoll(id) => return self.voice_poll(&id),
            ChatMsg::Pointed(id, turn) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.pointed = Some(turn);
                }
                return Task::none();
            }
            ChatMsg::FoldAll(fold) => {
                if let Some(chat) = self.focused_chat_mut() {
                    chat.thread_mut().fold_all(fold);
                }
                return Task::none();
            }
            ChatMsg::TogglePreview(id, turn, step) => {
                let transcript = self.chats.get(&id).and_then(|c| self.chat_transcript(&id, c));
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let thread = chat.thread_mut();
                if !thread.toggle_preview(turn, step) {
                    return Task::none();
                }
                let preview = thread.index_of(turn).and_then(|at| {
                    let found = thread.turns[at].previews.iter().find(|(s, _)| *s == step);
                    found.map(|(_, preview)| preview.clone())
                });
                let (Some(preview), Some(transcript)) = (preview, transcript) else {
                    return Task::none();
                };
                let key: PreviewKey = (transcript, preview.line());
                if chat.previews.contains_key(&key) {
                    return Task::none();
                }
                chat.previews.insert(key.clone(), Loaded::Loading);
                return background(move || {
                    let (path, line) = &key;
                    let loaded = match preview {
                        Preview::Diff { .. } => {
                            hangar_chat::preview::read_hunks(path, *line).map(Loaded::Diff)
                        }
                        Preview::File { .. } => {
                            hangar_chat::preview::read_file(path, *line, FILE_LINES)
                                .map(|(start, lines)| Loaded::File(start, lines))
                        }
                    };
                    let loaded = loaded.unwrap_or_else(|e| {
                        eprintln!("hangar-next: a preview did not load: {e}");
                        Loaded::Failed
                    });
                    to_app(ChatMsg::PreviewLoaded(id, key, loaded))
                });
            }
            ChatMsg::PreviewLoaded(id, key, loaded) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.previews.insert(key, loaded);
                }
                return Task::none();
            }
            ChatMsg::GoToCall(id, call) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let thread = chat.thread_mut();
                let turn = thread.turns.iter().find(|view| {
                    view.turn.steps.iter().any(|s| matches!(s, Step::Tool(t) if t.id == call))
                });
                let Some(turn) = turn.map(|view| view.id) else {
                    chat.note = Some("esa llamada ya no está cargada".into());
                    return Task::none();
                };
                thread.reveal(turn);
                return self.chat_scroll_to(Some(turn));
            }
            ChatMsg::ToggleFinished(id) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.finished_open = !chat.finished_open;
                }
                return Task::none();
            }
            ChatMsg::Listen(id, turn) => {
                let Some(chat) = self.chats.get(&id) else { return Task::none() };
                let turns = &chat.thread().turns;
                let found = chat.thread().index_of(turn).map(|at| {
                    let asked = turns[..at]
                        .iter()
                        .rev()
                        .find(|v| v.turn.speaker == hangar_chat::Speaker::User)
                        .map(|v| v.turn.text.clone())
                        .unwrap_or_default();
                    (turns[at].turn.text.clone(), asked)
                });
                if let Some((said, asked)) = found {
                    // Cut the way the daemon cuts a finished turn, so both play one cached audio.
                    self.replay(&id, &hangar_core::speech::turn::clip(said.trim()), &asked);
                }
                return Task::none();
            }
            ChatMsg::Copy(id, turn) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                let said = chat
                    .thread()
                    .index_of(turn)
                    .map(|at| chat.thread().turns[at].turn.text.clone());
                chat.copied = Some(turn);
                return said.map_or_else(Task::none, iced::clipboard::write);
            }
            ChatMsg::SearchOpen => {
                let Some(chat) = self.focused_chat_mut() else { return Task::none() };
                chat.search.get_or_insert_with(Search::default);
                return iced::widget::operation::focus(iced::widget::Id::new(SEARCH_ID));
            }
            ChatMsg::SearchInput(query) => {
                let Some(chat) = self.focused_chat_mut() else { return Task::none() };
                let mut search = chat.search.take().unwrap_or_default();
                search.query = query;
                search.at = usize::MAX;
                search.refresh(&chat.thread().turns);
                let hit = search.current();
                chat.search = Some(search);
                if let Some(hit) = hit {
                    chat.thread_mut().reveal(hit);
                }
                return self.chat_scroll_to(hit);
            }
            ChatMsg::SearchStep(older) => {
                let Some(chat) = self.focused_chat_mut() else { return Task::none() };
                let hit = chat.search.as_mut().and_then(|s| s.step(older));
                if let Some(hit) = hit {
                    chat.thread_mut().reveal(hit);
                }
                return self.chat_scroll_to(hit);
            }
            ChatMsg::SearchClose => {
                let id = self.focused().map(String::from);
                if let Some(chat) = self.focused_chat_mut() {
                    chat.search = None;
                }
                return id
                    .map_or_else(Task::none, |id| iced::widget::operation::focus(box_id(&id)));
            }
            ChatMsg::JumpUser(forward) => {
                let Some(chat) = self.focused_chat() else { return Task::none() };
                let thread = chat.thread();
                let (items, heights) = thread.items();
                let viewport = viewport_of(chat.scroll);
                let from = list::top_visible(&heights, chat.turns_offset(), viewport)
                    .and_then(|at| items.get(at))
                    .map_or(thread.turns.len().saturating_sub(1), |item| item.first());
                let target = thread.user_turn(from, forward).map(|at| thread.turns[at].id);
                return self.chat_scroll_to(target);
            }
            ChatMsg::End => {
                if let Some(id) = self.focused().map(String::from) {
                    if let Some(chat) = self.chats.get_mut(&id) {
                        chat.place = None;
                    }
                    return iced::widget::operation::scroll_to(
                        list_id(&id),
                        AbsoluteOffset { x: None, y: Some(0.0) },
                    );
                }
            }
            ChatMsg::Open(id, open) => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    if chat.open != open {
                        chat.sub = Thread::default();
                        chat.sub_requests = None;
                        chat.sub_failed = None;
                        chat.output.clear();
                        chat.search = None;
                        // Another conversation opens at its own end, not at the old offset.
                        chat.scroll = Scroll::default();
                    }
                    chat.place = None;
                    match &open {
                        Open::Agent(task) | Open::Output(task) => {
                            chat.seen_failed.insert(task.clone());
                            chat.finished_open = false;
                        }
                        Open::Session => {}
                    }
                    chat.open = open;
                }
                return iced::widget::operation::scroll_to(
                    list_id(&id),
                    AbsoluteOffset { x: None, y: Some(0.0) },
                );
            }
            ChatMsg::Link(id, link) => {
                // A click on a name goes to where it is defined, once its popover found it.
                if let Some(name) = link.strip_prefix(SYMBOL_LINK) {
                    let found = self.chats.get(&id).and_then(|c| match c.symbols.get(name) {
                        Some(HoverBody::Symbol(found)) => Some(found.clone()),
                        _ => None,
                    });
                    let Some(found) = found else { return Task::none() };
                    let at = (found.path, Some(found.line), Some(found.column));
                    return self.chat_message(ChatMsg::OpenAt(id, at.0, at.1, at.2));
                }
                if let Some(written) = link.strip_prefix(PATH_LINK) {
                    let cwd = self.session(&id).map(|s| s.folder.clone()).unwrap_or_default();
                    let (bare, line, column) = hangar_core::links::location(written.trim());
                    // The message that names it may name the folder it is in, too.
                    let said = self
                        .chats
                        .get(&id)
                        .and_then(|c| {
                            c.thread().turns.iter().rev().find(|v| v.turn.text.contains(bare))
                        })
                        .map(|v| v.turn.text.clone())
                        .unwrap_or_default();
                    let Some(path) = media::resolve_existing(written, &cwd, &said) else {
                        self.set_notice(format!(
                            "No encontré {bare}: no está en {}",
                            cwd.display()
                        ));
                        return Task::none();
                    };
                    self.ask_open_with(Some(&id), path, line, column);
                    return Task::none();
                }
                // A Claude artifact opens in the viewer; any other address in the browser.
                return self.open_session_link(&id, &link);
            }
            // Starting the system's program can take a while; never on the window's thread.
            ChatMsg::OpenFile(path) => {
                return background(move || match media::open_with_system(&path) {
                    Ok(()) => Message::Ignore,
                    Err(e) => Message::Notice(Some(media::open_failure(&path, &e))),
                });
            }
            ChatMsg::LoadImage(key) => {
                if self.chat_pictures.contains_key(&key) {
                    return Task::none();
                }
                self.chat_pictures.insert(key.clone(), Picture::Loading);
                return background(move || {
                    let (path, line, nth, len) = key.clone();
                    let handle = media::image_bytes(&path, line, nth, len)
                        .map(image::Handle::from_bytes)
                        .map_err(|e| eprintln!("hangar-next: an image did not load: {e}"))
                        .ok();
                    to_app(ChatMsg::ImageLoaded(key, handle))
                });
            }
            ChatMsg::ImageLoaded(key, handle) => {
                if self.chat_script.as_deref() == Some("image-open") {
                    self.chat_script = None;
                    self.chat_viewer = handle.clone();
                }
                // The viewer was waiting for this picture.
                for chat in self.chats.values_mut() {
                    if chat.gallery_wait.as_ref() == Some(&key) {
                        chat.gallery_wait = None;
                        if chat.gallery_at.is_some() && handle.is_some() {
                            self.chat_viewer = handle.clone();
                        }
                    }
                }
                let picture = handle.map_or(Picture::Failed, Picture::Ready);
                self.chat_pictures.insert(key, picture);
            }
            ChatMsg::Visual(msg) => match components::update(msg) {
                components::Action::Read(path) => {
                    return background(move || {
                        to_app(ChatMsg::Visual(components::read_picture(path)))
                    });
                }
                components::Action::Open(url) => return Task::done(Message::OpenUrl(url)),
                components::Action::View(handle) => self.chat_viewer = Some(handle),
                components::Action::None => {}
            },
            ChatMsg::View(handle) => {
                if handle.is_none() {
                    for chat in self.chats.values_mut() {
                        chat.gallery_at = None;
                        chat.zoomed = false;
                    }
                }
                self.chat_viewer = handle;
            }
            ChatMsg::Mic(id) => return self.chat_mic(id),
            ChatMsg::MicTimeout(seq) => {
                if self.dictation.as_ref().is_some_and(|d| d.seq == seq) {
                    return self.chat_mic_stop();
                }
            }
            ChatMsg::Dictated(Spoken::Chat(id), heard) => {
                let Some(chat) = self.chats.get_mut(&id) else { return Task::none() };
                match heard {
                    Ok(said) if !said.trim().is_empty() => {
                        chat.note = None;
                        let mut text = chat.draft.text().trim_end().to_string();
                        if !text.is_empty() {
                            text.push(' ');
                        }
                        text.push_str(said.trim());
                        chat.draft = text_editor::Content::with_text(&text);
                        chat.draft
                            .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                    }
                    Ok(_) => chat.note = Some("no le entendí nada a eso".into()),
                    Err(e) => chat.note = Some(e),
                }
                return iced::widget::operation::focus(box_id(&id));
            }
            ChatMsg::Dictated(target, heard) => return self.dictated(target, heard),
            ChatMsg::DictateFolder(target, held, made) => {
                return self.dictate_record(target, held, made);
            }
        }
        Task::none()
    }

    fn focused_chat(&self) -> Option<&ChatSession> {
        self.focused().and_then(|id| self.chats.get(id)).filter(|c| c.on)
    }

    fn focused_chat_mut(&mut self) -> Option<&mut ChatSession> {
        let id = self.focused()?.to_string();
        self.chats.get_mut(&id).filter(|c| c.on)
    }

    /// Scrolls the focused conversation so the turn's top is at the top of the list.
    fn chat_scroll_to(&mut self, turn: Option<TurnId>) -> Task<Message> {
        let Some(id) = self.focused().map(String::from) else { return Task::none() };
        let (Some(turn), Some(chat)) = (turn, self.chats.get_mut(&id)) else { return Task::none() };
        // Until the list says where it landed, nothing below it should move it again.
        chat.place = None;
        let id = id.as_str();
        let thread = chat.thread();
        let Some(at) = thread.index_of(turn) else { return Task::none() };
        let (items, heights) = thread.items();
        let Some(row) = items.iter().position(|item| item.holds(at)) else { return Task::none() };
        // The cards take the part of the screen under the last turn.
        let cards = chat.cards_height();
        let offset = list::offset_to_show(&heights, row, viewport_of(chat.scroll) - cards);
        iced::widget::operation::scroll_to(list_id(id), AbsoluteOffset { x: None, y: Some(offset) })
    }

    /// The window was minimized or shown again: every conversation's thread stops reading, or
    /// reads what was appended meanwhile. Its subscription stays, so nothing starts over.
    pub(super) fn chat_pause(&self, paused: bool) {
        for chat in self.chats.values() {
            for requests in [&chat.requests, &chat.sub_requests].into_iter().flatten() {
                requests.pause(paused);
            }
        }
    }

    fn chat_event(&mut self, watch: Watch, event: Event) -> Task<Message> {
        let minimized = self.minimized;
        let Some(chat) = self.chats.get_mut(&watch.session) else { return Task::none() };
        let main = matches!(watch.source, Source::Session { .. });
        if let Event::Ready(requests) = &event
            && minimized
        {
            requests.pause(true);
        }
        match event {
            Event::Ready(requests) if main => chat.requests = Some(requests),
            Event::Ready(requests) => chat.sub_requests = Some(requests),
            Event::Update(update) => {
                let reset = update.reset;
                if reset {
                    chat.place = None;
                }
                let thread = if main { &mut chat.main } else { &mut chat.sub };
                thread.apply(owned(update));
                if main {
                    chat.failed = None;
                    chat.settle_sending(hangar_core::ids::now_ms());
                    if reset {
                        chat.visit_read = false;
                    }
                } else {
                    chat.sub_failed = None;
                }
                if let Some(mut search) = chat.search.take() {
                    search.refresh(&chat.thread().turns);
                    chat.search = Some(search);
                }
            }
            Event::Tasks { agents, commands } => {
                chat.agents = agents;
                chat.commands = commands;
            }
            Event::Status(status) => chat.status = status,
            Event::Output(output) => chat.output = output,
            Event::Failed(why) if main => chat.failed = Some(why),
            Event::Failed(why) => chat.sub_failed = Some(why),
        }
        if main {
            self.chat_mark_seen(&watch.session);
            self.converse_arrived(&watch.session);
        }
        let branch = self.chat_read_branch(&watch.session);
        let work = match main {
            true => self.chat_read_work(&watch.session),
            false => Task::none(),
        };
        Task::batch([branch, work, self.chat_script_step(&watch.session)])
    }

    /// Reads the mark of his last visit once a transcript loads, then keeps the newest turn
    /// as seen, written off the window's thread, for the next visit's "Nuevo desde tu última
    /// visita".
    fn chat_mark_seen(&mut self, id: &str) {
        let Some(claude) = self.claude_id(id) else { return };
        let file = seen_file(&self.state_dir(), &claude);
        let Some(chat) = self.chats.get_mut(id) else { return };
        if !chat.main.loaded {
            return;
        }
        if !chat.visit_read {
            chat.visit_read = true;
            let mark = std::fs::read_to_string(&file).ok().and_then(|s| s.trim().parse().ok());
            chat.visit_mark = mark;
            chat.seen_saved = mark;
        }
        let newest = chat.main.turns.last().map(|v| v.id);
        if newest.is_none() || newest == chat.seen_saved {
            return;
        }
        chat.seen_saved = newest;
        let said = newest.map(|n| n.to_string()).unwrap_or_default();
        std::thread::spawn(move || {
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&file, said);
        });
    }

    /// Reads the branch of a session's worktree against origin for the right rail, at most
    /// once per [`super::BRANCH_FOR_MS`], the way the context panel reads it.
    fn chat_read_branch(&mut self, id: &str) -> Task<Message> {
        let Some(folder) = self.session(id).map(|s| s.folder.clone()) else {
            return Task::none();
        };
        let now = hangar_core::ids::now_ms();
        let fresh =
            self.branches.get(&folder).is_some_and(|(_, at)| now < at + super::BRANCH_FOR_MS);
        if fresh || !self.branches_reading.insert(folder.clone()) {
            return Task::none();
        }
        background(move || {
            let branch = crate::context::read_branch(&folder);
            Message::Branch(folder, branch)
        })
    }

    /// Carries out `--view chat:<what>` once what it needs has arrived: `agent` opens the
    /// first subagent, `image` the newest picture, anything else is searched for.
    fn chat_script_step(&mut self, id: &str) -> Task<Message> {
        let Some(what) = self.chat_script.clone() else { return Task::none() };
        if self.focused() != Some(id) {
            return Task::none();
        }
        let transcript = self.local.sessions.get(id).and_then(|e| e.transcript.clone());
        let Some(chat) = self.chats.get(id) else { return Task::none() };
        if !chat.main.loaded {
            return Task::none();
        }
        match what.as_str() {
            "agent" => {
                let Some(agent) = chat.agents.first() else { return Task::none() };
                let open = Open::Agent(agent.info.agent_id.clone());
                self.chat_script = None;
                self.chat_message(ChatMsg::Open(id.to_string(), open))
            }
            "image" | "picture" => {
                let newest = chat
                    .main
                    .turns
                    .iter()
                    .rev()
                    .find(|t| !t.images.is_empty() || !t.pictures.is_empty());
                let Some(turn) = newest else { return Task::none() };
                let picture = turn.pictures.last().cloned();
                let first = turn.images.first().map(|first| (first.line, first.encoded_len));
                let jump = self.chat_scroll_to(Some(turn.id));
                if what == "picture" {
                    self.chat_script = None;
                    return jump;
                }
                if let Some(path) = picture {
                    self.chat_viewer = Some(image::Handle::from_path(path));
                    self.chat_script = None;
                    return jump;
                }
                let (Some(transcript), Some((line, encoded_len))) = (transcript, first) else {
                    return Task::none();
                };
                let key = (transcript, line, 0, encoded_len);
                self.chat_script = Some("image-open".into());
                Task::batch([jump, self.chat_message(ChatMsg::LoadImage(key))])
            }
            "image-open" => Task::none(),
            "commands" => {
                if chat.slash.is_none() {
                    // The scripted toggle could not hand its reading on, so this one asks
                    // again; the list shows when the commands arrive.
                    if let Some(chat) = self.chats.get_mut(id) {
                        chat.slash_reading = false;
                    }
                    let id = id.to_string();
                    return self.read_commands(&id);
                }
                self.chat_script = None;
                self.chat_message(ChatMsg::SlashOpen(id.to_string()))
            }
            "steps" => {
                let newest = chat.main.turns.iter().rev().find(|t| !t.turn.steps.is_empty());
                let Some((turn, last)) = newest.map(|t| (t.id, t.turn.steps.len() - 1)) else {
                    return Task::none();
                };
                self.chat_script = None;
                if let Some(chat) = self.chats.get_mut(id) {
                    chat.main.reveal(turn);
                    chat.main.open.insert(turn);
                    chat.main.open_steps.insert((turn, last));
                }
                self.chat_scroll_to(Some(turn))
            }
            words => {
                let words = words.to_string();
                self.chat_script = None;
                let open = self.chat_message(ChatMsg::SearchOpen);
                Task::batch([open, self.chat_message(ChatMsg::SearchInput(words))])
            }
        }
    }

    /// Types what he wrote into the session and submits it, then empties the box.
    fn chat_send(&mut self, id: &str) -> Task<Message> {
        let up = self.up();
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        let said = chat.draft.text();
        let said = said.trim_end_matches('\n');
        if (said.trim().is_empty() && chat.staged.is_empty() && chat.pasted.is_empty()) || !up {
            return Task::none();
        }
        let said = said.to_string();
        chat.recall = None;
        self.speech.stop_session(id);
        // Claude Code's own list opens a picker the conversation cannot show; Hangar's view
        // of the session's artifacts answers it instead.
        if matches!(said.trim(), "/artifacts" | "/artifact") {
            chat.draft = text_editor::Content::new();
            self.artifacts.shown = false;
            return self.set_view(id, super::panes::View::Artifacts);
        }
        if let Some(rewind) = chat.rewind.take() {
            chat.rewinding = Some((rewind, said));
            chat.draft = text_editor::Content::new();
            chat.note = Some("Volviendo a ese mensaje con /rewind…".into());
            self.send(|l| l.input(id, b"/rewind"));
            return Task::batch([
                later(ENTER_DELAY, to_app(ChatMsg::Enter(id.to_string()))),
                later(REWIND_WAIT, to_app(ChatMsg::RewindStep(id.to_string(), 1))),
            ]);
        }
        self.chat_say(id, said)
    }

    /// One step of a `/rewind` under way, each checked against the terminal's screen: (1) the
    /// list of his messages is open, and the arrows walk its pointer to the one he edited; (2)
    /// Claude Code asks what to restore, and only the conversation goes back; (3) the old
    /// words Claude Code put back in its prompt are cleared and the edited ones are sent. A
    /// screen that does not show what a step expects stops it, and the edited words go back
    /// into the box.
    fn chat_rewind_step(&mut self, id: &str, step: u8) -> Task<Message> {
        let Some((rewind, said)) = self.chats.get(id).and_then(|c| c.rewinding.clone()) else {
            return Task::none();
        };
        let lines = self.attached.get(id).map(|a| a.screen.last_lines(40)).unwrap_or_default();
        let stop = |app: &mut App, why: &str| {
            if let Some(chat) = app.chats.get_mut(id) {
                chat.rewinding = None;
                chat.note = Some(why.to_string());
                chat.draft = text_editor::Content::with_text(&said);
            }
            Task::none()
        };
        match step {
            1 => {
                let Some(moves) = crate::chat::history::rewind_moves(&lines, &rewind.label) else {
                    return stop(
                        self,
                        "No encontré ese mensaje en la lista de /rewind: quedó abierta en la terminal",
                    );
                };
                let arrow: &[u8] = if moves < 0 { b"\x1b[A" } else { b"\x1b[B" };
                let bytes = arrow.repeat(moves.unsigned_abs() as usize);
                if !bytes.is_empty() {
                    self.send(|l| l.input(id, &bytes));
                }
                Task::batch([
                    later(REWIND_KEY, to_app(ChatMsg::Enter(id.to_string()))),
                    later(REWIND_WAIT, to_app(ChatMsg::RewindStep(id.to_string(), 2))),
                ])
            }
            2 => {
                if let Some(asked) = prompt::read(&lines) {
                    let lower = |c: &prompt::Choice| c.label.to_lowercase();
                    let only = asked
                        .choices
                        .iter()
                        .find(|c| lower(c).contains("conversation") && !lower(c).contains("code"))
                        .or_else(|| {
                            asked.choices.iter().find(|c| lower(c).contains("conversation"))
                        });
                    let Some(choice) = only else {
                        return stop(
                            self,
                            "/rewind preguntó algo que no reconozco: quedó en la terminal",
                        );
                    };
                    let mut key = [0u8; 4];
                    let key = choice.key.encode_utf8(&mut key).as_bytes().to_vec();
                    self.send(|l| l.input(id, &key));
                }
                later(REWIND_WAIT, to_app(ChatMsg::RewindStep(id.to_string(), 3)))
            }
            _ => {
                // End of line, delete to its start, join the line above: once per line.
                let clear = b"\x05\x15\x08".repeat(rewind.lines);
                self.send(|l| l.input(id, &clear));
                if let Some(chat) = self.chats.get_mut(id) {
                    chat.rewinding = None;
                    chat.note = None;
                }
                self.chat_say(id, said)
            }
        }
    }

    /// Sends `said` with the long pastes and the files attached above the box, and empties
    /// the box.
    pub(super) fn chat_say(&mut self, id: &str, said: String) -> Task<Message> {
        let up = self.up();
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        if !up {
            chat.note = Some("sin conexión con hangard: no se mandó".into());
            return Task::none();
        }
        chat.draft = text_editor::Content::new();
        chat.slash_closed = false;
        let staged = std::mem::take(&mut chat.staged);
        let pasted = std::mem::take(&mut chat.pasted);
        self.chat_post(id, said, staged, pasted)
    }

    /// Sends `said` on its own, as a picker's command or a retry is: what he is writing in the
    /// box, its long pastes and its attached files stay there.
    pub(super) fn chat_command(&mut self, id: &str, said: String) -> Task<Message> {
        let up = self.up();
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        if !up {
            chat.note = Some("sin conexión con hangard: no se mandó".into());
            return Task::none();
        }
        self.chat_post(id, said, Vec::new(), Vec::new())
    }

    /// Shows a message as his at once and types it as soon as Claude Code can take it.
    fn chat_post(
        &mut self,
        id: &str,
        said: String,
        staged: Vec<PathBuf>,
        pasted: Vec<Pasted>,
    ) -> Task<Message> {
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        chat.note = None;
        // Shown at once; the transcript's own turn replaces it when Claude Code writes it.
        let after = chat.main.turns.last().map(|view| view.id);
        // The time names the bubble, so two messages of one millisecond get different ones.
        let newest = chat.sending.iter().map(|s| s.at_ms).max().unwrap_or(0);
        let at_ms = hangar_core::ids::now_ms().max(newest + 1);
        let files = pasted
            .iter()
            .map(|p| p.label.clone())
            .chain(staged.iter().map(|p| {
                p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            }))
            .collect();
        chat.sending.push(Sending { files, pasted, staged, ..Sending::new(&said, after, at_ms) });
        chat.place = None;
        if self.session(id).is_some_and(|s| s.asleep) {
            self.send(|l| l.wake(id));
        }
        let end = iced::widget::operation::scroll_to(
            list_id(id),
            AbsoluteOffset { x: None, y: Some(0.0) },
        );
        Task::batch([end, self.chat_type_when_ready(id, at_ms, 0)])
    }

    /// Types the message sent at `at_ms` once Claude Code can take it, and looks again a moment
    /// later while it cannot: the daemon drops what is typed into a session that is asleep,
    /// a dialog would read the words as its answer, and text typed after an earlier message
    /// that is still in the prompt would go out as part of it.
    fn chat_type_when_ready(&mut self, id: &str, at_ms: u64, waited: u64) -> Task<Message> {
        let Some(chat) = self.chats.get(id) else { return Task::none() };
        let waiting = |s: &Sending| s.at_ms == at_ms && s.phase == Phase::Waiting;
        let Some(at) = chat.sending.iter().position(waiting) else { return Task::none() };
        let lines = self.prompt_rows(id);
        let earlier = &chat.sending[..at];
        let stuck = |s: &Sending| {
            s.phase == Phase::Failed(Unsent::Kept)
                && crate::chat::prompt::unsent(&lines, &s.typed()) == Some(true)
        };
        if earlier.iter().any(stuck) {
            self.not_sent(id, at_ms, Unsent::Behind);
            return Task::none();
        }
        let attached = self.attached.contains_key(id);
        // What keeps it from being typed now, which is also why it would be given up on.
        let why = if earlier.iter().any(Sending::on_its_way) {
            Some(Unsent::Behind)
        } else if self.session(id).is_some_and(|s| s.asleep) {
            Some(Unsent::NotTyped)
        } else if attached && crate::chat::prompt::blocked(&lines) {
            Some(Unsent::Asked)
        } else {
            None
        };
        let no_box = attached && !crate::chat::prompt::ready(&lines);
        let typed = chat.sending[at].typed();
        let held = attached && crate::chat::prompt::unsent(&lines, &typed) == Some(true);
        let again = |waited: u64| {
            let waited = waited + READY_POLL.as_millis() as u64;
            later(READY_POLL, to_app(ChatMsg::TypeWhenReady(id.to_string(), at_ms, waited)))
        };
        match why {
            Some(_) if Duration::from_millis(waited) < READY_WAIT => again(waited),
            Some(why) => {
                self.not_sent(id, at_ms, why);
                Task::none()
            }
            None if no_box && !self.box_wait_over(id, at) => again(waited),
            // An earlier typing of it can show in the prompt late: typing again would send it
            // twice, so only Enter is left to press.
            None if held => {
                if let Some(sent) = self.chats.get_mut(id).and_then(|chat| chat.sending.get_mut(at))
                {
                    sent.phase = Phase::Typed;
                }
                later(ECHO_POLL, to_app(ChatMsg::EnterWhenShown(id.to_string(), typed, 0)))
            }
            // A screen that shows neither the box nor a dialog may be one this reading does
            // not know: the message is typed anyway, and Enter still waits for the box.
            None => self.chat_type(id, at),
        }
    }

    /// Settles every message whose own looks at the screen should have settled it already, so
    /// no bubble stays on its way for good when a look was lost: one still waiting to be typed
    /// is typed now or given up on with its reason, and one typed long ago is left in the prompt
    /// as [`Unsent::Kept`]. Also sends again each message whose retry on its own is due. Runs
    /// on the window's clock.
    pub(super) fn chat_overdue(&mut self) -> Task<Message> {
        let now = hangar_core::ids::now_ms();
        let age = |s: &Sending| Duration::from_millis(now.saturating_sub(s.tried_ms));
        let mut waiting = Vec::new();
        let mut typed = Vec::new();
        let mut due = Vec::new();
        for (id, chat) in &mut self.chats {
            for sent in &mut chat.sending {
                if sent.retrying() && sent.retry_ms.is_some_and(|at| at <= now) {
                    due.push((id.clone(), sent.at_ms));
                    continue;
                }
                match sent.phase {
                    Phase::Waiting if age(sent) >= TYPE_OVERDUE => {
                        sent.box_waited = BOX_WAIT.as_millis() as u64;
                        waiting.push((id.clone(), sent.at_ms));
                    }
                    Phase::Typed | Phase::Entered if age(sent) >= SEND_OVERDUE => {
                        typed.push((id.clone(), sent.at_ms));
                    }
                    _ => {}
                }
            }
        }
        for (id, at_ms) in typed {
            self.not_sent(&id, at_ms, Unsent::Kept);
        }
        let waited = READY_WAIT.as_millis() as u64;
        let mut looks: Vec<Task<Message>> = waiting
            .into_iter()
            .map(|(id, at_ms)| self.chat_type_when_ready(&id, at_ms, waited))
            .collect();
        looks.extend(due.into_iter().map(|(id, at_ms)| self.chat_resend(&id, at_ms)));
        Task::batch(looks)
    }

    /// Counts one more look at a screen with no input box and no dialog, and says whether the
    /// `at`th message already waited [`BOX_WAIT`] on such screens. The time it waited for its
    /// session to wake does not count: Claude Code draws its box some seconds after that.
    fn box_wait_over(&mut self, id: &str, at: usize) -> bool {
        let Some(sent) = self.chats.get_mut(id).and_then(|chat| chat.sending.get_mut(at)) else {
            return true;
        };
        let over = Duration::from_millis(sent.box_waited) >= BOX_WAIT;
        sent.box_waited += READY_POLL.as_millis() as u64;
        over
    }

    /// Types the `at`th waiting message into the session: his words, then each long paste,
    /// then the attached files. The files go last: Claude Code reads a pasted picture's file
    /// before it shows `[Image #N]`, and words typed meanwhile would land first.
    fn chat_type(&mut self, id: &str, at: usize) -> Task<Message> {
        let Some(sent) = self.chats.get_mut(id).and_then(|chat| chat.sending.get_mut(at)) else {
            return Task::none();
        };
        sent.phase = Phase::Typed;
        let (said, staged, pasted) = (sent.said.clone(), sent.staged.clone(), sent.pasted.clone());
        let mut typed = sent.typed();
        // An LF is a line break inside Claude Code's prompt; the CR after it submits.
        // A message with line breaks goes as one bracketed paste, so Claude Code knows where
        // it ends and reads the Enter after it as submit, not as one more line of it.
        let bracketed = self.attached.get(id).is_some_and(|a| {
            a.screen.mode().contains(alacritty_terminal::term::TermMode::BRACKETED_PASTE)
        });
        let length = said.len() + pasted.iter().map(|p| p.text.len()).sum::<usize>();
        typed.before = crate::chat::prompt::marks(&self.prompt_rows(id));
        if !said.is_empty() {
            let alone = staged.is_empty() && pasted.is_empty();
            let said = match self.voice_note_for(id, &said) {
                true => hangar_core::speech::script::message(&said),
                false => said,
            };
            let typed = if alone { said } else { format!("{said} ") };
            let bytes = match bracketed && typed.contains('\n') {
                true => hangar_core::terminal::keys::paste(&typed, true),
                false => typed.into_bytes(),
            };
            self.send(|l| l.input(id, &bytes));
        }
        // Each long paste goes whole, as one bracketed paste: Claude Code folds it in its
        // prompt to "[Pasted text #N]" and keeps every line in the transcript.
        for paste in &pasted {
            let bytes = hangar_core::terminal::keys::paste(&paste.text, true);
            self.send(|l| l.input(id, &bytes));
        }
        if !staged.is_empty() {
            let pasted = crate::app::terminal::paste::for_claude(&staged);
            self.send(|l| l.input(id, &pasted));
        }
        // Enter goes once Claude Code shows the whole message in its prompt: an Enter that
        // reaches it in the same read as the text, or while it reads a pasted picture, is lost.
        match self.attached.contains_key(id) {
            true => later(ECHO_POLL, to_app(ChatMsg::EnterWhenShown(id.to_string(), typed, 0))),
            false => {
                // No screen to read the prompt from: Enter goes after a fixed wait, unchecked.
                self.set_phase(id, &typed, Phase::Sent);
                self.prompted(id);
                later(enter_delay(length), to_app(ChatMsg::Enter(id.to_string())))
            }
        }
    }

    /// "Reintentar" under a message that did not go, or the retry the chat makes on its own:
    /// Enter again when the prompt still holds it, and otherwise the whole message typed again
    /// once Claude Code can take it.
    fn chat_resend(&mut self, id: &str, at_ms: u64) -> Task<Message> {
        let lines = self.prompt_rows(id);
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        // Claude Code may have taken it after all: typing it again would send it twice.
        chat.settle_sending(hangar_core::ids::now_ms());
        let failed = |s: &&mut Sending| s.at_ms == at_ms && s.failed();
        let Some(sent) = chat.sending.iter_mut().find(failed) else { return Task::none() };
        // A new try: the clock's waits count from now, not from when he wrote it.
        sent.tried_ms = hangar_core::ids::now_ms();
        sent.retry_ms = None;
        sent.box_waited = 0;
        let typed = sent.typed();
        if crate::chat::prompt::unsent(&lines, &typed) == Some(true) {
            sent.phase = Phase::Typed;
            return later(ECHO_POLL, to_app(ChatMsg::EnterWhenShown(id.to_string(), typed, 0)));
        }
        sent.phase = Phase::Waiting;
        if self.session(id).is_some_and(|s| s.asleep) {
            self.send(|l| l.wake(id));
        }
        self.chat_type_when_ready(id, at_ms, 0)
    }

    /// Whether a message to `id` carries the voice mode's note, which asks its agent for a
    /// spoken script: the voice is on for it, it is not a spoken conversation (whose own note
    /// asks for spoken replies) and it is not a command.
    pub(super) fn voice_note_for(&self, id: &str, said: &str) -> bool {
        let command = said.trim_start().starts_with('/');
        self.speech_record().speaks_for(id) && !self.speech.conversing.contains_key(id) && !command
    }

    /// The presentation of what the voice is saying in `id`: the segment's visual, or its words
    /// when it shows nothing, and where it is among the rest.
    fn presentation<'a>(&'a self, id: &str) -> Option<Element<'a, Message>> {
        let p = &self.palette;
        let showing = self.speech.showing(id)?;
        let segment = showing.current()?.clone();
        let total = showing.segments.len();
        let at = showing.at.min(total.saturating_sub(1)) + 1;
        let header = text(format!("Mostrando mientras te hablo · {at} de {total}"))
            .size(11)
            .color(color(p.text.tertiary));
        let body: Element<'a, Message> = match &segment.show {
            Some(show) => self
                .visual(id, hangar_chat::components::LANGUAGE, show)
                .unwrap_or_else(|| text(segment.say.clone()).size(ty::READ).into()),
            None => text(segment.say.clone()).size(ty::READ).color(color(p.text.secondary)).into(),
        };
        let card = column![header, scrollable(body).height(Length::Shrink)].spacing(6);
        Some(
            container(card)
                .padding([8, 10])
                .width(Length::Fill)
                .max_height(PRESENTATION_HEIGHT)
                .style(move |_| panel_box(p))
                .into(),
        )
    }

    /// Gives up on this try of the message sent at `at_ms`. While [`AUTO_RETRIES`] are left the
    /// clock sends it again after [`retry_wait`]; after them its bubble says why and offers to
    /// send it again. The window's log keeps what the screen showed, without his words.
    fn not_sent(&mut self, id: &str, at_ms: u64, why: Unsent) {
        let lines = self.prompt_rows(id);
        let Some(chat) = self.chats.get_mut(id) else { return };
        let Some(sent) = chat.sending.iter_mut().find(|s| s.at_ms == at_ms) else { return };
        sent.phase = Phase::Failed(why);
        let wait = (sent.auto_retries < AUTO_RETRIES).then(|| retry_wait(sent.auto_retries));
        sent.auto_retries += u8::from(wait.is_some());
        sent.retry_ms = wait.map(|w| hangar_core::ids::now_ms() + w.as_millis() as u64);
        let ready = crate::chat::prompt::ready(&lines);
        let blocked = crate::chat::prompt::blocked(&lines);
        let next = match wait {
            Some(wait) => format!("sent again in {} s", wait.as_secs()),
            None => "no retries left".to_string(),
        };
        eprintln!(
            "hangar-next: message to {id} not sent ({why:?}): input box on screen {ready}, \
             dialog on screen {blocked}; {next}"
        );
        // An Enter that left the message in the prompt started no work.
        if why == Unsent::Kept && self.local.prompted.remove(id).is_some() {
            self.models.clear();
        }
        self.release(id);
    }

    /// Shows `id` working from the moment Enter submits a message to it, until the daemon,
    /// which hears it from Claude Code's hook seconds later, says so itself.
    fn prompted(&mut self, id: &str) {
        self.local.prompted.insert(id.to_string(), hangar_core::ids::now_ms());
        self.models.clear();
    }

    /// Moves the bubble of one send to `phase`, unless it was given up on meanwhile.
    fn set_phase(&mut self, id: &str, typed: &crate::chat::prompt::Typed, phase: Phase) {
        let Some(chat) = self.chats.get_mut(id) else { return };
        let this = |s: &&mut Sending| s.at_ms == typed.sent_at && s.said == typed.said;
        for sent in chat.sending.iter_mut().filter(this).filter(|s| !s.failed()) {
            sent.phase = phase;
        }
        // A session kept attached only for this message is let go once it went.
        if phase == Phase::Sent {
            self.release(id);
        }
    }

    fn prompt_rows(&self, id: &str) -> Vec<String> {
        self.attached.get(id).map(|a| a.screen.last_lines(PROMPT_ROWS)).unwrap_or_default()
    }

    fn chat_mic(&mut self, id: String) -> Task<Message> {
        if self.dictation.is_some() {
            return self.chat_mic_stop();
        }
        self.dictate_start(Spoken::Chat(id), false)
    }

    /// Starts recording for `target`; `held` when F8 is held down for it.
    pub(super) fn dictate_start(&mut self, target: Spoken, held: bool) -> Task<Message> {
        let voice = self.config.as_ref().map(|c| c.voice.clone()).unwrap_or_default();
        if !voice.ready() {
            self.dictate_note(&target, missing_voice(&voice));
            return Task::none();
        }
        let dir = hangar_core::config::roots(self.profile.as_deref()).state.join("dictado");
        // The folder is made off the window's thread; recording starts once it exists.
        background(move || {
            let made = std::fs::create_dir_all(&dir).map(|()| dir).map_err(|e| e.to_string());
            to_app(ChatMsg::DictateFolder(target, held, made))
        })
    }

    /// The dictation folder is ready (or could not be made): start recording into it.
    fn dictate_record(
        &mut self,
        target: Spoken,
        held: bool,
        made: Result<PathBuf, String>,
    ) -> Task<Message> {
        let Ok(dir) = made else {
            self.dictate_note(&target, "no pude preparar la carpeta del dictado".into());
            return Task::none();
        };
        if self.dictation.is_some() {
            return Task::none();
        }
        let wav = dir.join(format!("{}.wav", hangar_core::ids::now_ms()));
        match Recorder::start(&wav) {
            Ok(recorder) => {
                self.dictation_seq += 1;
                let seq = self.dictation_seq;
                let started_ms = hangar_core::ids::now_ms();
                let said = match held {
                    true => "grabando… soltá F8 para parar",
                    false => "grabando… clic de nuevo para parar",
                };
                self.dictate_note(&target, said.into());
                self.dictation = Some(Dictation { target, recorder, wav, seq, started_ms, held });
                later(RECORDING, to_app(ChatMsg::MicTimeout(seq)))
            }
            Err(e) => {
                self.dictate_note(&target, e);
                Task::none()
            }
        }
    }

    /// A word about the dictation where its words go: the conversation's note, or the status
    /// bar for the other places.
    fn dictate_note(&mut self, target: &Spoken, said: String) {
        match target {
            Spoken::Chat(id) => {
                if let Some(chat) = self.chats.get_mut(id) {
                    chat.note = Some(said);
                }
            }
            _ => self.notice = Some(said),
        }
    }

    fn chat_mic_stop(&mut self) -> Task<Message> {
        self.dictate_stop(false)
    }

    /// Stops recording and turns it into words; `cancel` throws the recording away.
    pub(super) fn dictate_stop(&mut self, cancel: bool) -> Task<Message> {
        let Some(Dictation { target, recorder, wav, .. }) = self.dictation.take() else {
            return Task::none();
        };
        if cancel {
            self.dictate_note(&target, "dictado cancelado".into());
            return background(move || {
                let _ = recorder.finish();
                let _ = std::fs::remove_file(&wav);
                Message::Notice(Some("dictado cancelado".into()))
            });
        }
        self.dictate_note(&target, "escuchando lo grabado…".into());
        let voice = self.config.as_ref().map(|c| c.voice.clone()).unwrap_or_default();
        background(move || {
            let heard = recorder.finish().and_then(|()| {
                transcribe(&voice, &wav).ok_or_else(|| "no pude transcribir lo grabado".into())
            });
            // The audio is of no use to anybody once it is words.
            let _ = std::fs::remove_file(&wav);
            to_app(ChatMsg::Dictated(target, heard))
        })
    }

    /// Words dictated with F8 for a place other than a conversation's box.
    fn dictated(&mut self, target: Spoken, heard: Result<String, String>) -> Task<Message> {
        let said = match heard {
            Ok(said) if !said.trim().is_empty() => said.trim().to_string(),
            Ok(_) => {
                self.notice = Some("no le entendí nada a eso".into());
                return Task::none();
            }
            Err(e) => {
                self.notice = Some(e);
                return Task::none();
            }
        };
        self.notice = None;
        match target {
            Spoken::Peek(id) => {
                if let Some(peek) = self.peek.as_mut().filter(|p| p.id == id) {
                    peek.reply = join_words(&peek.reply, &said);
                    peek.sent = false;
                }
            }
            Spoken::Bandeja => {
                if let super::Overlay::Bandeja { reply, .. } = &mut self.overlay {
                    *reply = join_words(reply, &said);
                }
            }
            // Typed and never sent, so he reads it before Enter.
            Spoken::Terminal(id) => self.send(|l| l.input(&id, said.as_bytes())),
            Spoken::Chat(_) => {}
        }
        Task::none()
    }

    /// Keys chat mode takes before the keymap: search, jumps, the end. `None` lets the key go
    /// on; a key nothing takes then lands in the box instead of the terminal.
    pub(super) fn chat_key(&mut self, stroke: crate::keymap::Stroke) -> Option<Task<Message>> {
        use crate::keymap::KeyName;
        if self.chat_viewer.is_some() {
            let plain = !stroke.ctrl && !stroke.alt;
            match stroke.key {
                KeyName::Escape => return Some(self.chat_message(ChatMsg::View(None))),
                KeyName::Left if plain => return Some(self.gallery_step(-1)),
                KeyName::Right | KeyName::Space if plain => {
                    return Some(self.gallery_step(1));
                }
                _ => {}
            }
        }
        let id = self.focused().map(String::from)?;
        if !self.chat_on(&id) {
            return None;
        }
        let plain = !stroke.ctrl && !stroke.alt && !stroke.shift;
        let selected = self.chats.get(&id).and_then(|c| c.selection).is_some_and(|s| !s.is_empty());
        if selected && stroke.ctrl && !stroke.alt && stroke.key == KeyName::Char('c') {
            return Some(self.chat_copy_selection(&id));
        }
        if stroke.key == KeyName::Escape
            && let Some(chat) = self.chats.get_mut(&id)
            && (chat.hover.is_some() || chat.selection.is_some())
        {
            chat.hover = None;
            chat.selection = None;
            return Some(Task::none());
        }
        let message = match stroke.key {
            KeyName::Char('f') if stroke.ctrl && !stroke.alt && !stroke.shift => {
                ChatMsg::SearchOpen
            }
            KeyName::Char('e') if stroke.ctrl && !stroke.alt && !stroke.shift => {
                let chat = self.chats.get(&id)?;
                let turn = chat.pointed.filter(|t| chat.thread().index_of(*t).is_some())?;
                ChatMsg::Collapse(id.clone(), turn)
            }
            KeyName::Up if stroke.alt => ChatMsg::JumpUser(false),
            KeyName::Down if stroke.alt => ChatMsg::JumpUser(true),
            KeyName::Escape if self.chats.get(&id).is_some_and(|c| c.search.is_some()) => {
                ChatMsg::SearchClose
            }
            KeyName::Escape if self.chats.get(&id).is_some_and(|c| c.open != Open::Session) => {
                ChatMsg::Open(id.clone(), Open::Session)
            }
            KeyName::Other if plain => return None,
            _ => return None,
        };
        Some(self.chat_message(message))
    }

    /// A press, drag or release on a selectable line, or the pointer resting on a link.
    fn chat_gesture(&mut self, id: &str, gesture: Gesture) -> Task<Message> {
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        match gesture {
            Gesture::Press { key, at, clicks, shift } => {
                chat.hover = None;
                let line = line_text(chat.thread(), key).unwrap_or_default();
                chat.selection = match (clicks, shift, chat.selection) {
                    (1, true, Some(mut held)) => {
                        held.focus = (key, at);
                        Some(held)
                    }
                    (2, _, _) => {
                        let (start, end) = select::word_at(&line, at);
                        Some(Selection { anchor: (key, start), focus: (key, end) })
                    }
                    (3, _, _) => Some(Selection { anchor: (key, 0), focus: (key, line.len()) }),
                    _ => Some(Selection::at(key, at)),
                };
                chat.selecting = clicks == 1;
            }
            Gesture::Drag { key, at } => {
                if chat.selecting
                    && let Some(selection) = chat.selection.as_mut()
                {
                    selection.focus = (key, at);
                }
            }
            Gesture::Release => {
                chat.selecting = false;
                if chat.selection.is_some_and(|s| s.is_empty()) {
                    chat.selection = None;
                }
            }
            Gesture::Hover(None) => chat.hover = None,
            Gesture::Hover(Some((key, link))) => {
                let same = chat.hover.as_ref().is_some_and(|h| h.key == key && h.link == link);
                if chat.selecting || same {
                    return Task::none();
                }
                chat.hover = Some(Hover { key, link: link.clone(), ready: false, body: None });
                return later(HOVER_DELAY, to_app(ChatMsg::HoverReady(id.to_string(), key, link)));
            }
        }
        Task::none()
    }

    /// The pointer rested on a name in code: what was found before, or a lookup in the files
    /// the turn's tools touched, through the daemon, off the window's thread.
    fn symbol_hover(
        &mut self,
        id: &str,
        key: LineKey,
        link: &str,
        name: String,
        cwd: PathBuf,
    ) -> Task<Message> {
        let daemon = self.daemon().cloned();
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        let Some(hover) = chat.hover.as_mut().filter(|h| h.key == key && h.link == link) else {
            return Task::none();
        };
        hover.ready = true;
        if let Some(known) = chat.symbols.get(&name) {
            hover.body = Some(known.clone());
            return Task::none();
        }
        let Some(daemon) = daemon else {
            hover.body = Some(HoverBody::Unknown(format!("{name}: sin conexión con hangard")));
            return Task::none();
        };
        let files = turn_files(chat.thread(), key.0);
        let (id, link) = (id.to_string(), link.to_string());
        background(move || {
            let ask = |request| match daemon.code(request).recv_timeout(Duration::from_secs(4)) {
                Ok(Ok(answer)) => Some(answer),
                _ => None,
            };
            let body = match crate::chat::hover::find(&ask, &cwd, &files, &name) {
                Some(found) => HoverBody::Symbol(found),
                None => HoverBody::Unknown(format!(
                    "No encontré {name} en los archivos que tocó este turno"
                )),
            };
            to_app(ChatMsg::HoverLoaded(id, link, body))
        })
    }

    /// Space in the box. A tap types its space in the box when it holds text; a press that
    /// lasts [`voice::HOLD_AFTER_MS`] becomes a dictation. The keyboard's own repeats are
    /// ignored: they come at the pace of the window's frames, too uneven for Claude Code.
    fn voice_key(&mut self, id: &str) -> Task<Message> {
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        let typed_since = chat.voice.as_ref().is_some_and(|v| {
            v.released_ms.is_none() && v.after.as_ref().is_some_and(|a| *a != chat.draft.text())
        });
        if typed_since {
            // He typed between two spaces: the last one was a tap, and this one starts anew.
            chat.voice = None;
            chat.note = None;
            self.voice_repeat = None;
        }
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        if let Some(voice) = chat.voice.as_ref() {
            // Still transcribing the last one, so Claude Code's line is not touched, but a
            // space typed after a word still lands in the box.
            if voice.released_ms.is_some() && !chat.draft.text().trim().is_empty() {
                chat.draft.perform(text_editor::Action::Edit(text_editor::Edit::Insert(' ')));
            }
            return Task::none();
        }
        let typed_space = !chat.draft.text().trim().is_empty();
        if typed_space {
            chat.draft.perform(text_editor::Action::Edit(text_editor::Edit::Insert(' ')));
        }
        chat.voice = Some(voice::Voice {
            presses: 1,
            pressed_ms: hangar_core::ids::now_ms(),
            typed_space,
            after: Some(chat.draft.text()),
            ..Default::default()
        });
        self.voice_seq += 1;
        let hold = ChatMsg::VoiceHold(id.to_string(), self.voice_seq);
        later(Duration::from_millis(voice::HOLD_AFTER_MS), to_app(hold))
    }

    /// Space is still down: a hold. The space typed for a tap goes, and the spaces start.
    fn voice_hold(&mut self, id: &str, seq: u64) -> Task<Message> {
        if seq != self.voice_seq {
            return Task::none();
        }
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        let Some(voice) = chat.voice.as_mut().filter(|v| v.presses == 1) else {
            return Task::none();
        };
        if voice.released_ms.is_some() {
            return Task::none();
        }
        voice.presses = 2;
        if std::mem::take(&mut voice.typed_space) {
            chat.draft.perform(text_editor::Action::Edit(text_editor::Edit::Backspace));
        }
        voice.after = Some(chat.draft.text());
        chat.note = Some("Escuchando… suelta Espacio para terminar".into());
        if self.session(id).is_some_and(|s| s.asleep) {
            self.send(|l| l.wake(id));
        }
        if let Some(link) = self.daemon().cloned() {
            let session = id.to_string();
            let send = move || link.input(&session, b" ");
            self.voice_repeat = Some(voice::Repeater::start(send, self.space_every));
        }
        later(Duration::from_millis(voice::POLL_MS), to_app(ChatMsg::VoicePoll(id.to_string())))
    }

    /// Space went up: a tap is over, a hold stops its spaces and waits for the text.
    fn voice_up(&mut self, id: &str) -> Task<Message> {
        self.voice_repeat = None;
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        let Some(voice) = chat.voice.as_mut() else { return Task::none() };
        if voice.released_ms.is_some() {
            return Task::none();
        }
        if voice.was_tap() {
            chat.voice = None;
            chat.note = None;
            return Task::none();
        }
        let now = hangar_core::ids::now_ms();
        voice.released_ms = Some(now);
        voice.changed_ms = now;
        chat.note = Some("Transcribiendo…".into());
        Task::none()
    }

    /// The session whose Space is held for dictation, so its key going up ends it.
    pub(super) fn voice_held(&self) -> Option<String> {
        self.chats
            .iter()
            .find(|(_, chat)| chat.voice.as_ref().is_some_and(|v| v.released_ms.is_none()))
            .map(|(id, _)| id.clone())
    }

    /// Reads Claude Code's input line; once the text settles it moves into the box.
    fn voice_poll(&mut self, id: &str) -> Task<Message> {
        let heard = self
            .attached
            .get(id)
            .and_then(|attached| voice::input_line(&attached.screen.last_lines(VOICE_ROWS)));
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        let Some(dictation) = chat.voice.as_mut() else { return Task::none() };
        let now = hangar_core::ids::now_ms();
        let held_too_long = dictation.released_ms.is_none()
            && now.saturating_sub(dictation.pressed_ms) > voice::MAX_HOLD_MS;
        if held_too_long {
            // The window never saw Space go up, as when the key was let go elsewhere.
            dictation.released_ms = Some(now);
            dictation.changed_ms = now;
            self.voice_repeat = None;
        }
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        let Some(dictation) = chat.voice.as_mut() else { return Task::none() };
        match dictation.read(heard, now) {
            voice::Step::Wait => {
                let doing = match dictation.released_ms {
                    Some(_) => "Transcribiendo…",
                    None => "Escuchando…",
                };
                chat.note = Some(match dictation.heard.is_empty() {
                    true if dictation.released_ms.is_none() => {
                        "Escuchando… suelta Espacio para terminar".into()
                    }
                    true => doing.into(),
                    false => format!("{doing} {}", dictation.heard),
                });
                later(Duration::from_millis(voice::POLL_MS), to_app(ChatMsg::VoicePoll(id.into())))
            }
            voice::Step::Take(said) => {
                chat.voice = None;
                chat.note = None;
                let keys = voice::clear_keys(&said);
                // What he had typed stays; the words go where the cursor is.
                let at = chat.draft.cursor().position;
                let before = chat.draft.line(at.line).and_then(|line| {
                    let before = line.text.chars().take(at.column).last();
                    before.or(at.line.checked_sub(1).map(|_| '\n'))
                });
                let spoken = voice::joined(before, &said);
                let edit = text_editor::Edit::Paste(std::sync::Arc::new(spoken));
                chat.draft.perform(text_editor::Action::Edit(edit));
                self.send(|l| l.input(id, &keys));
                iced::widget::operation::focus(box_id(id))
            }
            voice::Step::Nothing => {
                chat.voice = None;
                chat.note = Some(
                    "Claude Code no escribió nada. Revisa que /voice esté en modo hold y que el micrófono funcione."
                        .into(),
                );
                self.send(|l| l.input(id, &voice::clear_keys("")));
                Task::none()
            }
        }
    }

    /// Ctrl+C with a selection: its text, code lines as written, on the clipboard.
    fn chat_copy_selection(&mut self, id: &str) -> Task<Message> {
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        let Some(selection) = chat.selection else { return Task::none() };
        let said = selected_text(chat.thread(), selection);
        chat.last_copy = Some(said.clone());
        iced::clipboard::write(said)
    }

    /// The pane's body in chat mode.
    pub(super) fn chat_view(&self, id: &str) -> Element<'_, Message> {
        let p = &self.palette;
        if !self.chats.contains_key(id) {
            return Space::new().into();
        }
        let id = id.to_string();
        // The column and the rails depend on the pane's width, known only at layout.
        let body = responsive(move |size| self.chat_body(&id, size.width));
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: fill(color(p.bg.base)),
                ..container::Style::default()
            })
            .into()
    }

    /// The conversation laid out across `width`: one reading column that the list, the strips
    /// and the box share, and the rails beside it when they fit.
    fn chat_body<'a>(&'a self, id: &str, width: f32) -> Element<'a, Message> {
        let p = &self.palette;
        let Some(chat) = self.chats.get(id) else { return Space::new().into() };
        let cwd = self.session(id).map(|s| s.folder.clone()).unwrap_or_default();
        let sub = matches!(chat.open, Open::Agent(_));
        let failed = if sub { &chat.sub_failed } else { &chat.failed };
        let thread = chat.thread();
        let turns = !matches!(chat.open, Open::Output(_)) && thread.loaded;
        let marks = if turns { thread.minimap() } else { Vec::new() };
        let minimap = if marks.len() < 2 { 0.0 } else { MINIMAP_WIDTH };
        let media = if chat.media_open { MEDIA_PANEL } else { 0.0 };
        let agents = if chat.subagents_open { subagents::PANEL_WIDTH } else { 0.0 };
        // What sits right of the list and is left out of the centring.
        let mut reserved = minimap + media + agents;
        let mut cols = side::columns(width - reserved);
        let wide = cols.rail.is_some();
        let rails = turns && wide && !self.local.settings.chat.hide_rails;
        let panel = turns && !wide && chat.rail_open;
        if panel {
            reserved += RAIL_PANEL;
            cols = side::columns(width - reserved);
        }
        let mut body = column![];
        // Empty slots keep the list's place among the column's children, so opening the
        // search keeps where the list was scrolled to.
        body = body.push(match &chat.search {
            Some(search) => search_bar(search, p),
            None => Space::new().into(),
        });
        body = body.push(match chat.open != Open::Session {
            true => self.breadcrumb(id, chat),
            false => Space::new().into(),
        });
        // The footer and the background chips share one thin row below, gone when both are
        // empty, and the tasks' list opens over the messages; with the rails shown the tasks
        // are listed in the right one instead.
        let (strip, listed) = if rails { (None, None) } else { self.strip_view(id, chat) };
        let content: Element<'a, Message> = match &chat.open {
            Open::Output(_) => output_view(&chat.output, p),
            _ => match (thread.loaded, failed, self.local.sessions.get(id)) {
                (false, Some(why), _) => note(why.clone(), p),
                (false, None, _) if !sub && self.claude_id(id).is_none() => {
                    note("esta sesión todavía no reportó su id de Claude Code".into(), p)
                }
                // Claude Code writes the transcript at the first prompt; the reader is already
                // waiting for it.
                (false, None, extra) if !sub && extra.is_none_or(|e| e.transcript.is_none()) => {
                    note("Esperando a Claude Code…".into(), p)
                }
                (false, _, _) => note("Leyendo la conversación…".into(), p),
                // Claude Code may write the file before any message: an empty list says nothing.
                (true, _, _)
                    if !sub
                        && thread.at_start
                        && thread.turns.is_empty()
                        && chat.sending.is_empty() =>
                {
                    note("Esperando el primer mensaje…".into(), p)
                }
                (true, _, _) => {
                    // The layers stay the same whether the rails or the pill show: wrapping
                    // the list only when the pill appears rebuilt its scroll state and threw
                    // the reader back to the end on his first notch up.
                    let list = self.turns_view(id, chat, thread, sub, &cwd, cols);
                    let rails: Element<'a, Message> = match rails {
                        true => self.rails_view(id, chat, &cwd, cols),
                        false => Space::new().into(),
                    };
                    let pill = self.end_pill(chat).filter(|_| !sub);
                    let pill = pill.unwrap_or_else(|| Space::new().into());
                    let listed = match listed {
                        Some(listed) => tasks_popover(listed, cols, p),
                        None => Space::new().into(),
                    };
                    stack![list, rails, pill, listed].into()
                }
            },
        };
        let content = self.starting_view(id, chat, content);
        let mut area = row![container(content).width(Length::Fill).height(Length::Fill)];
        if minimap > 0.0 {
            area = area.push(self.minimap_view(id, &marks));
        }
        if panel {
            area = area.push(self.rail_panel(id, chat, &cwd));
        }
        if chat.subagents_open {
            area = area.push(self.subagents_panel(id, chat));
        }
        if chat.media_open {
            let transcript = self.local.sessions.get(id).and_then(|e| e.transcript.as_deref());
            area = area.push(self.media_panel(id, chat, transcript));
        }
        body = body.push(area.height(Length::Fill));
        // The footer repeats the last answer's closing lines, so it only shows once he has
        // scrolled them out of view.
        let away = chat.left_end.is_some() || chat.scroll.offset > panels::AWAY_FROM_END;
        let footer = away.then(|| self.footer_view(chat.thread(), strip.is_some(), p)).flatten();
        // The slot stays when the row goes, so the box below keeps its place and its focus.
        if footer.is_none() && strip.is_none() {
            body = body.push(Space::new());
        } else {
            let footer = footer.unwrap_or_else(|| Space::new().width(Length::Fill).into());
            let mut bottom = row![footer].align_y(iced::Alignment::Center).width(Length::Fill);
            if let Some(strip) = strip {
                bottom = bottom.push(strip);
            }
            body = body.push(
                container(in_column(bottom.into(), cols, reserved)).width(Length::Fill).style(
                    move |_| container::Style {
                        background: fill(color(p.bg.panel)),
                        ..Default::default()
                    },
                ),
            );
        }
        let composer = container(self.composer(id, chat, cols.column)).id(composer_id(id));
        body = body.push(in_column(composer.into(), cols, reserved));
        body.into()
    }

    /// What the conversation shows while it has no transcript to read, as T3 Code's starting
    /// state: "Iniciando Claude Code…" for the first [`STARTING`], then that Claude Code waits
    /// in the terminal (a login, a trust question, an account to pick) with a way to go there,
    /// above `note`, what the list would say without a transcript. Anything else is `note`.
    fn starting_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        note: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let reading = self.local.sessions.get(id).is_some_and(|e| e.transcript.is_some());
        if chat.open != Open::Session || chat.main.loaded || chat.failed.is_some() || reading {
            chat.starting_since.set(None);
            return note;
        }
        let now = hangar_core::ids::now_ms();
        let since = chat.starting_since.get().unwrap_or(now);
        chat.starting_since.set(Some(since));
        let said = |line: &'a str, size: f32, tint| text(line).size(size).color(color(tint));
        let body: Element<'a, Message> = if now < since + STARTING {
            // The follower's own line ("Esperando a Claude Code…", or a missing id) stays
            // under it, so the reason is on screen from the first second.
            column![
                said("Iniciando Claude Code…", 14.0, p.text.secondary),
                container(note).height(STARTING_NOTE),
            ]
            .spacing(10)
            .align_x(iced::Alignment::Center)
            .max_width(420)
            .into()
        } else {
            let go = button(text("Ver la terminal").size(13).font(UI_MEDIUM))
                .padding([5, 12])
                .on_press(Message::Run(crate::keymap::Action::ModeTerminal))
                .style(move |_, status| secondary(p, status));
            column![
                said("Claude Code espera en la terminal", 14.0, p.text.primary),
                said(
                    "Todavía no escribió la conversación: puede estar pidiendo que inicies \
                     sesión, que confíes en la carpeta o que elijas una cuenta.",
                    12.5,
                    p.text.tertiary,
                ),
                container(note).height(STARTING_NOTE),
                go,
            ]
            .spacing(10)
            .align_x(iced::Alignment::Center)
            .max_width(420)
            .into()
        };
        container(body).center(Length::Fill).into()
    }

    /// "Chat | Terminal" in the pane's header, as T3 Code's view toggle: the session as its
    /// conversation or as its terminal, the one shown lit. In the code view neither is.
    pub(super) fn mode_switch<'a>(&'a self, id: &str) -> Element<'a, Message> {
        use super::modes::Mode;
        use crate::keymap::Action;
        let p = &self.palette;
        let now = self.mode_of(id);
        let side = |label: &'a str, mode: Mode, action: Action, tip: &'a str| {
            let on = now == mode;
            let label = text(label).size(12).font(if on { UI_MEDIUM } else { super::UI });
            let press = button(container(label).center_y(Length::Fill))
                .padding([0, 10])
                .height(controls::SMALL - 6.0)
                .on_press(Message::Run(action))
                .style(move |_, status| button::Style {
                    background: on.then(|| iced::Background::Color(color(p.bg.selected))),
                    text_color: color(if on { p.text.primary } else { p.text.secondary }),
                    border: Border {
                        radius: (controls::ROW_RADIUS - 1.0).into(),
                        ..Border::default()
                    },
                    ..controls::ghost(p, status)
                });
            hover_tip(press, tip_box(tip, p), tooltip::Position::Bottom)
        };
        let both = row![
            side(
                "Chat",
                Mode::Chat,
                Action::ModeChat,
                "Leer esta sesión como conversación (Ctrl+2)"
            ),
            side("Terminal", Mode::Terminal, Action::ModeTerminal, "Su terminal (Ctrl+1)"),
        ]
        .spacing(2);
        container(both)
            .padding(2)
            .style(move |_| container::Style {
                background: fill(color(p.bg.panel)),
                border: Border {
                    color: color(p.border.default),
                    width: 1.0,
                    radius: controls::RADIUS.into(),
                },
                ..container::Style::default()
            })
            .into()
    }

    /// `chat.density` is `"compacta"` in `config.json`.
    fn chat_compact(&self) -> bool {
        self.local.settings.chat.compact()
    }

    /// Whether the rails fit beside the reading column of a conversation `width` wide, laid out
    /// as [`App::chat_body`] lays it out.
    fn rails_fit(&self, chat: &ChatSession, width: f32) -> bool {
        let thread = chat.thread();
        let turns = !matches!(chat.open, Open::Output(_)) && thread.loaded;
        let minimap = if turns && thread.minimap().len() >= 2 { MINIMAP_WIDTH } else { 0.0 };
        let media = if chat.media_open { MEDIA_PANEL } else { 0.0 };
        let agents = if chat.subagents_open { subagents::PANEL_WIDTH } else { 0.0 };
        side::columns(width - minimap - media - agents).rail.is_some()
    }

    /// The conversation's part of the session header, for a pane `width` wide: its chips
    /// (model, context, use); its buttons wait in the header's "Conversación" menu.
    /// `None` when the session has no conversation.
    pub(super) fn chat_bar<'a>(&'a self, id: &str, width: f32) -> Option<ChatBar<'a>> {
        let p = &self.palette;
        let chat = self.chats.get(id)?;
        let mut chips = row![].spacing(6).align_y(iced::Alignment::Center);
        if let Some(status) = &chat.status {
            for (at, label) in status.chips().into_iter().enumerate() {
                let strong = at == 0;
                chips = chips.push(chip(label, strong, p));
            }
            if status.source == StatusSource::Transcript {
                chips = chips.push(hover_tip(
                    text("sin barra de estado").size(11).color(color(p.text.tertiary)),
                    tip_box(
                        "El contexto sale de la transcripción; el uso y el costo necesitan la barra de estado de Claude Code",
                        p,
                    ),
                    tooltip::Position::Bottom,
                ));
            }
        }
        Some(ChatBar { chips: chips.into(), pane_width: width })
    }

    /// Whether the rails fit beside the reading column of `id`'s conversation in a pane
    /// `width` wide.
    pub(super) fn chat_rails_fit(&self, id: &str, width: f32) -> bool {
        self.chats.get(id).is_some_and(|chat| self.rails_fit(chat, width))
    }

    /// The rows of the header's "Conversación" menu. Ctrl+F searches and End goes to the end,
    /// so neither takes a row.
    pub(super) fn chat_menu_entries(&self, id: &str, wide: bool) -> Vec<super::header_menu::Entry> {
        use super::header_menu::Entry;
        let Some(chat) = self.chats.get(id) else { return Vec::new() };
        let row = |icon: Icon, label: &str, keys: Option<&'static str>, on: bool, msg: ChatMsg| {
            Entry::Row { icon, label: label.to_string(), keys, on, message: Box::new(to_app(msg)) }
        };
        let rails = match wide {
            true => {
                let hidden = self.local.settings.chat.hide_rails;
                let label = match hidden {
                    true => "Mostrar los costados: tus mensajes y lo que cambió",
                    false => "Ocultar los costados: tus mensajes y lo que cambió",
                };
                row(Icon::PanelRight, label, None, !hidden, ChatMsg::ToggleRails)
            }
            false => row(
                Icon::PanelRight,
                "En esta conversación: archivos, tareas y enlaces",
                None,
                false,
                ChatMsg::ToggleRailPanel(id.to_string()),
            ),
        };
        vec![
            Entry::Heading("Moverse"),
            row(
                Icon::ArrowUp,
                "Tu mensaje anterior",
                Some("Alt+↑"),
                false,
                ChatMsg::JumpUser(false),
            ),
            row(
                Icon::ArrowDown,
                "Tu mensaje siguiente",
                Some("Alt+↓"),
                false,
                ChatMsg::JumpUser(true),
            ),
            row(Icon::FoldAll, "Plegar todo", None, false, ChatMsg::FoldAll(true)),
            row(Icon::UnfoldAll, "Desplegar todo", None, false, ChatMsg::FoldAll(false)),
            Entry::Heading("Paneles"),
            row(
                Icon::Image,
                "Medios: imágenes, capturas, documentos y rutas",
                None,
                chat.media_open,
                ChatMsg::ToggleMedia(id.to_string()),
            ),
            rails,
            row(
                Icon::Sparkles,
                "Subagentes: qué hace cada uno ahora",
                Some("Ctrl+. j"),
                chat.subagents_open,
                ChatMsg::ToggleSubagents(id.to_string()),
            ),
        ]
    }

    fn breadcrumb<'a>(&'a self, id: &str, chat: &'a ChatSession) -> Element<'a, Message> {
        let p = &self.palette;
        let what = match &chat.open {
            Open::Agent(agent) => chat
                .agents
                .iter()
                .find(|a| a.info.agent_id == *agent)
                .map(agent_label)
                .unwrap_or_else(|| format!("subagente {agent}")),
            Open::Output(command) => chat
                .commands
                .iter()
                .find(|c| c.id == *command)
                .map(|c| format!("{} · salida", c.summary))
                .unwrap_or_else(|| format!("comando {command}")),
            Open::Session => String::new(),
        };
        let back = button(controls::with_icon(
            Icon::ArrowLeft,
            color(p.text.secondary),
            text("Conversación de la sesión").size(12),
        ))
        .padding([2, 8])
        .on_press(to_app(ChatMsg::Open(id.to_string(), Open::Session)))
        .style(move |_, status| ghost(p, status));
        container(
            row![
                back,
                icons::icon(Icon::ChevronRight, icons::TINY, color(p.text.tertiary)),
                text(what).size(12).font(UI_MEDIUM)
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
        )
        .padding([4, 10])
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: fill(color(p.bg.elevated)),
            ..container::Style::default()
        })
        .into()
    }

    fn turns_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        thread: &'a Thread,
        sub: bool,
        cwd: &Path,
        cols: side::Columns,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let (items, heights) = thread.items();
        let viewport = viewport_of(chat.scroll);
        // One child per place that never moves: the head (empty when there is none), then one
        // row per turn, so each turn keeps its widgets' state while others are drawn or left
        // as space around it. Children are matched by place; a row that moved took its
        // neighbour's state and was measured and laid out again mid-scroll.
        let mut list = column![].spacing(0).width(Length::Fill);
        let head = match (thread.at_start, thread.paging) {
            (true, _) => Some("Principio de la conversación"),
            (false, true) => Some("Cargando mensajes anteriores…"),
            (false, false) => None,
        };
        list = list.push(match head {
            Some(said) => container(text(said).size(11).color(color(p.text.tertiary)))
                .padding(12)
                .center_x(Length::Fill)
                .into(),
            None => Element::from(Space::new()),
        });
        let hit = chat.search.as_ref().and_then(Search::current);
        let transcript = self.chat_transcript(id, chat);
        // "Nuevo desde tu última visita" goes above the first turn after the one he last saw,
        // when he saw any of this conversation before.
        let first_new = chat.visit_mark.filter(|_| !sub).and_then(|mark| {
            let seen_before = thread.turns.first().is_some_and(|v| v.id <= mark);
            let new = thread.turns.iter().find(|v| v.id > mark && v.harness.is_none());
            new.filter(|_| seen_before).map(|v| v.id)
        });
        for item in list::rows(&heights, chat.turns_offset(), viewport, OVERDRAW) {
            match item {
                list::Row::Gap(height) => list = list.push(Space::new().height(height)),
                list::Row::Turn(row) => {
                    let again = id.to_string();
                    let measured: Element<'a, Message> = match items[row] {
                        Item::Turn(at) => {
                            let view = &thread.turns[at];
                            let drawn = self.turn_view(
                                id,
                                chat,
                                thread,
                                view,
                                cwd,
                                hit,
                                transcript.as_deref(),
                                cols.column,
                                false,
                            );
                            let turn = view.id;
                            let drawn: Element<'a, Message> = match first_new == Some(turn) {
                                true => column![
                                    divider("Nuevo desde tu última visita".into(), p),
                                    drawn
                                ]
                                .into(),
                                false => drawn,
                            };
                            let entered = to_app(ChatMsg::Pointed(id.to_string(), turn));
                            let drawn = mouse_area(drawn).on_enter(entered);
                            // Measured whenever its size changes, on screen or not: a row drawn
                            // off screen that kept an old height made the list jump when it
                            // turned into space.
                            sensor(drawn)
                                .key((turn, false))
                                .on_resize(move |size| {
                                    to_app(ChatMsg::Measured(again.clone(), sub, turn, size.height))
                                })
                                .into()
                        }
                        Item::Tools { first, last, answer } => {
                            let Some(turn) = thread.turns.get(first).map(|view| view.id) else {
                                // Its place stays, so the rows after it keep theirs.
                                list = list.push(Space::new());
                                continue;
                            };
                            let drawn = self.tools_view(
                                id,
                                chat,
                                thread,
                                (first, last, answer),
                                cwd,
                                hit,
                                transcript.as_deref(),
                                cols.column,
                            );
                            let drawn: Element<'a, Message> = match first_new == Some(turn) {
                                true => column![
                                    divider("Nuevo desde tu última visita".into(), p),
                                    drawn
                                ]
                                .into(),
                                false => drawn,
                            };
                            sensor(drawn)
                                .key((turn, true))
                                .on_resize(move |size| {
                                    let height = size.height;
                                    to_app(ChatMsg::MeasuredTools(again.clone(), sub, turn, height))
                                })
                                .into()
                        }
                    };
                    list = list.push(measured);
                }
            }
        }
        if chat.open == Open::Session {
            let now = hangar_core::ids::now_ms();
            for sent in chat.sending.iter().filter(|s| s.kept(now)) {
                list = list.push(self.sending_view(id, sent, cols.column));
            }
            list = list.push(self.work_view(id, &chat.work.work));
        }
        let column =
            container(list.padding([8.0, side::GUTTER])).id(column_id(id)).width(cols.column);
        let column = container(column).center_x(Length::Fill);
        let session = id.to_string();
        // The offsets where the window reacts to the scroll: back at the end, the pill that
        // says there is more below, and paging in older turns.
        let shown = chat.scroll;
        let lines = [
            AT_END,
            panels::BACK_AT_END,
            panels::AWAY_FROM_END,
            shown.content - viewport - NEAR_TOP,
        ];
        let list = scrollable(column)
            .id(list_id(id))
            .anchor_bottom()
            .on_scroll(move |v| {
                let bounds = v.bounds();
                let content = v.content_bounds();
                to_app(ChatMsg::Scrolled(
                    session.clone(),
                    Scroll {
                        offset: v.absolute_offset().y,
                        viewport: bounds.height,
                        content: content.height,
                    },
                ))
            })
            .height(Length::Fill)
            .width(Length::Fill);
        crate::chat::smooth::Smooth::new(list)
            .judge(move |message| match message {
                Message::Chat(ChatMsg::Scrolled(_, now)) => {
                    let still = |s: Scroll| (s.offset, s.viewport, s.content);
                    match list::quiet(still(shown), still(*now), REPORT_EVERY, &lines) {
                        true => Verdict::Wait,
                        false => Verdict::Send,
                    }
                }
                _ => Verdict::Pass,
            })
            .into()
    }

    /// A thin column beside the list, one mark per turn or group of turns, his messages in
    /// the accent colour and failures in red; a click goes to that turn.
    pub(super) fn minimap_view<'a>(
        &'a self,
        id: &str,
        marks: &[crate::chat::MiniMark],
    ) -> Element<'a, Message> {
        use crate::chat::MarkKind;
        let p = &self.palette;
        let mut strip = column![].width(MINIMAP_WIDTH).height(Length::Fill);
        let total = marks.iter().map(|m| m.weight).sum::<f32>().max(1.0);
        for mark in marks {
            let tint = match mark.kind {
                MarkKind::Failed => Some(color(p.status.danger)),
                MarkKind::His => Some(color(p.accent.default)),
                MarkKind::Plain => None,
            };
            // iced adds the portions in a u16: scaled to a thousandth each, they never overflow.
            let portion = ((mark.weight / total * 1000.0).round() as u16).max(1);
            let jump = to_app(ChatMsg::JumpTo(id.to_string(), mark.turn));
            strip = strip.push(
                button(Space::new().width(Length::Fill).height(Length::Fill))
                    .padding([1, 2])
                    .width(Length::Fill)
                    .height(Length::FillPortion(portion))
                    .on_press(jump)
                    .style(move |_, status| button::Style {
                        background: match (tint, status) {
                            (Some(tint), _) => fill(tint),
                            (None, button::Status::Hovered) => fill(color(p.bg.selected)),
                            (None, _) => None,
                        },
                        ..button::Style::default()
                    }),
            );
        }
        container(strip)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: fill(color(p.bg.panel)),
                ..container::Style::default()
            })
            .into()
    }

    /// The transcript a thread's images are read from.
    fn chat_transcript(&self, id: &str, chat: &ChatSession) -> Option<PathBuf> {
        match &chat.open {
            Open::Agent(agent) => chat
                .agents
                .iter()
                .find(|a| a.info.agent_id == *agent)
                .map(|a| a.info.transcript.clone()),
            _ => self.local.sessions.get(id).and_then(|e| e.transcript.clone()),
        }
    }

    /// A turn of the conversation. His messages are a bubble on the right; the agent's are
    /// plain text with a quiet row of actions under them, as T3 Code draws them. `nested`
    /// turns sit inside an open work fold and have no action row.
    #[allow(clippy::too_many_arguments)]
    fn turn_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        thread: &'a Thread,
        view: &'a View,
        cwd: &Path,
        hit: Option<TurnId>,
        transcript: Option<&Path>,
        column: f32,
        nested: bool,
    ) -> Element<'a, Message> {
        if let Some(harness) = &view.harness {
            return self.harness_view(id, thread, view, harness);
        }
        let p = &self.palette;
        let his = view.turn.speaker == Speaker::User;
        if thread.collapsed.contains(&view.id) {
            // Folded, the turn is one quiet line that says what it was about.
            let gist = match first_line(&view.turn.text) {
                said if said.is_empty() => {
                    view.steps.as_ref().map(|s| s.label()).unwrap_or_default()
                }
                said => said,
            };
            let line = row![
                controls::chevron(false, p),
                container(
                    text(gist)
                        .size(12)
                        .color(color(p.text.tertiary))
                        .wrapping(text::Wrapping::None),
                )
                .width(Length::Fill)
                .clip(true),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center);
            let open = button(line)
                .padding([4, 10])
                .width(Length::Fill)
                .on_press(to_app(ChatMsg::Collapse(id.to_string(), view.id)))
                .style(move |_, status| ghost(p, status));
            return hover_tip(open, tip_box("Desplegar este mensaje", p), tooltip::Position::Top)
                .into();
        }
        let mut turn = column![].spacing(6);
        if !view.turn.text.trim().is_empty() {
            let folded = !view.folded.is_empty() && !thread.unfolded.contains(&view.id);
            let blocks = if folded { &view.folded } else { &view.blocks };
            let mut said = column![self.said_view(id, chat, view.id, blocks)].spacing(4);
            if !view.folded.is_empty() {
                let label = if folded {
                    format!("Mostrar todo ({} líneas)", view.lines)
                } else {
                    "Mostrar menos".to_string()
                };
                said = said.push(
                    button(text(label).size(12).color(color(p.accent.default)))
                        .padding([2, 0])
                        .on_press(to_app(ChatMsg::Unfold(id.to_string(), view.id)))
                        .style(move |_, status| ghost(p, status)),
                );
            }
            let said = container(said).id(said_id(view.id));
            turn = turn.push(if his {
                let width = bubble_width(&view.turn.text, bubble_max(column));
                let bubble = container(said).padding([8, 12]).width(width).style(move |_| {
                    container::Style {
                        background: fill(color(p.bg.elevated)),
                        border: Border {
                            color: color(p.border.subtle),
                            width: 1.0,
                            radius: 14.0.into(),
                        },
                        ..container::Style::default()
                    }
                });
                container(bubble).width(Length::Fill).align_right(Length::Fill)
            } else {
                container(said)
            });
            // GitHub, Linear, Jira and ClickUp links again as chips with the site's mark.
            if let Some(chips) = known_link_chips(&view.turn.text, p) {
                turn = turn.push(match his {
                    true => container(chips).width(Length::Fill).align_right(Length::Fill),
                    false => container(chips),
                });
            }
        }
        // An artifact the turn published, as a chip that opens it, since the link itself
        // only lives in the Artifact tool's answer.
        let published = turn_artifacts(&view.turn.steps);
        if !published.is_empty() {
            let info = self.link_info(id);
            let mut chips = row![].spacing(6).align_y(iced::Alignment::Center);
            for url in published {
                let title = info.iter().find(|i| i.url == url).and_then(|i| i.title.clone());
                chips = chips.push(artifact_chip(id, &url, title, p));
            }
            turn = turn.push(chips.wrap());
        }
        if let Some(steps) = self.steps_view(id, chat, thread, view) {
            turn = turn.push(steps);
        }
        if let Some(changes) =
            self.changes_view(id, chat, thread, std::slice::from_ref(view), cwd, transcript)
        {
            turn = turn.push(changes);
        }
        if let Some(pictures) = self.pictures_view(id, view, transcript) {
            turn = turn.push(pictures);
        }
        let attachments = media::attachments(&view.blocks, cwd);
        if !attachments.is_empty() {
            let mut chips = row![].spacing(6);
            for path in attachments {
                chips = chips.push(attachment_chip(path, p));
            }
            let chips = chips.wrap();
            turn = turn.push(match his {
                true => {
                    Element::from(container(chips).width(Length::Fill).align_right(Length::Fill))
                }
                false => chips.into(),
            });
        }
        if !nested {
            turn = turn.push(self.turn_actions(id, chat, thread, view));
        }
        let found = hit == Some(view.id);
        container(turn)
            .padding(if self.chat_compact() { [4, 8] } else { [8, 10] })
            .width(Length::Fill)
            .style(move |_| container::Style {
                border: Border {
                    color: if found { color(p.accent.default) } else { Color::TRANSPARENT },
                    width: if found { 1.0 } else { 0.0 },
                    radius: 8.0.into(),
                },
                ..container::Style::default()
            })
            .into()
    }

    /// The quiet row under a turn: copy, reply and its time for an answer, copy and its time
    /// under his bubble. It shows while the pointer is over the turn, and always under the
    /// newest answer; hidden, it keeps its height so the list does not jump.
    fn turn_actions<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        thread: &'a Thread,
        view: &'a View,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let his = view.turn.speaker == Speaker::User;
        let newest = thread
            .turns
            .iter()
            .rev()
            .find(|t| t.harness.is_none() && !t.turn.text.trim().is_empty())
            .is_some_and(|t| t.id == view.id && !his);
        let shown = newest || chat.pointed == Some(view.id);
        let mut actions = row![].spacing(2).align_y(iced::Alignment::Center);
        if shown {
            let action = |label: String, message: ChatMsg, tint: Color| {
                button(text(label).size(11.5).color(tint))
                    .padding([2, 6])
                    .on_press(to_app(message))
                    .style(move |_, status| ghost(p, status))
            };
            let copied = chat.copied == Some(view.id);
            let copy = action(
                if copied { "✓ Copiado".into() } else { "Copiar".into() },
                ChatMsg::Copy(id.to_string(), view.id),
                color(if copied { p.state.working } else { p.text.tertiary }),
            );
            let when = clock::turn_time(&view.turn.at).unwrap_or_default();
            // A reply with no work before it has no fold to say how long it took.
            let alone = thread
                .index_of(view.id)
                .and_then(|at| at.checked_sub(1))
                .and_then(|at| thread.turns.get(at))
                .is_none_or(|before| before.turn.speaker != Speaker::Agent);
            let mut time = row![text(when).size(11).color(color(p.text.tertiary))].spacing(6);
            if let Some(ms) = thread.worked.get(&view.id).filter(|_| alone && !his) {
                let took = format!("· trabajó {}", clock::duration(*ms));
                time = time.push(text(took).size(11).color(color(p.text.tertiary)));
            }
            let main = chat.open == Open::Session;
            actions = match his {
                true => {
                    let mut mine = actions.push(time).push(hover_tip(
                        copy,
                        tip_box("Copiar este mensaje", p),
                        tooltip::Position::Top,
                    ));
                    if main {
                        mine = mine.push(hover_tip(
                            action(
                                "Editar".into(),
                                ChatMsg::EditOld(id.to_string(), view.id),
                                color(p.text.tertiary),
                            ),
                            tip_box("Cambiarlo y mandarlo de nuevo desde ahí, con /rewind", p),
                            tooltip::Position::Top,
                        ));
                    }
                    mine
                }
                false => actions
                    .push(hover_tip(
                        copy,
                        tip_box("Copiar esta respuesta", p),
                        tooltip::Position::Top,
                    ))
                    .push(hover_tip(
                        action(
                            "Responder".into(),
                            ChatMsg::Reply(id.to_string(), view.id),
                            color(p.text.tertiary),
                        ),
                        tip_box("Citar esta respuesta en el cuadro para contestarle", p),
                        tooltip::Position::Top,
                    ))
                    .push(match self.speech_record().enabled {
                        true => {
                            let playing = self
                                .speech
                                .plays(&hangar_core::speech::turn::clip(view.turn.text.trim()));
                            let (label, tip) = match playing {
                                true => ("Detener", "Dejar de leer esta respuesta"),
                                false => ("Escuchar", "Leer esta respuesta en voz alta"),
                            };
                            Element::from(hover_tip(
                                action(
                                    label.into(),
                                    ChatMsg::Listen(id.to_string(), view.id),
                                    color(if playing { p.state.working } else { p.text.tertiary }),
                                ),
                                tip_box(tip, p),
                                tooltip::Position::Top,
                            ))
                        }
                        false => Space::new().into(),
                    })
                    .push(match main {
                        true => Element::from(hover_tip(
                            action(
                                "Bifurcar".into(),
                                ChatMsg::Fork(id.to_string()),
                                color(p.text.tertiary),
                            ),
                            tip_box("Seguir desde acá en una sesión nueva, sin tocar esta", p),
                            tooltip::Position::Top,
                        )),
                        false => Space::new().into(),
                    })
                    .push(Space::new().width(4))
                    .push(time),
            };
        }
        let line = container(actions).center_y(ACTIONS_HEIGHT);
        match his {
            true => container(line).width(Length::Fill).align_right(Length::Fill).into(),
            false => line.width(Length::Fill).into(),
        }
    }

    /// A line Claude Code wrote under his role, as one compact row: a notification, his slash
    /// command or shell command, a divider, or a folded message that opens on a click.
    fn harness_view<'a>(
        &'a self,
        id: &str,
        thread: &'a Thread,
        view: &'a View,
        harness: &'a Harness,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let open = thread.open.contains(&view.id);
        let time = clock::turn_time(&view.turn.at).unwrap_or_default();
        let toggle = || to_app(ChatMsg::ToggleTurn(id.to_string(), view.id));
        let mono = |said: String, tint: Color| -> Element<'a, Message> {
            container(text(said).font(MONO).size(11.5).color(tint))
                .padding([8, 12])
                .width(Length::Fill)
                .style(move |_| panel_box(p))
                .into()
        };
        let folded = |mark: Icon, said: String, inside: Element<'a, Message>| {
            let head = harness_row(mark, color(p.text.tertiary), said, &time, open, toggle(), p);
            if open { column![head, inside].spacing(4).into() } else { head }
        };
        let drawn: Element<'a, Message> = match harness {
            Harness::TaskNotification(note) => {
                let bad = note.status.failed();
                let tint = color(if bad { p.status.danger } else { p.state.working });
                let said = format!("{} {}", note.title(), note.status.label());
                let head = harness_row(
                    if bad { Icon::Failed } else { Icon::Check },
                    tint,
                    said,
                    &time,
                    open,
                    toggle(),
                    p,
                );
                if !open {
                    head
                } else {
                    let mut body = column![head].spacing(6);
                    if !view.blocks.is_empty() {
                        body = body
                            .push(container(self.blocks_view(id, &view.blocks)).padding([0, 26]));
                    } else if !note.summary.is_empty() {
                        body = body.push(
                            container(text(note.summary.clone()).size(12.5)).padding([0, 26]),
                        );
                    }
                    let mut actions = row![].spacing(6);
                    if !note.output_file.is_empty() {
                        let path = PathBuf::from(&note.output_file);
                        actions = actions.push(
                            button(text("Abrir la salida").size(12))
                                .padding([3, 10])
                                .on_press(to_app(ChatMsg::OpenAt(id.to_string(), path, None, None)))
                                .style(move |_, status| secondary(p, status)),
                        );
                    }
                    if !note.tool_use_id.is_empty() {
                        let call = ChatMsg::GoToCall(id.to_string(), note.tool_use_id.clone());
                        actions = actions.push(
                            button(text("Ir a la llamada").size(12))
                                .padding([3, 10])
                                .on_press(to_app(call))
                                .style(move |_, status| secondary(p, status)),
                        );
                    }
                    body.push(container(actions).padding([0, 26])).into()
                }
            }
            Harness::SlashCommand { name, args } => {
                let said = if args.is_empty() { name.clone() } else { format!("{name} {args}") };
                his_command(said, &time, p)
            }
            Harness::Shell { input } => his_command(format!("! {input}"), &time, p),
            Harness::Interrupted => divider("Interrumpiste al agente".into(), p),
            Harness::Compaction { before, after } => {
                let sizes = match (before, after) {
                    (Some(b), Some(a)) => format!(" · {} → {} tokens", tokens(*b), tokens(*a)),
                    (Some(b), None) => format!(" · {} tokens antes", tokens(*b)),
                    _ => String::new(),
                };
                divider(format!("Conversación compactada{sizes}"), p)
            }
            Harness::ShellOutput { stdout, stderr } => {
                let mut inside = column![].spacing(4);
                if !stdout.is_empty() {
                    inside = inside.push(mono(clip(stdout, ANSWER_CHARS), color(p.text.primary)));
                }
                if !stderr.is_empty() {
                    inside = inside.push(mono(clip(stderr, ANSWER_CHARS), color(p.status.danger)));
                }
                folded(Icon::Terminal, "Salida del comando".into(), inside.into())
            }
            Harness::CommandOutput(said) => folded(
                Icon::Terminal,
                "Salida del comando local".into(),
                mono(clip(said, ANSWER_CHARS), color(p.text.primary)),
            ),
            Harness::CompactSummary(_) => folded(
                Icon::FileText,
                "Resumen de la conversación anterior".into(),
                container(self.blocks_view(id, &view.blocks)).padding([0, 26]).into(),
            ),
            Harness::Other { tag, body } => folded(
                Icon::Info,
                format!("Mensaje del sistema · {tag}"),
                mono(clip(body, ANSWER_CHARS), color(p.text.secondary)),
            ),
        };
        container(drawn).padding([2, 10]).width(Length::Fill).into()
    }

    /// A message he sent that the transcript does not show yet: his bubble, dimmed, with
    /// "enviando…" under it.
    fn sending_view<'a>(
        &'a self,
        id: &str,
        sent: &'a Sending,
        column: f32,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let names: Vec<String> = sent.files.clone();
        let widest = std::iter::once(&sent.said).chain(&names).cloned().collect::<Vec<_>>();
        let width = bubble_width(&widest.join("\n"), bubble_max(column));
        let mut lines = column![].spacing(2);
        if !sent.said.is_empty() {
            lines = lines.push(text(sent.said.clone()).size(14).color(color(p.text.secondary)));
        }
        for name in names {
            let tint = color(p.text.tertiary);
            lines = lines.push(controls::with_icon(
                Icon::Paperclip,
                tint,
                text(name).size(12).color(tint),
            ));
        }
        let bubble =
            container(lines).padding([8, 12]).width(width).style(move |_| container::Style {
                background: fill(color(p.bg.elevated)),
                border: Border { color: color(p.border.subtle), width: 1.0, radius: 14.0.into() },
                ..container::Style::default()
            });
        let quiet =
            |said: &'static str| text(said).size(11).font(italic()).color(color(p.text.tertiary));
        let mut under = column![bubble].spacing(4).align_x(iced::Alignment::End);
        under = match sent.phase {
            Phase::Waiting => under.push(quiet("esperando a Claude Code…")),
            Phase::Typed | Phase::Entered | Phase::Sent => under.push(quiet("enviando…")),
            Phase::Failed(_) if sent.retry_ms.is_some() => {
                under.push(quiet("no se pudo enviar todavía: reintentando…"))
            }
            Phase::Failed(why) => {
                let action = |label: &'static str, message: ChatMsg| {
                    button(text(label).size(11.5).color(color(p.text.secondary)))
                        .padding([2, 6])
                        .on_press(to_app(message))
                        .style(move |_, status| ghost(p, status))
                };
                let session = || id.to_string();
                under.push(text(why.note()).size(11).color(color(p.status.danger))).push(
                    row![
                        action("Reintentar", ChatMsg::Resend(session(), sent.at_ms)),
                        action("Copiar", ChatMsg::CopySent(session(), sent.at_ms)),
                        action("Descartar", ChatMsg::Discard(session(), sent.at_ms)),
                    ]
                    .spacing(2),
                )
            }
        };
        container(under).padding([8, 10]).width(Length::Fill).align_right(Length::Fill).into()
    }

    /// The work of one agent turn, folded into one row: "Trabajó 1m 36s", or "Trabajando
    /// 12s…" while it runs, opening into its tool calls and the messages between them.
    #[allow(clippy::too_many_arguments)]
    fn tools_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        thread: &'a Thread,
        (first_at, last_at, answer): (usize, usize, Option<usize>),
        cwd: &Path,
        hit: Option<TurnId>,
        transcript: Option<&Path>,
        column: f32,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let Some(turns) = thread.turns.get(first_at..=last_at) else {
            return Space::new().into();
        };
        let Some(first) = turns.first() else { return Space::new().into() };
        let open = thread.open_tools.contains(&first.id);
        let working = self.session(id).is_some_and(|s| s.state == "working");
        let label = if working && thread.work_open(first_at, last_at, answer) {
            match thread.work_start(first_at) {
                Some(start) => {
                    let ms = (now_seconds() - start).max(0) as u64 * 1000;
                    format!("Trabajando {}…", clock::duration(ms))
                }
                None => "Trabajando…".to_string(),
            }
        } else {
            match thread.work_ms(first_at, last_at, answer) {
                Some(ms) => format!("Trabajó {}", clock::duration(ms)),
                None => "Trabajó".to_string(),
            }
        };
        let summary = row![
            text(label).size(12.5).font(UI_MEDIUM).color(color(p.text.secondary)),
            controls::chevron(open, p),
            container(
                text(tools_label(turns))
                    .size(11)
                    .color(color(p.text.tertiary))
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fill)
            .clip(true),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        let toggle = button(summary)
            .padding([4, 8])
            .width(Length::Fill)
            .on_press(to_app(ChatMsg::ToggleTools(id.to_string(), first.id)))
            .style(move |_, status| ghost(p, status));
        let mut body = column![toggle].spacing(2);
        if !open && let Some(changes) = self.changes_view(id, chat, thread, turns, cwd, transcript)
        {
            body = body.push(container(changes).padding([2, 0]));
        }
        if open {
            let mut inside = column![].spacing(0);
            for view in turns {
                inside = inside.push(
                    self.turn_view(id, chat, thread, view, cwd, hit, transcript, column, true),
                );
            }
            let edge = iced::Padding { left: 12.0, ..iced::Padding::ZERO };
            body = body.push(container(inside).padding(edge));
        }
        container(body).padding([2, 2]).width(Length::Fill).into()
    }

    pub(super) fn blocks_view<'a>(&'a self, id: &str, blocks: &'a [Block]) -> Element<'a, Message> {
        self.blocks_drawn(id, blocks, None)
    }

    /// A turn's message whose every line can be selected, links opening on a plain click.
    fn said_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        turn: TurnId,
        blocks: &'a [Block],
    ) -> Element<'a, Message> {
        self.blocks_drawn(id, blocks, Some((chat, turn)))
    }

    fn blocks_drawn<'a>(
        &'a self,
        id: &str,
        blocks: &'a [Block],
        selectable: Option<(&'a ChatSession, TurnId)>,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        // T3 Code's prose: 10 px between blocks (docs/typography.md, "For the conversation view").
        let mut out = column![].spacing(BLOCK_GAP).width(Length::Fill);
        let next = std::cell::Cell::new(0u32);
        for (index, block) in blocks.iter().enumerate() {
            let line =
                |markup: &str, size: f32, base: Font, lh: LineHeight| -> Element<'a, Message> {
                    let Some((chat, turn)) = selectable else {
                        return self.rich(id, markup, size, base, lh);
                    };
                    let key = (turn, next.get());
                    next.set(next.get() + 1);
                    self.selectable(id, chat, key, markup, size, base, lh)
                };
            let prose = |markup: &str| line(markup, ty::READ, ty::UI, ty::READ_LINE);
            // A `hangar` fence draws as its component; one that cannot be read stays code.
            if let Block::Code { language, body } = block
                && let Some(visual) = self.visual(id, language, body)
            {
                out = out.push(visual);
                continue;
            }
            // A long paste of his folds to a card instead of thousands of lines.
            if let Block::Code { language, body } = block
                && language == hangar_chat::harness::PASTED
                && let Some(label) = hangar_chat::pasted::card(body)
            {
                out = out.push(paste_card(id, label, body, p));
                continue;
            }
            let drawn: Element<'a, Message> = match block {
                Block::Heading { level, markup } => {
                    let size = match level {
                        1 => ty::TITLE,
                        2 => 18.0,
                        3 => ty::HEADING,
                        _ => ty::READ,
                    };
                    let heading = line(markup, size, ty::UI_STRONG, ty::HEADING_LINE);
                    // 20 px above a heading that follows a block, 8 below it.
                    let above = if index == 0 { 0.0 } else { HEADING_ABOVE - BLOCK_GAP };
                    container(heading)
                        .padding(iced::Padding { top: above, ..Default::default() })
                        .into()
                }
                Block::Paragraph(lines) => column(lines.iter().map(|l| prose(l))).into(),
                Block::Bullets(items) | Block::Numbers(items) => {
                    let numbered = matches!(block, Block::Numbers(_));
                    let mut count = 0;
                    column(items.iter().map(|item| {
                        let mark = match (item.depth, numbered) {
                            (0, true) => {
                                count += 1;
                                format!("{count}.")
                            }
                            (0, false) => "•".to_string(),
                            _ => "◦".to_string(),
                        };
                        let nested = f32::from(item.depth) * LIST_INDENT;
                        row![
                            container(text(mark).size(ty::READ).color(color(p.text.tertiary)))
                                .width(LIST_INDENT),
                            prose(&item.markup)
                        ]
                        .padding(iced::Padding { left: nested, ..Default::default() })
                        .into()
                    }))
                    .spacing(4)
                    .into()
                }
                Block::Quote(lines) => {
                    // A 2 px bar in the text's colour at 35%, as T3 Code's blockquote.
                    let bar =
                        container(Space::new().width(2).height(Length::Fill)).style(move |_| {
                            container::Style {
                                background: fill(Color { a: 0.35, ..color(p.text.primary) }),
                                ..container::Style::default()
                            }
                        });
                    // The text sizes the stack; the bar then fills its height.
                    let said = container(column(lines.iter().map(|l| prose(l))))
                        .padding(iced::Padding { left: 15.0, ..Default::default() })
                        .width(Length::Fill);
                    stack![said, bar.height(Length::Fill)].into()
                }
                Block::Code { language, body } => {
                    let drawn: Element<'a, Message> = match selectable {
                        None => text(body.clone())
                            .font(MONO)
                            .size(ty::BODY)
                            .line_height(CODE_LINE)
                            .into(),
                        Some((chat, turn)) => {
                            let runs = code::colored(language, body);
                            let total = runs.len();
                            let long = total > CODE_FOLD_FROM;
                            let open = chat.thread().open_code.contains(&(turn, index));
                            let wrap = !chat.thread().nowrap_code.contains(&(turn, index));
                            let shown = if long && !open { CODE_FOLDED } else { total };
                            let theme = code::theme(&self.tokens.default_theme);
                            let lines = column(runs.iter().take(shown).map(|line| {
                                let key = (turn, next.get());
                                next.set(next.get() + 1);
                                self.code_line(id, chat, key, line, &theme, wrap)
                            }));
                            // Hidden lines keep their keys, so a selection below stays put.
                            next.set(next.get() + (total - shown) as u32);
                            let lines: Element<'a, Message> = if wrap {
                                lines.into()
                            } else {
                                scrollable(lines)
                                    .direction(scrollable::Direction::Horizontal(
                                        scrollable::Scrollbar::new().width(4).scroller_width(4),
                                    ))
                                    .width(Length::Fill)
                                    .into()
                            };
                            let header = self.code_header(id, chat, turn, index, language, wrap);
                            let mut code = column![header, lines].spacing(4);
                            if long {
                                let label = if open {
                                    "Mostrar menos código".to_string()
                                } else {
                                    format!("Mostrar todo el código ({total} líneas)")
                                };
                                let toggle = ChatMsg::ToggleCode(id.to_string(), turn, index);
                                code = code.push(
                                    button(text(label).size(12).color(color(p.accent.default)))
                                        .padding([2, 0])
                                        .on_press(to_app(toggle))
                                        .style(move |_, status| ghost(p, status)),
                                );
                            }
                            code.into()
                        }
                    };
                    container(drawn)
                        .padding([10, 14])
                        .width(Length::Fill)
                        .style(move |_| container::Style {
                            background: fill(color(p.bg.panel)),
                            border: Border {
                                color: color(p.border.subtle),
                                width: 1.0,
                                radius: 8.0.into(),
                            },
                            ..container::Style::default()
                        })
                        .into()
                }
                Block::Table { head, rows } => {
                    let cells = |cells: &'a [String], strong: bool| -> Element<'a, Message> {
                        row(cells.iter().map(|cell| {
                            let font = if strong { ty::UI_STRONG } else { ty::UI };
                            container(line(cell, ty::BODY, font, ty::UI_LINE))
                                .padding([4, 8])
                                .width(Length::Fill)
                                .into()
                        }))
                        .into()
                    };
                    let mut table =
                        column![cells(head, true), rule::horizontal(1).style(|_| subtle_rule(p))];
                    for r in rows {
                        table = table.push(cells(r, false));
                    }
                    let mut drawn = column![].spacing(2);
                    if let Some((chat, turn)) = selectable {
                        let copied = chat.copied_code == Some((turn, index));
                        let said = if copied { "✓ Copiado" } else { "Copiar tabla" };
                        let tint = if copied { p.text.primary } else { p.text.tertiary };
                        drawn = drawn.push(row![
                            Space::new().width(Length::Fill),
                            button(text(said).size(11).color(color(tint)))
                                .padding([1, 6])
                                .on_press(to_app(ChatMsg::CopyCode(id.to_string(), turn, index)))
                                .style(move |_, status| ghost(p, status)),
                        ]);
                    }
                    drawn
                        .push(container(table).width(Length::Fill).style(move |_| panel_box(p)))
                        .into()
                }
                Block::Footer(lines) => {
                    let footer =
                        lines.iter().map(|l| line(l, ty::BODY, ty::UI_MEDIUM, ty::UI_LINE));
                    container(column(footer).spacing(2))
                        .padding([6, 10])
                        .width(Length::Fill)
                        .style(move |_| container::Style {
                            background: fill(color(p.bg.panel)),
                            border: Border {
                                color: color(p.accent.default),
                                width: 1.0,
                                radius: 6.0.into(),
                            },
                            ..container::Style::default()
                        })
                        .into()
                }
                Block::Rule => rule::horizontal(1).style(|_| subtle_rule(p)).into(),
            };
            out = out.push(drawn);
        }
        out.into()
    }

    fn visual<'a>(&'a self, id: &str, language: &str, body: &str) -> Option<Element<'a, Message>> {
        let cwd = self.session(id).map(|s| s.folder.clone()).unwrap_or_default();
        let wrap = |msg| to_app(ChatMsg::Visual(msg));
        components::view(language, body, Path::new(&cwd), &self.palette, wrap)
    }

    /// One line of inline markup that can be selected, with its part of the selection lit and
    /// its links' popover when the pointer rested on one.
    #[allow(clippy::too_many_arguments)]
    fn selectable<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        key: LineKey,
        markup: &str,
        size: f32,
        base: Font,
        lh: LineHeight,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let spans: Vec<text::Span<'a, String, Font>> = markup::cached(markup)
            .iter()
            .map(|piece| styled(piece.clone(), base, size, p))
            .collect();
        self.line_of(id, chat, key, spans, size, base, true, lh)
    }

    /// The header of a code block, as T3 Code's: its language, "Ajustar" and "Copiar".
    fn code_header<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        turn: TurnId,
        block: usize,
        language: &str,
        wrap: bool,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let copied = chat.copied_code == Some((turn, block));
        let action = |label: &'static str, lit: bool, message: ChatMsg| -> Element<'a, Message> {
            let tint = if lit { p.text.primary } else { p.text.tertiary };
            button(text(label).size(11).color(color(tint)))
                .padding([1, 6])
                .on_press(to_app(message))
                .style(move |_, status| ghost(p, status))
                .into()
        };
        let copy = if copied { "✓ Copiado" } else { "Copiar" };
        let mut header = row![
            text(code::label(language)).font(MONO).size(11).color(color(p.text.tertiary)),
            Space::new().width(Length::Fill),
        ]
        .spacing(4)
        .align_y(iced::alignment::Vertical::Center);
        if code::is_mermaid(language) {
            let diagram = ChatMsg::Diagram(id.to_string(), turn, block);
            header = header.push(action("Ver como diagrama", false, diagram));
        }
        header
            .push(action("Ajustar", wrap, ChatMsg::WrapCode(id.to_string(), turn, block)))
            .push(action(copy, copied, ChatMsg::CopyCode(id.to_string(), turn, block)))
            .into()
    }

    /// A line of a code block, as written, in its syntax colours.
    #[allow(clippy::too_many_arguments)]
    fn code_line<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        key: LineKey,
        runs: &[code::Run],
        theme: &hangar_editor::Theme,
        wrap: bool,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let spans: Vec<text::Span<'a, String, Font>> = runs
            .iter()
            .map(|run| {
                // An empty line still takes its height.
                let said = if run.text.is_empty() { " ".to_string() } else { run.text.clone() };
                let tint = match run.style {
                    hangar_editor::theme::Style::Plain => color(p.text.primary),
                    style => theme.color(style),
                };
                span(said).font(MONO).color(tint)
            })
            .collect();
        self.line_of(id, chat, key, spans, ty::BODY, MONO, wrap, CODE_LINE)
    }

    #[allow(clippy::too_many_arguments)]
    fn line_of<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        key: LineKey,
        spans: Vec<text::Span<'a, String, Font>>,
        size: f32,
        base: Font,
        wrap: bool,
        lh: LineHeight,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let selected = chat.selection.and_then(|s| s.within(key, usize::MAX));
        let (gesture, link) = (id.to_string(), id.to_string());
        let line = Selectable::new(
            spans,
            key,
            selected,
            Color { a: 0.45, ..color(p.accent.default) },
            move |g| to_app(ChatMsg::Gesture(gesture.clone(), g)),
            move |l| to_app(ChatMsg::Link(link.clone(), l)),
        )
        .size(size)
        .font(base)
        .color(color(p.text.primary))
        .wrap(wrap)
        .line_height(lh)
        .dragging(chat.selecting);
        // Always inside a tooltip, so the line keeps its state when its popover appears.
        let popover: Element<'a, Message> = match chat.hover.as_ref() {
            Some(hover) if hover.key == key && hover.ready => hover_view(hover, p),
            _ => Space::new().into(),
        };
        tooltip(line, popover, tooltip::Position::Bottom).gap(4.0).into()
    }

    /// One line of inline markup as rich text whose links open.
    fn rich<'a>(
        &'a self,
        id: &str,
        markup: &str,
        size: f32,
        base: Font,
        lh: LineHeight,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let spans: Vec<text::Span<'a, String, Font>> = markup::cached(markup)
            .iter()
            .map(|piece| styled(piece.clone(), base, size, p))
            .collect();
        let id = id.to_string();
        rich_text(spans)
            .size(size)
            .line_height(lh)
            .on_link_click(move |link: String| to_app(ChatMsg::Link(id.clone(), link)))
            .into()
    }

    fn steps_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        thread: &'a Thread,
        view: &'a View,
    ) -> Option<Element<'a, Message>> {
        let p = &self.palette;
        let steps = view.steps.as_ref()?;
        let open = thread.open.contains(&view.id);
        let mut summary = row![
            controls::chevron(open, p),
            text(steps.label()).size(12).color(color(p.text.secondary)),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        if let Some(last) = &steps.last {
            summary = summary.push(
                container(
                    text(format!("· {last}"))
                        .font(MONO)
                        .size(11)
                        .color(color(p.text.tertiary))
                        .wrapping(text::Wrapping::None),
                )
                .width(Length::Fill)
                .clip(true),
            );
        } else {
            summary = summary.push(Space::new().width(Length::Fill));
        }
        if steps.waiting > 0 {
            summary = summary.push(
                text("sin respuesta todavía").size(11).font(italic()).color(color(p.state.working)),
            );
        }
        if steps.failed > 0 {
            summary = summary.push(
                text(format!("{} falló", steps.failed)).size(11).color(color(p.status.danger)),
            );
        }
        let toggle = button(summary)
            .padding([4, 10])
            .width(Length::Fill)
            .on_press(to_app(ChatMsg::ToggleTurn(id.to_string(), view.id)))
            .style(move |_, status| button::Style {
                background: fill(color(match status {
                    button::Status::Hovered => p.bg.hover,
                    _ => p.bg.panel,
                })),
                text_color: color(p.text.secondary),
                border: Border { color: color(p.border.subtle), width: 1.0, radius: 6.0.into() },
                ..button::Style::default()
            });
        if !open {
            return Some(toggle.into());
        }
        let mut list = column![toggle].spacing(4);
        for (at, step) in view.turn.steps.iter().enumerate() {
            let read =
                view.previews.iter().find(|(s, p)| *s == at && matches!(p, Preview::File { .. }));
            let read = read.map(|(_, preview)| preview);
            list = list.push(self.step_view(id, chat, thread, view.id, at, step, read));
        }
        Some(list.into())
    }

    #[allow(clippy::too_many_arguments)]
    fn step_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        thread: &'a Thread,
        turn: TurnId,
        at: usize,
        step: &'a Step,
        read: Option<&'a Preview>,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let open = thread.open_steps.contains(&(turn, at));
        let (line, failed, waiting) = match step {
            Step::Thinking(thought) => (format!("pensó · {}", first_line(thought)), false, false),
            Step::Tool(tool) => {
                (tool.summary.clone(), tool.failed, tool.result.is_empty() && !tool.failed)
            }
        };
        let mut head = row![
            controls::chevron(open, p),
            container(
                text(line)
                    .font(MONO)
                    .size(11.5)
                    .wrapping(text::Wrapping::None)
                    .color(color(if failed { p.status.danger } else { p.text.secondary }))
            )
            .width(Length::Fill)
            .clip(true),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        if waiting {
            head = head.push(
                text("sin respuesta todavía").size(11).font(italic()).color(color(p.text.tertiary)),
            );
        }
        let toggle = button(head)
            .padding([2, 10])
            .width(Length::Fill)
            .on_press(to_app(ChatMsg::ToggleStep(id.to_string(), turn, at)))
            .style(move |_, status| ghost(p, status));
        // A tool that names a file links to it beside its row.
        let file = match step {
            Step::Tool(tool) => tool_path(&tool.input),
            Step::Thinking(_) => None,
        };
        let toggle: Element<'a, Message> = match file {
            None => toggle.into(),
            Some(file) => {
                let cwd = self.session(id).map(|s| s.folder.clone()).unwrap_or_default();
                let tip = format!("Abrir {file} en el editor");
                let open =
                    button(icons::icon(Icon::External, icons::TINY, color(p.accent.default)))
                        .padding([1, 6])
                        .on_press(to_app(ChatMsg::OpenAt(
                            id.to_string(),
                            media::resolve(&file, &cwd),
                            None,
                            None,
                        )))
                        .style(move |_, status| ghost(p, status));
                row![toggle, hover_tip(open, tip_box_owned(tip, p), tooltip::Position::Left)]
                    .align_y(iced::Alignment::Center)
                    .into()
            }
        };
        // The task list and a proposed plan read as cards in the turn, open or not.
        if let Step::Tool(tool) = step {
            if tool.name == "TodoWrite"
                && let Some(todos) = crate::chat::todos::parse(&tool.input)
                && !open
            {
                return column![toggle, self.todo_card(&todos)].spacing(2).into();
            }
            if tool.name == "ExitPlanMode"
                && let Some(plan) = prompt::plan_text(&tool.input)
                && !open
            {
                return column![toggle, self.plan_card(plan)].spacing(4).into();
            }
        }
        if !open {
            return toggle;
        }
        let mut body = column![toggle].spacing(4);
        match step {
            Step::Thinking(thought) => {
                body = body.push(
                    container(text(thought.clone()).size(12.5).color(color(p.text.secondary)))
                        .padding([4, 26]),
                );
            }
            Step::Tool(tool) => {
                let started = chat
                    .agents
                    .iter()
                    .find(|a| a.info.tool_use_id.as_deref() == Some(tool.id.as_str()));
                if let Some(agent) = started {
                    let open = button(
                        text(format!("Abrir su conversación · {}", agent_label(agent))).size(12),
                    )
                    .padding([3, 10])
                    .on_press(to_app(ChatMsg::Open(
                        id.to_string(),
                        Open::Agent(agent.info.agent_id.clone()),
                    )))
                    .style(move |_, status| secondary(p, status));
                    body = body.push(container(open).padding([0, 26]));
                }
                if let Some(Preview::File { path, lines, .. }) = read {
                    body = body.push(
                        container(self.read_view(id, chat, thread, turn, at, path, *lines))
                            .padding([0, 26]),
                    );
                }
                let answer = clip(&tool.result, ANSWER_CHARS);
                body = body.push(
                    container(
                        column![
                            text(tool.input.clone())
                                .font(MONO)
                                .size(11.5)
                                .color(color(p.text.secondary)),
                            rule::horizontal(1).style(|_| subtle_rule(p)),
                            text(if answer.is_empty() {
                                "sin respuesta todavía".to_string()
                            } else {
                                answer
                            })
                            .font(MONO)
                            .size(11.5)
                            .color(color(if tool.failed {
                                p.status.danger
                            } else {
                                p.text.primary
                            })),
                        ]
                        .spacing(6),
                    )
                    .padding([8, 12])
                    .width(Length::Fill)
                    .style(move |_| panel_box(p)),
                );
            }
        }
        body.into()
    }

    /// The opening of what a read returned, with line numbers and the editor at its start.
    #[allow(clippy::too_many_arguments)]
    fn read_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        thread: &'a Thread,
        turn: TurnId,
        at: usize,
        path: &'a str,
        lines: u32,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let open = thread.open_previews.contains(&(turn, at));
        let label = format!("{} líneas leídas", lines);
        let toggle =
            button(
                row![
                    controls::chevron(open, p),
                    text(label).size(11.5).color(color(p.text.secondary)),
                ]
                .spacing(6),
            )
            .padding([2, 6])
            .on_press(to_app(ChatMsg::TogglePreview(id.to_string(), turn, at)))
            .style(move |_, status| ghost(p, status));
        if !open {
            return toggle.into();
        }
        let line = thread.index_of(turn).and_then(|i| {
            thread.turns[i].previews.iter().find(|(s, _)| *s == at).map(|(_, v)| v.line())
        });
        let key = self.chat_transcript(id, chat).zip(line);
        let loaded = key.and_then(|key| chat.previews.get(&key));
        let (start, said) = match loaded {
            Some(Loaded::File(start, said)) => (*start, said),
            Some(Loaded::Failed) => return note("no pude leer lo que leyó".into(), p),
            _ => return column![toggle, note("Leyendo…".into(), p)].into(),
        };
        let mut shown = column![].spacing(0);
        for (n, line) in said.iter().enumerate() {
            shown = shown.push(
                row![
                    container(
                        text((start + n as u32).to_string())
                            .font(MONO)
                            .size(11)
                            .color(color(p.text.tertiary))
                    )
                    .width(40)
                    .align_right(40),
                    text(line.clone()).font(MONO).size(11.5).wrapping(text::Wrapping::None),
                ]
                .spacing(8),
            );
        }
        let cwd = self.session(id).map(|s| s.folder.clone()).unwrap_or_default();
        let file = media::resolve(path, &cwd);
        let editor = button(text("Abrir en el editor").size(11))
            .padding([1, 8])
            .on_press(to_app(ChatMsg::OpenAt(id.to_string(), file, Some(start), None)))
            .style(move |_, status| secondary(p, status));
        column![
            toggle,
            container(column![shown, editor].spacing(6))
                .padding([6, 8])
                .width(Length::Fill)
                .clip(true)
                .style(move |_| panel_box(p)),
        ]
        .spacing(4)
        .into()
    }

    /// The files the turns edited, one folded row each with `+N −M`, opening into the
    /// diff; two or more end with the turn's total.
    #[allow(clippy::too_many_arguments)]
    fn changes_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        thread: &'a Thread,
        views: &'a [View],
        cwd: &Path,
        transcript: Option<&Path>,
    ) -> Option<Element<'a, Message>> {
        let p = &self.palette;
        let diffs: Vec<(TurnId, usize, &Preview)> = views
            .iter()
            .flat_map(|v| v.previews.iter().map(move |(step, preview)| (v.id, *step, preview)))
            .filter(|(_, _, preview)| matches!(preview, Preview::Diff { .. }))
            .collect();
        if diffs.is_empty() {
            return None;
        }
        let mut list = column![].spacing(2);
        let (mut all_added, mut all_removed) = (0, 0);
        for (turn, step, preview) in &diffs {
            let Preview::Diff { path, added, removed, .. } = preview else { continue };
            all_added += added;
            all_removed += removed;
            let open = thread.open_previews.contains(&(*turn, *step));
            let shown = shown_path(path, cwd);
            let head = row![
                controls::chevron(open, p),
                text(shown).font(MONO).size(11.5).color(color(p.text.secondary)),
                text(format!("+{added}")).font(MONO).size(11.5).color(color(p.state.done)),
                text(format!("−{removed}")).font(MONO).size(11.5).color(color(p.status.danger)),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center);
            let toggle = button(head)
                .padding([2, 10])
                .width(Length::Fill)
                .on_press(to_app(ChatMsg::TogglePreview(id.to_string(), *turn, *step)))
                .style(move |_, status| ghost(p, status));
            list = list.push(toggle);
            if open {
                let key = transcript.map(|t| (t.to_path_buf(), preview.line()));
                let loaded = key.and_then(|key| chat.previews.get(&key));
                let file = media::resolve(path, cwd);
                list = list.push(diff_view(id, loaded, file, p));
            }
        }
        if diffs.len() > 1 {
            list = list.push(
                text(format!("{} archivos · +{all_added} −{all_removed}", diffs.len()))
                    .size(11)
                    .color(color(p.text.tertiary)),
            );
        }
        Some(list.into())
    }

    /// The images a turn holds and the pictures it names, as thumbnails that open large.
    fn pictures_view<'a>(
        &'a self,
        id: &str,
        view: &'a View,
        transcript: Option<&Path>,
    ) -> Option<Element<'a, Message>> {
        let p = &self.palette;
        if view.images.is_empty() && view.pictures.is_empty() {
            return None;
        }
        use super::media::Pic;
        let mut shown = row![].spacing(8);
        let mut nth: HashMap<u64, usize> = HashMap::new();
        // Every picture of the turn, in order: a click opens the viewer on it, and the arrows
        // walk through the rest.
        let mut pics: Vec<Pic> = Vec::new();
        for img in &view.images {
            let index = nth.entry(img.line).or_default();
            if let Some(t) = transcript {
                pics.push(Pic::Embedded((t.to_path_buf(), img.line, *index, img.encoded_len)));
            }
            *index += 1;
        }
        pics.extend(view.pictures.iter().cloned().map(Pic::File));
        for (at, pic) in pics.iter().enumerate().take(TURN_PICTURES) {
            let open = to_app(ChatMsg::Gallery(id.to_string(), pics.clone(), at));
            let key = match pic {
                Pic::File(path) => {
                    shown = shown.push(thumbnail(image::Handle::from_path(path), open));
                    continue;
                }
                Pic::Embedded(key) => key.clone(),
            };
            let thumb: Element<'a, Message> = match self.chat_pictures.get(&key) {
                Some(Picture::Ready(handle)) => thumbnail(handle.clone(), open),
                Some(Picture::Failed) => placeholder("no se pudo leer la imagen", p),
                Some(Picture::Loading) | None => {
                    let load = key.clone();
                    sensor(placeholder("imagen…", p))
                        .key(key.clone())
                        .anticipate(400.0)
                        .on_show(move |_| to_app(ChatMsg::LoadImage(load.clone())))
                        .into()
                }
            };
            shown = shown.push(thumb);
        }
        if pics.len() > TURN_PICTURES {
            let rest = pics.len() - TURN_PICTURES;
            let open = to_app(ChatMsg::Gallery(id.to_string(), pics.clone(), TURN_PICTURES));
            let more = button(text(format!("+{rest} más")).size(12))
                .padding([4, 10])
                .on_press(open)
                .style(move |_, status| secondary(p, status));
            shown = shown.push(more);
        }
        Some(shown.wrap().into())
    }

    fn footer_view<'a>(
        &'a self,
        thread: &'a Thread,
        tight: bool,
        p: &'a Palette,
    ) -> Option<Element<'a, Message>> {
        let wrapping = if tight { text::Wrapping::None } else { text::Wrapping::Word };
        let need = match &thread.need {
            Some(Need::Something(what)) => Some((format!("Te necesito para: {what}"), true)),
            Some(Need::Nothing) => Some(("Te necesito para: nada, sigo solo".to_string(), false)),
            None => None,
        };
        let estado = thread.estado();
        if need.is_none() && estado.is_none() {
            return None;
        }
        let mut said: Vec<Element<'a, Message>> = Vec::new();
        if let Some(estado) = estado {
            let tint = color(p.text.secondary);
            said.push(controls::with_icon(
                Icon::MapPin,
                tint,
                text(format!("Estado: {estado}")).size(12).color(tint).wrapping(wrapping),
            ));
        }
        let mut asks = false;
        if let Some((need, something)) = need {
            asks = something;
            let tint = color(if something { p.state.needs } else { p.text.secondary });
            said.push(controls::with_icon(
                if something { Icon::Alert } else { Icon::ChevronRight },
                tint,
                text(need).size(12.5).font(UI_MEDIUM).color(tint).wrapping(wrapping),
            ));
        }
        // Both lines on one row, wrapping only when they do not fit, to keep the turns' room;
        // beside the tasks' strip they stay on one line, cut at its edge.
        let lines: Element<'a, Message> = match tight {
            true => container(row(said).spacing(16)).width(Length::Fill).clip(true).into(),
            false => row(said).spacing(16).wrap().into(),
        };
        let tint = if asks { p.bg.attention } else { p.bg.panel };
        Some(
            container(lines)
                .padding(if self.chat_compact() {
                    [2.0, side::GUTTER]
                } else {
                    [4.0, side::GUTTER]
                })
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: fill(color(tint)),
                    ..container::Style::default()
                })
                .into(),
        )
    }

    /// The background tasks still running, plus failed ones he has not opened, each opening
    /// its own view; the finished ones wait behind one counter, as their notification row in
    /// the conversation is the record.
    fn strip_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
    ) -> (Option<Element<'a, Message>>, Option<Element<'a, Message>>) {
        let p = &self.palette;
        let tasks = strip_tasks(chat);
        if tasks.is_empty() {
            return (None, None);
        }
        let now = now_seconds();
        let mut strip = row![].spacing(6).align_y(iced::Alignment::Center);
        let running = tasks.iter().filter(|t| t.running).count();
        // Two or more running fold into one chip that lists them, to keep the row thin.
        if running > 1 {
            strip = strip.push(task_chip(
                Some(Icon::Play),
                format!("{running} en segundo plano"),
                Some(chat.finished_open),
                true,
                chat.finished_open,
                to_app(ChatMsg::ToggleFinished(id.to_string())),
                p,
            ));
        }
        let (mut finished, mut failed) = (0, 0);
        let (mut chips, mut folded) = (0, 0);
        for task in &tasks {
            if !task.running {
                finished += 1;
                failed += usize::from(task.status.failed());
            }
            let unseen = task.status.failed() && !chat.seen_failed.contains(&task.id);
            if (!task.running && !unseen) || (task.running && running > 1) {
                continue;
            }
            // Past a couple of chips the rest wait behind "+N", which opens their list.
            if chips == STRIP_CHIPS {
                folded += 1;
                continue;
            }
            chips += 1;
            let active = chat.open == task.open;
            let since = elapsed(&task.started, now);
            let name = shortened(&task.label, CHIP_CHARS);
            let (lead, label) = match (task.running, task.kind) {
                // An agent keeps its status dot; a command runs behind the play icon.
                (true, TaskKind::Agent) => (None, format!("● {name}{since}")),
                (true, TaskKind::Command) => (Some(Icon::Play), format!("{name}{since}")),
                (false, _) => (None, format!("{name} · {}", task.status.label())),
            };
            let open = to_app(ChatMsg::Open(id.to_string(), task.open.clone()));
            strip = strip.push(if task.running {
                task_chip(lead, label, None, true, active, open, p)
            } else {
                failed_chip(label, active, open, p)
            });
        }
        if finished > 0 {
            let mut said = match finished {
                1 => "1 terminada".to_string(),
                n => format!("{n} terminadas"),
            };
            match failed {
                0 => {}
                1 => said.push_str(" · 1 falló"),
                n => said.push_str(&format!(" · {n} fallaron")),
            }
            strip = strip.push(task_chip(
                None,
                said,
                Some(chat.finished_open),
                false,
                chat.finished_open,
                to_app(ChatMsg::ToggleFinished(id.to_string())),
                p,
            ));
        }
        if folded > 0 {
            strip = strip.push(task_chip(
                None,
                format!("+{folded}"),
                None,
                false,
                chat.finished_open,
                to_app(ChatMsg::ToggleFinished(id.to_string())),
                p,
            ));
        }
        // One thin row whatever runs: the footer keeps the rest of it.
        let bar = container(strip).padding([2, 10]).max_width(STRIP_WIDTH).clip(true);
        let all = running > 1 || folded > 0;
        let listed = finished + if all { running } else { 0 };
        if !chat.finished_open || listed == 0 {
            return (Some(bar.into()), None);
        }
        let mut list = column![].spacing(2);
        for task in tasks.into_iter().filter(|t| !t.running || all) {
            let bad = task.status.failed();
            let tint = if bad { p.status.danger } else { p.text.secondary };
            let mark = match (task.running, bad) {
                (true, _) => Icon::Play,
                (false, true) => Icon::Failed,
                (false, false) => Icon::Check,
            };
            let line = row![
                icons::icon(mark, icons::TINY, color(tint)),
                text(task.label).size(12).font(UI_MEDIUM).wrapping(text::Wrapping::None),
                text(task.status.label().to_string()).size(11).color(color(tint)),
                container(
                    text(task.summary)
                        .size(11)
                        .color(color(p.text.tertiary))
                        .wrapping(text::Wrapping::None)
                )
                .width(Length::Fill)
                .clip(true),
                button(text("Abrir la salida").size(11))
                    .padding([1, 8])
                    .on_press(to_app(ChatMsg::Open(id.to_string(), task.open)))
                    .style(move |_, status| secondary(p, status)),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center);
            list = list.push(container(line).padding([3, 4]));
        }
        (Some(bar.into()), Some(list.into()))
    }

    /// The box with its buttons, `width` wide: one row while it fits, the box on its own
    /// line over the buttons in a narrow pane.
    fn composer<'a>(&'a self, id: &str, chat: &'a ChatSession, width: f32) -> Element<'a, Message> {
        let p = &self.palette;
        let session = id.to_string();
        let on_edit = session.clone();
        let keys = session.clone();
        let rows = chat.slash_rows();
        let menu = !rows.is_empty();
        let asked = self.chat_prompt(id);
        let context = self.box_keys(chat, asked.as_ref());

        let editor = text_editor(&chat.draft)
            .id(box_id(id))
            .placeholder(PLACEHOLDER)
            .on_action(move |action| to_app(ChatMsg::Edit(on_edit.clone(), action)))
            .key_binding(move |press: KeyPress| box_binding(&keys, press, &context))
            .min_height(if chat.box_tall { BOX_TALL.0 } else { BOX_USUAL.0 })
            .max_height(if chat.box_tall { BOX_TALL.1 } else { BOX_USUAL.1 })
            .padding([6, 10])
            .size(14)
            .style(move |_, status| text_editor::Style {
                border: Border { width: 0.0, ..controls::editor(p, status).border },
                background: iced::Background::Color(Color::TRANSPARENT),
                ..controls::editor(p, status)
            });
        // T3's send: the accent button, its label and arrow centered on one line.
        let on = color(p.accent.on);
        let send = controls::labelled(
            row![
                text("Enviar").size(13).font(UI_MEDIUM).color(on),
                icons::icon(Icon::ArrowUp, icons::SMALL, on),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
            controls::Kind::Primary,
            controls::DEFAULT,
            Some(to_app(ChatMsg::Send(session.clone()))),
            p,
        );
        let send = container(send).id(iced::widget::Id::new("chat-send"));
        let tool = |label: Element<'a, Message>, message: Option<Message>| {
            controls::labelled(label, controls::Kind::Ghost, controls::DEFAULT, message, p)
                .padding([0.0, 8.0])
        };
        let mut tools = row![].spacing(2).align_y(iced::Alignment::Center);
        let commands = tool(
            text("/").font(MONO).size(13).into(),
            Some(to_app(ChatMsg::SlashOpen(session.clone()))),
        );
        tools = tools.push(hover_tip(
            commands,
            tip_box("Comandos y skills (o escribí / en el cuadro)", p),
            tooltip::Position::Top,
        ));
        let clip = controls::icon_button(
            Icon::Paperclip,
            Some(to_app(ChatMsg::Attach(session.clone()))),
            false,
            controls::DEFAULT,
            p,
        );
        tools = tools.push(hover_tip(
            clip,
            tip_box("Mandarle un archivo o una imagen (o pegá una imagen con Ctrl+V)", p),
            tooltip::Position::Top,
        ));
        let voice = self.config.as_ref().map(|c| c.voice.clone()).unwrap_or_default();
        let voice_ready = voice.ready();
        if !voice_ready {
            let mic =
                controls::icon_button(Icon::Mic, None::<Message>, false, controls::DEFAULT, p);
            tools = tools.push(hover_tip(
                mic,
                tip_box_owned(missing_voice(&voice), p),
                tooltip::Position::Top,
            ));
        }
        if voice_ready {
            let live =
                self.dictation.as_ref().is_some_and(|d| d.target == Spoken::Chat(id.to_string()));
            let press = Some(to_app(ChatMsg::Mic(session.clone())));
            let mic = match live {
                true => controls::labelled(
                    controls::with_icon(Icon::Stop, color(p.accent.on), text("parar").size(12)),
                    controls::Kind::Danger,
                    controls::DEFAULT,
                    press,
                    p,
                ),
                false => controls::icon_button(Icon::Mic, press, false, controls::DEFAULT, p),
            };
            tools = tools.push(hover_tip(
                mic,
                tip_box("Dictar (clic para empezar, clic para parar)", p),
                tooltip::Position::Top,
            ));
        }
        // The buttons sit on the box's own row, and the key row waits behind "⌨", so the
        // composer takes one row of the conversation's height until he asks for more.
        if !chat.draft.text().trim().is_empty() {
            let stash = controls::icon_button(
                Icon::Archive,
                Some(to_app(ChatMsg::Stash(session.clone()))),
                false,
                controls::DEFAULT,
                p,
            );
            tools = tools.push(hover_tip(
                stash,
                tip_box("Guardar este borrador para después y vaciar el cuadro", p),
                tooltip::Position::Top,
            ));
        }
        if !chat.stash.is_empty() {
            let label = format!("Borradores {}", chat.stash.len());
            let drafts = tool(
                text(label).size(12).into(),
                Some(to_app(ChatMsg::ToggleStash(session.clone()))),
            );
            tools = tools.push(drafts);
        }
        let model = controls::icon_button(
            Icon::Sliders,
            Some(to_app(ChatMsg::TogglePickers(session.clone()))),
            chat.pickers_open,
            controls::DEFAULT,
            p,
        );
        tools = tools.push(hover_tip(
            container(model).id(model_button_id(&session)),
            tip_box("Cambiar el modelo o el esfuerzo (/model, /effort)", p),
            tooltip::Position::Top,
        ));
        let keys_toggle = controls::icon_button(
            Icon::Keyboard,
            Some(to_app(ChatMsg::ToggleKeys(session.clone()))),
            chat.keys_open,
            controls::DEFAULT,
            p,
        );
        let (tall_icon, tall_tip) = match chat.box_tall {
            true => (Icon::FoldAll, "Achicar la caja"),
            false => (Icon::UnfoldAll, "Agrandar la caja para leer el mensaje largo"),
        };
        let tall = controls::icon_button(
            tall_icon,
            Some(to_app(ChatMsg::ToggleTall(session.clone()))),
            chat.box_tall,
            controls::DEFAULT,
            p,
        );
        // The box holds what he attached above his text and the links in it below.
        let mut field = column![].spacing(4).width(Length::Fill);
        if !chat.staged.is_empty() || !chat.pasted.is_empty() {
            let mut chips = row![].spacing(6).align_y(iced::Alignment::Center);
            for (at, paste) in chat.pasted.iter().enumerate() {
                chips = chips.push(pasted_chip(&session, at, paste, p));
            }
            for (at, path) in chat.staged.iter().enumerate() {
                chips = chips.push(staged_chip(&session, at, path, p));
            }
            field = field.push(container(chips.wrap()).padding([4, 6]));
        }
        field = field.push(editor);
        let typed = links::urls(&chat.draft.text());
        if !typed.is_empty() {
            let mut chips = row![].spacing(6).align_y(iced::Alignment::Center);
            for url in &typed {
                chips = chips.push(link_chip(url, p));
            }
            field = field.push(container(chips.wrap()).padding(iced::Padding {
                top: 0.0,
                right: 6.0,
                bottom: 6.0,
                left: 6.0,
            }));
        }
        let ends = row![
            self.context_meter(chat),
            hover_tip(tall, tip_box(tall_tip, p), tooltip::Position::Top),
            hover_tip(
                keys_toggle,
                tip_box("Teclas para el agente: Esc, Enter, ⇧Tab, flechas, Ctrl+C", p),
                tooltip::Position::Top
            ),
            hover_tip(send, tip_box("Enviar (Enter)", p), tooltip::Position::Top),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center);
        // Idle it is one row, the buttons inside the box at its ends, so the conversation
        // keeps the height; the buttons stay on the last line as the box grows.
        let inside: Element<'a, Message> = match width >= ONE_ROW {
            true => row![tools, field, ends].spacing(4).align_y(iced::Alignment::End).into(),
            false => column![field, row![tools, Space::new().width(Length::Fill), ends]]
                .spacing(2)
                .into(),
        };
        let editor =
            container(inside).padding(2).width(Length::Fill).style(move |_| container::Style {
                background: fill(color(p.bg.elevated)),
                border: Border {
                    color: color(p.border.default),
                    width: 1.0,
                    radius: controls::RADIUS.into(),
                },
                ..container::Style::default()
            });
        let mut keys_row = row![].spacing(6).align_y(iced::Alignment::Center);
        for (key, label, bytes) in KEY_ROW {
            let short = if key == "Enter" { "Enter solo" } else { label };
            let shown = if key == "↓" {
                continue;
            } else if key == "↑" {
                "↑↓".to_string()
            } else {
                key.to_string()
            };
            let press =
                button(row![text(shown).font(UI_STRONG).size(11), text(short).size(11)].spacing(6))
                    .padding([3, 8])
                    .on_press(to_app(ChatMsg::Keys(session.clone(), bytes)))
                    .style(move |_, status| secondary(p, status));
            keys_row = keys_row.push(hover_tip(
                press,
                tip_box_owned(label.to_string(), p),
                tooltip::Position::Top,
            ));
        }
        let mut inner = column![].spacing(4);
        if let Some((pending, asked)) = &asked {
            inner = inner.push(self.prompt_card(id, pending, asked));
        } else if let Some(failed) = self.failure_row(id, chat) {
            inner = inner.push(failed);
        }
        if menu {
            inner = inner.push(slash_list(id, &rows, chat.slash_at, p));
        }
        if chat.stash_open {
            inner = inner.push(self.stash_list(id, chat));
        }
        if chat.pickers_open {
            inner = inner.push(self.pickers(id));
        }
        // What he sent while the agent worked, until Claude Code takes it.
        // Claude Code queues its own notifications too; only his messages are chips.
        let queued: Vec<&String> = chat
            .thread()
            .queued
            .iter()
            .filter(|said| !hangar_core::chat::is_harness_text(said))
            .collect();
        if !queued.is_empty() {
            let mut chips = row![text("En cola").size(11).color(color(p.text.tertiary))]
                .spacing(6)
                .align_y(iced::Alignment::Center);
            for said in queued {
                chips = chips.push(chip(self::clip(&first_line(said), 60), false, p));
            }
            inner = inner.push(chips.wrap());
        }
        if let Some(shown) = self.presentation(id) {
            inner = inner.push(shown);
        }
        if let Some(said) = &chat.note {
            inner = inner.push(text(said.clone()).size(11).color(color(p.text.tertiary)));
        }
        let mut inner = inner.push(editor);
        if chat.keys_open {
            inner = inner.push(keys_row);
        }
        container(inner)
            .padding([4.0, side::GUTTER])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: fill(color(p.bg.base)),
                ..container::Style::default()
            })
            .into()
    }

    /// The picture opened large over the window, closed by a click or Esc.
    pub(super) fn chat_viewer_view(&self) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let handle = self.chat_viewer.clone()?;
        let walking = self.focused().and_then(|id| self.chats.get(id)).and_then(|chat| {
            let at = chat.gallery_at?;
            (chat.gallery.len() > 1).then(|| (at + 1, chat.gallery.len()))
        });
        let zoomed = self.focused().and_then(|id| self.chats.get(id)).is_some_and(|c| c.zoomed);
        let hint = match (walking, zoomed) {
            (_, true) => "La rueda acerca, arrastrar mueve · Esc cierra".to_string(),
            (Some((at, of)), false) => {
                format!("{at} de {of} · ← anterior · → o Espacio siguiente · Esc cierra")
            }
            (None, false) => "Clic o Esc para cerrar".to_string(),
        };
        // Zoomed, the picture is iced's pan and zoom viewer, so a click drags instead of closing.
        let picture: Element<'_, Message> = match zoomed {
            true => image::viewer(handle)
                .width(Length::Fill)
                .height(Length::Fill)
                .min_scale(0.25)
                .max_scale(8.0)
                .into(),
            false => image(handle)
                .content_fit(iced::ContentFit::Contain)
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        };
        let zoom = button(
            text(if zoomed { "Ajustar a la ventana" } else { "Ampliar" })
                .size(12)
                .color(color(p.text.primary)),
        )
        .padding([3, 10])
        .on_press(to_app(ChatMsg::Zoom))
        .style(move |_, status| secondary(p, status));
        let step = |label: &'static str, by: i32| -> Element<'_, Message> {
            match walking {
                Some(_) => button(text(label).size(28).color(color(p.text.primary)))
                    .padding([8, 14])
                    .on_press(to_app(ChatMsg::GalleryStep(by)))
                    .style(move |_, status| ghost(p, status))
                    .into(),
                None => Space::new().into(),
            }
        };
        let middle = row![
            step("‹", -1),
            container(picture).padding(24).width(Length::Fill).height(Length::Fill),
            step("›", 1),
        ]
        .align_y(iced::Alignment::Center);
        let layer = container(
            column![
                middle,
                row![text(hint).size(12).color(color(p.text.secondary)), zoom]
                    .spacing(12)
                    .align_y(iced::Alignment::Center),
            ]
            .align_x(iced::Alignment::Center)
            .padding(12),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: fill(color(p.bg.scrim)),
            ..container::Style::default()
        });
        if zoomed {
            return Some(layer.into());
        }
        Some(mouse_area(layer).on_press(to_app(ChatMsg::View(None))).into())
    }
}

/// What a key does in the box: Enter sends, Shift+Enter breaks the line, Esc interrupts the
/// agent, Alt+arrows jump between his messages, Ctrl+F searches; the rest edits.
/// What the box's keys depend on besides the key itself.
/// The rows of the terminal read for Claude Code's input line while he dictates.
const VOICE_ROWS: usize = 40;

/// The box's least and greatest height, before he makes it tall: one line, growing with the
/// text.
const BOX_USUAL: (f32, f32) = (20.0, 280.0);
/// The narrowest reading column whose box keeps its buttons on its own row; narrower, the
/// box takes a line of its own over them.
const ONE_ROW: f32 = 560.0;
/// The tall box, to read and scroll a long prompt.
const BOX_TALL: (f32, f32) = (320.0, 640.0);
/// The height of a pasted picture in its chip.
const STAGED_THUMB: f32 = 56.0;
/// The height of a pasted picture shown over its chip while the pointer rests on it.
const STAGED_PEEK: f32 = 360.0;

pub(super) struct BoxKeys {
    /// The "/" list is open.
    menu: bool,
    /// Nothing is typed.
    empty: bool,
    /// The choices of a question waiting in the terminal: their keys and words.
    picks: Vec<(char, String)>,
    /// The box holds a prompt Up brought back, so the arrows keep walking them.
    recalling: bool,
    /// The conversation has a selection and the box has none, so Ctrl+C copies the former.
    copies_selection: bool,
    /// Space goes to Claude Code's voice mode: no list or question takes it, or a dictation
    /// is under way.
    dictates: bool,
}

impl App {
    /// The state the box's keys read, for a session's box.
    pub(super) fn box_keys(
        &self,
        chat: &ChatSession,
        asked: Option<&(prompt::Pending, prompt::Asked)>,
    ) -> BoxKeys {
        let picks = match asked {
            Some((pending, asked))
                if matches!(pending.kind, prompt::Kind::Question | prompt::Kind::Terminal) =>
            {
                asked.choices.iter().map(|c| (c.key, c.label.clone())).collect()
            }
            _ => Vec::new(),
        };
        let menu = !chat.slash_rows().is_empty();
        let empty = chat.draft.text().trim().is_empty();
        let copies_selection = chat.selection.is_some_and(|s| !s.is_empty())
            && chat.draft.selection().is_none_or(|own| own.is_empty());
        let dictates = (!menu && picks.is_empty()) || chat.voice.is_some();
        BoxKeys { menu, empty, picks, recalling: chat.recall.is_some(), copies_selection, dictates }
    }
}

pub(super) fn box_binding(
    session: &str,
    press: KeyPress,
    context: &BoxKeys,
) -> Option<Binding<Message>> {
    use keyboard::key::Named;
    if !matches!(press.status, text_editor::Status::Focused { .. }) {
        return None;
    }
    let menu = context.menu;
    let mods = press.modifiers;
    let id = session.to_string();
    // A question waits in the terminal and nothing is typed: its numbers pick a choice.
    if context.empty
        && !mods.control()
        && !mods.alt()
        && let keyboard::Key::Character(c) = press.key.as_ref()
        && let Some((key, label)) = context.picks.iter().find(|(key, _)| c.chars().eq([*key]))
    {
        return Some(Binding::Custom(to_app(ChatMsg::Pick(id, *key, label.clone()))));
    }
    // With the "/" list open, the arrows walk it, Tab and Enter take a row and Esc closes it.
    if menu && !mods.alt() && !mods.control() {
        let custom = |message: ChatMsg| Some(Binding::Custom(to_app(message)));
        match press.key.as_ref() {
            keyboard::Key::Named(Named::ArrowUp) => return custom(ChatMsg::SlashMove(id, -1)),
            keyboard::Key::Named(Named::ArrowDown) => return custom(ChatMsg::SlashMove(id, 1)),
            keyboard::Key::Named(Named::Tab) | keyboard::Key::Named(Named::Enter)
                if !mods.shift() =>
            {
                return custom(ChatMsg::SlashPick(id, None));
            }
            keyboard::Key::Named(Named::Escape) => return custom(ChatMsg::SlashClose(id)),
            _ => {}
        }
    }
    match press.key.as_ref() {
        keyboard::Key::Character(c)
            if mods.control() && !mods.shift() && !mods.alt() && c.eq_ignore_ascii_case("v") =>
        {
            return Some(Binding::Custom(to_app(ChatMsg::Paste(id))));
        }
        keyboard::Key::Named(Named::Space)
            if context.dictates && !mods.control() && !mods.alt() && !mods.shift() =>
        {
            return Some(Binding::Custom(to_app(ChatMsg::VoiceKey(id))));
        }
        // The focused box takes Ctrl+C even with nothing of its own selected, so the
        // conversation's selection would never reach the clipboard.
        keyboard::Key::Character(c)
            if context.copies_selection
                && mods.control()
                && !mods.shift()
                && !mods.alt()
                && c.eq_ignore_ascii_case("c") =>
        {
            return Some(Binding::Custom(to_app(ChatMsg::CopySelection(id))));
        }
        keyboard::Key::Named(Named::Enter) if !mods.shift() => {
            return Some(Binding::Custom(to_app(ChatMsg::Send(id))));
        }
        keyboard::Key::Named(Named::Escape) => {
            return Some(Binding::Custom(to_app(ChatMsg::Keys(id, b"\x1b"))));
        }
        keyboard::Key::Named(Named::ArrowUp)
            if !mods.alt()
                && !mods.control()
                && !mods.shift()
                && (context.empty || context.recalling) =>
        {
            return Some(Binding::Custom(to_app(ChatMsg::Recall(id, true))));
        }
        keyboard::Key::Named(Named::ArrowDown)
            if !mods.alt() && !mods.control() && !mods.shift() && context.recalling =>
        {
            return Some(Binding::Custom(to_app(ChatMsg::Recall(id, false))));
        }
        keyboard::Key::Named(Named::ArrowUp) if mods.alt() => {
            return Some(Binding::Custom(to_app(ChatMsg::JumpUser(false))));
        }
        keyboard::Key::Named(Named::ArrowDown) if mods.alt() => {
            return Some(Binding::Custom(to_app(ChatMsg::JumpUser(true))));
        }
        keyboard::Key::Character(c)
            if mods.control() && !mods.shift() && c.eq_ignore_ascii_case("f") =>
        {
            return Some(Binding::Custom(to_app(ChatMsg::SearchOpen)));
        }
        _ => {}
    }
    Binding::from_key_press(press)
}

/// What the engine heard in a wav, as one line, the way the GTK window reads it.
/// What was there with the dictated words after it, one space between.
pub fn join_words(before: &str, said: &str) -> String {
    let before = before.trim_end();
    match before.is_empty() {
        true => said.to_string(),
        false => format!("{before} {said}"),
    }
}

fn transcribe(voice: &hangar_core::config::VoiceRecord, wav: &Path) -> Option<String> {
    let said = hangar_core::platform::command(voice.binary())
        .arg("-m")
        .arg(voice.model())
        .arg("-l")
        .arg(voice.language())
        .args(["-t", "6", "-nt", "-np"])
        .arg("-f")
        .arg(wav)
        .output()
        .ok()?;
    if !said.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&said.stdout);
    let joined: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    Some(joined.join(" "))
}

/// What the disabled microphone's tooltip says is missing, with the paths it looks in.
fn missing_voice(voice: &hangar_core::config::VoiceRecord) -> String {
    let mut missing = Vec::new();
    if !voice.binary().is_file() {
        missing.push(format!("el motor whisper.cpp en {}", voice.binary().display()));
    }
    if !voice.model().is_file() {
        missing.push(format!("el modelo en {}", voice.model().display()));
    }
    format!(
        "Dictado: falta {}. O poné voice.binary y voice.model en config.json.",
        missing.join(" y ")
    )
}

/// The "/" list over the box: each command, where it comes from, and what it does.
fn slash_list<'a>(
    id: &str,
    rows: &[&slash::Command],
    at: usize,
    p: &'a Palette,
) -> Element<'a, Message> {
    let mut list = column![].spacing(0);
    for (index, command) in rows.iter().take(slash::SHOWN).enumerate() {
        let current = index == at;
        let line = row![
            text(format!("/{}", command.name))
                .font(MONO)
                .size(12.5)
                .color(color(if current { p.text.primary } else { p.accent.default }))
                .wrapping(text::Wrapping::None),
            container(
                text(command.description.clone())
                    .size(12)
                    .color(color(p.text.secondary))
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fill)
            .clip(true),
            text(command.origin.label()).size(11).color(color(p.text.tertiary)),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);
        list = list.push(
            button(line)
                .padding([4, 10])
                .width(Length::Fill)
                .on_press(to_app(ChatMsg::SlashPick(id.to_string(), Some(index))))
                .style(move |_, status| button::Style {
                    background: fill(color(match (current, status) {
                        (true, _) => p.bg.selected,
                        (_, button::Status::Hovered) => p.bg.hover,
                        _ => p.bg.elevated,
                    })),
                    text_color: color(p.text.primary),
                    border: Border::default(),
                    ..button::Style::default()
                }),
        );
    }
    let more = rows.len().saturating_sub(slash::SHOWN);
    let hint = match more {
        0 => "↑↓ elegir · Tab o Enter completar · Esc cerrar".to_string(),
        n => format!("{n} más: seguí escribiendo · ↑↓ elegir · Tab o Enter completar · Esc cerrar"),
    };
    list = list.push(container(text(hint).size(11).color(color(p.text.tertiary))).padding([4, 10]));
    container(list)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: fill(color(p.bg.elevated)),
            border: Border { color: color(p.border.default), width: 1.0, radius: 8.0.into() },
            ..container::Style::default()
        })
        .into()
}

fn viewport_of(scroll: Scroll) -> f32 {
    if scroll.viewport > 0.0 { scroll.viewport } else { FIRST_VIEWPORT }
}

/// "Explore · mapper": its type, then the name it goes by in the "Subagentes" sidebar.
fn agent_label(agent: &Agent) -> String {
    let kind = agent.info.agent_type.clone().unwrap_or_else(|| "subagente".into());
    match agent.name.is_some() || agent.info.description.is_some() {
        true => format!("{kind} · {}", subagents::agent_name(agent)),
        false => kind,
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    clip(line, 160)
}

fn clip(text: &str, chars: usize) -> String {
    let mut cut: String = text.chars().take(chars).collect();
    if cut.len() < text.len() {
        cut.push('…');
    }
    cut
}

/// How far a code chip's background reaches past its text on each side. Rich text draws a
/// span's padding outside its layout, so a wider one covers the space before the chip and
/// "correr `cargo`" reads as "correr`cargo`"; the text itself cannot carry the room, because
/// a selection counts the characters of the message.
const CHIP_PAD_X: f32 = 1.0;

fn italic() -> Font {
    Font { style: font::Style::Italic, ..super::UI }
}

/// A run of a message: inline code in a chip at 0.85 of the line's size, links in the accent
/// with no underline until the pointer is on them (the line draws that), as T3 Code's prose.
fn styled<'a>(piece: Piece, base: Font, size: f32, p: &Palette) -> text::Span<'a, String, Font> {
    let mut font = if piece.code { MONO } else { base };
    if piece.bold {
        font.weight = font::Weight::Semibold;
    }
    if piece.italic {
        font.style = font::Style::Italic;
    }
    let symbol = piece
        .code
        .then(|| crate::chat::hover::symbol_like(&piece.text).map(str::to_string))
        .flatten();
    let mut out = span(piece.drawn()).font(font).strikethrough(piece.strike);
    if piece.code {
        out = out
            .size(size * 0.85)
            .color(color(p.text.primary))
            .background(Color { a: 0.10, ..color(p.text.primary) })
            .border(Border { radius: 4.0.into(), ..Border::default() })
            .padding(iced::Padding::from([1.0, CHIP_PAD_X]));
        // A name in code reports the pointer resting on it, for its popover; drawn as code.
        if piece.link.is_none()
            && let Some(name) = symbol
        {
            return out.link(format!("{SYMBOL_LINK}{name}"));
        }
    }
    if let Some(link) = piece.link {
        out = out.color(color(p.accent.default)).link(link);
    }
    out
}

fn note<'a>(said: String, p: &Palette) -> Element<'a, Message> {
    container(text(said).size(13).color(color(p.text.secondary))).center(Length::Fill).into()
}

fn search_bar<'a>(search: &'a Search, p: &'a Palette) -> Element<'a, Message> {
    let field = text_input("Buscar en la conversación", &search.query)
        .id(iced::widget::Id::new(SEARCH_ID))
        .on_input(|q| to_app(ChatMsg::SearchInput(q)))
        .on_submit(to_app(ChatMsg::SearchStep(true)))
        .size(13)
        .padding([6, 10])
        .width(Length::Fixed(320.0))
        .style(move |_, status| controls::input(p, status));
    container(
        row![
            field,
            text(search.label()).size(12).color(color(p.text.tertiary)),
            icon_flat(Icon::ArrowUp, Some(to_app(ChatMsg::SearchStep(true))), p),
            icon_flat(Icon::ArrowDown, Some(to_app(ChatMsg::SearchStep(false))), p),
            Space::new().width(Length::Fill),
            icon_flat(Icon::Close, Some(to_app(ChatMsg::SearchClose)), p),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    )
    .padding([4, 14])
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: fill(color(p.bg.elevated)),
        ..container::Style::default()
    })
    .into()
}

fn output_view<'a>(output: &str, p: &'a Palette) -> Element<'a, Message> {
    let shown =
        if output.is_empty() { "(sin salida todavía)".to_string() } else { output.to_string() };
    scrollable(
        container(text(shown).font(MONO).size(12).color(color(p.text.primary)))
            .padding([10, 24])
            .width(Length::Fill),
    )
    .anchor_bottom()
    .height(Length::Fill)
    .width(Length::Fill)
    .into()
}

fn thumbnail<'a>(handle: image::Handle, open: Message) -> Element<'a, Message> {
    let picture = image(handle).height(Length::Fixed(160.0)).content_fit(iced::ContentFit::Contain);
    mouse_area(picture).on_press(open).interaction(iced::mouse::Interaction::Pointer).into()
}

fn placeholder<'a>(said: &'a str, p: &'a Palette) -> Element<'a, Message> {
    container(text(said).size(11).color(color(p.text.tertiary)))
        .center_x(Length::Fixed(160.0))
        .center_y(Length::Fixed(100.0))
        .style(move |_| panel_box(p))
        .into()
}

fn attachment_chip<'a>(path: PathBuf, p: &'a Palette) -> Element<'a, Message> {
    let glyph = match media::kind(&path) {
        media::Kind::Video => Icon::Play,
        _ => Icon::FileText,
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tip = format!("Abrir {}", path.display());
    let chip = button(controls::with_icon(glyph, color(p.text.secondary), text(name).size(12)))
        .padding([3, 10])
        .on_press(to_app(ChatMsg::OpenFile(path)))
        .style(move |_, status| secondary(p, status));
    hover_tip(chip, tip_box_owned(tip, p), tooltip::Position::Top).into()
}

/// A file attached in the box and not sent yet: a picture shows small, any other file by its
/// name, and "×" takes it out.
fn staged_chip<'a>(session: &str, at: usize, path: &Path, p: &'a Palette) -> Element<'a, Message> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let preview: Element<'a, Message> = match crate::app::terminal::paste::is_picture(path) {
        true => {
            let handle = image::Handle::from_path(path);
            let shown = button(
                row![
                    image(handle.clone()).height(Length::Fixed(STAGED_THUMB)),
                    text(name.clone()).size(12)
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            )
            .padding(0)
            .on_press(to_app(ChatMsg::View(Some(handle.clone()))))
            .style(move |_, status| ghost(p, status));
            let large = container(image(handle).height(Length::Fixed(STAGED_PEEK)))
                .padding(4)
                .style(move |_| container::Style {
                    background: fill(color(p.bg.elevated)),
                    border: Border {
                        color: color(p.border.subtle),
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..container::Style::default()
                });
            hover_tip(shown, large, tooltip::Position::Top).into()
        }
        false => {
            let open = button(
                row![
                    icons::icon(Icon::FileText, icons::SMALL, color(p.text.secondary)),
                    text(name).size(12)
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            )
            .padding(0)
            .on_press(to_app(ChatMsg::OpenShared(session.to_string(), path.to_path_buf())))
            .style(move |_, status| ghost(p, status));
            hover_tip(open, tip_box("Abrir el archivo", p), tooltip::Position::Top).into()
        }
    };
    let remove = button(icons::icon(Icon::Close, icons::TINY, color(p.text.tertiary)))
        .padding([2, 4])
        .on_press(to_app(ChatMsg::Unstage(session.to_string(), at)))
        .style(move |_, status| ghost(p, status));
    let remove = hover_tip(remove, tip_box("Quitar el adjunto", p), tooltip::Position::Top);
    container(row![preview, remove].spacing(6).align_y(iced::Alignment::Center))
        .padding([2, 6])
        .style(move |_| container::Style {
            background: fill(color(p.bg.elevated)),
            border: Border { color: color(p.border.subtle), width: 1.0, radius: 8.0.into() },
            ..container::Style::default()
        })
        .into()
}

/// Long text pasted in the box and not sent yet, by what it holds: it opens in the code
/// viewer, and "×" takes it out.
fn pasted_chip<'a>(
    session: &str,
    at: usize,
    paste: &Pasted,
    p: &'a Palette,
) -> Element<'a, Message> {
    let open = button(
        row![
            icons::icon(Icon::FileText, icons::SMALL, color(p.text.secondary)),
            text(paste.label.clone()).size(12)
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    )
    .padding(0)
    .on_press(to_app(ChatMsg::PreviewPaste(session.to_string(), paste.text.clone())))
    .style(move |_, status| ghost(p, status));
    let open = hover_tip(open, tip_box("Ver lo pegado", p), tooltip::Position::Top);
    let remove = button(icons::icon(Icon::Close, icons::TINY, color(p.text.tertiary)))
        .padding([2, 4])
        .on_press(to_app(ChatMsg::Unpaste(session.to_string(), at)))
        .style(move |_, status| ghost(p, status));
    let remove = hover_tip(remove, tip_box("Quitar lo pegado", p), tooltip::Position::Top);
    container(row![open, remove].spacing(6).align_y(iced::Alignment::Center))
        .padding([2, 6])
        .style(move |_| container::Style {
            background: fill(color(p.bg.elevated)),
            border: Border { color: color(p.border.subtle), width: 1.0, radius: 8.0.into() },
            ..container::Style::default()
        })
        .into()
}

/// A long block he pasted, drawn in his turn as a card named by what it holds; it opens the
/// whole text in the code viewer.
fn paste_card<'a>(
    session: &str,
    label: String,
    body: &str,
    p: &'a Palette,
) -> Element<'a, Message> {
    // The transcript reader marks fence lines inside a paste with a zero-width space.
    let whole = std::sync::Arc::new(body.replace('\u{200B}', ""));
    let card = button(
        row![
            icons::icon(Icon::FileText, icons::SMALL, color(p.text.secondary)),
            text(label).size(12.5).color(color(p.text.primary)),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    )
    .padding([8, 12])
    .on_press(to_app(ChatMsg::PreviewPaste(session.to_string(), whole)))
    .style(move |_, status| secondary(p, status));
    hover_tip(card, tip_box("Ver todo lo pegado", p), tooltip::Position::Top).into()
}

fn chip<'a>(label: String, strong: bool, p: &'a Palette) -> Element<'a, Message> {
    container(
        text(label)
            .size(11.5)
            .font(if strong { UI_STRONG } else { super::UI })
            .wrapping(text::Wrapping::None),
    )
    .padding([2, 8])
    .style(move |_| container::Style {
        background: fill(color(p.bg.elevated)),
        border: Border { color: color(p.border.subtle), width: 1.0, radius: 10.0.into() },
        ..container::Style::default()
    })
    .into()
}

/// A chip's line: an optional icon before the words and, for a chip that opens a list, the
/// chevron of that list after them.
fn chip_line<'a>(
    lead: Option<Icon>,
    label: String,
    fold: Option<bool>,
    tint: Color,
) -> Element<'a, Message> {
    let mut line = row![].spacing(4).align_y(iced::Alignment::Center);
    if let Some(lead) = lead {
        line = line.push(icons::icon(lead, icons::TINY, tint));
    }
    line = line.push(text(label).size(11.5).color(tint).wrapping(text::Wrapping::None));
    if let Some(open) = fold {
        let which = if open { Icon::ChevronDown } else { Icon::ChevronRight };
        line = line.push(icons::icon(which, icons::TINY, tint));
    }
    line.into()
}

fn task_chip<'a>(
    lead: Option<Icon>,
    label: String,
    fold: Option<bool>,
    running: bool,
    active: bool,
    message: Message,
    p: &'a Palette,
) -> Element<'a, Message> {
    let tint = color(if running { p.text.primary } else { p.text.secondary });
    button(chip_line(lead, label, fold, tint))
        .padding([2, 10])
        .on_press(message)
        .style(move |_, status| button::Style {
            background: fill(color(match (active, status) {
                (true, _) => p.bg.selected,
                (_, button::Status::Hovered) => p.bg.hover,
                _ => p.bg.elevated,
            })),
            text_color: color(if running { p.text.primary } else { p.text.secondary }),
            border: Border {
                color: color(if active {
                    p.accent.default
                } else if running {
                    p.state.working
                } else {
                    p.border.subtle
                }),
                width: 1.0,
                radius: 10.0.into(),
            },
            ..button::Style::default()
        })
        .into()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TaskKind {
    Agent,
    Command,
}

/// A subagent or a background command as the strip counts it.
struct StripTask {
    id: String,
    kind: TaskKind,
    label: String,
    running: bool,
    status: hangar_chat::TaskStatus,
    summary: String,
    started: String,
    open: Open,
}

fn strip_tasks(chat: &ChatSession) -> Vec<StripTask> {
    let agents = chat.agents.iter().map(|agent| StripTask {
        id: agent.info.agent_id.clone(),
        kind: TaskKind::Agent,
        label: agent_label(agent),
        running: agent.running,
        status: crate::chat::worker::status_of(agent.ended.as_ref()),
        summary: agent.ended.as_ref().map(|n| n.summary.clone()).unwrap_or_default(),
        started: String::new(),
        open: Open::Agent(agent.info.agent_id.clone()),
    });
    let commands = chat.commands.iter().map(|command| StripTask {
        id: command.id.clone(),
        kind: TaskKind::Command,
        label: command.summary.clone(),
        running: command.running,
        status: crate::chat::worker::status_of(command.ended.as_ref()),
        summary: command.ended.as_ref().map(|n| n.summary.clone()).unwrap_or_default(),
        started: command.started.clone(),
        open: Open::Output(command.id.clone()),
    });
    agents.chain(commands).collect()
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// ` · 2 min` since a transcript time, or nothing when it cannot be read.
fn elapsed(started: &str, now: i64) -> String {
    let Some(then) = clock::parse(started) else { return String::new() };
    match (now - then).max(0) {
        s if s < 60 => format!(" · {s} s"),
        s if s < 3600 => format!(" · {} min", s / 60),
        s => format!(" · {} h {} min", s / 3600, (s % 3600) / 60),
    }
}

/// A failed task he has not opened yet: it stays until he does.
fn failed_chip<'a>(
    label: String,
    active: bool,
    message: Message,
    p: &'a Palette,
) -> Element<'a, Message> {
    button(chip_line(Some(Icon::Failed), label, None, color(p.status.danger)))
        .padding([2, 10])
        .on_press(message)
        .style(move |_, status| button::Style {
            background: fill(color(match (active, status) {
                (true, _) => p.bg.selected,
                (_, button::Status::Hovered) => p.bg.hover,
                _ => p.bg.elevated,
            })),
            text_color: color(p.status.danger),
            border: Border { color: color(p.status.danger), width: 1.0, radius: 10.0.into() },
            ..button::Style::default()
        })
        .into()
}

/// A harness row's one line: a mark, what happened, the time, and an arrow, opening on a
/// click.
fn harness_row<'a>(
    mark: Icon,
    tint: Color,
    said: String,
    time: &str,
    open: bool,
    toggle: Message,
    p: &'a Palette,
) -> Element<'a, Message> {
    let mut line = row![
        icons::icon(mark, icons::TINY, tint),
        container(
            text(said).size(12).color(color(p.text.secondary)).wrapping(text::Wrapping::None)
        )
        .width(Length::Fill)
        .clip(true),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    if !time.is_empty() {
        line = line.push(text(time.to_string()).size(11).color(color(p.text.tertiary)));
    }
    line = line.push(controls::chevron(open, p));
    button(line)
        .padding([3, 10])
        .width(Length::Fill)
        .on_press(toggle)
        .style(move |_, status| ghost(p, status))
        .into()
}

/// A command he typed, as a chip under "vos".
fn his_command<'a>(said: String, time: &str, p: &'a Palette) -> Element<'a, Message> {
    let mut head = row![text("vos").font(UI_STRONG).size(12).color(color(p.text.secondary))]
        .spacing(8)
        .align_y(iced::Alignment::Center);
    if !time.is_empty() {
        head = head.push(text(time.to_string()).size(11).color(color(p.text.tertiary)));
    }
    let chip = container(text(said).font(MONO).size(12.5).color(color(p.text.primary)))
        .padding([4, 10])
        .style(move |_| container::Style {
            background: fill(color(p.bg.elevated)),
            border: Border { color: color(p.border.subtle), width: 1.0, radius: 6.0.into() },
            ..container::Style::default()
        });
    column![head, chip].spacing(4).padding([6, 0]).into()
}

/// A centred line between two hairlines, for what happened to the conversation itself.
fn divider<'a>(said: String, p: &'a Palette) -> Element<'a, Message> {
    let line = || rule::horizontal(1).style(|_| subtle_rule(p));
    row![
        container(line()).width(Length::Fill),
        text(said).size(11).color(color(p.text.tertiary)),
        container(line()).width(Length::Fill),
    ]
    .spacing(10)
    .padding([8, 0])
    .align_y(iced::Alignment::Center)
    .into()
}

/// `314k` for 314,000 tokens.
fn tokens(count: u64) -> String {
    if count >= 1_000 { format!("{}k", count / 1_000) } else { count.to_string() }
}

/// The file a tool call names in its arguments, when they can be read.
/// Text as a markdown quote with a blank line after it, ready for his answer below.
pub(super) fn quote(said: &str) -> String {
    let lines: Vec<String> =
        said.trim_end().lines().map(|l| format!("> {l}").trim_end().to_string()).collect();
    format!("{}\n\n", lines.join("\n"))
}

/// The widest his bubble gets in a column `column` wide: 80% of its text, as T3 Code's.
fn bubble_max(column: f32) -> f32 {
    ((column - 2.0 * side::GUTTER - 20.0) * 0.8).max(BUBBLE_LEAST)
}

/// The narrowest bubble, for a word or two.
const BUBBLE_LEAST: f32 = 56.0;
/// About how wide a character of the 14 px text is, to size a bubble to its longest line:
/// the selectable lines inside it always fill their width, so it cannot shrink on its own.
const BUBBLE_CHAR: f32 = 7.6;
/// The action row under a turn, kept this tall when hidden too.
const ACTIONS_HEIGHT: f32 = 22.0;

/// His bubble's width: its longest line, between a word's room and `max`.
fn bubble_width(said: &str, max: f32) -> f32 {
    let longest = said.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    (longest as f32 * BUBBLE_CHAR + 26.0).clamp(BUBBLE_LEAST, max.max(BUBBLE_LEAST))
}

/// Puts a quote at the end of what the box holds, a blank line after anything already there.
fn quote_into_box(chat: &mut ChatSession, quoted: &str) {
    let end = text_editor::Action::Move(text_editor::Motion::DocumentEnd);
    chat.draft.perform(end);
    let before = chat.draft.text();
    let lead = if before.trim().is_empty() { "" } else { "\n\n" };
    let paste = text_editor::Edit::Paste(std::sync::Arc::new(format!("{lead}{quoted}")));
    chat.draft.perform(text_editor::Action::Edit(paste));
}

/// The turns before a name's turn that are searched for the files it may live in.
const TURNS_SEARCHED: usize = 10;

/// The files the turn's tools touched, and those of the turns just before it, newest first,
/// each once: where a name the agent mentions was most likely read or written.
fn turn_files(thread: &Thread, turn: TurnId) -> Vec<PathBuf> {
    let Some(at) = thread.index_of(turn) else { return Vec::new() };
    let from = at.saturating_sub(TURNS_SEARCHED);
    let mut found: Vec<PathBuf> = Vec::new();
    for view in thread.turns[from..=at].iter().rev() {
        let tools = view.turn.steps.iter().filter_map(|step| match step {
            Step::Tool(tool) => tool_path(&tool.input),
            Step::Thinking(_) => None,
        });
        let tools =
            tools.map(|written| PathBuf::from(hangar_core::links::location(written.trim()).0));
        // Paths the message names, left relative so the daemon reads them in the worktree.
        let linked = media::attachments(&view.blocks, Path::new(""));
        for path in tools.chain(linked) {
            if !found.contains(&path) {
                found.push(path);
            }
        }
    }
    found
}

fn tool_path(input: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(input).ok()?;
    ["file_path", "notebook_path", "path"]
        .iter()
        .find_map(|field| value[field].as_str())
        .filter(|path| !path.trim().is_empty())
        .map(str::to_string)
}

/// A path as the conversation shows it: inside the worktree, relative to it.
fn shown_path(path: &str, cwd: &Path) -> String {
    let full = Path::new(path);
    match full.strip_prefix(cwd) {
        Ok(inside) if !cwd.as_os_str().is_empty() => {
            inside.display().to_string().replace('\\', "/")
        }
        _ => path.to_string(),
    }
}

/// An edit's hunks, read-only, with both line numbers, coloured, and the editor one click
/// away.
pub(super) fn diff_view<'a>(
    session: &str,
    loaded: Option<&Loaded>,
    file: PathBuf,
    p: &'a Palette,
) -> Element<'a, Message> {
    let hunks = match loaded {
        Some(Loaded::Diff(hunks)) => hunks,
        Some(Loaded::Failed) => return note("no pude leer el cambio".into(), p),
        _ => return note("Leyendo el cambio…".into(), p),
    };
    let number = |n: Option<u32>| {
        container(
            text(n.map(|n| n.to_string()).unwrap_or_default())
                .font(MONO)
                .size(11)
                .color(color(p.text.tertiary)),
        )
        .width(40)
        .align_right(40)
    };
    let mut lines = column![].spacing(0);
    let mut drawn = 0;
    let total: usize = hunks.iter().map(Vec::len).sum();
    let first = hunks.iter().flatten().find_map(|l| l.new);
    for (at, hunk) in hunks.iter().enumerate() {
        if at > 0 {
            lines = lines.push(text("⋯").size(11).color(color(p.text.tertiary)));
        }
        for line in hunk {
            if drawn == DIFF_LINES {
                break;
            }
            drawn += 1;
            let (mark, tint) = match line.mark {
                Mark::Added => ("+", Some(p.state.done)),
                Mark::Removed => ("−", Some(p.status.danger)),
                Mark::Same => (" ", None),
            };
            let said = row![
                number(line.old),
                number(line.new),
                text(mark).font(MONO).size(11.5).color(color(tint.unwrap_or(p.text.tertiary))),
                text(line.text.clone())
                    .font(MONO)
                    .size(11.5)
                    .color(color(p.text.primary))
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(6);
            lines =
                lines.push(container(said).width(Length::Fill).style(move |_| container::Style {
                    background:
                        tint.map(|t| iced::Background::Color(Color { a: 0.14, ..color(t) })),
                    ..container::Style::default()
                }));
        }
    }
    let mut body = column![lines].spacing(6);
    let mut foot = row![].spacing(8).align_y(iced::Alignment::Center);
    if total > drawn {
        foot = foot.push(
            text(format!("{} líneas más", total - drawn)).size(11).color(color(p.text.tertiary)),
        );
    }
    foot = foot.push(
        button(text("Abrir en el editor").size(11))
            .padding([1, 8])
            .on_press(to_app(ChatMsg::OpenAt(session.to_string(), file, first, None)))
            .style(move |_, status| secondary(p, status)),
    );
    body = body.push(foot);
    container(body)
        .padding([6, 8])
        .width(Length::Fill)
        .clip(true)
        .style(move |_| panel_box(p))
        .into()
}

/// The plain text of each selectable line of these blocks, in the order they are drawn.
fn block_lines(blocks: &[Block]) -> Vec<String> {
    let plain = |markup: &String| markup::pieces(markup).iter().map(markup::Piece::drawn).collect();
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Heading { markup, .. } => out.push(plain(markup)),
            Block::Paragraph(lines) | Block::Quote(lines) | Block::Footer(lines) => {
                out.extend(lines.iter().map(plain))
            }
            Block::Bullets(items) | Block::Numbers(items) => {
                out.extend(items.iter().map(|item| plain(&item.markup)))
            }
            Block::Code { body, .. } => out.extend(body.split('\n').map(str::to_string)),
            Block::Table { head, rows } => {
                out.extend(head.iter().map(plain));
                out.extend(rows.iter().flatten().map(plain));
            }
            Block::Rule => {}
        }
    }
    out
}

/// The blocks a turn shows now: its opening while folded, the whole message otherwise.
fn shown_blocks<'a>(thread: &Thread, view: &'a View) -> &'a [Block] {
    if !view.folded.is_empty() && !thread.unfolded.contains(&view.id) {
        &view.folded
    } else {
        &view.blocks
    }
}

/// The whole text of a turn's code block, by its index among the blocks it shows; a table
/// copies as tab-separated rows, which a spreadsheet pastes into cells.
fn code_body(thread: &Thread, turn: TurnId, block: usize) -> Option<String> {
    let view = thread.turns.get(thread.index_of(turn)?)?;
    [shown_blocks(thread, view), &view.blocks].into_iter().find_map(|blocks| {
        match blocks.get(block) {
            Some(Block::Code { body, .. }) => Some(body.clone()),
            Some(Block::Table { head, rows }) => Some(table_text(head, rows)),
            _ => None,
        }
    })
}

/// A table's cells as plain text, a tab between cells and a line per row.
fn table_text(head: &[String], rows: &[Vec<String>]) -> String {
    let plain = |cell: &String| -> String {
        markup::pieces(cell).into_iter().map(|piece| piece.text).collect::<String>()
    };
    std::iter::once(head)
        .chain(rows.iter().map(Vec::as_slice))
        .map(|cells| cells.iter().map(plain).collect::<Vec<_>>().join("\t"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The plain text of one selectable line.
fn line_text(thread: &Thread, key: LineKey) -> Option<String> {
    let view = &thread.turns[thread.index_of(key.0)?];
    block_lines(shown_blocks(thread, view)).into_iter().nth(key.1 as usize)
}

/// What a selection covers as plain text: lines joined by a line break, turns by a blank
/// line, code as written.
fn selected_text(thread: &Thread, selection: Selection) -> String {
    let (start, end) = selection.ordered();
    let mut turns: Vec<String> = Vec::new();
    for view in &thread.turns {
        if view.id < start.0.0 || view.id > end.0.0 || view.harness.is_some() {
            continue;
        }
        let mut lines = Vec::new();
        for (at, line) in block_lines(shown_blocks(thread, view)).into_iter().enumerate() {
            if let Some((from, to)) = selection.within((view.id, at as u32), line.len())
                && line.is_char_boundary(from)
                && line.is_char_boundary(to)
            {
                lines.push(line[from..to].replace(markup::CHIP_JOIN, ""));
            }
        }
        if !lines.is_empty() {
            turns.push(lines.join("\n"));
        }
    }
    turns.join("\n\n")
}

/// The lines around a path's target, read off the UI thread.
pub(super) fn hover_lines(written: &str, cwd: &Path) -> HoverBody {
    let (_, line, _) = hangar_core::links::location(written.trim());
    let path = media::resolve(written, cwd);
    let Ok(said) = std::fs::read_to_string(&path) else {
        return HoverBody::Missing(path.display().to_string());
    };
    let first = line.map_or(1, |l| l.saturating_sub(HOVER_AROUND).max(1));
    let count = if line.is_some() { HOVER_AROUND * 2 + 1 } else { HOVER_AROUND * 2 };
    let lines = said.lines().skip(first as usize - 1).take(count as usize).map(str::to_string);
    HoverBody::Lines { path, first, target: line, lines: lines.collect() }
}

/// A link's popover: a path's lines with the target lit, or the address.
fn hover_view<'a>(hover: &Hover, p: &'a Palette) -> Element<'a, Message> {
    let body: Element<'a, Message> = match &hover.body {
        None => text("Leyendo…").size(11).color(color(p.text.tertiary)).into(),
        Some(HoverBody::Address(address)) => text(address.clone()).size(12).into(),
        Some(HoverBody::Missing(path)) => {
            text(format!("{path} no existe")).size(12).color(color(p.text.tertiary)).into()
        }
        Some(HoverBody::Unknown(said)) => {
            text(said.clone()).size(12).color(color(p.text.tertiary)).into()
        }
        Some(HoverBody::Symbol(found)) => {
            let mut shown = column![].spacing(4);
            if let Some(signature) = &found.signature {
                shown = shown.push(text(clip(signature, 400)).font(MONO).size(12));
            }
            let place = format!("{}:{} · clic para ir", found.path.display(), found.line);
            shown = shown.push(text(place).size(11).font(UI_MEDIUM).color(color(p.text.secondary)));
            shown.push(numbered(found.first, Some(found.line), &found.lines, p)).into()
        }
        Some(HoverBody::Lines { path, first, target, lines }) => column![
            text(path.display().to_string())
                .size(11)
                .font(UI_MEDIUM)
                .color(color(p.text.secondary)),
            numbered(*first, *target, lines, p)
        ]
        .spacing(1)
        .into(),
    };
    container(body)
        .padding([8, 10])
        .max_width(560)
        .clip(true)
        .style(move |_| container::Style {
            background: fill(color(p.bg.elevated)),
            border: Border { color: color(p.border.default), width: 1.0, radius: 6.0.into() },
            ..container::Style::default()
        })
        .into()
}

/// Lines of a file numbered from `first`, the `target` line lit.
fn numbered<'a>(
    first: u32,
    target: Option<u32>,
    lines: &[String],
    p: &'a Palette,
) -> Element<'a, Message> {
    let mut shown = column![].spacing(1);
    for (n, said) in lines.iter().enumerate() {
        {
            let number = first + n as u32;
            let lit = Some(number) == target;
            let row_ = row![
                container(
                    text(number.to_string()).font(MONO).size(11).color(color(p.text.tertiary))
                )
                .width(36)
                .align_right(36),
                text(said.clone()).font(MONO).size(11.5).wrapping(text::Wrapping::None),
            ]
            .spacing(8);
            shown =
                shown.push(container(row_).width(Length::Fill).style(move |_| container::Style {
                    background: lit.then(|| {
                        iced::Background::Color(Color { a: 0.18, ..color(p.accent.default) })
                    }),
                    ..container::Style::default()
                }));
        }
    }
    shown.into()
}

fn panel_box(p: &Palette) -> container::Style {
    container::Style {
        background: fill(color(p.bg.panel)),
        border: Border { color: color(p.border.default), width: 1.0, radius: 6.0.into() },
        ..container::Style::default()
    }
}

fn ghost(p: &Palette, status: button::Status) -> button::Style {
    controls::ghost(p, status)
}

fn secondary(p: &Palette, status: button::Status) -> button::Style {
    controls::secondary(p, status)
}

/// "Rechazar": a quiet button whose words say it refuses.
/// Where a session's set-aside drafts are kept.
fn stash_file(dir: &Path, session: &str) -> PathBuf {
    dir.join("hangar-next").join("chat-stash").join(format!("{session}.json"))
}

/// Reads a session's drafts the first time they are needed.
fn load_stash(chat: &mut ChatSession, dir: &Path, session: &str) {
    if chat.stash_loaded {
        return;
    }
    chat.stash_loaded = true;
    let read = std::fs::read_to_string(stash_file(dir, session)).ok();
    let kept: Vec<String> = read.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    // Drafts set aside before they were read stay after the kept ones.
    let mut all = kept;
    all.append(&mut chat.stash);
    chat.stash = all;
}

/// Writes a session's drafts off the window's thread.
fn save_stash(stash: &[String], dir: &Path, session: &str) {
    let file = stash_file(dir, session);
    let Ok(said) = serde_json::to_string(stash) else { return };
    std::thread::spawn(move || {
        if let Some(parent) = file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&file, said) {
            eprintln!("hangar-next: could not keep the chat drafts: {e}");
        }
    });
}

/// Where the newest turn seen of a conversation is kept, by its Claude Code id.
fn seen_file(dir: &Path, claude: &str) -> PathBuf {
    dir.join("hangar-next").join("chat-seen").join(claude)
}

fn danger_soft(p: &Palette, status: button::Status) -> button::Style {
    controls::danger_soft(p, status)
}

/// The marks of the sites whose links are named, drawn in their brand color.
fn site_mark(site: Site) -> (&'static iced::widget::svg::Handle, Color) {
    use iced::widget::svg::Handle;
    use std::sync::LazyLock;
    static GITHUB: LazyLock<Handle> = LazyLock::new(|| {
        Handle::from_memory(&include_bytes!("../../assets/brands/github.svg")[..])
    });
    static LINEAR: LazyLock<Handle> = LazyLock::new(|| {
        Handle::from_memory(&include_bytes!("../../assets/brands/linear.svg")[..])
    });
    static JIRA: LazyLock<Handle> =
        LazyLock::new(|| Handle::from_memory(&include_bytes!("../../assets/brands/jira.svg")[..]));
    static CLICKUP: LazyLock<Handle> = LazyLock::new(|| {
        Handle::from_memory(&include_bytes!("../../assets/brands/clickup.svg")[..])
    });
    let rgb = |r, g, b| Color::from_rgb8(r, g, b);
    match site {
        Site::GitHub => (&GITHUB, Color::from_rgb8(0xE6, 0xED, 0xF3)),
        Site::Linear => (&LINEAR, rgb(0x5E, 0x6A, 0xD2)),
        Site::Jira => (&JIRA, rgb(0x26, 0x84, 0xFF)),
        Site::ClickUp => (&CLICKUP, rgb(0x7B, 0x68, 0xEE)),
    }
}

/// A link as a chip he can click: a known site's mark and what it points to, or a globe and
/// the address's host.
pub(super) fn link_chip<'a>(url: &str, p: &'a Palette) -> Element<'a, Message> {
    let (mark, label): (Element<'a, Message>, String) = match links::known(url) {
        Some(known) => {
            let (handle, tint) = site_mark(known.site);
            let tint = if known.site == Site::GitHub { color(p.text.primary) } else { tint };
            let mark = iced::widget::svg(handle.clone())
                .width(14)
                .height(14)
                .style(move |_, _| iced::widget::svg::Style { color: Some(tint) });
            let label = match known.kind {
                "" => known.label,
                kind => format!("{kind} {}", known.label),
            };
            (mark.into(), label)
        }
        None => {
            let host = url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or(url);
            (
                icons::icon(Icon::Globe, icons::SMALL, color(p.text.secondary)).into(),
                host.to_string(),
            )
        }
    };
    let chip = button(
        row![mark, text(label).size(12).wrapping(text::Wrapping::None)]
            .spacing(6)
            .align_y(iced::Alignment::Center),
    )
    .padding([3, 8])
    .on_press(Message::OpenUrl(url.to_string()))
    .style(move |_, status| secondary(p, status));
    hover_tip(chip, tip_box_owned(url.to_string(), p), tooltip::Position::Top).into()
}

/// The chips of the known links in a text, or nothing.
/// The artifacts a turn's Artifact tool calls published or read, once each, canonical: not
/// the templates a `quickstart` names nor the account's list.
pub(super) fn turn_artifacts(steps: &[hangar_core::chat::Step]) -> Vec<String> {
    use hangar_core::session_links::{self, Kind};
    let mut found: Vec<String> = Vec::new();
    for step in steps {
        let hangar_core::chat::Step::Tool(tool) = step else { continue };
        let listing = ["\"quickstart\"", "\"list\""].iter().any(|a| tool.input.contains(a));
        if !tool.name.contains("Artifact") || listing || tool.failed {
            continue;
        }
        let url = session_links::extract(&tool.result)
            .into_iter()
            .filter_map(|u| session_links::parse(&u))
            .find(|l| l.kind == Kind::Artifact)
            .map(|l| l.canonical);
        if let Some(url) = url.filter(|u| !found.contains(u)) {
            found.push(url);
        }
    }
    found
}

/// A chip for an artifact: its title, or "Artifact", opening it in Hangar's viewer.
fn artifact_chip<'a>(
    id: &str,
    url: &str,
    title: Option<String>,
    p: &'a Palette,
) -> Element<'a, Message> {
    let label = title.unwrap_or_else(|| "Artifact".to_string());
    let open = to_app(ChatMsg::Link(id.to_string(), url.to_string()));
    button(
        row![
            text("◆").font(crate::terminal_view::SYMBOLS).size(12).color(color(p.accent.default)),
            text(label).size(12).wrapping(text::Wrapping::None)
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    )
    .padding([3, 8])
    .on_press(open)
    .style(move |_, status| secondary(p, status))
    .into()
}

pub(super) fn known_link_chips<'a>(said: &str, p: &'a Palette) -> Option<Element<'a, Message>> {
    let found: Vec<String> =
        links::urls(said).into_iter().filter(|url| links::known(url).is_some()).collect();
    if found.is_empty() {
        return None;
    }
    let mut chips = row![].spacing(6).align_y(iced::Alignment::Center);
    for url in found {
        chips = chips.push(link_chip(&url, p));
    }
    Some(chips.wrap().into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn dictated_words_follow_what_was_there_with_one_space() {
        assert_eq!(super::join_words("", "hola"), "hola");
        assert_eq!(super::join_words("ya escrito  ", "hola"), "ya escrito hola");
        assert_eq!(super::Spoken::Terminal("a".into()).place(), "a la terminal, sin enviar");
    }

    use super::*;

    #[test]
    fn a_code_chip_leaves_the_space_before_it_visible_and_its_text_as_written() {
        let p = crate::tokens::Tokens::bundled().expect("the bundled tokens load").theme.dark;
        let piece = Piece { text: "cargo clippy".into(), code: true, ..Piece::default() };
        let chip = styled(piece, super::super::UI, 15.0, &p);
        assert_eq!(
            chip.text, "\u{2060}cargo clippy\u{2060}",
            "the chip is held in its word by joiners the selection also counts"
        );
        assert_eq!(chip.text.replace(markup::CHIP_JOIN, ""), "cargo clippy", "as written");
        let pad = chip.padding;
        assert!(pad.left <= 1.0 && pad.right <= 1.0, "the background stays off the space");
    }

    #[test]
    fn decoded_pictures_are_capped_and_the_least_recently_drawn_go_first() {
        let key = |n: u64| (PathBuf::from("s.jsonl"), n, 0, 10);
        let ready = || Picture::Ready(image::Handle::from_rgba(1, 1, vec![0, 0, 0, 255]));
        let mut cache = PictureCache::default();
        cache.insert(key(0), ready());
        cache.insert(key(1), Picture::Loading);
        for n in 2..(PICTURES_KEPT as u64 + 10) {
            cache.insert(key(n), ready());
            // The first picture is drawn on every frame, so it stays.
            assert!(cache.get(&key(0)).is_some());
        }
        assert_eq!(cache.len(), PICTURES_KEPT);
        assert!(cache.contains_key(&key(0)), "the one in use stays");
        assert!(cache.contains_key(&key(1)), "one still loading keeps its place");
        assert!(!cache.contains_key(&key(2)), "the oldest unused one went");
    }

    #[test]
    fn a_tool_links_the_file_its_arguments_name() {
        assert_eq!(tool_path("{\n  \"file_path\": \"src/a.rs\"\n}").as_deref(), Some("src/a.rs"));
        assert_eq!(tool_path("{\"command\": \"ls\"}"), None);
        assert_eq!(tool_path("{\"file_path\": \"src/a"), None, "clipped arguments link nothing");
    }

    #[test]
    fn a_table_copies_as_tab_separated_plain_text() {
        let head = vec!["<b>Archivo</b>".to_string(), "Líneas".to_string()];
        let rows = vec![vec!["<tt>a.rs</tt>".to_string(), "12".to_string()]];
        assert_eq!(super::table_text(&head, &rows), "Archivo\tLíneas\na.rs\t12");
    }

    #[test]
    fn long_text_is_clipped_on_a_character_boundary() {
        assert_eq!(clip("ñandú", 3), "ñan…");
        assert_eq!(clip("hola", 10), "hola");
        assert_eq!(first_line("\n  primera\nsegunda"), "primera");
    }
}
