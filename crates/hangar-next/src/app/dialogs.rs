//! The window's dialogs and popovers beyond the sidebar: "Nueva sesión", "Nuevo worktree",
//! the confirmation and warning boxes, the bell's list, panel mode, full screen,
//! the lid switch and the F8 dictation pill. Their words and choices come from
//! `crate::dialogs` and `crate::notices`, which are tested on plain data.

use crate::typography as ty;
use hangar_core::status::State;
use hangar_core::view;
use iced::widget::pane_grid::Pane;
use iced::widget::{
    Space, button, column, container, opaque, pin, row, scrollable, text, text_input, tooltip,
};
use iced::{Border, Element, Length, Size, Task};
use std::path::PathBuf;

use super::overlays::{hint, modal, modal_keeping, row_button};
use super::shell::{elevated, fill, flat_button, hover_tip, icon_flat, icon_toggle, tip_box_owned};
use super::{
    App, Ask, Confirm, Confirmed, Message, Overlay, Pending, QuickWorktree, UI_MEDIUM, UI_STRONG,
    color, now_ms, state_color,
};
use crate::cards;
#[cfg(not(test))]
use crate::chat::attach;
use crate::chat::attach::Dialog;
use crate::chat::clock;
use crate::controls;
use crate::dialogs;
use crate::icons::{self, Icon};
use crate::terminal_view::{MONO, SYMBOLS};
use crate::tokens::Theme as Palette;

#[cfg(test)]
thread_local! {
    /// The system dialogs tests asked for, so none opens.
    pub(super) static DIALOGS: std::cell::RefCell<Vec<Dialog>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The mark before an unread entry of the bell list.
pub(super) const UNREAD_DOT: &str = "•";

/// The smallest width the window comes back to from panel mode.
const PANEL_RESTORE_MIN: f32 = 900.0;

fn focus(id: &'static str) -> Task<Message> {
    iced::widget::operation::focus(iced::widget::Id::new(id))
}

fn destructive<'a>(label: String, message: Message, p: &'a Palette) -> Element<'a, Message> {
    let label = text(label).size(ty::BODY);
    controls::labelled(label, controls::Kind::Danger, controls::DEFAULT, Some(message), p).into()
}

pub(super) fn plain<'a>(
    label: &'a str,
    message: Option<Message>,
    p: &'a Palette,
) -> Element<'a, Message> {
    let label = text(label).size(ty::BODY);
    controls::labelled(label, controls::Kind::Secondary, controls::DEFAULT, message, p).into()
}

impl App {
    /// "Nueva sesión": every worktree of every repo, searchable.
    pub(super) fn open_picker(&mut self) -> Task<Message> {
        self.overlay = Overlay::Picker { needle: String::new() };
        self.menu = None;
        self.options = false;
        let folders = dialogs::picker(&self.slow.repos, "")
            .into_iter()
            .flat_map(|group| group.rows.into_iter().map(|(path, _)| path))
            .collect();
        Task::batch([focus("picker"), self.offer_accounts(folders)])
    }

    /// Reads the accounts a box creating a session offers, with none chosen, and the profile
    /// the folder rules give each of `folders` on a thread, since that runs git.
    pub(super) fn offer_accounts(&mut self, folders: Vec<PathBuf>) -> Task<Message> {
        self.accounts = (self.read_accounts)();
        self.account = None;
        let folders: Vec<PathBuf> =
            folders.into_iter().filter(|f| !self.folder_profiles.contains_key(f)).collect();
        if self.accounts.is_empty() || folders.is_empty() {
            return Task::none();
        }
        let read = self.read_folder_profiles;
        super::background(move || Message::FolderProfiles(read(folders)))
    }

    /// The profile he chose in the open box; `None` leaves the account to the folder rules.
    pub(super) fn chosen_profile(&self) -> Option<String> {
        self.account.and_then(|at| self.accounts.get(at)).cloned()
    }

    /// The chip lit in "Abrir con otra cuenta…" for a session in `folder`: his choice, else the
    /// first account that is not the one its folder rules give, once read.
    pub(super) fn lit_other(&self, folder: Option<&std::path::Path>) -> Option<usize> {
        self.account.or_else(|| {
            let profile = self.folder_profiles.get(folder?)?;
            self.accounts.iter().position(|name| name != profile)
        })
    }

