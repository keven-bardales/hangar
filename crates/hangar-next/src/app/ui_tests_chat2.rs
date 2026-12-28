//! Chat mode's second round after T3 Code, driven through iced's headless simulator: code
//! block headers, prompts answered from the chat, task and plan cards, the pill back to the
//! end, error rows, prompt history, the context meter and the fork and push buttons.

use super::chat::{ChatMsg, ChatSession};
use super::ui_tests::{Fake, run, shown, two_tabs, ui};
use super::ui_tests_chat::{Scratch, all_went, answered, chatting, prompt_box, said, sized};
use super::*;
use hangar_chat::Follower;
use iced::widget::text_editor;

/// Session `a` in chat mode over `lines`, with the fake daemon that records what it was sent
/// and a terminal the test writes the screen of.
fn chatting_live(lines: &[String], state: &str) -> (App, Arc<Fake>, Scratch) {
    let (mut app, fake) = two_tabs();
    let scratch = Scratch::new();
    let path = scratch.0.join("s.jsonl");
    std::fs::write(&path, lines.join("\n") + "\n").expect("the scratch transcript is written");
    let (_, update) = Follower::open(&path, &scratch.0, 80, 400).expect("it opens");
    app.local.sessions.entry("a".into()).or_default().transcript = Some(path);
    let chat = app.chats.entry("a".into()).or_insert_with(ChatSession::default);
    chat.on = true;
    chat.main.apply(update);
    if let Some(s) = app.snapshot.sessions.iter_mut().find(|s| s.id == "a") {
        s.state = state.into();
    }
    shown(&mut app, "a");
    (app, fake, scratch)
}

/// Writes rows onto session `a`'s terminal, as Claude Code draws its prompt.
fn screen(app: &App, rows: &str) {
    let bytes = rows.replace('\n', "\r\n");
    app.attached["a"].screen.feed(bytes.as_bytes());
}

fn tool_call(id: &str, name: &str, input: serde_json::Value) -> String {
    serde_json::json!({"type":"assistant","timestamp":"2026-11-28T14:00:05.000Z","message":{"content":[
        {"type":"tool_use","id":id,"name":name,"input":input}]}})
    .to_string()
}

const PERMISSION: &str = "Bash command\n\n  cargo test\n\nDo you want to proceed?\n❯ 1. Yes\n  2. Yes, and don't ask again for cargo test commands\n  3. No, and tell Claude what to do differently (esc)\n";

#[test]
fn a_permission_waiting_in_the_terminal_is_answered_from_the_chat() {
    let call = tool_call("t1", "Bash", serde_json::json!({"command":"cargo test"}));
    let (mut app, fake, _scratch) = chatting_live(&[said("corré los tests"), call], "needs-you");
    screen(&app, PERMISSION);
    {
        let mut ui = ui(&app);
        assert!(ui.find("Pide permiso").is_ok(), "the row above the box");
        assert!(ui.find("Do you want to proceed?").is_ok(), "with the terminal's question");
        assert!(ui.find("Permitir").is_ok() && ui.find("Rechazar").is_ok());
    }
    let messages = clicked(&app, "Permitir en esta sesión");
    run(&mut app, messages);
    assert!(fake.said().contains(&"input a 2".to_string()), "{:?}", fake.said());
    let messages = clicked(&app, "Rechazar");
    run(&mut app, messages);
    assert!(fake.said().contains(&"input a 3".to_string()), "{:?}", fake.said());
}

#[test]
fn no_permission_row_while_the_agent_works_or_the_screen_shows_no_prompt() {
    let call = tool_call("t1", "Bash", serde_json::json!({"command":"cargo test"}));
    let (app, _fake, _scratch) = chatting_live(&[said("corré"), call.clone()], "working");
    screen(&app, PERMISSION);
    assert!(ui(&app).find("Pide permiso").is_err(), "a slow tool is not a question");
    let (app, _fake, _scratch) = chatting_live(&[said("corré"), call], "needs-you");
    screen(&app, "> \n");
    assert!(ui(&app).find("Pide permiso").is_err(), "nothing is sent without the screen's list");
}

#[test]
fn a_changed_prompt_is_not_answered_blind() {
    let call = tool_call("t1", "Bash", serde_json::json!({"command":"cargo test"}));
    let (mut app, fake, _scratch) = chatting_live(&[said("corré"), call], "needs-you");
    screen(&app, PERMISSION);
    let messages = clicked(&app, "Permitir");
    screen(&app, "\x1b[2J\x1b[HDo you want to proceed?\n❯ 1. No\n  2. Yes\n");
    run(&mut app, messages);
    assert!(!fake.said().iter().any(|s| s.starts_with("input a")), "{:?}", fake.said());
    assert!(chat(&app).note.as_deref().is_some_and(|n| n.contains("ya no muestra")));
}

