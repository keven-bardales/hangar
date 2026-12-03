//! How an artifact's page is loaded into a system webview, shared by the `hangar-view` window
//! and by hangar-next, which lays the same webview inside its own window on Windows. Both
//! build it here so a profile folder is always opened with the same settings: WebView2 refuses
//! a folder another webview holds with other ones.
//!
//! A local page runs its scripts, since charts and interactive pages need them, but it gets no
//! bridge into Hangar: no IPC handler is registered. It is served from a custom scheme that
//! answers only for files inside the page's own folder (hangard's copy), so its scripts cannot
//! read other local files, and its policy ([`POLICY`]) lets it send requests only to that
//! folder. A link to anywhere else opens in the default browser and the page stays. The claude.ai page follows web pages and pop-ups, which its sign-in needs.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wry::http::{Request, Response, StatusCode, header};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

/// The webview crate, so a user of this one builds with the same version.
pub use wry;

const SCHEME: &str = "hangar";

/// What a local page may do over the network: load scripts, styles, fonts and pictures from
/// anywhere, since charts and fonts come from CDNs, but send requests and forms only to its own
/// folder. A page built from an agent's transcript cannot post what it reads to another site.
const POLICY: &str = "connect-src 'self'; form-action 'self'";

/// The page a webview loads, resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    /// A page of hangard's copy: its folder, served whole, and its file name in it.
    Local { folder: PathBuf, name: String },
    /// A published artifact on claude.ai.
    Remote(String),
}

impl Page {
    /// The page of the HTML file at `file`; none when it is not there.
    pub fn file(file: &Path) -> Option<Page> {
        let file = std::fs::canonicalize(file).ok()?;
        let folder = file.parent()?.to_path_buf();
        let name = file.file_name()?.to_string_lossy().into_owned();
        Some(Page::Local { folder, name })
    }

    /// The claude.ai page at `url`; none for any other address.
    pub fn remote(url: &str) -> Option<Page> {
        claude_page(url).then(|| Page::Remote(url.to_string()))
    }
}

/// A webview of `page`, with its profile in `context`: the caller builds it into a window.
pub fn builder<'a>(page: &Page, context: &'a mut WebContext) -> WebViewBuilder<'a> {
    let builder =
        WebViewBuilder::new_with_web_context(context).with_devtools(cfg!(debug_assertions));
    match page {
        Page::Local { folder, name } => {
            let origin = origin();
            let allowed = origin.clone();
            let folder = folder.clone();
            // wry does not say whether a click started a navigation, so a page's scripts are
            // kept from flooding the browser or sending data out one address after another.
            let limiter = Arc::new(Mutex::new(Limiter::new(Instant::now())));
            let for_windows = limiter.clone();
            builder
                .with_custom_protocol(SCHEME.into(), move |_, request| serve(&folder, &request))
                .with_url(format!("{origin}{}", encode(name)))
                .with_navigation_handler(move |url| {
                    if url.starts_with(&allowed) {
                        return true;
                    }
                    outside_limited(&limiter, &url);
                    false
                })
                .with_new_window_req_handler(move |url, _| {
                    outside_limited(&for_windows, &url);
                    NewWindowResponse::Deny
                })
                .with_download_started_handler(|_, _| false)
        }
        // claude.ai signs in through its own pages and pop-ups (Google, email links), so the
        // webview follows them; only what is not a web page is refused.
        Page::Remote(url) => builder
            .with_url(url)
            .with_navigation_handler(|url| web_page(&url))
            .with_new_window_req_handler(|url, _| match web_page(&url) {
                true => NewWindowResponse::Allow,
                false => NewWindowResponse::Deny,
            }),
    }
}

/// A profile folder of this process's own, for when the shared one is refused.
pub fn spare_folder() -> PathBuf {
    std::env::temp_dir().join(format!("hangar-view-{}", std::process::id()))
}

/// Whether a claude.ai webview may go to `url`: any web page, never a local file or a scheme
/// that starts a program.
pub fn web_page(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower == "about:blank"
}

/// Only a claude.ai page opens by address, so the webview is not a browser for anything.
pub fn claude_page(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    host == "claude.ai" || host.ends_with(".claude.ai")
}

/// Where the custom scheme's pages live: wry serves it as `http://hangar.localhost/` on
/// Windows and as `hangar://localhost/` elsewhere.
fn origin() -> String {
    if cfg!(windows) {
        format!("http://{SCHEME}.localhost/")
    } else {
        format!("{SCHEME}://localhost/")
    }
}

