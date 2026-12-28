//! A session's views as tabs of its pane, two views side by side, two active panes with one
//! pinned, and each pane laid out for its own width, through the simulator.

use super::panes::{Edge, Msg as Views, View};
use super::ui_tests::{press, run, shown, two_tabs};
use super::*;
use crate::icons::Icon;
use hangar_proto::code::ReviewBase;
use iced_test::simulator::Simulator;

fn views(msg: Views) -> Message {
    Message::Views(msg)
}

/// The window at `width` by 900, the session list hidden so the pane gets the width.
fn ui_at(app: &App, width: f32) -> Simulator<'_, Message> {
    let settings = iced::Settings {
        fonts: FONTS.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect(),
        default_font: UI,
        ..iced::Settings::default()
    };
    Simulator::with_size(settings, (width, 900.0), app.view())
}

fn clicked(app: &mut App, target: &str) {
    let messages: Vec<Message> = {
        let mut ui = super::ui_tests::ui(app);
        ui.click(target).unwrap_or_else(|_| panic!("{target} is on screen"));
        ui.into_messages().collect()
    };
    run(app, messages);
}

fn on_screen() -> App {
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    app
}

#[test]
fn the_changes_open_as_a_tab_of_the_pane_and_the_terminal_tab_comes_back() {
    let mut app = on_screen();
    let _ = app.update(Message::Run(Action::Changes));
    let uncommitted = View::Review(ReviewBase::Uncommitted);
    assert_eq!(app.view_of("a"), uncommitted);
    let _ = app.update(Message::Run(Action::Commits));
    assert_eq!(app.view_of("a"), View::Commits);
    assert_eq!(app.view_tabs("a"), [View::Terminal, View::Commits, uncommitted.clone()]);
    // Ctrl+Shift+D again focuses the open tab instead of opening another.
    let _ = app.update(Message::Run(Action::Changes));
    assert_eq!(app.view_tabs("a").len(), 3);
    assert_eq!(app.view_of("a"), uncommitted);
    {
        let mut ui = super::ui_tests::ui(&app);
        assert!(ui.find("Revisión · Sin commitear").is_ok(), "the review is a tab of the strip");
        assert!(ui.find("Commits").is_ok());
    }
    clicked(&mut app, "Terminal");
    assert_eq!(app.view_of("a"), View::Terminal, "a click on a tab shows it");
    clicked(&mut app, "Revisión · Sin commitear");
    assert_eq!(app.view_of("a"), uncommitted);
}

#[test]
fn ctrl_page_down_walks_the_views_and_ctrl_w_closes_one_but_never_the_terminal() {
    let mut app = on_screen();
    let _ = app.update(Message::Run(Action::Changes));
    let _ = app.update(Message::Run(Action::ModeChat));
    assert_eq!(app.view_of("a"), View::Chat);
    let ctrl = keyboard::Modifiers::CTRL;
    let page_down = keyboard::Key::Named(Named::PageDown);
    let tabs = app.view_tabs("a");
    assert_eq!(tabs, [View::Terminal, View::Chat, View::Review(ReviewBase::Uncommitted)]);
    press(&mut app, page_down.clone(), None, ctrl);
    assert_eq!(app.view_of("a"), View::Review(ReviewBase::Uncommitted));
    // Past the last view of `a` comes the worktree's other terminal.
    press(&mut app, page_down, None, ctrl);
    assert_eq!(app.focused(), Some("b"));
    let _ = app.update(views(Views::Session(app.focus, "a".into())));
    assert_eq!(app.view_of("a"), View::Review(ReviewBase::Uncommitted), "a kept its view");
    let w = keyboard::Key::Character("w".into());
    press(&mut app, w.clone(), None, ctrl);
    assert!(!app.view_tabs("a").contains(&View::Review(ReviewBase::Uncommitted)));
    assert_ne!(app.view_of("a").mode(), super::modes::Mode::Code, "the review closed");
    // The middle click closes a tab too.
    let _ = app.update(views(Views::Close("a".into(), View::Chat)));
    assert_eq!(app.view_tabs("a"), [View::Terminal]);
    assert_eq!(app.view_of("a"), View::Terminal);
}

