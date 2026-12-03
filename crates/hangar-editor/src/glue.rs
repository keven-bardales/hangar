//! What the editor asks a language server, as a trait the host implements. hangar-next answers
//! through the daemon (`hangar_proto::code`); the crate itself never opens a socket. Each
//! request returns a channel, the way `hangar_client::Client::code` does, and the editor
//! checks it on `poll`, so a slow server never blocks a keystroke.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use crate::buffer::{Buffer, EditKind};

/// A place in a file: zero-based line and the column in UTF-8 bytes of that line, the units
/// `hangar_proto::code` uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: Point,
    pub end: Point,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub path: PathBuf,
    pub span: Span,
}

/// One entry of a file's outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub detail: Option<String>,
    /// The protocol's `SymbolKind`: 5 class, 6 method, 12 function, 13 variable...
    pub kind: u32,
    pub span: Span,
    pub name_span: Span,
    pub children: Vec<Symbol>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub span: Span,
    pub text: String,
}

/// A rename's replacements in one file, all against its text before any of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEdits {
    pub path: PathBuf,
    pub edits: Vec<Edit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// A problem the server reports, drawn as a wavy underline with its message on hover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Span,
    pub severity: Severity,
    pub message: String,
}

/// Where the cursor is: the file, the place, and the text when it has unsaved changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub path: PathBuf,
    pub at: Point,
    pub text: Option<String>,
}

/// An answer still on its way. `Err` carries the message the editor shows, such as
/// "TypeScript: sin servidor · npm install -g typescript-language-server typescript@6".
pub type Reply<T> = Receiver<Result<T, String>>;

/// The language features the host provides.
pub trait LanguageHost {
    fn definition(&self, request: &Request) -> Reply<Vec<Place>>;
    fn implementations(&self, request: &Request) -> Reply<Vec<Place>>;
    fn references(&self, request: &Request) -> Reply<Vec<Place>>;
    /// The signature and documentation at the cursor, as plain text.
    fn hover(&self, request: &Request) -> Reply<Option<String>>;
    fn symbols(&self, request: &Request) -> Reply<Vec<Symbol>>;
    fn rename(&self, request: &Request, new_name: &str) -> Reply<Vec<FileEdits>>;
}

/// A reply that is already there.
pub fn ready<T>(value: Result<T, String>) -> Reply<T> {
    let (tx, rx) = mpsc::channel();
    // The receiver is alive right here, so the send cannot fail.
    let _ = tx.send(value);
    rx
}

/// A host with no language server: every request answers that none is available.
pub struct NoLanguage;

const NO_SERVER: &str = "Sin servidor de lenguaje para este archivo";

impl LanguageHost for NoLanguage {
    fn definition(&self, _: &Request) -> Reply<Vec<Place>> {
        ready(Err(NO_SERVER.into()))
    }
    fn implementations(&self, _: &Request) -> Reply<Vec<Place>> {
        ready(Err(NO_SERVER.into()))
    }
    fn references(&self, _: &Request) -> Reply<Vec<Place>> {
        ready(Err(NO_SERVER.into()))
    }
    fn hover(&self, _: &Request) -> Reply<Option<String>> {
        ready(Err(NO_SERVER.into()))
    }
    fn symbols(&self, _: &Request) -> Reply<Vec<Symbol>> {
        ready(Err(NO_SERVER.into()))
    }
    fn rename(&self, _: &Request, _: &str) -> Reply<Vec<FileEdits>> {
        ready(Err(NO_SERVER.into()))
    }
}

/// Converts a point to a char position of the buffer, clamped to the line.
pub fn point_to_offset(buffer: &Buffer, point: Point) -> usize {
    let line = (point.line as usize).min(buffer.len_lines().saturating_sub(1));
    let text = buffer.line(line);
    let mut byte = 0;
    let mut col = 0;
    for c in text.chars() {
        if byte >= point.column as usize {
            break;
        }
        byte += c.len_utf8();
        col += 1;
    }
    buffer.line_start(line) + col
}

pub fn offset_to_point(buffer: &Buffer, at: usize) -> Point {
    let (line, col) = buffer.position(at);
    let text = buffer.line(line);
    let column: usize = text.chars().take(col).map(char::len_utf8).sum();
    Point { line: line as u32, column: column as u32 }
}

/// Applies one file's rename edits to an open buffer as a single undo step.
pub fn apply_edits(buffer: &mut Buffer, edits: &[Edit]) {
    let changes = edits
        .iter()
        .map(|e| {
            (
                point_to_offset(buffer, e.span.start)..point_to_offset(buffer, e.span.end),
                e.text.clone(),
            )
        })
        .collect();
    buffer.seal();
    buffer.apply(changes, EditKind::Other);
}

/// Applies edits to a text that is not open, for the host to write to disk.
pub fn apply_edits_to_text(text: &str, edits: &[Edit]) -> String {
    let mut buffer = Buffer::new(text);
    apply_edits(&mut buffer, edits);
    buffer.text_for_disk()
}

