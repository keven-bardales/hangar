//! The git commands this crate runs, each with the flags that keep its output parseable.

use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::{Command, Stdio};

/// `git -C <worktree>` with the settings that make output machine-readable whatever the
/// user's config says: no colour, no external diff tool, paths unquoted. A file monitor the
/// repository's own config names is never run, since that would run any program it chose.
pub fn git(worktree: &Path) -> Command {
    let mut command = hangar_core::platform::command("git");
    command
        .arg("-C")
        .arg(worktree)
        .args(["-c", "core.quotePath=false", "-c", "color.ui=never", "-c", "core.fsmonitor=false"])
        .stdin(Stdio::null());
    command
}

/// Runs a git command and returns stdout, failing with git's own message.
pub fn run(mut command: Command) -> Result<Vec<u8>> {
    let out = command.output().context("could not run git")?;
    if !out.status.success() {
        bail!("git failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

/// Splits `-z` output into its entries.
pub fn nul_separated(bytes: &[u8]) -> impl Iterator<Item = String> + '_ {
    bytes
        .split(|b| *b == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
}

/// Whether `worktree` is inside a git repository.
pub fn is_repository(worktree: &Path) -> bool {
    git(worktree)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repositorys_file_monitor_is_never_run() {
        let args: Vec<_> = git(Path::new("/r")).get_args().map(|a| a.to_owned()).collect();
        let at = args
            .iter()
            .position(|a| a == "core.fsmonitor=false")
            .unwrap_or_else(|| panic!("{args:?}"));
        assert_eq!(args[at - 1], "-c");
    }
}
