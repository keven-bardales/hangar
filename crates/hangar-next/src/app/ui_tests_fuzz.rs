//! A crash hunt: thousands of random steps against the whole window with the fake daemon.
//! Keys, clicks, drags, the wheel, window sizes from 1x1 to 4K, the three modes, Ctrl+K,
//! sessions coming and going, terminal output and conversations full of odd Unicode (emoji,
//! combining marks, right to left text, tabs, very long lines), and code view answers that
//! arrive late. Any panic is a bug; the test lists every distinct one with the steps that led
//! to it. Ignored by default because it takes minutes:
//! `cargo test -p hangar-next fuzz -- --ignored --nocapture`, with `HANGAR_FUZZ_STEPS` and
//! `HANGAR_FUZZ_SEED` to change the run, `HANGAR_FUZZ_DRAW` for how often the canvases are drawn
//! and `HANGAR_FUZZ_LOG` to print every step.
//!
//! Every simulator makes its own renderer; a wgpu one costs half a second, and a run that made
//! about 2,000 of them ended in a segfault outside Rust. A long run therefore lays out on the CPU
//! with `ICED_TEST_BACKEND=tiny-skia` and `HANGAR_FUZZ_DRAW` past the step count; a shorter one
//! with the default renderer draws every few steps.

use super::ui_tests::{Fake, app, session, shown};
use super::ui_tests_chat::{Scratch, answered, said};
use super::*;
use crate::ide::Msg as IdeMsg;
use hangar_chat::Follower;
use hangar_proto::code::{CodeAnswer, ReviewBase, ReviewFrom, ReviewedFile, TreeRow};
use iced::keyboard::key::Named;
use iced_test::simulator::{self, Simulator};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// A small deterministic generator, so a seed replays the same run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    fn float(&mut self, max: f32) -> f32 {
        (self.next() % 1_000_000) as f32 / 1_000_000.0 * max
    }
}

/// Pieces of text that broke or could break text handling: clusters of several code points,
/// marks stacked on one letter, both directions in one line, wide characters, controls.
const ODD: &[&str] = &[
    "👩‍👩‍👧‍👦",
    "🏳️‍🌈",
    "🇦🇷🇭🇳",
    "e\u{301}\u{302}\u{303}\u{304}",
    "Z\u{334}\u{321}\u{32a}a\u{338}\u{322}l\u{336}g\u{335}o\u{337}",
    "שלום עולם",
    "مرحبا بالعالم",
    "\u{202e}reversed\u{202c}",
    "\u{200d}\u{200b}\u{feff}",
    "日本語の文章です",
    "ＦＵＬＬ　ＷＩＤＴＨ",
    "\t\ttabs\t",
    "ﷺ",
    "a\u{0}b",
    "\r",
    "é",
    "ß",
    "İ",
    "ǅ",
    "`code`",
    "**bold**",
    "[link](https://example.com/ñ)",
    "src/odd.rs:3:2",
    "| a | 👍 |\n|---|---|\n| é | 日本 |",
    "```rust\nlet s = \"👩‍👩‍👧\";\n```",
    "> quote 🏳️‍🌈",
    "- item\n  - nested é\u{301}",
    "# Título",
    " ",
    "",
];

fn odd(rng: &mut Rng) -> String {
    let mut text = String::new();
    for _ in 0..1 + rng.below(5) {
        text.push_str(rng.pick(ODD));
        if rng.chance(30) {
            text.push(' ');
        }
    }
    if rng.chance(5) {
        // A very long line, the kind a minified file or a log has.
        text.push_str(&"abc👍déf ".repeat(400 + rng.below(800)));
    }
    text
}

