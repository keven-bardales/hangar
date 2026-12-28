//! The terminal driven through the real widget tree across frames, as the runtime runs it: one
//! interface rebuilt from `App::view` after every update with the widgets' state carried over,
//! real pointer, wheel and modifier events, and the messages they publish run through the
//! window. A fresh simulator per step would forget what the canvas remembers (the button held,
//! Shift, the grid size), which is where these bugs live.

use super::super::ui_tests::{press, two_tabs, ui};
use super::super::*;
use iced::mouse::{self, ScrollDelta};
use iced_test::core::clipboard;
use iced_test::core::renderer::Headless;
use iced_test::futures::futures::{StreamExt, executor::block_on};
use iced_test::runtime::user_interface::{Cache as UiCache, UserInterface};
use iced_test::runtime::{Action as RuntimeAction, clipboard::Action as ClipboardAction, task};

/// A point well inside the focused pane's terminal, in a 1440 by 900 window.
const INSIDE: Point = Point::new(1000.0, 500.0);

/// The window as the runtime keeps it: the widgets' state between frames and the pointer.
struct Window {
    cache: Option<UiCache>,
    renderer: iced_test::renderer::Renderer,
    cursor: mouse::Cursor,
    /// What the window asked the clipboard to hold, in order.
    copied: Vec<String>,
    /// The time of the last frame, a screen's 16 ms after the one before.
    clock: std::time::Instant,
}

impl Window {
    fn new(app: &mut App) -> Window {
        // Building one simulator loads the window's fonts, as the real window does at start.
        drop(ui(app));
        let renderer = block_on(iced_test::renderer::Renderer::new(UI, iced::Pixels(16.0), None))
            .expect("a headless renderer");
        let mut window = Window {
            cache: None,
            renderer,
            cursor: mouse::Cursor::Unavailable,
            copied: Vec::new(),
            clock: std::time::Instant::now(),
        };
        window.frame(app);
        window
    }

    /// Delivers `events` to the interface built from the app's view, then runs what it
    /// published through the app and lets a frame be drawn, as the runtime does.
    fn send(&mut self, app: &mut App, events: Vec<iced::Event>) -> Vec<Message> {
        let messages = self.deliver(app, events);
        for message in messages.clone() {
            let task = app.update(message);
            self.take(task);
        }
        self.frame(app);
        messages
    }

