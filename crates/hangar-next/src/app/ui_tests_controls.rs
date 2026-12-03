//! The window's controls and icons through the real view: the composer's send button keeps
//! its label and arrow on one line in the middle of the button, and the main views draw their
//! own icons from Lucide, never as emoji or as the old mixed symbols.

use super::ui_tests::{shown, two_tabs, ui};
use super::ui_tests_chat::{answered, chatting, said};
use super::*;
use crate::icons::Icon;
use iced::Rectangle;
use iced_test::selector::Candidate;

/// The bounds of the first text reading `content` inside `within`.
fn text_inside(app: &App, content: &str, within: Rectangle) -> Option<Rectangle> {
    let content = content.to_string();
    let found = ui(app).find(move |candidate: Candidate<'_>| match candidate {
        Candidate::Text { content: c, bounds, .. }
            if c == content && within.contains(bounds.center()) =>
        {
            Some(bounds)
        }
        _ => None,
    });
    found.ok()
}

#[test]
fn the_send_button_centers_its_label_and_arrow_on_one_line() {
    let lines = [said("hola"), answered("listo")];
    let (mut app, _scratch) = chatting(&lines);
    app.refresh();
    let button = ui(&app)
        .find(iced::widget::Id::new("chat-send"))
        .ok()
        .and_then(|t| t.visible_bounds())
        .expect("the send button is drawn");
    assert_eq!(button.height, crate::controls::DEFAULT, "the default control height");
    let label = text_inside(&app, "Enviar", button).expect("its label");
    let arrow = text_inside(&app, Icon::ArrowUp.glyph(), button).expect("its arrow");
    let middle = button.center_y();
    for (name, part) in [("label", label), ("arrow", arrow)] {
        let off = (part.center_y() - middle).abs();
        assert!(off <= 1.0, "the {name} sits {off} px off the button's middle: {part:?}");
    }
    assert!(label.x + label.width <= arrow.x, "the arrow follows the label");
}

/// The glyphs the window used as icons before Lucide; none may come back as an icon.
const OLD_ICONS: [&str; 19] = [
    "🔔", "🖼", "📌", "📎", "📍", "☕", "⛶", "◫", "▥", "⌨", ">_", "¶", "▤", "±", "◷", "⎇", "⌕", "🎙",
    "⫿",
];

/// The first text on screen that still draws an old icon.
fn old_icon(app: &App) -> Option<String> {
    let found = ui(app).find(|candidate: Candidate<'_>| match candidate {
        Candidate::Text { content, .. } if OLD_ICONS.iter().any(|o| content.contains(o)) => {
            Some(content.to_string())
        }
        _ => None,
    });
    found.ok()
}

#[test]
fn the_main_views_draw_lucide_icons_and_no_old_glyphs() {
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    assert_eq!(old_icon(&app), None, "terminal view");
    assert!(ui(&app).find(Icon::Terminal.glyph()).is_ok(), "the activity bar's terminal");
    assert!(ui(&app).find(Icon::Search.glyph()).is_ok(), "the search box's magnifier");
    let _ = app.update(Message::Options(true));
    assert_eq!(old_icon(&app), None, "Opciones");
    let _ = app.update(Message::Options(false));
    let _ = app.update(Message::Run(Action::Palette));
    assert_eq!(old_icon(&app), None, "Ctrl+K");

    let lines = [said("¿Revisás esto?"), answered("Sí, revisado.")];
    let (app, _scratch) = chatting(&lines);
    assert_eq!(old_icon(&app), None, "conversation");
    assert!(ui(&app).find(Icon::Keyboard.glyph()).is_ok(), "the composer's key row button");
}
