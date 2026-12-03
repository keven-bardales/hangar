//! Lines Claude Code writes into the transcript that neither he nor the model wrote.
//!
//! The harness (the program around the model, which runs tools and feeds results back) files
//! task notifications, slash command echoes, shell mode and command output under his role. A
//! client that drew them as his messages would show five lines of XML under "vos" for every
//! background task that finished, so each one is read here into a kind the clients draw as a
//! compact row. Which texts count as harness is `hangar_core::chat::is_harness_text`, shared
//! with the phone so both agree on what he said.

use hangar_core::chat::is_harness_text;

/// What a background task ended as, as its notification says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    Completed,
    Failed,
    Stopped,
    Killed,
    /// A status this build does not know, kept as written.
    Other(String),
}

impl TaskStatus {
    fn of(said: &str) -> TaskStatus {
        match said.trim() {
            "completed" => TaskStatus::Completed,
            "failed" => TaskStatus::Failed,
            "stopped" => TaskStatus::Stopped,
            "killed" => TaskStatus::Killed,
            other => TaskStatus::Other(other.to_string()),
        }
    }

    /// Whether the task went wrong, which the row marks with the danger colour.
    pub fn failed(&self) -> bool {
        matches!(self, TaskStatus::Failed | TaskStatus::Killed)
    }

    /// The word the row ends with, in Spanish.
    pub fn label(&self) -> &str {
        match self {
            TaskStatus::Completed => "terminó",
            TaskStatus::Failed => "falló",
            TaskStatus::Stopped => "se detuvo",
            TaskStatus::Killed => "lo cortaron",
            TaskStatus::Other(said) => said,
        }
    }
}

/// A `<task-notification>`: a background command or subagent finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskNote {
    /// The command's `backgroundTaskId` or the subagent's `agentId`.
    pub task_id: String,
    /// The call that started it.
    pub tool_use_id: String,
    pub output_file: String,
    pub status: TaskStatus,
    pub summary: String,
    /// A subagent's final answer, when the notification carries it.
    pub result: String,
}

impl TaskNote {
    /// What a notification row names: the command or description its summary quotes
    /// (`Background command "cargo test" completed` is `cargo test`), else the summary,
    /// else the task's id.
    pub fn title(&self) -> String {
        let quoted = self.summary.split_once('"').and_then(|(_, rest)| rest.rsplit_once('"'));
        match quoted {
            Some((inside, _)) if !inside.trim().is_empty() => inside.trim().to_string(),
            _ if !self.summary.is_empty() => self.summary.clone(),
            _ => format!("tarea {}", self.task_id),
        }
    }
}

/// One harness line, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Harness {
    TaskNotification(TaskNote),
    /// He typed a slash command: `/loop 5m /foo`.
    SlashCommand {
        name: String,
        args: String,
    },
    /// He typed `!` in the box: what he ran.
    Shell {
        input: String,
    },
    /// What a shell mode command printed.
    ShellOutput {
        stdout: String,
        stderr: String,
    },
    /// What a local command such as `/cost` printed.
    CommandOutput(String),
    /// He pressed Esc while the agent worked.
    Interrupted,
    /// A compaction boundary, with the context size before and after when known.
    Compaction {
        before: Option<u64>,
        after: Option<u64>,
    },
    /// The summary that opens the conversation after a compaction.
    CompactSummary(String),
    /// Any other single `<tag>…</tag>` text: shown folded so a new tag never shows raw.
    Other {
        tag: String,
        body: String,
    },
}

/// What a `user` line's text is, when the harness wrote it; `None` when he did.
///
/// `human` is the line's `origin.kind == "human"`, which newer transcripts write: a message
/// he typed that happens to look like a tag is still his.
pub fn classify(text: &str, human: bool) -> Option<Harness> {
    if human || !is_harness_text(text) {
        return None;
    }
    let text = text.trim();
    if text.starts_with("<task-notification>") {
        return Some(Harness::TaskNotification(TaskNote {
            task_id: inner(text, "task-id"),
            tool_use_id: inner(text, "tool-use-id"),
            output_file: inner(text, "output-file"),
            status: TaskStatus::of(&inner(text, "status")),
            summary: inner(text, "summary"),
            result: inner(text, "result"),
        }));
    }
    if text.starts_with("<command-message>") || text.starts_with("<command-name>") {
        let name = inner(text, "command-name");
        let name = if name.starts_with('/') || name.is_empty() { name } else { format!("/{name}") };
        return Some(Harness::SlashCommand { name, args: inner(text, "command-args") });
    }
    if text.starts_with("<local-command-stdout>") || text.starts_with("<local-command-stderr>") {
        let out = inner(text, "local-command-stdout");
        let err = inner(text, "local-command-stderr");
        return Some(Harness::CommandOutput(join(&out, &err)));
    }
    if text.starts_with("<bash-input>") {
        return Some(Harness::Shell { input: inner(text, "bash-input") });
    }
    if text.starts_with("<bash-stdout>") || text.starts_with("<bash-stderr>") {
        return Some(Harness::ShellOutput {
            stdout: inner(text, "bash-stdout"),
            stderr: inner(text, "bash-stderr"),
        });
    }
    if text.starts_with("[Request interrupted by user") {
        return Some(Harness::Interrupted);
    }
    if let Some(summary) = hangar_core::chat::compact_summary(text) {
        return Some(Harness::CompactSummary(summary));
    }
    let tag = opening_tag(text)?;
    let body = inner(text, &tag);
    Some(Harness::Other { tag, body })
}

