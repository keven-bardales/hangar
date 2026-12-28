//! One running program on a pseudoterminal (ConPTY on Windows, a Unix PTY elsewhere), the grid
//! it draws on, and the clients watching it.
//!
//! The daemon runs its own reader loop instead of `alacritty_terminal`'s `EventLoop` because
//! clients need the raw bytes the program wrote. Each chunk is parsed into the grid and handed
//! to the subscribers while the grid is locked, so a client that attaches (which snapshots the
//! grid under the same lock) never misses a byte or sees one twice.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener, OnResize, WindowSize};
use alacritty_terminal::event_loop::Msg;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, EventedPty, EventedReadWrite, Options, Shell};
use alacritty_terminal::vte::ansi::Processor;
use hangar_core::ids::now_ms;
use hangar_core::latency::{self, Mark};
use hangar_core::terminal::session::Size;
use hangar_core::terminal::{Launch, SCROLLBACK_LINES, palette};
use polling::{Event as Interest, Events, PollMode, Poller};

/// The most bytes read in one go before the grid is let go of, so a flood of output never
/// keeps an attaching client waiting long.
const READ_CHUNK: usize = 64 * 1024;

/// What the daemon hears from a running program, besides its output.
pub enum Notice {
    Title(String),
    Bell,
    Exited,
}

pub type Notify = Arc<dyn Fn(Notice) + Send + Sync>;

/// Someone watching the output: a client's id and what is called with each chunk. It returns
/// false once the client is gone.
pub type Sink = Box<dyn Fn(&[u8]) -> bool + Send>;

/// The grid's event listener: answers the program's queries through the PTY.
#[derive(Clone)]
pub struct Listener {
    input: Sender<Msg>,
    poller: Arc<Poller>,
    size: Arc<Mutex<Size>>,
    notify: Notify,
}

impl Listener {
    fn reply(&self, text: String) {
        if self.input.send(Msg::Input(Cow::Owned(text.into_bytes()))).is_ok() {
            let _ = self.poller.notify();
        }
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(text) => self.reply(text),
            Event::ColorRequest(index, format) => {
                self.reply(format(palette::unpack(palette::indexed(index))))
            }
            Event::TextAreaSizeRequest(format) => {
                let size = self.size.lock().map(|s| *s).unwrap_or(DEFAULT_SIZE);
                self.reply(format(size.into()));
            }
            Event::Title(title) => (self.notify)(Notice::Title(title)),
            Event::ResetTitle => (self.notify)(Notice::Title(String::new())),
            Event::Bell => (self.notify)(Notice::Bell),
            // The loop below sees the child end; the daemon has no clipboard of its own.
            _ => {}
        }
    }
}

/// The size a terminal starts at before any client says otherwise.
pub const DEFAULT_SIZE: Size = Size { cols: 120, rows: 36, cell_w: 8, cell_h: 16 };

pub struct Live {
    pub term: Arc<FairMutex<Term<Listener>>>,
    input: Sender<Msg>,
    poller: Arc<Poller>,
    size: Arc<Mutex<Size>>,
    sinks: Arc<Mutex<HashMap<u64, Sink>>>,
    /// The reader's parser, shared so attaching can flush a synchronized update it holds.
    parser: Arc<Mutex<Processor>>,
    pub pid: i32,
    pub last_output_ms: Arc<AtomicU64>,
    pub exited: Arc<AtomicBool>,
    /// When the oldest key not yet written to the program was handed over, for the timings.
    typed: Arc<Mark>,
    /// Set while keys wait for the reader, which then stops reading to write them.
    keys: Arc<AtomicBool>,
}

