//! VS Code's default keys for the editor, as a pure function from a key press to a command so
//! the bindings are tested without a window.

use iced::keyboard::key::{Named, Physical};
use iced::keyboard::{Key, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    /// Home: the first non-blank char, then the line's start.
    Home,
    End,
    DocStart,
    DocEnd,
    PageUp,
    PageDown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Move(Motion, bool),
    Type(String),
    Newline,
    Backspace,
    Delete,
    DeleteWordLeft,
    DeleteWordRight,
    Tab,
    Outdent,
    Indent,
    ToggleComment,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    SelectAll,
    SelectLine,
    NextOccurrence,
    AllOccurrences,
    AddCursor(bool),
    MoveLines(bool),
    CopyLines(bool),
    DeleteLines,
    InsertLine(bool),
    JumpToBracket,
    Fold,
    Unfold,
    FoldAll,
    UnfoldAll,
    Find,
    Replace,
    FindNext,
    FindPrevious,
    GoToLine,
    ToggleWrap,
    Save,
    Escape,
    ScrollLine(bool),
    Definition,
    PeekDefinition,
    Implementations,
    References,
    Rename,
    Outline,
    Back,
    Forward,
    ShowHover,
    /// Ctrl+K: waits for the second key of a chord.
    Chord,
}

/// The letter of a key as the US layout names it, so Ctrl+D works on any layout.
fn letter(key: &Key, physical: Physical) -> Option<char> {
    key.to_latin(physical).map(|c| c.to_ascii_lowercase())
}

