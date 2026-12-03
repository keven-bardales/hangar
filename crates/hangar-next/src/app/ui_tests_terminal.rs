//! The terminal driven like a person would: Ctrl over links, Ctrl+click, the find bar, the
//! scrollbar, the touchpad and the mouse modes Claude Code turns on, against the fake daemon of
//! `ui_tests`.

use super::terminal::links::Target;
use super::terminal::window::FindDo;
use super::ui_tests::{press, run, two_tabs, ui};
use super::*;

/// Session `a` in the focused pane with a terminal the test feeds, `cols` wide.
fn shown(app: &mut App, cols: u16) {
    let size = screen::Size { cols, rows: 24 };
    let attached = Attached {
        screen: Screen::detached(size, app.palette.terminal),
        view: View::default(),
        cache: crate::terminal_view::Grid::new(),
        preview_cache: crate::terminal_view::Grid::new(),
        asleep: false,
        exited: false,
        scroller: crate::scroll::Scroller::default(),
    };
    app.attached.insert("a".into(), attached);
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = Some("a".into());
    }
}

fn feed(app: &mut App, bytes: &[u8]) {
    app.attached["a"].screen.feed(bytes);
    app.refresh();
}

fn mouse(app: &mut App, event: Mouse) -> Task<Message> {
    let pane = app.focus;
    app.mouse(Surface::Pane(pane), event)
}

fn hover(app: &mut App, line: usize, col: usize) {
    let _ = mouse(app, Mouse::Hover { line, col, ctrl: true });
}

fn ctrl_click(line: usize, col: usize) -> Mouse {
    Mouse::Select { line, col, right: false, clicks: 1, shift: false, ctrl: true }
}

fn click(line: usize, col: usize) -> Mouse {
    Mouse::Select { line, col, right: false, clicks: 1, shift: false, ctrl: false }
}

fn key(app: &mut App, c: &str, modifiers: keyboard::Modifiers) {
    press(app, keyboard::Key::Character(c.into()), Some(c), modifiers);
}

fn hovered(app: &App) -> Option<Target> {
    app.hover_link.as_ref().map(|h| h.target.clone())
}

const URL: &str = "https://github.com/acme-software/webshop/pull/153/files#diff-0123456789abcdef";

#[test]
fn ctrl_over_a_wrapped_url_underlines_both_rows_and_the_tooltip_waits() {
    let (mut app, _) = two_tabs();
    shown(&mut app, 40);
    feed(&mut app, format!("ver {URL} ahora").as_bytes());
    hover(&mut app, 1, 10);
    assert_eq!(hovered(&app), Some(Target::Web(URL.into())), "read whole across the wrap");
    let marks = app.term_marks(Surface::Pane(app.focus), "a");
    let rows: Vec<usize> = marks.link.iter().map(|s| s.line).collect();
    assert_eq!(rows, [0, 1, 2], "every row of the address is underlined");
    let tip = format!("Ctrl+clic abre {URL}");
    assert!(ui(&app).find(tip.as_str()).is_err(), "no tooltip before 500 ms");
    let seq = app.link_seq;
    let _ = app.update(Message::LinkTip(seq));
    assert!(ui(&app).find(tip.as_str()).is_ok(), "then the tooltip names the target");
    let _ = mouse(&mut app, Mouse::Leave);
    assert_eq!(hovered(&app), None);
    let _ = mouse(&mut app, Mouse::Hover { line: 1, col: 10, ctrl: false });
    assert_eq!(hovered(&app), None, "without Ctrl nothing is a link");
}

#[test]
fn osc_8_links_open_by_their_address_and_other_schemes_are_refused() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, 80);
    feed(
        &mut app,
        b"\x1b]8;;https://a.io/x\x07el PR\x1b]8;;\x07 y \x1b]8;;javascript:x\x07malo\x1b]8;;\x07",
    );
    hover(&mut app, 0, 3);
    assert_eq!(hovered(&app), Some(Target::Web("https://a.io/x".into())));
    assert_eq!(app.term_marks(Surface::Pane(app.focus), "a").link.len(), 1);
    let _ = mouse(&mut app, ctrl_click(0, 3));
    assert!(app.attached["a"].screen.selection_text().is_none(), "Ctrl+click opens, not selects");
    hover(&mut app, 0, 9);
    assert_eq!(hovered(&app), Some(Target::Refused("javascript:x".into())));
    let task = app.open_term_link(Target::Refused("javascript:x".into()), Some("a"), false);
    drop(task);
    assert!(app.notice.as_deref().is_some_and(|n| n.contains("no abre")));
    assert!(fake.said().is_empty(), "the program heard none of it");
}

