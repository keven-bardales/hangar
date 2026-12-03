//! The bell: what each session did that the user may have missed. The window watches the
//! daemon's session list for changes of state and keeps them in a `hangar_core::notify::Inbox`,
//! which decides, as the GTK window does, that only two changes notify: a session starts
//! asking, and one finishes while another is on screen. "No molestar" holds the desktop toast
//! back; the list still gets the entry.

use hangar_core::notify::{self, Inbox, Notification};
use hangar_core::status::State;
use hangar_proto::SessionInfo;
use std::collections::HashMap;

/// The state each session had in the last list, so a change can be told apart from a repeat.
#[derive(Debug, Default)]
pub struct Watch {
    states: HashMap<String, State>,
    primed: bool,
}

impl Watch {
    /// The notifications this list brings. The first list only learns the states: what was
    /// already asking when the window opened is the attention row's, not news.
    pub fn observe(
        &mut self,
        sessions: &[SessionInfo],
        on_screen: Option<&str>,
        now_ms: u64,
    ) -> Vec<Notification> {
        let mut fresh = Vec::new();
        let mut states = HashMap::with_capacity(sessions.len());
        for session in sessions {
            let state = State::from_slug(&session.state).unwrap_or(State::Done);
            if self.primed
                && let Some(before) = self.states.get(&session.id)
                && notify::worth_telling(*before, state, on_screen == Some(session.id.as_str()))
            {
                let title = match session.name.trim() {
                    "" => "claude".to_string(),
                    name => name.to_string(),
                };
                fresh.push(Notification {
                    pane: session.id.clone(),
                    title,
                    project: session.project.clone(),
                    state,
                    at_ms: now_ms,
                    read: false,
                });
            }
            states.insert(session.id.clone(), state);
        }
        self.states = states;
        self.primed = true;
        fresh
    }
}

/// Puts the new notifications in the inbox and drops the entries of sessions that are gone.
/// Returns the ones the inbox took, which are the ones worth a toast.
pub fn record(
    inbox: &mut Inbox,
    fresh: Vec<Notification>,
    sessions: &[SessionInfo],
) -> Vec<Notification> {
    let gone: Vec<String> = inbox
        .items()
        .iter()
        .filter(|n| !sessions.iter().any(|s| s.id == n.pane))
        .map(|n| n.pane.clone())
        .collect();
    for pane in gone {
        inbox.forget(&pane);
    }
    fresh.into_iter().filter(|n| inbox.push(n.clone())).collect()
}

/// The count beside the bell's icon: empty with nothing unread, "N" with unread entries, and
/// no bell at all when the list is empty.
pub fn bell_label(inbox: &Inbox) -> Option<String> {
    match (inbox.is_empty(), inbox.unread()) {
        (true, _) => None,
        (false, 0) => Some(String::new()),
        (false, n) => Some(n.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, state: &str) -> SessionInfo {
        SessionInfo {
            id: id.into(),
            name: format!("tarea {id}"),
            project: "hangar".into(),
            state: state.into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_asking_and_finishing_elsewhere_notify_and_the_first_list_is_quiet() {
        let mut watch = Watch::default();
        let first = [session("a", "needs-you"), session("b", "working"), session("c", "working")];
        assert!(watch.observe(&first, None, 1).is_empty(), "the first list only learns");
        let second = [session("a", "needs-you"), session("b", "done"), session("c", "done")];
        let fresh = watch.observe(&second, Some("c"), 2);
        assert_eq!(fresh.len(), 1, "c finished on screen, so only b notifies");
        assert_eq!(fresh[0].summary(), "Terminó: tarea b");
        assert_eq!((fresh[0].at_ms, fresh[0].read), (2, false));
        let third = [session("a", "working"), session("b", "needs-you"), session("c", "paused")];
        let fresh = watch.observe(&third, None, 3);
        assert_eq!(fresh.iter().map(|n| n.summary()).collect::<Vec<_>>(), ["Te necesita: tarea b"]);
        let new_one = [session("a", "working"), session("d", "needs-you")];
        assert!(watch.observe(&new_one, None, 4).is_empty(), "a new session is not news");
    }

    #[test]
    fn the_inbox_drops_repeats_and_gone_sessions_and_the_bell_counts_unread() {
        let mut inbox = Inbox::default();
        assert_eq!(bell_label(&inbox), None);
        let mut watch = Watch::default();
        watch.observe(&[session("a", "working")], None, 0);
        let fresh = watch.observe(&[session("a", "needs-you")], None, 1);
        assert_eq!(record(&mut inbox, fresh, &[session("a", "needs-you")]).len(), 1);
        assert_eq!(bell_label(&inbox).as_deref(), Some("1"));
        watch.observe(&[session("a", "working")], None, 2);
        let again = watch.observe(&[session("a", "needs-you")], None, 3);
        assert!(record(&mut inbox, again, &[session("a", "needs-you")]).is_empty());
        inbox.mark_all_read();
        assert_eq!(bell_label(&inbox).as_deref(), Some(""));
        record(&mut inbox, Vec::new(), &[]);
        assert_eq!(bell_label(&inbox), None, "a closed session's entries go with it");
    }
}
