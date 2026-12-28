//! The links that belong to a session: pull requests, Jira and Linear tickets, Claude artifacts.
//!
//! A session collects them from its Claude transcript and from `hangar link`, and the `Ctrl+K`
//! search finds a session by any of them, pasted whole or in short form (`#4021`, `FS-519`).
//!
//! GTK-free, so recognising, matching and the incremental transcript read are unit tested.

use crate::config::LinkRecord;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What Hangar knows of a link beyond its address: a readable title and, for an artifact, the
/// local file it was published from. Kept by hangard apart from [`LinkRecord`], so a window
/// that saves a record written before titles existed cannot erase them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkInfo {
    /// The canonical URL, as [`parse`] gives it.
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Where the title came from: [`SOURCE_ARTIFACT`] or [`SOURCE_MARKDOWN`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// The file an artifact was published from, as the transcript names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The published version, which tells a republish apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The file's path inside a multi-file artifact, such as `project/Main.dc.html`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served_at: Option<String>,
    /// Made from a claude.ai template, whose scripts only run on claude.ai.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub typed: bool,
    /// hangard's copy of `path`, which outlives a cleaned scratchpad.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    /// What the artifact is about, in one line: the publish call's description, else the
    /// copy's `<meta name="description">`, first heading or first paragraph. Empty when the
    /// copy was read and says nothing, so it is not read again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Every file a multi-file publish listed, so the copy keeps the page's pictures, styles
    /// and scripts beside it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ServedFile>,
    /// A pull request's or issue's state as a [`crate::pr::PrState::slug`], or a ticket's
    /// status as Jira or Linear names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// A pull request's checks, counted, when `gh` gave any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<crate::pr::Checks>,
    /// When an artifact was first published, as the transcript writes the time (ISO 8601).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<String>,
    /// When its newest version was published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
    /// Made by the session itself: a pull request it opened (Claude Code records a `gh pr
    /// create`) or an artifact it published. Never copied from another session.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub created: bool,
    /// What `gh` says of a pull request beyond its title, state and checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrFacts>,
    /// A pull request the agent named in its own words, not one a tool printed (a `gh pr list`,
    /// a file it read), which is how a session's task is told from what it looked at.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub said: bool,
}

/// One file of a multi-file artifact: where the page asks for it and where it was on disk.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServedFile {
    /// Its path inside the artifact, such as `media/demo.mp4`.
    #[serde(rename = "as")]
    pub served: String,
    pub path: String,
}

impl LinkInfo {
    /// [`LinkInfo::description`] when it says something.
    pub fn about(&self) -> Option<&str> {
        self.description.as_deref().map(str::trim).filter(|d| !d.is_empty())
    }
}

/// The title is the one the Artifact tool returned.
pub const SOURCE_ARTIFACT: &str = "artifact";
/// The title is the `<title>` of hangard's copy of the page: used only when nothing else
/// names it.
pub const SOURCE_PAGE: &str = "page";
/// The title is the text of a Markdown link around the URL in an assistant message.
pub const SOURCE_MARKDOWN: &str = "markdown";
/// The title, state and checks came from `gh pr view` or `gh issue view`.
pub const SOURCE_GH: &str = "gh";
/// The title and status came from a Jira or Linear tool result in the transcript.
pub const SOURCE_TICKET: &str = "ticket";
/// A Markdown or HTML file the session wrote or linked: `url` and `path` are its path, and the
/// title its first heading (or `<title>`) or the text of the link to it.
pub const SOURCE_FILE: &str = "file";

/// How long a label gets before it is cut with an ellipsis.
pub const LABEL_CHARS: usize = 40;

/// What a link points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    PullRequest,
    /// A GitHub issue: `owner/repo#12` like a pull request, but never the same link as one.
    Issue,
    Jira,
    Linear,
    Artifact,
    /// A ticket key with no URL, such as the `FS-519` in a branch name.
    Ticket,
}

/// One recognised link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionLink {
    pub kind: Kind,
    /// The canonical form kept in the record: the URL without its query, fragment or title
    /// slug, or the bare key for a ticket with no URL.
    pub canonical: String,
    /// What two forms of the same link share: `owner/repo#4021` for a pull request, the key
    /// for a ticket, the id for an artifact. Lower case except ticket keys.
    pub identity: String,
}

/// How many links a session keeps from each source. A transcript that lists hundreds of pull
/// requests is a search result pasted in, not hundreds of things the session works on, so the
/// oldest go first.
pub const MAX_LINKS: usize = 200;

/// Characters that end a URL inside transcript text: JSON quotes and escapes, markdown
/// brackets, whitespace.
const URL_END: &[char] = &['"', '\'', '\\', '<', '>', '(', ')', '[', ']', '{', '}', '`', '|', '^'];

impl SessionLink {
    /// What the interface calls it.
    pub fn label(&self) -> String {
        match self.kind {
            Kind::PullRequest => {
                let number = self.identity.rsplit('#').next().unwrap_or_default();
                format!("PR #{number}")
            }
            Kind::Issue => {
                let number = self.identity.rsplit('#').next().unwrap_or_default();
                format!("issue #{number}")
            }
            Kind::Artifact => "artifact".into(),
            Kind::Jira | Kind::Linear | Kind::Ticket => self.identity.clone(),
        }
    }

    /// Jira, Linear and a bare key are the same ticket when the key is the same.
    fn same_as(&self, other: &SessionLink) -> bool {
        let ticket = |k: Kind| matches!(k, Kind::Jira | Kind::Linear | Kind::Ticket);
        let same_kind = self.kind == other.kind || (ticket(self.kind) && ticket(other.kind));
        same_kind && self.identity == other.identity
    }
}

/// Whether `text` is exactly one ticket key, such as `FS-519`.
fn is_key(text: &str) -> bool {
    crate::links::ticket_keys(text) == [text.to_uppercase()]
}

/// Characters that end a sentence or close markdown emphasis right after a link.
const TRAILING: &[char] = &['.', ',', ':', ';', '!', '?', '*', '_'];

const HOSTS: &[&str] = &["github.com/", "www.github.com/", "linear.app/", "claude.ai/"];

/// Recognises a URL or a bare ticket key. A placeholder from an example (`#0`, `FS-000`,
/// `JIRA-123` on `miempresa.atlassian.net`) is not a link.
pub fn parse(entry: &str) -> Option<SessionLink> {
    parse_any(entry).filter(|l| !is_placeholder(l))
}

/// The first part of the host names that examples use for a company's site.
const EXAMPLE_HOSTS: &[&str] = &[
    "example",
    "miempresa",
    "mi-empresa",
    "tuempresa",
    "tu-empresa",
    "empresa",
    "mycompany",
    "my-company",
    "yourcompany",
    "your-company",
    "yourdomain",
    "your-domain",
    "yoursite",
    "your-site",
    "your-org",
    "yourorg",
    "company",
];

/// A link that only an example or a template writes: issue or pull request number 0, a
/// ticket whose number is all zeros, and any ticket on an example company's Jira.
fn is_placeholder(link: &SessionLink) -> bool {
    let zeros = |n: &str| !n.is_empty() && n.chars().all(|c| c == '0');
    match link.kind {
        Kind::PullRequest | Kind::Issue => zeros(link.identity.rsplit('#').next().unwrap_or("")),
        Kind::Jira | Kind::Linear | Kind::Ticket => {
            let number = link.identity.rsplit('-').next().unwrap_or("");
            let host = link.canonical.strip_prefix("https://").and_then(|r| r.split('.').next());
            zeros(number) || host.is_some_and(|h| EXAMPLE_HOSTS.contains(&h))
        }
        Kind::Artifact => false,
    }
}

fn parse_any(entry: &str) -> Option<SessionLink> {
    // Markdown bold and sentence punctuation stick to a link written at the end of a phrase.
    let entry = entry.trim().trim_end_matches(TRAILING);
    if entry.is_empty() || entry.contains(char::is_whitespace) {
        return None;
    }
    let lower = entry.to_lowercase();
    let rest = if let Some(rest) =
        lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))
    {
        &entry[entry.len() - rest.len()..]
    } else if HOSTS.iter().any(|h| lower.starts_with(h)) || lower.contains(".atlassian.net/") {
        entry
    } else if is_key(entry) {
        let key = entry.to_uppercase();
        return Some(SessionLink { kind: Kind::Ticket, canonical: key.clone(), identity: key });
    } else {
        return None;
    };
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();

    if host == "github.com"
        && segs.len() >= 4
        && segs[2] == "pull"
        && !segs[3].is_empty()
        && segs[3].chars().all(|c| c.is_ascii_digit())
    {
        let (owner, repo, number) = (segs[0], segs[1], segs[3]);
        return Some(SessionLink {
            kind: Kind::PullRequest,
            canonical: format!("https://github.com/{owner}/{repo}/pull/{number}"),
            identity: format!("{owner}/{repo}#{number}").to_lowercase(),
        });
    }
    if host == "github.com"
        && segs.len() >= 4
        && segs[2] == "issues"
        && !segs[3].is_empty()
        && segs[3].chars().all(|c| c.is_ascii_digit())
    {
        let (owner, repo, number) = (segs[0], segs[1], segs[3]);
        return Some(SessionLink {
            kind: Kind::Issue,
            canonical: format!("https://github.com/{owner}/{repo}/issues/{number}"),
            identity: format!("{owner}/{repo}#{number}").to_lowercase(),
        });
    }
    if host.ends_with(".atlassian.net") && segs.len() >= 2 && segs[0] == "browse" && is_key(segs[1])
    {
        let key = segs[1].to_uppercase();
        return Some(SessionLink {
            kind: Kind::Jira,
            canonical: format!("https://{host}/browse/{key}"),
            identity: key,
        });
    }
    if host == "linear.app" && segs.len() >= 3 && segs[1] == "issue" && is_key(segs[2]) {
        let key = segs[2].to_uppercase();
        return Some(SessionLink {
            kind: Kind::Linear,
            canonical: format!("https://linear.app/{}/issue/{key}", segs[0]),
            identity: key,
        });
    }
    if host == "claude.ai" || host.ends_with(".claude.ai") {
        let at = segs.iter().position(|s| *s == "artifact" || *s == "artifacts")?;
        let id = segs.get(at + 1)?;
        return Some(SessionLink {
            kind: Kind::Artifact,
            canonical: format!("https://{host}/{}", segs[..=at + 1].join("/")),
            identity: id.to_lowercase(),
        });
    }
    None
}

/// Every recognised link in `text`, canonical, once each, in the order they appear.
pub fn extract(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("http") {
        let start = from + at;
        let tail = &text[start..];
        let end =
            tail.find(|c: char| c.is_whitespace() || URL_END.contains(&c)).unwrap_or(tail.len());
        from = start + end.max(4);
        if !(tail.starts_with("https://") || tail.starts_with("http://")) {
            continue;
        }
        // `https://claude.ai/artifact/Jgqx...` was cut short by whoever wrote it.
        let raw = &tail[..end];
        let cut_short = raw.ends_with("...") || raw.ends_with('…');
        let candidate = raw.trim_end_matches(TRAILING).trim_end_matches('…');
        let link = parse(candidate).filter(|l| l.kind != Kind::Ticket);
        if link.is_some_and(|l| !(cut_short && l.kind == Kind::Artifact)) {
            remember(&mut found, candidate);
        }
    }
    found
}

/// Whether the stored link `entry` is what `query` asks for: the link itself in any form, its
/// ticket key, `#4021`, `pull/4021`, `repo/pull/4021`, `owner/repo#4021`, or an artifact's id.
pub fn matches(entry: &str, query: &str) -> bool {
    let Some(link) = parse(entry) else { return false };
    let query = query.trim();
    if query.is_empty() {
        return false;
    }
    if let Some(asked) = parse(query) {
        return link.same_as(&asked);
    }
    let lower = query.to_lowercase();
    match link.kind {
        Kind::PullRequest | Kind::Issue => pr_short_form(&link.identity, &lower),
        Kind::Artifact => lower == link.identity,
        _ => false,
    }
}

