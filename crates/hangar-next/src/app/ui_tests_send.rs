//! A message on its way from the chat into Claude Code's prompt, driven through iced's headless
//! simulator: what holds it back before it is typed, what its bubble offers when it did not go,
//! and the dialogs of the terminal itself answered from the chat.

use super::chat::{ChatMsg, Phase, Unsent};
use super::ui_tests::{Fake, run, ui};
use super::ui_tests_chat::{
    CLIP, SAID, UNSENT, answered, chatting_bracketed, echo_wait_max, enters, out_of_retries,
    prompt_box, reread, sent,
};
use super::*;
use iced::widget::text_editor;

/// How many times something was typed into session `a`, Enter aside.
fn typings(fake: &Fake) -> usize {
    fake.said().iter().filter(|s| s.starts_with("input a ") && *s != "input a \r").count()
}

fn send(app: &mut App, said: &str) -> u64 {
    app.chats.get_mut("a").unwrap().draft = text_editor::Content::with_text(said);
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    app.chats["a"].sending.last().expect("its bubble").at_ms
}

fn look_again(app: &mut App, at_ms: u64, waited: u64) {
    let _ = app.update(Message::Chat(ChatMsg::TypeWhenReady("a".into(), at_ms, waited)));
}

fn phases(app: &App) -> Vec<Phase> {
    app.chats["a"].sending.iter().map(|s| s.phase).collect()
}

fn asleep(app: &mut App, asleep: bool) {
    for session in app.snapshot.sessions.iter_mut().filter(|s| s.id == "a") {
        session.asleep = asleep;
    }
}

/// Clicks the button with this label and applies what it sends.
fn click(app: &mut App, label: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.click(label).unwrap_or_else(|_| panic!("{label} is on screen"));
        ui.into_messages().collect()
    };
    run(app, messages);
}

/// A dialog in the place of Claude Code's input box.
fn dialog(app: &App, rows: &str) {
    let rule = "─".repeat(40);
    let screen = format!("\r\n{rule}\r\n{}\r\n", rows.replace('\n', "\r\n"));
    app.attached["a"].screen.feed(screen.as_bytes());
}

const MENU: &str =
    " Select model\n ❯ 1. Default\n   2. Sonnet\n\n Enter to confirm · Esc to cancel";
const TRUST: &str = " Is this a project you trust?\n\n   Yes, I trust this folder\n ❯ No, exit\n\n Enter to confirm · Esc to cancel";
const TRUST_ON_YES: &str = " Is this a project you trust?\n\n ❯ Yes, I trust this folder\n   No, exit\n\n Enter to confirm · Esc to cancel";

#[test]
fn a_message_to_a_sleeping_session_is_typed_once_claude_code_shows_its_box() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    asleep(&mut app, true);
    let at_ms = send(&mut app, SAID);
    assert!(fake.said().contains(&"wake a".to_string()), "it is woken: {:?}", fake.said());
    assert_eq!(typings(&fake), 0, "the daemon drops what is typed into a sleeping session");
    assert!(ui(&app).find("esperando a Claude Code…").is_ok(), "the bubble says it waits");
    look_again(&mut app, at_ms, 200);
    assert_eq!(typings(&fake), 0, "still asleep");
    asleep(&mut app, false);
    look_again(&mut app, at_ms, 400);
    assert_eq!(typings(&fake), 1, "typed once it runs: {:?}", fake.said());
    assert_eq!(phases(&app), [Phase::Typed]);
}

#[test]
fn a_message_waits_while_a_dialog_is_on_screen_and_says_so_when_it_stays() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    dialog(&app, MENU);
    let at_ms = send(&mut app, "2 cosas");
    out_of_retries(&mut app);
    assert_eq!(typings(&fake), 0, "its digits would pick a choice: {:?}", fake.said());
    let limit = super::chat::READY_WAIT.as_millis() as u64;
    look_again(&mut app, at_ms, limit);
    assert_eq!(typings(&fake), 0, "never typed into the dialog");
    assert_eq!(phases(&app), [Phase::Failed(Unsent::Asked)]);
    assert!(
        ui(&app)
            .find("No se pudo enviar: Claude Code espera una respuesta. Contéstala y reintenta.")
            .is_ok()
    );
    // He answers the dialog and sends it again.
    prompt_box(&app, "❯ ");
    click(&mut app, "Reintentar");
    assert_eq!(typings(&fake), 1, "typed now that the box is back: {:?}", fake.said());
}

