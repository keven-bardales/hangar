//! The window's side of the code view (`crate::ide`): which session it opens for, the keys it
//! takes first, its messages, and the `--view code:<what>` scripts for screenshots.

use iced::keyboard;
use iced::{Element, Task};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{App, Message};
use crate::ide::{self, Ask, Cmd, Msg};
use crate::keymap::Action;
use hangar_proto::code::ReviewBase;

/// Below this window width the editor opens without its minimap.
const MINIMAP_WIDTH: f32 = 1100.0;

impl App {
    fn code_ask(&self) -> Option<Ask> {
        let link = self.daemon()?.clone();
        Some(Arc::new(move |request| link.code(request)))
    }

    /// Whether the focused pane shows its session's code view.
    pub(super) fn code_on_focused(&self) -> bool {
        self.focused().is_some_and(|id| self.ides.on(id))
    }

    /// Ctrl+Shift+B, F1 from the leader, the header's buttons: shows the focused session's
    /// code view on the part the action names. Ctrl+Shift+B again goes back to the terminal.
    pub(super) fn code_action(&mut self, action: Action) -> Task<Message> {
        let Some(id) = self.focused().map(String::from) else {
            self.set_notice("Abrí una sesión para ver su código");
            return Task::none();
        };
        if action == Action::Tree && self.ides.on(&id) {
            self.ides.hide(&id);
            return Task::none();
        }
        let cmd = match action {
            Action::OpenFile => Cmd::QuickOpen,
            Action::SearchFiles => Cmd::Search,
            Action::Changes => Cmd::Review(ReviewBase::Uncommitted),
            Action::Branch => Cmd::Review(ReviewBase::Branch),
            Action::Commits => Cmd::Commits,
            _ => Cmd::Explorer,
        };
        self.code_show(&id, Some(cmd))
    }

    /// Opens a file a terminal or a conversation named: in the session's code view at its line
    /// and column (counted from 1) when it is inside the session's worktree, else in VS Code, as
    /// `vscode` asks for too (Ctrl+Shift+click).
    pub(super) fn open_file(
        &mut self,
        session: Option<&str>,
        path: &Path,
        line: Option<u32>,
        col: Option<u32>,
        vscode: bool,
    ) -> Task<Message> {
        let inside = session
            .filter(|_| !vscode && self.code_ask().is_some())
            .filter(|id| {
                self.session(id).is_some_and(|s| ide::host::relative(&s.folder, path).is_some())
            })
            .map(String::from);
        let Some(id) = inside else {
            // Asked for VS Code with no line: VS Code still, never the file's own program.
            if vscode && line.is_none() {
                let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
                let what = path.display().to_string();
                return launch(self::vscode(), vec![what.clone()], dir, what);
            }
            if let Err(e) = super::terminal::open_path_at(path, line, col) {
                self.set_notice(crate::chat::media::open_failure(path, &e));
            }
            return Task::none();
        };
        let shown = self.code_show(&id, None);
        let Some(ide) = self.ides.get_mut(&id) else { return shown };
        let from_one = |n: Option<u32>| n.unwrap_or(1).saturating_sub(1) as usize;
        let opened = ide.open(path, Some((from_one(line), from_one(col))));
        Task::batch([shown, opened.map(move |m| Message::Ide(id.clone(), m))])
    }

    /// Shows the session's code view, made and loaded on first use, then runs `cmd` in it.
    pub(super) fn code_show(&mut self, id: &str, cmd: Option<Cmd>) -> Task<Message> {
        let Some(folder) = self.session(id).map(|s| s.folder.clone()) else {
            return Task::none();
        };
        let Some(ask) = self.code_ask() else {
            self.set_notice("Sin conexión con hangard: el código se lee a través de él");
            return Task::none();
        };
        let theme = hangar_editor::Theme::bundled(&self.tokens.default_theme);
        if self.ides.state.is_none() {
            let state = hangar_core::config::roots(self.profile.as_deref()).state;
            self.ides.state = Some(state.join("hangar-next"));
        }
        let ide = self.ides.show(id, &folder, ask, theme);
        // The minimap only pays for itself in a wide window.
        ide.wide = super::window_size().width >= MINIMAP_WIDTH;
        let mut tasks = vec![ide.start()];
        if let Some(cmd) = cmd {
            tasks.push(ide.run(cmd));
        }
        let id = id.to_string();
        Task::batch(tasks).map(move |m| Message::Ide(id.clone(), m))
    }

