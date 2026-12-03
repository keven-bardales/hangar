//! When an agent's turn ends and what it said, for any agent.
//!
//! The daemon already settles each session's state (`pane::decide`). A turn ends when that
//! state leaves *trabajando*. Claude Code's text then comes from its transcript, which the
//! daemon reads for the card's footer; any other agent's comes from its screen, once the
//! screen stayed still for [`crate::control::QUIET_READY_MS`], the same wait that calls such
//! an agent ready for a first message.

use crate::status::State;

/// The most characters of a turn's text the daemon sends to its windows. A summary needs the
/// gist; a whole log pasted into a reply would only make every session list heavier.
pub const TEXT_MAX: usize = 6_000;

/// Where a session's turn text comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Claude Code's transcript: its last reply.
    Transcript,
    /// The terminal's screen, for every other agent.
    Screen,
}

/// Whether going from `before` to `after` ends a turn of an agent read from `source`.
///
/// Claude Code reports a finished turn as *listo* (its `Stop` hook); its *te necesita* is a
/// permission or a question in the middle of the turn, which the reply that follows answers.
/// Another agent's state is guessed from its screen, where a bell at the end is *te necesita*.
pub fn ends(source: Source, before: Option<State>, after: State) -> bool {
    if before != Some(State::Working) {
        return false;
    }
    match source {
        Source::Transcript => after == State::Done,
        Source::Screen => matches!(after, State::Done | State::NeedsYou),
    }
}

/// A turn that ended and has not been published yet, because its text is not ready.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Watch {
    /// When the turn ended, in milliseconds since the epoch.
    ended_ms: Option<u64>,
}

impl Watch {
    /// Follows one reading of the session's state. A turn that ends starts the wait; going
    /// back to work or being paused drops it, because that turn is no longer the last one.
    pub fn observe(&mut self, source: Source, before: Option<State>, after: State, now_ms: u64) {
        if ends(source, before, after) {
            self.ended_ms = Some(now_ms);
        } else if matches!(after, State::Working | State::Paused) {
            self.ended_ms = None;
        }
    }

    /// When the waiting turn ended, if one waits.
    pub fn ended(&self) -> Option<u64> {
        self.ended_ms
    }

    /// Whether a screen read turn has had its quiet: [`crate::control::QUIET_READY_MS`] with
    /// no output since it ended. A transcript turn is ready once its reply is read.
    pub fn screen_ready(&self, quiet_for_ms: u64) -> bool {
        self.ended_ms.is_some() && quiet_for_ms >= crate::control::QUIET_READY_MS
    }

    /// Ends the wait and returns when the turn ended.
    pub fn take(&mut self) -> Option<u64> {
        self.ended_ms.take()
    }
}

/// What the user typed into a terminal, kept line by line so the last line sent is known.
/// It is the request a screen read turn answered, and where that turn's text starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    line: String,
    /// The last line sent with Enter.
    pub last: String,
    escape: Escape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Escape {
    #[default]
    None,
    /// After ESC.
    Start,
    /// Inside `ESC [ ...`, up to its final byte.
    Csi,
    /// After `ESC O`, one more byte.
    Ss3,
}

/// The longest line kept: a paste of a whole file is not a request to quote back.
const TYPED_MAX: usize = 2_000;

impl Typed {
    /// Takes the bytes a client typed. Escape sequences (arrows, bracketed paste marks) are
    /// skipped, backspace and Ctrl+U edit the line, and Enter sends it.
    pub fn feed(&mut self, bytes: &[u8]) {
        for c in String::from_utf8_lossy(bytes).chars() {
            match (self.escape, c) {
                (Escape::Start, '[') => self.escape = Escape::Csi,
                (Escape::Start, 'O') => self.escape = Escape::Ss3,
                (Escape::Start, _) | (Escape::Ss3, _) => self.escape = Escape::None,
                (Escape::Csi, c) if ('\u{40}'..='\u{7e}').contains(&c) => {
                    self.escape = Escape::None
                }
                (Escape::Csi, _) => {}
                (Escape::None, '\u{1b}') => self.escape = Escape::Start,
                (Escape::None, '\r' | '\n') => {
                    let line = std::mem::take(&mut self.line);
                    if !line.trim().is_empty() {
                        self.last = line.trim().to_string();
                    }
                }
                (Escape::None, '\u{7f}' | '\u{8}') => {
                    self.line.pop();
                }
                (Escape::None, '\u{15}') => self.line.clear(),
                (Escape::None, c) if c.is_control() && c != '\t' => {}
                (Escape::None, c) => {
                    if self.line.chars().count() < TYPED_MAX {
                        self.line.push(c);
                    }
                }
            }
        }
    }
}

