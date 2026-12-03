//! Files and pictures handed to the agent: a picked or dropped file is copied into the state
//! folder, and a picture pasted with Ctrl+V lands in `<state>/clips`, because Claude Code's
//! own paste looks for a clipboard tool that Windows does not have. The copies reach Claude
//! Code as a bracketed paste of their paths (`terminal::paste`), which it turns into
//! `[Image #N]` for a picture.
//!
//! Also here: opening a path the agent named at its line.

use std::io;
use std::path::{Path, PathBuf};

/// Where a pasted picture is saved.
pub fn save_clip(state: &Path, png: &[u8]) -> io::Result<PathBuf> {
    let dir = state.join("clips");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.png", hangar_core::ids::now_ms()));
    std::fs::write(&path, png)?;
    Ok(path)
}

/// Writes a long paste to `<state>/pastes`, named by its content so opening it again reuses
/// the file, with the extension of what it holds for the viewer's colors.
pub fn save_paste(state: &Path, text: &str) -> io::Result<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hash);
    let kind = hangar_chat::pasted::Kind::of(text);
    let dir = state.join("pastes");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{:016x}.{}", hash.finish(), kind.extension()));
    if !path.exists() {
        std::fs::write(&path, text)?;
    }
    Ok(path)
}

/// Copies a picked file where the phone's uploads go, a picture beside the phone's pictures,
/// and says whether it was a picture.
pub fn save_file(state: &Path, from: &Path) -> io::Result<(PathBuf, bool)> {
    let bytes = std::fs::read(from)?;
    let stamp = hangar_core::ids::now_ms();
    let (dir, name, picture) = match hangar_core::phone::image_kind(&bytes) {
        Some(kind) => ("phone-images", format!("{stamp}.{kind}"), true),
        None => {
            let asked = from.file_name().map(|n| n.to_string_lossy().into_owned());
            ("phone-uploads", format!("{stamp}-{}", safe_name(&asked.unwrap_or_default())), false)
        }
    };
    let dir = state.join(dir);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    std::fs::write(&path, bytes)?;
    Ok((path, picture))
}

/// A file name and nothing else: no folders, no surprises, never empty.
fn safe_name(asked: &str) -> String {
    let cleaned: String = asked
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' })
        .take(80)
        .collect();
    let cleaned = cleaned.trim_matches(['.', '-']).to_string();
    if cleaned.is_empty() { "archivo".into() } else { cleaned }
}

/// The picture on the clipboard as PNG bytes, `None` when it holds none. This can take a
/// moment on Linux, where it asks `wl-paste` or `xclip`, so it runs off the window's thread.
#[cfg(windows)]
pub fn clipboard_picture() -> Option<Vec<u8>> {
    use clipboard_win::{formats, get_clipboard, register_format};
    // Screenshot tools and browsers put a PNG beside the bitmap; it keeps transparency.
    if let Some(png) = register_format("PNG")
        && let Ok(bytes) = get_clipboard::<Vec<u8>, _>(formats::RawData(png.get()))
        && bytes.starts_with(&[0x89, b'P', b'N', b'G'])
    {
        return Some(bytes);
    }
    let bmp: Vec<u8> = get_clipboard(formats::Bitmap).ok()?;
    bmp_to_png(&bmp)
}

/// The program and arguments that print the clipboard as `kind` (a MIME type), by whether the
/// desktop is Wayland.
#[cfg(any(not(windows), test))]
pub fn clipboard_reader(wayland: bool, kind: &str) -> (&'static str, Vec<String>) {
    let strings = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
    match wayland {
        true => ("wl-paste", strings(&["--no-newline", "--type", kind])),
        false => ("xclip", strings(&["-selection", "clipboard", "-target", kind, "-out"])),
    }
}

