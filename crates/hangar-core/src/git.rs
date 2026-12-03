use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// How long a call that reaches the network may take before Hangar stops waiting for it.
///
/// A worktree sat on "Creando…" for ever because of this: `git fetch` was given no limit, and
/// over ssh it waits as long as the other end keeps it waiting.
const NETWORK_TIMEOUT: Duration = Duration::from_secs(20);

/// How often the wait below looks at the process it is waiting for.
const POLL: Duration = Duration::from_millis(50);

#[derive(Clone, Debug, PartialEq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub is_main: bool,
}

#[derive(Clone, Debug)]
pub struct RepoInfo {
    pub path: PathBuf,
    pub name: String,
    pub worktrees: Vec<Worktree>,
}

pub fn repo_name(repo: &Path) -> String {
    repo.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| repo.display().to_string())
}

/// A `git` that cannot stop to ask anything.
///
/// Hangar has no terminal to ask on: it is started from the desktop and its own stdin is the
/// shell's. A git that asks for a password, or an ssh that asks for a passphrase, therefore
/// waits for an answer that can never arrive. Every one of these turns the question into a
/// failure, which the caller can show, instead of a wait nobody can see.
fn base(repo: &Path) -> Command {
    let mut command = crate::platform::command("git");
    command.arg("-C").arg(repo);
    // A repository's own config could name a program as its file monitor, which every status
    // would then run; Hangar's background calls never run what a cloned repository asks for.
    command.args(["-c", "core.fsmonitor=false"]);
    command.env("GIT_TERMINAL_PROMPT", "0");
    // An answer of one empty line: git takes it as no credential and gives up.
    command.env("GIT_ASKPASS", "echo");
    command.env("SSH_ASKPASS_REQUIRE", "never");
    command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=5");
    command
}

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let out = base(repo).args(args).output().context("failed to run git")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Runs a command to its end, or kills it once `limit` has passed.
///
/// The output goes nowhere, which is what makes the wait safe: a child whose pipe fills up
/// blocks until someone reads it, and nothing here is reading while it waits.
fn run_bounded(mut command: Command, limit: Duration) -> Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("failed to run git")?;
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait().context("failed to wait for git")? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => bail!("git terminó con {status}"),
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                bail!("no respondió en {} s", limit.as_secs());
            }
            None => std::thread::sleep(POLL),
        }
    }
}

/// Brings `origin` up to date, and gives up instead of waiting for ever.
///
/// Nobody here needs it to succeed, only to end: without it the base commit is whatever the
/// local refs already know.
pub fn fetch_origin(repo: &Path) -> Result<()> {
    let mut command = base(repo);
    command.args(["fetch", "origin", "--quiet"]);
    run_bounded(command, NETWORK_TIMEOUT).context("no pude hacer fetch de origin")
}

pub fn scan(repos: &[PathBuf]) -> Vec<RepoInfo> {
    repos
        .iter()
        .map(|repo| RepoInfo {
            path: repo.clone(),
            name: repo_name(repo),
            worktrees: list_worktrees(repo),
        })
        .collect()
}

/// What git answered for each repo, and the files it answered from.
static LISTED: LazyLock<Mutex<HashMap<PathBuf, (Evidence, String)>>> =
    LazyLock::new(Mutex::default);

type Evidence = Vec<(PathBuf, Option<Vec<u8>>)>;