    fn deliver(&mut self, app: &App, events: Vec<iced::Event>) -> Vec<Message> {
        let cache = self.cache.take().unwrap_or_default();
        let size = iced::Size::new(1440.0, 900.0);
        let mut ui = UserInterface::build(app.view(), size, cache, &mut self.renderer);
        let mut messages = Vec::new();
        let _ = ui.update(
            &events,
            self.cursor,
            &mut self.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        self.cache = Some(ui.into_cache());
        messages
    }

    /// A redraw: the runtime sends it to the widgets before drawing every frame.
    fn frame(&mut self, app: &mut App) {
        let next = self.clock + std::time::Duration::from_millis(16);
        self.clock = next.max(std::time::Instant::now());
        let redraw = iced::Event::Window(iced::window::Event::RedrawRequested(self.clock));
        let messages = self.deliver(app, vec![redraw]);
        for message in messages {
            let task = app.update(message);
            self.take(task);
        }
    }

    /// Keeps the clipboard writes a task asks for.
    /// Keeps the clipboard writes a task asks for and gives the messages it produces.
    fn take(&mut self, task: Task<Message>) -> Vec<Message> {
        let Some(stream) = task::into_stream(task) else { return Vec::new() };
        let mut out = Vec::new();
        for action in block_on(stream.collect::<Vec<_>>()) {
            match action {
                RuntimeAction::Clipboard(ClipboardAction::Write { contents, .. }) => {
                    self.copied.push(contents)
                }
                RuntimeAction::Output(message) => out.push(message),
                _ => {}
            }
        }
        out
    }

    fn point(&mut self, app: &mut App, at: Point) -> Vec<Message> {
        self.cursor = mouse::Cursor::Available(at);
        let moved = iced::Event::Mouse(mouse::Event::CursorMoved { position: at });
        self.send(app, vec![moved])
    }

    fn button(&mut self, app: &mut App, pressed: bool) -> Vec<Message> {
        let event = if pressed {
            mouse::Event::ButtonPressed(mouse::Button::Left)
        } else {
            mouse::Event::ButtonReleased(mouse::Button::Left)
        };
        self.send(app, vec![iced::Event::Mouse(event)])
    }

    fn wheel(&mut self, app: &mut App, delta: ScrollDelta) -> Vec<Message> {
        self.send(app, vec![iced::Event::Mouse(mouse::Event::WheelScrolled { delta })])
    }

    /// Frames past the end of any glide.
    fn glide_out(&mut self, app: &mut App) {
        for _ in 0..12 {
            self.frame(app);
        }
    }

    /// Draws the window into the renderer's layers, as the runtime does after an update.
    fn draw(&mut self, app: &App) {
        let cache = self.cache.take().unwrap_or_default();
        let size = iced::Size::new(1440.0, 900.0);
        let mut ui = UserInterface::build(app.view(), size, cache, &mut self.renderer);
        iced::advanced::Renderer::reset(&mut self.renderer, iced::Rectangle::with_size(size));
        let style = iced::advanced::renderer::Style { text_color: iced::Color::WHITE };
        ui.draw(&mut self.renderer, &app.theme(), &style, self.cursor);
        self.cache = Some(ui.into_cache());
    }
}

/// Session `a` in the focused pane, at the size the window gives it.
fn shown(app: &mut App) {
    let size = screen::Size { cols: 80, rows: 24 };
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
    app.window_focused = true;
}

fn feed(app: &mut App, bytes: &[u8]) {
    app.attached["a"].screen.feed(bytes);
    app.refresh();
}

fn offset(app: &App) -> usize {
    app.attached["a"].screen.display_offset()
}

/// Claude Code's normal screen: a long conversation above a prompt with its cursor shown.
fn conversation(app: &mut App) {
    for i in 0..200 {
        feed(app, format!("respuesta {i}\r\n").as_bytes());
    }
    feed(app, b"> ");
}

#[test]
fn every_wheel_notch_scrolls_claude_codes_normal_screen() {
    let (mut app, fake) = two_tabs();
    shown(&mut app);
    conversation(&mut app);
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    let notch = ScrollDelta::Lines { x: 0.0, y: 1.0 };
    let mut seen = Vec::new();
    for _ in 0..4 {
        window.wheel(&mut app, notch);
        window.glide_out(&mut app);
        seen.push(offset(&app));
    }
    assert_eq!(seen, [3, 6, 9, 12], "each notch scrolls three rows, none is lost");
    assert_eq!(app.attached["a"].scroller.part(TermMode::default()), 0.0, "on a whole row");
    for _ in 0..4 {
        window.wheel(&mut app, ScrollDelta::Lines { x: 0.0, y: -1.0 });
    }
    window.glide_out(&mut app);
    assert_eq!(offset(&app), 0, "and back down to the live screen, quick notches add up");
    assert!(fake.said().iter().all(|s| !s.starts_with("input")), "the program heard nothing");
}

#[test]
fn a_wheel_notch_glides_through_the_rows_by_pixels_and_then_stops_asking_for_frames() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    conversation(&mut app);
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    window.wheel(&mut app, ScrollDelta::Lines { x: 0.0, y: 1.0 });
    let mut seen = Vec::new();
    for _ in 0..12 {
        let attached = &app.attached["a"];
        let part = attached.scroller.part(TermMode::default());
        seen.push(attached.screen.display_offset() as f32 + part);
        window.frame(&mut app);
    }
    let between = seen.iter().filter(|r| r.fract() != 0.0).count();
    assert!(between >= 4, "frames between whole rows, drawn shifted: {seen:?}");
    assert!(seen.windows(2).all(|w| w[1] >= w[0]), "one way only: {seen:?}");
    assert_eq!(offset(&app), 3, "and three rows when it arrives");
    // Arrived, a frame publishes nothing: the window goes back to idle.
    let messages = window.send(&mut app, vec![]);
    assert!(messages.is_empty(), "nothing after it arrives: {messages:?}");
}

