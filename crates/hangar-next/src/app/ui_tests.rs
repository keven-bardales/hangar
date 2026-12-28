//! The window driven through iced's headless simulator: clicks outside popovers, typing in
//! the project filter, the tab strip's close and "+" menu, and pastes into a terminal, against
//! a fake daemon that records what it was asked.

use super::*;
use iced_test::simulator::{self, Simulator};
use std::sync::Mutex;

/// What the fake daemon was asked, in order.
#[derive(Default)]
pub struct Fake {
    said: Mutex<Vec<String>>,
    /// Requests the older tests do not count, kept apart so their lists stay as they were.
    asked: Mutex<Vec<String>>,
    /// Every config the window asked the daemon to save.
    saved: Mutex<Vec<hangar_core::config::Config>>,
}

impl Fake {
    fn tell(&self, what: String) -> u64 {
        let mut said = self.said.lock().unwrap();
        said.push(what);
        said.len() as u64 + 1000
    }

    pub(super) fn said(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }

    fn ask(&self, what: String) {
        self.asked.lock().unwrap().push(what);
    }

    pub(super) fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    pub(super) fn saved(&self) -> Vec<hangar_core::config::Config> {
        self.saved.lock().unwrap().clone()
    }
}

impl DaemonLink for Fake {
    fn list(&self) {}
    fn attach(
        &self,
        session: &str,
        cols: u16,
        rows: u16,
        notify: hangar_client::Notify,
    ) -> Arc<hangar_client::Session> {
        self.tell(format!("attach {session}"));
        let size = screen::Size { cols, rows };
        Arc::new(hangar_client::Session::new(size.terminal(), notify))
    }
    fn detach(&self, _: &str) {}
    fn wake(&self, session: &str) {
        self.tell(format!("wake {session}"));
    }
    fn input(&self, session: &str, bytes: &[u8]) {
        self.tell(format!("input {session} {}", String::from_utf8_lossy(bytes)));
    }
    fn rename(&self, session: &str, name: &str) {
        self.ask(format!("rename {session} {name}"));
    }
    fn pause(&self, session: &str, on: bool) {
        self.ask(format!("pause {session} {on}"));
    }
    fn close(&self, session: &str) {
        self.tell(format!("close {session}"));
    }
    fn mark(&self, session: &str, unread: bool) {
        self.ask(format!("mark {session} {unread}"));
    }
    fn config_loaded(&self, _: &hangar_core::config::Config) {}
    fn save_config(&self, config: &hangar_core::config::Config) {
        self.saved.lock().unwrap().push(config.clone());
    }
    fn new_session(
        &self,
        folder: PathBuf,
        name: Option<String>,
        account: Option<&str>,
        _: bool,
    ) -> u64 {
        let mut said = format!("new {}", folder.display());
        if let Some(name) = name {
            said.push_str(&format!(" named {name}"));
        }
        if let Some(account) = account {
            said.push_str(&format!(" as {account}"));
        }
        self.tell(said)
    }
    fn new_worktree(&self, repo: PathBuf, branch: &str, account: Option<&str>) -> u64 {
        let mut said = format!("worktree {} {branch}", repo.display());
        if let Some(account) = account {
            said.push_str(&format!(" as {account}"));
        }
        self.ask(said);
        0
    }
    fn new_tab(&self, folder: PathBuf, run: hangar_client::Run) -> u64 {
        self.tell(format!("tab {} {run:?}", folder.display()))
    }
    fn set_lid(&self, on: bool) -> u64 {
        self.tell(format!("lid {on}"))
    }
    fn fork_session(&self, session: &str) -> u64 {
        self.tell(format!("fork {session}"))
    }
    fn new_chat(&self, name: &str, account: Option<&str>) -> u64 {
        self.tell(format!("chat {name} {account:?}"))
    }
    fn mark_state(&self, session: &str, state: &str) -> u64 {
        self.ask(format!("state {session} {state}"));
        0
    }
    fn remove_worktree(&self, _: &str) -> u64 {
        0
    }
    fn set_chatting(&self, _: &str, _: bool) {}
    fn answer(&self, _: &str, _: bool, _: &str) {}
    fn snooze(&self, _: &str, _: u64) {}
    fn set_quiet(&self, _: bool, _: Option<u64>) {}
    fn events(&self, _: u64) {}
    fn log_after(&self, _: u64) -> Vec<hangar_proto::LogEvent> {
        Vec::new()
    }
    fn latency(&self) -> Option<Duration> {
        None
    }
    fn since_pong(&self) -> Option<Duration> {
        None
    }
    fn stop(&self) {}
    fn code(
        &self,
        _: hangar_proto::code::CodeRequest,
    ) -> std::sync::mpsc::Receiver<hangar_client::CodeReply> {
        std::sync::mpsc::channel().1
    }
}

