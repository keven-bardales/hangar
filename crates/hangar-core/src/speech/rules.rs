//! When the window speaks a turn: at once when its session is on screen, when the user opens
//! the session if it ended elsewhere, once, and never while a switch is off.

use std::collections::HashMap;

/// The last turn each session ended, as the daemon reports it, and which of them were heard.
#[derive(Clone, Debug, Default)]
pub struct Heard {
    /// The latest turn of each session: its id and whether it was heard or skipped.
    latest: HashMap<String, (String, bool)>,
    primed: bool,
}

impl Heard {
    /// Takes the sessions' latest turns and returns the one to speak now: the turn of the
    /// session on screen when it is new. A new turn of another session waits for its opening;
    /// one a switch silences counts as heard, so turning the voice on later does not bring
    /// back old turns. The first list only learns: what ended before the window opened is
    /// not news.
    pub fn observe<'a>(
        &mut self,
        turns: impl IntoIterator<Item = (&'a str, &'a str)>,
        on_screen: Option<&str>,
        allowed: impl Fn(&str) -> bool,
    ) -> Option<String> {
        let mut speak = None;
        for (session, turn) in turns {
            let known = self.latest.get(session).is_some_and(|(id, _)| id == turn);
            if known {
                continue;
            }
            let heard = !self.primed || !allowed(session) || {
                let here = on_screen == Some(session);
                if here {
                    speak = Some(session.to_string());
                }
                here
            };
            self.latest.insert(session.to_string(), (turn.to_string(), heard));
        }
        self.primed = true;
        speak
    }

    /// The user opened `session`: whether its latest turn is unheard and may be spoken now.
    /// Either way it is heard after this.
    pub fn open(&mut self, session: &str, allowed: bool) -> bool {
        match self.latest.get_mut(session) {
            Some((_, heard)) if !*heard => {
                *heard = true;
                allowed
            }
            _ => false,
        }
    }

    /// The id of the session's latest turn, heard or not.
    pub fn latest(&self, session: &str) -> Option<&str> {
        self.latest.get(session).map(|(id, _)| id.as_str())
    }

    /// Forgets sessions that are gone.
    pub fn retain(&mut self, alive: impl Fn(&str) -> bool) {
        self.latest.retain(|session, _| alive(session));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(_: &str) -> bool {
        true
    }

    #[test]
    fn a_turn_on_screen_speaks_at_once_and_only_once() {
        let mut heard = Heard::default();
        assert_eq!(heard.observe([("a", "t1"), ("b", "u1")], Some("a"), on), None, "first list");
        assert_eq!(heard.observe([("a", "t2"), ("b", "u1")], Some("a"), on).as_deref(), Some("a"));
        assert_eq!(heard.observe([("a", "t2"), ("b", "u1")], Some("a"), on), None, "a repeat");
        assert!(!heard.open("a", true), "it was heard");
    }

    #[test]
    fn a_turn_elsewhere_waits_for_its_session_to_open_and_only_the_latest_counts() {
        let mut heard = Heard::default();
        heard.observe([("b", "u0")], Some("a"), on);
        assert_eq!(heard.observe([("b", "u1")], Some("a"), on), None);
        assert_eq!(heard.observe([("b", "u2")], Some("a"), on), None);
        assert_eq!(heard.latest("b"), Some("u2"));
        assert!(heard.open("b", true), "opening b says its latest turn");
        assert!(!heard.open("b", true), "once");
        assert!(!heard.open("c", true), "a session with no turn says nothing");
    }

    #[test]
    fn a_switch_off_silences_without_leaving_a_backlog() {
        let mut heard = Heard::default();
        heard.observe([("a", "t0"), ("b", "u0")], Some("a"), on);
        let muted = |session: &str| session != "b";
        assert_eq!(heard.observe([("b", "u1")], Some("b"), muted), None, "b is muted");
        assert!(!heard.open("b", true), "a muted turn is not saved for later");
        heard.observe([("a", "t1")], Some("b"), on);
        assert!(!heard.open("a", false), "the switch went off before it opened");
        assert!(!heard.open("a", true));
        heard.retain(|s| s == "b");
        assert_eq!(heard.latest("a"), None);
    }
}
