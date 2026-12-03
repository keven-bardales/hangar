//! "Corridas": the tests, builds and installs agents run through the machine's queue, how long
//! each waited and ran and the memory it takes, with the sidebar's footer that opens it.

use crate::typography as ty;
use hangar_core::runs::{Run, RunState, format_mb};
use hangar_core::view;
use iced::widget::{Space, button, column, container, row, scrollable, text, tooltip};
use iced::{Element, Length, Task};

use super::overlays::{hint, row_button};
use super::shell::{hover_tip, tip_box_owned};
use super::{App, Message, Overlay, UI_MEDIUM, UI_STRONG, color, now_ms};
use crate::controls;
use crate::icons::Icon;
use crate::keymap::{Action, KeyName, Stroke};
use crate::tokens::Theme as Palette;

/// How many characters of a command a row shows; the whole of it is in its tooltip.
const COMMAND_CHARS: usize = 90;
/// The state column, wide enough for "esperando memoria".
const STATE_WIDTH: f32 = 130.0;

fn shortened(command: &str) -> String {
    let line = command.lines().next().unwrap_or_default();
    match line.char_indices().nth(COMMAND_CHARS) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None if line.len() < command.trim_end().len() => format!("{line} …"),
        None => line.to_string(),
    }
}

fn state_tint(p: &Palette, state: RunState) -> iced::Color {
    color(match state {
        RunState::Running => p.state.working,
        RunState::WaitingMemory => p.state.needs,
        RunState::Queued => p.text.secondary,
        RunState::Finished => p.state.done,
        RunState::Left => p.text.tertiary,
    })
}

impl App {
    /// Whether the clock must tick for the runs: something runs or waits and its time is on
    /// screen, in the sidebar's footer (`list`) or in "Corridas".
    pub(super) fn runs_tick(&self, list: bool) -> bool {
        self.runs.as_ref().is_some_and(|r| r.active())
            && (list || matches!(self.overlay, Overlay::Runs { .. }))
    }

    /// The session each row opens, in the order "Corridas" lists them.
    fn runs_rows(&self) -> Vec<Option<String>> {
        let Some(report) = &self.runs else { return Vec::new() };
        report
            .runs
            .iter()
            .map(|r| {
                let id = r.session.as_ref().map(|s| s.id.clone()).or_else(|| r.pane.clone())?;
                self.session(&id).is_some().then_some(id)
            })
            .collect()
    }

    pub(super) fn runs_key(&mut self, stroke: Stroke) -> Task<Message> {
        let rows = self.runs_rows();
        let Overlay::Runs { at } = &mut self.overlay else { return Task::none() };
        let plain = |c: char| stroke.key == KeyName::Char(c) && !stroke.ctrl && !stroke.alt;
        if stroke.key == KeyName::Escape {
            self.overlay = Overlay::None;
        } else if plain('j') || stroke.key == KeyName::Down {
            *at = (*at + 1).min(rows.len().saturating_sub(1));
        } else if plain('k') || stroke.key == KeyName::Up {
            *at = at.saturating_sub(1);
        } else if stroke.key == KeyName::Enter
            && let Some(Some(id)) = rows.get(*at).cloned()
        {
            self.overlay = Overlay::None;
            self.show(id);
        }
        Task::none()
    }

    /// The sidebar's last line: what runs and waits now, and the memory it takes. Opens
    /// "Corridas".
    pub(super) fn runs_footer(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let (summary, busy) = match &self.runs {
            Some(report) => (report.summary(), report.active()),
            None => ("Corridas".to_string(), false),
        };
        let tint = color(if busy { p.text.secondary } else { p.text.tertiary });
        let label = controls::with_icon(
            Icon::Play,
            tint,
            text(summary).size(ty::SMALL).color(tint).wrapping(text::Wrapping::None),
        );
        let open = controls::labelled(
            label,
            controls::Kind::Ghost,
            controls::SMALL,
            Some(Message::Run(Action::Runs)),
            p,
        )
        .width(Length::Fill)
        .padding([0.0, 8.0]);
        let tip = "Tests, builds e instalaciones que corren los agentes (Ctrl+. x)".to_string();
        container(hover_tip(open, tip_box_owned(tip, p), tooltip::Position::Top))
            .padding([4, 8])
            .into()
    }

