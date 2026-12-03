//! The bandeja (every waiting session, one after another) and "Mientras no estabas" (what
//! changed while the window was away): `docs/client-improvements.md` items 1 and 2. Both come
//! from the daemon: the snooze is kept in its `config.json`, and the changes are its event log,
//! so a restart of this window or of `hangard` loses neither.

use hangar_core::pr::PrStatus;
use hangar_core::status::State;
use hangar_core::view::{self, Candidate};
use hangar_proto::{LogEvent, SessionDetail, SessionInfo, What};
use std::collections::HashMap;

/// How long "Posponer" hides a session, unless its state changes first.
pub const SNOOZE_MS: u64 = 30 * 60 * 1000;
/// How long the window has to be away before "Mientras no estabas" opens on its own.
pub const AWAY_AFTER_MS: u64 = 15 * 60 * 1000;

/// A session hidden from the bandeja: until when, and the state it had, since a change of
/// state brings it back at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snooze {
    pub until_ms: u64,
    pub state: State,
}

/// Each session the daemon put off and until when, with the state it has now: the daemon
/// takes the snooze back itself when the state changes.
pub fn snoozes(
    details: &HashMap<String, SessionDetail>,
    sessions: &[SessionInfo],
    now_ms: u64,
) -> HashMap<String, Snooze> {
    sessions
        .iter()
        .filter_map(|s| {
            let until_ms = details.get(&s.id)?.snoozed_until.filter(|until| *until > now_ms)?;
            let state = State::from_slug(&s.state).unwrap_or(State::Done);
            Some((s.id.clone(), Snooze { until_ms, state }))
        })
        .collect()
}

/// The newest event he marked seen, as kept on disk; `None` when it was never kept.
pub fn read_seen(path: &std::path::Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

pub fn write_seen(path: &std::path::Path, seq: u64) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, seq.to_string())
}

/// The sessions the bandeja walks, in the order the user should get to them, without the ones
/// snoozed or asleep. A paused session never waits for him.
pub fn queue(
    candidates: &[Candidate],
    snoozed: &HashMap<String, Snooze>,
    now_ms: u64,
) -> Vec<String> {
    view::waiting_order(candidates)
        .into_iter()
        // A session restored asleep asks nothing; opening it is not answering it.
        .filter(|(_, why)| *why != view::Waiting::Asleep)
        .filter(|(c, _)| match snoozed.get(&c.id) {
            Some(s) => now_ms >= s.until_ms || s.state != c.state,
            None => true,
        })
        .map(|(c, _)| c.id.clone())
        .collect()
}

/// "2 de 5".
pub fn counter(at: usize, total: usize) -> String {
    format!("{} de {total}", (at + 1).min(total))
}

/// The numbered options of a Claude Code menu on the last screen lines, such as
/// "❯ 1. Yes" and "  2. No, and tell Claude what to do differently".
pub fn menu_options(lines: &[String]) -> Vec<(char, String)> {
    let mut options = Vec::new();
    for line in lines {
        let rest = line.trim_start().trim_start_matches(['❯', '>', '│', ' ']);
        let mut chars = rest.chars();
        let (Some(digit), Some('.')) = (chars.next(), chars.next()) else { continue };
        if !('1'..='9').contains(&digit) {
            continue;
        }
        let label = chars.as_str().trim().trim_end_matches('│').trim();
        if !label.is_empty() && !options.iter().any(|(d, _)| *d == digit) {
            options.push((digit, label.to_string()));
        }
    }
    options
}

/// A group of "Mientras no estabas", in the order the panel lists them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Happened {
    Asked,
    Finished,
    PullRequest,
    #[default]
    StillWorking,
}

impl Happened {
    pub fn heading(self) -> &'static str {
        match self {
            Happened::Asked => "Te preguntaron",
            Happened::Finished => "Terminaron",
            Happened::PullRequest => "Pull requests",
            Happened::StillWorking => "Siguen trabajando",
        }
    }
}

/// One row: a session and what it did, at what time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub session: String,
    pub what: Happened,
    pub at_ms: u64,
    /// For a pull request, what changed: "#86 integrado". For a question, what it asks.
    pub note: Option<String>,
    /// The `📍 Estado` line it left when it finished.
    pub estado: Option<String>,
    /// "No molestar" held its notice.
    pub held: bool,
    /// The session's title and project then, for a row whose session is gone.
    pub title: String,
    pub project: String,
}

/// The daemon's logged events as rows: questions, finished work and pull request changes.
/// An `📍 Estado` change alone is not a row; the finished row carries the line.
pub fn from_events(events: &[LogEvent]) -> Vec<Change> {
    events
        .iter()
        .filter_map(|event| {
            let (what, note, estado) = match &event.what {
                What::Asked { need } => (Happened::Asked, need.clone(), None),
                What::Finished { estado } => (Happened::Finished, None, estado.clone()),
                What::Pr { before, now } => {
                    (Happened::PullRequest, Some(pr_change(before.as_deref(), now)), None)
                }
                What::Estado { .. } | What::Other => return None,
            };
            Some(Change {
                session: event.session.clone(),
                what,
                at_ms: event.at_ms,
                note,
                estado,
                held: event.held,
                title: event.title.clone(),
                project: event.project.clone(),
            })
        })
        .collect()
}