/// Answers a request of the page with a file of its folder, and nothing else. A `Range`
/// request gets that part, which a video needs to play and to seek.
fn serve(folder: &Path, request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let refuse = |status: StatusCode| {
        Response::builder().status(status).body(Cow::Borrowed(&[][..])).unwrap_or_default()
    };
    let Some(path) = inside(folder, &decode(request.uri().path())) else {
        return refuse(StatusCode::FORBIDDEN);
    };
    let Ok(bytes) = std::fs::read(&path) else { return refuse(StatusCode::NOT_FOUND) };
    let asked = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok());
    let response = Response::builder()
        .header(header::CONTENT_TYPE, content_type(&path))
        .header(header::CONTENT_SECURITY_POLICY, POLICY)
        .header(header::ACCEPT_RANGES, "bytes");
    match asked.map(|r| byte_range(r, bytes.len() as u64)) {
        Some(Some((start, end))) => response
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{}", bytes.len()))
            .body(Cow::Owned(bytes[start as usize..=end as usize].to_vec()))
            .unwrap_or_default(),
        Some(None) => Response::builder()
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{}", bytes.len()))
            .body(Cow::Borrowed(&[][..]))
            .unwrap_or_default(),
        None => response.body(Cow::Owned(bytes)).unwrap_or_default(),
    }
}

/// The first and last byte a `Range: bytes=…` header asks of a file of `len` bytes; none
/// when the range is outside it or not one this server answers.
fn byte_range(header: &str, len: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (start, end) = spec.split_once('-')?;
    let (start, end) = match (start.trim(), end.trim()) {
        ("", suffix) => {
            let suffix: u64 = suffix.parse().ok()?;
            (len.checked_sub(suffix.min(len))?, len.checked_sub(1)?)
        }
        (start, "") => (start.parse().ok()?, len.checked_sub(1)?),
        (start, end) => (start.parse().ok()?, end.parse::<u64>().ok()?.min(len.checked_sub(1)?)),
    };
    (start <= end && end < len).then_some((start, end))
}

