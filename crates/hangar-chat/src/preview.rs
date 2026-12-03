//! What an edit changed and what a read showed, kept as a place to read it from.
//!
//! Claude Code writes a tool's full result beside its answer, in the line's `toolUseResult`:
//! the hunks of an `Edit` or `Write` (`structuredPatch`, plus the whole original file), the
//! lines a `Read` returned. Following a conversation only counts them (`+12 −3`); the hunks
//! are read again from that one line when he opens the row, the way pictures are, so a
//! session that edited big files costs nothing to follow.

use serde::Deserialize;
use serde_json::value::RawValue;
use std::borrow::Cow;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

/// An inline preview of one tool call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    /// An edit or a write: the file and how many lines it added and removed.
    Diff { line: u64, path: String, added: usize, removed: usize },
    /// A read: the file and which of its lines came back.
    File { line: u64, path: String, start: u32, lines: u32 },
}

impl Preview {
    pub fn line(&self) -> u64 {
        match self {
            Preview::Diff { line, .. } | Preview::File { line, .. } => *line,
        }
    }

    pub fn path(&self) -> &str {
        match self {
            Preview::Diff { path, .. } | Preview::File { path, .. } => path,
        }
    }
}

/// What a line of a hunk is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Same,
    Added,
    Removed,
}

/// One line of a hunk, with its number on each side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub mark: Mark,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Deserialize)]
struct RawResult<'a> {
    #[serde(rename = "filePath", borrow, default)]
    file_path: Option<Cow<'a, str>>,
    #[serde(rename = "structuredPatch", borrow, default)]
    patch: Option<Vec<RawHunk<'a>>>,
    #[serde(rename = "type", borrow, default)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    content: Option<&'a RawValue>,
    #[serde(borrow, default)]
    file: Option<RawFile<'a>>,
}

#[derive(Deserialize)]
struct RawHunk<'a> {
    #[serde(borrow, default)]
    lines: Vec<Cow<'a, str>>,
}

#[derive(Deserialize)]
struct RawFile<'a> {
    #[serde(rename = "filePath", borrow, default)]
    file_path: Option<Cow<'a, str>>,
    #[serde(rename = "startLine", default)]
    start: Option<u32>,
    #[serde(rename = "numLines", default)]
    lines: Option<u32>,
}

/// The preview a `toolUseResult` holds, counted without copying its text.
pub(crate) fn of_result(raw: &RawValue, line: u64) -> Option<Preview> {
    let result: RawResult = serde_json::from_str(raw.get()).ok()?;
    if let Some(file) = result.file {
        return Some(Preview::File {
            line,
            path: file.file_path?.into_owned(),
            start: file.start.unwrap_or(1),
            lines: file.lines.unwrap_or(0),
        });
    }
    let path = result.file_path?.into_owned();
    let patch = result.patch?;
    let (mut added, mut removed) = (0, 0);
    for hunk in &patch {
        for said in &hunk.lines {
            match said.as_bytes().first() {
                Some(b'+') => added += 1,
                Some(b'-') => removed += 1,
                _ => {}
            }
        }
    }
    if patch.is_empty() && result.kind.as_deref() == Some("create") {
        // A new file has no hunks; every line of it is added.
        let content: String = result.content.and_then(|c| serde_json::from_str(c.get()).ok())?;
        added = content.lines().count();
    }
    Some(Preview::Diff { line, path, added, removed })
}

/// The hunks of the edit whose answer is the transcript line at `line`.
pub fn read_hunks(transcript: &Path, line: u64) -> io::Result<Vec<Vec<DiffLine>>> {
    let text = line_at(transcript, line)?;
    let raw: serde_json::Value = serde_json::from_str(&text).map_err(io::Error::other)?;
    let result = &raw["toolUseResult"];
    let Some(patch) = result["structuredPatch"].as_array().filter(|p| !p.is_empty()) else {
        // A created file: its content is one hunk of added lines.
        let content = result["content"].as_str().unwrap_or_default();
        let lines = content.lines().enumerate().map(|(at, said)| DiffLine {
            mark: Mark::Added,
            old: None,
            new: Some(at as u32 + 1),
            text: said.to_string(),
        });
        return Ok(vec![lines.collect()]);
    };
    let mut hunks = Vec::with_capacity(patch.len());
    for hunk in patch {
        let mut old = hunk["oldStart"].as_u64().unwrap_or(1) as u32;
        let mut new = hunk["newStart"].as_u64().unwrap_or(1) as u32;
        let mut lines = Vec::new();
        for said in hunk["lines"].as_array().into_iter().flatten().filter_map(|l| l.as_str()) {
            let (mark, rest) = match said.as_bytes().first() {
                Some(b'+') => (Mark::Added, &said[1..]),
                Some(b'-') => (Mark::Removed, &said[1..]),
                Some(b' ') => (Mark::Same, &said[1..]),
                _ => (Mark::Same, said),
            };
            let (o, n) = match mark {
                Mark::Added => (None, Some(new)),
                Mark::Removed => (Some(old), None),
                Mark::Same => (Some(old), Some(new)),
            };
            old += u32::from(mark != Mark::Added);
            new += u32::from(mark != Mark::Removed);
            lines.push(DiffLine { mark, old: o, new: n, text: rest.to_string() });
        }
        hunks.push(lines);
    }
    Ok(hunks)
}

