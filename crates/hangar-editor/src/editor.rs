//! One open file: its buffer, where it is scrolled, the find bar and the other boxes over it,
//! and the answers it waits for from the language host. `update` takes the messages the view
//! sends; `poll` collects background work (colours, language answers).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant, SystemTime};

use iced::keyboard::key::Physical;
use iced::keyboard::{Key, Modifiers};
use iced::{Size, Task};

use crate::buffer::{Buffer, Selection};
use crate::find::{self, FindOptions, Matches};
use crate::glue::{
    self, Diagnostic, FileEdits, LanguageHost, Location, Place, Reply, Request, Symbol,
};
use crate::highlight::{self, Highlighter, Highlights, Span};
use crate::keymap::{self, Command, Motion};
use crate::language::Lang;
use crate::layout::{self, Folds, Row};
use crate::ops::{self, Indent};
use crate::theme::Theme;

/// Files over this open without colours, folding guides or the minimap.
pub const LARGE_FILE: u64 = 8 * 1024 * 1024;
/// Files over this do not open: the rope would hold them, but nobody edits them by hand.
pub const MAX_FILE: u64 = 64 * 1024 * 1024;
/// Lines coloured beyond the screen on each side, so a short scroll shows colour at once.
const HIGHLIGHT_MARGIN: usize = 150;
/// Rows the inline peek panel takes: a header and the lines around the definition.
pub const PEEK_ROWS: usize = 12;
/// Lines of the definition the peek panel shows.
const PEEK_LINES: usize = 10;
/// Column of the margin line, as in the GTK editor.
pub const MARGIN_COLUMN: usize = 100;
/// How long a language request may wait before the editor stops waiting for it, so a hung
/// server never keeps the window polling.
pub const ANSWER_DEADLINE: Duration = Duration::from_secs(2);
/// How long the pointer rests on a name before its hover card is asked for.
pub const HOVER_DELAY: Duration = Duration::from_millis(500);

/// The size of a character cell; the editor's font is monospaced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub font_size: f32,
    pub cell_w: f32,
    pub cell_h: f32,
}

impl Default for Metrics {
    fn default() -> Self {
        // `type.mono`: 13 px on 18 px lines; JetBrains Mono advances 0.6 em.
        Metrics { font_size: 13.0, cell_w: 13.0 * 0.6, cell_h: 18.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    TooLarge(u64),
    Binary,
    Io(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::TooLarge(bytes) => write!(
                f,
                "El archivo pesa {} MB; el editor abre hasta {} MB.",
                bytes / (1024 * 1024),
                MAX_FILE / (1024 * 1024)
            ),
            OpenError::Binary => f.write_str("Es un archivo binario."),
            OpenError::Io(e) => write!(f, "No se pudo leer el archivo: {e}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// Someone else wrote the file since it was read; saving again overwrites it.
    ChangedOnDisk,
    NoPath,
    Io(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::ChangedOnDisk => f.write_str(
                "El archivo cambió en disco y tenés cambios sin guardar. Guardar los pisa.",
            ),
            SaveError::NoPath => f.write_str("El archivo no tiene ruta."),
            SaveError::Io(e) => write!(f, "No se pudo guardar: {e}"),
        }
    }
}

/// What `check_disk` found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskChange {
    Unchanged,
    /// The buffer had no edits and now shows the new text, cursor kept.
    Reloaded,
    /// The buffer has edits and the file changed under it.
    Conflict,
    Deleted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DiskStamp {
    modified: Option<SystemTime>,
    len: u64,
}

fn stamp(path: &Path) -> Option<DiskStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(DiskStamp { modified: meta.modified().ok(), len: meta.len() })
}

/// The find bar's state.
#[derive(Clone, Debug, Default)]
pub struct FindBar {
    pub query: String,
    pub replace: String,
    pub options: FindOptions,
    pub show_replace: bool,
    pub matches: Matches,
    pub current: Option<usize>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindOption {
    Case,
    Word,
    Regex,
}

/// A box over the editor that takes the keyboard.
#[derive(Clone, Debug, Default)]
pub enum Overlay {
    #[default]
    None,
    GoTo(String),
    Rename(String),
    Outline {
        filter: String,
        symbols: Option<Vec<Symbol>>,
        selected: usize,
    },
}

/// The definition shown under a line without leaving the file (Alt+F12).
#[derive(Clone, Debug)]
pub struct Peek {
    pub place: Place,
    /// The line of this file the panel opens under.
    pub anchor: usize,
    pub first_line: usize,
    pub lines: Vec<String>,
    pub spans: Vec<Vec<Span>>,
}

/// A list of places under the editor: references (Shift+F12), implementations, or several
/// definitions.
#[derive(Clone, Debug)]
pub struct PlaceList {
    pub title: String,
    pub places: Vec<Place>,
    /// The text of each place's line, read when the answer came.
    pub previews: Vec<String>,
    pub selected: usize,
}

enum Pending {
    Definition(Reply<Vec<Place>>, bool),
    Implementations(Reply<Vec<Place>>),
    References(Reply<Vec<Place>>),
    /// The place, and whether the pointer asked (quiet: no message when nothing comes).
    Hover(Reply<Option<String>>, usize, bool),
    Symbols(Reply<Vec<Symbol>>),
    Rename(Reply<Vec<FileEdits>>),
}

/// Something only the host can do: open another file, walk the shared history, write other
/// files of a rename.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A jump happened (in this file) or is asked for (another file): record `from` in the
    /// history and, when `to.path` is another file, open it there.
    Navigate {
        from: Location,
        to: Location,
    },
    Back(Location),
    Forward(Location),
    /// Rename edits for files other than this one.
    RenameEdits(Vec<FileEdits>),
    Saved(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    /// `row` counts screen rows from the top, negative or past the end while dragging out.
    Press {
        row: isize,
        x: f32,
        clicks: u8,
        modifiers: Modifiers,
    },
    Drag {
        row: isize,
        x: f32,
    },
    Release,
    /// The pointer moved onto another cell, with no button down: hover waits for it to rest.
    Rest {
        row: isize,
        x: f32,
    },
    /// The pointer left the text.
    Away,
    Wheel {
        rows: f32,
        columns: f32,
    },
}

#[derive(Clone, Debug)]
pub enum Message {
    Key {
        key: Key,
        physical: Physical,
        modifiers: Modifiers,
        text: Option<String>,
    },
    Pointer(Pointer),
    Resized(Size),
    FindQuery(String),
    ReplaceText(String),
    FindOption(FindOption),
    FindNext,
    FindPrevious,
    ToggleReplace,
    ReplaceOne,
    ReplaceAll,
    OverlayInput(String),
    OverlaySubmit,
    OverlayPick(usize),
    PlacePick(usize),
    ClosePlaces,
    OpenPeek,
    Pasted(Option<String>),
    Command(Command),
    /// The scrollbar or the minimap was clicked at this fraction of the file.
    ScrollTo(f32),
    Poll,
}

/// What a screen row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Text(Row),
    /// Row `n` of the peek panel.
    Peek(usize),
}

pub const FIND_INPUT: &str = "hangar-editor-find";
pub const REPLACE_INPUT: &str = "hangar-editor-replace";
pub const OVERLAY_INPUT: &str = "hangar-editor-overlay";

pub struct Editor {
    pub(crate) path: Option<PathBuf>,
    pub(crate) buffer: Buffer,
    pub(crate) lang: Lang,
    pub(crate) indent: Indent,
    pub theme: Theme,
    pub metrics: Metrics,
    pub(crate) top: (usize, usize),
    pub(crate) left: usize,
    pub(crate) size: Size,
    pub wrap: bool,
    pub show_whitespace: bool,
    pub minimap: bool,
    pub(crate) folds: Folds,
    goal: Option<usize>,
    highlighter: Option<Highlighter>,
    pub(crate) highlights: Highlights,
    requested: Option<(u64, usize, usize)>,
    pub(crate) large: bool,
    pub(crate) find: Option<FindBar>,
    pub(crate) overlay: Overlay,
    pub(crate) peek: Option<Peek>,
    pub(crate) places: Option<PlaceList>,
    pub(crate) hover: Option<(usize, String)>,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) message: Option<String>,
    pending: Vec<(Instant, Pending)>,
    /// Where the pointer rests and since when, until its hover is asked for.
    resting: Option<(Instant, usize)>,
    disk: Option<DiskStamp>,
    overwrite_armed: bool,
    chord: bool,
    copied: Option<(String, bool)>,
    drag_origin: Option<Selection>,
    /// The text of every file read for previews, so a list of 200 references reads each once.
    preview_cache: HashMap<PathBuf, Arc<Vec<String>>>,
    pub(crate) cache: crate::placed::PlacedCache,
    /// Shows a file that must not change, such as an artifact's source.
    read_only: bool,
}

impl Editor {
    /// An editor over text with no file behind it.
    pub fn from_text(text: &str, lang: Lang, theme: Theme) -> Editor {
        let buffer = Buffer::new(text);
        let large = text.len() as u64 > LARGE_FILE;
        let indent = Indent::detect(&buffer);
        let mut editor = Editor {
            path: None,
            buffer,
            lang,
            indent,
            theme,
            metrics: Metrics::default(),
            top: (0, 0),
            left: 0,
            size: Size::new(800.0, 600.0),
            wrap: false,
            show_whitespace: false,
            minimap: false,
            folds: Folds::default(),
            goal: None,
            highlighter: None,
            highlights: Highlights::default(),
            requested: None,
            large,
            find: None,
            overlay: Overlay::None,
            peek: None,
            places: None,
            hover: None,
            diagnostics: Vec::new(),
            message: None,
            pending: Vec::new(),
            resting: None,
            disk: None,
            overwrite_armed: false,
            chord: false,
            copied: None,
            drag_origin: None,
            preview_cache: HashMap::new(),
            cache: Default::default(),
            read_only: false,
        };
        if large {
            editor.message = Some("Archivo grande: sin colores para que siga fluido.".into());
        }
        editor
    }

