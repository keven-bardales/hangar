//! `hangar-view <file.html> [--title <title>] [--data <folder>]`: one artifact's page in the
//! system webview, in a window of its own beside Hangar (`docs/context-ui.md`, section 1).
//! `hangar-view --url <https://claude.ai/artifact/…> --data <folder>` shows the published
//! page itself, for an artifact this machine has no copy of. How the page loads and what it
//! may reach is the library's (`lib.rs`), shared with the webview hangar-next embeds.
//!
//! The claude.ai page keeps its sign-in in `--data`, so the user signs in once. Exits with
//! [`NO_ENGINE`] when the system has no webview engine, so hangar-next can fall back to the
//! browser.

use hangar_view::wry::{self, WebContext, WebView};
use hangar_view::{Page, claude_page, spare_folder};
use std::path::PathBuf;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::{Window, WindowBuilder};

/// The exit code for a missing webview engine (no WebView2 runtime, no WebKitGTK).
const NO_ENGINE: i32 = 3;
/// The exit code for wrong arguments or a file that is not there.
const USAGE: i32 = 2;

/// What the window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    /// A page of hangard's copy, with the files beside it.
    File(PathBuf),
    /// A published artifact on claude.ai.
    Url(String),
}

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Args {
    target: Target,
    title: Option<String>,
    /// The webview's profile folder: where the claude.ai sign-in is kept.
    data: Option<PathBuf>,
}

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let Some(args) = arguments(std::env::args().skip(1)) else {
        eprintln!(
            "uso: hangar-view <archivo.html> [--title <título>] [--data <carpeta>]\n     \
             hangar-view --url <https://claude.ai/artifact/…> [--title <título>] [--data <carpeta>]"
        );
        return USAGE;
    };
    let page = match &args.target {
        Target::File(file) => match Page::file(file) {
            Some(page) => page,
            None => {
                eprintln!("hangar-view: no existe {}", file.display());
                return USAGE;
            }
        },
        Target::Url(url) => Page::Remote(url.clone()),
    };
    let title = args.title.clone().unwrap_or_else(|| match &page {
        Page::Local { name, .. } => name.clone(),
        Page::Remote(url) => url.clone(),
    });

    let event_loop = EventLoop::new();
    let window = match WindowBuilder::new()
        .with_title(title)
        .with_inner_size(tao::dpi::LogicalSize::new(1100.0, 800.0))
        .build(&event_loop)
    {
        Ok(window) => window,
        Err(e) => {
            eprintln!("hangar-view: no pude abrir la ventana: {e}");
            return NO_ENGINE;
        }
    };
    let mut context = WebContext::new(args.data.clone());
    let built = match build(&window, &page, &mut context) {
        // A profile folder another webview holds with other settings, or one that cannot be
        // written, refuses the engine: a folder of this window's own still shows the page.
        Err(e) if args.data.is_some() => {
            eprintln!("hangar-view: la carpeta del perfil no sirvió ({e}); uso una propia");
            context = WebContext::new(Some(spare_folder()));
            build(&window, &page, &mut context)
        }
        built => built,
    };
    let webview = match built {
        Ok(webview) => webview,
        Err(e) => {
            eprintln!("hangar-view: este equipo no tiene el motor web: {e}");
            return NO_ENGINE;
        }
    };
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        // Kept alive for as long as the loop runs.
        let _ = (&webview, &context);
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *flow = ControlFlow::Exit;
        }
    })
}

/// The webview of `page` in `window`.
fn build(window: &Window, page: &Page, context: &mut WebContext) -> wry::Result<WebView> {
    let builder = hangar_view::builder(page, context);
    #[cfg(not(target_os = "linux"))]
    let built = builder.build(window);
    #[cfg(target_os = "linux")]
    let built = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        match window.default_vbox() {
            Some(vbox) => builder.build_gtk(vbox),
            None => builder.build_gtk(window.gtk_window()),
        }
    };
    built
}

/// The command line, in any order.
fn arguments(mut args: impl Iterator<Item = String>) -> Option<Args> {
    let mut file = None;
    let mut url = None;
    let mut title = None;
    let mut data = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--title" => title = Some(args.next()?),
            "--data" => data = Some(PathBuf::from(args.next()?)),
            "--url" => url = Some(args.next()?),
            _ if file.is_none() => file = Some(PathBuf::from(arg)),
            _ => return None,
        }
    }
    let target = match (file, url) {
        (Some(file), None) => Target::File(file),
        (None, Some(url)) if claude_page(&url) => Target::Url(url),
        _ => return None,
    };
    Some(Args { target, title, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_read_in_any_order() {
        let args = |a: &[&str]| arguments(a.iter().map(|s| s.to_string()));
        let file = |f: &str, title: Option<&str>| Args {
            target: Target::File(PathBuf::from(f)),
            title: title.map(str::to_string),
            data: None,
        };
        assert_eq!(args(&["--title", "Paletas", "x.html"]), Some(file("x.html", Some("Paletas"))));
        assert_eq!(args(&["x.html"]), Some(file("x.html", None)));
        assert_eq!(args(&[]), None);
        assert_eq!(args(&["a", "b"]), None);
    }

    #[test]
    fn a_page_in_a_folder_with_spaces_keeps_its_profile_folder() {
        let page = r"C:\Users\Alex Morgan\state\artifacts\pwyp\1\index.html";
        let data = r"C:\Users\Alex Morgan\state\webview\pages";
        let args = arguments([page, "--data", data].map(String::from).into_iter()).unwrap();
        assert_eq!(args.target, Target::File(PathBuf::from(page)));
        assert_eq!(args.data, Some(PathBuf::from(data)));
        assert_eq!(arguments(["--data".to_string()].into_iter()), None, "--data needs a folder");
    }

    #[test]
    fn only_a_claude_ai_page_opens_by_address_and_it_follows_web_pages_only() {
        let args = |a: &[&str]| arguments(a.iter().map(|s| s.to_string()));
        let url = "https://claude.ai/artifact/PWYpHXJTufHU44BDvHySQV";
        assert_eq!(
            args(&["--url", url, "--data", "/s/webview/claude"]),
            Some(Args {
                target: Target::Url(url.into()),
                title: None,
                data: Some(PathBuf::from("/s/webview/claude")),
            })
        );
        assert_eq!(args(&["--url", "https://evil.example/claude.ai/artifact/x"]), None);
        assert_eq!(args(&["--url", "http://claude.ai/artifact/x"]), None, "only https");
        assert_eq!(args(&["--url", "file:///C:/Windows/win.ini"]), None);
        assert_eq!(args(&["x.html", "--url", url]), None, "a file or an address, not both");
        assert!(hangar_view::web_page("https://accounts.google.com/o/oauth2"));
        assert!(!hangar_view::web_page("file:///C:/secret.txt"));
        assert!(!hangar_view::web_page("ms-settings:privacy"));
    }
}
