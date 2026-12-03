//! What `Ctrl+K` searches: one list of everything the app can take the user to.
//!
//! Hangar had a picker per thing, each on its own shortcut: files on `F1`, worktrees behind
//! "+ nueva sesión", views inside the options popover, and the rest only as keys to remember.
//! This is the one box that reaches all of them, so the thing to remember is the box.
//!
//! GTK-free, so the ranking is unit tested. The window that shows it lives in `app.rs`.

use crate::files;

/// What an entry is, which decides both its glyph and what activating it does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Session,
    View,
    Worktree,
    Action,
}

impl Kind {
    /// Shape as well as position, the same reasoning as the state light on a card.
    pub fn glyph(self) -> &'static str {
        match self {
            Kind::Session => "▣",
            Kind::View => "☰",
            Kind::Worktree => "⎇",
            Kind::Action => "⌁",
        }
    }

    /// The name shown in the interface, which is in Spanish.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Session => "sesión",
            Kind::View => "vista",
            Kind::Worktree => "worktree",
            Kind::Action => "acción",
        }
    }
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    /// What it is called, which is what the user types at it.
    pub title: String,
    /// Where it lives: the project, the branch, the folder, what the action does.
    pub subtitle: String,
    /// What the caller acts on: a session id, a view's name, a worktree path, an action slug.
    pub key: String,
    /// The pull requests, tickets and artifacts a session holds, which find it when pasted
    /// whole or in short form (see `session_links::matches`).
    pub links: Vec<String>,
}

impl Item {
    pub fn new(
        kind: Kind,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        key: impl Into<String>,
    ) -> Item {
        Item {
            kind,
            title: title.into(),
            subtitle: subtitle.into(),
            key: key.into(),
            links: Vec::new(),
        }
    }

    pub fn with_links(mut self, links: Vec<String>) -> Item {
        self.links = links;
        self
    }
}

/// What a search for `needle` found in `item`'s links, as the interface names it, so the row
/// can say why a session whose title does not match was offered.
pub fn matched_link(item: &Item, needle: &str) -> Option<String> {
    let link = item.links.iter().find(|link| crate::session_links::matches(link, needle))?;
    crate::session_links::parse(link).map(|l| l.label())
}

/// How much worse a match in the subtitle is than the same match in the title.
///
/// Typing `hangar` should offer the session called hangar before the twenty sessions that only
/// live in that project, and the gap has to beat the ranker's own spread to do it.
const SUBTITLE_PENALTY: i32 = 40;

/// The score of a session found by one of its links: above any spelling match, because a
/// pasted link names exactly one thing.
const LINK_SCORE: i32 = i32::MAX / 2;

