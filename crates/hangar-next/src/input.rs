//! What a key press types into the terminal. The bytes come from `hangar_core::terminal::keys`,
//! the same encoder the GTK window uses, so both clients send programs the same thing.

use hangar_core::terminal::keys::{self, Key, Mods};

/// A key as the window reports it, before any toolkit types get involved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// A named key: arrows, Enter, F-keys...
    Named(Key),
    /// A key that makes a character. `unmodified` is the character without Ctrl, which a Ctrl
    /// chord encodes; `text` is what the keyboard layout typed, AltGr and dead keys included.
    Character { unmodified: Option<char>, text: Option<String> },
}

/// The bytes for one key press, or `None` when it types nothing.
pub fn encode(pressed: &Pressed, mods: Mods, app_cursor: bool) -> Option<Vec<u8>> {
    match pressed {
        Pressed::Named(key) => keys::encode(*key, mods, app_cursor),
        Pressed::Character { unmodified, text } => {
            // AltGr arrives as Ctrl+Alt on Windows; what it typed is text, never a chord.
            let typed =
                text.as_deref().filter(|t| !t.is_empty() && !t.chars().any(char::is_control));
            if let Some(text) = typed
                && (!mods.ctrl || mods.alt)
            {
                let mut chars = text.chars();
                return match (chars.next(), chars.next()) {
                    (Some(c), None) => {
                        let mods = Mods { ctrl: false, alt: mods.alt && !mods.ctrl, ..mods };
                        keys::encode(Key::Char(c), mods, app_cursor)
                    }
                    _ => Some(text.as_bytes().to_vec()),
                };
            }
            keys::encode(Key::Char((*unmodified)?), mods, app_cursor)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn character(c: char) -> Pressed {
        Pressed::Character { unmodified: Some(c), text: Some(c.to_string()) }
    }

    const CTRL: Mods = Mods { shift: false, alt: false, ctrl: true };
    const SHIFT: Mods = Mods { shift: true, alt: false, ctrl: false };

    #[test]
    fn named_keys_use_the_shared_encoder() {
        let none = Mods::default();
        assert_eq!(encode(&Pressed::Named(Key::Enter), none, false), Some(b"\r".to_vec()));
        assert_eq!(encode(&Pressed::Named(Key::Enter), SHIFT, false), Some(b"\n".to_vec()));
        assert_eq!(encode(&Pressed::Named(Key::Up), none, true), Some(b"\x1bOA".to_vec()));
        assert_eq!(encode(&Pressed::Named(Key::Up), none, false), Some(b"\x1b[A".to_vec()));
        assert_eq!(encode(&Pressed::Named(Key::Tab), SHIFT, false), Some(b"\x1b[Z".to_vec()));
    }

    #[test]
    fn text_types_as_utf8_and_ctrl_chords_as_control_bytes() {
        assert_eq!(encode(&character('ñ'), Mods::default(), false), Some("ñ".as_bytes().to_vec()));
        let ctrl_c = Pressed::Character { unmodified: Some('c'), text: Some("\u{3}".into()) };
        assert_eq!(encode(&ctrl_c, CTRL, false), Some(vec![3]));
        let alt = Mods { alt: true, ..Mods::default() };
        assert_eq!(encode(&character('b'), alt, false), Some(b"\x1bb".to_vec()));
    }

    #[test]
    fn altgr_typing_is_text_and_not_a_chord() {
        let altgr = Mods { ctrl: true, alt: true, shift: false };
        let at = Pressed::Character { unmodified: Some('q'), text: Some("@".into()) };
        assert_eq!(encode(&at, altgr, false), Some(b"@".to_vec()));
        let composed = Pressed::Character { unmodified: None, text: Some("é".into()) };
        assert_eq!(encode(&composed, Mods::default(), false), Some("é".as_bytes().to_vec()));
        let nothing = Pressed::Character { unmodified: None, text: None };
        assert_eq!(encode(&nothing, Mods::default(), false), None);
    }
}
