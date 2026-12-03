//! What the chat header says about a session's model, context, cost and limits.
//!
//! The best source is the JSON Claude Code hands its status line, which the status line tee
//! (`~/.claude/hooks/hangar-statusline.mjs`) saves as `<state>/statusline/<session id>.json`:
//! `{ "saved_ms": .., "config_dir": .., "data": { "model", "cost", "context_window",
//! "rate_limits", .. } }`. Without that file (the tee is not installed, or Orca rewrote the
//! status line) the context still comes from the transcript: the `message.usage` of the last
//! assistant line, whose three input counts add up to what the context holds.

use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// How much of the end of a transcript is searched for the last `message.usage`.
const TAIL: u64 = 512 * 1024;

/// Where the numbers came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    StatusLine,
    Transcript,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub model: Option<String>,
    /// Tokens the context holds now.
    pub context: Option<u64>,
    /// The context window's size, known only from the status line.
    pub window: Option<u64>,
    pub percent: Option<f64>,
    pub cost_usd: Option<f64>,
    pub five_hour: Option<f64>,
    pub seven_day: Option<f64>,
    pub source: Source,
}

impl Status {
    /// The header's chips, in Spanish: model, context, cost, the two limits.
    pub fn chips(&self) -> Vec<String> {
        let mut chips = Vec::new();
        if let Some(model) = &self.model {
            chips.push(model.clone());
        }
        match (self.percent, self.context, self.window) {
            (Some(percent), Some(used), Some(window)) => chips.push(format!(
                "contexto {percent:.0}% · {} de {}",
                tokens(used),
                tokens(window)
            )),
            (Some(percent), _, _) => chips.push(format!("contexto {percent:.0}%")),
            (None, Some(used), _) => chips.push(format!("contexto {}", tokens(used))),
            _ => {}
        }
        if let Some(cost) = self.cost_usd {
            chips.push(format!("${cost:.2}"));
        }
        if let Some(used) = self.five_hour {
            chips.push(format!("5 h {used:.0}%"));
        }
        if let Some(used) = self.seven_day {
            chips.push(format!("7 días {used:.0}%"));
        }
        chips
    }
}

/// `452k`, `1M`, `850`.
pub fn tokens(count: u64) -> String {
    match count {
        0..1_000 => count.to_string(),
        1_000..1_000_000 => format!("{}k", count / 1_000),
        _ if count.is_multiple_of(1_000_000) => format!("{}M", count / 1_000_000),
        _ => format!("{:.1}M", count as f64 / 1_000_000.0),
    }
}

/// The status a saved status line file holds.
pub fn from_statusline(json: &str) -> Option<Status> {
    let record: Value = serde_json::from_str(json).ok()?;
    let data = record.get("data").unwrap_or(&record);
    let number = |path: &[&str]| -> Option<f64> {
        path.iter().try_fold(data, |at, key| at.get(key))?.as_f64()
    };
    let context = data.pointer("/context_window/current_usage").map(input_tokens);
    let model = data
        .pointer("/model/display_name")
        .or_else(|| data.pointer("/model/id"))
        .and_then(Value::as_str)
        .map(String::from);
    Some(Status {
        model,
        context: context.filter(|c| *c > 0),
        window: number(&["context_window", "context_window_size"]).map(|w| w as u64),
        percent: number(&["context_window", "used_percentage"]),
        cost_usd: number(&["cost", "total_cost_usd"]),
        five_hour: number(&["rate_limits", "five_hour", "used_percentage"]),
        seven_day: number(&["rate_limits", "seven_day", "used_percentage"]),
        source: Source::StatusLine,
    })
}

/// The status the end of a transcript gives: the last assistant line's usage and model.
/// Subagent lines are skipped, since they carry their own context.
pub fn from_transcript_tail(text: &str) -> Option<Status> {
    text.lines().rev().filter(|line| line.contains("\"usage\"")).find_map(|line| {
        let value: Value = serde_json::from_str(line).ok()?;
        if value.get("type").and_then(Value::as_str) != Some("assistant")
            || value.get("isSidechain").and_then(Value::as_bool) == Some(true)
        {
            return None;
        }
        let message = value.get("message")?;
        let used = input_tokens(message.get("usage")?);
        let model = message.get("model").and_then(Value::as_str).map(String::from);
        Some(Status {
            model,
            context: Some(used),
            window: None,
            percent: None,
            cost_usd: None,
            five_hour: None,
            seven_day: None,
            source: Source::Transcript,
        })
    })
}