/// `identity` is `owner/repo#number`; `query` is lower case.
fn pr_short_form(identity: &str, query: &str) -> bool {
    let (repo_path, number) = identity.split_once('#').unwrap_or((identity, ""));
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    // A repository given before the number has to be this one: all of it, or its last parts.
    let same_repo = |prefix: &str| {
        let prefix = prefix.trim_matches('/');
        prefix.is_empty() || repo_path == prefix || repo_path.ends_with(&format!("/{prefix}"))
    };
    if let Some((before, n)) = query.rsplit_once('#')
        && digits(n.trim())
    {
        let before = before.trim();
        let before = before.strip_suffix("pr").map(str::trim_end).unwrap_or(before);
        return n.trim() == number && same_repo(before);
    }
    if let Some(n) = query.strip_prefix("pr").map(str::trim)
        && digits(n)
    {
        return n == number;
    }
    if let Some(at) = query.rfind("pull/") {
        let n = query[at + 5..].trim_end_matches('/');
        return digits(n) && n == number && same_repo(&query[..at]);
    }
    false
}

/// Adds `entry` to `list` in canonical form unless a form of the same link is already there.
/// The oldest entries go once `MAX_LINKS` is reached.
pub fn remember(list: &mut Vec<String>, entry: &str) -> bool {
    let Some(link) = parse(entry) else { return false };
    if list
        .iter()
        .filter_map(|e| parse(e))
        .any(|e| e.kind == link.kind && e.identity == link.identity)
    {
        return false;
    }
    list.push(link.canonical);
    if list.len() > MAX_LINKS {
        list.remove(0);
    }
    true
}

/// Reads the part of the transcript at `path` that `previous` has not read yet, and returns
/// the record with what it found added.
///
/// Transcripts reach hundreds of megabytes, so only complete lines past `previous.read` are
/// read; a line still being written waits for the next scan. Another conversation, or a file
/// shorter than what was read, starts from the beginning, keeping the links already found.
pub fn scan(path: &Path, previous: &LinkRecord, session: &str) -> std::io::Result<LinkRecord> {
    let mut record = previous.clone();
    if record.session.as_deref() != Some(session) {
        record.session = Some(session.to_string());
        record.read = 0;
    }
    if std::fs::metadata(path)?.len() < record.read {
        record.read = 0;
    }
    let scanned = read_from(path, record.read, &[])?;
    for url in &scanned.found {
        remember(&mut record.found, url);
    }
    record.read = scanned.read;
    Ok(record)
}

/// What one read of a transcript found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scanned {
    /// Every recognised link, canonical, in the order met; may repeat.
    pub found: Vec<String>,
    /// Titles and artifact files, merged by URL with [`merge`].
    pub info: Vec<LinkInfo>,
    /// The byte after the last complete line read.
    pub read: u64,
    /// Publish calls still waiting for their result, for the next read.
    pub pending: Vec<Pending>,
    /// Pages published whole, for hangard to write as their copies.
    pub inline: Vec<Inline>,
}

/// Reads the complete lines of the transcript at `path` from byte `from` on. A file shorter
/// than `from` is read from the start. `pending` are the publish calls an earlier read left
/// waiting for their result.
pub fn read_from(path: &Path, from: u64, pending: &[Pending]) -> std::io::Result<Scanned> {
    use std::io::{BufRead, Seek, SeekFrom};
    let restart = std::fs::metadata(path)?.len() < from;
    let from = if restart { 0 } else { from };
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(from))?;
    let mut reader = std::io::BufReader::with_capacity(1 << 20, file);
    let mut scanned = Scanned { read: from, ..Scanned::default() };
    if !restart {
        scanned.pending = pending.to_vec();
    }
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = reader.read_until(b'\n', &mut line)?;
        if read == 0 || line.last() != Some(&b'\n') {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        let (found, info) = read_line(&text);
        scanned.found.extend(found);
        for info in info {
            merge(&mut scanned.info, info);
        }
        join_publish(path, scanned.read, &text, &mut scanned);
        scanned.read += read as u64;
    }
    Ok(scanned)
}

/// Remembers the publish calls of the line at `at`, and joins a result to the call it
/// answers: the call's input names the files and may hold the whole page.
fn join_publish(path: &Path, at: u64, text: &str, scanned: &mut Scanned) {
    let calls = text.contains("\"tool_use\"") && text.contains("claude-artifacts__");
    let answers = text.contains("tool_use_id")
        && text.contains("claude.ai/artifact")
        && scanned.pending.iter().any(|p| text.contains(&p.id));
    if !calls && !answers {
        return;
    }
    let Ok(json) = serde_json::from_str::<serde_json::Value>(text) else { return };
    if calls {
        for id in publish_calls(&json) {
            // A message streamed in parts repeats its earlier calls on the next line.
            if !scanned.pending.iter().any(|p| p.id == id) {
                scanned.pending.push(Pending { id, at });
            }
        }
        let over = scanned.pending.len().saturating_sub(MAX_PENDING);
        scanned.pending.drain(..over);
    }
    if !answers {
        return;
    }
    for (id, objects) in tool_results(&json) {
        let Some(index) = scanned.pending.iter().position(|p| p.id == id) else { continue };
        let call = scanned.pending.remove(index);
        let Some(mut info) = objects.iter().find_map(artifact_info) else { continue };
        let Some(call_line) = line_at(path, call.at) else { continue };
        let Ok(call_json) = serde_json::from_str::<serde_json::Value>(&call_line) else {
            continue;
        };
        let Some(input) = call_input(&call_json, &id) else { continue };
        info.published = timestamp(&json);
        info.created = true;
        info.updated = info.published.clone();
        if let Some(inline) = join_input(&mut info, input) {
            scanned.inline.retain(|i| i.url != inline.url);
            scanned.inline.push(inline);
        }
        merge(&mut scanned.info, info);
    }
}

/// The line that starts at byte `at` of the file at `path`.
fn line_at(path: &Path, at: u64) -> Option<String> {
    use std::io::{BufRead, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut line = Vec::new();
    std::io::BufReader::new(file).read_until(b'\n', &mut line).ok()?;
    Some(String::from_utf8_lossy(&line).into_owned())
}

/// The links of one transcript line, and what the line says about them.
///
/// Only lines that name an artifact are parsed as JSON: there an Artifact tool result gives the
/// title and the file, and the URLs of claude.ai's templates (a `quickstart` result, a
/// `type_url`, a result's `type.url`) are dropped, since they are not the session's work.
pub fn read_line(text: &str) -> (Vec<String>, Vec<LinkInfo>) {
    let mut found = extract(text);
    let mut info = Vec::new();
    if text.contains("claude.ai/artifact")
        && let Ok(json) = serde_json::from_str::<serde_json::Value>(text)
    {
        let mut templates = Vec::new();
        templates_in(&json, &mut templates);
        let result = json.get("toolUseResult");
        let quickstart = result.is_some_and(|r| r.get("quickstart").is_some());
        let template = |url: &str| {
            parse(url).is_some_and(|l| {
                l.kind == Kind::Artifact
                    && (quickstart
                        || templates.iter().any(|t| parse(t).is_some_and(|t| t.same_as(&l))))
            })
        };
        found.retain(|url| !template(url));
        if let Some(result) = result {
            let published = result.get("url").map(|_| result);
            let read = result.get("file_read");
            let at =
                published.filter(|r| r.get("version").is_some()).and_then(|_| timestamp(&json));
            if let Some(mut found_info) = published.or(read).and_then(artifact_info) {
                found_info.created = at.is_some();
                found_info.published = at.clone();
                found_info.updated = at;
                if !found.contains(&found_info.url) {
                    found.push(found_info.url.clone());
                }
                info.push(found_info);
            }
        }
        // The claude-artifacts server answers with its JSON as the result's text.
        let mut named = Vec::new();
        for (_, objects) in tool_results(&json) {
            objects.iter().for_each(|o| named_artifacts(o, &mut named));
        }
        for found_info in named {
            if template(&found_info.url) || info.iter().any(|i| i.url == found_info.url) {
                continue;
            }
            if !found.contains(&found_info.url) {
                found.push(found_info.url.clone());
            }
            info.push(found_info);
        }
    }
    if text.contains("\"assistant\"") && text.contains("/pull/") {
        info.extend(said_prs(text));
    }
    if text.contains("\"gitOperation\"") && text.contains("\"created\"") {
        info.extend(created_prs(text, &mut found));
    }
    let ticket_result = text.contains("\"tool_result\"")
        && (text.contains("\\\"summary\\\"") || text.contains("\\\"identifier\\\""));
    if ticket_result && let Ok(json) = serde_json::from_str::<serde_json::Value>(text) {
        let mut tickets = Vec::new();
        for (_, objects) in tool_results(&json) {
            objects.iter().for_each(|o| crate::link_details::tickets_in(o, &mut tickets));
        }
        info.extend(tickets);
    }
    if text.contains("\"assistant\"") && DOC_EXTENSIONS.iter().any(|e| text.contains(e)) {
        info.extend(documents_in(text));
    }
    let assistant = text.contains("\"assistant\"");
    if assistant || text.contains("](http") {
        for (title, url) in markdown_links(text) {
            // Elsewhere (instructions, files read) only a ticket link whose text starts with
            // its key names it: `[FS-107 Migrate the permissions](…)`.
            let named_ticket = || {
                parse(&url).is_some_and(|l| {
                    matches!(l.kind, Kind::Jira | Kind::Linear)
                        && title.to_uppercase().starts_with(&l.identity)
                        && !without_key(&title, &l.identity).is_empty()
                })
            };
            if found.contains(&url) && (assistant || named_ticket()) {
                info.push(LinkInfo {
                    url,
                    title: Some(title),
                    source: SOURCE_MARKDOWN.into(),
                    ..LinkInfo::default()
                });
            }
        }
    }
    if assistant && text.contains(" · ") {
        for (key, title) in key_titles(text) {
            info.push(LinkInfo {
                url: key,
                title: Some(title),
                source: SOURCE_MARKDOWN.into(),
                ..LinkInfo::default()
            });
        }
    }
    (found, info)
}

/// The `KEY · Title` pairs of `raw`, a line that may hold JSON-escaped text: a ticket key
/// written before its title, as a table cell or a list item names a ticket. The title ends
/// at the line, a table cell or a Markdown link's end.
fn key_titles(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = raw[from..].find(" · ") {
        let dot = from + at;
        from = dot + " · ".len();
        let before = &raw[..dot];
        let start = before
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
        let key = &before[start..];
        if !is_key(key) {
            continue;
        }
        let rest = &raw[from..];
        let end = ["\\n", "\\\"", "\"", " | ", "|", "](", "`", "**"]
            .iter()
            .filter_map(|stop| rest.find(stop))
            .min()
            .unwrap_or(rest.len());
        let title = rest[..end].trim().trim_end_matches(['.', ',', ';', ']', ')']).trim();
        if title.chars().count() >= 3 {
            out.push((key.to_uppercase(), cut(title, 120)));
        }
    }
    out
}

/// The file endings of the documents a session keeps: Markdown and HTML.
const DOC_EXTENSIONS: &[&str] = &[".md", ".markdown", ".html", ".htm"];

/// Whether `path` names a Markdown or HTML file.
pub fn is_document_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    DOC_EXTENSIONS.iter().any(|e| lower.ends_with(e))
}

/// The tools whose `file_path` is a file the session wrote.
const WRITING_TOOLS: &[&str] = &["Write", "Edit", "MultiEdit"];