#[test]
fn alt_left_goes_back_across_the_tabs() {
    let mut app = on_screen();
    let _ = app.update(Message::Run(Action::ModeChat));
    let _ = app.update(Message::Run(Action::Changes));
    let _ = app.update(Message::Run(Action::Commits));
    assert_eq!(app.view_of("a"), View::Commits);
    let _ = app.update(Message::Run(Action::ModeBack));
    assert_eq!(app.view_of("a"), View::Review(ReviewBase::Uncommitted));
    let _ = app.update(Message::Run(Action::ModeBack));
    assert_eq!(app.view_of("a"), View::Chat);
    let _ = app.update(Message::Run(Action::ModeForward));
    assert_eq!(app.view_of("a"), View::Review(ReviewBase::Uncommitted));
}

#[test]
fn dividir_a_la_derecha_shows_two_views_of_one_session_side_by_side() {
    let mut app = on_screen();
    let left = app.focus;
    let _ = app.update(Message::Run(Action::Changes));
    let _ = app.update(Message::Run(Action::ModeTerminal));
    let review = View::Review(ReviewBase::Uncommitted);
    let _ = app.update(views(Views::Menu(Some((left, "a".into(), review.clone())))));
    {
        let mut ui = super::ui_tests::ui(&app);
        assert!(ui.find("Dividir a la derecha").is_ok(), "the tab's menu offers it");
    }
    clicked(&mut app, "Dividir a la derecha");
    assert_eq!(app.panes.len(), 2);
    let right = app.focus;
    assert_ne!(right, left, "the new pane has the focus");
    assert_eq!(app.pane_view(right), Some(("a".into(), review.clone())));
    assert_eq!(app.pane_view(left), Some(("a".into(), View::Terminal)), "the terminal stays");
    // Back to the left pane: its terminal gets the keys, the right keeps the review.
    let _ = app.update(Message::PaneClicked(left));
    assert_eq!(app.view_of("a"), View::Terminal);
    assert_eq!(app.pane_view(right), Some(("a".into(), review)));
    // The divider between them is the grid's own, dragged like any split.
    assert_eq!(app.panes.layout().splits().count(), 1);
}

#[test]
fn a_tab_dragged_to_a_pane_edge_opens_beside_it_and_a_click_is_not_a_drag() {
    let mut app = on_screen();
    let pane = app.focus;
    let _ = app.update(Message::Run(Action::Commits));
    let _ = app.update(Message::Run(Action::ModeTerminal));
    // A press and a release on the tab is a click.
    let _ = app.update(views(Views::Press(pane, "a".into(), View::Commits)));
    let _ = app.update(views(Views::Release(pane, "a".into(), View::Commits)));
    assert_eq!(app.view_of("a"), View::Commits);
    assert_eq!(app.panes.len(), 1);
    let _ = app.update(views(Views::Press(pane, "a".into(), View::Terminal)));
    assert!(app.drop_zones(pane).is_none(), "the zones wait until the pointer leaves the tab");
    let _ = app.update(views(Views::Out));
    {
        let mut ui = super::ui_tests::ui(&app);
        assert!(ui.find("A la derecha").is_err(), "lit only under the pointer");
    }
    let _ = app.update(views(Views::Hover(Some((pane, Edge::Left)))));
    {
        let mut ui = super::ui_tests::ui(&app);
        assert!(ui.find("A la izquierda").is_ok(), "the zone under the pointer says where");
    }
    let _ = app.update(views(Views::Drop(pane, Edge::Left)));
    assert_eq!(app.panes.len(), 2);
    let new = app.focus;
    assert_eq!(app.pane_view(new), Some(("a".into(), View::Terminal)));
    assert_eq!(app.pane_view(pane), Some(("a".into(), View::Commits)));
    let mut leaves = Vec::new();
    app.panes
        .layout()
        .pane_regions(0.0, 0.0, iced::Size::new(1000.0, 500.0))
        .iter()
        .for_each(|(p, r)| leaves.push((*p, r.x)));
    let new_x = leaves.iter().find(|(p, _)| *p == new).map(|(_, x)| *x);
    assert_eq!(new_x, Some(0.0), "dropped on the left edge, it opens on the left");
}

