//! "Navegador" through the simulator: the header button opens the session's browser in its
//! pane, the worker's tabs and pictures show there, and closing it ends the worker.

use super::browser_view::{Msg, SETTING, SETTING_TIP, TURN_ON, explain};
use super::ui_tests::{run, two_tabs, ui};
use super::*;
use crate::browser::{Event as Seen, Request, Requests, Status, cdp};

fn page(id: &str, title: &str, url: &str) -> cdp::Page {
    cdp::Page {
        id: id.into(),
        title: title.into(),
        url: url.into(),
        ws_url: format!("ws://127.0.0.1:9/devtools/page/{id}"),
    }
}

fn click_id(app: &mut App, id: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.click(iced::widget::Id::from(id.to_string())).expect("the button is on screen");
        ui.into_messages().collect()
    };
    run(app, messages);
}

fn seen(app: &mut App, event: Seen) {
    let _ = app.update(Message::Browser(Msg::Event("a".into(), event)));
}

#[test]
fn the_header_button_shows_the_sessions_browser_live_and_closing_it_stops_watching() {
    let (mut app, _) = two_tabs();
    assert!(app.browser_watches().is_empty(), "no worker while nobody looks");
    click_id(&mut app, "browser-toggle-a");
    assert!(app.browser_on("a"));
    let watches = app.browser_watches();
    assert_eq!(watches.iter().map(|w| w.session.as_str()).collect::<Vec<_>>(), ["a"]);
    {
        let mut ui = ui(&app);
        assert!(ui.find(explain(None, false).as_str()).is_ok(), "it says it is looking");
    }

    let (requests, asked) = Requests::detached();
    seen(&mut app, Seen::Ready(requests));
    let pages = vec![
        page("T1", "Pedidos · AVE", "http://localhost:4201/pedidos"),
        page("T2", "Rutas", "http://localhost:4201/rutas"),
    ];
    seen(&mut app, Seen::Pages { pages, showing: Some("T1".into()) });
    seen(&mut app, Seen::Status(Status::Watching));
    let picture = iced::widget::image::Handle::from_rgba(2, 1, vec![255; 8]);
    seen(&mut app, Seen::Frame { page: "T1".into(), image: picture });
    {
        let mut ui = ui(&app);
        assert!(ui.find("http://localhost:4201/pedidos").is_ok(), "the address of the shown tab");
        assert!(ui.find("Rutas").is_ok(), "every tab in the row");
        assert!(
            ui.find(explain(Some(&Status::Watching), false).as_str()).is_err(),
            "the picture shows"
        );
    }

    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Rutas").expect("the second tab");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(asked.try_recv(), Ok(Request::Show("T2".into())));

    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Ver la ventana").expect("the button that brings the real window");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(asked.try_recv(), Ok(Request::Front));

    click_id(&mut app, "browser-toggle-a");
    assert!(!app.browser_on("a"));
    assert!(app.browser_watches().is_empty(), "the worker goes with the view");
}

#[test]
fn the_empty_view_says_why_the_browser_cannot_be_seen() {
    let (mut app, _) = two_tabs();
    let _ = app.update(Message::Run(Action::BrowserView));
    assert!(app.browser_on("a"), "Ctrl+. v opens it for the session on screen");
    seen(&mut app, Seen::Status(Status::NoPort { program: "chrome".into() }));
    let no_port = Status::NoPort { program: "chrome".into() };
    let says = explain(Some(&no_port), false);
    assert!(says.contains("chrome") && says.contains(TURN_ON), "off: it says how to turn it on");
    {
        let mut ui = ui(&app);
        assert!(ui.find(says.as_str()).is_ok());
    }
    app.config = Some(config());
    let _ = app.update(Message::Browser(Msg::Setting(true)));
    let on = explain(Some(&no_port), true);
    assert!(!on.contains(TURN_ON) && on.contains("reiniciá"), "on: restart this session");
    {
        let mut ui = ui(&app);
        assert!(ui.find(on.as_str()).is_ok());
    }
    app.minimized = true;
    assert!(app.browser_watches().is_empty(), "a minimized window streams nothing");
}

fn config() -> hangar_core::config::Config {
    let base = serde_json::json!({"repos": [], "workspaces_dir": "/w", "command": "claude"});
    serde_json::from_value(base).unwrap()
}

#[test]
fn opciones_turns_the_agents_browser_on_and_off_and_saves_it() {
    use super::browser_view::Msg;
    let (mut app, _) = two_tabs();
    app.config = Some(config());
    assert!(!app.browser_setting(), "off unless chosen");
    app.options = true;
    // Opciones scrolls inside a short window, so the toggle is found, not clicked.
    assert!(ui(&app).find(SETTING).is_ok(), "the toggle is in Opciones");
    let _ = app.update(Message::Browser(Msg::Setting(true)));
    assert!(app.config.as_ref().is_some_and(|c| c.browser_view), "saved into the config");
    assert!(ui(&app).find(SETTING).is_ok(), "still there");
    let _ = app.update(Message::Browser(Msg::Setting(false)));
    assert!(!app.browser_setting(), "and off again");
    assert!(SETTING_TIP.contains("cualquier programa"), "the tooltip names the trade-off");
}

#[test]
fn back_or_a_mode_key_leaves_the_browser_for_the_mode_under_it() {
    let (mut app, _) = two_tabs();
    let _ = app.update(Message::Run(Action::BrowserView));
    let _ = app.update(Message::Run(Action::ModeBack));
    assert!(!app.browser_on("a"), "back closes the view");
    assert_eq!(app.mode_of("a"), modes::Mode::Terminal, "and stays on the terminal");
    let _ = app.update(Message::Run(Action::BrowserView));
    let _ = app.update(Message::Run(Action::ModeTerminal));
    assert!(!app.browser_on("a"), "Ctrl+1 shows the terminal again");
}

#[test]
fn a_late_event_of_a_closed_view_changes_nothing() {
    let (mut app, _) = two_tabs();
    seen(&mut app, Seen::Status(Status::Watching));
    assert!(!app.browser_on("a"));
    assert!(app.browser_watches().is_empty());
}