/// Terminal output: odd text, colours, the alternate screen, cursor jumps far off the grid,
/// links, shell marks, mouse modes, bells and bytes that are not UTF-8.
fn output(rng: &mut Rng) -> Vec<u8> {
    const ESCAPES: &[&[u8]] = &[
        b"\x1b[31m",
        b"\x1b[0m",
        b"\x1b[1;4;7m",
        b"\x1b[2J",
        b"\x1b[H",
        b"\x1b[999;999H",
        b"\x1b[?1049h",
        b"\x1b[?1049l",
        b"\x1b[?1000h\x1b[?1006h",
        b"\x1b[?1000l",
        b"\x1b[?2004h",
        b"\x1b[?1007h",
        b"\x1b]8;;https://example.com/\xc3\xb1\x1b\\link\x1b]8;;\x1b\\",
        b"\x1b]8;id=x;javascript:alert(1)\x1b\\bad\x1b]8;;\x1b\\",
        b"\x1b]133;A\x07$ \x1b]133;B\x07",
        b"\x1b]133;C\x07",
        b"\x1b]133;D;0\x07",
        b"\x1b]7;file:///c/odd/\xf0\x9f\x91\x8d\x07",
        b"\x1b]0;title \xe2\x80\xae\x07",
        b"\x07",
        b"\xff\xfe\xc3",
        b"\r\n",
        b"\x1b[3J",
        b"\x1b[5 q",
        b"\x1b[r",
        b"\x1b[2;3r",
        b"\x1b[10L",
        b"\x1b[10M",
        b"\x1b[100@",
        b"\x1b[100P",
        b"\x08\x08\x08",
    ];
    let mut bytes = Vec::new();
    for _ in 0..1 + rng.below(8) {
        if rng.chance(50) {
            bytes.extend_from_slice(rng.pick(ESCAPES));
        } else {
            bytes.extend_from_slice(odd(rng).as_bytes());
        }
    }
    bytes
}

/// A transcript line by him or by the agent, odd text inside, sometimes a tool call.
fn transcript_line(rng: &mut Rng, n: usize) -> String {
    match rng.below(5) {
        0 => said(&odd(rng)),
        1 | 2 => answered(&odd(rng)),
        3 => serde_json::json!({"type":"assistant","timestamp":"2026-11-28T14:00:05.000Z",
            "message":{"content":[
                {"type":"text","text":odd(rng)},
                {"type":"tool_use","id":format!("t{n}"),"name":"Edit","input":{
                    "file_path":"src/odd.rs","old_string":odd(rng),"new_string":odd(rng)}}]}})
        .to_string(),
        _ => serde_json::json!({"type":"user","timestamp":"2026-11-28T14:00:06.000Z",
            "message":{"content":[{"type":"tool_result","tool_use_id":format!("t{}", n.saturating_sub(1)),
                "content":odd(rng)}]}})
        .to_string(),
    }
}

/// A unified diff of two files whose lines are odd text, parsed the way the daemon sends it.
fn review(rng: &mut Rng) -> hangar_client::CodeReply {
    let mut patch = String::new();
    for file in ["src/odd.rs", "docs/ñandú 👍.md"] {
        patch.push_str(&format!(
            "diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n@@ -1,4 +1,5 @@\n"
        ));
        for _ in 0..4 {
            let sign = *rng.pick(&[' ', '-', '+']);
            let line = odd(rng).replace(['\n', '\r'], " ");
            patch.push_str(&format!("{sign}{line}\n"));
        }
        patch.push_str("+tail\n");
    }
    let files = hangar_files::diff::parse(&patch)
        .into_iter()
        .map(|diff| ReviewedFile { diff, viewed: false })
        .collect();
    Ok(CodeAnswer::Review { base: None, from: ReviewFrom::SessionStart, viewed: 0, files })
}

/// The folder every session works in: files with odd names and odd text, for the code view.
fn worktree(rng: &mut Rng) -> Scratch {
    let scratch = Scratch::new();
    std::fs::create_dir_all(scratch.0.join("src")).expect("the folder is made");
    std::fs::create_dir_all(scratch.0.join("docs")).expect("the folder is made");
    let text: String = (0..60).map(|_| odd(rng) + "\n").collect();
    std::fs::write(scratch.0.join("src/odd.rs"), &text).expect("written");
    std::fs::write(scratch.0.join("docs/ñandú 👍.md"), &text).expect("written");
    std::fs::write(scratch.0.join("src/crlf.txt"), text.replace('\n', "\r\n")).expect("written");
    let lines: Vec<String> = (0..80).map(|n| transcript_line(rng, n)).collect();
    std::fs::write(scratch.0.join("s.jsonl"), lines.join("\n") + "\n").expect("written");
    scratch
}

