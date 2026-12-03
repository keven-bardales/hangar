//! "What did this session change": every changed file against a base, read from git off the
//! caller's thread, with GitHub's "Viewed" marks that clear themselves when a file changes again.

use crate::diff::{self, FileDiff, Hunk, Kind, Line, Status};
use crate::git;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

/// A file changing more lines than this loads without its hunks; the view asks for it alone.
/// GitHub folds "large diffs" the same way.
pub const MAX_FILE_LINES: usize = 3_000;

/// An untracked file over this many bytes is listed as added without its text.
const MAX_UNTRACKED_BYTES: u64 = 1024 * 1024;

/// The tree git uses for "nothing", so a repository with no commit yet still diffs.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// What the changes are measured against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    /// Uncommitted changes: the working tree against `HEAD`.
    WorkingTree,
    /// The working tree against a commit, such as the `HEAD` recorded when a session started.
    /// That is "what this session changed", commits and edits together.
    Since(String),
    /// The working tree against where the branch left the default branch.
    Branch,
    /// One commit against its first parent.
    Commit(String),
    /// What is staged: the index against `HEAD`, as `git diff --cached` shows it.
    Index,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    /// The commit the diff starts from, when there is one.
    pub base: Option<String>,
    pub files: Vec<FileDiff>,
}

impl Review {
    pub fn added(&self) -> usize {
        self.files.iter().map(|f| f.added).sum()
    }

    pub fn removed(&self) -> usize {
        self.files.iter().map(|f| f.removed).sum()
    }
}

/// Reads the review on a new thread; the receiver gets exactly one result.
pub fn spawn_load(worktree: &Path, base: Base) -> Receiver<Result<Review>> {
    let (tx, rx) = mpsc::channel();
    let worktree = worktree.to_path_buf();
    let spawned = std::thread::Builder::new().name("hangar-files-review".into()).spawn({
        let tx = tx.clone();
        move || {
            let _ = tx.send(load(&worktree, &base));
        }
    });
    if let Err(e) = spawned {
        let _ = tx.send(Err(anyhow::anyhow!("could not start the review thread: {e}")));
    }
    rx
}

/// Reads every changed file. Blocks on git, so call it from a worker thread or `spawn_load`.
pub fn load(worktree: &Path, base: &Base) -> Result<Review> {
    let (base_commit, args) = diff_args(worktree, base)?;
    let mut command = git::git(worktree);
    command.args(&args);
    let text = String::from_utf8_lossy(&git::run(command)?).into_owned();
    let mut files = diff::parse(&text);
    if !matches!(base, Base::Commit(_) | Base::Index) {
        files.extend(untracked(worktree)?);
        files.sort_by(|a, b| a.path.cmp(&b.path));
    }
    for file in &mut files {
        if file.added + file.removed > MAX_FILE_LINES {
            file.hunks.clear();
            file.truncated = true;
        }
    }
    Ok(Review { base: base_commit, files })
}

/// One file of a review in full, for a file `load` left truncated.
pub fn file(worktree: &Path, base: &Base, path: &str) -> Result<Option<FileDiff>> {
    let (_, mut args) = diff_args(worktree, base)?;
    args.push("--".into());
    args.push(path.to_string());
    let mut command = git::git(worktree);
    command.arg("--literal-pathspecs").args(&args);
    let text = String::from_utf8_lossy(&git::run(command)?).into_owned();
    if let Some(found) = diff::parse(&text).into_iter().next() {
        return Ok(Some(found));
    }
    Ok(untracked_file(worktree, path, u64::MAX))
}

pub(crate) fn diff_args(worktree: &Path, base: &Base) -> Result<(Option<String>, Vec<String>)> {
    let mut args: Vec<String> =
        ["diff", "--no-ext-diff", "--no-color", "-M", "-U3"].map(String::from).to_vec();
    let start = match base {
        Base::WorkingTree => resolve(worktree, "HEAD").unwrap_or_else(|| EMPTY_TREE.into()),
        Base::Index => {
            args.push("--cached".into());
            resolve(worktree, "HEAD").unwrap_or_else(|| EMPTY_TREE.into())
        }
        Base::Since(commit) => {
            resolve(worktree, commit).with_context(|| format!("{commit} is not a commit here"))?
        }
        Base::Branch => {
            let default = hangar_core::vcs::default_branch(worktree)
                .context("no origin/HEAD, main or master to compare the branch with")?;
            hangar_core::vcs::merge_base(worktree, &default)
                .with_context(|| format!("the branch shares no history with {default}"))?
        }
        Base::Commit(commit) => {
            let sha = resolve(worktree, commit)
                .with_context(|| format!("{commit} is not a commit here"))?;
            args = [
                "show",
                "--no-ext-diff",
                "--no-color",
                "-M",
                "-U3",
                "--format=",
                "--diff-merges=first-parent",
            ]
            .map(String::from)
            .to_vec();
            args.push(sha.clone());
            return Ok((Some(sha), args));
        }
    };
    args.push(start.clone());
    Ok(((start != EMPTY_TREE).then_some(start), args))
}