pub(super) fn app() -> (App, Arc<Fake>) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("hangar-next-ui-{}-{n}", std::process::id()));
    // Windows reuses process ids, so a folder left by an earlier run would carry its state in.
    let _ = std::fs::remove_dir_all(&dir);
    let tokens = Tokens::bundled().expect("the bundled tokens load");
    let (mut app, _) = App::new(tokens, Some(dir), Script::default());
    let fake = Arc::new(Fake::default());
    let (wake, _) = std::sync::mpsc::channel();
    app.handle = Some(Handle(fake.clone(), wake));
    app.link = Link::Up;
    // The machine's own ~/.claude-accounts.json stays out of the tests.
    app.read_accounts = Vec::new;
    app.read_folder_profiles = |_| HashMap::new();
    (app, fake)
}

pub(super) fn ui(app: &App) -> Simulator<'_, Message> {
    let settings = iced::Settings {
        fonts: FONTS.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect(),
        default_font: UI,
        ..iced::Settings::default()
    };
    Simulator::with_size(settings, (1440.0, 900.0), app.view())
}

/// Opens `group`'s menu in `session`'s header of a `width` by `height` window and clicks its
/// row `label`, running what both clicks asked for.
pub(super) fn menu_pick_at(
    app: &mut App,
    (width, height): (f32, f32),
    session: &str,
    group: super::header_menu::Group,
    label: &str,
) {
    let settings = || iced::Settings {
        fonts: FONTS.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect(),
        default_font: UI,
        ..iced::Settings::default()
    };
    let messages: Vec<Message> = {
        let mut ui = Simulator::with_size(settings(), (width, height), app.view());
        let button = super::header_menu::button_id(session, group);
        ui.click(button).unwrap_or_else(|_| panic!("the {group:?} menu's button is on screen"));
        ui.into_messages().collect()
    };
    run(app, messages);
    let messages: Vec<Message> = {
        let mut ui = Simulator::with_size(settings(), (width, height), app.view());
        ui.click(label).unwrap_or_else(|_| panic!("{label:?} is in the {group:?} menu"));
        ui.into_messages().collect()
    };
    run(app, messages);
}

/// [`menu_pick_at`] in the 1440 by 900 window of [`ui`].
pub(super) fn menu_pick(
    app: &mut App,
    session: &str,
    group: super::header_menu::Group,
    label: &str,
) {
    menu_pick_at(app, (1440.0, 900.0), session, group, label);
}

/// Runs what a simulator produced through the window, as the runtime would.
pub(super) fn run(app: &mut App, messages: Vec<Message>) {
    for message in messages {
        let _ = app.update(message);
    }
}

pub(super) fn click_at(app: &mut App, x: f32, y: f32) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.point_at(Point::new(x, y));
        let _ = ui.simulate(simulator::click());
        ui.into_messages().collect()
    };
    run(app, messages);
}

pub(super) fn session(id: &str, folder: &str) -> SessionInfo {
    SessionInfo {
        id: id.into(),
        name: format!("tarea {id}"),
        project: "hangar".into(),
        folder: PathBuf::from(folder),
        state: "done".into(),
        ..Default::default()
    }
}

/// Two terminals of one worktree, `a` on screen in the only pane.
pub(super) fn two_tabs() -> (App, Arc<Fake>) {
    let (mut app, fake) = app();
    app.snapshot.sessions = vec![session("a", "/w/hangar/x"), session("b", "/w/hangar/x")];
    app.reorder(true);
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = Some("a".into());
    }
    (app, fake)
}

#[test]
fn the_window_title_names_the_folder_of_the_focused_session() {
    let (mut app, _) = two_tabs();
    app.snapshot.sessions.push(session("c", "/w/hangar"));
    app.snapshot.sessions.push(SessionInfo { project: String::new(), ..session("d", "/w/notas") });
    assert_eq!(app.title(), "Hangar · hangar/x");
    shown(&mut app, "c");
    assert_eq!(app.title(), "Hangar · hangar", "a folder named like its project is said once");
    shown(&mut app, "d");
    assert_eq!(app.title(), "Hangar · notas", "a session with no project shows its folder");
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = None;
    }
    assert_eq!(app.title(), "Hangar", "with nothing focused it is just the app");
}

