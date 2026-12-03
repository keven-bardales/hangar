//! Editing commands on a buffer, each applied to every cursor at once: typing with paired
//! brackets, Enter with indentation, indent and outdent, comments, moving lines, Ctrl+D and
//! the other multi-cursor commands, clipboard text and bracket matching.

use std::ops::Range;

use crate::buffer::{Buffer, EditKind, Selection, is_word};
use crate::language::{Comment, Lang};

/// Opening and closing pairs typed together.
const PAIRS: [(char, char); 6] =
    [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\''), ('`', '`')];

/// How far bracket matching looks before giving up, in chars.
const BRACKET_SCAN: usize = 200_000;

/// The indentation inserted by Tab: spaces or a tab, found from the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Indent {
    pub unit: String,
    pub tab_width: usize,
}

impl Default for Indent {
    fn default() -> Self {
        Indent { unit: "    ".into(), tab_width: 4 }
    }
}

impl Indent {
    /// Guesses the indentation from the first indented lines: tabs, or the smallest step of
    /// spaces between 2 and 8.
    pub fn detect(buffer: &Buffer) -> Indent {
        let mut tabs = 0;
        let mut steps = [0usize; 9];
        let mut previous = 0usize;
        for line in 0..buffer.len_lines().min(2000) {
            let indent = buffer.indent_of(line);
            if indent.starts_with('\t') {
                tabs += 1;
                continue;
            }
            let width = indent.len();
            if buffer.line_len(line) == width {
                continue;
            }
            let step = width.abs_diff(previous);
            if (2..=8).contains(&step) {
                steps[step] += 1;
            }
            previous = width;
        }
        let spaces: usize = steps.iter().sum();
        if tabs > spaces {
            return Indent { unit: "\t".into(), tab_width: 4 };
        }
        match (2..=8).max_by_key(|s| (steps[*s], std::cmp::Reverse(*s))) {
            Some(step) if steps[step] > 0 => Indent { unit: " ".repeat(step), tab_width: step },
            _ => Indent::default(),
        }
    }
}

fn closer_of(c: char) -> Option<char> {
    PAIRS.iter().find(|(open, _)| *open == c).map(|(_, close)| *close)
}

fn is_closer(c: char) -> bool {
    PAIRS.iter().any(|(_, close)| *close == c)
}

/// Types text at every cursor. A single opening bracket or quote also types its closer when
/// the next char allows it, wraps a selection, and typing a closer that is already next steps
/// over it.
pub fn type_text(buffer: &mut Buffer, text: &str, autopair: bool) {
    let mut chars = text.chars();
    let single = match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    };
    let selections = buffer.selections().to_vec();
    let primary = buffer.primary_index();
    if let (Some(c), true) = (single, autopair) {
        // Step over a closer that is already there, on every cursor or none.
        if is_closer(c)
            && selections.iter().all(|s| s.is_empty() && buffer.char_at(s.head) == Some(c))
        {
            let after = selections.iter().map(|s| Selection::cursor(s.head + 1)).collect();
            buffer.seal();
            buffer.set_selections(after, primary);
            return;
        }
        if let Some(close) = closer_of(c) {
            let quote = c == close;
            let pairs = selections.iter().all(|s| {
                if !s.is_empty() {
                    return true;
                }
                let next = buffer.char_at(s.head);
                let prev = s.head.checked_sub(1).and_then(|p| buffer.char_at(p));
                let next_ok =
                    next.is_none_or(|n| n.is_whitespace() || is_closer(n) || n == ';' || n == ',');
                // A quote after a letter is an apostrophe or the end of a string.
                let prev_ok = !quote || prev.is_none_or(|p| !is_word(p) && p != c);
                next_ok && prev_ok
            });
            if pairs {
                let mut edits = Vec::new();
                let mut after = Vec::new();
                let mut shift = 0usize;
                for s in &selections {
                    let inner = buffer.slice(s.range());
                    let inner_len = inner.chars().count();
                    edits.push((s.range(), format!("{c}{inner}{close}")));
                    let start = s.start() + shift + 1;
                    after.push(if s.is_empty() {
                        Selection::cursor(start)
                    } else {
                        Selection::new(start, start + inner_len)
                    });
                    shift += 2;
                }
                buffer.apply_with(edits, EditKind::Typing, after, primary);
                return;
            }
        }
    }
    let edits = selections.iter().map(|s| (s.range(), text.to_string())).collect();
    buffer.apply(edits, EditKind::Typing);
}

