//! Syntax colours from tree-sitter. The parse is incremental (an edit re-parses only around
//! itself) and the highlight query runs only over the lines asked for, so cost follows what is
//! on screen rather than the file's size. `Highlighter` does both on a worker thread.

use ropey::Rope;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use tree_sitter::{InputEdit, Parser, Point, Query, QueryCursor, StreamingIterator, Tree};

use crate::buffer::TextEdit;
use crate::language::Lang;
use crate::theme::Style;

/// Chars `start..end` of a line drawn in `style`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub style: Style,
}

/// A grammar with its compiled query; compiling takes milliseconds, so each happens once.
pub struct Grammar {
    language: tree_sitter::Language,
    query: Query,
    styles: Vec<Option<Style>>,
}

type GrammarCache = Mutex<HashMap<Lang, Option<Arc<Grammar>>>>;

impl Grammar {
    /// The grammar of a language, or `None` for plain text or a query that does not compile.
    pub fn of(lang: Lang) -> Option<Arc<Grammar>> {
        static CACHE: OnceLock<GrammarCache> = OnceLock::new();
        let cache = CACHE.get_or_init(Default::default);
        let mut map = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        map.entry(lang)
            .or_insert_with(|| {
                let (language, source) = lang.grammar()?;
                let query = match Query::new(&language, &source) {
                    Ok(query) => query,
                    Err(e) => {
                        eprintln!("hangar-editor: the {} highlight query fails: {e}", lang.name());
                        return None;
                    }
                };
                let styles = query.capture_names().iter().map(|n| Style::from_capture(n)).collect();
                Some(Arc::new(Grammar { language, query, styles }))
            })
            .clone()
    }
}

/// One document's parse tree.
pub struct Syntax {
    grammar: Arc<Grammar>,
    parser: Parser,
    tree: Option<Tree>,
}

impl Syntax {
    pub fn new(lang: Lang) -> Option<Syntax> {
        let grammar = Grammar::of(lang)?;
        let mut parser = Parser::new();
        parser.set_language(&grammar.language).ok()?;
        Some(Syntax { grammar, parser, tree: None })
    }

    /// Brings the tree up to date with the text after `edits`, re-using the old tree.
    pub fn parse(&mut self, rope: &Rope, edits: &[TextEdit]) {
        if let Some(tree) = self.tree.as_mut() {
            for edit in edits {
                tree.edit(&input_edit(edit));
            }
        }
        let len = rope.len_bytes();
        let mut read = |byte: usize, _: Point| -> &[u8] {
            if byte >= len {
                return &[];
            }
            let (chunk, start, _, _) = rope.chunk_at_byte(byte);
            &chunk.as_bytes()[byte - start..]
        };
        self.tree = self.parser.parse_with_options(&mut read, self.tree.as_ref(), None);
    }

    pub fn has_tree(&self) -> bool {
        self.tree.is_some()
    }

    /// The colour spans of `lines`, one list per line, in chars of that line.
    pub fn highlight(&self, rope: &Rope, lines: Range<usize>) -> Vec<Vec<Span>> {
        let total = rope.len_lines();
        let lines = lines.start.min(total)..lines.end.min(total);
        let Some(tree) = self.tree.as_ref() else {
            return vec![Vec::new(); lines.len()];
        };
        let first_byte = rope.line_to_byte(lines.start);
        let last_byte = rope.line_to_byte(lines.end);
        let mut styles: Vec<Option<Style>> = vec![None; last_byte - first_byte];
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(first_byte..last_byte);
        // Pathological files (minified bundles) would otherwise match without end.
        cursor.set_match_limit(4096);
        let text = |node: tree_sitter::Node| {
            let range = node.byte_range();
            let end = range.end.min(rope.len_bytes());
            let start = range.start.min(end);
            rope.byte_slice(start..end).chunks().map(str::as_bytes)
        };
        let mut found: Vec<(usize, usize, u32, Style)> = Vec::new();
        let mut captures = cursor.captures(&self.grammar.query, tree.root_node(), text);
        while let Some((m, index)) = captures.next() {
            let capture = m.captures[*index];
            let Some(Some(style)) = self.grammar.styles.get(capture.index as usize) else {
                continue;
            };
            let range = capture.node.byte_range();
            found.push((range.start, range.end, m.pattern_index as u32, *style));
        }
        // Outer nodes first so inner ones paint over them; for the same node the earliest
        // pattern wins, as in tree-sitter's own highlighter.
        found.sort_by_key(|(s, e, p, _)| (*s, std::cmp::Reverse(*e), *p));
        let mut last: Option<(usize, usize)> = None;
        for (start, end, _, style) in found {
            if last == Some((start, end)) {
                continue;
            }
            last = Some((start, end));
            let from = start.max(first_byte) - first_byte;
            let to = end.min(last_byte).saturating_sub(first_byte);
            for slot in styles.iter_mut().take(to).skip(from) {
                *slot = Some(style);
            }
        }
        lines
            .map(|line| {
                let start = rope.line_to_byte(line) - first_byte;
                spans_of_line(rope.line(line), &styles[start..])
            })
            .collect()
    }
}

