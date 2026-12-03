//! A spoken conversation with an agent: the note added to each message so the agent answers
//! one short step at a time, and the cue said while it works.

/// Added to every message said in a conversation, on the same line so it goes as one prompt to
/// any agent. Written in English because every agent reads it; the agent still answers in the
/// language the user spoke.
pub const NOTE: &str = "(Hangar voice conversation: answer as if speaking aloud. Give one \
     short step or idea, then ask one question that moves us forward. No lists, tables or code.)";

/// How long an agent works in silence before the first cue.
pub const CUE_AFTER_MS: u64 = 6_000;

/// How long between cues while it keeps working with nothing to say.
pub const CUE_EVERY_MS: u64 = 30_000;

/// What the user said, as sent to the agent.
pub fn message(said: &str) -> String {
    // A newline would press Enter mid-message in a terminal session.
    let said: String = said.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{said} {NOTE}")
}

/// A message without the note Hangar added, this one or the voice mode's
/// ([`super::script::NOTE`]), as the chat shows it.
pub fn strip(text: &str) -> &str {
    let text = text.trim_end();
    [NOTE, super::script::NOTE]
        .into_iter()
        .find_map(|note| text.strip_suffix(note))
        .map_or(text, str::trim_end)
}

/// The short line said while the agent works, in `language`.
pub fn cue(language: &str) -> &'static str {
    match language {
        "en" => "Still working on it.",
        "pt" => "Ainda estou trabalhando nisso.",
        "fr" => "J'y travaille encore.",
        "de" => "Ich arbeite noch daran.",
        "it" => "Ci sto ancora lavorando.",
        _ => "Sigo trabajando en eso.",
    }
}

/// When to say the cue: [`CUE_AFTER_MS`] into a silent stretch of work, then every
/// [`CUE_EVERY_MS`]; anything said in between restarts the wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cue {
    since: Option<u64>,
    last: Option<u64>,
}

impl Cue {
    /// Takes one reading; true when the cue is due now.
    pub fn tick(&mut self, working: bool, speaking: bool, now_ms: u64) -> bool {
        if !working {
            *self = Cue::default();
            return false;
        }
        let since = *self.since.get_or_insert(now_ms);
        if speaking {
            self.last = Some(now_ms);
            return false;
        }
        let (from, wait) = match self.last {
            None => (since, CUE_AFTER_MS),
            Some(last) => (last, CUE_EVERY_MS),
        };
        if now_ms.saturating_sub(from) >= wait {
            self.last = Some(now_ms);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_spoken_message_is_one_line() {
        let sent = super::message("arregla el test\ny despues\r\nabre el PR");
        assert!(!sent.contains(['\n', '\r']), "{sent}");
        assert!(sent.starts_with("arregla el test y despues abre el PR "), "{sent}");
    }

    use super::*;

    #[test]
    fn the_note_goes_out_with_the_message_and_the_chat_drops_it() {
        let sent = message("  ¿corre el build?\n");
        assert!(sent.starts_with("¿corre el build? (Hangar voice conversation"));
        assert!(!sent.contains('\n'), "one line, so it goes as one prompt");
        assert_eq!(strip(&sent), "¿corre el build?");
        assert_eq!(strip("sin nota"), "sin nota");
        let voiced = crate::speech::script::message("¿por qué falla?");
        assert_eq!(strip(&voiced), "¿por qué falla?", "the voice mode's note goes too");
    }

    #[test]
    fn the_cue_waits_for_a_silence_and_repeats_slowly() {
        let mut cue = Cue::default();
        assert!(!cue.tick(true, false, 0));
        assert!(!cue.tick(true, false, CUE_AFTER_MS - 1));
        assert!(cue.tick(true, false, CUE_AFTER_MS), "the first cue");
        assert!(!cue.tick(true, false, CUE_AFTER_MS + 1_000), "not again at once");
        assert!(cue.tick(true, false, CUE_AFTER_MS + CUE_EVERY_MS));
        assert!(!cue.tick(true, true, 100_000), "something said restarts the wait");
        assert!(!cue.tick(true, false, 100_000 + CUE_EVERY_MS - 1));
        assert!(!cue.tick(false, false, 200_000), "the turn ended");
        assert!(!cue.tick(true, false, 200_001), "a new stretch waits again");
        assert_eq!(super::cue("en"), "Still working on it.");
        assert_eq!(super::cue(""), "Sigo trabajando en eso.");
    }
}