/// What a terminal glide costs the window thread a frame (the events, the update, the view
/// rebuilt and drawn into layers, the grid's bands painted again), against an idle terminal,
/// which draws no frame. Recorded in docs/performance.md.
#[test]
#[ignore = "a measurement, not a check"]
fn perf_terminal_glide() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    conversation(&mut app);
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    window.draw(&app);
    let mut frames = 0u32;
    let mut spent = std::time::Duration::ZERO;
    let mut bands = 0;
    for notch in 0..20 {
        let y = if notch % 2 == 0 { 1.0 } else { -1.0 };
        let drawn = app.attached["a"].cache.drawn();
        let started = std::time::Instant::now();
        window.wheel(&mut app, ScrollDelta::Lines { x: 0.0, y });
        window.draw(&app);
        for _ in 0..9 {
            window.frame(&mut app);
            window.draw(&app);
        }
        spent += started.elapsed();
        bands += app.attached["a"].cache.drawn() - drawn;
        frames += 10;
    }
    let per = spent.as_secs_f64() * 1000.0 / f64::from(frames);
    let bands = bands as f64 / f64::from(frames);
    println!(
        "terminal glide: {per:.2} ms a frame, {bands:.1} bands painted a frame, {:.1} % of a core at 60 Hz",
        per * 60.0 / 10.0
    );
}

#[test]
fn output_below_a_pane_scrolled_into_its_history_paints_no_row_again() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    conversation(&mut app);
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    window.wheel(&mut app, ScrollDelta::Lines { x: 0.0, y: 1.0 });
    window.glide_out(&mut app);
    window.draw(&app);
    let drawn = app.attached["a"].cache.drawn();
    for i in 0..5 {
        feed(&mut app, format!("salida {i}\r\n").as_bytes());
        window.frame(&mut app);
        window.draw(&app);
    }
    assert_eq!(offset(&app), 8, "the view stays on the rows it showed");
    assert_eq!(app.attached["a"].cache.drawn(), drawn, "and keeps their drawing");
}

#[test]
fn a_touchpad_part_way_through_a_row_moves_the_drawn_rows_without_painting_them() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    conversation(&mut app);
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    window.draw(&app);
    let drawn = app.attached["a"].cache.drawn();
    let quarter = app.metrics.cell_h / 4.0;
    for _ in 0..3 {
        window.wheel(&mut app, ScrollDelta::Pixels { x: 0.0, y: quarter });
        window.draw(&app);
    }
    assert_eq!(offset(&app), 0, "still on the live screen's rows");
    assert!(app.term_marks(Surface::Pane(app.focus), "a").shift > 0.0, "drawn moved down");
    assert_eq!(app.attached["a"].cache.drawn(), drawn, "the bands kept their drawing");
}

/// What a frame costs while the program prints a line a frame and the pane is scrolled into
/// its history: held still, then gliding a notch at a time. Recorded in docs/performance.md.
#[test]
#[ignore = "a measurement, not a check"]
fn perf_terminal_history_while_printing() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    conversation(&mut app);
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    for _ in 0..10 {
        window.wheel(&mut app, ScrollDelta::Lines { x: 0.0, y: 1.0 });
    }
    window.glide_out(&mut app);
    window.draw(&app);
    let mut printed = 0;
    let mut measure = |app: &mut App, window: &mut Window, glide: bool| {
        let drawn = app.attached["a"].cache.drawn();
        let started = std::time::Instant::now();
        for frame in 0..200 {
            feed(app, format!("salida {printed}\r\n").as_bytes());
            printed += 1;
            if glide && frame % 10 == 0 {
                let y = if frame % 20 == 0 { 1.0 } else { -1.0 };
                window.wheel(app, ScrollDelta::Lines { x: 0.0, y });
            } else {
                window.frame(app);
            }
            window.draw(app);
        }
        let per = started.elapsed().as_secs_f64() * 1000.0 / 200.0;
        let bands = (app.attached["a"].cache.drawn() - drawn) as f64 / 200.0;
        (per, bands)
    };
    let (still, still_bands) = measure(&mut app, &mut window, false);
    let (glide, glide_bands) = measure(&mut app, &mut window, true);
    assert!(offset(&app) > 0, "still in the history");
    println!(
        "history while printing: still {still:.2} ms a frame, {still_bands:.1} bands; \
         gliding {glide:.2} ms a frame, {glide_bands:.1} bands"
    );
}

