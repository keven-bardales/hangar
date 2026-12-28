//! The panels chat mode draws above the box for what Claude Code waits on in its terminal: a
//! permission, a question or a plan, answered by the key the terminal offers. Drawn by `App`
//! (this file is a child of `app::chat`), with the reading in [`crate::chat::prompt`].

use super::super::{App, Message, UI_MEDIUM, UI_STRONG, color, later};
use super::{ChatMsg, ChatSession, danger_soft, ghost, secondary, to_app};
use crate::chat::prompt::{self, Answer, Asked, Kind, Pending};
use crate::chat::{failure, todos};
use crate::terminal_view::MONO;
use hangar_core::status::State;
use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Border, Element, Length, Task};

/// Screen rows read for the prompt: Claude Code's longest list fits in them.
const SCREEN_ROWS: usize = 40;
/// How many times the screen is read while the pointer walks to the trusting option of the
/// trust dialog.
const TRUST_STEPS: u8 = 8;
/// How long after a key went to the trust dialog a new click on its card is ignored: as long
/// as the walk to the trusting option may take.
const TRUST_QUIET_MS: u64 = 6_000;
/// How long the terminal is given to move the pointer before the screen is read again: a busy
/// daemon hands the window a new screen a few hundred milliseconds late.
const TRUST_STEP: std::time::Duration = std::time::Duration::from_millis(700);
/// The tallest a proposed plan is drawn above the box before it scrolls.
const PLAN_HEIGHT: f32 = 240.0;

/// How far from the end the list must be scrolled for the pill back to it to show.
pub const AWAY_FROM_END: f32 = 160.0;
/// How close to the end it must come back for the pill to go: lower than [`AWAY_FROM_END`],
/// so a list resting near that line does not blink the pill on and off.
pub const BACK_AT_END: f32 = 60.0;

/// The models the picker offers, by the alias `/model` takes.
const MODELS: [(&str, &str); 3] = [("Opus", "opus"), ("Sonnet", "sonnet"), ("Haiku", "haiku")];
/// The effort levels `/effort` takes.
const EFFORTS: [(&str, &str); 4] =
    [("Bajo", "low"), ("Medio", "medium"), ("Alto", "high"), ("Máximo", "max")];

/// The context meter's width beside the box.
const METER: f32 = 44.0;

/// How full the context is, 0 to 1, from the status line's percent or its two counts.
pub fn context_fill(status: &crate::chat::status::Status) -> Option<f32> {
    let percent = status.percent.map(|p| p as f32 / 100.0).or_else(|| {
        let (used, window) = (status.context?, status.window?);
        (window > 0).then_some(used as f32 / window as f32)
    })?;
    Some(percent.clamp(0.0, 1.0))
}

