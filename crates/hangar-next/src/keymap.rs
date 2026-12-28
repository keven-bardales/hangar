//! Every window action, the keys that reach it and the leader-key guide. The window asks the
//! keymap what a key press means before the terminal sees it: the `Ctrl+Shift` shortcuts, and
//! the leader chord (`Ctrl+.` unless `leader` in `config.json` names another) followed by
//! one or two letters, as `docs/client-improvements.md` item 4 describes.

/// What the window can be asked to do. Labels are the guide's words, in Spanish.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Bandeja,
    WhileAway,
    /// "Corridas": the tests and builds agents run through the machine's queue.
    Runs,
    /// "Conectar teléfono": the phone server, its pairing QR and the connected phones.
    Phone,
    SessionList,
    Context,
    Terminal,
    Conversation,
    Tree,
    Changes,
    Commits,
    Branch,
    OpenFile,
    SearchFiles,
    /// The find bar over the terminal's scrollback.
    FindInTerminal,
    /// Letters over every link on the terminal's screen; typing one opens it.
    LinkPicker,
    Pause,
    Unread,
    Rename,
    NewSession,
    DoNotDisturb,
    Palette,
    GoNeeds,
    GoPr,
    GoTicket,
    GoServer,
    SplitBeside,
    SplitBelow,
    FocusLeft,
    FocusDown,
    FocusUp,
    FocusRight,
    ClosePane,
    EqualPanes,
    ZoomPane,
    Copy,
    Paste,
    ToggleSidebar,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    PreviousSession,
    NextSession,
    ScrollPageUp,
    ScrollPageDown,
    /// "Quitar la vista y limpiar los filtros".
    ClearFilters,
    /// "◉ solo lo que te espera".
    AttentionMode,
    /// "Filtrar por proyecto": the list of projects, to show one of them or several.
    FilterProjects,
    /// "Abrir panel de filtros": "Opciones", driven with the keyboard.
    Filters,
    CloseSession,
    /// The session that was on screen before, like Alt+Tab.
    PreviousRecent,
    /// Opens the n-th card of the sidebar, 1 to 9.
    OpenCard(u8),
    NextTab,
    PreviousTab,
    /// "Nuevo worktree", choosing only the project.
    NewWorktree,
    /// "Nuevo chat libre".
    NewChat,
    /// The session list alone, at its width, and back.
    PanelMode,
    /// The bell's list.
    Notifications,
    FullScreen,
    /// The tab on screen goes, unless it is a terminal.
    CloseTab,
    /// "Abrir esta sesión en VS Code".
    OpenInCode,
    /// "☕": the machine stays awake with the lid closed.
    LidSwitch,
    /// The session's previous mode (terminal, conversation, code), and the one left by it.
    ModeBack,
    ModeForward,
    ModeTerminal,
    ModeChat,
    ModeCode,
    /// "Modo enfoque": only the session on screen.
    FocusMode,
    /// "Navegador": the browser the session's tools drive, live, in its pane, and back.
    BrowserView,
    /// The session's artifacts and documents, as a tab of its pane.
    Artifacts,
    /// Every session's pull requests, in the Pull requests tab of the session on screen.
    AllPrs,
    /// Another window of this profile, with its own filter and taskbar button.
    NewWindow,
    /// The letter on this window's icon and title.
    WindowLetter,
    /// The "Subagentes" sidebar of the conversation on screen.
    Subagents,
    /// "Abrir al lado": the tab on screen, in the side pane.
    OpenBeside,
    /// "Ajustes": the settings screen.
    Settings,
}

/// A key as the keymap sees it, whatever toolkit reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyName {
    /// A letter, digit or sign, lowercase.
    Char(char),
    Space,
    Escape,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Tab,
    Enter,
    /// A function key, `F(1)` to `F(12)`.
    F(u8),
    Insert,
    Other,
}

