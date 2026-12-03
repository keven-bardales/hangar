//! Takes a `config.json` changed by hand or by another program: the daemon reads it again,
//! checks it with the rules of `hangar config`, and either runs on it and tells every window,
//! or keeps the last good config and tells the windows what is wrong and where.

use crate::daemon::Daemon;
use hangar_core::config::{self, Config};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How often the file is looked at. A look reads one small file.
const WATCH_EVERY: Duration = Duration::from_secs(1);

/// How long a changed file must stay the same before it is read: an editor that writes in
/// several steps is read once, when it is done.
const SETTLE: Duration = Duration::from_millis(300);

/// Watches `config.json` for as long as the daemon runs.
pub fn keep_watching(daemon: &Arc<Daemon>) {
    let path = Config::path();
    // Starts from the config the daemon runs on, not from the file as this thread first
    // finds it, so an edit made while the daemon was starting is still taken.
    let running = serde_json::to_value(&daemon.lock().config).ok();
    let mut watch = Watch { seen: None, good: running, broken: false };
    loop {
        std::thread::sleep(WATCH_EVERY);
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if !watch.differs(&bytes) {
            continue;
        }
        std::thread::sleep(SETTLE);
        if std::fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
            continue;
        }
        watch.take(daemon, &path, bytes);
    }
}

/// What the watcher last saw of the file, and the last version of it that read.
struct Watch {
    seen: Option<Vec<u8>>,
    good: Option<serde_json::Value>,
    /// The file did not read the last time: saves are held and the windows were told.
    broken: bool,
}

impl Watch {
    fn differs(&self, bytes: &[u8]) -> bool {
        self.seen.as_deref() != Some(bytes)
    }

    fn take(&mut self, daemon: &Arc<Daemon>, path: &Path, bytes: Vec<u8>) {
        // While broken, even the daemon's own last bytes put back by hand must go the long way,
        // which releases the held saves and clears the notice.
        if !self.broken && config::written_by_this_process(&bytes) {
            self.good = serde_json::from_slice::<Config>(&bytes)
                .ok()
                .and_then(|c| serde_json::to_value(c).ok());
            self.seen = Some(bytes);
            return;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let first_look = self.seen.is_none();
        self.seen = Some(bytes);
        match hangar_core::settings::check_text(&text, self.good.as_ref()) {
            Err(problem) => {
                eprintln!("hangard: {} changed and does not read: {problem}", path.display());
                config::hold_saves(true);
                self.broken = true;
                daemon.set_config_problem(Some(format!(
                    "{problem}. Hangar sigue con la config anterior hasta que lo arregles"
                )));
            }
            Ok((_, read)) => {
                // Compared whole, defaults included, so the file the daemon started from is
                // not taken as an edit of itself.
                let Ok(theirs) = serde_json::to_value(&read) else { return };
                if first_look && self.good.as_ref() == Some(&theirs) {
                    return;
                }
                self.broken = false;
                let base = self.good.clone();
                self.good = Some(theirs.clone());
                match daemon.take_config_edit(base.as_ref(), &theirs) {
                    Ok(()) => eprintln!("hangard: took the edit of {}", path.display()),
                    Err(e) => eprintln!("hangard: could not take the edit of config.json: {e}"),
                }
            }
        }
    }
}
