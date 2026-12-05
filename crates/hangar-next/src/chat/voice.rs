//! Push-to-talk in chat mode through Claude Code's own voice dictation.
//!
//! Claude Code (with `/voice` in hold mode) records while Space is held, which it tells from
//! a fast, steady run of spaces on its input. The window's own key repeat is neither: it
//! arrives at the pace of the window's frames, and a gap of a few hundred milliseconds makes
//! Claude Code type the spaces or stop listening. So once Space has been down for
//! [`HOLD_AFTER_MS`], a [`Repeater`] thread sends the spaces at [`REPEAT_EVERY_MS`] until the
//! window sees Space go up. Meanwhile the input line is read back off the screen, and once the
//! text stops changing it moves into the box and the terminal's line is cleared, so "Enviar"
//! sends it once.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long Space must stay down to be a hold rather than a tap.
pub const HOLD_AFTER_MS: u64 = 250;
/// How often a held Space is sent: about a keyboard's own repeat rate.
pub const REPEAT_EVERY_MS: u64 = 30;
/// A hold whose release the window never saw ends after this long.
pub const MAX_HOLD_MS: u64 = 120_000;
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
    /// 1 while Space is down and may still be a tap, 2 once it is a hold.
    pub presses: u32,
    /// When Space went down.
    pub pressed_ms: u64,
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

/// Sends a held Space to the terminal at a steady pace from its own thread, so the window's
/// frames never space the presses out. Dropping it stops the spaces.
pub struct Repeater {
    stop: Arc<AtomicBool>,
}

impl Repeater {
    /// Sends one space now and, unless `every` is zero, one every `every` from a thread until
    /// dropped or [`MAX_HOLD_MS`] passes.
    pub fn start(send: impl Fn() + Send + 'static, every: Duration) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        send();
        if !every.is_zero() {
            let stopped = stop.clone();
            let started = Instant::now();
            let spawned =
                std::thread::Builder::new().name("hangar space hold".into()).spawn(move || {
                    let most = Duration::from_millis(MAX_HOLD_MS);
                    loop {
                        std::thread::sleep(every);
                        if stopped.load(Ordering::Acquire) || started.elapsed() > most {
                            break;
                        }
                        send();
                    }
                });
            if let Err(e) = spawned {
                eprintln!("hangar-next: no thread to hold Space: {e}");
            }
        }
        Repeater { stop }
    }
}

impl Drop for Repeater {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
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
    fn a_held_space_is_sent_at_a_steady_pace_until_let_go() {
        let sent = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = sent.clone();
        let every = Duration::from_millis(5);
        let repeater = Repeater::start(move || _ = count.fetch_add(1, Ordering::AcqRel), every);
        assert_eq!(sent.load(Ordering::Acquire), 1, "the first space goes at once");
        std::thread::sleep(Duration::from_millis(100));
        drop(repeater);
        let at_release = sent.load(Ordering::Acquire);
        assert!(at_release >= 5, "spaces kept coming while held: {at_release}");
        std::thread::sleep(Duration::from_millis(50));
        assert!(sent.load(Ordering::Acquire) <= at_release + 1, "and stop once let go");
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
