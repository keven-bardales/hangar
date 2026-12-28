//! The inline markup `hangar_chat::md` writes for a GTK label (`<b>`, `<i>`, `<s>`, `<tt>`,
//! `<a href>` and the escapes `&amp;`, `&lt;`, `&gt;`, `&quot;`), read back into styled pieces
//! for iced's rich text. Anything else between angle brackets cannot come out of the parser,
//! so it is kept as text rather than dropped.

/// A run of text with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// Where a click goes: a web address or `hangar-file:<path>`.
    pub link: Option<String>,
}

/// Holds a code chip inside the word around it, drawn with no width.
///
/// cosmic-text 0.15 shapes a word that is all ASCII with the font of its first span, so in
/// `(`x`):` the brackets came out in the chip's mono face, too wide, and the chip in the
/// interface face. A character outside ASCII in the word makes it split the word by span.
pub const CHIP_JOIN: char = '\u{2060}';

impl Piece {
    /// The text as it is drawn, which is also what a selection counts its offsets in.
    pub fn drawn(&self) -> String {
        if self.code { format!("{CHIP_JOIN}{}{CHIP_JOIN}", self.text) } else { self.text.clone() }
    }
}

#[derive(Clone, Default)]
struct Style {
    bold: u32,
    italic: u32,
    strike: u32,
    code: u32,
    links: Vec<String>,
}

