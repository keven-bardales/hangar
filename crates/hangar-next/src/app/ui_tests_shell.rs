//! The window's shell through the simulator and its pure parts: popovers inside the window,
//! tooltips that wait, the session list, the hover card, Ctrl+K, dialogs and notifications.

use super::ui_tests::{app, session, ui};
use super::*;
use std::sync::Arc;

/// What a window would answer `hangar <action>` with, as hangard hands it over.
fn ui_request(id: &str, action: UiAction) -> Event {
    Event::Ui(Request { id: id.into(), caller: None, deadline_ms: u64::MAX, account: None, action })
}

fn listed(sessions: Vec<SessionInfo>) -> Event {
    Event::Sessions {
        id: None,
        snapshot: Snapshot { sessions, ..Default::default() },
        records: Vec::new(),
        details: Vec::new(),
        quiet: None,
    }
}

#[test]
fn hangar_new_without_background_shows_the_session_the_daemon_listed_first() {
    let (mut app, _) = app();
    // hangard publishes the list before it asks the window to show the new session.
    let _ = app.apply(listed(vec![session("n", "/w/hangar/n")]));
    assert_eq!(app.focused(), None, "listed, but nobody asked for it yet");
    let show = UiAction::Show { session: "n".into() };
    let _ = app.apply(ui_request("show-n", show));
    assert_eq!(app.focused(), Some("n"), "on screen once the daemon asks");
}

#[test]
fn a_config_another_client_saved_shows_its_views_at_once() {
    let (mut app, _) = app();
    let required = serde_json::json!({ "repos": [], "workspaces_dir": "/w", "command": "claude" });
    let mut config: hangar_core::config::Config = serde_json::from_value(required).unwrap();
    let view = hangar_core::config::ViewRecord { name: "mía".into(), ..Default::default() };
    config.views.push(view);
    let _ = app.apply(Event::ConfigChanged(serde_json::to_value(&config).unwrap()));
    let names: Vec<_> = app.local.settings.views.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["mía"]);
    assert!(app.config.as_ref().is_some_and(|c| c.views.len() == 1), "saves start from it");
}

#[test]
fn the_terminal_font_family_is_read_from_the_config() {
    assert_eq!(font_family("Fira Code 12").as_deref(), Some("Fira Code"));
    assert_eq!(font_family("Cascadia Mono Bold 11px").as_deref(), Some("Cascadia Mono"));
    assert_eq!(font_family("Consolas").as_deref(), Some("Consolas"));
    assert_eq!(font_family("JetBrains Mono 11"), None, "the bundled one");
    assert_eq!(font_family("monospace 10"), None);
    assert_eq!(font_family("13"), None, "only a size");
    assert_eq!(font_family(""), None);
    // The bundled font measures as the grid expects it to.
    let advance = measure_advance(crate::terminal_view::MONO);
    assert!((advance - 0.6).abs() < 0.02, "JetBrains Mono advances {advance}");
}

#[test]
fn f11_switches_between_full_screen_and_a_window_from_the_current_mode() {
    use iced::window::Mode;
    assert_eq!(super::dialogs::flipped(Mode::Windowed), Mode::Fullscreen);
    assert_eq!(super::dialogs::flipped(Mode::Fullscreen), Mode::Windowed);
    assert_eq!(super::dialogs::flipped(Mode::Hidden), Mode::Fullscreen);
    let (mut app, fake) = super::ui_tests::two_tabs();
    super::ui_tests::shown(&mut app, "a");
    let none = keyboard::Modifiers::empty();
    super::ui_tests::press(&mut app, keyboard::Key::Named(Named::F11), None, none);
    assert!(app.full_screen, "F11 reaches the window, not the terminal");
    assert!(fake.said().iter().all(|s| !s.starts_with("input")), "{:?}", fake.said());
}

#[test]
fn terminal_output_reuses_the_list_built_for_the_last_frame() {
    let (mut app, _) = super::ui_tests::two_tabs();
    let _ = ui(&app);
    let built = app.models.built.get();
    let _ = app.update(Message::Daemon(vec![Event::Redraw { session: "a".into() }]));
    let _ = ui(&app);
    assert_eq!(app.models.built.get(), built, "nothing is built again for terminal output");
    // Ctrl+K builds its results once per frame, not once per reader.
    app.overlay = Overlay::Palette { needle: "tarea".into(), at: 0, actions: None };
    let _ = app.update(Message::Tick);
    let _ = ui(&app);
    let after_tick = app.models.built.get();
    let _ = app.update(Message::Daemon(vec![Event::Redraw { session: "a".into() }]));
    let _ = ui(&app);
    assert_eq!(app.models.built.get(), after_tick, "the results were kept: {after_tick}");
    // A new snapshot is read again.
    let _ = app.update(Message::Daemon(vec![listed(vec![session("c", "/w/hangar/c")])]));
    assert_eq!(app.card("c").map(|c| c.id), Some("c".into()));
}

