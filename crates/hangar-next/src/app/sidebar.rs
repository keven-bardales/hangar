//! The session sidebar: header, attention row, cards, the options popover, the card menu and
//! the hover card with its live preview.

use crate::typography as ty;
use hangar_core::status::State;
use hangar_core::view::{Grouping, Sort};
use iced::widget::canvas::{self, Cache, Geometry};
use iced::widget::{
    Space, button, canvas as canvas_widget, column, container, mouse_area, opaque, pick_list, pin,
    row, scrollable, text, text_input, tooltip,
};
use iced::{Border, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::path::PathBuf;

use super::options_keys::{OPTIONS_SCROLL, PROJECT_LIST, PROJECT_SEARCH, Stop};
use super::shell::{
    elevated, empty, fill, flat_button, hover_tip, icon_flat, tip_box, tip_box_owned,
};
use super::{
    App, Ask, CardMenu, FilterChange, Link, MenuItem, Message, UI_MEDIUM, UI_STRONG, color,
    state_color,
};
use crate::cards::{self, Card};
use crate::controls;
use crate::icons::{self, Icon};
use crate::keymap::{KeyName, Stroke};
use crate::local::{LOGO_SIDE, Logo};
use crate::terminal_view::{MONO, SYMBOLS, Surface};
use crate::tokens::Theme as Palette;
use iced::Task;

/// The options popover's width: wide enough for the longest project names.
const OPTIONS_WIDTH: f32 = 420.0;
/// The room the options popover leaves at the window's bottom: the status bar and a gap.
const OPTIONS_BOTTOM: f32 = 33.0;
/// The tallest the options popover gets, in a window with room for it.
const OPTIONS_MAX: f32 = 960.0;
/// The most room the project list takes in the options popover before it scrolls: a dozen
/// rows of one line.
pub(super) const PROJECTS_MAX: f32 = 288.0;
/// The height of one project row of that list with the gap under it.
pub(super) const PROJECT_LINE: f32 = 24.0;
/// The keys that drive "Opciones", said under it while the keyboard does.
pub(super) const OPTIONS_KEYS: &str = "↑ ↓ cambian de fila · Tab pasa al siguiente · Enter lo cambia · escribí para buscar un proyecto · Esc cierra";
/// The states "Opciones" filters by, in the order of their chips.
pub(super) const OPTION_STATES: [State; 4] =
    [State::NeedsYou, State::Working, State::Done, State::Paused];
/// The most room the saved views take in the options popover before they scroll.
const VIEWS_MAX: f32 = 140.0;
/// The hover card's width and the height of its live terminal.
const PEEK_WIDTH: f32 = 620.0;
const PEEK_TERMINAL: f32 = 330.0;

/// A project logo drawn from its scaled pixels, once, into a cache.
struct LogoView<'a> {
    rgba: &'a [u8],
    cache: &'a Cache,
}

impl<Message> canvas::Program<Message> for LogoView<'_> {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let geometry = self.cache.draw(renderer, bounds.size(), |frame| {
            let cell = bounds.width.min(bounds.height) / LOGO_SIDE as f32;
            for (at, px) in self.rgba.as_chunks::<4>().0.iter().enumerate() {
                if px[3] == 0 {
                    continue;
                }
                let (x, y) = ((at % LOGO_SIDE) as f32, (at / LOGO_SIDE) as f32);
                let c = Color::from_rgba8(px[0], px[1], px[2], f32::from(px[3]) / 255.0);
                frame.fill_rectangle(
                    Point::new(x * cell, y * cell),
                    Size::new(cell + 0.5, cell + 0.5),
                    c,
                );
            }
        });
        vec![geometry]
    }
}

/// A button that reads as a toggle: accent text and border when on.
fn toggle<'a>(label: String, on: bool, message: Message, p: &'a Palette) -> Element<'a, Message> {
    toggle_with(text(label).size(ty::SMALL).into(), on, message, p)
}

/// [`toggle`] with any label: an icon or a state dot before the words.
fn toggle_with<'a>(
    label: Element<'a, Message>,
    on: bool,
    message: Message,
    p: &'a Palette,
) -> Element<'a, Message> {
    toggle_lit(label, on, false, message, p)
}

/// [`toggle_with`], ringed while the keyboard is on it.
fn toggle_lit<'a>(
    label: Element<'a, Message>,
    on: bool,
    lit: bool,
    message: Message,
    p: &'a Palette,
) -> Element<'a, Message> {
    button(container(label).center_y(Length::Fill))
        .padding([0, 8])
        .height(controls::SMALL)
        .on_press(message)
        .style(move |_, status| {
            let mut s = controls::chip(p, on, status);
            if lit {
                s.border = controls::ring(p, s.border);
            }
            s
        })
        .into()
}

pub(super) fn heading<'a>(label: &'a str, p: &'a Palette) -> Element<'a, Message> {
    text(label).font(UI_MEDIUM).size(ty::MICRO).color(color(p.text.tertiary)).into()
}

/// One project of the options' list: its whole name, wrapped when long, and its folder in a
/// tooltip.
fn project_row<'a>(
    name: String,
    tip: String,
    on: bool,
    lit: bool,
    message: Message,
    p: &'a Palette,
) -> Element<'a, Message> {
    let row_ = button(text(name).size(ty::SMALL).wrapping(text::Wrapping::WordOrGlyph))
        .padding([3, 8])
        .width(Length::Fill)
        .on_press(message)
        .style(move |_, status| {
            let mut s = controls::menu_row(p, true, on, status);
            if on {
                s.background = fill(color(p.accent.soft));
            }
            if lit {
                s.border = controls::ring(p, s.border);
            }
            s
        });
    hover_tip(row_, tip_box_owned(tip, p), tooltip::Position::Left).into()
}

/// A project of "Opciones": a click adds it to the ones shown or takes it out, and its
/// "ocultar" leaves it out of the list, so "todo menos estos" is a few clicks. `lit` says
/// which of the two the keyboard is on.
fn project_line<'a>(
    name: String,
    tip: String,
    on: bool,
    hidden: bool,
    lit: (bool, bool),
    project: PathBuf,
    p: &'a Palette,
) -> Element<'a, Message> {
    let shown_name = match hidden {
        true => format!("{name} · oculto"),
        false => name.clone(),
    };
    let does = match on {
        true => format!("Dejar de mostrar {name}"),
        false => format!("Mostrar {name}, junto a los otros que elijas"),
    };
    let pick = project_row(
        shown_name,
        format!(
            "{does}
{tip}"
        ),
        on,
        lit.0,
        Message::Filter(FilterChange::ToggleProject(project.clone())),
        p,
    );
    let (label, hint) = match hidden {
        true => ("mostrar", format!("Volver a mostrar {name}")),
        false => ("ocultar", format!("Mostrar todo menos {name}")),
    };
    let hide = button(text(label).size(ty::SMALL).color(color(match hidden {
        true => p.accent.default,
        false => p.text.tertiary,
    })))
    .padding([3, 8])
    .on_press(Message::Filter(FilterChange::HideProject(project)))
    .style(move |_, status| {
        let mut s = controls::ghost(p, status);
        if lit.1 {
            s.border = controls::ring(p, s.border);
        }
        s
    });
    let hide = hover_tip(hide, tip_box_owned(hint, p), tooltip::Position::Left);
    row![pick, hide].spacing(2).align_y(iced::Alignment::Center).into()
}

