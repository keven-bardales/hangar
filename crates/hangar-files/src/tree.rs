//! The explorer tree as a flat list of visible rows, so a client binds it to a virtualized
//! list and draws only the rows on screen, whatever the size of the worktree.
//!
//! The model does no I/O: it says which folders it is missing (`missing`), the caller reads
//! them off its drawing thread with `hangar_core::files::read_dir` and hands them back
//! (`insert_dir`). Expanding a folder changes one set and re-flattens; nothing is torn down.

use crate::index::FileIndex;
use hangar_core::files::{Change, Entry, change_marks};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// One visible row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The entry the row opens or expands: for a merged chain, its deepest folder.
    pub path: PathBuf,
    /// The name shown; `src/app/core` when single-child folders were merged into one row.
    pub label: String,
    /// The folders merged into this row above `path`, outermost first.
    pub merged: Vec<PathBuf>,
    pub depth: u32,
    pub is_dir: bool,
    pub expanded: bool,
    /// The git mark, rolled up into folders.
    pub change: Option<Change>,
    /// Ignored by git, drawn greyed.
    pub ignored: bool,
    /// An expanded folder whose entries have not been read yet.
    pub loading: bool,
}

pub struct Tree {
    root: PathBuf,
    expanded: HashSet<PathBuf>,
    dirs: HashMap<PathBuf, Vec<Entry>>,
    marks: HashMap<PathBuf, Change>,
    /// Merge folders that hold a single folder into one row, as VS Code's compact folders do.
    pub compact: bool,
}

