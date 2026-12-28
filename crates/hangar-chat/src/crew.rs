//! The subagents of a session over time, for the phone's list of who is working: each one's
//! state, what it does now and since when.
//!
//! A long session holds more than a thousand subagents and a transcript of many megabytes, so
//! [`Crew`] keeps what it read: the files are followed by offset, and an ended subagent is not
//! read again unless it is one of the last to end, which a new message may start again.
//!
//! What says a subagent ended, in this order: the notification in the session's transcript (or
//! in its parent's), its meta file, and its session having started again after its last line.
//! The last one matters because an agent cut with its terminal leaves nothing written.

use crate::harness::{self, Harness, TaskStatus};
use crate::subagents::{Activity, millis};
use crate::tasks::{Meta, meta_of};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Ended subagents shown with the working ones, the last to end first.
const ENDED_SHOWN: usize = 20;
/// How long an ended one stays on the list.
const ENDED_MS: u64 = 12 * 60 * 60 * 1000;
/// A subagent that writes this long after its notification was started again.
const RESUMED_MS: u64 = 30_000;
/// A subagent whose parent ended may still be closing its last lines.
const ORPHAN_MS: u64 = 60_000;
/// How much of a file is read at a time.
const CHUNK: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Running,
    Finished,
    Failed,
    /// Stopped by someone, or cut with its session.
    Stopped,
}

impl Phase {
    pub fn slug(self) -> &'static str {
        match self {
            Phase::Running => "running",
            Phase::Finished => "finished",
            Phase::Failed => "failed",
            Phase::Stopped => "stopped",
        }
    }
}

/// One subagent as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: String,
    /// What it was asked, in the words of the call that started it.
    pub description: Option<String>,
    pub kind: Option<String>,
    /// The subagent that started it, when it was not the session's own agent.
    pub parent: Option<String>,
    pub phase: Phase,
    pub activity: Activity,
    pub started_ms: u64,
    /// When its transcript last grew.
    pub last_ms: u64,
    /// It has a subagent of its own at work, so its own silence means nothing.
    pub waiting: bool,
}

/// A file read as it grows, by whole lines.
#[derive(Default)]
struct Tail {
    at: u64,
    partial: Vec<u8>,
}

impl Tail {
    /// Hands `line` each complete line written since the last call, from the start again
    /// when the file shrank.
    fn follow(&mut self, path: &Path, mut line: impl FnMut(&str)) -> io::Result<()> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        if length < self.at {
            *self = Tail::default();
        }
        file.seek(SeekFrom::Start(self.at))?;
        loop {
            let read = (&mut file).take(CHUNK).read_to_end(&mut self.partial)?;
            self.at += read as u64;
            let Some(end) = self.partial.iter().rposition(|byte| *byte == b'\n') else {
                if read == 0 {
                    return Ok(());
                }
                continue;
            };
            let rest = self.partial.split_off(end + 1);
            let whole = std::mem::replace(&mut self.partial, rest);
            for one in whole.split(|byte| *byte == b'\n').filter(|one| !one.is_empty()) {
                line(&String::from_utf8_lossy(one));
            }
        }
    }
}

struct Known {
    meta: Meta,
    path: PathBuf,
    tail: Tail,
    activity: Activity,
    last_ms: u64,
    phase: Phase,
}

/// What a notification said, and when.
struct Ended {
    status: TaskStatus,
    at_ms: u64,
}

/// A session's subagents, followed from one read to the next.
pub struct Crew {
    transcript: PathBuf,
    folder: PathBuf,
    /// When the folder last gained a file, so it is listed again only then.
    listed: Option<SystemTime>,
    tail: Tail,
    ended: HashMap<String, Ended>,
    known: HashMap<String, Known>,
}

impl Crew {
    pub fn new(transcript: &Path) -> Crew {
        let folder = transcript.with_extension("").join("subagents");
        Crew {
            transcript: transcript.to_path_buf(),
            folder,
            listed: None,
            tail: Tail::default(),
            ended: HashMap::new(),
            known: HashMap::new(),
        }
    }

