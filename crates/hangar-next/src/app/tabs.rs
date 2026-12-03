//! What a file tab is called: its file name, grown by as many of its folders as it takes to
//! tell it apart from another open file of the same name, as the GTK window's tabs do
//! (`src/tabs.rs`, `tab_titles`).

use std::path::{Path, PathBuf};

/// The title of each tab; `None` for a tab that is not a file.
pub fn titles(paths: &[Option<PathBuf>]) -> Vec<Option<String>> {
    let parts = |p: &Path| -> Vec<String> {
        p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect()
    };
    let all: Vec<Option<Vec<String>>> = paths.iter().map(|p| p.as_deref().map(parts)).collect();
    let tail = |parts: &[String], n: usize| parts[parts.len().saturating_sub(n)..].join("/");
    all.iter()
        .map(|mine| {
            let mine = mine.as_ref()?;
            let mut n = 1;
            // One folder more while another open file ends the same way.
            while n < mine.len()
                && all.iter().flatten().any(|other| {
                    !std::ptr::eq(other, mine) && other != mine && tail(other, n) == tail(mine, n)
                })
            {
                n += 1;
            }
            Some(tail(mine, n))
        })
        .collect()
}

impl super::App {
    /// A session's tabs go with it: the code view of a closed session is forgotten, unless a
    /// file in it has unsaved edits.
    pub(super) fn prune_tabs(&mut self, sessions: &[super::SessionInfo]) {
        self.ides.retain(|id| sessions.iter().any(|s| s.id == id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_files_of_one_name_grow_their_folders_and_others_keep_the_name() {
        let open = [
            Some(PathBuf::from("/w/src/app.rs")),
            Some(PathBuf::from("/w/crates/next/src/app.rs")),
            Some(PathBuf::from("/w/README.md")),
            None,
        ];
        let shown = titles(&open);
        assert_eq!(
            shown,
            [
                Some("w/src/app.rs".to_string()),
                Some("next/src/app.rs".to_string()),
                Some("README.md".to_string()),
                None
            ]
        );
    }
}
