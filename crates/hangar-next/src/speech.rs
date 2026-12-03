//! Reading turns aloud and talking with an agent, in the window. Which turn to say and when
//! comes from [`hangar_core::speech::rules`]; what is said runs on a thread of its own through
//! [`hangar_core::speech::pipeline`], a queue that a cut empties; listening runs on another
//! through [`hangar_core::speech::listen`]. This holds what plays, what listens, and the
//! sessions in a spoken conversation.

use hangar_core::speech::SpeechRecord;
use hangar_core::speech::cache;
use hangar_core::speech::conversation::Cue;
use hangar_core::speech::listen::{self, Turn};
use hangar_core::speech::pipeline::{self, Parts, Request};
use hangar_core::speech::play::{Stop, SystemPlayer};
use hangar_core::speech::provider::{self, Env};
use hangar_core::speech::rules::Heard;
use hangar_core::speech::script;
use hangar_proto::{SessionDetail, TurnInfo};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Whether the speakers and the microphone may be used. Never in tests: a test that played
/// or listened would make sound on the machine running it.
pub fn may_use_audio() -> bool {
    !cfg!(test)
}

/// What plays now, as the listening thread sees it: its stop and whether it ended.
pub type NowPlaying = Arc<Mutex<Option<(Arc<Stop>, Arc<AtomicBool>)>>>;

/// What plays now, and what waits behind it.
#[derive(Debug)]
pub struct Playing {
    pub session: String,
    /// [`cache::message_key`] of the message playing, so its replay button shows "Detener".
    pub message: Arc<Mutex<String>>,
    /// Messages of the same session said after this one, in order.
    pub queue: Arc<Mutex<VecDeque<Say>>>,
    pub stop: Arc<Stop>,
    /// Set by its thread when the queue ran out.
    pub done: Arc<AtomicBool>,
    /// What the message playing shows as it talks, when its script has visuals.
    pub showing: Arc<Mutex<Showing>>,
}

/// The presentation of a message whose agent wrote a script with visuals
/// ([`hangar_core::speech::script`]): each segment's words and the `hangar` block shown
/// while they are said, and the segment playing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Showing {
    pub segments: Vec<script::Segment>,
    pub at: usize,
}

impl Showing {
    /// The presentation of `message`: its script's segments when any shows something.
    pub fn of(message: &str) -> Showing {
        let segments = script::find(message)
            .filter(script::Script::has_visuals)
            .map(|s| s.segments)
            .unwrap_or_default();
        Showing { segments, at: 0 }
    }

    /// The segment on screen now.
    pub fn current(&self) -> Option<&script::Segment> {
        self.segments.get(self.at.min(self.segments.len().saturating_sub(1)))
    }
}

/// What the microphone listens for now.
#[derive(Debug)]
pub struct Listening {
    pub session: String,
    pub seq: u64,
    /// Held with F8: it ends when the key goes up, not on a silence.
    pub held: bool,
    pub stop: Arc<Stop>,
}

/// A session in a spoken conversation.
#[derive(Debug, Default)]
pub struct Conversing {
    /// Messages of the agent already said or there before the conversation started, by
    /// [`cache::message_key`], so each one is said once.
    pub said: HashSet<String>,
    /// The language the user last spoke.
    pub language: String,
    pub cue: Cue,
    /// Whether the conversation's messages were read once, so what was there before is
    /// marked said and only what comes after is spoken.
    pub primed: bool,
}

/// The window's speech state.
#[derive(Debug, Default)]
pub struct Speech {
    heard: Heard,
    playing: Option<Playing>,
    pub listening: Option<Listening>,
    listen_seq: u64,
    pub conversing: HashMap<String, Conversing>,
    /// What plays, for the listening thread: a voice that starts cuts it.
    now: NowPlaying,
    /// The last failure of an utterance, for the window to show once.
    error: Arc<Mutex<Option<String>>>,
}

/// One utterance, which [`Speech::start`] turns into work for a thread.
#[derive(Clone, Debug, Default)]
pub struct Say {
    pub session: String,
    pub message: String,
    pub asked: String,
    /// Read as written, summarizing only a long one: replies in a conversation and the cue.
    pub as_is: bool,
    /// The language the user spoke in, when known: a conversation's.
    pub language: String,
}

