//! What a session is sent for files handed to it: pasted with Ctrl+V, Shift+Insert or
//! "Pegar", copied in the file manager, dropped on the window, or attached in chat mode.
//!
//! Claude Code turns a picture into `[Image #N]` only when its path arrives inside a bracketed
//! paste: typed key by key, the same path stays text. Tried on Claude Code 2.1.332 in a
//! ConPTY: `ESC[200~"C:\…\a.png"ESC[201~` shows `[Image #1]`, two quoted paths in one paste
//! (apart by a space or a line break) show two, and a PDF's path stays text. Any other file
//! goes as an `@"path"` mention, which Claude Code reads into the message when it is sent.
//! A shell gets each path quoted for it, as before.

use std::path::{Path, PathBuf};

use hangar_core::platform::Os;
use hangar_core::terminal::keys;

/// The pictures Claude Code's paste reads; any other file goes as a mention.
const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// Whether Claude Code takes `path` as a picture: by its extension, as Claude Code decides.
pub fn is_picture(path: &Path) -> bool {
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    extension.is_some_and(|e| PICTURES.contains(&e.as_str()))
}

/// What Claude Code at its prompt is sent for `paths`: one bracketed paste with every picture,
/// each quoted, then one with an `@"path"` mention for every other file and a space after
/// them. Empty for no paths.
pub fn for_claude(paths: &[PathBuf]) -> Vec<u8> {
    let (pictures, files): (Vec<&PathBuf>, Vec<&PathBuf>) =
        paths.iter().partition(|p| is_picture(p));
    let mut out = Vec::new();
    if !pictures.is_empty() {
        let quoted: Vec<String> = pictures.iter().map(|p| quoted(p)).collect();
        out.extend(keys::paste(&quoted.join(" "), true));
    }
    if !files.is_empty() {
        let mentions: Vec<String> = files.iter().map(|p| mention(p)).collect();
        out.extend(keys::paste(&format!("{} ", mentions.join(" ")), true));
    }
    out
}

/// What a shell is sent for one path: quoted for this system's shell, then a space; nothing
/// is sent with it. A path that no quoting keeps literal in every shell the session may run is
/// not typed at all: empty.
pub fn for_shell(path: &Path, os: Os) -> String {
    match hangar_core::platform::typed_path(&path.to_string_lossy(), os) {
        Some(typed) => format!("{typed} "),
        None => {
            eprintln!("hangar: not typing {}: no quoting is safe in every shell", path.display());
            String::new()
        }
    }
}

/// A picture's path the way Claude Code's paste unquotes it: double quotes, or single ones
/// around a path that holds a double quote.
fn quoted(path: &Path) -> String {
    let path = path.to_string_lossy();
    match path.contains('"') {
        true => format!("'{path}'"),
        false => format!("\"{path}\""),
    }
}

/// A file as Claude Code mentions it: `@"path"`, or `@path` when the path holds a double
/// quote, which the quoted form cannot carry.
fn mention(path: &Path) -> String {
    let path = path.to_string_lossy();
    match path.contains('"') {
        true => format!("@{path}"),
        false => format!("@\"{path}\""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "\x1b[200~";
    const END: &str = "\x1b[201~";

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).expect("utf-8")
    }

    #[test]
    fn pictures_are_known_by_their_extension_in_any_case() {
        for name in ["a.png", "b.JPG", "c.jpeg", "d.gif", "e.WebP"] {
            assert!(is_picture(Path::new(name)), "{name}");
        }
        for name in ["plan.pdf", "notes.txt", "shot.bmp", "png", "folder/"] {
            assert!(!is_picture(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn a_picture_goes_to_claude_as_a_bracketed_paste_of_its_quoted_path() {
        let sent = text(for_claude(&[PathBuf::from(r"C:\Users\K B\clips\1.png")]));
        assert_eq!(sent, format!("{START}\"C:\\Users\\K B\\clips\\1.png\"{END}"));
        let sent = text(for_claude(&[PathBuf::from("/home/k/a b.png")]));
        assert_eq!(sent, format!("{START}\"/home/k/a b.png\"{END}"));
    }

    #[test]
    fn several_pictures_share_one_paste_and_other_files_go_as_mentions_after_them() {
        let paths = [
            PathBuf::from("/s/one.png"),
            PathBuf::from("/s/plan.pdf"),
            PathBuf::from("/s/two.jpg"),
            PathBuf::from("/s/notes.txt"),
        ];
        let sent = text(for_claude(&paths));
        assert_eq!(
            sent,
            format!(
                "{START}\"/s/one.png\" \"/s/two.jpg\"{END}{START}@\"/s/plan.pdf\" @\"/s/notes.txt\" {END}"
            )
        );
    }

    #[test]
    fn a_path_with_a_double_quote_keeps_working_and_nothing_is_sent_for_no_paths() {
        let sent = text(for_claude(&[PathBuf::from("/s/say \"hi\".png")]));
        assert_eq!(sent, format!("{START}'/s/say \"hi\".png'{END}"));
        let sent = text(for_claude(&[PathBuf::from("/s/\"x\".pdf")]));
        assert_eq!(sent, format!("{START}@/s/\"x\".pdf {END}"));
        assert!(for_claude(&[]).is_empty());
    }

    #[test]
    fn an_escape_in_a_path_cannot_end_the_paste() {
        let sent = text(for_claude(&[PathBuf::from("/s/\x1b[201~rm.png")]));
        assert_eq!(sent.matches(END).count(), 1, "{sent:?}");
    }

    #[test]
    fn a_shell_gets_the_path_quoted_for_it_and_a_space() {
        assert_eq!(
            for_shell(Path::new("/s/a b.png"), Os::Unix),
            "'/s/a b.png' ",
            "a path with a space must arrive as one argument"
        );
        assert_eq!(for_shell(Path::new(r"C:\s\a.png"), Os::Windows), "\"C:/s/a.png\" ");
        assert_eq!(
            for_shell(Path::new(r"C:\s\x'$(calc)'.png"), Os::Windows),
            "",
            "a path no shell reads the same way is not typed"
        );
    }
}
