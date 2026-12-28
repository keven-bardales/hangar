//! Reads each session's Claude transcript for its links, their titles and the artifacts'
//! files, on a thread of its own, since a transcript read from the start can take seconds.
//!
//! Before this, only the GTK window scanned; hangard now does it for every client. Titles go
//! to `links.json` ([`hangar_core::artifacts::Store`]), never into the saved record, so a
//! window that saves an older record keeps them.

use crate::daemon::Daemon;
use hangar_core::artifacts::{self, Store};
use hangar_core::link_details;
use hangar_core::session_links::{self, Kind, LinkInfo};
use hangar_proto::CodeAnswer;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// How often the transcripts are looked at; only one that changed is read.
pub const EVERY: Duration = Duration::from_secs(2);

/// Where a title `gh` gave for a pull request or an issue came from.
pub use session_links::SOURCE_GH;

/// How many titles one pass asks `gh` for, so a session full of links does not hold up the
/// transcript scan: each is a network round trip.
const GH_PER_PASS: usize = 4;

/// How long the state and checks of an open pull request or issue are trusted before `gh` is
/// asked again. A merged or closed one is not asked again.
const GH_REFRESH: Duration = Duration::from_secs(10 * 60);

/// How many documents one pass reads for their title and summary.
const DOCS_PER_PASS: usize = 16;

/// The daemon's link titles, where they are saved, and what was read of each transcript.
pub struct Titles {
    pub store: Store,
    state: PathBuf,
    /// Each session's transcript as it was when last read.
    seen: HashMap<String, (PathBuf, Option<SystemTime>)>,
    /// What `gh` answered for each pull request or issue URL this run, and when, so one
    /// asked about in several sessions, or that has no title to give, is asked once per
    /// [`GH_REFRESH`].
    asked: HashMap<String, (Instant, Option<LinkInfo>)>,
}

impl Titles {
    /// The titles saved in `state`.
    pub fn load(state: &Path) -> Titles {
        Titles {
            store: Store::load(&state.join(artifacts::STORE_FILE)),
            state: state.to_path_buf(),
            seen: HashMap::new(),
            asked: HashMap::new(),
        }
    }

    /// Hands the titles to the writer thread, since they are saved under the state's lock.
    fn save(&self) {
        let path = self.state.join(artifacts::STORE_FILE);
        match serde_json::to_vec(&self.store) {
            Ok(bytes) => crate::saves::queue(path, bytes, crate::saves::Flush::Durable),
            Err(e) => {
                eprintln!("hangard: could not save the link titles to {}: {e}", path.display())
            }
        }
    }
}

/// Scans forever, every [`EVERY`].
pub fn keep_reading(daemon: &Arc<Daemon>) {
    loop {
        refresh(daemon);
        std::thread::sleep(EVERY);
    }
}

/// One pass: reads what each changed transcript added, copies new artifact files, keeps the
/// links in each session's record and the titles in the store, and saves both when they
/// changed.
pub fn refresh(daemon: &Daemon) {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let wanted: Vec<(String, String, PathBuf, u64, Vec<session_links::Pending>)> = {
        let inner = daemon.lock();
        inner
            .sessions
            .iter()
            .filter_map(|e| {
                let claude = e.record.claude_session.clone()?;
                let path = e.transcript.clone()?;
                let seen = inner.titles.seen.get(&e.record.id);
                let now = modified(&path);
                if seen.is_some_and(|(p, m)| *p == path && *m == now) {
                    return None;
                }
                let from = inner.titles.store.read_from(&e.record.id, &claude);
                let pending = inner.titles.store.pending(&e.record.id, &claude).to_vec();
                Some((e.record.id.clone(), claude, path, from, pending))
            })
            .collect()
    };
    for (id, claude, path, from, pending) in wanted {
        let stamp = modified(&path);
        let Ok(mut scanned) = session_links::read_from(&path, from, &pending) else { continue };
        let found = scanned.found.clone();
        let inline = std::mem::take(&mut scanned.inline);
        let (record_changed, titles_changed) = {
            let mut inner = daemon.lock();
            inner.titles.seen.insert(id.clone(), (path.clone(), stamp));
            let titles = inner.titles.store.apply(&id, &claude, scanned);
            let mut record = false;
            if let Some(entry) = inner.entry_mut(&id) {
                for url in &found {
                    record |= session_links::remember(&mut entry.record.links.found, url);
                }
            }
            (record, titles)
        };
        let written = write_inline(daemon, &id, inline);
        let copied = copy_artifacts(daemon, &id) | written;
        let mut inner = daemon.lock();
        if record_changed {
            inner.persist();
        }
        if titles_changed || copied {
            inner.titles.save();
        }
    }
    if look_up_github_titles(daemon) | read_documents(daemon) {
        daemon.lock().titles.save();
    }
    let mut inner = daemon.lock();
    let alive: Vec<String> = inner.sessions.iter().map(|e| e.record.id.clone()).collect();
    let before = inner.titles.store.sessions.len();
    inner.titles.store.retain(|id| alive.iter().any(|a| a == id));
    inner.titles.seen.retain(|id, _| alive.contains(id));
    if inner.titles.store.sessions.len() != before {
        inner.titles.save();
    }
}

