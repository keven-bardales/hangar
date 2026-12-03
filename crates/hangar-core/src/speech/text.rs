//! An answer as it is said out loud: no code blocks, a path by its file's name, no commit
//! hashes, no markdown marks or emoji, one sentence after another.

/// An answer up to this many characters, once plain, is read as it is; a longer one is
/// summarized. The narrator plugin's default.
pub const SHORT_CHARS: usize = 200;

/// The most characters read when a long answer cannot be summarized: its first sentences.
pub const FALLBACK_CHARS: usize = 320;

/// `text` as plain spoken sentences.
pub fn spoken(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced || trimmed.starts_with('|') {
            continue;
        }
        let line = strip_marks(trimmed);
        let words: Vec<String> = line.split_whitespace().filter_map(word).collect();
        let sentence = words.join(" ");
        let sentence = sentence.trim_matches(|c: char| c == ':' || c.is_whitespace());
        if sentence.chars().any(char::is_alphanumeric) {
            out.push(end_sentence(sentence));
        }
    }
    out.join(" ")
}

/// Takes off what markdown puts around a line's words: headings, list and quote marks,
/// emphasis, and link targets (`[text](url)` is `text`).
fn strip_marks(line: &str) -> String {
    let mut line = line.trim_start_matches(['#', '>', ' ']).to_string();
    for bullet in ["- ", "* ", "+ ", "• "] {
        if let Some(rest) = line.strip_prefix(bullet) {
            line = rest.to_string();
        }
    }
    if let Some((number, rest)) = line.split_once(". ")
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
    {
        line = rest.to_string();
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line.as_str();
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        match after
            .find("](")
            .and_then(|close| after[close + 2..].find(')').map(|end| (close, close + 2 + end + 1)))
        {
            Some((close, end)) => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..close]);
                rest = &after[end..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace("__", "").replace('`', "")
}

/// One word as it is said, or `None` when it is not said at all: emoji go, a commit hash
/// goes, a link is its site and a path is its file's name without the extension.
fn word(raw: &str) -> Option<String> {
    let kept: String = raw.chars().filter(|c| !is_pictograph(*c)).collect();
    let (lead, core, tail) = split_punctuation(&kept);
    if core.is_empty() {
        return (!lead.is_empty() || !tail.is_empty())
            .then(|| format!("{lead}{tail}"))
            .filter(|s| s.chars().any(char::is_alphanumeric));
    }
    let said = if is_hash(core) {
        return None;
    } else if let Some(host) = link_host(core) {
        host
    } else if is_path(core) {
        file_name(core)
    } else {
        core.trim_matches('*').to_string()
    };
    Some(format!("{lead}{said}{tail}"))
}

/// Opening and closing punctuation kept apart from a word, so `(src/main.rs)` keeps its
/// brackets and the sentence keeps its full stop.
fn split_punctuation(word: &str) -> (&str, &str, &str) {
    let lead = word.len() - word.trim_start_matches(['(', '"', '\'', '¿', '¡', '«']).len();
    let body = &word[lead..];
    let core = body.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '"', '\'', '»']);
    (&word[..lead], core, &body[core.len()..])
}

/// A commit hash: 7 to 40 hex digits with at least one digit and one letter.
fn is_hash(word: &str) -> bool {
    (7..=40).contains(&word.len())
        && word.chars().all(|c| c.is_ascii_hexdigit())
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}

fn link_host(word: &str) -> Option<String> {
    let rest = word.strip_prefix("https://").or_else(|| word.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    Some(host.trim_start_matches("www.").to_string())
}

/// A word that names a file: it has a separator, or it ends in a short extension after a
/// name (`main.rs`, `README.md`), and is not a number (`0.11`) or a sentence's dots.
fn is_path(word: &str) -> bool {
    let word = word.split(':').next().unwrap_or(word);
    if word.contains('/') || word.contains('\\') {
        return word.chars().any(char::is_alphabetic) && !word.contains("//");
    }
    match word.rsplit_once('.') {
        Some((name, ext)) => {
            !name.is_empty()
                && (1..=5).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && ext.chars().any(|c| c.is_ascii_alphabetic())
                && name.chars().any(|c| c.is_ascii_alphabetic())
                && !name.ends_with('.')
                && ext.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        }
        None => false,
    }
}

/// `hooks/register.tsx:12` is `register`; `.env` stays `.env`.
fn file_name(path: &str) -> String {
    let path = path.split(':').next().unwrap_or(path);
    let last = path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(path);
    match last.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_string(),
        _ => last.to_string(),
    }
}

