//! What is said for one answer when its agent wrote no spoken script ([`super::script`]): a
//! short one as it is, a longer one retold by a model in first person, the way a person tells
//! a colleague how the work is going, with the context needed to follow it.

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
        "You are the coding agent below, telling the developer out loud how the work is going, \
         the way a person explains to a colleague in a conversation what they are doing, how \
         it is going, what they need from them and which decisions are pending or were made. \
         Speak in {name}, in first person, said to the developer, even if the answer is \
         written in another language. Give enough context that someone who did not read the \
         answer understands what is going on. Name the concrete things: not \"a gap in the \
         backend\" but which gap, what breaks today, what the change does and what it means \
         for the developer; explain any technical term in plain words. Fit the length to the \
         answer: a few sentences for a small one, a short spoken paragraph or two for a big \
         one. Do not read the answer aloud and do not list its points: talk. If the answer \
         asks the developer a question, end with that question. No code, no file paths, no \
         commit hashes, no markdown, no lists. Reply with the spoken words only.\n\n\
         The developer asked:\n{asked}\n\nThe agent answered:\n{answer}\n"
    )
}

/// Whether `plain` is written in a language other than `language`, so reading it as it is
/// would speak the wrong one.
pub fn foreign(plain: &str, language: &str) -> bool {
    lang::detect(plain).is_some_and(|written| written != language)
}

/// What to say for `answer`: its plain text when short and already in `language`; otherwise
/// the summarizer's words, or the answer's first sentences when the summarizer fails or says
/// nothing.
pub fn speech_text(
    answer: &str,
    asked: &str,
    language: &str,
    summarizer: &dyn Summarize,
) -> String {
    let plain = text::spoken(answer);
    if text::is_short(&plain) && !foreign(&plain, language) {
        return plain;
    }
    retold(answer, &plain, asked, language, summarizer)
}

/// The summarizer's retelling of `answer`, or `plain`'s first sentences without one.
pub fn retold(
    answer: &str,
    plain: &str,
    asked: &str,
    language: &str,
    summarizer: &dyn Summarize,
) -> String {
    match summarizer.summarize(&prompt(answer, asked, language), language) {
        Ok(said) if !text::spoken(&said).is_empty() => text::spoken(&said),
        Ok(_) => text::first_sentences(plain),
        Err(e) => {
            eprintln!("hangar: the summary failed, reading the first sentences: {e:#}");
            text::first_sentences(plain)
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
    fn the_prompt_asks_for_a_conversation_with_the_concrete_context() {
        let prompt =
            prompt("We need a backend ticket to close a gap.", "¿para qué el ticket?", "es");
        assert!(prompt.contains("Speak in Spanish"));
        assert!(prompt.contains("which gap, what breaks today"));
        assert!(prompt.contains("what they need from them and which decisions"));
        assert!(!prompt.contains("one or two"), "no two-sentence cap");
    }

    #[test]
    fn a_short_answer_in_another_language_is_retold_in_his() {
        let model = |prompt: &str, language: &str| {
            assert!(prompt.contains("in Spanish") && language == "es");
            Ok("Hace falta un ticket de backend porque la API no devuelve el total.".to_string())
        };
        let said = speech_text(
            "We need it because the API is not sending the total.",
            "¿para qué?",
            "es",
            &model,
        );
        assert_eq!(said, "Hace falta un ticket de backend porque la API no devuelve el total.");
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
