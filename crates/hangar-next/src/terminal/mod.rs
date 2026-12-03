//! The terminal's links and its find bar, the parts of
//! `docs/terminal-experience.md` that are not drawing.

pub mod ime;
pub mod keys;
pub mod links;
pub mod paste;
pub mod search;
#[cfg(test)]
mod widget_tests;
pub mod window;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// Opens a file at a line and column outside the window, in VS Code. A file of the session's
/// worktree opens in its code view instead; this is for Ctrl+Shift+click and files outside it.
pub fn open_path_at(path: &Path, line: Option<u32>, col: Option<u32>) -> io::Result<()> {
    #[cfg(test)]
    {
        OUTSIDE.with(|o| o.borrow_mut().push((path.to_path_buf(), line, col)));
        Ok(())
    }
    #[cfg(not(test))]
    crate::chat::attach::open_at(path, line, col)
}

/// Whether the window may start a program outside itself (VS Code, the file manager, a
/// toast); a test that clicks at random forbids it with [`NO_PROGRAMS`].
pub fn may_start_programs() -> bool {
    #[cfg(test)]
    {
        !NO_PROGRAMS.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    true
}

#[cfg(test)]
thread_local! {
    /// Set by a test that must start nothing outside the window, whatever it presses.
    pub static NO_PROGRAMS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A file opened outside the window: its path, line and column.
#[cfg(test)]
pub type Opened = (PathBuf, Option<u32>, Option<u32>);

#[cfg(test)]
thread_local! {
    /// What tests asked to open outside the window, so they never start VS Code.
    pub static OUTSIDE: std::cell::RefCell<Vec<Opened>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// What the window keeps for its terminals besides links and the find bar.
#[derive(Debug, Default)]
pub struct Extras {
    /// Sessions whose visual bell is showing, with the bell's number, so an older bell's
    /// timer does not end a newer one.
    pub bells: HashMap<String, u64>,
    pub bell_seq: u64,
    /// The link picker, while it is open.
    pub picker: Option<keys::Picker>,
    /// The rows of the command output the terminal menu was opened on, for "Seleccionar la
    /// salida" and "Copiar la salida".
    pub menu_output: Option<(u64, u64)>,
}

/// The most paths [`Exists`] remembers before it starts over, so a long session's cache stays
/// small and a file created later is seen.
const REMEMBERED: usize = 2000;

/// Which paths named in terminals exist, learned off the window's thread, so hovering never
/// waits on the disk.
#[derive(Debug, Default)]
pub struct Exists {
    known: HashMap<PathBuf, bool>,
}

impl Exists {
    pub fn get(&self, path: &Path) -> Option<bool> {
        self.known.get(path).copied()
    }

    pub fn learn(&mut self, checked: Vec<(PathBuf, bool)>) {
        if self.known.len() + checked.len() > REMEMBERED {
            self.known.clear();
        }
        self.known.extend(checked);
    }
}

/// Looks each path up on disk; runs on a worker thread.
pub fn check(paths: Vec<PathBuf>) -> Vec<(PathBuf, bool)> {
    paths
        .into_iter()
        .map(|path| {
            let exists = path.exists();
            (path, exists)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_paths_are_remembered_and_the_cache_starts_over_when_full() {
        let dir = std::env::temp_dir().join(format!("hangar-next-exists-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let real = dir.join("a.rs");
        std::fs::write(&real, "fn main() {}").unwrap();
        let checked = check(vec![real.clone(), dir.join("missing.rs")]);
        let mut exists = Exists::default();
        exists.learn(checked);
        assert_eq!(exists.get(&real), Some(true));
        assert_eq!(exists.get(&dir.join("missing.rs")), Some(false));
        assert_eq!(exists.get(&dir.join("unknown.rs")), None);
        let many = (0..REMEMBERED).map(|i| (PathBuf::from(format!("/x/{i}")), false)).collect();
        exists.learn(many);
        assert_eq!(exists.get(&real), None, "forgotten once the cache filled");
        std::fs::remove_dir_all(&dir).ok();
    }
}
