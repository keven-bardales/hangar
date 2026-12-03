use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A place the session points at: a ticket, a pull request, the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// What the button says, for example `FS-519` or `PR #3732`.
    pub label: String,
    pub url: String,
}

/// Turns a `git remote` URL into the page a browser can open.
///
/// Handles both shapes GitHub gives out and leaves anything else alone, so a GitLab or a
/// self-hosted remote does not get a wrong link invented for it.
pub fn repo_url(remote: &str) -> Option<String> {
    let remote = remote.trim().trim_end_matches(".git");
    if let Some(rest) = remote.strip_prefix("git@") {
        let (host, path) = rest.split_once(':')?;
        return Some(format!("https://{host}/{path}"));
    }
    if remote.starts_with("https://") || remote.starts_with("http://") {
        return Some(remote.to_string());
    }
    None
}

/// Finds ticket keys like `FS-519` or `ED-1965` in a branch name or a session title.
///
/// Keys are returned once each, in the order they appear, upper-cased. A bare number is not a
/// key: `run-64-full-name` must not read as the ticket `RUN-64` unless the prefix is one the
/// config knows about, which `links` below decides.
pub fn ticket_keys(text: &str) -> Vec<String> {
    let bytes: Vec<char> = text.chars().collect();
    let mut keys: Vec<String> = Vec::new();
    let mut index = 0;

    while index < bytes.len() {
        // A key starts at a boundary: nothing alphanumeric right before it.
        let at_boundary = index == 0 || !bytes[index - 1].is_alphanumeric();
        if !at_boundary {
            index += 1;
            continue;
        }
        let mut cursor = index;
        while cursor < bytes.len() && bytes[cursor].is_ascii_alphabetic() {
            cursor += 1;
        }
        let letters = cursor - index;
        if !(2..=10).contains(&letters) || cursor >= bytes.len() || bytes[cursor] != '-' {
            index += 1;
            continue;
        }
        let digits_start = cursor + 1;
        let mut digits_end = digits_start;
        while digits_end < bytes.len() && bytes[digits_end].is_ascii_digit() {
            digits_end += 1;
        }
        if digits_end == digits_start || digits_end - digits_start > 6 {
            index += 1;
            continue;
        }
        // And it ends at a boundary too, so `FS-519-HP-dev` yields `FS-519` and stops.
        let key: String = bytes[index..digits_end].iter().collect::<String>().to_uppercase();
        if !keys.contains(&key) {
            keys.push(key);
        }
        index = digits_end;
    }
    keys
}

/// The links for one session: its tickets first, then the pull request, then the repository.
///
/// `templates` maps a ticket prefix to a URL with `{key}` in it, for example
/// `ABC` to `https://tracker.example.com/browse/{key}`. A prefix with no template produces no
/// link, because guessing a tracker's URL gets it wrong.
pub fn links(
    text: &str,
    templates: &BTreeMap<String, String>,
    pr: Option<(u64, &str)>,
    remote: Option<&str>,
) -> Vec<Link> {
    let mut found = Vec::new();
    for key in ticket_keys(text) {
        let prefix = key.split('-').next().unwrap_or_default().to_uppercase();
        let Some(template) = templates
            .iter()
            .find(|(candidate, _)| candidate.to_uppercase() == prefix)
            .map(|(_, url)| url)
        else {
            continue;
        };
        found.push(Link { label: key.clone(), url: template.replace("{key}", &key) });
    }
    if let Some((number, url)) = pr
        && !url.is_empty()
    {
        found.push(Link { label: format!("PR #{number}"), url: url.to_string() });
    }
    if let Some(url) = remote.and_then(repo_url) {
        found.push(Link { label: "Repositorio".into(), url });
    }
    found
}

// Links inside text: what a terminal or a conversation shows as a link and where it leads. One
// parser for both, so a path written by an agent opens the same way wherever it appears. No disk
// access: checking that a file exists is the caller's, off the window's thread.

/// Where a link leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// `http`, `https` or `mailto`, for the browser or the mail program.
    Web(String),
    /// A file, opened at a line and column when the text named them.
    File { path: PathBuf, line: Option<u32>, col: Option<u32> },
    /// A scheme a program can put in an OSC 8 link that Hangar never hands to the system.
    Refused(String),
}

/// A link found in a word: its characters `start..end` and where it leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub start: usize,
    pub end: usize,
    pub target: Target,
}

