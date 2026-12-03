//! The frame of the window: top bar, activity bar, the main area's panes with their tab strip
//! and session header, the terminal surface, the leader's guide and the status bar.

use crate::typography as ty;
use hangar_core::status::State;
use hangar_proto::SessionInfo;
use iced::widget::pane_grid::{self, PaneGrid};
use iced::widget::{
    Space, button, canvas, column, container, mouse_area, opaque, row, rule, stack, text, tooltip,
};
use iced::{Background, Border, Color, Element, Length};

use super::{App, FilterChange, Link, Message, Overlay, UI_STRONG, available, color, state_color};
use crate::cards::{self, Card};
use crate::controls;
use crate::icons::{self, Icon};
use crate::keymap::{Action, Entry, Target};
use crate::terminal_view::{MONO, SYMBOLS, Surface, TerminalView};
use crate::tokens::Theme as Palette;

/// The bell and the lid switch, in the top bar or in the tab strip that carries them.
pub const CHROME_ID: &str = "window-chrome";

/// How long the pointer rests before a tooltip shows, as GTK waits.
const TIP_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// A tooltip that waits [`TIP_DELAY`] before it shows.
pub fn hover_tip<'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl Into<Element<'a, Message>>,
    position: tooltip::Position,
) -> iced::widget::Tooltip<'a, Message> {
    tooltip(content, tip, position).delay(TIP_DELAY)
}

pub fn fill(c: Color) -> Option<Background> {
    Some(Background::Color(c))
}

