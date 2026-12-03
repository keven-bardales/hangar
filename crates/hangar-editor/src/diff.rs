//! The review: every changed file's diff one after the other, side by side or inline, with
//! unchanged stretches folded, "Visto" marks, and keys to walk hunks and files. This module
//! holds the state and the row layout; `diff_view` draws it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use hangar_files::Viewed;
use hangar_files::diff::{self, FileDiff, Hunk, Kind};
use hangar_files::stage::HunkAt;
use iced::keyboard::key::{Named, Physical};
use iced::keyboard::{Key, Modifiers};
use iced::{Size, Task};

use crate::editor::Metrics;
use crate::highlight::{self, Span};
use crate::language::Lang;
use crate::theme::Theme;

/// Unchanged lines kept beside a change when a gap is folded; git already gives three.
pub const FILTER_INPUT: &str = "hangar-editor-review-filter";

/// How wide the action at the right end of a hunk's header row is, where a click runs it.
pub const HUNK_ACTION_W: f32 = 170.0;

/// What a hunk's header offers in this review: staging it from the uncommitted changes, or
/// taking it back out of the staged ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkAction {
    Stage,
    Unstage,
}

impl HunkAction {
    pub fn label(self) -> &'static str {
        match self {
            HunkAction::Stage => "Preparar este bloque",
            HunkAction::Unstage => "Quitar de preparados",
        }
    }
}

/// One file of the review, with what the host knows beyond the patch.
#[derive(Clone, Debug)]
pub struct ReviewFile {
    pub diff: FileDiff,
    /// The mode change git reported, such as ("100644", "100755").
    pub mode: Option<(String, String)>,
    /// The new file's lines, when the host has read them; folded gaps open only with them.
    pub text: Option<Vec<String>>,
}

impl ReviewFile {
    pub fn new(diff: FileDiff) -> ReviewFile {
        ReviewFile { diff, mode: None, text: None }
    }
}

/// What a row of the review shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffRow {
    /// The sticky band with the path, the counts and the "Visto" box.
    FileHeader {
        file: usize,
    },
    /// A line under the header for a file with no text diff to show.
    Notice {
        file: usize,
        notice: Notice,
    },
    /// Unchanged lines `start..=end` of the new file, folded; `before_hunk` is `None` after the
    /// last hunk.
    Gap {
        file: usize,
        start: u32,
        end: u32,
        old_start: u32,
    },
    Hunk {
        file: usize,
        hunk: usize,
    },
    /// Inline: one line of a hunk.
    Line {
        file: usize,
        hunk: usize,
        line: usize,
    },
    /// Side by side: the old line on the left, the new one on the right.
    Split {
        file: usize,
        hunk: usize,
        left: Option<usize>,
        right: Option<usize>,
    },
    /// An unchanged line shown after its gap was opened.
    Context {
        file: usize,
        old: u32,
        new: u32,
    },
    /// Air between two files.
    Spacer,
}