    pub(super) fn runs_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Runs { at } = &self.overlay else { return Space::new().into() };
        let machine = self.runs.as_ref().and_then(|r| r.machine).map(|m| {
            let cpu = m.cpu_percent.map(|c| format!(" · procesador {c} %")).unwrap_or_default();
            format!("Memoria {} de {}{cpu}", format_mb(m.used_mb()), format_mb(m.total_mb))
        });
        let mut header = row![text("Corridas").font(UI_STRONG).size(ty::HEADING)]
            .spacing(10)
            .align_y(iced::Alignment::Center);
        header = header.push(Space::new().width(Length::Fill));
        if let Some(machine) = machine {
            header = header.push(text(machine).size(ty::SMALL).color(color(p.text.secondary)));
        }
        let mut body = column![
            header,
            text(
                "Los tests, builds, instalaciones y navegadores que corren los agentes pasan de a \
                 uno por la cola de la máquina, para no llenar la memoria."
            )
            .size(ty::SMALL)
            .color(color(p.text.tertiary)),
        ]
        .spacing(10)
        .padding(24);
        let Some(report) = &self.runs else {
            body = body.push(
                text("hangard todavía no dijo nada de las corridas. Si esto sigue así, el daemon es anterior a esta función: reinicialo.")
                    .size(ty::BODY)
                    .color(color(p.text.secondary)),
            );
            return container(scrollable(body)).width(Length::Fill).height(Length::Fill).into();
        };
        if report.runs.is_empty() {
            body = body.push(
                text("Todavía no hubo ninguna corrida. Cuando un agente corra tests o un build, aparece acá con su memoria y cuánto tarda.")
                    .size(ty::BODY)
                    .color(color(p.text.secondary)),
            );
        }
        let rows = self.runs_rows();
        let now = now_ms();
        let mut heading_done = false;
        if report.active() {
            body = body
                .push(text("Ahora").font(UI_MEDIUM).size(ty::SMALL).color(color(p.text.tertiary)));
        }
        for (index, run) in report.runs.iter().enumerate() {
            if !run.state.is_active() && !heading_done {
                heading_done = true;
                body = body.push(
                    text("Terminadas")
                        .font(UI_MEDIUM)
                        .size(ty::SMALL)
                        .color(color(p.text.tertiary)),
                );
            }
            let session = rows.get(index).cloned().flatten();
            body = body.push(self.run_row(run, session, index == *at, now));
        }
        body = body.push(hint("j k mueven · Enter abre la sesión · Esc cierra", p));
        container(scrollable(body)).width(Length::Fill).height(Length::Fill).into()
    }

    fn run_row(
        &self,
        run: &Run,
        session: Option<String>,
        lit: bool,
        now: u64,
    ) -> Element<'_, Message> {
        let p = &self.palette;
        let who = session
            .as_deref()
            .and_then(|id| self.card(id))
            .map_or_else(|| run.who(), |card| format!("{} · {}", card.title, card.project));
        let command: Element<'_, Message> = hover_tip(
            text(shortened(&run.command))
                .font(ty::UI)
                .size(ty::BODY)
                .wrapping(text::Wrapping::None),
            tip_box_owned(run.command.clone(), p),
            tooltip::Position::Bottom,
        )
        .into();
        let mut first = row![
            text(run.state_text())
                .font(UI_MEDIUM)
                .size(ty::SMALL)
                .color(state_tint(p, run.state))
                .width(STATE_WIDTH),
            command,
            Space::new().width(Length::Fill),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        if let Some(ended) = run.ended_ms {
            first = first.push(
                text(view::humanize_age(now.saturating_sub(ended)))
                    .size(ty::SMALL)
                    .color(color(p.text.tertiary)),
            );
        }
        let mut second = row![
            Space::new().width(STATE_WIDTH),
            text(who).size(ty::SMALL).color(color(p.text.secondary)),
        ]
        .spacing(8);
        for detail in [run.time_text(now), run.memory_text()] {
            if !detail.is_empty() {
                second = second.push(text(detail).size(ty::SMALL).color(color(p.text.tertiary)));
            }
        }
        let content: Element<'_, Message> = column![first, second].spacing(2).into();
        match session {
            Some(id) => row_button(content, lit, Message::RunsOpen(id), p),
            None => button(content)
                .padding([5, 10])
                .width(Length::Fill)
                .style(move |_, status| controls::menu_row(p, true, lit, status))
                .into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ui_tests::{app, run, session, ui};
    use super::super::{App, Message, Overlay};
    use super::shortened;
    use hangar_client::RunsReport;
    use hangar_core::runs::{Run, RunSession, RunState};

    fn click(app: &mut App, label: &str) {
        let messages: Vec<Message> = {
            let mut ui = ui(app);
            ui.click(label).unwrap_or_else(|_| panic!("{label:?} is on screen"));
            ui.into_messages().collect()
        };
        run(app, messages);
    }

    fn report() -> RunsReport {
        let running = Run {
            id: "1".into(),
            state: RunState::Running,
            command: "cargo test -p hangar-core".into(),
            pane: Some("a".into()),
            session: Some(RunSession {
                id: "a".into(),
                title: "tarea a".into(),
                folder: "x".into(),
            }),
            started_ms: Some(super::now_ms() - 65_000),
            memory_mb: Some(2_150),
            peak_mb: Some(2_560),
            estimate_mb: Some(2_048),
            ..Run::default()
        };
        let finished = Run {
            id: "2".into(),
            state: RunState::Finished,
            command: "npm install".into(),
            cwd: Some("/w/web".into()),
            started_ms: Some(1_000),
            ended_ms: Some(61_000),
            peak_mb: Some(900),
            ..Run::default()
        };
        RunsReport { runs: vec![running, finished], machine: None, at_ms: 0 }
    }

    #[test]
    fn the_footer_opens_corridas_and_a_row_opens_its_session() {
        let (mut app, _) = app();
        app.snapshot.sessions = vec![session("a", "/w/hangar/x"), session("b", "/w/hangar/y")];
        app.reorder(true);
        let _ = app.update(Message::Daemon(vec![hangar_client::Event::Runs {
            id: None,
            report: report(),
        }]));
        assert!(app.counts_time(), "a running command ticks the footer's clock");
        click(&mut app, "1 corriendo · 2,1 GB");
        assert!(matches!(app.overlay, Overlay::Runs { .. }));
        {
            let mut ui = ui(&app);
            for part in ["corriendo", "terminó", "Terminadas", "pico 900 MB", "web"] {
                assert!(ui.find(part).is_ok(), "{part:?} is on screen");
            }
            assert!(ui.find("2,1 GB · pico 2,5 GB de 2,0 GB estimados").is_ok());
        }
        click(&mut app, "cargo test -p hangar-core");
        assert!(matches!(app.overlay, Overlay::None), "the row opened its session");
        assert_eq!(app.focused(), Some("a"));
    }

    #[test]
    fn nothing_running_does_not_tick() {
        let (mut app, _) = app();
        let mut idle = report();
        idle.runs.remove(0);
        app.runs = Some(idle);
        assert!(!app.runs_tick(true));
    }

    #[test]
    fn a_long_or_multiline_command_is_cut_to_one_line() {
        assert_eq!(shortened("cargo test"), "cargo test");
        assert_eq!(shortened("cd x &&\ncargo test"), "cd x && …");
        let long = "a".repeat(120);
        assert_eq!(shortened(&long).chars().count(), 91);
    }
}
