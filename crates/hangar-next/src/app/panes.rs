//! A session's views as tabs of its pane (terminal, conversation, code, each review, the
//! commits), two views side by side, and the pinned pane that keeps its session while the
//! list, Ctrl+K and the attention keys open theirs in the other pane.
//!
//! The session's own flags (`chats[id].on`, the code view's page) say what the focused pane
//! shows, so every key and button keeps working as before. A pane that loses the focus while
//! another pane shows the same session keeps the view it had in [`super::Slot::view`]; taking
//! the focus back puts that view in the flags again.

use std::collections::HashSet;

use hangar_proto::code::ReviewBase;
use iced::widget::pane_grid::{self, Axis, Direction, Node, Pane};
use iced::widget::{Space, column, container, mouse_area, row, text, tooltip};
use iced::{Border, Color, Element, Length, Point, Task};

use super::modes::Mode;
use super::shell::{
    fill, flat_button, hover_tip, icon_flat, tip_box, tip_box_owned, with_backdrop,
};
use super::{App, Message, Slot, color};
use crate::icons::Icon;
use crate::ide::{Cmd, Page, base_label};
use crate::local::{SavedDocument, SavedPanes, SavedView};
use crate::typography as ty;

/// Below this pane width the header folds its buttons into the "more" button and drops the folder, and a
/// view tab keeps only its icon.
pub const COMPACT_WIDTH: f32 = 560.0;
/// Below this pane width the header drops the folder and keeps the branch.
pub const MEDIUM_WIDTH: f32 = 900.0;
/// From this pane width a conversation's header has room for the session's buttons beside its
/// chips and its own buttons; below it they fold into the "more" button.
pub const FULL_HEADER_WIDTH: f32 = 1280.0;

/// One view of a session, as a tab of its pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    Terminal,
    Chat,
    /// The explorer and the open files.
    Code,
    Review(ReviewBase),
    Commits,
    /// The session's artifacts and the Markdown and HTML documents it wrote or linked.
    Artifacts,
}

impl View {
    pub fn title(&self) -> String {
        match self {
            View::Terminal => "Terminal".into(),
            View::Chat => "Conversación".into(),
            View::Code => "Código".into(),
            View::Review(base @ ReviewBase::Commit { .. }) => base_label(base),
            View::Review(base) => format!("Revisión · {}", base_label(base)),
            View::Commits => "Commits".into(),
            View::Artifacts => "Artifacts".into(),
        }
    }

    pub fn icon(&self) -> Icon {
        match self {
            View::Terminal => Icon::Terminal,
            View::Chat => Icon::Message,
            View::Code => Icon::FolderTree,
            View::Review(ReviewBase::Commit { .. }) => Icon::Commit,
            View::Review(_) => Icon::Diff,
            View::Commits => Icon::History,
            View::Artifacts => Icon::FileText,
        }
    }

    pub fn mode(&self) -> Mode {
        match self {
            View::Terminal => Mode::Terminal,
            View::Chat => Mode::Chat,
            _ => Mode::Code,
        }
    }

    pub fn page(&self) -> Option<Page> {
        match self {
            View::Code => Some(Page::Files),
            View::Review(base) => Some(Page::Review(base.clone())),
            View::Commits => Some(Page::Commits),
            View::Artifacts => Some(Page::Artifacts),
            _ => None,
        }
    }

    /// The terminal is the session itself: its tab closes the session, not a view.
    pub fn closable(&self) -> bool {
        *self != View::Terminal
    }
}

/// Where a dragged tab is dropped in a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// The button went down on a view tab: a click or the start of a drag.
    Press(Pane, String, View),
    /// The pointer left the pressed tab: it is a drag.
    Out,
    /// The button came up on a view tab.
    Release(Pane, String, View),
    Hover(Option<(Pane, Edge)>),
    Drop(Pane, Edge),
    Close(String, View),
    Menu(Option<(Pane, String, View)>),
    /// "Dividir a la derecha" and "a la izquierda" of the tab's menu.
    Split(Pane, String, View, Edge),
    /// "Abrir en el otro panel".
    Elsewhere(Pane, String, View),
    Pin(Pane),
    /// The header's split button: two panes side by side.
    SplitMain,
    /// The header's close button: this pane goes, its session keeps running.
    ClosePane(Pane),
    /// The compact header's "more" button.
    More(Pane),
    /// A session's tab in a pane's strip.
    Session(Pane, String),
    /// The header's "Abrir al lado": what `pane` shows goes to the side pane.
    Beside(Pane),
    /// The button went down on the open document's tab, in `pane`.
    PressDocument(Pane),
    /// The button came up on the open document's tab.
    ReleaseDocument,
}

