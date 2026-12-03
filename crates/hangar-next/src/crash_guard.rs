//! Keeps a window that dies while it opens from dying again the same way. Each start leaves a
//! `starting` mark in the state folder and removes it once the window has lived
//! [`EARLY_SECS`] or closed normally, so a mark found at the next start means the last run
//! ended early: a panic, an abort or a driver fault, whatever left no other trace. That start
//! puts the saved panes aside (the layout is the one thing a start reads that can differ
//! between two runs of one build) and opens with one pane.

use std::path::{Path, PathBuf};

use crate::local::WindowRecord;

/// How long a run must live before its death no longer counts as dying while it opens.
pub const EARLY_SECS: u64 = 30;

/// The files the guard reads and writes, in `<state>/hangar-next/`.
#[derive(Clone, Debug)]
pub struct Guard {
    dir: PathBuf,
}

impl Guard {
    pub fn new(dir: impl Into<PathBuf>) -> Guard {
        Guard { dir: dir.into() }
    }

    fn starting(&self) -> PathBuf {
        self.dir.join("starting")
    }

    fn gave_up(&self) -> PathBuf {
        self.dir.join("gave-up")
    }

    pub fn window(&self) -> PathBuf {
        self.dir.join("window.json")
    }

    /// Opens a run: resets the layout when the last run died while opening, says so and why
    /// the supervisor stopped reopening the window if it did, and marks this run as opening.
    /// The notice is for the window to show; none means a normal start.
    pub fn begin(&self, now_secs: u64) -> Option<String> {
        let mut notices = Vec::new();
        if let Ok(reason) = std::fs::read_to_string(self.gave_up()) {
            let _ = std::fs::remove_file(self.gave_up());
            notices.push(reason.trim().to_string());
        }
        if self.starting().exists() {
            match self.reset_layout(now_secs) {
                Ok(Some(backup)) => notices.push(format!(
                    "Hangar se cerró mientras abría, así que empezó con un solo panel. \
                     La distribución anterior quedó en {}.",
                    backup.display()
                )),
                Ok(None) => {}
                Err(e) => eprintln!("hangar-next: the saved panes were not put aside: {e}"),
            }
        }
        if let Err(e) = std::fs::create_dir_all(&self.dir)
            .and_then(|()| std::fs::write(self.starting(), now_secs.to_string()))
        {
            eprintln!("hangar-next: the start mark was not written: {e}");
        }
        (!notices.is_empty()).then(|| notices.join(" "))
    }

    /// The run lived long enough, or closed normally: its death is no longer an early one.
    pub fn survived(&self) {
        let _ = std::fs::remove_file(self.starting());
    }

    /// Leaves the reason the supervisor stopped reopening the window for the next start.
    pub fn give_up(&self, reason: &str) {
        let _ = std::fs::create_dir_all(&self.dir);
        if let Err(e) = std::fs::write(self.gave_up(), reason) {
            eprintln!("hangar-next: {e}");
        }
    }

    /// Copies `window.json` aside as `window.json.crash-<seconds>` and keeps it without its
    /// panes and focus mode, so the window opens with one pane at its kept size. Nothing to
    /// put aside is `None`.
    fn reset_layout(&self, now_secs: u64) -> std::io::Result<Option<PathBuf>> {
        let window = self.window();
        if !window.exists() {
            return Ok(None);
        }
        let backup = self.dir.join(format!("{BACKUP_PREFIX}{now_secs}"));
        std::fs::copy(&window, &backup)?;
        safe_layout(&window)?;
        self.keep_newest_backups();
        Ok(Some(backup))
    }

    /// Deletes all but the newest [`BACKUPS`] copies, by the seconds in their names.
    fn keep_newest_backups(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        let mut copies: Vec<(u64, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let seconds = name.strip_prefix(BACKUP_PREFIX)?.parse().ok()?;
                Some((seconds, entry.path()))
            })
            .collect();
        copies.sort_unstable_by_key(|(seconds, _)| std::cmp::Reverse(*seconds));
        for (_, old) in copies.into_iter().skip(BACKUPS) {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// How many copies of a layout put aside are kept.
const BACKUPS: usize = 3;
const BACKUP_PREFIX: &str = "window.json.crash-";

/// Rewrites the record at `path` with one pane and no focus mode, keeping its size.
fn safe_layout(path: &Path) -> std::io::Result<()> {
    let kept = WindowRecord::read(path);
    WindowRecord { panes: None, focus_mode: false, ..kept }.write(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::SavedPanes;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("hangar-next-guard-{name}-{}", std::process::id()))
            .join("hangar-next");
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn one(session: &str, focused: bool) -> Box<SavedPanes> {
        Box::new(SavedPanes::Pane {
            session: Some(session.into()),
            pinned: false,
            focused,
            view: None,
            document: None,
        })
    }

    #[test]
    fn a_run_that_died_while_opening_puts_its_panes_aside_and_keeps_the_size() {
        let dir = scratch("early");
        let guard = Guard::new(&dir);
        let record = WindowRecord {
            width: Some(1200.0),
            height: Some(800.0),
            focus_mode: true,
            panes: Some(SavedPanes::Split {
                vertical: true,
                ratio: 0.5,
                a: one("18ed4b3c023b14e4", true),
                b: one("18ed4b3c023b14e4", false),
            }),
            ..WindowRecord::default()
        };
        record.write(&guard.window()).unwrap();
        let before = std::fs::read(guard.window()).unwrap();

        assert_eq!(guard.begin(100), None, "a first start finds no mark");
        assert_eq!(WindowRecord::read(&guard.window()), record, "and keeps the layout");

        // The run dies before `survived`: the next start finds its mark.
        let notice = guard.begin(160).expect("the early death is told");
        assert!(notice.contains("un solo panel"), "{notice}");
        let backup = dir.join("window.json.crash-160");
        assert!(notice.contains(&backup.display().to_string()), "{notice}");
        assert_eq!(std::fs::read(&backup).unwrap(), before, "the old file is kept as it was");
        let reset = WindowRecord::read(&guard.window());
        assert_eq!(reset.panes, None);
        assert!(!reset.focus_mode);
        assert_eq!((reset.width, reset.height), (Some(1200.0), Some(800.0)));

        guard.survived();
        assert_eq!(guard.begin(200), None, "a run that lived leaves no mark");
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_the_three_newest_copies_of_a_layout_are_kept() {
        let dir = scratch("copies");
        let guard = Guard::new(&dir);
        for seconds in [10, 9, 100, 11] {
            WindowRecord::default().write(&guard.window()).unwrap();
            let _ = guard.begin(seconds);
            let _ = guard.begin(seconds);
        }
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.starts_with(BACKUP_PREFIX))
            .collect();
        left.sort();
        assert_eq!(left, ["window.json.crash-10", "window.json.crash-100", "window.json.crash-11"]);
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_early_death_with_no_saved_window_says_nothing_and_a_give_up_is_told_once() {
        let dir = scratch("gaveup");
        let guard = Guard::new(&dir);
        assert_eq!(guard.begin(1), None);
        assert_eq!(guard.begin(2), None, "nothing to put aside, nothing to tell");
        assert!(!dir.join("window.json").exists());
        guard.survived();
        guard.give_up("Hangar se cerró 3 veces en un minuto.");
        assert_eq!(guard.begin(3).as_deref(), Some("Hangar se cerró 3 veces en un minuto."));
        guard.survived();
        assert_eq!(guard.begin(4), None, "told once");
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
}
