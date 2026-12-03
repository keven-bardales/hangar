//! The titles hangard collects for each session's links, and its copies of artifact files.
//!
//! Kept in `links.json` in the state folder, apart from `config.json`, so a window built before
//! titles existed, which saves a session's [`crate::config::LinkRecord`] whole, cannot erase
//! them. The copies live in `artifacts/<artifact id>/<version>/`, so an artifact still opens
//! after its scratchpad was cleaned.

use crate::session_links::{self, Kind, LinkInfo, Pending, Scanned};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The largest file the Artifact tool publishes, and so the largest copy kept.
pub const COPY_LIMIT: u64 = 16 * 1024 * 1024;

/// The file name of the store inside the state folder.
pub const STORE_FILE: &str = "links.json";

/// What a scan collects. A store entry read by an older scan is read again from the start, so
/// what the newer one collects reaches every session. Version 2: Markdown and HTML documents;
/// 3: the claude-artifacts server's calls, their files and descriptions, ticket titles; 4: when
/// each artifact was published, tickets' status from Jira and Linear results.
pub const SCAN: u32 = 4;

/// The most a multi-file artifact's copy takes, all its files together.
pub const COPY_TOTAL_LIMIT: u64 = 4 * COPY_LIMIT;

/// What hangard read of one session's transcript for titles.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionLinks {
    /// The Claude session id `read` counts in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Bytes of that transcript already read.
    #[serde(default)]
    pub read: u64,
    /// The [`SCAN`] that read it; 0 for a store written before documents were collected.
    #[serde(default)]
    pub scan: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub info: Vec<LinkInfo>,
    /// Publish calls read whose result was not written yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<Pending>,
}

/// Every session's [`SessionLinks`], by Hangar session id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub sessions: BTreeMap<String, SessionLinks>,
}

impl Store {
    /// The store at `path`; a missing or unreadable file is an empty store, so a bad file
    /// costs titles, never the daemon.
    pub fn load(path: &Path) -> Store {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Writes the store through a temporary file, so a crash leaves the old one whole.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let body = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, body)?;
        std::fs::rename(&temp, path)
    }

    /// Where the next read of `id`'s transcript starts: 0 for a new conversation.
    pub fn read_from(&self, id: &str, claude: &str) -> u64 {
        self.sessions
            .get(id)
            .filter(|s| s.session.as_deref() == Some(claude) && s.scan >= SCAN)
            .map_or(0, |s| s.read)
    }

    /// Folds what a read of `id`'s transcript found into the store. Titles of an earlier
    /// conversation of the same session are kept. Returns whether anything changed.
    pub fn apply(&mut self, id: &str, claude: &str, scanned: Scanned) -> bool {
        let entry = self.sessions.entry(id.to_string()).or_default();
        let before = entry.clone();
        entry.session = Some(claude.to_string());
        entry.read = scanned.read;
        entry.scan = SCAN;
        entry.pending = scanned.pending;
        for info in scanned.info {
            session_links::merge(&mut entry.info, info);
        }
        *entry != before
    }

    /// The publish calls the last read of `id`'s transcript left waiting for their result.
    pub fn pending(&self, id: &str, claude: &str) -> &[Pending] {
        self.sessions
            .get(id)
            .filter(|s| s.session.as_deref() == Some(claude) && s.scan >= SCAN)
            .map_or(&[], |s| s.pending.as_slice())
    }

    /// The titles of `id`'s links.
    pub fn info(&self, id: &str) -> &[LinkInfo] {
        self.sessions.get(id).map_or(&[], |s| s.info.as_slice())
    }

    /// `id`'s titles, completed with what other sessions know of the same artifacts: one
    /// session mentions a page another published, by its bare address. An artifact of `links`
    /// that `id` knows nothing of is added whole; one it knows lacks only what `id` lacks.
    pub fn shared(&self, id: &str, links: &[String]) -> Vec<LinkInfo> {
        let mut out = self.info(id).to_vec();
        let others = || {
            self.sessions
                .iter()
                .filter(move |(other, _)| other.as_str() != id)
                .flat_map(|(_, s)| s.info.iter())
        };
        // The richest entry: one with a copy, then one with a title.
        let best = |url: &str| {
            let mut found: Vec<&LinkInfo> = others().filter(|i| i.url == url).collect();
            found.sort_by_key(|i| (i.copy.is_none(), i.title.is_none()));
            found.first().map(|i| (*i).clone())
        };
        for info in out.iter_mut() {
            let artifact =
                session_links::parse(&info.url).is_some_and(|l| l.kind == Kind::Artifact);
            if !artifact || (info.title.is_some() && info.copy.is_some()) {
                continue;
            }
            let Some(other) = best(&info.url) else { continue };
            if info.title.is_none() && other.title.is_some() {
                info.title = other.title.clone();
                info.source = other.source.clone();
            }
            if info.description.is_none() {
                info.description = other.description.clone();
            }
            if info.published.is_none() {
                info.published = other.published.clone();
                info.updated = other.updated.clone();
            }
            if info.copy.is_none() && info.path.is_none() {
                info.path = other.path;
                info.version = other.version;
                info.served_at = other.served_at;
                info.typed = other.typed;
                info.copy = other.copy;
                info.files = other.files;
            }
        }
        for link in links {
            let Some(parsed) = session_links::parse(link).filter(|l| l.kind == Kind::Artifact)
            else {
                continue;
            };
            if out.iter().any(|i| i.url == parsed.canonical) {
                continue;
            }
            if let Some(other) = best(&parsed.canonical) {
                out.push(other);
            }
        }
        out
    }

    /// Forgets the sessions that are gone.
    pub fn retain(&mut self, alive: impl Fn(&str) -> bool) {
        self.sessions.retain(|id, _| alive(id));
    }
}