/// How strong a card's state dot is drawn on each second's tick: "te necesita" pulses
/// deeply, "trabajando" breathes, "listo" and "en pausa" sit still.
pub(super) fn dot_alpha(state: State, low: bool) -> f32 {
    match (state, low) {
        (State::NeedsYou, true) => 0.4,
        (State::Working, true) => 0.7,
        _ => 1.0,
    }
}

/// One line of a card's menu: a section heading, or an entry that runs its message.
pub(super) enum MenuEntry {
    Heading(&'static str),
    Row(String, Option<Box<Message>>),
}

/// The width of a session's right-click menu, and the room around its entries.
const MENU_WIDTH: f32 = 260.0;
const MENU_PADDING: f32 = 8.0;

/// How tall [`App::menu_view`] draws `entries`, so the menu opens whole inside the window.
fn entries_height(entries: &[MenuEntry]) -> f32 {
    const SPACING: f32 = 2.0;
    // A heading's line, and the separator with its padding above every heading but the first.
    const HEADING: f32 = ty::MICRO * 1.4;
    const SEPARATOR: f32 = 9.0;
    let drawn: f32 = entries
        .iter()
        .enumerate()
        .map(|(n, entry)| match entry {
            MenuEntry::Row(..) => controls::SMALL + SPACING,
            MenuEntry::Heading(_) if n > 0 => HEADING + SEPARATOR + 2.0 * SPACING,
            MenuEntry::Heading(_) => HEADING + SPACING,
        })
        .sum();
    drawn - SPACING + 2.0 * MENU_PADDING
}

/// A plain row button for menus and lists; without a message it is drawn disabled.
pub(super) fn menu_row<'a>(
    label: String,
    message: Option<Message>,
    p: &'a Palette,
) -> Element<'a, Message> {
    menu_row_lit(label, message, false, p)
}

/// [`menu_row`], ringed in the accent when the keyboard is on it.
fn menu_row_lit<'a>(
    label: String,
    message: Option<Message>,
    lit: bool,
    p: &'a Palette,
) -> Element<'a, Message> {
    let enabled = message.is_some();
    let label = container(text(label).size(ty::BODY)).center_y(Length::Fill);
    let mut b = button(label)
        .padding([0, 10])
        .height(controls::SMALL)
        .width(Length::Fill)
        .style(move |_, status| controls::menu_row(p, enabled, lit, status));
    if let Some(message) = message {
        b = b.on_press(message);
    }
    b.into()
}