#[test]
fn every_popover_closes_on_a_click_outside_it_and_on_escape() {
    let (mut app, _) = app();
    app.options = true;
    click_at(&mut app, 1300.0, 850.0);
    assert!(!app.options, "Opciones closes on a click outside");
    app.bell_open = true;
    click_at(&mut app, 200.0, 850.0);
    assert!(!app.bell_open, "the bell's list closes on a click outside");
    app.quiet_picker = true;
    click_at(&mut app, 700.0, 300.0);
    assert!(!app.quiet_picker, "No molestar closes on a click outside");
    app.options = true;
    let escape = Stroke { ctrl: false, alt: false, shift: false, key: KeyName::Escape };
    assert!(app.overlay_key(escape).is_some());
    assert!(!app.options, "and on Esc");
}

#[test]
fn the_project_filter_shows_whole_names_filters_as_typed_and_keeps_the_chosen_one() {
    let (mut app, _) = app();
    let long = PathBuf::from("/c/a-project-with-a-rather-long-name-for-the-sidebar");
    app.local.settings.repos = vec![PathBuf::from("/c/runway-web"), long.clone()];
    app.options = true;
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(iced::widget::Id::new("project-search")).expect("the search box is there");
        let _ = ui.typewrite("rather");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(app.project_search, "rather");
    {
        let mut ui = ui(&app);
        let long_name = ui.find("a-project-with-a-rather-long-name-for-the-sidebar");
        let bounds = long_name.ok().and_then(|t| iced_test::selector::Bounded::visible_bounds(&t));
        let width = bounds.map_or(0.0, |b| b.width);
        // The 50 letters take about 276 px; the narrow list cut them at about 150.
        assert!(width > 250.0, "the whole name fits in the list, {width} px wide");
        assert!(ui.find("runway-web").is_err(), "filtered out");
    }
    // The wheel over the list scrolls it and closes nothing.
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(iced::widget::Id::new("project-search")).expect("still there");
        let wheel = iced::mouse::ScrollDelta::Lines { x: 0.0, y: -3.0 };
        let event = iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta: wheel });
        let cursor = ui.find(iced::widget::Id::new("project-search")).map(|_| ()).is_ok();
        assert!(cursor);
        let _ = ui.simulate([event]);
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(app.options, "scrolling the list keeps the popover open");
    app.filters.projects = vec![PathBuf::from("/c/runway-web")];
    let choices = cards::project_choices(
        &app.local.settings.repos,
        &app.project_search,
        &app.filters.projects,
    );
    let mut ui = ui(&app);
    let all = ui.find("Todos los proyectos").is_ok();
    assert!(
        ui.find("runway-web").is_ok(),
        "the chosen project stays in sight: {choices:?} options {} all {all}",
        app.options
    );
}

#[test]
fn a_tab_closes_after_asking_once_like_a_card() {
    let (mut app, fake) = two_tabs();
    let close = || iced::widget::Id::from("tab-close-a".to_string());
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(close()).expect("the tab's close is there");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(app.closing.as_deref(), Some("a"));
    assert!(fake.said().is_empty(), "the first click only asks");
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("¿cerrar?").is_ok());
        ui.click(close()).expect("still there");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(fake.said(), ["close a"]);
}

#[test]
fn the_plus_menu_opens_an_agent_tab_in_the_same_pane() {
    let (mut app, fake) = two_tabs();
    let pane = app.focus;
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click(iced::widget::Id::new("tab-plus")).expect("the + is there");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(app.plus_menu.is_some());
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        assert!(ui.find("Terminal vacía").is_ok());
        ui.click("Agente nuevo · Claude Code").expect("the agent entry is there");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(app.plus_menu.is_none());
    let folder = PathBuf::from("/w/hangar/x");
    assert_eq!(fake.said(), [format!("tab {} Configured", folder.display())]);
    // A second pane takes the focus; the answer brings it back to the pane of the "+".
    if let Some((other, _)) = app.panes.split(Axis::Vertical, pane, Slot::default()) {
        app.focus = other;
    }
    let request = *app.pending.keys().next().expect("the request waits for its answer");
    let _ = app.apply(Event::Done { id: request, ok: true, message: "c".into() });
    assert_eq!(app.focus, pane);
    assert_eq!(app.want_show.as_deref(), Some("c"), "shown once the daemon lists it");
}

#[test]
fn a_pasted_picture_types_its_path_into_the_terminal_and_never_sends_it() {
    let (mut app, fake) = two_tabs();
    let path = PathBuf::from("/s/clips/1.png");
    let _ = app.update(Message::PasteClip("a".into(), Ok(path.clone())));
    let typed = typed_path(&path);
    assert!(typed.ends_with(' ') && !typed.contains('\r'));
    assert_eq!(fake.said(), [format!("input a {typed}")]);
    let _ = app.update(Message::Dropped(PathBuf::from("/s/report.pdf")));
    assert_eq!(fake.said().len(), 2, "a dropped file is typed the same way");
}

