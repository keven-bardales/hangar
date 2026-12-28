//! What covers the main area: Ctrl+K with its preview and actions, the bandeja, "Mientras no
//! estabas" and the rename box.

use crate::typography as ty;
use hangar_core::status::State;
use hangar_core::view;
use iced::widget::{
    Space, button, column, container, mouse_area, opaque, row, scrollable, text, text_input,
};
use iced::{Border, Element, Length};

use super::shell::{centered, elevated, fill};
use super::{App, Ask, Message, Overlay, UI_MEDIUM, UI_STRONG, color, now_ms, state_color};
use crate::controls;
use crate::icons::{self, Icon};
use crate::inbox;
use crate::quick::{self, Pick};
use crate::terminal_view::{MONO, SYMBOLS, Surface};
use crate::tokens::Theme as Palette;

pub(super) fn hint<'a>(keys: &'a str, p: &'a Palette) -> Element<'a, Message> {
    text(keys).size(ty::MICRO).color(color(p.text.tertiary)).into()
}

pub(super) fn row_button<'a>(
    content: Element<'a, Message>,
    on: bool,
    message: Message,
    p: &'a Palette,
) -> Element<'a, Message> {
    button(content)
        .padding([5, 10])
        .width(Length::Fill)
        .on_press(message)
        .style(move |_, status| controls::menu_row(p, true, on, status))
        .into()
}

/// A box over the window with a dimmed backdrop that closes it on a click.
pub(super) fn modal<'a>(
    content: Element<'a, Message>,
    width: f32,
    p: &'a Palette,
) -> Element<'a, Message> {
    modal_with(content, width, p, true)
}

/// A box that holds typed text: a click outside does nothing, so the text is not lost; Esc
/// and "Cancelar" close it.
pub(super) fn modal_keeping<'a>(
    content: Element<'a, Message>,
    width: f32,
    p: &'a Palette,
) -> Element<'a, Message> {
    modal_with(content, width, p, false)
}

fn modal_with<'a>(
    content: Element<'a, Message>,
    width: f32,
    p: &'a Palette,
    closes: bool,
) -> Element<'a, Message> {
    let panel = container(content).padding(14).width(width).style(move |_| elevated(p));
    let placed =
        container(opaque(panel)).padding([60, 0]).center_x(Length::Fill).height(Length::Fill);
    let backdrop = mouse_area(
        container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| {
            container::Style { background: fill(color(p.bg.scrim)), ..container::Style::default() }
        }),
    )
    .on_press(if closes { Message::CloseOverlay } else { Message::Ignore });
    iced::widget::stack![backdrop, placed].into()
}

/// The id of Ctrl+K's list of results.
pub(super) const PALETTE_LIST: &str = "palette-list";

/// The id of the search box of "Filtrar por proyecto".
pub(super) const PROJECT_FILTER: &str = "project-filter";
/// The id of its list of projects.
const PROJECT_LIST: &str = "project-filter-list";
/// The height of that list and of one of its rows with the gap under it; the rows are one
/// line, so the row under the keyboard is brought into sight by its number.
const PROJECT_LIST_HEIGHT: f32 = 420.0;
const PROJECT_ROW: f32 = 30.0;

/// Scrolls the list of "Filtrar por proyecto" so its row `at` is near the middle.
pub(super) fn project_row_in_sight(at: usize) -> iced::Task<Message> {
    let y = (at as f32 + 0.5) * PROJECT_ROW - PROJECT_LIST_HEIGHT / 2.0;
    iced::widget::operation::scroll_to(
        iced::widget::Id::new(PROJECT_LIST),
        scrollable::AbsoluteOffset { x: None, y: Some(y.max(0.0)) },
    )
}