/// The folder of one version of an artifact's copy.
pub fn copy_dir(state: &Path, info: &LinkInfo) -> Option<PathBuf> {
    let link = session_links::parse(&info.url).filter(|l| l.kind == Kind::Artifact)?;
    let version = info.version.as_deref().unwrap_or("0");
    Some(state.join("artifacts").join(safe(&link.identity)).join(safe(version)))
}

/// Keeps a name to one path segment.
fn safe(part: &str) -> String {
    let cleaned: String = part
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if cleaned.is_empty() { "_".into() } else { cleaned }
}

/// The copy's file path relative to its folder: `served_at` when the artifact has several
/// files, so their relative references resolve, else the file's own name.
fn relative(info: &LinkInfo) -> Option<PathBuf> {
    if let Some(served) = info.served_at.as_deref().and_then(clean) {
        return Some(served);
    }
    clean(info.path.as_deref()?.rsplit(['/', '\\']).next()?)
}

/// Folders that hold keys or credentials: nothing inside one is copied.
const SECRET_FOLDERS: [&str; 5] = [".ssh", ".gnupg", ".aws", ".kube", ".docker"];

/// Credential files of common tools, by name, beyond what [`crate::phone::is_secret`] knows.
const SECRET_FILES: [&str; 3] = [".git-credentials", ".pypirc", ".credentials.json"];

