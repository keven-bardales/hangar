//! What the window costs, measured over a busy layout: 50 sessions in the list, four panes
//! streaming terminal output, a 400-turn conversation and the code view, against the fake
//! daemon of `ui_tests`. It is compiled into the test binary as `app::perf` (it needs the
//! window's private state), and counts allocations with a global allocator of its own.
//!
//! Run it in a release build, alone, so no other test allocates beside it:
//!
//! ```text
//! cargo test -p hangar-next --release perf_ -- --ignored --nocapture --test-threads=1
//! ```
//!
//! The numbers it prints are the ones in `docs/performance.md`.

use super::chat::ChatSession;
use super::ui_tests::{app as fake_app, session};
use super::ui_tests_chat::{answered, said};
use super::*;
use iced_test::core::renderer::Headless as _;
use iced_test::runtime::user_interface::{self, UserInterface};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::AtomicI64;
use std::time::Instant;

/// Counts every allocation of the thread that asked to be counted, and the heap's live bytes
/// across all threads.
struct Counting;

static LIVE: AtomicI64 = AtomicI64::new(0);

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

fn counted() {
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: every call goes straight to the system allocator with the layout it was given; the
// counters around it never allocate.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        counted();
        LIVE.fetch_add(layout.size() as i64, Ordering::Relaxed);
        // SAFETY: the caller's contract for `alloc` is passed on unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        counted();
        LIVE.fetch_add(layout.size() as i64, Ordering::Relaxed);
        // SAFETY: as for `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as i64, Ordering::Relaxed);
        // SAFETY: `ptr` came from this allocator, which is the system's, with `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        counted();
        LIVE.fetch_add(new_size as i64 - layout.size() as i64, Ordering::Relaxed);
        // SAFETY: as for `dealloc`, with the caller's `new_size`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn allocations() -> u64 {
    ALLOCATIONS.with(Cell::get)
}

fn live_mb() -> f64 {
    LIVE.load(Ordering::Relaxed) as f64 / (1024.0 * 1024.0)
}

const SIZE: iced::Size = iced::Size::new(1440.0, 900.0);
const GRID: screen::Size = screen::Size { cols: 100, rows: 30 };
const STREAMING: [&str; 4] = ["s0", "s1", "s2", "s3"];

