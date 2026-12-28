//! The `hangar` CLI's requests for the window, as hangard forwards them: `show`, `next`, `open`,
//! `diff`, `filter`, `view`, `present` and `shot --view`, and a second `hangar-next`'s raise. The ones that change the screen wait their turn
//! (`hangar_core::turn`), and the user's own clicks push every agent back.

use iced::Task;

use super::{App, Message, UiAction, now_ms};
use crate::ide::Cmd;
use hangar_core::control::{NOT_FOUND_SESSION, Request, Target};
use hangar_core::turn::Ticket;
use hangar_proto::code::ReviewBase;

impl App {
    /// A request from the CLI: one that changes the screen waits its turn, the rest run now.
    pub(super) fn ui_request(&mut self, request: Request) -> Task<Message> {
        if !request.action.changes_screen() {
            return self.ui_run(request);
        }
        let ticket = Ticket {
            id: request.id.clone(),
            holder: request.holder(),
            deadline_ms: request.deadline_ms,
            payload: request,
        };
        self.turns.push(ticket);
        self.ui_turns()
    }

    /// The user chose what is on screen: agents wait before changing it.
    pub(super) fn user_chose(&mut self) {
        if !self.granting {
            self.turns.user_acted(now_ms());
        }
    }

    /// Runs the requests whose turn came and answers the ones that waited too long; on every
    /// tick while any waits.
    pub(super) fn ui_turns(&mut self) -> Task<Message> {
        if self.turns.waiting() == 0 {
            return Task::none();
        }
        let poll = self.turns.poll(now_ms());
        for ticket in poll.expired {
            let message = "se acabó el tiempo esperando el turno de la pantalla";
            self.send(|l| l.answer(&ticket.id, false, message));
        }
        let mut tasks = Vec::new();
        for ticket in poll.granted {
            self.granting = true;
            tasks.push(self.ui_run(ticket.payload));
            self.granting = false;
        }
        Task::batch(tasks)
    }

    fn ui_run(&mut self, request: Request) -> Task<Message> {
        let answer =
            |app: &App, ok: bool, message: &str| app.send(|l| l.answer(&request.id, ok, message));
        match request.action.clone() {
            UiAction::Show { session } if self.session(&session).is_some() => {
                self.show(session);
                answer(self, true, "en pantalla");
            }
            UiAction::Open { session, what } if self.session(&session).is_some() => {
                self.show(session.clone());
                let (task, said) = self.ui_open(&session, what);
                answer(self, true, said);
                return task;
            }
            UiAction::Filter { record } => {
                self.filters = crate::cards::filters_from(&record);
                self.pr_filter = record.pr.clone();
                self.reorder(true);
                // Kept like a filter picked by hand, so a restart opens the list the same way.
                let current = self.record("");
                if self.config.as_ref().is_some_and(|c| c.filters != current) {
                    self.save(|c| c.filters = current);
                }
                answer(self, true, "filtrado");
            }
            UiAction::Raise { args } => {
                let task = self.raise(&args);
                answer(self, true, "ventana al frente");
                return task;
            }
            UiAction::SaveView { record } if !record.name.trim().is_empty() => {
                self.save(|c| match c.views.iter_mut().find(|v| v.name == record.name) {
                    Some(view) => *view = record,
                    None => c.views.push(record),
                });
                answer(self, true, "vista guardada");
            }
            UiAction::Present { deck, add, at } => {
                let (task, said) = self.present(request.caller.clone(), deck, add, at);
                match said {
                    Ok(said) => answer(self, true, &said),
                    Err(why) => answer(self, false, &why),
                }
                return task;
            }
            UiAction::Show { .. } | UiAction::Open { .. } => answer(self, false, NOT_FOUND_SESSION),
            _ => answer(self, false, "hangar-next todavía no hace esto"),
        }
        Task::none()
    }

    /// A second `hangar-next` started for this profile: the options it was given run here as
    /// they would have at its start (`--open`, `--type`, `--view`, `--leader`), and the window
    /// comes out of the taskbar to the front.
    fn raise(&mut self, args: &[String]) -> Task<Message> {
        let mut rest = Vec::new();
        if let Ok(asked) = crate::script::Script::parse(args, &mut rest) {
            if asked.open.is_some() || asked.open_session.is_some() {
                self.script.open = asked.open;
                self.script.open_session = asked.open_session;
                self.script.typed = asked.typed;
            }
            if asked.view.is_some() {
                self.script.view = asked.view;
            }
            if asked.leader {
                self.keymap.press(self.keymap.leader);
                self.guide = true;
            }
        }
        let script = self.run_script();
        let front = iced::window::latest().and_then(|window| {
            iced::window::minimize(window, false).chain(iced::window::gain_focus(window))
        });
        Task::batch([script, front])
    }

    /// The view `hangar open`, `hangar diff` or `hangar shot --view` names, on the session just
    /// put on screen, and what to answer.
    fn ui_open(&mut self, session: &str, what: Target) -> (Task<Message>, &'static str) {
        let review = |base| Some(Cmd::Review(base));
        let cmd = match what {
            Target::Chat => {
                if !self.chat_on(session) {
                    let _ = self.toggle_chat();
                }
                return (Task::none(), "en pantalla, como conversación");
            }
            Target::File { path, line } => {
                let line = line.and_then(|l| u32::try_from(l).ok()).filter(|l| *l > 0);
                return (self.open_file(Some(session), &path, line, None, false), "en pantalla");
            }
            Target::Diff { .. } | Target::Changes => review(ReviewBase::Uncommitted),
            Target::Branch => review(ReviewBase::Branch),
            Target::Files => Some(Cmd::Explorer),
        };
        if self.chat_on(session) {
            let _ = self.toggle_chat();
        }
        (self.code_show(session, cmd), "en pantalla")
    }
}