const QUESTION: &str = "☐ Color\n\n¿Qué color usamos?\n\n❯ 1. Azul\n     El de los botones\n  2. Negro\n     El fondo\n  3. Type something.\n\nEnter to select · Esc to cancel\n";

#[test]
fn a_question_is_a_panel_of_options_picked_by_click_or_number() {
    let input = serde_json::json!({"questions":[{"question":"¿Qué color usamos?","options":[{"label":"Azul"},{"label":"Negro"}]}]});
    let call = tool_call("q1", "AskUserQuestion", input);
    let (mut app, fake, _scratch) = chatting_live(&[said("elegí"), call], "needs-you");
    screen(&app, QUESTION);
    {
        let mut ui = ui(&app);
        assert!(ui.find("Te pregunta").is_ok());
        assert!(ui.find("El fondo").is_ok(), "each option keeps its description");
        assert!(ui.find("Permitir").is_err(), "a question is not a permission");
    }
    let messages = clicked(&app, "Negro");
    run(&mut app, messages);
    assert!(fake.said().contains(&"input a 2".to_string()), "{:?}", fake.said());
    let asked = app.chat_prompt("a");
    let keys = app.box_keys(chat(&app), asked.as_ref());
    let press = text_editor::KeyPress {
        key: keyboard::Key::Character("1".into()),
        modified_key: keyboard::Key::Character("1".into()),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        modifiers: keyboard::Modifiers::default(),
        text: None,
        status: text_editor::Status::Focused { is_hovered: false },
    };
    let picked = super::chat::box_binding("a", press, &keys);
    assert!(
        matches!(picked, Some(text_editor::Binding::Custom(Message::Chat(ChatMsg::Pick(_, '1', ref l)))) if l == "Azul"),
        "1 in the empty box picks the first option"
    );
}

#[test]
fn a_question_shows_even_when_the_session_still_reads_as_working() {
    let input = serde_json::json!({"questions":[{"question":"¿Qué color usamos?","options":[{"label":"Azul"},{"label":"Negro"}]}]});
    let call = tool_call("q1", "AskUserQuestion", input);
    let (app, _fake, _scratch) = chatting_live(&[said("elegí"), call], "working");
    screen(&app, QUESTION);
    assert!(ui(&app).find("Te pregunta").is_ok(), "a question only ever waits on him");
}

#[test]
fn a_plan_waiting_for_approval_is_a_card_with_aprobar_el_plan() {
    let input = serde_json::json!({"plan":"1. Leer el código\n2. Cambiar el filtro"});
    let call = tool_call("p1", "ExitPlanMode", input);
    let (mut app, fake, _scratch) = chatting_live(&[said("planeá"), call], "needs-you");
    screen(
        &app,
        "Would you like to proceed?\n❯ 1. Yes, and auto-accept edits\n  2. Yes, and manually approve edits\n  3. No, keep planning\n",
    );
    {
        let mut ui = ui(&app);
        assert!(ui.find("Plan propuesto").is_ok());
        assert!(ui.find("Seguir planeando").is_ok());
    }
    let messages = clicked(&app, "Aprobar el plan");
    run(&mut app, messages);
    assert!(
        fake.said().contains(&"input a 2".to_string()),
        "approving asks before each edit: {:?}",
        fake.said()
    );
}

fn todo_call() -> String {
    tool_call(
        "w1",
        "TodoWrite",
        serde_json::json!({"todos":[
            {"content":"Leer el filtro","status":"completed","activeForm":"Leyendo el filtro"},
            {"content":"Cambiar el filtro","status":"in_progress","activeForm":"Cambiando el filtro"},
            {"content":"Correr los tests","status":"pending","activeForm":"Corriendo los tests"}]}),
    )
}

fn tool_answer(id: &str) -> String {
    serde_json::json!({"type":"user","message":{"content":[
        {"type":"tool_result","tool_use_id":id,"content":"ok"}]}})
    .to_string()
}

#[test]
fn the_agents_task_list_is_pinned_in_the_right_rail_with_its_progress() {
    let (app, _scratch) =
        chatting(&[said("arreglá el filtro"), todo_call(), tool_answer("w1"), answered("Sigo.")]);
    let mut ui = sized(&app, 1920.0, 1080.0);
    assert!(ui.find("Tareas del agente · 1/3").is_ok(), "the rail's section names its progress");
    assert!(ui.find("Cambiando el filtro").is_ok(), "the running task says what it is doing");
    assert!(ui.find("Correr los tests").is_ok());
}

