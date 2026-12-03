//! File-system events of a worktree, gathered into batches, so the tree, the index and the
//! changed-files list update when an agent writes a file instead of when someone clicks
//! "Volver a leer".

use anyhow::{Context, Result};
use notify::{RecursiveMode, Watcher as _};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Quiet time that ends a batch: an agent writing ten files in a burst is one refresh.
pub const DEBOUNCE: Duration = Duration::from_millis(150);

/// A batch is sent at the latest after this, so a build that never stops writing still shows.
const MAX_BATCH_WAIT: Duration = Duration::from_secs(1);

/// More paths than this in one batch are not listed; the receiver rescans instead.
const MAX_BATCH_PATHS: usize = 10_000;

/// Build and dependency folders whose events are noise: an `npm install` writes tens of
/// thousands of files nobody reviews. The same list the tree skips.
const NOISE: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".turbo",
    ".venv",
    "__pycache__",
    ".angular",
];

/// What changed since the last batch.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Batch {
    /// Files and folders created, changed or removed, outside `.git`.
    pub paths: BTreeSet<PathBuf>,
    /// Something in `.git` changed: a commit, a checkout, a stage. Git marks need asking again.
    pub git_changed: bool,
    /// Too many events, or the system dropped some: everything needs reading again.
    pub overflow: bool,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && !self.git_changed && !self.overflow
    }
}

/// Where an event's path belongs.
#[derive(Debug, PartialEq, Eq)]
pub enum Interest {
    Worktree,
    Git,
    Noise,
}

/// Sorts one event path. Inside `.git`, only what changes status or history counts; object
/// and log writes during a commit are already covered by the index and refs that change too.
pub fn classify(root: &Path, path: &Path) -> Interest {
    let Ok(rel) = path.strip_prefix(root) else { return Interest::Noise };
    let mut parts = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
    let Some(first) = parts.next() else { return Interest::Noise };
    if first == ".git" {
        return match parts.next().as_deref() {
            Some("index" | "HEAD" | "refs" | "packed-refs" | "MERGE_HEAD" | "ORIG_HEAD") => {
                Interest::Git
            }
            _ => Interest::Noise,
        };
    }
    let in_noise = std::iter::once(first).chain(parts).any(|part| NOISE.contains(&part.as_str()));
    if in_noise { Interest::Noise } else { Interest::Worktree }
}

/// Stops watching when dropped.
pub struct Watcher {
    _watcher: notify::RecommendedWatcher,
}

