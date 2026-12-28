//! The work a session started beside its conversation: subagents and background commands.
//!
//! Claude Code writes each subagent's conversation to its own transcript next to the
//! session's: `<project>/<session id>/subagents/agent-<agent id>.jsonl`, with an
//! `agent-<agent id>.meta.json` beside it that names the tool call that started it
//! (`toolUseId`), its type, its one-line description and whether it finished. Every line of
//! that transcript is marked `isSidechain`, which is why a subagent is followed with
//! [`crate::Follower::open_subagent`].
//!
//! A background command is a `Bash` call whose answer starts with "Command running in
//! background with ID: <id>. Output is being written to: <path>", which is all a client needs
//! to show it and tail its output.

use crate::harness::TaskNote;
use serde::Deserialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// One subagent of a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subagent {
    pub agent_id: String,
    /// Its own transcript.
    pub transcript: PathBuf,
    /// The parent's tool call that started it, which is how a turn links to it.
    pub tool_use_id: Option<String>,
    /// `Plan`, `Explore`, `general-purpose`, or a custom agent's name.
    pub agent_type: Option<String>,
    pub description: Option<String>,
    pub finished: bool,
    /// Started in the background, so the parent kept working while it ran.
    pub background: bool,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Meta {
    pub agent_type: Option<String>,
    pub description: Option<String>,
    tool_use_id: Option<String>,
    /// The subagent that started this one.
    pub parent_agent_id: Option<String>,
    pub finished: Option<bool>,
    request_shape: Option<String>,
}

/// What the meta file of `agent_id` says, or nothing when it cannot be read.
pub(crate) fn meta_of(folder: &Path, agent_id: &str) -> Meta {
    fs::read_to_string(folder.join(format!("agent-{agent_id}.meta.json")))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The subagents of the session whose transcript is `transcript`, oldest file name first.
///
/// A missing folder means none; a meta file that cannot be read leaves only the transcript.
pub fn subagents_of(transcript: &Path) -> io::Result<Vec<Subagent>> {
    let Some(stem) = transcript.file_stem() else { return Ok(Vec::new()) };
    let folder = transcript.with_file_name(stem).join("subagents");
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
        let Some(agent_id) = name
            .as_deref()
            .and_then(|name| name.strip_prefix("agent-"))
            .and_then(|rest| rest.strip_suffix(".jsonl"))
        else {
            continue;
        };
        let meta = meta_of(&folder, agent_id);
        found.push(Subagent {
            agent_id: agent_id.to_string(),
            transcript: path.clone(),
            tool_use_id: meta.tool_use_id,
            agent_type: meta.agent_type,
            description: meta.description,
            finished: meta.finished == Some(true),
            background: meta.request_shape.as_deref() == Some("background"),
        });
    }
    found.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));
    Ok(found)
}

/// A command the agent left running in the background.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Background {
    pub id: String,
    /// Where its output goes, to tail it.
    pub output: PathBuf,
}

/// The notification that says a task ended, the newest when there are several: joined by
/// the task's own id (a command's `backgroundTaskId`, a subagent's `agentId`) or by the call
/// that started it.
///
/// A task's state comes from what Claude Code says, not from how recently its output file
/// changed, so a quiet build is not taken for finished.
pub fn ending<'a>(
    notes: impl Iterator<Item = &'a TaskNote>,
    task_id: &str,
    tool_use_id: Option<&str>,
) -> Option<&'a TaskNote> {
    let by_call = |note: &TaskNote| {
        tool_use_id.is_some_and(|call| !call.is_empty() && note.tool_use_id == call)
    };
    notes.filter(|note| (!task_id.is_empty() && note.task_id == task_id) || by_call(note)).last()
}

/// The background command a tool answer announces, if it announces one.
pub fn background_in(result: &str) -> Option<Background> {
    let rest = result.strip_prefix("Command running in background with ID: ")?;
    let (id, rest) = rest.split_once('.')?;
    let output = rest.trim_start().strip_prefix("Output is being written to: ")?;
    // The path ends a sentence: "...written to: C:\t\b1.output. You will be notified".
    let output = output.lines().next()?.split(". ").next()?.trim();
    let output = output.strip_suffix('.').unwrap_or(output);
    Some(Background { id: id.trim().to_string(), output: PathBuf::from(output) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subagents_are_found_beside_the_session_with_their_meta() {
        let dir = std::env::temp_dir().join(format!("hangar-chat-tasks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let folder = dir.join("s1").join("subagents");
        fs::create_dir_all(&folder).unwrap();
        let session = dir.join("s1.jsonl");
        fs::write(&session, "").unwrap();
        fs::write(folder.join("agent-b2.jsonl"), "").unwrap();
        fs::write(folder.join("agent-a1.jsonl"), "").unwrap();
        fs::write(
            folder.join("agent-a1.meta.json"),
            r#"{"agentType":"Plan","description":"Plan it","toolUseId":"toolu_9","finished":true,"requestShape":"background"}"#,
        )
        .unwrap();
        fs::write(folder.join("agent-b2.meta.json"), "not json").unwrap();
        fs::write(folder.join("notes.txt"), "").unwrap();

        let found = subagents_of(&session).unwrap();
        assert_eq!(found.len(), 2, "{found:#?}");
        assert_eq!(
            found[0],
            Subagent {
                agent_id: "a1".into(),
                transcript: folder.join("agent-a1.jsonl"),
                tool_use_id: Some("toolu_9".into()),
                agent_type: Some("Plan".into()),
                description: Some("Plan it".into()),
                finished: true,
                background: true,
            }
        );
        assert_eq!(found[1].agent_id, "b2");
        assert_eq!(found[1].tool_use_id, None, "a bad meta file leaves the transcript usable");
        assert!(subagents_of(&dir.join("none.jsonl")).unwrap().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_task_ends_where_its_newest_notification_names_it() {
        use crate::harness::TaskStatus;
        let note = |task: &str, call: &str, status: TaskStatus| TaskNote {
            task_id: task.into(),
            tool_use_id: call.into(),
            output_file: String::new(),
            status,
            summary: String::new(),
            result: String::new(),
        };
        let notes = [
            note("b1", "toolu_1", TaskStatus::Failed),
            note("a9", "", TaskStatus::Completed),
            note("b1", "toolu_1", TaskStatus::Completed),
        ];
        let found = ending(notes.iter(), "b1", None).unwrap();
        assert_eq!(found.status, TaskStatus::Completed, "the newest one wins");
        assert!(
            ending(notes.iter(), "zz", Some("toolu_1")).is_some(),
            "by the call that started it"
        );
        assert!(ending(notes.iter(), "a9", None).is_some());
        assert!(ending(notes.iter(), "", Some("")).is_none(), "empty ids join nothing");
    }

    #[test]
    fn a_background_command_is_read_from_its_answer() {
        let said = "Command running in background with ID: bdgjmo8fh. Output is being written \
                    to: C:\\Temp\\tasks\\bdgjmo8fh.output. You will be notified when it \
                    completes\nmore text";
        assert_eq!(
            background_in(said),
            Some(Background {
                id: "bdgjmo8fh".into(),
                output: PathBuf::from("C:\\Temp\\tasks\\bdgjmo8fh.output"),
            })
        );
        assert_eq!(background_in("ok"), None);
    }
}
