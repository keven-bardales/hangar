//! `hangar present` as the window takes it: the presentation covers the window, the arrows and
//! the strip move through it, an agent adds slides while it is on screen, and Esc closes it.

use super::present::PresentMsg;
use super::ui_tests::{app, press, ui};
use super::*;
use hangar_core::present::{Body, Deck, Slide};
use iced::keyboard::{self, Key, key::Named};

fn slide(title: &str, body: Body) -> Slide {
    Slide { title: Some(title.into()), note: None, body }
}

fn markdown(title: &str, text: &str) -> Slide {
    slide(title, Body::Markdown(text.into()))
}

fn deck(slides: Vec<Slide>) -> Deck {
    Deck { title: "FS-810 · Evidencia".into(), slides }
}

fn ask(app: &mut App, action: UiAction) {
    let request = Request {
        id: format!("agent-{}", app.turns.waiting()),
        caller: Some("agent".into()),
        deadline_ms: u64::MAX,
        account: None,
        action,
    };
    let _ = app.apply(Event::Ui(request));
}

fn present(app: &mut App, slides: Vec<Slide>, add: bool, at: Option<usize>) {
    ask(app, UiAction::Present { deck: deck(slides), add, at });
}

fn shows(app: &App, said: &str) -> bool {
    ui(app).find(said).is_ok()
}

fn at(app: &App) -> Option<usize> {
    app.presentation.as_ref().map(|p| p.at)
}

fn named(app: &mut App, named: Named) {
    press(app, Key::Named(named), None, keyboard::Modifiers::default());
}

#[test]
fn a_presentation_covers_the_window_with_its_first_slide() {
    let (mut app, _) = app();
    present(
        &mut app,
        vec![markdown("Qué cambió", "La fecha de la línea"), markdown("Pruebas", "14 pasan")],
        false,
        None,
    );
    assert_eq!(at(&app), Some(0));
    for said in ["FS-810 · Evidencia", "Qué cambió", "1 de 2", "1. Qué cambió", "2. Pruebas"] {
        assert!(shows(&app, said), "{said} is on screen");
    }
}

#[test]
fn arrows_space_and_the_strip_move_through_it_and_esc_closes_it() {
    let (mut app, _) = app();
    let slides = vec![markdown("Uno", "a"), markdown("Dos", "b"), markdown("Tres", "c")];
    present(&mut app, slides, false, None);
    named(&mut app, Named::ArrowRight);
    assert_eq!(at(&app), Some(1), "→ goes on");
    press(&mut app, Key::Named(Named::Space), Some(" "), keyboard::Modifiers::default());
    assert_eq!(at(&app), Some(2), "Space goes on");
    named(&mut app, Named::ArrowRight);
    assert_eq!(at(&app), Some(2), "the last slide stays");
    named(&mut app, Named::ArrowLeft);
    assert_eq!(at(&app), Some(1), "← goes back");
    named(&mut app, Named::ArrowLeft);
    assert_eq!(at(&app), Some(0));
    named(&mut app, Named::ArrowLeft);
    assert_eq!(at(&app), Some(0), "the first slide stays");
    let _ = app.update(Message::Present(PresentMsg::Go(2)));
    assert!(shows(&app, "3 de 3"), "a click on the strip jumps there");
    named(&mut app, Named::Escape);
    assert!(app.presentation.is_none(), "Esc closes it");
}

#[test]
fn an_agent_adds_slides_live_and_the_new_one_comes_on_screen() {
    let (mut app, _) = app();
    present(&mut app, vec![markdown("Antes", "a")], false, None);
    present(&mut app, vec![markdown("Después", "b"), markdown("Notas", "c")], true, None);
    assert_eq!(app.presentation.as_ref().map(|p| p.slides.len()), Some(3));
    assert_eq!(at(&app), Some(1), "the first slide added is on screen");
    present(&mut app, Vec::new(), true, Some(0));
    assert_eq!(at(&app), Some(0), "--at alone moves the one on screen");
    present(&mut app, Vec::new(), true, Some(9));
    assert_eq!(at(&app), Some(0), "a slide it does not have changes nothing");
    present(&mut app, vec![markdown("Otra", "d")], false, None);
    assert_eq!(app.presentation.as_ref().map(|p| p.slides.len()), Some(1), "a new one replaces");
}