impl App {
    pub(super) fn sidebar_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let sidebar = self.sidebar_model();
        let button_tip =
            |label: &'static str, message: Option<Message>, tip: String| -> Element<'_, Message> {
                // "+ sesión" reads as Lucide's plus before the word.
                let shown: Element<'_, Message> = match label.strip_prefix("+ ") {
                    Some(word) => controls::labelled(
                        controls::with_icon(
                            Icon::Plus,
                            color(p.text.secondary),
                            text(word).size(ty::BODY),
                        ),
                        controls::Kind::Ghost,
                        controls::SMALL,
                        message,
                        p,
                    )
                    .padding([0.0, 8.0])
                    .into(),
                    None => flat_button(label, message, p),
                };
                hover_tip(shown, tip_box_owned(tip, p), tooltip::Position::Bottom).into()
            };
        let header = row![
            text("Sesiones").font(UI_STRONG).size(ty::BODY),
            hover_tip(
                text(sidebar.heading_count()).size(ty::SMALL).color(color(
                    match sidebar.shown < sidebar.count {
                        true => p.text.secondary,
                        false => p.text.tertiary,
                    }
                )),
                tip_box_owned(
                    match sidebar.shown < sidebar.count {
                        true => format!(
                            "Los filtros de Opciones ocultan {} sesiones",
                            sidebar.count - sidebar.shown
                        ),
                        false => "Todas las sesiones".into(),
                    },
                    p
                ),
                tooltip::Position::Bottom,
            ),
            Space::new().width(Length::Fill),
            button_tip(
                "+ sesión",
                Some(Message::Run(crate::keymap::Action::NewSession)),
                "Abrir una sesión en un worktree (Ctrl+Shift+T)".into()
            ),
            button_tip(
                "+ worktree",
                Some(Message::Run(crate::keymap::Action::NewWorktree)),
                "Crear un worktree eligiendo solo el proyecto (Ctrl+Shift+N)".into()
            ),
            button_tip(
                "Opciones",
                Some(Message::Options(!self.options)),
                "Agrupar, ordenar, filtrar y vistas".into()
            ),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center);
        let mut list = column![container(header).padding([8, 10])].spacing(6);
        let body: Element<'_, Message> = match (&self.link, sidebar.groups.is_empty()) {
            (Link::Down { .. } | Link::Connecting, _) if self.snapshot.sessions.is_empty() => {
                empty("Sin conexión con hangard: no hay sesiones que mostrar.", p)
            }
            (_, true) if self.snapshot.sessions.is_empty() => {
                empty("Todavía no abriste ninguna sesión.\nApretá + sesión o Ctrl+Shift+T.", p)
            }
            (_, true) => empty("Ninguna sesión pasa los filtros.", p),
            (_, false) => {
                let ring = self.list.as_ref().map(|l| l.at);
                let mut groups = column![].spacing(4).padding([0, 8]);
                let mut at = 0;
                for group in &sidebar.groups {
                    if let Some(heading) = &group.heading {
                        let heading = row![
                            controls::chevron(true, p),
                            text(heading.clone())
                                .font(UI_MEDIUM)
                                .size(ty::SMALL)
                                .color(color(p.text.tertiary)),
                        ]
                        .spacing(4)
                        .align_y(iced::Alignment::Center);
                        groups = groups.push(container(heading).padding([6, 6]));
                    }
                    for card in &group.cards {
                        groups = groups.push(self.card_view(card, ring == Some(at)));
                        at += 1;
                    }
                }
                let list = scrollable(groups).height(Length::Fill);
                mouse_area(list)
                    .on_enter(Message::PointerInList(true))
                    .on_exit(Message::PointerInList(false))
                    .into()
            }
        };
        list = list.push(body).push(self.runs_footer());
        container(list)
            .width(self.sidebar_shown())
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: fill(color(p.bg.panel)),
                ..container::Style::default()
            })
            .into()
    }

    fn project_icon(&self, card: &Card) -> Element<'_, Message> {
        let p = &self.palette;
        let tip = match card.repo.is_some() {
            true => format!("Cambiar el icono de {}", card.project),
            false => "Esta carpeta no está en ningún repo conocido".to_string(),
        };
        let logo = card.repo.as_ref().and_then(|repo| -> Option<Element<'_, Message>> {
            match self.local.logos.get(repo)? {
                Logo::Pixels(rgba) => {
                    let cache = self.logo_caches.get(&card.id)?;
                    Some(canvas_widget(LogoView { rgba, cache }).width(14).height(14).into())
                }
                Logo::Svg(_) => {
                    let handle = self.svg_logos.get(repo)?.clone();
                    Some(iced::widget::svg(handle).width(14).height(14).into())
                }
            }
        });
        let inner: Element<'_, Message> = match logo {
            Some(logo) => logo,
            None => {
                let tint = p.terminal.ansi[cards::tint(&card.project)];
                text(cards::icon_text(card, &self.local))
                    .font(UI_STRONG)
                    .size(ty::MICRO)
                    .color(color(tint))
                    .into()
            }
        };
        let icon =
            container(inner).width(18).height(18).center(18).style(move |_| container::Style {
                background: fill(color(p.bg.elevated)),
                border: Border { color: color(p.border.default), width: 1.0, radius: 4.0.into() },
                ..container::Style::default()
            });
        // A project in the config gets its icon changed with a click; the placeholder has none.
        let icon: Element<'_, Message> = match &card.repo {
            Some(repo) => button(icon)
                .padding(0)
                .on_press(Message::Ask(Ask::Icon(repo.clone(), card.project.clone())))
                .style(move |_, _| button::Style {
                    background: None,
                    text_color: color(p.text.primary),
                    ..button::Style::default()
                })
                .into(),
            None => icon.into(),
        };
        hover_tip(icon, tip_box_owned(tip, p), tooltip::Position::Right).into()
    }

    fn card_view(&self, card: &Card, ring: bool) -> Element<'_, Message> {
        let p = &self.palette;
        let state = state_color(p, card.state);
        let exited = self.attached.get(&card.id).is_some_and(|a| a.exited);
        let dot_tip = match exited {
            true => format!("{} · la shell terminó", card.state_label),
            false => card.state_label.to_string(),
        };
        let glyph = hover_tip(
            text(card.glyph).font(SYMBOLS).size(12).color(Color {
                // The clock stops in the background, so the dot sits still there.
                a: dot_alpha(card.state, self.window_focused && super::now_ms() / 1000 % 2 == 1),
                ..state
            }),
            tip_box_owned(dot_tip, p),
            tooltip::Position::Top,
        );
        let mut first = row![glyph].spacing(8).align_y(iced::Alignment::Center);
        if !card.project.is_empty() {
            // The logo rides on the project's own row so the cards keep the sidebar's width.
            first = first.push(self.project_icon(card));
            let chip = container(
                text(card.project.clone())
                    .font(UI_MEDIUM)
                    .size(ty::MICRO)
                    .color(color(p.text.secondary)),
            )
            .padding([1, 6])
            .style(move |_| container::Style {
                background: fill(color(p.bg.elevated)),
                border: Border { radius: 3.0.into(), ..Border::default() },
                ..container::Style::default()
            });
            let tip = match &card.repo {
                Some(repo) => repo.display().to_string(),
                None => card.project.clone(),
            };
            first = first.push(hover_tip(chip, tip_box_owned(tip, p), tooltip::Position::Top));
        }
        first = first.push(Space::new().width(Length::Fill));
        if card.snoozed_until.is_some() {
            let clock = icons::icon(Icon::Clock, icons::TINY, color(p.text.tertiary));
            first = first.push(hover_tip(
                clock,
                tip_box("Pospuesta en la bandeja", p),
                tooltip::Position::Top,
            ));
        }
        if card.unread {
            let bell = icons::icon(Icon::Bell, icons::TINY, color(p.state.needs));
            first = first.push(hover_tip(
                bell,
                tip_box("Sin leer (Ctrl+Shift+U)", p),
                tooltip::Position::Top,
            ));
        }
        let (agent_glyph, agent_name) = card.agent;
        let agent = text(agent_glyph).font(SYMBOLS).size(12).color(color(p.text.tertiary));
        first = first.push(hover_tip(agent, tip_box(agent_name, p), tooltip::Position::Top));
        if let Some(number) = card.number {
            let label =
                text(number.to_string()).font(ty::UI).size(ty::MICRO).color(color(p.text.tertiary));
            first = first.push(hover_tip(
                label,
                tip_box_owned(format!("Alt+{number}"), p),
                tooltip::Position::Top,
            ));
        }
        let closing = self.closing.as_deref() == Some(card.id.as_str());
        let shown: Element<'_, Message> = match closing {
            true => text("¿cerrar?").size(ty::SMALL).color(color(p.status.danger)).into(),
            false => icons::icon(Icon::Close, icons::SMALL, color(p.text.tertiary)).into(),
        };
        let close = button(shown)
            .padding([1, 2])
            .on_press(Message::CloseAsk(card.id.clone()))
            .style(move |_, status| button::Style {
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..controls::ghost(p, status)
            });
        let close_tip = match closing {
            true => "Clic otra vez para cerrar la sesión",
            false => "Cerrar la sesión (Ctrl+Shift+W)",
        };
        first = first.push(hover_tip(close, tip_box(close_tip, p), tooltip::Position::Top));
        let status_color = if card.status_urgent { p.state.needs } else { p.text.secondary };
        let mut branch = row![
            icons::icon(Icon::Branch, icons::TINY, color(p.text.tertiary)),
            text(card.branch.clone())
                .font(ty::UI)
                .size(ty::SMALL)
                .color(color(p.text.secondary))
                .wrapping(text::Wrapping::None)
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        if card.principal {
            let marker = text("principal").size(ty::MICRO).color(color(p.text.tertiary));
            branch = branch.push(hover_tip(
                marker,
                tip_box("Es la rama principal del repo", p),
                tooltip::Position::Top,
            ));
        }
        // A working session says for how long, so a long run stands out.
        let said = match self.working_since.get(&card.id).filter(|_| card.state == State::Working) {
            Some(since) => {
                format!("trabajando {}", working_for(super::now_ms().saturating_sub(*since)))
            }
            None => card.status.clone(),
        };
        // Hovering the status line, and only it, opens the hover card.
        let status = mouse_area(
            container(
                text(said)
                    .size(ty::SMALL)
                    .color(color(status_color))
                    .wrapping(text::Wrapping::None),
            )
            .padding([0, 2]),
        )
        .on_enter(Message::PeekEnter(card.id.clone()))
        .on_exit(Message::PeekLeave);
        let third = row![container(branch).width(Length::Fill).clip(true), status]
            .spacing(8)
            .align_y(iced::Alignment::Center);
        let mut body = column![first, pinned_title(card, p), third].spacing(4);
        // Rows 4 and 5 exist only when there is something to say: a card never shows an empty row.
        if let Some(estado) = &card.estado {
            let line = controls::with_icon(
                Icon::MapPin,
                color(p.text.tertiary),
                text(estado.clone())
                    .size(ty::SMALL)
                    .color(color(p.text.secondary))
                    .wrapping(text::Wrapping::None),
            );
            // The line is cut to the card; the whole of it is in the tooltip (N7).
            let whole = tip_box_owned(estado.clone(), p);
            body = body.push(hover_tip(container(line).clip(true), whole, tooltip::Position::Top));
        }
        if let Some(need) = &card.need {
            let shade =
                if need.starts_with("te necesita") { p.state.needs } else { p.text.tertiary };
            body = body.push(text(need.clone()).size(ty::SMALL).color(color(shade)));
        }
        if card.pr.is_some() || !card.servers.is_empty() {
            let mut chips = row![].spacing(6).align_y(iced::Alignment::Center);
            if let Some(pr) = &card.pr {
                let title = hangar_core::session_links::describe(&pr.url, &card.link_info)
                    .and_then(|l| card.link_info.iter().find(|i| i.url == l.url))
                    .and_then(|i| i.title.clone());
                chips = chips.push(pr_pill(pr, card.ci, title.as_deref(), p));
            }
            for (name, alive, url) in &card.servers {
                chips = chips.push(server_chip(name, *alive, url, p));
            }
            body = body.push(chips.wrap());
        }
        let edge_alpha = if card.selected { 1.0 } else { 0.9 };
        let edge = container(Space::new()).width(3).height(Length::Fill).style(move |_| {
            container::Style {
                background: fill(Color { a: edge_alpha, ..state }),
                ..container::Style::default()
            }
        });
        let selected = card.selected;
        // Each state tints its card, so the list reads by color: yellow asks, green works,
        // a done card he has not read keeps a faint tint, and one he read has none.
        let tint = card_tint(card.state, card.unread).map(|a| Color { a, ..state });
        let inner =
            row![edge, container(body).padding([8, 10]).width(Length::Fill)].height(Length::Shrink);
        let card_button = button(inner)
            .padding(0)
            .width(Length::Fill)
            .on_press(Message::Select(card.id.clone()))
            .style(move |_, status| {
                let base = if selected {
                    color(p.bg.selected)
                } else if let Some(tint) = tint {
                    tint
                } else {
                    Color::TRANSPARENT
                };
                let background = match status {
                    button::Status::Hovered | button::Status::Pressed if !selected => {
                        color(p.bg.hover)
                    }
                    _ => base,
                };
                button::Style {
                    background: fill(background),
                    text_color: color(p.text.primary),
                    border: Border {
                        color: color(p.accent.default),
                        width: if ring { 1.5 } else { 0.0 },
                        radius: 5.0.into(),
                    },
                    ..button::Style::default()
                }
            });
        let card_area =
            mouse_area(card_button).on_right_press(Message::Menu(Some(card.id.clone())));
        card_area.into()
    }

    /// "Ver el navegador de los agentes", with its trade-off in the tooltip.
    fn browser_option(&self) -> Element<'_, Message> {
        use super::browser_view::{Msg, SETTING, SETTING_TIP};
        let p = &self.palette;
        let on = self.browser_setting();
        let lit = self.options_at == Some(Stop::Browser);
        let label = text(SETTING).size(ty::SMALL).into();
        let chip = toggle_lit(label, on, lit, Message::Browser(Msg::Setting(!on)), p);
        hover_tip(chip, tip_box(SETTING_TIP, p), tooltip::Position::Bottom).into()
    }

    /// The projects "Opciones" lists for what its search box holds, the chosen ones first.
    pub(super) fn project_choices(&self) -> Vec<cards::ProjectChoice> {
        let settings = &self.local.settings;
        cards::project_list(
            &settings.repos,
            &settings.chats_dir,
            &self.project_search,
            &self.filters.projects,
        )
    }

    /// Whether the keyboard is on the control of "Opciones" that makes this change.
    fn option_lit(&self, change: &FilterChange) -> bool {
        matches!(&self.options_at, Some(Stop::Change(at)) if at == change)
    }

    /// A chip of "Opciones" that makes `change`, ringed while the keyboard is on it.
    fn option_chip<'a>(
        &'a self,
        label: Element<'a, Message>,
        on: bool,
        change: FilterChange,
    ) -> Element<'a, Message> {
        let lit = self.option_lit(&change);
        toggle_lit(label, on, lit, Message::Filter(change), &self.palette)
    }

    /// [`Self::option_chip`] with plain words.
    fn option_word(&self, label: &str, on: bool, change: FilterChange) -> Element<'_, Message> {
        self.option_chip(text(label.to_string()).size(ty::SMALL).into(), on, change)
    }

    /// "Opciones": grouping, sort, state filters, attention mode, filters, project and views.
    pub(super) fn options_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let f = &self.filters;
        let mut groups = row![].spacing(4);
        for g in Grouping::ALL {
            groups = groups.push(self.option_word(g.label(), f.group == g, FilterChange::Group(g)));
        }
        let sort_lit = self.options_at == Some(Stop::Sort);
        let labels: Vec<&'static str> = Sort::ALL.iter().map(|s| s.label()).collect();
        let sort = pick_list(labels, Some(f.sort.label()), |label: &'static str| {
            let sort = Sort::ALL.into_iter().find(|s| s.label() == label).unwrap_or_default();
            Message::Filter(FilterChange::Sort(sort))
        })
        .text_size(12)
        .padding([6, 10])
        .style(move |_, status| {
            let mut s = controls::picker(p, status);
            if sort_lit {
                s.border = controls::ring(p, s.border);
            }
            s
        })
        .menu_style(move |_| controls::picker_menu(p));
        let mut states = row![].spacing(4);
        for state in OPTION_STATES {
            let on = f.states.contains(&state);
            // A drawn dot in the state's color, as the cards wear it.
            let label = row![
                text("●").font(SYMBOLS).size(9).color(state_color(p, state)),
                text(state.label()).size(ty::SMALL),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center);
            let chip = self.option_chip(label.into(), on, FilterChange::State(state));
            let tip = format!("Mostrar las sesiones en {}", state.label());
            states = states.push(hover_tip(chip, tip_box_owned(tip, p), tooltip::Position::Bottom));
        }
        let unread = self.option_chip(
            controls::with_icon(
                Icon::Bell,
                color(p.text.secondary),
                text("sin leer").size(ty::SMALL),
            ),
            f.unread,
            FilterChange::Unread,
        );
        let unread = hover_tip(
            unread,
            tip_box("Mostrar además las sesiones con algo sin leer, en el estado que sea", p),
            tooltip::Position::Bottom,
        );
        let all =
            self.option_word("Todos", f.states.is_empty() && !f.unread, FilterChange::AllStates);
        let attention = self.option_chip(
            controls::with_icon(
                Icon::Attention,
                color(p.state.needs),
                text("solo lo que te espera").size(ty::SMALL),
            ),
            f.only_waiting,
            FilterChange::Attention,
        );
        let filters = row![
            self.option_word(
                "Ocultar la rama principal",
                f.hide_default_branch,
                FilterChange::HideMain
            ),
            self.option_word("Ocultar detached HEAD", f.hide_detached, FilterChange::HideDetached),
        ]
        .spacing(4);
        let hidden_count = f.hide_projects.len();
        let everything = f.projects.is_empty() && hidden_count == 0;
        let all_label = match hidden_count {
            0 => "Todos los proyectos".to_string(),
            1 => "Todos menos 1 oculto".to_string(),
            n => format!("Todos menos {n} ocultos"),
        };
        let mut projects = column![project_row(
            all_label,
            "Mostrar todos los proyectos, también los ocultos".into(),
            everything,
            self.option_lit(&FilterChange::AllProjects),
            Message::Filter(FilterChange::AllProjects),
            p
        )]
        .spacing(2)
        .width(Length::Fill);
        for choice in self.project_choices() {
            let on = f.projects.contains(&choice.path);
            let hidden = f.hide_projects.contains(&choice.path);
            let lit = (
                self.option_lit(&FilterChange::ToggleProject(choice.path.clone())),
                self.option_lit(&FilterChange::HideProject(choice.path.clone())),
            );
            projects = projects.push(project_line(
                choice.name,
                choice.tip,
                on,
                hidden,
                lit,
                choice.path,
                p,
            ));
        }
        let mut pr = row![].spacing(4);
        for (slug, label) in cards::PR_FILTERS {
            let chip =
                self.option_word(label, self.pr_filter == slug, FilterChange::Pr(slug.into()));
            let tip = match slug {
                "none" => "Mostrar solo las sesiones sin pull request".to_string(),
                _ => format!("Mostrar solo las sesiones con el pull request {label}"),
            };
            pr = pr.push(hover_tip(chip, tip_box_owned(tip, p), tooltip::Position::Bottom));
        }
        let mut views = column![].spacing(2);
        let last_view = self.local.settings.views.len().saturating_sub(1);
        if self.local.settings.views.is_empty() {
            views = views.push(
                text("Todavía no guardaste ninguna vista")
                    .size(ty::SMALL)
                    .color(color(p.text.tertiary)),
            );
        }
        for (at, view) in self.local.settings.views.iter().enumerate() {
            let change = FilterChange::View(view.name.clone());
            let lit = self.option_lit(&change);
            let apply = menu_row_lit(view.name.clone(), Some(Message::Filter(change)), lit, p);
            let cross = hover_tip(
                icon_flat(Icon::Close, Some(Message::DeleteView(view.name.clone())), p),
                tip_box("Borrar esta vista", p),
                tooltip::Position::Right,
            );
            let up = (at > 0).then(|| Message::MoveView(view.name.clone(), true));
            let down = (at < last_view).then(|| Message::MoveView(view.name.clone(), false));
            let up = hover_tip(
                icon_flat(Icon::ArrowUp, up, p),
                tip_box("Subir", p),
                tooltip::Position::Right,
            );
            let down = hover_tip(
                icon_flat(Icon::ArrowDown, down, p),
                tip_box("Bajar", p),
                tooltip::Position::Right,
            );
            views = views.push(row![apply, up, down, cross].align_y(iced::Alignment::Center));
        }
        let save = menu_row_lit(
            "Guardar la vista actual".into(),
            Some(Message::Ask(Ask::SaveView)),
            self.options_at == Some(Stop::SaveView),
            p,
        );
        let clear = menu_row_lit(
            "Quitar la vista y limpiar los filtros (Ctrl+Shift+X)".into(),
            Some(Message::Filter(FilterChange::Clear)),
            self.option_lit(&FilterChange::Clear),
            p,
        );
        let content = column![
            heading("Agrupar por", p),
            groups,
            heading("Ordenar por", p),
            sort,
            attention,
            heading("Estado", p),
            states,
            row![unread, all].spacing(4),
            heading("Pull request", p),
            pr,
            heading("Filtros", p),
            filters,
            heading("Proyecto", p),
            text_input("Buscar proyecto", &self.project_search)
                .id(iced::widget::Id::new(PROJECT_SEARCH))
                .on_input(Message::ProjectSearch)
                .on_submit(Message::OptionsSubmit)
                .size(ty::SMALL)
                .padding([7, 10])
                .style(move |_, status| controls::input(p, status)),
            container(
                scrollable(projects)
                    .width(OPTIONS_WIDTH - 60.0)
                    .id(iced::widget::Id::new(PROJECT_LIST))
            )
            .max_height(PROJECTS_MAX),
            heading("Agentes", p),
            self.browser_option(),
        ]
        .spacing(8);
        // The views and their actions stay under the scrolled sections, so they never need a
        // scroll of the whole popover; a long list of views scrolls on its own.
        let mut body = column![
            scrollable(content.width(Length::Fill))
                .id(iced::widget::Id::new(OPTIONS_SCROLL))
                .width(Length::Fill)
                .height(Length::Fill),
            heading("Vistas", p),
            container(scrollable(views.width(Length::Fill)).width(Length::Fill))
                .max_height(VIEWS_MAX),
            save,
            clear,
        ]
        .spacing(8)
        .height(Length::Fill);
        if self.options_at.is_some() {
            body = body.push(super::overlays::hint(OPTIONS_KEYS, p));
        }
        let panel = container(body)
            .padding(12)
            .width(OPTIONS_WIDTH)
            .height(Length::Fill)
            .max_height(OPTIONS_MAX)
            .style(move |_| elevated(p));
        // As tall as the window allows, stopping above the status bar.
        let placed = container(opaque(panel))
            .padding(iced::Padding { top: 78.0, left: 52.0, bottom: OPTIONS_BOTTOM, right: 0.0 })
            .width(Length::Fill)
            .height(Length::Fill);
        super::shell::with_backdrop(placed.into(), Message::Options(false))
    }

    /// What a session's right-click menu offers on its card, in order.
    pub(super) fn menu_entries(&self, card: &Card) -> Vec<MenuEntry> {
        let programs = hangar_core::platform::outside_programs(hangar_core::platform::Os::CURRENT);
        let row = |label: &str, message: Option<Message>| {
            MenuEntry::Row(label.into(), message.map(Box::new))
        };
        let mut entries = vec![MenuEntry::Heading("Abrir en")];
        for (index, (label, _, _)) in programs.iter().enumerate() {
            entries.push(row(label, Some(Message::MenuDo(MenuItem::OpenIn(index)))));
        }
        entries.extend([
            MenuEntry::Heading("Copiar"),
            row("Ruta del worktree", Some(Message::MenuDo(MenuItem::CopyPath))),
            row("Nombre de la rama", Some(Message::MenuDo(MenuItem::CopyBranch))),
            MenuEntry::Heading("Marcar como"),
        ]);
        // Pausing sticks; the other states last until the session's next hook.
        for (state, enabled) in crate::dialogs::mark_states(card.state) {
            let label = format!("{} {}", state.dot(), state.label());
            let message = enabled.then(|| Message::MarkState(card.id.clone(), state));
            entries.push(MenuEntry::Row(label, message.map(Box::new)));
        }
        let unread = if card.unread { "leída" } else { "sin leer" };
        entries.extend([
            row(unread, Some(Message::Mark(card.id.clone(), !card.unread))),
            MenuEntry::Heading("Worktree"),
            row("Actualizar desde la rama principal", Some(Message::MenuDo(MenuItem::Update))),
            row("Borrar el worktree…", Some(Message::DeleteAsk(card.id.clone()))),
            MenuEntry::Row(
                format!("Quitar {} de Hangar", card.project),
                card.repo.clone().map(|repo| Box::new(Message::RemoveProject(repo))),
            ),
            row("Renombrar (Ctrl+Shift+R)", Some(Message::RenameStart(card.id.clone()))),
            row("Abrir con otra cuenta…", Some(Message::Ask(Ask::OtherAccount(card.id.clone())))),
            row(
                if card.pinned { "Desfijar" } else { "Fijar arriba" },
                Some(Message::Pin(card.id.clone())),
            ),
        ]);
        let speech = self.speech_record();
        entries.push(MenuEntry::Heading("Voz"));
        let conversing = self.speech.conversing.contains_key(&card.id);
        let talk =
            if conversing { "Terminar la conversación por voz" } else { "Conversar por voz" };
        entries.push(row(talk, Some(Message::Converse(card.id.clone(), !conversing))));
        if speech.enabled {
            let muted = speech.muted.contains(&card.id);
            let label = if muted { "Leer sus turnos en voz alta" } else { "Silenciar su voz" };
            entries.push(row(label, Some(Message::SpeechMute(card.id.clone(), !muted))));
        }
        entries
    }

    /// What the open menu offers: the card's entries and, on a tab, closing it and the ones
    /// around it. Those go last, so Enter on a menu just opened never closes a session.
    fn open_menu_entries(&self, menu: &CardMenu, card: &Card) -> Vec<MenuEntry> {
        let mut entries = self.menu_entries(card);
        if menu.on_tab {
            let order = self.tabs(Some(&card.id));
            let close = Message::TabClose(card.id.clone());
            entries.push(MenuEntry::Heading("Pestaña"));
            entries.push(MenuEntry::Row("Cerrar".into(), Some(Box::new(close))));
            if let Some(index) = order.iter().position(|tab| *tab == card.id) {
                for (label, victims) in crate::dialogs::tab_menu(&order, index) {
                    let close = Box::new(Message::TabCloseMany(victims));
                    entries.push(MenuEntry::Row(label, Some(close)));
                }
            }
        }
        entries
    }

    /// Up, Down, Tab and Enter in a card's menu; `None` leaves the key to the rest.
    pub(super) fn menu_key(&mut self, stroke: Stroke) -> Option<Task<Message>> {
        let menu = self.menu.as_ref()?;
        let card = self.card(&menu.id)?;
        let enabled: Vec<Message> = self
            .open_menu_entries(menu, &card)
            .into_iter()
            .filter_map(|e| match e {
                MenuEntry::Row(_, message) => message.map(|m| *m),
                MenuEntry::Heading(_) => None,
            })
            .collect();
        let last = enabled.len().checked_sub(1)?;
        let at = self.menu_at;
        let back = stroke.key == KeyName::Up || (stroke.key == KeyName::Tab && stroke.shift);
        match stroke.key {
            KeyName::Down | KeyName::Up | KeyName::Tab => {
                self.menu_at = Some(match (at, back) {
                    (None, false) => 0,
                    (None, true) => last,
                    (Some(n), false) => (n + 1).min(last),
                    (Some(n), true) => n.saturating_sub(1),
                });
                Some(Task::none())
            }
            KeyName::Enter => {
                let message = enabled.into_iter().nth(at.unwrap_or(0))?;
                Some(self.update(message))
            }
            _ => None,
        }
    }

    /// The right-click menu of a card or a tab, where the pointer was.
    pub(super) fn menu_view(&self) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let open = self.menu.as_ref()?;
        let card = self.card(&open.id)?;
        let entries = self.open_menu_entries(open, &card);
        let height = entries_height(&entries);
        let mut items = column![].spacing(2);
        let mut row_at = 0;
        for (n, entry) in entries.into_iter().enumerate() {
            items = match entry {
                // A line between groups, as T3's menus separate theirs.
                MenuEntry::Heading(label) if n > 0 => items
                    .push(container(controls::separator(p)).padding([4, 0]))
                    .push(heading(label, p)),
                MenuEntry::Heading(label) => items.push(heading(label, p)),
                MenuEntry::Row(label, message) => {
                    let lit = message.is_some() && self.menu_at == Some(row_at);
                    row_at += usize::from(message.is_some());
                    items.push(menu_row_lit(label, message.map(|m| *m), lit, p))
                }
            };
        }
        // A window shorter than the menu scrolls it, so every entry can be reached.
        let bar = scrollable::Scrollbar::new().width(2).scroller_width(2);
        let items = scrollable(items).direction(scrollable::Direction::Vertical(bar));
        let panel = container(items)
            .padding(MENU_PADDING)
            .width(MENU_WIDTH)
            .max_height(super::window_size().height - 16.0)
            .style(move |_| elevated(p));
        let backdrop = mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill))
            .on_press(Message::Menu(None))
            .on_right_press(Message::Menu(None));
        let at = super::fit_in_window(open.at, MENU_WIDTH, height);
        let menu = pin(opaque(panel)).x(at.x).y(at.y);
        Some(iced::widget::stack![backdrop, menu].into())
    }

    /// The hover card: the live terminal of a running session, or the text card of a sleeping
    /// or ended one, beside the list.
    pub(super) fn peek_card(&self) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let peek = self.peek.as_ref().filter(|peek| peek.open)?;
        // The session on screen opens nothing: it is already there.
        if self.focused() == Some(peek.id.as_str()) {
            return None;
        }
        let card = self.card(&peek.id)?;
        let attached = self.attached.get(&peek.id).filter(|a| !a.asleep && !a.exited);
        let mut body = column![
            text(card.title.clone()).font(UI_STRONG).size(ty::READ),
            text(format!("{} · {}", card.project, card.state_label))
                .size(ty::SMALL)
                .color(color(p.text.secondary)),
        ]
        .spacing(6);
        match attached {
            Some(_) => {
                body = body.push(
                    text("En vivo. Lo que escribas acá le llega a esta sesión; Esc o sacar el puntero cierra.")
                        .size(ty::SMALL)
                        .color(color(p.text.tertiary)),
                );
                let live = container(self.terminal(Surface::Preview, &peek.id))
                    .height(PEEK_TERMINAL)
                    .style(move |_| container::Style {
                        border: Border {
                            color: color(p.border.subtle),
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        ..container::Style::default()
                    });
                body = body.push(live);
            }
            None => {
                let principal = if card.principal { "  ·  rama principal" } else { "" };
                body = body.push(controls::with_icon(
                    Icon::Branch,
                    color(p.text.tertiary),
                    text(format!("{}{principal}", card.branch))
                        .font(ty::UI)
                        .size(ty::SMALL)
                        .color(color(p.text.secondary)),
                ));
                if let Some(age) = &card.age {
                    body = body.push(
                        text(format!("Última actividad: {age}"))
                            .size(ty::SMALL)
                            .color(color(p.text.secondary)),
                    );
                }
                body = body.push(
                    text(card.folder.display().to_string())
                        .font(MONO)
                        .size(ty::MICRO)
                        .color(color(p.text.tertiary)),
                );
            }
        }
        if let Some(estado) = &card.estado {
            body = body.push(controls::with_icon(
                Icon::MapPin,
                color(p.text.tertiary),
                text(estado.clone())
                    .size(ty::SMALL)
                    .line_height(ty::UI_LINE)
                    .color(color(p.text.primary)),
            ));
        }
        if attached.is_none()
            && card.state == State::NeedsYou
            && let Some(lines) = self.attached.get(&peek.id).map(|a| a.screen.last_lines(8))
        {
            body = body.push(heading("Te está preguntando", p)).push(
                text(lines.join("\n")).font(MONO).size(ty::SMALL).color(color(p.text.primary)),
            );
        }
        if attached.is_none()
            && let Some(last) = &card.last
        {
            // Drawn as markdown, like the conversation, under who said it.
            let (who, said) = last.split_once(": ").unwrap_or(("", last.as_str()));
            let blocks = self.local.sessions.get(&peek.id).map(|e| e.last_blocks.as_slice());
            body = body
                .push(heading("Lo último", p))
                .push(text(who.to_string()).size(ty::MICRO).color(color(p.text.tertiary)));
            body = body.push(match blocks {
                Some(blocks) if !blocks.is_empty() => self.blocks_view(&peek.id, blocks),
                _ => text(said.to_string()).size(ty::SMALL).color(color(p.text.secondary)).into(),
            });
        }
        let open = self.open_links(&card);
        let shown = self.peek_links(&card);
        if !shown.is_empty() {
            let mut chips = row![].spacing(4);
            for (n, label) in shown.iter().take(PEEK_CHIPS).enumerate() {
                let chip = super::artifacts::link_chip(&peek.id, label, p);
                // In the keyboard list (`h` opens the card), 1-9 open the first nine.
                chips = chips.push(if n < 9 { numbered(n + 1, chip, p) } else { chip });
            }
            if shown.len() > PEEK_CHIPS {
                let more = Message::Artifact(super::artifacts::Msg::ShowContext(peek.id.clone()));
                chips = chips.push(toggle(
                    format!("+{} más", shown.len() - PEEK_CHIPS),
                    false,
                    more,
                    p,
                ));
            }
            body = body.push(heading("Links", p)).push(chips.wrap().vertical_spacing(4));
        }
        if !open.is_empty() {
            let mut row_ = row![].spacing(4);
            for link in open {
                // A PR or ticket the daemon has a title for shows it.
                row_ = row_.push(
                    match hangar_core::session_links::describe(&link.url, &card.link_info) {
                        Some(label) => super::artifacts::link_chip(&peek.id, &label, p),
                        None => toggle(link.label, false, Message::OpenUrl(link.url), p),
                    },
                );
            }
            body = body.push(heading("Abrir", p)).push(row_);
        }
        let send_label = if peek.sent { "Enviado" } else { "Enviar (Enter)" };
        let reply = row![
            text_input("Responder sin entrar…", &peek.reply)
                .on_input(Message::PeekReply)
                .on_submit(Message::PeekSend)
                .size(ty::BODY)
                .padding([6, 10])
                .style(move |_, status| controls::input(p, status)),
            toggle(send_label.into(), peek.sent, Message::PeekSend, p),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        body = body.push(reply);
        let panel = container(body).padding(14).width(PEEK_WIDTH).style(move |_| elevated(p));
        let card =
            mouse_area(opaque(panel)).on_enter(Message::PeekStay).on_exit(Message::PeekLeave);
        let x = 44.0 + if self.sidebar { self.sidebar_shown() } else { 0.0 } + 8.0;
        // Inside the window: the card is about 560 px tall at most.
        let at = super::fit_in_window(Point::new(x, (peek.y - 40.0).max(40.0)), PEEK_WIDTH, 560.0);
        Some(pin(card).x(at.x).y(at.y).into())
    }
}

