//! "Subagentes": the right sidebar of a conversation, one card per subagent of the session,
//! drawn like the session cards on the left: its state's dot and colour, its name, what it is
//! doing now and for how long. A click opens its conversation in place of the session's. The
//! data is what the session's worker already reads every few seconds (`chat::worker`), so the
//! sidebar costs no reading of its own.

use super::{ChatMsg, ChatSession, Open, now_seconds, to_app};
use crate::app::shell::{fill, hover_tip, icon_flat, tip_box};
use crate::app::{App, Message, UI_MEDIUM, UI_STRONG, color};
use crate::chat::worker::{Agent, Command, status_of};
use crate::controls;
use crate::icons::{self, Icon};
use crate::terminal_view::{MONO, SYMBOLS};
use crate::tokens::Theme as Palette;
use crate::typography as ty;
use hangar_core::status::State;
use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Border, Color, Element, Length};

/// The sidebar's width beside the turns.
pub const PANEL_WIDTH: f32 = 300.0;
/// Background commands listed under the subagents, newest first.
const COMMANDS_SHOWN: usize = 8;

/// How a subagent is doing, as its card shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Running,
    Finished,
    Failed,
}

fn phase(agent: &Agent) -> Phase {
    match (agent.running, status_of(agent.ended.as_ref())) {
        (true, _) => Phase::Running,
        (false, status) if status.failed() || status == hangar_chat::TaskStatus::Stopped => {
            Phase::Failed
        }
        _ => Phase::Finished,
    }
}

/// The name a subagent goes by: the one its call gave it, else its description, else its type.
pub fn agent_name(agent: &Agent) -> String {
    agent
        .name
        .clone()
        .or_else(|| agent.info.description.clone())
        .or_else(|| agent.info.agent_type.clone())
        .unwrap_or_else(|| "subagente".to_string())
}

/// Running ones first, then the newest.
fn ordered(agents: &[Agent]) -> Vec<&Agent> {
    let mut sorted: Vec<&Agent> = agents.iter().collect();
    sorted.sort_by(|a, b| {
        b.running
            .cmp(&a.running)
            .then_with(|| b.activity.started.cmp(&a.activity.started))
            .then_with(|| b.info.agent_id.cmp(&a.info.agent_id))
    });
    sorted
}