impl KeyName {
    /// The character the key types, when it is one this name can tell: a letter, with its
    /// case, a digit or sign without Shift, or a space.
    pub fn typed(self, shift: bool) -> Option<char> {
        match self {
            KeyName::Char(c) if c.is_alphabetic() && shift => c.to_uppercase().next(),
            KeyName::Char(c) if !shift || c.is_alphabetic() => Some(c),
            KeyName::Space => Some(' '),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: KeyName,
}

impl Stroke {
    const fn new(ctrl: bool, alt: bool, shift: bool, key: KeyName) -> Stroke {
        Stroke { ctrl, alt, shift, key }
    }

    /// Reads a chord written like `ctrl+space`, `alt+a` or `ctrl+shift+b`.
    pub fn parse(text: &str) -> Result<Stroke, String> {
        let mut stroke = Stroke::new(false, false, false, KeyName::Other);
        let parts: Vec<String> = text.split('+').map(|p| p.trim().to_lowercase()).collect();
        let Some((key, modifiers)) = parts.split_last() else {
            return Err(format!("{text:?} names no key"));
        };
        for modifier in modifiers {
            match modifier.as_str() {
                "ctrl" | "control" => stroke.ctrl = true,
                "alt" => stroke.alt = true,
                "shift" => stroke.shift = true,
                other => return Err(format!("{other:?} in {text:?} is not ctrl, alt or shift")),
            }
        }
        let mut chars = key.chars();
        stroke.key = match (key.as_str(), chars.next(), chars.next()) {
            ("space", ..) => KeyName::Space,
            (_, Some(c), None) if !c.is_whitespace() => KeyName::Char(c),
            _ => return Err(format!("{key:?} in {text:?} is not a key")),
        };
        if !stroke.ctrl && !stroke.alt {
            return Err(format!("{text:?} has no ctrl or alt, so it would eat typing"));
        }
        Ok(stroke)
    }
}

/// The leader when the config names none. `Ctrl+Space` is LazyVim's inside a terminal and
/// `Ctrl+A` is readline's and tmux's, so the default is a chord programs leave alone.
pub const DEFAULT_LEADER: Stroke = Stroke::new(true, false, false, KeyName::Char('.'));

/// A key under the leader: an action, or a group with keys of its own.
pub struct Entry {
    pub key: char,
    pub label: &'static str,
    pub target: Target,
}

pub enum Target {
    Action(Action),
    Group(&'static [Entry]),
}

const fn act(key: char, label: &'static str, action: Action) -> Entry {
    Entry { key, label, target: Target::Action(action) }
}

const PANES: &[Entry] = &[
    act('v', "dividir al lado", Action::SplitBeside),
    act('s', "dividir abajo", Action::SplitBelow),
    act('h', "panel a la izquierda", Action::FocusLeft),
    act('j', "panel de abajo", Action::FocusDown),
    act('k', "panel de arriba", Action::FocusUp),
    act('l', "panel a la derecha", Action::FocusRight),
    act('q', "cerrar el panel", Action::ClosePane),
    act('=', "tamaños iguales", Action::EqualPanes),
    act('z', "agrandar el panel", Action::ZoomPane),
    act('o', "abrir al lado", Action::OpenBeside),
];

const GO: &[Entry] = &[
    act('n', "la que te necesita", Action::GoNeeds),
    act('p', "el PR", Action::GoPr),
    act('t', "el ticket", Action::GoTicket),
    act('s', "el servidor local", Action::GoServer),
];

/// The keys after the leader, in the order the guide lists them.
pub const LEADER: &[Entry] = &[
    act('i', "bandeja", Action::Bandeja),
    act('m', "mientras no estabas", Action::WhileAway),
    act('x', "corridas", Action::Runs),
    act('s', "lista de sesiones", Action::SessionList),
    act('c', "contexto", Action::Context),
    act('t', "terminal", Action::Terminal),
    act('h', "conversación", Action::Conversation),
    act('e', "árbol", Action::Tree),
    act('d', "cambios", Action::Changes),
    act('l', "commits", Action::Commits),
    act('k', "rama", Action::Branch),
    act('f', "abrir archivo", Action::OpenFile),
    act('/', "buscar en la terminal", Action::FindInTerminal),
    act('o', "abrir un enlace", Action::LinkPicker),
    act('b', "buscar en los archivos", Action::SearchFiles),
    act('p', "pausar", Action::Pause),
    act('u', "sin leer", Action::Unread),
    act('r', "renombrar", Action::Rename),
    act('n', "nueva sesión", Action::NewSession),
    act('z', "no molestar", Action::DoNotDisturb),
    act('v', "navegador", Action::BrowserView),
    act('a', "artifacts", Action::Artifacts),
    act('y', "todos los pull requests", Action::AllPrs),
    act('j', "subagentes", Action::Subagents),
    Entry { key: 'w', label: "paneles", target: Target::Group(PANES) },
    Entry { key: 'g', label: "ir a", target: Target::Group(GO) },
];

const CTRL: bool = true;
const SHIFT: bool = true;

/// The direct shortcuts the GTK window has, kept as a second way in.
const DIRECT: &[(Stroke, Action)] = &[
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('c')), Action::Copy),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('v')), Action::Paste),
    (Stroke::new(CTRL, false, false, KeyName::Char('b')), Action::ToggleSidebar),
    (Stroke::new(CTRL, false, false, KeyName::Char('=')), Action::ZoomIn),
    // Where `=` is Shift+0, as on Latin American keyboards.
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('=')), Action::ZoomIn),
    (Stroke::new(CTRL, false, false, KeyName::Insert), Action::Copy),
    (Stroke::new(false, false, SHIFT, KeyName::Insert), Action::Paste),
    (Stroke::new(CTRL, false, false, KeyName::Char('+')), Action::ZoomIn),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('+')), Action::ZoomIn),
    (Stroke::new(CTRL, false, false, KeyName::Char('-')), Action::ZoomOut),
    (Stroke::new(CTRL, false, false, KeyName::Char('0')), Action::ZoomReset),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Up), Action::PreviousSession),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Down), Action::NextSession),
    (Stroke::new(false, false, SHIFT, KeyName::PageUp), Action::ScrollPageUp),
    (Stroke::new(false, false, SHIFT, KeyName::PageDown), Action::ScrollPageDown),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('h')), Action::Conversation),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('b')), Action::Tree),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('d')), Action::Changes),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('l')), Action::Commits),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('k')), Action::Branch),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('f')), Action::FindInTerminal),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('p')), Action::Pause),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('u')), Action::Unread),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('r')), Action::Rename),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('t')), Action::NewSession),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('a')), Action::GoNeeds),
    (Stroke::new(CTRL, false, false, KeyName::Char('k')), Action::Palette),
    // Ctrl+, opens the settings, as in VS Code and most editors.
    (Stroke::new(CTRL, false, false, KeyName::Char(',')), Action::Settings),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('x')), Action::ClearFilters),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('y')), Action::AttentionMode),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('w')), Action::CloseSession),
    (Stroke::new(CTRL, false, false, KeyName::Tab), Action::PreviousRecent),
    (Stroke::new(CTRL, false, false, KeyName::PageDown), Action::NextTab),
    (Stroke::new(CTRL, false, false, KeyName::PageUp), Action::PreviousTab),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('n')), Action::NewWorktree),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('m')), Action::PanelMode),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('i')), Action::Notifications),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('e')), Action::OpenInCode),
    (Stroke::new(false, false, false, KeyName::F(11)), Action::FullScreen),
    // F6 moves between a window's parts, as in most desktop programs: the session list.
    (Stroke::new(false, false, false, KeyName::F(6)), Action::SessionList),
    (Stroke::new(CTRL, false, false, KeyName::Char('w')), Action::CloseTab),
    // Two panes side by side, as VS Code splits its editor.
    (Stroke::new(CTRL, false, false, KeyName::Char('\\')), Action::SplitBeside),
    // The GTK window's file picker. The code view keeps both for its own palette and symbols.
    (Stroke::new(false, false, false, KeyName::F(1)), Action::OpenFile),
    (Stroke::new(CTRL, false, SHIFT, KeyName::Char('o')), Action::OpenFile),
];