impl Speech {
    /// Whether turns of `session` may be said: the switches, or a conversation with it.
    fn allowed(&self, record: &SpeechRecord, session: &str) -> bool {
        record.speaks_for(session) || self.conversing.contains_key(session)
    }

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
        let allowed: HashSet<String> =
            details.keys().filter(|s| self.allowed(record, s)).cloned().collect();
        let speak = self.heard.observe(turns, on_screen, |s| allowed.contains(s));
        self.heard.retain(|s| details.contains_key(s));
        self.conversing.retain(|s, _| details.contains_key(s));
        let say = speak.and_then(|session| say(details, &session))?;
        self.fresh(say)
    }

    /// The user opened `session`: its latest unheard turn, when it may be said.
    pub fn opened(
        &mut self,
        session: &str,
        details: &HashMap<String, SessionDetail>,
        record: &SpeechRecord,
    ) -> Option<Say> {
        let allowed = self.allowed(record, session);
        let say = self.heard.open(session, allowed).then(|| say(details, session)).flatten()?;
        self.fresh(say)
    }

    /// `say`, unless a conversation already said that message as it arrived.
    fn fresh(&mut self, mut say: Say) -> Option<Say> {
        let Some(talk) = self.conversing.get_mut(&say.session) else { return Some(say) };
        say.as_is = true;
        talk.said.insert(cache::message_key(&say.message)).then_some(say)
    }

    /// What plays now, if it has not ended.
    pub fn playing(&self) -> Option<&Playing> {
        self.playing.as_ref().filter(|p| !p.done.load(Ordering::Acquire))
    }

    /// The last failure, once.
    pub fn take_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|mut e| e.take())
    }

    /// Silences what plays and drops what waits behind it.
    pub fn stop(&mut self) {
        if let Some(playing) = self.playing.take() {
            if let Ok(mut queue) = playing.queue.lock() {
                queue.clear();
            }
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

    /// What the message playing in `session` shows now, when it has a presentation.
    pub fn showing(&self, session: &str) -> Option<Showing> {
        let playing = self.playing().filter(|p| p.session == session)?;
        let showing = playing.showing.lock().ok()?.clone();
        (!showing.segments.is_empty()).then_some(showing)
    }

    /// Whether `message` is the one playing.
    pub fn plays(&self, message: &str) -> bool {
        let key = cache::message_key(message);
        self.playing().is_some_and(|p| p.message.lock().is_ok_and(|m| *m == key))
    }

    /// Says `say` after what its session is saying now, or at once when nothing of that
    /// session plays: an agent's messages in a conversation are said in the order they come.
    pub fn enqueue(
        &mut self,
        say: Say,
        record: &SpeechRecord,
        profile: Option<&Path>,
        spawn: bool,
    ) {
        if let Some(playing) = self.playing()
            && playing.session == say.session
            && let Ok(mut queue) = playing.queue.lock()
        {
            queue.push_back(say);
            return;
        }
        self.start(say, record, profile, spawn);
    }

    /// Starts `say` in place of what plays, on a thread of its own when `spawn`; tests pass
    /// `false` and play nothing.
    pub fn start(&mut self, say: Say, record: &SpeechRecord, profile: Option<&Path>, spawn: bool) {
        self.stop();
        let stop = Arc::new(Stop::default());
        let done = Arc::new(AtomicBool::new(false));
        let message = Arc::new(Mutex::new(cache::message_key(&say.message)));
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let showing = Arc::new(Mutex::new(Showing::of(&say.message)));
        self.playing = Some(Playing {
            session: say.session.clone(),
            message: message.clone(),
            queue: queue.clone(),
            stop: stop.clone(),
            done: done.clone(),
            showing: showing.clone(),
        });
        if let Ok(mut now) = self.now.lock() {
            *now = Some((stop.clone(), done.clone()));
        }
        if !spawn {
            return;
        }
        let roots = hangar_core::config::roots(profile);
        let cache_dir = cache::dir_in(&roots.state);
        let env = Env { config_dir: roots.config, scratch: scratch_dir(&roots.state) };
        let record = record.clone();
        let error = self.error.clone();
        let spawned =
            std::thread::Builder::new().name("hangar-next speech".into()).spawn(move || {
                let voice = provider::voice(&record, &env);
                let summarizer = provider::summarizer(&record, &env);
                let segment = |at: usize| {
                    if let Ok(mut showing) = showing.lock() {
                        showing.at = at;
                    }
                };
                let parts = Parts {
                    voice: voice.as_ref(),
                    summarizer: summarizer.as_ref(),
                    player: &SystemPlayer,
                    segment: &segment,
                };
                let mut next = Some(say);
                let mut first = true;
                while let Some(say) = next.take() {
                    if let Ok(mut playing) = message.lock() {
                        *playing = cache::message_key(&say.message);
                    }
                    if !std::mem::replace(&mut first, false)
                        && let Ok(mut shown) = showing.lock()
                    {
                        *shown = Showing::of(&say.message);
                    }
                    let request = Request {
                        message: say.message,
                        asked: say.asked,
                        record: record.clone(),
                        cache_dir: cache_dir.clone(),
                        as_is: say.as_is,
                        language: say.language,
                    };
                    if let Err(e) = pipeline::run(&request, &parts, &stop)
                        && !stop.stopped()
                    {
                        eprintln!("hangar: speech: {e:#}");
                        if let Ok(mut slot) = error.lock() {
                            *slot = Some(format!("No pude leer la respuesta en voz alta: {e:#}"));
                        }
                    }
                    if stop.stopped() {
                        break;
                    }
                    next = queue.lock().ok().and_then(|mut q| q.pop_front());
                }
                done.store(true, Ordering::Release);
            });
        if let Err(e) = spawned {
            eprintln!("hangar: speech: could not start: {e}");
            self.playing = None;
        }
    }

    /// Starts a spoken conversation with `session`; what its agent said before is not read.
    pub fn converse(
        &mut self,
        session: &str,
        said_before: impl IntoIterator<Item = String>,
        primed: bool,
    ) {
        let said = said_before.into_iter().map(|m| cache::message_key(&m)).collect();
        let talk = Conversing { said, primed, ..Conversing::default() };
        self.conversing.insert(session.into(), talk);
    }

    /// The messages a conversation's chat holds now: the ones to say, in order. The first
    /// time, before the chat had loaded, they are all marked said and none is returned.
    pub fn arrivals(&mut self, session: &str, messages: Vec<String>) -> Vec<String> {
        let Some(talk) = self.conversing.get_mut(session) else { return Vec::new() };
        let primed = std::mem::replace(&mut talk.primed, true);
        messages.into_iter().filter(|m| talk.said.insert(cache::message_key(m)) && primed).collect()
    }

    /// Ends the conversation with `session`, its listening and its speech.
    pub fn end_conversation(&mut self, session: &str) {
        self.conversing.remove(session);
        self.stop_listening_to(session);
        self.stop_session(session);
    }

    /// Marks a new listening for `session` and returns it, for [`hear`] to run.
    pub fn listen(&mut self, session: &str, held: bool) -> &Listening {
        if let Some(old) = self.listening.take() {
            old.stop.stop();
        }
        self.listen_seq += 1;
        self.listening.insert(Listening {
            session: session.into(),
            seq: self.listen_seq,
            held,
            stop: Arc::new(Stop::default()),
        })
    }

    /// Ends the listening of `session`: a held one keeps what was said, any other drops it.
    pub fn stop_listening_to(&mut self, session: &str) {
        if self.listening.as_ref().is_some_and(|l| l.session == session)
            && let Some(listening) = self.listening.take()
        {
            listening.stop.stop();
        }
    }

    /// F8 went up: a held listening of `session` ends and its words are made.
    pub fn release(&self, session: &str) {
        if let Some(listening) = &self.listening
            && listening.held
            && listening.session == session
        {
            listening.stop.stop();
        }
    }

    /// The listening numbered `seq` ended; true when it was the current one.
    pub fn listened(&mut self, seq: u64) -> bool {
        if self.listening.as_ref().is_some_and(|l| l.seq == seq) {
            self.listening = None;
            return true;
        }
        false
    }

    /// For the listening thread: whether Hangar speaks now, and a way to silence it.
    pub fn now_playing(&self) -> NowPlaying {
        self.now.clone()
    }
}

/// Listens until the user has spoken and turns it into words: what a listening thread does.
/// `None` when nothing was said.
pub fn hear(
    stop: &Stop,
    held: bool,
    language: &str,
    record: &SpeechRecord,
    dictation: &hangar_core::config::VoiceRecord,
    profile: Option<&Path>,
    now: &Mutex<Option<(Arc<Stop>, Arc<AtomicBool>)>>,
) -> Result<Option<String>, String> {
    let speaking = || {
        now.lock()
            .ok()
            .and_then(|n| n.as_ref().map(|(_, done)| !done.load(Ordering::Acquire)))
            .unwrap_or(false)
    };
    // The user's voice cuts what Hangar says, so he can interrupt.
    let interrupt = || {
        if let Ok(now) = now.lock()
            && let Some((playing, _)) = now.as_ref()
        {
            playing.stop();
        }
    };
    let mut mic = listen::open_mic().map_err(error_text)?;
    let samples = match listen::listen(mic.as_mut(), stop, &speaking, &interrupt, held)
        .map_err(error_text)?
    {
        Turn::Said(samples) => samples,
        Turn::Stopped => return Ok(None),
    };
    drop(mic);
    let roots = hangar_core::config::roots(profile);
    let env = Env { config_dir: roots.config, scratch: scratch_dir(&roots.state) };
    let io = |e: std::io::Error| format!("no pude guardar lo grabado: {e}");
    std::fs::create_dir_all(&env.scratch).map_err(io)?;
    let wav = env.scratch.join(format!("heard-{}.wav", hangar_core::ids::now_ms()));
    std::fs::write(&wav, listen::to_wav(&samples)).map_err(io)?;
    // A held turn ends by stopping its listening; the words still have to be made.
    let fresh = Stop::default();
    let stop = if held { &fresh } else { stop };
    let words = provider::transcriber(record, dictation, &env).transcribe(&wav, language, stop);
    let _ = std::fs::remove_file(&wav);
    let words = words.map_err(error_text)?;
    Ok(Some(words.trim().to_string()).filter(|w| !w.is_empty()))
}

/// An error with its causes, as the window shows it.
fn error_text(error: impl std::fmt::Display) -> String {
    format!("{error:#}")
}

fn scratch_dir(state: &Path) -> PathBuf {
    state.join("speech-scratch")
}

fn say(details: &HashMap<String, SessionDetail>, session: &str) -> Option<Say> {
    let turn: &TurnInfo = details.get(session)?.turn.as_ref()?;
    Some(Say {
        session: session.into(),
        message: turn.text.clone(),
        asked: turn.asked.clone(),
        as_is: false,
        language: String::new(),
    })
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

    fn said(s: &str, m: &str) -> Say {
        Say { session: s.into(), message: m.into(), ..Say::default() }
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
    fn tests_never_reach_the_speakers_or_the_microphone() {
        assert!(!may_use_audio());
    }

    #[test]
    fn a_new_utterance_or_a_stop_silences_the_one_playing() {
        let mut speech = Speech::default();
        let record = SpeechRecord::default();
        speech.start(said("a", "m a"), &record, None, false);
        let first = speech.playing().unwrap().stop.clone();
        assert!(speech.plays("m a") && !speech.plays("m b"));
        speech.start(said("b", "m b"), &record, None, false);
        assert!(first.stopped(), "the new one cut the old one");
        speech.stop_other_than("b");
        assert!(speech.playing().is_some(), "opening its own session keeps it");
        speech.stop_other_than("c");
        assert!(speech.playing().is_none(), "opening another session cuts it");
        speech.start(said("a", "m a"), &record, None, false);
        speech.playing.as_ref().unwrap().done.store(true, Ordering::Release);
        assert!(speech.playing().is_none(), "an ended one is not playing");
    }

    #[test]
    fn messages_of_one_session_queue_and_a_cut_empties_the_queue() {
        let mut speech = Speech::default();
        let record = SpeechRecord::default();
        speech.enqueue(said("a", "uno"), &record, None, false);
        speech.enqueue(said("a", "dos"), &record, None, false);
        assert!(speech.plays("uno"), "the second waits");
        let queue = speech.playing().unwrap().queue.clone();
        assert_eq!(queue.lock().unwrap().len(), 1);
        speech.enqueue(said("b", "otra"), &record, None, false);
        assert!(speech.plays("otra"), "another session cuts in");
        assert!(queue.lock().unwrap().is_empty(), "and what waited is dropped");
    }

    #[test]
    fn a_conversation_says_each_message_once_and_its_turns_even_with_the_switch_off() {
        let off = SpeechRecord::default();
        let mut speech = Speech::default();
        speech.converse("a", ["antes".to_string()], true);
        let fresh = speech.arrivals("a", vec!["antes".into(), "Voy a mirar.".into()]);
        assert_eq!(fresh, ["Voy a mirar."], "what was there before is not read");
        assert!(speech.arrivals("a", vec!["Voy a mirar.".into()]).is_empty(), "once");
        assert!(speech.observe(&details(&[("a", "1")]), Some("a"), &off).is_none());
        let turn = speech.observe(&details(&[("a", "2")]), Some("a"), &off).unwrap();
        assert!(turn.as_is, "a conversation's reply is read as it is");
        let _ = speech.arrivals("a", vec!["dijo 3".into()]);
        assert!(
            speech.observe(&details(&[("a", "3")]), Some("a"), &off).is_none(),
            "the finished turn was already said as it arrived"
        );
        let fresh = speech.arrivals("a", vec!["dijo 3".into(), "Listo.".into()]);
        assert_eq!(fresh, ["Listo."]);
        speech.converse("b", [], false);
        assert!(speech.arrivals("b", vec!["viejo".into()]).is_empty(), "loaded after it began");
        assert_eq!(speech.arrivals("b", vec!["viejo".into(), "nuevo".into()]), ["nuevo"]);
        let first = speech.listen("a", false).stop.clone();
        let seq = speech.listen("a", true).seq;
        assert!(first.stopped(), "one microphone at a time");
        speech.end_conversation("a");
        assert!(speech.listening.is_none() && !speech.listened(seq));
    }
}
