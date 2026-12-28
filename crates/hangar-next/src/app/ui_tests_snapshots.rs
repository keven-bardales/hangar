//! Pictures of the main views for eyeballing a palette change: the sidebar with a terminal, a
//! conversation and the code view, rendered by iced's headless renderer. Ignored by default;
//! `HANGAR_SNAPSHOTS=<folder> cargo test -p hangar-next snapshots -- --ignored` writes them.

use super::modes::Mode;
use super::ui_tests::{shown, two_tabs, ui};
use super::ui_tests_chat::{answered, chatting, said};
use super::*;

pub(super) fn save(app: &App, folder: &std::path::Path, name: &str) {
    let path = folder.join(name);
    let _ = std::fs::remove_file(path.with_extension("png"));
    // The renderer names its file after itself; an old one would be compared, not replaced.
    for renderer in ["wgpu", "tiny-skia"] {
        let _ = std::fs::remove_file(folder.join(format!("{name}-{renderer}.png")));
    }
    let theme = app.theme();
    let snapshot = ui(app).snapshot(&theme).expect("the view draws");
    snapshot.matches_image(&path).expect("the picture is written");
}

/// A few cards in every state, so the sidebar shows each state color.
fn with_cards(app: &mut App) {
    let states = ["working", "needs-you", "done", "paused"];
    for (i, state) in states.iter().enumerate() {
        let mut s = super::ui_tests::session(&format!("s{i}"), "/w/hangar/y");
        s.state = (*state).into();
        s.name = format!("agente {state}");
        app.snapshot.sessions.push(s);
    }
    app.reorder(true);
}

/// A pane of `width` (the window is the activity bar wider, the session list hidden).
fn save_at(app: &App, folder: &std::path::Path, name: &str, width: f32) {
    let path = folder.join(name);
    for renderer in ["wgpu", "tiny-skia"] {
        let _ = std::fs::remove_file(folder.join(format!("{name}-{renderer}.png")));
    }
    let settings = iced::Settings {
        fonts: FONTS.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect(),
        default_font: UI,
        ..iced::Settings::default()
    };
    let size = (width + 44.0, 800.0);
    let mut ui = iced_test::simulator::Simulator::with_size(settings, size, app.view());
    let snapshot = ui.snapshot(&app.theme()).expect("the view draws");
    snapshot.matches_image(&path).expect("the picture is written");
}

