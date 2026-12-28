//! The client's copy of a session's terminal: the `alacritty_terminal` grid `hangar-client`
//! keeps for an attached session, and its cells turned into glyphs in the brand palette. The
//! daemon's own grid answers the program's queries, so this one stays silent.

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::search::{RegexIter, RegexSearch};
use alacritty_terminal::term::{Term, TermDamage, TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use hangar_client::{Notice, Notify, Session};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::tokens::{Rgba, TerminalColors};

/// The terminal's size in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

/// The pixel size of a cell the daemon is told, for programs that ask for it.
const CELL: (u16, u16) = (9, 18);

impl Size {
    pub fn terminal(self) -> hangar_client::Size {
        hangar_client::Size {
            cols: usize::from(self.cols.max(2)),
            rows: usize::from(self.rows.max(1)),
            cell_w: CELL.0,
            cell_h: CELL.1,
        }
    }
}

/// A notify that marks the grid changed and then calls `wake`, so output arriving many times
/// per frame costs one redraw. Output of a screen no recent view drew (`drawn`) calls `hidden`
/// instead: a terminal kept attached behind the chat changes nothing the window shows.
pub fn notify(
    dirty: Arc<AtomicBool>,
    drawn: Drawn,
    wake: impl Fn() + Send + Sync + 'static,
    hidden: impl Fn() + Send + Sync + 'static,
) -> Notify {
    Box::new(move |notice| {
        if matches!(notice, Notice::Redraw | Notice::Exited | Notice::Title(_)) {
            dirty.store(true, Ordering::Release);
        }
        match wakes_window(&notice, drawn.on_screen()) {
            true => wake(),
            false => hidden(),
        }
    })
}

/// Whether a notice wakes the window at once: all do but the output of a screen not on screen.
fn wakes_window(notice: &Notice, on_screen: bool) -> bool {
    on_screen || !matches!(notice, Notice::Redraw)
}

/// Which view last drew a screen's grid, against the window's count of views (`views`, which
/// each view bumps when it starts). A screen counts as on screen while the view being built or
/// the one before it drew it, so the frame after it left the screen still wakes once.
#[derive(Clone, Debug)]
pub struct Drawn {
    views: Arc<AtomicU64>,
    last: Arc<AtomicU64>,
}

impl Drawn {
    /// On screen until two views have gone by without drawing it.
    pub fn new(views: Arc<AtomicU64>) -> Drawn {
        let last = Arc::new(AtomicU64::new(views.load(Ordering::Acquire)));
        Drawn { views, last }
    }

    pub fn on_screen(&self) -> bool {
        let views = self.views.load(Ordering::Acquire);
        self.last.load(Ordering::Acquire).saturating_add(1) >= views
    }

    /// Records that the view being built draws it; true when the view before it did not.
    fn mark(&self) -> bool {
        let views = self.views.load(Ordering::Acquire);
        let before = self.last.swap(views, Ordering::AcqRel);
        before.saturating_add(1) < views
    }
}

/// One cell as it is drawn, colors resolved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub c: char,
    pub fg: Rgba,
    pub bg: Rgba,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// The style of the underline, when there is one.
    pub underline_kind: Underline,
    /// The underline's own color (SGR 58); the text's when `None`.
    pub underline_color: Option<Rgba>,
    pub strike: bool,
    /// Takes two columns; the next cell is its spacer and draws nothing.
    pub wide: bool,
    pub spacer: bool,
}

/// The underline styles programs ask for with `SGR 4:n`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Underline {
    #[default]
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
    pub width: usize,
    pub shape: CursorKind,
}

/// The cursor shape the program asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Block,
    Beam,
    Underline,
}

/// Everything one frame draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub rows: Vec<Vec<Glyph>>,
    pub cursor: Option<Cursor>,
    /// Lines scrolled up into the history; 0 is the live screen.
    pub offset: usize,
    pub history: usize,
    /// The rows just above and below the screen, drawn while a touchpad is part way through a
    /// row; `None` where the history or the live screen ends.
    pub above: Option<Vec<Glyph>>,
    pub below: Option<Vec<Glyph>>,
    /// A selection was drawn into the rows, so the next update rebuilds them all.
    pub selected: bool,
}

/// The rows of a view an update rebuilt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Damage {
    Full,
    Rows(Vec<usize>),
}

/// Cells `start..end` of row `line` of the view, for underlines and highlights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

/// A run of text with no space in it, read across wrapped rows, with the grid point of each of
/// its characters, so a part of it can be underlined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    /// The character under the pointer, by index into `text`'s characters.
    pub at: usize,
    pub cells: Vec<Point>,
}

/// One match of a search, first and last cell, in grid lines (negative in the history).
pub type Found = std::ops::RangeInclusive<Point>;

/// The most matches a search keeps; past it the counter says "más de".
pub const MAX_MATCHES: usize = 5000;

/// Characters that end a word for links: spaces and the quotes and brackets text is put in.
fn stops(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | '|' | '\0')
}

pub struct Screen {
    session: Arc<Session>,
    palette: TerminalColors,
    /// The grid changed since `take_dirty` was last called; set from the client's threads.
    dirty: Arc<AtomicBool>,
    /// Which view drew the grid last, which decides whether its output wakes the window.
    drawn: Drawn,
    /// Every row of the live screen as text, as the last [`Screen::update`] at the bottom saw
    /// it, so previews never wait on the grid's lock; `None` while the view is scrolled up.
    tail: std::sync::Mutex<Option<Vec<String>>>,
}

impl Screen {
    pub fn new(
        session: Arc<Session>,
        dirty: Arc<AtomicBool>,
        drawn: Drawn,
        palette: TerminalColors,
    ) -> Screen {
        dirty.store(true, Ordering::Release);
        Screen { session, palette, dirty, drawn, tail: std::sync::Mutex::new(None) }
    }

