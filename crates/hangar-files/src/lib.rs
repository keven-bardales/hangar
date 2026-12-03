//! The files engine both Hangar clients share: a worktree's file index for quick open, the
//! explorer tree as a flat list a virtualized view draws, file-system watching, and the review
//! of what a session changed (diffs with line numbers, word marks, side-by-side rows and
//! GitHub's "Viewed" marks).
//!
//! No GTK and no async runtime. Anything that runs git or reads many files blocks its caller,
//! so clients call it from a worker thread, and `review::spawn_load` and `watch::watch` start
//! their own. See `docs/files-experience.md`.

pub mod diff;
mod git;
pub mod index;
pub mod review;
pub mod stage;
#[cfg(test)]
mod test_repo;
pub mod tree;
pub mod watch;

pub use index::FileIndex;
pub use review::{Base, Review, Viewed};
pub use tree::{Row, Tree};
pub use watch::{Batch, Watcher};
