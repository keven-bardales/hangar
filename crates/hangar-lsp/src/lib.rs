//! A Language Server Protocol client for Hangar: go to definition, references, hover, outline
//! and rename across files, answered by the same servers VS Code and Zed run
//! (`typescript-language-server`, `rust-analyzer`, `pyright`, `gopls`).
//!
//! It has no GTK and no async runtime: each server is a child process with one reader thread,
//! and every request blocks its caller until the answer or a timeout. The daemon owns a
//! [`Servers`] pool, one server per worktree and kind, so a server's index outlives a window.
//! See `docs/files-experience.md`.

mod client;
mod discovery;
/// A language server in a thread, for tests here and in crates that drive a [`Servers`] pool.
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod pool;
pub mod rpc;
mod trust;
pub mod types;

pub use client::{Client, Error, INITIALIZE_TIMEOUT, Notification, REQUEST_TIMEOUT, Result};
pub use discovery::{Language, NotInstalled, ServerKind, ServerSpec, find, find_in};
pub use pool::Servers;
pub use trust::{TRUST_FILE, Trust};
pub use types::{
    Encoding, FileEdit, Hover, Location, Position, Range, Symbol, TextEdit, WorkspaceSymbol,
};