/// What a typed letter costs once its echo arrives, as Claude Code draws it: the prompt row
/// and the rows under it written again in one synchronized update, only the prompt changed.
#[test]
#[ignore = "a measurement, not a check"]
fn perf_terminal_typing() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    conversation(&mut app);
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    window.draw(&app);
    let rule = "─".repeat(78);
    let mut prompt = String::from("> ");
    let drawn = app.attached["a"].cache.drawn();
    let started = std::time::Instant::now();
    for i in 0..200 {
        prompt.push(char::from(b'a' + (i % 26) as u8));
        let echo = format!(
            "\x1b[?2026h\x1b[20;1H{rule}\r\n{prompt}\x1b[K\r\n{rule}\r\n  ? for shortcuts\x1b[K\
             \x1b[21;{}H\x1b[?2026l",
            prompt.chars().count() + 1
        );
        feed(&mut app, echo.as_bytes());
        if prompt.len() > 70 {
            prompt.truncate(2);
        }
        window.frame(&mut app);
        window.draw(&app);
    }
    let per = started.elapsed().as_secs_f64() * 1000.0 / 200.0;
    let bands = (app.attached["a"].cache.drawn() - drawn) as f64 / 200.0;
    println!("typing: {per:.2} ms a frame, {bands:.1} bands painted a frame");
}

#[test]
fn a_touchpad_stream_scrolls_every_event_across_the_live_screen_edge() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    conversation(&mut app);
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    let row = app.metrics.cell_h;
    for _ in 0..10 {
        window.wheel(&mut app, ScrollDelta::Pixels { x: 0.0, y: row });
    }
    assert_eq!(offset(&app), 10, "ten rows of travel, ten rows up");
    for _ in 0..10 {
        window.wheel(&mut app, ScrollDelta::Pixels { x: 0.0, y: -row });
    }
    assert_eq!(offset(&app), 0);
}

#[test]
fn claude_codes_fullscreen_mode_hears_the_wheel_and_the_touchpad() {
    let (mut app, fake) = two_tabs();
    shown(&mut app);
    // Fullscreen: the alternate screen with every mouse mode and SGR reports.
    feed(&mut app, b"\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h> ");
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    let before = fake.said().len();
    for _ in 0..3 {
        window.wheel(&mut app, ScrollDelta::Lines { x: 0.0, y: 1.0 });
    }
    let wheel: Vec<String> =
        fake.said()[before..].iter().filter(|s| s.contains("[<64;")).cloned().collect();
    assert_eq!(wheel.len(), 3, "one wheel-up report per notch: {:?}", fake.said());
    let row = app.metrics.cell_h;
    for _ in 0..6 {
        window.wheel(&mut app, ScrollDelta::Pixels { x: 0.0, y: -row });
    }
    let down = fake.said().iter().filter(|s| s.contains("[<65;")).count();
    assert_eq!(down, 2, "six rows of touchpad travel are two wheel steps");
}

/// The SGR report a test sees: button, column and row from one, and whether it was a press.
fn sgr(said: &str) -> Option<(u32, u32, u32, bool)> {
    let body = said.strip_prefix("input a \x1b[<")?;
    let pressed = body.ends_with('M');
    let mut parts = body.trim_end_matches(['M', 'm']).split(';').map(|p| p.parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??, pressed))
}

