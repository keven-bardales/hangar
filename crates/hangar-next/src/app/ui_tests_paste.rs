//! Long pastes in chat mode, driven through iced's headless simulator: a paste too long for
//! the box waits above it as a chip named by what it holds, goes to Claude Code whole after
//! his words, and comes back in his turn as a card instead of thousands of lines.

use super::chat::{ChatMsg, ChatSession};
use super::ui_tests::{Fake, run, shown, two_tabs, ui};
use super::ui_tests_chat::{Scratch, answered, prompt_box, said};
use super::*;
use hangar_chat::Follower;

/// Session `a` in chat mode over `lines`, its terminal at Claude Code's prompt with
/// bracketed paste on.
fn chatting(lines: &[String]) -> (App, Arc<Fake>, Scratch) {
    let (mut app, fake) = two_tabs();
    let scratch = Scratch::new();
    let path = scratch.0.join("s.jsonl");
    std::fs::write(&path, lines.join("\n") + "\n").expect("the scratch transcript is written");
    let (_, update) = Follower::open(&path, &scratch.0, 80, 400).expect("it opens");
    app.local.sessions.entry("a".into()).or_default().transcript = Some(path);
    let chat = app.chats.entry("a".into()).or_insert_with(ChatSession::default);
    chat.on = true;
    chat.main.apply(update);
    shown(&mut app, "a");
    app.attached["a"].screen.feed(b"\x1b[?2004h");
    prompt_box(&app, "❯ ");
    (app, fake, scratch)
}

/// A JSON array of `n` objects, one per line.
fn json(n: usize) -> String {
    let items: Vec<String> = (0..n).map(|i| format!("  {{\"id\": {i}, \"ok\": true}}")).collect();
    format!("[\n{}\n]", items.join(",\n"))
}

fn pasted(app: &mut App, text: &str) {
    let _ = app.update(Message::Chat(ChatMsg::PasteText("a".into(), Some(text.into()))));
}

fn clicks(app: &App, label: &str) -> Vec<Message> {
    let mut ui = ui(app);
    ui.click(label).unwrap_or_else(|_| panic!("{label:?} shows"));
    ui.into_messages().collect()
}

#[test]
fn a_long_paste_waits_above_the_box_as_a_chip_named_by_what_it_holds() {
    let (mut app, fake, _scratch) = chatting(&[answered("hola")]);
    let text = json(40);
    let label = hangar_chat::pasted::label(&text);
    assert!(label.starts_with("JSON · 42 líneas · "), "{label}");
    pasted(&mut app, &text);
    assert!(app.chats["a"].draft.text().trim().is_empty(), "the box stays empty");
    assert!(fake.said().iter().all(|s| !s.starts_with("input a")), "nothing goes yet");
    {
        let mut ui = ui(&app);
        assert!(ui.find(label.as_str()).is_ok(), "the chip above the box");
        assert!(ui.find("\"id\": 7").is_err(), "not its text");
    }
    let opened = clicks(&app, &label);
    assert!(
        opened.iter().any(|m| matches!(m,
            Message::Chat(ChatMsg::PreviewPaste(id, whole)) if id == "a" && **whole == text)),
        "the chip opens the whole paste: {opened:?}"
    );
    let _ = app.update(Message::Chat(ChatMsg::Unpaste("a".into(), 0)));
    assert!(app.chats["a"].pasted.is_empty(), "× takes it out");
    assert!(ui(&app).find(label.as_str()).is_err());
}

#[test]
fn a_short_paste_still_goes_into_the_box_as_text() {
    let (mut app, _fake, _scratch) = chatting(&[answered("hola")]);
    let text = json(3);
    pasted(&mut app, &text);
    assert_eq!(app.chats["a"].draft.text().trim_end(), text);
    assert!(app.chats["a"].pasted.is_empty(), "no chip");
}

#[test]
fn sending_types_his_words_then_pastes_the_whole_text_and_names_it_in_the_bubble() {
    let (mut app, fake, _scratch) = chatting(&[answered("hola")]);
    let text = json(40).replace('\n', "\r\n");
    pasted(&mut app, &text);
    let label = app.chats["a"].pasted[0].label.clone();
    app.chats.get_mut("a").expect("chatting").draft =
        iced::widget::text_editor::Content::with_text("revisá este json");
    let messages = clicks(&app, "Enviar");
    run(&mut app, messages);
    let typed: Vec<String> = fake.said().into_iter().filter(|s| s.starts_with("input a")).collect();
    let whole = format!("input a \x1b[200~{}\x1b[201~", json(40));
    assert_eq!(typed.first().map(String::as_str), Some("input a revisá este json "));
    assert_eq!(typed.get(1), Some(&whole), "one bracketed paste with every line");
    assert!(app.chats["a"].pasted.is_empty(), "the chip goes with the message");
    let mut ui = ui(&app);
    assert!(ui.find(label.as_str()).is_ok(), "the sent bubble names the paste");
    assert!(ui.find("\"id\": 7").is_err(), "and does not show it");
}