/// What the clipboard holds as `kind`, `None` when it holds none or the reader is missing; a
/// missing reader is said once.
#[cfg(not(windows))]
fn read_clipboard(kind: &str) -> Option<Vec<u8>> {
    let (program, args) = clipboard_reader(std::env::var_os("WAYLAND_DISPLAY").is_some(), kind);
    let ran = hangar_core::platform::command(program)
        .args(args)
        .stderr(std::process::Stdio::null())
        .output();
    match ran {
        Ok(out) if out.status.success() => Some(out.stdout),
        Ok(_) => None,
        Err(e) => {
            if hangar_core::platform::helpers::is_missing(&e) {
                hangar_core::platform::helpers::report_missing(program);
            }
            None
        }
    }
}

#[cfg(not(windows))]
pub fn clipboard_picture() -> Option<Vec<u8>> {
    read_clipboard("image/png").filter(|png| png.starts_with(&[0x89, b'P', b'N', b'G']))
}

/// Files copied in the file manager, for a paste that types their paths. Windows reads the
/// clipboard's file list; Linux asks `wl-paste` or `xclip` for `text/uri-list`.
#[cfg(windows)]
pub fn clipboard_files() -> Vec<PathBuf> {
    use clipboard_win::{formats, get_clipboard};
    get_clipboard::<Vec<String>, _>(formats::FileList)
        .map(|files| files.into_iter().map(PathBuf::from).collect())
        .unwrap_or_default()
}

#[cfg(not(windows))]
pub fn clipboard_files() -> Vec<PathBuf> {
    read_clipboard("text/uri-list")
        .map(|list| file_uris(&String::from_utf8_lossy(&list)))
        .unwrap_or_default()
}

/// The local files of a `text/uri-list`: one `file://` address per line, `%20` and the like
/// decoded, comments and other schemes left out.
#[cfg(any(not(windows), test))]
pub fn file_uris(list: &str) -> Vec<PathBuf> {
    list.lines()
        .filter_map(|line| line.trim().strip_prefix("file://"))
        .map(|rest| {
            let path = rest.strip_prefix("localhost").unwrap_or(rest);
            let bytes = path.as_bytes();
            let mut out = Vec::with_capacity(bytes.len());
            let mut at = 0;
            while at < bytes.len() {
                let hex = bytes.get(at + 1..at + 3).and_then(|h| std::str::from_utf8(h).ok());
                match (bytes[at], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
                    (b'%', Some(byte)) => {
                        out.push(byte);
                        at += 3;
                    }
                    (byte, _) => {
                        out.push(byte);
                        at += 1;
                    }
                }
            }
            PathBuf::from(String::from_utf8_lossy(&out).into_owned())
        })
        .collect()
}

/// A Windows bitmap (a `.bmp` file's bytes) as a PNG.
#[cfg(any(windows, test))]
pub fn bmp_to_png(bmp: &[u8]) -> Option<Vec<u8>> {
    let picture = image::load_from_memory_with_format(bmp, image::ImageFormat::Bmp).ok()?;
    let mut png = Vec::new();
    picture.write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(png)
}

const PICK_TITLE: &str = "Mandarle un archivo a la sesión";

/// The patterns a project logo may have, as `hangar_core::logo` reads them.
const IMAGES: [&str; 5] = ["*.png", "*.jpg", "*.jpeg", "*.webp", "*.svg"];

/// What the system's dialog asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    /// Any file, to send to a session.
    File,
    /// A picture for a project's logo.
    Image,
    /// A folder, opening at the given one when there is one.
    Folder(Option<PathBuf>),
}

/// The Linux file dialog to run: GNOME's `zenity`, else KDE's `kdialog`, by what `found` says
/// is installed. `None` when neither is.
#[cfg(test)]
pub fn linux_picker(found: impl Fn(&str) -> bool) -> Option<(&'static str, Vec<String>)> {
    linux_dialog(&Dialog::File, PICK_TITLE, found)
}

