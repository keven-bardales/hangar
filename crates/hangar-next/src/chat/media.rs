//! The pictures and files a conversation holds: images pasted into a message or returned by a
//! tool (base64 inside a transcript line, read back only when shown), and paths to documents
//! and videos named in a message, which open in the system's own program until the media
//! panel draws them.

use hangar_chat::md::{Block, PATH_LINK};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::markup;

/// The longest transcript line read back for its images. Pasted screenshots run to a few
/// megabytes; a line past this is not decoded rather than held whole in memory.
const MAX_LINE: usize = 64 * 1024 * 1024;

const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const VIDEOS: [&str; 5] = ["mp4", "webm", "mov", "mkv", "avi"];

/// What a path in a message is, which decides how it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Video,
    Document,
}

pub fn kind(path: &Path) -> Kind {
    let extension =
        path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if PICTURES.contains(&extension.as_str()) {
        Kind::Picture
    } else if VIDEOS.contains(&extension.as_str()) {
        Kind::Video
    } else {
        Kind::Document
    }
}

/// The files a message's blocks link to, resolved against the worktree, in order and once
/// each. Pictures are left out: the message already shows those.
pub fn attachments(blocks: &[Block], cwd: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for line in blocks.iter().flat_map(block_lines) {
        for link in markup::links(line) {
            let Some(path) = link.strip_prefix(PATH_LINK) else { continue };
            let path = resolve(path, cwd);
            if kind(&path) != Kind::Picture && !found.contains(&path) {
                found.push(path);
            }
        }
    }
    found
}

fn block_lines(block: &Block) -> Vec<&String> {
    match block {
        Block::Heading { markup, .. } => vec![markup],
        Block::Paragraph(lines) | Block::Quote(lines) | Block::Footer(lines) => {
            lines.iter().collect()
        }
        Block::Bullets(items) | Block::Numbers(items) => {
            items.iter().map(|item| &item.markup).collect()
        }
        Block::Table { head, rows } => head.iter().chain(rows.iter().flatten()).collect(),
        Block::Code { .. } | Block::Rule => Vec::new(),
    }
}

/// A path as written in a message, `src/a.rs:12` included, as a file: read the way the
/// terminal reads one (`hangar_core::links`), Git Bash's `/c/Users` and `~/` included.
pub fn resolve(written: &str, cwd: &Path) -> PathBuf {
    resolve_from(written, cwd, &hangar_core::config::home())
}

/// [`resolve`] with the home folder given: `~/x` is in `home`, never inside `cwd`.
pub fn resolve_from(written: &str, cwd: &Path, home: &Path) -> PathBuf {
    let (bare, _, _) = hangar_core::links::location(written.trim());
    hangar_core::links::resolve(Path::new(bare), cwd, Some(home), cfg!(windows))
}

/// [`resolve`], but a path that is not there is looked for again under the folders the same
/// message names: "the skill in `~/.claude/skills/x/`" then "`references/ids.md`" means
/// `~/.claude/skills/x/references/ids.md`, not a file in the session's folder. `None` when
/// no reading of it exists.
pub fn resolve_existing(written: &str, cwd: &Path, said: &str) -> Option<PathBuf> {
    let home = hangar_core::config::home();
    let first = resolve_from(written, cwd, &home);
    // Looking at a share on another machine hands it the user's Windows credentials.
    if hangar_core::links::remote(&first) {
        return None;
    }
    if first.exists() {
        return Some(first);
    }
    let (bare, _, _) = hangar_core::links::location(written.trim());
    if Path::new(bare).is_absolute() || bare.starts_with('~') {
        return None;
    }
    // Code spans first, whole, since a path in one may hold spaces; then the loose words.
    let spans = said.split('`').skip(1).step_by(2);
    let words = said.split(|c: char| c.is_whitespace() || "`()[]<>\"'".contains(c));
    spans
        .chain(words)
        .filter(|t| t.starts_with('~') || t.starts_with('/') || t.get(1..3) == Some(":\\"))
        .map(|t| t.trim_end_matches(['.', ',', ':', ';']))
        // A folder named in passing has no line, and its drive's colon is not one.
        .map(|t| hangar_core::links::resolve(Path::new(t), cwd, Some(&home), cfg!(windows)))
        .filter(|named| !hangar_core::links::remote(named))
        .filter_map(|named| match named.is_dir() {
            true => Some(named),
            false => named.parent().filter(|p| p.is_dir()).map(Path::to_path_buf),
        })
        .flat_map(|base| base.ancestors().map(Path::to_path_buf).collect::<Vec<_>>())
        .map(|base| base.join(bare))
        .find(|candidate| candidate.exists())
        // One kind of separator, for the programs it is handed to.
        .map(|found| found.components().collect())
}