/// Removes the scratch transcript when the measurement ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The busy window: 50 sessions, six panes (four terminals, a conversation, the code view).
fn busy_window() -> (App, Scratch) {
    let (mut app, _) = fake_app();
    let states = ["working", "needs-you", "done", "paused"];
    app.snapshot.sessions = (0..50)
        .map(|n| {
            let mut info = session(&format!("s{n}"), &format!("/w/project-{}/task-{n}", n % 8));
            info.project = format!("project-{}", n % 8);
            info.state = states[n % 4].into();
            info
        })
        .collect();
    app.reorder(true);
    for n in 0..5 {
        let axis = if n % 2 == 0 { Axis::Vertical } else { Axis::Horizontal };
        if let Some((pane, _)) = app.panes.split(axis, app.focus, Slot::default()) {
            app.focus = pane;
        }
    }
    let panes: Vec<Pane> = app.panes.iter().map(|(pane, _)| *pane).collect();
    for (pane, id) in panes.iter().zip(["s0", "s1", "s2", "s3", "s4", "s5"]) {
        if let Some(slot) = app.panes.get_mut(*pane) {
            slot.session = Some(id.into());
        }
    }
    for id in STREAMING {
        let attached = Attached {
            screen: Screen::detached(GRID, app.palette.terminal),
            view: View::default(),
            cache: crate::terminal_view::Grid::new(),
            preview_cache: crate::terminal_view::Grid::new(),
            asleep: false,
            exited: false,
            scroller: crate::scroll::Scroller::default(),
        };
        app.attached.insert(id.into(), attached);
    }
    // A 400-turn conversation in the fifth pane.
    let dir = std::env::temp_dir().join(format!("hangar-next-perf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the scratch folder is made");
    let mut lines: Vec<String> = Vec::new();
    for n in 0..200 {
        lines.push(said(&format!("pregunta {n} sobre `src/app.rs:{n}` y `follow_poll`")));
        let body: String = (0..6).map(|l| format!("línea {l} de la respuesta {n}\n\n")).collect();
        lines.push(answered(&format!("{body}```rust\nfn x{n}() {{}}\n```")));
    }
    let path = dir.join("s4.jsonl");
    std::fs::write(&path, lines.join("\n") + "\n").expect("the transcript is written");
    let (_, update) = hangar_chat::Follower::open(&path, &dir, 80, 400).expect("it opens");
    app.local.sessions.entry("s4".into()).or_default().transcript = Some(path);
    let chat = app.chats.entry("s4".into()).or_insert_with(ChatSession::default);
    chat.on = true;
    chat.main.apply(update);
    // The code view in the sixth pane.
    let _ = app.code_show("s5", Some(crate::ide::Cmd::Explorer));
    app.refresh();
    (app, Scratch(dir))
}

/// About two kilobytes of what an agent prints: coloured, wrapped lines that scroll.
fn output(n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for line in 0..24 {
        out.extend_from_slice(
            format!(
                "\x1b[32m✓\x1b[0m paso {n}.{line}: \x1b[1mcompilando\x1b[0m crates/hangar-next/src/app.rs \x1b[2m({} ms)\x1b[0m\r\n",
                n * 7 + line
            )
            .as_bytes(),
        );
    }
    out
}

/// What one message costs the window thread, as iced runs it: the update, the
/// subscriptions it asks for again, the view, its layout and drawing it into layers.
#[derive(Clone, Copy, Default)]
struct Cost {
    update: Duration,
    view: Duration,
    layout: Duration,
    draw: Duration,
    allocations: u64,
}

impl Cost {
    fn total(&self) -> Duration {
        self.update + self.view + self.layout + self.draw
    }

    fn add(&mut self, other: Cost) {
        self.update += other.update;
        self.view += other.view;
        self.layout += other.layout;
        self.draw += other.draw;
        self.allocations += other.allocations;
    }

    fn per(&self, n: u32) -> Cost {
        Cost {
            update: self.update / n,
            view: self.view / n,
            layout: self.layout / n,
            draw: self.draw / n,
            allocations: self.allocations / u64::from(n),
        }
    }

    fn line(&self, label: &str) -> String {
        format!(
            "{label}: {:.2} ms a frame (update {:.2}, view {:.2}, layout {:.2}, draw {:.2}), {} allocations a frame",
            ms(self.total()),
            ms(self.update),
            ms(self.view),
            ms(self.layout),
            ms(self.draw),
            self.allocations
        )
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

struct Window {
    renderer: iced::Renderer,
    cache: Option<user_interface::Cache>,
    theme: Theme,
    /// Whether each frame is also rendered on the GPU and read back, as `screenshot` does.
    gpu: bool,
    /// Whether the GPU time kept is a frame's less the same frame drawn again, so the reading
    /// back and the unchanged layers cancel out and the text prepared for what changed is left.
    gpu_delta: bool,
}

impl Window {
    fn new(app: &App) -> Window {
        let renderer =
            iced::futures::executor::block_on(iced::Renderer::new(UI, iced::Pixels(16.0), None))
                .expect("a headless renderer");
        for font in FONTS {
            iced_test::renderer::graphics::text::font_system()
                .write()
                .expect("the font system")
                .load_font(std::borrow::Cow::Borrowed(font));
        }
        Window {
            renderer,
            cache: Some(user_interface::Cache::default()),
            theme: app.theme(),
            gpu: false,
            gpu_delta: false,
        }
    }

    /// One message through the window.
    fn frame(&mut self, app: &mut App, message: Message) -> Cost {
        let before = allocations();
        let started = Instant::now();
        let _ = app.update(message);
        let _ = app.subscription();
        let update = started.elapsed();
        let started = Instant::now();
        let element = app.view();
        let view = started.elapsed();
        let started = Instant::now();
        let cache = self.cache.take().unwrap_or_default();
        let mut ui = UserInterface::build(element, SIZE, cache, &mut self.renderer);
        let layout = started.elapsed();
        let started = Instant::now();
        iced::advanced::Renderer::reset(
            &mut self.renderer,
            iced::Rectangle::new(Point::ORIGIN, SIZE),
        );
        ui.draw(
            &mut self.renderer,
            &self.theme,
            &iced::advanced::renderer::Style { text_color: iced::Color::WHITE },
            iced::mouse::Cursor::Unavailable,
        );
        let draw = started.elapsed();
        self.cache = Some(ui.into_cache());
        Cost { update, view, layout, draw, allocations: allocations() - before }
    }
}

/// Feeds the four streaming terminals one batch each, as the client's reader threads do;
/// returns how long the parsing took (off the window thread in the real program).
fn stream(app: &App, n: usize) -> Duration {
    let bytes = output(n);
    let started = Instant::now();
    for id in STREAMING {
        app.attached[id].screen.feed(&bytes);
    }
    started.elapsed()
}

#[test]
#[ignore = "a measurement, not a check"]
fn perf_window_idle_and_busy() {
    let heap_at_start = live_mb();
    let (mut app, _scratch) = busy_window();
    let heap_built = live_mb();
    let mut window = Window::new(&app);
    // Warm up: the first frames load fonts and fill the caches.
    for _ in 0..5 {
        let _ = window.frame(&mut app, Message::Ignore);
    }
    let rounds = 200;

    // Idle: what a clock tick costs when nothing changed.
    let mut idle = Cost::default();
    for _ in 0..rounds {
        idle.add(window.frame(&mut app, Message::Tick));
    }
    let idle = idle.per(rounds);
    let wakes = |app: &App| app.tick_every().map_or(0.0, |every| 1.0 / every.as_secs_f64());
    let ticks = wakes(&app);
    let (mut quiet, _quiet_scratch) = busy_window();
    quiet.snapshot.sessions.iter_mut().for_each(|s| s.state = "done".into());
    let quiet_ticks = wakes(&quiet);
    let _ = quiet.update(Message::Focus(false));
    let unfocused_ticks = wakes(&quiet);
    quiet.minimized = true;
    let minimized_ticks = wakes(&quiet);
    drop(quiet);

    // Busy: every terminal printed a batch since the last frame.
    let mut busy = Cost::default();
    let mut parse = Duration::ZERO;
    for n in 0..rounds as usize {
        parse += stream(&app, n);
        busy.add(window.frame(&mut app, Message::Daemon(Vec::new())));
    }
    let busy = busy.per(rounds);
    let rate = |hz: f64| 1.0 / output_frame(Some(hz), false, true).as_secs_f64();
    let (frames_60, frames_120) = (rate(60.0), rate(120.0));

    // Long run: the scrollback fills (5,000 lines each) and the heap must level off.
    let heap_before_long = live_mb();
    let mut marks = Vec::new();
    for n in 0..3000 {
        stream(&app, n);
        let _ = window.frame(&mut app, Message::Daemon(Vec::new()));
        if n % 1000 == 999 {
            marks.push(format!("{:.1}", live_mb()));
        }
    }

    println!(
        "hangar-next perf (release, 1440x900, 50 sessions, 4 streaming panes, 400-turn chat, code view)"
    );
    println!(
        "heap: {heap_at_start:.1} MB at start, {heap_built:.1} MB with the layout built, {heap_before_long:.1} MB after {rounds} busy frames"
    );
    println!("heap during 3,000 more busy frames (every 1,000): {} MB", marks.join(", "));
    println!("{}", idle.line("idle tick"));
    println!(
        "idle wake-ups that rebuild the window, a second: {ticks:.3} with working dots in the list, {quiet_ticks:.3} with none, {unfocused_ticks:.3} in the background, {minimized_ticks:.3} minimized"
    );
    println!(
        "idle window-thread CPU: {:.4} % of one core with working dots, {:.4} % without",
        ms(idle.total()) * ticks / 10.0,
        ms(idle.total()) * quiet_ticks / 10.0
    );
    println!("{}", busy.line("busy frame"));
    println!(
        "busy: parsing {:.2} ms a batch on the reader threads; at most {frames_60:.0} frames a second on a 60 Hz screen, {frames_120:.0} on a 120 Hz one",
        ms(parse / rounds),
    );
    println!(
        "busy window-thread CPU: {:.1} % of one core at 60 Hz, {:.1} % at 120 Hz",
        ms(busy.total()) * frames_60 / 10.0,
        ms(busy.total()) * frames_120 / 10.0
    );
}

/// The window's own clock: once a second only while something counts time on screen.
#[test]
fn the_clock_ticks_only_while_something_on_screen_counts_time() {
    let (mut app, _) = fake_app();
    app.snapshot.sessions = vec![session("a", "/w/x"), session("b", "/w/x")];
    assert_eq!(app.tick_every(), Some(IDLE_TICK), "nothing pulses: a tick every 30 s");
    app.snapshot.sessions[1].state = "working".into();
    assert_eq!(app.tick_every(), Some(TICK_EVERY), "a working dot breathes by the second");
    let _ = app.update(Message::Focus(false));
    assert_eq!(app.tick_every(), Some(IDLE_TICK), "in the background the dot sits still");
    let _ = app.update(Message::Focus(true));
    app.sidebar = false;
    assert_eq!(app.tick_every(), Some(IDLE_TICK), "a hidden list has no dot to pulse");
    app.sidebar = true;
    app.minimized = true;
    assert_eq!(app.tick_every(), None, "minimized, nothing wakes it");
    app.minimized = false;
    app.snapshot.sessions[1].state = "done".into();
    app.quiet_picker = true;
    assert_eq!(app.tick_every(), Some(TICK_EVERY), "the picker counts down");
}

/// Windows minimizes a window by resizing it to nothing: that, and coming back, are the only
/// resizes that speak, and the size kept stays the real one.
#[test]
fn a_resize_to_nothing_minimizes_and_the_output_slows_with_it() {
    let before = window_size();
    assert!(matches!(window_resized(iced::Size::ZERO), Some(Message::WindowSized)));
    assert!(window_resized(iced::Size::ZERO).is_none(), "said once");
    assert_eq!(window_size(), before, "the size kept is not nothing");
    let (mut app, _) = fake_app();
    let _ = app.update(Message::WindowSized);
    assert!(app.minimized);
    MINIMIZED.store(false, Ordering::Relaxed);
    let _ = app.update(Message::WindowSized);
    assert!(!app.minimized);
    assert_eq!(output_frame(Some(60.0), true, false), MINIMIZED_FRAME, "minimized: 4 a second");
}

/// Output is drawn once per frame the screen shows: 16.7 ms at 60 Hz, 8.3 ms at 120 Hz, never
/// under the link's 8 ms, 60 Hz when the system does not say, and at most 60 a second behind
/// other windows.
#[test]
fn the_output_frame_follows_the_screen_refresh_rate() {
    let ms = |d: Duration| (d.as_secs_f64() * 1000.0 * 10.0).round() / 10.0;
    assert_eq!(ms(output_frame(Some(60.0), false, true)), 16.7, "a 60 Hz screen");
    assert_eq!(ms(output_frame(Some(120.0), false, true)), 8.3, "a 120 Hz screen");
    assert_eq!(output_frame(Some(240.0), false, true), link::FRAME, "8 ms stays the floor");
    assert_eq!(ms(output_frame(None, false, true)), 16.7, "unknown: 60 Hz");
    assert_eq!(ms(output_frame(Some(0.0), false, true)), 16.7, "nonsense: 60 Hz");
    assert_eq!(ms(output_frame(Some(144.0), false, false)), 16.7, "behind: at most 60 a second");
    assert_eq!(ms(output_frame(Some(30.0), false, false)), 33.3, "behind a 30 Hz screen: 30");
}

/// A small picture he pasted, as Claude Code writes it into the transcript.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// One round of a long working day: his question (every tenth with a picture), a command with a
/// long output, a file read, and an answer with a heading, a list, a table and a code block.
fn round(n: usize) -> Vec<String> {
    let at = "2026-11-28T14:00:05.000Z";
    let question = match n % 10 {
        0 => serde_json::json!({"type":"user","timestamp":at,"message":{"content":[
            {"type":"text","text":format!("mirá esto, pregunta {n} sobre `src/app.rs:{n}`")},
            {"type":"image","source":{"type":"base64","media_type":"image/png","data":PNG}}]}})
        .to_string(),
        _ => said(&format!("pregunta {n} sobre `src/app.rs:{n}` y `follow_poll`")),
    };
    let call = |id: &str, name: &str, input: serde_json::Value| {
        serde_json::json!({"type":"assistant","timestamp":at,"message":{"content":[
            {"type":"text","text":format!("Reviso {name} {n}.")},
            {"type":"tool_use","id":id,"name":name,"input":input}]}})
        .to_string()
    };
    let result = |id: &str, body: String| {
        serde_json::json!({"type":"user","timestamp":at,"message":{"content":[
            {"type":"tool_result","tool_use_id":id,"content":body}]}})
        .to_string()
    };
    let output: String = (0..150)
        .map(|l| format!("   Compiling crate-{l} v0.{n}.{l} (/w/hangar/crates/x)\n"))
        .collect();
    let file: String =
        (0..300).map(|l| format!("{l:>5}\tfn step_{l}(x: u32) -> u32 {{ x + {l} }}\n")).collect();
    let code: String =
        (0..40).map(|l| format!("    let v{l} = step_{l}(v{});\n", l.max(1) - 1)).collect();
    let answer = format!(
        "## Resultado {n}\n\nEl cambio **compila** y los tests pasan:\n\n- `cargo test` verde\n- `clippy` sin avisos\n- 3 archivos tocados\n\n| Archivo | Líneas |\n| --- | --- |\n| `src/a.rs` | 12 |\n| `src/b.rs` | 40 |\n\n```rust\nfn run() {{\n{code}}}\n```\n\nListo para revisar."
    );
    vec![
        question,
        call(&format!("b{n}"), "Bash", serde_json::json!({"command":"cargo build"})),
        result(&format!("b{n}"), output),
        call(&format!("r{n}"), "Read", serde_json::json!({"file_path":"src/app.rs"})),
        result(&format!("r{n}"), file),
        answered(&answer),
    ]
}

/// The window with one pane: session `a` in chat mode over `rounds` rounds of a long day.
fn chat_window(rounds: usize) -> (App, Scratch, hangar_chat::Follower, PathBuf) {
    let (mut app, _) = fake_app();
    app.snapshot.sessions = vec![session("a", "/w/hangar/x"), session("b", "/w/hangar/x")];
    app.reorder(true);
    super::ui_tests::shown(&mut app, "a");
    let dir = std::env::temp_dir().join(format!("hangar-next-perf-chat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the scratch folder is made");
    let lines: Vec<String> = (0..rounds).flat_map(round).collect();
    let path = dir.join("a.jsonl");
    std::fs::write(&path, lines.join("\n") + "\n").expect("the transcript is written");
    let (follower, update) = hangar_chat::Follower::open(&path, &dir, 80, 400).expect("it opens");
    app.local.sessions.entry("a".into()).or_default().transcript = Some(path.clone());
    let chat = app.chats.entry("a".into()).or_insert_with(ChatSession::default);
    chat.on = true;
    chat.main.apply(update);
    (app, Scratch(dir), follower, path)
}

/// Frame times of one scenario: the summed cost and every frame's total.
struct Run {
    cost: Cost,
    frames: Vec<Duration>,
    /// Rendering each frame on the GPU and reading it back, when the window does.
    gpu: Vec<Duration>,
}

impl Run {
    fn line(&mut self, label: &str) -> String {
        self.frames.sort();
        self.gpu.sort();
        let gpu = match self.gpu.len() {
            0 => String::new(),
            n => format!(
                " | GPU and read back: median {:.2} ms, worst {:.2} ms",
                ms(self.gpu[n / 2]),
                ms(self.gpu[n - 1])
            ),
        };
        let n = self.frames.len().max(1);
        let pick = |at: usize| self.frames.get(at.min(n - 1)).copied().unwrap_or_default();
        format!(
            "{} | median {:.2} ms, p95 {:.2} ms, worst {:.2} ms",
            self.cost.per(n as u32).line(label),
            ms(pick(n / 2)),
            ms(pick(n * 95 / 100)),
            ms(pick(n - 1))
        ) + &gpu
    }
}

impl Window {
    /// One frame as iced's loop runs it: what the widgets published last frame and `message`
    /// go through `update`, the view is rebuilt and laid out, a redraw (when sensors report
    /// sizes) and `events` reach the widgets, and the tree is drawn. Returns the cost and what
    /// the widgets published for the next frame.
    fn frame_with(
        &mut self,
        app: &mut App,
        pending: Vec<Message>,
        message: Message,
        events: &[iced::Event],
    ) -> (Cost, Vec<Message>) {
        let before = allocations();
        let started = Instant::now();
        for m in pending {
            let _ = app.update(m);
        }
        let _ = app.update(message);
        let _ = app.subscription();
        let update = started.elapsed();
        let started = Instant::now();
        let element = app.view();
        let view = started.elapsed();
        let started = Instant::now();
        let cache = self.cache.take().unwrap_or_default();
        let mut ui = UserInterface::build(element, SIZE, cache, &mut self.renderer);
        let mut published = Vec::new();
        let cursor =
            iced::mouse::Cursor::Available(Point::new(SIZE.width / 2.0, SIZE.height / 2.0));
        let mut all = vec![iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        ))];
        all.extend_from_slice(events);
        let _ = ui.update(
            &all,
            cursor,
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut published,
        );
        let layout = started.elapsed();
        let started = Instant::now();
        iced::advanced::Renderer::reset(
            &mut self.renderer,
            iced::Rectangle::new(Point::ORIGIN, SIZE),
        );
        ui.draw(
            &mut self.renderer,
            &self.theme,
            &iced::advanced::renderer::Style { text_color: iced::Color::WHITE },
            cursor,
        );
        let draw = started.elapsed();
        self.cache = Some(ui.into_cache());
        let cost = Cost { update, view, layout, draw, allocations: allocations() - before };
        (cost, published)
    }

    /// `frames` frames of `next`, each fed what the frame before it published.
    fn run(
        &mut self,
        app: &mut App,
        frames: usize,
        mut next: impl FnMut(&mut App, usize) -> (Message, Vec<iced::Event>),
    ) -> Run {
        let mut pending = Vec::new();
        let mut run =
            Run { cost: Cost::default(), frames: Vec::with_capacity(frames), gpu: Vec::new() };
        for n in 0..frames {
            let (message, events) = next(app, n);
            let (cost, published) = self.frame_with(app, pending, message, &events);
            pending = published;
            run.cost.add(cost);
            run.frames.push(cost.total());
            if self.gpu {
                let size = iced::Size::new(SIZE.width as u32, SIZE.height as u32);
                let started = Instant::now();
                let _ = self.renderer.screenshot(size, 1.0, iced::Color::BLACK);
                let frame = started.elapsed();
                if self.gpu_delta {
                    // The same layers again: what is left is the work the changes cost.
                    let started = Instant::now();
                    let _ = self.renderer.screenshot(size, 1.0, iced::Color::BLACK);
                    run.gpu.push(frame.saturating_sub(started.elapsed()));
                } else {
                    run.gpu.push(frame);
                }
            }
        }
        run
    }
}

impl Window {
    /// `frames` frames of a list pulled `per_frame` pixels a frame, run as iced runs them: the
    /// view is rebuilt only after a frame published a message; a frame that published none
    /// updates the widgets and draws the interface it already has. Returns the run and how
    /// many times the view was rebuilt.
    fn run_scrolling(&mut self, app: &mut App, frames: usize, per_frame: f32) -> (Run, usize) {
        let mut run =
            Run { cost: Cost::default(), frames: Vec::with_capacity(frames), gpu: Vec::new() };
        let cursor =
            iced::mouse::Cursor::Available(Point::new(SIZE.width / 2.0, SIZE.height / 2.0));
        let mut pending: Vec<Message> = Vec::new();
        let (mut done, mut rebuilds) = (0, 0);
        while done < frames {
            let before = allocations();
            let started = Instant::now();
            for message in pending.drain(..) {
                let _ = app.update(message);
            }
            let _ = app.subscription();
            let mut update = started.elapsed();
            let started = Instant::now();
            let element = app.view();
            let mut view = started.elapsed();
            let started = Instant::now();
            let cache = self.cache.take().unwrap_or_default();
            let mut ui = UserInterface::build(element, SIZE, cache, &mut self.renderer);
            let mut built = started.elapsed();
            rebuilds += 1;
            let mut counted = before;
            loop {
                let started = Instant::now();
                let mut published = Vec::new();
                let events = [
                    iced::Event::Window(iced::window::Event::RedrawRequested(
                        iced::time::Instant::now(),
                    )),
                    wheel(per_frame),
                ];
                let _ = ui.update(
                    &events,
                    cursor,
                    &mut self.renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut published,
                );
                let layout = started.elapsed() + built;
                let started = Instant::now();
                iced::advanced::Renderer::reset(
                    &mut self.renderer,
                    iced::Rectangle::new(Point::ORIGIN, SIZE),
                );
                ui.draw(
                    &mut self.renderer,
                    &self.theme,
                    &iced::advanced::renderer::Style { text_color: iced::Color::WHITE },
                    cursor,
                );
                let draw = started.elapsed();
                let cost =
                    Cost { update, view, layout, draw, allocations: allocations() - counted };
                run.cost.add(cost);
                run.frames.push(cost.total());
                (update, view, built) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
                counted = allocations();
                done += 1;
                if !published.is_empty() {
                    pending = published;
                    break;
                }
                if done >= frames {
                    break;
                }
            }
            self.cache = Some(ui.into_cache());
        }
        (run, rebuilds)
    }
}

/// A list pulled up a little each frame rebuilds the view only when it reports; the numbers
/// are the ones `docs/performance.md` lists for scrolling the chat.
#[test]
#[ignore = "a measurement, not a check"]
fn perf_chat_scroll() {
    let (mut app, _scratch, _follower, _path) = chat_window(150);
    let mut window = Window::new(&app);
    settle(&mut window, &mut app);
    println!("hangar-next chat scroll (release, 1440x900, one pane, 150 rounds)");
    for per_frame in [12.0, 40.0, 120.0] {
        let _ = window.run(&mut app, 5, |_, _| (Message::Ignore, vec![wheel(-100_000.0)]));
        settle(&mut window, &mut app);
        let frames = 150;
        let (mut run, rebuilds) = window.run_scrolling(&mut app, frames, per_frame);
        println!(
            "{per_frame} px a frame: the view was rebuilt {rebuilds} times in {frames} frames\n  {}",
            run.line("a frame")
        );
    }
}

/// Lets the widgets settle: sensors measure the rows on screen and the list follows them.
fn settle(window: &mut Window, app: &mut App) {
    let _ = window.run(app, 30, |_, _| (Message::Ignore, Vec::new()));
}

fn wheel(y: f32) -> iced::Event {
    iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y },
    })
}

