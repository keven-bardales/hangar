//! The artifacts viewer: a session's Claude artifacts opened inside Hangar, Markdown and HTML
//! shown formatted or as their source (`docs/context-ui.md` section 1).
//!
//! The file comes from hangard's copy (`hangar_core::artifacts`), read here on the same
//! machine. Markdown is drawn with the conversation's renderer; HTML, a copy or the claude.ai
//! page, shows inside the viewer in the system webview (`web`, Windows only), and in
//! `hangar-view`, a window of its own, when asked ("Abrir en ventana"), with the default
//! browser as the fallback when that cannot start. The source is a read-only `hangar-editor`, coloured by its file type. The viewer is a tab of
//! the pane it opened in, after the worktree's terminals.

mod list;
mod preview;
mod view;
pub(super) mod web;

pub(super) use list::document_row;
#[cfg(test)]
pub(super) use list::{EMPTY, EMPTY_HOW, MADE, NAMED};
#[cfg(test)]
pub(super) use preview::Placement;
#[cfg(test)]
pub(super) use view::{GONE, SIGN_IN, TAB_CLOSE};
pub(super) use view::{link_chip, link_row};

use hangar_core::artifacts::{self, Format};
use hangar_core::session_links::{self, Kind, Label, LinkInfo};
use hangar_editor::Editor;
use hangar_editor::language::Lang;
use iced::Task;
use iced::keyboard::{Key, key::Named};
use iced::widget::pane_grid;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{App, Message, open_url};

/// The exit code `hangar-view` ends with when the system has no webview engine.
pub const NO_ENGINE: i32 = 3;

/// Formatted or source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Formatted,
    Code,
}

/// The open viewer.
pub struct Viewer {
    pub session: String,
    pub label: Label,
    pub info: LinkInfo,
    pub mode: Mode,
    /// The file shown, when it is still on this machine.
    pub file: Option<PathBuf>,
    pub format: Format,
    /// Read: its text; failed: why.
    pub text: Option<Result<String, String>>,
    pub blocks: Vec<hangar_chat::md::Block>,
    /// The source, read-only, once the file is read.
    pub code: Option<Editor>,
    /// One line under the header: the HTML went to its own window, or to the browser.
    pub notice: Option<String>,
    /// A Markdown or HTML file of the session's own, not a published artifact.
    pub local: bool,
    /// A published artifact with no copy on this machine: "Formateado" shows the claude.ai
    /// page itself.
    pub remote: bool,
}

/// The viewer and the mode each artifact was last left in.
#[derive(Default)]
pub struct Artifacts {
    pub viewer: Option<Viewer>,
    /// The pane whose tab strip holds the viewer's tab.
    pub pane: Option<pane_grid::Pane>,
    /// The viewer's tab is the one on screen in that pane; a click on a terminal's tab
    /// leaves it open behind.
    pub shown: bool,
    pub modes: HashMap<String, Mode>,
    /// The "Vista previa" of each session's code view.
    pub previews: HashMap<String, preview::Preview>,
    /// The right-click menu of a link: its session, the link, and where the pointer was.
    pub menu: Option<(String, Label, iced::Point)>,
    /// The HTML page shown inside the viewer.
    pub web: web::Web,
    /// The pages sent to a window of their own ("Abrir en ventana") since Hangar started.
    pub launched: Vec<Page>,
}

