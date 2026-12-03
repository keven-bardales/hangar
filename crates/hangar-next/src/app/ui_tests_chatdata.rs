//! Chat mode follows a session from the moment it starts: the daemon's record names the
//! conversation before Claude Code writes its transcript.

use super::chat::ChatSession;
use super::ui_tests::{two_tabs, ui};
use crate::chat::worker::Source;

fn record(id: &str, claude: Option<&str>) -> hangar_client::SessionRecord {
    hangar_client::SessionRecord {
        id: id.into(),
        cwd: "/w/hangar/x".into(),
        name: None,
        paused: false,
        unread: false,
        claude_session: claude.map(String::from),
        chatting: true,
        links: Default::default(),
        run: None,
    }
}

#[test]
fn a_session_started_just_now_is_watched_before_its_transcript_exists() {
    let (mut app, _) = two_tabs();
    app.records.insert("a".into(), record("a", Some("c0ffee")));
    app.records.insert("b".into(), record("b", Some("beef")));
    for id in ["a", "b"] {
        app.chats.entry(id.into()).or_insert_with(ChatSession::default).on = true;
    }
    let watches = app.chat_watches();
    assert_eq!(watches.len(), 1, "only the chat on screen is read: {watches:?}");
    let Source::Session { transcript, claude, .. } = &watches[0].source else {
        panic!("a session's conversation: {watches:?}");
    };
    assert_eq!(watches[0].session, "a");
    assert_eq!(claude.as_deref(), Some("c0ffee"));
    assert!(transcript.ends_with("c0ffee.jsonl"), "{}", transcript.display());

    let mut ui = ui(&app);
    assert!(ui.find("Esperando a Claude Code…").is_ok(), "a wait, not an error");
}

#[test]
fn a_session_with_no_id_anywhere_still_says_so() {
    let (mut app, _) = two_tabs();
    app.records.insert("a".into(), record("a", None));
    app.chats.entry("a".into()).or_insert_with(ChatSession::default).on = true;
    assert!(app.chat_watches().is_empty());
    let mut ui = ui(&app);
    assert!(ui.find("esta sesión todavía no reportó su id de Claude Code").is_ok());
}
