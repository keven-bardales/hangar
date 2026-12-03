//! The little of the Chrome DevTools Protocol the browser view needs: the page list over
//! HTTP (`/json/list`), and one page's WebSocket for its screencast, which Chrome sends as
//! JPEG frames that each wait for an acknowledgement before the next one comes.
//! [Page domain](https://chromedevtools.github.io/devtools-protocol/tot/Page/)

use base64::Engine;
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;
use tungstenite::protocol::WebSocket;
use tungstenite::{Message as Ws, client};

/// How long a connection or an HTTP answer may take on this machine's loopback.
const LOCAL_TIMEOUT: Duration = Duration::from_secs(2);
/// The largest HTTP answer read: a page list of a few hundred tabs.
const HTTP_LIMIT: u64 = 4 * 1024 * 1024;

/// One tab of the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub url: String,
    /// Its own WebSocket, `ws://127.0.0.1:<port>/devtools/page/<id>`.
    pub ws_url: String,
}

/// What came in on a page's socket that the view cares about.
#[derive(Debug, PartialEq)]
pub enum Incoming {
    /// A JPEG of the page, and the id its acknowledgement names.
    Frame { jpeg: Vec<u8>, ack: i64 },
    /// Nothing arrived within the read timeout.
    Idle,
    /// The answer to the command with this id; `Null` for an error.
    Answer { id: i64, result: Value },
    /// Any other event.
    Other,
    /// The browser closed the socket, or the tab went away.
    Closed,
}

fn local(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// `GET path` on the browser's DevTools port, the body of a 200 answer.
pub fn http_get(port: u16, path: &str) -> io::Result<String> {
    let mut stream = TcpStream::connect_timeout(&local(port), LOCAL_TIMEOUT)?;
    stream.set_read_timeout(Some(LOCAL_TIMEOUT))?;
    stream.set_write_timeout(Some(LOCAL_TIMEOUT))?;
    write!(stream, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")?;
    read_answer(&mut stream.take(HTTP_LIMIT))
}

/// An HTTP answer's body. Chrome keeps the connection open despite `Connection: close`, so
/// the body ends at its `Content-Length` when it has one, else where the stream ends.
fn read_answer(stream: &mut impl Read) -> io::Result<String> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut head_end = None;
    loop {
        if let Some(end) = head_end {
            let head = String::from_utf8_lossy(&raw[..end]).to_string();
            let wanted = content_length(&head);
            if wanted.is_some_and(|len| raw.len() >= end + 4 + len) {
                break;
            }
        }
        let n = match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            // A read timeout: Windows says TimedOut, Linux WouldBlock.
            Err(e)
                if head_end.is_some()
                    && matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) =>
            {
                break;
            }
            Err(e) => return Err(e),
        };
        raw.extend_from_slice(&chunk[..n]);
        if head_end.is_none() {
            head_end = raw.windows(4).position(|w| w == b"\r\n\r\n");
        }
    }
    let end = head_end.ok_or_else(|| io::Error::other("no HTTP answer"))?;
    let head = String::from_utf8_lossy(&raw[..end]).to_string();
    if !head.lines().next().is_some_and(|status| status.contains(" 200")) {
        return Err(io::Error::other(head.lines().next().unwrap_or_default().to_string()));
    }
    let body = &raw[end + 4..];
    let body = match content_length(&head) {
        Some(len) => body.get(..len).unwrap_or(body),
        None => body,
    };
    Ok(String::from_utf8_lossy(body).into_owned())
}

fn content_length(head: &str) -> Option<usize> {
    head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim().eq_ignore_ascii_case("content-length").then(|| value.trim().parse().ok())?
    })
}

/// The tabs in a `/json/list` answer, in its order (Chrome lists the most recent first);
/// service workers, iframes and extension pages are left out.
pub fn parse_pages(body: &str) -> Vec<Page> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    items
        .iter()
        .filter(|item| item["type"] == "page")
        .filter_map(|item| {
            Some(Page {
                id: item["id"].as_str()?.to_string(),
                title: item["title"].as_str().unwrap_or_default().to_string(),
                url: item["url"].as_str().unwrap_or_default().to_string(),
                ws_url: item["webSocketDebuggerUrl"].as_str()?.to_string(),
            })
        })
        .filter(|page| !page.url.starts_with("chrome-extension://"))
        .collect()
}

