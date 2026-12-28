//! Reading turns aloud through the simulator (`docs/voice.md`): the "Voz" section of Ajustes
//! and its private key field, the turn said when it ends on screen or when its session opens,
//! the cuts, the card's own switch, and "Escuchar" under an answer. Nothing plays: tests
//! start no programs, so an utterance only marks what would play.

use super::chat::ChatMsg;
use super::settings::{Msg, Section, field_id};
use super::ui_tests::{run, session, shown, two_tabs, ui};
use super::ui_tests_chat::{answered, chatting, chatting_bracketed, said};
use super::*;
use hangar_client::Event;
use hangar_proto::{SessionDetail, TurnInfo};
use iced::widget::text_editor;

const FAKE_KEY: &str = "fake-key-for-tests-1234wxyz";

fn speaking() -> hangar_core::config::Config {
    let mut config = hangar_core::config::Config::defaults();
    config.speech.enabled = true;
    config
}

/// The daemon's list of [`two_tabs`]' sessions with these turns, `(session, turn id)`.
fn listed(turns: &[(&str, &str)], working: &[&str]) -> Message {
    let sessions = ["a", "b"]
        .into_iter()
        .map(|id| SessionInfo {
            state: if working.contains(&id) { "working".into() } else { "done".into() },
            ..session(id, "/w/hangar/x")
        })
        .collect();
    let details = turns
        .iter()
        .map(|(id, turn)| SessionDetail {
            session: (*id).into(),
            turn: Some(TurnInfo {
                id: (*turn).into(),
                text: format!("Respuesta {turn} de {id}."),
                ..TurnInfo::default()
            }),
            ..SessionDetail::default()
        })
        .collect();
    Message::Daemon(vec![Event::Sessions {
        id: None,
        snapshot: Snapshot { sessions, ..Default::default() },
        records: Vec::new(),
        details,
        quiet: None,
    }])
}

fn playing(app: &App) -> Option<String> {
    app.speech.playing().map(|p| p.session.clone())
}

#[test]
fn a_turn_that_ends_on_screen_is_said_and_one_elsewhere_waits_for_its_session() {
    let (mut app, _) = two_tabs();
    app.config = Some(speaking());
    let _ = app.update(listed(&[("a", "1"), ("b", "1")], &[]));
    assert_eq!(playing(&app), None, "what ended before the window opened is not news");
    let _ = app.update(listed(&[("a", "2"), ("b", "1")], &[]));
    assert_eq!(playing(&app).as_deref(), Some("a"), "the session on screen speaks at once");
    let _ = app.update(listed(&[("a", "2"), ("b", "2")], &[]));
    assert_eq!(playing(&app).as_deref(), Some("a"), "b waits; a keeps talking");
    shown(&mut app, "b");
    let _ = app.update(Message::Select("b".into()));
    assert_eq!(playing(&app).as_deref(), Some("b"), "opening b cuts a and says b's turn");
    let _ = app.update(Message::Select("a".into()));
    assert_eq!(playing(&app), None, "opening another session cuts it; a's turn was heard");
    let _ = app.update(listed(&[("a", "3"), ("b", "2")], &[]));
    assert_eq!(playing(&app).as_deref(), Some("a"));
    let _ = app.update(listed(&[("a", "3"), ("b", "2")], &["a"]));
    assert_eq!(playing(&app), None, "a new prompt in that session cuts it");
}

#[test]
fn nothing_is_said_with_the_switch_off_or_the_session_silenced() {
    let (mut app, fake) = two_tabs();
    app.config = Some(hangar_core::config::Config::defaults());
    let _ = app.update(listed(&[("a", "1")], &[]));
    let _ = app.update(listed(&[("a", "2")], &[]));
    assert_eq!(playing(&app), None, "off by default");
    app.config = Some(speaking());
    let _ = app.update(Message::SpeechMute("a".into(), true));
    assert!(fake.saved().last().is_some_and(|c| c.speech.muted.contains("a")), "saved");
    let _ = app.update(listed(&[("a", "3")], &[]));
    assert_eq!(playing(&app), None, "a silenced session says nothing");
    let card = app.card("a").expect("a has a card");
    let labels: Vec<String> = app
        .menu_entries(&card)
        .into_iter()
        .filter_map(|e| match e {
            super::sidebar::MenuEntry::Row(label, _) => Some(label),
            _ => None,
        })
        .collect();
    assert!(labels.iter().any(|l| l == "Leer sus turnos en voz alta"), "{labels:?}");
}