#[test]
fn a_screen_with_no_box_and_no_dialog_gets_the_message_after_a_wait_of_its_own() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    app.attached["a"].screen.feed(b"\x1b[2J\x1b[HClaude Code v2.1.337\r\n");
    asleep(&mut app, true);
    let at_ms = send(&mut app, SAID);
    asleep(&mut app, false);
    look_again(&mut app, at_ms, 60_000);
    assert_eq!(typings(&fake), 0, "awake after a minute, and Claude Code is still starting");
    let limit = super::chat::BOX_WAIT.as_millis() as u64;
    app.chats.get_mut("a").unwrap().sending[0].box_waited = limit;
    look_again(&mut app, at_ms, 60_200);
    assert_eq!(typings(&fake), 1, "typed anyway, as when no screen can be read");
}

#[test]
fn a_second_message_waits_until_the_prompt_let_the_first_go() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    let _first = send(&mut app, SAID);
    let second = send(&mut app, "y otra cosa");
    assert_eq!(typings(&fake), 1, "typed after the first, both would go as one: {:?}", fake.said());
    assert_eq!(phases(&app), [Phase::Typed, Phase::Waiting]);
    prompt_box(&app, &format!("❯ {SAID}"));
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), sent(&app, 0), 100)));
    assert_eq!(enters(&fake), 1);
    look_again(&mut app, second, 200);
    assert_eq!(typings(&fake), 1, "Enter may not have been read yet");
    prompt_box(&app, "❯ ");
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), sent(&app, 0), 0)));
    assert_eq!(phases(&app), [Phase::Sent, Phase::Waiting]);
    look_again(&mut app, second, 400);
    assert_eq!(typings(&fake), 2, "the prompt is free: {:?}", fake.said());
}

#[test]
fn a_message_that_did_not_go_stays_and_can_be_sent_again_copied_or_discarded() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    let chat = app.chats.get_mut("a").unwrap();
    chat.pasted.push(super::chat::Pasted {
        text: std::sync::Arc::new("linea 1\nlinea 2".to_string()),
        label: "Texto pegado · 2 líneas".into(),
    });
    let at_ms = send(&mut app, SAID);
    out_of_retries(&mut app);
    let waited = echo_wait_max();
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), sent(&app, 0), waited)));
    assert_eq!(phases(&app), [Phase::Failed(Unsent::Kept)]);
    // Long after the two minutes a sent bubble is kept, his words are still there.
    app.chats.get_mut("a").unwrap().settle_sending(at_ms + 3_600_000);
    {
        let mut ui = ui(&app);
        assert!(ui.find(UNSENT).is_ok(), "the note says where the message is");
        for action in ["Reintentar", "Copiar", "Descartar"] {
            assert!(ui.find(action).is_ok(), "{action} is under the bubble");
        }
    }
    assert_eq!(app.chats["a"].sending[0].copied(), format!("{SAID}\n\nlinea 1\nlinea 2"));
    // "Copiar" is also the label under his earlier turns, so its message is sent directly.
    let _ = app.update(Message::Chat(ChatMsg::CopySent("a".into(), at_ms)));
    assert_eq!(app.chats["a"].note.as_deref(), Some("Mensaje copiado"));
    // The prompt still holds it: "Reintentar" presses Enter and types nothing again.
    let typed_before = typings(&fake);
    prompt_box(&app, &format!("❯ {SAID} [Pasted text #1 +1 lines]"));
    click(&mut app, "Reintentar");
    assert_eq!(phases(&app), [Phase::Typed]);
    let _ =
        app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), sent_with_paste(&app), 0)));
    assert_eq!((typings(&fake), enters(&fake)), (typed_before, 1), "{:?}", fake.said());
    // Given up on again, "Descartar" takes the bubble away.
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck(
        "a".into(),
        sent_with_paste(&app),
        super::chat::ENTER_RETRIES,
    )));
    click(&mut app, "Descartar");
    assert!(app.chats["a"].sending.is_empty());
}