#[test]
#[ignore = "a measurement, not a check"]
fn perf_chat_and_terminal() {
    let rounds = 150;
    let (mut app, _scratch, mut follower, path) = chat_window(rounds);
    let mut window = Window::new(&app);
    window.gpu = true;
    println!("renderer: {}", window.renderer.name());
    settle(&mut window, &mut app);
    let frames = 120;
    // What reading a frame back costs alone: an empty frame.
    iced::advanced::Renderer::reset(
        &mut window.renderer,
        iced::Rectangle::new(Point::ORIGIN, SIZE),
    );
    let mut blank = Run { cost: Cost::default(), frames: vec![Duration::ZERO], gpu: Vec::new() };
    for _ in 0..20 {
        let started = Instant::now();
        let size = iced::Size::new(SIZE.width as u32, SIZE.height as u32);
        let _ = window.renderer.screenshot(size, 1.0, iced::Color::BLACK);
        blank.gpu.push(started.elapsed());
    }

    let mut idle = window.run(&mut app, frames, |_, _| (Message::Tick, Vec::new()));

    // A touchpad pulling the list up, 40 pixels a frame.
    let mut scroll = window.run(&mut app, frames, |_, _| (Message::Ignore, vec![wheel(40.0)]));
    let moved = app.chats["a"].scroll;
    let loaded = app.chats["a"].main.turns.len();
    let _ = window.run(&mut app, 5, |_, _| (Message::Ignore, vec![wheel(-100_000.0)]));
    settle(&mut window, &mut app);

    // Him typing into the box, a letter a frame.
    let mut typing = window.run(&mut app, frames, |_, n| {
        let letter = if n % 6 == 5 { ' ' } else { 'a' };
        let edit = iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert(letter),
        );
        (Message::Chat(ChatMsg::Edit("a".into(), edit)), Vec::new())
    });

    // The agent at work: a line lands in the transcript every frame and the worker sends it.
    let watch = crate::chat::worker::Watch {
        session: "a".into(),
        source: crate::chat::worker::Source::Session {
            transcript: path.clone(),
            cwd: PathBuf::from("/w/hangar/x"),
            claude: None,
            statusline: PathBuf::new(),
        },
    };
    let mut lines = (rounds..rounds + frames).flat_map(round);
    let mut poll = Duration::ZERO;
    let mut streaming = window.run(&mut app, frames, |_, _| {
        use std::io::Write as _;
        if let Some(line) = lines.next()
            && let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(&path)
        {
            let _ = writeln!(file, "{line}");
        }
        let started = Instant::now();
        let update = follower.poll().unwrap_or_default();
        poll += started.elapsed();
        let event = crate::chat::worker::Event::Update(std::sync::Arc::new(update));
        (Message::Chat(ChatMsg::Event(watch.clone(), event)), Vec::new())
    });

    // One-off changes: the first frames after each are where a stall would show.
    let mut events = Vec::new();
    let mut once =
        |window: &mut Window, app: &mut App, label: &str, change: &dyn Fn(&mut App) -> Message| {
            settle(window, app);
            let mut run = window.run(app, 8, |app, n| match n {
                0 => (change(app), Vec::new()),
                _ => (Message::Ignore, Vec::new()),
            });
            events.push(run.line(label));
        };
    let last_tools = |app: &App| {
        let thread = &app.chats["a"].main;
        let (items, _) = thread.items();
        items.iter().rev().find_map(|item| match *item {
            crate::chat::Item::Tools { first, .. } => Some(thread.turns[first].id),
            crate::chat::Item::Turn(_) => None,
        })
    };
    once(&mut window, &mut app, "open the last answer's work", &|app| match last_tools(app) {
        Some(first) => Message::Chat(ChatMsg::ToggleTools("a".into(), first)),
        None => Message::Ignore,
    });
    once(&mut window, &mut app, "fold every message", &|_| Message::Chat(ChatMsg::FoldAll(true)));
    once(&mut window, &mut app, "unfold every message", &|_| {
        Message::Chat(ChatMsg::FoldAll(false))
    });
    once(&mut window, &mut app, "chat to terminal", &|app| {
        if let Some(chat) = app.chats.get_mut("a") {
            chat.on = false;
        }
        Message::Ignore
    });
    once(&mut window, &mut app, "terminal to chat", &|app| {
        if let Some(chat) = app.chats.get_mut("a") {
            chat.on = true;
        }
        Message::Ignore
    });
    settle(&mut window, &mut app);
    let mut top = window.run(&mut app, 8, |_, n| match n {
        0 => (Message::Ignore, vec![wheel(1_000_000.0)]),
        _ => (Message::Ignore, Vec::new()),
    });
    events.push(top.line("jump to the start"));

    // The same session as a terminal, its history full, printing a batch every frame.
    if let Some(chat) = app.chats.get_mut("a") {
        chat.on = false;
    }
    let palette = app.palette.terminal;
    if let Some(attached) = app.attached.get_mut("a") {
        attached.screen = Screen::detached(screen::Size { cols: 180, rows: 52 }, palette);
    }
    for n in 0..200 {
        app.attached["a"].screen.feed(&output(n));
    }
    settle(&mut window, &mut app);
    let mut terminal = window.run(&mut app, frames, |app, n| {
        app.attached["a"].screen.feed(&output(n));
        (Message::Daemon(Vec::new()), Vec::new())
    });

    println!("hangar-next chat and terminal (release, 1440x900, one pane, {rounds} rounds)");
    println!("{}", blank.line("empty frame"));
    println!("{}", idle.line("chat idle tick"));
    println!(
        "chat scroll: {loaded} turns loaded, ended {:.0} px above the end of {:.0} px",
        moved.offset, moved.content
    );
    println!("{}", scroll.line("chat scroll"));
    println!("{}", typing.line("chat typing"));
    println!("{}", streaming.line("chat streaming"));
    println!(
        "chat streaming: the worker read each line in {:.2} ms, off the window thread",
        ms(poll / frames as u32)
    );
    println!("{}", terminal.line("terminal streaming"));
    for line in events {
        println!("{line}");
    }
}