#[test]
fn the_voice_section_saves_its_switch_and_keeps_the_key_out_of_the_config() {
    let (mut app, fake) = two_tabs();
    app.config = Some(hangar_core::config::Config::defaults());
    let _ = app.update(Message::Key(ctrl_comma()));
    let _ = app.update(Message::Settings(Msg::Section(Section::Voice)));
    assert!(ui(&app).find("Leer en voz alta el final de cada turno").is_ok());
    let _ = app.update(Message::Settings(Msg::Pick("speech.enabled", "true".into())));
    let _ = app.update(Message::Settings(Msg::Pick("speech.provider", "elevenlabs".into())));
    assert!(ui(&app).find("Quién escucha en una conversación").is_ok());
    let _ = app.update(Message::Settings(Msg::Pick("speech.listen", "command".into())));
    assert!(ui(&app).find("Comando que transcribe").is_ok());
    let _ = app.update(Message::Settings(Msg::Pick("speech.listen", "elevenlabs".into())));
    let saved = fake.saved().last().cloned().expect("saved through the daemon");
    assert!(saved.speech.enabled && saved.speech.provider() == "elevenlabs");
    assert!(ui(&app).find("Clave de API de ElevenLabs").is_ok());
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(iced::widget::Id::from(field_id("key.elevenlabs"))).expect("the key field");
        let _ = ui.typewrite(FAKE_KEY);
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    let _ = app.update(Message::Settings(Msg::Commit("key.elevenlabs")));
    let dir = hangar_core::config::roots(app.profile.as_deref()).config;
    let file = hangar_core::speech::key::Service::ElevenLabs.file_in(&dir);
    assert_eq!(std::fs::read_to_string(&file).ok().as_deref(), Some(FAKE_KEY));
    let mut ui = ui(&app);
    assert!(ui.find(FAKE_KEY).is_err(), "the key is never on screen");
    if std::env::var(hangar_core::speech::key::Service::ElevenLabs.env()).is_err() {
        assert!(ui.find("Guardada, termina en …wxyz.").is_ok());
    }
    let configs = serde_json::to_string(&fake.saved()).unwrap_or_default();
    assert!(!configs.contains(FAKE_KEY), "the key never goes in config.json");
}

#[test]
fn escuchar_reads_an_answer_and_detener_stops_it() {
    let (mut app, _scratch) = chatting(&[said("¿Pasa?"), answered("Sí, pasa.")]);
    app.config = Some(speaking());
    let answer = app.chats["a"].main.turns[1].id;
    let pressed = {
        let mut ui = ui(&app);
        ui.click("Escuchar").expect("the action is under the answer");
        ui.into_messages().any(|m| matches!(m, Message::Chat(ChatMsg::Listen(_, t)) if t == answer))
    };
    assert!(pressed);
    let _ = app.update(Message::Chat(ChatMsg::Listen("a".into(), answer)));
    assert!(app.speech.plays("Sí, pasa."));
    assert!(ui(&app).find("Detener").is_ok(), "the same button stops it");
    let _ = app.update(Message::Chat(ChatMsg::Listen("a".into(), answer)));
    assert_eq!(playing(&app), None);
    app.config = Some(hangar_core::config::Config::defaults());
    assert!(ui(&app).find("Escuchar").is_err(), "hidden while the voice is off");
}

/// An answer whose agent wrote a spoken script with a visual for its first segment.
const SCRIPTED: &str = "Agregué el campo al endpoint.\n\n```hangar\n{\"type\":\"voice\",\
    \"segments\":[{\"say\":\"Hace falta el ticket porque la API no manda el total.\",\
    \"show\":{\"type\":\"callout\",\"text\":\"La API no manda el total\"}},\
    {\"say\":\"Con el cambio la pantalla lo muestra.\"}]}\n```";