/// Emoji and the marks that join or vary them; a voice reads them as their names.
fn is_pictograph(c: char) -> bool {
    matches!(c as u32,
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE00..=0xFE0F | 0x200D
        | 0x2190..=0x21FF | 0x2300..=0x23FF)
}

fn end_sentence(sentence: &str) -> String {
    match sentence.ends_with(['.', '!', '?', '…']) {
        true => sentence.to_string(),
        false => format!("{sentence}."),
    }
}

/// Whether a plain answer is short enough to be read as it is.
pub fn is_short(plain: &str) -> bool {
    plain.chars().count() <= SHORT_CHARS
}

/// The first whole sentences of `plain` within [`FALLBACK_CHARS`], or its start when the
/// first sentence alone is longer.
pub fn first_sentences(plain: &str) -> String {
    let mut out = String::new();
    for sentence in sentences(plain) {
        let next = out.chars().count() + sentence.chars().count() + 1;
        if !out.is_empty() && next > FALLBACK_CHARS {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(sentence);
        if out.chars().count() >= FALLBACK_CHARS {
            break;
        }
    }
    match out.char_indices().nth(FALLBACK_CHARS) {
        Some((at, _)) => format!("{}…", out[..at].trim_end()),
        None => out,
    }
}

/// `plain` split after each `.`, `!` or `?` that a space follows.
fn sentences(plain: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = plain.as_bytes();
    for (at, c) in plain.char_indices() {
        let next = bytes.get(at + c.len_utf8()).copied();
        if matches!(c, '.' | '!' | '?') && next.is_none_or(|b| b == b' ') {
            let end = at + c.len_utf8();
            out.push(plain[start..end].trim());
            start = end;
        }
    }
    if start < plain.len() && !plain[start..].trim().is_empty() {
        out.push(plain[start..].trim());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_blocks_tables_and_marks_are_not_said() {
        let answer = "## Listo\n\nArreglé **el build**:\n\n```rust\nfn main() {}\n```\n\n\
                      | a | b |\n|---|---|\n\n- Los tests pasan\n- Mirá [el PR](https://x.dev/1)";
        assert_eq!(spoken(answer), "Listo. Arreglé el build. Los tests pasan. Mirá el PR.");
    }

    #[test]
    fn a_path_is_said_by_its_file_name_and_a_hash_is_not_said() {
        assert_eq!(
            spoken("Cambié `hooks/register.tsx` y src/main.rs:42."),
            "Cambié register y main."
        );
        assert_eq!(spoken("Integrado en 29a77f2, ver README.md"), "Integrado en ver README.");
        assert_eq!(
            spoken("Subí la versión a 0.11 y corrí cargo test"),
            "Subí la versión a 0.11 y corrí cargo test."
        );
        assert_eq!(spoken("Está en https://github.com/k/hangar/pull/3"), "Está en github.com.");
        assert_eq!(spoken("Revisé (crates/core/lib.rs) también"), "Revisé (lib) también.");
    }

    #[test]
    fn emoji_go_and_every_line_ends_a_sentence() {
        assert_eq!(
            spoken("✅ Hecho\n📍 Estado: listo\n⏭️ Te necesito para: nada"),
            "Hecho. Estado: listo. Te necesito para: nada."
        );
        assert_eq!(spoken("¿Abro el PR?"), "¿Abro el PR?");
        assert_eq!(spoken("```\nonly code\n```"), "");
    }

    #[test]
    fn short_and_long_are_told_apart_by_the_plain_text() {
        assert!(is_short("Listo."));
        assert!(!is_short(&"a".repeat(SHORT_CHARS + 1)));
    }

    #[test]
    fn the_fallback_reads_whole_first_sentences() {
        let plain = format!("Primera frase. Segunda frase? {}", "Larga ".repeat(80));
        assert_eq!(first_sentences(&plain), "Primera frase. Segunda frase?");
        let one = "x".repeat(FALLBACK_CHARS + 50);
        let cut = first_sentences(&one);
        assert!(cut.ends_with('…') && cut.chars().count() == FALLBACK_CHARS + 1);
        assert_eq!(first_sentences("v0.11 salió. Bien."), "v0.11 salió. Bien.");
    }
}
