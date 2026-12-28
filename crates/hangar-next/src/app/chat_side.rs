//! The rails beside chat mode's reading column: his messages on the left, and on the right
//! what the conversation changed, its background tasks and its links ("En esta conversación").

use super::{
    ChatMsg, ChatSession, RailSection, elapsed, ghost, now_seconds, outline_id, rail_id,
    shown_path, strip_tasks, to_app,
};
use crate::app::shell::fill;
use crate::app::{App, Message, UI_MEDIUM, UI_STRONG, color};
use crate::chat::{list, media, side};
use crate::controls;
use crate::icons::{self, Icon};
use crate::terminal_view::MONO;
use crate::tokens::Theme as Palette;
use hangar_chat::TurnId;
use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Border, Element, Length};
use std::path::Path;

impl App {
    /// The two rails laid over the list, in the room beside its column: the list stays
    /// underneath, so the wheel and clicks between them still reach it.
    pub(super) fn rails_view<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        cwd: &Path,
        cols: side::Columns,
    ) -> Element<'a, Message> {
        let (Some(rail), Some(left)) = (cols.rail, cols.rail_x(false)) else {
            return Space::new().into();
        };
        let right_pad = (cols.side - side::RAIL_GAP - rail).max(0.0);
        let outline = container(self.outline_rail(id, chat)).id(outline_id(id)).width(rail);
        let changes = container(self.conversation_rail(id, chat, cwd)).id(rail_id(id)).width(rail);
        row![
            Space::new().width(left.max(0.0)),
            outline,
            Space::new().width(Length::Fill),
            changes,
            Space::new().width(right_pad),
        ]
        .height(Length::Fill)
        .into()
    }

    /// "En esta conversación" beside the list, for a pane too narrow for the rails.
    pub(super) fn rail_panel<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        cwd: &Path,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        container(self.conversation_rail(id, chat, cwd))
            .id(rail_id(id))
            .width(super::RAIL_PANEL)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: fill(color(p.bg.panel)),
                border: Border { color: color(p.border.subtle), width: 1.0, radius: 0.0.into() },
                ..container::Style::default()
            })
            .into()
    }

    /// His messages, one line each; a click goes to the turn, the one in view is marked.
    fn outline_rail<'a>(&'a self, id: &str, chat: &'a ChatSession) -> Element<'a, Message> {
        let p = &self.palette;
        let thread = chat.thread();
        let entries = side::outline(&thread.turns);
        let mut body = column![].spacing(1);
        let open = !chat.rail_folded.contains(&RailSection::Messages);
        body = body.push(section_head(
            id,
            "Tus mensajes",
            entries.len(),
            RailSection::Messages,
            open,
            p,
        ));
        if open {
            let here = side::current(&entries, top_turn(chat));
            for entry in entries {
                let current = Some(entry.turn) == here;
                let line = text(entry.said)
                    .size(12)
                    .color(color(if current { p.text.primary } else { p.text.secondary }))
                    .wrapping(text::Wrapping::None);
                let mark =
                    container(Space::new().width(2).height(14)).style(move |_| container::Style {
                        background: current.then(|| fill(color(p.accent.default))).flatten(),
                        ..container::Style::default()
                    });
                let line = row![mark, container(line).width(Length::Fill).clip(true)]
                    .spacing(6)
                    .align_y(iced::Alignment::Center);
                body = body.push(
                    button(line)
                        .padding([2, 6])
                        .width(Length::Fill)
                        .on_press(to_app(ChatMsg::JumpTo(id.to_string(), entry.turn)))
                        .style(move |_, status| match current {
                            true => button::Style {
                                background: fill(color(p.bg.selected)),
                                border: Border { radius: 4.0.into(), ..Border::default() },
                                ..button::Style::default()
                            },
                            false => ghost(p, status),
                        }),
                );
            }
        }
        rail_box(body.into())
    }

    /// The files the conversation changed, its background tasks and its links.
    fn conversation_rail<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        cwd: &Path,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let mut body = column![text("En esta conversación").font(UI_STRONG).size(13)].spacing(4);
        if let Some(branch) = self.branch_block(id) {
            body = body.push(branch);
        }
        // The agent's task list stays in sight here while the turn that wrote it scrolls away.
        let todos = crate::chat::todos::latest(&chat.main).map(|(_, todos)| todos);
        if let Some(todos) = todos.as_ref().filter(|t| !t.is_empty()) {
            let open = !chat.rail_folded.contains(&RailSection::Todos);
            let title = format!("Tareas del agente · {}", crate::chat::todos::progress(todos));
            body = body.push(section_head_owned(id, title, RailSection::Todos, open, p));
            if open {
                body = body.push(self.todo_card(todos));
            }
        }
        let changed = side::changed(&chat.main.turns);
        let tasks = strip_tasks(chat);
        // Artifacts have their own section, so the links list the rest.
        let links: Vec<_> = self
            .card(id)
            .map(|card| {
                hangar_core::session_links::preview_titled(&card.links, &card.link_info, 64)
            })
            .unwrap_or_default()
            .into_iter()
            .filter(|l| l.kind != hangar_core::session_links::Kind::Artifact)
            .collect();
        let documents = self.documents(id);
        if changed.is_empty()
            && tasks.is_empty()
            && links.is_empty()
            && documents.is_empty()
            && todos.is_none()
        {
            body = body.push(
                text("Todavía no cambió archivos, no corrió tareas ni dejó enlaces")
                    .size(12)
                    .color(color(p.text.tertiary)),
            );
            return rail_box(body.into());
        }
        if !changed.is_empty() {
            let open = !chat.rail_folded.contains(&RailSection::Files);
            let head =
                section_head(id, "Archivos cambiados", changed.len(), RailSection::Files, open, p);
            body = body.push(head);
            for file in changed.into_iter().filter(|_| open) {
                let shown = shown_path(&file.path, cwd);
                let (folder, name) = match shown.rsplit_once('/') {
                    Some((folder, name)) => (folder.to_string(), name.to_string()),
                    None => (String::new(), shown.clone()),
                };
                let mut names = column![text(name).font(MONO).size(12)];
                if !folder.is_empty() {
                    names = names.push(
                        text(folder)
                            .size(10.5)
                            .color(color(p.text.tertiary))
                            .wrapping(text::Wrapping::None),
                    );
                }
                let line = row![
                    container(names).width(Length::Fill).clip(true),
                    text(format!("+{}", file.added)).font(MONO).size(11).color(color(p.state.done)),
                    text(format!("−{}", file.removed))
                        .font(MONO)
                        .size(11)
                        .color(color(p.status.danger)),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center);
                let path = media::resolve(&file.path, cwd);
                body = body.push(
                    button(line)
                        .padding([2, 6])
                        .width(Length::Fill)
                        .on_press(to_app(ChatMsg::OpenAt(id.to_string(), path, None, None)))
                        .style(move |_, status| ghost(p, status)),
                );
            }
        }
        if !tasks.is_empty() {
            let open = !chat.rail_folded.contains(&RailSection::Tasks);
            body = body.push(section_head(id, "Tareas", tasks.len(), RailSection::Tasks, open, p));
            let now = now_seconds();
            for task in tasks.into_iter().filter(|_| open) {
                let bad = task.status.failed();
                let (mark, tint) = match (task.running, bad) {
                    (true, _) => (Icon::Play, p.accent.default),
                    (false, true) => (Icon::Failed, p.status.danger),
                    (false, false) => (Icon::Check, p.state.done),
                };
                let when = match task.running {
                    true => elapsed(&task.started, now).trim_start_matches(" · ").to_string(),
                    false => task.status.label().to_string(),
                };
                let line = row![
                    icons::icon(mark, icons::TINY, color(tint)),
                    container(
                        text(task.label).size(12).font(UI_MEDIUM).wrapping(text::Wrapping::None)
                    )
                    .width(Length::Fill)
                    .clip(true),
                    text(when).size(10.5).color(color(p.text.tertiary)),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center);
                let active = chat.open == task.open;
                body = body.push(
                    button(line)
                        .padding([2, 6])
                        .width(Length::Fill)
                        .on_press(to_app(ChatMsg::Open(id.to_string(), task.open)))
                        .style(move |_, status| match active {
                            true => button::Style {
                                background: fill(color(p.bg.selected)),
                                ..button::Style::default()
                            },
                            false => ghost(p, status),
                        }),
                );
            }
        }
        if !documents.is_empty() {
            let open = !chat.rail_folded.contains(&RailSection::Artifacts);
            let count = documents.len();
            let head = section_head(id, "Artifacts", count, RailSection::Artifacts, open, p);
            body = body.push(head);
            for doc in documents.iter().take(12).filter(|_| open) {
                body = body.push(crate::app::artifacts::document_row(id, doc, p));
            }
            if open {
                let all = Message::Artifact(crate::app::artifacts::Msg::ShowAll(id.to_string()));
                body = body.push(
                    button(
                        text("Ver todos en su pestaña").size(11.5).color(color(p.accent.default)),
                    )
                    .padding([2, 6])
                    .on_press(all)
                    .style(move |_, status| ghost(p, status)),
                );
            }
        }
        if !links.is_empty() {
            let open = !chat.rail_folded.contains(&RailSection::Links);
            body = body.push(section_head(id, "Enlaces", links.len(), RailSection::Links, open, p));
            for link in links.into_iter().filter(|_| open) {
                // A pull request's or ticket's state says more than its host does.
                let under = match link.details.is_empty() {
                    true => link.place.clone(),
                    false => link.details.join(" · "),
                };
                let line = row![
                    text(link.icon).size(11).color(color(p.text.tertiary)),
                    column![
                        text(link.short).size(12).wrapping(text::Wrapping::None),
                        text(under)
                            .size(10.5)
                            .color(color(p.text.tertiary))
                            .wrapping(text::Wrapping::None),
                    ]
                    .width(Length::Fill),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center);
                body = body.push(
                    button(container(line).clip(true))
                        .padding([2, 6])
                        .width(Length::Fill)
                        .on_press(to_app(ChatMsg::Link(id.to_string(), link.url)))
                        .style(move |_, status| ghost(p, status)),
                );
            }
        }
        rail_box(body.into())
    }

    /// The worktree's branch, how far it is from origin, a way to open it in VS Code and
    /// "Push", as T3 Code's git control shows them.
    fn branch_block<'a>(&'a self, id: &str) -> Option<Element<'a, Message>> {
        let p = &self.palette;
        let session = self.session(id)?;
        let name = self.card(id).map(|c| c.branch_name).filter(|b| !b.is_empty());
        let name = name.unwrap_or_else(|| "(sin rama)".to_string());
        let changes = match self.branches.get(&session.folder) {
            Some((branch, _)) => format!("Cambios vs origin: {}", branch.line()),
            None => "Leyendo la rama…".to_string(),
        };
        let programs = hangar_core::platform::outside_programs(hangar_core::platform::Os::CURRENT);
        let mut block = column![
            row![
                icons::icon(Icon::Branch, icons::TINY, color(p.text.tertiary)),
                container(text(name).font(MONO).size(12).wrapping(text::Wrapping::None))
                    .width(Length::Fill)
                    .clip(true),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
            text(changes).size(11).color(color(p.text.tertiary)),
        ]
        .spacing(4);
        let mut actions = row![].spacing(6);
        if let Some(&(_, program, args)) = programs.first() {
            let open = Message::External(program, args, session.folder.clone());
            actions = actions.push(controls::labelled(
                controls::with_icon(
                    Icon::Code,
                    color(p.text.secondary),
                    text("Abrir en VS Code").size(12),
                ),
                controls::Kind::Secondary,
                controls::SMALL,
                Some(open),
                p,
            ));
        }
        let chat = self.chats.get(id);
        let pushing = chat.is_some_and(|c| c.pushing);
        let push = controls::labelled(
            controls::with_icon(
                Icon::ArrowUp,
                color(p.text.secondary),
                text(if pushing { "Subiendo…" } else { "Push" }).size(12),
            ),
            controls::Kind::Secondary,
            controls::SMALL,
            (!pushing).then(|| to_app(ChatMsg::Push(id.to_string()))),
            p,
        );
        actions = actions.push(super::super::shell::hover_tip(
            push,
            super::super::shell::tip_box("git push de esta rama (la primera vez, a origin)", p),
            iced::widget::tooltip::Position::Bottom,
        ));
        block = block.push(actions);
        if let Some(pushed) = chat.and_then(|c| c.pushed.as_ref()) {
            let (said, mark, tint) = match pushed {
                Ok(said) => (said.clone(), Icon::Check, color(p.state.done)),
                Err(said) => (said.clone(), Icon::Failed, color(p.status.danger)),
            };
            block = block.push(controls::with_icon(mark, tint, text(said).size(11).color(tint)));
        }
        Some(container(block).padding([4, 6]).into())
    }
}

