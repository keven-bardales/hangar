//! The worker against a fake browser: a local server that answers `/json/list` over HTTP and
//! speaks the DevTools WebSocket the way Chrome does for a screencast.

use super::*;
use base64::Engine;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// What the fake browser heard, in order: each command's method and params.
type Heard = Arc<Mutex<Vec<(String, serde_json::Value)>>>;

fn jpeg(width: u32, height: u32) -> String {
    let picture = image::DynamicImage::ImageRgb8(image::RgbImage::new(width, height));
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, image::ImageFormat::Jpeg).unwrap();
    base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
}

/// Starts the fake browser with one tab, and returns its port and what it hears.
fn fake_browser() -> (u16, Heard) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let heard: Heard = Arc::default();
    let log = heard.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || serve(stream, port, &log));
        }
    });
    (port, heard)
}

fn serve(mut stream: TcpStream, port: u16, heard: &Heard) {
    let mut start = [0u8; 16];
    let mut seen = 0;
    while seen < start.len() {
        match stream.peek(&mut start) {
            Ok(0) | Err(_) => return,
            Ok(n) => seen = n,
        }
    }
    if start.starts_with(b"GET /json/list") {
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request);
        let body = format!(
            r#"[{{"id":"T1","type":"page","title":"Pedidos","url":"http://localhost:4201/pedidos",
               "webSocketDebuggerUrl":"ws://127.0.0.1:{port}/devtools/page/T1"}}]"#
        );
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        return;
    }
    let Ok(mut socket) = tungstenite::accept(stream) else { return };
    while let Ok(message) = socket.read() {
        let tungstenite::Message::Text(text) = message else { continue };
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let method = value["method"].as_str().unwrap_or_default().to_string();
        heard.lock().unwrap().push((method.clone(), value["params"].clone()));
        let id = value["id"].as_i64().unwrap_or_default();
        let answer = match method.as_str() {
            "Browser.getWindowForTarget" => {
                serde_json::json!({"id": id, "result": {"windowId": 5}})
            }
            _ => serde_json::json!({"id": id, "result": {}}),
        };
        let _ = socket.send(tungstenite::Message::text(answer.to_string()));
        if method == "Page.startScreencast" {
            let frame = serde_json::json!({"method": "Page.screencastFrame",
                "params": {"data": jpeg(8, 6), "sessionId": 1, "metadata": {}}});
            let _ = socket.send(tungstenite::Message::text(frame.to_string()));
        }
    }
}

struct TestSink {
    out: std_mpsc::Sender<Event>,
    closed: Arc<AtomicBool>,
}

impl Sink for TestSink {
    fn send(&mut self, event: Event) -> bool {
        self.out.send(event).is_ok()
    }
    fn closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }
}

/// Runs the worker on a thread with `find`, returning its events, the flag that closes the
/// view, and the thread.
fn start(
    find: impl Fn() -> Result<Vec<BrowserInfo>, String> + Send + 'static,
) -> (std_mpsc::Receiver<Event>, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    let (out, events) = std_mpsc::channel();
    let closed = Arc::new(AtomicBool::new(false));
    let sink = TestSink { out, closed: closed.clone() };
    let thread = std::thread::spawn(move || run(find, sink));
    (events, closed, thread)
}

fn next(events: &std_mpsc::Receiver<Event>) -> Event {
    events.recv_timeout(Duration::from_secs(10)).expect("an event from the worker")
}

fn with_port(port: Option<u16>) -> BrowserInfo {
    BrowserInfo { pid: 1, program: "chrome".into(), port, ws_path: None, headless: false }
}

