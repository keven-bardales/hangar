//! What chat mode draws around the reading column: where the column and the two side rails go
//! for a width, the files the conversation changed, and the outline of his messages.

use hangar_chat::{Preview, Speaker, TurnId, View};

/// The widest a line of the conversation gets, as T3 Code's `max-w-3xl`.
pub const READING: f32 = 768.0;
/// The room on each side of the text inside the column, kept on narrow windows too.
pub const GUTTER: f32 = 16.0;
/// The column the list, the strips and the box share: the text and its two gutters.
pub const COLUMN: f32 = READING + 2.0 * GUTTER;
/// The narrowest a rail is drawn; with less room beside the column it folds away.
pub const RAIL_MIN: f32 = 240.0;
/// The widest a rail grows, however much room there is.
pub const RAIL_MAX: f32 = 300.0;
/// Between a rail and the column.
pub const RAIL_GAP: f32 = 16.0;
/// Between a rail and the edge of the list, which holds the scrollbar.
pub const RAIL_EDGE: f32 = 16.0;

/// Where things go across a width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Columns {
    pub width: f32,
    /// The reading column's width, gutters included.
    pub column: f32,
    /// The room on each side of the column.
    pub side: f32,
    /// Each rail's width, when both fit.
    pub rail: Option<f32>,
}

impl Columns {
    /// Where a rail starts from the left edge: the left one ends a gap before the column, the
    /// right one starts a gap after it.
    pub fn rail_x(&self, right: bool) -> Option<f32> {
        let rail = self.rail?;
        Some(match right {
            false => self.side - RAIL_GAP - rail,
            true => self.side + self.column + RAIL_GAP,
        })
    }
}

/// The column centred in `width`, never wider than [`COLUMN`], and a rail on each side when
/// there is room for [`RAIL_MIN`] beside it.
pub fn columns(width: f32) -> Columns {
    let width = width.max(0.0);
    let column = width.min(COLUMN);
    let side = (width - column) / 2.0;
    let room = (side - RAIL_GAP - RAIL_EDGE).min(RAIL_MAX);
    let rail = (room >= RAIL_MIN).then_some(room);
    Columns { width, column, side, rail }
}

/// A file the conversation edited or wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    /// As the tool call wrote it.
    pub path: String,
    pub added: usize,
    pub removed: usize,
    /// The last turn that changed it.
    pub turn: TurnId,
}

/// The files the loaded turns changed, each once with its counts added up, the most recently
/// changed first.
pub fn changed(turns: &[View]) -> Vec<Changed> {
    let mut found: Vec<Changed> = Vec::new();
    for view in turns.iter().rev() {
        for (_, preview) in &view.previews {
            let Preview::Diff { path, added, removed, .. } = preview else { continue };
            let key = same_path(path);
            match found.iter_mut().find(|c| same_path(&c.path) == key) {
                Some(seen) => {
                    seen.added += added;
                    seen.removed += removed;
                }
                None => found.push(Changed {
                    path: path.clone(),
                    added: *added,
                    removed: *removed,
                    turn: view.id,
                }),
            }
        }
    }
    found
}

/// A path compared with its separators made one kind, so `src\a.rs` and `src/a.rs` are one file.
fn same_path(path: &str) -> String {
    path.trim().replace('\\', "/")
}

/// One of his messages, as the outline lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub turn: TurnId,
    /// Its first line with words in it, cut to [`OUTLINE_CHARS`].
    pub said: String,
}

/// The most of a message's first line the outline shows.
pub const OUTLINE_CHARS: usize = 60;

/// His messages among the loaded turns, oldest first; what the harness wrote is left out.
pub fn outline(turns: &[View]) -> Vec<Entry> {
    turns
        .iter()
        .filter(|view| view.turn.speaker == Speaker::User && view.harness.is_none())
        .map(|view| {
            let line = view.turn.text.lines().map(str::trim).find(|l| !l.is_empty());
            Entry { turn: view.id, said: clip(line.unwrap_or("(sin texto)"), OUTLINE_CHARS) }
        })
        .collect()
}

/// The entry the reader is in: the last of his messages at or above the first turn in view, or
/// the first one when the view is above all of them.
pub fn current(entries: &[Entry], top: Option<TurnId>) -> Option<TurnId> {
    let top = top?;
    entries.iter().rev().find(|e| e.turn <= top).or(entries.first()).map(|e| e.turn)
}

fn clip(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_column_is_768_px_of_text_centred_and_fills_a_narrow_width() {
        let wide = columns(1500.0);
        assert_eq!(wide.column, 800.0, "768 of text and two gutters of 16");
        assert_eq!(wide.side, 350.0);
        let narrow = columns(600.0);
        assert_eq!((narrow.column, narrow.side, narrow.rail), (600.0, 0.0, None));
    }

    #[test]
    fn the_rails_need_240_px_beside_the_column_and_never_grow_past_300() {
        assert_eq!(columns(1500.0).rail, Some(RAIL_MAX));
        // 240 of rail, a gap and an edge on each side of the column.
        let least = COLUMN + 2.0 * (RAIL_MIN + RAIL_GAP + RAIL_EDGE);
        assert_eq!(columns(least).rail, Some(RAIL_MIN));
        assert_eq!(columns(least - 2.0).rail, None);
        let wide = columns(1500.0);
        assert_eq!(wide.rail_x(false), Some(350.0 - 16.0 - 300.0));
        assert_eq!(wide.rail_x(true), Some(350.0 + 800.0 + 16.0));
        assert_eq!(columns(900.0).rail_x(true), None);
    }

    #[test]
    fn the_current_entry_is_the_last_message_at_or_above_the_top_turn() {
        let entries = [Entry { turn: 3, said: "a".into() }, Entry { turn: 9, said: "b".into() }];
        assert_eq!(current(&entries, Some(10)), Some(9));
        assert_eq!(current(&entries, Some(9)), Some(9));
        assert_eq!(current(&entries, Some(5)), Some(3));
        assert_eq!(current(&entries, Some(1)), Some(3), "above all of them: the first");
        assert_eq!(current(&[], Some(1)), None);
        assert_eq!(current(&entries, None), None);
    }

    #[test]
    fn a_long_first_line_is_cut_on_a_character_boundary() {
        assert_eq!(clip("ñandú", 3), "ñan…");
        assert_eq!(clip("hola", 60), "hola");
    }
}
