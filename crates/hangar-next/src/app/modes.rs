//! One mode per session, its terminal, its conversation or its code, with a history to go
//! back and forward through like a browser, and the focus mode that leaves only the session.
//!
//! The mode is read from the two flags the conversation and the code view already keep
//! (`chats[id].on`, `ides.on(id)`), so every way in (a key, a button, a link that opens a
//! file) moves the history the same way: [`App::update`] compares the mode before and after
//! each message.

use std::collections::HashMap;
use std::path::Path;

use iced::Task;
use iced::keyboard::{self, key::Named};

use super::panes::View;
use super::{App, Message, write_later};
use crate::keymap::Action;

/// How many earlier modes a session remembers.
const KEPT: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Terminal,
    Chat,
    Code,
}

impl Mode {
    /// The mode's name as the "Volver a …" tooltip says it.
    pub fn named(self) -> &'static str {
        match self {
            Mode::Terminal => "la terminal",
            Mode::Chat => "la conversación",
            Mode::Code => "el código",
        }
    }
}

/// A session's earlier and later views (its tabs: terminal, conversation, code, a review).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    back: Vec<View>,
    forward: Vec<View>,
}

impl History {
    /// The session went from `from` to another mode by itself: a new step, so the modes that
    /// were ahead are gone.
    pub fn moved(&mut self, from: View) {
        self.back.push(from);
        if self.back.len() > KEPT {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// The mode before `now`, which goes ahead of it.
    pub fn back(&mut self, now: View) -> Option<View> {
        let to = self.back.pop()?;
        self.forward.push(now);
        Some(to)
    }

    /// The mode `now` was left for by going back.
    pub fn forward(&mut self, now: View) -> Option<View> {
        let to = self.forward.pop()?;
        self.back.push(now);
        Some(to)
    }

    /// Where going back would land.
    pub fn previous(&self) -> Option<&View> {
        self.back.last()
    }
}

/// The keys that change the mode, read before the code view or a terminal gets the key:
/// Alt+Left and Alt+Right go back and forward, Ctrl+1, 2 and 3 pick a mode, Ctrl+Shift+Z is
/// the focus mode.
pub fn mode_key(event: &keyboard::Event) -> Option<Action> {
    let keyboard::Event::KeyPressed { key, modifiers, .. } = event else { return None };
    let (ctrl, alt, shift) = (modifiers.control(), modifiers.alt(), modifiers.shift());
    match key.as_ref() {
        keyboard::Key::Named(Named::ArrowLeft) if alt && !ctrl && !shift => Some(Action::ModeBack),
        keyboard::Key::Named(Named::ArrowRight) if alt && !ctrl && !shift => {
            Some(Action::ModeForward)
        }
        keyboard::Key::Character(c) if ctrl && !alt && !shift => match c {
            "1" => Some(Action::ModeTerminal),
            "2" => Some(Action::ModeChat),
            "3" => Some(Action::ModeCode),
            _ => None,
        },
        keyboard::Key::Character(c) if ctrl && shift && !alt && c.eq_ignore_ascii_case("z") => {
            Some(Action::FocusMode)
        }
        _ => None,
    }
}

/// The modes kept between starts: the code view, and the terminal for a session he moved off
/// its conversation, since a Claude Code session opens as its conversation otherwise.
pub fn read_saved(file: &Path) -> HashMap<String, Mode> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

impl App {
    /// The mode a session shows now.
    pub(super) fn mode_of(&self, id: &str) -> Mode {
        if self.ides.on(id) {
            Mode::Code
        } else if self.chat_on(id) {
            Mode::Chat
        } else {
            Mode::Terminal
        }
    }

    /// Puts a session in `mode` without touching its history.
    pub(super) fn set_mode(&mut self, id: &str, mode: Mode) -> Task<Message> {
        let chat = self.chat_on(id);
        let mut tasks = Vec::new();
        match mode {
            Mode::Terminal | Mode::Chat => {
                self.ides.hide(id);
                if chat != (mode == Mode::Chat) {
                    let session = self.chats.entry(id.to_string()).or_default();
                    session.on = mode == Mode::Chat;
                    let on = session.on;
                    self.send(|l| l.set_chatting(id, on));
                    if on {
                        self.restore_draft(id);
                    }
                }
                if mode == Mode::Chat {
                    tasks.push(iced::widget::operation::focus(super::chat::box_id(id)));
                }
            }
            Mode::Code => tasks.push(self.code_show(id, None)),
        }
        self.save_mode(id, mode);
        Task::batch(tasks)
    }

    /// Ctrl+1, 2, 3 and the activity bar: the focused session in `mode`.
    pub(super) fn go_mode(&mut self, mode: Mode) -> Task<Message> {
        let Some(id) = self.focused().map(String::from) else {
            self.set_notice("Abrí una sesión primero");
            return Task::none();
        };
        // His pick, even of the mode already shown, settles the session's first view.
        self.restored.insert(id.clone());
        if self.mode_of(&id) == mode {
            return Task::none();
        }
        self.set_mode(&id, mode)
    }

    /// Alt+Left, the mouse's back button and the code view's "Volver".
    pub(super) fn go_back(&mut self) -> Task<Message> {
        self.travel(true)
    }

    /// Alt+Right and the mouse's forward button.
    pub(super) fn go_forward(&mut self) -> Task<Message> {
        self.travel(false)
    }

    fn travel(&mut self, back: bool) -> Task<Message> {
        let Some(id) = self.focused().map(String::from) else { return Task::none() };
        let now = self.view_of(&id);
        let history = self.modes.entry(id.clone()).or_default();
        let to = if back { history.back(now) } else { history.forward(now) };
        match to {
            Some(to) => {
                self.travelling = true;
                self.set_view(&id, to)
            }
            None => Task::none(),
        }
    }

    /// Where "Volver" goes for the focused session; the terminal when there is no history.
    pub(super) fn back_target(&self) -> Mode {
        self.focused()
            .and_then(|id| self.modes.get(id))
            .and_then(History::previous)
            .map(View::mode)
            .filter(|m| *m != Mode::Code)
            .unwrap_or(Mode::Terminal)
    }

    /// Records in the history what a message changed, after [`App::update`] handled it. The
    /// code view closing itself ("Volver", Ctrl+`) goes back instead of to the terminal.
    pub(super) fn track_mode(
        &mut self,
        before: Option<(String, View)>,
        from_code_view: bool,
    ) -> Task<Message> {
        let travelled = std::mem::take(&mut self.travelling);
        let Some((id, was)) = before else { return Task::none() };
        let now = self.view_of(&id);
        if now == was || travelled {
            return Task::none();
        }
        // The code view closing itself goes back to the last view before any of its pages.
        if from_code_view && was.mode() == Mode::Code && now.mode() != Mode::Code {
            let history = self.modes.entry(id.clone()).or_default();
            let mut at = was;
            let to = loop {
                match history.back(at) {
                    Some(v) if v.mode() == Mode::Code => at = v,
                    Some(v) => break v,
                    None => break now.clone(),
                }
            };
            return self.set_view(&id, to);
        }
        // A terminal out of sight lets go of its drawing; coming back draws it once.
        if was == View::Terminal
            && let Some(attached) = self.attached.get(&id)
        {
            attached.cache.clear();
        }
        self.modes.entry(id.clone()).or_default().moved(was);
        self.save_mode(&id, now.mode());
        Task::none()
    }

    /// Keeps whether a session shows its code, so a restart opens it the same way.
    pub(super) fn save_mode(&mut self, id: &str, mode: Mode) {
        // A view he moved to settles the first view, so a late default never undoes it.
        self.restored.insert(id.to_string());
        let changed = match mode {
            Mode::Code | Mode::Terminal => {
                self.saved_modes.insert(id.to_string(), mode) != Some(mode)
            }
            Mode::Chat => self.saved_modes.remove(id).is_some(),
        };
        if !changed {
            return;
        }
        let file = super::modes_file(self.profile.as_deref());
        let saved = self.saved_modes.clone();
        write_later(move || {
            let text = serde_json::to_string(&saved).unwrap_or_default();
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = std::fs::write(&file, text) {
                eprintln!("hangar-next: could not keep the sessions' modes: {e}");
            }
        });
    }

    /// Whether a session that can show its conversation opens there: `"chat": {"default_view"}`
    /// in the config, the conversation unless it says `"terminal"`. `None` until the daemon
    /// handed the config over.
    pub(super) fn chat_first(&self) -> Option<bool> {
        self.config.as_ref().map(|c| c.chat.opens_in_chat())
    }

    /// Whether Hangar can show this session as its conversation: today only Claude Code's
    /// transcript is read, and a session with no `run` runs the configured agent, Claude Code.
    pub(super) fn can_chat(&self, id: &str) -> bool {
        self.records.get(id).is_none_or(|r| r.run.as_deref().is_none_or(|run| run == "claude"))
    }

    /// Keys or a paste he sent to a session's terminal settle its first view there, without
    /// keeping it for the next start: a late conversation id must not pull him out mid-typing.
    pub(super) fn typed_in_terminal(&mut self, id: &str) {
        if !self.chat_on(id) {
            self.restored.insert(id.to_string());
        }
    }

    /// A session shown for the first time since the start opens in the code view when it
    /// was left there, in its terminal when he moved it there, and otherwise, when its
    /// conversation can be read, as the config's default view. While the config or the
    /// conversation id is still missing nothing is decided, and the next message asks again.
    pub(super) fn restore_mode(&mut self, id: &str) -> Task<Message> {
        if self.restored.contains(id) {
            return Task::none();
        }
        let task = match self.saved_modes.get(id) {
            Some(Mode::Code) if !self.ides.on(id) => self.code_show(id, None),
            Some(_) => Task::none(),
            None if self.chat_on(id) || !self.can_chat(id) => Task::none(),
            None => match self.chat_first() {
                None => return Task::none(),
                Some(false) => Task::none(),
                Some(true) if self.claude_id(id).is_none() => return Task::none(),
                Some(true) => self.enter_chat(id),
            },
        };
        self.restored.insert(id.to_string());
        task
    }

    /// Ctrl+Shift+Z and the header's button: only the session on screen, with no list,
    /// activity bar or session header; again (or Esc in the code view) brings them back.
    pub(super) fn toggle_focus_mode(&mut self) {
        self.focus_mode = !self.focus_mode;
        self.kept.focus_mode = self.focus_mode;
        self.keep_window();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_history_goes_back_and_forward_and_a_new_step_drops_what_was_ahead() {
        let mut h = History::default();
        h.moved(View::Terminal);
        h.moved(View::Chat);
        // Now in the code view.
        assert_eq!(h.back(View::Code), Some(View::Chat));
        assert_eq!(h.back(View::Chat), Some(View::Terminal));
        assert_eq!(h.back(View::Terminal), None);
        assert_eq!(h.forward(View::Terminal), Some(View::Chat));
        h.moved(View::Chat);
        assert_eq!(h.forward(View::Terminal), None, "a new step drops what was ahead");
        for _ in 0..30 {
            h.moved(View::Terminal);
        }
        assert_eq!(h.back.len(), KEPT);
    }

    #[test]
    fn the_mode_keys_are_read_before_anything_else() {
        let press =
            |key: keyboard::Key, modifiers: keyboard::Modifiers| keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key,
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers,
                text: None,
                repeat: false,
            };
        let alt = keyboard::Modifiers::ALT;
        let ctrl = keyboard::Modifiers::CTRL;
        let left = keyboard::Key::Named(Named::ArrowLeft);
        assert_eq!(mode_key(&press(left.clone(), alt)), Some(Action::ModeBack));
        assert_eq!(mode_key(&press(left, ctrl)), None, "Ctrl+Left still moves by word");
        let right = keyboard::Key::Named(Named::ArrowRight);
        assert_eq!(mode_key(&press(right, alt)), Some(Action::ModeForward));
        let digit = |d: &str| keyboard::Key::Character(d.into());
        assert_eq!(mode_key(&press(digit("1"), ctrl)), Some(Action::ModeTerminal));
        assert_eq!(mode_key(&press(digit("2"), ctrl)), Some(Action::ModeChat));
        assert_eq!(mode_key(&press(digit("3"), ctrl)), Some(Action::ModeCode));
        assert_eq!(mode_key(&press(digit("1"), alt)), None, "Alt+1 still opens a card");
        let z = keyboard::Key::Character("Z".into());
        assert_eq!(mode_key(&press(z, ctrl | keyboard::Modifiers::SHIFT)), Some(Action::FocusMode));
    }
}