fn heard_method(heard: &Heard, method: &str) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if heard.lock().unwrap().iter().any(|(m, _)| m == method) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn the_worker_lists_the_tab_streams_its_frames_and_acknowledges_each() {
    let (port, heard) = fake_browser();
    let (events, closed, thread) = start(move || Ok(vec![with_port(None), with_port(Some(port))]));
    let Event::Ready(requests) = next(&events) else { panic!("ready first") };
    let Event::Pages { pages, showing } = next(&events) else { panic!("the tabs") };
    assert_eq!(
        (pages[0].title.as_str(), pages[0].url.as_str()),
        ("Pedidos", "http://localhost:4201/pedidos")
    );
    assert_eq!(showing.as_deref(), Some("T1"));
    assert!(matches!(next(&events), Event::Status(Status::Watching)));
    let Event::Frame { page, image } = next(&events) else { panic!("a frame") };
    assert_eq!((page.as_str(), size(&image)), ("T1", (8, 6)));
    assert!(heard_method(&heard, "Page.screencastFrameAck"), "the frame was acknowledged");
    {
        let heard = heard.lock().unwrap();
        let start = heard.iter().find(|(m, _)| m == "Page.startScreencast").unwrap();
        assert_eq!(start.1["format"], "jpeg");
        assert_eq!(start.1["maxWidth"], FRAME_MAX.0);
        let ack = heard.iter().find(|(m, _)| m == "Page.screencastFrameAck").unwrap();
        assert_eq!(ack.1["sessionId"], 1);
    }

    requests.send(Request::Front);
    assert!(heard_method(&heard, "Page.bringToFront"));
    assert!(heard_method(&heard, "Browser.setWindowBounds"), "the minimized window is restored");
    let restored = heard
        .lock()
        .unwrap()
        .iter()
        .find(|(m, _)| m == "Browser.setWindowBounds")
        .map(|(_, p)| p.clone())
        .unwrap();
    assert_eq!(restored["windowId"], 5);
    assert_eq!(restored["bounds"]["windowState"], "normal");

    closed.store(true, Ordering::Relaxed);
    assert!(heard_method(&heard, "Page.stopScreencast"), "closing the view stops the screencast");
    thread.join().unwrap();
    let methods: Vec<String> = heard.lock().unwrap().iter().map(|(m, _)| m.clone()).collect();
    for never in
        ["Page.navigate", "Browser.close", "Target.closeTarget", "Input.dispatchMouseEvent"]
    {
        assert!(!methods.iter().any(|m| m == never), "the view only watches: {methods:?}");
    }
}

#[test]
fn without_a_watchable_browser_the_worker_says_why_and_ends_with_the_view() {
    for (found, status) in [
        (Ok(vec![]), Status::NoBrowser),
        (Ok(vec![with_port(None)]), Status::NoPort { program: "chrome".into() }),
        (
            Err("la sesión está dormida".to_string()),
            Status::Unavailable("la sesión está dormida".into()),
        ),
    ] {
        let (events, closed, thread) = start(move || found.clone());
        assert!(matches!(next(&events), Event::Ready(_)));
        let Event::Status(got) = next(&events) else { panic!("a status") };
        assert_eq!(got, status);
        closed.store(true, Ordering::Relaxed);
        thread.join().unwrap();
    }
}

#[test]
fn a_browser_that_closes_sends_the_worker_back_to_looking() {
    // Nothing listens on this port any more: the tab list cannot be read.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (events, closed, thread) = start(move || Ok(vec![with_port(Some(port))]));
    assert!(matches!(next(&events), Event::Ready(_)));
    assert!(matches!(next(&events), Event::Status(Status::Looking)));
    closed.store(true, Ordering::Relaxed);
    thread.join().unwrap();
}

#[test]
fn the_first_browser_with_a_port_is_watched_and_the_asked_tab_is_kept() {
    assert_eq!(pick(&[with_port(None), with_port(Some(9))]), Ok(9));
    assert_eq!(pick(&[]), Err(Status::NoBrowser));
    let page = |id: &str| cdp::Page {
        id: id.into(),
        title: String::new(),
        url: String::new(),
        ws_url: String::new(),
    };
    let pages = [page("a"), page("b")];
    assert_eq!(choose(&pages, Some("b")).map(|p| p.id.as_str()), Some("b"));
    assert_eq!(choose(&pages, Some("gone")).map(|p| p.id.as_str()), Some("a"));
    assert_eq!(choose(&[], None), None);
}

/// Against a real Chromium: `chrome --headless --remote-debugging-port=<n> --user-data-dir=<tmp>
/// about:blank`, then `HANGAR_TEST_CDP_PORT=<n> cargo test -p hangar-next real_chrome --
/// --ignored`.
#[test]
#[ignore = "needs a Chromium started with a DevTools port"]
fn real_chrome_streams_a_frame() {
    let port: u16 = std::env::var("HANGAR_TEST_CDP_PORT").unwrap().parse().unwrap();
    let (events, closed, thread) = start(move || Ok(vec![with_port(Some(port))]));
    let until = Instant::now() + Duration::from_secs(20);
    let mut framed = None;
    while framed.is_none() && Instant::now() < until {
        match events.recv_timeout(Duration::from_secs(1)) {
            Ok(Event::Frame { image, .. }) => framed = Some(size(&image)),
            Ok(other) => eprintln!("worker: {other:?}"),
            Err(_) => {}
        }
    }
    closed.store(true, Ordering::Relaxed);
    thread.join().unwrap();
    let (width, height) = framed.expect("a frame from the real browser");
    assert!(width > 0 && height > 0);
}

/// A decoded frame's size in pixels.
fn size(image: &Handle) -> (u32, u32) {
    match image {
        Handle::Rgba { width, height, .. } => (*width, *height),
        other => panic!("frames are decoded pixels, not {other:?}"),
    }
}

#[test]
fn a_page_socket_on_another_machine_is_refused() {
    assert!(cdp::Connection::open("ws://192.168.1.2:9222/devtools/page/x", READ_EVERY).is_err());
}