impl DiffRow {
    pub fn file(&self) -> Option<usize> {
        match *self {
            DiffRow::FileHeader { file }
            | DiffRow::Notice { file, .. }
            | DiffRow::Gap { file, .. }
            | DiffRow::Hunk { file, .. }
            | DiffRow::Line { file, .. }
            | DiffRow::Split { file, .. }
            | DiffRow::Context { file, .. } => Some(file),
            DiffRow::Spacer => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Binary,
    /// Too many changed lines to draw at once: the host loads it on request.
    Large,
    /// Renamed with no change inside.
    RenameOnly,
    Mode,
    /// Added or deleted with no lines (an empty file).
    Empty,
}

/// The row layout of a review. `open` holds the gaps opened, by (file, first line); `folded`
/// the files shown as their header only.
pub fn layout(
    files: &[ReviewFile],
    split: bool,
    open: &HashSet<(usize, u32)>,
    folded: &HashSet<usize>,
) -> Vec<DiffRow> {
    let mut rows = Vec::new();
    for (f, file) in files.iter().enumerate() {
        if f > 0 {
            rows.push(DiffRow::Spacer);
        }
        rows.push(DiffRow::FileHeader { file: f });
        if folded.contains(&f) {
            continue;
        }
        let d = &file.diff;
        if file.mode.is_some() {
            rows.push(DiffRow::Notice { file: f, notice: Notice::Mode });
        }
        if d.binary {
            rows.push(DiffRow::Notice { file: f, notice: Notice::Binary });
            continue;
        }
        if d.truncated {
            rows.push(DiffRow::Notice { file: f, notice: Notice::Large });
            continue;
        }
        if d.hunks.is_empty() {
            let notice = if d.from.is_some() { Notice::RenameOnly } else { Notice::Empty };
            if file.mode.is_none() || d.from.is_some() {
                rows.push(DiffRow::Notice { file: f, notice });
            }
            continue;
        }
        let total = file.text.as_ref().map(|t| t.len() as u32);
        let gaps = d.gaps(total);
        let push_gap = |rows: &mut Vec<DiffRow>, gap: &diff::Gap, delta: i64| {
            let old_start = (i64::from(gap.new_start) - delta).max(1) as u32;
            if open.contains(&(f, gap.new_start)) && file.text.is_some() {
                for (k, new) in (gap.new_start..=gap.new_end).enumerate() {
                    rows.push(DiffRow::Context { file: f, old: old_start + k as u32, new });
                }
            } else {
                rows.push(DiffRow::Gap {
                    file: f,
                    start: gap.new_start,
                    end: gap.new_end,
                    old_start,
                });
            }
        };
        for (h, hunk) in d.hunks.iter().enumerate() {
            if let Some(gap) = gaps.iter().find(|g| g.before_hunk == Some(h)) {
                let delta = i64::from(hunk.new_start) - i64::from(hunk.old_start);
                push_gap(&mut rows, gap, delta);
            }
            rows.push(DiffRow::Hunk { file: f, hunk: h });
            if split {
                for r in diff::split_rows(hunk) {
                    rows.push(DiffRow::Split { file: f, hunk: h, left: r.left, right: r.right });
                }
            } else {
                for line in 0..hunk.lines.len() {
                    rows.push(DiffRow::Line { file: f, hunk: h, line });
                }
            }
        }
        if let (Some(gap), Some(last)) =
            (gaps.iter().find(|g| g.before_hunk.is_none()), d.hunks.last())
        {
            let delta = i64::from(last.new_start + last.new_count)
                - i64::from(last.old_start + last.old_count);
            push_gap(&mut rows, gap, delta);
        }
    }
    rows
}

/// The colours of both sides of one file, by line number.
#[derive(Clone, Debug, Default)]
pub struct FileColors {
    pub old: HashMap<u32, Vec<Span>>,
    pub new: HashMap<u32, Vec<Span>>,
}

/// Colours a file's two sides: the old side from its context and removed lines, the new side
/// from the whole new file when the host gave it, else from its context and added lines.
pub fn colors(file: &ReviewFile) -> FileColors {
    let lang = Lang::from_path(std::path::Path::new(&file.diff.path));
    let mut out = FileColors::default();
    if lang == Lang::Plain {
        return out;
    }
    let side = |pick: &dyn Fn(&Hunk) -> Vec<(u32, &str)>| -> HashMap<u32, Vec<Span>> {
        let mut numbers = Vec::new();
        let mut text = String::new();
        for hunk in &file.diff.hunks {
            for (n, line) in pick(hunk) {
                numbers.push(n);
                text.push_str(line);
                text.push('\n');
            }
        }
        let spans = highlight::highlight_text(lang, &text);
        numbers.into_iter().zip(spans).collect()
    };
    out.old = side(&|h: &Hunk| {
        h.lines
            .iter()
            .filter(|l| l.kind != Kind::Added)
            .filter_map(|l| Some((l.old?, l.text.as_str())))
            .collect()
    });
    out.new = match &file.text {
        Some(lines) => {
            let spans = highlight::highlight_text(lang, &lines.join("\n"));
            spans.into_iter().enumerate().map(|(i, s)| (i as u32 + 1, s)).collect()
        }
        None => side(&|h: &Hunk| {
            h.lines
                .iter()
                .filter(|l| l.kind != Kind::Removed)
                .filter_map(|l| Some((l.new?, l.text.as_str())))
                .collect()
        }),
    };
    out
}

#[derive(Clone, Debug)]
pub enum DiffMessage {
    Key {
        key: Key,
        physical: Physical,
        modifiers: Modifiers,
    },
    /// A click on screen row `row` at `x` pixels, with the click count.
    Press {
        row: usize,
        x: f32,
        clicks: u8,
    },
    Wheel(f32),
    Resized(Size),
    Filter(String),
    /// A file picked in the changed-files tree.
    Reveal(usize),
    ToggleViewed(usize),
    SetSplit(bool),
    /// "Archivo completo" (`true`) or "Solo el diff" (`false`): every unchanged stretch open, in
    /// every file and in files loaded later, or only the changes with their context.
    SetFull(bool),
    ExpandAll,
    ScrollTo(f32),
}

/// What only the host can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffOutcome {
    /// Enter or a double click: open the file in an editor at a line of the new file.
    Open { path: PathBuf, line: u32 },
    /// Persist a "Visto" mark (the daemon's `SetViewed`).
    Viewed { path: String, viewed: bool },
    /// A gap was opened on a file whose text the review does not have: read it and call
    /// `set_text`.
    NeedText { file: usize, path: String },
    /// A file too large to list was opened: load it alone (`review::file`) and `replace_file`.
    LoadFile { file: usize, path: String },
    /// "Preparar este bloque" or "Quitar de preparados": the host applies the hunk to the
    /// index (`hangar_files::stage::apply_hunk`) and reads the review again.
    Hunk { path: String, at: HunkAt, action: HunkAction },
}

/// Below this width of the diff itself, "Lado a lado" draws in line: two columns of a
/// narrow pane cut every line in half. The choice comes back when the pane is wide again.
pub const SPLIT_MIN_WIDTH: f32 = 640.0;

pub struct DiffView {
    pub(crate) files: Vec<ReviewFile>,
    pub(crate) viewed: Viewed,
    /// Whether the diff is drawn side by side now: what was chosen, when there is room.
    pub split: bool,
    /// What "Lado a lado" and "En línea" chose.
    pub wanted_split: bool,
    /// "Archivo completo": every gap of every file with text is drawn open.
    pub full: bool,
    pub(crate) open: HashSet<(usize, u32)>,
    pub(crate) folded: HashSet<usize>,
    pub(crate) rows: Vec<DiffRow>,
    pub(crate) top: usize,
    /// The row the keyboard is on.
    pub(crate) current: usize,
    pub(crate) size: Size,
    pub theme: Theme,
    pub metrics: Metrics,
    pub(crate) colors: Vec<Option<FileColors>>,
    pub(crate) filter: String,
    pub title: String,
    pub(crate) cache: crate::placed::PlacedCache,
    pub(crate) hunk_action: Option<HunkAction>,
}

impl DiffView {
    /// Draws side by side only when it was chosen and the diff is wide enough for it.
    fn fit_split(&mut self) {
        let split = self.wanted_split && self.size.width >= SPLIT_MIN_WIDTH;
        if split != self.split {
            self.split = split;
            self.relayout();
        }
    }

