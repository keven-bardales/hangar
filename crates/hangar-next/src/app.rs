//! The window: state, messages and update. Layout follows `brand/png/preview-dark.png`: a top
//! bar, the activity bar, the session sidebar, the main area split into panes of session
//! terminals, and the status bar. Keys go through [`Keymap`] first, so the leader chord and
//! the `Ctrl+Shift` shortcuts reach the same actions; an open overlay (Ctrl+K, the bandeja,
//! "Mientras no estabas", the keyboard session list) reads its own keys before that.
//!
//! The views live in the child modules: `sidebar` (cards, options, the hover card and the card
//! menu) and `overlays` (Ctrl+K, the bandeja, "Mientras no estabas", rename) and `shell` (bars,
//! panes, the guide).

#[path = "artifacts/mod.rs"]
mod artifacts;
mod browser_view;
mod chat;
mod chat_draft;
mod chat_work;
mod cli;
mod code;
mod dialogs;
mod header_menu;
mod media;
mod modes;
mod options_keys;
mod overlays;
mod panel;
mod panes;
mod phone;
mod present;
mod runs;
mod settings;
mod shell;
mod sidebar;
pub(crate) mod tabs;
mod task_prs;
// The measurement of `docs/performance.md`; it brings its own counting allocator.
#[cfg(test)]
#[path = "../benches/perf.rs"]
mod perf;
#[cfg(test)]
mod ui_tests;
#[cfg(test)]
mod ui_tests_artifacts;
#[cfg(test)]
mod ui_tests_beside;
#[cfg(test)]
mod ui_tests_browser;
#[cfg(test)]
mod ui_tests_cards;
#[cfg(test)]
mod ui_tests_chat;
#[cfg(test)]
mod ui_tests_chat2;
#[cfg(test)]
mod ui_tests_chatdata;
#[cfg(test)]
mod ui_tests_cli;
#[cfg(test)]
mod ui_tests_components;
#[cfg(test)]
mod ui_tests_composer;
#[cfg(test)]
mod ui_tests_context;
#[cfg(test)]
mod ui_tests_controls;
#[cfg(test)]
mod ui_tests_default;
#[cfg(test)]
mod ui_tests_fuzz;
#[cfg(test)]
mod ui_tests_panes;
#[cfg(test)]
mod ui_tests_parity;
#[cfg(test)]
mod ui_tests_paste;
#[cfg(test)]
mod ui_tests_picks;
#[cfg(test)]
mod ui_tests_polish;
#[cfg(test)]
mod ui_tests_present;
#[cfg(test)]
mod ui_tests_projects;
#[cfg(test)]
mod ui_tests_prs;
#[cfg(test)]
mod ui_tests_qa;
#[cfg(test)]
mod ui_tests_scroll;
#[cfg(test)]
mod ui_tests_send;
#[cfg(test)]
mod ui_tests_settings;
#[cfg(test)]
mod ui_tests_shell;
#[cfg(test)]
mod ui_tests_snapshots;
#[cfg(test)]
mod ui_tests_speech;
#[cfg(test)]
mod ui_tests_strip;
#[cfg(test)]
mod ui_tests_subagents;
#[cfg(test)]
mod ui_tests_terminal;
// The terminal's links and find bar; `src/terminal/`, beside the grid it reads.
#[path = "terminal/mod.rs"]
pub(crate) mod terminal;

use alacritty_terminal::term::TermMode;
use hangar_core::control::{Action as UiAction, Request};
use hangar_core::status::State;
use hangar_core::terminal::keys::{self, Key, Mods};
use hangar_core::view::{self, Filters, Grouping, Sort};
use hangar_proto::{SessionInfo, Snapshot};
use iced::futures::SinkExt;
use iced::keyboard::{self, key::Named};
use iced::widget::canvas::Cache;
use iced::widget::pane_grid::{self, Axis, Direction, Pane};
use iced::{Font, Point, Subscription, Task, Theme};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::cards::{self, Card};
use crate::chat::worker;
use crate::context::Branch;
use crate::inbox::{self, Change};
use crate::input::{self, Pressed};
use crate::keymap::{self, Action, KeyName, Keymap, Outcome, Stroke};
use crate::link::{self, Batch, DaemonLink, Event, Wake};
use crate::local::{self, Local, Logo, Slow};
use crate::notices;
use crate::quick::{self, Pick, SessionAction};
use crate::screen::{self, Screen, View};
use crate::script::{self, Script};
use crate::terminal_view::{Metrics, Mouse, Surface};
use crate::tokens::{Rgba, Theme as Palette, Tokens};
use chat::{ChatMsg, ChatSession, Dictation, Spoken};

use crate::typography::{FONTS, UI, UI_MEDIUM, UI_STRONG};

/// How long the leader waits for a second key before the guide opens.
const GUIDE_DELAY: Duration = Duration::from_millis(500);
/// How long the pointer rests on a status line before the hover card opens.
const PEEK_DELAY: Duration = Duration::from_millis(350);
/// How long the hover card stays after the pointer left it and the card.
const PEEK_LINGER: Duration = Duration::from_millis(1000);
/// How often the client reads the config and the transcripts.
const LOCAL_EVERY: Duration = Duration::from_secs(2);
/// How long the daemon thread waits for news before checking that the window still listens.
const DAEMON_IDLE: Duration = Duration::from_secs(1);
/// The smallest terminal font size the settings can pick.
const MIN_FONT: f32 = 7.0;
/// How much Ctrl+= and Ctrl+- grow or shrink the whole window, and the zoom's limits.
const ZOOM_STEP: f32 = 0.1;
const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 3.0;
/// How many sessions Ctrl+Tab and Ctrl+K remember.
const RECENT: usize = 20;
/// How often the clock ticks while something on screen counts time: a pulsing dot, the
/// "No molestar" countdown, a dictation, a window size waiting to be kept.
const TICK_EVERY: Duration = Duration::from_secs(1);
/// How often it ticks when nothing on screen counts time, for snoozes and "No molestar" that
/// end and a daemon that stopped answering.
const IDLE_TICK: Duration = Duration::from_secs(30);
/// The screen's refresh rate when the system does not say (and outside Windows, where it is not
/// read yet).
const FALLBACK_HZ: f64 = 60.0;
/// The slowest a window behind others is fed output: 60 frames a second, still smooth on a
/// second screen.
const BEHIND_FRAME: Duration = Duration::from_micros(16_667);
/// The time between two batches of terminal output while the window is minimized.
const MINIMIZED_FRAME: Duration = Duration::from_millis(250);
/// How long the leader waits for the rest of its chord before it gives up.
const LEADER_TIMEOUT: Duration = Duration::from_millis(1500);
/// The narrowest and widest the session list can be dragged to.
const SIDEBAR_MIN: f32 = 280.0;
const SIDEBAR_MAX: f32 = 720.0;
/// How long the Contexto panel trusts a reading of a branch.
const BRANCH_FOR_MS: u64 = 30_000;

/// The pointer's last position in the window, kept outside the update loop so a moving mouse
/// costs no message: x and y as the two halves of the bits.
static CURSOR: AtomicU64 = AtomicU64::new(0);

/// The window's size, kept like the pointer, so popovers can stay inside it.
static WINDOW: AtomicU64 = AtomicU64::new(0);

/// Whether the window is minimized, as its last resize to nothing said.
static MINIMIZED: AtomicBool = AtomicBool::new(false);

/// Whether a resize already told the window it has a size to keep, so a drag sends one
/// message rather than one per step.
static RESIZE_TOLD: AtomicBool = AtomicBool::new(false);

/// The extra wait between output batches, in microseconds, set by the window's state and read
/// by the daemon's thread.
static PACE_US: AtomicU64 = AtomicU64::new(0);

/// The refresh rate of the window's screen in millihertz, 0 while unknown.
static SCREEN_MHZ: AtomicU64 = AtomicU64::new(0);

/// How often output of terminals no view draws reaches the window: a terminal kept attached
/// behind the chat updates the prompt, dialogs and dictation the chat reads from it four times
/// a second, instead of rebuilding the window every frame the agent redraws its spinner.
const HIDDEN_EVERY: Duration = Duration::from_millis(250);

/// Whether a terminal no view draws printed since the window last refreshed its grids.
static HIDDEN_OUTPUT: AtomicBool = AtomicBool::new(false);

/// Whether output no view draws waits for the window, taking the mark; see [`HIDDEN_EVERY`].
fn hidden_output_due() -> bool {
    HIDDEN_OUTPUT.swap(false, Ordering::AcqRel)
}

/// `scale` inside the zoom's limits, rounded to its steps so repeated presses land on 110 %.
fn clamp_zoom(scale: f32) -> f32 {
    ((scale * 10.0).round() / 10.0).clamp(ZOOM_MIN, ZOOM_MAX)
}

fn window_size() -> iced::Size {
    let bits = WINDOW.load(Ordering::Relaxed);
    match bits {
        0 => iced::Size::new(1440.0, 900.0),
        _ => iced::Size::new(f32::from_bits((bits >> 32) as u32), f32::from_bits(bits as u32)),
    }
}

/// The room the main area keeps beside the session list, however wide it was dragged.
const MAIN_MIN: f32 = 400.0;

/// The list's width as drawn: as dragged, but never so wide that a small window loses its
/// main area, and never under the narrowest.
fn fit_sidebar(width: f32, window_width: f32) -> f32 {
    width.min(window_width - MAIN_MIN).clamp(SIDEBAR_MIN, SIDEBAR_MAX)
}

/// Where a popover of `size` opened at `at` goes so all of it stays inside the window: pushed
/// left and up by what would fall off, never past the top left corner.
fn fit_popover(at: Point, size: iced::Size, window: iced::Size) -> Point {
    const MARGIN: f32 = 8.0;
    let x = at.x.min(window.width - size.width - MARGIN).max(0.0);
    let y = at.y.min(window.height - size.height - MARGIN).max(0.0);
    Point::new(x, y)
}

/// [`fit_popover`] in the window as it is now.
fn fit_in_window(at: Point, width: f32, height: f32) -> Point {
    fit_popover(at, iced::Size::new(width, height), window_size())
}

/// The height a menu of `entries` rows of [`row_button`] takes, padding included.
fn menu_height(entries: usize) -> f32 {
    entries as f32 * 32.0 + 16.0
}

fn cursor() -> Point {
    let bits = CURSOR.load(Ordering::Relaxed);
    Point::new(f32::from_bits((bits >> 32) as u32), f32::from_bits(bits as u32))
}

/// The link to the daemon and the wake-up its terminals use, as a message can carry them.
#[derive(Clone)]
pub struct Handle(Arc<dyn DaemonLink>, Wake);

impl fmt::Debug for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Handle")
    }
}

/// One change to the sidebar's filters, from the options popover or a view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilterChange {
    Group(Grouping),
    Sort(Sort),
    State(State),
    Unread,
    AllStates,
    Attention,
    HideMain,
    HideDetached,
    /// Adds a project to the ones the list shows, or takes it out of them.
    ToggleProject(PathBuf),
    /// Shows this project alone.
    OnlyProject(PathBuf),
    /// Leaves a project out of the list, or puts it back.
    HideProject(PathBuf),
    /// Every project again: no project chosen and none left out.
    AllProjects,
    /// A pull request state slug; the one already on turns it off.
    Pr(String),
    View(String),
    Clear,
}

/// The open right-click menu of a session, from its card or from its tab.
#[derive(Clone, Debug, PartialEq)]
struct CardMenu {
    id: String,
    at: Point,
    /// Opened on the session's tab, so it also offers closing the tabs around it.
    on_tab: bool,
}

impl CardMenu {
    fn on_card(id: String, at: Point) -> Self {
        Self { id, at, on_tab: false }
    }

    fn on_tab(id: String, at: Point) -> Self {
        Self { id, at, on_tab: true }
    }
}

/// An entry of the card menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    /// "VS Code", "Gestor de archivos" or "Terminal", by its place in
    /// `platform::outside_programs`.
    OpenIn(usize),
    CopyPath,
    CopyBranch,
    Update,
}

#[derive(Clone, Debug)]
pub enum Message {
    Ready(Handle),
    Retry,
    Daemon(Vec<Event>),
    Local(Box<Local>),
    Slow(Box<Slow>),
    Select(String),
    Key(keyboard::Event),
    Mouse(Surface, Mouse),
    PaneClicked(Pane),
    PaneResized(pane_grid::ResizeEvent),
    /// The views of a session as tabs, side by side and the pinned pane.
    Views(panes::Msg),
    /// The header's pull requests button: the session's Pull requests tab.
    ShowPrs(String),
    /// A change to the Pull requests tab's scope or filters.
    Prs(task_prs::PrsMsg),
    Paste(Option<String>),
    /// The leader's guide may open if this chord, by its number, is still waiting.
    Guide(u64),
    Run(Action),
    /// Space press number `u64` in a terminal may have become a hold.
    TermSpaceHold(u64),
    Focus(bool),
    /// The refresh rate of the window's screen, when the system said.
    ScreenRate(Option<f64>),
    /// The window was resized for the first time since its size was kept, or minimized or
    /// brought back.
    WindowSized,
    /// `--screenshot` or `hangar shot`: photograph the window now, then save the picture.
    Shoot(Option<PathBuf>),
    Shot(Option<PathBuf>, iced::window::Screenshot),
    PointerInList(bool),
    Options(bool),
    Filter(FilterChange),
    ProjectSearch(String),
    /// Enter in the project search of "Opciones": the control under the keyboard.
    OptionsSubmit,
    /// "Filtrar por proyecto": what was typed, Enter on the highlighted row, a row clicked
    /// (that project alone) and a row's "sumar" or "quitar".
    ProjectsInput(String),
    ProjectsSubmit,
    ProjectsChoose(usize),
    ProjectsToggle(usize),
    PeekEnter(String),
    PeekOpen(u64),
    PeekLeave,
    /// "Conectar teléfono": opens the phone's setup screen. Settings links to it with this.
    OpenPhone,
    Phone(phone::PhoneMsg),
    PeekStay,
    PeekExpire(u64),
    PeekReply(String),
    PeekSend,
    Menu(Option<String>),
    MenuDo(MenuItem),
    CloseAsk(String),
    OpenUrl(String),
    Notice(Option<String>),
    /// A session's own voice switch: `true` silences it.
    SpeechMute(String, bool),
    /// Starts (`true`) or ends a spoken conversation with a session.
    Converse(String, bool),
    /// What a listening heard: the session, the listening's number, and the words, if any.
    Heard(String, u64, Result<Option<String>, String>),
    /// Starts a program of `platform::outside_programs` on a folder.
    External(&'static str, &'static [&'static str], PathBuf),
    PaletteInput(String),
    PaletteSubmit,
    PaletteChoose(usize),
    PaletteDo(usize),
    /// The pointer rests on a result: it is highlighted and previewed, not opened.
    PaletteHover(usize),
    BandejaInput(String),
    BandejaSend,
    BandejaKey(char),
    AwayOpen(String),
    AwayClear,
    /// "Corridas": opens the session that ran a command.
    RunsOpen(String),
    RenameStart(String),
    /// Opens the box that asks for a name or an icon.
    Ask(Ask),
    PromptInput(String),
    /// Chooses the Claude account of the session the open box is creating, by its place.
    Account(usize),
    /// The profile the folder rules give each folder, read off the window's thread.
    FolderProfiles(HashMap<PathBuf, String>),
    PromptSubmit,
    /// Marks a session unread, or read, in its saved record.
    Mark(String, bool),
    /// Takes a saved view out of the config.
    DeleteView(String),
    /// Moves a saved view one place up (`true`) or down in the list.
    MoveView(String, bool),
    /// "Fijar arriba" on a card, or "Desfijar".
    Pin(String),
    /// "Elegir imagen…" in a project's icon box: the system's dialog for a picture.
    PickLogo(PathBuf),
    /// The picture chosen for a project's logo, `None` when he cancelled.
    LogoPicked(PathBuf, Result<Option<PathBuf>, String>),
    /// The picture kept as the project's logo, or why it was refused.
    LogoSaved(PathBuf, Result<PathBuf, String>),
    /// "Quitar el logo": back to the emoji, letters or found picture.
    ClearLogo(PathBuf),
    /// "Elegir carpeta…" for "+ repo": the system's folder dialog; `true` goes back to
    /// "Nuevo worktree" after.
    PickRepo(bool),
    /// The folder chosen as a repository, `None` when he cancelled.
    RepoPicked(bool, Result<Option<PathBuf>, String>),
    /// Takes a project off the list; nothing on disk is touched.
    RemoveProject(PathBuf),
    CloseOverlay,
    /// Chat mode: the conversation, its box, its subagents and pictures.
    Chat(ChatMsg),
    /// A second passed: the status bar and the Contexto panel read again.
    Tick,
    /// Opens or closes the "No molestar" picker.
    QuietPicker(bool),
    /// Turns "No molestar" on until then (`None`: until turned off), or off.
    QuietSet(bool, Option<u64>),
    /// A reading of a worktree's branch for the Contexto panel.
    Branch(PathBuf, Option<Branch>),
    /// "Nueva sesión": what was typed, a worktree chosen, Enter on the first one.
    PickerInput(String),
    PickerOpen(PathBuf),
    PickerFirst,
    /// "Nuevo worktree": the project search, a project clicked (it creates at once), the
    /// branch typed, "Crear worktree", and the free dated name read for an empty one.
    WorktreeSearch(String),
    WorktreeChoose(PathBuf),
    WorktreeName(String),
    WorktreeCreate,
    /// The repository, the free branch name and the account chosen when "Crear" was pressed.
    WorktreeNamed(PathBuf, String, Option<String>),
    /// "Marcar como" one of the four states.
    MarkState(String, State),
    /// "Borrar el worktree…", and its question once git said what would be lost.
    DeleteAsk(String),
    DeleteReady(String, Option<String>),
    /// The destructive button of a confirmation.
    Confirmed(Confirmed),
    /// The program he chose to open the asked file with.
    OpenWith(code::Opener),
    /// The bell's list: open or closed, an entry clicked, "Marcar leídas", "Vaciar".
    Bell(bool),
    BellGo(String),
    BellReadAll,
    BellClear,
    /// A right click on a session's tab: its card's menu, "Cerrar", and the bulk entries.
    TabMenu(String),
    TabClose(String),
    TabCloseMany(Vec<String>),
    /// Panel mode starts: the window, whether it was maximized and its size.
    PanelEnter(iced::window::Id, bool, iced::Size),
    /// A desktop notification of this session was clicked.
    ToastClicked(String),
    /// The artifacts viewer and the links that open it.
    Artifact(artifacts::Msg),
    /// A presentation `hangar present` put on screen.
    Present(present::PresentMsg),
    /// The browser view of a session ("Navegador").
    Browser(browser_view::Msg),
    /// The clipboard held a picture, saved here for this session, or it could not be saved.
    PasteClip(String, Result<PathBuf, String>),
    /// The clipboard held no picture: its text is pasted.
    PasteText,
    /// The input method finished composing this text for the session's terminal.
    ImeCommit(String, String),
    /// A file dropped on the window.
    Dropped(PathBuf),
    /// Nothing: what a click on a backdrop that keeps its box does.
    Ignore,
    /// The terminal menu's "Copiar" and "Pegar".
    TermCopy,
    TermPaste,
    /// The terminal menu's "Seleccionar la salida" and "Copiar la salida".
    TermSelectOutput,
    TermCopyOutput,
    /// A terminal link: opened, its address copied, its tooltip's wait over, and paths named in
    /// terminals looked up on disk.
    OpenLink(terminal::links::Target),
    CopyLink(String),
    LinkTip(u64),
    /// A pane's visual bell has shown long enough.
    BellEnd(String, u64),
    PathsChecked(Vec<(PathBuf, bool)>),
    /// The find bar: typing paused long enough to search, or one of its buttons.
    FindRun(u64),
    /// A worker searched new output for the find bar's query of this edit.
    FindFound(u64, Result<Vec<screen::Found>, String>),
    FindDo(terminal::window::FindDo),
    /// The leader's chord with this number ran out of time.
    LeaderTimeout(u64),
    /// The handle between the session list and the main area: pressed or let go, and moved.
    SidebarDrag(bool),
    SidebarMove(f32),
    /// A terminal's right-click menu, for this session.
    TermMenu(Option<String>),
    /// Files copied in the file manager, pasted into this session.
    PasteFiles(String, Vec<PathBuf>),
    /// Whether the window is maximized and its size, to keep for the next start.
    WindowState(bool, iced::Size),
    /// The "+" of a pane's tab strip: its menu for a worktree, where the pointer is.
    PlusMenu(Option<(PathBuf, Pane)>),
    /// A menu of a pane's header for a session, where the pointer is, or none to close it.
    HeaderMenu(Option<(String, Pane, header_menu::Group)>),
    /// A row of a header menu: the menu closes and the row's message runs.
    HeaderPick(Box<Message>),
    /// "Ver cambios" of a pull request of the task: the session with its branch, and the
    /// branch's whole diff.
    PrChanges(String),
    /// A window key pressed while the artifact page held the keyboard.
    PageKey(Action),
    /// A new tab in this worktree, in this pane: an agent or an empty terminal.
    NewTab(PathBuf, Pane, crate::dialogs::NewTab),
    /// For a session's code view: explorer, editors, search, review.
    Ide(String, crate::ide::Msg),
    /// "Ajustes": the settings screen.
    Settings(settings::Msg),
    /// "Conectar teléfono" in the settings: opens the phone's pairing.
    ConnectPhone,
}

impl From<(Surface, Mouse)> for Message {
    fn from((surface, mouse): (Surface, Mouse)) -> Message {
        Message::Mouse(surface, mouse)
    }
}

enum Link {
    Connecting,
    Up,
    Down { attempts: u32, reason: String },
}

/// A session attached in some pane or preview, and the client's view of its terminal.
struct Attached {
    screen: Screen,
    view: View,
    cache: crate::terminal_view::Grid,
    /// A preview draws the same grid at another size, so it keeps a drawing of its own: one
    /// cache shared by two canvases of different sizes breaks the renderer.
    preview_cache: crate::terminal_view::Grid,
    asleep: bool,
    exited: bool,
    /// The wheel's and the touchpad's part of a row not scrolled yet.
    scroller: crate::scroll::Scroller,
}

/// One pane of the main area: the session it shows, if any, and the view it keeps while
/// another pane shows the same session (`panes`).
#[derive(Clone, Debug, Default)]
struct Slot {
    session: Option<String>,
    view: Option<panes::View>,
}

/// The hover card of a card's status line.
struct Peek {
    id: String,
    /// Where the pointer was when it entered, for placing the card beside it.
    y: f32,
    open: bool,
    reply: String,
    sent: bool,
    /// The live preview was clicked: typing goes to its session until it closes.
    keys: bool,
}

/// What covers the main area, if anything.
enum Overlay {
    None,
    Palette {
        needle: String,
        at: usize,
        actions: Option<usize>,
    },
    /// "Filtrar por proyecto": what was typed and the row the keyboard is on.
    Projects {
        needle: String,
        at: usize,
    },
    Bandeja {
        at: usize,
        reply: String,
    },
    Away {
        at: usize,
    },
    /// "Corridas": the heavy commands agents run, with the row the keyboard is on.
    Runs {
        at: usize,
    },
    /// "Conectar teléfono"; its state is `App::phone`.
    Phone,
    Prompt {
        ask: Ask,
        text: String,
    },
    /// "Nueva sesión".
    Picker {
        needle: String,
    },
    /// "Nuevo worktree".
    Worktree(QuickWorktree),
    Confirm(Confirm),
    /// A box that only says something, closed with "Entendido", Enter or Esc.
    Warn(String),
    /// Where to open a file a message names: Hangar, VS Code, Orca or the system's program.
    OpenWith(code::OpenWith),
    /// "Ajustes".
    Settings(Box<settings::Screen>),
}

/// The quick worktree dialog as it is.
#[derive(Clone, Debug, Default)]
pub struct QuickWorktree {
    needle: String,
    chosen: Option<PathBuf>,
    name: String,
    /// "Creando…" while git works, else what went wrong.
    error: Option<String>,
    busy: bool,
}

/// A question with "Cancelar" and one named destructive action.
#[derive(Clone, Debug)]
pub struct Confirm {
    message: String,
    warning: Option<String>,
    action: String,
    then: Confirmed,
}

/// What a confirmation's action does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirmed {
    DeleteWorktree(String),
    CloseSessions(Vec<String>),
}

/// A request whose answer the window waits for, by what it does with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    /// A new session, put on screen.
    Show,
    /// A new tab, put on screen in the pane its "+" was pressed in.
    ShowIn(Pane),
    /// A new worktree from the dialog, which shows the error when it fails.
    Worktree,
    Chat,
    Remove,
    Mark,
    Lid,
}

