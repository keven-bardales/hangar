//! The text of one file: a rope, the cursors on it, and undo history grouped the way VS Code
//! groups it (a run of typed letters is one step, a pause or a jump starts the next).
//!
//! Positions are char indices into the rope. The rope keeps `\n` only; a file read with `\r\n`
//! is written back with `\r\n`.

use ropey::Rope;
use std::ops::Range;
use std::time::{Duration, Instant};

/// Typing closer together than this, with no cursor jump between, undoes as one step.
const GROUP_WINDOW: Duration = Duration::from_millis(1000);

/// A cursor with the end of its selection; `anchor == head` is a bare cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn cursor(at: usize) -> Selection {
        Selection { anchor: at, head: at }
    }

    pub fn new(anchor: usize, head: usize) -> Selection {
        Selection { anchor, head }
    }

    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// How an edit groups with the one before it in the undo history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    /// Typed text: merges with the typing before it.
    Typing,
    /// Backspace or Delete: merges with the deleting before it.
    Deleting,
    /// Everything else (paste, cut, indent, a command): always its own step.
    Other,
}

/// One replacement as it was applied: `removed` was at `start`, `inserted` took its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub start: usize,
    pub removed: String,
    pub inserted: String,
}

/// A change in bytes and rows, what tree-sitter needs to re-parse only the edited part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    /// (row, byte column) of the three points above.
    pub start: (usize, usize),
    pub old_end: (usize, usize),
    pub new_end: (usize, usize),
}

#[derive(Clone, Debug)]
struct Transaction {
    id: u64,
    changes: Vec<Change>,
    before: Vec<Selection>,
    after: Vec<Selection>,
    kind: EditKind,
    at: Instant,
    /// The last text typed, so a space after a word starts a new step.
    last_inserted: String,
}

#[derive(Clone, Debug)]
pub struct Buffer {
    rope: Rope,
    selections: Vec<Selection>,
    /// The cursor the view follows; the last one added.
    primary: usize,
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
    next_id: u64,
    saved_id: u64,
    /// Bumped on every change, so caches know when to drop what they computed.
    version: u64,
    edits: Vec<TextEdit>,
    pub crlf: bool,
    /// A grouping boundary was requested (a click, a cursor move).
    sealed: bool,
}

impl Default for Buffer {
    fn default() -> Self {
        Buffer::new("")
    }
}