    pub fn new(
        title: impl Into<String>,
        files: Vec<FileDiff>,
        viewed: Viewed,
        theme: Theme,
    ) -> DiffView {
        let files: Vec<ReviewFile> = files.into_iter().map(ReviewFile::new).collect();
        let folded = files
            .iter()
            .enumerate()
            .filter(|(_, f)| viewed.is_viewed(&f.diff))
            .map(|(i, _)| i)
            .collect();
        let mut view = DiffView {
            colors: vec![None; files.len()],
            files,
            viewed,
            split: true,
            wanted_split: true,
            full: false,
            open: HashSet::new(),
            folded,
            rows: Vec::new(),
            top: 0,
            current: 0,
            size: Size::new(900.0, 600.0),
            theme,
            metrics: Metrics::default(),
            filter: String::new(),
            title: title.into(),
            cache: Default::default(),
            hunk_action: None,
        };
        view.relayout();
        view
    }

    pub fn files(&self) -> &[ReviewFile] {
        &self.files
    }

    pub fn rows(&self) -> &[DiffRow] {
        &self.rows
    }

    pub fn viewed(&self) -> &Viewed {
        &self.viewed
    }

    pub fn progress(&self) -> (usize, usize) {
        let diffs: Vec<FileDiff> = self.files.iter().map(|f| f.diff.clone()).collect();
        self.viewed.progress(&diffs)
    }

    /// The file at `path` in this review, for answers that come back after the list may have
    /// been read again.
    pub fn file_index(&self, path: &str) -> Option<usize> {
        self.files.iter().position(|f| f.diff.path == path)
    }

    /// What each hunk's header offers; `None` (a commit, a branch) offers nothing.
    pub fn set_hunk_action(&mut self, action: Option<HunkAction>) {
        self.hunk_action = action;
        self.cache.clear();
    }

    pub fn hunk_action(&self) -> Option<HunkAction> {
        self.hunk_action
    }

    /// The hunk action for the hunk a row belongs to, by the hunk's own lines, so a row
    /// index that outlived a reload gives nothing rather than another hunk.
    fn hunk_outcome(&self, row: usize) -> Option<DiffOutcome> {
        let action = self.hunk_action?;
        let (file, hunk) = match *self.rows.get(row)? {
            DiffRow::Hunk { file, hunk }
            | DiffRow::Line { file, hunk, .. }
            | DiffRow::Split { file, hunk, .. } => (file, hunk),
            _ => return None,
        };
        let diff = &self.files.get(file)?.diff;
        let h = diff.hunks.get(hunk)?;
        Some(DiffOutcome::Hunk { path: diff.path.clone(), at: HunkAt::of(h), action })
    }

    pub fn is_viewed(&self, file: usize) -> bool {
        self.files.get(file).is_some_and(|f| self.viewed.is_viewed(&f.diff))
    }

    /// Gives the new text of a file, so its gaps can open and its colours use the whole file.
    pub fn set_text(&mut self, file: usize, text: &str) {
        if let Some(f) = self.files.get_mut(file) {
            f.text = Some(text.lines().map(str::to_string).collect());
            self.colors[file] = None;
            self.relayout();
        }
    }