#[test]
fn a_pinned_pane_keeps_its_session_and_the_list_opens_in_the_other() {
    let mut app = on_screen();
    // Two panes offer the pin in the header's "Vista" menu.
    app.sidebar = false;
    let _ = app.update(Message::Run(Action::SplitBeside));
    let right = app.focus;
    let _ = app.update(Message::Select("b".into()));
    let left = app.panes.iter().map(|(p, _)| *p).find(|p| *p != right).expect("two panes");
    let _ = app.update(Message::PaneClicked(left));
    let session = app.panes.get(left).and_then(|s| s.session.clone()).expect("a session");
    let view = super::header_menu::Group::View;
    let _ = app.update(Message::HeaderMenu(Some((session, left, view))));
    {
        let mut ui = super::ui_tests::ui(&app);
        let pin = "Fijar este panel: lo demás abre en el otro";
        assert!(ui.find(pin).is_ok(), "two panes offer the pin");
    }
    let _ = app.update(Message::HeaderMenu(None));
    let _ = app.update(views(Views::Pin(left)));
    assert_eq!(app.layout.pinned, Some(left));
    // The list (and Ctrl+K, the attention keys) open in the other pane.
    let _ = app.update(Message::Select("b".into()));
    assert_eq!(app.panes.get(left).and_then(|s| s.session.clone()), Some("a".into()));
    assert_eq!(app.panes.get(right).and_then(|s| s.session.clone()), Some("b".into()));
    assert_eq!(app.focus, right);
    // The pinned pane still takes clicks and keys.
    let _ = app.update(Message::PaneClicked(left));
    assert_eq!(app.focused(), Some("a"));
    press(&mut app, keyboard::Key::Character("x".into()), Some("x"), keyboard::Modifiers::NONE);
    // Both sessions stay attached, so both stream their output.
    assert!(app.attached.contains_key("a") && app.attached.contains_key("b"));
    // One pane left, no pin.
    let _ = app.update(Message::PaneClicked(right));
    let _ = app.update(Message::Run(Action::ClosePane));
    assert_eq!(app.layout.pinned, None);
}

#[test]
fn ctrl_backslash_and_the_header_button_split_the_main_area() {
    let mut app = on_screen();
    {
        let mut ui = super::ui_tests::ui(&app);
        assert!(ui.find(Icon::Columns.glyph()).is_ok(), "one pane offers the split in its header");
    }
    press(&mut app, keyboard::Key::Character("\\".into()), None, keyboard::Modifiers::CTRL);
    assert_eq!(app.panes.len(), 2);
    let mut ui = super::ui_tests::ui(&app);
    assert!(ui.find("Elegí una sesión en la lista o con Ctrl+K para verla en este panel").is_ok());
}

#[test]
fn the_layout_and_the_pin_are_kept_in_window_json_and_come_back() {
    let mut app = on_screen();
    app.layout.restored = true;
    let _ = app.update(Message::Run(Action::SplitBeside));
    let right = app.focus;
    let _ = app.update(Message::Select("b".into()));
    let _ = app.update(views(Views::Pin(right)));
    let file = window_file(app.profile.as_deref());
    super::writes_done();
    let kept = crate::local::WindowRecord::read(&file);
    let Some(crate::local::SavedPanes::Split { vertical: true, a, b, .. }) = kept.panes.clone()
    else {
        panic!("two panes side by side were kept: {:?}", kept.panes);
    };
    assert!(
        matches!(*a, crate::local::SavedPanes::Pane { session: Some(ref s), pinned: false, .. } if s == "a")
    );
    assert!(matches!(
        *b,
        crate::local::SavedPanes::Pane { session: Some(ref s), pinned: true, focused: true, .. } if s == "b"
    ));
    // A new window on the same profile puts them back once hangard lists the sessions.
    let tokens = Tokens::bundled().expect("the bundled tokens load");
    let (mut again, _) = App::new(tokens, app.profile.clone(), Script::default());
    let fake = Arc::new(super::ui_tests::Fake::default());
    let (wake, _) = std::sync::mpsc::channel();
    again.handle = Some(Handle(fake, wake));
    again.link = Link::Up;
    again.snapshot.sessions = app.snapshot.sessions.clone();
    let _ = again.restore_layout();
    assert_eq!(again.panes.len(), 2);
    assert_eq!(again.focused(), Some("b"));
    assert_eq!(again.layout.pinned, Some(again.focus), "{:?}", again.kept.panes);
    assert!(again.attached.contains_key("a") && again.attached.contains_key("b"));
}

