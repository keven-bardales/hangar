//! Long text he pastes, named by what it is: "JSON · 4.312 líneas · 69 KB".
//!
//! The box turns a long paste into a chip instead of filling itself with it, and his turn in
//! the conversation draws a long pasted block as a card with the same name, as Claude's own
//! apps show a pasted file. Both decide with the rules here.

/// A paste with more lines than this is long: the box shows about 13 lines before it
/// scrolls, so 20 already hide his own words.
pub const LONG_LINES: usize = 20;
/// A paste with more characters than this is long, which catches minified JSON on one line.
pub const LONG_CHARS: usize = 2_000;
/// Plain prose folds to a card only from this many lines: a long message he typed or
/// dictated is read in place, folded the usual way.
pub const PROSE_LINES: usize = 200;
/// Plain prose folds to a card only from this many characters.
pub const PROSE_CHARS: usize = 20_000;
/// How many lines are looked at to tell a CSV, a log or code apart.
const SAMPLE: usize = 50;

/// What a paste holds, as far as a cheap look can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Json,
    Xml,
    Html,
    Csv,
    Log,
    Code,
    Text,
}

impl Kind {
    /// JSON that parses, XML or HTML, a table of separated values, a log, code, or text.
    pub fn of(text: &str) -> Kind {
        let trimmed = text.trim();
        if is_json(trimmed) {
            return Kind::Json;
        }
        if trimmed.starts_with('<')
            && trimmed.ends_with('>')
            && (trimmed.contains("</") || trimmed.contains("/>"))
        {
            let head = trimmed.get(..15).unwrap_or(trimmed).to_ascii_lowercase();
            let html = head.starts_with("<!doctype html") || head.starts_with("<html");
            return if html { Kind::Html } else { Kind::Xml };
        }
        let lines: Vec<&str> = trimmed
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .take(SAMPLE)
            .collect();
        if is_table(&lines) {
            return Kind::Csv;
        }
        if share(&lines, is_log_line) >= 0.6 {
            return Kind::Log;
        }
        if share(&lines, is_code_line) >= 0.4 {
            return Kind::Code;
        }
        Kind::Text
    }

    /// The name on the chip.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Json => "JSON",
            Kind::Xml => "XML",
            Kind::Html => "HTML",
            Kind::Csv => "CSV",
            Kind::Log => "Log",
            Kind::Code => "Código",
            Kind::Text => "Texto pegado",
        }
    }

    /// The extension of the file its preview opens, which picks the viewer's colors.
    pub fn extension(self) -> &'static str {
        match self {
            Kind::Json => "json",
            Kind::Xml => "xml",
            Kind::Html => "html",
            Kind::Csv => "csv",
            Kind::Log => "log",
            Kind::Code | Kind::Text => "txt",
        }
    }
}

/// Whether a paste is long enough to go above the box as a chip instead of into it.
pub fn is_long(text: &str) -> bool {
    text.lines().count() > LONG_LINES || text.chars().count() > LONG_CHARS
}

/// "JSON · 4.312 líneas · 69 KB": its kind, its lines and its size.
pub fn label(text: &str) -> String {
    labelled(Kind::of(text), text)
}

/// The card a pasted block of his turn folds into, by its label; `None` when it reads in
/// place. Prose folds only when it is far longer than anything typed.
pub fn card(body: &str) -> Option<String> {
    if !is_long(body) {
        return None;
    }
    // Drawn every frame, so the text is parsed once for both the test and the label.
    let kind = Kind::of(body);
    let huge = body.lines().count() > PROSE_LINES || body.chars().count() > PROSE_CHARS;
    (kind != Kind::Text || huge).then(|| labelled(kind, body))
}

fn labelled(kind: Kind, text: &str) -> String {
    let lines = match text.lines().count().max(1) {
        1 => "1 línea".to_string(),
        n => format!("{} líneas", thousands(n)),
    };
    format!("{} · {lines} · {}", kind.name(), size(text.len()))
}

fn is_json(text: &str) -> bool {
    if !(text.starts_with('{') || text.starts_with('[')) {
        return false;
    }
    if serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok() {
        return true;
    }
    // JSON Lines: one object per line, as many logs are written.
    let mut lines = text.lines().filter(|l| !l.trim().is_empty()).peekable();
    lines.peek().is_some()
        && lines.take(SAMPLE).all(|l| serde_json::from_str::<serde::de::IgnoredAny>(l).is_ok())
        && text.lines().nth(1).is_some()
}

/// Three or more lines that split into the same number of fields by one separator.
fn is_table(lines: &[&str]) -> bool {
    if lines.len() < 3 {
        return false;
    }
    [',', '\t', ';'].into_iter().any(|sep| {
        let fields = lines[0].matches(sep).count();
        let same = lines.iter().filter(|l| l.matches(sep).count() == fields).count();
        fields > 0 && same * 10 >= lines.len() * 9
    })
}

fn share(lines: &[&str], test: fn(&str) -> bool) -> f32 {
    if lines.is_empty() {
        return 0.0;
    }
    lines.iter().filter(|l| test(l)).count() as f32 / lines.len() as f32
}