/// What a prompt box asks for, and what its answer does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// "Renombrar pane".
    Rename(String),
    /// "Nombre de la vista".
    SaveView,
    /// "Icono de <name> (emoji o letras)", for a repository.
    Icon(PathBuf, String),
    /// "Nuevo chat libre (nombre)".
    NewChat,
    /// "Elegí la carpeta del repositorio"; `true` goes back to "Nuevo worktree" after.
    AddRepo(bool),
    /// "Nuevo worktree en <repo> (nombre de la rama)".
    NewBranch(PathBuf),
    /// "Letra de esta ventana".
    Badge,
    /// "Abrir con otra cuenta…": a new session in this session's folder on another account,
    /// optionally named.
    OtherAccount(String),
}

/// The keyboard session list: which card has the focus ring, and whether `g` waits for a
/// second `g`.
struct ListMode {
    at: usize,
    g: bool,
}

/// What the update and the view read many times for one message: the session list, the
/// cards and Ctrl+K's results. Built on first use and dropped when a message may change them.
#[derive(Default)]
struct Models {
    sidebar: std::cell::RefCell<Option<std::rc::Rc<cards::Sidebar>>>,
    cards: std::cell::RefCell<HashMap<String, Card>>,
    palette: std::cell::RefCell<Option<(String, std::rc::Rc<Vec<PaletteResult>>)>>,
    /// How many times each was built, for the tests that count them.
    built: std::cell::Cell<u64>,
}

type PaletteResult = (hangar_core::palette::Item, Option<String>);

impl Models {
    fn clear(&self) {
        self.sidebar.borrow_mut().take();
        self.cards.borrow_mut().clear();
        self.palette.borrow_mut().take();
    }
}

/// Whether a message can change what [`Models`] holds. Terminal output, a pointer moving over
/// a terminal and timers of their own change no card, so they keep what was built.
fn changes_models(message: &Message) -> bool {
    match message {
        Message::Daemon(events) => !events.iter().all(|e| {
            matches!(e, Event::Redraw { .. } | Event::Resized { .. } | Event::Copy { .. })
        }),
        Message::Mouse(_, Mouse::Resized(_))
        | Message::LinkTip(_)
        | Message::FindRun(_)
        | Message::SidebarMove(_)
        | Message::WindowSized
        | Message::ScreenRate(_)
        // A tick that brought new logged events clears them itself.
        | Message::Tick
        | Message::Ignore => false,
        _ => true,
    }
}

pub struct App {
    tokens: Tokens,
    palette: Palette,
    profile: Option<PathBuf>,
    handle: Option<Handle>,
    /// Bumped by "Reintentar", which starts a fresh client.
    generation: u64,
    link: Link,
    snapshot: Snapshot,
    local: Local,
    /// Each session's saved record as the daemon sent it: unread mark and links.
    records: HashMap<String, hangar_client::SessionRecord>,
    /// The config as last read, which a save through the daemon starts from.
    config: Option<hangar_core::config::Config>,
    /// One drawing of each project logo, kept while the logo does not change.
    /// Keyed by session: a cache holds one drawing at one place, so each card has its own.
    logo_caches: HashMap<String, Cache>,
    slow: Slow,
    filters: Filters,
    /// The pull request filter, a `cards::PR_FILTERS` slug; empty shows every session.
    pr_filter: String,
    /// What the prompt box says under its field: a dialog under way or why a picture was
    /// refused.
    prompt_note: Option<String>,
    /// The Claude accounts the box creating a session offers, personal first, and the one he
    /// chose; empty when `~/.claude-accounts.json` names fewer than two. With no choice a
    /// session opens on the account its folder rules give.
    accounts: Vec<String>,
    account: Option<usize>,
    /// Reads those accounts each time a box opens, so an edit to the file shows at once.
    read_accounts: fn() -> Vec<String>,
    /// The profile the folder rules give each folder a box offered, the chip lit until he
    /// chooses another.
    folder_profiles: HashMap<PathBuf, String>,
    /// Reads those profiles; it runs git, so only on a thread.
    read_folder_profiles: fn(Vec<PathBuf>) -> HashMap<PathBuf, String>,
    /// The filters came from the config once; later readings do not undo his changes.
    filters_loaded: bool,
    /// The sidebar's order, held still while the pointer is on the list.
    order: Vec<view::Group>,
    /// When each session came into its place in "solo lo que te espera".
    queue: cards::Queue,
    /// When this window first saw each working session working, for the card's timer.
    working_since: HashMap<String, u64>,
    /// The states the sidebar shows, steadied against a state that flips every redraw.
    steady: cards::Steady,
    pointer_in_list: bool,
    attached: HashMap<String, Attached>,
    /// How many views were built, which tells a terminal's output whether a recent view drew
    /// its grid (`screen::Drawn`).
    views: Arc<AtomicU64>,
    panes: pane_grid::State<Slot>,
    focus: Pane,
    metrics: Metrics,
    /// The grid size each pane last measured, in cells.
    grids: HashMap<Pane, screen::Size>,
    sidebar: bool,
    keymap: Keymap,
    /// Counts leader presses, so a late guide timer for an older chord does nothing.
    chord: u64,
    guide: bool,
    options: bool,
    /// The control of "Opciones" the keyboard is on, when the keyboard opened it.
    options_at: Option<options_keys::Stop>,
    project_search: String,
    peek: Option<Peek>,
    /// Counts hover events, so a late timer for an older one does nothing.
    peek_seq: u64,
    /// The session whose menu is open, on its card or on its tab.
    menu: Option<CardMenu>,
    /// The entry of the card's menu the keyboard is on.
    menu_at: Option<usize>,
    /// The card whose "×" was clicked once and now says "¿cerrar?".
    closing: Option<String>,
    overlay: Overlay,
    list: Option<ListMode>,
    /// The session a preview borrows: the hover card, Ctrl+K's highlight, the bandeja's.
    preview: Option<String>,
    /// Sessions put on screen, latest first.
    recent: Vec<String>,
    /// What the daemon knows of each session beyond its state: PR checks, servers, snooze.
    details: HashMap<String, hangar_proto::SessionDetail>,
    /// Turns read aloud: what plays and which turns were heard.
    speech: crate::speech::Speech,
    /// "No molestar", while it is on.
    quiet: Option<hangar_proto::QuietRecord>,
    /// The newest event when "No molestar" began: what it held shows when it ends.
    quiet_from_seq: u64,
    quiet_picker: bool,
    /// The daemon's event log as this window heard it, oldest first.
    events: Vec<hangar_proto::LogEvent>,
    /// The newest event "Mientras no estabas" was marked seen at; `None` before it was read.
    seen_seq: Option<u64>,
    started_ms: u64,
    unfocused_since: Option<u64>,
    /// The Contexto panel beside the main area.
    context_open: bool,
    /// Each worktree's branch as last read, and when.
    branches: HashMap<PathBuf, (Branch, u64)>,
    branches_reading: HashSet<PathBuf>,
    notice: Option<String>,
    /// Why `config.json` is not the config in use, as the daemon said; see
    /// `hangar_proto::DaemonMessage::ConfigProblem`.
    config_problem: Option<String>,
    script: Script,
    /// The session `--open` opened, until `--type` has typed into it.
    scripted: Option<String>,
    /// Each session's chat mode, kept while it is off so switching back is instant.
    chats: HashMap<String, ChatSession>,
    /// Pictures read out of transcripts, by where they are.
    chat_pictures: chat::PictureCache,
    /// The picture opened large.
    chat_viewer: Option<iced::widget::image::Handle>,
    /// The artifacts viewer, and the mode each artifact was left in.
    artifacts: artifacts::Artifacts,
    /// The Pull requests tab's scope and filters, the same for every session.
    prs_filter: task_prs::PrsFilter,
    /// The first window of the profile, not one opened with "Nueva ventana" (`--window`).
    main_window: bool,
    /// What an agent shows with `hangar present`, over the whole window.
    presentation: Option<present::Presentation>,
    /// The webview of a presentation's slide: a video, a PDF, an HTML or claude.ai page.
    present_web: artifacts::web::Web,
    /// The presenting session's chat beside the slides, kept for the next presentation.
    present_chat: bool,
    /// The sessions shown with their browser, and what each view last heard.
    browsers: browser_view::Browsers,
    dictation: Option<Dictation>,
    dictation_seq: u64,
    /// The spaces of a Space held for Claude Code's voice mode; dropping it stops them.
    voice_repeat: Option<crate::chat::voice::Repeater>,
    /// Counts Space presses in the box, so a late hold check finds it was another press.
    voice_seq: u64,
    /// Space held in a terminal: its session, its press number and, once a hold, its spaces.
    term_space: Option<(String, u64, Option<crate::chat::voice::Repeater>)>,
    /// How often a held Space is sent; zero sends one and no more, for the tests.
    space_every: Duration,
    /// What `--view chat:<what>` still waits to do once the conversation arrives.
    chat_script: Option<String>,
    /// CLI requests that change the screen, waiting their turn (`app/cli.rs`).
    turns: hangar_core::turn::Turns<Request>,
    granting: bool,
    /// The bell's list, what the last session list said of each state, and the popover.
    inbox: hangar_core::notify::Inbox,
    /// The heavy commands agents run, as the daemon last sent them; `None` before the first
    /// answer or from a daemon older than them.
    runs: Option<hangar_client::RunsReport>,
    /// "Conectar teléfono" between frames.
    phone: phone::PhoneScreen,
    watch: notices::Watch,
    bell_open: bool,
    /// Why "☕" could not be turned on; whether it is on is the daemon's `snapshot.lid`.
    lid_error: Option<String>,
    /// Panel mode: whether the window was maximized, and its size, before.
    panel: Option<(bool, iced::Size)>,
    full_screen: bool,
    /// Requests whose answer the window waits for, by id.
    pending: HashMap<u64, Pending>,
    /// A session opened from here, put on screen once the daemon lists it.
    want_show: Option<String>,
    models: Models,
    /// Each session's earlier and later modes, for Alt+Left and Alt+Right.
    modes: HashMap<String, modes::History>,
    /// The message being handled is a step back or forward, not a new one.
    travelling: bool,
    /// The sessions left in the code view, kept between starts.
    saved_modes: HashMap<String, modes::Mode>,
    /// The sessions shown since the start, whose saved mode was put back.
    restored: HashSet<String>,
    /// "Modo enfoque": no list, activity bar or session header.
    focus_mode: bool,
    /// The panes' view tabs, the dragged tab and the pinned pane.
    layout: panes::Layout,
    /// SVG logos by repository, made again when a reading changes them.
    svg_logos: HashMap<PathBuf, iced::widget::svg::Handle>,
    /// The saved records already put each session on its conversation or its terminal.
    chatting_restored: bool,
    /// The `font` of the config last applied to the terminals.
    font_applied: Option<String>,
    /// The theme `palette` was built from.
    theme_applied: String,
    /// Where the client looks for hangard, for the screen that says it is not there.
    endpoint: String,
    /// The "+" menu of a tab strip: the worktree, the pane, where it opened.
    plus_menu: Option<(PathBuf, Pane, Point)>,
    /// The open menu of a pane's header.
    header_menu: Option<header_menu::Open>,
    /// Whether the window has the keyboard, which fills the cursor of the focused pane.
    window_focused: bool,
    /// Whether the window is minimized: no clock, and output at four frames a second.
    minimized: bool,
    /// The terminal's bells, link picker and jumps (`terminal::Extras`).
    term: terminal::Extras,
    /// The session list's width, dragged by its handle and kept between starts.
    sidebar_width: f32,
    sidebar_drag: bool,
    /// The terminal whose right-click menu is open, and where.
    term_menu: Option<(String, Point)>,
    /// The link the terminal menu was opened on, for "Abrir enlace" and "Copiar enlace".
    term_menu_link: Option<terminal::links::Target>,
    /// The link under the pointer while Ctrl is held, and where the pointer is then.
    hover_link: Option<terminal::window::Hover>,
    hover_at: Option<(Surface, String, (usize, usize))>,
    /// Counts hovered links, so a late tooltip timer for an older one does nothing.
    link_seq: u64,
    /// Which paths named in terminals exist.
    exists: terminal::Exists,
    /// The find bar over a terminal's scrollback.
    find: Option<terminal::search::Find>,
    /// The cell a drag last reported to a program, so a still pointer reports once.
    reported_at: Option<(usize, usize)>,
    /// What the last terminal selection copied, for the middle button.
    primary: Option<String>,
    /// The sessions whose program got a button press, so it gets the release too.
    reporting: HashSet<String>,
    /// The window as last kept: size, maximized and the list's width.
    kept: crate::local::WindowRecord,
    /// Each session's code view, kept while it is off so switching back is instant.
    ides: crate::ide::Ides,
}

pub fn run(tokens: Tokens, profile: Option<PathBuf>, script: Script) -> iced::Result {
    let kept = crate::local::WindowRecord::read(&window_file(profile.as_deref()));
    let size = iced::Size::new(kept.width.unwrap_or(1440.0), kept.height.unwrap_or(900.0));
    let colours = badge_colours(tokens.theme(&tokens.default_theme));
    let icon = window_icon(kept.badge, &colours);
    // An extra window tells the taskbar how to reopen it from a pinned button.
    if crate::instance::name().is_some()
        && let Some((rgba, size)) = icon_pixels(kept.badge, &colours)
    {
        crate::instance::mark_taskbar(profile.clone(), kept.badge, rgba, size);
    }
    let mut application = iced::application(
        move || App::new(tokens.clone(), profile.clone(), script.clone()),
        App::update,
        App::view,
    )
    .title(App::title)
    .subscription(App::subscription)
    .scale_factor(App::scale_factor)
    .theme(App::theme)
    .default_font(UI)
    .window(iced::window::Settings {
        size,
        maximized: kept.maximized,
        icon,
        ..iced::window::Settings::default()
    })
    .antialiasing(antialiasing());
    for bytes in FONTS {
        application = application.font(bytes);
    }
    application.run()
}

/// Whether the window draws with 4x multisampling. Off: iced's rectangles and text are
/// smoothed by their own shaders, and multisampling made the GPU draw and resolve a buffer four
/// times the window's size every frame. `HANGAR_MSAA=1` turns it back on.
fn antialiasing() -> bool {
    std::env::var("HANGAR_MSAA").is_ok_and(|v| v == "1")
}

/// The brand logo at 256 px, for the title bar and, outside Windows, the taskbar; on Windows
/// the taskbar also reads the icon resource `build.rs` embeds in the program.
fn window_icon(badge: Option<char>, colours: &[[u8; 3]]) -> Option<iced::window::Icon> {
    let (rgba, size) = icon_pixels(badge, colours)?;
    iced::window::icon::from_rgba(rgba, size, size).ok()
}

/// The logo's pixels, with the window's letter drawn on when it has one.
fn icon_pixels(badge: Option<char>, colours: &[[u8; 3]]) -> Option<(Vec<u8>, u32)> {
    let (mut rgba, width, _) = script::decode_png(include_bytes!("../assets/icon-256.png"))?;
    if let Some(letter) = badge {
        crate::badge::draw(&mut rgba, width, letter, crate::badge::colour_of(letter, colours));
    }
    Some((rgba, width))
}

/// The colours a window's letter circle is drawn in, from the brand's tokens.
fn badge_colours(p: &crate::tokens::Theme) -> Vec<[u8; 3]> {
    [p.accent.default, p.pr.open, p.pr.merged, p.pr.closed]
        .iter()
        .map(|c| [c.r, c.g, c.b])
        .collect()
}

fn color(c: Rgba) -> iced::Color {
    iced::Color::from_rgba8(c.r, c.g, c.b, f32::from(c.a) / 255.0)
}

fn state_color(palette: &Palette, state: State) -> iced::Color {
    color(match state {
        State::Working => palette.state.working,
        State::NeedsYou => palette.state.needs,
        State::Done => palette.state.done,
        State::Paused => palette.state.paused,
    })
}

fn now_ms() -> u64 {
    hangar_core::ids::now_ms()
}

/// The leader from the profile's or the real `config.json`, read once at start.
fn configured_leader(profile: Option<&std::path::Path>) -> Stroke {
    let path = hangar_core::config::roots(profile).config.join("config.json");
    match std::fs::read_to_string(&path) {
        Ok(text) => keymap::leader_from_config(&text),
        Err(_) => keymap::DEFAULT_LEADER,
    }
}

/// Whether this client carries the action out; the guide and Ctrl+K dim the rest. Every
/// action is carried out now; the guide keeps asking, for actions a later slice adds.
fn available(_action: Action) -> bool {
    true
}

/// The family the config's `font` names, a Pango description such as "Fira Code 12" or
/// "Cascadia Mono Bold 11px": its words before the size and the style. `None` for the seeded
/// value, no family, or the bundled JetBrains Mono.
fn font_family(description: &str) -> Option<String> {
    const STYLES: [&str; 9] =
        ["bold", "italic", "oblique", "regular", "book", "medium", "light", "semi-bold", "normal"];
    let mut words: Vec<&str> = description.split_whitespace().collect();
    let size = |w: &str| w.trim_end_matches("px").parse::<f32>().is_ok();
    while words.last().is_some_and(|w| size(w) || STYLES.contains(&w.to_lowercase().as_str())) {
        words.pop();
    }
    let family = words.join(" ");
    let family = family.trim_end_matches(',').trim();
    let bundled =
        family.eq_ignore_ascii_case("JetBrains Mono") || family.eq_ignore_ascii_case("monospace");
    (!family.is_empty() && !bundled).then(|| family.to_string())
}

/// How far a character of `font` advances, over its size, measured on a line of zeros.
fn measure_advance(font: Font) -> f32 {
    use iced::advanced::text::Paragraph as _;
    type Paragraph = <iced::Renderer as iced::advanced::text::Renderer>::Paragraph;
    const COUNT: usize = 40;
    const SIZE: f32 = 100.0;
    let zeros = "0".repeat(COUNT);
    let paragraph = Paragraph::with_text(iced::advanced::text::Text {
        content: zeros.as_str(),
        bounds: iced::Size::INFINITE,
        size: iced::Pixels(SIZE),
        line_height: iced::widget::text::LineHeight::default(),
        font,
        align_x: iced::widget::text::Alignment::Left,
        align_y: iced::alignment::Vertical::Top,
        shaping: iced::widget::text::Shaping::Advanced,
        wrapping: iced::widget::text::Wrapping::None,
    });
    paragraph.min_width() / COUNT as f32 / SIZE
}

/// Terminals drawn in `family`, or in the bundled font when it is `None` or measures like no
/// monospace font (not installed fonts fall back to one that is not).
fn apply_family(family: Option<String>) {
    let Some(family) = family else {
        crate::terminal_view::reset_family();
        return;
    };
    // A font is named by a `&'static str`; this runs once per change of the config's font.
    let name: &'static str = Box::leak(family.into_boxed_str());
    let font = Font::with_name(name);
    let advance = measure_advance(font);
    match (0.35..=0.9).contains(&advance) {
        true => crate::terminal_view::set_family(font, advance),
        false => {
            eprintln!("hangar-next: the font {name:?} measures {advance}; keeping JetBrains Mono");
            crate::terminal_view::reset_family();
        }
    }
}

/// Where this window keeps its size, whether it was maximized and the list's width.
fn window_file(profile: Option<&std::path::Path>) -> PathBuf {
    crate::instance::dir(profile).join("window.json")
}

/// A frame's budget at 60 frames a second: longer updates or views show as a stall.
const FRAME_BUDGET: Duration = Duration::from_millis(16);

/// Whether slow updates and views are logged: always in a debug build, and in a release one
/// when `HANGAR_FRAME_LOG=1`.
fn frame_log() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        cfg!(debug_assertions) || std::env::var("HANGAR_FRAME_LOG").is_ok_and(|v| v == "1")
    })
}

/// The log line for a step that took longer than a frame, or `None` within it.
fn slow_frame(step: &str, kind: &str, took: Duration) -> Option<String> {
    (took > FRAME_BUDGET)
        .then(|| format!("hangar-next: slow {step}: {} ms for {kind}", took.as_millis()))
}

/// The message's variant name, read from the start of its debug text without writing the
/// rest (a batch of daemon events can be long).
fn message_kind(message: &Message) -> String {
    struct Head(String);
    impl fmt::Write for Head {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            for c in s.chars() {
                if !(c.is_alphanumeric() || c == '_') || self.0.len() >= 40 {
                    return Err(fmt::Error);
                }
                self.0.push(c);
            }
            Ok(())
        }
    }
    let mut head = Head(String::new());
    let _ = fmt::write(&mut head, format_args!("{message:?}"));
    head.0
}

/// Where this window keeps the sessions left in the code view.
fn modes_file(profile: Option<&std::path::Path>) -> PathBuf {
    crate::instance::dir(profile).join("modes.json")
}

impl App {
    /// Keeps his marks for the next start.
    pub(super) fn save_marks(&self) {
        let file = marks_file(self.profile.as_deref());
        let kept: HashMap<&String, (&str, u64)> =
            self.local.marked.iter().map(|(id, (state, at))| (id, (state.slug(), *at))).collect();
        let text = serde_json::to_string(&kept).unwrap_or_default();
        write_later(move || {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = std::fs::write(&file, text) {
                eprintln!("hangar-next: could not keep the marked states: {e}");
            }
        });
    }
}

/// Where this window keeps the states he set by hand ("Marcar como"), so a restart keeps them.
fn marks_file(profile: Option<&std::path::Path>) -> PathBuf {
    hangar_core::config::roots(profile).state.join("hangar-next").join("marks.json")
}

/// The marks kept in `file`: session id, state slug and when.
fn read_marks(file: &std::path::Path) -> HashMap<String, (State, u64)> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let kept: HashMap<String, (String, u64)> = serde_json::from_str(&text).unwrap_or_default();
    kept.into_iter()
        .filter_map(|(id, (slug, at))| State::from_slug(&slug).map(|state| (id, (state, at))))
        .collect()
}

/// Where this window keeps the newest event of "Mientras no estabas" he marked seen.
fn seen_file(profile: Option<&std::path::Path>) -> PathBuf {
    hangar_core::config::roots(profile).state.join("hangar-next").join("seen-events")
}

/// Opens a page in the browser.
fn open_url(url: &str) -> std::io::Result<()> {
    let mut command = if cfg!(windows) {
        let mut c = hangar_core::platform::command("explorer.exe");
        c.arg(url);
        c
    } else if cfg!(target_os = "macos") {
        // macOS has no `xdg-open`; its `open` takes the address after `--`.
        let mut c = hangar_core::platform::command("open");
        c.arg("--").arg(url);
        c
    } else {
        let mut c = hangar_core::platform::command("xdg-open");
        c.arg(url);
        c
    };
    command.spawn().map(|_| ())
}

