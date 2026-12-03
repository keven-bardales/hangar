//! Markdown as blocks, so a message can be drawn as widgets instead of as one long label.
//!
//! The phone page renders the same shapes in HTML, by hand, inside `assets/phone/index.html`.
//! This is the desktop's half of that: the parsing lives here, GTK-free and unit tested, and
//! each client turns each block into the widget that suits it, a `Label` for text, a
//! `SourceView` for code, a `Grid` for a table. It was `src/md.rs`; living here lets the
//! follower parse a turn on its worker thread, so the UI thread only builds widgets.
//!
//! Inline text comes out as Pango markup, which is what a GTK label reads: `<b>`, `<i>`,
//! `<s>`, `<tt>` and `<a href>`, and everything else escaped. A stray `&` or `<` in a message
//! would otherwise make the whole label fail to parse and draw nothing.

/// The shapes a message is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        markup: String,
    },
    /// A run of lines that belong together, their line breaks kept.
    Paragraph(Vec<String>),
    /// A bullet list, its nested items kept in order with their depth.
    Bullets(Vec<Item>),
    Numbers(Vec<Item>),
    Quote(Vec<String>),
    Code {
        language: String,
        body: String,
    },
    Table {
        head: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// His closing lines, the two he looks for first, kept together as their own card.
    Footer(Vec<String>),
    Rule,
}

/// One item of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// 0 for an item of the list itself, 1 for one nested under it, and so on.
    pub depth: u8,
    pub markup: String,
}

impl From<&str> for Item {
    fn from(markup: &str) -> Self {
        Item { depth: 0, markup: markup.to_string() }
    }
}

/// The marks that open one of his bullets. `•` is the one he uses for wrapped items.
const BULLETS: [char; 4] = ['-', '*', '+', '•'];

/// The marks that open his closing footer.
const FOOTER: [&str; 2] = ["📍", "⏭️"];

/// What a link to a file in the worktree is prefixed with.
///
/// It is not a scheme anything else answers: the pane catches it and opens the file, and
/// nothing is ever handed to a browser.
pub const PATH_LINK: &str = "hangar-file:";

/// Whether a code span names a file, so it can be opened instead of only read.
///
/// What has to pass: `src/view.rs`, `view.rs:214`, `./run.sh`, `docs/ui.md`. What must not:
/// `cargo test` (a space), `now_ms()` (a call), `keep` (a word), `0.11` (a version), a URL,
/// and `a/b` where neither side looks like a name with a suffix.
pub fn path_in(said: &str) -> bool {
    let said = said.trim();
    let name = said.split(':').next().unwrap_or(said);
    if name.is_empty() || name.len() > 200 {
        return false;
    }
    if name.contains(|c: char| c.is_whitespace() || "()[]{}<>=\"'`,;".contains(c)) {
        return false;
    }
    if name.starts_with("http") || name.contains("://") {
        return false;
    }
    // A line number, when there is one, is a number, or a range such as `10-20`.
    let number = |t: &str| !t.is_empty() && t.parse::<u32>().is_ok();
    if let Some(line) = said.split(':').nth(1)
        && !line.is_empty()
        && !number(line)
        && !line.split_once('-').is_some_and(|(a, b)| number(a) && number(b))
    {
        return false;
    }
    match name.rsplit_once('.') {
        // `view.rs`, `SKILL.md`: a suffix of letters, and something in front of it.
        Some((stem, suffix)) => {
            !stem.is_empty()
                && (1..=8).contains(&suffix.len())
                && suffix.chars().all(|c| c.is_ascii_alphanumeric())
                && suffix.chars().any(|c| c.is_ascii_alphabetic())
                && stem.chars().any(|c| c.is_ascii_alphabetic())
        }
        // No suffix, so it has to say it is a path: `./run`, `/etc/hosts`, `src/`. A branch
        // name has slashes too, and `feat/a-b` is not a file.
        None => {
            name.chars().any(|c| c.is_ascii_alphabetic())
                && (name.starts_with('/')
                    || name.starts_with("./")
                    || name.starts_with("~/")
                    || name.ends_with('/'))
        }
    }
}