/// The first turn in view, or the newest before the list reports where it is.
fn top_turn(chat: &ChatSession) -> Option<TurnId> {
    let thread = chat.thread();
    let (items, heights) = thread.items();
    let viewport = super::viewport_of(chat.scroll);
    let item = match list::top_visible(&heights, chat.turns_offset(), viewport) {
        Some(row) => items.get(row).copied(),
        None => items.last().copied(),
    }?;
    let at = match item {
        crate::chat::Item::Turn(at) => at,
        crate::chat::Item::Tools { last, .. } => last,
    };
    thread.turns.get(at).map(|view| view.id)
}

/// A section's title with its count; a click folds it.
fn section_head<'a>(
    id: &str,
    title: &'a str,
    count: usize,
    section: RailSection,
    open: bool,
    p: &'a Palette,
) -> Element<'a, Message> {
    let head = row![
        controls::chevron(open, p),
        text(title).size(11.5).font(UI_MEDIUM).color(color(p.text.secondary)),
        text(count.to_string()).size(11).color(color(p.text.tertiary)),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    button(head)
        .padding([4, 6])
        .width(Length::Fill)
        .on_press(to_app(ChatMsg::FoldRail(id.to_string(), section)))
        .style(move |_, status| ghost(p, status))
        .into()
}

/// A section's title with no count beside it, its own words saying how far it is.
fn section_head_owned<'a>(
    id: &str,
    title: String,
    section: RailSection,
    open: bool,
    p: &'a Palette,
) -> Element<'a, Message> {
    let head = row![
        controls::chevron(open, p),
        text(title).size(11.5).font(UI_MEDIUM).color(color(p.text.secondary)),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    button(head)
        .padding([4, 6])
        .width(Length::Fill)
        .on_press(to_app(ChatMsg::FoldRail(id.to_string(), section)))
        .style(move |_, status| ghost(p, status))
        .into()
}

/// A rail scrolls on its own when it is longer than the list beside it.
fn rail_box(body: Element<'_, Message>) -> Element<'_, Message> {
    scrollable(container(body).padding([10, 4])).height(Length::Shrink).into()
}