/// Keys the code view keeps for itself, as VS Code has them: F1 opens its command palette and
/// Ctrl+Shift+O the file's symbols. Outside it they open the file picker.
pub fn code_view_keeps(stroke: Stroke) -> bool {
    stroke == Stroke::new(false, false, false, KeyName::F(1))
        || stroke == Stroke::new(CTRL, false, SHIFT, KeyName::Char('o'))
}

/// What a key press turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Not the window's: it goes to the terminal.
    Pass,
    Run(Action),
    /// A chord is under way; the guide shows the keys of this level.
    Wait,
    /// The chord ended on a key that means nothing; the key is swallowed.
    Cancel,
}

pub struct Keymap {
    pub leader: Stroke,
    /// The letters typed since the leader, `None` when no chord is under way.
    pending: Option<Vec<char>>,
}

impl Keymap {
    pub fn new(leader: Stroke) -> Keymap {
        Keymap { leader, pending: None }
    }

    /// Drops a chord under way, after its time ran out or a click.
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn pending(&self) -> Option<&[char]> {
        self.pending.as_deref()
    }

    /// The entries of the level the chord is on, for the guide.
    pub fn level(&self) -> Option<&'static [Entry]> {
        let mut entries = LEADER;
        for key in self.pending.as_deref()? {
            match entries.iter().find(|e| e.key == *key).map(|e| &e.target) {
                Some(Target::Group(group)) => entries = group,
                _ => return None,
            }
        }
        Some(entries)
    }

    pub fn press(&mut self, stroke: Stroke) -> Outcome {
        if self.pending.is_none() {
            if stroke == self.leader {
                self.pending = Some(Vec::new());
                return Outcome::Wait;
            }
            return match DIRECT.iter().find(|(s, _)| *s == stroke) {
                Some((_, action)) => Outcome::Run(*action),
                None => Outcome::Pass,
            };
        }
        if stroke == self.leader && self.pending.as_ref().is_some_and(Vec::is_empty) {
            self.pending = None;
            return Outcome::Run(Action::Palette);
        }
        // The leader then a digit opens that card, from a terminal too.
        if self.pending.as_ref().is_some_and(Vec::is_empty)
            && let Some(n) = digit(stroke, false)
        {
            self.pending = None;
            return Outcome::Run(Action::OpenCard(n));
        }
        let level = self.level();
        let key = match stroke.key {
            KeyName::Char(c) if !stroke.ctrl && !stroke.alt => c,
            _ => {
                self.pending = None;
                return Outcome::Cancel;
            }
        };
        match level.and_then(|entries| entries.iter().find(|e| e.key == key)).map(|e| &e.target) {
            Some(Target::Group(_)) => {
                if let Some(path) = &mut self.pending {
                    path.push(key);
                }
                Outcome::Wait
            }
            Some(Target::Action(action)) => {
                self.pending = None;
                Outcome::Run(*action)
            }
            None => {
                self.pending = None;
                Outcome::Cancel
            }
        }
    }
}