/// Gives every pull request and issue a session links its title, state and checks from
/// `gh`, at most [`GH_PER_PASS`] new questions a pass. The session's own pull request is one
/// of them, so a link to it reads the same as the others. An open one is asked again after
/// [`GH_REFRESH`]. Returns whether anything was added.
fn look_up_github_titles(daemon: &Daemon) -> bool {
    let now = Instant::now();
    let mut wanted: Vec<(Rank, String, String, Option<Option<LinkInfo>>)> = {
        let inner = daemon.lock();
        let mut wanted = Vec::new();
        for entry in &inner.sessions {
            let id = &entry.record.id;
            let links = &entry.record.links;
            for url in links.attached.iter().chain(&links.found) {
                let Some(link) = session_links::parse(url) else { continue };
                if !matches!(link.kind, Kind::PullRequest | Kind::Issue) {
                    continue;
                }
                let stored = inner.titles.store.info(id).iter().find(|i| {
                    i.url == link.canonical && i.source == SOURCE_GH && i.title.is_some()
                });
                let asked = inner.titles.asked.get(&link.canonical);
                if !wants_gh(stored, asked.map(|(at, _)| now.duration_since(*at))) {
                    continue;
                }
                // Asked lately for another session: its answer, without asking again.
                let known = asked
                    .filter(|(at, _)| now.duration_since(*at) < GH_REFRESH)
                    .map(|(_, answer)| answer.clone());
                let own = links.attached.contains(url)
                    || inner
                        .titles
                        .store
                        .info(id)
                        .iter()
                        .any(|i| i.url == link.canonical && (i.created || i.said));
                let rank = Rank { refresh: stored.is_some(), mentioned_only: !own };
                wanted.push((rank, id.clone(), link.canonical, known));
            }
        }
        wanted
    };
    // With hundreds of links the per-pass budget never reaches the end of the list, so what a
    // session opened or named is asked first, and links never answered before refreshes.
    wanted.sort_by_key(|(rank, ..)| *rank);
    let mut asked = 0;
    let mut added = false;
    for (_, id, url, known) in wanted {
        let answer = match known {
            Some(answer) => answer,
            None if asked < GH_PER_PASS => {
                asked += 1;
                let answer = gh_details(&url);
                daemon.lock().titles.asked.insert(url.clone(), (Instant::now(), answer.clone()));
                answer
            }
            None => continue,
        };
        let Some(info) = answer else { continue };
        let mut inner = daemon.lock();
        let session = inner.titles.store.sessions.entry(id).or_default();
        added |= session_links::merge(&mut session.info, info);
    }
    added
}

/// Whether `gh` should be asked about a link whose stored answer is `stored`, last asked
/// `asked` ago in this run: never answered, answered before states were kept, or still open
/// and older than [`GH_REFRESH`].
fn wants_gh(stored: Option<&LinkInfo>, asked: Option<Duration>) -> bool {
    let Some(stored) = stored else {
        // Asked this run with no title to give: not again until the refresh.
        return asked.is_none_or(|ago| ago >= GH_REFRESH);
    };
    // A pull request answered before its author and branches were asked is asked once more.
    let pr = session_links::parse(&stored.url).is_some_and(|l| l.kind == Kind::PullRequest);
    let settled = matches!(stored.state.as_deref(), Some("merged" | "closed"))
        && (!pr || stored.pr.is_some());
    !settled && asked.is_none_or(|ago| ago >= GH_REFRESH)
}

/// Which links `gh` is asked about first: lower comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    /// It was answered before and is only being refreshed.
    refresh: bool,
    /// It only showed up in the conversation's tool output, not opened, named or attached.
    mentioned_only: bool,
}