/// What changed in a pull request, the way the row says it: "#86 integrado", "#87: 1 check
/// falló", "#87 aprobado".
pub fn pr_change(before: Option<&PrStatus>, now: &PrStatus) -> String {
    let n = now.number;
    if before.is_none_or(|b| b.state != now.state) {
        return match now.state.as_str() {
            "merged" => format!("#{n} integrado"),
            "closed" => format!("#{n} cerrado"),
            "draft" => format!("#{n} borrador"),
            _ if before.is_none() => format!("#{n} abierto"),
            _ => format!("#{n} listo para revisar"),
        };
    }
    let failed_before = before.map_or(0, |b| b.checks.failing);
    if now.checks.failing > failed_before {
        return match now.checks.failing {
            1 => format!("#{n}: 1 check falló"),
            f => format!("#{n}: {f} checks fallaron"),
        };
    }
    if before.and_then(|b| b.review.as_deref()) != now.review.as_deref() {
        return match now.review.as_deref() {
            Some("approved") => format!("#{n} aprobado"),
            Some("changes-requested") => format!("#{n}: piden cambios"),
            _ => format!("#{n}: revisión pedida"),
        };
    }
    if now.checks.failing == 0 && failed_before > 0 {
        return format!("#{n}: los checks pasan");
    }
    format!("#{n} cambió")
}

