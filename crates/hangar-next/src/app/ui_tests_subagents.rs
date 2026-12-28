//! The "Subagentes" sidebar driven through iced's headless simulator: the header button, one
//! card per subagent with its name, type, state and newest action, opening a subagent's
//! conversation from its card, the empty state, and what it leaves as it was.

use super::chat::{ChatMsg, Open};
use super::ui_tests::run;
use super::ui_tests_chat::{chatting, said, sized};
use super::*;
use crate::chat::worker::{Agent, Command};
use hangar_chat::{Activity, Subagent, TaskNote, TaskStatus};

fn agent(id: &str, name: Option<&str>, running: bool, doing: &str) -> Agent {
    Agent {
        info: Subagent {
            agent_id: id.into(),
            transcript: PathBuf::from(format!("C:/t/agent-{id}.jsonl")),
            tool_use_id: Some(format!("toolu_{id}")),
            agent_type: Some("Explore".into()),
            description: Some(format!("Map the {id} code")),
            finished: !running,
            background: false,
        },
        running,
        ended: (!running).then(|| TaskNote {
            task_id: id.into(),
            tool_use_id: format!("toolu_{id}"),
            output_file: String::new(),
            status: TaskStatus::Completed,
            summary: "Agent completed".into(),
            result: String::new(),
        }),
        name: name.map(String::from),
        activity: Activity {
            tools: 4,
            doing: Some(doing.into()),
            report: (!running).then(|| "Found the chat code in app/chat.rs".to_string()),
            started: Some("2026-12-02T14:00:00.000Z".into()),
            last: Some("2026-12-02T14:12:00.000Z".into()),
        },
    }
}

/// Session `a` chatting with two subagents: `mapper` still running, `b2` finished.
fn with_agents() -> (App, super::ui_tests_chat::Scratch) {
    let (mut app, scratch) = chatting(&[said("mapeá el chat")]);
    let chat = app.chats.get_mut("a").expect("chatting");
    chat.agents = vec![
        agent("b2", None, false, "Read · app/chat.rs"),
        agent("a1", Some("mapper"), true, "Bash · cargo test -p hangar-next"),
    ];
    (app, scratch)
}

fn click(app: &mut App, what: &str) {
    let messages: Vec<Message> = {
        let mut ui = sized(app, 1440.0, 900.0);
        ui.click(what).unwrap_or_else(|_| panic!("{what:?} is on screen"));
        ui.into_messages().collect()
    };
    run(app, messages);
}

/// The "Subagentes" row of the header's "Conversación" menu.
fn toggle_from_menu(app: &mut App) {
    let group = super::header_menu::Group::Chat { wide: true };
    super::ui_tests::menu_pick(app, "a", group, "Subagentes: qué hace cada uno ahora");
}

#[test]
fn the_header_button_opens_one_card_per_subagent_with_its_name_type_and_action() {
    let (mut app, _scratch) = with_agents();
    assert!(sized(&app, 1440.0, 900.0).find("Subagentes").is_err(), "closed at first");
    toggle_from_menu(&mut app);
    let mut ui = sized(&app, 1440.0, 900.0);
    assert!(ui.find("Subagentes").is_ok());
    assert!(ui.find("mapper").is_ok(), "the name its call gave it");
    assert!(ui.find("Map the a1 code").is_ok(), "its description under the name");
    assert!(ui.find("Map the b2 code").is_ok(), "no name: the description is the title");
    assert!(ui.find("Explore").is_ok(), "its type as a chip");
    assert!(ui.find("Bash · cargo test -p hangar-next").is_ok(), "what it does now");
    assert!(ui.find("Found the chat code in app/chat.rs").is_ok(), "a finished one's report");
    assert!(ui.find("terminó en 12 min").is_ok(), "how long the finished one took");
    assert!(ui.find("4 herramientas").is_ok());
}

#[test]
fn a_running_subagent_says_it_is_working() {
    let (mut app, _scratch) = with_agents();
    app.chats.get_mut("a").expect("chatting").subagents_open = true;
    let mut ui = sized(&app, 1440.0, 900.0);
    let working = ui.find(|c: iced_test::selector::Candidate<'_>| match c {
        iced_test::selector::Candidate::Text { content, .. }
            if content.starts_with("trabajando ") =>
        {
            Some(())
        }
        _ => None,
    });
    assert!(working.is_ok(), "the running card counts its time");
    assert!(ui.find("1 · 1 trabajando").is_err() && ui.find("2 · 1 trabajando").is_ok());
}

