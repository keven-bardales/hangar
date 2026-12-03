//! What keeps the daemon from running beside the installed window on the same state, and
//! how a profile gets the real sessions list to try the daemon with.

use hangar_core::control::{STALE_MS, Snapshot};
use std::path::{Path, PathBuf};

/// Why the daemon must not start, read from the `sessions.json` it found: a window wrote it
/// less than `STALE_MS` ago. Its own heartbeat, left by a daemon that stopped, does not count.
pub fn live_window(snapshot: Option<&str>, now_ms: u64) -> Option<String> {
    let snapshot: Snapshot = serde_json::from_str(snapshot?).ok()?;
    if snapshot.writer.is_some() || now_ms.saturating_sub(snapshot.written_ms) >= STALE_MS {
        return None;
    }
    let age = now_ms.saturating_sub(snapshot.written_ms) / 1000;
    Some(format!(
        "a Hangar window is running on this state (its session list was written {age} s ago). \
         Close it first, or try the daemon on a copy with `hangard import --profile <dir>` \
         and `hangard --profile <dir>`"
    ))
}

/// Copies `from`, the real `config.json`, into the profile, byte for byte, and gives where.
pub fn import_config(from: &Path, profile: &Path) -> std::io::Result<PathBuf> {
    let dir = hangar_core::config::roots(Some(profile)).config;
    std::fs::create_dir_all(&dir)?;
    let to = dir.join("config.json");
    std::fs::copy(from, &to)?;
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(at: u64, writer: Option<&str>) -> String {
        let snapshot =
            Snapshot { written_ms: at, writer: writer.map(String::from), ..Snapshot::default() };
        serde_json::to_string(&snapshot).unwrap()
    }

    #[test]
    fn a_fresh_window_list_stops_the_daemon_and_a_stale_one_does_not() {
        let now = 1_000_000;
        let refused = live_window(Some(&written(now - 2_000, None)), now).unwrap();
        assert!(refused.contains("window is running"), "{refused}");
        assert_eq!(live_window(Some(&written(now - STALE_MS, None)), now), None);
        assert_eq!(live_window(Some(&written(now - 2_000, Some("hangard"))), now), None);
        assert_eq!(live_window(None, now), None);
        assert_eq!(live_window(Some("half a fi"), now), None);
    }

    #[test]
    fn import_copies_the_config_byte_for_byte() {
        let root = std::env::temp_dir().join(format!("hangard-import-{}", std::process::id()));
        let real = root.join("real.json");
        std::fs::create_dir_all(&root).unwrap();
        let bytes = "{\r\n  \"command\": \"claude\", \"name\": \"Sesión\" }\n".as_bytes();
        std::fs::write(&real, bytes).unwrap();
        let profile = root.join("profile");
        let to = import_config(&real, &profile).unwrap();
        assert_eq!(to, profile.join("config").join("config.json"));
        assert_eq!(std::fs::read(&to).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&root);
    }
}
