//! Scrolling chat mode with the wheel and the touchpad through a window that keeps its widget
//! state between frames, the way the runtime does: each frame rebuilds the view on the last
//! frame's cache, runs the messages through `update`, and applies the widget operations the
//! returned tasks ask for.

use super::chat::ChatMsg;
use super::ui_tests_chat::{Scratch, answered, chatting, said};
use super::*;
use iced_test::runtime::futures::futures::{FutureExt, StreamExt};
use iced_test::runtime::{UserInterface, task, user_interface};

/// What a frame left for the next one: messages that rebuild the window, or none and the
/// widgets' own request for another frame.
#[derive(Debug, PartialEq)]
pub(super) enum Redraw {
    Updated,
    Asked(iced::window::RedrawRequest),
}

/// A window of a given size over an [`App`], keeping its widget state across frames.
pub(super) struct Window {
    cache: Option<user_interface::Cache>,
    renderer: iced::Renderer,
    size: iced::Size,
    cursor: iced::mouse::Cursor,
    /// The time of the last frame, a screen's 16 ms after the one before.
    clock: iced::time::Instant,
    /// The turns the last frame measured.
    measured: Vec<hangar_chat::TurnId>,
}

impl Window {
    pub(super) fn new(app: &App, width: f32, height: f32) -> Window {
        use iced::advanced::renderer::Headless;
        // A simulator loads the fonts into the shared font system.
        drop(super::ui_tests::ui(app));
        let renderer = iced_test::runtime::futures::futures::executor::block_on(
            iced::Renderer::new(UI, iced::Pixels(16.0), None),
        )
        .expect("a headless renderer");
        Window {
            cache: Some(user_interface::Cache::default()),
            renderer,
            size: iced::Size::new(width, height),
            cursor: iced::mouse::Cursor::Unavailable,
            clock: iced::time::Instant::now(),
            measured: Vec::new(),
        }
    }

    pub(super) fn point_at(&mut self, at: Point) {
        self.cursor = iced::mouse::Cursor::Available(at);
    }

    /// One frame: `events` go through the view, then the frame is drawn, and what they
    /// produce goes through `update`.
    pub(super) fn frame(&mut self, app: &mut App, events: Vec<iced::Event>) -> Redraw {
        let next = self.clock + std::time::Duration::from_millis(16);
        self.clock = next.max(iced::time::Instant::now());
        let mut events = events;
        events.push(iced::Event::Window(iced::window::Event::RedrawRequested(self.clock)));
        let mut messages = Vec::new();
        let redraw = {
            let cache = self.cache.take().expect("a cache");
            let mut ui = UserInterface::build(app.view(), self.size, cache, &mut self.renderer);
            if let iced::mouse::Cursor::Available(position) = self.cursor {
                events.insert(0, iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }));
            }
            let (state, _) = ui.update(
                &events,
                self.cursor,
                &mut self.renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            self.cache = Some(ui.into_cache());
            match state {
                user_interface::State::Updated { redraw_request, .. } if messages.is_empty() => {
                    Redraw::Asked(redraw_request)
                }
                _ => Redraw::Updated,
            }
        };
        self.measured.clear();
        for message in messages {
            if let Message::Chat(ChatMsg::Measured(_, _, turn, _)) = &message {
                self.measured.push(*turn);
            }
            self.message(app, message);
        }
        redraw
    }

    /// Runs `message` through `update` and applies what its task does at once: widget
    /// operations and the messages it outputs. Futures that wait are left out.
    pub(super) fn message(&mut self, app: &mut App, message: Message) {
        let mut queue = vec![message];
        let mut rounds = 0;
        while let Some(message) = queue.pop() {
            rounds += 1;
            assert!(rounds < 500, "update keeps producing messages");
            let Some(mut stream) = task::into_stream(app.update(message)) else { continue };
            while let Some(Some(action)) = stream.next().now_or_never() {
                match action {
                    iced_test::runtime::Action::Output(message) => queue.push(message),
                    iced_test::runtime::Action::Widget(operation) => self.operate(app, operation),
                    _ => {}
                }
            }
        }
    }

    fn operate(&mut self, app: &App, operation: Box<dyn iced::advanced::widget::Operation + Send>) {
        use iced::advanced::widget::operation::Outcome;
        let cache = self.cache.take().expect("a cache");
        let mut ui = UserInterface::build(app.view(), self.size, cache, &mut self.renderer);
        let mut operation = Some(operation);
        while let Some(mut current) = operation.take() {
            ui.operate(&self.renderer, &mut current);
            if let Outcome::Chain(next) = current.finish() {
                operation = Some(next);
            }
        }
        self.cache = Some(ui.into_cache());
    }

    /// Draws the window into the renderer's layers, as the runtime does after an update.
    fn draw(&mut self, app: &App) {
        let cache = self.cache.take().expect("a cache");
        let mut ui = UserInterface::build(app.view(), self.size, cache, &mut self.renderer);
        let bounds = iced::Rectangle::new(Point::ORIGIN, self.size);
        iced::advanced::Renderer::reset(&mut self.renderer, bounds);
        let style = iced::advanced::renderer::Style { text_color: iced::Color::WHITE };
        ui.draw(&mut self.renderer, &app.theme(), &style, self.cursor);
        self.cache = Some(ui.into_cache());
    }

    /// The chat list's offset from its end, as it last reported it.
    pub(super) fn offset(&mut self, app: &mut App) -> f32 {
        app.chats.get("a").map(|c| c.scroll.offset).unwrap_or_default()
    }
}

