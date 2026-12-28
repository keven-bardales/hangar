//! The pane header's menus: related buttons wait behind one header button each and open as a
//! popover where every action shows its icon, its name and its shortcut, so the header keeps
//! room for the conversation's chips and the session's place.

use iced::widget::pane_grid::Pane;
use iced::widget::{button, column, container, opaque, pin, row, text, tooltip};
use iced::{Element, Length, Point};

use super::overlays::{hint, row_button};
use super::shell::{elevated, hover_tip, tip_box};
use super::{App, Message, color};
use crate::controls;
use crate::icons::{self, Icon};
use crate::keymap::Action;
use crate::typography as ty;

/// Which of the header's menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// The worktree's files and history, and the programs outside Hangar that open it.
    Code,
    /// How the pane shows the session: split, pinned, focus mode, artifacts, the browser.
    View,
    /// The conversation's tools. `wide` says whether its rails fit beside the reading column.
    Chat { wide: bool },
    /// The pull requests of the session's task.
    Prs,
}

impl Group {
    /// The menu's title, over its rows.
    pub fn title(self) -> &'static str {
        match self {
            Group::Code => "Código",
            Group::View => "Vista",
            Group::Chat { .. } => "Conversación",
            Group::Prs => "Pull requests de esta tarea",
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Group::Code => "code",
            Group::View => "view",
            Group::Chat { .. } => "chat",
            Group::Prs => "prs",
        }
    }
}

/// A header menu that is open: whose, in which pane and where it was pressed.
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub session: String,
    pub pane: Pane,
    pub group: Group,
    pub at: Point,
}

/// One line of a menu.
pub enum Entry {
    /// A small title over the rows that follow it.
    Heading(&'static str),
    Row {
        icon: Icon,
        label: String,
        /// The shortcut, as the tooltips write it.
        keys: Option<&'static str>,
        /// Drawn in the accent: the panel it toggles is shown.
        on: bool,
        message: Box<Message>,
    },
}

/// A row that runs a window action.
pub fn action(icon: Icon, label: &str, keys: Option<&'static str>, run: Action) -> Entry {
    Entry::Row {
        icon,
        label: label.to_string(),
        keys,
        on: false,
        message: Box::new(Message::Run(run)),
    }
}

/// The id of a header menu's button, for tests and to tell the menus apart.
pub fn button_id(session: &str, group: Group) -> iced::widget::Id {
    iced::widget::Id::from(format!("header-menu-{}-{session}", group.slug()))
}

/// How wide a menu is.
const WIDTH: f32 = 300.0;
/// How far under the pointer a menu opens, so it starts below the button pressed.
const BELOW: f32 = 14.0;
/// The height of a heading row, padding included.
const HEADING: f32 = 24.0;

impl App {
    /// The rows of `group` for `session` shown in `pane`.
    pub(super) fn header_entries(&self, session: &str, pane: Pane, group: Group) -> Vec<Entry> {
        match group {
            Group::Code => self.code_entries(session),
            Group::View => self.view_entries(session, pane),
            Group::Chat { wide } => self.chat_menu_entries(session, wide),
            Group::Prs => Vec::new(),
        }
    }

    fn code_entries(&self, session: &str) -> Vec<Entry> {
        let mut rows = vec![
            Entry::Heading("En Hangar"),
            action(Icon::FolderTree, "Árbol de archivos", Some("Ctrl+Shift+B"), Action::Tree),
            action(Icon::Diff, "Cambios sin commitear", Some("Ctrl+Shift+D"), Action::Changes),
            action(Icon::History, "Commits de la rama", Some("Ctrl+Shift+L"), Action::Commits),
            action(
                Icon::Branch,
                "Toda la rama, como un pull request",
                Some("Ctrl+Shift+K"),
                Action::Branch,
            ),
            action(
                Icon::Search,
                "Buscar en todos los archivos",
                Some("Ctrl+. b"),
                Action::SearchFiles,
            ),
        ];
        let Some(folder) = self.session(session).map(|s| s.folder.clone()) else { return rows };
        let programs = hangar_core::platform::outside_programs(hangar_core::platform::Os::CURRENT);
        let outside = [
            (0, Icon::Code, "Abrir en VS Code", Some("Ctrl+Shift+E")),
            (1, Icon::FolderOpen, "Abrir la carpeta", None),
        ];
        rows.push(Entry::Heading("Afuera"));
        for (index, icon, label, keys) in outside {
            let Some((_, program, args)) = programs.get(index) else { continue };
            rows.push(Entry::Row {
                icon,
                label: label.to_string(),
                keys,
                on: false,
                message: Box::new(Message::External(program, args, folder.clone())),
            });
        }
        rows
    }