/// The browser's tabs.
pub fn pages(port: u16) -> io::Result<Vec<Page>> {
    Ok(parse_pages(&http_get(port, "/json/list")?))
}

/// One page's DevTools connection.
pub struct Connection {
    socket: WebSocket<TcpStream>,
    next_id: i64,
}

impl Connection {
    /// Connects to a page's WebSocket. Only loopback addresses are accepted: the URL comes
    /// from the browser, and the view never talks to another machine.
    pub fn open(ws_url: &str, read_every: Duration) -> io::Result<Connection> {
        let port = loopback_port(ws_url)
            .ok_or_else(|| io::Error::other(format!("not a local DevTools address: {ws_url}")))?;
        let stream = TcpStream::connect_timeout(&local(port), LOCAL_TIMEOUT)?;
        stream.set_write_timeout(Some(LOCAL_TIMEOUT))?;
        stream.set_read_timeout(Some(LOCAL_TIMEOUT))?;
        let (socket, _) = client(ws_url, stream).map_err(io::Error::other)?;
        socket.get_ref().set_read_timeout(Some(read_every))?;
        Ok(Connection { socket, next_id: 1 })
    }

    /// Sends a command; its answer arrives as [`Incoming::Other`].
    pub fn send(&mut self, method: &str, params: Value) -> io::Result<i64> {
        let id = self.next_id;
        self.next_id += 1;
        let text = json!({"id": id, "method": method, "params": params}).to_string();
        self.socket.send(Ws::text(text)).map_err(io::Error::other)?;
        Ok(id)
    }

    /// Starts the page's screencast: JPEG frames no larger than `width` x `height`.
    pub fn start_screencast(&mut self, width: u32, height: u32) -> io::Result<()> {
        let params = json!({
            "format": "jpeg", "quality": 60, "maxWidth": width, "maxHeight": height,
            "everyNthFrame": 1,
        });
        self.send("Page.startScreencast", params).map(drop)
    }

    /// Tells the browser the frame was drawn, which lets it send the next one.
    pub fn ack(&mut self, ack: i64) -> io::Result<()> {
        self.send("Page.screencastFrameAck", json!({"sessionId": ack})).map(drop)
    }

    /// Activates this tab in its window. The operating system decides whether the window
    /// also takes the focus.
    pub fn bring_to_front(&mut self) -> io::Result<()> {
        self.send("Page.bringToFront", json!({})).map(drop)
    }

    /// Asks for the window of this tab, whose answer [`window_of`] reads, to restore it.
    pub fn ask_window(&mut self) -> io::Result<i64> {
        self.send("Browser.getWindowForTarget", json!({}))
    }

    /// Restores a window from minimized, so bringing the tab forward shows it.
    pub fn restore_window(&mut self, window: i64) -> io::Result<()> {
        let bounds = json!({"windowState": "normal"});
        self.send("Browser.setWindowBounds", json!({"windowId": window, "bounds": bounds}))
            .map(drop)
    }

    /// The next message, waiting at most the read interval given to [`Connection::open`].
    pub fn read(&mut self) -> Incoming {
        match self.socket.read() {
            Ok(Ws::Text(text)) => incoming(&text),
            Ok(Ws::Close(_)) => Incoming::Closed,
            Ok(_) => Incoming::Other,
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
            {
                Incoming::Idle
            }
            Err(_) => Incoming::Closed,
        }
    }