/// A place the cursor was, for going back and forward.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
}

/// Alt+Left and Alt+Right: the jumps made, across files. The host keeps one and shares it
/// between every open editor.
#[derive(Clone, Debug, Default)]
pub struct History {
    back: Vec<Location>,
    forward: Vec<Location>,
}

/// Jumps within this many lines of the last entry replace it, so walking a function does not
/// fill the history.
const NEAR_LINES: usize = 10;

impl History {
    /// Records where the cursor was before a jump.
    pub fn push(&mut self, from: Location) {
        self.forward.clear();
        if let Some(last) = self.back.last_mut()
            && last.path == from.path
            && last.line.abs_diff(from.line) <= NEAR_LINES
        {
            *last = from;
            return;
        }
        self.back.push(from);
        if self.back.len() > 200 {
            self.back.remove(0);
        }
    }

    pub fn back(&mut self, current: Location) -> Option<Location> {
        let target = self.back.pop()?;
        self.forward.push(current);
        Some(target)
    }

    pub fn forward(&mut self, current: Location) -> Option<Location> {
        let target = self.forward.pop()?;
        self.back.push(current);
        Some(target)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

/// The places grouped by file, in the order they came, for the references list.
pub fn group_by_file(places: &[Place]) -> Vec<(&Path, Vec<&Place>)> {
    let mut groups: Vec<(&Path, Vec<&Place>)> = Vec::new();
    for place in places {
        match groups.iter_mut().find(|(p, _)| *p == place.path.as_path()) {
            Some((_, list)) => list.push(place),
            None => groups.push((place.path.as_path(), vec![place])),
        }
    }
    groups
}

/// The outline flattened with each entry's depth, for the Ctrl+Shift+O list.
pub fn flatten_symbols(symbols: &[Symbol]) -> Vec<(usize, &Symbol)> {
    fn walk<'a>(list: &'a [Symbol], depth: usize, out: &mut Vec<(usize, &'a Symbol)>) {
        for s in list {
            out.push((depth, s));
            walk(&s.children, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(symbols, 0, &mut out);
    out
}

/// A short name for a symbol kind, shown before its name.
pub fn kind_label(kind: u32) -> &'static str {
    match kind {
        2 => "mod",
        5 | 23 => "class",
        6 => "método",
        8 => "campo",
        9 => "new",
        10 => "enum",
        11 => "interfaz",
        12 => "fn",
        13 => "var",
        14 => "const",
        22 => "variante",
        26 => "tipo",
        _ => "·",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(l1: u32, c1: u32, l2: u32, c2: u32) -> Span {
        Span { start: Point { line: l1, column: c1 }, end: Point { line: l2, column: c2 } }
    }

    #[test]
    fn byte_columns_convert_to_chars_and_back() {
        let b = Buffer::new("x\nñandú = 1");
        let at = point_to_offset(&b, Point { line: 1, column: 7 });
        assert_eq!(at, 2 + 5);
        assert_eq!(offset_to_point(&b, at), Point { line: 1, column: 7 });
    }

    #[test]
    fn rename_edits_apply_as_one_undo_step() {
        let mut b = Buffer::new("let item = 1;\nuse(item);");
        let edits = vec![
            Edit { span: span(0, 4, 0, 8), text: "entry".into() },
            Edit { span: span(1, 4, 1, 8), text: "entry".into() },
        ];
        apply_edits(&mut b, &edits);
        assert_eq!(b.text(), "let entry = 1;\nuse(entry);");
        b.undo();
        assert_eq!(b.text(), "let item = 1;\nuse(item);");
        assert_eq!(
            apply_edits_to_text("a\r\nitem", &[Edit { span: span(1, 0, 1, 4), text: "x".into() }]),
            "a\r\nx"
        );
    }

    #[test]
    fn history_goes_back_and_forward_and_merges_near_jumps() {
        let loc = |path: &str, line| Location { path: path.into(), line, col: 0 };
        let mut h = History::default();
        h.push(loc("a.rs", 10));
        h.push(loc("a.rs", 12));
        h.push(loc("b.rs", 3));
        assert_eq!(h.back(loc("c.rs", 1)), Some(loc("b.rs", 3)));
        assert_eq!(h.back(loc("b.rs", 3)), Some(loc("a.rs", 12)));
        assert!(!h.can_go_back());
        assert_eq!(h.forward(loc("a.rs", 12)), Some(loc("b.rs", 3)));
        h.push(loc("d.rs", 0));
        assert!(!h.can_go_forward());
    }

    #[test]
    fn references_group_by_file_in_arrival_order() {
        let place = |p: &str, l| Place { path: p.into(), span: span(l, 0, l, 1) };
        let list = [place("b.rs", 1), place("a.rs", 2), place("b.rs", 5)];
        let groups = group_by_file(&list);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, Path::new("b.rs"));
        assert_eq!(groups[0].1.len(), 2);
    }
}