/// What the right-click menu of a link does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkAction {
    /// What a click does: an artifact inside Hangar, anything else in the browser.
    Open,
    Browser,
    CopyLink,
    /// `#4021` or `FS-107`.
    CopyKey,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// A link of `session` was clicked: an artifact opens here, anything else in the browser.
    OpenLink {
        session: String,
        url: String,
    },
    Loaded(String, Result<String, String>),
    Mode(Mode),
    Close,
    OpenInBrowser,
    CopyLink,
    ShowFolder,
    /// The helper window ended early: `true` when it had no webview engine.
    ViewEnded(String, bool),
    /// Hangar's window moved: the page, a window of its own, follows it.
    WindowMoved,
    /// "+N más" on a hover card: the session on screen with its Contexto panel open.
    ShowContext(String),
    /// The source editor's own messages.
    Code(hangar_editor::Message),
    /// Colours still coming: ask the source editor again.
    Poll,
    /// A terminal's tab of the viewer's pane was clicked: the viewer stays open behind it.
    Leave(String),
    /// A right-click on a link of `session` opens its menu; `None` closes it.
    LinkMenu(Option<(String, String)>),
    LinkDo(LinkAction),
    /// A row of the Artifacts view or the rail: an artifact's URL or a document's path.
    OpenDocument {
        session: String,
        url: String,
    },
    /// "Ver todos": the session's Artifacts tab.
    ShowAll(String),
    /// "Abrir en el editor": the document the viewer shows, in the code view.
    EditSource,
    /// "Al lado" or "En lugar del código" on a session's preview.
    PreviewPlace(String, preview::Placement),
    PreviewClose(String),
    /// "Abrir en ventana": the page in `hangar-view`, a window of its own.
    OpenWindow,
    /// The window's handle, to lay the page's webview in it.
    Host(Option<isize>),
}

impl Viewer {
    /// Markdown and HTML have a formatted view, unless the HTML is a template's page whose
    /// scripts live only on claude.ai.
    pub fn can_format(&self) -> bool {
        if self.remote {
            return true;
        }
        match self.format {
            Format::Markdown => true,
            Format::Html => !self.info.typed,
            Format::Other => false,
        }
    }
}

/// The file `hangar-view` is, next to this program.
fn helper() -> Option<PathBuf> {
    let name = if cfg!(windows) { "hangar-view.exe" } else { "hangar-view" };
    let path = std::env::current_exe().ok()?.with_file_name(name);
    path.is_file().then_some(path)
}

/// What `hangar-view` shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    /// A file of hangard's copy, with its pictures beside it.
    File(PathBuf),
    /// A published artifact's claude.ai page, opened signed in as `login` (`login_folder`).
    Url { url: String, login: String },
}

impl Page {
    /// What the browser opens when the helper cannot run.
    fn address(&self) -> String {
        match self {
            Page::File(file) => file.to_string_lossy().into_owned(),
            Page::Url { url, .. } => url.clone(),
        }
    }
}

/// The Claude config folder whose conversation `transcript` is: Claude Code writes each one
/// under `<config>/projects/`, so the folder says which account the session runs as.
pub fn account_of(transcript: &Path) -> Option<PathBuf> {
    transcript
        .ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == "projects"))
        .and_then(Path::parent)
        .map(Path::to_path_buf)
}

/// The claude.ai sign-in folder for a Claude account: `~/.claude` is `claude`, the folder the
/// personal sign-in always lived in, and `~/.claude-work` is `claude-work`.
pub fn login_folder(account: Option<&Path>) -> String {
    let name = account
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().trim_start_matches('.').to_string())
        .unwrap_or_default();
    let name: String =
        name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
    match name.is_empty() {
        true => "claude".into(),
        false => name,
    }
}

/// The webview profile folder of `hangar-view` under Hangar's state folder: one for pages of
/// copies, one per Claude account for claude.ai, each keeping its own sign-in, so an
/// artifact opens signed in as the account of the session that published it. Apart from
/// the helper's own folder, which beside the program is lost or locked when Hangar is
/// replaced, and apart from each other, since WebView2 refuses a folder that another window
/// holds with other settings.
pub fn profile_folder(state: &Path, page: &Page) -> PathBuf {
    let kind = match page {
        Page::File(_) => "pages",
        Page::Url { login, .. } => login.as_str(),
    };
    state.join("webview").join(kind)
}

/// The arguments of `hangar-view` for `page`.
pub fn helper_args(page: &Page, title: &str, state: &Path) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = match page {
        Page::File(file) => vec![file.into()],
        Page::Url { url, .. } => vec!["--url".into(), url.into()],
    };
    args.extend(["--title".into(), title.into(), "--data".into()]);
    args.push(profile_folder(state, page).into());
    args
}

