//! Reads a transcript the way it grows: the end first, then only what was appended.
//!
//! Claude Code appends one JSON object per line and never rewrites a line, so a reader that
//! remembers how far it got only ever reads the new bytes. The old view read the last two
//! megabytes again on every change, which is most of what an update cost.
//!
//! The reader keeps two positions: `start`, the first byte of the oldest line it has handed
//! out, and `end`, how far it has read. The bytes after the last newline are a line the
//! agent is still writing; they wait in `partial` until the newline arrives.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// One complete line of the transcript and where it starts in the file.
///
/// The offset never changes for a line, so it is what identifies a turn across appends,
/// pages of older history and redraws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub offset: u64,
    pub text: String,
}

/// What a poll found.
#[derive(Debug, PartialEq, Eq)]
pub enum Poll {
    /// The file has not grown, or grew by part of a line.
    Unchanged,
    /// New complete lines, oldest first.
    Appended(Vec<Line>),
    /// The file shrank or was replaced: what was read no longer describes it, so the caller
    /// starts again from the tail.
    Reset,
}

pub struct TranscriptReader {
    path: PathBuf,
    /// Held open between polls: on Windows the first open after a write stalls 350 to 500 ms
    /// on the user's machine, and a poll through a held handle took 0.04 ms instead.
    file: File,
    /// The first byte of the oldest line handed out.
    start: u64,
    /// How far the file has been read.
    end: u64,
    /// The bytes of a line still being written.
    partial: Vec<u8>,
    /// When the file was created, where the platform says, so a file replaced by another one
    /// of the same or greater length is still noticed.
    born: Option<SystemTime>,
}

impl TranscriptReader {
    /// Opens a transcript at its last `window` bytes, starting at the first line boundary in
    /// them, and returns the complete lines found there.
    pub fn open_tail(path: &Path, window: u64) -> io::Result<(TranscriptReader, Vec<Line>)> {
        let file = File::open(path)?;
        let meta = file.metadata()?;
        let length = meta.len();
        let mut reader = TranscriptReader {
            path: path.to_path_buf(),
            file,
            start: length,
            end: length,
            partial: Vec::new(),
            born: meta.created().ok(),
        };
        let mut window = window.max(1);
        let (from, bytes, skip) = loop {
            let from = length.saturating_sub(window);
            let bytes = read_range(&reader.file, from, length)?;
            let skip = match from {
                0 => Some(0),
                _ => first_line_start(&bytes, from, &reader.file)?,
            };
            // No line starts inside the window: the line being written would be cut, so widen.
            match skip {
                Some(skip) => break (from, bytes, skip),
                None => window = window.saturating_mul(4),
            }
        };
        reader.start = from + skip as u64;
        let (lines, partial) = split(&bytes[skip..], reader.start);
        reader.partial = partial;
        Ok((reader, lines))
    }

    /// Whether the oldest line handed out is the first line of the file.
    pub fn at_start(&self) -> bool {
        self.start == 0
    }

    /// The first byte of the oldest line handed out.
    pub fn start(&self) -> u64 {
        self.start
    }

    /// Moves the oldest line back to `start`, a line offset already read, after the caller
    /// dropped the turns before it, so paging older reads them again instead of skipping them.
    pub fn rewind(&mut self, start: u64) {
        if start > self.start && start <= self.end {
            self.start = start;
        }
    }

    /// Up to `window` bytes of lines before the oldest one handed out, oldest first.
    ///
    /// The cut lands mid-line; that line is left for the next page, so every line comes out
    /// exactly once and whole.
    pub fn older(&mut self, window: u64) -> io::Result<Vec<Line>> {
        if self.start == 0 {
            return Ok(Vec::new());
        }
        let mut window = window.max(1);
        loop {
            let from = self.start.saturating_sub(window);
            let bytes = read_range(&self.file, from, self.start)?;
            let skip = match from {
                0 => Some(0),
                _ => bytes.iter().position(|byte| *byte == b'\n').map(|at| at + 1),
            };
            // A single line longer than the window: widen until it fits.
            let Some(skip) = skip.filter(|skip| *skip < bytes.len() || from == 0) else {
                window = window.saturating_mul(4);
                continue;
            };
            let begin = from + skip as u64;
            let (lines, rest) = split(&bytes[skip..], begin);
            debug_assert!(rest.is_empty(), "the page ends where a line starts");
            self.start = begin;
            return Ok(lines);
        }
    }