impl App {
    fn new(tokens: Tokens, profile: Option<PathBuf>, script: Script) -> (App, Task<Message>) {
        let palette = tokens.theme(&tokens.default_theme).clone();
        let mono = tokens.type_style("mono");
        let metrics = Metrics::new(mono.size, mono.line_height / mono.size, 14.0, 10.0);
        let (panes, focus) = pane_grid::State::new(Slot::default());
        let keymap = Keymap::new(configured_leader(profile.as_deref()));
        let seen_seq = inbox::read_seen(&seen_file(profile.as_deref()));
        let saved_modes = modes::read_saved(&modes_file(profile.as_deref()));
        let marks = read_marks(&marks_file(profile.as_deref()));
        let mut app = App {
            tokens,
            palette,
            profile,
            handle: None,
            generation: 0,
            link: Link::Connecting,
            snapshot: Snapshot::default(),
            local: Local { marked: marks, ..Local::default() },
            records: HashMap::new(),
            config: None,
            logo_caches: HashMap::new(),
            slow: Slow::default(),
            filters: Filters::default(),
            pr_filter: String::new(),
            prompt_note: None,
            accounts: Vec::new(),
            account: None,
            read_accounts: accounts,
            folder_profiles: HashMap::new(),
            read_folder_profiles: hangar_core::accounts::folder_profiles,
            filters_loaded: false,
            order: Vec::new(),
            queue: cards::Queue::default(),
            working_since: HashMap::new(),
            steady: cards::Steady::default(),
            pointer_in_list: false,
            attached: HashMap::new(),
            views: Arc::default(),
            panes,
            focus,
            metrics,
            grids: HashMap::new(),
            sidebar: true,
            keymap,
            chord: 0,
            guide: false,
            options: false,
            options_at: None,
            project_search: String::new(),
            peek: None,
            peek_seq: 0,
            menu: None,
            closing: None,
            overlay: Overlay::None,
            list: None,
            preview: None,
            recent: Vec::new(),
            details: HashMap::new(),
            speech: crate::speech::Speech::default(),
            quiet: None,
            quiet_from_seq: 0,
            quiet_picker: false,
            events: Vec::new(),
            seen_seq: None,
            started_ms: now_ms(),
            unfocused_since: None,
            context_open: false,
            branches: HashMap::new(),
            branches_reading: HashSet::new(),
            notice: None,
            config_problem: None,
            script,
            scripted: None,
            chats: HashMap::new(),
            chat_pictures: chat::PictureCache::default(),
            chat_viewer: None,
            artifacts: artifacts::Artifacts::default(),
            prs_filter: task_prs::PrsFilter::default(),
            main_window: crate::instance::is_main(),
            presentation: None,
            present_web: artifacts::web::Web::default(),
            present_chat: false,
            browsers: browser_view::Browsers::default(),
            dictation: None,
            dictation_seq: 0,
            voice_repeat: None,
            voice_seq: 0,
            term_space: None,
            space_every: Duration::from_millis(crate::chat::voice::REPEAT_EVERY_MS),
            chat_script: None,
            turns: Default::default(),
            granting: false,
            inbox: hangar_core::notify::Inbox::default(),
            runs: None,
            phone: phone::PhoneScreen::default(),
            watch: notices::Watch::default(),
            bell_open: false,
            lid_error: None,
            panel: None,
            full_screen: false,
            pending: HashMap::new(),
            want_show: None,
            menu_at: None,
            models: Models::default(),
            modes: HashMap::new(),
            travelling: false,
            saved_modes,
            restored: HashSet::new(),
            focus_mode: false,
            layout: Default::default(),
            svg_logos: HashMap::new(),
            chatting_restored: false,
            font_applied: None,
            theme_applied: String::new(),
            endpoint: String::new(),
            plus_menu: None,
            header_menu: None,
            window_focused: true,
            minimized: false,
            sidebar_width: 370.0,
            sidebar_drag: false,
            term_menu: None,
            term_menu_link: None,
            hover_link: None,
            hover_at: None,
            link_seq: 0,
            exists: terminal::Exists::default(),
            term: terminal::Extras::default(),
            find: None,
            reported_at: None,
            primary: None,
            reporting: HashSet::new(),
            kept: crate::local::WindowRecord::default(),
            ides: Default::default(),
        };
        app.kept = crate::local::WindowRecord::read(&window_file(app.profile.as_deref()));
        app.focus_mode = app.kept.focus_mode;
        app.sidebar_width = app
            .kept
            .sidebar
            .unwrap_or_else(|| app.tokens.size("sidebar", 370.0))
            .clamp(SIDEBAR_MIN, SIDEBAR_MAX);
        app.endpoint = link::describe(&link::endpoint(app.profile.as_deref()));
        app.seen_seq = seen_seq;
        app.notice = app.script.notice.clone();
        if app.script.split {
            let _ = app.run(Action::SplitBeside);
        }
        if app.script.leader {
            app.keymap.press(app.keymap.leader);
            app.guide = true;
        }
        let shoot = match app.script.screenshot.as_ref().map(|(_, s)| *s) {
            Some(seconds) => later(Duration::from_secs(seconds), Message::Shoot(None)),
            None => Task::none(),
        };
        (app, Task::batch([shoot, read_screen_rate()]))
    }

    fn theme(&self) -> Theme {
        let p = &self.palette;
        Theme::custom(
            "Hangar",
            iced::theme::Palette {
                background: color(p.bg.base),
                text: color(p.text.primary),
                primary: color(p.accent.default),
                success: color(p.state.working),
                warning: color(p.state.needs),
                danger: color(p.status.danger),
            },
        )
    }

    fn daemon(&self) -> Option<&Arc<dyn DaemonLink>> {
        self.handle.as_ref().map(|h| &h.0)
    }

    fn up(&self) -> bool {
        matches!(self.link, Link::Up)
    }

    fn send(&self, request: impl FnOnce(&dyn DaemonLink)) {
        if let Some(link) = self.daemon() {
            request(link.as_ref());
        }
    }

    fn session(&self, id: &str) -> Option<&SessionInfo> {
        self.snapshot.sessions.iter().find(|s| s.id == id)
    }

    fn card(&self, id: &str) -> Option<Card> {
        if let Some(card) = self.models.cards.borrow().get(id) {
            return Some(card.clone());
        }
        let mut card = self.session(id).map(|s| cards::card(s, &self.local, self.focused()))?;
        if let Some(detail) = self.details.get(id) {
            cards::apply_detail(&mut card, detail, now_ms());
        }
        self.models.built.set(self.models.built.get() + 1);
        self.models.cards.borrow_mut().insert(id.to_string(), card.clone());
        Some(card)
    }

    /// The session in the focused pane.
    fn focused(&self) -> Option<&str> {
        self.panes.get(self.focus).and_then(|slot| slot.session.as_deref())
    }

    /// "Hangar · project/folder" of the focused session, so time trackers that read window
    /// titles know which work is on screen.
    fn title(&self) -> String {
        let app = match (self.kept.badge, crate::instance::name()) {
            (Some(letter), _) => format!("Hangar {letter}"),
            (None, Some(name)) => format!("Hangar {name}"),
            (None, None) => "Hangar".to_string(),
        };
        let Some(session) = self.focused().and_then(|id| self.session(id)) else {
            return app;
        };
        let folder = session.folder.file_name().map(|f| f.to_string_lossy().into_owned());
        let place = match (session.project.as_str(), folder) {
            ("", Some(folder)) => folder,
            (project, Some(folder)) if folder != project => format!("{project}/{folder}"),
            (project, _) => project.to_string(),
        };
        if place.is_empty() { app } else { format!("{app} \u{b7} {place}") }
    }

    fn grid(&self, pane: Pane) -> screen::Size {
        self.grids.get(&pane).copied().unwrap_or(screen::Size { cols: 80, rows: 24 })
    }

    fn sidebar_model(&self) -> std::rc::Rc<cards::Sidebar> {
        if let Some(bar) = self.models.sidebar.borrow().as_ref() {
            return bar.clone();
        }
        let mut bar =
            cards::sidebar(&self.snapshot.sessions, &self.local, &self.order, self.focused());
        let now = now_ms();
        for card in bar.groups.iter_mut().flat_map(|g| g.cards.iter_mut()) {
            if let Some(detail) = self.details.get(&card.id) {
                cards::apply_detail(card, detail, now);
            }
        }
        self.models.built.set(self.models.built.get() + 1);
        let bar = std::rc::Rc::new(bar);
        *self.models.sidebar.borrow_mut() = Some(bar.clone());
        bar
    }

    /// Orders the list again, unless the pointer is on it or a hover card is open: then the
    /// cards hold their places and only new or gone ones change it.
    fn reorder(&mut self, force: bool) {
        // The list, its cards and Ctrl+K read what changed before a reorder.
        self.models.clear();
        let mut fresh = cards::narrow(
            cards::order(&self.snapshot.sessions, &self.local, &self.filters),
            |id| cards::pr_passes(&self.pr_filter, self.pr_state(id).as_deref()),
            &self.local.settings.pinned,
            !self.filters.only_waiting,
        );
        let now = hangar_core::ids::now_ms();
        let standing = cards::standing_marks(&self.local.marked, &self.snapshot.sessions, now);
        if standing.len() != self.local.marked.len() && !self.snapshot.sessions.is_empty() {
            self.local.marked = standing;
            self.save_marks();
        }
        // Once the daemon says a prompted session works, its own word takes over for good.
        let sessions = &self.snapshot.sessions;
        self.local.prompted.retain(|id, at| {
            let reported = sessions.iter().find(|s| s.id == *id).map(|s| s.state.as_str());
            let reported = reported.and_then(State::from_slug).unwrap_or(State::Done);
            cards::prompted(*at, reported, now)
        });
        let working: Vec<&str> = self
            .snapshot
            .sessions
            .iter()
            .filter(|s| s.state == "working")
            .map(|s| s.id.as_str())
            .collect();
        self.working_since.retain(|id, _| working.contains(&id.as_str()));
        for id in working {
            self.working_since.entry(id.to_string()).or_insert(now);
        }
        if self.filters.only_waiting {
            let (sessions, local) = (&self.snapshot.sessions, &self.local);
            let place = |id: &str| cards::queue_place(sessions, local, id);
            for group in &mut fresh {
                group.ids = self.queue.arrange(&group.ids, place, now);
            }
            // Pinned sessions go first whatever their state, even ones the list would leave
            // out, so he can keep what he focuses on at the top.
            let pinned: Vec<String> = sessions
                .iter()
                .filter(|s| local.settings.pinned.contains(&s.id))
                .map(|s| s.id.clone())
                .collect();
            view::pins_first(&mut fresh, pinned);
        }
        let still = self.pointer_in_list
            || self.peek.as_ref().is_some_and(|p| p.open)
            || self.menu.is_some()
            || self.options;
        self.order = if still && !force { cards::hold(&self.order, &fresh) } else { fresh };
    }

    /// Rebuilds the view of every session whose grid changed since the last frame.
    fn refresh(&mut self) {
        let mut changed = Vec::new();
        for (id, attached) in self.attached.iter_mut() {
            if attached.screen.take_dirty() {
                match attached.screen.update(&mut attached.view) {
                    screen::Damage::Full => {
                        attached.cache.clear();
                        attached.preview_cache.clear();
                    }
                    screen::Damage::Rows(rows) => {
                        attached.cache.clear_rows(&rows);
                        attached.preview_cache.clear_rows(&rows);
                    }
                }
                changed.push(id.clone());
            }
        }
        if !changed.is_empty() {
            self.terminals_changed(&changed);
        }
    }

    fn attach(&mut self, id: &str, grid: screen::Size) {
        if self.attached.contains_key(id) {
            return;
        }
        let Some(Handle(link, wake)) = self.handle.clone() else { return };
        let dirty = Arc::new(AtomicBool::new(true));
        let drawn = screen::Drawn::new(self.views.clone());
        let wake = move || {
            let _ = wake.send(());
        };
        let hidden = || HIDDEN_OUTPUT.store(true, Ordering::Release);
        let notify = screen::notify(dirty.clone(), drawn.clone(), wake, hidden);
        let session = link.attach(id, grid.cols, grid.rows, notify);
        let screen = Screen::new(session, dirty, drawn, self.palette.terminal);
        let asleep = self.session(id).is_some_and(|s| s.asleep);
        let attached = Attached {
            screen,
            view: View::default(),
            cache: crate::terminal_view::Grid::new(),
            preview_cache: crate::terminal_view::Grid::new(),
            asleep,
            exited: false,
            scroller: crate::scroll::Scroller::default(),
        };
        self.attached.insert(id.to_string(), attached);
    }

    /// Whether a pane or a preview still shows `id`, or a chat message to it is still on its
    /// way: its Enter waits on what the screen shows, which a detached session no longer has.
    fn needed(&self, id: &str) -> bool {
        self.preview.as_deref() == Some(id)
            || self.panes.iter().any(|(_, slot)| slot.session.as_deref() == Some(id))
            || self.chats.get(id).is_some_and(|c| c.sending.iter().any(|s| s.on_its_way()))
    }

    fn release(&mut self, id: &str) {
        if !self.needed(id) && self.attached.remove(id).is_some() {
            self.send(|l| l.detach(id));
        }
    }

    /// Puts `id` in the focused pane, or in the other one while the focused pane is pinned.
    fn show(&mut self, id: String) {
        self.pinned_redirect(&id);
        self.show_here(id);
    }

    /// Puts `id` in the focused pane, attaching to it if nothing else shows it, and lets go of
    /// the session the pane showed before when nothing else shows it.
    fn show_here(&mut self, id: String) {
        self.models.clear();
        self.user_chose();
        self.send(|l| l.showing(Some(&id)));
        let grid = self.grid(self.focus);
        let previous = self.panes.get_mut(self.focus).and_then(|s| s.session.replace(id.clone()));
        if let Some(old) = previous.filter(|old| *old != id) {
            self.release(&old);
        }
        self.attach(&id, grid);
        if let Some(attached) = self.attached.get(&id) {
            attached.screen.resize(grid);
        }
        // "Sesión dormida. Enter, o un clic en su tarjeta, retoma la conversación."
        if self.session(&id).is_some_and(|s| s.asleep) {
            self.send(|l| l.wake(&id));
        }
        // Opening a session is reading what it said.
        self.inbox.mark_read(&id);
        #[cfg(windows)]
        crate::toast::withdraw(&id);
        #[cfg(not(windows))]
        crate::notify_desktop::withdraw(&id);
        self.speech.stop_other_than(&id);
        self.say_opened(&id);
        self.recent.retain(|r| *r != id);
        self.recent.insert(0, id);
        self.recent.truncate(RECENT);
        self.closing = None;
        self.refresh();
    }

    /// The session a preview should borrow now, by what is open.
    fn wanted_preview(&self) -> Option<String> {
        match &self.overlay {
            Overlay::Palette { needle, at, .. } => match self.palette_results(needle).get(*at) {
                Some((item, _)) => match quick::pick(&item.key) {
                    Some(Pick::Session(id)) => Some(id),
                    _ => None,
                },
                None => None,
            },
            Overlay::Bandeja { at, .. } => self.bandeja_queue().get(*at).cloned(),
            _ => self
                .peek
                .as_ref()
                .filter(|p| p.open && self.focused() != Some(p.id.as_str()))
                .map(|p| p.id.clone()),
        }
    }

    fn sync_preview(&mut self) {
        let wanted = self.wanted_preview();
        if wanted == self.preview {
            return;
        }
        let old = std::mem::replace(&mut self.preview, wanted.clone());
        if let Some(id) = wanted {
            let grid = self.grid(self.focus);
            self.attach(&id, grid);
        }
        if let Some(old) = old {
            // A session still in a pane keeps its pane's drawing, not the preview's.
            if let Some(attached) = self.attached.get(&old) {
                attached.preview_cache.clear();
            }
            self.release(&old);
        }
        self.refresh();
    }

    fn set_notice(&mut self, notice: impl Into<String>) {
        let notice = notice.into();
        eprintln!("hangar-next: {notice}");
        self.notice = Some(notice);
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let started = frame_log().then(|| (std::time::Instant::now(), message_kind(&message)));
        let task = self.update_timed(message);
        // A missing Linux helper (wl-paste, notify-send...) is said once, on the next message.
        // Not in tests: the report is global to the process, so one test's would leak into
        // another's notice.
        #[cfg(not(test))]
        if let Some(missing) = hangar_core::platform::helpers::take_notice() {
            self.set_notice(missing);
        }
        if let Some((started, kind)) = started
            && let Some(line) = slow_frame("update", &kind, started.elapsed())
        {
            eprintln!("{line}");
        }
        task
    }

    fn update_timed(&mut self, message: Message) -> Task<Message> {
        let changes = changes_models(&message);
        if changes {
            self.models.clear();
        }
        let before = self.focused().map(|id| (id.to_string(), self.view_of(id)));
        let from_code_view = matches!(message, Message::Ide(..));
        let task = self.handle_message(message);
        let moved = self.track_mode(before, from_code_view);
        self.note_layout();
        let restore = self.focused().filter(|id| !self.restored.contains(*id)).map(String::from);
        let restored = restore.map_or_else(Task::none, |id| self.restore_mode(&id));
        let task = Task::batch([task, moved, restored]);
        // What handling it changed (focus, order, filters) is built again on first use.
        if changes {
            self.models.clear();
        }
        self.sync_preview();
        task
    }