#[test]
fn selecting_in_claude_codes_prompt_reaches_it_and_backspace_then_deletes_it() {
    let (mut app, fake) = two_tabs();
    shown(&mut app);
    // Claude Code's prompt with mouse support: its cursor shown where the text ends.
    feed(&mut app, b"\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h");
    feed(&mut app, b"\x1b[20;1H> borrar todo esto\x1b[?25h");
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    window.button(&mut app, true);
    let cell = app.metrics.cell_w;
    window.point(&mut app, Point::new(INSIDE.x + 2.0 * cell, INSIDE.y));
    window.point(&mut app, Point::new(INSIDE.x + 5.0 * cell, INSIDE.y));
    window.button(&mut app, false);
    let reports: Vec<_> = fake.said().iter().filter_map(|s| sgr(s)).collect();
    let pressed = reports.iter().find(|r| r.0 == 0 && r.3).copied();
    let (_, col, row, _) = pressed.unwrap_or_else(|| panic!("a press report: {:?}", fake.said()));
    let drags: Vec<_> = reports.iter().filter(|r| r.0 == 32).map(|r| (r.1, r.2)).collect();
    assert_eq!(drags, [(col + 2, row), (col + 5, row)], "drag reports with the button held");
    let release = reports.iter().find(|r| r.0 == 0 && !r.3).map(|r| (r.1, r.2));
    assert_eq!(release, Some((col + 5, row)), "the release where the drag ended");
    assert!(app.attached["a"].screen.selection_text().is_none(), "the window selected nothing");
    // Claude Code copies what was selected with OSC 52, its copy on select.
    let copy = hangar_client::Event::Copy { session: "a".into(), text: "todo".into() };
    let messages = vec![Message::Daemon(vec![copy])];
    for message in messages {
        let task = app.update(message);
        window.take(task);
    }
    assert_eq!(window.copied, ["todo"], "the clipboard holds what Claude Code copied");
    let before = fake.said().len();
    press(&mut app, keyboard::Key::Named(Named::Backspace), None, keyboard::Modifiers::empty());
    assert_eq!(fake.said()[before..], ["input a \x7f"], "Backspace reaches Claude Code");
}

#[test]
fn a_release_outside_the_window_ends_the_drag_where_the_pointer_last_was() {
    let (mut app, fake) = two_tabs();
    shown(&mut app);
    feed(&mut app, b"\x1b[?1049h\x1b[?1002h\x1b[?1006h> texto");
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    window.button(&mut app, true);
    let cell = app.metrics.cell_w;
    window.point(&mut app, Point::new(INSIDE.x + 3.0 * cell, INSIDE.y));
    window.cursor = mouse::Cursor::Unavailable;
    window.button(&mut app, false);
    let reports: Vec<_> = fake.said().iter().filter_map(|s| sgr(s)).collect();
    let (_, col, row, _) = reports[0];
    let release = reports.iter().find(|r| !r.3).map(|r| (r.1, r.2));
    assert_eq!(release, Some((col + 3, row)), "not at the top left corner");
}

#[test]
fn dragging_past_the_edge_in_a_program_with_the_mouse_reports_instead_of_selecting() {
    let (mut app, fake) = two_tabs();
    shown(&mut app);
    for i in 0..60 {
        feed(&mut app, format!("{i}\r\n").as_bytes());
    }
    feed(&mut app, b"\x1b[?1002h\x1b[?1006h> ");
    let mut window = Window::new(&mut app);
    window.point(&mut app, INSIDE);
    window.button(&mut app, true);
    window.point(&mut app, Point::new(INSIDE.x, 10.0));
    assert_eq!(offset(&app), 0, "the view stays where the program draws");
    assert!(app.attached["a"].screen.selection_text().is_none());
    let reports: Vec<_> = fake.said().iter().filter_map(|s| sgr(s)).collect();
    assert!(reports.iter().any(|r| r.0 == 32 && r.2 == 1), "a drag report on the top row");
}

#[test]
fn ctrl_held_over_a_link_survives_its_tooltip_and_ctrl_click_opens_it() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    feed(&mut app, b"\x1b]8;;https://a.io/x\x07");
    for _ in 0..800 {
        feed(&mut app, b"enlace ");
    }
    feed(&mut app, b"\x1b]8;;\x07");
    let mut window = Window::new(&mut app);
    let ctrl = iced::Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::CTRL));
    window.point(&mut app, INSIDE);
    let said = window.send(&mut app, vec![ctrl]);
    assert!(app.hover_link.is_some(), "Ctrl shows the link: {said:?} {:?}", app.grids);
    let seq = app.link_seq;
    let _ = app.update(Message::LinkTip(seq));
    window.frame(&mut app);
    let opened = window.button(&mut app, true);
    let select = opened.iter().find_map(|m| match m {
        Message::Mouse(_, Mouse::Select { ctrl, .. }) => Some(*ctrl),
        _ => None,
    });
    assert_eq!(select, Some(true), "the click still knows Ctrl is held: {opened:?}");
}