#[test]
fn scrolled_up_while_it_works_a_pill_goes_back_to_the_end_counting_new_messages() {
    let (mut app, _scratch) = chatting(&[said("hola"), answered("uno")]);
    assert!(ui(&app).find("↓ Ir al final").is_err(), "at the end there is no pill");
    let away = super::chat::Scroll { offset: 900.0, viewport: 600.0, content: 3000.0 };
    let _ = app.update(Message::Chat(ChatMsg::Scrolled("a".into(), away)));
    assert!(ui(&app).find("↓ Ir al final").is_ok());
    // Two messages arrive while he reads further up.
    let scratch_path = app.local.sessions["a"].transcript.clone().expect("a transcript");
    let mut lines = std::fs::read_to_string(&scratch_path).expect("read");
    lines.push_str(&(said("¿y?") + "\n"));
    lines.push_str(&(answered("dos") + "\n"));
    std::fs::write(&scratch_path, lines).expect("written");
    let scratch_dir = scratch_path.parent().expect("a folder").to_path_buf();
    let (_, update) = Follower::open(&scratch_path, &scratch_dir, 80, 400).expect("it opens");
    let chat = app.chats.get_mut("a").expect("chatting");
    chat.main = super::super::chat::Thread::default();
    chat.main.apply(update);
    let messages = clicked(&app, "↓ Ir al final · 2 nuevos");
    assert!(messages.iter().any(|m| matches!(m, Message::Chat(ChatMsg::End))));
    let back = super::chat::Scroll { offset: 0.0, viewport: 600.0, content: 3000.0 };
    let _ = app.update(Message::Chat(ChatMsg::Scrolled("a".into(), back)));
    assert!(ui(&app).find("↓ Ir al final").is_err(), "back at the end it goes");
}

#[test]
fn a_failed_request_is_an_error_row_whose_reintentar_sends_his_message_again() {
    let error = r#"API Error: 529 {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
    let (mut app, fake, _scratch) =
        chatting_live(&[said("corré los tests"), answered(error)], "done");
    {
        let mut ui = ui(&app);
        assert!(ui.find("Falló el pedido a la API").is_ok());
        assert!(ui.find("529 · Overloaded").is_ok());
    }
    prompt_box(&app, "❯ ");
    let messages = clicked(&app, "Reintentar");
    run(&mut app, messages);
    assert!(fake.said().contains(&"input a corré los tests".to_string()), "{:?}", fake.said());
    let (app, _fake, _scratch) =
        chatting_live(&[said("seguí"), answered("5-hour limit reached ∙ resets 3pm")], "done");
    let mut ui = ui(&app);
    assert!(ui.find("Llegaste al límite de uso").is_ok());
    assert!(ui.find("Se renueva: 3pm").is_ok(), "with the time it resets");
}

#[test]
fn up_in_the_empty_box_brings_back_his_earlier_prompts() {
    let (mut app, _scratch) =
        chatting(&[said("primero"), answered("a"), said("segundo"), answered("b")]);
    let _ = app.update(Message::Chat(ChatMsg::Recall("a".into(), true)));
    assert_eq!(chat(&app).draft.text().trim_end(), "segundo", "the newest first");
    let _ = app.update(Message::Chat(ChatMsg::Recall("a".into(), true)));
    assert_eq!(chat(&app).draft.text().trim_end(), "primero");
    let _ = app.update(Message::Chat(ChatMsg::Recall("a".into(), false)));
    let _ = app.update(Message::Chat(ChatMsg::Recall("a".into(), false)));
    assert_eq!(chat(&app).draft.text().trim_end(), "", "Down past the newest empties the box");
    // The keys: Up in the empty box recalls; with words typed it moves the cursor instead.
    let up = |chat: &ChatSession, app: &App| {
        let keys = app.box_keys(chat, None);
        let press = text_editor::KeyPress {
            key: keyboard::Key::Named(keyboard::key::Named::ArrowUp),
            modified_key: keyboard::Key::Named(keyboard::key::Named::ArrowUp),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            modifiers: keyboard::Modifiers::default(),
            text: None,
            status: text_editor::Status::Focused { is_hovered: false },
        };
        matches!(
            super::chat::box_binding("a", press, &keys),
            Some(text_editor::Binding::Custom(Message::Chat(ChatMsg::Recall(_, true))))
        )
    };
    assert!(up(chat(&app), &app));
    app.chats.get_mut("a").expect("chatting").draft = text_editor::Content::with_text("algo");
    assert!(!up(chat(&app), &app), "typed words keep the arrow for the cursor");
}