    pub(super) fn code_message(&mut self, id: String, msg: Msg) -> Task<Message> {
        match msg {
            Msg::Script(what) => {
                self.ides.script = None;
                return self.code_run_script(&id, &what);
            }
            Msg::Up(event) => return self.key(event),
            Msg::Terminal(dir) => {
                self.new_tab(dir, self.focus, crate::dialogs::NewTab::Shell);
                return Task::none();
            }
            Msg::Preview(path) => return self.toggle_preview(&id, path),
            _ => {}
        }
        let menu = matches!(msg, Msg::RowMenu(_));
        let task = self.ides.update(&id, msg).map(|(id, m)| Message::Ide(id, m));
        if menu && let Some(open) = self.ides.get_mut(&id).and_then(|i| i.menu.as_mut()) {
            open.at = super::cursor();
        }
        self.refresh_preview(&id);
        task
    }

    /// The explorer's right-click menu, where the pointer was, over the whole window.
    pub(super) fn code_menu_view(&self) -> Option<Element<'_, Message>> {
        let id = self.focused()?.to_string();
        let ide = self.ides.get(&id).filter(|i| i.on)?;
        let at = ide.menu.as_ref()?.at;
        let size = super::window_size();
        // Kept inside the window: the menu is about 250 by 420.
        let x = at.x.min((size.width - 260.0).max(0.0));
        let y = at.y.min((size.height - 430.0).max(0.0));
        let owner = id.clone();
        let menu =
            ide::view::menu(ide, &self.palette)?.map(move |m| Message::Ide(owner.clone(), m));
        let pinned = iced::widget::pin(iced::widget::opaque(menu)).x(x).y(y);
        Some(super::shell::with_backdrop(pinned.into(), Message::Ide(id, Msg::MenuClose)))
    }

    /// The keys the focused code view takes before the window's keymap.
    pub(super) fn code_key(&mut self, event: &keyboard::Event) -> Option<Task<Message>> {
        let id = self.focused().filter(|id| self.ides.on(id))?.to_string();
        // Ctrl+Shift+V is the window's paste elsewhere; here it is VS Code's Markdown preview.
        if let keyboard::Event::KeyPressed { key, modifiers, .. } = event
            && ide::shortcut(key, *modifiers) == Some(Cmd::Preview)
            && let Some(path) = self.ides.get(&id).and_then(|i| i.previewable())
        {
            return Some(self.toggle_preview(&id, path));
        }
        let task = self.ides.get_mut(&id)?.key(event)?;
        Some(task.map(move |m| Message::Ide(id.clone(), m)))
    }

    /// One page of the session's code view, as a pane beside another view shows it.
    pub(super) fn code_page(&self, id: &str, page: ide::Page) -> Element<'_, Message> {
        let Some(ide) = self.ides.get(id) else { return iced::widget::Space::new().into() };
        let owner = id.to_string();
        let files = page == ide::Page::Files;
        let base = ide::view::page_view(ide, page, &self.palette)
            .map(move |m| Message::Ide(owner.clone(), m));
        if files { self.with_preview(id, base) } else { base }
    }

    pub(super) fn code_view(&self, id: &str) -> Element<'_, Message> {
        let Some(ide) = self.ides.get(id) else { return iced::widget::Space::new().into() };
        let owner = id.to_string();
        let base = ide::view(ide, &self.palette).map(move |m| Message::Ide(owner.clone(), m));
        self.with_preview(id, base)
    }

    /// `--view code`, `code:palette`, `code:quick:<text>`, `code:search:<words>`,
    /// `code:open:<path>[:<line>]`, `code:peek:<path>:<line>:<column>` and `code:review`:
    /// the focused session's code view on that, for a screenshot.
    pub(super) fn code_script(&mut self, what: &str) {
        match self.focused() {
            // Run from a message, so the loads it starts come back to the window.
            Some(id) => self.ides.script = Some((id.to_string(), what.to_string())),
            None => eprintln!("hangar-next: --view {what} needs an open session (--open <n>)"),
        }
    }

    fn code_run_script(&mut self, id: &str, what: &str) -> Task<Message> {
        let rest = what.strip_prefix("code").unwrap_or("").trim_start_matches(':');
        let (verb, arg) = rest.split_once(':').unwrap_or((rest, ""));
        let cmd = match verb {
            "palette" => Some(Cmd::Palette),
            "quick" => Some(Cmd::QuickOpen),
            "search" => Some(Cmd::Search),
            "review" => Some(Cmd::Review(ReviewBase::Session)),
            "commits" => Some(Cmd::Commits),
            _ => None,
        };
        let shown = self.code_show(id, cmd);
        let Some(ide) = self.ides.get_mut(id) else { return shown };
        let worktree = ide.worktree.clone();
        let at = |parts: &[&str], i: usize| parts.get(i).and_then(|n| n.parse::<usize>().ok());
        let more = match verb {
            "palette" | "quick" if !arg.is_empty() => {
                let text = if verb == "palette" { format!(">{arg}") } else { arg.to_string() };
                ide.update(Msg::QuickInput(text))
            }
            "search" if !arg.is_empty() => ide.update(Msg::SearchInput(arg.to_string())),
            "open" | "peek" => {
                let parts: Vec<&str> = arg.split(':').collect();
                let path: PathBuf = worktree.join(parts.first().copied().unwrap_or(""));
                let line = at(&parts, 1).unwrap_or(1).saturating_sub(1);
                let col = at(&parts, 2).unwrap_or(1).saturating_sub(1);
                let opened = ide.open(&path, Some((line, col)));
                let peek = if verb == "peek" {
                    ide.run(Cmd::Editor(hangar_editor::keymap::Command::PeekDefinition))
                } else {
                    Task::none()
                };
                Task::batch([opened, peek])
            }
            _ => Task::none(),
        };
        let id = id.to_string();
        Task::batch([shown, more.map(move |m| Message::Ide(id.clone(), m))])
    }
}

