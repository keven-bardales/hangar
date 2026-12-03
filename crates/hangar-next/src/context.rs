//! What the Contexto panel, the cards' CI marks and the status bar show from the daemon's
//! data (`docs/client-improvements.md` items 7, 10 and 11): a session's pull request with its
//! checks and review, its ticket, its Portless servers, its branch against the default one,
//! its two footer lines, "No molestar" and how the connection to `hangard` is doing.

use hangar_core::pr::{Checks, PrStatus};
use hangar_proto::{QuietRecord, Route, SessionDetail};
use std::path::Path;
use std::time::Duration;

/// Past this without a pong the daemon counts as silent: three missed pings.
pub const SILENT_AFTER: Duration = Duration::from_secs(3);

/// The "Pull request" section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrView {
    pub number: u64,
    pub title: String,
    pub state: &'static str,
    pub url: String,
    /// `3 pasan · 1 falla · 2 corriendo`, or `sin checks`.
    pub checks: String,
    pub failed: Vec<String>,
    pub review: Option<&'static str>,
    /// The mark the card's pill carries: passed, failed, or none while running.
    pub ci: Option<bool>,
}

/// The "Rama" section: commits ahead and behind the default branch, files not committed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branch {
    pub base: String,
    pub ahead: u32,
    pub behind: u32,
    pub uncommitted: usize,
}

impl Branch {
    pub fn line(&self) -> String {
        let ahead = format!("{} adelante", self.ahead);
        let behind = format!("{} atrás", self.behind);
        let files = match self.uncommitted {
            0 => "todo commiteado".to_string(),
            1 => "1 archivo sin commit".to_string(),
            n => format!("{n} archivos sin commit"),
        };
        format!("{ahead} · {behind} de {} · {files}", self.base)
    }
}

/// Everything the panel shows for one session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub pr: Option<PrView>,
    /// The ticket links, label and address.
    pub tickets: Vec<(String, String)>,
    pub servers: Vec<Route>,
    pub branch: Option<Branch>,
    pub estado: Option<String>,
    pub need: Option<String>,
    /// Every other link the session holds: attached, or found in its conversation.
    pub links: Vec<String>,
}

/// The panel for a session from its detail, its card's footer lines (read from the
/// transcript, for a daemon that sends none), its "Abrir" links and its branch.
pub fn build(
    detail: Option<&SessionDetail>,
    footer: (Option<String>, Option<String>),
    open: &[hangar_core::links::Link],
    links: &[String],
    branch: Option<&Branch>,
) -> Context {
    let tickets: Vec<(String, String)> = open
        .iter()
        .filter(|l| l.label != "Repositorio" && !l.label.starts_with("PR"))
        .map(|l| (l.label.clone(), l.url.clone()))
        .collect();
    let pr = detail.and_then(|d| d.pr.as_ref()).map(pr_view);
    let skip: Vec<&str> = tickets
        .iter()
        .map(|(_, url)| url.as_str())
        .chain(pr.as_ref().map(|p| p.url.as_str()))
        .collect();
    let links = links.iter().filter(|l| !skip.contains(&l.as_str())).cloned().collect();
    Context {
        pr,
        tickets,
        servers: detail.map(|d| d.servers.clone()).unwrap_or_default(),
        branch: branch.cloned(),
        estado: detail.and_then(|d| d.estado.clone()).or(footer.0),
        need: detail.and_then(|d| d.need.clone()).or(footer.1),
        links,
    }
}

pub fn pr_view(pr: &PrStatus) -> PrView {
    PrView {
        number: pr.number,
        title: pr.title.clone(),
        state: state_label(&pr.state),
        url: pr.url.clone(),
        checks: checks_line(&pr.checks),
        failed: pr.checks.failed.clone(),
        review: pr.review.as_deref().map(review_label),
        ci: ci_mark(&pr.checks),
    }
}

/// Passed when every check ended well, failed when one failed and none still runs, `None`
/// while any runs or when there are none.
pub fn ci_mark(checks: &Checks) -> Option<bool> {
    if checks.running > 0 || checks.passing + checks.failing == 0 {
        return None;
    }
    Some(checks.failing == 0)
}

pub fn checks_line(checks: &Checks) -> String {
    let parts: Vec<String> = [
        (checks.passing, "pasa", "pasan"),
        (checks.failing, "falla", "fallan"),
        (checks.running, "corriendo", "corriendo"),
    ]
    .into_iter()
    .filter(|(n, _, _)| *n > 0)
    .map(|(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
    .collect();
    if parts.is_empty() { "sin checks".into() } else { parts.join(" · ") }
}

pub fn review_label(review: &str) -> &'static str {
    match review {
        "approved" => "aprobado",
        "changes-requested" => "piden cambios",
        "review-required" => "falta la revisión",
        _ => "revisión: otro estado",
    }
}

pub fn state_label(slug: &str) -> &'static str {
    match slug {
        "open" => "abierto",
        "draft" => "borrador",
        "merged" => "integrado",
        "closed" => "cerrado",
        _ => "desconocido",
    }
}

