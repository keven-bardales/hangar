//! The spoken script an agent writes at the end of its reply while the voice is on: a fenced
//! `hangar` block holding `{"type":"voice", ...}`. Hangar says its words as written instead of
//! summarizing the reply, and shows each segment's visual while its words play. The chat hides
//! the block; [`NOTE`] is what asks the agent for it.

use serde_json::Value;

/// The `type` of the block.
pub const TYPE: &str = "voice";

/// The fence language of Hangar's blocks.
pub const LANGUAGE: &str = "hangar";

/// The most segments read from one script; a longer one is cut.
pub const MAX_SEGMENTS: usize = 40;

/// Added to every message sent while the voice is on for a session, on the same line so it
/// goes as one prompt to any agent. In English because every agent reads it; it asks for the
/// script in the user's language.
pub const NOTE: &str = "(Hangar voice mode: end your reply with a ```hangar block holding \
     one line of JSON, {\"type\":\"voice\",\"say\":\"...\"}: what you would tell me out loud \
     as a colleague, in the language of this message: what you are doing, how it is going, \
     what you need from me, decisions pending or made. Name the concrete things (which gap, \
     what breaks today, what changes, what it means for me) and explain terms plainly. Not a \
     reading or summary of your reply; no code or paths. To show things while you talk, use \
     \"segments\":[{\"say\":\"...\",\"show\":<any hangar block, or a screenshot path>}], one \
     at a time.)";

/// One stretch of the script: what is said, and the `hangar` block shown meanwhile, as JSON.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Segment {
    pub say: String,
    pub show: Option<String>,
}

/// A script read from a reply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Script {
    pub segments: Vec<Segment>,
}

impl Script {
    /// Every segment's words, one after another.
    pub fn text(&self) -> String {
        let said: Vec<&str> = self.segments.iter().map(|s| s.say.as_str()).collect();
        said.join(" ")
    }

    /// Whether any segment shows something.
    pub fn has_visuals(&self) -> bool {
        self.segments.iter().any(|s| s.show.is_some())
    }
}

/// The message with the note, as sent to the agent.
pub fn message(said: &str) -> String {
    format!("{} {NOTE}", said.trim_end())
}

/// Whether a fence with `language` and `body` is a script.
pub fn is_script(language: &str, body: &str) -> bool {
    language.trim().eq_ignore_ascii_case(LANGUAGE) && body.contains(TYPE) && parse(body).is_some()
}

/// The script a block's body holds. The JSON may come wrapped by a terminal's width, so a body
/// that does not read as it is is tried again with its lines joined.
pub fn parse(body: &str) -> Option<Script> {
    let wrapped: Vec<&str> = body.lines().map(str::trim_start).collect();
    let trimmed: Vec<&str> = body.lines().map(str::trim).collect();
    [body.to_string(), wrapped.concat(), trimmed.join(" ")]
        .iter()
        .find_map(|candidate| serde_json::from_str::<Value>(candidate).ok().and_then(read))
}

fn read(value: Value) -> Option<Script> {
    let object = value.as_object()?;
    let kind = object.get("type")?.as_str()?;
    if !kind.trim().eq_ignore_ascii_case(TYPE) {
        return None;
    }
    let mut segments = Vec::new();
    if let Some(list) = object.get("segments").and_then(Value::as_array) {
        segments.extend(list.iter().filter_map(segment));
    }
    if let Some(say) = object.get("say").and_then(Value::as_str).map(words)
        && !say.is_empty()
    {
        let show = object.get("show").and_then(show);
        segments.insert(0, Segment { say, show });
    }
    segments.truncate(MAX_SEGMENTS);
    (!segments.is_empty()).then_some(Script { segments })
}

fn segment(value: &Value) -> Option<Segment> {
    let say = words(value.get("say")?.as_str()?);
    (!say.is_empty()).then(|| Segment { say, show: value.get("show").and_then(show) })
}

/// A visual as the JSON of a `hangar` block: an object with a `type`, or a picture's path.
fn show(value: &Value) -> Option<String> {
    match value {
        Value::Object(object) if object.get("type").and_then(Value::as_str).is_some() => {
            Some(value.to_string())
        }
        Value::String(path) if !path.trim().is_empty() => {
            Some(serde_json::json!({"type": "image", "path": path.trim()}).to_string())
        }
        _ => None,
    }
}

