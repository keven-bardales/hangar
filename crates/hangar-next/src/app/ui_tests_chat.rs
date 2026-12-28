//! Chat mode driven through iced's headless simulator: harness rows, the background strip,
//! previews, folding, selection, links and hover popovers, over conversations built from
//! transcript lines the way the follower builds them.

use super::chat::{ChatMsg, ChatSession};
use super::ui_tests::{press, run, two_tabs, ui};
use super::*;
use crate::chat::select::Gesture;
use crate::chat::worker::Command;
use hangar_chat::{Follower, TaskNote, TaskStatus, TurnId};
use iced_test::simulator;

/// Session `a` in chat mode, showing the turns of `lines`, a transcript written to a scratch
/// folder that is removed when the returned guard drops.
pub(super) fn chatting(lines: &[String]) -> (App, Scratch) {
    let (mut app, _) = two_tabs();
    let scratch = Scratch::new();
    let path = scratch.0.join("s.jsonl");
    std::fs::write(&path, lines.join("\n") + "\n").expect("the scratch transcript is written");
    let (_, update) = Follower::open(&path, &scratch.0, 80, 400).expect("it opens");
    app.local.sessions.entry("a".into()).or_default().transcript = Some(path);
    let chat = app.chats.entry("a".into()).or_insert_with(ChatSession::default);
    chat.on = true;
    chat.main.apply(update);
    (app, scratch)
}

pub(super) struct Scratch(pub PathBuf);

impl Scratch {
    pub(super) fn new() -> Scratch {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("hangar-next-chat-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the scratch folder is made");
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn said(text: &str) -> String {
    serde_json::json!({"type":"user","timestamp":"2026-11-28T14:00:00.000Z","message":{"content":text}})
        .to_string()
}

pub(super) fn answered(text: &str) -> String {
    serde_json::json!({"type":"assistant","timestamp":"2026-11-28T14:00:05.000Z","message":{"content":[{"type":"text","text":text}]}})
        .to_string()
}

fn note(status: TaskStatus) -> TaskNote {
    TaskNote {
        task_id: "b1".into(),
        tool_use_id: "toolu_1".into(),
        output_file: "C:/t/b1.output".into(),
        status,
        summary: "Background command \"cargo test\" completed".into(),
        result: String::new(),
    }
}

fn command(running: bool, ended: Option<TaskNote>) -> Command {
    Command {
        id: "b1".into(),
        output: PathBuf::from("C:/t/b1.output"),
        summary: "Bash(cargo test)".into(),
        running,
        started: String::new(),
        ended,
    }
}

fn tasks(app: &mut App, commands: Vec<Command>) {
    app.chats.get_mut("a").expect("chatting").commands = commands;
}

const NOTIFICATION: &str = "<task-notification>\n<task-id>b1</task-id>\n<tool-use-id>toolu_1</tool-use-id>\n<output-file>C:/t/b1.output</output-file>\n<status>completed</status>\n<summary>Background command \"cargo test\" completed (exit code 0)</summary>\n</task-notification>";

#[test]
fn a_task_notification_is_one_row_that_opens_and_never_raw_under_vos() {
    let (mut app, _scratch) = chatting(&[said(NOTIFICATION)]);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("cargo test terminó").is_ok(), "it is drawn as a row, not his message");
        assert!(ui.find("Abrir la salida").is_err(), "closed until clicked");
        ui.click("cargo test terminó").expect("the row names the command and how it ended");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    let mut ui = ui(&app);
    assert!(ui.find("Abrir la salida").is_ok());
    assert!(ui.find("Ir a la llamada").is_ok());
}

#[test]
fn his_slash_command_and_shell_command_are_his_lines_and_an_interruption_a_divider() {
    let (app, _scratch) = chatting(&[
        said(
            "<command-message>loop</command-message>\n<command-name>/loop</command-name>\n<command-args>5m /foo</command-args>",
        ),
        said("<bash-input>cargo test</bash-input>"),
        said("[Request interrupted by user]"),
    ]);
    let mut ui = ui(&app);
    assert!(ui.find("/loop 5m /foo").is_ok());
    assert!(ui.find("! cargo test").is_ok());
    assert!(ui.find("Interrumpiste al agente").is_ok());
}

#[test]
fn an_edit_shows_its_file_and_counts_folded_and_opens_into_its_diff() {
    let call = serde_json::json!({"type":"assistant","timestamp":"2026-11-28T14:00:05.000Z","message":{"content":[
        {"type":"text","text":"Cambio el filtro."},
        {"type":"tool_use","id":"e1","name":"Edit","input":{"file_path":"src/a.rs"}}]}});
    let answer = serde_json::json!({"type":"user","message":{"content":[
        {"type":"tool_result","tool_use_id":"e1","content":"The file src/a.rs has been updated."}]},
        "toolUseResult":{"filePath":"src/a.rs","originalFile":"x","structuredPatch":[
            {"oldStart":3,"oldLines":2,"newStart":3,"newLines":2,"lines":[" keep","-let old = 1;","+let new = 2;"]}]}});
    let (mut app, _scratch) = chatting(&[call.to_string(), answer.to_string()]);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("+1").is_ok() && ui.find("−1").is_ok(), "the counts show folded");
        assert!(ui.find("let old = 1;").is_err(), "the diff starts folded");
        ui.click("src/a.rs").expect("the edited file's row");
        ui.into_messages().collect()
    };
    let opened: Vec<(String, TurnId, usize)> = messages
        .iter()
        .filter_map(|m| match m {
            Message::Chat(ChatMsg::TogglePreview(id, turn, step)) => {
                Some((id.clone(), *turn, *step))
            }
            _ => None,
        })
        .collect();
    assert_eq!(opened.len(), 1, "a click opens it");
    run(&mut app, messages);
    // The read runs on a worker; the test does it here and hands back what it read.
    let transcript = app.local.sessions["a"].transcript.clone().unwrap();
    let line = (call.to_string().len() + 1) as u64;
    let hunks = hangar_chat::preview::read_hunks(&transcript, line).expect("the line is read");
    let loaded = super::chat::Loaded::Diff(hunks);
    let _ =
        app.update(Message::Chat(ChatMsg::PreviewLoaded("a".into(), (transcript, line), loaded)));
    let mut ui = ui(&app);
    assert!(ui.find("let old = 1;").is_ok(), "a removed line's text shows");
    assert!(ui.find("let new = 2;").is_ok());
    assert!(ui.find("Abrir en el editor").is_ok());
}

#[test]
fn a_long_message_folds_to_its_opening_and_stays_open_across_a_poll() {
    let long: String = (1..=100).map(|n| format!("línea número {n}\n\n")).collect();
    // A message after it, since the last one opens whole on its own.
    let (mut app, _scratch) = chatting(&[said("contame"), answered(&long), said("gracias")]);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("Mostrar menos").is_err(), "it starts folded");
        ui.click("Mostrar todo (199 líneas)").expect("the fold says how long it is");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    {
        let mut ui = ui(&app);
        assert!(ui.find("Mostrar menos").is_ok(), "open, it offers to fold again");
        assert!(ui.find("Mostrar todo (199 líneas)").is_err());
    }
    let thread = &mut app.chats.get_mut("a").unwrap().main;
    let again = thread.turns[1].clone();
    thread.apply(hangar_chat::Update { updated: vec![again], ..Default::default() });
    let mut ui = ui(&app);
    assert!(ui.find("Mostrar menos").is_ok(), "a poll keeps it open");
}

#[test]
fn the_last_message_starts_whole() {
    let long: String = (1..=100).map(|n| format!("línea número {n}\n\n")).collect();
    let (app, _scratch) = chatting(&[said("contame"), answered(&long)]);
    let mut ui = ui(&app);
    assert!(ui.find("Mostrar menos").is_ok(), "the answer he reads now shows whole");
}

#[test]
fn a_turn_folds_to_its_head_and_fold_all_folds_every_turn() {
    let (mut app, _scratch) = chatting(&[said("primera pregunta"), answered("una respuesta")]);
    let _ = app.update(Message::Chat(ChatMsg::FoldAll(true)));
    {
        let mut ui = ui(&app);
        assert!(ui.find("Copiar").is_err(), "folded turns show only their head");
        assert!(ui.find("primera pregunta").is_ok(), "the head says what it was about");
    }
    let _ = app.update(Message::Chat(ChatMsg::FoldAll(false)));
    let mut ui = ui(&app);
    assert!(ui.find("Copiar").is_ok());
}

/// A point on the first line of the text of the turn at `at`: his bubble or an answer.
fn first_line_of(app: &App, at: usize) -> Point {
    let turn = app.chats["a"].main.turns[at].id;
    let mut ui = ui(app);
    let said = ui.find(super::chat::said_id(turn)).expect("the turn's text is there");
    let said = iced_test::selector::Bounded::visible_bounds(&said).expect("on screen");
    Point::new(said.x + 4.0, said.y + 10.0)
}

fn gestures(app: &mut App, events: Vec<iced::Event>, at: Point) -> Vec<Message> {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.point_at(at);
        let _ = ui.simulate(events);
        ui.into_messages().collect()
    };
    run(app, messages.clone());
    messages
}

fn mouse(event: iced::mouse::Event) -> iced::Event {
    iced::Event::Mouse(event)
}

#[test]
fn a_drag_from_one_turn_into_the_next_copies_both_pieces_in_order() {
    let (mut app, _scratch) = chatting(&[said("primera pregunta"), answered("segunda respuesta")]);
    let from = first_line_of(&app, 0);
    let to = first_line_of(&app, 1);
    let left = iced::mouse::Button::Left;
    let pressed = gestures(&mut app, vec![mouse(iced::mouse::Event::ButtonPressed(left))], from);
    assert!(
        pressed
            .iter()
            .any(|m| matches!(m, Message::Chat(ChatMsg::Gesture(_, Gesture::Press { .. })))),
        "a press on his message starts a selection"
    );
    let moved = mouse(iced::mouse::Event::CursorMoved { position: Point::new(to.x + 60.0, to.y) });
    let _ = gestures(&mut app, vec![moved], Point::new(to.x + 60.0, to.y));
    let _ = gestures(&mut app, vec![mouse(iced::mouse::Event::ButtonReleased(left))], to);
    let selection = app.chats["a"].selection.expect("something is selected");
    assert_ne!(selection.anchor.0.0, selection.focus.0.0, "it spans two turns");
    press(&mut app, keyboard::Key::Character("c".into()), Some("c"), keyboard::Modifiers::CTRL);
    let copied = app.chats["a"].last_copy.clone().expect("Ctrl+C copied it");
    let (first, second) = copied.split_once("\n\n").expect("one piece per turn");
    assert!("primera pregunta".ends_with(first) && !first.is_empty(), "{copied:?}");
    assert!("segunda respuesta".starts_with(second) && !second.is_empty(), "{copied:?}");
}

/// Ctrl+C as the focused box sees it.
fn ctrl_c_in_the_box(app: &App) -> Option<iced::widget::text_editor::Binding<Message>> {
    use iced::widget::text_editor;
    let chat = &app.chats["a"];
    let keys = app.box_keys(chat, app.chat_prompt("a").as_ref());
    let press = text_editor::KeyPress {
        key: keyboard::Key::Character("c".into()),
        modified_key: keyboard::Key::Character("c".into()),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        modifiers: keyboard::Modifiers::CTRL,
        text: None,
        status: text_editor::Status::Focused { is_hovered: false },
    };
    super::chat::box_binding("a", press, &keys)
}

fn select_both_turns(app: &mut App) {
    let from = first_line_of(app, 0);
    let to = first_line_of(app, 1);
    let left = iced::mouse::Button::Left;
    let _ = gestures(app, vec![mouse(iced::mouse::Event::ButtonPressed(left))], from);
    let moved = mouse(iced::mouse::Event::CursorMoved { position: Point::new(to.x + 60.0, to.y) });
    let _ = gestures(app, vec![moved], Point::new(to.x + 60.0, to.y));
    let _ = gestures(app, vec![mouse(iced::mouse::Event::ButtonReleased(left))], to);
}

