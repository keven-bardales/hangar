//! What a code span names when it is not a path: a function, a type, a method. The
//! conversation's popover finds it in the files the turn's tools touched, through the daemon's
//! language requests (`Symbols` for each file's outline, then `Hover` on the name), so it shows
//! the signature and the lines where the name is defined.

use hangar_proto::code::{CodeAnswer, CodeRequest, Cursor, Point, Symbol};
use std::path::{Path, PathBuf};

/// What a code span that names a symbol links to; the pane answers it, nothing else sees it.
pub const SYMBOL_LINK: &str = "hangar-symbol:";

/// The most files asked about for one name, so a popover never waits on a long list.
pub const FILES_ASKED: usize = 6;

/// Lines shown around a definition.
const AROUND: usize = 3;

/// Whether a code span reads as a name in code rather than a word or a command: `follow_poll`,
/// `Thread::apply`, `now_ms()`, `ChatSession`. A lowercase word alone (`keep`) is left alone,
/// since nearly every one is prose.
pub fn symbol_like(said: &str) -> Option<&str> {
    let name = said.trim().trim_end_matches("()");
    if name.is_empty() || name.len() > 80 {
        return None;
    }
    let first = name.chars().next()?;
    if !(first.is_alphabetic() || first == '_') {
        return None;
    }
    if !name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | ':' | '.')) {
        return None;
    }
    let shaped = name.contains('_')
        || name.contains("::")
        || name.contains('.')
        || said.trim().ends_with("()")
        || name.chars().skip(1).any(char::is_uppercase)
        || (first.is_uppercase() && name.chars().any(char::is_lowercase));
    // `a.b` with a suffix is a file name the path check left out, not a symbol.
    let file = name.rsplit_once('.').is_some_and(|(_, ext)| ext.len() <= 4 && !ext.is_empty());
    (shaped && !file).then_some(name)
}

/// The last part of a qualified name: `Thread::apply` and `thread.apply` are `apply`.
pub fn leaf(name: &str) -> &str {
    name.rsplit([':', '.']).find(|part| !part.is_empty()).unwrap_or(name)
}

/// Where a name was found and what is known about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    /// The file, absolute.
    pub path: PathBuf,
    /// Counted from 1.
    pub line: u32,
    pub column: u32,
    /// What the language server says about it, its signature first.
    pub signature: Option<String>,
    /// The first line numbered `first`.
    pub first: u32,
    pub lines: Vec<String>,
}

/// Finds `name` in `files` (relative to `worktree` or absolute), asking `ask` for each file's
/// outline and then for the hover text on the name. `None` when no file holds it, or no
/// language server answers.
pub fn find(
    ask: &dyn Fn(CodeRequest) -> Option<CodeAnswer>,
    worktree: &Path,
    files: &[PathBuf],
    name: &str,
) -> Option<Found> {
    let wanted = leaf(name);
    for file in files.iter().take(FILES_ASKED) {
        let cursor = |at: Point| Cursor {
            worktree: worktree.to_path_buf(),
            path: file.clone(),
            at,
            text: None,
        };
        let Some(CodeAnswer::Symbols { symbols }) =
            ask(CodeRequest::Symbols { cursor: cursor(Point { line: 0, column: 0 }) })
        else {
            continue;
        };
        let Some(symbol) = named(&symbols, wanted) else { continue };
        let at = symbol.name_span.start;
        let signature = match ask(CodeRequest::Hover { cursor: cursor(at) }) {
            Some(CodeAnswer::Hover { text: Some(text), .. }) => Some(text.trim().to_string()),
            _ => symbol.detail.clone(),
        };
        let path = if file.is_absolute() { file.clone() } else { worktree.join(file) };
        let said = std::fs::read_to_string(&path).unwrap_or_default();
        let from = (at.line as usize).saturating_sub(AROUND);
        let lines: Vec<String> =
            said.lines().skip(from).take(AROUND * 2 + 1).map(str::to_string).collect();
        return Some(Found {
            name: name.to_string(),
            path,
            line: at.line + 1,
            column: at.column + 1,
            signature,
            first: from as u32 + 1,
            lines,
        });
    }
    None
}

/// The symbol named `name` in an outline, looking inside classes and modules too.
fn named<'a>(symbols: &'a [Symbol], name: &str) -> Option<&'a Symbol> {
    for symbol in symbols {
        if symbol.name == name {
            return Some(symbol);
        }
        if let Some(found) = named(&symbol.children, name) {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use hangar_proto::code::Span;

    #[test]
    fn names_in_code_link_and_words_and_files_do_not() {
        for said in ["follow_poll", "Thread::apply", "now_ms()", "ChatSession", "chat.thread"] {
            assert!(symbol_like(said).is_some(), "{said} is a name in code");
        }
        for said in ["keep", "cargo test", "README.md", "src/a.rs", "1.2", "", "--force"] {
            assert!(symbol_like(said).is_none(), "{said} is not");
        }
        assert_eq!(symbol_like("now_ms()"), Some("now_ms"));
        assert_eq!(leaf("Thread::apply"), "apply");
        assert_eq!(leaf("chat.thread"), "thread");
    }

    #[test]
    fn a_name_is_found_in_the_outline_of_a_touched_file_with_its_signature() {
        let dir = std::env::temp_dir().join(format!("hangar-next-symbol-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/b.rs"), "struct Cart;\n\nimpl Cart {\n    fn total() {}\n}\n")
            .unwrap();
        let span =
            |line| Span { start: Point { line, column: 7 }, end: Point { line, column: 12 } };
        let total = Symbol {
            name: "total".into(),
            detail: None,
            kind: 6,
            span: span(3),
            name_span: span(3),
            children: Vec::new(),
        };
        let cart = Symbol {
            name: "Cart".into(),
            children: vec![total],
            ..Symbol {
                name: String::new(),
                detail: None,
                kind: 5,
                span: span(2),
                name_span: span(2),
                children: Vec::new(),
            }
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let ask = |request: CodeRequest| -> Option<CodeAnswer> {
            match &request {
                CodeRequest::Symbols { cursor } => {
                    asked.borrow_mut().push(cursor.path.clone());
                    if cursor.path.ends_with("b.rs") {
                        return Some(CodeAnswer::Symbols { symbols: vec![cart.clone()] });
                    }
                    Some(CodeAnswer::Symbols { symbols: Vec::new() })
                }
                CodeRequest::Hover { cursor } => {
                    assert_eq!(cursor.at, Point { line: 3, column: 7 }, "asked on the name");
                    Some(CodeAnswer::Hover { text: Some("fn total()".into()), span: None })
                }
                _ => None,
            }
        };
        let files = [PathBuf::from("src/a.rs"), PathBuf::from("src/b.rs")];
        let found = find(&ask, &dir, &files, "Cart::total").expect("found in b.rs");
        assert_eq!(found.path, dir.join("src/b.rs"));
        assert_eq!((found.line, found.signature.as_deref()), (4, Some("fn total()")));
        assert!(found.lines.iter().any(|l| l.contains("fn total()")));
        assert_eq!(asked.borrow().len(), 2, "a.rs first, then b.rs");
        assert!(find(&ask, &dir, &files, "missing_name").is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
