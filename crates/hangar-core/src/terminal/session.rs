//! A child process on a pseudoterminal and the grid it writes to. `alacritty_terminal` reads the
//! PTY and parses on its own thread, through a Unix PTY or ConPTY, so nothing here blocks the UI.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, Options, Shell};

use super::{Launch, SCROLLBACK_LINES, palette};
use alacritty_terminal::vte::ansi::Processor;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
    pub cell_w: u16,
    pub cell_h: u16,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

impl From<Size> for WindowSize {
    fn from(s: Size) -> WindowSize {
        WindowSize {
            num_lines: s.rows as u16,
            num_cols: s.cols as u16,
            cell_width: s.cell_w,
            cell_height: s.cell_h,
        }
    }
}

/// What the UI thread is told, beyond "draw again".
pub enum Notice {
    Redraw,
    Title(String),
    Copy(String),
    Bell,
    Exited,
}

/// Where a session's notices go. It is called on whichever thread parsed the output.
pub type Notify = Box<dyn Fn(Notice) + Send + Sync>;

/// What a session drawn for a daemon sends back to it instead of to a child of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remote {
    /// Bytes typed into the session.
    Input(Vec<u8>),
    /// The size the session is now drawn at.
    Resize(Size),
}

/// Carries a linked session's input and size to wherever its program runs.
pub type Link = Box<dyn Fn(Remote) + Send + Sync>;

#[derive(Clone)]
pub struct Listener(Arc<Shared>);

struct Shared {
    notify: Notify,
    pending: Arc<AtomicBool>,
    sender: OnceLock<EventLoopSender>,
    /// Set when the program runs elsewhere, in `hangard`: input and sizes go there.
    link: OnceLock<Link>,
    size: Mutex<Size>,
    /// Whether the program may set the clipboard with OSC 52; see [`clipboard_write_default`].
    clipboard_write: AtomicBool,
}

/// Whether programs may write the clipboard (OSC 52), from `terminal.allow_clipboard_write` in
/// `config.json`, read once per process. Off by default: any program in a session, or text
/// it prints such as a file an agent `cat`s, could otherwise replace what the user copied.
pub fn clipboard_write_default() -> bool {
    static ALLOWED: OnceLock<bool> = OnceLock::new();
    *ALLOWED.get_or_init(|| {
        clipboard_write_in(std::fs::read_to_string(crate::config::Config::path()).ok().as_deref())
    })
}

/// The clipboard setting in the text of a `config.json`; off when it is missing or unreadable.
fn clipboard_write_in(config: Option<&str>) -> bool {
    config
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        .and_then(|value| value["terminal"]["allow_clipboard_write"].as_bool())
        .unwrap_or(false)
}

impl Shared {
    fn reply(&self, text: String) {
        if let Some(sender) = self.sender.get() {
            let _ = sender.send(Msg::Input(Cow::Owned(text.into_bytes())));
        }
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let shared = &self.0;
        match event {
            // However much output arrives, the UI thread is woken once until it draws.
            Event::Wakeup => {
                if !shared.pending.swap(true, Ordering::AcqRel) {
                    (shared.notify)(Notice::Redraw);
                }
            }
            Event::PtyWrite(text) => shared.reply(text),
            Event::ColorRequest(index, format) => {
                shared.reply(format(palette::unpack(palette::indexed(index))))
            }
            Event::TextAreaSizeRequest(format) => {
                let size = *shared.size.lock().unwrap_or_else(|e| e.into_inner());
                shared.reply(format(size.into()));
            }
            Event::Title(title) => (shared.notify)(Notice::Title(title)),
            Event::ResetTitle => (shared.notify)(Notice::Title(String::new())),
            Event::ClipboardStore(_, text) => {
                if shared.clipboard_write.load(Ordering::Relaxed) {
                    (shared.notify)(Notice::Copy(text));
                }
            }
            Event::Bell => (shared.notify)(Notice::Bell),
            Event::ChildExit(_) | Event::Exit => (shared.notify)(Notice::Exited),
            // Programs may write the clipboard, never read it.
            Event::ClipboardLoad(..) | Event::CursorBlinkingChange | Event::MouseCursorDirty => {}
        }
    }
}

