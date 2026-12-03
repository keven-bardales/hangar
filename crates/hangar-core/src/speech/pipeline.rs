//! One message said out loud: its language, what is said (the agent's own script,
//! [`super::script`], else [`super::summary`]), the audio of each piece, played as soon as the
//! first piece is ready while the next one is made, and kept in the cache so playing it again
//! calls no provider. A script's segments are reported as they start, for the window to show
//! what goes with each.

use super::play::{Play, Stop};
use super::provider::{Audio, Voice};
use super::summary::{self, Summarize};
use super::{SpeechRecord, cache, conversation, lang, script, text};
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::mpsc;

/// The most characters in one piece of speech. Short pieces start playing sooner; the next
/// is made while one plays.
pub const PIECE_CHARS: usize = 240;

/// The most characters of the first piece, cut at a sentence when it can be: the voice starts
/// after this much is made, so a short one starts sooner.
pub const FIRST_PIECE_CHARS: usize = 120;

/// One message to say.
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// The message as the agent wrote it.
    pub message: String,
    /// What the user asked, for the language and the summary.
    pub asked: String,
    pub record: SpeechRecord,
    pub cache_dir: PathBuf,
    /// Read the message as it is, summarizing only past [`text::SHORT_CHARS`] times four:
    /// for replies already asked to be short and spoken.
    pub as_is: bool,
    /// The language the user spoke in, when the window knows it: a conversation's.
    pub language: String,
}

/// The seams a run goes through, real or fake.
pub struct Parts<'a> {
    pub voice: &'a dyn Voice,
    pub summarizer: &'a dyn Summarize,
    pub player: &'a dyn Play,
    /// Told the index of each script segment as it starts playing.
    pub segment: &'a (dyn Fn(usize) + Sync),
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Played, from the cache or freshly made.
    Played { cached: bool },
    /// Stopped before the end.
    Stopped,
    /// There was nothing to say.
    Silent,
}

/// The language `request` is said in and its cache key: the forced one, else the user's (as
/// the window heard it, else his message without Hangar's notes), else the words said.
pub fn language_and_key(request: &Request) -> (String, String) {
    let words = match script::find(&request.message) {
        Some(script) => script.text(),
        None => request.message.clone(),
    };
    let spoken = lang::normalize(&request.language);
    let language = match (lang::normalize(&request.record.language), spoken) {
        (None, Some(spoken)) => spoken,
        _ => lang::pick(&request.record.language, conversation::strip(&request.asked), &words),
    };
    let key = cache::key(&request.message, &request.record.fingerprint(&language));
    (language, key)
}

/// What `request` says: the text kept for `key`, else the agent's script as written, else the
/// message read or retold.
pub fn said(request: &Request, language: &str, key: &str, summarizer: &dyn Summarize) -> String {
    if let Some(said) = cache::text(&request.cache_dir, key) {
        return said;
    }
    if let Some(script) = script::find(&request.message) {
        return script.text();
    }
    let asked = conversation::strip(&request.asked);
    let plain = text::spoken(&request.message);
    let short = match request.as_is {
        true => plain.chars().count() <= text::SHORT_CHARS * 4,
        false => text::is_short(&plain),
    };
    match short && !summary::foreign(&plain, language) {
        true => plain,
        false => summary::retold(&request.message, &plain, asked, language, summarizer),
    }
}

/// The pieces `said` is played in, each with the script segment it belongs to. A script is cut
/// segment by segment, so a segment's visual changes with its first piece; the first piece is
/// kept short so the voice starts soon.
pub fn pieces(message: &str, said: &str) -> Vec<(usize, String)> {
    let script = script::find(message).filter(|s| s.text() == said);
    let segments: Vec<String> = match script {
        Some(script) => script.segments.into_iter().map(|s| s.say).collect(),
        None => vec![said.to_string()],
    };
    let mut out: Vec<(usize, String)> = Vec::new();
    for (n, segment) in segments.iter().enumerate() {
        for piece in super::provider::split(segment, PIECE_CHARS) {
            if out.is_empty() && piece.chars().count() > FIRST_PIECE_CHARS {
                let mut parts = super::provider::split(&piece, FIRST_PIECE_CHARS).into_iter();
                let first = parts.next().unwrap_or_default();
                let rest: Vec<String> = parts.collect();
                out.push((n, first));
                if !rest.is_empty() {
                    out.push((n, rest.join(" ")));
                }
                continue;
            }
            out.push((n, piece));
        }
    }
    out.retain(|(_, piece)| !piece.trim().is_empty());
    out
}

