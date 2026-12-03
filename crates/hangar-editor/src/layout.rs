//! Which buffer lines show on which screen rows: folded regions hide lines, soft wrap splits a
//! long line over several rows, and tabs widen to the next stop. Everything here walks only
//! the rows asked for, so a 100k-line file costs what the screen shows.

use std::collections::BTreeMap;

use crate::buffer::Buffer;

/// Lines longer than this are cut when drawn and wrapped; nobody reads past it.
pub const MAX_DRAWN_COLUMNS: usize = 4_000;

/// The width a char takes, tabs to the next stop.
fn advance(c: char, col: usize, tab: usize) -> usize {
    if c == '\t' { tab - col % tab } else { 1 }
}

/// The screen column of char `col` in a line.
pub fn visual_col(text: &str, col: usize, tab: usize) -> usize {
    let mut v = 0;
    for c in text.chars().take(col) {
        v += advance(c, v, tab);
    }
    v
}

/// The char under screen column `target`, rounding to the nearer edge of a wide tab.
pub fn char_col(text: &str, target: usize, tab: usize) -> usize {
    let mut v = 0;
    for (i, c) in text.chars().enumerate() {
        let w = advance(c, v, tab);
        if v + w > target {
            return if target - v > w / 2 { i + 1 } else { i };
        }
        v += w;
    }
    text.chars().count()
}

/// Where each wrapped row of a line starts, in chars; one entry when it fits.
pub fn wrap_starts(text: &str, width: Option<usize>, tab: usize) -> Vec<usize> {
    let Some(width) = width.filter(|w| *w > 4) else { return vec![0] };
    let mut starts = vec![0];
    let mut v = 0;
    let mut last_space: Option<usize> = None;
    let chars: Vec<char> = text.chars().take(MAX_DRAWN_COLUMNS).collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let w = advance(c, v, tab);
        if v + w > width && i > *starts.last().unwrap_or(&0) {
            // Break after the last space of the row when there is one, as editors do.
            let at = match last_space {
                Some(s) if s + 1 > *starts.last().unwrap_or(&0) && s + 1 < i + 1 => s + 1,
                _ => i,
            };
            starts.push(at);
            v = chars[at..i].iter().fold(0, |acc, c| acc + advance(*c, acc, tab));
            last_space = None;
            continue;
        }
        if c == ' ' {
            last_space = Some(i);
        }
        v += w;
        i += 1;
    }
    starts
}

/// A region of lines folded under its first line: `start` stays visible, `start+1..=end` hide.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folds {
    regions: BTreeMap<usize, usize>,
}

impl Folds {
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    pub fn regions(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.regions.iter().map(|(s, e)| (*s, *e))
    }

    pub fn is_folded(&self, line: usize) -> bool {
        self.regions.contains_key(&line)
    }

    /// The fold hiding a line, as its first line.
    pub fn hidden_by(&self, line: usize) -> Option<usize> {
        self.regions.range(..line).rev().find(|(_, end)| **end >= line).map(|(s, _)| *s)
    }

    pub fn is_hidden(&self, line: usize) -> bool {
        self.hidden_by(line).is_some()
    }

    pub fn fold(&mut self, start: usize, end: usize) {
        if end > start {
            self.regions.insert(start, end);
        }
    }

    pub fn unfold(&mut self, start: usize) -> bool {
        self.regions.remove(&start).is_some()
    }

    pub fn clear(&mut self) {
        self.regions.clear();
    }

    /// Opens every fold that hides `line`, so a jump or a find never lands out of sight.
    pub fn reveal(&mut self, line: usize) {
        while let Some(start) = self.hidden_by(line) {
            self.regions.remove(&start);
        }
    }

    /// Follows an edit that replaced lines `start..=old_end` with `start..=new_end`: folds
    /// touching the edit open, the ones after it move.
    pub fn adjust(&mut self, start: usize, old_end: usize, new_end: usize) {
        if old_end == new_end && start == old_end {
            // An edit inside one line moves nothing.
            return;
        }
        let delta = new_end as isize - old_end as isize;
        let regions = std::mem::take(&mut self.regions);
        for (s, e) in regions {
            if e < start {
                self.regions.insert(s, e);
            } else if s > old_end {
                self.regions.insert((s as isize + delta) as usize, (e as isize + delta) as usize);
            }
        }
    }