/// What the chat typed for the first bubble, its long paste counted.
fn sent_with_paste(app: &App) -> crate::chat::prompt::Typed {
    let mut typed = sent(app, 0);
    typed.pasted = app.chats["a"].sending[0].pasted.len();
    typed
}

#[test]
fn a_message_behind_one_still_in_the_prompt_is_not_typed_after_it() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    let _ = send(&mut app, SAID);
    let waited = echo_wait_max();
    prompt_box(&app, "❯ podrias porfavor");
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), sent(&app, 0), waited)));
    prompt_box(&app, &format!("❯ {SAID}"));
    let _ = send(&mut app, "otra");
    assert_eq!(typings(&fake), 1, "both would go out as one message: {:?}", fake.said());
    assert_eq!(phases(&app), [Phase::Failed(Unsent::Kept), Phase::Failed(Unsent::Behind)]);
}

#[test]
fn a_picker_sends_its_command_and_leaves_the_box_as_it_is() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    let chat = app.chats.get_mut("a").unwrap();
    chat.draft = text_editor::Content::with_text("un borrador largo");
    chat.staged.push(PathBuf::from(CLIP));
    let _ = app.update(Message::Chat(ChatMsg::Command("a".into(), "/model sonnet".into())));
    assert_eq!(fake.said(), ["input a /model sonnet".to_string()], "the command alone");
    let chat = &app.chats["a"];
    assert_eq!(chat.draft.text().trim_end(), "un borrador largo", "his draft stays");
    assert_eq!(chat.staged.len(), 1, "and so does the picture attached to it");
}

#[test]
fn a_menu_the_terminal_opened_is_answered_from_the_chat() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    assert!(app.chat_prompt("a").is_none(), "the input box asks nothing");
    dialog(&app, MENU);
    {
        let mut ui = ui(&app);
        assert!(ui.find("La terminal pregunta").is_ok());
        assert!(ui.find("Sonnet").is_ok(), "its choices are buttons");
    }
    click(&mut app, "Sonnet");
    assert!(fake.said().contains(&"input a 2".to_string()), "{:?}", fake.said());
}

#[test]
fn the_trust_dialog_is_answered_from_the_chat_with_the_arrow_then_enter() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    dialog(&app, TRUST);
    assert!(ui(&app).find("Claude Code pregunta si confías en esta carpeta").is_ok());
    click(&mut app, "Confiar en la carpeta");
    let arrow = ["input a \u{1b}[B".to_string()];
    assert_eq!(fake.said(), arrow, "its digits do nothing");
    click(&mut app, "Confiar en la carpeta");
    let _ = app.update(Message::Chat(ChatMsg::Trust("a".into(), true, 1)));
    assert_eq!(fake.said(), arrow, "no second arrow or click on a screen that has not moved");
    dialog(&app, TRUST_ON_YES);
    let _ = app.update(Message::Chat(ChatMsg::Trust("a".into(), true, 2)));
    assert_eq!(enters(&fake), 1, "Enter only on the trusting option: {:?}", fake.said());
    click(&mut app, "Confiar en la carpeta");
    assert_eq!(enters(&fake), 1, "a second click does not press Enter on the next dialog");
    app.chats.get_mut("a").unwrap().trust_keyed_ms = 0;
    dialog(&app, TRUST);
    click(&mut app, "No confiar");
    assert!(fake.said().contains(&"input a \u{1b}".to_string()), "Esc refuses: {:?}", fake.said());
}

#[test]
fn a_message_reaches_claude_code_when_he_opens_another_session_right_after_sending_it() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    let _ = send(&mut app, SAID);
    assert_eq!(phases(&app), [Phase::Typed]);
    // He opens another session in the same pane before Claude Code showed the message.
    app.show("b".into());
    assert!(app.attached.contains_key("a"), "its screen is read while the message is on its way");
    // Each frame takes in what the daemon sent, the hidden session's output included.
    prompt_box(&app, &format!("❯ {SAID}"));
    app.refresh();
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), sent(&app, 0), 100)));
    assert_eq!(enters(&fake), 1, "Enter goes once the prompt shows it: {:?}", fake.said());
    prompt_box(&app, "❯ ");
    app.refresh();
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), sent(&app, 0), 0)));
    assert_eq!(phases(&app), [Phase::Sent]);
    assert!(!app.attached.contains_key("a"), "let go of once the message went");
}