#[test]
fn pictures_components_and_links_draw_in_their_own_way() {
    let (mut app, _) = app();
    let picture = std::env::temp_dir().join("hangar-present-missing.png");
    let slides = vec![
        slide("Captura", Body::Image(picture.clone())),
        slide(
            "Estado",
            Body::Component(r#"{"type":"callout","tone":"ok","text":"Todo pasa"}"#.into()),
        ),
        slide("Fuera", Body::Url("https://example.com/report".into())),
    ];
    present(&mut app, slides, false, None);
    assert!(shows(&app, "Ampliar"), "a picture can be enlarged");
    let _ = app.update(Message::Present(PresentMsg::Picture(picture.clone(), None)));
    assert!(shows(&app, &format!("No pude leer {}", picture.display())));
    named(&mut app, Named::ArrowRight);
    assert!(shows(&app, "Todo pasa"), "the component draws, not its JSON");
    named(&mut app, Named::ArrowRight);
    assert!(shows(&app, "Abrir en el navegador"), "an address outside claude.ai opens apart");
}

#[test]
fn the_keys_stay_with_ctrl_k_while_it_is_open_over_the_presentation() {
    let (mut app, _) = app();
    present(&mut app, vec![markdown("Uno", "a"), markdown("Dos", "b")], false, None);
    app.overlay = Overlay::Palette { needle: String::new(), at: 0, actions: None };
    named(&mut app, Named::ArrowRight);
    assert_eq!(at(&app), Some(0), "the arrows belong to the palette");
}

/// Pictures of a presentation for eyeballing its look: a picture with its note, two pictures
/// side by side and a summary with a component. Ignored by default;
/// `HANGAR_SNAPSHOTS=<folder> cargo test -p hangar-next presentation_snapshots -- --ignored`.
#[test]
#[ignore = "writes pictures; run with HANGAR_SNAPSHOTS set"]
fn presentation_snapshots() {
    let Some(folder) = std::env::var_os("HANGAR_SNAPSHOTS").map(PathBuf::from) else {
        return;
    };
    let folder = folder.join("present");
    std::fs::create_dir_all(&folder).expect("the folder is made");
    let docs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
    let dark = docs.join("hangar-dark.png");
    let light = docs.join("hangar-light.png");
    let note = |text: &str, mut slide: Slide| {
        slide.note = Some(text.into());
        slide
    };
    let summary = "## Resultado de las pruebas\n\n```hangar\n{\"type\":\"stats\",\"items\":[\
        {\"label\":\"Pruebas\",\"value\":\"14 de 14\",\"tone\":\"ok\"},\
        {\"label\":\"Capturas\",\"value\":\"14\"},{\"label\":\"Video\",\"value\":\"2:31\"}]}\n```\n\n\
        Las 14 pruebas de la línea de tiempo pasan contra el servidor de pruebas.";
    let slides = vec![
        note(
            "El ticket nuevo aparece **primero** en la línea de tiempo, con su sitio.",
            slide("La pantalla con el cambio", Body::Image(dark.clone())),
        ),
        slide("Antes y después", Body::Grid(vec![light.clone(), dark.clone()])),
        slide("Resumen", Body::Markdown(summary.into())),
    ];
    let (mut app, _) = app();
    present(&mut app, slides, false, None);
    for path in [dark, light] {
        let handle = std::fs::read(&path).ok().map(iced::widget::image::Handle::from_bytes);
        let _ = app.update(Message::Present(PresentMsg::Picture(path, handle)));
    }
    for name in ["picture", "side-by-side", "summary"] {
        super::ui_tests_snapshots::save(&app, &folder, name);
        named(&mut app, Named::ArrowRight);
    }
}

#[test]
fn comment_opens_the_chat_beside_the_slides_with_the_slide_named_in_its_box() {
    let (mut app, _) = super::ui_tests::two_tabs();
    let deck = deck(vec![markdown("Resumen", "Todo pasa"), markdown("La pantalla", "Una captura")]);
    let _ = app.present(Some("a".into()), deck, false, None);
    let _ = app.update(Message::Present(PresentMsg::Go(1)));
    let _ = app.update(Message::Present(PresentMsg::Comment));
    assert_eq!(app.present_chat_of(), Some("a"), "the presenting session's chat is beside it");
    let draft = app.chats.get("a").map(|c| c.draft.text()).unwrap_or_default();
    assert_eq!(draft.trim_end(), "Diapositiva 2 «La pantalla»:", "the box names the slide");
    assert!(ui(&app).find("Ocultar chat").is_ok(), "a button hides it again");
    press(&mut app, Key::Character("c".into()), Some("c"), keyboard::Modifiers::empty());
    press(&mut app, Key::Named(Named::Space), Some(" "), keyboard::Modifiers::empty());
    let draft = app.chats.get("a").map(|c| c.draft.text()).unwrap_or_default();
    assert!(draft.ends_with("c "), "letters and spaces go to the chat's box: {draft:?}");
    assert_eq!(app.presentation.as_ref().map(|p| p.at), Some(1), "Space types, not steps");
    press(&mut app, Key::Named(Named::Escape), None, keyboard::Modifiers::empty());
    assert_eq!(app.present_chat_of(), None, "Esc hides the chat");
    assert!(app.presentation.is_some(), "and the presentation stays");
    press(&mut app, Key::Character("c".into()), Some("c"), keyboard::Modifiers::empty());
    assert_eq!(app.present_chat_of(), Some("a"), "C opens it again");
}
