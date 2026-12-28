//! The pull requests of a session's task: its branch's, the ones its conversation names or that
//! were attached to it, and the same from the other sessions of its worktree or of its ticket,
//! which is how one task spread over a backend and a frontend repository shows as one list.

use crate::links::ticket_keys;
use crate::pr::{Checks, PrStatus};
use crate::session_links::{Kind, LinkInfo, parse};

/// What one session brings to the list.
#[derive(Clone, Copy, Debug)]
pub struct SessionPrs<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub branch: &'a str,
    pub folder: &'a std::path::Path,
    /// The pull request of the branch checked out in its worktree.
    pub branch_pr: Option<&'a PrStatus>,
    /// The links the session keeps: attached ones and the ones found in its conversation.
    pub links: &'a [String],
    /// The ones attached by hand (`hangar link`), which belong to its task whatever they are.
    pub attached: &'a [String],
    /// What hangard learned of those links: titles, states, checks.
    pub info: &'a [LinkInfo],
}

/// Where a pull request of the list comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The branch checked out in the worktree of the session `id`.
    Branch { session: String },
    /// Opened by the session `id`, from any folder or repository.
    Created { session: String },
    /// Named by the agent of the session `id` in its own words, or attached to it.
    Mentioned { session: String },
}

impl Origin {
    pub fn session(&self) -> &str {
        match self {
            Origin::Branch { session }
            | Origin::Created { session }
            | Origin::Mentioned { session } => session,
        }
    }
}

/// One pull request of the task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskPr {
    pub url: String,
    /// `owner/repo`.
    pub repo: String,
    pub number: u64,
    pub title: Option<String>,
    /// A [`crate::pr::PrState::slug`], when known.
    pub state: Option<String>,
    pub checks: Option<Checks>,
    pub review: Option<String>,
    /// Its author, branches, size and last change, once hangard asked `gh`.
    pub facts: Option<crate::session_links::PrFacts>,
    /// Where it was found; a branch wins over a mention.
    pub origin: Origin,
}

impl TaskPr {
    /// Open and draft pull requests first: they still need something.
    fn rank(&self, me: &str) -> (u8, u8, std::cmp::Reverse<u64>) {
        let mine = match &self.origin {
            Origin::Branch { session } | Origin::Created { session } if session == me => 0,
            _ => 1,
        };
        let state = match self.state.as_deref() {
            Some("open") | Some("draft") => 0,
            None => 1,
            Some("merged") => 2,
            Some(_) => 3,
        };
        (state, mine, std::cmp::Reverse(self.number))
    }
}

/// Key prefixes that look like a ticket and are not one: worktrees named by their date and
/// time, such as `wt-1209-1624`, would make every session of a day one task.
const NOT_TICKETS: &[&str] = &["WT-"];

/// The sessions that share `me`'s task: its own, the ones in its worktree and the ones whose
/// title or branch names one of its ticket keys.
pub fn related<'a>(me: &str, sessions: &'a [SessionPrs<'a>]) -> Vec<&'a SessionPrs<'a>> {
    let Some(mine) = sessions.iter().find(|s| s.id == me) else { return Vec::new() };
    let keys_of = |s: &SessionPrs<'_>| {
        let mut keys = ticket_keys(&format!("{} {}", s.title, s.branch));
        keys.retain(|k| !NOT_TICKETS.iter().any(|p| k.starts_with(p)));
        keys
    };
    let keys = keys_of(mine);
    sessions
        .iter()
        .filter(|s| {
            s.id == me
                || (s.folder == mine.folder && is_task_branch(mine.branch))
                || (!keys.is_empty() && keys_of(s).iter().any(|k| keys.contains(k)))
        })
        .collect()
}

/// Whether a branch is one task's own: the default branches and a folder with no branch (a
/// free chat in the home folder) are shared by sessions of every task.
fn is_task_branch(branch: &str) -> bool {
    !branch.is_empty() && !DEFAULT_BRANCHES.contains(&branch)
}

const DEFAULT_BRANCHES: &[&str] = &["main", "master", "development", "develop", "dev"];