fn spans_of_line(line: ropey::RopeSlice, styles: &[Option<Style>]) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut byte = 0;
    for (col, ch) in line.chars().enumerate() {
        if ch == '\n' {
            break;
        }
        if let Some(Some(style)) = styles.get(byte) {
            match spans.last_mut() {
                Some(span) if span.end == col && span.style == *style => span.end = col + 1,
                _ => spans.push(Span { start: col, end: col + 1, style: *style }),
            }
        }
        byte += ch.len_utf8();
    }
    spans
}

fn input_edit(edit: &TextEdit) -> InputEdit {
    let point = |(row, column): (usize, usize)| Point { row, column };
    InputEdit {
        start_byte: edit.start_byte,
        old_end_byte: edit.old_end_byte,
        new_end_byte: edit.new_end_byte,
        start_position: point(edit.start),
        old_end_position: point(edit.old_end),
        new_end_position: point(edit.new_end),
    }
}

/// Colours a short text whole, for the peek panel and the diff's two sides.
pub fn highlight_text(lang: Lang, text: &str) -> Vec<Vec<Span>> {
    let rope = Rope::from_str(text);
    match Syntax::new(lang) {
        Some(mut syntax) => {
            syntax.parse(&rope, &[]);
            syntax.highlight(&rope, 0..rope.len_lines())
        }
        None => vec![Vec::new(); rope.len_lines()],
    }
}

/// Highlighted lines `first..first + lines.len()` of the text at `version`.
#[derive(Clone, Debug, Default)]
pub struct Highlights {
    pub version: u64,
    pub first: usize,
    pub lines: Vec<Vec<Span>>,
}

impl Highlights {
    pub fn line(&self, line: usize) -> Option<&[Span]> {
        line.checked_sub(self.first).and_then(|at| self.lines.get(at)).map(Vec::as_slice)
    }

    pub fn covers(&self, lines: &Range<usize>) -> bool {
        lines.start >= self.first && lines.end <= self.first + self.lines.len()
    }
}

struct Job {
    version: u64,
    rope: Rope,
    edits: Vec<TextEdit>,
    lines: Range<usize>,
}

/// Parses and highlights on its own thread. Send it every edit and the lines on screen; take
/// results with `poll`. Requests that pile up while it works are merged, so a burst of typing
/// costs one parse.
pub struct Highlighter {
    jobs: Sender<Job>,
    done: Receiver<Highlights>,
    in_flight: usize,
}