    /// A screen with no daemon behind it, fed by hand, for tests.
    #[cfg(test)]
    pub fn detached(size: Size, palette: TerminalColors) -> Screen {
        Screen::detached_waking(size, palette, Arc::default(), || {}, || {})
    }

    /// A screen fed by hand whose notices call `wake`, or `hidden` while no view of `views`
    /// draws it, as an attached one does.
    #[cfg(test)]
    pub fn detached_waking(
        size: Size,
        palette: TerminalColors,
        views: Arc<AtomicU64>,
        wake: impl Fn() + Send + Sync + 'static,
        hidden: impl Fn() + Send + Sync + 'static,
    ) -> Screen {
        let dirty = Arc::new(AtomicBool::new(false));
        let drawn = Drawn::new(views);
        let notify = notify(dirty.clone(), drawn.clone(), wake, hidden);
        let session = Arc::new(Session::new(size.terminal(), notify));
        Screen::new(session, dirty, drawn, palette)
    }

    /// Records that the view being built draws this grid; true when it changed since the last
    /// frame and no view drew it just before, so the frame its output did not ask for is due.
    pub fn drawn_again(&self) -> bool {
        self.drawn.mark() && self.dirty.load(Ordering::Acquire)
    }

    /// Draws bytes as if the program had written them, for tests.
    #[cfg(test)]
    pub fn feed(&self, bytes: &[u8]) {
        self.session.feed(bytes);
    }

    pub fn size(&self) -> Size {
        let size = self.session.size();
        Size { cols: size.cols as u16, rows: size.rows as u16 }
    }

    /// Resizes the grid and tells the daemon, which sizes the program's terminal.
    pub fn resize(&self, size: Size) {
        if size != self.size() {
            self.session.resize(size.terminal());
            self.touch();
        }
    }

    pub fn mode(&self) -> TermMode {
        *self.session.term.lock().mode()
    }

    /// Whether anything changed since the last call. It also lets output that lands while the
    /// frame is drawn ask for the next one.
    pub fn take_dirty(&self) -> bool {
        self.session.frame_started();
        self.dirty.swap(false, Ordering::AcqRel)
    }

