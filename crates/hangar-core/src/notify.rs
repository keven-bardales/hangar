use crate::status::State;

/// How many notifications are kept. Older ones fall off the end: a list nobody can reach the
/// bottom of is a list nobody reads.
const KEEP: usize = 50;

/// Something a session did that the user may have missed because he was looking elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    /// The session it came from, so clicking the entry goes there.
    pub pane: String,
    pub title: String,
    pub project: String,
    pub state: State,
    pub at_ms: u64,
    pub read: bool,
}

impl Notification {
    /// The one line the list and the desktop notification both show.
    pub fn summary(&self) -> String {
        match self.state {
            State::NeedsYou => format!("Te necesita: {}", self.title),
            State::Done => format!("Terminó: {}", self.title),
            State::Working => format!("Trabajando: {}", self.title),
            State::Paused => format!("En pausa: {}", self.title),
        }
    }
}

/// The notifications, newest first.
#[derive(Debug, Default)]
pub struct Inbox {
    items: Vec<Notification>,
}

impl Inbox {
    /// Records a notification, unless the same session already has an unread one in the same
    /// state. An agent that keeps asking should not fill the list with the same line.
    pub fn push(&mut self, notification: Notification) -> bool {
        let duplicate = self
            .items
            .iter()
            .any(|n| !n.read && n.pane == notification.pane && n.state == notification.state);
        if duplicate {
            return false;
        }
        self.items.insert(0, notification);
        self.items.truncate(KEEP);
        true
    }

    pub fn items(&self) -> &[Notification] {
        &self.items
    }

    pub fn unread(&self) -> usize {
        self.items.iter().filter(|n| !n.read).count()
    }

    /// Whether this one session is holding something the user has not read.
    pub fn has_unread(&self, pane: &str) -> bool {
        self.items.iter().any(|n| !n.read && n.pane == pane)
    }

    /// The sessions holding something the user has not read yet, which is what the sidebar's
    /// `sin leer` filter keeps. Owned ids, so the caller can drop the borrow before it reads
    /// anything else off the app.
    pub fn unread_panes(&self) -> std::collections::HashSet<String> {
        self.items.iter().filter(|n| !n.read).map(|n| n.pane.clone()).collect()
    }

    /// Marks everything from one session as read, which is what opening that session means.
    pub fn mark_read(&mut self, pane: &str) {
        for item in self.items.iter_mut().filter(|n| n.pane == pane) {
            item.read = true;
        }
    }

    pub fn mark_all_read(&mut self) {
        for item in self.items.iter_mut() {
            item.read = true;
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Drops everything from a session that no longer exists.
    pub fn forget(&mut self, pane: &str) {
        self.items.retain(|n| n.pane != pane);
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Whether a change of state is worth telling the user about.
///
/// Only two transitions are: a session that starts asking for him, and one that finishes while
/// he is looking at another. Everything else is noise he did not ask for, and a notification he
/// did not want is worse than none.
pub fn worth_telling(before: State, after: State, is_active: bool) -> bool {
    if before == after {
        return false;
    }
    match after {
        State::NeedsYou => true,
        State::Done => before == State::Working && !is_active,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(pane: &str, state: State) -> Notification {
        Notification {
            pane: pane.into(),
            title: format!("tarea de {pane}"),
            project: "proyecto".into(),
            state,
            at_ms: 1,
            read: false,
        }
    }

    #[test]
    fn tells_when_a_session_starts_asking() {
        assert!(worth_telling(State::Working, State::NeedsYou, false));
        assert!(worth_telling(State::Working, State::NeedsYou, true));
        assert!(worth_telling(State::Done, State::NeedsYou, false));
    }

    #[test]
    fn tells_when_work_finished_somewhere_he_is_not_looking() {
        assert!(worth_telling(State::Working, State::Done, false));
        assert!(!worth_telling(State::Working, State::Done, true), "he is watching it");
        assert!(!worth_telling(State::Paused, State::Done, false), "it was not working");
    }

    #[test]
    fn stays_quiet_about_everything_else() {
        assert!(!worth_telling(State::Done, State::Done, false));
        assert!(!worth_telling(State::Done, State::Working, false));
        assert!(!worth_telling(State::Working, State::Paused, false));
    }

    #[test]
    fn newest_comes_first_and_unread_is_counted() {
        let mut inbox = Inbox::default();
        assert!(inbox.push(notification("a", State::NeedsYou)));
        assert!(inbox.push(notification("b", State::Done)));
        assert_eq!(inbox.items()[0].pane, "b");
        assert_eq!(inbox.unread(), 2);
    }

    #[test]
    fn the_same_session_does_not_repeat_itself_while_unread() {
        let mut inbox = Inbox::default();
        assert!(inbox.push(notification("a", State::NeedsYou)));
        assert!(!inbox.push(notification("a", State::NeedsYou)), "same session, same state");
        assert!(inbox.push(notification("a", State::Done)), "a different state is news");
        assert_eq!(inbox.items().len(), 2);

        inbox.mark_all_read();
        assert!(inbox.push(notification("a", State::NeedsYou)), "read again means it can repeat");
    }

    #[test]
    fn opening_a_session_reads_only_its_own() {
        let mut inbox = Inbox::default();
        inbox.push(notification("a", State::NeedsYou));
        inbox.push(notification("b", State::NeedsYou));
        inbox.mark_read("a");
        assert_eq!(inbox.unread(), 1);
        assert!(!inbox.items().iter().find(|n| n.pane == "b").unwrap().read);
    }

    #[test]
    fn lists_the_sessions_with_something_unread() {
        let mut inbox = Inbox::default();
        inbox.push(notification("a", State::NeedsYou));
        inbox.push(notification("b", State::Done));
        let both = std::collections::HashSet::from(["a".to_string(), "b".to_string()]);
        assert_eq!(inbox.unread_panes(), both);

        assert!(inbox.has_unread("a"));
        assert!(!inbox.has_unread("nobody"));

        inbox.mark_read("a");
        let only_b = std::collections::HashSet::from(["b".to_string()]);
        assert_eq!(inbox.unread_panes(), only_b);
        assert!(!inbox.has_unread("a"), "it was just read");

        inbox.mark_all_read();
        assert!(inbox.unread_panes().is_empty(), "nothing is unread once it is all read");
    }

    #[test]
    fn a_closed_session_takes_its_notifications_with_it() {
        let mut inbox = Inbox::default();
        inbox.push(notification("a", State::NeedsYou));
        inbox.push(notification("b", State::NeedsYou));
        inbox.forget("a");
        assert_eq!(inbox.items().len(), 1);
        assert_eq!(inbox.items()[0].pane, "b");
    }

    #[test]
    fn the_list_has_an_end() {
        let mut inbox = Inbox::default();
        for index in 0..KEEP + 10 {
            let mut n = notification(&format!("pane{index}"), State::NeedsYou);
            n.at_ms = index as u64;
            inbox.push(n);
        }
        assert_eq!(inbox.items().len(), KEEP);
        assert_eq!(inbox.items()[0].pane, format!("pane{}", KEEP + 9), "newest survives");
    }

    #[test]
    fn each_state_says_what_happened() {
        assert!(notification("a", State::NeedsYou).summary().starts_with("Te necesita:"));
        assert!(notification("a", State::Done).summary().starts_with("Terminó:"));
    }
}
