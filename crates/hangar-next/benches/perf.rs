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
        Window { renderer, cache: Some(user_interface::Cache::default()), theme: app.theme() }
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
