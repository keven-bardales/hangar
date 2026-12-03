//! Find and replace inside one file: plain text or a regular expression, with case and whole
//! word switches, as VS Code's find widget offers.

use regex::{Regex, RegexBuilder};
use std::ops::Range;

use crate::buffer::{Buffer, EditKind};

/// More matches than this are counted as "más de N" and not all marked.
pub const MAX_MATCHES: usize = 20_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

/// The matches of a query, in chars, for one version of the text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Matches {
    pub ranges: Vec<Range<usize>>,
    /// More than `MAX_MATCHES` matched.
    pub truncated: bool,
}

pub fn compile(query: &str, options: FindOptions) -> Result<Regex, String> {
    let pattern = if options.regex { query.to_string() } else { regex::escape(query) };
    let pattern = if options.whole_word { format!(r"\b(?:{pattern})\b") } else { pattern };
    RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .multi_line(true)
        .build()
        .map_err(|e| match e {
            regex::Error::Syntax(text) => {
                text.lines().last().unwrap_or("expresión inválida").trim().to_string()
            }
            _ => "la expresión es demasiado grande".to_string(),
        })
}

/// Every match of `query` in the buffer. An empty query matches nothing; an invalid
/// expression is an error the find bar shows.
pub fn search(buffer: &Buffer, query: &str, options: FindOptions) -> Result<Matches, String> {
    if query.is_empty() {
        return Ok(Matches::default());
    }
    let regex = compile(query, options)?;
    let text = buffer.text();
    let rope = buffer.rope();
    let mut found = Matches::default();
    for m in regex.find_iter(&text) {
        if m.start() == m.end() {
            continue;
        }
        if found.ranges.len() == MAX_MATCHES {
            found.truncated = true;
            break;
        }
        found.ranges.push(rope.byte_to_char(m.start())..rope.byte_to_char(m.end()));
    }
    Ok(found)
}

/// The match at or after `at` (wrapping to the first), or the one before it when going back.
pub fn nearest(matches: &[Range<usize>], at: usize, forward: bool) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    if forward {
        Some(matches.iter().position(|m| m.start >= at).unwrap_or(0))
    } else {
        Some(matches.iter().rposition(|m| m.end <= at).unwrap_or(matches.len() - 1))
    }
}

/// What replaces one match: the replacement text, with `$1` groups expanded for expressions.
fn replacement(regex: &Regex, matched: &str, with: &str, options: FindOptions) -> String {
    if !options.regex {
        return with.to_string();
    }
    match regex.captures(matched) {
        Some(caps) => {
            let mut out = String::new();
            caps.expand(with, &mut out);
            out
        }
        None => with.to_string(),
    }
}

/// Replaces the given match; returns false when it no longer matches the query.
pub fn replace_one(
    buffer: &mut Buffer,
    range: Range<usize>,
    query: &str,
    with: &str,
    options: FindOptions,
) -> bool {
    let Ok(regex) = compile(query, options) else { return false };
    let matched = buffer.slice(range.clone());
    if !regex.find(&matched).is_some_and(|m| m.start() == 0 && m.end() == matched.len()) {
        return false;
    }
    let text = replacement(&regex, &matched, with, options);
    buffer.seal();
    buffer.apply(vec![(range, text)], EditKind::Other);
    true
}

/// "Todo": every match replaced in one undo step; returns how many.
pub fn replace_all(buffer: &mut Buffer, query: &str, with: &str, options: FindOptions) -> usize {
    let Ok(regex) = compile(query, options) else { return 0 };
    let Ok(found) = search(buffer, query, options) else { return 0 };
    let edits: Vec<(Range<usize>, String)> = found
        .ranges
        .iter()
        .map(|r| {
            let matched = buffer.slice(r.clone());
            (r.clone(), replacement(&regex, &matched, with, options))
        })
        .collect();
    let count = edits.len();
    buffer.seal();
    buffer.apply(edits, EditKind::Other);
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranges(buffer: &Buffer, query: &str, options: FindOptions) -> Vec<Range<usize>> {
        search(buffer, query, options).expect("valid query").ranges
    }

    #[test]
    fn case_and_whole_word_narrow_the_matches() {
        let b = Buffer::new("Item items item ítem");
        let any = FindOptions::default();
        assert_eq!(ranges(&b, "item", any), [0..4, 5..9, 11..15]);
        let case = FindOptions { case_sensitive: true, ..any };
        assert_eq!(ranges(&b, "item", case), [5..9, 11..15]);
        let word = FindOptions { whole_word: true, ..any };
        assert_eq!(ranges(&b, "item", word), [0..4, 11..15]);
    }

    #[test]
    fn positions_are_chars_not_bytes() {
        let b = Buffer::new("ñandú ñandú");
        assert_eq!(ranges(&b, "ú", FindOptions::default()), [4..5, 10..11]);
    }

    #[test]
    fn expressions_match_and_replace_with_groups() {
        let mut b = Buffer::new("let a = 1;\nlet b = 22;");
        let re = FindOptions { regex: true, case_sensitive: true, ..Default::default() };
        assert_eq!(ranges(&b, r"\d+", re), [8..9, 19..21]);
        assert!(search(&b, "(", re).is_err());
        assert_eq!(replace_all(&mut b, r"let (\w)", "const $1", re), 2);
        assert_eq!(b.text(), "const a = 1;\nconst b = 22;");
        b.undo();
        assert_eq!(b.text(), "let a = 1;\nlet b = 22;");
    }

    #[test]
    fn replace_one_checks_the_match_is_still_there() {
        let mut b = Buffer::new("foo bar");
        assert!(replace_one(&mut b, 0..3, "foo", "baz", FindOptions::default()));
        assert_eq!(b.text(), "baz bar");
        assert!(!replace_one(&mut b, 0..3, "foo", "x", FindOptions::default()));
    }

    #[test]
    fn nearest_wraps_in_both_directions() {
        let m = [2..3, 8..9];
        assert_eq!(nearest(&m, 0, true), Some(0));
        assert_eq!(nearest(&m, 5, true), Some(1));
        assert_eq!(nearest(&m, 9, true), Some(0));
        assert_eq!(nearest(&m, 5, false), Some(0));
        assert_eq!(nearest(&m, 1, false), Some(1));
    }
}
