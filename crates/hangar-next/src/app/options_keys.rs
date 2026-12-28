//! "Opciones" driven from the keyboard: the controls the keyboard can stand on, in the order
//! the popover draws them, and what each key does there.

use super::sidebar::{OPTION_STATES, PROJECT_LINE, PROJECTS_MAX};
use super::{App, Ask, FilterChange, Message, Overlay};
use crate::cards;
use crate::keymap::{KeyName, Stroke};
use hangar_core::view::{Grouping, Sort};
use iced::Task;
use iced::widget::Id;
use iced::widget::operation::{focus, scroll_to, snap_to};
use iced::widget::scrollable::{AbsoluteOffset, RelativeOffset};

/// The id of the search box over the project list of "Opciones".
pub(super) const PROJECT_SEARCH: &str = "project-search";
/// The id of the scrolled sections of "Opciones", and of its project list.
pub(super) const OPTIONS_SCROLL: &str = "options";
pub(super) const PROJECT_LIST: &str = "projects";

/// A control of "Opciones" the keyboard can stand on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A chip or a row that changes the filters as its click does.
    Change(FilterChange),
    /// The sort picker; Enter moves it to the next order.
    Sort,
    /// "Ver el navegador de los agentes".
    Browser,
    /// "Guardar la vista actual".
    SaveView,
}

impl App {
    /// The controls of "Opciones", one list per drawn row, top to bottom.
    pub(super) fn options_stops(&self) -> Vec<Vec<Stop>> {
        let change = Stop::Change;
        let mut rows = vec![
            Grouping::ALL.map(|g| change(FilterChange::Group(g))).to_vec(),
            vec![Stop::Sort],
            vec![change(FilterChange::Attention)],
            OPTION_STATES.map(|s| change(FilterChange::State(s))).to_vec(),
            vec![change(FilterChange::Unread), change(FilterChange::AllStates)],
            cards::PR_FILTERS
                .iter()
                .map(|(slug, _)| change(FilterChange::Pr((*slug).into())))
                .collect(),
            vec![change(FilterChange::HideMain), change(FilterChange::HideDetached)],
            vec![change(FilterChange::AllProjects)],
        ];
        for choice in self.project_choices() {
            rows.push(vec![
                change(FilterChange::ToggleProject(choice.path.clone())),
                change(FilterChange::HideProject(choice.path)),
            ]);
        }
        rows.push(vec![Stop::Browser]);
        for view in &self.local.settings.views {
            rows.push(vec![change(FilterChange::View(view.name.clone()))]);
        }
        rows.push(vec![Stop::SaveView]);
        rows.push(vec![change(FilterChange::Clear)]);
        rows.retain(|row| !row.is_empty());
        rows
    }

    /// Opens "Opciones" with the keyboard on its first control and the project search ready
    /// to take what is typed.
    pub(super) fn open_options_with_keys(&mut self) -> Task<Message> {
        self.menu = None;
        self.overlay = Overlay::None;
        self.options = true;
        self.project_search.clear();
        self.options_at = self.options_stops().into_iter().flatten().next();
        Task::batch([focus(Id::new(PROJECT_SEARCH)), self.options_in_sight()])
    }

    /// The keys "Opciones" takes while the keyboard drives it. `None` leaves the key to the
    /// rest of the window: the popover was opened with the mouse, or it is another shortcut.
    pub(super) fn options_key(&mut self, stroke: Stroke) -> Option<Task<Message>> {
        let driven = self.options && self.options_at.is_some();
        if !driven || !matches!(self.overlay, Overlay::None) || self.keymap.pending().is_some() {
            return None;
        }
        let plain = !stroke.ctrl && !stroke.alt;
        let up = (plain && stroke.key == KeyName::Up)
            || (stroke.ctrl && stroke.key == KeyName::Char('k'));
        let down = (plain && stroke.key == KeyName::Down)
            || (stroke.ctrl && stroke.key == KeyName::Char('j'));
        Some(match stroke.key {
            KeyName::Escape => {
                self.options = false;
                self.options_at = None;
                Task::none()
            }
            _ if up => self.options_move(-1, true),
            _ if down => self.options_move(1, true),
            KeyName::Tab if plain => self.options_move(if stroke.shift { -1 } else { 1 }, false),
            KeyName::Enter if plain => self.options_activate(),
            // The search box lost the keyboard: what is typed still searches the projects.
            KeyName::Char(c) if plain => {
                let mut typed = std::mem::take(&mut self.project_search);
                typed.push(c);
                self.options_search(typed);
                Task::batch([focus(Id::new(PROJECT_SEARCH)), self.options_in_sight()])
            }
            _ if !plain => return None,
            // Any other plain key stays out of the terminal behind the popover.
            _ => Task::none(),
        })
    }

