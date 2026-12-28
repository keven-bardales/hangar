//! Files the daemon rewrites whole and nobody waits for: the event log, the link titles and
//! `sessions.json`. A thread of their own writes them, so a disk that takes seconds to flush
//! never holds the state lock or the tick. Only the newest bytes of each file are kept: a
//! file asked for twice before the writer reached it is written once.

use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Whether a write is flushed to disk before its rename, so a power cut never leaves the new
/// name pointing at nothing. `sessions.json` is rewritten every few seconds and needs no flush.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flush {
    Durable,
    Plain,
}

#[derive(Default)]
struct Queue {
    pending: Vec<(PathBuf, Vec<u8>, Flush)>,
    writing: bool,
    started: bool,
}

struct Saves {
    queue: Mutex<Queue>,
    changed: Condvar,
}

fn saves() -> &'static Saves {
    static SAVES: OnceLock<Saves> = OnceLock::new();
    SAVES.get_or_init(|| Saves { queue: Mutex::new(Queue::default()), changed: Condvar::new() })
}

fn lock() -> MutexGuard<'static, Queue> {
    saves().queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Hands `bytes` to the writer as the new content of `path` and returns at once. With no
/// thread for the writer the file is written here instead.
pub fn queue(path: PathBuf, bytes: Vec<u8>, flush: Flush) {
    let mut queue = lock();
    if !queue.started {
        let spawned = std::thread::Builder::new().name("hangard saves".into()).spawn(run);
        if let Err(e) = spawned {
            drop(queue);
            eprintln!("hangard: no thread to save files: {e}");
            return write(&path, &bytes, flush);
        }
        queue.started = true;
    }
    match queue.pending.iter_mut().find(|(queued, ..)| *queued == path) {
        Some(entry) => *entry = (path, bytes, flush),
        None => queue.pending.push((path, bytes, flush)),
    }
    saves().changed.notify_all();
}

/// Waits until everything queued is written, or `timeout` passed: false then.
pub fn flush(timeout: Duration) -> bool {
    let until = Instant::now() + timeout;
    let mut queue = lock();
    while !queue.pending.is_empty() || queue.writing {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        queue = match saves().changed.wait_timeout(queue, left) {
            Ok((queue, _)) => queue,
            Err(poisoned) => poisoned.into_inner().0,
        };
    }
    true
}

fn run() {
    loop {
        let batch = {
            let mut queue = lock();
            while queue.pending.is_empty() {
                queue =
                    saves().changed.wait(queue).unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            queue.writing = true;
            std::mem::take(&mut queue.pending)
        };
        for (path, bytes, flush) in batch {
            write(&path, &bytes, flush);
        }
        lock().writing = false;
        saves().changed.notify_all();
    }
}

fn write(path: &std::path::Path, bytes: &[u8], flush: Flush) {
    let written = match flush {
        Flush::Durable => hangar_core::config::write_atomic(path, bytes),
        Flush::Plain => write_plain(path, bytes),
    };
    if let Err(e) = written {
        eprintln!("hangard: could not save {}: {e}", path.display());
    }
}

/// Writes a temporary file beside `path` and renames it over, without flushing to disk.
fn write_plain(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let partial = path.with_file_name(name);
    std::fs::write(&partial, bytes)?;
    std::fs::rename(&partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_bytes_of_each_file_land_and_flush_waits_for_them() {
        let dir = std::env::temp_dir().join(format!("hangard-saves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (a, b) = (dir.join("a.json"), dir.join("sub").join("b.json"));
        for n in 0..50 {
            queue(a.clone(), format!("a{n}").into_bytes(), Flush::Durable);
        }
        queue(b.clone(), b"b".to_vec(), Flush::Plain);
        assert!(flush(Duration::from_secs(10)), "the writer finished");
        let read = |p: &PathBuf| std::fs::read_to_string(p).unwrap_or_default();
        let (got_a, got_b) = (read(&a), read(&b));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got_a, "a49", "the last bytes queued win");
        assert_eq!(got_b, "b", "a missing folder is made");
    }
}
