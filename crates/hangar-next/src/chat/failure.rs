//! A turn that is Claude Code saying the request failed instead of an answer: an API error
//! ("API Error: 529 {…}") or a usage limit ("Claude AI usage limit reached|1764356400", "5-hour
//! limit reached ∙ resets 3pm"). Read from the text Claude Code writes as the agent's message,
//! so the chat can show it as an error row with "Reintentar", as T3 Code's error banner.

use hangar_chat::{Speaker, TurnId};

use super::{Thread, clock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The API answered with an error; the words its body gives, or the line as written.
    Api { said: String },
    /// A usage limit; when it resets, when the message says.
    Limit { resets: Option<String> },
}

/// What a failed request's message says, or `None` for an ordinary answer.
pub fn read(text: &str) -> Option<Failure> {
    let text = text.trim();
    let lower = text.to_lowercase();
    if lower.contains("usage limit reached")
        || lower.contains("limit reached")
        || lower.contains("hit your limit")
    {
        return Some(Failure::Limit { resets: resets(text) });
    }
    let rest = text.strip_prefix("API Error")?;
    let rest = rest.trim_start_matches(':').trim();
    // "529 {"type":"error","error":{"message":"Overloaded"}}": the body's message is the news.
    let message = rest.find('{').and_then(|at| {
        let value: serde_json::Value = serde_json::from_str(&rest[at..]).ok()?;
        let said = value.get("error")?.get("message")?.as_str()?.trim().to_string();
        let code = rest[..at].trim();
        Some(if code.is_empty() { said } else { format!("{code} · {said}") })
    });
    Some(Failure::Api { said: message.unwrap_or_else(|| rest.to_string()) })
}

/// When the limit resets: a `|<seconds since the epoch>` suffix in the window's time, or the
/// words after "resets".
fn resets(text: &str) -> Option<String> {
    if let Some((_, epoch)) = text.rsplit_once('|')
        && let Ok(seconds) = epoch.trim().parse::<i64>()
    {
        let then = clock::local(seconds).unwrap_or_else(|| clock::civil(seconds));
        let today = clock::local(hangar_core::ids::now_ms() as i64 / 1000).unwrap_or(then);
        return Some(clock::label(then, today));
    }
    let lower = text.to_lowercase();
    let at = lower.find("resets")?;
    let said = text[at + "resets".len()..].trim().trim_start_matches("at ").trim();
    let said = said.trim_end_matches(['.', ')']).trim();
    (!said.is_empty()).then(|| said.to_string())
}

/// The newest turn when it is a failure, with the failure.
pub fn last(thread: &Thread) -> Option<(TurnId, Failure)> {
    let view = thread.turns.iter().rev().find(|v| v.harness.is_none())?;
    if view.turn.speaker != Speaker::Agent {
        return None;
    }
    Some((view.id, read(&view.turn.text)?))
}

/// What he said last, which "Reintentar" sends again.
pub fn last_said(thread: &Thread) -> Option<String> {
    thread
        .turns
        .iter()
        .rev()
        .find(|v| v.turn.speaker == Speaker::User && v.harness.is_none())
        .map(|v| v.turn.text.trim().to_string())
        .filter(|said| !said.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_api_error_reads_as_the_message_its_body_gives() {
        let said = r#"API Error: 529 {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        assert_eq!(read(said), Some(Failure::Api { said: "529 · Overloaded".into() }));
        assert_eq!(
            read("API Error: Request timed out."),
            Some(Failure::Api { said: "Request timed out.".into() })
        );
        assert_eq!(read("Listo, corrí los tests."), None);
    }

    #[test]
    fn a_usage_limit_says_when_it_resets() {
        assert_eq!(
            read("5-hour limit reached ∙ resets 3pm"),
            Some(Failure::Limit { resets: Some("3pm".into()) })
        );
        let Some(Failure::Limit { resets: Some(when) }) =
            read("Claude AI usage limit reached|1764356400")
        else {
            panic!("a limit with its reset time");
        };
        assert!(when.contains(':'), "a clock time: {when}");
        assert_eq!(read("Claude AI usage limit reached"), Some(Failure::Limit { resets: None }));
    }
}