/// Every block of a message, in order.
pub fn blocks(text: &str) -> Vec<Block> {
    let lines: Vec<String> = text.replace('\r', "").lines().map(str::to_string).collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at].as_str();
        if let Some(language) = fence(line) {
            at += 1;
            let mut body = Vec::new();
            while at < lines.len() && fence(&lines[at]).is_none() {
                body.push(lines[at].clone());
                at += 1;
            }
            at += 1;
            let body = body.join("\n");
            // The voice mode's spoken script is for the ears, not the page.
            if !hangar_core::speech::script::is_script(&language, &body) {
                out.push(Block::Code { language, body });
            }
            continue;
        }
        if line.trim().is_empty() {
            at += 1;
            continue;
        }
        if let Some((level, said)) = heading(line) {
            out.push(Block::Heading { level, markup: inline(said) });
            at += 1;
            continue;
        }
        if is_rule(line) {
            out.push(Block::Rule);
            at += 1;
            continue;
        }
        if is_footer(line) {
            let mut said = Vec::new();
            while at < lines.len() && is_footer(&lines[at]) {
                said.push(inline(lines[at].trim()));
                at += 1;
            }
            out.push(Block::Footer(said));
            continue;
        }
        if starts_table(&lines, at) {
            let mut rows = Vec::new();
            while at < lines.len() && is_row(&lines[at]) {
                rows.push(cells(lines[at].trim()));
                at += 1;
            }
            // The divider is the shape of the table, not a row of it.
            let head = rows.remove(0);
            let body: Vec<Vec<String>> = rows.into_iter().skip(1).collect();
            out.push(Block::Table { head, rows: body });
            continue;
        }
        if line.trim_start().starts_with('>') {
            let mut said = Vec::new();
            while at < lines.len() && lines[at].trim_start().starts_with('>') {
                said.push(inline(unquote(&lines[at])));
                at += 1;
            }
            out.push(Block::Quote(said));
            continue;
        }
        if bullet(line).is_some() {
            let items = list(&lines, &mut at, bullet);
            out.push(Block::Bullets(items));
            continue;
        }
        if numbered(line).is_some() {
            let items = list(&lines, &mut at, numbered);
            out.push(Block::Numbers(items));
            continue;
        }
        let mut said = Vec::new();
        while at < lines.len()
            && !lines[at].trim().is_empty()
            && !opens_a_block(&lines[at])
            && !starts_table(&lines, at)
        {
            said.push(inline(&lines[at]));
            at += 1;
        }
        if said.is_empty() {
            at += 1;
        } else {
            out.push(Block::Paragraph(said));
        }
    }
    out
}

/// The items of a list, with a wrapped line folded into the item above it.
///
/// A blank line between two items does not end the list: that is how he writes `•` items,
/// one paragraph each, because the terminal eats the blank lines inside a markdown list.
/// An item indented under another, of either kind, is nested in it rather than its sibling.
fn list(lines: &[String], at: &mut usize, mark: fn(&str) -> Option<&str>) -> Vec<Item> {
    let base = indent(&lines[*at]);
    // The indents of the levels open now, the list's own first.
    let mut levels = vec![base];
    // An item of this list, or one of either kind indented under it.
    fn item_of(line: &str, base: usize, mark: fn(&str) -> Option<&str>) -> Option<&str> {
        if indent(line) > base { bullet(line).or_else(|| numbered(line)) } else { mark(line) }
    }
    let mut items: Vec<Item> = Vec::new();
    while *at < lines.len() {
        let line = &lines[*at];
        if let Some(said) = item_of(line, base, mark) {
            let at_indent = indent(line);
            while levels.len() > 1 && levels.last().is_some_and(|top| at_indent < *top) {
                levels.pop();
            }
            if levels.last().is_some_and(|top| at_indent > *top) {
                levels.push(at_indent);
            }
            let depth = u8::try_from(levels.len() - 1).unwrap_or(u8::MAX);
            items.push(Item { depth, markup: inline(said) });
            *at += 1;
            continue;
        }
        let indented = line.starts_with(char::is_whitespace) && !line.trim().is_empty();
        if indented && let Some(last) = items.last_mut() {
            last.markup.push(' ');
            last.markup.push_str(&inline(line.trim()));
            *at += 1;
            continue;
        }
        if line.trim().is_empty()
            && lines.get(*at + 1).and_then(|next| item_of(next, base, mark)).is_some()
        {
            *at += 1;
            continue;
        }
        break;
    }
    items
}

