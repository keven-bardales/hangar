//! Every way to the artifacts and documents of a session, driven through iced's headless
//! simulator: the Artifacts tab (activity bar, header, Ctrl+. a, Ctrl+K), its empty state, the
//! conversation's right rail, a Markdown link in the chat, and the code view's "Vista previa".

use super::artifacts::{EMPTY, EMPTY_HOW, MADE, Mode, Msg, NAMED, Placement};
use super::panes::View;
use super::ui_tests::{press, run, two_tabs, ui};
use super::*;
use hangar_core::session_links::{SOURCE_ARTIFACT, SOURCE_FILE, parse};
use hangar_proto::{LinkInfo, SessionDetail};

const ARTIFACT: &str = "https://claude.ai/artifact/K6YXDWMR6PjCvyobRDixCE";

/// A scratch folder outside the worktree, removed on drop.
pub(super) struct Scratch(pub PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn scratch(name: &str) -> Scratch {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("hangar-next-docs-{name}-{pid}-{n}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

/// Session `id` published "LaPotra palettes" and wrote `plan` (titled "Delivery plan").
pub(super) fn with_documents(app: &mut App, id: &str, plan: &std::path::Path) {
    app.local
        .sessions
        .insert(id.into(), local::Extra { links: vec![ARTIFACT.into()], ..Default::default() });
    let named = plan.to_string_lossy().into_owned();
    let links = vec![
        LinkInfo {
            url: parse(ARTIFACT).unwrap().canonical,
            title: Some("LaPotra palettes".into()),
            source: SOURCE_ARTIFACT.into(),
            ..LinkInfo::default()
        },
        LinkInfo {
            url: named.clone(),
            path: Some(named),
            title: Some("Delivery plan".into()),
            source: SOURCE_FILE.into(),
            ..LinkInfo::default()
        },
    ];
    app.details
        .insert(id.into(), SessionDetail { session: id.into(), links, ..Default::default() });
}

fn on_screen(app: &mut App, id: &str) {
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = Some(id.into());
    }
}

fn click(app: &mut App, words: &str) {
    let messages = clicked(app, words);
    run(app, messages);
}

fn clicked(app: &App, words: &str) -> Vec<Message> {
    let mut ui = ui(app);
    let _ = ui.click(words);
    ui.into_messages().collect()
}

#[test]
fn the_artifacts_tab_lists_artifacts_and_documents_and_a_row_opens_the_viewer() {
    let dir = scratch("tab");
    let plan = dir.0.join("plan.md");
    std::fs::write(&plan, "# Delivery plan\n\nFirst step.\n").unwrap();
    let (mut app, _) = two_tabs();
    with_documents(&mut app, "b", &plan);
    on_screen(&mut app, "b");
    let _ = app.update(Message::Run(Action::Artifacts));
    assert_eq!(app.view_of("b"), View::Artifacts);
    assert!(app.view_tabs("b").contains(&View::Artifacts), "a tab of the pane");
    {
        let mut ui = ui(&app);
        assert!(ui.find("Artifacts y documentos").is_ok());
        assert!(ui.find("2 en esta sesión").is_ok());
        assert!(ui.find("LaPotra palettes").is_ok() && ui.find("Delivery plan").is_ok());
        assert!(ui.find("Documentos").is_ok(), "documents apart from artifacts");
        assert!(ui.find(NAMED).is_ok() && ui.find(MADE).is_err(), "only named here");
    }
    // Published by this session: its own section.
    if let Some(detail) = app.details.get_mut("b") {
        detail.links[0].created = true;
    }
    app.models.clear();
    {
        let mut ui = ui(&app);
        assert!(ui.find(MADE).is_ok() && ui.find(NAMED).is_err(), "published here");
    }
    click(&mut app, "Delivery plan");
    let viewer = app.artifacts.viewer.as_ref().expect("the row opens the viewer");
    assert!(viewer.local);
    assert_eq!(viewer.label.name, "Delivery plan");
    assert_eq!(viewer.mode, Mode::Formatted, "Markdown opens formatted");
    let url = viewer.label.url.clone();
    let _ = app.update(Message::Artifact(Msg::Loaded(url, Ok("# Delivery plan\n".into()))));
    {
        let mut ui = ui(&app);
        assert!(ui.find("Formateado").is_ok() && ui.find("Código").is_ok());
        assert!(ui.find("Abrir en el editor").is_ok(), "its source opens in the code view");
        assert!(ui.find("Abrir en claude.ai").is_err(), "a local file is not on claude.ai");
    }
    click(&mut app, "Código");
    assert_eq!(app.artifacts.viewer.as_ref().unwrap().mode, Mode::Code);
}

#[test]
fn a_session_with_nothing_says_how_artifacts_appear() {
    let (mut app, _) = two_tabs();
    on_screen(&mut app, "b");
    let _ = app.update(Message::Run(Action::Artifacts));
    let mut ui = ui(&app);
    assert!(ui.find(EMPTY).is_ok());
    assert!(ui.find(EMPTY_HOW).is_ok());
}

#[test]
fn the_leader_key_and_the_header_button_reach_the_artifacts_tab() {
    assert!(
        crate::keymap::LEADER.iter().any(|e| e.key == 'a' && e.label == "artifacts"),
        "Ctrl+. a"
    );
    let (mut app, _) = two_tabs();
    on_screen(&mut app, "b");
    // The header's and the activity bar's buttons send this action; Ctrl+. a too.
    let _ = app.update(Message::Run(Action::Artifacts));
    assert_eq!(app.view_of("b"), View::Artifacts);
    // Closing its tab goes back to the terminal.
    let _ = app.update(Message::Views(super::panes::Msg::Close("b".into(), View::Artifacts)));
    assert_eq!(app.view_of("b"), View::Terminal);
}

#[test]
fn ctrl_k_offers_the_artifacts_of_this_session_and_each_document_by_title() {
    let dir = scratch("ctrlk");
    let plan = dir.0.join("plan.md");
    std::fs::write(&plan, "# Delivery plan\n").unwrap();
    let (mut app, _) = two_tabs();
    with_documents(&mut app, "b", &plan);
    on_screen(&mut app, "b");
    let found = app.palette_results("artifacts de esta");
    let (item, _) = found.first().expect("the action");
    assert_eq!(item.title, "Artifacts de esta sesión");
    assert_eq!(quick::pick(&item.key), Some(quick::Pick::Action(Some(Action::Artifacts))));
    let found = app.palette_results("delivery plan");
    let (item, _) = found.first().expect("the document");
    assert_eq!(item.title, "Delivery plan");
    let pick = quick::pick(&item.key);
    assert!(matches!(&pick, Some(quick::Pick::Document(s, _)) if s == "b"), "{pick:?}");
    app.overlay = Overlay::Palette { needle: "delivery plan".into(), at: 0, actions: None };
    {
        let mut ui = ui(&app);
        assert!(ui.find("documento").is_ok(), "the row says it is a document");
    }
    let _ = app.update(Message::PaletteChoose(0));
    let viewer = app.artifacts.viewer.as_ref().expect("Enter opens the document");
    assert_eq!(viewer.label.name, "Delivery plan");
}

#[test]
fn the_conversation_rail_lists_the_artifacts_and_opens_them() {
    let dir = scratch("rail");
    let plan = dir.0.join("plan.md");
    std::fs::write(&plan, "# Delivery plan\n").unwrap();
    let lines = vec![super::ui_tests_chat::said("hola"), super::ui_tests_chat::answered("Listo.")];
    let (mut app, _scratch) = super::ui_tests_chat::chatting(&lines);
    with_documents(&mut app, "a", &plan);
    let messages = {
        let mut ui = super::ui_tests_chat::sized(&app, 1920.0, 1080.0);
        assert!(ui.find("En esta conversación").is_ok());
        assert!(ui.find("Artifacts").is_ok(), "its own section");
        assert!(ui.find("Ver todos en su pestaña").is_ok());
        let _ = ui.click("LaPotra palettes");
        ui.into_messages().collect::<Vec<_>>()
    };
    run(&mut app, messages);
    let viewer = app.artifacts.viewer.as_ref().expect("the rail opens the viewer");
    assert_eq!(viewer.label.name, "LaPotra palettes");
    let all = Message::Artifact(Msg::ShowAll("a".into()));
    let _ = app.update(all);
    assert_eq!(app.view_of("a"), View::Artifacts);
    assert!(!app.artifacts.shown, "the list is in front, the viewer behind its tab");
}

#[test]
fn a_markdown_link_in_the_chat_opens_formatted_and_other_files_open_in_the_code_view() {
    let dir = scratch("chatlink");
    let plan = dir.0.join("notes.md");
    std::fs::write(&plan, "# Notes\n").unwrap();
    let (mut app, _) = two_tabs();
    let open = super::chat::ChatMsg::OpenAt("b".into(), plan.clone(), None, None);
    let _ = app.update(Message::Chat(open));
    let viewer = app.artifacts.viewer.as_ref().expect("the viewer, not the editor");
    assert_eq!((viewer.label.name.as_str(), viewer.mode), ("notes.md", Mode::Formatted));
    let _ = app.update(Message::Artifact(Msg::Close));
    let at_line = super::chat::ChatMsg::OpenAt("b".into(), plan, Some(3), None);
    let _ = app.update(Message::Chat(at_line));
    assert!(app.artifacts.viewer.is_none(), "a file:line goes to the line, in the editor");
}

/// Session `a` has `README.md` open in its code view.
fn editing_markdown() -> (App, Scratch, PathBuf) {
    editing("# Hangar\n\nOne window for every agent.\n")
}

fn editing(text: &str) -> (App, Scratch, PathBuf) {
    let dir = scratch("preview");
    let file = dir.0.join("README.md");
    std::fs::write(&file, text).unwrap();
    let (mut app, _) = two_tabs();
    app.snapshot.sessions[0].folder = dir.0.clone();
    let _ = app.open_file(Some("a"), &file, Some(1), None, false);
    (app, dir, file)
}

#[test]
fn vista_previa_shows_the_open_markdown_formatted_beside_or_instead_of_the_source() {
    let (mut app, _dir, file) = editing_markdown();
    assert!(app.ides.on("a"));
    click(&mut app, "Vista previa");
    let preview = app.artifacts.previews.get("a").expect("the preview is on");
    assert_eq!((preview.path.as_path(), preview.placement), (file.as_path(), Placement::Beside));
    assert!(matches!(preview.blocks.first(), Some(hangar_chat::md::Block::Heading { .. })));
    {
        let mut ui = ui(&app);
        assert!(ui.find("Vista previa · README.md").is_ok());
        assert!(ui.find("Al lado").is_ok() && ui.find("En lugar del código").is_ok());
    }
    click(&mut app, "En lugar del código");
    assert_eq!(app.artifacts.previews["a"].placement, Placement::Instead);
    click(&mut app, "Cerrar");
    assert!(!app.artifacts.previews.contains_key("a"));
}

#[test]
fn ctrl_shift_v_toggles_the_preview_and_it_follows_unsaved_edits() {
    let (mut app, _dir, _file) = editing_markdown();
    let ctrl_shift = keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT;
    press(&mut app, keyboard::Key::Character("V".into()), None, ctrl_shift);
    let before = app.artifacts.previews.get("a").map(|p| p.blocks.len()).expect("Ctrl+Shift+V");
    // An edit the editor has not saved shows in the preview.
    if let Some(crate::ide::Tab::File(editor)) =
        app.ides.get_mut("a").and_then(|i| i.tabs.get_mut(0))
    {
        editor.type_text("## More\n\nText.\n\n");
    }
    let _ = app.update(Message::Ide("a".into(), crate::ide::Msg::Poll));
    let after = app.artifacts.previews["a"].blocks.len();
    assert!(after > before, "{before} blocks before the edit, {after} after");
    press(&mut app, keyboard::Key::Character("V".into()), None, ctrl_shift);
    assert!(!app.artifacts.previews.contains_key("a"), "the same keys close it");
}

fn picture(app: &App, folder: &std::path::Path, name: &str) {
    for renderer in ["wgpu", "tiny-skia"] {
        let _ = std::fs::remove_file(folder.join(format!("{name}-{renderer}.png")));
    }
    let snapshot = ui(app).snapshot(&app.theme()).expect("the view draws");
    snapshot.matches_image(folder.join(name)).expect("the picture is written");
}

#[test]
#[ignore = "writes pictures; run with HANGAR_SNAPSHOTS set"]
fn snapshots_of_the_artifacts_tab_and_the_markdown_preview() {
    let Some(folder) = std::env::var_os("HANGAR_SNAPSHOTS").map(PathBuf::from) else {
        return;
    };
    let folder = folder.join("artifacts");
    std::fs::create_dir_all(&folder).expect("the folder is made");
    let dir = scratch("snap");
    let plan = dir.0.join("plan.md");
    std::fs::write(&plan, "# Delivery plan\n").unwrap();
    let (mut app, _) = two_tabs();
    with_documents(&mut app, "b", &plan);
    on_screen(&mut app, "b");
    let _ = app.update(Message::Run(Action::Artifacts));
    picture(&app, &folder, "artifacts-tab");
    let text = "# Hangar\n\nOne window for **every agent**, with `hangard` keeping the \
terminals alive.\n\n## What it does\n\n- Lists every session\n- Shows the conversation\n\
- Opens the code\n\n```rust\nfn main() {}\n```\n";
    let (mut app, _dir, _file) = editing(text);
    let ctrl_shift = keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT;
    press(&mut app, keyboard::Key::Character("v".into()), None, ctrl_shift);
    picture(&app, &folder, "markdown-preview");
}

#[test]
fn an_artifact_row_says_what_it_is_about_under_its_title() {
    let dir = scratch("about");
    let plan = dir.0.join("plan.md");
    std::fs::write(&plan, "# Delivery plan\n").unwrap();
    let lines = vec![super::ui_tests_chat::said("hola"), super::ui_tests_chat::answered("Listo.")];
    let (mut app, _scratch) = super::ui_tests_chat::chatting(&lines);
    with_documents(&mut app, "a", &plan);
    let detail = app.details.get_mut("a").unwrap();
    detail.links[0].description = Some("Seis paletas para la marca de canchas".into());
    let mut ui = super::ui_tests_chat::sized(&app, 1920.0, 1080.0);
    assert!(ui.find("LaPotra palettes").is_ok());
    assert!(ui.find("Seis paletas para la marca de canchas").is_ok(), "the row's second line");
    assert!(ui.find("claude.ai").is_err(), "what it is about replaces where it lives");
}

#[test]
fn an_artifact_with_no_copy_opens_its_claude_ai_page_inside_hangar() {
    let (mut app, _) = two_tabs();
    let guide = "https://claude.ai/artifact/PWYpHXJTufHU44BDvHySQV";
    app.local
        .sessions
        .insert("b".into(), local::Extra { links: vec![guide.into()], ..Default::default() });
    let links = vec![LinkInfo {
        url: guide.into(),
        title: Some("FS-935 cómo probarlo".into()),
        source: SOURCE_ARTIFACT.into(),
        ..LinkInfo::default()
    }];
    app.details
        .insert("b".into(), SessionDetail { session: "b".into(), links, ..Default::default() });
    let _ = app.update(Message::Artifact(Msg::OpenLink { session: "b".into(), url: guide.into() }));
    let viewer = app.artifacts.viewer.as_ref().expect("the viewer opens");
    assert!(viewer.remote, "no copy: the claude.ai page");
    assert!(viewer.can_format());
    assert_eq!(viewer.mode, Mode::Formatted);
    let mut ui = ui(&app);
    assert!(ui.find("Formateado").is_ok());
    assert!(ui.find("Abrir en claude.ai").is_ok() && ui.find("Copiar enlace").is_ok());
    assert!(ui.find("Código").is_err(), "no source on this machine");
}

/// What the viewer said before the page showed inside it.
#[cfg(windows)]
const SEPARATE: &str = "Se abre la página de claude.ai en una ventana aparte (\"Formateado\" la trae otra vez). La primera vez iniciá sesión en claude.ai: esa ventana recuerda la sesión.";

#[test]
// The page shows inside the viewer only where the webview is embedded (`web::INSIDE`).
#[cfg(windows)]
fn the_claude_ai_page_shows_inside_the_viewer_and_its_own_window_only_on_request() {
    let (mut app, _) = two_tabs();
    let guide = "https://claude.ai/artifact/PWYpHXJTufHU44BDvHySQV";
    app.local
        .sessions
        .insert("b".into(), local::Extra { links: vec![guide.into()], ..Default::default() });
    let links = vec![LinkInfo {
        url: guide.into(),
        title: Some("FS-935 cómo probarlo".into()),
        source: SOURCE_ARTIFACT.into(),
        ..LinkInfo::default()
    }];
    app.details
        .insert("b".into(), SessionDetail { session: "b".into(), links, ..Default::default() });
    let _ = app.update(Message::Artifact(Msg::OpenLink { session: "b".into(), url: guide.into() }));
    let _ = app.update(Message::Artifact(Msg::Mode(Mode::Formatted)));
    {
        let mut ui = ui(&app);
        assert!(ui.find(SEPARATE).is_err(), "the page no longer goes to a window apart");
        assert!(ui.find(super::artifacts::GONE).is_err(), "the body is the page, not a note");
        assert!(ui.find("Abrir en ventana").is_ok(), "the window apart is one click away");
    }
    assert!(app.artifacts.launched.is_empty(), "\"Formateado\" opens no window apart");
    {
        let mut ui = ui(&app);
        let _ = ui.snapshot(&iced::Theme::Dark);
    }
    let placed = app.artifacts.web.placed().expect("the page's place was drawn");
    assert!(
        placed.width > 600.0 && placed.height > 400.0,
        "the page fills the viewer's body, not the loading line: {placed:?}"
    );
    assert_eq!(app.artifacts.web.frame(), (true, false), "the page's place is on screen");
    click(&mut app, "Abrir en ventana");
    let opened: Vec<_> = app.artifacts.launched.iter().map(|p| format!("{p:?}")).collect();
    assert_eq!(opened.len(), 1, "only the button opens hangar-view");
    assert!(opened[0].contains(guide), "the claude.ai page: {opened:?}");
    app.overlay = Overlay::Palette { needle: String::new(), at: 0, actions: None };
    drop(ui(&app));
    assert_eq!(app.artifacts.web.frame(), (true, true), "Ctrl+K over it hides the page");
    app.overlay = Overlay::None;
    let slide = hangar_core::present::Slide {
        title: Some("Resumen".into()),
        note: None,
        body: hangar_core::present::Body::Markdown("Todo pasa".into()),
    };
    let deck = hangar_core::present::Deck { title: "Demo".into(), slides: vec![slide] };
    let _ = app.present(None, deck, false, None);
    drop(ui(&app));
    assert!(app.artifacts.web.frame().1, "a presentation over it hides the page");
    let _ = app.update(Message::Present(super::present::PresentMsg::Close));
    drop(ui(&app));
    assert_eq!(app.artifacts.web.frame(), (true, false), "closing it brings the page back");
    let _ = app.update(Message::Artifact(Msg::Leave("b".into())));
    drop(ui(&app));
    assert!(!app.artifacts.web.frame().0, "another tab on screen hides the page");
}

#[test]
// The page shows inside the viewer only where the webview is embedded (`web::INSIDE`).
#[cfg(windows)]
fn a_copy_of_an_html_page_shows_inside_the_viewer_too() {
    let dir = scratch("html");
    let page = dir.0.join("index.html");
    std::fs::write(&page, "<title>Paletas</title><p>x</p>").unwrap();
    let (mut app, _) = two_tabs();
    let _ = app.open_document("b", &page);
    let url = app.artifacts.viewer.as_ref().unwrap().label.url.clone();
    let _ = app.update(Message::Artifact(Msg::Loaded(url, Ok("<p>x</p>".into()))));
    {
        let mut ui = ui(&app);
        assert!(ui.find("Abrir en ventana").is_ok() && ui.find("Código").is_ok());
    }
    assert!(app.artifacts.launched.is_empty());
    assert!(app.artifacts.web.frame().0, "the copy's page is drawn in the body");
    click(&mut app, "Código");
    drop(ui(&app));
    assert!(!app.artifacts.web.frame().0, "the source replaces the page");
    click(&mut app, "Abrir en ventana");
    assert_eq!(app.artifacts.launched, vec![super::artifacts::Page::File(page)]);
}

#[test]
fn an_artifact_with_a_copy_still_opens_its_copy() {
    let dir = scratch("copy");
    let page = dir.0.join("index.html");
    std::fs::write(&page, "<title>Paletas</title><p>x</p>").unwrap();
    let (mut app, _) = two_tabs();
    app.local
        .sessions
        .insert("b".into(), local::Extra { links: vec![ARTIFACT.into()], ..Default::default() });
    let links = vec![LinkInfo {
        url: parse(ARTIFACT).unwrap().canonical,
        title: Some("LaPotra palettes".into()),
        source: SOURCE_ARTIFACT.into(),
        copy: Some(page.to_string_lossy().into_owned()),
        ..LinkInfo::default()
    }];
    app.details
        .insert("b".into(), SessionDetail { session: "b".into(), links, ..Default::default() });
    let _ =
        app.update(Message::Artifact(Msg::OpenLink { session: "b".into(), url: ARTIFACT.into() }));
    let viewer = app.artifacts.viewer.as_ref().expect("the viewer opens");
    assert!(!viewer.remote);
    assert_eq!(viewer.file.as_deref(), Some(page.as_path()));
}

#[test]
fn an_artifact_row_shows_its_kind_when_it_was_published_and_what_it_is_about() {
    let dir = scratch("kind");
    let plan = dir.0.join("plan.md");
    std::fs::write(&plan, "# Delivery plan\n").unwrap();
    let (mut app, _) = two_tabs();
    with_documents(&mut app, "b", &plan);
    let artifact = &mut app.details.get_mut("b").unwrap().links[0];
    artifact.path = Some("/t/palettes.html".into());
    artifact.description = Some("Seis paletas para la marca de canchas".into());
    artifact.published = Some("2026-12-01T20:05:00Z".into());
    artifact.updated = Some("2026-12-01T20:05:00Z".into());
    on_screen(&mut app, "b");
    let _ = app.update(Message::Run(Action::Artifacts));
    let when = crate::chat::clock::turn_time("2026-12-01T20:05:00Z").unwrap();
    let mut ui = ui(&app);
    assert!(ui.find("LaPotra palettes").is_ok());
    assert!(ui.find("Página HTML").is_ok(), "its kind");
    assert!(ui.find("Seis paletas para la marca de canchas").is_ok(), "what it is about");
    assert!(ui.find(format!("publicada {when}")).is_ok(), "when");
}

#[test]
fn a_document_row_shows_its_heading_and_summary_instead_of_its_folder() {
    let dir = scratch("summary");
    let plan = dir.0.join("plan.md");
    std::fs::write(&plan, "# Delivery plan\n\nFirst step.\n").unwrap();
    let (mut app, _) = two_tabs();
    with_documents(&mut app, "b", &plan);
    app.details.get_mut("b").unwrap().links[1].description = Some("First step.".into());
    on_screen(&mut app, "b");
    let _ = app.update(Message::Run(Action::Artifacts));
    let mut ui = ui(&app);
    assert!(ui.find("Delivery plan").is_ok(), "its heading");
    assert!(ui.find("First step.").is_ok(), "its summary");
    assert!(ui.find("plan.md").is_ok(), "its file name");
    assert!(ui.find(dir.0.to_string_lossy().as_ref()).is_err(), "the folder only in the tooltip");
}

/// Session `b`, focused with its Contexto panel open, links `url` described by `info`.
fn context_with(app: &mut App, url: &str, info: LinkInfo) {
    app.local
        .sessions
        .insert("b".into(), local::Extra { links: vec![url.into()], ..Default::default() });
    app.details.insert(
        "b".into(),
        SessionDetail { session: "b".into(), links: vec![info], ..Default::default() },
    );
    on_screen(app, "b");
    app.context_open = true;
}

#[test]
fn a_pull_request_row_shows_its_title_state_and_checks() {
    let (mut app, _) = two_tabs();
    let pr = "https://github.com/acme/web/pull/4021";
    let info = LinkInfo {
        url: pr.into(),
        title: Some("Fix the order total".into()),
        source: hangar_core::session_links::SOURCE_GH.into(),
        state: Some("open".into()),
        checks: Some(hangar_proto::Checks {
            passing: 3,
            failing: 1,
            failed: vec!["e2e".into()],
            ..Default::default()
        }),
        ..LinkInfo::default()
    };
    context_with(&mut app, pr, info);
    let mut ui = ui(&app);
    assert!(ui.find("#4021 · Fix the order total").is_ok(), "its title");
    assert!(ui.find("abierto").is_ok(), "its state");
    assert!(ui.find("1 check falla").is_ok(), "its checks");
    assert!(ui.find("acme/web").is_ok(), "where it lives still shows");
}

#[test]
fn a_ticket_row_shows_its_key_title_and_status() {
    let (mut app, _) = two_tabs();
    let jira = "https://acme.atlassian.net/browse/FS-728";
    let info = LinkInfo {
        url: "FS-728".into(),
        title: Some("Enviar correo de contacto".into()),
        source: hangar_core::session_links::SOURCE_TICKET.into(),
        state: Some("EN PRUEBAS".into()),
        ..LinkInfo::default()
    };
    context_with(&mut app, jira, info);
    let mut ui = ui(&app);
    assert!(ui.find("FS-728 · Enviar correo de contacto").is_ok(), "key and title");
    assert!(ui.find("En pruebas").is_ok(), "its status");
}

#[test]
// The page shows inside the viewer only where the webview is embedded (`web::INSIDE`).
#[cfg(windows)]
fn the_page_in_a_tab_is_never_hidden_between_two_frames() {
    let (mut app, _) = two_tabs();
    let guide = "https://claude.ai/artifact/PWYpHXJTufHU44BDvHySQV";
    app.local
        .sessions
        .insert("b".into(), local::Extra { links: vec![guide.into()], ..Default::default() });
    let _ = app.update(Message::Artifact(Msg::OpenLink { session: "b".into(), url: guide.into() }));
    let _ = app.update(Message::Artifact(Msg::Mode(Mode::Formatted)));
    assert!(app.viewer_pane().is_some(), "the viewer is in its tab, laid out by the pane");
    for _ in 0..3 {
        let mut ui = ui(&app);
        let _ = ui.snapshot(&iced::Theme::Dark);
    }
    let decisions = app.artifacts.web.decisions.borrow().clone();
    let first_shown = decisions.iter().position(|d| *d).expect("the page showed");
    assert!(
        decisions[first_shown..].iter().all(|d| *d),
        "once on screen it stays, or it flickers: {decisions:?}"
    );
}

#[test]
fn ctrl_b_from_the_artifact_page_toggles_the_session_list() {
    let (mut app, _) = super::ui_tests::two_tabs();
    let shown = app.sidebar;
    let _ = app.update(Message::PageKey(crate::keymap::Action::ToggleSidebar));
    assert_eq!(app.sidebar, !shown, "the page handed Ctrl+B back to the window");
}