/// A conversation of 60 turns, long enough to overflow any window.
fn long_chat() -> (App, Scratch) {
    let mut lines = Vec::new();
    for n in 0..30 {
        lines.push(said(&format!("pregunta {n}")));
        lines.push(answered(&format!("respuesta {n}\n\nCon un segundo párrafo para la {n}.")));
    }
    chatting(&lines)
}

fn wheel(delta: iced::mouse::ScrollDelta) -> iced::Event {
    iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta })
}

fn lines(y: f32) -> iced::Event {
    wheel(iced::mouse::ScrollDelta::Lines { x: 0.0, y })
}

fn pixels(y: f32) -> iced::Event {
    wheel(iced::mouse::ScrollDelta::Pixels { x: 0.0, y })
}

/// Lets the window settle, past the end of any glide: frames with no input, a tick every
/// few of them.
fn settle(window: &mut Window, app: &mut App) {
    for n in 0..14 {
        window.frame(app, vec![]);
        if n % 4 == 0 {
            window.message(app, Message::Tick);
        }
    }
}

#[test]
fn the_wheel_scrolls_a_chat_up_and_it_stays_there() {
    let cases = [(1280.0, 800.0), (1920.0, 1080.0)]
        .into_iter()
        .flat_map(|size| [false, true].into_iter().map(move |w| (size, w)))
        .flat_map(|case| [false, true].into_iter().map(move |r| (case, r)))
        .flat_map(|case| [false, true].into_iter().map(move |x| (case, x)));
    for ((((width, height), working), hide_rails), across) in cases {
        {
            let (mut app, _scratch) = long_chat();
            if working {
                app.snapshot.sessions[0].state = "working".into();
            }
            app.local.settings.chat.hide_rails = hide_rails;
            let mut window = Window::new(&app, width, height);
            settle(&mut window, &mut app);
            // Over the messages, or near the window's right edge, over a rail or the gutter.
            let x = if across { width - 60.0 } else { width / 2.0 + 120.0 };
            window.point_at(Point::new(x, height / 2.0));
            window.frame(&mut app, vec![lines(3.0)]);
            let at = format!("{width}x{height}, working {working}, no rails {hide_rails}, x {x}");
            let first = window.offset(&mut app);
            assert!(first > 0.0 && first < 180.0, "{at}: the notch starts moving ({first})");
            settle(&mut window, &mut app);
            let after_wheel = window.offset(&mut app);
            assert!((after_wheel - 180.0).abs() < 0.5, "{at}: a notch is 3 lines ({after_wheel})");
            window.frame(&mut app, vec![lines(3.0)]);
            settle(&mut window, &mut app);
            let twice = window.offset(&mut app);
            assert!(twice > after_wheel + 100.0, "{at}: a second notch goes further ({twice})");
            window.frame(&mut app, vec![pixels(40.0)]);
            // A move right after another is reported a few frames later.
            settle(&mut window, &mut app);
            let touchpad = window.offset(&mut app);
            assert!(touchpad > twice, "{at}: the touchpad too ({twice} then {touchpad})");
        }
    }
}