fn resolve(worktree: &Path, reference: &str) -> Option<String> {
    let mut command = git::git(worktree);
    command.args(["rev-parse", "--verify", "--quiet", &format!("{reference}^{{commit}}")]);
    let out = git::run(command).ok()?;
    let sha = String::from_utf8_lossy(&out).trim().to_string();
    (!sha.is_empty()).then_some(sha)
}

/// Files git has never seen, shown as added, as GitHub Desktop does; `git diff` leaves them out.
fn untracked(worktree: &Path) -> Result<Vec<FileDiff>> {
    let mut command = git::git(worktree);
    command.args(["ls-files", "-z", "--others", "--exclude-standard"]);
    let listed = git::run(command)?;
    Ok(git::nul_separated(&listed)
        .filter_map(|rel| untracked_file(worktree, &rel, MAX_UNTRACKED_BYTES))
        .collect())
}

fn untracked_file(worktree: &Path, rel: &str, max_bytes: u64) -> Option<FileDiff> {
    let path = worktree.join(rel);
    let size = std::fs::metadata(&path).ok().filter(|m| m.is_file())?.len();
    let mut file = FileDiff {
        path: rel.to_string(),
        from: None,
        status: Status::Added,
        binary: false,
        hunks: Vec::new(),
        added: 0,
        removed: 0,
        truncated: false,
    };
    if size > max_bytes {
        file.truncated = true;
        return Some(file);
    }
    let Ok(bytes) = std::fs::read(&path) else { return Some(file) };
    if bytes.iter().take(8000).any(|b| *b == 0) {
        file.binary = true;
        return Some(file);
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<Line> = text
        .lines()
        .enumerate()
        .map(|(at, body)| Line {
            kind: Kind::Added,
            old: None,
            new: Some(at as u32 + 1),
            text: body.to_string(),
            words: Vec::new(),
        })
        .collect();
    file.added = lines.len();
    if !lines.is_empty() {
        file.hunks.push(Hunk {
            old_start: 0,
            old_count: 0,
            new_start: 1,
            new_count: lines.len() as u32,
            section: String::new(),
            lines,
        });
    }
    Some(file)
}

/// A file's content as the review saw it: its status, paths and every line. Two loads with the
/// same fingerprint showed the reviewer the same thing.
pub fn fingerprint(file: &FileDiff) -> String {
    // FNV-1a: stable across runs and builds, unlike the standard library's hasher.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    };
    feed(file.path.as_bytes());
    feed(file.from.as_deref().unwrap_or_default().as_bytes());
    feed(file.status.mark().as_bytes());
    feed(&[u8::from(file.binary), u8::from(file.truncated)]);
    feed(&(file.added as u64).to_le_bytes());
    feed(&(file.removed as u64).to_le_bytes());
    for hunk in &file.hunks {
        feed(&hunk.new_start.to_le_bytes());
        for line in &hunk.lines {
            feed(&[line.kind as u8]);
            feed(line.text.as_bytes());
        }
    }
    format!("{hash:016x}")
}

/// The files marked "Viewed", each with the fingerprint it had then. A file that changed since
/// reads as not viewed again, which is GitHub's rule and what makes the mark trustworthy.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Viewed {
    files: BTreeMap<String, String>,
}

impl Viewed {
    pub fn is_viewed(&self, file: &FileDiff) -> bool {
        self.files.get(&file.path).is_some_and(|seen| *seen == fingerprint(file))
    }

    pub fn set(&mut self, file: &FileDiff, viewed: bool) {
        if viewed {
            self.files.insert(file.path.clone(), fingerprint(file));
        } else {
            self.files.remove(&file.path);
        }
    }

