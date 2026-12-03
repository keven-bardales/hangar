//! Readable links and the artifacts viewer, driven through iced's headless simulator: the
//! hover card and the Contexto panel name links by their titles, Ctrl+K finds an artifact by
//! its title, and an artifact opens inside Hangar formatted or as its source.

use super::artifacts::{Mode, Msg};
use super::ui_tests::{run, two_tabs, ui};
use super::*;
use hangar_proto::{LinkInfo, SessionDetail};
use iced_test::simulator;

const ARTIFACT: &str = "https://claude.ai/artifact/K6YXDWMR6PjCvyobRDixCE";
const PR: &str = "https://github.com/acme/web/pull/4021";

/// A scratch folder outside the worktree, removed on drop.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("hangar-next-ctx-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

/// Session `b` holds an artifact titled "LaPotra palettes" whose copy is `file`, and a PR.
fn with_links(app: &mut App, file: Option<&std::path::Path>) {
    app.local.sessions.insert(
        "b".into(),
        local::Extra { links: vec![ARTIFACT.into(), PR.into()], ..Default::default() },
    );
    let info = LinkInfo {
        url: hangar_core::session_links::parse(ARTIFACT).unwrap().canonical,
        title: Some("LaPotra palettes".into()),
        source: hangar_core::session_links::SOURCE_ARTIFACT.into(),
        copy: file.map(|f| f.to_string_lossy().into_owned()),
        ..LinkInfo::default()
    };
    let pr_title = LinkInfo {
        url: PR.into(),
        title: Some("Fix the order total".into()),
        ..LinkInfo::default()
    };
    app.details.insert(
        "b".into(),
        SessionDetail { session: "b".into(), links: vec![info, pr_title], ..Default::default() },
    );
}

fn peek(app: &mut App) {
    app.peek = Some(Peek {
        id: "b".into(),
        y: 100.0,
        open: true,
        reply: String::new(),
        sent: false,
        keys: false,
    });
}

#[test]
fn the_hover_card_names_an_artifact_by_its_title_never_by_its_id() {
    let (mut app, _) = two_tabs();
    with_links(&mut app, None);
    peek(&mut app);
    let mut ui = ui(&app);
    assert!(ui.find("LaPotra palettes").is_ok(), "the artifact's title");
    assert!(ui.find("#4021 · Fix the order total").is_ok(), "the PR with its title");
    assert!(ui.find("artifact k6yxdwmr").is_err(), "no bare id");
}

#[test]
fn the_contexto_panel_lists_artifacts_apart_and_no_link_shows_its_url() {
    let (mut app, _) = two_tabs();
    with_links(&mut app, None);
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = Some("b".into());
    }
    app.context_open = true;
    let mut ui = ui(&app);
    assert!(ui.find("Artifacts").is_ok());
    assert!(ui.find("LaPotra palettes").is_ok());
    assert!(ui.find("claude.ai").is_ok(), "where it lives, under its name");
    assert!(ui.find(ARTIFACT).is_err(), "no button reads as the whole URL");
}

