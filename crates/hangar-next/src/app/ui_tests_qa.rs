//! Crashes the random run of `ui_tests_fuzz` found, each pinned by the smallest steps that
//! reproduce it, through the real view.

use super::ui_tests::{shown, two_tabs, ui};
use super::ui_tests_chat::Scratch;
use super::*;

/// Session `a` on screen in its code view over `folder`, with `file` open in an editor tab.
fn code_view_with(folder: &Scratch, file: &str, text: &str) -> App {
    let (mut app, _) = two_tabs();
    std::fs::write(folder.0.join(file), text).expect("the file is written");
    for s in &mut app.snapshot.sessions {
        s.folder = folder.0.clone();
    }
    shown(&mut app, "a");
    let _ = app.update(Message::Run(Action::ModeCode));
    let open = crate::ide::Msg::Open(folder.0.join(file), None);
    let _ = app.update(Message::Ide("a".into(), open));
    app
}

#[test]
fn right_to_left_text_in_the_editor_draws_where_its_line_is() {
    // The editor laid text out against an endless width; right to left text then sat at
    // infinity and drawing it overflowed inside the text renderer.
    let folder = Scratch::new();
    let app = code_view_with(&folder, "rtl.md", "# שלום עולם\nمرحبا بالعالم\n");
    let theme = app.theme();
    assert!(ui(&app).snapshot(&theme).is_ok(), "the editor draws right to left text");
}