/// The files a worktree list is made of, or `None` when they cannot tell.
///
/// Reading them costs far less than a process, and on Windows the antivirus looks at each one.
fn evidence(repo: &Path) -> Option<Evidence> {
    let dir = repo.join(".git");
    let head = std::fs::read(dir.join("HEAD")).ok()?;
    // With reftable this file never changes, and the branch is somewhere else.
    if head.starts_with(b"ref: refs/heads/.invalid") {
        return None;
    }
    let mut found = vec![(dir.join("HEAD"), Some(head))];
    found.push((dir.join("config"), std::fs::read(dir.join("config")).ok()));
    match std::fs::read_dir(dir.join("worktrees")) {
        Ok(entries) => {
            for entry in entries {
                let path = entry.ok()?.path();
                for name in ["HEAD", "gitdir"] {
                    let file = path.join(name);
                    let text = std::fs::read(&file).ok();
                    found.push((file, text));
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    found.sort();
    Some(found)
}

pub fn list_worktrees(repo: &Path) -> Vec<Worktree> {
    // Read before git is asked: a change in between is then seen on the next call.
    let now = evidence(repo);
    if let (Some(now), Ok(listed)) = (&now, LISTED.lock())
        && let Some((before, text)) = listed.get(repo)
        && before == now
    {
        return parse_porcelain(text);
    }
    let Ok(text) = git(repo, &["worktree", "list", "--porcelain"]) else {
        return Vec::new();
    };
    let found = parse_porcelain(&text);
    if let (Some(now), Ok(mut listed)) = (now, LISTED.lock()) {
        listed.insert(repo.to_path_buf(), (now, text));
    }
    found
}

fn parse_porcelain(text: &str) -> Vec<Worktree> {
    let mut result = Vec::new();
    for (index, block) in text.split("\n\n").filter(|b| !b.trim().is_empty()).enumerate() {
        let mut path = None;
        let mut branch = None;
        let mut bare = false;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(PathBuf::from(p));
            } else if let Some(b) = line.strip_prefix("branch ") {
                branch = Some(b.trim_start_matches("refs/heads/").to_string());
            } else if line == "detached" {
                branch = Some("(detached)".into());
            } else if line == "bare" {
                bare = true;
            }
        }
        if let Some(path) = path
            && !bare
            && path.exists()
        {
            result.push(Worktree { path, branch, is_main: index == 0 });
        }
    }
    result
}

/// The first of `name`, `name-2`, `name-3`... with neither a folder nor a local branch.
///
/// The automatic name only changes once a minute, so two quick worktrees would collide.
pub fn free_branch_name(repo: &Path, workspaces_dir: &Path, name: &str) -> String {
    let parent = workspaces_dir.join(repo_name(repo));
    let taken = |candidate: &str| {
        parent.join(candidate).exists()
            || git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{candidate}")])
                .is_ok()
    };
    if !taken(name) {
        return name.to_string();
    }
    (2..)
        .map(|n| format!("{name}-{n}"))
        .find(|candidate| !taken(candidate))
        .unwrap_or_else(|| name.to_string())
}

/// Creates `<workspaces_dir>/<repo>/<dir>` on a new branch from the remote default branch.
pub fn add_worktree(repo: &Path, workspaces_dir: &Path, branch: &str) -> Result<PathBuf> {
    let branch = branch.trim().replace(' ', "-");
    if branch.is_empty() {
        bail!("el nombre está vacío");
    }
    let dir_name = branch.rsplit('/').next().unwrap_or(&branch).to_string();
    let dest = workspaces_dir.join(repo_name(repo)).join(&dir_name);
    if dest.exists() {
        bail!("ya existe {}", dest.display());
    }
    // Best effort: a remote that is slow or asks for a password must not hold the dialog.
    if let Err(e) = fetch_origin(repo) {
        eprintln!("hangar: {e}, sigo con lo que hay local");
    }
    let base = git(repo, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "HEAD".into());
    let dest_str = dest.to_string_lossy().into_owned();
    let branch_exists =
        git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok();
    if branch_exists {
        git(repo, &["worktree", "add", &dest_str, &branch])?;
    } else {
        git(repo, &["worktree", "add", "-b", &branch, &dest_str, &base])?;
    }
    Ok(dest)
}

/// Brings a worktree up to date with the remote default branch, without inventing a merge.
///
/// Returns what happened, in Spanish, because the caller shows it to the user directly.
pub fn fast_forward(worktree: &Path) -> Result<String> {
    fetch_origin(worktree)?;
    let base = git(worktree, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
        .map(|s| s.trim().to_string())
        .context("el remoto no tiene rama principal")?;
    let before = git(worktree, &["rev-parse", "HEAD"])?.trim().to_string();
    let out = git(worktree, &["merge", "--ff-only", &base]);
    match out {
        Ok(_) => {
            let after = git(worktree, &["rev-parse", "HEAD"])?.trim().to_string();
            if before == after {
                Ok(format!("Ya estaba al día con {base}."))
            } else {
                let count = git(worktree, &["rev-list", "--count", &format!("{before}..{after}")])
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|_| "varios".into());
                Ok(format!("Actualizado con {base}: {count} commits nuevos."))
            }
        }
        // A worktree with its own commits cannot fast-forward, and rebasing it under a running
        // agent is not something to do without being asked.
        Err(e) => bail!(
            "No se puede avanzar directo sobre {base}.\nTiene commits propios o cambios sin guardar.\n\n{e}"
        ),
    }
}

/// The `origin` URL of a repository, for building a link to it.
pub fn remote_url(repo: &Path) -> Option<String> {
    let out = git(repo, &["remote", "get-url", "origin"]).ok()?;
    let url = out.trim().to_string();
    (!url.is_empty()).then_some(url)
}

/// Removes a worktree. Without `force` it refuses, rather than forces, when it still holds work.
///
/// `git worktree remove` already declines a worktree with uncommitted changes or untracked
/// files, which is the behaviour to keep for the menu: the point of the confirmation is the
/// folder, not the work inside it. `force` is for `hangar close --worktree --force`, which
/// the user asked for by saying the work can go.
pub fn remove_worktree(repo: &Path, worktree: &Path, force: bool) -> Result<String> {
    let path = worktree.to_string_lossy().into_owned();
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&path);
    match git(repo, &args) {
        Ok(_) => Ok(format!("Worktree borrado:\n{path}")),
        Err(e) => bail!(
            "Git no quiso borrar el worktree, así que no se borró nada.\n\n{e}\n\nSuele ser por cambios sin guardar o archivos sin seguir."
        ),
    }
}

/// Deletes a local branch only when git agrees nothing is lost, and says whether it did.
///
/// `git branch -d` checks the branch is merged into its upstream, or into `HEAD` when it has
/// none, so an unpushed branch survives a forced worktree removal.
pub fn delete_branch_if_merged(repo: &Path, branch: &str) -> bool {
    git(repo, &["branch", "-d", branch]).is_ok()
}

/// Whether `hangar close --worktree` may delete a worktree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloseVerdict {
    Allowed,
    /// Why not, in words the agent can pass on.
    Refused(String),
}