impl Buffer {
    pub fn new(text: &str) -> Buffer {
        let crlf = text.contains("\r\n");
        let rope =
            if crlf { Rope::from_str(&text.replace("\r\n", "\n")) } else { Rope::from_str(text) };
        Buffer {
            rope,
            selections: vec![Selection::cursor(0)],
            primary: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            saved_id: 0,
            version: 0,
            edits: Vec::new(),
            crlf,
            sealed: true,
        }
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn len_lines(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// The text as it goes to disk, with the file's own line endings.
    pub fn text_for_disk(&self) -> String {
        let text = self.rope.to_string();
        if self.crlf { text.replace('\n', "\r\n") } else { text }
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        let end = range.end.min(self.len_chars());
        let start = range.start.min(end);
        self.rope.slice(start..end).to_string()
    }

    pub fn char_at(&self, at: usize) -> Option<char> {
        (at < self.len_chars()).then(|| self.rope.char(at))
    }

    /// A line's text without its `\n`.
    pub fn line(&self, line: usize) -> String {
        if line >= self.len_lines() {
            return String::new();
        }
        let mut text = self.rope.line(line).to_string();
        if text.ends_with('\n') {
            text.pop();
        }
        text
    }

    /// A line's length in chars, without its `\n`.
    pub fn line_len(&self, line: usize) -> usize {
        if line >= self.len_lines() {
            return 0;
        }
        let slice = self.rope.line(line);
        let len = slice.len_chars();
        if len > 0 && slice.char(len - 1) == '\n' { len - 1 } else { len }
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.rope.line_to_char(line.min(self.len_lines()))
    }

    pub fn line_end(&self, line: usize) -> usize {
        self.line_start(line) + self.line_len(line)
    }

    pub fn line_of(&self, at: usize) -> usize {
        self.rope.char_to_line(at.min(self.len_chars()))
    }

    /// (line, column in chars) of a position.
    pub fn position(&self, at: usize) -> (usize, usize) {
        let line = self.line_of(at);
        (line, at.min(self.len_chars()) - self.line_start(line))
    }

    /// The position of (line, column), clamped to the line's end.
    pub fn offset(&self, line: usize, col: usize) -> usize {
        let line = line.min(self.len_lines().saturating_sub(1));
        self.line_start(line) + col.min(self.line_len(line))
    }

    /// The leading spaces and tabs of a line.
    pub fn indent_of(&self, line: usize) -> String {
        self.line(line).chars().take_while(|c| *c == ' ' || *c == '\t').collect()
    }

    pub fn selections(&self) -> &[Selection] {
        &self.selections
    }

    pub fn primary(&self) -> Selection {
        self.selections[self.primary.min(self.selections.len() - 1)]
    }

    pub fn primary_index(&self) -> usize {
        self.primary.min(self.selections.len() - 1)
    }

    /// Replaces the cursors; overlapping ones merge, and `primary` indexes the new list.
    pub fn set_selections(&mut self, selections: Vec<Selection>, primary: usize) {
        let len = self.len_chars();
        let mut list: Vec<(Selection, bool)> = selections
            .into_iter()
            .enumerate()
            .map(|(i, s)| (Selection::new(s.anchor.min(len), s.head.min(len)), i == primary))
            .collect();
        if list.is_empty() {
            list.push((Selection::cursor(0), true));
        }
        list.sort_by_key(|(s, _)| (s.start(), s.end()));
        let mut merged: Vec<(Selection, bool)> = Vec::with_capacity(list.len());
        for (sel, is_primary) in list {
            if let Some((last, last_primary)) = merged.last_mut() {
                let overlaps = sel.start() < last.end()
                    || (sel.start() == last.end() && (sel.is_empty() || last.is_empty()));
                if overlaps || (sel.start() == last.start() && sel.end() == last.end()) {
                    let start = last.start().min(sel.start());
                    let end = last.end().max(sel.end());
                    let forward = last.head >= last.anchor;
                    *last = if forward {
                        Selection::new(start, end)
                    } else {
                        Selection::new(end, start)
                    };
                    *last_primary |= is_primary;
                    continue;
                }
            }
            merged.push((sel, is_primary));
        }
        self.primary = merged.iter().position(|(_, p)| *p).unwrap_or(merged.len() - 1);
        self.selections = merged.into_iter().map(|(s, _)| s).collect();
    }

    pub fn set_cursor(&mut self, at: usize) {
        self.seal();
        self.set_selections(vec![Selection::cursor(at)], 0);
    }

    /// Ends the current undo group, so the next edit starts a new step.
    pub fn seal(&mut self) {
        self.sealed = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.undo.last().map_or(0, |t| t.id) != self.saved_id
    }

    pub fn mark_saved(&mut self) {
        self.saved_id = self.undo.last().map_or(0, |t| t.id);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The edits since the last call, oldest first, for the highlighter.
    pub fn take_edits(&mut self) -> Vec<TextEdit> {
        std::mem::take(&mut self.edits)
    }

    /// Replaces the whole text, keeping undo history out of it: a reload from disk.
    pub fn reload(&mut self, text: &str) {
        let keep = self.primary().head;
        *self = Buffer::new(text);
        let at = keep.min(self.len_chars());
        self.selections = vec![Selection::cursor(at)];
    }

    /// Applies non-overlapping replacements given in the current text's positions, maps every
    /// cursor through them, and records one undo step (or extends the last one).
    pub fn apply(&mut self, mut edits: Vec<(Range<usize>, String)>, kind: EditKind) {
        let len = self.len_chars();
        for (range, _) in &mut edits {
            range.end = range.end.min(len);
            range.start = range.start.min(range.end);
        }
        edits.sort_by_key(|(r, _)| (r.start, r.end));
        edits.dedup_by(|b, a| a.0.end > b.0.start);
        edits.retain(|(r, t)| !r.is_empty() || !t.is_empty());
        if edits.is_empty() {
            return;
        }
        let before = self.selections.clone();
        let mapped: Vec<Selection> = before
            .iter()
            .map(|s| Selection::new(map_position(s.anchor, &edits), map_position(s.head, &edits)))
            .collect();
        let mut changes = Vec::with_capacity(edits.len());
        // Back to front, so the earlier positions stay valid while applying.
        for (range, text) in edits.iter().rev() {
            changes.push(self.replace_raw(range.clone(), text));
        }
        let primary = self.primary;
        self.set_selections(mapped, primary);
        self.record(changes, before, kind);
    }

    /// Like `apply`, then puts the cursors where the caller says.
    pub fn apply_with(
        &mut self,
        edits: Vec<(Range<usize>, String)>,
        kind: EditKind,
        after: Vec<Selection>,
        primary: usize,
    ) {
        let version = self.version;
        self.apply(edits, kind);
        self.set_selections(after, primary);
        if self.version != version
            && let Some(last) = self.undo.last_mut()
        {
            last.after = self.selections.clone();
        }
    }

    fn replace_raw(&mut self, range: Range<usize>, text: &str) -> Change {
        let removed = self.rope.slice(range.clone()).to_string();
        let start_byte = self.rope.char_to_byte(range.start);
        let old_end_byte = self.rope.char_to_byte(range.end);
        let point = |rope: &Rope, byte: usize| {
            let row = rope.byte_to_line(byte);
            (row, byte - rope.line_to_byte(row))
        };
        let start = point(&self.rope, start_byte);
        let old_end = point(&self.rope, old_end_byte);
        self.rope.remove(range.clone());
        self.rope.insert(range.start, text);
        let new_end = match text.rfind('\n') {
            Some(at) => (start.0 + text.matches('\n').count(), text.len() - at - 1),
            None => (start.0, start.1 + text.len()),
        };
        self.edits.push(TextEdit {
            start_byte,
            old_end_byte,
            new_end_byte: start_byte + text.len(),
            start,
            old_end,
            new_end,
        });
        self.version += 1;
        Change { start: range.start, removed, inserted: text.to_string() }
    }

    fn record(&mut self, changes: Vec<Change>, before: Vec<Selection>, kind: EditKind) {
        self.redo.clear();
        let now = Instant::now();
        let inserted: String = changes.iter().map(|c| c.inserted.as_str()).collect();
        if !self.sealed
            && kind != EditKind::Other
            && let Some(last) = self.undo.last_mut()
            && last.kind == kind
            && last.after == before
            && now.duration_since(last.at) < GROUP_WINDOW
            && !word_break(&last.last_inserted, &inserted)
            && last.id != self.saved_id
        {
            last.changes.extend(changes);
            last.after = self.selections.clone();
            last.at = now;
            last.last_inserted = inserted;
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.undo.push(Transaction {
            id,
            changes,
            before,
            after: self.selections.clone(),
            kind,
            at: now,
            last_inserted: inserted,
        });
        self.sealed = kind == EditKind::Other;
    }

    pub fn undo(&mut self) -> bool {
        let Some(transaction) = self.undo.pop() else { return false };
        for change in transaction.changes.iter().rev() {
            let end = change.start + change.inserted.chars().count();
            self.replace_raw(change.start..end, &change.removed);
        }
        self.set_selections(transaction.before.clone(), 0);
        self.redo.push(transaction);
        self.sealed = true;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(transaction) = self.redo.pop() else { return false };
        for change in &transaction.changes {
            let end = change.start + change.removed.chars().count();
            self.replace_raw(change.start..end, &change.inserted);
        }
        self.set_selections(transaction.after.clone(), 0);
        self.undo.push(transaction);
        self.sealed = true;
        true
    }
}

/// Typing a space or a newline right after a word closes the word's undo step.
fn word_break(previous: &str, next: &str) -> bool {
    let prev_word = previous.chars().last().is_some_and(is_word);
    let next_space = next.chars().next().is_some_and(|c| c.is_whitespace());
    (prev_word && next_space) || next.contains('\n')
}

/// Where a position lands after the edits (sorted, not overlapping, in old positions). A
/// position inside a replaced range moves to the end of what replaced it.
pub fn map_position(at: usize, edits: &[(Range<usize>, String)]) -> usize {
    let mut delta: isize = 0;
    for (range, text) in edits {
        let inserted = text.chars().count() as isize;
        if range.end < at || (range.end == at && !range.is_empty()) {
            delta += inserted - range.len() as isize;
        } else if range.start <= at {
            // At or inside the range: an insertion at the cursor pushes it forward.
            return (range.start as isize + delta + inserted) as usize;
        } else {
            break;
        }
    }
    (at as isize + delta).max(0) as usize
}

pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The class a char belongs to for word moves: word, space or punctuation.
fn class(c: char) -> u8 {
    if is_word(c) {
        0
    } else if c.is_whitespace() {
        1
    } else {
        2
    }
}

impl Buffer {
    /// Ctrl+Right: past the spaces, then to the end of the next word or punctuation run.
    pub fn next_word_end(&self, at: usize) -> usize {
        let len = self.len_chars();
        let mut pos = at;
        if pos < len && self.rope.char(pos) == '\n' {
            return pos + 1;
        }
        while pos < len && class(self.rope.char(pos)) == 1 && self.rope.char(pos) != '\n' {
            pos += 1;
        }
        if pos < len && self.rope.char(pos) != '\n' {
            let kind = class(self.rope.char(pos));
            while pos < len && class(self.rope.char(pos)) == kind && self.rope.char(pos) != '\n' {
                pos += 1;
            }
        }
        pos
    }

    /// Ctrl+Left: back over spaces, then to the start of the word or punctuation run.
    pub fn prev_word_start(&self, at: usize) -> usize {
        let mut pos = at.min(self.len_chars());
        if pos > 0 && self.rope.char(pos - 1) == '\n' {
            return pos - 1;
        }
        while pos > 0 && class(self.rope.char(pos - 1)) == 1 && self.rope.char(pos - 1) != '\n' {
            pos -= 1;
        }
        if pos > 0 && self.rope.char(pos - 1) != '\n' {
            let kind = class(self.rope.char(pos - 1));
            while pos > 0
                && class(self.rope.char(pos - 1)) == kind
                && self.rope.char(pos - 1) != '\n'
            {
                pos -= 1;
            }
        }
        pos
    }

    /// The word around a position (letters, digits and `_`), empty when there is none.
    pub fn word_at(&self, at: usize) -> Range<usize> {
        let len = self.len_chars();
        let at = at.min(len);
        let touches = |p: usize| p < len && is_word(self.rope.char(p));
        if !touches(at) && !(at > 0 && touches(at - 1)) {
            return at..at;
        }
        let mut start = at;
        while start > 0 && is_word(self.rope.char(start - 1)) {
            start -= 1;
        }
        let mut end = at;
        while end < len && is_word(self.rope.char(end)) {
            end += 1;
        }
        start..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(buffer: &mut Buffer, text: &str) {
        for c in text.chars() {
            let edits = buffer.selections().iter().map(|s| (s.range(), c.to_string())).collect();
            buffer.apply(edits, EditKind::Typing);
        }
    }

    #[test]
    fn crlf_files_edit_as_lf_and_save_as_crlf() {
        let buffer = Buffer::new("a\r\nb\r\n");
        assert_eq!(buffer.text(), "a\nb\n");
        assert_eq!(buffer.len_lines(), 3);
        assert_eq!(buffer.text_for_disk(), "a\r\nb\r\n");
    }

    #[test]
    fn typing_a_word_undoes_in_one_step_and_a_space_starts_the_next() {
        let mut buffer = Buffer::new("");
        typed(&mut buffer, "hello world");
        assert_eq!(buffer.text(), "hello world");
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "hello");
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "");
        assert!(buffer.redo());
        assert!(buffer.redo());
        assert_eq!(buffer.text(), "hello world");
        assert_eq!(buffer.primary().head, 11);
    }

    #[test]
    fn a_cursor_jump_or_a_paste_breaks_the_group() {
        let mut buffer = Buffer::new("");
        typed(&mut buffer, "ab");
        buffer.set_cursor(0);
        typed(&mut buffer, "x");
        buffer.apply(vec![(0..0, "PASTE".into())], EditKind::Other);
        assert_eq!(buffer.text(), "PASTExab");
        buffer.undo();
        assert_eq!(buffer.text(), "xab");
        buffer.undo();
        assert_eq!(buffer.text(), "ab");
        buffer.undo();
        assert_eq!(buffer.text(), "");
        assert!(!buffer.can_undo());
    }

    #[test]
    fn dirty_follows_the_saved_step_through_undo_and_redo() {
        let mut buffer = Buffer::new("x");
        assert!(!buffer.is_dirty());
        typed(&mut buffer, "a");
        assert!(buffer.is_dirty());
        buffer.mark_saved();
        assert!(!buffer.is_dirty());
        // Typing after a save never merges into the saved step.
        typed(&mut buffer, "b");
        assert!(buffer.is_dirty());
        buffer.undo();
        assert!(!buffer.is_dirty());
    }

    #[test]
    fn several_cursors_type_at_once_and_undo_together() {
        let mut buffer = Buffer::new("a\nb\nc");
        buffer.set_selections(
            vec![Selection::cursor(0), Selection::cursor(2), Selection::cursor(4)],
            2,
        );
        typed(&mut buffer, "--");
        assert_eq!(buffer.text(), "--a\n--b\n--c");
        let heads: Vec<usize> = buffer.selections().iter().map(|s| s.head).collect();
        assert_eq!(heads, [2, 6, 10]);
        assert_eq!(buffer.primary_index(), 2);
        buffer.undo();
        assert_eq!(buffer.text(), "a\nb\nc");
    }

    #[test]
    fn overlapping_cursors_merge() {
        let mut buffer = Buffer::new("abcdef");
        buffer.set_selections(
            vec![Selection::new(0, 3), Selection::new(2, 5), Selection::cursor(5)],
            1,
        );
        assert_eq!(buffer.selections(), [Selection::new(0, 5)]);
        assert_eq!(buffer.primary_index(), 0);
    }

    #[test]
    fn edits_report_bytes_and_rows_for_the_parser() {
        let mut buffer = Buffer::new("é\nab");
        buffer.apply(vec![(3..3, "x\ny".into())], EditKind::Other);
        let edits = buffer.take_edits();
        assert_eq!(
            edits,
            [TextEdit {
                start_byte: 4,
                old_end_byte: 4,
                new_end_byte: 7,
                start: (1, 1),
                old_end: (1, 1),
                new_end: (2, 1),
            }]
        );
        assert_eq!(buffer.text(), "é\naxyb".replace("xy", "x\ny"));
    }

    #[test]
    fn word_moves_stop_at_word_and_punctuation_runs() {
        let buffer = Buffer::new("let foo_bar = a.b();\nx");
        assert_eq!(buffer.next_word_end(0), 3);
        assert_eq!(buffer.next_word_end(3), 11);
        assert_eq!(buffer.next_word_end(11), 13);
        assert_eq!(buffer.prev_word_start(11), 4);
        assert_eq!(buffer.prev_word_start(20), 17);
        assert_eq!(buffer.next_word_end(20), 21);
        assert_eq!(buffer.word_at(6), 4..11);
        assert_eq!(buffer.word_at(12), 12..12);
    }

    #[test]
    fn positions_map_through_edits() {
        let edits = vec![(2..4, "xyz".to_string()), (6..6, "!".to_string())];
        assert_eq!(map_position(0, &edits), 0);
        assert_eq!(map_position(3, &edits), 5);
        assert_eq!(map_position(5, &edits), 6);
        assert_eq!(map_position(6, &edits), 8);
        assert_eq!(map_position(9, &edits), 11);
    }
}