/// Extensions the system runs instead of showing, on every system: a path an agent or a web
/// page wrote must never start a program by being clicked.
const PROGRAMS: &[&str] = &[
    "exe",
    "com",
    "bat",
    "cmd",
    "js",
    "jse",
    "vbs",
    "vbe",
    "wsf",
    "wsh",
    "hta",
    "lnk",
    "url",
    "scf",
    "ps1",
    "psm1",
    "msi",
    "msp",
    "reg",
    "cpl",
    "scr",
    "pif",
    "appref-ms",
    "settingcontent-ms",
    "library-ms",
    "search-ms",
    "jar",
    "msc",
    "gadget",
    "application",
    "inf",
    "ins",
    "isp",
    "job",
    "mde",
    "mst",
    "sct",
    "shb",
    "ws",
    "chm",
    "diagcab",
    "appx",
    "msix",
    "appinstaller",
    "xll",
    "theme",
    "themepack",
    "website",
    "ps1xml",
    "psc1",
    "xbap",
    "wsc",
];
const MAC_PROGRAMS: [&str; 5] = ["app", "command", "terminal", "workflow", "pkg"];
const LINUX_PROGRAMS: [&str; 1] = ["desktop"];

/// The desktop a file is opened on, which decides the program that opens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Desktop {
    Windows,
    Mac,
    Linux,
}

impl Desktop {
    const CURRENT: Desktop = if cfg!(windows) {
        Desktop::Windows
    } else if cfg!(target_os = "macos") {
        Desktop::Mac
    } else {
        Desktop::Linux
    };
}

/// Whether opening `path` with the system's program would run it.
pub fn refused(path: &Path) -> bool {
    // A folder opens in the file manager whatever its name ends with (`three.js`), unless the
    // system treats that kind of folder as a program.
    if path.is_dir() {
        return folder_refused(path, Desktop::CURRENT);
    }
    let pathext = std::env::var("PATHEXT").unwrap_or_default();
    refused_by_name(path, Desktop::CURRENT, &pathext) || executable(path)
}

/// macOS folders that `open` runs or installs instead of showing.
const MAC_BUNDLES: &[&str] = &[
    "app",
    "workflow",
    "action",
    "pkg",
    "mpkg",
    "prefpane",
    "saver",
    "appex",
    "bundle",
    "plugin",
    "kext",
    "qlgenerator",
    "mdimporter",
    "service",
    "terminal",
];

/// Whether the system runs a folder named like `path` rather than showing it: a bundle on
/// macOS, or on Windows a name ending in `.{CLSID}`, which opens a shell item.
fn folder_refused(path: &Path, desktop: Desktop) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()) else {
        return false;
    };
    let name = name.trim_end_matches(['.', ' ']);
    match desktop {
        Desktop::Mac => name.rsplit_once('.').is_some_and(|(_, e)| MAC_BUNDLES.contains(&e)),
        Desktop::Windows => {
            name.rsplit_once(".{").and_then(|(_, rest)| rest.strip_suffix('}')).is_some_and(guid)
        }
        Desktop::Linux => false,
    }
}

/// Whether `text` is a GUID's 8-4-4-4-12 hexadecimal groups.
fn guid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12])
        && groups.iter().all(|g| g.chars().all(|c| c.is_ascii_hexdigit()))
}

