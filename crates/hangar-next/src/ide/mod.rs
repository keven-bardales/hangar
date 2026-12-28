//! The code view of a session, familiar from VS Code: the worktree's explorer, editor tabs
//! drawn by `hangar-editor`, quick open (Ctrl+P), the command palette (F1), search in the
//! folder (Ctrl+Shift+F), the language features through the daemon (F12, Alt+F12, Ctrl+F12,
//! Shift+F12, F2), the "Revisión" view of what the session changed with its "Visto" marks,
//! and the commits and branch views.
//!
//! The window keeps one [`Ide`] per session it was opened for, inside [`Ides`], and shows it
//! in the session's pane in place of the terminal. Everything slow (the daemon's answers, a
//! search, `git log`) runs on a thread and comes back as a [`Msg`].

pub mod files;
pub mod host;
pub mod palette;
pub mod replace;
pub mod view;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use hangar_core::search::{self, Hit};
use hangar_core::vcs::{self, Commit};
use hangar_editor::diff::{DiffMessage, DiffOutcome, HunkAction};
use hangar_editor::editor::{Message as EditorMessage, OpenError};
use hangar_editor::find::FindOptions;
use hangar_editor::glue::{self, History, Location};
use hangar_editor::keymap::Command;
use hangar_editor::{DiffView, Editor, Outcome, Theme};
use hangar_files::review::{Base, Viewed};
use hangar_files::stage;
use hangar_proto::code::{CodeAnswer, CodeRequest, FoundSymbol, ReviewBase, ReviewFrom, TreeRow};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::{Subscription, Task};

pub use host::{Ask, CodeReply, DaemonHost};
pub use palette::Cmd;
use palette::Mode;
pub use view::view;

/// What the search panel says when the search died before it answered.
pub const NOT_FINISHED: &str = "La búsqueda no terminó.";
/// How many hits a folder search lists before it says "más de".
const SEARCH_LIMIT: usize = 2000;
/// How many commits the Commits list reads.
const COMMITS: usize = 80;
/// How long one watch request waits for a change on disk before asking again.
const WATCH_MS: u64 = 30_000;

pub const QUICK_INPUT: &str = "hangar-ide-quick";
pub const SEARCH_INPUT: &str = "hangar-ide-search";
pub const REPLACE_INPUT: &str = "hangar-ide-replace";
pub const NAME_INPUT: &str = "hangar-ide-name";
/// The side panel's width before it is dragged: VS Code's default.
pub const SIDE_WIDTH: f32 = 290.0;
const SIDE_MIN: f32 = 160.0;
const SIDE_MAX: f32 = 640.0;
/// How often the view polls its editors while one waits for colours or a language answer.
const POLL_MS: u64 = 30;

/// The panel beside the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Explorer,
    Search,
}

/// Where the keys go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Editor,
    Side,
}

/// Which tab a click meant, by what it shows rather than where it sat, so a click that
/// arrives after a tab closed never closes its neighbour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabKey {
    File(PathBuf),
    Review(ReviewBase),
}

/// The explorer's right-click menu: on what, and where the pointer was (window coordinates,
/// filled in by the window).
#[derive(Clone, Debug, PartialEq)]
pub struct TreeMenu {
    /// Relative to the worktree; "" is the worktree itself (empty space below the rows).
    pub path: String,
    pub is_dir: bool,
    /// Marked changed, so "Ver cambios" has a patch to show.
    pub changed: bool,
    pub at: iced::Point,
}

/// One entry of the explorer's right-click menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    NewFile,
    NewFolder,
    ViewChanges,
    CopyPath,
    CopyRelative,
    CopyName,
    Duplicate,
    Terminal,
    SearchHere,
    OpenFolder,
    OpenWith,
    Rename,
    Delete,
}

impl TreeMenu {
    /// The entries, as the GTK window lists them.
    pub fn items(&self) -> Vec<(&'static str, MenuItem)> {
        let mut items =
            vec![("Archivo nuevo", MenuItem::NewFile), ("Carpeta nueva", MenuItem::NewFolder)];
        if !self.is_dir && self.changed {
            items.push(("Ver cambios", MenuItem::ViewChanges));
        }
        items.extend([
            ("Copiar ruta", MenuItem::CopyPath),
            ("Copiar ruta relativa", MenuItem::CopyRelative),
            ("Copiar nombre", MenuItem::CopyName),
        ]);
        if !self.is_dir {
            items.push(("Duplicar", MenuItem::Duplicate));
        }
        items.extend([
            ("Abrir terminal acá", MenuItem::Terminal),
            ("Buscar en esta carpeta", MenuItem::SearchHere),
            ("Abrir la carpeta contenedora", MenuItem::OpenFolder),
        ]);
        if !self.is_dir {
            items.push(("Abrir con otra aplicación", MenuItem::OpenWith));
        }
        if !self.path.is_empty() {
            items.extend([("Renombrar", MenuItem::Rename), ("Borrar", MenuItem::Delete)]);
        }
        items
    }

    /// The folder the entry acts in: itself, or the one holding the file.
    pub fn dir(&self) -> String {
        if self.is_dir {
            self.path.clone()
        } else {
            self.path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default()
        }
    }
}

/// A switch of the folder search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchOption {
    Case,
    Word,
    Regex,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// For the open tab's editor.
    Editor(EditorMessage),
    /// For the open tab's review.
    Diff(DiffMessage),
    /// A message of the review of one base, shown in a pane of its own.
    DiffIn(ReviewBase, DiffMessage),
    ShowSide(Side),
    Rows(u64, CodeReply),
    /// A click on the row of this path.
    RowClicked(String),
    /// A right click on a row, or on the empty space below them (`None`, the worktree).
    RowMenu(Option<String>),
    MenuClose,
    MenuPick(MenuItem),
    /// The explorer's header: in the folder of the row under the cursor.
    NewFile,
    NewFolder,
    /// "Plegar todo".
    CollapseAll,
    /// "Volver a leer la carpeta y git".
    ReloadTree,
    NameInput(String),
    NameSubmit,
    /// "Borrar" (`true`) or "Cancelar" in the delete confirmation.
    ConfirmDelete(bool),
    /// "Entendido" on an explorer error.
    ErrorClose,
    /// "Buscar en esta carpeta" (a relative folder) or "Buscar en todo el worktree".
    SearchIn(Option<String>),
    /// For the window: a new tab with a shell in this folder ("Abrir terminal acá").
    Terminal(PathBuf),
    /// For the window: "Vista previa" (Ctrl+Shift+V) of this Markdown or HTML file.
    Preview(PathBuf),
    /// The handle between the side panel and the editor: pressed or let go, and dragged to.
    SideDrag(bool),
    SideMove(f32),
    /// A watch answer: what changed on disk.
    Changed(CodeReply),
    /// Opens a file in a tab, at a zero-based line and column.
    Open(PathBuf, Option<(usize, usize)>),
    SelectTab(TabKey),
    CloseTab(TabKey),
    QuickInput(String),
    QuickFiles(u64, CodeReply),
    QuickSymbols(u64, CodeReply),
    QuickPick(usize),
    QuickSubmit,
    SearchInput(String),
    SearchInclude(String),
    SearchToggle(SearchOption),
    SearchDone(u64, Result<(Vec<Hit>, bool), String>),
    /// "Mostrar N resultados más".
    SearchMore,
    /// Shows or hides the replace box under the search box.
    SearchReplaceToggle,
    SearchReplaceInput(String),
    /// "Reemplazar" on one hit, by its file and one-based line.
    ReplaceHit(PathBuf, u32),
    /// "Reemplazar todo": every match in every listed file.
    ReplaceAll,
    /// A replace finished: what it wrote to disk, and what it changed in open tabs.
    Replaced(replace::Done, replace::Done),
    /// A hunk was staged or unstaged, or git said why not.
    HunkApplied(HunkAction, Result<(), String>),
    CommitFilter(String),
    /// "Volver a leer el historial".
    CommitsReload,
    CommitsRead(Vec<Commit>),
    Reviewed(ReviewBase, CodeReply),
    /// Answers about one file of a review, by its path: the list may have been read again.
    ReviewFile(ReviewBase, String, CodeReply),
    ReviewText(ReviewBase, String, Option<String>),
    Run(Cmd),
    /// Esc anywhere: closes the quick-open box.
    Escape,
    Notice(Option<String>),
    /// Whether the repository may run its language servers, asked when the view opens.
    /// The answer to the language request sent when the first file opens.
    TrustProbe(CodeReply),
    /// "Confiar" (`true`) or "Ahora no" on the question about the repository.
    /// The user's answer: `true` trusts the repository, `false` is "Ahora no", kept.
    TrustAnswer(bool),
    /// Esc on the question: nothing is recorded and the next window asks again.
    TrustLater,
    /// The daemon kept the answer.
    Trusted(CodeReply),
    Poll,
    /// `--view code:<what>`, for the window to run once sessions are on screen.
    Script(String),
    /// A key the editor or the review took but has no use for, for the window's keymap.
    Up(keyboard::Event),
}