#[test]
fn a_waiting_message_whose_looks_stopped_is_typed_by_the_clock() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    asleep(&mut app, true);
    let _ = send(&mut app, SAID);
    assert_eq!(phases(&app), [Phase::Waiting]);
    // The session woke long ago, and nothing looked at the screen since.
    asleep(&mut app, false);
    let old = super::chat::READY_WAIT.as_millis() as u64 + 60_000;
    app.chats.get_mut("a").unwrap().sending[0].tried_ms -= old;
    let _ = app.update(Message::Tick);
    assert_eq!(typings(&fake), 1, "the clock looks again: {:?}", fake.said());
    assert_eq!(phases(&app), [Phase::Typed]);
}

#[test]
fn a_message_that_can_never_be_typed_says_why_instead_of_waiting_forever() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    asleep(&mut app, true);
    let _ = send(&mut app, SAID);
    let old = super::chat::READY_WAIT.as_millis() as u64 + 60_000;
    app.chats.get_mut("a").unwrap().sending[0].tried_ms -= old;
    let _ = app.update(Message::Tick);
    assert_eq!(typings(&fake), 0, "a sleeping session drops what is typed");
    assert_eq!(phases(&app), [Phase::Failed(Unsent::NotTyped)]);
}

#[test]
fn a_session_shows_working_as_soon_as_its_message_goes() {
    let (mut app, _fake, _scratch) = chatting_bracketed();
    let state = |app: &App| {
        let session = app.session("a").expect("listed").clone();
        crate::cards::state_of(&session, &app.local)
    };
    assert_eq!(state(&app), State::Done);
    let _ = send(&mut app, SAID);
    prompt_box(&app, &format!("❯ {SAID}"));
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), sent(&app, 0), 100)));
    assert_eq!(state(&app), State::Working, "the card does not wait for the daemon");
    assert!(ui(&app).find("1 trabajando").is_ok(), "nor does the status bar");
    // The daemon's word takes over once it said the session works.
    for session in app.snapshot.sessions.iter_mut().filter(|s| s.id == "a") {
        session.state = "working".into();
    }
    app.reorder(false);
    for session in app.snapshot.sessions.iter_mut().filter(|s| s.id == "a") {
        session.state = "done".into();
    }
    app.reorder(false);
    assert_eq!(state(&app), State::Done, "its reply ended");
}

#[test]
fn a_message_that_did_not_go_does_not_leave_the_session_working() {
    let (mut app, _fake, _scratch) = chatting_bracketed();
    let _ = send(&mut app, SAID);
    prompt_box(&app, &format!("❯ {SAID}"));
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), sent(&app, 0), 100)));
    let retries = super::chat::ENTER_RETRIES;
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), sent(&app, 0), retries)));
    assert_eq!(phases(&app), [Phase::Failed(Unsent::Kept)]);
    let session = app.session("a").expect("listed").clone();
    assert_eq!(crate::cards::state_of(&session, &app.local), State::Done);
}

