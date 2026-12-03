//! The window's side of terminal links, the find bar and pointer reports: what the pointer is
//! over, what Ctrl+click opens, what the find bar searched and what a program that asked for
//! the mouse hears while a button is held.

use std::path::PathBuf;

use alacritty_terminal::term::TermMode;
use hangar_core::terminal::keys::{self, Mods, MouseKind};
use iced::Task;

use super::links::{self, Target};
use super::search::{self, Find};
use crate::app::{App, Message, background, later};
use crate::keymap::{KeyName, Stroke};
use crate::screen::{Segment, word_segments};
use crate::terminal_view::{Marks, Surface};

/// How long the pointer rests on a link before its tooltip shows, as every tooltip waits.
pub const TIP_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// The folder an OSC 7 path names: `/C:/x` is `C:/x` on Windows.
pub fn shell_folder(path: &str) -> &str {
    let drive = path.as_bytes().get(2) == Some(&b':') && path.starts_with('/');
    if drive { &path[1..] } else { path }
}

/// How long a pane's tab and header show a program's bell.
pub const BELL_FLASH: std::time::Duration = std::time::Duration::from_millis(400);

impl App {
    /// A program rang the bell: its tab and header flash briefly, unless its terminal has the
    /// keyboard, where the person already sees it. The bell is silent.
    pub(crate) fn bell(&mut self, session: String) -> Task<Message> {
        if self.window_focused && self.typing_target().as_deref() == Some(session.as_str()) {
            return Task::none();
        }
        self.term.bell_seq += 1;
        let seq = self.term.bell_seq;
        self.term.bells.insert(session.clone(), seq);
        later(BELL_FLASH, Message::BellEnd(session, seq))
    }

    pub(crate) fn bell_end(&mut self, session: &str, seq: u64) {
        if self.term.bells.get(session) == Some(&seq) {
            self.term.bells.remove(session);
        }
    }

    /// Whether a session's bell is showing.
    pub(crate) fn ringing(&self, session: &str) -> bool {
        self.term.bells.contains_key(session)
    }
}

/// The longest the find bar's matches lag behind streaming output.
const REFIND: std::time::Duration = std::time::Duration::from_millis(250);

/// The link under the pointer while Ctrl is held.
#[derive(Clone, Debug, PartialEq)]
pub struct Hover {
    pub session: String,
    pub surface: Surface,
    pub cell: (usize, usize),
    pub segments: Vec<Segment>,
    pub target: Target,
    /// The pointer stayed long enough for the tooltip.
    pub tip: bool,
}

/// The find bar's buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindDo {
    /// The previous match (up) or the next.
    Step(bool),
    Case,
    Regex,
    Close,
    /// A click on the bar gives it the keyboard.
    Focus,
}

impl App {
    /// The link at a cell of a session's view: an OSC 8 link, a web address, or a path that
    /// exists. Paths not checked yet come back to be looked up off this thread.
    pub(crate) fn link_at(
        &self,
        id: &str,
        line: usize,
        col: usize,
    ) -> (Option<(Target, Vec<Segment>)>, Vec<PathBuf>) {
        let Some(attached) = self.attached.get(id) else { return (None, Vec::new()) };
        let screen = &attached.screen;
        if let Some((uri, segments)) = screen.hyperlink_at(line, col) {
            return (Some((links::osc8(&uri), segments)), Vec::new());
        }
        let Some(word) = screen.word_at(line, col) else { return (None, Vec::new()) };
        let Some(found) = links::find(&word.text, word.at) else { return (None, Vec::new()) };
        let (offset, rows) = screen.window();
        let segments = word_segments(&word, found.start, found.end, offset, rows);
        let Target::File { path, line, col } = found.target else {
            return (Some((found.target, segments)), Vec::new());
        };
        // After a `cd` the shell's own folder, when it says it with OSC 7.
        let folder = match screen.cwd() {
            Some(cwd) => PathBuf::from(shell_folder(&cwd)),
            None => self.session(id).map(|s| s.folder.clone()).unwrap_or_default(),
        };
        let home = hangar_core::config::home();
        let path = links::resolve(&path, &folder, Some(home.as_path()), cfg!(windows));
        // A shell's folder can be a share too (OSC 7); checking a file there leaks credentials.
        if hangar_core::links::remote(&path) {
            let refused = Target::Refused(path.to_string_lossy().into_owned());
            return (Some((refused, segments)), Vec::new());
        }
        match self.exists.get(&path) {
            Some(true) => (Some((Target::File { path, line, col }, segments)), Vec::new()),
            Some(false) => (None, Vec::new()),
            None => (None, vec![path]),
        }
    }

