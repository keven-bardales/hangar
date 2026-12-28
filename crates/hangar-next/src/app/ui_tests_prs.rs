//! The Pull requests tab: every pull request of the session's task.

use super::header_menu::{Group, button_id};
use super::panes::View;
use super::task_prs::{PrsMsg, StateFilter};
use super::ui_tests::{run, two_tabs, ui};
use super::*;
use crate::keymap::Action;
use crate::local;
use hangar_core::pr::{Checks, PrStatus};
use hangar_proto::{LinkInfo, SessionDetail};

const BRANCH_PR: &str = "https://github.com/acme/api/pull/12";
const NAMED_PR: &str = "https://github.com/acme/web/pull/40";

/// Session `a` has a branch with PR #12 open; its worktree's other tab `b` named PR #40.
pub(super) fn with_prs(app: &mut App) {
    // Two tabs of one worktree on a branch of its own: one task.
    for session in &mut app.snapshot.sessions {
        session.branch = "feat/refunds".into();
    }
    let pr = PrStatus {
        number: 12,
        state: "open".into(),
        url: BRANCH_PR.into(),
        title: "Add the refund endpoint".into(),
        checks: Checks { passing: 4, failing: 1, ..Checks::default() },
        review: Some("approved".into()),
    };
    app.details.insert(
        "a".into(),
        SessionDetail { session: "a".into(), pr: Some(pr), ..Default::default() },
    );
    app.local
        .sessions
        .insert("b".into(), local::Extra { links: vec![NAMED_PR.into()], ..Default::default() });
    let named = LinkInfo {
        url: NAMED_PR.into(),
        title: Some("Show the refund button".into()),
        state: Some("merged".into()),
        said: true,
        pr: Some(hangar_core::session_links::PrFacts {
            author: "alex".into(),
            head: "feat/refund-button".into(),
            base: "main".into(),
            additions: 120,
            deletions: 8,
            files: 5,
            ..Default::default()
        }),
        ..LinkInfo::default()
    };
    app.details.insert(
        "b".into(),
        SessionDetail { session: "b".into(), links: vec![named], ..Default::default() },
    );
    app.models.clear();
}

fn open_list(app: &mut App) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.click(button_id("a", Group::Prs)).expect("the header's pull requests button");
        ui.into_messages().collect()
    };
    run(app, messages);
}

#[test]
fn the_header_button_opens_a_tab_with_every_pull_request_of_the_task_grouped() {
    let (mut app, _) = two_tabs();
    with_prs(&mut app);
    assert!(ui(&app).find("2").is_ok(), "the button counts them");
    open_list(&mut app);
    assert_eq!(app.view_of("a"), View::PullRequests);
    assert!(app.view_tabs("a").contains(&View::PullRequests), "a tab of the pane");
    let mut ui = ui(&app);
    for said in [
        "Esta tarea · 2",
        "Todas las sesiones · 2",
        "De la rama de esta sesión",
        "acme/api #12",
        "Add the refund endpoint",
        "abierto",
        "1 check falla · aprobado",
        "De otras sesiones de la tarea",
        "acme/web #40",
        "Show the refund button",
        "integrado",
        "por @alex · feat/refund-button → main · +120 −8 en 5 archivos",
        "nombrado en «tarea b»",
        "Ver cambios",
    ] {
        assert!(ui.find(said).is_ok(), "{said:?} is in the tab");
    }
}

#[test]
fn every_session_s_pull_requests_show_by_repository_and_the_filters_narrow_them() {
    let (mut app, _) = two_tabs();
    with_prs(&mut app);
    on_screen_a(&mut app);
    let _ = app.update(Message::Run(Action::AllPrs));
    assert_eq!(app.view_of("a"), View::PullRequests);
    assert!(app.prs_filter.all);
    {
        let mut ui = ui(&app);
        assert!(ui.find("acme/api").is_ok() && ui.find("acme/web").is_ok(), "one panel each");
        assert!(ui.find("Sin integrar · 1").is_ok() && ui.find("Integrados · 1").is_ok());
    }
    let _ = app.update(Message::Prs(PrsMsg::State(StateFilter::Merged)));
    {
        let mut ui = ui(&app);
        assert!(ui.find("Show the refund button").is_ok());
        assert!(ui.find("Add the refund endpoint").is_err(), "an open one is filtered out");
    }
    let _ = app.update(Message::Prs(PrsMsg::State(StateFilter::Any)));
    let _ = app.update(Message::Prs(PrsMsg::Query("alex".into())));
    {
        let mut ui = ui(&app);
        assert!(ui.find("Show the refund button").is_ok(), "found by its author");
        assert!(ui.find("Add the refund endpoint").is_err());
    }
    // The header's button goes back to the task.
    open_list(&mut app);
    assert!(!app.prs_filter.all);
}

fn on_screen_a(app: &mut App) {
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = Some("a".into());
    }
}