    /// The chip lit for a session in `folder`: his choice, else the account its folder rules
    /// give, once read.
    pub(super) fn lit_account(&self, folder: Option<&std::path::Path>) -> Option<usize> {
        self.account.or_else(|| {
            let profile = self.folder_profiles.get(folder?)?;
            self.accounts.iter().position(|name| name == profile)
        })
    }

    /// "Nuevo worktree", with the project of the session on screen already chosen.
    pub(super) fn open_quick_worktree(&mut self, chosen: Option<PathBuf>) -> Task<Message> {
        let chosen =
            chosen.or_else(|| self.focused().and_then(|id| self.card(id)).and_then(|c| c.repo));
        self.overlay = Overlay::Worktree(QuickWorktree { chosen, ..QuickWorktree::default() });
        self.menu = None;
        self.options = false;
        let repos = self.local.settings.repos.clone();
        Task::batch([focus("worktree-search"), self.offer_accounts(repos)])
    }

    /// "Crear worktree" with what the dialog holds: an empty name becomes a dated one that is
    /// not taken, read off the window's thread since it asks git.
    pub(super) fn create_worktree(&mut self) -> Task<Message> {
        let workspaces = self.local.settings.workspaces_dir.clone();
        let account = self.chosen_profile();
        let Overlay::Worktree(quick) = &mut self.overlay else { return Task::none() };
        if quick.busy {
            return Task::none();
        }
        match dialogs::quick_worktree(quick.chosen.as_deref(), &quick.name) {
            Err(e) => quick.error = Some(e.into()),
            Ok((repo, branch)) => {
                quick.busy = true;
                quick.error = Some("Creando…".into());
                return match branch {
                    Some(branch) => self.request_worktree(repo, branch, account),
                    None => super::background(move || {
                        let dated = dialogs::dated_branch(clock::local(now_ms() as i64 / 1000));
                        let free = hangar_core::git::free_branch_name(&repo, &workspaces, &dated);
                        Message::WorktreeNamed(repo, free, account)
                    }),
                };
            }
        }
        Task::none()
    }

    pub(super) fn request_worktree(
        &mut self,
        repo: PathBuf,
        branch: String,
        account: Option<String>,
    ) -> Task<Message> {
        match self.daemon() {
            Some(link) => {
                let id = link.new_worktree(repo, &branch, account.as_deref());
                self.pending.insert(id, Pending::Worktree);
            }
            None => {
                if let Overlay::Worktree(quick) = &mut self.overlay {
                    quick.busy = false;
                    quick.error = Some("Sin conexión con hangard".into());
                }
            }
        }
        Task::none()
    }

    /// Opens a session in `folder`, on the profile `account` when he chose one, and puts it
    /// on screen once the daemon lists it.
    pub(super) fn open_in(&mut self, folder: PathBuf, account: Option<String>) {
        if let Some(link) = self.daemon() {
            let id = link.new_session(folder, None, account.as_deref(), false);
            self.pending.insert(id, Pending::Show);
        }
    }

    /// "+" of a tab strip: Claude Code with the config's command; the other agents and an
    /// empty terminal need hangard to run another command, which it does not take yet.
    pub(super) fn new_tab(&mut self, folder: PathBuf, pane: Pane, what: dialogs::NewTab) {
        if let Some(link) = self.daemon() {
            let id = link.new_tab(folder, dialogs::run_for(what));
            self.pending.insert(id, Pending::ShowIn(pane));
        }
    }

