//! The few protocol shapes Hangar reads, turned from JSON into plain Rust values.
//!
//! The protocol allows several shapes for most answers (a location, a list of them, or a list of
//! links); every parser here accepts all of them so a caller never has to care which server
//! answered.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// A place in a document, zero-based, with `character` counted in the negotiated encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

impl Position {
    pub fn new(line: u32, character: u32) -> Position {
        Position { line, character }
    }

    pub fn to_json(self) -> Value {
        json!({"line": self.line, "character": self.character})
    }

    fn from_json(value: &Value) -> Option<Position> {
        Some(Position {
            line: u32::try_from(value.get("line")?.as_u64()?).ok()?,
            character: u32::try_from(value.get("character")?.as_u64()?).ok()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

impl Range {
    fn from_json(value: &Value) -> Option<Range> {
        Some(Range {
            start: Position::from_json(value.get("start")?)?,
            end: Position::from_json(value.get("end")?)?,
        })
    }
}

/// How the server counts `character`: UTF-16 code units unless it agreed to UTF-8 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Encoding {
    Utf8,
    #[default]
    Utf16,
}

impl Encoding {
    /// The encoding the server chose in its `initialize` result.
    pub fn from_capabilities(capabilities: &Value) -> Encoding {
        match capabilities.get("positionEncoding").and_then(Value::as_str) {
            Some("utf-8") => Encoding::Utf8,
            _ => Encoding::Utf16,
        }
    }

    /// The server's column for a byte offset inside one line.
    pub fn column_of(self, line: &str, byte: usize) -> u32 {
        let byte = floor_char_boundary(line, byte);
        let count = match self {
            Encoding::Utf8 => byte,
            Encoding::Utf16 => line[..byte].encode_utf16().count(),
        };
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// The byte offset inside one line for a server's column, clamped to the line's end.
    pub fn byte_of(self, line: &str, column: u32) -> usize {
        let column = column as usize;
        match self {
            Encoding::Utf8 => floor_char_boundary(line, column),
            Encoding::Utf16 => {
                let mut units = 0;
                for (at, ch) in line.char_indices() {
                    if units >= column {
                        return at;
                    }
                    units += ch.len_utf16();
                }
                line.len()
            }
        }
    }
}

fn floor_char_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// A range in a file on disk, which is what "go to" and "find references" hand back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub path: PathBuf,
    pub range: Range,
}

/// Reads `Location`, `Location[]` or `LocationLink[]`; `null` is no result.
pub fn locations(value: &Value) -> Vec<Location> {
    let items: Vec<&Value> = match value {
        Value::Array(items) => items.iter().collect(),
        Value::Object(_) => vec![value],
        _ => Vec::new(),
    };
    items
        .into_iter()
        .filter_map(|item| {
            // A link points at the whole definition and its name; the name is where to land.
            let (uri, range) = match item.get("targetUri") {
                Some(uri) => (uri, item.get("targetSelectionRange").or(item.get("targetRange"))?),
                None => (item.get("uri")?, item.get("range")?),
            };
            Some(Location { path: uri_to_path(uri.as_str()?)?, range: Range::from_json(range)? })
        })
        .collect()
}

/// What a hover shows: the server's text with its markdown kept, for the client to render.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hover {
    pub text: String,
    pub range: Option<Range>,
}

/// Reads a hover answer in any of its shapes: `MarkupContent`, `MarkedString` or a list.
pub fn hover(value: &Value) -> Option<Hover> {
    let contents = value.get("contents")?;
    let text = marked_text(contents);
    if text.trim().is_empty() {
        return None;
    }
    Some(Hover { text, range: value.get("range").and_then(Range::from_json) })
}

fn marked_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            items.iter().map(marked_text).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
        }
        Value::Object(map) => {
            let text = map.get("value").and_then(Value::as_str).unwrap_or_default();
            match map.get("language").and_then(Value::as_str) {
                Some(language) => format!("```{language}\n{text}\n```"),
                None => text.to_string(),
            }
        }
        _ => String::new(),
    }
}

