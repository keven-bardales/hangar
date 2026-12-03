//! Files, review and code for the clients: each worktree's file index and watcher, each
//! session's start commit and viewed marks, and the language servers, answered through
//! `ClientMessage::Code` (see `hangar_proto::code`).
//!
//! Everything here is started on first use and stopped when nobody needs it: a worktree's
//! index and watcher with its first request, a language server with the first request for its
//! language. [`Code::maintain`] drops both once the worktree has no session, and stops a server
//! nobody asked anything for [`LANGUAGE_IDLE`].

use hangar_core::files::{Change, read_dir};
use hangar_files::review::{self, Base};
use hangar_files::watch::{self, Batch, Watcher};
use hangar_files::{FileIndex, Tree, Viewed};
use hangar_lsp::types::{FileEdit, Location, Range};
use hangar_lsp::{Encoding, Error as LspError, Position, Servers};
use hangar_proto::code::{
    CodeAnswer, CodeRequest, Cursor, DECLINED, Edit, FileEdits, Place, Point, READ_LIMIT,
    ReviewBase, ReviewFrom, ReviewedFile, Span, Symbol, TreeRow, UNTRUSTED, WATCH_LIMIT_MS,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

#[path = "code_symbols.rs"]
mod symbols;

/// How long a language server runs without a request before it is stopped.
pub const LANGUAGE_IDLE: Duration = Duration::from_secs(hangar_proto::LANGUAGE_IDLE_SECS);

/// How often [`Code::maintain`] does its work, however often it is called.
const MAINTAIN_EVERY: Duration = Duration::from_secs(5);

/// Watcher batches kept per worktree for [`CodeRequest::Watch`]; a client further behind is
/// told to read everything again.
const BATCHES_KEPT: usize = 64;

/// The bytes looked at to call a file binary, as git does.
const BINARY_PROBE: usize = 8000;

/// A session as this module needs it: its id and its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionAt {
    pub id: String,
    pub cwd: PathBuf,
}

/// One watcher batch, kept for clients that wait for changes.
struct Seen {
    generation: u64,
    paths: BTreeSet<String>,
    git: bool,
    everything: bool,
}

struct Files {
    /// `None` until the first request that needs it, or when the scan failed.
    index: Option<FileIndex>,
    tree: Tree,
    /// The tree's git marks are older than the last change on disk.
    marks_stale: bool,
    generation: u64,
    seen: VecDeque<Seen>,
}

struct Worktree {
    root: PathBuf,
    files: Mutex<Files>,
    changed: Condvar,
    watcher: Mutex<Option<Watcher>>,
    /// The name index behind `#` and the fallback of F12 and hover, built on first use.
    names: Mutex<symbols::Names>,
}

impl Worktree {
    fn files(&self) -> MutexGuard<'_, Files> {
        lock(&self.files)
    }

    fn rel(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.root).ok()?.to_string_lossy().replace('\\', "/");
        (!rel.is_empty()).then_some(rel)
    }

    fn index<'a>(&self, files: &'a mut Files) -> Result<&'a FileIndex, String> {
        if files.index.is_none() {
            let index = FileIndex::scan(&self.root).map_err(|e| format!("{e:#}"))?;
            files.index = Some(index);
        }
        files.index.as_ref().ok_or_else(|| "no file index".to_string())
    }

    /// Takes a watcher batch: the index and the tree forget what changed, and waiting clients
    /// wake.
    fn apply(&self, batch: &Batch) {
        let mut files = self.files();
        let paths: Vec<PathBuf> = batch.paths.iter().cloned().collect();
        if let Some(index) = files.index.as_mut() {
            let refreshed = match batch.overflow {
                true => FileIndex::scan(&self.root).map(|fresh| *index = fresh),
                false => index.refresh(&paths).map(|_| ()),
            };
            if let Err(e) = refreshed {
                eprintln!("hangard: the file index of {} is stale: {e:#}", self.root.display());
                files.index = None;
            }
        }
        if batch.overflow {
            files.tree = fresh_tree(&self.root, &files.tree);
        }
        for path in &paths {
            files.tree.invalidate(path);
            if let Some(parent) = path.parent() {
                files.tree.invalidate(parent);
            }
        }
        files.marks_stale = true;
        files.generation += 1;
        let seen = Seen {
            generation: files.generation,
            paths: paths.iter().filter_map(|p| self.rel(p)).collect(),
            git: batch.git_changed,
            everything: batch.overflow,
        };
        files.seen.push_back(seen);
        while files.seen.len() > BATCHES_KEPT {
            files.seen.pop_front();
        }
        drop(files);
        self.changed.notify_all();
    }
}

