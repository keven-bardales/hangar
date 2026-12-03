//! Everything shared in a conversation, for the media panel: pictures pasted into a message or
//! returned by a tool (kept as where they are in the transcript, never their bytes), picture
//! files a message names, and the other files and folders it names. Screenshots taken close
//! together form a group, the way the gallery shows them.

use crate::md;
use crate::model::{Conversation, TurnId};
use crate::window::pictures_in;
use std::path::{Path, PathBuf};

/// Pictures in turns this close together (in seconds) belong to one group.
pub const GROUP_WITHIN: i64 = 60;

/// Where a shared thing is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// A picture inside a transcript line: the line's byte offset, which picture of that line,
    /// and the length of its base64 text.
    Embedded { line: u64, nth: usize, encoded_len: usize },
    /// A file or folder a message names, resolved against the worktree.
    File(PathBuf),
}

/// One thing shared in the conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    pub turn: TurnId,
    /// The turn's time, as the transcript wrote it.
    pub at: String,
    pub what: What,
}

impl Shared {
    /// Whether it is a picture, embedded or a picture file.
    pub fn picture(&self) -> bool {
        match &self.what {
            What::Embedded { .. } => true,
            What::File(path) => crate::window::is_picture_path(path),
        }
    }
}

/// Everything the conversation's turns shared, oldest first, each file once.
pub fn shared(conversation: &Conversation, cwd: &Path) -> Vec<Shared> {
    let mut found: Vec<Shared> = Vec::new();
    for entry in conversation.entries().iter().filter(|e| e.harness.is_none()) {
        let at = entry.turn.at.clone();
        let mut nth: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
        for image in &entry.images {
            let index = nth.entry(image.line).or_default();
            let what =
                What::Embedded { line: image.line, nth: *index, encoded_len: image.encoded_len };
            *index += 1;
            found.push(Shared { turn: entry.id, at: at.clone(), what });
        }
        let mut files = pictures_in(&entry.turn.text, cwd);
        files.extend(named_files(&entry.turn.text, cwd));
        for path in files {
            let known = found.iter().any(|s| s.what == What::File(path.clone()));
            if !known {
                found.push(Shared { turn: entry.id, at: at.clone(), what: What::File(path) });
            }
        }
    }
    found
}

/// The files and folders a message's code spans name, as `md::path_in` decides.
fn named_files(text: &str, cwd: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('`') else { break };
        let said = after[..close].trim();
        if md::path_in(said) {
            let bare = said.split(':').next().unwrap_or(said);
            let path = Path::new(bare);
            let path = if path.is_absolute() { path.to_path_buf() } else { cwd.join(bare) };
            // The panel reads what it lists; a share on another machine is never read.
            if !hangar_core::links::remote(&path) && !out.contains(&path) {
                out.push(path);
            }
        }
        rest = &after[close + 1..];
    }
    out
}

/// The pictures among `shared` in groups: one turn's pictures, or pictures of turns less than
/// [`GROUP_WITHIN`] seconds apart, in order. Each group holds indexes into `shared`.
pub fn picture_groups(shared: &[Shared]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut last: Option<(TurnId, Option<i64>)> = None;
    for (at, item) in shared.iter().enumerate().filter(|(_, s)| s.picture()) {
        let when = seconds(&item.at);
        let joins = last.is_some_and(|(turn, then)| {
            turn == item.turn
                || matches!((then, when), (Some(a), Some(b)) if (b - a).abs() < GROUP_WITHIN)
        });
        match groups.last_mut() {
            Some(group) if joins => group.push(at),
            _ => groups.push(vec![at]),
        }
        last = Some((item.turn, when));
    }
    groups
}

/// Seconds since the epoch of an ISO 8601 UTC time such as `2026-11-28T14:00:05.000Z`, or
/// `None` when it does not read as one. Only differences are used, so days count as 31.
fn seconds(at: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| at.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    Some(((((year * 12 + month) * 31 + day) * 24 + hour) * 60 + minute) * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_named_on_another_machine_is_not_listed() {
        let cwd = Path::new("/w");
        let text = "Mirá `//attacker/s/a.pdf`, `/??/UNC/attacker/s/b.pdf` y `docs/c.pdf`.";
        assert_eq!(named_files(text, cwd), [cwd.join("docs/c.pdf")]);
    }

    fn said(at: &str, text: &str) -> String {
        serde_json::json!({"type":"user","timestamp":at,"message":{"content":text}}).to_string()
    }

    fn pasted(at: &str, count: usize) -> String {
        let image = serde_json::json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgo="}});
        let mut content: Vec<serde_json::Value> = (0..count).map(|_| image.clone()).collect();
        content.push(serde_json::json!({"type":"text","text":"[Image #1] mirá"}));
        serde_json::json!({"type":"user","timestamp":at,"message":{"content":content}}).to_string()
    }

    #[test]
    fn pictures_files_and_paths_are_listed_once_and_screenshots_close_together_group() {
        let cwd = std::env::temp_dir().join(format!("hangar-chat-media-{}", std::process::id()));
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(cwd.join("shot.png"), b"png").unwrap();
        let lines = [
            pasted("2026-11-28T14:00:00.000Z", 2),
            pasted("2026-11-28T14:00:30.000Z", 1),
            said(
                "2026-11-28T15:00:00.000Z",
                "mirá shot.png y `docs/plan.md`, otra vez `docs/plan.md`",
            ),
        ];
        let conversation = Conversation::parse(&(lines.join("\n") + "\n"));
        let found = shared(&conversation, &cwd);
        let embedded = found.iter().filter(|s| matches!(s.what, What::Embedded { .. })).count();
        assert_eq!(embedded, 3, "every pasted picture");
        assert!(found.iter().any(|s| s.what == What::File(cwd.join("shot.png"))));
        let plans = found.iter().filter(|s| s.what == What::File(cwd.join("docs/plan.md")));
        assert_eq!(plans.count(), 1, "a file named twice is listed once");
        let nths: Vec<usize> = found
            .iter()
            .filter_map(|s| match s.what {
                What::Embedded { nth, .. } => Some(nth),
                _ => None,
            })
            .collect();
        assert_eq!(nths, [0, 1, 0], "which picture of its line");
        let groups = picture_groups(&found);
        assert_eq!(groups.len(), 2, "30 s apart group, an hour later does not");
        assert_eq!(groups[0].len(), 3);
        std::fs::remove_dir_all(&cwd).ok();
    }
}