#[test]
fn editar_sends_the_changed_message_through_rewind_checking_the_screen_each_step() {
    let (mut app, fake, _scratch) = chatting_live(
        &[said("arreglá el filtro"), answered("listo"), said("corré"), answered("ok")],
        "done",
    );
    let first = chat(&app).main.turns[0].id;
    let _ = app.update(Message::Chat(ChatMsg::EditOld("a".into(), first)));
    assert_eq!(chat(&app).draft.text().trim_end(), "arreglá el filtro");
    app.chats.get_mut("a").expect("chatting").draft =
        text_editor::Content::with_text("arreglá el filtro de fechas");
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    assert_eq!(fake.said().last().map(String::as_str), Some("input a /rewind"));
    screen(&app, "Rewind\n  arreglá el filtro\n  corré\n❯ (current)\n");
    let _ = app.update(Message::Chat(ChatMsg::RewindStep("a".into(), 1)));
    assert_eq!(fake.said().last().map(String::as_str), Some("input a \x1b[A\x1b[A"));
    screen(
        &app,
        "\x1b[2J\x1b[HRestore?\n❯ 1. Restore code and conversation\n  2. Restore conversation\n  3. Restore code\n  4. Never mind\n",
    );
    let _ = app.update(Message::Chat(ChatMsg::RewindStep("a".into(), 2)));
    assert_eq!(fake.said().last().map(String::as_str), Some("input a 2"), "only the conversation");
    screen(&app, "\x1b[2J\x1b[H");
    prompt_box(&app, "❯ arreglá el filtro");
    let _ = app.update(Message::Chat(ChatMsg::RewindStep("a".into(), 3)));
    let said = fake.said();
    assert!(
        said.contains(&"input a \x05\x15\x08".to_string()),
        "the old words are cleared: {said:?}"
    );
    assert_eq!(said.last().map(String::as_str), Some("input a arreglá el filtro de fechas"));
}

#[test]
fn a_rewind_that_cannot_find_the_message_stops_and_keeps_his_words() {
    let (mut app, fake, _scratch) =
        chatting_live(&[said("arreglá el filtro"), answered("listo")], "done");
    let first = chat(&app).main.turns[0].id;
    let _ = app.update(Message::Chat(ChatMsg::EditOld("a".into(), first)));
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    screen(&app, "something else\n");
    let _ = app.update(Message::Chat(ChatMsg::RewindStep("a".into(), 1)));
    assert_eq!(fake.said().last().map(String::as_str), Some("input a /rewind"), "no keys sent");
    assert_eq!(chat(&app).draft.text().trim_end(), "arreglá el filtro", "his words come back");
}

#[test]
fn the_context_meter_shows_how_full_the_context_is() {
    let (mut app, _scratch) = chatting(&[said("hola"), answered("uno")]);
    app.chats.get_mut("a").expect("chatting").status = Some(crate::chat::status::Status {
        model: None,
        context: Some(84_000),
        window: Some(200_000),
        percent: Some(42.0),
        cost_usd: None,
        five_hour: None,
        seven_day: None,
        source: crate::chat::status::Source::StatusLine,
    });
    assert!(ui(&app).find("42%").is_ok());
}

#[test]
fn new_since_the_last_visit_marks_the_first_turn_he_had_not_seen() {
    let (mut app, _scratch) =
        chatting(&[said("hola"), answered("uno"), said("¿y?"), answered("dos")]);
    let seen = chat(&app).main.turns[1].id;
    app.chats.get_mut("a").expect("chatting").visit_mark = Some(seen);
    assert!(ui(&app).find("Nuevo desde tu última visita").is_ok());
    let newest = chat(&app).main.turns.last().map(|v| v.id);
    app.chats.get_mut("a").expect("chatting").visit_mark = newest;
    assert!(ui(&app).find("Nuevo desde tu última visita").is_err(), "nothing new, no line");
}

#[test]
fn a_draft_set_aside_comes_back_from_the_list() {
    let (mut app, _scratch) = chatting(&[said("hola"), answered("uno")]);
    app.chats.get_mut("a").expect("chatting").draft =
        text_editor::Content::with_text("para después");
    let _ = app.update(Message::Chat(ChatMsg::Stash("a".into())));
    assert_eq!(chat(&app).draft.text().trim(), "", "the box is emptied");
    let messages = clicked(&app, "Borradores 1");
    run(&mut app, messages);
    let messages = clicked(&app, "para después");
    run(&mut app, messages);
    assert_eq!(chat(&app).draft.text().trim_end(), "para después");
    assert!(chat(&app).stash.is_empty());
}

#[test]
fn bifurcar_asks_the_daemon_for_a_fork_and_push_is_in_the_rail() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola"), answered("uno")], "done");
    let messages = clicked(&app, "Bifurcar");
    run(&mut app, messages);
    assert!(fake.said().contains(&"fork a".to_string()), "{:?}", fake.said());
    assert!(sized(&app, 1920.0, 1080.0).find("Push").is_ok(), "the rail's branch block pushes");
}

fn key(key: keyboard::Key, modifiers: keyboard::Modifiers) -> text_editor::KeyPress {
    text_editor::KeyPress {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        modifiers,
        text: None,
        status: text_editor::Status::Focused { is_hovered: false },
    }
}