    /// Stops the screencast and closes the socket; the page and the browser stay as they are.
    pub fn close(mut self) {
        let _ = self.send("Page.stopScreencast", json!({}));
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}

/// The window id in a `Browser.getWindowForTarget` answer.
pub fn window_of(result: &Value) -> Option<i64> {
    result["windowId"].as_i64()
}

/// Reads one text message from a page's socket.
pub fn incoming(text: &str) -> Incoming {
    let Ok(value) = serde_json::from_str::<Value>(text) else { return Incoming::Other };
    if let Some(id) = value["id"].as_i64() {
        return Incoming::Answer { id, result: value["result"].clone() };
    }
    match value["method"].as_str() {
        Some("Page.screencastFrame") => {
            let params = &value["params"];
            let (Some(data), Some(ack)) = (params["data"].as_str(), params["sessionId"].as_i64())
            else {
                return Incoming::Other;
            };
            match base64::engine::general_purpose::STANDARD.decode(data) {
                Ok(jpeg) => Incoming::Frame { jpeg, ack },
                Err(_) => Incoming::Other,
            }
        }
        Some("Inspector.detached") | Some("Target.targetDestroyed") => Incoming::Closed,
        _ => Incoming::Other,
    }
}

/// The port of a `ws://127.0.0.1:<port>/...` or `ws://localhost:<port>/...` URL.
pub fn loopback_port(ws_url: &str) -> Option<u16> {
    let rest = ws_url.strip_prefix("ws://")?;
    let host_port = rest.split('/').next()?;
    let (host, port) = host_port.rsplit_once(':')?;
    matches!(host, "127.0.0.1" | "localhost" | "[::1]").then_some(())?;
    port.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_list_keeps_tabs_and_drops_workers_and_extensions() {
        let body = r#"[
          {"id":"A","type":"page","title":"Hangar","url":"http://localhost:4201/",
           "webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/page/A"},
          {"id":"W","type":"service_worker","url":"http://x/sw.js",
           "webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/page/W"},
          {"id":"E","type":"page","url":"chrome-extension://abc/p.html",
           "webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/page/E"},
          {"id":"N","type":"page","url":"about:blank"}
        ]"#;
        let pages = parse_pages(body);
        assert_eq!(pages.len(), 1, "{pages:?}");
        assert_eq!((pages[0].id.as_str(), pages[0].title.as_str()), ("A", "Hangar"));
        assert!(parse_pages("not json").is_empty());
        assert!(parse_pages("{}").is_empty());
    }

    #[test]
    fn an_answer_ends_at_its_length_even_on_a_connection_left_open() {
        // A reader that would block (here: fail) after the answer, as Chrome's open socket does.
        struct Open(std::io::Cursor<Vec<u8>>);
        impl Read for Open {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                match self.0.read(buf)? {
                    0 => Err(io::Error::new(io::ErrorKind::WouldBlock, "still open")),
                    n => Ok(n),
                }
            }
        }
        let answer =
            b"HTTP/1.1 200 OK\r\nContent-Length:5\r\nContent-Type: x\r\n\r\n[{}]\nEXTRA".to_vec();
        assert_eq!(read_answer(&mut Open(std::io::Cursor::new(answer))).unwrap(), "[{}]\n");
        let closed = b"HTTP/1.1 200 OK\r\n\r\n[]".to_vec();
        assert_eq!(read_answer(&mut std::io::Cursor::new(closed)).unwrap(), "[]");
        let missing = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec();
        assert!(read_answer(&mut std::io::Cursor::new(missing)).is_err());
    }

    #[test]
    fn a_screencast_frame_is_decoded_and_keeps_its_ack() {
        let text = r#"{"method":"Page.screencastFrame",
            "params":{"data":"/9j/AA==","sessionId":7,"metadata":{}}}"#;
        assert_eq!(incoming(text), Incoming::Frame { jpeg: vec![0xFF, 0xD8, 0xFF, 0], ack: 7 });
        let broken = r#"{"method":"Page.screencastFrame","params":{"data":"%%","sessionId":7}}"#;
        assert_eq!(incoming(broken), Incoming::Other);
        assert_eq!(
            incoming(r#"{"id":3,"result":{}}"#),
            Incoming::Answer { id: 3, result: json!({}) }
        );
        assert_eq!(incoming(r#"{"method":"Page.loadEventFired","params":{}}"#), Incoming::Other);
        assert_eq!(incoming(r#"{"method":"Inspector.detached","params":{}}"#), Incoming::Closed);
        assert_eq!(incoming("]["), Incoming::Other);
    }

    #[test]
    fn only_loopback_websockets_are_opened() {
        assert_eq!(loopback_port("ws://127.0.0.1:9222/devtools/page/A"), Some(9222));
        assert_eq!(loopback_port("ws://localhost:41000/devtools/browser/x"), Some(41000));
        assert_eq!(loopback_port("ws://10.0.0.5:9222/devtools/page/A"), None);
        assert_eq!(loopback_port("wss://127.0.0.1:9222/x"), None);
        assert_eq!(loopback_port("ws://127.0.0.1/x"), None);
    }

    #[test]
    fn a_window_answer_gives_its_id() {
        let text = r#"{"id":4,"result":{"windowId":12,"bounds":{"windowState":"minimized"}}}"#;
        let Incoming::Answer { id: 4, result } = incoming(text) else { panic!() };
        assert_eq!(window_of(&result), Some(12));
        assert_eq!(window_of(&Value::Null), None);
    }
}