#[test]
fn opening_the_search_keeps_where_the_list_was() {
    let (mut app, _scratch) = long_chat();
    let mut window = Window::new(&app, 1280.0, 800.0);
    settle(&mut window, &mut app);
    window.point_at(Point::new(760.0, 400.0));
    window.frame(&mut app, vec![lines(3.0)]);
    settle(&mut window, &mut app);
    let before = window.offset(&mut app);
    window.message(&mut app, Message::Chat(super::chat::ChatMsg::SearchOpen));
    settle(&mut window, &mut app);
    window.frame(&mut app, vec![lines(3.0)]);
    settle(&mut window, &mut app);
    let after = window.offset(&mut app);
    assert!(after > before + 100.0, "the next notch goes on from {before} ({after})");
}

#[test]
fn a_notch_glides_frame_by_frame_and_the_touchpad_does_not() {
    let (mut app, _scratch) = long_chat();
    let mut window = Window::new(&app, 1280.0, 800.0);
    settle(&mut window, &mut app);
    window.point_at(Point::new(760.0, 400.0));
    window.frame(&mut app, vec![lines(1.0)]);
    let mut seen = vec![window.offset(&mut app)];
    for _ in 0..12 {
        window.frame(&mut app, vec![]);
        seen.push(window.offset(&mut app));
    }
    let last = seen[seen.len() - 1];
    let between = seen.iter().filter(|o| **o > 0.0 && **o < 59.5).count();
    assert!(between >= 4, "it passes through frames on the way: {seen:?}");
    assert!(seen.windows(2).all(|w| w[1] >= w[0]), "one way only: {seen:?}");
    assert!((last - 60.0).abs() < 0.5, "a line is 60 px: {seen:?}");
    let idle = window.frame(&mut app, vec![]);
    let next_frame = Redraw::Asked(iced::window::RedrawRequest::NextFrame);
    assert!(idle != Redraw::Updated && idle != next_frame, "arrived, it asks for no frame");
    window.frame(&mut app, vec![pixels(25.0)]);
    let moved = window.offset(&mut app) - last;
    assert!((moved - 25.0).abs() < 0.5, "touchpad pixels move it at once, 1:1 ({moved})");
}

/// What a glide costs the window thread: each of its frames (the events, the update, the
/// view rebuilt and drawn into layers), against an idle window, which draws no frame at all.
/// Recorded in docs/performance.md.
#[test]
#[ignore = "a measurement, not a check"]
fn perf_chat_glide() {
    let (mut app, _scratch) = long_chat();
    let mut window = Window::new(&app, 1440.0, 900.0);
    settle(&mut window, &mut app);
    window.point_at(Point::new(800.0, 450.0));
    let mut frames = 0u32;
    let mut spent = std::time::Duration::ZERO;
    for notch in 0..20 {
        let started = std::time::Instant::now();
        let y = if notch % 2 == 0 { 3.0 } else { -3.0 };
        window.frame(&mut app, vec![lines(y)]);
        window.draw(&app);
        for _ in 0..9 {
            window.frame(&mut app, vec![]);
            window.draw(&app);
        }
        spent += started.elapsed();
        frames += 10;
    }
    let per = spent.as_secs_f64() * 1000.0 / f64::from(frames);
    println!("chat glide: {per:.2} ms a frame, {:.1} % of a core at 60 Hz", per * 60.0 / 10.0);
}