const IDS: [&str; 6] = ["a", "b", "c", "d", "e", "f"];

/// The window with two sessions in the odd worktree, `a` on screen with a terminal and a
/// conversation read from the odd transcript.
fn world(scratch: &Scratch) -> (App, Arc<Fake>) {
    let (mut app, fake) = app();
    let folder = scratch.0.clone();
    app.snapshot.sessions = vec![session("a", "/x"), session("b", "/x")];
    for s in &mut app.snapshot.sessions {
        s.folder = folder.clone();
    }
    app.reorder(true);
    shown(&mut app, "a");
    let path = scratch.0.join("s.jsonl");
    if let Ok((_, update)) = Follower::open(&path, &scratch.0, 80, 400) {
        app.local.sessions.entry("a".into()).or_default().transcript = Some(path);
        app.chats.entry("a".into()).or_default().main.apply(update);
    }
    (app, fake)
}

fn sim(app: &App, size: iced::Size) -> Simulator<'_, Message> {
    let settings = iced::Settings {
        fonts: FONTS.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect(),
        default_font: UI,
        ..iced::Settings::default()
    };
    Simulator::with_size(settings, size, app.view())
}

fn key_event(key: keyboard::Key, modifiers: keyboard::Modifiers, pressed: bool) -> keyboard::Event {
    let text = match (&key, modifiers.control()) {
        (keyboard::Key::Character(c), false) => Some(c.clone()),
        (keyboard::Key::Named(Named::Space), false) => Some(" ".into()),
        _ => None,
    };
    let physical = keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified);
    match pressed {
        true => keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: physical,
            location: keyboard::Location::Standard,
            modifiers,
            text,
            repeat: false,
        },
        false => keyboard::Event::KeyReleased {
            key: key.clone(),
            modified_key: key,
            physical_key: physical,
            location: keyboard::Location::Standard,
            modifiers,
        },
    }
}

fn random_key(rng: &mut Rng) -> (keyboard::Key, keyboard::Modifiers) {
    const NAMED: &[Named] = &[
        Named::Enter,
        Named::Escape,
        Named::Tab,
        Named::ArrowUp,
        Named::ArrowDown,
        Named::ArrowLeft,
        Named::ArrowRight,
        Named::PageUp,
        Named::PageDown,
        Named::Home,
        Named::End,
        Named::Backspace,
        Named::Delete,
        Named::Insert,
        Named::Space,
        Named::F1,
        Named::F2,
        Named::F8,
        Named::F11,
        Named::F12,
    ];
    const CHARS: &[&str] = &[
        "a", "k", "p", "f", "h", "b", "d", "l", "e", "w", "n", "t", "r", "u", "y", "i", "m", "x",
        "g", "o", "c", "v", "z", "1", "2", "3", "9", "0", "/", ".", "=", "-", "+", ":", "#", "@",
        "é", "ñ", "👍",
    ];
    let key = match rng.chance(40) {
        true => keyboard::Key::Named(*rng.pick(NAMED)),
        false => keyboard::Key::Character((*rng.pick(CHARS)).into()),
    };
    let modifiers = match rng.below(10) {
        0..=3 => keyboard::Modifiers::empty(),
        4 | 5 => keyboard::Modifiers::CTRL,
        6 | 7 => keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT,
        8 => keyboard::Modifiers::ALT,
        _ => keyboard::Modifiers::SHIFT,
    };
    (key, modifiers)
}

const SIZES: &[(f32, f32)] = &[
    (1440.0, 900.0),
    (1280.0, 800.0),
    (1920.0, 1080.0),
    (1100.0, 700.0),
    (800.0, 600.0),
    (480.0, 320.0),
    (200.0, 150.0),
    (50.0, 30.0),
    (1.0, 1.0),
    (3840.0, 2160.0),
    (5000.0, 400.0),
    (400.0, 3000.0),
];

/// What one step did, for the trail printed with a panic.
fn describe(kind: usize, detail: &str) -> String {
    const NAMES: [&str; 14] = [
        "key",
        "type",
        "click",
        "right-click",
        "wheel",
        "hover",
        "drag",
        "resize",
        "action",
        "sessions",
        "output",
        "timer",
        "code view",
        "daemon event",
    ];
    format!("{} {detail}", NAMES.get(kind).copied().unwrap_or("?"))
}