    fn touch(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    /// Scrolls the view `lines` into the history (positive) or back toward the live screen.
    pub fn scroll(&self, lines: i32) {
        self.session.term.lock().scroll_display(Scroll::Delta(lines));
        self.touch();
    }

    pub fn scroll_to_bottom(&self) {
        let mut term = self.session.term.lock();
        if term.grid().display_offset() != 0 {
            term.scroll_display(Scroll::Bottom);
            drop(term);
            self.touch();
        }
    }

    /// The last `lines` rows of the live screen that hold text, for the bandeja and the hover
    /// card's "Te está preguntando".
    pub fn last_lines(&self, lines: usize) -> Vec<String> {
        // Output since the last update is not in the kept text yet: a screen no view draws
        // waits for its update, and its prompt must still read as it is.
        let cached = match self.dirty.load(Ordering::Acquire) {
            true => None,
            false => self.tail.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        };
        if let Some(mut out) = cached {
            while out.last().is_some_and(|l| l.is_empty()) {
                out.pop();
            }
            let from = out.len().saturating_sub(lines);
            return out.split_off(from);
        }
        let term = self.session.term.lock();
        let cols = term.columns();
        let mut out: Vec<String> = (0..term.screen_lines())
            .map(|line| {
                let row: String = (0..cols)
                    .map(|col| term.grid()[Point::new(Line(line as i32), Column(col))].c)
                    .collect();
                row.trim_end().to_string()
            })
            .collect();
        while out.last().is_some_and(|l| l.is_empty()) {
            out.pop();
        }
        let from = out.len().saturating_sub(lines);
        out.split_off(from)
    }

    /// Whether nothing was drawn yet: no text, no history and the cursor where it starts, as
    /// a screen hangard has not sent is.
    pub fn untouched(&self) -> bool {
        if !self.last_lines(1).is_empty() {
            return false;
        }
        let term = self.session.term.lock();
        let cursor = term.grid().cursor.point;
        term.grid().history_size() == 0 && cursor.line.0 == 0 && cursor.column.0 == 0
    }

    /// Starts a selection at a cell of the view: `clicks` 1 selects characters, 2 words, 3 lines.
    pub fn select_start(&self, line: usize, col: usize, right_half: bool, clicks: u8) {
        let kind = match clicks {
            1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        let mut term = self.session.term.lock();
        let point = point(&term, line, col);
        let side = if right_half { Side::Right } else { Side::Left };
        term.selection = Some(Selection::new(kind, point, side));
        drop(term);
        self.touch();
    }

    pub fn select_update(&self, line: usize, col: usize, right_half: bool) {
        let mut term = self.session.term.lock();
        let point = point(&term, line, col);
        let side = if right_half { Side::Right } else { Side::Left };
        if let Some(selection) = &mut term.selection {
            selection.update(point, side);
            drop(term);
            self.touch();
        }
    }

    /// How many rows the view is scrolled up into the history.
    pub fn display_offset(&self) -> usize {
        self.session.term.lock().grid().display_offset()
    }

    pub fn select_clear(&self) {
        if self.session.term.lock().selection.take().is_some() {
            self.touch();
        }
    }

    pub fn selection_text(&self) -> Option<String> {
        self.session.term.lock().selection_to_string().filter(|text| !text.is_empty())
    }

    /// The cells on screen as glyphs, with the selection and the cursor, built from nothing.
    #[cfg(test)]
    pub fn view(&self) -> View {
        let mut view = View::default();
        self.build(&mut view, false);
        view
    }

    /// Brings `view` up to date, rebuilding only the rows the program changed since the last
    /// call (and every row when the view moved, the size changed or a selection is shown), and
    /// says which rows those were. The rows' buffers are kept and refilled. Only the window's
    /// own view of a pane calls this, since it consumes what changed.
    pub fn update(&self, view: &mut View) -> Damage {
        self.build(view, true)
    }

    fn build(&self, view: &mut View, track: bool) -> Damage {
        let mut term = self.session.term.lock();
        let offset = term.grid().display_offset();
        let lines = term.screen_lines();
        let cols = term.columns();
        let range = term.selection.as_ref().and_then(|s| s.to_range(&term));
        let reshaped =
            view.rows.len() != lines || view.rows.first().is_some_and(|r| r.len() != cols);
        let every = reshaped || view.offset != offset || range.is_some() || view.selected;
        // alacritty reports the whole screen damaged whenever its output scrolls, also while
        // the view stays still in the history; the rows are compared below instead.
        let partial = match track && !every {
            true => match term.damage() {
                TermDamage::Partial(rows) => {
                    Some(rows.map(|d| d.line).filter(|l| *l < lines).collect())
                }
                TermDamage::Full => None,
            },
            false => None,
        };
        let candidates: Vec<usize> = partial.unwrap_or_else(|| (0..lines).collect());
        if track {
            term.reset_damage();
        }
        let term = &*term;
        view.rows.resize_with(lines, Vec::new);
        // Only the rows whose cells differ from what the view holds are reported, so a row
        // the program wrote again unchanged, or one the view kept while the history grew,
        // keeps its drawing.
        let mut rebuild = Vec::with_capacity(candidates.len());
        let mut fresh = Vec::with_capacity(cols);
        for line in candidates {
            let grid_line = Line(line as i32 - offset as i32);
            let Some(row) = view.rows.get_mut(line) else { continue };
            fresh.clear();
            for col in 0..cols {
                let point = Point::new(grid_line, Column(col));
                let cell = &term.grid()[point];
                let selected = range.is_some_and(|r| r.contains(point));
                fresh.push(self.glyph(cell, term.colors(), selected));
            }
            if *row != fresh {
                std::mem::swap(row, &mut fresh);
                rebuild.push(line);
            }
        }
        let rebuild = &rebuild[..];
        let at = term.grid().cursor.point;
        let shown = at.line.0 + offset as i32;
        let shape = term.cursor_style().shape;
        view.cursor = (term.mode().contains(TermMode::SHOW_CURSOR)
            && shape != CursorShape::Hidden
            && (0..lines as i32).contains(&shown))
        .then(|| Cursor {
            line: shown as usize,
            col: at.column.0,
            width: if term.grid()[at].flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 },
            shape: match shape {
                CursorShape::Beam => CursorKind::Beam,
                CursorShape::Underline => CursorKind::Underline,
                _ => CursorKind::Block,
            },
        });
        let history = term.grid().history_size();
        let row_at = |grid_line: Line| -> Vec<Glyph> {
            (0..cols)
                .map(|col| {
                    let point = Point::new(grid_line, Column(col));
                    let cell = &term.grid()[point];
                    let selected = range.is_some_and(|r| r.contains(point));
                    self.glyph(cell, term.colors(), selected)
                })
                .collect()
        };
        view.above = (offset < history).then(|| row_at(Line(-1 - offset as i32)));
        view.below = (offset > 0).then(|| row_at(Line(lines as i32 - offset as i32)));
        view.offset = offset;
        view.history = history;
        view.selected = range.is_some();
        // The live screen's text, kept for the previews so they never wait on the grid's lock.
        // Only the rows rebuilt are written again, into the strings already there.
        if offset == 0 {
            let mut tail = self.tail.lock().unwrap_or_else(|e| e.into_inner());
            let tail = tail.get_or_insert_with(Vec::new);
            let whole = tail.len() != lines;
            tail.resize_with(lines, String::new);
            let mut write = |line: usize| {
                if let (Some(text), Some(row)) = (tail.get_mut(line), view.rows.get(line)) {
                    text.clear();
                    text.extend(row.iter().map(|g| g.c));
                    text.truncate(text.trim_end().len());
                }
            };
            match whole {
                true => (0..lines).for_each(&mut write),
                false => rebuild.iter().copied().for_each(&mut write),
            }
        } else {
            // The rows built show the history, not the live screen: until the view is back at
            // the bottom the readers of the prompt read the grid itself, never stale text.
            *self.tail.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        match track && !reshaped {
            true => Damage::Rows(rebuild.to_vec()),
            false => Damage::Full,
        }
    }

    /// The word under a cell of the view, followed onto the rows before and after it when the
    /// program's text wrapped there. `None` on a space.
    pub fn word_at(&self, line: usize, col: usize) -> Option<Word> {
        let term = self.session.term.lock();
        let term = &*term;
        let cell = |p: Point| -> &Cell { &term.grid()[p] };
        let spacer = |p: Point| {
            cell(p).flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        };
        let mut at = point(term, line, col);
        if spacer(at) && at.column.0 > 0 {
            at.column.0 -= 1;
        }
        if stops(cell(at).c) {
            return None;
        }
        let last = term.columns() - 1;
        let top = Line(-(term.grid().history_size() as i32));
        let bottom = Line(term.screen_lines() as i32 - 1);
        let wraps = |l: Line| cell(Point::new(l, Column(last))).flags.contains(Flags::WRAPLINE);
        let before = |p: Point| -> Option<Point> {
            if p.column.0 > 0 {
                Some(Point::new(p.line, Column(p.column.0 - 1)))
            } else if p.line > top && wraps(p.line - 1) {
                Some(Point::new(p.line - 1, Column(last)))
            } else {
                None
            }
        };
        let after = |p: Point| -> Option<Point> {
            if p.column.0 < last {
                Some(Point::new(p.line, Column(p.column.0 + 1)))
            } else if p.line < bottom && wraps(p.line) {
                Some(Point::new(p.line + 1, Column(0)))
            } else {
                None
            }
        };
        let mut first = at;
        while let Some(p) = before(first) {
            if !spacer(p) && stops(cell(p).c) {
                break;
            }
            first = p;
        }
        let mut cells = Vec::new();
        let mut index = 0;
        let mut next = Some(first);
        while let Some(here) = next {
            if !spacer(here) {
                if stops(cell(here).c) {
                    break;
                }
                if here == at {
                    index = cells.len();
                }
                cells.push(here);
            }
            next = after(here);
        }
        let text = cells.iter().map(|p| cell(*p).c).collect();
        Some(Word { text, at: index, cells })
    }

    /// The OSC 8 link of a cell of the view and every cell on screen that belongs to it: the
    /// same id and address, as the hyperlink spec groups them.
    pub fn hyperlink_at(&self, line: usize, col: usize) -> Option<(String, Vec<Segment>)> {
        let term = self.session.term.lock();
        let term = &*term;
        let link = term.grid()[point(term, line, col)].hyperlink()?;
        let offset = term.grid().display_offset() as i32;
        let mut segments: Vec<Segment> = Vec::new();
        for row in 0..term.screen_lines() {
            for c in 0..term.columns() {
                let p = Point::new(Line(row as i32 - offset), Column(c));
                if term.grid()[p].hyperlink().as_ref() != Some(&link) {
                    continue;
                }
                match segments.last_mut() {
                    Some(s) if s.line == row && s.end == c => s.end = c + 1,
                    _ => segments.push(Segment { line: row, start: c, end: c + 1 }),
                }
            }
        }
        Some((link.uri().to_string(), segments))
    }

    /// Every match of `pattern` in the history and on screen, oldest first, at most
    /// [`MAX_MATCHES`]. A bad regular expression comes back as its error.
    pub fn find(&self, pattern: &str) -> Result<Vec<Found>, String> {
        self.searcher().find(pattern)
    }

    /// What searches this screen from another thread.
    pub fn searcher(&self) -> Searcher {
        Searcher(self.session.clone())
    }
}

/// Rows searched under one hold of the grid's lock, so output and drawing wait for one chunk
/// at most, never for the whole scrollback.
pub const SEARCH_CHUNK: i32 = 500;

/// Searches a screen's scrollback, from any thread.
pub struct Searcher(Arc<Session>);

impl Searcher {
    /// Every match of `pattern` from the oldest row to the newest, at most [`MAX_MATCHES`].
    pub fn find(&self, pattern: &str) -> Result<Vec<Found>, String> {
        let mut regex = RegexSearch::new(pattern).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        let mut from = -(self.0.term.lock().grid().history_size() as i32);
        loop {
            let term = self.0.term.lock();
            let top = -(term.grid().history_size() as i32);
            let bottom = term.screen_lines() as i32 - 1;
            let last = Column(term.columns() - 1);
            from = from.max(top);
            if from > bottom {
                break;
            }
            // One row more than the chunk, so a match that wraps across its end is whole;
            // only those that start inside the chunk are kept.
            let to = (from + SEARCH_CHUNK).min(bottom);
            let start = Point::new(Line(from), Column(0));
            let end = Point::new(Line(to), last);
            let found = RegexIter::new(start, end, Direction::Right, &term, &mut regex)
                .filter(|m| m.start().line.0 < from + SEARCH_CHUNK || to == bottom);
            out.extend(found.take(MAX_MATCHES - out.len()));
            drop(term);
            if out.len() >= MAX_MATCHES || to == bottom {
                break;
            }
            from += SEARCH_CHUNK;
        }
        Ok(out)
    }
}

impl Screen {
    /// Scrolls so grid line `line` shows, near the middle when it was off screen.
    pub fn reveal(&self, line: Line) {
        let mut term = self.session.term.lock();
        let rows = term.screen_lines() as i32;
        let offset = term.grid().display_offset() as i32;
        if (0..rows).contains(&(line.0 + offset)) {
            return;
        }
        let wanted = (rows / 2 - line.0).clamp(0, term.grid().history_size() as i32);
        term.scroll_display(Scroll::Delta(wanted - offset));
        drop(term);
        self.touch();
    }

    /// Scrolls the view to `offset` rows into the history, for the scrollbar.
    pub fn scroll_to(&self, offset: usize) {
        let mut term = self.session.term.lock();
        let now = term.grid().display_offset() as i32;
        let target = offset.min(term.grid().history_size()) as i32;
        if target != now {
            term.scroll_display(Scroll::Delta(target - now));
            drop(term);
            self.touch();
        }
    }

    /// How far the view is scrolled now and how many rows it shows, for mapping a word's cells.
    /// Where each of the person's messages starts in Claude Code's conversation, as grid lines
    /// (negative in the history): a row whose text starts with `> ` drawn on a background of
    /// its own, Claude Code's user message. A guess about its layout, so it finds nothing
    /// rather than something wrong when that changes.
    pub fn turns(&self) -> Vec<i32> {
        let term = self.session.term.lock();
        let top = -(term.grid().history_size() as i32);
        let bottom = term.screen_lines() as i32;
        let cols = term.columns().min(4);
        let mut out = Vec::new();
        for line in top..bottom {
            let cell = |col: usize| &term.grid()[Point::new(Line(line), Column(col))];
            let Some(col) = (0..cols).find(|c| cell(*c).c != ' ') else { continue };
            let marker = cell(col);
            let background = resolve(&self.palette, marker.bg, term.colors(), false);
            let next = col + 1 < term.columns() && cell(col + 1).c == ' ';
            if marker.c == '>' && next && background != self.palette.background {
                out.push(line);
            }
        }
        out
    }

    /// Where each prompt the shell marked with OSC 133 starts, as grid lines.
    pub fn prompts(&self) -> Vec<i32> {
        let marks = self.session.shell_marks();
        let history = self.session.term.lock().grid().history_size() as i64;
        let lines = marks.commands.iter().map(|c| c.prompt as i64 - history);
        lines.filter_map(|l| i32::try_from(l).ok()).collect()
    }

    /// The prompts the shell marked, each with whether its command failed, for the
    /// scrollbar: 0 the oldest row and 1 the newest.
    pub fn prompt_places(&self) -> Vec<(f32, bool)> {
        let marks = self.session.shell_marks();
        let term = self.session.term.lock();
        let history = term.grid().history_size() as f32;
        let total = (history + term.screen_lines() as f32).max(1.0);
        marks
            .commands
            .iter()
            .map(|c| ((c.prompt as f32) / total, c.exit.is_some_and(|e| e != 0)))
            .filter(|(at, _)| *at <= 1.0)
            .collect()
    }

    /// The rows of the output of the command under row `line` of the view.
    pub fn output_at(&self, line: usize) -> Option<(u64, u64)> {
        self.session.output_at(line)
    }

    pub fn output_text(&self, (first, last): (u64, u64)) -> String {
        self.session.rows_text(first, last)
    }

    pub fn select_output(&self, (first, last): (u64, u64)) {
        self.session.select_rows(first, last);
        self.touch();
    }

    /// The shell's folder, when it said it with OSC 7.
    pub fn cwd(&self) -> Option<String> {
        self.session.shell_marks().cwd
    }

    /// Scrolls so grid line `line` is the view's top row; past the end, back to the live
    /// screen.
    pub fn show_at_top(&self, line: i32) {
        let mut term = self.session.term.lock();
        let history = term.grid().history_size() as i32;
        let wanted = (-line).clamp(0, history);
        let now = term.grid().display_offset() as i32;
        term.scroll_display(Scroll::Delta(wanted - now));
        drop(term);
        self.touch();
    }

    pub fn window(&self) -> (i32, i32) {
        let term = self.session.term.lock();
        (term.grid().display_offset() as i32, term.screen_lines() as i32)
    }

    fn glyph(&self, cell: &Cell, overrides: &Colors, selected: bool) -> Glyph {
        let (c, flags) = (cell.c, cell.flags);
        let bold = flags.contains(Flags::BOLD);
        let mut fg = resolve(&self.palette, cell.fg, overrides, bold);
        let mut bg = resolve(&self.palette, cell.bg, overrides, false);
        if flags.contains(Flags::DIM) {
            fg = dim(fg);
        }
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if selected {
            bg = self.palette.selection;
        }
        let fg = crate::paint::readable(fg, bg);
        let underline = match flags {
            f if f.contains(Flags::DOUBLE_UNDERLINE) => Underline::Double,
            f if f.contains(Flags::UNDERCURL) => Underline::Curly,
            f if f.contains(Flags::DOTTED_UNDERLINE) => Underline::Dotted,
            f if f.contains(Flags::DASHED_UNDERLINE) => Underline::Dashed,
            _ => Underline::Single,
        };
        let underline_color =
            cell.underline_color().map(|c| resolve(&self.palette, c, overrides, false));
        Glyph {
            c: if flags.contains(Flags::HIDDEN) { ' ' } else { c },
            fg,
            bg,
            bold,
            italic: flags.contains(Flags::ITALIC),
            underline: flags.intersects(Flags::ALL_UNDERLINES),
            underline_kind: underline,
            underline_color,
            strike: flags.contains(Flags::STRIKEOUT),
            wide: flags.contains(Flags::WIDE_CHAR),
            spacer: flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
        }
    }
}

/// The rows of `found` inside a view `rows` tall scrolled `offset` into the history.
pub fn spans(found: &Found, offset: i32, rows: i32, cols: usize) -> Vec<Segment> {
    let (first, last) = (*found.start(), *found.end());
    (first.line.0..=last.line.0)
        .filter_map(|grid_line| {
            let shown = grid_line + offset;
            if !(0..rows).contains(&shown) {
                return None;
            }
            let start = if grid_line == first.line.0 { first.column.0 } else { 0 };
            let end = if grid_line == last.line.0 { last.column.0 + 1 } else { cols };
            Some(Segment { line: shown as usize, start, end })
        })
        .collect()
}

/// The cells of characters `from..to` of a word, as segments of a view `rows` tall scrolled
/// `offset` into the history.
pub fn word_segments(word: &Word, from: usize, to: usize, offset: i32, rows: i32) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    for p in word.cells.get(from..to).unwrap_or_default() {
        let shown = p.line.0 + offset;
        if !(0..rows).contains(&shown) {
            continue;
        }
        let (line, col) = (shown as usize, p.column.0);
        match out.last_mut() {
            // A wide character's spacer sits between two characters of the same segment.
            Some(s) if s.line == line && (s.end == col || s.end + 1 == col) => s.end = col + 1,
            _ => out.push(Segment { line, start: col, end: col + 1 }),
        }
    }
    out
}

fn point<T>(term: &Term<T>, line: usize, col: usize) -> Point {
    let line = line.min(term.screen_lines().saturating_sub(1));
    let col = col.min(term.columns().saturating_sub(1));
    viewport_to_point(term.grid().display_offset(), Point::new(line, Column(col)))
}

fn rgba(rgb: Rgb) -> Rgba {
    Rgba { r: rgb.r, g: rgb.g, b: rgb.b, a: 255 }
}

pub(crate) fn dim(color: Rgba) -> Rgba {
    let part = |v: u8| (u16::from(v) * 2 / 3) as u8;
    Rgba { r: part(color.r), g: part(color.g), b: part(color.b), a: color.a }
}

/// A terminal color in the brand palette: the 16 ANSI colors from the tokens, the 256-color cube
/// and grey ramp as xterm defines them, and whatever the program set with OSC 4.
pub fn resolve(palette: &TerminalColors, color: Color, overrides: &Colors, bold: bool) -> Rgba {
    let index = match color {
        Color::Spec(rgb) => return rgba(rgb),
        Color::Indexed(i) => usize::from(i),
        Color::Named(name) => {
            let i = name as usize;
            if bold && i < NamedColor::BrightBlack as usize { i + 8 } else { i }
        }
    };
    if let Some(rgb) = overrides[index] {
        return rgba(rgb);
    }
    match index {
        0..=15 => palette.ansi[index],
        16..=231 => {
            let n = index - 16;
            let step = |v: usize| if v == 0 { 0 } else { (55 + 40 * v) as u8 };
            Rgba { r: step(n / 36), g: step(n / 6 % 6), b: step(n % 6), a: 255 }
        }
        232..=255 => {
            let v = (8 + 10 * (index - 232)) as u8;
            Rgba { r: v, g: v, b: v, a: 255 }
        }
        i if i == NamedColor::Background as usize => palette.background,
        i if i == NamedColor::Cursor as usize => palette.cursor,
        i if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) => {
            dim(palette.ansi[i - NamedColor::DimBlack as usize])
        }
        _ => palette.foreground,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::Tokens;

    fn screen(cols: u16, rows: u16) -> Screen {
        Screen::detached(Size { cols, rows }, Tokens::bundled().unwrap().theme("dark").terminal)
    }

    fn feed(s: &Screen, bytes: &[u8]) {
        s.feed(bytes);
    }

    fn text(view: &View, line: usize) -> String {
        view.rows[line].iter().filter(|g| !g.spacer).map(|g| g.c).collect::<String>()
    }

    #[test]
    fn output_lands_in_the_grid_with_brand_colors() {
        let s = screen(10, 3);
        let palette = Tokens::bundled().unwrap().theme("dark").terminal;
        feed(&s, b"\x1b[31mred\x1b[0m ok\r\n\x1b[1;7mX");
        let view = s.view();
        assert_eq!(text(&view, 0), "red ok    ");
        assert_eq!(view.rows[0][0].fg, palette.ansi[1]);
        assert_eq!(view.rows[0][4].fg, palette.foreground);
        assert_eq!(view.rows[0][4].bg, palette.background);
        let inverse = view.rows[1][0];
        assert!(inverse.bold);
        assert_eq!((inverse.fg, inverse.bg), (palette.background, palette.foreground));
        assert_eq!(
            view.cursor,
            Some(Cursor { line: 1, col: 1, width: 1, shape: CursorKind::Block })
        );
        assert_eq!(s.last_lines(5), ["red ok", "X"]);
    }

    #[test]
    fn wide_characters_take_two_cells_and_the_cube_maps_like_xterm() {
        let s = screen(6, 2);
        feed(&s, "界a\x1b[38;5;196mz\x1b[38;5;244mg".as_bytes());
        let row = &s.view().rows[0];
        assert!(row[0].wide && row[1].spacer && !row[2].wide);
        assert_eq!(row[3].fg, Rgba::rgb(0xFF0000));
        assert_eq!(row[4].fg, Rgba::rgb(0x808080));
    }

    #[test]
    fn scrolling_shows_history_and_a_selection_is_copied_and_drawn() {
        let s = screen(8, 2);
        feed(&s, b"one\r\ntwo\r\nthree");
        assert_eq!(text(&s.view(), 0), "two     ");
        s.scroll(1);
        let view = s.view();
        assert_eq!((view.offset, view.history), (1, 1));
        assert_eq!(text(&view, 0), "one     ");
        assert_eq!(view.cursor, None, "the cursor is below the view");
        s.scroll_to_bottom();
        s.select_start(0, 0, false, 1);
        s.select_update(0, 2, true);
        assert_eq!(s.selection_text().as_deref(), Some("two"));
        let selection = Tokens::bundled().unwrap().theme("dark").terminal.selection;
        assert_eq!(s.view().rows[0][1].bg, selection);
        s.select_clear();
        assert_eq!(s.selection_text(), None);
    }

    #[test]
    fn a_word_wrapped_by_the_program_is_read_whole_from_either_row() {
        let s = screen(10, 4);
        feed(&s, b"ver https://a.io/abc/def ya");
        let from_top = s.word_at(0, 6).unwrap();
        assert_eq!(from_top.text, "https://a.io/abc/def");
        assert_eq!(from_top.at, 2);
        let from_below = s.word_at(1, 3).unwrap();
        assert_eq!(from_below.text, "https://a.io/abc/def");
        assert_eq!(from_below.at, 9, "h t t p s : on the first row, then / / a .");
        let (offset, rows) = s.window();
        let segments = word_segments(&from_top, 0, from_top.text.len(), offset, rows);
        let lines: Vec<(usize, usize, usize)> =
            segments.iter().map(|g| (g.line, g.start, g.end)).collect();
        assert_eq!(lines, [(0, 4, 10), (1, 0, 10), (2, 0, 4)]);
        assert_eq!(s.word_at(0, 3), None, "a space is no word");
        feed(&s, b"\r\n\r\nuno\r\ndos");
        assert_eq!(s.word_at(3, 0).unwrap().text, "dos", "a hard line break ends the word");
    }

    #[test]
    fn an_osc_8_link_covers_its_text_and_every_cell_with_its_id() {
        let s = screen(20, 3);
        feed(&s, b"ver \x1b]8;id=7;https://a.io/x\x07texto\x1b]8;;\x07 y");
        let (uri, segments) = s.hyperlink_at(0, 5).unwrap();
        assert_eq!(uri, "https://a.io/x");
        assert_eq!(segments, [Segment { line: 0, start: 4, end: 9 }]);
        assert_eq!(s.hyperlink_at(0, 10), None);
        assert_eq!(s.hyperlink_at(0, 1), None);
    }

    #[test]
    fn a_search_finds_every_match_in_the_history_and_reveal_scrolls_to_it() {
        let s = screen(12, 5);
        for i in 0..200 {
            feed(&s, format!("line {i}\r\n").as_bytes());
        }
        let found = s.find(r"(?i)line 1[0-9] ").unwrap();
        assert_eq!(found.len(), 10);
        let first = found[0].clone();
        assert!(first.start().line.0 < 0, "line 10 is in the history");
        s.reveal(first.start().line);
        let view = s.view();
        assert!(view.offset > 0);
        let (offset, rows) = s.window();
        let shown = spans(&first, offset, rows, 12);
        assert_eq!(shown.len(), 1);
        assert_eq!(text(&view, shown[0].line).trim_end(), "line 10");
        assert!(s.find("(").is_err(), "a bad regular expression says so");
        s.scroll_to(0);
        assert_eq!(s.display_offset(), 0);
    }

    #[test]
    fn a_search_in_chunks_finds_every_match_once_even_across_a_chunk_edge() {
        let s = screen(10, 5);
        for i in 0..1500 {
            feed(&s, format!("n{i:04}\r\n").as_bytes());
        }
        // A word wrapped across rows, wherever the chunk edges fall.
        feed(&s, b"abcdefghijklmnopqrst\r\n");
        let found = s.searcher().find("n1[0-9]{3}").unwrap();
        assert_eq!(found.len(), 500, "n1000 to n1499, each once");
        assert_eq!(s.searcher().find("jklm").unwrap().len(), 1, "the wrapped word");
        let lines: Vec<i32> = found.iter().map(|m| m.start().line.0).collect();
        assert!(lines.windows(2).all(|w| w[0] < w[1]), "oldest first, none twice");
    }

    #[test]
    fn the_rows_beside_the_screen_come_with_the_view_for_pixel_scrolling() {
        let s = screen(6, 2);
        feed(&s, b"one\r\ntwo\r\nthree\r\nfour");
        let live = s.view();
        assert_eq!(live.above.as_ref().map(|r| r[0].c), Some('t'), "the row above is two");
        assert!(live.below.is_none(), "nothing under the live screen");
        s.scroll(2);
        let up = s.view();
        assert!(up.above.is_none(), "the history ends at one");
        assert_eq!(up.below.as_ref().map(|r| r[1].c), Some('h'), "three is below");
    }

    #[test]
    fn an_update_rebuilds_only_the_rows_the_program_changed() {
        let s = screen(20, 24);
        let mut view = View::default();
        assert_eq!(s.update(&mut view), Damage::Full, "the first update draws everything");
        feed(&s, b"\x1b[10;1Hspinner");
        let Damage::Rows(rows) = s.update(&mut view) else { panic!("only some rows changed") };
        assert!(rows.contains(&9) && rows.len() <= 2, "the written row and the cursor's: {rows:?}");
        let text: String = view.rows[9].iter().map(|g| g.c).collect();
        assert!(text.starts_with("spinner"));
        assert_eq!(view, s.view(), "the same as a view built from nothing");
        s.select_start(9, 0, false, 1);
        s.select_update(9, 3, true);
        assert_eq!(s.update(&mut view), Damage::Rows(vec![9]), "only the selected row redraws");
        assert_eq!(s.last_lines(1), ["spinner"], "the previews read the kept text");
    }

    #[test]
    fn the_kept_text_follows_partial_updates_and_scrolling() {
        let s = screen(20, 4);
        let mut view = View::default();
        feed(&s, b"uno\r\ndos\r\ntres");
        let _ = s.update(&mut view);
        assert_eq!(s.last_lines(4), ["uno", "dos", "tres"]);
        feed(&s, b"\x1b[2;1Hdoce  ");
        assert!(matches!(s.update(&mut view), Damage::Rows(_)), "a partial update");
        assert_eq!(s.last_lines(4), ["uno", "doce", "tres"], "the changed row, trimmed");
        feed(&s, b"\x1b[4;1H\r\ncinco\r\nseis");
        let _ = s.update(&mut view);
        assert_eq!(s.last_lines(4), ["tres", "", "cinco", "seis"], "scrolled with the screen");
    }

    #[test]
    fn the_live_screen_reads_as_it_is_while_the_view_is_scrolled_up() {
        let s = screen(10, 4);
        for n in 0..20 {
            feed(&s, format!("line {n}\r\n").as_bytes());
        }
        let mut view = View::default();
        let _ = s.update(&mut view);
        s.scroll(3);
        let _ = s.update(&mut view);
        feed(&s, b"prompt");
        let _ = s.update(&mut view);
        assert_eq!(s.last_lines(1), ["prompt"], "what the program drew, not the text kept before");
        s.scroll_to_bottom();
        let _ = s.update(&mut view);
        assert_eq!(s.last_lines(1), ["prompt"], "and the same once back at the bottom");
    }

    #[test]
    fn output_below_a_view_scrolled_up_redraws_the_same_rows_as_a_fresh_view() {
        let (s, mut view) = scrolled(6);
        feed(&s, b"more 1\r\nmore 2\r\n");
        let _ = s.update(&mut view);
        assert_eq!(view.offset, 8, "the view moves along with the output");
        assert_eq!(view, s.view(), "the same as a view built from nothing");
    }

    #[test]
    fn output_below_a_view_scrolled_up_changes_no_row_it_shows() {
        let (s, mut view) = scrolled(6);
        feed(&s, b"more 1\r\nmore 2\r\n");
        assert_eq!(s.update(&mut view), Damage::Rows(vec![]), "the rows shown stay as they were");
    }

    #[test]
    fn a_row_written_again_with_the_same_text_is_not_reported() {
        let s = screen(20, 6);
        let mut view = View::default();
        feed(&s, b"\x1b[3;1Hprompt> abc");
        let _ = s.update(&mut view);
        feed(&s, b"\x1b[2;1H\x1b[K\x1b[3;1Hprompt> abcd");
        assert_eq!(s.update(&mut view), Damage::Rows(vec![2]), "only the row whose text changed");
        assert_eq!(view, s.view());
    }

    #[test]
    fn scrolling_the_view_reports_the_rows_whose_text_moved() {
        let (s, mut view) = scrolled(2);
        s.scroll(1);
        assert_eq!(s.update(&mut view), Damage::Rows(vec![0, 1, 2, 3]));
        assert_eq!(view, s.view());
        s.scroll(-1);
        let _ = s.update(&mut view);
        assert_eq!(view, s.view(), "and back");
    }

    /// Twenty numbered lines on a 10x4 screen, scrolled up `rows`, with a view kept updated.
    fn scrolled(rows: i32) -> (Screen, View) {
        let s = screen(10, 4);
        for n in 0..20 {
            feed(&s, format!("line {n}\r\n").as_bytes());
        }
        s.scroll(rows);
        let mut view = View::default();
        let _ = s.update(&mut view);
        (s, view)
    }

    #[test]
    fn a_live_row_rewritten_and_pushed_into_the_history_shows_its_new_text() {
        let (s, mut view) = scrolled(2);
        feed(&s, b"\x1b[1;1HCHANGED\x1b[4;1Hnew\r\n");
        let _ = s.update(&mut view);
        assert_eq!(view, s.view());
    }

    #[test]
    fn leaving_the_alternate_screen_from_the_top_of_the_history_redraws_every_row() {
        let (s, mut view) = scrolled(1000);
        feed(&s, b"\x1b[?1049halt\x1b[?1049l");
        let _ = s.update(&mut view);
        assert_eq!(view, s.view(), "entering");
        feed(&s, b"\x1b[?1049h");
        let _ = s.update(&mut view);
        feed(&s, b"\x1b[?1049l");
        let _ = s.update(&mut view);
        assert_eq!(view, s.view(), "leaving");
    }

    #[test]
    fn a_new_background_with_output_in_the_same_frame_recolors_the_history_rows() {
        let (s, mut view) = scrolled(6);
        feed(&s, b"\x1b]11;#ff0000\x07more\r\n");
        let _ = s.update(&mut view);
        assert_eq!(view, s.view());
    }

    #[test]
    fn output_marks_the_screen_dirty_once_per_frame() {
        let s = screen(4, 2);
        assert!(s.take_dirty());
        assert!(!s.take_dirty());
        for _ in 0..100 {
            feed(&s, b"x");
        }
        assert!(s.take_dirty());
        assert!(!s.take_dirty());
        s.resize(Size { cols: 6, rows: 3 });
        assert!(s.take_dirty());
        assert_eq!(s.view().rows.len(), 3);
        assert_eq!(s.size(), Size { cols: 6, rows: 3 });
    }

    /// A screen on the window's count of views that counts what woke the window and what
    /// waited for it.
    fn counted() -> (Screen, Arc<AtomicU64>, Arc<AtomicU64>, Arc<AtomicU64>) {
        let views = Arc::new(AtomicU64::new(0));
        let (woke, waited) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let (w, h) = (woke.clone(), waited.clone());
        let palette = Tokens::bundled().unwrap().theme("dark").terminal;
        let s = Screen::detached_waking(
            Size { cols: 20, rows: 4 },
            palette,
            views.clone(),
            move || {
                w.fetch_add(1, Ordering::Relaxed);
            },
            move || {
                h.fetch_add(1, Ordering::Relaxed);
            },
        );
        (s, views, woke, waited)
    }

    #[test]
    fn output_of_a_grid_no_view_draws_waits_and_its_next_drawing_asks_for_the_frame() {
        let (s, views, woke, waited) = counted();
        feed(&s, b"uno");
        assert_eq!((woke.load(Ordering::Relaxed), waited.load(Ordering::Relaxed)), (1, 0));
        assert!(s.take_dirty());
        // The view that drew it and the next one, which did not.
        views.fetch_add(1, Ordering::Relaxed);
        assert!(!s.drawn_again(), "drawn by the view before: nothing was missed");
        feed(&s, b" dos");
        assert_eq!(woke.load(Ordering::Relaxed), 2, "on screen, output wakes the window");
        // The window takes each frame's output; until then the session tells nothing more.
        assert!(s.take_dirty());
        views.fetch_add(2, Ordering::Relaxed);
        feed(&s, b" tres");
        assert_eq!(woke.load(Ordering::Relaxed), 2, "no recent view drew it: it does not wake");
        assert_eq!(waited.load(Ordering::Relaxed), 1, "it waits for the window instead");
        feed(&s, b"\x07");
        assert_eq!(woke.load(Ordering::Relaxed), 3, "a bell wakes the window all the same");
        views.fetch_add(1, Ordering::Relaxed);
        assert!(s.drawn_again(), "drawn again with output it never showed: its frame is due");
        assert!(!s.drawn_again(), "asked once per view");
        assert!(s.take_dirty());
        feed(&s, b" cuatro");
        assert_eq!(woke.load(Ordering::Relaxed), 4, "back on screen, output wakes it again");
    }

    #[test]
    fn the_prompt_reads_output_that_came_after_the_last_update() {
        let s = screen(20, 4);
        let mut view = View::default();
        feed(&s, b"uno\r\n> ");
        assert!(s.take_dirty());
        let _ = s.update(&mut view);
        assert_eq!(s.last_lines(1), [">"], "the kept text");
        feed(&s, b"hola");
        assert_eq!(s.last_lines(1), ["> hola"], "what the grid holds, before any update");
    }
}