    pub fn set_mode(&mut self, file: usize, old: &str, new: &str) {
        if let Some(f) = self.files.get_mut(file) {
            f.mode = Some((old.to_string(), new.to_string()));
            self.relayout();
        }
    }

    /// Swaps in a file loaded alone, such as one too large for the first listing.
    pub fn replace_file(&mut self, file: usize, diff: FileDiff) {
        if let Some(f) = self.files.get_mut(file) {
            f.diff = diff;
            self.colors[file] = None;
            self.relayout();
        }
    }

    pub(crate) fn visible_rows(&self) -> usize {
        (self.size.height / self.metrics.cell_h).floor().max(1.0) as usize
    }

    fn relayout(&mut self) {
        let anchor = self.rows.get(self.top).copied();
        if self.full {
            self.open_every_gap();
        }
        self.rows = layout(&self.files, self.split, &self.open, &self.folded);
        if let Some(anchor) = anchor {
            // Keep the same file at the top after a fold or a mode switch.
            if let Some(file) = anchor.file() {
                let header = self.header_row(file);
                if self.top >= self.rows.len() || self.rows[self.top].file() != Some(file) {
                    self.top = header;
                }
            }
        }
        self.top = self.top.min(self.rows.len().saturating_sub(1));
        self.current = self.current.min(self.rows.len().saturating_sub(1));
        self.ensure_colors();
        self.cache.clear();
    }

    /// Marks open every gap of every file whose text the review has.
    fn open_every_gap(&mut self) {
        for (f, file) in self.files.iter().enumerate() {
            let Some(text) = &file.text else { continue };
            for gap in file.diff.gaps(Some(text.len() as u32)) {
                self.open.insert((f, gap.new_start));
            }
        }
    }

    /// The files whose text "Archivo completo" still needs from the host.
    fn missing_text(&self) -> Vec<DiffOutcome> {
        self.files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.text.is_none() && !f.diff.binary && !f.diff.truncated)
            .filter(|(_, f)| !f.diff.hunks.is_empty())
            .map(|(file, f)| DiffOutcome::NeedText { file, path: f.diff.path.clone() })
            .collect()
    }

    /// Colours the files on screen that have none yet.
    pub(crate) fn ensure_colors(&mut self) {
        let end = (self.top + self.visible_rows() + 1).min(self.rows.len());
        let files: HashSet<usize> =
            self.rows[self.top.min(end)..end].iter().filter_map(DiffRow::file).collect();
        for f in files {
            if self.colors[f].is_none() && !self.files[f].diff.truncated {
                self.colors[f] = Some(colors(&self.files[f]));
            }
        }
    }

    pub(crate) fn header_row(&self, file: usize) -> usize {
        self.rows.iter().position(|r| *r == DiffRow::FileHeader { file }).unwrap_or(0)
    }

    /// The file of the current row, or of the top row.
    pub fn current_file(&self) -> Option<usize> {
        self.rows
            .get(self.current)
            .and_then(DiffRow::file)
            .or_else(|| self.rows.get(self.top).and_then(DiffRow::file))
    }

    fn scroll_to_row(&mut self, row: usize) {
        self.current = row;
        // The header of the file stays pinned, so the row goes one below the top.
        self.top = row.saturating_sub(1);
        self.ensure_colors();
    }

    fn step_hunk(&mut self, forward: bool) {
        let start = self.current;
        let is_hunk = |r: &DiffRow| matches!(r, DiffRow::Hunk { .. });
        let found = if forward {
            self.rows.iter().enumerate().skip(start + 1).find(|(_, r)| is_hunk(r)).map(|(i, _)| i)
        } else {
            self.rows.get(..start).and_then(|rows| rows.iter().rposition(is_hunk))
        };
        if let Some(row) = found {
            self.scroll_to_row(row);
        }
    }

    fn step_file(&mut self, forward: bool) {
        let file = self.current_file().unwrap_or(0);
        let target = if forward { file + 1 } else { file.saturating_sub(1) };
        if target < self.files.len() {
            let row = self.header_row(target);
            self.current = row;
            self.top = row;
            self.ensure_colors();
        }
    }

    /// "Visto": marks or clears a file, folds it when marked and moves to the next unviewed
    /// file, as GitHub does.
    pub fn toggle_viewed(&mut self, file: usize) -> Option<DiffOutcome> {
        let f = self.files.get(file)?;
        let viewed = !self.viewed.is_viewed(&f.diff);
        self.viewed.set(&f.diff, viewed);
        let path = f.diff.path.clone();
        if viewed {
            self.folded.insert(file);
        } else {
            self.folded.remove(&file);
        }
        self.relayout();
        if viewed {
            let next = (file + 1..self.files.len()).chain(0..file).find(|i| !self.is_viewed(*i));
            if let Some(next) = next {
                let row = self.header_row(next);
                self.current = row;
                self.top = row;
            } else {
                let row = self.header_row(file);
                self.current = row;
            }
            self.ensure_colors();
        }
        Some(DiffOutcome::Viewed { path, viewed })
    }