impl App {
    pub(super) fn view(&self) -> Element<'_, Message> {
        let started = super::frame_log().then(std::time::Instant::now);
        let view = self.view_built();
        if let Some(line) =
            started.and_then(|s| super::slow_frame("view", "the window", s.elapsed()))
        {
            eprintln!("{line}");
        }
        view
    }

    fn view_built(&self) -> Element<'_, Message> {
        let p = &self.palette;
        // The viewer's body marks it again when it draws the page's place.
        self.artifacts.web.begin_frame();
        // Panel mode: the session list alone, at its own width.
        let middle = if self.panel.is_some() {
            row![self.sidebar_view()]
        } else {
            let mut middle = row![];
            if !self.focus_mode {
                middle = middle.push(self.activity_bar());
            }
            if self.sidebar && !self.focus_mode {
                middle = middle.push(self.sidebar_view());
                middle = middle.push(self.sidebar_handle());
            }
            let main = match &self.overlay {
                Overlay::Bandeja { .. } => self.bandeja_view(),
                Overlay::Away { .. } => self.away_view(),
                Overlay::Runs { .. } => self.runs_view(),
                Overlay::Phone => self.phone_view(),
                Overlay::Settings(_) => self.settings_view(),
                _ => self.main_view(),
            };
            middle = middle.push(main);
            if let Some(context) = self.context_view() {
                middle = middle.push(context);
            }
            middle
        };
        let mut body = column![];
        // A pane's tab strip carries the search, the bell and the lid switch when one can.
        if self.chrome_pane().is_none() {
            body = body.push(self.top_bar()).push(rule::horizontal(1).style(|_| subtle_rule(p)));
        }
        let body = body
            .push(middle.height(Length::Fill))
            .push(rule::horizontal(1).style(|_| subtle_rule(p)))
            .push(
                container(iced::widget::responsive(move |size| self.status_bar(size.width)))
                    .height(24),
            );
        let window = container(body).width(Length::Fill).height(Length::Fill).style(move |_| {
            container::Style {
                background: fill(color(p.bg.base)),
                text_color: Some(color(p.text.primary)),
                ..container::Style::default()
            }
        });
        let mut layers: Vec<Element<'_, Message>> = vec![window.into()];
        if self.options {
            layers.push(self.options_view());
        }
        if let Some(card) = self.peek_card() {
            layers.push(card);
        }
        if let Some(menu) = self.menu_view() {
            layers.push(menu);
        }
        if let Some(menu) = self.tab_menu_view() {
            layers.push(menu);
        }
        if let Some(menu) = self.views_menu_view() {
            layers.push(menu);
        }
        if let Some(menu) = self.plus_menu_view() {
            layers.push(menu);
        }
        if let Some(menu) = self.term_menu_view() {
            layers.push(menu);
        }
        if let Some(menu) = self.code_menu_view() {
            layers.push(menu);
        }
        if let Some(menu) = self.link_menu_view() {
            layers.push(menu);
        }
        // Under the boxes, so Ctrl+K, a question or a warning opened over it takes the clicks.
        let viewer_layer = self.artifact_view();
        let holds_viewer = viewer_layer.is_some();
        if let Some(viewer) = viewer_layer {
            layers.push(viewer);
        }
        // While the handle is dragged, the whole window follows the pointer.
        if self.sidebar_drag {
            let follow = iced::widget::mouse_area(
                container(Space::new()).width(Length::Fill).height(Length::Fill),
            )
            .on_move(|at| Message::SidebarMove(at.x))
            .on_release(Message::SidebarDrag(false))
            .interaction(iced::mouse::Interaction::ResizingHorizontally);
            layers.push(follow.into());
        }
        if let Some(bell) = self.bell_view() {
            layers.push(bell);
        }
        match &self.overlay {
            Overlay::Palette { .. } => layers.push(self.palette_view()),
            Overlay::Prompt { .. } => layers.push(self.prompt_view()),
            Overlay::Picker { .. } => layers.push(self.picker_view()),
            Overlay::Worktree(_) => layers.push(self.worktree_view()),
            Overlay::Confirm(_) => layers.push(self.confirm_view()),
            Overlay::OpenWith(_) => layers.push(self.open_with_view()),
            Overlay::Warn(_) => layers.push(self.warn_view()),
            _ => {}
        }
        if let Some(pill) = self.dictation_pill() {
            layers.push(pill);
        }
        if let Some(viewer) = self.chat_viewer_view() {
            layers.push(viewer);
        }
        if let Some(picker) = self.quiet_picker_view() {
            layers.push(picker);
        }
        if let (true, Some(level)) = (self.guide, self.keymap.level()) {
            layers.push(self.guide_view(level));
        }
        // The page is a native window over iced's drawing: any layer but the window and the
        // viewer itself hides it, or the layer would be drawn under it.
        let covering = layers.len() - 1 - usize::from(holds_viewer);
        self.artifacts.web.end_frame(covering > 0);
        // Drawn after every layer, the viewer's tab included, so the page settles last.
        let settle = super::artifacts::web::Settle { web: &self.artifacts.web };
        layers.push(iced::widget::canvas(settle).width(Length::Fill).height(Length::Fill).into());
        layers.push(crate::gpu_errors::guard());
        stack(layers).into()
    }

    /// The window's own row, drawn only while no pane's tab strip can carry its search, bell
    /// and lid switch (see [`App::chrome_pane`]): in panel mode, with no session on screen, or
    /// while the daemon is not there.
    fn top_bar(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let (buttons, extras) = self.window_buttons();
        let crumbs = row![
            buttons,
            text("⋂").font(MONO).size(icons::SIZE).color(color(p.accent.default)),
            text("hangar").font(UI_STRONG).size(ty::BODY),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        if self.panel.is_some() {
            return bar(row![crumbs, Space::new().width(Length::Fill), extras], 36.0, p);
        }
        let search = self.search_box(Some("Buscar sesiones, vistas, worktrees y acciones"));
        bar(
            row![
                crumbs,
                Space::new().width(Length::Fill),
                search,
                Space::new().width(Length::Fill),
                container(extras).id(iced::widget::Id::new(CHROME_ID)),
            ]
            .align_y(iced::Alignment::Center),
            36.0,
            p,
        )
    }

    /// The box that opens Ctrl+K, saying `label` when there is room for it.
    fn search_box(&self, label: Option<&'static str>) -> Element<'_, Message> {
        let p = &self.palette;
        let mut inside = row![icons::icon(Icon::Search, icons::SMALL, color(p.text.tertiary))]
            .spacing(8)
            .align_y(iced::Alignment::Center);
        if let Some(label) = label {
            inside = inside.push(text(label).size(ty::SMALL).color(color(p.text.tertiary)));
        }
        inside =
            inside.push(text("Ctrl+K").font(ty::UI).size(ty::MICRO).color(color(p.text.tertiary)));
        let search = button(container(inside).center_y(Length::Fill))
            .padding([0, 10])
            .height(controls::SMALL)
            .on_press(Message::Run(crate::keymap::Action::Palette))
            .style(move |_, status| {
                let hovered = matches!(status, button::Status::Hovered);
                let mut s = controls::input(p, iced::widget::text_input::Status::Active);
                if hovered {
                    s.border.color = color(p.border.strong);
                }
                button::Style {
                    background: Some(s.background),
                    text_color: color(p.text.primary),
                    border: s.border,
                    ..button::Style::default()
                }
            });
        hover_tip(
            search,
            tip_box("Buscar sesiones, vistas, worktrees y acciones (Ctrl+K)", p),
            tooltip::Position::Bottom,
        )
        .into()
    }

    /// The pane whose tab strip carries the window's search, bell and lid switch, title-bar
    /// style: the one at the top right, while it shows a session. `None` keeps the top bar.
    pub(super) fn chrome_pane(&self) -> Option<pane_grid::Pane> {
        if self.panel.is_some()
            || matches!(
                self.overlay,
                Overlay::Bandeja { .. }
                    | Overlay::Away { .. }
                    | Overlay::Runs { .. }
                    | Overlay::Phone
                    | Overlay::Settings(_)
            )
        {
            return None;
        }
        if self.attached.is_empty() && !matches!(self.link, Link::Up) {
            return None;
        }
        // Any size works: the regions only say which pane touches the top edge furthest right.
        let regions = self.panes.layout().pane_regions(4.0, 0.0, iced::Size::new(1000.0, 1000.0));
        let (pane, _) = regions
            .iter()
            .filter(|(_, region)| region.y < 1.0)
            .max_by(|a, b| (a.1.x + a.1.width).total_cmp(&(b.1.x + b.1.width)))?;
        let id = self.panes.get(*pane)?.session.as_deref()?;
        self.session(id).map(|_| *pane)
    }

    fn activity_bar(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let icon = |glyph: Icon, tip: String, active: bool, action: Option<Action>| {
            let shade = if active { p.accent.default } else { p.text.secondary };
            let edge = if active { color(p.accent.default) } else { Color::TRANSPARENT };
            let size = self.tokens.size("icon_activitybar", 20.0);
            let glyph = container(icons::icon(glyph, size, color(shade)))
                .center_x(Length::Fill)
                .center_y(40);
            let item = row![
                container(Space::new()).width(2).height(40).style(move |_| container::Style {
                    background: fill(edge),
                    ..container::Style::default()
                }),
                glyph
            ];
            let item: Element<'_, Message> = match action {
                Some(action) => mouse_area(item).on_press(Message::Run(action)).into(),
                None => item.into(),
            };
            Element::from(hover_tip(item, tip_box_owned(tip, p), tooltip::Position::Right))
        };
        let chat = self.focused().is_some_and(|id| self.chat_on(id));
        let code = self.focused().is_some_and(|id| self.ides.on(id));
        let tip = |what: &str| what.to_string();
        let mut window = column![];
        // With no top bar, the list's two buttons open the column.
        if self.chrome_pane().is_some() {
            let list = match self.sidebar {
                true => "Ocultar el panel de sesiones (Ctrl+B)",
                false => "Mostrar el panel de sesiones (Ctrl+B)",
            };
            window = window
                .push(icon(Icon::Menu, list.into(), false, Some(Action::ToggleSidebar)))
                .push(icon(
                    Icon::PanelLeftClose,
                    "Modo panel: solo la lista, para vivir al lado del editor (Ctrl+Shift+M)"
                        .into(),
                    false,
                    Some(Action::PanelMode),
                ))
                .push(rule::horizontal(1).style(|_| subtle_rule(p)));
        }
        let column = column![
            window,
            icon(
                Icon::Terminal,
                "Terminal (Ctrl+1)".into(),
                !chat && !code,
                Some(Action::ModeTerminal)
            ),
            icon(
                Icon::Message,
                "Conversación (Ctrl+2)".into(),
                chat && !code,
                Some(Action::ModeChat)
            ),
            rule::horizontal(1).style(|_| subtle_rule(p)),
            icon(
                Icon::FolderTree,
                tip("Código: el árbol de archivos (Ctrl+3 o Ctrl+Shift+B)"),
                code,
                Some(Action::ModeCode)
            ),
            icon(
                Icon::Diff,
                tip("Cambios: lo que todavía no está commiteado (Ctrl+Shift+D)"),
                false,
                Some(Action::Changes)
            ),
            icon(
                Icon::History,
                tip("Commits: el historial de esta rama (Ctrl+Shift+L)"),
                false,
                Some(Action::Commits)
            ),
            icon(
                Icon::Branch,
                tip("Rama: todo lo que cambia, como en un pull request (Ctrl+Shift+K)"),
                false,
                Some(Action::Branch)
            ),
            icon(
                Icon::Search,
                tip("Buscar en todos los archivos (Ctrl+Shift+F)"),
                false,
                Some(Action::SearchFiles)
            ),
            icon(
                Icon::FileText,
                tip(
                    "Artifacts: los artifacts y documentos Markdown y HTML de la sesión (Ctrl+. a)"
                ),
                self.focused().is_some_and(|id| self.view_of(id) == super::panes::View::Artifacts),
                Some(Action::Artifacts)
            ),
            Space::new().height(Length::Fill),
            icon(
                Icon::Sliders,
                tip("Ajustes: tema, fuente, agentes y carpetas (Ctrl+,)"),
                matches!(self.overlay, Overlay::Settings(_)),
                Some(Action::Settings)
            ),
        ]
        .width(self.tokens.size("activitybar", 44.0));
        container(column)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: fill(color(p.bg.panel)),
                ..container::Style::default()
            })
            .into()
    }

    fn main_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let content: Element<'_, Message> = match &self.link {
            Link::Connecting if self.attached.is_empty() => {
                centered(text("Conectando con hangard…").color(color(p.text.secondary)))
            }
            Link::Down { attempts, reason } if self.attached.is_empty() => centered(
                column![
                    text("hangard no está corriendo").font(UI_STRONG).size(ty::HEADING),
                    text("Inicialo con `hangard` (o `hangard --profile <carpeta>`) y esta ventana se conecta sola.")
                        .size(ty::BODY)
                        .color(color(p.text.secondary)),
                    text(format!("Intento {attempts}: {reason}")).font(ty::UI).size(ty::SMALL).color(color(p.text.tertiary)),
                    text(format!("Lo busco en {}", self.endpoint)).font(ty::UI).size(ty::SMALL).color(color(p.text.tertiary)),
                    text(match &self.profile {
                        Some(dir) => format!("Perfil: {}", dir.display()),
                        None => "Sin perfil: las carpetas reales de Hangar (--profile o HANGAR_PROFILE eligen otro)".into(),
                    })
                    .size(ty::SMALL)
                    .color(color(p.text.tertiary)),
                    retry_button(p),
                ]
                .spacing(10)
                .align_x(iced::Alignment::Center),
            ),
            _ => self.panes_view(),
        };
        let mut main = column![];
        if let Link::Down { attempts, .. } = &self.link
            && !self.attached.is_empty()
        {
            main = main.push(offline_bar(*attempts, p));
        }
        container(main.push(content)).width(Length::Fill).height(Length::Fill).into()
    }

    fn panes_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let several = self.panes.len() > 1;
        let grid = PaneGrid::new(&self.panes, move |pane, slot, _maximized| {
            let session = slot.session.as_deref().and_then(|id| self.session(id));
            let needs =
                session.is_some_and(|s| State::from_slug(&s.state) == Some(State::NeedsYou));
            let focused = pane == self.focus;
            let body: Element<'_, Message> = match session {
                // Laid out for the pane's own width, not the window's.
                Some(session) => {
                    let id = session.id.clone();
                    iced::widget::responsive(move |size| self.pane_content(pane, &id, size.width))
                        .into()
                }
                // Names only what is drawn: keys, or the list while it shows.
                None => {
                    let words = text(empty_pane_text(
                        self.snapshot.sessions.is_empty(),
                        self.sidebar && !self.focus_mode,
                    ))
                    .color(color(p.text.secondary));
                    let close = several.then(|| {
                        container(flat_button(
                            "Cerrar este panel",
                            Some(Message::Views(super::panes::Msg::ClosePane(pane))),
                            p,
                        ))
                        .id(super::panes::close_pane_id(pane))
                    });
                    centered(
                        column![words].push(close).spacing(12).align_x(iced::Alignment::Center),
                    )
                }
            };
            // A focused pane gets the accent edge; one whose session asks for you, amber.
            let edge = match (several && focused, needs && several) {
                (_, true) => Some(color(p.state.needs)),
                (true, false) => Some(color(p.accent.default)),
                _ => None,
            };
            let framed =
                container(body).width(Length::Fill).height(Length::Fill).style(move |_| {
                    container::Style {
                        border: Border {
                            color: edge.unwrap_or(Color::TRANSPARENT),
                            width: if edge.is_some() { 1.0 } else { 0.0 },
                            radius: 0.0.into(),
                        },
                        ..container::Style::default()
                    }
                });
            pane_grid::Content::new(framed)
        })
        .spacing(4)
        .on_click(Message::PaneClicked)
        .on_resize(6, Message::PaneResized);
        grid.into()
    }

    /// One pane: its tab strip, the session's header and the view the pane shows, with the
    /// drop zones over it while a tab is dragged.
    fn pane_content(&self, pane: pane_grid::Pane, id: &str, width: f32) -> Element<'_, Message> {
        let p = &self.palette;
        let Some(session) = self.session(id) else { return Space::new().into() };
        let card =
            self.card(&session.id).unwrap_or_else(|| cards::card(session, &self.local, None));
        let viewer = self.artifacts.shown && self.viewer_pane() == Some(pane);
        let shown = self.pane_view(pane).map(|(_, v)| v);
        let artifact = viewer.then(|| self.artifact_body()).flatten();
        let browser = self.browser_on(&session.id);
        let view = shown.unwrap_or(super::panes::View::Terminal);
        // The conversation's chips and buttons join the header while it is what the pane shows.
        let chat = match artifact.is_none() && !browser && view == super::panes::View::Chat {
            true => self.chat_bar(&session.id, width),
            false => None,
        };
        let header: Element<'_, Message> = match self.focus_mode {
            true => self.focus_bar(&session.id, chat),
            false => column![
                self.pane_header(&card, session, pane, width, chat),
                rule::horizontal(1).style(|_| subtle_rule(p)),
            ]
            .into(),
        };
        let body: Element<'_, Message> = if let Some(body) = artifact {
            container(body).padding([10, 16]).height(Length::Fill).into()
        } else if browser {
            self.browser_view(&session.id)
        } else {
            match view {
                super::panes::View::Terminal => self.terminal(Surface::Pane(pane), &session.id),
                super::panes::View::Chat => self.chat_view(&session.id),
                super::panes::View::Artifacts => self.documents_page(&session.id),
                view => match (pane == self.focus, view.page()) {
                    (false, Some(page)) => self.code_page(&session.id, page),
                    _ => self.code_view(&session.id),
                },
            }
        };
        // Always the same two layers, so a drag showing the zones keeps the terminal's state.
        let zones = self.drop_zones(pane).unwrap_or_else(|| Space::new().into());
        let body: Element<'_, Message> = stack![body, zones].into();
        column![self.tab_strip(session, pane, width), header, body].into()
    }

    /// Focus mode's only row under the tabs: the conversation's chips and buttons when it shows
    /// one, and the way out of focus mode, which stays on screen.
    fn focus_bar<'a>(
        &'a self,
        id: &str,
        chat: Option<super::chat::ChatBar<'a>>,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let leave = hover_tip(
            controls::labelled(
                controls::with_icon(
                    Icon::Minimize,
                    color(p.text.secondary),
                    text("Salir del enfoque").size(ty::BODY),
                ),
                controls::Kind::Ghost,
                controls::SMALL,
                Some(Message::Run(Action::FocusMode)),
                p,
            ),
            tip_box("Volver a mostrar la lista y el encabezado (Ctrl+Shift+Z)", p),
            tooltip::Position::Bottom,
        );
        let mut line = row![].spacing(8).align_y(iced::Alignment::Center);
        line = match chat {
            Some(chat) => line
                .push(container(chat.chips).width(Length::Fill).clip(true))
                .push(chat.nav)
                .push(chat.folds),
            None => line.push(Space::new().width(Length::Fill)),
        };
        container(line.push(leave))
            .id(iced::widget::Id::from(format!("focus-bar-{id}")))
            .width(Length::Fill)
            .padding([0, 8])
            .into()
    }

    /// The terminals of this worktree as tabs, the views of the one on screen beside its own
    /// tab, and "+" for another one. A strip wider than the pane scrolls sideways.
    fn tab_strip(
        &self,
        session: &SessionInfo,
        pane: pane_grid::Pane,
        width: f32,
    ) -> Element<'_, Message> {
        let p = &self.palette;
        let mut tabs = row![].spacing(2).align_y(iced::Alignment::End);
        let viewer_here = self.viewer_pane() == Some(pane);
        let viewer_shown = viewer_here && self.artifacts.shown;
        for id in self.tabs(Some(&session.id)) {
            let Some(card) = self.card(&id) else { continue };
            let active = id == session.id && !viewer_shown;
            let ringing = self.ringing(&id);
            let label = row![
                text(card.glyph).font(SYMBOLS).size(10).color(state_color(p, card.state)),
                text(card.title.clone()).size(ty::SMALL).wrapping(text::Wrapping::None),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center);
            // Asks first, as the card's "×" does: the first click says "¿cerrar?".
            let closing = self.closing.as_deref() == Some(id.as_str());
            let shown: Element<'_, Message> = match closing {
                true => text("¿cerrar?").size(ty::MICRO).color(color(p.status.danger)).into(),
                false => icons::icon(Icon::Close, icons::TINY, color(p.text.tertiary)).into(),
            };
            let close = button(shown)
                .padding([2, 2])
                .on_press(Message::CloseAsk(id.clone()))
                .style(move |_, status| button::Style {
                    border: Border { radius: 4.0.into(), ..Border::default() },
                    ..controls::ghost(p, status)
                });
            let close = container(close).id(iced::widget::Id::from(format!("tab-close-{id}")));
            let label =
                label.push(hover_tip(close, tip_box("Cerrar", p), tooltip::Position::Bottom));
            let pick = match viewer_shown {
                true => Message::Artifact(super::artifacts::Msg::Leave(id.clone())),
                false => Message::Views(super::panes::Msg::Session(pane, id.clone())),
            };
            let look = move |status: button::Status| button::Style {
                background: fill(color(match (active, status) {
                    _ if ringing => p.bg.attention,
                    (true, _) => p.bg.base,
                    (false, button::Status::Hovered) => p.bg.hover,
                    _ => p.bg.panel,
                })),
                text_color: color(if active { p.text.primary } else { p.text.secondary }),
                border: Border {
                    color: color(if active { p.accent.default } else { p.border.subtle }),
                    width: if active { 1.0 } else { 0.0 },
                    radius: 4.0.into(),
                },
                ..button::Style::default()
            };
            // The tab on screen is the only place that names the session, so it renames on a
            // double click, which a button would swallow.
            let (tab, tip): (Element<'_, Message>, String) = match active {
                true => {
                    let shown = look(button::Status::Active);
                    let tab = container(label).padding([4, 10]).style(move |_| container::Style {
                        background: shown.background,
                        text_color: Some(shown.text_color),
                        border: shown.border,
                        ..container::Style::default()
                    });
                    let tab = iced::widget::mouse_area(tab)
                        .on_press(pick)
                        .on_double_click(Message::RenameStart(id.clone()))
                        .interaction(iced::mouse::Interaction::Pointer);
                    let tip = format!(
                        "{}
{} · {}
Doble clic para renombrar (Ctrl+Shift+R)",
                        card.title,
                        card.branch,
                        card.folder.display()
                    );
                    (tab.into(), tip)
                }
                false => {
                    let tab = button(label).padding([4, 10]).on_press(pick);
                    let tip = format!("{} · {}", card.title, card.folder.display());
                    (tab.style(move |_, status| look(status)).into(), tip)
                }
            };
            let tab = iced::widget::mouse_area(tab)
                .on_right_press(Message::TabMenu(Some(id.clone())))
                .on_middle_press(Message::CloseAsk(id.clone()));
            tabs = tabs.push(hover_tip(tab, tip_box_owned(tip, p), tooltip::Position::Bottom));
            if id == session.id && !viewer_shown {
                for view in self.view_tab_row(pane, &id, width) {
                    tabs = tabs.push(view);
                }
            }
        }
        if viewer_here && let Some(tab) = self.artifact_tab(pane) {
            tabs = tabs.push(tab);
        }
        let place = (session.folder.clone(), pane);
        let plus = icon_flat(Icon::Plus, Some(Message::PlusMenu(Some(place))), p);
        let plus = container(plus).id(iced::widget::Id::new("tab-plus"));
        tabs = tabs.push(hover_tip(
            plus,
            tip_box("Otra terminal en este worktree", p),
            tooltip::Position::Bottom,
        ));
        let tabs = iced::widget::scrollable(tabs)
            .direction(iced::widget::scrollable::Direction::Horizontal(
                iced::widget::scrollable::Scrollbar::new().width(2).scroller_width(2),
            ))
            .width(Length::Fill);
        let mut strip = row![].spacing(8).align_y(iced::Alignment::Center);
        // Title-bar style: the top right pane's strip carries what the window's own row held.
        if self.chrome_pane() == Some(pane) {
            let (buttons, extras) = self.window_buttons();
            // The activity bar holds the list's buttons, and focus mode hides it.
            if self.focus_mode {
                strip = strip.push(buttons);
            }
            let compact = width < super::panes::COMPACT_WIDTH;
            strip = strip
                .push(tabs)
                .push(self.search_box((!compact).then_some("Buscar")))
                .push(container(extras).id(iced::widget::Id::new(CHROME_ID)));
        } else {
            strip = strip.push(tabs);
        }
        container(strip)
            .id(iced::widget::Id::from(format!("tab-strip-{}", session.id)))
            .padding([3, 8])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: fill(color(p.bg.panel)),
                ..container::Style::default()
            })
            .into()
    }

    /// The session's header, laid out for the pane's width. The title is not repeated: the
    /// session's tab names it. Below [`super::panes::MEDIUM_WIDTH`] the folder goes, below
    /// [`super::panes::COMPACT_WIDTH`] the branch goes too and the buttons fold into "⋯", which
    /// opens them on a second row. In the conversation (`chat`) its chips and buttons join this
    /// row, and the session's buttons fold into "⋯" below [`super::panes::FULL_HEADER_WIDTH`].
    fn pane_header<'a>(
        &'a self,
        card: &Card,
        session: &SessionInfo,
        pane: pane_grid::Pane,
        width: f32,
        chat: Option<super::chat::ChatBar<'a>>,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let narrow = width < super::panes::COMPACT_WIDTH;
        let medium = width < super::panes::MEDIUM_WIDTH;
        let folder = card.folder.clone();
        let programs = hangar_core::platform::outside_programs(hangar_core::platform::Os::CURRENT);
        let open = |index: usize, glyph: Icon, tip: &'static str| -> Element<'a, Message> {
            let (_, program, args) = programs[index];
            let folder = folder.clone();
            let message = Message::External(program, args, folder);
            hover_tip(
                icon_flat(glyph, Some(message), p),
                tip_box(tip, p),
                tooltip::Position::Bottom,
            )
            .into()
        };
        let code = |glyph: Icon, action: Action, tip: &'static str| -> Element<'a, Message> {
            hover_tip(
                icon_flat(glyph, Some(Message::Run(action)), p),
                tip_box(tip, p),
                tooltip::Position::Bottom,
            )
            .into()
        };
        // The conversation and the code view want the room: one short row, with the branch
        // and the folder moved into the project's tooltip.
        let compact = self.mode_of(&session.id) != super::modes::Mode::Terminal || medium;
        let folder_text = session.folder.display().to_string();
        let mut header = row![].spacing(8).align_y(iced::Alignment::Center);
        // The code view's way back names where it goes.
        if self.ides.on(&session.id) {
            let to = self.back_target();
            header = header.push(hover_tip(
                icon_flat(Icon::ArrowLeft, Some(Message::Run(Action::ModeBack)), p),
                tip_box_owned(format!("Volver a {} (Ctrl+`)", to.named()), p),
                tooltip::Position::Bottom,
            ));
        }
        // The state and "project /", a prefix to the title in the tab above.
        let mut place =
            row![text(card.glyph).font(SYMBOLS).size(13).color(state_color(p, card.state))]
                .spacing(8)
                .align_y(iced::Alignment::Center);
        if !card.project.is_empty() {
            place = place.push(
                text(format!("{} /", card.project))
                    .size(ty::SMALL)
                    .color(color(p.text.tertiary))
                    .wrapping(text::Wrapping::None),
            );
        }
        let place_tip = match compact {
            true => format!("{}\n{}\n{folder_text}", card.title, card.branch),
            false => card.title.clone(),
        };
        header =
            header.push(hover_tip(place, tip_box_owned(place_tip, p), tooltip::Position::Bottom));
        let folds = match chat {
            Some(chat) => {
                header = header
                    .push(container(chat.chips).width(Length::Fill).clip(true))
                    .push(chat.nav);
                Some(chat.folds)
            }
            None if compact => {
                header = header.push(Space::new().width(Length::Fill));
                None
            }
            None => {
                let path = text(folder_text.clone())
                    .font(MONO)
                    .size(ty::SMALL)
                    .color(color(p.text.tertiary))
                    .wrapping(text::Wrapping::None);
                header = header
                    .push(controls::with_icon(
                        Icon::Branch,
                        color(p.text.tertiary),
                        text(card.branch.clone())
                            .font(ty::UI)
                            .size(ty::SMALL)
                            .color(color(p.text.secondary))
                            .wrapping(text::Wrapping::None),
                    ))
                    // A narrow pane cuts the folder rather than growing the header; the whole
                    // path is in its tooltip.
                    .push(
                        container(hover_tip(
                            path,
                            tip_box_owned(folder_text, p),
                            tooltip::Position::Bottom,
                        ))
                        .width(Length::Fill)
                        .clip(true),
                    );
                None
            }
        };
        // Folded: below the compact width everything, in the conversation below the full
        // width everything but the Chat | Terminal switch.
        let fold = narrow || (folds.is_some() && width < super::panes::FULL_HEADER_WIDTH);
        let switch_inline = !narrow;
        let mut buttons = row![
            self.layout_buttons(pane),
            code(Icon::FolderTree, Action::Tree, "Ver el árbol de archivos (Ctrl+Shift+B)"),
            open(0, Icon::Code, "Abrir esta sesión en VS Code (Ctrl+Shift+E)"),
            open(1, Icon::FolderOpen, "Abrir la carpeta de esta sesión"),
        ]
        .spacing(2)
        .align_y(iced::Alignment::Center);
        if !(fold && switch_inline) {
            buttons = buttons.push(self.mode_switch(&session.id));
        }
        let mut buttons = buttons
            .push(code(
                Icon::Diff,
                Action::Changes,
                "Cambios: lo que todavía no está commiteado (Ctrl+Shift+D)",
            ))
            .push(code(
                Icon::History,
                Action::Commits,
                "Commits: el historial de esta rama (Ctrl+Shift+L)",
            ))
            .push(code(
                Icon::Branch,
                Action::Branch,
                "Rama: todo lo que cambia, como en un pull request (Ctrl+Shift+K)",
            ))
            .push(code(
                Icon::Search,
                Action::SearchFiles,
                "Buscar en todos los archivos (Ctrl+. b)",
            ))
            .push(code(
                Icon::FileText,
                Action::Artifacts,
                "Artifacts: los artifacts y documentos de esta sesión, formateados (Ctrl+. a)",
            ))
            .push(hover_tip(
                container(icon_flat(
                    Icon::Globe,
                    Some(Message::Browser(super::browser_view::Msg::Toggle(session.id.clone()))),
                    p,
                ))
                .id(iced::widget::Id::from(format!("browser-toggle-{}", session.id))),
                tip_box("Navegador: ver en vivo el navegador que maneja esta sesión (Ctrl+. v)", p),
                tooltip::Position::Bottom,
            ))
            .push(code(
                Icon::Focus,
                Action::FocusMode,
                "Modo enfoque: solo esta sesión (Ctrl+Shift+Z)",
            ));
        if let Some(folds) = folds {
            buttons = buttons.push(folds);
        }
        let more_open = fold && self.layout.more == Some(pane);
        let (header, folded) = match fold {
            false => (header.push(buttons), None),
            true => {
                if switch_inline {
                    header = header.push(self.mode_switch(&session.id));
                }
                (
                    header.push(hover_tip(
                        icon_flat(
                            Icon::More,
                            Some(Message::Views(super::panes::Msg::More(pane))),
                            p,
                        ),
                        tip_box("Los botones de la sesión", p),
                        tooltip::Position::Bottom,
                    )),
                    more_open.then_some(buttons),
                )
            }
        };
        // Outside the folded buttons, so any pane can send its tab beside it.
        let header = header.push(self.beside_button(pane));
        // Outside the folded buttons, so a narrow pane can still be closed.
        let header = match self.close_pane_button(pane) {
            Some(close) => header.push(close),
            None => header,
        };
        let ringing = self.ringing(&session.id);
        let bar = container(header)
            .id(iced::widget::Id::from(format!("pane-header-{}", session.id)))
            .padding([0, 14])
            .width(Length::Fill)
            .center_y(if compact { 30 } else { 34 })
            .style(move |_| container::Style {
                background: fill(color(if ringing { p.bg.attention } else { p.bg.panel })),
                ..container::Style::default()
            });
        match folded {
            None => bar.into(),
            Some(buttons) => column![
                bar,
                container(iced::widget::scrollable(buttons).direction(
                    iced::widget::scrollable::Direction::Horizontal(
                        iced::widget::scrollable::Scrollbar::new().width(2).scroller_width(2),
                    ),
                ))
                .padding([2, 14])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: fill(color(p.bg.panel)),
                    ..container::Style::default()
                })
            ]
            .into(),
        }
    }

    pub(super) fn terminal(&self, surface: Surface, id: &str) -> Element<'_, Message> {
        let p = &self.palette;
        let Some(attached) = self.attached.get(id) else {
            return centered(text("Conectando con la sesión…").color(color(p.text.secondary)));
        };
        // A preview (hover card, Ctrl+K) of a screen hangard has not sent yet says so instead
        // of standing black; a pane keeps its terminal, where typing already goes.
        if surface == Surface::Preview && attached.screen.untouched() {
            return centered(text("Conectando con la sesión…").color(color(p.text.secondary)));
        }
        let view = TerminalView {
            pane: surface,
            view: &attached.view,
            cache: match surface {
                Surface::Pane(_) => &attached.cache,
                Surface::Preview => &attached.preview_cache,
            },
            metrics: self.metrics,
            palette: p.terminal,
            focused: self.window_focused
                && match surface {
                    Surface::Pane(pane) => pane == self.focus,
                    Surface::Preview => self.peek.as_ref().is_some_and(|peek| peek.keys),
                },
            fit: surface == Surface::Preview,
            marks: self.term_marks(surface, id),
        };
        let pane = surface;
        // The terminal with the keyboard asks for the input method at its cursor (bug 23).
        let ime_at = attached.view.cursor.filter(|_| view.focused).map(|c| {
            let m = &self.metrics;
            iced::Rectangle::new(
                iced::Point::new(
                    m.pad_x + c.col as f32 * m.cell_w,
                    m.pad_y + c.line as f32 * m.cell_h,
                ),
                iced::Size::new(c.width.max(1) as f32 * m.cell_w, m.cell_h),
            )
        });
        let canvas: Element<'_, Message> =
            canvas(view).width(Length::Fill).height(Length::Fill).into();
        let typed = id.to_string();
        // One shape whatever is drawn over the grid: a tree that changed shape would drop the
        // canvas's state (the button held, Ctrl, the grid size) in the middle of a gesture.
        let surface = crate::app::terminal::ime::Ime::new(canvas, ime_at, move |text| {
            Message::ImeCommit(typed.clone(), text)
        });
        let mut layers = iced::widget::Stack::new().push(surface);
        if let Some(tip) = self.link_tip(pane, id) {
            layers = layers.push(tip);
        }
        if let Some(bar) = self.find_bar(id) {
            layers = layers.push(bar);
        }
        let note = if !self.up() {
            Some("Sin conexión: esta terminal muestra su última pantalla y no recibe teclas.")
        } else if attached.asleep {
            Some("Sesión dormida. Enter, o un clic en su tarjeta, retoma la conversación.")
        } else if attached.exited {
            Some("El programa de esta sesión terminó.")
        } else {
            None
        };
        // Scrolled up into the history: how far, and that typing brings it back.
        // The find bar takes that corner and its counter says where the view is.
        let finding = self.find.as_ref().is_some_and(|f| f.session == id);
        let offset = if finding { 0 } else { attached.screen.display_offset() };
        if offset > 0 {
            let mark = container(
                text(format!("↑ {offset} líneas arriba · Shift+PageDown o escribir vuelve"))
                    .size(ty::MICRO)
                    .color(color(p.text.secondary)),
            )
            .padding([3, 10])
            .style(move |_| container::Style {
                background: fill(color(p.bg.elevated)),
                border: Border { color: color(p.border.default), width: 1.0, radius: 10.0.into() },
                ..container::Style::default()
            });
            layers = layers.push(container(mark).align_right(Length::Fill).padding(8));
        }
        let Some(note) = note else { return layers.into() };
        let dim = !self.up();
        let scrim =
            container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| {
                container::Style {
                    background: dim.then(|| Background::Color(color(p.bg.scrim))),
                    ..container::Style::default()
                }
            });
        let label = container(text(note).size(ty::BODY).color(color(p.text.secondary)))
            .padding([8, 14])
            .style(move |_| container::Style {
                background: fill(color(p.bg.elevated)),
                border: Border { color: color(p.border.default), width: 1.0, radius: 8.0.into() },
                ..container::Style::default()
            });
        layers.push(scrim).push(container(label).center(Length::Fill)).into()
    }

    /// The tooltip of the link under the pointer, under its first row, once the pointer has
    /// rested on it.
    fn link_tip(&self, surface: Surface, id: &str) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let hover = self.hover_link.as_ref().filter(|h| {
            h.tip && h.session == id && h.surface == surface && surface != Surface::Preview
        })?;
        let first = hover.segments.first()?;
        let m = self.metrics;
        let x = m.pad_x + first.start as f32 * m.cell_w;
        let y = m.pad_y + (first.line + 1) as f32 * m.cell_h + 4.0;
        let words = crate::app::terminal::links::describe(&hover.target);
        let tip = container(text(words).size(ty::SMALL).color(color(p.text.primary)))
            .padding([4, 8])
            .max_width(640)
            .style(move |_| container::Style {
                background: fill(color(p.bg.elevated)),
                border: Border { color: color(p.border.default), width: 1.0, radius: 5.0.into() },
                ..container::Style::default()
            });
        Some(iced::widget::pin(tip).x(x).y(y).into())
    }

    /// The find bar at the top right of a terminal: the query, the counter, case and regular
    /// expression, up, down and close.
    fn find_bar(&self, id: &str) -> Option<Element<'_, Message>> {
        use crate::app::terminal::window::FindDo;
        let p = &self.palette;
        let find = self.find.as_ref().filter(|f| f.session == id)?;
        let shown = if find.query.is_empty() {
            text("Buscar en la terminal").color(color(p.text.tertiary))
        } else {
            text(find.query.clone()).color(color(p.text.primary))
        };
        let caret = text(if find.keys { "▏" } else { "" }).color(color(p.accent.default));
        let toggle = |label: &'static str, on: bool, what: FindDo, tip: &'static str| {
            let b =
                button(container(text(label).font(MONO).size(ty::SMALL)).center(controls::SMALL))
                    .padding(0)
                    .width(controls::SMALL)
                    .height(controls::SMALL)
                    .on_press(Message::FindDo(what))
                    .style(move |_, status| controls::ghost_on(p, on, status));
            hover_tip(b, tip_box(tip, p), tooltip::Position::Bottom)
        };
        let step = |glyph: Icon, what: FindDo, tip: &'static str| {
            hover_tip(
                icon_flat(glyph, Some(Message::FindDo(what)), p),
                tip_box(tip, p),
                tooltip::Position::Bottom,
            )
        };
        let field = iced::widget::mouse_area(
            container(
                row![shown.size(ty::BODY).font(MONO), caret.size(ty::BODY)]
                    .align_y(iced::Alignment::Center),
            )
            .width(220)
            .height(controls::SMALL)
            .center_y(controls::SMALL)
            .padding([0, 8])
            .style(move |_| {
                let status = match find.keys {
                    true => iced::widget::text_input::Status::Focused { is_hovered: false },
                    false => iced::widget::text_input::Status::Active,
                };
                let s = controls::input(p, status);
                container::Style {
                    background: Some(s.background),
                    border: s.border,
                    ..container::Style::default()
                }
            }),
        )
        .on_press(Message::FindDo(FindDo::Focus));
        let counter = text(find.counter()).size(ty::SMALL).color(color(if find.error.is_some() {
            p.status.danger
        } else {
            p.text.secondary
        }));
        let bar = row![
            field,
            counter,
            toggle("Aa", find.case, FindDo::Case, "Distinguir mayúsculas"),
            toggle(".*", find.regex, FindDo::Regex, "Expresión regular"),
            step(Icon::ArrowUp, FindDo::Step(true), "Anterior (Enter)"),
            step(Icon::ArrowDown, FindDo::Step(false), "Siguiente (Shift+Enter)"),
            step(Icon::Close, FindDo::Close, "Cerrar (Esc)"),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center);
        let panel = container(bar).padding([6, 8]).style(move |_| controls::panel(p));
        Some(container(opaque(panel)).align_right(Length::Fill).padding([8, 18]).into())
    }

    /// The which-key guide: the keys of the chord's current level, at the bottom of the window.
    fn guide_view(&self, level: &'static [Entry]) -> Element<'_, Message> {
        let p = &self.palette;
        let mut grid = row![].spacing(28);
        for chunk in level.chunks(7) {
            let mut col = column![].spacing(4);
            for entry in chunk {
                let (label, live) = match entry.target {
                    Target::Action(action) => (entry.label.to_string(), available(action)),
                    Target::Group(_) => (format!("+{}", entry.label), true),
                };
                let shade = if live { p.text.primary } else { p.text.disabled };
                col = col.push(
                    row![
                        text(entry.key.to_string())
                            .font(ty::UI)
                            .size(ty::BODY)
                            .color(color(p.accent.default))
                            .width(18),
                        text(label).size(ty::BODY).color(color(shade)),
                    ]
                    .spacing(8),
                );
            }
            grid = grid.push(col);
        }
        let path: String =
            self.keymap.pending().unwrap_or_default().iter().map(|c| format!(" {c}")).collect();
        let title = text(format!("Líder{path}"))
            .font(UI_STRONG)
            .size(ty::SMALL)
            .color(color(p.text.tertiary));
        let panel = container(column![title, grid].spacing(10))
            .padding([12, 16])
            .width(Length::Fill)
            .style(move |_| elevated(p));
        container(opaque(panel))
            .padding([32, 60])
            .align_bottom(Length::Fill)
            .width(Length::Fill)
            .into()
    }

    /// The bar at the bottom, laid out for its `width`: a narrow window drops the branch and
    /// the words beside the counts and the link, so "No molestar" is never cut.
    pub(super) fn status_bar(&self, width: f32) -> Element<'_, Message> {
        let p = &self.palette;
        let compact = width < STATUS_COMPACT;
        let mut left = row![].spacing(12).align_y(iced::Alignment::Center).clip(true);
        if !compact && let Some(card) = self.focused().and_then(|id| self.card(id)) {
            left = left.push(controls::with_icon(
                Icon::Branch,
                color(p.text.tertiary),
                text(card.branch).font(ty::UI).size(ty::SMALL).color(color(p.text.secondary)),
            ));
        }
        if self.list.is_some() {
            let hint = match compact {
                true => "Lista de sesiones · Esc salir",
                false => {
                    "Lista de sesiones · j k mover · Enter abrir · p pausar · r renombrar · x cerrar · . menú · Esc salir"
                }
            };
            left = left.push(
                text(hint)
                    .size(ty::SMALL)
                    .color(color(p.accent.default))
                    .wrapping(text::Wrapping::None),
            );
        }
        if let Some(notice) = &self.notice {
            let close = button(icons::icon(Icon::Close, icons::TINY, color(p.text.tertiary)))
                .padding([0, 6])
                .on_press(Message::Notice(None))
                .style(move |_, status| controls::ghost(p, status));
            left = left.push(
                row![text(notice.clone()).size(ty::SMALL).color(color(p.state.needs)), close]
                    .spacing(4),
            );
        }
        let count = |state: State| {
            self.snapshot
                .sessions
                .iter()
                .filter(|s| crate::cards::state_of(s, &self.local) == state)
                .count()
        };
        let mut right = row![].spacing(14).align_y(iced::Alignment::Center);
        for (state, one, many) in [
            (State::Working, "trabajando", "trabajando"),
            (State::NeedsYou, "te necesita", "te necesitan"),
            (State::Done, "lista", "listas"),
            (State::Paused, "en pausa", "en pausa"),
        ] {
            let n = count(state);
            let label = if n == 1 { one } else { many };
            let on = self.filters.states.contains(&state);
            let shown = row![
                text(state.dot()).font(SYMBOLS).size(11).color(state_color(p, state)),
                text(if compact { n.to_string() } else { format!("{n} {label}") })
                    .size(ty::SMALL)
                    .color(color(if on { p.text.primary } else { p.text.secondary })),
            ]
            .spacing(5)
            .align_y(iced::Alignment::Center);
            // N11: a count is a shortcut to the state filter of "Opciones".
            let count_button = button(shown)
                .padding([0, 4])
                .on_press(Message::Filter(FilterChange::State(state)))
                .style(move |_, status| button::Style {
                    background: (on || matches!(status, button::Status::Hovered))
                        .then(|| fill(color(p.bg.elevated)))
                        .flatten(),
                    border: Border { radius: 4.0.into(), ..Border::default() },
                    ..button::Style::default()
                });
            let tip = match on {
                true => format!("Clic: dejar de filtrar por {}", state.label()),
                false => format!("Clic: ver solo las sesiones en {}", state.label()),
            };
            right =
                right.push(hover_tip(count_button, tip_box_owned(tip, p), tooltip::Position::Top));
        }
        let quiet = match &self.quiet {
            Some(quiet) => button(
                text(crate::context::quiet_label(quiet, super::now_ms()))
                    .size(ty::SMALL)
                    .color(color(p.state.needs)),
            ),
            None => button(text("No molestar").size(ty::SMALL).color(color(p.text.tertiary))),
        };
        right = right.push(hover_tip(
            quiet
                .padding([0, 6])
                .on_press(Message::QuietPicker(!self.quiet_picker))
                .style(move |_, _| button::Style { background: None, ..button::Style::default() }),
            tip_box("No molestar: los avisos esperan (Ctrl+Space z)", p),
            tooltip::Position::Top,
        ));
        let latency = self.daemon().map(|l| (l.latency(), l.since_pong()));
        let (dot, label, shade) = match &self.link {
            Link::Up => {
                let (said, silent) = crate::context::link_label(
                    latency.and_then(|l| l.0),
                    latency.and_then(|l| l.1),
                );
                ("●", said, if silent { p.state.needs } else { p.state.working })
            }
            Link::Connecting => ("○", "conectando…".to_string(), p.text.tertiary),
            Link::Down { attempts, .. } => {
                ("○", format!("hangard desconectado · intento {attempts}"), p.status.danger)
            }
        };
        let dot = text(dot).font(SYMBOLS).size(11).color(color(shade));
        right = right.push(match compact {
            // The words go to the tooltip; the dot keeps its color.
            true => Element::from(hover_tip(dot, tip_box_owned(label, p), tooltip::Position::Top)),
            false => row![dot, text(label).size(ty::SMALL).color(color(p.text.secondary))]
                .spacing(5)
                .align_y(iced::Alignment::Center)
                .into(),
        });
        // The left side takes what the right leaves and is cut there, never the right.
        bar(row![left.width(Length::Fill), right], 24.0, p)
    }
}

