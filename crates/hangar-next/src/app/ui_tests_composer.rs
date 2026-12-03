//! The rows under a conversation while he reads: the composer and the agent's last
//! "Estado" and "Te necesito para", measured in a 1440x1000 window, and every control of the
//! box still reachable from them.

use super::chat::ChatMsg;
use super::ui_tests::run;
use super::ui_tests_chat::{answered, chatting, said, sized};
use super::*;
use crate::chat::worker::Command;
use crate::icons::Icon;
use hangar_chat::{TaskNote, TaskStatus};

const WIDTH: f32 = 1440.0;
const HEIGHT: f32 = 1000.0;

/// What the rows between the last message and the window's status bar took before they were
/// trimmed, measured by [`below_the_messages`] on [`the_users_screen`].
const BEFORE: f32 = 149.0;

/// A finished background task, as the strip counts it.
fn finished(n: usize) -> Command {
    let note = TaskNote {
        task_id: format!("b{n}"),
        tool_use_id: format!("toolu_{n}"),
        output_file: format!("C:/t/b{n}.output"),
        status: TaskStatus::Completed,
        summary: "Background command completed".into(),
        result: String::new(),
    };
    Command {
        id: format!("b{n}"),
        output: PathBuf::from(format!("C:/t/b{n}.output")),
        summary: format!("Bash(cargo test {n})"),
        running: false,
        started: String::new(),
        ended: Some(note),
    }
}

/// His screen when he said it felt cramped: a long conversation whose last answer ends in
/// "Estado" and a "Te necesito para" that waits on him, and 13 finished background tasks.
fn the_users_screen() -> (App, super::ui_tests_chat::Scratch) {
    let mut lines: Vec<String> = (0..30).map(|n| answered(&format!("respuesta {n}"))).collect();
    lines.push(said("revisá el PR"));
    let reply =
        "Revisé el PR.\n\n📍 Estado: el PR pasa el CI\n⏭️ Te necesito para: aprobar el merge";
    lines.push(answered(reply));
    let (mut app, scratch) = chatting(&lines);
    app.chats.get_mut("a").expect("chatting").commands = (1..=13).map(finished).collect();
    (app, scratch)
}

/// The height from where the messages end to the top of the window's status bar.
fn below_the_messages(app: &App) -> f32 {
    let mut ui = sized(app, WIDTH, HEIGHT);
    let column = ui.find(super::chat::column_id("a")).expect("the reading column is drawn");
    let column = column.visible_bounds().expect("on screen");
    let bar = ui.find("No molestar").expect("the status bar is drawn");
    let bar = bar.visible_bounds().expect("on screen");
    // The status bar is 24 px tall and centres its words.
    let bar_top = bar.y + bar.height / 2.0 - 12.0;
    bar_top - (column.y + column.height)
}

#[test]
fn idle_the_rows_under_the_messages_take_at_least_40_percent_less_height() {
    let (app, _scratch) = the_users_screen();
    let now = below_the_messages(&app);
    eprintln!("below the messages: before {BEFORE:.0} px, now {now:.0} px");
    assert!(now <= BEFORE * 0.6, "{now:.0} px under the messages, at most {:.0}", BEFORE * 0.6);
}

#[test]
fn a_long_draft_grows_the_box_line_by_line_and_keeps_its_buttons() {
    let (mut app, _scratch) = the_users_screen();
    let idle = below_the_messages(&app);
    let three = "primera línea\nsegunda línea\ntercera línea".to_string();
    let chat = app.chats.get_mut("a").expect("chatting");
    chat.draft = iced::widget::text_editor::Content::with_text(&three);
    let typed = below_the_messages(&app);
    assert!(typed > idle + 20.0, "three lines grow the box: {idle:.0} then {typed:.0}");
    let mut ui = sized(&app, WIDTH, HEIGHT);
    assert!(ui.find(iced::widget::Id::new("chat-send")).is_ok(), "send stays");
    assert!(ui.find(Icon::Paperclip.glyph()).is_ok(), "attach stays");
}

/// Clicks `target` in the idle window and returns what it sent.
fn click_id(app: &App, id: iced::widget::Id) -> Vec<Message> {
    let mut ui = sized(app, WIDTH, HEIGHT);
    ui.click(id).expect("the button can be clicked");
    ui.into_messages().collect()
}

fn click(app: &App, target: &str) -> Vec<Message> {
    let mut ui = sized(app, WIDTH, HEIGHT);
    ui.click(target).unwrap_or_else(|_| panic!("{target} can be clicked"));
    ui.into_messages().collect()
}

#[test]
fn every_control_of_the_box_is_reachable_while_idle() {
    let (app, _scratch) = the_users_screen();
    let sent = click(&app, "/");
    assert!(sent.iter().any(|m| matches!(m, Message::Chat(ChatMsg::SlashOpen(_)))), "slash");
    let sent = click(&app, Icon::Paperclip.glyph());
    assert!(sent.iter().any(|m| matches!(m, Message::Chat(ChatMsg::Attach(_)))), "attach");
    let sent = click_id(&app, super::chat::model_button_id("a"));
    assert!(sent.iter().any(|m| matches!(m, Message::Chat(ChatMsg::TogglePickers(_)))), "model");
    let sent = click(&app, "Enviar");
    assert!(sent.iter().any(|m| matches!(m, Message::Chat(ChatMsg::Send(_)))), "send");
    let sent = click(&app, Icon::Keyboard.glyph());
    assert!(sent.iter().any(|m| matches!(m, Message::Chat(ChatMsg::ToggleKeys(_)))), "keys");
    // Without a voice set up the microphone is drawn, disabled, with a tip saying why.
    let mut ui = sized(&app, WIDTH, HEIGHT);
    assert!(ui.find(Icon::Mic.glyph()).is_ok(), "the microphone");
}

#[test]
fn the_model_picker_still_opens_from_the_box() {
    let (mut app, _scratch) = the_users_screen();
    let sent = click_id(&app, super::chat::model_button_id("a"));
    run(&mut app, sent);
    let mut ui = sized(&app, WIDTH, HEIGHT);
    assert!(ui.find("Opus").is_ok() && ui.find("Alto").is_ok(), "both rows of choices");
}

#[test]
fn te_necesito_para_shows_once_at_the_end_and_under_the_messages_when_scrolled_up() {
    let (mut app, _scratch) = the_users_screen();
    let ask = "Te necesito para: aprobar el merge";
    {
        // At the end the answer's own last lines say it, so the row is not repeated.
        let mut ui = sized(&app, WIDTH, HEIGHT);
        assert!(ui.find(ask).is_err(), "not repeated under the answer that says it");
        assert!(ui.find("13 terminadas").is_ok(), "the finished tasks keep their chip");
    }
    // Scrolled up, the answer is out of view, so the row under the messages says it.
    let away = super::chat::Scroll { offset: 900.0, viewport: 700.0, content: 4000.0 };
    run(&mut app, vec![Message::Chat(ChatMsg::Scrolled("a".into(), away))]);
    {
        let mut ui = sized(&app, WIDTH, HEIGHT);
        assert!(ui.find(ask).is_ok(), "the row under the messages asks for him");
        assert!(ui.find("13 terminadas").is_ok(), "on the same row as the chip");
    }
    // Back at the end it goes again.
    let end = super::chat::Scroll { offset: 0.0, viewport: 700.0, content: 4000.0 };
    run(&mut app, vec![Message::Chat(ChatMsg::Scrolled("a".into(), end))]);
    let mut ui = sized(&app, WIDTH, HEIGHT);
    assert!(ui.find(ask).is_err(), "gone back at the end");
}