const PATCH: &str = "diff --git a/src/cart.rs b/src/cart.rs
--- a/src/cart.rs
+++ b/src/cart.rs
@@ -3,4 +3,5 @@ fn total(items: &[Item]) -> u32 {
     let mut sum = 0;
-    for item in items { sum += item.price; }
+    for item in items {
+        sum += item.price * item.count;
+    }
     sum
";

#[test]
#[ignore = "writes pictures; run with HANGAR_SNAPSHOTS set"]
fn snapshots_of_each_view_at_three_pane_widths() {
    let Some(folder) = std::env::var_os("HANGAR_SNAPSHOTS").map(PathBuf::from) else {
        return;
    };
    let folder = folder.join("widths");
    std::fs::create_dir_all(&folder).expect("the folder is made");
    for width in [420.0_f32, 700.0, 1200.0] {
        let w = width as u32;
        let (mut app, _) = two_tabs();
        app.sidebar = false;
        shown(&mut app, "a");
        let text = "\x1b[1;32m~/hangar\x1b[0m $ cargo test -p hangar-next\r\n\x1b[32mtest result: ok.\x1b[0m 12 passed\r\n";
        app.attached["a"].screen.feed(text.as_bytes());
        app.refresh();
        save_at(&app, &folder, &format!("terminal-{w}"), width);

        let lines = [
            said("¿Podés revisar el tema oscuro?"),
            answered(
                "Sí. Cambié `tokens.toml` y [el documento](https://example.com) explica cada valor.",
            ),
        ];
        let (mut app, _scratch) = chatting(&lines);
        app.sidebar = false;
        save_at(&app, &folder, &format!("chat-{w}"), width);

        let (mut app, _) = two_tabs();
        app.sidebar = false;
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        for s in &mut app.snapshot.sessions {
            s.folder = here.clone();
        }
        shown(&mut app, "a");
        let _ = app.update(Message::Run(Action::ModeCode));
        let _ = app.update(Message::Ide(
            "a".into(),
            crate::ide::Msg::Open(here.join("src/main.rs"), None),
        ));
        save_at(&app, &folder, &format!("code-{w}"), width);

        let _ = app.update(Message::Run(Action::Changes));
        let theme = hangar_editor::Theme::bundled(&app.tokens.default_theme);
        if let Some(ide) = app.ides.get_mut("a") {
            for tab in &mut ide.tabs {
                if let crate::ide::Tab::Review(review) = tab {
                    let files = hangar_files::diff::parse(PATCH);
                    let viewed = hangar_files::review::Viewed::default();
                    let mut view = hangar_editor::DiffView::new("Revisión", files, viewed, theme);
                    // The canvas reports its size on the first frame; a picture has one frame.
                    let diff_width = if width < 560.0 { width } else { width - 260.0 };
                    let _ = view.update(hangar_editor::diff::DiffMessage::Resized(
                        iced::Size::new(diff_width, 600.0),
                    ));
                    review.view = Some(view);
                }
            }
        }
        save_at(&app, &folder, &format!("diff-{w}"), width);
    }
}

#[test]
#[ignore = "writes pictures; run with HANGAR_SNAPSHOTS set"]
fn snapshots_of_the_main_views() {
    let Some(folder) = std::env::var_os("HANGAR_SNAPSHOTS").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&folder).expect("the folder is made");

    let (mut app, _) = two_tabs();
    with_cards(&mut app);
    shown(&mut app, "a");
    let text = "\x1b[1;32m~/hangar\x1b[0m $ cargo test -p hangar-next\r\n   Compiling hangar-next\r\n\x1b[32mtest result: ok.\x1b[0m 12 passed; \x1b[31m0 failed\x1b[0m\r\n";
    app.attached["a"].screen.feed(text.as_bytes());
    app.refresh();
    save(&app, &folder, "terminal");

    // The sidebar's "Opciones", the Ctrl+K box and a dialog, over the same window.
    let _ = app.update(Message::Options(true));
    save(&app, &folder, "options");
    let _ = app.update(Message::Options(false));
    let _ = app.update(Message::Run(Action::Palette));
    save(&app, &folder, "palette");
    app.overlay = Overlay::None;
    let _ = app.update(Message::Run(Action::NewSession));
    save(&app, &folder, "dialog");
    app.overlay = Overlay::None;

    let lines = [
        said("¿Podés revisar el tema oscuro?"),
        answered(
            "Sí. Cambié `tokens.toml` y [el documento](https://example.com) explica cada valor.",
        ),
    ];
    let (mut app, _scratch) = chatting(&lines);
    with_cards(&mut app);
    save(&app, &folder, "chat");

    // The conversation's prose on the type scale: headings, lists, a quote, inline code, a
    // link and a coloured code block with its header.
    let prose = [
        said("¿Qué cambia en el filtro?"),
        answered(
            "# Filtro de fechas\n\nCambié `filtrar()` para que tome la zona del usuario; [el ticket](https://example.com) tiene el caso.\n\n## Qué cambia\n\n- Las fechas se leen en su zona\n- El rango incluye el último día\n\n1. Leer\n2. Cambiar\n\n> Lo que dijo producto: el día entero cuenta.\n\n```rust\nfn filtrar(desde: Fecha, hasta: Fecha) -> Vec<Pedido> {\n    // incluye el último día\n    pedidos.iter().filter(|p| p.dia <= hasta).collect()\n}\n```",
        ),
    ];
    let (mut app, _scratch) = chatting(&prose);
    with_cards(&mut app);
    save(&app, &folder, "chat-prose");

    let (mut app, _) = two_tabs();
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for s in &mut app.snapshot.sessions {
        s.folder = here.clone();
    }
    shown(&mut app, "a");
    let _ = app.update(Message::Run(Action::ModeCode));
    assert_eq!(app.mode_of("a"), Mode::Code);
    save(&app, &folder, "code");
}

/// One picture of the window as it is now at `width` by `height`.
fn save_sized(app: &App, folder: &std::path::Path, name: &str, (width, height): (f32, f32)) {
    let name = format!("{name}-{width}x{height}");
    let path = folder.join(&name);
    for renderer in ["wgpu", "tiny-skia"] {
        let _ = std::fs::remove_file(folder.join(format!("{name}-{renderer}.png")));
    }
    let theme = app.theme();
    let snapshot =
        super::ui_tests_chat::sized(app, width, height).snapshot(&theme).expect("the view draws");
    snapshot.matches_image(&path).expect("the picture is written");
}

/// A conversation with long prose, a table, a long code block and a long line.
fn long_chat() -> Vec<String> {
    let table = "| Archivo | Cambios | Estado |\n|---|---:|---|\n| `src/app.rs` | +120 −30 | listo |\n| `crates/hangar-next/src/app/ui_tests_snapshots.rs` | +80 | revisar |\n| docs/client-parity.md | +12 −4 | 👍 |";
    let code: String =
        (0..40).map(|n| format!("    let paso_{n} = calcular({n}, \"valor\");\n")).collect();
    let long = "una línea muy larga sin cortes ".repeat(30);
    vec![
        said("Revisá el diff y decime qué falta, con una tabla."),
        answered(&format!(
            "## Qué cambió\n\nRevisé los tres archivos.\n\n{table}\n\n### El código\n\n```rust\nfn main() {{\n{code}}}\n```\n\n> {long}\n\n1. Primero\n2. Después\n   - anidado con `código`\n\n📍 Estado: listo\n⏭️ Te necesito para: nada, sigo solo"
        )),
        said("¿Y los tests?"),
        answered("Pasan los 12. Falta correr `cargo clippy`."),
    ]
}