/// The columns of white space a line starts with, a tab counted as four.
fn indent(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// Whether this line starts a block of its own, which is what ends a paragraph.
fn opens_a_block(line: &str) -> bool {
    fence(line).is_some()
        || heading(line).is_some()
        || is_rule(line)
        || is_footer(line)
        || line.trim_start().starts_with('>')
        || bullet(line).is_some()
        || numbered(line).is_some()
}

/// A table starts where a row of pipes is followed by the divider that shapes it.
///
/// The lookahead is what tells a table from a line of pipes he happened to write, which is
/// why this is not part of `opens_a_block`.
fn starts_table(lines: &[String], at: usize) -> bool {
    is_row(&lines[at]) && lines.get(at + 1).is_some_and(|next| is_divider(next))
}

/// The language of a fence, or `None` when the line does not open or close one.
fn fence(line: &str) -> Option<String> {
    let said = line.trim();
    let rest = said.strip_prefix("```").or_else(|| said.strip_prefix("~~~"))?;
    let language = rest.trim();
    if language.chars().all(|c| c.is_alphanumeric() || "+#._-".contains(c)) {
        Some(language.to_string())
    } else {
        None
    }
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if !(1..=3).contains(&hashes) {
        return None;
    }
    let rest = line[hashes..].strip_prefix(' ')?;
    Some((hashes as u8, rest.trim()))
}

/// Three or more of the same mark on a line of its own.
fn is_rule(line: &str) -> bool {
    let said = line.trim();
    said.len() >= 3 && ['-', '*', '_'].iter().any(|mark| said.chars().all(|c| c == *mark))
}

fn is_footer(line: &str) -> bool {
    let said = line.trim_start();
    FOOTER.iter().any(|mark| said.starts_with(mark))
}

fn is_row(line: &str) -> bool {
    let said = line.trim();
    said.starts_with('|') && said.ends_with('|') && said.len() > 1
}

/// The `|---|:--:|` line, which says a table is a table and not a row of pipes.
fn is_divider(line: &str) -> bool {
    let said = line.trim();
    is_row(said) && said.chars().all(|c| "|-: \t".contains(c)) && said.contains('-')
}

fn cells(row: &str) -> Vec<String> {
    let inner = row.trim().trim_start_matches('|').trim_end_matches('|');
    inner.split('|').map(|cell| inline(cell.trim())).collect()
}

fn unquote(line: &str) -> &str {
    let said = line.trim_start().trim_start_matches('>');
    said.strip_prefix(' ').unwrap_or(said)
}

fn bullet(line: &str) -> Option<&str> {
    let said = line.trim_start();
    let mark = said.chars().next()?;
    if !BULLETS.contains(&mark) {
        return None;
    }
    let rest = &said[mark.len_utf8()..];
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim_start())
}

fn numbered(line: &str) -> Option<&str> {
    let said = line.trim_start();
    let digits = said.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let rest = said[digits..].strip_prefix('.').or_else(|| said[digits..].strip_prefix(')'))?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim_start())
}

