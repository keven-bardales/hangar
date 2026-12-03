//! How much of its context window a session has used, what it cost and how close its account
//! is to a rate limit.
//!
//! The best source is Claude Code's own status line input: the user's `statusLine` command
//! saves the JSON Claude Code hands it to `<state>/statusline/<Claude session id>.json`
//! (`{"saved_ms": …, "data": {…}}`). When that file is missing, the context used comes from the
//! `message.usage` of the last reply in the transcript, which says nothing about cost or limits.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// How much of a transcript's end is searched for the last reply's usage.
const TRANSCRIPT_TAIL: u64 = 512 * 1024;

/// Where the status line copy came from.
pub const FROM_STATUSLINE: &str = "statusline";
pub const FROM_TRANSCRIPT: &str = "transcript";

/// What a session has used. Every field but `source` is optional: each source knows only part.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Usage {
    /// [`FROM_STATUSLINE`] or [`FROM_TRANSCRIPT`].
    pub source: String,
    /// When the source was written, in milliseconds since the epoch; 0 when unknown.
    #[serde(default)]
    pub at_ms: u64,
    /// The model's name as Claude Code shows it ("Opus 5.5"), or its id from a transcript.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Tokens in the context window right now: input plus cache reads and writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    /// The window's size in tokens, when the status line said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// How full the window is, 0 to 100, as Claude Code computed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_percent: Option<u8>,
    /// What the session cost so far, in US cents, rounded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_cents: Option<u64>,
    /// The account's rate limits, as the status line listed them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<Limit>,
}

/// One rate limit window of the account, such as `five_hour` or `seven_day`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Limit {
    pub name: String,
    /// 0 to 100.
    pub used_percent: u8,
    /// When it resets, in seconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
}

/// The folder the status line copies are saved in.
pub fn statusline_dir() -> PathBuf {
    crate::config::state_dir().join("statusline")
}

/// The status line copy of a Claude Code session, when one was saved.
pub fn statusline_file(dir: &Path, claude_session: &str) -> PathBuf {
    dir.join(format!("{claude_session}.json"))
}