/// The folder search panel.
#[derive(Debug, Default)]
pub struct Search {
    pub query: String,
    pub include: String,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    pub hits: Vec<Hit>,
    pub truncated: bool,
    pub error: Option<String>,
    pub running: bool,
    /// The folder the search is limited to, relative to the worktree.
    pub inside: Option<String>,
    /// How many hits are drawn; "Mostrar N resultados más" draws more.
    pub shown: usize,
    /// The replace box's text; `None` while the box is hidden.
    pub replace: Option<String>,
    seq: u64,
}

impl Search {
    /// The replace the panel would run, when its replace box is open.
    pub fn pattern(&self) -> Option<replace::Pattern> {
        let with = self.replace.clone()?;
        Some(replace::Pattern {
            query: self.query.clone(),
            with,
            options: FindOptions {
                case_sensitive: self.case,
                whole_word: self.word,
                regex: self.regex,
            },
        })
    }
}

/// The quick-open box.
#[derive(Debug, Default)]
pub struct Quick {
    pub text: String,
    pub files: Vec<String>,
    pub total: usize,
    /// `#`: symbols across the worktree, and whether Hangar's name index found them.
    pub symbols: Vec<FoundSymbol>,
    pub from_index: bool,
    pub at: usize,
    seq: u64,
}

pub struct Review {
    pub base: ReviewBase,
    pub view: Option<DiffView>,
    pub error: Option<String>,
    pub from: Option<ReviewFrom>,
    /// The file to put on screen once the review is read ("Ver cambios").
    pub reveal: Option<String>,
}

/// What the code view shows as a whole: the explorer with the open files, one review, or the
/// commits of the branch. The window shows each as a tab of the pane's strip.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Files,
    Review(ReviewBase),
    Commits,
    /// The session's artifacts and documents; the window draws it, from what hangard collects.
    Artifacts,
    /// The pull requests of the session's task; the window draws it too.
    PullRequests,
}

pub enum Tab {
    File(Box<Editor>),
    Review(Box<Review>),
}

impl Tab {
    pub fn title(&self) -> String {
        match self {
            Tab::File(e) => e
                .path()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "sin nombre".into()),
            Tab::Review(r) => format!("Revisión · {}", base_label(&r.base)),
        }
    }

    pub fn key(&self) -> TabKey {
        match self {
            Tab::File(e) => TabKey::File(e.path().map(Path::to_path_buf).unwrap_or_default()),
            Tab::Review(r) => TabKey::Review(r.base.clone()),
        }
    }
}

/// The words of a review base, as its tab and the switcher say them.
pub fn base_label(base: &ReviewBase) -> String {
    match base {
        ReviewBase::Session => "Esta sesión".into(),
        ReviewBase::Uncommitted => "Sin commitear".into(),
        ReviewBase::Branch => "Rama".into(),
        ReviewBase::Staged => "Preparados".into(),
        ReviewBase::Commit { sha } => {
            format!("commit {}", sha.chars().take(8).collect::<String>())
        }
    }
}

/// What a review's hunks offer: staging from "Sin commitear" (measured against `HEAD`, as the
/// index is until something is staged) and unstaging from "Preparados".
pub fn hunk_action(base: &ReviewBase) -> Option<HunkAction> {
    match base {
        ReviewBase::Uncommitted => Some(HunkAction::Stage),
        ReviewBase::Staged => Some(HunkAction::Unstage),
        _ => None,
    }
}

/// The code view of one session.
pub struct Ide {
    pub on: bool,
    pub session: String,
    pub worktree: PathBuf,
    ask: Ask,
    pub theme: Theme,
    pub side: Option<Side>,
    pub focus: Focus,
    pub rows: Vec<TreeRow>,
    pub expanded: BTreeSet<String>,
    pub row_at: usize,
    pub tree_error: Option<String>,
    rows_seq: u64,
    pub tabs: Vec<Tab>,
    pub active: usize,
    history: History,
    pub quick: Option<Quick>,
    pub search: Search,
    pub commits: Option<Vec<Commit>>,
    pub commit_filter: String,
    pub notice: Option<String>,
    /// The last generation the daemon's watch answered with.
    generation: u64,
    watching: bool,
    recent: Vec<String>,
    /// Ctrl+K went to the editor, which waits for the chord's second key.
    chord: bool,
    /// The file whose row the next tree answer puts the cursor on.
    revealing: Option<String>,
    pub menu: Option<TreeMenu>,
    /// The inline name box of the explorer, and what is typed in it.
    pub naming: Option<files::Pending>,
    pub name: String,
    /// The file or folder waiting for "Borrar" or "Cancelar".
    pub confirm: Option<PathBuf>,
    /// An explorer error waiting for "Entendido".
    pub error: Option<String>,
    /// Where the open folders are kept between runs.
    state_file: Option<PathBuf>,
    /// The side panel's width, dragged by its edge and kept between runs.
    pub side_width: f32,
    /// What Ctrl+B hid, to show the same panel again.
    hidden_side: Option<Side>,
    pub dragging: bool,
    /// The window is wide enough for the minimap (about 1100 px).
    pub wide: bool,
    /// What the view shows: files, one review or the commits.
    pub page: Page,
    /// Whether the files and the commits are open as tabs of the pane.
    pub files_open: bool,
    pub commits_open: bool,
    pub artifacts_open: bool,
    pub prs_open: bool,
    /// The file the files page shows when a review or the commits were on screen last.
    last_file: Option<PathBuf>,
    /// "¿Confiás en este repositorio?" is on screen: its language servers would run its code.
    pub trust_question: bool,
    /// The question was shown in this window: Esc put it off until the next window.
    trust_asked: bool,
    /// The first opened file asked for its language server, which finds out about trust.
    trust_probed: bool,
    /// The notice offers "Confiar en este repositorio".
    pub offer_trust: bool,
    /// Set by any language answer refused for trust.
    refused: host::Refused,
}

impl Ide {
    pub fn new(session: String, worktree: PathBuf, ask: Ask, theme: Theme) -> Ide {
        Ide {
            on: true,
            session,
            worktree,
            ask,
            theme,
            side: Some(Side::Explorer),
            focus: Focus::Side,
            rows: Vec::new(),
            expanded: BTreeSet::new(),
            row_at: 0,
            tree_error: None,
            rows_seq: 0,
            tabs: Vec::new(),
            active: 0,
            history: History::default(),
            quick: None,
            search: Search::default(),
            commits: None,
            commit_filter: String::new(),
            notice: None,
            generation: 0,
            watching: false,
            recent: Vec::new(),
            chord: false,
            revealing: None,
            menu: None,
            naming: None,
            name: String::new(),
            confirm: None,
            error: None,
            state_file: None,
            side_width: SIDE_WIDTH,
            hidden_side: None,
            dragging: false,
            wide: true,
            page: Page::Files,
            files_open: false,
            commits_open: false,
            artifacts_open: false,
            prs_open: false,
            last_file: None,
            trust_question: false,
            trust_asked: false,
            trust_probed: false,
            offer_trust: false,
            refused: host::Refused::default(),
        }
    }

    /// Keeps the open folders in `file`, and opens the ones kept there last time.
    pub fn keep_folders_in(&mut self, file: PathBuf) {
        self.expanded = files::load_expanded(&file, &self.worktree);
        self.state_file = Some(file);
    }

    fn folders_changed(&self) {
        if let Some(file) = &self.state_file
            && let Err(e) = files::save_expanded(file, &self.worktree, &self.expanded)
        {
            eprintln!("hangar-next: could not keep the explorer's open folders: {e}");
        }
    }

    /// What the view needs to load when it opens: the tree, and the watch that keeps it fresh.
    pub fn start(&mut self) -> Task<Msg> {
        let mut tasks = vec![self.load_rows()];
        if !self.watching {
            self.watching = true;
            tasks.push(self.watch());
        }
        Task::batch(tasks)
    }

    /// Starts the language server of the open file right after the repository was trusted,
    /// so the next hover finds it running.
    fn start_language(&self, then: fn(CodeReply) -> Msg) -> Task<Msg> {
        let Some(path) = self.editor().and_then(Editor::path).map(Path::to_path_buf) else {
            return Task::none();
        };
        let cursor = hangar_proto::code::Cursor {
            worktree: self.worktree.clone(),
            path,
            at: hangar_proto::code::Point { line: 0, column: 0 },
            text: None,
        };
        self.request(CodeRequest::Symbols { cursor }, then)
    }

    fn host(&self) -> DaemonHost {
        DaemonHost {
            ask: self.ask.clone(),
            worktree: self.worktree.clone(),
            refused: self.refused.clone(),
        }
    }

    /// A language answer was refused because the repository is not trusted: the question the
    /// first time in this window, the notice with "Confiar en este repositorio" after that.
    fn refused_for_trust(&mut self, why: host::Refusal) {
        if why == host::Refusal::NotAsked && !self.trust_asked {
            self.trust_asked = true;
            self.trust_question = true;
        } else if !self.offer_trust && !self.trust_question {
            self.offer_trust = true;
            self.notice = Some(match why {
                host::Refusal::NotAsked => hangar_proto::code::UNTRUSTED.into(),
                host::Refusal::Declined => hangar_proto::code::DECLINED.into(),
            });
        }
    }

    fn request(&self, request: CodeRequest, then: fn(CodeReply) -> Msg) -> Task<Msg> {
        let reply = (self.ask)(request);
        wait(move || then(reply.recv().unwrap_or_else(|_| Err(host::LOST.into()))))
    }