/// Under this window width the status bar keeps only the counts, "No molestar" and the dot
/// of the link to hangard.
const STATUS_COMPACT: f32 = 1000.0;

/// What an empty pane says: how to open the first session, or how to put one here.
fn empty_pane_text(no_sessions: bool, list_shown: bool) -> &'static str {
    match (no_sessions, list_shown) {
        (true, true) => "Todavía no hay sesiones: abrí una con + sesión o Ctrl+Shift+T",
        (true, false) => "Todavía no hay sesiones: abrí una con Ctrl+Shift+T",
        (false, true) => "Elegí una sesión en la lista o con Ctrl+K para verla en este panel",
        (false, false) => "Elegí una sesión con Ctrl+K para verla en este panel",
    }
}

pub fn elevated(p: &Palette) -> container::Style {
    controls::panel(p)
}

pub fn retry_button(p: &Palette) -> Element<'_, Message> {
    let label = text("Reintentar").size(ty::SMALL);
    controls::labelled(label, controls::Kind::Secondary, controls::SMALL, Some(Message::Retry), p)
        .into()
}

/// A small borderless button; without a message it is drawn disabled.
pub fn flat_button<'a>(
    label: &'a str,
    message: Option<Message>,
    p: &'a Palette,
) -> Element<'a, Message> {
    let label = text(label).font(ty::UI).size(ty::BODY);
    controls::labelled(label, controls::Kind::Ghost, controls::SMALL, message, p)
        .padding([0.0, 8.0])
        .into()
}