/// One entry of a file's outline, with what is nested inside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub detail: Option<String>,
    /// The protocol's `SymbolKind` number: 5 class, 6 method, 12 function, 13 variable, ...
    pub kind: u32,
    /// The whole symbol, for folding and for the breadcrumb under the cursor.
    pub range: Range,
    /// The name only, where the cursor lands.
    pub selection: Range,
    pub children: Vec<Symbol>,
}

/// Reads `DocumentSymbol[]` (nested) or the older flat `SymbolInformation[]`.
pub fn symbols(value: &Value) -> Vec<Symbol> {
    let Some(items) = value.as_array() else { return Vec::new() };
    items.iter().filter_map(symbol).collect()
}

fn symbol(value: &Value) -> Option<Symbol> {
    let name = value.get("name")?.as_str()?.to_string();
    let kind = u32::try_from(value.get("kind")?.as_u64()?).ok()?;
    let (range, selection) = match value.get("location") {
        Some(location) => {
            let range = Range::from_json(location.get("range")?)?;
            (range, range)
        }
        None => {
            let range = Range::from_json(value.get("range")?)?;
            (range, value.get("selectionRange").and_then(Range::from_json).unwrap_or(range))
        }
    };
    Some(Symbol {
        name,
        detail: value.get("detail").and_then(Value::as_str).map(str::to_string),
        kind,
        range,
        selection,
        children: value.get("children").map(symbols).unwrap_or_default(),
    })
}

/// The symbols enclosing a position, outermost first: what a breadcrumb bar shows.
pub fn symbol_path(symbols: &[Symbol], at: Position) -> Vec<&Symbol> {
    let mut path = Vec::new();
    let mut level = symbols;
    while let Some(found) = level.iter().find(|s| s.range.start <= at && at <= s.range.end) {
        path.push(found);
        level = &found.children;
    }
    path
}

/// A symbol found anywhere in the workspace, for "go to symbol" across files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSymbol {
    pub name: String,
    pub kind: u32,
    pub container: Option<String>,
    pub location: Location,
}