pub struct Session {
    pub term: Arc<FairMutex<Term<Listener>>>,
    /// Parses what Hangar itself draws; the child's output has its own on the reader thread.
    parser: Mutex<Processor>,
    pending: Arc<AtomicBool>,
    shared: Arc<Shared>,
    /// What the shell said with OSC 7 and OSC 133, for output fed with [`Session::feed`].
    marks: Mutex<super::shell::Marks>,
}

impl Session {
    pub fn new(size: Size, notify: Notify) -> Session {
        let pending = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Shared {
            notify,
            pending: pending.clone(),
            sender: OnceLock::new(),
            link: OnceLock::new(),
            size: Mutex::new(size),
            clipboard_write: AtomicBool::new(clipboard_write_default()),
        });
        let config = Config { scrolling_history: SCROLLBACK_LINES, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, Listener(shared.clone()))));
        let marks = Mutex::new(super::shell::Marks::default());
        Session { term, parser: Mutex::new(Processor::new()), pending, shared, marks }
    }

    /// Lets this session's programs write the clipboard, or stops them, whatever the config
    /// says.
    pub fn allow_clipboard_write(&self, allowed: bool) {
        self.shared.clipboard_write.store(allowed, Ordering::Relaxed);
    }

    /// Starts the child, once, and gives its pid.
    pub fn launch(&self, launch: Launch) -> std::io::Result<i32> {
        let size = *self.shared.size.lock().unwrap_or_else(|e| e.into_inner());
        // A program path is taken as it is into a Windows command line.
        #[cfg(windows)]
        let program = crate::platform::quoted_program(&launch.program);
        #[cfg(not(windows))]
        let program = launch.program;
        let options = Options {
            shell: Some(Shell::new(program, launch.args)),
            working_directory: Some(launch.cwd),
            drain_on_exit: true,
            env: launch.env.into_iter().collect::<HashMap<_, _>>(),
            #[cfg(windows)]
            escape_args: true,
        };
        // ConPTY failing is an assertion in the library, and a panic here would end every agent.
        let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            tty::new(&options, size.into(), 0)
        }));
        let pty = opened.map_err(|_| std::io::Error::other("the terminal could not open"))??;
        #[cfg(unix)]
        let pid = pty.child().id() as i32;
        #[cfg(windows)]
        let pid = pty.child_watcher().pid().map_or(0, |pid| pid.get() as i32);
        let listener = Listener(self.shared.clone());
        let events = EventLoop::new(self.term.clone(), listener, pty, true, false)?;
        let _ = self.shared.sender.set(events.channel());
        events.spawn();
        Ok(pid)
    }

    /// Draws bytes as if the child had written them.
    pub fn show(&self, bytes: &[u8]) {
        self.parser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .advance(&mut *self.term.lock(), bytes);
        (self.shared.notify)(Notice::Redraw);
    }

    /// Draws what a program running elsewhere wrote, from any thread. However much arrives,
    /// the UI is woken once until it draws, as for a child of its own.
    pub fn feed(&self, bytes: &[u8]) {
        let mut parser = self.parser.lock().unwrap_or_else(|e| e.into_inner());
        self.end_sync_if(&mut parser, true);
        let mut from = 0;
        for (end, seq) in super::shell::scan(bytes) {
            let mut term = self.term.lock();
            parser.advance(&mut *term, &bytes[from..end]);
            // Counted from the oldest line kept, so it names the same line as output scrolls.
            let line = (term.grid().history_size() as i64
                + i64::from(term.grid().cursor.point.line.0))
            .max(0) as u64;
            drop(term);
            self.marks.lock().unwrap_or_else(|e| e.into_inner()).record(seq, line);
            from = end;
        }
        parser.advance(&mut *self.term.lock(), &bytes[from..]);
        drop(parser);
        if !self.pending.swap(true, Ordering::AcqRel) {
            (self.shared.notify)(Notice::Redraw);
        }
    }

    /// Draws a synchronized update the program began and never ended, as a reset or a new
    /// size must land after the bytes held so far, not inside them.
    pub fn end_sync(&self) {
        let mut parser = self.parser.lock().unwrap_or_else(|e| e.into_inner());
        if self.end_sync_if(&mut parser, false) {
            self.redraw();
        }
    }

    /// Draws a synchronized update whose time is up; true when one was drawn. Fed output does
    /// this on its own, so it is for a program that went quiet inside an update.
    pub fn expire_sync(&self) -> bool {
        let mut parser = self.parser.lock().unwrap_or_else(|e| e.into_inner());
        let drawn = self.end_sync_if(&mut parser, true);
        if drawn {
            self.redraw();
        }
        drawn
    }

    /// When the synchronized update now being held is drawn anyway, `None` when none is open.
    pub fn sync_deadline(&self) -> Option<std::time::Instant> {
        let parser = self.parser.lock().unwrap_or_else(|e| e.into_inner());
        parser.sync_timeout().sync_timeout()
    }

    /// Ends an open synchronized update, only once its time is up when `expired_only`.
    fn end_sync_if(&self, parser: &mut Processor, expired_only: bool) -> bool {
        let Some(at) = parser.sync_timeout().sync_timeout() else { return false };
        if expired_only && at > std::time::Instant::now() {
            return false;
        }
        parser.stop_sync(&mut *self.term.lock());
        true
    }

    fn redraw(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            (self.shared.notify)(Notice::Redraw);
        }
    }

    /// Hands a notice to the UI as if the terminal had raised it, for what a daemon reports
    /// about a program it runs, such as its exit.
    pub fn notice(&self, notice: Notice) {
        (self.shared.notify)(notice);
    }

    /// Makes this a session whose program runs elsewhere: typing and resizing go to `link`
    /// from now on. It is set once and only on a session that never launched a child. The
    /// program's own terminal answers its queries, so this one's answers are dropped.
    pub fn link(&self, link: Link) -> Result<(), &'static str> {
        if self.shared.sender.get().is_some() {
            return Err("the session already runs a child");
        }
        self.shared.link.set(link).map_err(|_| "the session is already linked")
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        if let Some(link) = self.shared.link.get() {
            return link(Remote::Input(bytes.into().into_owned()));
        }
        if let Some(sender) = self.shared.sender.get() {
            let _ = sender.send(Msg::Input(bytes.into()));
        }
    }

    pub fn resize(&self, size: Size) {
        *self.shared.size.lock().unwrap_or_else(|e| e.into_inner()) = size;
        self.term.lock().resize(size);
        if let Some(link) = self.shared.link.get() {
            return link(Remote::Resize(size));
        }
        if let Some(sender) = self.shared.sender.get() {
            let _ = sender.send(Msg::Resize(size.into()));
        }
    }

    pub fn size(&self) -> Size {
        *self.shared.size.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The shell's folder and its commands, from output fed with [`Session::feed`].
    pub fn shell_marks(&self) -> super::shell::Marks {
        self.marks.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The first and last row, counted from the oldest line kept, of the output of the command
    /// under row `view_line` of the view, when the shell marked its commands.
    pub fn output_at(&self, view_line: usize) -> Option<(u64, u64)> {
        let term = self.term.lock();
        let history = term.grid().history_size() as i64;
        let offset = term.grid().display_offset() as i64;
        let line = (history - offset + view_line as i64).max(0) as u64;
        let cursor = (history + i64::from(term.grid().cursor.point.line.0)).max(0) as u64;
        drop(term);
        self.marks.lock().unwrap_or_else(|e| e.into_inner()).output_at(line, cursor)
    }

    /// The text of rows `first` to `last`, counted from the oldest line kept.
    pub fn rows_text(&self, first: u64, last: u64) -> String {
        let term = self.term.lock();
        text_between(&*term, first as i64, last as i64, true).trim_end().to_string()
    }

    /// Selects whole rows `first` to `last`, counted from the oldest line kept; rows that
    /// scrolled off since are clamped to what is left.
    pub fn select_rows(&self, first: u64, last: u64) {
        use alacritty_terminal::index::{Point, Side};
        use alacritty_terminal::selection::{Selection, SelectionType};
        let mut term = self.term.lock();
        let history = term.grid().history_size() as i64;
        let bottom = term.screen_lines() as i64 - 1;
        let row = |r: u64| Line((r as i64 - history).clamp(-history, bottom) as i32);
        let right = Column(term.columns().saturating_sub(1));
        let mut selection =
            Selection::new(SelectionType::Lines, Point::new(row(first), Column(0)), Side::Left);
        selection.update(Point::new(row(last), right), Side::Right);
        term.selection = Some(selection);
    }

    /// Called as a frame starts, so output that lands while it is drawn asks for another one.
    pub fn frame_started(&self) {
        self.pending.store(false, Ordering::Release);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(sender) = self.shared.sender.get() {
            let _ = sender.send(Msg::Shutdown);
        }
    }
}

/// A distance from the bottom of the history, in rows, as a display offset and the part of a row
/// past it.
pub fn split_position(position: f64, history: usize) -> (usize, f64) {
    let position = position.clamp(0.0, history as f64);
    (position.floor() as usize, position.fract())
}

/// The whole rows in `rest` plus `lines`, and what is left over. Turning around drops the rest,
/// or the first movement back would do nothing.
pub fn whole_rows(rest: f64, lines: f64) -> (f64, f64) {
    let total = if rest * lines < 0.0 { lines } else { rest + lines };
    (total.trunc(), total.fract())
}

/// The text of rows `first` to `last`, counted from the oldest line kept. A line the terminal
/// wrapped reads as one, and blanks at the end of a line are dropped.
pub fn text_between<T>(term: &Term<T>, first: i64, last: i64, last_whole: bool) -> String {
    let history = term.grid().history_size() as i64;
    let total = history + term.screen_lines() as i64;
    let end = if last_whole { last + 1 } else { last }.clamp(0, total);
    let mut out = String::new();
    for row in first.max(0)..end {
        let line = &term.grid()[Line((row - history) as i32)];
        let mut text = String::new();
        let mut wrapped = false;
        for col in 0..term.columns() {
            let cell = &line[Column(col)];
            wrapped = cell.flags.contains(Flags::WRAPLINE);
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            text.push(if cell.c == '\t' { ' ' } else { cell.c });
            text.extend(cell.zerowidth().into_iter().flatten());
        }
        if wrapped {
            out.push_str(&text);
        } else {
            out.push_str(text.trim_end());
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::time::{Duration, Instant};

    const SIZE: Size = Size { cols: 20, rows: 4, cell_w: 8, cell_h: 16 };

    fn read(session: &Session, first: i64, last: i64, whole: bool) -> String {
        text_between(&session.term.lock(), first, last, whole)
    }

    #[test]
    fn shell_marks_are_recorded_on_the_line_the_cursor_was_on() {
        let session = Session::new(SIZE, Box::new(|_| ()));
        let command = |exit: u8| {
            let mut out = b"\x1b]133;A\x07$ ls\r\n\x1b]133;C\x07a\r\nb\r\n".to_vec();
            out.extend(format!("\x1b]133;D;{exit}\x07").as_bytes());
            out
        };
        session.feed(&command(0));
        session.feed(&command(1));
        session.feed(b"\x1b]7;file:///home/k/x\x07$ ");
        let marks = session.shell_marks();
        let found: Vec<_> = marks.commands.iter().map(|c| (c.prompt, c.exit)).collect();
        assert_eq!(found, [(0, Some(0)), (3, Some(1))], "the second prompt three lines down");
        assert_eq!(marks.cwd.as_deref(), Some("/home/k/x"));
        assert_eq!(read(&session, 3, 3, true), "$ ls\n", "the line it names holds the prompt");
    }

    #[test]
    fn the_output_under_a_row_is_read_and_selected_whole() {
        // Tall enough that nothing scrolls into the history.
        let size = Size { rows: 10, ..SIZE };
        let session = Session::new(size, Box::new(|_| ()));
        session.feed(b"\x1b]133;A\x07$ ls\r\n\x1b]133;C\x07a\r\nb\r\n\x1b]133;D;0\x07");
        session.feed(b"\x1b]133;A\x07$ false\r\n\x1b]133;C\x07\x1b]133;D;1\x07\x1b]133;A\x07$ ");
        let output = session.output_at(0).expect("the prompt row of `ls`");
        assert_eq!(output, (1, 2));
        assert_eq!(session.output_at(2), Some((1, 2)), "its last row");
        assert_eq!(session.output_at(3), None, "`false` printed nothing");
        assert_eq!(session.rows_text(1, 2), "a\nb");
        session.select_rows(1, 2);
        let selected = session.term.lock().selection_to_string().unwrap_or_default();
        assert_eq!(selected.trim_end(), "a\nb");
    }

    /// The copies a session raised for `bytes`, with clipboard writes `allowed` or not.
    fn copies(allowed: bool, bytes: &[u8]) -> Vec<String> {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let noticed = heard.clone();
        let session = Session::new(
            SIZE,
            Box::new(move |notice| {
                if let Notice::Copy(text) = notice {
                    noticed.lock().unwrap().push(text);
                }
            }),
        );
        session.allow_clipboard_write(allowed);
        session.feed(bytes);
        heard.lock().unwrap().clone()
    }

    #[test]
    fn a_panic_while_a_lock_is_held_does_not_take_the_session_down() {
        let session = Arc::new(Session::new(SIZE, Box::new(|_| ())));
        let holder = session.clone();
        let _ = std::thread::spawn(move || {
            let _size = holder.shared.size.lock();
            let _parser = holder.parser.lock();
            panic!("a reader thread dies holding the locks");
        })
        .join();
        assert!(session.shared.size.is_poisoned() && session.parser.is_poisoned());
        assert_eq!(session.size(), SIZE);
        session.resize(Size { cols: 30, ..SIZE });
        assert_eq!(session.size().cols, 30);
        session.show(b"still drawn");
        assert_eq!(read(&session, 0, 0, true), "still drawn\n");
    }

    #[test]
    fn a_program_writes_the_clipboard_only_when_allowed() {
        // OSC 52 with "hi" in base64.
        let osc52 = b"\x1b]52;c;aGk=\x07";
        assert!(copies(false, osc52).is_empty(), "ignored unless allowed");
        assert_eq!(copies(true, osc52), ["hi"]);
    }

    #[test]
    fn the_clipboard_setting_is_read_from_the_config_and_off_without_it() {
        assert!(!clipboard_write_in(None), "no config");
        assert!(!clipboard_write_in(Some("not json")));
        assert!(!clipboard_write_in(Some(r#"{"terminal": {}}"#)));
        assert!(clipboard_write_in(Some(r#"{"terminal": {"allow_clipboard_write": true}}"#)));
    }

    #[test]
    fn text_is_shown_without_a_child_and_rows_count_from_the_oldest() {
        let session = Session::new(SIZE, Box::new(|_| ()));
        session.show(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
        assert_eq!(read(&session, 0, 1, true), "one\ntwo\n");
        assert_eq!(read(&session, 4, 5, false), "five\n");
        assert_eq!(read(&session, -3, 99, true), "one\ntwo\nthree\nfour\nfive\n");
    }

    #[test]
    fn a_wrapped_line_reads_as_one() {
        let session = Session::new(SIZE, Box::new(|_| ()));
        session.show(b"aaaaaaaaaabbbbbbbbbbcc\r\n\xe6\x97\xa5x");
        assert_eq!(read(&session, 0, 1, true), "aaaaaaaaaabbbbbbbbbbcc\n");
        assert_eq!(read(&session, 2, 2, true), "日x\n");
    }

    #[test]
    fn a_position_is_an_offset_and_part_of_a_row_inside_the_history() {
        assert_eq!(split_position(0.25, 10), (0, 0.25));
        assert_eq!(split_position(3.5, 10), (3, 0.5));
        assert_eq!(split_position(-2.0, 10), (0, 0.0));
        assert_eq!(split_position(10.75, 10), (10, 0.0));
        assert_eq!(split_position(0.5, 0), (0, 0.0));
    }

    #[test]
    fn part_rows_add_up_until_the_scroll_turns_around() {
        assert_eq!(whole_rows(0.5, 0.25), (0.0, 0.75));
        assert_eq!(whole_rows(0.75, 0.5), (1.0, 0.25));
        assert_eq!(whole_rows(0.75, -1.0), (-1.0, 0.0));
        assert_eq!(whole_rows(-0.75, 0.25), (0.0, 0.25));
        assert_eq!(whole_rows(0.0, -3.0), (-3.0, 0.0));
    }

    #[test]
    fn a_linked_session_sends_its_input_and_size_to_the_link() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let seen = sent.clone();
        let session = Session::new(SIZE, Box::new(|_| ()));
        let link: Link = Box::new(move |remote| seen.lock().unwrap().push(remote));
        session.link(link).unwrap();
        assert!(session.link(Box::new(|_| ())).is_err(), "a session is linked once");
        session.write(&b"hi!"[..]);
        let bigger = Size { cols: 30, ..SIZE };
        session.resize(bigger);
        assert_eq!(session.size(), bigger);
        assert_eq!(
            *sent.lock().unwrap(),
            vec![Remote::Input(b"hi!".to_vec()), Remote::Resize(bigger)]
        );
    }

    #[test]
    fn fed_output_is_drawn_and_wakes_the_ui_once_until_it_draws() {
        let redraws = Arc::new(Mutex::new(0));
        let counted = redraws.clone();
        let notify: Notify = Box::new(move |notice| {
            if matches!(notice, Notice::Redraw) {
                *counted.lock().unwrap() += 1;
            }
        });
        let session = Session::new(SIZE, notify);
        session.feed(b"one\r\n");
        session.feed(b"two");
        assert_eq!(*redraws.lock().unwrap(), 1);
        session.frame_started();
        session.feed(b"!");
        assert_eq!(*redraws.lock().unwrap(), 2);
        assert_eq!(read(&session, 0, 1, true), "one\ntwo!\n");
    }

    /// Begins a synchronized update, as Claude Code does around every frame.
    const BEGIN_SYNC: &[u8] = b"\x1b[?2026h";

    #[test]
    fn an_open_synchronized_update_is_drawn_when_ended_on_demand() {
        let session = Session::new(SIZE, Box::new(|_| ()));
        session.feed(&[BEGIN_SYNC, b"A"].concat());
        assert_eq!(read(&session, 0, 0, true), "\n", "held until the update ends");
        session.end_sync();
        assert_eq!(read(&session, 0, 0, true), "A\n");
        session.end_sync();
        assert_eq!(read(&session, 0, 0, true), "A\n", "ending nothing changes nothing");
    }

    #[test]
    fn an_open_synchronized_update_is_drawn_once_its_time_is_up() {
        let redraws = Arc::new(Mutex::new(0));
        let counted = redraws.clone();
        let notify: Notify = Box::new(move |notice| {
            if matches!(notice, Notice::Redraw) {
                *counted.lock().unwrap() += 1;
            }
        });
        let session = Session::new(SIZE, notify);
        session.feed(&[BEGIN_SYNC, b"A"].concat());
        assert!(session.sync_deadline().is_some());
        assert!(!session.expire_sync(), "too early");
        assert_eq!(read(&session, 0, 0, true), "\n");
        session.frame_started();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(session.expire_sync());
        assert_eq!(read(&session, 0, 0, true), "A\n");
        assert_eq!(*redraws.lock().unwrap(), 2, "the drawn update asks for a frame");
        assert!(session.sync_deadline().is_none());
        assert!(!session.expire_sync(), "nothing left to draw");
    }

    #[test]
    fn output_that_arrives_after_an_update_outlived_its_time_draws_it_first() {
        let session = Session::new(SIZE, Box::new(|_| ()));
        session.feed(&[BEGIN_SYNC, b"A"].concat());
        std::thread::sleep(std::time::Duration::from_millis(200));
        session.feed(b"B");
        assert_eq!(read(&session, 0, 0, true), "AB\n");
    }

    #[cfg(unix)]
    #[test]
    fn the_child_gets_its_environment_folder_and_input() {
        let exited = Arc::new(AtomicBool::new(false));
        let seen = exited.clone();
        let notify = Box::new(move |notice| {
            if matches!(notice, Notice::Exited) {
                seen.store(true, Ordering::Release);
            }
        });
        let size = Size { cols: 80, ..SIZE };
        let session = Session::new(size, notify);
        let pid = session
            .launch(Launch {
                program: "/bin/sh".into(),
                args: vec!["-c".into(), "echo $HANGAR_PANE_ID; pwd; read x; echo got $x".into()],
                cwd: "/tmp".into(),
                env: vec![("HANGAR_PANE_ID".into(), "p 1".into())],
            })
            .unwrap();
        assert!(pid > 0);
        session.write(&b"hi\r"[..]);
        let until = Instant::now() + Duration::from_secs(10);
        while !exited.load(Ordering::Acquire) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        let text = read(&session, 0, 99, true);
        // sh prints the real folder, which on macOS is /private/tmp.
        let folder = std::fs::canonicalize("/tmp").unwrap();
        let expected = format!("p 1\n{}\n", folder.display());
        assert!(text.contains(&expected) && text.contains("got hi"), "{text:?}");
    }
}
