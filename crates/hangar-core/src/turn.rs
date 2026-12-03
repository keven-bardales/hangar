//! Whose turn it is to change what is on screen.
//!
//! Several agents may each ask Hangar to show a session at once. Without an order the window
//! would jump between them faster than the user can read. So requests that change the screen wait
//! in a queue, first come first served: one agent holds the screen at a time, keeps it for at
//! least `MIN_HOLD_MS`, and a request that waits past its deadline is dropped and answered as
//! timed out. The user's own clicks never wait: they push every agent back by `USER_HOLD_MS`.
//!
//! GTK-free, with the clock passed in, so the order is unit tested.

use std::collections::VecDeque;

/// How long an agent keeps the screen before the next one in line may change it, so a screen
/// shown by one agent stays up long enough to be read.
pub const MIN_HOLD_MS: u64 = 8_000;

/// How long agents wait after the user chose a session or typed himself: what he is looking at is
/// his decision.
pub const USER_HOLD_MS: u64 = 15_000;

/// One request waiting for the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket<T> {
    pub id: String,
    /// Who asks: the caller's pane id, or a fixed name for a terminal outside Hangar.
    pub holder: String,
    pub deadline_ms: u64,
    pub payload: T,
}

/// What one look at the queue decided.
#[derive(Debug, PartialEq, Eq)]
pub struct Poll<T> {
    /// Waited past their deadline; answer them as timed out.
    pub expired: Vec<Ticket<T>>,
    /// May change the screen now, in this order.
    pub granted: Vec<Ticket<T>>,
}

#[derive(Debug)]
pub struct Turns<T> {
    queue: VecDeque<Ticket<T>>,
    holder: Option<String>,
    held_since_ms: u64,
    user_ms: u64,
}

impl<T> Default for Turns<T> {
    fn default() -> Self {
        Turns { queue: VecDeque::new(), holder: None, held_since_ms: 0, user_ms: 0 }
    }
}

impl<T> Turns<T> {
    pub fn push(&mut self, ticket: Ticket<T>) {
        self.queue.push_back(ticket);
    }

    /// The user changed the screen himself, or typed into it. Nobody holds it after that.
    pub fn user_acted(&mut self, at_ms: u64) {
        if at_ms > self.user_ms {
            self.user_ms = at_ms;
            self.holder = None;
        }
    }

    pub fn waiting(&self) -> usize {
        self.queue.len()
    }

    pub fn poll(&mut self, now_ms: u64) -> Poll<T> {
        let mut expired = Vec::new();
        let mut kept = VecDeque::new();
        for ticket in self.queue.drain(..) {
            match ticket.deadline_ms <= now_ms {
                true => expired.push(ticket),
                false => kept.push_back(ticket),
            }
        }
        self.queue = kept;

        let mut granted = Vec::new();
        let user_free = now_ms >= self.user_ms.saturating_add(USER_HOLD_MS) || self.user_ms == 0;
        if !user_free {
            return Poll { expired, granted };
        }
        while let Some(head) = self.queue.front() {
            let same = self.holder.as_deref() == Some(head.holder.as_str());
            let free =
                self.holder.is_none() || now_ms >= self.held_since_ms.saturating_add(MIN_HOLD_MS);
            if !same && !free {
                break;
            }
            let Some(ticket) = self.queue.pop_front() else { break };
            if !same {
                self.holder = Some(ticket.holder.clone());
                self.held_since_ms = now_ms;
            }
            granted.push(ticket);
        }
        Poll { expired, granted }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket(id: &str, holder: &str, deadline_ms: u64) -> Ticket<()> {
        Ticket { id: id.into(), holder: holder.into(), deadline_ms, payload: () }
    }

    fn ids(tickets: &[Ticket<()>]) -> Vec<&str> {
        tickets.iter().map(|t| t.id.as_str()).collect()
    }

    #[test]
    fn first_request_takes_the_screen_at_once() {
        let mut turns = Turns::default();
        turns.push(ticket("a1", "a", 100_000));
        assert_eq!(ids(&turns.poll(1_000).granted), ["a1"]);
    }

    #[test]
    fn others_wait_in_order_for_the_minimum_hold() {
        let mut turns = Turns::default();
        turns.push(ticket("a1", "a", 100_000));
        turns.push(ticket("b1", "b", 100_000));
        turns.push(ticket("c1", "c", 100_000));
        assert_eq!(ids(&turns.poll(1_000).granted), ["a1"]);
        assert!(turns.poll(1_000 + MIN_HOLD_MS - 1).granted.is_empty());
        assert_eq!(ids(&turns.poll(1_000 + MIN_HOLD_MS).granted), ["b1"]);
        assert!(turns.poll(1_000 + MIN_HOLD_MS + 1).granted.is_empty());
        assert_eq!(ids(&turns.poll(1_000 + 2 * MIN_HOLD_MS).granted), ["c1"]);
        assert_eq!(turns.waiting(), 0);
    }

    #[test]
    fn the_holder_may_change_the_screen_again_during_its_hold() {
        let mut turns = Turns::default();
        turns.push(ticket("a1", "a", 100_000));
        turns.poll(1_000);
        turns.push(ticket("a2", "a", 100_000));
        assert_eq!(ids(&turns.poll(2_000).granted), ["a2"]);
    }

    #[test]
    fn the_holder_does_not_jump_the_queue() {
        let mut turns = Turns::default();
        turns.push(ticket("a1", "a", 100_000));
        turns.poll(1_000);
        turns.push(ticket("b1", "b", 100_000));
        turns.push(ticket("a2", "a", 100_000));
        assert!(turns.poll(2_000).granted.is_empty());
        assert_eq!(ids(&turns.poll(1_000 + MIN_HOLD_MS).granted), ["b1"]);
    }

    #[test]
    fn a_request_that_waits_past_its_deadline_expires() {
        let mut turns = Turns::default();
        turns.push(ticket("a1", "a", 100_000));
        turns.push(ticket("b1", "b", 3_000));
        turns.push(ticket("c1", "c", 100_000));
        turns.poll(1_000);
        let poll = turns.poll(3_000);
        assert_eq!(ids(&poll.expired), ["b1"]);
        assert!(poll.granted.is_empty());
        assert_eq!(ids(&turns.poll(1_000 + MIN_HOLD_MS).granted), ["c1"]);
    }

    #[test]
    fn the_users_click_pushes_every_agent_back() {
        let mut turns = Turns::default();
        turns.push(ticket("a1", "a", 100_000));
        turns.poll(1_000);
        turns.user_acted(2_000);
        turns.push(ticket("a2", "a", 100_000));
        turns.push(ticket("b1", "b", 100_000));
        assert!(turns.poll(2_000 + USER_HOLD_MS - 1).granted.is_empty());
        assert_eq!(ids(&turns.poll(2_000 + USER_HOLD_MS).granted), ["a2"]);
    }
}