impl App {
    /// The sidebar for session `id`.
    pub(super) fn subagents_panel<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let close =
            icon_flat(Icon::Close, Some(to_app(ChatMsg::ToggleSubagents(id.to_string()))), p);
        let running = chat.agents.iter().filter(|a| a.running).count();
        let count = match running {
            0 => chat.agents.len().to_string(),
            n => format!("{} · {n} trabajando", chat.agents.len()),
        };
        let head = row![
            text("Subagentes").font(UI_STRONG).size(13),
            text(count).size(11).color(color(p.text.tertiary)),
            Space::new().width(Length::Fill),
            hover_tip(
                close,
                tip_box("Cerrar los subagentes (Ctrl+. j)", p),
                iced::widget::tooltip::Position::Left
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        let mut body = column![head].spacing(8);
        if chat.agents.is_empty() {
            body = body.push(
                text("Esta sesión no lanzó subagentes.").size(12).color(color(p.text.tertiary)),
            );
        }
        let now = now_seconds();
        for agent in ordered(&chat.agents) {
            let active = chat.open == Open::Agent(agent.info.agent_id.clone());
            body = body.push(self.agent_card(id, agent, active, now));
        }
        if !chat.commands.is_empty() {
            body = body.push(
                container(
                    text("Comandos en segundo plano")
                        .size(11.5)
                        .font(UI_MEDIUM)
                        .color(color(p.text.secondary)),
                )
                .padding([6, 2]),
            );
            for command in chat.commands.iter().take(COMMANDS_SHOWN) {
                body = body.push(command_row(id, chat, command, p));
            }
        }
        container(scrollable(body.padding([10, 10])).height(Length::Fill))
            .width(PANEL_WIDTH)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: fill(color(p.bg.panel)),
                border: Border { color: color(p.border.subtle), width: 1.0, radius: 0.0.into() },
                ..container::Style::default()
            })
            .into()
    }

    /// One subagent, laid out as a session card: state and type, its name, what it does now,
    /// then how many tools it ran.
    fn agent_card<'a>(
        &'a self,
        id: &str,
        agent: &'a Agent,
        active: bool,
        now: i64,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let phase = phase(agent);
        let tint = match phase {
            Phase::Running => color(p.state.working),
            Phase::Finished => color(p.state.done),
            Phase::Failed => color(p.status.danger),
        };
        // The working dot breathes as a working session's does, while the window has focus.
        let low = phase == Phase::Running
            && self.window_focused
            && super::super::now_ms() / 1000 % 2 == 1;
        let glyph: Element<'a, Message> = match phase {
            Phase::Running => text(State::Working.dot())
                .font(SYMBOLS)
                .size(12)
                .color(Color { a: super::super::sidebar::dot_alpha(State::Working, low), ..tint })
                .into(),
            Phase::Finished => text(State::Done.dot()).font(SYMBOLS).size(12).color(tint).into(),
            Phase::Failed => icons::icon(Icon::Failed, icons::TINY, tint).into(),
        };
        let kind = agent.info.agent_type.clone().unwrap_or_else(|| "subagente".to_string());
        let chip =
            container(text(kind).font(UI_MEDIUM).size(ty::MICRO).color(color(p.text.secondary)))
                .padding([1, 6])
                .style(move |_| container::Style {
                    background: fill(color(p.bg.elevated)),
                    border: Border { radius: 3.0.into(), ..Border::default() },
                    ..container::Style::default()
                });
        let status = status_of(agent.ended.as_ref());
        let span =
            agent.activity.span(agent.running, now).map(hangar_chat::subagents::duration_words);
        let when = match (phase, span) {
            (Phase::Running, Some(span)) => format!("trabajando {span}"),
            (Phase::Running, None) => "trabajando".to_string(),
            (Phase::Finished, Some(span)) => format!("terminó en {span}"),
            (Phase::Failed, Some(span)) => format!("{} tras {span}", status.label()),
            (_, None) => status.label().to_string(),
        };
        let when_tint = if phase == Phase::Failed { p.status.danger } else { p.text.tertiary };
        let mut first = row![glyph, chip, Space::new().width(Length::Fill)]
            .spacing(8)
            .align_y(iced::Alignment::Center);
        if agent.info.background {
            first =
                first.push(text("en segundo plano").size(ty::MICRO).color(color(p.text.tertiary)));
        }
        first = first.push(
            text(when).size(ty::MICRO).color(color(when_tint)).wrapping(text::Wrapping::None),
        );
        let name = agent_name(agent);
        let title = text(name.clone())
            .font(UI_MEDIUM)
            .size(ty::BODY)
            .color(color(p.text.primary))
            .wrapping(text::Wrapping::WordOrGlyph);
        let mut body = column![first, title].spacing(4);
        // A name of its own leaves the description as the line that says what it was asked.
        if let Some(description) = agent.info.description.as_ref().filter(|d| **d != name) {
            body = body.push(
                text(description.clone())
                    .size(ty::SMALL)
                    .color(color(p.text.secondary))
                    .wrapping(text::Wrapping::WordOrGlyph),
            );
        }
        let now_line = match phase {
            Phase::Running => agent.activity.doing.clone(),
            _ => agent
                .activity
                .report
                .clone()
                .or_else(|| agent.ended.as_ref().map(|n| n.summary.clone()))
                .filter(|s| !s.is_empty()),
        };
        if let Some(line) = now_line {
            let (mark, shade) = match phase {
                Phase::Running => (Icon::Play, p.accent.default),
                _ => (Icon::Quote, p.text.tertiary),
            };
            let line = row![
                icons::icon(mark, icons::TINY, color(shade)),
                container(
                    text(line)
                        .font(if phase == Phase::Running { MONO } else { crate::app::UI })
                        .size(ty::SMALL)
                        .color(color(p.text.secondary))
                        .wrapping(text::Wrapping::None),
                )
                .width(Length::Fill)
                .clip(true),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center);
            body = body.push(line);
        }
        let tools = match agent.activity.tools {
            0 => "sin herramientas todavía".to_string(),
            1 => "1 herramienta".to_string(),
            n => format!("{n} herramientas"),
        };
        body = body.push(text(tools).size(ty::MICRO).color(color(p.text.tertiary)));
        let edge = container(Space::new()).width(3).height(Length::Fill).style(move |_| {
            container::Style { background: fill(tint), ..container::Style::default() }
        });
        let inner =
            row![edge, container(body).padding([8, 10]).width(Length::Fill)].height(Length::Shrink);
        let base = match (active, phase) {
            (true, _) => color(p.bg.selected),
            (false, Phase::Running) => Color { a: 0.08, ..tint },
            (false, Phase::Failed) => Color { a: 0.05, ..tint },
            (false, Phase::Finished) => Color::TRANSPARENT,
        };
        button(inner)
            .padding(0)
            .width(Length::Fill)
            .on_press(to_app(ChatMsg::Open(
                id.to_string(),
                Open::Agent(agent.info.agent_id.clone()),
            )))
            .style(move |_, status| {
                let background = match status {
                    button::Status::Hovered | button::Status::Pressed if !active => {
                        color(p.bg.hover)
                    }
                    _ => base,
                };
                button::Style {
                    background: fill(background),
                    text_color: color(p.text.primary),
                    border: Border {
                        color: color(p.border.subtle),
                        width: 1.0,
                        radius: 5.0.into(),
                    },
                    ..button::Style::default()
                }
            })
            .into()
    }
}

