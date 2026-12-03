//! Push-to-talk in chat mode through Claude Code's own voice dictation.
//!
//! Claude Code (with `/voice` in hold mode) records while Space is held, which it tells from
//! the terminal's key repeat, and writes what it hears into its own input line. The chat box
//! forwards those spaces to the terminal, ends the hold when the window sees Space go up,
//! reads the input line back off the screen while he talks, and once the text stops changing moves it into the box and clears the terminal's
//! line, so "Enviar" sends it once.

/// The key going up ends a press; these waits only cover a release the window never saw,
/// such as one made after it lost the focus. They are long because a busy window delays the
/// key repeat, and taking a late repeat for a release used to cut the dictation off.
///
/// The wait after the first press; with no repeat or release inside it, it was a tap.
pub const FIRST_REPEAT_MS: u64 = 1_500;
/// The wait after a repeated press for the next one; past it the key was let go.
pub const NEXT_REPEAT_MS: u64 = 1_500;
/// How often the input line is read back while Claude Code transcribes.
pub const POLL_MS: u64 = 200;
/// How long the heard text has to stay the same before it is taken.
pub const SETTLED_MS: u64 = 1_200;
/// How long after letting go an empty line is waited on before giving up.
pub const EMPTY_GIVE_UP_MS: u64 = 8_000;
/// The longest a transcription is waited on.
pub const GIVE_UP_MS: u64 = 30_000;

/// A dictation in progress in one session's box.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Voice {
    /// Spaces sent to the terminal so far, the first press included.
    pub presses: u32,
    /// When the key was let go; `None` while it is held.
    pub released_ms: Option<u64>,
    /// What Claude Code's input line shows now.
    pub heard: String,
    /// When `heard` last changed.
    pub changed_ms: u64,
    /// The box held text, so the first press typed its space there at once, taken back
    /// if the press turns into a hold.
    pub typed_space: bool,
    /// The box's text right after the last press; text typed since means the next press
    /// is a new tap, not the key repeating.
    pub after: Option<String>,
}

/// What to do with a dictation after reading the screen again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Keep reading the screen.
    Wait,
    /// Take this text into the box and clear the terminal's line.
    Take(String),
    /// Nothing was heard: clear the terminal's line and say so.
    Nothing,
}

impl Voice {
    /// The wait for the next repeat after the latest press.
    pub fn release_wait(&self) -> u64 {
        if self.presses <= 1 { FIRST_REPEAT_MS } else { NEXT_REPEAT_MS }
    }

    /// The press was a tap, not a hold: no dictation started.
    pub fn was_tap(&self) -> bool {
        self.presses <= 1
    }

    /// Records what the screen shows now and says whether the dictation is done.
    pub fn read(&mut self, heard: Option<String>, now_ms: u64) -> Step {
        let heard = heard.unwrap_or_default();
        if heard != self.heard {
            self.heard = heard;
            self.changed_ms = now_ms;
        }
        let Some(released) = self.released_ms else { return Step::Wait };
        let since = now_ms.saturating_sub(released);
        let settled = now_ms.saturating_sub(self.changed_ms) >= SETTLED_MS;
        match (self.heard.is_empty(), settled) {
            (false, true) => Step::Take(self.heard.clone()),
            (true, _) if since >= EMPTY_GIVE_UP_MS => Step::Nothing,
            _ if since >= GIVE_UP_MS => match self.heard.is_empty() {
                true => Step::Nothing,
                false => Step::Take(self.heard.clone()),
            },
            _ => Step::Wait,
        }
    }
}

/// What goes into the box at the cursor for `heard`, after the character `before` it:
/// a space first when it would run into a word.
pub fn joined(before: Option<char>, heard: &str) -> String {
    match before {
        Some(c) if !c.is_whitespace() => format!(" {heard}"),
        _ => heard.to_string(),
    }
}