/// The Linux file dialog (`zenity`, else `kdialog`) for any kind of dialog, titled `title`.
#[cfg(any(not(windows), test))]
pub fn linux_dialog(
    kind: &Dialog,
    title: &str,
    found: impl Fn(&str) -> bool,
) -> Option<(&'static str, Vec<String>)> {
    if found("zenity") {
        let mut args = vec!["--file-selection".to_string(), format!("--title={title}")];
        match kind {
            Dialog::File => {}
            Dialog::Image => args.push(format!("--file-filter=Imágenes | {}", IMAGES.join(" "))),
            Dialog::Folder(start) => {
                args.push("--directory".into());
                // A trailing separator makes zenity open inside the folder, not beside it.
                if let Some(start) = start {
                    args.push(format!("--filename={}/", start.display()));
                }
            }
        }
        return Some(("zenity", args));
    }
    found("kdialog").then(|| {
        let mut args = vec!["--title".to_string(), title.to_string()];
        match kind {
            Dialog::File => args.extend(["--getopenfilename".into(), ".".into()]),
            Dialog::Image => args.extend([
                "--getopenfilename".into(),
                ".".into(),
                format!("{}|Imágenes", IMAGES.join(" ")),
            ]),
            Dialog::Folder(start) => args.extend([
                "--getexistingdirectory".into(),
                start.as_ref().map_or(".".into(), |s| s.display().to_string()),
            ]),
        }
        ("kdialog", args)
    })
}

/// The PowerShell script behind the Windows dialog: Windows Forms' own file or folder box.
#[cfg(any(windows, test))]
pub fn windows_script(kind: &Dialog, title: &str) -> String {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let setup = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; \
                 Add-Type -AssemblyName System.Windows.Forms;";
    match kind {
        Dialog::Folder(start) => {
            let at = start
                .as_ref()
                .map(|s| format!(" $d.SelectedPath = {};", quote(&s.display().to_string())))
                .unwrap_or_default();
            format!(
                "{setup} $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
                 $d.Description = {};{at} if ($d.ShowDialog() -eq 'OK') {{ $d.SelectedPath }}",
                quote(title)
            )
        }
        file => {
            let filter = match file {
                Dialog::Image => format!(" $d.Filter = 'Imágenes|{}';", IMAGES.join(";")),
                _ => String::new(),
            };
            format!(
                "{setup} $d = New-Object System.Windows.Forms.OpenFileDialog; \
                 $d.Title = {};{filter} if ($d.ShowDialog() -eq 'OK') {{ $d.FileName }}",
                quote(title)
            )
        }
    }
}

/// What the chat box says when no file dialog is installed.
#[cfg(any(not(windows), test))]
pub fn no_picker_message() -> String {
    use hangar_core::platform::helpers::helper;
    let package = |p: &str| helper(p).map_or(String::new(), |h| h.apt.to_string());
    format!(
        "no hay un selector de archivos: instalá {} (GNOME) o {} (KDE) con apt o dnf",
        package("zenity"),
        package("kdialog")
    )
}

/// Asks for a file with the system's own dialog; `Ok(None)` when he cancels. It waits for
/// him, so it runs off the window's thread.
pub fn pick_file() -> Result<Option<PathBuf>, String> {
    pick(&Dialog::File, PICK_TITLE)
}

/// Asks for what `kind` names with the system's own dialog, titled `title`; `Ok(None)` when
/// he cancels.
pub fn pick(kind: &Dialog, title: &str) -> Result<Option<PathBuf>, String> {
    #[cfg(windows)]
    let (program, args): (&str, Vec<String>) = (
        "powershell",
        vec!["-NoProfile".into(), "-STA".into(), "-Command".into(), windows_script(kind, title)],
    );
    #[cfg(not(windows))]
    let (program, args) =
        linux_dialog(kind, title, hangar_core::platform::in_path).ok_or_else(no_picker_message)?;
    let out = hangar_core::platform::command(program)
        .args(&args)
        .output()
        .map_err(|e| format!("no pude abrir el selector de archivos ({program}: {e})"))?;
    let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!picked.is_empty()).then(|| PathBuf::from(picked)))
}