/// The panel's groups: the logged changes, the latest per session and kind, newest first,
/// and every session still working at the end.
pub fn panel(log: &[Change], working: &[String]) -> Vec<(Happened, Vec<Change>)> {
    let mut latest: HashMap<(String, Happened), Change> = HashMap::new();
    for change in log {
        latest.insert((change.session.clone(), change.what), change.clone());
    }
    let mut groups: Vec<(Happened, Vec<Change>)> = Vec::new();
    for what in [Happened::Asked, Happened::Finished, Happened::PullRequest] {
        let mut rows: Vec<Change> = latest.values().filter(|c| c.what == what).cloned().collect();
        rows.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then(a.session.cmp(&b.session)));
        if !rows.is_empty() {
            groups.push((what, rows));
        }
    }
    let still: Vec<Change> = working
        .iter()
        .map(|id| Change { session: id.clone(), what: Happened::StillWorking, ..Change::default() })
        .collect();
    if !still.is_empty() {
        groups.push((Happened::StillWorking, still));
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards;
    use crate::local::Local;

    fn session(id: &str, state: &str, attention: Option<usize>) -> SessionInfo {
        SessionInfo { id: id.into(), state: state.into(), attention, ..Default::default() }
    }

    #[test]
    fn the_queue_walks_the_waiting_sessions_and_skips_the_snoozed() {
        let mut sessions = vec![
            session("1", "needs-you", Some(1)),
            session("2", "working", None),
            session("3", "needs-you", Some(0)),
            session("4", "done", None),
        ];
        sessions[3].waiting = Some("terminó, sin contestar".into());
        let mut asleep = session("5", "done", None);
        asleep.asleep = true;
        sessions.push(asleep);
        let candidates = cards::candidates(&sessions, &Local::default());
        let none = HashMap::new();
        assert_eq!(queue(&candidates, &none, 0), ["3", "1", "4"]);
        let mut snoozed = HashMap::new();
        snoozed.insert("3".to_string(), Snooze { until_ms: 100, state: State::NeedsYou });
        assert_eq!(queue(&candidates, &snoozed, 50), ["1", "4"]);
        assert_eq!(queue(&candidates, &snoozed, 100), ["3", "1", "4"], "the snooze ended");
        snoozed.insert("3".to_string(), Snooze { until_ms: 100, state: State::Working });
        assert_eq!(queue(&candidates, &snoozed, 50), ["3", "1", "4"], "its state changed");
        assert_eq!(counter(1, 5), "2 de 5");
        assert_eq!(counter(0, 0), "0 de 0");
    }

    #[test]
    fn a_claude_menu_on_screen_becomes_numbered_options() {
        let lines: Vec<String> = [
            "Do you want to run pnpm e2e:api?",
            "❯ 1. Yes",
            "  2. Yes, and don't ask again for pnpm commands",
            "  3. No, and tell Claude what to do differently (esc)",
            "│ 2. repeated │",
            "10. not an option",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let options = menu_options(&lines);
        assert_eq!(options.len(), 3);
        assert_eq!(options[0], ('1', "Yes".to_string()));
        assert_eq!(options[2].0, '3');
        assert!(menu_options(&["plain text".to_string()]).is_empty());
    }

    fn event(seq: u64, session: &str, what: What, held: bool) -> LogEvent {
        LogEvent {
            seq,
            at_ms: seq * 10,
            session: session.into(),
            title: format!("t{session}"),
            project: "hangar".into(),
            what,
            notify: !held,
            held,
        }
    }

    fn status(state: &str, failing: u32, review: Option<&str>) -> PrStatus {
        PrStatus {
            number: 87,
            state: state.into(),
            checks: hangar_core::pr::Checks { failing, ..Default::default() },
            review: review.map(String::from),
            ..PrStatus::default()
        }
    }

    #[test]
    fn the_daemon_log_becomes_rows_and_keeps_what_was_held() {
        let pr = |before: Option<PrStatus>, now: PrStatus| What::Pr {
            before: before.map(Box::new),
            now: Box::new(now),
        };
        let log = vec![
            event(1, "a", What::Asked { need: Some("elegir la fuente".into()) }, false),
            event(2, "b", What::Finished { estado: Some("PR abierto".into()) }, true),
            event(3, "b", What::Estado { text: "otra".into() }, false),
            event(4, "c", pr(Some(status("open", 0, None)), status("merged", 0, None)), false),
            event(5, "d", What::Other, false),
        ];
        let rows = from_events(&log);
        assert_eq!(rows.len(), 3, "an Estado change or an unknown event is no row");
        assert_eq!(
            (rows[0].what, rows[0].note.as_deref()),
            (Happened::Asked, Some("elegir la fuente"))
        );
        assert_eq!(rows[1].estado.as_deref(), Some("PR abierto"));
        assert!(rows[1].held, "a notice No molestar held shows as such");
        assert_eq!((rows[1].title.as_str(), rows[1].at_ms), ("tb", 20));
        assert_eq!(rows[2].note.as_deref(), Some("#87 integrado"));
    }

    #[test]
    fn a_pull_request_change_says_what_moved() {
        let open = status("open", 0, None);
        assert_eq!(pr_change(None, &open), "#87 abierto");
        assert_eq!(pr_change(Some(&open), &status("merged", 0, None)), "#87 integrado");
        assert_eq!(pr_change(Some(&open), &status("open", 1, None)), "#87: 1 check falló");
        assert_eq!(pr_change(Some(&open), &status("open", 2, None)), "#87: 2 checks fallaron");
        assert_eq!(pr_change(Some(&open), &status("open", 0, Some("approved"))), "#87 aprobado");
        assert_eq!(
            pr_change(Some(&status("open", 1, None)), &status("open", 0, None)),
            "#87: los checks pasan"
        );
    }

    #[test]
    fn what_was_seen_is_kept_on_disk() {
        let dir = std::env::temp_dir().join(format!("hangar-next-seen-{}", std::process::id()));
        let path = dir.join("hangar-next/seen-events");
        assert_eq!(read_seen(&path), None);
        write_seen(&path, 42).unwrap();
        assert_eq!(read_seen(&path), Some(42));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_daemon_snooze_holds_until_its_time() {
        let mut sessions = vec![session("1", "needs-you", Some(0)), session("2", "done", None)];
        sessions[1].waiting = Some("terminó, sin contestar".into());
        let mut details = HashMap::new();
        details.insert(
            "1".to_string(),
            SessionDetail { session: "1".into(), snoozed_until: Some(500), ..Default::default() },
        );
        details
            .insert("2".to_string(), SessionDetail { session: "2".into(), ..Default::default() });
        let got = snoozes(&details, &sessions, 100);
        assert_eq!(got.len(), 1);
        assert_eq!(got["1"], Snooze { until_ms: 500, state: State::NeedsYou });
        assert!(snoozes(&details, &sessions, 500).is_empty(), "past its time it is gone");
        let candidates = cards::candidates(&sessions, &Local::default());
        assert_eq!(queue(&candidates, &got, 100), ["2"]);
    }

    #[test]
    fn the_panel_groups_in_order_and_keeps_the_latest_of_each() {
        let row = |id: &str, what, at| Change {
            session: id.into(),
            what,
            at_ms: at,
            ..Change::default()
        };
        let log = vec![
            row("1", Happened::Finished, 1),
            row("2", Happened::Asked, 2),
            row("1", Happened::Finished, 5),
            row("3", Happened::Finished, 3),
        ];
        let groups = panel(&log, &["9".to_string()]);
        let heads: Vec<&str> = groups.iter().map(|(h, _)| h.heading()).collect();
        assert_eq!(heads, ["Te preguntaron", "Terminaron", "Siguen trabajando"]);
        let finished: Vec<(&str, u64)> =
            groups[1].1.iter().map(|c| (c.session.as_str(), c.at_ms)).collect();
        assert_eq!(finished, [("1", 5), ("3", 3)]);
        assert!(panel(&[], &[]).is_empty());
    }
}