    fn handle_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Ready(handle) => {
                // A fresh client: whatever the old one attached is gone with it.
                if let Some(old) = self.handle.replace(handle) {
                    old.0.stop();
                }
                self.attached.clear();
                let shown: Vec<(String, screen::Size)> = self
                    .panes
                    .iter()
                    .filter_map(|(pane, slot)| {
                        slot.session.clone().map(|id| (id, self.grid(*pane)))
                    })
                    .collect();
                for (id, grid) in shown {
                    self.attach(&id, grid);
                }
                self.preview = None;
            }
            Message::Retry => {
                self.generation += 1;
                self.link = Link::Connecting;
            }
            Message::Daemon(events) => {
                let mut shots = Vec::new();
                for event in events {
                    match event {
                        // `hangar shot`: the window photographs itself into the file named.
                        Event::Shot(path) => {
                            shots.push(self.handle_message(Message::Shoot(Some(path))))
                        }
                        event => shots.push(self.apply(event)),
                    }
                }
                // New logged events wake the client without an event of their own.
                self.pull_events();
                self.refresh();
                shots.push(self.refind());
                return Task::batch(shots);
            }
            Message::Local(local) => {
                let first = !self.filters_loaded;
                if first {
                    // An extra window opens on its own filter, or on the first window's.
                    let kept = self.kept.filters.clone();
                    let record = kept.as_ref().unwrap_or(&local.settings.filters);
                    self.filters = cards::filters_from(record);
                    self.pr_filter = record.pr.clone();
                }
                self.filters_loaded = true;
                let mut local = *local;
                local.prs = self.slow.prs.clone();
                local.marked = std::mem::take(&mut self.local.marked);
                local.prompted = std::mem::take(&mut self.local.prompted);
                // The reading thread knows nothing of the bell: without this, every reading
                // reorders the list as if his unread notices were read.
                local.notified = self.inbox.unread_panes();
                if local.logos != self.local.logos {
                    self.logo_caches.values().for_each(Cache::clear);
                    self.svg_logos = local
                        .logos
                        .iter()
                        .filter_map(|(repo, logo)| match logo {
                            Logo::Svg(bytes) => Some((
                                repo.clone(),
                                iced::widget::svg::Handle::from_memory(bytes.clone()),
                            )),
                            Logo::Pixels(_) => None,
                        })
                        .collect();
                }
                self.apply_font(&local.settings.font);
                self.apply_theme(&local.settings.theme);
                if local.config_problem.is_some()
                    && local.config_problem != self.local.config_problem
                    && let Some(problem) = &local.config_problem
                {
                    self.set_notice(problem.clone());
                }
                self.config =
                    local.config.as_ref().and_then(|v| serde_json::from_value(v.clone()).ok());
                if first && let Some(config) = &self.config {
                    self.send(|l| l.config_loaded(config));
                }
                self.local = local;
                self.merge_records();
                self.reorder(first);
            }
            Message::Slow(slow) => {
                self.local.prs = slow.prs.clone();
                self.slow = *slow;
                self.reorder(false);
            }
            Message::Select(id) => {
                self.menu = None;
                self.show(id);
            }
            Message::Key(event) => return self.key(event),
            Message::Mouse(surface, mouse) => return self.mouse(surface, mouse),
            Message::PaneClicked(pane) => return self.focus_pane(pane),
            Message::Views(msg) => return self.views_message(msg),
            Message::ShowPrs(id) => {
                self.prs_filter.all = false;
                return self.set_view(&id, panes::View::PullRequests);
            }
            Message::Prs(msg) => self.prs_filter.update(msg),
            Message::PaneResized(event) => self.panes.resize(event.split, event.ratio),
            Message::Paste(Some(text)) => {
                if let Some(id) = self.typing_target()
                    && let Some(attached) = self.attached.get(&id)
                {
                    let bracketed = attached.screen.mode().contains(TermMode::BRACKETED_PASTE);
                    let bytes = keys::paste(&text, bracketed);
                    attached.screen.select_clear();
                    attached.screen.scroll_to_bottom();
                    self.send(|l| l.input(&id, &bytes));
                    self.typed_in_terminal(&id);
                }
            }
            Message::Paste(None) => {}
            Message::Guide(chord) => {
                self.guide = chord == self.chord && self.keymap.pending().is_some()
            }
            Message::Run(action) => return self.run(action),
            Message::TermSpaceHold(seq) => return self.term_space_hold(seq),
            Message::Focus(focused) => return self.focus_changed(focused),
            Message::WindowSized => {
                let was = self.minimized;
                self.minimized = MINIMIZED.load(Ordering::Relaxed);
                if was != self.minimized {
                    self.chat_pause(self.minimized);
                }
                self.set_pace();
                return read_screen_rate();
            }
            Message::ScreenRate(hz) => {
                let mhz = hz.map_or(0, |hz| (hz * 1000.0).round() as u64);
                SCREEN_MHZ.store(mhz, Ordering::Relaxed);
                self.set_pace();
            }
            Message::Shoot(target) => {
                return iced::window::latest()
                    .and_then(iced::window::screenshot)
                    .map(move |shot| Message::Shot(target.clone(), shot));
            }
            Message::Shot(target, shot) => {
                let scripted = target.is_none();
                let path =
                    target.or_else(|| self.script.screenshot.as_ref().map(|(p, _)| p.clone()));
                if let Some(path) = path {
                    let (width, height) = (shot.size.width, shot.size.height);
                    match script::save_png(&path, width, height, &shot.rgba) {
                        Ok(()) => println!("{}", path.display()),
                        Err(e) => eprintln!("hangar-next: the screenshot was not saved: {e}"),
                    }
                }
                if scripted {
                    return iced::exit();
                }
            }
            Message::PointerInList(inside) => {
                self.pointer_in_list = inside;
                if !inside {
                    self.reorder(false);
                }
            }
            Message::Options(open) => {
                self.options = open;
                self.options_at = None;
                self.menu = None;
            }
            Message::Filter(change) => self.filter(change),
            Message::ProjectSearch(text) => self.options_search(text),
            Message::OptionsSubmit => return self.options_activate(),
            Message::PeekEnter(id) => {
                self.peek_seq += 1;
                let reopening = self.peek.as_ref().is_some_and(|p| p.id == id && p.open);
                if !reopening {
                    let y = cursor().y;
                    self.peek = Some(Peek {
                        id,
                        y,
                        open: false,
                        reply: String::new(),
                        sent: false,
                        keys: false,
                    });
                    return later(PEEK_DELAY, Message::PeekOpen(self.peek_seq));
                }
            }
            Message::PeekOpen(seq) => {
                if seq == self.peek_seq
                    && let Some(peek) = &mut self.peek
                {
                    peek.open = true;
                }
            }
            Message::PeekLeave => {
                self.peek_seq += 1;
                match self.peek.as_ref().map(|p| p.open) {
                    Some(true) => return later(PEEK_LINGER, Message::PeekExpire(self.peek_seq)),
                    Some(false) => self.peek = None,
                    None => {}
                }
            }
            Message::PeekStay => self.peek_seq += 1,
            // A reply being written keeps the card, as GTK's does.
            Message::PeekExpire(seq) => {
                if seq == self.peek_seq && self.peek.as_ref().is_none_or(|p| p.reply.is_empty()) {
                    self.close_peek();
                }
            }
            Message::PeekReply(text) => {
                if let Some(peek) = &mut self.peek {
                    peek.reply = text;
                    peek.sent = false;
                }
            }
            Message::PeekSend => {
                if let Some(peek) = &mut self.peek {
                    let text = std::mem::take(&mut peek.reply);
                    if !text.trim().is_empty() {
                        peek.sent = true;
                        let id = peek.id.clone();
                        self.reply(&id, &text);
                    }
                }
            }
            Message::Menu(id) => {
                // A menu closes the hover card first, so neither covers the other.
                if id.is_some() {
                    self.peek = None;
                }
                self.menu = id.map(|id| CardMenu::on_card(id, cursor()));
                self.menu_at = None;
                self.options = false;
                self.bell_open = false;
            }
            Message::MenuDo(item) => return self.menu_do(item),
            Message::CloseAsk(id) => {
                if self.closing.as_deref() == Some(id.as_str()) {
                    self.closing = None;
                    self.send(|l| l.close(&id));
                } else {
                    self.closing = Some(id);
                }
            }
            // Starting the browser takes a process launch: never on the window's thread.
            Message::OpenUrl(url) => {
                return background(move || match open_url(&url) {
                    Ok(()) => Message::Ignore,
                    Err(e) => Message::Notice(Some(format!("No pude abrir {url}: {e}"))),
                });
            }
            Message::Notice(notice) => self.notice = notice,
            Message::Converse(id, on) => return self.set_conversing(&id, on),
            Message::Heard(id, seq, heard) => return self.heard(&id, seq, heard),
            Message::SpeechMute(id, mute) => {
                self.menu = None;
                if mute {
                    self.speech.end_conversation(&id);
                }
                self.save(|config| match mute {
                    true => _ = config.speech.muted.insert(id),
                    false => _ = config.speech.muted.remove(&id),
                });
            }
            Message::Settings(msg) => return self.settings_update(msg),
            // Settings' phone row opens the pairing screen in its place.
            Message::ConnectPhone => return self.phone_open(),
            Message::External(_, _, _) if !terminal::may_start_programs() => {}
            Message::External(program, args, folder) => {
                if let Err(e) =
                    hangar_core::platform::command(program).args(args).arg(&folder).spawn()
                {
                    self.set_notice(format!("No pude abrir {program}: {e}"));
                }
            }
            Message::PaletteInput(text) => {
                if let Overlay::Palette { needle, at, actions } = &mut self.overlay {
                    *needle = text;
                    *at = 0;
                    *actions = None;
                }
            }
            Message::PaletteSubmit => return self.palette_run(),
            Message::PaletteChoose(index) => {
                if let Overlay::Palette { at, actions, .. } = &mut self.overlay {
                    *at = index;
                    *actions = None;
                }
                return self.palette_run();
            }
            Message::PaletteHover(index) => {
                if let Overlay::Palette { at, actions, .. } = &mut self.overlay {
                    *at = index;
                    *actions = None;
                }
            }
            Message::PaletteDo(index) => {
                if let Overlay::Palette { actions, .. } = &mut self.overlay {
                    *actions = Some(index);
                }
                return self.palette_run();
            }
            Message::ProjectsInput(text) => {
                if let Overlay::Projects { needle, at } = &mut self.overlay {
                    *needle = text;
                    *at = 0;
                }
            }
            Message::ProjectsSubmit => {
                if let Overlay::Projects { at, .. } = &self.overlay {
                    return self.projects_pick(*at, true);
                }
            }
            Message::ProjectsChoose(index) => return self.projects_pick(index, true),
            Message::ProjectsToggle(index) => return self.projects_pick(index, false),
            Message::BandejaInput(text) => {
                if let Overlay::Bandeja { reply, .. } = &mut self.overlay {
                    *reply = text;
                }
            }
            Message::BandejaSend => self.bandeja_send(),
            Message::BandejaKey(key) => return self.bandeja_key(key),
            Message::AwayOpen(id) => {
                self.overlay = Overlay::None;
                if self.session(&id).is_some() {
                    self.show(id);
                }
            }
            Message::AwayClear => {
                self.mark_away_seen();
                self.overlay = Overlay::None;
            }
            Message::RunsOpen(id) => {
                self.overlay = Overlay::None;
                if self.session(&id).is_some() {
                    self.show(id);
                }
            }
            Message::RenameStart(id) => return self.start_rename(id),
            // "+ repo" opens the folder dialog at once; the box stays to type a path instead.
            Message::Ask(Ask::AddRepo(back)) => {
                return Task::batch([self.ask(Ask::AddRepo(back)), self.pick_repo(back)]);
            }
            Message::Ask(ask) => return self.ask(ask),
            Message::Account(at) => {
                if at < self.accounts.len() {
                    self.account = Some(at);
                }
                let field = match self.overlay {
                    Overlay::Picker { .. } => "picker",
                    Overlay::Worktree(_) => "worktree-search",
                    _ => "prompt",
                };
                return iced::widget::operation::focus(iced::widget::Id::new(field));
            }
            Message::FolderProfiles(found) => self.folder_profiles.extend(found),
            Message::PromptInput(value) => {
                if let Overlay::Prompt { text, .. } = &mut self.overlay {
                    *text = value;
                }
            }
            Message::PromptSubmit => {
                if let Overlay::Prompt { ask, text } =
                    std::mem::replace(&mut self.overlay, Overlay::None)
                {
                    return self.answer_prompt(ask, text.trim());
                }
            }
            Message::Mark(id, unread) => {
                self.menu = None;
                self.send(|l| l.mark(&id, unread));
            }
            Message::DeleteView(name) => self.save(|c| c.views.retain(|v| v.name != name)),
            Message::MoveView(name, up) => self.save(|c| {
                let Some(at) = c.views.iter().position(|v| v.name == name) else { return };
                let to = if up { at.checked_sub(1) } else { Some(at + 1) };
                if let Some(to) = to.filter(|to| *to < c.views.len()) {
                    c.views.swap(at, to);
                }
            }),
            Message::Pin(id) => {
                self.menu = None;
                let alive: std::collections::HashSet<&str> =
                    self.snapshot.sessions.iter().map(|s| s.id.as_str()).collect();
                let mut pinned = self.local.settings.pinned.clone();
                // Ids of sessions gone since go with the next change.
                pinned.retain(|p| alive.contains(p.as_str()));
                if !pinned.remove(&id) {
                    pinned.insert(id);
                }
                self.save(|c| c.pinned = pinned);
                self.reorder(true);
            }
            Message::PickLogo(repo) => return self.pick_logo(repo),
            Message::LogoPicked(repo, picked) => return self.logo_picked(repo, picked),
            Message::LogoSaved(repo, saved) => self.logo_saved(repo, saved),
            Message::ClearLogo(repo) => self.clear_logo(repo),
            Message::PickRepo(back) => return self.pick_repo(back),
            Message::RepoPicked(back, picked) => return self.repo_picked(back, picked),
            Message::RemoveProject(repo) => {
                self.menu = None;
                self.save(|c| c.repos.retain(|r| *r != repo));
            }
            Message::CloseOverlay => self.overlay = Overlay::None,
            Message::OpenPhone => return self.phone_open(),
            Message::Phone(message) => return self.phone_message(message),
            Message::Chat(message) => {
                let background = matches!(message, chat::ChatMsg::Event(..));
                let task = self.chat_message(message);
                // What he left unsent survives a restart, a crash or another window.
                if !background {
                    self.keep_drafts();
                }
                return task;
            }
            Message::Artifact(message) => return self.artifact_message(message),
            Message::Present(message) => return self.present_message(message),
            Message::Browser(message) => return self.browser_message(message),
            Message::Tick => {
                if self.steady.ripen(&mut self.snapshot.sessions, now_ms()) {
                    self.reorder(false);
                }
                let overdue = self.chat_overdue();
                return Task::batch([self.ui_turns(), self.tick(), self.phone_tick(), overdue]);
            }
            Message::QuietPicker(open) => self.quiet_picker = open,
            Message::QuietSet(on, until) => {
                self.quiet_picker = false;
                self.send(|l| l.set_quiet(on, until));
                // Shown at once; the daemon's next list confirms it.
                let record = on.then_some(hangar_proto::QuietRecord { until_ms: until });
                self.quiet_changed(record);
            }
            Message::Branch(folder, branch) => {
                self.branches_reading.remove(&folder);
                if let Some(branch) = branch {
                    self.branches.insert(folder, (branch, now_ms()));
                }
            }
            Message::PickerInput(text) => {
                if let Overlay::Picker { needle } = &mut self.overlay {
                    *needle = text;
                }
            }
            Message::PickerOpen(folder) => {
                let account = self.chosen_profile();
                self.overlay = Overlay::None;
                self.open_in(folder, account);
            }
            Message::PickerFirst => {
                let Overlay::Picker { needle } = &self.overlay else { return Task::none() };
                let first = crate::dialogs::picker(&self.slow.repos, needle)
                    .into_iter()
                    .find_map(|g| g.rows.into_iter().next());
                if let Some((folder, _)) = first {
                    return self.update(Message::PickerOpen(folder));
                }
            }
            Message::WorktreeSearch(text) => {
                if let Overlay::Worktree(quick) = &mut self.overlay {
                    quick.needle = text;
                }
            }
            Message::WorktreeChoose(repo) => {
                if let Overlay::Worktree(quick) = &mut self.overlay {
                    quick.chosen = Some(repo);
                }
                return self.create_worktree();
            }
            Message::WorktreeName(text) => {
                if let Overlay::Worktree(quick) = &mut self.overlay {
                    quick.name = text;
                }
            }
            Message::WorktreeCreate => return self.create_worktree(),
            Message::WorktreeNamed(repo, branch, account) => {
                return self.request_worktree(repo, branch, account);
            }
            Message::MarkState(id, state) => self.mark_state(id, state),
            Message::DeleteAsk(id) => return self.delete_ask(id),
            Message::DeleteReady(id, warning) => self.delete_ready(id, warning),
            Message::Confirmed(then) => self.confirmed(then),
            Message::OpenWith(opener) => return self.open_with(opener),
            Message::Bell(open) => {
                self.bell_open = open;
                self.menu = None;
                self.options = false;
            }
            Message::BellGo(id) => {
                self.bell_open = false;
                self.inbox.mark_read(&id);
                if self.session(&id).is_some() {
                    self.show(id);
                }
            }
            Message::BellReadAll => self.inbox.mark_all_read(),
            Message::BellClear => {
                self.inbox.clear();
                self.bell_open = false;
            }
            Message::TabMenu(id) => {
                self.plus_menu = None;
                self.header_menu = None;
                self.peek = None;
                self.menu = Some(CardMenu::on_tab(id, cursor()));
                self.menu_at = None;
                self.options = false;
                self.bell_open = false;
            }
            Message::TabClose(id) => {
                self.menu = None;
                self.send(|l| l.close(&id));
            }
            Message::TabCloseMany(victims) => self.close_tabs(victims),
            Message::PanelEnter(id, maximized, size) => {
                return self.panel_enter(id, maximized, size);
            }
            Message::PlusMenu(place) => {
                self.plus_menu = place.map(|(folder, pane)| (folder, pane, cursor()));
                self.menu = None;
                self.header_menu = None;
            }
            Message::HeaderMenu(open) => {
                self.header_menu = open.map(|(session, pane, group)| header_menu::Open {
                    session,
                    pane,
                    group,
                    at: cursor(),
                });
                self.plus_menu = None;
                self.menu = None;
            }
            Message::HeaderPick(message) => {
                self.header_menu = None;
                return self.update(*message);
            }
            Message::PageKey(action) => {
                self.artifacts.web.clicked_outside();
                return self.run(action);
            }
            Message::PrChanges(id) => {
                if self.focused() != Some(id.as_str()) {
                    self.show(id);
                }
                return self.run(Action::Branch);
            }
            Message::NewTab(folder, pane, what) => {
                self.plus_menu = None;
                self.new_tab(folder, pane, what);
            }
            Message::PasteText => return iced::clipboard::read().map(Message::Paste),
            Message::ImeCommit(id, text) => {
                self.to_bottom(&id);
                self.send(|l| l.input(&id, text.as_bytes()));
                self.typed_in_terminal(&id);
            }
            Message::PasteFiles(id, files) => {
                if self.chat_on(&id) {
                    let picks: Vec<ChatMsg> = files
                        .into_iter()
                        .map(|f| ChatMsg::Picked(id.clone(), Ok(Some(f))))
                        .collect();
                    let tasks: Vec<Task<Message>> =
                        picks.into_iter().map(|m| self.chat_message(m)).collect();
                    return Task::batch(tasks);
                }
                self.hand_files(&id, &files);
            }
            Message::LeaderTimeout(chord) => {
                if chord == self.chord && self.keymap.pending().is_some() {
                    self.keymap.cancel();
                    self.guide = false;
                }
            }
            Message::SidebarDrag(on) => {
                self.sidebar_drag = on;
                if !on {
                    self.kept.sidebar = Some(self.sidebar_width);
                    self.keep_window();
                }
            }
            Message::SidebarMove(x) => {
                let left = self.tokens.size("activitybar", 44.0);
                self.sidebar_width = fit_sidebar(x - left, window_size().width);
            }
            Message::TermMenu(id) => {
                self.term.menu_output = None;
                self.term_menu = id.map(|id| (id, cursor()));
            }
            Message::Ignore => {}
            Message::TermCopy => {
                self.term_menu = None;
                return self.run(Action::Copy);
            }
            Message::TermPaste => {
                self.term_menu = None;
                return self.run(Action::Paste);
            }
            which @ (Message::TermSelectOutput | Message::TermCopyOutput) => {
                let id = self.term_menu.take().map(|(id, _)| id);
                let output = self.term.menu_output.take();
                let screen = id.and_then(|id| self.attached.get(&id)).map(|a| &a.screen);
                let (Some(screen), Some(rows)) = (screen, output) else { return Task::none() };
                if matches!(which, Message::TermCopyOutput) {
                    return iced::clipboard::write(screen.output_text(rows));
                }
                screen.select_output(rows);
                self.refresh();
            }
            Message::OpenLink(target) => {
                let session = self.term_menu.take().map(|(id, _)| id);
                return self.open_term_link(target, session.as_deref(), false);
            }
            Message::CopyLink(url) => {
                self.term_menu = None;
                return iced::clipboard::write(url);
            }
            Message::BellEnd(session, seq) => self.bell_end(&session, seq),
            Message::LinkTip(seq) => {
                if let Some(h) = self.hover_link.as_mut().filter(|_| seq == self.link_seq) {
                    h.tip = true;
                }
            }
            Message::PathsChecked(checked) => return self.paths_checked(checked),
            Message::FindRun(seq) => self.find_run(seq),
            Message::FindFound(seq, found) => {
                self.find_found(seq, found);
                self.refresh();
            }
            Message::FindDo(what) => return self.find_do(what),
            Message::WindowState(maximized, size) => {
                self.kept.maximized = maximized;
                // A maximized window keeps the size it comes back to.
                // The window opens at this size before any zoom applies.
                if !maximized {
                    let scale = self.scale_factor();
                    self.kept.width = Some(size.width * scale);
                    self.kept.height = Some(size.height * scale);
                }
                self.keep_window();
            }
            Message::PasteClip(id, Ok(path)) => self.hand_files(&id, &[path]),
            Message::PasteClip(_, Err(e)) => self.set_notice(e),
            Message::Dropped(path) => {
                if let Some(pane) = self.pane_at(cursor())
                    && self.panes.get(pane).is_some_and(|s| s.session.is_some())
                {
                    self.focus = pane;
                }
                let Some(id) = self.typing_target() else { return Task::none() };
                if self.chat_on(&id) {
                    return self.chat_message(ChatMsg::Picked(id, Ok(Some(path))));
                }
                self.hand_files(&id, &[path]);
            }
            Message::ToastClicked(id) => {
                if self.session(&id).is_some() {
                    self.show(id);
                }
                return iced::window::latest().and_then(|window| {
                    iced::window::minimize(window, false).chain(iced::window::gain_focus(window))
                });
            }
            Message::Ide(id, msg) => return self.code_message(id, msg),
        }
        self.local.notified = self.inbox.unread_panes();
        Task::none()
    }

    /// Hands pasted, copied or dropped files to a session's terminal, never sending them.
    /// Claude Code at its prompt (its conversation is known and it asked for bracketed paste)
    /// gets them pasted, so a picture becomes `[Image #N]` and any other file an `@` mention;
    /// a shell gets each path typed, quoted for it, with a space after it.
    fn hand_files(&self, id: &str, paths: &[PathBuf]) {
        let bracketed = self
            .attached
            .get(id)
            .is_some_and(|a| a.screen.mode().contains(TermMode::BRACKETED_PASTE));
        self.to_bottom(id);
        if bracketed && self.claude_id(id).is_some() {
            let bytes = crate::app::terminal::paste::for_claude(paths);
            self.send(|l| l.input(id, &bytes));
            return;
        }
        for path in paths {
            let typed = typed_path(path);
            self.send(|l| l.input(id, typed.as_bytes()));
        }
    }

    /// What typing does to a terminal before its bytes: the selection goes, the view returns
    /// to the bottom.
    fn to_bottom(&self, id: &str) {
        if let Some(attached) = self.attached.get(id) {
            attached.screen.select_clear();
            attached.screen.scroll_to_bottom();
        }
    }

    /// Puts `asked` (one letter or digit, or nothing) on this window's icon and title, and on
    /// Windows tells the taskbar how to reopen this window from a pinned button.
    fn set_badge(&mut self, asked: &str) -> Task<Message> {
        let letter = crate::badge::letter(asked);
        if letter.is_none() && !asked.trim().is_empty() {
            self.set_notice("La letra de la ventana es una letra o un número");
            return Task::none();
        }
        self.kept.badge = letter;
        self.keep_window();
        let Some((rgba, size)) = icon_pixels(letter, &badge_colours(&self.palette)) else {
            return Task::none();
        };
        #[cfg(not(test))]
        crate::instance::mark_taskbar(self.profile.clone(), letter, rgba.clone(), size);
        let Ok(icon) = iced::window::icon::from_rgba(rgba, size, size) else {
            return Task::none();
        };
        iced::window::latest().and_then(move |id| iced::window::set_icon(id, icon.clone()))
    }

    fn keep_window(&self) {
        let (kept, file) = (self.kept.clone(), window_file(self.profile.as_deref()));
        write_later(move || {
            if let Err(e) = kept.write(&file) {
                eprintln!("hangar-next: could not keep the window's size: {e}");
            }
        });
    }

    /// Hands the notifications the inbox took to the desktop, unless "No molestar" holds
    /// them: then they wait in the list and in "Mientras no estabas".
    fn tell(
        &self,
        told: Vec<hangar_core::notify::Notification>,
        quiet: bool,
        sessions: &[SessionInfo],
    ) {
        if quiet || told.is_empty() || !terminal::may_start_programs() {
            return;
        }
        // Each window tells about the sessions it shows, so a toast and the lit taskbar button
        // lead to the window that holds the session, and none is told twice.
        let me = crate::instance::name();
        let windows: Vec<(String, view::Filters)> =
            crate::instance::open_extras(self.profile.as_deref())
                .into_iter()
                .map(|(name, record)| {
                    let filters = match Some(name.as_str()) == me {
                        true => self.filters.clone(),
                        false => cards::filters_from(&record),
                    };
                    (name, filters)
                })
                .collect();
        let told: Vec<_> = told
            .into_iter()
            .filter(|n| cards::notifies_here(&n.pane, sessions, &self.local, &windows, me))
            .collect();
        if told.is_empty() {
            return;
        }
        announce(told);
    }

    /// Takes the events the client heard of since the last look. The first time ever, every
    /// event from before this window started counts as seen, so the panel does not open on
    /// a week of history.
    /// Takes the logged events that arrived since the last ones; whether there were any.
    fn pull_events(&mut self) -> bool {
        let last = self.events.last().map_or(0, |e| e.seq);
        let fresh = match self.daemon() {
            Some(link) => link.log_after(last),
            None => return false,
        };
        if fresh.is_empty() {
            return false;
        }
        self.events.extend(fresh);
        if self.events.len() > hangar_proto::EVENTS_KEPT {
            let extra = self.events.len() - hangar_proto::EVENTS_KEPT;
            self.events.drain(..extra);
        }
        if self.seen_seq.is_none() {
            let before = self.events.iter().filter(|e| e.at_ms <= self.started_ms).map(|e| e.seq);
            self.set_seen(before.max().unwrap_or(0));
        }
        true
    }

    fn set_seen(&mut self, seq: u64) {
        self.seen_seq = Some(seq);
        let file = seen_file(self.profile.as_deref());
        write_later(move || {
            if let Err(e) = inbox::write_seen(&file, seq) {
                eprintln!("hangar-next: could not keep what was seen: {e}");
            }
        });
    }

    /// "Mientras no estabas": what the daemon logged since he last marked it seen.
    fn away_changes(&self) -> Vec<Change> {
        let seen = self.seen_seq.unwrap_or(u64::MAX);
        let unseen: Vec<hangar_proto::LogEvent> =
            self.events.iter().filter(|e| e.seq > seen).cloned().collect();
        inbox::from_events(&unseen)
    }

    /// Seen means read: the unread marks of those sessions go too.
    fn mark_away_seen(&mut self) {
        let sessions: HashSet<String> =
            self.away_changes().into_iter().map(|c| c.session).collect();
        for id in sessions {
            if self.records.get(&id).is_some_and(|r| r.unread) {
                self.send(|l| l.mark(&id, false));
            }
        }
        if let Some(last) = self.events.last().map(|e| e.seq) {
            self.set_seen(last);
        }
    }

    /// When "No molestar" ends, what it held shows in "Mientras no estabas", not as toasts.
    fn quiet_changed(&mut self, quiet: Option<hangar_proto::QuietRecord>) {
        let last = self.events.last().map_or(0, |e| e.seq);
        match (self.quiet.is_some(), quiet.is_some()) {
            (false, true) => self.quiet_from_seq = last,
            (true, false) => {
                let held = self.events.iter().any(|e| e.seq > self.quiet_from_seq && e.held);
                if held && matches!(self.overlay, Overlay::None) {
                    self.overlay = Overlay::Away { at: 0 };
                }
            }
            _ => {}
        }
        self.quiet = quiet;
    }

    /// How often the clock wakes the window, or never: once a second only while something
    /// counts time, rarely when nothing on screen changes with it, and not at all while the
    /// window is minimized and nothing waits on it.
    pub(super) fn tick_every(&self) -> Option<Duration> {
        // A chat message on its way is settled by the clock if its own looks were lost.
        let sending = self.chats.values().any(|c| c.sending.iter().any(|s| s.on_its_way()));
        if self.turns.waiting() > 0 || self.window_moved() || sending {
            return Some(TICK_EVERY);
        }
        if self.minimized {
            return None;
        }
        if self.window_focused && self.counts_time() {
            return Some(TICK_EVERY);
        }
        Some(IDLE_TICK)
    }

    /// Whether the window's size changed since it was kept.
    fn window_moved(&self) -> bool {
        let (size, scale) = (window_size(), self.scale_factor());
        WINDOW.load(Ordering::Relaxed) != 0
            && (self.kept.width, self.kept.height)
                != (Some(size.width * scale), Some(size.height * scale))
    }

    /// Whether something on screen changes by the second: a pulsing dot in the list, the
    /// "No molestar" countdown or its picker, a dictation, "Mientras no estabas", the
    /// Contexto panel's branch, or a daemon that stopped answering.
    fn counts_time(&self) -> bool {
        let list = self.panel.is_some() || (self.sidebar && !self.focus_mode);
        let pulsing = list
            && self.snapshot.sessions.iter().any(|s| {
                matches!(State::from_slug(&s.state), Some(State::Working | State::NeedsYou))
            });
        let silent = self
            .daemon()
            .and_then(|l| l.since_pong())
            .is_some_and(|silent| silent >= crate::context::SILENT_AFTER);
        // A spoken presentation moves to its next segment as the voice reaches it.
        let presenting = self.focused().is_some_and(|id| self.speech.showing(id).is_some());
        pulsing
            || silent
            || presenting
            || self.quiet.is_some()
            || self.quiet_picker
            || self.dictation.is_some()
            || self.context_open
            || matches!(self.overlay, Overlay::Away { .. })
            || self.runs_tick(list)
            || self.phone_ticks()
            || self.chats.values().any(|c| c.subagents_open && c.agents.iter().any(|a| a.running))
    }

    /// Paces terminal output by how much of the window he can see.
    fn set_pace(&self) {
        let hz = match SCREEN_MHZ.load(Ordering::Relaxed) {
            0 => None,
            mhz => Some(mhz as f64 / 1000.0),
        };
        let frame = output_frame(hz, self.minimized, self.window_focused);
        PACE_US.store(frame.saturating_sub(link::FRAME).as_micros() as u64, Ordering::Relaxed);
    }

    fn tick(&mut self) -> Task<Message> {
        if self.pull_events() {
            self.models.clear();
        }
        let size = window_size();
        let moved = self.window_moved();
        if !moved {
            RESIZE_TOLD.store(false, Ordering::Relaxed);
        }
        if moved && self.panel.is_none() && !self.full_screen {
            return iced::window::latest().and_then(move |window| {
                iced::window::is_maximized(window)
                    .map(move |maximized| Message::WindowState(maximized, size))
            });
        }
        if !self.context_open {
            return Task::none();
        }
        let Some(folder) = self.focused().and_then(|id| self.session(id)).map(|s| s.folder.clone())
        else {
            return Task::none();
        };
        let fresh = self.branches.get(&folder).is_some_and(|(_, at)| now_ms() < at + BRANCH_FOR_MS);
        if fresh || !self.branches_reading.insert(folder.clone()) {
            return Task::none();
        }
        background(move || {
            let branch = crate::context::read_branch(&folder);
            Message::Branch(folder, branch)
        })
    }

    fn close_peek(&mut self) {
        self.peek = None;
        self.reorder(false);
    }

    /// Types a reply into a session and sends it, waking it first when it sleeps.
    fn reply(&self, id: &str, text: &str) {
        if self.session(id).is_some_and(|s| s.asleep) {
            self.send(|l| l.wake(id));
        }
        let mut bytes = text.replace('\n', "\r").into_bytes();
        bytes.push(b'\r');
        self.to_bottom(id);
        self.send(|l| l.input(id, &bytes));
    }

    /// Space in a terminal. Claude Code's voice mode tells a held Space from a fast, steady
    /// run of spaces, which the keyboard's repeat through the window's frames is not. So the
    /// first press goes as typed, the keyboard's repeats are dropped, and a press still down
    /// after [`crate::chat::voice::HOLD_AFTER_MS`] sends its spaces from a thread at a steady
    /// pace until Space goes up. `None` leaves the key to the usual path.
    fn term_space_key(&mut self, event: &keyboard::Event) -> Option<Task<Message>> {
        use keyboard::key::Named;
        let space = keyboard::Key::Named(Named::Space);
        match event {
            keyboard::Event::KeyReleased { key, .. } if *key == space => {
                self.term_space = None;
                None
            }
            keyboard::Event::KeyPressed { key, modifiers, repeat, .. }
                if *key == space && modifiers.is_empty() =>
            {
                if *repeat {
                    return self.term_space.is_some().then(Task::none);
                }
                let plain = self.terminal_keys()
                    && self.up()
                    && self.find.is_none()
                    && self.menu.is_none()
                    && self.keymap.pending().is_none();
                let id = self.typing_target().filter(|_| plain)?;
                self.send(|l| l.input(&id, b" "));
                self.voice_seq += 1;
                self.term_space = Some((id, self.voice_seq, None));
                let wait = Duration::from_millis(crate::chat::voice::HOLD_AFTER_MS);
                Some(later(wait, Message::TermSpaceHold(self.voice_seq)))
            }
            _ => None,
        }
    }

    fn term_space_hold(&mut self, seq: u64) -> Task<Message> {
        let link = self.daemon().cloned();
        let every = self.space_every;
        if let Some((id, pressed, repeater @ None)) = self.term_space.as_mut()
            && *pressed == seq
            && let Some(link) = link
        {
            let session = id.clone();
            *repeater = Some(crate::chat::voice::Repeater::start(
                move || link.input(&session, b" "),
                every,
            ));
        }
        Task::none()
    }

    fn focus_changed(&mut self, focused: bool) -> Task<Message> {
        self.window_focused = focused;
        if !focused {
            self.term_space = None;
        }
        self.set_pace();
        self.redraw_cursors();
        // Space let go in another window never reaches this one: losing the keyboard ends it.
        let let_go = match focused {
            false => self.voice_held().map(|id| self.chat_message(ChatMsg::VoiceUp(id))),
            true => None,
        };
        // A program that asked hears the window gain or lose the keyboard.
        if let Some(id) = self.focused().map(String::from)
            && self
                .attached
                .get(&id)
                .is_some_and(|a| a.screen.mode().contains(TermMode::FOCUS_IN_OUT))
        {
            let bytes: &[u8] = if focused { b"\x1b[I" } else { b"\x1b[O" };
            self.send(|l| l.input(&id, bytes));
        }
        if focused {
            // The daemon sends `hangar show` and the other screen requests to the window
            // used last, so the one he brings to the front takes them.
            let showing = self.focused().map(String::from);
            self.send(|l| l.showing(showing.as_deref()));
        }
        if !focused {
            self.unfocused_since.get_or_insert(now_ms());
            return let_go.unwrap_or_else(Task::none);
        }
        let away = self.unfocused_since.take().map(|since| now_ms().saturating_sub(since));
        self.pull_events();
        if away.is_some_and(|ms| ms >= inbox::AWAY_AFTER_MS)
            && !self.away_changes().is_empty()
            && matches!(self.overlay, Overlay::None)
        {
            self.overlay = Overlay::Away { at: 0 };
        }
        // A window dragged to another screen usually gets the keyboard there.
        read_screen_rate()
    }

    fn filter(&mut self, change: FilterChange) {
        let f = &mut self.filters;
        match change {
            FilterChange::Group(group) => f.group = group,
            FilterChange::Sort(sort) => f.sort = sort,
            FilterChange::State(state) => match f.states.iter().position(|s| *s == state) {
                Some(at) => {
                    f.states.remove(at);
                }
                None => f.states.push(state),
            },
            FilterChange::Unread => f.unread = !f.unread,
            FilterChange::AllStates => {
                f.states.clear();
                f.unread = false;
            }
            FilterChange::Attention => f.only_waiting = !f.only_waiting,
            FilterChange::HideMain => f.hide_default_branch = !f.hide_default_branch,
            FilterChange::HideDetached => f.hide_detached = !f.hide_detached,
            FilterChange::ToggleProject(project) => {
                match f.projects.iter().position(|p| *p == project) {
                    Some(at) => {
                        f.projects.remove(at);
                    }
                    None => {
                        // Choosing a project shows it, even one he had left out.
                        f.hide_projects.retain(|h| *h != project);
                        f.projects.push(project);
                    }
                }
            }
            FilterChange::OnlyProject(project) => {
                f.hide_projects.retain(|h| *h != project);
                f.projects = vec![project];
            }
            FilterChange::HideProject(project) => {
                match f.hide_projects.iter().position(|h| *h == project) {
                    Some(at) => {
                        f.hide_projects.remove(at);
                    }
                    None => {
                        f.projects.retain(|p| *p != project);
                        f.hide_projects.push(project);
                    }
                }
            }
            FilterChange::AllProjects => {
                f.projects.clear();
                f.hide_projects.clear();
            }
            FilterChange::Pr(slug) => {
                self.pr_filter = if self.pr_filter == slug { String::new() } else { slug };
            }
            FilterChange::View(name) => {
                if let Some(record) = self.local.settings.views.iter().find(|v| v.name == name) {
                    *f = cards::filters_from(record);
                    self.pr_filter = record.pr.clone();
                }
            }
            FilterChange::Clear => {
                *f = Filters::default();
                self.pr_filter.clear();
            }
        }
        self.reorder(true);
        // The current filters persist, so the list opens as he left it.
        let record = self.record("");
        if !self.main_window {
            // An extra window keeps its filter to itself, so the first one's stays as it is.
            if self.kept.filters.as_ref() != Some(&record) {
                self.kept.filters = Some(record);
                self.keep_window();
            }
        } else if self.config.as_ref().is_some_and(|c| c.filters != record) {
            self.save(|c| c.filters = record);
        }
    }

    /// The record a saved view, or the config's current filters, keep for what is on now.
    fn record(&self, name: &str) -> hangar_core::config::ViewRecord {
        let mut record = cards::record_from(name, &self.filters);
        record.pr = self.pr_filter.clone();
        record
    }

    /// The pull request state of a session, the daemon's answer first.
    fn pr_state(&self, id: &str) -> Option<String> {
        if let Some(pr) = self.details.get(id).and_then(|d| d.pr.as_ref()) {
            return Some(pr.state.clone());
        }
        let folder = &self.session(id)?.folder;
        self.local.prs.get(folder).map(|pr| crate::local::pr_slug(pr.state).to_string())
    }

    fn apply(&mut self, event: Event) -> Task<Message> {
        if !matches!(event, Event::Redraw { .. } | Event::Resized { .. } | Event::Copy { .. }) {
            self.models.clear();
        }
        match event {
            Event::Connected { .. } => {
                self.link = Link::Up;
                self.send(|l| l.list());
                // Everything the daemon kept, so "Mientras no estabas" covers the time this
                // window was closed too.
                self.send(|l| l.events(0));
                // The sidebar's footer shows them at all times, so the window follows them.
                self.send(|l| l.follow_runs());
            }
            Event::Disconnected { reason } | Event::Refused { reason } => {
                let attempts = match &self.link {
                    Link::Down { attempts, .. } => attempts + 1,
                    _ => 1,
                };
                self.link = Link::Down { attempts, reason };
            }
            Event::Sessions { snapshot, records, details, quiet, .. } => {
                let on_screen = self.focused().map(String::from);
                let fresh = self.watch.observe(&snapshot.sessions, on_screen.as_deref(), now_ms());
                let told = notices::record(&mut self.inbox, fresh, &snapshot.sessions);
                self.tell(told, quiet.is_some(), &snapshot.sessions);
                if !self.chatting_restored && !snapshot.sessions.is_empty() {
                    self.chatting_restored = true;
                    for record in records.iter().filter(|r| r.chatting) {
                        self.chats.entry(record.id.clone()).or_default().on = true;
                        self.restore_draft(&record.id);
                    }
                }
                self.records = records.into_iter().map(|r| (r.id.clone(), r)).collect();
                self.prune_tabs(&snapshot.sessions);
                self.details = details.into_iter().map(|d| (d.session.clone(), d)).collect();
                self.speak_turns(&snapshot.sessions, on_screen.as_deref());
                self.quiet_changed(quiet);
                self.merge_records();
                for session in &snapshot.sessions {
                    self.logo_caches.entry(session.id.clone()).or_default();
                    // A session the daemon woke is no longer asleep on screen.
                    if let Some(attached) = self.attached.get_mut(&session.id) {
                        attached.asleep = session.asleep;
                    }
                }
                let mut snapshot = snapshot;
                self.steady.apply(&mut snapshot.sessions, now_ms());
                self.snapshot = snapshot;
                self.local.notified = self.inbox.unread_panes();
                self.reorder(false);
                if let Some(id) = self.want_show.take() {
                    self.show_when_listed(id);
                }
                let mut script = self.run_script();
                if !self.snapshot.sessions.is_empty() {
                    script = Task::batch([script, self.restore_layout()]);
                }
                let gone: Vec<String> =
                    self.attached.keys().filter(|id| self.session(id).is_none()).cloned().collect();
                for id in gone {
                    self.attached.remove(&id);
                    for (_, slot) in self.panes.iter_mut() {
                        if slot.session.as_deref() == Some(id.as_str()) {
                            slot.session = None;
                        }
                    }
                }
                return Task::batch([script, self.converse_tick()]);
            }
            Event::Attached { session, asleep } => {
                let wanted = self
                    .panes
                    .iter()
                    .find(|(_, slot)| slot.session.as_deref() == Some(session.as_str()))
                    .map(|(pane, _)| self.grid(*pane));
                if let Some(attached) = self.attached.get_mut(&session) {
                    attached.asleep = asleep;
                    attached.exited = false;
                    if let Some(grid) = wanted {
                        attached.screen.resize(grid);
                    }
                }
                // `--type` waits for the session's attach, so its shell is listening.
                if self.scripted.as_deref() == Some(session.as_str())
                    && let Some(typed) = self.script.typed.take()
                {
                    self.scripted = None;
                    let bytes = typed.replace('\n', "\r").into_bytes();
                    self.send(|l| l.input(&session, &bytes));
                }
            }
            Event::Exited { session } => {
                if let Some(attached) = self.attached.get_mut(&session) {
                    attached.exited = true;
                }
            }
            Event::Done { id, ok, message } if self.pending.contains_key(&id) => {
                if let Some(pending) = self.pending.remove(&id) {
                    self.answered(pending, ok, message);
                }
            }
            Event::Done { ok: false, message, .. } => {
                self.set_notice(format!("hangard: {message}"))
            }
            Event::Ui(request) => return self.ui_request(request),
            // Another client saved settings: shown now, before the next reading of the disk.
            Event::ConfigChanged(value) => {
                if let Ok(config) = serde_json::from_value::<hangar_core::config::Config>(value) {
                    self.config = Some(config);
                    self.apply_config();
                    self.reorder(false);
                }
            }
            Event::ConfigProblem(problem) => {
                if let Some(said) = &problem {
                    self.set_notice(said.clone());
                }
                self.config_problem = problem;
            }
            Event::Runs { report, .. } => self.runs = Some(report),
            Event::Bell { session } => return self.bell(session),
            // A program's OSC 52 copy, as Claude Code's /copy writes it: taken only from the
            // session that has the keyboard, so a session in the background cannot fill it.
            Event::Copy { session, text } if self.copies_from(&session) => {
                return iced::clipboard::write(text);
            }
            _ => {}
        }
        Task::none()
    }

    /// `--open`, `--view`: what a scripted run does once the session list arrived.
    fn run_script(&mut self) -> Task<Message> {
        if self.snapshot.sessions.is_empty() {
            return Task::none();
        }
        if let Some(n) = self.script.open.take() {
            let ids = cards::ids(&self.sidebar_model());
            if let Some(id) = ids.get(n.saturating_sub(1)).cloned() {
                self.scripted = Some(id.clone());
                self.show(id);
            }
        }
        if let Some(id) = self.script.open_session.take()
            && self.snapshot.sessions.iter().any(|s| s.id == id)
        {
            self.scripted = Some(id.clone());
            self.show(id);
        }
        let Some(view) = self.script.view.take() else { return Task::none() };
        // Several views run in turn: `--view mark:needs-you,bell`.
        let views: Vec<String> = match view.starts_with("chat:") {
            true => vec![view],
            false => view.split(',').map(String::from).collect(),
        };
        Task::batch(views.iter().map(|view| self.script_view(view)).collect::<Vec<_>>())
    }

    fn script_view(&mut self, view: &str) -> Task<Message> {
        let first = cards::ids(&self.sidebar_model()).first().cloned();
        match view {
            "picker" => return self.open_picker(),
            "worktree" => return self.open_quick_worktree(None),
            "newchat" => return self.ask(Ask::NewChat),
            "addrepo" => return self.ask(Ask::AddRepo(false)),
            "saveview" => return self.ask(Ask::SaveView),
            "rename" => {
                if let Some(id) = first {
                    return self.ask(Ask::Rename(id));
                }
            }
            "icon" => {
                if let Some(card) = first.and_then(|id| self.card(&id))
                    && let Some(repo) = card.repo
                {
                    return self.ask(Ask::Icon(repo, card.project));
                }
            }
            "delete" => {
                if let Some(id) = self.focused().map(String::from).or(first) {
                    return self.delete_ask(id);
                }
            }
            "close" => self.closing = first,
            "closetabs" => {
                let tabs = self.tabs(self.focused());
                self.close_tabs(tabs);
            }
            "tabmenu" => {
                if let Some(id) = self.focused().map(String::from) {
                    self.menu = Some(CardMenu::on_tab(id, Point::new(560.0, 70.0)));
                }
            }
            "bell" => self.bell_open = true,
            "panel" => return self.toggle_panel(),
            "lid" => return self.toggle_lid(),
            "hide" => self.sidebar = false,
            "f8" => match self.dictation_target() {
                Some(target) => return self.dictate_start(target, true),
                None => eprintln!("hangar-next: --view f8 needs a session on screen"),
            },
            mark if mark.starts_with("mark:") => {
                let state = State::from_slug(&mark["mark:".len()..]);
                if let (Some(id), Some(state)) = (first, state) {
                    self.mark_state(id, state);
                }
            }
            "chats" => {
                self.overlay = Overlay::Palette { needle: "chats".into(), at: 0, actions: None }
            }
            "options" => self.options = true,
            "palette" => {
                self.overlay = Overlay::Palette { needle: String::new(), at: 0, actions: None }
            }
            "bandeja" => self.overlay = Overlay::Bandeja { at: 0, reply: String::new() },
            "away" => self.overlay = Overlay::Away { at: 0 },
            "runs" => self.overlay = Overlay::Runs { at: 0 },
            "phone" => return self.phone_open(),
            "settings" => return self.open_settings(None),
            "context" => self.context_open = true,
            // The first artifact of the opened card, formatted or as its source.
            "artifact" | "artifact-code" => return self.script_artifact(view == "artifact-code"),
            "quiet" => self.quiet_picker = true,
            // Through the daemon, as the keys do, so a later run shows they were kept.
            "quiet-on" => {
                let until = now_ms() + 42 * 60_000;
                let _ = self.handle_message(Message::QuietSet(true, Some(until)));
            }
            "snooze" => {
                self.overlay = Overlay::Bandeja { at: 0, reply: String::new() };
                let _ = self.bandeja_key('s');
                self.overlay = Overlay::None;
            }
            "list" => self.list = Some(ListMode { at: 0, g: false }),
            "menu" => {
                if let Some(id) = cards::ids(&self.sidebar_model()).first().cloned() {
                    self.menu = Some(CardMenu::on_card(id, Point::new(140.0, 220.0)));
                }
            }
            "hover" => {
                let ids = cards::ids(&self.sidebar_model());
                let focused = self.focused().map(String::from);
                let live = ids.iter().find(|id| {
                    Some(id.as_str()) != focused.as_deref()
                        && self.session(id).is_some_and(|s| !s.asleep)
                });
                let other = ids.iter().find(|id| Some(id.as_str()) != focused.as_deref());
                if let Some(id) = live.or(other).cloned() {
                    self.peek = Some(Peek {
                        id,
                        y: 220.0,
                        open: true,
                        reply: String::new(),
                        sent: false,
                        keys: false,
                    });
                }
            }
            chat if chat == "chat" || chat.starts_with("chat:") => {
                if !self.focused().is_some_and(|id| self.chat_on(id)) {
                    let _ = self.toggle_chat();
                }
                self.chat_script = chat.strip_prefix("chat:").map(String::from);
            }
            code if code == "code" || code.starts_with("code:") => self.code_script(code),
            other => eprintln!("hangar-next: --view {other:?} is not a view"),
        }
        Task::none()
    }

    fn menu_do(&mut self, item: MenuItem) -> Task<Message> {
        let Some(CardMenu { id, .. }) = self.menu.take() else { return Task::none() };
        let Some(card) = self.card(&id) else { return Task::none() };
        match item {
            MenuItem::OpenIn(index) => {
                let programs =
                    hangar_core::platform::outside_programs(hangar_core::platform::Os::CURRENT);
                if let Some((_, program, args)) = programs.get(index)
                    && terminal::may_start_programs()
                {
                    let started = hangar_core::platform::command(program)
                        .args(*args)
                        .arg(&card.folder)
                        .spawn();
                    if let Err(e) = started {
                        self.set_notice(format!("No pude abrir {program}: {e}"));
                    }
                }
            }
            MenuItem::CopyPath => return iced::clipboard::write(card.folder.display().to_string()),
            MenuItem::CopyBranch => return iced::clipboard::write(card.branch_name),
            MenuItem::Update => {
                let folder = card.folder.clone();
                return background(move || {
                    let said = match hangar_core::git::fast_forward(&folder) {
                        Ok(said) => said,
                        Err(e) => format!("No se pudo actualizar: {e:#}"),
                    };
                    Message::Notice(Some(said))
                });
            }
        }
        Task::none()
    }

    fn start_rename(&mut self, id: String) -> Task<Message> {
        self.ask(Ask::Rename(id))
    }

    /// Opens the prompt box, filled with what is there now and selected.
    fn ask(&mut self, ask: Ask) -> Task<Message> {
        let text = match &ask {
            Ask::Rename(id) => self.session(id).map(|s| s.name.clone()).unwrap_or_default(),
            Ask::SaveView
            | Ask::NewChat
            | Ask::AddRepo(_)
            | Ask::NewBranch(_)
            | Ask::OtherAccount(_) => String::new(),
            Ask::Badge => self.kept.badge.map(String::from).unwrap_or_default(),
            Ask::Icon(repo, _) => self.local.settings.icons.get(repo).cloned().unwrap_or_default(),
        };
        let offered = match &ask {
            Ask::NewChat => {
                // No folders to read, so the task is empty.
                let none = self.offer_accounts(Vec::new());
                // A free chat's folder says nothing of its account, so personal is chosen.
                self.account = (!self.accounts.is_empty()).then_some(0);
                none
            }
            Ask::NewBranch(repo) => self.offer_accounts(vec![repo.clone()]),
            Ask::OtherAccount(id) => {
                let folder = self.session(id).map(|s| s.folder.clone());
                self.offer_accounts(folder.into_iter().collect())
            }
            _ => Task::none(),
        };
        let lonely = matches!(ask, Ask::OtherAccount(_)) && self.accounts.is_empty();
        self.overlay = Overlay::Prompt { ask, text };
        self.prompt_note = lonely.then(|| ONE_ACCOUNT.to_string());
        self.menu = None;
        self.options = false;
        let field = iced::widget::Id::new("prompt");
        let focus = iced::widget::operation::focus(field.clone())
            .chain(iced::widget::operation::select_all(field));
        Task::batch([focus, offered])
    }

    fn answer_prompt(&mut self, ask: Ask, text: &str) -> Task<Message> {
        match ask {
            Ask::NewChat if text.is_empty() => {}
            Ask::NewChat => {
                let account = self.chosen_profile();
                if let Some(link) = self.daemon() {
                    let id = link.new_chat(text, account.as_deref());
                    self.pending.insert(id, Pending::Chat);
                }
            }
            Ask::AddRepo(back) => return self.add_repo(text, back),
            Ask::NewBranch(_) if text.is_empty() => {}
            Ask::NewBranch(repo) => {
                // The quick dialog shows what git answered, so the prompt goes through it.
                self.overlay = Overlay::Worktree(QuickWorktree {
                    chosen: Some(repo.clone()),
                    name: text.to_string(),
                    busy: true,
                    error: Some("Creando…".into()),
                    ..QuickWorktree::default()
                });
                let account = self.chosen_profile();
                return self.request_worktree(repo, text.to_string(), account);
            }
            Ask::OtherAccount(id) => {
                let folder = self.session(&id).map(|s| s.folder.clone());
                let account =
                    self.lit_other(folder.as_deref()).and_then(|at| self.accounts.get(at));
                let (Some(folder), Some(account)) = (folder, account.cloned()) else {
                    // Nothing to open with: the box stays, saying why.
                    let note =
                        if self.accounts.is_empty() { ONE_ACCOUNT } else { "Elegí la cuenta" };
                    self.prompt_note = Some(note.into());
                    self.overlay =
                        Overlay::Prompt { ask: Ask::OtherAccount(id), text: text.into() };
                    return Task::none();
                };
                // A new conversation: Claude Code will not resume one of another account.
                let name = (!text.is_empty()).then(|| text.to_string());
                if let Some(link) = self.daemon() {
                    let id = link.new_session(folder, name, Some(&account), false);
                    self.pending.insert(id, Pending::Show);
                }
            }
            Ask::Rename(id) => self.send(|l| l.rename(&id, text)),
            Ask::Badge => return self.set_badge(text),
            Ask::SaveView if text.is_empty() => {}
            Ask::SaveView => {
                let record = self.record(text);
                self.save(|c| match c.views.iter_mut().find(|v| v.name == record.name) {
                    Some(view) => *view = record,
                    None => c.views.push(record),
                });
            }
            // An empty icon goes back to the project's own; any icon drops a chosen logo,
            // so the last choice is the one shown.
            Ask::Icon(repo, _) => {
                let mut unused = None;
                self.save(|c| unused = c.apply_icon(&repo, text, None));
                if let Some(unused) = unused {
                    hangar_core::logo::remove(&hangar_core::logo::dir(), &unused);
                }
            }
        }
        Task::none()
    }

    /// Changes the window's settings and saves them through the daemon, the only writer of
    /// `config.json`. The change shows at once; the daemon's next reading confirms it.
    fn save(&mut self, change: impl FnOnce(&mut hangar_core::config::Config)) {
        let Some(config) = &mut self.config else {
            return self.set_notice("Todavía no leí la config: no hay qué guardar");
        };
        change(config);
        self.local.settings.views = config.views.clone();
        self.local.settings.pinned = config.pinned.clone();
        self.local.settings.icons = config.icons.clone();
        self.local.settings.repos = config.repos.clone();
        let config = config.clone();
        self.send(|l| l.save_config(&config));
    }

    /// Lays each session's saved record over what the disk said, since the daemon's is newer.
    fn merge_records(&mut self) {
        for (id, record) in &self.records {
            let extra = self.local.sessions.entry(id.clone()).or_default();
            extra.unread = record.unread;
            extra.links =
                record.links.attached.iter().chain(&record.links.found).cloned().collect();
        }
    }

    fn mouse(&mut self, surface: Surface, mouse: Mouse) -> Task<Message> {
        // Only a button moves the keyboard; the wheel scrolls where the pointer is.
        let pressed = match mouse {
            Mouse::Select { .. } | Mouse::Middle | Mouse::ContextAt { .. } => true,
            #[cfg(test)]
            Mouse::Context => true,
            _ => false,
        };
        if pressed {
            self.keymap.cancel();
            self.guide = false;
        }
        let id = match surface {
            Surface::Pane(pane) => {
                if let Mouse::Resized(size) = mouse {
                    self.grids.insert(pane, size);
                } else if pressed && self.focus != pane {
                    self.focus = pane;
                    self.redraw_cursors();
                }
                self.panes.get(pane).and_then(|s| s.session.clone())
            }
            // A preview borrows the grid at the size its pane gave it, and never resizes it.
            Surface::Preview if matches!(mouse, Mouse::Resized(_)) => return Task::none(),
            Surface::Preview => {
                // Clicking the live preview gives it the keyboard.
                if pressed && let Some(peek) = self.peek.as_mut() {
                    peek.keys = true;
                }
                self.preview.clone()
            }
        };
        let Some(id) = id else { return Task::none() };
        let up = self.up();
        if let Mouse::Wheel(wheel) = mouse {
            let Some(attached) = self.attached.get_mut(&id) else { return Task::none() };
            let mode = attached.screen.mode();
            match attached.scroller.scroll(wheel, mode) {
                crate::scroll::Scrolled::View(rows) => attached.screen.scroll(rows),
                crate::scroll::Scrolled::Send(bytes) if up => self.send(|l| l.input(&id, &bytes)),
                _ => {}
            }
            self.refresh();
            return Task::none();
        }
        match mouse {
            Mouse::Hover { line, col, ctrl } => return self.hover(surface, &id, (line, col), ctrl),
            Mouse::Leave => {
                self.hover_link = None;
                self.hover_at = None;
                return Task::none();
            }
            // Ctrl+click on a link is the window's, even when the program has the mouse.
            // Ctrl+Shift+click sends a file to VS Code instead of the code view.
            Mouse::Select { line, col, ctrl: true, shift, .. } => {
                if let Some(task) = self.open_link_at(&id, line, col, shift) {
                    return task;
                }
            }
            Mouse::ContextAt { line, col } => {
                self.term_menu_link = self.link_at(&id, line, col).0.map(|(target, _)| target);
                self.term.menu_output =
                    self.attached.get(&id).and_then(|a| a.screen.output_at(line));
                self.term_menu = Some((id.clone(), cursor()));
                return Task::none();
            }
            // Past an edge too: the program draws the view, so it is not scrolled.
            Mouse::Extend { line, col, .. } | Mouse::Drag { line, col, .. }
                if self.reporting.contains(&id) =>
            {
                self.drag_report(&id, line, col);
                return Task::none();
            }
            Mouse::Select { .. } => {
                self.reported_at = None;
                // A click on the terminal takes the keyboard back from the find bar.
                if let Some(find) = self.find.as_mut() {
                    find.keys = false;
                }
            }
            // Windows has no primary selection: the window's own copy of the last one pastes.
            Mouse::Middle if cfg!(windows) => {
                let text = self.primary.clone();
                return self.update(Message::Paste(text));
            }
            _ => {}
        }
        let Some(attached) = self.attached.get(&id) else { return Task::none() };
        let mode = attached.screen.mode();
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        let report = |kind, line: usize, col: usize| {
            keys::mouse(kind, 0, Mods::default(), col, line, sgr).unwrap_or_default()
        };
        let mut task = Task::none();
        match mouse {
            Mouse::Resized(size) => attached.screen.resize(size),
            Mouse::Bar(offset) => attached.screen.scroll_to(offset),
            Mouse::Hover { .. } | Mouse::Leave | Mouse::ContextAt { .. } => {}
            // A program that asked for the mouse gets the click; Shift still selects.
            Mouse::Select { line, col, shift: false, .. }
                if mode.intersects(TermMode::MOUSE_MODE) && up =>
            {
                let bytes = report(keys::MouseKind::Press, line, col);
                self.send(|l| l.input(&id, &bytes));
                self.reporting.insert(id.clone());
            }
            Mouse::Select { line, col, right, clicks, .. } => {
                attached.screen.select_start(line, col, right, clicks)
            }
            Mouse::Extend { line, col, right } => {
                if !self.reporting.contains(&id) {
                    attached.screen.select_update(line, col, right)
                }
            }
            Mouse::Release { line, col } => {
                if self.reporting.remove(&id) {
                    let bytes = report(keys::MouseKind::Release, line, col);
                    self.send(|l| l.input(&id, &bytes));
                } else if let Some(text) = attached.screen.selection_text() {
                    // Selecting copies to the primary selection, as on Linux terminals; the
                    // window keeps it too, for systems that have none.
                    self.primary = Some(text.clone());
                    task = iced::clipboard::write_primary(text);
                }
            }
            Mouse::Middle => task = iced::clipboard::read_primary().map(Message::Paste),
            #[cfg(test)]
            Mouse::Context => {
                self.term_menu_link = None;
                self.term_menu = Some((id.clone(), cursor()));
            }
            Mouse::Drag { rows, line, col } => {
                attached.screen.scroll(rows);
                attached.screen.select_update(line, col, false);
            }
            Mouse::Wheel(_) => {}
        }
        self.refresh();
        task
    }

    /// Whether a session's clipboard writes reach the clipboard: only the one typed into.
    fn copies_from(&self, session: &str) -> bool {
        self.window_focused && self.typing_target().as_deref() == Some(session)
    }

    /// The session list's width on screen now.
    fn sidebar_shown(&self) -> f32 {
        fit_sidebar(self.sidebar_width, window_size().width)
    }

    /// The cursors draw filled only in the focused pane of a focused window. They are drawn
    /// each frame over the cached rows, so nothing has to be forgotten.
    fn redraw_cursors(&mut self) {}

    /// The pane under a point of the window, for a dropped file.
    fn pane_at(&self, at: Point) -> Option<Pane> {
        let left = if self.panel.is_some() {
            return None;
        } else if self.sidebar {
            self.tokens.size("activitybar", 44.0) + self.sidebar_shown() + 1.0
        } else {
            self.tokens.size("activitybar", 44.0)
        };
        let window = window_size();
        let top = 37.0;
        let area = iced::Size::new(window.width - left, window.height - top - 25.0);
        let regions = self.panes.layout().pane_regions(4.0, 0.0, area);
        let inside = Point::new(at.x - left, at.y - top);
        regions.into_iter().find(|(_, r)| r.contains(inside)).map(|(pane, _)| pane)
    }

    /// Whether a find opens over the scrollback: a terminal has the keyboard and is on screen.
    fn terminal_find(&self) -> bool {
        self.terminal_keys() && !self.focused().is_some_and(|id| self.ides.on(id))
    }

    /// Whether keys go to a terminal now: a session takes typing and is not in chat mode.
    fn terminal_keys(&self) -> bool {
        self.typing_target().is_some_and(|id| !self.chat_on(&id))
    }

    /// Where typing goes: the live hover card while it is open, else the focused pane.
    fn typing_target(&self) -> Option<String> {
        if let Some(peek) = self.peek.as_ref().filter(|p| p.open && p.keys)
            && self.preview.as_deref() == Some(peek.id.as_str())
        {
            return Some(peek.id.clone());
        }
        self.focused().map(String::from)
    }

    fn key(&mut self, event: keyboard::Event) -> Task<Message> {
        // Before the terminals, which would take Alt+Left as their own. The code view keeps
        // Alt+Left and Alt+Right for its jumps, as VS Code does; Ctrl+` leaves it.
        if let Some(action) = modes::mode_key(&event)
            && !(self.code_on_focused() && matches!(action, Action::ModeBack | Action::ModeForward))
        {
            return self.run(action);
        }
        let escape = matches!(
            &event,
            keyboard::Event::KeyPressed { key: keyboard::Key::Named(Named::Escape), .. }
        );
        // Esc leaves the focus mode in the code view; a terminal and the conversation keep it
        // for the agent, which Esc interrupts.
        if escape && self.focus_mode && self.code_on_focused() {
            self.toggle_focus_mode();
            return Task::none();
        }
        if let Some(task) = self.code_key(&event) {
            return task;
        }
        // In a spoken conversation F8 is push to talk: it cuts what Hangar says and listens
        // until the key goes up.
        if let Some(id) =
            self.focused().map(String::from).filter(|id| self.speech.conversing.contains_key(id))
        {
            match &event {
                keyboard::Event::KeyPressed {
                    key: keyboard::Key::Named(Named::F8),
                    repeat,
                    ..
                } => {
                    if *repeat {
                        return Task::none();
                    }
                    self.speech.stop();
                    return self.start_listening(&id, true);
                }
                keyboard::Event::KeyReleased { key: keyboard::Key::Named(Named::F8), .. } => {
                    self.speech.release(&id);
                    return Task::none();
                }
                _ => {}
            }
        }
        if let Some(task) = self.term_space_key(&event) {
            return task;
        }
        let held = self.dictation.as_ref().is_some_and(|d| d.held);
        let (key, modified_key, modifiers, text) = match event {
            keyboard::Event::KeyReleased { key: keyboard::Key::Named(Named::F8), .. } if held => {
                return self.dictate_stop(false);
            }
            keyboard::Event::KeyReleased { key: keyboard::Key::Named(Named::Space), .. } => {
                return match self.voice_held() {
                    Some(id) => self.chat_message(ChatMsg::VoiceUp(id)),
                    None => Task::none(),
                };
            }
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(Named::F8), repeat, ..
            } => {
                return match (repeat, self.dictation.is_some()) {
                    (false, false) => {
                        let target = self.dictation_target();
                        match target {
                            Some(target) => self.dictate_start(target, true),
                            None => {
                                self.set_notice("Abrí una sesión para dictarle");
                                Task::none()
                            }
                        }
                    }
                    _ => Task::none(),
                };
            }
            keyboard::Event::KeyPressed { key: keyboard::Key::Named(Named::Escape), .. }
                if held =>
            {
                return self.dictate_stop(true);
            }
            keyboard::Event::KeyPressed { key, modified_key, modifiers, text, .. } => {
                (key, modified_key, modifiers, text)
            }
            _ => return Task::none(),
        };
        let mods =
            Mods { shift: modifiers.shift(), alt: modifiers.alt(), ctrl: modifiers.control() };
        let stroke = stroke(&key, &modified_key, mods);
        let backspace = matches!(key, keyboard::Key::Named(Named::Backspace));
        if let Some(task) = self.find_key(stroke, text.as_deref(), backspace) {
            return task;
        }
        if self.menu.is_some()
            && let Some(task) = self.menu_key(stroke)
        {
            return task;
        }
        if let Some(task) = self.options_key(stroke) {
            return task;
        }
        if matches!(self.overlay, Overlay::None)
            && !self.options
            && let Some(task) = self.present_key(stroke)
        {
            return task;
        }
        if let Some(task) = self.term_key(stroke, text.as_deref()) {
            return task;
        }
        if let Some(task) = self.overlay_key(stroke) {
            return task;
        }
        // Alt+1 to Alt+9 open a card unless a terminal has the keyboard: there they are
        // readline's and Claude Code's.
        if let Some(n) = keymap::card_key(stroke)
            && self.keymap.pending().is_none()
            && !self.terminal_keys()
        {
            return self.run(Action::OpenCard(n));
        }
        if self.keymap.pending().is_none()
            && let Some(task) = self.chat_key(stroke)
        {
            return task;
        }
        if self.keymap.pending().is_none()
            && self.code_on_focused()
            && keymap::code_view_keeps(stroke)
        {
            return Task::none();
        }
        let was_waiting = self.keymap.pending().is_some();
        match self.keymap.press(stroke) {
            // In chat mode a stray key belongs in the box, never in the terminal behind it.
            Outcome::Pass if self.typing_target().is_some_and(|id| self.chat_on(&id)) => {
                let Some(id) = self.typing_target() else { return Task::none() };
                let typed = text.filter(|t| !t.chars().any(char::is_control) && !mods.ctrl);
                if let (Some(typed), Some(chat)) = (typed, self.chats.get_mut(&id)) {
                    for c in typed.chars() {
                        let edit = iced::widget::text_editor::Edit::Insert(c);
                        chat.draft.perform(iced::widget::text_editor::Action::Edit(edit));
                    }
                }
                iced::widget::operation::focus(chat::box_id(&id))
            }
            // The code view's keys go to its widgets; a stray one never types in the terminal.
            Outcome::Pass if self.code_on_focused() => Task::none(),
            Outcome::Pass => self.type_key(key, mods, text.map(|t| t.to_string())),
            Outcome::Run(action) => {
                self.guide = false;
                self.run(action)
            }
            Outcome::Cancel => {
                self.guide = false;
                Task::none()
            }
            Outcome::Wait if was_waiting => Task::none(),
            Outcome::Wait => {
                self.chord += 1;
                Task::batch([
                    later(GUIDE_DELAY, Message::Guide(self.chord)),
                    later(LEADER_TIMEOUT, Message::LeaderTimeout(self.chord)),
                ])
            }
        }
    }

    /// The keys an open overlay, the card menu, the hover card or the session list take first.
    /// `None` lets the key go on to the keymap and the terminal.
    fn overlay_key(&mut self, stroke: Stroke) -> Option<Task<Message>> {
        if self.keymap.pending().is_some() {
            return None;
        }
        let escape = stroke.key == KeyName::Escape;
        // Only while its tab is in front: behind a terminal, Esc is the agent's.
        if escape && self.artifacts.shown && matches!(self.overlay, Overlay::None) {
            self.artifacts.viewer = None;
            self.artifacts.shown = false;
            return Some(Task::none());
        }
        if escape
            && (self.menu.is_some() || self.options || self.bell_open || self.header_menu.is_some())
        {
            self.header_menu = None;
            self.menu = None;
            self.options = false;
            self.options_at = None;
            self.bell_open = false;
            return Some(Task::none());
        }
        if self.quiet_picker {
            let task = match stroke.key {
                KeyName::Char(c) if !stroke.ctrl && !stroke.alt => {
                    match crate::context::quiet_until(c, now_ms()) {
                        Some(until) => self.update(Message::QuietSet(true, until)),
                        None if c == 'x' => self.update(Message::QuietSet(false, None)),
                        None => Task::none(),
                    }
                }
                _ => {
                    self.quiet_picker = false;
                    Task::none()
                }
            };
            return Some(task);
        }
        match self.overlay {
            Overlay::None => {}
            Overlay::Prompt { .. } => {
                if escape {
                    self.overlay = Overlay::None;
                }
                return Some(Task::none());
            }
            Overlay::Palette { .. } => return Some(self.palette_key(stroke)),
            Overlay::Projects { .. } => return Some(self.projects_key(stroke)),
            Overlay::Bandeja { .. } => {
                if escape {
                    self.overlay = Overlay::None;
                    return Some(Task::none());
                }
                return Some(match stroke.key {
                    KeyName::Char(c) if !stroke.ctrl && !stroke.alt => self.bandeja_key(c),
                    _ => Task::none(),
                });
            }
            Overlay::Away { .. } => return Some(self.away_key(stroke)),
            Overlay::Runs { .. } => return Some(self.runs_key(stroke)),
            Overlay::Phone => {
                if escape {
                    self.overlay = Overlay::None;
                }
                return Some(Task::none());
            }
            Overlay::Settings(_) => return Some(self.settings_key(stroke)),
            Overlay::Picker { .. }
            | Overlay::Worktree(_)
            | Overlay::Confirm(_)
            | Overlay::OpenWith(_) => {
                if escape {
                    self.overlay = Overlay::None;
                }
                return Some(Task::none());
            }
            // A box that only says something also closes on Enter.
            Overlay::Warn(_) => {
                if escape || stroke.key == KeyName::Enter {
                    self.overlay = Overlay::None;
                }
                return Some(Task::none());
            }
        }
        if escape && let Some(peek) = self.peek.as_ref().filter(|p| p.open) {
            // Esc closes the card; it reaches the agent on screen unless the live preview
            // had the keyboard.
            let swallowed = peek.keys;
            self.close_peek();
            if swallowed {
                return Some(Task::none());
            }
        }
        let mode = self.list.take()?;
        Some(self.list_key(mode, stroke))
    }

    fn palette_key(&mut self, stroke: Stroke) -> Task<Message> {
        let Overlay::Palette { at, actions, .. } = &mut self.overlay else { return Task::none() };
        let up = stroke.key == KeyName::Up || (stroke.ctrl && stroke.key == KeyName::Char('k'));
        let down = stroke.key == KeyName::Down || (stroke.ctrl && stroke.key == KeyName::Char('j'));
        if stroke.key == KeyName::Escape {
            if actions.is_some() {
                *actions = None;
            } else {
                self.overlay = Overlay::None;
            }
        } else if stroke.key == KeyName::Tab {
            *actions = match actions {
                Some(_) => None,
                None => Some(0),
            };
        } else if up || down {
            let count = if actions.is_some() { 8 } else { quick::LIMIT };
            let cursor = actions.as_mut().unwrap_or(at);
            *cursor = if up { cursor.saturating_sub(1) } else { (*cursor + 1).min(count - 1) };
        }
        // Whatever else the box did not take stays out of the terminals.
        Task::none()
    }

    /// The rows of "Filtrar por proyecto" for what was typed: "Todos los proyectos" (`None`)
    /// while the box is empty, then the projects whose name holds the text.
    fn project_picks(&self, needle: &str) -> Vec<Option<cards::ProjectChoice>> {
        let settings = &self.local.settings;
        let found = cards::project_list(&settings.repos, &settings.chats_dir, needle, &[]);
        let all = needle.trim().is_empty().then_some(None);
        all.into_iter().chain(found.into_iter().map(Some)).collect()
    }

    fn projects_key(&mut self, stroke: Stroke) -> Task<Message> {
        let Overlay::Projects { needle, at } = &self.overlay else { return Task::none() };
        let (last, at) = (self.project_picks(needle).len().saturating_sub(1), *at);
        let up = stroke.key == KeyName::Up || (stroke.ctrl && stroke.key == KeyName::Char('k'));
        let down = stroke.key == KeyName::Down || (stroke.ctrl && stroke.key == KeyName::Char('j'));
        match stroke.key {
            KeyName::Escape => self.overlay = Overlay::None,
            KeyName::Tab => return self.projects_pick(at, false),
            KeyName::Enter => return self.projects_pick(at, true),
            _ if up || down => {
                let to = if up { at.saturating_sub(1) } else { (at + 1).min(last) };
                if let Overlay::Projects { at, .. } = &mut self.overlay {
                    *at = to;
                }
                return overlays::project_row_in_sight(to);
            }
            _ => {}
        }
        // Whatever else the box did not take stays out of the terminals.
        Task::none()
    }

    /// Applies a row of "Filtrar por proyecto". `only` shows that project alone and closes the
    /// box; otherwise the project joins or leaves the ones shown and the box stays. Nothing
    /// but the project filter changes.
    fn projects_pick(&mut self, index: usize, only: bool) -> Task<Message> {
        let Overlay::Projects { needle, at } = &mut self.overlay else { return Task::none() };
        *at = index;
        let needle = needle.clone();
        let Some(pick) = self.project_picks(&needle).into_iter().nth(index) else {
            return Task::none();
        };
        match (pick, only) {
            (None, _) => {
                self.overlay = Overlay::None;
                self.filter(FilterChange::AllProjects);
            }
            (Some(choice), true) => {
                self.overlay = Overlay::None;
                self.filter(FilterChange::OnlyProject(choice.path));
            }
            (Some(choice), false) => self.filter(FilterChange::ToggleProject(choice.path)),
        }
        Task::none()
    }

    fn away_key(&mut self, stroke: Stroke) -> Task<Message> {
        let rows = self.away_rows();
        let Overlay::Away { at } = &mut self.overlay else { return Task::none() };
        let plain = |c: char| stroke.key == KeyName::Char(c) && !stroke.ctrl && !stroke.alt;
        if stroke.key == KeyName::Escape {
            self.overlay = Overlay::None;
        } else if plain('j') || stroke.key == KeyName::Down {
            *at = (*at + 1).min(rows.len().saturating_sub(1));
        } else if plain('k') || stroke.key == KeyName::Up {
            *at = at.saturating_sub(1);
        } else if plain('a') {
            self.mark_away_seen();
            self.overlay = Overlay::None;
        } else if stroke.key == KeyName::Enter
            && let Some(id) = rows.get(*at).cloned().filter(|id| self.session(id).is_some())
        {
            self.overlay = Overlay::None;
            self.show(id);
        }
        Task::none()
    }

    /// `docs/client-improvements.md` item 5: the sidebar driven by `j` `k`, `gg` `G`, `Enter`,
    /// `/`, `p`, `r`, `x`, `.` and `Esc`.
    fn list_key(&mut self, mut mode: ListMode, stroke: Stroke) -> Task<Message> {
        let plain = |c: char| stroke.key == KeyName::Char(c) && !stroke.ctrl && !stroke.alt;
        let ids = cards::ids(&self.sidebar_model());
        let last = ids.len().saturating_sub(1);
        let was_g = std::mem::take(&mut mode.g);
        let current = ids.get(mode.at.min(last)).cloned();
        let mut keep = true;
        let mut task = Task::none();
        match stroke.key {
            KeyName::Escape => keep = false,
            KeyName::Down => mode.at = (mode.at + 1).min(last),
            KeyName::Up => mode.at = mode.at.saturating_sub(1),
            KeyName::Tab if stroke.shift => mode.at = mode.at.saturating_sub(1),
            KeyName::Tab => mode.at = (mode.at + 1).min(last),
            // The card's menu, from the keyboard: Shift+F10 or m, as the context menu key.
            KeyName::F(10) if stroke.shift => {
                keep = false;
                self.menu = current.map(|id| CardMenu::on_card(id, Point::new(60.0, 160.0)));
                self.menu_at = Some(0);
            }
            _ if plain('m') => {
                keep = false;
                self.menu = current.map(|id| CardMenu::on_card(id, Point::new(60.0, 160.0)));
                self.menu_at = Some(0);
            }
            KeyName::Enter => {
                keep = false;
                if let Some(id) = current {
                    self.show(id);
                }
            }
            KeyName::Char('g') if stroke.shift && !stroke.ctrl => mode.at = last,
            _ if plain('j') => mode.at = (mode.at + 1).min(last),
            _ if plain('k') => mode.at = mode.at.saturating_sub(1),
            _ if plain('g') => {
                if was_g {
                    mode.at = 0;
                } else {
                    mode.g = true;
                }
            }
            _ if plain('/') => {
                keep = false;
                task = self.run(Action::Palette);
            }
            _ if plain('p') => {
                if let Some(id) = current {
                    let paused = self.session(&id).is_some_and(|s| s.state == "paused");
                    self.send(|l| l.pause(&id, !paused));
                }
            }
            _ if plain('r') => {
                if let Some(id) = current {
                    keep = false;
                    task = self.start_rename(id);
                }
            }
            _ if plain('x') => {
                if let Some(id) = current {
                    task = self.handle_message(Message::CloseAsk(id));
                }
            }
            _ if plain('.') => {
                if let Some(id) = current {
                    let at = Point::new(140.0, 120.0 + 60.0 * mode.at as f32);
                    self.menu = Some(CardMenu::on_card(id, at));
                }
            }
            _ if plain('u') => {
                if let Some(card) = current.and_then(|id| self.card(&id)) {
                    self.send(|l| l.mark(&card.id, !card.unread));
                }
            }
            // The hover card from the keyboard: `h` opens it, 1-9 open its links.
            _ if plain('h') => {
                if let Some(id) = current {
                    self.peek_by_key(id, mode.at);
                }
            }
            KeyName::Char(c @ '1'..='9')
                if !stroke.ctrl && !stroke.alt && self.peek.as_ref().is_some_and(|p| p.open) =>
            {
                task = self.peek_chip(c as usize - '1' as usize);
            }
            _ if keymap::card_key(stroke).is_some() => {
                keep = false;
                if let Some(n) = keymap::card_key(stroke) {
                    task = self.run(Action::OpenCard(n));
                }
            }
            // A chord with Ctrl or Alt still reaches the keymap, so the leader works here.
            _ if stroke.ctrl || stroke.alt => {
                self.list = Some(mode);
                let was_waiting = self.keymap.pending().is_some();
                return match self.keymap.press(stroke) {
                    Outcome::Run(action) => self.run(action),
                    Outcome::Wait if !was_waiting => {
                        self.chord += 1;
                        later(GUIDE_DELAY, Message::Guide(self.chord))
                    }
                    _ => Task::none(),
                };
            }
            _ => {}
        }
        if keep {
            self.list = Some(mode);
        }
        task
    }

    fn bandeja_queue(&self) -> Vec<String> {
        let candidates = cards::candidates(&self.snapshot.sessions, &self.local);
        let now = now_ms();
        let snoozed = inbox::snoozes(&self.details, &self.snapshot.sessions, now);
        inbox::queue(&candidates, &snoozed, now)
    }

    fn bandeja_send(&mut self) {
        let Overlay::Bandeja { at, reply } = &mut self.overlay else { return };
        let text = std::mem::take(reply);
        let at = *at;
        let Some(id) = self.bandeja_queue().get(at).cloned() else { return };
        if text.trim().is_empty() {
            self.send(|l| l.input(&id, b"\r"));
        } else {
            self.reply(&id, &text);
        }
        self.bandeja_next(at);
    }

    /// Moves on after answering: the answered session leaves the queue when its state changes,
    /// so the next one is at the same place or the one after.
    fn bandeja_next(&mut self, at: usize) {
        let total = self.bandeja_queue().len();
        if let Overlay::Bandeja { at: cursor, .. } = &mut self.overlay {
            *cursor = (at + 1).min(total.saturating_sub(1));
        }
    }

    fn bandeja_key(&mut self, key: char) -> Task<Message> {
        let queue = self.bandeja_queue();
        let Overlay::Bandeja { at, .. } = &mut self.overlay else { return Task::none() };
        let at_now = (*at).min(queue.len().saturating_sub(1));
        let Some(id) = queue.get(at_now).cloned() else { return Task::none() };
        match key {
            'j' => *at = (at_now + 1).min(queue.len().saturating_sub(1)),
            'k' => *at = at_now.saturating_sub(1),
            '1'..='9' => {
                let digit = key.to_string();
                self.send(|l| l.input(&id, digit.as_bytes()));
                self.bandeja_next(at_now);
            }
            'o' => {
                self.overlay = Overlay::None;
                self.show(id);
            }
            's' => {
                let until = now_ms() + inbox::SNOOZE_MS;
                self.send(|l| l.snooze(&id, until));
                // It leaves the queue now; the daemon's next list confirms it.
                let detail = self.details.entry(id.clone()).or_default();
                detail.session = id;
                detail.snoozed_until = Some(until);
            }
            'e' => self.send(|l| l.mark(&id, false)),
            _ => {}
        }
        Task::none()
    }

    /// The session ids of "Mientras no estabas", in the order its rows are drawn.
    fn away_rows(&self) -> Vec<String> {
        let working: Vec<String> = self
            .snapshot
            .sessions
            .iter()
            .filter(|s| s.state == "working")
            .map(|s| s.id.clone())
            .collect();
        inbox::panel(&self.away_changes(), &working)
            .into_iter()
            .flat_map(|(_, rows)| rows.into_iter().map(|c| c.session))
            .collect()
    }

    fn palette_items(&self) -> Vec<hangar_core::palette::Item> {
        let cards: Vec<Card> = self
            .snapshot
            .sessions
            .iter()
            .map(|s| {
                let mut card = cards::card(s, &self.local, None);
                // Link titles, so Ctrl+K names a link and finds an artifact by its title.
                if let Some(detail) = self.details.get(&s.id) {
                    cards::apply_detail(&mut card, detail, now_ms());
                }
                card
            })
            .collect();
        let views: Vec<String> = self.local.settings.views.iter().map(|v| v.name.clone()).collect();
        let worktrees: Vec<(String, String, String)> = self
            .slow
            .worktrees
            .iter()
            .map(|(p, b, path)| (p.clone(), b.clone(), path.display().to_string()))
            .collect();
        let mut ordered = self.recent.clone();
        ordered.extend(cards::ids(&self.sidebar_model()));
        let open: Vec<PathBuf> = self.snapshot.sessions.iter().map(|s| s.folder.clone()).collect();
        let chats = crate::dialogs::closed_chats(&self.slow.chats, &open);
        quick::items(&cards, &ordered, &views, &worktrees, &chats)
    }

    fn palette_results(&self, needle: &str) -> std::rc::Rc<Vec<PaletteResult>> {
        if let Some((kept, results)) = self.models.palette.borrow().as_ref()
            && kept == needle
        {
            return results.clone();
        }
        let results = std::rc::Rc::new(self.palette_search(needle));
        self.models.built.set(self.models.built.get() + 1);
        *self.models.palette.borrow_mut() = Some((needle.to_string(), results.clone()));
        results
    }

    fn palette_search(&self, needle: &str) -> Vec<PaletteResult> {
        let titles: Vec<hangar_proto::LinkInfo> =
            self.details.values().flat_map(|d| d.links.iter().cloned()).collect();
        let mut results = quick::search(&self.palette_items(), needle, &titles);
        // A pasted pull request lists every session that holds it: say which one has it as
        // its branch's pull request or opened it, and which ones only named it, owners first.
        let owner = |item: &hangar_core::palette::Item| {
            let Some(Pick::Session(id)) = quick::pick(&item.key) else { return None };
            let card = self.card(&id)?;
            let matches = |url: &str| hangar_core::session_links::matches(url, needle);
            // The card shows an opened pull request as its own too, so ask that first.
            if card.link_info.iter().any(|i| i.created && matches(&i.url)) {
                return Some("abierto aquí");
            }
            card.pr.as_ref().is_some_and(|pr| matches(&pr.url)).then_some("PR de su rama")
        };
        let owns = |item: &hangar_core::palette::Item| owner(item).is_some();
        for (item, link) in &mut results {
            if let Some(label) = link.as_mut() {
                let said = owner(item).unwrap_or("nombrado en su conversación");
                *label = format!("{said}: {label}");
            }
        }
        results.sort_by_key(|(item, link)| link.is_some() && !owns(item));
        results
    }

    fn palette_run(&mut self) -> Task<Message> {
        let Overlay::Palette { needle, at, actions } = &self.overlay else { return Task::none() };
        let (needle, at, actions) = (needle.clone(), *at, *actions);
        let Some((item, _)) = self.palette_results(&needle).get(at).cloned() else {
            return Task::none();
        };
        self.overlay = Overlay::None;
        match quick::pick(&item.key) {
            Some(Pick::Session(id)) => {
                let Some(card) = self.card(&id) else { return Task::none() };
                let list = quick::session_actions(&card);
                let action =
                    actions.and_then(|i| list.get(i).copied()).unwrap_or(SessionAction::Open);
                return self.session_action(card, action);
            }
            Some(Pick::View(name)) => self.filter(FilterChange::View(name)),
            Some(Pick::Worktree(path)) | Some(Pick::Chat(path)) => {
                self.open_in(PathBuf::from(path), None)
            }
            Some(Pick::Action(Some(action))) => return self.run(action),
            Some(Pick::Action(None)) => {
                self.set_notice(format!("«{}» todavía no está en hangar-next", item.title))
            }
            Some(Pick::Artifact(session, url)) => return self.open_session_link(&session, &url),
            Some(Pick::Document(session, path)) => {
                return self.open_document(&session, std::path::Path::new(&path));
            }
            None => {}
        }
        Task::none()
    }

    fn session_action(&mut self, card: Card, action: SessionAction) -> Task<Message> {
        match action {
            SessionAction::Open => self.show(card.id),
            SessionAction::OpenInNewPane => {
                if let Some((pane, _)) =
                    self.panes.split(Axis::Vertical, self.focus, Slot::default())
                {
                    self.focus = pane;
                }
                self.show(card.id);
            }
            SessionAction::Pause => self.send(|l| l.pause(&card.id, card.state != State::Paused)),
            SessionAction::MarkUnread => self.send(|l| l.mark(&card.id, !card.unread)),
            SessionAction::Rename => return self.start_rename(card.id),
            SessionAction::OpenPr => {
                if let Some(pr) = card.pr {
                    return self.update(Message::OpenUrl(pr.url));
                }
            }
            SessionAction::CopyBranch => return iced::clipboard::write(card.branch_name),
            SessionAction::Close => self.send(|l| l.close(&card.id)),
        }
        Task::none()
    }

    fn run(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::Copy => {
                let copied = self
                    .typing_target()
                    .and_then(|id| self.attached.get(&id))
                    .and_then(|a| a.screen.selection_text());
                return copied.map_or_else(Task::none, iced::clipboard::write);
            }
            // A picture on the clipboard is saved under the state folder and handed over as a
            // file (Claude Code shows it as [Image #N]), as are files copied in the file
            // manager; anything else pastes as text.
            Action::Paste => {
                let Some(id) = self.typing_target() else { return Task::none() };
                if self.chat_on(&id) {
                    return self.chat_message(ChatMsg::Paste(id));
                }
                let state = hangar_core::config::roots(self.profile.as_deref()).state;
                return background(move || match crate::chat::attach::clipboard_picture() {
                    Some(png) => Message::PasteClip(
                        id,
                        crate::chat::attach::save_clip(&state, &png).map_err(|e| {
                            format!("no pude guardar la imagen del portapapeles: {e}")
                        }),
                    ),
                    None => match crate::chat::attach::clipboard_files() {
                        files if !files.is_empty() => Message::PasteFiles(id, files),
                        _ => Message::PasteText,
                    },
                });
            }
            Action::ToggleSidebar => self.sidebar = !self.sidebar,
            Action::ZoomIn => self.set_scale(self.scale_factor() + ZOOM_STEP),
            Action::ZoomOut => self.set_scale(self.scale_factor() - ZOOM_STEP),
            Action::ZoomReset => self.set_scale(1.0),
            Action::PreviousSession => self.step(-1),
            Action::NextSession => self.step(1),
            Action::GoNeeds => {
                if let Some((id, _, _)) = self.sidebar_model().attention.clone() {
                    self.show(id);
                }
            }
            Action::GoPr => {
                if let Some(pr) = self.focused().and_then(|id| self.card(id)).and_then(|c| c.pr) {
                    return self.update(Message::OpenUrl(pr.url));
                }
            }
            Action::GoTicket => {
                let link = self.focused().and_then(|id| self.card(id)).and_then(|card| {
                    self.open_links(&card)
                        .into_iter()
                        .find(|l| l.label != "Repositorio" && !l.label.starts_with("PR"))
                });
                if let Some(link) = link {
                    return self.update(Message::OpenUrl(link.url));
                }
            }
            Action::Palette => {
                if matches!(self.overlay, Overlay::Palette { .. }) {
                    self.overlay = Overlay::None;
                    return Task::none();
                }
                self.overlay = Overlay::Palette { needle: String::new(), at: 0, actions: None };
                return iced::widget::operation::focus(iced::widget::Id::new("palette"));
            }
            Action::NewSession => return self.open_picker(),
            Action::NewWorktree => return self.open_quick_worktree(None),
            Action::NewChat => return self.ask(Ask::NewChat),
            Action::PanelMode => return self.toggle_panel(),
            Action::Notifications => {
                self.bell_open = !self.bell_open;
                self.menu = None;
            }
            Action::FullScreen => return self.toggle_full_screen(),
            Action::LidSwitch => return self.toggle_lid(),
            Action::OpenBeside => return self.open_beside(self.focus),
            // Back from the browser view is the mode under it.
            Action::ModeBack if self.leave_browser() => {}
            Action::ModeBack => return self.go_back(),
            Action::ModeForward => {
                self.leave_browser();
                return self.go_forward();
            }
            Action::ModeTerminal | Action::ModeChat | Action::ModeCode => {
                self.leave_browser();
                let mode = match action {
                    Action::ModeChat => modes::Mode::Chat,
                    Action::ModeCode => modes::Mode::Code,
                    _ => modes::Mode::Terminal,
                };
                return self.go_mode(mode);
            }
            Action::FocusMode => self.toggle_focus_mode(),
            Action::Artifacts => return self.show_documents(),
            Action::AllPrs => return self.show_all_prs(),
            Action::WindowLetter => return self.ask(Ask::Badge),
            Action::NewWindow => match crate::instance::open_new(self.profile.as_deref()) {
                Ok(name) => self.set_notice(format!("Abriendo la ventana {name}")),
                Err(e) => self.set_notice(e),
            },
            Action::Subagents => {
                if let Some(id) = self.focused().map(String::from) {
                    // From the terminal it opens on the conversation, where the sidebar lives.
                    let shown = match self.mode_of(&id) == modes::Mode::Chat {
                        true => Task::none(),
                        false => self.go_mode(modes::Mode::Chat),
                    };
                    let toggled = self.update(Message::Chat(chat::ChatMsg::ToggleSubagents(id)));
                    return Task::batch([shown, toggled]);
                }
            }
            Action::BrowserView => {
                if let Some(id) = self.focused().map(String::from) {
                    return self.browser_message(browser_view::Msg::Toggle(id));
                }
            }
            Action::OpenInCode => {
                let folder =
                    self.focused().and_then(|id| self.session(id)).map(|s| s.folder.clone());
                let programs =
                    hangar_core::platform::outside_programs(hangar_core::platform::Os::CURRENT);
                if let (Some(folder), Some(&(_, program, args))) = (folder, programs.first()) {
                    return self.update(Message::External(program, args, folder));
                }
            }
            // Ctrl+W closes the tab on screen, asking first as the card's "×" does.
            Action::CloseTab => {
                if self.viewer_on_screen() {
                    return self.update(Message::Artifact(artifacts::Msg::Close));
                }
                if let Some(closed) = self.close_view_on_screen() {
                    return closed;
                }
                if let Some(id) = self.focused().map(String::from) {
                    return self.update(Message::CloseAsk(id));
                }
            }
            Action::Bandeja => self.overlay = Overlay::Bandeja { at: 0, reply: String::new() },
            Action::WhileAway => self.overlay = Overlay::Away { at: 0 },
            Action::Runs => self.overlay = Overlay::Runs { at: 0 },
            Action::Phone => return self.update(Message::OpenPhone),
            Action::Settings => return self.open_settings(None),
            Action::SessionList => {
                let ids = cards::ids(&self.sidebar_model());
                let at = self.focused().and_then(|f| ids.iter().position(|i| i == f)).unwrap_or(0);
                self.list = Some(ListMode { at, g: false });
                self.sidebar = true;
            }
            Action::Terminal => {
                self.overlay = Overlay::None;
                if let Some(id) = self.focused().map(String::from) {
                    self.ides.hide(&id);
                }
            }
            Action::Context => {
                self.context_open = !self.context_open;
                return self.tick();
            }
            Action::DoNotDisturb => self.quiet_picker = !self.quiet_picker,
            Action::GoServer => {
                let server = self
                    .focused()
                    .and_then(|id| self.details.get(id))
                    .and_then(|d| d.servers.first())
                    .map(|s| s.url.clone());
                match server {
                    Some(url) => return self.update(Message::OpenUrl(url)),
                    None => self.set_notice("Esta sesión no tiene servidores locales"),
                }
            }
            Action::Conversation => return self.toggle_chat(),
            Action::Tree
            | Action::Changes
            | Action::Commits
            | Action::Branch
            | Action::OpenFile
            | Action::SearchFiles => return self.code_action(action),
            Action::Unread => {
                if let Some(card) = self.focused().and_then(|id| self.card(id)) {
                    self.send(|l| l.mark(&card.id, !card.unread));
                }
            }
            Action::Pause => {
                if let Some(card) = self.focused().and_then(|id| self.card(id)) {
                    self.send(|l| l.pause(&card.id, card.state != State::Paused));
                }
            }
            Action::Rename => {
                if let Some(id) = self.focused().map(String::from) {
                    return self.start_rename(id);
                }
            }
            Action::CloseSession => {
                if let Some(id) = self.focused().map(String::from) {
                    return self.update(Message::CloseAsk(id));
                }
            }
            Action::ClearFilters => self.filter(FilterChange::Clear),
            Action::Filters => return self.open_options_with_keys(),
            Action::FilterProjects => {
                self.options = false;
                self.options_at = None;
                self.menu = None;
                self.overlay = Overlay::Projects { needle: String::new(), at: 0 };
                return iced::widget::operation::focus(iced::widget::Id::new(
                    overlays::PROJECT_FILTER,
                ));
            }
            Action::AttentionMode => self.filter(FilterChange::Attention),
            Action::PreviousRecent => {
                if let Some(id) = self.recent.get(1).cloned() {
                    self.show(id);
                }
            }
            Action::OpenCard(n) => {
                if let Some(id) = cards::ids(&self.sidebar_model()).get(usize::from(n) - 1).cloned()
                {
                    self.show(id);
                }
            }
            Action::NextTab | Action::PreviousTab => {
                return self.step_tab(action == Action::NextTab);
            }
            Action::ScrollPageUp | Action::ScrollPageDown => {
                if let Some(id) = self.typing_target()
                    && let Some(attached) = self.attached.get(&id)
                {
                    let page = i32::from(attached.screen.size().rows.saturating_sub(1).max(1));
                    attached.screen.scroll(if action == Action::ScrollPageUp {
                        page
                    } else {
                        -page
                    });
                    self.refresh();
                }
            }
            Action::SplitBeside | Action::SplitBelow => {
                let axis =
                    if action == Action::SplitBeside { Axis::Vertical } else { Axis::Horizontal };
                if let Some((pane, _)) = self.panes.split(axis, self.focus, Slot::default()) {
                    self.panes.restore();
                    self.focus = pane;
                }
            }
            Action::FocusLeft | Action::FocusDown | Action::FocusUp | Action::FocusRight => {
                let direction = match action {
                    Action::FocusLeft => Direction::Left,
                    Action::FocusDown => Direction::Down,
                    Action::FocusUp => Direction::Up,
                    _ => Direction::Right,
                };
                if let Some(pane) = self.panes.adjacent(self.focus, direction) {
                    return self.focus_pane(pane);
                }
            }
            Action::ClosePane => {
                // The document's tab goes with its pane rather than covering the one left.
                if self.panes.len() > 1 && self.artifacts.pane == Some(self.focus) {
                    self.close_viewer();
                }
                // The session keeps running in the daemon; only this view of it goes.
                if let Some((slot, sibling)) = self.panes.close(self.focus) {
                    self.grids.remove(&self.focus);
                    self.focus = sibling;
                    if let Some(id) = slot.session {
                        self.release(&id);
                    }
                } else if let Some(id) =
                    self.panes.get_mut(self.focus).and_then(|s| s.session.take())
                {
                    self.release(&id);
                }
            }
            Action::EqualPanes => {
                let splits: Vec<pane_grid::Split> = self.panes.layout().splits().copied().collect();
                for split in splits {
                    self.panes.resize(split, 0.5);
                }
            }
            Action::ZoomPane => match self.panes.maximized() {
                Some(_) => self.panes.restore(),
                None if self.panes.len() > 1 => self.panes.maximize(self.focus),
                None => {}
            },
            // Ctrl+Shift+F and the leader then `/`: the scrollback while a terminal has the
            // keyboard, else the files of the session, as the leader then `b` always does.
            Action::FindInTerminal if self.terminal_find() => return self.find_open(),
            Action::FindInTerminal => return self.code_action(Action::SearchFiles),
            Action::LinkPicker => return self.picker_open(),
        }
        Task::none()
    }

    /// The terminal tabs of the focused session's worktree: every session in the same folder,
    /// in the daemon's order.
    fn tabs(&self, focused: Option<&str>) -> Vec<String> {
        let Some(folder) = focused.and_then(|id| self.session(id)).map(|s| s.folder.clone()) else {
            return Vec::new();
        };
        self.snapshot.sessions.iter().filter(|s| s.folder == folder).map(|s| s.id.clone()).collect()
    }

    /// The "Abrir" buttons of a session: its tickets, its pull request, its repository.
    fn open_links(&self, card: &Card) -> Vec<hangar_core::links::Link> {
        let text = format!("{} {}", card.title, card.branch_name);
        let pr = card.pr.as_ref().map(|p| (p.number, p.url.as_str()));
        let remote = card.repo.as_ref().and_then(|r| self.slow.remotes.get(r)).map(String::as_str);
        // `links` turns a remote into its page; the remote here already is one.
        hangar_core::links::links(&text, &self.local.settings.ticket_links, pr, remote)
    }

    fn type_key(&mut self, key: keyboard::Key, mods: Mods, text: Option<String>) -> Task<Message> {
        // Keys are refused while hangard is away, so none is lost or sent twice.
        if !self.up() {
            return Task::none();
        }
        let Some(id) = self.typing_target() else { return Task::none() };
        let Some(attached) = self.attached.get(&id) else { return Task::none() };
        let pressed = match key.as_ref() {
            keyboard::Key::Named(named) => match named_key(named) {
                Some(key) => Pressed::Named(key),
                None => return Task::none(),
            },
            keyboard::Key::Character(c) => {
                Pressed::Character { unmodified: c.chars().next(), text }
            }
            keyboard::Key::Unidentified => Pressed::Character { unmodified: None, text },
        };
        if attached.asleep && pressed == Pressed::Named(Key::Enter) {
            self.send(|l| l.wake(&id));
            return Task::none();
        }
        let app_cursor = attached.screen.mode().contains(TermMode::APP_CURSOR);
        let shift_enter = pressed == Pressed::Named(Key::Enter) && mods.shift && !mods.ctrl;
        let bytes = match shift_enter {
            true => Some(shift_enter_bytes().to_vec()),
            false => input::encode(&pressed, mods, app_cursor),
        };
        if let Some(bytes) = bytes {
            attached.screen.select_clear();
            attached.screen.scroll_to_bottom();
            if pressed == Pressed::Named(Key::Enter) {
                // A new message cuts the reading of the last answer.
                self.speech.stop_session(&id);
            }
            self.send(|l| l.input(&id, &bytes));
            self.typed_in_terminal(&id);
            if let Some(attached) = self.attached.get_mut(&id) {
                attached.scroller.reset();
            }
            self.refresh();
        }
        Task::none()
    }

    /// How big the whole window draws, 1 for its natural size.
    fn scale_factor(&self) -> f32 {
        self.kept.zoom.map_or(1.0, clamp_zoom)
    }

    /// Ctrl+= and Ctrl+-: the whole window grows or shrinks, and stays so the next time.
    fn set_scale(&mut self, scale: f32) {
        let scale = clamp_zoom(scale);
        self.kept.zoom = (scale != 1.0).then_some(scale);
        self.keep_window();
        self.set_notice(format!("Zoom {:.0} %", scale * 100.0));
    }

    fn zoom(&mut self, by: f32) {
        let size = (self.metrics.font_size + by).max(MIN_FONT);
        let ratio = self.metrics.cell_h / self.metrics.font_size;
        self.metrics = Metrics::new(size, ratio, self.metrics.pad_x, self.metrics.pad_y);
        for attached in self.attached.values() {
            attached.cache.clear();
            attached.preview_cache.clear();
        }
    }

    /// Ctrl+Shift+Up / Down: the previous or next session in the sidebar's order.
    fn step(&mut self, by: i32) {
        let ids = cards::ids(&self.sidebar_model());
        if ids.is_empty() {
            return;
        }
        let at = self.focused().and_then(|id| ids.iter().position(|i| i == id));
        let next = match at {
            Some(at) => (at as i32 + by).rem_euclid(ids.len() as i32) as usize,
            None => 0,
        };
        self.show(ids[next].clone());
    }

    fn subscription(&self) -> Subscription<Message> {
        let keys = keyboard::listen().map(Message::Key);
        let daemon = Subscription::run_with((self.profile.clone(), self.generation), daemon_stream);
        // iced tells subscriptions apart by their data, so each reader gets its own tag.
        let local = Subscription::run_with((self.profile.clone(), "local"), local_stream);
        let slow = Subscription::run_with((self.profile.clone(), "slow"), slow_stream);
        let window = iced::event::listen_with(window_event);
        let tick = match self.tick_every() {
            Some(every) => Subscription::run_with(every, tick_stream),
            None => Subscription::none(),
        };
        let tick = Subscription::batch([
            tick,
            Subscription::run(toast_stream),
            Subscription::run(page_keys_stream),
        ]);
        let chats = self
            .chat_watches()
            .into_iter()
            .map(|watch| Subscription::run_with(watch, worker::stream).map(chat_event));
        let code = self.ides.subscription().map(|(id, msg)| Message::Ide(id, msg));
        let browsers = self
            .browser_watches()
            .into_iter()
            .map(|watch| Subscription::run_with(watch, crate::browser::stream).map(browser_event));
        Subscription::batch(
            [keys, daemon, local, slow, window, tick, code]
                .into_iter()
                .chain(chats)
                .chain(browsers),
        )
    }
}

