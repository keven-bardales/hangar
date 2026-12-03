use crate::config::state_dir;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The states a session can be in: the three Orca shows plus the one the user asked for.
///
/// `Working`, `NeedsYou` and `Done` are reported by the agent itself when the Claude Code hooks
/// of `docs/hooks.md` are installed, and inferred from screen activity otherwise. `Paused` is
/// only ever set by hand, so it wins over whatever the agent reports.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Working,
    NeedsYou,
    Done,
    Paused,
}

impl State {
    pub const ALL: [State; 4] = [State::NeedsYou, State::Working, State::Done, State::Paused];

    pub fn css_class(self) -> &'static str {
        match self {
            State::Working => "st-working",
            State::NeedsYou => "st-needs-you",
            State::Done => "st-done",
            State::Paused => "st-paused",
        }
    }

    /// The name shown in the interface, which is in Spanish.
    pub fn label(self) -> &'static str {
        match self {
            State::Working => "trabajando",
            State::NeedsYou => "te necesita",
            State::Done => "listo",
            State::Paused => "en pausa",
        }
    }

    /// The glyph on the card. Shape carries the state as well as colour, so the three that
    /// matter stay apart without relying on seeing the difference between green and amber.
    pub fn dot(self) -> &'static str {
        match self {
            State::Working => "●",
            State::NeedsYou => "◉",
            State::Done => "○",
            State::Paused => "⏸",
        }
    }

    /// The stable spelling used in the config file and in the hook status files.
    pub fn slug(self) -> &'static str {
        match self {
            State::Working => "working",
            State::NeedsYou => "needs-you",
            State::Done => "done",
            State::Paused => "paused",
        }
    }

    pub fn from_slug(text: &str) -> Option<State> {
        match text.trim().to_ascii_lowercase().replace([' ', '_'], "-").as_str() {
            "working" => Some(State::Working),
            "needs-you" => Some(State::NeedsYou),
            "done" => Some(State::Done),
            "paused" => Some(State::Paused),
            _ => None,
        }
    }
}

/// Hooks write one word per session here; the file name is the pane id.
pub fn status_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| state_dir().join("status"))
}

/// Reads what the agent last reported for a session, or `None` when no hook wrote anything.
///
/// `Paused` is deliberately not accepted from a hook: pausing is the user's decision, not the
/// agent's, so a file holding it is ignored rather than silently overriding him.
pub fn reported(id: &str) -> Option<State> {
    let text = fs::read_to_string(status_dir().join(id)).ok()?;
    match State::from_slug(&text) {
        Some(State::Paused) | None => None,
        Some(state) => Some(state),
    }
}

/// How long ago a hook last reported for a session, by its file's modification time.
pub fn reported_age_ms(id: &str) -> Option<u64> {
    let modified = fs::metadata(status_dir().join(id)).ok()?.modified().ok()?;
    Some(modified.elapsed().map(|d| d.as_millis() as u64).unwrap_or(0))
}

/// Writes a session's state, which is how `hangar status <state>` reports from inside a pane.
pub fn report(id: &str, state: State) -> std::io::Result<()> {
    let dir = status_dir();
    fs::create_dir_all(dir)?;
    fs::write(dir.join(id), state.slug())
}

pub fn clear(id: &str) {
    let _ = fs::remove_file(status_dir().join(id));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_spelling_a_hook_might_write() {
        assert_eq!(State::from_slug("working"), Some(State::Working));
        assert_eq!(State::from_slug(" NEEDS_YOU\n"), Some(State::NeedsYou));
        assert_eq!(State::from_slug("needs you"), Some(State::NeedsYou));
        assert_eq!(State::from_slug("done"), Some(State::Done));
        assert_eq!(State::from_slug("whatever"), None);
    }

    #[test]
    fn slugs_round_trip() {
        for state in State::ALL {
            assert_eq!(State::from_slug(state.slug()), Some(state));
        }
    }
}
