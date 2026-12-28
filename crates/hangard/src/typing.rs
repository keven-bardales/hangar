//! The keys one client types, written to their terminal at once.
//!
//! Finding a session's terminal and noting who typed into it both take the daemon's state
//! lock, which the tick holds while it surveys every session and saves the config. A key that
//! waited for it reached the program late, and every key behind it on the same connection
//! waited too. So each connection keeps the terminals it typed into: a key whose terminal is
//! known is written before anything else, and the rest of what typing changes (the typist,
//! the terminal's size, the turn being typed) is done on a thread of the connection's own,
//! in the order the keys came.

use crate::live::Live;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Weak};

pub struct Typing<F> {
    /// The terminal each session typed into last ran on, while it still runs.
    terminals: HashMap<String, Weak<Live>>,
    find: F,
    after: Sender<(String, Vec<u8>)>,
    noting: std::thread::JoinHandle<()>,
}

impl<F: Fn(&str) -> Option<Arc<Live>>> Typing<F> {
    /// `find` looks a session's terminal up; `after` runs for every key once it was written,
    /// on a thread of its own, one key after the other.
    pub fn new(find: F, after: impl Fn(&str, Vec<u8>) + Send + 'static) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel::<(String, Vec<u8>)>();
        let noting =
            std::thread::Builder::new().name("hangard typing".into()).spawn(move || {
                for (session, bytes) in rx {
                    after(&session, bytes);
                }
            })?;
        Ok(Typing { terminals: HashMap::new(), find, after: tx, noting })
    }

    /// Waits until every key was noted, so nothing is noted for a client after it left.
    pub fn finish(self) {
        drop(self.after);
        let _ = self.noting.join();
    }

    /// Writes `bytes` to the session's terminal, looking it up only the first time or once
    /// the program it knew ended, then hands the key on.
    pub fn key(&mut self, session: &str, bytes: Vec<u8>) {
        let running = |live: &Arc<Live>| !live.exited.load(Ordering::Acquire);
        let known = self.terminals.get(session).and_then(Weak::upgrade).filter(running);
        let live = known.or_else(|| {
            let found = (self.find)(session)?;
            self.terminals.insert(session.to_string(), Arc::downgrade(&found));
            Some(found)
        });
        if let Some(live) = live {
            live.write(bytes.clone());
        }
        let _ = self.after.send((session.to_string(), bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::DEFAULT_SIZE;
    use hangar_core::terminal::Launch;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// A program that shows what is typed into it: the terminal echoes it.
    fn echoing() -> Launch {
        let (program, args) = if cfg!(windows) {
            ("cmd.exe".to_string(), vec!["/Q".to_string()])
        } else {
            ("/bin/cat".to_string(), Vec::new())
        };
        Launch { program, args, cwd: std::env::temp_dir(), env: std::env::vars().collect() }
    }

    fn wait_for(seen: &Mutex<Vec<u8>>, text: &str, within: Duration) -> bool {
        let until = Instant::now() + within;
        while Instant::now() < until {
            if String::from_utf8_lossy(&seen.lock().unwrap()).contains(text) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn a_key_reaches_its_terminal_while_the_daemon_s_state_is_locked() {
        let live = Arc::new(Live::start(echoing(), DEFAULT_SIZE, Arc::new(|_| {})).unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let into = seen.clone();
        live.subscribe(
            1,
            |_| {},
            Box::new(move |bytes| {
                into.lock().unwrap().extend_from_slice(bytes);
                true
            }),
        );
        // The daemon's state: finding a terminal and noting a key both lock it.
        let state = Arc::new(Mutex::new(()));
        let (finding, noting) = (state.clone(), state.clone());
        let terminal = live.clone();
        let find = move |_: &str| {
            let _state = finding.lock().unwrap();
            Some(terminal.clone())
        };
        let noted = Arc::new(Mutex::new(Vec::new()));
        let notes = noted.clone();
        let mut typing = Typing::new(find, move |_: &str, bytes: Vec<u8>| {
            let _state = noting.lock().unwrap();
            notes.lock().unwrap().push(bytes);
        })
        .unwrap();

        typing.key("s", b"first".to_vec());
        assert!(wait_for(&seen, "first", Duration::from_secs(20)), "the program never echoed");
        let held = state.lock().unwrap();
        let typed = Instant::now();
        let typist = std::thread::spawn(move || {
            typing.key("s", b"zq7".to_vec());
            typing
        });
        let echoed = wait_for(&seen, "zq7", Duration::from_secs(5));
        let took = typed.elapsed();
        drop(held);
        typist.join().unwrap().finish();
        hangar_core::platform::process::hang_up(live.pid);
        assert!(echoed, "a key waited for the daemon's state");
        assert!(took < Duration::from_secs(2), "the key took {took:?}");
        assert_eq!(*noted.lock().unwrap(), vec![b"first".to_vec(), b"zq7".to_vec()]);
    }
}