/// Claude Code at work, written the way its renderer writes it: each update erases the live
/// region at the bottom (the spinner, the subagents running and the prompt box) and writes it
/// again, after printing the lines that finished above it, all in one synchronized update.
struct ClaudeCode {
    cols: usize,
    /// Rows of the live region written last time, which the next update erases first.
    live: usize,
    frame: usize,
    printed: usize,
    subagents: usize,
}

impl ClaudeCode {
    fn new(cols: usize, subagents: usize) -> ClaudeCode {
        ClaudeCode { cols, live: 0, frame: 0, printed: 0, subagents }
    }

    /// A finished line: prose, or a diff line with its coloured background.
    fn line(&self, n: usize) -> String {
        match n % 6 {
            0 | 1 => format!(
                "\x1b[2m{:>4}\x1b[0m \x1b[48;2;34;64;40m\x1b[38;2;200;240;200m+    let value_{n} = step_{n}(input, &mut state); // added\x1b[K\x1b[0m",
                n
            ),
            2 => format!(
                "\x1b[2m{:>4}\x1b[0m \x1b[48;2;72;30;34m\x1b[38;2;250;200;200m-    let value_{n} = old_step(input);\x1b[K\x1b[0m",
                n
            ),
            3 => format!(
                "\x1b[38;2;215;119;87m⏺\x1b[0m \x1b[1mUpdate\x1b[0m(crates/hangar-next/src/app.rs) \x1b[2m⎿ Updated with {n} additions\x1b[0m"
            ),
            _ => format!(
                "  El cambio {n} mueve la lectura del grid fuera del hilo de la ventana, así cada cuadro cuesta menos y la terminal responde al instante."
            ),
        }
    }