#[test]
fn ctrl_c_while_the_box_has_focus_copies_the_selection_in_the_conversation() {
    let (mut app, _scratch) = chatting(&[said("primera pregunta"), answered("segunda respuesta")]);
    select_both_turns(&mut app);
    let binding = ctrl_c_in_the_box(&app);
    let Some(iced::widget::text_editor::Binding::Custom(message)) = binding else {
        panic!("the focused box hands Ctrl+C to the conversation, got {binding:?}");
    };
    assert!(matches!(message, Message::Chat(ChatMsg::CopySelection(ref id)) if id == "a"));
    run(&mut app, vec![message]);
    let copied = app.chats["a"].last_copy.clone().expect("Ctrl+C copied the selection");
    assert!(copied.contains("pregunta") && copied.contains("segunda"), "{copied:?}");
}

#[test]
fn ctrl_c_with_text_selected_in_the_box_still_copies_the_box() {
    use iced::widget::text_editor;
    let (mut app, _scratch) = chatting(&[said("primera pregunta"), answered("segunda respuesta")]);
    select_both_turns(&mut app);
    let chat = app.chats.get_mut("a").expect("chat a");
    chat.draft = text_editor::Content::with_text("lo que escribo");
    chat.draft.perform(text_editor::Action::SelectAll);
    let binding = ctrl_c_in_the_box(&app);
    assert!(
        !matches!(binding, Some(text_editor::Binding::Custom(_))),
        "the box's own selection keeps the box's copy, got {binding:?}"
    );
    let chat = app.chats.get_mut("a").expect("chat a");
    chat.selection = None;
    chat.draft = text_editor::Content::new();
    assert!(
        !matches!(
            ctrl_c_in_the_box(&app),
            Some(text_editor::Binding::Custom(Message::Chat(ChatMsg::CopySelection(_))))
        ),
        "with nothing selected anywhere Ctrl+C does what it did before"
    );
}

#[test]
fn the_tall_button_makes_the_box_tall_and_back() {
    let (mut app, _scratch) = chatting(&[said("hola")]);
    run(&mut app, vec![Message::Chat(ChatMsg::ToggleTall("a".into()))]);
    assert!(app.chats["a"].box_tall);
    run(&mut app, vec![Message::Chat(ChatMsg::ToggleTall("a".into()))]);
    assert!(!app.chats["a"].box_tall);
}

#[test]
fn a_click_on_a_pasted_picture_in_the_box_opens_it_large() {
    let (mut app, scratch) = chatting(&[said("hola")]);
    let picture = scratch.0.join("captura.png");
    std::fs::write(&picture, b"\x89PNG\r\n\x1a\n").expect("the scratch picture is written");
    app.chats.get_mut("a").expect("chat a").staged.push(picture);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("captura.png").expect("the pasted picture's chip");
        ui.into_messages().collect()
    };
    assert!(
        messages.iter().any(|m| matches!(m, Message::Chat(ChatMsg::View(Some(_))))),
        "{messages:?}"
    );
    run(&mut app, messages);
    assert!(app.chat_viewer.is_some(), "the picture is open over the window");
}

#[test]
fn a_click_on_a_link_with_no_drag_still_opens_it() {
    let (mut app, _scratch) = chatting(&[answered("https://example.com/docs")]);
    let at = first_line_of(&app, 0);
    let moved = mouse(iced::mouse::Event::CursorMoved { position: at });
    let _ = gestures(&mut app, vec![moved], at);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.point_at(at);
        let _ = ui.simulate([mouse(iced::mouse::Event::CursorMoved { position: at })]);
        let _ = ui.simulate(simulator::click());
        ui.into_messages().collect()
    };
    assert!(
        messages.iter().any(
            |m| matches!(m, Message::Chat(ChatMsg::Link(_, l)) if l == "https://example.com/docs")
        ),
        "{messages:?}"
    );
}

#[test]
fn resting_on_a_path_opens_a_popover_with_its_lines_and_leaving_early_sends_nothing() {
    let (mut app, scratch) = chatting(&[answered("mirá `src/a.rs:2`")]);
    std::fs::create_dir_all(scratch.0.join("src")).unwrap();
    std::fs::write(scratch.0.join("src/a.rs"), "fn uno() {}\nfn dos() {}\nfn tres() {}\n").unwrap();
    if let Some(s) = app.snapshot.sessions.iter_mut().find(|s| s.id == "a") {
        s.folder = scratch.0.clone();
    }
    let at = first_line_of(&app, 0);
    let link = Point::new(at.x + 45.0, at.y);
    let hovered =
        gestures(&mut app, vec![mouse(iced::mouse::Event::CursorMoved { position: link })], link);
    let (key, written) = hovered
        .iter()
        .find_map(|m| match m {
            Message::Chat(ChatMsg::Gesture(_, Gesture::Hover(Some(found)))) => Some(found.clone()),
            _ => None,
        })
        .expect("resting on the path reports it");
    assert!(written.ends_with("src/a.rs:2"));
    assert!(!app.chats["a"].hover.as_ref().unwrap().ready, "nothing before the delay");
    let _ = app.update(Message::Chat(ChatMsg::HoverReady("a".into(), key, written.clone())));
    assert!(app.chats["a"].hover.as_ref().unwrap().ready);
    let body = super::chat::hover_lines(
        written.trim_start_matches(hangar_chat::md::PATH_LINK),
        &scratch.0,
    );
    let super::chat::HoverBody::Lines { target, lines, .. } = &body else { panic!("{body:?}") };
    assert_eq!((*target, lines[1].as_str()), (Some(2), "fn dos() {}"));
    let _ = app.update(Message::Chat(ChatMsg::HoverLoaded("a".into(), written.clone(), body)));
    // The simulator's `find` does not look inside a tooltip's overlay; `shots` draws it.
    let shown = app.chats["a"].hover.clone().expect("the popover is up");
    assert!(shown.ready && shown.key == key);
    assert!(
        matches!(&shown.body, Some(super::chat::HoverBody::Lines { target: Some(2), lines, .. }) if lines[1] == "fn dos() {}"),
        "the popover holds the target line"
    );

    // Resting and leaving before the delay ends, in one stretch of pointer moves.
    let _ = app.update(Message::Chat(ChatMsg::Gesture("a".into(), Gesture::Hover(None))));
    let away = Point::new(link.x, link.y + 200.0);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.point_at(link);
        let _ = ui.simulate([mouse(iced::mouse::Event::CursorMoved { position: link })]);
        // The simulator hands widgets the pointer it was pointed at, not the event's.
        ui.point_at(away);
        let _ = ui.simulate([mouse(iced::mouse::Event::CursorMoved { position: away })]);
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(app.chats["a"].hover.is_none(), "moving away closes it");
    let _ = app.update(Message::Chat(ChatMsg::HoverReady("a".into(), key, written)));
    assert!(app.chats["a"].hover.is_none(), "a delay that ends after he left opens nothing");
}

/// A picture of code chips and a nested list, for checking how they sit in a line: run with
/// `HANGAR_SHOTS=<folder> cargo test -p hangar-next prose_shot -- --ignored`.
#[test]
#[ignore = "writes a picture when HANGAR_SHOTS names a folder"]
fn prose_shot() {
    let Ok(folder) = std::env::var("HANGAR_SHOTS") else { return };
    let (app, _scratch) = chatting(&[
        said("¿las skills obligan?"),
        answered(
            "**Sí, las dos son obligatorias en `ship-ticket-web`.** Faltaba un paso.\n\n- **Registro de tickets (`web-evidencias`):** la skill pide actualizarlo.\n- **Evidencia:** pide tres cosas:\n  - el recorrido de QA;\n  - el video.\n- **Para que no se repita:** el paso de PRs (`references/pull-requests.md`) solo decía.",
        ),
    ]);
    let snapshot = ui(&app).snapshot(&app.theme()).expect("it draws");
    let path = PathBuf::from(folder).join("prose.png");
    // An existing picture is compared instead of written, under the renderer's own name.
    let _ = std::fs::remove_file(path.with_file_name("prose-wgpu.png"));
    snapshot.matches_image(&path).expect("the picture is written");
}

/// A picture of the box with a long prompt and a pasted picture, normal and tall: run with
/// `HANGAR_SHOTS=<folder> cargo test -p hangar-next composer_shot -- --ignored`.
#[test]
#[ignore = "writes pictures when HANGAR_SHOTS names a folder"]
fn composer_shot() {
    let Ok(folder) = std::env::var("HANGAR_SHOTS") else { return };
    let (mut app, scratch) = chatting(&[said("hola"), answered("¿Qué hacemos?")]);
    let picture = scratch.0.join("captura.png");
    let logo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/icon-256.png");
    let _ = std::fs::copy(&logo, &picture);
    let long: String = (1..=14).map(|n| format!("línea {n} del prompt largo\n")).collect();
    let chat = app.chats.get_mut("a").expect("chat a");
    chat.staged.push(picture);
    chat.draft = iced::widget::text_editor::Content::with_text(&long);
    for (name, tall) in [("composer", false), ("composer-tall", true)] {
        app.chats.get_mut("a").expect("chat a").box_tall = tall;
        let snapshot = ui(&app).snapshot(&app.theme()).expect("it draws");
        let path = PathBuf::from(&folder).join(format!("{name}.png"));
        let _ = std::fs::remove_file(path.with_file_name(format!("{name}-wgpu.png")));
        snapshot.matches_image(&path).expect("the picture is written");
    }
}