#[test]
fn a_bell_flashes_a_tab_the_person_is_not_typing_in_and_then_stops() {
    let (mut app, fake) = two_tabs();
    shown(&mut app);
    let bell = |id: &str| Message::Daemon(vec![hangar_client::Event::Bell { session: id.into() }]);
    let _ = app.update(bell("a"));
    assert!(!app.ringing("a"), "the terminal with the keyboard does not flash");
    let _ = app.update(bell("b"));
    assert!(app.ringing("b"), "the other tab of the worktree flashes");
    let first = app.term.bell_seq;
    let _ = app.update(bell("b"));
    let _ = app.update(Message::BellEnd("b".into(), first));
    assert!(app.ringing("b"), "an older bell's timer leaves the newer one");
    let _ = app.update(Message::BellEnd("b".into(), app.term.bell_seq));
    assert!(!app.ringing("b"));
    assert!(fake.said().iter().all(|s| !s.starts_with("input")), "the bell is silent");
}

#[test]
fn the_find_bar_searches_new_output_on_a_worker_and_keeps_up() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    for i in 0..300 {
        feed(&mut app, format!("linea {i}\r\n").as_bytes());
    }
    let mut window = Window::new(&mut app);
    let _ = app.update(Message::Run(crate::keymap::Action::FindInTerminal));
    for c in ["z", "e", "t", "a"] {
        press(&mut app, keyboard::Key::Character(c.into()), Some(c), keyboard::Modifiers::empty());
    }
    let seq = app.find.as_ref().map(|f| f.seq).unwrap_or_default();
    let _ = app.update(Message::FindRun(seq));
    assert!(app.find.as_ref().is_some_and(|f| f.matches.is_empty()));
    feed(&mut app, b"zeta uno\r\nzeta dos\r\n");
    drop(app.update(Message::Daemon(Vec::new())));
    assert!(app.find.as_ref().is_some_and(|f| !f.searching), "not before 250 ms");
    if let Some(find) = app.find.as_mut() {
        find.searched = None;
    }
    let refind = app.update(Message::Daemon(Vec::new()));
    assert!(app.find.as_ref().is_some_and(|f| f.searching), "the search left the window");
    let found = window.take(refind);
    assert!(found.iter().any(|m| matches!(m, Message::FindFound(..))), "{found:?}");
    for message in found {
        let _ = app.update(message);
    }
    let find = app.find.as_ref().expect("the bar is open");
    assert_eq!((find.matches.len(), find.searching), (2, false), "both new lines are found");
}

/// A key press as the window's subscription delivers it, and the task it gave.
fn key_task(app: &mut App, c: &str, modifiers: keyboard::Modifiers) -> Task<Message> {
    let key = keyboard::Key::Character(c.to_lowercase().into());
    let event = keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: keyboard::Key::Character(c.into()),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: Some(c.into()),
        repeat: false,
    };
    app.update(Message::Key(event))
}

fn arrow(app: &mut App, up: bool) {
    let key = keyboard::Key::Named(if up { Named::ArrowUp } else { Named::ArrowDown });
    press(app, key, None, keyboard::Modifiers::CTRL);
}

/// The text of the view's top row.
fn top_row(app: &App) -> String {
    let row = app.attached["a"].view.rows.first().cloned().unwrap_or_default();
    row.iter().map(|g| g.c).collect::<String>().trim_end().to_string()
}