/// `asked` (a path of the page's URL) inside `folder`, or none when it leaves it.
fn inside(folder: &Path, asked: &str) -> Option<PathBuf> {
    let mut path = folder.to_path_buf();
    for part in asked.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            // A drive or a root inside the path would replace the folder.
            part if part.contains(':') => return None,
            part => path.push(part),
        }
    }
    let path = std::fs::canonicalize(path).ok()?;
    let folder = std::fs::canonicalize(folder).ok()?;
    (path.starts_with(&folder) && path.is_file()).then_some(path)
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("avif") => "image/avif",
        Some("ico") => "image/x-icon",
        Some("mp4" | "m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        Some("pdf") => "application/pdf",
        Some("md" | "txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Percent-encodes a file name for the URL path.
fn encode(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Undoes the percent-encoding of a URL path.
fn decode(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes.get(at + 1..at + 3).and_then(|h| std::str::from_utf8(h).ok());
        match (bytes[at], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// How long after loading a page may not send the browser anywhere, and how far apart two
/// pages it opens must be.
const OUTSIDE_GAP: Duration = Duration::from_secs(1);

/// Which of a local page's outside links reach the browser: none in its first second, at most
/// one a second after that. The same address may open again, since a person clicks a link
/// twice on purpose.
struct Limiter {
    loaded: Instant,
    last: Option<Instant>,
}

impl Limiter {
    fn new(loaded: Instant) -> Limiter {
        Limiter { loaded, last: None }
    }

    fn allow(&mut self, now: Instant) -> bool {
        let early = now.saturating_duration_since(self.loaded) < OUTSIDE_GAP;
        let soon = self.last.is_some_and(|last| now.saturating_duration_since(last) < OUTSIDE_GAP);
        if early || soon {
            return false;
        }
        self.last = Some(now);
        true
    }
}

fn outside_limited(limiter: &Mutex<Limiter>, url: &str) {
    let allowed = limiter.lock().unwrap_or_else(|e| e.into_inner()).allow(Instant::now());
    if allowed {
        outside(url);
    } else {
        eprintln!("hangar-view: la página pidió abrir {url}; no lo abrí");
    }
}

/// Opens a page that is not the artifact's in the default browser.
fn outside(url: &str) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    let mut command = if cfg!(windows) {
        std::process::Command::new("explorer.exe")
    } else if cfg!(target_os = "macos") {
        // macOS has no `xdg-open`; its `open` takes the address after `--`.
        let mut c = std::process::Command::new("open");
        c.arg("--");
        c
    } else {
        std::process::Command::new("xdg-open")
    };
    if let Err(e) = command.arg(url).spawn() {
        eprintln!("hangar-view: no pude abrir {url}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_opens_outside_links_at_most_once_a_second() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut limiter = Limiter::new(start);
        assert!(!limiter.allow(at(500)), "not in its first second");
        assert!(limiter.allow(at(1000)));
        assert!(!limiter.allow(at(1500)), "one a second");
        assert!(limiter.allow(at(2100)));
        assert!(limiter.allow(at(9000)), "a second click on the same link opens it again");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hangar-view-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("page").join("project")).unwrap();
        dir
    }

    #[test]
    fn the_page_reads_only_files_of_its_own_folder() {
        let dir = scratch("inside");
        let page = dir.join("page");
        std::fs::write(page.join("index.html"), "<p>hola</p>").unwrap();
        std::fs::write(page.join("project").join("Main.dc.html"), "x").unwrap();
        std::fs::write(dir.join("secret.txt"), "no").unwrap();
        assert!(inside(&page, "/index.html").is_some());
        assert!(inside(&page, "/project/Main.dc.html").is_some());
        assert_eq!(inside(&page, "/../secret.txt"), None);
        assert_eq!(inside(&page, "/project/../../secret.txt"), None);
        assert_eq!(inside(&page, "/C:/Windows/win.ini"), None);
        assert_eq!(inside(&page, "/missing.html"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_survive_the_url_and_types_follow_the_extension() {
        assert_eq!(decode(&encode("Paletas de LaPotra (v2).html")), "Paletas de LaPotra (v2).html");
        assert_eq!(decode("/a%2Fb"), "/a/b");
        assert_eq!(content_type(Path::new("a.SVG")), "image/svg+xml");
    }

    #[test]
    fn a_page_is_a_file_that_is_there_or_a_claude_ai_address() {
        let dir = scratch("resolve");
        let file = dir.join("page").join("index.html");
        std::fs::write(&file, "<p>x</p>").unwrap();
        let Some(Page::Local { folder, name }) = Page::file(&file) else {
            panic!("a file that is there is a page");
        };
        assert_eq!(name, "index.html");
        assert!(folder.ends_with("page"));
        assert_eq!(Page::file(&dir.join("missing.html")), None);
        let url = "https://claude.ai/artifact/PWYpHXJTufHU44BDvHySQV";
        assert_eq!(Page::remote(url), Some(Page::Remote(url.into())));
        assert_eq!(Page::remote("https://evil.example/claude.ai/artifact/x"), None);
        assert_eq!(Page::remote("http://claude.ai/artifact/x"), None, "only https");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_video_gets_its_type_and_the_part_of_the_file_it_asks_for() {
        assert_eq!(content_type(Path::new("media/demo-en-vivo.mp4")), "video/mp4");
        assert_eq!(content_type(Path::new("a.webm")), "video/webm");
        assert_eq!(byte_range("bytes=0-", 1000), Some((0, 999)));
        assert_eq!(byte_range("bytes=100-199", 1000), Some((100, 199)));
        assert_eq!(byte_range("bytes=900-5000", 1000), Some((900, 999)), "cut to the file");
        assert_eq!(byte_range("bytes=-100", 1000), Some((900, 999)), "the last 100 bytes");
        assert_eq!(byte_range("bytes=1000-", 1000), None, "past the end");
        assert_eq!(byte_range("bytes=5-2", 1000), None);
        assert_eq!(byte_range("items=0-1", 1000), None);
        assert_eq!(byte_range("bytes=0-", 0), None, "an empty file has no bytes to give");
    }

    #[test]
    fn a_page_finds_its_pictures_beside_it_and_a_part_of_a_file() {
        let dir = scratch("media");
        let page = dir.join("page");
        std::fs::create_dir_all(page.join("media")).unwrap();
        std::fs::write(page.join("index.html"), r#"<img src="media/a b.png">"#).unwrap();
        std::fs::write(page.join("media").join("a b.png"), "png").unwrap();
        std::fs::write(dir.join("secret.txt"), "no").unwrap();
        let request = |path: &str, range: Option<&str>| {
            let mut builder = Request::builder().uri(format!("http://hangar.localhost{path}"));
            if let Some(range) = range {
                builder = builder.header(header::RANGE, range);
            }
            serve(&page, &builder.body(Vec::new()).unwrap())
        };
        let picture = request(&format!("/media/{}", encode("a b.png")), None);
        assert_eq!(picture.status(), StatusCode::OK);
        assert_eq!(picture.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(picture.body().as_ref(), b"png");
        let part = request("/media/a%20b.png", Some("bytes=1-2"));
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.body().as_ref(), b"ng");
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 1-2/3");
        assert_eq!(request("/../secret.txt", None).status(), StatusCode::FORBIDDEN);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_local_page_may_load_from_the_web_but_send_only_to_itself() {
        let dir = scratch("policy");
        std::fs::write(dir.join("index.html"), "<p>x</p>").unwrap();
        let page = serve(
            &dir,
            &Request::builder().uri("http://hangar.localhost/index.html").body(Vec::new()).unwrap(),
        );
        let policy = page.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        for part in ["connect-src 'self'", "form-action 'self'"] {
            assert!(policy.contains(part), "{part} in {policy}");
        }
        assert!(!policy.contains("script-src"), "charts load their scripts from CDNs: {policy}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