const SCHEMES: [&str; 4] = ["https://", "http://", "file://", "mailto:"];

/// What an OSC 8 link's address opens: the web schemes, `file://` as a path, anything else
/// refused.
pub fn osc8(uri: &str) -> Target {
    let lower = uri.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
    {
        return Target::Web(uri.to_string());
    }
    match file_uri(uri) {
        Some(path) => file_target(&path),
        None => Target::Refused(uri.to_string()),
    }
}

/// Whether `path` names another machine or a device rather than a file here: `\\host\share`,
/// `//host/share`, `\\?\` and `\\.\`. Even checking that one exists sends the user's Windows
/// credentials to that host, so such a path is never looked at.
pub fn remote(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let separator = |c: Option<char>| matches!(c, Some('\\' | '/'));
    let mut lead = text.chars();
    let (first, second) = (lead.next(), lead.next());
    // `\??\UNC\host\share` is the NT spelling Windows also follows to a share.
    let nt = separator(first)
        && text.get(1..3) == Some("??")
        && separator(text.get(3..).and_then(|rest| rest.chars().next()));
    // On Windows a rooted path with no drive letter is not on a disk Hangar knows; Git Bash's
    // `/c/Users` names drive C and is read as such by `resolve`.
    let git_bash = second.is_some_and(|c| c.is_ascii_alphabetic())
        && separator(text.get(2..).and_then(|rest| rest.chars().next()));
    let rooted = cfg!(windows) && separator(first) && !git_bash;
    (separator(first) && separator(second)) || nt || rooted
}

/// A file link to `written` (`path:line:col`), refused when it names another machine.
fn file_target(written: &str) -> Target {
    let (path, line, col) = location(written);
    match remote(Path::new(path)) {
        true => Target::Refused(path.to_string()),
        false => Target::File { path: PathBuf::from(path), line, col },
    }
}

/// A `file://` address as a local path, percent escapes decoded; `file:///C:/x` is `C:/x`.
pub fn file_uri(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://").or_else(|| uri.strip_prefix("FILE://"))?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let decoded = percent_decode(rest);
    let bytes = decoded.as_bytes();
    // `/C:/Users/x`: the slash before a drive letter belongs to the address, not the path.
    if bytes.len() > 2 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        return Some(decoded[1..].to_string());
    }
    Some(decoded)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) =
                (bytes.get(i + 1).and_then(|b| hex(*b)), bytes.get(i + 2).and_then(|b| hex(*b)))
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Trailing characters that end a sentence rather than an address.
const TRAILING: [char; 8] = ['.', ',', ';', ':', '!', '?', '*', '_'];

/// `url` without the punctuation after it, keeping a closing bracket the address opened, as in
/// `https://en.wikipedia.org/wiki/Rust_(language)`.
pub fn trim_url(url: &str) -> &str {
    let mut end = url.len();
    loop {
        let text = &url[..end];
        let Some(last) = text.chars().last() else { return text };
        let unbalanced = |open: char, close: char| {
            last == close && text.matches(open).count() < text.matches(close).count()
        };
        if TRAILING.contains(&last)
            || unbalanced('(', ')')
            || unbalanced('[', ']')
            || unbalanced('{', '}')
        {
            end -= last.len_utf8();
            continue;
        }
        return text;
    }
}

/// The web address or file:// address in a word, if it has one.
fn url_in(word: &str) -> Option<(usize, usize, String)> {
    let lower = word.to_ascii_lowercase();
    let from = SCHEMES.iter().filter_map(|s| lower.find(s)).min()?;
    let url = trim_url(&word[from..]);
    let scheme = SCHEMES.iter().find(|s| url.to_ascii_lowercase().starts_with(*s))?;
    (url.len() > scheme.len()).then(|| (from, from + url.len(), url.to_string()))
}

