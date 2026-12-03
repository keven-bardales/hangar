//! What the QA pass of T30 found drawn wrong (`docs/client-bugs.md`, items 3 to 12), each
//! through the real view at the size where it showed.

use super::ui_tests::two_tabs;
use super::ui_tests_chat::sized;
use super::*;
use iced::Rectangle;
use iced_test::selector::Candidate;

/// Where the text `part` is laid out, whole, if any of it is visible.
fn drawn(app: &App, size: (f32, f32), part: &str) -> Option<Rectangle> {
    let part = part.to_string();
    let mut ui = sized(app, size.0, size.1);
    ui.find(move |c: Candidate<'_>| match c {
        Candidate::Text { content, bounds, visible_bounds: Some(_), .. }
            if content.contains(part.as_str()) =>
        {
            Some(bounds)
        }
        _ => None,
    })
    .ok()
}

#[test]
fn opciones_fits_a_1280_by_800_window_and_keeps_its_view_actions_in_reach() {
    let (mut app, _) = two_tabs();
    app.options = true;
    let (width, height) = (1280.0, 800.0);
    let status_top = height - 25.0;
    for label in ["Quitar la vista y limpiar los filtros", "Guardar la vista actual"] {
        let at = drawn(&app, (width, height), label).unwrap_or_else(|| panic!("{label} shows"));
        assert!(at.y + at.height <= status_top, "{label} sits above the status bar: {at:?}");
    }
    let bar = drawn(&app, (width, height), "No molestar").expect("the status bar shows");
    assert!(bar.y >= status_top, "the status bar is still there: {bar:?}");
}

/// Every visible text, with where it is drawn.
fn texts(app: &App, size: (f32, f32)) -> Vec<(String, Rectangle)> {
    let mut ui = sized(app, size.0, size.1);
    let mut found = Vec::new();
    // `find` stops at the first match; a matcher that never matches sees every text.
    let _ = ui.find(|c: Candidate<'_>| {
        if let Candidate::Text { content, visible_bounds: Some(b), .. } = c {
            found.push((content.to_string(), b));
        }
        None::<()>
    });
    found
}

#[test]
fn ctrl_k_drops_the_separator_of_an_empty_branch_and_keeps_kinds_off_the_scrollbar() {
    let (mut app, _) = two_tabs();
    assert!(app.snapshot.sessions.iter().all(|s| s.branch.is_empty()));
    let _ = app.update(Message::Run(Action::Palette));
    let size = (1280.0, 800.0);
    let list = {
        let mut ui = sized(&app, size.0, size.1);
        ui.find(iced::widget::Id::new(super::overlays::PALETTE_LIST)).expect("the list").bounds()
    };
    let shown = texts(&app, size);
    for (said, _) in shown.iter().filter(|(_, at)| list.contains(at.center())) {
        let t = said.trim();
        assert!(!t.ends_with('·') && !t.starts_with('·'), "a dangling separator: {said:?}");
    }
    let preview = shown.iter().any(|(said, _)| said.trim_end().ends_with("hangar ·"));
    assert!(!preview, "the preview of the highlighted session reads \"hangar\" alone");
    let mut kinds = 0;
    for (said, at) in &shown {
        if list.contains(at.center())
            && ["sesión", "acción", "worktree", "vista"].contains(&said.as_str())
        {
            kinds += 1;
            assert!(
                at.x + at.width <= list.x + list.width - 10.0,
                "{said:?} touches the scrollbar"
            );
        }
    }
    assert!(kinds > 0, "the rows name their kind");
}

#[test]
fn joined_parts_leave_out_the_empty_ones() {
    use super::overlays::joined;
    assert_eq!(joined(&["hangar", ""]), "hangar");
    assert_eq!(joined(&["", "ED-7"]), "ED-7");
    assert_eq!(joined(&["PR #3", "hangar · "]), "PR #3 · hangar");
    assert_eq!(joined(&["hangar", "ED-7"]), "hangar · ED-7");
}