/// How many link chips the hover card shows before "+N más".
const PEEK_CHIPS: usize = 8;

impl App {
    /// The hover card's "Links": readable labels, without the PR and the ticket that "Abrir"
    /// already holds.
    pub(super) fn peek_links(&self, card: &Card) -> Vec<hangar_core::session_links::Label> {
        let open = self.open_links(card);
        hangar_core::session_links::preview_titled(&card.links, &card.link_info, 64)
            .into_iter()
            .filter(|l| {
                !open.iter().any(|o| {
                    hangar_core::session_links::parse(&o.url).is_some_and(|o| o.canonical == l.url)
                })
            })
            .collect()
    }

    /// Opens the hover card of the `at`-th card of the list, from the keyboard.
    pub(super) fn peek_by_key(&mut self, id: String, at: usize) {
        self.peek_seq += 1;
        self.peek = Some(super::Peek {
            id,
            y: 120.0 + 60.0 * at as f32,
            open: true,
            reply: String::new(),
            sent: false,
            keys: false,
        });
    }

    /// Opens the `n`-th link of the open hover card (0 is the first).
    pub(super) fn peek_chip(&mut self, n: usize) -> iced::Task<Message> {
        let Some(id) = self.peek.as_ref().filter(|p| p.open).map(|p| p.id.clone()) else {
            return iced::Task::none();
        };
        let Some(card) = self.card(&id) else { return iced::Task::none() };
        match self.peek_links(&card).get(n) {
            Some(label) => self.open_session_link(&id, &label.url.clone()),
            None => iced::Task::none(),
        }
    }
}

