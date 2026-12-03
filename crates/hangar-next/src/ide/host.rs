//! The editor's language features answered by the daemon: each [`LanguageHost`] call becomes
//! one `hangar_proto::code` request, and its answer is turned into the editor's types on a
//! thread of its own, so a language server that takes seconds never holds a keystroke.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use hangar_editor::glue::{self, LanguageHost, Reply, Request};
use hangar_proto::code::{self as proto, CodeAnswer, CodeRequest, Cursor};

/// What the daemon answered, or why there is no answer.
pub type CodeReply = Result<CodeAnswer, String>;

/// Sends one request to the daemon; the channel receives exactly one reply.
pub type Ask = Arc<dyn Fn(CodeRequest) -> Receiver<CodeReply> + Send + Sync>;

/// Why the daemon started no language server: the repository is not trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The user has not answered the question yet.
    NotAsked,
    /// The user answered "Ahora no".
    Declined,
}

/// The refusal an answer carries. The daemon says it with a known message rather than a kind
/// of its own, so a window from before trust still reads the answer.
pub fn refusal(answer: &CodeAnswer) -> Option<Refusal> {
    match answer {
        CodeAnswer::Unavailable { message, .. } if message == proto::UNTRUSTED => {
            Some(Refusal::NotAsked)
        }
        CodeAnswer::Unavailable { message, .. } if message == proto::DECLINED => {
            Some(Refusal::Declined)
        }
        _ => None,
    }
}

/// The last refusal any language answer carried, for the view to ask the user.
pub type Refused = Arc<Mutex<Option<Refusal>>>;

/// The language features of one worktree, through the daemon.
pub struct DaemonHost {
    pub ask: Ask,
    pub worktree: PathBuf,
    pub refused: Refused,
}

impl DaemonHost {
    fn cursor(&self, request: &Request) -> Cursor {
        Cursor {
            worktree: self.worktree.clone(),
            path: request.path.clone(),
            at: proto::Point { line: request.at.line, column: request.at.column },
            text: request.text.clone(),
        }
    }

    /// Sends `request` and turns the answer into `T` on a thread, so the editor's `poll`
    /// finds it ready.
    fn send<T: Send + 'static>(
        &self,
        request: CodeRequest,
        convert: fn(CodeAnswer) -> Result<T, String>,
    ) -> Reply<T> {
        let answer = (self.ask)(request);
        let refused = self.refused.clone();
        let (tx, rx) = mpsc::channel();
        let spawned =
            std::thread::Builder::new().name("hangar-next language".into()).spawn(move || {
                let reply = answer.recv().unwrap_or_else(|_| Err(LOST.into()));
                if let Some(why) = reply.as_ref().ok().and_then(refusal)
                    && let Ok(mut slot) = refused.lock()
                {
                    *slot = Some(why);
                }
                let _ = tx.send(reply.and_then(convert));
            });
        match spawned {
            Ok(_) => rx,
            Err(e) => glue::ready(Err(format!("No pude preguntarle al servidor: {e}"))),
        }
    }
}

/// The connection to the daemon closed before it answered.
pub const LOST: &str = "Se cortó la conexión con hangard";

impl LanguageHost for DaemonHost {
    fn definition(&self, request: &Request) -> Reply<Vec<glue::Place>> {
        self.send(CodeRequest::Definition { cursor: self.cursor(request) }, places)
    }

    fn implementations(&self, request: &Request) -> Reply<Vec<glue::Place>> {
        self.send(CodeRequest::Implementation { cursor: self.cursor(request) }, places)
    }

    fn references(&self, request: &Request) -> Reply<Vec<glue::Place>> {
        let cursor = self.cursor(request);
        self.send(CodeRequest::References { cursor, include_declaration: true }, places)
    }

    fn hover(&self, request: &Request) -> Reply<Option<String>> {
        self.send(CodeRequest::Hover { cursor: self.cursor(request) }, hover)
    }

    fn symbols(&self, request: &Request) -> Reply<Vec<glue::Symbol>> {
        self.send(CodeRequest::Symbols { cursor: self.cursor(request) }, symbols)
    }