/// A session shown in the focused pane with a terminal fed by the test instead of hangard.
pub(super) fn shown(app: &mut App, id: &str) {
    let palette = app.palette.terminal;
    let size = screen::Size { cols: 80, rows: 24 };
    let attached = Attached {
        screen: Screen::detached(size, palette),
        view: View::default(),
        cache: crate::terminal_view::Grid::new(),
        preview_cache: crate::terminal_view::Grid::new(),
        asleep: false,
        exited: false,
        scroller: crate::scroll::Scroller::default(),
    };
    app.attached.insert(id.to_string(), attached);
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = Some(id.into());
    }
}

fn feed(app: &App, id: &str, bytes: &[u8]) {
    app.attached[id].screen.feed(bytes);
}

pub(super) fn press(
    app: &mut App,
    key: keyboard::Key,
    text: Option<&str>,
    modifiers: keyboard::Modifiers,
) {
    let event = keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    };
    let _ = app.update(Message::Key(event));
}

fn select(line: usize, col: usize, shift: bool, ctrl: bool) -> Mouse {
    Mouse::Select { line, col, right: false, clicks: 1, shift, ctrl }
}

fn peek(id: &str, reply: &str) -> Peek {
    Peek { id: id.into(), y: 0.0, open: true, reply: reply.into(), sent: false, keys: false }
}

#[test]
fn the_hover_card_takes_the_keyboard_only_once_clicked_and_esc_still_reaches_the_agent() {
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    app.preview = Some("b".into());
    app.peek = Some(peek("b", ""));
    assert_eq!(app.typing_target().as_deref(), Some("a"), "typing stays on screen");
    let escape = Stroke { ctrl: false, alt: false, shift: false, key: KeyName::Escape };
    assert!(app.overlay_key(escape).is_none(), "Esc closes the card and goes on to the agent");
    assert!(app.peek.is_none());
    app.peek = Some(peek("b", ""));
    app.preview = Some("b".into());
    let _ = app.mouse(Surface::Preview, select(0, 0, false, false));
    assert_eq!(app.typing_target().as_deref(), Some("b"), "a click on the preview takes it");
    assert!(app.overlay_key(escape).is_some(), "and then Esc stays in the card");
}

#[test]
fn a_reply_being_written_keeps_the_hover_card() {
    let (mut app, _) = two_tabs();
    app.peek = Some(peek("b", "ya va"));
    app.preview = Some("b".into());
    let seq = app.peek_seq;
    let _ = app.update(Message::PeekExpire(seq));
    assert!(app.peek.is_some());
    if let Some(p) = app.peek.as_mut() {
        p.reply.clear();
    }
    let _ = app.update(Message::PeekExpire(seq));
    assert!(app.peek.is_none());
}

#[test]
fn only_a_button_moves_the_keyboard_to_a_pane() {
    let (mut app, _) = two_tabs();
    let first = app.focus;
    let (second, _) = app.panes.split(Axis::Vertical, first, Slot::default()).unwrap();
    let wheel = crate::scroll::Wheel { rows: 3.0, smooth: false, shift: false, cell: (0, 0) };
    let _ = app.mouse(Surface::Pane(second), Mouse::Wheel(wheel));
    assert_eq!(app.focus, first, "the wheel scrolls where the pointer is");
    let _ = app.mouse(Surface::Pane(second), select(0, 0, false, false));
    assert_eq!(app.focus, second);
}

#[test]
fn a_space_held_in_a_terminal_reaches_it_at_a_steady_pace_and_its_repeats_never_do() {
    let (mut app, fake) = two_tabs();
    app.space_every = std::time::Duration::ZERO;
    let space = || keyboard::Key::Named(keyboard::key::Named::Space);
    press(&mut app, space(), Some(" "), keyboard::Modifiers::empty());
    assert_eq!(fake.said(), ["input a  "], "the press goes at once");
    for _ in 0..4 {
        let _ = app.update(Message::Key(keyboard::Event::KeyPressed {
            key: space(),
            modified_key: space(),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: Some(" ".into()),
            repeat: true,
        }));
    }
    assert_eq!(fake.said().len(), 1, "the keyboard's repeats are dropped");
    let seq = app.voice_seq;
    let _ = app.update(Message::TermSpaceHold(seq));
    assert_eq!(fake.said().len(), 2, "a hold sends from its own thread");
    assert!(app.term_space.as_ref().is_some_and(|(_, _, r)| r.is_some()));
    let _ = app.update(Message::Key(keyboard::Event::KeyReleased {
        key: space(),
        modified_key: space(),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::empty(),
    }));
    assert!(app.term_space.is_none(), "letting go stops the spaces");
    let _ = app.update(Message::TermSpaceHold(seq));
    assert_eq!(fake.said().len(), 2, "a late hold check after release does nothing");
}