/// "No molestar · 42 min", or "· hasta que lo apagues" for one with no end.
pub fn quiet_label(quiet: &QuietRecord, now_ms: u64) -> String {
    match quiet.until_ms {
        None => "No molestar · hasta que lo apagues".into(),
        Some(until) => {
            let minutes = until.saturating_sub(now_ms).div_ceil(60_000);
            match minutes {
                0 => "No molestar · termina ya".into(),
                m if m >= 60 => format!("No molestar · {} h {} min", m / 60, m % 60),
                m => format!("No molestar · {m} min"),
            }
        }
    }
}

/// When "No molestar" ends for each choice of its picker: 30 minutes, an hour, or never.
pub fn quiet_until(choice: char, now_ms: u64) -> Option<Option<u64>> {
    match choice {
        '1' => Some(Some(now_ms + 30 * 60_000)),
        '2' => Some(Some(now_ms + 60 * 60_000)),
        '0' => Some(None),
        _ => None,
    }
}

/// What the status bar says of the connection, and whether it should worry him.
pub fn link_label(latency: Option<Duration>, since_pong: Option<Duration>) -> (String, bool) {
    match since_pong {
        Some(silent) if silent >= SILENT_AFTER => {
            (format!("hangard no contesta · hace {} s", silent.as_secs()), true)
        }
        _ => match latency {
            Some(rtt) if rtt < Duration::from_millis(1) => {
                ("hangard conectado · <1 ms".into(), false)
            }
            Some(rtt) => (format!("hangard conectado · {} ms", rtt.as_millis()), false),
            None => ("hangard conectado".into(), false),
        },
    }
}

/// `git rev-list --left-right --count base...HEAD` as commits behind and ahead.
pub fn parse_left_right(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.split_whitespace();
    let behind = parts.next()?.parse().ok()?;
    let ahead = parts.next()?.parse().ok()?;
    Some((behind, ahead))
}

