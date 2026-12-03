use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PrState {
    Open,
    Draft,
    Merged,
    Closed,
}

impl PrState {
    pub fn css_class(self) -> &'static str {
        match self {
            PrState::Open => "pr-open",
            PrState::Draft => "pr-draft",
            PrState::Merged => "pr-merged",
            PrState::Closed => "pr-closed",
        }
    }

    pub fn dot(self) -> &'static str {
        match self {
            PrState::Open => "●",
            PrState::Draft => "◌",
            PrState::Merged => "◆",
            PrState::Closed => "✕",
        }
    }

    /// The name shown in the interface, which is in Spanish.
    pub fn label(self) -> &'static str {
        match self {
            PrState::Open => "abierto",
            PrState::Draft => "borrador",
            PrState::Merged => "integrado",
            PrState::Closed => "cerrado",
        }
    }

    /// The state a [`PrState::slug`] names.
    pub fn from_slug(slug: &str) -> Option<PrState> {
        [PrState::Open, PrState::Draft, PrState::Merged, PrState::Closed]
            .into_iter()
            .find(|state| state.slug() == slug)
    }

    /// The stable spelling the daemon's protocol carries.
    pub fn slug(self) -> &'static str {
        match self {
            PrState::Open => "open",
            PrState::Draft => "draft",
            PrState::Merged => "merged",
            PrState::Closed => "closed",
        }
    }
}

/// Names the `gh` program to run instead of the one on `PATH`, for a test's fake `gh` or a
/// machine where it lives elsewhere.
pub const GH_ENV: &str = "HANGAR_GH";

fn gh() -> std::process::Command {
    crate::platform::command(std::env::var_os(GH_ENV).unwrap_or_else(|| "gh".into()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pr {
    pub number: u64,
    pub state: PrState,
    pub url: String,
}

/// What `gh pr view --json number,state,isDraft` prints.
#[derive(Deserialize)]
struct GhPr {
    number: u64,
    state: String,
    #[serde(rename = "isDraft", default)]
    is_draft: bool,
    #[serde(default)]
    url: String,
}

fn parse(json: &str) -> Option<Pr> {
    let gh: GhPr = serde_json::from_str(json).ok()?;
    let state = state_of(&gh)?;
    Some(Pr { number: gh.number, state, url: gh.url })
}

fn state_of(gh: &GhPr) -> Option<PrState> {
    // A draft is still OPEN for GitHub, so the flag decides before the state does.
    match gh.state.to_ascii_uppercase().as_str() {
        "MERGED" => Some(PrState::Merged),
        "CLOSED" => Some(PrState::Closed),
        _ if gh.is_draft => Some(PrState::Draft),
        "OPEN" => Some(PrState::Open),
        _ => None,
    }
}

/// A GitHub account, as the directory holding its `gh` credentials.
///
/// `gh` keeps one active account at a time, so switching is global and useless here: the user has
/// repos that belong to different accounts open at once. Pointing `GH_CONFIG_DIR` at a different
/// directory per call gives each repo the account that can actually see it.
pub type Account = PathBuf;

/// Every `gh` account this machine has credentials for.
///
/// The default `~/.config/gh` comes first, then any sibling `gh-*` directory, which is where a
/// second account lands when it logs in with `GH_CONFIG_DIR` set. Nothing has to be configured:
/// a directory with a `hosts.yml` is an account.
pub fn accounts() -> Vec<Account> {
    let mut found = Vec::new();
    let Some(base) = dirs::config_dir() else { return found };

    let default = base.join(if cfg!(windows) { "GitHub CLI" } else { "gh" });
    if default.join("hosts.yml").is_file() {
        found.push(default);
    }
    // The extra accounts are made by hand, under `~/.config` on every system.
    let extras = if cfg!(windows) { crate::config::home().join(".config") } else { base };
    let Ok(entries) = std::fs::read_dir(&extras) else { return found };
    let mut extra: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("gh-") && n != "gh")
                && p.join("hosts.yml").is_file()
        })
        .collect();
    extra.sort();
    found.extend(extra);
    found
}