    fn rename(&self, request: &Request, new_name: &str) -> Reply<Vec<glue::FileEdits>> {
        let request =
            CodeRequest::Rename { cursor: self.cursor(request), new_name: new_name.to_string() };
        self.send(request, edits)
    }
}

/// "TypeScript: sin servidor · npm install -g typescript-language-server typescript@6", the
/// line the editor shows when no language server answers.
pub fn unavailable(server: Option<&str>, install: Option<&str>, message: &str) -> String {
    match (server, install) {
        (Some(server), Some(install)) => format!("{server}: sin servidor · {install}"),
        (Some(server), None) => format!("{server}: sin servidor"),
        _ => message.to_string(),
    }
}

fn other(answer: CodeAnswer) -> String {
    match answer {
        CodeAnswer::Unavailable { server, install, message } => {
            unavailable(server.as_deref(), install.as_deref(), &message)
        }
        other => format!("Respuesta inesperada de hangard: {other:?}"),
    }
}

fn point(p: proto::Point) -> glue::Point {
    glue::Point { line: p.line, column: p.column }
}

fn span(s: proto::Span) -> glue::Span {
    glue::Span { start: point(s.start), end: point(s.end) }
}

pub fn places(answer: CodeAnswer) -> Result<Vec<glue::Place>, String> {
    match answer {
        CodeAnswer::Places { places } => Ok(places
            .into_iter()
            .map(|p| glue::Place { path: p.path, span: span(p.span) })
            .collect()),
        other_answer => Err(other(other_answer)),
    }
}

pub fn hover(answer: CodeAnswer) -> Result<Option<String>, String> {
    match answer {
        CodeAnswer::Hover { text, .. } => Ok(text.filter(|t| !t.trim().is_empty())),
        other_answer => Err(other(other_answer)),
    }
}

fn symbol(s: proto::Symbol) -> glue::Symbol {
    glue::Symbol {
        name: s.name,
        detail: s.detail,
        kind: s.kind,
        span: span(s.span),
        name_span: span(s.name_span),
        children: s.children.into_iter().map(symbol).collect(),
    }
}

pub fn symbols(answer: CodeAnswer) -> Result<Vec<glue::Symbol>, String> {
    match answer {
        CodeAnswer::Symbols { symbols } => Ok(symbols.into_iter().map(symbol).collect()),
        other_answer => Err(other(other_answer)),
    }
}

pub fn edits(answer: CodeAnswer) -> Result<Vec<glue::FileEdits>, String> {
    match answer {
        CodeAnswer::Edits { files } => Ok(files
            .into_iter()
            .map(|f| glue::FileEdits {
                path: f.path,
                edits: f
                    .edits
                    .into_iter()
                    .map(|e| glue::Edit { span: span(e.span), text: e.text })
                    .collect(),
            })
            .collect()),
        other_answer => Err(other(other_answer)),
    }
}

/// A path of the worktree as the daemon sends it (relative, `/` between parts) made absolute.
pub fn absolute(worktree: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() { path.to_path_buf() } else { worktree.join(path) }
}