    /// The first visible line after `line`, or `None` at the end.
    pub fn next_visible(&self, line: usize, total: usize) -> Option<usize> {
        let next = match self.regions.get(&line) {
            Some(end) => end + 1,
            None => line + 1,
        };
        (next < total).then_some(next)
    }

    /// The visible line before `line`.
    pub fn prev_visible(&self, line: usize) -> Option<usize> {
        let prev = line.checked_sub(1)?;
        Some(self.hidden_by(prev).unwrap_or(prev))
    }
}

/// The lines folding under `line` by indentation: the following lines indented deeper, blank
/// lines inside included and trailing blank lines left out.
pub fn fold_range(buffer: &Buffer, line: usize) -> Option<(usize, usize)> {
    let total = buffer.len_lines();
    let width = |l: usize| -> Option<usize> {
        let text = buffer.line(l);
        if text.trim().is_empty() {
            return None;
        }
        Some(
            text.chars()
                .take_while(|c| c.is_whitespace())
                .map(|c| if c == '\t' { 4 } else { 1 })
                .sum(),
        )
    };
    let base = width(line)?;
    let mut end = line;
    let mut l = line + 1;
    // A huge region would scan the whole file; folding past this is unusual.
    let limit = (line + 50_000).min(total);
    while l < limit {
        match width(l) {
            Some(w) if w > base => end = l,
            Some(_) => break,
            None => {}
        }
        l += 1;
    }
    (end > line).then_some((line, end))
}

/// One screen row: a part of a buffer line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub line: usize,
    /// Which wrapped part of the line, 0 for the first.
    pub part: usize,
    /// Chars `start..end` of the line show on this row.
    pub start: usize,
    pub end: usize,
}

/// The rows from screen position (`line`, `part`) downwards, at most `count`.
pub fn rows(
    buffer: &Buffer,
    folds: &Folds,
    top: (usize, usize),
    count: usize,
    wrap: Option<usize>,
    tab: usize,
) -> Vec<Row> {
    let total = buffer.len_lines();
    let mut out = Vec::with_capacity(count);
    let mut line = folds.hidden_by(top.0).unwrap_or(top.0);
    let mut part = top.1;
    while out.len() < count && line < total {
        let text = buffer.line(line);
        let starts = wrap_starts(&text, wrap, tab);
        let len = text.chars().count();
        for (i, start) in starts.iter().enumerate().skip(part.min(starts.len() - 1)) {
            if out.len() == count {
                break;
            }
            let end = starts.get(i + 1).copied().unwrap_or(len);
            out.push(Row { line, part: i, start: *start, end });
        }
        part = 0;
        match folds.next_visible(line, total) {
            Some(next) => line = next,
            None => break,
        }
    }
    out
}

/// The screen position `n` rows below (positive) or above (negative) `top`.
pub fn scroll(
    buffer: &Buffer,
    folds: &Folds,
    top: (usize, usize),
    n: isize,
    wrap: Option<usize>,
    tab: usize,
) -> (usize, usize) {
    let total = buffer.len_lines();
    let parts = |line: usize| wrap_starts(&buffer.line(line), wrap, tab).len();
    let (mut line, mut part) = (folds.hidden_by(top.0).unwrap_or(top.0), top.1);
    if n >= 0 {
        for _ in 0..n {
            if wrap.is_some() && part + 1 < parts(line) {
                part += 1;
            } else if let Some(next) = folds.next_visible(line, total) {
                line = next;
                part = 0;
            } else {
                break;
            }
        }
    } else {
        for _ in 0..n.unsigned_abs() {
            if part > 0 {
                part -= 1;
            } else if let Some(prev) = folds.prev_visible(line) {
                line = prev;
                part = if wrap.is_some() { parts(line) - 1 } else { 0 };
            } else {
                break;
            }
        }
    }
    (line, part)
}

