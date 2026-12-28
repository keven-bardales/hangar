//! What waits to be written to one client, bounded in bytes so a client that stops reading
//! never grows the daemon's memory, and never blocks the terminal threads that feed it.
//!
//! Frames are encoded when they are queued, so the bound counts the bytes that will go on the
//! socket. When a session's output would take the queue past [`QUEUE_BYTES`], what is queued
//! of that session is dropped and the session is marked behind: its output is dropped too
//! until the client has read everything left in the queue. Then the writer hears which
//! sessions fell behind ([`Next::CaughtUp`]) and sends each a fresh snapshot of its screen.
//!
//! Messages are never dropped one by one, since a client cannot rebuild them; a client whose
//! messages alone pass twice the bound is disconnected with a [`DaemonMessage::Bye`].

use crate::daemon::Out;
use hangar_proto::{DaemonMessage, Frame, encode};
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How many bytes of output may wait for one client before its oldest output of the session
/// that overflows is dropped. A tuning choice: a few seconds of a busy agent at full speed.
pub const QUEUE_BYTES: usize = 8 * 1024 * 1024;

/// What the writer thread does next.
pub enum Next {
    /// Write these bytes, one encoded frame.
    Frame(Vec<u8>),
    /// The client read everything queued; these sessions lost output and need a snapshot.
    CaughtUp(Vec<String>),
    /// Nothing more will be queued: the writer ends.
    Closed,
}

#[derive(Default)]
struct State {
    /// Encoded frames, each with the session its output belongs to (`None` for a message) and
    /// whether it counts toward the bound.
    frames: VecDeque<(Option<String>, Vec<u8>, bool, Instant)>,
    /// Every byte queued.
    bytes: usize,
    /// The bytes that count toward the bound: everything but snapshots.
    counted: usize,
    /// Sessions whose output is being dropped until the queue drains.
    behind: HashSet<String>,
    /// Sessions handed to the writer for a snapshot, still dropping output until it is taken.
    redrawing: HashSet<String>,
    /// No more frames are taken; the writer ends once the queue is empty.
    closing: bool,
}

pub struct Outbox {
    state: Mutex<State>,
    ready: Condvar,
    limit: usize,
}

