//! Free chats: Claude sessions that belong to no project.
//!
//! Each chat is a folder of its own under the chats folder (`~/hangar-chats` by default), so
//! `claude --continue` in that folder always finds that chat's conversation and nothing else.
//! They are plain folders, never repositories, which keeps them out of every git flow.
//!
//! GTK-free, so naming and listing are unit tested. The dialogs live in `app.rs`.

use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};

/// What the session list and the palette call the group these sessions fall under.
pub const GROUP: &str = "chats";

/// The longest folder name a chat gets; a sentence typed as a name stays readable as a path.
const MAX_SLUG: usize = 60;

/// The folder name for a chat called `name`, or nothing when no usable character is left.
///
/// Lowercase ASCII letters, digits and single dashes only: the name becomes a path, and a path
/// with `..`, slashes or spaces in it is a path someone has to quote or could escape with.
pub fn slug(name: &str) -> Option<String> {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        let plain = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c if c.is_ascii_alphanumeric() => c,
            _ => '-',
        };
        if plain == '-' && (out.is_empty() || out.ends_with('-')) {
            continue;
        }
        out.push(plain);
    }
    out.truncate(MAX_SLUG);
    let out = out.trim_end_matches('-').to_string();
    (!out.is_empty()).then_some(out)
}

/// The name shown for a chat whose folder is `slug`, when nobody typed one in this run.
pub fn title(slug: &str) -> String {
    slug.replace('-', " ")
}

/// Whether a session started in `cwd` is a free chat.
pub fn is_chat(dir: &Path, cwd: &Path) -> bool {
    cwd.strip_prefix(dir).is_ok_and(|rest| rest.components().next().is_some())
}

/// The chats folder of an account: `base` for the personal one, and the sibling
/// `<base>-<profile>` for any other, so the conversations of two accounts never share a folder.
pub fn dir_for(base: &Path, profile: Option<&str>) -> PathBuf {
    let Some(profile) = profile.and_then(slug) else { return base.to_path_buf() };
    let name = base.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    base.with_file_name(format!("{name}-{profile}"))
}

/// Whether `folder` is `base` or one of its `<base>-<profile>` siblings.
fn is_root(base: &Path, folder: &Path) -> bool {
    let (Some(name), Some(base_name)) = (folder.file_name(), base.file_name()) else {
        return false;
    };
    let (name, base_name) = (name.to_string_lossy(), base_name.to_string_lossy());
    folder.parent() == base.parent()
        && (name == base_name
            || name.strip_prefix(&format!("{base_name}-")).is_some_and(|p| !p.is_empty()))
}

/// Whether a session started in `cwd` is a free chat of any account.
pub fn is_any_chat(base: &Path, cwd: &Path) -> bool {
    cwd.ancestors().skip(1).any(|root| is_root(base, root) && is_chat(root, cwd))
}

/// Every chat folder of every account, sorted by path.
pub fn list_all(base: &Path) -> Vec<PathBuf> {
    let mut roots = vec![base.to_path_buf()];
    if let Some(parent) = base.parent()
        && let Ok(entries) = fs::read_dir(parent)
    {
        let siblings =
            entries.flatten().map(|e| e.path()).filter(|p| p != base && is_root(base, p));
        roots.extend(siblings);
    }
    let mut found: Vec<PathBuf> = roots.iter().flat_map(|root| list(root)).collect();
    found.sort();
    found
}

/// Every chat folder, sorted by name. A missing chats folder means no chats yet.
pub fn list(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    found.sort();
    found
}