    fn load_rows(&mut self) -> Task<Msg> {
        self.rows_seq += 1;
        let seq = self.rows_seq;
        let request = CodeRequest::Rows {
            worktree: self.worktree.clone(),
            expanded: self.expanded.iter().cloned().collect(),
        };
        let reply = (self.ask)(request);
        wait(move || Msg::Rows(seq, reply.recv().unwrap_or_else(|_| Err(host::LOST.into()))))
    }

    fn watch(&self) -> Task<Msg> {
        let wait_ms = if self.generation == 0 { 0 } else { WATCH_MS };
        let request =
            CodeRequest::Watch { worktree: self.worktree.clone(), since: self.generation, wait_ms };
        self.request(request, Msg::Changed)
    }

    /// The open file the files page shows: the active tab when it is a file, else the file
    /// that was on screen before a review took the view.
    pub fn file_at(&self) -> Option<usize> {
        if matches!(self.tabs.get(self.active), Some(Tab::File(_))) {
            return Some(self.active);
        }
        let last = self.last_file.as_deref();
        self.tabs
            .iter()
            .position(|t| matches!(t, Tab::File(e) if last.is_some() && e.path() == last))
            .or_else(|| self.tabs.iter().rposition(|t| matches!(t, Tab::File(_))))
    }

    /// The open review of `base`.
    pub fn review(&self, base: &ReviewBase) -> Option<&Review> {
        self.tabs.iter().find_map(|t| match t {
            Tab::Review(r) if r.base == *base => Some(r.as_ref()),
            _ => None,
        })
    }

    /// The bases of the open reviews, in the order they were opened.
    pub fn reviews(&self) -> Vec<ReviewBase> {
        self.tabs
            .iter()
            .filter_map(|t| match t {
                Tab::Review(r) => Some(r.base.clone()),
                _ => None,
            })
            .collect()
    }

    /// Puts a page on screen: the files (opening the explorer when nothing is open), a
    /// review (read again) or the commits (read the first time).
    pub fn show_page(&mut self, page: Page) -> Task<Msg> {
        match page {
            Page::Files => {
                self.page = Page::Files;
                self.files_open = true;
                if let Some(at) = self.file_at() {
                    self.active = at;
                } else if self.side.is_none() {
                    self.side = Some(Side::Explorer);
                    self.focus = Focus::Side;
                }
                Task::none()
            }
            Page::Review(base) => self.show_review(base),
            Page::Artifacts => {
                self.page = Page::Artifacts;
                self.artifacts_open = true;
                Task::none()
            }
            Page::PullRequests => {
                self.page = Page::PullRequests;
                self.prs_open = true;
                Task::none()
            }
            Page::Commits => {
                self.page = Page::Commits;
                self.commits_open = true;
                if self.commits.is_none() {
                    let worktree = self.worktree.clone();
                    return wait(move || Msg::CommitsRead(vcs::log(&worktree, COMMITS)));
                }
                Task::none()
            }
        }
    }

    /// Closes a page's tab: the files, a review or the commits. The page on screen goes to
    /// another one still open.
    pub fn close_page(&mut self, page: &Page) {
        match page {
            Page::Files => self.files_open = false,
            Page::Commits => self.commits_open = false,
            Page::Artifacts => self.artifacts_open = false,
            Page::PullRequests => self.prs_open = false,
            Page::Review(base) => {
                let at =
                    self.tabs.iter().position(|t| matches!(t, Tab::Review(r) if r.base == *base));
                if let Some(at) = at {
                    self.close_tab(at);
                }
            }
        }
        if self.page == *page {
            self.page = match self.reviews().last() {
                Some(base) => Page::Review(base.clone()),
                None if self.commits_open => Page::Commits,
                None if self.artifacts_open => Page::Artifacts,
                None if self.prs_open => Page::PullRequests,
                None => Page::Files,
            };
        }
        // Nothing left to show: the pane goes back to where it was before the code view.
        let open = self.files_open || self.commits_open || self.artifacts_open || self.prs_open;
        if !open && self.reviews().is_empty() {
            self.on = false;
        }
    }

    /// The open file when it is Markdown or HTML and the files page is on screen: what
    /// "Vista previa" shows.
    pub fn previewable(&self) -> Option<PathBuf> {
        let path = self.editor()?.path()?;
        let named = path.to_string_lossy();
        (self.page == Page::Files && hangar_core::session_links::is_document_path(&named))
            .then(|| path.to_path_buf())
    }

    pub fn editor(&self) -> Option<&Editor> {
        match self.tabs.get(self.file_at()?)? {
            Tab::File(e) => Some(e),
            Tab::Review(_) => None,
        }
    }

    fn editor_mut(&mut self) -> Option<&mut Editor> {
        let at = self.file_at()?;
        match self.tabs.get_mut(at)? {
            Tab::File(e) => Some(e),
            Tab::Review(_) => None,
        }
    }

    /// Something over the view takes Esc: quick open, the menu, the name box, a dialog.
    pub fn modal(&self) -> bool {
        self.quick.is_some()
            || self.menu.is_some()
            || self.naming.is_some()
            || self.confirm.is_some()
            || self.error.is_some()
            || self.trust_question
    }