#[derive(Clone, Debug)]
pub struct Drag {
    pub pane: Pane,
    pub id: String,
    pub view: View,
    /// The pointer left the tab, so the drop zones show.
    pub out: bool,
    /// The open document's tab, not a view of `id`.
    pub document: bool,
}

/// What the panes and their tabs keep besides the grid.
#[derive(Default)]
pub struct Layout {
    /// The sessions whose conversation has a tab, kept after leaving it.
    pub chat_tabs: HashSet<String>,
    pub pinned: Option<Pane>,
    pub drag: Option<Drag>,
    pub hover: Option<(Pane, Edge)>,
    pub menu: Option<(Pane, String, View, Point)>,
    /// The pane whose compact header shows its folded buttons.
    pub more: Option<Pane>,
    /// The kept layout was put back (or there was none), so changes may be kept now.
    pub restored: bool,
}

impl App {
    /// What a session shows in the focused pane, read from its flags.
    pub(super) fn view_of(&self, id: &str) -> View {
        match self.mode_of(id) {
            Mode::Terminal => View::Terminal,
            Mode::Chat => View::Chat,
            Mode::Code => match self.ides.get(id).map(|i| &i.page) {
                Some(Page::Review(base)) => View::Review(base.clone()),
                Some(Page::Commits) => View::Commits,
                Some(Page::Artifacts) => View::Artifacts,
                _ => View::Code,
            },
        }
    }

    /// The session and the view a pane shows.
    pub(super) fn pane_view(&self, pane: Pane) -> Option<(String, View)> {
        let slot = self.panes.get(pane)?;
        let id = slot.session.clone()?;
        let view = match (&slot.view, pane == self.focus) {
            (Some(view), false) => view.clone(),
            _ => self.view_of(&id),
        };
        Some((id, view))
    }

    /// The views a session has open as tabs, the terminal first.
    pub(super) fn view_tabs(&self, id: &str) -> Vec<View> {
        let mut views = vec![View::Terminal];
        if self.layout.chat_tabs.contains(id) || self.chat_on(id) {
            views.push(View::Chat);
        }
        if let Some(ide) = self.ides.get(id) {
            if ide.files_open || (ide.on && ide.page == Page::Files) {
                views.push(View::Code);
            }
            if ide.commits_open {
                views.push(View::Commits);
            }
            if ide.artifacts_open {
                views.push(View::Artifacts);
            }
            views.extend(ide.reviews().into_iter().map(View::Review));
        }
        views
    }

    /// Puts a session in `view`, as its tab or a key asks.
    pub(super) fn set_view(&mut self, id: &str, view: View) -> Task<Message> {
        match view {
            View::Terminal => self.set_mode(id, Mode::Terminal),
            View::Chat => {
                self.layout.chat_tabs.insert(id.to_string());
                self.set_mode(id, Mode::Chat)
            }
            View::Code => {
                let shown = self.code_show(id, None);
                let Some(ide) = self.ides.get_mut(id) else { return shown };
                let owner = id.to_string();
                let page = ide.show_page(Page::Files).map(move |m| Message::Ide(owner.clone(), m));
                Task::batch([shown, page])
            }
            View::Review(base) => self.code_show(id, Some(Cmd::Review(base))),
            View::Commits => self.code_show(id, Some(Cmd::Commits)),
            View::Artifacts => self.code_show(id, Some(Cmd::Artifacts)),
        }
    }

    /// Moves the focus to `pane`: the pane left keeps its view when another pane shows the same
    /// session. Nothing changes in the session's flags.
    fn move_focus(&mut self, pane: Pane) {
        let old = self.focus;
        if let Some(id) = self.focused().map(String::from) {
            let shared =
                self.panes.iter().any(|(p, s)| *p != old && s.session.as_deref() == Some(&id));
            let view = self.view_of(&id);
            if let Some(slot) = self.panes.get_mut(old) {
                slot.view = shared.then_some(view);
            }
        }
        self.focus = pane;
    }