/// Whether the file at `path` must not be copied: a key or credentials file by its name, or
/// anything in a folder of keys, compared without case, for the path as written and for the
/// file it resolves to, so a link to a key is refused too. The path comes from the agent's
/// transcript, which may name any file on the machine, and the copy is opened in a webview
/// with network access.
fn secret(path: &Path) -> bool {
    let named = |path: &Path| {
        let parts: Vec<String> = path
            .components()
            .map(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();
        let gh = parts.windows(2).any(|pair| pair[0] == ".config" && pair[1] == "gh");
        gh || parts.iter().any(|name| {
            crate::phone::is_secret(name)
                || SECRET_FOLDERS.contains(&name.as_str())
                || SECRET_FILES.contains(&name.as_str())
        })
    };
    named(path) || std::fs::canonicalize(path).is_ok_and(|real| named(&real))
}

/// Copies the artifact file `info` names into `state`, once per version, and sets
/// `info.copy`. A multi-file artifact copies every listed file at its served path, so the
/// page finds its pictures, styles and scripts; one too large is left out. A copy already
/// there is reused. Then the copy names and describes the artifact when nothing else did.
/// Returns whether `info` changed. A page that is gone, too large or unreadable leaves
/// `info` without a copy.
pub fn keep_copy(state: &Path, info: &mut LinkInfo) -> bool {
    let Some(dir) = copy_dir(state, info) else { return false };
    let existing = info.copy.clone().filter(|c| Path::new(c).is_file()).map(PathBuf::from);
    let made = existing.is_none();
    let target = match existing {
        Some(copy) => copy,
        None => {
            let (Some(rel), Some(source)) = (relative(info), &info.path) else { return false };
            let target = dir.join(rel);
            if !target.is_file() && !copy_file(Path::new(source), &target) {
                return false;
            }
            target
        }
    };
    let mut total = std::fs::metadata(&target).map_or(0, |m| m.len());
    let mut added = false;
    for file in &info.files {
        let Some(served) = clean(&file.served) else { continue };
        let to = dir.join(served);
        if to == target || to.is_file() {
            continue;
        }
        let size = std::fs::metadata(&file.path).map_or(u64::MAX, |m| m.len());
        if size > COPY_LIMIT || total.saturating_add(size) > COPY_TOTAL_LIMIT {
            continue;
        }
        if copy_file(Path::new(&file.path), &to) {
            total += size;
            added = true;
        }
    }
    info.copy = Some(target.to_string_lossy().into_owned());
    let read = read_page(&target, info);
    made || added || read
}

/// Copies `source` to `target`, making its folder; a file over [`COPY_LIMIT`] is not copied.
fn copy_file(source: &Path, target: &Path) -> bool {
    if secret(source) {
        return false;
    }
    let Ok(meta) = std::fs::metadata(source) else { return false };
    if !meta.is_file() || meta.len() > COPY_LIMIT {
        return false;
    }
    target
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::copy(source, target))
        .is_ok()
}

/// A served path as a relative path that stays inside the copy's folder.
fn clean(served: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = served
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains(':'))
        .collect();
    (!parts.is_empty()).then(|| parts.iter().collect())
}

/// Writes a page published whole (`publish_version`'s `content`) as the copy of `info`'s
/// version, and sets `info.copy` as [`keep_copy`] does. Returns whether `info` changed.
pub fn write_copy(state: &Path, info: &mut LinkInfo, html: &str) -> bool {
    if info.copy.as_deref().is_some_and(|c| Path::new(c).is_file())
        || html.len() as u64 > COPY_LIMIT
    {
        return false;
    }
    let Some(dir) = copy_dir(state, info) else { return false };
    let name = info.served_at.as_deref().and_then(clean).unwrap_or_else(|| "index.html".into());
    let target = dir.join(name);
    let written = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&target, html));
    if written.is_err() {
        return false;
    }
    info.copy = Some(target.to_string_lossy().into_owned());
    read_page(&target, info);
    true
}

/// How much of a copy is read for its title and description.
const PAGE_HEAD: usize = 256 * 1024;

/// Names `info` with the page's `<title>` when nothing else named it, and describes it when
/// nothing did, from the HTML page at `copy`. Returns whether `info` changed.
fn read_page(copy: &Path, info: &mut LinkInfo) -> bool {
    let wants_title = info.title.is_none();
    if (!wants_title && info.description.is_some()) || format_of(copy) != Format::Html {
        return false;
    }
    let Ok(bytes) = std::fs::read(copy) else { return false };
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(PAGE_HEAD)]).into_owned();
    if wants_title && let Some(title) = page_title(&head) {
        info.title = Some(title);
        info.source = session_links::SOURCE_PAGE.into();
    }
    if info.description.is_none() {
        // Empty marks a page read that says nothing, so it is not read again.
        info.description = Some(page_about(&head).unwrap_or_default());
    }
    true
}

/// The text of an HTML page's `<title>`.
pub fn page_title(html: &str) -> Option<String> {
    let inner = element(html, "title")?;
    let title = session_links::cut(&plain(&inner), 120);
    (!title.is_empty()).then_some(title)
}

/// What an HTML page is about, in one line: its `<meta name="description">`, else its first
/// heading or paragraph with text.
pub fn page_about(html: &str) -> Option<String> {
    page_about_besides(html, None)
}