impl Style {
    fn piece(&self, text: String) -> Piece {
        Piece {
            text,
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code: self.code > 0,
            link: self.links.last().cloned(),
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many lines [`pieces`] read on this thread, so a test can tell a cached read.
    static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The pieces of one line of markup, in order, neighbours with the same style joined.
pub fn pieces(markup: &str) -> Vec<Piece> {
    #[cfg(test)]
    READ.with(|n| n.set(n.get() + 1));
    let mut out: Vec<Piece> = Vec::new();
    let mut style = Style::default();
    let mut text = String::new();
    let mut rest = markup;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('<')
            && let Some(close) = after.find('>')
            && let Some(change) = tag(&after[..close])
        {
            flush(&mut out, &style, &mut text);
            apply(&mut style, change);
            rest = &after[close + 1..];
            continue;
        }
        if rest.starts_with('&')
            && let Some((c, len)) = entity(rest)
        {
            text.push(c);
            rest = &rest[len..];
            continue;
        }
        let c = rest.chars().next().unwrap_or_default();
        text.push(c);
        rest = &rest[c.len_utf8()..];
    }
    flush(&mut out, &style, &mut text);
    out
}

/// The most lines whose pieces are kept; past it the memory starts over.
const CACHED_LINES: usize = 8_192;

thread_local! {
    static CACHE: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<[Piece]>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// [`pieces`], read once per line of markup: the view is drawn on every frame and the same
/// lines come back each time.
pub fn cached(markup: &str) -> std::rc::Rc<[Piece]> {
    CACHE.with(|cache| {
        if let Some(found) = cache.borrow().get(markup) {
            return found.clone();
        }
        let read: std::rc::Rc<[Piece]> = pieces(markup).into();
        let mut cache = cache.borrow_mut();
        if cache.len() >= CACHED_LINES {
            cache.clear();
        }
        cache.insert(markup.to_string(), read.clone());
        read
    })
}

/// Every link in a line of markup, in order, from the [`cached`] read.
pub fn links(markup: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for link in cached(markup).iter().filter_map(|p| p.link.as_ref()) {
        if found.last() != Some(link) {
            found.push(link.clone());
        }
    }
    found
}

enum Change {
    Open(&'static str, Option<String>),
    Close(&'static str),
}

fn tag(inside: &str) -> Option<Change> {
    let (closing, name) = match inside.strip_prefix('/') {
        Some(name) => (true, name),
        None => (false, inside),
    };
    let known = |n: &str| -> Option<&'static str> {
        ["b", "i", "s", "tt", "a"].into_iter().find(|k| *k == n)
    };
    if closing {
        return known(name.trim()).map(Change::Close);
    }
    if let Some(attributes) = name.strip_prefix("a ") {
        let href = attributes.trim().strip_prefix("href=\"")?.strip_suffix('"')?;
        return Some(Change::Open("a", Some(unescape(href))));
    }
    known(name).filter(|n| *n != "a").map(|n| Change::Open(n, None))
}

fn counter<'a>(style: &'a mut Style, name: &str) -> Option<&'a mut u32> {
    match name {
        "b" => Some(&mut style.bold),
        "i" => Some(&mut style.italic),
        "s" => Some(&mut style.strike),
        "tt" => Some(&mut style.code),
        _ => None,
    }
}

fn apply(style: &mut Style, change: Change) {
    match change {
        Change::Open("a", href) => style.links.push(href.unwrap_or_default()),
        Change::Close("a") => {
            style.links.pop();
        }
        Change::Open(name, _) => {
            if let Some(count) = counter(style, name) {
                *count += 1;
            }
        }
        Change::Close(name) => {
            if let Some(count) = counter(style, name) {
                *count = count.saturating_sub(1);
            }
        }
    }
}

fn flush(out: &mut Vec<Piece>, style: &Style, text: &mut String) {
    if text.is_empty() {
        return;
    }
    let piece = style.piece(std::mem::take(text));
    let same = |a: &Piece| {
        (a.bold, a.italic, a.strike, a.code, &a.link)
            == (piece.bold, piece.italic, piece.strike, piece.code, &piece.link)
    };
    match out.last_mut() {
        Some(last) if same(last) => last.text.push_str(&piece.text),
        _ => out.push(piece),
    }
}

fn entity(text: &str) -> Option<(char, usize)> {
    [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&quot;", '"')]
        .into_iter()
        .find(|(name, _)| text.starts_with(name))
        .map(|(name, c)| (c, name.len()))
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        match entity(rest) {
            Some((c, len)) if c != '\0' => {
                out.push(c);
                rest = &rest[len..];
            }
            _ => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_once_and_its_pieces_reused() {
        let first = cached("hola <b>mundo</b>");
        let again = cached("hola <b>mundo</b>");
        assert!(std::rc::Rc::ptr_eq(&first, &again), "the second frame reuses the first read");
        assert_eq!(first.to_vec(), pieces("hola <b>mundo</b>"));
        assert!(!std::rc::Rc::ptr_eq(&first, &cached("otra")));
    }

    fn plain(markup: &str) -> String {
        pieces(markup).into_iter().map(|p| p.text).collect()
    }

    #[test]
    fn styles_nest_and_escapes_come_back() {
        let got = pieces("a &lt; b <b>bold <i>both</i></b> <tt>x &amp; y</tt>");
        assert_eq!(got[0].text, "a < b ");
        assert_eq!((got[1].text.as_str(), got[1].bold, got[1].italic), ("bold ", true, false));
        assert_eq!((got[2].text.as_str(), got[2].bold, got[2].italic), ("both", true, true));
        assert_eq!(got[3].text, " ");
        assert_eq!((got[4].text.as_str(), got[4].code), ("x & y", true));
    }

    #[test]
    fn links_carry_their_target() {
        let markup = "ver <a href=\"hangar-file:src/a.rs\"><tt>src/a.rs</tt></a> y \
                      <a href=\"https://x.dev/?a=1&amp;b=&quot;2&quot;\">esto</a>";
        let got = pieces(markup);
        assert_eq!(got[1].link.as_deref(), Some("hangar-file:src/a.rs"));
        assert!(got[1].code);
        assert_eq!(got[3].link.as_deref(), Some("https://x.dev/?a=1&b=\"2\""));
        assert_eq!(links(markup).len(), 2);
        assert_eq!(plain(markup), "ver src/a.rs y esto");
    }

    /// The view asks for every visible line's links on each frame, to list a turn's files.
    #[test]
    fn a_lines_links_are_read_once() {
        let markup = "ver <a href=\"hangar-file:src/b.rs\"><tt>src/b.rs</tt></a>";
        let before = READ.with(std::cell::Cell::get);
        assert_eq!(links(markup), vec!["hangar-file:src/b.rs".to_string()]);
        assert_eq!(links(markup), vec!["hangar-file:src/b.rs".to_string()]);
        assert_eq!(READ.with(std::cell::Cell::get) - before, 1, "the second frame reads nothing");
    }

    #[test]
    fn unknown_brackets_stay_as_text() {
        assert_eq!(plain("x <y> z"), "x <y> z");
        assert_eq!(plain("~~a~~ &copy;"), "~~a~~ &copy;");
    }
}
