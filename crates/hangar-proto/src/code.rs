//! The requests about a session's files, its review and its code: quick open, the explorer's
//! rows, reading a file, waiting for changes on disk, the "Revisión" view with its viewed
//! marks, and the language servers (definition, references, hover, outline, rename).
//!
//! A client sends [`crate::ClientMessage::Code`] with one [`CodeRequest`]; the daemon answers
//! with one [`crate::DaemonMessage::Code`] carrying the same `id` and a [`CodeAnswer`], or with
//! a failed [`crate::DaemonMessage::Done`] when the request cannot be answered at all (no such
//! session, a folder no session works in, git failing). Each request runs on a thread of its
//! own in the daemon, so a language server that takes seconds holds up nothing else.
//!
//! # Paths and positions
//!
//! - `worktree` is a session's folder, its record's `cwd`, exactly as the daemon lists it. A
//!   folder no session works in is refused: the daemon only watches and indexes, and only
//!   runs language servers for, folders with sessions.
//! - Paths of the file index, the tree and the review are relative to the worktree, with `/`
//!   between parts (`src/app/cart.ts`).
//! - Paths of language answers are absolute, since a definition can land outside the
//!   worktree (a library, the standard library). A request's `path` may be either.
//! - Lines are counted from 0. Columns are UTF-8 byte offsets inside the line, whatever the
//!   server counts in; the daemon converts both ways.

use hangar_files::diff::FileDiff;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How many quick-open matches are sent when the request does not say.
pub const QUERY_LIMIT: usize = 50;

/// How many bytes of a file [`CodeRequest::Read`] sends when the request does not say.
pub const READ_LIMIT: u64 = 4 * 1024 * 1024;

/// The longest [`CodeRequest::Watch`] waits before it answers with no change.
pub const WATCH_LIMIT_MS: u64 = 60_000;

fn query_limit() -> usize {
    QUERY_LIMIT
}

/// Which changes a review shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ReviewBase {
    /// "Esta sesión": the working tree against the commit the session started from, so every
    /// commit and edit the agent made since. A session the daemon never saw start (created
    /// before it, never woken since) falls back to where its branch left the default branch;
    /// the answer's `from` says which.
    Session,
    /// "Sin commitear": the working tree against `HEAD`.
    Uncommitted,
    /// "Rama": the working tree against where the branch left the default branch.
    Branch,
    /// One commit against its first parent.
    Commit { sha: String },
    /// "Preparados": what is staged, the index against `HEAD`.
    Staged,
}

/// Where the diff of a [`ReviewBase::Session`] review starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewFrom {
    /// The commit recorded when the session started.
    SessionStart,
    /// The merge-base with the default branch, for a session started before the daemon.
    BranchBase,
    /// The base the request named.
    Requested,
}

/// One file of a review: its diff and whether the reviewer marked this exact version viewed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewedFile {
    #[serde(flatten)]
    pub diff: FileDiff,
    /// Marked "Visto", and unchanged since. A file the agent changed again after it was marked
    /// reads `false`, as on GitHub.
    pub viewed: bool,
}

/// A place in a file, in the units the module page describes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Point {
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start: Point,
    pub end: Point,
}

/// A range in a file: where a definition or a reference is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub path: PathBuf,
    pub span: Span,
}

/// Where the cursor is, for a language request: the file, the place, and the editor's text
/// when it has unsaved changes (else the daemon reads the file).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub worktree: PathBuf,
    pub path: PathBuf,
    pub at: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// One entry of a file's outline, with what is nested inside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The protocol's `SymbolKind`: 5 class, 6 method, 12 function, 13 variable, ...
    pub kind: u32,
    /// The whole symbol.
    pub span: Span,
    /// The name only, where the cursor goes.
    pub name_span: Span,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Symbol>,
}

/// A symbol found anywhere in a worktree, for `#` in quick open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundSymbol {
    pub name: String,
    /// The protocol's `SymbolKind`, as in [`Symbol`]; 0 when Hangar's own index found it.
    pub kind: u32,
    /// What holds it (a class, a module), or the kind word of Hangar's index (`fn`, `class`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    pub place: Place,
}