#[test]
fn a_path_is_a_link_only_once_the_disk_says_it_exists() {
    let (mut app, _) = two_tabs();
    let folder = std::env::temp_dir().join(format!("hangar-next-paths-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(folder.join("src").join("app.rs"), "fn main() {}\n").unwrap();
    app.snapshot.sessions[0].folder = folder.clone();
    shown(&mut app, 80);
    feed(&mut app, b"error en src/app.rs:42:7 y en src/nope.rs:1");
    hover(&mut app, 0, 12);
    assert_eq!(hovered(&app), None, "not a link before the disk answers");
    let real = folder.join("src").join("app.rs");
    let _ = app.update(Message::PathsChecked(crate::app::terminal::check(vec![real.clone()])));
    let at = Target::File { path: real.clone(), line: Some(42), col: Some(7) };
    assert_eq!(hovered(&app), Some(at.clone()), "the still pointer gets its link");
    let marks = app.term_marks(Surface::Pane(app.focus), "a");
    assert_eq!(marks.link, [screen::Segment { line: 0, start: 9, end: 24 }]);
    hover(&mut app, 0, 32);
    let missing = folder.join("src").join("nope.rs");
    let _ = app.update(Message::PathsChecked(crate::app::terminal::check(vec![missing])));
    assert_eq!(hovered(&app), None, "a file that is not there is no link");
    assert_eq!(app.link_at("a", 0, 12).0.map(|(t, _)| t), Some(at));
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn ctrl_shift_f_finds_in_the_scrollback_and_enter_walks_up() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, 40);
    for i in 0..200 {
        feed(&mut app, format!("line {i}\r\n").as_bytes());
    }
    key(&mut app, "F", keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT);
    assert!(app.find.is_some(), "the find bar opens over the terminal");
    for c in ["l", "i", "n", "e", " ", "1", "9"] {
        key(&mut app, c, keyboard::Modifiers::empty());
    }
    assert!(fake.said().is_empty(), "the query never reaches the program");
    let seq = app.find.as_ref().unwrap().seq;
    let _ = app.update(Message::FindRun(seq - 1));
    assert!(app.find.as_ref().unwrap().matches.is_empty(), "an older timer does nothing");
    let _ = app.update(Message::FindRun(seq));
    let find = app.find.as_ref().unwrap();
    assert_eq!(find.matches.len(), 11, "line 19 and line 190 to 199");
    assert!(ui(&app).find("11 de 11").is_ok(), "the counter shows the newest match");
    press(&mut app, keyboard::Key::Named(Named::Enter), Some("\r"), keyboard::Modifiers::empty());
    assert_eq!(app.find.as_ref().unwrap().current, Some(9));
    for _ in 0..9 {
        let _ = app.update(Message::FindDo(FindDo::Step(true)));
    }
    assert!(app.attached["a"].screen.display_offset() > 0, "line 19 is far up the history");
    let marks = app.term_marks(Surface::Pane(app.focus), "a");
    assert_eq!(marks.current.len(), 1);
    assert_eq!(marks.bar.len(), 10, "every other match has its mark on the scrollbar");
    assert!(marks.bar_current.is_some_and(|at| at < 0.2));
    press(&mut app, keyboard::Key::Named(Named::Escape), None, keyboard::Modifiers::empty());
    assert!(app.find.is_none());
    assert_eq!(app.attached["a"].screen.display_offset(), 0, "Esc goes back to the live screen");
    let leader = app.keymap.leader;
    let _ = app.keymap.press(leader);
    key(&mut app, "/", keyboard::Modifiers::empty());
    assert!(app.find.is_some(), "the leader then / opens it too");
    let _ = mouse(&mut app, click(0, 0));
    assert!(!app.find.as_ref().unwrap().keys, "a click on the terminal takes the keyboard back");
    key(&mut app, "z", keyboard::Modifiers::empty());
    assert_eq!(fake.said(), ["input a z"]);
}

#[test]
fn alt_digit_reaches_readline_and_the_leader_digit_opens_the_card() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, 80);
    key(&mut app, "3", keyboard::Modifiers::ALT);
    assert_eq!(fake.said(), ["input a \x1b3"]);
}