#[test]
fn a_scripted_answer_hides_its_script_and_shows_each_segment_while_it_plays() {
    let (mut app, _scratch) =
        chatting(&[said("¿para qué el ticket de backend?"), answered(SCRIPTED)]);
    app.config = Some(speaking());
    let blocks = &app.chats["a"].main.turns[1].blocks;
    assert_eq!(blocks.len(), 1, "only the prose is drawn: {blocks:?}");
    assert!(ui(&app).find("La API no manda el total").is_err(), "the script is not in the chat");
    let answer = app.chats["a"].main.turns[1].id;
    let _ = app.update(Message::Chat(ChatMsg::Listen("a".into(), answer)));
    assert_eq!(playing(&app).as_deref(), Some("a"));
    {
        let mut shown = ui(&app);
        assert!(shown.find("Mostrando mientras te hablo · 1 de 2").is_ok());
        assert!(shown.find("La API no manda el total").is_ok(), "the first segment's visual");
    }
    let showing = app.speech.playing().map(|p| p.showing.clone()).expect("a presentation");
    showing.lock().unwrap().at = 1;
    {
        let mut shown = ui(&app);
        assert!(shown.find("Mostrando mientras te hablo · 2 de 2").is_ok(), "it moved on");
        assert!(shown.find("Con el cambio la pantalla lo muestra.").is_ok(), "its words");
    }
    let _ = app.update(Message::Chat(ChatMsg::Listen("a".into(), answer)));
    assert!(ui(&app).find("Mostrando mientras te hablo · 2 de 2").is_err(), "a stop ends it");
}

#[test]
fn only_the_session_on_screen_is_heard_or_shown() {
    let (mut app, _) = two_tabs();
    app.config = Some(speaking());
    let _ = app.update(listed(&[("a", "1"), ("b", "1")], &[]));
    let _ = app.update(listed(&[("a", "1"), ("b", "2")], &[]));
    assert_eq!(playing(&app), None, "b's turn waits while a is on screen");
    let _ = app.update(listed(&[("a", "2"), ("b", "2")], &[]));
    assert_eq!(playing(&app).as_deref(), Some("a"));
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = None;
    }
    let _ = app.update(listed(&[("a", "2"), ("b", "2")], &[]));
    assert_eq!(playing(&app), None, "a went quiet when it left the screen");
    assert!(app.speech.showing("a").is_none() && app.speech.showing("b").is_none());
}

#[test]
fn with_the_voice_on_a_message_asks_its_agent_for_a_spoken_script() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    app.config = Some(speaking());
    app.chats.get_mut("a").unwrap().draft = text_editor::Content::with_text("¿y el build?");
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    let note = hangar_core::speech::script::NOTE;
    assert!(
        fake.said().iter().any(|s| *s == format!("input a ¿y el build? {note}")),
        "{:?}",
        fake.said()
    );
    assert!(ui(&app).find("¿y el build?").is_ok(), "his bubble shows his words");
    assert!(ui(&app).find(note).is_err(), "not the note");
    super::ui_tests_chat::all_went(&mut app);
    app.chats.get_mut("a").unwrap().draft = text_editor::Content::with_text("/clear");
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    assert_eq!(fake.said().iter().filter(|s| s.contains(note)).count(), 1, "not on a command");
    super::ui_tests_chat::all_went(&mut app);
    app.config = Some(hangar_core::config::Config::defaults());
    app.chats.get_mut("a").unwrap().draft = text_editor::Content::with_text("otra");
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    assert_eq!(fake.said().iter().filter(|s| s.contains(note)).count(), 1, "voice off: none");
}