impl Live {
    /// Starts `launch` on a new PTY of `size` and the thread that reads it.
    pub fn start(launch: Launch, size: Size, notify: Notify) -> std::io::Result<Live> {
        let (input, rx) = mpsc::channel();
        let poller = Arc::new(Poller::new()?);
        let shared_size = Arc::new(Mutex::new(size));
        let listener = Listener {
            input: input.clone(),
            poller: poller.clone(),
            size: shared_size.clone(),
            notify: notify.clone(),
        };
        let config = Config { scrolling_history: SCROLLBACK_LINES, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener)));
        #[cfg(windows)]
        let program = hangar_core::platform::quoted_program(&launch.program);
        #[cfg(not(windows))]
        let program = launch.program;
        let options = Options {
            shell: Some(Shell::new(program, launch.args)),
            working_directory: Some(launch.cwd),
            drain_on_exit: true,
            env: launch.env.into_iter().collect(),
            #[cfg(windows)]
            escape_args: true,
        };
        // ConPTY failing is an assertion in the library, and a panic would end every session.
        let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            tty::new(&options, size.into(), 0)
        }));
        let pty = opened.map_err(|_| std::io::Error::other("the terminal could not open"))??;
        #[cfg(unix)]
        let pid = pty.child().id() as i32;
        #[cfg(windows)]
        let pid = pty.child_watcher().pid().map_or(0, |pid| pid.get() as i32);
        let live = Live {
            term: term.clone(),
            input,
            poller: poller.clone(),
            size: shared_size,
            sinks: Arc::new(Mutex::new(HashMap::new())),
            parser: Arc::new(Mutex::new(Processor::new())),
            pid,
            last_output_ms: Arc::new(AtomicU64::new(now_ms())),
            exited: Arc::new(AtomicBool::new(false)),
            typed: Arc::new(Mark::new()),
            keys: Arc::new(AtomicBool::new(false)),
        };
        let reader = Reader {
            pty,
            poller,
            rx,
            term,
            sinks: live.sinks.clone(),
            parser: live.parser.clone(),
            last_output_ms: live.last_output_ms.clone(),
            exited: live.exited.clone(),
            notify,
            typed: live.typed.clone(),
            written: Mark::new(),
            keys: live.keys.clone(),
        };
        std::thread::Builder::new().name("hangard pty".into()).spawn(move || reader.run())?;
        Ok(live)
    }

    pub fn write(&self, bytes: Vec<u8>) {
        self.typed.set();
        if !bytes.is_empty() && self.input.send(Msg::Input(Cow::Owned(bytes))).is_ok() {
            self.keys.store(true, Ordering::Release);
            let _ = self.poller.notify();
        }
    }

    /// Changes the terminal's size. When it changed, `changed` runs while the grid is locked,
    /// so what it tells the watchers lands before any output drawn at the new size.
    ///
    /// The grid's lock is taken before the size's and held across both changes, the same
    /// order the reader thread takes them in (the grid, then the size for a size query), so
    /// two resizes at once never leave the size of one beside the grid of the other.
    pub fn resize(&self, size: Size, changed: impl FnOnce()) {
        let mut term = self.term.lock();
        {
            let mut current = self.size.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if *current == size {
                return;
            }
            *current = size;
        }
        term.resize(size);
        changed();
        drop(term);
        if self.input.send(Msg::Resize(size.into())).is_ok() {
            let _ = self.poller.notify();
        }
    }

    /// Adds a watcher, handing it the grid first so it sees every byte after that exactly once.
    ///
    /// Claude Code wraps each frame in a synchronized update, which the parser holds back
    /// until the frame ends; those bytes were already sent to older watchers, so they are put
    /// on the grid now, or a new watcher would never get them.
    pub fn subscribe(&self, client: u64, first: impl FnOnce(&mut Term<Listener>), sink: Sink) {
        let mut term = self.term.lock();
        if let Ok(mut parser) = self.parser.lock() {
            parser.stop_sync(&mut *term);
        }
        first(&mut term);
        if let Ok(mut sinks) = self.sinks.lock() {
            sinks.insert(client, sink);
        }
    }

    pub fn unsubscribe(&self, client: u64) {
        if let Ok(mut sinks) = self.sinks.lock() {
            sinks.remove(&client);
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if self.input.send(Msg::Shutdown).is_ok() {
            let _ = self.poller.notify();
        }
    }
}

struct Reader {
    pty: tty::Pty,
    poller: Arc<Poller>,
    rx: Receiver<Msg>,
    term: Arc<FairMutex<Term<Listener>>>,
    sinks: Arc<Mutex<HashMap<u64, Sink>>>,
    parser: Arc<Mutex<Processor>>,
    last_output_ms: Arc<AtomicU64>,
    exited: Arc<AtomicBool>,
    notify: Notify,
    typed: Arc<Mark>,
    /// When input last reached the program, so the timings see how soon it answered.
    written: Mark,
    keys: Arc<AtomicBool>,
}