    /// A click in a pane, or a key that moves between panes: its kept view goes back into the
    /// session's flags, so the keys reach what it shows.
    pub(super) fn focus_pane(&mut self, pane: Pane) -> Task<Message> {
        if pane == self.focus || self.panes.get(pane).is_none() {
            return Task::none();
        }
        self.move_focus(pane);
        let wanted = self.panes.get(pane).and_then(|s| Some((s.session.clone()?, s.view.clone()?)));
        match wanted {
            Some((id, view)) if self.view_of(&id) != view => {
                // Not a step of the session's history: the pane already showed it.
                self.travelling = true;
                self.set_view(&id, view)
            }
            _ => Task::none(),
        }
    }

    /// The list, Ctrl+K and the attention keys open a session in the pane that is not pinned.
    pub(super) fn pinned_redirect(&mut self, id: &str) {
        let Some(pinned) = self.layout.pinned else { return };
        if pinned != self.focus || self.panes.len() < 2 {
            return;
        }
        if self.panes.get(pinned).and_then(|s| s.session.as_deref()) == Some(id) {
            return;
        }
        let other = self.panes.iter().map(|(p, _)| *p).find(|p| *p != pinned);
        if let Some(other) = other {
            self.move_focus(other);
        }
    }

    /// Ctrl+PageDown and Ctrl+PageUp: the strip's tabs in order, the other terminals of the
    /// worktree and the views of the session on screen.
    pub(super) fn step_tab(&mut self, forward: bool) -> Task<Message> {
        let Some(focused) = self.focused().map(String::from) else { return Task::none() };
        let mut entries: Vec<(String, Option<View>)> = Vec::new();
        for id in self.tabs(Some(&focused)) {
            if id == focused {
                entries.extend(self.view_tabs(&id).into_iter().map(|v| (id.clone(), Some(v))));
            } else {
                entries.push((id, None));
            }
        }
        let now = self.view_of(&focused);
        let Some(at) =
            entries.iter().position(|(id, v)| *id == focused && v.as_ref() == Some(&now))
        else {
            return Task::none();
        };
        let n = entries.len();
        let next = if forward { (at + 1) % n } else { (at + n - 1) % n };
        match entries[next].clone() {
            (id, Some(view)) => self.set_view(&id, view),
            (id, None) => {
                self.show_here(id);
                Task::none()
            }
        }
    }

    /// Ctrl+W on a view other than the terminal closes its tab.
    pub(super) fn close_view_on_screen(&mut self) -> Option<Task<Message>> {
        let id = self.focused()?.to_string();
        let view = self.view_of(&id);
        if !view.closable() {
            return None;
        }
        Some(self.close_view(&id, &view))
    }

    fn close_view(&mut self, id: &str, view: &View) -> Task<Message> {
        let on_screen = self.view_of(id) == *view;
        for (_, slot) in self.panes.iter_mut() {
            if slot.session.as_deref() == Some(id) && slot.view.as_ref() == Some(view) {
                slot.view = None;
            }
        }
        match view {
            View::Terminal => Task::none(),
            View::Chat => {
                self.layout.chat_tabs.remove(id);
                match on_screen {
                    true => self.set_mode(id, Mode::Terminal),
                    false => Task::none(),
                }
            }
            _ => {
                if let (Some(ide), Some(page)) = (self.ides.get_mut(id), view.page()) {
                    ide.close_page(&page);
                }
                Task::none()
            }
        }
    }

    /// Splits `target` and shows `view` of `id` in the new pane, on the side `edge` names.
    fn split_with(&mut self, target: Pane, id: &str, view: View, edge: Edge) -> Task<Message> {
        if edge == Edge::Center {
            return self.show_in(target, id, view);
        }
        let slot = Slot { session: Some(id.to_string()), view: Some(view) };
        let Some((new, _)) = self.panes.split(Axis::Vertical, target, slot) else {
            return Task::none();
        };
        if edge == Edge::Left {
            self.panes.swap(target, new);
        }
        self.panes.restore();
        let grid = self.grid(target);
        self.attach(id, grid);
        self.focus_pane(new)
    }

    /// Shows `view` of `id` in another pane that already exists.
    fn show_in(&mut self, pane: Pane, id: &str, view: View) -> Task<Message> {
        let focus = self.focus_pane(pane);
        if self.focused() != Some(id) {
            self.show_here(id.to_string());
        }
        Task::batch([focus, self.set_view(id, view)])
    }