/// The best matches for `needle`, best first, at most `limit` of them.
///
/// With nothing typed the given order stands, so the caller decides what an empty box shows by
/// the order it builds the items in.
pub fn search<'a>(items: &'a [Item], needle: &str, limit: usize) -> Vec<&'a Item> {
    let raw = needle.trim();
    let needle = raw.to_lowercase();
    let mut scored: Vec<(i32, usize, &Item)> = Vec::new();
    for (at, item) in items.iter().enumerate() {
        if !raw.is_empty() && item.links.iter().any(|link| crate::session_links::matches(link, raw))
        {
            scored.push((LINK_SCORE, at, item));
            continue;
        }
        let in_title = files::score_text(&item.title, &needle);
        let score = match in_title {
            Some(score) => score,
            None => {
                let whole = format!("{} {}", item.title, item.subtitle);
                match files::score_text(&whole, &needle) {
                    Some(score) => score - SUBTITLE_PENALTY,
                    None => continue,
                }
            }
        };
        scored.push((score, at, item));
    }
    // Best score first, and everything that ties keeps the order it was given in.
    scored.sort_by_key(|(score, at, _)| (std::cmp::Reverse(*score), *at));
    scored.into_iter().take(limit).map(|(_, _, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Item> {
        vec![
            Item::new(Kind::Session, "corriendo los tests", "hangar · attention-and-color", "s1"),
            Item::new(Kind::Session, "revisar el diff", "runway · main", "s2"),
            Item::new(Kind::View, "pendientes", "vista guardada", "pendientes"),
            Item::new(Kind::Worktree, "fix-login", "runway · ~/orca/workspaces/runway", "/w/fix"),
            Item::new(Kind::Action, "Cambios sin guardar", "Ctrl+Shift+D", "changes"),
        ]
    }

    #[test]
    fn nothing_typed_keeps_the_order_it_was_given() {
        let items = sample();
        let found = search(&items, "", 10);
        assert_eq!(found.len(), 5);
        assert_eq!(found[0].key, "s1");
        assert_eq!(found[4].key, "changes");
    }

    #[test]
    fn the_limit_is_respected() {
        let items = sample();
        assert_eq!(search(&items, "", 2).len(), 2);
        assert!(search(&items, "", 0).is_empty());
    }

    #[test]
    fn letters_spread_through_the_title_are_enough() {
        let items = sample();
        let found = search(&items, "crt", 10);
        assert_eq!(found[0].key, "s1", "corriendo los tests");
    }

    #[test]
    fn a_title_beats_the_same_word_in_a_subtitle() {
        let items = vec![
            Item::new(Kind::Session, "otra cosa", "runway · main", "subtitle-only"),
            Item::new(Kind::Worktree, "runway", "el repo", "title"),
        ];
        let found = search(&items, "runway", 10);
        assert_eq!(found[0].key, "title");
        assert_eq!(found[1].key, "subtitle-only", "the subtitle still matches, it just loses");
    }

    #[test]
    fn what_does_not_match_is_not_offered() {
        let items = sample();
        assert!(search(&items, "zzzz", 10).is_empty());
    }

    /// The matcher takes the letters in order, not the word, so a long enough line can spell
    /// almost anything: "login" is in "corriendo **lo**s tests han**g**ar attent**i**o**n**".
    /// That is the file picker's behaviour too, and it is why the ranking is what matters:
    /// the line that really says it comes first.
    #[test]
    fn a_far_fetched_match_ranks_below_the_real_one() {
        let items = sample();
        let found = search(&items, "login", 10);
        assert_eq!(found[0].key, "/w/fix", "the worktree is called fix-login");
    }

    fn linked() -> Vec<Item> {
        vec![
            Item::new(Kind::Session, "otra sesión", "runway · main", "plain"),
            Item::new(Kind::Session, "revisar pedidos", "ave · fs-519-pedidos", "linked")
                .with_links(vec![
                    "https://github.com/Example-Software-Ecosystem/web-backoffice/pull/4021".into(),
                    "FS-519".into(),
                    "https://linear.app/k/issue/KEV-115".into(),
                    "https://claude.ai/code/artifact/abc-123".into(),
                ]),
        ]
    }

    #[test]
    fn a_link_finds_the_session_that_holds_it() {
        let items = linked();
        for query in [
            "https://github.com/Example-Software-Ecosystem/web-backoffice/pull/4021",
            "#4021",
            "pull/4021",
            "FS-519",
            "KEV-115",
            "https://linear.app/k/issue/KEV-115/titulo",
            "https://claude.ai/code/artifact/abc-123",
        ] {
            let found = search(&items, query, 10);
            assert_eq!(found.first().map(|i| i.key.as_str()), Some("linked"), "{query}");
        }
        assert_eq!(matched_link(&items[1], "#4021").as_deref(), Some("PR #4021"));
        assert_eq!(matched_link(&items[1], "kev-115").as_deref(), Some("KEV-115"));
        assert_eq!(matched_link(&items[0], "#4021"), None);
    }

    #[test]
    fn a_link_query_offers_nothing_that_does_not_hold_it() {
        let items = linked();
        assert!(search(&items, "#4022", 10).is_empty());
        assert!(search(&items, "https://claude.ai/code/artifact/other", 10).is_empty());
    }

    #[test]
    fn every_kind_says_what_it_is() {
        for kind in [Kind::Session, Kind::View, Kind::Worktree, Kind::Action] {
            assert!(!kind.glyph().is_empty());
            assert!(!kind.label().is_empty());
        }
    }
}