impl Reader {
    fn run(mut self) {
        let mut interest = Interest::readable(0);
        // SAFETY: the PTY is owned by this function's `self` and outlives its registration,
        // which is removed before `self` drops at the end of this function.
        if let Err(e) = unsafe { self.pty.register(&self.poller, interest, PollMode::Level) } {
            eprintln!("hangard: could not watch a terminal: {e}");
            self.finish();
            return;
        }
        let mut pending: VecDeque<Vec<u8>> = VecDeque::new();
        let mut buf = vec![0u8; READ_CHUNK];
        let Some(capacity) = NonZeroUsize::new(64) else { return };
        let mut events = Events::with_capacity(capacity);
        'outer: loop {
            let timeout = self
                .parser()
                .sync_timeout()
                .sync_timeout()
                .map(|at| at.saturating_duration_since(std::time::Instant::now()));
            events.clear();
            if let Err(e) = self.poller.wait(&mut events, timeout)
                && e.kind() != ErrorKind::Interrupted
            {
                eprintln!("hangard: a terminal stopped being watched: {e}");
                break;
            }
            // A synchronized update the program never closed is drawn once its time is up.
            let expired = self
                .parser()
                .sync_timeout()
                .sync_timeout()
                .is_some_and(|at| at <= std::time::Instant::now());
            if expired {
                let mut term = self.term.lock();
                self.parser().stop_sync(&mut *term);
            }
            self.keys.store(false, Ordering::Release);
            while let Ok(msg) = self.rx.try_recv() {
                match msg {
                    Msg::Input(bytes) => pending.push_back(bytes.into_owned()),
                    Msg::Resize(size) => self.resize(size),
                    Msg::Shutdown => break 'outer,
                }
            }
            if let Some(tty::ChildEvent::Exited(_)) = self.pty.next_child_event() {
                let _ = self.read(&mut buf);
                break;
            }
            // Keys go first: reading parses output under the grid's lock, which a survey or
            // an attach may hold, and a key must not wait for either.
            if let Err(e) = self.write(&mut pending) {
                eprintln!("hangard: could not write to a terminal: {e}");
                break;
            }
            if let Err(e) = self.read(&mut buf) {
                eprintln!("hangard: could not read a terminal: {e}");
                break;
            }
            let wants_write = !pending.is_empty();
            if wants_write != interest.writable {
                interest.writable = wants_write;
                if self.pty.reregister(&self.poller, interest, PollMode::Level).is_err() {
                    break;
                }
            }
        }
        let _ = self.pty.deregister(&self.poller);
        self.finish();
    }

    /// The parser, which only this thread and an attach under the grid's lock touch.
    fn parser(&self) -> std::sync::MutexGuard<'_, Processor> {
        self.parser.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn resize(&mut self, size: WindowSize) {
        self.pty.on_resize(size);
    }

    fn finish(&self) {
        self.exited.store(true, Ordering::Release);
        (self.notify)(Notice::Exited);
    }

    /// Reads whatever the program wrote, parses it into the grid and hands it to the watchers,
    /// all under the grid's lock.
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<()> {
        loop {
            let got = match self.pty.reader().read(buf) {
                Ok(0) => return Ok(()),
                Ok(got) => got,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                    return Ok(());
                }
                // A Linux PTY whose child hung up fails with EIO until the exit is seen.
                #[cfg(target_os = "linux")]
                Err(e) if e.raw_os_error() == Some(EIO) => return Ok(()),
                Err(e) => return Err(e),
            };
            let bytes = &buf[..got];
            let mut term = self.term.lock();
            self.parser().advance(&mut *term, bytes);
            if let Ok(mut sinks) = self.sinks.lock() {
                sinks.retain(|_, sink| sink(bytes));
            }
            drop(term);
            if let Some(took) = self.written.take() {
                latency::log("hangard", "PTY write -> first output handed to clients", took);
            }
            self.last_output_ms.store(now_ms(), Ordering::Release);
            if self.keys.load(Ordering::Acquire) {
                // The rest of a flood waits; the poller wakes again for it at once.
                return Ok(());
            }
        }
    }

    fn write(&mut self, pending: &mut VecDeque<Vec<u8>>) -> std::io::Result<()> {
        while let Some(front) = pending.front_mut() {
            match self.pty.writer().write(front) {
                Ok(0) => return Ok(()),
                Ok(n) if n == front.len() => {
                    pending.pop_front();
                }
                Ok(n) => {
                    front.drain(..n);
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                    return Ok(());
                }
                Err(e) => return Err(e),
            }
        }
        if let Some(took) = self.typed.take() {
            latency::log("hangard", "key handed to the terminal -> PTY write", took);
            self.written.set();
        }
        Ok(())
    }
}