#[test]
fn a_key_typed_in_chat_mode_with_the_box_unfocused_lands_in_the_box() {
    let (mut app, _) = two_tabs();
    app.chats.entry("a".into()).or_default().on = true;
    press(&mut app, keyboard::Key::Character("h".into()), Some("h"), keyboard::Modifiers::empty());
    assert_eq!(app.chats["a"].draft.text().trim_end(), "h");
}

#[test]
fn the_session_list_is_dragged_wider_and_keeps_its_width() {
    let (mut app, _) = app();
    let _ = app.update(Message::SidebarDrag(true));
    let _ = app.update(Message::SidebarMove(544.0));
    assert_eq!(app.sidebar_width, 500.0);
    let _ = app.update(Message::SidebarMove(5000.0));
    assert_eq!(app.sidebar_width, SIDEBAR_MAX);
    let _ = app.update(Message::SidebarMove(10.0));
    assert_eq!(app.sidebar_width, SIDEBAR_MIN);
    let _ = app.update(Message::SidebarMove(544.0));
    let _ = app.update(Message::SidebarDrag(false));
    super::writes_done();
    let kept = crate::local::WindowRecord::read(&window_file(app.profile.as_deref()));
    assert_eq!(kept.sidebar, Some(500.0));
}

#[test]
fn an_osc_52_copy_reaches_the_clipboard_only_from_the_session_typed_into() {
    let (mut app, _) = two_tabs();
    assert!(app.copies_from("a"));
    assert!(!app.copies_from("b"), "a session in the background cannot write it");
    let _ = app.update(Message::Focus(false));
    assert!(!app.copies_from("a"), "nor any while the window is away");
}

#[test]
fn a_dragged_list_fits_small_windows_and_panel_mode_keeps_its_width() {
    assert_eq!(fit_sidebar(600.0, 1440.0), 600.0);
    assert_eq!(fit_sidebar(600.0, 900.0), 500.0, "the main area keeps 400 px");
    assert_eq!(fit_sidebar(600.0, 500.0), SIDEBAR_MIN, "never under the narrowest");
    let (mut app, _) = app();
    app.sidebar_width = 480.0;
    let _ = app.panel_enter(iced::window::Id::unique(), false, iced::Size::new(1400.0, 900.0));
    let ui = ui(&app);
    drop(ui);
    assert!(app.panel.is_some() && app.sidebar, "panel mode shows the list at its width");
    // A hidden list keeps its width for when it comes back.
    let _ = app.update(Message::Run(Action::ToggleSidebar));
    assert!(!app.sidebar);
    assert_eq!(app.sidebar_width, 480.0);
}

#[test]
fn a_program_that_asks_for_the_mouse_gets_clicks_and_shift_still_selects() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, "a");
    let pane = app.focus;
    feed(&app, "a", b"\x1b[?1000h\x1b[?1006h");
    let _ = app.mouse(Surface::Pane(pane), select(2, 4, false, false));
    let _ = app.mouse(Surface::Pane(pane), Mouse::Release { line: 2, col: 4 });
    assert_eq!(fake.said(), ["input a \x1b[<0;5;3M", "input a \x1b[<0;5;3m"]);
    let _ = app.mouse(Surface::Pane(pane), select(2, 4, true, false));
    assert_eq!(fake.said().len(), 2, "Shift selects instead");
}

#[test]
fn ctrl_click_opens_the_link_under_it_and_a_drag_past_the_edge_extends() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, "a");
    let pane = app.focus;
    feed(&app, "a", b"ver https://github.com/o/r/pull/7 ahora");
    let _ = app.mouse(Surface::Pane(pane), select(0, 10, false, true));
    let selected = app.attached["a"].screen.selection_text();
    assert!(selected.is_none(), "Ctrl+click opens, not selects");
    let _ = app.mouse(Surface::Pane(pane), select(0, 0, false, false));
    let _ = app.mouse(Surface::Pane(pane), Mouse::Drag { rows: -1, line: 0, col: 3 });
    assert_eq!(app.attached["a"].screen.selection_text().as_deref(), Some("ver"));
    assert!(fake.said().is_empty());
}