/// [`page_about`] skipping a heading or paragraph that only repeats `title`, so a row under
/// the title says something more.
pub fn page_about_besides(html: &str, title: Option<&str>) -> Option<String> {
    let repeats = |text: &str| title.is_some_and(|t| t.trim().eq_ignore_ascii_case(text));
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("<meta") {
        let start = from + at;
        let end = lower[start..].find('>').map_or(lower.len(), |e| start + e);
        from = end;
        let tag = &html[start..end];
        let tag_lower = &lower[start..end];
        let described =
            tag_lower.contains("name=\"description\"") || tag_lower.contains("name='description'");
        if described && let Some(content) = attribute(tag, "content") {
            let about = session_links::one_line(&decode(&content));
            if !about.is_empty() {
                return Some(about);
            }
        }
    }
    let body = lower.find("<body").map_or(html, |b| &html[b..]);
    for name in ["h1", "h2", "p"] {
        let mut rest = body;
        while let Some(inner) = element(rest, name) {
            let text = session_links::one_line(&plain(&inner));
            if text.chars().count() >= 3 && !repeats(&text) {
                return Some(text);
            }
            let skip = rest.to_ascii_lowercase().find(&format!("</{name}>"));
            let Some(skip) = skip else { break };
            rest = &rest[skip + name.len() + 3..];
        }
    }
    None
}

/// The inner HTML of the first `<name …>…</name>` of `html`.
fn element(html: &str, name: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    loop {
        let at = from + lower[from..].find(&format!("<{name}"))?;
        let after = lower.as_bytes().get(at + name.len() + 1).copied();
        from = at + name.len() + 1;
        // `<p` must not match `<path` or `<pre`.
        if !matches!(after, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/')) {
            continue;
        }
        let open = at + lower[at..].find('>')? + 1;
        let close = open + lower[open..].find(&format!("</{name}"))?;
        return Some(html[open..close].to_string());
    }
}

/// The value of `name="…"` in an HTML tag.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find(&format!("{name}="))? + name.len() + 1;
    let quote = tag[at..].chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let rest = &tag[at + 1..];
    Some(rest[..rest.find(quote)?].to_string())
}

/// HTML as plain text: tags dropped, the common entities decoded, white space made single.
fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode(&out).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&middot;", "·")
        .replace("&amp;", "&")
}

/// The file to show for an artifact: hangard's copy, else the original when it is still there.
pub fn local_file(info: &LinkInfo) -> Option<PathBuf> {
    [info.copy.as_deref(), info.path.as_deref()]
        .into_iter()
        .flatten()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

/// What a file is shown as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Html,
    Markdown,
    /// Anything else: only its source.
    Other,
}

