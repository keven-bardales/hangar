//! What each key, mouse event and paste writes to the terminal. No GTK here, so it is testable
//! on any machine.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    F(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

pub fn encode(key: Key, mods: Mods, app_cursor: bool) -> Option<Vec<u8>> {
    let modifier = 1 + mods.shift as u8 + 2 * mods.alt as u8 + 4 * mods.ctrl as u8;
    let plain = modifier == 1;
    let letter = |c: char| {
        if plain {
            format!("\x1b{}{c}", if app_cursor { 'O' } else { '[' }).into_bytes()
        } else {
            format!("\x1b[1;{modifier}{c}").into_bytes()
        }
    };
    let tilde = |n: u8| {
        if plain {
            format!("\x1b[{n}~").into_bytes()
        } else {
            format!("\x1b[{n};{modifier}~").into_bytes()
        }
    };
    let alt = |bytes: &[u8]| {
        let mut out = if mods.alt { vec![0x1b] } else { Vec::new() };
        out.extend_from_slice(bytes);
        out
    };
    Some(match key {
        Key::Char(c) => {
            let mut utf8 = [0; 4];
            match control(c).filter(|_| mods.ctrl) {
                Some(byte) => alt(&[byte]),
                None => alt(c.encode_utf8(&mut utf8).as_bytes()),
            }
        }
        // Claude Code submits on CR and breaks the line on LF.
        Key::Enter if mods.shift && !mods.ctrl => b"\n".to_vec(),
        Key::Enter => alt(b"\r"),
        Key::Tab if mods.shift => b"\x1b[Z".to_vec(),
        Key::Tab => alt(b"\t"),
        Key::Backspace => alt(if mods.ctrl { &[8] } else { &[0x7f] }),
        Key::Escape => alt(&[0x1b]),
        Key::Up => letter('A'),
        Key::Down => letter('B'),
        Key::Right => letter('C'),
        Key::Left => letter('D'),
        Key::Home => letter('H'),
        Key::End => letter('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(n @ 1..=4) => {
            let c = (b'P' + n - 1) as char;
            if plain {
                format!("\x1bO{c}").into_bytes()
            } else {
                format!("\x1b[1;{modifier}{c}").into_bytes()
            }
        }
        Key::F(5) => tilde(15),
        Key::F(n @ 6..=10) => tilde(n + 11),
        Key::F(n @ 11..=12) => tilde(n + 12),
        Key::F(_) => return None,
    })
}