/// A background command in one line: its state, its `Bash(...)` line and how it ended.
fn command_row<'a>(
    id: &str,
    chat: &ChatSession,
    command: &'a Command,
    p: &'a Palette,
) -> Element<'a, Message> {
    let status = status_of(command.ended.as_ref());
    let (mark, tint) = match (command.running, status.failed()) {
        (true, _) => (Icon::Play, p.state.working),
        (false, true) => (Icon::Failed, p.status.danger),
        (false, false) => (Icon::Check, p.state.done),
    };
    let word = if command.running { "corriendo" } else { status.label() };
    let line = row![
        icons::icon(mark, icons::TINY, color(tint)),
        container(
            text(command.summary.clone()).font(MONO).size(ty::SMALL).wrapping(text::Wrapping::None),
        )
        .width(Length::Fill)
        .clip(true),
        text(word.to_string()).size(ty::MICRO).color(color(p.text.tertiary)),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    let open = Open::Output(command.id.clone());
    let active = chat.open == open;
    button(line)
        .padding([3, 6])
        .width(Length::Fill)
        .on_press(to_app(ChatMsg::Open(id.to_string(), open)))
        .style(move |_, status| match active {
            true => button::Style {
                background: fill(color(p.bg.selected)),
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..button::Style::default()
            },
            false => controls::ghost(p, status),
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hangar_chat::{Activity, Subagent};

    fn agent(id: &str, running: bool, started: &str) -> Agent {
        Agent {
            info: Subagent {
                agent_id: id.into(),
                transcript: Default::default(),
                tool_use_id: None,
                agent_type: Some("Explore".into()),
                description: Some(format!("task {id}")),
                finished: !running,
                background: false,
            },
            running,
            ended: None,
            name: None,
            activity: Activity { started: Some(started.into()), ..Activity::default() },
        }
    }

    #[test]
    fn running_ones_come_first_then_the_newest() {
        let agents = [
            agent("a", false, "2026-12-02T10:00:00Z"),
            agent("b", true, "2026-12-02T09:00:00Z"),
            agent("c", false, "2026-12-02T11:00:00Z"),
        ];
        let ids: Vec<&str> = ordered(&agents).iter().map(|a| a.info.agent_id.as_str()).collect();
        assert_eq!(ids, ["b", "c", "a"]);
    }

    #[test]
    fn a_subagent_goes_by_its_calls_name_before_its_description() {
        let mut named = agent("a", true, "");
        assert_eq!(agent_name(&named), "task a");
        named.name = Some("mapper".into());
        assert_eq!(agent_name(&named), "mapper");
        named.info.description = None;
        named.name = None;
        assert_eq!(agent_name(&named), "Explore");
    }
}
