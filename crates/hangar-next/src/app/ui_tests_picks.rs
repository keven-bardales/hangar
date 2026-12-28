//! Choosing with the system's own dialogs (a project logo, a repository folder), F1 and
//! Ctrl+Shift+O for the file picker, the status bar's counts as filters, pinned sessions, the
//! pull request filter and reordering saved views.

use super::ui_tests::{app, press, run, session, shown, two_tabs, ui};
use super::*;
use crate::chat::attach::Dialog;

fn config(app: &mut App) {
    let required = serde_json::json!({
        "repos": ["/w/hangar"], "workspaces_dir": "/w", "command": "claude"
    });
    app.config = serde_json::from_value(required).ok();
    app.local.settings.repos = vec![PathBuf::from("/w/hangar")];
}

fn dialogs() -> Vec<Dialog> {
    super::dialogs::DIALOGS.with(|d| std::mem::take(&mut *d.borrow_mut()))
}

fn click(app: &mut App, label: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.click(label).unwrap_or_else(|_| panic!("{label:?} is on screen"));
        ui.into_messages().collect()
    };
    run(app, messages);
}

fn on_screen(app: &App, label: &str) -> bool {
    ui(app).find(label).is_ok()
}

#[test]
fn a_project_logo_is_chosen_with_the_system_dialog_and_can_be_taken_off() {
    let (mut app, _) = app();
    config(&mut app);
    dialogs();
    let repo = PathBuf::from("/w/hangar");
    let _ = app.update(Message::Ask(Ask::Icon(repo.clone(), "hangar".into())));
    assert!(!on_screen(&app, "Quitar el logo"), "no logo chosen yet");
    click(&mut app, "Elegir imagen…");
    assert_eq!(dialogs(), [Dialog::Image]);
    assert!(on_screen(&app, "Esperando lo que elijas en la ventana del sistema…"));
    // A refused picture says why and keeps the box.
    let refused = hangar_core::logo::REFUSED.to_string();
    let _ = app.update(Message::LogoSaved(repo.clone(), Err(refused.clone())));
    assert!(matches!(app.overlay, Overlay::Prompt { .. }));
    assert!(on_screen(&app, &refused));
    // A cancelled dialog leaves the box as it was.
    let _ = app.update(Message::LogoPicked(repo.clone(), Ok(None)));
    assert!(app.prompt_note.is_none());
    let logo = PathBuf::from("/c/logos/hangar-1.png");
    let _ = app.update(Message::LogoSaved(repo.clone(), Ok(logo.clone())));
    assert!(matches!(app.overlay, Overlay::None), "the box closes");
    assert_eq!(app.config.as_ref().and_then(|c| c.logos.get(&repo)), Some(&logo));
    let _ = app.update(Message::Ask(Ask::Icon(repo.clone(), "hangar".into())));
    click(&mut app, "Quitar el logo");
    assert!(app.config.as_ref().is_some_and(|c| c.logos.is_empty()), "the logo is gone");
    // An emoji typed later wins over a chosen logo, as in the GTK window.
    let _ = app.update(Message::LogoSaved(repo.clone(), Ok(logo)));
    let _ = app.update(Message::Ask(Ask::Icon(repo.clone(), "hangar".into())));
    let _ = app.update(Message::PromptInput("🛩".into()));
    let _ = app.update(Message::PromptSubmit);
    let c = app.config.as_ref().unwrap();
    assert!(c.logos.is_empty() && c.icons.get(&repo).map(String::as_str) == Some("🛩"));
}

#[test]
fn plus_repo_opens_the_folder_dialog_where_the_repos_live_and_keeps_the_box() {
    let (mut app, _) = app();
    config(&mut app);
    dialogs();
    let _ = app.update(Message::Ask(Ask::AddRepo(false)));
    assert_eq!(dialogs(), [Dialog::Folder(Some(PathBuf::from("/w")))]);
    assert!(matches!(app.overlay, Overlay::Prompt { ask: Ask::AddRepo(false), .. }));
    // Cancelled: the box stays to type a path, and its button opens the dialog again.
    let _ = app.update(Message::RepoPicked(false, Ok(None)));
    assert!(matches!(app.overlay, Overlay::Prompt { .. }));
    click(&mut app, "Elegir carpeta…");
    assert_eq!(dialogs().len(), 1);
    let missing = std::env::temp_dir().join("hangar-next-no-such-repo");
    let _ = app.update(Message::RepoPicked(false, Ok(Some(missing))));
    assert!(
        matches!(&app.overlay, Overlay::Warn(why) if why.contains("no es un repositorio git")),
        "a folder with no .git warns as a typed one does"
    );
    let _ = app.update(Message::RepoPicked(false, Err("sin zenity".into())));
}