/// Runs what a simulator produced through the window, as the runtime would, with the window
/// events its subscription would have turned into messages.
fn deliver(app: &mut App, messages: Vec<Message>, events: &[iced::Event]) {
    for event in events {
        let status = iced::event::Status::Ignored;
        if let Some(message) = window_event(event.clone(), status, iced::window::Id::unique()) {
            let _ = app.update(message);
        }
    }
    for message in messages {
        let _ = app.update(message);
    }
}

/// `HANGAR_FUZZ_LOG`: each step is told before it runs too, for one that never returns.
static LOUD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One random step; returns what it did.
fn step(app: &mut App, rng: &mut Rng, size: &mut iced::Size, scratch: &Scratch) -> String {
    let kind = rng.below(14);
    let at = Point::new(rng.float(size.width), rng.float(size.height));
    if LOUD.load(Ordering::Relaxed) {
        eprintln!("fuzz starts {} at {at:?} in {size:?}", describe(kind, ""));
    }
    let detail = match kind {
        0 => {
            let (key, modifiers) = random_key(rng);
            let detail = format!("{key:?} {modifiers:?}");
            let (messages, ignored) = {
                let mut ui = sim(app, *size);
                let statuses = ui.simulate([
                    iced::Event::Keyboard(key_event(key.clone(), modifiers, true)),
                    iced::Event::Keyboard(key_event(key.clone(), modifiers, false)),
                ]);
                let ignored = statuses.first() == Some(&iced::event::Status::Ignored);
                (ui.into_messages().collect::<Vec<_>>(), ignored)
            };
            deliver(app, messages, &[]);
            if ignored {
                let _ = app.update(Message::Key(key_event(key, modifiers, true)));
            }
            detail
        }
        1 => {
            let text = odd(rng);
            let short: String = text.chars().take(40).collect();
            let messages: Vec<Message> = {
                let mut ui = sim(app, *size);
                ui.point_at(at);
                let _ = ui.simulate(simulator::click());
                let _ = ui.typewrite(&text);
                ui.into_messages().collect()
            };
            deliver(app, messages, &[]);
            format!("at {at:?} {short:?}")
        }
        2 => {
            let clicks = 1 + rng.below(3);
            let events = [iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: at })];
            let messages: Vec<Message> = {
                let mut ui = sim(app, *size);
                ui.point_at(at);
                for _ in 0..clicks {
                    let _ = ui.simulate(simulator::click());
                }
                ui.into_messages().collect()
            };
            deliver(app, messages, &events);
            format!("x{clicks} at {at:?}")
        }
        3 => {
            let right = iced::mouse::Button::Right;
            let messages: Vec<Message> = {
                let mut ui = sim(app, *size);
                ui.point_at(at);
                let _ = ui.simulate([
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(right)),
                    iced::Event::Mouse(iced::mouse::Event::ButtonReleased(right)),
                ]);
                ui.into_messages().collect()
            };
            deliver(app, messages, &[]);
            format!("at {at:?}")
        }
        4 => {
            let delta = match rng.chance(50) {
                true => iced::mouse::ScrollDelta::Lines { x: 0.0, y: rng.float(20.0) - 10.0 },
                false => iced::mouse::ScrollDelta::Pixels {
                    x: rng.float(40.0) - 20.0,
                    y: rng.float(4000.0) - 2000.0,
                },
            };
            let messages: Vec<Message> = {
                let mut ui = sim(app, *size);
                ui.point_at(at);
                let _ =
                    ui.simulate([iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta })]);
                ui.into_messages().collect()
            };
            deliver(app, messages, &[]);
            format!("{delta:?} at {at:?}")
        }
        5 => {
            let event = iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: at });
            let messages: Vec<Message> = {
                let mut ui = sim(app, *size);
                let _ = ui.simulate([event.clone()]);
                ui.into_messages().collect()
            };
            deliver(app, messages, &[event]);
            // The hover card and tooltips open on timers the test never runs.
            if let Some(peek) = &app.peek {
                let id = peek.id.clone();
                let _ = app.update(Message::PeekOpen(rng.below(4) as u64));
                let _ = app.update(Message::PeekEnter(id));
            }
            format!("to {at:?}")
        }
        6 => {
            let to = Point::new(rng.float(size.width), rng.float(size.height));
            let left = iced::mouse::Button::Left;
            let messages: Vec<Message> = {
                let mut ui = sim(app, *size);
                ui.point_at(at);
                let _ = ui.simulate([
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(left)),
                    iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: to }),
                    iced::Event::Mouse(iced::mouse::Event::ButtonReleased(left)),
                ]);
                ui.into_messages().collect()
            };
            deliver(app, messages, &[]);
            format!("{at:?} to {to:?}")
        }
        7 => {
            let (w, h) = *rng.pick(SIZES);
            *size = iced::Size::new(w, h);
            let resized = iced::Event::Window(iced::window::Event::Resized(*size));
            deliver(app, Vec::new(), &[resized]);
            if rng.chance(10) {
                // Minimized and back.
                let gone = iced::Size::new(0.0, 0.0);
                let minimized = iced::Event::Window(iced::window::Event::Resized(gone));
                deliver(app, Vec::new(), &[minimized]);
                let back = iced::Event::Window(iced::window::Event::Resized(*size));
                deliver(app, Vec::new(), &[back]);
            }
            format!("{w}x{h}")
        }
        8 => {
            let action = *rng.pick(ACTIONS);
            let _ = app.update(Message::Run(action));
            format!("{action:?}")
        }
        9 => {
            // Sessions come and go, change state and name, wake and sleep.
            let mut sessions = app.snapshot.sessions.clone();
            let detail = match rng.below(4) {
                0 if sessions.len() < IDS.len() => {
                    let id = IDS.iter().find(|id| !sessions.iter().any(|s| &s.id == *id));
                    let mut s = session(id.copied().unwrap_or("f"), "/x");
                    s.folder = scratch.0.clone();
                    s.name = odd(rng);
                    s.project = odd(rng);
                    s.branch = odd(rng);
                    sessions.push(s);
                    "one more".to_string()
                }
                1 if !sessions.is_empty() => {
                    let gone = sessions.remove(rng.below(sessions.len()));
                    format!("{} gone", gone.id)
                }
                2 => {
                    sessions.reverse();
                    "reversed".to_string()
                }
                _ => {
                    for s in &mut sessions {
                        s.state =
                            (*rng.pick(&["working", "needs-you", "done", "paused", "?"])).into();
                        s.asleep = rng.chance(20);
                        if rng.chance(30) {
                            s.name = odd(rng);
                        }
                        s.waiting = rng.chance(30).then(|| odd(rng));
                    }
                    "states".to_string()
                }
            };
            let snapshot = Snapshot { sessions, ..Snapshot::default() };
            let event = Event::Sessions {
                id: None,
                snapshot,
                records: Vec::new(),
                details: Vec::new(),
                quiet: None,
            };
            let _ = app.update(Message::Daemon(vec![event]));
            detail
        }
        10 => {
            let ids: Vec<String> = app.attached.keys().cloned().collect();
            if ids.is_empty() {
                let id = (*rng.pick(&IDS)).to_string();
                if app.session(&id).is_some() {
                    shown(app, &id);
                }
                return describe(kind, &format!("shown {id}"));
            }
            let id = rng.pick(&ids).clone();
            let bytes = output(rng);
            app.attached[&id].screen.feed(&bytes);
            app.refresh();
            format!(
                "{id} {} bytes {}",
                bytes.len(),
                bytes.escape_ascii().to_string().chars().take(600).collect::<String>()
            )
        }
        11 => {
            let n = rng.below(6) as u64;
            let message = match rng.below(8) {
                0 => Message::Tick,
                1 => Message::PeekExpire(n),
                2 => Message::LeaderTimeout(n),
                3 => Message::Guide(n),
                4 => Message::LinkTip(n),
                5 => Message::FindRun(n),
                6 => Message::PeekLeave,
                _ => Message::CloseOverlay,
            };
            let detail = format!("{message:?}");
            let _ = app.update(message);
            detail
        }
        12 => {
            let id = app.focused().map(String::from).unwrap_or_else(|| "a".into());
            let msg = match rng.below(5) {
                0 => IdeMsg::Reviewed(
                    rng.pick(&[ReviewBase::Session, ReviewBase::Uncommitted, ReviewBase::Branch])
                        .clone(),
                    review(rng),
                ),
                1 => IdeMsg::Rows(
                    rng.below(6) as u64,
                    Ok(CodeAnswer::Rows {
                        rows: ["src", "src/odd.rs", "src/crlf.txt", "docs", "docs/ñandú 👍.md"]
                            .iter()
                            .map(|p| TreeRow {
                                path: (*p).into(),
                                label: p.rsplit('/').next().unwrap_or(p).into(),
                                depth: p.matches('/').count() as u32,
                                is_dir: !p.contains('.'),
                                expanded: true,
                                change: rng.chance(30).then(|| "M".into()),
                                ignored: false,
                            })
                            .collect(),
                    }),
                ),
                2 => IdeMsg::RowClicked(
                    (*rng.pick(&["src/odd.rs", "src/crlf.txt", "docs/ñandú 👍.md", "src"])).into(),
                ),
                3 => {
                    let file = *rng.pick(&["src/odd.rs", "src/crlf.txt", "docs/ñandú 👍.md"]);
                    // A line and column that may be stale: past the end, or inside a character.
                    let place = (rng.below(120), rng.below(300));
                    IdeMsg::Open(scratch.0.join(file), Some(place))
                }
                _ => IdeMsg::Changed(Ok(CodeAnswer::Changed {
                    generation: rng.below(10) as u64,
                    paths: vec!["src/odd.rs".into()],
                    git: true,
                    everything: rng.chance(50),
                })),
            };
            let detail = format!("{id} {:?}", std::mem::discriminant(&msg));
            if rng.chance(50) {
                let _ = app.update(Message::Run(Action::ModeCode));
            }
            let _ = app.update(Message::Ide(id, msg));
            detail
        }
        _ => {
            let id = (*rng.pick(&IDS)).to_string();
            let event = match rng.below(5) {
                0 => Event::Title { session: id.clone(), title: odd(rng) },
                1 => Event::Bell { session: id.clone() },
                2 => Event::Exited { session: id.clone() },
                3 => Event::Resized {
                    session: id.clone(),
                    cols: rng.below(400) as u16,
                    rows: rng.below(200) as u16,
                },
                _ => Event::Redraw { session: id.clone() },
            };
            let detail = format!("{event:?}");
            let _ = app.update(Message::Daemon(vec![event]));
            detail.chars().take(80).collect()
        }
    };
    describe(kind, &detail)
}

