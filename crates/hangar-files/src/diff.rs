//! A unified diff read into files, hunks and lines, with the line numbers of both sides, the
//! words that changed inside a line, and the rows of a side-by-side view.
//!
//! Parsing is plain text in, values out, so both clients draw the same diff and the tests feed
//! it literal `git diff` output.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A line pair whose tokens exceed this is not compared word by word: the comparison is
/// quadratic and a line that long is generated code nobody reads word by word.
const MAX_WORD_TOKENS: usize = 400;

/// When more than this share of both lines changed, marking words adds nothing to the line's
/// own colour, so no words are marked (GitHub does the same for rewritten lines).
const MAX_CHANGED_SHARE: f32 = 0.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Added,
    Deleted,
    Modified,
    Renamed,
}

impl Status {
    /// The letter beside a file in the changed-files tree, as git prints it.
    pub fn mark(self) -> &'static str {
        match self {
            Status::Added => "A",
            Status::Deleted => "D",
            Status::Modified => "M",
            Status::Renamed => "R",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Context,
    Added,
    Removed,
}

/// A byte range of a line's text that changed, for the darker word highlight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub kind: Kind,
    /// The line number in the old file, absent for an added line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<u32>,
    /// The line number in the new file, absent for a removed line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<u32>,
    /// The text without the leading `+`, `-` or space.
    pub text: String,
    /// The words that changed against the paired line on the other side.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    /// What git prints after the second `@@`: usually the enclosing function.
    pub section: String,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    /// The path in the new tree, relative to the worktree, with `/` separators.
    pub path: String,
    /// The path before a rename.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub status: Status,
    pub binary: bool,
    pub hunks: Vec<Hunk>,
    pub added: usize,
    pub removed: usize,
    /// The hunks were left out because the file changed more lines than a view should draw at
    /// once; `review::file` loads them alone on request.
    pub truncated: bool,
}

impl FileDiff {
    pub fn path_buf(&self) -> PathBuf {
        PathBuf::from(&self.path)
    }

    /// The unchanged lines between hunks, which a view shows folded as "N lines".
    ///
    /// `total` is the new file's line count when known, so the gap after the last hunk is
    /// counted too.
    pub fn gaps(&self, total: Option<u32>) -> Vec<Gap> {
        let mut gaps = Vec::new();
        let mut next = 1;
        for (at, hunk) in self.hunks.iter().enumerate() {
            if hunk.new_start > next {
                gaps.push(Gap {
                    before_hunk: Some(at),
                    new_start: next,
                    new_end: hunk.new_start - 1,
                });
            }
            next = hunk.new_start + hunk.new_count;
        }
        if let Some(total) = total
            && total >= next
            && !self.hunks.is_empty()
        {
            gaps.push(Gap { before_hunk: None, new_start: next, new_end: total });
        }
        gaps
    }
}

/// Folded unchanged lines, numbered in the new file, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    /// The hunk this gap sits above, or `None` for the gap after the last hunk.
    pub before_hunk: Option<usize>,
    pub new_start: u32,
    pub new_end: u32,
}