fn browser_event((session, event): (String, crate::browser::Event)) -> Message {
    Message::Browser(browser_view::Msg::Event(session, event))
}

fn chat_event((watch, event): (worker::Watch, worker::Event)) -> Message {
    Message::Chat(ChatMsg::Event(watch, event))
}

/// Keeps the pointer's position without a message, and turns focus changes into one.
fn window_event(
    event: iced::Event,
    _: iced::event::Status,
    _: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            let bits = (u64::from(position.x.to_bits()) << 32) | u64::from(position.y.to_bits());
            CURSOR.store(bits, Ordering::Relaxed);
            None
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => window_resized(size),
        iced::Event::Window(iced::window::Event::Moved(_)) => {
            Some(Message::Artifact(artifacts::Msg::WindowMoved))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Back)) => {
            Some(Message::Run(Action::ModeBack))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Forward)) => {
            Some(Message::Run(Action::ModeForward))
        }
        iced::Event::Window(iced::window::Event::Focused) => Some(Message::Focus(true)),
        iced::Event::Window(iced::window::Event::FileDropped(path)) => Some(Message::Dropped(path)),
        iced::Event::Window(iced::window::Event::Unfocused) => Some(Message::Focus(false)),
        _ => None,
    }
}

/// The time between two output batches for a window on a screen refreshing `hz` times a
/// second: one batch per frame the screen shows in front, at most 60 a second behind other
/// windows, 4 minimized. `link::FRAME` (8 ms) stays the floor, whatever the screen.
fn output_frame(hz: Option<f64>, minimized: bool, focused: bool) -> Duration {
    let hz = hz.filter(|hz| hz.is_finite() && *hz >= 24.0).unwrap_or(FALLBACK_HZ).min(500.0);
    let shown = Duration::from_secs_f64(1.0 / hz);
    match (minimized, focused) {
        (true, _) => MINIMIZED_FRAME,
        (false, false) => shown.max(BEHIND_FRAME),
        (false, true) => shown,
    }
    .max(link::FRAME)
}