/// One line of text as Pango markup.
///
/// Code spans are taken out first, because nothing inside them is markdown, and everything is
/// escaped before a tag is added: a message holding `a < b` or a branch name with an `&` would
/// otherwise stop the label from parsing at all, and GTK draws nothing when that happens.
pub fn inline(text: &str) -> String {
    // Each span stands in the text as a placeholder while emphasis is read, so `**`code`**`
    // wraps the span instead of leaving two unclosed `**` on either side of it.
    let mut spans: Vec<String> = Vec::new();
    let mut held = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        let (before, after) = rest.split_at(open);
        held.push_str(&strip_holders(before));
        let after = &after[1..];
        match after.find('`') {
            Some(close) => {
                let said = &after[..close];
                // A file named in a message is a file he may want open, so it carries a link
                // of its own. The client is what answers it; a browser never sees this scheme.
                spans.push(match path_in(said) {
                    true => format!(
                        "<a href=\"{PATH_LINK}{}\"><tt>{}</tt></a>",
                        escape(said),
                        escape(said)
                    ),
                    false => format!("<tt>{}</tt>", escape(said)),
                });
                held.push(HOLD_OPEN);
                held.push_str(&(spans.len() - 1).to_string());
                held.push(HOLD_CLOSE);
                rest = &after[close + 1..];
            }
            // An unclosed span is a backtick he typed, not a span.
            None => {
                held.push('`');
                rest = after;
            }
        }
    }
    held.push_str(&strip_holders(rest));
    let marked = marked(&held);
    let mut out = String::with_capacity(marked.len());
    let mut rest = marked.as_str();
    while let Some(open) = rest.find(HOLD_OPEN) {
        out.push_str(&rest[..open]);
        let after = &rest[open + HOLD_OPEN.len_utf8()..];
        let Some(close) = after.find(HOLD_CLOSE) else { break };
        if let Some(span) = after[..close].parse::<usize>().ok().and_then(|n| spans.get(n)) {
            out.push_str(span);
        }
        rest = &after[close + HOLD_CLOSE.len_utf8()..];
    }
    out.push_str(rest);
    out
}

/// What marks where a code span sits while emphasis is read: private-use characters, which
/// no message is expected to hold and which are taken out of the text before.
const HOLD_OPEN: char = '\u{E000}';
const HOLD_CLOSE: char = '\u{E001}';

fn strip_holders(text: &str) -> String {
    text.replace([HOLD_OPEN, HOLD_CLOSE], "")
}

/// Escaped text with links and emphasis turned into tags.
fn marked(text: &str) -> String {
    let linked = links(&escape(text));
    let struck = wrap(&linked, "~~", "s");
    let bold = wrap(&struck, "**", "b");
    wrap(&bold, "*", "i")
}

/// `&`, `<` and `>` as Pango wants them.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