impl App {
    /// How full the conversation's context is, as a small bar beside the box with its percent;
    /// the pointer on it gives the counts. Amber from 70%, red from 90%, when Claude Code
    /// compacts soon.
    pub(in crate::app) fn context_meter<'a>(&'a self, chat: &ChatSession) -> Element<'a, Message> {
        let p = &self.palette;
        let Some(status) = chat.status.as_ref() else { return Space::new().into() };
        let Some(full) = context_fill(status) else { return Space::new().into() };
        let tint = match full {
            f if f >= 0.9 => p.status.danger,
            f if f >= 0.7 => p.state.needs,
            _ => p.accent.default,
        };
        let bar =
            container(container(Space::new().width(METER * full).height(4)).style(move |_| {
                container::Style {
                    background: Some(iced::Background::Color(color(tint))),
                    border: Border { radius: 2.0.into(), ..Border::default() },
                    ..container::Style::default()
                }
            }))
            .width(METER)
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(color(p.bg.hover))),
                border: Border { radius: 2.0.into(), ..Border::default() },
                ..container::Style::default()
            });
        let meter = column![
            text(format!("{:.0}%", full * 100.0)).size(10).color(color(p.text.tertiary)),
            bar
        ]
        .spacing(2)
        .align_x(iced::Alignment::Center);
        let said = status
            .chips()
            .into_iter()
            .find(|c| c.starts_with("contexto"))
            .unwrap_or_else(|| "contexto".into());
        super::super::shell::hover_tip(
            container(meter).padding([0, 4]).center_y(32),
            super::super::shell::tip_box_owned(said, p),
            iced::widget::tooltip::Position::Top,
        )
        .into()
    }

    /// The model and effort Claude Code runs with, as T3 Code's pickers: a click sends
    /// `/model <name>` or `/effort <level>` the way the box sends.
    pub(in crate::app) fn pickers<'a>(&'a self, id: &str) -> Element<'a, Message> {
        let p = &self.palette;
        let choice = |label: &'static str, command: String| -> Element<'a, Message> {
            button(text(label).size(12))
                .padding([3, 10])
                .on_press(to_app(ChatMsg::Command(id.to_string(), command)))
                .style(move |_, status| secondary(p, status))
                .into()
        };
        let mut models = row![text("Modelos").size(11).color(color(p.text.tertiary)).width(60)]
            .spacing(6)
            .align_y(iced::Alignment::Center);
        for (label, name) in MODELS {
            models = models.push(choice(label, format!("/model {name}")));
        }
        let mut efforts = row![text("Esfuerzo").size(11).color(color(p.text.tertiary)).width(60)]
            .spacing(6)
            .align_y(iced::Alignment::Center);
        for (label, level) in EFFORTS {
            efforts = efforts.push(choice(label, format!("/effort {level}")));
        }
        container(column![models, efforts].spacing(6))
            .padding([6, 8])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(color(p.bg.panel))),
                border: Border { color: color(p.border.default), width: 1.0, radius: 8.0.into() },
                ..container::Style::default()
            })
            .into()
    }

    /// The drafts he set aside, newest first: a click takes one back into the box.
    pub(in crate::app) fn stash_list<'a>(
        &'a self,
        id: &str,
        chat: &ChatSession,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let mut list =
            column![text("Borradores guardados").size(11).color(color(p.text.tertiary))].spacing(2);
        for (at, said) in chat.stash.iter().enumerate().rev() {
            let first = said.lines().next().unwrap_or_default();
            let first: String = first.chars().take(90).collect();
            let more = said.lines().count();
            let mut line = row![text(first).size(12).color(color(p.text.primary))].spacing(6);
            if more > 1 {
                line = line.push(
                    text(format!("+{} líneas", more - 1)).size(11).color(color(p.text.tertiary)),
                );
            }
            list = list.push(
                button(line)
                    .width(Length::Fill)
                    .padding([3, 8])
                    .on_press(to_app(ChatMsg::Unstash(id.to_string(), at)))
                    .style(move |_, status| ghost(p, status)),
            );
        }
        container(list)
            .padding([6, 8])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(color(p.bg.panel))),
                border: Border { color: color(p.border.default), width: 1.0, radius: 8.0.into() },
                ..container::Style::default()
            })
            .into()
    }

    /// "Ir al final", over the list's bottom while he reads further up, with how many messages
    /// arrived meanwhile, as T3 Code's scroll-to-bottom pill.
    pub(in crate::app) fn end_pill<'a>(
        &'a self,
        chat: &ChatSession,
    ) -> Option<Element<'a, Message>> {
        let p = &self.palette;
        let left = chat.left_end?;
        let new = chat.main.messages_after(left);
        let said = match new {
            0 => "↓ Ir al final".to_string(),
            1 => "↓ Ir al final · 1 nuevo".to_string(),
            n => format!("↓ Ir al final · {n} nuevos"),
        };
        let pill = button(text(said).size(12).font(UI_MEDIUM))
            .padding([4, 12])
            .on_press(to_app(ChatMsg::End))
            .style(move |_, status| button::Style {
                background: Some(iced::Background::Color(color(match status {
                    button::Status::Hovered => p.bg.hover,
                    _ => p.bg.elevated,
                }))),
                text_color: color(p.text.primary),
                border: Border { color: color(p.border.default), width: 1.0, radius: 14.0.into() },
                shadow: iced::Shadow {
                    color: iced::Color { a: 0.3, ..iced::Color::BLACK },
                    offset: iced::Vector::new(0.0, 2.0),
                    blur_radius: 8.0,
                },
                ..button::Style::default()
            });
        Some(
            container(pill)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Bottom)
                .padding([12, 0])
                .into(),
        )
    }

    /// The newest turn failed (an API error, a usage limit): a row above the box with what
    /// failed, when a limit resets, and "Reintentar", as T3 Code's error banner.
    pub(in crate::app) fn failure_row<'a>(
        &'a self,
        id: &str,
        chat: &ChatSession,
    ) -> Option<Element<'a, Message>> {
        let p = &self.palette;
        if self.session(id).is_some_and(|s| s.state == "working") {
            return None;
        }
        let (_, failed) = failure::last(&chat.main)?;
        let (title, said) = match failed {
            failure::Failure::Api { said } => ("Falló el pedido a la API", said),
            failure::Failure::Limit { resets: Some(when) } => {
                ("Llegaste al límite de uso", format!("Se renueva: {when}"))
            }
            failure::Failure::Limit { resets: None } => {
                ("Llegaste al límite de uso", "Claude Code no dijo cuándo se renueva".to_string())
            }
        };
        let mut line = row![
            text("⚠").size(13).color(color(p.status.danger)),
            column![
                text(title).size(12).font(UI_STRONG).color(color(p.status.danger)),
                text(said).size(12).color(color(p.text.secondary)),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        if failure::last_said(&chat.main).is_some() {
            line = line.push(
                button(text("Reintentar").size(12).font(UI_MEDIUM))
                    .padding([3, 10])
                    .on_press(to_app(ChatMsg::Retry(id.to_string())))
                    .style(move |_, status| secondary(p, status)),
            );
        }
        Some(
            container(line)
                .padding([6, 10])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(iced::Background::Color(color(p.bg.panel))),
                    border: Border {
                        color: color(p.status.danger),
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..container::Style::default()
                })
                .into(),
        )
    }

    /// The agent's task list as T3 Code's task card: what is done, running and waiting.
    pub(in crate::app) fn todo_card<'a>(&'a self, todos: &[todos::Todo]) -> Element<'a, Message> {
        let p = &self.palette;
        let mut list = column![].spacing(3);
        for todo in todos {
            let (mark, tint, said) = match todo.status {
                todos::Status::Done => ("✓", p.state.done, p.text.tertiary),
                todos::Status::Working => ("▶", p.accent.default, p.text.primary),
                todos::Status::Pending => ("○", p.text.tertiary, p.text.secondary),
            };
            let words = text(todo.said.clone()).size(12).color(color(said));
            let words = match todo.status {
                todos::Status::Working => words.font(UI_MEDIUM),
                _ => words,
            };
            list = list.push(
                row![text(mark).size(11).color(color(tint)).width(14), words]
                    .spacing(6)
                    .align_y(iced::Alignment::Start),
            );
        }
        container(list).padding([6, 10]).width(Length::Fill).into()
    }

    /// The plan an `ExitPlanMode` call proposed, drawn in the turn as a card.
    pub(in crate::app) fn plan_card<'a>(&'a self, plan: String) -> Element<'a, Message> {
        let p = &self.palette;
        container(
            column![
                text("Plan propuesto").size(12).font(UI_STRONG).color(color(p.text.secondary)),
                text(plan).size(13).color(color(p.text.primary)),
            ]
            .spacing(4),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(iced::Background::Color(color(p.bg.panel))),
            border: Border { color: color(p.border.default), width: 1.0, radius: 8.0.into() },
            ..container::Style::default()
        })
        .into()
    }

    /// What the terminal's screen asks now, read from the session's live grid.
    pub(in crate::app) fn screen_prompt(&self, id: &str) -> Option<Asked> {
        let attached = self.attached.get(id)?;
        prompt::read(&attached.screen.last_lines(SCREEN_ROWS))
    }

    /// The call Claude Code waits on and the terminal's choices for it. A permission shows only
    /// while the session says it needs him, since a tool that is merely slow has no answer yet
    /// either; a question or a plan always waits on him, and Claude Code may not report it.
    pub(in crate::app) fn chat_prompt(&self, id: &str) -> Option<(Pending, Asked)> {
        let session = self.session(id)?;
        let needs = crate::cards::state_of(session, &self.local) == State::NeedsYou;
        let waiting = prompt::pending(&self.chats.get(id)?.main)
            .filter(|pending| pending.kind != Kind::Approval || needs);
        if let Some(pending) = waiting
            && let Some(asked) = self.screen_prompt(id)
        {
            return Some((pending, asked));
        }
        self.terminal_prompt(id)
    }

    /// What the terminal asks on its own, with no call of the transcript behind it: the
    /// folder's trust dialog, or a numbered menu that took the input box's place.
    fn terminal_prompt(&self, id: &str) -> Option<(Pending, Asked)> {
        let lines = self.attached.get(id)?.screen.last_lines(SCREEN_ROWS);
        if prompt::trust(&lines).is_some() {
            let asked = Asked { question: String::new(), choices: Vec::new() };
            return Some((Pending::terminal(Kind::Trust), asked));
        }
        Some((Pending::terminal(Kind::Terminal), prompt::dialog(&lines)?))
    }

    /// "Confiar en la carpeta" or "No confiar" on the trust dialog. Its digits do nothing, so
    /// the down arrow walks the pointer and Enter goes only once the screen shows it on "Yes";
    /// Esc refuses. Each step reads the screen again, so nothing is pressed on another dialog.
    pub(in crate::app) fn chat_trust(&mut self, id: &str, accept: bool, step: u8) -> Task<Message> {
        use hangar_core::context::Trust;
        let lines =
            self.attached.get(id).map(|a| a.screen.last_lines(SCREEN_ROWS)).unwrap_or_default();
        let now = hangar_core::ids::now_ms();
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        // The card stays until the terminal's next screen arrives, and a second click on it
        // would press Enter on whatever dialog comes after this one.
        if step == 0 && now < chat.trust_keyed_ms + TRUST_QUIET_MS {
            return Task::none();
        }
        let again =
            |step: u8| later(TRUST_STEP, to_app(ChatMsg::Trust(id.to_string(), accept, step)));
        let key: &[u8] = match (prompt::trust(&lines), accept) {
            // The dialog left after an earlier step: that was the answer.
            (None, _) if step > 0 => return Task::none(),
            (None, _) => {
                chat.note = Some("La terminal ya no muestra esa pregunta: no mandé nada".into());
                return Task::none();
            }
            (Some(_), false) => b"\x1b",
            (Some(Trust::OnYes), true) => b"\r",
            (Some(Trust::Elsewhere), true) if step >= TRUST_STEPS => {
                chat.note = Some("No pude llegar a esa opción: contesta en la terminal".into());
                return Task::none();
            }
            // Still the screen the last arrow was pressed on: the pointer's move has not been
            // drawn yet, and a second arrow would carry it past the option.
            (Some(Trust::Elsewhere), true) if step > 0 && chat.trust_seen == lines => {
                return again(step + 1);
            }
            (Some(Trust::Elsewhere), true) => b"\x1b[B",
        };
        chat.trust_keyed_ms = now;
        chat.trust_seen = lines;
        self.send(|l| l.input(id, key));
        match key == b"\x1b[B" {
            true => again(step + 1),
            false => Task::none(),
        }
    }

    /// A click on a choice: its key goes to the terminal only if the screen still offers that
    /// choice with the same words, so a prompt that changed meanwhile is never answered blind.
    pub(in crate::app) fn chat_pick(&mut self, id: &str, key: char, label: &str) -> Task<Message> {
        let offered =
            self.screen_prompt(id).is_some_and(|a| prompt::still_offered(&a, key, label).is_some());
        if !offered {
            if let Some(chat) = self.chats.get_mut(id) {
                chat.note = Some("La terminal ya no muestra esa pregunta: no mandé nada".into());
            }
            return Task::none();
        }
        if let Some(chat) = self.chats.get_mut(id) {
            chat.note = None;
        }
        let mut bytes = [0u8; 4];
        let said = key.encode_utf8(&mut bytes).as_bytes().to_vec();
        self.send(|l| l.input(id, &said));
        Task::none()
    }

    /// The panel above the box for the waiting call.
    pub(in crate::app) fn prompt_card<'a>(
        &'a self,
        id: &str,
        pending: &Pending,
        asked: &Asked,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let pick =
            |key: char, label: &str| to_app(ChatMsg::Pick(id.to_string(), key, label.to_string()));
        let label_of = |key: char| {
            asked.choices.iter().find(|c| c.key == key).map(|c| c.label.clone()).unwrap_or_default()
        };
        let answer =
            |answer: Answer, said: &'static str, strong: bool| -> Option<Element<'a, Message>> {
                let key = prompt::key_for(asked, answer)?;
                let press = button(text(said).size(13).font(UI_MEDIUM))
                    .padding([4, 12])
                    .on_press(pick(key, &label_of(key)));
                Some(if strong {
                    press
                        .style(move |_, _| button::Style {
                            background: Some(iced::Background::Color(color(p.accent.default))),
                            text_color: color(p.bg.base),
                            border: Border { radius: 6.0.into(), ..Border::default() },
                            ..button::Style::default()
                        })
                        .into()
                } else if answer == Answer::Deny {
                    press.style(move |_, status| danger_soft(p, status)).into()
                } else {
                    press.style(move |_, status| secondary(p, status)).into()
                })
            };
        let title =
            |said: &'static str| text(said).size(12).font(UI_STRONG).color(color(p.state.needs));
        let body: Element<'a, Message> = match pending.kind {
            Kind::Approval => {
                let buttons: Vec<Element<'a, Message>> = [
                    answer(Answer::Allow, "Permitir", true),
                    answer(Answer::Session, "Permitir en esta sesión", false),
                    answer(Answer::Deny, "Rechazar", false),
                ]
                .into_iter()
                .flatten()
                .collect();
                column![
                    row![
                        title("Pide permiso"),
                        text(pending.summary.clone())
                            .font(MONO)
                            .size(12)
                            .color(color(p.text.primary)),
                    ]
                    .spacing(8),
                    text(asked.question.clone()).size(12).color(color(p.text.secondary)),
                    iced::widget::Row::with_children(buttons).spacing(6),
                ]
                .spacing(6)
                .into()
            }
            Kind::Plan => {
                let plan = prompt::plan_text(&pending.input).unwrap_or_default();
                let buttons: Vec<Element<'a, Message>> = [
                    answer(Answer::Allow, "Aprobar el plan", true),
                    answer(Answer::Deny, "Seguir planeando", false),
                ]
                .into_iter()
                .flatten()
                .collect();
                column![
                    title("Plan propuesto"),
                    container(
                        scrollable(text(plan).size(13).color(color(p.text.primary)))
                            .width(Length::Fill)
                    )
                    .max_height(PLAN_HEIGHT),
                    iced::widget::Row::with_children(buttons).spacing(6),
                ]
                .spacing(6)
                .into()
            }
            Kind::Trust => {
                let trust = |accept: bool| to_app(ChatMsg::Trust(id.to_string(), accept, 0));
                let folder = self
                    .session(id)
                    .map(|s| s.folder.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let yes = button(text("Confiar en la carpeta").size(13).font(UI_MEDIUM))
                    .padding([4, 12])
                    .on_press(trust(true))
                    .style(move |_, _| button::Style {
                        background: Some(iced::Background::Color(color(p.accent.default))),
                        text_color: color(p.bg.base),
                        border: Border { radius: 6.0.into(), ..Border::default() },
                        ..button::Style::default()
                    });
                let no = button(text("No confiar").size(13).font(UI_MEDIUM))
                    .padding([4, 12])
                    .on_press(trust(false))
                    .style(move |_, status| danger_soft(p, status));
                column![
                    title("Claude Code pregunta si confías en esta carpeta"),
                    text(folder).font(MONO).size(12).color(color(p.text.primary)),
                    text("Podrá leer, editar y ejecutar archivos ahí. Sin eso no arranca.")
                        .size(12)
                        .color(color(p.text.secondary)),
                    row![yes, no].spacing(6),
                ]
                .spacing(6)
                .into()
            }
            Kind::Question | Kind::Terminal => {
                let heading = match pending.kind {
                    Kind::Terminal => "La terminal pregunta",
                    _ => "Te pregunta",
                };
                let mut list = column![
                    title(heading),
                    text(asked.question.clone())
                        .size(14)
                        .font(UI_MEDIUM)
                        .color(color(p.text.primary)),
                ]
                .spacing(4);
                for choice in &asked.choices {
                    let mut said =
                        column![text(choice.label.clone()).size(13).color(color(p.text.primary))];
                    if !choice.detail.is_empty() {
                        said = said.push(
                            text(choice.detail.clone()).size(11).color(color(p.text.tertiary)),
                        );
                    }
                    let line = row![
                        container(text(choice.key.to_string()).font(MONO).size(11))
                            .padding([1, 6])
                            .style(move |_| container::Style {
                                border: Border {
                                    color: color(p.border.default),
                                    width: 1.0,
                                    radius: 4.0.into(),
                                },
                                ..container::Style::default()
                            }),
                        said,
                        Space::new().width(Length::Fill),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center);
                    list = list.push(
                        button(line)
                            .width(Length::Fill)
                            .padding([4, 6])
                            .on_press(pick(choice.key, &choice.label))
                            .style(move |_, status| ghost(p, status)),
                    );
                }
                let hint =
                    format!("Las teclas 1 a {} eligen con el cuadro vacío", asked.choices.len());
                list.push(text(hint).size(11).color(color(p.text.tertiary))).into()
            }
        };
        container(body)
            .padding([8, 12])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(color(p.bg.panel))),
                border: Border { color: color(p.state.needs), width: 1.0, radius: 8.0.into() },
                ..container::Style::default()
            })
            .into()
    }
}