#[test]
fn shift_enter_is_a_line_break_and_focus_changes_are_reported_when_asked() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, "a");
    let enter = keyboard::Key::Named(Named::Enter);
    press(&mut app, enter, Some("\r"), keyboard::Modifiers::SHIFT);
    let line_break = String::from_utf8_lossy(shift_enter_bytes()).into_owned();
    assert_eq!(fake.said(), [format!("input a {line_break}")]);
    let _ = app.update(Message::Focus(false));
    assert_eq!(fake.said().len(), 1, "no report unless the program asked");
    feed(&app, "a", b"\x1b[?1004h");
    let _ = app.update(Message::Focus(false));
    let _ = app.update(Message::Focus(true));
    assert_eq!(&fake.said()[1..], ["input a \x1b[O", "input a \x1b[I"]);
}

#[test]
fn the_leader_gives_up_after_its_time_and_on_a_click() {
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    let leader = app.keymap.leader;
    let _ = app.keymap.press(leader);
    app.chord += 1;
    let _ = app.update(Message::LeaderTimeout(app.chord));
    assert!(app.keymap.pending().is_none());
    let _ = app.keymap.press(leader);
    let pane = app.focus;
    let _ = app.mouse(Surface::Pane(pane), select(0, 0, false, false));
    assert!(app.keymap.pending().is_none(), "a click cancels the chord");
}

#[test]
fn ctrl_equals_zooms_where_equals_is_shift_zero() {
    assert_eq!(chord_char(Some('0'), Some('=')), Some('='));
    assert_eq!(chord_char(Some('='), Some('+')), Some('+'));
    assert_eq!(chord_char(Some('a'), Some('A')), Some('a'));
    assert_eq!(chord_char(Some('3'), Some('#')), Some('#'));
    assert_eq!(chord_char(None, None), None);
}

#[test]
fn a_paste_goes_to_the_bottom_and_clears_the_selection() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, "a");
    let pane = app.focus;
    feed(&app, "a", b"uno dos");
    let _ = app.mouse(Surface::Pane(pane), select(0, 0, false, false));
    let _ = app.mouse(Surface::Pane(pane), Mouse::Extend { line: 0, col: 2, right: true });
    assert!(app.attached["a"].screen.selection_text().is_some());
    let _ = app.update(Message::Paste(Some("hola".into())));
    assert!(app.attached["a"].screen.selection_text().is_none());
    assert_eq!(fake.said(), ["input a hola"]);
    let _ = app.update(Message::PasteFiles("a".into(), vec![PathBuf::from("/x/y.txt")]));
    assert_eq!(fake.said().len(), 2, "a copied file is typed as its path");
}

#[test]
fn a_dropped_file_goes_to_the_pane_under_the_pointer() {
    let (mut app, _) = two_tabs();
    let first = app.focus;
    let (second, _) = app.panes.split(Axis::Vertical, first, Slot::default()).unwrap();
    let left = 44.0 + app.sidebar_width + 1.0;
    assert_eq!(app.pane_at(Point::new(left + 20.0, 200.0)), Some(first));
    assert_eq!(app.pane_at(Point::new(1400.0, 200.0)), Some(second));
    assert_eq!(app.pane_at(Point::new(10.0, 200.0)), None, "the sidebar is no pane");
}

#[test]
fn a_new_free_chat_asks_the_account_with_personal_chosen() {
    let (mut app, fake) = app();
    app.read_accounts = || vec!["personal".into(), "work".into()];
    let _ = app.update(Message::Ask(Ask::NewChat));
    let _ = app.update(Message::PromptInput("plan".into()));
    {
        let mut ui = ui(&app);
        assert!(ui.find("personal").is_ok() && ui.find("Cuenta").is_ok());
    }
    let _ = app.update(Message::PromptSubmit);
    assert_eq!(fake.said().last().map(String::as_str), Some("chat plan Some(\"personal\")"));

    let _ = app.update(Message::Ask(Ask::NewChat));
    let _ = app.update(Message::PromptInput("cliente".into()));
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("work").expect("the work account is offered");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    let _ = app.update(Message::PromptSubmit);
    assert_eq!(fake.said().last().map(String::as_str), Some("chat cliente Some(\"work\")"));

    let _ = app.update(Message::Ask(Ask::NewChat));
    assert_eq!(app.account, Some(0), "every new chat starts on the personal account");
}