/// A file a message names, waiting for him to say where it opens.
#[derive(Clone, Debug)]
pub struct OpenWith {
    pub session: Option<String>,
    pub path: PathBuf,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

/// Where a file opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opener {
    /// Hangar's own code view, for a file inside the session's folder.
    Hangar,
    VsCode,
    Orca,
    /// Whatever the system opens the file with.
    System,
}

#[cfg(test)]
thread_local! {
    /// The programs a test asked to start, instead of starting them.
    pub static LAUNCHED: std::cell::RefCell<Vec<(String, Vec<String>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// VS Code's launcher: on Windows it is a batch file, which a process can only start by
/// its full name.
pub fn vscode() -> &'static str {
    if cfg!(windows) { "code.cmd" } else { "code" }
}

/// Starts `program` with `args` in `dir`, off the window's thread, and says what it
/// printed when it failed; a test only records it.
fn launch(program: &'static str, args: Vec<String>, dir: PathBuf, what: String) -> Task<Message> {
    #[cfg(test)]
    {
        let _ = (dir, what);
        LAUNCHED.with(|l| l.borrow_mut().push((program.to_string(), args)));
        Task::none()
    }
    #[cfg(not(test))]
    super::background(move || {
        let ran = hangar_core::platform::command(program).args(args).current_dir(dir).output();
        match ran {
            Ok(out) if out.status.success() => Message::Ignore,
            Ok(out) => {
                let said = String::from_utf8_lossy(&out.stderr);
                let said = said.lines().find(|l| !l.trim().is_empty()).unwrap_or("falló");
                Message::Notice(Some(format!("No pude abrir {what} con {program}: {said}")))
            }
            Err(e) => Message::Notice(Some(format!("No pude abrir {what} con {program}: {e}"))),
        }
    })
}

impl App {
    /// Asks where `path` opens.
    pub(super) fn ask_open_with(
        &mut self,
        session: Option<&str>,
        path: PathBuf,
        line: Option<u32>,
        column: Option<u32>,
    ) {
        self.overlay = super::Overlay::OpenWith(OpenWith {
            session: session.map(String::from),
            path,
            line,
            column,
        });
    }

    /// Whether Hangar's code view can show the asked file: it lies in the session's folder.
    fn opens_inside(&self, ask: &OpenWith) -> bool {
        self.code_ask().is_some()
            && ask
                .session
                .as_deref()
                .and_then(|id| self.session(id))
                .is_some_and(|s| ide::host::relative(&s.folder, &ask.path).is_some())
    }

    /// Opens the asked file where he chose.
    pub(super) fn open_with(&mut self, opener: Opener) -> Task<Message> {
        let super::Overlay::OpenWith(ask) =
            std::mem::replace(&mut self.overlay, super::Overlay::None)
        else {
            return Task::none();
        };
        let dir = match ask.path.is_dir() {
            true => ask.path.clone(),
            false => ask.path.parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        let what = ask.path.display().to_string();
        match opener {
            Opener::Hangar => {
                let session = ask.session.as_deref();
                self.open_file(session, &ask.path, ask.line, ask.column, false)
            }
            Opener::VsCode => {
                let args = ask
                    .line
                    .and_then(|line| {
                        crate::chat::attach::goto_args(vscode(), &ask.path, line, ask.column)
                    })
                    .unwrap_or_else(|| vec![what.clone()]);
                launch(vscode(), args, dir, what)
            }
            Opener::Orca => {
                let args = vec!["file".into(), "open".into(), what.clone(), "--focus".into()];
                launch("orca", args, dir, what)
            }
            Opener::System => {
                if let Err(e) = super::terminal::open_path_at(&ask.path, None, None) {
                    self.set_notice(crate::chat::media::open_failure(&ask.path, &e));
                }
                Task::none()
            }
        }
    }

    /// The question: the file's name and folder, and a button per place it can open.
    pub(super) fn open_with_view(&self) -> Element<'_, Message> {
        use super::dialogs::plain;
        use super::overlays::{hint, modal};
        use iced::widget::{Space, column, row, text};
        let p = &self.palette;
        let super::Overlay::OpenWith(ask) = &self.overlay else { return Space::new().into() };
        let name =
            ask.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = ask.path.parent().map(|f| f.display().to_string()).unwrap_or_default();
        let mut choices = row![].spacing(8);
        if self.opens_inside(ask) {
            choices = choices.push(plain("Hangar", Some(Message::OpenWith(Opener::Hangar)), p));
        }
        choices = choices
            .push(plain("VS Code", Some(Message::OpenWith(Opener::VsCode)), p))
            .push(plain("Orca", Some(Message::OpenWith(Opener::Orca)), p))
            .push(plain("Programa del sistema", Some(Message::OpenWith(Opener::System)), p));
        let content = column![
            text(format!("Abrir {name}")).font(super::UI_STRONG).size(crate::typography::READ),
            text(folder).size(crate::typography::SMALL),
            choices.wrap(),
            row![
                hint("Esc cancela", p),
                Space::new().width(iced::Length::Fill),
                plain("Cancelar", Some(Message::CloseOverlay), p),
            ]
            .align_y(iced::Alignment::Center),
        ]
        .spacing(12);
        modal(content.into(), 520.0, p)
    }
}