    fn open_gap(&mut self, row: usize) -> Option<DiffOutcome> {
        let DiffRow::Gap { file, start, .. } = *self.rows.get(row)? else { return None };
        if self.files[file].text.is_none() {
            return Some(DiffOutcome::NeedText { file, path: self.files[file].diff.path.clone() });
        }
        self.open.insert((file, start));
        self.relayout();
        None
    }

    fn expand_file(&mut self, file: usize) -> Option<DiffOutcome> {
        if self.files[file].text.is_none() {
            return Some(DiffOutcome::NeedText { file, path: self.files[file].diff.path.clone() });
        }
        let starts: Vec<u32> = self
            .rows
            .iter()
            .filter_map(|r| match r {
                DiffRow::Gap { file: f, start, .. } if *f == file => Some(*start),
                _ => None,
            })
            .collect();
        for start in starts {
            self.open.insert((file, start));
        }
        self.relayout();
        None
    }

    /// The new-file line a row stands for, for Enter and double clicks.
    fn new_line_of(&self, row: usize) -> Option<(String, u32)> {
        let r = *self.rows.get(row)?;
        let file = r.file()?;
        let d = &self.files[file].diff;
        let line = match r {
            DiffRow::Line { hunk, line, .. } => {
                let l = &d.hunks[hunk].lines[line];
                l.new.or(l.old)?
            }
            DiffRow::Split { hunk, left, right, .. } => {
                let h = &d.hunks[hunk];
                right.and_then(|i| h.lines[i].new).or_else(|| left.and_then(|i| h.lines[i].old))?
            }
            DiffRow::Context { new, .. } => new,
            DiffRow::Gap { start, .. } => start,
            DiffRow::Hunk { hunk, .. } => d.hunks[hunk].new_start,
            _ => 1,
        };
        Some((d.path.clone(), line))
    }

    pub fn update(&mut self, message: DiffMessage) -> (Task<DiffMessage>, Vec<DiffOutcome>) {
        let mut out = Vec::new();
        let mut task = Task::none();
        match message {
            DiffMessage::Key { key, physical, modifiers } => {
                let letter = key.to_latin(physical).map(|c| c.to_ascii_lowercase());
                let alt = modifiers.alt();
                let page = self.visible_rows().saturating_sub(2).max(1);
                match (&key, letter) {
                    (Key::Named(Named::ArrowDown), _) if alt => self.step_file(true),
                    (Key::Named(Named::ArrowUp), _) if alt => self.step_file(false),
                    (Key::Named(Named::ArrowDown), _) => self.move_current(1),
                    (Key::Named(Named::ArrowUp), _) => self.move_current(-1),
                    (Key::Named(Named::PageDown), _) | (Key::Named(Named::Space), _) => {
                        self.scroll(page as isize)
                    }
                    (Key::Named(Named::PageUp), _) => self.scroll(-(page as isize)),
                    (Key::Named(Named::Home), _) => self.scroll_to_row(0),
                    (Key::Named(Named::End), _) => {
                        self.scroll_to_row(self.rows.len().saturating_sub(1))
                    }
                    (Key::Named(Named::Enter), _) => {
                        if let Some(DiffRow::Gap { .. }) = self.rows.get(self.current) {
                            out.extend(self.open_gap(self.current));
                        } else if let Some(DiffRow::FileHeader { file }) =
                            self.rows.get(self.current).copied()
                        {
                            self.toggle_fold(file);
                        } else if let Some((path, line)) = self.new_line_of(self.current) {
                            out.push(DiffOutcome::Open { path: PathBuf::from(path), line });
                        }
                    }
                    (_, Some('n')) if !modifiers.control() => self.step_hunk(true),
                    (_, Some('p')) if !modifiers.control() => self.step_hunk(false),
                    (_, Some('v')) if !modifiers.control() => {
                        if let Some(file) = self.current_file() {
                            out.extend(self.toggle_viewed(file));
                        }
                    }
                    (_, Some('s')) if !modifiers.control() => {
                        self.wanted_split = !self.split;
                        self.fit_split();
                    }
                    (_, Some('a')) if !modifiers.control() => {
                        out.extend(self.hunk_outcome(self.current));
                    }
                    (_, Some('e')) if !modifiers.control() => {
                        if let Some(file) = self.current_file() {
                            out.extend(self.expand_file(file));
                        }
                    }
                    (_, Some('t')) if !modifiers.control() => {
                        task = iced::widget::operation::focus(FILTER_INPUT)
                    }
                    _ => {}
                }
            }
            DiffMessage::Press { row, x, clicks } => {
                let index = self.row_at_screen(row);
                if let Some(index) = index {
                    self.current = index;
                    match self.rows[index] {
                        DiffRow::FileHeader { file } => {
                            // The "Visto" box sits at the right end of the header.
                            if x > self.size.width - 90.0 {
                                out.extend(self.toggle_viewed(file));
                            } else {
                                self.toggle_fold(file);
                            }
                        }
                        DiffRow::Gap { .. } => out.extend(self.open_gap(index)),
                        DiffRow::Hunk { .. }
                            if x > self.size.width - 12.0 - HUNK_ACTION_W
                                && self.hunk_action.is_some() =>
                        {
                            out.extend(self.hunk_outcome(index));
                        }
                        DiffRow::Notice { file, notice: Notice::Large } => {
                            out.push(DiffOutcome::LoadFile {
                                file,
                                path: self.files[file].diff.path.clone(),
                            });
                        }
                        _ if clicks >= 2 => {
                            if let Some((path, line)) = self.new_line_of(index) {
                                out.push(DiffOutcome::Open { path: PathBuf::from(path), line });
                            }
                        }
                        _ => {}
                    }
                }
            }
            DiffMessage::Wheel(rows) => self.scroll(rows.round() as isize),
            DiffMessage::Resized(size) => {
                self.size = size;
                self.fit_split();
                self.ensure_colors();
            }
            DiffMessage::Filter(text) => self.filter = text,
            DiffMessage::Reveal(file) => {
                let row = self.header_row(file);
                self.current = row;
                self.top = row;
                self.ensure_colors();
            }
            DiffMessage::ToggleViewed(file) => out.extend(self.toggle_viewed(file)),
            DiffMessage::SetSplit(split) => {
                self.wanted_split = split;
                self.fit_split();
            }
            DiffMessage::SetFull(full) => {
                self.full = full;
                if full {
                    out.extend(self.missing_text());
                } else {
                    self.open.clear();
                }
                self.relayout();
            }
            DiffMessage::ExpandAll => {
                for file in 0..self.files.len() {
                    if let Some(o) = self.expand_file(file) {
                        out.push(o);
                    }
                }
            }
            DiffMessage::ScrollTo(fraction) => {
                self.top = ((self.rows.len() as f32) * fraction.clamp(0.0, 1.0)) as usize;
                self.top = self.top.min(self.rows.len().saturating_sub(1));
                self.ensure_colors();
            }
        }
        self.cache.clear();
        (task, out)
    }