/// A chip with the number key that opens it before it.
fn numbered<'a>(n: usize, chip: Element<'a, Message>, p: &'a Palette) -> Element<'a, Message> {
    row![text(n.to_string()).font(ty::UI).size(ty::TINY).color(color(p.text.tertiary)), chip]
        .spacing(3)
        .align_y(iced::Alignment::Center)
        .into()
}

/// A Portless server of the card's worktree: its name, green while it answers; a click opens
/// its route in the browser.
fn server_chip<'a>(name: &str, alive: bool, url: &str, p: &'a Palette) -> Element<'a, Message> {
    let chip = button(
        row![
            text("●").font(SYMBOLS).size(8).color(color(if alive {
                p.state.working
            } else {
                p.text.tertiary
            })),
            text(name.to_string()).font(ty::UI).size(ty::MICRO).color(color(p.text.secondary)),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center),
    )
    .padding([1, 6])
    .on_press(Message::OpenUrl(url.to_string()))
    .style(move |_, status| button::Style {
        background: fill(color(match status {
            button::Status::Hovered => p.bg.hover,
            _ => p.bg.elevated,
        })),
        text_color: color(p.text.secondary),
        border: Border { radius: 3.0.into(), ..Border::default() },
        ..button::Style::default()
    });
    hover_tip(chip, tip_box_owned(server_tip(name, alive, url), p), tooltip::Position::Top).into()
}