/// His message as Claude Code writes it, with the lines its hooks add after it.
fn his_turn_with_hooks(text: &str) -> Vec<String> {
    let user = serde_json::json!({
        "parentUuid": "p1", "isSidechain": false, "promptId": "q1", "type": "user",
        "message": {"role": "user", "content": text},
        "uuid": "u1", "timestamp": "2026-12-10T20:54:59.509Z", "permissionMode": "bypassPermissions",
        "origin": {"kind": "human"}, "promptSource": "typed", "userType": "external",
        "entrypoint": "cli", "cwd": "C:\\w", "sessionId": "s1", "version": "2.1.341"
    });
    let style = serde_json::json!({
        "parentUuid": "u1", "isSidechain": false, "type": "attachment", "uuid": "a1",
        "attachment": {"type": "output_style", "style": "Neutral"},
        "timestamp": "2026-12-10T20:54:59.509Z",
        "rendered": [{"content": "<system-reminder>\nNeutral output style is active.\n</system-reminder>"}],
        "renderedRole": "system"
    });
    let hook = serde_json::json!({
        "parentUuid": "a1", "isSidechain": false, "type": "attachment", "uuid": "a2",
        "attachment": {"type": "hook_success", "hookName": "UserPromptSubmit",
            "hookEvent": "UserPromptSubmit", "content": "Writing standards apply."},
        "timestamp": "2026-12-10T20:55:00.084Z"
    });
    vec![user.to_string(), style.to_string(), hook.to_string()]
}

/// His message given up on as [`Unsent::Kept`] after every Enter, the prompt still showing it.
fn given_up(app: &mut App) {
    let _ = send(app, SAID);
    prompt_box(app, &format!("❯ {SAID}"));
    let last = super::chat::ENTER_RETRIES;
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), sent(app, 0), last)));
    assert_eq!(phases(app), [Phase::Failed(Unsent::Kept)]);
}

#[test]
fn a_message_given_up_on_drops_once_the_transcript_shows_claude_code_took_it() {
    let (mut app, _fake, _scratch) = chatting_bracketed();
    given_up(&mut app);
    // Claude Code was busy and took the last Enter later.
    let mut lines = vec![answered("una respuesta")];
    lines.extend(his_turn_with_hooks(SAID));
    reread(&mut app, &lines);
    assert!(app.chats["a"].sending.is_empty(), "his turn replaces it: {:?}", phases(&app));
}

#[test]
fn a_message_that_went_out_typed_twice_still_counts_as_sent() {
    let (mut app, _fake, _scratch) = chatting_bracketed();
    given_up(&mut app);
    let mut lines = vec![answered("una respuesta")];
    lines.extend(his_turn_with_hooks(&format!("{SAID}{SAID}")));
    reread(&mut app, &lines);
    assert!(app.chats["a"].sending.is_empty(), "the doubled turn is his: {:?}", phases(&app));
}

#[test]
fn retry_types_nothing_once_the_transcript_already_has_the_message() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    given_up(&mut app);
    // The transcript's turn arrived before the bubble was looked at again.
    let path = app.local.sessions["a"].transcript.clone().expect("a transcript");
    let mut lines = vec![answered("una respuesta")];
    lines.extend(his_turn_with_hooks(&format!("{SAID}{SAID}")));
    std::fs::write(&path, lines.join("\n") + "\n").expect("the transcript is written");
    let folder = path.parent().expect("in its folder").to_path_buf();
    let (_, update) = hangar_chat::Follower::open(&path, &folder, 80, 400).expect("opens");
    app.chats.get_mut("a").unwrap().main.apply(update);
    prompt_box(&app, "❯ ");
    let before = typings(&fake);
    let _ = app.update(Message::Chat(ChatMsg::Resend("a".into(), app.chats["a"].sending[0].at_ms)));
    assert_eq!(typings(&fake), before, "it went already: {:?}", fake.said());
    assert!(app.chats["a"].sending.is_empty(), "its bubble is settled");
}

#[test]
fn a_message_that_shows_in_the_prompt_late_is_not_typed_a_second_time() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    let at_ms = send(&mut app, SAID);
    out_of_retries(&mut app);
    assert_eq!(typings(&fake), 1);
    prompt_box(&app, "❯ ");
    let waited = echo_wait_max();
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), sent(&app, 0), waited)));
    assert_eq!(phases(&app), [Phase::Failed(Unsent::Kept)]);
    // Retry finds no box to read, so the message waits to be typed again.
    app.attached["a"].screen.feed("\x1b[2J\x1b[H✻ Working…".as_bytes());
    click(&mut app, "Reintentar");
    assert_eq!(phases(&app), [Phase::Waiting]);
    // The first typing shows up now: Enter is all that is left.
    prompt_box(&app, &format!("❯ {SAID}"));
    look_again(&mut app, at_ms, 200);
    assert_eq!(typings(&fake), 1, "typed twice: {:?}", fake.said());
    assert_eq!(phases(&app), [Phase::Typed]);
}