    /// "Abrir al lado": what `pane` shows, the open document included, goes to the pane beside
    /// it, or to a new pane on its right when it is alone.
    pub(super) fn open_beside(&mut self, pane: Pane) -> Task<Message> {
        let beside = [Direction::Right, Direction::Left, Direction::Down, Direction::Up]
            .into_iter()
            .find_map(|d| self.panes.adjacent(pane, d));
        if self.artifacts.shown && self.viewer_pane() == Some(pane) {
            return match beside {
                Some(other) => self.document_to(other, Edge::Center),
                None => self.document_to(pane, Edge::Right),
            };
        }
        let Some((id, view)) = self.pane_view(pane) else { return Task::none() };
        match beside {
            Some(other) => self.show_in(other, &id, view),
            None => self.split_with(pane, &id, view, Edge::Right),
        }
    }

    /// Moves the open document to `target`, or to a new pane on the side `edge` names.
    fn document_to(&mut self, target: Pane, edge: Edge) -> Task<Message> {
        let Some(id) = self.artifacts.viewer.as_ref().map(|v| v.session.clone()) else {
            return Task::none();
        };
        let task = match edge {
            Edge::Center => {
                let focus = self.focus_pane(target);
                if self.focused().is_none() {
                    self.show_here(id);
                }
                focus
            }
            _ => {
                let view = self.view_of(&id);
                self.split_with(target, &id, view, edge)
            }
        };
        self.artifacts.pane = Some(self.focus);
        self.artifacts.shown = true;
        task
    }

    pub(super) fn views_message(&mut self, msg: Msg) -> Task<Message> {
        match msg {
            Msg::Press(pane, id, view) => {
                self.layout.menu = None;
                self.layout.drag = Some(Drag { pane, id, view, out: false, document: false });
            }
            Msg::Out => {
                if let Some(drag) = self.layout.drag.as_mut() {
                    drag.out = true;
                }
            }
            Msg::Release(pane, id, view) => {
                let drag = self.layout.drag.take();
                self.layout.hover = None;
                let clicked =
                    drag.is_some_and(|d| !d.out && !d.document && d.id == id && d.view == view);
                if clicked {
                    return self.show_in(pane, &id, view);
                }
            }
            Msg::Hover(at) => self.layout.hover = at,
            Msg::Drop(target, edge) => {
                self.layout.hover = None;
                let Some(drag) = self.layout.drag.take().filter(|d| d.out) else {
                    return Task::none();
                };
                if target == drag.pane && edge == Edge::Center {
                    return Task::none();
                }
                if drag.document {
                    return self.document_to(target, edge);
                }
                return self.split_with(target, &drag.id, drag.view, edge);
            }
            Msg::Close(id, view) => {
                self.layout.menu = None;
                return self.close_view(&id, &view);
            }
            Msg::Menu(None) => self.layout.menu = None,
            Msg::Menu(Some((pane, id, view))) => {
                self.layout.menu = Some((pane, id, view, super::cursor()));
            }
            Msg::Split(pane, id, view, edge) => {
                self.layout.menu = None;
                return self.split_with(pane, &id, view, edge);
            }
            Msg::Elsewhere(pane, id, view) => {
                self.layout.menu = None;
                let other = self.panes.iter().map(|(p, _)| *p).find(|p| *p != pane);
                return match other {
                    Some(other) => self.show_in(other, &id, view),
                    None => self.split_with(pane, &id, view, Edge::Right),
                };
            }
            Msg::Pin(pane) => {
                self.layout.pinned = match self.layout.pinned {
                    Some(p) if p == pane => None,
                    _ if self.panes.len() > 1 => Some(pane),
                    _ => None,
                };
            }
            Msg::SplitMain => return self.run(crate::keymap::Action::SplitBeside),
            Msg::ClosePane(pane) => {
                if self.panes.get(pane).is_some() {
                    self.move_focus(pane);
                    return self.run(crate::keymap::Action::ClosePane);
                }
            }
            Msg::More(pane) => {
                self.layout.more = if self.layout.more == Some(pane) { None } else { Some(pane) };
            }
            Msg::Session(pane, id) => {
                let focus = self.focus_pane(pane);
                self.show_here(id);
                return focus;
            }
            Msg::Beside(pane) => {
                self.layout.more = None;
                return self.open_beside(pane);
            }
            Msg::PressDocument(pane) => {
                self.layout.menu = None;
                let id = self.artifacts.viewer.as_ref().map(|v| v.session.clone());
                if let Some(id) = id {
                    let view = View::Terminal;
                    self.layout.drag = Some(Drag { pane, id, view, out: false, document: true });
                }
            }
            Msg::ReleaseDocument => {
                self.layout.hover = None;
                if self.layout.drag.take().is_some_and(|d| d.document && !d.out) {
                    self.artifacts.shown = self.artifacts.viewer.is_some();
                }
            }
        }
        Task::none()
    }