/// Opens `page` in `hangar-view`, and reports when it ends within a few seconds because it
/// could not run: then the caller falls back to the browser.
fn launch_helper(page: &Page, title: &str) -> Result<Task<Message>, String> {
    let helper = helper().ok_or("no está hangar-view")?;
    let state = hangar_core::config::state_dir();
    let mut child = std::process::Command::new(helper)
        .args(helper_args(page, title, state))
        .spawn()
        .map_err(|e| e.to_string())?;
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    let url = page.address();
    std::thread::spawn(move || {
        // A window that is still up after this long found its engine.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < until {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let _ = tx.send(Some(status.code() == Some(NO_ENGINE) || !status.success()));
                    return;
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
                Err(_) => break,
            }
        }
        let _ = tx.send(None);
        let _ = child.wait();
    });
    Ok(Task::perform(rx, move |ended| match ended {
        Ok(Some(failed)) => Message::Artifact(Msg::ViewEnded(url.clone(), failed)),
        _ => Message::Ignore,
    }))
}

/// How long the source editor waits between asks for its colours.
const POLL_EVERY: std::time::Duration = std::time::Duration::from_millis(40);

/// A [`Msg::Poll`] after [`POLL_EVERY`], timed on a thread so the window's never waits.
fn poll_later() -> Task<Message> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        std::thread::sleep(POLL_EVERY);
        let _ = tx.send(());
    });
    Task::perform(rx, |_| Message::Artifact(Msg::Poll))
}

/// The source of `file` as a read-only editor, coloured by its type; colours come on the
/// editor's worker thread.
pub fn source_editor(text: &str, file: &Path, theme: hangar_editor::Theme) -> Editor {
    let mut editor = Editor::from_text(text, Lang::from_path(file), theme);
    editor.set_read_only(true);
    editor.start_highlighting(None);
    editor
}

/// Ctrl+W closes the viewer while its source has the keyboard, as it does for any tab.
fn closes(message: &hangar_editor::Message) -> bool {
    matches!(
        message,
        hangar_editor::Message::Key { key: Key::Character(c), modifiers, .. }
            if c.as_str() == "w" && modifiers.control() && !modifiers.shift()
    )
}

/// Esc closes it too, unless the source's find bar is open, which Esc closes first.
fn escapes(message: &hangar_editor::Message, editor: &Editor) -> bool {
    matches!(message, hangar_editor::Message::Key { key: Key::Named(Named::Escape), .. })
        && editor.find_bar().is_none()
        && editor.buffer().selections().len() == 1
}