/// Pictures of the chat mode for the report, drawn by the simulator's renderer: run with
/// `HANGAR_SHOTS=<folder> cargo test -p hangar-next shots -- --ignored`.
#[test]
#[ignore = "writes pictures when HANGAR_SHOTS names a folder"]
fn shots() {
    let Ok(folder) = std::env::var("HANGAR_SHOTS") else { return };
    let folder = PathBuf::from(folder);
    let shoot = |app: &App, name: &str, at: Option<Point>| {
        let mut ui = ui(app);
        if let Some(at) = at {
            ui.point_at(at);
            let _ = ui.simulate([mouse(iced::mouse::Event::CursorMoved { position: at })]);
        }
        let snapshot = ui.snapshot(&app.theme()).expect("it draws");
        let path = folder.join(format!("{name}.png"));
        let _ = std::fs::remove_file(&path);
        snapshot.matches_image(&path).expect("the picture is written");
    };
    let failed = NOTIFICATION
        .replace("completed</status>", "failed</status>")
        .replace("completed (exit code 0)", "failed with exit code 101");
    let agent_done = "<task-notification>\n<task-id>a7</task-id>\n<tool-use-id>toolu_7</tool-use-id>\n<status>completed</status>\n<summary>Agent \"Map the chat module\" completed</summary>\n<result>The chat view lives in `crates/hangar-next/src/app/chat.rs`; the follower in `hangar-chat`.</result>\n</task-notification>";
    let (mut app, _scratch) = chatting(&[
        said("corré los tests y avisame"),
        said("<command-message>loop</command-message>\n<command-name>/loop</command-name>\n<command-args>5m /check</command-args>"),
        said(NOTIFICATION),
        said(&failed),
        said(agent_done),
        said("<bash-input>git status --short</bash-input>"),
        said("<bash-stdout> M src/app.rs</bash-stdout><bash-stderr></bash-stderr>"),
        said("[Request interrupted by user]"),
        serde_json::json!({"type":"system","subtype":"compact_boundary","compactMetadata":{"preTokens":314000,"postTokens":31000}}).to_string(),
        answered("Los tests pasan. El fallo de `cargo clippy` era un import de más en `src/app.rs:42`.\n\n📍 Estado: tests verdes\n⏭️ Te necesito para: nada, sigo solo"),
    ]);
    let thread = &mut app.chats.get_mut("a").unwrap().main;
    let agent_row = thread.turns[4].id;
    thread.open.insert(agent_row);
    shoot(&app, "1-harness-rows", None);

    let call = serde_json::json!({"type":"assistant","timestamp":"2026-11-28T14:02:00.000Z","message":{"content":[
        {"type":"text","text":"Cambio el filtro del sidebar."},
        {"type":"tool_use","id":"e1","name":"Edit","input":{"file_path":"src/view.rs"}},
        {"type":"tool_use","id":"e2","name":"Edit","input":{"file_path":"src/app.rs"}}]}});
    let first = serde_json::json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"e1","content":"updated"}]},
        "toolUseResult":{"filePath":"src/view.rs","structuredPatch":[{"oldStart":40,"newStart":40,"lines":[
            "     let shown = cards.iter()","-        .filter(|c| c.keep)","+        .filter(|c| c.keep && !c.hidden)","+        .take(LIMIT)","     .collect();"]}]}});
    let second = serde_json::json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"e2","content":"updated"}]},
        "toolUseResult":{"filePath":"src/app.rs","structuredPatch":[{"oldStart":1,"newStart":1,"lines":["-use std::fmt;"," use std::sync::Arc;"]}]}});
    let (mut app, _scratch2) = chatting(&[
        said("arreglá el filtro"),
        call.to_string(),
        first.to_string(),
        second.to_string(),
    ]);
    let transcript = app.local.sessions["a"].transcript.clone().unwrap();
    let line = (said("arreglá el filtro").len() + 1 + call.to_string().len() + 1) as u64;
    let turn = app.chats["a"].main.turns[1].id;
    let _ = app.update(Message::Chat(ChatMsg::TogglePreview("a".into(), turn, 0)));
    let hunks = hangar_chat::preview::read_hunks(&transcript, line).unwrap();
    let _ = app.update(Message::Chat(ChatMsg::PreviewLoaded(
        "a".into(),
        (transcript, line),
        super::chat::Loaded::Diff(hunks),
    )));
    shoot(&app, "2-inline-diff", None);

    let long: String =
        (1..=60).map(|n| format!("Paso {n}: revisé otra parte del módulo.\n")).collect();
    let (mut app, _scratch3) = chatting(&[
        said("explicame todo el módulo"),
        answered(&long),
        said("y la parte de los tests?"),
        answered("Los tests están en `ui_tests_chat.rs`."),
    ]);
    let first_turn = app.chats["a"].main.turns[0].id;
    let _ = app.update(Message::Chat(ChatMsg::Collapse("a".into(), first_turn)));
    shoot(&app, "3-folding", None);

    let (mut app, _scratch4) = chatting(&[said("corré todo en segundo plano")]);
    tasks(
        &mut app,
        vec![
            Command { started: "2026-11-28T14:00:00Z".into(), ..command(true, None) },
            Command {
                id: "b2".into(),
                summary: "Bash(cargo clippy)".into(),
                ..command(false, Some(note(TaskStatus::Failed)))
            },
            Command {
                id: "b3".into(),
                summary: "Bash(cargo fmt --check)".into(),
                ..command(false, Some(note(TaskStatus::Completed)))
            },
        ],
    );
    let _ = app.update(Message::Chat(ChatMsg::ToggleFinished("a".into())));
    shoot(&app, "4-background-strip", None);

    let (mut app, scratch5) =
        chatting(&[answered("El cambio está en `src/a.rs:3`, mirá la función `dos`.")]);
    std::fs::create_dir_all(scratch5.0.join("src")).unwrap();
    std::fs::write(
        scratch5.0.join("src/a.rs"),
        "fn uno() {}\n\nfn dos() -> u32 {\n    2\n}\n\nfn tres() {}\n",
    )
    .unwrap();
    if let Some(s) = app.snapshot.sessions.iter_mut().find(|s| s.id == "a") {
        s.folder = scratch5.0.clone();
    }
    let at = first_line_of(&app, 0);
    let link = Point::new(at.x + 150.0, at.y);
    let hovered =
        gestures(&mut app, vec![mouse(iced::mouse::Event::CursorMoved { position: link })], link);
    if let Some((key, written)) = hovered.iter().find_map(|m| match m {
        Message::Chat(ChatMsg::Gesture(_, Gesture::Hover(Some(found)))) => Some(found.clone()),
        _ => None,
    }) {
        let _ = app.update(Message::Chat(ChatMsg::HoverReady("a".into(), key, written.clone())));
        let body = super::chat::hover_lines(
            written.trim_start_matches(hangar_chat::md::PATH_LINK),
            &scratch5.0,
        );
        let _ = app.update(Message::Chat(ChatMsg::HoverLoaded("a".into(), written, body)));
    }
    shoot(&app, "5-hover-popover", Some(link));

    let (mut app, _scratch6) =
        chatting(&[said("primera pregunta larga"), answered("segunda respuesta, con más texto")]);
    let from = first_line_of(&app, 0);
    let to = first_line_of(&app, 1);
    let left = iced::mouse::Button::Left;
    let _ = gestures(
        &mut app,
        vec![mouse(iced::mouse::Event::ButtonPressed(left))],
        Point::new(from.x + 40.0, from.y),
    );
    let end = Point::new(to.x + 120.0, to.y);
    let _ = gestures(&mut app, vec![mouse(iced::mouse::Event::CursorMoved { position: end })], end);
    let _ = gestures(&mut app, vec![mouse(iced::mouse::Event::ButtonReleased(left))], end);
    shoot(&app, "6-selection", None);
}

#[test]
fn a_finished_command_leaves_the_strip_for_a_counter_that_lists_it() {
    let (mut app, _scratch) = chatting(&[said("corré los tests")]);
    tasks(&mut app, vec![command(true, None)]);
    {
        let mut ui = ui(&app);
        assert!(ui.find("Bash(cargo test)").is_ok(), "a running command is in the strip");
    }
    tasks(&mut app, vec![command(false, Some(note(TaskStatus::Completed)))]);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("Bash(cargo test)").is_err(), "a finished one is not");
        ui.click("1 terminada").expect("the counter is there");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    let mut ui = ui(&app);
    assert!(ui.find("Bash(cargo test)").is_ok(), "the counter lists it");
    assert!(ui.find("Abrir la salida").is_ok());
}

#[test]
fn a_failed_command_stays_in_the_strip_until_it_is_opened() {
    let (mut app, _scratch) = chatting(&[said("corré los tests")]);
    tasks(&mut app, vec![command(false, Some(note(TaskStatus::Failed)))]);
    {
        let mut ui = ui(&app);
        assert!(ui.find("Bash(cargo test) · falló").is_ok());
        assert!(ui.find("1 terminada · 1 falló").is_ok());
    }
    let _ = app
        .update(Message::Chat(ChatMsg::Open("a".into(), super::chat::Open::Output("b1".into()))));
    let _ = app.update(Message::Chat(ChatMsg::Open("a".into(), super::chat::Open::Session)));
    let mut ui = ui(&app);
    assert!(ui.find("Bash(cargo test) · falló").is_err(), "seen, it leaves");
    assert!(ui.find("1 terminada · 1 falló").is_ok(), "the counter keeps it");
}

#[test]
fn with_no_background_work_there_is_no_strip() {
    let (app, _scratch) = chatting(&[said("hola")]);
    let mut ui = ui(&app);
    assert!(ui.find("En segundo plano").is_err());
    assert!(ui.find("1 terminada").is_err());
}

