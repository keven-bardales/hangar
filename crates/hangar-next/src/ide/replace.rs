//! Replace across files, from the folder search panel, as VS Code's search view does it: a
//! preview of each change in the hit list, one hit or every listed file at once. The matching
//! is the find bar's (`hangar_editor::find`), so the case, word and regex switches mean the
//! same thing here, and a regex replacement expands `$1`.

use std::path::PathBuf;

use hangar_editor::buffer::Buffer;
use hangar_editor::find::{self, FindOptions};
use hangar_editor::glue::{self, Edit, FileEdits, Span};

/// What to replace with what, under the search panel's switches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub query: String,
    pub with: String,
    pub options: FindOptions,
}

/// A piece of a previewed line: kept, struck out (the match) or put in (its replacement).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Same(String),
    Removed(String),
    Added(String),
}

/// Which lines of a file a replace touches: one hit's line, or every match in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    /// The hit's one-based line and the text the search saw on it; `None` is the whole file.
    pub line: Option<(u32, String)>,
}

impl Pattern {
    /// What replaces a match, with `$1` groups expanded for expressions.
    fn replacer(&self) -> Result<impl Fn(&str) -> String + '_, String> {
        let regex = find::compile(&self.query, self.options)?;
        Ok(move |matched: &str| {
            if !self.options.regex {
                return self.with.clone();
            }
            match regex.captures(matched) {
                Some(caps) => {
                    let mut out = String::new();
                    caps.expand(&self.with, &mut out);
                    out
                }
                None => self.with.clone(),
            }
        })
    }

    /// The byte ranges of the matches in one line.
    fn matches_in(&self, line: &str) -> Result<Vec<(usize, usize)>, String> {
        let regex = find::compile(&self.query, self.options)?;
        Ok(regex.find_iter(line).map(|m| (m.start(), m.end())).filter(|(a, b)| a < b).collect())
    }
}

/// The hit's line with each match struck and its replacement after it, indentation dropped.
/// `None` when nothing on the line matches any more (the query changed, or a bad pattern).
pub fn preview(line: &str, pattern: &Pattern) -> Option<Vec<Piece>> {
    if pattern.query.is_empty() {
        return None;
    }
    let line = line.trim_start();
    let replace = pattern.replacer().ok()?;
    let mut pieces = Vec::new();
    let mut at = 0;
    for (start, end) in pattern.matches_in(line).ok()? {
        let (Some(before), Some(matched)) = (line.get(at..start), line.get(start..end)) else {
            continue;
        };
        if !before.is_empty() {
            pieces.push(Piece::Same(before.to_string()));
        }
        pieces.push(Piece::Removed(matched.to_string()));
        let with = replace(matched);
        if !with.is_empty() {
            pieces.push(Piece::Added(with));
        }
        at = end;
    }
    if !pieces.iter().any(|p| matches!(p, Piece::Removed(_))) {
        return None;
    }
    if let Some(rest) = line.get(at..).filter(|r| !r.is_empty()) {
        pieces.push(Piece::Same(rest.trim_end().to_string()));
    }
    Some(pieces)
}

/// Why a target was left alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    /// The hit's line no longer reads as it did when the search ran.
    Stale,
    /// Nothing matched.
    Nothing,
}

/// The edits a replace makes in `text`, against the text before any of them. A hit's line
/// that changed since the search is left alone, so a replace never lands on another line.
pub fn edits(text: &str, target: &Target, pattern: &Pattern) -> Result<Vec<Edit>, Skip> {
    let replace = pattern.replacer().map_err(|_| Skip::Nothing)?;
    let buffer = Buffer::new(text);
    let only = match &target.line {
        Some((line, seen)) => {
            let at = line.checked_sub(1).ok_or(Skip::Stale)? as usize;
            if at >= buffer.len_lines() || clean(&buffer.line(at)) != clean(seen) {
                return Err(Skip::Stale);
            }
            Some(at as u32)
        }
        None => None,
    };
    let found =
        find::search(&buffer, &pattern.query, pattern.options).map_err(|_| Skip::Nothing)?;
    let edits: Vec<Edit> = found
        .ranges
        .iter()
        .filter_map(|range| {
            let span = Span {
                start: glue::offset_to_point(&buffer, range.start),
                end: glue::offset_to_point(&buffer, range.end),
            };
            if only.is_some_and(|line| span.start.line != line) {
                return None;
            }
            let matched = buffer.slice(range.clone());
            Some(Edit { span, text: replace(&matched) })
        })
        .collect();
    if edits.is_empty() { Err(Skip::Nothing) } else { Ok(edits) }
}

fn clean(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

/// What a replace on disk did, for the panel's notice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub files: usize,
    pub changes: usize,
    pub stale: Vec<PathBuf>,
    pub failed: Vec<String>,
}

/// Reads, replaces and writes each target that is not open in a tab. Blocks: call it from a
/// worker thread. Each file is written whole, with its own line endings kept.
pub fn write(targets: Vec<Target>, pattern: &Pattern) -> Done {
    let mut done = Done::default();
    for target in targets {
        let text = match std::fs::read_to_string(&target.path) {
            Ok(text) => text,
            Err(e) => {
                done.failed.push(format!("{}: {e}", target.path.display()));
                continue;
            }
        };
        match edits(&text, &target, pattern) {
            Ok(edits) => {
                let file = FileEdits { path: target.path.clone(), edits };
                let new = glue::apply_edits_to_text(&text, &file.edits);
                match std::fs::write(&file.path, new) {
                    Ok(()) => {
                        done.files += 1;
                        done.changes += file.edits.len();
                    }
                    Err(e) => done.failed.push(format!("{}: {e}", file.path.display())),
                }
            }
            Err(Skip::Stale) => done.stale.push(target.path),
            Err(Skip::Nothing) => {}
        }
    }
    done
}

/// The panel's words for what a replace did, open files included.
pub fn notice(disk: &Done, open: &Done) -> String {
    let changes = disk.changes + open.changes;
    let files = disk.files + open.files;
    let mut words = match (changes, files) {
        (0, _) => "No había nada para reemplazar".to_string(),
        (1, _) => "1 reemplazo".to_string(),
        (n, 1) => format!("{n} reemplazos en 1 archivo"),
        (n, f) => format!("{n} reemplazos en {f} archivos"),
    };
    match open.files {
        0 => {}
        1 => words.push_str("; 1 archivo abierto quedó sin guardar"),
        n => words.push_str(&format!("; {n} archivos abiertos quedaron sin guardar")),
    }
    let stale: Vec<PathBuf> = disk.stale.iter().chain(&open.stale).cloned().collect();
    if !stale.is_empty() {
        words.push_str(&format!(
            "; no se tocó {}: cambió desde la búsqueda",
            names(&stale).join(", ")
        ));
    }
    if !disk.failed.is_empty() {
        words.push_str(&format!("; no pude escribir {}", disk.failed.join(", ")));
    }
    words
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
        .collect()
}