    /// The live region: spinner, running subagents, the prompt box and its hint.
    fn live_rows(&self) -> Vec<String> {
        const SPIN: [char; 6] = ['·', '✢', '✳', '✶', '✻', '✽'];
        let f = self.frame;
        let rule = "─".repeat(self.cols.saturating_sub(2));
        let mut rows = vec![format!(
            "\x1b[38;2;215;119;87m{}\x1b[0m \x1b[38;2;215;119;87mShivering…\x1b[0m \x1b[2m({}s · ↓ {:.1}k tokens · esc to interrupt)\x1b[0m",
            SPIN[f % SPIN.len()],
            f / 30,
            f as f64 * 0.137
        )];
        for s in 0..self.subagents {
            rows.push(format!(
                "  \x1b[2m⎿\x1b[0m \x1b[1mTask\x1b[0m(Revisar la unidad {s}) \x1b[2m· {} tool uses · {:.1}k tokens · {}s\x1b[0m",
                (f + s * 7) / 9,
                (f + s * 11) as f64 * 0.21,
                (f + s * 13) / 30
            ));
            rows.push(format!(
                "     \x1b[2m⎿  Read(crates/hangar-core/src/terminal/session_{s}_{}.rs)\x1b[0m",
                (f + s) / 5
            ));
        }
        rows.push(String::new());
        rows.push(format!("\x1b[2m╭{rule}╮\x1b[0m"));
        rows.push(format!("\x1b[2m│\x1b[0m > {:width$}\x1b[2m│\x1b[0m", "", width = self.cols - 5));
        rows.push(format!("\x1b[2m╰{rule}╯\x1b[0m"));
        rows.push("  \x1b[2m⏵⏵ accept edits on (shift+tab to cycle)\x1b[0m".into());
        rows
    }

