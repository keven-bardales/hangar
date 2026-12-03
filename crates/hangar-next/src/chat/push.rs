//! "Push" in the chat's right rail: `git push` of the worktree's branch, run off the window's
//! thread. A branch with no upstream yet is pushed to `origin` under its own name and set to
//! track it, as `git push -u origin HEAD`. Nothing asks for a password: a push that would
//! need one fails with git's own words instead of waiting.

use std::path::Path;
use std::process::Command;

/// The command for one push attempt, with prompts turned off.
fn git(folder: &Path, args: &[&str]) -> Command {
    let mut command = hangar_core::platform::command("git");
    command
        .arg("-C")
        .arg(folder)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=10")
        .stdin(std::process::Stdio::null());
    command
}

/// What git said, its last meaningful line, which is the one that names the outcome.
pub fn summary(said: &str) -> String {
    said.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with("remote:") && !l.starts_with("hint:"))
        .unwrap_or_default()
        .to_string()
}

/// Whether git refused because the branch tracks nothing yet.
pub fn needs_upstream(said: &str) -> bool {
    said.contains("has no upstream branch") || said.contains("no upstream branch")
}

fn run(folder: &Path, args: &[&str]) -> Result<String, String> {
    let out = git(folder, args).output().map_err(|e| format!("no pude correr git: {e}"))?;
    let said = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    match out.status.success() {
        true => Ok(said),
        false => Err(said),
    }
}

/// Pushes the branch checked out in `folder`; the answer is what the rail shows.
pub fn push(folder: &Path) -> Result<String, String> {
    let done = |said: String| {
        let line = summary(&said);
        if line.is_empty() || line.contains("Everything up-to-date") {
            "Nada nuevo que subir".to_string()
        } else {
            line
        }
    };
    match run(folder, &["push"]) {
        Ok(said) => Ok(done(said)),
        Err(said) if needs_upstream(&said) => {
            run(folder, &["push", "-u", "origin", "HEAD"]).map(done).map_err(|s| summary(&s))
        }
        Err(said) => Err(summary(&said)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_push_reads_as_its_last_line_and_knows_a_branch_with_no_upstream() {
        let said = "To github.com:k/h.git\n   5d7e5c8..b70a4bb  main -> main\n";
        assert_eq!(summary(said), "5d7e5c8..b70a4bb  main -> main");
        let refused =
            "fatal: The current branch x has no upstream branch.\nhint: use --set-upstream";
        assert!(needs_upstream(refused));
        assert_eq!(summary(refused), "fatal: The current branch x has no upstream branch.");
    }

    #[test]
    fn a_folder_with_no_repository_fails_with_gits_words() {
        let dir = std::env::temp_dir().join(format!("hangar-push-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let pushed = push(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(pushed.is_err(), "{pushed:?}");
    }
}