impl Gap {
    pub fn len(&self) -> u32 {
        self.new_end + 1 - self.new_start
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Reads `git diff` output. Run git with `--no-ext-diff` and `core.quotePath=false`, or an
/// external diff tool and quoted paths will not parse.
pub fn parse(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut old_line = 0;
    let mut new_line = 0;
    for raw in text.lines() {
        if let Some(rest) = raw.strip_prefix("diff --git ") {
            files.push(FileDiff {
                path: header_path(rest),
                from: None,
                status: Status::Modified,
                binary: false,
                hunks: Vec::new(),
                added: 0,
                removed: 0,
                truncated: false,
            });
            continue;
        }
        let Some(file) = files.last_mut() else { continue };
        if file.hunks.is_empty() || raw.starts_with("@@") {
            // Still in the file's header, or starting a hunk.
            if let Some(hunk) = parse_hunk_header(raw) {
                old_line = hunk.old_start;
                new_line = hunk.new_start;
                file.hunks.push(hunk);
            } else if raw.starts_with("new file mode") {
                file.status = Status::Added;
            } else if raw.starts_with("deleted file mode") {
                file.status = Status::Deleted;
            } else if let Some(from) = raw.strip_prefix("rename from ") {
                file.from = Some(from.to_string());
                file.status = Status::Renamed;
            } else if let Some(to) = raw.strip_prefix("rename to ") {
                file.path = to.to_string();
            } else if let Some(path) = raw.strip_prefix("+++ ") {
                if let Some(path) = path.strip_prefix("b/") {
                    file.path = path.trim_end_matches('\t').to_string();
                }
            } else if raw.starts_with("Binary files ") || raw == "GIT binary patch" {
                file.binary = true;
            }
            continue;
        }
        let Some(hunk) = file.hunks.last_mut() else { continue };
        let (kind, body) = match raw.as_bytes().first() {
            Some(b'+') => (Kind::Added, &raw[1..]),
            Some(b'-') => (Kind::Removed, &raw[1..]),
            Some(b' ') => (Kind::Context, &raw[1..]),
            // "\ No newline at end of file" belongs to the line above it.
            Some(b'\\') => continue,
            None => (Kind::Context, ""),
            _ => continue,
        };
        let (old, new) = match kind {
            Kind::Context => {
                old_line += 1;
                new_line += 1;
                (Some(old_line - 1), Some(new_line - 1))
            }
            Kind::Added => {
                new_line += 1;
                file.added += 1;
                (None, Some(new_line - 1))
            }
            Kind::Removed => {
                old_line += 1;
                file.removed += 1;
                (Some(old_line - 1), None)
            }
        };
        hunk.lines.push(Line { kind, old, new, text: body.to_string(), words: Vec::new() });
    }
    for file in &mut files {
        for hunk in &mut file.hunks {
            mark_words(hunk);
        }
    }
    files
}

/// `a/x b/x`: both halves are the same path unless the file was renamed, and the rename lines
/// that follow fix that case, so the half after the middle ` b/` is enough.
fn header_path(rest: &str) -> String {
    let middle = rest.len() / 2;
    if let Some(at) =
        rest.match_indices(" b/").map(|(at, _)| at).min_by_key(|at| at.abs_diff(middle))
    {
        return rest[at + 3..].to_string();
    }
    rest.strip_prefix("a/").unwrap_or(rest).to_string()
}

/// `@@ -12,7 +12,9 @@ fn main() {`
pub(crate) fn parse_hunk_header(line: &str) -> Option<Hunk> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, section) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |text: &str| -> Option<(u32, u32)> {
        match text.split_once(',') {
            Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
            None => Some((text.parse().ok()?, 1)),
        }
    };
    let (old_start, old_count) = range(old)?;
    let (new_start, new_count) = range(new)?;
    Some(Hunk {
        old_start,
        old_count,
        new_start,
        new_count,
        section: section.trim().to_string(),
        lines: Vec::new(),
    })
}

/// Pairs each run of removed lines with the run of added lines after it, line by line, and
/// marks the words that differ inside each pair.
fn mark_words(hunk: &mut Hunk) {
    let mut at = 0;
    while at < hunk.lines.len() {
        if hunk.lines[at].kind != Kind::Removed {
            at += 1;
            continue;
        }
        let removed_start = at;
        while at < hunk.lines.len() && hunk.lines[at].kind == Kind::Removed {
            at += 1;
        }
        let added_start = at;
        while at < hunk.lines.len() && hunk.lines[at].kind == Kind::Added {
            at += 1;
        }
        let pairs = (added_start - removed_start).min(at - added_start);
        for offset in 0..pairs {
            let (old, new) = word_changes(
                &hunk.lines[removed_start + offset].text,
                &hunk.lines[added_start + offset].text,
            );
            hunk.lines[removed_start + offset].words = old;
            hunk.lines[added_start + offset].words = new;
        }
    }
}

/// Words, runs of spaces and single punctuation marks, as byte ranges.
fn tokens(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        let class = |c: char| {
            if c.is_alphanumeric() || c == '_' {
                0
            } else if c.is_whitespace() {
                1
            } else {
                2
            }
        };
        let kind = class(ch);
        let mut end = start + ch.len_utf8();
        if kind != 2 {
            while let Some(&(at, next)) = chars.peek() {
                if class(next) != kind {
                    break;
                }
                end = at + next.len_utf8();
                chars.next();
            }
        }
        found.push((start, end));
    }
    found
}