/// One replacement of a rename.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub span: Span,
    pub text: String,
}

/// Every replacement of a rename in one file, all against its text before any of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEdits {
    pub path: PathBuf,
    pub edits: Vec<Edit>,
}

/// One visible row of the explorer, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeRow {
    /// What the row opens or expands, relative to the worktree: for merged single-child
    /// folders, the deepest one.
    pub path: String,
    /// What is drawn: `src/app/core` for merged folders.
    pub label: String,
    pub depth: u32,
    pub is_dir: bool,
    pub expanded: bool,
    /// `M`, `A`, `D` or `U` (untracked), rolled up into folders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<String>,
    /// Ignored by git: drawn greyed.
    #[serde(default)]
    pub ignored: bool,
}

/// What a client asks of a worktree or a session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum CodeRequest {
    /// Quick open: the worktree's files that best match `text`, every file git keeps or would
    /// keep and none it ignores, with `recent` (relative paths, most recent first) ahead of
    /// the rest when they match. Answered with [`CodeAnswer::Files`].
    Query {
        worktree: PathBuf,
        text: String,
        #[serde(default = "query_limit")]
        limit: usize,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        recent: Vec<String>,
    },
    /// The explorer's visible rows with these folders open (relative paths), folders that hold
    /// a single folder merged into one row, git marks rolled up. Answered with
    /// [`CodeAnswer::Rows`].
    Rows {
        worktree: PathBuf,
        #[serde(default)]
        expanded: Vec<String>,
    },
    /// A file's text, up to `max_bytes` ([`READ_LIMIT`] when absent). `path` is relative to the
    /// worktree or absolute. Answered with [`CodeAnswer::Text`].
    Read {
        worktree: PathBuf,
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_bytes: Option<u64>,
    },
    /// The text of an artifact the daemon recorded for `session`, read from its copy (or the
    /// original file while it is still there), up to [`READ_LIMIT`]. Only artifacts found in
    /// that session's transcript are served. Answered with [`CodeAnswer::Text`].
    Artifact { session: String, url: String },
    /// Waits until the worktree changed on disk after `since`, a `generation` of an earlier
    /// answer, or `wait_ms` passed (at most [`WATCH_LIMIT_MS`]). `since` 0 answers at once
    /// with the current generation, which is how a client starts. Answered with
    /// [`CodeAnswer::Changed`].
    Watch {
        worktree: PathBuf,
        since: u64,
        #[serde(default)]
        wait_ms: u64,
    },
    /// Every changed file of a session against a base, with hunks, both line numbers, word
    /// marks and viewed marks. Files over 3000 changed lines and untracked files over 1 MB
    /// come `truncated`, without hunks; [`CodeRequest::ReviewFile`] loads one of them.
    /// Answered with [`CodeAnswer::Review`].
    Review { session: String, base: ReviewBase },
    /// One file of a review in full. Answered with [`CodeAnswer::File`].
    ReviewFile { session: String, base: ReviewBase, path: String },
    /// Marks a file of a review viewed or not. The mark holds for the file's current diff
    /// only, and is kept in the daemon's state, per session and base, across restarts.
    /// Answered with [`CodeAnswer::Viewed`].
    SetViewed { session: String, base: ReviewBase, path: String, viewed: bool },
    /// Where the name under the cursor is defined, in whatever file. Answered with
    /// [`CodeAnswer::Places`] or [`CodeAnswer::Unavailable`].
    Definition { cursor: Cursor },
    /// The implementations of an interface or trait. Answered like `Definition`.
    Implementation { cursor: Cursor },
    /// Every use of the name under the cursor. Answered like `Definition`.
    References {
        cursor: Cursor,
        #[serde(default)]
        include_declaration: bool,
    },
    /// The type and documentation of the name under the cursor. Answered with
    /// [`CodeAnswer::Hover`] or [`CodeAnswer::Unavailable`].
    Hover { cursor: Cursor },
    /// The file's outline. The cursor's `at` is not used. Answered with
    /// [`CodeAnswer::Symbols`] or [`CodeAnswer::Unavailable`].
    Symbols { cursor: Cursor },
    /// The edits that rename the symbol under the cursor in every file. The daemon writes
    /// nothing: the client shows the edits, then applies them, to its open editors in place
    /// and to the other files on disk, since only it knows what is unsaved. Answered with
    /// [`CodeAnswer::Edits`] or [`CodeAnswer::Unavailable`].
    Rename { cursor: Cursor, new_name: String },
    /// The worktree's symbols whose names match `query` (letters in order, case aside), best
    /// first, from the language servers already running for it; when none runs or none
    /// answers, from Hangar's own name index of Rust, TypeScript, JavaScript, Python, Go and
    /// Ruby files. Answered with [`CodeAnswer::Found`].
    WorkspaceSymbols {
        worktree: PathBuf,
        query: String,
        #[serde(default = "query_limit")]
        limit: usize,
    },
    /// The user's answer for the repository of `worktree`: `trust` lets its language servers
    /// start from now on. Either answer is kept. A client sends it only after the daemon
    /// answered with [`UNTRUSTED`] or [`DECLINED`], which an older daemon never does, so a
    /// daemon that does not know this request never receives it. Answered with
    /// [`CodeAnswer::Trust`].
    Trust { worktree: PathBuf, trust: bool },
    /// A request this side does not know, from a newer peer. The daemon answers it with an
    /// error rather than dropping the connection.
    #[serde(other)]
    Unknown,
}