/// Decides whether an agent may delete its worktree without anyone confirming.
///
/// "Nothing pending" means no uncommitted or untracked files and every commit on the
/// upstream, or in the default branch when there is no upstream. `force` skips that check,
/// never the one that keeps a repository's main checkout.
pub fn check_worktree_close(worktree: &Path, force: bool) -> CloseVerdict {
    match is_main_worktree(worktree) {
        Ok(false) => {}
        Ok(true) => {
            return CloseVerdict::Refused(format!(
                "{} is the main checkout of its repository, not a worktree, and it is never removed",
                worktree.display()
            ));
        }
        Err(e) => {
            return CloseVerdict::Refused(format!(
                "could not tell whether {} is a git worktree: {e}",
                worktree.display()
            ));
        }
    }
    // `git worktree remove` refuses these two itself, and it runs after the agent is answered,
    // so checking them here is what lets the agent hear why nothing was deleted.
    match removal_blockers(worktree, force) {
        Ok(None) => {}
        Ok(Some(reason)) => return CloseVerdict::Refused(reason),
        Err(e) => {
            return CloseVerdict::Refused(format!(
                "could not check whether git can remove it: {e}"
            ));
        }
    }
    if force {
        return CloseVerdict::Allowed;
    }
    match close_blockers(worktree) {
        Ok(reasons) if reasons.is_empty() => CloseVerdict::Allowed,
        Ok(reasons) => CloseVerdict::Refused(format!(
            "the worktree still has {}. Commit and push it first, or pass --force if the user said to discard it",
            reasons.join(" and ")
        )),
        Err(e) => {
            CloseVerdict::Refused(format!("could not check the worktree for pending work: {e}"))
        }
    }
}

/// What makes `git worktree remove` refuse, as Hangar calls it: a lock, which a single
/// `--force` does not override, and submodules, which only `--force` gets past.
fn removal_blockers(worktree: &Path, force: bool) -> Result<Option<String>> {
    let dir = git(worktree, &["rev-parse", "--path-format=absolute", "--git-dir"])?;
    let dir = PathBuf::from(dir.trim());
    if dir.join("locked").exists() {
        return Ok(Some(
            "the worktree is locked (git worktree lock), so git will not remove it. Unlock it first"
                .into(),
        ));
    }
    if force {
        return Ok(None);
    }
    let staged = git(worktree, &["ls-files", "--stage"])?;
    let gitlinks = staged.lines().any(|line| line.starts_with("160000 "));
    if gitlinks || dir.join("modules").exists() {
        return Ok(Some(
            "the worktree contains submodules, which git only removes with --force".into(),
        ));
    }
    Ok(None)
}

