use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A file bigger than this is not indexed. A generated bundle holds thousands of names nobody
/// navigates to and would swamp the index for every real one.
const BIGGEST: u64 = 1024 * 1024;

/// How many files are read when the index is built, so a monorepo cannot stall the worker.
const MOST_FILES: usize = 6_000;

/// Where something is defined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub name: String,
    /// What it is, in the language's own word: `fn`, `struct`, `class`, `def`.
    pub kind: &'static str,
    pub path: PathBuf,
    /// Counting from 1, the way an editor numbers lines.
    pub line: u32,
    /// The definition line, trimmed: enough to read the parameters without opening the file.
    pub signature: String,
    /// The comment written against it, with the comment markers taken off.
    pub doc: String,
}

/// Every definition the worktree holds, by name.
///
/// This is not a compiler and does not resolve scopes: it finds where a name is defined and
/// what was written above it. That is what following code needs most of the time, and it works
/// in every language at once without a server per language.
#[derive(Debug, Default)]
pub struct Index {
    by_name: HashMap<String, Vec<Definition>>,
}

impl Index {
    /// Reads the given files. Blocking: this belongs on a worker thread.
    pub fn build(files: &[PathBuf]) -> Index {
        let mut by_name: HashMap<String, Vec<Definition>> = HashMap::new();
        for path in files.iter().take(MOST_FILES) {
            if language(path).is_none() {
                continue;
            }
            if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > BIGGEST {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(path) else { continue };
            for definition in definitions_in(path, &text) {
                by_name.entry(definition.name.clone()).or_default().push(definition);
            }
        }
        Index { by_name }
    }

    pub fn lookup(&self, name: &str) -> &[Definition] {
        self.by_name.get(name).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// Which family of syntax a file is written in, or none when it is not code.
fn language(path: &Path) -> Option<Family> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "rs" => Family::Rust,
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" => Family::Script,
        "py" => Family::Python,
        "go" => Family::Go,
        "rb" => Family::Ruby,
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Family {
    Rust,
    Script,
    Python,
    Go,
    Ruby,
}

/// Every definition in one file's text.
pub fn definitions_in(path: &Path, text: &str) -> Vec<Definition> {
    let Some(family) = language(path) else { return Vec::new() };
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for (at, raw) in lines.iter().enumerate() {
        let Some((kind, name)) = declaration(family, raw) else { continue };
        found.push(Definition {
            name: name.to_string(),
            kind,
            path: path.to_path_buf(),
            line: at as u32 + 1,
            signature: signature(raw),
            doc: doc_for(family, &lines, at),
        });
    }
    found
}

/// The declaration line without the body it opens, so a card shows the parameters alone.
fn signature(raw: &str) -> String {
    let line = raw.trim();
    let body = line.strip_suffix("{}").unwrap_or_else(|| line.strip_suffix('{').unwrap_or(line));
    body.trim().to_string()
}

/// Reads one line as a declaration, or decides it is not one.
fn declaration(family: Family, raw: &str) -> Option<(&'static str, &str)> {
    let line = raw.trim();
    if line.is_empty() || line.starts_with("//") || line.starts_with('*') {
        return None;
    }
    // `#` opens a comment in both languages that use it; Ruby's `def` never starts with one.
    if line.starts_with('#') && matches!(family, Family::Python | Family::Ruby) {
        return None;
    }
    match family {
        Family::Rust => {
            let body = strip_all(
                line,
                &[
                    "pub(crate) ",
                    "pub(super) ",
                    "pub ",
                    "default ",
                    "async ",
                    "unsafe ",
                    "const ",
                    "extern \"C\" ",
                    "extern ",
                ],
            );
            for (word, kind) in [
                ("fn ", "fn"),
                ("struct ", "struct"),
                ("enum ", "enum"),
                ("trait ", "trait"),
                ("union ", "union"),
                ("type ", "type"),
                ("mod ", "mod"),
                ("static ", "static"),
                ("macro_rules! ", "macro"),
            ] {
                if let Some(rest) = body.strip_prefix(word) {
                    return identifier(rest).map(|name| (kind, name));
                }
            }
            // `const NAME: T` survives the strip above, which eats `const ` as a modifier.
            if let Some(rest) = line.trim_start_matches("pub ").strip_prefix("const ")
                && !rest.starts_with("fn ")
                && let Some(name) = identifier(rest)
                && name.chars().all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
            {
                return Some(("const", name));
            }
            None
        }
        Family::Script => {
            let body =
                strip_all(line, &["export default ", "export ", "declare ", "async ", "abstract "]);
            for (word, kind) in [
                ("function ", "function"),
                ("class ", "class"),
                ("interface ", "interface"),
                ("enum ", "enum"),
                ("type ", "type"),
                ("const ", "const"),
                ("let ", "let"),
                ("var ", "var"),
            ] {
                if let Some(rest) = body.strip_prefix(word) {
                    let rest = rest.strip_prefix("function ").unwrap_or(rest);
                    return identifier(rest).map(|name| (kind, name));
                }
            }
            method(body)
        }
        Family::Python => {
            let body = strip_all(line, &["async "]);
            if let Some(rest) = body.strip_prefix("def ") {
                return identifier(rest).map(|name| ("def", name));
            }
            if let Some(rest) = body.strip_prefix("class ") {
                return identifier(rest).map(|name| ("class", name));
            }
            None
        }
        Family::Go => {
            if let Some(rest) = line.strip_prefix("func ") {
                // A method carries its receiver first: `func (s *Server) Start() {`.
                let rest = match rest.strip_prefix('(') {
                    Some(after) => after.split_once(')').map(|(_, tail)| tail.trim_start())?,
                    None => rest,
                };
                return identifier(rest).map(|name| ("func", name));
            }
            if let Some(rest) = line.strip_prefix("type ") {
                return identifier(rest).map(|name| ("type", name));
            }
            None
        }
        Family::Ruby => {
            if let Some(rest) = line.strip_prefix("def ") {
                let rest = rest.strip_prefix("self.").unwrap_or(rest);
                return identifier(rest).map(|name| ("def", name));
            }
            if let Some(rest) = line.strip_prefix("class ") {
                return identifier(rest).map(|name| ("class", name));
            }
            if let Some(rest) = line.strip_prefix("module ") {
                return identifier(rest).map(|name| ("module", name));
            }
            None
        }
    }
}

/// Words that open a block and are not definitions, so `if (x) {` is not indexed as `if`.
const NOT_A_NAME: &[&str] = &[
    "if", "for", "while", "switch", "catch", "return", "do", "else", "try", "finally", "with",
    "new", "typeof", "await", "yield", "throw", "case", "in", "of",
];

/// A class method or an object member written as `name(args) {`.
fn method(line: &str) -> Option<(&'static str, &str)> {
    let name = identifier(line)?;
    if NOT_A_NAME.contains(&name) {
        return None;
    }
    let rest = line[name.len()..].trim_start();
    if !rest.starts_with('(') {
        return None;
    }
    // Only a line that opens a body: a call has no `{` at the end of it.
    if !line.trim_end().ends_with('{') {
        return None;
    }
    Some(("method", name))
}

/// The leading identifier of a string, or none when it does not start with one.
fn identifier(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let mut end = 0;
    for (at, c) in text.char_indices() {
        let first = at == 0;
        let ok = c.is_alphanumeric() || c == '_' || (c == '$' && true) || (!first && c == '?');
        if first && c.is_ascii_digit() {
            return None;
        }
        if !ok {
            break;
        }
        end = at + c.len_utf8();
    }
    if end == 0 { None } else { Some(&text[..end]) }
}

fn strip_all<'a>(mut line: &'a str, prefixes: &[&str]) -> &'a str {
    let mut again = true;
    while again {
        again = false;
        for prefix in prefixes {
            if let Some(rest) = line.strip_prefix(prefix) {
                line = rest.trim_start();
                again = true;
            }
        }
    }
    line
}

/// The comment written against a definition, markers removed.
///
/// A JSDoc or a `///` block above it, or a Python docstring on the line below, which is where
/// each language puts the sentence that says what the thing does.
fn doc_for(family: Family, lines: &[&str], at: usize) -> String {
    let hash = matches!(family, Family::Python | Family::Ruby);
    let mut collected: Vec<String> = Vec::new();
    let mut cursor = at;
    let mut in_block = false;
    while cursor > 0 {
        cursor -= 1;
        let line = lines[cursor].trim();
        if line.is_empty() && collected.is_empty() {
            break;
        }
        if in_block {
            if let Some(rest) = line.strip_prefix("/**") {
                collected.push(rest.trim().to_string());
                in_block = false;
                continue;
            }
            if let Some(rest) = line.strip_prefix("/*") {
                collected.push(rest.trim().to_string());
                in_block = false;
                continue;
            }
            collected.push(line.trim_start_matches('*').trim().to_string());
            continue;
        }
        if line.ends_with("*/") {
            let body = line.trim_end_matches("*/").trim();
            if let Some(rest) = body.strip_prefix("/**").or_else(|| body.strip_prefix("/*")) {
                collected.push(rest.trim().to_string());
                break;
            }
            collected.push(body.trim_start_matches('*').trim().to_string());
            in_block = true;
            continue;
        }
        let line_comment = line
            .strip_prefix("///")
            .or_else(|| line.strip_prefix("//!"))
            .or_else(|| line.strip_prefix("//"))
            .filter(|_| !hash)
            .or_else(|| line.strip_prefix('#').filter(|_| hash));
        match line_comment {
            Some(rest) => collected.push(rest.trim().to_string()),
            None => break,
        }
    }
    collected.reverse();

    // Python and Ruby write the sentence under the definition, not over it.
    if collected.is_empty()
        && hash
        && let Some(found) = docstring(lines, at)
    {
        return found;
    }
    collected.join("\n").trim().to_string()
}

/// A Python docstring on the lines after a definition.
fn docstring(lines: &[&str], at: usize) -> Option<String> {
    let first = lines.get(at + 1)?.trim();
    let quote = ["\"\"\"", "'''"].into_iter().find(|q| first.starts_with(q))?;
    let opened = &first[quote.len()..];
    if let Some(end) = opened.find(quote) {
        return Some(opened[..end].trim().to_string());
    }
    let mut body = vec![opened.trim().to_string()];
    for line in lines.iter().skip(at + 2) {
        let trimmed = line.trim();
        if let Some(end) = trimmed.find(quote) {
            body.push(trimmed[..end].trim().to_string());
            break;
        }
        body.push(trimmed.to_string());
    }
    Some(body.join("\n").trim().to_string())
}

/// The identifier under a column of a line, and where it starts and ends.
///
/// Columns count characters from 0, the way a text buffer does.
pub fn word_at(line: &str, column: usize) -> Option<(String, usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let at = column.min(chars.len().saturating_sub(1));
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    if !part(chars[at]) {
        return None;
    }
    let mut from = at;
    while from > 0 && part(chars[from - 1]) {
        from -= 1;
    }
    let mut to = at;
    while to + 1 < chars.len() && part(chars[to + 1]) {
        to += 1;
    }
    let word: String = chars[from..=to].iter().collect();
    if word.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((word, from, to + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rust(text: &str) -> Vec<Definition> {
        definitions_in(Path::new("/w/src/app.rs"), text)
    }

    #[test]
    fn finds_the_rust_declarations() {
        let found = rust(
            "pub struct Pane {}\n\
             pub async fn spawn() {}\n\
             enum State {}\n\
             pub trait Draw {}\n\
             pub const LIMIT: u32 = 3;\n\
             macro_rules! shout {}\n",
        );
        let names: Vec<&str> = found.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Pane", "spawn", "State", "Draw", "LIMIT", "shout"]);
        assert_eq!(found[1].kind, "fn");
        assert_eq!(found[1].line, 2);
    }

    #[test]
    fn a_rust_doc_comment_comes_with_it() {
        let found = rust("/// Spawns a pane.\n/// Twice over.\npub fn spawn() {}\n");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].doc, "Spawns a pane.\nTwice over.");
        assert_eq!(found[0].signature, "pub fn spawn()");
    }

    #[test]
    fn a_call_is_not_a_definition() {
        assert!(rust("    spawn(x);\n").is_empty());
        assert!(rust("// fn spawn() {}\n").is_empty());
    }

    #[test]
    fn finds_typescript_and_its_jsdoc() {
        let found = definitions_in(
            Path::new("/w/a.ts"),
            "/**\n * Adds two numbers.\n * @param a the first\n */\nexport function add(a, b) {}\n\
             export class Thing {}\n\
             export const PAGE = 20;\n\
             interface Shape {}\n",
        );
        let names: Vec<&str> = found.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["add", "Thing", "PAGE", "Shape"]);
        assert_eq!(found[0].doc, "Adds two numbers.\n@param a the first");
        assert_eq!(found[0].kind, "function");
    }