/// Opens a file at a line in VS Code when a line is named and VS Code starts; anything else
/// opens with the system's own program for it, which has no way to be told a line.
// Tests record the opening in `terminal::OUTSIDE` instead of starting VS Code.
#[cfg_attr(test, allow(dead_code))]
pub fn open_at(path: &Path, line: Option<u32>, column: Option<u32>) -> io::Result<()> {
    if let Some(line) = line {
        let programs = hangar_core::platform::outside_programs(hangar_core::platform::Os::CURRENT);
        let (_, editor, _) = programs[0];
        if let Some(args) = goto_args(editor, path, line, column)
            && hangar_core::platform::command(editor).args(args).spawn().is_ok()
        {
            return Ok(());
        }
    }
    super::media::open_with_system(path)
}

/// How `editor` is told to open `path` at a line: VS Code and VSCodium take `--goto`, Zed takes
/// the place alone. `None` for an editor with no known way, which opens the file plainly.
pub fn goto_args(editor: &str, path: &Path, line: u32, column: Option<u32>) -> Option<Vec<String>> {
    let at = match column {
        Some(column) => format!("{}:{line}:{column}", path.display()),
        None => format!("{}:{line}", path.display()),
    };
    match editor {
        "code" | "code.cmd" | "codium" => Some(vec!["--goto".into(), at]),
        "zed" => Some(vec![at]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paste_is_saved_once_under_pastes_by_what_it_holds() {
        let state = std::env::temp_dir().join(format!("hangar-paste-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        let json = "{\"a\": [1, 2, 3]}";
        let path = save_paste(&state, json).expect("written");
        assert_eq!(path.parent(), Some(state.join("pastes").as_path()));
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("json"));
        assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some(json));
        assert_eq!(save_paste(&state, json).ok(), Some(path), "the same paste, the same file");
        let log = save_paste(&state, "texto").expect("written");
        assert_eq!(log.extension().and_then(|e| e.to_str()), Some("txt"));
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn a_uri_list_gives_its_local_files_decoded() {
        let list = "# copied
file:///home/k/a%20b.png
https://x.io
file://localhost/tmp/c.txt
";
        assert_eq!(
            file_uris(list),
            [PathBuf::from("/home/k/a b.png"), PathBuf::from("/tmp/c.txt")]
        );
        assert!(file_uris("").is_empty());
    }

    #[test]
    fn the_linux_clipboard_is_read_with_the_desktop_s_own_tool() {
        let (program, args) = clipboard_reader(true, "image/png");
        assert_eq!(
            (program, args),
            ("wl-paste", vec!["--no-newline".into(), "--type".into(), "image/png".into()])
        );
        let (program, args) = clipboard_reader(false, "text/uri-list");
        assert_eq!(program, "xclip");
        assert_eq!(args, ["-selection", "clipboard", "-target", "text/uri-list", "-out"]);
    }

    #[test]
    fn the_file_picker_is_zenity_then_kdialog_then_a_message() {
        let (program, args) = linux_picker(|p| p == "zenity" || p == "kdialog").unwrap();
        assert_eq!(program, "zenity");
        assert_eq!(args, ["--file-selection", "--title=Mandarle un archivo a la sesión"]);
        let (program, args) = linux_picker(|p| p == "kdialog").unwrap();
        assert_eq!(program, "kdialog");
        assert_eq!(args, ["--title", "Mandarle un archivo a la sesión", "--getopenfilename", "."]);
        assert!(linux_picker(|_| false).is_none());
        assert_eq!(
            no_picker_message(),
            "no hay un selector de archivos: instalá zenity (GNOME) o kdialog (KDE) con apt o dnf"
        );
    }

    #[test]
    fn the_logo_and_folder_dialogs_ask_for_pictures_and_folders() {
        let both = |p: &str| p == "zenity" || p == "kdialog";
        let kde = |p: &str| p == "kdialog";
        let (_, args) = linux_dialog(&Dialog::Image, "Logo", both).unwrap();
        let filter = "--file-filter=Imágenes | *.png *.jpg *.jpeg *.webp *.svg";
        assert_eq!(args, ["--file-selection", "--title=Logo", filter]);
        let (_, args) = linux_dialog(&Dialog::Image, "Logo", kde).unwrap();
        let kde_filter = "*.png *.jpg *.jpeg *.webp *.svg|Imágenes";
        assert_eq!(args[2..], ["--getopenfilename", ".", kde_filter]);
        let start = Some(PathBuf::from("/home/k/code"));
        let (_, args) = linux_dialog(&Dialog::Folder(start.clone()), "Repo", both).unwrap();
        let expected =
            ["--file-selection", "--title=Repo", "--directory", "--filename=/home/k/code/"];
        assert_eq!(args, expected);
        let (_, args) = linux_dialog(&Dialog::Folder(start), "Repo", kde).unwrap();
        assert_eq!(args, ["--title", "Repo", "--getexistingdirectory", "/home/k/code"]);
        let (_, args) = linux_dialog(&Dialog::Folder(None), "Repo", kde).unwrap();
        assert_eq!(args[3], ".");
        let folder = windows_script(&Dialog::Folder(Some(PathBuf::from(r"C:\it's"))), "Repo");
        assert!(folder.contains("FolderBrowserDialog"), "{folder}");
        assert!(folder.contains(r"$d.SelectedPath = 'C:\it''s';"), "{folder}");
        assert!(folder.contains("$d.Description = 'Repo';"), "{folder}");
        let image = windows_script(&Dialog::Image, "Logo");
        assert!(image.contains("OpenFileDialog") && image.contains("*.png;*.jpg"), "{image}");
        assert!(!windows_script(&Dialog::File, "x").contains("Filter"));
    }

    #[test]
    fn a_line_opens_in_editors_that_take_one() {
        let path = Path::new("/h/a.rs");
        assert_eq!(goto_args("code", path, 3, Some(4)).unwrap(), ["--goto", "/h/a.rs:3:4"]);
        assert_eq!(goto_args("codium", path, 3, None).unwrap(), ["--goto", "/h/a.rs:3"]);
        assert_eq!(goto_args("zed", path, 3, None).unwrap(), ["/h/a.rs:3"]);
        assert_eq!(goto_args("gvim", path, 3, None), None);
    }

    #[test]
    fn a_picked_file_is_copied_and_named_to_the_agent() {
        let state = std::env::temp_dir().join(format!("hangar-next-attach-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        std::fs::create_dir_all(&state).unwrap();
        let doc = state.join("mi plan (v2).pdf");
        std::fs::write(&doc, b"%PDF-1.7").unwrap();
        let (copy, picture) = save_file(&state, &doc).unwrap();
        assert!(!picture);
        assert!(copy.starts_with(state.join("phone-uploads")));
        assert!(copy.to_string_lossy().ends_with("-mi-plan--v2-.pdf"), "{}", copy.display());
        assert_eq!(std::fs::read(&copy).unwrap(), b"%PDF-1.7");
        let shot = state.join("a.png");
        std::fs::write(&shot, [0x89, b'P', b'N', b'G', 0, 0]).unwrap();
        let (copy, picture) = save_file(&state, &shot).unwrap();
        assert!(picture && copy.starts_with(state.join("phone-images")));
        let clip = save_clip(&state, b"png").unwrap();
        assert!(clip.starts_with(state.join("clips")));
        assert!(
            crate::app::terminal::paste::is_picture(&clip)
                && crate::app::terminal::paste::is_picture(&copy)
        );
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn a_bitmap_becomes_a_png() {
        // A 1x1 red bitmap: file header, info header, one padded pixel row.
        let mut bmp = vec![b'B', b'M'];
        bmp.extend(58u32.to_le_bytes());
        bmp.extend([0; 4]);
        bmp.extend(54u32.to_le_bytes());
        bmp.extend(40u32.to_le_bytes());
        bmp.extend(1i32.to_le_bytes());
        bmp.extend(1i32.to_le_bytes());
        bmp.extend(1u16.to_le_bytes());
        bmp.extend(24u16.to_le_bytes());
        bmp.extend([0; 24]);
        bmp.extend([0, 0, 255, 0]);
        let png = bmp_to_png(&bmp).expect("a valid bitmap converts");
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(bmp_to_png(b"not a bitmap").is_none());
    }
}