/// The documents an assistant line wrote (a `Write` or `Edit` of a Markdown or HTML file) or
/// linked (`[text](/abs/path.md)` in its text).
fn documents_in(text: &str) -> Vec<LinkInfo> {
    let mut out = Vec::new();
    if text.contains("\"tool_use\"")
        && let Ok(json) = serde_json::from_str::<serde_json::Value>(text)
        && let Some(items) = json.pointer("/message/content").and_then(|c| c.as_array())
    {
        for item in items {
            let tool = item.get("name").and_then(|n| n.as_str()).unwrap_or_default();
            let input = item.get("input");
            let path = input.and_then(|i| i.get("file_path")).and_then(|p| p.as_str());
            let Some(path) = path.filter(|p| is_document_path(p) && WRITING_TOOLS.contains(&tool))
            else {
                continue;
            };
            let content = input.and_then(|i| i.get("content")).and_then(|c| c.as_str());
            out.push(document(path, content.and_then(|c| heading_of(path, c))));
        }
    }
    for (title, path) in local_links(text) {
        out.push(document(&path, Some(title)));
    }
    out
}

fn document(path: &str, title: Option<String>) -> LinkInfo {
    LinkInfo {
        url: path.to_string(),
        title,
        source: SOURCE_FILE.into(),
        path: Some(path.to_string()),
        ..LinkInfo::default()
    }
}

/// A document's first `# heading`, or an HTML page's `<title>`.
fn heading_of(path: &str, content: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    let found = if lower.ends_with(".html") || lower.ends_with(".htm") {
        let start = content.find("<title>")? + "<title>".len();
        let end = content[start..].find("</title>")?;
        content[start..start + end].trim().to_string()
    } else {
        let line = content.lines().find(|l| l.starts_with("# "))?;
        line.trim_start_matches('#').trim().to_string()
    };
    (!found.is_empty()).then(|| cut(&found, 120))
}

/// The `[text](path)` pairs of `raw`, a line that may hold JSON-escaped text, whose target is
/// an absolute path to a Markdown or HTML file.
fn local_links(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = raw[from..].find("](") {
        let close = from + at;
        from = close + 2;
        let tail = &raw[close + 2..];
        let Some(end) = tail.find(')') else { continue };
        let target = tail[..end].replace("\\\\", "\\");
        let target = target.strip_prefix("file://").unwrap_or(&target).to_string();
        let bytes = target.as_bytes();
        let windows =
            bytes.get(1) == Some(&b':') && bytes.first().is_some_and(u8::is_ascii_alphabetic);
        if !(target.starts_with('/') || windows) || !is_document_path(&target) {
            continue;
        }
        let Some(open) = raw[..close].rfind('[') else { continue };
        let inner = &raw[open + 1..close];
        if inner.contains(']') || inner.contains("\\n") || inner.chars().count() > 200 {
            continue;
        }
        let title = inner.trim().trim_matches(['*', '`', '_']).trim().to_string();
        if !title.is_empty() {
            out.push((title, target));
        }
    }
    out
}

/// Every URL under a `type_url` key, or the `url` of an object under a `type` key.
fn templates_in(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, inner) in map {
                match (key.as_str(), inner) {
                    ("type_url", serde_json::Value::String(url)) => out.push(url.clone()),
                    ("type", serde_json::Value::Object(t)) => {
                        if let Some(url) = t.get("url").and_then(|u| u.as_str()) {
                            out.push(url.to_string());
                        }
                    }
                    _ => {}
                }
                templates_in(inner, out);
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| templates_in(v, out)),
        serde_json::Value::String(text)
            if text.contains("type_url")
                || (text.trim_start().starts_with(['{', '[']) && text.contains("\"type\"")) =>
        {
            // A tool result's text repeats its JSON as a string.
            if let Ok(inner) = serde_json::from_str::<serde_json::Value>(text) {
                templates_in(&inner, out);
            }
        }
        _ => {}
    }
}

/// The artifact an Artifact tool result describes.
fn artifact_info(result: &serde_json::Value) -> Option<LinkInfo> {
    let text = |key: &str| result.get(key).and_then(|v| v.as_str()).map(str::to_string);
    let link = parse(&text("url")?).filter(|l| l.kind == Kind::Artifact)?;
    let title = text("title").map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    Some(LinkInfo {
        url: link.canonical,
        title,
        source: SOURCE_ARTIFACT.into(),
        path: text("path").filter(|p| !p.is_empty()),
        version: text("version"),
        served_at: text("served_at"),
        typed: result.get("type").is_some_and(|t| !t.is_null())
            || result.get("from_type").and_then(|t| t.as_bool()).unwrap_or(false),
        description: text("description").map(|d| one_line(&d)).filter(|d| !d.is_empty()),
        ..LinkInfo::default()
    })
}

/// The time a transcript line was written, as it writes it (ISO 8601).
fn timestamp(json: &serde_json::Value) -> Option<String> {
    json.get("timestamp").and_then(|t| t.as_str()).map(str::to_string)
}

/// `text` on one line, its runs of white space made one space, cut to [`ABOUT_CHARS`].
pub fn one_line(text: &str) -> String {
    cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), ABOUT_CHARS)
}

/// How long an artifact's description is kept.
pub const ABOUT_CHARS: usize = 200;

/// The claude-artifacts server's tools that publish a page, by the end of their name (the
/// server's prefix changes with how it is installed).
const PUBLISH_TOOLS: &[&str] = &[
    "claude-artifacts__publish_version",
    "claude-artifacts__publish_files",
    "claude-artifacts__create_from_type",
    "claude-artifacts__edit_version",
];

/// A publish call of the claude-artifacts server whose result was not read yet: its result
/// names the artifact, and its input the files, so the two are joined when the result comes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    /// The `tool_use` id the result answers.
    pub id: String,
    /// The byte where the call's line starts in the transcript.
    pub at: u64,
}

/// How many unanswered publish calls are remembered; a call whose result never came is
/// forgotten after this many newer ones.
const MAX_PENDING: usize = 32;

/// A page published whole in the call's input (`publish_version`'s `content`): hangard
/// writes it as the artifact's copy, since there is no file to copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inline {
    pub url: String,
    pub version: Option<String>,
    pub html: String,
}

/// The pull requests the agent wrote in the text of an assistant line.
fn said_prs(text: &str) -> Vec<LinkInfo> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(text) else { return Vec::new() };
    if json.get("type").and_then(|t| t.as_str()) != Some("assistant") {
        return Vec::new();
    }
    let Some(items) = json.pointer("/message/content").and_then(|c| c.as_array()) else {
        return Vec::new();
    };
    let mut out: Vec<LinkInfo> = Vec::new();
    for words in items
        .iter()
        .filter(|i| i.get("type").and_then(|t| t.as_str()) == Some("text"))
        .filter_map(|i| i.get("text").and_then(|t| t.as_str()))
    {
        for url in extract(words) {
            let pr = parse(&url).is_some_and(|l| l.kind == Kind::PullRequest);
            if pr && !out.iter().any(|i| i.url == url) {
                out.push(LinkInfo { url, said: true, ..LinkInfo::default() });
            }
        }
    }
    out
}

/// The pull requests a tool result says the session opened: Claude Code writes
/// `toolUseResult.gitOperation.pr` with `"action": "created"` after a `gh pr create`.
fn created_prs(text: &str, found: &mut Vec<String>) -> Vec<LinkInfo> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(text) else { return Vec::new() };
    let Some(pr) = json.pointer("/toolUseResult/gitOperation/pr") else { return Vec::new() };
    if pr.get("action").and_then(|a| a.as_str()) != Some("created") {
        return Vec::new();
    }
    let Some(link) = pr.get("url").and_then(|u| u.as_str()).and_then(parse) else {
        return Vec::new();
    };
    if link.kind != Kind::PullRequest {
        return Vec::new();
    }
    if !found.contains(&link.canonical) {
        found.push(link.canonical.clone());
    }
    vec![LinkInfo { url: link.canonical, created: true, ..LinkInfo::default() }]
}

/// The publish calls of an assistant line: `(tool_use id)`.
fn publish_calls(json: &serde_json::Value) -> Vec<String> {
    let Some(items) = json.pointer("/message/content").and_then(|c| c.as_array()) else {
        return Vec::new();
    };
    items
        .iter()
        .filter(|i| i.get("type").and_then(|t| t.as_str()) == Some("tool_use"))
        .filter(|i| {
            let name = i.get("name").and_then(|n| n.as_str()).unwrap_or_default();
            PUBLISH_TOOLS.iter().any(|t| name.ends_with(t))
        })
        .filter_map(|i| i.get("id").and_then(|id| id.as_str()).map(str::to_string))
        .collect()
}

/// The input of the call `id` in the assistant line `json`.
fn call_input<'a>(json: &'a serde_json::Value, id: &str) -> Option<&'a serde_json::Value> {
    json.pointer("/message/content")?
        .as_array()?
        .iter()
        .find(|i| i.get("id").and_then(|v| v.as_str()) == Some(id))?
        .get("input")
}

/// The tool results of a user line, by the id of the call each answers, with the JSON
/// objects their texts hold.
fn tool_results(json: &serde_json::Value) -> Vec<(String, Vec<serde_json::Value>)> {
    let Some(items) = json.pointer("/message/content").and_then(|c| c.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        if item.get("type").and_then(|t| t.as_str()) != Some("tool_result") {
            continue;
        }
        let id = item.get("tool_use_id").and_then(|v| v.as_str()).unwrap_or_default();
        let mut objects = Vec::new();
        let mut push = |text: &str| {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(text.trim())
                && (value.is_object() || value.is_array())
            {
                objects.push(value);
            }
        };
        match item.get("content") {
            Some(serde_json::Value::String(text)) => push(text),
            Some(serde_json::Value::Array(parts)) => {
                for part in parts {
                    if let Some(text) = part.get("text").and_then(|t| t.as_str()) {
                        push(text);
                    }
                }
            }
            _ => {}
        }
        out.push((id.to_string(), objects));
    }
    out
}

/// Every artifact a claude-artifacts result names with its title: a publish, `get_artifact`,
/// `read_artifact`'s summary, or each entry of `list_artifacts`. Templates are left out.
fn named_artifacts(value: &serde_json::Value, out: &mut Vec<LinkInfo>) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(info) = artifact_info(value).filter(|i| i.title.is_some()) {
                out.push(info);
            }
            for (key, inner) in map {
                if key != "type" {
                    named_artifacts(inner, out);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| named_artifacts(v, out)),
        _ => {}
    }
}

/// What the input of a publish call adds to its result's `info`: the title when the result
/// has none, the description, every listed file, and the page itself when it came whole.
fn join_input(info: &mut LinkInfo, input: &serde_json::Value) -> Option<Inline> {
    let text = |key: &str| {
        input.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|t| !t.is_empty())
    };
    if info.title.is_none() {
        info.title = text("title").or_else(|| text("artifact_title")).map(str::to_string);
    }
    if info.description.is_none() {
        info.description = text("description").map(one_line);
    }
    let files: Vec<ServedFile> = input
        .get("files")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let served = f.get("as")?.as_str()?.trim().to_string();
            let path = f.get("path")?.as_str()?.trim().to_string();
            (!served.is_empty() && !path.is_empty()).then_some(ServedFile { served, path })
        })
        .collect();
    if !files.is_empty() {
        let page = files
            .iter()
            .find(|f| f.served.eq_ignore_ascii_case("index.html"))
            .or_else(|| files.iter().find(|f| is_document_path(&f.served)))
            .unwrap_or(&files[0]);
        info.path = Some(page.path.clone());
        info.served_at = Some(page.served.clone());
        info.files = files;
    }
    let html = text("content")?;
    Some(Inline { url: info.url.clone(), version: info.version.clone(), html: html.to_string() })
}