use super::modes::Mode;

/// The session `a` on screen in its terminal.
fn on_screen() -> (App, Arc<super::ui_tests::Fake>) {
    let (mut app, fake) = super::ui_tests::two_tabs();
    super::ui_tests::shown(&mut app, "a");
    (app, fake)
}

#[test]
fn leaving_the_code_view_goes_back_to_the_conversation_it_came_from() {
    let (mut app, _) = on_screen();
    let _ = app.update(Message::Run(Action::ModeChat));
    assert_eq!(app.mode_of("a"), Mode::Chat);
    let _ = app.update(Message::Run(Action::ModeCode));
    assert_eq!(app.mode_of("a"), Mode::Code);
    assert_eq!(app.back_target(), Mode::Chat, "\"Volver\" names the conversation");
    // The code view's own "Volver" (Ctrl+`) lands in the conversation, not the terminal.
    let volver = crate::ide::Msg::Run(crate::ide::Cmd::Terminal);
    let _ = app.update(Message::Ide("a".into(), volver));
    assert_eq!(app.mode_of("a"), Mode::Chat);
    // Forward again with Alt+Right; in the code view Alt+Left is the editor's, so the
    // mouse's back button leaves it.
    let alt = keyboard::Modifiers::ALT;
    super::ui_tests::press(&mut app, keyboard::Key::Named(Named::ArrowRight), None, alt);
    assert_eq!(app.mode_of("a"), Mode::Code);
    super::ui_tests::press(&mut app, keyboard::Key::Named(Named::ArrowLeft), None, alt);
    assert_eq!(app.mode_of("a"), Mode::Code, "Alt+Left walks the editor's jumps there");
    let back = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Back));
    let message = window_event(back, iced::event::Status::Ignored, iced::window::Id::unique());
    let _ = app.update(message.expect("X1 is the window's"));
    assert_eq!(app.mode_of("a"), Mode::Chat);
    let _ = app.update(Message::Run(Action::ModeBack));
    assert_eq!(app.mode_of("a"), Mode::Terminal, "and back once more to where it started");
}

#[test]
fn the_activity_bar_switches_between_terminal_and_conversation() {
    let (mut app, _) = on_screen();
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(crate::icons::Icon::Message.glyph()).expect("the conversation icon is there");
        ui.into_messages().collect()
    };
    super::ui_tests::run(&mut app, messages);
    assert_eq!(app.mode_of("a"), Mode::Chat);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(crate::icons::Icon::Terminal.glyph()).expect("the terminal icon is there");
        ui.into_messages().collect()
    };
    super::ui_tests::run(&mut app, messages);
    assert_eq!(app.mode_of("a"), Mode::Terminal);
}

/// The session header's height on screen, if it is drawn.
fn header_height(app: &App) -> Option<f32> {
    let mut ui = ui(app);
    let header = ui.find(iced::widget::Id::from("pane-header-a".to_string())).ok()?;
    iced_test::selector::Bounded::visible_bounds(&header).map(|b| b.height)
}

#[test]
fn the_conversation_gets_a_shorter_header_and_focus_mode_hides_the_rest() {
    let (mut app, _) = on_screen();
    let full = header_height(&app).expect("the header is drawn");
    let _ = app.update(Message::Run(Action::ModeChat));
    let compact = header_height(&app).expect("still drawn");
    assert!(compact < full && compact <= 32.0, "{compact} px against {full} px");
    assert!(ui(&app).find("Sesiones").is_ok(), "the list is there");
    let commits = crate::icons::Icon::History.glyph();
    assert!(ui(&app).find(commits).is_ok(), "the activity bar is there");
    let ctrl_shift = keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT;
    let z = keyboard::Key::Character("Z".into());
    super::ui_tests::press(&mut app, z.clone(), None, ctrl_shift);
    assert!(app.focus_mode);
    assert!(header_height(&app).is_none(), "no session header");
    assert!(ui(&app).find("Sesiones").is_err(), "no session list");
    // The strip's view tabs share the terminal and conversation icons with the activity bar;
    // the commits icon is only its own, the hidden header's and a commits tab's.
    assert!(ui(&app).find(commits).is_err(), "no activity bar");
    super::writes_done();
    let kept = crate::local::WindowRecord::read(&window_file(app.profile.as_deref()));
    assert!(kept.focus_mode, "kept for the next start");
    super::ui_tests::press(&mut app, z, None, ctrl_shift);
    assert!(!app.focus_mode && ui(&app).find("Sesiones").is_ok(), "and back");
}

#[test]
fn focus_mode_keeps_a_button_that_leaves_it() {
    let (mut app, _) = on_screen();
    let _ = app.update(Message::Run(Action::FocusMode));
    assert!(app.focus_mode);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        let _ = ui.click("Salir del enfoque");
        ui.into_messages().collect()
    };
    assert!(
        messages.iter().any(|m| matches!(m, Message::Run(Action::FocusMode))),
        "the button is drawn and leaves focus mode"
    );
    for m in messages {
        let _ = app.update(m);
    }
    assert!(!app.focus_mode && ui(&app).find("Sesiones").is_ok());
}

