//! The browser view's worker: finds the browser a session's tools started (the daemon looks in
//! the session's process tree), lists its tabs and streams the shown one's screencast to the
//! window, a JPEG at most every [`FRAME_GAP`]. It runs only while a pane shows the view: the
//! window's subscription ends with the view, the thread notices within [`READ_EVERY`], stops
//! the screencast and closes its socket. It never starts, closes or navigates a browser.
//! See `docs/browser-view.md`.

pub mod cdp;

use hangar_proto::BrowserInfo;
use iced::futures::SinkExt;
use iced::futures::channel::mpsc;
use iced::widget::image::Handle;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant};

use crate::link::DaemonLink;

/// The shortest time between two frames: Chrome sends the next one only after the window
/// acknowledged the last, so this caps the stream at ten frames a second.
pub const FRAME_GAP: Duration = Duration::from_millis(100);
/// The largest frame asked for; the panel scales it down to fit.
pub const FRAME_MAX: (u32, u32) = (1280, 800);
/// How often the worker looks for a browser while the session has none with a port.
pub const LOOK_EVERY: Duration = Duration::from_secs(3);
/// How often the tab list, with each tab's title and address, is read again.
pub const PAGES_EVERY: Duration = Duration::from_secs(2);
/// How long a read on the page's socket waits, which is how soon a closed view is noticed.
pub const READ_EVERY: Duration = Duration::from_millis(200);
/// How long the daemon gets to say where the session's browser is.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

/// Where the view stands, for its empty state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Looking,
    /// The daemon could not look: the session sleeps, or is unknown, or the daemon is older.
    Unavailable(String),
    /// The session's tools started no browser.
    NoBrowser,
    /// A browser runs but opened no DevTools port, so it cannot be watched.
    NoPort {
        program: String,
    },
    /// The browser has no tab open.
    NoPages,
    Watching,
}

/// What the worker tells the window.
#[derive(Clone, Debug)]
pub enum Event {
    Ready(Requests),
    Status(Status),
    /// The browser's tabs and the one shown.
    Pages {
        pages: Vec<cdp::Page>,
        showing: Option<String>,
    },
    /// A new picture of the shown tab.
    Frame {
        page: String,
        image: Handle,
    },
}

/// What the window asks of the worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Watch this tab instead.
    Show(String),
    /// Bring the real browser window forward, with the shown tab in front.
    Front,
}

/// The window's end of a worker's request channel.
#[derive(Clone, Debug)]
pub struct Requests(std_mpsc::Sender<Request>);

impl Requests {
    pub fn send(&self, request: Request) {
        let _ = self.0.send(request);
    }

    #[cfg(test)]
    pub fn detached() -> (Requests, std_mpsc::Receiver<Request>) {
        let (tx, rx) = std_mpsc::channel();
        (Requests(tx), rx)
    }
}

/// Where the worker's events go, and whether anyone still listens.
pub trait Sink {
    fn send(&mut self, event: Event) -> bool;
    fn closed(&self) -> bool;
}

/// Sends each status once, until another one replaces it.
#[derive(Default)]
struct Teller {
    told: Option<Status>,
}

impl Teller {
    fn tell(&mut self, sink: &mut impl Sink, status: Status) -> bool {
        if self.told.as_ref() == Some(&status) {
            return true;
        }
        self.told = Some(status.clone());
        sink.send(Event::Status(status))
    }
}

struct IcedSink {
    session: String,
    out: mpsc::Sender<(String, Event)>,
}

impl Sink for IcedSink {
    fn send(&mut self, event: Event) -> bool {
        let item = (self.session.clone(), event);
        iced::futures::executor::block_on(self.out.send(item)).is_ok()
    }
    fn closed(&self) -> bool {
        self.out.is_closed()
    }
}

/// A subscription's key: one worker per session shown, whatever link asks the daemon.
#[derive(Clone)]
pub struct Watch {
    pub session: String,
    pub link: Arc<dyn DaemonLink>,
}

impl Hash for Watch {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "browser".hash(state);
        self.session.hash(state);
    }
}

/// The subscription's stream for `watch`, which runs its thread until the window lets it go.
pub fn stream(watch: &Watch) -> impl iced::futures::Stream<Item = (String, Event)> + use<> {
    let watch = watch.clone();
    iced::stream::channel(4, async move |out| {
        let session = watch.session.clone();
        let spawned =
            std::thread::Builder::new().name("hangar-next browser".into()).spawn(move || {
                let link = watch.link.clone();
                let id = watch.session.clone();
                let find = move || match link.browsers(&id).recv_timeout(ANSWER_WITHIN) {
                    Ok(reply) => reply,
                    Err(_) => Err("el daemon no contestó; puede ser una versión anterior".into()),
                };
                run(find, IcedSink { session, out });
            });
        if let Err(e) = spawned {
            eprintln!("hangar-next: could not start the browser thread: {e}");
        }
        std::future::pending::<()>().await;
    })
}

/// The browser to watch among those found: the first with a port.
pub fn pick(browsers: &[BrowserInfo]) -> Result<u16, Status> {
    if let Some(port) = browsers.iter().find_map(|b| b.port) {
        return Ok(port);
    }
    match browsers.first() {
        Some(b) => Err(Status::NoPort { program: b.program.clone() }),
        None => Err(Status::NoBrowser),
    }
}

/// The tab to show: the one asked for while it is open, else the first.
pub fn choose<'a>(pages: &'a [cdp::Page], wanted: Option<&str>) -> Option<&'a cdp::Page> {
    wanted.and_then(|w| pages.iter().find(|p| p.id == w)).or_else(|| pages.first())
}