#[test]
fn the_link_picker_labels_each_link_and_opens_or_copies_the_one_typed() {
    let (mut app, fake) = two_tabs();
    shown(&mut app);
    feed(&mut app, b"https://a.io/uno y https://a.io/dos\r\ny https://a.io/tres\r\n$ ");
    let mut window = Window::new(&mut app);
    let ctrl_shift = keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT;
    drop(key_task(&mut app, "J", ctrl_shift));
    let labels: Vec<String> = app.picker_labels("a").into_iter().map(|(_, l)| l).collect();
    assert_eq!(labels, ["a", "s", "d"], "three links, three letters");
    let marks = app.term_marks(Surface::Pane(app.focus), "a");
    assert_eq!(marks.labels.len(), 3, "drawn over the terminal");
    let opened = key_task(&mut app, "s", keyboard::Modifiers::empty());
    let messages = window.take(opened);
    assert!(
        messages.iter().any(|m| matches!(m, Message::OpenUrl(u) if u == "https://a.io/dos")),
        "{messages:?}"
    );
    assert!(app.term.picker.is_none(), "it closes once a link is chosen");
    let _ = app.update(Message::Run(crate::keymap::Action::LinkPicker));
    let copied = key_task(&mut app, "D", keyboard::Modifiers::SHIFT);
    window.take(copied);
    assert_eq!(window.copied, ["https://a.io/tres"], "Shift copies instead");
    let _ = app.update(Message::Run(crate::keymap::Action::LinkPicker));
    press(&mut app, keyboard::Key::Named(Named::Escape), None, keyboard::Modifiers::empty());
    assert!(app.term.picker.is_none(), "Esc cancels");
    assert!(fake.said().iter().all(|s| !s.starts_with("input")), "no letter reached the shell");
}

#[test]
fn ctrl_up_and_down_jump_between_the_prompts_the_shell_marked() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    for n in 0..3 {
        feed(&mut app, format!("\x1b]133;A\x07$ comando {n}\r\n\x1b]133;C\x07").as_bytes());
        for i in 0..40 {
            feed(&mut app, format!("salida {i}\r\n").as_bytes());
        }
        feed(&mut app, format!("\x1b]133;D;{n}\x07").as_bytes());
    }
    feed(&mut app, b"$ ");
    arrow(&mut app, true);
    assert_eq!(top_row(&app), "$ comando 2", "the newest prompt at the top");
    arrow(&mut app, true);
    assert_eq!(top_row(&app), "$ comando 1");
    arrow(&mut app, false);
    assert_eq!(top_row(&app), "$ comando 2");
    arrow(&mut app, false);
    assert_eq!(offset(&app), 0, "past the last one, the live screen");
    let failed = app.term_marks(Surface::Pane(app.focus), "a").commands;
    let flags: Vec<bool> = failed.iter().map(|(_, f)| *f).collect();
    assert_eq!(flags, [false, true, true], "the scrollbar marks the failed commands");
}

#[test]
fn ctrl_up_walks_claude_codes_conversation_by_the_persons_messages() {
    let (mut app, fake) = two_tabs();
    shown(&mut app);
    for said in ["primero", "segundo"] {
        feed(&mut app, format!("\x1b[48;5;237m> {said}\x1b[0m\r\n").as_bytes());
        for i in 0..40 {
            feed(&mut app, format!("respuesta {i} con > dentro\r\n").as_bytes());
        }
    }
    arrow(&mut app, true);
    assert_eq!(top_row(&app), "> segundo");
    arrow(&mut app, true);
    assert_eq!(top_row(&app), "> primero");
    assert!(fake.said().is_empty(), "the keys never reached Claude Code");
    // On the alternate screen Ctrl+Up is the program's.
    feed(&mut app, b"\x1b[?1049h");
    arrow(&mut app, true);
    assert_eq!(fake.said().len(), 1, "sent to the program: {:?}", fake.said());
}

#[test]
fn a_relative_path_follows_the_folder_the_shell_said_with_osc_7() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    // On Windows a folder with no drive letter is refused as not on this machine's disks.
    let (said, folder) = if cfg!(windows) {
        ("/C:/otra%20carpeta", "/C:/otra carpeta")
    } else {
        ("/tmp/otra%20carpeta", "/tmp/otra carpeta")
    };
    let osc = format!("\x1b]7;file://pc{said}\x07error en app.rs:3\r\n");
    feed(&mut app, osc.as_bytes());
    let (_, unchecked) = app.link_at("a", 0, 11);
    let wanted = PathBuf::from(super::window::shell_folder(folder)).join("app.rs");
    assert_eq!(unchecked, [wanted], "looked up in the shell's folder, not the worktree");
    assert_eq!(super::window::shell_folder("/C:/x"), "C:/x");
}