/// A linked worktree keeps its own git dir inside the main one; the main checkout does not.
fn is_main_worktree(path: &Path) -> Result<bool> {
    let dir = git(path, &["rev-parse", "--path-format=absolute", "--git-dir"])?;
    let common = git(path, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    Ok(dir.trim() == common.trim())
}

/// What would be lost with the worktree, one phrase per kind; empty when nothing would.
fn close_blockers(worktree: &Path) -> Result<Vec<String>> {
    let mut reasons = Vec::new();
    let status = git(worktree, &["status", "--porcelain", "--untracked-files=all"])?;
    let changed = status.lines().filter(|l| !l.trim().is_empty()).count();
    if changed > 0 {
        reasons.push(format!("{changed} uncommitted or untracked file(s)"));
    }
    let count = |range: &[&str]| -> Result<usize> {
        let mut args = vec!["rev-list", "--count"];
        args.extend_from_slice(range);
        git(worktree, &args)?.trim().parse().context("git gave a count that is not a number")
    };
    match git(worktree, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]) {
        Ok(upstream) => {
            let upstream = upstream.trim();
            let ahead = count(&[&format!("{upstream}..HEAD")])?;
            if ahead > 0 {
                reasons.push(format!("{ahead} commit(s) not on its upstream {upstream}"));
            }
        }
        Err(_) => {
            let base = default_branch(worktree)
                .context("it has no upstream and no default branch to compare it with")?;
            let ahead = count(&["HEAD", "--not", &base])?;
            if ahead > 0 {
                reasons.push(format!(
                    "{ahead} commit(s) not in the default branch {base}, and no upstream"
                ));
            }
        }
    }
    Ok(reasons)
}

/// The branch new worktrees start from: the remote's default, or a local main or master.
fn default_branch(path: &Path) -> Option<String> {
    if let Ok(name) = git(path, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
    {
        return Some(name.trim().to_string());
    }
    ["origin/main", "origin/master", "main", "master"]
        .into_iter()
        .find(|name| git(path, &["rev-parse", "--verify", "--quiet", name]).is_ok())
        .map(str::to_string)
}

/// Work in a worktree that deleting it would put at risk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PendingWork {
    /// Files changed, added or untracked, as `git status` lists them.
    pub uncommitted: usize,
    /// Commits on this branch that no remote branch has.
    pub unpushed: usize,
}

impl PendingWork {
    /// The warning the confirmation window shows, or `None` when everything is saved remotely.
    pub fn warning(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.uncommitted > 0 {
            parts.push(format!("{} archivo(s) con cambios sin commit", self.uncommitted));
        }
        if self.unpushed > 0 {
            parts.push(format!("{} commit(s) sin subir", self.unpushed));
        }
        (!parts.is_empty()).then(|| format!("Ojo: este worktree tiene {}.", parts.join(" y ")))
    }
}

