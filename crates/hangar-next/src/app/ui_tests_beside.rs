//! Any tab in the side pane, as VS Code's "split right": the view a pane shows, or the open
//! document, goes beside it from the header's "Abrir al lado", Ctrl+K or a drag of its tab,
//! each pane keeps its own view, and the layout with those views comes back after a restart.

use super::artifacts::Msg as ArtifactMsg;
use super::panes::{Edge, Msg as Views, View};
use super::ui_tests::{run, shown, two_tabs};
use super::ui_tests_artifacts::scratch;
use super::*;
use hangar_proto::code::ReviewBase;

fn views(msg: Views) -> Message {
    Message::Views(msg)
}

fn on_screen() -> App {
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    app
}

fn clicked(app: &mut App, target: &str) {
    let messages: Vec<Message> = {
        let mut ui = super::ui_tests::ui(app);
        ui.click(target).unwrap_or_else(|_| panic!("{target} is on screen"));
        ui.into_messages().collect()
    };
    run(app, messages);
}

fn other(app: &App, pane: pane_grid::Pane) -> pane_grid::Pane {
    app.panes.iter().map(|(p, _)| *p).find(|p| *p != pane).expect("two panes")
}

/// Session `id` has `doc.md` open in the viewer, in the focused pane.
fn document_open(app: &mut App, id: &str, doc: &std::path::Path) {
    std::fs::write(doc, "# Plan\n\nFirst step.\n").unwrap();
    let url = doc.to_string_lossy().into_owned();
    let _ = app.update(Message::Artifact(ArtifactMsg::OpenDocument { session: id.into(), url }));
    assert!(app.artifacts.viewer.is_some() && app.artifacts.shown, "the document is on screen");
}

#[test]
fn abrir_al_lado_in_the_header_puts_the_diff_in_a_side_pane() {
    let mut app = on_screen();
    let left = app.focus;
    let _ = app.update(Message::Run(Action::Changes));
    let review = View::Review(ReviewBase::Uncommitted);
    clicked(&mut app, "Abrir al lado");
    assert_eq!(app.panes.len(), 2, "one pane splits in two");
    let right = app.focus;
    assert_ne!(right, left, "the side pane has the focus");
    assert_eq!(app.pane_view(right), Some(("a".into(), review.clone())));
    // The left pane goes back to the terminal; the side pane keeps the diff.
    let _ = app.update(Message::PaneClicked(left));
    let _ = app.update(Message::Run(Action::ModeTerminal));
    assert_eq!(app.pane_view(left), Some(("a".into(), View::Terminal)));
    assert_eq!(app.pane_view(right), Some(("a".into(), review)));
    // With two panes it goes to the other one instead of splitting again.
    let _ = app.update(Message::Run(Action::Commits));
    let _ = app.update(views(Views::Beside(left)));
    assert_eq!(app.panes.len(), 2, "no third pane");
    assert_eq!(app.focus, right);
    assert_eq!(app.pane_view(right), Some(("a".into(), View::Commits)));
}

#[test]
fn ctrl_k_and_the_leader_offer_abrir_al_lado() {
    let mut app = on_screen();
    let found = app.palette_search("abrir al lado");
    let (item, _) = found.first().expect("Ctrl+K lists it");
    assert_eq!(item.title, "Abrir al lado");
    assert_eq!(
        crate::quick::pick(&item.key),
        Some(crate::quick::Pick::Action(Some(Action::OpenBeside)))
    );
    let _ = app.update(Message::Run(Action::Artifacts));
    let _ = app.update(Message::Run(Action::OpenBeside));
    assert_eq!(app.panes.len(), 2);
    assert_eq!(app.pane_view(app.focus), Some(("a".into(), View::Artifacts)));
    let mut keymap = crate::keymap::Keymap::new(crate::keymap::DEFAULT_LEADER);
    let key = |c| crate::keymap::Stroke {
        ctrl: false,
        alt: false,
        shift: false,
        key: crate::keymap::KeyName::Char(c),
    };
    keymap.press(crate::keymap::DEFAULT_LEADER);
    keymap.press(key('w'));
    assert_eq!(keymap.press(key('o')), crate::keymap::Outcome::Run(Action::OpenBeside));
}

