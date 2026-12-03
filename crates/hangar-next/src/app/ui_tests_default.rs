//! A session opens as its conversation by default: when the config or the conversation id
//! arrive after the session is on screen, for the agents whose conversation Hangar can read,
//! and never over the view he chose.

use super::ui_tests::{session, shown, two_tabs, ui};
use super::ui_tests_chat::chatting;
use super::*;
use crate::keymap::Action;

fn record(id: &str, claude: Option<&str>, run: Option<&str>) -> hangar_client::SessionRecord {
    hangar_client::SessionRecord {
        id: id.into(),
        cwd: "/w/hangar/x".into(),
        name: None,
        paused: false,
        unread: false,
        claude_session: claude.map(String::from),
        chatting: false,
        links: Default::default(),
        run: run.map(String::from),
    }
}

/// The daemon's list with `records`, the two sessions of [`two_tabs`] in it.
fn listed(records: Vec<hangar_client::SessionRecord>) -> Message {
    let sessions = vec![session("a", "/w/hangar/x"), session("b", "/w/hangar/x")];
    Message::Daemon(vec![Event::Sessions {
        id: None,
        snapshot: Snapshot { sessions, ..Default::default() },
        records,
        details: Vec::new(),
        quiet: None,
    }])
}

/// The config the daemon hands over, with `chat` as its chat section.
fn config(chat: serde_json::Value) -> Message {
    let value = serde_json::json!({
        "repos": [], "workspaces_dir": "/w", "command": "claude", "chat": chat,
    });
    Message::Daemon(vec![Event::ConfigChanged(value)])
}

/// Session `a` on screen, before the daemon said anything.
fn on_screen() -> App {
    let (mut app, _) = two_tabs();
    app.config = None;
    shown(&mut app, "a");
    app
}

#[test]
fn a_session_shown_before_the_config_arrives_opens_as_its_conversation_once_it_does() {
    let mut app = on_screen();
    let _ = app.update(listed(vec![record("a", Some("c0ffee"), None)]));
    assert!(!app.chat_on("a"), "with no config yet the default view is unknown");
    let _ = app.update(config(serde_json::json!({})));
    assert!(app.chat_on("a"), "the config came: a Claude Code session opens as its conversation");
}

#[test]
fn a_claude_session_whose_id_comes_later_opens_as_its_conversation() {
    let mut app = on_screen();
    let _ = app.update(config(serde_json::json!({})));
    let _ = app.update(listed(vec![record("a", None, None)]));
    assert!(!app.chat_on("a"), "no id yet: nothing to read");
    let _ = app.update(listed(vec![record("a", Some("c0ffee"), None)]));
    assert!(app.chat_on("a"), "the id came: it opens as its conversation");
}

#[test]
fn a_view_he_picked_before_the_id_came_is_kept() {
    let mut app = on_screen();
    let _ = app.update(config(serde_json::json!({})));
    let _ = app.update(listed(vec![record("a", None, None)]));
    let _ = app.update(Message::Run(Action::ModeTerminal));
    let _ = app.update(listed(vec![record("a", Some("c0ffee"), None)]));
    assert!(!app.chat_on("a"), "he asked for the terminal: the id does not move him");
}

#[test]
fn typing_in_the_terminal_before_the_id_came_keeps_the_terminal() {
    let typed: [fn(&mut App); 3] = [
        |app| {
            let key = iced::keyboard::Key::Character("h".into());
            super::ui_tests::press(app, key, Some("h"), iced::keyboard::Modifiers::empty());
        },
        |app| {
            let _ = app.update(Message::Paste(Some("hola".into())));
        },
        |app| {
            let _ = app.update(Message::ImeCommit("a".into(), "ñ".into()));
        },
    ];
    for (n, type_in) in typed.into_iter().enumerate() {
        let mut app = on_screen();
        let _ = app.update(config(serde_json::json!({})));
        let _ = app.update(listed(vec![record("a", None, None)]));
        type_in(&mut app);
        let _ = app.update(listed(vec![record("a", Some("c0ffee"), None)]));
        assert!(!app.chat_on("a"), "input {n}: what he types stays where he types it");
        assert!(!app.saved_modes.contains_key("a"), "input {n}: no view is saved for it");
    }
}

#[test]
fn a_conversation_with_no_message_yet_says_it_waits_for_the_first() {
    let snapshot = serde_json::json!({"type":"file-history-snapshot","messageId":"m1"});
    let (app, _scratch) = chatting(&[snapshot.to_string()]);
    assert!(app.chats["a"].main.turns.is_empty(), "the transcript holds no turn yet");
    let mut ui = ui(&app);
    assert!(ui.find("Esperando el primer mensaje…").is_ok(), "an empty state, not a blank list");
}

#[test]
fn the_default_view_setting_picks_the_terminal_or_the_conversation() {
    for (chat, opens) in [
        (serde_json::json!({"default_view": "terminal"}), false),
        (serde_json::json!({"terminal_first": true}), false),
        (serde_json::json!({"default_view": "chat"}), true),
        (serde_json::json!({"default_view": "chat", "terminal_first": true}), true),
    ] {
        let mut app = on_screen();
        let _ = app.update(listed(vec![record("a", Some("c0ffee"), None)]));
        let _ = app.update(config(chat.clone()));
        assert_eq!(app.chat_on("a"), opens, "{chat}");
    }
}

#[test]
fn a_session_whose_conversation_hangar_cannot_read_keeps_its_terminal() {
    for run in ["shell", "codex", "opencode"] {
        let mut app = on_screen();
        let _ = app.update(config(serde_json::json!({})));
        let _ = app.update(listed(vec![record("a", Some("c0ffee"), Some(run))]));
        assert!(!app.chat_on("a"), "{run} stays in its terminal");
    }
    let mut app = on_screen();
    let _ = app.update(config(serde_json::json!({})));
    let _ = app.update(listed(vec![record("a", Some("c0ffee"), Some("claude"))]));
    assert!(app.chat_on("a"), "a session that names claude opens as its conversation");
}

#[test]
fn his_saved_choice_wins_over_the_default() {
    let mut app = on_screen();
    let mut chatting = record("a", Some("c0ffee"), None);
    chatting.chatting = true;
    let _ = app.update(listed(vec![chatting]));
    let _ = app.update(config(serde_json::json!({"default_view": "terminal"})));
    assert!(app.chat_on("a"), "he left it as a conversation: the terminal default does not win");

    let mut app = on_screen();
    app.saved_modes.insert("a".into(), super::modes::Mode::Terminal);
    let _ = app.update(listed(vec![record("a", Some("c0ffee"), None)]));
    let _ = app.update(config(serde_json::json!({})));
    assert!(!app.chat_on("a"), "he left it in the terminal: the chat default does not win");
}