/// The command for a key press, or `None` to let the host have it. `chord` is true right
/// after Ctrl+K.
pub fn command(
    key: &Key,
    physical: Physical,
    mods: Modifiers,
    text: Option<&str>,
    chord: bool,
) -> Option<Command> {
    use Command as C;
    let ctrl = mods.control() || mods.macos_command();
    let shift = mods.shift();
    let alt = mods.alt();
    if chord {
        return match (letter(key, physical), ctrl) {
            (Some('0'), true) => Some(C::FoldAll),
            (Some('j'), true) => Some(C::UnfoldAll),
            (Some('c'), true) => Some(C::ToggleComment),
            (Some('i'), true) => Some(C::ShowHover),
            (Some('u'), true) => Some(C::ToggleComment),
            _ => Some(C::Escape),
        };
    }
    if let Key::Named(named) = key {
        let m = |motion| Some(C::Move(motion, shift));
        return match (named, ctrl, alt) {
            (Named::ArrowLeft, false, true) if !shift => Some(C::Back),
            (Named::ArrowRight, false, true) if !shift => Some(C::Forward),
            (Named::ArrowUp, true, true) => Some(C::AddCursor(true)),
            (Named::ArrowDown, true, true) => Some(C::AddCursor(false)),
            (Named::ArrowUp, false, true) => {
                Some(if shift { C::CopyLines(true) } else { C::MoveLines(true) })
            }
            (Named::ArrowDown, false, true) => {
                Some(if shift { C::CopyLines(false) } else { C::MoveLines(false) })
            }
            (Named::ArrowUp, true, false) if !shift => Some(C::ScrollLine(true)),
            (Named::ArrowDown, true, false) if !shift => Some(C::ScrollLine(false)),
            (Named::ArrowLeft, true, false) => m(Motion::WordLeft),
            (Named::ArrowRight, true, false) => m(Motion::WordRight),
            (Named::ArrowLeft, false, false) => m(Motion::Left),
            (Named::ArrowRight, false, false) => m(Motion::Right),
            (Named::ArrowUp, false, false) => m(Motion::Up),
            (Named::ArrowDown, false, false) => m(Motion::Down),
            (Named::Home, true, _) => m(Motion::DocStart),
            (Named::End, true, _) => m(Motion::DocEnd),
            (Named::Home, false, _) => m(Motion::Home),
            (Named::End, false, _) => m(Motion::End),
            (Named::PageUp, false, _) => m(Motion::PageUp),
            (Named::PageDown, false, _) => m(Motion::PageDown),
            (Named::Enter, true, _) => Some(C::InsertLine(shift)),
            (Named::Enter, false, _) => Some(C::Newline),
            (Named::Backspace, true, _) => Some(C::DeleteWordLeft),
            (Named::Backspace, false, _) => Some(C::Backspace),
            (Named::Delete, true, _) => Some(C::DeleteWordRight),
            (Named::Delete, false, _) if shift => Some(C::DeleteLines),
            (Named::Delete, false, _) => Some(C::Delete),
            (Named::Tab, false, false) => Some(if shift { C::Outdent } else { C::Tab }),
            (Named::Escape, _, _) => Some(C::Escape),
            (Named::F2, false, false) => Some(C::Rename),
            (Named::F3, false, false) => Some(if shift { C::FindPrevious } else { C::FindNext }),
            (Named::F12, false, true) => Some(C::PeekDefinition),
            (Named::F12, true, false) => Some(C::Implementations),
            (Named::F12, false, false) => Some(if shift { C::References } else { C::Definition }),
            (Named::Space, false, false) => Some(C::Type(" ".into())),
            _ => None,
        };
    }
    if ctrl && !alt {
        let c = letter(key, physical)?;
        return match (c, shift) {
            ('z', false) => Some(C::Undo),
            ('z', true) | ('y', false) => Some(C::Redo),
            ('c', false) => Some(C::Copy),
            ('x', false) => Some(C::Cut),
            ('v', false) => Some(C::Paste),
            ('a', false) => Some(C::SelectAll),
            ('l', false) => Some(C::SelectLine),
            ('l', true) => Some(C::AllOccurrences),
            ('d', false) => Some(C::NextOccurrence),
            ('k', true) => Some(C::DeleteLines),
            ('k', false) => Some(C::Chord),
            ('/', false) | ('7', true) => Some(C::ToggleComment),
            (']', false) => Some(C::Indent),
            ('[', false) => Some(C::Outdent),
            ('[', true) => Some(C::Fold),
            (']', true) => Some(C::Unfold),
            ('\\', true) => Some(C::JumpToBracket),
            ('f', false) => Some(C::Find),
            ('h', false) => Some(C::Replace),
            ('g', false) => Some(C::GoToLine),
            ('s', _) => Some(C::Save),
            ('o', true) => Some(C::Outline),
            _ => None,
        };
    }
    if alt && !ctrl && letter(key, physical) == Some('z') {
        return Some(C::ToggleWrap);
    }
    // AltGr arrives as Ctrl+Alt on Windows and types characters such as `[` and `@`.
    match text {
        Some(t) if !t.is_empty() && t.chars().all(|c| !c.is_control()) => {
            Some(C::Type(t.to_string()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::key::{Code, NativeCode};

    fn mods(ctrl: bool, shift: bool, alt: bool) -> Modifiers {
        let mut m = Modifiers::empty();
        m.set(Modifiers::CTRL, ctrl);
        m.set(Modifiers::SHIFT, shift);
        m.set(Modifiers::ALT, alt);
        m
    }

    fn ch(c: &str) -> Key {
        Key::Character(c.into())
    }

    const NONE: Physical = Physical::Unidentified(NativeCode::Unidentified);

    #[test]
    fn vs_code_defaults_map_to_commands() {
        let cases = [
            (ch("d"), mods(true, false, false), Command::NextOccurrence),
            (ch("L"), mods(true, true, false), Command::AllOccurrences),
            (ch("z"), mods(true, true, false), Command::Redo),
            (ch("g"), mods(true, false, false), Command::GoToLine),
            (ch("/"), mods(true, false, false), Command::ToggleComment),
            (ch("o"), mods(true, true, false), Command::Outline),
            (Key::Named(Named::F12), mods(false, false, true), Command::PeekDefinition),
            (Key::Named(Named::F12), mods(false, true, false), Command::References),
            (Key::Named(Named::F12), mods(true, false, false), Command::Implementations),
            (Key::Named(Named::ArrowUp), mods(true, false, true), Command::AddCursor(true)),
            (Key::Named(Named::ArrowDown), mods(false, true, true), Command::CopyLines(false)),
            (Key::Named(Named::ArrowLeft), mods(false, false, true), Command::Back),
            (
                Key::Named(Named::ArrowLeft),
                mods(true, true, false),
                Command::Move(Motion::WordLeft, true),
            ),
        ];
        for (key, m, want) in cases {
            assert_eq!(command(&key, NONE, m, None, false), Some(want.clone()), "{key:?}");
        }
    }

    #[test]
    fn plain_text_types_and_ctrl_k_starts_a_chord() {
        assert_eq!(
            command(&ch("a"), NONE, Modifiers::empty(), Some("a"), false),
            Some(Command::Type("a".into()))
        );
        assert_eq!(
            command(&ch("k"), NONE, mods(true, false, false), None, false),
            Some(Command::Chord)
        );
        assert_eq!(
            command(&ch("0"), NONE, mods(true, false, false), None, true),
            Some(Command::FoldAll)
        );
    }

    #[test]
    fn a_non_latin_layout_uses_the_physical_key() {
        let key = ch("в");
        let got = command(&key, Physical::Code(Code::KeyD), mods(true, false, false), None, false);
        assert_eq!(got, Some(Command::NextOccurrence));
    }
}