    #[test]
    fn a_class_method_is_found_but_a_keyword_is_not() {
        let found = definitions_in(
            Path::new("/w/a.ts"),
            "class Thing {\n  start(now) {\n  }\n  if (x) {\n  }\n}\n",
        );
        let names: Vec<&str> = found.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Thing", "start"]);
    }

    #[test]
    fn finds_python_and_its_docstring() {
        let found = definitions_in(
            Path::new("/w/a.py"),
            "class Hangar:\n    def spawn(self):\n        \"\"\"Starts an agent.\"\"\"\n        pass\n",
        );
        let names: Vec<&str> = found.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Hangar", "spawn"]);
        assert_eq!(found[1].doc, "Starts an agent.");
    }

    #[test]
    fn finds_a_go_method_past_its_receiver() {
        let found = definitions_in(
            Path::new("/w/a.go"),
            "func (s *Server) Start() {}\nfunc Plain() {}\ntype Server struct{}\n",
        );
        let names: Vec<&str> = found.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Start", "Plain", "Server"]);
    }

    #[test]
    fn a_file_that_is_not_code_has_no_definitions() {
        assert!(definitions_in(Path::new("/w/README.md"), "# fn spawn\n").is_empty());
    }

    #[test]
    fn reads_the_word_under_a_column() {
        let line = "let total = count_lines(patch);";
        assert_eq!(word_at(line, 13).unwrap().0, "count_lines");
        assert_eq!(word_at(line, 4).unwrap().0, "total");
        assert_eq!(word_at(line, 9), None, "a space is not a word");
        assert_eq!(word_at("", 0), None);
    }

    #[test]
    fn a_word_keeps_its_whole_span() {
        let (word, from, to) = word_at("ab cd ef", 4).unwrap();
        assert_eq!((word.as_str(), from, to), ("cd", 3, 5));
    }

    #[test]
    fn the_index_groups_by_name() {
        let index = Index {
            by_name: HashMap::from([(
                "spawn".to_string(),
                vec![Definition {
                    name: "spawn".into(),
                    kind: "fn",
                    path: "/w/a.rs".into(),
                    line: 3,
                    signature: "fn spawn()".into(),
                    doc: String::new(),
                }],
            )]),
        };
        assert_eq!(index.lookup("spawn").len(), 1);
        assert!(index.lookup("missing").is_empty());
    }
}