    /// Viewed files out of all of them, for the "3 / 12 viewed" bar.
    pub fn progress(&self, files: &[FileDiff]) -> (usize, usize) {
        (files.iter().filter(|f| self.is_viewed(f)).count(), files.len())
    }

    /// Drops marks of files no longer in the review, so the store does not grow forever.
    pub fn prune(&mut self, files: &[FileDiff]) {
        self.files.retain(|path, _| files.iter().any(|f| &f.path == path));
    }

    /// Reads a saved store; a missing file is an empty one.
    pub fn load(path: &Path) -> Result<Viewed> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("reading {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Viewed::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// Writes through a temporary file and a rename, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)
            .with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))
    }
}

/// One row of the changed-files tree beside a review: a folder, or a file with its index in
/// `Review::files`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedRow {
    pub label: String,
    pub depth: u32,
    pub file: Option<usize>,
}

/// The changed files as a folder tree, folders first, single-folder chains merged into one row
/// (`src/app/core`), the way GitHub's file tree reads.
pub fn changed_tree(files: &[FileDiff]) -> Vec<ChangedRow> {
    #[derive(Default)]
    struct Node {
        dirs: BTreeMap<String, Node>,
        files: Vec<(String, usize)>,
    }
    let mut root = Node::default();
    for (at, file) in files.iter().enumerate() {
        let mut parts: Vec<&str> = file.path.split('/').collect();
        let name = parts.pop().unwrap_or_default().to_string();
        let mut node = &mut root;
        for part in parts {
            node = node.dirs.entry(part.to_string()).or_default();
        }
        node.files.push((name, at));
    }
    fn emit(node: &Node, depth: u32, rows: &mut Vec<ChangedRow>) {
        for (name, child) in &node.dirs {
            let mut label = name.clone();
            let mut child = child;
            while child.files.is_empty() && child.dirs.len() == 1 {
                let Some((next_name, next)) = child.dirs.iter().next() else { break };
                label = format!("{label}/{next_name}");
                child = next;
            }
            rows.push(ChangedRow { label, depth, file: None });
            emit(child, depth + 1, rows);
        }
        let mut files: Vec<&(String, usize)> = node.files.iter().collect();
        files.sort();
        for (name, at) in files {
            rows.push(ChangedRow { label: name.clone(), depth, file: Some(*at) });
        }
    }
    let mut rows = Vec::new();
    emit(&root, 0, &mut rows);
    rows
}