/// The path relative to the worktree with `/` between parts, as quick open's recent list
/// and the tree name files; `None` for a file outside it.
pub fn relative(worktree: &Path, path: &Path) -> Option<String> {
    let rest = path.strip_prefix(worktree).ok()?;
    let parts: Vec<String> =
        rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn sp(line: u32) -> proto::Span {
        proto::Span {
            start: proto::Point { line, column: 2 },
            end: proto::Point { line, column: 6 },
        }
    }

    /// A daemon that records each request and answers with `answer`.
    fn fake(answer: CodeAnswer) -> (Ask, Arc<Mutex<Vec<CodeRequest>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let ask: Ask = Arc::new(move |request| {
            log.lock().map(|mut l| l.push(request)).ok();
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(Ok(answer.clone()));
            rx
        });
        (ask, seen)
    }

    #[test]
    fn an_answer_refused_for_trust_is_noted_for_the_view() {
        let message = proto::UNTRUSTED.to_string();
        let (ask, _) = fake(CodeAnswer::Unavailable { server: None, install: None, message });
        let host = DaemonHost { ask, worktree: "/w".into(), refused: Refused::default() };
        let got = host.hover(&request()).recv().expect("a reply");
        assert_eq!(got, Err(proto::UNTRUSTED.to_string()), "shown as the daemon says it");
        assert_eq!(*host.refused.lock().unwrap(), Some(Refusal::NotAsked));
    }

    fn request() -> Request {
        Request {
            path: PathBuf::from("/w/src/cart.ts"),
            at: glue::Point { line: 3, column: 9 },
            text: Some("unsaved".into()),
        }
    }

    #[test]
    fn a_definition_asks_the_daemon_with_the_worktree_and_comes_back_as_places() {
        let answer = CodeAnswer::Places {
            places: vec![proto::Place { path: "/w/src/types.ts".into(), span: sp(8) }],
        };
        let (ask, seen) = fake(answer);
        let host = DaemonHost { ask, worktree: "/w".into(), refused: Refused::default() };
        let got = host.definition(&request()).recv().expect("a reply");
        assert_eq!(
            got,
            Ok(vec![glue::Place {
                path: "/w/src/types.ts".into(),
                span: glue::Span {
                    start: glue::Point { line: 8, column: 2 },
                    end: glue::Point { line: 8, column: 6 },
                },
            }])
        );
        let sent = seen.lock().expect("log").clone();
        assert_eq!(
            sent,
            [CodeRequest::Definition {
                cursor: Cursor {
                    worktree: "/w".into(),
                    path: "/w/src/cart.ts".into(),
                    at: proto::Point { line: 3, column: 9 },
                    text: Some("unsaved".into()),
                },
            }]
        );
    }

    #[test]
    fn no_server_reads_as_the_install_line() {
        let answer = CodeAnswer::Unavailable {
            server: Some("TypeScript".into()),
            install: Some("npm install -g typescript-language-server typescript@6".into()),
            message: "no server".into(),
        };
        let (ask, _) = fake(answer);
        let host = DaemonHost { ask, worktree: "/w".into(), refused: Refused::default() };
        assert_eq!(
            host.references(&request()).recv().expect("a reply"),
            Err(
                "TypeScript: sin servidor · npm install -g typescript-language-server typescript@6"
                    .into()
            )
        );
    }

    #[test]
    fn rename_and_outline_answers_convert_with_their_nesting() {
        let (ask, _) = fake(CodeAnswer::Edits {
            files: vec![proto::FileEdits {
                path: "/w/a.rs".into(),
                edits: vec![proto::Edit { span: sp(1), text: "entry".into() }],
            }],
        });
        let host = DaemonHost { ask, worktree: "/w".into(), refused: Refused::default() };
        let files = host.rename(&request(), "entry").recv().expect("reply").expect("edits");
        assert_eq!(files[0].path, PathBuf::from("/w/a.rs"));
        assert_eq!(files[0].edits[0].text, "entry");
        let inner = proto::Symbol {
            name: "total".into(),
            detail: None,
            kind: 6,
            span: sp(4),
            name_span: sp(4),
            children: vec![],
        };
        let outer = proto::Symbol { name: "Cart".into(), kind: 5, children: vec![inner], ..sym() };
        let got = symbols(CodeAnswer::Symbols { symbols: vec![outer] }).expect("symbols");
        assert_eq!(got[0].children[0].name, "total");
    }

    fn sym() -> proto::Symbol {
        proto::Symbol {
            name: String::new(),
            detail: None,
            kind: 0,
            span: sp(0),
            name_span: sp(0),
            children: vec![],
        }
    }

    #[test]
    fn a_lost_connection_is_an_error_not_a_hang() {
        let ask: Ask = Arc::new(|_| mpsc::channel().1);
        let host = DaemonHost { ask, worktree: "/w".into(), refused: Refused::default() };
        assert_eq!(host.hover(&request()).recv().expect("a reply"), Err(LOST.into()));
    }

    #[test]
    fn paths_turn_relative_with_slashes_and_back() {
        let root = Path::new("/w");
        assert_eq!(relative(root, Path::new("/w/src/a.rs")), Some("src/a.rs".into()));
        assert_eq!(relative(root, Path::new("/other/a.rs")), None);
        assert_eq!(absolute(root, Path::new("src/a.rs")), PathBuf::from("/w/src/a.rs"));
    }
}