#[test]
fn a_turn_that_stays_drawn_while_the_list_scrolls_is_not_measured_again() {
    let (mut app, _scratch) = long_chat();
    let mut window = Window::new(&app, 1280.0, 800.0);
    settle(&mut window, &mut app);
    window.point_at(Point::new(760.0, 400.0));
    let pass = |window: &mut Window, app: &mut App, y: f32| {
        let mut measured = Vec::new();
        for _ in 0..10 {
            window.frame(app, vec![lines(y)]);
            measured.extend(window.measured.iter().copied());
            for _ in 0..12 {
                window.frame(app, vec![]);
                measured.extend(window.measured.iter().copied());
            }
        }
        measured
    };
    let first = pass(&mut window, &mut app, 3.0);
    assert!(!first.is_empty(), "the turns coming into view are measured");
    // Back down, each turn comes into view once, and one that stays drawn keeps its state.
    let down = pass(&mut window, &mut app, -3.0);
    let mut seen = std::collections::HashSet::new();
    let again: Vec<_> = down.iter().filter(|t| !seen.insert(**t)).collect();
    assert!(again.is_empty(), "measured twice in one pass: {again:?} of {down:?}");
}

#[test]
fn a_list_resting_near_the_pills_line_does_not_blink_it() {
    let (mut app, _scratch) = long_chat();
    let content = 5000.0;
    let mut shown = Vec::new();
    for offset in [200.0, 150.0, 170.0, 140.0, 165.0, 100.0, 175.0, 61.0, 40.0, 120.0, 0.0] {
        let scroll = super::chat::Scroll { offset, viewport: 600.0, content };
        let _ = app.update(Message::Chat(ChatMsg::Scrolled("a".into(), scroll)));
        shown.push(app.chats["a"].left_end.is_some());
    }
    let want = [true, true, true, true, true, true, true, true, false, false, false];
    assert_eq!(shown, want, "on far from the end, off only close to it");
}

/// One frame of a glide as the list reported it: offset from the end, content height, and
/// whether the "Ir al final" pill shows.
type Seen = (f32, f32, bool);

fn seen(app: &App) -> Seen {
    let chat = &app.chats["a"];
    (chat.scroll.offset, chat.scroll.content, chat.left_end.is_some())
}

#[test]
fn gliding_back_down_to_the_end_moves_one_way_and_the_pill_goes_once() {
    for working in [false, true] {
        let (mut app, _scratch) = long_chat();
        if working {
            app.snapshot.sessions[0].state = "working".into();
        }
        let mut window = Window::new(&app, 1280.0, 800.0);
        settle(&mut window, &mut app);
        window.point_at(Point::new(760.0, 400.0));
        for _ in 0..12 {
            window.frame(&mut app, vec![lines(3.0)]);
            for _ in 0..3 {
                window.frame(&mut app, vec![]);
            }
        }
        settle(&mut window, &mut app);
        let top = seen(&app);
        assert!(top.0 > 1500.0 && top.2, "scrolled up, the pill shows: {top:?}");
        // Quick notches down, past the end, one frame after another.
        let mut frames = vec![top];
        for n in 0..60 {
            let events = if n % 3 == 0 && n < 45 { vec![lines(-3.0)] } else { vec![] };
            window.frame(&mut app, events);
            frames.push(seen(&app));
        }
        let at = format!("working {working}: {frames:?}");
        assert!(frames.windows(2).all(|w| w[1].0 <= w[0].0 + 0.5), "one way only, {at}");
        assert_eq!(frames.last().map(|f| f.0), Some(0.0), "at the end, {at}");
        let flips = frames.windows(2).filter(|w| w[0].2 != w[1].2).count();
        assert_eq!(flips, 1, "the pill goes once, {at}");
        // At the end, more notches down and frames change nothing: no flicker.
        let end = seen(&app);
        for n in 0..20 {
            let events = if n % 4 == 0 { vec![lines(-3.0)] } else { vec![] };
            window.frame(&mut app, events);
            assert_eq!(seen(&app), end, "still at the end, working {working}");
        }
    }
}

/// A conversation whose last answer is long enough to fold, with its turn id.
fn chat_ending_long() -> (App, Scratch, hangar_chat::TurnId) {
    let mut lines = Vec::new();
    for n in 0..30 {
        lines.push(said(&format!("pregunta {n}")));
        lines.push(answered(&format!("respuesta {n}\n\nCon un segundo párrafo para la {n}.")));
    }
    lines.push(said("mapeá todo"));
    let long: Vec<String> = (0..117).map(|n| format!("- línea {n} del informe")).collect();
    lines.push(answered(&long.join("\n")));
    let (app, scratch) = chatting(&lines);
    let last = app.chats["a"].main.turns.last().expect("turns").id;
    (app, scratch, last)
}

