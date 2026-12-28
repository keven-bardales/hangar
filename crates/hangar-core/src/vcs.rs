use crate::files::Change;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Field and record separators git will never find inside a subject line, so a commit message
/// with a tab or a newline in it cannot split a record in two.
const UNIT: char = '\u{1f}';
const RECORD: char = '\u{1e}';

/// How much of a patch a pane will show. A source view highlights and lays out everything put
/// into it before it draws again, so an uncapped patch, which `-U100000` makes the size of the
/// whole file, freezes the window for as long as that takes.
pub const MAX_PATCH_LINES: usize = 5_000;
pub const MAX_PATCH_BYTES: usize = 1_024 * 1_024;

/// One commit, as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    /// Relative, the way git says it: "hace 2 horas".
    pub when: String,
}

/// One file a commit or a branch touched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub status: Change,
    pub path: PathBuf,
    /// Set only for a rename, so the list can say where the file came from.
    pub from: Option<PathBuf>,
}

/// Reads the branch's commits, newest first.
pub fn log(worktree: &Path, limit: usize) -> Vec<Commit> {
    let format = format!("--pretty=format:%H{UNIT}%h{UNIT}%s{UNIT}%an{UNIT}%ar{RECORD}");
    let Ok(out) = crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["log", "--no-color", &format!("--max-count={limit}"), &format])
        .output()
    else {
        return Vec::new();
    };
    parse_log(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_log(text: &str) -> Vec<Commit> {
    text.split(RECORD)
        .map(str::trim)
        .filter(|record| !record.is_empty())
        .filter_map(|record| {
            let mut fields = record.split(UNIT);
            Some(Commit {
                sha: fields.next()?.to_string(),
                short: fields.next()?.to_string(),
                subject: fields.next()?.to_string(),
                author: fields.next()?.to_string(),
                when: fields.next().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

/// One commit by its sha, for a header that says what the commit was.
pub fn log_one(worktree: &Path, sha: &str) -> Option<Commit> {
    let format = format!("--pretty=format:%H{UNIT}%h{UNIT}%s{UNIT}%an{UNIT}%ar{RECORD}");
    let out = crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["log", "--no-color", "--max-count=1", &format, sha])
        .output()
        .ok()?;
    parse_log(&String::from_utf8_lossy(&out.stdout)).into_iter().next()
}

/// Turns `git --name-status` output into paths under the worktree.
///
/// A rename arrives as `R100<tab>old<tab>new`; both other statuses carry one path. Anything
/// unrecognised is skipped rather than guessed at.
pub fn parse_name_status(text: &str, root: &Path) -> Vec<FileChange> {
    let mut found = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let mut parts = line.split('\t');
        let Some(code) = parts.next() else { continue };
        let Some(first) = parts.next() else { continue };
        let second = parts.next();
        let status = match code.chars().next() {
            Some('A') | Some('C') => Change::Added,
            Some('D') => Change::Deleted,
            Some('M') | Some('R') | Some('T') => Change::Modified,
            _ => continue,
        };
        let (from, path) = match second {
            Some(new) => (Some(root.join(first)), root.join(new)),
            None => (None, root.join(first)),
        };
        found.push(FileChange { status, path, from });
    }
    found
}

/// The files one commit touched.
pub fn commit_files(worktree: &Path, sha: &str) -> Vec<FileChange> {
    let Ok(out) = crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["show", "--name-status", "--no-color", "--pretty=format:", sha])
        .output()
    else {
        return Vec::new();
    };
    parse_name_status(&String::from_utf8_lossy(&out.stdout), worktree)
}

/// One commit's patch, whole or for a single file.
pub fn commit_patch(worktree: &Path, sha: &str, path: Option<&Path>, context: u32) -> String {
    let mut command = crate::platform::command("git");
    command.arg("-C").arg(worktree).args([
        "show",
        "--no-ext-diff",
        "--no-color",
        "--pretty=format:",
        &format!("-U{context}"),
        sha,
    ]);
    if let Some(path) = path {
        command.arg("--").arg(path);
    }
    run_patch(command, "No se pudo leer el commit.")
}

/// The branch's own name, or an empty string when the head is detached.
pub fn head_branch(worktree: &Path) -> String {
    let Ok(out) = crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
    else {
        return String::new();
    };
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if name == "HEAD" { String::new() } else { name }
}

/// What this branch is a branch of.
///
/// `origin/HEAD` is the only answer the repository itself gives; without it the usual names are
/// tried in turn, and nothing is invented when none exists.
pub fn default_branch(worktree: &Path) -> Option<String> {
    let out = crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
        .output()
        .ok();
    if let Some(out) = out
        && out.status.success()
    {
        let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !name.is_empty() {
            return Some(name);
        }
    }
    ["origin/main", "origin/master", "main", "master", "develop"]
        .into_iter()
        .find(|candidate| exists(worktree, candidate))
        .map(str::to_string)
}

fn exists(worktree: &Path, reference: &str) -> bool {
    crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["rev-parse", "--verify", "--quiet", &format!("{reference}^{{commit}}")])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

/// Where this branch left the default one. Everything after it is what a pull request shows.
pub fn merge_base(worktree: &Path, base: &str) -> Option<String> {
    let out = crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["merge-base", base, "HEAD"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if sha.is_empty() { None } else { Some(sha) }
}

/// Everything the branch changed, committed and uncommitted alike.
///
/// The working tree is included on purpose: what the user is about to push is the branch plus
/// whatever the agent has not committed yet, and leaving that out would show him a stale answer.
pub fn branch_files(worktree: &Path, base: &str) -> Vec<FileChange> {
    let Ok(out) = crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["diff", "--name-status", "--no-color", base])
        .output()
    else {
        return Vec::new();
    };
    let mut found = parse_name_status(&String::from_utf8_lossy(&out.stdout), worktree);
    for path in untracked(worktree) {
        if !found.iter().any(|change| change.path == path) {
            found.push(FileChange { status: Change::Untracked, path, from: None });
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// The branch's patch, whole or for a single file.
///
/// Whether the file is untracked comes from the caller: the file list it already read says so,
/// and rediscovering it here cost a walk of the whole worktree on every click.
pub fn branch_patch(
    worktree: &Path,
    base: &str,
    path: Option<&Path>,
    context: u32,
    is_untracked: bool,
) -> String {
    if let Some(path) = path
        && is_untracked
    {
        return as_added(worktree, path);
    }
    let mut command = crate::platform::command("git");
    // A user's `diff.external` tool would replace the patch text this view parses.
    command.arg("-C").arg(worktree).args([
        "diff",
        "--no-ext-diff",
        "--no-color",
        &format!("-U{context}"),
        base,
    ]);
    if let Some(path) = path {
        command.arg("--").arg(path);
    }
    run_patch(command, "No se pudo leer el diff de la rama.")
}

/// Files git has never seen, which have no diff of their own.
pub fn untracked(worktree: &Path) -> Vec<PathBuf> {
    let Ok(out) = crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["ls-files", "--others", "--exclude-standard"])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| worktree.join(line))
        .collect()
}

/// Whether git has never seen this one path.
///
/// The pathspec is what makes this cheap: git stops at that path instead of walking every
/// directory the way listing all untracked files does.
pub fn is_untracked(worktree: &Path, path: &Path) -> bool {
    crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["ls-files", "--others", "--exclude-standard", "--"])
        .arg(path)
        .output()
        .map(|out| !String::from_utf8_lossy(&out.stdout).trim().is_empty())
        .unwrap_or(false)
}

/// An untracked file rendered as all added lines, the way GitHub Desktop shows a new file.
pub fn as_added(worktree: &Path, path: &Path) -> String {
    let name = path.strip_prefix(worktree).unwrap_or(path).display();
    match crate::files::readable(path) {
        Ok(body) => {
            let added: String = body.lines().map(|line| format!("+{line}\n")).collect();
            format!(
                "diff --git a/{name} b/{name}\nnuevo archivo\n--- /dev/null\n+++ b/{name}\n{added}"
            )
        }
        Err(reason) => format!("{name}\n\n{reason}"),
    }
}

fn run_patch(mut command: Command, failure: &str) -> String {
    let Ok(out) = command.output() else { return failure.to_string() };
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if text.trim().is_empty() { "Sin cambios.".to_string() } else { text }
}

/// How many files the branch changed against the default one, with the lines added and removed,
/// committed or not. A new file git does not track yet counts as a file, without its lines.
pub fn branch_total(worktree: &Path) -> Option<(usize, usize, usize)> {
    let base = merge_base(worktree, &default_branch(worktree)?)?;
    let counts = branch_counts(worktree, &base);
    let (added, removed) = counts.values().fold((0, 0), |(a, r), (x, y)| (a + x, r + y));
    Some((branch_files(worktree, &base).len(), added, removed))
}

/// How many lines the branch adds to and removes from each file git tracks. A binary file has
/// no count.
pub fn branch_counts(worktree: &Path, base: &str) -> HashMap<PathBuf, (usize, usize)> {
    let out = crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["diff", "--numstat", "-z", "--no-color", "--no-ext-diff", base])
        .output();
    let Ok(out) = out else { return HashMap::new() };
    parse_numstat(&String::from_utf8_lossy(&out.stdout), worktree)
}

/// `added TAB removed TAB path NUL`, or for a rename an empty path followed by the old and the
/// new one, each closed by its own NUL.
fn parse_numstat(text: &str, root: &Path) -> HashMap<PathBuf, (usize, usize)> {
    let mut found = HashMap::new();
    let mut parts = text.split('\0');
    while let Some(part) = parts.next() {
        let mut fields = part.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let path = if path.is_empty() { parts.nth(1).unwrap_or_default() } else { path };
        if let (Ok(added), Ok(removed)) = (added.parse(), removed.parse()) {
            found.insert(root.join(path), (added, removed));
        }
    }
    found
}

/// How many lines a patch adds and removes, for the summary beside a file's name.
pub fn count_lines(patch: &str) -> (usize, usize) {
    let mut added = 0;
    let mut removed = 0;
    for line in patch.lines() {
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        match line.as_bytes().first() {
            Some(b'+') => added += 1,
            Some(b'-') => removed += 1,
            _ => {}
        }
    }
    (added, removed)
}

/// A patch as a pane will show it: cut to what the main thread can lay out, counted whole.
pub struct Patch {
    pub text: String,
    pub added: usize,
    pub removed: usize,
    /// Set when `text` is only the head of the patch, so the pane can drop the highlighting.
    pub truncated: bool,
}

/// Counts the whole patch and keeps only as much of it as a pane can draw.
///
/// Both steps belong together off the main thread: counting a 20k-line string and highlighting
/// it are the same stall, one in Rust and one in the source view.
pub fn prepare_patch(patch: String, max_lines: usize, max_bytes: usize) -> Patch {
    let (added, removed) = count_lines(&patch);
    match truncate_patch(&patch, max_lines, max_bytes) {
        Some(text) => Patch { text, added, removed, truncated: true },
        None => Patch { text: patch, added, removed, truncated: false },
    }
}

/// The head of a patch when it is over either cap, with a line saying what was left out, or
/// `None` when the whole thing fits.
pub fn truncate_patch(patch: &str, max_lines: usize, max_bytes: usize) -> Option<String> {
    let total = patch.lines().count();
    if total <= max_lines && patch.len() <= max_bytes {
        return None;
    }
    let mut kept = String::new();
    let mut lines = 0;
    for line in patch.lines() {
        if lines >= max_lines || kept.len() + line.len() + 1 > max_bytes {
            break;
        }
        kept.push_str(line);
        kept.push('\n');
        lines += 1;
    }
    kept.push_str(&format!("\n… diff cortado: se muestran {lines} de {total} líneas.\n"));
    Some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numstat_counts_edits_renames_and_skips_binaries() {
        let text = "3\t1\tsrc/a b.rs\0-\t-\tlogo.png\x000\t2\t\0old.rs\0new.rs\0";
        let found = parse_numstat(text, Path::new("/r"));
        assert_eq!(found.len(), 2);
        assert_eq!(found[Path::new("/r/src/a b.rs")], (3, 1));
        assert_eq!(found[Path::new("/r/new.rs")], (0, 2));
    }

    #[test]
    fn reads_the_fields_of_each_commit() {
        let text = format!(
            "abc123{UNIT}abc123a{UNIT}feat: tabs{UNIT}Alex{UNIT}hace 2 horas{RECORD}\
             def456{UNIT}def456b{UNIT}fix: el dot{UNIT}Alex{UNIT}ayer{RECORD}"
        );
        let found = parse_log(&text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].subject, "feat: tabs");
        assert_eq!(found[0].short, "abc123a");
        assert_eq!(found[1].when, "ayer");
    }

    #[test]
    fn a_subject_with_a_tab_in_it_stays_one_commit() {
        let text = format!("abc{UNIT}abc{UNIT}feat:\ttabs y\nmas{UNIT}Alex{UNIT}hoy{RECORD}");
        let found = parse_log(&text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].subject, "feat:\ttabs y\nmas");
    }

    #[test]
    fn an_empty_log_is_no_commits() {
        assert!(parse_log("").is_empty());
        assert!(parse_log("   \n  ").is_empty());
    }

    #[test]
    fn reads_each_status_letter() {
        let root = Path::new("/w");
        let found = parse_name_status("M\tsrc/app.rs\nA\tsrc/tabs.rs\nD\tsrc/old.rs\n", root);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].status, Change::Modified);
        assert_eq!(found[0].path, PathBuf::from("/w/src/app.rs"));
        assert_eq!(found[1].status, Change::Added);
        assert_eq!(found[2].status, Change::Deleted);
    }

    #[test]
    fn a_rename_keeps_where_it_came_from() {
        let found = parse_name_status("R096\tsrc/old.rs\tsrc/new.rs\n", Path::new("/w"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, PathBuf::from("/w/src/new.rs"));
        assert_eq!(found[0].from, Some(PathBuf::from("/w/src/old.rs")));
        assert_eq!(found[0].status, Change::Modified);
    }

    #[test]
    fn an_unknown_status_is_skipped_not_guessed() {
        assert!(parse_name_status("X\tsrc/app.rs\n", Path::new("/w")).is_empty());
        assert!(parse_name_status("M\n", Path::new("/w")).is_empty());
    }

    #[test]
    fn an_untracked_file_reads_as_all_added_lines() {
        let dir = std::env::temp_dir().join(format!("hangar-vcs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("nuevo.txt");
        std::fs::write(&file, "uno\ndos\n").unwrap();
        let patch = as_added(&dir, &file);
        assert!(patch.contains("+++ b/nuevo.txt"));
        assert!(patch.contains("+uno"));
        assert!(patch.contains("+dos"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn counts_only_the_body_of_a_patch() {
        let patch = "--- a/x\n+++ b/x\n@@ -1,2 +1,3 @@\n context\n+added\n+added\n-gone\n";
        assert_eq!(count_lines(patch), (2, 1));
    }

    #[test]
    fn a_patch_under_both_caps_is_left_alone() {
        let patch = "@@ -1 +1 @@\n+uno\n-dos\n";
        assert_eq!(truncate_patch(patch, 10, 1_000), None);
    }

    #[test]
    fn a_patch_over_the_line_cap_is_cut_and_says_how_much() {
        let patch: String = (0..50).map(|n| format!("+line {n}\n")).collect();
        let cut = truncate_patch(&patch, 10, 1_000_000).expect("over the cap");
        assert_eq!(cut.lines().filter(|line| line.starts_with('+')).count(), 10);
        assert!(cut.contains("se muestran 10 de 50 líneas"), "{cut}");
        assert!(!cut.contains("+line 10"), "{cut}");
    }

    #[test]
    fn a_patch_over_the_byte_cap_is_cut_too() {
        let patch: String = (0..50).map(|n| format!("+line {n}\n")).collect();
        let cut = truncate_patch(&patch, 10_000, 40).expect("over the cap");
        assert!(cut.len() < patch.len());
        assert!(cut.contains("de 50 líneas"), "{cut}");
    }

    #[test]
    fn the_counts_come_from_the_whole_patch_not_the_part_shown() {
        let patch: String = (0..50).map(|n| format!("+line {n}\n")).collect();
        let ready = prepare_patch(patch, 10, 1_000_000);
        assert!(ready.truncated);
        assert_eq!((ready.added, ready.removed), (50, 0));
        assert!(ready.text.lines().count() < 50);
    }

    #[test]
    fn a_patch_within_the_caps_keeps_its_text_whole() {
        let patch = "@@ -1 +1 @@\n+uno\n-dos\n".to_string();
        let ready = prepare_patch(patch.clone(), MAX_PATCH_LINES, MAX_PATCH_BYTES);
        assert!(!ready.truncated);
        assert_eq!(ready.text, patch);
        assert_eq!((ready.added, ready.removed), (1, 1));
    }

    #[test]
    fn an_untracked_path_is_a_patch_of_added_lines_without_asking_git() {
        let dir = scratch("untracked");
        std::fs::write(dir.join("nuevo.txt"), "uno\ndos\n").unwrap();
        let patch = branch_patch(&dir, "HEAD", Some(&dir.join("nuevo.txt")), 3, true);
        assert!(patch.contains("nuevo archivo"), "{patch}");
        assert!(patch.contains("+uno"), "{patch}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_tracked_path_is_a_patch_git_produced() {
        let dir = scratch("tracked");
        init_repo(&dir);
        std::fs::write(dir.join("uno.txt"), "uno\ncambio\n").unwrap();
        let patch = branch_patch(&dir, "HEAD", Some(&dir.join("uno.txt")), 3, false);
        assert!(patch.contains("+cambio"), "{patch}");
        assert!(!patch.contains("nuevo archivo"), "{patch}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn git_is_asked_about_one_path_not_the_whole_tree() {
        let dir = scratch("one-path");
        init_repo(&dir);
        std::fs::write(dir.join("nuevo.txt"), "uno\n").unwrap();
        assert!(is_untracked(&dir, &dir.join("nuevo.txt")));
        assert!(!is_untracked(&dir, &dir.join("uno.txt")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_log_reads_no_more_commits_than_it_was_asked_for() {
        let dir = scratch("log-limit");
        init_repo(&dir);
        for n in 0..5 {
            std::fs::write(dir.join("uno.txt"), format!("{n}\n")).unwrap();
            git(&dir, &["add", "."]);
            git(&dir, &["commit", "-m", &format!("commit {n}")]);
        }
        assert_eq!(log(&dir, 2).len(), 2);
        assert_eq!(log(&dir, 100).len(), 6);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_branch_patch_ignores_an_external_diff_tool() {
        let dir = scratch("ext-diff");
        init_repo(&dir);
        git(&dir, &["config", "diff.external", "echo EXTERNAL"]);
        std::fs::write(dir.join("uno.txt"), "dos\n").unwrap();
        let patch = branch_patch(&dir, "HEAD", None, 3, false);
        assert!(patch.contains("@@"), "{patch}");
        assert!(!patch.contains("EXTERNAL"), "{patch}");
        git(&dir, &["commit", "-am", "segundo"]);
        let patch = commit_patch(&dir, "HEAD", None, 3);
        assert!(patch.contains("@@"), "{patch}");
        assert!(!patch.contains("EXTERNAL"), "{patch}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hangar-vcs-{}-{name}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A repository of its own, with the user's git config shut out so a test never reads it.
    fn init_repo(dir: &Path) {
        git(dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("uno.txt"), "uno\n").unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-m", "primero"]);
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = crate::platform::command("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Hangar Test", "-c", "user.email=test@hangar.invalid"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
}
