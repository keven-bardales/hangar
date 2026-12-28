//! The project filter: several projects at once from "Opciones", the project picker Ctrl+K
//! opens, and "Opciones" driven with the keyboard.

use super::options_keys::Stop;
use super::ui_tests::{run, session, two_tabs, ui};
use super::ui_tests_chat::sized;
use super::*;
use iced_test::selector::Candidate;

/// Sessions of three repositories and a free chat: `a` and `b` in hangar, `r` in runway-web,
/// `l` in atlas-app and `c` in the chats folder.
fn projects() -> (App, [PathBuf; 4]) {
    let (mut app, _) = two_tabs();
    let paths = ["/w/hangar", "/w/runway-web", "/w/atlas-app", "/chats"].map(PathBuf::from);
    app.local.settings.repos = paths[..3].to_vec();
    app.local.settings.chats_dir = paths[3].clone();
    for (id, folder, project) in [
        ("r", "/w/runway-web/y", "runway"),
        ("l", "/w/atlas-app/z", "atlas"),
        ("c", "/chats/carro", "chats"),
    ] {
        let mut one = session(id, folder);
        one.project = project.into();
        app.snapshot.sessions.push(one);
    }
    app.reorder(true);
    (app, paths)
}

/// The ids the sidebar lists, sorted.
fn listed(app: &App) -> Vec<String> {
    let mut ids: Vec<String> = app.order.iter().flat_map(|g| g.ids.clone()).collect();
    ids.sort();
    ids
}

/// Clicks the text `label` and runs what it asked for.
fn click(app: &mut App, label: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.click(label).unwrap_or_else(|_| panic!("{label:?} is on screen"));
        ui.into_messages().collect()
    };
    run(app, messages);
}

#[test]
fn opciones_adds_a_project_on_a_click_and_takes_it_out_on_the_next() {
    let (mut app, [_, runway, atlas, chats]) = projects();
    assert_eq!(listed(&app), ["a", "b", "c", "l", "r"]);
    app.options = true;
    click(&mut app, "runway-web");
    assert_eq!(listed(&app), ["r"]);
    click(&mut app, "atlas-app");
    assert_eq!(listed(&app), ["l", "r"], "both chosen projects show");
    click(&mut app, "Chats libres");
    assert_eq!(listed(&app), ["c", "l", "r"], "the free chats are one more project");
    assert_eq!(app.filters.projects, [runway.clone(), atlas.clone(), chats.clone()]);
    click(&mut app, "runway-web");
    assert_eq!(listed(&app), ["c", "l"], "a second click takes it out");
    click(&mut app, "Todos los proyectos");
    assert_eq!(listed(&app), ["a", "b", "c", "l", "r"]);
    assert!(app.filters.projects.is_empty());
}

#[test]
fn chosen_projects_keep_the_other_filters_and_come_back_with_a_saved_view() {
    let (mut app, [hangar, runway, atlas, _]) = projects();
    app.config = serde_json::from_value(serde_json::json!({
        "repos": ["/w/hangar"], "workspaces_dir": "/w", "command": "claude"
    }))
    .ok();
    app.snapshot.sessions[0].state = "working".into();
    let _ = app.update(Message::Filter(FilterChange::State(State::Working)));
    let _ = app.update(Message::Filter(FilterChange::ToggleProject(hangar.clone())));
    let _ = app.update(Message::Filter(FilterChange::ToggleProject(runway.clone())));
    assert_eq!(listed(&app), ["a"], "the state filter still applies");
    assert_eq!(app.filters.states, [State::Working]);
    let kept = app.config.as_ref().map(|c| c.filters.chosen_projects());
    assert_eq!(kept, Some(vec![hangar.clone(), runway.clone()]), "a restart opens the same list");

    let _ = app.update(Message::Filter(FilterChange::HideProject(runway.clone())));
    assert_eq!(
        app.filters.projects,
        std::slice::from_ref(&hangar),
        "hiding a chosen project takes it out"
    );
    let _ = app.update(Message::Filter(FilterChange::ToggleProject(runway.clone())));
    assert!(app.filters.hide_projects.is_empty(), "choosing a hidden project shows it again");
    let _ = app.update(Message::Filter(FilterChange::OnlyProject(atlas.clone())));
    assert_eq!(app.filters.projects, [atlas], "only that project");
    assert_eq!(app.filters.states, [State::Working], "and nothing else changed");
}