#[test]
fn a_long_answer_opened_whole_scrolls_up_without_jumping_back() {
    let (mut app, _scratch, long) = chat_ending_long();
    let mut window = Window::new(&app, 1280.0, 800.0);
    settle(&mut window, &mut app);
    assert!(!app.chats["a"].main.turns.last().unwrap().folded.is_empty(), "it starts folded");
    window.message(&mut app, Message::Chat(ChatMsg::Unfold("a".into(), long)));
    settle(&mut window, &mut app);
    window.point_at(Point::new(760.0, 400.0));
    let mut seen = Vec::new();
    for _ in 0..40 {
        window.frame(&mut app, vec![lines(3.0)]);
        settle(&mut window, &mut app);
        let chat = &app.chats["a"];
        seen.push((chat.scroll.offset, chat.scroll.content));
    }
    let measured = app.chats["a"].main.heights().last().copied().unwrap_or_default();
    eprintln!("long turn kept as {measured} px; offsets and content: {seen:?}");
    assert!(seen.windows(2).all(|w| w[1].0 >= w[0].0), "one way only: {seen:?}");
    // Back at the end the turn is drawn and measured; the height kept while it was out of
    // view must be the same, or the list jumps when it turns into space.
    window.message(&mut app, Message::Chat(ChatMsg::End));
    settle(&mut window, &mut app);
    let real = app.chats["a"].main.heights().last().copied().unwrap_or_default();
    assert!((real - measured).abs() < 1.0, "kept {measured} px, drawn {real} px");
}

#[test]
fn every_turn_drawn_around_the_view_is_measured_even_off_screen() {
    let (mut app, _scratch) = long_chat();
    let mut window = Window::new(&app, 1280.0, 800.0);
    settle(&mut window, &mut app);
    let chat = &app.chats["a"];
    let thread = &chat.main;
    let (_, heights) = thread.items();
    let viewport = chat.scroll.viewport;
    let drawn: Vec<usize> =
        crate::chat::list::rows(&heights, chat.scroll.offset, viewport, super::chat::OVERDRAW)
            .into_iter()
            .filter_map(|row| match row {
                crate::chat::list::Row::Turn(at) => Some(at),
                crate::chat::list::Row::Gap(_) => None,
            })
            .collect();
    // A row drawn above the screen keeps the height it really has, so the list does not
    // jump when it turns into space.
    let unmeasured: Vec<usize> = drawn
        .iter()
        .copied()
        .filter(|at| !thread.heights.contains_key(&thread.turns[*at].id))
        .collect();
    assert!(drawn.len() > 3, "rows are drawn around the view: {drawn:?}");
    assert!(unmeasured.is_empty(), "drawn but never measured: {unmeasured:?} of {drawn:?}");
}

/// Reads what is appended to the transcript of conversation "a", as the worker does.
struct Arrivals {
    follower: hangar_chat::Follower,
    path: std::path::PathBuf,
}

impl Arrivals {
    fn new(app: &App) -> Arrivals {
        let path = app.local.sessions["a"].transcript.clone().expect("a transcript");
        let folder = path.parent().expect("in its folder").to_path_buf();
        let (follower, _) = hangar_chat::Follower::open(&path, &folder, 80, 400).expect("it opens");
        Arrivals { follower, path }
    }

    /// Appends `lines` to the transcript and hands what the follower reads to the window.
    fn arrive(&mut self, window: &mut Window, app: &mut App, lines: &[String]) {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&self.path).unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
        drop(file);
        let update = self.follower.poll().expect("it reads");
        let folder = self.path.parent().expect("in its folder").to_path_buf();
        let watch = crate::chat::worker::Watch {
            session: "a".into(),
            source: crate::chat::worker::Source::Session {
                transcript: self.path.clone(),
                cwd: folder.clone(),
                claude: None,
                statusline: folder,
            },
        };
        let event = crate::chat::worker::Event::Update(std::sync::Arc::new(update));
        window.message(app, Message::Chat(ChatMsg::Event(watch, event)));
    }
}