/// Watches `root` recursively and calls `on_batch` from a background thread with each batch.
pub fn watch(root: &Path, mut on_batch: impl FnMut(Batch) + Send + 'static) -> Result<Watcher> {
    let (tx, rx) = mpsc::channel::<notify::Result<notify::Event>>();
    let mut watcher =
        notify::recommended_watcher(tx).context("could not start the file watcher")?;
    watcher
        .watch(root, RecursiveMode::Recursive)
        .with_context(|| format!("could not watch {}", root.display()))?;
    // macOS reports events by the real path (`/private/var/...` for `/var/...`).
    let real = std::fs::canonicalize(root).ok().filter(|real| real != root);
    let root = root.to_path_buf();
    std::thread::Builder::new()
        .name("hangar-files-watch".into())
        .spawn(move || {
            // Ends when the watcher is dropped, which drops the sender.
            while let Ok(first) = rx.recv() {
                let mut batch = Batch::default();
                add(&root, real.as_deref(), &mut batch, first);
                let started = Instant::now();
                loop {
                    let left = MAX_BATCH_WAIT.saturating_sub(started.elapsed());
                    match rx.recv_timeout(DEBOUNCE.min(left)) {
                        Ok(event) => add(&root, real.as_deref(), &mut batch, event),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                    if left.is_zero() {
                        break;
                    }
                }
                if !batch.is_empty() {
                    on_batch(batch);
                }
            }
        })
        .context("could not start the watcher thread")?;
    Ok(Watcher { _watcher: watcher })
}

/// `path` spelled under `root` when the system reported it under `real`, the same folder with
/// its links resolved, so receivers match it against the paths they know.
fn as_given(root: &Path, real: Option<&Path>, path: PathBuf) -> PathBuf {
    match real.and_then(|real| path.strip_prefix(real).ok()) {
        Some(rel) if !path.starts_with(root) => root.join(rel),
        _ => path,
    }
}

fn add(root: &Path, real: Option<&Path>, batch: &mut Batch, event: notify::Result<notify::Event>) {
    let Ok(event) = event else {
        batch.overflow = true;
        return;
    };
    if event.need_rescan() {
        batch.overflow = true;
    }
    if matches!(event.kind, notify::EventKind::Access(_)) {
        return;
    }
    for path in event.paths {
        let path = as_given(root, real, path);
        match classify(root, &path) {
            Interest::Git => batch.git_changed = true,
            Interest::Noise => {}
            Interest::Worktree if batch.overflow => {}
            Interest::Worktree => {
                batch.paths.insert(path);
                if batch.paths.len() > MAX_BATCH_PATHS {
                    batch.paths.clear();
                    batch.overflow = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn events_are_sorted_into_worktree_git_and_noise() {
        let root = Path::new("/w");
        assert_eq!(classify(root, Path::new("/w/src/a.ts")), Interest::Worktree);
        assert_eq!(classify(root, Path::new("/w/.git/index")), Interest::Git);
        assert_eq!(classify(root, Path::new("/w/.git/refs/heads/main")), Interest::Git);
        assert_eq!(classify(root, Path::new("/w/.git/objects/ab/cd")), Interest::Noise);
        assert_eq!(classify(root, Path::new("/w/web/node_modules/x/y.js")), Interest::Noise);
        assert_eq!(classify(root, Path::new("/w/.angular/cache/z")), Interest::Noise);
        assert_eq!(classify(root, Path::new("/elsewhere/a.ts")), Interest::Noise);
        assert_eq!(
            classify(root, Path::new("/w/src/targets.ts")),
            Interest::Worktree,
            "a name, not a folder"
        );
    }

    #[test]
    fn an_event_under_the_real_path_is_named_under_the_watched_one() {
        let root = Path::new("/var/w");
        let real = Some(Path::new("/private/var/w"));
        let given = as_given(root, real, PathBuf::from("/private/var/w/src/a.ts"));
        assert_eq!(given, PathBuf::from("/var/w/src/a.ts"));
        assert_eq!(classify(root, &given), Interest::Worktree);
        let same = as_given(root, real, PathBuf::from("/var/w/src/a.ts"));
        assert_eq!(same, PathBuf::from("/var/w/src/a.ts"));
        assert_eq!(as_given(root, None, PathBuf::from("/x/a")), PathBuf::from("/x/a"));
    }

    #[test]
    fn a_burst_of_writes_arrives_as_one_batch() {
        let root = crate::test_repo::scratch("watch");
        // Made before watching: inotify sees files in a new folder only once it watches that
        // folder, so files written right after creating it can go unnamed on Linux.
        std::fs::create_dir_all(root.join("src")).unwrap();
        let seen: Arc<Mutex<Vec<Batch>>> = Arc::default();
        let for_watcher = seen.clone();
        let watcher = watch(&root, move |batch| for_watcher.lock().unwrap().push(batch)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        for n in 0..5 {
            std::fs::write(root.join(format!("src/f{n}.ts")), "x").unwrap();
        }
        std::fs::create_dir_all(root.join("node_modules")).unwrap();
        std::fs::write(root.join("node_modules/pkg.js"), "x").unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let wanted = root.join("src/f4.ts");
        loop {
            let all: BTreeSet<PathBuf> =
                seen.lock().unwrap().iter().flat_map(|b| b.paths.iter().cloned()).collect();
            if all.contains(&wanted) {
                assert!(!all.iter().any(|p| p.starts_with(root.join("node_modules"))), "{all:?}");
                break;
            }
            assert!(Instant::now() < deadline, "no batch named {}: {all:?}", wanted.display());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(seen.lock().unwrap().len() <= 3, "five writes did not become five refreshes");
        drop(watcher);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