    /// The pointer reached a cell: a link to underline while Ctrl is held, and a motion report
    /// for a program that asked for every motion.
    pub(crate) fn hover(
        &mut self,
        surface: Surface,
        id: &str,
        cell: (usize, usize),
        ctrl: bool,
    ) -> Task<Message> {
        let mode = self.attached.get(id).map(|a| a.screen.mode()).unwrap_or_default();
        if mode.contains(TermMode::MOUSE_MOTION) && !ctrl && self.up() {
            let sgr = mode.contains(TermMode::SGR_MOUSE);
            // Button 3 is "none": the pointer moved with no button held.
            let bytes = keys::mouse(MouseKind::Motion, 3, Mods::default(), cell.1, cell.0, sgr);
            if let Some(bytes) = bytes {
                self.send(|l| l.input(id, &bytes));
            }
        }
        self.hover_at = ctrl.then(|| (surface, id.to_string(), cell));
        if !ctrl {
            self.hover_link = None;
            return Task::none();
        }
        let (found, unchecked) = self.link_at(id, cell.0, cell.1);
        let same = self.hover_link.as_ref().is_some_and(|h| {
            h.session == id
                && found.as_ref().is_some_and(|(t, s)| *t == h.target && *s == h.segments)
        });
        let mut tasks = Vec::new();
        if !unchecked.is_empty() {
            tasks.push(background(move || Message::PathsChecked(super::check(unchecked))));
        }
        if same {
            if let Some(h) = self.hover_link.as_mut() {
                h.cell = cell;
            }
            return Task::batch(tasks);
        }
        self.hover_link = found.map(|(target, segments)| Hover {
            session: id.to_string(),
            surface,
            cell,
            segments,
            target,
            tip: false,
        });
        if self.hover_link.is_some() {
            self.link_seq += 1;
            tasks.push(later(TIP_DELAY, Message::LinkTip(self.link_seq)));
        }
        Task::batch(tasks)
    }

    /// Paths came back from the disk: the link under a still pointer may be one of them.
    pub(crate) fn paths_checked(&mut self, checked: Vec<(PathBuf, bool)>) -> Task<Message> {
        self.exists.learn(checked);
        match self.hover_at.clone() {
            Some((surface, id, cell)) if self.hover_link.is_none() => {
                self.hover(surface, &id, cell, true)
            }
            _ => Task::none(),
        }
    }

    /// Ctrl+click: opens the link at a cell, and says whether there was one, so the click does
    /// not also select or reach the program.
    pub(crate) fn open_link_at(
        &mut self,
        id: &str,
        line: usize,
        col: usize,
        vscode: bool,
    ) -> Option<Task<Message>> {
        let (found, unchecked) = self.link_at(id, line, col);
        let found = match found {
            Some(found) => Some(found),
            // A path never hovered is looked up now: a click may wait on the disk.
            None if !unchecked.is_empty() => {
                self.exists.learn(super::check(unchecked));
                self.link_at(id, line, col).0
            }
            None => None,
        };
        let (target, _) = found?;
        Some(self.open_term_link(target, Some(id), vscode))
    }

    /// Opens a terminal link of `session`: a file in its code view, or in VS Code when `vscode`.
    pub(crate) fn open_term_link(
        &mut self,
        target: Target,
        session: Option<&str>,
        vscode: bool,
    ) -> Task<Message> {
        match target {
            Target::Web(url) => return Task::done(Message::OpenUrl(url)),
            Target::File { path, line, col } => {
                return self.open_file(session, &path, line, col, vscode);
            }
            Target::Refused(uri) => {
                self.set_notice(format!("Hangar no abre enlaces como {uri}"));
            }
        }
        Task::none()
    }