/// Words as they are said: one line, single spaces.
fn words(said: &str) -> String {
    said.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where the last script fence of `text` is, as a byte range covering its opening and closing
/// lines, with its script.
fn last_fence(text: &str) -> Option<(std::ops::Range<usize>, Script)> {
    let mut found = None;
    let mut open: Option<(usize, bool)> = None;
    let mut body_start = 0;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let trimmed = line.trim();
        if !(trimmed.starts_with("```") || trimmed.starts_with("~~~")) {
            continue;
        }
        match open.take() {
            None => {
                let language = trimmed.trim_start_matches(['`', '~']).trim();
                open = Some((start, language.eq_ignore_ascii_case(LANGUAGE)));
                body_start = at;
            }
            Some((from, true)) => {
                if let Some(script) = parse(&text[body_start..start]) {
                    found = Some((from..at, script));
                }
            }
            Some(_) => {}
        }
    }
    found
}

/// The script at the end of a reply, if it wrote one.
pub fn find(text: &str) -> Option<Script> {
    last_fence(text).map(|(_, script)| script)
}

/// The reply without its script: what the summarizer and the language reading get.
pub fn without(text: &str) -> String {
    match last_fence(text) {
        Some((range, _)) => format!("{}{}", &text[..range.start], &text[range.end..]),
        None => text.to_string(),
    }
}

/// The reply's script fence as written, and the rest, so a cut keeps the script whole.
pub fn split(text: &str) -> Option<(String, &str)> {
    let (range, _) = last_fence(text)?;
    Some((format!("{}{}", &text[..range.start], &text[range.end..]), &text[range]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = "Arreglé el build.\n\n```hangar\n{\"type\":\"voice\",\"segments\":[\
        {\"say\":\"Mirá, el build fallaba por una dependencia.\",\
        \"show\":{\"type\":\"callout\",\"text\":\"Dependencia\"}},\
        {\"say\":\"Ya pasa.\"},{\"say\":\"Esta es la captura.\",\"show\":\"C:/shot.png\"}]}\n```\n";

    #[test]
    fn a_reply_with_segments_reads_each_with_what_it_shows() {
        let script = find(REPLY).expect("the script");
        assert_eq!(script.segments.len(), 3);
        assert_eq!(script.segments[0].say, "Mirá, el build fallaba por una dependencia.");
        let shown: Value = serde_json::from_str(script.segments[0].show.as_ref().unwrap()).unwrap();
        assert_eq!(shown["type"], "callout");
        assert_eq!(script.segments[1].show, None);
        let picture: Value =
            serde_json::from_str(script.segments[2].show.as_ref().unwrap()).unwrap();
        assert_eq!(
            (picture["type"].as_str(), picture["path"].as_str()),
            (Some("image"), Some("C:/shot.png"))
        );
        assert!(script.has_visuals());
        assert!(script.text().starts_with("Mirá, el build") && script.text().ends_with("captura."));
    }

    #[test]
    fn a_plain_script_is_one_segment_and_other_blocks_are_not_scripts() {
        let reply =
            "Hecho.\n```hangar\n{\"type\":\"voice\",\"say\":\"Te cuento:   terminé.\"}\n```";
        let script = find(reply).unwrap();
        assert_eq!(script.segments, [Segment { say: "Te cuento: terminé.".into(), show: None }]);
        assert!(!script.has_visuals());
        assert_eq!(find("```hangar\n{\"type\":\"callout\",\"text\":\"x\"}\n```"), None);
        assert_eq!(find("```json\n{\"type\":\"voice\",\"say\":\"x\"}\n```"), None);
        assert_eq!(find("```hangar\n{\"type\":\"voice\",\"say\":\"  \"}\n```"), None, "no words");
        assert!(!is_script("hangar", "{\"type\":\"callout\",\"text\":\"voice\"}"));
        assert!(is_script("HANGAR", "{\"type\":\"voice\",\"say\":\"hola\"}"));
    }

    #[test]
    fn json_wrapped_by_a_terminal_still_reads() {
        let wrapped =
            "```hangar\n{\"type\":\"voice\",\"say\":\"Estoy revisando el te\nst que falla.\"}\n```";
        assert_eq!(find(wrapped).unwrap().text(), "Estoy revisando el test que falla.");
    }

    #[test]
    fn the_reply_without_its_script_keeps_the_rest() {
        assert_eq!(without(REPLY), "Arreglé el build.\n\n");
        assert_eq!(without("sin guion"), "sin guion");
        let (rest, fence) = split(REPLY).unwrap();
        assert_eq!(rest, "Arreglé el build.\n\n");
        assert!(fence.starts_with("```hangar") && fence.trim_end().ends_with("```"));
    }

    #[test]
    fn the_note_goes_on_the_same_line_and_asks_for_the_users_language() {
        let sent = message("arreglá el build\n");
        assert!(sent.starts_with("arreglá el build (Hangar voice mode"));
        assert!(!NOTE.contains('\n'));
        assert!(NOTE.contains("language of this message") && NOTE.contains("segments"));
    }
}