/// How many screen rows separate two positions, counting from `from` down to `to` (negative
/// when `to` is above). Gives up past `limit` rows, returning the limit.
pub fn distance(
    buffer: &Buffer,
    folds: &Folds,
    from: (usize, usize),
    to: (usize, usize),
    wrap: Option<usize>,
    tab: usize,
    limit: usize,
) -> isize {
    if to < from {
        return -distance(buffer, folds, to, from, wrap, tab, limit);
    }
    let total = buffer.len_lines();
    let (mut line, mut part) = from;
    let mut n = 0usize;
    while (line, part) < to && n < limit {
        let parts =
            if wrap.is_some() { wrap_starts(&buffer.line(line), wrap, tab).len() } else { 1 };
        if part + 1 < parts {
            part += 1;
        } else if let Some(next) = folds.next_visible(line, total) {
            line = next;
            part = 0;
        } else {
            break;
        }
        n += 1;
    }
    n as isize
}

/// Which wrapped part of its line char `col` sits in.
pub fn part_of(text: &str, col: usize, wrap: Option<usize>, tab: usize) -> usize {
    let starts = wrap_starts(text, wrap, tab);
    starts.iter().rposition(|s| *s <= col).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_widen_to_the_next_stop() {
        assert_eq!(visual_col("\tab", 1, 4), 4);
        assert_eq!(visual_col("a\tb", 2, 4), 4);
        assert_eq!(char_col("a\tb", 3, 4), 2);
        assert_eq!(char_col("a\tb", 2, 4), 1);
        assert_eq!(char_col("ab", 9, 4), 2);
    }

    #[test]
    fn long_lines_wrap_after_a_space_when_they_can() {
        assert_eq!(wrap_starts("aaaa bbbb cccc", Some(10), 4), [0, 10]);
        assert_eq!(wrap_starts("abcdefghijklmnop", Some(6), 4), [0, 6, 12]);
        assert_eq!(wrap_starts("short", Some(10), 4), [0]);
        assert_eq!(wrap_starts("anything", None, 4), [0]);
    }

    #[test]
    fn folding_by_indent_hides_the_deeper_lines() {
        let b = Buffer::new("fn a() {\n    x;\n\n    y;\n}\n\nfn b() {}");
        assert_eq!(fold_range(&b, 0), Some((0, 3)));
        assert_eq!(fold_range(&b, 1), None);
        let mut folds = Folds::default();
        folds.fold(0, 3);
        let shown: Vec<usize> =
            rows(&b, &folds, (0, 0), 10, None, 4).iter().map(|r| r.line).collect();
        assert_eq!(shown, [0, 4, 5, 6]);
        assert!(folds.is_hidden(2));
        folds.reveal(2);
        assert!(folds.is_empty());
    }

    #[test]
    fn scrolling_walks_rows_across_folds_and_wrapped_parts() {
        let b = Buffer::new("0\n1\n2\n3\n0123456789abcdef\n5");
        let mut folds = Folds::default();
        folds.fold(0, 2);
        assert_eq!(scroll(&b, &folds, (0, 0), 1, None, 4), (3, 0));
        assert_eq!(scroll(&b, &folds, (3, 0), -1, None, 4), (0, 0));
        assert_eq!(scroll(&b, &folds, (3, 0), 2, Some(8), 4), (4, 1));
        assert_eq!(scroll(&b, &folds, (5, 0), -1, Some(8), 4), (4, 1));
        assert_eq!(distance(&b, &folds, (0, 0), (5, 0), Some(8), 4, 100), 4);
        assert_eq!(distance(&b, &folds, (5, 0), (0, 0), Some(8), 4, 100), -4);
        let wrapped = rows(&b, &folds, (4, 1), 3, Some(8), 4);
        assert_eq!(wrapped[0], Row { line: 4, part: 1, start: 8, end: 16 });
        assert_eq!(wrapped[1].line, 5);
    }

    #[test]
    fn edits_move_later_folds_and_open_touched_ones() {
        let mut folds = Folds::default();
        folds.fold(2, 4);
        folds.fold(10, 12);
        folds.adjust(6, 6, 8);
        assert_eq!(folds.regions().collect::<Vec<_>>(), [(2, 4), (12, 14)]);
        folds.adjust(3, 3, 3);
        folds.adjust(3, 4, 3);
        assert_eq!(folds.regions().collect::<Vec<_>>(), [(11, 13)]);
    }
}