/// The server chip's tooltip: whether it answers, its address, and what a click does.
pub(super) fn server_tip(name: &str, alive: bool, url: &str) -> String {
    let answers = if alive { "contesta" } else { "no contesta" };
    format!("{name} {answers}\n{url}\nClic: abrir en el navegador")
}

/// The PR pill's tooltip (N5): number and title, state and checks, the checks that failed,
/// and what a click does.
pub(super) fn pr_tip(pr: &cards::Pr, ci: Option<bool>, title: Option<&str>) -> String {
    let checks = match ci {
        Some(true) => " · CI pasó",
        Some(false) => " · CI falló",
        None => "",
    };
    let mut tip = match title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) => format!("#{} · {title}\nPR {}{checks}", pr.number, pr.label),
        None => format!("PR #{} {}{checks}", pr.number, pr.label),
    };
    if ci == Some(false) && !pr.failed.is_empty() {
        tip.push_str(&format!("\nFalló: {}", pr.failed.join(", ")));
    }
    tip.push_str("\nClic: abrir en el navegador");
    tip
}

fn pr_pill<'a>(
    pr: &cards::Pr,
    ci: Option<bool>,
    title: Option<&str>,
    p: &'a Palette,
) -> Element<'a, Message> {
    let shade = color(match pr.state.as_str() {
        "merged" => p.pr.merged,
        "closed" => p.pr.closed,
        "draft" => p.pr.draft,
        _ => p.pr.open,
    });
    let dot = if pr.state == "draft" { "○" } else { "●" };
    let pill = button(
        row![
            text(dot).font(MONO).size(9).color(shade),
            text(format!("#{}", pr.number)).font(ty::UI).size(ty::SMALL),
            match ci {
                Some(true) => icons::icon(Icon::Check, icons::TINY, color(p.state.working)),
                Some(false) => icons::icon(Icon::Close, icons::TINY, color(p.status.danger)),
                None => text(""),
            },
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center),
    )
    .padding([1, 6])
    .on_press(Message::OpenUrl(pr.url.clone()))
    .style(move |_, status| button::Style {
        background: fill(color(match status {
            button::Status::Hovered => p.bg.hover,
            _ => p.bg.elevated,
        })),
        text_color: color(p.text.primary),
        border: Border { radius: 4.0.into(), ..Border::default() },
        ..button::Style::default()
    });
    let tip = pr_tip(pr, ci, title);
    row![hover_tip(pill, tip_box_owned(tip, p), tooltip::Position::Top)].into()
}