/// What an agent said on its screen since the user's last line: the screen's lines after the
/// last one that shows `asked`, or the whole screen when it is gone, without the frames and
/// prompt rows around the agent's words, the agent's input row at the bottom included.
pub fn screen_reply(screen: &str, asked: &str) -> String {
    let lines: Vec<&str> = screen.lines().collect();
    let needle: String = asked.trim().chars().take(40).collect();
    let start = match needle.is_empty() {
        true => 0,
        false => lines.iter().rposition(|line| line.contains(&needle)).map_or(0, |at| at + 1),
    };
    // A voice note sent with the request wraps over more rows than the request's own.
    let start = [super::conversation::NOTE, super::script::NOTE]
        .into_iter()
        .map(|note| {
            let tail = &note[note.len() - 16..];
            lines.iter().rposition(|line| line.contains(tail)).map_or(0, |at| at + 1)
        })
        .fold(start, usize::max);
    let mut said = crate::context::said(&lines[start..].join("\n"));
    // The row the agent waits for the next message on is its input, not what it said.
    while said.last().is_some_and(|line| is_input_row(line)) {
        said.pop();
    }
    clip(&said.join("\n"))
}

/// The last reply of a transcript's turns, for reading aloud: its timestamp, which names the
/// turn, its text and the user's message before it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub at: String,
    pub text: String,
    pub asked: String,
}

/// The agent's last reply with words in it among `turns`, and what it answered.
pub fn transcript_reply(turns: &[crate::chat::Turn]) -> Option<Reply> {
    use crate::chat::Speaker;
    let at =
        turns.iter().rposition(|t| t.speaker == Speaker::Agent && !t.text.trim().is_empty())?;
    let asked = turns[..at].iter().rev().find(|t| t.speaker == Speaker::User);
    Some(Reply {
        at: turns[at].at.clone(),
        text: clip(turns[at].text.trim()),
        asked: asked.map(|t| clip(t.text.trim())).unwrap_or_default(),
    })
}

fn is_input_row(line: &str) -> bool {
    matches!(line.trim(), ">" | "❯" | "›")
}

/// `text` cut to [`TEXT_MAX`] characters, at a character boundary. A spoken script at its end
/// ([`super::script`]) is kept whole after the cut, up to [`SCRIPT_MAX`] more characters, since
/// it is what will be said.
pub fn clip(text: &str) -> String {
    if let Some((rest, fence)) = super::script::split(text)
        && fence.chars().count() <= SCRIPT_MAX
        && text.chars().count() > TEXT_MAX
    {
        return format!("{}\n\n{}", cut(rest.trim_end()), fence.trim_end());
    }
    cut(text)
}

/// The most characters of a spoken script kept past [`TEXT_MAX`].
pub const SCRIPT_MAX: usize = 12_000;