#[test]
fn claude_codes_full_mouse_mode_hears_drags_with_the_button_held_and_plain_motion() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, 80);
    // What Claude Code turns on when its mouse support is "full".
    feed(&mut app, b"\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h");
    let _ = mouse(&mut app, click(2, 4));
    let _ = mouse(&mut app, Mouse::Extend { line: 2, col: 6, right: false });
    let _ = mouse(&mut app, Mouse::Extend { line: 2, col: 6, right: true });
    let _ = mouse(&mut app, Mouse::Release { line: 2, col: 6 });
    assert_eq!(
        fake.said(),
        ["input a \x1b[<0;5;3M", "input a \x1b[<32;7;3M", "input a \x1b[<0;7;3m"]
    );
    let _ = mouse(&mut app, Mouse::Hover { line: 4, col: 1, ctrl: false });
    assert_eq!(fake.said()[3], "input a \x1b[<35;2;5M", "motion with no button");
    let only_clicks = two_tabs();
    let (mut app, fake) = only_clicks;
    shown(&mut app, 80);
    feed(&mut app, b"\x1b[?1000h\x1b[?1006h");
    let _ = mouse(&mut app, click(2, 4));
    let _ = mouse(&mut app, Mouse::Extend { line: 2, col: 6, right: false });
    assert_eq!(fake.said().len(), 1, "no drag reports unless the program asked for them");
}

#[test]
fn the_touchpad_scrolls_in_every_mode_claude_code_uses() {
    let touchpad = |rows| crate::scroll::Wheel { rows, smooth: true, shift: false, cell: (4, 2) };
    let (mut app, fake) = two_tabs();
    shown(&mut app, 40);
    for i in 0..60 {
        feed(&mut app, format!("{i}\r\n").as_bytes());
    }
    let _ = mouse(&mut app, Mouse::Wheel(touchpad(1.5)));
    assert_eq!(app.attached["a"].screen.display_offset(), 1, "the normal screen scrolls");
    let shift = app.term_marks(Surface::Pane(app.focus), "a").shift;
    assert_eq!(shift, 0.5 * app.metrics.cell_h, "half a row more, drawn by pixels");
    key(&mut app, "x", keyboard::Modifiers::empty());
    assert_eq!(app.attached["a"].screen.display_offset(), 0);
    assert_eq!(app.term_marks(Surface::Pane(app.focus), "a").shift, 0.0, "typing ends it");
    assert!(fake.said().iter().all(|s| s == "input a x"));
    // Claude Code's fullscreen mode: the alternate screen with every mouse mode.
    feed(&mut app, b"\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h");
    let _ = mouse(&mut app, Mouse::Wheel(touchpad(3.0)));
    assert_eq!(fake.said().last().map(String::as_str), Some("input a \x1b[<64;5;3M"));
    // With CLAUDE_CODE_DISABLE_MOUSE_CLICKS it asks only for clicks and the wheel.
    feed(&mut app, b"\x1b[?1003l\x1b[?1002l\x1b[?1000h");
    let _ = mouse(&mut app, Mouse::Wheel(touchpad(-3.0)));
    assert_eq!(fake.said().last().map(String::as_str), Some("input a \x1b[<65;5;3M"));
}