#[test]
fn a_pull_request_opens_in_the_browser_and_its_branch_in_hangar() {
    let (mut app, _) = two_tabs();
    with_prs(&mut app);
    open_list(&mut app);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Show the refund button").expect("its card");
        ui.into_messages().collect()
    };
    let opens = messages.iter().any(|m| matches!(m, Message::OpenUrl(u) if u == NAMED_PR));
    assert!(opens, "{messages:?}");
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Ver cambios").expect("the branch PR's button");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(app.ides.on("a"), "the branch's diff opens in the code view");
}

#[test]
fn with_none_the_tab_says_where_they_come_from() {
    let (mut app, _) = two_tabs();
    open_list(&mut app);
    assert!(
        ui(&app)
            .find(|c: iced_test::selector::Candidate<'_>| match c {
                iced_test::selector::Candidate::Text { content, .. }
                    if content.starts_with("Ninguno todavía") =>
                    Some(()),
                _ => None,
            })
            .is_ok()
    );
}

#[test]
fn a_pasted_pull_request_says_which_session_has_it_as_its_branch_and_which_only_named_it() {
    let (mut app, _) = two_tabs();
    with_prs(&mut app);
    app.local
        .sessions
        .insert("b".into(), local::Extra { links: vec![BRANCH_PR.into()], ..Default::default() });
    app.models.clear();
    let results = app.palette_search(BRANCH_PR);
    let said: Vec<(String, String)> =
        results.iter().filter_map(|(item, link)| Some((item.key.clone(), link.clone()?))).collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(said[0].0, "s:a", "the session whose branch it is comes first");
    assert!(said[0].1.starts_with("PR de su rama: "), "{said:?}");
    assert!(said[1].1.starts_with("nombrado en su conversación: "), "{said:?}");
}

#[test]
fn a_pasted_pull_request_names_the_session_that_opened_it() {
    let (mut app, _) = two_tabs();
    with_prs(&mut app);
    // `b` opened #40 from another repository's checkout.
    if let Some(detail) = app.details.get_mut("b") {
        detail.links[0].created = true;
    }
    app.local
        .sessions
        .insert("a".into(), local::Extra { links: vec![NAMED_PR.into()], ..Default::default() });
    app.models.clear();
    let said: Vec<(String, String)> = app
        .palette_search(NAMED_PR)
        .iter()
        .filter_map(|(item, link)| Some((item.key.clone(), link.clone()?)))
        .collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(said[0].0, "s:b", "{said:?}");
    assert!(said[0].1.starts_with("abierto aquí: "), "{said:?}");
    assert!(said[1].1.starts_with("nombrado en su conversación: "), "{said:?}");
    let listed = app.task_prs_of("a");
    let forty = listed.iter().find(|pr| pr.number == 40).expect("#40 in a's list");
    assert_eq!(forty.origin, hangar_core::task_prs::Origin::Created { session: "b".into() });
}

#[test]
fn the_end_of_the_conversation_shows_the_captures_and_the_pull_request() {
    use super::chat::ChatMsg;
    use super::chat_work::Work;
    use super::ui_tests_chat::{answered, chatting, said};

    let (mut app, scratch) = chatting(&[said("arreglá el pago"), answered("Listo.")]);
    with_prs(&mut app);
    assert!(ui(&app).find("Pull request 12 · abierto").is_err(), "nothing before it is read");
    let work = Work {
        pictures: vec![scratch.0.join("despues.png"), scratch.0.join("antes.png")],
        videos: vec![scratch.0.join("demo.mp4")],
        changed: (4, 214, 38),
        ..Work::default()
    };
    run(&mut app, vec![Message::Chat(ChatMsg::WorkRead("a".into(), Box::new(work)))]);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        for said in [
            "2 capturas y 1 video",
            "despues.png",
            "Pull request 12 · abierto",
            "Add the refund endpoint",
            "+214",
            "−38",
        ] {
            assert!(ui.find(said).is_ok(), "{said:?} is at the end");
        }
        ui.click("2 capturas y 1 video").expect("the card is a button");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(app.chats["a"].gallery.len(), 2, "the viewer walks through the pictures");
}

/// `HANGAR_SHOTS=<folder> cargo test -p hangar-next work_shot -- --ignored`.
#[test]
#[ignore = "writes a picture when HANGAR_SHOTS names a folder"]
fn work_shot() {
    use super::chat::ChatMsg;
    use super::chat_work::Work;
    use super::ui_tests_chat::{answered, chatting, said};

    let Ok(folder) = std::env::var("HANGAR_SHOTS") else { return };
    let folder = PathBuf::from(folder);
    let (mut app, _scratch) = chatting(&[
        said("arreglá el pago de los carritos grandes"),
        answered("Listo. El límite pasó a **10 segundos** y las pruebas pasan."),
    ]);
    with_prs(&mut app);
    let picture = folder.join("capture.png");
    let work = Work {
        shot: super::chat_work::small(&picture),
        pictures: vec![picture.clone(), picture.clone(), picture],
        videos: vec!["demo.mp4".into()],
        changed: (4, 214, 38),
        ..Work::default()
    };
    run(&mut app, vec![Message::Chat(ChatMsg::WorkRead("a".into(), Box::new(work)))]);
    super::ui_tests_snapshots::save(&app, &folder, "work");
}
