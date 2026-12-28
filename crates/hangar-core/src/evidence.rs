//! The screenshots, videos and PDFs a conversation names, for the phone's evidence tab, and any
//! other file its messages name by its whole path, for him to take.
//!
//! An agent saves what it captures wherever its tools do: the worktree, a scratch folder, an
//! evidence repository. The one place that always names the file is its transcript, so that is
//! where they are found.

use crate::chat::{Speaker, Step, Turn};
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The files shown, by extension, with what the phone draws them as and their content type.
const KINDS: &[(&str, &str, &str)] = &[
    ("png", "image", "image/png"),
    ("jpg", "image", "image/jpeg"),
    ("jpeg", "image", "image/jpeg"),
    ("webp", "image", "image/webp"),
    ("gif", "image", "image/gif"),
    ("mp4", "video", "video/mp4"),
    ("mov", "video", "video/quicktime"),
    ("webm", "video", "video/webm"),
    ("pdf", "pdf", "application/pdf"),
];

/// The most files listed, newest first.
const MAX_FILES: usize = 80;
/// How far back from an extension a path is looked for.
const MAX_PATH: usize = 400;
/// The most times the disk is asked whether a path exists, for one conversation.
const MAX_LOOKS: usize = 3_000;
/// The most of a file sent in one answer. A video is asked for in ranges.
pub const MAX_PART: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: PathBuf,
    /// `image`, `video` or `pdf`.
    pub kind: &'static str,
    pub modified: SystemTime,
}

/// A file he can take from the conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    pub path: PathBuf,
    pub bytes: u64,
    pub modified: SystemTime,
}

/// The most files offered, newest mention first.
const MAX_DOWNLOADS: usize = 40;
/// How many ways of cutting one path short are tried.
const MAX_CUTS: usize = 40;

/// The files the agent's messages name by their whole path, those with secrets left out. Its
/// tools' steps do not count: they name every file it read.
pub fn downloads(turns: &[Turn]) -> Vec<Download> {
    let mut looks = 0;
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for turn in turns.iter().rev().filter(|turn| turn.speaker == Speaker::Agent) {
        for written in whole_paths(&turn.text) {
            if found.len() >= MAX_DOWNLOADS || looks >= MAX_LOOKS {
                return found;
            }
            let Some(path) = longest_file(written, &mut looks) else { continue };
            if crate::phone::holds_secrets(&path) || !seen.insert(path.clone()) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            found.push(Download { path, bytes: meta.len(), modified });
        }
    }
    found
}

/// The rest of the line from each place where a whole path starts, up to what no path has.
fn whole_paths(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut from = 0;
        while let Some(start) = path_start(line, from) {
            let rest = &line[start..];
            let end = rest.find(['`', '"', '<', '>', '|', '*']).unwrap_or(rest.len());
            out.push(rest[..end].trim_end());
            // Another path may follow this one on the same line.
            from = start + rest.find([' ', '`']).unwrap_or(rest.len());
        }
    }
    out
}

/// Where the next whole path starts: `C:\`, `C:/`, `~/` or `/`, not in the middle of a word.
fn path_start(line: &str, from: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    (from..bytes.len()).find(|&at| {
        let begins =
            at == 0 || matches!(bytes[at - 1], b' ' | b'\t' | b'`' | b'"' | b'\'' | b'(' | b'[');
        let slash = |i: usize| matches!(bytes.get(i), Some(b'/' | b'\\'));
        begins
            && match bytes[at] {
                b'/' => bytes.get(at + 1).is_some_and(|b| b.is_ascii_alphanumeric()),
                b'~' => slash(at + 1),
                letter => {
                    letter.is_ascii_alphabetic()
                        && bytes.get(at + 1) == Some(&b':')
                        && slash(at + 2)
                }
            }
    })
}