/// The format of the file at `path`, by its extension.
pub fn format_of(path: &Path) -> Format {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("html" | "htm") => Format::Html,
        Some("md" | "markdown") => Format::Markdown,
        _ => Format::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hangar-artifacts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn artifact(path: &Path, version: &str) -> LinkInfo {
        LinkInfo {
            url: "https://claude.ai/artifact/K6YX".into(),
            title: Some("Paletas".into()),
            source: session_links::SOURCE_ARTIFACT.into(),
            path: Some(path.to_string_lossy().into_owned()),
            version: Some(version.into()),
            ..LinkInfo::default()
        }
    }

    #[test]
    fn a_copy_outlives_the_original_and_a_new_version_gets_its_own() {
        let dir = scratch("copy");
        let source = dir.join("scratch").join("palettes.html");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, "<h1>v1</h1>").unwrap();
        let state = dir.join("state");
        let mut info = artifact(&source, "1-a");
        assert!(keep_copy(&state, &mut info));
        let copy = PathBuf::from(info.copy.clone().unwrap());
        assert!(copy.starts_with(state.join("artifacts").join("k6yx").join("1-a")));
        assert!(!keep_copy(&state, &mut info), "the copy is made once");
        std::fs::remove_file(&source).unwrap();
        assert_eq!(local_file(&info), Some(copy.clone()));
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "<h1>v1</h1>");

        std::fs::write(&source, "<h1>v2</h1>").unwrap();
        let mut next = artifact(&source, "2-b");
        assert!(keep_copy(&state, &mut next));
        assert_ne!(next.copy, info.copy);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_multi_file_artifact_keeps_its_served_path_and_never_leaves_its_folder() {
        let dir = scratch("served");
        let source = dir.join("Main.dc.html");
        std::fs::write(&source, "x").unwrap();
        let mut info = artifact(&source, "1");
        info.served_at = Some("project/../../Main.dc.html".into());
        assert!(keep_copy(&dir.join("state"), &mut info));
        let copy = PathBuf::from(info.copy.unwrap());
        assert!(copy.ends_with(Path::new("1").join("project").join("Main.dc.html")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_served_path_with_a_drive_stays_in_the_copy_folder() {
        let dir = scratch("drive");
        let source = dir.join("Main.html");
        std::fs::write(&source, "x").unwrap();
        let state = dir.join("state");
        let mut info = artifact(&source, "1");
        info.served_at = Some(r"Z:\elsewhere\Main.html".into());
        assert!(keep_copy(&state, &mut info), "the copy is made inside its folder");
        let copy = PathBuf::from(info.copy.unwrap());
        assert!(copy.starts_with(copy_dir(&state, &artifact(&source, "1")).unwrap()), "{copy:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_secret_named_by_a_transcript_is_never_copied() {
        let dir = scratch("secret");
        let ssh = dir.join(".ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        std::fs::write(ssh.join("id_rsa"), "key").unwrap();
        std::fs::write(ssh.join("config.html"), "<p>x</p>").unwrap();
        std::fs::write(dir.join(".env"), "TOKEN=1").unwrap();
        std::fs::write(dir.join("index.html"), "<p>x</p>").unwrap();
        let state = dir.join("state");

        let mut key = artifact(&ssh.join("id_rsa"), "1");
        assert!(!keep_copy(&state, &mut key), "a key by its name");
        assert_eq!(key.copy, None);
        let mut inside = artifact(&ssh.join("config.html"), "2");
        assert!(!keep_copy(&state, &mut inside), "anything in a key folder");

        let mut page = artifact(&dir.join("index.html"), "3");
        page.files = vec![session_links::ServedFile {
            served: "env.txt".into(),
            path: dir.join(".env").to_string_lossy().into_owned(),
        }];
        assert!(keep_copy(&state, &mut page));
        let folder = PathBuf::from(page.copy.unwrap()).parent().unwrap().to_path_buf();
        assert!(!folder.join("env.txt").exists(), "a listed secret is left out");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn credentials_of_common_tools_are_never_copied_whatever_their_case() {
        let dir = scratch("credentials");
        let secrets = [
            ".claude/.credentials.json",
            ".kube/config",
            ".docker/config.json",
            ".git-credentials",
            ".config/gh/hosts.yml",
            ".netrc",
            ".npmrc",
            ".pypirc",
            ".SSH/notes.html",
            ".Aws/page.html",
        ];
        for (n, secret) in secrets.iter().enumerate() {
            let file = dir.join(secret);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "secret").unwrap();
            let mut info = artifact(&file, &n.to_string());
            assert!(!keep_copy(&dir.join("state"), &mut info), "{secret} was copied");
        }
        let fine = dir.join(".config").join("page.html");
        std::fs::write(&fine, "<p>x</p>").unwrap();
        assert!(keep_copy(&dir.join("state"), &mut artifact(&fine, "ok")), "a plain page");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_link_to_a_secret_is_refused_like_the_secret() {
        let dir = scratch("link");
        std::fs::create_dir_all(dir.join(".ssh")).unwrap();
        let key = dir.join(".ssh").join("id_rsa");
        std::fs::write(&key, "key").unwrap();
        let link = dir.join("page.html");
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&key, &link);
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&key, &link);
        if made.is_err() {
            eprintln!("skipped: this account cannot create symbolic links");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let mut info = artifact(&link, "1");
        assert!(!keep_copy(&dir.join("state"), &mut info), "the link's target is a key");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_or_huge_file_has_no_copy() {
        let dir = scratch("missing");
        let mut gone = artifact(&dir.join("nope.html"), "1");
        assert!(!keep_copy(&dir, &mut gone));
        assert_eq!(gone.copy, None);
        assert_eq!(local_file(&gone), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_store_survives_a_round_trip_and_a_bad_file_is_empty() {
        let dir = scratch("store");
        let path = dir.join(STORE_FILE);
        let mut store = Store::default();
        let scanned = Scanned {
            info: vec![artifact(Path::new("/p/a.html"), "1")],
            read: 99,
            ..Scanned::default()
        };
        assert!(store.apply("s1", "c1", scanned.clone()));
        assert!(!store.apply("s1", "c1", scanned));
        assert_eq!(store.read_from("s1", "c1"), 99);
        assert_eq!(store.read_from("s1", "another conversation"), 0);
        store.save(&path).unwrap();
        assert_eq!(Store::load(&path), store);
        assert_eq!(Store::load(&path).info("s1")[0].title.as_deref(), Some("Paletas"));
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Store::load(&path), Store::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_store_written_before_documents_were_collected_reads_its_transcripts_again() {
        let old = r#"{"sessions":{"s1":{"session":"c1","read":500}}}"#;
        let store: Store = serde_json::from_str(old).unwrap();
        assert_eq!(store.read_from("s1", "c1"), 0, "documents are in the part already read");
        let mut store = store;
        store.apply("s1", "c1", Scanned { read: 700, ..Scanned::default() });
        assert_eq!(store.read_from("s1", "c1"), 700);
    }

    #[test]
    fn a_multi_file_copy_keeps_its_pictures_and_videos_at_their_served_paths() {
        let dir = scratch("files");
        let source = dir.join("scratch");
        std::fs::create_dir_all(source.join("media")).unwrap();
        let page = r#"<html><head><title>FS-935 demo</title></head><body><video src="media/demo.mp4"></video><p>Cómo probar el sync al ERP.</p></body></html>"#;
        std::fs::write(source.join("index.html"), page).unwrap();
        std::fs::write(source.join("media").join("demo.mp4"), "mp4").unwrap();
        let state = dir.join("state");
        let mut info = artifact(&source.join("index.html"), "1796187771-0065");
        info.title = None;
        info.served_at = Some("index.html".into());
        info.files = vec![
            session_links::ServedFile {
                served: "index.html".into(),
                path: source.join("index.html").to_string_lossy().into_owned(),
            },
            session_links::ServedFile {
                served: "media/demo.mp4".into(),
                path: source.join("media").join("demo.mp4").to_string_lossy().into_owned(),
            },
            session_links::ServedFile {
                served: "../../escape.png".into(),
                path: source.join("media").join("demo.mp4").to_string_lossy().into_owned(),
            },
        ];
        assert!(keep_copy(&state, &mut info));
        let copy = PathBuf::from(info.copy.clone().unwrap());
        let folder = copy.parent().unwrap();
        assert_eq!(copy.file_name().unwrap(), "index.html");
        assert_eq!(std::fs::read_to_string(folder.join("media").join("demo.mp4")).unwrap(), "mp4");
        assert!(folder.join("escape.png").is_file(), "a served path never leaves its folder");
        assert!(!state.join("escape.png").exists());
        assert_eq!(info.title.as_deref(), Some("FS-935 demo"), "the page names it");
        assert_eq!(info.source, session_links::SOURCE_PAGE);
        assert_eq!(info.about(), Some("Cómo probar el sync al ERP."));
        assert!(!keep_copy(&state, &mut info), "nothing more to do");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_copy_made_before_files_were_listed_gets_them_on_the_next_pass() {
        let dir = scratch("later");
        let source = dir.join("index.html");
        std::fs::write(&source, "<title>x</title><p>Una guía.</p>").unwrap();
        std::fs::write(dir.join("a.png"), "png").unwrap();
        let state = dir.join("state");
        let mut info = artifact(&source, "1");
        assert!(keep_copy(&state, &mut info));
        info.files = vec![session_links::ServedFile {
            served: "img/a.png".into(),
            path: dir.join("a.png").to_string_lossy().into_owned(),
        }];
        assert!(keep_copy(&state, &mut info));
        let folder = PathBuf::from(info.copy.clone().unwrap()).parent().unwrap().to_path_buf();
        assert!(folder.join("img").join("a.png").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_page_published_whole_is_written_as_the_copy() {
        let dir = scratch("inline");
        let mut info = LinkInfo {
            url: "https://claude.ai/artifact/RfgaoEdaUupYe7SRLhYEkQ".into(),
            source: session_links::SOURCE_ARTIFACT.into(),
            title: Some("FS-904 plan".into()),
            version: Some("7-a".into()),
            ..LinkInfo::default()
        };
        let html =
            r#"<meta name="description" content="Seis entregas &amp; su orden"><h1>Plan</h1>"#;
        assert!(write_copy(&dir, &mut info, html));
        let copy = PathBuf::from(info.copy.clone().unwrap());
        assert!(copy.ends_with(Path::new("rfgaoedauupye7srlhyekq").join("7-a").join("index.html")));
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), html);
        assert_eq!(info.title.as_deref(), Some("FS-904 plan"), "the published title stays");
        assert_eq!(info.about(), Some("Seis entregas & su orden"));
        assert!(!write_copy(&dir, &mut info, html), "written once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_a_page_is_about_comes_from_its_description_heading_or_paragraph() {
        assert_eq!(
            page_about(r#"<meta content="Antes" name='description'><h1>Título</h1>"#).as_deref(),
            Some("Antes"),
            "in any order and quoting",
        );
        assert_eq!(
            page_about(r#"<meta name="description" content="Por meta"><h1>T</h1>"#).as_deref(),
            Some("Por meta")
        );
        let body = "<head><title>No</title></head><body><svg><path d='M0'/></svg>\
<h1> </h1><h1>Guía   del <b>demo</b></h1><p>Texto</p></body>";
        assert_eq!(page_about(body).as_deref(), Some("Guía del demo"));
        assert_eq!(
            page_about("<body><pre>x</pre><p>Primer párrafo.</p>").as_deref(),
            Some("Primer párrafo.")
        );
        assert_eq!(page_about("<body><div>nada</div></body>"), None);
        assert_eq!(
            page_title("<TITLE> FS-935 &middot; demo </TITLE>").as_deref(),
            Some("FS-935 · demo")
        );
    }

    #[test]
    fn another_sessions_title_and_copy_complete_an_artifact_named_only_by_its_address() {
        let mut store = Store::default();
        let published = LinkInfo {
            url: "https://claude.ai/artifact/RfgaoEdaUupYe7SRLhYEkQ".into(),
            title: Some("FS-904 plan".into()),
            source: session_links::SOURCE_ARTIFACT.into(),
            path: Some("/tmp/plan.html".into()),
            version: Some("1".into()),
            copy: Some("/state/artifacts/rfgao/1/plan.html".into()),
            ..LinkInfo::default()
        };
        store.apply(
            "publisher",
            "c1",
            Scanned { info: vec![published.clone()], ..Scanned::default() },
        );
        let bare = LinkInfo {
            url: "https://claude.ai/artifact/PWYpHXJTufHU44BDvHySQV".into(),
            title: Some("guía con video".into()),
            source: session_links::SOURCE_MARKDOWN.into(),
            ..LinkInfo::default()
        };
        let untitled = LinkInfo { url: published.url.clone(), ..LinkInfo::default() };
        store.apply(
            "reader",
            "c2",
            Scanned { info: vec![bare.clone(), untitled], ..Scanned::default() },
        );
        let links = vec![
            published.url.clone(),
            bare.url.clone(),
            "https://claude.ai/artifact/JzYxarKEtPWD5hDYdNso6F".into(),
        ];
        let shared = store.shared("reader", &links);
        assert_eq!(shared.len(), 2, "an artifact nobody knows stays without an entry");
        assert_eq!(shared[0], bare, "what this session knows is kept");
        assert_eq!(shared[1].title.as_deref(), Some("FS-904 plan"));
        assert_eq!(shared[1].copy, published.copy);
        assert_eq!(store.info("reader").len(), 2, "the store itself is not changed");
        // A session that knows nothing of an artifact of its links gets it whole.
        let other = store.shared("third", &links[..1]);
        assert_eq!(other, [published]);
    }

    #[test]
    fn publish_calls_waiting_for_their_result_are_kept_for_the_next_read() {
        let mut store = Store::default();
        let pending = vec![Pending { id: "toolu_01".into(), at: 42 }];
        store.apply(
            "s1",
            "c1",
            Scanned { read: 50, pending: pending.clone(), ..Scanned::default() },
        );
        assert_eq!(store.pending("s1", "c1"), pending);
        assert!(store.pending("s1", "another conversation").is_empty());
        let old = r#"{"sessions":{"s1":{"session":"c1","read":500,"scan":2}}}"#;
        let old: Store = serde_json::from_str(old).unwrap();
        assert_eq!(old.read_from("s1", "c1"), 0, "a store of scan 2 reads its transcript again");
    }

    #[test]
    fn formats_come_from_the_extension() {
        assert_eq!(format_of(Path::new("a/B.HTML")), Format::Html);
        assert_eq!(format_of(Path::new("notes.md")), Format::Markdown);
        assert_eq!(format_of(Path::new("data.json")), Format::Other);
    }
}
