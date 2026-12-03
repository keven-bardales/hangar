//! The language a session works in, as its words show it, or the one the user forced.

/// The language used when neither the setting nor the words tell one.
pub const FALLBACK: &str = "en";

/// Common short words of each language Hangar tells apart. A word counts for every language
/// that has it, so only the languages' own words decide.
const WORDS: &[(&str, &[&str])] = &[
    (
        "es",
        &[
            "el", "la", "los", "las", "de", "que", "y", "en", "un", "una", "es", "por", "para",
            "con", "no", "lo", "se", "del", "al", "ya", "pero", "está", "esto", "como", "más",
            "qué", "también", "hay", "sí", "fue", "tests", "cambié", "listo",
        ],
    ),
    (
        "en",
        &[
            "the", "and", "is", "of", "to", "in", "it", "that", "for", "with", "on", "this", "are",
            "was", "you", "i", "be", "now", "not", "have", "has", "all", "what", "should",
        ],
    ),
    (
        "pt",
        &[
            "o", "os", "as", "de", "que", "e", "em", "um", "uma", "não", "com", "para", "é", "do",
            "da", "no", "na", "mais", "também", "está", "isso", "você", "foi",
        ],
    ),
    (
        "fr",
        &[
            "le", "la", "les", "de", "et", "est", "un", "une", "des", "en", "que", "pas", "pour",
            "dans", "ce", "il", "je", "vous", "avec", "sur", "c'est", "aussi",
        ],
    ),
    (
        "de",
        &[
            "der", "die", "das", "und", "ist", "nicht", "ein", "eine", "ich", "zu", "mit", "auf",
            "den", "von", "es", "sie", "auch", "wir", "für", "dass",
        ],
    ),
    (
        "it",
        &[
            "il", "la", "di", "che", "e", "è", "un", "una", "per", "non", "con", "sono", "del",
            "della", "anche", "questo", "ho", "gli", "nel",
        ],
    ),
];

/// The language `text` is written in, or `None` when its words do not tell: too few of
/// them, or two languages tied.
pub fn detect(text: &str) -> Option<&'static str> {
    let words: Vec<String> = text
        .split(|c: char| !(c.is_alphabetic() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut scores: Vec<(&str, usize)> = WORDS
        .iter()
        .map(|(code, list)| (*code, words.iter().filter(|w| list.contains(&w.as_str())).count()))
        .collect();
    // Marks only one language writes settle what shared words cannot.
    if text.contains(['ñ', '¿', '¡']) {
        bump(&mut scores, "es", 2);
    }
    if text.contains(['ã', 'õ', 'ç']) {
        bump(&mut scores, "pt", 2);
    }
    if text.contains(['ß', 'ä', 'ö', 'ü']) {
        bump(&mut scores, "de", 2);
    }
    scores.sort_by_key(|a| std::cmp::Reverse(a.1));
    match (scores.first(), scores.get(1)) {
        (Some((code, best)), Some((_, second))) if *best >= 2 && best > second => Some(code),
        _ => None,
    }
}

fn bump(scores: &mut [(&str, usize)], code: &str, by: usize) {
    if let Some(entry) = scores.iter_mut().find(|(c, _)| *c == code) {
        entry.1 += by;
    }
}

/// A language code as the setting may hold it (`es-MX`, `PT_br`), reduced to its language:
/// two or three letters, or `None` for anything else.
pub fn normalize(code: &str) -> Option<String> {
    let base = code.trim().split(['-', '_']).next().unwrap_or("").to_lowercase();
    ((2..=3).contains(&base.len()) && base.chars().all(|c| c.is_ascii_lowercase())).then_some(base)
}

/// The language to speak in: the forced one when it is a language, else the one the user
/// writes or speaks in (`user`), else the answer's, else [`FALLBACK`]. The user's comes first
/// because an agent often answers in English, or mostly in English words, to a user who
/// wrote in Spanish, and he wants to hear his own language.
pub fn pick(forced: &str, user: &str, answer: &str) -> String {
    normalize(forced)
        .or_else(|| detect(user).map(str::to_string))
        .or_else(|| detect(answer).map(str::to_string))
        .unwrap_or_else(|| FALLBACK.to_string())
}

/// The language's name in English, for instructions to a model.
pub fn english_name(code: &str) -> &str {
    match code {
        "es" => "Spanish",
        "en" => "English",
        "pt" => "Portuguese",
        "fr" => "French",
        "de" => "German",
        "it" => "Italian",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_tell_the_language() {
        assert_eq!(detect("Listo, arreglé el build y los tests pasan."), Some("es"));
        assert_eq!(detect("I fixed the build and all the tests pass now."), Some("en"));
        assert_eq!(detect("Corrigi o build e os testes não falham mais."), Some("pt"));
        assert_eq!(detect("J'ai corrigé le build et les tests passent."), Some("fr"));
        assert_eq!(detect("Ich habe den Build repariert und die Tests sind grün."), Some("de"));
        assert_eq!(detect("ok"), None, "one word does not tell");
        assert_eq!(detect("cargo clippy --workspace"), None);
    }

    #[test]
    fn a_forced_language_wins_and_a_region_is_dropped() {
        assert_eq!(normalize("es-MX").as_deref(), Some("es"));
        assert_eq!(normalize("PT_br").as_deref(), Some("pt"));
        assert_eq!(normalize(""), None);
        assert_eq!(normalize("español"), None);
        assert_eq!(pick("fr", "", "Listo, arreglé el build y los tests."), "fr");
        assert_eq!(pick("", "", "Listo, arreglé el build y los tests."), "es");
        assert_eq!(pick("x1", "¿qué hiciste con el build?", "cargo test"), "es");
        assert_eq!(pick("", "ok", "cargo test"), FALLBACK);
    }

    #[test]
    fn he_hears_the_language_he_wrote_in_even_when_the_agent_answered_in_english() {
        let asked = "¿para qué ocupamos un ticket de backend?";
        let answer = "We need a backend ticket because the API does not return the card total.";
        assert_eq!(detect(answer), Some("en"));
        assert_eq!(pick("", asked, answer), "es");
        assert_eq!(pick("en", asked, answer), "en", "speech.language still wins");
    }
}