impl Outbox {
    pub fn new(limit: usize) -> Arc<Outbox> {
        Arc::new(Outbox { state: Mutex::new(State::default()), ready: Condvar::new(), limit })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Queues a message or a session's output. False once the client is gone, so a terminal
    /// stops feeding it; true when the output was dropped because the client is behind.
    pub fn send(&self, out: Out) -> bool {
        match out {
            Out::Message(message) => self.push(None, Frame::Message(*message), true),
            Out::Output(session, bytes) => {
                let tag = Some(session.clone());
                self.push(tag, Frame::Output { session, bytes }, true)
            }
        }
    }

    /// Queues part of a snapshot, past the bound: a snapshot is what a client that fell
    /// behind catches up with, so dropping it would leave the client behind for good.
    pub fn send_snapshot(&self, session: &str, bytes: Vec<u8>) -> bool {
        let frame = Frame::Output { session: session.to_string(), bytes };
        self.push(Some(session.to_string()), frame, false)
    }

    fn push(&self, session: Option<String>, frame: Frame<DaemonMessage>, bounded: bool) -> bool {
        let Ok(bytes) = encode(&frame) else { return true };
        let mut state = self.lock();
        if state.closing {
            return false;
        }
        if let Some(id) = &session
            && bounded
        {
            if state.behind.contains(id) || state.redrawing.contains(id) {
                return true;
            }
            if state.counted + bytes.len() > self.limit {
                state.frames.retain(|(tag, ..)| tag.as_ref() != Some(id));
                state.bytes = state.frames.iter().map(|(_, f, ..)| f.len()).sum();
                state.counted =
                    state.frames.iter().filter(|(_, _, c, _)| *c).map(|(_, f, ..)| f.len()).sum();
                state.behind.insert(id.clone());
                return true;
            }
        }
        if session.is_none() && state.counted + bytes.len() > self.limit * 2 {
            drop(state);
            self.close("this client stopped reading and fell too far behind");
            return false;
        }
        state.bytes += bytes.len();
        if bounded {
            state.counted += bytes.len();
        }
        state.frames.push_back((session, bytes, bounded, Instant::now()));
        self.ready.notify_all();
        true
    }

    /// Blocks until there is something for the writer to do.
    pub fn next(&self) -> Next {
        let mut state = self.lock();
        loop {
            if let Some((session, frame, counted, queued)) = state.frames.pop_front() {
                let waited = queued.elapsed();
                if session.is_some() && waited > Duration::from_millis(1) {
                    hangar_core::latency::log("hangard", "output waited for its client", waited);
                }
                state.bytes -= frame.len();
                if counted {
                    state.counted -= frame.len();
                }
                self.ready.notify_all();
                return Next::Frame(frame);
            }
            if state.closing {
                return Next::Closed;
            }
            if !state.behind.is_empty() {
                let sessions: Vec<String> = state.behind.drain().collect();
                state.redrawing.extend(sessions.iter().cloned());
                return Next::CaughtUp(sessions);
            }
            state = self.ready.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    /// The session's snapshot is about to be queued: its output flows again after it.
    pub fn redrawn(&self, session: &str) {
        self.lock().redrawing.remove(session);
    }

    /// Ends the connection after what is queued: a [`DaemonMessage::Bye`] with `reason` goes
    /// last.
    pub fn finish(&self, reason: &str) {
        let bye = encode(&Frame::Message(DaemonMessage::Bye { reason: reason.to_string() }));
        let mut state = self.lock();
        if state.closing {
            return;
        }
        if let Ok(bye) = bye {
            state.bytes += bye.len();
            state.frames.push_back((None, bye, false, Instant::now()));
        }
        state.closing = true;
        self.ready.notify_all();
    }

    /// Ends the connection now: what is queued is dropped and only the goodbye is written.
    pub fn close(&self, reason: &str) {
        {
            let mut state = self.lock();
            state.frames.clear();
            state.bytes = 0;
            state.counted = 0;
        }
        self.finish(reason);
    }

    /// Stops queueing for a client the socket no longer reaches, and frees what waits.
    pub fn shut(&self) {
        let mut state = self.lock();
        state.frames.clear();
        state.bytes = 0;
        state.counted = 0;
        state.closing = true;
        self.ready.notify_all();
    }

    /// The bytes waiting to be written.
    #[cfg(test)]
    pub fn queued_bytes(&self) -> usize {
        self.lock().bytes
    }

    /// Waits until the writer has taken everything queued, or `timeout` passes.
    pub fn wait_empty(&self, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        let mut state = self.lock();
        while !state.frames.is_empty() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = match self.ready.wait_timeout(state, left) {
                Ok((state, _)) => state,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hangar_proto::read_frame;
    use std::io::Cursor;

    fn decode(bytes: Vec<u8>) -> Frame<DaemonMessage> {
        read_frame(&mut Cursor::new(bytes)).unwrap().unwrap()
    }

    #[test]
    fn a_client_that_never_reads_stays_under_the_bound_while_another_gets_everything() {
        const FLOOD: usize = 60 * 1024 * 1024;
        const CHUNK: usize = 64 * 1024;
        let (stuck, reading) = (Outbox::new(QUEUE_BYTES), Outbox::new(QUEUE_BYTES));
        let reader = reading.clone();
        let drained = std::thread::spawn(move || {
            let mut got = 0;
            while let Next::Frame(bytes) = reader.next() {
                if let Frame::Output { bytes, .. } = decode(bytes) {
                    got += bytes.len();
                }
            }
            got
        });
        let started = Instant::now();
        let mut most = 0;
        for _ in 0..FLOOD / CHUNK {
            // The terminal thread feeds every watcher; neither may make it wait.
            assert!(stuck.send(Out::Output("s".into(), vec![b'x'; CHUNK])));
            assert!(reading.send(Out::Output("s".into(), vec![b'x'; CHUNK])));
            most = most.max(stuck.queued_bytes());
            while reading.queued_bytes() > QUEUE_BYTES / 2 {
                std::thread::yield_now();
            }
        }
        reading.finish("done");
        assert_eq!(drained.join().unwrap(), FLOOD, "the reading client got every byte");
        assert!(most <= QUEUE_BYTES, "{most} bytes waited for a client that never read");
        assert!(started.elapsed() < Duration::from_secs(60));

        let mut frames = 0;
        let caught_up = loop {
            match stuck.next() {
                Next::Frame(_) => frames += 1,
                Next::CaughtUp(sessions) => break sessions,
                Next::Closed => panic!("closed instead of catching up"),
            }
        };
        assert_eq!(frames, 0, "what was queued of the session went with the overflow");
        assert_eq!(caught_up, vec!["s".to_string()], "the dropped session gets a snapshot");
        assert!(stuck.send(Out::Output("s".into(), b"late".to_vec())));
        assert_eq!(stuck.queued_bytes(), 0, "output waits for the snapshot");
        stuck.redrawn("s");
        assert!(stuck.send_snapshot("s", vec![b'y'; QUEUE_BYTES + 1]), "a snapshot is never cut");
        assert!(stuck.send(Out::Output("s".into(), b"after".to_vec())));
        assert!(stuck.queued_bytes() > QUEUE_BYTES);
    }

    #[test]
    fn one_session_falling_behind_leaves_the_others_and_the_messages() {
        let outbox = Outbox::new(1024);
        assert!(outbox.send(Out::Output("a".into(), vec![b'a'; 300])));
        assert!(outbox.send(Out::message(DaemonMessage::Bell { session: "a".into() })));
        assert!(outbox.send(Out::Output("b".into(), vec![b'b'; 300])));
        assert!(outbox.send(Out::Output("a".into(), vec![b'a'; 600])));
        let mut kinds = Vec::new();
        loop {
            match outbox.next() {
                Next::Frame(bytes) => kinds.push(match decode(bytes) {
                    Frame::Output { session, .. } => session,
                    Frame::Message(_) => "message".into(),
                    Frame::Input { .. } => "input".into(),
                }),
                Next::CaughtUp(sessions) => {
                    assert_eq!(sessions, vec!["a".to_string()]);
                    break;
                }
                Next::Closed => panic!("closed"),
            }
        }
        assert_eq!(kinds, vec!["message", "b"]);
    }

    #[test]
    fn messages_past_twice_the_bound_end_the_connection_with_a_reason() {
        let outbox = Outbox::new(1024);
        let title = |n: usize| DaemonMessage::Title { session: "a".into(), title: "t".repeat(n) };
        let mut sent = 0;
        while outbox.send(Out::message(title(200))) {
            sent += 1;
            assert!(sent < 100, "messages are bounded too");
        }
        let Next::Frame(bye) = outbox.next() else { panic!("the goodbye is written") };
        match decode(bye) {
            Frame::Message(DaemonMessage::Bye { reason }) => assert!(reason.contains("behind")),
            other => panic!("{other:?}"),
        }
        assert!(matches!(outbox.next(), Next::Closed));
        assert!(!outbox.send(Out::message(title(1))));
    }
}