/// Actions the window runs from keys and buttons, those that open nothing outside it.
const ACTIONS: &[Action] = &[
    Action::Bandeja,
    Action::WhileAway,
    Action::SessionList,
    Action::Context,
    Action::Terminal,
    Action::Conversation,
    Action::Tree,
    Action::Changes,
    Action::Commits,
    Action::Branch,
    Action::OpenFile,
    Action::SearchFiles,
    Action::FindInTerminal,
    Action::LinkPicker,
    Action::Rename,
    Action::NewSession,
    Action::DoNotDisturb,
    Action::Palette,
    Action::GoNeeds,
    Action::SplitBeside,
    Action::SplitBelow,
    Action::FocusLeft,
    Action::FocusDown,
    Action::FocusUp,
    Action::FocusRight,
    Action::ClosePane,
    Action::EqualPanes,
    Action::ZoomPane,
    Action::Copy,
    Action::Paste,
    Action::ToggleSidebar,
    Action::ZoomIn,
    Action::ZoomOut,
    Action::ZoomReset,
    Action::PreviousSession,
    Action::NextSession,
    Action::ScrollPageUp,
    Action::ScrollPageDown,
    Action::ClearFilters,
    Action::AttentionMode,
    Action::FilterProjects,
    Action::Filters,
    Action::CloseSession,
    Action::PreviousRecent,
    Action::OpenCard(1),
    Action::OpenCard(5),
    Action::NextTab,
    Action::PreviousTab,
    Action::NewWorktree,
    Action::NewChat,
    Action::PanelMode,
    Action::Notifications,
    Action::FullScreen,
    Action::CloseTab,
    Action::ModeBack,
    Action::ModeForward,
    Action::ModeTerminal,
    Action::ModeChat,
    Action::ModeCode,
    Action::FocusMode,
    Action::Unread,
    Action::Pause,
];