/// The title, state and checks of a pull request or issue, asked of each `gh` account until
/// one sees it; `gh` itself when no account is configured, as a test's fake `gh` is.
fn gh_details(url: &str) -> Option<LinkInfo> {
    let (what, fields) = match session_links::parse(url)?.kind {
        Kind::Issue => ("issue", link_details::GH_ISSUE_FIELDS),
        _ => ("pr", link_details::GH_PR_FIELDS),
    };
    let program =
        std::env::var_os(hangar_core::pr::GH_ENV).unwrap_or_else(|| std::ffi::OsString::from("gh"));
    let accounts = hangar_core::pr::accounts();
    let tries: Vec<Option<&PathBuf>> = match accounts.is_empty() {
        true => vec![None],
        false => accounts.iter().map(Some).collect(),
    };
    tries.into_iter().find_map(|account| {
        let mut command = hangar_core::platform::command(&program);
        command.args([what, "view", url, "--json", fields]);
        if let Some(account) = account {
            command.env("GH_CONFIG_DIR", account);
        }
        let out = command.output().ok().filter(|o| o.status.success())?;
        link_details::github_details(url, &String::from_utf8_lossy(&out.stdout))
    })
}

/// Reads the documents no pass has read since the session last wrote them, for their own
/// title and summary, outside the lock, at most [`DOCS_PER_PASS`]. Returns whether any was.
fn read_documents(daemon: &Daemon) -> bool {
    let wanted: Vec<(String, LinkInfo)> = {
        let inner = daemon.lock();
        inner
            .titles
            .store
            .sessions
            .iter()
            .flat_map(|(id, s)| s.info.iter().map(move |i| (id, i)))
            .filter(|(_, i)| i.source == session_links::SOURCE_FILE && i.description.is_none())
            .take(DOCS_PER_PASS)
            .map(|(id, i)| (id.clone(), i.clone()))
            .collect()
    };
    if wanted.is_empty() {
        return false;
    }
    let read: Vec<(String, LinkInfo)> =
        wanted.into_iter().map(|(id, info)| (id, document_read(info))).collect();
    let mut inner = daemon.lock();
    for (id, done) in read {
        let Some(session) = inner.titles.store.sessions.get_mut(&id) else { continue };
        if let Some(info) = session.info.iter_mut().find(|i| i.url == done.url) {
            info.title = done.title;
            info.description = done.description;
        }
    }
    true
}

/// `info`, a document, with the title and summary its file gives. Its own heading wins over
/// the text of a link to it; an empty summary marks a file read that says nothing, or is gone.
fn document_read(mut info: LinkInfo) -> LinkInfo {
    let path = info.path.clone().unwrap_or_else(|| info.url.clone());
    let details = link_details::read_document(Path::new(&path)).unwrap_or_default();
    if details.title.is_some() {
        info.title = details.title;
    }
    info.description = Some(details.about.unwrap_or_default());
    info
}

/// Copies the files of `id`'s artifacts that have no copy yet, outside the lock.
fn copy_artifacts(daemon: &Daemon, id: &str) -> bool {
    let (state, pending): (PathBuf, Vec<LinkInfo>) = {
        let inner = daemon.lock();
        let pending =
            inner.titles.store.info(id).iter().filter(|i| needs_copy(i)).cloned().collect();
        (inner.titles.state.clone(), pending)
    };
    let mut copied = Vec::new();
    for mut info in pending {
        if artifacts::keep_copy(&state, &mut info) {
            copied.push(info);
        }
    }
    if copied.is_empty() {
        return false;
    }
    put_back(daemon, id, copied)
}

/// Puts what copying learned (the copy, the page's title and description) into `id`'s
/// entries of the same version. Returns whether any was there to take it.
fn put_back(daemon: &Daemon, id: &str, done: Vec<LinkInfo>) -> bool {
    let mut inner = daemon.lock();
    let Some(session) = inner.titles.store.sessions.get_mut(id) else { return false };
    let mut changed = false;
    for done in done {
        let Some(info) =
            session.info.iter_mut().find(|i| i.url == done.url && i.version == done.version)
        else {
            continue;
        };
        info.copy = done.copy;
        if info.title.is_none() && done.title.is_some() {
            info.title = done.title;
            info.source = done.source;
        }
        if info.description.is_none() {
            info.description = done.description;
        }
        changed = true;
    }
    changed
}

/// Writes the pages `id` published whole as their copies, outside the lock.
fn write_inline(daemon: &Daemon, id: &str, inline: Vec<session_links::Inline>) -> bool {
    if inline.is_empty() {
        return false;
    }
    let (state, known): (PathBuf, Vec<LinkInfo>) = {
        let inner = daemon.lock();
        (inner.titles.state.clone(), inner.titles.store.info(id).to_vec())
    };
    let mut written = Vec::new();
    for page in inline {
        let Some(mut info) =
            known.iter().find(|i| i.url == page.url && i.version == page.version).cloned()
        else {
            continue;
        };
        if artifacts::write_copy(&state, &mut info, &page.html) {
            written.push(info);
        }
    }
    put_back(daemon, id, written)
}

