//! Staging and unstaging one hunk of a review, as VS Code's "Stage Selected Ranges" does: the
//! hunk is cut out of git's own diff of the file, so its "No newline at end of file" marks and
//! line endings survive, and applied to the index with `git apply --cached`.

use crate::diff::{self, Hunk};
use crate::git;
use crate::review::{self, Base};
use anyhow::{Context, Result, bail};
use std::io::Write;
use std::path::Path;
use std::process::Stdio;

/// Where a hunk sits, as its `@@ -a,b +c,d @@` line says; a hunk that changed since the
/// review was read no longer matches, so a stale click applies nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HunkAt {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
}

impl HunkAt {
    pub fn of(hunk: &Hunk) -> HunkAt {
        HunkAt {
            old_start: hunk.old_start,
            old_count: hunk.old_count,
            new_start: hunk.new_start,
            new_count: hunk.new_count,
        }
    }
}

/// The patch of one hunk of `path`, cut out of a raw `git diff`: the file's header lines and
/// that hunk alone. `None` when the file or the hunk is not in the diff.
pub fn hunk_patch(raw: &[u8], path: &str, at: HunkAt) -> Option<Vec<u8>> {
    let lines: Vec<&[u8]> = raw.split_inclusive(|b| *b == b'\n').collect();
    let mut start = 0;
    while start < lines.len() {
        if !lines[start].starts_with(b"diff --git ") {
            start += 1;
            continue;
        }
        let end = (start + 1..lines.len())
            .find(|i| lines.get(*i).is_some_and(|l| l.starts_with(b"diff --git ")))
            .unwrap_or(lines.len());
        let section = lines.get(start..end)?;
        if let Some(patch) = cut(section, path, at) {
            return Some(patch);
        }
        start = end;
    }
    None
}

/// One file's section of a diff: its header and the matching hunk, when it is `path`'s.
fn cut(section: &[&[u8]], path: &str, at: HunkAt) -> Option<Vec<u8>> {
    let first_hunk = section.iter().position(|l| l.starts_with(b"@@"))?;
    let header = section.get(..first_hunk)?;
    let parsed = diff::parse(&String::from_utf8_lossy(&header.concat()));
    // A header with no hunk parses to a file whose path is from its `+++` or rename lines.
    if parsed.first().map(|f| f.path.as_str()) != Some(path) {
        return None;
    }
    let mut at_hunk = first_hunk;
    while at_hunk < section.len() {
        let next = (at_hunk + 1..section.len())
            .find(|i| section.get(*i).is_some_and(|l| l.starts_with(b"@@")))
            .unwrap_or(section.len());
        let head = String::from_utf8_lossy(section.get(at_hunk)?);
        if diff::parse_hunk_header(head.trim_end()).is_some_and(|h| HunkAt::of(&h) == at) {
            let mut patch = header.concat();
            patch.extend(section.get(at_hunk..next)?.concat());
            if !patch.ends_with(b"\n") {
                patch.push(b'\n');
            }
            return Some(patch);
        }
        at_hunk = next;
    }
    None
}