/// The `[text](url)` pairs of `raw`, a line that may hold JSON-escaped text, with the URL in
/// canonical form. A text that is the URL itself, a bare key, or spans lines is not a title.
pub fn markdown_links(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = raw[from..].find("](http") {
        let close = from + at;
        from = close + 2;
        let tail = &raw[close + 2..];
        let Some(end) = tail.find(')') else { continue };
        let Some(link) = parse(&tail[..end]) else { continue };
        let Some(open) = raw[..close].rfind('[') else { continue };
        let inner = &raw[open + 1..close];
        if inner.contains(']') || inner.contains("\\n") || inner.chars().count() > 200 {
            continue;
        }
        let title = inner.replace("\\\"", "\"").replace("\\\\", "\\");
        let title = title.trim().trim_matches(['*', '`', '_']).trim().to_string();
        if title.is_empty()
            || parse(&title).is_some_and(|t| t.same_as(&link))
            || title.starts_with("http")
        {
            continue;
        }
        out.push((title, link.canonical));
    }
    out
}

/// Adds `new` to `list`, or folds it into the entry of the same URL: an artifact title wins
/// over a Markdown one, and a newer artifact version replaces the older file and its copy.
pub fn merge(list: &mut Vec<LinkInfo>, new: LinkInfo) -> bool {
    let Some(old) = list.iter_mut().find(|i| i.url == new.url) else {
        list.push(new);
        return true;
    };
    let before = old.clone();
    old.created |= new.created;
    old.said |= new.said;
    let artifact = new.source == SOURCE_ARTIFACT;
    // The page's own `<title>` names it only while nothing else does, and link text never
    // renames what the Artifact tool, `gh` or a ticket's own tool result named.
    let rank = |source: &str| match source {
        SOURCE_ARTIFACT => 2,
        SOURCE_GH | SOURCE_TICKET => 1,
        _ => 0,
    };
    let page = new.source == SOURCE_PAGE;
    let rewritten = new.source == SOURCE_FILE && old.source == SOURCE_FILE;
    let from_gh = new.source == SOURCE_GH;
    let names = if page {
        old.title.is_none()
    } else {
        old.title.is_none() || rank(&new.source) >= rank(&old.source)
    };
    if names && new.title.is_some() {
        old.title = new.title;
        old.source = new.source;
    } else if old.source.is_empty() {
        old.source = new.source;
    }
    if new.description.is_some() && (artifact || old.description.is_none()) {
        old.description = new.description;
    } else if rewritten {
        // Written or linked again: hangard reads the file again for its summary.
        old.description = None;
    }
    if new.state.is_some() {
        old.state = new.state.clone();
    }
    if from_gh && new.state.is_some() {
        // `gh` answered for the whole pull request: no checks now means none.
        old.checks = new.checks.clone();
    } else if new.checks.is_some() {
        old.checks = new.checks.clone();
    }
    if old.published.is_none() {
        old.published = new.published.clone();
    }
    if new.updated.is_some() {
        old.updated = new.updated.clone();
    }
    if new.pr.is_some() {
        old.pr = new.pr.clone();
    }
    if artifact && new.path.is_some() && (new.version != old.version || old.path.is_none()) {
        // A republish lists only the files it changed; the others are still served.
        let mut files: Vec<ServedFile> = old
            .files
            .iter()
            .filter(|f| !new.files.iter().any(|n| n.served == f.served))
            .cloned()
            .collect();
        files.extend(new.files);
        old.files = files;
        old.path = new.path;
        old.version = new.version;
        old.served_at = new.served_at;
        old.typed = new.typed;
        old.copy = None;
    } else if artifact && new.path.is_none() && new.version.is_some() && old.version.is_none() {
        old.version = new.version;
    } else if artifact && old.files.is_empty() && new.version == old.version {
        // A store written before files were kept learns them on its next read.
        old.files = new.files;
    }
    *old != before
}

/// A link as the interface shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub kind: Kind,
    /// One glyph that says what kind of link it is, drawn apart from the name.
    pub icon: &'static str,
    /// The readable name in full: the artifact's title, `#4021 · title`, `FS-107 · title`.
    pub name: String,
    /// `name` cut to [`LABEL_CHARS`] with an ellipsis.
    pub short: String,
    pub url: String,
    /// Where it lives: the host or `owner/repo`.
    pub place: String,
    /// The line under the name, in parts: a pull request's or ticket's state and checks, an
    /// artifact's kind and what it is about, then where it lives when nothing else says it.
    pub details: Vec<String>,
    /// The names of a pull request's failing checks, for its tooltip.
    pub failed: Vec<String>,
    /// What the user types or says: `#4021`, `FS-107`; none for an artifact.
    pub key: Option<String>,
}

impl Kind {
    /// The glyph of [`Label::icon`].
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Artifact => "◆",
            Kind::PullRequest => "●",
            Kind::Issue => "◎",
            Kind::Jira | Kind::Linear | Kind::Ticket => "▣",
        }
    }
}

/// Cuts `text` to `max` characters, the last one an ellipsis.
pub fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

/// How `link` is shown, with the title `info` holds for it, if any.
pub fn describe(link: &str, info: &[LinkInfo]) -> Option<Label> {
    let parsed = parse(link)?;
    // A ticket's title may sit under its URL or under its bare key; the URL's comes first.
    let same: Vec<&LinkInfo> =
        info.iter().filter(|i| parse(&i.url).is_some_and(|l| l.same_as(&parsed))).collect();
    let titled = |i: &&&LinkInfo| i.title.as_deref().is_some_and(|t| !t.trim().is_empty());
    let title = same
        .iter()
        .filter(titled)
        .find(|i| i.url == parsed.canonical)
        .or_else(|| same.iter().find(titled))
        .and_then(|i| i.title.clone())
        .or_else(|| same.iter().find_map(|i| file_stem(i.path.as_deref())));
    let host = parsed
        .canonical
        .strip_prefix("https://")
        .and_then(|r| r.split('/').next())
        .unwrap_or_default()
        .to_string();
    let (name, place, key) = match parsed.kind {
        Kind::Artifact => (title.unwrap_or_else(|| "Artifact sin título".into()), host, None),
        Kind::PullRequest | Kind::Issue => {
            let (repo, number) = parsed.identity.split_once('#').unwrap_or_default();
            let repo = parsed
                .canonical
                .strip_prefix("https://github.com/")
                .and_then(|r| r.split("/pull/").next())
                .and_then(|r| r.split("/issues/").next())
                .unwrap_or(repo)
                .to_string();
            let key = format!("#{number}");
            let rest = title.as_deref().map(|t| {
                let t = t.trim();
                let t = t.strip_prefix("PR").unwrap_or(t).trim_start();
                without_key(t, &key)
            });
            let name = format!("{key} · {}", rest.filter(|r| !r.is_empty()).unwrap_or(&repo));
            (name, repo, Some(key))
        }
        Kind::Jira | Kind::Linear | Kind::Ticket => {
            let key = parsed.identity.clone();
            let rest = title.as_deref().map(|t| without_key(t.trim(), &key));
            let name = match rest.filter(|r| !r.is_empty()) {
                Some(rest) => format!("{key} · {rest}"),
                None => key.clone(),
            };
            (name, host, Some(key))
        }
    };
    let state = same.iter().find_map(|i| i.state.as_deref()).map(crate::link_details::state_label);
    let checks = same.iter().find_map(|i| i.checks.as_ref());
    let mut details: Vec<String> = state.into_iter().collect();
    details.extend(checks.and_then(crate::link_details::checks_label));
    if parsed.kind == Kind::Artifact {
        let first = same.first().copied().cloned().unwrap_or_default();
        details.push(crate::link_details::artifact_kind(&first).to_string());
        let about = same.iter().find_map(|i| i.about()).filter(|a| *a != name);
        details.push(about.map(str::to_string).unwrap_or_else(|| place.clone()));
    } else {
        details.push(place.clone());
    }
    details.retain(|d| !d.is_empty());
    Some(Label {
        kind: parsed.kind,
        icon: parsed.kind.icon(),
        short: cut(&name, LABEL_CHARS),
        name,
        url: parsed.canonical,
        place,
        details,
        failed: checks.map(|c| c.failed.clone()).unwrap_or_default(),
        key,
    })
}

/// `title` without a leading `key` and the separator after it.
fn without_key<'a>(title: &'a str, key: &str) -> &'a str {
    let lower = title.to_uppercase();
    if lower.starts_with(&key.to_uppercase()) {
        title.get(key.len()..).unwrap_or(title).trim_start_matches([' ', ':', '·', '-', '|'])
    } else {
        title
    }
}

fn file_stem(path: Option<&str>) -> Option<String> {
    let name = path?.rsplit(['/', '\\']).next()?;
    let stem = name.split('.').next().unwrap_or(name);
    (!stem.is_empty()).then(|| stem.to_string())
}

/// Who opened a pull request, between which branches, how big it is and where its review is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrFacts {
    /// The author's GitHub login.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub head: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base: String,
    #[serde(default)]
    pub additions: u64,
    #[serde(default)]
    pub deletions: u64,
    #[serde(default)]
    pub files: u64,
    /// GitHub's review decision: `APPROVED`, `CHANGES_REQUESTED` or `REVIEW_REQUIRED`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub review: String,
    /// When it last changed, ISO 8601.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub updated_at: String,
}

/// One entry of a session's Artifacts view: an artifact or a Markdown or HTML document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    /// The readable name: the artifact's title, the document's heading or file name.
    pub name: String,
    /// The artifact's URL, or the document's path.
    pub url: String,
    /// The document's path; none for an artifact, whose file is in its [`LinkInfo`].
    pub file: Option<String>,
    pub artifact: bool,
    /// Where it lives: `claude.ai`, or the document's folder.
    pub place: String,
    /// What it is about, in one line, when hangard knows: see [`LinkInfo::description`].
    pub about: Option<String>,
    /// What kind of page or file it is: "Página HTML", "Markdown".
    pub kind: String,
    /// A document's file name, which its row shows; its folder is in [`Document::place`].
    pub file_name: Option<String>,
    /// When an artifact was first published and its newest version, ISO 8601.
    pub published: Option<String>,
    pub updated: Option<String>,
    /// An artifact this session published, as opposed to one it only named.
    pub created: bool,
}

/// A session's artifacts, then the documents it wrote or linked, newest first, once each.
pub fn documents(links: &[String], info: &[LinkInfo]) -> Vec<Document> {
    fn of<'a>(info: &'a [LinkInfo], url: &'a str) -> impl Iterator<Item = &'a LinkInfo> {
        info.iter().filter(move |i| i.url == url)
    }
    let mut out: Vec<Document> = preview_titled(links, info, MAX_LINKS)
        .into_iter()
        .filter(|l| l.kind == Kind::Artifact)
        .map(|l| {
            let first = of(info, &l.url).next().cloned().unwrap_or_default();
            let about = of(info, &l.url)
                .find_map(|i| i.about().map(str::to_string))
                .filter(|a| *a != l.name);
            let published = of(info, &l.url).find_map(|i| i.published.clone());
            let updated = of(info, &l.url).find_map(|i| i.updated.clone());
            let created = of(info, &l.url).any(|i| i.created);
            Document {
                created,
                about,
                kind: crate::link_details::artifact_kind(&first).to_string(),
                published,
                updated,
                name: l.name,
                url: l.url,
                file: None,
                artifact: true,
                place: l.place,
                file_name: None,
            }
        })
        .collect();
    out.reverse();
    for doc in info.iter().rev().filter(|i| i.source == SOURCE_FILE) {
        let path = doc.path.clone().unwrap_or_else(|| doc.url.clone());
        if out.iter().any(|d| d.file.as_deref() == Some(path.as_str())) {
            continue;
        }
        let (folder, name) = path.rsplit_once(['/', '\\']).unwrap_or(("", path.as_str()));
        let title = doc.title.clone().unwrap_or_else(|| name.to_string());
        let kind = match crate::artifacts::format_of(Path::new(&path)) {
            crate::artifacts::Format::Html => "HTML",
            _ => "Markdown",
        };
        out.push(Document {
            about: doc.about().map(str::to_string).filter(|a| *a != title),
            name: title,
            url: doc.url.clone(),
            place: folder.to_string(),
            file: Some(path.clone()),
            artifact: false,
            kind: kind.into(),
            file_name: Some(name.to_string()),
            published: None,
            updated: None,
            created: false,
        });
    }
    out
}