#[test]
fn a_multi_line_paste_is_bracketed_and_shift_page_up_scrolls_a_page() {
    let (mut app, fake) = two_tabs();
    shown(&mut app);
    for i in 0..100 {
        feed(&mut app, format!("{i}\r\n").as_bytes());
    }
    feed(&mut app, b"\x1b[?2004h$ ");
    let _ = app.update(Message::Paste(Some("uno\ndos".into())));
    let pasted = fake.said().last().cloned().unwrap_or_default();
    assert!(pasted.contains("\x1b[200~") && pasted.contains("\x1b[201~"), "{pasted:?}");
    press(&mut app, keyboard::Key::Named(Named::PageUp), None, keyboard::Modifiers::SHIFT);
    assert_eq!(offset(&app), 23, "a page is the screen less one row");
    press(&mut app, keyboard::Key::Named(Named::PageDown), None, keyboard::Modifiers::SHIFT);
    assert_eq!(offset(&app), 0);
}

#[test]
fn a_sleeping_session_says_so_and_enter_wakes_it_without_typing() {
    let (mut app, fake) = two_tabs();
    shown(&mut app);
    if let Some(attached) = app.attached.get_mut("a") {
        attached.asleep = true;
    }
    let note = "Sesión dormida. Enter, o un clic en su tarjeta, retoma la conversación.";
    assert!(ui(&app).find(note).is_ok(), "the note is on the terminal");
    press(&mut app, keyboard::Key::Named(Named::Enter), Some("\r"), keyboard::Modifiers::empty());
    let said = fake.said();
    assert!(said.iter().all(|s| !s.starts_with("input ")), "Enter types nothing: {said:?}");
    assert!(said.contains(&"wake a".to_string()), "Enter asks the daemon to wake it: {said:?}");
}

#[test]
fn a_double_click_selects_a_word_and_a_triple_click_its_line() {
    let (mut app, _) = two_tabs();
    shown(&mut app);
    let mut window = Window::new(&mut app);
    let size = app.grids.get(&app.focus).copied().expect("the pane sized its grid");
    // Every row the same words, so the pointer is on one wherever the pane lands.
    let row = "palabras ".repeat(usize::from(size.cols) / 9 + 1);
    let row: String = row.chars().take(usize::from(size.cols)).collect();
    for _ in 0..size.rows {
        feed(&mut app, format!("{row}\r\n").as_bytes());
    }
    window.point(&mut app, INSIDE);
    for clicks in 1..=3 {
        window.button(&mut app, true);
        window.button(&mut app, false);
        let selected = app.attached["a"].screen.selection_text().unwrap_or_default();
        match clicks {
            2 => assert_eq!(selected, "palabras", "a word"),
            3 => assert!(selected.trim_end().len() > 40, "the whole line: {selected:?}"),
            _ => {}
        }
    }
}

#[test]
fn a_session_left_on_its_conversation_opens_on_it_after_a_restart() {
    let (mut app, _) = two_tabs();
    let record: hangar_proto::SessionRecord =
        serde_json::from_str(r#"{"id":"a","cwd":"/w/hangar/x","chatting":true}"#)
            .expect("a saved record");
    let sessions = hangar_client::Event::Sessions {
        id: None,
        snapshot: app.snapshot.clone(),
        records: vec![record],
        details: Vec::new(),
        quiet: None,
    };
    let _ = app.update(Message::Daemon(vec![sessions]));
    assert!(app.chat_on("a"), "the record says it was left on the conversation");
    assert!(!app.chat_on("b"));
}

#[test]
fn a_file_opened_twice_keeps_one_tab_and_the_tabs_go_with_their_session() {
    let (mut app, _) = two_tabs();
    let folder = std::env::temp_dir().join(format!("hangar-next-tabs-{}", std::process::id()));
    std::fs::create_dir_all(&folder).ok();
    let file = folder.join("app.rs");
    std::fs::write(&file, "fn main() {}\n").ok();
    app.snapshot.sessions[0].folder = folder.clone();
    let _ = app.open_file(Some("a"), &file, Some(1), None, false);
    let _ = app.open_file(Some("a"), &file, Some(1), None, false);
    let tabs = app.ides.get("a").map(|ide| ide.tabs.len());
    assert_eq!(tabs, Some(1), "the second open focuses the first tab");
    let left = vec![app.snapshot.sessions[1].clone()];
    app.prune_tabs(&left);
    assert!(app.ides.get("a").is_none(), "a closed session's code view goes with it");
    std::fs::remove_dir_all(&folder).ok();
}