/// The changed byte ranges of two lines, from the longest common subsequence of their tokens.
pub fn word_changes(old: &str, new: &str) -> (Vec<Span>, Vec<Span>) {
    let a = tokens(old);
    let b = tokens(new);
    if a.len() > MAX_WORD_TOKENS || b.len() > MAX_WORD_TOKENS || a.is_empty() || b.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let text_a = |i: usize| &old[a[i].0..a[i].1];
    let text_b = |j: usize| &new[b[j].0..b[j].1];
    // lengths[i][j]: the common subsequence of a[i..] and b[j..].
    let width = b.len() + 1;
    let mut lengths = vec![0u16; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lengths[i * width + j] = if text_a(i) == text_b(j) {
                lengths[(i + 1) * width + j + 1] + 1
            } else {
                lengths[(i + 1) * width + j].max(lengths[i * width + j + 1])
            };
        }
    }
    let mut keep_a = vec![false; a.len()];
    let mut keep_b = vec![false; b.len()];
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if text_a(i) == text_b(j) {
            keep_a[i] = true;
            keep_b[j] = true;
            i += 1;
            j += 1;
        } else if lengths[(i + 1) * width + j] >= lengths[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let spans = |tokens: &[(usize, usize)], keep: &[bool]| -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        for (token, kept) in tokens.iter().zip(keep) {
            if *kept {
                continue;
            }
            match spans.last_mut() {
                Some(last) if last.end == token.0 => last.end = token.1,
                _ => spans.push(Span { start: token.0, end: token.1 }),
            }
        }
        spans
    };
    let old_spans = spans(&a, &keep_a);
    let new_spans = spans(&b, &keep_b);
    let share = |spans: &[Span], text: &str| {
        spans.iter().map(|s| s.end - s.start).sum::<usize>() as f32 / text.len().max(1) as f32
    };
    if share(&old_spans, old) > MAX_CHANGED_SHARE && share(&new_spans, new) > MAX_CHANGED_SHARE {
        return (Vec::new(), Vec::new());
    }
    (old_spans, new_spans)
}

/// One row of a side-by-side view: indexes into `Hunk::lines` for each side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitRow {
    pub left: Option<usize>,
    pub right: Option<usize>,
}