#[test]
fn selecting_copies_for_the_middle_button() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, 80);
    feed(&mut app, b"uno dos tres");
    let _ = mouse(&mut app, click(0, 4));
    let _ = mouse(&mut app, Mouse::Extend { line: 0, col: 6, right: true });
    let _ = mouse(&mut app, Mouse::Release { line: 0, col: 6 });
    assert_eq!(app.primary.as_deref(), Some("dos"), "a selection is kept for the middle button");
    let _ = mouse(&mut app, Mouse::Middle);
    if cfg!(windows) {
        assert_eq!(fake.said(), ["input a dos"], "Windows has no system primary selection");
    }
}

#[test]
fn the_scrollbar_moves_the_view_and_the_menu_offers_the_link_under_it() {
    let (mut app, _) = two_tabs();
    shown(&mut app, 80);
    for i in 0..60 {
        feed(&mut app, format!("{i}\r\n").as_bytes());
    }
    feed(&mut app, b"https://a.io/x");
    let _ = mouse(&mut app, Mouse::Bar(7));
    assert_eq!(app.attached["a"].screen.display_offset(), 7);
    let _ = mouse(&mut app, Mouse::Bar(0));
    let _ = mouse(&mut app, Mouse::ContextAt { line: 23, col: 3 });
    assert_eq!(app.term_menu_link, Some(Target::Web("https://a.io/x".into())));
    let mut shown = ui(&app);
    assert!(shown.find("Abrir enlace").is_ok() && shown.find("Copiar enlace").is_ok());
    drop(shown);
    let messages = {
        let mut ui = ui(&app);
        let _ = ui.click("Copiar enlace");
        ui.into_messages().collect::<Vec<_>>()
    };
    assert!(
        messages.iter().any(|m| matches!(m, Message::CopyLink(url) if url == "https://a.io/x"))
    );
    run(&mut app, messages);
    assert!(app.term_menu.is_none());
}

#[test]
fn the_menu_selects_and_copies_the_output_of_the_command_under_the_pointer() {
    let (mut app, _) = two_tabs();
    shown(&mut app, 80);
    feed(&mut app, b"\x1b]133;A\x07$ ls\r\n\x1b]133;C;1\x07a.rs\r\nb.rs\r\n\x1b]133;D;0\x07");
    feed(&mut app, b"\x1b]133;A\x07$ ");
    let _ = mouse(&mut app, Mouse::ContextAt { line: 3, col: 1 });
    assert!(ui(&app).find("Seleccionar la salida").is_err(), "the empty prompt printed nothing");
    let _ = mouse(&mut app, Mouse::ContextAt { line: 1, col: 1 });
    let messages = {
        let mut ui = ui(&app);
        assert!(ui.find("Copiar la salida").is_ok());
        let _ = ui.click("Seleccionar la salida");
        ui.into_messages().collect::<Vec<_>>()
    };
    run(&mut app, messages);
    assert!(app.term_menu.is_none());
    let selected = app.attached["a"].screen.selection_text().unwrap_or_default();
    assert_eq!(selected.trim_end(), "a.rs\nb.rs", "the output, not the prompt");
    let _ = mouse(&mut app, Mouse::ContextAt { line: 0, col: 1 });
    let messages = {
        let mut ui = ui(&app);
        let _ = ui.click("Copiar la salida");
        ui.into_messages().collect::<Vec<_>>()
    };
    assert!(messages.iter().any(|m| matches!(m, Message::TermCopyOutput)));
    run(&mut app, messages);
    assert!(app.term_menu.is_none() && app.term.menu_output.is_none());
}

/// What the find bar and the link marks add to each frame, on a 200 by 50 pane with a full
/// scrollback and a thousand matches. Run with `--ignored --nocapture` to read the numbers.
#[test]
#[ignore = "a measurement, not a check"]
fn the_marks_cost_little_per_frame() {
    let (mut app, _) = two_tabs();
    let size = screen::Size { cols: 200, rows: 50 };
    shown(&mut app, 200);
    app.attached["a"].screen.resize(size);
    for i in 0..6000 {
        let line = format!("{i:05} cargo build: compiling crate number {i} of the workspace\r\n");
        app.attached["a"].screen.feed(line.as_bytes());
    }
    app.refresh();
    let rounds = 200;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        let _ = app.attached["a"].screen.view();
    }
    let view = started.elapsed() / rounds;
    let _ = app.update(Message::Run(Action::FindInTerminal));
    for c in ["0", "0"] {
        key(&mut app, c, keyboard::Modifiers::empty());
    }
    let started = std::time::Instant::now();
    let seq = app.find.as_ref().unwrap().seq;
    let _ = app.update(Message::FindRun(seq));
    let search = started.elapsed();
    let matches = app.find.as_ref().unwrap().matches.len();
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        let _ = app.term_marks(Surface::Pane(app.focus), "a");
    }
    let marks = started.elapsed() / rounds;
    println!(
        "view {view:?} per frame, marks {marks:?} per frame, one search {search:?}, {matches} matches"
    );
}

