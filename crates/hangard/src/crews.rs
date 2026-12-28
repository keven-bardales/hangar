//! Follows the subagents of the running sessions for the phone, which shows who is working and
//! since when. What counts as working is decided by `hangar_chat::crew`.
//!
//! It runs on a thread of its own, because the first look at a long session reads its whole
//! transcript, and it ends with the phone server it feeds.

use crate::daemon::Daemon;
use hangar_chat::crew::{Crew, Member};
use hangar_core::phone::{Helper, Shared};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(3);

/// Starts following for the server that `shared` belongs to.
pub fn follow(daemon: &Arc<Daemon>, shared: &Arc<Shared>) {
    let (daemon, shared) = (Arc::downgrade(daemon), Arc::downgrade(shared));
    crate::files::background("subagents", move || {
        // By session and conversation: a session that starts another conversation starts over.
        let mut crews: HashMap<(String, String), Crew> = HashMap::new();
        while look(&daemon, &shared, &mut crews) {
            std::thread::sleep(EVERY);
        }
    });
}

/// One look at every running session. False once there is nobody to tell.
fn look(
    daemon: &Weak<Daemon>,
    shared: &Weak<Shared>,
    crews: &mut HashMap<(String, String), Crew>,
) -> bool {
    let (Some(daemon), Some(shared)) = (daemon.upgrade(), shared.upgrade()) else { return false };
    if shared.is_stopped() {
        return false;
    }
    let running = daemon.conversations();
    drop(daemon);
    crews.retain(|(session, claude), _| {
        running.iter().any(|r| r.session == *session && r.claude == *claude)
    });
    let mut found = Vec::new();
    for one in running {
        let key = (one.session.clone(), one.claude.clone());
        if !crews.contains_key(&key) {
            // Claude Code writes the file at the first message.
            let Some(path) = hangar_core::chat::transcript(&one.claude, &one.cwd) else { continue };
            crews.insert(key.clone(), Crew::new(&path));
        }
        let Some(crew) = crews.get_mut(&key) else { continue };
        let members = crew.read(one.started_ms, hangar_core::ids::now_ms());
        if !members.is_empty() {
            found.push((one.session, members.into_iter().map(helper).collect()));
        }
    }
    shared.publish_helpers(found);
    true
}

fn helper(member: Member) -> Helper {
    let name = member.description.or_else(|| member.kind.clone());
    Helper {
        id: member.id,
        name: name.unwrap_or_else(|| "Subagente".into()),
        kind: member.kind,
        state: member.phase.slug(),
        doing: member.activity.doing,
        tools: member.activity.tools,
        started_ms: member.started_ms,
        last_ms: member.last_ms,
        parent: member.parent,
        waiting: member.waiting,
    }
}