/// The text in Claude Code's input line: the lines between the last two horizontal rules,
/// without the prompt mark. `None` when the screen shows no input box.
pub fn input_line(lines: &[String]) -> Option<String> {
    let rules: Vec<usize> =
        lines.iter().enumerate().filter(|(_, l)| is_rule(l)).map(|(at, _)| at).collect();
    let (&bottom, rest) = rules.split_last()?;
    let &top = rest.last()?;
    let inside: Vec<String> = lines[top + 1..bottom]
        .iter()
        .map(|line| {
            let line = line.trim_matches(|c: char| c == '│' || c.is_whitespace());
            line.trim_start_matches(['❯', '>', '›']).trim().to_string()
        })
        .filter(|line| !line.is_empty())
        .collect();
    Some(inside.join(" "))
}

/// A line drawn as a rule: mostly `─`, maybe with box corners.
fn is_rule(line: &str) -> bool {
    let line = line.trim();
    let dashes = line.chars().filter(|c| *c == '─').count();
    dashes >= 10 && line.chars().all(|c| "─╭╮╰╯├┤ ".contains(c))
}

/// The keys that empty a line of `heard` in Claude Code's input: Ctrl+U per line, twice, so
/// a line break left behind goes too.
pub fn clear_keys(heard: &str) -> Vec<u8> {
    let lines = heard.lines().count().max(1);
    vec![0x15; lines * 2 + 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).collect()
    }

    #[test]
    fn the_input_line_is_read_between_the_last_two_rules() {
        let lines = screen(
            "● Listo.\n\n────────────────────────────\n> agregá el botón de\n  guardar\n────────────────────────────\n  ? for shortcuts",
        );
        assert_eq!(input_line(&lines).as_deref(), Some("agregá el botón de guardar"));
        let boxed =
            screen("╭────────────────────╮\n│ ❯ hola             │\n╰────────────────────╯");
        assert_eq!(input_line(&boxed).as_deref(), Some("hola"));
        let empty = screen("────────────────────────────\n❯ \n────────────────────────────");
        assert_eq!(input_line(&empty).as_deref(), Some(""));
        assert_eq!(input_line(&screen("Do you want to proceed?\n❯ 1. Yes")), None);
    }

    #[test]
    fn dictated_text_joins_what_is_typed_with_one_space() {
        assert_eq!(joined(None, "hola"), "hola");
        assert_eq!(joined(Some('a'), "hola"), " hola");
        assert_eq!(joined(Some(' '), "hola"), "hola");
        assert_eq!(joined(Some('\n'), "hola"), "hola");
    }

    #[test]
    fn a_single_press_is_a_tap_and_waits_longer_for_the_repeat() {
        let mut voice = Voice { presses: 1, ..Voice::default() };
        assert!(voice.was_tap());
        assert_eq!(voice.release_wait(), FIRST_REPEAT_MS);
        voice.presses = 5;
        assert!(!voice.was_tap());
        assert_eq!(voice.release_wait(), NEXT_REPEAT_MS);
    }

    #[test]
    fn a_busy_windows_late_repeat_is_not_taken_for_a_release() {
        // Windows repeats every 33 ms; a frame of a long conversation can take a few hundred.
        let held = Voice { presses: 9, ..Voice::default() };
        assert!(held.release_wait() >= 1_000, "{}", held.release_wait());
    }

    #[test]
    fn the_text_is_taken_once_it_stops_changing_after_release() {
        let mut voice = Voice { presses: 9, ..Voice::default() };
        assert_eq!(voice.read(Some("hola".into()), 100), Step::Wait, "still held");
        voice.released_ms = Some(500);
        assert_eq!(voice.read(Some("hola mundo".into()), 600), Step::Wait, "still changing");
        assert_eq!(voice.read(Some("hola mundo".into()), 1_000), Step::Wait);
        assert_eq!(voice.read(Some("hola mundo".into()), 1_800), Step::Take("hola mundo".into()));
    }

    #[test]
    fn nothing_heard_gives_up_after_a_while() {
        let mut voice = Voice { presses: 9, released_ms: Some(0), ..Voice::default() };
        assert_eq!(voice.read(Some(String::new()), 2_000), Step::Wait);
        assert_eq!(voice.read(None, EMPTY_GIVE_UP_MS), Step::Nothing);
    }

    #[test]
    fn clearing_covers_every_line() {
        assert_eq!(clear_keys("uno"), vec![0x15; 3]);
        assert_eq!(clear_keys("uno\ndos"), vec![0x15; 5]);
    }
}