/// The links a session preview lists: one per distinct link that has a page to open, in the
/// order given, at most `max`, named with what `info` knows. A bare ticket key has no URL, so
/// it is left out.
pub fn preview_titled(links: &[String], info: &[LinkInfo], max: usize) -> Vec<Label> {
    let mut seen: Vec<SessionLink> = Vec::new();
    let mut out = Vec::new();
    for link in links {
        let Some(parsed) = parse(link) else { continue };
        if parsed.kind == Kind::Ticket || seen.iter().any(|s| s.same_as(&parsed)) {
            continue;
        }
        if let Some(label) = describe(link, info) {
            out.push(label);
        }
        seen.push(parsed);
        if out.len() == max {
            break;
        }
    }
    out
}

/// The label of the link in `links` that `needle` finds, for a search row that says why a
/// session was offered: by its address or short form, or, for an artifact, by its title.
pub fn matched_label(links: &[String], info: &[LinkInfo], needle: &str) -> Option<String> {
    let needle = needle.trim();
    let lower = needle.to_lowercase();
    let by_title = |link: &&String| {
        lower.chars().count() >= 3
            && describe(link, info)
                .is_some_and(|d| d.kind == Kind::Artifact && d.name.to_lowercase().contains(&lower))
    };
    let link = links.iter().find(|l| matches(l, needle)).or_else(|| links.iter().find(by_title))?;
    describe(link, info).map(|d| format!("{} {}", d.icon, d.short))
}