/// Whether two entries name the same link.
fn matches(entry: &str, canonical: &str) -> bool {
    parse(entry).is_some_and(|l| l.canonical == canonical)
}

/// Every pull request of `me`'s task, once each, open ones first.
pub fn task_prs(me: &str, sessions: &[SessionPrs<'_>]) -> Vec<TaskPr> {
    collect(me, &related(me, sessions))
}

/// Every pull request of every session, by the same rules as one task's, open ones first.
pub fn all_prs(sessions: &[SessionPrs<'_>]) -> Vec<TaskPr> {
    collect("", &sessions.iter().collect::<Vec<_>>())
}

/// The pull requests `related` brings, once each, ranked for `me`.
fn collect(me: &str, related: &[&SessionPrs<'_>]) -> Vec<TaskPr> {
    let mut found: Vec<TaskPr> = Vec::new();
    // Branches first, so a pull request also named in a conversation keeps its branch.
    for session in related {
        let Some(pr) = session.branch_pr.filter(|pr| !pr.url.is_empty()) else { continue };
        let Some(link) = parse(&pr.url).filter(|l| l.kind == Kind::PullRequest) else { continue };
        if found.iter().any(|f| f.url == link.canonical) {
            continue;
        }
        let facts =
            session.info.iter().find(|i| i.url == link.canonical).and_then(|i| i.pr.clone());
        found.push(TaskPr {
            repo: repo_of(&link.identity),
            number: pr.number,
            url: link.canonical,
            title: Some(pr.title.clone()).filter(|t| !t.is_empty()),
            state: Some(pr.state.clone()).filter(|s| !s.is_empty()),
            checks: Some(pr.checks.clone()),
            review: pr.review.clone(),
            facts,
            origin: Origin::Branch { session: session.id.to_string() },
        });
    }
    // Then the ones a session opened, which belong to it as much as its branch's.
    for session in related {
        for info in session.info.iter().filter(|i| i.created) {
            let Some(link) = parse(&info.url).filter(|l| l.kind == Kind::PullRequest) else {
                continue;
            };
            if found.iter().any(|f| f.url == link.canonical) {
                continue;
            }
            found.push(TaskPr {
                repo: repo_of(&link.identity),
                number: number_of(&link.identity),
                url: link.canonical,
                title: info.title.clone(),
                state: info.state.clone(),
                checks: info.checks.clone(),
                review: None,
                facts: info.pr.clone(),
                origin: Origin::Created { session: session.id.to_string() },
            });
        }
    }
    for session in related {
        for entry in session.links {
            let Some(link) = parse(entry).filter(|l| l.kind == Kind::PullRequest) else {
                continue;
            };
            let info = session.info.iter().find(|i| i.url == link.canonical);
            // A pull request a tool printed (a list, a file, a log) is not the task's.
            let attached = session.attached.iter().any(|a| matches(a, &link.canonical));
            if !attached && !info.is_some_and(|i| i.said || i.created) {
                continue;
            }
            if let Some(known) = found.iter_mut().find(|f| f.url == link.canonical) {
                // Another session may have learned its title or state.
                if let Some(info) = info {
                    known.title = known.title.take().or_else(|| info.title.clone());
                    known.state = known.state.take().or_else(|| info.state.clone());
                    known.checks = known.checks.take().or_else(|| info.checks.clone());
                    known.facts = known.facts.take().or_else(|| info.pr.clone());
                }
                continue;
            }
            found.push(TaskPr {
                repo: repo_of(&link.identity),
                number: number_of(&link.identity),
                url: link.canonical.clone(),
                title: info.and_then(|i| i.title.clone()),
                state: info.and_then(|i| i.state.clone()),
                checks: info.and_then(|i| i.checks.clone()),
                review: None,
                facts: info.and_then(|i| i.pr.clone()),
                origin: Origin::Mentioned { session: session.id.to_string() },
            });
        }
    }
    found.sort_by_key(|pr| pr.rank(me));
    found
}

/// `owner/repo` of a pull request's identity, `owner/repo#12`.
fn repo_of(identity: &str) -> String {
    identity.split('#').next().unwrap_or_default().to_string()
}

fn number_of(identity: &str) -> u64 {
    identity.rsplit('#').next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn pr(number: u64, repo: &str, state: &str, title: &str) -> PrStatus {
        PrStatus {
            number,
            state: state.into(),
            url: format!("https://github.com/{repo}/pull/{number}"),
            title: title.into(),
            ..PrStatus::default()
        }
    }

    fn session<'a>(
        id: &'a str,
        title: &'a str,
        branch: &'a str,
        folder: &'a str,
        branch_pr: Option<&'a PrStatus>,
        links: &'a [String],
    ) -> SessionPrs<'a> {
        SessionPrs {
            id,
            title,
            branch,
            folder: Path::new(folder),
            branch_pr,
            links,
            attached: links,
            info: &[],
        }
    }

    #[test]
    fn a_ticket_spread_over_two_repositories_lists_both_branches_and_the_mentions() {
        let back = pr(12, "acme/api", "open", "Add the refund endpoint");
        let front = pr(40, "acme/web", "merged", "Show the refund button");
        let other = pr(7, "acme/api", "open", "Unrelated work");
        let named = vec![
            "https://github.com/acme/api/pull/12".to_string(),
            "https://github.com/acme/docs/pull/3".to_string(),
        ];
        let sessions = [
            session("a", "FS-519 refunds api", "feat/fs-519-api", "/w/api", Some(&back), &named),
            session("b", "refunds web", "feat/FS-519-web", "/w/web", Some(&front), &[]),
            session("c", "other", "feat/fs-600", "/w/api2", Some(&other), &[]),
        ];
        let found = task_prs("a", &sessions);
        let urls: Vec<&str> = found.iter().map(|p| p.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://github.com/acme/api/pull/12",
                "https://github.com/acme/docs/pull/3",
                "https://github.com/acme/web/pull/40",
            ],
            "open first, then unknown, then merged; the other ticket's PR stays out"
        );
        assert_eq!(found[0].origin, Origin::Branch { session: "a".into() }, "the branch wins");
        assert_eq!(found[0].title.as_deref(), Some("Add the refund endpoint"));
        assert_eq!((found[1].repo.as_str(), found[1].number), ("acme/docs", 3));
        assert_eq!(found[1].origin, Origin::Mentioned { session: "a".into() });
        assert_eq!(found[2].origin, Origin::Branch { session: "b".into() });
    }

    #[test]
    fn without_a_ticket_key_only_the_worktree_counts() {
        let mine = pr(1, "acme/api", "open", "Mine");
        let theirs = pr(2, "acme/api", "open", "Theirs");
        let tab = vec!["https://github.com/acme/api/pull/9".to_string()];
        let sessions = [
            session("a", "fix", "fix/typo", "/w/api", Some(&mine), &[]),
            session("t", "terminal", "fix/typo", "/w/api", None, &tab),
            session("b", "fix", "fix/other", "/w/other", Some(&theirs), &[]),
        ];
        let numbers: Vec<u64> = task_prs("a", &sessions).iter().map(|p| p.number).collect();
        assert_eq!(numbers, [1, 9], "the worktree's other tab adds its mention; b stays out");
    }

    #[test]
    fn a_pull_request_the_session_opened_is_its_own_even_when_another_named_it() {
        let url = "https://github.com/acme/models/pull/1213".to_string();
        let named = vec![url.clone()];
        let created = vec![LinkInfo {
            url: url.clone(),
            title: Some("Add the ticket model".into()),
            state: Some("open".into()),
            created: true,
            ..LinkInfo::default()
        }];
        let mut opener = session("o", "FS-803 model", "wt-1209-0804", "/w/0804", None, &named);
        opener.info = &created;
        let sessions =
            [session("n", "FS-803 tickets", "wt-1209-1655", "/w/1655", None, &named), opener];
        for me in ["n", "o"] {
            let found = task_prs(me, &sessions);
            assert_eq!(found.len(), 1, "{me}");
            assert_eq!(found[0].origin, Origin::Created { session: "o".into() }, "{me}");
            assert_eq!(found[0].title.as_deref(), Some("Add the ticket model"));
        }
    }

    #[test]
    fn only_what_the_agent_said_opened_or_was_attached_counts() {
        let links: Vec<String> =
            (1..=3).map(|n| format!("https://github.com/acme/api/pull/{n}")).collect();
        let info = vec![
            LinkInfo { url: links[0].clone(), said: true, ..LinkInfo::default() },
            LinkInfo { url: links[1].clone(), created: true, ..LinkInfo::default() },
            LinkInfo {
                url: links[2].clone(),
                title: Some("printed by gh pr list".into()),
                ..LinkInfo::default()
            },
        ];
        let mut me = session("a", "FS-1 x", "feat/fs-1", "/w/a", None, &links);
        me.attached = &[];
        me.info = &info;
        let numbers: Vec<u64> = task_prs("a", &[me]).iter().map(|p| p.number).collect();
        assert_eq!(numbers, [2, 1], "opened first, said next, printed out");
    }

    #[test]
    fn sessions_on_a_default_branch_or_none_do_not_share_a_task_by_folder() {
        let theirs = pr(2, "acme/api", "open", "Theirs");
        for branch in ["development", ""] {
            let sessions = [
                session("a", "chat", branch, "/home", None, &[]),
                session("b", "other", branch, "/home", Some(&theirs), &[]),
            ];
            assert!(task_prs("a", &sessions).is_empty(), "{branch:?}");
        }
    }

    #[test]
    fn every_session_brings_its_pull_requests_to_the_whole_list() {
        let one = pr(1, "acme/api", "open", "One");
        let two = pr(2, "acme/web", "merged", "Two");
        let sessions = [
            session("a", "FS-1 x", "feat/fs-1", "/w/a", Some(&one), &[]),
            session("b", "FS-2 y", "feat/fs-2", "/w/b", Some(&two), &[]),
        ];
        let numbers: Vec<u64> = all_prs(&sessions).iter().map(|p| p.number).collect();
        assert_eq!(numbers, [1, 2], "unrelated tasks both count, open first");
        assert_eq!(task_prs("a", &sessions).len(), 1, "a task still sees only its own");
    }

    #[test]
    fn worktrees_named_by_their_date_are_not_one_ticket() {
        let mine = pr(1, "acme/api", "open", "Mine");
        let theirs = pr(2, "acme/api", "open", "Theirs");
        let sessions = [
            session("a", "FS-804 Validate", "wt-1209-1624", "/w/1624", Some(&mine), &[]),
            session("b", "FS-803 Model", "wt-1209-0804", "/w/0804", Some(&theirs), &[]),
            session("c", "no ticket", "wt-1209-1655", "/w/1655", Some(&theirs), &[]),
        ];
        let numbers: Vec<u64> = task_prs("a", &sessions).iter().map(|p| p.number).collect();
        assert_eq!(numbers, [1], "WT-1209 is a date, not a ticket");
    }

    #[test]
    fn a_mention_takes_the_title_and_state_hangard_learned() {
        let links = vec!["https://github.com/acme/api/pull/5#discussion_r1".to_string()];
        let info = vec![LinkInfo {
            url: "https://github.com/acme/api/pull/5".into(),
            title: Some("Fix totals".into()),
            state: Some("merged".into()),
            ..LinkInfo::default()
        }];
        let mut one = session("a", "x", "y", "/w", None, &links);
        one.info = &info;
        let found = task_prs("a", &[one]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title.as_deref(), Some("Fix totals"));
        assert_eq!(found[0].state.as_deref(), Some("merged"));
    }

    #[test]
    fn issues_and_tickets_are_not_pull_requests() {
        let links = vec![
            "https://github.com/acme/api/issues/5".to_string(),
            "FS-519".to_string(),
            "https://github.com/acme/api/pull/0".to_string(),
        ];
        assert!(task_prs("a", &[session("a", "x", "y", "/w", None, &links)]).is_empty());
        assert!(task_prs("nobody", &[session("a", "x", "y", "/w", None, &links)]).is_empty());
    }
}