impl Highlighter {
    /// `wake` runs on the worker after each result, so the host can schedule a redraw.
    pub fn spawn(lang: Lang, wake: Option<Arc<dyn Fn() + Send + Sync>>) -> Option<Highlighter> {
        let mut syntax = Syntax::new(lang)?;
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (outbox, done) = mpsc::channel();
        let spawned =
            thread::Builder::new().name("hangar-editor-highlight".into()).spawn(move || {
                while let Ok(mut job) = inbox.recv() {
                    let mut merged = 1;
                    loop {
                        match inbox.try_recv() {
                            Ok(next) => {
                                job.edits.extend(next.edits);
                                job.version = next.version;
                                job.rope = next.rope;
                                job.lines = next.lines;
                                merged += 1;
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => return,
                        }
                    }
                    if !job.edits.is_empty() || !syntax.has_tree() {
                        syntax.parse(&job.rope, &job.edits);
                    }
                    let lines = syntax.highlight(&job.rope, job.lines.clone());
                    let result = Highlights { version: job.version, first: job.lines.start, lines };
                    for _ in 1..merged {
                        // One answer stands for every merged request; the counter expects one each.
                        if outbox
                            .send(Highlights { version: u64::MAX, ..Default::default() })
                            .is_err()
                        {
                            return;
                        }
                    }
                    if outbox.send(result).is_err() {
                        return;
                    }
                    if let Some(wake) = &wake {
                        wake();
                    }
                }
            });
        spawned.ok()?;
        Some(Highlighter { jobs, done, in_flight: 0 })
    }

    pub fn request(&mut self, version: u64, rope: Rope, edits: Vec<TextEdit>, lines: Range<usize>) {
        if self.jobs.send(Job { version, rope, edits, lines }).is_ok() {
            self.in_flight += 1;
        }
    }

    pub fn busy(&self) -> bool {
        self.in_flight > 0
    }

    /// The newest finished result, if any arrived since the last call.
    pub fn poll(&mut self) -> Option<Highlights> {
        let mut newest = None;
        while let Ok(result) = self.done.try_recv() {
            self.in_flight = self.in_flight.saturating_sub(1);
            if result.version != u64::MAX {
                newest = Some(result);
            }
        }
        newest
    }

    /// Waits for the work in flight, for tests and the timing benchmark.
    pub fn wait(&mut self) -> Option<Highlights> {
        let mut newest = None;
        while self.in_flight > 0 {
            match self.done.recv() {
                Ok(result) => {
                    self.in_flight -= 1;
                    if result.version != u64::MAX {
                        newest = Some(result);
                    }
                }
                Err(_) => break,
            }
        }
        newest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::{Buffer, EditKind};

    fn styled<'a>(line: &'a str, spans: &[Span]) -> Vec<(&'a str, Style)> {
        let starts: Vec<usize> = line.char_indices().map(|(b, _)| b).chain([line.len()]).collect();
        spans.iter().map(|s| (&line[starts[s.start]..starts[s.end]], s.style)).collect()
    }

    #[test]
    fn every_language_has_a_grammar_whose_query_compiles() {
        for lang in Lang::ALL {
            assert!(Grammar::of(lang).is_some(), "{lang:?}");
        }
        assert!(Grammar::of(Lang::Plain).is_none());
    }

    #[test]
    fn rust_keywords_strings_and_functions_get_their_styles() {
        let text = "fn main() {\n    let s = \"hi\"; // note\n    run(1);\n}\n";
        let lines = highlight_text(Lang::Rust, text);
        let line0 = styled("fn main() {", &lines[0]);
        assert!(line0.contains(&("fn", Style::Keyword)), "{line0:?}");
        assert!(line0.contains(&("main", Style::Function)), "{line0:?}");
        let line1 = styled("    let s = \"hi\"; // note", &lines[1]);
        assert!(line1.contains(&("\"hi\"", Style::String)), "{line1:?}");
        assert!(line1.contains(&("// note", Style::Comment)), "{line1:?}");
        let line2 = styled("    run(1);", &lines[2]);
        assert!(line2.contains(&("1", Style::Constant)), "{line2:?}");
    }

    #[test]
    fn tsx_uses_typescript_patterns_and_jsx_tags() {
        let text = "const a: number = <div className=\"x\">hi</div>;\n";
        let lines = highlight_text(Lang::Tsx, text);
        let line = styled(text.trim_end(), &lines[0]);
        assert!(line.contains(&("const", Style::Keyword)), "{line:?}");
        assert!(line.contains(&("number", Style::Type)), "{line:?}");
        assert!(line.contains(&("div", Style::Tag)), "{line:?}");
    }

    #[test]
    fn an_edit_reparses_incrementally_and_a_range_highlights_only_its_lines() {
        let mut buffer = Buffer::new("let a = 1;\nlet b = 2;\nlet c = 3;\n");
        let mut syntax = Syntax::new(Lang::Rust).expect("rust");
        syntax.parse(buffer.rope(), &[]);
        buffer.apply(vec![(19..20, "\"two\"".into())], EditKind::Other);
        let edits = buffer.take_edits();
        syntax.parse(buffer.rope(), &edits);
        let lines = syntax.highlight(buffer.rope(), 1..2);
        assert_eq!(lines.len(), 1);
        let line = styled("let b = \"two\";", &lines[0]);
        assert!(line.contains(&("\"two\"", Style::String)), "{line:?}");
    }

    #[test]
    fn the_worker_merges_requests_and_answers_the_newest() {
        let mut worker = Highlighter::spawn(Lang::Rust, None).expect("worker");
        let mut buffer = Buffer::new("fn a() {}\n");
        worker.request(buffer.version(), buffer.rope().clone(), Vec::new(), 0..2);
        buffer.apply(vec![(0..0, "// x\n".into())], EditKind::Other);
        worker.request(buffer.version(), buffer.rope().clone(), buffer.take_edits(), 0..2);
        let result = worker.wait().expect("a result");
        assert_eq!(result.version, buffer.version());
        assert_eq!(result.line(0).map(|s| s[0].style), Some(Style::Comment));
        assert!(!worker.busy());
    }
}