/// A line that starts with a date or a time, or names a level near its start.
fn is_log_line(line: &str) -> bool {
    let line = line.trim_start().trim_start_matches('[');
    let bytes = line.as_bytes();
    let digits = |range: std::ops::Range<usize>| {
        bytes.get(range).is_some_and(|b| b.iter().all(u8::is_ascii_digit))
    };
    let date = digits(0..4) && bytes.get(4) == Some(&b'-') && digits(5..7);
    let time = digits(0..2) && bytes.get(2) == Some(&b':') && digits(3..5);
    let head = line.get(..40).unwrap_or(line);
    let level = ["INFO", "WARN", "ERROR", "DEBUG", "TRACE"].iter().any(|l| head.contains(l));
    date || time || level
}

/// A line that ends the way statements and blocks do, or starts with a keyword.
fn is_code_line(line: &str) -> bool {
    const STARTS: [&str; 16] = [
        "fn ",
        "pub ",
        "use ",
        "let ",
        "const ",
        "import ",
        "from ",
        "def ",
        "class ",
        "function ",
        "return ",
        "#include",
        "package ",
        "if (",
        "for (",
        "} else",
    ];
    let line = line.trim();
    line.ends_with(';')
        || line.ends_with('{')
        || line.ends_with('}')
        || STARTS.iter().any(|s| line.starts_with(s))
}

/// 4312 as "4.312", the way the window writes numbers.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, c) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Bytes as "850 B", "69 KB" or "1,2 MB".
fn size(bytes: usize) -> String {
    const KB: usize = 1024;
    match bytes {
        b if b < KB => format!("{b} B"),
        b if b < KB * KB => format!("{} KB", thousands((b + KB / 2) / KB)),
        b => format!("{:.1} MB", b as f64 / (KB * KB) as f64).replace('.', ","),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(n: usize, line: impl Fn(usize) -> String) -> String {
        (0..n).map(line).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn each_kind_is_told_apart() {
        let json =
            format!("[{}]", numbered(30, |i| format!("{{\"id\": {i}}}")).replace('\n', ",\n"));
        assert_eq!(Kind::of(&json), Kind::Json);
        assert_eq!(Kind::of("  {\"a\": [1, 2]}\n"), Kind::Json);
        let lines = numbered(5, |i| format!("{{\"at\": {i}, \"msg\": \"x\"}}"));
        assert_eq!(Kind::of(&lines), Kind::Json, "JSON Lines");
        assert_ne!(Kind::of("{\"a\": 1,"), Kind::Json, "a cut JSON is not JSON");
        assert_eq!(Kind::of("<root><item id=\"1\"/></root>"), Kind::Xml);
        assert_eq!(Kind::of("<!DOCTYPE html>\n<html><body></body></html>"), Kind::Html);
        assert_eq!(Kind::of(&numbered(10, |i| format!("{i},nombre {i},{}", i * 2))), Kind::Csv);
        let log =
            numbered(10, |i| format!("2026-12-02T10:00:0{} INFO server: request {i}", i % 10));
        assert_eq!(Kind::of(&log), Kind::Log);
        let code = "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}";
        assert_eq!(Kind::of(code), Kind::Code);
        assert_eq!(
            Kind::of("Hola, te paso las notas de la reunión.\nHablamos del plan."),
            Kind::Text
        );
    }

    #[test]
    fn the_label_says_kind_lines_and_size() {
        let json = format!("[\n{}\n]", numbered(4_310, |i| format!("  {i},")) + "  0");
        assert_eq!(json.lines().count(), 4_312);
        let label = label(&json);
        assert!(label.starts_with("JSON · 4.312 líneas · "), "{label}");
        assert_eq!(label, format!("JSON · 4.312 líneas · {} KB", (json.len() + 512) / 1024));
        assert_eq!(super::label("hola"), "Texto pegado · 1 línea · 4 B");
        assert_eq!(size(69 * 1024 + 100), "69 KB");
        assert_eq!(size(1_258_291), "1,2 MB");
        assert_eq!(thousands(1_234_567), "1.234.567");
    }

    #[test]
    fn a_paste_is_long_past_twenty_lines_or_two_thousand_characters() {
        assert!(!is_long(&numbered(20, |i| i.to_string())));
        assert!(is_long(&numbered(21, |i| i.to_string())));
        assert!(!is_long(&"x".repeat(2_000)));
        assert!(is_long(&"x".repeat(2_001)), "minified JSON on one line");
    }

    #[test]
    fn a_turn_folds_long_structured_pastes_and_only_huge_prose() {
        let json = format!("[{}]", numbered(30, |i| i.to_string()).replace('\n', ",\n"));
        assert_eq!(card(&json).as_deref(), Some("JSON · 30 líneas · 110 B"));
        assert_eq!(card("{\"a\": 1}"), None, "a short paste reads in place");
        let prose = numbered(40, |i| format!("Línea {i} de lo que dicté."));
        assert_eq!(card(&prose), None, "a long message he typed is not a card");
        let huge = numbered(250, |i| format!("Línea {i} de un texto copiado."));
        assert!(card(&huge).is_some_and(|l| l.starts_with("Texto pegado · 250 líneas")));
    }
}