/// The file `written` starts with: all of it, or cut short at a space or a mark, since a name
/// can have both and so can the sentence around it.
fn longest_file(written: &str, looks: &mut usize) -> Option<PathBuf> {
    let marks = written.rmatch_indices([' ', ',', '.', ';', ':', ')', ']', '\'', '!', '?']);
    let cuts = std::iter::once(written.len()).chain(marks.map(|(at, _)| at)).take(MAX_CUTS);
    for end in cuts {
        // `C:` alone is a drive, and its colon the last mark.
        if end < 3 {
            break;
        }
        *looks += 1;
        let path = readable(&written[..end]);
        // Even asking whether it exists would send his Windows credentials to that machine.
        if crate::links::remote(&path) {
            return None;
        }
        if path.is_file() {
            return crate::platform::canonicalize(&path).ok();
        }
    }
    None
}

fn kind_of(path: &Path) -> Option<(&'static str, &'static str)> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    KINDS.iter().find(|(ext, _, _)| *ext == extension).map(|(_, kind, mime)| (*kind, *mime))
}

/// The files the agent named in `turns` that exist, newest first. Those written before the
/// conversation started are the project's own pictures, which it only read.
pub fn files(turns: &[Turn], cwd: &Path) -> Vec<File> {
    let since = turns.first().and_then(|turn| moment(&turn.at));
    let mut tried = HashSet::new();
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for turn in turns.iter().rev().filter(|turn| turn.speaker == Speaker::Agent) {
        let steps = turn.steps.iter().flat_map(|step| match step {
            Step::Tool(tool) => vec![tool.input.as_str(), tool.result.as_str()],
            Step::Thinking(_) => Vec::new(),
        });
        for text in std::iter::once(turn.text.as_str()).chain(steps) {
            for written in named(text) {
                let Some(path) = on_disk(&written, cwd, &mut tried) else { continue };
                let Some((kind, _)) = kind_of(&path) else { continue };
                let Ok(modified) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
                    continue;
                };
                if since.is_none_or(|since| modified >= since) && seen.insert(path.clone()) {
                    found.push(File { path, kind, modified });
                }
            }
        }
    }
    found.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
    found.truncate(MAX_FILES);
    found
}

/// The moment a transcript writes as `2026-12-24T10:20:30.123Z`, to the second.
fn moment(at: &str) -> Option<SystemTime> {
    let number = |from: usize, to: usize| at.get(from..to)?.parse::<u64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    // Days since 1970, counting years from March so a leap day is a year's last.
    let (year, month) =
        if month > 2 { (year, month - 3) } else { (year.checked_sub(1)?, month + 9) };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day;
    let seconds = days.checked_sub(719_469)? * 86_400
        + number(11, 13)? * 3_600
        + number(14, 16)? * 60
        + number(17, 19)?;
    Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
}

/// Every piece of `text` that ends in one of the extensions, back to what delimits a path. It
/// may start with words that are not part of the path, since a folder's name can have spaces.
fn named(text: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    for (extension, _, _) in KINDS {
        for (dot, _) in lower.match_indices(&format!(".{extension}")) {
            let end = dot + 1 + extension.len();
            if lower[end..].starts_with(|c: char| c.is_alphanumeric()) {
                continue;
            }
            let mut from = dot.saturating_sub(MAX_PATH);
            while !text.is_char_boundary(from) {
                from += 1;
            }
            let before = &text[from..dot];
            let start = before
                .rfind(['"', '\'', '`', '\n', '\r', '\t', '<', '>', '|', '*', '(', '[', '{'])
                .map_or(0, |at| at + 1);
            let piece = text[from + start..end].trim();
            if !piece.contains("://") {
                out.push(piece.to_string());
            }
        }
    }
    out
}

/// The existing file `written` ends with: whole, or from one of its spaces on.
fn on_disk(written: &str, cwd: &Path, tried: &mut HashSet<String>) -> Option<PathBuf> {
    let starts = std::iter::once(0).chain(written.match_indices(' ').map(|(at, _)| at + 1));
    for start in starts {
        let piece = &written[start..];
        if tried.len() >= MAX_LOOKS {
            return None;
        }
        let path = readable(piece);
        if crate::links::remote(&path) {
            continue;
        }
        let path = cwd.join(path);
        // A path tried before was listed then, or is not there.
        if !tried.insert(piece.to_string()) {
            continue;
        }
        if path.is_file() {
            return crate::platform::canonicalize(&path).ok();
        }
    }
    None
}