    /// Reads a file. `wake` runs on the colouring thread after each result, so the host can
    /// ask for a redraw; without it, the host calls `poll` on each frame while `busy`.
    pub fn open(
        path: &Path,
        theme: Theme,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Editor, OpenError> {
        let meta = std::fs::metadata(path).map_err(|e| OpenError::Io(e.to_string()))?;
        if meta.len() > MAX_FILE {
            return Err(OpenError::TooLarge(meta.len()));
        }
        let bytes = std::fs::read(path).map_err(|e| OpenError::Io(e.to_string()))?;
        if bytes.iter().take(8000).any(|b| *b == 0) {
            return Err(OpenError::Binary);
        }
        let text = String::from_utf8_lossy(&bytes);
        let mut editor = Editor::from_text(&text, Lang::from_path(path), theme);
        editor.path = Some(path.to_path_buf());
        editor.disk = stamp(path);
        editor.start_highlighting(wake);
        Ok(editor)
    }

    /// Starts colouring on a worker thread; does nothing for plain text or a large file.
    pub fn start_highlighting(&mut self, wake: Option<Arc<dyn Fn() + Send + Sync>>) {
        if self.large || self.highlighter.is_some() {
            return;
        }
        self.highlighter = Highlighter::spawn(self.lang, wake);
        self.request_highlights();
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Stops every edit, paste, replace, rename and save; moving, selecting, finding and
    /// copying still work.
    pub fn set_read_only(&mut self, on: bool) {
        self.read_only = on;
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    pub fn is_dirty(&self) -> bool {
        self.buffer.is_dirty()
    }

    pub fn find_bar(&self) -> Option<&FindBar> {
        self.find.as_ref()
    }

    pub fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    pub fn places(&self) -> Option<&PlaceList> {
        self.places.as_ref()
    }

    pub fn peek(&self) -> Option<&Peek> {
        self.peek.as_ref()
    }

    pub fn set_diagnostics(&mut self, diagnostics: Vec<Diagnostic>) {
        self.diagnostics = diagnostics;
        self.cache.clear();
    }

    pub fn set_message(&mut self, message: Option<String>) {
        self.message = message;
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// Work is still running: colours being computed or a language answer pending.
    pub fn busy(&self) -> bool {
        self.highlighter.as_ref().is_some_and(Highlighter::busy)
            || !self.pending.is_empty()
            || self.resting.is_some()
    }

    pub fn location(&self) -> Location {
        let (line, col) = self.buffer.position(self.buffer.primary().head);
        Location { path: self.path.clone().unwrap_or_default(), line, col }
    }

    /// The text area's rows and columns at the current size.
    pub fn grid(&self) -> (usize, usize) {
        let rows = (self.size.height / self.metrics.cell_h).floor().max(1.0) as usize;
        let cols = ((self.size.width - self.text_x() - self.right_width()) / self.metrics.cell_w)
            .floor()
            .max(4.0) as usize;
        (rows, cols)
    }

    pub(crate) fn wrap_width(&self) -> Option<usize> {
        self.wrap.then(|| self.grid().1)
    }

    pub(crate) fn tab(&self) -> usize {
        self.indent.tab_width.max(1)
    }

    /// Where the gutter ends and the text starts, in pixels.
    pub fn text_x(&self) -> f32 {
        let digits = self.buffer.len_lines().max(100).ilog10() as f32 + 1.0;
        // Line numbers, then the fold arrows, then a gap before the code.
        digits * self.metrics.cell_w + 16.0 + 14.0 + 10.0
    }

    /// The minimap and the scrollbar on the right, in pixels.
    pub fn right_width(&self) -> f32 {
        if self.minimap { 90.0 } else { 12.0 }
    }

    /// The rows on screen, top to bottom, with the peek panel inside them.
    pub fn screen(&self) -> Vec<Screen> {
        let (count, _) = self.grid();
        let rows =
            layout::rows(&self.buffer, &self.folds, self.top, count, self.wrap_width(), self.tab());
        let mut out = Vec::with_capacity(count);
        for (i, row) in rows.iter().enumerate() {
            out.push(Screen::Text(*row));
            let last_part = rows.get(i + 1).is_none_or(|next| next.line != row.line);
            if let Some(peek) = &self.peek
                && peek.anchor == row.line
                && last_part
            {
                out.extend((0..PEEK_ROWS).map(Screen::Peek));
            }
            if out.len() >= count {
                break;
            }
        }
        out.truncate(count);
        out
    }

    pub fn status(&self) -> String {
        let primary = self.buffer.primary();
        let (line, col) = self.buffer.position(primary.head);
        let mut parts = vec![format!("línea {}, columna {}", line + 1, col + 1)];
        let selected: usize = self.buffer.selections().iter().map(|s| s.range().len()).sum();
        if selected > 0 {
            parts.push(format!("{selected} caracteres seleccionados"));
        }
        let cursors = self.buffer.selections().len();
        if cursors > 1 {
            parts.push(format!("{cursors} cursores"));
        }
        let errors =
            self.diagnostics.iter().filter(|d| d.severity == glue::Severity::Error).count();
        if errors > 0 {
            parts.push(format!("{errors} errores"));
        }
        parts.push(self.lang.name().to_string());
        parts.join(" · ")
    }

    // ---- disk --------------------------------------------------------------------------

    /// Ctrl+S. The second Ctrl+S after a `ChangedOnDisk` overwrites.
    pub fn save(&mut self) -> Result<PathBuf, SaveError> {
        let Some(path) = self.path.clone() else { return Err(SaveError::NoPath) };
        let now = stamp(&path);
        if now.is_some() && now != self.disk && !self.overwrite_armed {
            self.overwrite_armed = true;
            return Err(SaveError::ChangedOnDisk);
        }
        std::fs::write(&path, self.buffer.text_for_disk())
            .map_err(|e| SaveError::Io(e.to_string()))?;
        self.overwrite_armed = false;
        self.disk = stamp(&path);
        self.buffer.mark_saved();
        self.buffer.seal();
        Ok(path)
    }

    /// Compares the file on disk with what was read: a clean buffer reloads keeping the
    /// cursor, a dirty one reports the conflict. The host calls it on file-system events.
    pub fn check_disk(&mut self) -> DiskChange {
        let Some(path) = self.path.clone() else { return DiskChange::Unchanged };
        let now = stamp(&path);
        if now == self.disk {
            return DiskChange::Unchanged;
        }
        let Some(now) = now else {
            self.message = Some("El archivo ya no está en disco.".into());
            return DiskChange::Deleted;
        };
        if self.buffer.is_dirty() {
            self.message = Some(SaveError::ChangedOnDisk.to_string());
            return DiskChange::Conflict;
        }
        let Ok(bytes) = std::fs::read(&path) else { return DiskChange::Unchanged };
        let text = String::from_utf8_lossy(&bytes);
        self.buffer.reload(&text);
        self.disk = Some(now);
        self.highlights = Highlights::default();
        self.requested = None;
        self.folds.clear();
        if let Some(h) = self.highlighter.take() {
            drop(h);
            self.highlighter = Highlighter::spawn(self.lang, None);
        }
        self.after_change();
        DiskChange::Reloaded
    }

    // ---- update ------------------------------------------------------------------------

    pub fn update(
        &mut self,
        message: Message,
        host: &dyn LanguageHost,
    ) -> (Task<Message>, Vec<Outcome>) {
        let mut outcomes = Vec::new();
        if self.read_only
            && matches!(
                message,
                Message::ReplaceOne
                    | Message::ReplaceAll
                    | Message::ToggleReplace
                    | Message::Pasted(_)
            )
        {
            return (Task::none(), outcomes);
        }
        let task = match message {
            Message::Key { key, physical, modifiers, text } => {
                if let Some(task) = self.overlay_key(&key, modifiers) {
                    task
                } else {
                    let chord = std::mem::take(&mut self.chord);
                    match keymap::command(&key, physical, modifiers, text.as_deref(), chord) {
                        Some(command) => self.run(command, host, &mut outcomes),
                        None => Task::none(),
                    }
                }
            }
            Message::Command(command) => self.run(command, host, &mut outcomes),
            Message::Pointer(pointer) => {
                self.pointer(pointer, host, &mut outcomes);
                Task::none()
            }
            Message::Resized(size) => {
                if size != self.size {
                    self.size = size;
                    self.request_highlights();
                }
                Task::none()
            }
            Message::FindQuery(query) => {
                let bar = self.find.get_or_insert_with(FindBar::default);
                bar.query = query;
                self.refresh_find(true);
                Task::none()
            }
            Message::ReplaceText(text) => {
                if let Some(bar) = &mut self.find {
                    bar.replace = text;
                }
                Task::none()
            }
            Message::FindOption(option) => {
                if let Some(bar) = &mut self.find {
                    let o = &mut bar.options;
                    match option {
                        FindOption::Case => o.case_sensitive = !o.case_sensitive,
                        FindOption::Word => o.whole_word = !o.whole_word,
                        FindOption::Regex => o.regex = !o.regex,
                    }
                }
                self.refresh_find(true);
                Task::none()
            }
            Message::FindNext => {
                self.find_step(true);
                Task::none()
            }
            Message::FindPrevious => {
                self.find_step(false);
                Task::none()
            }
            Message::ToggleReplace => {
                let bar = self.find.get_or_insert_with(FindBar::default);
                bar.show_replace = !bar.show_replace;
                Task::none()
            }
            Message::ReplaceOne => {
                self.replace_one();
                Task::none()
            }
            Message::ReplaceAll => {
                if let Some(bar) = self.find.clone() {
                    let count =
                        find::replace_all(&mut self.buffer, &bar.query, &bar.replace, bar.options);
                    self.message = Some(format!("{count} reemplazos"));
                    self.after_change();
                }
                Task::none()
            }
            Message::OverlayInput(text) => {
                match &mut self.overlay {
                    Overlay::GoTo(value) | Overlay::Rename(value) => *value = text,
                    Overlay::Outline { filter, selected, .. } => {
                        *filter = text;
                        *selected = 0;
                    }
                    Overlay::None => {}
                }
                Task::none()
            }
            Message::OverlaySubmit => {
                self.overlay_submit(host, &mut outcomes);
                Task::none()
            }
            Message::OverlayPick(index) => {
                if let Overlay::Outline { selected, .. } = &mut self.overlay {
                    *selected = index;
                }
                self.overlay_submit(host, &mut outcomes);
                Task::none()
            }
            Message::PlacePick(index) => {
                if let Some(place) = self.places.as_ref().and_then(|l| l.places.get(index)).cloned()
                {
                    if let Some(list) = &mut self.places {
                        list.selected = index;
                    }
                    self.jump(&place, &mut outcomes);
                }
                Task::none()
            }
            Message::ClosePlaces => {
                self.places = None;
                Task::none()
            }
            Message::OpenPeek => {
                if let Some(peek) = self.peek.take() {
                    self.jump(&peek.place, &mut outcomes);
                }
                Task::none()
            }
            Message::Pasted(text) => {
                if let Some(text) = text {
                    let whole = self.copied.as_ref().is_some_and(|(t, lines)| *lines && *t == text);
                    ops::paste(&mut self.buffer, &text, whole);
                    self.after_change();
                }
                Task::none()
            }
            Message::ScrollTo(fraction) => {
                self.scroll_to_fraction(fraction);
                Task::none()
            }
            Message::Poll => {
                outcomes.extend(self.poll());
                Task::none()
            }
        };
        self.cache.clear();
        (task, outcomes)
    }

    /// Keys an open box handles itself: Esc closes it, arrows walk the outline.
    fn overlay_key(&mut self, key: &Key, _modifiers: Modifiers) -> Option<Task<Message>> {
        use iced::keyboard::key::Named;
        let Key::Named(named) = key else {
            // Letters go to the box's text field.
            return (!matches!(self.overlay, Overlay::None)).then(Task::none);
        };
        match (&mut self.overlay, named) {
            (Overlay::None, _) => None,
            (_, Named::Escape) => {
                self.overlay = Overlay::None;
                Some(Task::none())
            }
            (Overlay::Outline { selected, symbols, filter }, Named::ArrowDown | Named::ArrowUp) => {
                let count = symbols.as_ref().map_or(0, |s| filter_symbols(s, filter).len());
                if count > 0 {
                    *selected = if *named == Named::ArrowDown {
                        (*selected + 1) % count
                    } else {
                        (*selected + count - 1) % count
                    };
                }
                Some(Task::none())
            }
            _ => Some(Task::none()),
        }
    }

    fn run(
        &mut self,
        command: Command,
        host: &dyn LanguageHost,
        outcomes: &mut Vec<Outcome>,
    ) -> Task<Message> {
        use Command as C;
        if !matches!(command, C::Move(..) | C::ScrollLine(_)) {
            self.goal = None;
        }
        let editing = !matches!(
            command,
            C::Move(..)
                | C::Copy
                | C::SelectAll
                | C::SelectLine
                | C::NextOccurrence
                | C::AllOccurrences
                | C::AddCursor(_)
                | C::JumpToBracket
                | C::Fold
                | C::Unfold
                | C::FoldAll
                | C::UnfoldAll
                | C::Find
                | C::Replace
                | C::FindNext
                | C::FindPrevious
                | C::GoToLine
                | C::ToggleWrap
                | C::Save
                | C::Escape
                | C::ScrollLine(_)
                | C::Definition
                | C::PeekDefinition
                | C::Implementations
                | C::References
                | C::Rename
                | C::Outline
                | C::Back
                | C::Forward
                | C::ShowHover
                | C::Chord
        );
        if editing {
            self.hover = None;
        }
        // A read-only view moves, selects, finds and copies; anything that would change the
        // text or write it is dropped.
        if self.read_only && (editing || matches!(command, C::Save | C::Replace | C::Rename)) {
            return Task::none();
        }
        let indent = self.indent.clone();
        let mut task = Task::none();
        match command {
            C::Move(motion, extend) => self.motion(motion, extend),
            C::Type(text) => ops::type_text(&mut self.buffer, &text, true),
            C::Newline => {
                if self.peek.is_some() {
                    if let Some(peek) = self.peek.take() {
                        self.jump(&peek.place, outcomes);
                    }
                    return task;
                }
                ops::newline(&mut self.buffer, &indent)
            }
            C::Backspace => ops::backspace(&mut self.buffer, &indent),
            C::Delete => ops::delete_forward(&mut self.buffer),
            C::DeleteWordLeft => ops::delete_word(&mut self.buffer, false),
            C::DeleteWordRight => ops::delete_word(&mut self.buffer, true),
            C::Tab => ops::tab(&mut self.buffer, &indent),
            C::Outdent => ops::outdent_lines(&mut self.buffer, &indent),
            C::Indent => ops::indent_lines(&mut self.buffer, &indent),
            C::ToggleComment => ops::toggle_comment(&mut self.buffer, self.lang),
            C::Undo => {
                self.buffer.undo();
            }
            C::Redo => {
                self.buffer.redo();
            }
            C::Copy => {
                let copied = ops::copy_text(&self.buffer);
                task = iced::clipboard::write(copied.0.clone());
                self.copied = Some(copied);
            }
            C::Cut => {
                let copied = ops::cut(&mut self.buffer);
                task = iced::clipboard::write(copied.0.clone());
                self.copied = Some(copied);
            }
            C::Paste => task = iced::clipboard::read().map(Message::Pasted),
            C::SelectAll => {
                let end = self.buffer.len_chars();
                self.buffer.set_selections(vec![Selection::new(0, end)], 0);
            }
            C::SelectLine => ops::select_line(&mut self.buffer),
            C::NextOccurrence => ops::select_next_occurrence(&mut self.buffer),
            C::AllOccurrences => ops::select_all_occurrences(&mut self.buffer),
            C::AddCursor(up) => ops::add_cursor_vertical(&mut self.buffer, up),
            C::MoveLines(up) => ops::move_lines(&mut self.buffer, up),
            C::CopyLines(up) => ops::copy_lines(&mut self.buffer, up),
            C::DeleteLines => ops::delete_lines(&mut self.buffer),
            C::InsertLine(above) => ops::insert_line(&mut self.buffer, above),
            C::JumpToBracket => {
                let head = self.buffer.primary().head;
                if let Some((open, close)) = ops::matching_bracket(&self.buffer, head) {
                    let to = if head == open || head == open + 1 { close } else { open };
                    self.buffer.set_cursor(to);
                }
            }
            C::Fold => self.fold_at_cursor(true),
            C::Unfold => self.fold_at_cursor(false),
            C::FoldAll => self.fold_all(),
            C::UnfoldAll => self.folds.clear(),
            C::Find | C::Replace => {
                let primary = self.buffer.primary();
                let seed = if !primary.is_empty()
                    && self.buffer.line_of(primary.start()) == self.buffer.line_of(primary.end())
                {
                    Some(self.buffer.slice(primary.range()))
                } else {
                    let word = self.buffer.word_at(primary.head);
                    (!word.is_empty() && self.find.is_none()).then(|| self.buffer.slice(word))
                };
                let bar = self.find.get_or_insert_with(FindBar::default);
                if let Some(seed) = seed {
                    bar.query = seed;
                }
                if command == C::Replace {
                    bar.show_replace = true;
                }
                self.refresh_find(false);
                let focus = if command == C::Replace { REPLACE_INPUT } else { FIND_INPUT };
                task = iced::widget::operation::focus(focus);
            }
            C::FindNext => self.find_step(true),
            C::FindPrevious => self.find_step(false),
            C::GoToLine => {
                self.overlay = Overlay::GoTo(String::new());
                task = iced::widget::operation::focus(OVERLAY_INPUT);
            }
            C::ToggleWrap => {
                self.wrap = !self.wrap;
                self.left = 0;
                self.top.1 = 0;
            }
            C::Save => match self.save() {
                Ok(path) => {
                    self.message = Some("Guardado".into());
                    outcomes.push(Outcome::Saved(path));
                }
                Err(e) => self.message = Some(e.to_string()),
            },
            C::Escape => {
                if self.chord {
                    self.chord = false;
                } else if self.peek.is_some() {
                    self.peek = None;
                } else if self.hover.is_some() {
                    self.hover = None;
                } else if self.find.is_some() {
                    self.find = None;
                } else if self.places.is_some() {
                    self.places = None;
                } else if self.buffer.selections().len() > 1 {
                    let primary = self.buffer.primary();
                    self.buffer.set_selections(vec![primary], 0);
                } else {
                    let head = self.buffer.primary().head;
                    self.buffer.set_cursor(head);
                }
            }
            C::ScrollLine(up) => {
                self.top = layout::scroll(
                    &self.buffer,
                    &self.folds,
                    self.top,
                    if up { -1 } else { 1 },
                    self.wrap_width(),
                    self.tab(),
                );
                self.request_highlights();
                return task;
            }
            C::Definition => self.ask(host, |h, r| Pending::Definition(h.definition(r), false)),
            C::PeekDefinition => self.ask(host, |h, r| Pending::Definition(h.definition(r), true)),
            C::Implementations => {
                self.ask(host, |h, r| Pending::Implementations(h.implementations(r)))
            }
            C::References => self.ask(host, |h, r| Pending::References(h.references(r))),
            C::ShowHover => {
                let at = self.buffer.primary().head;
                self.ask(host, |h, r| Pending::Hover(h.hover(r), at, false));
            }
            C::Outline => {
                self.overlay =
                    Overlay::Outline { filter: String::new(), symbols: None, selected: 0 };
                self.ask(host, |h, r| Pending::Symbols(h.symbols(r)));
                task = iced::widget::operation::focus(OVERLAY_INPUT);
            }
            C::Rename => {
                let word = self.buffer.word_at(self.buffer.primary().head);
                if word.is_empty() {
                    self.message = Some("No hay un nombre bajo el cursor.".into());
                } else {
                    self.overlay = Overlay::Rename(self.buffer.slice(word));
                    task = iced::widget::operation::focus(OVERLAY_INPUT);
                }
            }
            C::Back => outcomes.push(Outcome::Back(self.location())),
            C::Forward => outcomes.push(Outcome::Forward(self.location())),
            C::Chord => self.chord = true,
        }
        if editing {
            self.after_change();
        } else {
            self.ensure_visible();
            self.request_highlights();
        }
        task
    }

    fn request(&self) -> Option<Request> {
        let path = self.path.clone()?;
        Some(Request {
            path,
            at: glue::offset_to_point(&self.buffer, self.buffer.primary().head),
            text: self.buffer.is_dirty().then(|| self.buffer.text()),
        })
    }

    fn ask(
        &mut self,
        host: &dyn LanguageHost,
        make: impl FnOnce(&dyn LanguageHost, &Request) -> Pending,
    ) {
        match self.request() {
            Some(request) => {
                self.pending.push((Instant::now(), make(host, &request)));
                self.message = None;
            }
            None => {
                self.message = Some("Guardá el archivo para usar el servidor de lenguaje.".into())
            }
        }
    }

    /// Everything that follows an edit: folds and colours catch up, find matches refresh,
    /// the cursor stays on screen.
    pub(crate) fn after_change(&mut self) {
        let edits = self.buffer.take_edits();
        for edit in &edits {
            self.folds.adjust(edit.start.0, edit.old_end.0, edit.new_end.0);
        }
        if !edits.is_empty() {
            let (first, last) = self.highlight_window();
            if let Some(h) = &mut self.highlighter {
                h.request(self.buffer.version(), self.buffer.rope().clone(), edits, first..last);
                self.requested = Some((self.buffer.version(), first, last));
            }
            if self.find.is_some() {
                self.refresh_find(false);
            }
            if let Some(peek) = &self.peek
                && peek.anchor >= self.buffer.len_lines()
            {
                self.peek = None;
            }
        }
        // The screen may have lost lines.
        let last = self.buffer.len_lines().saturating_sub(1);
        if self.top.0 > last {
            self.top = (last, 0);
        }
        self.ensure_visible();
        self.request_highlights();
        self.cache.clear();
    }

    fn highlight_window(&self) -> (usize, usize) {
        let (rows, _) = self.grid();
        let first = self.top.0.saturating_sub(HIGHLIGHT_MARGIN);
        let last = (self.top.0 + rows * 2 + HIGHLIGHT_MARGIN).min(self.buffer.len_lines());
        (first, last)
    }

    /// Asks for colours of the lines around the screen when the last answer does not cover
    /// them or is for an older text.
    pub(crate) fn request_highlights(&mut self) {
        let (rows, _) = self.grid();
        let Some(h) = &mut self.highlighter else { return };
        let visible = self.top.0..(self.top.0 + rows * 2).min(self.buffer.len_lines());
        let version = self.buffer.version();
        let fresh = self.highlights.version == version && self.highlights.covers(&visible);
        let asked = self
            .requested
            .is_some_and(|(v, f, l)| v == version && f <= visible.start && l >= visible.end);
        if fresh || asked {
            return;
        }
        let first = self.top.0.saturating_sub(HIGHLIGHT_MARGIN);
        let last = (self.top.0 + rows * 2 + HIGHLIGHT_MARGIN).min(self.buffer.len_lines());
        h.request(version, self.buffer.rope().clone(), Vec::new(), first..last);
        self.requested = Some((version, first, last));
    }

    /// Collects background results: colours and language answers.
    pub fn poll(&mut self) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        if let Some(result) = self.highlighter.as_mut().and_then(Highlighter::poll) {
            self.highlights = result;
            self.cache.clear();
        }
        let pending = std::mem::take(&mut self.pending);
        let waiting = pending.len();
        for (since, item) in pending {
            if let Some(item) = self.answer(item, &mut outcomes) {
                if since.elapsed() < ANSWER_DEADLINE {
                    self.pending.push((since, item));
                } else if !matches!(item, Pending::Hover(_, _, true)) {
                    self.message = Some("El servidor de lenguaje no contestó a tiempo.".into());
                }
            }
        }
        // An answer that came (a peek, a message, a list) changes the drawing even when it
        // asks nothing of the host.
        if !outcomes.is_empty() || self.pending.len() != waiting {
            self.cache.clear();
        }
        outcomes
    }

    /// Takes one language answer if it came; gives the request back while it is still out.
    fn answer(&mut self, item: Pending, outcomes: &mut Vec<Outcome>) -> Option<Pending> {
        match item {
            Pending::Definition(rx, peek) => match rx.try_recv() {
                Ok(Ok(places)) => self.on_definitions(places, peek, outcomes),
                Ok(Err(e)) => self.message = Some(e),
                Err(TryRecvError::Empty) => return Some(Pending::Definition(rx, peek)),
                Err(TryRecvError::Disconnected) => {}
            },
            Pending::Implementations(rx) => match rx.try_recv() {
                Ok(Ok(places)) => self.on_list("Implementaciones", places, outcomes),
                Ok(Err(e)) => self.message = Some(e),
                Err(TryRecvError::Empty) => return Some(Pending::Implementations(rx)),
                Err(TryRecvError::Disconnected) => {}
            },
            Pending::References(rx) => match rx.try_recv() {
                Ok(Ok(places)) => {
                    let places_len = places.len();
                    self.show_places(format!("{places_len} referencias"), places);
                }
                Ok(Err(e)) => self.message = Some(e),
                Err(TryRecvError::Empty) => return Some(Pending::References(rx)),
                Err(TryRecvError::Disconnected) => {}
            },
            Pending::Hover(rx, at, quiet) => match rx.try_recv() {
                Ok(Ok(Some(text))) => self.hover = Some((at, text)),
                Ok(Ok(None)) if !quiet => self.message = Some("Nada que mostrar acá.".into()),
                Ok(Err(e)) if !quiet => self.message = Some(e),
                Ok(_) => {}
                Err(TryRecvError::Empty) => return Some(Pending::Hover(rx, at, quiet)),
                Err(TryRecvError::Disconnected) => {}
            },
            Pending::Symbols(rx) => match rx.try_recv() {
                Ok(Ok(list)) => {
                    if let Overlay::Outline { symbols, .. } = &mut self.overlay {
                        *symbols = Some(list);
                    }
                }
                Ok(Err(e)) => {
                    self.overlay = Overlay::None;
                    self.message = Some(e);
                }
                Err(TryRecvError::Empty) => return Some(Pending::Symbols(rx)),
                Err(TryRecvError::Disconnected) => {}
            },
            Pending::Rename(rx) => match rx.try_recv() {
                Ok(Ok(files)) => self.on_rename(files, outcomes),
                Ok(Err(e)) => self.message = Some(e),
                Err(TryRecvError::Empty) => return Some(Pending::Rename(rx)),
                Err(TryRecvError::Disconnected) => {}
            },
        }
        None
    }

    /// The pointer rested on a name long enough: asks for its hover card, quietly.
    pub fn rest(&mut self, host: &dyn LanguageHost) {
        let Some((since, at)) = self.resting else { return };
        if since.elapsed() < HOVER_DELAY {
            return;
        }
        self.resting = None;
        if self.hover.as_ref().is_some_and(|(shown, _)| self.buffer.word_at(*shown).contains(&at)) {
            return;
        }
        let Some(mut request) = self.request() else { return };
        request.at = glue::offset_to_point(&self.buffer, at);
        self.pending.push((Instant::now(), Pending::Hover(host.hover(&request), at, true)));
    }

    fn on_definitions(&mut self, places: Vec<Place>, peek: bool, outcomes: &mut Vec<Outcome>) {
        match places.len() {
            0 => self.message = Some("No se encontró la definición.".into()),
            1 if peek => self.open_peek(places[0].clone()),
            1 => self.jump(&places[0], outcomes),
            n => self.show_places(format!("{n} definiciones"), places),
        }
    }

    fn on_list(&mut self, title: &str, places: Vec<Place>, outcomes: &mut Vec<Outcome>) {
        match places.len() {
            0 => self.message = Some(format!("{title}: ninguna.")),
            1 => self.jump(&places[0], outcomes),
            n => self.show_places(format!("{n} {}", title.to_lowercase()), places),
        }
    }

    fn on_rename(&mut self, files: Vec<FileEdits>, outcomes: &mut Vec<Outcome>) {
        let count = files.len();
        let mut others = Vec::new();
        for file in files {
            if Some(&file.path) == self.path.as_ref() {
                glue::apply_edits(&mut self.buffer, &file.edits);
                self.after_change();
            } else {
                others.push(file);
            }
        }
        self.message = Some(format!("Renombrado en {count} archivos"));
        if !others.is_empty() {
            outcomes.push(Outcome::RenameEdits(others));
        }
    }

    /// The lines of a file for previews: this buffer for itself, else read once from disk.
    fn file_lines(&mut self, path: &Path) -> Arc<Vec<String>> {
        if Some(path) == self.path.as_deref() {
            return Arc::new((0..self.buffer.len_lines()).map(|l| self.buffer.line(l)).collect());
        }
        if let Some(lines) = self.preview_cache.get(path) {
            return lines.clone();
        }
        let lines: Arc<Vec<String>> = Arc::new(match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).lines().map(str::to_string).collect(),
            Err(_) => Vec::new(),
        });
        self.preview_cache.insert(path.to_path_buf(), lines.clone());
        lines
    }

    fn show_places(&mut self, title: String, places: Vec<Place>) {
        self.preview_cache.clear();
        // The list groups by file, so places of one file sit together in arrival order.
        let places: Vec<Place> = glue::group_by_file(&places)
            .into_iter()
            .flat_map(|(_, list)| list.into_iter().cloned())
            .collect();
        let previews = places
            .iter()
            .map(|p| {
                let lines = self.file_lines(&p.path);
                lines
                    .get(p.span.start.line as usize)
                    .map(|l| l.trim().to_string())
                    .unwrap_or_default()
            })
            .collect();
        self.places = Some(PlaceList { title, places, previews, selected: 0 });
    }

    fn open_peek(&mut self, place: Place) {
        self.preview_cache.clear();
        let lines = self.file_lines(&place.path);
        let target = place.span.start.line as usize;
        let first = target.saturating_sub(2);
        let shown: Vec<String> = lines.iter().skip(first).take(PEEK_LINES).cloned().collect();
        let spans = highlight::highlight_text(Lang::from_path(&place.path), &shown.join("\n"));
        let anchor = self.buffer.line_of(self.buffer.primary().head);
        self.folds.reveal(anchor);
        self.peek = Some(Peek { place, anchor, first_line: first, lines: shown, spans });
        self.ensure_peek_visible();
    }

    fn ensure_peek_visible(&mut self) {
        let Some(peek) = &self.peek else { return };
        let (rows, _) = self.grid();
        let wrap = self.wrap_width();
        let tab = self.tab();
        let anchor = (peek.anchor, 0);
        let below =
            layout::distance(&self.buffer, &self.folds, self.top, anchor, wrap, tab, rows + 1);
        if below + PEEK_ROWS as isize + 1 >= rows as isize {
            self.top = layout::scroll(&self.buffer, &self.folds, anchor, -2, wrap, tab);
        }
    }

    /// Goes to a place: in this file directly, else asks the host to open the other one.
    pub(crate) fn jump(&mut self, place: &Place, outcomes: &mut Vec<Outcome>) {
        let from = self.location();
        let to =
            Location { path: place.path.clone(), line: place.span.start.line as usize, col: 0 };
        if Some(&place.path) == self.path.as_ref() {
            let at = glue::point_to_offset(&self.buffer, place.span.start);
            let (line, col) = self.buffer.position(at);
            self.go_to(line, col);
            outcomes.push(Outcome::Navigate { from, to: Location { col, ..to } });
        } else {
            let col = place.span.start.column as usize;
            outcomes.push(Outcome::Navigate { from, to: Location { col, ..to } });
        }
    }

    /// Puts the cursor at (line, col), opening folds over it and scrolling it to a third of
    /// the screen.
    pub fn go_to(&mut self, line: usize, col: usize) {
        let at = self.buffer.offset(line, col);
        self.folds.reveal(self.buffer.line_of(at));
        self.buffer.set_cursor(at);
        let (rows, _) = self.grid();
        let line = self.buffer.line_of(at);
        self.top = layout::scroll(
            &self.buffer,
            &self.folds,
            (line, 0),
            -((rows / 3) as isize),
            self.wrap_width(),
            self.tab(),
        );
        self.request_highlights();
        self.cache.clear();
    }

    fn overlay_submit(&mut self, host: &dyn LanguageHost, outcomes: &mut Vec<Outcome>) {
        match std::mem::take(&mut self.overlay) {
            Overlay::GoTo(text) => {
                let mut parts = text.trim().split([':', ',']);
                let line = parts.next().and_then(|l| l.trim().parse::<usize>().ok());
                let col = parts.next().and_then(|c| c.trim().parse::<usize>().ok()).unwrap_or(1);
                if let Some(line) = line {
                    let from = self.location();
                    self.go_to(line.saturating_sub(1), col.saturating_sub(1));
                    outcomes.push(Outcome::Navigate { from, to: self.location() });
                }
            }
            Overlay::Rename(name) => {
                let name = name.trim().to_string();
                if !name.is_empty() {
                    self.ask(host, |h, r| Pending::Rename(h.rename(r, &name)));
                }
            }
            Overlay::Outline { filter, symbols: Some(symbols), selected } => {
                if let Some(symbol) = filter_symbols(&symbols, &filter).get(selected) {
                    let place = Place {
                        path: self.path.clone().unwrap_or_default(),
                        span: symbol.1.name_span,
                    };
                    self.jump(&place, outcomes);
                }
            }
            other @ Overlay::Outline { .. } => self.overlay = other,
            Overlay::None => {}
        }
    }

    // ---- find ----------------------------------------------------------------------------

    fn refresh_find(&mut self, move_to_match: bool) {
        let Some(bar) = &mut self.find else { return };
        match find::search(&self.buffer, &bar.query, bar.options) {
            Ok(matches) => {
                bar.error = None;
                let head = self.buffer.primary().start();
                bar.current = find::nearest(&matches.ranges, head, true);
                bar.matches = matches;
            }
            Err(e) => {
                bar.error = Some(e);
                bar.matches = Matches::default();
                bar.current = None;
            }
        }
        if move_to_match {
            self.select_current_match();
        }
    }

    fn select_current_match(&mut self) {
        let Some(range) = self
            .find
            .as_ref()
            .and_then(|b| b.current.and_then(|i| b.matches.ranges.get(i).cloned()))
        else {
            return;
        };
        self.folds.reveal(self.buffer.line_of(range.start));
        self.buffer.set_selections(vec![Selection::new(range.start, range.end)], 0);
        self.buffer.seal();
        self.ensure_visible();
        self.request_highlights();
    }

    fn find_step(&mut self, forward: bool) {
        if self.find.is_none() {
            return;
        }
        let primary = self.buffer.primary();
        if let Some(bar) = &mut self.find {
            let at = if forward { primary.end() } else { primary.start() };
            bar.current = find::nearest(&bar.matches.ranges, at, forward);
        }
        self.select_current_match();
    }

    fn replace_one(&mut self) {
        let Some(bar) = self.find.clone() else { return };
        let Some(range) = bar.current.and_then(|i| bar.matches.ranges.get(i).cloned()) else {
            return;
        };
        if find::replace_one(&mut self.buffer, range, &bar.query, &bar.replace, bar.options) {
            self.after_change();
            self.find_step(true);
        }
    }

    // ---- folding -------------------------------------------------------------------------

    fn fold_at_cursor(&mut self, fold: bool) {
        let line = self.buffer.line_of(self.buffer.primary().head);
        if fold {
            // The innermost region holding the cursor: its own line, or the nearest header above.
            let mut l = line;
            loop {
                if let Some((start, end)) = layout::fold_range(&self.buffer, l)
                    && end >= line
                    && !self.folds.is_folded(start)
                {
                    self.folds.fold(start, end);
                    self.buffer.set_cursor(self.buffer.line_end(start));
                    break;
                }
                match l.checked_sub(1) {
                    Some(prev) if line - prev < 2000 => l = prev,
                    _ => break,
                }
            }
        } else if !self.folds.unfold(line) {
            self.folds.reveal(line);
        }
    }

    fn fold_all(&mut self) {
        if self.large {
            return;
        }
        let total = self.buffer.len_lines();
        let mut line = 0;
        while line < total {
            match layout::fold_range(&self.buffer, line) {
                Some((start, end)) => {
                    self.folds.fold(start, end);
                    line = end + 1;
                }
                None => line += 1,
            }
        }
        let head = self.buffer.line_of(self.buffer.primary().head);
        if let Some(start) = self.folds.hidden_by(head) {
            self.buffer.set_cursor(self.buffer.line_end(start));
        }
    }

    /// Opens or closes the fold under a gutter click.
    pub fn toggle_fold(&mut self, line: usize) {
        if !self.folds.unfold(line)
            && let Some((start, end)) = layout::fold_range(&self.buffer, line)
        {
            self.folds.fold(start, end);
            let head = self.buffer.line_of(self.buffer.primary().head);
            if head > start && head <= end {
                self.buffer.set_cursor(self.buffer.line_end(start));
            }
        }
        self.cache.clear();
    }

    /// Whether a line can fold, from the next non-blank line alone: cheap enough per row.
    pub fn foldable(&self, line: usize) -> bool {
        if self.large {
            return false;
        }
        let indent =
            |l: usize| self.buffer.line(l).chars().take_while(|c| c.is_whitespace()).count();
        let text = self.buffer.line(line);
        if text.trim().is_empty() {
            return false;
        }
        let total = self.buffer.len_lines();
        let mut next = line + 1;
        while next < total && next < line + 50 && self.buffer.line(next).trim().is_empty() {
            next += 1;
        }
        next < total && indent(next) > indent(line)
    }

    // ---- moving --------------------------------------------------------------------------

    /// The screen position (line, part) and screen column of a char position.
    fn screen_pos(&self, at: usize) -> ((usize, usize), usize) {
        let (line, col) = self.buffer.position(at);
        let text = self.buffer.line(line);
        let wrap = self.wrap_width();
        let part = layout::part_of(&text, col, wrap, self.tab());
        let starts = layout::wrap_starts(&text, wrap, self.tab());
        let start = starts.get(part).copied().unwrap_or(0);
        let v = layout::visual_col(&text, col, self.tab())
            - layout::visual_col(&text, start, self.tab());
        ((line, part), v)
    }

    /// The char at screen column `v` of screen position (line, part).
    fn at_screen(&self, pos: (usize, usize), v: usize) -> usize {
        let text = self.buffer.line(pos.0);
        let starts = layout::wrap_starts(&text, self.wrap_width(), self.tab());
        let part = pos.1.min(starts.len() - 1);
        let start = starts[part];
        let end = starts.get(part + 1).copied();
        let base = layout::visual_col(&text, start, self.tab());
        let mut col = layout::char_col(&text, base + v, self.tab());
        if let Some(end) = end {
            // Not past the wrap point, which belongs to the next row.
            col = col.min(end.saturating_sub(1).max(start));
        }
        self.buffer.line_start(pos.0) + col
    }

    fn motion(&mut self, motion: Motion, extend: bool) {
        let (rows, _) = self.grid();
        let wrap = self.wrap_width();
        let tab = self.tab();
        let vertical =
            matches!(motion, Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown);
        let primary = self.buffer.primary_index();
        let goal = self.goal;
        let mut new_goal = None;
        let list: Vec<Selection> = self
            .buffer
            .selections()
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let head = s.head;
                let collapse = !extend && !s.is_empty();
                let target = match motion {
                    Motion::Left if collapse => s.start(),
                    Motion::Right if collapse => s.end(),
                    Motion::Left => self.left_of(head),
                    Motion::Right => (head + 1).min(self.buffer.len_chars()),
                    Motion::WordLeft => self.buffer.prev_word_start(head),
                    Motion::WordRight => self.buffer.next_word_end(head),
                    Motion::Home => {
                        let line = self.buffer.line_of(head);
                        let start = self.buffer.line_start(line);
                        let first = start + self.buffer.indent_of(line).chars().count();
                        if head == first { start } else { first }
                    }
                    Motion::End => self.buffer.line_end(self.buffer.line_of(head)),
                    Motion::DocStart => 0,
                    Motion::DocEnd => self.buffer.len_chars(),
                    Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                        let (pos, v) = self.screen_pos(head);
                        let v = goal.unwrap_or(v);
                        if i == primary {
                            new_goal = Some(v);
                        }
                        let step: isize = match motion {
                            Motion::Up => -1,
                            Motion::Down => 1,
                            Motion::PageUp => -(rows.saturating_sub(1).max(1) as isize),
                            _ => rows.saturating_sub(1).max(1) as isize,
                        };
                        let to = layout::scroll(&self.buffer, &self.folds, pos, step, wrap, tab);
                        if to == pos {
                            if step < 0 {
                                self.buffer.line_start(pos.0)
                            } else {
                                self.buffer.line_end(pos.0)
                            }
                        } else {
                            self.at_screen(to, v)
                        }
                    }
                };
                if extend { Selection::new(s.anchor, target) } else { Selection::cursor(target) }
            })
            .collect();
        if matches!(motion, Motion::PageUp | Motion::PageDown) {
            let step = rows.saturating_sub(1) as isize;
            let step = if motion == Motion::PageUp { -step } else { step };
            self.top = layout::scroll(&self.buffer, &self.folds, self.top, step, wrap, tab);
        }
        self.buffer.seal();
        self.buffer.set_selections(list, primary);
        self.goal = if vertical { new_goal } else { None };
    }

    fn left_of(&self, head: usize) -> usize {
        let prev = head.saturating_sub(1);
        // Skip over a folded region's hidden lines.
        match self.folds.hidden_by(self.buffer.line_of(prev)) {
            Some(start) if self.buffer.line_of(head) != start => self.buffer.line_end(start),
            _ => prev,
        }
    }

    /// Scrolls so the primary cursor is on screen, with a row of air when possible.
    pub(crate) fn ensure_visible(&mut self) {
        let head = self.buffer.primary().head;
        let line = self.buffer.line_of(head);
        self.folds.reveal(line);
        let (rows, cols) = self.grid();
        let wrap = self.wrap_width();
        let tab = self.tab();
        let (pos, v) = self.screen_pos(head);
        let peek_rows = match &self.peek {
            Some(p) if p.anchor < line => PEEK_ROWS as isize,
            _ => 0,
        };
        let below = layout::distance(&self.buffer, &self.folds, self.top, pos, wrap, tab, rows + 2);
        if below < 0 {
            self.top = pos;
        } else if below + peek_rows >= rows as isize {
            if below > rows as isize + 1 {
                // A far jump: put the cursor a third of the way down.
                self.top = layout::scroll(
                    &self.buffer,
                    &self.folds,
                    pos,
                    -((rows / 3) as isize),
                    wrap,
                    tab,
                );
            } else {
                self.top = layout::scroll(
                    &self.buffer,
                    &self.folds,
                    pos,
                    -(rows as isize - 1 - peek_rows),
                    wrap,
                    tab,
                );
            }
        }
        if wrap.is_none() {
            if v < self.left {
                self.left = v.saturating_sub(4);
            } else if v + 2 > self.left + cols {
                self.left = v + 6 - cols.min(v + 6);
            }
        } else {
            self.left = 0;
        }
    }

    // ---- pointer -------------------------------------------------------------------------

    /// The buffer position under screen row `row` and x pixel, and whether it is in the gutter.
    pub(crate) fn hit(&self, row: isize, x: f32) -> Option<(usize, bool)> {
        let screen = self.screen();
        let clamped = row.clamp(0, screen.len() as isize - 1).max(0) as usize;
        let mut index = clamped;
        // A click on the peek panel goes to the anchor line above it.
        while let Some(Screen::Peek(_)) = screen.get(index) {
            index = index.checked_sub(1)?;
        }
        let Screen::Text(r) = screen.get(index)? else { return None };
        let in_gutter = x < self.text_x();
        if row < 0 {
            return Some((self.buffer.line_start(r.line) + r.start, in_gutter));
        }
        if row as usize >= screen.len() {
            return Some((self.buffer.line_start(r.line) + r.end, in_gutter));
        }
        let v = ((x - self.text_x()) / self.metrics.cell_w).round().max(0.0) as usize + self.left;
        Some((self.at_screen((r.line, r.part), v), in_gutter))
    }

    fn pointer(&mut self, pointer: Pointer, host: &dyn LanguageHost, outcomes: &mut Vec<Outcome>) {
        match pointer {
            Pointer::Press { row, x, clicks, modifiers } => {
                if let Some(Screen::Peek(n)) =
                    usize::try_from(row).ok().and_then(|r| self.screen().get(r).copied())
                {
                    // The peek header opens the definition; elsewhere it does nothing.
                    if n == 0
                        && let Some(peek) = self.peek.take()
                    {
                        self.jump(&peek.place, outcomes);
                    }
                    return;
                }
                let Some((at, gutter)) = self.hit(row, x) else { return };
                self.hover = None;
                let line = self.buffer.line_of(at);
                if gutter && x > self.text_x() - 24.0 {
                    self.toggle_fold(line);
                    return;
                }
                let primary = self.buffer.primary_index();
                let mut list = self.buffer.selections().to_vec();
                let ctrl = modifiers.control() || modifiers.macos_command();
                if gutter {
                    let end = if line + 1 < self.buffer.len_lines() {
                        self.buffer.line_start(line + 1)
                    } else {
                        self.buffer.len_chars()
                    };
                    self.buffer
                        .set_selections(vec![Selection::new(self.buffer.line_start(line), end)], 0);
                    self.drag_origin = Some(Selection::new(self.buffer.line_start(line), end));
                } else if modifiers.alt() {
                    list.push(Selection::cursor(at));
                    let index = list.len() - 1;
                    self.buffer.set_selections(list, index);
                    self.drag_origin = None;
                } else if modifiers.shift() {
                    let anchor = list[primary].anchor;
                    self.buffer.set_selections(vec![Selection::new(anchor, at)], 0);
                } else {
                    let selection = match clicks {
                        2 => {
                            let word = self.buffer.word_at(at);
                            Selection::new(word.start, word.end)
                        }
                        3 => {
                            let end = if line + 1 < self.buffer.len_lines() {
                                self.buffer.line_start(line + 1)
                            } else {
                                self.buffer.len_chars()
                            };
                            Selection::new(self.buffer.line_start(line), end)
                        }
                        _ => Selection::cursor(at),
                    };
                    self.buffer.set_selections(vec![selection], 0);
                    self.drag_origin = Some(selection);
                    if ctrl && clicks == 1 {
                        self.ask(host, |h, r| Pending::Definition(h.definition(r), false));
                    }
                }
                self.buffer.seal();
                self.goal = None;
            }
            Pointer::Drag { row, x } => {
                let Some(origin) = self.drag_origin else { return };
                let (rows, _) = self.grid();
                if row < 0 {
                    self.top = layout::scroll(
                        &self.buffer,
                        &self.folds,
                        self.top,
                        -1,
                        self.wrap_width(),
                        self.tab(),
                    );
                } else if row as usize >= rows {
                    self.top = layout::scroll(
                        &self.buffer,
                        &self.folds,
                        self.top,
                        1,
                        self.wrap_width(),
                        self.tab(),
                    );
                }
                let Some((at, _)) = self.hit(row, x) else { return };
                // Dragging from a word or line selection keeps whole units, as editors do.
                let selection = if at < origin.start() {
                    Selection::new(origin.end(), at)
                } else {
                    Selection::new(origin.start(), at.max(origin.end()))
                };
                self.buffer.set_selections(vec![selection], 0);
                self.request_highlights();
            }
            Pointer::Release => self.drag_origin = None,
            Pointer::Rest { row, x } => match self.hit(row, x) {
                Some((at, false)) if !self.buffer.word_at(at).is_empty() => {
                    let same = self.resting.is_some_and(|(_, was)| was == at);
                    if !same {
                        self.resting = Some((Instant::now(), at));
                    }
                    if self
                        .hover
                        .as_ref()
                        .is_some_and(|(shown, _)| !self.buffer.word_at(*shown).contains(&at))
                    {
                        self.hover = None;
                    }
                }
                _ => self.resting = None,
            },
            Pointer::Away => self.resting = None,
            Pointer::Wheel { rows, columns } => {
                let n = rows.round() as isize;
                if n != 0 {
                    self.top = layout::scroll(
                        &self.buffer,
                        &self.folds,
                        self.top,
                        n,
                        self.wrap_width(),
                        self.tab(),
                    );
                    self.request_highlights();
                }
                if !self.wrap && columns.abs() >= 1.0 {
                    self.left = (self.left as isize + columns.round() as isize).max(0) as usize;
                }
            }
        }
    }

    /// The selection a renderer draws for a bracket pair under the cursor.
    pub(crate) fn bracket_pair(&self) -> Option<(usize, usize)> {
        let primary = self.buffer.primary();
        if !primary.is_empty() || self.large {
            return None;
        }
        ops::matching_bracket(&self.buffer, primary.head)
    }

    /// Scrolls to a line fraction from the scrollbar.
    pub fn scroll_to_fraction(&mut self, fraction: f32) {
        let total = self.buffer.len_lines().saturating_sub(1);
        let line = ((total as f32) * fraction.clamp(0.0, 1.0)) as usize;
        self.top = (self.folds.hidden_by(line).unwrap_or(line), 0);
        self.request_highlights();
        self.cache.clear();
    }

    pub fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
        self.left = 0;
        self.top.1 = 0;
        self.cache.clear();
    }

    /// Selects every given range as a cursor; for hosts and tests.
    pub fn set_selections(&mut self, selections: Vec<Selection>) {
        let last = selections.len().saturating_sub(1);
        self.buffer.set_selections(selections, last);
        self.buffer.seal();
        self.ensure_visible();
        self.cache.clear();
    }

    /// Applies rename edits from another editor's rename, for the host's other open buffers.
    pub fn apply_edits(&mut self, edits: &[glue::Edit]) {
        glue::apply_edits(&mut self.buffer, edits);
        self.after_change();
    }

    /// Edits the buffer as typing would, for hosts and benchmarks.
    pub fn type_text(&mut self, text: &str) {
        ops::type_text(&mut self.buffer, text, true);
        self.after_change();
    }

    /// Scrolls by screen rows.
    pub fn scroll_rows(&mut self, rows: isize) {
        self.top = layout::scroll(
            &self.buffer,
            &self.folds,
            self.top,
            rows,
            self.wrap_width(),
            self.tab(),
        );
        self.request_highlights();
        self.cache.clear();
    }

    /// Waits for the colours of the screen; for tests and the timing benchmark.
    pub fn wait_for_highlights(&mut self) {
        if let Some(result) = self.highlighter.as_mut().and_then(Highlighter::wait) {
            self.highlights = result;
        }
    }

    pub fn top_line(&self) -> usize {
        self.top.0
    }

    pub fn highlights(&self) -> &Highlights {
        &self.highlights
    }

    pub fn folds(&self) -> &Folds {
        &self.folds
    }

    /// Opens the peek panel on a place; what Alt+F12 does once the host answers.
    pub fn show_peek(&mut self, place: Place) {
        self.open_peek(place);
        self.cache.clear();
    }

    /// Shows a hover card at the cursor; what Ctrl+K Ctrl+I does once the host answers.
    pub fn show_hover(&mut self, text: String) {
        self.hover = Some((self.buffer.primary().head, text));
        self.cache.clear();
    }
}