    /// The lines appended since the last read, or why there are none.
    pub fn poll(&mut self) -> io::Result<Poll> {
        let meta = fs::metadata(&self.path)?;
        let length = meta.len();
        let replaced =
            matches!((self.born, meta.created().ok()), (Some(was), Some(is)) if was != is);
        if length < self.end || replaced {
            return Ok(Poll::Reset);
        }
        if length == self.end {
            return Ok(Poll::Unchanged);
        }
        let fresh = read_range(&self.file, self.end, length)?;
        let line_start = self.end - self.partial.len() as u64;
        self.end = length;
        let mut bytes = std::mem::take(&mut self.partial);
        bytes.extend_from_slice(&fresh);
        let (lines, partial) = split(&bytes, line_start);
        self.partial = partial;
        Ok(match lines.is_empty() {
            true => Poll::Unchanged,
            false => Poll::Appended(lines),
        })
    }
}

/// The bytes of `[from, to)`.
fn read_range(file: &File, from: u64, to: u64) -> io::Result<Vec<u8>> {
    let mut file = file;
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::with_capacity((to - from) as usize);
    file.take(to - from).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Where the first whole line in a window that starts at `from` begins.
///
/// The byte before the window decides it: a window that starts right after a newline starts
/// on a whole line. `None` when no line starts inside the window.
fn first_line_start(bytes: &[u8], from: u64, file: &File) -> io::Result<Option<usize>> {
    let before = read_range(file, from - 1, from)?;
    if before.first() == Some(&b'\n') {
        return Ok(Some(0));
    }
    Ok(bytes.iter().position(|byte| *byte == b'\n').map(|at| at + 1))
}

/// Complete lines of `bytes`, which start at file offset `base`, and the unfinished rest.
///
/// A line is read lossily: a transcript is UTF-8, and one bad byte should cost one line's
/// accents, not the conversation.
fn split(bytes: &[u8], base: u64) -> (Vec<Line>, Vec<u8>) {
    let mut lines = Vec::new();
    let mut at = 0;
    while let Some(found) = bytes[at..].iter().position(|byte| *byte == b'\n') {
        let raw = &bytes[at..at + found];
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        if !raw.is_empty() {
            lines.push(Line {
                offset: base + at as u64,
                text: String::from_utf8_lossy(raw).into_owned(),
            });
        }
        at += found + 1;
    }
    (lines, bytes[at..].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir()
                .join(format!("hangar-chat-reader-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
        fn file(&self) -> PathBuf {
            self.0.join("s.jsonl")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn append(path: &Path, text: &str) {
        let mut file = fs::OpenOptions::new().append(true).create(true).open(path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn texts(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn the_tail_holds_whole_lines_with_their_offsets() {
        let scratch = Scratch::new("tail");
        let file = scratch.file();
        fs::write(&file, "aaaa\nbbbb\ncccc\n").unwrap();
        let (reader, lines) = TranscriptReader::open_tail(&file, 7).unwrap();
        assert_eq!(texts(&lines), ["cccc"], "the cut line `bbbb` is dropped");
        assert_eq!(lines[0].offset, 10);
        assert_eq!(reader.start(), 10);
        let (reader, lines) = TranscriptReader::open_tail(&file, 5).unwrap();
        assert_eq!(texts(&lines), ["cccc"], "a window starting at a line start keeps it");
        assert_eq!(reader.start(), 10);
        let (reader, lines) = TranscriptReader::open_tail(&file, 11).unwrap();
        assert_eq!(texts(&lines), ["bbbb", "cccc"]);
        assert_eq!(reader.start(), 5);
        let (reader, all) = TranscriptReader::open_tail(&file, 1_000).unwrap();
        assert_eq!(texts(&all), ["aaaa", "bbbb", "cccc"]);
        assert!(reader.at_start());
    }

    #[test]
    fn a_poll_reads_only_what_was_appended_and_waits_for_the_newline() {
        let scratch = Scratch::new("poll");
        let file = scratch.file();
        fs::write(&file, "one\n").unwrap();
        let (mut reader, _) = TranscriptReader::open_tail(&file, 1_000).unwrap();
        assert_eq!(reader.poll().unwrap(), Poll::Unchanged);

        append(&file, "two\nthr");
        let Poll::Appended(lines) = reader.poll().unwrap() else { panic!("expected lines") };
        assert_eq!(texts(&lines), ["two"]);
        assert_eq!(lines[0].offset, 4);
        assert_eq!(reader.poll().unwrap(), Poll::Unchanged, "half a line is not a line");

        append(&file, "ee\r\nfour\n");
        let Poll::Appended(lines) = reader.poll().unwrap() else { panic!("expected lines") };
        assert_eq!(texts(&lines), ["three", "four"], "the partial line is completed");
        assert_eq!(lines[0].offset, 8, "and keeps the offset where it started");
    }

    #[test]
    fn a_tail_ending_mid_line_finishes_that_line_on_the_next_poll() {
        let scratch = Scratch::new("midline");
        let file = scratch.file();
        fs::write(&file, "one\ntw").unwrap();
        let (mut reader, lines) = TranscriptReader::open_tail(&file, 1_000).unwrap();
        assert_eq!(texts(&lines), ["one"]);
        append(&file, "o\n");
        let Poll::Appended(lines) = reader.poll().unwrap() else { panic!("expected lines") };
        assert_eq!(lines, [Line { offset: 4, text: "two".into() }]);
    }

    #[test]
    fn a_tail_inside_the_line_being_written_widens_instead_of_cutting_it() {
        let scratch = Scratch::new("inside");
        let file = scratch.file();
        fs::write(&file, "one\ntwo-still-being-written").unwrap();
        let (mut reader, lines) = TranscriptReader::open_tail(&file, 5).unwrap();
        assert_eq!(texts(&lines), ["one"], "widened back to the last line boundary");
        append(&file, "\n");
        let Poll::Appended(lines) = reader.poll().unwrap() else { panic!("expected lines") };
        assert_eq!(lines, [Line { offset: 4, text: "two-still-being-written".into() }]);
    }

    #[test]
    fn a_file_that_shrinks_asks_for_a_fresh_start() {
        let scratch = Scratch::new("shrink");
        let file = scratch.file();
        fs::write(&file, "one\ntwo\n").unwrap();
        let (mut reader, _) = TranscriptReader::open_tail(&file, 1_000).unwrap();
        fs::write(&file, "x\n").unwrap();
        assert_eq!(reader.poll().unwrap(), Poll::Reset);
    }

    #[test]
    fn older_pages_give_every_line_once_and_whole() {
        let scratch = Scratch::new("older");
        let file = scratch.file();
        let body: String = (0..50).map(|n| format!("line number {n:02}\n")).collect();
        fs::write(&file, &body).unwrap();
        let (mut reader, mut seen) = TranscriptReader::open_tail(&file, 40).unwrap();
        let mut pages = 0;
        while !reader.at_start() {
            let mut page = reader.older(33).unwrap();
            assert!(!page.is_empty());
            page.append(&mut seen);
            seen = page;
            pages += 1;
        }
        let expected: Vec<String> = (0..50).map(|n| format!("line number {n:02}")).collect();
        assert_eq!(texts(&seen), expected.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(pages > 10, "the pages were small: {pages}");
        assert!(reader.older(33).unwrap().is_empty(), "nothing before the first line");
        for line in &seen {
            let at = line.offset as usize;
            assert_eq!(&body[at..at + line.text.len()], line.text, "offset of {}", line.text);
        }
    }

    #[test]
    fn a_line_longer_than_the_page_is_still_read_whole() {
        let scratch = Scratch::new("long");
        let file = scratch.file();
        let long = "x".repeat(500);
        fs::write(&file, format!("first\n{long}\nlast\n")).unwrap();
        let (mut reader, lines) = TranscriptReader::open_tail(&file, 6).unwrap();
        assert_eq!(texts(&lines), ["last"]);
        let page = reader.older(10).unwrap();
        assert_eq!(texts(&page), ["first", long.as_str()], "widened until the line fit");
        assert!(reader.at_start());
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_panic() {
        let scratch = Scratch::new("missing");
        assert!(TranscriptReader::open_tail(&scratch.0.join("nope.jsonl"), 10).is_err());
    }
}