/// A path as the system opens it: `~`, the escaped backslashes of JSON, and Git Bash's `/c/`.
fn readable(piece: &str) -> PathBuf {
    if let Some(rest) = piece.strip_prefix("~/") {
        // Another slash would make `join` leave the home folder.
        return crate::config::home().join(rest.trim_start_matches(['/', '\\']));
    }
    match crate::platform::Os::CURRENT {
        crate::platform::Os::Windows => {
            let path = piece.replace("\\\\", "/").replace('\\', "/");
            let mut chars = path.chars();
            match (chars.next(), chars.next(), chars.next()) {
                (Some('/'), Some(drive), Some('/')) if drive.is_ascii_alphabetic() => {
                    PathBuf::from(format!("{drive}:{}", &path[2..]))
                }
                _ => PathBuf::from(path),
            }
        }
        crate::platform::Os::Unix => PathBuf::from(piece),
    }
}

/// Part of a file, as an answer carries it.
pub struct Part {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
    pub from: u64,
    pub whole: u64,
}

/// Reads what `range` (a `Range` header) asks of `path`, or all of it with none. `None` when
/// its first bytes are not what its extension says, or the range starts past its end.
pub fn part(path: &Path, range: Option<&str>) -> Option<Part> {
    let (_, mime) = kind_of(path)?;
    let mut file = std::fs::File::open(path).ok()?;
    let whole = file.metadata().ok()?.len();
    let mut head = Vec::new();
    file.by_ref().take(16).read_to_end(&mut head).ok()?;
    if !is_media(&head) {
        return None;
    }
    let (from, to) = match range {
        Some(range) => asked(range, whole)?,
        None => (0, whole),
    };
    let length = if range.is_some() { (to - from).min(MAX_PART) } else { to - from };
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes).ok()?;
    Some(Part { mime, bytes, from, whole })
}

