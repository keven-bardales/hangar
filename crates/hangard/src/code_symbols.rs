//! Symbols across a worktree: `#` in quick open asks the language servers already running for
//! it, and Hangar's own name index answers when none does. The same index answers F12 and
//! hover for a file whose server is not installed, as the GTK window always did.

use hangar_core::symbols::{self, Definition};
use hangar_proto::code::{CodeAnswer, Cursor, FoundSymbol, Place, Point, Span};
use std::path::Path;
use std::sync::Arc;

use super::{Code, SessionAt, Texts, Worktree, lock};

/// What the name index of a worktree holds, and the generation of the files it read.
pub(super) type Names = Option<(u64, Arc<Vec<Definition>>)>;

impl Code {
    pub(super) fn workspace_symbols(
        self: &Arc<Self>,
        root: &Path,
        query: &str,
        limit: usize,
        sessions: &[SessionAt],
    ) -> Result<CodeAnswer, String> {
        let tree = self.worktree(root, sessions)?;
        if query.trim().is_empty() {
            return Ok(CodeAnswer::Found { symbols: Vec::new(), index: false });
        }
        let mut found = Vec::new();
        for client in self.servers.of_worktree(&tree.root) {
            let Ok(symbols) = client.workspace_symbols(query) else { continue };
            let encoding = client.encoding();
            let mut texts = Texts::default();
            for s in symbols {
                let span = texts.span(&s.location.path, s.location.range, encoding);
                let place = Place { path: s.location.path, span };
                found.push(FoundSymbol {
                    name: s.name,
                    kind: s.kind,
                    container: s.container,
                    place,
                });
            }
        }
        if !found.is_empty() {
            return Ok(CodeAnswer::Found { symbols: best(found, query, limit), index: false });
        }
        let names = tree.names()?;
        let found = names.iter().map(found_in_index).collect();
        Ok(CodeAnswer::Found { symbols: best(found, query, limit), index: true })
    }

    /// F12 or hover on a file whose server is missing: the definitions of the name under the
    /// cursor, from the name index. `None` when the file is not one the index reads or the
    /// name is defined nowhere, so the caller says which server to install.
    pub(super) fn by_name(
        self: &Arc<Self>,
        cursor: &Cursor,
        sessions: &[SessionAt],
        hover: bool,
    ) -> Option<CodeAnswer> {
        let path = cursor.worktree.join(&cursor.path);
        if !indexed(&path) {
            return None;
        }
        let text = match &cursor.text {
            Some(text) => text.clone(),
            None => std::fs::read_to_string(&path).ok()?,
        };
        let line = text.lines().nth(cursor.at.line as usize)?;
        let word = word_at_byte(line, cursor.at.column as usize)?;
        let tree = self.worktree(&cursor.worktree, sessions).ok()?;
        let names = tree.names().ok()?;
        let defined: Vec<&Definition> = names.iter().filter(|d| d.name == word).collect();
        let first = defined.first()?;
        if hover {
            let mut text = first.signature.clone();
            if !first.doc.is_empty() {
                text.push_str("\n\n");
                text.push_str(&first.doc);
            }
            return Some(CodeAnswer::Hover { text: Some(text), span: None });
        }
        let places = defined.iter().map(|d| found_in_index(d).place).collect();
        Some(CodeAnswer::Places { places })
    }
}

impl Worktree {
    /// Every definition of the worktree's code files, read again once the files changed.
    fn names(&self) -> Result<Arc<Vec<Definition>>, String> {
        let (generation, paths) = {
            let mut files = self.files();
            let generation = files.generation;
            if let Some((built, names)) = lock(&self.names).as_ref()
                && *built == generation
            {
                return Ok(names.clone());
            }
            let paths: Vec<_> = self.index(&mut files)?.paths().filter(|p| indexed(p)).collect();
            (generation, paths)
        };
        // Read outside the files lock: thousands of reads would hold up every other request.
        let names = Arc::new(read_names(&paths));
        *lock(&self.names) = Some((generation, names.clone()));
        Ok(names)
    }
}

/// The definitions in these files, as `symbols::Index` reads them.
fn read_names(paths: &[std::path::PathBuf]) -> Vec<Definition> {
    const BIGGEST: u64 = 1024 * 1024;
    const MOST_FILES: usize = 6_000;
    let mut out = Vec::new();
    for path in paths.iter().take(MOST_FILES) {
        if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > BIGGEST {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        out.extend(symbols::definitions_in(path, &text));
    }
    out
}

/// The files Hangar's name index reads.
fn indexed(path: &Path) -> bool {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" | "py" | "go" | "rb"
    )
}

fn found_in_index(d: &Definition) -> FoundSymbol {
    let at = Point { line: d.line.saturating_sub(1), column: 0 };
    FoundSymbol {
        name: d.name.clone(),
        kind: 0,
        container: Some(d.kind.to_string()),
        place: Place { path: d.path.clone(), span: Span { start: at, end: at } },
    }
}

/// The identifier under a byte column, which is how requests count columns.
fn word_at_byte(line: &str, byte: usize) -> Option<String> {
    let byte = byte.min(line.len());
    let column = line.char_indices().take_while(|(i, _)| *i < byte).count();
    symbols::word_at(line, column).map(|(word, _, _)| word)
}

/// The symbols whose names hold the query's letters in order, best first, at most `limit`.
fn best(found: Vec<FoundSymbol>, query: &str, limit: usize) -> Vec<FoundSymbol> {
    let mut scored: Vec<(i32, usize, FoundSymbol)> = found
        .into_iter()
        .enumerate()
        .filter_map(|(i, s)| score(query, &s.name).map(|n| (n, i, s)))
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0).then(a.2.name.len().cmp(&b.2.name.len())).then(a.1.cmp(&b.1))
    });
    scored.into_iter().take(limit).map(|(_, _, s)| s).collect()
}

/// How well `needle` matches `name`: its letters in order, case aside, with letters in a row,
/// at the start and an exact match counting more.
fn score(needle: &str, name: &str) -> Option<i32> {
    let needle: Vec<char> = needle.trim().chars().flat_map(char::to_lowercase).collect();
    let hay: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
    let mut at = 0;
    let mut last: Option<usize> = None;
    let mut score = 0;
    for c in &needle {
        let found = (at..hay.len()).find(|&i| hay[i] == *c)?;
        score += 1;
        if last.is_some_and(|l| l + 1 == found) {
            score += 5;
        }
        if found == 0 {
            score += 8;
        }
        last = Some(found);
        at = found + 1;
    }
    if hay == needle {
        score += 50;
    }
    Some(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sym(name: &str) -> FoundSymbol {
        FoundSymbol {
            name: name.into(),
            kind: 0,
            container: None,
            place: Place { path: "/w/a.rs".into(), span: Span::default() },
        }
    }

    #[test]
    fn the_exact_name_comes_first_then_prefixes_and_letters_in_order() {
        let names: Vec<String> =
            best(vec![sym("reCart"), sym("Cartography"), sym("cart"), sym("xyz")], "cart", 10)
                .into_iter()
                .map(|s| s.name)
                .collect();
        assert_eq!(names, ["cart", "Cartography", "reCart"]);
        assert_eq!(best(vec![sym("a"), sym("ab"), sym("abc")], "a", 2).len(), 2);
    }

    #[test]
    fn a_byte_column_past_an_accent_finds_the_word() {
        let line = "let é = total;";
        assert_eq!(word_at_byte(line, line.find("total").unwrap()).as_deref(), Some("total"));
        assert_eq!(word_at_byte(line, 999).as_deref(), None, "past the end is the last char");
    }
}