#[test]
fn f1_and_ctrl_shift_o_open_the_file_picker_at_a_terminal() {
    let none = keyboard::Modifiers::empty();
    let ctrl_shift = keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT;
    for (key, mods) in [
        (keyboard::Key::Named(Named::F1), none),
        (keyboard::Key::Character("O".into()), ctrl_shift),
    ] {
        let (mut app, fake) = two_tabs();
        shown(&mut app, "a");
        press(&mut app, key.clone(), None, mods);
        assert!(app.ides.on("a"), "{key:?} opens the code view's file picker");
        assert!(fake.said().iter().all(|s| !s.starts_with("input")), "{:?}", fake.said());
    }
    let hint = quick::ACTIONS.iter().find(|a| a.0 == "Abrir un archivo").map(|a| a.1);
    assert_eq!(hint, Some("F1 o Ctrl+Shift+O; en el código, Ctrl+P"));
    let f1 = keymap::Stroke { ctrl: false, alt: false, shift: false, key: keymap::KeyName::F(1) };
    assert!(keymap::code_view_keeps(f1), "inside the code view F1 stays its palette");
}

#[test]
fn a_status_bar_count_turns_its_state_filter_on_and_off() {
    let (mut app, _) = app();
    let mut needs = session("n", "/w/hangar/n");
    needs.state = "needs-you".into();
    app.snapshot.sessions = vec![session("a", "/w/hangar/a"), needs];
    app.reorder(true);
    click(&mut app, "1 te necesita");
    assert_eq!(app.filters.states, [State::NeedsYou]);
    assert_eq!(cards::ids(&app.sidebar_model()), ["n"]);
    click(&mut app, "1 te necesita");
    assert!(app.filters.states.is_empty(), "a second click turns it off");
    assert_eq!(cards::ids(&app.sidebar_model()).len(), 2);
}

#[test]
fn a_pinned_session_goes_to_the_top_and_stays_after_a_save() {
    let (mut app, _) = app();
    config(&mut app);
    app.snapshot.sessions =
        vec![session("a", "/w/hangar/a"), session("b", "/w/hangar/b"), session("c", "/w/c")];
    app.reorder(true);
    let first = cards::ids(&app.sidebar_model());
    let last = first.last().cloned().unwrap();
    app.menu = Some(CardMenu::on_card(last.clone(), Point::ORIGIN));
    click(&mut app, "Fijar arriba");
    assert_eq!(cards::ids(&app.sidebar_model())[0], last);
    assert!(app.config.as_ref().is_some_and(|c| c.pinned.contains(&last)), "saved");
    assert!(on_screen(&app, &format!("tarea {last}")));
    assert!(on_screen(&app, crate::icons::Icon::Pin.glyph()), "the pinned card wears a pin");
    app.menu = Some(CardMenu::on_card(last.clone(), Point::ORIGIN));
    click(&mut app, "Desfijar");
    assert_eq!(cards::ids(&app.sidebar_model()), first);
}

#[test]
fn pinned_sessions_lead_the_list_or_get_their_own_group() {
    let groups = |titles: [Option<&str>; 2]| {
        vec![
            view::Group { title: titles[0].map(String::from), ids: vec!["a".into(), "b".into()] },
            view::Group { title: titles[1].map(String::from), ids: vec!["c".into()] },
        ]
    };
    let pinned: std::collections::BTreeSet<String> = ["c".to_string()].into();
    let flat = cards::narrow(groups([None, None]), |_| true, &pinned, true);
    assert_eq!(flat[0].ids, ["c", "a", "b"]);
    let grouped = cards::narrow(groups([Some("x"), Some("y")]), |_| true, &pinned, true);
    assert_eq!(grouped[0].title.as_deref(), Some("Fijadas"));
    assert_eq!(grouped.len(), 2, "the emptied group goes");
    let waiting = cards::narrow(groups([None, None]), |_| true, &pinned, false);
    assert_eq!(waiting[0].ids, ["a", "b"], "attention mode keeps its order");
    let kept = cards::narrow(groups([None, None]), |id| id != "b", &pinned, false);
    assert_eq!(kept.iter().flat_map(|g| g.ids.clone()).collect::<Vec<_>>(), ["a", "c"]);
}

#[test]
fn the_pr_filter_keeps_the_sessions_in_that_state_and_saves_with_the_view() {
    assert!(cards::pr_passes("", None) && cards::pr_passes("", Some("open")));
    assert!(cards::pr_passes("none", None) && !cards::pr_passes("none", Some("open")));
    assert!(cards::pr_passes("merged", Some("merged")) && !cards::pr_passes("merged", None));
    let (mut app, _) = app();
    config(&mut app);
    app.snapshot.sessions = vec![session("a", "/w/hangar/a"), session("b", "/w/hangar/b")];
    let pr = hangar_proto::PrStatus { state: "merged".into(), ..Default::default() };
    let detail = hangar_proto::SessionDetail { pr: Some(pr), ..Default::default() };
    app.details.insert("b".into(), detail);
    app.reorder(true);
    app.options = true;
    click(&mut app, "integrado");
    assert_eq!(cards::ids(&app.sidebar_model()), ["b"]);
    click(&mut app, "sin PR");
    assert_eq!(cards::ids(&app.sidebar_model()), ["a"]);
    assert_eq!(app.config.as_ref().map(|c| c.filters.pr.as_str()), Some("none"), "persists");
    click(&mut app, "sin PR");
    assert!(app.pr_filter.is_empty(), "again turns it off");
    let _ = app.update(Message::Filter(FilterChange::Pr("open".into())));
    let _ = app.update(Message::Ask(Ask::SaveView));
    let _ = app.update(Message::PromptInput("abiertos".into()));
    let _ = app.update(Message::PromptSubmit);
    let _ = app.update(Message::Filter(FilterChange::Clear));
    assert!(app.pr_filter.is_empty());
    let _ = app.update(Message::Filter(FilterChange::View("abiertos".into())));
    assert_eq!(app.pr_filter, "open", "the saved view brings its PR filter back");
}