/// Waits `time` while answering requests, false when the window let the view go.
fn wait(
    time: Duration,
    sink: &impl Sink,
    requests: &std_mpsc::Receiver<Request>,
    wanted: &mut Option<String>,
) -> bool {
    let until = Instant::now() + time;
    while Instant::now() < until {
        if sink.closed() {
            return false;
        }
        if let Ok(Request::Show(id)) = requests.recv_timeout(READ_EVERY) {
            *wanted = Some(id);
        }
    }
    !sink.closed()
}

/// The worker's whole life: look for the browser, watch it, look again when it goes.
pub fn run(find: impl Fn() -> Result<Vec<BrowserInfo>, String>, mut sink: impl Sink) {
    let (tx, requests) = std_mpsc::channel();
    if !sink.send(Event::Ready(Requests(tx))) {
        return;
    }
    let mut wanted: Option<String> = None;
    let mut teller = Teller::default();
    loop {
        let found = find().map_err(Status::Unavailable).and_then(|list| pick(&list));
        let port = match found {
            Ok(port) => port,
            Err(status) => {
                if !teller.tell(&mut sink, status)
                    || !wait(LOOK_EVERY, &sink, &requests, &mut wanted)
                {
                    return;
                }
                continue;
            }
        };
        match watch(port, &mut sink, &requests, &mut wanted, &mut teller) {
            Watched::Gone => {}
            Watched::Closed => return,
        }
        if !teller.tell(&mut sink, Status::Looking)
            || !wait(READ_EVERY, &sink, &requests, &mut wanted)
        {
            return;
        }
    }
}

enum Watched {
    /// The browser went away; look for it again.
    Gone,
    /// The window let the view go.
    Closed,
}

fn watch(
    port: u16,
    sink: &mut impl Sink,
    requests: &std_mpsc::Receiver<Request>,
    wanted: &mut Option<String>,
    teller: &mut Teller,
) -> Watched {
    loop {
        let Ok(pages) = cdp::pages(port) else { return Watched::Gone };
        let Some(page) = choose(&pages, wanted.as_deref()).cloned() else {
            if !teller.tell(sink, Status::NoPages) || !wait(PAGES_EVERY, sink, requests, wanted) {
                return Watched::Closed;
            }
            continue;
        };
        if !sink.send(Event::Pages { pages: pages.clone(), showing: Some(page.id.clone()) }) {
            return Watched::Closed;
        }
        let Ok(mut conn) = cdp::Connection::open(&page.ws_url, READ_EVERY) else {
            return Watched::Gone;
        };
        if conn.start_screencast(FRAME_MAX.0, FRAME_MAX.1).is_err() {
            return Watched::Gone;
        }
        if !teller.tell(sink, Status::Watching) {
            conn.close();
            return Watched::Closed;
        }
        let left = stream_page(&mut conn, &page, pages, port, sink, requests, wanted);
        conn.close();
        match left {
            Left::Closed => return Watched::Closed,
            Left::Gone => return Watched::Gone,
            Left::Switch => {}
        }
    }
}

enum Left {
    Closed,
    Gone,
    /// Another tab is to be shown, or the shown one closed.
    Switch,
}

fn stream_page(
    conn: &mut cdp::Connection,
    page: &cdp::Page,
    mut pages: Vec<cdp::Page>,
    port: u16,
    sink: &mut impl Sink,
    requests: &std_mpsc::Receiver<Request>,
    wanted: &mut Option<String>,
) -> Left {
    let mut window_ask: Option<i64> = None;
    let mut last_frame: Option<Instant> = None;
    let mut listed = Instant::now();
    loop {
        if sink.closed() {
            return Left::Closed;
        }
        while let Ok(request) = requests.try_recv() {
            match request {
                Request::Show(id) => {
                    let switch = id != page.id;
                    *wanted = Some(id);
                    if switch {
                        return Left::Switch;
                    }
                }
                Request::Front => {
                    window_ask = conn.ask_window().ok();
                    let _ = conn.bring_to_front();
                }
            }
        }
        match conn.read() {
            cdp::Incoming::Frame { jpeg, ack } => {
                if let Some(event) = decode(&page.id, &jpeg)
                    && !sink.send(event)
                {
                    return Left::Closed;
                }
                if let Some(at) = last_frame {
                    std::thread::sleep(FRAME_GAP.saturating_sub(at.elapsed()));
                }
                last_frame = Some(Instant::now());
                if conn.ack(ack).is_err() {
                    return Left::Gone;
                }
            }
            cdp::Incoming::Answer { id, result } if Some(id) == window_ask => {
                window_ask = None;
                if let Some(window) = cdp::window_of(&result) {
                    let _ = conn.restore_window(window);
                    let _ = conn.bring_to_front();
                }
            }
            cdp::Incoming::Closed => return Left::Switch,
            _ => {}
        }
        if listed.elapsed() >= PAGES_EVERY {
            listed = Instant::now();
            let Ok(now) = cdp::pages(port) else { return Left::Gone };
            if now != pages {
                if !now.iter().any(|p| p.id == page.id) {
                    return Left::Switch;
                }
                let event = Event::Pages { pages: now.clone(), showing: Some(page.id.clone()) };
                if !sink.send(event) {
                    return Left::Closed;
                }
                pages = now;
            }
        }
    }
}

/// A frame for the window, decoded here so the window's thread only uploads it.
fn decode(page: &str, jpeg: &[u8]) -> Option<Event> {
    let picture = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).ok()?;
    let rgba = picture.to_rgba8();
    let (width, height) = rgba.dimensions();
    let image = Handle::from_rgba(width, height, rgba.into_raw());
    Some(Event::Frame { page: page.to_string(), image })
}

#[cfg(test)]
mod tests;