    /// One update, with `lines` finished lines printed above the live region.
    fn update(&mut self, lines: usize) -> Vec<u8> {
        let mut out = String::from("\x1b[?2026h");
        if self.live > 0 {
            for _ in 1..self.live {
                out.push_str("\x1b[2K\x1b[1A");
            }
            out.push_str("\x1b[2K\r");
        }
        for _ in 0..lines {
            out.push_str(&self.line(self.printed));
            out.push_str("\r\n");
            self.printed += 1;
        }
        let rows = self.live_rows();
        self.live = rows.len();
        out.push_str(&rows.join("\r\n"));
        out.push_str("\x1b[?2026l");
        self.frame += 1;
        out.into_bytes()
    }
}

/// A busy window: 50 sessions in the list, three of them working out of sight,
/// and one pane showing Claude Code at work in its terminal.
fn claude_window() -> App {
    let (mut app, _) = fake_app();
    app.snapshot.sessions = (0..50)
        .map(|n| {
            let mut info = session(&format!("s{n}"), &format!("/w/project-{}/task-{n}", n % 8));
            info.project = format!("project-{}", n % 8);
            info.state = if n < 4 { "working".into() } else { "done".into() };
            info
        })
        .collect();
    app.reorder(true);
    super::ui_tests::shown(&mut app, "s0");
    app.window_focused = true;
    app.refresh();
    app
}

/// The daemon's list again, as it sends it twice a second while sessions work out of sight.
fn sessions_again(app: &App) -> Message {
    Message::Daemon(vec![Event::Sessions {
        id: None,
        snapshot: app.snapshot.clone(),
        records: Vec::new(),
        details: Vec::new(),
        quiet: None,
    }])
}

/// What a frame costs while Claude Code works in the one visible pane and three sessions work
/// out of sight: the window thread (update, view, layout, drawing into layers), the bands of
/// rows painted again, and the GPU (preparing the text, drawing, reading back) when the
/// headless renderer has one. The numbers are in `docs/performance.md`.
#[test]
#[ignore = "a measurement, not a check"]
fn perf_terminal_under_load() {
    let mut app = claude_window();
    let mut window = Window::new(&app);
    window.gpu = true;
    window.gpu_delta = true;
    println!("renderer: {}", window.renderer.name());
    // The pane sizes the grid to the space it has; Claude Code draws at that width.
    settle(&mut window, &mut app);
    let grid = app.attached["s0"].screen.size();
    let mut claude = ClaudeCode::new(usize::from(grid.cols), 0);
    // Fill the history and the screen first.
    for _ in 0..80 {
        let bytes = claude.update(1);
        app.attached["s0"].screen.feed(&bytes);
    }
    settle(&mut window, &mut app);
    let blank = {
        let mut gpu = Vec::new();
        for _ in 0..10 {
            iced::advanced::Renderer::reset(
                &mut window.renderer,
                iced::Rectangle::new(Point::ORIGIN, SIZE),
            );
            let started = Instant::now();
            let size = iced::Size::new(SIZE.width as u32, SIZE.height as u32);
            let _ = window.renderer.screenshot(size, 1.0, iced::Color::BLACK);
            gpu.push(started.elapsed());
        }
        gpu.sort();
        gpu[gpu.len() / 2]
    };
    settle(&mut window, &mut app);
    println!(
        "hangar-next terminal under load (release, 1440x900, one {}x{} pane, 50 sessions, 3 working out of sight)",
        grid.cols, grid.rows
    );
    println!("empty frame on the GPU and read back: {:.2} ms", ms(blank));
    println!("GPU: a frame less the same frame drawn again");
    let frames = 480;
    // (label, subagents, finished lines printed per update, every how many updates)
    let cases: [(&str, usize, usize, usize); 4] = [
        ("spinner only", 0, 0, 1),
        ("streaming a line an update", 0, 1, 1),
        ("four subagents, a line every 3 updates", 4, 1, 3),
        ("diff, three lines an update", 0, 3, 1),
    ];
    for (label, subagents, lines, every) in cases {
        claude.subagents = subagents;
        let mut parse = Duration::ZERO;
        let drawn = app.attached["s0"].cache.drawn();
        let mut run = window.run(&mut app, frames, |app, n| {
            let bytes = claude.update(if n % every == 0 { lines } else { 0 });
            let started = Instant::now();
            app.attached["s0"].screen.feed(&bytes);
            parse += started.elapsed();
            // Three sessions working out of sight: the daemon's list twice a second.
            match n % 30 {
                0 => (sessions_again(app), Vec::new()),
                _ => (Message::Daemon(Vec::new()), Vec::new()),
            }
        });
        let bands = (app.attached["s0"].cache.drawn() - drawn) as f64 / frames as f64;
        println!("{}", run.line(label));
        println!(
            "  {bands:.1} bands painted a frame; parsing {:.3} ms an update on the reader thread",
            ms(parse / frames as u32)
        );
    }
}

/// What a stretch of frames under a load cost: every frame, the frames that carried a key, how
/// many messages reached `update` and how many times the view was rebuilt.
struct Loaded {
    run: Run,
    keys: Vec<Duration>,
    /// Frames by what brought them (see [`kind`]): how many, their summed and worst cost.
    kinds: std::collections::BTreeMap<&'static str, (u32, Duration, Duration)>,
    messages: usize,
    rebuilds: usize,
    slots: usize,
}