/// Splits `path:12`, `path:12:3`, `path(12,3)`, `path(12)` and `path:10-20` into the path,
/// its line and its column; a range opens at its first line.
pub fn location(text: &str) -> (&str, Option<u32>, Option<u32>) {
    let number = |t: &str| -> Option<u32> {
        (!t.is_empty() && t.chars().all(|c| c.is_ascii_digit())).then(|| t.parse().ok())?
    };
    if let Some(head) = text.strip_suffix(')')
        && let Some((path, inside)) = head.rsplit_once('(')
        && !path.is_empty()
    {
        let mut parts = inside.split(',').map(str::trim);
        if let Some(line) = parts.next().and_then(number) {
            let col = parts.next().and_then(number);
            return (path, Some(line), col);
        }
    }
    // `C:\x` has a colon that is no line number: a split must leave more than a drive letter.
    fn split(t: &str) -> Option<(&str, &str)> {
        t.rsplit_once(':').filter(|(head, _)| head.len() > 1)
    }
    let Some((head, tail)) = split(text) else { return (text, None, None) };
    if let Some((first, _)) = tail.split_once('-')
        && let Some(line) = number(first)
    {
        return (head, Some(line), None);
    }
    let Some(last) = number(tail) else { return (text, None, None) };
    match split(head) {
        Some((path, line)) if number(line).is_some() => (path, number(line), Some(last)),
        _ => (head, Some(last), None),
    }
}

/// Whether text looks like a path worth checking on disk: it has a separator, or a name with
/// an extension. Version numbers such as `1.2.3` and times such as `10:30` are not.
fn looks_like_path(path: &str) -> bool {
    // An address whose scheme had nothing after it is no path either.
    if path.is_empty()
        || path.contains("://")
        || path.chars().all(|c| c.is_ascii_digit() || c == '.')
    {
        return false;
    }
    if path.contains('/') || path.contains('\\') {
        return path.chars().any(|c| c.is_alphanumeric());
    }
    match path.rsplit_once('.') {
        Some((name, ext)) => {
            !name.is_empty()
                && !ext.is_empty()
                && ext.len() <= 10
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && ext.chars().any(|c| c.is_ascii_alphabetic())
        }
        None => false,
    }
}

/// The candidate path in a word: brackets, quotes and sentence punctuation around it removed.
/// Returns the characters it spans and the text with any `:line:col` still on it.
fn path_in(word: &str) -> Option<(usize, usize, &str)> {
    let lead = |c: char| matches!(c, '(' | '[' | '{' | '*' | '_' | ',' | ':');
    let start = word.char_indices().find(|(_, c)| !lead(*c)).map(|(i, _)| i)?;
    let mut text = &word[start..];
    loop {
        let last = text.chars().last()?;
        // `path(12,3)` keeps its bracket; any other closing bracket or stop goes.
        let call = last == ')' && location(text).1.is_some();
        if !call && (TRAILING.contains(&last) || matches!(last, ')' | ']' | '}')) {
            text = &text[..text.len() - last.len_utf8()];
            continue;
        }
        break;
    }
    let (path, _, _) = location(text);
    looks_like_path(path).then(|| (start, start + text.len(), text))
}

/// The link in `word` that covers character `at`: a web or file address first, else a path.
/// A path is returned unchecked; only one that exists is a link, which the caller decides.
pub fn find(word: &str, at: usize) -> Option<Found> {
    let at_byte = word.char_indices().nth(at).map(|(i, _)| i)?;
    let chars = |byte: usize| word[..byte].chars().count();
    if let Some((from, to, url)) = url_in(word) {
        if !(from..to).contains(&at_byte) {
            return None;
        }
        let target = match file_uri(&url) {
            Some(path) => file_target(&path),
            None => Target::Web(url),
        };
        return Some(Found { start: chars(from), end: chars(to), target });
    }
    let (from, to, text) = path_in(word)?;
    if !(from..to).contains(&at_byte) {
        return None;
    }
    let target = file_target(text);
    Some(Found { start: chars(from), end: chars(to), target })
}

/// The file a path written in a terminal names: Git Bash's `/c/Users` as `C:\Users` on
/// Windows, `~/` in the home folder, anything relative inside `folder`.
pub fn resolve(written: &Path, folder: &Path, home: Option<&Path>, windows: bool) -> PathBuf {
    let text = written.to_string_lossy();
    if windows {
        let bytes = text.as_bytes();
        if bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b'/'
        {
            let drive = (bytes[1] as char).to_ascii_uppercase();
            return PathBuf::from(format!("{drive}:\\{}", text[3..].replace('/', "\\")));
        }
    }
    if let Some(home) = home {
        if text == "~" {
            return home.to_path_buf();
        }
        if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
            return home.join(rest);
        }
    }
    let drive = text.len() > 2 && text.as_bytes()[1] == b':';
    if written.is_absolute() || drive || text.starts_with('/') || text.starts_with('\\') {
        return written.to_path_buf();
    }
    folder.join(text.strip_prefix("./").unwrap_or(&text))
}

#[cfg(test)]
mod text_tests {
    use super::*;

