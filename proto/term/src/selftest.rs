//! Drives a real pane through its own key, paste, selection and scroll code, and reads back what
//! the child received: it prints its raw input through `cat -v`.

use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{gdk, glib};

use crate::view::TermView;

pub const CHILD: &str = "stty raw -echo; printf '\\e[?2004h\\e[?1004hready\\r\\n'; \
     for i in $(seq 200); do printf \"line $i\\r\\n\"; done; exec cat -v";

pub fn run(view: &TermView) {
    let view = view.clone();
    glib::spawn_future_local(async move {
        let wait = || glib::timeout_future(Duration::from_millis(500));
        let ctrl = gdk::ModifierType::CONTROL_MASK;
        let shift = gdk::ModifierType::SHIFT_MASK;
        let alt = gdk::ModifierType::ALT_MASK;
        let none = gdk::ModifierType::empty();
        let mut failed = 0;
        let mut check = |what: &str, ok: bool, seen: String| {
            println!("{} {what}", if ok { "ok  " } else { "FAIL" });
            if !ok {
                failed += 1;
                println!("     screen ends with {:?}", tail(&seen));
            }
        };
        glib::timeout_future(Duration::from_secs(2)).await;

        view.scroll(-30.0, none);
        check("wheel reaches the scrollback", !view.text().contains("line 200"), view.text());
        view.key_pressed(gdk::Key::x, none, None);
        wait().await;
        check("typing returns to the bottom", view.text().contains("line 200"), view.text());

        for (what, key, mods, want) in [
            ("ctrl+c", gdk::Key::c, ctrl, "^C"),
            ("ctrl+w", gdk::Key::w, ctrl, "^W"),
            ("escape", gdk::Key::Escape, none, "^["),
            ("enter", gdk::Key::Return, none, "^M"),
            ("alt+enter", gdk::Key::Return, alt, "^[^M"),
            ("shift+tab", gdk::Key::ISO_Left_Tab, shift, "^[[Z"),
            ("up", gdk::Key::Up, none, "^[[A"),
            ("ctrl+left", gdk::Key::Left, ctrl, "^[[1;5D"),
            ("f5", gdk::Key::F5, none, "^[[15~"),
            ("n with tilde", gdk::Key::ntilde, none, "M-CM-1"),
        ] {
            let before = view.text();
            view.key_pressed(key, mods, None);
            wait().await;
            let added = view.text().trim_end().len() > before.trim_end().len();
            check(what, added && view.text().trim_end().ends_with(want), view.text());
        }
        let lines = |t: String| t.trim_end().lines().count();
        let before = lines(view.text());
        view.feed_child(b"A");
        view.key_pressed(gdk::Key::Return, shift, None);
        view.feed_child(b"B");
        wait().await;
        let text = view.text();
        let broke = text.trim_end().ends_with('B') && !text.contains("A^M");
        check("shift+enter sends a line feed", broke, format!("{before} {text}"));

        view.clipboard().set_text("uno\ndos");
        view.paste();
        wait().await;
        let text: String = view.text().split_whitespace().collect();
        check("text paste is bracketed", text.ends_with("^[[200~unodos^[[201~"), text);

        let bytes = glib::Bytes::from(&[255u8, 0, 0, 255].repeat(16));
        let red = gdk::MemoryTexture::new(4, 4, gdk::MemoryFormat::R8g8b8a8, &bytes, 16);
        view.clipboard().set_texture(&red);
        view.paste();
        wait().await;
        let text = view.text().replace('\n', "");
        let path = text.rfind("/").and_then(|_| text.rfind(".png"));
        check("image paste types a png path", path.is_some(), text.clone());
        let saved = path.and_then(|end| {
            let start = text[..end].rfind("^[[201~")? + 7;
            gdk::Texture::from_filename(&text[start..end + 4]).ok()
        });
        check("the saved png opens as 4x4", saved.is_some_and(|t| t.width() == 4), text);

        view.select_all();
        view.copy();
        let copied = view.clipboard().read_text_future().await.ok().flatten();
        let copied = copied.unwrap_or_default();
        check("selection copies", copied.contains("line 200"), copied.to_string());

        view.set_focus_state(false);
        view.set_focus_state(true);
        wait().await;
        let text = view.text();
        check("focus events", text.trim_end().ends_with("^[[O^[[I"), text);

        println!("{failed} failed");
        std::process::exit(if failed == 0 { 0 } else { 1 });
    });
}

fn tail(text: &str) -> String {
    let skip = text.trim_end().chars().count().saturating_sub(80);
    text.trim_end().chars().skip(skip).collect()
}