#[test]
fn enter_sends_shift_enter_breaks_the_line_and_a_sleeping_session_is_woken_first() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola"), answered("uno")], "done");
    let keys = app.box_keys(chat(&app), None);
    let enter = keyboard::Key::Named(keyboard::key::Named::Enter);
    let sent =
        super::chat::box_binding("a", key(enter.clone(), keyboard::Modifiers::default()), &keys);
    assert!(matches!(sent, Some(text_editor::Binding::Custom(Message::Chat(ChatMsg::Send(_))))));
    let broke = super::chat::box_binding("a", key(enter, keyboard::Modifiers::SHIFT), &keys);
    assert!(
        !matches!(broke, Some(text_editor::Binding::Custom(Message::Chat(ChatMsg::Send(_))))),
        "Shift+Enter is a new line"
    );
    if let Some(s) = app.snapshot.sessions.iter_mut().find(|s| s.id == "a") {
        s.asleep = true;
    }
    app.chats.get_mut("a").expect("chatting").draft = text_editor::Content::with_text("seguí");
    prompt_box(&app, "❯ ");
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    assert_eq!(fake.said().last().map(String::as_str), Some("wake a"), "woken, not typed into");
    if let Some(s) = app.snapshot.sessions.iter_mut().find(|s| s.id == "a") {
        s.asleep = false;
    }
    let at_ms = chat(&app).sending[0].at_ms;
    let _ = app.update(Message::Chat(ChatMsg::TypeWhenReady("a".into(), at_ms, 200)));
    let said = fake.said();
    let woke = said.iter().position(|s| s == "wake a");
    let typed = said.iter().position(|s| s == "input a seguí");
    assert!(woke.is_some() && woke < typed, "typed once it runs: {said:?}");
}

#[test]
fn attached_files_wait_above_the_box_and_go_pasted_after_his_words_and_text_pastes() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola"), answered("uno")], "done");
    for saved in ["/state/clips/1.png", "/state/adjuntos/informe.pdf", "/state/clips/2.png"] {
        let attached = Ok((PathBuf::from(saved), saved.ends_with(".png")));
        let _ = app.update(Message::Chat(ChatMsg::Attached("a".into(), attached)));
    }
    assert!(fake.said().iter().all(|s| !s.starts_with("input a")), "nothing goes yet");
    {
        let mut ui = ui(&app);
        assert!(ui.find("informe.pdf").is_ok() && ui.find("2.png").is_ok(), "chips in the box");
    }
    let _ = app.update(Message::Chat(ChatMsg::Unstage("a".into(), 2)));
    let left = [PathBuf::from("/state/clips/1.png"), "/state/adjuntos/informe.pdf".into()];
    assert_eq!(chat(&app).staged, left, "× takes one out");
    app.chats.get_mut("a").expect("chatting").draft = text_editor::Content::with_text("mirá");
    prompt_box(&app, "❯ ");
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    let typed: Vec<String> = fake.said().into_iter().filter(|s| s.starts_with("input a")).collect();
    assert_eq!(
        typed,
        [
            "input a mirá ".to_string(),
            "input a \x1b[200~\"/state/clips/1.png\"\x1b[201~\x1b[200~@\"/state/adjuntos/informe.pdf\" \x1b[201~"
                .to_string(),
        ],
        "his words, then the picture as [Image #1] and the PDF as a mention"
    );
    assert!(chat(&app).staged.is_empty(), "the chips go with the message");
    assert!(ui(&app).find("informe.pdf").is_ok(), "the sent bubble names its files");
    all_went(&mut app);
    app.chats.get_mut("a").expect("chatting").staged.push("/state/clips/3.png".into());
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    assert!(
        fake.said().last().is_some_and(|s| s.ends_with("\"/state/clips/3.png\"\x1b[201~")),
        "a picture alone, with no words, is sent too: {:?}",
        fake.said()
    );
    let _ = app.update(Message::Chat(ChatMsg::Unstage("a".into(), 9)));
    let keys = app.box_keys(chat(&app), None);
    let paste = super::chat::box_binding(
        "a",
        key(keyboard::Key::Character("v".into()), keyboard::Modifiers::CTRL),
        &keys,
    );
    assert!(matches!(paste, Some(text_editor::Binding::Custom(Message::Chat(ChatMsg::Paste(_))))));
    let _ = app.update(Message::Chat(ChatMsg::PasteText("a".into(), Some("pegado".into()))));
    assert_eq!(chat(&app).draft.text().trim_end(), "pegado", "text on the clipboard pastes");
}