fn refused_by_name(path: &Path, desktop: Desktop, pathext: &str) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()) else {
        return false;
    };
    // Windows drops trailing dots and spaces from a name, and `a.txt:b` is a stream of `a.txt`.
    let name = name.trim_end_matches(['.', ' ']);
    if desktop == Desktop::Windows && name.contains(':') {
        return true;
    }
    let Some((_, extension)) = name.rsplit_once('.') else { return false };
    let listed = pathext.split(';').filter_map(|e| e.strip_prefix('.'));
    PROGRAMS.contains(&extension)
        || listed.into_iter().any(|e| e.eq_ignore_ascii_case(extension))
        || (desktop == Desktop::Mac && MAC_PROGRAMS.contains(&extension))
        || (desktop == Desktop::Linux && LINUX_PROGRAMS.contains(&extension))
}

/// Extensions of documents the desktop shows by their type whatever their permissions; files
/// copied from a USB stick or a Windows disk often carry an executable bit.
#[cfg(unix)]
const DOCUMENTS: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "svg", "txt", "md", "html", "htm", "csv", "json",
    "mp4", "mov", "webm", "mp3", "wav", "docx", "xlsx", "pptx", "odt", "ods", "odp",
];

/// Whether `path` names a document the desktop shows rather than runs.
#[cfg(unix)]
fn document(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| DOCUMENTS.iter().any(|d| d.eq_ignore_ascii_case(e)))
}

/// A file with an executable bit and no document extension, which the desktop may run rather
/// than show.
#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    !document(path)
        && std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(_: &Path) -> bool {
    false
}

/// How a file is handed to the system: never through a shell, which would read `&` or `;` in
/// its name as a second command.
#[derive(Debug, PartialEq, Eq)]
enum Launch {
    ShellExecute(PathBuf),
    Program(&'static str, Vec<std::ffi::OsString>),
}

fn launch_for(path: &Path, desktop: Desktop) -> Launch {
    match desktop {
        Desktop::Windows => Launch::ShellExecute(path.to_path_buf()),
        Desktop::Mac => Launch::Program("open", vec!["--".into(), path.as_os_str().to_owned()]),
        Desktop::Linux => {
            let mut arg = std::ffi::OsString::new();
            if path.as_os_str().to_string_lossy().starts_with('-') {
                arg.push("./");
            }
            arg.push(path.as_os_str());
            Launch::Program("xdg-open", vec![arg])
        }
    }
}

/// Opens a file with whatever the system opens it with, unless that would run it.
pub fn open_with_system(path: &Path) -> std::io::Result<()> {
    if hangar_core::links::remote(path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("Hangar no abre archivos de otra computadora: {}", path.display()),
        ));
    }
    if refused(path) {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("Hangar no abre programas ni scripts por seguridad: {name}"),
        ));
    }
    // Windows answers a missing file with a dialog of its own; say it here instead.
    if !path.exists() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no existe ese archivo"));
    }
    match launch_for(path, Desktop::CURRENT) {
        Launch::ShellExecute(path) => shell_execute(&path),
        Launch::Program(program, args) => {
            hangar_core::platform::command(program).args(args).spawn().map(|_| ())
        }
    }
}

/// The notice for a file that did not open: a refused program says only why.
pub fn open_failure(path: &Path, error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => error.to_string(),
        _ => format!("No pude abrir {}: {error}", path.display()),
    }
}

/// Asks Windows to open `path` with its registered program, with no `cmd` in between.
#[cfg(windows)]
fn shell_execute(path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let verb = wide("open".as_ref());
    let file = wide(path.as_os_str());
    // SAFETY: both strings are NUL-terminated and outlive the call; null parameters and window
    // are documented as allowed.
    let done = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values above 32 mean success; anything else is an error code.
    match done as isize > 32 {
        true => Ok(()),
        false => {
            Err(std::io::Error::other(format!("Windows no lo abrió (código {})", done as isize)))
        }
    }
}

#[cfg(not(windows))]
fn shell_execute(_: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("solo en Windows"))
}