    /// The marks drawn over a terminal: the hovered link, the find bar's matches and their
    /// places on the scrollbar, and the part of a row a touchpad has scrolled.
    pub(crate) fn term_marks(&self, surface: Surface, id: &str) -> Marks {
        let mut marks = Marks::default();
        let Some(attached) = self.attached.get(id) else { return marks };
        if let Some(h) =
            self.hover_link.as_ref().filter(|h| h.session == id && h.surface == surface)
        {
            marks.link = h.segments.clone();
        }
        let mode = attached.screen.mode();
        marks.motion = mode.contains(TermMode::MOUSE_MOTION);
        marks.glide = crate::scroll::glides(mode, false);
        marks.glide_shifted = crate::scroll::glides(mode, true);
        if surface != Surface::Preview {
            marks.labels = self.picker_labels(id);
            marks.commands = attached.screen.prompt_places();
        }
        if surface != Surface::Preview {
            let part = attached.scroller.part(mode);
            let view = &attached.view;
            let shows =
                (part > 0.0 && view.above.is_some()) || (part < 0.0 && view.below.is_some());
            if shows {
                marks.shift = part * self.metrics.cell_h;
            }
        }
        let Some(find) = self.find.as_ref().filter(|f| f.session == id) else { return marks };
        let view = &attached.view;
        let total = (view.history + view.rows.len()).max(1) as f32;
        let place = |line: i32| (line + view.history as i32) as f32 / total;
        let (offset, rows) = attached.screen.window();
        let cols = view.rows.first().map_or(0, Vec::len);
        for (i, found) in find.matches.iter().enumerate() {
            let segments = crate::screen::spans(found, offset, rows, cols);
            if find.current == Some(i) {
                marks.current = segments;
                marks.bar_current = Some(place(found.start().line.0));
            } else {
                marks.found.extend(segments);
                marks.bar.push(place(found.start().line.0));
            }
        }
        marks
    }

    /// Ctrl+Shift+F or the leader then `/`: the find bar over the terminal with the keyboard.
    pub(crate) fn find_open(&mut self) -> Task<Message> {
        let Some(id) = self.typing_target() else { return Task::none() };
        match self.find.as_mut() {
            Some(find) if find.session == id => find.keys = true,
            _ => self.find = Some(Find::new(id)),
        }
        Task::none()
    }

