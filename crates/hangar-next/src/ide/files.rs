//! What the explorer does to files, as the GTK window's explorer does it: a new file or
//! folder, a rename, a copy beside the original, a delete, opening outside Hangar, and the
//! folders left open, kept per worktree. Plain functions on the disk, so they are tested
//! without a window; the client writes directly because it runs on the same machine as the
//! daemon, whose watcher then tells every view.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The name being typed in the explorer's inline box, and what it will make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pending {
    /// A new file in this folder, relative to the worktree ("" is its root).
    NewFile(String),
    NewFolder(String),
    /// A new name for this file or folder.
    Rename(String),
}

impl Pending {
    /// What the box starts with: the current name for a rename.
    pub fn seed(&self) -> String {
        match self {
            Pending::Rename(rel) => rel.rsplit('/').next().unwrap_or(rel).to_string(),
            _ => String::new(),
        }
    }
}

/// How many characters a rename preselects: the stem, so changing `.ts` to `.tsx` does not
/// retype the name. A dotfile such as `.env` is all stem.
pub fn stem_chars(name: &str) -> usize {
    match name.rfind('.') {
        Some(at) if at > 0 => name[..at].chars().count(),
        _ => name.chars().count(),
    }
}

fn join(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').filter(|p| !p.is_empty()).fold(root.to_path_buf(), |path, p| path.join(p))
}

/// Makes what the box asked for. Gives the file to open afterwards, if any.
pub fn commit(root: &Path, pending: &Pending, name: &str) -> Result<Option<PathBuf>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    // Nothing outside the worktree: a name with `..` or a leading slash is refused.
    let parts: Vec<&str> = name.split(['/', '\\']).collect();
    if name.starts_with(['/', '\\']) || name.contains(':') || parts.contains(&"..") {
        return Err("Tiene que ser un nombre dentro del worktree".into());
    }
    let name = parts.join("/");
    match pending {
        Pending::NewFile(dir) => {
            let path = join(&join(root, dir), &name);
            if path.exists() {
                return Err("Ese archivo ya existe".into());
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
            }
            std::fs::write(&path, "").map_err(|e| format!("No se pudo crear: {e}"))?;
            Ok(Some(path))
        }
        Pending::NewFolder(dir) => std::fs::create_dir_all(join(&join(root, dir), &name))
            .map(|()| None)
            .map_err(|e| format!("No se pudo crear la carpeta: {e}")),
        Pending::Rename(rel) => {
            let path = join(root, rel);
            let target = path.parent().map(|p| join(p, &name)).unwrap_or_else(|| join(root, &name));
            if target == path {
                return Ok(None);
            }
            if target.exists() {
                return Err("Ya existe algo con ese nombre".into());
            }
            std::fs::rename(&path, &target).map_err(|e| format!("No se pudo renombrar: {e}"))?;
            Ok((!target.is_dir()).then_some(target))
        }
    }
}

/// Copies a file beside itself as `name copia.ext`, `name copia 2.ext`, ..., and gives the
/// copy, so duplicating twice never overwrites the first copy.
pub fn duplicate(source: &Path) -> Result<PathBuf, String> {
    let parent = source.parent().ok_or("Ese archivo no tiene carpeta")?;
    let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let extension =
        source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let target = (1..100)
        .map(|n| {
            let suffix = if n == 1 { " copia".to_string() } else { format!(" copia {n}") };
            parent.join(format!("{stem}{suffix}{extension}"))
        })
        .find(|candidate| !candidate.exists())
        .ok_or("Ya hay demasiadas copias de ese archivo")?;
    std::fs::copy(source, &target).map_err(|e| format!("No se pudo duplicar: {e}"))?;
    Ok(target)
}

/// Deletes a file, or a folder with everything in it.
pub fn delete(path: &Path) -> Result<(), String> {
    let result =
        if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    result.map_err(|e| format!("No se pudo borrar: {e}"))
}

/// The two lines of the delete confirmation.
pub fn delete_question(path: &Path) -> (String, &'static str) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let detail = if path.is_dir() {
        "Se borra la carpeta y todo lo que tiene adentro. No se puede deshacer."
    } else {
        "No se puede deshacer."
    };
    (format!("¿Borrar «{name}»?"), detail)
}

/// Opens a file or folder with the system's own application: the file manager for a folder.
/// A program or a script is refused rather than run.
pub fn open_outside(path: &Path) -> Result<(), String> {
    crate::chat::media::open_with_system(path)
        .map_err(|e| crate::chat::media::open_failure(path, &e))
}

/// The folders left open in each worktree's explorer, in one file of the window's state.
pub fn load_expanded(file: &Path, worktree: &Path) -> BTreeSet<String> {
    read_all(file).remove(&worktree.display().to_string()).unwrap_or_default()
}

