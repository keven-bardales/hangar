//! A terminal's screen and scrollback written back out as the escape sequences that draw it,
//! for a client that attaches to a session that has been running for a while.
//!
//! Fed to a fresh terminal of the same size, the bytes rebuild the same rows, colors and
//! attributes and OSC 8 links, put the history in its scrollback and leave the cursor where it
//! was. While a program has the alternate screen open, [`attach_snapshot`] writes the primary
//! screen and its history first.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags, Hyperlink};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use std::fmt::Write;

/// The attributes the rendering carries from one cell to the next.
const STYLE: Flags = Flags::BOLD
    .union(Flags::DIM)
    .union(Flags::ITALIC)
    .union(Flags::UNDERLINE)
    .union(Flags::DOUBLE_UNDERLINE)
    .union(Flags::UNDERCURL)
    .union(Flags::DOTTED_UNDERLINE)
    .union(Flags::DASHED_UNDERLINE)
    .union(Flags::INVERSE)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT);

/// The bytes that redraw `term`, its title included when it has one.
#[cfg(test)]
pub fn snapshot<T>(term: &Term<T>, title: &str) -> Vec<u8> {
    let mut out = header(title);
    draw(&mut out, term);
    out.into_bytes()
}

/// [`snapshot`] for a client attaching to a live session. While a program has the alternate
/// screen open, the primary screen and its history are written first, so leaving the program
/// shows the client what was there; the live terminal is put back exactly as it was.
pub fn attach_snapshot<T: alacritty_terminal::event::EventListener>(
    term: &mut Term<T>,
    title: &str,
) -> Vec<u8> {
    let mut out = header(title);
    if term.mode().contains(TermMode::ALT_SCREEN) {
        // Going back to the alternate screen clears it, so its grid is kept aside.
        let alternate = term.grid().clone();
        term.swap_alt();
        draw(&mut out, term);
        term.swap_alt();
        *term.grid_mut() = alternate;
    }
    draw(&mut out, term);
    out.into_bytes()
}

/// A full reset, so whatever the client showed before goes, its scrollback included, then the
/// title.
fn header(title: &str) -> String {
    let mut out = String::from("\x1bc");
    if !title.is_empty() {
        let _ = write!(out, "\x1b]0;{}\x07", title.replace(['\x07', '\x1b'], ""));
    }
    out
}

