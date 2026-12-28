//! What a subagent is doing, read from its own transcript, for the "Subagentes" sidebar: how
//! many tools it ran, its newest action in one readable line ("Bash · cargo test", "Read ·
//! app/chat.rs"), the first line of its final report and how long it has been at it.
//!
//! The transcript is the one [`crate::tasks::subagents_of`] finds. Only assistant lines count:
//! the prompt, the tool answers and Claude Code's hook notes say nothing about what it does.

use serde_json::Value;
use std::io;
use std::path::Path;

/// The longest a one-line action or report is kept, in characters.
const LINE_CHARS: usize = 120;

/// A subagent's work as its transcript tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// Tool calls it made.
    pub tools: usize,
    /// Its newest step: the last tool call as one line, or the first line of its last text.
    pub doing: Option<String>,
    /// The first line of its last text, which is its report once it finished.
    pub report: Option<String>,
    /// The first and the newest time the transcript wrote, as it wrote them.
    pub started: Option<String>,
    pub last: Option<String>,
}

impl Activity {
    /// "trabajando 3 min" while it runs, counted to `now` (seconds since the epoch), or
    /// "terminó en 12 min" from its first line to its last once it ended. `None` without times.
    pub fn timing(&self, running: bool, now: i64) -> Option<String> {
        let span = duration_words(self.span(running, now)?);
        Some(match running {
            true => format!("trabajando {span}"),
            false => format!("terminó en {span}"),
        })
    }

    /// Adds what the transcript's next line says.
    pub fn absorb(&mut self, line: &str) {
        let Ok(value) = serde_json::from_str::<Value>(line) else { return };
        if let Some(at) = value.get("timestamp").and_then(Value::as_str) {
            if self.started.is_none() {
                self.started = Some(at.to_string());
            }
            self.last = Some(at.to_string());
        }
        if value.get("type").and_then(Value::as_str) != Some("assistant") {
            return;
        }
        let blocks = value.pointer("/message/content").and_then(Value::as_array);
        for block in blocks.into_iter().flatten() {
            match block.get("type").and_then(Value::as_str) {
                Some("tool_use") => {
                    self.tools += 1;
                    let name = block.get("name").and_then(Value::as_str).unwrap_or("herramienta");
                    self.doing = Some(action(name, block.get("input").unwrap_or(&Value::Null)));
                }
                Some("text") => {
                    let said = block.get("text").and_then(Value::as_str).and_then(first_line);
                    if let Some(said) = said {
                        self.doing = Some(said.clone());
                        self.report = Some(said);
                    }
                }
                _ => {}
            }
        }
    }

    /// Seconds it has been working until `now`, or took from its first line to its last.
    pub fn span(&self, running: bool, now: i64) -> Option<i64> {
        let started = seconds(self.started.as_deref()?)?;
        let end = match running {
            true => now,
            false => seconds(self.last.as_deref()?)?,
        };
        Some((end - started).max(0))
    }
}

/// The activity of a whole transcript, one JSON object per line; lines that do not parse are
/// skipped, as a line still being written is.
pub fn activity(jsonl: &str) -> Activity {
    let mut found = Activity::default();
    for line in jsonl.lines().map(str::trim).filter(|l| !l.is_empty()) {
        found.absorb(line);
    }
    found
}

/// [`activity`] of the transcript at `path`.
pub fn activity_of(path: &Path) -> io::Result<Activity> {
    Ok(activity(&std::fs::read_to_string(path)?))
}

/// A tool call in one line: the tool, then what it works on.
pub fn action(name: &str, input: &Value) -> String {
    let field = |key: &str| input.get(key).and_then(Value::as_str).and_then(first_line);
    let what = match name {
        "Bash" | "PowerShell" => field("command"),
        "Read" | "Edit" | "Write" | "MultiEdit" => field("file_path").map(|p| short_path(&p)),
        "NotebookEdit" => field("notebook_path").map(|p| short_path(&p)),
        "Grep" | "Glob" => field("pattern"),
        "WebFetch" => field("url"),
        "WebSearch" => field("query"),
        "Agent" | "Task" => field("description"),
        "Skill" => field("skill"),
        _ => None,
    };
    match what {
        Some(what) => format!("{name} · {what}"),
        None => name.to_string(),
    }
}