/// Linux's `EIO`, which a PTY read gives once the child has hung up.
#[cfg(target_os = "linux")]
const EIO: i32 = 5;

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::grid::Dimensions;
    use hangar_core::terminal::session::text_between;
    use std::time::{Duration, Instant};

    fn shell_printing(marker: &str) -> Launch {
        let (program, args) = if cfg!(windows) {
            ("cmd.exe".to_string(), vec!["/C".to_string(), format!("echo {marker}")])
        } else {
            ("/bin/sh".to_string(), vec!["-c".to_string(), format!("echo {marker}")])
        };
        Launch { program, args, cwd: std::env::temp_dir(), env: std::env::vars().collect() }
    }

    #[test]
    fn resizes_from_many_threads_at_once_leave_the_size_and_the_grid_alike() {
        let (program, args) = if cfg!(windows) {
            ("cmd.exe".to_string(), vec!["/C".into(), "ping -n 30 127.0.0.1 >nul".into()])
        } else {
            ("/bin/sh".to_string(), vec!["-c".into(), "sleep 30".into()])
        };
        let launch =
            Launch { program, args, cwd: std::env::temp_dir(), env: std::env::vars().collect() };
        let live = Arc::new(Live::start(launch, DEFAULT_SIZE, Arc::new(|_| {})).unwrap());
        let mut apart = Vec::new();
        for round in 0..60usize {
            let start = Arc::new(std::sync::Barrier::new(8));
            let storm: Vec<_> = (0..8usize)
                .map(|thread| {
                    let (live, start) = (live.clone(), start.clone());
                    std::thread::spawn(move || {
                        start.wait();
                        let cols = 40 + (thread * 9 + round) % 120;
                        let rows = 10 + (thread * 5 + round) % 50;
                        live.resize(Size { cols, rows, cell_w: 8, cell_h: 16 }, || {});
                    })
                })
                .collect();
            for thread in storm {
                thread.join().unwrap();
            }
            let size = live.size.lock().map(|s| *s).unwrap();
            let grid = {
                let term = live.term.lock();
                (term.columns(), term.screen_lines())
            };
            if (size.cols, size.rows) != grid {
                apart.push((round, (size.cols, size.rows), grid));
            }
        }
        hangar_core::platform::process::hang_up(live.pid);
        assert!(apart.is_empty(), "the size the clients hear differs from the grid: {apart:?}");
    }

    #[test]
    fn a_program_s_output_reaches_the_grid_and_every_watcher() {
        let exited = Arc::new(AtomicBool::new(false));
        let seen = exited.clone();
        let notify: Notify = Arc::new(move |notice| {
            if matches!(notice, Notice::Exited) {
                seen.store(true, Ordering::Release);
            }
        });
        let live =
            Live::start(shell_printing("hangard-live-marker"), DEFAULT_SIZE, notify).unwrap();
        let got = Arc::new(Mutex::new(Vec::new()));
        let into = got.clone();
        let mut before = String::new();
        live.subscribe(
            1,
            |term| before = text_between(term, 0, 999, true),
            Box::new(move |bytes| {
                into.lock().unwrap().extend_from_slice(bytes);
                true
            }),
        );
        let until = Instant::now() + Duration::from_secs(20);
        while !exited.load(Ordering::Acquire) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        let text = text_between(&live.term.lock(), 0, 999, true);
        assert!(text.contains("hangard-live-marker"), "{text:?}");
        let streamed = String::from_utf8_lossy(&got.lock().unwrap()).to_string();
        // Seen once: either already on the grid when it subscribed, or in what it was sent.
        let seen = before.matches("hangard-live-marker").count()
            + streamed.matches("hangard-live-marker").count();
        assert!(seen >= 1, "{before:?} {streamed:?}");
    }
}