/// The rows of a hunk side by side: context on both sides, and each removed run beside the
/// added run that replaced it, with blanks where one side is longer.
pub fn split_rows(hunk: &Hunk) -> Vec<SplitRow> {
    let mut rows = Vec::new();
    let mut at = 0;
    let lines = &hunk.lines;
    while at < lines.len() {
        if lines[at].kind == Kind::Context {
            rows.push(SplitRow { left: Some(at), right: Some(at) });
            at += 1;
            continue;
        }
        let removed: Vec<usize> =
            (at..lines.len()).take_while(|&i| lines[i].kind == Kind::Removed).collect();
        at += removed.len();
        let added: Vec<usize> =
            (at..lines.len()).take_while(|&i| lines[i].kind == Kind::Added).collect();
        at += added.len();
        for row in 0..removed.len().max(added.len()) {
            rows.push(SplitRow { left: removed.get(row).copied(), right: added.get(row).copied() });
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "\
diff --git a/src/cart.ts b/src/cart.ts
index 1111111..2222222 100644
--- a/src/cart.ts
+++ b/src/cart.ts
@@ -10,4 +10,5 @@ export class Cart {
   items: Item[] = [];
-  total(): number {
+  total(currency: string): number {
+    log(currency);
     return 0;
@@ -40,2 +41,2 @@ export class Cart {
-  old() {}
+  renamed() {}
 }
\\ No newline at end of file
diff --git a/docs/new file.md b/docs/new file.md
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/docs/new file.md
@@ -0,0 +1,2 @@
+# Title
+body
diff --git a/old.rs b/new.rs
similarity index 90%
rename from old.rs
rename to new.rs
index 4444444..5555555 100644
--- a/old.rs
+++ b/new.rs
@@ -1 +1 @@
-fn a() {}
+fn b() {}
diff --git a/logo.png b/logo.png
new file mode 100644
index 0000000..6666666
Binary files /dev/null and b/logo.png differ
diff --git a/gone.txt b/gone.txt
deleted file mode 100644
index 7777777..0000000
--- a/gone.txt
+++ /dev/null
@@ -1 +0,0 @@
-bye
";

    #[test]
    fn files_statuses_and_paths_are_read_from_the_headers() {
        let files = parse(PATCH);
        let summary: Vec<(&str, Status, bool)> =
            files.iter().map(|f| (f.path.as_str(), f.status, f.binary)).collect();
        assert_eq!(
            summary,
            [
                ("src/cart.ts", Status::Modified, false),
                ("docs/new file.md", Status::Added, false),
                ("new.rs", Status::Renamed, false),
                ("logo.png", Status::Added, true),
                ("gone.txt", Status::Deleted, false),
            ]
        );
        assert_eq!(files[2].from.as_deref(), Some("old.rs"));
        assert_eq!((files[0].added, files[0].removed), (3, 2));
        assert_eq!(files[4].path, "gone.txt", "a deletion keeps its name, not /dev/null");
    }

    #[test]
    fn every_line_carries_the_numbers_of_both_sides() {
        let files = parse(PATCH);
        let hunk = &files[0].hunks[0];
        assert_eq!(hunk.section, "export class Cart {");
        let numbers: Vec<(Kind, Option<u32>, Option<u32>)> =
            hunk.lines.iter().map(|l| (l.kind, l.old, l.new)).collect();
        assert_eq!(
            numbers,
            [
                (Kind::Context, Some(10), Some(10)),
                (Kind::Removed, Some(11), None),
                (Kind::Added, None, Some(11)),
                (Kind::Added, None, Some(12)),
                (Kind::Context, Some(12), Some(13)),
            ]
        );
        let second = &files[0].hunks[1];
        assert_eq!(second.lines.len(), 3, "the no-newline marker is not a line");
        assert_eq!(files[2].hunks[0].old_count, 1, "a count left out means one line");
    }

    #[test]
    fn only_the_changed_words_of_a_paired_line_are_marked() {
        let files = parse(PATCH);
        let lines = &files[0].hunks[0].lines;
        fn marked(line: &Line) -> Vec<&str> {
            line.words.iter().map(|s| &line.text[s.start..s.end]).collect()
        }
        assert_eq!(marked(&lines[2]), ["currency: string"]);
        assert!(marked(&lines[1]).is_empty(), "nothing was taken out of the old line");
        assert!(lines[3].words.is_empty(), "an added line with no partner has no word marks");
        let renamed = &files[0].hunks[1].lines;
        assert_eq!(marked(&renamed[0]), ["old"]);
        assert_eq!(marked(&renamed[1]), ["renamed"]);
    }

    #[test]
    fn a_rewritten_line_gets_no_word_marks() {
        let (old, new) = word_changes("let a = compute(x);", "return fetchAll().then(done)");
        assert!(old.is_empty() && new.is_empty());
        let (old, new) = word_changes("é = 1", "é = 2");
        assert_eq!((old, new), (vec![Span { start: 5, end: 6 }], vec![Span { start: 5, end: 6 }]));
    }

    #[test]
    fn side_by_side_puts_replacements_beside_each_other() {
        let files = parse(PATCH);
        let rows = split_rows(&files[0].hunks[0]);
        let shape: Vec<(Option<usize>, Option<usize>)> =
            rows.iter().map(|r| (r.left, r.right)).collect();
        assert_eq!(
            shape,
            [(Some(0), Some(0)), (Some(1), Some(2)), (None, Some(3)), (Some(4), Some(4))]
        );
    }

    #[test]
    fn gaps_count_the_folded_lines_between_and_after_hunks() {
        let files = parse(PATCH);
        let gaps = files[0].gaps(Some(60));
        assert_eq!(
            gaps,
            [
                Gap { before_hunk: Some(0), new_start: 1, new_end: 9 },
                Gap { before_hunk: Some(1), new_start: 15, new_end: 40 },
                Gap { before_hunk: None, new_start: 43, new_end: 60 },
            ]
        );
        assert_eq!(gaps[1].len(), 26);
        assert!(files[3].gaps(Some(10)).is_empty(), "a binary file has nothing to fold");
    }
}
