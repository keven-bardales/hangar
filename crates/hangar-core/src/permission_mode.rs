//! Claude Code's permission mode, read from the line under its box and changed the way a person
//! does: with Shift+Tab, looking at the line after each press.
//!
//! The names and the texts are the ones of <https://code.claude.com/docs/en/permission-modes>.

/// Each mode's name in Claude Code's settings, and what the line says while it is on.
const MODES: &[(&str, &str)] = &[
    ("default", "manual mode on"),
    ("acceptEdits", "accept edits on"),
    ("plan", "plan mode on"),
    ("auto", "auto mode on"),
    ("dontAsk", "don't ask on"),
    ("bypassPermissions", "bypass permissions on"),
];

/// How many lines from the bottom the mode's line may be: a status line can go under it.
const FOOT: usize = 8;

/// More presses than there are modes, so a whole turn is always seen.
const MAX_PRESSES: usize = 7;

/// How many looks a press gets to show, one per `pause`.
const LOOKS: usize = 20;

/// The mode the terminal says it is in; none while a question or a menu covers the line.
pub fn read(screen: &str) -> Option<&'static str> {
    let foot: Vec<String> = screen
        .lines()
        .rev()
        .filter(|line| !line.trim().is_empty())
        .take(FOOT)
        .map(|line| line.replace('’', "'"))
        .collect();
    let shown = foot.iter().find_map(|line| {
        let said = &line[line.find(['⏵', '⏸'])?..];
        MODES.iter().find(|(_, text)| said.contains(text)).map(|(name, _)| *name)
    });
    // Before Claude Code 2.1 the first mode had no words of its own.
    shown.or_else(|| foot.iter().any(|l| l.contains("? for shortcuts")).then_some("default"))
}

pub fn known(name: &str) -> bool {
    MODES.iter().any(|(mode, _)| *mode == name)
}

/// Why the mode did not change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stuck {
    /// The line is not on screen, so a press could answer something else.
    Hidden,
    /// Shift+Tab went all the way round without passing by the mode.
    NotOffered,
    /// The terminal did not take the key.
    Deaf,
}

/// Presses Shift+Tab until the terminal says `wanted`. It never presses without the line on
/// screen: on the question that approves a plan, the same key approves it.
pub fn switch(
    wanted: &str,
    look: impl Fn() -> Option<String>,
    press: impl Fn(),
    pause: impl Fn(),
) -> Result<(), Stuck> {
    let mode = || look().and_then(|screen| read(&screen));
    let first = mode().ok_or(Stuck::Hidden)?;
    let mut now = first;
    for _ in 0..MAX_PRESSES {
        if now == wanted {
            return Ok(());
        }
        press();
        let next = (0..LOOKS).find_map(|_| {
            pause();
            mode().filter(|seen| *seen != now)
        });
        now = next.ok_or_else(|| if mode().is_some() { Stuck::Deaf } else { Stuck::Hidden })?;
        if now == first {
            return Err(Stuck::NotOffered);
        }
    }
    Err(Stuck::NotOffered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn screen(foot: &str) -> String {
        format!("● Listo\n\n────\n❯ \n────\n  {foot}\n  Opus · 34%\n\n")
    }

    #[test]
    fn the_line_under_the_box_says_the_mode() {
        let modes = [
            ("⏸ manual mode on (shift+tab to cycle)", Some("default")),
            ("⏵⏵ accept edits on (shift+tab to cycle)", Some("acceptEdits")),
            ("⏸ plan mode on (shift+tab to cycle)", Some("plan")),
            ("⏵⏵ auto mode on (shift+tab to cycle)", Some("auto")),
            ("⏵⏵ don’t ask on (shift+tab to cycle)", Some("dontAsk")),
            ("⏵⏵ bypass permissions on (shift+tab to cycle)", Some("bypassPermissions")),
            ("? for shortcuts", Some("default")),
            ("? for shortcuts        ⏵⏵ bypass permissions on", Some("bypassPermissions")),
            ("Enter to select", None),
        ];
        for (foot, mode) in modes {
            assert_eq!(read(&screen(foot)), mode, "{foot}");
        }
    }

    #[test]
    fn what_a_conversation_says_of_a_mode_is_not_the_mode() {
        let said = "turned plan mode on\n".to_string() + &screen("Enter to select");
        assert_eq!(read(&said), None);
    }

    /// A terminal that goes round `modes`, and how many times it was pressed.
    fn turn(modes: &[&str], wanted: &str) -> (Result<(), Stuck>, usize) {
        let pressed = Cell::new(0);
        let look = || Some(screen(modes[pressed.get() % modes.len()]));
        let result = switch(wanted, look, || pressed.set(pressed.get() + 1), || {});
        (result, pressed.get())
    }

    #[test]
    fn it_presses_until_the_terminal_says_the_mode_and_no_more() {
        let modes = ["⏸ manual mode on", "⏵⏵ accept edits on", "⏸ plan mode on"];
        assert_eq!(turn(&modes, "plan"), (Ok(()), 2));
        assert_eq!(turn(&modes, "default"), (Ok(()), 0));
        assert_eq!(turn(&modes, "auto"), (Err(Stuck::NotOffered), 3));
    }

    #[test]
    fn it_never_presses_without_the_line_on_screen() {
        assert_eq!(turn(&["1. Yes, and auto-accept edits"], "plan"), (Err(Stuck::Hidden), 0));
        assert_eq!(turn(&["⏸ manual mode on", "a menu"], "plan"), (Err(Stuck::Hidden), 1));
        assert_eq!(turn(&["⏸ manual mode on"], "plan"), (Err(Stuck::Deaf), 1));
    }
}