#[test]
fn a_path_in_the_chat_opens_in_the_code_view_and_one_outside_the_worktree_in_vs_code() {
    let (mut app, _) = two_tabs();
    let folder = std::env::temp_dir().join(format!("hangar-next-chat-wire-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(folder.join("src").join("lib.rs"), "a\nb\nc\nd\n").unwrap();
    app.snapshot.sessions[0].folder = folder.clone();
    let take = || super::terminal::OUTSIDE.with(|o| std::mem::take(&mut *o.borrow_mut()));
    take();
    let link = format!("{}src/lib.rs:3", hangar_chat::md::PATH_LINK);
    let _ = app.update(Message::Chat(ChatMsg::Link("a".into(), link)));
    assert!(matches!(app.overlay, Overlay::OpenWith(_)), "a click asks where it opens");
    assert!(ui(&app).find("Hangar").is_ok(), "a file of the worktree can open in the window");
    let _ = app.update(Message::OpenWith(super::code::Opener::Hangar));
    assert!(take().is_empty(), "a file of the worktree stays in the window");
    let at = app.ides.get("a").and_then(|ide| ide.editor()).map(|e| e.location());
    let at = at.expect("the code view has the file open");
    assert_eq!((at.path, at.line), (folder.join("src").join("lib.rs"), 2), "at line 3");
    let far = std::env::temp_dir().join("hangar-next-elsewhere.rs");
    std::fs::write(&far, "x").unwrap();
    let link = format!("{}{}:1", hangar_chat::md::PATH_LINK, far.display());
    let _ = app.update(Message::Chat(ChatMsg::Link("a".into(), link)));
    assert!(ui(&app).find("Hangar").is_err(), "a file outside the worktree is not offered to it");
    super::code::LAUNCHED.with(|l| l.borrow_mut().clear());
    let _ = app.update(Message::OpenWith(super::code::Opener::VsCode));
    let launched = super::code::LAUNCHED.with(|l| l.borrow().clone());
    let goto = format!("{}:1", far.display());
    let vscode = super::code::vscode().to_string();
    assert_eq!(launched, [(vscode, vec!["--goto".to_string(), goto])]);
    // Windows only finds VS Code's batch-file launcher by its full name.
    if cfg!(windows) {
        assert_eq!(super::code::vscode(), "code.cmd");
    }
    std::fs::remove_file(&far).ok();
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn a_range_in_the_chat_opens_at_its_first_line_like_the_terminal_reads_it() {
    let (mut app, _) = two_tabs();
    let folder =
        std::env::temp_dir().join(format!("hangar-next-chat-range-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(
        folder.join("src").join("lib.rs"),
        "a
b
c
d
e
f
",
    )
    .unwrap();
    app.snapshot.sessions[0].folder = folder.clone();
    let link = format!("{}src/lib.rs:4-6", hangar_chat::md::PATH_LINK);
    let _ = app.update(Message::Chat(ChatMsg::Link("a".into(), link)));
    let _ = app.update(Message::OpenWith(super::code::Opener::Hangar));
    let at = app.ides.get("a").and_then(|ide| ide.editor()).map(|e| e.location());
    let at = at.expect("the code view has the file open");
    let lib = folder.join("src").join("lib.rs");
    assert_eq!((at.path, at.line), (lib, 3), "at the range's first line");
    let body = super::chat::hover_lines("src/lib.rs:4-6", &folder);
    let super::chat::HoverBody::Lines { target, .. } = body else { panic!("{body:?}") };
    assert_eq!(target, Some(4), "the popover lights the range's first line");
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn a_long_code_block_folds_to_its_opening_and_opens_on_a_click() {
    let code: String = (1..=40).map(|n| format!("let x{n} = {n};\n")).collect();
    let (mut app, _scratch) = chatting(&[answered(&format!("Así:\n\n```rust\n{code}```"))]);
    // The message is long too; open it so only the code block's own fold is left.
    let turn = app.chats["a"].main.turns[0].id;
    app.chats.get_mut("a").unwrap().main.unfolded.insert(turn);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Mostrar todo el código (40 líneas)").expect("the fold says how long it is");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    let mut ui = ui(&app);
    assert!(ui.find("Mostrar todo el código (40 líneas)").is_err(), "open, it is whole");
    assert!(ui.find("Mostrar menos código").is_ok());
}

#[test]
fn ctrl_e_folds_the_turn_under_the_pointer() {
    let (mut app, _scratch) = chatting(&[said("primera pregunta"), answered("una respuesta")]);
    let at = first_line_of(&app, 1);
    let _ = gestures(&mut app, vec![mouse(iced::mouse::Event::CursorMoved { position: at })], at);
    let answer = app.chats["a"].main.turns[1].id;
    press(&mut app, keyboard::Key::Character("e".into()), Some("e"), keyboard::Modifiers::CTRL);
    assert!(app.chats["a"].main.collapsed.contains(&answer), "the turn under the pointer folds");
    assert_eq!(app.chats["a"].main.collapsed.len(), 1, "and only that one");
    press(&mut app, keyboard::Key::Character("e".into()), Some("e"), keyboard::Modifiers::CTRL);
    assert!(app.chats["a"].main.collapsed.is_empty(), "again, it opens");
}

#[test]
fn in_compact_density_the_footer_and_the_strip_share_one_row() {
    let reply = "Listo.\n\n📍 Estado: corriendo\n⏭️ Te necesito para: nada, sigo solo";
    let (mut app, _scratch) = chatting(&[said("corré todo"), answered(reply)]);
    tasks(&mut app, vec![command(true, None)]);
    let row_of = |app: &App, said: &str| {
        let mut ui = ui(app);
        let found = ui.find(said).expect("it is drawn");
        iced_test::selector::Bounded::visible_bounds(&found).expect("on screen").y
    };
    // The footer shows once the answer that says it is scrolled out of view.
    let away = super::chat::Scroll { offset: 900.0, viewport: 600.0, content: 3000.0 };
    run(&mut app, vec![Message::Chat(ChatMsg::Scrolled("a".into(), away))]);
    let footer = row_of(&app, "Estado: corriendo");
    let strip = row_of(&app, "Bash(cargo test)");
    assert!((strip - footer).abs() < 10.0, "comfortable: one row too ({footer} and {strip})");
    app.local.settings.chat.density = "compacta".into();
    let footer = row_of(&app, "Estado: corriendo");
    let strip = row_of(&app, "Bash(cargo test)");
    assert!((strip - footer).abs() < 10.0, "compact: one row ({footer} and {strip})");
}

/// How the chat area of a 1280x800 window splits: its height, the list's viewport, and the
/// messages column's width.
pub(super) fn chat_space(app: &App) -> (f32, f32, f32) {
    chat_space_at(app, 1280.0, 800.0)
}

/// [`chat_space`] in a window of `width` by `height`.
pub(super) fn chat_space_at(app: &App, width: f32, height: f32) -> (f32, f32, f32) {
    let mut ui = sized(app, width, height);
    let column = ui.find(super::chat::column_id("a")).expect("the reading column is drawn");
    let column = iced_test::selector::Bounded::visible_bounds(&column).expect("on screen").width;
    let search = ui.find(crate::icons::Icon::Message.glyph()).expect("the chat header is drawn");
    let search = iced_test::selector::Bounded::visible_bounds(&search).expect("on screen");
    let top = search.y + search.height / 2.0 - 16.0;
    let middle = Point::new(width / 2.0 + 200.0, top + 200.0);
    ui.point_at(middle);
    let wheel = iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: 3.0 },
    };
    let _ = ui.simulate([mouse(wheel)]);
    let viewport = ui
        .into_messages()
        .find_map(|m| match m {
            Message::Chat(ChatMsg::Scrolled(_, scroll)) => Some(scroll.viewport),
            _ => None,
        })
        .expect("the list reports its viewport");
    (height - top, viewport, column)
}

/// The window drawn at `width` by `height` with its fonts.
pub(super) fn sized(app: &App, width: f32, height: f32) -> simulator::Simulator<'_, Message> {
    let settings = iced::Settings {
        fonts: FONTS.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect(),
        default_font: UI,
        ..iced::Settings::default()
    };
    simulator::Simulator::with_size(settings, (width, height), app.view())
}

#[test]
fn at_1280_by_800_the_messages_take_most_of_the_chat_area() {
    let reply = "Listo.\n\n📍 Estado: corriendo\n⏭️ Te necesito para: nada, sigo solo";
    let mut lines: Vec<String> = (0..30).map(|n| answered(&format!("respuesta {n}"))).collect();
    lines.push(said("corré todo"));
    lines.push(answered(reply));
    let (mut app, _scratch) = chatting(&lines);
    tasks(&mut app, vec![command(true, None)]);
    let (area, viewport, _) = chat_space(&app);
    let shown = viewport / area;
    eprintln!("chat area {area:.0} px, messages {viewport:.0} px, {:.0}%", shown * 100.0);
    // The box takes its own full-width line of three lines, which costs about 8 points.
    assert!(shown >= 0.70, "{viewport:.0} of {area:.0} px show messages");
    let (area, viewport, column) = chat_space_at(&app, 1920.0, 1080.0);
    let shown = viewport / area;
    eprintln!("1920x1080: area {area:.0}, messages {viewport:.0}, {:.0}%", shown * 100.0);
    assert!(shown >= 0.70, "{viewport:.0} of {area:.0} px show messages at 1920x1080");
    assert_eq!(column, crate::chat::side::COLUMN, "the column stops at 768 px of text");
}

#[test]
fn two_running_tasks_fold_into_one_chip_that_lists_them() {
    let (mut app, _scratch) = chatting(&[said("corré todo")]);
    let other =
        Command { id: "b2".into(), summary: "Bash(cargo clippy)".into(), ..command(true, None) };
    tasks(&mut app, vec![command(true, None), other]);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("Bash(cargo test)").is_err(), "not one chip each");
        ui.click("2 en segundo plano").expect("one chip for both");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    let mut ui = ui(&app);
    assert!(ui.find("Bash(cargo test)").is_ok() && ui.find("Bash(cargo clippy)").is_ok());
}

#[test]
fn the_key_row_waits_behind_its_button() {
    let (mut app, _scratch) = chatting(&[said("hola")]);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("Interrumpir al agente").is_err(), "hidden at first");
        ui.click(crate::icons::Icon::Keyboard.glyph()).expect("the button that shows it");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    let mut ui = ui(&app);
    assert!(ui.find("Interrumpir al agente").is_ok(), "Esc and its name show");
    let clip = crate::icons::Icon::Paperclip.glyph();
    assert!(ui.find("Enviar").is_ok() && ui.find(clip).is_ok(), "on the box's row");
}

#[test]
fn resting_on_a_name_in_code_asks_for_it_and_a_click_goes_to_its_definition() {
    let (mut app, scratch) = chatting(&[answered("`follow_poll` lee el archivo")]);
    let at = first_line_of(&app, 0);
    let name = Point::new(at.x + 20.0, at.y);
    let hovered =
        gestures(&mut app, vec![mouse(iced::mouse::Event::CursorMoved { position: name })], name);
    let (key, link) = hovered
        .iter()
        .find_map(|m| match m {
            Message::Chat(ChatMsg::Gesture(_, Gesture::Hover(Some(found)))) => Some(found.clone()),
            _ => None,
        })
        .expect("resting on the name reports it");
    assert_eq!(link, "hangar-symbol:follow_poll");
    let task = app.update(Message::Chat(ChatMsg::HoverReady("a".into(), key, link.clone())));
    assert!(app.chats["a"].hover.as_ref().unwrap().ready);
    drop(task);
    let found = crate::chat::hover::Found {
        name: "follow_poll".into(),
        path: scratch.0.join("src").join("worker.rs"),
        line: 12,
        column: 4,
        signature: Some("fn follow_poll(&mut self)".into()),
        first: 9,
        lines: vec!["fn follow_poll(&mut self) {".into()],
    };
    let body = super::chat::HoverBody::Symbol(found);
    let _ = app.update(Message::Chat(ChatMsg::HoverLoaded("a".into(), link.clone(), body)));
    assert!(app.chats["a"].symbols.contains_key("follow_poll"), "kept for the session");
    let take = || super::terminal::OUTSIDE.with(|o| std::mem::take(&mut *o.borrow_mut()));
    take();
    let _ = app.update(Message::Chat(ChatMsg::Link("a".into(), link)));
    let opened = take();
    let in_code = app.ides.get("a").and_then(|ide| ide.editor()).map(|e| e.location());
    assert!(
        opened.iter().any(|(_, line, _)| *line == Some(12)) || in_code.is_some(),
        "the definition opens at its line: {opened:?}"
    );
}

#[test]
fn a_turn_says_how_long_the_agent_worked_and_queued_messages_wait_as_chips() {
    let worked = r#"{"type":"system","subtype":"turn_duration","durationMs":245000,"timestamp":"2026-11-28T14:04:00.000Z"}"#;
    let queued = r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-28T14:04:01.000Z","content":"y después corré clippy"}"#;
    let (app, _scratch) = chatting(&[
        said("corré los tests"),
        answered("listo"),
        worked.to_string(),
        queued.to_string(),
    ]);
    let mut ui = ui(&app);
    assert!(ui.find("· trabajó 4m 5s").is_ok(), "a reply with no work says it beside its time");
    assert!(ui.find("En cola").is_ok());
    assert!(ui.find("y después corré clippy").is_ok(), "his message waits as a chip");
}

#[test]
fn a_selection_offers_no_quote_button_over_the_box() {
    let (mut app, _scratch) = chatting(&[answered("una respuesta larga")]);
    let turn = app.chats["a"].main.turns[0].id;
    let selection = super::chat::Selection { anchor: ((turn, 0), 4), focus: ((turn, 0), 13) };
    app.chats.get_mut("a").unwrap().selection = Some(selection);
    let mut ui = ui(&app);
    assert!(ui.find("Citar en la respuesta").is_err(), "selecting text only selects it");
}

#[test]
fn a_minimap_mark_jumps_to_its_turn() {
    let lines: Vec<String> = (0..12).map(|n| answered(&format!("respuesta {n}"))).collect();
    let (app, _scratch) = chatting(&lines);
    let marks = app.chats["a"].main.minimap();
    assert_eq!(marks.len(), 12);
    // The minimap alone, 10 px wide and 600 tall, as the pane draws it beside the list.
    let settings = iced::Settings::default();
    let strip = app.minimap_view("a", &marks);
    let messages: Vec<Message> = {
        let mut ui = simulator::Simulator::with_size(settings, (10.0, 600.0), strip);
        ui.point_at(Point::new(5.0, 10.0));
        let _ = ui.simulate(simulator::click());
        ui.into_messages().collect()
    };
    let jumped = messages.iter().find_map(|m| match m {
        Message::Chat(ChatMsg::JumpTo(_, turn)) => Some(*turn),
        _ => None,
    });
    assert_eq!(jumped, Some(marks[0].turn), "the top mark is the oldest turn: {messages:?}");

    // Tall turns: their heights add past what iced's portions hold, and must not crash it.
    let tall: Vec<crate::chat::MiniMark> = (0..120)
        .map(|turn| crate::chat::MiniMark {
            turn,
            weight: 9_000.0,
            kind: crate::chat::MarkKind::Plain,
        })
        .collect();
    let strip = app.minimap_view("a", &tall);
    let mut ui = simulator::Simulator::with_size(iced::Settings::default(), (10.0, 600.0), strip);
    let _ = ui.snapshot(&iced::Theme::Dark);
}

fn pasted(at: &str) -> String {
    let image = serde_json::json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgo="}});
    serde_json::json!({"type":"user","timestamp":at,"message":{"content":[image, {"type":"text","text":"[Image #1] mirá"}]}})
        .to_string()
}