    /// Whether an editor needs `poll` on the next frame.
    pub fn busy(&self) -> bool {
        self.tabs.iter().any(|t| matches!(t, Tab::File(e) if e.busy()))
    }

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Editor(message) => self.editor_message(message),
            Msg::Diff(message) => self.diff_message_in(None, message),
            Msg::ShowSide(side) => {
                self.focus = Focus::Side;
                if self.side == Some(side) && side != Side::Search {
                    self.side = None;
                    self.focus = Focus::Editor;
                    return Task::none();
                }
                self.side = Some(side);
                if side == Side::Search {
                    return iced::widget::operation::focus(iced::widget::Id::new(SEARCH_INPUT));
                }
                Task::none()
            }
            Msg::Rows(seq, reply) => {
                if seq == 0 || seq != self.rows_seq {
                    return Task::none();
                }
                match reply {
                    Ok(CodeAnswer::Rows { rows }) => {
                        self.rows = rows;
                        if let Some(rel) = self.revealing.take()
                            && let Some(at) = self.rows.iter().position(|r| r.path == rel)
                        {
                            self.row_at = at;
                        }
                        self.row_at = self.row_at.min(self.rows.len().saturating_sub(1));
                        self.tree_error = None;
                    }
                    Ok(other) => self.tree_error = Some(format!("Respuesta inesperada: {other:?}")),
                    Err(e) => self.tree_error = Some(e),
                }
                Task::none()
            }
            Msg::RowClicked(path) => {
                self.focus = Focus::Side;
                self.naming = None;
                let Some(at) = self.rows.iter().position(|r| r.path == path) else {
                    return Task::none();
                };
                self.row_at = at;
                self.activate_row(at)
            }
            Msg::RowMenu(path) => {
                let path = path.unwrap_or_default();
                let row = self.rows.iter().find(|r| r.path == path);
                self.menu = Some(TreeMenu {
                    is_dir: row.is_none_or(|r| r.is_dir),
                    changed: row.is_some_and(|r| r.change.is_some()),
                    path,
                    at: iced::Point::ORIGIN,
                });
                Task::none()
            }
            Msg::MenuClose => {
                self.menu = None;
                Task::none()
            }
            Msg::MenuPick(item) => self.menu_pick(item),
            Msg::NewFile => {
                let dir = self.selected_dir();
                self.begin(files::Pending::NewFile(dir))
            }
            Msg::NewFolder => {
                let dir = self.selected_dir();
                self.begin(files::Pending::NewFolder(dir))
            }
            Msg::CollapseAll => {
                self.expanded.clear();
                self.folders_changed();
                self.load_rows()
            }
            Msg::ReloadTree => self.load_rows(),
            Msg::NameInput(text) => {
                self.name = text;
                Task::none()
            }
            Msg::NameSubmit => self.name_submit(),
            Msg::ConfirmDelete(yes) => {
                let Some(path) = self.confirm.take() else { return Task::none() };
                if !yes {
                    return Task::none();
                }
                match files::delete(&path) {
                    Ok(()) => self.load_rows(),
                    Err(e) => {
                        self.error = Some(e);
                        Task::none()
                    }
                }
            }
            Msg::ErrorClose => {
                self.error = None;
                Task::none()
            }
            Msg::TrustProbe(reply) => {
                if let Some(why) = reply.as_ref().ok().and_then(host::refusal) {
                    self.refused_for_trust(why);
                }
                Task::none()
            }
            Msg::TrustLater => {
                // Esc records nothing: the next window asks again.
                self.trust_question = false;
                Task::none()
            }
            Msg::TrustAnswer(trust) => {
                self.trust_question = false;
                if self.offer_trust {
                    self.offer_trust = false;
                    self.notice = None;
                }
                let worktree = self.worktree.clone();
                self.request(CodeRequest::Trust { worktree, trust }, Msg::Trusted)
            }
            Msg::Trusted(reply) => match reply {
                Ok(CodeAnswer::Trust { trusted: true, .. }) => {
                    self.start_language(|_| Msg::Notice(None))
                }
                Ok(_) => Task::none(),
                Err(e) => {
                    self.error = Some(format!("No pude guardar la respuesta: {e}"));
                    Task::none()
                }
            },
            Msg::SearchIn(folder) => {
                self.search.inside = folder;
                let shown = self.run(Cmd::Search);
                Task::batch([shown, self.run_search()])
            }
            Msg::Terminal(_) | Msg::Preview(_) => Task::none(),
            Msg::SideDrag(on) => {
                self.dragging = on;
                if !on && let Some(file) = &self.state_file {
                    files::save_width(&file.with_file_name("code-view.json"), self.side_width);
                }
                Task::none()
            }
            Msg::SideMove(x) => {
                if self.dragging {
                    self.side_width = x.clamp(SIDE_MIN, SIDE_MAX);
                }
                Task::none()
            }
            Msg::Changed(reply) => self.changed(reply),
            Msg::Open(path, at) => self.open(&path, at),
            Msg::SelectTab(key) => {
                if let Some(at) = self.tab_at(&key) {
                    self.active = at;
                    self.focus = Focus::Editor;
                    match &key {
                        TabKey::File(path) => {
                            self.page = Page::Files;
                            self.last_file = Some(path.clone());
                        }
                        TabKey::Review(base) => self.page = Page::Review(base.clone()),
                    }
                }
                Task::none()
            }
            Msg::DiffIn(base, message) => self.diff_message_in(Some(base), message),
            Msg::CloseTab(key) => {
                if let Some(at) = self.tab_at(&key) {
                    self.close_tab(at);
                }
                Task::none()
            }
            Msg::QuickInput(text) => self.quick_input(text),
            Msg::QuickFiles(seq, reply) => {
                if let Some(quick) = self.quick.as_mut().filter(|q| q.seq == seq) {
                    match reply {
                        Ok(CodeAnswer::Files { paths, total }) => {
                            quick.files = paths;
                            quick.total = total;
                            quick.at = 0;
                        }
                        Ok(_) => {}
                        Err(e) => self.notice = Some(e),
                    }
                }
                Task::none()
            }
            Msg::QuickSymbols(seq, reply) => {
                if let Some(quick) = self.quick.as_mut().filter(|q| q.seq == seq) {
                    match reply {
                        Ok(CodeAnswer::Found { symbols, index }) => {
                            quick.symbols = symbols;
                            quick.from_index = index;
                            quick.at = 0;
                        }
                        Ok(_) => {}
                        Err(e) => self.notice = Some(e),
                    }
                }
                Task::none()
            }
            Msg::QuickPick(at) => {
                if let Some(q) = self.quick.as_mut() {
                    q.at = at;
                }
                self.quick_submit()
            }
            Msg::QuickSubmit => self.quick_submit(),
            Msg::SearchInput(text) => {
                self.search.query = text;
                self.run_search()
            }
            Msg::SearchInclude(text) => {
                self.search.include = text;
                self.run_search()
            }
            Msg::SearchToggle(option) => {
                let s = &mut self.search;
                match option {
                    SearchOption::Case => s.case = !s.case,
                    SearchOption::Word => s.word = !s.word,
                    SearchOption::Regex => s.regex = !s.regex,
                }
                self.run_search()
            }
            Msg::SearchDone(seq, result) => {
                if seq == self.search.seq {
                    self.search.running = false;
                    match result {
                        Ok((hits, truncated)) => {
                            self.search.hits = hits;
                            self.search.truncated = truncated;
                            self.search.error = None;
                        }
                        Err(e) => self.search.error = Some(e),
                    }
                }
                Task::none()
            }
            Msg::SearchMore => {
                self.search.shown += view::SHOW_MORE;
                Task::none()
            }
            Msg::SearchReplaceToggle => {
                self.search.replace = match self.search.replace.take() {
                    Some(_) => None,
                    None => Some(String::new()),
                };
                Task::none()
            }
            Msg::SearchReplaceInput(text) => {
                self.search.replace = Some(text);
                Task::none()
            }
            Msg::ReplaceHit(path, line) => {
                let hit = self.search.hits.iter().find(|h| h.path == path && h.line == line);
                let Some(hit) = hit else { return Task::none() };
                let target = replace::Target { path, line: Some((line, hit.text.clone())) };
                self.replace(vec![target])
            }
            Msg::ReplaceAll => {
                let mut paths: Vec<PathBuf> = Vec::new();
                for hit in &self.search.hits {
                    if !paths.contains(&hit.path) {
                        paths.push(hit.path.clone());
                    }
                }
                let targets =
                    paths.into_iter().map(|path| replace::Target { path, line: None }).collect();
                self.replace(targets)
            }
            Msg::Replaced(disk, open) => {
                let mut words = replace::notice(&disk, &open);
                if self.search.truncated {
                    words.push_str("; solo en los archivos listados");
                }
                self.notice = Some(words);
                self.run_search()
            }
            Msg::HunkApplied(action, result) => {
                self.notice = Some(match (action, result) {
                    (HunkAction::Stage, Ok(())) => "Bloque preparado".into(),
                    (HunkAction::Unstage, Ok(())) => "Bloque quitado de preparados".into(),
                    (HunkAction::Stage, Err(e)) => format!("No se pudo preparar el bloque: {e}"),
                    (HunkAction::Unstage, Err(e)) => {
                        format!("No se pudo quitar el bloque de preparados: {e}")
                    }
                });
                let bases: Vec<ReviewBase> = self
                    .tabs
                    .iter()
                    .filter_map(|t| match t {
                        Tab::Review(r) => Some(r.base.clone()),
                        _ => None,
                    })
                    .collect();
                Task::batch(bases.into_iter().map(|b| self.load_review(b)))
            }
            Msg::CommitFilter(text) => {
                self.commit_filter = text;
                Task::none()
            }
            Msg::CommitsReload => {
                let worktree = self.worktree.clone();
                wait(move || Msg::CommitsRead(vcs::log(&worktree, COMMITS)))
            }
            Msg::CommitsRead(commits) => {
                self.commits = Some(commits);
                Task::none()
            }
            Msg::Reviewed(base, reply) => self.reviewed(base, reply),
            Msg::ReviewFile(base, path, reply) => {
                if let Some(view) = self.review_mut(&base).and_then(|r| r.view.as_mut())
                    && let Some(file) = view.file_index(&path)
                    && let Ok(CodeAnswer::File { file: Some(f) }) = reply
                {
                    view.replace_file(file, f.diff);
                }
                Task::none()
            }
            Msg::ReviewText(base, path, text) => {
                if let Some(view) = self.review_mut(&base).and_then(|r| r.view.as_mut())
                    && let Some(file) = view.file_index(&path)
                    && let Some(text) = text
                {
                    view.set_text(file, &text);
                }
                Task::none()
            }
            Msg::Run(cmd) => self.run(cmd),
            Msg::Escape => {
                if self.quick.take().is_some() {
                    self.focus = Focus::Editor;
                }
                self.menu = None;
                self.naming = None;
                self.confirm = None;
                self.error = None;
                Task::none()
            }
            Msg::Notice(notice) => {
                self.offer_trust = false;
                self.notice = notice;
                Task::none()
            }
            Msg::Script(_) | Msg::Up(_) => Task::none(),
            Msg::Poll => {
                let host = self.host();
                let mut outcomes = Vec::new();
                for tab in &mut self.tabs {
                    if let Tab::File(e) = tab
                        && e.busy()
                    {
                        e.rest(&host);
                        outcomes.extend(e.poll());
                    }
                }
                let refused = self.refused.lock().ok().and_then(|mut slot| slot.take());
                if let Some(why) = refused {
                    self.refused_for_trust(why);
                }
                self.outcomes(outcomes)
            }
        }
    }

    fn editor_message(&mut self, message: EditorMessage) -> Task<Msg> {
        if let EditorMessage::Key { key, physical, modifiers, text } = &message {
            if let Some(cmd) = shortcut(key, *modifiers) {
                return self.run(cmd);
            }
            if self.hand_back(key, *physical, *modifiers, text.as_deref()) {
                return Task::done(Msg::Up(press(key, *physical, *modifiers)));
            }
        }
        if matches!(message, EditorMessage::Pointer(_)) {
            self.focus = Focus::Editor;
        }
        let host = self.host();
        let Some(editor) = self.editor_mut() else { return Task::none() };
        let (task, outcomes) = editor.update(message, &host);
        let task = task.map(Msg::Editor);
        Task::batch([task, self.outcomes(outcomes)])
    }

    /// Whether a key the editor's canvas took is one it has no use for (the window's Ctrl+K,
    /// its leader, Ctrl+B), which then goes back to the window. Follows Ctrl+K chords, so the
    /// second key of Ctrl+K Ctrl+0 stays the editor's.
    fn hand_back(
        &mut self,
        key: &Key,
        physical: keyboard::key::Physical,
        modifiers: Modifiers,
        text: Option<&str>,
    ) -> bool {
        let chord = std::mem::take(&mut self.chord);
        let command = hangar_editor::keymap::command(key, physical, modifiers, text, chord);
        self.chord = command == Some(Command::Chord);
        command.is_none() && (modifiers.control() || modifiers.alt())
    }

    /// Does what only the window can for an editor: other files, the shared history, writing
    /// a rename to files that are not open.
    fn outcomes(&mut self, outcomes: Vec<Outcome>) -> Task<Msg> {
        let mut tasks = Vec::new();
        for outcome in outcomes {
            match outcome {
                Outcome::Navigate { from, to } => {
                    self.history.push(from);
                    if self.editor().and_then(Editor::path) != Some(to.path.as_path()) {
                        tasks.push(self.open(&to.path, Some((to.line, to.col))));
                    }
                }
                // The editor's own places first; with none left, back to where the window was.
                Outcome::Back(current) => match self.history.back(current) {
                    Some(to) => tasks.push(self.go(to)),
                    None => tasks.push(self.run(Cmd::Terminal)),
                },
                Outcome::Forward(current) => {
                    if let Some(to) = self.history.forward(current) {
                        tasks.push(self.go(to));
                    }
                }
                Outcome::RenameEdits(files) => tasks.push(self.rename_elsewhere(files)),
                Outcome::Saved(path) => {
                    self.notice = Some(format!("Guardado {}", self.shown(&path)));
                }
            }
        }
        Task::batch(tasks)
    }

    fn go(&mut self, to: Location) -> Task<Msg> {
        self.open(&to.path, Some((to.line, to.col)))
    }

    /// A replace from the search panel: open tabs change in their buffers (saved or not, so
    /// nothing typed is lost), the other files on disk off the window's thread.
    fn replace(&mut self, targets: Vec<replace::Target>) -> Task<Msg> {
        let Some(pattern) = self.search.pattern() else { return Task::none() };
        let mut on_disk = Vec::new();
        let mut open = replace::Done::default();
        for target in targets {
            let editor = self.tabs.iter_mut().find_map(|t| match t {
                Tab::File(e) if e.path() == Some(target.path.as_path()) => Some(e),
                _ => None,
            });
            let Some(editor) = editor else {
                on_disk.push(target);
                continue;
            };
            match replace::edits(&editor.buffer().text(), &target, &pattern) {
                Ok(edits) => {
                    open.files += 1;
                    open.changes += edits.len();
                    editor.apply_edits(&edits);
                }
                Err(replace::Skip::Stale) => open.stale.push(target.path),
                Err(replace::Skip::Nothing) => {}
            }
        }
        wait(move || Msg::Replaced(replace::write(on_disk, &pattern), open))
    }

    /// A rename's edits: open editors change in place, the other files on disk.
    fn rename_elsewhere(&mut self, files: Vec<glue::FileEdits>) -> Task<Msg> {
        let mut on_disk = Vec::new();
        for file in files {
            let open = self.tabs.iter_mut().find_map(|t| match t {
                Tab::File(e) if e.path() == Some(file.path.as_path()) => Some(e),
                _ => None,
            });
            match open {
                Some(editor) => editor.apply_edits(&file.edits),
                None => on_disk.push(file),
            }
        }
        if on_disk.is_empty() {
            return Task::none();
        }
        wait(move || {
            let mut failed = Vec::new();
            let count = on_disk.len();
            for file in on_disk {
                let written = std::fs::read_to_string(&file.path).and_then(|text| {
                    std::fs::write(&file.path, glue::apply_edits_to_text(&text, &file.edits))
                });
                if let Err(e) = written {
                    failed.push(format!("{}: {e}", file.path.display()));
                }
            }
            Msg::Notice(Some(if failed.is_empty() {
                format!("Renombrado también en {count} archivos sin abrir")
            } else {
                format!("No pude escribir {}", failed.join(", "))
            }))
        })
    }

    /// A message of the review of `base`, or of the review on screen.
    fn diff_message_in(&mut self, base: Option<ReviewBase>, message: DiffMessage) -> Task<Msg> {
        if let DiffMessage::Key { key, physical, modifiers } = &message {
            if let Some(cmd) = shortcut(key, *modifiers) {
                return self.run(cmd);
            }
            // The review binds no Ctrl key; those belong to the window.
            if modifiers.control() {
                return Task::done(Msg::Up(press(key, *physical, *modifiers)));
            }
        }
        if matches!(message, DiffMessage::Press { .. }) {
            self.focus = Focus::Editor;
        }
        let base = match (base, &self.page) {
            (Some(base), _) => base,
            (None, Page::Review(base)) => base.clone(),
            (None, _) => match self.tabs.get(self.active) {
                Some(Tab::Review(r)) => r.base.clone(),
                _ => return Task::none(),
            },
        };
        let Some(view) = self.review_mut(&base).and_then(|r| r.view.as_mut()) else {
            return Task::none();
        };
        let (task, outcomes) = view.update(message);
        let mut tasks = vec![task.map(Msg::Diff)];
        for outcome in outcomes {
            tasks.push(self.diff_outcome(&base, outcome));
        }
        Task::batch(tasks)
    }

    fn diff_outcome(&mut self, base: &ReviewBase, outcome: DiffOutcome) -> Task<Msg> {
        match outcome {
            DiffOutcome::Open { path, line } => {
                let path = host::absolute(&self.worktree, &path);
                self.open(&path, Some((line.saturating_sub(1) as usize, 0)))
            }
            DiffOutcome::Viewed { path, viewed } => {
                let request = CodeRequest::SetViewed {
                    session: self.session.clone(),
                    base: base.clone(),
                    path,
                    viewed,
                };
                self.request(request, |reply| match reply {
                    Ok(_) => Msg::Notice(None),
                    Err(e) => Msg::Notice(Some(format!("No se guardó el visto: {e}"))),
                })
            }
            DiffOutcome::NeedText { path, .. } => {
                let full = host::absolute(&self.worktree, Path::new(&path));
                let base = base.clone();
                wait(move || Msg::ReviewText(base, path, std::fs::read_to_string(full).ok()))
            }
            DiffOutcome::Hunk { path, at, action } => {
                let worktree = self.worktree.clone();
                let (base, reverse) = match action {
                    HunkAction::Stage => (Base::WorkingTree, false),
                    HunkAction::Unstage => (Base::Index, true),
                };
                wait(move || {
                    let applied = stage::apply_hunk(&worktree, &base, &path, at, reverse);
                    Msg::HunkApplied(action, applied.map_err(|e| format!("{e:#}")))
                })
            }
            DiffOutcome::LoadFile { path, .. } => {
                let request = CodeRequest::ReviewFile {
                    session: self.session.clone(),
                    base: base.clone(),
                    path: path.clone(),
                };
                let reply = (self.ask)(request);
                let base = base.clone();
                wait(move || {
                    Msg::ReviewFile(
                        base,
                        path,
                        reply.recv().unwrap_or_else(|_| Err(host::LOST.into())),
                    )
                })
            }
        }
    }

    fn review_mut(&mut self, base: &ReviewBase) -> Option<&mut Review> {
        self.tabs.iter_mut().find_map(|t| match t {
            Tab::Review(r) if r.base == *base => Some(r.as_mut()),
            _ => None,
        })
    }

    /// Opens the review of `base` in its tab, or goes to it, and asks the daemon for it.
    pub fn show_review(&mut self, base: ReviewBase) -> Task<Msg> {
        // The review has its own tree of changed files and shows without the side panel.
        self.page = Page::Review(base.clone());
        let at = self.tabs.iter().position(|t| matches!(t, Tab::Review(r) if r.base == base));
        match at {
            Some(at) => self.active = at,
            None => {
                self.tabs.push(Tab::Review(Box::new(Review {
                    base: base.clone(),
                    view: None,
                    error: None,
                    from: None,
                    reveal: None,
                })));
                self.active = self.tabs.len() - 1;
            }
        }
        self.focus = Focus::Editor;
        self.load_review(base)
    }

    fn load_review(&self, base: ReviewBase) -> Task<Msg> {
        let request = CodeRequest::Review { session: self.session.clone(), base: base.clone() };
        let reply = (self.ask)(request);
        wait(move || Msg::Reviewed(base, reply.recv().unwrap_or_else(|_| Err(host::LOST.into()))))
    }

    fn reviewed(&mut self, base: ReviewBase, reply: CodeReply) -> Task<Msg> {
        let theme = self.theme;
        let mut needs = Vec::new();
        let Some(review) = self.review_mut(&base) else { return Task::none() };
        match reply {
            Ok(CodeAnswer::Review { files, from, .. }) => {
                let mut viewed = Viewed::default();
                let diffs: Vec<_> = files
                    .into_iter()
                    .map(|f| {
                        viewed.set(&f.diff, f.viewed);
                        f.diff
                    })
                    .collect();
                let title = format!("Revisión · {}", base_label(&base));
                // Keep the reader's place and layout when the agent changes something.
                let split = review.view.as_ref().is_none_or(|v| v.split);
                let full = review.view.as_ref().is_some_and(|v| v.full);
                let mut view = DiffView::new(title, diffs, viewed, theme);
                view.set_hunk_action(hunk_action(&base));
                if !split {
                    let _ = view.update(DiffMessage::SetSplit(false));
                }
                if let Some(file) = review.reveal.take().and_then(|p| view.file_index(&p)) {
                    let _ = view.update(DiffMessage::Reveal(file));
                }
                if full {
                    let (_, outcomes) = view.update(DiffMessage::SetFull(true));
                    needs.extend(outcomes);
                }
                review.view = Some(view);
                review.from = Some(from);
                review.error = None;
            }
            Ok(other) => review.error = Some(format!("Respuesta inesperada: {other:?}")),
            Err(e) => review.error = Some(e),
        }
        // "Archivo completo" stays on when the agent changes something: read the texts again.
        let tasks: Vec<_> = needs.into_iter().map(|o| self.diff_outcome(&base, o)).collect();
        Task::batch(tasks)
    }

    fn changed(&mut self, reply: CodeReply) -> Task<Msg> {
        let mut tasks = Vec::new();
        match reply {
            Ok(CodeAnswer::Changed { generation, paths, git, everything }) => {
                let first = self.generation == 0;
                self.generation = generation;
                if !first && (everything || git || !paths.is_empty()) {
                    tasks.push(self.load_rows());
                    for tab in &mut self.tabs {
                        if let Tab::File(e) = tab {
                            let _ = e.check_disk();
                        }
                    }
                    let bases: Vec<ReviewBase> = self
                        .tabs
                        .iter()
                        .filter_map(|t| match t {
                            Tab::Review(r) => Some(r.base.clone()),
                            _ => None,
                        })
                        .collect();
                    tasks.extend(bases.into_iter().map(|b| self.load_review(b)));
                }
                if self.on {
                    tasks.push(self.watch());
                } else {
                    self.watching = false;
                }
            }
            // The daemon refused (the session went away) or the link dropped: stop watching
            // until the view opens again.
            _ => self.watching = false,
        }
        Task::batch(tasks)
    }

    /// A click or Enter on a tree row: a folder opens or closes, a file opens in a tab.
    fn activate_row(&mut self, at: usize) -> Task<Msg> {
        let Some(row) = self.rows.get(at).cloned() else { return Task::none() };
        if row.is_dir {
            if row.expanded {
                self.expanded.remove(&row.path);
            } else {
                self.expanded.insert(row.path);
            }
            self.folders_changed();
            return self.load_rows();
        }
        let path = host::absolute(&self.worktree, Path::new(&row.path));
        self.open(&path, None)
    }

    /// Opens `path` in its tab (a new one the first time) and puts the cursor there.
    pub fn open(&mut self, path: &Path, at: Option<(usize, usize)>) -> Task<Msg> {
        let existing =
            self.tabs.iter().position(|t| matches!(t, Tab::File(e) if e.path() == Some(path)));
        let index = match existing {
            Some(i) => i,
            None => match Editor::open(path, self.theme, None) {
                Ok(mut editor) => {
                    editor.minimap = editor.minimap && self.wide;
                    self.tabs.push(Tab::File(Box::new(editor)));
                    self.tabs.len() - 1
                }
                Err(e) => {
                    let why = match e {
                        OpenError::TooLarge(bytes) => {
                            format!("pesa {} MB, más de lo que abre el editor", bytes >> 20)
                        }
                        OpenError::Binary => "es binario".into(),
                        OpenError::Io(e) => e,
                    };
                    self.notice = Some(format!("No abrí {}: {why}", self.shown(path)));
                    return Task::none();
                }
            },
        };
        self.active = index;
        self.page = Page::Files;
        self.files_open = true;
        self.last_file = Some(path.to_path_buf());
        self.focus = Focus::Editor;
        if let (Some((line, col)), Some(editor)) = (at, self.editor_mut()) {
            editor.go_to(line, col);
        }
        // The first file finds out whether the repository is trusted, so the question comes
        // when the code view opens rather than at the first hover.
        let probe = if self.trust_probed {
            Task::none()
        } else {
            self.trust_probed = true;
            self.start_language(Msg::TrustProbe)
        };
        let reveal = match host::relative(&self.worktree, path) {
            Some(rel) => {
                palette::remember(&mut self.recent, rel.clone());
                self.reveal(rel)
            }
            None => Task::none(),
        };
        Task::batch([probe, reveal])
    }

    /// Opens the tree down to a file and puts its row under the cursor, as VS Code does.
    fn reveal(&mut self, rel: String) -> Task<Msg> {
        let mut opened = false;
        let mut folder = String::new();
        for part in rel.split('/').collect::<Vec<_>>().split_last().map_or(&[][..], |(_, d)| d) {
            if !folder.is_empty() {
                folder.push('/');
            }
            folder.push_str(part);
            opened |= self.expanded.insert(folder.clone());
        }
        if opened {
            self.folders_changed();
        }
        let at = self.rows.iter().position(|r| r.path == rel);
        self.revealing = Some(rel);
        match at {
            Some(at) if !opened => {
                self.row_at = at;
                self.revealing = None;
                Task::none()
            }
            _ => self.load_rows(),
        }
    }

    fn close_tab(&mut self, at: usize) {
        if at >= self.tabs.len() {
            return;
        }
        // As the GTK window does, closing a tab with unsaved edits saves them first; a save
        // that fails (someone else wrote the file, the disk refused) keeps the tab open.
        if let Tab::File(e) = &mut self.tabs[at]
            && e.is_dirty()
            && let Err(why) = e.save()
        {
            let title = self.tabs[at].title();
            self.notice = Some(format!("No guardé {title}, la pestaña sigue abierta: {why}"));
            return;
        }
        self.tabs.remove(at);
        if self.active >= at && self.active > 0 {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
    }

    fn shown(&self, path: &Path) -> String {
        host::relative(&self.worktree, path).unwrap_or_else(|| path.display().to_string())
    }

    pub fn run(&mut self, cmd: Cmd) -> Task<Msg> {
        match cmd {
            Cmd::QuickOpen => self.open_quick(String::new()),
            Cmd::Palette => self.open_quick(">".into()),
            Cmd::Explorer => {
                self.side = Some(Side::Explorer);
                self.focus = Focus::Side;
                Task::none()
            }
            Cmd::Search => {
                self.side = Some(Side::Search);
                self.focus = Focus::Side;
                Task::batch([
                    iced::widget::operation::focus(iced::widget::Id::new(SEARCH_INPUT)),
                    iced::widget::operation::select_all(iced::widget::Id::new(SEARCH_INPUT)),
                ])
            }
            Cmd::Commits => self.show_page(Page::Commits),
            Cmd::Artifacts => self.show_page(Page::Artifacts),
            Cmd::PullRequests => self.show_page(Page::PullRequests),
            Cmd::Preview => match self.previewable() {
                Some(path) => Task::done(Msg::Preview(path)),
                None => Task::none(),
            },
            Cmd::Review(base) => self.show_review(base),
            Cmd::CloseTab => {
                match self.page.clone() {
                    Page::Files => match self.file_at() {
                        Some(at) => self.close_tab(at),
                        None => self.close_page(&Page::Files),
                    },
                    page => self.close_page(&page),
                }
                Task::none()
            }
            // The file tabs only: the reviews and the commits are tabs of the pane's strip.
            Cmd::NextTab | Cmd::PreviousTab => {
                let files: Vec<usize> = (0..self.tabs.len())
                    .filter(|&i| matches!(self.tabs[i], Tab::File(_)))
                    .collect();
                if !files.is_empty() {
                    let here = self.file_at().and_then(|f| files.iter().position(|&i| i == f));
                    let n = files.len();
                    let next = match (here, cmd == Cmd::NextTab) {
                        (Some(h), true) => (h + 1) % n,
                        (Some(h), false) => (h + n - 1) % n,
                        (None, _) => 0,
                    };
                    self.active = files[next];
                    if let Some(Tab::File(e)) = self.tabs.get(self.active) {
                        self.last_file = e.path().map(Path::to_path_buf);
                    }
                    self.page = Page::Files;
                }
                Task::none()
            }
            Cmd::Terminal => {
                self.on = false;
                Task::none()
            }
            Cmd::Minimap => {
                if let Some(e) = self.editor_mut() {
                    e.minimap = !e.minimap;
                }
                Task::none()
            }
            Cmd::WorkspaceSymbols => self.open_quick("#".into()),
            Cmd::ToggleSide => {
                match self.side.take() {
                    Some(side) => {
                        self.hidden_side = Some(side);
                        self.focus = Focus::Editor;
                    }
                    None => {
                        self.side = Some(self.hidden_side.take().unwrap_or(Side::Explorer));
                        self.focus = Focus::Side;
                    }
                }
                Task::none()
            }
            Cmd::Whitespace => {
                if let Some(e) = self.editor_mut() {
                    e.show_whitespace = !e.show_whitespace;
                }
                Task::none()
            }
            Cmd::Editor(command) => {
                if self.editor().is_none() {
                    self.notice = Some("Abrí un archivo primero (Ctrl+P)".into());
                    return Task::none();
                }
                self.focus = Focus::Editor;
                self.editor_message(EditorMessage::Command(command))
            }
        }
    }

    fn open_quick(&mut self, text: String) -> Task<Msg> {
        self.quick = Some(Quick::default());
        let focus = iced::widget::operation::focus(iced::widget::Id::new(QUICK_INPUT));
        Task::batch([
            focus,
            self.quick_input(text),
            iced::widget::operation::move_cursor_to_end(iced::widget::Id::new(QUICK_INPUT)),
        ])
    }

    fn quick_input(&mut self, text: String) -> Task<Msg> {
        let Some(quick) = self.quick.as_mut() else { return Task::none() };
        quick.text = text;
        quick.at = 0;
        quick.seq += 1;
        let seq = quick.seq;
        if let Mode::Workspace(query) = palette::mode(&quick.text) {
            quick.symbols.clear();
            if query.is_empty() {
                return Task::none();
            }
            let request = CodeRequest::WorkspaceSymbols {
                worktree: self.worktree.clone(),
                query: query.to_string(),
                limit: 50,
            };
            let reply = (self.ask)(request);
            return wait(move || {
                Msg::QuickSymbols(seq, reply.recv().unwrap_or_else(|_| Err(host::LOST.into())))
            });
        }
        let Mode::Files(needle) = palette::mode(&quick.text) else { return Task::none() };
        let request = CodeRequest::Query {
            worktree: self.worktree.clone(),
            text: needle.to_string(),
            limit: 50,
            recent: self.recent.clone(),
        };
        let reply = (self.ask)(request);
        wait(move || Msg::QuickFiles(seq, reply.recv().unwrap_or_else(|_| Err(host::LOST.into()))))
    }

    /// How many rows the box lists now.
    pub fn quick_len(&self) -> usize {
        let Some(q) = &self.quick else { return 0 };
        match palette::mode(&q.text) {
            Mode::Files(_) => q.files.len(),
            Mode::Commands(f) => palette::commands(f).len(),
            Mode::Workspace(_) => q.symbols.len(),
            Mode::Line(_) | Mode::Symbols(_) => 1,
        }
    }

    fn quick_submit(&mut self) -> Task<Msg> {
        let Some(quick) = self.quick.take() else { return Task::none() };
        self.focus = Focus::Editor;
        match palette::mode(&quick.text) {
            Mode::Files(_) => match quick.files.get(quick.at) {
                Some(rel) => {
                    let path = host::absolute(&self.worktree, Path::new(rel));
                    self.open(&path, None)
                }
                None => Task::none(),
            },
            Mode::Commands(filter) => match palette::commands(filter).into_iter().nth(quick.at) {
                Some(entry) => self.run(entry.cmd),
                None => Task::none(),
            },
            Mode::Line(target) => match (palette::line_target(target), self.editor_mut()) {
                (Some((line, col)), Some(editor)) => {
                    editor.go_to(line, col);
                    Task::none()
                }
                _ => Task::none(),
            },
            Mode::Symbols(filter) => {
                let filter = filter.to_string();
                let open = self.run(Cmd::Editor(Command::Outline));
                let typed = self.editor_message(EditorMessage::OverlayInput(filter));
                Task::batch([open, typed])
            }
            Mode::Workspace(_) => match quick.symbols.get(quick.at) {
                Some(found) => {
                    let at = found.place.span.start;
                    let path = host::absolute(&self.worktree, &found.place.path);
                    self.open(&path, Some((at.line as usize, at.column as usize)))
                }
                None => Task::none(),
            },
        }
    }

    fn tab_at(&self, key: &TabKey) -> Option<usize> {
        self.tabs.iter().position(|t| t.key() == *key)
    }

    /// The folder of the row under the cursor, relative; "" for the worktree.
    fn selected_dir(&self) -> String {
        match self.rows.get(self.row_at) {
            Some(r) if self.focus == Focus::Side && r.is_dir => r.path.clone(),
            Some(r) if self.focus == Focus::Side => {
                r.path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    /// Opens the inline name box, with the folder it goes in open.
    fn begin(&mut self, pending: files::Pending) -> Task<Msg> {
        let mut tasks = Vec::new();
        if let files::Pending::NewFile(dir) | files::Pending::NewFolder(dir) = &pending
            && !dir.is_empty()
            && self.expanded.insert(dir.clone())
        {
            self.folders_changed();
            tasks.push(self.load_rows());
        }
        self.side = Some(Side::Explorer);
        self.focus = Focus::Side;
        self.name = pending.seed();
        let stem = files::stem_chars(&self.name);
        self.naming = Some(pending);
        let id = iced::widget::Id::new(NAME_INPUT);
        tasks.push(iced::widget::operation::focus(id.clone()));
        tasks.push(iced::widget::operation::select_range(id, 0, stem));
        Task::batch(tasks)
    }

    fn name_submit(&mut self) -> Task<Msg> {
        let Some(pending) = self.naming.take() else { return Task::none() };
        let name = std::mem::take(&mut self.name);
        match files::commit(&self.worktree, &pending, &name) {
            Ok(Some(path)) => {
                let reload = self.load_rows();
                Task::batch([reload, self.open(&path, None)])
            }
            Ok(None) => self.load_rows(),
            Err(e) => {
                self.error = Some(e);
                Task::none()
            }
        }
    }

    /// Does what the explorer's right-click menu entry says.
    fn menu_pick(&mut self, item: MenuItem) -> Task<Msg> {
        let Some(menu) = self.menu.take() else { return Task::none() };
        let full = host::absolute(&self.worktree, Path::new(&menu.path));
        let full = if menu.path.is_empty() { self.worktree.clone() } else { full };
        let dir = menu.dir();
        let copy = |ide: &mut Ide, words: String| {
            ide.notice = Some(format!("Copiado {words}"));
            iced::clipboard::write(words)
        };
        match item {
            MenuItem::NewFile => self.begin(files::Pending::NewFile(dir)),
            MenuItem::NewFolder => self.begin(files::Pending::NewFolder(dir)),
            MenuItem::Rename => self.begin(files::Pending::Rename(menu.path)),
            MenuItem::Delete => {
                self.confirm = Some(full);
                Task::none()
            }
            MenuItem::ViewChanges => {
                let base = ReviewBase::Uncommitted;
                let shown = self.show_review(base.clone());
                if let Some(review) = self.review_mut(&base) {
                    review.reveal = Some(menu.path);
                }
                shown
            }
            MenuItem::CopyPath => copy(self, full.display().to_string()),
            MenuItem::CopyRelative => copy(self, menu.path),
            MenuItem::CopyName => {
                let name = full.file_name().map(|n| n.to_string_lossy().into_owned());
                copy(self, name.unwrap_or_default())
            }
            MenuItem::Duplicate => match files::duplicate(&full) {
                Ok(copy) => {
                    let reload = self.load_rows();
                    Task::batch([reload, self.open(&copy, None)])
                }
                Err(e) => {
                    self.error = Some(e);
                    Task::none()
                }
            },
            MenuItem::Terminal => {
                Task::done(Msg::Terminal(host::absolute(&self.worktree, Path::new(&dir))))
            }
            MenuItem::SearchHere => self.update(Msg::SearchIn((!dir.is_empty()).then_some(dir))),
            MenuItem::OpenFolder | MenuItem::OpenWith => {
                let target = if item == MenuItem::OpenWith {
                    full
                } else {
                    host::absolute(&self.worktree, Path::new(&dir))
                };
                if crate::app::terminal::may_start_programs()
                    && let Err(e) = files::open_outside(&target)
                {
                    self.error = Some(e);
                }
                Task::none()
            }
        }
    }

    fn run_search(&mut self) -> Task<Msg> {
        let s = &mut self.search;
        s.seq += 1;
        let seq = s.seq;
        if s.query.trim().is_empty() {
            s.hits.clear();
            s.truncated = false;
            s.running = false;
            return Task::none();
        }
        s.running = true;
        s.shown = view::SHOW_MORE;
        let query = search::Query {
            needle: s.query.clone(),
            case_sensitive: s.case,
            regex: s.regex,
            whole_word: s.word,
            inside: s.inside.as_ref().map(|rel| host::absolute(&self.worktree, Path::new(rel))),
            include: s.include.trim().to_string(),
        };
        let root = self.worktree.clone();
        wait(move || {
            // A search that dies (a broken pattern deep in a tool) says so instead of spinning.
            let ran = std::panic::catch_unwind(|| search::run(&root, &query, SEARCH_LIMIT));
            let result = match ran {
                Ok(found) => found.map(|r| {
                    (r.hits.into_iter().map(|h| absolute_hit(&root, h)).collect(), r.truncated)
                }),
                Err(_) => Err(NOT_FINISHED.into()),
            };
            Msg::SearchDone(seq, result)
        })
    }

    /// The keys that reach the view without a widget taking them: the tree's, the quick-open
    /// box's arrows and the shortcuts. `None` lets the window's keymap have it.
    pub fn key(&mut self, event: &keyboard::Event) -> Option<Task<Msg>> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else { return None };
        if self.quick.is_some() {
            let len = self.quick_len();
            let quick = self.quick.as_mut()?;
            match key {
                Key::Named(Named::ArrowDown) => {
                    quick.at = (quick.at + 1).min(len.saturating_sub(1))
                }
                Key::Named(Named::ArrowUp) => quick.at = quick.at.saturating_sub(1),
                Key::Named(Named::Escape) => return Some(self.update(Msg::Escape)),
                Key::Named(Named::Enter) => return Some(self.quick_submit()),
                _ => {}
            }
            return Some(Task::none());
        }
        // Only a click answers; Esc asks again in the next window, and no key slips past.
        if self.trust_question {
            return match key {
                Key::Named(Named::Escape) => Some(self.update(Msg::TrustLater)),
                _ => Some(Task::none()),
            };
        }
        if self.error.is_some() || self.confirm.is_some() {
            return match key {
                Key::Named(Named::Escape) => Some(self.update(Msg::Escape)),
                Key::Named(Named::Enter) if self.error.is_some() => {
                    Some(self.update(Msg::ErrorClose))
                }
                _ => Some(Task::none()),
            };
        }
        if let Some(cmd) = shortcut(key, *modifiers) {
            return Some(self.run(cmd));
        }
        if self.naming.is_some() {
            return None;
        }
        if self.focus == Focus::Side && self.side == Some(Side::Explorer) {
            return self.tree_key(key, *modifiers);
        }
        None
    }

    /// neo-tree's keys while the explorer has the focus: `j`/`k` move, `l` or Enter opens,
    /// `h` closes the folder, `y` copies the relative path.
    fn tree_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Msg>> {
        if modifiers.control() || modifiers.alt() {
            return None;
        }
        let last = self.rows.len().saturating_sub(1);
        match key.as_ref() {
            Key::Named(Named::ArrowDown) | Key::Character("j") => {
                self.row_at = (self.row_at + 1).min(last);
            }
            Key::Named(Named::ArrowUp) | Key::Character("k") => {
                self.row_at = self.row_at.saturating_sub(1);
            }
            Key::Named(Named::Home) | Key::Character("g") => self.row_at = 0,
            Key::Named(Named::End) | Key::Character("G") => self.row_at = last,
            Key::Named(Named::Enter) | Key::Character("l") | Key::Named(Named::ArrowRight) => {
                let row = self.rows.get(self.row_at)?;
                if row.is_dir && row.expanded && key.as_ref() != Key::Named(Named::Enter) {
                    self.row_at = (self.row_at + 1).min(last);
                    return Some(Task::none());
                }
                return Some(self.activate_row(self.row_at));
            }
            Key::Character("h") | Key::Named(Named::ArrowLeft) => {
                let row = self.rows.get(self.row_at)?.clone();
                if row.is_dir && row.expanded {
                    return Some(self.activate_row(self.row_at));
                }
                // On a file or a closed folder, go to the folder it is in.
                let parent = (0..self.row_at).rev().find(|&i| self.rows[i].depth < row.depth);
                if let Some(parent) = parent {
                    self.row_at = parent;
                }
            }
            Key::Character("y") => {
                let row = self.rows.get(self.row_at)?;
                self.notice = Some(format!("Copiado {}", row.path));
                return Some(iced::clipboard::write(row.path.clone()));
            }
            Key::Named(Named::Escape) => self.focus = Focus::Editor,
            _ => return None,
        }
        Some(Task::none())
    }
}

/// A key press as the window's keyboard listener reports it.
fn press(key: &Key, physical: keyboard::key::Physical, modifiers: Modifiers) -> keyboard::Event {
    keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key.clone(),
        physical_key: physical,
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    }
}

fn absolute_hit(root: &Path, mut hit: Hit) -> Hit {
    hit.path = host::absolute(root, &hit.path);
    hit
}

/// The code view's own keys, VS Code's: they win over the editor's, which knows none of them.
pub fn shortcut(key: &Key, modifiers: Modifiers) -> Option<Cmd> {
    let ctrl = modifiers.control();
    let shift = modifiers.shift();
    let alt = modifiers.alt();
    if alt {
        return None;
    }
    match key.as_ref() {
        Key::Named(Named::F1) if !ctrl => Some(Cmd::Palette),
        Key::Named(Named::Tab) if ctrl => Some(if shift { Cmd::PreviousTab } else { Cmd::NextTab }),
        Key::Character(c) if ctrl => match (c.to_lowercase().as_str(), shift) {
            ("p", false) => Some(Cmd::QuickOpen),
            ("p", true) => Some(Cmd::Palette),
            ("f", true) => Some(Cmd::Search),
            ("e", true) => Some(Cmd::Explorer),
            ("b", false) => Some(Cmd::ToggleSide),
            ("t", false) => Some(Cmd::WorkspaceSymbols),
            ("g", true) => Some(Cmd::Review(ReviewBase::Session)),
            ("w", false) => Some(Cmd::CloseTab),
            ("v", true) => Some(Cmd::Preview),
            ("`", false) | ("ñ", false) => Some(Cmd::Terminal),
            _ => None,
        },
        _ => None,
    }
}

/// Runs `work` on a thread of its own and hands its message to the window.
fn wait(work: impl FnOnce() -> Msg + Send + 'static) -> Task<Msg> {
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("hangar-next code".into()).spawn(move || {
        let _ = sender.send(work());
    });
    match spawned {
        Ok(_) => Task::perform(receiver, |result| {
            result.unwrap_or(Msg::Notice(Some("El trabajo en segundo plano se cortó".into())))
        }),
        Err(e) => Task::done(Msg::Notice(Some(format!("No pude empezar el trabajo: {e}")))),
    }
}

/// Every session's code view.
#[derive(Default)]
pub struct Ides {
    map: HashMap<String, Ide>,
    /// A `--view code:<what>` waiting to run, and the session it is for.
    pub script: Option<(String, String)>,
    /// The window's state folder, where the explorer keeps its open folders.
    pub state: Option<PathBuf>,
}

impl Ides {
    /// Whether the session's pane shows its code view.
    pub fn on(&self, session: &str) -> bool {
        self.map.get(session).is_some_and(|i| i.on)
    }

    pub fn get(&self, session: &str) -> Option<&Ide> {
        self.map.get(session)
    }

    pub fn get_mut(&mut self, session: &str) -> Option<&mut Ide> {
        self.map.get_mut(session)
    }

    /// Shows the session's code view, made on first use, and starts its loads.
    pub fn show(&mut self, session: &str, worktree: &Path, ask: Ask, theme: Theme) -> &mut Ide {
        let state = self.state.clone();
        let ide = self.map.entry(session.to_string()).or_insert_with(|| {
            let mut ide = Ide::new(session.to_string(), worktree.to_path_buf(), ask, theme);
            if let Some(dir) = state {
                ide.keep_folders_in(dir.join("explorer.json"));
                ide.side_width = files::load_width(&dir.join("code-view.json"))
                    .unwrap_or(SIDE_WIDTH)
                    .clamp(SIDE_MIN, SIDE_MAX);
            }
            ide
        });
        ide.on = true;
        ide
    }

    /// Forgets the code views of sessions that are gone, except one holding unsaved edits.
    pub fn retain(&mut self, alive: impl Fn(&str) -> bool) {
        self.map.retain(|id, ide| {
            alive(id) || ide.tabs.iter().any(|t| matches!(t, Tab::File(e) if e.is_dirty()))
        });
    }

    pub fn hide(&mut self, session: &str) {
        if let Some(ide) = self.map.get_mut(session) {
            ide.on = false;
        }
    }

    /// Frames while an editor waits for colours or a language answer, and Esc while a
    /// quick-open box is open (its text box takes Esc before the window hears it).
    pub fn subscription(&self) -> Subscription<(String, Msg)> {
        let mut subs = Vec::new();
        // A steady tick rather than every frame: a slow server must not redraw at 60 Hz.
        if self.map.values().any(|i| i.on && i.busy()) {
            subs.push(Subscription::run(ticks));
        }
        if let Some(script) = &self.script {
            subs.push(Subscription::run_with(script.clone(), script_stream));
        }
        if self.map.values().any(|i| i.on && i.modal()) {
            subs.push(iced::event::listen_with(escape).map(|m| (String::new(), m)));
        }
        Subscription::batch(subs)
    }

    /// A message for one session's view; an empty session means every open one (Esc).
    pub fn update(&mut self, session: &str, msg: Msg) -> Task<(String, Msg)> {
        if session.is_empty() {
            let tasks: Vec<_> = self
                .map
                .iter_mut()
                .filter(|(_, i)| i.on)
                .map(|(id, ide)| {
                    let id = id.clone();
                    ide.update(msg.clone()).map(move |m| (id.clone(), m))
                })
                .collect();
            return Task::batch(tasks);
        }
        let Some(ide) = self.map.get_mut(session) else { return Task::none() };
        let id = session.to_string();
        ide.update(msg).map(move |m| (id.clone(), m))
    }
}

/// A poll every [`POLL_MS`], from a thread that stops once nobody listens.
fn ticks() -> impl iced::futures::Stream<Item = (String, Msg)> {
    let (mut tx, rx) = iced::futures::channel::mpsc::channel(1);
    let spawned =
        std::thread::Builder::new().name("hangar-next code poll".into()).spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_millis(POLL_MS));
                if let Err(e) = tx.try_send((String::new(), Msg::Poll))
                    && e.is_disconnected()
                {
                    break;
                }
            }
        });
    if let Err(e) = spawned {
        eprintln!("hangar-next: no poll thread for the code view: {e}");
    }
    rx
}

fn script_stream(
    (id, what): &(String, String),
) -> impl iced::futures::Stream<Item = (String, Msg)> + use<> {
    use iced::futures::StreamExt;
    let first = (id.clone(), Msg::Script(what.clone()));
    iced::futures::stream::once(async move { first }).chain(iced::futures::stream::pending())
}

fn escape(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<Msg> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        }) => Some(Msg::Escape),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