fn key(app: &mut App, key: KeyName) {
    let _ = app.overlay_key(Stroke { ctrl: false, alt: false, shift: false, key });
}

fn on_screen(app: &App, label: &str) -> bool {
    ui(app).find(label).is_ok()
}

#[test]
fn ctrl_k_filters_by_one_project_and_changes_no_other_filter() {
    let (mut app, [_, runway, ..]) = projects();
    let _ = app.update(Message::Filter(FilterChange::Sort(Sort::Title)));
    let _ = app.update(Message::Filter(FilterChange::State(State::Done)));
    let before = app.filters.clone();
    let found = quick::search(&app.palette_items(), "filtrar por proyecto", &[]);
    assert_eq!(
        quick::pick(&found[0].0.key),
        Some(Pick::Action(Some(Action::FilterProjects))),
        "Ctrl+K finds it by its name"
    );
    app.overlay = Overlay::Palette { needle: "filtrar por proyecto".into(), at: 0, actions: None };
    let _ = app.update(Message::PaletteSubmit);
    assert!(matches!(app.overlay, Overlay::Projects { .. }), "choosing it lists the projects");
    for label in ["Todos los proyectos", "Chats libres", "runway-web", "atlas-app"] {
        assert!(on_screen(&app, label), "{label} is listed");
    }
    let _ = app.update(Message::ProjectsInput("RUN".into()));
    assert!(on_screen(&app, "runway-web") && !on_screen(&app, "atlas-app"), "typing searches");
    assert!(!on_screen(&app, "Todos los proyectos"), "a search lists projects only");
    let _ = app.update(Message::ProjectsSubmit);
    assert!(matches!(app.overlay, Overlay::None), "Enter closes the list");
    assert_eq!(listed(&app), ["r"]);
    let expected = Filters { projects: vec![runway], ..before };
    assert_eq!(app.filters, expected, "only the project filter changed");
}

#[test]
fn the_project_list_of_ctrl_k_moves_with_the_arrows_and_tab_chooses_several() {
    let (mut app, [_, runway, atlas, _]) = projects();
    let _ = app.update(Message::Run(Action::FilterProjects));
    // Todos los proyectos, Chats libres, hangar, runway-web, atlas-app.
    for _ in 0..3 {
        key(&mut app, KeyName::Down);
    }
    key(&mut app, KeyName::Tab);
    assert_eq!(app.filters.projects, std::slice::from_ref(&runway));
    assert!(matches!(app.overlay, Overlay::Projects { at: 3, .. }), "Tab keeps the list open");
    for _ in 0..5 {
        key(&mut app, KeyName::Down);
    }
    assert!(matches!(app.overlay, Overlay::Projects { at: 4, .. }), "the last row is the end");
    key(&mut app, KeyName::Tab);
    assert_eq!(app.filters.projects, [runway.clone(), atlas.clone()]);
    assert_eq!(listed(&app), ["l", "r"]);
    assert!(on_screen(&app, "quitar") && on_screen(&app, "sumar"), "each row says what Tab does");
    key(&mut app, KeyName::Tab);
    assert_eq!(app.filters.projects, std::slice::from_ref(&runway), "Tab again takes it out");
    key(&mut app, KeyName::Escape);
    assert!(matches!(app.overlay, Overlay::None));
    assert_eq!(app.filters.projects, [runway], "Esc closes and changes nothing");

    let _ = app.update(Message::Run(Action::FilterProjects));
    click(&mut app, "atlas-app");
    assert!(matches!(app.overlay, Overlay::None), "a click shows that project alone");
    assert_eq!(app.filters.projects, [atlas]);
    let _ = app.update(Message::Run(Action::FilterProjects));
    key(&mut app, KeyName::Up);
    key(&mut app, KeyName::Enter);
    assert!(app.filters.projects.is_empty(), "Enter on the first row shows every project");
    assert!(matches!(app.overlay, Overlay::None));
}

/// Presses a key while "Opciones" is open; whether the popover took it.
fn option_key(app: &mut App, key: KeyName, shift: bool) -> bool {
    app.options_key(Stroke { ctrl: false, alt: false, shift, key }).is_some()
}