#[test]
fn a_new_free_chat_with_one_account_asks_nothing() {
    let (mut app, fake) = app();
    let _ = app.update(Message::Ask(Ask::NewChat));
    let _ = app.update(Message::PromptInput("plan".into()));
    assert!(ui(&app).find("Cuenta").is_err());
    let _ = app.update(Message::PromptSubmit);
    assert_eq!(fake.said().last().map(String::as_str), Some("chat plan None"));
}

/// Two accounts, and a picker listing `/w/hangar` and its worktree `/w/hangar/fix`, whose
/// folder rules give `work`.
fn with_two_accounts() -> (App, Arc<Fake>) {
    let (mut app, fake) = app();
    app.read_accounts = || vec!["personal".into(), "work".into()];
    let wt = |path: &str, is_main| hangar_core::git::Worktree {
        path: PathBuf::from(path),
        branch: Some("main".into()),
        is_main,
    };
    app.slow.repos = vec![crate::dialogs::Repo {
        path: PathBuf::from("/w/hangar"),
        name: "hangar".into(),
        worktrees: vec![wt("/w/hangar", true), wt("/w/hangar/fix", false)],
    }];
    app.local.settings.repos = vec![PathBuf::from("/w/hangar")];
    let profiles = [("/w/hangar", "work"), ("/w/hangar/fix", "work")];
    let profiles = profiles.into_iter().map(|(f, p)| (PathBuf::from(f), p.to_string())).collect();
    let _ = app.update(Message::FolderProfiles(profiles));
    (app, fake)
}

fn click_label(app: &mut App, label: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.click(label).unwrap_or_else(|_| panic!("{label:?} is offered"));
        ui.into_messages().collect()
    };
    run(app, messages);
}

#[test]
fn a_new_session_in_a_folder_lights_its_folder_s_account_and_keeps_it_unless_changed() {
    let (mut app, fake) = with_two_accounts();
    let _ = app.update(Message::Run(Action::NewSession));
    assert!(ui(&app).find("Cuenta").is_ok(), "the picker offers the accounts");
    assert_eq!(app.lit_account(Some(std::path::Path::new("/w/hangar"))), Some(1), "work is lit");
    let _ = app.update(Message::PickerFirst);
    assert_eq!(fake.said().last().map(String::as_str), Some("new /w/hangar"));

    let _ = app.update(Message::Run(Action::NewSession));
    assert_eq!(app.account, None, "each box starts with no choice of his");
    click_label(&mut app, "personal");
    let _ = app.update(Message::PickerOpen(PathBuf::from("/w/hangar/fix")));
    assert_eq!(fake.said().last().map(String::as_str), Some("new /w/hangar/fix as personal"));
}

#[test]
fn a_new_worktree_takes_the_account_he_chose() {
    let (mut app, fake) = with_two_accounts();
    let _ = app.update(Message::Run(Action::NewWorktree));
    let _ = app.update(Message::WorktreeChoose(PathBuf::from("/w/hangar")));
    app.overlay = Overlay::None;
    let _ = app.update(Message::Run(Action::NewWorktree));
    assert!(ui(&app).find("Cuenta").is_ok(), "the worktree dialog offers the accounts");
    assert_eq!(app.lit_account(Some(std::path::Path::new("/w/hangar"))), Some(1));
    click_label(&mut app, "personal");
    let _ = app.update(Message::WorktreeName("ED-9".into()));
    let _ = app.update(Message::WorktreeChoose(PathBuf::from("/w/hangar")));
    assert_eq!(fake.asked(), ["worktree /w/hangar ED-9 as personal"]);

    let _ = app.update(Message::Ask(Ask::NewBranch(PathBuf::from("/w/hangar"))));
    assert!(ui(&app).find("Cuenta").is_ok(), "the branch box offers the accounts too");
    click_label(&mut app, "personal");
    let _ = app.update(Message::PromptInput("ED-10".into()));
    let _ = app.update(Message::PromptSubmit);
    assert_eq!(
        fake.asked().last().map(String::as_str),
        Some("worktree /w/hangar ED-10 as personal")
    );
}

#[test]
fn with_one_account_a_new_session_asks_nothing() {
    let (mut app, fake) = with_two_accounts();
    app.read_accounts = Vec::new;
    let _ = app.update(Message::Run(Action::NewSession));
    assert!(ui(&app).find("Cuenta").is_err());
    let _ = app.update(Message::PickerFirst);
    assert_eq!(fake.said().last().map(String::as_str), Some("new /w/hangar"));
}

