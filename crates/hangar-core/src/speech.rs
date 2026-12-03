//! Spoken summaries of each agent's turn: when a turn ends ([`turn`]), what is said
//! ([`text`], [`summary`], [`lang`]), who says it ([`provider`]), where the audio is kept
//! ([`cache`]) and how it is played and stopped ([`play`]). [`pipeline`] runs them in order
//! behind seams a test can fake, and [`rules`] decides when the window speaks.
//!
//! Nothing here touches a window: the daemon uses [`turn`], and the window runs
//! [`pipeline::run`] on a worker thread.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub mod cache;
pub mod conversation;
pub mod http;
pub mod key;
pub mod lang;
pub mod listen;
pub mod pipeline;
pub mod play;
pub mod provider;
pub mod rules;
pub mod script;
pub mod summary;
pub mod text;
pub mod turn;
pub mod wav;

/// The voices Hangar can speak with, as `speech.provider` names them.
pub const PROVIDERS: &[&str] = &["system", "gemini", "vertex", "elevenlabs", "command"];

/// Who turns a long answer into one or two sentences, as `speech.summarizer` names them.
pub const SUMMARIZERS: &[&str] = &["none", "gemini", "vertex", "command"];

/// Who turns the user's voice into text in a spoken conversation, as `speech.listen` names
/// them.
pub const LISTENERS: &[&str] = &["system", "gemini", "vertex", "elevenlabs", "command"];

/// The Gemini speech model used when `speech.model` is empty.
pub const DEFAULT_TTS_MODEL: &str = "gemini-3.8-flash-tts";

/// The Gemini voice used when `speech.voice` is empty and the provider is Gemini or Vertex.
pub const DEFAULT_GEMINI_VOICE: &str = "Achird";

/// The text model that summarizes when `speech.summarizer_model` is empty: Google's alias for
/// its current Flash model, so the default does not age.
pub const DEFAULT_SUMMARY_MODEL: &str = "gemini-flash-latest";

/// The Vertex AI region used when `speech.vertex_location` is empty.
pub const DEFAULT_VERTEX_LOCATION: &str = "global";

/// The `speech` block of `config.json`. Every field is optional; empty means the default.
/// The API key is never here: see [`key`].
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpeechRecord {
    /// The global switch. Off until the user turns it on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enabled: bool,
    /// One of [`PROVIDERS`]; empty is `system`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider: String,
    /// The voice's name, as the provider knows it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub voice: String,
    /// The Gemini or Vertex speech model.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The program the `command` provider runs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// A language code that wins over the one read from the answer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    /// One of [`SUMMARIZERS`]; empty is `none`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summarizer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summarizer_model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summarizer_command: String,
    /// The Google Cloud project Vertex bills; empty asks `gcloud config get-value project`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vertex_project: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vertex_location: String,
    /// One of [`LISTENERS`]; empty is `system`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub listen: String,
    /// The model that transcribes, for Gemini, Vertex AI or ElevenLabs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub listen_model: String,
    /// The program the `command` listener runs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub listen_command: String,
    /// Sessions the user silenced one by one, by session id.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub muted: BTreeSet<String>,
}

impl SpeechRecord {
    pub fn is_default(&self) -> bool {
        *self == SpeechRecord::default()
    }

    /// The provider in use, `system` when the field is empty or unknown.
    pub fn provider(&self) -> &str {
        pick(&self.provider, PROVIDERS)
    }

    /// The summarizer in use, `none` when the field is empty or unknown.
    pub fn summarizer(&self) -> &str {
        pick(&self.summarizer, SUMMARIZERS)
    }

    /// The listener in use, `system` when the field is empty or unknown.
    pub fn listener(&self) -> &str {
        pick(&self.listen, LISTENERS)
    }

    /// Whether a turn of `session` may be spoken: the global switch and the session's own.
    pub fn speaks_for(&self, session: &str) -> bool {
        self.enabled && !self.muted.contains(session)
    }

    /// Everything that changes the audio of the same text, so the cache keeps one file per
    /// way of saying it.
    pub fn fingerprint(&self, language: &str) -> String {
        [
            self.provider(),
            &self.voice,
            &self.model,
            &self.command,
            language,
            self.summarizer(),
            &self.summarizer_model,
            &self.summarizer_command,
        ]
        .join("\u{1f}")
    }
}

fn pick<'a>(value: &'a str, known: &'static [&'static str]) -> &'a str {
    match known.contains(&value) {
        true => value,
        false => known[0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_block_is_off_on_the_system_voice_with_no_summarizer() {
        let record: SpeechRecord = serde_json::from_str("{}").unwrap();
        assert!(record.is_default() && !record.enabled);
        assert_eq!((record.provider(), record.summarizer()), ("system", "none"));
        let odd = SpeechRecord { provider: "polly".into(), ..SpeechRecord::default() };
        assert_eq!(odd.provider(), "system", "an unknown provider falls back to the system's");
        assert_eq!(serde_json::to_string(&SpeechRecord::default()).unwrap(), "{}");
    }

    #[test]
    fn a_session_speaks_only_with_both_switches_on() {
        let mut record = SpeechRecord::default();
        assert!(!record.speaks_for("a"), "off by default");
        record.enabled = true;
        assert!(record.speaks_for("a"));
        record.muted.insert("a".into());
        assert!(!record.speaks_for("a") && record.speaks_for("b"));
    }

    #[test]
    fn the_fingerprint_changes_with_what_changes_the_audio() {
        let record = SpeechRecord::default();
        let gemini = SpeechRecord { provider: "gemini".into(), ..SpeechRecord::default() };
        assert_ne!(record.fingerprint("es"), record.fingerprint("en"));
        assert_ne!(record.fingerprint("es"), gemini.fingerprint("es"));
        let muted = SpeechRecord { muted: ["x".to_string()].into(), ..SpeechRecord::default() };
        assert_eq!(record.fingerprint("es"), muted.fingerprint("es"), "muting is not audio");
    }
}