/// Asks for the refresh rate of the screen the window is on.
fn read_screen_rate() -> Task<Message> {
    iced::window::latest()
        .and_then(|id| iced::window::run(id, screen_rate))
        .map(Message::ScreenRate)
}

/// The refresh rate of the screen showing `window`, from the display mode Windows reports for
/// the monitor holding it; `None` when it does not say, or elsewhere for now.
fn screen_rate(window: &dyn iced::window::Window) -> Option<f64> {
    #[cfg(windows)]
    {
        use iced::window::raw_window_handle::RawWindowHandle;
        use windows_sys::Win32::Graphics::Gdi::{
            DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW,
            MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
        };
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = handle.hwnd.get() as windows_sys::Win32::Foundation::HWND;
        // SAFETY: `hwnd` is the live window iced handed over for this call; the structures are
        // zeroed with their size fields set, as the two calls require.
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFOEXW = std::mem::zeroed();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor, &mut info.monitorInfo) == 0 {
                return None;
            }
            let mut mode: DEVMODEW = std::mem::zeroed();
            mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            if EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) == 0 {
                return None;
            }
            // 0 and 1 mean "the hardware's default", which says nothing.
            (mode.dmDisplayFrequency > 1).then_some(f64::from(mode.dmDisplayFrequency))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}