#[test]
fn the_conversation_says_why_it_shows_nothing() {
    let (mut app, _scratch) = chatting(&[said("hola")]);
    let chat = app.chats.get_mut("a").expect("chatting");
    chat.main = crate::chat::Thread::default();
    chat.failed = Some("No pude leer la transcripción: acceso denegado".into());
    assert!(ui(&app).find("No pude leer la transcripción: acceso denegado").is_ok());
    let chat = app.chats.get_mut("a").expect("chatting");
    chat.failed = None;
    app.local.sessions.entry("a".into()).or_default().transcript = None;
    let mut ui = ui(&app);
    assert!(
        ui.find("esta sesión todavía no reportó su id de Claude Code").is_ok()
            || ui.find("Esperando a Claude Code…").is_ok()
            || ui.find("Iniciando Claude Code…").is_ok(),
        "a session with no transcript yet says it waits"
    );
}

#[test]
fn the_model_picker_sends_model_and_effort_commands() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola"), answered("uno")], "done");
    prompt_box(&app, "❯ ");
    let messages = clicked_id(&app, super::chat::model_button_id("a"));
    run(&mut app, messages);
    let messages = clicked(&app, "Sonnet");
    run(&mut app, messages);
    assert!(fake.said().contains(&"input a /model sonnet".to_string()), "{:?}", fake.said());
    all_went(&mut app);
    let messages = clicked_id(&app, super::chat::model_button_id("a"));
    run(&mut app, messages);
    let messages = clicked(&app, "Alto");
    run(&mut app, messages);
    assert!(fake.said().contains(&"input a /effort high".to_string()), "{:?}", fake.said());
}

#[test]
fn a_table_has_a_copy_button() {
    let (mut app, _scratch) =
        chatting(&[said("hola"), answered("| a | b |\n|---|---|\n| 1 | 2 |")]);
    let messages = clicked(&app, "Copiar tabla");
    run(&mut app, messages);
    assert!(ui(&app).find("✓ Copiado").is_ok());
}

fn clicked_id(app: &App, id: iced::widget::Id) -> Vec<Message> {
    let mut ui = ui(app);
    ui.click(id).expect("the button is on screen");
    ui.into_messages().collect()
}

fn clicked(app: &App, label: &str) -> Vec<Message> {
    let mut ui = ui(app);
    ui.click(label).unwrap_or_else(|_| panic!("{label} is on screen"));
    ui.into_messages().collect()
}

fn chat(app: &App) -> &ChatSession {
    app.chats.get("a").expect("chatting")
}

#[test]
fn a_code_block_has_a_header_with_its_language_copy_and_wrap() {
    let (mut app, _scratch) =
        chatting(&[said("¿cómo?"), answered("Así:\n\n```rust\nfn main() {}\n```\n\nListo.")]);
    {
        let mut ui = ui(&app);
        assert!(ui.find("rust").is_ok(), "the header names the language");
        assert!(ui.find("Ajustar").is_ok());
    }
    let messages = clicked(&app, "Copiar");
    assert!(
        messages.iter().any(|m| matches!(m, Message::Chat(ChatMsg::CopyCode(..)))),
        "the first Copiar is the block's"
    );
    run(&mut app, messages);
    assert!(ui(&app).find("✓ Copiado").is_ok(), "a check mark after copying");
    let messages = clicked(&app, "Ajustar");
    run(&mut app, messages);
    assert_eq!(chat(&app).main.nowrap_code.len(), 1, "Ajustar turns wrapping off");
    let messages = clicked(&app, "Ajustar");
    run(&mut app, messages);
    assert!(chat(&app).main.nowrap_code.is_empty(), "and on again");
}

fn space_in_the_box(app: &App) -> Option<text_editor::Binding<Message>> {
    let keys = app.box_keys(chat(app), app.chat_prompt("a").as_ref());
    let press = text_editor::KeyPress {
        key: keyboard::Key::Named(keyboard::key::Named::Space),
        modified_key: keyboard::Key::Named(keyboard::key::Named::Space),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        modifiers: keyboard::Modifiers::default(),
        text: Some(" ".into()),
        status: text_editor::Status::Focused { is_hovered: false },
    };
    super::chat::box_binding("a", press, &keys)
}

#[test]
fn space_goes_to_claude_codes_voice_with_the_box_empty_or_not() {
    let (mut app, _fake, _scratch) = chatting_live(&[said("hola")], "idle");
    let to_voice = |app: &App| matches!(space_in_the_box(app), Some(text_editor::Binding::Custom(Message::Chat(ChatMsg::VoiceKey(ref id)))) if id == "a");
    assert!(to_voice(&app), "the empty box hands Space to the terminal");
    app.chats.get_mut("a").expect("chat a").draft = text_editor::Content::with_text("hola");
    assert!(to_voice(&app), "with a prompt half written too");
}

/// Space pressed in the box, then still down when the hold check comes.
fn hold_space(app: &mut App) {
    app.space_every = std::time::Duration::ZERO;
    run(app, vec![Message::Chat(ChatMsg::VoiceKey("a".into()))]);
    let seq = app.voice_seq;
    run(app, vec![Message::Chat(ChatMsg::VoiceHold("a".into(), seq))]);
}