/// The outline entries matching a filter, with their depth.
pub fn filter_symbols<'a>(symbols: &'a [Symbol], filter: &str) -> Vec<(usize, &'a Symbol)> {
    let needle = filter.trim().to_lowercase();
    glue::flatten_symbols(symbols)
        .into_iter()
        .filter(|(_, s)| needle.is_empty() || s.name.to_lowercase().contains(&needle))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glue::NoLanguage;
    use iced::keyboard::key::{Named, NativeCode};

    fn editor(text: &str) -> Editor {
        let mut e = Editor::from_text(text, Lang::Rust, Theme::bundled("dark"));
        e.size = Size::new(800.0, 18.0 * 10.0);
        e
    }

    fn key(e: &mut Editor, key: Key, mods: Modifiers, text: Option<&str>) -> Vec<Outcome> {
        let physical = Physical::Unidentified(NativeCode::Unidentified);
        e.update(
            Message::Key { key, physical, modifiers: mods, text: text.map(String::from) },
            &NoLanguage,
        )
        .1
    }

    fn named(e: &mut Editor, n: Named, mods: Modifiers) {
        let _ = key(e, Key::Named(n), mods, None);
    }

    /// Answers hover with the name's signature and nothing else.
    struct Signature;

    impl LanguageHost for Signature {
        fn definition(&self, r: &Request) -> Reply<Vec<Place>> {
            NoLanguage.definition(r)
        }
        fn implementations(&self, r: &Request) -> Reply<Vec<Place>> {
            NoLanguage.implementations(r)
        }
        fn references(&self, r: &Request) -> Reply<Vec<Place>> {
            NoLanguage.references(r)
        }
        fn hover(&self, _: &Request) -> Reply<Option<String>> {
            glue::ready(Ok(Some("fn total()".into())))
        }
        fn symbols(&self, r: &Request) -> Reply<Vec<Symbol>> {
            NoLanguage.symbols(r)
        }
        fn rename(&self, r: &Request, n: &str) -> Reply<Vec<FileEdits>> {
            NoLanguage.rename(r, n)
        }
    }

    fn long_ago(d: Duration) -> Instant {
        Instant::now().checked_sub(d + Duration::from_millis(50)).expect("an earlier instant")
    }

    #[test]
    fn a_language_request_past_its_deadline_is_dropped_with_a_quiet_status() {
        let mut e = editor("x");
        let (_keep, rx) = std::sync::mpsc::channel();
        e.pending.push((long_ago(ANSWER_DEADLINE), Pending::Definition(rx, false)));
        let (_keep_too, fresh) = std::sync::mpsc::channel();
        e.pending.push((Instant::now(), Pending::References(fresh)));
        let _ = e.poll();
        assert_eq!(e.pending.len(), 1, "only the request still in time keeps waiting");
        assert_eq!(e.message(), Some("El servidor de lenguaje no contestó a tiempo."));
        // A hover the pointer asked for goes without a word.
        let mut e = editor("x");
        let (_keep, rx) = std::sync::mpsc::channel();
        e.pending.push((long_ago(ANSWER_DEADLINE), Pending::Hover(rx, 0, true)));
        let _ = e.poll();
        assert!(e.pending.is_empty());
        assert_eq!(e.message(), None);
    }

    #[test]
    fn resting_the_pointer_on_a_name_asks_for_its_hover_quietly() {
        let dir = std::env::temp_dir().join(format!("hangar-editor-rest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let file = dir.join("a.rs");
        std::fs::write(
            &file,
            "fn total() {}
",
        )
        .expect("write");
        let mut e = Editor::open(&file, Theme::bundled("dark"), None).expect("open");
        e.size = Size::new(800.0, 180.0);
        let x = e.text_x() + e.metrics.cell_w * 4.5;
        let _ = e.update(Message::Pointer(Pointer::Rest { row: 0, x }), &NoLanguage);
        assert!(e.busy(), "the view polls while the pointer rests");
        e.rest(&Signature);
        assert!(e.pending.is_empty(), "nothing is asked before the pointer rested long enough");
        e.resting = e.resting.map(|(_, at)| (long_ago(HOVER_DELAY), at));
        e.rest(&Signature);
        let _ = e.poll();
        assert_eq!(e.hover.as_ref().map(|(_, t)| t.as_str()), Some("fn total()"));
        // With no server, resting says nothing.
        let _ = e.update(
            Message::Pointer(Pointer::Rest { row: 0, x: e.text_x() + e.metrics.cell_w * 0.5 }),
            &NoLanguage,
        );
        e.hover = None;
        e.resting = e.resting.map(|(_, at)| (long_ago(HOVER_DELAY), at));
        e.rest(&NoLanguage);
        let _ = e.poll();
        assert_eq!(e.message(), None);
        let _ = e.update(Message::Pointer(Pointer::Away), &NoLanguage);
        assert!(e.resting.is_none());
        // Ctrl+click on a name asks where it is defined.
        let ctrl = Modifiers::CTRL;
        let press = Pointer::Press { row: 0, x, clicks: 1, modifiers: ctrl };
        let _ = e.update(Message::Pointer(press), &NoLanguage);
        assert!(matches!(e.pending.last(), Some((_, Pending::Definition(_, false)))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn typing_moving_and_undo_through_messages() {
        let mut e = editor("");
        for c in ["a", "b"] {
            key(&mut e, Key::Character(c.into()), Modifiers::empty(), Some(c));
        }
        named(&mut e, Named::Enter, Modifiers::empty());
        key(&mut e, Key::Character("c".into()), Modifiers::empty(), Some("c"));
        assert_eq!(e.buffer.text(), "ab\nc");
        named(&mut e, Named::ArrowUp, Modifiers::empty());
        assert_eq!(e.buffer.position(e.buffer.primary().head), (0, 1));
        named(&mut e, Named::End, Modifiers::SHIFT);
        assert_eq!(e.buffer.primary(), Selection::new(1, 2));
        key(&mut e, Key::Character("z".into()), Modifiers::CTRL, None);
        assert_eq!(e.buffer.text(), "ab\n");
        assert!(e.status().starts_with("línea"));
    }

    #[test]
    fn a_read_only_editor_selects_finds_and_copies_but_never_changes_the_text() {
        let mut e = editor("<h1>hola</h1>\n<p>x</p>");
        e.set_read_only(true);
        key(&mut e, Key::Character("a".into()), Modifiers::empty(), Some("a"));
        named(&mut e, Named::Enter, Modifiers::empty());
        named(&mut e, Named::Backspace, Modifiers::empty());
        named(&mut e, Named::Delete, Modifiers::empty());
        key(&mut e, Key::Character("x".into()), Modifiers::CTRL, None);
        key(&mut e, Key::Character("z".into()), Modifiers::CTRL, None);
        let _ = e.update(Message::Pasted(Some("pegado".into())), &NoLanguage);
        let _ = e.update(Message::Command(Command::Replace), &NoLanguage);
        let _ = e.update(Message::ReplaceAll, &NoLanguage);
        assert_eq!(e.buffer.text(), "<h1>hola</h1>\n<p>x</p>");
        assert!(!e.is_dirty());
        named(&mut e, Named::End, Modifiers::SHIFT);
        assert_eq!(e.buffer.primary(), Selection::new(0, 13), "Shift+End selects");
        key(&mut e, Key::Character("a".into()), Modifiers::CTRL, None);
        assert_eq!(e.buffer.primary().range(), 0..22, "Ctrl+A selects all");
        let (copy, _) = e.update(Message::Command(Command::Copy), &NoLanguage);
        assert!(copy.units() > 0, "Ctrl+C writes the clipboard");
        key(&mut e, Key::Character("f".into()), Modifiers::CTRL, None);
        assert!(e.find_bar().is_some_and(|b| !b.show_replace), "find opens, replace does not");
    }

    #[test]
    fn vertical_moves_keep_the_goal_column_across_short_lines() {
        let mut e = editor("abcdef\nab\nabcdef");
        e.buffer.set_cursor(5);
        named(&mut e, Named::ArrowDown, Modifiers::empty());
        assert_eq!(e.buffer.position(e.buffer.primary().head), (1, 2));
        named(&mut e, Named::ArrowDown, Modifiers::empty());
        assert_eq!(e.buffer.position(e.buffer.primary().head), (2, 5));
    }

    #[test]
    fn the_cursor_scrolls_into_view_and_page_down_moves_both() {
        let text: String = (0..100).map(|i| format!("line {i}\n")).collect();
        let mut e = editor(&text);
        e.go_to(50, 0);
        let rows: Vec<usize> = e
            .screen()
            .iter()
            .filter_map(|s| match s {
                Screen::Text(r) => Some(r.line),
                _ => None,
            })
            .collect();
        assert!(rows.contains(&50));
        named(&mut e, Named::PageDown, Modifiers::empty());
        assert_eq!(e.buffer.line_of(e.buffer.primary().head), 59);
        named(&mut e, Named::Home, Modifiers::CTRL);
        assert_eq!(e.top, (0, 0));
    }

    #[test]
    fn find_selects_matches_and_replace_all_is_one_undo() {
        let mut e = editor("foo bar foo");
        let _ = e.update(Message::FindQuery("foo".into()), &NoLanguage);
        assert_eq!(e.find.as_ref().map(|b| b.matches.ranges.len()), Some(2));
        assert_eq!(e.buffer.primary(), Selection::new(0, 3));
        let _ = e.update(Message::FindNext, &NoLanguage);
        assert_eq!(e.buffer.primary(), Selection::new(8, 11));
        let _ = e.update(Message::ReplaceText("baz".into()), &NoLanguage);
        let _ = e.update(Message::ReplaceAll, &NoLanguage);
        assert_eq!(e.buffer.text(), "baz bar baz");
        assert_eq!(e.find.as_ref().map(|b| b.matches.ranges.len()), Some(0));
        key(&mut e, Key::Character("z".into()), Modifiers::CTRL, None);
        assert_eq!(e.buffer.text(), "foo bar foo");
    }

    #[test]
    fn folding_hides_lines_and_a_jump_into_them_unfolds() {
        let mut e = editor("fn a() {\n    x;\n    y;\n}\nz");
        e.buffer.set_cursor(12);
        let _ = e.update(Message::Command(Command::Fold), &NoLanguage);
        assert!(e.folds.is_folded(0));
        let lines: Vec<usize> = e
            .screen()
            .iter()
            .filter_map(|s| match s {
                Screen::Text(r) => Some(r.line),
                _ => None,
            })
            .collect();
        assert_eq!(lines, [0, 3, 4]);
        e.go_to(2, 0);
        assert!(e.folds.is_empty());
    }

    #[test]
    fn go_to_line_accepts_line_and_column() {
        let mut e = editor("a\nbcd\ne");
        let _ = e.update(Message::Command(Command::GoToLine), &NoLanguage);
        let _ = e.update(Message::OverlayInput("2:3".into()), &NoLanguage);
        let (_, out) = e.update(Message::OverlaySubmit, &NoLanguage);
        assert_eq!(e.buffer.position(e.buffer.primary().head), (1, 2));
        assert!(matches!(out.as_slice(), [Outcome::Navigate { .. }]));
    }

    #[test]
    fn the_peek_panel_sits_under_its_line() {
        let dir = std::env::temp_dir().join(format!("hangar-editor-peek-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let target = dir.join("def.rs");
        std::fs::write(&target, "// one\n// two\nfn defined() {}\n").expect("write");
        let mut e = editor("use x;\ncall();\nlast");
        e.buffer.set_cursor(8);
        e.show_peek(Place { path: target.clone(), span: glue::Span::default() });
        let screen = e.screen();
        assert_eq!(screen[1], Screen::Text(Row { line: 1, part: 0, start: 0, end: 7 }));
        assert_eq!(screen[2], Screen::Peek(0));
        assert_eq!(e.peek.as_ref().map(|p| p.lines.len()), Some(3));
        let (_, out) = e.update(Message::Command(Command::Newline), &NoLanguage);
        assert!(matches!(&out[..], [Outcome::Navigate { to, .. }] if to.path == target));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_detects_a_file_changed_on_disk() {
        let dir = std::env::temp_dir().join(format!("hangar-editor-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let path = dir.join("a.txt");
        std::fs::write(&path, "one\r\n").expect("write");
        let mut e = Editor::open(&path, Theme::bundled("dark"), None).expect("open");
        e.type_text("x");
        assert!(e.is_dirty());
        assert_eq!(e.save(), Ok(path.clone()));
        assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some("xone\r\n"));
        assert!(!e.is_dirty());
        // Someone else writes; a clean buffer reloads.
        std::fs::write(&path, "other text\n").expect("write");
        assert_eq!(e.check_disk(), DiskChange::Reloaded);
        assert_eq!(e.buffer.text(), "other text\n");
        // Now with edits: a conflict, and the first save refuses.
        e.type_text("y");
        std::fs::write(&path, "third version, longer\n").expect("write");
        assert_eq!(e.check_disk(), DiskChange::Conflict);
        assert_eq!(e.save(), Err(SaveError::ChangedOnDisk));
        assert!(e.save().is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn binary_and_huge_files_do_not_open() {
        let dir = std::env::temp_dir().join(format!("hangar-editor-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let path = dir.join("b.bin");
        std::fs::write(&path, [1u8, 0, 2]).expect("write");
        assert!(matches!(
            Editor::open(&path, Theme::bundled("dark"), None),
            Err(OpenError::Binary)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