/// The `name` an `Agent` call gave its subagent, read from the call's input JSON.
pub fn name_in(input: &str) -> Option<String> {
    let input: Value = serde_json::from_str(input).ok()?;
    input.get("name").and_then(Value::as_str).and_then(first_line)
}

/// A span of seconds as the cards say it: "12 s", "3 min", "1 h 5 min".
pub fn duration_words(seconds: i64) -> String {
    let seconds = seconds.max(0);
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => format!("{seconds} s"),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// The first line with words in it, without Markdown's heading and bold marks, cut short.
fn first_line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line.trim_start_matches('#').trim().trim_matches('*').trim();
    if line.is_empty() {
        return None;
    }
    let mut cut: String = line.chars().take(LINE_CHARS).collect();
    if cut.len() < line.len() {
        cut.push('…');
    }
    Some(cut)
}

/// A file as its folder and name, which is enough to know it in a narrow card.
fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [.., folder, name] => format!("{folder}/{name}"),
        [name] => (*name).to_string(),
        [] => path.to_string(),
    }
}

/// Milliseconds since the epoch of a transcript time, to the second.
pub(crate) fn millis(at: &str) -> Option<u64> {
    u64::try_from(seconds(at)?).ok().map(|s| s * 1000)
}

/// Seconds since the epoch of a transcript time such as `2026-12-02T14:45:03.827Z`, which
/// Claude Code always writes in UTC.
fn seconds(at: &str) -> Option<i64> {
    let (date, time) = at.trim().split_once('T')?;
    let mut parts = date.split('-').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let hour: i64 = time.get(0..2)?.parse().ok()?;
    let minute: i64 = time.get(3..5)?.parse().ok()?;
    let second: i64 = time.get(6..8).and_then(|s| s.parse().ok()).unwrap_or(0);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days from the civil date, Howard Hinnant's algorithm.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(at: &str, blocks: &str) -> String {
        format!(
            r#"{{"isSidechain":true,"type":"assistant","timestamp":"{at}","message":{{"role":"assistant","content":[{blocks}]}}}}"#
        )
    }

    const PROMPT: &str = r#"{"isSidechain":true,"type":"user","timestamp":"2026-12-02T14:45:00.000Z","message":{"role":"user","content":"Map the chat code"}}"#;

    #[test]
    fn a_bash_call_is_its_command() {
        let lines = [
            PROMPT.to_string(),
            said(
                "2026-12-02T14:46:00.000Z",
                r#"{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"cargo test -p hangar-next\necho done","description":"Run tests"}}"#,
            ),
        ];
        let found = activity(&lines.join("\n"));
        assert_eq!(found.doing.as_deref(), Some("Bash · cargo test -p hangar-next"));
        assert_eq!(found.tools, 1);
    }

    #[test]
    fn read_and_edit_show_the_file_with_its_folder() {
        let read = said(
            "2026-12-02T14:46:00.000Z",
            r#"{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"C:\\code\\hangar\\src\\app\\chat.rs"}}"#,
        );
        assert_eq!(activity(&read).doing.as_deref(), Some("Read · app/chat.rs"));
        let edit = said(
            "2026-12-02T14:46:00.000Z",
            r#"{"type":"tool_use","id":"t2","name":"Edit","input":{"file_path":"/home/k/src/sidebar.rs","old_string":"a","new_string":"b"}}"#,
        );
        assert_eq!(activity(&edit).doing.as_deref(), Some("Edit · src/sidebar.rs"));
    }

    #[test]
    fn a_grep_call_is_its_pattern() {
        let grep = said(
            "2026-12-02T14:46:00.000Z",
            r#"{"type":"tool_use","id":"t1","name":"Grep","input":{"pattern":"fn card_view","path":"src"}}"#,
        );
        assert_eq!(activity(&grep).doing.as_deref(), Some("Grep · fn card_view"));
    }

    #[test]
    fn text_after_the_last_tool_is_what_it_does_now_and_its_report() {
        let lines = [
            PROMPT.to_string(),
            said(
                "2026-12-02T14:46:00.000Z",
                r#"{"type":"thinking","thinking":"hmm"},{"type":"tool_use","id":"t1","name":"Glob","input":{"pattern":"**/*.rs"}}"#,
            ),
            r#"{"isSidechain":true,"type":"user","timestamp":"2026-12-02T14:46:01.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"a.rs"}]}}"#.to_string(),
            said(
                "2026-12-02T14:57:00.000Z",
                r###"{"type":"text","text":"\n## **T2 is finished and covers S3.**\nMore detail."}"###,
            ),
        ];
        let found = activity(&lines.join("\n"));
        assert_eq!(found.doing.as_deref(), Some("T2 is finished and covers S3."));
        assert_eq!(found.report.as_deref(), Some("T2 is finished and covers S3."));
        assert_eq!(found.tools, 1);
    }

    #[test]
    fn tools_are_counted_across_lines_and_a_broken_line_is_skipped() {
        let call = |id: &str| {
            said(
                "2026-12-02T14:46:00.000Z",
                &format!(
                    r#"{{"type":"tool_use","id":"{id}","name":"Read","input":{{"file_path":"a.rs"}}}}"#
                ),
            )
        };
        let text = [call("1"), call("2"), "{\"type\":\"assist".to_string(), call("3")].join("\n");
        let found = activity(&text);
        assert_eq!(found.tools, 3);
        assert_eq!(found.report, None, "no text yet, no report");
    }

    #[test]
    fn elapsed_counts_to_now_while_running_and_first_to_last_once_finished() {
        let lines = [
            PROMPT.to_string(),
            said("2026-12-02T14:57:00.000Z", r#"{"type":"text","text":"Done"}"#),
        ];
        let found = activity(&lines.join("\n"));
        assert_eq!(found.started.as_deref(), Some("2026-12-02T14:45:00.000Z"));
        let started = seconds("2026-12-02T14:45:00.000Z").unwrap();
        assert_eq!(found.timing(true, started + 180).as_deref(), Some("trabajando 3 min"));
        assert_eq!(found.timing(false, started + 9999).as_deref(), Some("terminó en 12 min"));
        assert_eq!(Activity::default().timing(true, started), None);
        assert_eq!(duration_words(42), "42 s");
        assert_eq!(duration_words(3900), "1 h 5 min");
    }

    #[test]
    fn transcript_times_are_utc_seconds() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2026-12-02T14:45:03.827Z"), Some(1_796_222_703));
        assert_eq!(seconds("nonsense"), None);
    }

    #[test]
    fn the_agent_calls_name_is_read_from_its_input() {
        let input = r#"{"description":"Map the code","name":"mapper","subagent_type":"Explore"}"#;
        assert_eq!(name_in(input).as_deref(), Some("mapper"));
        assert_eq!(name_in(r#"{"description":"Map"}"#), None);
        assert_eq!(name_in("not json"), None);
    }

    #[test]
    fn a_transcript_is_read_from_its_file() {
        let dir = std::env::temp_dir().join(format!("hangar-chat-sub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent-a1.jsonl");
        std::fs::write(&path, said("2026-12-02T14:46:00.000Z", r#"{"type":"text","text":"hi"}"#))
            .unwrap();
        assert_eq!(activity_of(&path).unwrap().doing.as_deref(), Some("hi"));
        assert!(activity_of(&dir.join("none.jsonl")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
