//! What was said for each message, kept under the state folder so playing it again costs no
//! provider call: the spoken text in `<key>.txt` and its audio in `<key>.<n>.wav`, one file
//! per piece in the order they play.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The most bytes the cache keeps. About forty minutes of Gemini's 24 kHz audio.
pub const MAX_BYTES: u64 = 128 * 1024 * 1024;

/// The cache under a state folder.
pub fn dir_in(state_dir: &Path) -> PathBuf {
    state_dir.join("speech")
}

/// The key of one message said one way: its text and everything that changes the audio.
pub fn key(message: &str, fingerprint: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(fingerprint.as_bytes());
    hash.update([0]);
    hash.update(message.trim().as_bytes());
    hash.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The same message's key whatever way it is said, to tell which message plays.
pub fn message_key(message: &str) -> String {
    key(message, "")
}

pub fn text_file(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.txt"))
}

pub fn piece_file(dir: &Path, key: &str, piece: usize) -> PathBuf {
    dir.join(format!("{key}.{piece}.wav"))
}

/// The spoken text kept for `key`.
pub fn text(dir: &Path, key: &str) -> Option<String> {
    std::fs::read_to_string(text_file(dir, key)).ok().filter(|t| !t.trim().is_empty())
}

/// The audio kept for `key`, every piece in order, when all of them are there: the text file
/// says how many pieces there are on its first line.
pub fn pieces(dir: &Path, key: &str) -> Option<Vec<PathBuf>> {
    let count: usize =
        std::fs::read_to_string(dir.join(format!("{key}.pieces"))).ok()?.trim().parse().ok()?;
    let files: Vec<PathBuf> = (0..count).map(|n| piece_file(dir, key, n)).collect();
    (count > 0 && files.iter().all(|f| f.is_file())).then_some(files)
}

/// Records that `key` has `count` pieces, once all are written.
pub fn complete(dir: &Path, key: &str, count: usize) -> std::io::Result<()> {
    crate::config::write_atomic(&dir.join(format!("{key}.pieces")), count.to_string().as_bytes())
}

/// Removes the oldest files until the cache holds at most `max` bytes.
pub fn prune(dir: &Path, max: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            let modified = meta.modified().ok()?;
            meta.is_file().then(|| (modified, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, path) in files {
        if total <= max {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_follows_the_text_and_the_way_it_is_said() {
        assert_eq!(key("hola", "a"), key("  hola\n", "a"), "outer spaces do not count");
        assert_ne!(key("hola", "a"), key("hola", "b"));
        assert_ne!(key("hola", "a"), key("chau", "a"));
        assert_eq!(key("hola", "a").len(), 32);
    }

    #[test]
    fn pieces_count_only_when_all_are_there_and_prune_drops_the_oldest() {
        let dir = std::env::temp_dir().join(format!("hangar-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(pieces(&dir, "k"), None);
        std::fs::write(piece_file(&dir, "k", 0), vec![0u8; 100]).unwrap();
        complete(&dir, "k", 2).unwrap();
        assert_eq!(pieces(&dir, "k"), None, "the second piece is missing");
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(piece_file(&dir, "k", 1), vec![0u8; 100]).unwrap();
        assert_eq!(pieces(&dir, "k").map(|p| p.len()), Some(2));
        prune(&dir, 150);
        assert!(!piece_file(&dir, "k", 0).exists(), "the oldest went first");
        assert!(piece_file(&dir, "k", 1).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
