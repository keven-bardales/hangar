//! Which repositories may start their language servers. A server runs the repository's own
//! code (rust-analyzer builds `build.rs` and proc macros, typescript-language-server loads the
//! repository's `node_modules/typescript`), so a repository gets none until the user trusts it
//! once. Both answers are kept in a file of the daemon's state, so the question is asked once
//! per repository: every worktree of a repository shares its main checkout's answer.

use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The file under the state folder that keeps the answers.
pub const TRUST_FILE: &str = "trusted-repositories.json";

#[derive(Default)]
struct Answers {
    trusted: BTreeSet<PathBuf>,
    declined: BTreeSet<PathBuf>,
}

pub struct Trust {
    /// Where the answers are kept; `None` keeps them in memory only.
    file: Option<PathBuf>,
    answers: Mutex<Answers>,
    /// Every repository counts as trusted: tests and servers started some other way.
    everyone: bool,
}

impl Trust {
    /// The answers kept in `file`; none when the file is missing or unreadable.
    pub fn load(file: PathBuf) -> Trust {
        let value: Value = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let list = |key: &str| -> BTreeSet<PathBuf> {
            value[key]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).map(PathBuf::from).collect())
                .unwrap_or_default()
        };
        let answers = Answers { trusted: list("trusted"), declined: list("declined") };
        Trust { file: Some(file), answers: Mutex::new(answers), everyone: false }
    }

    /// The answers in this process's state folder.
    pub fn from_state() -> Trust {
        Trust::load(hangar_core::config::state_dir().join(TRUST_FILE))
    }

    /// No repository trusted, nothing written to disk.
    pub fn nobody() -> Trust {
        Trust { file: None, answers: Mutex::new(Answers::default()), everyone: false }
    }

    /// Every repository trusted.
    pub fn everyone() -> Trust {
        Trust { file: None, answers: Mutex::new(Answers::default()), everyone: true }
    }

    /// Whether the repository of the worktree at `worktree` was trusted.
    pub fn is_trusted(&self, worktree: &Path) -> bool {
        self.everyone || self.lock().trusted.contains(&repository(worktree))
    }

    /// Whether the user already answered for the repository of `worktree`, either way.
    pub fn was_asked(&self, worktree: &Path) -> bool {
        let root = repository(worktree);
        let answers = self.lock();
        self.everyone || answers.trusted.contains(&root) || answers.declined.contains(&root)
    }

    /// Keeps the user's answer for the repository of `worktree`.
    pub fn decide(&self, worktree: &Path, trust: bool) -> std::io::Result<()> {
        let root = repository(worktree);
        let mut answers = self.lock();
        let changed = match trust {
            true => answers.declined.remove(&root) | answers.trusted.insert(root),
            false => answers.trusted.remove(&root) | answers.declined.insert(root),
        };
        let Some(file) = self.file.as_ref().filter(|_| changed) else { return Ok(()) };
        let text = serde_json::to_vec_pretty(
            &json!({"trusted": answers.trusted, "declined": answers.declined}),
        )
        .map_err(std::io::Error::other)?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Written beside and renamed, so a crash never leaves half a list.
        let partial = file.with_extension("json.partial");
        std::fs::write(&partial, text)?;
        std::fs::rename(&partial, file)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Answers> {
        self.answers.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The main checkout of the repository `worktree` belongs to, read from its `.git` file or
/// folder without running git, whose config a hostile repository controls. A folder outside
/// any repository is its own.
pub fn repository(worktree: &Path) -> PathBuf {
    for folder in worktree.ancestors() {
        let dot_git = folder.join(".git");
        if dot_git.is_dir() {
            return folder.to_path_buf();
        }
        let Ok(text) = std::fs::read_to_string(&dot_git) else { continue };
        // A linked worktree: `gitdir: <main>/.git/worktrees/<name>`.
        let Some(gitdir) = text.trim().strip_prefix("gitdir:").map(str::trim) else {
            return folder.to_path_buf();
        };
        let gitdir = folder.join(gitdir);
        let common = match std::fs::read_to_string(gitdir.join("commondir")) {
            Ok(common) => gitdir.join(common.trim()),
            Err(_) => gitdir.join("..").join(".."),
        };
        // Lexically, not `canonicalize`: on Windows that writes `\\?\C:\…`, another key for the
        // same folder than the one a session's worktree is known by.
        let common = lexical(&common);
        return match common.file_name().is_some_and(|n| n == ".git") {
            true => common.parent().map(Path::to_path_buf).unwrap_or(common),
            false => folder.to_path_buf(),
        };
    }
    worktree.to_path_buf()
}

/// `path` with its `.` and `..` taken out.
fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hangar-lsp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch folder");
        dir
    }

    #[test]
    fn an_answer_is_kept_for_the_whole_repository() {
        let dir = scratch("trust");
        let file = dir.join("state").join(TRUST_FILE);
        let repo = dir.join("repo");
        std::fs::create_dir_all(repo.join(".git").join("worktrees").join("feature"))
            .expect("main checkout");
        let linked = dir.join("repo-feature");
        std::fs::create_dir_all(&linked).expect("linked worktree");
        let gitdir = repo.join(".git").join("worktrees").join("feature");
        std::fs::write(gitdir.join("commondir"), "../..").expect("commondir");
        std::fs::write(linked.join(".git"), format!("gitdir: {}\n", gitdir.display()))
            .expect("worktree link");
        let trust = Trust::load(file.clone());
        assert!(!trust.is_trusted(&repo) && !trust.was_asked(&repo), "nothing decided at first");
        trust.decide(&linked, false).expect("kept");
        assert!(trust.was_asked(&repo) && !trust.is_trusted(&repo), "declined, asked once");
        trust.decide(&repo, true).expect("kept");
        assert!(trust.is_trusted(&linked), "a worktree shares its repository's answer");
        assert!(!trust.is_trusted(&dir.join("other")));
        assert!(Trust::load(file).is_trusted(&linked), "kept for the next start");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
