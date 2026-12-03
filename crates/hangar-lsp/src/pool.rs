//! The running servers: at most one per worktree and kind, started on first use.
//!
//! This lives in the daemon, so a server that took a minute to index a worktree keeps its index
//! when a window closes or a second client opens the same session.

use crate::client::{Client, Error, Result};
use crate::discovery::{self, Language, ServerKind};
use crate::trust::Trust;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Starter = Box<dyn Fn(&Path, ServerKind) -> Result<Client> + Send + Sync>;

type Key = (PathBuf, ServerKind);

/// A running server and when it was last asked for.
struct Slot {
    client: Arc<Client>,
    used: Instant,
}

pub struct Servers {
    running: Mutex<HashMap<Key, Slot>>,
    start: Starter,
    trust: Trust,
}

impl Default for Servers {
    fn default() -> Self {
        Servers::new()
    }
}

impl Servers {
    /// Servers found on `PATH`, for the repositories the state folder lists as trusted.
    pub fn new() -> Servers {
        Servers::with_starter(|root, kind| {
            let spec = discovery::find(kind).map_err(Error::NotInstalled)?;
            Client::start(&spec, root)
        })
        .with_trust(Trust::from_state())
    }

    /// Servers started some other way: a configured command, or a fake one in tests. Every
    /// repository counts as trusted until [`Servers::with_trust`] says otherwise.
    pub fn with_starter(
        start: impl Fn(&Path, ServerKind) -> Result<Client> + Send + Sync + 'static,
    ) -> Servers {
        Servers {
            running: Mutex::new(HashMap::new()),
            start: Box::new(start),
            trust: Trust::everyone(),
        }
    }

    /// The same servers, started only in the repositories `trust` names.
    pub fn with_trust(mut self, trust: Trust) -> Servers {
        self.trust = trust;
        self
    }

    /// Which repositories may start servers, to ask and to record the user's answer.
    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    /// The server that reads `file`, inside the worktree at `worktree`.
    pub fn for_file(&self, worktree: &Path, file: &Path) -> Result<Arc<Client>> {
        let language = Language::of(file).ok_or_else(|| Error::NoLanguage(file.to_path_buf()))?;
        self.get(worktree, language.server())
    }

    /// The server of a kind for a worktree, started if it is not running or has died.
    ///
    /// The lock is not held while a server starts, so a slow `initialize` in one worktree never
    /// holds up another. When two callers race on the same key, the first one stored wins and
    /// the other's server is shut down.
    pub fn get(&self, worktree: &Path, kind: ServerKind) -> Result<Arc<Client>> {
        let key = (worktree.to_path_buf(), kind);
        if let Some(slot) = self.lock().get_mut(&key)
            && slot.client.is_alive()
        {
            slot.used = Instant::now();
            return Ok(slot.client.clone());
        }
        // A server runs the repository's code; only a repository the user trusted gets one.
        if !self.trust.is_trusted(worktree) {
            return Err(Error::Untrusted(worktree.to_path_buf()));
        }
        let started = Arc::new((self.start)(worktree, kind)?);
        let mut running = self.lock();
        match running.get_mut(&key) {
            Some(existing) if existing.client.is_alive() => {
                existing.used = Instant::now();
                let kept = existing.client.clone();
                drop(running);
                started.shutdown();
                Ok(kept)
            }
            _ => {
                running.insert(key, Slot { client: started.clone(), used: Instant::now() });
                Ok(started)
            }
        }
    }

    /// The live servers of a worktree, to tell them about files changed on disk.
    pub fn of_worktree(&self, worktree: &Path) -> Vec<Arc<Client>> {
        self.lock()
            .iter()
            .filter(|((root, _), slot)| root == worktree && slot.client.is_alive())
            .map(|(_, slot)| slot.client.clone())
            .collect()
    }