fn needs_copy(info: &LinkInfo) -> bool {
    // A document is read where the session wrote it; only artifacts get a copy.
    if info.source == session_links::SOURCE_FILE {
        return false;
    }
    let copied = info.copy.as_deref().is_some_and(|c| Path::new(c).is_file());
    // A copy made before descriptions were kept is read once for one.
    (!copied && info.path.is_some()) || (copied && info.description.is_none())
}

/// The text of the artifact `url` of `session`: only one the daemon recorded for it.
pub fn artifact_text(daemon: &Daemon, session: &str, url: &str) -> Result<CodeAnswer, String> {
    let asked = session_links::parse(url)
        .filter(|l| l.kind == Kind::Artifact)
        .ok_or_else(|| format!("{url} no es un artifact"))?;
    let info = {
        let inner = daemon.lock();
        let links: Vec<String> = inner
            .sessions
            .iter()
            .find(|e| e.record.id == session)
            .map(|e| e.record.links.attached.iter().chain(&e.record.links.found).cloned().collect())
            .unwrap_or_default();
        inner.titles.store.shared(session, &links)
    }
    .into_iter()
    .find(|i| i.url == asked.canonical)
    .ok_or_else(|| "esta sesión no publicó ese artifact".to_string())?;
    let file = artifacts::local_file(&info)
        .ok_or_else(|| "El archivo de este artifact ya no está en esta máquina".to_string())?;
    crate::code::read_file(&file, hangar_proto::code::READ_LIMIT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gh(state: Option<&str>) -> LinkInfo {
        LinkInfo {
            url: "https://github.com/acme/web/pull/1".into(),
            title: Some("Fix".into()),
            source: SOURCE_GH.into(),
            state: state.map(str::to_string),
            pr: Some(Default::default()),
            ..LinkInfo::default()
        }
    }

    #[test]
    fn gh_is_asked_once_and_again_only_for_what_can_still_change() {
        let fresh = Some(Duration::from_secs(5));
        let stale = Some(GH_REFRESH);
        assert!(wants_gh(None, None), "never answered");
        assert!(!wants_gh(None, fresh), "no title to give, asked a moment ago");
        assert!(wants_gh(Some(&gh(None)), None), "answered before states were kept");
        assert!(!wants_gh(Some(&gh(Some("open"))), fresh));
        assert!(wants_gh(Some(&gh(Some("open"))), stale), "an open one can change");
        assert!(wants_gh(Some(&gh(Some("draft"))), None), "first pass after a restart");
        assert!(!wants_gh(Some(&gh(Some("merged"))), None), "merged is final");
        assert!(!wants_gh(Some(&gh(Some("closed"))), stale));
        let without_author = LinkInfo { pr: None, ..gh(Some("merged")) };
        assert!(wants_gh(Some(&without_author), None), "merged, but asked before authors");
    }

    #[test]
    fn a_never_answered_link_the_session_opened_goes_first() {
        let rank = |refresh, mentioned_only| Rank { refresh, mentioned_only };
        let mut ranks =
            vec![rank(true, true), rank(false, true), rank(true, false), rank(false, false)];
        ranks.sort();
        assert_eq!(
            ranks,
            [rank(false, false), rank(false, true), rank(true, false), rank(true, true)]
        );
    }

    #[test]
    fn a_document_is_named_by_its_heading_and_described_by_its_first_paragraph() {
        let dir = std::env::temp_dir().join(format!("hangard-docs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("plan.md");
        std::fs::write(&file, "# Delivery plan\n\nWhat we ship on Friday.\n").unwrap();
        let path = file.to_string_lossy().into_owned();
        let linked = LinkInfo {
            url: path.clone(),
            path: Some(path.clone()),
            title: Some("el plan".into()),
            source: session_links::SOURCE_FILE.into(),
            ..LinkInfo::default()
        };
        let read = document_read(linked.clone());
        assert_eq!(read.title.as_deref(), Some("Delivery plan"), "its heading, not the link text");
        assert_eq!(read.description.as_deref(), Some("What we ship on Friday."));
        std::fs::remove_file(&file).unwrap();
        let gone = document_read(linked);
        assert_eq!(gone.title.as_deref(), Some("el plan"), "the link text stays");
        assert_eq!(gone.description.as_deref(), Some(""), "read once, not again every pass");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