#[test]
fn a_card_opens_its_subagents_conversation_named_as_the_card_names_it() {
    let (mut app, _scratch) = with_agents();
    app.chats.get_mut("a").expect("chatting").subagents_open = true;
    click(&mut app, "mapper");
    assert_eq!(app.chats["a"].open, Open::Agent("a1".into()));
    let mut ui = sized(&app, 1440.0, 900.0);
    assert!(ui.find("Explore · mapper").is_ok(), "the open view says its type and name");
    assert!(ui.find("Conversación de la sesión").is_ok(), "with the way back");
}

#[test]
fn a_session_without_subagents_says_so() {
    let (mut app, _scratch) = chatting(&[said("hola")]);
    app.chats.get_mut("a").expect("chatting").subagents_open = true;
    let mut ui = sized(&app, 1440.0, 900.0);
    assert!(ui.find("Esta sesión no lanzó subagentes.").is_ok());
}

#[test]
fn the_button_and_the_shortcut_close_it_again() {
    let (mut app, _scratch) = with_agents();
    toggle_from_menu(&mut app);
    assert!(app.chats["a"].subagents_open);
    toggle_from_menu(&mut app);
    assert!(!app.chats["a"].subagents_open, "the header button closes it");
    assert!(sized(&app, 1440.0, 900.0).find("Subagentes").is_err());
    let _ = app.update(Message::Run(crate::keymap::Action::Subagents));
    assert!(app.chats["a"].subagents_open, "Ctrl+. j opens it");
    let _ = app.update(Message::Run(crate::keymap::Action::Subagents));
    assert!(!app.chats["a"].subagents_open, "and closes it");
}

#[test]
fn background_commands_are_listed_under_the_subagents_and_open_their_output() {
    let (mut app, _scratch) = with_agents();
    let chat = app.chats.get_mut("a").expect("chatting");
    chat.subagents_open = true;
    chat.commands = vec![Command {
        id: "b1".into(),
        output: PathBuf::from("C:/t/b1.output"),
        summary: "Bash(cargo build)".into(),
        running: true,
        started: String::new(),
        ended: None,
    }];
    assert!(sized(&app, 1440.0, 900.0).find("Comandos en segundo plano").is_ok());
    click(&mut app, "Bash(cargo build)");
    assert_eq!(app.chats["a"].open, Open::Output("b1".into()));
}

#[test]
fn en_esta_conversacion_still_lists_the_subagents_beside_the_sidebar() {
    let (mut app, _scratch) = with_agents();
    let _ = app.update(Message::Chat(ChatMsg::ToggleSubagents("a".into())));
    super::ui_tests::menu_pick_at(
        &mut app,
        (1100.0, 800.0),
        "a",
        super::header_menu::Group::Chat { wide: false },
        "En esta conversación: archivos, tareas y enlaces",
    );
    let mut ui = sized(&app, 1100.0, 800.0);
    assert!(ui.find("En esta conversación").is_ok(), "the panel opens as before");
    assert!(ui.find("Subagentes").is_ok(), "next to the sidebar");
}

#[test]
fn the_tool_row_still_opens_a_subagent_by_its_name() {
    let call = serde_json::json!({"type":"assistant","timestamp":"2026-12-02T14:00:05.000Z",
        "message":{"content":[{"type":"tool_use","id":"toolu_a1","name":"Agent",
        "input":{"description":"Map the a1 code","name":"mapper","subagent_type":"Explore"}}]}});
    let (mut app, _scratch) = chatting(&[said("mapeá el chat"), call.to_string()]);
    app.chats.get_mut("a").expect("chatting").agents =
        vec![agent("a1", Some("mapper"), true, "Read · app/chat.rs")];
    // The turn's work is folded into "Trabajó …": open it, its group of calls and the call's row.
    let turn = app.chats["a"].main.turns[1].id;
    let _ = app.update(Message::Chat(ChatMsg::ToggleTools("a".into(), turn)));
    click(&mut app, "1 herramienta");
    click(&mut app, "Agent(Map the a1 code)");
    click(&mut app, "Abrir su conversación · Explore · mapper");
    assert_eq!(app.chats["a"].open, Open::Agent("a1".into()));
}