/// Reads the branch against the remote's default one. Runs `git`, so never on the window's
/// thread.
pub fn read_branch(folder: &Path) -> Option<Branch> {
    let git = |args: &[&str]| -> Option<String> {
        let out =
            hangar_core::platform::command("git").arg("-C").arg(folder).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let base = git(&["rev-parse", "--abbrev-ref", "origin/HEAD"]).or_else(|| {
        ["origin/main", "origin/master"]
            .into_iter()
            .find(|b| git(&["rev-parse", "--verify", "--quiet", b]).is_some())
            .map(String::from)
    })?;
    let (behind, ahead) = parse_left_right(&git(&[
        "rev-list",
        "--left-right",
        "--count",
        &format!("{base}...HEAD"),
    ])?)?;
    let uncommitted =
        git(&["status", "--porcelain"])?.lines().filter(|l| !l.trim().is_empty()).count();
    Some(Branch {
        base: base.trim_start_matches("origin/").to_string(),
        ahead,
        behind,
        uncommitted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(checks: Checks, review: Option<&str>) -> PrStatus {
        PrStatus {
            number: 87,
            state: "open".into(),
            url: "https://github.com/k/h/pull/87".into(),
            title: "Contexto".into(),
            checks,
            review: review.map(String::from),
        }
    }

    #[test]
    fn the_panel_reads_the_daemon_detail_first() {
        let checks = Checks { passing: 3, failing: 1, running: 0, failed: vec!["clippy".into()] };
        let route = Route {
            name: "run-51.app".into(),
            url: "http://run-51.app.localhost:1355".into(),
            port: 5173,
            alive: true,
        };
        let detail = SessionDetail {
            session: "a".into(),
            estado: Some("probado en staging".into()),
            pr: Some(pr(checks, Some("changes-requested"))),
            servers: vec![route.clone()],
            ..SessionDetail::default()
        };
        let open = vec![
            hangar_core::links::Link { label: "RUN-51".into(), url: "https://jira/RUN-51".into() },
            hangar_core::links::Link {
                label: "PR #87".into(),
                url: "https://github.com/k/h/pull/87".into(),
            },
            hangar_core::links::Link {
                label: "Repositorio".into(),
                url: "https://github.com/k/h".into(),
            },
        ];
        let links =
            vec!["https://jira/RUN-51".to_string(), "https://claude.ai/artifact/1".to_string()];
        let branch = Branch { base: "main".into(), ahead: 2, behind: 1, uncommitted: 3 };
        let footer = (Some("viejo".into()), Some("te necesita: elegir".into()));
        let context = build(Some(&detail), footer, &open, &links, Some(&branch));
        let shown = context.pr.unwrap();
        assert_eq!(shown.checks, "3 pasan · 1 falla");
        assert_eq!(shown.failed, ["clippy"]);
        assert_eq!(shown.review, Some("piden cambios"));
        assert_eq!(shown.ci, Some(false));
        assert_eq!(shown.state, "abierto");
        assert_eq!(context.tickets, [("RUN-51".to_string(), "https://jira/RUN-51".to_string())]);
        assert_eq!(context.servers, [route]);
        assert_eq!(context.estado.as_deref(), Some("probado en staging"), "the daemon's line wins");
        assert_eq!(
            context.need.as_deref(),
            Some("te necesita: elegir"),
            "the transcript's fills in"
        );
        assert_eq!(
            context.links,
            ["https://claude.ai/artifact/1"],
            "the ticket is not listed twice"
        );
        assert_eq!(
            context.branch.unwrap().line(),
            "2 adelante · 1 atrás de main · 3 archivos sin commit"
        );
        assert_eq!(build(None, (None, None), &[], &[], None), Context::default());
    }

    #[test]
    fn the_ci_mark_waits_for_every_check() {
        let checks = |p, f, r| Checks { passing: p, failing: f, running: r, failed: Vec::new() };
        assert_eq!(ci_mark(&checks(4, 0, 0)), Some(true));
        assert_eq!(ci_mark(&checks(3, 1, 0)), Some(false));
        assert_eq!(ci_mark(&checks(3, 1, 2)), None, "still running");
        assert_eq!(ci_mark(&checks(0, 0, 0)), None, "no checks");
        assert_eq!(checks_line(&checks(0, 0, 0)), "sin checks");
        assert_eq!(checks_line(&checks(1, 0, 1)), "1 pasa · 1 corriendo");
        assert_eq!(review_label("approved"), "aprobado");
        assert_eq!(state_label("merged"), "integrado");
    }

    #[test]
    fn no_molestar_counts_down_and_its_picker_sets_the_end() {
        let now = 1_000_000;
        assert_eq!(
            quiet_label(&QuietRecord { until_ms: Some(now + 42 * 60_000) }, now),
            "No molestar · 42 min"
        );
        assert_eq!(
            quiet_label(&QuietRecord { until_ms: Some(now + 90 * 60_000) }, now),
            "No molestar · 1 h 30 min"
        );
        assert_eq!(
            quiet_label(&QuietRecord { until_ms: None }, now),
            "No molestar · hasta que lo apagues"
        );
        assert_eq!(quiet_until('1', now), Some(Some(now + 30 * 60_000)));
        assert_eq!(quiet_until('2', now), Some(Some(now + 3_600_000)));
        assert_eq!(quiet_until('0', now), Some(None));
        assert_eq!(quiet_until('x', now), None);
    }

    #[test]
    fn the_status_bar_says_the_round_trip_and_a_silent_daemon() {
        let ms = Duration::from_millis;
        assert_eq!(
            link_label(Some(ms(4)), Some(ms(200))),
            ("hangard conectado · 4 ms".into(), false)
        );
        assert_eq!(
            link_label(Some(Duration::from_micros(300)), None).0,
            "hangard conectado · <1 ms"
        );
        assert_eq!(link_label(None, None).0, "hangard conectado");
        assert_eq!(
            link_label(Some(ms(4)), Some(ms(5_400))),
            ("hangard no contesta · hace 5 s".into(), true)
        );
    }

    #[test]
    fn a_branch_is_read_against_the_default_one() {
        assert_eq!(parse_left_right("1\t4\n"), Some((1, 4)));
        assert_eq!(parse_left_right("x"), None);
        let root = std::env::temp_dir().join(format!("hangar-next-branch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let run = |dir: &Path, args: &[&str]| {
            let ok = hangar_core::platform::command("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
        };
        let origin = root.join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        run(&origin, &["init", "--quiet", "--initial-branch=main"]);
        run(
            &origin,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "a",
            ],
        );
        run(&root, &["clone", "--quiet", "origin", "work"]);
        let work = root.join("work");
        run(
            &work,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "b",
            ],
        );
        std::fs::write(work.join("new.txt"), "x").unwrap();
        assert_eq!(
            read_branch(&work),
            Some(Branch { base: "main".into(), ahead: 1, behind: 0, uncommitted: 1 })
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
