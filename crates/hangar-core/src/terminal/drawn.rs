//! A terminal's rows as runs of text of one color, for a client that has no terminal of its own
//! to feed the program's bytes to: the phone.

use super::palette;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use serde_json::{Value, json};

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDERLINE: u8 = 4;
pub const STRIKE: u8 = 8;

/// The text of a run and how it looks. No color means the terminal's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub fg: Option<u32>,
    pub bg: Option<u32>,
    pub marks: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub cols: usize,
    pub lines: Vec<Vec<Run>>,
    /// The cursor's line, counted in `lines`, and its column; none while a program hides it.
    pub cursor: Option<(usize, usize)>,
}

/// The last `rows` rows, down to the last one with anything on it or the cursor's.
pub fn draw<T>(term: &Term<T>, rows: usize) -> Drawn {
    let grid = term.grid();
    let history = grid.history_size() as i32;
    let cursor = grid.cursor.point;
    let written = |row: &i32| !blank(term, *row);
    let end = (cursor.line.0 + 1..term.screen_lines() as i32)
        .rev()
        .find(written)
        .unwrap_or(cursor.line.0);
    let first = (end + 1 - rows.max(1) as i32).max(-history);
    let shown = term.mode().contains(TermMode::SHOW_CURSOR) && cursor.line.0 >= first;
    Drawn {
        cols: term.columns(),
        lines: (first..=end).map(|row| runs(term, row)).collect(),
        cursor: shown.then(|| ((cursor.line.0 - first) as usize, cursor.column.0)),
    }
}

fn blank<T>(term: &Term<T>, row: i32) -> bool {
    runs(term, row).is_empty()
}

fn runs<T>(term: &Term<T>, row: i32) -> Vec<Run> {
    let line = &term.grid()[Line(row)];
    let mut found: Vec<Run> = Vec::new();
    for col in 0..term.columns() {
        let cell = &line[Column(col)];
        if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let look = look(term, cell);
        if found.last().is_none_or(|run| (run.fg, run.bg, run.marks) != look) {
            let (fg, bg, marks) = look;
            found.push(Run { text: String::new(), fg, bg, marks });
        }
        let Some(run) = found.last_mut() else { continue };
        let hidden = cell.c == '\t' || cell.flags.contains(Flags::HIDDEN);
        run.text.push(if hidden { ' ' } else { cell.c });
        run.text.extend(cell.zerowidth().into_iter().flatten());
    }
    // Spaces nobody can see at the end of a row only cost bytes.
    while let Some(last) = found.last_mut() {
        if last.bg.is_some() || last.marks & (UNDERLINE | STRIKE) != 0 {
            break;
        }
        last.text.truncate(last.text.trim_end().len());
        if !last.text.is_empty() {
            break;
        }
        found.pop();
    }
    found
}

fn look<T>(term: &Term<T>, cell: &Cell) -> (Option<u32>, Option<u32>, u8) {
    let bold = cell.flags.contains(Flags::BOLD);
    let mut fg = palette::resolve(cell.fg, term.colors(), bold);
    if cell.flags.contains(Flags::DIM) {
        fg = palette::dim(fg);
    }
    let bg = palette::resolve(cell.bg, term.colors(), false);
    let mut marks = 0;
    for (flags, mark) in [
        (Flags::BOLD, BOLD),
        (Flags::ITALIC, ITALIC),
        (Flags::ALL_UNDERLINES, UNDERLINE),
        (Flags::STRIKEOUT, STRIKE),
    ] {
        if cell.flags.intersects(flags) {
            marks |= mark;
        }
    }
    if cell.flags.contains(Flags::INVERSE) {
        return (Some(bg), Some(fg), marks);
    }
    let own = |color: Color, named: NamedColor| color == Color::Named(named);
    let plain = own(cell.fg, NamedColor::Foreground) && !cell.flags.contains(Flags::DIM);
    ((!plain).then_some(fg), (!own(cell.bg, NamedColor::Background)).then_some(bg), marks)
}

impl Drawn {
    /// A plain run travels as its text alone, any other as `[text, color, background, marks]`.
    pub fn json(&self) -> Value {
        let color = |rgb: Option<u32>| rgb.map(|rgb| format!("#{rgb:06x}"));
        let run = |run: &Run| match run {
            Run { text, fg: None, bg: None, marks: 0 } => json!(text),
            Run { text, fg, bg, marks } => json!([text, color(*fg), color(*bg), marks]),
        };
        let line = |line: &Vec<Run>| line.iter().map(run).collect::<Value>();
        json!({
            "cols": self.cols,
            "lines": self.lines.iter().map(line).collect::<Value>(),
            "cursor": self.cursor.map(|(row, col)| [row, col]),
            "fg": color(Some(palette::FOREGROUND)),
            "bg": color(Some(palette::BACKGROUND)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::session::Size;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    fn drawn(bytes: &str, rows: usize) -> Drawn {
        let size = Size { cols: 20, rows: 5, cell_w: 8, cell_h: 16 };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        Processor::<StdSyncHandler>::new().advance(&mut term, bytes.as_bytes());
        draw(&term, rows)
    }

    #[test]
    fn a_row_is_split_where_its_look_changes() {
        let found = drawn("ok \x1b[1;31mred\x1b[0m \x1b[7minv\x1b[0m\r\n$ ", 50);
        assert_eq!(
            found.json()["lines"],
            json!([
                ["ok ", ["red", "#f6a59e", null, 1], " ", ["inv", "#141518", "#d4d4d8", 0]],
                ["$"]
            ])
        );
        assert_eq!(found.cursor, Some((1, 2)));
    }

    #[test]
    fn it_ends_at_the_cursor_or_the_last_row_written_and_keeps_the_history() {
        let text = |found: &Drawn| -> Vec<String> {
            found.lines.iter().map(|l| l.iter().map(|r| r.text.as_str()).collect()).collect()
        };
        let written = "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7";
        assert_eq!(text(&drawn(written, 50)), ["1", "2", "3", "4", "5", "6", "7"]);
        assert_eq!(text(&drawn(written, 2)), ["6", "7"]);
        assert_eq!(text(&drawn("one\r\ntwo\x1b[1;1H", 50)), ["one", "two"]);
        assert_eq!(drawn("\x1b[?25lone", 50).cursor, None);
    }
}