/// Pairs of `marker` turned into `<tag>`, left alone when a pair is not closed.
fn wrap(text: &str, marker: &str, tag: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(marker) {
        let after = &rest[open + marker.len()..];
        // `**bold**` must not be read as two empty italics, and a lone `*` is a bullet.
        let closes = after.find(marker).filter(|close| *close > 0);
        match closes {
            Some(close) => {
                out.push_str(&rest[..open]);
                out.push('<');
                out.push_str(tag);
                out.push('>');
                out.push_str(&after[..close]);
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
                rest = &after[close + marker.len()..];
            }
            None => {
                out.push_str(&rest[..open + marker.len()]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `[text](url)` and bare links as anchors, on already escaped text.
fn links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let bracket = rest.find('[');
        let bare = ["https://", "http://"].iter().filter_map(|mark| rest.find(mark)).min();
        match (bracket, bare) {
            (Some(at), bare) if bare.is_none_or(|bare| at < bare) => {
                let (before, from) = rest.split_at(at);
                match titled(from) {
                    Some((label, url, len)) => {
                        out.push_str(before);
                        out.push_str(&anchor(&url, &label));
                        rest = &from[len..];
                    }
                    None => {
                        out.push_str(&rest[..at + 1]);
                        rest = &from[1..];
                    }
                }
            }
            (_, Some(at)) => {
                let (before, from) = rest.split_at(at);
                out.push_str(before);
                let end = from
                    .find(|c: char| c.is_whitespace() || c == ')' || c == '<' || c == HOLD_OPEN)
                    .unwrap_or(from.len());
                let url = &from[..end];
                let url = url.trim_end_matches(['.', ',', ';', ':']);
                // A bare PR or ticket link reads as what it points to, not its address.
                let label = crate::links::known(url).map_or_else(|| url.to_string(), |k| k.label);
                out.push_str(&anchor(url, &label));
                rest = &from[url.len()..];
            }
            _ => break,
        }
    }
    out.push_str(rest);
    out
}

/// A `[label](url)` starting at the given text: its parts and how long it was.
fn titled(from: &str) -> Option<(String, String, usize)> {
    let close = from.find("](")?;
    let label = &from[1..close];
    if label.contains('[') {
        return None;
    }
    let after = &from[close + 2..];
    let end = after.find(')')?;
    let url = &after[..end];
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    Some((label.to_string(), url.to_string(), close + 2 + end + 1))
}

fn anchor(url: &str, label: &str) -> String {
    // The url is already escaped for text; a quote in it would still end the attribute.
    format!("<a href=\"{}\">{label}</a>", url.replace('"', "&quot;"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_its_blocks_in_order() {
        let said = "## Qué cambió\n\nArreglé el filtro y **el orden**.\n\n- lo primero\n- lo segundo\n\n```rust\nlet x = 1;\n```\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n> ojo con esto\n\n📍 Estado: listo\n⏭️ Te necesito para: nada";
        let blocks = blocks(said);
        assert_eq!(
            blocks,
            vec![
                Block::Heading { level: 2, markup: "Qué cambió".into() },
                Block::Paragraph(vec!["Arreglé el filtro y <b>el orden</b>.".into()]),
                Block::Bullets(vec!["lo primero".into(), "lo segundo".into()]),
                Block::Code { language: "rust".into(), body: "let x = 1;".into() },
                Block::Table {
                    head: vec!["a".into(), "b".into()],
                    rows: vec![vec!["1".into(), "2".into()]],
                },
                Block::Quote(vec!["ojo con esto".into()]),
                Block::Footer(vec!["📍 Estado: listo".into(), "⏭️ Te necesito para: nada".into(),]),
            ],
            "{blocks:#?}"
        );
    }

    #[test]
    fn a_wrapped_bullet_belongs_to_the_item_above_it() {
        let said = "• **Causa:** el fixture usa una fecha\n  fija que ya quedó vieja\n\n• **Arreglo:** moverla";
        assert_eq!(
            blocks(said),
            vec![Block::Bullets(vec![
                "<b>Causa:</b> el fixture usa una fecha fija que ya quedó vieja".into(),
                "<b>Arreglo:</b> moverla".into(),
            ])],
            "a blank line between his bullets does not end the list"
        );
    }

    #[test]
    fn an_indented_item_is_nested_under_the_one_above_it() {
        let said = "- **Evidencia:** pide tres cosas:\n  - el recorrido;\n  - la guía;\n    1. paso uno\n- **Aparte:** nada\n\n1. primero\n   - detalle\n2. segundo";
        let item = |depth, markup: &str| Item { depth, markup: markup.into() };
        assert_eq!(
            blocks(said),
            vec![
                Block::Bullets(vec![
                    item(0, "<b>Evidencia:</b> pide tres cosas:"),
                    item(1, "el recorrido;"),
                    item(1, "la guía;"),
                    item(2, "paso uno"),
                    item(0, "<b>Aparte:</b> nada"),
                ]),
                Block::Numbers(vec![item(0, "primero"), item(1, "detalle"), item(0, "segundo")]),
            ]
        );
    }

    #[test]
    fn what_would_stop_a_label_from_drawing_is_escaped() {
        assert_eq!(inline("a < b && c > d"), "a &lt; b &amp;&amp; c &gt; d");
        assert_eq!(
            inline("la rama `feat/a&b` y <algo>"),
            "la rama <tt>feat/a&amp;b</tt> y &lt;algo&gt;",
            "a code span is escaped too, it just is not markdown inside"
        );
    }

    #[test]
    fn a_file_named_in_a_message_becomes_a_link_to_itself() {
        for said in [
            "src/view.rs",
            "view.rs:214",
            "./run.sh",
            "docs/ui.md",
            "/etc/hosts",
            "src/",
            "src/app.rs:10-20",
            "src/app.rs:42:7",
        ] {
            assert!(path_in(said), "{said} names a file");
        }
        for said in ["cargo test", "now_ms()", "keep", "0.11", "https://x.com/a.html", "a.b.", ""] {
            assert!(!path_in(said), "{said} does not name a file");
        }
        assert!(!path_in("feat/a-b"), "a branch name has slashes and is not a file");
        assert_eq!(
            inline("mirá `src/view.rs:214` ahí"),
            "mirá <a href=\"hangar-file:src/view.rs:214\"><tt>src/view.rs:214</tt></a> ahí"
        );
        assert_eq!(
            inline("corré `cargo test` de nuevo"),
            "corré <tt>cargo test</tt> de nuevo",
            "a command is not a file"
        );
    }

    #[test]
    fn nothing_inside_a_code_span_is_markdown() {
        assert_eq!(inline("usá `**esto**` tal cual"), "usá <tt>**esto**</tt> tal cual");
        assert_eq!(inline("un backtick ` solo"), "un backtick ` solo");
    }

    #[test]
    fn emphasis_and_links_become_tags() {
        assert_eq!(
            inline("**fuerte** y *suave* y ~~viejo~~"),
            "<b>fuerte</b> y <i>suave</i> y <s>viejo</s>"
        );
        assert_eq!(
            inline("mirá [ED-1242](https://app.clickup.com/t/86bc9vjvh) ahora"),
            "mirá <a href=\"https://app.clickup.com/t/86bc9vjvh\">ED-1242</a> ahora"
        );
        assert_eq!(
            inline("entrá a https://github.com/k/hangar."),
            "entrá a <a href=\"https://github.com/k/hangar\">k/hangar</a>.",
            "the period at the end of a sentence is not part of the link"
        );
        assert_eq!(
            inline("[sin url](/local) queda igual"),
            "[sin url](/local) queda igual",
            "a link that goes nowhere a browser understands is left as text"
        );
    }

    #[test]
    fn emphasis_around_a_code_span_wraps_the_span() {
        assert_eq!(inline("**`cargo test`** pasa"), "<b><tt>cargo test</tt></b> pasa");
        assert_eq!(
            inline("**Arreglo:** en `src/a.rs:12` y *`b`*"),
            "<b>Arreglo:</b> en <a href=\"hangar-file:src/a.rs:12\"><tt>src/a.rs:12</tt></a> \
             y <i><tt>b</tt></i>"
        );
        assert_eq!(
            inline("**el `x` y el `y`**"),
            "<b>el <tt>x</tt> y el <tt>y</tt></b>",
            "a bold run may hold several spans"
        );
        assert_eq!(inline("`**` y **`*`**"), "<tt>**</tt> y <b><tt>*</tt></b>");
    }

    #[test]
    fn an_unclosed_mark_is_text_he_typed() {
        assert_eq!(inline("2 * 3 = 6"), "2 * 3 = 6");
        assert_eq!(inline("**sin cerrar"), "**sin cerrar");
    }

    #[test]
    fn a_table_needs_its_divider_to_be_a_table() {
        let pipes = "| esto | no |\n| es una tabla |";
        assert_eq!(
            blocks(pipes),
            vec![Block::Paragraph(vec!["| esto | no |".into(), "| es una tabla |".into()])]
        );
    }

    #[test]
    fn the_voice_script_is_hidden_and_other_hangar_blocks_stay() {
        let said = "Listo.\n\n```hangar\n{\"type\":\"voice\",\"say\":\"Te cuento.\"}\n```\n\n\
                    ```hangar\n{\"type\":\"callout\",\"text\":\"voice\"}\n```";
        assert_eq!(
            blocks(said),
            vec![
                Block::Paragraph(vec!["Listo.".into()]),
                Block::Code {
                    language: "hangar".into(),
                    body: "{\"type\":\"callout\",\"text\":\"voice\"}".into()
                },
            ]
        );
    }

    #[test]
    fn a_fence_with_no_language_is_still_a_fence() {
        let said = "```\nsin lenguaje\n```";
        assert_eq!(
            blocks(said),
            vec![Block::Code { language: String::new(), body: "sin lenguaje".into() }]
        );
    }

    #[test]
    fn a_numbered_list_keeps_its_own_shape() {
        let said = "1. primero\n2) segundo";
        assert_eq!(blocks(said), vec![Block::Numbers(vec!["primero".into(), "segundo".into()])]);
    }
}