#[test]
fn the_media_panel_lists_screenshots_documents_and_videos_and_opens_them() {
    let (mut app, scratch) = chatting(&[
        pasted("2026-11-28T14:00:00.000Z"),
        pasted("2026-11-28T14:00:20.000Z"),
        said("revisá `docs/plan.md` y el video `demo.mp4`"),
    ]);
    let wide = super::header_menu::Group::Chat { wide: false };
    let medios = "Medios: imágenes, capturas, documentos y rutas";
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(super::header_menu::button_id("a", wide)).expect("the conversation's menu");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(medios).expect("the media row of the conversation's menu");
        ui.into_messages().collect()
    };
    assert!(
        messages.iter().any(|m| matches!(m, Message::HeaderPick(b) if matches!(**b, Message::Chat(ChatMsg::ToggleMedia(_))))),
        "{messages:?}"
    );
    let _ = app.update(Message::Chat(ChatMsg::ToggleMedia("a".into())));
    assert!(app.chats["a"].media_open);
    {
        let mut ui = ui(&app);
        assert!(ui.find("Leyendo la conversación…").is_ok(), "read off the window's thread");
    }
    // The read runs on a worker; the test does it here and hands back what it found.
    let transcript = app.local.sessions["a"].transcript.clone().unwrap();
    let text = std::fs::read_to_string(&transcript).unwrap();
    let conversation = hangar_chat::Conversation::parse(&text);
    let shared = hangar_chat::media::shared(&conversation, &scratch.0);
    let _ = app.update(Message::Chat(ChatMsg::MediaRead("a".into(), shared)));
    {
        let mut ui = ui(&app);
        assert!(ui.find("Capturas").is_ok());
        assert!(ui.find("Documentos").is_ok() && ui.find("Videos").is_ok());
    }
    let groups = hangar_chat::media::picture_groups(app.chats["a"].media.as_ref().unwrap());
    assert_eq!(groups, [vec![0, 1]], "two screenshots 20 s apart are one group");
    // A Markdown document of the panel opens formatted in the viewer, as a .md link does.
    let take = || super::terminal::OUTSIDE.with(|o| std::mem::take(&mut *o.borrow_mut()));
    take();
    let plan = scratch.0.join("docs/plan.md");
    std::fs::create_dir_all(scratch.0.join("docs")).unwrap();
    std::fs::write(&plan, "# Plan\n").unwrap();
    let _ = app.update(Message::Chat(ChatMsg::OpenShared("a".into(), plan.clone())));
    assert!(take().is_empty(), "not VS Code");
    let viewer = app.artifacts.viewer.as_ref().expect("the viewer");
    assert_eq!(viewer.label.url, plan.to_string_lossy());
}

#[test]
fn the_viewer_walks_the_pictures_with_the_arrows_and_space_and_esc_closes_it() {
    let (mut app, scratch) = chatting(&[said("hola")]);
    let pics = vec![
        super::media::Pic::File(scratch.0.join("a.png")),
        super::media::Pic::File(scratch.0.join("b.png")),
        super::media::Pic::File(scratch.0.join("c.png")),
    ];
    let _ = app.update(Message::Chat(ChatMsg::Gallery("a".into(), pics, 0)));
    assert!(app.chat_viewer.is_some());
    let at = |app: &App| app.chats["a"].gallery_at;
    let key = |app: &mut App, named: keyboard::key::Named| {
        press(app, keyboard::Key::Named(named), None, keyboard::Modifiers::empty());
    };
    key(&mut app, keyboard::key::Named::ArrowRight);
    assert_eq!(at(&app), Some(1), "Right is the next");
    key(&mut app, keyboard::key::Named::Space);
    assert_eq!(at(&app), Some(2), "Space too");
    key(&mut app, keyboard::key::Named::ArrowRight);
    assert_eq!(at(&app), Some(0), "past the last it starts over");
    key(&mut app, keyboard::key::Named::ArrowLeft);
    assert_eq!(at(&app), Some(2), "Left is the one before");
    key(&mut app, keyboard::key::Named::Escape);
    assert!(app.chat_viewer.is_none() && at(&app).is_none(), "Esc closes it");
}

/// The speed budget of `docs/chat-experience.md`, item 8, over 400 loaded turns: a poll, a
/// frame (building the view and drawing it in the simulator), a scroll, and opening a
/// 300-line diff. Run with `cargo test -p hangar-next chat_speed -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn chat_speed_over_a_long_conversation() {
    let mut lines: Vec<String> = Vec::new();
    for n in 0..200 {
        lines.push(said(&format!("pregunta {n} sobre `src/app.rs:{n}` y `follow_poll`")));
        let body: String = (0..6).map(|l| format!("línea {l} de la respuesta {n}\n\n")).collect();
        lines.push(answered(&format!("{body}```rust\nfn x{n}() {{}}\n```")));
    }
    let (mut app, scratch) = chatting(&lines);
    assert_eq!(app.chats["a"].main.turns.len(), 400);
    let path = scratch.0.join("s.jsonl");
    let (mut follower, _) = hangar_chat::Follower::open(&path, &scratch.0, 80, 400).unwrap();
    let rounds = 20;

    // A poll: one appended line read, parsed and applied.
    let mut poll = std::time::Duration::ZERO;
    for n in 0..rounds {
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        use std::io::Write;
        writeln!(file, "{}", answered(&format!("más {n}"))).unwrap();
        let started = std::time::Instant::now();
        let update = follower.poll().unwrap();
        app.chats.get_mut("a").unwrap().main.apply(update);
        poll += started.elapsed();
    }
    // A frame: the view built, then drawn again by a simulator that already laid it out (a
    // new simulator also loads the fonts, which a running window does once).
    let mut build = std::time::Duration::ZERO;
    for _ in 0..rounds {
        let started = std::time::Instant::now();
        let _ = app.view();
        build += started.elapsed();
    }
    let mut sim = ui(&app);
    let _ = sim.snapshot(&iced::Theme::Dark);
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        let _ = sim.snapshot(&iced::Theme::Dark);
    }
    let draw = started.elapsed() / rounds;
    drop(sim);
    // A scroll: the rows worked out again for a new offset, as `Scrolled` does.
    let mut scroll = std::time::Duration::ZERO;
    for n in 0..rounds {
        let started = std::time::Instant::now();
        let offset = n as f32 * 300.0;
        let at = super::chat::Scroll { offset, viewport: 700.0, content: 40_000.0 };
        let _ = app.update(Message::Chat(ChatMsg::Scrolled("a".into(), at)));
        scroll += started.elapsed();
    }
    // A 300-line diff preview opened: its rows built and drawn.
    let hunk: Vec<hangar_chat::DiffLine> = (0..300)
        .map(|n| hangar_chat::DiffLine {
            mark: if n % 2 == 0 { hangar_chat::Mark::Added } else { hangar_chat::Mark::Removed },
            old: Some(n),
            new: Some(n),
            text: format!("let value_{n} = compute({n});"),
        })
        .collect();
    let p = &app.palette;
    let loaded = super::chat::Loaded::Diff(vec![hunk]);
    let started = std::time::Instant::now();
    let drawn = super::chat::diff_view("a", Some(&loaded), scratch.0.join("a.rs"), p);
    let diff_build = started.elapsed();
    let mut sim = simulator::Simulator::with_size(iced::Settings::default(), (900.0, 800.0), drawn);
    let _ = sim.snapshot(&iced::Theme::Dark);
    let started = std::time::Instant::now();
    let _ = sim.snapshot(&iced::Theme::Dark);
    let diff_draw = started.elapsed();
    println!(
        "chat speed (debug build, 400 turns): poll {:?}, view built {:?}, view drawn {:?}, scroll {:?}, 300-line diff built {:?} and drawn {:?}",
        poll / rounds,
        build / rounds,
        draw,
        scroll / rounds,
        diff_build,
        diff_draw,
    );
}

#[test]
fn ctrl_shift_h_shows_the_conversation_and_back_with_the_terminal_kept() {
    let (mut app, fake) = two_tabs();
    let _ = app.update(Message::Run(crate::keymap::Action::Conversation));
    assert!(app.chat_on("a"), "the session reads as a conversation");
    assert!(fake.said().iter().all(|s| !s.starts_with("kill")), "its terminal stays");
    let _ = app.update(Message::Run(crate::keymap::Action::Conversation));
    assert!(!app.chat_on("a"), "and back to the terminal");
}

#[test]
fn enviar_types_the_box_into_the_terminal_and_copiar_copies_the_message() {
    let (mut app, fake) = two_tabs();
    let scratch = Scratch::new();
    let path = scratch.0.join("s.jsonl");
    std::fs::write(&path, answered("una respuesta") + "\n").unwrap();
    let (_, update) = Follower::open(&path, &scratch.0, 80, 400).unwrap();
    app.local.sessions.entry("a".into()).or_default().transcript = Some(path);
    let chat = app.chats.entry("a".into()).or_insert_with(ChatSession::default);
    chat.on = true;
    chat.main.apply(update);
    let typed = iced::widget::text_editor::Edit::Paste(std::sync::Arc::new("hola".into()));
    chat.draft.perform(iced::widget::text_editor::Action::Edit(typed));
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Enviar").expect("the send button");
        ui.click("Copiar").expect("the message's copy button");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(fake.said().iter().any(|s| s == "input a hola"), "{:?}", fake.said());
    assert!(app.chats["a"].draft.text().trim().is_empty(), "the box empties");
    let mut ui = ui(&app);
    assert!(ui.find("✓ Copiado").is_ok(), "Copiar turns into Copiado");
}

#[test]
fn a_tool_row_opens_its_arguments_and_answer() {
    let call = serde_json::json!({"type":"assistant","timestamp":"2026-11-28T14:00:05.000Z","message":{"content":[
        {"type":"text","text":"Corro los tests."},
        {"type":"tool_use","id":"t1","name":"Bash","input":{"command":"cargo test"}}]}});
    let (mut app, _scratch) = chatting(&[call.to_string()]);
    {
        let mut ui = ui(&app);
        assert!(ui.find("{\n  \"command\": \"cargo test\"\n}").is_err(), "closed at first");
    }
    let turn = app.chats["a"].main.turns[0].id;
    let _ = app.update(Message::Chat(ChatMsg::ToggleTurn("a".into(), turn)));
    {
        let mut ui = ui(&app);
        assert!(ui.find("sin respuesta todavía").is_ok(), "a call with no answer yet says so");
    }
    let _ = app.update(Message::Chat(ChatMsg::ToggleStep("a".into(), turn, 0)));
    let mut ui = ui(&app);
    assert!(ui.find("{\n  \"command\": \"cargo test\"\n}").is_ok(), "its arguments as JSON");
}

#[test]
fn a_turn_draws_eight_pictures_and_opens_the_rest_in_the_viewer() {
    let image = serde_json::json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgo="}});
    let mut content: Vec<serde_json::Value> = (0..10).map(|_| image.clone()).collect();
    content.push(serde_json::json!({"type":"text","text":"diez capturas"}));
    let line = serde_json::json!({"type":"user","timestamp":"2026-11-28T14:00:00.000Z","message":{"content":content}});
    let (mut app, _scratch) = chatting(&[line.to_string()]);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("imagen…").is_ok(), "the first ones wait to be read");
        ui.click("+2 más").expect("the two past eight wait behind a button");
        ui.into_messages().collect()
    };
    let opened = messages.iter().find_map(|m| match m {
        Message::Chat(ChatMsg::Gallery(_, pics, at)) => Some((pics.len(), *at)),
        _ => None,
    });
    assert_eq!(opened, Some((10, 8)), "the viewer opens on the ninth, all ten to walk");
    run(&mut app, messages);
    assert_eq!(app.chats["a"].gallery_at, Some(8));
}

/// The bounds of the container with this id, drawn at `width` by 800.
fn bounds_of(app: &App, width: f32, id: iced::widget::Id) -> Option<iced::Rectangle> {
    let mut ui = sized(app, width, 800.0);
    let found = ui.find(id).ok()?;
    iced_test::selector::Bounded::visible_bounds(&found)
}

/// A conversation with two of his messages, an edit of `path` and some answers.
fn edited(path: &str) -> Vec<String> {
    let call = serde_json::json!({"type":"assistant","timestamp":"2026-11-28T14:00:05.000Z","message":{"content":[
        {"type":"text","text":"Cambio el filtro."},
        {"type":"tool_use","id":"e1","name":"Edit","input":{"file_path":path}}]}});
    let answer = serde_json::json!({"type":"user","message":{"content":[
        {"type":"tool_result","tool_use_id":"e1","content":"updated"}]},
        "toolUseResult":{"filePath":path,"originalFile":"x","structuredPatch":[
            {"oldStart":3,"oldLines":2,"newStart":3,"newLines":3,
             "lines":[" keep","-let old = 1;","+let new = 2;","+let more = 3;"]}]}});
    let mut lines = vec![said("arreglá el filtro de la lista")];
    lines.push(call.to_string());
    lines.push(answer.to_string());
    lines.extend((0..6).map(|n| answered(&format!("respuesta {n}"))));
    lines.push(said("ahora corré los tests"));
    lines.push(answered("Listo."));
    lines
}

