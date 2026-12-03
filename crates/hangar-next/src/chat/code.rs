//! Code blocks of the conversation: the language a fence names, read as one of the editor's
//! languages, and each block's lines cut into coloured runs by the editor's highlighter. A
//! block is coloured once and kept, so a frame only looks its runs up.

use hangar_editor::highlight::highlight_text;
use hangar_editor::language::Lang;
use hangar_editor::theme::Style;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

/// Blocks kept coloured before the cache starts over.
const CACHED_BLOCKS: usize = 400;
/// A block longer than this is drawn plain: colouring it would stall the frame it first shows.
const MOST_COLOURED: usize = 60_000;

/// A run of a line drawn in one style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

/// The editor language of a fence's name (`rust`, `ts`, `sh`), or plain text.
pub fn lang_of(language: &str) -> Lang {
    let name = language.trim().to_lowercase();
    let ext = match name.as_str() {
        "rust" => "rs",
        "typescript" => "ts",
        "javascript" | "node" => "js",
        "python" | "python3" => "py",
        "shell" | "bash" | "zsh" | "sh" | "console" | "shellscript" => "sh",
        "markdown" => "md",
        "yml" => "yaml",
        "jsonc" | "json5" => "json",
        other => other,
    };
    if ext.is_empty() {
        return Lang::Plain;
    }
    Lang::from_path(Path::new(&format!("block.{ext}")))
}

/// The name the block's header shows: the fence's, or "texto" for a bare fence.
pub fn label(language: &str) -> String {
    let name = language.trim();
    if name.is_empty() { "texto".to_string() } else { name.to_lowercase() }
}

/// The page "Ver como diagrama" opens: the mermaid source drawn by mermaid's own script, in
/// the browser, since the window has no mermaid renderer.
pub fn mermaid_page(source: &str) -> String {
    let escaped = source.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>Diagrama</title>\n\
         <style>body{{background:#0b0b0c;color:#e6e6e6;font-family:sans-serif;margin:24px}}</style>\n\
         <script src=\"https://cdn.jsdelivr.net/npm/mermaid@11.4.1/dist/mermaid.min.js\"></script>\n\
         </head><body><pre class=\"mermaid\">\n{escaped}\n</pre>\n\
         <script>mermaid.initialize({{startOnLoad:true,theme:'dark'}});</script>\n</body></html>\n"
    )
}

/// Whether a fence holds a mermaid diagram.
pub fn is_mermaid(language: &str) -> bool {
    language.trim().eq_ignore_ascii_case("mermaid")
}

/// The editor's colours for the window's theme, read once.
pub fn theme(name: &str) -> Rc<hangar_editor::Theme> {
    thread_local! {
        static THEMES: RefCell<HashMap<String, Rc<hangar_editor::Theme>>> =
            RefCell::new(HashMap::new());
    }
    THEMES.with(|themes| {
        themes
            .borrow_mut()
            .entry(name.to_string())
            .or_insert_with(|| Rc::new(hangar_editor::Theme::bundled(name)))
            .clone()
    })
}

/// A block's lines as runs, by its language and text.
type Coloured = HashMap<(String, String), Rc<[Vec<Run>]>>;

thread_local! {
    static CACHE: RefCell<Coloured> = RefCell::new(HashMap::new());
}

/// The lines of `body` cut into styled runs; a line with no colours is one plain run.
pub fn colored(language: &str, body: &str) -> Rc<[Vec<Run>]> {
    let key = (language.to_string(), body.to_string());
    if let Some(found) = CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        return found;
    }
    let lang = lang_of(language);
    let lines: Vec<&str> = body.split('\n').collect();
    let spans = if lang == Lang::Plain || body.len() > MOST_COLOURED {
        Vec::new()
    } else {
        highlight_text(lang, body)
    };
    let read: Rc<[Vec<Run>]> = lines
        .iter()
        .enumerate()
        .map(|(at, line)| runs(line, spans.get(at).map(Vec::as_slice).unwrap_or_default()))
        .collect::<Vec<_>>()
        .into();
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= CACHED_BLOCKS {
            cache.clear();
        }
        cache.insert(key, read.clone());
    });
    read
}

/// A line cut at its spans' char offsets, the gaps between them plain.
fn runs(line: &str, spans: &[hangar_editor::highlight::Span]) -> Vec<Run> {
    let chars: Vec<char> = line.chars().collect();
    let mut out: Vec<Run> = Vec::new();
    let mut push = |from: usize, to: usize, style: Style| {
        let (from, to) = (from.min(chars.len()), to.min(chars.len()));
        if from >= to {
            return;
        }
        let text: String = chars[from..to].iter().collect();
        match out.last_mut() {
            Some(last) if last.style == style => last.text.push_str(&text),
            _ => out.push(Run { text, style }),
        }
    };
    let mut at = 0;
    let mut sorted = spans.to_vec();
    sorted.sort_by_key(|s| s.start);
    for span in sorted {
        if span.start < at {
            continue;
        }
        push(at, span.start, Style::Plain);
        push(span.start, span.end, span.style);
        at = span.end.max(at);
    }
    push(at, chars.len(), Style::Plain);
    if out.is_empty() {
        out.push(Run { text: String::new(), style: Style::Plain });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mermaid_page_keeps_the_source_escaped_for_mermaids_script() {
        let page = mermaid_page("graph TD\n  A-->B & C");
        assert!(page.contains("A--&gt;B &amp; C"));
        assert!(page.contains("class=\"mermaid\""));
        assert!(is_mermaid("Mermaid") && !is_mermaid("rust"));
    }

    #[test]
    fn fence_names_read_as_the_editors_languages() {
        assert_eq!(lang_of("rust"), Lang::Rust);
        assert_eq!(lang_of("rs"), Lang::Rust);
        assert_eq!(lang_of("TypeScript"), Lang::TypeScript);
        assert_eq!(lang_of("bash"), Lang::Bash);
        assert_eq!(lang_of("python"), Lang::Python);
        assert_eq!(lang_of(""), Lang::Plain);
        assert_eq!(lang_of("cobol"), Lang::Plain);
        assert_eq!(label(""), "texto");
    }

    #[test]
    fn a_rust_line_is_cut_into_coloured_runs_that_keep_its_text() {
        let lines = colored("rust", "fn main() {\n    let x = 1;\n}");
        assert_eq!(lines.len(), 3);
        let first: String = lines[0].iter().map(|r| r.text.as_str()).collect();
        assert_eq!(first, "fn main() {");
        assert!(lines[0].iter().any(|r| r.text == "fn" && r.style == Style::Keyword));
        let plain = colored("", "a\n\nb");
        assert_eq!(plain.len(), 3);
        assert!(plain.iter().flatten().all(|r| r.style == Style::Plain));
    }
}