/// The bytes of the `nth` image in the transcript line at byte `line`.
///
/// `encoded_len` is the length the model recorded; when the image at `nth` does not have it,
/// the first image that does is taken, so a line whose images were counted in another order
/// still shows the right one.
pub fn image_bytes(
    transcript: &Path,
    line: u64,
    nth: usize,
    encoded_len: usize,
) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(transcript).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(file);
    reader.seek(SeekFrom::Start(line)).map_err(|e| e.to_string())?;
    let mut text = Vec::new();
    let mut taken = (&mut reader).take(MAX_LINE as u64);
    taken.read_until(b'\n', &mut text).map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_slice(&text).map_err(|e| format!("la línea: {e}"))?;
    let images = images_in(&value);
    let data = images
        .get(nth)
        .filter(|data| data.len() == encoded_len)
        .or_else(|| images.iter().find(|data| data.len() == encoded_len))
        .or_else(|| images.get(nth))
        .ok_or("la línea no tiene esa imagen")?;
    decode_base64(data).ok_or_else(|| "la imagen no es base64".to_string())
}

/// The base64 data of every image block in a transcript line, in the order they appear.
fn images_in(value: &Value) -> Vec<&str> {
    let mut found = Vec::new();
    collect(value.pointer("/message/content").unwrap_or(&Value::Null), &mut found);
    found
}

fn collect<'a>(content: &'a Value, found: &mut Vec<&'a str>) {
    let Some(blocks) = content.as_array() else { return };
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("image") => {
                if let Some(data) = block.pointer("/source/data").and_then(Value::as_str) {
                    found.push(data);
                }
            }
            Some("tool_result") => collect(block.get("content").unwrap_or(&Value::Null), found),
            _ => {}
        }
    }
}