pub fn save_expanded(file: &Path, worktree: &Path, open: &BTreeSet<String>) -> Result<(), String> {
    let mut all = read_all(file);
    let key = worktree.display().to_string();
    if open.is_empty() {
        all.remove(&key);
    } else {
        all.insert(key, open.clone());
    }
    let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(file, text).map_err(|e| e.to_string())
}

/// The side panel's width as last dragged, kept for every code view.
pub fn load_width(file: &Path) -> Option<f32> {
    let text = std::fs::read_to_string(file).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value.get("side_width")?.as_f64().map(|w| w as f32)
}

pub fn save_width(file: &Path, width: f32) {
    let text = serde_json::json!({ "side_width": width }).to_string();
    let written = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(file, text));
    if let Err(e) = written {
        eprintln!("hangar-next: could not keep the side panel's width: {e}");
    }
}

fn read_all(file: &Path) -> BTreeMap<String, BTreeSet<String>> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hangar-next-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).expect("scratch dir");
        std::fs::write(dir.join("src/cart.ts"), "x").expect("file");
        dir
    }

    #[test]
    fn a_new_file_and_folder_land_in_their_folder_and_names_stay_inside() {
        let root = scratch("new");
        let made = commit(&root, &Pending::NewFile("src".into()), " util/money.ts ");
        assert_eq!(made, Ok(Some(root.join("src/util/money.ts"))));
        assert!(root.join("src/util/money.ts").is_file());
        assert_eq!(commit(&root, &Pending::NewFolder(String::new()), "docs"), Ok(None));
        assert!(root.join("docs").is_dir());
        assert_eq!(
            commit(&root, &Pending::NewFile("src".into()), "cart.ts"),
            Err("Ese archivo ya existe".into())
        );
        for bad in ["../out.ts", "/etc/x", "a/../../b"] {
            assert_eq!(
                commit(&root, &Pending::NewFile("src".into()), bad),
                Err("Tiene que ser un nombre dentro del worktree".into()),
                "{bad}"
            );
        }
        assert_eq!(commit(&root, &Pending::NewFile("src".into()), "   "), Ok(None));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_rename_keeps_the_folder_refuses_a_taken_name_and_preselects_the_stem() {
        let root = scratch("rename");
        std::fs::write(root.join("src/types.ts"), "").expect("file");
        let pending = Pending::Rename("src/cart.ts".into());
        assert_eq!(pending.seed(), "cart.ts");
        assert_eq!(stem_chars("cart.ts"), 4);
        assert_eq!(stem_chars(".env"), 4);
        assert_eq!(stem_chars("año.rs"), 3);
        assert_eq!(
            commit(&root, &pending, "types.ts"),
            Err("Ya existe algo con ese nombre".into())
        );
        assert_eq!(commit(&root, &pending, "cart.tsx"), Ok(Some(root.join("src/cart.tsx"))));
        assert!(!root.join("src/cart.ts").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn duplicating_twice_makes_two_copies_and_delete_removes_folders_too() {
        let root = scratch("dup");
        let source = root.join("src/cart.ts");
        assert_eq!(duplicate(&source), Ok(root.join("src/cart copia.ts")));
        assert_eq!(duplicate(&source), Ok(root.join("src/cart copia 2.ts")));
        let (question, detail) = delete_question(&root.join("src"));
        assert_eq!(question, "¿Borrar «src»?");
        assert!(detail.starts_with("Se borra la carpeta"));
        assert_eq!(delete(&root.join("src")), Ok(()));
        assert!(!root.join("src").exists());
        assert!(delete(&root.join("src")).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn open_folders_are_kept_per_worktree() {
        let root = scratch("expanded");
        let file = root.join("state/explorer.json");
        let open: BTreeSet<String> = ["src".to_string(), "src/app".into()].into();
        save_expanded(&file, Path::new("/w/one"), &open).expect("save");
        save_expanded(&file, Path::new("/w/two"), &["lib".to_string()].into()).expect("save");
        assert_eq!(load_expanded(&file, Path::new("/w/one")), open);
        assert!(load_expanded(&file, Path::new("/w/none")).is_empty());
        save_expanded(&file, Path::new("/w/one"), &BTreeSet::new()).expect("save");
        assert!(load_expanded(&file, Path::new("/w/one")).is_empty());
        assert_eq!(load_expanded(&file, Path::new("/w/two")).len(), 1);
        let width = root.join("state/code-view.json");
        assert_eq!(load_width(&width), None);
        save_width(&width, 333.0);
        assert_eq!(load_width(&width), Some(333.0));
        let _ = std::fs::remove_dir_all(root);
    }
}