#[test]
#[ignore = "writes pictures; run with HANGAR_SNAPSHOTS set"]
fn snapshots_of_every_view_at_two_sizes() {
    let Some(folder) = std::env::var_os("HANGAR_SNAPSHOTS").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&folder).expect("the folder is made");
    for size in [(1280.0, 800.0), (1920.0, 1080.0)] {
        let _ = super::window_resized(iced::Size::new(size.0, size.1));

        let (mut app, _) = two_tabs();
        with_cards(&mut app);
        shown(&mut app, "a");
        let text = "\x1b[1;32m~/hangar\x1b[0m $ cargo test\r\n   Compiling hangar-next\r\n\x1b[32mtest result: ok.\x1b[0m 12 passed\r\n$ echo שלום · 日本語 · 👩‍👩‍👧\r\n";
        app.attached["a"].screen.feed(text.as_bytes());
        app.refresh();
        save_sized(&app, &folder, "terminal", size);

        let _ = app.update(Message::Run(Action::Palette));
        save_sized(&app, &folder, "ctrl-k", size);
        let _ = app.update(Message::PaletteInput("tarea".into()));
        save_sized(&app, &folder, "ctrl-k-typed", size);
        app.overlay = Overlay::None;

        app.options = true;
        save_sized(&app, &folder, "opciones", size);
        app.options = false;

        let _ = app.update(Message::Menu(Some("s1".into())));
        save_sized(&app, &folder, "card-menu", size);
        app.menu = None;

        app.menu = Some(CardMenu::on_tab("a".into(), Point::new(300.0, 40.0)));
        save_sized(&app, &folder, "tab-menu", size);
        app.menu = None;

        let _ = app.update(Message::PeekEnter("s1".into()));
        let seq = app.peek_seq;
        let _ = app.update(Message::PeekOpen(seq));
        save_sized(&app, &folder, "hover-card", size);
        let _ = app.update(Message::PeekLeave);
        app.peek = None;

        let _ = app.update(Message::Run(Action::NewSession));
        save_sized(&app, &folder, "dialog-new-session", size);
        app.overlay = Overlay::None;
        let _ = app.update(Message::Run(Action::NewWorktree));
        save_sized(&app, &folder, "dialog-new-worktree", size);
        app.overlay = Overlay::None;
        let _ = app.update(Message::Run(Action::Rename));
        save_sized(&app, &folder, "dialog-rename", size);
        app.overlay = Overlay::Confirm(Confirm {
            message: "¿Borrar el worktree de hangar en la rama ED-7?".into(),
            warning: Some("Se cierran 2 sesiones.".into()),
            action: "Borrar el worktree".into(),
            then: Confirmed::DeleteWorktree("a".into()),
        });
        save_sized(&app, &folder, "dialog-confirm", size);
        app.overlay = Overlay::Warn("No pude crear el worktree: la rama ya existe.".into());
        save_sized(&app, &folder, "dialog-warn", size);
        app.overlay = Overlay::None;
        app.bell_open = true;
        save_sized(&app, &folder, "bell-empty", size);
        app.bell_open = false;

        let (mut app, _scratch) = chatting(&long_chat());
        with_cards(&mut app);
        save_sized(&app, &folder, "chat-long", size);

        let (mut app, _) = two_tabs();
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        for s in &mut app.snapshot.sessions {
            s.folder = here.clone();
        }
        shown(&mut app, "a");
        let _ = app.update(Message::Run(Action::ModeCode));
        let file = here.join("src").join("scroll.rs");
        let _ = app.update(Message::Ide("a".into(), crate::ide::Msg::Open(file, Some((20, 4)))));
        save_sized(&app, &folder, "code", size);

        let (app, _) = super::ui_tests::app();
        save_sized(&app, &folder, "empty", size);
    }
    let _ = super::window_resized(iced::Size::new(1440.0, 900.0));
}

#[test]
fn snapshots_of_the_header_menus() {
    let Some(folder) = std::env::var_os("HANGAR_SNAPSHOTS").map(PathBuf::from) else {
        return;
    };
    let folder = folder.join("header");
    std::fs::create_dir_all(&folder).expect("the folder is made");
    use super::header_menu::{Group, Open};
    let lines = [said("¿Podés revisar el tema oscuro?"), answered("Sí, ya está.")];
    let (mut app, _scratch) = chatting(&lines);
    app.sidebar = false;
    save_at(&app, &folder, "header-1200", 1200.0);
    let pane = app.focus;
    let at = iced::Point::new(700.0, 60.0);
    for (name, group) in [
        ("menu-code", Group::Code),
        ("menu-view", Group::View),
        ("menu-chat", Group::Chat { wide: true }),
    ] {
        app.header_menu = Some(Open { session: "a".into(), pane, group, at });
        save_at(&app, &folder, name, 1200.0);
    }
    let (mut app, _) = two_tabs();
    app.sidebar = false;
    super::ui_tests_prs::with_prs(&mut app);
    let _ = app.set_view("a", super::panes::View::PullRequests);
    save_at(&app, &folder, "prs-tab", 1200.0);
}