/// Standard base64, padding optional, whitespace ignored.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    fn value(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some(u32::from(c - b'A')),
            b'a'..=b'z' => Some(u32::from(c - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(c - b'0') + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'=' {
            break;
        }
        buffer = (buffer << 6) | value(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The last `lines` lines of a command's output, with its terminal escapes taken out.
pub fn output_tail(bytes: &[u8], lines: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let clean = strip_escapes(&text);
    let all: Vec<&str> = clean.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// Text without ANSI escape sequences and carriage returns, which a tail cannot draw.
pub fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_from_home_is_not_joined_to_the_worktree() {
        let cwd = Path::new("/w/ave/video");
        let home = Path::new("/home/k");
        let at = |w: &str| resolve_from(w, cwd, home);
        assert_eq!(at("~/orca/ave/video"), home.join("orca/ave/video"));
        assert_eq!(at("~/orca/a.rs:12"), home.join("orca/a.rs"));
        assert_eq!(at("~"), home);
        assert_eq!(at("src/a.rs:3"), cwd.join("src/a.rs"));
        assert_eq!(at("~notes/x"), cwd.join("~notes/x"), "only ~ followed by a separator");
    }

    #[test]
    fn a_relative_path_missing_in_the_session_is_found_under_a_folder_the_message_names() {
        let root = std::env::temp_dir().join(format!("hangar-resolve-{}", std::process::id()));
        let skill = root.join("skills").join("registrar");
        let cwd = root.join("worktree");
        std::fs::create_dir_all(skill.join("references")).expect("scratch folders");
        std::fs::create_dir_all(&cwd).expect("scratch worktree");
        std::fs::write(skill.join("references").join("ids.md"), "x").expect("scratch file");
        let said = format!(
            "Creé la skill en `{}/` y `references/ids.md` guarda los IDs.",
            skill.display()
        );
        assert_eq!(
            resolve_existing("references/ids.md", &cwd, &said),
            Some(skill.join("references").join("ids.md"))
        );
        assert_eq!(resolve_existing("references/otro.md", &cwd, &said), None, "nothing to open");
        std::fs::write(cwd.join("a.rs"), "x").expect("scratch file");
        assert_eq!(resolve_existing("a.rs:3", &cwd, &said), Some(cwd.join("a.rs")), "as before");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn base64_decodes_with_and_without_padding() {
        assert_eq!(decode_base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode_base64("aGVsbG8").unwrap(), b"hello");
        assert_eq!(decode_base64("aGVs\nbG8h").unwrap(), b"hello!");
        assert_eq!(decode_base64("iVBORw0KGgo=").unwrap(), b"\x89PNG\r\n\x1a\n");
        assert_eq!(decode_base64("a*b"), None);
    }

    #[test]
    fn an_image_is_read_back_from_its_line() {
        let dir = std::env::temp_dir().join(format!("hangar-next-media-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.jsonl");
        let first = "{\"type\":\"user\",\"message\":{\"content\":\"hola\"}}\n";
        let second = r#"{"type":"user","message":{"content":[{"type":"text","text":"mirá"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"aGVsbG8="}},{"type":"tool_result","content":[{"type":"image","source":{"data":"Ynll"}}]}]}}"#;
        std::fs::write(&path, format!("{first}{second}\n")).unwrap();
        let line = first.len() as u64;
        assert_eq!(image_bytes(&path, line, 0, 8).unwrap(), b"hello");
        assert_eq!(image_bytes(&path, line, 1, 4).unwrap(), b"bye");
        // Counted in another order, the length still finds it.
        assert_eq!(image_bytes(&path, line, 0, 4).unwrap(), b"bye");
        assert!(image_bytes(&path, 0, 0, 4).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn files_named_in_a_message_become_attachments_but_pictures_do_not() {
        let blocks = hangar_chat::md::blocks(
            "Mirá `docs/plan.pdf:3`, `clip.mp4` y `shot.png`, y otra vez `docs/plan.pdf`.",
        );
        let cwd = Path::new("/w");
        let found = attachments(&blocks, cwd);
        assert_eq!(found, [cwd.join("docs/plan.pdf"), cwd.join("clip.mp4")]);
        assert_eq!(kind(&found[1]), Kind::Video);
        assert_eq!(kind(Path::new("a.PNG")), Kind::Picture);
        assert_eq!(resolve("src/a.rs:12:4", cwd), cwd.join("src/a.rs"));
    }

    #[test]
    fn programs_and_scripts_are_refused_on_every_system() {
        let windows = |name: &str| refused_by_name(Path::new(name), Desktop::Windows, ".COM;.EXE");
        for name in [
            "a.exe",
            "a.EXE",
            "a.bat",
            "a.cmd",
            "a.com",
            "a.js",
            "a.vbs",
            "a.hta",
            "a.lnk",
            "a.url",
            "a.ps1",
            "a.msi",
            "a.reg",
            "a.scr",
            "a.jar",
            "a.appref-ms",
            "a.wsf",
            "a.settingcontent-ms",
            "a.library-ms",
            "a.search-ms",
            "a.cpl",
            "a.pif",
            "a.scf",
            "a.chm",
            "a.msix",
            "a.website",
        ] {
            assert!(windows(name), "{name} runs when opened");
        }
        // Windows drops trailing dots and spaces, and a colon names a stream of the file.
        assert!(windows("a.bat."));
        assert!(windows("a.bat "));
        assert!(windows("a.txt:x.exe"));
        // Whatever else PATHEXT lists runs too.
        assert!(refused_by_name(Path::new("a.foo"), Desktop::Windows, ".COM;.FOO"));
        for name in ["a.pdf", "a.png", "a.mp4", "notas.md", "a.docx", "Makefile"] {
            assert!(!windows(name), "{name} is a document");
        }
        let mac = |name: &str| refused_by_name(Path::new(name), Desktop::Mac, "");
        assert!(mac("a.app") && mac("a.command") && mac("a.terminal") && mac("a.pkg"));
        assert!(mac("a.workflow") && mac("a.jar") && !mac("a.pdf"));
        let linux = |name: &str| refused_by_name(Path::new(name), Desktop::Linux, "");
        assert!(linux("a.desktop") && linux("a.jar") && !linux("a.pdf"));
    }

    #[cfg(unix)]
    #[test]
    fn an_executable_file_is_refused_on_unix() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hangar-exec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch folder");
        // No document extension: a `.txt` shows as text whatever its permissions.
        let file = dir.join("run");
        std::fs::write(&file, "#!/bin/sh\n").expect("scratch file");
        assert!(!refused(&file));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        assert!(refused(&file));
        assert!(!refused(&dir), "a folder opens in the file manager");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_opens_with_no_shell_in_between() {
        let path = Path::new(r"C:\Users\john\code\repo\x&calc.txt");
        assert_eq!(launch_for(path, Desktop::Windows), Launch::ShellExecute(path.to_path_buf()));
        let path = Path::new("/home/j/x&calc;$(id).txt");
        assert_eq!(
            launch_for(path, Desktop::Mac),
            Launch::Program("open", vec!["--".into(), path.as_os_str().to_owned()])
        );
        assert_eq!(
            launch_for(path, Desktop::Linux),
            Launch::Program("xdg-open", vec![path.as_os_str().to_owned()])
        );
        // xdg-open has no `--`, so a name that starts with a dash goes as `./-x`.
        assert_eq!(
            launch_for(Path::new("-x.pdf"), Desktop::Linux),
            Launch::Program("xdg-open", vec!["./-x.pdf".into()])
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_document_opens_even_with_an_executable_bit() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hangar-exec-bit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch folder");
        for (name, refused_too) in [("a.pdf", false), ("run", true)] {
            let file = dir.join(name);
            std::fs::write(&file, "x").expect("scratch file");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("mode");
            assert_eq!(executable(&file), refused_too, "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_the_system_runs_is_still_refused() {
        let mac = |name: &str| folder_refused(Path::new(name), Desktop::Mac);
        let windows = |name: &str| folder_refused(Path::new(name), Desktop::Windows);
        for bundle in ["Evil.app", "x.workflow", "x.PKG", "x.prefPane", "x.kext", "x.bundle/"] {
            assert!(mac(bundle), "{bundle} is a program on macOS");
        }
        assert!(!mac("three.js") && !mac("notes"), "an ordinary folder opens");
        let shell = "x.{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
        assert!(windows(shell), "a CLSID name opens a shell item");
        assert!(windows(&shell.to_lowercase()));
        assert!(!windows("x.{not-a-guid}") && !windows("Evil.app") && !windows("x.exe"));
        assert!(!folder_refused(Path::new("Evil.app"), Desktop::Linux));
    }

    #[test]
    fn a_folder_opens_whatever_its_name_ends_with() {
        let dir = std::env::temp_dir().join(format!("hangar-folders-{}", std::process::id()));
        for name in ["three.js", "x.exe", "app.url"] {
            std::fs::create_dir_all(dir.join(name)).expect("scratch folder");
            assert!(!refused(&dir.join(name)), "{name} is a folder");
        }
        std::fs::write(dir.join("run.js"), "x").expect("scratch file");
        assert!(refused(&dir.join("run.js")), "a file of the same kind still is");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_on_another_machine_is_never_looked_at() {
        let share = Path::new(r"\\attacker\s\a.pdf");
        let error = open_with_system(share).expect_err("never opened");
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(resolve_existing(r"\\attacker\s\a.pdf", Path::new("/w"), ""), None);
        assert_eq!(resolve_existing("//attacker/s/a.pdf", Path::new("/w"), ""), None);
    }

    #[test]
    fn a_program_is_not_opened_and_says_why() {
        let dir = std::env::temp_dir().join(format!("hangar-refuse-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch folder");
        let file = dir.join("instalar.bat");
        std::fs::write(&file, "calc").expect("scratch file");
        let error = open_with_system(&file).expect_err("a script never opens");
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(
            error.to_string(),
            "Hangar no abre programas ni scripts por seguridad: instalar.bat"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_output_tail_drops_escapes() {
        let bytes = b"one\n\x1b[32mtwo\x1b[0m\r\n\x1b]0;title\x07three\nfour";
        assert_eq!(output_tail(bytes, 3), "two\nthree\nfour");
    }
}