/// A borderless icon-only button with a 28 px square hit area; without a message it is drawn
/// disabled.
pub fn icon_flat<'a>(icon: Icon, message: Option<Message>, p: &'a Palette) -> Element<'a, Message> {
    controls::icon_button(icon, message, false, controls::SMALL, p).into()
}

/// [`icon_flat`] drawn in the accent while `on`.
pub fn icon_toggle<'a>(
    icon: Icon,
    on: bool,
    message: Option<Message>,
    p: &'a Palette,
) -> Element<'a, Message> {
    controls::icon_button(icon, message, on, controls::SMALL, p).into()
}

fn offline_bar(attempts: u32, p: &Palette) -> Element<'_, Message> {
    let line = row![
        text("Sin conexión con hangard. Los agentes siguen corriendo.").size(ty::BODY),
        text(format!("Intento {attempts}")).size(ty::SMALL).color(color(p.text.tertiary)),
        Space::new().width(Length::Fill),
        retry_button(p),
    ]
    .spacing(12)
    .align_y(iced::Alignment::Center);
    container(line)
        .padding([4, 14])
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: fill(color(p.bg.attention)),
            ..container::Style::default()
        })
        .into()
}

pub fn bar<'a>(
    content: impl Into<Element<'a, Message>>,
    height: f32,
    p: &'a Palette,
) -> Element<'a, Message> {
    container(content)
        .padding([0, 12])
        .height(height)
        .width(Length::Fill)
        .center_y(height)
        .style(move |_| container::Style {
            background: fill(color(p.bg.panel)),
            ..container::Style::default()
        })
        .into()
}