#[test]
fn the_list_and_the_box_share_one_centred_column_at_1280_and_1920() {
    let (app, _scratch) = chatting(&edited("src/a.rs"));
    for width in [1280.0, 1920.0] {
        let list = bounds_of(&app, width, super::chat::column_id("a")).expect("the column");
        let composer = bounds_of(&app, width, super::chat::composer_id("a")).expect("the box");
        assert!(list.width <= crate::chat::side::COLUMN + 0.5, "at {width}: {list:?}");
        assert!(
            (list.x - composer.x).abs() < 1.0,
            "one left edge at {width}: {list:?} {composer:?}"
        );
        assert!((list.width - composer.width).abs() < 1.0, "one width at {width}");
    }
    let wide = bounds_of(&app, 1920.0, super::chat::column_id("a")).unwrap();
    assert_eq!(wide.width, crate::chat::side::COLUMN, "768 px of text and two gutters");
}

#[test]
fn the_rails_show_at_1920_and_fold_at_1100_where_the_header_opens_a_panel() {
    let (mut app, _scratch) = chatting(&edited("src/a.rs"));
    {
        let mut ui = sized(&app, 1920.0, 1080.0);
        assert!(ui.find("Tus mensajes").is_ok(), "the outline on the left");
        assert!(ui.find("En esta conversación").is_ok(), "the conversation's things on the right");
        assert!(ui.find("ahora corré los tests").is_ok());
        assert!(ui.find("+2").is_ok() && ui.find("a.rs").is_ok(), "the changed file and counts");
    }
    let outline = bounds_of(&app, 1920.0, super::chat::outline_id("a")).unwrap();
    let rail = bounds_of(&app, 1920.0, super::chat::rail_id("a")).unwrap();
    let list = bounds_of(&app, 1920.0, super::chat::column_id("a")).unwrap();
    assert!(outline.x + outline.width <= list.x, "left of the column: {outline:?} {list:?}");
    assert!(rail.x >= list.x + list.width, "right of the column: {rail:?} {list:?}");
    assert_eq!(
        (outline.width, rail.width),
        (crate::chat::side::RAIL_MAX, crate::chat::side::RAIL_MAX)
    );
    assert!(sized(&app, 1280.0, 800.0).find("Tus mensajes").is_err(), "no rails at 1280");

    {
        let mut ui = sized(&app, 1100.0, 800.0);
        assert!(ui.find("Tus mensajes").is_err(), "no room at 1100");
        assert!(ui.find("En esta conversación").is_err());
    }
    super::ui_tests::menu_pick_at(
        &mut app,
        (1100.0, 800.0),
        "a",
        super::header_menu::Group::Chat { wide: false },
        "En esta conversación: archivos, tareas y enlaces",
    );
    let mut ui = sized(&app, 1100.0, 800.0);
    assert!(ui.find("En esta conversación").is_ok(), "opened as a panel");
}

#[test]
fn the_rails_hide_from_the_header_and_the_choice_is_a_chat_setting() {
    let (mut app, _scratch) = chatting(&edited("src/a.rs"));
    super::ui_tests::menu_pick_at(
        &mut app,
        (1920.0, 1080.0),
        "a",
        super::header_menu::Group::Chat { wide: true },
        "Ocultar los costados: tus mensajes y lo que cambió",
    );
    assert!(app.local.settings.chat.hide_rails, "kept with the chat settings");
    let mut ui = sized(&app, 1920.0, 1080.0);
    assert!(ui.find("Tus mensajes").is_err() && ui.find("En esta conversación").is_err());
}

#[test]
fn a_changed_file_in_the_rail_opens_in_the_code_view() {
    let folder = std::env::temp_dir().join(format!("hangar-next-chat-rail-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(folder.join("src").join("lib.rs"), "a\nb\nc\n").unwrap();
    let (mut app, _scratch) = chatting(&edited("src/lib.rs"));
    app.snapshot.sessions[0].folder = folder.clone();
    let messages: Vec<Message> = {
        let mut ui = sized(&app, 1920.0, 1080.0);
        ui.click("lib.rs").expect("the changed file in the rail");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    let at = app.ides.get("a").and_then(|ide| ide.editor()).map(|e| e.location());
    let at = at.expect("the code view has the file open");
    assert_eq!(at.path, folder.join("src").join("lib.rs"));
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn an_outline_entry_scrolls_to_its_turn() {
    let (app, _scratch) = chatting(&edited("src/a.rs"));
    let first = app.chats["a"].main.turns[0].id;
    let messages: Vec<Message> = {
        let outline = bounds_of(&app, 1920.0, super::chat::outline_id("a")).unwrap();
        let mut ui = sized(&app, 1920.0, 1080.0);
        // His message is in the list too; the outline's copy is the one left of the column.
        let entry = ui
            .find(move |candidate: iced_test::selector::Candidate<'_>| match candidate {
                iced_test::selector::Candidate::Text {
                    content: "arreglá el filtro de la lista",
                    visible_bounds,
                    ..
                } => visible_bounds.filter(|b| b.x < outline.x + outline.width),
                _ => None,
            })
            .expect("his first message in the outline");
        ui.point_at(entry.center());
        let _ = ui.simulate(simulator::click());
        ui.into_messages().collect()
    };
    let jumped = messages.iter().find_map(|m| match m {
        Message::Chat(ChatMsg::JumpTo(_, turn)) => Some(*turn),
        _ => None,
    });
    assert_eq!(jumped, Some(first), "{messages:?}");
}

/// Whether some text on screen starts with `prefix`.
fn shows_starting(app: &App, prefix: &'static str) -> bool {
    let mut ui = ui(app);
    ui.find(move |candidate: iced_test::selector::Candidate<'_>| match candidate {
        iced_test::selector::Candidate::Text { content, .. } if content.starts_with(prefix) => {
            Some(())
        }
        _ => None,
    })
    .is_ok()
}

/// The transcript written again with `lines`, as the follower's next poll hands it over.
pub(super) fn reread(app: &mut App, lines: &[String]) {
    let path = app.local.sessions["a"].transcript.clone().expect("a transcript");
    std::fs::write(&path, lines.join("\n") + "\n").expect("the transcript is written");
    let folder = path.parent().expect("in its folder").to_path_buf();
    let (_, update) = Follower::open(&path, &folder, 80, 400).expect("it opens");
    let watch = crate::chat::worker::Watch {
        session: "a".into(),
        source: crate::chat::worker::Source::Session {
            transcript: path,
            cwd: folder.clone(),
            claude: None,
            statusline: folder,
        },
    };
    let event = crate::chat::worker::Event::Update(std::sync::Arc::new(update));
    let _ = app.update(Message::Chat(ChatMsg::Event(watch, event)));
}

#[test]
fn a_sent_message_shows_at_once_as_enviando_until_the_transcript_has_it() {
    let (mut app, _scratch) = chatting(&[answered("hola")]);
    let chat = app.chats.get_mut("a").unwrap();
    let typed = iced::widget::text_editor::Edit::Paste(std::sync::Arc::new("corré clippy".into()));
    chat.draft.perform(iced::widget::text_editor::Action::Edit(typed));
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Enviar").expect("the send button");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    {
        let mut ui = ui(&app);
        assert!(ui.find("corré clippy").is_ok(), "his message is in the list at once");
        assert!(ui.find("enviando…").is_ok(), "marked as not taken yet");
    }
    reread(&mut app, &[answered("hola"), said("corré clippy")]);
    assert!(app.chats["a"].sending.is_empty(), "the transcript's turn replaces it");
    let mut ui = ui(&app);
    assert!(ui.find("enviando…").is_err());
}

fn bash_call(text: &str) -> String {
    serde_json::json!({"type":"assistant","timestamp":"2026-11-28T14:00:05.000Z","message":{"content":[
        {"type":"text","text":text},
        {"type":"tool_use","id":"t1","name":"Bash","input":{"command":"cargo test"}}]}})
    .to_string()
}

#[test]
fn the_work_of_a_turn_folds_into_one_row_with_its_time_and_the_answer_stays_under_it() {
    let worked = r#"{"type":"system","subtype":"turn_duration","durationMs":96000,"timestamp":"2026-11-28T14:01:36.000Z"}"#;
    let (mut app, _scratch) = chatting(&[
        said("corré los tests"),
        bash_call("Corro los tests."),
        answered("Pasaron todos."),
        worked.to_string(),
    ]);
    let (call, answer) = (app.chats["a"].main.turns[1].id, app.chats["a"].main.turns[2].id);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find(super::chat::said_id(answer)).is_ok(), "the answer shows");
        assert!(ui.find(super::chat::said_id(call)).is_err(), "the work is folded");
        assert!(ui.find("1 herramienta · Bash ×1").is_ok(), "the fold says what ran");
        ui.click("Trabajó 1m 36s").expect("the fold says how long, from Claude Code");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    let mut ui = ui(&app);
    assert!(ui.find(super::chat::said_id(call)).is_ok(), "open, the work shows");
    assert!(ui.find(crate::icons::Icon::ChevronDown.glyph()).is_ok(), "the open fold's chevron");
}

#[test]
fn a_running_turn_says_trabajando_and_without_a_count_the_clock_gives_its_time() {
    let (mut app, _scratch) = chatting(&[said("corré los tests"), bash_call("")]);
    app.snapshot.sessions[0].state = "working".into();
    assert!(shows_starting(&app, "Trabajando "), "running, the fold counts live");
    let (app, _scratch) =
        chatting(&[said("corré los tests"), bash_call("Corro."), answered("Listo.")]);
    let mut ui = ui(&app);
    assert!(ui.find("Trabajó 5s").is_ok(), "from his message at 14:00:00 to the answer at :05");
}

#[test]
fn his_message_is_a_bubble_on_the_right_and_no_turn_has_a_head_line() {
    let (app, _scratch) = chatting(&[said("hola"), answered("una respuesta larga del agente")]);
    let his = app.chats["a"].main.turns[0].id;
    let answer = app.chats["a"].main.turns[1].id;
    let bubble = bounds_of(&app, 1280.0, super::chat::said_id(his)).expect("his text");
    let reply = bounds_of(&app, 1280.0, super::chat::said_id(answer)).expect("the answer");
    let column = bounds_of(&app, 1280.0, super::chat::column_id("a")).expect("the column");
    assert!(bubble.x > column.x + column.width / 2.0, "right-aligned: {bubble:?} {column:?}");
    assert!(bubble.width < column.width * 0.8, "no wider than 80% of the column");
    assert!(reply.x < column.x + 40.0, "the answer starts at the left: {reply:?}");
    let mut ui = sized(&app, 1280.0, 800.0);
    assert!(ui.find("vos").is_err() && ui.find("el agente").is_err(), "no head lines");
}

#[test]
fn the_newest_answer_has_its_actions_and_another_shows_them_under_the_pointer() {
    let (mut app, _scratch) =
        chatting(&[said("pregunta"), answered("primera"), said("otra"), answered("segunda")]);
    let (first, last) = (app.chats["a"].main.turns[1].id, app.chats["a"].main.turns[3].id);
    let replied = |app: &App| -> Option<TurnId> {
        let mut ui = ui(app);
        ui.click("Responder").ok()?;
        ui.into_messages().find_map(|m| match m {
            Message::Chat(ChatMsg::Reply(_, turn)) => Some(turn),
            _ => None,
        })
    };
    assert_eq!(replied(&app), Some(last), "only the newest answer shows them unasked");
    assert!(ui(&app).find("Copiar").is_ok());
    let _ = app.update(Message::Chat(ChatMsg::Pointed("a".into(), first)));
    assert_eq!(replied(&app), Some(first), "the answer under the pointer shows them too");
    let _ = app.update(Message::Chat(ChatMsg::Reply("a".into(), last)));
    assert_eq!(app.chats["a"].draft.text().trim_end(), "> segunda", "quoted into the box");
}