    /// The servers running now, for a status line.
    pub fn running(&self) -> Vec<(PathBuf, ServerKind)> {
        let mut found: Vec<_> = self
            .lock()
            .iter()
            .filter(|(_, slot)| slot.client.is_alive())
            .map(|(key, _)| key.clone())
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.name().cmp(b.1.name())));
        found
    }

    /// Stops every server of a worktree, when its session closes.
    pub fn stop_worktree(&self, worktree: &Path) {
        self.stop_where(|root, _| root == worktree);
    }

    /// Stops the servers nobody asked anything for `idle` or longer, and the dead ones, so an
    /// index of gigabytes is not kept for a worktree nobody reads. Returns what it stopped.
    pub fn stop_idle(&self, idle: Duration) -> Vec<Key> {
        self.stop_where(|_, slot| slot.used.elapsed() >= idle || !slot.client.is_alive())
    }

    /// Stops the servers of every worktree `keep` says no.
    pub fn stop_unless(&self, keep: impl Fn(&Path) -> bool) -> Vec<Key> {
        self.stop_where(|root, _| !keep(root))
    }

    fn stop_where(&self, stop: impl Fn(&Path, &Slot) -> bool) -> Vec<Key> {
        let stopped: Vec<(Key, Slot)> = {
            let mut running = self.lock();
            let keys: Vec<Key> = running
                .iter()
                .filter(|((root, _), slot)| stop(root, slot))
                .map(|(key, _)| key.clone())
                .collect();
            keys.into_iter().filter_map(|key| running.remove_entry(&key)).collect()
        };
        // Shut down outside the lock: a server can take seconds to answer `shutdown`.
        let mut keys = Vec::new();
        for (key, slot) in stopped {
            slot.client.shutdown();
            keys.push(key);
        }
        keys.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.name().cmp(b.1.name())));
        keys
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Slot>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn counting() -> (Servers, Arc<AtomicUsize>) {
        let starts = Arc::new(AtomicUsize::new(0));
        let for_starter = starts.clone();
        let servers = Servers::with_starter(move |_, _| {
            for_starter.fetch_add(1, Ordering::SeqCst);
            Ok(fake::client().0)
        });
        (servers, starts)
    }

    #[test]
    fn one_server_per_worktree_and_kind() {
        let (servers, starts) = counting();
        let one = Path::new("/w/one");
        let two = Path::new("/w/two");
        let a = servers.for_file(one, Path::new("/w/one/a.ts")).unwrap();
        let b = servers.for_file(one, Path::new("/w/one/b.tsx")).unwrap();
        assert!(Arc::ptr_eq(&a, &b), "a .ts and a .tsx share the TypeScript server");
        servers.for_file(one, Path::new("/w/one/lib.rs")).unwrap();
        servers.for_file(two, Path::new("/w/two/a.ts")).unwrap();
        assert_eq!(starts.load(Ordering::SeqCst), 3);
        assert_eq!(servers.running().len(), 3);
    }

    #[test]
    fn a_file_with_no_language_is_a_clear_error() {
        let (servers, starts) = counting();
        let error = servers.for_file(Path::new("/w"), Path::new("/w/notes.md")).unwrap_err();
        assert_eq!(error, Error::NoLanguage(PathBuf::from("/w/notes.md")));
        assert_eq!(starts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_dead_server_is_started_again_and_stopping_a_worktree_ends_its_servers() {
        let (servers, starts) = counting();
        let root = Path::new("/w/one");
        let first = servers.get(root, ServerKind::TypeScript).unwrap();
        first.shutdown();
        while first.is_alive() {
            std::thread::yield_now();
        }
        let second = servers.get(root, ServerKind::TypeScript).unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(starts.load(Ordering::SeqCst), 2);
        servers.stop_worktree(root);
        assert!(servers.running().is_empty());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while second.is_alive() && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert!(!second.is_alive(), "stopping the worktree shut its server down");
    }

    #[test]
    fn an_idle_server_stops_and_a_used_one_stays() {
        let (servers, _) = counting();
        let (one, two) = (Path::new("/w/one"), Path::new("/w/two"));
        let idle = servers.get(one, ServerKind::TypeScript).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        servers.get(two, ServerKind::TypeScript).unwrap();
        assert_eq!(servers.of_worktree(one).len(), 1);
        let stopped = servers.stop_idle(Duration::from_millis(50));
        assert_eq!(stopped, [(one.to_path_buf(), ServerKind::TypeScript)]);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while idle.is_alive() && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert!(!idle.is_alive(), "the idle server was shut down");
        assert_eq!(servers.running(), [(two.to_path_buf(), ServerKind::TypeScript)]);
        assert!(servers.of_worktree(one).is_empty());
    }

    #[test]
    fn servers_of_worktrees_without_sessions_stop() {
        let (servers, _) = counting();
        let (one, two) = (Path::new("/w/one"), Path::new("/w/two"));
        servers.get(one, ServerKind::TypeScript).unwrap();
        servers.get(one, ServerKind::Rust).unwrap();
        servers.get(two, ServerKind::Rust).unwrap();
        let stopped = servers.stop_unless(|root| root == two);
        assert_eq!(stopped.len(), 2);
        assert_eq!(servers.running(), [(two.to_path_buf(), ServerKind::Rust)]);
    }

    #[test]
    fn an_untrusted_repository_starts_no_server_until_it_is_trusted() {
        let (servers, starts) = counting();
        let servers = servers.with_trust(Trust::nobody());
        let root = Path::new("/w/cloned");
        let error = servers.get(root, ServerKind::Rust).unwrap_err();
        assert_eq!(error, Error::Untrusted(root.to_path_buf()));
        assert_eq!(starts.load(Ordering::SeqCst), 0, "nothing ran");
        servers.trust().decide(root, true).unwrap();
        servers.get(root, ServerKind::Rust).unwrap();
        assert_eq!(starts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_missing_server_is_reported_as_not_installed() {
        let servers = Servers::with_starter(|_, kind| {
            Err(Error::NotInstalled(discovery::NotInstalled {
                kind,
                looked_for: vec![kind.name()],
                hint: kind.install_hint(),
            }))
        });
        let error = servers.get(Path::new("/w"), ServerKind::Rust).unwrap_err();
        assert!(error.to_string().contains("rustup component add rust-analyzer"), "{error}");
    }
}