/// The account's name, for reporting. `None` when `gh` cannot say.
pub fn account_name(account: &Account) -> Option<String> {
    let out = crate::platform::command("gh")
        .env("GH_CONFIG_DIR", account)
        .args(["api", "user", "--jq", ".login"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// Asks one account's `gh` about the pull request of the branch checked out in `worktree`.
///
/// Returns `None` for every ordinary reason there is no answer: no pull request, no `gh`
/// installed, no network, a repository with no GitHub remote, or this account not being able to
/// see that repository. None of those is worth an error in the interface, so the row simply
/// shows no badge.
pub fn lookup_as(worktree: &Path, account: Option<&Account>) -> Option<Pr> {
    let mut command = gh();
    command.current_dir(worktree).args(["pr", "view", "--json", "number,state,isDraft,url"]);
    if let Some(account) = account {
        command.env("GH_CONFIG_DIR", account);
    }
    let out = command.output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse(&String::from_utf8_lossy(&out.stdout))
}

/// What one scan found: the pull requests, and which account answered for each worktree.
pub struct Scan {
    pub prs: HashMap<PathBuf, Pr>,
    /// Remembered so the next scan asks the right account first instead of trying them all.
    pub answered_by: HashMap<PathBuf, Account>,
}

/// Looks up every worktree given. Runs off the main thread: each call is a network round trip.
///
/// A worktree whose account is already known costs one call. A new one costs up to one call per
/// account, because the only reliable way to know which account can see a repository is to ask:
/// the remote's owner does not say who has access to it. The answer is then remembered.
pub fn scan(
    worktrees: &[PathBuf],
    accounts: &[Account],
    known: &HashMap<PathBuf, Account>,
) -> Scan {
    let (prs, answered_by) = scan_by(worktrees, accounts, known, lookup_as);
    Scan { prs, answered_by }
}

/// What a status scan found: each worktree's pull request with its checks and review, and
/// which account answered for each worktree.
pub struct StatusScan {
    pub prs: HashMap<PathBuf, PrStatus>,
    pub answered_by: HashMap<PathBuf, Account>,
}

/// [`scan`] asking for the checks and the review decision too, in the same call per worktree.
pub fn scan_status(
    worktrees: &[PathBuf],
    accounts: &[Account],
    known: &HashMap<PathBuf, Account>,
) -> StatusScan {
    let (prs, answered_by) = scan_by(worktrees, accounts, known, lookup_status_as);
    StatusScan { prs, answered_by }
}

type Found<T> = (HashMap<PathBuf, T>, HashMap<PathBuf, Account>);

fn scan_by<T>(
    worktrees: &[PathBuf],
    accounts: &[Account],
    known: &HashMap<PathBuf, Account>,
    lookup: impl Fn(&Path, Option<&Account>) -> Option<T>,
) -> Found<T> {
    let mut prs = HashMap::new();
    let mut answered_by = HashMap::new();

    for worktree in worktrees {
        // The account that answered last time goes first; with none known, every account is
        // tried in order, and an empty list falls back to whatever `gh` is configured to use.
        let mut order: Vec<Option<&Account>> = Vec::new();
        if let Some(preferred) = known.get(worktree) {
            order.push(Some(preferred));
        }
        if accounts.is_empty() {
            order.push(None);
        }
        for account in accounts {
            if known.get(worktree) != Some(account) {
                order.push(Some(account));
            }
        }

        for account in order {
            if let Some(pr) = lookup(worktree, account) {
                prs.insert(worktree.clone(), pr);
                if let Some(account) = account {
                    answered_by.insert(worktree.clone(), account.clone());
                }
                break;
            }
        }
    }
    (prs, answered_by)
}

/// A pull request with what decides its next step: its checks and its review.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrStatus {
    pub number: u64,
    /// A [`PrState::slug`]: open, draft, merged or closed.
    pub state: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub checks: Checks,
    /// `approved`, `changes-requested` or `review-required`; `None` when GitHub gives none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
}

/// A pull request's checks, counted.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Checks {
    pub passing: u32,
    pub failing: u32,
    pub running: u32,
    /// The names of the failing ones, in GitHub's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<String>,
}

/// The fields [`lookup_status_as`] asks `gh` for.
pub const STATUS_FIELDS: &str = "number,state,isDraft,url,title,statusCheckRollup,reviewDecision";

/// What `gh pr view --json` prints for [`STATUS_FIELDS`].
#[derive(Deserialize)]
struct GhStatus {
    #[serde(flatten)]
    pr: GhPr,
    #[serde(default)]
    title: String,
    #[serde(rename = "statusCheckRollup", default)]
    checks: Option<Vec<serde_json::Value>>,
    #[serde(rename = "reviewDecision", default)]
    review: Option<String>,
}

enum Verdict {
    Passing,
    Running,
    Failing,
}

fn verdict(check: &serde_json::Value) -> Verdict {
    let text = |field: &str| check[field].as_str().unwrap_or_default().to_ascii_uppercase();
    match check["__typename"].as_str() {
        Some("StatusContext") => match text("state").as_str() {
            "SUCCESS" => Verdict::Passing,
            "PENDING" | "EXPECTED" | "" => Verdict::Running,
            _ => Verdict::Failing,
        },
        _ if text("status") != "COMPLETED" => Verdict::Running,
        _ => match text("conclusion").as_str() {
            "SUCCESS" | "NEUTRAL" | "SKIPPED" => Verdict::Passing,
            _ => Verdict::Failing,
        },
    }
}

/// Reads what `gh` printed for [`STATUS_FIELDS`].
pub fn parse_status(json: &str) -> Option<PrStatus> {
    let gh: GhStatus = serde_json::from_str(json).ok()?;
    let state = state_of(&gh.pr)?;
    let mut checks = Checks::default();
    for check in gh.checks.unwrap_or_default() {
        match verdict(&check) {
            Verdict::Passing => checks.passing += 1,
            Verdict::Running => checks.running += 1,
            Verdict::Failing => {
                checks.failing += 1;
                let name = check["name"].as_str().or_else(|| check["context"].as_str());
                checks.failed.push(name.unwrap_or("?").to_string());
            }
        }
    }
    let review = gh
        .review
        .map(|r| r.trim().to_ascii_lowercase().replace('_', "-"))
        .filter(|r| !r.is_empty());
    Some(PrStatus {
        number: gh.pr.number,
        state: state.slug().into(),
        url: gh.pr.url,
        title: gh.title,
        checks,
        review,
    })
}

/// [`lookup_as`] with the checks and the review decision, from the same single call.
pub fn lookup_status_as(worktree: &Path, account: Option<&Account>) -> Option<PrStatus> {
    let mut command = gh();
    command.current_dir(worktree).args(["pr", "view", "--json", STATUS_FIELDS]);
    if let Some(account) = account {
        command.env("GH_CONFIG_DIR", account);
    }
    let out = command.output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_status(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_url_so_the_badge_can_be_clicked() {
        let pr = parse(r#"{"number":9,"state":"OPEN","isDraft":false,"url":"https://x/pull/9"}"#)
            .unwrap();
        assert_eq!(pr.url, "https://x/pull/9");
    }

    #[test]
    fn reads_an_open_pull_request() {
        let pr = parse(r#"{"number":45,"state":"OPEN","isDraft":false}"#).unwrap();
        assert_eq!(pr, Pr { number: 45, state: PrState::Open, url: String::new() });
    }

    #[test]
    fn a_draft_is_a_draft_although_github_calls_it_open() {
        let pr = parse(r#"{"number":7,"state":"OPEN","isDraft":true}"#).unwrap();
        assert_eq!(pr.state, PrState::Draft);
    }

    #[test]
    fn reads_merged_and_closed() {
        assert_eq!(parse(r#"{"number":1,"state":"MERGED"}"#).unwrap().state, PrState::Merged);
        assert_eq!(parse(r#"{"number":2,"state":"CLOSED"}"#).unwrap().state, PrState::Closed);
    }

    #[test]
    fn reads_checks_and_the_review_decision() {
        let json = r#"{"number":87,"state":"OPEN","isDraft":false,"url":"https://x/pull/87",
            "title":"Add currency","reviewDecision":"CHANGES_REQUESTED","statusCheckRollup":[
            {"__typename":"CheckRun","name":"test","status":"COMPLETED","conclusion":"FAILURE"},
            {"__typename":"CheckRun","name":"lint","status":"COMPLETED","conclusion":"SUCCESS"},
            {"__typename":"CheckRun","name":"skip","status":"COMPLETED","conclusion":"SKIPPED"},
            {"__typename":"CheckRun","name":"e2e","status":"IN_PROGRESS","conclusion":""},
            {"__typename":"StatusContext","context":"ci/old","state":"ERROR"},
            {"__typename":"StatusContext","context":"ci/wait","state":"PENDING"}]}"#;
        assert_eq!(
            parse_status(json).unwrap(),
            PrStatus {
                number: 87,
                state: "open".into(),
                url: "https://x/pull/87".into(),
                title: "Add currency".into(),
                checks: Checks {
                    passing: 2,
                    failing: 2,
                    running: 2,
                    failed: vec!["test".into(), "ci/old".into()]
                },
                review: Some("changes-requested".into()),
            }
        );
        let bare = parse_status(r#"{"number":3,"state":"MERGED","reviewDecision":""}"#).unwrap();
        assert_eq!((bare.state.as_str(), bare.review), ("merged", None));
        assert_eq!(bare.checks, Checks::default());
        assert!(parse_status("nope").is_none());
    }

    #[test]
    fn rejects_what_is_not_a_pull_request() {
        assert!(parse("").is_none());
        assert!(parse("not json").is_none());
        assert!(parse(r#"{"number":3,"state":"WAT"}"#).is_none());
    }
}
