//! One running language server: its process, the thread that reads its answers, and the
//! requests Hangar sends it.
//!
//! Every call blocks the calling thread until the server answers or the timeout passes, so a
//! client calls these from a worker thread (the daemon's, or `gio::spawn_blocking` in the GTK
//! window), never from the thread that draws.

use crate::discovery::{Language, NotInstalled, ServerSpec};
use crate::rpc;
use crate::types::{self, Encoding, FileEdit, Hover, Location, Position, Symbol, WorkspaceSymbol};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long an ordinary request may take. A definition or hover past this is useless to
/// someone waiting on a click, and a server still indexing answers sooner with nothing.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// `initialize` waits longer: rust-analyzer runs `cargo metadata` before it answers.
pub const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(60);

/// Notifications kept while nobody reads them; older ones are dropped, not buffered forever.
const NOTIFICATION_QUEUE: usize = 256;

/// Lines of the server's stderr kept, to say why it died when it does.
const STDERR_LINES: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file's language has no server Hangar knows.
    NoLanguage(PathBuf),
    NotInstalled(NotInstalled),
    /// The repository at this root was not trusted to run its language servers.
    Untrusted(PathBuf),
    /// The process could not be started.
    Start(String),
    /// The server is gone; `stderr` holds its last lines, when it wrote any.
    Exited {
        stderr: String,
    },
    Timeout {
        method: String,
    },
    /// The server does not offer this request in its capabilities.
    Unsupported {
        method: String,
    },
    /// The server answered with an error.
    Server {
        code: i64,
        message: String,
    },
    Io(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoLanguage(path) => write!(f, "no language server reads {}", path.display()),
            Error::NotInstalled(missing) => missing.fmt(f),
            Error::Untrusted(root) => {
                write!(f, "{} is not trusted to run language servers", root.display())
            }
            Error::Start(why) => write!(f, "the language server did not start: {why}"),
            Error::Exited { stderr } if stderr.is_empty() => {
                write!(f, "the language server exited")
            }
            Error::Exited { stderr } => write!(f, "the language server exited: {stderr}"),
            Error::Timeout { method } => write!(f, "the language server did not answer {method}"),
            Error::Unsupported { method } => {
                write!(f, "the language server does not support {method}")
            }
            Error::Server { code, message } => write!(f, "language server error {code}: {message}"),
            Error::Io(why) => write!(f, "talking to the language server failed: {why}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Something the server said on its own: diagnostics, progress, log messages.
#[derive(Clone, Debug, PartialEq)]
pub struct Notification {
    pub method: String,
    pub params: Value,
}

type Reply = Result<Value>;

/// What the reader thread and the callers share.
struct Shared {
    writer: Mutex<Box<dyn Write + Send>>,
    pending: Mutex<HashMap<i64, Sender<Reply>>>,
    next_id: AtomicI64,
    alive: AtomicBool,
    stderr: Mutex<VecDeque<String>>,
}

impl Shared {
    fn send(&self, message: &Value) -> Result<()> {
        let mut writer = lock(&self.writer);
        rpc::write_message(&mut *writer, message).map_err(|e| Error::Io(e.to_string()))
    }

    fn exited(&self) -> Error {
        let lines: Vec<String> = lock(&self.stderr).iter().cloned().collect();
        Error::Exited { stderr: lines.join("\n") }
    }
}

/// The server's command, in `root`. On Windows a program named without a folder is otherwise
/// looked for in the current folder first, so a repository's `node.bat` would run in place of
/// Node when npm's `.cmd` wrapper starts it.
fn command(spec: &ServerSpec, root: &Path) -> std::process::Command {
    let mut command = hangar_core::platform::command(&spec.program);
    command.args(&spec.args).current_dir(root);
    if cfg!(windows) {
        command.env("NoDefaultCurrentDirectoryInExePath", "1");
    }
    command
}

/// A poisoned lock only means another thread panicked mid-call; the data is still usable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Client {
    shared: Arc<Shared>,
    child: Mutex<Option<Child>>,
    root: PathBuf,
    capabilities: Value,
    encoding: Encoding,
    /// Open documents and the version last sent for each.
    documents: Mutex<HashMap<PathBuf, i32>>,
    notifications: Mutex<Receiver<Notification>>,
    timeout: Duration,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("root", &self.root)
            .field("alive", &self.is_alive())
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Starts a server process in `root` and runs the `initialize` handshake.
    pub fn start(spec: &ServerSpec, root: &Path) -> Result<Client> {
        let mut child = command(spec, root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Start(format!("{}: {e}", spec.program.display())))?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return Err(Error::Start("the process has no standard streams".into()));
        };
        Client::connect(
            Box::new(stdout),
            Box::new(stdin),
            Some(Box::new(stderr)),
            root,
            Some(child),
        )
    }

    /// Runs the handshake over any pair of streams; `start` passes a process's, tests pass pipes.
    pub fn connect(
        reader: Box<dyn Read + Send>,
        writer: Box<dyn Write + Send>,
        stderr: Option<Box<dyn Read + Send>>,
        root: &Path,
        child: Option<Child>,
    ) -> Result<Client> {
        let shared = Arc::new(Shared {
            writer: Mutex::new(writer),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            alive: AtomicBool::new(true),
            stderr: Mutex::new(VecDeque::new()),
        });
        let (notify, notifications) = mpsc::sync_channel(NOTIFICATION_QUEUE);
        let for_reader = shared.clone();
        std::thread::Builder::new()
            .name("hangar-lsp-reader".into())
            .spawn(move || read_loop(BufReader::new(reader), &for_reader, &notify))
            .map_err(|e| Error::Start(format!("reader thread: {e}")))?;
        if let Some(stderr) = stderr {
            let for_stderr = shared.clone();
            // The server's log has to be drained or a chatty server blocks on a full pipe.
            let _ = std::thread::Builder::new()
                .name("hangar-lsp-stderr".into())
                .spawn(move || keep_stderr(BufReader::new(stderr), &for_stderr));
        }

        let mut client = Client {
            shared,
            child: Mutex::new(child),
            root: root.to_path_buf(),
            capabilities: Value::Null,
            encoding: Encoding::Utf16,
            documents: Mutex::new(HashMap::new()),
            notifications: Mutex::new(notifications),
            timeout: REQUEST_TIMEOUT,
        };
        let result =
            client.request_with("initialize", initialize_params(root), INITIALIZE_TIMEOUT)?;
        client.capabilities = result.get("capabilities").cloned().unwrap_or(Value::Null);
        client.encoding = Encoding::from_capabilities(&client.capabilities);
        client.notify("initialized", json!({}))?;
        Ok(client)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn capabilities(&self) -> &Value {
        &self.capabilities
    }

    /// How the server counts columns; convert with `Encoding::column_of` and `byte_of`.
    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    pub fn is_alive(&self) -> bool {
        self.shared.alive.load(Ordering::SeqCst)
    }

    /// Whether the server offers a capability such as `definitionProvider`.
    pub fn supports(&self, provider: &str) -> bool {
        match self.capabilities.get(provider) {
            Some(Value::Bool(on)) => *on,
            Some(Value::Null) | None => false,
            Some(_) => true,
        }
    }

    /// Everything the server said on its own since the last call, oldest first.
    pub fn notifications(&self) -> Vec<Notification> {
        lock(&self.notifications).try_iter().collect()
    }

    /// Sends any request and waits for its result.
    pub fn request(&self, method: &str, params: Value) -> Result<Value> {
        self.request_with(method, params, self.timeout)
    }

    fn request_with(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        if !self.is_alive() {
            return Err(self.shared.exited());
        }
        let id = self.shared.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        lock(&self.shared.pending).insert(id, tx);
        // The reader may have drained `pending` between the check above and the insert.
        if !self.is_alive() {
            lock(&self.shared.pending).remove(&id);
            return Err(self.shared.exited());
        }
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        if let Err(e) = self.shared.send(&message) {
            lock(&self.shared.pending).remove(&id);
            return Err(e);
        }
        match rx.recv_timeout(timeout) {
            Ok(reply) => reply,
            Err(RecvTimeoutError::Timeout) => {
                lock(&self.shared.pending).remove(&id);
                let _ = self.notify("$/cancelRequest", json!({"id": id}));
                Err(Error::Timeout { method: method.to_string() })
            }
            Err(RecvTimeoutError::Disconnected) => Err(self.shared.exited()),
        }
    }

    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.shared.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    /// Tells the server a file's current text: `didOpen` the first time, `didChange` with the
    /// whole text after that. Call it before asking about a file the user is editing.
    pub fn open(&self, path: &Path, text: &str) -> Result<()> {
        let uri = types::path_to_uri(path);
        let mut documents = lock(&self.documents);
        match documents.get_mut(path) {
            Some(version) => {
                *version += 1;
                let version = *version;
                drop(documents);
                self.notify(
                    "textDocument/didChange",
                    json!({
                        "textDocument": {"uri": uri, "version": version},
                        "contentChanges": [{"text": text}],
                    }),
                )
            }
            None => {
                documents.insert(path.to_path_buf(), 1);
                drop(documents);
                let language = Language::of(path).map(Language::id).unwrap_or("plaintext");
                self.notify(
                    "textDocument/didOpen",
                    json!({"textDocument": {
                        "uri": uri, "languageId": language, "version": 1, "text": text,
                    }}),
                )
            }
        }
    }

    pub fn close(&self, path: &Path) -> Result<()> {
        if lock(&self.documents).remove(path).is_none() {
            return Ok(());
        }
        self.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": types::path_to_uri(path)}}),
        )
    }

    pub fn saved(&self, path: &Path) -> Result<()> {
        self.notify(
            "textDocument/didSave",
            json!({"textDocument": {"uri": types::path_to_uri(path)}}),
        )
    }

    fn at(&self, provider: &str, method: &str, path: &Path, at: Position) -> Result<Value> {
        if !self.supports(provider) {
            return Err(Error::Unsupported { method: method.to_string() });
        }
        self.request(method, position_params(path, at))
    }

    /// Where the name under the cursor is defined, possibly in another file.
    pub fn definition(&self, path: &Path, at: Position) -> Result<Vec<Location>> {
        let found = self.at("definitionProvider", "textDocument/definition", path, at)?;
        Ok(types::locations(&found))
    }

    /// Where a type is defined, for a variable whose type lives elsewhere.
    pub fn type_definition(&self, path: &Path, at: Position) -> Result<Vec<Location>> {
        let found = self.at("typeDefinitionProvider", "textDocument/typeDefinition", path, at)?;
        Ok(types::locations(&found))
    }

    pub fn implementation(&self, path: &Path, at: Position) -> Result<Vec<Location>> {
        let found = self.at("implementationProvider", "textDocument/implementation", path, at)?;
        Ok(types::locations(&found))
    }

    /// Every use of the name under the cursor, with its declaration when asked.
    pub fn references(
        &self,
        path: &Path,
        at: Position,
        include_declaration: bool,
    ) -> Result<Vec<Location>> {
        if !self.supports("referencesProvider") {
            return Err(Error::Unsupported { method: "textDocument/references".into() });
        }
        let mut params = position_params(path, at);
        params["context"] = json!({"includeDeclaration": include_declaration});
        Ok(types::locations(&self.request("textDocument/references", params)?))
    }

    pub fn hover(&self, path: &Path, at: Position) -> Result<Option<Hover>> {
        let found = self.at("hoverProvider", "textDocument/hover", path, at)?;
        Ok(types::hover(&found))
    }

    /// The file's outline, nested when the server supports it.
    pub fn document_symbols(&self, path: &Path) -> Result<Vec<Symbol>> {
        if !self.supports("documentSymbolProvider") {
            return Err(Error::Unsupported { method: "textDocument/documentSymbol".into() });
        }
        let params = json!({"textDocument": {"uri": types::path_to_uri(path)}});
        Ok(types::symbols(&self.request("textDocument/documentSymbol", params)?))
    }

    /// Symbols anywhere in the workspace whose name matches `query`.
    pub fn workspace_symbols(&self, query: &str) -> Result<Vec<WorkspaceSymbol>> {
        if !self.supports("workspaceSymbolProvider") {
            return Err(Error::Unsupported { method: "workspace/symbol".into() });
        }
        let found = self.request("workspace/symbol", json!({"query": query}))?;
        Ok(types::workspace_symbols(&found))
    }

    /// The edits that rename the symbol under the cursor in every file. Nothing is written:
    /// the caller shows them, then applies them with `types::apply_edits`.
    pub fn rename(&self, path: &Path, at: Position, new_name: &str) -> Result<Vec<FileEdit>> {
        if !self.supports("renameProvider") {
            return Err(Error::Unsupported { method: "textDocument/rename".into() });
        }
        let mut params = position_params(path, at);
        params["newName"] = json!(new_name);
        Ok(types::workspace_edit(&self.request("textDocument/rename", params)?))
    }

    /// Asks the server to stop, then makes sure its process is gone.
    pub fn shutdown(&self) {
        if self.is_alive() {
            let _ = self.request_with("shutdown", Value::Null, Duration::from_secs(2));
            let _ = self.notify("exit", Value::Null);
        }
        let Some(mut child) = lock(&self.child).take() else { return };
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn position_params(path: &Path, at: Position) -> Value {
    json!({"textDocument": {"uri": types::path_to_uri(path)}, "position": at.to_json()})
}

fn initialize_params(root: &Path) -> Value {
    let uri = types::path_to_uri(root);
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    json!({
        "processId": std::process::id(),
        "clientInfo": {"name": "hangar"},
        "rootUri": uri,
        "workspaceFolders": [{"uri": uri, "name": name}],
        "capabilities": {
            "general": {"positionEncodings": ["utf-8", "utf-16"]},
            "workspace": {"workspaceFolders": true, "configuration": true, "symbol": {}},
            "window": {"workDoneProgress": true},
            "textDocument": {
                "synchronization": {"didSave": true},
                "definition": {"linkSupport": true},
                "typeDefinition": {"linkSupport": true},
                "implementation": {"linkSupport": true},
                "references": {},
                "hover": {"contentFormat": ["markdown", "plaintext"]},
                "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
                "rename": {},
                "publishDiagnostics": {},
            },
        },
    })
}

fn read_loop(mut reader: impl BufRead, shared: &Shared, notify: &SyncSender<Notification>) {
    while let Ok(Some(message)) = rpc::read_message(&mut reader) {
        let method = message.get("method").and_then(Value::as_str).map(str::to_string);
        match (method, message.get("id")) {
            (Some(method), Some(id)) => answer_server(shared, &method, id, &message),
            (Some(method), None) => {
                let params = message.get("params").cloned().unwrap_or(Value::Null);
                // A full queue drops the newest: diagnostics are resent on the next change.
                let _ = notify.try_send(Notification { method, params });
            }
            (None, Some(id)) => {
                let Some(id) = id.as_i64() else { continue };
                let Some(tx) = lock(&shared.pending).remove(&id) else { continue };
                let reply = match message.get("error") {
                    Some(error) => Err(Error::Server {
                        code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                        message: error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    }),
                    None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                };
                let _ = tx.send(reply);
            }
            (None, None) => {}
        }
    }
    shared.alive.store(false, Ordering::SeqCst);
    let error = shared.exited();
    for (_, tx) in lock(&shared.pending).drain() {
        let _ = tx.send(Err(error.clone()));
    }
}

/// Requests a server sends the client. Hangar has no settings to give, so configuration is
/// answered with one `null` per item and everything else with an empty success.
fn answer_server(shared: &Shared, method: &str, id: &Value, message: &Value) {
    let result = match method {
        "workspace/configuration" => {
            let count = message
                .get("params")
                .and_then(|p| p.get("items"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Value::Array(vec![Value::Null; count])
        }
        _ => Value::Null,
    };
    let _ = shared.send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
}

fn keep_stderr(reader: impl BufRead, shared: &Shared) {
    for line in reader.lines() {
        let Ok(line) = line else { break };
        let mut kept = lock(&shared.stderr);
        if kept.len() == STDERR_LINES {
            kept.pop_front();
        }
        kept.push_back(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;

    #[test]
    fn a_server_never_looks_for_programs_in_the_repository_on_windows() {
        let spec = ServerSpec {
            kind: crate::ServerKind::TypeScript,
            program: PathBuf::from("typescript-language-server.cmd"),
            args: vec!["--stdio".into()],
        };
        let command = command(&spec, Path::new("/w/repo"));
        let set = command
            .get_envs()
            .any(|(k, v)| k == "NoDefaultCurrentDirectoryInExePath" && v == Some("1".as_ref()));
        assert_eq!(set, cfg!(windows));
        assert_eq!(command.get_current_dir(), Some(Path::new("/w/repo")));
    }

    #[test]
    fn the_handshake_negotiates_utf8_and_answers_the_servers_own_request() {
        let (client, log) = fake::client();
        assert_eq!(client.encoding(), Encoding::Utf8);
        assert!(client.supports("definitionProvider"));
        assert!(!client.supports("implementationProvider"));
        let seen = log.wait_for(|m| m.get("id") == Some(&json!("cfg-1")));
        assert_eq!(seen["result"], json!([null, null]), "one null per configuration item");
        let init = log.wait_for(|m| m["method"] == "initialize");
        assert_eq!(init["params"]["capabilities"]["general"]["positionEncodings"][0], "utf-8");
        log.wait_for(|m| m["method"] == "initialized");
    }

    #[test]
    fn opening_twice_sends_open_then_a_full_change_with_the_next_version() {
        let (client, log) = fake::client();
        let path = client.root().join("a.ts");
        client.open(&path, "let a = 1;").unwrap();
        client.open(&path, "let a = 2;").unwrap();
        let opened = log.wait_for(|m| m["method"] == "textDocument/didOpen");
        assert_eq!(opened["params"]["textDocument"]["languageId"], "typescript");
        assert_eq!(opened["params"]["textDocument"]["version"], 1);
        let changed = log.wait_for(|m| m["method"] == "textDocument/didChange");
        assert_eq!(changed["params"]["textDocument"]["version"], 2);
        assert_eq!(changed["params"]["contentChanges"][0]["text"], "let a = 2;");
        client.close(&path).unwrap();
        log.wait_for(|m| m["method"] == "textDocument/didClose");
    }

    #[test]
    fn navigation_requests_return_locations_in_other_files() {
        let (client, _log) = fake::client();
        let a = client.root().join("a.ts");
        let definition = client.definition(&a, Position::new(0, 9)).unwrap();
        assert_eq!(definition[0].path, client.root().join("b.ts"));
        assert_eq!(definition[0].range.start, Position::new(3, 4));
        let references = client.references(&a, Position::new(0, 9), true).unwrap();
        assert_eq!(references.len(), 2);
        let hover = client.hover(&a, Position::new(0, 9)).unwrap().unwrap();
        assert_eq!(hover.text, "```ts\nfunction total(): number\n```");
        let outline = client.document_symbols(&a).unwrap();
        assert_eq!(outline[0].name, "Cart");
        assert_eq!(outline[0].children[0].name, "total");
        let edits = client.rename(&a, Position::new(0, 9), "sum").unwrap();
        assert_eq!(edits.len(), 2, "both files change");
        assert!(edits.iter().all(|f| f.edits[0].new_text == "sum"));
    }

    #[test]
    fn a_missing_capability_is_unsupported_not_an_empty_answer() {
        let (client, _log) = fake::client();
        assert_eq!(
            client.implementation(&client.root().join("a.ts"), Position::new(0, 9)).unwrap_err(),
            Error::Unsupported { method: "textDocument/implementation".into() }
        );
    }

    #[test]
    fn workspace_symbols_come_back_with_their_place() {
        let (client, _log) = fake::client();
        let found = client.workspace_symbols("cart").unwrap();
        assert_eq!(found[0].name, "Cart");
        assert_eq!(found[0].location.path, client.root().join("b.ts"));
        assert_eq!(found[0].location.range.start, Position::new(2, 13));
    }

    #[test]
    fn server_errors_and_notifications_reach_the_caller() {
        let (client, _log) = fake::client();
        let error = client.request("test/unknown", Value::Null).unwrap_err();
        assert_eq!(error, Error::Server { code: -32601, message: "no such method".into() });
        client.open(&client.root().join("a.ts"), "x").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut found = Vec::new();
        while found.is_empty() && Instant::now() < deadline {
            found = client.notifications();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(found[0].method, "textDocument/publishDiagnostics");
    }

    #[test]
    fn an_unanswered_request_times_out_and_is_cancelled() {
        let (mut client, log) = fake::client();
        client.timeout = Duration::from_millis(200);
        let error = client.request("test/hang", Value::Null).unwrap_err();
        assert_eq!(error, Error::Timeout { method: "test/hang".into() });
        log.wait_for(|m| m["method"] == "$/cancelRequest");
        client.timeout = REQUEST_TIMEOUT;
        assert!(client.document_symbols(&client.root().join("a.ts")).is_ok(), "still usable");
    }

    #[test]
    fn after_shutdown_every_request_says_the_server_exited() {
        let (client, log) = fake::client();
        client.shutdown();
        log.wait_for(|m| m["method"] == "exit");
        let deadline = Instant::now() + Duration::from_secs(5);
        while client.is_alive() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!client.is_alive());
        let error = client.definition(&client.root().join("a.ts"), Position::new(0, 0));
        assert!(matches!(error, Err(Error::Exited { .. })), "{error:?}");
    }
}