#[test]
fn the_hover_card_of_a_screen_not_yet_sent_says_it_is_connecting() {
    let (mut app, _) = two_tabs();
    super::ui_tests::shown(&mut app, "b");
    super::ui_tests::shown(&mut app, "a");
    let _ = app.update(Message::PeekEnter("b".into()));
    let seq = app.peek_seq;
    let _ = app.update(Message::PeekOpen(seq));
    let size = (1280.0, 800.0);
    assert!(drawn(&app, size, "Conectando con la sesión…").is_some(), "not an empty box");
    app.attached["b"].screen.feed(b"$ cargo test\r\n");
    assert!(drawn(&app, size, "Conectando con la sesión…").is_none(), "the screen, once sent");
}

#[test]
fn a_narrow_window_keeps_no_molestar_whole_in_the_status_bar() {
    let (mut app, _) = two_tabs();
    super::ui_tests::shown(&mut app, "a");
    app.sidebar = false;
    for width in [1280.0_f32, 980.0, 760.0] {
        let at = drawn(&app, (width, 800.0), "No molestar").expect("No molestar shows");
        assert!(at.x + at.width <= width, "{width}: No molestar is cut at {at:?}");
        let words = drawn(&app, (width, 800.0), "trabajando").is_some();
        assert_eq!(words, width >= 1000.0, "{width}: the counts drop their words when narrow");
    }
}

/// What a click on the text `label` asks for.
fn clicked(app: &App, label: &str) -> Vec<Message> {
    let mut ui = super::ui_tests::ui(app);
    ui.click(label).unwrap_or_else(|_| panic!("{label:?} is on screen"));
    ui.into_messages().collect()
}

#[test]
fn nuevo_worktree_with_no_repository_says_so_and_offers_to_add_one() {
    let (mut app, _) = super::ui_tests::app();
    assert!(app.local.settings.repos.is_empty());
    let _ = app.update(Message::Run(Action::NewWorktree));
    assert!(matches!(app.overlay, Overlay::Worktree(_)));
    let size = (1280.0, 800.0);
    assert!(drawn(&app, size, "Todavía no agregaste ningún repo").is_some());
    let asked = clicked(&app, "+ repo");
    assert!(matches!(asked[..], [Message::Ask(Ask::AddRepo(true))]), "+ repo adds a project");
}

#[test]
fn nueva_sesion_with_no_repository_names_the_action_not_a_failed_search() {
    let (mut app, _) = super::ui_tests::app();
    assert!(app.slow.repos.is_empty());
    let _ = app.update(Message::Run(Action::NewSession));
    let size = (1280.0, 800.0);
    assert!(drawn(&app, size, "Todavía no agregaste ningún repo").is_some());
    assert!(drawn(&app, size, "Ningún worktree coincide").is_none(), "nothing was searched");
    let asked = clicked(&app, "+ repo");
    assert!(matches!(asked.first(), Some(Message::Ask(Ask::AddRepo(false)))));
}

#[test]
fn the_empty_states_name_only_buttons_that_are_drawn() {
    let (mut app, _) = super::ui_tests::app();
    app.link = Link::Up;
    let size = (1280.0, 800.0);
    let list = drawn(&app, size, "Apretá + sesión o Ctrl+Shift+T").expect("the list's hint");
    assert!(drawn(&app, size, "nueva sesión").is_none(), "no button reads \"nueva sesión\"");
    let button = {
        let mut ui = sized(&app, size.0, size.1);
        ui.find("sesión").map(|t| t.bounds()).ok()
    };
    assert!(button.is_some_and(|b| b.y < list.y), "the \"+ sesión\" it names is above it");
    assert!(drawn(&app, size, "Todavía no hay sesiones: abrí una con + sesión").is_some());
    app.sidebar = false;
    assert!(drawn(&app, size, "abrí una con Ctrl+Shift+T").is_some());
    assert!(drawn(&app, size, "+ sesión").is_none(), "with the list hidden no button is named");
}