#[test]
fn the_box_says_what_it_takes_like_t3_code() {
    // The simulator does not see a text editor's placeholder; the box takes this constant.
    assert_eq!(
        super::chat::PLACEHOLDER,
        "Escribí lo que quieras · / comandos",
        "only what the box does: there is no @ file picker"
    );
}

#[test]
fn the_pane_header_names_project_and_title_and_switches_chat_and_terminal() {
    let (mut app, _scratch) = chatting(&[answered("hola")]);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("hangar /").is_ok(), "the project before the title");
        ui.click("Terminal").expect("the switch's other side");
        ui.into_messages().collect()
    };
    // The strip's "Terminal" tab comes first and does the same.
    assert!(
        messages.iter().any(|m| matches!(
            m,
            Message::Run(crate::keymap::Action::ModeTerminal)
                | Message::Views(super::panes::Msg::Release(_, _, super::panes::View::Terminal))
        )),
        "{messages:?}"
    );
    run(&mut app, messages);
    assert!(!app.chat_on("a"), "the terminal is on screen");
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Chat").expect("and back");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(app.chat_on("a"));
}

#[test]
fn the_rail_names_the_branch_its_changes_against_origin_and_opens_vs_code() {
    let (mut app, _scratch) = chatting(&edited("src/a.rs"));
    let folder = app.snapshot.sessions[0].folder.clone();
    let branch =
        crate::context::Branch { base: "main".into(), ahead: 3, behind: 0, uncommitted: 2 };
    app.branches.insert(folder.clone(), (branch, hangar_core::ids::now_ms()));
    let messages: Vec<Message> = {
        let mut ui = sized(&app, 1920.0, 1080.0);
        let line = "Cambios vs origin: 3 adelante · 0 atrás de main · 2 archivos sin commit";
        assert!(ui.find(line).is_ok());
        ui.click("Abrir en VS Code").expect("the rail's button");
        ui.into_messages().collect()
    };
    let opened = messages.iter().find_map(|m| match m {
        Message::External(_, _, at) => Some(at.clone()),
        _ => None,
    });
    assert_eq!(opened, Some(folder), "the session's worktree");
}

#[test]
fn with_no_transcript_it_says_claude_code_starts_then_that_it_waits_in_the_terminal() {
    let (mut app, _) = two_tabs();
    app.chats.entry("a".into()).or_default().on = true;
    assert!(ui(&app).find("Iniciando Claude Code…").is_ok());
    let long_ago = hangar_core::ids::now_ms() - 11_000;
    app.chats["a"].starting_since.set(Some(long_ago));
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("Claude Code espera en la terminal").is_ok(), "after 10 s");
        ui.click("Ver la terminal").expect("a way to it");
        ui.into_messages().collect()
    };
    assert!(
        messages.iter().any(|m| matches!(m, Message::Run(crate::keymap::Action::ModeTerminal))),
        "{messages:?}"
    );
}

fn clicks(app: &App, label: &str) -> Vec<Message> {
    let mut ui = ui(app);
    ui.click(label).unwrap_or_else(|_| panic!("{label:?} shows"));
    ui.into_messages().collect()
}

#[test]
fn a_pr_link_in_an_answer_reads_as_its_repo_and_number_and_its_chip_opens_it() {
    let url = "https://github.com/acme/shop/pull/153";
    let (app, _scratch) = chatting(&[answered(&format!("listo el PR: {url}"))]);
    let view = &app.chats["a"].main.turns[0];
    let drawn = format!("{:?}", view.blocks);
    assert!(
        drawn.contains(">acme/shop#153</a>") && !drawn.contains(&format!(">{url}<")),
        "{drawn}"
    );
    let messages = clicks(&app, "PR acme/shop#153");
    assert!(messages.iter().any(|m| matches!(m, Message::OpenUrl(u) if u == url)), "{messages:?}");
}

#[test]
fn a_link_typed_in_the_box_shows_under_the_text_and_opens() {
    let (mut app, _scratch) = chatting(&[said("hola")]);
    app.chats.get_mut("a").expect("chat a").draft = iced::widget::text_editor::Content::with_text(
        "revisá https://linear.app/acme/issue/ENG-42/login y https://example.com/x",
    );
    let messages = clicks(&app, "ENG-42");
    assert!(messages.iter().any(|m| matches!(m, Message::OpenUrl(u) if u.contains("ENG-42"))));
    let messages = clicks(&app, "example.com");
    assert!(
        messages.iter().any(|m| matches!(m, Message::OpenUrl(u) if u == "https://example.com/x"))
    );
}

#[test]
fn a_document_attached_in_the_box_opens_from_its_chip() {
    let (mut app, scratch) = chatting(&[said("hola")]);
    let doc = scratch.0.join("plan.md");
    std::fs::write(&doc, "# plan").expect("the scratch document is written");
    app.chats.get_mut("a").expect("chat a").staged.push(doc.clone());
    let messages = clicks(&app, "plan.md");
    assert!(
        messages.iter().any(
            |m| matches!(m, Message::Chat(ChatMsg::OpenShared(id, p)) if id == "a" && *p == doc)
        ),
        "{messages:?}"
    );
}

#[test]
fn a_path_named_under_a_folder_of_the_message_asks_where_to_open_and_opens_there() {
    let scratch = Scratch::new();
    let skill = scratch.0.join("skills").join("registrar");
    std::fs::create_dir_all(skill.join("references")).expect("scratch folders");
    let ids = skill.join("references").join("ids.md");
    std::fs::write(&ids, "x").expect("scratch file");
    let answer =
        format!("Creé la skill en `{}/`. `references/ids.md` guarda los IDs.", skill.display());
    let (mut app, _chat_scratch) = chatting(&[said("hola"), answered(&answer)]);
    let link = format!("{}references/ids.md", hangar_chat::md::PATH_LINK);
    run(&mut app, vec![Message::Chat(ChatMsg::Link("a".into(), link))]);
    let Overlay::OpenWith(ask) = &app.overlay else { panic!("it asks where to open it") };
    assert_eq!(ask.path, ids);
    assert!(ui(&app).find("Orca").is_ok() && ui(&app).find("VS Code").is_ok());
    super::code::LAUNCHED.with(|l| l.borrow_mut().clear());
    run(&mut app, vec![Message::OpenWith(super::code::Opener::Orca)]);
    assert!(matches!(app.overlay, Overlay::None));
    let launched = super::code::LAUNCHED.with(|l| l.borrow().clone());
    assert_eq!(launched.len(), 1, "{launched:?}");
    assert_eq!(launched[0].0, "orca");
    assert!(launched[0].1.contains(&ids.display().to_string()));
    drop(scratch);
}

#[test]
fn a_path_that_is_nowhere_says_so_instead_of_asking_windows() {
    let (mut app, _scratch) = chatting(&[answered("mirá `references/nada.md`")]);
    let link = format!("{}references/nada.md", hangar_chat::md::PATH_LINK);
    run(&mut app, vec![Message::Chat(ChatMsg::Link("a".into(), link))]);
    assert!(matches!(app.overlay, Overlay::None), "nothing to choose for a missing file");
    assert!(app.notice.as_deref().is_some_and(|n| n.starts_with("No encontré references/nada.md")));
}

#[test]
fn a_shared_video_that_is_nowhere_says_so_instead_of_asking_windows() {
    let (mut app, scratch) = chatting(&[answered("el video es `demo-en-vivo.mp4`")]);
    let video = scratch.0.join("demo-en-vivo.mp4");
    super::terminal::OUTSIDE.with(|o| o.borrow_mut().clear());
    run(&mut app, vec![Message::Chat(ChatMsg::OpenShared("a".into(), video))]);
    assert!(app.notice.as_deref().is_some_and(|n| n.starts_with("No encontré demo-en-vivo.mp4")));
    assert!(super::terminal::OUTSIDE.with(|o| o.borrow().is_empty()), "nothing is started");
    assert!(crate::chat::media::open_with_system(&scratch.0.join("nada.mp4")).is_err());
}

#[test]
fn a_claude_session_opens_as_its_conversation_unless_he_left_it_in_the_terminal() {
    let (mut app, _) = two_tabs();
    app.config = Some(plain_config());
    app.local.sessions.entry("a".into()).or_default().claude_session = Some("c0ffee".into());
    super::ui_tests::shown(&mut app, "a");
    app.restored.clear();
    let _ = app.restore_mode("a");
    assert!(app.chat_on("a"), "a Claude Code session opens as its conversation");
    assert!(!app.chat_on("b"), "a session with no Claude Code stays a terminal");
    let _ = app.toggle_chat();
    assert!(!app.chat_on("a"));
    app.restored.clear();
    let _ = app.restore_mode("a");
    assert!(!app.chat_on("a"), "the terminal he chose is kept");
    let _ = app.toggle_chat();
    app.chats.get_mut("a").expect("chat a").on = false;
    app.restored.clear();
    let _ = app.restore_mode("a");
    assert!(app.chat_on("a"), "back in the conversation, it opens there again");
    let mut config = plain_config();
    config.chat.terminal_first = true;
    app.config = Some(config);
    app.chats.get_mut("a").expect("chat a").on = false;
    app.restored.clear();
    let _ = app.restore_mode("a");
    assert!(!app.chat_on("a"), "\"terminal_first\" keeps the terminal first");
}

fn plain_config() -> hangar_core::config::Config {
    serde_json::from_str(r#"{"repos":[],"workspaces_dir":"/w","command":"claude"}"#)
        .expect("a minimal config reads")
}

/// The visible bounds of the first text `content` on screen.
fn text_bounds(
    ui: &mut simulator::Simulator<'_, Message>,
    content: &'static str,
) -> Option<iced::Rectangle> {
    ui.find(move |c: iced_test::selector::Candidate<'_>| match c {
        iced_test::selector::Candidate::Text { content: t, visible_bounds: Some(b), .. }
            if t == content =>
        {
            Some(b)
        }
        _ => None,
    })
    .ok()
}

#[test]
fn a_conversation_has_two_rows_above_its_first_message() {
    let (app, _scratch) = chatting(&[said("hola"), answered("listo")]);
    let mut ui = ui(&app);
    let list = ui.find(super::chat::column_id("a")).expect("the reading column is drawn");
    let list = iced_test::selector::Bounded::visible_bounds(&list).expect("on screen");
    eprintln!("the messages start {:.0} px below the window's top edge", list.y);
    assert!(list.y <= 72.0, "two rows at most above the messages, {:.0} px", list.y);
    // The search box shares the row of the tabs.
    let strip = ui
        .find(iced::widget::Id::from("tab-strip-a".to_string()))
        .expect("the pane has its tabs")
        .bounds();
    let tab = ui
        .find(move |c: iced_test::selector::Candidate<'_>| match c {
            iced_test::selector::Candidate::Text { content, visible_bounds: Some(b), .. }
                if content == "tarea a" && strip.contains(b.center()) =>
            {
                Some(b)
            }
            _ => None,
        })
        .expect("the session's tab");
    let search = text_bounds(&mut ui, "Ctrl+K").expect("the search box");
    assert!((tab.center_y() - search.center_y()).abs() < 4.0, "{tab:?} against {search:?}");
    // The model, the context and the conversation's buttons share the session's header.
    let header = ui
        .find(iced::widget::Id::from("pane-header-a".to_string()))
        .expect("the pane has its header")
        .bounds();
    use crate::icons::Icon;
    let in_header =
        |ui: &mut iced_test::Simulator<'_, Message>, glyph: Icon| {
            ui.find(move |c: iced_test::selector::Candidate<'_>| match c {
                iced_test::selector::Candidate::Text {
                    content, visible_bounds: Some(b), ..
                } if content == glyph.glyph() && header.contains(b.center()) => Some(b),
                _ => None,
            })
            .is_ok()
        };
    assert!(in_header(&mut ui, Icon::Message), "the conversation's menu is in the header");
    // Ctrl+F searches and End goes to the end, so neither has a button.
    for glyph in [Icon::Search, Icon::ArrowUp, Icon::Image] {
        assert!(!in_header(&mut ui, glyph), "{glyph:?} waits in a menu or has a key");
    }
    // Lucide's arrow-down-to-line, the old "Ir al final" button, is not drawn anywhere.
    assert!(ui.find("\u{e455}").is_err());
    // The title is said once, in its tab.
    let in_header = ui.find(move |c: iced_test::selector::Candidate<'_>| match c {
        iced_test::selector::Candidate::Text { content, visible_bounds: Some(b), .. }
            if content == "tarea a" && header.contains(b.center()) =>
        {
            Some(b)
        }
        _ => None,
    });
    assert!(in_header.is_err(), "the header does not repeat the tab's title");
}