/// Stages (`reverse` false) or unstages one hunk of `path` from the review of `base`.
/// Blocks on git: call it from a worker thread. The error is git's own words.
///
/// Staging measures the hunk against `HEAD` ([`Base::WorkingTree`]); a file with other changes
/// already staged no longer matches, and git says so. An untracked file is staged whole, since
/// its one hunk is the whole file.
pub fn apply_hunk(
    worktree: &Path,
    base: &Base,
    path: &str,
    at: HunkAt,
    reverse: bool,
) -> Result<()> {
    let (_, mut args) = review::diff_args(worktree, base)?;
    args.push("--".into());
    args.push(path.to_string());
    let mut command = git::git(worktree);
    command.arg("--literal-pathspecs").args(&args);
    let raw = git::run(command)?;
    let Some(patch) = hunk_patch(&raw, path, at) else {
        if !reverse && untracked(worktree, path)? {
            let mut add = git::git(worktree);
            add.args(["add", "--", path]);
            git::run(add)?;
            return Ok(());
        }
        bail!("el bloque cambió desde que se leyó la revisión; volvé a leerla");
    };
    let mut command = git::git(worktree);
    command.args(["apply", "--cached", "--whitespace=nowarn", "--recount"]);
    if reverse {
        command.arg("--reverse");
    }
    command.arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().context("could not run git apply")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(&patch).context("could not send the patch to git apply")?;
    }
    let out = child.wait_with_output().context("git apply did not finish")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn untracked(worktree: &Path, path: &str) -> Result<bool> {
    let mut command = git::git(worktree);
    command.args(["ls-files", "--others", "--exclude-standard", "--", path]);
    Ok(!git::run(command)?.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::load;
    use crate::test_repo::Repo;

    const TWO_HUNKS: &str = "diff --git a/a.txt b/a.txt
index 1111111..2222222 100644
--- a/a.txt
+++ b/a.txt
@@ -1,3 +1,3 @@
-one
+ONE
 two
 three
@@ -8,2 +8,2 @@ fn x
 eight
-nine
\\ No newline at end of file
+NINE
\\ No newline at end of file
diff --git a/b.txt b/b.txt
--- a/b.txt
+++ b/b.txt
@@ -1 +1 @@
-b
+B
";

    fn at(old_start: u32, old_count: u32, new_start: u32, new_count: u32) -> HunkAt {
        HunkAt { old_start, old_count, new_start, new_count }
    }

    #[test]
    fn a_hunk_patch_keeps_the_file_header_and_that_hunk_alone() {
        let patch = hunk_patch(TWO_HUNKS.as_bytes(), "a.txt", at(8, 2, 8, 2)).expect("found");
        let patch = String::from_utf8(patch).expect("utf8");
        assert_eq!(
            patch,
            "diff --git a/a.txt b/a.txt
index 1111111..2222222 100644
--- a/a.txt
+++ b/a.txt
@@ -8,2 +8,2 @@ fn x
 eight
-nine
\\ No newline at end of file
+NINE
\\ No newline at end of file
"
        );
        let b = hunk_patch(TWO_HUNKS.as_bytes(), "b.txt", at(1, 1, 1, 1)).expect("one-line hunk");
        assert!(String::from_utf8_lossy(&b).ends_with("-b\n+B\n"));
    }

    #[test]
    fn a_hunk_that_changed_or_a_file_not_in_the_diff_gives_no_patch() {
        assert_eq!(hunk_patch(TWO_HUNKS.as_bytes(), "a.txt", at(8, 2, 8, 3)), None);
        assert_eq!(hunk_patch(TWO_HUNKS.as_bytes(), "c.txt", at(1, 1, 1, 1)), None);
        assert_eq!(hunk_patch(b"", "a.txt", at(1, 1, 1, 1)), None);
    }

    fn lines(n: usize, changed: &[usize]) -> String {
        (1..=n)
            .map(
                |i| {
                    if changed.contains(&i) { format!("L{i} changed\n") } else { format!("L{i}\n") }
                },
            )
            .collect()
    }

    #[test]
    fn staging_one_hunk_puts_only_that_hunk_in_the_index_and_unstaging_takes_it_back() {
        let repo = Repo::new();
        repo.write("f.txt", &lines(30, &[]));
        repo.commit();
        repo.write("f.txt", &lines(30, &[2, 25]));
        let review = load(repo.path(), &Base::WorkingTree).expect("review");
        let hunks = &review.files[0].hunks;
        assert_eq!(hunks.len(), 2);

        // The patch the stage builds applies cleanly to the index.
        let mut diff = git::git(repo.path());
        diff.args(["diff", "HEAD", "--", "f.txt"]);
        let raw = git::run(diff).expect("diff");
        let patch = hunk_patch(&raw, "f.txt", HunkAt::of(&hunks[1])).expect("patch");
        let check = std::process::Command::new("git")
            .arg("-C")
            .arg(repo.path())
            .args(["apply", "--cached", "--check", "-"])
            .stdin(Stdio::piped())
            .spawn()
            .and_then(|mut c| {
                c.stdin.take().expect("stdin").write_all(&patch)?;
                c.wait()
            })
            .expect("git apply --check");
        assert!(check.success());

        apply_hunk(repo.path(), &Base::WorkingTree, "f.txt", HunkAt::of(&hunks[1]), false)
            .expect("stage");
        let staged = load(repo.path(), &Base::Index).expect("staged review");
        assert_eq!(staged.files.len(), 1);
        assert_eq!(staged.files[0].hunks.len(), 1);
        assert!(staged.files[0].hunks[0].lines.iter().any(|l| l.text == "L25 changed"));

        let staged_hunk = HunkAt::of(&staged.files[0].hunks[0]);
        apply_hunk(repo.path(), &Base::Index, "f.txt", staged_hunk, true).expect("unstage");
        assert!(load(repo.path(), &Base::Index).expect("staged review").files.is_empty());
    }

    #[test]
    fn a_stale_hunk_applies_nothing_and_says_so() {
        let repo = Repo::new();
        repo.write("f.txt", "a\n");
        repo.commit();
        repo.write("f.txt", "b\n");
        let err = apply_hunk(repo.path(), &Base::WorkingTree, "f.txt", at(5, 1, 5, 1), false)
            .expect_err("stale");
        assert!(err.to_string().contains("el bloque cambió"), "{err}");
        assert!(load(repo.path(), &Base::Index).expect("staged").files.is_empty());
    }

    #[test]
    fn an_untracked_file_stages_whole_and_the_staged_review_lists_no_untracked_files() {
        let repo = Repo::new();
        repo.write("base.txt", "x\n");
        repo.commit();
        repo.write("new.txt", "one\ntwo\n");
        repo.write("other.txt", "z\n");
        assert!(load(repo.path(), &Base::Index).expect("staged").files.is_empty());
        apply_hunk(repo.path(), &Base::WorkingTree, "new.txt", at(0, 0, 1, 2), false)
            .expect("stage untracked");
        let staged = load(repo.path(), &Base::Index).expect("staged");
        let paths: Vec<_> = staged.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["new.txt"]);
    }

    #[test]
    fn git_s_error_comes_back_when_the_patch_does_not_apply() {
        let repo = Repo::new();
        repo.write("f.txt", "a\nb\nc\n");
        repo.commit();
        repo.write("f.txt", "A\nb\nc\n");
        let review = load(repo.path(), &Base::WorkingTree).expect("review");
        let hunk = HunkAt::of(&review.files[0].hunks[0]);
        apply_hunk(repo.path(), &Base::WorkingTree, "f.txt", hunk, false).expect("stage");
        // Staged already: the index no longer matches the hunk's old side.
        let err = apply_hunk(repo.path(), &Base::WorkingTree, "f.txt", hunk, false)
            .expect_err("second stage fails");
        assert!(!err.to_string().is_empty());
    }
}