fn on(change: FilterChange) -> Option<Stop> {
    Some(Stop::Change(change))
}

#[test]
fn ctrl_k_opens_opciones_and_the_keyboard_changes_its_filters() {
    let (mut app, [_, runway, atlas, _]) = projects();
    let found = quick::search(&app.palette_items(), "abrir panel de filtros", &[]);
    assert_eq!(quick::pick(&found[0].0.key), Some(Pick::Action(Some(Action::Filters))));
    app.overlay =
        Overlay::Palette { needle: "abrir panel de filtros".into(), at: 0, actions: None };
    let _ = app.update(Message::PaletteSubmit);
    assert!(app.options && matches!(app.overlay, Overlay::None), "Opciones is open");
    assert_eq!(app.options_at, on(FilterChange::Group(Grouping::ALL[0])), "on its first control");
    assert!(on_screen(&app, super::sidebar::OPTIONS_KEYS), "the popover says which keys drive it");

    assert!(option_key(&mut app, KeyName::Up, false));
    assert_eq!(app.options_at, on(FilterChange::Group(Grouping::ALL[0])), "the top is the end");
    assert!(option_key(&mut app, KeyName::Tab, false));
    assert!(option_key(&mut app, KeyName::Enter, false));
    assert_eq!(app.filters.group, Grouping::ALL[1], "Tab goes to the next chip, Enter turns it on");
    assert!(option_key(&mut app, KeyName::Down, false));
    assert_eq!(app.options_at, Some(Stop::Sort));
    let sort = app.filters.sort;
    assert!(option_key(&mut app, KeyName::Enter, false));
    assert_ne!(app.filters.sort, sort, "Enter on the sort picker moves to the next order");
    for _ in 0..2 {
        assert!(option_key(&mut app, KeyName::Down, false));
    }
    assert_eq!(app.options_at, on(FilterChange::State(State::NeedsYou)));
    assert!(option_key(&mut app, KeyName::Tab, false));
    assert!(option_key(&mut app, KeyName::Enter, false));
    assert_eq!(app.filters.states, [State::Working]);
    assert!(option_key(&mut app, KeyName::Tab, true));
    assert_eq!(app.options_at, on(FilterChange::State(State::NeedsYou)), "Shift+Tab goes back");

    // Typing searches the projects and takes the keyboard to the first one found.
    let _ = app.update(Message::ProjectSearch("run".into()));
    assert_eq!(app.options_at, on(FilterChange::ToggleProject(runway.clone())));
    let _ = app.update(Message::OptionsSubmit);
    assert_eq!(
        app.filters.projects,
        std::slice::from_ref(&runway),
        "Enter in the search box chooses it"
    );
    assert_eq!(app.filters.states, [State::Working], "and the other filters stay");
    assert_eq!(app.options_at, on(FilterChange::ToggleProject(runway.clone())));
    assert!(option_key(&mut app, KeyName::Tab, false));
    assert_eq!(app.options_at, on(FilterChange::HideProject(runway.clone())), "then its ocultar");
    let _ = app.update(Message::ProjectSearch("atl".into()));
    assert_eq!(
        app.options_at,
        on(FilterChange::ToggleProject(atlas)),
        "the project found, not the chosen one listed over it"
    );
    let _ = app.update(Message::ProjectSearch("zzz".into()));
    assert_eq!(app.options_at, on(FilterChange::AllProjects), "no project found");
    let _ = app.update(Message::ProjectSearch(String::new()));
    for _ in 0..20 {
        assert!(option_key(&mut app, KeyName::Down, false));
    }
    assert_eq!(app.options_at, on(FilterChange::Clear), "the last control is the end");
    assert!(option_key(&mut app, KeyName::Up, false));
    assert_eq!(app.options_at, Some(Stop::SaveView));

    // A key the search box did not take still searches, and never reaches the terminal.
    assert!(option_key(&mut app, KeyName::Char('a'), false));
    assert_eq!(app.project_search, "a");
    assert!(option_key(&mut app, KeyName::PageDown, false), "nor does any other plain key");
    let other = Stroke { ctrl: true, alt: false, shift: true, key: KeyName::Char('x') };
    assert!(app.options_key(other).is_none(), "another shortcut still works");
    assert!(option_key(&mut app, KeyName::Escape, false));
    assert!(!app.options && app.options_at.is_none(), "Esc closes it");
}