    fn view_entries(&self, session: &str, pane: Pane) -> Vec<Entry> {
        let mut rows = Vec::new();
        if self.panes.len() < 2 {
            rows.push(action(
                Icon::Columns,
                "Dividir: dos paneles lado a lado",
                Some("Ctrl+\\"),
                Action::SplitBeside,
            ));
        } else {
            let pinned = self.layout.pinned == Some(pane);
            rows.push(Entry::Row {
                icon: Icon::Pin,
                label: match pinned {
                    true => "Soltar este panel".to_string(),
                    false => "Fijar este panel: lo demás abre en el otro".to_string(),
                },
                keys: None,
                on: pinned,
                message: Box::new(Message::Views(super::panes::Msg::Pin(pane))),
            });
        }
        rows.push(Entry::Row {
            icon: Icon::Focus,
            label: "Modo enfoque: solo esta sesión".to_string(),
            keys: Some("Ctrl+Shift+Z"),
            on: self.focus_mode,
            message: Box::new(Message::Run(Action::FocusMode)),
        });
        rows.push(action(
            Icon::FileText,
            "Artifacts y documentos de la sesión",
            Some("Ctrl+. a"),
            Action::Artifacts,
        ));
        rows.push(Entry::Row {
            icon: Icon::Globe,
            label: "Navegador que maneja la sesión".to_string(),
            keys: Some("Ctrl+. v"),
            on: self.browser_on(session),
            message: Box::new(Message::Browser(super::browser_view::Msg::Toggle(
                session.to_string(),
            ))),
        });
        rows
    }

    /// The header button that opens `group`: its icon and a chevron, lit while it is open.
    pub(super) fn header_menu_button<'a>(
        &'a self,
        session: &str,
        pane: Pane,
        group: Group,
        icon: Icon,
        tip: &'a str,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let open = self
            .header_menu
            .as_ref()
            .is_some_and(|o| o.session == session && o.pane == pane && o.group == group);
        let tint = color(if open { p.accent.default } else { p.text.secondary });
        let face = row![
            icons::icon(icon, icons::SIZE, tint),
            icons::icon(Icon::ChevronDown, icons::TINY, color(p.text.tertiary)),
        ]
        .spacing(2)
        .align_y(iced::Alignment::Center);
        let message = match open {
            true => Message::HeaderMenu(None),
            false => Message::HeaderMenu(Some((session.to_string(), pane, group))),
        };
        let press = button(container(face).center_y(Length::Fill))
            .height(controls::SMALL)
            .padding([0, 4])
            .on_press(message)
            .style(move |_, status| controls::ghost_on(p, open, status));
        let press = container(press).id(button_id(session, group));
        hover_tip(press, tip_box(tip, p), tooltip::Position::Bottom).into()
    }

    /// The open header menu, under the button that opened it.
    pub(super) fn header_menu_view(&self) -> Option<Element<'_, Message>> {
        let open = self.header_menu.as_ref()?;
        let p = &self.palette;
        let entries = self.header_entries(&open.session, open.pane, open.group);
        let title = text(open.group.title()).size(ty::SMALL).color(color(p.text.secondary));
        let mut items = column![container(title).padding([4, 10])].spacing(2);
        let mut height = 16.0 + HEADING;
        for entry in entries {
            match entry {
                Entry::Heading(said) => {
                    let said = text(said).size(ty::MICRO).color(color(p.text.tertiary));
                    items = items.push(container(said).padding([4, 10]));
                    height += HEADING;
                }
                Entry::Row { icon, label, keys, on, message } => {
                    let tint = color(if on { p.accent.default } else { p.text.secondary });
                    let mut line = row![
                        icons::icon(icon, icons::SMALL, tint),
                        text(label).size(ty::BODY).width(Length::Fill),
                    ]
                    .spacing(10)
                    .align_y(iced::Alignment::Center);
                    if let Some(keys) = keys {
                        line = line.push(hint(keys, p));
                    }
                    let pick = Message::HeaderPick(message);
                    items = items.push(row_button(line.into(), on, pick, p));
                    height += 32.0;
                }
            }
        }
        let panel = container(items).padding(6).width(WIDTH).style(move |_| elevated(p));
        let at = super::fit_in_window(Point::new(open.at.x, open.at.y + BELOW), WIDTH, height);
        let menu = pin(opaque(panel)).x(at.x).y(at.y);
        Some(super::shell::with_backdrop(menu.into(), Message::HeaderMenu(None)))
    }
}
