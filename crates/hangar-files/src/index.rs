//! Every file of a worktree that git does not ignore, for quick open and for greying ignored
//! rows in the tree, kept current from file-system events instead of walked again.

use crate::git;
use anyhow::Result;
use hangar_core::files::{Candidate, rank_prepared};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A worktree past this many files is indexed up to it; quick open still finds most of it and
/// memory stays bounded on a monorepo.
pub const MAX_FILES: usize = 500_000;

/// An event batch touching more paths than this is cheaper to answer with one full scan than
/// with per-path questions to git.
pub const MAX_REFRESH_PATHS: usize = 5_000;

/// Paths per `git ls-files` call during a refresh, well under the Windows command-line limit.
const PATHS_PER_CALL: usize = 200;

pub struct FileIndex {
    root: PathBuf,
    /// Relative paths with `/` separators, sorted, so a folder's files are one range.
    files: BTreeSet<String>,
    /// Built on the first query after a change; scoring 50000 paths needs them prepared.
    candidates: OnceLock<Vec<Candidate>>,
    /// False for a folder that is not a git repository: nothing is ignored and folders are walked.
    git: bool,
}

/// What a refresh changed, so a client redraws only when something did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Refresh {
    pub added: usize,
    pub removed: usize,
    pub rescanned: bool,
}

impl FileIndex {
    /// Lists the worktree once: `git ls-files` in a repository, which reads git's own index and
    /// applies every ignore rule; a bounded walk anywhere else.
    pub fn scan(root: &Path) -> Result<FileIndex> {
        let git = git::is_repository(root);
        let files = if git { git_files(root, &[])? } else { walk(root) };
        Ok(FileIndex { root: root.to_path_buf(), files, candidates: OnceLock::new(), git })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    fn relative(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.root).ok()?;
        let text = rel.to_string_lossy().replace('\\', "/");
        (!text.is_empty()).then_some(text)
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.relative(path).is_some_and(|rel| self.files.contains(&rel))
    }

    /// True for a file git ignores (or a folder holding nothing git keeps), which the tree
    /// shows greyed, the way VS Code does.
    pub fn is_ignored(&self, path: &Path, is_dir: bool) -> bool {
        if !self.git {
            return false;
        }
        let Some(rel) = self.relative(path) else { return false };
        if is_dir { !self.has_files_under(&rel) } else { !self.files.contains(&rel) }
    }

    fn has_files_under(&self, rel_dir: &str) -> bool {
        let prefix = format!("{rel_dir}/");
        self.files.range(prefix.clone()..).next().is_some_and(|p| p.starts_with(&prefix))
    }

    /// Every indexed file, as absolute paths in sorted order.
    pub fn paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.files.iter().map(|rel| self.root.join(rel))
    }

    /// The best matches for what was typed. Files in `recent` that match come first, most
    /// recent first, as in VS Code; with nothing typed, the recent files and then the rest.
    pub fn query(&self, needle: &str, limit: usize, recent: &[PathBuf]) -> Vec<PathBuf> {
        let recent: Vec<Candidate> = recent
            .iter()
            .filter(|p| self.contains(p))
            .map(|p| Candidate::new(p.clone(), &self.root))
            .collect();
        let mut found: Vec<PathBuf> =
            rank_prepared(&recent, needle, limit).into_iter().map(|c| c.path.clone()).collect();
        if needle.is_empty() {
            // Ranking keeps catalog order on equal scores, and every score is zero here.
            found = recent.iter().take(limit).map(|c| c.path.clone()).collect();
        }
        let candidates = self.candidates.get_or_init(|| {
            self.files.iter().map(|rel| Candidate::new(self.root.join(rel), &self.root)).collect()
        });
        for candidate in rank_prepared(candidates, needle, limit + found.len()) {
            if found.len() >= limit {
                break;
            }
            if !found.contains(&candidate.path) {
                found.push(candidate.path.clone());
            }
        }
        found
    }

    /// Brings the index up to date for the paths a watcher reported. A path that no longer
    /// exists leaves with everything under it; one that exists is added when git keeps it,
    /// and a new folder adds whatever git keeps inside it.
    pub fn refresh(&mut self, paths: &[PathBuf]) -> Result<Refresh> {
        if paths.len() > MAX_REFRESH_PATHS {
            let before = self.files.len();
            self.files = if self.git { git_files(&self.root, &[])? } else { walk(&self.root) };
            self.candidates = OnceLock::new();
            return Ok(Refresh {
                added: self.files.len().saturating_sub(before),
                removed: before.saturating_sub(self.files.len()),
                rescanned: true,
            });
        }
        let mut refresh = Refresh::default();
        let mut present: Vec<String> = Vec::new();
        for path in paths {
            let Some(rel) = self.relative(path) else { continue };
            if rel == ".git" || rel.starts_with(".git/") {
                continue;
            }
            if path.exists() {
                present.push(rel);
                continue;
            }
            let prefix = format!("{rel}/");
            let gone: Vec<String> = std::iter::once(rel.clone())
                .filter(|r| self.files.contains(r))
                .chain(
                    self.files
                        .range(prefix.clone()..)
                        .take_while(|p| p.starts_with(&prefix))
                        .cloned(),
                )
                .collect();
            for rel in gone {
                self.files.remove(&rel);
                refresh.removed += 1;
            }
        }
        if !present.is_empty() {
            let kept = if self.git {
                git_files(&self.root, &present)?
            } else {
                present
                    .iter()
                    .flat_map(|rel| {
                        let path = self.root.join(rel);
                        if path.is_dir() {
                            walk_under(&self.root, &path)
                        } else {
                            vec![rel.clone()]
                        }
                    })
                    .collect()
            };
            for rel in kept {
                if self.files.len() < MAX_FILES && self.files.insert(rel) {
                    refresh.added += 1;
                }
            }
        }
        if refresh.added + refresh.removed > 0 {
            self.candidates = OnceLock::new();
        }
        Ok(refresh)
    }
}