fn is_media(head: &[u8]) -> bool {
    crate::phone::image_kind(head).is_some()
        || head.starts_with(b"%PDF")
        || head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3])
        || head.get(4..8).is_some_and(|brand| matches!(brand, b"ftyp" | b"moov" | b"wide"))
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n`, as the first byte and the one after the last.
fn asked(range: &str, whole: u64) -> Option<(u64, u64)> {
    let (from, to) = range.trim().strip_prefix("bytes=")?.split(',').next()?.split_once('-')?;
    let (from, to) = match (from.trim(), to.trim()) {
        ("", last) => (whole.saturating_sub(last.parse().ok()?), whole),
        (from, "") => (from.parse().ok()?, whole),
        (from, to) => (from.parse().ok()?, to.parse::<u64>().ok()?.saturating_add(1).min(whole)),
    };
    (from < to).then_some((from, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Tool;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 1, 2, 3, 4, 5, 6, 7, 8];

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hangar-evidence-{name}-{}", crate::ids::now_ms()));
        std::fs::create_dir_all(dir.join("mis fotos")).unwrap();
        dir
    }

    fn says(speaker: Speaker, text: &str, input: &str) -> Turn {
        let tool = Tool { input: input.into(), ..Tool::default() };
        Turn { speaker, at: String::new(), text: text.into(), steps: vec![Step::Tool(tool)] }
    }

    fn names(files: &[File]) -> Vec<String> {
        let mut names: Vec<String> = files
            .iter()
            .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_path_never_leaves_for_another_machine() {
        let home = crate::config::home();
        assert_eq!(readable("~///host/share/f.png"), home.join("host/share/f.png"));
        let mut looks = 0;
        assert!(longest_file("//host/share/f.pdf", &mut looks).is_none());
        assert_eq!(looks, 1, "refused before the disk is asked");
    }

    #[test]
    fn finds_what_the_agent_named_wherever_it_saved_it() {
        let dir = folder("named");
        let away = folder("away");
        std::fs::write(dir.join("antes.png"), PNG).unwrap();
        std::fs::write(away.join("mis fotos").join("el total.png"), PNG).unwrap();
        std::fs::write(away.join("demo.mp4"), b"\0\0\0\x18ftypmp42").unwrap();
        let spaced = away.join("mis fotos").join("el total.png");
        let demo = serde_json::json!({"file_path": away.join("demo.mp4")}).to_string();
        let turns = [
            says(Speaker::Agent, "Mirá `antes.png` y ![x](antes.png), no hay otra.png", ""),
            says(Speaker::Agent, &format!("Guardé la captura en {}", spaced.display()), &demo),
        ];
        let found = files(&turns, &dir);
        assert_eq!(names(&found), ["antes.png", "demo.mp4", "el total.png"]);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&away);
    }

    #[test]
    fn leaves_out_his_own_photos_addresses_and_files_from_before() {
        let dir = folder("out");
        std::fs::write(dir.join("logo.png"), PNG).unwrap();
        std::fs::write(dir.join("notas.txt"), "x").unwrap();
        let his = [says(Speaker::User, "logo.png", "")];
        assert!(files(&his, &dir).is_empty());
        let agent = [says(Speaker::Agent, "leí logo.png y notas.txt", "https://x.com/logo.png")];
        assert_eq!(names(&files(&agent, &dir)), ["logo.png"]);
        let later = [Turn { at: "2999-01-01T00:00:00.000Z".into(), ..agent[0].clone() }];
        assert!(files(&later, &dir).is_empty(), "the project's own picture");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offers_the_files_a_message_names_by_their_whole_path() {
        let dir = folder("take");
        let cv = dir.join("mis fotos").join("CV Alex (final).docx");
        let zip = dir.join("reporte.zip");
        for (path, text) in [(&cv, "doc"), (&zip, "zip!"), (&dir.join(".env"), "A=1")] {
            std::fs::write(path, text).unwrap();
        }
        std::fs::create_dir_all(dir.join(".ssh")).unwrap();
        std::fs::write(dir.join(".ssh").join("config"), "Host x").unwrap();
        let at = dir.display();
        let text = format!(
            "Lo dejé en {}. También `{}`, y {at}/.env, {at}/.ssh/config y {at}/nada.txt; ver a/b.md",
            cv.display(),
            zip.display()
        );
        let found = downloads(&[says(Speaker::Agent, &text, "")]);
        let sizes: Vec<(String, u64)> = found
            .iter()
            .map(|f| (f.path.file_name().unwrap().to_string_lossy().into_owned(), f.bytes))
            .collect();
        let expected = [("CV Alex (final).docx".to_string(), 3), ("reporte.zip".to_string(), 4)];
        assert_eq!(sizes, expected);
        let read = says(Speaker::Agent, "", &zip.display().to_string());
        assert!(downloads(&[read]).is_empty(), "a file it only read");
        assert!(downloads(&[says(Speaker::User, &text, "")]).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_the_moment_a_transcript_writes() {
        let seconds =
            |at| moment(at).map(|m| m.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs());
        assert_eq!(seconds("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(seconds("2024-02-29T12:30:05Z"), Some(1_709_209_805));
        assert_eq!(seconds("2026-12-24T00:00:00Z"), Some(1_798_070_400));
        assert_eq!(seconds(""), None);
    }

    #[test]
    fn serves_the_range_a_player_asks_for() {
        let dir = folder("range");
        let path = dir.join("a.png");
        std::fs::write(&path, PNG).unwrap();
        let read = |range| part(&path, range).map(|p| (p.from, p.bytes.len(), p.whole));
        assert_eq!(read(None), Some((0, 16, 16)));
        assert_eq!(read(Some("bytes=0-1")), Some((0, 2, 16)));
        assert_eq!(read(Some("bytes=10-")), Some((10, 6, 16)));
        assert_eq!(read(Some("bytes=-4")), Some((12, 4, 16)));
        assert_eq!(read(Some("bytes=10-99")), Some((10, 6, 16)));
        assert_eq!(read(Some("bytes=16-")), None);
        std::fs::write(&path, "no es una imagen, es texto").unwrap();
        assert!(read(None).is_none(), "the name does not decide what is served");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