    fn toggle_fold(&mut self, file: usize) {
        if !self.folded.remove(&file) {
            self.folded.insert(file);
        }
        self.relayout();
    }

    fn move_current(&mut self, by: isize) {
        let last = self.rows.len().saturating_sub(1) as isize;
        self.current = (self.current as isize + by).clamp(0, last) as usize;
        let rows = self.visible_rows();
        if self.current <= self.top {
            self.top = self.current.saturating_sub(1);
        } else if self.current >= self.top + rows {
            self.top = self.current + 1 - rows;
        }
        self.ensure_colors();
    }

    fn scroll(&mut self, by: isize) {
        let last = self.rows.len().saturating_sub(1) as isize;
        self.top = (self.top as isize + by).clamp(0, last) as usize;
        self.ensure_colors();
    }

    /// The layout row under screen row `row`; row 0 is the pinned header when the top row is
    /// not itself a header.
    pub(crate) fn row_at_screen(&self, row: usize) -> Option<usize> {
        if row == 0
            && let Some(file) = self.sticky()
        {
            return Some(self.header_row(file));
        }
        let index = self.top + row;
        (index < self.rows.len()).then_some(index)
    }

    /// The file whose header is pinned at the top: the top row's file, when its header
    /// scrolled away.
    pub(crate) fn sticky(&self) -> Option<usize> {
        let top = self.rows.get(self.top)?;
        if matches!(top, DiffRow::FileHeader { .. } | DiffRow::Spacer) {
            return None;
        }
        top.file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -3,3 +3,4 @@ fn main() {
 one
-two
+TWO
+three
 four
@@ -20,2 +21,2 @@
 x
-y
+z
diff --git a/img.png b/img.png
Binary files a/img.png and b/img.png differ
diff --git a/old.rs b/new.rs
similarity index 100%
rename from old.rs
rename to new.rs
";

    fn files() -> Vec<ReviewFile> {
        hangar_files::diff::parse(PATCH).into_iter().map(ReviewFile::new).collect()
    }

    #[test]
    fn side_by_side_pairs_removed_with_added_and_folds_gaps() {
        let rows = layout(&files(), true, &HashSet::new(), &HashSet::new());
        assert_eq!(rows[0], DiffRow::FileHeader { file: 0 });
        assert_eq!(rows[1], DiffRow::Gap { file: 0, start: 1, end: 2, old_start: 1 });
        assert_eq!(rows[2], DiffRow::Hunk { file: 0, hunk: 0 });
        // one | one, two | TWO, (blank) | three, four | four
        assert_eq!(rows[3], DiffRow::Split { file: 0, hunk: 0, left: Some(0), right: Some(0) });
        assert_eq!(rows[4], DiffRow::Split { file: 0, hunk: 0, left: Some(1), right: Some(2) });
        assert_eq!(rows[5], DiffRow::Split { file: 0, hunk: 0, left: None, right: Some(3) });
        // The gap between the hunks: new lines 7..=20, old lines from 6.
        assert_eq!(rows[7], DiffRow::Gap { file: 0, start: 7, end: 20, old_start: 6 });
        let binary =
            rows.iter().position(|r| *r == DiffRow::FileHeader { file: 1 }).expect("binary file");
        assert_eq!(rows[binary + 1], DiffRow::Notice { file: 1, notice: Notice::Binary });
        assert_eq!(rows.last(), Some(&DiffRow::Notice { file: 2, notice: Notice::RenameOnly }));
    }

    #[test]
    fn inline_lists_every_line_and_a_folded_file_keeps_its_header() {
        let folded: HashSet<usize> = [0].into();
        let rows = layout(&files(), false, &HashSet::new(), &folded);
        assert_eq!(&rows[..2], [DiffRow::FileHeader { file: 0 }, DiffRow::Spacer]);
        let rows = layout(&files(), false, &HashSet::new(), &HashSet::new());
        let lines = rows.iter().filter(|r| matches!(r, DiffRow::Line { file: 0, .. })).count();
        assert_eq!(lines, 8);
    }

    #[test]
    fn an_open_gap_shows_its_lines_with_both_numbers() {
        let mut files = files();
        files[0].text = Some((1..=25).map(|n| format!("line {n}")).collect());
        let open: HashSet<(usize, u32)> = [(0, 7)].into();
        let rows = layout(&files, true, &open, &HashSet::new());
        let context: Vec<_> =
            rows.iter().filter(|r| matches!(r, DiffRow::Context { .. })).collect();
        assert_eq!(context.len(), 14);
        assert_eq!(*context[0], DiffRow::Context { file: 0, old: 6, new: 7 });
        // The trailing gap after the last hunk is counted from the file's length.
        assert!(rows.contains(&DiffRow::Gap { file: 0, start: 23, end: 25, old_start: 22 }));
    }

    #[test]
    fn keys_walk_hunks_and_files_and_v_marks_viewed() {
        let mut view = DiffView::new(
            "Revisión",
            hangar_files::diff::parse(PATCH),
            Viewed::default(),
            Theme::bundled("dark"),
        );
        let key = |c: &str| DiffMessage::Key {
            key: Key::Character(c.into()),
            physical: Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            modifiers: Modifiers::empty(),
        };
        let _ = view.update(key("n"));
        assert_eq!(view.rows[view.current], DiffRow::Hunk { file: 0, hunk: 0 });
        let _ = view.update(key("n"));
        assert_eq!(view.rows[view.current], DiffRow::Hunk { file: 0, hunk: 1 });
        let _ = view.update(key("p"));
        assert_eq!(view.rows[view.current], DiffRow::Hunk { file: 0, hunk: 0 });
        let (_, out) = view.update(key("v"));
        assert_eq!(out, [DiffOutcome::Viewed { path: "src/a.rs".into(), viewed: true }]);
        assert_eq!(view.progress(), (1, 3));
        assert!(view.folded.contains(&0));
        // The view moved on to the next unviewed file.
        assert_eq!(view.current_file(), Some(1));
        let (_, out) = view.update(key("s"));
        assert!(out.is_empty());
        assert!(!view.split);
    }

    #[test]
    fn a_narrow_diff_draws_in_line_and_side_by_side_comes_back_when_it_is_wide() {
        let mut view = DiffView::new(
            "Revisión",
            hangar_files::diff::parse(PATCH),
            Viewed::default(),
            Theme::bundled("dark"),
        );
        assert!(view.split, "side by side by default");
        let _ = view.update(DiffMessage::Resized(Size::new(500.0, 600.0)));
        assert!(!view.split, "a narrow pane draws in line");
        assert!(view.wanted_split, "the choice is kept");
        let _ = view.update(DiffMessage::SetSplit(true));
        assert!(!view.split, "still no room");
        let _ = view.update(DiffMessage::Resized(Size::new(1000.0, 600.0)));
        assert!(view.split, "wide again, side by side again");
        let _ = view.update(DiffMessage::SetSplit(false));
        let _ = view.update(DiffMessage::Resized(Size::new(1200.0, 600.0)));
        assert!(!view.split, "in line when chosen, whatever the width");
    }

    #[test]
    fn opening_a_gap_without_text_asks_the_host_for_it() {
        let mut view = DiffView::new(
            "Revisión",
            hangar_files::diff::parse(PATCH),
            Viewed::default(),
            Theme::bundled("dark"),
        );
        view.current = 1;
        let enter = DiffMessage::Key {
            key: Key::Named(Named::Enter),
            physical: Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            modifiers: Modifiers::empty(),
        };
        let (_, out) = view.update(enter.clone());
        assert_eq!(out, [DiffOutcome::NeedText { file: 0, path: "src/a.rs".into() }]);
        view.set_text(0, &(1..=25).map(|n| format!("l{n}\n")).collect::<String>());
        view.current = 1;
        let _ = view.update(enter);
        assert!(matches!(view.rows[1], DiffRow::Context { old: 1, new: 1, .. }));
    }

    #[test]
    fn the_whole_file_opens_every_gap_and_only_the_diff_folds_them_again() {
        let mut view = DiffView::new(
            "Revisión",
            hangar_files::diff::parse(PATCH),
            Viewed::default(),
            Theme::bundled("dark"),
        );
        let gaps =
            |v: &DiffView| v.rows.iter().filter(|r| matches!(r, DiffRow::Gap { .. })).count();
        assert!(gaps(&view) > 0);
        let (_, out) = view.update(DiffMessage::SetFull(true));
        // Only the file with text changes needs its text; the binary and the rename do not.
        assert_eq!(out, [DiffOutcome::NeedText { file: 0, path: "src/a.rs".into() }]);
        view.set_text(
            0,
            &(1..=25)
                .map(|n| {
                    format!(
                        "l{n}
"
                    )
                })
                .collect::<String>(),
        );
        assert_eq!(gaps(&view), 0, "every unchanged line is drawn");
        assert!(view.rows.contains(&DiffRow::Context { file: 0, old: 1, new: 1 }));
        let (_, out) = view.update(DiffMessage::SetFull(false));
        assert!(out.is_empty());
        assert!(gaps(&view) > 0, "only the diff folds the unchanged lines again");
        assert_eq!(view.file_index("src/a.rs"), Some(0));
        assert_eq!(view.file_index("gone.rs"), None);
    }

    #[test]
    fn the_pinned_header_names_the_file_not_its_row() {
        let mut view = DiffView::new(
            "Revisión",
            hangar_files::diff::parse(PATCH),
            Viewed::default(),
            Theme::bundled("dark"),
        );
        let header = view.header_row(1);
        assert!(header > 1, "file 1's header is not row 1");
        view.top = header + 1;
        assert_eq!(view.sticky(), Some(1));
        assert_eq!(view.row_at_screen(0), Some(header));
    }

    #[test]
    fn a_hunk_action_comes_from_its_header_click_or_the_a_key_and_only_when_offered() {
        let mut view = DiffView::new(
            "Revisión",
            hangar_files::diff::parse(PATCH),
            Viewed::default(),
            Theme::bundled("dark"),
        );
        view.size = Size::new(900.0, 600.0);
        let key = |c: &str| DiffMessage::Key {
            key: Key::Character(c.into()),
            physical: Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            modifiers: Modifiers::empty(),
        };
        // The second hunk's header, on screen row `row` from the top.
        let header = view.rows.iter().position(|r| *r == DiffRow::Hunk { file: 0, hunk: 1 });
        let row = header.expect("second hunk") - view.top;
        let press = |x| DiffMessage::Press { row, x, clicks: 1 };
        let (_, out) = view.update(press(880.0));
        assert!(out.is_empty(), "a review with no action offers none");

        view.set_hunk_action(Some(HunkAction::Stage));
        let expected = DiffOutcome::Hunk {
            path: "src/a.rs".into(),
            at: HunkAt { old_start: 20, old_count: 2, new_start: 21, new_count: 2 },
            action: HunkAction::Stage,
        };
        let (_, out) = view.update(press(880.0));
        assert_eq!(out, std::slice::from_ref(&expected));
        let (_, out) = view.update(press(40.0));
        assert!(out.is_empty(), "the left of the header is not the action");

        // `a` on a line inside the hunk acts on that hunk.
        let _ = view.update(key("n"));
        let _ = view.update(key("n"));
        let _ = view.update(DiffMessage::Key {
            key: Key::Named(Named::ArrowDown),
            physical: Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            modifiers: Modifiers::empty(),
        });
        let (_, out) = view.update(key("a"));
        assert_eq!(out, [expected]);

        view.set_hunk_action(Some(HunkAction::Unstage));
        let (_, out) = view.update(key("a"));
        assert!(matches!(out[..], [DiffOutcome::Hunk { action: HunkAction::Unstage, .. }]));

        // A row index from before a reload with fewer rows does nothing.
        view.current = view.rows.len() + 5;
        let (_, out) = view.update(key("a"));
        assert!(out.is_empty());
    }

    #[test]
    fn both_sides_get_colours_by_line_number() {
        let c = colors(&files()[0]);
        assert!(c.old.contains_key(&4));
        assert!(c.new.contains_key(&5));
    }
}