/// The first line of a panic's message, which tells one bug from another.
fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    let text = payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_string()))
        .unwrap_or_else(|| "a panic with no message".into());
    text.lines().next().unwrap_or_default().to_string()
}

#[test]
#[ignore = "thousands of steps; run with --ignored"]
fn fuzz_the_window_with_random_input_and_odd_text() {
    let steps: usize =
        std::env::var("HANGAR_FUZZ_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(3000);
    let seed: u64 =
        std::env::var("HANGAR_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0x5eed_cafe);
    terminal::NO_PROGRAMS.with(|n| n.set(true));
    let mut rng = Rng(seed | 1);
    let scratch = worktree(&mut rng);
    let (mut app, _fake) = world(&scratch);
    let mut size = iced::Size::new(1440.0, 900.0);
    let mut trail: VecDeque<String> = VecDeque::new();
    let mut found: Vec<(String, usize, Vec<String>)> = Vec::new();
    let theme = app.theme();
    let every: usize =
        std::env::var("HANGAR_FUZZ_DRAW").ok().and_then(|s| s.parse().ok()).unwrap_or(15);
    // Every step on stderr as it runs, for a crash that kills the process (a segfault in a
    // renderer) and leaves no panic to report.
    let loud = std::env::var_os("HANGAR_FUZZ_LOG").is_some();
    LOUD.store(loud, Ordering::Relaxed);
    for n in 0..steps {
        if n % 100 == 0 {
            eprintln!("fuzz: step {n} of {steps}");
        }
        // The step is told before it runs, so a panic names it.
        let mut did = String::new();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let began = std::time::Instant::now();
            did = step(&mut app, &mut rng, &mut size, &scratch);
            if loud {
                eprintln!("fuzz {n}: {did}");
            }
            trail.push_back(format!("{n}: {did}"));
            if trail.len() > 25 {
                trail.pop_front();
            }
            // Laying out runs every view; drawing runs the canvases, every few steps.
            let stepped = began.elapsed();
            let viewed = std::time::Instant::now();
            drop(app.view());
            let view_took = viewed.elapsed();
            let laid = std::time::Instant::now();
            let mut ui = sim(&app, size);
            let layout_took = laid.elapsed();
            if loud && (stepped + view_took + layout_took).as_secs_f32() > 1.0 {
                let focused = app.focused().map(String::from);
                let mode = focused.as_deref().map(|f| app.mode_of(f));
                eprintln!(
                    "fuzz slow {n}: step {stepped:?} view {view_took:?} layout {layout_took:?} at {size:?}, {focused:?} in {mode:?}; {} panes, {} sessions, {} attached, {} notices, {} events, sidebar {}, overlay {}",
                    app.panes.len(),
                    app.snapshot.sessions.len(),
                    app.attached.len(),
                    app.inbox.items().len(),
                    app.events.len(),
                    app.sidebar,
                    !matches!(app.overlay, Overlay::None),
                );
            }
            // The headless renderer draws at twice the size and its textures stop at 8192.
            if n % every == 0 && size.width.max(size.height) <= 4096.0 {
                trail.push_back(format!("{n}: drawn at {}x{}", size.width, size.height));
                let _ = ui.snapshot(&theme);
                let _ = trail.pop_back();
            }
        }));
        if let Err(payload) = outcome {
            let text = panic_text(payload.as_ref());
            eprintln!("step {n} panicked: {text}");
            found.push((text, n, trail.iter().cloned().collect()));
            // A panic while the renderer holds its font system poisons it for every later
            // step, so the run stops at the first one; fix it and run again.
            break;
        }
    }
    let _ = window_resized(iced::Size::new(1440.0, 900.0));
    terminal::NO_PROGRAMS.with(|n| n.set(false));
    for (text, n, trail) in &found {
        eprintln!("\n=== {text} (first at step {n}) after:");
        for line in trail {
            eprintln!("  {line}");
        }
    }
    assert!(found.is_empty(), "{} distinct panics, listed above", found.len());
}