/// Keeps the window's size beside the pointer's. A resize to nothing is Windows minimizing it;
/// the size kept stays the last real one. Speaks only when the window becomes or stops being
/// minimized, or on the first step of a resize, so the clock starts to keep the new size.
fn window_resized(size: iced::Size) -> Option<Message> {
    let minimized = size.width <= 0.0 || size.height <= 0.0;
    let flipped = MINIMIZED.swap(minimized, Ordering::Relaxed) != minimized;
    if minimized {
        return flipped.then_some(Message::WindowSized);
    }
    let bits = (u64::from(size.width.to_bits()) << 32) | u64::from(size.height.to_bits());
    WINDOW.store(bits, Ordering::Relaxed);
    let first = !RESIZE_TOLD.swap(true, Ordering::Relaxed);
    (flipped || first).then_some(Message::WindowSized)
}

/// What Shift+Enter sends: a line break Claude Code keeps in its prompt, in the encoding
/// `HANGAR_SHIFT_ENTER` names.
fn shift_enter_bytes() -> &'static [u8] {
    static CHOICE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let choice = CHOICE.get_or_init(|| std::env::var("HANGAR_SHIFT_ENTER").ok());
    hangar_core::platform::shift_enter(hangar_core::platform::Os::CURRENT, choice.as_deref())
}