impl Tree {
    pub fn new(root: &Path) -> Tree {
        Tree {
            root: root.to_path_buf(),
            expanded: HashSet::new(),
            dirs: HashMap::new(),
            marks: HashMap::new(),
            compact: true,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Restores the folders a saved config had open.
    pub fn set_expanded(&mut self, dirs: impl IntoIterator<Item = PathBuf>) {
        self.expanded = dirs.into_iter().collect();
    }

    pub fn expanded(&self) -> impl Iterator<Item = &PathBuf> {
        self.expanded.iter()
    }

    /// The git status of the worktree, keyed by absolute path, as `hangar_core::files::changes`
    /// returns it.
    pub fn set_changes(&mut self, changes: &HashMap<PathBuf, Change>) {
        self.marks = change_marks(&self.root, changes);
    }

    pub fn insert_dir(&mut self, dir: PathBuf, entries: Vec<Entry>) {
        self.dirs.insert(dir, entries);
    }

    /// Forgets a folder's entries after a file-system event inside it, so it is read again.
    pub fn invalidate(&mut self, dir: &Path) {
        self.dirs.remove(dir);
    }

    /// Opens or closes a row. Closing a merged row closes every folder in it.
    pub fn toggle(&mut self, row: &Row) {
        if !row.is_dir {
            return;
        }
        if row.expanded {
            self.expanded.remove(&row.path);
            for dir in &row.merged {
                self.expanded.remove(dir);
            }
        } else {
            self.expanded.insert(row.path.clone());
        }
    }

    pub fn collapse_all(&mut self) {
        self.expanded.clear();
    }

    /// Expands every folder above a file, so opening it shows where it lives.
    pub fn reveal(&mut self, file: &Path) {
        let mut cursor = file.parent();
        while let Some(dir) = cursor {
            if dir == self.root || !dir.starts_with(&self.root) {
                break;
            }
            self.expanded.insert(dir.to_path_buf());
            cursor = dir.parent();
        }
    }

    /// Folders that would be drawn open but have not been read: the root, then each expanded
    /// folder reachable from it.
    pub fn missing(&self) -> Vec<PathBuf> {
        let mut missing = Vec::new();
        self.visit(&self.root, 0, None, &mut |_| {}, &mut missing);
        missing
    }

    /// The visible rows, top to bottom.
    pub fn rows(&self, index: Option<&FileIndex>) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut missing = Vec::new();
        self.visit(&self.root, 0, index, &mut |row| rows.push(row), &mut missing);
        rows
    }

    fn visit(
        &self,
        dir: &Path,
        depth: u32,
        index: Option<&FileIndex>,
        emit: &mut dyn FnMut(Row),
        missing: &mut Vec<PathBuf>,
    ) {
        let Some(entries) = self.dirs.get(dir) else {
            missing.push(dir.to_path_buf());
            return;
        };
        for entry in entries {
            let mut path = entry.path.clone();
            let mut label = entry.name.clone();
            let mut merged = Vec::new();
            if entry.is_dir && self.compact {
                while let Some([only]) = self.dirs.get(&path).map(Vec::as_slice)
                    && only.is_dir
                {
                    merged.push(path.clone());
                    path = only.path.clone();
                    label = format!("{label}/{}", only.name);
                }
            }
            let expanded = entry.is_dir
                && (self.expanded.contains(&path)
                    || merged.iter().any(|d| self.expanded.contains(d)));
            let loading = expanded && !self.dirs.contains_key(&path);
            let change = self
                .marks
                .get(&path)
                .or_else(|| merged.first().and_then(|d| self.marks.get(d)))
                .copied();
            let ignored = index.is_some_and(|i| i.is_ignored(&path, entry.is_dir));
            emit(Row {
                path: path.clone(),
                label,
                merged,
                depth,
                is_dir: entry.is_dir,
                expanded,
                change,
                ignored,
                loading,
            });
            if expanded {
                self.visit(&path, depth + 1, index, emit, missing);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(root: &Path, rel: &str, is_dir: bool) -> Entry {
        let path = root.join(rel);
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        Entry { path, name, is_dir }
    }

    /// root: src/ (app/ (core/ (a.ts)), main.ts), README.md
    fn sample() -> (Tree, PathBuf) {
        let root = std::env::temp_dir().join("hangar-files-tree");
        let mut tree = Tree::new(&root);
        tree.insert_dir(
            root.clone(),
            vec![entry(&root, "src", true), entry(&root, "README.md", false)],
        );
        tree.insert_dir(
            root.join("src"),
            vec![entry(&root, "src/app", true), entry(&root, "src/main.ts", false)],
        );
        tree.insert_dir(root.join("src/app"), vec![entry(&root, "src/app/core", true)]);
        tree.insert_dir(root.join("src/app/core"), vec![entry(&root, "src/app/core/a.ts", false)]);
        (tree, root)
    }

    fn labels(rows: &[Row]) -> Vec<(u32, &str)> {
        rows.iter().map(|r| (r.depth, r.label.as_str())).collect()
    }

    #[test]
    fn a_closed_tree_shows_only_the_root_entries() {
        let (tree, _) = sample();
        assert_eq!(labels(&tree.rows(None)), [(0, "src"), (0, "README.md")]);
        assert!(tree.missing().is_empty());
    }

    #[test]
    fn single_child_folders_merge_into_one_row_and_open_together() {
        let (mut tree, root) = sample();
        let src = tree.rows(None)[0].clone();
        tree.toggle(&src);
        let rows = tree.rows(None);
        assert_eq!(labels(&rows), [(0, "src"), (1, "app/core"), (1, "main.ts"), (0, "README.md")]);
        assert_eq!(rows[1].path, root.join("src/app/core"));
        tree.toggle(&rows[1]);
        let rows = tree.rows(None);
        assert_eq!(rows[2].label, "a.ts");
        assert_eq!(rows[2].depth, 2);
        tree.toggle(&rows[1]);
        assert_eq!(tree.rows(None).len(), 4, "closing the merged row hides its files");
        tree.compact = false;
        tree.toggle(&tree.rows(None)[1].clone());
        assert_eq!(labels(&tree.rows(None))[1..3], [(1, "app"), (2, "core")]);
    }

    #[test]
    fn an_expanded_folder_not_read_yet_is_loading_and_missing() {
        let (mut tree, root) = sample();
        tree.invalidate(&root.join("src"));
        tree.toggle(&tree.rows(None)[0].clone());
        let rows = tree.rows(None);
        assert!(rows[0].loading);
        assert_eq!(tree.missing(), [root.join("src")]);
    }

    #[test]
    fn reveal_opens_every_folder_above_a_file() {
        let (mut tree, root) = sample();
        tree.reveal(&root.join("src/app/core/a.ts"));
        let rows = tree.rows(None);
        let shown: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(shown, ["src", "app/core", "a.ts", "main.ts", "README.md"]);
    }

    #[test]
    fn git_marks_roll_up_into_closed_folders_and_merged_rows() {
        let (mut tree, root) = sample();
        let changes = HashMap::from([(root.join("src/app/core/a.ts"), Change::Modified)]);
        tree.set_changes(&changes);
        let rows = tree.rows(None);
        assert_eq!(
            rows[0].change,
            Some(Change::Modified),
            "the closed src folder says where to look"
        );
        assert_eq!(rows[1].change, None);
        tree.toggle(&rows[0]);
        assert_eq!(tree.rows(None)[1].change, Some(Change::Modified));
    }
}