#[test]
fn a_spoken_conversation_listens_sends_what_was_said_and_listens_again() {
    let (mut app, fake) = two_tabs();
    app.config = Some(hangar_core::config::Config::defaults());
    let _ = app.update(listed(&[("a", "1")], &[]));
    let card = app.card("a").expect("a has a card");
    let rows: Vec<String> = app
        .menu_entries(&card)
        .into_iter()
        .filter_map(|e| match e {
            super::sidebar::MenuEntry::Row(label, _) => Some(label),
            _ => None,
        })
        .collect();
    assert!(rows.iter().any(|l| l == "Conversar por voz"), "even with the voice off: {rows:?}");
    let _ = app.update(Message::Converse("a".into(), true));
    let first = app.speech.listening.as_ref().map(|l| (l.session.clone(), l.seq, l.held));
    let Some((session, seq, false)) = first else { panic!("the microphone opens: {first:?}") };
    assert_eq!(session, "a");
    assert_eq!(app.notice.as_deref(), Some("Te escucho…"));

    let _ = app.update(Message::Heard("a".into(), seq, Ok(Some("¿corre el build?".into()))));
    let sent = fake.said().into_iter().find(|s| s.starts_with("input a ")).unwrap_or_default();
    assert!(sent.starts_with("input a ¿corre el build? (Hangar voice conversation"), "{sent}");
    let again = app.speech.listening.as_ref().map(|l| l.seq);
    assert!(again.is_some_and(|s| s > seq), "it listens again for the next turn");
    let _ = app.update(Message::Heard("a".into(), seq, Ok(Some("viejo".into()))));
    assert_eq!(fake.said().iter().filter(|s| s.starts_with("input a ")).count(), 1, "stale");

    let _ = app.update(listed(&[("a", "2")], &["a"]));
    let _ = app.update(listed(&[("a", "2")], &[]));
    assert_eq!(playing(&app).as_deref(), Some("a"), "its reply is said with the switch off");
    let _ = app.update(Message::Key(f8(true)));
    assert_eq!(playing(&app), None, "F8 cuts it");
    assert!(app.speech.listening.as_ref().is_some_and(|l| l.held), "and listens while held");
    let _ = app.update(Message::Key(f8(false)));
    assert!(app.speech.listening.as_ref().is_some_and(|l| l.stop.stopped()), "until it goes up");

    let held = app.speech.listening.as_ref().map(|l| l.seq).unwrap_or_default();
    let _ = app.update(Message::Heard("a".into(), held, Err("sin micrófono".into())));
    assert!(!app.speech.conversing.contains_key("a"), "a failing microphone ends it");
    assert!(app.notice.as_deref().is_some_and(|n| n.contains("sin micrófono")));
}

#[test]
#[ignore = "writes pictures; run with HANGAR_SNAPSHOTS set"]
fn snapshots_of_the_voice_section_and_escuchar() {
    let Some(folder) = std::env::var_os("HANGAR_SNAPSHOTS").map(std::path::PathBuf::from) else {
        return;
    };
    let folder = folder.join("voice");
    std::fs::create_dir_all(&folder).expect("the folder is made");
    let (mut app, _) = two_tabs();
    let mut config = speaking();
    config.speech.provider = "gemini".into();
    config.speech.summarizer = "gemini".into();
    app.config = Some(config);
    let _ = app.update(Message::Key(ctrl_comma()));
    let _ = app.update(Message::Settings(Msg::Section(Section::Voice)));
    super::ui_tests_snapshots::save(&app, &folder, "ajustes-voz");

    let (mut app, _scratch) = chatting(&[
        said("¿Pasan los tests?"),
        answered("Sí, pasan los 12. ¿Querés que abra el pull request?"),
    ]);
    app.config = Some(speaking());
    super::ui_tests_snapshots::save(&app, &folder, "chat-escuchar");
    let answer = app.chats["a"].main.turns[1].id;
    let _ = app.update(Message::Chat(ChatMsg::Listen("a".into(), answer)));
    super::ui_tests_snapshots::save(&app, &folder, "chat-detener");
}

fn f8(pressed: bool) -> keyboard::Event {
    let key = keyboard::Key::Named(keyboard::key::Named::F8);
    let physical = keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified);
    match pressed {
        true => keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: physical,
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        },
        false => keyboard::Event::KeyReleased {
            key: key.clone(),
            modified_key: key,
            physical_key: physical,
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
        },
    }
}

fn ctrl_comma() -> keyboard::Event {
    let key = keyboard::Key::Character(",".into());
    keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::CTRL,
        text: None,
        repeat: false,
    }
}