#[test]
fn clicking_an_artifact_opens_the_viewer_and_markdown_draws_formatted_or_as_code() {
    let dir = scratch("md");
    let file = dir.0.join("notas.md");
    std::fs::write(&file, "# Paletas de LaPotra\n\nUn párrafo.\n").unwrap();
    let (mut app, _) = two_tabs();
    with_links(&mut app, Some(&file));
    peek(&mut app);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        let _ = ui.click("LaPotra palettes");
        ui.into_messages().collect()
    };
    assert!(
        messages.iter().any(|m| matches!(m, Message::Artifact(Msg::OpenLink { .. }))),
        "the chip asks for the viewer, not the browser"
    );
    run(&mut app, messages);
    // The read runs as a task; the test reads the file the same way.
    let text = std::fs::read_to_string(&file).unwrap();
    let url = app.artifacts.viewer.as_ref().map(|v| v.label.url.clone()).unwrap();
    let _ = app.update(Message::Artifact(Msg::Loaded(url, Ok(text))));
    let viewer = app.artifacts.viewer.as_ref().unwrap();
    assert_eq!(viewer.mode, Mode::Formatted, "Markdown starts formatted");
    {
        let mut ui = ui(&app);
        // Drawn as rich text by the chat's renderer, which the simulator does not search.
        assert!(matches!(viewer.blocks.first(), Some(hangar_chat::md::Block::Heading { .. })));
        assert!(ui.find("# Paletas de LaPotra").is_err(), "not its source");
        assert!(ui.find("Formateado").is_ok() && ui.find("Código").is_ok());
    }
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        let _ = ui.click("Código");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(app.artifacts.viewer.as_ref().unwrap().mode, Mode::Code);
    // The source is hangar-editor, read-only and coloured as Markdown: typing changes nothing.
    let source = |app: &App| {
        let viewer = app.artifacts.viewer.as_ref().unwrap();
        let editor = viewer.code.as_ref().expect("the source editor");
        (editor.buffer().text(), editor.lang(), editor.read_only())
    };
    let before = source(&app);
    assert_eq!((before.1, before.2), (hangar_editor::language::Lang::Markdown, true));
    let typed = hangar_editor::Message::Key {
        key: iced::keyboard::Key::Character("x".into()),
        physical: iced::keyboard::key::Physical::Unidentified(
            iced::keyboard::key::NativeCode::Unidentified,
        ),
        modifiers: iced::keyboard::Modifiers::empty(),
        text: Some("x".into()),
    };
    let _ = app.update(Message::Artifact(Msg::Code(typed)));
    assert_eq!(source(&app), before);
    // Esc closes it, and the next opening remembers "Código".
    let escape = Stroke { ctrl: false, alt: false, shift: false, key: KeyName::Escape };
    assert!(app.overlay_key(escape).is_some());
    assert!(app.artifacts.viewer.is_none());
    let _ =
        app.update(Message::Artifact(Msg::OpenLink { session: "b".into(), url: ARTIFACT.into() }));
    assert_eq!(app.artifacts.viewer.as_ref().unwrap().mode, Mode::Code);
}

#[test]
fn the_viewer_is_a_tab_of_its_pane_that_closes_with_its_cross_or_ctrl_w() {
    let dir = scratch("tab");
    let file = dir.0.join("pagina.html");
    std::fs::write(&file, "<h1>Hola</h1>\n").unwrap();
    let (mut app, _) = two_tabs();
    with_links(&mut app, Some(&file));
    let pane = app.focus;
    if let Some(slot) = app.panes.get_mut(pane) {
        slot.session = Some("b".into());
    }
    app.artifacts
        .modes
        .insert(hangar_core::session_links::parse(ARTIFACT).unwrap().canonical, Mode::Code);
    let _ =
        app.update(Message::Artifact(Msg::OpenLink { session: "b".into(), url: ARTIFACT.into() }));
    let text = std::fs::read_to_string(&file).unwrap();
    let url = app.artifacts.viewer.as_ref().map(|v| v.label.url.clone()).unwrap();
    let _ = app.update(Message::Artifact(Msg::Loaded(url, Ok(text))));
    assert_eq!(app.viewer_pane(), Some(pane), "its tab is in the pane it opened in");
    let lang = app.artifacts.viewer.as_ref().and_then(|v| v.code.as_ref()).map(|e| e.lang());
    assert_eq!(lang, Some(hangar_editor::language::Lang::Html), "HTML coloured as HTML");
    {
        let mut ui = ui(&app);
        assert!(ui.find("Formateado").is_ok() && ui.find("Código").is_ok(), "the switch stays");
        assert!(ui.find("Cerrar (Ctrl+W)").is_err(), "the cross's tip shows only on hover");
    }
    // A terminal's tab puts the terminal in front and keeps the viewer's tab.
    let _ = app.update(Message::Artifact(Msg::Leave("b".into())));
    assert!(app.artifacts.viewer.is_some() && !app.artifacts.shown);
    assert!(ui(&app).find("Formateado").is_err(), "the terminal is in front");
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        let _ = ui.click("LaPotra palettes");
        ui.into_messages().collect()
    };
    let released = |m: &Message| matches!(m, Message::Views(super::panes::Msg::ReleaseDocument));
    assert!(messages.iter().any(released), "a click on its tab: {messages:?}");
    run(&mut app, messages);
    assert!(app.artifacts.shown);
    // Ctrl+W closes the tab on screen: the viewer, not the session.
    let _ = app.update(Message::Run(Action::CloseTab));
    assert!(app.artifacts.viewer.is_none());
    assert!(app.closing.is_none(), "the session was not asked to close");
    // Its "×" closes it too.
    let _ =
        app.update(Message::Artifact(Msg::OpenLink { session: "b".into(), url: ARTIFACT.into() }));
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(iced::widget::Id::new(super::artifacts::TAB_CLOSE)).expect("the tab's ×");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(app.artifacts.viewer.is_none(), "the cross closed it");
}