/// The language a pasted block is drawn under, as a code block's header.
pub const PASTED: &str = "pegado";

/// His own text as it reads, for a line he typed (`origin.kind == "human"`) that Claude Code
/// still wrapped in tags: a slash command he ran comes back as `/name args`, and text he
/// pasted, which Claude Code files between `<pasted_content id="…">` tags, as a code block
/// headed [`PASTED`], so neither shows raw XML in his bubble.
pub fn human_text(text: &str) -> String {
    let trimmed = text.trim_start();
    if (trimmed.starts_with("<command-message>") || trimmed.starts_with("<command-name>"))
        && trimmed.contains("</command-name>")
    {
        let name = inner(trimmed, "command-name");
        let name = if name.starts_with('/') { name } else { format!("/{name}") };
        let args = inner(trimmed, "command-args");
        let after = ["</command-args>", "</command-name>", "</command-message>"]
            .iter()
            .filter_map(|close| trimmed.rfind(close).map(|at| at + close.len()))
            .max()
            .map_or("", |at| trimmed[at..].trim());
        let said = [name.as_str(), args.as_str(), after]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        return unwrap_pasted(&said);
    }
    unwrap_pasted(text)
}

/// Each `<pasted_content id="…">…</pasted_content…>` as a fenced block; an unclosed one runs
/// to the end.
fn unwrap_pasted(text: &str) -> String {
    const OPEN: &str = "<pasted_content";
    const CLOSE: &str = "</pasted_content";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(OPEN) {
        let Some(open_end) = rest[start..].find('>').map(|at| start + at + 1) else { break };
        out.push_str(rest[..start].trim_end());
        let inside = &rest[open_end..];
        let (body, after) = match inside.find(CLOSE) {
            Some(at) => {
                let tail = &inside[at..];
                let skip = tail.find('>').map_or(tail.len(), |end| end + 1);
                (&inside[..at], &tail[skip..])
            }
            None => (inside, ""),
        };
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str("```");
        out.push_str(PASTED);
        out.push('\n');
        for line in body.trim_matches(['\r', '\n']).lines() {
            // A fence inside the paste would close the block early; a zero-width space keeps
            // the line as written but no longer a fence.
            let bare = line.trim_start();
            if bare.starts_with("```") || bare.starts_with("~~~") {
                out.push('\u{200B}');
            }
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("```");
        let after = after.trim_start_matches(['\r', '\n']);
        if !after.trim().is_empty() {
            out.push_str("\n\n");
        }
        rest = after;
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// Whether a harness text carries nothing to show, as reminders and caveats do.
pub fn hidden(text: &str) -> bool {
    let text = text.trim_start();
    text.starts_with("<system-reminder>")
        || text.starts_with("<local-command-caveat>")
        || text.starts_with("Caveat: The messages below were generated by the user")
}

/// The text between `<name>` and `</name>`, trimmed, or nothing.
fn inner(text: &str, name: &str) -> String {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let Some(start) = text.find(&open).map(|at| at + open.len()) else { return String::new() };
    let end = text[start..].find(&close).map_or(text.len(), |at| start + at);
    text[start..end].trim().to_string()
}

fn opening_tag(text: &str) -> Option<String> {
    let rest = text.strip_prefix('<')?;
    let end = rest.find('>')?;
    let tag = &rest[..end];
    tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_').then(|| tag.to_string())
}

fn join(out: &str, err: &str) -> String {
    match (out.is_empty(), err.is_empty()) {
        (_, true) => out.to_string(),
        (true, false) => err.to_string(),
        (false, false) => format!("{out}\n{err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::{self, Block};

    #[test]
    fn a_skill_he_ran_reads_as_the_command_he_typed() {
        let typed = "<command-message>ship-ticket-web</command-message>\n<command-name>/ship-ticket-web</command-name>\n<command-args>https://x.dev/FS-855</command-args> podrias analizar";
        assert_eq!(human_text(typed), "/ship-ticket-web https://x.dev/FS-855 podrias analizar");
        let bare = "<command-name>/voice</command-name>\n<command-message>voice</command-message>\n<command-args></command-args>";
        assert_eq!(human_text(bare), "/voice");
    }

    #[test]
    fn pasted_text_becomes_a_block_and_his_words_around_it_stay() {
        let typed = "mirá esto\n\n<pasted_content id=\"e219\">\nCuenta Bancaria\n\nL 0.00\n</pasted_content id=\"e219\">\n¿lo registrás?";
        assert_eq!(
            human_text(typed),
            "mirá esto\n\n```pegado\nCuenta Bancaria\n\nL 0.00\n```\n\n¿lo registrás?"
        );
        let blocks = md::blocks(&human_text(typed));
        assert!(blocks.iter().any(|b| matches!(b,
            Block::Code { language, body } if language == PASTED && body.contains("L 0.00"))));
    }

    #[test]
    fn a_paste_with_a_fence_inside_or_no_close_stays_one_block() {
        let typed = "<pasted_content id=\"a\">\nantes\n```rust\nlet x = 1;\n```\ndespués";
        let blocks = md::blocks(&human_text(typed));
        assert_eq!(blocks.len(), 1, "{blocks:?}");
        assert!(matches!(&blocks[0], Block::Code { body, .. } if body.contains("después")));
    }

    #[test]
    fn text_with_no_tags_is_left_as_typed() {
        assert_eq!(human_text("hola <b>mundo</b>"), "hola <b>mundo</b>");
    }

    const NOTE: &str = "<task-notification>\n<task-id>b7x2k</task-id>\n<tool-use-id>toolu_01</tool-use-id>\n<output-file>C:\\t\\b7x2k.output</output-file>\n<status>completed</status>\n<summary>Background command \"cargo test\" completed (exit code 0)</summary>\n</task-notification>";

    #[test]
    fn a_task_notification_is_read_into_its_fields() {
        let Some(Harness::TaskNotification(note)) = classify(NOTE, false) else { panic!() };
        assert_eq!(note.task_id, "b7x2k");
        assert_eq!(note.tool_use_id, "toolu_01");
        assert_eq!(note.output_file, "C:\\t\\b7x2k.output");
        assert_eq!(note.status, TaskStatus::Completed);
        assert!(note.summary.starts_with("Background command"));
        assert_eq!(note.result, "");
        let failed = NOTE.replace("completed</status>", "failed</status>");
        let Some(Harness::TaskNotification(note)) = classify(&failed, false) else { panic!() };
        assert!(note.status.failed());
        assert_eq!(note.status.label(), "falló");
    }

    #[test]
    fn every_kind_of_harness_line_has_its_kind() {
        let cases: [(&str, Harness); 10] = [
            (
                "<command-message>loop</command-message>\n<command-name>/loop</command-name>\n<command-args>5m /foo</command-args>",
                Harness::SlashCommand { name: "/loop".into(), args: "5m /foo".into() },
            ),
            (
                "<command-name>cost</command-name>",
                Harness::SlashCommand { name: "/cost".into(), args: String::new() },
            ),
            (
                "<local-command-stdout>Total cost: $1.20</local-command-stdout>",
                Harness::CommandOutput("Total cost: $1.20".into()),
            ),
            ("<bash-input>cargo test</bash-input>", Harness::Shell { input: "cargo test".into() }),
            (
                "<bash-stdout>ok</bash-stdout><bash-stderr>warn</bash-stderr>",
                Harness::ShellOutput { stdout: "ok".into(), stderr: "warn".into() },
            ),
            ("[Request interrupted by user]", Harness::Interrupted),
            ("[Request interrupted by user for tool use]", Harness::Interrupted),
            (
                "This session is being continued from a previous conversation that ran out",
                Harness::CompactSummary(
                    "This session is being continued from a previous conversation that ran out"
                        .into(),
                ),
            ),
            (
                "<artifact-content-authored-by-others/>\nThe summarized conversation included \
                 Artifact content written by people other than you.\nThis session is being \
                 continued from a previous conversation that ran out of context.\n\n\
                 <system-reminder>\n<tools-used-before-summary>Bash, Read\
                 </tools-used-before-summary>\n</system-reminder>\nSummary:\n1. Intent",
                Harness::CompactSummary(
                    "This session is being continued from a previous conversation that ran out \
                     of context.\n\nSummary:\n1. Intent"
                        .into(),
                ),
            ),
            (
                "<new-thing>\n<x>1</x>\n</new-thing>",
                Harness::Other { tag: "new-thing".into(), body: "<x>1</x>".into() },
            ),
        ];
        for (text, kind) in cases {
            assert_eq!(classify(text, false), Some(kind), "{text}");
        }
    }

    #[test]
    fn a_notification_row_names_what_its_summary_quotes() {
        let Some(Harness::TaskNotification(mut note)) = classify(NOTE, false) else { panic!() };
        assert_eq!(note.title(), "cargo test");
        note.summary = "Agent finished".into();
        assert_eq!(note.title(), "Agent finished");
        note.summary.clear();
        assert_eq!(note.title(), "tarea b7x2k");
    }

    #[test]
    fn what_he_typed_stays_his() {
        assert_eq!(classify("arreglá el filtro", false), None);
        assert_eq!(classify("<b>negrita</b> en medio", false), None, "not one tag");
        assert_eq!(classify(NOTE, true), None, "origin human wins");
        assert_eq!(classify("<3 gracias", false), None);
    }

    #[test]
    fn reminders_and_caveats_are_hidden() {
        assert!(hidden("<system-reminder>x</system-reminder>"));
        assert!(hidden("<local-command-caveat>Caveat</local-command-caveat>"));
        assert!(!hidden(NOTE));
    }
}