/// The screen on show, its history, cursor and modes.
fn draw<T>(out: &mut String, term: &Term<T>) {
    let mode = *term.mode();
    if mode.contains(TermMode::ALT_SCREEN) {
        // The screen's rows are written from its top corner, wherever the primary left the
        // cursor.
        out.push_str("\x1b[?1049h\x1b[H");
    }
    let grid = term.grid();
    let history = grid.history_size() as i32;
    let screen = term.screen_lines() as i32;
    let cols = term.columns();
    let mut style: Option<(Color, Color, Flags)> = None;
    let mut link: Option<Hyperlink> = None;
    for row in -history..screen {
        let line = &grid[Line(row)];
        let wrapped = cols > 0 && line[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
        let end = if wrapped { cols } else { used_width(line, cols) };
        for col in 0..end {
            let cell = &line[Column(col)];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let wanted = (cell.fg, cell.bg, cell.flags & STYLE);
            if style != Some(wanted) {
                push_style(out, wanted);
                style = Some(wanted);
            }
            let wanted = cell.hyperlink();
            if link != wanted {
                push_link(out, wanted.as_ref());
                link = wanted;
            }
            out.push(if cell.c == '\t' { ' ' } else { cell.c });
            out.extend(cell.zerowidth().into_iter().flatten());
        }
        if row + 1 < screen && !wrapped {
            // The colors stop at the end of the row, as they do when a program writes it.
            if style.is_some_and(|s| s != plain()) {
                out.push_str("\x1b[0m");
                style = Some(plain());
            }
            out.push_str("\r\n");
        }
    }
    if link.is_some() {
        // Live output after the snapshot must not join the last link written.
        push_link(out, None);
    }
    out.push_str("\x1b[0m");
    let cursor = grid.cursor.point;
    let _ = write!(out, "\x1b[{};{}H", cursor.line.0 + 1, cursor.column.0 + 1);
    push_modes(out, mode);
}

fn plain() -> (Color, Color, Flags) {
    (Color::Named(NamedColor::Foreground), Color::Named(NamedColor::Background), Flags::empty())
}

/// How many columns of a row hold anything, so blank cells at the end are not written.
fn used_width(line: &alacritty_terminal::grid::Row<Cell>, cols: usize) -> usize {
    let (fg, bg, _) = plain();
    (0..cols)
        .rev()
        .find(|&col| {
            let cell = &line[Column(col)];
            cell.c != ' '
                || cell.bg != bg
                || cell.fg != fg
                || !(cell.flags & STYLE).is_empty()
                || cell.hyperlink().is_some()
        })
        .map_or(0, |col| col + 1)
}

/// Opens `link` as OSC 8, or closes the open one. The id goes too, so the rows of one wrapped
/// link stay one link; control characters are dropped so they cannot end the sequence early.
fn push_link(out: &mut String, link: Option<&Hyperlink>) {
    let clean = |text: &str| text.chars().filter(|c| !c.is_control()).collect::<String>();
    match link {
        Some(link) => {
            let id = clean(link.id()).replace([':', ';'], "");
            let _ = write!(out, "\x1b]8;id={id};{}\x07", clean(link.uri()));
        }
        None => out.push_str("\x1b]8;;\x07"),
    }
}

fn push_style(out: &mut String, (fg, bg, flags): (Color, Color, Flags)) {
    out.push_str("\x1b[0");
    for (flag, code) in [
        (Flags::BOLD, "1"),
        (Flags::DIM, "2"),
        (Flags::ITALIC, "3"),
        (Flags::UNDERLINE, "4"),
        (Flags::DOUBLE_UNDERLINE, "4:2"),
        (Flags::UNDERCURL, "4:3"),
        (Flags::DOTTED_UNDERLINE, "4:4"),
        (Flags::DASHED_UNDERLINE, "4:5"),
        (Flags::INVERSE, "7"),
        (Flags::HIDDEN, "8"),
        (Flags::STRIKEOUT, "9"),
    ] {
        if flags.contains(flag) {
            out.push(';');
            out.push_str(code);
        }
    }
    push_color(out, fg, 30);
    push_color(out, bg, 40);
    out.push('m');
}

/// A color as SGR parameters, `base` being 30 for the foreground and 40 for the background.
fn push_color(out: &mut String, color: Color, base: u8) {
    match color {
        Color::Spec(rgb) => {
            let _ = write!(out, ";{};2;{};{};{}", base + 8, rgb.r, rgb.g, rgb.b);
        }
        Color::Indexed(index) => {
            let _ = write!(out, ";{};5;{index}", base + 8);
        }
        Color::Named(named) => {
            let index = named as usize;
            match index {
                0..=7 => {
                    let _ = write!(out, ";{}", base as usize + index);
                }
                8..=15 => {
                    let _ = write!(out, ";{}", base as usize + 60 + index - 8);
                }
                // The terminal's own foreground and background, which SGR 0 already set.
                _ => {}
            }
        }
    }
}

fn push_modes(out: &mut String, mode: TermMode) {
    for (flag, on) in [
        (TermMode::APP_CURSOR, "\x1b[?1h"),
        (TermMode::APP_KEYPAD, "\x1b="),
        (TermMode::BRACKETED_PASTE, "\x1b[?2004h"),
        (TermMode::MOUSE_REPORT_CLICK, "\x1b[?1000h"),
        (TermMode::MOUSE_DRAG, "\x1b[?1002h"),
        (TermMode::MOUSE_MOTION, "\x1b[?1003h"),
        (TermMode::FOCUS_IN_OUT, "\x1b[?1004h"),
        (TermMode::UTF8_MOUSE, "\x1b[?1005h"),
        (TermMode::SGR_MOUSE, "\x1b[?1006h"),
    ] {
        if mode.contains(flag) {
            out.push_str(on);
        }
    }
    if !mode.contains(TermMode::LINE_WRAP) {
        out.push_str("\x1b[?7l");
    }
    if !mode.contains(TermMode::SHOW_CURSOR) {
        out.push_str("\x1b[?25l");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;
    use hangar_core::terminal::session::{Size, text_between};

    const SIZE: Size = Size { cols: 12, rows: 4, cell_w: 8, cell_h: 16 };

    fn term_with(bytes: &[u8]) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &SIZE, VoidListener);
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut term, bytes);
        term
    }

    fn all_text(term: &Term<VoidListener>) -> String {
        text_between(term, 0, 999, true)
    }

    #[test]
    fn a_rendered_grid_rebuilds_the_same_screen_history_and_cursor() {
        let written = b"plain\r\n\x1b[1;31mred bold\x1b[0m\r\n\x1b[44mblue\x1b[0m bg\r\n\
                        a row that wraps past the edge\r\n\xe6\x97\xa5\xe6\x9c\xac\r\nlast\x1b[2;3H";
        let original = term_with(written);
        assert!(original.grid().history_size() > 0, "the test needs some scrollback");
        let copy = term_with(&snapshot(&original, "title"));
        assert_eq!(all_text(&copy), all_text(&original));
        assert_eq!(copy.grid().history_size(), original.grid().history_size());
        assert_eq!(copy.grid().cursor.point, original.grid().cursor.point);
        for row in -(original.grid().history_size() as i32)..SIZE.rows as i32 {
            for col in 0..SIZE.cols {
                let (a, b) = (
                    &original.grid()[Line(row)][Column(col)],
                    &copy.grid()[Line(row)][Column(col)],
                );
                assert_eq!((a.c, a.fg, a.bg, a.flags), (b.c, b.fg, b.bg, b.flags), "{row},{col}");
            }
        }
    }

    /// What an attach to a session with its whole history costs: the bytes sent, how long the
    /// daemon takes to write them and the grid's memory. Figures in `docs/performance.md`.
    /// Run with `cargo test -p hangard --release attach_cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn attach_cost_of_a_full_scrollback() {
        let size = Size { cols: 120, rows: 40, cell_w: 8, cell_h: 16 };
        let config = Config {
            scrolling_history: hangar_core::terminal::SCROLLBACK_LINES,
            ..Config::default()
        };
        let mut term = Term::new(config, &size, VoidListener);
        let mut parser = Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new();
        for n in 0..6_000 {
            let line = format!(
                "\x1b[32m✓\x1b[0m paso {n}: \x1b[1mcompilando\x1b[0m crates/hangar-next/src/app.rs \x1b[2m({n} ms)\x1b[0m\r\n"
            );
            parser.advance(&mut term, line.as_bytes());
        }
        let started = std::time::Instant::now();
        let bytes = snapshot(&term, "title");
        let took = started.elapsed();
        let lines = term.grid().history_size() + size.rows;
        let cell = std::mem::size_of::<Cell>();
        println!(
            "attach of {lines} lines at {} columns: {} KB written in {:.1} ms; the grid holds about {:.1} MB ({cell} bytes a cell)",
            size.cols,
            bytes.len() / 1024,
            took.as_secs_f64() * 1000.0,
            (lines * size.cols * cell) as f64 / (1024.0 * 1024.0)
        );
    }

    #[test]
    fn attaching_in_the_alternate_screen_keeps_the_primary_history_too() {
        let mut original =
            term_with(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\x1b[?1049h\x1b[Hfull screen");
        let bytes = attach_snapshot(&mut original, "");
        assert!(original.mode().contains(TermMode::ALT_SCREEN), "the live terminal stays there");
        assert_eq!(original.grid()[Line(0)][Column(0)].c, 'f', "with its screen untouched");
        let mut copy = term_with(&bytes);
        assert!(copy.mode().contains(TermMode::ALT_SCREEN));
        assert_eq!(copy.grid()[Line(0)][Column(0)].c, 'f', "the copy shows the program");
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new()
            .advance(&mut copy, b"\x1b[?1049l");
        let primary = all_text(&copy);
        for line in ["one", "two", "three", "four", "five", "six"] {
            assert!(primary.contains(line), "{line} missing from {primary:?}");
        }
    }

    #[test]
    fn modes_a_program_turned_on_are_turned_on_again() {
        let original = term_with(b"\x1b[?2004h\x1b[?1h\x1b[?25l\x1b[?1006h\x1b[?1000h");
        let copy = term_with(&snapshot(&original, ""));
        for mode in [
            TermMode::BRACKETED_PASTE,
            TermMode::APP_CURSOR,
            TermMode::SGR_MOUSE,
            TermMode::MOUSE_REPORT_CLICK,
        ] {
            assert!(copy.mode().contains(mode), "{mode:?}");
        }
        assert!(!copy.mode().contains(TermMode::SHOW_CURSOR));
    }

    #[test]
    fn links_survive_the_snapshot_with_their_uri_and_id_even_across_a_wrap() {
        let written = b"see \x1b]8;;https://a.io/x\x07texto\x1b]8;;\x07 done\r\n\
                        \x1b]8;id=pr7;https://github.com/o/r/pull/7\x07a link that wraps\
                        \x1b]8;;\x07\r\n\x1b[1m\x1b]8;;file:///C:/a%20b.rs\x07bold\x1b[0m file\
                        \x1b]8;;\x07";
        let original = term_with(written);
        assert!(original.grid().history_size() > 0, "the test needs some scrollback");
        let copy = term_with(&snapshot(&original, ""));
        assert_eq!(all_text(&copy), all_text(&original));
        let mut linked = 0;
        for row in -(original.grid().history_size() as i32)..SIZE.rows as i32 {
            for col in 0..SIZE.cols {
                let (a, b) = (
                    &original.grid()[Line(row)][Column(col)],
                    &copy.grid()[Line(row)][Column(col)],
                );
                assert_eq!(a.hyperlink(), b.hyperlink(), "{row},{col}");
                assert_eq!((a.c, a.fg, a.bg, a.flags), (b.c, b.fg, b.bg, b.flags), "{row},{col}");
                linked += usize::from(a.hyperlink().is_some());
            }
        }
        assert_eq!(linked, "texto".len() + "a link that wraps".len() + "bold file".len());
    }

    #[test]
    fn output_after_the_snapshot_is_not_part_of_a_link() {
        let original = term_with(b"\x1b]8;;https://a.io\x07ends at the edge");
        let mut copy = term_with(&snapshot(&original, ""));
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new()
            .advance(&mut copy, b"\r\nlive");
        let last = copy.grid().cursor.point.line;
        assert_eq!(copy.grid()[last][Column(0)].c, 'l');
        assert_eq!(copy.grid()[last][Column(0)].hyperlink(), None);
    }

    #[test]
    fn a_reset_comes_first_so_an_old_screen_never_shows_through() {
        let bytes = snapshot(&term_with(b"x"), "");
        assert!(bytes.starts_with(b"\x1bc"));
        let mut stale = term_with(b"old old old\r\nstale");
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new()
            .advance(&mut stale, &bytes);
        assert_eq!(all_text(&stale).trim_end(), "x");
    }
}