/// Says `request`, stopping at once when `stop` is set.
pub fn run(request: &Request, parts: &Parts, stop: &Stop) -> Result<Outcome> {
    let dir = &request.cache_dir;
    let (language, key) = language_and_key(request);
    if let Some(files) = cache::pieces(dir, &key) {
        let said = cache::text(dir, &key).unwrap_or_default();
        let marks = pieces(&request.message, &said);
        let mut shown = None;
        for (n, file) in files.iter().enumerate() {
            if stop.stopped() {
                return Ok(Outcome::Stopped);
            }
            let segment = marks.get(n).filter(|_| marks.len() == files.len()).map_or(0, |m| m.0);
            if shown != Some(segment) {
                shown = Some(segment);
                (parts.segment)(segment);
            }
            parts.player.play(file, stop)?;
        }
        return Ok(if stop.stopped() {
            Outcome::Stopped
        } else {
            Outcome::Played { cached: true }
        });
    }
    let said = said(request, &language, &key, parts.summarizer);
    if said.trim().is_empty() {
        return Ok(Outcome::Silent);
    }
    std::fs::create_dir_all(dir).context("could not make the speech cache")?;
    let _ = crate::config::write_atomic(&cache::text_file(dir, &key), said.as_bytes());
    let planned = pieces(&request.message, &said);
    let planned = &planned;
    let count = planned.len();
    let mut kept = 0;
    let played = std::thread::scope(|scope| -> Result<()> {
        let (tx, rx) = mpsc::sync_channel::<Result<Audio>>(1);
        let language = language.as_str();
        scope.spawn(move || {
            for (_, piece) in planned {
                if stop.stopped() || tx.send(parts.voice.say(piece, language, stop)).is_err() {
                    return;
                }
            }
        });
        let mut shown = None;
        for (n, audio) in rx.iter().enumerate() {
            if stop.stopped() {
                return Ok(());
            }
            let segment = planned.get(n).map_or(0, |p| p.0);
            if shown != Some(segment) {
                shown = Some(segment);
                (parts.segment)(segment);
            }
            match audio? {
                Audio::Wav(bytes) => {
                    let file = cache::piece_file(dir, &key, n);
                    crate::config::write_atomic(&file, &bytes)
                        .context("could not keep the audio")?;
                    kept += 1;
                    parts.player.play(&file, stop)?;
                }
                Audio::Spoken => {}
            }
        }
        Ok(())
    });
    if stop.stopped() {
        return Ok(Outcome::Stopped);
    }
    played?;
    if kept == count {
        let _ = cache::complete(dir, &key, count);
        cache::prune(dir, cache::MAX_BYTES);
    }
    Ok(Outcome::Played { cached: false })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::speech::summary::NoSummary;
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A voice that writes a tiny WAV per piece and counts its calls.
    #[derive(Default)]
    pub struct FakeVoice {
        pub calls: AtomicUsize,
        pub said: Mutex<Vec<String>>,
        pub languages: Mutex<Vec<String>>,
    }

    impl Voice for FakeVoice {
        fn say(&self, text: &str, language: &str, _: &Stop) -> Result<Audio> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.languages.lock().unwrap().push(language.to_string());
            self.said.lock().unwrap().push(text.to_string());
            Ok(Audio::Wav(crate::speech::wav::from_pcm16(&[0; 4], 24_000)))
        }
    }

    /// A player that records what it played and can stop the run after the first piece.
    #[derive(Default)]
    pub struct FakePlayer {
        pub played: Mutex<Vec<PathBuf>>,
        pub stop_after_first: bool,
    }

    impl Play for FakePlayer {
        fn play(&self, wav: &Path, stop: &Stop) -> Result<()> {
            self.played.lock().unwrap().push(wav.to_path_buf());
            if self.stop_after_first {
                stop.stop();
            }
            Ok(())
        }
    }

    fn request(dir: &Path, message: &str) -> Request {
        Request {
            message: message.into(),
            cache_dir: dir.to_path_buf(),
            record: SpeechRecord::default(),
            ..Request::default()
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hangar-pipeline-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_second_time_plays_the_same_audio_with_no_provider_call() {
        let dir = scratch("replay");
        let voice = FakeVoice::default();
        let player = FakePlayer::default();
        let parts =
            Parts { voice: &voice, summarizer: &NoSummary, player: &player, segment: &|_| {} };
        let ask = request(&dir, "Listo, arreglé el build.");
        assert_eq!(run(&ask, &parts, &Stop::default()).unwrap(), Outcome::Played { cached: false });
        assert_eq!(voice.calls.load(Ordering::SeqCst), 1);
        assert_eq!(*voice.said.lock().unwrap(), ["Listo, arreglé el build."]);
        assert_eq!(run(&ask, &parts, &Stop::default()).unwrap(), Outcome::Played { cached: true });
        assert_eq!(voice.calls.load(Ordering::SeqCst), 1, "the cache answered");
        let played = player.played.lock().unwrap();
        assert_eq!(played.len(), 2);
        assert_eq!(played[0], played[1], "the same file both times");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_long_message_plays_in_pieces_and_a_stop_ends_it_uncached() {
        let dir = scratch("stop");
        let voice = FakeVoice::default();
        let player = FakePlayer { stop_after_first: true, ..FakePlayer::default() };
        let parts =
            Parts { voice: &voice, summarizer: &NoSummary, player: &player, segment: &|_| {} };
        let mut ask = request(&dir, &"Una frase de prueba bastante larga. ".repeat(12));
        ask.as_is = true;
        assert_eq!(run(&ask, &parts, &Stop::default()).unwrap(), Outcome::Stopped);
        assert_eq!(player.played.lock().unwrap().len(), 1, "nothing played after the stop");
        let key = cache::key(&ask.message, &ask.record.fingerprint("es"));
        assert_eq!(cache::pieces(&dir, &key), None, "a cut message is not complete");
        assert!(voice.calls.load(Ordering::SeqCst) >= 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    const SCRIPTED: &str = "We need a backend ticket.\n\n```hangar\n{\"type\":\"voice\",\
        \"segments\":[{\"say\":\"Hace falta un ticket de backend porque la API no devuelve \
        el total de la tarjeta, y sin eso la pantalla muestra cero.\",\"show\":{\"type\":\
        \"callout\",\"text\":\"Total en cero\"}},{\"say\":\"El ticket agrega ese campo.\"}]}\n```";

    #[test]
    fn the_agents_script_is_said_as_written_with_its_segments_and_no_summary() {
        let dir = scratch("script");
        let voice = FakeVoice::default();
        let player = FakePlayer::default();
        let summarized = AtomicUsize::new(0);
        let summarizer = |_: &str, _: &str| {
            summarized.fetch_add(1, Ordering::SeqCst);
            Ok("resumen".to_string())
        };
        let segments = Mutex::new(Vec::new());
        let segment = |n: usize| segments.lock().unwrap().push(n);
        let parts =
            Parts { voice: &voice, summarizer: &summarizer, player: &player, segment: &segment };
        let mut ask = request(&dir, SCRIPTED);
        ask.asked = crate::speech::script::message("¿para qué ocupamos un ticket de backend?");
        assert_eq!(run(&ask, &parts, &Stop::default()).unwrap(), Outcome::Played { cached: false });
        assert_eq!(summarized.load(Ordering::SeqCst), 0, "the agent wrote what is said");
        let said = voice.said.lock().unwrap().join(" ");
        assert!(said.starts_with("Hace falta un ticket de backend porque"), "{said}");
        assert!(said.ends_with("El ticket agrega ese campo."), "{said}");
        assert!(voice.languages.lock().unwrap().iter().all(|l| l == "es"));
        assert_eq!(*segments.lock().unwrap(), [0, 1]);
        segments.lock().unwrap().clear();
        assert_eq!(run(&ask, &parts, &Stop::default()).unwrap(), Outcome::Played { cached: true });
        assert_eq!(*segments.lock().unwrap(), [0, 1], "a replay shows the same segments");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_english_answer_to_a_spanish_question_is_said_in_spanish() {
        let dir = scratch("language");
        let voice = FakeVoice::default();
        let player = FakePlayer::default();
        let summarizer = |prompt: &str, language: &str| {
            assert!(prompt.contains("Speak in Spanish") && language == "es");
            assert!(!prompt.contains("Hangar voice mode"), "the note is not his question");
            Ok("Lo arreglé: el build fallaba por una dependencia vieja.".to_string())
        };
        let parts =
            Parts { voice: &voice, summarizer: &summarizer, player: &player, segment: &|_| {} };
        let mut ask = request(&dir, "I fixed the build, it was an old dependency.");
        ask.asked = crate::speech::script::message("arreglá el build por favor");
        run(&ask, &parts, &Stop::default()).unwrap();
        assert_eq!(
            *voice.said.lock().unwrap(),
            ["Lo arreglé: el build fallaba por una dependencia vieja."]
        );
        assert_eq!(*voice.languages.lock().unwrap(), ["es"]);
        let mut forced = request(&dir, "I fixed the build, it was an old dependency.");
        forced.record.language = "en".into();
        forced.asked = "arreglá el build por favor".into();
        assert_eq!(language_and_key(&forced).0, "en", "speech.language still wins");
        let heard = Request { language: "es".into(), ..request(&dir, "All done, tests pass.") };
        assert_eq!(language_and_key(&heard).0, "es", "the language he spoke wins");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_first_piece_is_short_so_the_voice_starts_soon() {
        let long =
            format!("{} {}", "Primera frase corta.", "Una frase bastante más larga. ".repeat(10));
        let pieces = pieces("", &long);
        assert!(pieces[0].1.starts_with("Primera frase corta."));
        assert!(pieces[0].1.chars().count() <= FIRST_PIECE_CHARS, "{}", pieces[0].1);
        assert!(pieces.iter().all(|(n, p)| *n == 0 && p.chars().count() <= PIECE_CHARS));
        let words = |t: &str| t.split_whitespace().count();
        assert_eq!(pieces.iter().map(|p| words(&p.1)).sum::<usize>(), words(&long), "nothing lost");
    }

    #[test]
    fn nothing_to_say_is_silent() {
        let dir = scratch("silent");
        let voice = FakeVoice::default();
        let player = FakePlayer::default();
        let parts =
            Parts { voice: &voice, summarizer: &NoSummary, player: &player, segment: &|_| {} };
        let outcome = run(&request(&dir, "```\ncode\n```"), &parts, &Stop::default()).unwrap();
        assert_eq!(outcome, Outcome::Silent);
        assert_eq!(voice.calls.load(Ordering::SeqCst), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