#[test]
fn opciones_opened_with_the_mouse_leaves_the_keys_alone() {
    let (mut app, _) = projects();
    let _ = app.update(Message::Options(true));
    assert!(app.options_at.is_none());
    assert!(!option_key(&mut app, KeyName::Down, false), "the arrows are not the popover's");
    assert!(!on_screen(&app, super::sidebar::OPTIONS_KEYS));
    let _ = app.update(Message::OptionsSubmit);
    assert_eq!(app.filters, Filters::default(), "Enter in its search box changes nothing");
    // Opened from the keyboard and closed with a click outside, the cursor is gone.
    let _ = app.update(Message::Run(Action::Filters));
    assert!(app.options_at.is_some());
    let _ = app.update(Message::Options(false));
    assert!(app.options_at.is_none());
}

/// How many project rows of "Opciones" are in sight in a window of this size.
fn rows_in_sight(app: &App, size: (f32, f32)) -> usize {
    let mut ui = sized(app, size.0, size.1);
    let mut seen = 0;
    // `find` stops at the first match; a matcher that never matches sees every text.
    let _ = ui.find(|c: Candidate<'_>| {
        if let Candidate::Text { content, visible_bounds: Some(_), .. } = c
            && content.starts_with("proyecto-")
        {
            seen += 1;
        }
        None::<()>
    });
    seen
}

#[test]
fn opciones_shows_a_dozen_projects_before_its_list_scrolls() {
    let (mut app, _) = two_tabs();
    app.local.settings.repos =
        (0..30).map(|n| PathBuf::from(format!("/w/proyecto-{n:02}"))).collect();
    app.options = true;
    let tall = rows_in_sight(&app, (1440.0, 1080.0));
    assert!(tall >= 12, "a tall window shows a dozen projects at once, not {tall}");
    let short = rows_in_sight(&app, (1440.0, 900.0));
    assert!(short >= 9, "a 900 px window shows nine or more, not {short}");
    // A short list takes only the room of its rows.
    app.local.settings.repos.truncate(2);
    let mut ui = sized(&app, 1440.0, 1080.0);
    let bounds = |ui: &mut iced_test::simulator::Simulator<'_, Message>, label: &str| {
        let found = ui.find(label).unwrap_or_else(|_| panic!("{label:?} is on screen"));
        iced_test::selector::Bounded::visible_bounds(&found).expect("in sight")
    };
    let last = bounds(&mut ui, "proyecto-01");
    let next = bounds(&mut ui, "Agentes");
    assert!(next.y - (last.y + last.height) < 40.0, "no empty room under two projects");
}

#[test]
#[ignore = "writes pictures; run with HANGAR_SNAPSHOTS set"]
fn snapshots_of_the_project_picker_and_opciones_with_the_keyboard() {
    let Some(folder) = std::env::var_os("HANGAR_SNAPSHOTS").map(PathBuf::from) else {
        return;
    };
    let folder = folder.join("project-filter");
    std::fs::create_dir_all(&folder).expect("the folder is made");
    let (mut app, [_, runway, ..]) = projects();
    let _ = app.update(Message::Filter(FilterChange::ToggleProject(runway)));
    let _ = app.update(Message::Run(Action::FilterProjects));
    key(&mut app, KeyName::Down);
    key(&mut app, KeyName::Down);
    super::ui_tests_snapshots::save(&app, &folder, "filtrar-por-proyecto");
    key(&mut app, KeyName::Escape);
    let _ = app.update(Message::Run(Action::Filters));
    super::ui_tests_snapshots::save(&app, &folder, "opciones-primer-control");
    for _ in 0..3 {
        option_key(&mut app, KeyName::Down, false);
    }
    option_key(&mut app, KeyName::Tab, false);
    super::ui_tests_snapshots::save(&app, &folder, "opciones-estado");
    let _ = app.update(Message::ProjectSearch("atl".into()));
    super::ui_tests_snapshots::save(&app, &folder, "opciones-proyecto");
}