#[test]
fn an_artifact_whose_file_is_gone_shows_its_claude_ai_page_and_offers_claude_ai() {
    let (mut app, _) = two_tabs();
    with_links(&mut app, None);
    let _ =
        app.update(Message::Artifact(Msg::OpenLink { session: "b".into(), url: ARTIFACT.into() }));
    let mut ui = ui(&app);
    assert!(ui.find(super::artifacts::GONE).is_err(), "the page itself, not a note");
    assert!(ui.find(super::artifacts::SIGN_IN).is_ok());
    assert!(ui.find("Abrir en claude.ai").is_ok());
    assert!(ui.find("Código").is_err(), "nothing to show as source");
}

#[test]
fn a_link_that_is_not_an_artifact_still_opens_in_the_browser() {
    let (mut app, _) = two_tabs();
    with_links(&mut app, None);
    let task = app.update(Message::Artifact(Msg::OpenLink { session: "b".into(), url: PR.into() }));
    assert!(app.artifacts.viewer.is_none());
    drop(task);
}

#[test]
fn the_keyboard_list_opens_a_hover_card_and_its_number_keys_open_its_links() {
    let (mut app, _) = two_tabs();
    with_links(&mut app, None);
    let ids = cards::ids(&app.sidebar_model());
    let at = ids.iter().position(|i| i == "b").unwrap();
    let key = |c: char| Stroke { ctrl: false, alt: false, shift: false, key: KeyName::Char(c) };
    let _ = app.list_key(ListMode { at, g: false }, key('h'));
    assert!(app.peek.as_ref().is_some_and(|p| p.open && p.id == "b"), "h opens the card");
    let mode = app.list.take().expect("the list keeps the keyboard");
    let _ = app.list_key(mode, key('1'));
    let viewer = app.artifacts.viewer.as_ref().expect("1 opens the first link, the artifact");
    assert_eq!(viewer.label.name, "LaPotra palettes");
}

#[test]
fn ctrl_k_finds_an_artifact_by_its_title() {
    let (mut app, _) = two_tabs();
    with_links(&mut app, None);
    let found = app.palette_results("palettes");
    let (item, _) = found.first().expect("a result");
    assert_eq!(item.title, "LaPotra palettes");
    assert!(matches!(quick::pick(&item.key), Some(Pick::Artifact(s, _)) if s == "b"));
    let _ = simulator::click; // the row is drawn by the palette's own tests
}

#[test]
fn an_artifact_link_in_the_chat_opens_the_viewer() {
    let (mut app, _) = two_tabs();
    with_links(&mut app, None);
    let link = ARTIFACT.to_string();
    let _ = app.update(Message::Chat(super::chat::ChatMsg::Link("b".into(), link)));
    let viewer = app.artifacts.viewer.as_ref().expect("the viewer opens, not the browser");
    assert_eq!(viewer.label.name, "LaPotra palettes");
}

#[test]
fn ctrl_k_opened_over_the_artifact_viewer_takes_the_clicks() {
    let (mut app, _) = two_tabs();
    with_links(&mut app, None);
    let _ =
        app.update(Message::Artifact(Msg::OpenLink { session: "b".into(), url: ARTIFACT.into() }));
    assert!(app.artifacts.viewer.is_some());
    app.overlay = Overlay::Palette { needle: "tarea".into(), at: 0, actions: None };
    // Only the box names the sessions: no list beside it, no tabs behind it.
    app.sidebar = false;
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = None;
    }
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        let _ = ui.click("tarea b");
        ui.into_messages().collect()
    };
    assert!(
        messages.iter().any(|m| matches!(m, Message::PaletteChoose(_) | Message::PaletteDo(_))),
        "the box drawn over the viewer answers the click: {messages:?}"
    );
}