#[test]
fn an_open_document_goes_beside_and_closing_its_pane_closes_it() {
    let dir = scratch("beside");
    let mut app = on_screen();
    let left = app.focus;
    document_open(&mut app, "a", &dir.0.join("plan.md"));
    assert_eq!(app.viewer_pane(), Some(left));
    clicked(&mut app, "Abrir al lado");
    assert_eq!(app.panes.len(), 2);
    let right = other(&app, left);
    assert_eq!(app.viewer_pane(), Some(right), "the document moved to the side pane");
    assert!(app.artifacts.shown);
    // The left pane shows its session again, and the keys follow the clicked pane.
    let _ = app.update(Message::PaneClicked(left));
    assert_eq!(app.focused(), Some("a"));
    assert!(!app.viewer_on_screen(), "the focused pane shows the terminal");
    assert_eq!(app.viewer_pane(), Some(right), "the document stays beside");
    // Closing the side pane leaves one pane and takes the document with it.
    let _ = app.update(views(Views::ClosePane(right)));
    assert_eq!(app.panes.len(), 1);
    assert!(app.artifacts.viewer.is_none(), "the document does not jump into the pane left");
}

#[test]
fn the_document_tab_dragged_to_a_pane_edge_opens_beside_and_a_click_shows_it() {
    let dir = scratch("drag");
    let mut app = on_screen();
    let pane = app.focus;
    document_open(&mut app, "a", &dir.0.join("plan.md"));
    // A press and a release on the tab is a click: it shows the document.
    let _ = app.update(Message::Artifact(ArtifactMsg::Leave("a".into())));
    assert!(!app.artifacts.shown);
    let _ = app.update(views(Views::PressDocument(pane)));
    let _ = app.update(views(Views::ReleaseDocument));
    assert!(app.artifacts.shown, "a click on its tab shows it");
    assert_eq!(app.panes.len(), 1);
    let _ = app.update(views(Views::PressDocument(pane)));
    let _ = app.update(views(Views::Out));
    assert!(app.drop_zones(pane).is_some(), "the zones show while it is dragged");
    let _ = app.update(views(Views::Drop(pane, Edge::Right)));
    assert_eq!(app.panes.len(), 2);
    assert_eq!(app.viewer_pane(), Some(other(&app, pane)));
}

#[test]
fn two_sessions_side_by_side_keep_their_own_views() {
    let mut app = on_screen();
    let left = app.focus;
    let _ = app.update(Message::Run(Action::ModeChat));
    let _ = app.update(Message::Run(Action::SplitBeside));
    let right = app.focus;
    let _ = app.update(Message::Select("b".into()));
    let _ = app.update(Message::Run(Action::Changes));
    let review = View::Review(ReviewBase::Uncommitted);
    assert_eq!(app.pane_view(left), Some(("a".into(), View::Chat)));
    assert_eq!(app.pane_view(right), Some(("b".into(), review.clone())));
    let _ = app.update(Message::PaneClicked(left));
    assert_eq!(app.focused(), Some("a"));
    assert_eq!(app.view_of("a"), View::Chat, "the keys reach the clicked pane's view");
    assert_eq!(app.pane_view(right), Some(("b".into(), review)));
    assert!(app.attached.contains_key("a") && app.attached.contains_key("b"));
}

#[test]
fn each_pane_view_and_the_document_beside_come_back_after_a_restart() {
    let dir = scratch("restart");
    let doc = dir.0.join("plan.md");
    let mut app = on_screen();
    app.layout.restored = true;
    let left = app.focus;
    let _ = app.update(Message::Run(Action::Commits));
    let _ = app.update(Message::Run(Action::SplitBeside));
    let right = app.focus;
    let _ = app.update(Message::Select("b".into()));
    let _ = app.update(Message::Run(Action::Changes));
    let _ = app.update(Message::PaneClicked(left));
    document_open(&mut app, "a", &doc);
    let _ = app.update(Message::PaneClicked(right));
    let file = window_file(app.profile.as_deref());
    super::writes_done();
    let kept = crate::local::WindowRecord::read(&file);
    let tokens = Tokens::bundled().expect("the bundled tokens load");
    let (mut again, _) = App::new(tokens, app.profile.clone(), Script::default());
    let fake = Arc::new(super::ui_tests::Fake::default());
    let (wake, _) = std::sync::mpsc::channel();
    again.handle = Some(Handle(fake, wake));
    again.link = Link::Up;
    again.snapshot.sessions = app.snapshot.sessions.clone();
    let _ = again.restore_layout();
    assert_eq!(again.panes.len(), 2, "{:?}", kept.panes);
    let focus = again.focus;
    let back = other(&again, focus);
    let review = View::Review(ReviewBase::Uncommitted);
    assert_eq!(again.pane_view(focus), Some(("b".into(), review)), "{:?}", kept.panes);
    assert_eq!(again.pane_view(back), Some(("a".into(), View::Commits)), "{:?}", kept.panes);
    assert_eq!(again.viewer_pane(), Some(back), "the document is back in its pane");
    let url = again.artifacts.viewer.as_ref().map(|v| v.label.url.clone());
    assert_eq!(url, Some(doc.to_string_lossy().into_owned()));
}