    /// After every message: the conversation keeps its tab, the pin goes with its pane, and
    /// a changed layout is kept in `window.json`.
    pub(super) fn note_layout(&mut self) {
        if let Some(id) = self.focused().map(String::from) {
            if self.chat_on(&id) {
                self.layout.chat_tabs.insert(id.clone());
            }
            if let Some(ide) = self.ides.get_mut(&id)
                && ide.on
                && ide.page == Page::Files
            {
                ide.files_open = true;
            }
        }
        if self.layout.pinned.is_some_and(|p| self.panes.len() < 2 || self.panes.get(p).is_none()) {
            self.layout.pinned = None;
        }
        if !self.layout.restored {
            return;
        }
        let saved = self.saved_panes();
        if self.kept.panes.as_ref() != Some(&saved) {
            self.kept.panes = Some(saved);
            self.keep_window();
        }
    }

    /// The grid as `window.json` keeps it: the splits, each pane's session, the pin and the
    /// focus.
    pub(super) fn saved_panes(&self) -> SavedPanes {
        fn walk(app: &App, node: &Node) -> SavedPanes {
            match node {
                Node::Split { axis, ratio, a, b, .. } => SavedPanes::Split {
                    vertical: *axis == Axis::Vertical,
                    ratio: *ratio,
                    a: Box::new(walk(app, a)),
                    b: Box::new(walk(app, b)),
                },
                Node::Pane(pane) => SavedPanes::Pane {
                    session: app.panes.get(*pane).and_then(|s| s.session.clone()),
                    pinned: app.layout.pinned == Some(*pane),
                    focused: app.focus == *pane,
                    view: app.pane_view(*pane).and_then(|(_, v)| saved_view(&v)),
                    document: app.saved_document(*pane),
                },
            }
        }
        walk(self, self.panes.layout())
    }

    /// The document open in `pane`'s tab strip, as `window.json` keeps it.
    fn saved_document(&self, pane: Pane) -> Option<SavedDocument> {
        let viewer = self.artifacts.viewer.as_ref()?;
        (self.viewer_pane() == Some(pane)).then(|| SavedDocument {
            session: viewer.session.clone(),
            url: viewer.label.url.clone(),
        })
    }

    /// Opens a kept document again in the focused pane, when its session still runs.
    fn reopen(&mut self, document: Option<SavedDocument>) -> Task<Message> {
        let Some(SavedDocument { session, url }) = document else { return Task::none() };
        if self.session(&session).is_none() {
            return Task::none();
        }
        self.update(Message::Artifact(super::artifacts::Msg::OpenDocument { session, url }))
    }