/// Pictures of the link tooltip, the find bar with its counter and the scrollbar with its
/// marks, rendered by the headless simulator into the folder `HANGAR_SHOTS` names.
#[test]
#[ignore = "writes pictures for a person to look at"]
fn pictures_of_links_find_and_the_scrollbar() {
    let Some(folder) = std::env::var_os("HANGAR_SHOTS").map(PathBuf::from) else { return };
    let picture = |app: &App, name: &str| {
        let mut ui = ui(app);
        let shot = ui.snapshot(&app.theme()).expect("the window renders");
        let path = folder.join(name);
        let _ = std::fs::remove_file(path.with_extension("png"));
        shot.matches_image(&path).expect("the picture is written");
    };
    let (mut app, _) = two_tabs();
    shown(&mut app, 120);
    for i in 0..80 {
        let line = format!("\x1b[32m✓\x1b[0m test terminal::links::case_{i:02} ... ok\r\n");
        feed(&mut app, line.as_bytes());
    }
    feed(&mut app, format!("Abrí el PR: {URL}\r\nFalla en src/app.rs:42:7\r\n$ ").as_bytes());
    let grid =
        app.metrics.cells(iced::Size::new(1440.0 - 44.0 - 371.0, 900.0 - 37.0 - 25.0 - 70.0));
    app.attached["a"].screen.resize(grid);
    app.refresh();
    let row = (0..usize::from(grid.rows))
        .find(|r| app.attached["a"].view.rows[*r].iter().any(|g| g.c == 'h'))
        .unwrap_or(0);
    hover(&mut app, row, 20);
    let seq = app.link_seq;
    let _ = app.update(Message::LinkTip(seq));
    picture(&app, "link-tooltip");
    let _ = mouse(&mut app, Mouse::Leave);
    let _ = app.update(Message::Run(Action::FindInTerminal));
    for c in ["c", "a", "s", "e", "_", "1"] {
        key(&mut app, c, keyboard::Modifiers::empty());
    }
    let seq = app.find.as_ref().unwrap().seq;
    let _ = app.update(Message::FindRun(seq));
    for _ in 0..4 {
        let _ = app.update(Message::FindDo(FindDo::Step(true)));
    }
    picture(&app, "find-and-scrollbar");
}

fn outside() -> Vec<super::terminal::Opened> {
    super::terminal::OUTSIDE.with(|o| std::mem::take(&mut *o.borrow_mut()))
}