#[test]
fn a_paste_alone_with_no_words_is_sent_too() {
    let (mut app, fake, _scratch) = chatting(&[answered("hola")]);
    pasted(&mut app, &"x".repeat(2_500));
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    let typed: Vec<String> = fake.said().into_iter().filter(|s| s.starts_with("input a")).collect();
    assert_eq!(typed, [format!("input a \x1b[200~{}\x1b[201~", "x".repeat(2_500))]);
}

#[test]
fn his_turn_draws_a_long_pasted_block_as_a_card_that_opens_it() {
    let text = json(40);
    let typed = format!("revisá esto\n\n<pasted_content id=\"p1\">\n{text}\n</pasted_content>");
    let line = serde_json::json!({"type":"user","origin":{"kind":"human"},
        "timestamp":"2026-12-02T10:00:00.000Z","message":{"content":typed}});
    let (app, _fake, _scratch) = chatting(&[line.to_string(), answered("listo")]);
    let label = hangar_chat::pasted::label(&text);
    let blocks = format!("{:?}", app.chats["a"].main.turns[0].blocks.first());
    assert!(blocks.contains("revisá esto"), "his words stay as prose: {blocks}");
    {
        let mut ui = ui(&app);
        assert!(ui.find(label.as_str()).is_ok(), "the paste as a card: {label}");
        assert!(ui.find(hangar_chat::harness::PASTED).is_err(), "not its code block");
        assert!(ui.find("Mostrar todo el código (42 líneas)").is_err());
        assert!(ui.find("Mostrar todo (44 líneas)").is_err(), "nothing left to unfold");
    }
    let opened = clicks(&app, &label);
    assert!(
        opened.iter().any(|m| matches!(m,
            Message::Chat(ChatMsg::PreviewPaste(id, whole)) if id == "a" && **whole == text)),
        "the card opens the whole paste: {opened:?}"
    );
}

#[test]
fn a_short_paste_in_his_turn_still_reads_in_place() {
    let typed = "mirá\n\n<pasted_content id=\"p1\">\n{\"a\": 1}\n</pasted_content>";
    let line = serde_json::json!({"type":"user","origin":{"kind":"human"},
        "timestamp":"2026-12-02T10:00:00.000Z","message":{"content":typed}});
    let (app, _fake, _scratch) = chatting(&[line.to_string(), said("otra")]);
    let mut ui = ui(&app);
    assert!(ui.find(hangar_chat::harness::PASTED).is_ok(), "its code block, headed as pasted");
    assert!(ui.find("JSON · 1 línea · 8 B").is_err(), "no card");
}

#[test]
fn what_is_left_unsent_comes_back_after_a_restart_until_it_is_sent() {
    let (mut app, _fake, scratch) = chatting(&[answered("hola")]);
    app.restore_draft("a");
    let doc = scratch.0.join("informe.pdf");
    std::fs::write(&doc, "pdf").expect("the scratch file is written");
    let long = json(40);
    pasted(&mut app, &long);
    let _ = app.update(Message::Chat(ChatMsg::Attached("a".into(), Ok((doc.clone(), false)))));
    let typed = iced::widget::text_editor::Edit::Paste(Arc::new("revisá esto".into()));
    let edit = iced::widget::text_editor::Action::Edit(typed);
    let _ = app.update(Message::Chat(ChatMsg::Edit("a".into(), edit)));
    let kept = app.profile.clone();
    let file =
        hangar_core::config::roots(kept.as_deref()).state.join("hangar-next/chat-draft/a.json");
    let written = |want: bool| {
        (0..200).any(|_| {
            let done = std::fs::read_to_string(&file).is_ok_and(|t| t.contains("revis")) == want;
            if !done {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            done
        })
    };
    assert!(written(true), "kept in the state folder");
    // A new window over the same folders: the box comes back as it was.
    let (mut again, _) = two_tabs();
    again.profile = kept.clone();
    let _ = again.enter_chat("a");
    let chat = &again.chats["a"];
    assert_eq!(chat.draft.text().trim_end(), "revisá esto");
    assert_eq!(chat.staged, vec![doc]);
    assert_eq!(chat.pasted.len(), 1);
    assert_eq!(*chat.pasted[0].text, long);
    // Sending empties the box, and nothing comes back after that.
    let chat = again.chats.get_mut("a").expect("chat a");
    chat.draft = iced::widget::text_editor::Content::new();
    chat.staged.clear();
    chat.pasted.clear();
    again.keep_drafts();
    assert!((0..200).any(|_| {
        let gone = !file.exists();
        if !gone {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        gone
    }));
}
