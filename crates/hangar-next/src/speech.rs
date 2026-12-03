//! Reading turns aloud in the window: which turn to say and when ([`hangar_core::speech::rules`]),
//! one utterance at a time, cut by the user's next move. The work runs on a thread through
//! [`hangar_core::speech::pipeline`]; this holds only what plays and the stop that silences it.

use hangar_core::speech::SpeechRecord;
use hangar_core::speech::cache;
use hangar_core::speech::pipeline::{self, Parts, Request};
use hangar_core::speech::play::{Stop, SystemPlayer};
use hangar_core::speech::provider::{self, Env};
use hangar_core::speech::rules::Heard;
use hangar_proto::{SessionDetail, TurnInfo};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// What plays now.
#[derive(Debug)]
pub struct Playing {
    pub session: String,
    /// [`cache::message_key`] of the message, so its replay button shows "Detener".
    pub message: String,
    pub stop: Arc<Stop>,
    /// Set by its thread when it ends.
    pub done: Arc<AtomicBool>,
}

/// The window's speech state.
#[derive(Debug, Default)]
pub struct Speech {
    heard: Heard,
    playing: Option<Playing>,
    /// The last failure of an utterance, for the window to show once.
    error: Arc<Mutex<Option<String>>>,
}

/// One utterance to start, which [`Speech::start`] turns into work for a thread.
#[derive(Clone, Debug)]
pub struct Say {
    pub session: String,
    pub message: String,
    pub asked: String,
}

impl Speech {
    /// Takes the daemon's details and returns the turn to say now, if any.
    pub fn observe(
        &mut self,
        details: &HashMap<String, SessionDetail>,
        on_screen: Option<&str>,
        record: &SpeechRecord,
    ) -> Option<Say> {
        let turns: Vec<(&str, &str)> = details
            .values()
            .filter_map(|d| d.turn.as_ref().map(|t| (d.session.as_str(), t.id.as_str())))
            .collect();
        let speak = self.heard.observe(turns, on_screen, |s| record.speaks_for(s));
        self.heard.retain(|s| details.contains_key(s));
        speak.and_then(|session| say(details, &session))
    }

    /// The user opened `session`: its latest unheard turn, when it may be said.
    pub fn opened(
        &mut self,
        session: &str,
        details: &HashMap<String, SessionDetail>,
        record: &SpeechRecord,
    ) -> Option<Say> {
        self.heard
            .open(session, record.speaks_for(session))
            .then(|| say(details, session))
            .flatten()
    }

    /// What plays now, if it has not ended.
    pub fn playing(&self) -> Option<&Playing> {
        self.playing.as_ref().filter(|p| !p.done.load(Ordering::Acquire))
    }