fn control(c: char) -> Option<u8> {
    match c {
        'a'..='z' | 'A'..='Z' | '[' | '\\' | ']' | '^' | '_' | '@' => Some(c as u8 & 0x1f),
        ' ' | '2' => Some(0),
        '/' => Some(31),
        '?' => Some(0x7f),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Press,
    Release,
    Motion,
}

/// `button`: 0 left, 1 middle, 2 right, 3 none (motion without a button), 64/65 wheel up/down.
/// `col` and `row` start at zero.
pub fn mouse(
    kind: MouseKind,
    button: u8,
    mods: Mods,
    col: usize,
    row: usize,
    sgr: bool,
) -> Option<Vec<u8>> {
    let mut code = button + 4 * mods.shift as u8 + 8 * mods.alt as u8 + 16 * mods.ctrl as u8;
    if kind == MouseKind::Motion {
        code += 32;
    }
    if sgr {
        let end = if kind == MouseKind::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{};{}{end}", col + 1, row + 1).into_bytes());
    }
    // The old encoding is one byte per coordinate and has no button on release.
    if kind == MouseKind::Release {
        code = (code & !3) | 3;
    }
    let cell = |n: usize| u8::try_from(n + 33).ok();
    Some(vec![0x1b, b'[', b'M', code + 32, cell(col)?, cell(row)?])
}

pub fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\n");
    if bracketed {
        // Without the escapes, pasted text cannot end the paste and type commands.
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
    } else {
        text.replace('\n', "\r").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods { shift: false, alt: false, ctrl: false };
    const SHIFT: Mods = Mods { shift: true, ..NONE };
    const ALT: Mods = Mods { alt: true, ..NONE };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };

    fn enc(key: Key, mods: Mods) -> Vec<u8> {
        encode(key, mods, false).unwrap_or_default()
    }

    #[test]
    fn enter_submits_and_shift_enter_breaks_the_line() {
        assert_eq!(enc(Key::Enter, NONE), b"\r");
        assert_eq!(enc(Key::Enter, SHIFT), b"\n");
        assert_eq!(enc(Key::Enter, ALT), b"\x1b\r");
    }

    #[test]
    fn control_characters() {
        assert_eq!(enc(Key::Char('c'), CTRL), [3]);
        assert_eq!(enc(Key::Char('C'), CTRL), [3]);
        assert_eq!(enc(Key::Char('z'), CTRL), [26]);
        assert_eq!(enc(Key::Char(' '), CTRL), [0]);
        assert_eq!(enc(Key::Char('['), CTRL), [27]);
        assert_eq!(enc(Key::Char('\\'), CTRL), [28]);
        assert_eq!(enc(Key::Char('/'), CTRL), [31]);
        assert_eq!(enc(Key::Char('_'), CTRL), [31]);
        assert_eq!(enc(Key::Char('w'), Mods { alt: true, ctrl: true, shift: false }), [27, 23]);
    }

    #[test]
    fn text_and_alt() {
        assert_eq!(enc(Key::Char('ñ'), NONE), "ñ".as_bytes());
        assert_eq!(enc(Key::Char('v'), ALT), b"\x1bv");
        assert_eq!(enc(Key::Char('é'), ALT), "\x1bé".as_bytes());
    }

    #[test]
    fn editing_keys() {
        assert_eq!(enc(Key::Tab, NONE), b"\t");
        assert_eq!(enc(Key::Tab, SHIFT), b"\x1b[Z");
        assert_eq!(enc(Key::Backspace, NONE), [0x7f]);
        assert_eq!(enc(Key::Backspace, CTRL), [8]);
        assert_eq!(enc(Key::Backspace, ALT), [27, 0x7f]);
        assert_eq!(enc(Key::Escape, NONE), [27]);
        assert_eq!(enc(Key::Delete, NONE), b"\x1b[3~");
        assert_eq!(enc(Key::Delete, CTRL), b"\x1b[3;5~");
        assert_eq!(enc(Key::PageUp, NONE), b"\x1b[5~");
        assert_eq!(enc(Key::Insert, NONE), b"\x1b[2~");
    }

    #[test]
    fn arrows_follow_application_mode_unless_modified() {
        assert_eq!(encode(Key::Up, NONE, false).unwrap(), b"\x1b[A");
        assert_eq!(encode(Key::Up, NONE, true).unwrap(), b"\x1bOA");
        assert_eq!(encode(Key::Left, CTRL, true).unwrap(), b"\x1b[1;5D");
        assert_eq!(encode(Key::Right, ALT, false).unwrap(), b"\x1b[1;3C");
        assert_eq!(encode(Key::Home, NONE, true).unwrap(), b"\x1bOH");
        assert_eq!(encode(Key::End, SHIFT, false).unwrap(), b"\x1b[1;2F");
    }

    #[test]
    fn function_keys() {
        assert_eq!(enc(Key::F(1), NONE), b"\x1bOP");
        assert_eq!(enc(Key::F(4), CTRL), b"\x1b[1;5S");
        assert_eq!(enc(Key::F(5), NONE), b"\x1b[15~");
        assert_eq!(enc(Key::F(12), SHIFT), b"\x1b[24;2~");
        assert_eq!(encode(Key::F(13), NONE, false), None);
    }

    #[test]
    fn mouse_reports() {
        let m = |kind, button, mods| mouse(kind, button, mods, 4, 9, true).unwrap();
        assert_eq!(m(MouseKind::Press, 0, NONE), b"\x1b[<0;5;10M");
        assert_eq!(m(MouseKind::Release, 2, NONE), b"\x1b[<2;5;10m");
        assert_eq!(m(MouseKind::Motion, 0, NONE), b"\x1b[<32;5;10M");
        assert_eq!(m(MouseKind::Motion, 3, NONE), b"\x1b[<35;5;10M");
        assert_eq!(m(MouseKind::Press, 64, CTRL), b"\x1b[<80;5;10M");
        assert_eq!(
            mouse(MouseKind::Press, 0, NONE, 0, 0, false).unwrap(),
            [27, b'[', b'M', 32, 33, 33]
        );
        assert_eq!(mouse(MouseKind::Press, 0, NONE, 300, 0, false), None);
    }

    #[test]
    fn paste_is_bracketed_and_cannot_close_its_own_bracket() {
        assert_eq!(paste("a\r\nb\nc", false), b"a\rb\rc");
        assert_eq!(paste("a\nb", true), b"\x1b[200~a\nb\x1b[201~");
        assert_eq!(paste("x\x1b[201~rm", true), b"\x1b[200~x[201~rm\x1b[201~");
    }
}