/// The paths of a review, absolute, for marking them in the explorer.
pub fn paths(worktree: &Path, review: &Review) -> Vec<PathBuf> {
    review.files.iter().map(|f| worktree.join(&f.path)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_repo::Repo;

    fn summary(review: &Review) -> Vec<(String, Status)> {
        review.files.iter().map(|f| (f.path.clone(), f.status)).collect()
    }

    #[test]
    fn the_working_tree_review_includes_untracked_files_as_added() {
        let repo = Repo::new();
        repo.write("src/a.ts", "one\ntwo\n");
        repo.write("gone.ts", "x\n");
        repo.commit();
        repo.write("src/a.ts", "one\nTWO\n");
        repo.write("src/new.ts", "fresh\nfile\n");
        repo.remove("gone.ts");
        let review = load(repo.path(), &Base::WorkingTree).unwrap();
        assert_eq!(
            summary(&review),
            [
                ("gone.ts".into(), Status::Deleted),
                ("src/a.ts".into(), Status::Modified),
                ("src/new.ts".into(), Status::Added),
            ]
        );
        let new = &review.files[2];
        assert_eq!((new.added, new.hunks[0].lines[1].new), (2, Some(2)));
        assert_eq!((review.added(), review.removed()), (3, 2));
    }

    #[test]
    fn since_a_commit_covers_later_commits_and_edits_together() {
        let repo = Repo::new();
        repo.write("a.ts", "a\n");
        let start = repo.commit();
        repo.write("b.ts", "b\n");
        repo.commit();
        repo.write("a.ts", "a2\n");
        let review = load(repo.path(), &Base::Since(start.clone())).unwrap();
        assert_eq!(
            summary(&review),
            [("a.ts".into(), Status::Modified), ("b.ts".into(), Status::Added)]
        );
        assert_eq!(review.base, Some(start));
        let one = load(repo.path(), &Base::Commit("HEAD".into())).unwrap();
        assert_eq!(summary(&one), [("b.ts".into(), Status::Added)], "a commit shows only itself");
        assert!(load(repo.path(), &Base::Since("nope".into())).is_err());
    }

    #[test]
    fn the_branch_review_starts_where_the_branch_left_main() {
        let repo = Repo::new();
        repo.write("a.ts", "a\n");
        repo.commit();
        repo.git(&["checkout", "-q", "-b", "feature"]);
        repo.write("f.ts", "f\n");
        repo.commit();
        repo.git(&["checkout", "-q", "main"]);
        repo.write("main-only.ts", "m\n");
        repo.commit();
        repo.git(&["checkout", "-q", "feature"]);
        let review = load(repo.path(), &Base::Branch).unwrap();
        assert_eq!(summary(&review), [("f.ts".into(), Status::Added)]);
    }

    #[test]
    fn a_huge_file_loads_without_hunks_and_alone_in_full() {
        let repo = Repo::new();
        repo.write("big.ts", "");
        repo.commit();
        let body: String = (0..MAX_FILE_LINES + 10).map(|n| format!("line {n}\n")).collect();
        repo.write("big.ts", &body);
        let review = spawn_load(repo.path(), Base::WorkingTree).recv().unwrap().unwrap();
        assert!(review.files[0].truncated && review.files[0].hunks.is_empty());
        assert_eq!(review.files[0].added, MAX_FILE_LINES + 10, "the counts stay");
        let full = file(repo.path(), &Base::WorkingTree, "big.ts").unwrap().unwrap();
        assert_eq!(full.hunks[0].lines.len(), MAX_FILE_LINES + 10);
        assert!(!full.truncated);
    }

    #[test]
    fn an_external_diff_tool_in_the_users_config_does_not_break_parsing() {
        let repo = Repo::new();
        repo.write("a.ts", "a\n");
        repo.commit();
        repo.git(&["config", "diff.external", "false"]);
        repo.write("a.ts", "b\n");
        let review = load(repo.path(), &Base::WorkingTree).unwrap();
        assert_eq!(review.files[0].hunks[0].lines.len(), 2);
    }

    #[test]
    fn a_viewed_file_reads_unviewed_again_once_it_changes() {
        let repo = Repo::new();
        repo.write("a.ts", "a\n");
        repo.write("b.ts", "b\n");
        repo.commit();
        repo.write("a.ts", "a2\n");
        repo.write("b.ts", "b2\n");
        let first = load(repo.path(), &Base::WorkingTree).unwrap();
        let mut viewed = Viewed::default();
        viewed.set(&first.files[0], true);
        viewed.set(&first.files[1], true);
        assert_eq!(viewed.progress(&first.files), (2, 2));
        repo.write("a.ts", "a3\n");
        let second = load(repo.path(), &Base::WorkingTree).unwrap();
        assert!(!viewed.is_viewed(&second.files[0]), "a.ts changed after it was viewed");
        assert!(viewed.is_viewed(&second.files[1]), "b.ts did not");
        let store = repo.path().join("state/viewed.json");
        viewed.save(&store).unwrap();
        assert_eq!(Viewed::load(&store).unwrap(), viewed);
        assert_eq!(Viewed::load(&repo.path().join("none.json")).unwrap(), Viewed::default());
        viewed.prune(&second.files[1..]);
        assert_eq!(viewed.progress(&second.files), (1, 2));
    }

    #[test]
    fn changed_files_read_as_a_tree_with_merged_folders() {
        let file = |path: &str| FileDiff {
            path: path.into(),
            from: None,
            status: Status::Modified,
            binary: false,
            hunks: Vec::new(),
            added: 0,
            removed: 0,
            truncated: false,
        };
        let files = [
            file("src/app/core/a.ts"),
            file("src/main.ts"),
            file("README.md"),
            file("src/app/core/b.ts"),
        ];
        let rows: Vec<(u32, String, Option<usize>)> =
            changed_tree(&files).into_iter().map(|r| (r.depth, r.label, r.file)).collect();
        assert_eq!(
            rows,
            [
                (0, "src".into(), None),
                (1, "app/core".into(), None),
                (2, "a.ts".into(), Some(0)),
                (2, "b.ts".into(), Some(3)),
                (1, "main.ts".into(), Some(1)),
                (0, "README.md".into(), Some(2)),
            ]
        );
    }
}