fn cut(text: &str) -> String {
    match text.char_indices().nth(TEXT_MAX) {
        Some((at, _)) => text[..at].to_string(),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claude_turn_ends_on_listo_and_another_agents_also_on_a_bell() {
        let working = Some(State::Working);
        assert!(ends(Source::Transcript, working, State::Done));
        assert!(!ends(Source::Transcript, working, State::NeedsYou), "a permission mid-turn");
        assert!(ends(Source::Screen, working, State::NeedsYou));
        assert!(ends(Source::Screen, working, State::Done));
        assert!(!ends(Source::Screen, Some(State::Done), State::Done), "no change");
        assert!(!ends(Source::Screen, None, State::Done), "the first reading is not a turn");
        assert!(!ends(Source::Transcript, Some(State::NeedsYou), State::Done));
    }

    #[test]
    fn the_wait_starts_at_the_end_and_drops_when_work_starts_again() {
        let mut watch = Watch::default();
        watch.observe(Source::Screen, Some(State::Working), State::Done, 100);
        assert_eq!(watch.ended(), Some(100));
        assert!(!watch.screen_ready(500), "the screen has not been quiet long enough");
        assert!(watch.screen_ready(crate::control::QUIET_READY_MS));
        watch.observe(Source::Screen, Some(State::Done), State::Done, 200);
        assert_eq!(watch.ended(), Some(100), "a repeat of the same state keeps the wait");
        watch.observe(Source::Screen, Some(State::Done), State::Working, 300);
        assert_eq!(watch.ended(), None, "it went back to work before its quiet");
        watch.observe(Source::Transcript, Some(State::Working), State::Done, 400);
        assert_eq!(watch.take(), Some(400));
        assert_eq!(watch.ended(), None);
    }

    #[test]
    fn typing_keeps_the_last_line_sent_without_its_edits_and_escapes() {
        let mut typed = Typed::default();
        typed.feed(b"arregla el tesx\x7ft\r");
        assert_eq!(typed.last, "arregla el test");
        typed.feed(b"\x1b[A\x1b[200~pegado\x1b[201~ y escrito");
        assert_eq!(typed.last, "arregla el test", "nothing sent yet");
        typed.feed(b"\r");
        assert_eq!(typed.last, "pegado y escrito");
        typed.feed(b"borrado\x15otra\x1bOA cosa\n");
        assert_eq!(typed.last, "otra cosa");
        typed.feed("¿qué pasó?\r".as_bytes());
        assert_eq!(typed.last, "¿qué pasó?");
        typed.feed(b"   \r");
        assert_eq!(typed.last, "¿qué pasó?", "an empty Enter is not a request");
    }

    #[test]
    fn the_screen_reply_starts_after_the_request_and_drops_the_frame() {
        let screen = "old output\n> fix the build\n╭────────╮\n│ I fixed the build. │\n\
                      │ Tests pass. │\n╰────────╯\n>\n? for shortcuts\n";
        assert_eq!(screen_reply(screen, "fix the build"), "I fixed the build.\nTests pass.");
        assert_eq!(
            screen_reply("first\nsecond\n", "not on screen"),
            "first\nsecond",
            "a request scrolled away leaves the whole screen"
        );
        assert_eq!(screen_reply("a\nb", ""), "a\nb");
        let note = crate::speech::script::NOTE;
        let (head, tail) = note.split_at(note.len() / 2);
        let wrapped = format!("> ¿y el build? {head}\n{tail}\nYa pasa.\n>");
        assert_eq!(screen_reply(&wrapped, "¿y el build?"), "Ya pasa.", "the note is not the reply");
    }

    #[test]
    fn a_long_text_is_clipped_at_a_character() {
        let long = "ñ".repeat(TEXT_MAX + 5);
        assert_eq!(clip(&long).chars().count(), TEXT_MAX);
        assert_eq!(clip("corto"), "corto");
        let script = "```hangar\n{\"type\":\"voice\",\"say\":\"Te cuento.\"}\n```";
        let scripted = format!("{}\n\n{script}", "x".repeat(TEXT_MAX + 50));
        let clipped = clip(&scripted);
        assert!(clipped.ends_with(script), "the script survives the cut");
        assert_eq!(crate::speech::script::find(&clipped).unwrap().text(), "Te cuento.");
        assert_eq!(clip(&format!("hola\n{script}")), format!("hola\n{script}"), "short stays");
    }

    #[test]
    fn the_transcript_reply_is_the_last_agent_text_and_the_question_before_it() {
        use crate::chat::{Speaker, Turn};
        let turn = |speaker, at: &str, text: &str| Turn {
            speaker,
            at: at.into(),
            text: text.into(),
            steps: Vec::new(),
        };
        let turns = vec![
            turn(Speaker::User, "t1", "¿Corre el build?"),
            turn(Speaker::Agent, "t2", "Sí, corre."),
            turn(Speaker::Agent, "t3", "  "),
        ];
        let reply = transcript_reply(&turns).unwrap();
        assert_eq!((reply.at.as_str(), reply.text.as_str()), ("t2", "Sí, corre."));
        assert_eq!(reply.asked, "¿Corre el build?");
        assert_eq!(transcript_reply(&turns[..1]), None);
    }
}