#[test]
fn with_text_in_the_box_a_tap_types_its_space_and_a_hold_adds_the_words() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola")], "idle");
    let draft = |app: &App| chat(app).draft.text();
    let set = |app: &mut App, text: &str| {
        let chat = app.chats.get_mut("a").expect("chat a");
        chat.draft = text_editor::Content::with_text(text);
        chat.draft.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
    };
    set(&mut app, "agregá");
    run(&mut app, vec![Message::Chat(ChatMsg::VoiceKey("a".into()))]);
    assert_eq!(draft(&app), "agregá ", "a tap types its space at once");
    // He goes on typing before the tap is told apart, then taps again.
    set(&mut app, "agregá el");
    run(&mut app, vec![Message::Chat(ChatMsg::VoiceKey("a".into()))]);
    assert_eq!(draft(&app), "agregá el ", "a new word's space, not a held key");
    run(&mut app, vec![space_up()]);
    assert!(chat(&app).voice.is_none());
    assert!(!fake.said().iter().any(|s| s == "input a  "), "a tap never reaches Claude Code");

    set(&mut app, "agregá el");
    hold_space(&mut app);
    assert_eq!(draft(&app), "agregá el", "held, the space typed for a tap goes");
    run(&mut app, vec![space_up()]);
    screen(
        &app,
        "────────────────────────────\n> botón de guardar\n────────────────────────────\n",
    );
    run(&mut app, vec![Message::Chat(ChatMsg::VoicePoll("a".into()))]);
    // Settled: the words join what he had typed.
    if let Some(voice) = app.chats.get_mut("a").and_then(|c| c.voice.as_mut()) {
        voice.changed_ms = 0;
    }
    run(&mut app, vec![Message::Chat(ChatMsg::VoicePoll("a".into()))]);
    assert_eq!(draft(&app), "agregá el botón de guardar");
    assert!(fake.said().iter().any(|s| s.contains('\u{15}')), "the terminal's line is emptied");
}

#[test]
fn the_keyboards_own_repeats_never_reach_claude_code() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola")], "idle");
    app.space_every = std::time::Duration::ZERO;
    for _ in 0..5 {
        run(&mut app, vec![Message::Chat(ChatMsg::VoiceKey("a".into()))]);
    }
    assert!(!fake.said().iter().any(|s| s == "input a  "), "{:?}", fake.said());
    let seq = app.voice_seq;
    run(&mut app, vec![Message::Chat(ChatMsg::VoiceHold("a".into(), seq))]);
    assert_eq!(fake.said().iter().filter(|s| *s == "input a  ").count(), 1, "the hold's own");
    assert!(chat(&app).note.as_deref().is_some_and(|n| n.starts_with("Escuchando")));
    assert!(app.voice_repeat.is_some(), "the spaces keep coming from their thread");
}

#[test]
fn a_hold_check_for_an_earlier_press_does_nothing() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola")], "idle");
    app.space_every = std::time::Duration::ZERO;
    run(&mut app, vec![Message::Chat(ChatMsg::VoiceKey("a".into()))]);
    let first = app.voice_seq;
    run(&mut app, vec![space_up()]);
    run(&mut app, vec![Message::Chat(ChatMsg::VoiceKey("a".into()))]);
    run(&mut app, vec![Message::Chat(ChatMsg::VoiceHold("a".into(), first))]);
    assert_eq!(chat(&app).voice.as_ref().map(|v| v.presses), Some(1), "still a tap");
    assert!(!fake.said().iter().any(|s| s == "input a  "));
}

fn space_up() -> Message {
    let space = keyboard::Key::Named(keyboard::key::Named::Space);
    Message::Key(keyboard::Event::KeyReleased {
        key: space.clone(),
        modified_key: space,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::default(),
    })
}

#[test]
fn letting_go_of_space_ends_a_hold() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola")], "idle");
    hold_space(&mut app);
    assert!(chat(&app).voice.as_ref().is_some_and(|v| v.released_ms.is_none()), "still held");
    run(&mut app, vec![space_up()]);
    assert!(chat(&app).voice.as_ref().is_some_and(|v| v.released_ms.is_some()), "Space went up");
    assert!(app.voice_repeat.is_none(), "the spaces stop");
    assert_eq!(chat(&app).note.as_deref(), Some("Transcribiendo…"));
    screen(&app, "────────────────────────────\n> agregá el botón\n────────────────────────────\n");
    run(&mut app, vec![Message::Chat(ChatMsg::VoicePoll("a".into()))]);
    assert!(chat(&app).note.as_deref().is_some_and(|n| n.contains("agregá el botón")));
    // While it transcribes, typing goes on in the box instead of freezing.
    let chat_a = app.chats.get_mut("a").expect("chat a");
    chat_a.draft = text_editor::Content::with_text("ok");
    chat_a.draft.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
    run(&mut app, vec![Message::Chat(ChatMsg::VoiceKey("a".into()))]);
    assert_eq!(chat(&app).draft.text(), "ok ");
    assert_eq!(fake.said().iter().filter(|s| *s == "input a  ").count(), 1, "not to Claude Code");
}

