//! A child process on a pseudoterminal and the grid it writes to. `alacritty_terminal` reads the
//! PTY and parses on its own thread, through a Unix PTY or ConPTY, so nothing here blocks the UI.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, Options, Shell};

use crate::palette;

pub const SCROLLBACK_LINES: usize = 5_000;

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

type Notify = Box<dyn Fn(Notice) + Send + Sync>;

#[derive(Clone)]
pub struct Listener(Arc<Shared>);

struct Shared {
    notify: Notify,
    pending: Arc<AtomicBool>,
    sender: OnceLock<EventLoopSender>,
    size: Mutex<Size>,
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
                let size = *shared.size.lock().unwrap();
                shared.reply(format(size.into()));
            }
            Event::Title(title) => (shared.notify)(Notice::Title(title)),
            Event::ResetTitle => (shared.notify)(Notice::Title(String::new())),
            Event::ClipboardStore(_, text) => (shared.notify)(Notice::Copy(text)),
            Event::Bell => (shared.notify)(Notice::Bell),
            Event::ChildExit(_) | Event::Exit => (shared.notify)(Notice::Exited),
            // Programs may write the clipboard, never read it.
            Event::ClipboardLoad(..) | Event::CursorBlinkingChange | Event::MouseCursorDirty => {}
        }
    }
}

pub struct Session {
    pub term: Arc<FairMutex<Term<Listener>>>,
    pending: Arc<AtomicBool>,
    shared: Arc<Shared>,
    sender: EventLoopSender,
}

impl Session {
    pub fn spawn(
        program: String,
        args: Vec<String>,
        cwd: Option<PathBuf>,
        size: Size,
        notify: Notify,
    ) -> std::io::Result<Session> {
        let pending = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Shared {
            notify,
            pending: pending.clone(),
            sender: OnceLock::new(),
            size: Mutex::new(size),
        });
        let listener = Listener(shared.clone());
        let config = Config { scrolling_history: SCROLLBACK_LINES, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let env = HashMap::from([
            ("TERM".to_string(), "xterm-256color".to_string()),
            ("COLORTERM".to_string(), "truecolor".to_string()),
        ]);
        let options = Options {
            shell: Some(Shell::new(program, args)),
            working_directory: cwd,
            drain_on_exit: true,
            env,
            #[cfg(windows)]
            escape_args: true,
        };
        let pty = tty::new(&options, size.into(), 0)?;
        let events = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let sender = events.channel();
        let _ = shared.sender.set(sender.clone());
        events.spawn();
        Ok(Session { term, pending, shared, sender })
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let _ = self.sender.send(Msg::Input(bytes.into()));
    }

    pub fn resize(&self, size: Size) {
        *self.shared.size.lock().unwrap() = size;
        self.term.lock().resize(size);
        let _ = self.sender.send(Msg::Resize(size.into()));
    }

    /// Called as a frame starts, so output that lands while it is drawn asks for another one.
    pub fn frame_started(&self) {
        self.pending.store(false, Ordering::Release);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}