    fn web(word: &str, at: usize) -> Option<String> {
        match find(word, at)?.target {
            Target::Web(url) => Some(url),
            _ => None,
        }
    }

    /// The file a word names, pointing at its middle character.
    fn file(word: &str) -> Option<(String, Option<u32>, Option<u32>)> {
        match find(word, word.chars().count() / 2)?.target {
            Target::File { path, line, col } => Some((path.display().to_string(), line, col)),
            _ => None,
        }
    }

    #[test]
    fn a_url_loses_the_punctuation_after_it_and_keeps_brackets_it_opened() {
        let word = "(https://github.com/o/r/pull/7),";
        assert_eq!(web(word, 5).as_deref(), Some("https://github.com/o/r/pull/7"));
        assert_eq!(web(word, 0), None, "the bracket before it is not the link");
        let wiki = "https://en.wikipedia.org/wiki/Rust_(language).";
        assert_eq!(web(wiki, 3).as_deref(), Some("https://en.wikipedia.org/wiki/Rust_(language)"));
        assert_eq!(web("mailto:k@x.io", 2).as_deref(), Some("mailto:k@x.io"));
        assert_eq!(find("https://", 2), None, "a scheme alone is no link");
        let found = find("ver:https://a.io/x", 6).unwrap();
        assert_eq!((found.start, found.end), (4, 18));
    }

    #[test]
    fn a_path_on_another_machine_or_a_device_is_never_a_file() {
        for written in [
            r"\\attacker\s\a.png",
            r"\\host@80\dav\a.txt",
            r"\\?\C:\x.txt",
            r"\\.\PhysicalDrive0",
            "//attacker/s/a.png",
        ] {
            assert!(remote(Path::new(written)), "{written}");
            let found = find(written, 3).map(|f| f.target);
            assert!(matches!(found, Some(Target::Refused(_)) | None), "{written}: {found:?}");
        }
        assert!(matches!(osc8("file:////attacker/s/a.png"), Target::Refused(_)));
        // NT paths, which Windows follows to a share as well.
        assert!(remote(Path::new(r"\??\UNC\attacker\s\a.png")));
        assert!(remote(Path::new("/??/UNC/attacker/s/a.png")));
        assert!(remote(Path::new(r"\??\C:\x.png")));
        // On Windows a rooted path with no drive is not a file of a known disk; Git Bash's
        // `/c/Users` is resolved to `C:\Users` before it gets here.
        assert_eq!(remote(Path::new(r"\Device\Mup\attacker\s\a.png")), cfg!(windows));
        assert!(!remote(Path::new(r"C:\Users\k\a.png")));
        assert!(!remote(Path::new("C:/Users/k/a.png")));
        assert!(!remote(Path::new(r"C:\Users\k\a.png")));
        assert_eq!(remote(Path::new("/home/k/a.png")), cfg!(windows));
        assert!(!remote(Path::new("/c/Users/k/a.png")), "Git Bash names drive C");
        assert!(!remote(Path::new("src/a.rs")));
    }

    #[test]
    fn osc_8_opens_only_web_and_file_schemes() {
        assert_eq!(osc8("https://a.io/x"), Target::Web("https://a.io/x".into()));
        assert_eq!(osc8("javascript:alert(1)"), Target::Refused("javascript:alert(1)".into()));
        assert_eq!(osc8("ssh://h"), Target::Refused("ssh://h".into()));
        let windows = osc8("file:///C:/Users/k/a%20b.rs");
        assert_eq!(
            windows,
            Target::File { path: "C:/Users/k/a b.rs".into(), line: None, col: None }
        );
        let unix = osc8("file://localhost/home/k/x.rs");
        let file = Target::File { path: "/home/k/x.rs".into(), line: None, col: None };
        // On Windows a path with no drive is refused rather than guessed.
        let expected = if cfg!(windows) { Target::Refused("/home/k/x.rs".into()) } else { file };
        assert_eq!(unix, expected);
    }

