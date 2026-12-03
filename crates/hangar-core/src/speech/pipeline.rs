//! One message said out loud: its language, what is said ([`super::summary`]), the audio of
//! each piece, played as soon as the first piece is ready while the next one is made, and
//! kept in the cache so playing it again calls no provider.

use super::play::{Play, Stop};
use super::provider::{Audio, Voice};
use super::summary::{self, Summarize};
use super::{SpeechRecord, cache, lang, text};
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::mpsc;

/// The most characters in one piece of speech. Short pieces start playing sooner; the next
/// is made while one plays.
pub const PIECE_CHARS: usize = 240;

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
}

/// The seams a run goes through, real or fake.
pub struct Parts<'a> {
    pub voice: &'a dyn Voice,
    pub summarizer: &'a dyn Summarize,
    pub player: &'a dyn Play,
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

/// The language `request` is said in and its cache key.
pub fn language_and_key(request: &Request) -> (String, String) {
    let language = lang::pick(&request.record.language, &request.message, &request.asked);
    let key = cache::key(&request.message, &request.record.fingerprint(&language));
    (language, key)
}

/// What `request` says: the text kept for `key`, else the message read or summarized.
pub fn said(request: &Request, language: &str, key: &str, summarizer: &dyn Summarize) -> String {
    match cache::text(&request.cache_dir, key) {
        Some(said) => said,
        None if request.as_is => {
            let plain = text::spoken(&request.message);
            match plain.chars().count() <= text::SHORT_CHARS * 4 {
                true => plain,
                false => {
                    summary::speech_text(&request.message, &request.asked, language, summarizer)
                }
            }
        }
        None => summary::speech_text(&request.message, &request.asked, language, summarizer),
    }
}

/// Says `request`, stopping at once when `stop` is set.
pub fn run(request: &Request, parts: &Parts, stop: &Stop) -> Result<Outcome> {
    let dir = &request.cache_dir;
    let (language, key) = language_and_key(request);
    if let Some(pieces) = cache::pieces(dir, &key) {
        for piece in pieces {
            if stop.stopped() {
                return Ok(Outcome::Stopped);
            }
            parts.player.play(&piece, stop)?;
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
    let pieces = super::provider::split(&said, PIECE_CHARS);
    let count = pieces.len();
    let mut kept = 0;
    let played = std::thread::scope(|scope| -> Result<()> {
        let (tx, rx) = mpsc::sync_channel::<Result<Audio>>(1);
        let language = language.as_str();
        scope.spawn(move || {
            for piece in &pieces {
                if stop.stopped() || tx.send(parts.voice.say(piece, language, stop)).is_err() {
                    return;
                }
            }
        });
        for (n, audio) in rx.iter().enumerate() {
            if stop.stopped() {
                return Ok(());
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
    }

    impl Voice for FakeVoice {
        fn say(&self, text: &str, _: &str, _: &Stop) -> Result<Audio> {
            self.calls.fetch_add(1, Ordering::SeqCst);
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
        let parts = Parts { voice: &voice, summarizer: &NoSummary, player: &player };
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
        let parts = Parts { voice: &voice, summarizer: &NoSummary, player: &player };
        let mut ask = request(&dir, &"Una frase de prueba bastante larga. ".repeat(12));
        ask.as_is = true;
        assert_eq!(run(&ask, &parts, &Stop::default()).unwrap(), Outcome::Stopped);
        assert_eq!(player.played.lock().unwrap().len(), 1, "nothing played after the stop");
        let key = cache::key(&ask.message, &ask.record.fingerprint("es"));
        assert_eq!(cache::pieces(&dir, &key), None, "a cut message is not complete");
        assert!(voice.calls.load(Ordering::SeqCst) >= 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_to_say_is_silent() {
        let dir = scratch("silent");
        let voice = FakeVoice::default();
        let player = FakePlayer::default();
        let parts = Parts { voice: &voice, summarizer: &NoSummary, player: &player };
        let outcome = run(&request(&dir, "```\ncode\n```"), &parts, &Stop::default()).unwrap();
        assert_eq!(outcome, Outcome::Silent);
        assert_eq!(voice.calls.load(Ordering::SeqCst), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