    /// The "+" menu of a tab strip, where it was pressed.
    pub(super) fn plus_menu_view(&self) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let (folder, pane, at) = self.plus_menu.as_ref()?;
        let mut items = column![].spacing(2);
        for (what, label) in dialogs::new_tab_choices() {
            let line = text(label).size(ty::BODY);
            let message = Message::NewTab(folder.clone(), *pane, what);
            items = items.push(row_button(line.into(), false, message, p));
        }
        let entries = dialogs::new_tab_choices().len();
        let panel = container(items).padding(6).width(240).style(move |_| elevated(p));
        let at = super::fit_in_window(*at, 240.0, super::menu_height(entries));
        let menu = pin(opaque(panel)).x(at.x).y(at.y);
        Some(super::shell::with_backdrop(menu.into(), Message::PlusMenu(None)))
    }

    /// The daemon's answer to a request the window waits for.
    pub(super) fn answered(&mut self, pending: Pending, ok: bool, message: String) {
        match (pending, ok) {
            (Pending::Show | Pending::Chat, true) => self.show_when_listed(message),
            (Pending::ShowIn(pane), true) => {
                if self.panes.get(pane).is_some() {
                    self.focus = pane;
                }
                self.show_when_listed(message);
            }
            (Pending::Worktree, true) => {
                if matches!(self.overlay, Overlay::Worktree(_)) {
                    self.overlay = Overlay::None;
                }
                self.show_when_listed(message);
            }
            (Pending::Worktree, false) => match &mut self.overlay {
                Overlay::Worktree(quick) => {
                    quick.busy = false;
                    quick.error = Some(message);
                }
                _ => self.warn(message),
            },
            // git's own words, as the GTK window shows them, when it said anything.
            (Pending::Remove, true) if message.trim().is_empty() => {}
            (Pending::Remove | Pending::Chat, _) => self.warn(message),
            (Pending::Show | Pending::ShowIn(_) | Pending::Mark, false) => self.set_notice(message),
            (Pending::Mark | Pending::Lid, true) => {}
            (Pending::Lid, false) => {
                self.set_notice(dialogs::lid_error_tip(&message));
                self.lid_error = Some(message);
            }
        }
    }

    /// Puts `id` on screen now, or as soon as the daemon's list names it.
    pub(super) fn show_when_listed(&mut self, id: String) {
        match self.session(&id).is_some() {
            true => self.show(id),
            false => self.want_show = Some(id),
        }
    }

    pub(super) fn warn(&mut self, message: String) {
        self.peek = None;
        self.overlay = Overlay::Warn(message);
    }

    /// "Borrar el worktree…": refused for a folder of no known repo and for the main
    /// checkout; otherwise git is asked what would be lost before the question.
    pub(super) fn delete_ask(&mut self, id: String) -> Task<Message> {
        self.menu = None;
        let Some(card) = self.card(&id) else { return Task::none() };
        let is_main = card.principal
            || self
                .slow
                .repos
                .iter()
                .flat_map(|r| &r.worktrees)
                .any(|wt| wt.path == card.folder && wt.is_main);
        if let Some(why) = dialogs::delete_refusal(card.repo.is_some(), is_main) {
            self.warn(why.to_string());
            return Task::none();
        }
        let folder = card.folder.clone();
        super::background(move || {
            let warning = match hangar_core::git::pending_work(&folder) {
                Ok(work) => work.warning(),
                Err(e) => Some(format!("No pude revisar si hay trabajo sin subir: {e:#}")),
            };
            Message::DeleteReady(id, warning)
        })
    }

    pub(super) fn delete_ready(&mut self, id: String, warning: Option<String>) {
        let Some(card) = self.card(&id) else { return };
        let sessions = self.snapshot.sessions.iter().filter(|s| s.folder == card.folder).count();
        let message =
            dialogs::delete_question(&card.project, &card.branch_name, &card.folder, sessions);
        self.peek = None;
        self.overlay = Overlay::Confirm(Confirm {
            message,
            warning,
            action: "Borrar el worktree".into(),
            then: Confirmed::DeleteWorktree(id),
        });
    }

    /// The tabs `victims` close; with agents among them, as every tab here is, it asks first.
    pub(super) fn close_tabs(&mut self, victims: Vec<String>) {
        self.menu = None;
        let names: Vec<String> =
            victims.iter().filter_map(|id| self.card(id)).map(|c| c.title).collect();
        if names.is_empty() {
            return;
        }
        let ask = dialogs::closing_agents(&names);
        self.peek = None;
        self.overlay = Overlay::Confirm(Confirm {
            message: format!("{}\n\n{}", ask.question, ask.detail),
            warning: None,
            action: ask.everything,
            then: Confirmed::CloseSessions(victims),
        });
    }

    pub(super) fn confirmed(&mut self, then: Confirmed) {
        self.overlay = Overlay::None;
        match then {
            Confirmed::DeleteWorktree(id) => {
                if let Some(link) = self.daemon() {
                    let request = link.remove_worktree(&id);
                    self.pending.insert(request, Pending::Remove);
                }
            }
            Confirmed::CloseSessions(ids) => {
                for id in ids {
                    self.send(|l| l.close(&id));
                }
            }
        }
    }

    /// Opens the system's own dialog off the window's thread; `done` turns the answer into a
    /// message. Tests record the dialog asked for in [`DIALOGS`] instead of opening one.
    fn system_dialog(
        &mut self,
        kind: Dialog,
        title: &'static str,
        done: impl FnOnce(Result<Option<PathBuf>, String>) -> Message + Send + 'static,
    ) -> Task<Message> {
        self.prompt_note = Some("Esperando lo que elijas en la ventana del sistema…".into());
        #[cfg(test)]
        {
            let _ = (title, done);
            DIALOGS.with(|d| d.borrow_mut().push(kind));
            Task::none()
        }
        #[cfg(not(test))]
        super::background(move || done(attach::pick(&kind, title)))
    }

    /// "Elegir imagen…" in a project's icon box.
    pub(super) fn pick_logo(&mut self, repo: PathBuf) -> Task<Message> {
        self.system_dialog(Dialog::Image, "Elegí el logo del proyecto", move |picked| {
            Message::LogoPicked(repo, picked)
        })
    }

    /// A chosen picture is checked and kept as the logo off the window's thread.
    pub(super) fn logo_picked(
        &mut self,
        repo: PathBuf,
        picked: Result<Option<PathBuf>, String>,
    ) -> Task<Message> {
        match picked {
            Ok(Some(image)) => {
                self.prompt_note = Some("Guardando el logo…".into());
                super::background(move || {
                    let saved = hangar_core::logo::install(&repo, &image);
                    Message::LogoSaved(repo, saved)
                })
            }
            // Cancelling is an answer: the box stays as it was.
            Ok(None) => {
                self.prompt_note = None;
                Task::none()
            }
            Err(why) => {
                self.prompt_note = Some(why);
                Task::none()
            }
        }
    }

    /// The logo is saved through the daemon and the box closes, or it says why the picture
    /// was refused.
    pub(super) fn logo_saved(&mut self, repo: PathBuf, saved: Result<PathBuf, String>) {
        let asking =
            matches!(&self.overlay, Overlay::Prompt { ask: Ask::Icon(r, _), .. } if *r == repo);
        match saved {
            Ok(logo) => {
                let mut unused = None;
                self.save(|c| unused = c.apply_icon(&repo, "", Some(logo)));
                if let Some(unused) = unused {
                    hangar_core::logo::remove(&hangar_core::logo::dir(), &unused);
                }
                if asking {
                    self.overlay = Overlay::None;
                }
                self.prompt_note = None;
                self.set_notice(format!("logo de {} cambiado", hangar_core::git::repo_name(&repo)));
            }
            Err(why) if asking => self.prompt_note = Some(why),
            Err(why) => self.set_notice(why),
        }
    }

    /// "Quitar el logo": the chosen picture goes; the emoji or letters stay.
    pub(super) fn clear_logo(&mut self, repo: PathBuf) {
        let mut gone = None;
        self.save(|c| gone = c.logos.remove(&repo));
        if let Some(gone) = gone {
            hangar_core::logo::remove(&hangar_core::logo::dir(), &gone);
        }
        self.prompt_note = None;
    }

    /// The folder dialog behind "+ repo", opening where his repositories live.
    pub(super) fn pick_repo(&mut self, back: bool) -> Task<Message> {
        let start = self
            .local
            .settings
            .repos
            .first()
            .and_then(|r| r.parent().map(PathBuf::from))
            .unwrap_or_else(hangar_core::config::home);
        let kind = Dialog::Folder(Some(start));
        self.system_dialog(kind, "Elegí la carpeta del repositorio", move |picked| {
            Message::RepoPicked(back, picked)
        })
    }

    /// A chosen folder joins the list as if typed; a cancel leaves the box to type a path.
    pub(super) fn repo_picked(
        &mut self,
        back: bool,
        picked: Result<Option<PathBuf>, String>,
    ) -> Task<Message> {
        let asking = matches!(&self.overlay, Overlay::Prompt { ask: Ask::AddRepo(_), .. });
        match picked {
            Ok(Some(folder)) => {
                if asking {
                    self.overlay = Overlay::None;
                }
                self.prompt_note = None;
                self.add_repo(&folder.to_string_lossy(), back)
            }
            Ok(None) => {
                self.prompt_note = None;
                Task::none()
            }
            Err(why) => {
                self.prompt_note = Some(why);
                Task::none()
            }
        }
    }

    /// "Marcar como": the next hook overrides every state but the pause, which sticks.
    pub(super) fn mark_state(&mut self, id: String, state: State) {
        self.menu = None;
        // Shown at once, and over the transcript's footer, until something new is said.
        self.local.marked.insert(id.clone(), (state, super::now_ms()));
        self.save_marks();
        self.reorder(true);
        if let Some(link) = self.daemon() {
            let request = link.mark_state(&id, state.slug());
            self.pending.insert(request, Pending::Mark);
        }
    }

    /// "+ agregar proyecto" and "+ repo": a folder with a `.git` joins the list, saved through
    /// the daemon; the quick worktree comes back with it chosen when it asked.
    pub(super) fn add_repo(&mut self, typed: &str, back: bool) -> Task<Message> {
        if typed.is_empty() {
            return match back {
                true => self.open_quick_worktree(None),
                false => Task::none(),
            };
        }
        let path = std::path::absolute(typed).unwrap_or_else(|_| PathBuf::from(typed));
        let Some(mut config) = self.config.clone() else {
            self.set_notice("Todavía no leí la config: no hay qué guardar");
            return Task::none();
        };
        if let Err(why) = config.add_repo(&path) {
            self.warn(why);
            return Task::none();
        }
        self.save(|c| c.repos = config.repos.clone());
        match back {
            true => self.open_quick_worktree(Some(path)),
            false => Task::none(),
        }
    }

    /// Ctrl+Shift+M: the window shrinks to the session list and comes back as it was,
    /// maximized again when it was.
    pub(super) fn toggle_panel(&mut self) -> Task<Message> {
        if let Some((maximized, size)) = self.panel.take() {
            return iced::window::latest().and_then(move |id| {
                let back = Size::new(size.width.max(PANEL_RESTORE_MIN), size.height);
                let restore = iced::window::resize(id, back);
                match maximized {
                    true => restore.chain(iced::window::maximize(id, true)),
                    false => restore,
                }
            });
        }
        iced::window::latest().and_then(|id| {
            iced::window::is_maximized(id).then(move |maximized| {
                iced::window::size(id).map(move |size| Message::PanelEnter(id, maximized, size))
            })
        })
    }

    pub(super) fn panel_enter(
        &mut self,
        id: iced::window::Id,
        maximized: bool,
        size: Size,
    ) -> Task<Message> {
        self.panel = Some((maximized, size));
        self.sidebar = true;
        self.context_open = false;
        // A maximized window ignores a resize, so it comes out of maximized first.
        iced::window::maximize(id, false)
            .chain(iced::window::resize(id, Size::new(self.sidebar_width, size.height)))
    }

    /// F11: from the window's own mode, so leaving full screen another way (the desktop's
    /// own keys, a maximize) never leaves the next F11 doing nothing.
    pub(super) fn toggle_full_screen(&mut self) -> Task<Message> {
        self.full_screen = !self.full_screen;
        iced::window::latest().and_then(move |id| {
            iced::window::mode(id).then(move |now| iced::window::set_mode(id, flipped(now)))
        })
    }

    /// "☕": hangard holds the machine awake, so the hold outlives this window while agents
    /// work; the session list says whether it is on.
    pub(super) fn toggle_lid(&mut self) -> Task<Message> {
        self.lid_error = None;
        let on = !self.snapshot.lid;
        if let Some(link) = self.daemon() {
            let request = link.set_lid(on);
            self.pending.insert(request, Pending::Lid);
        }
        Task::none()
    }

    /// Where F8's words land: the bandeja's reply, the open hover card's, the conversation's
    /// box, or the terminal of the session on screen.
    pub(super) fn dictation_target(&self) -> Option<super::Spoken> {
        use super::Spoken;
        if matches!(self.overlay, Overlay::Bandeja { .. }) {
            return Some(Spoken::Bandeja);
        }
        if let Some(peek) = self.peek.as_ref().filter(|p| p.open) {
            return Some(Spoken::Peek(peek.id.clone()));
        }
        let id = self.focused()?.to_string();
        Some(match self.chat_on(&id) {
            true => Spoken::Chat(id),
            false => Spoken::Terminal(id),
        })
    }

    /// The bell's list, newest first; a click goes there and marks it read.
    pub(super) fn bell_view(&self) -> Option<Element<'_, Message>> {
        if !self.bell_open {
            return None;
        }
        let p = &self.palette;
        let header = row![
            text("Notificaciones").font(UI_MEDIUM).size(ty::SMALL).color(color(p.text.tertiary)),
            Space::new().width(Length::Fill),
            flat_button("Marcar leídas", Some(Message::BellReadAll), p),
            flat_button("Vaciar", Some(Message::BellClear), p),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        let mut list = column![].spacing(2);
        if self.inbox.is_empty() {
            list = list.push(text("Nada por ahora").size(ty::BODY).color(color(p.text.tertiary)));
        }
        let now = now_ms();
        for item in self.inbox.items() {
            let weight = if item.read { iced::font::Weight::Normal } else { UI_STRONG.weight };
            // Unread is a dot too, not only the weight (N13); the whole summary is the tooltip.
            let unread = text(if item.read { " " } else { UNREAD_DOT })
                .size(ty::HEADING)
                .color(color(p.accent.default));
            let summary = text(item.summary())
                .size(ty::BODY)
                .font(iced::Font { weight, ..super::UI })
                .wrapping(text::Wrapping::None);
            let summary = hover_tip(
                summary,
                tip_box_owned(item.summary(), p),
                iced::widget::tooltip::Position::Bottom,
            );
            let line = row![
                unread,
                text(item.state.dot()).font(SYMBOLS).size(12).color(state_color(p, item.state)),
                column![
                    summary,
                    text(format!(
                        "{} · {}",
                        item.project,
                        view::humanize_age(now.saturating_sub(item.at_ms))
                    ))
                    .size(ty::MICRO)
                    .color(color(p.text.tertiary)),
                ]
                .spacing(1),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center);
            list = list.push(row_button(line.into(), false, Message::BellGo(item.pane.clone()), p));
        }
        let body = column![header, scrollable(list).height(Length::Shrink)].spacing(8);
        let panel =
            container(body).padding(10).width(340).max_height(460.0).style(move |_| elevated(p));
        let placed = container(opaque(panel)).align_right(Length::Fill).padding([38, 12]);
        Some(super::shell::with_backdrop(placed.into(), Message::Bell(false)))
    }

    pub(super) fn picker_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Picker { needle } = &self.overlay else { return Space::new().into() };
        let groups = dialogs::picker(&self.slow.repos, needle);
        let mut list = column![].spacing(2);
        for (at, group) in groups.iter().enumerate() {
            let header = row![
                text(group.name.clone()).font(UI_STRONG).size(ty::BODY),
                Space::new().width(Length::Fill),
                flat_button(
                    "+ worktree",
                    Some(Message::Ask(Ask::NewBranch(group.repo.clone()))),
                    p
                ),
            ]
            .align_y(iced::Alignment::Center);
            list = list.push(container(header).padding(iced::Padding {
                top: if at == 0 { 0.0 } else { 8.0 },
                ..iced::Padding::from([0, 6])
            }));
            for (path, label) in &group.rows {
                let line =
                    text(label.clone()).font(MONO).size(ty::SMALL).wrapping(text::Wrapping::None);
                list =
                    list.push(row_button(line.into(), false, Message::PickerOpen(path.clone()), p));
            }
        }
        if self.slow.repos.is_empty() {
            list = list.push(no_repos(Message::Ask(Ask::AddRepo(false)), p));
        } else if groups.is_empty() {
            list = list.push(
                text("Ningún worktree coincide").size(ty::BODY).color(color(p.text.tertiary)),
            );
        }
        let footer = row![
            hint("Esc cierra", p),
            Space::new().width(Length::Fill),
            flat_button("+ repo", Some(Message::Ask(Ask::AddRepo(false))), p),
        ]
        .align_y(iced::Alignment::Center);
        // Lit for the folder Enter opens, the first one listed.
        let first = groups.iter().find_map(|g| g.rows.first()).map(|(path, _)| path.as_path());
        let mut content = column![
            text("Nueva sesión").font(UI_STRONG).size(ty::READ),
            text_input("Filtrar por proyecto, carpeta o rama", needle)
                .id(iced::widget::Id::new("picker"))
                .on_input(Message::PickerInput)
                .on_submit(Message::PickerFirst)
                .size(ty::READ)
                .padding([8, 10])
                .style(move |_, status| controls::input(p, status)),
        ]
        .spacing(10);
        if let Some(chips) = self.account_choices(self.lit_account(first)) {
            content = content.push(chips);
        }
        let content = content.push(scrollable(list).height(420)).push(footer);
        modal(content.into(), 620.0, p)
    }

    pub(super) fn worktree_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Worktree(quick) = &self.overlay else { return Space::new().into() };
        let header = row![
            text("Proyecto").font(UI_MEDIUM).size(ty::SMALL).color(color(p.text.tertiary)),
            Space::new().width(Length::Fill),
            flat_button("+ agregar proyecto", Some(Message::Ask(Ask::AddRepo(true))), p),
        ]
        .align_y(iced::Alignment::Center);
        let mut list = column![].spacing(2);
        for repo in dialogs::projects(&self.local.settings.repos, &quick.needle) {
            let name = hangar_core::git::repo_name(&repo);
            let icon = self
                .local
                .settings
                .icons
                .get(&repo)
                .map(|i| i.trim().to_string())
                .filter(|i| !i.is_empty())
                .unwrap_or_else(|| cards::initials(&name));
            let line = row![
                text(icon).font(UI_STRONG).size(ty::SMALL).color(color(p.accent.default)).width(28),
                text(name).size(ty::BODY),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center);
            let on = quick.chosen.as_ref() == Some(&repo);
            list = list.push(row_button(line.into(), on, Message::WorktreeChoose(repo), p));
        }
        if self.local.settings.repos.is_empty() {
            list = list.push(no_repos(Message::Ask(Ask::AddRepo(true)), p));
        } else if dialogs::projects(&self.local.settings.repos, &quick.needle).is_empty() {
            list = list.push(
                text("Ningún proyecto coincide").size(ty::BODY).color(color(p.text.tertiary)),
            );
        }
        let ready = quick.chosen.is_some() && !quick.busy;
        let create = plain("Crear worktree", ready.then_some(Message::WorktreeCreate), p);
        let mut content = column![
            text("Nuevo worktree").font(UI_STRONG).size(ty::READ),
            header,
            text_input("Buscar proyecto", &quick.needle)
                .id(iced::widget::Id::new("worktree-search"))
                .on_input(Message::WorktreeSearch)
                .on_submit(Message::WorktreeCreate)
                .size(ty::READ)
                .padding([8, 10])
                .style(move |_, status| controls::input(p, status)),
            scrollable(list).height(300),
            text_input("Rama o ticket, por ejemplo ED-1965 (opcional)", &quick.name)
                .on_input(Message::WorktreeName)
                .on_submit(Message::WorktreeCreate)
                .size(ty::READ)
                .padding([8, 10])
                .style(move |_, status| controls::input(p, status)),
        ]
        .spacing(10);
        if let Some(chips) = self.account_choices(self.lit_account(quick.chosen.as_deref())) {
            content = content.push(chips);
        }
        if let Some(error) = &quick.error {
            let shade = if quick.busy { p.text.secondary } else { p.status.danger };
            content = content.push(text(error.clone()).size(ty::SMALL).color(color(shade)));
        }
        content = content.push(
            row![hint("Enter crea · Esc cancela", p), Space::new().width(Length::Fill), create]
                .align_y(iced::Alignment::Center),
        );
        modal_keeping(content.into(), 540.0, p)
    }

    pub(super) fn confirm_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Confirm(confirm) = &self.overlay else { return Space::new().into() };
        let mut content = column![
            text("Confirmar").font(UI_STRONG).size(ty::READ),
            text(confirm.message.clone()).size(ty::BODY),
        ]
        .spacing(12);
        if let Some(warning) = &confirm.warning {
            content =
                content.push(text(warning.clone()).size(ty::BODY).color(color(p.status.danger)));
        }
        content = content.push(
            row![
                hint("Esc cancela", p),
                Space::new().width(Length::Fill),
                plain("Cancelar", Some(Message::CloseOverlay), p),
                destructive(confirm.action.clone(), Message::Confirmed(confirm.then.clone()), p),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
        modal(content.into(), 520.0, p)
    }

    pub(super) fn warn_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Warn(message) = &self.overlay else { return Space::new().into() };
        let content = column![
            text("Hangar").font(UI_STRONG).size(ty::READ),
            text(message.clone()).size(ty::BODY),
            row![
                hint("Enter o Esc cierra", p),
                Space::new().width(Length::Fill),
                plain("Entendido", Some(Message::CloseOverlay), p)
            ]
            .align_y(iced::Alignment::Center),
        ]
        .spacing(12);
        modal(content.into(), 480.0, p)
    }

    /// While F8 is held: that it listens, for how long and where the words go.
    pub(super) fn dictation_pill(&self) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let dictation = self.dictation.as_ref().filter(|d| d.held)?;
        let seconds = now_ms().saturating_sub(dictation.started_ms) / 1000;
        let said = format!(
            "Escuchando · {}:{:02} · {} · Esc cancela",
            seconds / 60,
            seconds % 60,
            dictation.target.place()
        );
        let pill = container(
            row![
                text("●").font(SYMBOLS).size(11).color(color(p.status.danger)),
                text(said).size(ty::BODY),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        )
        .padding([6, 14])
        .style(move |_| container::Style {
            background: fill(color(p.bg.elevated)),
            border: Border { color: color(p.border.default), width: 1.0, radius: 16.0.into() },
            ..container::Style::default()
        });
        Some(container(pill).center_x(Length::Fill).align_bottom(Length::Fill).padding(40).into())
    }

    /// The top bar's own buttons: the sidebar and panel toggles, the bell and the lid switch.
    pub(super) fn window_buttons(&self) -> (Element<'_, Message>, Element<'_, Message>) {
        let p = &self.palette;
        let sidebar_tip = match self.sidebar {
            true => "Ocultar el panel de sesiones (Ctrl+B)",
            false => "Mostrar el panel de sesiones (Ctrl+B)",
        };
        let (panel_glyph, panel_tip) = match self.panel {
            Some(_) => (Icon::PanelLeftOpen, "Salir del modo panel (Ctrl+Shift+M)"),
            None => (
                Icon::PanelLeftClose,
                "Modo panel: solo la lista, para vivir al lado del editor (Ctrl+Shift+M)",
            ),
        };
        let left = row![
            tipped(
                icon_flat(Icon::Menu, Some(Message::Run(crate::keymap::Action::ToggleSidebar)), p),
                sidebar_tip.into(),
                p
            ),
            tipped(
                icon_flat(panel_glyph, Some(Message::Run(crate::keymap::Action::PanelMode)), p),
                panel_tip.into(),
                p
            ),
        ]
        .spacing(2);
        let mut right = row![].spacing(4).align_y(iced::Alignment::Center);
        if let Some(label) = crate::notices::bell_label(&self.inbox) {
            let unread = self.inbox.unread() > 0;
            let shade = color(if unread { p.state.needs } else { p.text.secondary });
            let mut shown = row![icons::icon(Icon::Bell, icons::SIZE, shade)]
                .spacing(4)
                .align_y(iced::Alignment::Center);
            if !label.is_empty() {
                shown = shown.push(text(label).size(ty::SMALL).font(UI_MEDIUM).color(shade));
            }
            let bell = button(container(shown).center_y(Length::Fill))
                .padding([0, 6])
                .height(controls::SMALL)
                .on_press(Message::Bell(!self.bell_open))
                .style(move |_, status| controls::ghost_on(p, self.bell_open, status));
            right = right.push(tipped(bell.into(), "Notificaciones (Ctrl+Shift+I)".into(), p));
        }
        let on = self.snapshot.lid;
        let lid_tip = match (&self.lid_error, on) {
            (Some(e), _) => dialogs::lid_error_tip(e),
            (None, true) => dialogs::LID_ON_TIP.to_string(),
            (None, false) => dialogs::LID_OFF_TIP.to_string(),
        };
        let lid =
            icon_toggle(Icon::Coffee, on, Some(Message::Run(crate::keymap::Action::LidSwitch)), p);
        right = right.push(tipped(lid, lid_tip, p));
        (left.into(), right.into())
    }
}

/// What a dialog that lists repositories says before there is any: why it is empty and the
/// button that fixes it.
fn no_repos(add: Message, p: &Palette) -> Element<'_, Message> {
    column![
        text("Todavía no agregaste ningún repo").font(UI_STRONG).size(ty::BODY),
        text("Agregá la carpeta de un repositorio de git para abrir sesiones en él.")
            .size(ty::SMALL)
            .color(color(p.text.tertiary)),
        flat_button("+ repo", Some(add), p),
    ]
    .spacing(6)
    .padding([12, 6])
    .into()
}

fn tipped<'a>(content: Element<'a, Message>, tip: String, p: &'a Palette) -> Element<'a, Message> {
    hover_tip(content, tip_box_owned(tip, p), tooltip::Position::Bottom).into()
}

/// The mode F11 switches to from `now`: full screen and back to a window.
pub(super) fn flipped(now: iced::window::Mode) -> iced::window::Mode {
    match now {
        iced::window::Mode::Fullscreen => iced::window::Mode::Windowed,
        _ => iced::window::Mode::Fullscreen,
    }
}
