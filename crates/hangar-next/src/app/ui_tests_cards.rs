//! The card's PR pill, server chip and Estado line, the bell's unread mark, and the
//! right-click menu of a link (`docs/context-ui.md`, N5-N7 and N13).

use super::artifacts::{LinkAction, Msg};
use super::ui_tests::{run, two_tabs, ui};
use super::*;
use hangar_core::notify::Notification;
use hangar_proto::{LinkInfo, SessionDetail};

const PR: &str = "https://github.com/acme/web/pull/4021";
const ROUTE: &str = "http://run-51.app.runway.localhost:1355";

fn pr() -> cards::Pr {
    cards::Pr {
        number: 4021,
        state: "open".into(),
        label: "abierto".into(),
        url: PR.into(),
        failed: vec!["test".into(), "lint".into()],
    }
}

#[test]
fn the_pr_pill_names_the_pr_its_failed_checks_and_what_a_click_does() {
    let tip = super::sidebar::pr_tip(&pr(), Some(false), Some("Fix the order total"));
    assert!(tip.starts_with("#4021 · Fix the order total"), "{tip}");
    assert!(tip.contains("CI falló"), "{tip}");
    assert!(tip.contains("Falló: test, lint"), "{tip}");
    assert!(tip.ends_with("Clic: abrir en el navegador"), "{tip}");
    let passed = super::sidebar::pr_tip(&pr(), Some(true), None);
    assert!(passed.starts_with("PR #4021 abierto · CI pasó"), "{passed}");
    assert!(!passed.contains("Falló"), "only a failed CI names its checks");
}

/// Session `a` runs a server and is linked to a PR.
fn with_server(app: &mut App) {
    let route = hangar_core::portless::Route {
        name: "run-51.app.runway".into(),
        url: ROUTE.into(),
        port: 4100,
        alive: true,
    };
    app.local
        .sessions
        .insert("a".into(), local::Extra { links: vec![PR.into()], ..Default::default() });
    let title = LinkInfo {
        url: PR.into(),
        title: Some("Fix the order total".into()),
        ..LinkInfo::default()
    };
    app.details.insert(
        "a".into(),
        SessionDetail {
            session: "a".into(),
            servers: vec![route],
            links: vec![title],
            ..Default::default()
        },
    );
}

#[test]
fn clicking_the_server_chip_opens_its_route() {
    let (mut app, _) = two_tabs();
    with_server(&mut app);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        let _ = ui.click("run-51.app.runway");
        ui.into_messages().collect()
    };
    assert!(
        messages.iter().any(|m| matches!(m, Message::OpenUrl(url) if url == ROUTE)),
        "the chip opens {ROUTE}"
    );
    let tip = super::sidebar::server_tip("run-51.app.runway", true, ROUTE);
    assert!(tip.contains(ROUTE) && tip.contains("contesta"), "{tip}");
}

#[test]
fn an_unread_notice_has_its_dot_and_a_read_one_does_not() {
    let (mut app, _) = two_tabs();
    let notice = |read: bool| Notification {
        pane: "a".into(),
        title: "tarea a".into(),
        project: "hangar".into(),
        state: hangar_core::status::State::Done,
        at_ms: 1,
        read,
    };
    app.inbox.push(notice(false));
    app.bell_open = true;
    assert!(ui(&app).find(super::dialogs::UNREAD_DOT).is_ok(), "unread is marked by a dot");
    app.inbox.mark_all_read();
    assert!(ui(&app).find(super::dialogs::UNREAD_DOT).is_err(), "a read entry has none");
}

#[test]
fn a_links_right_click_menu_opens_copies_the_link_or_its_key() {
    let (mut app, _) = two_tabs();
    with_server(&mut app);
    let _ = app.update(Message::Artifact(Msg::LinkMenu(Some(("a".into(), PR.into())))));
    {
        let mut ui = ui(&app);
        for entry in ["Abrir", "Abrir en el navegador", "Copiar enlace", "Copiar clave (#4021)"] {
            assert!(ui.find(entry).is_ok(), "{entry}");
        }
    }
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        let _ = ui.click("Abrir en el navegador");
        ui.into_messages().collect()
    };
    assert!(
        messages.iter().any(|m| matches!(m, Message::Artifact(Msg::LinkDo(LinkAction::Browser))))
    );
    run(&mut app, messages);
    assert!(app.artifacts.menu.is_none(), "a choice closes the menu");
    let _ = app.update(Message::Artifact(Msg::LinkMenu(Some(("a".into(), PR.into())))));
    let _ = app.update(Message::Artifact(Msg::LinkMenu(None)));
    assert!(app.artifacts.menu.is_none(), "a click outside closes it");
}