/// A path as a terminal gets it from a paste or a drop: quoted for this system's shell, then a
/// space.
fn typed_path(path: &std::path::Path) -> String {
    crate::app::terminal::paste::for_shell(path, hangar_core::platform::Os::CURRENT)
}

/// What the agent wrote in a chat, message by message, cut the way the daemon cuts a turn so
/// the same message has the same cache key either way.
fn agent_messages(turns: &[hangar_chat::View]) -> Vec<String> {
    turns
        .iter()
        .filter(|v| v.turn.speaker == hangar_chat::Speaker::Agent && !v.turn.text.trim().is_empty())
        .map(|v| hangar_core::speech::turn::clip(v.turn.text.trim()))
        .collect()
}

impl App {
    /// The `speech` settings as last read.
    fn speech_record(&self) -> hangar_core::speech::SpeechRecord {
        self.config.as_ref().map(|c| c.speech.clone()).unwrap_or_default()
    }

    /// Says a turn that ended on screen, cuts a reading whose session went back to work, and
    /// shows a failed reading once.
    fn speak_turns(&mut self, sessions: &[hangar_core::control::Session], on_screen: Option<&str>) {
        let record = self.speech_record();
        // Only the session on screen is ever heard: one he moved away from goes quiet.
        if self.speech.playing().is_some_and(|p| Some(p.session.as_str()) != on_screen) {
            self.speech.stop();
        }
        // A conversation's agent keeps talking while it works; any other reading is cut.
        if let Some(playing) = self.speech.playing().map(|p| p.session.clone())
            && !self.speech.conversing.contains_key(&playing)
            && sessions.iter().any(|s| s.id == playing && s.state == State::Working.slug())
        {
            self.speech.stop();
        }
        if let Some(say) = self.speech.observe(&self.details, on_screen, &record) {
            let profile = self.profile.clone();
            let spawn = crate::speech::may_use_audio();
            match say.as_is {
                true => self.speech.enqueue(say, &record, profile.as_deref(), spawn),
                false => self.speech.start(say, &record, profile.as_deref(), spawn),
            }
        }
        if let Some(error) = self.speech.take_error() {
            self.set_notice(error);
        }
    }

    /// The user opened `id`: says the turn it ended while he was elsewhere.
    fn say_opened(&mut self, id: &str) {
        let record = self.speech_record();
        if let Some(say) = self.speech.opened(id, &self.details, &record) {
            let profile = self.profile.clone();
            self.speech.start(say, &record, profile.as_deref(), crate::speech::may_use_audio());
        }
    }

    /// Starts or ends a spoken conversation with `id`. What its agent said before is not read.
    fn set_conversing(&mut self, id: &str, on: bool) -> Task<Message> {
        self.menu = None;
        if !on {
            self.speech.end_conversation(id);
            self.converse_note(id, None);
            return Task::none();
        }
        let chat = self.chats.get(id);
        let primed = chat.is_some_and(|c| c.main.loaded);
        let before = chat
            .map(|c| agent_messages(&c.main.turns))
            .unwrap_or_default()
            .into_iter()
            .chain(self.details.get(id).and_then(|d| d.turn.as_ref()).map(|t| t.text.clone()));
        self.speech.converse(id, before, primed);
        self.converse_tick()
    }

    /// Keeps the conversation on screen going: the cue while its agent works in silence, and
    /// the microphone open between turns. A listening for a session no longer shown ends.
    pub(crate) fn converse_tick(&mut self) -> Task<Message> {
        let on_screen = self.focused().map(String::from);
        if let Some(listening) = &self.speech.listening
            && !listening.held
            && on_screen.as_ref() != Some(&listening.session)
        {
            let session = listening.session.clone();
            self.speech.stop_listening_to(&session);
            self.converse_note(&session, None);
        }
        let Some(id) = on_screen.filter(|id| self.speech.conversing.contains_key(id)) else {
            return Task::none();
        };
        let working = self.session(&id).is_some_and(|s| s.state == State::Working.slug());
        let speaking = self.speech.playing().is_some();
        let cue = self.speech.conversing.get_mut(&id).and_then(|talk| {
            let due = talk.cue.tick(working, speaking, now_ms());
            due.then(|| hangar_core::speech::conversation::cue(&talk.language))
        });
        if let Some(cue) = cue {
            self.say_in_conversation(&id, cue.to_string());
        }
        if self.speech.listening.is_some() || self.dictation.is_some() {
            return Task::none();
        }
        self.start_listening(&id, false)
    }

    /// Opens the microphone for `id`'s conversation; `held` while F8 is down.
    fn start_listening(&mut self, id: &str, held: bool) -> Task<Message> {
        let record = self.speech_record();
        let dictation = self.config.as_ref().map(|c| c.voice.clone()).unwrap_or_default();
        let language = match self.speech.conversing.get(id).map(|t| t.language.clone()) {
            Some(spoken) if !spoken.is_empty() => spoken,
            _ => record.language.clone(),
        };
        let profile = self.profile.clone();
        let now = self.speech.now_playing();
        let listening = self.speech.listen(id, held);
        let (stop, seq) = (listening.stop.clone(), listening.seq);
        let note = match held {
            true => "Te escucho… soltá F8 cuando termines",
            false => "Te escucho…",
        };
        self.converse_note(id, Some(note));
        if !crate::speech::may_use_audio() {
            return Task::none();
        }
        let session = id.to_string();
        background(move || {
            let heard = crate::speech::hear(
                &stop,
                held,
                &language,
                &record,
                &dictation,
                profile.as_deref(),
                &now,
            );
            Message::Heard(session, seq, heard)
        })
    }

    /// A listening ended: what was said goes to the agent, and the microphone opens again.
    fn heard(
        &mut self,
        id: &str,
        seq: u64,
        heard: Result<Option<String>, String>,
    ) -> Task<Message> {
        if !self.speech.listened(seq) || !self.speech.conversing.contains_key(id) {
            return Task::none();
        }
        self.converse_note(id, None);
        match heard {
            Ok(Some(said)) => {
                if let Some(talk) = self.speech.conversing.get_mut(id) {
                    if let Some(language) = hangar_core::speech::lang::detect(&said) {
                        talk.language = language.into();
                    }
                    talk.cue = hangar_core::speech::conversation::Cue::default();
                }
                self.speech.stop_session(id);
                let sent = self.converse_send(id, &said);
                Task::batch([sent, self.converse_tick()])
            }
            Ok(None) => self.converse_tick(),
            // A microphone that fails would fail again at once; the conversation ends instead.
            Err(error) => {
                self.speech.end_conversation(id);
                self.set_notice(format!("Terminé la conversación por voz: {error}"));
                Task::none()
            }
        }
    }

    /// Sends what the user said, with the note that asks for a spoken answer.
    fn converse_send(&mut self, id: &str, said: &str) -> Task<Message> {
        let message = hangar_core::speech::conversation::message(said);
        if self.chats.contains_key(id) {
            return self.chat_command(id, message);
        }
        self.send(|l| l.input(id, message.as_bytes()));
        later(Duration::from_millis(300), Message::Chat(chat::ChatMsg::Enter(id.to_string())))
    }

    /// Says `message` in `id`'s conversation, after what it is saying now.
    fn say_in_conversation(&mut self, id: &str, message: String) {
        let record = self.speech_record();
        let profile = self.profile.clone();
        let language =
            self.speech.conversing.get(id).map(|t| t.language.clone()).unwrap_or_default();
        let say = crate::speech::Say {
            session: id.into(),
            message,
            asked: String::new(),
            as_is: true,
            language,
        };
        self.speech.enqueue(say, &record, profile.as_deref(), crate::speech::may_use_audio());
    }

    /// The agent's messages in a conversation's chat changed: the new ones are said in order.
    pub(crate) fn converse_arrived(&mut self, id: &str) {
        if self.focused() != Some(id) || !self.speech.conversing.contains_key(id) {
            return;
        }
        let Some(chat) = self.chats.get(id).filter(|c| c.main.loaded) else { return };
        let messages = agent_messages(&chat.main.turns);
        for message in self.speech.arrivals(id, messages) {
            self.say_in_conversation(id, message);
        }
    }

    /// Where a conversation tells that it listens: the chat's note, or the status bar.
    fn converse_note(&mut self, id: &str, note: Option<&str>) {
        match self.chats.get_mut(id) {
            Some(chat) => chat.note = note.map(String::from),
            None if note.is_some() => self.notice = note.map(String::from),
            None => {}
        }
    }

    /// Plays an agent's message again, or stops it when it is the one playing. `asked` is the
    /// user's message it answered, which tells the language to say it in.
    pub(crate) fn replay(&mut self, session: &str, message: &str, asked: &str) {
        if self.speech.plays(message) {
            self.speech.stop();
            return;
        }
        let record = self.speech_record();
        let say = crate::speech::Say {
            session: session.into(),
            message: message.into(),
            asked: asked.into(),
            ..crate::speech::Say::default()
        };
        let profile = self.profile.clone();
        self.speech.start(say, &record, profile.as_deref(), crate::speech::may_use_audio());
    }
}

/// Runs `work` on a thread of its own and hands its message to the window, for `git` and the
/// like, which must never run on the window's thread.
fn background(work: impl FnOnce() -> Message + Send + 'static) -> Task<Message> {
    // Its answer would come back as a task, which tests never run; a test that forbids
    // programs (a browser, a file dialog) gets nothing started at all.
    if !terminal::may_start_programs() {
        return Task::none();
    }
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("hangar-next work".into()).spawn(move || {
        let _ = sender.send(work());
    });
    match spawned {
        Ok(_) => Task::perform(receiver, |result| {
            result.unwrap_or(Message::Notice(Some("El trabajo en segundo plano se cortó".into())))
        }),
        Err(e) => Task::done(Message::Notice(Some(format!("No pude empezar el trabajo: {e}")))),
    }
}

/// Writes a small file off the window's thread. One writer at a time, in the order asked, so
/// a later size or mark never loses to an earlier one.
fn write_later(write: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    static WRITER: std::sync::OnceLock<Option<std::sync::Mutex<std::sync::mpsc::Sender<Job>>>> =
        std::sync::OnceLock::new();
    let writer = WRITER.get_or_init(|| {
        let (sender, jobs) = std::sync::mpsc::channel::<Job>();
        let spawned = std::thread::Builder::new()
            .name("hangar-next writer".into())
            .spawn(move || jobs.into_iter().for_each(|job| job()));
        spawned.ok().map(|_| std::sync::Mutex::new(sender))
    });
    let job: Job = Box::new(write);
    let unsent = match writer {
        Some(sender) => sender.lock().unwrap_or_else(|e| e.into_inner()).send(job).err(),
        None => Some(std::sync::mpsc::SendError(job)),
    };
    // No writer thread: written here, late rather than never.
    if let Some(std::sync::mpsc::SendError(job)) = unsent {
        job();
    }
}

/// Waits until every write asked before it is on disk.
#[cfg(test)]
fn writes_done() {
    let (done, wait) = std::sync::mpsc::channel();
    write_later(move || {
        let _ = done.send(());
    });
    let _ = wait.recv();
}

/// `message` after `delay`, timed on a thread of its own so no async runtime is needed.
fn later(delay: Duration, message: Message) -> Task<Message> {
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    let timer = std::thread::Builder::new().name("timer".into()).spawn(move || {
        std::thread::sleep(delay);
        let _ = sender.send(());
    });
    match timer {
        Ok(_) => Task::perform(receiver, move |_| message.clone()),
        Err(e) => {
            eprintln!("hangar-next: could not start a timer: {e}");
            Task::done(message)
        }
    }
}

/// The sessions whose desktop notification was clicked, from the toast's or `notify-send`'s
/// thread to the window.
fn toast_stream() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(4, async move |mut sender| {
        #[cfg(windows)]
        let clicks = crate::toast::clicks();
        #[cfg(not(windows))]
        let clicks = crate::notify_desktop::clicks();
        let spawned =
            std::thread::Builder::new().name("hangar-next toasts".into()).spawn(move || {
                use iced::futures::executor::block_on;
                while let Ok(id) = clicks.recv() {
                    if block_on(sender.send(Message::ToastClicked(id))).is_err() {
                        return;
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("hangar-next: could not listen to the toasts: {e}");
        }
        std::future::pending::<()>().await;
    })
}

/// The window keys the artifact page hands back while it holds the keyboard.
fn page_keys_stream() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(4, async move |mut sender| {
        let keys = artifacts::web::page_keys();
        let spawned =
            std::thread::Builder::new().name("hangar-next page keys".into()).spawn(move || {
                use iced::futures::executor::block_on;
                while let Ok(action) = keys.recv() {
                    if block_on(sender.send(Message::PageKey(action))).is_err() {
                        return;
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("hangar-next: could not listen to the page's keys: {e}");
        }
        std::future::pending::<()>().await;
    })
}

/// The key as the keymap reads it: letters lowercase, and the shifted sign for punctuation so
/// `Ctrl++` is `+` on every layout.
fn stroke(key: &keyboard::Key, modified: &keyboard::Key, mods: Mods) -> Stroke {
    let name = match key.as_ref() {
        keyboard::Key::Named(Named::Space) => KeyName::Space,
        keyboard::Key::Named(Named::Escape) => KeyName::Escape,
        keyboard::Key::Named(Named::ArrowUp) => KeyName::Up,
        keyboard::Key::Named(Named::ArrowDown) => KeyName::Down,
        keyboard::Key::Named(Named::ArrowLeft) => KeyName::Left,
        keyboard::Key::Named(Named::ArrowRight) => KeyName::Right,
        keyboard::Key::Named(Named::PageUp) => KeyName::PageUp,
        keyboard::Key::Named(Named::PageDown) => KeyName::PageDown,
        keyboard::Key::Named(Named::Tab) => KeyName::Tab,
        keyboard::Key::Named(Named::Enter) => KeyName::Enter,
        keyboard::Key::Named(Named::Insert) => KeyName::Insert,
        keyboard::Key::Named(named) if function_key(named).is_some() => {
            function_key(named).map_or(KeyName::Other, KeyName::F)
        }
        keyboard::Key::Character(c) => {
            let plain = c.chars().next().map(|c| c.to_ascii_lowercase());
            let shifted = match modified.as_ref() {
                keyboard::Key::Character(m) => m.chars().next(),
                _ => None,
            };
            chord_char(plain, shifted).map_or(KeyName::Other, KeyName::Char)
        }
        _ => KeyName::Other,
    };
    Stroke { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, key: name }
}

/// The character a chord is read by: the shifted sign when the key makes one and its plain
/// character is no letter, so `Ctrl++` is `+` on every layout and `Ctrl+=` is `=` where `=` is
/// Shift+0; the plain character, lowercase, otherwise.
fn chord_char(plain: Option<char>, shifted: Option<char>) -> Option<char> {
    match (plain, shifted) {
        (Some(p), Some(s)) if !p.is_alphabetic() && !s.is_alphanumeric() && !s.is_whitespace() => {
            Some(s)
        }
        (Some(p), _) => Some(p),
        _ => None,
    }
}

fn function_key(named: Named) -> Option<u8> {
    Some(match named {
        Named::F1 => 1,
        Named::F2 => 2,
        Named::F3 => 3,
        Named::F4 => 4,
        Named::F5 => 5,
        Named::F6 => 6,
        Named::F7 => 7,
        Named::F8 => 8,
        Named::F9 => 9,
        Named::F10 => 10,
        Named::F11 => 11,
        Named::F12 => 12,
        _ => return None,
    })
}

fn named_key(named: Named) -> Option<Key> {
    Some(match named {
        Named::Enter => Key::Enter,
        Named::Tab => Key::Tab,
        Named::Backspace => Key::Backspace,
        Named::Escape => Key::Escape,
        Named::ArrowUp => Key::Up,
        Named::ArrowDown => Key::Down,
        Named::ArrowLeft => Key::Left,
        Named::ArrowRight => Key::Right,
        Named::Home => Key::Home,
        Named::End => Key::End,
        Named::PageUp => Key::PageUp,
        Named::PageDown => Key::PageDown,
        Named::Insert => Key::Insert,
        Named::Delete => Key::Delete,
        Named::Space => Key::Char(' '),
        Named::F1 => Key::F(1),
        Named::F2 => Key::F(2),
        Named::F3 => Key::F(3),
        Named::F4 => Key::F(4),
        Named::F5 => Key::F(5),
        Named::F6 => Key::F(6),
        Named::F7 => Key::F(7),
        Named::F8 => Key::F(8),
        Named::F9 => Key::F(9),
        Named::F10 => Key::F(10),
        Named::F11 => Key::F(11),
        Named::F12 => Key::F(12),
        _ => return None,
    })
}

/// Shows notifications on the thread that announces them, in the order they were told. A
/// Windows toast is COM and registry calls, 8 to 30 ms each, that stalled the window when another
/// session finished; the chime and the taskbar flash go with them.
fn announce(told: Vec<hangar_core::notify::Notification>) {
    type Queue = std::sync::Mutex<Option<std::sync::mpsc::Sender<Vec<Notification>>>>;
    use hangar_core::notify::Notification;
    static QUEUE: std::sync::OnceLock<Queue> = std::sync::OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (sender, told) = std::sync::mpsc::channel::<Vec<Notification>>();
        let spawned = std::thread::Builder::new()
            .name("hangar-announce".into())
            .spawn(move || told.into_iter().for_each(show_notifications));
        std::sync::Mutex::new(spawned.ok().map(|_| sender))
    });
    let sender = queue.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match sender {
        Some(sender) => {
            if let Err(e) = sender.send(told) {
                show_notifications(e.0);
            }
        }
        None => show_notifications(told),
    }
}

fn show_notifications(told: Vec<hangar_core::notify::Notification>) {
    crate::attention::play();
    crate::attention::flash();
    for notification in told {
        #[cfg(windows)]
        if let Err(e) =
            crate::toast::show(&notification.pane, &notification.summary(), &notification.project)
        {
            eprintln!("hangar-next: the toast was not shown: {e}");
        }
        // Linux: the desktop's own notifications, through `notify-send`; a click opens it.
        #[cfg(not(windows))]
        if let Err(e) = crate::notify_desktop::show(
            &notification.pane,
            &notification.summary(),
            &notification.project,
        ) {
            eprintln!("hangar-next: the notification was not shown: {e}");
        }
    }
}

/// Starts the shared client on a thread of its own and hands the window everything that
/// arrived since the last batch in one message, so a session streaming output costs one update
/// and one redraw per batch.
fn daemon_stream(
    key: &(Option<PathBuf>, u64),
) -> impl iced::futures::Stream<Item = Message> + use<> {
    let profile = key.0.clone();
    iced::stream::channel(64, async move |sender| {
        let spawned = std::thread::Builder::new()
            .name("hangard-link".into())
            .spawn(move || daemon_loop(profile, sender));
        if let Err(e) = spawned {
            eprintln!("hangar-next: could not start the daemon thread: {e}");
        }
        std::future::pending::<()>().await;
    })
}

fn daemon_loop(
    profile: Option<PathBuf>,
    mut sender: iced::futures::channel::mpsc::Sender<Message>,
) {
    use iced::futures::executor::block_on;
    let (client, events, wake, woken) = match link::start(link::endpoint(profile.as_deref())) {
        Ok(started) => started,
        Err(e) => {
            eprintln!("hangar-next: the client did not start: {e}");
            return;
        }
    };
    let handle: Arc<dyn DaemonLink> = client.clone();
    if block_on(sender.send(Message::Ready(Handle(handle.clone(), wake)))).is_err() {
        return;
    }
    let mut last = None;
    // The echo of a key skips the pace: typing must not feel like streaming output.
    let echoes = client.echoes();
    let pause = |wait: Duration| {
        echoes.pause(wait);
    };
    loop {
        // A frame the program never ended is drawn when its time is up, even if nothing else
        // arrives; drawing it wakes this loop with a batch.
        let idle = client
            .expire_syncs()
            .map_or(DAEMON_IDLE, |due| due.clamp(Duration::from_millis(1), DAEMON_IDLE))
            .min(HIDDEN_EVERY);
        match link::next_paced(&events, &woken, idle, &mut last, pause) {
            Batch::Events(batch) => {
                // The batch refreshes every grid, the ones no view draws too.
                HIDDEN_OUTPUT.store(false, Ordering::Release);
                if block_on(sender.send(Message::Daemon(batch))).is_err() {
                    return handle.stop();
                }
                let pace = PACE_US.load(Ordering::Relaxed);
                if pace > 0 && echoes.pause(Duration::from_micros(pace)) {
                    last = None;
                }
            }
            Batch::Idle if sender.is_closed() => return handle.stop(),
            Batch::Idle if hidden_output_due() => {
                if block_on(sender.send(Message::Daemon(Vec::new()))).is_err() {
                    return handle.stop();
                }
            }
            Batch::Idle => {}
            Batch::Ended => return,
        }
    }
}

/// Reads the config and the transcripts every `LOCAL_EVERY`, sending a reading only when it
/// changed.
fn local_stream(
    key: &(Option<PathBuf>, &'static str),
) -> impl iced::futures::Stream<Item = Message> + use<> {
    let profile = key.0.clone();
    iced::stream::channel(4, async move |mut sender| {
        let spawned =
            std::thread::Builder::new().name("hangar-next local".into()).spawn(move || {
                use iced::futures::executor::block_on;
                let mut reader = local::Reader::new(profile.as_deref());
                let mut last = None;
                loop {
                    let reading = reader.read();
                    if last.as_ref() != Some(&reading) {
                        if block_on(sender.send(Message::Local(Box::new(reading.clone())))).is_err()
                        {
                            return;
                        }
                        last = Some(reading);
                    }
                    std::thread::sleep(LOCAL_EVERY);
                }
            });
        if let Err(e) = spawned {
            eprintln!("hangar-next: could not start the reading thread: {e}");
        }
        std::future::pending::<()>().await;
    })
}

/// A `Message::Tick` every `every`, timed on a thread of its own.
fn tick_stream(every: &Duration) -> impl iced::futures::Stream<Item = Message> + use<> {
    let every = *every;
    iced::stream::channel(1, async move |mut sender| {
        let spawned =
            std::thread::Builder::new().name("hangar-next tick".into()).spawn(move || {
                use iced::futures::executor::block_on;
                loop {
                    std::thread::sleep(every);
                    if block_on(sender.send(Message::Tick)).is_err() {
                        return;
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("hangar-next: could not start the clock: {e}");
        }
        std::future::pending::<()>().await;
    })
}

/// Asks `gh` and `git` what the slow thread knows, every `Prs::EVERY`.
fn slow_stream(
    key: &(Option<PathBuf>, &'static str),
) -> impl iced::futures::Stream<Item = Message> + use<> {
    let profile = key.0.clone();
    iced::stream::channel(2, async move |mut sender| {
        let spawned =
            std::thread::Builder::new().name("hangar-next slow".into()).spawn(move || {
                use iced::futures::executor::block_on;
                let mut prs = local::Prs::default();
                let quick = local::slow_round(profile.as_deref(), None);
                if block_on(sender.send(Message::Slow(Box::new(quick)))).is_err() {
                    return;
                }
                // hangard asks `gh` for every session already; one window asking too is plenty.
                let ask_gh = crate::instance::is_main();
                loop {
                    let slow = local::slow_round(profile.as_deref(), ask_gh.then_some(&mut prs));
                    if block_on(sender.send(Message::Slow(Box::new(slow)))).is_err() {
                        return;
                    }
                    std::thread::sleep(local::Prs::EVERY);
                }
            });
        if let Err(e) = spawned {
            eprintln!("hangar-next: could not start the slow thread: {e}");
        }
        std::future::pending::<()>().await;
    })
}

/// What "Abrir con otra cuenta…" says when there is no other account to open with.
const ONE_ACCOUNT: &str = "~/.claude-accounts.json nombra una sola cuenta";

/// The profiles of `~/.claude-accounts.json` a new session can run on.
fn accounts() -> Vec<String> {
    let home = hangar_core::config::home();
    hangar_core::accounts::Rules::load(&home).chat_choices(&home)
}