#[test]
fn a_step_longer_than_a_frame_is_logged_with_the_message_it_handled() {
    let took = Duration::from_millis(40);
    assert_eq!(
        slow_frame("update", "Daemon", took).as_deref(),
        Some("hangar-next: slow update: 40 ms for Daemon")
    );
    assert_eq!(slow_frame("view", "the window", Duration::from_millis(9)), None);
    let events = vec![Event::Redraw { session: "a".repeat(10_000) }];
    assert_eq!(message_kind(&Message::Daemon(events)), "Daemon");
    assert_eq!(message_kind(&Message::Tick), "Tick");
}

#[test]
fn the_session_list_and_a_cards_menu_work_from_the_keyboard() {
    let (mut app, _) = on_screen();
    let none = keyboard::Modifiers::empty();
    let named = |n: Named| keyboard::Key::Named(n);
    super::ui_tests::press(&mut app, named(Named::F6), None, none);
    assert_eq!(app.list.as_ref().map(|l| l.at), Some(0), "F6 puts the keyboard on the list");
    super::ui_tests::press(&mut app, named(Named::Tab), None, none);
    assert_eq!(app.list.as_ref().map(|l| l.at), Some(1), "Tab goes to the next card");
    super::ui_tests::press(&mut app, named(Named::Tab), None, keyboard::Modifiers::SHIFT);
    assert_eq!(app.list.as_ref().map(|l| l.at), Some(0), "Shift+Tab back");
    let m = keyboard::Key::Character("m".into());
    super::ui_tests::press(&mut app, m, Some("m"), none);
    let first = cards::ids(&app.sidebar_model()).first().cloned();
    assert_eq!(app.menu.as_ref().map(|(id, _)| id.clone()), first, "m opens the card's menu");
    assert_eq!(app.menu_at, Some(0));
    // The first entries open the folder outside; Down three times lands on "Ruta del worktree".
    let outside = hangar_core::platform::outside_programs(hangar_core::platform::Os::CURRENT);
    for _ in 0..outside.len() {
        super::ui_tests::press(&mut app, named(Named::ArrowDown), None, none);
    }
    assert_eq!(app.menu_at, Some(outside.len()));
    assert!(ui(&app).find("Ruta del worktree").is_ok());
    super::ui_tests::press(&mut app, named(Named::Enter), None, none);
    assert!(app.menu.is_none(), "Enter ran the entry, which closes the menu");
}

#[test]
fn an_asking_dot_pulses_a_working_one_breathes_and_the_rest_sit_still() {
    use super::sidebar::dot_alpha;
    assert!(dot_alpha(State::NeedsYou, true) < dot_alpha(State::Working, true));
    assert!(dot_alpha(State::Working, true) < 1.0);
    for state in [State::NeedsYou, State::Working, State::Done, State::Paused] {
        assert_eq!(dot_alpha(state, false), 1.0);
    }
    assert_eq!(dot_alpha(State::Done, true), 1.0);
    assert_eq!(dot_alpha(State::Paused, true), 1.0);
}

#[test]
fn a_popover_opened_near_an_edge_is_pushed_inside_the_window() {
    let window = iced::Size::new(1000.0, 600.0);
    let menu = iced::Size::new(240.0, 300.0);
    assert_eq!(fit_popover(Point::new(100.0, 50.0), menu, window), Point::new(100.0, 50.0));
    // Opened at the bottom right: moved left and up by what would fall off, plus a margin.
    assert_eq!(fit_popover(Point::new(990.0, 590.0), menu, window), Point::new(752.0, 292.0));
    // Larger than the window: pinned to the top left, never off screen.
    let tall = iced::Size::new(1200.0, 900.0);
    assert_eq!(fit_popover(Point::new(500.0, 500.0), tall, window), Point::ORIGIN);
    assert_eq!(menu_height(3), 112.0);
}

/// Every source file of the crate, for checks over the whole client.
fn sources() -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let mut todo = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                todo.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                out.push((path, text));
            }
        }
    }
    out
}

#[test]
fn every_tooltip_waits_half_a_second() {
    let mut instant = Vec::new();
    for (path, text) in sources() {
        if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("ui_tests")) {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            let built = line.contains(" tooltip(") || line.contains("(tooltip(");
            let statement = lines[n..lines.len().min(n + 3)].concat();
            // The chat's hover popover shows only once its own delay marked it ready.
            let own_delay = statement.contains(".delay(") || statement.contains(".gap(4.0)");
            if built && !own_delay && !line.trim_start().starts_with("//") {
                instant.push(format!("{}:{}", path.display(), n + 1));
            }
        }
    }
    assert!(instant.is_empty(), "tooltips without the 500 ms delay: {instant:?}");
}