/// Enter: a new line keeping the indentation, one level deeper after an opening bracket or a
/// colon, and the closer on its own line when the cursor sat between a pair.
pub fn newline(buffer: &mut Buffer, indent: &Indent) {
    let selections = buffer.selections().to_vec();
    let primary = buffer.primary_index();
    let mut edits = Vec::new();
    let mut after = Vec::new();
    let mut shift: isize = 0;
    for s in &selections {
        let line = buffer.line_of(s.start());
        let base = buffer.indent_of(line);
        let before = buffer.slice(buffer.line_start(line)..s.start());
        let last = before.trim_end().chars().last();
        let next = buffer.char_at(s.end());
        let opens = matches!(last, Some('{' | '(' | '[' | ':'));
        let between = matches!(
            (last, next),
            (Some('{'), Some('}')) | (Some('('), Some(')')) | (Some('['), Some(']'))
        );
        let deeper = if opens { format!("{base}{}", indent.unit) } else { base.clone() };
        let text = if between { format!("\n{deeper}\n{base}") } else { format!("\n{deeper}") };
        let cursor = s.start() as isize + shift + 1 + deeper.chars().count() as isize;
        shift += text.chars().count() as isize - s.range().len() as isize;
        edits.push((s.range(), text));
        after.push(Selection::cursor(cursor.max(0) as usize));
    }
    buffer.apply_with(edits, EditKind::Other, after, primary);
}

/// Backspace: the selection, else the char before; a pair typed together goes together, and
/// in leading spaces it removes back to the previous indent stop.
pub fn backspace(buffer: &mut Buffer, indent: &Indent) {
    let edits = buffer
        .selections()
        .iter()
        .map(|s| {
            if !s.is_empty() {
                return (s.range(), String::new());
            }
            let at = s.head;
            if at == 0 {
                return (0..0, String::new());
            }
            let prev = buffer.char_at(at - 1);
            let next = buffer.char_at(at);
            if let (Some(p), Some(n)) = (prev, next)
                && closer_of(p) == Some(n)
            {
                return (at - 1..at + 1, String::new());
            }
            let (line, col) = buffer.position(at);
            let leading = buffer.indent_of(line);
            if col > 0
                && col <= leading.len()
                && leading.chars().all(|c| c == ' ')
                && indent.unit != "\t"
            {
                let width = indent.unit.len().max(1);
                let back = match col % width {
                    0 => width,
                    rest => rest,
                };
                return (at - back..at, String::new());
            }
            (at - 1..at, String::new())
        })
        .collect();
    buffer.apply(edits, EditKind::Deleting);
}

/// Delete: the selection, else the char after.
pub fn delete_forward(buffer: &mut Buffer) {
    let len = buffer.len_chars();
    let edits = buffer
        .selections()
        .iter()
        .map(|s| {
            if s.is_empty() {
                (s.head..(s.head + 1).min(len), String::new())
            } else {
                (s.range(), String::new())
            }
        })
        .collect();
    buffer.apply(edits, EditKind::Deleting);
}

/// Ctrl+Backspace and Ctrl+Delete.
pub fn delete_word(buffer: &mut Buffer, forward: bool) {
    let edits = buffer
        .selections()
        .iter()
        .map(|s| {
            if !s.is_empty() {
                (s.range(), String::new())
            } else if forward {
                (s.head..buffer.next_word_end(s.head), String::new())
            } else {
                (buffer.prev_word_start(s.head)..s.head, String::new())
            }
        })
        .collect();
    buffer.apply(edits, EditKind::Deleting);
}