/// Counts what would be lost with the worktree.
///
/// Commits are compared against every remote branch rather than the upstream, because a branch
/// an agent made locally often has no upstream yet and all its commits are still unpushed.
pub fn pending_work(worktree: &Path) -> Result<PendingWork> {
    let status = git(worktree, &["status", "--porcelain"])?;
    let unpushed = git(worktree, &["rev-list", "--count", "HEAD", "--not", "--remotes"])?;
    Ok(PendingWork {
        uncommitted: status.lines().filter(|l| !l.trim().is_empty()).count(),
        unpushed: unpushed.trim().parse().context("git gave a count that is not a number")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_git_never_runs_the_repositorys_file_monitor() {
        let args: Vec<_> = base(Path::new("/r")).get_args().map(|a| a.to_owned()).collect();
        let at = args
            .iter()
            .position(|a| a == "core.fsmonitor=false")
            .unwrap_or_else(|| panic!("{args:?}"));
        assert_eq!(args[at - 1], "-c");
    }

    #[test]
    fn parses_main_and_linked_worktrees() {
        // Folders that exist on every system, since a listed folder that is gone is skipped.
        let (main, linked) = (std::env::current_dir().unwrap(), std::env::temp_dir());
        let text = format!(
            "worktree {}\nHEAD abc\nbranch refs/heads/main\n\nworktree {}\nHEAD def\ndetached\n\n",
            main.display(),
            linked.display()
        );
        let wts = parse_porcelain(&text);
        assert_eq!(wts.len(), 2);
        assert_eq!(wts[0].branch.as_deref(), Some("main"));
        assert!(wts[0].is_main);
        assert_eq!(wts[1].branch.as_deref(), Some("(detached)"));
        assert!(!wts[1].is_main);
    }

    #[test]
    fn a_command_that_does_not_end_is_killed_and_reported() {
        let mut sleeper = crate::platform::command("sleep");
        sleeper.arg("30");
        let started = Instant::now();
        let outcome = run_bounded(sleeper, Duration::from_millis(200));
        let waited = started.elapsed();

        let error = outcome.expect_err("a sleep of 30 s cannot have finished").to_string();
        assert!(error.contains("no respondió"), "{error}");
        assert!(waited < Duration::from_secs(5), "it waited {waited:?} instead of giving up");
    }

    #[test]
    fn a_command_that_ends_is_waited_for_and_its_failure_reported() {
        assert!(run_bounded(crate::platform::command("true"), Duration::from_secs(5)).is_ok());
        let failed = run_bounded(crate::platform::command("false"), Duration::from_secs(5));
        assert!(failed.is_err(), "a command that exits non-zero is not a success");
    }

    /// Two quick worktrees in the same minute get the same stamp; the second must not fail.
    #[test]
    fn a_taken_automatic_name_gets_a_numbered_one() {
        let root = std::env::temp_dir().join(format!("hangar-free-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("app");
        let workspaces = root.join("workspaces");
        std::fs::create_dir_all(&repo).expect("the test folder could not be created");
        git(&repo, &["init", "--quiet"]).expect("the test repository could not be created");
        git(&repo, &["commit", "--quiet", "--allow-empty", "-m", "start"])
            .expect("the first commit could not be made");

        assert_eq!(free_branch_name(&repo, &workspaces, "wt-1112-0830"), "wt-1112-0830");

        std::fs::create_dir_all(workspaces.join("app").join("wt-1112-0830")).unwrap();
        assert_eq!(free_branch_name(&repo, &workspaces, "wt-1112-0830"), "wt-1112-0830-2");

        git(&repo, &["branch", "wt-1112-0830-2"]).expect("the branch could not be made");
        assert_eq!(free_branch_name(&repo, &workspaces, "wt-1112-0830"), "wt-1112-0830-3");

        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    /// The remote is a path that does not exist, so git fails without touching the network.
    #[test]
    fn a_fetch_that_cannot_work_fails_instead_of_waiting() {
        let dir = std::env::temp_dir().join(format!("hangar-fetch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the test folder could not be created");
        let missing = dir.join("there-is-no-repo-here").to_string_lossy().into_owned();
        git(&dir, &["init", "--quiet"]).expect("the test repository could not be created");
        git(&dir, &["remote", "add", "origin", &missing]).expect("the remote could not be added");

        let started = Instant::now();
        let error = fetch_origin(&dir).expect_err("there is nothing to fetch from").to_string();
        assert!(error.contains("fetch de origin"), "{error}");
        assert!(started.elapsed() < NETWORK_TIMEOUT, "it waited for the whole limit");
        std::fs::remove_dir_all(&dir).expect("the test folder could not be removed");
    }

    #[test]
    fn pending_work_counts_unsaved_files_and_unpushed_commits() {
        let root = std::env::temp_dir().join(format!("hangar-pending-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (origin, clone) = (root.join("origin"), root.join("clone"));
        std::fs::create_dir_all(&origin).expect("the test folder could not be created");
        git(&origin, &["init", "--quiet"]).expect("the test repository could not be created");
        git(&origin, &["commit", "--quiet", "--allow-empty", "-m", "start"])
            .expect("the first commit could not be made");
        let (from, to) = (origin.to_string_lossy(), clone.to_string_lossy());
        git(&root, &["clone", "--quiet", &from, &to]).expect("the clone could not be made");

        let clean = pending_work(&clone).expect("a clean clone can be read");
        assert_eq!(clean, PendingWork::default());
        assert_eq!(clean.warning(), None);

        git(&clone, &["commit", "--quiet", "--allow-empty", "-m", "local"])
            .expect("the local commit could not be made");
        std::fs::write(clone.join("notes.txt"), "draft").expect("the file could not be written");
        let pending = pending_work(&clone).expect("the clone can be read");
        assert_eq!(pending, PendingWork { uncommitted: 1, unpushed: 1 });
        assert_eq!(
            pending.warning().as_deref(),
            Some(
                "Ojo: este worktree tiene 1 archivo(s) con cambios sin commit y 1 commit(s) sin subir."
            )
        );

        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }
    /// An origin, a clone of it, and a linked worktree of the clone on a new branch `feature`.
    ///
    /// The clone sets `origin/HEAD`, so the default branch is known the way it is in a real one.
    fn clone_with_worktree(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("hangar-close-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (seed, origin, clone, worktree) =
            (root.join("seed"), root.join("origin"), root.join("clone"), root.join("wt"));
        std::fs::create_dir_all(&seed).expect("the test folder could not be created");
        git(&seed, &["init", "--quiet"]).expect("the test repository could not be created");
        std::fs::write(seed.join("README"), "hello").expect("the file could not be written");
        git(&seed, &["add", "README"]).expect("the file could not be added");
        git(&seed, &["commit", "--quiet", "-m", "start"]).expect("the commit could not be made");
        let s = |p: &Path| p.to_string_lossy().into_owned();
        git(&root, &["clone", "--quiet", "--bare", &s(&seed), &s(&origin)])
            .expect("the origin could not be made");
        git(&root, &["clone", "--quiet", &s(&origin), &s(&clone)])
            .expect("the clone could not be made");
        git(&clone, &["worktree", "add", "--quiet", "-b", "feature", &s(&worktree)])
            .expect("the worktree could not be made");
        (root, clone, worktree)
    }

    #[test]
    fn the_worktree_list_is_remembered_until_git_changes_it() {
        let (root, clone, worktree) = clone_with_worktree("listed");
        let branches = || -> Vec<Option<String>> {
            list_worktrees(&clone).into_iter().map(|w| w.branch).collect()
        };
        let first = branches();
        assert_eq!(first.len(), 2);
        assert_eq!(first[1].as_deref(), Some("feature"));

        // Only an answer that was remembered can have this branch in it.
        let edit = |from: &str, to: &str| {
            let mut listed = LISTED.lock().expect("the list is not poisoned");
            let entry = listed.get_mut(&clone).expect("the answer was remembered");
            entry.1 = entry.1.replace(from, to);
        };
        edit("refs/heads/feature", "refs/heads/remembered");
        assert_eq!(branches()[1].as_deref(), Some("remembered"));

        git(&worktree, &["switch", "--quiet", "-c", "other"]).expect("the switch failed");
        assert_eq!(branches()[1].as_deref(), Some("other"));
        let path = worktree.to_string_lossy().into_owned();
        git(&clone, &["worktree", "remove", "--force", &path]).expect("the removal failed");
        assert_eq!(branches().len(), 1);
        git(&clone, &["switch", "--quiet", "-c", "main2"]).expect("the switch failed");
        assert_eq!(branches()[0].as_deref(), Some("main2"));
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    fn refused(verdict: CloseVerdict) -> String {
        match verdict {
            CloseVerdict::Refused(reason) => reason,
            CloseVerdict::Allowed => panic!("the close was allowed"),
        }
    }

    #[test]
    fn a_worktree_with_nothing_new_may_be_closed() {
        let (root, _clone, wt) = clone_with_worktree("clean");
        assert_eq!(check_worktree_close(&wt, false), CloseVerdict::Allowed);
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn a_worktree_whose_commits_are_pushed_may_be_closed() {
        let (root, _clone, wt) = clone_with_worktree("pushed");
        git(&wt, &["commit", "--quiet", "--allow-empty", "-m", "work"]).unwrap();
        git(&wt, &["push", "--quiet", "-u", "origin", "feature"]).unwrap();
        assert_eq!(check_worktree_close(&wt, false), CloseVerdict::Allowed);
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn uncommitted_changes_block_the_close() {
        let (root, _clone, wt) = clone_with_worktree("dirty");
        std::fs::write(wt.join("README"), "changed").unwrap();
        let reason = refused(check_worktree_close(&wt, false));
        assert!(reason.contains("1 uncommitted or untracked file"), "{reason}");
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn untracked_files_block_the_close() {
        let (root, _clone, wt) = clone_with_worktree("untracked");
        std::fs::create_dir_all(wt.join("notes")).unwrap();
        std::fs::write(wt.join("notes/draft.txt"), "draft").unwrap();
        let reason = refused(check_worktree_close(&wt, false));
        assert!(reason.contains("1 uncommitted or untracked file"), "{reason}");
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn commits_missing_from_the_upstream_block_the_close() {
        let (root, _clone, wt) = clone_with_worktree("unpushed");
        git(&wt, &["push", "--quiet", "-u", "origin", "feature"]).unwrap();
        git(&wt, &["commit", "--quiet", "--allow-empty", "-m", "later"]).unwrap();
        let reason = refused(check_worktree_close(&wt, false));
        assert!(reason.contains("1 commit(s) not on its upstream origin/feature"), "{reason}");
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn without_an_upstream_commits_missing_from_the_default_branch_block_the_close() {
        let (root, _clone, wt) = clone_with_worktree("no-upstream");
        git(&wt, &["commit", "--quiet", "--allow-empty", "-m", "local only"]).unwrap();
        let reason = refused(check_worktree_close(&wt, false));
        assert!(reason.contains("1 commit(s) not in the default branch"), "{reason}");
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn the_main_checkout_is_never_closed_even_when_forced() {
        let (root, clone, _wt) = clone_with_worktree("main");
        for force in [false, true] {
            let reason = refused(check_worktree_close(&clone, force));
            assert!(reason.contains("main checkout"), "{reason}");
        }
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn a_locked_worktree_is_refused_even_when_forced() {
        let (root, clone, wt) = clone_with_worktree("locked");
        let s = wt.to_string_lossy().into_owned();
        git(&clone, &["worktree", "lock", "--reason", "kept", &s]).unwrap();
        for force in [false, true] {
            let reason = refused(check_worktree_close(&wt, force));
            assert!(reason.contains("locked"), "{reason}");
        }
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn a_worktree_with_submodules_is_refused_unless_forced() {
        let (root, _clone, wt) = clone_with_worktree("submodule");
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        git(&sub, &["init", "--quiet"]).unwrap();
        git(&sub, &["commit", "--quiet", "--allow-empty", "-m", "sub"]).unwrap();
        let from = sub.to_string_lossy().into_owned();
        git(
            &wt,
            &["-c", "protocol.file.allow=always", "submodule", "add", "--quiet", &from, "sub"],
        )
        .unwrap();
        git(&wt, &["commit", "--quiet", "-m", "add sub"]).unwrap();
        git(&wt, &["push", "--quiet", "-u", "origin", "feature"]).unwrap();
        let reason = refused(check_worktree_close(&wt, false));
        assert!(reason.contains("submodule"), "{reason}");
        assert_eq!(check_worktree_close(&wt, true), CloseVerdict::Allowed);
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn force_skips_the_pending_work_check() {
        let (root, _clone, wt) = clone_with_worktree("force");
        std::fs::write(wt.join("README"), "changed").unwrap();
        git(&wt, &["commit", "--quiet", "--allow-empty", "-m", "local only"]).unwrap();
        assert_eq!(check_worktree_close(&wt, true), CloseVerdict::Allowed);
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn a_forced_removal_deletes_the_folder_and_keeps_an_unmerged_branch() {
        let (root, clone, wt) = clone_with_worktree("discard");
        git(&wt, &["commit", "--quiet", "--allow-empty", "-m", "local only"]).unwrap();
        std::fs::write(wt.join("scratch.txt"), "x").unwrap();
        remove_worktree(&clone, &wt, true).expect("a forced removal succeeds");
        assert!(!wt.exists(), "the worktree folder is gone");
        assert!(!delete_branch_if_merged(&clone, "feature"), "unmerged work keeps its branch");
        assert!(git(&clone, &["rev-parse", "--verify", "--quiet", "refs/heads/feature"]).is_ok());
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }

    #[test]
    fn a_pushed_branch_is_deleted_with_its_worktree() {
        let (root, clone, wt) = clone_with_worktree("tidy");
        git(&wt, &["commit", "--quiet", "--allow-empty", "-m", "work"]).unwrap();
        git(&wt, &["push", "--quiet", "-u", "origin", "feature"]).unwrap();
        remove_worktree(&clone, &wt, false).expect("a clean worktree is removed");
        assert!(delete_branch_if_merged(&clone, "feature"), "a pushed branch goes");
        assert!(git(&clone, &["rev-parse", "--verify", "--quiet", "refs/heads/feature"]).is_err());
        std::fs::remove_dir_all(&root).expect("the test folder could not be removed");
    }
}