    /// The first list from hangard: the panes as they were left, each with its session when
    /// that session still runs, the view it showed and the document open in it.
    pub(super) fn restore_layout(&mut self) -> Task<Message> {
        if std::mem::replace(&mut self.layout.restored, true) {
            return Task::none();
        }
        let Some(saved) = self.kept.panes.clone() else { return Task::none() };
        if !matches!(saved, SavedPanes::Split { .. }) {
            let SavedPanes::Pane { session: Some(id), view, document, .. } = saved else {
                return Task::none();
            };
            if self.focused().is_some() || self.session(&id).is_none() {
                return Task::none();
            }
            self.show_here(id.clone());
            let shown = match view.map(view_of_saved) {
                Some(view) => self.set_view(&id, view),
                None => Task::none(),
            };
            return Task::batch([shown, self.reopen(document)]);
        }
        if self.panes.iter().any(|(_, s)| s.session.is_some()) {
            return Task::none();
        }
        fn build(app: &App, saved: &SavedPanes) -> pane_grid::Configuration<Slot> {
            match saved {
                SavedPanes::Split { vertical, ratio, a, b } => pane_grid::Configuration::Split {
                    axis: if *vertical { Axis::Vertical } else { Axis::Horizontal },
                    ratio: ratio.clamp(0.1, 0.9),
                    a: Box::new(build(app, a)),
                    b: Box::new(build(app, b)),
                },
                SavedPanes::Pane { session, view, .. } => pane_grid::Configuration::Pane(Slot {
                    session: session.clone().filter(|id| app.session(id).is_some()),
                    view: view.clone().map(view_of_saved),
                }),
            }
        }
        fn leaves<'a>(saved: &'a SavedPanes, out: &mut Vec<&'a SavedPanes>) {
            match saved {
                SavedPanes::Split { a, b, .. } => {
                    leaves(a, out);
                    leaves(b, out);
                }
                leaf => out.push(leaf),
            }
        }
        fn order(node: &Node, out: &mut Vec<Pane>) {
            match node {
                Node::Split { a, b, .. } => {
                    order(a, out);
                    order(b, out);
                }
                Node::Pane(pane) => out.push(*pane),
            }
        }
        self.panes = pane_grid::State::with_configuration(build(self, &saved));
        self.grids.clear();
        let mut kept = Vec::new();
        leaves(&saved, &mut kept);
        let mut panes = Vec::new();
        order(self.panes.layout(), &mut panes);
        let mut focus = panes.first().copied();
        let mut tasks = Vec::new();
        for (pane, leaf) in panes.iter().zip(kept) {
            let SavedPanes::Pane { pinned, focused, document, .. } = leaf else { continue };
            if *pinned {
                self.layout.pinned = Some(*pane);
            }
            if *focused {
                focus = Some(*pane);
            }
            if let Some(id) = self.panes.get(*pane).and_then(|s| s.session.clone()) {
                self.focus = *pane;
                let grid = self.grid(*pane);
                self.attach(&id, grid);
                // The session's flags carry what this pane shows while it has the focus.
                if let Some(view) = self.panes.get(*pane).and_then(|s| s.view.clone()) {
                    tasks.push(self.set_view(&id, view));
                }
                tasks.push(self.reopen(document.clone()));
            }
        }
        if let Some(focus) = focus {
            self.focus = focus;
            let wanted =
                self.panes.get(focus).and_then(|s| Some((s.session.clone()?, s.view.clone())));
            if let Some((id, view)) = wanted {
                tasks.push(self.set_view(&id, view.unwrap_or(View::Terminal)));
            }
        }
        Task::batch(tasks)
    }

    /// The views of `id` in a pane's strip, after its own tab.
    pub(super) fn view_tab_row(
        &self,
        pane: Pane,
        id: &str,
        width: f32,
    ) -> Vec<Element<'_, Message>> {
        let views = self.view_tabs(id);
        if views.len() < 2 {
            return Vec::new();
        }
        let shown = self.pane_view(pane).filter(|(s, _)| s == id).map(|(_, v)| v);
        let compact = width < COMPACT_WIDTH;
        views
            .into_iter()
            .map(|v| self.view_tab(pane, id, v.clone(), shown.as_ref() == Some(&v), compact))
            .collect()
    }

    fn view_tab(
        &self,
        pane: Pane,
        id: &str,
        view: View,
        active: bool,
        compact: bool,
    ) -> Element<'_, Message> {
        let p = &self.palette;
        // The icon carries its own color, so it follows the tab's text color by hand.
        let tint = color(if active { p.text.primary } else { p.text.secondary });
        let mut label = row![crate::icons::icon(view.icon(), crate::icons::SMALL, tint)]
            .spacing(6)
            .align_y(iced::Alignment::Center);
        if !compact || active {
            label = label.push(text(view.title()).size(ty::SMALL).wrapping(text::Wrapping::None));
        }
        if view.closable() {
            let close = Message::Views(Msg::Close(id.to_string(), view.clone()));
            label = label.push(
                // As small as the session tabs' own close icon, so the strip keeps its height.
                container(
                    iced::widget::button(crate::icons::icon(
                        Icon::Close,
                        ty::MICRO,
                        color(p.text.tertiary),
                    ))
                    .padding([0, 4])
                    .on_press(close)
                    .style(move |_, status| iced::widget::button::Style {
                        background: fill(match status {
                            iced::widget::button::Status::Hovered => color(p.bg.hover),
                            _ => Color::TRANSPARENT,
                        }),
                        text_color: color(p.text.tertiary),
                        border: Border { radius: 3.0.into(), ..Border::default() },
                        ..iced::widget::button::Style::default()
                    }),
                )
                .id(iced::widget::Id::from(format!("view-close-{}", view.title()))),
            );
        }
        let tab = container(label).padding([4, 10]).style(move |_| container::Style {
            background: fill(color(if active { p.bg.base } else { p.bg.panel })),
            text_color: Some(color(if active { p.text.primary } else { p.text.secondary })),
            border: Border {
                color: color(if active { p.accent.default } else { p.border.subtle }),
                width: if active { 1.0 } else { 0.0 },
                radius: 4.0.into(),
            },
            ..container::Style::default()
        });
        let at = || (pane, id.to_string(), view.clone());
        let mut area = mouse_area(tab)
            .on_press(Message::Views(Msg::Press(pane, id.to_string(), view.clone())))
            .on_release(Message::Views(Msg::Release(pane, id.to_string(), view.clone())))
            .on_right_press(Message::Views(Msg::Menu(Some(at()))))
            .interaction(iced::mouse::Interaction::Pointer);
        if self.layout.drag.as_ref().is_some_and(|d| d.id == id && d.view == view && !d.out) {
            area = area.on_exit(Message::Views(Msg::Out));
        }
        if view.closable() {
            area = area.on_middle_press(Message::Views(Msg::Close(id.to_string(), view.clone())));
        }
        let tip = format!(
            "{} · arrastrala al borde de un panel para verla al lado, clic derecho para más",
            view.title()
        );
        hover_tip(area, tip_box_owned(tip, p), tooltip::Position::Bottom).into()
    }

    /// The tab's menu, where the pointer was.
    pub(super) fn views_menu_view(&self) -> Option<Element<'_, Message>> {
        let (pane, id, view, at) = self.layout.menu.clone()?;
        let p = &self.palette;
        let item = |label: &'static str, msg: Msg| -> Element<'_, Message> {
            container(flat_button(label, Some(Message::Views(msg)), p)).width(Length::Fill).into()
        };
        let mut list = column![
            item("Dividir a la derecha", Msg::Split(pane, id.clone(), view.clone(), Edge::Right)),
            item("Dividir a la izquierda", Msg::Split(pane, id.clone(), view.clone(), Edge::Left)),
        ];
        if self.panes.len() > 1 {
            list = list.push(item(
                "Abrir en el otro panel",
                Msg::Elsewhere(pane, id.clone(), view.clone()),
            ));
        }
        if view.closable() {
            list = list.push(item("Cerrar", Msg::Close(id, view)));
        }
        let menu = container(list.spacing(2).width(220))
            .padding(6)
            .style(move |_| super::shell::elevated(p));
        let size = super::window_size();
        let x = at.x.min((size.width - 230.0).max(0.0));
        let y = at.y.min((size.height - 160.0).max(0.0));
        let pinned = iced::widget::pin(iced::widget::opaque(menu)).x(x).y(y);
        Some(with_backdrop(pinned.into(), Message::Views(Msg::Menu(None))))
    }

    /// While a tab is dragged, the pane's left and right thirds split it and its middle shows
    /// the tab there.
    pub(super) fn drop_zones(&self, pane: Pane) -> Option<Element<'_, Message>> {
        self.layout.drag.as_ref().filter(|d| d.out)?;
        let p = &self.palette;
        let zone = |edge: Edge, portion: u16, words: &'static str| -> Element<'_, Message> {
            let lit = self.layout.hover == Some((pane, edge));
            let inside = match lit {
                true => container(text(words).size(ty::SMALL).color(color(p.text.primary)))
                    .center(Length::Fill),
                false => container(Space::new()).width(Length::Fill).height(Length::Fill),
            };
            let shaded = inside.style(move |_| container::Style {
                background: lit.then(|| {
                    let mut c = color(p.accent.default);
                    c.a = 0.18;
                    iced::Background::Color(c)
                }),
                border: Border {
                    color: if lit { color(p.accent.default) } else { Color::TRANSPARENT },
                    width: if lit { 2.0 } else { 0.0 },
                    radius: 4.0.into(),
                },
                ..container::Style::default()
            });
            container(
                mouse_area(shaded)
                    .on_enter(Message::Views(Msg::Hover(Some((pane, edge)))))
                    .on_release(Message::Views(Msg::Drop(pane, edge))),
            )
            .width(Length::FillPortion(portion))
            .height(Length::Fill)
            .into()
        };
        Some(
            row![
                zone(Edge::Left, 1, "A la izquierda"),
                zone(Edge::Center, 1, "En este panel"),
                zone(Edge::Right, 1, "A la derecha"),
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        )
    }

    /// The header's "Abrir al lado": what the pane shows, in the side pane.
    pub(super) fn beside_button(&self, pane: Pane) -> Element<'_, Message> {
        let p = &self.palette;
        let what = match self.artifacts.shown && self.viewer_pane() == Some(pane) {
            true => "este documento".to_string(),
            false => self.pane_view(pane).map(|(_, v)| v.title()).unwrap_or_default(),
        };
        let button = crate::controls::labelled(
            text("Abrir al lado").font(ty::UI).size(ty::BODY),
            crate::controls::Kind::Ghost,
            crate::controls::SMALL,
            Some(Message::Views(Msg::Beside(pane))),
            p,
        )
        .padding([0.0, 8.0]);
        let tip = format!("Abrir al lado: {what} en el otro panel (Ctrl+. w o)");
        hover_tip(
            container(button).id(beside_id(pane)),
            tip_box_owned(tip, p),
            tooltip::Position::Bottom,
        )
        .into()
    }

    /// The header's buttons for the panes: the split button with one pane, "Fijar" with several.
    pub(super) fn layout_buttons(&self, pane: Pane) -> Element<'_, Message> {
        let p = &self.palette;
        if self.panes.len() < 2 {
            return hover_tip(
                icon_flat(Icon::Columns, Some(Message::Views(Msg::SplitMain)), p),
                tip_box("Dividir: dos paneles activos lado a lado (Ctrl+\\)", p),
                tooltip::Position::Bottom,
            )
            .into();
        }
        let pinned = self.layout.pinned == Some(pane);
        let label: Element<'_, Message> = match pinned {
            true => crate::controls::with_icon(
                Icon::Pin,
                color(p.accent.default),
                text("Fijado").font(ty::UI).size(ty::BODY),
            ),
            false => text("Fijar").font(ty::UI).size(ty::BODY).into(),
        };
        let tip = match pinned {
            true => "Soltar este panel: la lista vuelve a abrir aquí",
            false => {
                "Fijar este panel: la lista, Ctrl+K y los atajos abren las sesiones en el otro"
            }
        };
        let pin = hover_tip(
            crate::controls::labelled(
                label,
                crate::controls::Kind::Ghost,
                crate::controls::SMALL,
                Some(Message::Views(Msg::Pin(pane))),
                p,
            )
            .padding([0.0, 8.0]),
            tip_box(tip, p),
            tooltip::Position::Bottom,
        );
        pin.into()
    }

    /// The button that closes `pane` while there are several; its session keeps running.
    pub(super) fn close_pane_button(&self, pane: Pane) -> Option<Element<'_, Message>> {
        if self.panes.len() < 2 {
            return None;
        }
        let p = &self.palette;
        let close =
            container(icon_flat(Icon::Close, Some(Message::Views(Msg::ClosePane(pane))), p))
                .id(close_pane_id(pane));
        let tip = tip_box("Cerrar este panel: la sesión sigue abierta (Ctrl+. w q)", p);
        Some(hover_tip(close, tip, tooltip::Position::Bottom).into())
    }
}

/// A view as `window.json` keeps it; the terminal, every session's default, is not kept.
fn saved_view(view: &View) -> Option<SavedView> {
    Some(match view {
        View::Terminal => return None,
        View::Chat => SavedView::Chat,
        View::Code => SavedView::Code,
        View::Commits => SavedView::Commits,
        View::Artifacts => SavedView::Artifacts,
        View::Review(base) => SavedView::Review { base: base.clone() },
    })
}

fn view_of_saved(view: SavedView) -> View {
    match view {
        SavedView::Chat => View::Chat,
        SavedView::Code => View::Code,
        SavedView::Commits => View::Commits,
        SavedView::Artifacts => View::Artifacts,
        SavedView::Review { base } => View::Review(base),
    }
}

/// The id of the header's "Abrir al lado" of `pane`.
pub(super) fn beside_id(pane: Pane) -> iced::widget::Id {
    iced::widget::Id::from(format!("pane-beside-{pane:?}"))
}

/// The id of `pane`'s close button, in its header or in the empty pane.
pub(super) fn close_pane_id(pane: Pane) -> iced::widget::Id {
    iced::widget::Id::from(format!("pane-close-{pane:?}"))
}