    /// The working subagents, the newest first, then the last ones to end. `alive_since_ms` is
    /// when the session's terminal started: nothing from before it still runs.
    pub fn read(&mut self, alive_since_ms: u64, now_ms: u64) -> Vec<Member> {
        self.list();
        if self.known.is_empty() {
            return Vec::new();
        }
        let recent = self.recent();
        let ended = &mut self.ended;
        // A transcript that cannot be read now is read at the next look.
        let _ = self.tail.follow(&self.transcript, |line| note(line, ended));
        for (id, known) in &mut self.known {
            if known.phase != Phase::Running && !recent.contains(id) {
                continue;
            }
            let Some(last_ms) = modified_ms(&known.path) else { continue };
            if last_ms != known.last_ms || known.tail.at == 0 {
                known.last_ms = last_ms;
                let old = last_ms < alive_since_ms && now_ms.saturating_sub(last_ms) > ENDED_MS;
                // One nobody will see is not worth reading: only its state is.
                if !old {
                    let activity = &mut known.activity;
                    let _ = known.tail.follow(&known.path, |line| {
                        activity.absorb(line);
                        note(line, ended);
                    });
                }
            }
            if known.meta.finished != Some(true) {
                known.meta = meta_of(&self.folder, id);
            }
        }
        for (id, known) in &mut self.known {
            if known.phase == Phase::Running || recent.contains(id) {
                let said = ended.get(id).filter(|e| known.last_ms <= e.at_ms + RESUMED_MS);
                known.phase = match said {
                    Some(said) => match said.status {
                        TaskStatus::Completed | TaskStatus::Other(_) => Phase::Finished,
                        TaskStatus::Failed => Phase::Failed,
                        TaskStatus::Stopped | TaskStatus::Killed => Phase::Stopped,
                    },
                    None if known.meta.finished == Some(true) => Phase::Finished,
                    None if known.last_ms < alive_since_ms => Phase::Stopped,
                    None => Phase::Running,
                };
            }
        }
        self.cut_orphans(now_ms);
        self.members(now_ms)
    }

    /// Finds the subagents started since the last look.
    fn list(&mut self) {
        let Ok(changed) = fs::metadata(&self.folder).and_then(|m| m.modified()) else { return };
        if self.listed == Some(changed) {
            return;
        }
        let Ok(entries) = fs::read_dir(&self.folder) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.strip_prefix("agent-").and_then(|rest| rest.strip_suffix(".jsonl"));
            let Some(id) = id.filter(|id| !self.known.contains_key(*id)) else { continue };
            let meta = meta_of(&self.folder, id);
            let path = entry.path();
            let known = Known {
                phase: match meta.finished {
                    Some(true) => Phase::Finished,
                    _ => Phase::Running,
                },
                last_ms: modified_ms(&path).unwrap_or(0),
                meta,
                path,
                tail: Tail::default(),
                activity: Activity::default(),
            };
            self.known.insert(id.to_string(), known);
        }
        self.listed = Some(changed);
    }

    /// The last ones to end.
    fn recent(&self) -> Vec<String> {
        let mut ended: Vec<(&String, u64)> = self
            .known
            .iter()
            .filter(|(_, known)| known.phase != Phase::Running)
            .map(|(id, known)| (id, known.last_ms))
            .collect();
        ended.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        ended.into_iter().take(ENDED_SHOWN).map(|(id, _)| id.clone()).collect()
    }

    /// A subagent stops with the one that started it.
    fn cut_orphans(&mut self, now_ms: u64) {
        loop {
            let lost: Vec<String> = self
                .known
                .iter()
                .filter(|(_, known)| known.phase == Phase::Running)
                .filter(|(_, known)| now_ms.saturating_sub(known.last_ms) > ORPHAN_MS)
                .filter(|(_, known)| {
                    let parent = known.meta.parent_agent_id.as_deref();
                    parent
                        .and_then(|id| self.known.get(id))
                        .is_some_and(|parent| parent.phase != Phase::Running)
                })
                .map(|(id, _)| id.clone())
                .collect();
            if lost.is_empty() {
                return;
            }
            for id in lost {
                if let Some(known) = self.known.get_mut(&id) {
                    known.phase = Phase::Stopped;
                }
            }
        }
    }

    fn members(&self, now_ms: u64) -> Vec<Member> {
        let recent = self.recent();
        let mut members: Vec<Member> = self
            .known
            .iter()
            .filter(|(id, known)| {
                known.phase == Phase::Running
                    || (recent.contains(id) && now_ms.saturating_sub(known.last_ms) <= ENDED_MS)
            })
            .map(|(id, known)| Member {
                id: id.clone(),
                description: known.meta.description.clone(),
                kind: known.meta.agent_type.clone(),
                parent: known.meta.parent_agent_id.clone(),
                phase: known.phase,
                started_ms: known
                    .activity
                    .started
                    .as_deref()
                    .and_then(millis)
                    .unwrap_or(known.last_ms),
                activity: known.activity.clone(),
                last_ms: known.last_ms,
                waiting: self.known.values().any(|other| {
                    other.phase == Phase::Running
                        && other.meta.parent_agent_id.as_deref() == Some(id)
                }),
            })
            .collect();
        members.sort_by(|a, b| {
            let working = |m: &Member| m.phase == Phase::Running;
            let when = |m: &Member| if working(m) { m.started_ms } else { m.last_ms };
            working(b)
                .cmp(&working(a))
                .then_with(|| when(b).cmp(&when(a)))
                .then_with(|| a.id.cmp(&b.id))
        });
        members
    }
}