pub fn subtle_rule(p: &Palette) -> rule::Style {
    rule::Style {
        color: color(p.border.subtle),
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn tip_box<'a>(tip: &'a str, p: &'a Palette) -> Element<'a, Message> {
    container(text(tip).size(ty::SMALL).line_height(ty::UI_LINE).color(color(p.text.primary)))
        .padding([4, 8])
        .style(move |_| controls::panel(p))
        .into()
}

pub fn tip_box_owned(tip: String, p: &Palette) -> Element<'_, Message> {
    container(text(tip).size(ty::SMALL).line_height(ty::UI_LINE).color(color(p.text.primary)))
        .padding([4, 8])
        .style(move |_| controls::panel(p))
        .into()
}

impl App {
    /// The line between the session list and the main area, dragged to resize the list.
    fn sidebar_handle(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let line = container(Space::new()).width(1).height(Length::Fill).style(move |_| {
            container::Style {
                background: fill(color(p.border.subtle)),
                ..container::Style::default()
            }
        });
        let grip = container(line).width(5).height(Length::Fill).center_x(5);
        iced::widget::mouse_area(grip)
            .on_press(Message::SidebarDrag(true))
            .interaction(iced::mouse::Interaction::ResizingHorizontally)
            .into()
    }

    /// A terminal's right-click menu: copy what is selected, paste.
    fn term_menu_view(&self) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let (id, at) = self.term_menu.as_ref()?;
        let selected = self.attached.get(id).and_then(|a| a.screen.selection_text()).is_some();
        let entry = |label: &'static str, keys: &'static str, message: Option<Message>| {
            let enabled = message.is_some();
            let line = row![
                text(label).size(ty::BODY).color(color(if enabled {
                    p.text.primary
                } else {
                    p.text.disabled
                })),
                Space::new().width(Length::Fill),
                text(keys).font(ty::UI).size(ty::MICRO).color(color(p.text.tertiary)),
            ];
            let mut b = button(container(line).center_y(Length::Fill))
                .padding([0, 10])
                .height(controls::SMALL)
                .width(Length::Fill)
                .style(move |_, status| controls::menu_row(p, enabled, false, status));
            if let Some(message) = message {
                b = b.on_press(message);
            }
            b
        };
        let copy = selected.then_some(Message::TermCopy);
        let mut items = column![
            entry("Copiar", "Ctrl+Shift+C", copy),
            entry("Pegar", "Ctrl+Shift+V", Some(Message::TermPaste)),
        ]
        .spacing(2);
        if let Some(link) = &self.term_menu_link {
            use crate::app::terminal::links::Target;
            let address = match link {
                Target::Web(url) | Target::Refused(url) => url.clone(),
                Target::File { path, .. } => path.display().to_string(),
            };
            let open =
                (!matches!(link, Target::Refused(_))).then(|| Message::OpenLink(link.clone()));
            items = items.push(entry("Abrir enlace", "Ctrl+clic", open)).push(entry(
                "Copiar enlace",
                "",
                Some(Message::CopyLink(address)),
            ));
        }
        if self.term.menu_output.is_some() {
            items = items
                .push(entry("Seleccionar la salida", "", Some(Message::TermSelectOutput)))
                .push(entry("Copiar la salida", "", Some(Message::TermCopyOutput)));
        }
        let entries = 2
            + if self.term_menu_link.is_some() { 2 } else { 0 }
            + if self.term.menu_output.is_some() { 2 } else { 0 };
        let panel = container(items).padding(6).width(240).style(move |_| elevated(p));
        let at = super::fit_in_window(*at, 240.0, super::menu_height(entries));
        let menu = iced::widget::pin(opaque(panel)).x(at.x).y(at.y);
        Some(with_backdrop(menu.into(), Message::TermMenu(None)))
    }
}

/// A popover over a transparent backdrop that closes it on a click anywhere outside it,
/// left or right, as GTK's popovers do.
pub fn with_backdrop<'a>(popover: Element<'a, Message>, close: Message) -> Element<'a, Message> {
    let backdrop =
        iced::widget::mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill))
            .on_press(close.clone())
            .on_right_press(close);
    stack![backdrop, popover].into()
}

pub fn centered<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content).center(Length::Fill).into()
}

pub fn empty<'a>(message: &'a str, p: &'a Palette) -> Element<'a, Message> {
    container(
        text(message)
            .size(ty::BODY)
            .line_height(ty::READ_LINE)
            .color(color(p.text.tertiary))
            .align_x(iced::Alignment::Center),
    )
    .padding(24)
    .center_x(Length::Fill)
    .into()
}