/// An empty tree of `root` that keeps what `old` had open.
fn fresh_tree(root: &Path, old: &Tree) -> Tree {
    let mut tree = Tree::new(root);
    tree.set_expanded(old.expanded().cloned().collect::<Vec<_>>());
    tree
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A request that panicked holding the lock left plain data behind; it is still usable.
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct Code {
    /// `<state>/review`: the start commits and the viewed marks.
    store: PathBuf,
    worktrees: Mutex<HashMap<PathBuf, Arc<Worktree>>>,
    servers: Servers,
    idle: Duration,
    /// Held while the start commits or a viewed file is read and written.
    writing: Mutex<()>,
    maintained: Mutex<Option<Instant>>,
}

impl Code {
    /// Language servers found on `PATH`, state kept under `store`.
    pub fn new(store: PathBuf) -> Arc<Code> {
        Code::with_servers(store, Servers::new(), LANGUAGE_IDLE)
    }

    pub fn with_servers(store: PathBuf, servers: Servers, idle: Duration) -> Arc<Code> {
        Arc::new(Code {
            store,
            worktrees: Mutex::new(HashMap::new()),
            servers,
            idle,
            writing: Mutex::new(()),
            maintained: Mutex::new(None),
        })
    }

    /// Answers one request. Blocks on git, the disk and language servers, so it runs on a
    /// thread of its own.
    pub fn handle(
        self: &Arc<Self>,
        request: CodeRequest,
        sessions: &[SessionAt],
    ) -> Result<CodeAnswer, String> {
        match request {
            CodeRequest::Query { worktree, text, limit, recent } => {
                let tree = self.worktree(&worktree, sessions)?;
                let mut files = tree.files();
                let index = tree.index(&mut files)?;
                let recent: Vec<PathBuf> = recent.iter().map(|r| tree.root.join(r)).collect();
                let paths =
                    index.query(&text, limit, &recent).iter().filter_map(|p| tree.rel(p)).collect();
                Ok(CodeAnswer::Files { paths, total: index.len() })
            }
            CodeRequest::Rows { worktree, expanded } => {
                let tree = self.worktree(&worktree, sessions)?;
                Ok(CodeAnswer::Rows { rows: rows(&tree, &expanded) })
            }
            CodeRequest::Read { worktree, path, max_bytes } => {
                let tree = self.worktree(&worktree, sessions)?;
                read(&tree.root.join(path), max_bytes.unwrap_or(READ_LIMIT))
            }
            CodeRequest::Watch { worktree, since, wait_ms } => {
                let tree = self.worktree(&worktree, sessions)?;
                Ok(wait_for_change(&tree, since, Duration::from_millis(wait_ms)))
            }
            CodeRequest::Review { session, base } => self.review(&session, &base, sessions),
            CodeRequest::ReviewFile { session, base, path } => {
                self.review_file(&session, &base, &path, sessions)
            }
            CodeRequest::SetViewed { session, base, path, viewed } => {
                self.set_viewed(&session, &base, &path, viewed, sessions)
            }
            CodeRequest::Definition { cursor } => self.language(&cursor, sessions, Ask::Definition),
            CodeRequest::Implementation { cursor } => {
                self.language(&cursor, sessions, Ask::Implementation)
            }
            CodeRequest::References { cursor, include_declaration } => {
                self.language(&cursor, sessions, Ask::References(include_declaration))
            }
            CodeRequest::Hover { cursor } => self.language(&cursor, sessions, Ask::Hover),
            CodeRequest::Symbols { cursor } => self.language(&cursor, sessions, Ask::Symbols),
            CodeRequest::Rename { cursor, new_name } => {
                self.language(&cursor, sessions, Ask::Rename(new_name))
            }
            CodeRequest::WorkspaceSymbols { worktree, query, limit } => {
                self.workspace_symbols(&worktree, &query, limit, sessions)
            }
            // Served by the daemon, which knows each session's artifacts.
            CodeRequest::Artifact { .. } => Err("los artifacts los sirve el daemon".into()),
            CodeRequest::Trust { worktree, trust } => {
                self.trust_state(&worktree, sessions)?;
                self.servers
                    .trust()
                    .decide(&worktree, trust)
                    .map_err(|e| format!("no pude guardar la respuesta: {e}"))?;
                self.trust_state(&worktree, sessions)
            }
            // A newer window's request: an error answer keeps the connection.
            CodeRequest::Unknown => Err("este hangard no conoce ese pedido".into()),
        }
    }

    /// Whether the repository of a session's worktree may start language servers.
    fn trust_state(&self, worktree: &Path, sessions: &[SessionAt]) -> Result<CodeAnswer, String> {
        if !sessions.iter().any(|s| s.cwd == worktree) {
            return Err(format!("ninguna sesión trabaja en {}", worktree.display()));
        }
        let trust = self.servers.trust();
        Ok(CodeAnswer::Trust {
            trusted: trust.is_trusted(worktree),
            asked: trust.was_asked(worktree),
        })
    }

    /// The worktree a request names, its watcher started on first use. Only a session's own
    /// folder is served, so nothing is watched or indexed that no session works in.
    fn worktree(
        self: &Arc<Self>,
        root: &Path,
        sessions: &[SessionAt],
    ) -> Result<Arc<Worktree>, String> {
        if !sessions.iter().any(|s| s.cwd == root) {
            return Err(format!("ninguna sesión trabaja en {}", root.display()));
        }
        let mut worktrees = lock(&self.worktrees);
        if let Some(found) = worktrees.get(root) {
            return Ok(found.clone());
        }
        let tree = Arc::new(Worktree {
            root: root.to_path_buf(),
            files: Mutex::new(Files {
                index: None,
                tree: Tree::new(root),
                marks_stale: true,
                generation: 1,
                seen: VecDeque::new(),
            }),
            changed: Condvar::new(),
            watcher: Mutex::new(None),
            names: Mutex::new(None),
        });
        let weak = Arc::downgrade(self);
        let at = root.to_path_buf();
        match watch::watch(root, move |batch| on_batch(&weak, &at, &batch)) {
            Ok(watcher) => *lock(&tree.watcher) = Some(watcher),
            // Still served, read fresh on each request instead of kept current.
            Err(e) => eprintln!("hangard: not watching {}: {e:#}", root.display()),
        }
        worktrees.insert(root.to_path_buf(), tree.clone());
        Ok(tree)
    }

    /// Stops what no session needs any more: the watchers and indexes of worktrees with no
    /// session, their language servers, and servers idle for [`LANGUAGE_IDLE`]. Does its work
    /// at most every few seconds however often it is called, on a thread of its own, since a
    /// server can take seconds to shut down.
    pub fn maintain(self: &Arc<Self>, sessions: Vec<SessionAt>) {
        {
            let mut last = lock(&self.maintained);
            if last.is_some_and(|at| at.elapsed() < MAINTAIN_EVERY) {
                return;
            }
            *last = Some(Instant::now());
        }
        let code = self.clone();
        crate::files::background("code upkeep", move || code.maintain_now(&sessions));
    }

    fn maintain_now(&self, sessions: &[SessionAt]) {
        let folders: HashSet<&Path> = sessions.iter().map(|s| s.cwd.as_path()).collect();
        let dropped: Vec<Arc<Worktree>> = {
            let mut worktrees = lock(&self.worktrees);
            let gone: Vec<PathBuf> = worktrees
                .keys()
                .filter(|root| !folders.contains(root.as_path()))
                .cloned()
                .collect();
            gone.iter().filter_map(|root| worktrees.remove(root)).collect()
        };
        for tree in dropped {
            lock(&tree.watcher).take();
        }
        let orphans = self.servers.stop_unless(|root| folders.contains(root));
        let idle = self.servers.stop_idle(self.idle);
        for (root, kind) in orphans.iter().chain(&idle) {
            eprintln!("hangard: stopped {} in {}", kind.name(), root.display());
        }
    }

    /// The language servers running now.
    #[cfg(test)]
    fn running(&self) -> Vec<(PathBuf, hangar_lsp::ServerKind)> {
        self.servers.running()
    }

    #[cfg(test)]
    fn watched(&self) -> Vec<PathBuf> {
        lock(&self.worktrees).keys().cloned().collect()
    }

    // The review.

    fn starts_file(&self) -> PathBuf {
        self.store.join("starts.json")
    }

    fn starts(&self) -> BTreeMap<String, String> {
        std::fs::read(self.starts_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save_starts(&self, starts: &BTreeMap<String, String>) {
        let file = self.starts_file();
        let written = std::fs::create_dir_all(&self.store)
            .and_then(|()| serde_json::to_vec_pretty(starts).map_err(std::io::Error::other))
            .and_then(|bytes| std::fs::write(file.with_extension("json.tmp"), bytes))
            .and_then(|()| std::fs::rename(file.with_extension("json.tmp"), &file));
        if let Err(e) = written {
            eprintln!("hangard: could not save {}: {e}", file.display());
        }
    }

    /// Records the commit a session starts from, the base of "Esta sesión", the first time
    /// the daemon starts it. A later start keeps the first one.
    pub fn record_start(&self, session: &str, cwd: &Path) {
        if self.starts().contains_key(session) {
            return;
        }
        let Some(head) = head_of(cwd) else { return };
        let _writing = lock(&self.writing);
        let mut starts = self.starts();
        if starts.contains_key(session) {
            return;
        }
        starts.insert(session.to_string(), head);
        self.save_starts(&starts);
    }

    /// Forgets a closed session's start commit and viewed marks.
    pub fn forget(&self, session: &str) {
        let _writing = lock(&self.writing);
        let mut starts = self.starts();
        if starts.remove(session).is_some() {
            self.save_starts(&starts);
        }
        let _ = std::fs::remove_dir_all(self.viewed_dir(session));
    }

    fn viewed_dir(&self, session: &str) -> PathBuf {
        self.store.join(file_safe(session))
    }

    fn viewed_file(&self, session: &str, base: &ReviewBase) -> PathBuf {
        let name = match base {
            ReviewBase::Session => "session".to_string(),
            ReviewBase::Uncommitted => "uncommitted".to_string(),
            ReviewBase::Branch => "branch".to_string(),
            ReviewBase::Staged => "staged".to_string(),
            ReviewBase::Commit { sha } => format!("commit-{}", file_safe(sha)),
        };
        self.viewed_dir(session).join(format!("{name}.json"))
    }

    fn base_of(&self, session: &str, base: &ReviewBase) -> (Base, ReviewFrom) {
        match base {
            ReviewBase::Session => match self.starts().get(session) {
                Some(sha) => (Base::Since(sha.clone()), ReviewFrom::SessionStart),
                None => (Base::Branch, ReviewFrom::BranchBase),
            },
            ReviewBase::Uncommitted => (Base::WorkingTree, ReviewFrom::Requested),
            ReviewBase::Branch => (Base::Branch, ReviewFrom::Requested),
            ReviewBase::Staged => (Base::Index, ReviewFrom::Requested),
            ReviewBase::Commit { sha } => (Base::Commit(sha.clone()), ReviewFrom::Requested),
        }
    }

    fn review(
        &self,
        session: &str,
        base: &ReviewBase,
        sessions: &[SessionAt],
    ) -> Result<CodeAnswer, String> {
        let cwd = folder_of(session, sessions)?;
        let (git_base, from) = self.base_of(session, base);
        let loaded = review::load(&cwd, &git_base).map_err(|e| format!("{e:#}"))?;
        let file = self.viewed_file(session, base);
        let marks = {
            let _writing = lock(&self.writing);
            let mut marks = Viewed::load(&file).unwrap_or_default();
            let before = marks.clone();
            marks.prune(&loaded.files);
            if marks != before
                && let Err(e) = marks.save(&file)
            {
                eprintln!("hangard: {e:#}");
            }
            marks
        };
        let files: Vec<ReviewedFile> = loaded
            .files
            .into_iter()
            .map(|diff| ReviewedFile { viewed: marks.is_viewed(&diff), diff })
            .collect();
        let viewed = files.iter().filter(|f| f.viewed).count();
        Ok(CodeAnswer::Review { base: loaded.base, from, files, viewed })
    }

    /// The file as the review list shows it, which is what a viewed mark fingerprints: a file
    /// too large to list in full is marked as listed, so its mark reads back the same way.
    fn listed(
        &self,
        session: &str,
        base: &ReviewBase,
        path: &str,
        sessions: &[SessionAt],
    ) -> Result<(PathBuf, Base, Option<hangar_files::diff::FileDiff>), String> {
        let cwd = folder_of(session, sessions)?;
        let (git_base, _) = self.base_of(session, base);
        let loaded = review::load(&cwd, &git_base).map_err(|e| format!("{e:#}"))?;
        let listed = loaded.files.into_iter().find(|f| f.path == path);
        Ok((cwd, git_base, listed))
    }

    fn review_file(
        &self,
        session: &str,
        base: &ReviewBase,
        path: &str,
        sessions: &[SessionAt],
    ) -> Result<CodeAnswer, String> {
        let (cwd, git_base, listed) = self.listed(session, base, path, sessions)?;
        let Some(listed) = listed else { return Ok(CodeAnswer::File { file: None }) };
        let marks = Viewed::load(&self.viewed_file(session, base)).unwrap_or_default();
        let viewed = marks.is_viewed(&listed);
        let diff = match listed.truncated {
            true => review::file(&cwd, &git_base, path).map_err(|e| format!("{e:#}"))?,
            false => Some(listed),
        };
        Ok(CodeAnswer::File { file: diff.map(|diff| ReviewedFile { diff, viewed }) })
    }

    fn set_viewed(
        &self,
        session: &str,
        base: &ReviewBase,
        path: &str,
        viewed: bool,
        sessions: &[SessionAt],
    ) -> Result<CodeAnswer, String> {
        let (_, _, listed) = self.listed(session, base, path, sessions)?;
        let listed = listed.ok_or_else(|| format!("{path} no tiene cambios en esta revisión"))?;
        let file = self.viewed_file(session, base);
        let _writing = lock(&self.writing);
        let mut marks = Viewed::load(&file).unwrap_or_default();
        marks.set(&listed, viewed);
        marks.save(&file).map_err(|e| format!("{e:#}"))?;
        Ok(CodeAnswer::Viewed { path: path.to_string(), viewed })
    }

    // The language servers.

    fn language(
        self: &Arc<Self>,
        cursor: &Cursor,
        sessions: &[SessionAt],
        ask: Ask,
    ) -> Result<CodeAnswer, String> {
        if !sessions.iter().any(|s| s.cwd == cursor.worktree) {
            return Err(format!("ninguna sesión trabaja en {}", cursor.worktree.display()));
        }
        let path = cursor.worktree.join(&cursor.path);
        let client = match self.servers.for_file(&cursor.worktree, &path) {
            Ok(client) => client,
            // Nothing of an untrusted repository runs. The message is one a window from before
            // trust shows as it is, and one a newer window turns into the question.
            Err(LspError::Untrusted(_)) => {
                let asked = self.servers.trust().was_asked(&cursor.worktree);
                let message = if asked { DECLINED } else { UNTRUSTED };
                return Ok(CodeAnswer::Unavailable {
                    server: None,
                    install: None,
                    message: message.into(),
                });
            }
            Err(error) => {
                // No server installed: the name index still knows where a name is defined.
                let hover = matches!(ask, Ask::Hover);
                if matches!(error, LspError::NotInstalled(_))
                    && matches!(ask, Ask::Definition | Ask::Hover)
                    && let Some(found) = self.by_name(cursor, sessions, hover)
                {
                    return Ok(found);
                }
                return unavailable(error);
            }
        };
        let text = match &cursor.text {
            Some(text) => text.clone(),
            None => std::fs::read_to_string(&path)
                .map_err(|e| format!("no pude leer {}: {e}", path.display()))?,
        };
        let mut texts = Texts::default();
        texts.insert(&path, &text);
        client.open(&path, &text).map_err(|e| e.to_string())?;
        let encoding = client.encoding();
        let at = texts.position(&path, cursor.at, encoding);
        let answer = match ask {
            Ask::Definition => {
                client.definition(&path, at).map(|found| places(found, &mut texts, encoding))
            }
            Ask::Implementation => {
                client.implementation(&path, at).map(|found| places(found, &mut texts, encoding))
            }
            Ask::References(declaration) => client
                .references(&path, at, declaration)
                .map(|found| places(found, &mut texts, encoding)),
            Ask::Hover => client.hover(&path, at).map(|found| CodeAnswer::Hover {
                text: found.as_ref().map(|h| h.text.clone()),
                span: found.and_then(|h| h.range).map(|r| texts.span(&path, r, encoding)),
            }),
            Ask::Symbols => client.document_symbols(&path).map(|found| CodeAnswer::Symbols {
                symbols: found.iter().map(|s| symbol(s, &path, &mut texts, encoding)).collect(),
            }),
            Ask::Rename(name) => {
                client.rename(&path, at, &name).map(|files| edits(files, &mut texts, encoding))
            }
        };
        match answer {
            Ok(answer) => Ok(answer),
            Err(error) => unavailable(error),
        }
    }
}

enum Ask {
    Definition,
    Implementation,
    References(bool),
    Hover,
    Symbols,
    Rename(String),
}

/// A missing server, a file with no language, or a server without the feature is an answer a
/// client shows; anything else is a failure.
fn unavailable(error: LspError) -> Result<CodeAnswer, String> {
    match error {
        LspError::NotInstalled(missing) => Ok(CodeAnswer::Unavailable {
            server: Some(missing.kind.name().to_string()),
            install: Some(missing.hint.to_string()),
            message: missing.to_string(),
        }),
        LspError::NoLanguage(_) | LspError::Unsupported { .. } => {
            Ok(CodeAnswer::Unavailable { server: None, install: None, message: error.to_string() })
        }
        other => Err(other.to_string()),
    }
}

/// Watcher batches land here, from the watcher's thread.
fn on_batch(code: &Weak<Code>, root: &Path, batch: &Batch) {
    let Some(code) = code.upgrade() else { return };
    let tree = lock(&code.worktrees).get(root).cloned();
    if let Some(tree) = tree {
        tree.apply(batch);
    }
    let servers = code.servers.of_worktree(root);
    if servers.is_empty() || batch.paths.is_empty() {
        return;
    }
    // 2 is "changed" and 3 "deleted" in the protocol; a server re-reads either way.
    let changes: Vec<serde_json::Value> = batch
        .paths
        .iter()
        .map(|path| {
            let kind = if path.exists() { 2 } else { 3 };
            json!({"uri": hangar_lsp::types::path_to_uri(path), "type": kind})
        })
        .collect();
    for client in servers {
        let _ = client.notify("workspace/didChangeWatchedFiles", json!({"changes": changes}));
    }
}

fn folder_of(session: &str, sessions: &[SessionAt]) -> Result<PathBuf, String> {
    sessions
        .iter()
        .find(|s| s.id == session)
        .map(|s| s.cwd.clone())
        .ok_or_else(|| hangar_core::control::NOT_FOUND_SESSION.to_string())
}

/// The commit checked out in `cwd`, or `None` outside a repository or before its first commit.
fn head_of(cwd: &Path) -> Option<String> {
    let out = hangar_core::platform::command("git")
        .arg("-C")
        .arg(cwd)
        .args(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !sha.is_empty()).then_some(sha)
}

/// A session id or commit as a file name: anything but letters, digits, `-` and `_` becomes `_`.
fn file_safe(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

fn mark(change: Change) -> &'static str {
    match change {
        Change::Modified => "M",
        Change::Added => "A",
        Change::Deleted => "D",
        Change::Untracked => "U",
    }
}

fn rows(tree: &Worktree, expanded: &[String]) -> Vec<TreeRow> {
    let mut files = tree.files();
    let files = &mut *files;
    files.tree.set_expanded(expanded.iter().map(|rel| tree.root.join(rel)).collect::<Vec<_>>());
    loop {
        let missing = files.tree.missing();
        if missing.is_empty() {
            break;
        }
        for dir in missing {
            files.tree.insert_dir(dir.clone(), read_dir(&dir));
        }
    }
    if files.marks_stale {
        files.tree.set_changes(&hangar_core::files::changes(&tree.root));
        files.marks_stale = false;
    }
    // Greying ignored rows needs the index; a failed scan only loses the grey.
    if let Err(e) = tree.index(files) {
        eprintln!("hangard: no file index for {}: {e}", tree.root.display());
    }
    files
        .tree
        .rows(files.index.as_ref())
        .into_iter()
        .filter_map(|row| {
            Some(TreeRow {
                path: tree.rel(&row.path)?,
                label: row.label,
                depth: row.depth,
                is_dir: row.is_dir,
                expanded: row.expanded,
                change: row.change.map(|c| mark(c).to_string()),
                ignored: row.ignored,
            })
        })
        .collect()
}

/// A file's text, as [`CodeRequest::Read`] answers it.
pub fn read_file(path: &Path, max_bytes: u64) -> Result<CodeAnswer, String> {
    read(path, max_bytes)
}

fn read(path: &Path, max_bytes: u64) -> Result<CodeAnswer, String> {
    let failed = |e: std::io::Error| format!("no pude leer {}: {e}", path.display());
    let file = std::fs::File::open(path).map_err(failed)?;
    let size = file.metadata().map_err(failed)?.len();
    let mut bytes = Vec::new();
    file.take(max_bytes).read_to_end(&mut bytes).map_err(failed)?;
    let binary = bytes.iter().take(BINARY_PROBE).any(|b| *b == 0);
    let text = if binary { String::new() } else { String::from_utf8_lossy(&bytes).into_owned() };
    Ok(CodeAnswer::Text {
        path: path.to_path_buf(),
        text,
        size,
        truncated: size > bytes.len() as u64,
        binary,
    })
}

fn wait_for_change(tree: &Worktree, since: u64, wait: Duration) -> CodeAnswer {
    let wait = wait.min(Duration::from_millis(WATCH_LIMIT_MS));
    let mut files = tree.files();
    if since != 0 && files.generation <= since {
        let deadline = Instant::now() + wait;
        while files.generation <= since {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            files = tree.changed.wait_timeout(files, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
    let generation = files.generation;
    if since == 0 || generation <= since {
        return CodeAnswer::Changed {
            generation,
            paths: Vec::new(),
            git: false,
            everything: false,
        };
    }
    let newer: Vec<&Seen> = files.seen.iter().filter(|s| s.generation > since).collect();
    // A batch the client missed fell out of the list: it can only read everything again.
    let lost = newer.first().is_none_or(|first| first.generation > since + 1);
    let paths: BTreeSet<String> = newer.iter().flat_map(|s| s.paths.iter().cloned()).collect();
    CodeAnswer::Changed {
        generation,
        paths: paths.into_iter().collect(),
        git: newer.iter().any(|s| s.git),
        everything: lost || newer.iter().any(|s| s.everything),
    }
}

/// The lines of the files a language answer points into, read once each, to turn the server's
/// columns into byte offsets.
#[derive(Default)]
struct Texts {
    lines: HashMap<PathBuf, Vec<String>>,
}

impl Texts {
    fn insert(&mut self, path: &Path, text: &str) {
        self.lines.insert(path.to_path_buf(), text.lines().map(str::to_string).collect());
    }

    fn line(&mut self, path: &Path, line: u32) -> Option<&str> {
        if !self.lines.contains_key(path) {
            let text = std::fs::read(path)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default();
            self.insert(path, &text);
        }
        self.lines.get(path)?.get(line as usize).map(String::as_str)
    }

    /// A client's byte column as the server's column.
    fn position(&mut self, path: &Path, at: Point, encoding: Encoding) -> Position {
        let character = match self.line(path, at.line) {
            Some(line) => encoding.column_of(line, at.column as usize),
            None => at.column,
        };
        Position::new(at.line, character)
    }

    /// A server's position as the client's byte column.
    fn point(&mut self, path: &Path, at: Position, encoding: Encoding) -> Point {
        let column = match self.line(path, at.line) {
            Some(line) => u32::try_from(encoding.byte_of(line, at.character)).unwrap_or(u32::MAX),
            None => at.character,
        };
        Point { line: at.line, column }
    }

    fn span(&mut self, path: &Path, range: Range, encoding: Encoding) -> Span {
        Span {
            start: self.point(path, range.start, encoding),
            end: self.point(path, range.end, encoding),
        }
    }
}

fn places(found: Vec<Location>, texts: &mut Texts, encoding: Encoding) -> CodeAnswer {
    let places = found
        .into_iter()
        .map(|l| Place { span: texts.span(&l.path, l.range, encoding), path: l.path })
        .collect();
    CodeAnswer::Places { places }
}

fn symbol(
    found: &hangar_lsp::Symbol,
    path: &Path,
    texts: &mut Texts,
    encoding: Encoding,
) -> Symbol {
    Symbol {
        name: found.name.clone(),
        detail: found.detail.clone(),
        kind: found.kind,
        span: texts.span(path, found.range, encoding),
        name_span: texts.span(path, found.selection, encoding),
        children: found.children.iter().map(|c| symbol(c, path, texts, encoding)).collect(),
    }
}

fn edits(files: Vec<FileEdit>, texts: &mut Texts, encoding: Encoding) -> CodeAnswer {
    let files = files
        .into_iter()
        .map(|file| FileEdits {
            edits: file
                .edits
                .iter()
                .map(|e| Edit {
                    span: texts.span(&file.path, e.range, encoding),
                    text: e.new_text.clone(),
                })
                .collect(),
            path: file.path,
        })
        .collect();
    CodeAnswer::Edits { files }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hangar_lsp::{NotInstalled, ServerKind, fake};
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    /// A throwaway folder in the temp dir, removed when dropped; never the user's own.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir()
                .join(format!("hangard-code-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn repo(name: &str) -> Scratch {
            let scratch = Scratch::new(name);
            scratch.git(&["init", "-q", "-b", "main"]);
            scratch
        }

        fn git(&self, args: &[&str]) -> String {
            let out = Command::new("git")
                .arg("-C")
                .arg(&self.0)
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }

        fn write(&self, rel: &str, text: &str) {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn commit(&self) -> String {
            self.git(&["add", "-A"]);
            self.git(&["commit", "-q", "--allow-empty", "-m", "c"]);
            self.git(&["rev-parse", "HEAD"])
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sessions(cwd: &Path) -> Vec<SessionAt> {
        vec![SessionAt { id: "s1".into(), cwd: cwd.to_path_buf() }]
    }

    fn code(store: &Scratch) -> Arc<Code> {
        let servers = Servers::with_starter(|_, _| Ok(fake::client().0));
        Code::with_servers(store.0.clone(), servers, LANGUAGE_IDLE)
    }

    fn files_of(answer: CodeAnswer) -> Vec<String> {
        match answer {
            CodeAnswer::Files { paths, .. } => paths,
            other => panic!("not files: {other:?}"),
        }
    }

    fn review_of(answer: CodeAnswer) -> (ReviewFrom, Vec<(String, bool)>, usize) {
        match answer {
            CodeAnswer::Review { from, files, viewed, .. } => {
                (from, files.into_iter().map(|f| (f.diff.path, f.viewed)).collect(), viewed)
            }
            other => panic!("not a review: {other:?}"),
        }
    }

    #[test]
    fn quick_open_lists_what_git_keeps_and_refuses_a_folder_with_no_session() {
        let (repo, store) = (Scratch::repo("query"), Scratch::new("store"));
        repo.write(".gitignore", "coverage/\n");
        repo.write("src/cart.service.ts", "export class Cart {}\n");
        repo.write("src/app.ts", "");
        repo.write("coverage/cart.html", "");
        repo.commit();
        let code = code(&store);
        let query = |text: &str| CodeRequest::Query {
            worktree: repo.0.clone(),
            text: text.into(),
            limit: 10,
            recent: vec!["src/app.ts".into()],
        };
        let found = files_of(code.handle(query("cart"), &sessions(&repo.0)).unwrap());
        assert_eq!(found, ["src/cart.service.ts"], "the ignored coverage file is not offered");
        let all = files_of(code.handle(query(""), &sessions(&repo.0)).unwrap());
        assert_eq!(all.first().map(String::as_str), Some("src/app.ts"), "recent files first");
        let elsewhere = code.handle(query("cart"), &sessions(&store.0)).unwrap_err();
        assert!(elsewhere.contains("ninguna sesión"), "{elsewhere}");
    }

    #[test]
    fn rows_open_the_asked_folders_merge_single_ones_and_carry_git_marks() {
        let (repo, store) = (Scratch::repo("rows"), Scratch::new("store"));
        repo.write("src/app/core/cart.ts", "a\n");
        repo.write("README.md", "r\n");
        repo.commit();
        repo.write("src/app/core/cart.ts", "b\n");
        repo.write("src/app/core/new.ts", "n\n");
        let code = code(&store);
        let rows = |expanded: Vec<String>| match code
            .handle(CodeRequest::Rows { worktree: repo.0.clone(), expanded }, &sessions(&repo.0))
            .unwrap()
        {
            CodeAnswer::Rows { rows } => rows,
            other => panic!("not rows: {other:?}"),
        };
        let closed = rows(Vec::new());
        let labels: Vec<&str> = closed.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["src", "README.md"]);
        assert_eq!(closed[0].change.as_deref(), Some("M"), "a change inside rolls up");
        let open = rows(vec!["src".into(), "src/app".into(), "src/app/core".into()]);
        let shown: Vec<(&str, u32, Option<&str>)> =
            open.iter().map(|r| (r.label.as_str(), r.depth, r.change.as_deref())).collect();
        assert_eq!(
            shown,
            [
                ("src/app/core", 0, Some("M")),
                ("cart.ts", 1, Some("M")),
                ("new.ts", 1, Some("U")),
                ("README.md", 0, None),
            ]
        );
        assert_eq!(open[0].path, "src/app/core", "a merged row opens its deepest folder");
    }

    #[test]
    fn a_file_reads_up_to_its_limit_and_a_binary_one_carries_no_text() {
        let (repo, store) = (Scratch::repo("read"), Scratch::new("store"));
        repo.write("a.txt", "hello world\n");
        std::fs::write(repo.0.join("b.bin"), [0u8, 1, 2]).unwrap();
        let code = code(&store);
        let read = |path: &str, max_bytes| {
            code.handle(
                CodeRequest::Read { worktree: repo.0.clone(), path: path.into(), max_bytes },
                &sessions(&repo.0),
            )
        };
        match read("a.txt", Some(5)).unwrap() {
            CodeAnswer::Text { text, size, truncated, binary, .. } => {
                assert_eq!((text.as_str(), size, truncated, binary), ("hello", 12, true, false));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(read("b.bin", None).unwrap(), CodeAnswer::Text { binary: true, .. }));
        assert!(read("missing.txt", None).unwrap_err().contains("no pude leer"));
    }

    #[test]
    fn a_new_file_wakes_a_waiting_client_and_reaches_quick_open() {
        let (repo, store) = (Scratch::repo("watch"), Scratch::new("store"));
        repo.write("a.ts", "");
        repo.commit();
        let code = code(&store);
        let at = sessions(&repo.0);
        let watch = |since, wait_ms| {
            code.handle(CodeRequest::Watch { worktree: repo.0.clone(), since, wait_ms }, &at)
        };
        let CodeAnswer::Changed { generation, .. } = watch(0, 0).unwrap() else { panic!() };
        let query = || CodeRequest::Query {
            worktree: repo.0.clone(),
            text: "brand".into(),
            limit: 5,
            recent: Vec::new(),
        };
        // Read once, so the refresh below is what brings the new file in.
        assert!(files_of(code.handle(query(), &at).unwrap()).is_empty());
        let writer = {
            let path = repo.0.join("brand-new.ts");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                std::fs::write(path, "export const x = 1;\n").unwrap();
            })
        };
        let answer = watch(generation, 10_000).unwrap();
        writer.join().unwrap();
        let CodeAnswer::Changed { generation: after, paths, .. } = answer else { panic!() };
        assert!(after > generation);
        assert!(paths.iter().any(|p| p == "brand-new.ts"), "{paths:?}");
        assert_eq!(files_of(code.handle(query(), &at).unwrap()), ["brand-new.ts"]);
        let quiet = watch(after + 100, 50).unwrap();
        assert!(matches!(quiet, CodeAnswer::Changed { ref paths, .. } if paths.is_empty()));
    }

    #[test]
    fn a_session_review_starts_at_its_first_commit_and_a_changed_file_loses_its_mark() {
        let (repo, store) = (Scratch::repo("review"), Scratch::new("store"));
        repo.write("old.ts", "before\n");
        repo.commit();
        let code = code(&store);
        let at = sessions(&repo.0);
        let review = |code: &Arc<Code>| {
            review_of(
                code.handle(
                    CodeRequest::Review { session: "s1".into(), base: ReviewBase::Session },
                    &at,
                )
                .unwrap(),
            )
        };
        let (from, _, _) = review(&code);
        assert_eq!(from, ReviewFrom::BranchBase, "a session never started falls back");

        code.record_start("s1", &repo.0);
        repo.write("committed.ts", "agent 1\n");
        repo.commit();
        code.record_start("s1", &repo.0);
        repo.write("edited.ts", "agent 2\n");
        let (from, files, viewed) = review(&code);
        assert_eq!(from, ReviewFrom::SessionStart);
        assert_eq!(
            files,
            [("committed.ts".into(), false), ("edited.ts".into(), false)],
            "the commit made after the start is in it; a second start kept the first commit"
        );
        assert_eq!(viewed, 0);

        let set = |path: &str, viewed| CodeRequest::SetViewed {
            session: "s1".into(),
            base: ReviewBase::Session,
            path: path.into(),
            viewed,
        };
        code.handle(set("edited.ts", true), &at).unwrap();
        let (_, files, viewed) = review(&code);
        assert_eq!(files[1], ("edited.ts".into(), true));
        assert_eq!(viewed, 1);

        let restarted = Code::with_servers(store.0.clone(), Servers::new(), LANGUAGE_IDLE);
        assert_eq!(review(&restarted).2, 1, "the mark survives a daemon restart");

        repo.write("edited.ts", "agent 2, again\n");
        let (_, files, viewed) = review(&restarted);
        assert_eq!(files[1], ("edited.ts".into(), false), "changed again, so read again");
        assert_eq!(viewed, 0);

        let other = code.handle(
            CodeRequest::Review { session: "s1".into(), base: ReviewBase::Uncommitted },
            &at,
        );
        let (from, files, _) = review_of(other.unwrap());
        assert_eq!(from, ReviewFrom::Requested);
        assert_eq!(files, [("edited.ts".into(), false)], "uncommitted leaves out the commit");
        let staged = || CodeRequest::Review { session: "s1".into(), base: ReviewBase::Staged };
        let (_, files, _) = review_of(code.handle(staged(), &at).unwrap());
        assert!(files.is_empty(), "nothing staged yet");
        repo.git(&["add", "edited.ts"]);
        let (_, files, _) = review_of(code.handle(staged(), &at).unwrap());
        assert_eq!(files, [("edited.ts".into(), false)], "the index against HEAD");
        let missing = code.handle(set("nothing.ts", true), &at).unwrap_err();
        assert!(missing.contains("no tiene cambios"), "{missing}");

        code.forget("s1");
        assert_eq!(review(&code).0, ReviewFrom::BranchBase, "a closed session forgets its start");
    }

    #[test]
    fn a_truncated_review_file_loads_alone_with_its_mark() {
        let (repo, store) = (Scratch::repo("big"), Scratch::new("store"));
        repo.commit();
        let code = code(&store);
        let at = sessions(&repo.0);
        code.record_start("s1", &repo.0);
        let big: String = (0..review::MAX_FILE_LINES + 5).map(|n| format!("line {n}\n")).collect();
        repo.write("big.txt", &big);
        repo.git(&["add", "big.txt"]);
        let base = ReviewBase::Session;
        let listed = code
            .handle(CodeRequest::Review { session: "s1".into(), base: base.clone() }, &at)
            .unwrap();
        let CodeAnswer::Review { files, .. } = listed else { panic!() };
        assert!(files[0].diff.truncated && files[0].diff.hunks.is_empty());
        let set = CodeRequest::SetViewed {
            session: "s1".into(),
            base: base.clone(),
            path: "big.txt".into(),
            viewed: true,
        };
        code.handle(set, &at).unwrap();
        let alone = code
            .handle(
                CodeRequest::ReviewFile { session: "s1".into(), base, path: "big.txt".into() },
                &at,
            )
            .unwrap();
        let CodeAnswer::File { file: Some(file) } = alone else { panic!() };
        assert!(file.viewed, "the mark set on the listed file reads back on the full one");
        assert_eq!(file.diff.added, review::MAX_FILE_LINES + 5);
        assert!(!file.diff.hunks.is_empty());
    }

    /// The fake server answers about `a.ts` and `b.ts` in its own folder.
    fn fake_worktree() -> PathBuf {
        static WRITTEN: std::sync::Once = std::sync::Once::new();
        let root = fake::root();
        // Tests run in parallel and read these files; they are written once.
        WRITTEN.call_once(|| {
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(root.join("a.ts"), "import { total } from './b';\n").unwrap();
            std::fs::write(
                root.join("b.ts"),
                "// b\n\nexport class Cart {\n    total() {\n        return 1;\n    }\n}\n",
            )
            .unwrap();
        });
        root
    }

    fn cursor(root: &Path, path: &str) -> Cursor {
        Cursor {
            worktree: root.to_path_buf(),
            path: path.into(),
            at: Point { line: 0, column: 9 },
            text: None,
        }
    }

    #[test]
    fn language_requests_reach_the_worktree_s_server_and_come_back_in_bytes() {
        let store = Scratch::new("store");
        let root = fake_worktree();
        let code = code(&store);
        let at = sessions(&root);
        let definition =
            code.handle(CodeRequest::Definition { cursor: cursor(&root, "a.ts") }, &at).unwrap();
        let CodeAnswer::Places { places } = definition else { panic!("{definition:?}") };
        assert_eq!(places.len(), 1);
        assert!(places[0].path.ends_with("b.ts"), "{places:?}");
        assert_eq!(places[0].span.start, Point { line: 3, column: 4 });

        let references = code
            .handle(
                CodeRequest::References {
                    cursor: cursor(&root, "a.ts"),
                    include_declaration: true,
                },
                &at,
            )
            .unwrap();
        assert!(matches!(references, CodeAnswer::Places { ref places } if places.len() == 2));

        let hover = code.handle(CodeRequest::Hover { cursor: cursor(&root, "a.ts") }, &at).unwrap();
        assert!(
            matches!(hover, CodeAnswer::Hover { text: Some(ref t), .. } if t.contains("total")),
            "{hover:?}"
        );

        let symbols =
            code.handle(CodeRequest::Symbols { cursor: cursor(&root, "b.ts") }, &at).unwrap();
        let CodeAnswer::Symbols { symbols } = symbols else { panic!() };
        assert_eq!(symbols[0].name, "Cart");
        assert_eq!(symbols[0].children[0].name, "total");

        let rename = code
            .handle(
                CodeRequest::Rename { cursor: cursor(&root, "a.ts"), new_name: "sum".into() },
                &at,
            )
            .unwrap();
        let CodeAnswer::Edits { files } = rename else { panic!() };
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|f| f.edits[0].text == "sum"));
        assert_eq!(
            std::fs::read_to_string(root.join("a.ts")).unwrap(),
            "import { total } from './b';\n",
            "a rename writes nothing; the client applies it"
        );

        let notes = code.handle(CodeRequest::Hover { cursor: cursor(&root, "notes.md") }, &at);
        assert!(matches!(notes.unwrap(), CodeAnswer::Unavailable { server: None, .. }));
        assert_eq!(code.running(), [(root.clone(), ServerKind::TypeScript)]);
    }

    #[test]
    fn a_column_past_ascii_is_converted_both_ways() {
        let line = "const é = \"ñ\"; total";
        let mut texts = Texts::default();
        let path = Path::new("x.ts");
        texts.insert(path, line);
        let byte = line.find("total").unwrap() as u32;
        let server = texts.position(path, Point { line: 0, column: byte }, Encoding::Utf16);
        assert_eq!(server.character, byte - 2, "é and ñ are two bytes, one UTF-16 unit");
        assert_eq!(texts.point(path, server, Encoding::Utf16), Point { line: 0, column: byte });
    }

    #[test]
    fn a_missing_server_answers_with_what_to_install() {
        let store = Scratch::new("store");
        let root = fake_worktree();
        let servers = Servers::with_starter(|_, kind| {
            Err(LspError::NotInstalled(NotInstalled {
                kind,
                looked_for: vec![kind.name()],
                hint: kind.install_hint(),
            }))
        });
        let code = Code::with_servers(store.0.clone(), servers, LANGUAGE_IDLE);
        // `import` is defined nowhere, so the name index has nothing to offer instead.
        let at_import = Cursor { at: Point { line: 0, column: 0 }, ..cursor(&root, "a.ts") };
        let answer =
            code.handle(CodeRequest::Definition { cursor: at_import }, &sessions(&root)).unwrap();
        let CodeAnswer::Unavailable { server, install, .. } = answer else { panic!("{answer:?}") };
        assert_eq!(server.as_deref(), Some("typescript-language-server"));
        assert_eq!(
            install.as_deref(),
            Some("npm install -g typescript-language-server typescript@6")
        );
    }

    #[test]
    fn an_untrusted_repository_runs_nothing_until_the_user_trusts_it() {
        let store = Scratch::new("store");
        let root = fake_worktree();
        let servers = Servers::with_starter(|_, _| Ok(fake::client().0))
            .with_trust(hangar_lsp::Trust::nobody());
        let code = Code::with_servers(store.0.clone(), servers, LANGUAGE_IDLE);
        let at = sessions(&root);
        let hover = || CodeRequest::Hover { cursor: cursor(&root, "a.ts") };
        let refused = |message: &str| {
            Ok(CodeAnswer::Unavailable { server: None, install: None, message: message.into() })
        };
        assert_eq!(code.handle(hover(), &at), refused(UNTRUSTED));
        assert!(code.running().is_empty(), "refused: no server started");
        let declined = CodeRequest::Trust { worktree: root.clone(), trust: false };
        assert_eq!(
            code.handle(declined, &at),
            Ok(CodeAnswer::Trust { trusted: false, asked: true })
        );
        assert_eq!(code.handle(hover(), &at), refused(DECLINED));
        let trusted = CodeRequest::Trust { worktree: root.clone(), trust: true };
        assert_eq!(code.handle(trusted, &at), Ok(CodeAnswer::Trust { trusted: true, asked: true }));
        let retried = code.handle(hover(), &at).unwrap();
        assert!(matches!(retried, CodeAnswer::Hover { .. }), "{retried:?}");
        assert_eq!(code.running(), [(root.clone(), ServerKind::TypeScript)]);
        let elsewhere = CodeRequest::Trust { worktree: store.0.clone(), trust: true };
        assert!(code.handle(elsewhere, &at).is_err(), "only a session's worktree");
        assert!(code.handle(CodeRequest::Unknown, &at).is_err(), "answered, not dropped");
    }

    fn missing_servers() -> Servers {
        Servers::with_starter(|_, kind| {
            Err(LspError::NotInstalled(NotInstalled {
                kind,
                looked_for: vec![kind.name()],
                hint: kind.install_hint(),
            }))
        })
    }

    #[test]
    fn with_no_server_installed_f12_and_hover_read_the_name_index() {
        let (repo, store) = (Scratch::repo("names"), Scratch::new("store"));
        repo.write(
            "src/lib.rs",
            "/// Adds them.
pub fn add() {}
",
        );
        repo.write(
            "src/main.rs",
            "fn main() {
    add();
}
",
        );
        repo.commit();
        let code = Code::with_servers(store.0.clone(), missing_servers(), LANGUAGE_IDLE);
        let at = sessions(&repo.0);
        let cursor = Cursor {
            worktree: repo.0.clone(),
            path: "src/main.rs".into(),
            at: Point { line: 1, column: 5 },
            text: None,
        };
        let answer = code.handle(CodeRequest::Definition { cursor: cursor.clone() }, &at).unwrap();
        let CodeAnswer::Places { places } = answer else { panic!("{answer:?}") };
        assert_eq!(places.len(), 1);
        assert!(places[0].path.ends_with("src/lib.rs"), "{places:?}");
        assert_eq!(places[0].span.start.line, 1, "the line of `pub fn add`, from 0");
        let hover = code.handle(CodeRequest::Hover { cursor: cursor.clone() }, &at).unwrap();
        let CodeAnswer::Hover { text: Some(text), .. } = hover else { panic!("{hover:?}") };
        assert!(text.contains("pub fn add()") && text.contains("Adds them."), "{text}");
        // A name defined nowhere still says which server to install.
        let nowhere = Cursor { at: Point { line: 0, column: 0 }, ..cursor };
        let answer = code.handle(CodeRequest::Definition { cursor: nowhere }, &at).unwrap();
        assert!(matches!(answer, CodeAnswer::Unavailable { server: Some(_), .. }), "{answer:?}");
    }

    #[test]
    fn workspace_symbols_come_from_the_name_index_when_no_server_runs() {
        let (repo, store) = (Scratch::repo("found"), Scratch::new("store"));
        repo.write(
            "src/cart.rs",
            "pub struct Cart {}
pub fn cart_total() {}
",
        );
        repo.write(
            "src/other.py",
            "def unrelated():
    pass
",
        );
        repo.commit();
        let code = code(&store);
        let ask = |query: &str| CodeRequest::WorkspaceSymbols {
            worktree: repo.0.clone(),
            query: query.into(),
            limit: 10,
        };
        let answer = code.handle(ask("cart"), &sessions(&repo.0)).unwrap();
        let CodeAnswer::Found { symbols, index } = answer else { panic!("{answer:?}") };
        assert!(index, "no server was running, so the index answered");
        let names: Vec<&str> = symbols.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Cart", "cart_total"]);
        assert_eq!(symbols[1].place.span.start.line, 1);
        assert_eq!(symbols[0].container.as_deref(), Some("struct"));
        let answer = code.handle(ask(" "), &sessions(&repo.0)).unwrap();
        assert!(matches!(answer, CodeAnswer::Found { ref symbols, .. } if symbols.is_empty()));
    }

    #[test]
    fn workspace_symbols_ask_the_servers_already_running() {
        let store = Scratch::new("store");
        let root = fake_worktree();
        let code = code(&store);
        let at = sessions(&root);
        code.handle(CodeRequest::Hover { cursor: cursor(&root, "a.ts") }, &at).unwrap();
        let request = CodeRequest::WorkspaceSymbols {
            worktree: root.clone(),
            query: "cart".into(),
            limit: 5,
        };
        let answer = code.handle(request, &at).unwrap();
        let CodeAnswer::Found { symbols, index } = answer else { panic!("{answer:?}") };
        assert!(!index);
        assert_eq!(symbols[0].name, "Cart");
        assert!(symbols[0].place.path.ends_with("b.ts"));
        assert_eq!(symbols[0].place.span.start, Point { line: 2, column: 13 });
    }

    #[test]
    fn an_idle_server_stops_and_a_worktree_without_sessions_is_let_go() {
        let store = Scratch::new("store");
        let root = fake_worktree();
        let servers = Servers::with_starter(|_, _| Ok(fake::client().0));
        let code = Code::with_servers(store.0.clone(), servers, Duration::from_millis(100));
        let at = sessions(&root);
        code.handle(CodeRequest::Hover { cursor: cursor(&root, "a.ts") }, &at).unwrap();
        code.handle(CodeRequest::Watch { worktree: root.clone(), since: 0, wait_ms: 0 }, &at)
            .unwrap();
        code.maintain_now(&at);
        assert_eq!(code.running().len(), 1, "used just now, so it keeps running");
        std::thread::sleep(Duration::from_millis(150));
        code.maintain_now(&at);
        assert!(code.running().is_empty(), "idle past its limit, so it stopped");
        assert_eq!(
            code.watched(),
            std::slice::from_ref(&root),
            "the worktree still has its session"
        );

        code.handle(CodeRequest::Hover { cursor: cursor(&root, "a.ts") }, &at).unwrap();
        code.maintain_now(&[]);
        assert!(code.running().is_empty(), "no session works there any more");
        assert!(code.watched().is_empty());
    }
}