pub fn workspace_symbols(value: &Value) -> Vec<WorkspaceSymbol> {
    let Some(items) = value.as_array() else { return Vec::new() };
    items
        .iter()
        .filter_map(|item| {
            let location = locations(item.get("location")?).into_iter().next()?;
            Some(WorkspaceSymbol {
                name: item.get("name")?.as_str()?.to_string(),
                kind: u32::try_from(item.get("kind")?.as_u64()?).ok()?,
                container: item.get("containerName").and_then(Value::as_str).map(str::to_string),
                location,
            })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range,
    pub new_text: String,
}

/// The edits of one file from a rename.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEdit {
    pub path: PathBuf,
    pub edits: Vec<TextEdit>,
}

/// Reads a `WorkspaceEdit`, from either `changes` or `documentChanges`, one entry per file in
/// path order. File creates, renames and deletes inside `documentChanges` are skipped: a symbol
/// rename never needs them.
pub fn workspace_edit(value: &Value) -> Vec<FileEdit> {
    let mut found: Vec<FileEdit> = Vec::new();
    let mut add = |uri: &str, edits: &Value| {
        let Some(path) = uri_to_path(uri) else { return };
        let edits: Vec<TextEdit> = edits
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|e| {
                        Some(TextEdit {
                            range: Range::from_json(e.get("range")?)?,
                            new_text: e.get("newText")?.as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        match found.iter_mut().find(|f| f.path == path) {
            Some(file) => file.edits.extend(edits),
            None => found.push(FileEdit { path, edits }),
        }
    };
    if let Some(changes) = value.get("documentChanges").and_then(Value::as_array) {
        for change in changes {
            if let (Some(uri), Some(edits)) = (
                change.get("textDocument").and_then(|d| d.get("uri")).and_then(Value::as_str),
                change.get("edits"),
            ) {
                add(uri, edits);
            }
        }
    } else if let Some(changes) = value.get("changes").and_then(Value::as_object) {
        for (uri, edits) in changes {
            add(uri, edits);
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// Applies a file's edits to its text. The protocol says edits never overlap and all refer to
/// the original text, so they are applied from the last one back.
pub fn apply_edits(text: &str, edits: &[TextEdit], encoding: Encoding) -> String {
    let starts = line_starts(text);
    let offset = |at: Position| -> usize {
        let Some(&start) = starts.get(at.line as usize) else { return text.len() };
        let end = starts.get(at.line as usize + 1).copied().unwrap_or(text.len());
        let line = text[start..end].trim_end_matches(['\n', '\r']);
        start + encoding.byte_of(line, at.character)
    };
    let mut ordered: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|e| (offset(e.range.start), offset(e.range.end), e.new_text.as_str()))
        .collect();
    ordered.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = text.to_string();
    for (start, end, new_text) in ordered {
        if start <= end && end <= out.len() {
            out.replace_range(start..end, new_text);
        }
    }
    out
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect()
}

/// Bytes a path keeps as they are in a `file:` URI; everything else is percent-encoded.
fn keeps(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':')
}

/// `C:\Users\a b\x.ts` becomes `file:///C:/Users/a%20b/x.ts`; `/home/a/x.ts` becomes
/// `file:///home/a/x.ts`.
pub fn path_to_uri(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let text = text.strip_prefix("//?/").unwrap_or(&text);
    let mut uri = String::from("file://");
    if !text.starts_with('/') {
        uri.push('/');
    }
    for byte in text.bytes() {
        if keeps(byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// The path of a `file:` URI, or `None` for any other scheme.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    let text = String::from_utf8(decoded).ok()?;
    // `/c:/Users` is a Windows drive path; servers often lowercase the drive letter.
    let is_drive = text.len() >= 3 && text.as_bytes()[2] == b':' && text.starts_with('/');
    if cfg!(windows) && is_drive {
        let mut path = text[1..].replace('/', "\\");
        path[..1].make_ascii_uppercase();
        return Some(PathBuf::from(path));
    }
    Some(PathBuf::from(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(line: u32, character: u32) -> Value {
        json!({"line": line, "character": character})
    }

    fn range(a: (u32, u32), b: (u32, u32)) -> Value {
        json!({"start": pos(a.0, a.1), "end": pos(b.0, b.1)})
    }

    #[test]
    fn uris_round_trip_with_spaces_and_accents() {
        let path = if cfg!(windows) {
            PathBuf::from(r"C:\Users\Alex Morgan\código\a.ts")
        } else {
            PathBuf::from("/home/alex/código/a b.ts")
        };
        let uri = path_to_uri(&path);
        assert!(uri.starts_with("file:///"), "{uri}");
        assert!(!uri.contains(' '), "{uri}");
        assert_eq!(uri_to_path(&uri), Some(path));
    }

    #[cfg(windows)]
    #[test]
    fn a_lowercase_drive_from_a_server_is_the_same_path() {
        assert_eq!(uri_to_path("file:///c%3A/src/a.ts"), Some(PathBuf::from(r"C:\src\a.ts")));
        assert_eq!(path_to_uri(Path::new(r"C:\src\a.ts")), "file:///C:/src/a.ts");
    }

    #[test]
    fn other_schemes_are_not_paths() {
        assert_eq!(uri_to_path("untitled:Untitled-1"), None);
        assert_eq!(uri_to_path("file:///broken%2"), None);
    }

    #[test]
    fn every_location_shape_reads_the_same() {
        let uri = path_to_uri(&std::env::temp_dir().join("b.ts"));
        let one = json!({"uri": uri, "range": range((3, 4), (3, 9))});
        let link = json!({
            "targetUri": uri,
            "targetRange": range((2, 0), (6, 1)),
            "targetSelectionRange": range((3, 4), (3, 9)),
        });
        let expected = vec![Location {
            path: std::env::temp_dir().join("b.ts"),
            range: Range { start: Position::new(3, 4), end: Position::new(3, 9) },
        }];
        assert_eq!(locations(&one), expected);
        assert_eq!(locations(&json!([one])), expected);
        assert_eq!(locations(&json!([link])), expected, "a link lands on the name");
        assert!(locations(&Value::Null).is_empty());
    }

    #[test]
    fn hover_reads_markup_marked_strings_and_lists() {
        let markup = json!({"contents": {"kind": "markdown", "value": "**fn** spawn()"}});
        assert_eq!(hover(&markup).unwrap().text, "**fn** spawn()");
        let marked = json!({"contents": [{"language": "ts", "value": "const a: number"}, "doc"]});
        assert_eq!(hover(&marked).unwrap().text, "```ts\nconst a: number\n```\n\ndoc");
        assert_eq!(hover(&json!({"contents": ""})), None, "an empty hover is no hover");
    }

    #[test]
    fn nested_and_flat_symbols_both_read() {
        let nested = json!([{
            "name": "App", "kind": 5, "range": range((0, 0), (10, 1)),
            "selectionRange": range((0, 13), (0, 16)),
            "children": [{"name": "run", "kind": 6, "range": range((2, 2), (4, 3)),
                          "selectionRange": range((2, 2), (2, 5)), "detail": "(): void"}],
        }]);
        let found = symbols(&nested);
        assert_eq!(found[0].children[0].detail.as_deref(), Some("(): void"));
        let path: Vec<&str> =
            symbol_path(&found, Position::new(3, 0)).iter().map(|s| s.name.as_str()).collect();
        assert_eq!(path, ["App", "run"]);
        assert!(symbol_path(&found, Position::new(20, 0)).is_empty());

        let uri = path_to_uri(&std::env::temp_dir().join("a.ts"));
        let flat = json!([{"name": "x", "kind": 13, "location": {"uri": uri, "range": range((1, 0), (1, 5))}}]);
        assert_eq!(symbols(&flat)[0].selection, symbols(&flat)[0].range);
    }

    #[test]
    fn utf16_columns_count_an_emoji_as_two() {
        let line = "a😀b";
        assert_eq!(Encoding::Utf16.column_of(line, 5), 3);
        assert_eq!(Encoding::Utf16.byte_of(line, 3), 5);
        assert_eq!(Encoding::Utf8.column_of(line, 5), 5);
        assert_eq!(Encoding::Utf16.byte_of(line, 99), line.len(), "past the end clamps");
        assert_eq!(Encoding::Utf8.byte_of(line, 2), 1, "inside a character backs up");
    }

    #[test]
    fn a_rename_reads_from_either_field_and_applies_back_to_front() {
        let dir = std::env::temp_dir();
        let a = path_to_uri(&dir.join("a.ts"));
        let edits = json!([
            {"range": range((0, 6), (0, 9)), "newText": "total"},
            {"range": range((1, 8), (1, 11)), "newText": "total"},
        ]);
        let from_changes = workspace_edit(&json!({"changes": {a.clone(): edits.clone()}}));
        let from_documents = workspace_edit(&json!({"documentChanges": [
            {"textDocument": {"uri": a, "version": 1}, "edits": edits},
            {"kind": "create", "uri": "file:///ignored.ts"},
        ]}));
        assert_eq!(from_changes, from_documents);
        let text = "const sum = 1;\nexport {sum};\n";
        let renamed = apply_edits(text, &from_changes[0].edits, Encoding::Utf16);
        assert_eq!(renamed, "const total = 1;\nexport {total};\n");
    }
}
