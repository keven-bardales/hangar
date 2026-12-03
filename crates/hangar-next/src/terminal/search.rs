//! The terminal's find bar as data: what is typed, the options, the matches of the last search
//! and which one is current. The grid search itself is `Screen::find`.

use crate::screen::Found;

/// How long typing must pause before the scrollback is searched again.
pub const DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(100);

#[derive(Clone, Debug, Default)]
pub struct Find {
    /// The session searched.
    pub session: String,
    pub query: String,
    /// "Aa": upper and lower case differ.
    pub case: bool,
    /// ".*": the query is a regular expression.
    pub regex: bool,
    pub matches: Vec<Found>,
    /// The match shown, by index into `matches`.
    pub current: Option<usize>,
    /// Why the last search failed: a bad regular expression.
    pub error: Option<String>,
    /// The bar has the keyboard; a click on the terminal gives it back.
    pub keys: bool,
    /// Counts edits, so a late debounce timer for an older query does nothing.
    pub seq: u64,
    /// When the scrollback was last searched, to search again as output arrives.
    pub searched: Option<std::time::Instant>,
    /// Output arrived since the last search, which runs again off the window's thread.
    pub stale: bool,
    /// A search of new output is running on a worker.
    pub searching: bool,
}

impl Find {
    pub fn new(session: String) -> Find {
        Find { session, keys: true, ..Find::default() }
    }

    /// The query as the grid's regular expression search takes it.
    pub fn pattern(&self) -> Option<String> {
        if self.query.is_empty() {
            return None;
        }
        let body = if self.regex { self.query.clone() } else { escape(&self.query) };
        Some(format!("{}{body}", if self.case { "(?-i)" } else { "(?i)" }))
    }

    /// Takes the matches of a new search and makes current the newest one, the nearest to the
    /// live screen, since what he looks for is usually recent.
    pub fn found(&mut self, result: Result<Vec<Found>, String>) {
        match result {
            Ok(matches) => {
                self.current = matches.len().checked_sub(1);
                self.matches = matches;
                self.error = None;
            }
            Err(e) => {
                self.matches.clear();
                self.current = None;
                self.error = Some(e);
            }
        }
    }

    /// Moves to the previous match (up, older) or the next one, wrapping around.
    pub fn step(&mut self, up: bool) -> Option<&Found> {
        let count = self.matches.len();
        if count == 0 {
            return None;
        }
        let at = match (self.current, up) {
            (Some(at), true) => (at + count - 1) % count,
            (Some(at), false) => (at + 1) % count,
            (None, _) => count - 1,
        };
        self.current = Some(at);
        self.matches.get(at)
    }

    /// "3 de 17", "Sin resultados", or the error.
    pub fn counter(&self) -> String {
        if let Some(e) = &self.error {
            return format!("Expresión inválida: {}", e.lines().next().unwrap_or(e));
        }
        if self.query.is_empty() {
            return String::new();
        }
        match (self.current, self.matches.len()) {
            (_, 0) => "Sin resultados".into(),
            (Some(at), n) if n >= crate::screen::MAX_MATCHES => format!("{} de más de {n}", at + 1),
            (Some(at), n) => format!("{} de {n}", at + 1),
            (None, n) => format!("{n}"),
        }
    }
}

/// `text` with every regular expression sign escaped, so it matches itself.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\.+*?()|[]{}^$".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::index::{Column, Line, Point};

    fn at(line: i32) -> Found {
        Point::new(Line(line), Column(0))..=Point::new(Line(line), Column(2))
    }

    #[test]
    fn a_literal_query_matches_itself_and_case_is_an_option() {
        let mut find = Find::new("a".into());
        assert_eq!(find.pattern(), None);
        find.query = "a.b(c)".into();
        assert_eq!(find.pattern().as_deref(), Some(r"(?i)a\.b\(c\)"));
        find.case = true;
        find.regex = true;
        assert_eq!(find.pattern().as_deref(), Some("(?-i)a.b(c)"));
    }

    #[test]
    fn enter_walks_up_from_the_newest_match_and_wraps() {
        let mut find = Find::new("a".into());
        find.query = "x".into();
        find.found(Ok(vec![at(-5), at(-2), at(3)]));
        assert_eq!(find.counter(), "3 de 3");
        assert_eq!(find.step(true), Some(&at(-2)));
        assert_eq!(find.counter(), "2 de 3");
        assert_eq!(find.step(true), Some(&at(-5)));
        assert_eq!(find.step(true), Some(&at(3)), "past the oldest it wraps to the newest");
        assert_eq!(find.step(false), Some(&at(-5)));
        find.found(Ok(Vec::new()));
        assert_eq!(find.counter(), "Sin resultados");
        assert_eq!(find.step(true), None);
        find.found(Err("unclosed group".into()));
        assert_eq!(find.counter(), "Expresión inválida: unclosed group");
    }
}