/// The first `max` lines a read returned, with the number of the first one.
pub fn read_file(transcript: &Path, line: u64, max: usize) -> io::Result<(u32, Vec<String>)> {
    let text = line_at(transcript, line)?;
    let raw: serde_json::Value = serde_json::from_str(&text).map_err(io::Error::other)?;
    let file = &raw["toolUseResult"]["file"];
    let start = file["startLine"].as_u64().unwrap_or(1) as u32;
    let content = file["content"].as_str().unwrap_or_default();
    Ok((start, content.lines().take(max).map(str::to_string).collect()))
}

/// The transcript line that starts at byte `offset`.
fn line_at(path: &Path, offset: u64) -> io::Result<String> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut text = String::new();
    BufReader::new(file).read_line(&mut text)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(text: &str) -> Box<RawValue> {
        RawValue::from_string(text.to_string()).unwrap()
    }

    #[test]
    fn an_edit_is_counted_from_its_hunks_without_its_text() {
        let result = raw(
            r#"{"filePath":"src/a.rs","originalFile":"big","structuredPatch":[{"oldStart":3,"oldLines":2,"newStart":3,"newLines":3,"lines":[" a","-b","+c","+d"]},{"oldStart":40,"oldLines":1,"newStart":41,"newLines":1,"lines":["-x","+y"]}]}"#,
        );
        assert_eq!(
            of_result(&result, 7),
            Some(Preview::Diff { line: 7, path: "src/a.rs".into(), added: 3, removed: 2 })
        );
    }

    #[test]
    fn a_created_file_counts_every_line_and_a_read_names_its_lines() {
        let created =
            raw(r#"{"type":"create","filePath":"n.rs","content":"a\nb\n","structuredPatch":[]}"#);
        assert_eq!(
            of_result(&created, 1),
            Some(Preview::Diff { line: 1, path: "n.rs".into(), added: 2, removed: 0 })
        );
        let read = raw(
            r#"{"type":"text","file":{"filePath":"r.rs","content":"x","numLines":30,"startLine":10,"totalLines":99}}"#,
        );
        assert_eq!(
            of_result(&read, 2),
            Some(Preview::File { line: 2, path: "r.rs".into(), start: 10, lines: 30 })
        );
        assert_eq!(of_result(&raw(r#"{"stdout":"ok"}"#), 3), None, "a command has none");
    }

    #[test]
    fn the_hunks_are_read_back_from_their_line_with_both_numbers() {
        let dir = std::env::temp_dir().join(format!("hangar-chat-preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        let first = "{\"type\":\"user\"}\n";
        let edit = r#"{"type":"user","toolUseResult":{"filePath":"a.rs","structuredPatch":[{"oldStart":3,"newStart":3,"lines":[" a","-b","+c"]}]}}"#;
        let read = r#"{"type":"user","toolUseResult":{"file":{"filePath":"r.rs","content":"one\ntwo\nthree","startLine":5}}}"#;
        std::fs::write(&path, format!("{first}{edit}\n{read}\n")).unwrap();
        let hunks = read_hunks(&path, first.len() as u64).unwrap();
        assert_eq!(
            hunks,
            vec![vec![
                DiffLine { mark: Mark::Same, old: Some(3), new: Some(3), text: "a".into() },
                DiffLine { mark: Mark::Removed, old: Some(4), new: None, text: "b".into() },
                DiffLine { mark: Mark::Added, old: None, new: Some(4), text: "c".into() },
            ]]
        );
        let at = (first.len() + edit.len() + 1) as u64;
        assert_eq!(read_file(&path, at, 2).unwrap(), (5, vec!["one".into(), "two".into()]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