#[test]
fn leaving_the_window_with_space_held_ends_the_dictation() {
    let (mut app, _fake, _scratch) = chatting_live(&[said("hola")], "idle");
    hold_space(&mut app);
    run(&mut app, vec![Message::Focus(false)]);
    assert!(chat(&app).voice.as_ref().is_some_and(|v| v.released_ms.is_some()));
    assert!(app.voice_repeat.is_none());
}

#[test]
fn letting_go_of_a_tap_in_the_empty_box_leaves_nothing() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola")], "idle");
    run(&mut app, vec![Message::Chat(ChatMsg::VoiceKey("a".into()))]);
    run(&mut app, vec![space_up()]);
    assert!(chat(&app).voice.is_none(), "a tap is not a dictation");
    assert!(chat(&app).draft.text().trim().is_empty());
    assert!(fake.said().iter().all(|s| !s.starts_with("input a")), "{:?}", fake.said());
}

#[test]
fn slash_artifacts_opens_hangars_artifacts_view_instead_of_claude_codes_picker() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola")], "idle");
    for typed in ["/artifacts", "/artifact"] {
        app.chats.get_mut("a").expect("chat a").draft = text_editor::Content::with_text(typed);
        run(&mut app, vec![Message::Chat(ChatMsg::Send("a".into()))]);
        assert_eq!(app.view_of("a"), super::panes::View::Artifacts, "{typed}");
        assert!(chat(&app).draft.text().trim().is_empty(), "the box is emptied");
        assert!(!fake.said().iter().any(|s| s.contains("/artifact")), "nothing typed: {typed}");
    }
}

#[test]
fn an_artifact_a_turn_published_is_found_in_its_tool_answer() {
    use hangar_core::chat::{Step, Tool};
    let tool = |input: &str, result: &str| {
        Step::Tool(Tool {
            name: "Artifact".into(),
            input: input.into(),
            result: result.into(),
            ..Tool::default()
        })
    };
    let steps = [
        tool(r#"{"action": "quickstart"}"#, "type_url https://claude.ai/artifact/Templ8"),
        tool(r#"{"file_path": "a.html"}"#, r#"{"url":"https://claude.ai/artifact/BRPq1"}"#),
        tool(r#"{"action": "list"}"#, "https://claude.ai/artifact/Other1"),
        tool(r#"{"file_path": "a.html"}"#, "https://claude.ai/artifact/BRPq1 again"),
    ];
    assert_eq!(super::chat::turn_artifacts(&steps), ["https://claude.ai/artifact/BRPq1"]);
}

/// Claude Code's spinner on the terminal kept attached behind the chat rebuilt the whole window
/// every frame it redrew; it now waits for the daemon thread's slower round, and the terminal
/// wakes the window again once it is on screen.
#[test]
fn the_terminal_behind_the_chat_does_not_wake_the_window() {
    let (mut app, fake, _scratch) = chatting_live(&[said("hola")], "working");
    let (wake, woken) = std::sync::mpsc::channel();
    app.handle = Some(Handle(fake, wake));
    let woke = Arc::new(AtomicU64::new(0));
    let waited = Arc::new(AtomicBool::new(false));
    let (w, h) = (woke.clone(), waited.clone());
    let watched = Screen::detached_waking(
        screen::Size { cols: 80, rows: 24 },
        app.palette.terminal,
        app.views.clone(),
        move || {
            w.fetch_add(1, Ordering::Relaxed);
        },
        move || h.store(true, Ordering::Relaxed),
    );
    if let Some(attached) = app.attached.get_mut("a") {
        attached.screen = watched;
    }
    for _ in 0..3 {
        drop(ui(&app));
    }
    screen(&app, "✻ Shimmying… (3s · esc to interrupt)");
    assert_eq!(woke.load(Ordering::Relaxed), 0, "the chat draws no terminal grid");
    assert!(waited.load(Ordering::Relaxed), "the output waits for the slower round");
    if let Some(chat) = app.chats.get_mut("a") {
        chat.on = false;
    }
    drop(ui(&app));
    assert!(woken.try_recv().is_ok(), "drawn again, the terminal asks for the frame it missed");
    // That frame takes the grid's changes, as every batch from the daemon thread does.
    app.refresh();
    screen(&app, "✶ Shimmying… (4s · esc to interrupt)");
    assert_eq!(woke.load(Ordering::Relaxed), 1, "as a terminal, its output wakes the window");
}