#[test]
fn a_session_opens_again_on_another_account_from_its_menu() {
    let (mut app, fake) = two_tabs();
    app.read_accounts = || vec!["personal".into(), "work".into()];
    let _ = app.update(Message::FolderProfiles(
        [(PathBuf::from("/w/hangar/x"), "work".to_string())].into_iter().collect(),
    ));
    let _ = app.update(Message::Menu(Some("a".into())));
    click_label(&mut app, "Abrir con otra cuenta…");
    assert!(
        matches!(&app.overlay, Overlay::Prompt { ask: Ask::OtherAccount(id), .. } if id == "a")
    );
    assert!(ui(&app).find("Abrir tarea a con otra cuenta").is_ok());
    assert_eq!(
        app.lit_other(Some(std::path::Path::new("/w/hangar/x"))),
        Some(0),
        "personal, not work"
    );
    let _ = app.update(Message::PromptSubmit);
    assert_eq!(fake.said().last().map(String::as_str), Some("new /w/hangar/x as personal"));

    let _ = app.update(Message::Ask(Ask::OtherAccount("a".into())));
    click_label(&mut app, "work");
    let _ = app.update(Message::PromptInput("en work".into()));
    let _ = app.update(Message::PromptSubmit);
    assert_eq!(
        fake.said().last().map(String::as_str),
        Some("new /w/hangar/x named en work as work")
    );
}

#[test]
fn with_one_account_the_menu_s_other_account_says_so_and_opens_nothing() {
    let (mut app, fake) = two_tabs();
    let _ = app.update(Message::Ask(Ask::OtherAccount("a".into())));
    assert!(ui(&app).find(ONE_ACCOUNT).is_ok());
    let before = fake.said().len();
    let _ = app.update(Message::PromptSubmit);
    assert_eq!(fake.said().len(), before, "no session opens");
    assert!(matches!(app.overlay, Overlay::Prompt { .. }), "the box stays");
}

#[test]
fn a_box_with_typed_text_keeps_it_on_an_outside_click() {
    let (mut app, _) = app();
    app.overlay = Overlay::Prompt { ask: Ask::NewChat, text: "plan".into() };
    click_at(&mut app, 20.0, 880.0);
    assert!(matches!(&app.overlay, Overlay::Prompt { text, .. } if text == "plan"));
    app.overlay = Overlay::Palette { needle: String::new(), at: 0, actions: None };
    click_at(&mut app, 20.0, 880.0);
    assert!(matches!(app.overlay, Overlay::None), "Ctrl+K holds nothing typed to lose");
}

#[test]
fn the_list_holds_its_order_while_a_menu_is_open() {
    let (mut app, _) = two_tabs();
    let before = app.order.clone();
    app.menu = Some(CardMenu::on_card("a".into(), Point::ORIGIN));
    app.snapshot.sessions.reverse();
    app.snapshot.sessions[0].state = "needs-you".into();
    app.snapshot.sessions[0].attention = Some(0);
    app.reorder(false);
    assert_eq!(app.order, before);
}

#[test]
fn the_terminal_menu_opens_on_a_right_click_and_offers_copy_and_paste() {
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    let pane = app.focus;
    let _ = app.mouse(Surface::Pane(pane), Mouse::Context);
    assert_eq!(app.term_menu.as_ref().map(|(id, _)| id.as_str()), Some("a"));
    let mut ui = ui(&app);
    assert!(ui.find("Pegar").is_ok() && ui.find("Copiar").is_ok());
}

#[test]
fn resting_on_a_ctrl_k_result_previews_it_without_opening_it() {
    let (mut app, fake) = two_tabs();
    app.overlay = Overlay::Palette { needle: "tarea".into(), at: 0, actions: None };
    // Only the box names the sessions: no list beside it, no tabs behind it.
    app.sidebar = false;
    let focus = app.focus;
    if let Some(slot) = app.panes.get_mut(focus) {
        slot.session = None;
    }
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        let target = ui.find("tarea b").expect("the second session is listed");
        let at = iced_test::selector::Bounded::visible_bounds(&target).expect("on screen").center();
        ui.point_at(at);
        let moved = iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: at });
        let _ = ui.simulate([moved]);
        ui.into_messages().collect()
    };
    assert!(messages.iter().any(|m| matches!(m, Message::PaletteHover(_))));
    run(&mut app, messages);
    let Overlay::Palette { at, .. } = &app.overlay else { panic!("the box stays open") };
    let results = app.palette_results("tarea");
    let highlighted = quick::pick(&results[*at].0.key);
    assert_eq!(highlighted, Some(Pick::Session("b".into())));
    assert!(fake.said().iter().all(|s| !s.starts_with("new")), "nothing was opened");
    assert_eq!(app.preview.as_deref(), Some("b"), "the preview shows the highlighted session");
}