/// The `message` of [`CodeAnswer::Unavailable`] for a repository the user has not trusted
/// yet; a client that knows it asks the user, an older one shows it as it is.
pub const UNTRUSTED: &str = "Sin herramientas de lenguaje hasta que confíes en este repositorio";

/// The `message` of [`CodeAnswer::Unavailable`] for a repository the user chose not to trust.
pub const DECLINED: &str = "Sin herramientas de lenguaje: elegiste no confiar en este repositorio";

/// The daemon's answer to a [`CodeRequest`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum CodeAnswer {
    /// Quick-open matches, best first, and how many files the worktree has.
    Files {
        paths: Vec<String>,
        total: usize,
    },
    Rows {
        rows: Vec<TreeRow>,
    },
    /// `truncated` when the file is longer than was asked for; `binary` files carry no text.
    Text {
        path: PathBuf,
        text: String,
        size: u64,
        truncated: bool,
        binary: bool,
    },
    /// What changed on disk since the request's `since`: relative paths, `git` when commits,
    /// checkouts or the index changed, `everything` when too much changed to list (read the
    /// worktree again). `generation` is what the next [`CodeRequest::Watch`] sends.
    Changed {
        generation: u64,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        git: bool,
        #[serde(default)]
        everything: bool,
    },
    /// `base` is the commit the diff starts from, when there is one. `viewed` counts the
    /// files marked viewed, for "4 / 12 vistos".
    Review {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
        from: ReviewFrom,
        files: Vec<ReviewedFile>,
        viewed: usize,
    },
    /// The file in full, or `None` when it no longer differs from the base.
    File {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<ReviewedFile>,
    },
    Viewed {
        path: String,
        viewed: bool,
    },
    Places {
        places: Vec<Place>,
    },
    /// `None` when the server has nothing to say about that place.
    Hover {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<Span>,
    },
    Symbols {
        symbols: Vec<Symbol>,
    },
    Edits {
        files: Vec<FileEdits>,
    },
    /// `index` when the symbols came from Hangar's name index, not a language server.
    Found {
        symbols: Vec<FoundSymbol>,
        #[serde(default)]
        index: bool,
    },
    /// No language server answers this file. `server` is the program looked for and
    /// `install` the command that installs it, when the file has a server Hangar knows; a
    /// client shows "TypeScript: sin servidor · npm install -g typescript-language-server
    /// typescript@6" and falls back to its own name index.
    Unavailable {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        install: Option<String>,
        message: String,
    },
    /// Whether the repository's language servers may start, and whether the user answered.
    /// Only a daemon that sends [`UNTRUSTED`] sends this, in answer to [`CodeRequest::Trust`].
    Trust {
        trusted: bool,
        asked: bool,
    },
    /// An answer this side does not know, from a newer daemon.
    #[serde(other)]
    Unknown,
}