#[test]
fn saved_views_move_up_and_down_in_the_options() {
    let (mut app, _) = app();
    config(&mut app);
    for name in ["uno", "dos", "tres"] {
        let _ = app.update(Message::Ask(Ask::SaveView));
        let _ = app.update(Message::PromptInput(name.into()));
        let _ = app.update(Message::PromptSubmit);
    }
    let names = |app: &App| -> Vec<String> {
        app.local.settings.views.iter().map(|v| v.name.clone()).collect()
    };
    assert_eq!(names(&app), ["uno", "dos", "tres"]);
    let _ = app.update(Message::MoveView("tres".into(), true));
    assert_eq!(names(&app), ["uno", "tres", "dos"]);
    let _ = app.update(Message::MoveView("uno".into(), true));
    let _ = app.update(Message::MoveView("dos".into(), false));
    assert_eq!(names(&app), ["uno", "tres", "dos"], "the ends stay put");
    app.options = true;
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(crate::icons::Icon::ArrowDown.glyph()).expect("a view has its down arrow");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(names(&app), ["tres", "uno", "dos"], "the first view's ↓ moves it down");
}

#[test]
fn the_project_logo_sits_in_the_cards_project_chip_and_a_click_changes_it() {
    let (mut app, _) = super::ui_tests::two_tabs();
    config(&mut app);
    app.reorder(true);
    let (logo, title) = {
        let mut ui = ui(&app);
        let bounds = |ui: &mut iced_test::Simulator<'_, Message>, label: &str| {
            let found = ui.find(label).unwrap_or_else(|_| panic!("{label:?} is on screen"));
            iced_test::selector::Bounded::visible_bounds(&found).expect("it is visible")
        };
        (bounds(&mut ui, "HA"), bounds(&mut ui, "tarea a"))
    };
    // No column of its own left of the card: the logo starts inside the card, on its first row.
    assert!(logo.x >= title.x - 1.0, "logo at x {} left of the title at x {}", logo.x, title.x);
    assert!(logo.y < title.y, "logo on the row above the title");
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("HA").expect("the logo is clickable");
        ui.into_messages().collect()
    };
    assert!(
        messages.iter().any(|m| matches!(m, Message::Ask(Ask::Icon(..)))),
        "a click on the logo still changes it: {messages:?}"
    );
}

#[test]
fn an_extra_window_keeps_its_filter_to_itself() {
    let (mut app, _) = app();
    config(&mut app);
    app.main_window = false;
    let before = app.config.as_ref().map(|c| c.filters.clone());
    let _ = app.update(Message::Filter(FilterChange::Pr("merged".into())));
    assert_eq!(app.pr_filter, "merged");
    assert_eq!(app.config.as_ref().map(|c| c.filters.clone()), before, "config.json untouched");
    let kept = app.kept.filters.as_ref().expect("the window keeps it in window.json");
    assert_eq!(kept.pr, "merged");
    // The first window keeps saving it in config.json.
    app.main_window = true;
    let _ = app.update(Message::Filter(FilterChange::Pr("open".into())));
    assert_eq!(app.config.as_ref().map(|c| c.filters.pr.as_str()), Some("open"));
}

#[test]
fn a_window_letter_goes_on_its_title_and_only_one_letter_or_digit_is_taken() {
    let (mut app, _) = app();
    let _ = app.update(Message::Run(crate::keymap::Action::WindowLetter));
    let _ = app.update(Message::PromptInput("p".into()));
    let _ = app.update(Message::PromptSubmit);
    assert_eq!(app.kept.badge, Some('P'));
    assert!(app.title().starts_with("Hangar P"), "{}", app.title());
    let _ = app.update(Message::Run(crate::keymap::Action::WindowLetter));
    let _ = app.update(Message::PromptInput("PO".into()));
    let _ = app.update(Message::PromptSubmit);
    assert_eq!(app.kept.badge, Some('P'), "two letters are refused");
    let _ = app.update(Message::Run(crate::keymap::Action::WindowLetter));
    let _ = app.update(Message::PromptInput(String::new()));
    let _ = app.update(Message::PromptSubmit);
    assert_eq!(app.kept.badge, None, "empty takes it away");
    assert!(app.title().starts_with("Hangar"));
}