#[test]
fn a_narrow_pane_folds_the_header_buttons_into_a_menu() {
    let mut app = on_screen();
    app.sidebar = false;
    {
        let mut ui = ui_at(&app, 464.0);
        assert!(ui.find(Icon::More.glyph()).is_ok(), "a 420 px pane folds its buttons");
        assert!(ui.find("Fijar").is_err() && ui.find(Icon::Columns.glyph()).is_err());
    }
    let pane = app.focus;
    let _ = app.update(views(Views::More(pane)));
    {
        let mut ui = ui_at(&app, 464.0);
        assert!(
            ui.find(Icon::Columns.glyph()).is_ok(),
            "the more button opens them on a second row"
        );
    }
    let mut ui = ui_at(&app, 1244.0);
    assert!(ui.find(Icon::More.glyph()).is_err(), "a wide pane shows them all");
    assert!(ui.find(Icon::Columns.glyph()).is_ok());
}

#[test]
fn each_split_pane_has_a_button_that_closes_it() {
    let mut app = on_screen();
    let first = app.focus;
    {
        let mut ui = super::ui_tests::ui(&app);
        assert!(ui.find(super::panes::close_pane_id(first)).is_err(), "one pane: nothing to close");
    }
    press(&mut app, keyboard::Key::Character("\\".into()), None, keyboard::Modifiers::CTRL);
    assert_eq!(app.panes.len(), 2);
    let empty = app.panes.iter().map(|(p, _)| *p).find(|p| *p != first).expect("two panes");
    {
        let mut ui = super::ui_tests::ui(&app);
        assert!(ui.find(super::panes::close_pane_id(first)).is_ok(), "the session's header has it");
    }
    let messages: Vec<Message> = {
        let mut ui = super::ui_tests::ui(&app);
        ui.click(super::panes::close_pane_id(empty)).expect("the empty pane offers to close it");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(app.panes.len(), 1, "the clicked pane closed");
    assert!(app.panes.get(empty).is_none());
    assert_eq!(app.focused(), Some("a"), "the session stays in the pane left");
}

#[test]
fn a_header_menu_names_each_action_with_its_keys_and_closes_on_escape_or_a_pick() {
    let (mut app, _) = super::ui_tests::two_tabs();
    let code = super::header_menu::Group::Code;
    let messages: Vec<Message> = {
        let mut ui = super::ui_tests::ui(&app);
        assert!(ui.find("Árbol de archivos").is_err(), "closed until its button is pressed");
        ui.click(super::header_menu::button_id("a", code)).expect("the Código button");
        ui.into_messages().collect()
    };
    super::ui_tests::run(&mut app, messages);
    {
        let mut ui = super::ui_tests::ui(&app);
        for said in ["Código", "Árbol de archivos", "Ctrl+Shift+B", "Cambios sin commitear"] {
            assert!(ui.find(said).is_ok(), "{said:?} is in the menu");
        }
        assert!(ui.find("Abrir en VS Code").is_ok() && ui.find("Ctrl+Shift+E").is_ok());
    }
    let escape = crate::keymap::Stroke {
        key: crate::keymap::KeyName::Escape,
        ctrl: false,
        alt: false,
        shift: false,
    };
    assert!(app.overlay_key(escape).is_some());
    assert!(app.header_menu.is_none(), "Esc closes it");
    super::ui_tests::menu_pick(&mut app, "a", code, "Commits de la rama");
    assert!(app.header_menu.is_none(), "a pick closes it");
    assert!(app.ides.on("a"), "and runs the row's action");
}