/// How far the top of the window is from the top of the conversation: it stays the same
/// while what he reads stays still.
fn from_top(app: &App) -> f32 {
    let scroll = app.chats["a"].scroll;
    scroll.content - scroll.viewport - scroll.offset
}

/// Scrolls conversation "a" up by `notches` wheel notches and lets it settle.
fn scroll_up(window: &mut Window, app: &mut App, notches: usize) {
    window.point_at(Point::new(760.0, 400.0));
    for _ in 0..notches {
        window.frame(app, vec![lines(3.0)]);
        settle(window, app);
    }
}

#[test]
fn a_turn_that_arrives_while_he_reads_further_up_leaves_the_list_still() {
    // One notch keeps the new turns inside the drawn rows, measured as they arrive; six put
    // them far below, kept as space.
    for notches in [1, 2, 6] {
        let (mut app, _scratch) = long_chat();
        let mut arrivals = Arrivals::new(&app);
        let mut window = Window::new(&app, 1280.0, 800.0);
        settle(&mut window, &mut app);
        scroll_up(&mut window, &mut app, notches);
        let before = from_top(&app);
        let content = app.chats["a"].scroll.content;
        let reply = "una respuesta nueva\n\nCon un segundo párrafo,\n\ny un tercero.";
        arrivals.arrive(&mut window, &mut app, &[said("otra pregunta"), answered(reply)]);
        settle(&mut window, &mut app);
        let scroll = app.chats["a"].scroll;
        assert!(scroll.content > content + 40.0, "{notches} notches: the turns were added");
        let after = from_top(&app);
        assert!((after - before).abs() < 1.0, "{notches} notches: moved from {before} to {after}");
    }
}

#[test]
fn the_last_answer_folding_under_him_leaves_the_list_still() {
    let (mut app, _scratch, long) = chat_ending_long();
    let mut arrivals = Arrivals::new(&app);
    let mut window = Window::new(&app, 1280.0, 800.0);
    settle(&mut window, &mut app);
    // Above the long answer, so the turn he reads is one of the earlier ones.
    window.point_at(Point::new(760.0, 400.0));
    for _ in 0..60 {
        let tall = app.chats["a"].main.heights().last().copied().unwrap_or_default();
        if app.chats["a"].scroll.offset > tall + 200.0 {
            break;
        }
        window.frame(&mut app, vec![lines(3.0)]);
        settle(&mut window, &mut app);
    }
    let before = from_top(&app);
    arrivals.arrive(&mut window, &mut app, &[said("y ahora?")]);
    settle(&mut window, &mut app);
    let thread = &app.chats["a"].main;
    let folded = thread.turns.iter().find(|v| v.id == long).is_some_and(|v| !v.folded.is_empty());
    assert!(folded, "the long answer is no longer the last, so it folds");
    let after = from_top(&app);
    assert!((after - before).abs() < 1.0, "moved from {before} to {after}");
}

#[test]
fn at_the_end_a_new_turn_shows_at_the_bottom() {
    let (mut app, _scratch) = long_chat();
    let mut arrivals = Arrivals::new(&app);
    let mut window = Window::new(&app, 1280.0, 800.0);
    settle(&mut window, &mut app);
    assert_eq!(app.chats["a"].scroll.offset, 0.0, "it opens at the end");
    arrivals.arrive(&mut window, &mut app, &[said("otra"), answered("la respuesta")]);
    settle(&mut window, &mut app);
    assert_eq!(app.chats["a"].scroll.offset, 0.0, "it follows the conversation");
}

#[test]
fn going_back_to_the_end_follows_again_when_turns_arrive() {
    let (mut app, _scratch) = long_chat();
    let mut arrivals = Arrivals::new(&app);
    let mut window = Window::new(&app, 1280.0, 800.0);
    settle(&mut window, &mut app);
    scroll_up(&mut window, &mut app, 3);
    window.message(&mut app, Message::Chat(ChatMsg::End));
    arrivals.arrive(&mut window, &mut app, &[said("otra"), answered("la respuesta")]);
    settle(&mut window, &mut app);
    assert_eq!(app.chats["a"].scroll.offset, 0.0, "back at the end, it follows");
}