    /// A key while the find bar has the keyboard; `None` lets chords go on to the keymap.
    pub(crate) fn find_key(
        &mut self,
        stroke: Stroke,
        text: Option<&str>,
        backspace: bool,
    ) -> Option<Task<Message>> {
        let find = self.find.as_mut().filter(|f| f.keys)?;
        match stroke.key {
            KeyName::Escape => return Some(self.find_do(FindDo::Close)),
            KeyName::Enter => return Some(self.find_do(FindDo::Step(!stroke.shift))),
            _ if backspace => {
                find.query.pop();
            }
            _ if stroke.ctrl || stroke.alt => return None,
            _ => match text.filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) {
                Some(typed) => find.query.push_str(typed),
                // Arrows and the like do nothing here, and never reach the terminal.
                None => return Some(Task::none()),
            },
        }
        find.seq += 1;
        Some(later(search::DEBOUNCE, Message::FindRun(find.seq)))
    }

    /// The debounce ran out: searches the scrollback if nothing was typed since, and shows the
    /// newest match.
    pub(crate) fn find_run(&mut self, seq: u64) {
        let Some(find) = self.find.as_mut().filter(|f| f.seq == seq) else { return };
        let Some(attached) = self.attached.get(&find.session) else { return };
        match find.pattern() {
            Some(pattern) => find.found(attached.screen.find(&pattern)),
            None => find.found(Ok(Vec::new())),
        }
        find.searched = Some(std::time::Instant::now());
        if let Some(at) = find.current.and_then(|i| find.matches.get(i)) {
            attached.screen.reveal(at.start().line);
        }
        self.refresh();
    }

    pub(crate) fn find_do(&mut self, what: FindDo) -> Task<Message> {
        let Some(find) = self.find.as_mut() else { return Task::none() };
        match what {
            FindDo::Close => {
                let id = find.session.clone();
                self.find = None;
                if let Some(attached) = self.attached.get(&id) {
                    attached.screen.scroll_to_bottom();
                }
                self.refresh();
                return Task::none();
            }
            FindDo::Focus => find.keys = true,
            FindDo::Step(up) => {
                let at = find.step(up).map(|m| m.start().line);
                if let (Some(line), Some(attached)) = (at, self.attached.get(&find.session)) {
                    attached.screen.reveal(line);
                }
                self.refresh();
                return Task::none();
            }
            FindDo::Case | FindDo::Regex => {
                if what == FindDo::Case {
                    find.case = !find.case;
                } else {
                    find.regex = !find.regex;
                }
                find.seq += 1;
                let seq = find.seq;
                self.find_run(seq);
            }
        }
        Task::none()
    }

    /// New output moved the text: the hovered link and the find bar's matches follow it. The
    /// scrollback is searched again at most every [`REFIND`], since output can stream.
    pub(crate) fn terminals_changed(&mut self, changed: &[String]) {
        if let Some((surface, id, cell)) = self.hover_at.clone()
            && changed.contains(&id)
            && let Some(old) = self.hover_link.clone()
        {
            self.hover_link = self.link_at(&id, cell.0, cell.1).0.map(|(target, segments)| {
                let tip = old.tip && old.target == target;
                Hover { session: id.clone(), surface, cell, segments, target, tip }
            });
        }
        if let Some(find) = self.find.as_mut().filter(|f| changed.contains(&f.session)) {
            find.stale = true;
        }
    }

    /// Searches new output again, on a worker, at most every [`REFIND`] and one search at a
    /// time, so streaming output never waits on a scan of the whole scrollback.
    pub(crate) fn refind(&mut self) -> Task<Message> {
        let Some(find) = self.find.as_mut() else { return Task::none() };
        let due = !find.searched.is_some_and(|at| at.elapsed() < REFIND);
        if !find.stale || find.searching || !due {
            return Task::none();
        }
        let (Some(pattern), Some(attached)) = (find.pattern(), self.attached.get(&find.session))
        else {
            return Task::none();
        };
        find.stale = false;
        find.searching = true;
        let (seq, searcher) = (find.seq, attached.screen.searcher());
        background(move || Message::FindFound(seq, searcher.find(&pattern)))
    }

    /// What a worker found in new output; a query typed since makes it stale.
    pub(crate) fn find_found(
        &mut self,
        seq: u64,
        found: Result<Vec<crate::screen::Found>, String>,
    ) {
        let Some(find) = self.find.as_mut() else { return };
        find.searching = false;
        if find.seq != seq {
            return;
        }
        let current = find.current;
        find.found(found);
        find.searched = Some(std::time::Instant::now());
        // The same match stays current: new output only adds matches after it.
        if let Some(at) = current {
            let count = find.matches.len();
            find.current = (count > 0).then(|| at.min(count - 1));
        }
    }

    /// A drag while a program has the mouse: the program hears the motion with the button held
    /// when it asked for drags (Claude Code selects text in its prompt this way).
    pub(crate) fn drag_report(&mut self, id: &str, line: usize, col: usize) {
        let mode = self.attached.get(id).map(|a| a.screen.mode()).unwrap_or_default();
        if !mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) || !self.up() {
            return;
        }
        if self.reported_at == Some((line, col)) {
            return;
        }
        self.reported_at = Some((line, col));
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        if let Some(bytes) = keys::mouse(MouseKind::Motion, 0, Mods::default(), col, line, sgr) {
            self.send(|l| l.input(id, &bytes));
        }
    }
}