fn read(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > artifacts::COPY_LIMIT {
        return Err("el archivo pasa de 16 MB".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return Err("es un archivo binario".into());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

impl App {
    /// The titles of `session`'s links.
    pub(super) fn link_info(&self, session: &str) -> Vec<LinkInfo> {
        self.card(session).map(|c| c.link_info).unwrap_or_default()
    }

    pub(super) fn artifact_message(&mut self, message: Msg) -> Task<Message> {
        match message {
            Msg::OpenLink { session, url } => return self.open_session_link(&session, &url),
            Msg::OpenDocument { session, url } => {
                return match session_links::parse(&url) {
                    Some(_) => self.open_session_link(&session, &url),
                    None => self.open_document(&session, Path::new(&url)),
                };
            }
            Msg::ShowAll(session) => {
                self.artifacts.shown = false;
                return self.set_view(&session, super::panes::View::Artifacts);
            }
            Msg::EditSource => {
                let Some(viewer) = self.artifacts.viewer.as_ref() else { return Task::none() };
                let (session, file) = (viewer.session.clone(), viewer.file.clone());
                let Some(file) = file else { return Task::none() };
                self.close_viewer();
                return self.open_file(Some(&session), &file, None, None, false);
            }
            Msg::PreviewPlace(..) | Msg::PreviewClose(_) => self.preview_message(message),
            Msg::LinkMenu(asked) => {
                self.artifacts.menu = asked.and_then(|(session, url)| {
                    let label = session_links::describe(&url, &self.link_info(&session))?;
                    Some((session, label, super::cursor()))
                });
            }
            Msg::LinkDo(action) => {
                let Some((session, label, _)) = self.artifacts.menu.take() else {
                    return Task::none();
                };
                match action {
                    LinkAction::Open => return self.open_session_link(&session, &label.url),
                    LinkAction::Browser => return Task::done(Message::OpenUrl(label.url)),
                    LinkAction::CopyLink => {
                        self.set_notice("Enlace copiado");
                        return iced::clipboard::write(label.url);
                    }
                    LinkAction::CopyKey => {
                        let Some(key) = label.key else { return Task::none() };
                        self.set_notice(format!("{key} copiado"));
                        return iced::clipboard::write(key);
                    }
                }
            }
            Msg::Loaded(url, result) => {
                let Some(viewer) = self.artifacts.viewer.as_mut() else { return Task::none() };
                if viewer.label.url != url {
                    return Task::none();
                }
                let mut poll = Task::none();
                if let Ok(text) = &result {
                    let file = viewer.file.clone().unwrap_or_default();
                    let theme = hangar_editor::Theme::bundled(&self.tokens.default_theme);
                    let editor = source_editor(text, &file, theme);
                    if editor.busy() {
                        poll = poll_later();
                    }
                    viewer.code = Some(editor);
                    if viewer.format == Format::Markdown {
                        viewer.blocks = hangar_chat::md::blocks(text);
                    }
                }
                viewer.text = Some(result);
                if viewer.mode == Mode::Formatted && viewer.format == Format::Html {
                    return Task::batch([poll, self.show_formatted()]);
                }
                return poll;
            }
            Msg::Poll => {
                let editor = self.artifacts.viewer.as_mut().and_then(|v| v.code.as_mut());
                if let Some(editor) = editor {
                    let _ = editor.poll();
                    if editor.busy() {
                        return poll_later();
                    }
                }
            }
            Msg::Leave(session) => {
                self.artifacts.shown = false;
                return self.update(Message::Select(session));
            }
            Msg::Mode(mode) => {
                let Some(viewer) = self.artifacts.viewer.as_mut() else { return Task::none() };
                viewer.mode = mode;
                self.artifacts.modes.insert(viewer.label.url.clone(), mode);
                if mode == Mode::Formatted {
                    return self.show_formatted();
                }
            }
            Msg::Close => self.close_viewer(),
            Msg::OpenWindow => return self.open_window(),
            Msg::Host(parent) => return self.host_page(parent),
            Msg::OpenInBrowser => {
                if let Some(url) = self.artifacts.viewer.as_ref().map(|v| v.label.url.clone()) {
                    return Task::done(Message::OpenUrl(url));
                }
            }
            Msg::CopyLink => {
                if let Some(viewer) = self.artifacts.viewer.as_ref() {
                    let url = viewer.label.url.clone();
                    self.set_notice(if viewer.local { "Ruta copiada" } else { "Enlace copiado" });
                    return iced::clipboard::write(url);
                }
            }
            Msg::ShowFolder => {
                let folder = self.artifacts.viewer.as_ref().and_then(|v| v.file.clone());
                if let Some(folder) = folder.as_deref().and_then(Path::parent)
                    && let Err(e) = open_url(&folder.to_string_lossy())
                {
                    self.set_notice(format!("No pude abrir la carpeta: {e}"));
                }
            }
            Msg::ShowContext(session) => {
                self.context_open = true;
                return self.update(Message::Select(session));
            }
            Msg::WindowMoved => {
                self.artifacts.web.follow_window();
                self.present_web.follow_window();
            }
            Msg::ViewEnded(file, failed) => {
                if failed {
                    return self.formatted_in_browser(&file);
                }
            }
            Msg::Code(message) => {
                // Read-only: moving, selecting, finding and copying work; nothing edits the
                // copy, which would not change the published page anyway.
                let Some(editor) = self.artifacts.viewer.as_mut().and_then(|v| v.code.as_mut())
                else {
                    return Task::none();
                };
                if closes(&message) || escapes(&message, editor) {
                    self.close_viewer();
                    return Task::none();
                }
                let (task, _) = editor.update(message, &hangar_editor::NoLanguage);
                let poll = if editor.busy() { poll_later() } else { Task::none() };
                return Task::batch([task.map(|m| Message::Artifact(Msg::Code(m))), poll]);
            }
        }
        Task::none()
    }

    pub(super) fn close_viewer(&mut self) {
        self.artifacts.viewer = None;
        self.artifacts.shown = false;
        self.artifacts.web.clear();
    }

    /// The pane whose tab strip holds the viewer's tab: the one it opened in while that pane
    /// still shows a session, else the focused one. `None` when no pane shows a session, and
    /// then the viewer is drawn over the main area.
    pub(super) fn viewer_pane(&self) -> Option<pane_grid::Pane> {
        self.artifacts.viewer.as_ref()?;
        let shows =
            |pane: pane_grid::Pane| self.panes.get(pane).is_some_and(|slot| slot.session.is_some());
        self.artifacts
            .pane
            .filter(|p| shows(*p))
            .or_else(|| shows(self.focus).then_some(self.focus))
    }

    /// The viewer's tab is on screen in the focused pane, so Ctrl+W closes it.
    pub(super) fn viewer_on_screen(&self) -> bool {
        self.artifacts.shown && self.viewer_pane() == Some(self.focus)
    }

    /// Opens `url` of `session`: an artifact in the viewer, anything else in the browser.
    pub(super) fn open_session_link(&mut self, session: &str, url: &str) -> Task<Message> {
        let info = self.link_info(session);
        let Some(label) = session_links::describe(url, &info) else {
            return Task::done(Message::OpenUrl(url.to_string()));
        };
        if label.kind != Kind::Artifact {
            return Task::done(Message::OpenUrl(label.url));
        }
        let info = info
            .into_iter()
            .find(|i| i.url == label.url)
            .unwrap_or_else(|| LinkInfo { url: label.url.clone(), ..LinkInfo::default() });
        let file = artifacts::local_file(&info);
        let remote = file.is_none();
        let format = match &file {
            Some(file) => artifacts::format_of(file),
            None => Format::Html,
        };
        let viewer = Viewer {
            session: session.to_string(),
            label,
            info,
            mode: Mode::Code,
            file: file.clone(),
            format,
            text: None,
            blocks: Vec::new(),
            code: None,
            notice: None,
            local: false,
            remote,
        };
        let shown = self.show_viewer(viewer);
        if remote {
            // The claude.ai page comes up at once: there is no file to read first.
            return Task::batch([shown, Task::done(Message::Artifact(Msg::Mode(Mode::Formatted)))]);
        }
        shown
    }

    /// Opens the Markdown or HTML file at `path`, of `session`, in the viewer: formatted, with
    /// "Código" for its source, named by the title hangard collected or its file name.
    pub(super) fn open_document(&mut self, session: &str, path: &Path) -> Task<Message> {
        let named = path.to_string_lossy().into_owned();
        let title = self
            .link_info(session)
            .into_iter()
            .find(|i| i.source == session_links::SOURCE_FILE && i.url == named)
            .and_then(|i| i.title);
        let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = title.or(file_name).unwrap_or_else(|| named.clone());
        let place = path.parent().map(|f| f.display().to_string()).unwrap_or_default();
        let label = Label {
            kind: Kind::Artifact,
            icon: "▤",
            short: session_links::cut(&name, session_links::LABEL_CHARS),
            name,
            url: named.clone(),
            place,
            details: Vec::new(),
            failed: Vec::new(),
            key: None,
        };
        let info = LinkInfo {
            url: named.clone(),
            path: Some(named),
            source: session_links::SOURCE_FILE.into(),
            ..LinkInfo::default()
        };
        let file = path.is_file().then(|| path.to_path_buf());
        let viewer = Viewer {
            session: session.to_string(),
            label,
            info,
            mode: Mode::Code,
            format: artifacts::format_of(path),
            file,
            text: None,
            blocks: Vec::new(),
            code: None,
            notice: None,
            local: true,
            remote: false,
        };
        self.show_viewer(viewer)
    }

    /// Puts `viewer` on screen, in the mode its file was last left in, and reads its file.
    fn show_viewer(&mut self, mut viewer: Viewer) -> Task<Message> {
        let file = viewer.file.clone();
        let remembered = self.artifacts.modes.get(&viewer.label.url).copied();
        viewer.mode = match remembered {
            Some(Mode::Formatted) | None if viewer.can_format() => Mode::Formatted,
            _ => Mode::Code,
        };
        let url = viewer.label.url.clone();
        self.artifacts.web.clear();
        self.artifacts.viewer = Some(viewer);
        self.artifacts.pane = Some(self.focus);
        self.artifacts.shown = true;
        // The hover card the link was on would cover the tab it opens in.
        self.peek = None;
        let Some(file) = file else { return Task::none() };
        Task::perform(async move { read(&file) }, move |result| {
            Message::Artifact(Msg::Loaded(url.clone(), result))
        })
    }

    /// `--view artifact` or `artifact-code`: the first artifact of any session, for a picture.
    pub(super) fn script_artifact(&mut self, code: bool) -> Task<Message> {
        let found = self.details.values().find_map(|d| {
            d.links
                .iter()
                .find(|i| session_links::parse(&i.url).is_some_and(|l| l.kind == Kind::Artifact))
                .map(|i| (d.session.clone(), i.url.clone()))
        });
        let Some((session, url)) = found else {
            eprintln!("hangar-next: --view artifact needs a session with an artifact");
            return Task::none();
        };
        if code {
            self.artifacts.modes.insert(url.clone(), Mode::Code);
        }
        self.open_session_link(&session, &url)
    }

    /// The Claude account a session runs as: the config folder its conversation is written
    /// in, else the one Hangar recorded when it started the session.
    pub(super) fn session_account(&self, session: &str) -> Option<PathBuf> {
        let transcript = self.local.sessions.get(session).and_then(|e| e.transcript.as_deref());
        transcript.and_then(account_of).or_else(|| {
            let home = hangar_core::config::home();
            let recorded = hangar_core::accounts::recorded_dir();
            hangar_core::accounts::recorded_account(&recorded, session, &home)
                .map(|a| a.dir().to_path_buf())
        })
    }

    /// The page the viewer's formatted HTML shows: its copy, or the claude.ai page signed in
    /// as the session's account. None for Markdown, a template's page or a file that is gone.
    fn viewer_page(&self) -> Option<Page> {
        let viewer = self.artifacts.viewer.as_ref()?;
        if viewer.format != Format::Html || !viewer.can_format() {
            return None;
        }
        match (&viewer.file, viewer.remote) {
            (Some(file), _) => Some(Page::File(file.clone())),
            (None, true) => {
                let login = login_folder(self.session_account(&viewer.session).as_deref());
                Some(Page::Url { url: viewer.label.url.clone(), login })
            }
            (None, false) => None,
        }
    }

    /// The formatted view of an HTML page shows inside the viewer: this asks for the window's
    /// handle, to lay the webview in it. Markdown draws in place.
    fn show_formatted(&mut self) -> Task<Message> {
        let Some(page) = self.viewer_page() else { return Task::none() };
        if !web::INSIDE || self.artifacts.web.has(&page) {
            return Task::none();
        }
        iced::window::latest()
            .and_then(|id| iced::window::run(id, web::parent_handle))
            .map(|parent| Message::Artifact(Msg::Host(parent)))
    }

    /// Lays the viewer's page in the window `parent`; when the webview cannot start there, the
    /// page opens in its own window instead.
    fn host_page(&mut self, parent: Option<isize>) -> Task<Message> {
        let Some(page) = self.viewer_page() else { return Task::none() };
        if self.artifacts.web.has(&page) {
            return Task::none();
        }
        let Some(parent) = parent else { return self.open_window() };
        #[cfg(windows)]
        if let Err(e) = self.artifacts.web.build(parent, &page, hangar_core::config::state_dir()) {
            eprintln!("hangar-next: la página no se pudo mostrar en el visor: {e}");
            return self.open_window();
        }
        #[cfg(not(windows))]
        let _ = parent;
        Task::none()
    }

    /// "Abrir en ventana": the viewer's page in `hangar-view`, or the browser when that cannot
    /// start.
    fn open_window(&mut self) -> Task<Message> {
        let Some(page) = self.viewer_page() else { return Task::none() };
        self.artifacts.launched.push(page.clone());
        // Tests start no program and open no browser.
        if cfg!(test) {
            return Task::none();
        }
        let title = self.artifacts.viewer.as_ref().map(|v| v.label.name.clone());
        match launch_helper(&page, &title.unwrap_or_default()) {
            Ok(task) => {
                if let Some(viewer) = self.artifacts.viewer.as_mut() {
                    viewer.notice = Some(
                        "La página se abrió en una ventana aparte, con sus scripts y sin acceso a Hangar."
                            .into(),
                    );
                }
                task
            }
            Err(_) => self.formatted_in_browser(&page.address()),
        }
    }

    fn formatted_in_browser(&mut self, file: &str) -> Task<Message> {
        if let Some(viewer) = self.artifacts.viewer.as_mut() {
            viewer.notice = Some(
                "Este equipo no tiene el motor web que usa Hangar; la página se abrió en el navegador.".into(),
            );
        }
        if let Err(e) = open_url(file) {
            self.set_notice(format!("No pude abrir {file}: {e}"));
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_gets_the_page_its_title_and_a_profile_folder_per_kind() {
        let state = Path::new(r"C:\Users\Alex Morgan\Hangar\state");
        let file = state.join("artifacts").join("pwyp").join("1").join("index.html");
        let args = helper_args(&Page::File(file.clone()), "Guía con video", state);
        let pages = state.join("webview").join("pages");
        let expected: Vec<std::ffi::OsString> = vec![
            file.into(),
            "--title".into(),
            "Guía con video".into(),
            "--data".into(),
            pages.clone().into(),
        ];
        assert_eq!(args, expected, "a path with spaces stays one argument");
        let url = "https://claude.ai/artifact/PWYpHXJTufHU44BDvHySQV";
        let page = Page::Url { url: url.into(), login: "claude".into() };
        let args = helper_args(&page, "Guía con video", state);
        assert_eq!(args[..2], [std::ffi::OsString::from("--url"), url.into()]);
        let claude = profile_folder(state, &page);
        assert_eq!(args.last(), Some(&claude.clone().into()));
        assert_ne!(claude, pages, "claude.ai keeps its sign-in apart from the copies");
        assert!(claude.starts_with(state), "under Hangar's state, not beside the program");
    }

    #[test]
    fn each_claude_account_opens_claude_ai_with_its_own_sign_in() {
        let home = Path::new(r"C:\Users\k");
        let personal = home.join(".claude").join("projects").join("C--w").join("a.jsonl");
        let work = home
            .join(".claude-work")
            .join("projects")
            .join("C--w")
            .join("b")
            .join("subagents")
            .join("x.jsonl");
        assert_eq!(account_of(&personal).as_deref(), Some(home.join(".claude").as_path()));
        assert_eq!(account_of(&work).as_deref(), Some(home.join(".claude-work").as_path()));
        assert_eq!(account_of(Path::new(r"C:\tmp\a.jsonl")), None);
        assert_eq!(
            login_folder(account_of(&personal).as_deref()),
            "claude",
            "the old sign-in stays"
        );
        assert_eq!(login_folder(account_of(&work).as_deref()), "claude-work");
        assert_eq!(login_folder(None), "claude");
        let state = Path::new(r"C:\s");
        let url = "https://claude.ai/artifact/x".to_string();
        let a = profile_folder(state, &Page::Url { url: url.clone(), login: "claude".into() });
        let b = profile_folder(state, &Page::Url { url, login: "claude-work".into() });
        assert_ne!(a, b, "two accounts never share one sign-in");
    }
}