    #[test]
    fn every_written_form_of_a_place_in_a_file_is_read() {
        let some = |p: &str, l: Option<u32>, c: Option<u32>| Some((p.to_string(), l, c));
        assert_eq!(file("src/app.rs:42"), some("src/app.rs", Some(42), None));
        assert_eq!(file("src/app.rs:42:7"), some("src/app.rs", Some(42), Some(7)));
        assert_eq!(file("src/app.rs(42,7)"), some("src/app.rs", Some(42), Some(7)));
        assert_eq!(file("src/app.rs(42)"), some("src/app.rs", Some(42), None));
        assert_eq!(file("src/app.rs:10-20"), some("src/app.rs", Some(10), None));
        assert_eq!(file("./x.ts"), some("./x.ts", None, None));
        assert_eq!(file("C:\\Users\\k\\x.rs:12"), some("C:\\Users\\k\\x.rs", Some(12), None));
        assert_eq!(file("/c/Users/k/x.rs"), some("/c/Users/k/x.rs", None, None));
        assert_eq!(file("`Cargo.toml`,"), None, "backticks end the word before this is called");
        assert_eq!(file("(README.md)."), some("README.md", None, None));
        assert_eq!(file("file:///C:/x/y.rs"), some("C:/x/y.rs", None, None));
    }

    #[test]
    fn numbers_times_and_plain_words_are_not_paths() {
        for word in ["1.2.3", "10:30", "version:2", "hola", "...", "v0.26"] {
            assert_eq!(file(word), None, "{word}");
        }
    }

    #[test]
    fn a_written_path_resolves_like_the_shell_reads_it() {
        let folder = Path::new("/w/repo");
        let home = Some(Path::new("/home/k"));
        let r = |p: &str, windows| resolve(Path::new(p), folder, home, windows);
        assert_eq!(r("src/a.rs", false), PathBuf::from("/w/repo/src/a.rs"));
        assert_eq!(r("./src/a.rs", false), PathBuf::from("/w/repo/src/a.rs"));
        assert_eq!(r("~/x.rs", false), PathBuf::from("/home/k/x.rs"));
        assert_eq!(r("/etc/hosts", false), PathBuf::from("/etc/hosts"));
        assert_eq!(r("/c/Users/k/x.rs", true), PathBuf::from("C:\\Users\\k\\x.rs"));
        assert_eq!(r("C:\\x.rs", true), PathBuf::from("C:\\x.rs"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn templates() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("FS".to_string(), "https://tracker.example.com/browse/{key}".to_string()),
            ("RUN".to_string(), "https://issues.example.com/issue/{key}".to_string()),
        ])
    }

    #[test]
    fn finds_keys_in_a_branch_name() {
        assert_eq!(ticket_keys("FS-519-HP-dev"), ["FS-519"]);
        assert_eq!(ticket_keys("feat/fs-584-costo-km"), ["FS-584"]);
        assert_eq!(ticket_keys("alex/run-64-full-name"), ["RUN-64"]);
    }

    #[test]
    fn finds_several_without_repeating_them() {
        assert_eq!(ticket_keys("FS-519 y FS-584, otra vez FS-519"), ["FS-519", "FS-584"]);
    }

    #[test]
    fn ignores_what_is_not_a_key() {
        assert!(ticket_keys("sin ticket aca").is_empty());
        assert!(ticket_keys("a-1").is_empty(), "one letter is not a prefix");
        assert!(ticket_keys("abcdefghijk-1").is_empty(), "eleven letters is not a prefix");
        assert!(ticket_keys("FS-1234567").is_empty(), "seven digits is not a ticket");
        assert!(ticket_keys("FS-").is_empty());
    }

    #[test]
    fn builds_a_link_only_for_a_prefix_it_knows() {
        let found = links("FS-519 y ZZZ-1", &templates(), None, None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].label, "FS-519");
        assert_eq!(found[0].url, "https://tracker.example.com/browse/FS-519");
    }

    #[test]
    fn puts_the_pull_request_and_the_repository_after_the_tickets() {
        let found = links(
            "run-64-full-name",
            &templates(),
            Some((3732, "https://github.com/o/r/pull/3732")),
            Some("git@github.com:o/r.git"),
        );
        let labels: Vec<&str> = found.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels, ["RUN-64", "PR #3732", "Repositorio"]);
    }

    #[test]
    fn a_pull_request_without_a_url_is_not_a_link() {
        let found = links("nada", &templates(), Some((1, "")), None);
        assert!(found.is_empty());
    }

    #[test]
    fn reads_both_shapes_of_remote() {
        assert_eq!(
            repo_url("git@github.com:acme/shop.git").unwrap(),
            "https://github.com/acme/shop"
        );
        assert_eq!(
            repo_url("https://github.com/acme/shop.git").unwrap(),
            "https://github.com/acme/shop"
        );
        assert_eq!(repo_url("some-local-path"), None);
    }
}