fn input_tokens(usage: &Value) -> u64 {
    ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
        .iter()
        .filter_map(|key| usage.get(key).and_then(Value::as_u64))
        .sum()
}

/// The status of a session: its saved status line when there is one, else the transcript's.
pub fn read(statusline: &Path, claude_session: Option<&str>, transcript: &Path) -> Option<Status> {
    let saved = claude_session
        .filter(|id| !id.is_empty() && !id.contains(['/', '\\', '.']))
        .and_then(|id| std::fs::read_to_string(statusline.join(format!("{id}.json"))).ok())
        .and_then(|json| from_statusline(&json));
    saved.or_else(|| tail(transcript).and_then(|text| from_transcript_tail(&text)))
}

/// The last `TAIL` bytes of a file, from its first whole line.
fn tail(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(match (start, text.find('\n')) {
        (0, _) => text.into_owned(),
        (_, Some(newline)) => text[newline + 1..].to_string(),
        (_, None) => String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = r#"{"saved_ms":1,"config_dir":"","data":{"session_id":"s",
        "model":{"id":"claude-opus-5-5","display_name":"Opus 5.5"},
        "cost":{"total_cost_usd":89.534},
        "context_window":{"context_window_size":1000000,"used_percentage":45,
          "current_usage":{"input_tokens":2,"output_tokens":671,
            "cache_creation_input_tokens":3040,"cache_read_input_tokens":449865}},
        "rate_limits":{"five_hour":{"used_percentage":12},"seven_day":{"used_percentage":8}}}}"#;

    #[test]
    fn the_status_line_file_gives_every_number() {
        let status = from_statusline(SAVED).unwrap();
        assert_eq!(status.context, Some(452_907));
        assert_eq!(status.window, Some(1_000_000));
        assert_eq!(status.source, Source::StatusLine);
        assert_eq!(
            status.chips(),
            ["Opus 5.5", "contexto 45% · 452k de 1M", "$89.53", "5 h 12%", "7 días 8%"]
        );
    }

    #[test]
    fn a_status_line_without_limits_leaves_them_out() {
        let json = r#"{"data":{"model":{"id":"m"},"context_window":{"used_percentage":3}}}"#;
        assert_eq!(from_statusline(json).unwrap().chips(), ["m", "contexto 3%"]);
        assert_eq!(from_statusline("not json"), None);
    }

    #[test]
    fn the_transcript_gives_the_last_main_assistant_usage() {
        let tail = [
            r#"{"type":"assistant","message":{"model":"claude-a","usage":{"input_tokens":1,"cache_read_input_tokens":99}}}"#,
            r#"{"type":"user","message":{"content":"hola"}}"#,
            r#"{"type":"assistant","isSidechain":true,"message":{"model":"sub","usage":{"input_tokens":5}}}"#,
        ]
        .join("\n");
        let status = from_transcript_tail(&tail).unwrap();
        assert_eq!(status.model.as_deref(), Some("claude-a"));
        assert_eq!(status.context, Some(100));
        assert_eq!(status.source, Source::Transcript);
        assert_eq!(status.chips(), ["claude-a", "contexto 100"]);
        assert_eq!(from_transcript_tail("{\"type\":\"user\"}"), None);
    }

    #[test]
    fn a_missing_status_line_falls_back_to_the_transcript() {
        let dir = std::env::temp_dir().join(format!("hangar-next-status-{}", std::process::id()));
        let lines = dir.join("statusline");
        std::fs::create_dir_all(&lines).unwrap();
        let transcript = dir.join("t.jsonl");
        std::fs::write(
            &transcript,
            "{\"type\":\"assistant\",\"message\":{\"model\":\"m\",\"usage\":{\"input_tokens\":7}}}\n",
        )
        .unwrap();
        let fallback = read(&lines, Some("abc"), &transcript).unwrap();
        assert_eq!(fallback.source, Source::Transcript);
        std::fs::write(lines.join("abc.json"), SAVED).unwrap();
        assert_eq!(read(&lines, Some("abc"), &transcript).unwrap().source, Source::StatusLine);
        assert_eq!(read(&lines, Some("../abc"), &transcript).unwrap().source, Source::Transcript);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn token_counts_read_short() {
        assert_eq!(tokens(850), "850");
        assert_eq!(tokens(452_907), "452k");
        assert_eq!(tokens(200_000), "200k");
        assert_eq!(tokens(1_000_000), "1M");
        assert_eq!(tokens(1_500_000), "1.5M");
    }
}