/// The lines every cursor touches, each once, in order. A selection ending at a line's start
/// does not count that line, as in VS Code.
pub fn touched_lines(buffer: &Buffer) -> Vec<usize> {
    let mut lines = Vec::new();
    for s in buffer.selections() {
        let first = buffer.line_of(s.start());
        let mut last = buffer.line_of(s.end());
        if last > first && buffer.line_start(last) == s.end() {
            last -= 1;
        }
        for line in first..=last {
            if lines.last() != Some(&line) && !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    lines.sort_unstable();
    lines
}

/// Tab: indents the lines when a selection spans lines, else inserts one indent step.
pub fn tab(buffer: &mut Buffer, indent: &Indent) {
    let multi_line =
        buffer.selections().iter().any(|s| buffer.line_of(s.start()) != buffer.line_of(s.end()));
    if multi_line {
        indent_lines(buffer, indent);
        return;
    }
    let edits = buffer
        .selections()
        .iter()
        .map(|s| {
            let unit = if indent.unit == "\t" {
                "\t".to_string()
            } else {
                let col = buffer.position(s.start()).1;
                " ".repeat(indent.unit.len() - col % indent.unit.len())
            };
            (s.range(), unit)
        })
        .collect();
    buffer.apply(edits, EditKind::Typing);
}

/// Ctrl+] or Tab over lines.
pub fn indent_lines(buffer: &mut Buffer, indent: &Indent) {
    let edits = touched_lines(buffer)
        .into_iter()
        .filter(|l| buffer.line_len(*l) > 0)
        .map(|l| {
            let at = buffer.line_start(l);
            (at..at, indent.unit.clone())
        })
        .collect();
    buffer.apply(edits, EditKind::Other);
}

/// Ctrl+[ or Shift+Tab.
pub fn outdent_lines(buffer: &mut Buffer, indent: &Indent) {
    let width = indent.unit.len().max(1);
    let edits = touched_lines(buffer)
        .into_iter()
        .filter_map(|l| {
            let leading = buffer.indent_of(l);
            let take = if leading.starts_with('\t') {
                1
            } else {
                leading.chars().take_while(|c| *c == ' ').count().min(width)
            };
            let at = buffer.line_start(l);
            (take > 0).then(|| (at..at + take, String::new()))
        })
        .collect();
    buffer.apply(edits, EditKind::Other);
}

/// Ctrl+/: comments every touched line out, or back in when they all are, at the smallest
/// indent of the lines so the comment marks line up.
pub fn toggle_comment(buffer: &mut Buffer, lang: Lang) {
    let Some(comment) = lang.comment() else { return };
    let lines: Vec<usize> =
        touched_lines(buffer).into_iter().filter(|l| !buffer.line(*l).trim().is_empty()).collect();
    if lines.is_empty() {
        return;
    }
    let (open, close) = match comment {
        Comment::Line(open) => (open, ""),
        Comment::Block(open, close) => (open, close),
    };
    let all_commented = lines.iter().all(|l| {
        let text = buffer.line(*l);
        let body = text.trim();
        body.starts_with(open) && body.ends_with(close)
    });
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    if all_commented {
        for l in lines {
            let text = buffer.line(l);
            let start = buffer.line_start(l);
            let lead = text.chars().take_while(|c| c.is_whitespace()).count();
            let mut take = open.chars().count();
            if text.chars().nth(lead + take) == Some(' ') {
                take += 1;
            }
            edits.push((start + lead..start + lead + take, String::new()));
            if !close.is_empty() {
                let body_end = start + text.trim_end().chars().count();
                let mut from = body_end - close.chars().count();
                if from > 0 && buffer.char_at(from - 1) == Some(' ') {
                    from -= 1;
                }
                edits.push((from..body_end, String::new()));
            }
        }
    } else {
        let lead = lines
            .iter()
            .map(|l| buffer.line(*l).chars().take_while(|c| c.is_whitespace()).count())
            .min()
            .unwrap_or(0);
        for l in lines {
            let start = buffer.line_start(l);
            edits.push((start + lead..start + lead, format!("{open} ")));
            if !close.is_empty() {
                let end = start + buffer.line(l).trim_end().chars().count();
                edits.push((end..end, format!(" {close}")));
            }
        }
    }
    buffer.apply(edits, EditKind::Other);
}

/// The whole lines a selection covers, as a range including the last line's `\n`.
fn line_block(buffer: &Buffer, lines: Range<usize>) -> Range<usize> {
    let start = buffer.line_start(lines.start);
    let end = if lines.end >= buffer.len_lines() {
        buffer.len_chars()
    } else {
        buffer.line_start(lines.end)
    };
    start..end
}

/// Contiguous runs of touched lines.
fn line_runs(buffer: &Buffer) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for line in touched_lines(buffer) {
        match runs.last_mut() {
            Some(run) if run.end == line => run.end = line + 1,
            _ => runs.push(line..line + 1),
        }
    }
    runs
}

/// Alt+Up and Alt+Down: the touched lines swap with the line above or below.
pub fn move_lines(buffer: &mut Buffer, up: bool) {
    let runs = line_runs(buffer);
    let last_line = buffer.len_lines().saturating_sub(1);
    if runs.iter().any(|r| if up { r.start == 0 } else { r.end > last_line }) {
        return;
    }
    let mut edits = Vec::new();
    for run in &runs {
        // Swap the run with its neighbour line, text and newline included.
        let (first, second) = if up {
            (run.start - 1..run.start, run.clone())
        } else {
            (run.clone(), run.end..run.end + 1)
        };
        let whole = first.start..second.end;
        let mut a = buffer.slice(line_block(buffer, first));
        let mut b = buffer.slice(line_block(buffer, second));
        if !b.ends_with('\n') {
            // The last line of the file has no newline: move the separator.
            b.push('\n');
            a.pop();
        }
        edits.push((line_block(buffer, whole), format!("{b}{a}")));
    }
    let shift = |s: &Selection| {
        let delta = |at: usize| {
            let (line, col) = buffer.position(at);
            let target = if up { line - 1 } else { line + 1 };
            (target, col)
        };
        (delta(s.anchor), delta(s.head))
    };
    let targets: Vec<_> = buffer.selections().iter().map(shift).collect();
    let primary = buffer.primary_index();
    buffer.apply(edits, EditKind::Other);
    let after = targets
        .into_iter()
        .map(|((al, ac), (hl, hc))| Selection::new(buffer.offset(al, ac), buffer.offset(hl, hc)))
        .collect();
    buffer.set_selections(after, primary);
}

/// Shift+Alt+Up and Shift+Alt+Down: the touched lines duplicated, the cursor on the copy
/// below when going down.
pub fn copy_lines(buffer: &mut Buffer, up: bool) {
    let runs = line_runs(buffer);
    let primary = buffer.primary_index();
    let before = buffer.selections().to_vec();
    let mut edits = Vec::new();
    let mut extra = 0usize;
    let mut after = Vec::new();
    for run in &runs {
        let block = line_block(buffer, run.clone());
        let mut text = buffer.slice(block.clone());
        if !text.ends_with('\n') {
            text.insert(0, '\n');
            edits.push((block.end..block.end, text.clone()));
        } else {
            edits.push((block.start..block.start, text.clone()));
        }
        let len = text.chars().count();
        for s in before.iter().filter(|s| run.contains(&buffer.line_of(s.head))) {
            let move_by = if up { extra } else { extra + len };
            after.push(Selection::new(s.anchor + move_by, s.head + move_by));
        }
        extra += len;
    }
    buffer.apply_with(edits, EditKind::Other, after, primary);
}

/// Ctrl+Shift+K.
pub fn delete_lines(buffer: &mut Buffer) {
    let runs = line_runs(buffer);
    let last = buffer.len_lines().saturating_sub(1);
    let edits = runs
        .iter()
        .map(|run| {
            let mut block = line_block(buffer, run.clone());
            if run.end > last && block.start > 0 {
                // The last line: take the newline before it instead.
                block.start -= 1;
            }
            (block, String::new())
        })
        .collect();
    buffer.apply(edits, EditKind::Other);
}

/// Ctrl+Enter (below) and Ctrl+Shift+Enter (above): an empty line with the same indent.
pub fn insert_line(buffer: &mut Buffer, above: bool) {
    let primary = buffer.primary_index();
    let mut edits = Vec::new();
    let mut after = Vec::new();
    let mut shift = 0usize;
    for s in buffer.selections() {
        let line = buffer.line_of(s.head);
        let indent = buffer.indent_of(line);
        let len = indent.chars().count();
        if above {
            let at = buffer.line_start(line);
            edits.push((at..at, format!("{indent}\n")));
            after.push(Selection::cursor(at + shift + len));
        } else {
            let at = buffer.line_end(line);
            edits.push((at..at, format!("\n{indent}")));
            after.push(Selection::cursor(at + shift + 1 + len));
        }
        shift += len + 1;
    }
    buffer.apply_with(edits, EditKind::Other, after, primary);
}

/// Ctrl+L: the cursor's whole line, then the next one on each press.
pub fn select_line(buffer: &mut Buffer) {
    let after = buffer
        .selections()
        .iter()
        .map(|s| {
            let first = buffer.line_of(s.start());
            let line = buffer.line_of(s.end());
            let whole_already = s.start() == buffer.line_start(first)
                && s.end() == buffer.line_start(line)
                && !s.is_empty();
            let last = if whole_already { line } else { line + 1 };
            let end = if last >= buffer.len_lines() {
                buffer.len_chars()
            } else {
                buffer.line_start(last)
            };
            Selection::new(buffer.line_start(first), end)
        })
        .collect();
    let primary = buffer.primary_index();
    buffer.set_selections(after, primary);
}

/// Ctrl+D: selects the word under a bare cursor; with a selection, adds the next occurrence
/// of its text after the primary one, wrapping around the file.
pub fn select_next_occurrence(buffer: &mut Buffer) {
    let primary = buffer.primary();
    if primary.is_empty() {
        let word = buffer.word_at(primary.head);
        if word.is_empty() {
            return;
        }
        let mut list = buffer.selections().to_vec();
        let index = buffer.primary_index();
        list[index] = Selection::new(word.start, word.end);
        buffer.set_selections(list, index);
        return;
    }
    let needle = buffer.slice(primary.range());
    let len = primary.range().len();
    let free =
        |at: usize| !buffer.selections().iter().any(|s| s.start() < at + len && at < s.end());
    let found = find_in_rope(buffer, &needle, primary.end(), buffer.len_chars(), free)
        .or_else(|| find_in_rope(buffer, &needle, 0, primary.end(), free));
    if let Some(at) = found {
        let mut list = buffer.selections().to_vec();
        list.push(Selection::new(at, at + len));
        let index = list.len() - 1;
        buffer.set_selections(list, index);
    }
}

/// Ctrl+Shift+L: every occurrence of the selection (or the word under the cursor).
pub fn select_all_occurrences(buffer: &mut Buffer) {
    let primary = buffer.primary();
    let range = if primary.is_empty() { buffer.word_at(primary.head) } else { primary.range() };
    if range.is_empty() {
        return;
    }
    let needle = buffer.slice(range);
    let text = buffer.text();
    let len = needle.chars().count();
    let mut char_at = 0;
    let mut byte_at = 0;
    let mut list = Vec::new();
    for (b, _) in text.match_indices(&needle) {
        char_at += text[byte_at..b].chars().count();
        byte_at = b;
        list.push(Selection::new(char_at, char_at + len));
    }
    let index = list.len().saturating_sub(1);
    buffer.set_selections(list, index);
}

/// The first char start of `needle` lying wholly inside chars `from..to` that `accept` takes.
/// It searches the rope's chunks in place, carrying the end of each chunk into the next so a
/// match across a seam is found, so a large file is never copied whole.
fn find_in_rope(
    buffer: &Buffer,
    needle: &str,
    from: usize,
    to: usize,
    accept: impl Fn(usize) -> bool,
) -> Option<usize> {
    let rope = buffer.rope();
    let to = to.min(rope.len_chars());
    if needle.is_empty() || to <= from {
        return None;
    }
    let (from_byte, to_byte) = (rope.char_to_byte(from), rope.char_to_byte(to));
    let (chunks, first_byte, _, _) = rope.chunks_at_byte(from_byte);
    // `window` holds the carried tail and then the chunk, starting at byte `window_at`.
    let mut window = String::new();
    let mut window_at = first_byte;
    let mut carried = 0;
    for chunk in chunks {
        if window_at + carried >= to_byte {
            break;
        }
        window.push_str(chunk);
        let mut search_at = 0;
        while let Some(found) = window[search_at..].find(needle) {
            let start = search_at + found;
            let end = start + needle.len();
            search_at = start + window[start..].chars().next().map_or(1, char::len_utf8);
            // A match wholly inside the carried tail was already looked at.
            if end <= carried || window_at + start < from_byte {
                continue;
            }
            if window_at + end > to_byte {
                return None;
            }
            let at = rope.byte_to_char(window_at + start);
            if accept(at) {
                return Some(at);
            }
        }
        // Keep the last `needle.len() - 1` bytes, cut at a char boundary.
        let mut keep = window.len().saturating_sub(needle.len() - 1);
        while !window.is_char_boundary(keep) {
            keep += 1;
        }
        window_at += keep;
        window.drain(..keep);
        carried = window.len();
    }
    None
}

/// Ctrl+Alt+Up and Ctrl+Alt+Down: a new cursor on the line above or below the outermost one,
/// at the same column or the line's end.
pub fn add_cursor_vertical(buffer: &mut Buffer, up: bool) {
    let list = buffer.selections().to_vec();
    let edge =
        if up { list.iter().min_by_key(|s| s.head) } else { list.iter().max_by_key(|s| s.head) };
    let Some(edge) = edge else { return };
    let line = buffer.line_of(edge.head);
    // The column of the cursor the run started from, so a short line in between
    // does not pull the next ones left.
    let origin =
        if up { list.iter().max_by_key(|s| s.head) } else { list.iter().min_by_key(|s| s.head) };
    let col = origin.map_or(0, |s| buffer.position(s.head).1);
    let target = if up {
        match line.checked_sub(1) {
            Some(l) => l,
            None => return,
        }
    } else if line + 1 < buffer.len_lines() {
        line + 1
    } else {
        return;
    };
    let mut list = list.clone();
    list.push(Selection::cursor(buffer.offset(target, col)));
    let index = list.len() - 1;
    buffer.set_selections(list, index);
}

/// The text Ctrl+C copies: the selections joined by newlines, or the whole lines of bare
/// cursors (then `true`, so a paste inserts it as lines).
pub fn copy_text(buffer: &Buffer) -> (String, bool) {
    if buffer.selections().iter().all(Selection::is_empty) {
        let mut text = String::new();
        for line in touched_lines(buffer) {
            text.push_str(&buffer.line(line));
            text.push('\n');
        }
        return (text, true);
    }
    let parts: Vec<String> = buffer
        .selections()
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| buffer.slice(s.range()))
        .collect();
    (parts.join("\n"), false)
}