#[test]
fn the_rails_links_say_a_pull_requests_state_under_its_name() {
    let (mut app, _scratch) = chatting(&edited("src/a.rs"));
    let pr = "https://github.com/o/r/pull/7";
    app.local.sessions.entry("a".into()).or_default().links = vec![pr.into()];
    let info = hangar_proto::LinkInfo {
        url: pr.into(),
        title: Some("Fix the monitor".into()),
        state: Some("merged".into()),
        source: "gh".into(),
        ..hangar_proto::LinkInfo::default()
    };
    app.details.insert(
        "a".into(),
        hangar_proto::SessionDetail {
            session: "a".into(),
            links: vec![info],
            ..Default::default()
        },
    );
    app.reorder(true);
    let mut ui = sized(&app, 1920.0, 1080.0);
    assert!(ui.find("#7 · Fix the monitor").is_ok(), "the PR by its title");
    assert!(ui.find("integrado · o/r").is_ok(), "its state under its name");
}

/// Session `a` as a conversation whose terminal asked for bracketed paste, as Claude Code does.
pub(super) fn chatting_bracketed() -> (App, std::sync::Arc<super::ui_tests::Fake>, Scratch) {
    let (mut app, fake) = two_tabs();
    let scratch = Scratch::new();
    let path = scratch.0.join("s.jsonl");
    std::fs::write(&path, answered("una respuesta") + "\n").unwrap();
    let (_, update) = Follower::open(&path, &scratch.0, 80, 400).unwrap();
    app.local.sessions.entry("a".into()).or_default().transcript = Some(path);
    let chat = app.chats.entry("a".into()).or_insert_with(ChatSession::default);
    chat.on = true;
    chat.main.apply(update);
    super::ui_tests::shown(&mut app, "a");
    app.attached["a"].screen.feed(b"\x1b[?2004h");
    prompt_box(&app, "❯ ");
    (app, fake, scratch)
}

#[test]
fn a_message_with_line_breaks_goes_as_one_bracketed_paste_then_enter() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    let typed = iced::widget::text_editor::Edit::Paste(std::sync::Arc::new("uno\ndos".into()));
    let chat = app.chats.get_mut("a").unwrap();
    chat.draft.perform(iced::widget::text_editor::Action::Edit(typed));
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Enviar").expect("the send button");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(
        fake.said().iter().any(|s| s == "input a \u{1b}[200~uno\ndos\u{1b}[201~"),
        "Claude Code is told where the message ends: {:?}",
        fake.said()
    );
}

/// Claude Code's prompt as the rows of `inside` between its two rules, at the bottom.
pub(super) fn prompt_box(app: &App, inside: &str) {
    let rule = "─".repeat(40);
    let screen = format!("⏺ listo\r\n{rule}\r\n{inside}\r\n{rule}\r\n  ? for shortcuts");
    app.attached["a"].screen.feed(screen.as_bytes());
}

/// Claude Code took every message sent so far, so the next one is typed at once.
pub(super) fn all_went(app: &mut App) {
    for sent in &mut app.chats.get_mut("a").expect("chatting").sending {
        sent.phase = super::chat::Phase::Sent;
    }
}

pub(super) const SAID: &str = "podrias porfavor rapidamente subir a webapp un cambio";

pub(super) fn typed(said: &str) -> crate::chat::prompt::Typed {
    crate::chat::prompt::Typed::new(said, vec![], vec![])
}

pub(super) fn enters(fake: &super::ui_tests::Fake) -> usize {
    fake.said().iter().filter(|s| *s == "input a \r").count()
}

#[test]
fn enter_is_pressed_again_while_the_box_holds_a_short_message_typed_inline() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    prompt_box(&app, &format!("❯ {SAID}"));
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), typed(SAID), 0)));
    assert_eq!(enters(&fake), 1, "Enter again: {:?}", fake.said());
}

#[test]
fn enter_keeps_being_pressed_for_as_long_as_a_stop_hook_may_run() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    prompt_box(&app, &format!("❯ {SAID}"));
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), typed(SAID), 3)));
    assert_eq!(enters(&fake), 1, "still pressed after 15 seconds: {:?}", fake.said());
    let waits = (0..super::chat::ENTER_RETRIES).map(super::chat::enter_wait);
    let total: std::time::Duration = waits.clone().sum();
    assert!(total >= std::time::Duration::from_secs(75), "covers a one-minute hook: {total:?}");
    assert!(waits.max().unwrap() <= std::time::Duration::from_secs(8), "an Enter soon after it");
}

#[test]
fn a_message_already_submitted_gets_no_more_enter() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    prompt_box(&app, "❯ ");
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), typed(SAID), 0)));
    assert_eq!(enters(&fake), 0, "a sent message is left alone: {:?}", fake.said());
}

#[test]
fn enter_waits_until_the_box_shows_the_message() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    prompt_box(&app, "❯ podrias porfavor");
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), typed(SAID), 0)));
    assert_eq!(enters(&fake), 0, "not all of it is in the box yet");
    prompt_box(&app, &format!("❯ {SAID}"));
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), typed(SAID), 100)));
    assert_eq!(enters(&fake), 1, "Enter once it is: {:?}", fake.said());
}

#[test]
fn a_message_the_box_keeps_after_every_enter_says_it_was_not_sent() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    let chat = app.chats.get_mut("a").unwrap();
    chat.draft = iced::widget::text_editor::Content::with_text(SAID);
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    assert!(ui(&app).find("enviando…").is_ok(), "shown at once");
    out_of_retries(&mut app);
    prompt_box(&app, &format!("❯ {SAID}"));
    let last = super::chat::ENTER_RETRIES;
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), sent(&app, 0), last)));
    assert_eq!(enters(&fake), 0, "no more Enter after the last retry: {:?}", fake.said());
    assert_unsent_note(&app);
}

/// Spends every retry the chat makes on its own, so the next failure asks him at once.
pub(super) fn out_of_retries(app: &mut App) {
    for sent in &mut app.chats.get_mut("a").expect("chatting").sending {
        sent.auto_retries = super::chat::AUTO_RETRIES;
        sent.retry_ms = None;
    }
}

pub(super) const UNSENT: &str =
    "No se pudo enviar: el mensaje quedó escrito en la terminal. Presiona Enter ahí o reintenta.";

/// The wait after which a message the prompt never showed is given up on, in milliseconds.
pub(super) fn echo_wait_max() -> u64 {
    super::chat::ECHO_WAIT_MAX.as_millis() as u64
}

/// What the chat typed for the `at`th bubble waiting as "enviando…".
pub(super) fn sent(app: &App, at: usize) -> crate::chat::prompt::Typed {
    let bubble = &app.chats["a"].sending[at];
    let mut typed = typed(&bubble.said);
    typed.sent_at = bubble.at_ms;
    typed
}

fn assert_unsent_note(app: &App) {
    let mut ui = ui(app);
    assert!(ui.find("enviando…").is_err(), "it no longer says it is on its way");
    assert!(ui.find(UNSENT).is_ok(), "the note says where the message is");
}

#[test]
fn a_message_the_box_never_shows_gets_the_note_and_no_blind_enter() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    let chat = app.chats.get_mut("a").unwrap();
    chat.draft = iced::widget::text_editor::Content::with_text(SAID);
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    out_of_retries(&mut app);
    let rule = "─".repeat(40);
    let dialog = format!("{rule}\r\n Bash command\r\n   rm -rf build\r\n ❯ 1. Yes\r\n   2. No\r\n");
    app.attached["a"].screen.feed(dialog.as_bytes());
    let typed = sent(&app, 0);
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), typed.clone(), 5_000)));
    assert!(ui(&app).find("enviando…").is_ok(), "five seconds are not the end of the wait");
    let waited = echo_wait_max();
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), typed, waited)));
    assert_eq!(enters(&fake), 0, "Enter would answer the dialog: {:?}", fake.said());
    assert_unsent_note(&app);
}

#[test]
fn the_note_goes_under_this_send_only() {
    let (mut app, _fake, _scratch) = chatting_bracketed();
    for at_ms in [1, 2] {
        let at_ms = hangar_core::ids::now_ms() + at_ms;
        let phase = super::chat::Phase::Typed;
        let bubble = super::chat::Sending { phase, ..super::chat::Sending::new(SAID, None, at_ms) };
        app.chats.get_mut("a").unwrap().sending.push(bubble);
    }
    prompt_box(&app, "❯ ");
    let waited = echo_wait_max();
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), sent(&app, 1), waited)));
    let failed: Vec<bool> = app.chats["a"].sending.iter().map(|s| s.failed()).collect();
    assert_eq!(failed, [false, true], "the earlier message with the same words keeps waiting");
}

pub(super) const CLIP: &str = r"C:\Users\K B\Hangar\state\clips\1796250335744.png";

#[test]
fn a_picture_goes_into_the_same_prompt_and_enter_waits_for_its_image_mark() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    let chat = app.chats.get_mut("a").unwrap();
    chat.staged.push(PathBuf::from(CLIP));
    chat.draft = iced::widget::text_editor::Content::with_text("mira esto");
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    let path = format!("input a \u{1b}[200~\"{CLIP}\"\u{1b}[201~");
    assert_eq!(fake.said(), ["input a mira esto ".to_string(), path], "words, then the picture");
    let typed = super::chat::typed_for("mira esto", &[PathBuf::from(CLIP)], 0);
    prompt_box(&app, "❯ mira esto");
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), typed.clone(), 0)));
    assert_eq!(enters(&fake), 0, "Claude Code still reads the picture's file");
    prompt_box(&app, "❯ mira esto [Image #1]");
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), typed, 100)));
    assert_eq!(enters(&fake), 1, "one Enter for words and picture: {:?}", fake.said());
}

#[test]
fn a_picture_alone_is_pasted_then_entered_once_the_box_shows_it() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    app.chats.get_mut("a").unwrap().staged.push(PathBuf::from(CLIP));
    let _ = app.update(Message::Chat(ChatMsg::Send("a".into())));
    assert_eq!(fake.said(), [format!("input a \u{1b}[200~\"{CLIP}\"\u{1b}[201~")]);
    let typed = super::chat::typed_for("", &[PathBuf::from(CLIP)], 0);
    prompt_box(&app, "❯ ");
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), typed.clone(), 0)));
    assert_eq!(enters(&fake), 0, "nothing in the box yet");
    prompt_box(&app, "❯ [Image #1]");
    let _ = app.update(Message::Chat(ChatMsg::EnterWhenShown("a".into(), typed, 100)));
    assert_eq!(enters(&fake), 1);
}

#[test]
fn a_box_left_holding_only_the_pictures_path_gets_enter_again() {
    let (mut app, fake, _scratch) = chatting_bracketed();
    prompt_box(&app, &format!("❯ \"{CLIP}\""));
    let typed = super::chat::typed_for("mira esto", &[PathBuf::from(CLIP)], 0);
    let _ = app.update(Message::Chat(ChatMsg::EnterCheck("a".into(), typed, 0)));
    assert_eq!(enters(&fake), 1, "the path is part of the message: {:?}", fake.said());
}