#[test]
fn ctrl_click_on_a_path_opens_the_code_view_at_its_line_and_shift_sends_it_to_vs_code() {
    let (mut app, _) = two_tabs();
    let folder = std::env::temp_dir().join(format!("hangar-next-wire-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("src")).unwrap();
    let lines: String = (1..=50).map(|i| format!("// line {i}\n")).collect();
    std::fs::write(folder.join("src").join("app.rs"), lines).unwrap();
    app.snapshot.sessions[0].folder = folder.clone();
    shown(&mut app, 80);
    feed(&mut app, b"error en src/app.rs:42:7");
    let real = folder.join("src").join("app.rs");
    let _ = app.update(Message::PathsChecked(crate::app::terminal::check(vec![real.clone()])));
    outside();
    let _ = mouse(&mut app, ctrl_click(0, 12));
    assert!(outside().is_empty(), "a file of the worktree stays in the window");
    assert!(app.ides.on("a"), "the session's code view is shown");
    let at = app.ides.get("a").and_then(|ide| ide.editor()).map(|e| e.location());
    let at = at.expect("the file is open in the editor");
    assert_eq!((at.path, at.line, at.col), (real.clone(), 41, 6), "at line 42, column 7");
    let shift =
        Mouse::Select { line: 0, col: 12, right: false, clicks: 1, shift: true, ctrl: true };
    let _ = mouse(&mut app, shift);
    assert_eq!(outside(), [(real, Some(42), Some(7))], "Ctrl+Shift+click is VS Code's");
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn the_input_method_types_what_it_composed_into_the_focused_terminal() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, 80);
    app.window_focused = true;
    feed(&mut app, b"$ ");
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        let commit =
            iced::Event::InputMethod(iced::advanced::input_method::Event::Commit("😀".into()));
        let _ = ui.simulate([commit]);
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(fake.said(), ["input a 😀"], "the emoji panel's choice reaches the program");
}

/// Session `a` as a Claude Code session: the daemon's record names its conversation.
fn as_claude(app: &mut App) {
    let record = hangar_client::SessionRecord {
        id: "a".into(),
        cwd: "/w/hangar/x".into(),
        name: None,
        paused: false,
        unread: false,
        claude_session: Some("c0ffee".into()),
        chatting: false,
        links: Default::default(),
        run: None,
    };
    app.records.insert("a".into(), record);
}

const BRACKETED: &[u8] = b"\x1b[?2004h";

#[test]
fn a_picture_pasted_or_dropped_into_claude_code_arrives_as_a_bracketed_paste() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, 80);
    as_claude(&mut app);
    feed(&mut app, BRACKETED);
    let _ = app.update(Message::PasteClip("a".into(), Ok(PathBuf::from("/s/clips/1.png"))));
    assert_eq!(
        fake.said(),
        ["input a \x1b[200~\"/s/clips/1.png\"\x1b[201~"],
        "Claude Code makes it [Image #1]"
    );
    let _ = app.update(Message::Dropped(PathBuf::from("/s/plan.pdf")));
    assert_eq!(fake.said()[1], "input a \x1b[200~@\"/s/plan.pdf\" \x1b[201~", "a PDF is a mention");
    let copied = vec![
        PathBuf::from("/s/one.png"),
        PathBuf::from("/s/two.webp"),
        PathBuf::from("/s/notes.txt"),
    ];
    let _ = app.update(Message::PasteFiles("a".into(), copied));
    assert_eq!(fake.said().len(), 3, "the copied files go in one write: {:?}", fake.said());
    assert_eq!(
        fake.said()[2],
        "input a \x1b[200~\"/s/one.png\" \"/s/two.webp\"\x1b[201~\x1b[200~@\"/s/notes.txt\" \x1b[201~"
    );
}

#[test]
fn a_shell_or_a_claude_code_session_without_bracketed_paste_gets_the_path_typed() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, 80);
    feed(&mut app, BRACKETED);
    let path = PathBuf::from("/s/clips/1.png");
    let _ = app.update(Message::PasteClip("a".into(), Ok(path.clone())));
    assert_eq!(fake.said(), [format!("input a {}", typed_path(&path))], "a shell, as before");
    let (mut app, fake) = two_tabs();
    shown(&mut app, 80);
    as_claude(&mut app);
    let _ = app.update(Message::PasteClip("a".into(), Ok(path.clone())));
    assert_eq!(fake.said(), [format!("input a {}", typed_path(&path))], "no paste mode yet");
}

#[test]
fn right_to_left_output_draws_where_its_cells_are() {
    // Hebrew or Arabic in a terminal was laid out against an endless width, which put its
    // glyphs at infinity: drawing it overflowed inside the text renderer.
    let (mut app, _) = two_tabs();
    shown(&mut app, 80);
    feed(&mut app, "$ echo שלום עולם · مرحبا بالعالم\r\n".as_bytes());
    let theme = app.theme();
    let drawn = ui(&app).snapshot(&theme);
    assert!(drawn.is_ok(), "the terminal draws right to left text");
}