impl Loaded {
    fn line(&mut self, label: &str) -> String {
        let busy: Duration = self.run.frames.iter().sum();
        let span = SLOT * self.slots as u32;
        self.keys.sort();
        let n = self.keys.len();
        let key = |at: usize| self.keys.get(at.min(n.saturating_sub(1))).map_or(0.0, |d| ms(*d));
        let seconds = span.as_secs_f64();
        let kinds: Vec<String> = self
            .kinds
            .iter()
            .map(|(kind, (n, sum, worst))| {
                format!("{kind} {n} (mean {:.2}, worst {:.2} ms)", ms(*sum / *n), ms(*worst))
            })
            .collect();
        format!(
            "{label}: {:.0} messages and {:.0} view rebuilds a second, window thread busy {:.1} % \
             | frame with a key: median {:.2} ms, p95 {:.2} ms\n  {}\n  frames by cause: {}",
            self.messages as f64 / seconds,
            self.rebuilds as f64 / seconds,
            busy.as_secs_f64() / seconds * 100.0,
            key(n / 2),
            key(n * 95 / 100),
            self.run.line("a frame"),
            kinds.join(", ")
        )
    }
}

/// What brought a frame, the costliest cause first.
fn kind(messages: &[Message]) -> &'static str {
    use crate::chat::worker::Event as Read;
    let has = |want: &dyn Fn(&Message) -> bool| messages.iter().any(want);
    if has(&|m| matches!(m, Message::Chat(ChatMsg::Event(_, Read::Update(_))))) {
        "transcript line"
    } else if has(&|m| matches!(m, Message::Daemon(events) if !events.is_empty())) {
        "session list"
    } else if has(&|m| matches!(m, Message::Chat(ChatMsg::Event(..)))) {
        "subagents or status"
    } else if has(&|m| matches!(m, Message::Chat(ChatMsg::Edit(..)))) {
        "key"
    } else if has(&|m| matches!(m, Message::Daemon(_))) {
        "terminal output"
    } else if messages.is_empty() {
        "scroll, no rebuild"
    } else {
        "widget report"
    }
}

/// One frame of a 60 Hz screen: what arrives within it is handled in one update batch.
const SLOT: Duration = Duration::from_micros(16_667);

impl Window {
    /// `slots` frame times as iced runs them under a load: `load` says what reached the window
    /// in each (messages, and input events for the widgets). A slot with no message keeps the
    /// interface it has; a slot with neither messages nor events draws nothing.
    fn run_loaded(
        &mut self,
        app: &mut App,
        slots: usize,
        mut load: impl FnMut(&App, usize) -> (Vec<Message>, Vec<iced::Event>),
        key: impl Fn(usize) -> bool,
    ) -> Loaded {
        let cursor =
            iced::mouse::Cursor::Available(Point::new(SIZE.width / 2.0, SIZE.height / 2.0));
        let run = Run { cost: Cost::default(), frames: Vec::new(), gpu: Vec::new() };
        let kinds = std::collections::BTreeMap::new();
        let mut out = Loaded { run, keys: Vec::new(), kinds, messages: 0, rebuilds: 0, slots };
        let mut slot = 0;
        let mut carried: Option<(Vec<Message>, Vec<iced::Event>)> = None;
        while slot < slots {
            let (messages, mut events) = match carried.take() {
                Some(carried) => carried,
                None => load(app, slot),
            };
            let before = allocations();
            let started = Instant::now();
            out.messages += messages.len();
            let mut cause = kind(&messages);
            for message in messages {
                let _ = app.update(message);
            }
            let _ = app.subscription();
            let mut update = started.elapsed();
            let started = Instant::now();
            let element = app.view();
            let mut view = started.elapsed();
            let started = Instant::now();
            let cache = self.cache.take().unwrap_or_default();
            let mut ui = UserInterface::build(element, SIZE, cache, &mut self.renderer);
            let mut built = started.elapsed();
            out.rebuilds += 1;
            let mut counted = before;
            loop {
                let started = Instant::now();
                let mut all = vec![iced::Event::Window(iced::window::Event::RedrawRequested(
                    iced::time::Instant::now(),
                ))];
                all.append(&mut events);
                let mut published = Vec::new();
                let _ = ui.update(
                    &all,
                    cursor,
                    &mut self.renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut published,
                );
                let layout = started.elapsed() + built;
                let started = Instant::now();
                iced::advanced::Renderer::reset(
                    &mut self.renderer,
                    iced::Rectangle::new(Point::ORIGIN, SIZE),
                );
                ui.draw(
                    &mut self.renderer,
                    &self.theme,
                    &iced::advanced::renderer::Style { text_color: iced::Color::WHITE },
                    cursor,
                );
                let draw = started.elapsed();
                let cost =
                    Cost { update, view, layout, draw, allocations: allocations() - counted };
                out.run.cost.add(cost);
                out.run.frames.push(cost.total());
                if key(slot) {
                    out.keys.push(cost.total());
                }
                let entry = out.kinds.entry(cause).or_default();
                entry.0 += 1;
                entry.1 += cost.total();
                entry.2 = entry.2.max(cost.total());
                cause = kind(&[]);
                (update, view, built) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
                counted = allocations();
                slot += 1;
                // Slots that bring nothing draw nothing; the next one that does is drawn.
                let (mut next, next_events) = loop {
                    if slot >= slots {
                        break (Vec::new(), Vec::new());
                    }
                    let (next, next_events) = load(app, slot);
                    if !next.is_empty() || !next_events.is_empty() || !published.is_empty() {
                        break (next, next_events);
                    }
                    slot += 1;
                };
                if slot >= slots {
                    break;
                }
                next.splice(0..0, published);
                if !next.is_empty() {
                    carried = Some((next, next_events));
                    break;
                }
                events = next_events;
            }
            self.cache = Some(ui.into_cache());
        }
        out
    }
}

/// Claude Code at work in session `a`, shown in chat mode, while three other sessions work:
/// its spinner line redrawn every frame on the terminal kept attached behind the chat, a new
/// transcript line every 10 frames, its subagents every second, its status line every two, and
/// the daemon's session list twice a second with the other sessions' states moving.
struct Busy {
    follower: hangar_chat::Follower,
    path: PathBuf,
    lines: std::vec::IntoIter<String>,
    watch: crate::chat::worker::Watch,
    wakes: Arc<std::sync::atomic::AtomicU64>,
    seen: u64,
    /// Output of the grid while no view drew it, and the slot the daemon thread last handed
    /// that over in, as it does every `HIDDEN_EVERY`.
    hidden: Arc<AtomicBool>,
    hidden_at: usize,
    sessions: Vec<SessionInfo>,
    /// Off: nothing arrives, for the idle numbers beside the busy ones.
    on: bool,
}

const SPINNER: [&str; 6] = ["·", "✢", "✳", "✶", "✻", "✽"];