    /// The last failure, once.
    pub fn take_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|mut e| e.take())
    }

    /// Silences what plays.
    pub fn stop(&mut self) {
        if let Some(playing) = self.playing.take() {
            playing.stop.stop();
        }
    }

    /// Silences what plays when it belongs to `session`.
    pub fn stop_session(&mut self, session: &str) {
        if self.playing().is_some_and(|p| p.session == session) {
            self.stop();
        }
    }

    /// Silences what plays unless it belongs to `session`, the one just opened.
    pub fn stop_other_than(&mut self, session: &str) {
        if self.playing().is_some_and(|p| p.session != session) {
            self.stop();
        }
    }

    /// Whether `message` is the one playing.
    pub fn plays(&self, message: &str) -> bool {
        self.playing().is_some_and(|p| p.message == cache::message_key(message))
    }

    /// Starts `say` in place of what plays, on a thread of its own when `spawn`; tests pass
    /// `false` and play nothing.
    pub fn start(&mut self, say: Say, record: &SpeechRecord, profile: Option<&Path>, spawn: bool) {
        self.stop();
        let stop = Arc::new(Stop::default());
        let done = Arc::new(AtomicBool::new(false));
        self.playing = Some(Playing {
            session: say.session.clone(),
            message: cache::message_key(&say.message),
            stop: stop.clone(),
            done: done.clone(),
        });
        if !spawn {
            return;
        }
        let roots = hangar_core::config::roots(profile);
        let request = Request {
            message: say.message,
            asked: say.asked,
            record: record.clone(),
            cache_dir: cache::dir_in(&roots.state),
            as_is: false,
        };
        let env = Env { config_dir: roots.config, scratch: scratch_dir(&roots.state) };
        let error = self.error.clone();
        let spawned =
            std::thread::Builder::new().name("hangar-next speech".into()).spawn(move || {
                let voice = provider::voice(&request.record, &env);
                let summarizer = provider::summarizer(&request.record, &env);
                let parts = Parts {
                    voice: voice.as_ref(),
                    summarizer: summarizer.as_ref(),
                    player: &SystemPlayer,
                };
                let outcome = pipeline::run(&request, &parts, &stop);
                done.store(true, Ordering::Release);
                if let Err(e) = outcome
                    && !stop.stopped()
                {
                    eprintln!("hangar: speech: {e:#}");
                    if let Ok(mut slot) = error.lock() {
                        *slot = Some(format!("No pude leer la respuesta en voz alta: {e:#}"));
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("hangar: speech: could not start: {e}");
            self.playing = None;
        }
    }
}

fn scratch_dir(state: &Path) -> PathBuf {
    state.join("speech-scratch")
}

fn say(details: &HashMap<String, SessionDetail>, session: &str) -> Option<Say> {
    let turn: &TurnInfo = details.get(session)?.turn.as_ref()?;
    Some(Say { session: session.into(), message: turn.text.clone(), asked: turn.asked.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details(turns: &[(&str, &str)]) -> HashMap<String, SessionDetail> {
        turns
            .iter()
            .map(|(session, id)| {
                let turn = TurnInfo {
                    id: (*id).into(),
                    text: format!("dijo {id}"),
                    ..TurnInfo::default()
                };
                (
                    (*session).into(),
                    SessionDetail {
                        session: (*session).into(),
                        turn: Some(turn),
                        ..Default::default()
                    },
                )
            })
            .collect()
    }

    #[test]
    fn a_turn_on_screen_is_said_and_one_elsewhere_when_its_session_opens() {
        let on = SpeechRecord { enabled: true, ..SpeechRecord::default() };
        let mut speech = Speech::default();
        assert!(speech.observe(&details(&[("a", "1"), ("b", "1")]), Some("a"), &on).is_none());
        let said = speech.observe(&details(&[("a", "2"), ("b", "1")]), Some("a"), &on).unwrap();
        assert_eq!((said.session.as_str(), said.message.as_str()), ("a", "dijo 2"));
        let now = details(&[("a", "2"), ("b", "2")]);
        assert!(speech.observe(&now, Some("a"), &on).is_none());
        assert_eq!(speech.opened("b", &now, &on).unwrap().message, "dijo 2");
        assert!(speech.opened("b", &now, &on).is_none(), "once");
        let off = SpeechRecord::default();
        assert!(speech.observe(&details(&[("a", "3"), ("b", "2")]), Some("a"), &off).is_none());
    }

    #[test]
    fn a_new_utterance_or_a_stop_silences_the_one_playing() {
        let mut speech = Speech::default();
        let record = SpeechRecord::default();
        let say =
            |s: &str| Say { session: s.into(), message: format!("m {s}"), asked: String::new() };
        speech.start(say("a"), &record, None, false);
        let first = speech.playing().unwrap().stop.clone();
        assert!(speech.plays("m a") && !speech.plays("m b"));
        speech.start(say("b"), &record, None, false);
        assert!(first.stopped(), "the new one cut the old one");
        speech.stop_other_than("b");
        assert!(speech.playing().is_some(), "opening its own session keeps it");
        speech.stop_other_than("c");
        assert!(speech.playing().is_none(), "opening another session cuts it");
        speech.start(say("a"), &record, None, false);
        speech.playing.as_ref().unwrap().done.store(true, Ordering::Release);
        assert!(speech.playing().is_none(), "an ended one is not playing");
    }
}
