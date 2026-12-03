//! What `hangar open`, `hangar diff` and `hangar shot --view` ask of the window, as hangard
//! forwards them: the session on screen with the file at its line, or with the view it names.

use super::ui_tests::app;
use super::*;
use crate::ide::Tab;
use hangar_core::control::Target;
use hangar_proto::code::ReviewBase;

/// A scratch worktree outside the repository, removed on drop.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Session `a` on screen and session `b` in the sidebar, both in a real worktree that holds
/// `src/lib.rs` with ten lines.
fn worktree(name: &str) -> (App, Scratch) {
    let dir = std::env::temp_dir().join(format!("hangar-next-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let text: String = (1..=10).map(|n| format!("fn f{n}() {{}}\n")).collect();
    std::fs::write(dir.join("src/lib.rs"), text).unwrap();
    let (mut app, _) = app();
    let session = |id: &str| SessionInfo {
        id: id.into(),
        name: format!("tarea {id}"),
        project: "hangar".into(),
        folder: dir.clone(),
        state: "done".into(),
        ..Default::default()
    };
    app.snapshot.sessions = vec![session("a"), session("b")];
    app.reorder(true);
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = Some("a".into());
    }
    (app, Scratch(dir))
}

fn ask(app: &mut App, caller: &str, action: UiAction) {
    let request = Request {
        id: format!("{caller}-{}", app.turns.waiting()),
        caller: Some(caller.into()),
        deadline_ms: u64::MAX,
        account: None,
        action,
    };
    let _ = app.apply(Event::Ui(request));
}

fn open(app: &mut App, session: &str, what: Target) {
    ask(app, "agent", UiAction::Open { session: session.into(), what });
}

#[test]
fn agents_take_turns_on_the_screen_and_the_users_click_wins() {
    let (mut app, _dir) = worktree("turns");
    ask(&mut app, "p1", UiAction::Show { session: "b".into() });
    assert_eq!(app.focused(), Some("b"), "the first agent gets the screen");
    ask(&mut app, "p2", UiAction::Show { session: "a".into() });
    assert_eq!(app.focused(), Some("b"), "the second waits while the first holds it");
    assert_eq!(app.turns.waiting(), 1);
    let _ = app.update(Message::Select("a".into()));
    assert_eq!(app.focused(), Some("a"), "the user's click never waits");
    ask(&mut app, "p1", UiAction::Show { session: "b".into() });
    assert_eq!(app.focused(), Some("a"), "and pushes every agent back");
}

#[test]
fn hangar_filter_and_view_save_change_the_sidebar_and_the_saved_views() {
    let (mut app, _dir) = worktree("filter");
    app.config = serde_json::from_str(
        r#"{"repos": [], "workspaces_dir": "/w", "command": "claude", "font": "Mono 12"}"#,
    )
    .ok();
    assert!(app.config.is_some(), "a config to save the view into");
    let record = hangar_core::config::ViewRecord {
        name: "solo hangar".into(),
        project: Some(PathBuf::from("/w/hangar")),
        unread: true,
        ..Default::default()
    };
    ask(&mut app, "p1", UiAction::Filter { record: record.clone() });
    assert_eq!(app.filters, crate::cards::filters_from(&record), "hangar filter");
    ask(&mut app, "p1", UiAction::Filter { record: Default::default() });
    assert_eq!(app.filters, crate::cards::filters_from(&Default::default()), "no option clears");
    ask(&mut app, "p1", UiAction::SaveView { record: record.clone() });
    assert!(
        app.config.iter().flat_map(|c| &c.views).any(|v| v.name == "solo hangar"),
        "hangar view --save"
    );
}

#[test]
fn hangar_filter_and_a_saved_view_apply_their_pull_request_filter() {
    let (mut app, _dir) = worktree("filter-pr");
    let record = hangar_core::config::ViewRecord {
        name: "fusionadas".into(),
        pr: "merged".into(),
        ..Default::default()
    };
    ask(&mut app, "p1", UiAction::Filter { record });
    assert_eq!(app.pr_filter, "merged", "hangar view fusionadas, hangar filter --pr merged");
    let ids = crate::cards::ids(&app.sidebar_model());
    assert!(ids.is_empty(), "no session has a merged pull request: {ids:?}");
    ask(&mut app, "p1", UiAction::Filter { record: Default::default() });
    assert_eq!(app.pr_filter, "", "no option clears it");
    assert_eq!(crate::cards::ids(&app.sidebar_model()).len(), 2);
}

#[test]
fn a_second_launch_raises_the_window_and_runs_its_options_there() {
    let (mut app, _dir) = worktree("raise");
    let args = vec!["--open".to_string(), "2".to_string()];
    ask(&mut app, "terminal", UiAction::Raise { args });
    assert_eq!(app.turns.waiting(), 0, "the user's own launch never waits its turn");
    let second = crate::cards::ids(&app.sidebar_model()).get(1).cloned();
    assert_eq!(app.focused(), second.as_deref(), "--open 2 opened the second card");
    ask(&mut app, "terminal", UiAction::Raise { args: vec!["--leader".into()] });
    assert!(app.guide, "--leader opened the leader's guide");
    ask(&mut app, "terminal", UiAction::Unknown);
    assert_eq!(app.focused(), second.as_deref(), "an unknown request changes nothing");
}

#[test]
fn hangar_open_shows_the_session_with_the_file_open_at_its_line() {
    let (mut app, dir) = worktree("open");
    let file = dir.0.join("src/lib.rs");
    open(&mut app, "b", Target::File { path: file.clone(), line: Some(7) });
    assert_eq!(app.focused(), Some("b"), "the session is on screen");
    assert!(app.ides.on("b"), "with its code view");
    let ide = app.ides.get("b").expect("the code view of b");
    match ide.tabs.get(ide.active) {
        Some(Tab::File(editor)) => {
            assert_eq!(editor.path(), Some(file.as_path()));
            let buffer = editor.buffer();
            let (line, _) = buffer.position(buffer.primary().head);
            assert_eq!(line, 6, "line 7, counted from 1");
        }
        _ => panic!("the active tab is not the file"),
    }
}

#[test]
fn hangar_diff_and_shot_views_open_the_view_they_name() {
    let (mut app, dir) = worktree("diff");
    open(&mut app, "b", Target::Changes);
    let active_review = |app: &App| {
        let ide = app.ides.get("b")?;
        match ide.tabs.get(ide.active) {
            Some(Tab::Review(review)) => Some(review.base.clone()),
            _ => None,
        }
    };
    assert_eq!(active_review(&app), Some(ReviewBase::Uncommitted), "hangar diff");
    open(&mut app, "b", Target::Diff { path: dir.0.join("src/lib.rs") });
    assert_eq!(active_review(&app), Some(ReviewBase::Uncommitted), "hangar diff <file>");
    open(&mut app, "b", Target::Branch);
    assert_eq!(active_review(&app), Some(ReviewBase::Branch), "hangar diff --branch");
    open(&mut app, "b", Target::Files);
    let ide = app.ides.get("b").expect("the code view of b");
    assert_eq!(ide.side, Some(crate::ide::Side::Explorer), "hangar shot --view files");
}