impl Busy {
    fn arrived(&mut self, app: &App, slot: usize) -> Vec<Message> {
        use std::io::Write as _;
        let mut out = Vec::new();
        if !self.on {
            return out;
        }
        let spinner = format!(
            "\x1b[22;1H\x1b[2K\x1b[38;5;174m{}\x1b[0m Shimmying… ({}s · ↑ {}k tokens · esc to interrupt)",
            SPINNER[slot % SPINNER.len()],
            slot / 60,
            slot / 7
        );
        app.attached["a"].screen.feed(spinner.as_bytes());
        let wakes = self.wakes.load(Ordering::Relaxed);
        let every = (HIDDEN_EVERY.as_secs_f64() / SLOT.as_secs_f64()).round() as usize;
        if wakes > self.seen {
            self.seen = wakes;
            out.push(Message::Daemon(Vec::new()));
        } else if slot >= self.hidden_at + every && self.hidden.swap(false, Ordering::Relaxed) {
            self.hidden_at = slot;
            out.push(Message::Daemon(Vec::new()));
        }
        let event = |event| Message::Chat(ChatMsg::Event(self.watch.clone(), event));
        if slot.is_multiple_of(10)
            && let Some(line) = self.lines.next()
            && let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(&self.path)
        {
            let _ = writeln!(file, "{line}");
            let update = self.follower.poll().unwrap_or_default();
            if !update.is_empty() {
                out.push(event(crate::chat::worker::Event::Update(Arc::new(update))));
            }
        }
        if slot % 60 == 30 {
            let agents = (0..3)
                .map(|n| crate::chat::worker::Agent {
                    info: hangar_chat::Subagent {
                        agent_id: format!("agent-{n}"),
                        transcript: self.path.with_extension(format!("{n}.jsonl")),
                        tool_use_id: None,
                        agent_type: Some("Explore".into()),
                        description: Some(format!("revisa la parte {n}")),
                        finished: false,
                        background: true,
                    },
                    running: true,
                    ended: None,
                    name: None,
                    activity: hangar_chat::Activity { tools: slot / 60 + n, ..Default::default() },
                })
                .collect();
            out.push(event(crate::chat::worker::Event::Tasks { agents, commands: Vec::new() }));
        }
        if slot % 120 == 60 {
            let status = crate::chat::status::Status {
                model: Some("Opus".into()),
                context: Some(40_000 + slot as u64 * 10),
                window: Some(200_000),
                percent: Some(20.0),
                cost_usd: Some(1.5),
                five_hour: Some(30.0),
                seven_day: Some(10.0),
                source: crate::chat::status::Source::StatusLine,
            };
            out.push(event(crate::chat::worker::Event::Status(Some(status))));
        }
        if slot % 30 == 15 {
            let states = ["working", "needs-you", "working", "done"];
            let mut sessions = self.sessions.clone();
            for (n, session) in sessions.iter_mut().enumerate().skip(1).take(3) {
                session.state = states[(slot / 30 + n) % states.len()].into();
            }
            out.push(Message::Daemon(vec![Event::Sessions {
                id: None,
                snapshot: Snapshot { sessions, ..Default::default() },
                records: Vec::new(),
                details: Vec::new(),
                quiet: None,
            }]));
        }
        out
    }
}

/// A letter typed into the chat's box every six frames, beside what `busy` brings.
fn typing(busy: &mut Busy) -> impl FnMut(&App, usize) -> (Vec<Message>, Vec<iced::Event>) + '_ {
    move |app: &App, slot: usize| {
        let mut messages = busy.arrived(app, slot);
        if slot.is_multiple_of(6) {
            let letter = if slot % 36 == 30 { ' ' } else { 'a' };
            let edit = iced::widget::text_editor::Action::Edit(
                iced::widget::text_editor::Edit::Insert(letter),
            );
            messages.push(Message::Chat(ChatMsg::Edit("a".into(), edit)));
        }
        (messages, Vec::new())
    }
}

/// The list pulled 40 px every frame, beside what `busy` brings.
fn scrolling(busy: &mut Busy) -> impl FnMut(&App, usize) -> (Vec<Message>, Vec<iced::Event>) + '_ {
    move |app: &App, slot: usize| (busy.arrived(app, slot), vec![wheel(40.0)])
}

/// Chat mode while Claude Code and its subagents work, beside the same chat idle: typing a
/// letter every six frames, and pulling the list 40 px a frame. The numbers are the ones
/// `docs/performance.md` lists under "Chat mode while agents work".
#[test]
#[ignore = "a measurement, not a check"]
fn perf_chat_under_load() {
    // The other sessions change state: their toasts and chime stay off this machine's desktop.
    terminal::NO_PROGRAMS.with(|n| n.set(true));
    let rounds = 150;
    let (mut app, _scratch, follower, path) = chat_window(rounds);
    let mut sessions = vec![session("a", "/w/hangar/x")];
    sessions.extend((1..40).map(|n| {
        let mut info = session(&format!("s{n}"), &format!("/w/project-{}/task-{n}", n % 8));
        info.project = format!("project-{}", n % 8);
        info.state = if n < 4 { "working".into() } else { "done".into() };
        info
    }));
    sessions[0].state = "working".into();
    app.snapshot.sessions = sessions.clone();
    app.reorder(true);
    let wakes = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let counter = wakes.clone();
    let hidden = Arc::new(AtomicBool::new(false));
    let missed = hidden.clone();
    let screen = Screen::detached_waking(
        GRID,
        app.palette.terminal,
        app.views.clone(),
        move || {
            counter.fetch_add(1, Ordering::Relaxed);
        },
        move || missed.store(true, Ordering::Relaxed),
    );
    if let Some(attached) = app.attached.get_mut("a") {
        attached.screen = screen;
    }
    for n in 0..60 {
        app.attached["a"].screen.feed(&output(n));
    }
    let watch = crate::chat::worker::Watch {
        session: "a".into(),
        source: crate::chat::worker::Source::Session {
            transcript: path.clone(),
            cwd: PathBuf::from("/w/hangar/x"),
            claude: None,
            statusline: PathBuf::new(),
        },
    };
    let lines: Vec<String> = (rounds..rounds + 40).flat_map(round).collect();
    let mut busy = Busy {
        follower,
        path,
        lines: lines.into_iter(),
        watch,
        wakes,
        seen: 0,
        hidden,
        hidden_at: 0,
        sessions,
        on: false,
    };
    let mut window = Window::new(&app);
    settle(&mut window, &mut app);
    let slots = 180;
    let keyed = |slot: usize| slot.is_multiple_of(6);
    let mut quiet_typing = window.run_loaded(&mut app, slots, typing(&mut busy), keyed);
    busy.on = true;
    let mut busy_typing = window.run_loaded(&mut app, slots, typing(&mut busy), keyed);
    busy.on = false;
    let _ = window.run(&mut app, 5, |_, _| (Message::Ignore, vec![wheel(-100_000.0)]));
    settle(&mut window, &mut app);
    let mut quiet_scroll = window.run_loaded(&mut app, slots, scrolling(&mut busy), |_| false);
    let _ = window.run(&mut app, 5, |_, _| (Message::Ignore, vec![wheel(-100_000.0)]));
    settle(&mut window, &mut app);
    busy.on = true;
    let mut busy_scroll = window.run_loaded(&mut app, slots, scrolling(&mut busy), |_| false);
    println!(
        "hangar-next chat under load (release, 1440x900, one pane in chat mode, 40 sessions, {rounds} rounds, {slots} frames of 16.7 ms each)"
    );
    println!("{}", quiet_typing.line("typing, nothing working"));
    println!("{}", busy_typing.line("typing while Claude Code works"));
    println!("{}", quiet_scroll.line("scrolling, nothing working"));
    println!("{}", busy_scroll.line("scrolling while Claude Code works"));
}