/// Ctrl+X: removes what Ctrl+C would copy and returns it.
pub fn cut(buffer: &mut Buffer) -> (String, bool) {
    let (text, whole_lines) = copy_text(buffer);
    if whole_lines {
        delete_lines(buffer);
    } else {
        let edits = buffer.selections().iter().map(|s| (s.range(), String::new())).collect();
        buffer.apply(edits, EditKind::Other);
    }
    (text, whole_lines)
}

/// Ctrl+V: one line per cursor when the counts match; whole lines copied with bare cursors go
/// above the cursor's line, as in VS Code.
pub fn paste(buffer: &mut Buffer, text: &str, whole_lines: bool) {
    let text = text.replace("\r\n", "\n");
    let count = buffer.selections().len();
    let pieces: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    let distribute = count > 1 && pieces.len() == count;
    let edits = buffer
        .selections()
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let piece = if distribute { pieces[i].to_string() } else { text.clone() };
            if whole_lines && s.is_empty() && !distribute {
                let at = buffer.line_start(buffer.line_of(s.head));
                (at..at, piece)
            } else {
                (s.range(), piece)
            }
        })
        .collect();
    buffer.seal();
    buffer.apply(edits, EditKind::Other);
}

/// The bracket matching the one at or just before `at`, skipping nested pairs.
pub fn matching_bracket(buffer: &Buffer, at: usize) -> Option<(usize, usize)> {
    let brackets = [('(', ')'), ('[', ']'), ('{', '}')];
    let candidates = [Some(at), at.checked_sub(1)];
    for pos in candidates.into_iter().flatten() {
        let Some(c) = buffer.char_at(pos) else { continue };
        if let Some((open, close)) = brackets.iter().find(|(o, _)| *o == c) {
            let mut depth = 0usize;
            let rope = buffer.rope();
            let end = buffer.len_chars().min(pos + BRACKET_SCAN);
            for (i, ch) in rope.chars_at(pos).take(end - pos).enumerate() {
                if ch == *open {
                    depth += 1;
                } else if ch == *close {
                    depth -= 1;
                    if depth == 0 {
                        return Some((pos, pos + i));
                    }
                }
            }
            return None;
        }
        if let Some((open, close)) = brackets.iter().find(|(_, cl)| *cl == c) {
            let mut depth = 0usize;
            let mut chars = buffer.rope().chars_at(pos + 1);
            let mut i = pos + 1;
            let floor = pos.saturating_sub(BRACKET_SCAN);
            while let Some(ch) = chars.prev() {
                i -= 1;
                if i < floor {
                    break;
                }
                if ch == *close {
                    depth += 1;
                } else if ch == *open {
                    depth -= 1;
                    if depth == 0 {
                        return Some((i, pos));
                    }
                }
            }
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_cursor(text: &str) -> Buffer {
        // `|` marks cursors.
        let mut cursors = Vec::new();
        let mut clean = String::new();
        for c in text.chars() {
            if c == '|' {
                cursors.push(Selection::cursor(clean.chars().count()));
            } else {
                clean.push(c);
            }
        }
        let mut buffer = Buffer::new(&clean);
        let last = cursors.len().saturating_sub(1);
        buffer.set_selections(cursors, last);
        buffer
    }

    fn show(buffer: &Buffer) -> String {
        let mut text: Vec<char> = buffer.text().chars().collect();
        let mut heads: Vec<usize> = buffer.selections().iter().map(|s| s.head).collect();
        heads.sort_unstable();
        for head in heads.into_iter().rev() {
            text.insert(head, '|');
        }
        text.into_iter().collect()
    }

    #[test]
    fn brackets_and_quotes_pair_and_step_over() {
        let mut b = with_cursor("|");
        type_text(&mut b, "(", true);
        assert_eq!(show(&b), "(|)");
        type_text(&mut b, "\"", true);
        assert_eq!(show(&b), "(\"|\")");
        type_text(&mut b, "\"", true);
        type_text(&mut b, ")", true);
        assert_eq!(show(&b), "(\"\")|");
        // An apostrophe after a letter types alone.
        let mut b = with_cursor("don|");
        type_text(&mut b, "'", true);
        assert_eq!(show(&b), "don'|");
    }

    #[test]
    fn a_bracket_wraps_the_selection() {
        let mut b = Buffer::new("abc");
        b.set_selections(vec![Selection::new(0, 3)], 0);
        type_text(&mut b, "[", true);
        assert_eq!(b.text(), "[abc]");
        assert_eq!(b.primary(), Selection::new(1, 4));
    }

    #[test]
    fn backspace_removes_a_pair_and_an_indent_step() {
        let mut b = with_cursor("(|)");
        backspace(&mut b, &Indent::default());
        assert_eq!(show(&b), "|");
        let mut b = with_cursor("        |x");
        backspace(&mut b, &Indent::default());
        assert_eq!(show(&b), "    |x");
    }

    #[test]
    fn enter_indents_after_a_brace_and_splits_a_pair() {
        let mut b = with_cursor("    if x {|}");
        newline(&mut b, &Indent::default());
        assert_eq!(show(&b), "    if x {\n        |\n    }");
        let mut b = with_cursor("  a|");
        newline(&mut b, &Indent::default());
        assert_eq!(show(&b), "  a\n  |");
    }

    #[test]
    fn indent_and_outdent_touch_whole_lines() {
        let mut b = Buffer::new("a\nb\n\nc");
        b.set_selections(vec![Selection::new(0, 6)], 0);
        indent_lines(&mut b, &Indent::default());
        assert_eq!(b.text(), "    a\n    b\n\n    c");
        outdent_lines(&mut b, &Indent::default());
        assert_eq!(b.text(), "a\nb\n\nc");
    }

    #[test]
    fn comments_toggle_at_the_smallest_indent() {
        let mut b = Buffer::new("  a\n    b");
        b.set_selections(vec![Selection::new(0, 9)], 0);
        toggle_comment(&mut b, Lang::Rust);
        assert_eq!(b.text(), "  // a\n  //   b");
        toggle_comment(&mut b, Lang::Rust);
        assert_eq!(b.text(), "  a\n    b");
        let mut b = Buffer::new("x {}");
        toggle_comment(&mut b, Lang::Css);
        assert_eq!(b.text(), "/* x {} */");
        toggle_comment(&mut b, Lang::Css);
        assert_eq!(b.text(), "x {}");
    }

    #[test]
    fn lines_move_and_copy() {
        let mut b = with_cursor("a\nb|\nc");
        move_lines(&mut b, true);
        assert_eq!(show(&b), "b|\na\nc");
        move_lines(&mut b, false);
        move_lines(&mut b, false);
        assert_eq!(show(&b), "a\nc\nb|");
        let mut b = with_cursor("a|\nb");
        copy_lines(&mut b, false);
        assert_eq!(show(&b), "a\na|\nb");
        delete_lines(&mut b);
        assert_eq!(b.text(), "a\nb");
    }

    #[test]
    fn ctrl_d_selects_the_word_then_its_next_occurrences() {
        let mut b = with_cursor("fo|o bar foo foo");
        select_next_occurrence(&mut b);
        assert_eq!(b.selections(), [Selection::new(0, 3)]);
        select_next_occurrence(&mut b);
        select_next_occurrence(&mut b);
        let ranges: Vec<_> = b.selections().iter().map(|s| s.range()).collect();
        assert_eq!(ranges, [0..3, 8..11, 12..15]);
        type_text(&mut b, "x", true);
        assert_eq!(b.text(), "x bar x x");
        let mut b = with_cursor("ab| ab ab");
        select_all_occurrences(&mut b);
        assert_eq!(b.selections().len(), 3);
    }

    fn ranges(b: &Buffer) -> Vec<Range<usize>> {
        b.selections().iter().map(|s| s.range()).collect()
    }

    #[test]
    fn ctrl_d_wraps_to_the_start_and_stops_when_all_are_selected() {
        let mut b = Buffer::new("foo bar foo baz foo");
        b.set_selections(vec![Selection::new(8, 11)], 0);
        select_next_occurrence(&mut b);
        select_next_occurrence(&mut b);
        assert_eq!(ranges(&b), [0..3, 8..11, 16..19]);
        assert_eq!(b.primary().range(), 0..3, "the wrapped one is the primary");
        select_next_occurrence(&mut b);
        assert_eq!(b.selections().len(), 3, "there is no fourth occurrence");
    }

    #[test]
    fn ctrl_d_counts_positions_in_chars_and_restarts_after_a_partial_match() {
        let mut b = Buffer::new("ñandú ñ ñandú");
        b.set_selections(vec![Selection::new(0, 5)], 0);
        select_next_occurrence(&mut b);
        assert_eq!(ranges(&b), [0..5, 8..13]);
        let mut b = Buffer::new("aab aaab");
        b.set_selections(vec![Selection::new(1, 3)], 0);
        select_next_occurrence(&mut b);
        assert_eq!(ranges(&b), [1..3, 6..8]);
    }

    #[test]
    fn ctrl_d_finds_a_match_split_across_the_ropes_chunks() {
        // Some of these offsets put the match across a seam between two chunks.
        for offset in (900..1200).step_by(7) {
            let text = format!("needle{}ñeedle{}", "x".repeat(offset), "y".repeat(3000));
            let mut b = Buffer::new(&text);
            b.set_selections(vec![Selection::new(1, 6)], 0);
            select_next_occurrence(&mut b);
            let at = 6 + offset + 1;
            assert_eq!(ranges(&b), [1..6, at..at + 5], "offset {offset}");
        }
    }

    /// `cargo test -p hangar-editor ctrl_d_on_a_5_mb -- --ignored --nocapture` prints the time.
    #[test]
    #[ignore]
    fn ctrl_d_on_a_5_mb_file() {
        let line = "let value = compute(input, other_value);\n";
        let mut text = line.repeat(5_000_000 / line.len());
        text.push_str("needle_at_the_end");
        let mut b = Buffer::new(&text);
        let end = b.len_chars();
        b.set_selections(vec![Selection::new(end - 17, end)], 0);
        let started = std::time::Instant::now();
        select_next_occurrence(&mut b);
        let wrap = started.elapsed();
        b.set_selections(vec![Selection::new(4, 9)], 0);
        let started = std::time::Instant::now();
        select_next_occurrence(&mut b);
        let near = started.elapsed();
        let started = std::time::Instant::now();
        let copy = b.text();
        let copied = started.elapsed();
        println!(
            "{} bytes: no other match after a full wrap {wrap:?}, next match {near:?}, \
             one whole-buffer copy {copied:?}",
            copy.len()
        );
    }

    #[test]
    fn cursors_add_above_and_below_at_the_same_column() {
        let mut b = with_cursor("abcd\nab\nabcd|e");
        add_cursor_vertical(&mut b, true);
        add_cursor_vertical(&mut b, true);
        assert_eq!(show(&b), "abcd|\nab|\nabcd|e");
        type_text(&mut b, "!", true);
        assert_eq!(b.text(), "abcd!\nab!\nabcd!e");
    }

    #[test]
    fn copy_without_selection_takes_the_line_and_pastes_it_above() {
        let mut b = with_cursor("one|\ntwo");
        let (text, lines) = copy_text(&b);
        assert_eq!((text.as_str(), lines), ("one\n", true));
        b.set_cursor(6);
        paste(&mut b, &text, lines);
        assert_eq!(b.text(), "one\none\ntwo");
        let mut b = with_cursor("|a\n|b");
        paste(&mut b, "1\n2", false);
        assert_eq!(b.text(), "1a\n2b");
    }

    #[test]
    fn brackets_match_across_nesting_in_both_directions() {
        let b = Buffer::new("f(a, [b], (c))");
        assert_eq!(matching_bracket(&b, 1), Some((1, 13)));
        assert_eq!(matching_bracket(&b, 14), Some((1, 13)));
        assert_eq!(matching_bracket(&b, 5), Some((5, 7)));
        assert_eq!(matching_bracket(&b, 3), None);
    }

    #[test]
    fn indentation_is_detected_from_the_file() {
        assert_eq!(Indent::detect(&Buffer::new("a\n  b\n    c\n  d")).unit, "  ");
        assert_eq!(Indent::detect(&Buffer::new("a\n\tb\n\tc")).unit, "\t");
        assert_eq!(Indent::detect(&Buffer::new("a")).unit, "    ");
    }
}
