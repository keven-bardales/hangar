//! What is said for one answer: a short one as it is, a long one in one or two sentences
//! said to the user in first person, the way the narrator plugin does it.

use super::{lang, text};

/// Turns a prompt into a summary. The real ones call a model ([`super::provider`]); tests
/// pass a closure.
pub trait Summarize: Send + Sync {
    fn summarize(&self, prompt: &str, language: &str) -> anyhow::Result<String>;
}

/// No summarizer: long answers are read from their first sentences.
pub struct NoSummary;

impl Summarize for NoSummary {
    fn summarize(&self, _: &str, _: &str) -> anyhow::Result<String> {
        anyhow::bail!("no summarizer is set")
    }
}

impl<F> Summarize for F
where
    F: Fn(&str, &str) -> anyhow::Result<String> + Send + Sync,
{
    fn summarize(&self, prompt: &str, language: &str) -> anyhow::Result<String> {
        self(prompt, language)
    }
}

/// The most characters of the answer put in a prompt.
const PROMPT_ANSWER_MAX: usize = 8_000;

/// The instruction a model gets to retell `answer`, the reply to `asked`, in `language`.
pub fn prompt(answer: &str, asked: &str, language: &str) -> String {
    let answer: String = answer.chars().take(PROMPT_ANSWER_MAX).collect();
    let asked: String = asked.chars().take(1_000).collect();
    let name = lang::english_name(language);
    format!(
        "You narrate a coding agent's work out loud to the developer who asked for it. \
         Write one or two short spoken sentences in {name}, in first person as the agent, \
         said to the developer, about what was done and how it ended (for example: \"I added \
         the narrator and the tests pass\"). If the answer asks the developer a question, end \
         with that question. No code, no file paths, no commit hashes, no markdown, no lists. \
         Reply with the sentences only.\n\n\
         The developer asked:\n{asked}\n\nThe agent answered:\n{answer}\n"
    )
}

/// What to say for `answer`: its plain text when short; otherwise the summarizer's
/// sentences, or the answer's first sentences when the summarizer fails or says nothing.
pub fn speech_text(
    answer: &str,
    asked: &str,
    language: &str,
    summarizer: &dyn Summarize,
) -> String {
    let plain = text::spoken(answer);
    if text::is_short(&plain) {
        return plain;
    }
    match summarizer.summarize(&prompt(answer, asked, language), language) {
        Ok(said) if !text::spoken(&said).is_empty() => text::spoken(&said),
        Ok(_) => text::first_sentences(&plain),
        Err(e) => {
            eprintln!("hangar: the summary failed, reading the first sentences: {e:#}");
            text::first_sentences(&plain)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_short_answer_is_read_as_it_is_without_asking_the_model() {
        let calls = AtomicUsize::new(0);
        let model = |_: &str, _: &str| {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok("no".to_string())
        };
        assert_eq!(speech_text("Listo, en `src/main.rs`.", "", "es", &model), "Listo, en main.");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_long_answer_is_summarized_in_its_language_with_the_question_kept() {
        let long = format!("Cambié muchas cosas. {} ¿Abro el PR?", "Detalle largo. ".repeat(30));
        let model = |prompt: &str, language: &str| {
            assert!(prompt.contains("in Spanish") && prompt.contains("¿Abro el PR?"));
            assert!(prompt.contains("arregla todo"), "the request goes in the prompt");
            assert_eq!(language, "es");
            Ok("Arreglé todo y los tests pasan. ¿Abro el PR?".to_string())
        };
        assert_eq!(
            speech_text(&long, "arregla todo", "es", &model),
            "Arreglé todo y los tests pasan. ¿Abro el PR?"
        );
    }

    #[test]
    fn with_no_summarizer_a_long_answer_reads_its_first_sentences() {
        let long = format!("Primero esto. Después aquello. {}", "Más texto sin fin ".repeat(40));
        let said = speech_text(&long, "", "es", &NoSummary);
        assert!(said.starts_with("Primero esto. Después aquello."), "{said}");
        let empty = |_: &str, _: &str| Ok("```\n```".to_string());
        assert!(speech_text(&long, "", "es", &empty).starts_with("Primero esto."));
    }
}