/// Creates the folder for a new chat called `name` and returns it.
///
/// A taken name is refused rather than reused: "nuevo chat" opening an old conversation would
/// surprise him, and reopening one is what the list of existing chats is for.
pub fn create(dir: &Path, name: &str) -> Result<PathBuf> {
    let Some(folder) = slug(name) else {
        bail!("ese nombre no sirve, probá con letras o números")
    };
    let path = dir.join(folder);
    if path.exists() {
        bail!("ya existe un chat con ese nombre");
    }
    fs::create_dir_all(&path).with_context(|| format!("no se pudo crear {}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hangar-chats-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_name_becomes_a_lowercase_folder_name_without_accents() {
        assert_eq!(
            slug("Grabar videos con Playwright").as_deref(),
            Some("grabar-videos-con-playwright")
        );
        assert_eq!(slug("Investigación  Año / Señal!").as_deref(), Some("investigacion-ano-senal"));
        assert_eq!(slug("  --sistema__pc-- ").as_deref(), Some("sistema-pc"));
    }

    #[test]
    fn a_name_with_nothing_usable_has_no_folder() {
        assert_eq!(slug(""), None);
        assert_eq!(slug("   "), None);
        assert_eq!(slug("../../"), None);
        assert_eq!(slug("¿¡!?"), None);
    }

    #[test]
    fn a_long_name_is_cut_without_a_trailing_dash() {
        let long = "palabra ".repeat(20);
        let made = slug(&long).unwrap_or_default();
        assert!(made.len() <= MAX_SLUG, "{made}");
        assert!(!made.ends_with('-'), "{made}");
        assert!(made.starts_with("palabra-palabra"));
    }

    #[test]
    fn a_folder_name_reads_back_as_words() {
        assert_eq!(title("grabar-videos-con-audio"), "grabar videos con audio");
    }

    #[test]
    fn only_folders_inside_the_chats_folder_are_chats() {
        let dir = Path::new("/home/k/hangar-chats");
        assert!(is_chat(dir, Path::new("/home/k/hangar-chats/videos")));
        assert!(is_chat(dir, Path::new("/home/k/hangar-chats/videos/sub")));
        assert!(!is_chat(dir, Path::new("/home/k/hangar-chats")));
        assert!(!is_chat(dir, Path::new("/home/k/hangar-chats-otro/videos")));
        assert!(!is_chat(dir, Path::new("/home/k/orca/hangar")));
    }

    #[test]
    fn each_account_gets_its_own_chats_folder() {
        let base = Path::new("/home/k/hangar-chats");
        assert_eq!(dir_for(base, None), base);
        assert_eq!(dir_for(base, Some("work")), Path::new("/home/k/hangar-chats-work"));
        assert_eq!(dir_for(base, Some("../x")), Path::new("/home/k/hangar-chats-x"));
        assert_eq!(dir_for(base, Some("")), base);
    }

    #[test]
    fn chats_of_every_account_are_chats() {
        let base = Path::new("/home/k/hangar-chats");
        assert!(is_any_chat(base, Path::new("/home/k/hangar-chats/videos")));
        assert!(is_any_chat(base, Path::new("/home/k/hangar-chats-work/deploy")));
        assert!(is_any_chat(base, Path::new("/home/k/hangar-chats-work/deploy/sub")));
        assert!(!is_any_chat(base, Path::new("/home/k/hangar-chats-work")));
        assert!(!is_any_chat(base, Path::new("/home/k/hangar-chats-/x")));
        assert!(!is_any_chat(base, Path::new("/home/k/hangar-chatsx/x")));
        assert!(!is_any_chat(base, Path::new("/home/k/code/hangar-chats-work/x")));
    }

    #[test]
    fn listing_all_takes_every_accounts_folder() {
        let root = scratch("all");
        let base = root.join("hangar-chats");
        for dir in ["hangar-chats/alfa", "hangar-chats-work/beta", "otro/gamma"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        assert_eq!(list_all(&base), vec![base.join("alfa"), root.join("hangar-chats-work/beta")]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn listing_returns_chat_folders_sorted_and_skips_files_and_hidden_ones() {
        let dir = scratch("list");
        assert!(list(&dir).is_empty(), "a missing folder lists nothing");
        for name in ["zeta", "alfa", ".oculto"] {
            fs::create_dir_all(dir.join(name)).unwrap();
        }
        fs::write(dir.join("nota.txt"), "x").unwrap();
        assert_eq!(list(&dir), vec![dir.join("alfa"), dir.join("zeta")]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn creating_a_chat_makes_its_folder_and_refuses_a_taken_name() {
        let dir = scratch("create");
        let made = create(&dir, "Demos con audio").unwrap();
        assert_eq!(made, dir.join("demos-con-audio"));
        assert!(made.is_dir());
        let again = create(&dir, "demos con AUDIO").unwrap_err().to_string();
        assert!(again.contains("ya existe"), "{again}");
        let empty = create(&dir, "  ").unwrap_err().to_string();
        assert!(empty.contains("nombre"), "{empty}");
        let _ = fs::remove_dir_all(&dir);
    }
}