/// A card's title, after a pin when it is pinned to the top.
fn pinned_title<'a>(card: &Card, p: &'a Palette) -> Element<'a, Message> {
    let title = text(card.title.clone()).font(UI_STRONG).size(ty::BODY);
    match card.pinned {
        true => controls::with_icon(Icon::Pin, color(p.accent.default), title),
        false => title.into(),
    }
}

/// How strongly a card is tinted with its state's color: asking most, then working, a done
/// card he has not read faintly, and a read or paused one not at all.
fn card_tint(state: State, unread: bool) -> Option<f32> {
    match state {
        State::NeedsYou => Some(0.10),
        State::Working => Some(0.08),
        State::Done if unread => Some(0.05),
        _ => None,
    }
}

/// How long a session has been working, short: "12 s", "4 min", "1 h 5 min".
fn working_for(ms: u64) -> String {
    let seconds = ms / 1000;
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => format!("{seconds} s"),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_working_timer_reads_short() {
        assert_eq!(working_for(12_000), "12 s");
        assert_eq!(working_for(4 * 60_000 + 5_000), "4 min");
        assert_eq!(working_for(3_600_000), "1 h");
        assert_eq!(working_for(3_900_000), "1 h 5 min");
    }

    #[test]
    fn every_state_reads_apart_by_its_tint() {
        let tints = [
            card_tint(State::NeedsYou, false),
            card_tint(State::Working, false),
            card_tint(State::Done, true),
            card_tint(State::Done, false),
        ];
        assert_eq!(tints, [Some(0.10), Some(0.08), Some(0.05), None]);
    }
}
