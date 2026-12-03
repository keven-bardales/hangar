//! His earlier prompts, which Up in an empty box brings back as T3 Code's composer does, and
//! the steps that edit an earlier message through Claude Code's `/rewind`.

use hangar_chat::{Speaker, TurnId};

use super::Thread;

/// His messages, newest first, each once: what Up walks through.
pub fn prompts(thread: &Thread) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for view in thread.turns.iter().rev() {
        if view.turn.speaker != Speaker::User || view.harness.is_some() {
            continue;
        }
        let said = view.turn.text.trim();
        if !said.is_empty() && !out.iter().any(|s| s == said) {
            out.push(said.to_string());
        }
    }
    out
}

/// Where Up (`older`) or Down goes from `at` in a history of `len` prompts: `None` is the
/// empty box below the newest.
pub fn step(len: usize, at: Option<usize>, older: bool) -> Option<usize> {
    match (at, older) {
        (None, true) if len > 0 => Some(0),
        (None, _) => None,
        (Some(at), true) => Some((at + 1).min(len.saturating_sub(1))),
        (Some(0), false) => None,
        (Some(at), false) => Some(at - 1),
    }
}

/// The first line of a message as `/rewind`'s list shows it, short enough to find on screen.
pub fn rewind_label(said: &str) -> String {
    let first = said.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().trim();
    first.chars().take(40).collect()
}

/// The arrow presses that move `/rewind`'s pointer (the row with `❯`) to the row showing
/// `label`: negative is up. `None` when either row is not on screen.
pub fn rewind_moves(lines: &[String], label: &str) -> Option<i32> {
    if label.is_empty() {
        return None;
    }
    let pointer = lines.iter().rposition(|l| l.contains('❯'))?;
    let target = lines.iter().rposition(|l| l.contains(label))?;
    // Only rows that are items of the list count: blank rows between them are not stepped.
    let (from, to) = (pointer.min(target), pointer.max(target));
    let between = lines[from..to].iter().filter(|l| !l.trim().is_empty()).count() as i32;
    Some(if target < pointer { -between } else { between })
}

/// The turn of his that `/rewind` goes back to, kept while the box holds its edited words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewind {
    pub turn: TurnId,
    /// Its first line, as the list shows it.
    pub label: String,
    /// How many lines it had, which is what Claude Code puts back in its prompt to clear.
    pub lines: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_walks_back_through_his_prompts_and_down_comes_back_to_the_empty_box() {
        assert_eq!(step(3, None, true), Some(0));
        assert_eq!(step(3, Some(0), true), Some(1));
        assert_eq!(step(3, Some(2), true), Some(2), "the oldest stays");
        assert_eq!(step(3, Some(1), false), Some(0));
        assert_eq!(step(3, Some(0), false), None);
        assert_eq!(step(0, None, true), None);
    }

    #[test]
    fn rewind_counts_the_rows_from_its_pointer_to_the_message() {
        let screen: Vec<String> =
            ["Rewind", "  arreglá el filtro", "  corré los tests", "❯ (current)"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        assert_eq!(rewind_moves(&screen, "arreglá el filtro"), Some(-2));
        assert_eq!(rewind_moves(&screen, "nada"), None);
        assert_eq!(rewind_label("\n  hola mundo\nmás"), "hola mundo");
    }
}
