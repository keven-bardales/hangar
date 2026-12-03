//! The strip of background tasks above the chat box: one thin row whatever runs, its details
//! over the list rather than pushing it up.

use super::chat::ChatMsg;
use super::ui_tests::run;
use super::ui_tests_chat::{answered, chat_space_at, chatting, said, sized};
use super::*;
use crate::chat::worker::Command;
use hangar_chat::{TaskNote, TaskStatus};

/// The row the strip may take, at most.
const ROW: f32 = 28.0;

fn running(n: usize) -> Command {
    Command {
        id: format!("b{n}"),
        output: PathBuf::from(format!("C:/t/b{n}.output")),
        summary: format!("Bash(cargo test --package una-caja-con-nombre-largo-{n} -- --nocapture)"),
        running: true,
        started: String::new(),
        ended: None,
    }
}

fn ended(n: usize, status: TaskStatus) -> Command {
    let note = TaskNote {
        task_id: format!("b{n}"),
        tool_use_id: format!("toolu_{n}"),
        output_file: format!("C:/t/b{n}.output"),
        status,
        summary: "Background command completed".into(),
        result: String::new(),
    };
    Command { running: false, ended: Some(note), ..running(n) }
}

/// A conversation long enough to fill the list, ending in the footer's two lines.
fn conversation(footer: bool) -> Vec<String> {
    let mut lines: Vec<String> = (0..30).map(|n| answered(&format!("respuesta {n}"))).collect();
    lines.push(said("corré todo"));
    let reply = "Listo.\n\n📍 Estado: corriendo los tests de todo el workspace en segundo plano\n⏭️ Te necesito para: nada, sigo solo";
    lines.push(answered(if footer { reply } else { "Listo." }));
    lines
}

/// The list's viewport height in a window of `width` by 800.
fn viewport(app: &App, width: f32) -> f32 {
    chat_space_at(app, width, 800.0).1
}

#[test]
fn any_number_of_tasks_takes_one_thin_row_and_their_list_opens_over_the_messages() {
    for footer in [false, true] {
        for width in [1000.0, 1280.0] {
            let (mut app, _scratch) = chatting(&conversation(footer));
            app.local.settings.chat.hide_rails = true;
            let without = viewport(&app, width);
            for count in [1, 3, 12] {
                let mut commands: Vec<Command> = (1..=count).map(running).collect();
                commands.push(ended(90, TaskStatus::Completed));
                commands.push(ended(91, TaskStatus::Failed));
                app.chats.get_mut("a").expect("chatting").commands = commands;
                let with = viewport(&app, width);
                let at = format!("{count} running, footer {footer}, {width} px wide");
                assert!(without - with <= ROW, "{at}: {without} then {with}");
                if count < 2 {
                    continue;
                }
                // Their list opens over the messages, which keep their room.
                let id = "a".to_string();
                run(&mut app, vec![Message::Chat(ChatMsg::ToggleFinished(id.clone()))]);
                let mut ui = sized(&app, width, 800.0);
                assert!(ui.find("Abrir la salida").is_ok(), "{at}: the list is open");
                drop(ui);
                let open = viewport(&app, width);
                assert!((open - with).abs() < 1.0, "{at}: open, the list keeps {with} ({open})");
                run(&mut app, vec![Message::Chat(ChatMsg::ToggleFinished(id))]);
            }
        }
    }
}