/// The digit 1 to 9 of a stroke, with Alt held when `alt` says so and nothing else held.
fn digit(stroke: Stroke, alt: bool) -> Option<u8> {
    match stroke.key {
        KeyName::Char(c @ '1'..='9') if stroke.alt == alt && !stroke.ctrl => Some(c as u8 - b'0'),
        _ => None,
    }
}

/// Alt+1 to Alt+9 open a card only where no terminal has the keyboard (the session list, chat
/// mode), since readline and Claude Code read Alt+digit as a count.
pub fn card_key(stroke: Stroke) -> Option<u8> {
    digit(stroke, true)
}

/// The leader `leader` in a `config.json` names, or the default when it names none or one
/// that does not parse. A bad value is reported once, so a typo is not silent.
pub fn leader_from_config(config: &str) -> Stroke {
    let value: Option<String> = serde_json::from_str::<serde_json::Value>(config)
        .ok()
        .and_then(|v| v.get("leader").and_then(|l| l.as_str()).map(String::from));
    match value.as_deref().map(Stroke::parse) {
        Some(Ok(stroke)) => stroke,
        Some(Err(e)) => {
            eprintln!("hangar-next: leader in config.json: {e}; using ctrl+.");
            DEFAULT_LEADER
        }
        None => DEFAULT_LEADER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: char) -> Stroke {
        Stroke::new(false, false, false, KeyName::Char(c))
    }

    #[test]
    fn the_leader_then_a_letter_runs_its_action_and_groups_go_one_level_down() {
        let mut keymap = Keymap::new(DEFAULT_LEADER);
        assert_eq!(keymap.press(DEFAULT_LEADER), Outcome::Wait);
        assert_eq!(keymap.level().map(|l| l[0].label), Some("bandeja"));
        assert_eq!(keymap.press(key('i')), Outcome::Run(Action::Bandeja));
        assert_eq!(keymap.pending(), None);
        keymap.press(DEFAULT_LEADER);
        assert_eq!(keymap.press(key('w')), Outcome::Wait);
        assert_eq!(keymap.level().map(|l| l[0].label), Some("dividir al lado"));
        assert_eq!(keymap.press(key('v')), Outcome::Run(Action::SplitBeside));
        keymap.press(DEFAULT_LEADER);
        keymap.press(key('g'));
        assert_eq!(keymap.press(key('n')), Outcome::Run(Action::GoNeeds));
    }

    #[test]
    fn the_leader_twice_opens_the_palette_and_unknown_keys_cancel() {
        let mut keymap = Keymap::new(DEFAULT_LEADER);
        keymap.press(DEFAULT_LEADER);
        assert_eq!(keymap.press(DEFAULT_LEADER), Outcome::Run(Action::Palette));
        keymap.press(DEFAULT_LEADER);
        // A digit opens a card (bug 14), so the unknown key is a letter no entry has.
        assert_eq!(keymap.press(key('q')), Outcome::Cancel);
        assert_eq!(keymap.pending(), None);
        keymap.press(DEFAULT_LEADER);
        let escape = Stroke::new(false, false, false, KeyName::Escape);
        assert_eq!(keymap.press(escape), Outcome::Cancel);
        assert_eq!(keymap.press(key('i')), Outcome::Pass, "typing goes to the terminal again");
    }

    #[test]
    fn ctrl_shift_shortcuts_still_work_without_the_leader() {
        let mut keymap = Keymap::new(DEFAULT_LEADER);
        let copy = Stroke::new(true, false, true, KeyName::Char('c'));
        assert_eq!(keymap.press(copy), Outcome::Run(Action::Copy));
        let ctrl_c = Stroke::new(true, false, false, KeyName::Char('c'));
        assert_eq!(keymap.press(ctrl_c), Outcome::Pass, "Ctrl+C belongs to the program");
        let altgr = Stroke::new(true, true, false, KeyName::Char('q'));
        assert_eq!(keymap.press(altgr), Outcome::Pass);
        let alt_3 = Stroke::new(false, true, false, KeyName::Char('3'));
        assert_eq!(keymap.press(alt_3), Outcome::Pass, "Alt+3 is readline's in a terminal");
        assert_eq!(card_key(alt_3), Some(3));
        assert_eq!(keymap.press(DEFAULT_LEADER), Outcome::Wait);
        assert_eq!(keymap.press(key('3')), Outcome::Run(Action::OpenCard(3)));
        assert_eq!(keymap.press(DEFAULT_LEADER), Outcome::Wait);
        assert_eq!(keymap.press(key('/')), Outcome::Run(Action::FindInTerminal));
        assert_eq!(keymap.press(DEFAULT_LEADER), Outcome::Wait);
        assert_eq!(keymap.press(key('v')), Outcome::Run(Action::BrowserView));
        assert_eq!(keymap.press(DEFAULT_LEADER), Outcome::Wait);
        assert_eq!(keymap.press(key('j')), Outcome::Run(Action::Subagents));
        let ctrl_tab = Stroke::new(true, false, false, KeyName::Tab);
        assert_eq!(keymap.press(ctrl_tab), Outcome::Run(Action::PreviousRecent));
        let ctrl_shift_x = Stroke::new(true, false, true, KeyName::Char('x'));
        assert_eq!(keymap.press(ctrl_shift_x), Outcome::Run(Action::ClearFilters));
    }

    #[test]
    fn the_window_shortcuts_of_the_gtk_window_reach_their_actions() {
        let mut keymap = Keymap::new(DEFAULT_LEADER);
        let ctrl_shift = |c| Stroke::new(true, false, true, KeyName::Char(c));
        for (c, action) in [
            ('n', Action::NewWorktree),
            ('m', Action::PanelMode),
            ('i', Action::Notifications),
            ('e', Action::OpenInCode),
            ('t', Action::NewSession),
            ('u', Action::Unread),
            ('y', Action::AttentionMode),
            ('a', Action::GoNeeds),
        ] {
            assert_eq!(keymap.press(ctrl_shift(c)), Outcome::Run(action), "Ctrl+Shift+{c}");
        }
        let f11 = Stroke::new(false, false, false, KeyName::F(11));
        assert_eq!(keymap.press(f11), Outcome::Run(Action::FullScreen));
        let ctrl_w = Stroke::new(true, false, false, KeyName::Char('w'));
        assert_eq!(keymap.press(ctrl_w), Outcome::Run(Action::CloseTab));
        let ctrl_insert = Stroke::new(true, false, false, KeyName::Insert);
        assert_eq!(keymap.press(ctrl_insert), Outcome::Run(Action::Copy));
        let shift_insert = Stroke::new(false, false, true, KeyName::Insert);
        assert_eq!(keymap.press(shift_insert), Outcome::Run(Action::Paste));
        let latin_equals = Stroke::new(true, false, true, KeyName::Char('='));
        assert_eq!(keymap.press(latin_equals), Outcome::Run(Action::ZoomIn));
        keymap.press(DEFAULT_LEADER);
        keymap.cancel();
        assert_eq!(
            keymap.press(Stroke::new(false, false, false, KeyName::Char('i'))),
            Outcome::Pass
        );
        let f5 = Stroke::new(false, false, false, KeyName::F(5));
        assert_eq!(keymap.press(f5), Outcome::Pass, "other function keys reach the program");
    }

    #[test]
    fn the_leader_is_configurable_and_a_bad_one_falls_back() {
        let ctrl_a = Stroke::new(true, false, false, KeyName::Char('a'));
        assert_eq!(Stroke::parse("Ctrl+A"), Ok(ctrl_a));
        assert_eq!(Stroke::parse("ctrl + ."), Ok(DEFAULT_LEADER));
        let space = Stroke::new(true, false, false, KeyName::Space);
        assert_eq!(Stroke::parse("ctrl+space"), Ok(space));
        assert!(Stroke::parse("a").is_err(), "a bare letter would eat typing");
        assert!(Stroke::parse("hyper+a").is_err());
        assert!(leader_from_config(r#"{"leader": "alt+space"}"#).alt);
        assert_eq!(leader_from_config(r#"{"leader": "nonsense"}"#), DEFAULT_LEADER);
        assert_eq!(leader_from_config("{}"), DEFAULT_LEADER);
        let mut keymap = Keymap::new(ctrl_a);
        assert_eq!(keymap.press(DEFAULT_LEADER), Outcome::Pass);
        assert_eq!(keymap.press(ctrl_a), Outcome::Wait);
    }

    #[test]
    fn every_level_has_distinct_keys() {
        fn check(entries: &[Entry]) {
            for (i, e) in entries.iter().enumerate() {
                assert!(entries[i + 1..].iter().all(|o| o.key != e.key), "{} twice", e.key);
                if let Target::Group(group) = e.target {
                    check(group);
                }
            }
        }
        check(LEADER);
    }
}