    /// Where the keyboard is among `rows`, as row and place in it.
    fn options_place(&self, rows: &[Vec<Stop>]) -> Option<(usize, usize)> {
        let at = self.options_at.as_ref()?;
        rows.iter()
            .enumerate()
            .find_map(|(r, row)| row.iter().position(|stop| stop == at).map(|c| (r, c)))
    }

    /// Moves the keyboard a row up or down, keeping its place in the row, or one control
    /// back or forward through every row.
    fn options_move(&mut self, by: isize, rows_only: bool) -> Task<Message> {
        let rows = self.options_stops();
        let (r, c) = self.options_place(&rows).unwrap_or((0, 0));
        let next = if rows_only {
            let r = r.saturating_add_signed(by).min(rows.len().saturating_sub(1));
            rows.get(r).and_then(|row| row.get(c).or(row.last()))
        } else {
            let before: usize = rows.iter().take(r).map(Vec::len).sum();
            let flat: Vec<&Stop> = rows.iter().flatten().collect();
            let at = (before + c).saturating_add_signed(by).min(flat.len().saturating_sub(1));
            flat.get(at).copied()
        };
        if let Some(stop) = next.cloned() {
            self.options_at = Some(stop);
        }
        self.options_in_sight()
    }

    /// Does what a click on the control under the keyboard does.
    pub(super) fn options_activate(&mut self) -> Task<Message> {
        let Some(stop) = self.options_at.clone() else { return Task::none() };
        let message = match stop {
            Stop::Change(change) => Message::Filter(change),
            Stop::Sort => {
                let at = Sort::ALL.iter().position(|s| *s == self.filters.sort).unwrap_or(0);
                let next = Sort::ALL[(at + 1) % Sort::ALL.len()];
                Message::Filter(FilterChange::Sort(next))
            }
            Stop::Browser => {
                Message::Browser(super::browser_view::Msg::Setting(!self.browser_setting()))
            }
            Stop::SaveView => Message::Ask(Ask::SaveView),
        };
        let done = self.update(message);
        // A project that joins the chosen ones moves to the top of its list.
        Task::batch([done, self.options_in_sight()])
    }

    /// The project search changed: while the keyboard drives the popover it goes to the
    /// first project found, or to "Todos los proyectos" when none is. The chosen projects
    /// stay listed whatever is typed, so they do not count as found.
    pub(super) fn options_search(&mut self, text: String) {
        self.project_search = text;
        if self.options_at.is_none() {
            return;
        }
        let settings = &self.local.settings;
        let found =
            cards::project_list(&settings.repos, &settings.chats_dir, &self.project_search, &[])
                .into_iter()
                .next();
        self.options_at = Some(Stop::Change(match found {
            Some(choice) => FilterChange::ToggleProject(choice.path),
            None => FilterChange::AllProjects,
        }));
    }

    /// Scrolls "Opciones" so the control under the keyboard is in sight.
    fn options_in_sight(&self) -> Task<Message> {
        let rows = self.options_stops();
        let Some((r, _)) = self.options_place(&rows) else { return Task::none() };
        let first = Stop::Change(FilterChange::AllProjects);
        let Some(top) = rows.iter().position(|row| row.first() == Some(&first)) else {
            return Task::none();
        };
        let Some(browser) = rows.iter().position(|row| row.first() == Some(&Stop::Browser)) else {
            return Task::none();
        };
        let outer =
            |y: f32| snap_to(Id::new(OPTIONS_SCROLL), RelativeOffset { x: None, y: Some(y) });
        if r < top {
            return outer(0.0);
        }
        if r > browser {
            return Task::none();
        }
        if r == browser {
            return outer(1.0);
        }
        // The rows are one line, so the row is brought to the middle by its number.
        let y = ((r - top) as f32 + 0.5) * PROJECT_LINE - PROJECTS_MAX / 2.0;
        let inner =
            scroll_to(Id::new(PROJECT_LIST), AbsoluteOffset { x: None, y: Some(y.max(0.0)) });
        Task::batch([outer(1.0), inner])
    }
}