/// What the bubble says while the chat sends a message again on its own.
const RETRYING: &str = "no se pudo enviar todavía: reintentando…";

/// Makes the retry the chat planned for the first bubble due now.
fn retry_due(app: &mut App) {
    let sent = &mut app.chats.get_mut("a").unwrap().sending[0];
    let planned = sent.retry_ms.expect("a retry is planned");
    assert!(planned > sent.tried_ms, "it waits before sending again");
    sent.retry_ms = Some(0);
}

#[test]
fn a_message_that_did_not_go_is_sent_again_on_its_own_before_he_is_asked() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    given_up(&mut app);
    {
        let mut ui = ui(&app);
        assert!(ui.find(RETRYING).is_ok(), "the bubble says it tries again");
        assert!(ui.find("Reintentar").is_err(), "he is not asked yet");
    }
    retry_due(&mut app);
    let _ = app.update(Message::Tick);
    assert_eq!(phases(&app), [Phase::Typed], "on its way again");
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), sent(&app, 0), 100)));
    assert_eq!(enters(&fake), 1, "Enter on the prompt that still holds it: {:?}", fake.said());
    assert_eq!(typings(&fake), 1, "never typed twice: {:?}", fake.said());
    prompt_box(&app, "❯ ");
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), sent(&app, 0), 0)));
    assert_eq!(phases(&app), [Phase::Sent]);
}

#[test]
fn a_message_never_typed_is_typed_again_on_its_own_once_claude_code_can_take_it() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    asleep(&mut app, true);
    let at_ms = send(&mut app, SAID);
    look_again(&mut app, at_ms, super::chat::READY_WAIT.as_millis() as u64);
    assert_eq!(phases(&app), [Phase::Failed(Unsent::NotTyped)]);
    asleep(&mut app, false);
    retry_due(&mut app);
    let _ = app.update(Message::Tick);
    assert_eq!(typings(&fake), 1, "typed on the retry: {:?}", fake.said());
    assert_eq!(phases(&app), [Phase::Typed]);
}

#[test]
fn retries_on_its_own_are_few_and_further_apart_then_he_is_asked() {
    let waits: Vec<_> = (0..super::chat::AUTO_RETRIES).map(super::chat::retry_wait).collect();
    assert!(waits.windows(2).all(|w| w[0] < w[1]), "each waits longer: {waits:?}");
    let (mut app, _fake, _scratch) = chatting_bracketed();
    given_up(&mut app);
    for _ in 0..super::chat::AUTO_RETRIES {
        retry_due(&mut app);
        let _ = app.update(Message::Tick);
        assert_eq!(phases(&app), [Phase::Typed]);
        let last = super::chat::ENTER_RETRIES;
        let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), sent(&app, 0), last)));
        assert_eq!(phases(&app), [Phase::Failed(Unsent::Kept)]);
    }
    assert_eq!(app.chats["a"].sending[0].retry_ms, None, "no more retries on its own");
    let mut ui = ui(&app);
    assert!(ui.find(UNSENT).is_ok(), "now he is told");
    for action in ["Reintentar", "Copiar", "Descartar"] {
        assert!(ui.find(action).is_ok(), "{action} is under the bubble");
    }
}

#[test]
fn a_message_sent_again_long_after_he_wrote_it_gets_its_whole_wait_again() {
    let (mut app, _fake, _scratch) = chatting_bracketed();
    given_up(&mut app);
    out_of_retries(&mut app);
    let old = 600_000;
    let sent = &mut app.chats.get_mut("a").unwrap().sending[0];
    sent.at_ms -= old;
    sent.tried_ms -= old;
    // The session fell asleep since, and he asks to send it again.
    asleep(&mut app, true);
    prompt_box(&app, "❯ ");
    click(&mut app, "Reintentar");
    assert_eq!(phases(&app), [Phase::Waiting]);
    let _ = app.update(Message::Tick);
    assert_eq!(phases(&app), [Phase::Waiting], "the clock does not give up on it at once");
}