/// Tracked files that still exist plus untracked files git does not ignore, under the given
/// relative paths, or the whole worktree when none are given.
fn git_files(root: &Path, under: &[String]) -> Result<BTreeSet<String>> {
    let mut files = BTreeSet::new();
    let chunks: Vec<&[String]> =
        if under.is_empty() { vec![&[]] } else { under.chunks(PATHS_PER_CALL).collect() };
    for chunk in chunks {
        let listed = |args: &[&str]| -> Result<Vec<u8>> {
            let mut command = git::git(root);
            command.arg("--literal-pathspecs").args(args).arg("--");
            command.args(chunk);
            git::run(command)
        };
        // Not `ls-files --deleted`: it took 1.6 s on 50000 files where this takes 70 ms,
        // because `diff` uses the index's cached file times.
        let deleted: BTreeSet<String> = git::nul_separated(&listed(&[
            "diff",
            "--no-ext-diff",
            "--name-only",
            "--relative",
            "-z",
            "--diff-filter=D",
        ])?)
        .collect();
        let kept = listed(&["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
        for rel in git::nul_separated(&kept) {
            if files.len() >= MAX_FILES {
                break;
            }
            if !deleted.contains(&rel) {
                files.insert(rel);
            }
        }
    }
    Ok(files)
}

fn walk(root: &Path) -> BTreeSet<String> {
    walk_under(root, root).into_iter().collect()
}

fn walk_under(root: &Path, dir: &Path) -> Vec<String> {
    hangar_core::files::walk(dir, MAX_FILES)
        .into_iter()
        .filter_map(|p| Some(p.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_repo::Repo;

    #[test]
    fn a_scan_keeps_tracked_and_untracked_files_and_drops_ignored_ones() {
        let repo = Repo::new();
        repo.write(".gitignore", ".angular/\n*.log\n");
        repo.write("src/app.ts", "a");
        repo.write("src/gone.ts", "b");
        repo.commit();
        repo.write("src/new.ts", "c");
        repo.write("debug.log", "d");
        repo.write(".angular/cache/x.js", "e");
        repo.remove("src/gone.ts");
        let index = FileIndex::scan(repo.path()).unwrap();
        let listed: Vec<String> = index.files.iter().cloned().collect();
        assert_eq!(listed, [".gitignore", "src/app.ts", "src/new.ts"]);
        assert!(index.is_ignored(&repo.path().join("debug.log"), false));
        assert!(index.is_ignored(&repo.path().join(".angular"), true));
        assert!(!index.is_ignored(&repo.path().join("src"), true));
    }

    #[test]
    fn a_refresh_adds_new_files_and_folders_and_removes_deleted_ones() {
        let repo = Repo::new();
        repo.write(".gitignore", "*.log\n");
        repo.write("src/a.ts", "a");
        repo.write("lib/old/x.ts", "x");
        repo.write("lib/old/y.ts", "y");
        repo.commit();
        let mut index = FileIndex::scan(repo.path()).unwrap();
        repo.write("src/b.ts", "b");
        repo.write("src/c.log", "c");
        repo.write("pkg/deep/z.ts", "z");
        repo.remove_dir("lib/old");
        let touched = ["src/b.ts", "src/c.log", "pkg", "lib/old"].map(|p| repo.path().join(p));
        let refresh = index.refresh(&touched).unwrap();
        assert_eq!(refresh, Refresh { added: 2, removed: 2, rescanned: false });
        let listed: Vec<String> = index.files.iter().cloned().collect();
        assert_eq!(listed, [".gitignore", "pkg/deep/z.ts", "src/a.ts", "src/b.ts"]);
        let again = index.refresh(&touched).unwrap();
        assert_eq!(again, Refresh::default(), "a repeated event changes nothing");
    }

    #[test]
    fn quick_open_ranks_matches_and_puts_recent_files_first() {
        let repo = Repo::new();
        for path in ["src/cart.service.ts", "src/cart.component.ts", "docs/carta.md", "x.rs"] {
            repo.write(path, "");
        }
        repo.commit();
        let index = FileIndex::scan(repo.path()).unwrap();
        let shown = |found: Vec<PathBuf>| -> Vec<String> {
            found
                .iter()
                .map(|p| p.strip_prefix(repo.path()).unwrap().to_string_lossy().replace('\\', "/"))
                .collect()
        };
        let found = shown(index.query("cartserv", 10, &[]));
        assert_eq!(found, ["src/cart.service.ts"]);
        let recent = [repo.path().join("src/cart.component.ts"), repo.path().join("gone.ts")];
        let found = shown(index.query("cart", 10, &recent));
        assert_eq!(found[0], "src/cart.component.ts", "a recent match leads");
        assert_eq!(found.len(), 3, "each match once; a recent file no longer indexed is skipped");
        let found = shown(index.query("", 2, &recent));
        assert_eq!(found, ["src/cart.component.ts", "docs/carta.md"]);
    }

    #[test]
    fn a_folder_outside_git_is_walked_and_nothing_is_ignored() {
        let dir = crate::test_repo::scratch("plain");
        std::fs::create_dir_all(dir.join("a/node_modules")).unwrap();
        std::fs::write(dir.join("a/b.txt"), "").unwrap();
        std::fs::write(dir.join("a/node_modules/c.js"), "").unwrap();
        let index = FileIndex::scan(&dir).unwrap();
        assert_eq!(index.files.iter().cloned().collect::<Vec<_>>(), ["a/b.txt"]);
        assert!(!index.is_ignored(&dir.join("a/node_modules"), true));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