/// Parts of a line joined by " · ", leaving out the empty ones and the separators they leave:
/// a session with no branch reads "hangar", not "hangar ·".
pub(super) fn joined(parts: &[&str]) -> String {
    parts
        .iter()
        .flat_map(|part| part.split(" · "))
        .map(|part| part.trim().trim_matches('·').trim())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The Lucide icon of a Ctrl+K result's kind.
fn palette_icon(kind: hangar_core::palette::Kind) -> Icon {
    use hangar_core::palette::Kind;
    match kind {
        Kind::Session => Icon::Terminal,
        Kind::View => Icon::Filter,
        Kind::Worktree => Icon::Branch,
        Kind::Action => Icon::ChevronRight,
    }
}

impl App {
    pub(super) fn palette_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Palette { needle, at, actions } = &self.overlay else {
            return Space::new().into();
        };
        let results = self.palette_results(needle);
        let input = text_input(
            "Sesión, vista, worktree, acción, o un PR, ticket o artifact de una sesión",
            needle,
        )
        .id(iced::widget::Id::new("palette"))
        .on_input(Message::PaletteInput)
        .on_submit(Message::PaletteSubmit)
        .size(ty::READ)
        .padding([8, 10])
        .icon(text_input::Icon {
            font: icons::FONT,
            code_point: Icon::Search.glyph().chars().next().unwrap_or(' '),
            size: Some(icons::SIZE.into()),
            spacing: 8.0,
            side: text_input::Side::Left,
        })
        .style(move |_, status| controls::input(p, status));
        let mut list = column![].spacing(2);
        for (index, (item, link)) in results.iter().enumerate() {
            let dim = matches!(quick::pick(&item.key), Some(Pick::Action(None)));
            let shade = if dim { p.text.tertiary } else { p.text.primary };
            let mut parts: Vec<&str> = link.iter().map(String::as_str).collect();
            parts.push(&item.subtitle);
            let subtitle = joined(&parts);
            let artifact = quick::is_artifact(&item.key);
            let (glyph, kind) = if item.key.starts_with("d:") {
                (Icon::FileText, "documento")
            } else if artifact {
                (Icon::Sparkles, "artifact")
            } else {
                (palette_icon(item.kind), item.kind.label())
            };
            let line = row![
                icons::icon(glyph, icons::SIZE, color(p.text.secondary)),
                column![
                    text(item.title.clone())
                        .size(ty::BODY)
                        .color(color(shade))
                        .wrapping(text::Wrapping::None),
                    text(subtitle)
                        .size(ty::MICRO)
                        .color(color(p.text.tertiary))
                        .wrapping(text::Wrapping::None),
                ],
                Space::new().width(Length::Fill),
                text(kind).size(ty::MICRO).color(color(p.text.tertiary)),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center);
            let entry = row_button(
                line.into(),
                index == *at && actions.is_none(),
                Message::PaletteChoose(index),
                p,
            );
            // Resting the pointer on a result previews its session, as the arrows do.
            list = list.push(mouse_area(entry).on_enter(Message::PaletteHover(index)));
        }
        if results.is_empty() {
            list = list.push(text("Nada coincide").size(ty::BODY).color(color(p.text.tertiary)));
        }
        let preview = results.get(*at).and_then(|(item, _)| match quick::pick(&item.key) {
            Some(Pick::Session(id)) => Some(self.palette_preview(&id, *actions)),
            _ => None,
        });
        // The right padding keeps each row's kind clear of the scrollbar drawn over the list.
        let list = scrollable(list.padding(iced::Padding { right: 14.0, ..iced::Padding::ZERO }))
            .id(iced::widget::Id::new(PALETTE_LIST));
        let mut body = row![container(list).width(Length::FillPortion(5)).height(420)].spacing(12);
        if let Some(preview) = preview {
            body = body.push(container(preview).width(Length::FillPortion(6)).height(420));
        }
        let content = column![
            input,
            body,
            hint("↑ ↓ o Ctrl+J Ctrl+K mueven · Tab acciones · Enter abre · Esc cierra", p),
        ]
        .spacing(10);
        modal(content.into(), 980.0, p)
    }

    /// "Filtrar por proyecto": the projects, the ones shown now checked. Enter or a click
    /// shows one alone; Tab or its "sumar" adds it to the ones shown.
    pub(super) fn projects_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Projects { needle, at } = &self.overlay else {
            return Space::new().into();
        };
        let f = &self.filters;
        let input = text_input("Proyecto", needle)
            .id(iced::widget::Id::new(PROJECT_FILTER))
            .on_input(Message::ProjectsInput)
            .on_submit(Message::ProjectsSubmit)
            .size(ty::READ)
            .padding([8, 10])
            .icon(text_input::Icon {
                font: icons::FONT,
                code_point: Icon::Filter.glyph().chars().next().unwrap_or(' '),
                size: Some(icons::SIZE.into()),
                spacing: 8.0,
                side: text_input::Side::Left,
            })
            .style(move |_, status| controls::input(p, status));
        let picks = self.project_picks(needle);
        let mut list = column![].spacing(2);
        for (index, pick) in picks.iter().enumerate() {
            let (name, place, on) = match pick {
                None => {
                    let none = f.projects.is_empty() && f.hide_projects.is_empty();
                    ("Todos los proyectos".to_string(), String::new(), none)
                }
                Some(choice) => {
                    let hidden = f.hide_projects.contains(&choice.path);
                    let place = match hidden {
                        true => format!("oculto · {}", choice.tip),
                        false => choice.tip.clone(),
                    };
                    (choice.name.clone(), place, f.projects.contains(&choice.path))
                }
            };
            let mark: Element<'_, Message> = match on {
                true => icons::icon(Icon::Check, icons::SIZE, color(p.accent.default)).into(),
                false => Space::new().width(icons::SIZE).into(),
            };
            let line = row![
                mark,
                text(name).size(ty::BODY).wrapping(text::Wrapping::None),
                Space::new().width(Length::Fill),
                text(place)
                    .size(ty::MICRO)
                    .color(color(p.text.tertiary))
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center);
            let entry = row_button(line.into(), index == *at, Message::ProjectsChoose(index), p);
            let mut whole = row![entry].spacing(2).align_y(iced::Alignment::Center);
            if pick.is_some() {
                let label = if on { "quitar" } else { "sumar" };
                let add = button(text(label).size(ty::SMALL).color(color(p.text.tertiary)))
                    .padding([5, 8])
                    .on_press(Message::ProjectsToggle(index))
                    .style(move |_, status| controls::ghost(p, status));
                whole = whole.push(add);
            }
            list = list.push(whole);
        }
        if picks.is_empty() {
            list = list.push(
                text("Ningún proyecto coincide").size(ty::BODY).color(color(p.text.tertiary)),
            );
        }
        // The right padding keeps each row clear of the scrollbar drawn over the list.
        let list = scrollable(list.padding(iced::Padding { right: 14.0, ..iced::Padding::ZERO }))
            .id(iced::widget::Id::new(PROJECT_LIST));
        let content = column![
            input,
            container(list).height(PROJECT_LIST_HEIGHT),
            hint(
                "↑ ↓ mueven · Enter ve solo ese proyecto · Tab lo suma o lo quita · Esc cierra",
                p
            ),
        ]
        .spacing(10);
        modal(content.into(), 620.0, p)
    }

    /// The highlighted session in Ctrl+K: its screen, footer, branch and PR, or its actions.
    fn palette_preview(&self, id: &str, actions: Option<usize>) -> Element<'_, Message> {
        let p = &self.palette;
        let Some(card) = self.card(id) else { return Space::new().into() };
        let mut column_ = column![
            row![
                text(card.glyph).font(SYMBOLS).size(13).color(state_color(p, card.state)),
                text(card.title.clone()).font(UI_STRONG).size(ty::READ),
            ]
            .spacing(8),
            controls::with_icon(
                Icon::Branch,
                color(p.text.tertiary),
                text(joined(&[&card.project, &card.branch]))
                    .font(ty::UI)
                    .size(ty::SMALL)
                    .color(color(p.text.secondary)),
            ),
        ]
        .spacing(6);
        if let Some(pr) = &card.pr {
            column_ = column_.push(
                text(format!("PR #{} {}", pr.number, pr.label))
                    .size(ty::SMALL)
                    .color(color(p.text.secondary)),
            );
        }
        if let Some(estado) = &card.estado {
            column_ = column_.push(controls::with_icon(
                Icon::MapPin,
                color(p.text.tertiary),
                text(estado.clone()).size(ty::SMALL),
            ));
        }
        if let Some(need) = &card.need {
            column_ = column_.push(text(need.clone()).size(ty::SMALL).color(color(p.state.needs)));
        }
        match actions {
            Some(chosen) => {
                let mut list = column![
                    text("Acciones").font(UI_MEDIUM).size(ty::SMALL).color(color(p.text.tertiary))
                ]
                .spacing(2);
                for (index, action) in quick::session_actions(&card).into_iter().enumerate() {
                    let label = text(action.label(card.state == State::Paused)).size(ty::BODY);
                    list = list.push(row_button(
                        label.into(),
                        index == chosen,
                        Message::PaletteDo(index),
                        p,
                    ));
                }
                column_ = column_.push(list);
            }
            None => {
                let screen = container(self.terminal(Surface::Preview, id))
                    .height(Length::Fill)
                    .style(move |_| container::Style {
                        border: Border {
                            color: color(p.border.subtle),
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        ..container::Style::default()
                    });
                column_ = column_.push(screen);
            }
        }
        column_.into()
    }

    pub(super) fn bandeja_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Bandeja { at, reply } = &self.overlay else { return Space::new().into() };
        let queue = self.bandeja_queue();
        let title = row![
            text("Bandeja").font(UI_STRONG).size(ty::HEADING),
            text(inbox::counter(*at, queue.len())).size(ty::BODY).color(color(p.text.secondary)),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center);
        let keys = hint(
            "j k siguiente y anterior · 1-9 elige una opción · Enter envía · o abre · e leída · s posponer 30 min · Esc sale",
            p,
        );
        let Some(card) = queue.get(*at).and_then(|id| self.card(id)) else {
            let body = column![
                title,
                centered(text("Nadie te espera.").size(ty::READ).color(color(p.text.secondary))),
                keys
            ]
            .spacing(12)
            .padding(24);
            return container(body).width(Length::Fill).height(Length::Fill).into();
        };
        let mut facts = row![
            text(card.glyph).font(SYMBOLS).size(14).color(state_color(p, card.state)),
            text(card.title.clone()).font(UI_STRONG).size(ty::HEADING),
            text(card.project.clone()).size(ty::BODY).color(color(p.text.secondary)),
            text(card.branch.clone()).font(ty::UI).size(ty::SMALL).color(color(p.text.tertiary)),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);
        if let Some(pr) = &card.pr {
            facts = facts.push(
                text(format!("PR #{}", pr.number))
                    .font(ty::UI)
                    .size(ty::SMALL)
                    .color(color(p.text.secondary)),
            );
        }
        for link in self
            .open_links(&card)
            .into_iter()
            .filter(|l| l.label != "Repositorio" && !l.label.starts_with("PR"))
        {
            facts = facts
                .push(text(link.label).font(MONO).size(ty::SMALL).color(color(p.text.secondary)));
        }
        let mut body = column![title, facts].spacing(12).padding(24);
        if !card.status.is_empty() {
            body = body.push(text(card.status.clone()).size(ty::BODY).color(color(p.state.needs)));
        }
        let lines =
            self.attached.get(&card.id).map(|a| a.screen.last_lines(12)).unwrap_or_default();
        let options = inbox::menu_options(&lines);
        body = body.push(
            text("Te está preguntando")
                .font(UI_MEDIUM)
                .size(ty::SMALL)
                .color(color(p.text.tertiary)),
        );
        let screen =
            container(self.terminal(Surface::Preview, &card.id)).height(300).style(move |_| {
                container::Style {
                    border: Border {
                        color: color(p.border.subtle),
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    ..container::Style::default()
                }
            });
        body = body.push(screen);
        if !options.is_empty() {
            let mut list = row![].spacing(6);
            for (digit, label) in options {
                let line = row![
                    text(digit.to_string())
                        .font(ty::UI)
                        .size(ty::BODY)
                        .color(color(p.accent.default)),
                    text(label).size(ty::BODY)
                ]
                .spacing(6);
                list = list.push(
                    button(line).padding([4, 10]).on_press(Message::BandejaKey(digit)).style(
                        move |_, _| button::Style {
                            background: fill(color(p.bg.elevated)),
                            text_color: color(p.text.primary),
                            border: Border {
                                color: color(p.border.default),
                                width: 1.0,
                                radius: 5.0.into(),
                            },
                            ..button::Style::default()
                        },
                    ),
                );
            }
            body = body.push(list);
        }
        if let Some(estado) = &card.estado {
            body = body.push(controls::with_icon(
                Icon::MapPin,
                color(p.text.tertiary),
                text(estado.clone()).size(ty::BODY),
            ));
        }
        if let Some(need) = &card.need {
            body = body.push(text(need.clone()).size(ty::BODY).color(color(p.state.needs)));
        }
        let input =
            text_input("Escribí la respuesta y apretá Enter (vacía manda solo Enter)", reply)
                .id(iced::widget::Id::new("bandeja"))
                .on_input(Message::BandejaInput)
                .on_submit(Message::BandejaSend)
                .size(ty::READ)
                .padding([8, 10])
                .style(move |_, status| controls::input(p, status));
        body = body.push(input).push(keys);
        container(scrollable(body)).width(Length::Fill).height(Length::Fill).into()
    }

    pub(super) fn away_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Away { at } = &self.overlay else { return Space::new().into() };
        let working: Vec<String> = self
            .snapshot
            .sessions
            .iter()
            .filter(|s| s.state == "working")
            .map(|s| s.id.clone())
            .collect();
        let changes = self.away_changes();
        let groups = inbox::panel(&changes, &working);
        let mut body = column![
            row![
                text("Mientras no estabas").font(UI_STRONG).size(ty::HEADING),
                Space::new().width(Length::Fill),
                button(text("Marcar todo como visto").size(ty::SMALL))
                    .padding([4, 10])
                    .on_press(Message::AwayClear),
            ]
            .align_y(iced::Alignment::Center)
        ]
        .spacing(10)
        .padding(24);
        if changes.is_empty() {
            body = body.push(
                text("Nada cambió desde la última vez que miraste. hangard anota lo que pasa en cada sesión, aunque esta ventana esté cerrada.")
                    .size(ty::BODY)
                    .color(color(p.text.secondary)),
            );
        }
        let mut index = 0;
        let now = now_ms();
        for (what, rows) in groups {
            body = body.push(
                text(what.heading()).font(UI_MEDIUM).size(ty::SMALL).color(color(p.text.tertiary)),
            );
            for change in rows {
                let card = self.card(&change.session);
                let when = match change.at_ms {
                    0 => String::new(),
                    at => view::humanize_age(now.saturating_sub(at)),
                };
                // A session closed since keeps the title and project the log wrote down.
                let (glyph, shade, title, project) = match &card {
                    Some(card) => (
                        card.glyph,
                        state_color(p, card.state),
                        card.title.clone(),
                        card.project.clone(),
                    ),
                    None => {
                        let project = format!("{} · cerrada", change.project);
                        ("×", color(p.text.tertiary), change.title.clone(), project)
                    }
                };
                let mut line = row![
                    text(glyph).font(SYMBOLS).size(12).color(shade),
                    text(title).size(ty::BODY).wrapping(text::Wrapping::None),
                    text(project).size(ty::SMALL).color(color(p.text.tertiary)),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center);
                if let Some(note) = &change.note {
                    line = line.push(
                        text(note.clone())
                            .font(ty::UI)
                            .size(ty::SMALL)
                            .color(color(p.text.secondary)),
                    );
                }
                if change.held {
                    line = line.push(
                        text("en silencio")
                            .size(ty::MICRO)
                            .font(UI_MEDIUM)
                            .color(color(p.state.needs)),
                    );
                }
                let estado =
                    change.estado.clone().or_else(|| card.as_ref().and_then(|c| c.estado.clone()));
                if let Some(estado) = &estado {
                    line = line.push(controls::with_icon(
                        Icon::MapPin,
                        color(p.text.tertiary),
                        text(estado.clone())
                            .size(ty::SMALL)
                            .color(color(p.text.secondary))
                            .wrapping(text::Wrapping::None),
                    ));
                }
                line = line
                    .push(Space::new().width(Length::Fill))
                    .push(text(when).size(ty::SMALL).color(color(p.text.tertiary)));
                body = body.push(row_button(
                    line.into(),
                    index == *at,
                    Message::AwayOpen(change.session.clone()),
                    p,
                ));
                index += 1;
            }
        }
        body = body.push(hint("j k mueven · Enter abre · a marca todo como visto · Esc cierra", p));
        container(scrollable(body)).width(Length::Fill).height(Length::Fill).into()
    }

    /// The box that asks for a session name, a view name or a project icon.
    pub(super) fn prompt_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Prompt { ask, text: value } = &self.overlay else {
            return Space::new().into();
        };
        let (title, placeholder, note) = match ask {
            Ask::Rename(_) => (
                "Renombrar pane".to_string(),
                "Nombre de la sesión",
                "Enter confirma · Esc cancela · vacío vuelve al título que pone Claude",
            ),
            Ask::Badge => (
                "Letra de esta ventana".to_string(),
                "P",
                "Enter confirma · Esc cancela · una letra o un número, vacío la quita",
            ),
            Ask::SaveView => (
                "Nombre de la vista".to_string(),
                "pendientes",
                "Enter confirma · Esc cancela · guarda los filtros y el orden de ahora",
            ),
            Ask::Icon(_, name) => (
                format!("Icono de {name} (emoji o letras)"),
                "🛩 o HG",
                "Enter confirma · Esc cancela · vacío vuelve a su icono",
            ),
            Ask::NewChat => (
                "Nuevo chat libre (nombre)".to_string(),
                "plan del viaje",
                "Enter confirma · Esc cancela · se crea una carpeta en la de chats",
            ),
            Ask::AddRepo(_) => (
                "Elegí la carpeta del repositorio".to_string(),
                "la carpeta que tiene el .git adentro",
                "Enter confirma · Esc cancela",
            ),
            Ask::NewBranch(repo) => (
                format!(
                    "Nuevo worktree en {} (nombre de la rama)",
                    hangar_core::git::repo_name(repo)
                ),
                "ED-1965",
                "Enter confirma · Esc cancela",
            ),
            Ask::OtherAccount(id) => (
                format!(
                    "Abrir {} con otra cuenta",
                    self.session(id).map(|s| s.name.as_str()).unwrap_or("la sesión")
                ),
                "Nombre de la sesión nueva (opcional)",
                "Enter abre una conversación nueva en la misma carpeta · Esc cancela",
            ),
        };
        let mut content = column![
            text(title).font(UI_STRONG).size(ty::READ),
            text_input(placeholder, value)
                .id(iced::widget::Id::new("prompt"))
                .on_input(Message::PromptInput)
                .on_submit(Message::PromptSubmit)
                .size(ty::READ)
                .padding([8, 10])
                .style(move |_, status| controls::input(p, status)),
        ]
        .spacing(10);
        if let Some(choose) = self.prompt_choices(ask) {
            content = content.push(choose);
        }
        if let Some(said) = &self.prompt_note {
            content = content.push(text(said.clone()).size(ty::SMALL).color(color(p.state.needs)));
        }
        content = content.push(hint(note, p));
        modal_keeping(content.into(), 460.0, p)
    }

    /// The buttons under the box that choose with the system's dialog instead of typing:
    /// a picture for a project's logo, or the repository's folder.
    fn prompt_choices<'a>(&'a self, ask: &Ask) -> Option<Element<'a, Message>> {
        let p = &self.palette;
        let tip = |content: Element<'a, Message>, said: &'static str| -> Element<'a, Message> {
            super::shell::hover_tip(
                content,
                super::shell::tip_box(said, p),
                iced::widget::tooltip::Position::Bottom,
            )
            .into()
        };
        match ask {
            Ask::Icon(repo, _) => {
                let mut choices = row![tip(
                    super::shell::flat_button(
                        "Elegir imagen…",
                        Some(Message::PickLogo(repo.clone())),
                        p
                    ),
                    "PNG, JPEG, WebP o SVG de hasta 1 MB"
                )]
                .spacing(8);
                let chosen = self.config.as_ref().is_some_and(|c| c.logos.contains_key(repo));
                if chosen {
                    choices = choices.push(tip(
                        super::shell::flat_button(
                            "Quitar el logo",
                            Some(Message::ClearLogo(repo.clone())),
                            p,
                        ),
                        "Vuelve al emoji, las letras o el logo del repositorio",
                    ));
                }
                Some(choices.into())
            }
            Ask::AddRepo(back) => Some(tip(
                super::shell::flat_button("Elegir carpeta…", Some(Message::PickRepo(*back)), p),
                "Abre la ventana del sistema para elegir la carpeta",
            )),
            Ask::NewChat => self.account_choices(self.account),
            Ask::NewBranch(repo) => self.account_choices(self.lit_account(Some(repo))),
            Ask::OtherAccount(id) => {
                let folder = self.session(id).map(|s| s.folder.as_path());
                self.account_choices(self.lit_other(folder))
            }
            _ => None,
        }
    }

    /// The "Cuenta" chips of a box creating a session, with the one at `lit` lit; none when
    /// `~/.claude-accounts.json` names fewer than two accounts.
    pub(super) fn account_choices(&self, lit: Option<usize>) -> Option<Element<'_, Message>> {
        if self.accounts.is_empty() {
            return None;
        }
        let p = &self.palette;
        let mut choices = row![text("Cuenta").size(ty::SMALL).color(color(p.text.secondary))]
            .spacing(4)
            .align_y(iced::Alignment::Center);
        for (at, name) in self.accounts.iter().enumerate() {
            let on = Some(at) == lit;
            choices = choices.push(
                button(text(name.as_str()).size(ty::SMALL))
                    .padding([4, 12])
                    .on_press(Message::Account(at))
                    .style(move |_, status| controls::chip(p, on, status)),
            );
        }
        Some(choices.into())
    }
}