/// Reads a saved status line copy, or a bare status line JSON.
pub fn from_statusline(text: &str) -> Option<Usage> {
    let saved: Value = serde_json::from_str(text).ok()?;
    let data = saved.get("data").filter(|d| d.is_object()).unwrap_or(&saved);
    if !data.is_object() {
        return None;
    }
    let window = &data["context_window"];
    let current = &window["current_usage"];
    let context_tokens = current.is_object().then(|| context_of(current));
    let limits = data["rate_limits"]
        .as_object()
        .map(|limits| {
            limits
                .iter()
                .filter_map(|(name, limit)| {
                    Some(Limit {
                        name: name.clone(),
                        used_percent: percent(&limit["used_percentage"])?,
                        resets_at: limit["resets_at"].as_u64(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Usage {
        source: FROM_STATUSLINE.into(),
        at_ms: saved["saved_ms"].as_u64().unwrap_or(0),
        model: data["model"]["display_name"]
            .as_str()
            .or_else(|| data["model"]["id"].as_str())
            .map(String::from),
        context_tokens,
        context_window: window["context_window_size"].as_u64(),
        context_percent: percent(&window["used_percentage"]),
        cost_cents: data["cost"]["total_cost_usd"]
            .as_f64()
            .filter(|usd| usd.is_finite() && *usd >= 0.0)
            .map(|usd| (usd * 100.0).round() as u64),
        limits,
    })
}

/// The context used by the last main-conversation reply in a piece of transcript.
pub fn from_transcript(jsonl: &str) -> Option<Usage> {
    jsonl.lines().rev().find_map(|line| {
        let line = line.trim();
        if !line.starts_with('{') || !line.contains("\"usage\"") {
            return None;
        }
        let value: Value = serde_json::from_str(line).ok()?;
        if value["type"] != "assistant" || value["isSidechain"] == true {
            return None;
        }
        let usage = value["message"].get("usage").filter(|u| u.is_object())?;
        Some(Usage {
            source: FROM_TRANSCRIPT.into(),
            model: value["message"]["model"].as_str().map(String::from),
            context_tokens: Some(context_of(usage)),
            ..Usage::default()
        })
    })
}

/// [`from_statusline`] on the saved copy for `claude_session` in `dir`.
pub fn read_statusline(dir: &Path, claude_session: &str) -> Option<Usage> {
    from_statusline(&std::fs::read_to_string(statusline_file(dir, claude_session)).ok()?)
}

/// [`from_transcript`] on the end of a transcript file, dated by its modification time.
pub fn read_transcript(path: &Path) -> Option<Usage> {
    let meta = std::fs::metadata(path).ok()?;
    let (text, _) = crate::chat::tail(path, meta.len(), TRANSCRIPT_TAIL).ok()?;
    let mut usage = from_transcript(&text)?;
    usage.at_ms = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Some(usage)
}

fn context_of(usage: &Value) -> u64 {
    ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
        .iter()
        .filter_map(|field| usage[field].as_u64())
        .sum()
}

fn percent(value: &Value) -> Option<u8> {
    let number = value.as_f64()?;
    number.is_finite().then(|| number.clamp(0.0, 100.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy the status line tee saved, shortened from a real one.
    const STATUSLINE: &str = r#"{"saved_ms":1795843553114,"config_dir":"","data":{
        "session_id":"ae6adc29","model":{"id":"claude-opus-5-5","display_name":"Opus 5.5"},
        "cost":{"total_cost_usd":69.7412066,"total_duration_ms":4356157},
        "context_window":{"total_input_tokens":439508,"context_window_size":1000000,
          "current_usage":{"input_tokens":2,"output_tokens":659,
            "cache_creation_input_tokens":2919,"cache_read_input_tokens":436587},
          "used_percentage":44,"remaining_percentage":56},
        "rate_limits":{"seven_day":{"used_percentage":7,"resets_at":1795993200}}}}"#;

    #[test]
    fn a_saved_status_line_gives_context_cost_model_and_limits() {
        let usage = from_statusline(STATUSLINE).unwrap();
        assert_eq!(
            usage,
            Usage {
                source: FROM_STATUSLINE.into(),
                at_ms: 1795843553114,
                model: Some("Opus 5.5".into()),
                context_tokens: Some(2 + 2919 + 436587),
                context_window: Some(1_000_000),
                context_percent: Some(44),
                cost_cents: Some(6974),
                limits: vec![Limit {
                    name: "seven_day".into(),
                    used_percent: 7,
                    resets_at: Some(1795993200)
                }],
            }
        );
        assert!(from_statusline("not json").is_none());
        assert!(from_statusline("[1]").is_none());
    }

    #[test]
    fn a_fixture_statusline_file_is_found_by_the_claude_session_id() {
        let dir = std::env::temp_dir().join(format!("hangar-usage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(statusline_file(&dir, "c0ffee"), STATUSLINE).unwrap();
        let read = read_statusline(&dir, "c0ffee");
        let missing = read_statusline(&dir, "other");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read.and_then(|u| u.context_percent), Some(44));
        assert!(missing.is_none());
    }

    #[test]
    fn a_fixture_transcript_gives_the_context_of_its_last_main_reply() {
        let jsonl = r#"{"type":"user","message":{"role":"user","content":"hola"}}
{"type":"assistant","message":{"model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":200,"cache_read_input_tokens":3000,"output_tokens":5}}}
{"type":"assistant","isSidechain":true,"message":{"usage":{"input_tokens":999999}}}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"\"usage\" en texto"}]}}
no es json "usage"
"#;
        let usage = from_transcript(jsonl).unwrap();
        assert_eq!(usage.source, FROM_TRANSCRIPT);
        assert_eq!(usage.context_tokens, Some(3210));
        assert_eq!(usage.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!((usage.cost_cents, usage.context_window), (None, None));
        assert!(from_transcript("{\"type\":\"user\"}").is_none());

        let dir = std::env::temp_dir().join(format!("hangar-usage-tx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s.jsonl");
        std::fs::write(&file, jsonl).unwrap();
        let read = read_transcript(&file);
        let _ = std::fs::remove_dir_all(&dir);
        let read = read.unwrap();
        assert_eq!(read.context_tokens, Some(3210));
        assert!(read.at_ms > 0, "dated by the file");
    }
}