/// [`preview_titled`] as `(icon and name, url)` pairs, for a window that draws one text.
pub fn preview(links: &[String], info: &[LinkInfo], max: usize) -> Vec<(String, String)> {
    preview_titled(links, info, max)
        .into_iter()
        .map(|l| (format!("{} {}", l.icon, l.short), l.url))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PR: &str = "https://github.com/Example-Software-Ecosystem/web-backoffice/pull/4021";

    #[test]
    fn recognises_each_kind() {
        let pr = parse(PR).unwrap();
        assert_eq!(pr.kind, Kind::PullRequest);
        assert_eq!(pr.identity, "example-software-ecosystem/web-backoffice#4021");
        assert_eq!(pr.label(), "PR #4021");

        let jira = parse("https://globex.atlassian.net/browse/FS-519").unwrap();
        assert_eq!(jira.kind, Kind::Jira);
        assert_eq!(jira.identity, "FS-519");
        assert_eq!(jira.label(), "FS-519");

        let linear = parse("https://linear.app/acme/issue/KEV-115/make-cards-clear").unwrap();
        assert_eq!(linear.kind, Kind::Linear);
        assert_eq!(linear.canonical, "https://linear.app/acme/issue/KEV-115");
        assert_eq!(linear.identity, "KEV-115");

        let artifact =
            parse("https://claude.ai/code/artifact/0b5e4c1a-1111-2222-3333-444455556666").unwrap();
        assert_eq!(artifact.kind, Kind::Artifact);
        assert_eq!(artifact.identity, "0b5e4c1a-1111-2222-3333-444455556666");
        assert_eq!(artifact.label(), "artifact");
        assert_eq!(parse("https://claude.ai/artifact/abc123").unwrap().kind, Kind::Artifact);

        let key = parse("fs-519").unwrap();
        assert_eq!(key.kind, Kind::Ticket);
        assert_eq!(key.canonical, "FS-519");
    }

    #[test]
    fn a_github_issue_is_its_own_kind_named_by_number_and_title() {
        let issue = parse("https://github.com/acme/web/issues/12#issuecomment-9").unwrap();
        assert_eq!(issue.kind, Kind::Issue);
        assert_eq!(issue.canonical, "https://github.com/acme/web/issues/12");
        assert_eq!(issue.label(), "issue #12");
        let pr = parse("https://github.com/acme/web/pull/12").unwrap();
        assert!(!issue.same_as(&pr), "issue 12 is not PR 12");
        assert!(matches(&issue.canonical, "#12"));
        let untitled = describe(&issue.canonical, &[]).unwrap();
        assert_eq!((untitled.name.as_str(), untitled.icon), ("#12 · acme/web", "◎"));
        let info = [LinkInfo {
            url: issue.canonical.clone(),
            title: Some("Totals are off by one".into()),
            ..LinkInfo::default()
        }];
        assert_eq!(describe(&issue.canonical, &info).unwrap().name, "#12 · Totals are off by one");
        let found = extract("see https://github.com/acme/web/issues/12 and more");
        assert_eq!(found, vec![issue.canonical]);
    }

    #[test]
    fn drops_what_does_not_change_the_link() {
        let pr = parse(&format!("{PR}/files?w=1#diff")).unwrap();
        assert_eq!(pr.canonical, PR);
        let jira = parse("https://site.atlassian.net/browse/FS-519?focusedCommentId=1").unwrap();
        assert_eq!(jira.canonical, "https://site.atlassian.net/browse/FS-519");
        assert_eq!(
            parse("http://www.github.com/o/r/pull/7").unwrap().canonical,
            "https://github.com/o/r/pull/7"
        );
    }

    #[test]
    fn ignores_what_is_not_a_session_link() {
        assert!(parse("https://github.com/o/r").is_none());
        assert!(parse("https://github.com/o/r/issues").is_none());
        assert!(parse("https://example.com/browse/FS-1").is_none());
        assert!(parse("https://claude.ai/chat/abc").is_none());
        assert!(parse("hola").is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn finds_links_inside_a_transcript_line() {
        let line = format!(
            r#"{{"text":"Abrí el PR: {PR}\nTicket [FS-519](https://x.atlassian.net/browse/FS-519). Otra vez {PR}, y https://example.com"}}"#
        );
        assert_eq!(extract(&line), [PR, "https://x.atlassian.net/browse/FS-519"]);
    }

    #[test]
    fn the_whole_url_finds_the_session() {
        assert!(matches(PR, PR));
        assert!(matches(PR, &format!("  {PR}/files ")));
        assert!(!matches(
            PR,
            "https://github.com/Example-Software-Ecosystem/web-backoffice/pull/4022"
        ));
        assert!(!matches(PR, "https://github.com/other/web-backoffice/pull/4021"));
    }

    #[test]
    fn short_forms_of_a_pull_request_find_it() {
        for query in [
            "#4021",
            "pull/4021",
            "PR #4021",
            "pr 4021",
            "web-backoffice/pull/4021",
            "example-software-ecosystem/web-backoffice#4021",
        ] {
            assert!(matches(PR, query), "{query}");
        }
        assert!(!matches(PR, "#402"));
        assert!(!matches(PR, "4021"), "a bare number is too loose");
        assert!(!matches(PR, "otro/pull/4021"));
    }

    #[test]
    fn a_ticket_key_finds_its_jira_linear_or_branch_link() {
        assert!(matches("https://x.atlassian.net/browse/FS-519", "FS-519"));
        assert!(matches("https://x.atlassian.net/browse/FS-519", "fs-519"));
        assert!(matches("https://linear.app/k/issue/KEV-115", "KEV-115"));
        assert!(matches("FS-519", "https://x.atlassian.net/browse/FS-519"));
        assert!(matches(
            "https://linear.app/k/issue/KEV-115",
            "https://linear.app/k/issue/KEV-115/t"
        ));
        assert!(!matches("https://x.atlassian.net/browse/FS-519", "FS-51"));
        assert!(!matches("FS-519", "#519"));
    }

    #[test]
    fn an_artifact_is_found_by_its_url_or_its_id() {
        let entry = "https://claude.ai/code/artifact/0b5e4c1a-1111";
        assert!(matches(entry, entry));
        assert!(matches(entry, "claude.ai/code/artifact/0b5e4c1a-1111"));
        assert!(matches(entry, "0B5E4C1A-1111"));
        assert!(!matches(entry, "https://claude.ai/code/artifact/other"));
    }

    #[test]
    fn remembers_each_link_once() {
        let mut list = Vec::new();
        assert!(remember(&mut list, PR));
        assert!(!remember(&mut list, &format!("{PR}/files")));
        assert!(remember(&mut list, "FS-519"));
        assert_eq!(list, [PR, "FS-519"]);
        assert!(!remember(&mut list, "not a link"));
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hangar-links-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("t.jsonl")
    }

    #[test]
    fn reads_only_what_was_added_since_the_last_scan() {
        let path = scratch("incremental");
        std::fs::write(&path, format!("{{\"a\":\"{PR}\"}}\n")).unwrap();
        let first = scan(&path, &LinkRecord::default(), "s1").unwrap();
        assert_eq!(first.found, [PR]);
        assert_eq!(first.read, std::fs::metadata(&path).unwrap().len());
        assert_eq!(first.session.as_deref(), Some("s1"));

        // A line still being written is left for the next scan.
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"b\":\"https://linear.app/k/issue/KEV-1\"}\n{\"c\":\"https://x.atl");
        std::fs::write(&path, &text).unwrap();
        let second = scan(&path, &first, "s1").unwrap();
        assert_eq!(second.found, [PR, "https://linear.app/k/issue/KEV-1"]);
        text.push_str("assian.net/browse/FS-2\"}\n");
        std::fs::write(&path, &text).unwrap();
        let third = scan(&path, &second, "s1").unwrap();
        assert_eq!(third.found.last().unwrap(), "https://x.atlassian.net/browse/FS-2");
        assert_eq!(third.read, text.len() as u64);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn another_conversation_is_read_from_the_start_and_keeps_what_was_found() {
        let path = scratch("other");
        std::fs::write(&path, "{\"a\":\"https://claude.ai/artifact/xyz\"}\n").unwrap();
        let before = LinkRecord {
            found: vec![PR.to_string()],
            read: 9_999,
            session: Some("old".into()),
            ..LinkRecord::default()
        };
        let after = scan(&path, &before, "new").unwrap();
        assert_eq!(after.found, [PR, "https://claude.ai/artifact/xyz"]);
        assert_eq!(after.session.as_deref(), Some("new"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_preview_lists_each_openable_link_once() {
        let links = vec![
            "https://github.com/acme/web/pull/4021".to_string(),
            "FS-519".to_string(),
            "https://github.com/acme/web/pull/4021#discussion".to_string(),
            "https://acme.atlassian.net/browse/FS-519".to_string(),
            "https://linear.app/acme/issue/KEV-115/connect-route".to_string(),
        ];
        let shown = preview(&links, &[], 10);
        let labels: Vec<&str> = shown.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(labels, ["● #4021 · acme/web", "▣ FS-519", "▣ KEV-115"]);
        assert_eq!(shown[0].1, "https://github.com/acme/web/pull/4021");
        assert_eq!(preview(&links, &[], 1).len(), 1);
    }

    /// An Artifact `publish` result, trimmed from a real transcript (paths and ids replaced).
    const PUBLISHED: &str = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"Published https://claude.ai/artifact/K6YXDWMR6P"}]},"toolUseResult":{"url":"https://claude.ai/artifact/K6YXDWMR6P","path":"/home/k/code/canchas/docs/brand/palettes.html","artifact_id":"K6YXDWMR6P","title":"LaPotra palettes","version":"1795240315-4ac8","served_at":"project/palettes.html","type":{"url":"https://claude.ai/artifact/TEMPLATE1","release":"r1"}}}"#;

    /// A `quickstart` result: every URL in it is a template, none is the session's.
    const QUICKSTART: &str = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"Types: https://claude.ai/artifact/WHITEBOARD1 and https://claude.ai/artifact/DECK1"}]},"toolUseResult":{"quickstart":{"intent":"other","whiteboard_type":{"title":"Whiteboard","type_url":"https://claude.ai/artifact/WHITEBOARD1"},"types":[{"title":"Deck","type_url":"https://claude.ai/artifact/DECK1"}]}}}"#;

    #[test]
    fn an_artifact_result_gives_its_title_and_file_and_drops_its_template() {
        let (found, info) = read_line(PUBLISHED);
        assert_eq!(found, ["https://claude.ai/artifact/K6YXDWMR6P"]);
        assert_eq!(info.len(), 1);
        let info = &info[0];
        assert_eq!(info.title.as_deref(), Some("LaPotra palettes"));
        assert_eq!(info.source, SOURCE_ARTIFACT);
        assert_eq!(info.path.as_deref(), Some("/home/k/code/canchas/docs/brand/palettes.html"));
        assert_eq!(info.version.as_deref(), Some("1795240315-4ac8"));
        assert_eq!(info.served_at.as_deref(), Some("project/palettes.html"));
        assert!(info.typed);
    }

    #[test]
    fn template_urls_of_a_quickstart_or_a_type_url_are_not_kept() {
        assert_eq!(read_line(QUICKSTART), (vec![], vec![]));
        let create = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"Artifact","input":{"action":"publish","type_url":"https://claude.ai/artifact/DECK1","title":"Plan"}}]}}"#;
        assert!(read_line(create).0.is_empty());
        // The same scan through the transcript reader the GTK window uses.
        let path = scratch("templates");
        std::fs::write(&path, format!("{QUICKSTART}\n{PUBLISHED}\n")).unwrap();
        let record = scan(&path, &LinkRecord::default(), "s").unwrap();
        assert_eq!(record.found, ["https://claude.ai/artifact/K6YXDWMR6P"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_text_of_a_markdown_link_in_an_assistant_message_is_its_title() {
        let line = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Listo: [FS-107 Frontend - Migrar permisos](https://x.atlassian.net/browse/FS-107) y [https://github.com/o/r/pull/7](https://github.com/o/r/pull/7)."}]}}"#;
        let (found, info) = read_line(line);
        assert_eq!(
            found,
            ["https://x.atlassian.net/browse/FS-107", "https://github.com/o/r/pull/7"]
        );
        let titled: Vec<&LinkInfo> = info.iter().filter(|i| i.title.is_some()).collect();
        assert_eq!(titled.len(), 1, "a text equal to the URL is no title");
        assert_eq!(titled[0].title.as_deref(), Some("FS-107 Frontend - Migrar permisos"));
        assert_eq!(titled[0].source, SOURCE_MARKDOWN);
        assert!(info.iter().any(|i| i.said && i.url == "https://github.com/o/r/pull/7"));
        // In a user's message (instructions, a file read) only a ticket's text that starts
        // with its key is trusted as its title.
        let (_, info) = read_line(&line.replace("assistant", "user"));
        assert_eq!(info.len(), 1);
        assert_eq!(info[0].url, "https://x.atlassian.net/browse/FS-107");
        let pr = r#"{"type":"user","message":{"content":"Mirá [el arreglo](https://github.com/o/r/pull/7)"}}"#;
        assert!(read_line(pr).1.is_empty(), "a pull request's text from a user is no title");
    }

    #[test]
    fn labels_carry_the_title_never_a_bare_id() {
        let info = vec![
            LinkInfo {
                url: "https://claude.ai/artifact/K6YXDWMR6P".into(),
                title: Some("LaPotra palettes".into()),
                ..LinkInfo::default()
            },
            LinkInfo {
                url: "https://x.atlassian.net/browse/FS-107".into(),
                title: Some("FS-107 Frontend - Migrar permisos".into()),
                ..LinkInfo::default()
            },
            LinkInfo {
                url: PR.into(),
                title: Some("Fix the order total".into()),
                ..LinkInfo::default()
            },
        ];
        let artifact = describe("https://claude.ai/artifact/K6YXDWMR6P", &info).unwrap();
        assert_eq!((artifact.icon, artifact.name.as_str()), ("◆", "LaPotra palettes"));
        assert_eq!(artifact.place, "claude.ai");
        assert_eq!(artifact.key, None);
        let jira = describe("https://x.atlassian.net/browse/FS-107", &info).unwrap();
        assert_eq!(jira.name, "FS-107 · Frontend - Migrar permisos");
        assert_eq!(jira.key.as_deref(), Some("FS-107"));
        let pr = describe(PR, &info).unwrap();
        assert_eq!(pr.name, "#4021 · Fix the order total");
        assert_eq!(pr.place, "Example-Software-Ecosystem/web-backoffice");
        let untitled = describe("https://claude.ai/artifact/abc", &[]).unwrap();
        assert_eq!(untitled.name, "Artifact sin título");
        let from_file = LinkInfo {
            url: "https://claude.ai/artifact/abc".into(),
            path: Some("C:\\t\\report.md".into()),
            ..LinkInfo::default()
        };
        assert_eq!(
            describe("https://claude.ai/artifact/abc", &[from_file]).unwrap().name,
            "report"
        );
        let long = "a".repeat(60);
        assert_eq!(cut(&long, LABEL_CHARS).chars().count(), LABEL_CHARS);
        assert!(cut(&long, LABEL_CHARS).ends_with('…'));
    }

    #[test]
    fn a_search_names_the_link_it_matched_by_address_or_artifact_title() {
        let links = vec![PR.to_string(), "https://claude.ai/artifact/k6yx".to_string()];
        let info = vec![LinkInfo {
            url: "https://claude.ai/artifact/k6yx".into(),
            title: Some("LaPotra palettes".into()),
            ..LinkInfo::default()
        }];
        let pr = matched_label(&links, &info, "#4021").unwrap();
        assert_eq!(pr, "● #4021 · Example-Software-Ecosystem/web-…");
        assert_eq!(matched_label(&links, &info, "palettes").as_deref(), Some("◆ LaPotra palettes"));
        assert_eq!(matched_label(&links, &info, "pa"), None, "two letters match too much");
        assert_eq!(matched_label(&links, &info, "nada"), None);
    }

    #[test]
    fn an_artifact_title_wins_and_a_new_version_asks_for_a_new_copy() {
        let url = "https://claude.ai/artifact/abc".to_string();
        let mut list = vec![LinkInfo {
            url: url.clone(),
            title: Some("v1".into()),
            source: SOURCE_ARTIFACT.into(),
            path: Some("/p/a.html".into()),
            version: Some("1".into()),
            copy: Some("/state/a/1/a.html".into()),
            ..LinkInfo::default()
        }];
        let markdown = LinkInfo {
            url: url.clone(),
            title: Some("enlace".into()),
            source: SOURCE_MARKDOWN.into(),
            ..LinkInfo::default()
        };
        assert!(!merge(&mut list, markdown));
        assert_eq!(list[0].title.as_deref(), Some("v1"));
        let republished = LinkInfo {
            version: Some("2".into()),
            title: Some("v2".into()),
            copy: None,
            ..list[0].clone()
        };
        assert!(merge(&mut list, republished));
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].title.as_deref(), list[0].copy.as_deref()), (Some("v2"), None));
    }

    #[test]
    fn only_a_pull_request_the_agent_wrote_is_said() {
        let wrote = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Abrí [#12](https://github.com/acme/api/pull/12)."},{"type":"tool_use","id":"t","name":"Bash","input":{"command":"gh pr view https://github.com/acme/api/pull/99"}}]}}"#;
        let (_, info) = read_line(wrote);
        let said: Vec<&str> = info.iter().filter(|i| i.said).map(|i| i.url.as_str()).collect();
        assert_eq!(
            said,
            ["https://github.com/acme/api/pull/12"],
            "a command is not the agent's words"
        );
        let printed = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"https://github.com/acme/api/pull/7"}]}}"#;
        assert!(read_line(printed).1.iter().all(|i| !i.said), "a tool's output is not said");
    }

    #[test]
    fn a_pull_request_the_session_opened_is_marked_created() {
        let created = r#"{"type":"user","toolUseResult":{"stdout":"https://github.com/acme/api/pull/12\n","gitOperation":{"pr":{"number":12,"url":"https://github.com/acme/api/pull/12","action":"created"}}}}"#;
        let (found, info) = read_line(created);
        assert_eq!(found, ["https://github.com/acme/api/pull/12"]);
        assert_eq!(info.len(), 1);
        assert!(info[0].created && info[0].url == "https://github.com/acme/api/pull/12");
        let ready = created.replace("\"created\"", "\"ready\"");
        assert!(
            read_line(&ready).1.iter().all(|i| !i.created),
            "marking it ready is not opening it"
        );
        let mut list = info.clone();
        merge(
            &mut list,
            LinkInfo { url: info[0].url.clone(), title: Some("x".into()), ..LinkInfo::default() },
        );
        assert!(list[0].created, "a later title keeps the mark");
    }

    #[test]
    fn read_from_starts_at_the_offset_and_says_where_it_stopped() {
        let path = scratch("from");
        let first = format!("{{\"a\":\"{PR}\"}}\n");
        std::fs::write(&path, format!("{first}{PUBLISHED}\n")).unwrap();
        let all = read_from(&path, 0, &[]).unwrap();
        assert_eq!(all.found.len(), 2);
        assert_eq!(all.info.len(), 1);
        let rest = read_from(&path, first.len() as u64, &[]).unwrap();
        assert_eq!(rest.found, ["https://claude.ai/artifact/K6YXDWMR6P"]);
        assert_eq!(rest.read, all.read);
        assert_eq!(read_from(&path, 1 << 40, &[]).unwrap(), all, "a shorter file starts over");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A `Write` of a Markdown file, as a transcript line holds it.
    const WROTE_MD: &str = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Write","input":{"file_path":"C:\\code\\web\\docs\\plan.md","content":"Intro\n# Delivery plan\n\nText"}}]}}"#;

    #[test]
    fn a_written_markdown_or_html_file_is_a_document_named_by_its_heading() {
        let (found, info) = read_line(WROTE_MD);
        assert!(found.is_empty(), "a file is not a link of the record");
        assert_eq!(info.len(), 1);
        assert_eq!(info[0].url, r"C:\code\web\docs\plan.md");
        assert_eq!(info[0].path.as_deref(), Some(r"C:\code\web\docs\plan.md"));
        assert_eq!(info[0].source, SOURCE_FILE);
        assert_eq!(info[0].title.as_deref(), Some("Delivery plan"));
        let html = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Write","input":{"file_path":"/home/k/out/report.html","content":"<html><head><title>Q3 report</title></head></html>"}}]}}"#;
        assert_eq!(read_line(html).1[0].title.as_deref(), Some("Q3 report"));
        let edit = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Edit","input":{"file_path":"/home/k/README.md","old_string":"a","new_string":"b"}}]}}"#;
        let edited = read_line(edit).1;
        assert_eq!(
            (edited[0].url.as_str(), edited[0].title.as_deref()),
            ("/home/k/README.md", None)
        );
        let code = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Write","input":{"file_path":"/home/k/main.rs","content":"fn main() {} // notes.md"}}]}}"#;
        assert!(read_line(code).1.is_empty(), "only Markdown and HTML files");
    }

    #[test]
    fn an_assistant_link_to_a_local_markdown_file_is_a_document_with_its_text() {
        let line = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Escribí [el plan](C:\\code\\web\\plan.md) y [otro](/tmp/notes.markdown)."}]}}"#;
        let (_, info) = read_line(line);
        let named: Vec<_> = info.iter().map(|i| (i.url.as_str(), i.title.as_deref())).collect();
        assert_eq!(
            named,
            [(r"C:\code\web\plan.md", Some("el plan")), ("/tmp/notes.markdown", Some("otro"))]
        );
    }

    #[test]
    fn documents_list_artifacts_then_files_newest_first_with_readable_names() {
        let links = vec![PR.to_string(), "https://claude.ai/artifact/k6yx".to_string()];
        let info = vec![
            LinkInfo {
                url: "https://claude.ai/artifact/k6yx".into(),
                title: Some("LaPotra palettes".into()),
                source: SOURCE_ARTIFACT.into(),
                ..LinkInfo::default()
            },
            LinkInfo {
                url: "/w/docs/old.md".into(),
                path: Some("/w/docs/old.md".into()),
                source: SOURCE_FILE.into(),
                ..LinkInfo::default()
            },
            LinkInfo {
                url: "/w/plan.md".into(),
                path: Some("/w/plan.md".into()),
                title: Some("Delivery plan".into()),
                source: SOURCE_FILE.into(),
                ..LinkInfo::default()
            },
        ];
        let docs = documents(&links, &info);
        let names: Vec<_> = docs.iter().map(|d| (d.name.as_str(), d.artifact)).collect();
        assert_eq!(
            names,
            [("LaPotra palettes", true), ("Delivery plan", false), ("old.md", false)]
        );
        assert_eq!(docs[1].file.as_deref(), Some("/w/plan.md"));
        assert_eq!(docs[2].place, "/w/docs");
        assert_eq!(docs[0].place, "claude.ai");
    }

    #[test]
    fn markdown_bold_after_a_link_is_not_part_of_it() {
        let text = "Publiqué **https://claude.ai/artifact/Co93knxu7WtHVdgXnZezta**, revisalo.";
        assert_eq!(extract(text), ["https://claude.ai/artifact/Co93knxu7WtHVdgXnZezta"]);
        let stored = parse("https://claude.ai/artifact/Co93knxu7WtHVdgXnZezta**").unwrap();
        assert_eq!(stored.canonical, "https://claude.ai/artifact/Co93knxu7WtHVdgXnZezta");
    }

    const GUIDE: &str = "https://claude.ai/artifact/PWYpHXJTufHU44BDvHySQV";

    /// The assistant line of a `publish_files` call, as Claude Code writes it.
    const PUBLISH_FILES: &str = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"toolu_01Files","name":"mcp__claude-artifacts__publish_files","input":{"title":"FS-935 cómo probarlo","icon":"play","files":[{"as":"index.html","path":"C:\\Users\\Alex Morgan\\scratchpad\\fs935-demo\\index.html"},{"as":"media/demo-en-vivo.mp4","path":"C:\\Users\\Alex Morgan\\scratchpad\\fs935-demo\\media\\demo-en-vivo.mp4"}]}}]}}"#;

    /// Its result: the server's JSON as the result's text.
    const FILES_RESULT: &str = r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_01Files","type":"tool_result","content":[{"type":"text","text":"{\"contract\":\"0.0.0\",\"icon\":\"Play\",\"own_file_count\":2,\"read\":\"owner\",\"slug\":\"b6493a08\",\"title\":\"FS-935 cómo probarlo\",\"url\":\"https://claude.ai/artifact/PWYpHXJTufHU44BDvHySQV\",\"version\":\"1796187771-0065\"}"},{"type":"text","text":"Once this session's watch on this artifact connects…"}]}]},"toolUseResult":[{"type":"text","text":"{\"url\":\"https://claude.ai/artifact/PWYpHXJTufHU44BDvHySQV\"}"}]}"#;

    fn transcript(name: &str, lines: &[&str]) -> std::path::PathBuf {
        let path = scratch(name);
        std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        path
    }

    #[test]
    fn a_publish_files_call_names_the_artifact_and_lists_every_file_even_across_reads() {
        // A message streamed in parts is written twice; its call waits once.
        let path = transcript("mcp-files", &[PUBLISH_FILES, PUBLISH_FILES]);
        let first = read_from(&path, 0, &[]).unwrap();
        assert_eq!(first.pending, [Pending { id: "toolu_01Files".into(), at: 0 }]);
        assert!(first.info.is_empty(), "no address yet");
        // The result comes on a later read: the call is joined from where it was.
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str(FILES_RESULT);
        text.push('\n');
        std::fs::write(&path, text).unwrap();
        let second = read_from(&path, first.read, &first.pending).unwrap();
        assert!(second.pending.is_empty());
        assert_eq!(second.found, [GUIDE]);
        let info = &second.info[0];
        assert_eq!(info.title.as_deref(), Some("FS-935 cómo probarlo"));
        assert_eq!(info.version.as_deref(), Some("1796187771-0065"));
        assert_eq!(info.served_at.as_deref(), Some("index.html"));
        assert!(info.path.as_deref().is_some_and(|p| p.ends_with("fs935-demo\\index.html")));
        let served: Vec<&str> = info.files.iter().map(|f| f.served.as_str()).collect();
        assert_eq!(served, ["index.html", "media/demo-en-vivo.mp4"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_page_published_whole_comes_back_to_be_written_as_its_copy() {
        let call = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_02Page","name":"mcp__claude-artifacts__publish_version","input":{"title":"Plan de entregas","content":"<!DOCTYPE html><title>Plan</title><p>Seis entregas.</p>"}}]}}"#;
        let result = r#"{"type":"user","message":{"content":[{"tool_use_id":"toolu_02Page","type":"tool_result","content":[{"type":"text","text":"{\"title\":\"Plan de entregas\",\"url\":\"https://claude.ai/artifact/RfgaoEdaUupYe7SRLhYEkQ\",\"version\":\"7-a\"}"}]}]}}"#;
        let path = transcript("mcp-page", &[call, result]);
        let scanned = read_from(&path, 0, &[]).unwrap();
        let url = "https://claude.ai/artifact/RfgaoEdaUupYe7SRLhYEkQ";
        assert_eq!(
            scanned.inline,
            [Inline {
                url: url.into(),
                version: Some("7-a".into()),
                html: "<!DOCTYPE html><title>Plan</title><p>Seis entregas.</p>".into(),
            }]
        );
        assert_eq!(scanned.info[0].title.as_deref(), Some("Plan de entregas"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn get_and_list_results_name_artifacts_other_sessions_published() {
        let got = r#"{"type":"user","message":{"content":[{"tool_use_id":"toolu_03","type":"tool_result","content":[{"type":"text","text":"{\"icon\":\"Checklist\",\"read\":\"public\",\"title\":\"Registro de tickets AVE\",\"url\":\"https://claude.ai/artifact/R5szojGP8fxiJz6w79VcEm\",\"version\":\"1796178393-8cdf\"}"}]}]}}"#;
        let (found, info) = read_line(got);
        assert_eq!(found, ["https://claude.ai/artifact/R5szojGP8fxiJz6w79VcEm"]);
        assert_eq!(info[0].title.as_deref(), Some("Registro de tickets AVE"));
        assert_eq!(info[0].source, SOURCE_ARTIFACT);
        let listed = r#"{"type":"user","message":{"content":[{"tool_use_id":"toolu_04","type":"tool_result","content":[{"type":"text","text":"[{\"title\":\"FS-728 reporte\",\"description\":\"Qué cambió en  el\\nreporte\",\"url\":\"https://claude.ai/artifact/JgqxKqWiBZdAQBEAMzZLbv\"},{\"title\":\"Whiteboard\",\"url\":\"https://claude.ai/artifact/WB1\",\"type\":{\"url\":\"https://claude.ai/artifact/WB1\"}}]"}]}]}}"#;
        let (found, info) = read_line(listed);
        assert_eq!(found, ["https://claude.ai/artifact/JgqxKqWiBZdAQBEAMzZLbv"], "no template");
        assert_eq!(info[0].description.as_deref(), Some("Qué cambió en el reporte"));
    }

    #[test]
    fn the_artifact_tool_result_still_gives_its_title_and_file() {
        let (_, info) = read_line(PUBLISHED);
        assert_eq!(info.len(), 1, "the result is not read twice");
        assert_eq!(info[0].title.as_deref(), Some("LaPotra palettes"));
        assert_eq!(info[0].path.as_deref(), Some("/home/k/code/canchas/docs/brand/palettes.html"));
    }

    #[test]
    fn placeholder_links_from_examples_are_not_links() {
        for placeholder in [
            "https://github.com/Example-Software-Ecosystem/web-backoffice/pull/0",
            "https://github.com/acme/web/issues/000",
            "https://globex.atlassian.net/browse/FS-000",
            "https://miempresa.atlassian.net/browse/JIRA-123",
            "https://your-domain.atlassian.net/browse/PROJ-42",
            "https://linear.app/x/issue/KEV-0",
            "FS-000",
        ] {
            assert_eq!(parse(placeholder), None, "{placeholder}");
        }
        let line = "Ejemplo: [JIRA-123](https://miempresa.atlassian.net/browse/JIRA-123) y #0 \
https://github.com/o/r/pull/0; real https://globex.atlassian.net/browse/FS-107";
        assert_eq!(extract(line), ["https://globex.atlassian.net/browse/FS-107"]);
        // Real links with zeros inside their number are kept.
        for real in [
            "https://github.com/o/r/pull/100",
            "https://github.com/o/r/pull/4021",
            "https://globex.atlassian.net/browse/FS-100",
            "https://globex.atlassian.net/browse/FS-1007",
            "https://acme.atlassian.net/browse/JIRA-123",
            "FS-107",
        ] {
            assert!(parse(real).is_some(), "{real}");
        }
    }

    #[test]
    fn an_artifact_address_cut_short_with_dots_is_not_kept() {
        let text = "Report page https://claude.ai/artifact/Jgqx...\r\n and the full one \
https://claude.ai/artifact/JgqxKqWiBZdAQBEAMzZLbv. Also https://claude.ai/artifact/Abc…";
        assert_eq!(extract(text), ["https://claude.ai/artifact/JgqxKqWiBZdAQBEAMzZLbv"]);
        assert_eq!(
            extract("PR https://github.com/o/r/pull/7..."),
            ["https://github.com/o/r/pull/7"]
        );
    }

    #[test]
    fn a_ticket_link_whose_text_starts_with_its_key_names_it_from_any_line() {
        let jira = "https://globex.atlassian.net/browse/FS-107";
        let instructions = format!(
            r#"{{"type":"user","message":{{"content":"Always give key, title and link, e.g. [FS-107 Frontend - Migrar validación de permisos]({jira}). Also [the board](https://globex.atlassian.net/browse/FS-731)."}}}}"#
        );
        let (found, info) = read_line(&instructions);
        assert_eq!(found.len(), 2);
        assert_eq!(info.len(), 1, "the board's link text is not its title");
        assert_eq!(
            describe(jira, &info).unwrap().name,
            "FS-107 · Frontend - Migrar validación de permisos"
        );
    }

    #[test]
    fn an_assistant_writing_a_key_before_its_title_names_the_ticket() {
        let jira = "https://globex.atlassian.net/browse/FS-731";
        let said = format!(
            r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"| FS-731 · Frontend - Cupones: TAB Pedidos | listo |\n- FS-730 · Backend - Cupones\nVer {jira}"}}]}}}}"#
        );
        let (_, info) = read_line(&said);
        assert_eq!(describe(jira, &info).unwrap().name, "FS-731 · Frontend - Cupones: TAB Pedidos");
        assert_eq!(
            describe("https://globex.atlassian.net/browse/FS-730", &info).unwrap().name,
            "FS-730 · Backend - Cupones"
        );
        // A title under the URL itself wins over one under the bare key.
        let mut info = info;
        info.push(LinkInfo {
            url: jira.into(),
            title: Some("FS-731 · Cupones en pedidos".into()),
            source: SOURCE_MARKDOWN.into(),
            ..LinkInfo::default()
        });
        assert_eq!(describe(jira, &info).unwrap().name, "FS-731 · Cupones en pedidos");
    }

    #[test]
    fn the_pages_own_title_names_an_artifact_only_while_nothing_else_does() {
        let url = GUIDE.to_string();
        let page = |title: &str| LinkInfo {
            url: url.clone(),
            title: Some(title.into()),
            source: SOURCE_PAGE.into(),
            ..LinkInfo::default()
        };
        let mut list = vec![LinkInfo { url: url.clone(), ..LinkInfo::default() }];
        assert!(merge(&mut list, page("FS-935 demo")));
        assert_eq!(list[0].title.as_deref(), Some("FS-935 demo"));
        let markdown = LinkInfo {
            url: url.clone(),
            title: Some("guía con video".into()),
            source: SOURCE_MARKDOWN.into(),
            ..LinkInfo::default()
        };
        assert!(merge(&mut list, markdown));
        assert!(!merge(&mut list, page("otra")), "the page does not rename it back");
        let published = LinkInfo {
            url: url.clone(),
            title: Some("FS-935 cómo probarlo".into()),
            source: SOURCE_ARTIFACT.into(),
            description: Some("Cómo probar el sync al ERP".into()),
            ..LinkInfo::default()
        };
        assert!(merge(&mut list, published));
        assert_eq!(list[0].title.as_deref(), Some("FS-935 cómo probarlo"), "newest explicit");
        let docs = documents(std::slice::from_ref(&url), &list);
        assert_eq!(docs[0].about.as_deref(), Some("Cómo probar el sync al ERP"));
    }

    #[test]
    fn a_republish_keeps_the_files_it_did_not_list() {
        let file =
            |served: &str, path: &str| ServedFile { served: served.into(), path: path.into() };
        let first = LinkInfo {
            url: GUIDE.into(),
            source: SOURCE_ARTIFACT.into(),
            path: Some("/s/index.html".into()),
            version: Some("1".into()),
            files: vec![file("index.html", "/s/index.html"), file("media/a.mp4", "/s/a.mp4")],
            ..LinkInfo::default()
        };
        let mut list = vec![first];
        let again = LinkInfo {
            version: Some("2".into()),
            path: Some("/t/index.html".into()),
            files: vec![file("index.html", "/t/index.html")],
            ..list[0].clone()
        };
        assert!(merge(&mut list, again));
        let files: Vec<_> =
            list[0].files.iter().map(|f| (f.served.as_str(), f.path.as_str())).collect();
        assert_eq!(files, [("media/a.mp4", "/s/a.mp4"), ("index.html", "/t/index.html")]);
    }

    #[test]
    fn a_publish_says_when_it_happened_and_a_republish_when_it_was_updated() {
        let at = |t: &str| {
            PUBLISHED.replacen(
                "{\"type\":\"user\"",
                &format!("{{\"timestamp\":\"{t}\",\"type\":\"user\""),
                1,
            )
        };
        let (_, first) = read_line(&at("2026-12-01T20:05:09.123Z"));
        assert_eq!(first[0].published.as_deref(), Some("2026-12-01T20:05:09.123Z"));
        assert_eq!(first[0].updated.as_deref(), Some("2026-12-01T20:05:09.123Z"));
        let mut list = first;
        let (_, again) = read_line(&at("2026-12-02T09:00:00Z").replace("1795240315-4ac8", "2-b"));
        assert!(merge(&mut list, again.into_iter().next().unwrap()));
        assert_eq!(list[0].published.as_deref(), Some("2026-12-01T20:05:09.123Z"), "the first");
        assert_eq!(list[0].updated.as_deref(), Some("2026-12-02T09:00:00Z"), "the newest");
        // A claude-artifacts publish, joined to its call, takes the result's time.
        let call = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_05","name":"mcp__claude-artifacts__publish_version","input":{"title":"Plan"}}]}}"#;
        let result = r#"{"timestamp":"2026-12-01T10:00:00Z","type":"user","message":{"content":[{"tool_use_id":"toolu_05","type":"tool_result","content":[{"type":"text","text":"{\"title\":\"Plan\",\"url\":\"https://claude.ai/artifact/RfgaoEdaUupYe7SRLhYEkQ\",\"version\":\"7-a\"}"}]}]}}"#;
        let path = transcript("mcp-time", &[call, result]);
        let scanned = read_from(&path, 0, &[]).unwrap();
        assert_eq!(scanned.info[0].published.as_deref(), Some("2026-12-01T10:00:00Z"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        // A listing names an artifact but did not publish it: no time.
        let listed = r#"{"timestamp":"2026-12-01T10:00:00Z","type":"user","message":{"content":[{"tool_use_id":"toolu_06","type":"tool_result","content":[{"type":"text","text":"[{\"title\":\"Otro\",\"url\":\"https://claude.ai/artifact/JgqxKqWiBZdAQBEAMzZLbv\"}]"}]}]}}"#;
        assert_eq!(read_line(listed).1[0].published, None);
    }

    #[test]
    fn a_title_from_gh_or_a_ticket_tool_is_not_replaced_by_link_text() {
        let gh = LinkInfo {
            url: PR.into(),
            title: Some("Fix the order total".into()),
            source: SOURCE_GH.into(),
            state: Some("open".into()),
            ..LinkInfo::default()
        };
        let mut list = vec![gh];
        let markdown = LinkInfo {
            url: PR.into(),
            title: Some("el PR del total".into()),
            source: SOURCE_MARKDOWN.into(),
            ..LinkInfo::default()
        };
        assert!(!merge(&mut list, markdown.clone()), "gh is the pull request's own title");
        assert_eq!(list[0].title.as_deref(), Some("Fix the order total"));
        let merged = LinkInfo { state: Some("merged".into()), checks: None, ..list[0].clone() };
        let checked = LinkInfo {
            checks: Some(crate::pr::Checks { passing: 3, ..Default::default() }),
            ..list[0].clone()
        };
        assert!(merge(&mut list, checked));
        assert!(merge(&mut list, merged), "a newer answer from gh replaces state and checks");
        assert_eq!((list[0].state.as_deref(), list[0].checks.is_none()), (Some("merged"), true));
        // Link text still names a pull request gh has not answered for.
        let mut fresh = vec![markdown];
        assert!(merge(&mut fresh, list[0].clone()), "gh replaces link text");
        assert_eq!(fresh[0].title.as_deref(), Some("Fix the order total"));
        let ticket = LinkInfo {
            url: "FS-728".into(),
            title: Some("Backend - Solicitudes".into()),
            source: SOURCE_TICKET.into(),
            state: Some("En curso".into()),
            ..LinkInfo::default()
        };
        let mut tickets = vec![ticket];
        let written = LinkInfo {
            url: "FS-728".into(),
            title: Some("las solicitudes".into()),
            source: SOURCE_MARKDOWN.into(),
            ..LinkInfo::default()
        };
        assert!(!merge(&mut tickets, written));
        assert_eq!(tickets[0].state.as_deref(), Some("En curso"));
    }

    #[test]
    fn a_jira_result_in_the_transcript_names_the_ticket_and_its_status() {
        let line = r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_07","type":"tool_result","content":"{\"issues\":{\"nodes\":[{\"key\":\"FS-728\",\"fields\":{\"summary\":\"Backend - Solicitudes de contacto\",\"status\":{\"name\":\"EN PRUEBAS\"}}}]}}"}]}}"#;
        let (_, info) = read_line(line);
        assert_eq!(info.len(), 1);
        assert_eq!(info[0].url, "FS-728");
        assert_eq!(info[0].state.as_deref(), Some("EN PRUEBAS"));
        let jira = describe("https://acme.atlassian.net/browse/FS-728", &info).unwrap();
        assert_eq!(jira.name, "FS-728 · Backend - Solicitudes de contacto");
        assert_eq!(jira.details, ["En pruebas", "acme.atlassian.net"]);
    }

    #[test]
    fn a_pull_request_issue_and_artifact_say_their_state_or_kind_under_their_name() {
        let info = vec![
            LinkInfo {
                url: PR.into(),
                title: Some("Fix the order total".into()),
                source: SOURCE_GH.into(),
                state: Some("merged".into()),
                checks: Some(crate::pr::Checks {
                    passing: 4,
                    failing: 1,
                    failed: vec!["e2e".into()],
                    ..Default::default()
                }),
                ..LinkInfo::default()
            },
            LinkInfo {
                url: "https://claude.ai/artifact/K6YXDWMR6P".into(),
                title: Some("LaPotra palettes".into()),
                source: SOURCE_ARTIFACT.into(),
                path: Some("/t/palettes.html".into()),
                description: Some("Seis paletas".into()),
                ..LinkInfo::default()
            },
        ];
        let pr = describe(PR, &info).unwrap();
        assert_eq!(pr.name, "#4021 · Fix the order total");
        assert_eq!(
            pr.details,
            ["integrado", "1 check falla", "Example-Software-Ecosystem/web-backoffice"]
        );
        assert_eq!(pr.failed, ["e2e"]);
        assert_eq!(pr.place, "Example-Software-Ecosystem/web-backoffice", "where it lives");
        let artifact = describe("https://claude.ai/artifact/K6YXDWMR6P", &info).unwrap();
        assert_eq!(artifact.details, ["Página HTML", "Seis paletas"]);
        let bare = describe("https://github.com/acme/web/pull/7", &[]).unwrap();
        assert_eq!(bare.details, ["acme/web"], "nothing known: where it lives");
    }

    #[test]
    fn documents_say_their_kind_file_name_and_when_and_not_their_title_twice() {
        let url = "https://claude.ai/artifact/k6yx".to_string();
        let info = vec![
            LinkInfo {
                url: url.clone(),
                title: Some("LaPotra palettes".into()),
                source: SOURCE_ARTIFACT.into(),
                path: Some("/t/palettes.html".into()),
                description: Some("LaPotra palettes".into()),
                published: Some("2026-12-01T20:05:00Z".into()),
                updated: Some("2026-12-02T09:00:00Z".into()),
                ..LinkInfo::default()
            },
            LinkInfo {
                url: "/w/docs/plan.md".into(),
                path: Some("/w/docs/plan.md".into()),
                title: Some("Delivery plan".into()),
                description: Some("First step.".into()),
                source: SOURCE_FILE.into(),
                ..LinkInfo::default()
            },
        ];
        let docs = documents(std::slice::from_ref(&url), &info);
        assert_eq!(docs[0].kind, "Página HTML");
        assert_eq!(docs[0].about, None, "a description that repeats the title says nothing");
        assert_eq!(docs[0].published.as_deref(), Some("2026-12-01T20:05:00Z"));
        assert_eq!(docs[0].updated.as_deref(), Some("2026-12-02T09:00:00Z"));
        assert_eq!(docs[1].file_name.as_deref(), Some("plan.md"));
        assert_eq!(docs[1].kind, "Markdown");
        assert_eq!(docs[1].about.as_deref(), Some("First step."));
    }

    #[test]
    fn a_document_written_again_is_read_again_for_its_summary() {
        let doc = |description: Option<&str>| LinkInfo {
            url: "/w/plan.md".into(),
            path: Some("/w/plan.md".into()),
            title: Some("Delivery plan".into()),
            description: description.map(str::to_string),
            source: SOURCE_FILE.into(),
            ..LinkInfo::default()
        };
        let mut list = vec![doc(Some("First step."))];
        assert!(merge(&mut list, doc(None)));
        assert_eq!(list[0].description, None, "hangard reads the file again");
        assert_eq!(list[0].title.as_deref(), Some("Delivery plan"));
    }
}