/// Files what a transcript line says of a task that ended.
fn note(line: &str, ended: &mut HashMap<String, Ended>) {
    if !line.contains("<task-notification>") {
        return;
    }
    let Ok(value) = serde_json::from_str::<Value>(line) else { return };
    let kind = value.get("type").and_then(Value::as_str);
    let text = match kind {
        Some("user") => value.pointer("/message/content"),
        Some("queue-operation") => value.get("content"),
        _ => None,
    };
    let Some(text) = text.and_then(Value::as_str) else { return };
    let Some(Harness::TaskNotification(said)) = harness::classify(text, false) else { return };
    let at_ms = value.get("timestamp").and_then(Value::as_str).and_then(millis).unwrap_or(0);
    if !said.task_id.is_empty() {
        ended.insert(said.task_id, Ended { status: said.status, at_ms });
    }
}

fn modified_ms(path: &Path) -> Option<u64> {
    let at = fs::metadata(path).ok()?.modified().ok()?;
    let since = at.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A session's folder in the temporary one, removed at the end.
    struct Session(PathBuf);

    impl Session {
        fn new(name: &str) -> Session {
            let root =
                std::env::temp_dir().join(format!("hangar-crew-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("s1").join("subagents")).unwrap();
            fs::write(root.join("s1.jsonl"), "").unwrap();
            Session(root)
        }

        fn transcript(&self) -> PathBuf {
            self.0.join("s1.jsonl")
        }

        fn agent(&self, id: &str, meta: &str) {
            let folder = self.0.join("s1").join("subagents");
            fs::write(folder.join(format!("agent-{id}.meta.json")), meta).unwrap();
            self.works(id, "2026-12-26T19:06:04.000Z", "cargo test");
        }

        fn works(&self, id: &str, at: &str, command: &str) {
            let path = self.0.join("s1").join("subagents").join(format!("agent-{id}.jsonl"));
            append(
                &path,
                &format!(
                    r#"{{"type":"assistant","timestamp":"{at}","message":{{"content":[{{"type":"tool_use","name":"Bash","input":{{"command":"{command}"}}}}]}}}}"#
                ),
            );
        }

        /// Dates an agent's transcript `ago_ms` before now.
        fn quiet(&self, id: &str, ago_ms: u64) {
            let path = self.0.join("s1").join("subagents").join(format!("agent-{id}.jsonl"));
            let at = SystemTime::now() - std::time::Duration::from_millis(ago_ms);
            File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
        }

        fn ends(&self, id: &str, status: &str, at: &str) {
            append(
                &self.transcript(),
                &format!(
                    r#"{{"type":"user","timestamp":"{at}","message":{{"role":"user","content":"<task-notification>\n<task-id>{id}</task-id>\n<status>{status}</status>\n<summary>Agent \"x\" ended</summary>\n</task-notification>"}}}}"#
                ),
            );
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn append(path: &Path, line: &str) {
        let mut file = File::options().create(true).append(true).open(path).unwrap();
        writeln!(file, "{line}").unwrap();
    }

    fn now() -> u64 {
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as u64
    }

    fn phases(members: &[Member]) -> Vec<(&str, Phase)> {
        members.iter().map(|m| (m.id.as_str(), m.phase)).collect()
    }

    const LATER: &str = "2099-01-01T00:00:00.000Z";

    #[test]
    fn a_working_subagent_says_what_it_does_and_since_when() {
        let session = Session::new("works");
        session.agent("a1", r#"{"agentType":"Plan","description":"Plan it"}"#);
        let mut crew = Crew::new(&session.transcript());
        let found = crew.read(0, now());
        assert_eq!(phases(&found), [("a1", Phase::Running)]);
        assert_eq!(found[0].description.as_deref(), Some("Plan it"));
        assert_eq!(found[0].started_ms, millis("2026-12-26T19:06:04.000Z").unwrap());
        assert_eq!(found[0].activity.doing.as_deref(), Some("Bash · cargo test"));

        session.works("a1", "2026-12-26T19:07:00.000Z", "git push");
        session.quiet("a1", 5);
        let found = crew.read(0, now());
        assert_eq!(found[0].activity.doing.as_deref(), Some("Bash · git push"));
        assert_eq!(found[0].activity.tools, 2, "only the new line was counted");
    }

    #[test]
    fn a_notification_ends_it_until_it_works_again() {
        let session = Session::new("ends");
        session.agent("a1", "{}");
        session.agent("a2", "{}");
        let mut crew = Crew::new(&session.transcript());
        session.ends("a1", "killed", LATER);
        session.ends("a2", "completed", "2026-12-26T19:08:00.000Z");
        let found = crew.read(0, now());
        assert_eq!(phases(&found), [("a2", Phase::Running), ("a1", Phase::Stopped)]);
    }

    #[test]
    fn one_that_was_quiet_when_its_session_started_again_is_not_working() {
        let session = Session::new("cut");
        session.agent("a1", "{}");
        session.agent("a2", r#"{"finished":true}"#);
        session.quiet("a1", 60_000);
        let mut crew = Crew::new(&session.transcript());
        let found = crew.read(now() - 30_000, now());
        assert_eq!(phases(&found), [("a2", Phase::Finished), ("a1", Phase::Stopped)]);
    }

    #[test]
    fn a_subagent_of_one_that_ended_ended_too_and_a_parent_waits_for_its_own() {
        let session = Session::new("nested");
        session.agent("p1", "{}");
        session.agent("c1", r#"{"parentAgentId":"p1"}"#);
        session.agent("p2", "{}");
        session.agent("c2", r#"{"parentAgentId":"p2"}"#);
        session.quiet("c1", 120_000);
        session.ends("p1", "killed", LATER);
        let mut crew = Crew::new(&session.transcript());
        let found = crew.read(0, now());
        let of = |id: &str| found.iter().find(|m| m.id == id).unwrap();
        assert_eq!(of("c1").phase, Phase::Stopped);
        assert_eq!(of("c2").phase, Phase::Running);
        assert!(of("p2").waiting && !of("c2").waiting);
    }

    #[test]
    fn one_that_ended_long_ago_is_left_out_and_a_new_one_appears() {
        let session = Session::new("old");
        session.agent("a1", r#"{"finished":true}"#);
        session.quiet("a1", ENDED_MS + 60_000);
        let mut crew = Crew::new(&session.transcript());
        assert!(crew.read(0, now()).is_empty());
        std::thread::sleep(std::time::Duration::from_millis(20));
        session.agent("a2", "{}");
        assert_eq!(phases(&crew.read(0, now())), [("a2", Phase::Running)]);
    }

    #[test]
    fn a_session_with_no_subagents_has_none() {
        let mut crew = Crew::new(Path::new("/nowhere/s1.jsonl"));
        assert!(crew.read(0, now()).is_empty());
    }
}
