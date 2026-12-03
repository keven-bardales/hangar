//! A terminal row cut into what the GPU draws: background rectangles and runs of text that
//! share one style. Fewer, longer runs mean fewer draw calls; anything that could change width
//! in another font is drawn on its own, so no line drifts off the cell grid.

use crate::screen::Glyph;
use crate::tokens::Rgba;

/// Cells `start..end` filled with `color`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fill {
    pub start: usize,
    pub end: usize,
    pub color: Rgba,
}

/// Text starting at column `start`, every character one cell wide unless `wide`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: usize,
    pub text: String,
    pub color: Rgba,
    pub bold: bool,
    pub italic: bool,
    pub wide: bool,
    /// Columns `start..start + cells` get an underline or a strike line.
    pub cells: usize,
    pub underline: bool,
    pub underline_kind: crate::screen::Underline,
    /// The underline's color; the text's when `None`.
    pub underline_color: Option<Rgba>,
    pub strike: bool,
}

/// Background fills for every cell whose color is not the terminal's own background.
pub fn fills(row: &[Glyph], background: Rgba) -> Vec<Fill> {
    let mut out: Vec<Fill> = Vec::new();
    for (col, glyph) in row.iter().enumerate() {
        if glyph.bg == background {
            continue;
        }
        match out.last_mut() {
            Some(fill) if fill.end == col && fill.color == glyph.bg => fill.end = col + 1,
            _ => out.push(Fill { start: col, end: col + 1, color: glyph.bg }),
        }
    }
    out
}

/// Printable ASCII has the same advance in the bundled mono font, so it can share a run.
fn joins(c: char) -> bool {
    c.is_ascii_graphic() || c == ' '
}

/// The characters JetBrains Mono joins into ligatures (`->`, `!=`, `::`, `/*`). Two of them in
/// a row are drawn as separate texts, so code shows exactly the characters it has.
fn ligates(c: char) -> bool {
    matches!(c, '-' | '=' | '!' | '<' | '>' | '|' | '&' | ':' | '.' | '/' | '*' | '+' | '~' | '#')
}

/// The least contrast text keeps against its background, as VS Code's terminal does: WCAG's
/// 4.5 to 1 for body text.
pub const MIN_CONTRAST: f32 = 4.5;

fn luminance(c: Rgba) -> f32 {
    let linear = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.039_28 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

/// WCAG's contrast ratio of two colors, from 1 to 21.
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `fg`, lightened or darkened the least that gives [`MIN_CONTRAST`] against `bg`.
pub fn readable(fg: Rgba, bg: Rgba) -> Rgba {
    if contrast(fg, bg) >= MIN_CONTRAST {
        return fg;
    }
    let mix = |to: u8, t: f32| {
        let m = |v: u8| (f32::from(v) + (f32::from(to) - f32::from(v)) * t).round() as u8;
        Rgba { r: m(fg.r), g: m(fg.g), b: m(fg.b), a: fg.a }
    };
    for step in 1..=20 {
        let t = step as f32 / 20.0;
        let (light, dark) = (mix(255, t), mix(0, t));
        let (cl, cd) = (contrast(light, bg), contrast(dark, bg));
        if cl >= MIN_CONTRAST || cd >= MIN_CONTRAST {
            return if cl >= cd { light } else { dark };
        }
    }
    fg
}

/// The text runs of a row. Blank cells with no decoration are skipped.
pub fn runs(row: &[Glyph]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let mut open = false;
    for (col, glyph) in row.iter().enumerate() {
        if glyph.spacer {
            open = false;
            continue;
        }
        let decorated = glyph.underline || glyph.strike;
        if glyph.c == ' ' && !decorated {
            open = false;
            continue;
        }
        let alone = glyph.wide || !joins(glyph.c);
        let ligature = |run: &Run| run.text.chars().last().is_some_and(ligates) && ligates(glyph.c);
        if let Some(run) = out.last_mut().filter(|_| open && !alone)
            && !ligature(run)
            && run.start + run.cells == col
            && (run.color, run.bold, run.italic) == (glyph.fg, glyph.bold, glyph.italic)
            && (run.underline, run.strike) == (glyph.underline, glyph.strike)
            && (run.underline_kind, run.underline_color)
                == (glyph.underline_kind, glyph.underline_color)
        {
            run.text.push(glyph.c);
            run.cells += 1;
            continue;
        }
        out.push(Run {
            start: col,
            text: glyph.c.to_string(),
            color: glyph.fg,
            bold: glyph.bold,
            italic: glyph.italic,
            wide: glyph.wide,
            cells: if glyph.wide { 2 } else { 1 },
            underline: glyph.underline,
            underline_kind: glyph.underline_kind,
            underline_color: glyph.underline_color,
            strike: glyph.strike,
        });
        open = !alone;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{Screen, Size};
    use crate::tokens::Tokens;

    fn row(bytes: &[u8], cols: u16) -> (Vec<Glyph>, Rgba) {
        let palette = Tokens::bundled().unwrap().theme("dark").terminal;
        let screen = Screen::detached(Size { cols, rows: 1 }, palette);
        screen.feed(bytes);
        (screen.view().rows.remove(0), palette.background)
    }

    #[test]
    fn same_style_ascii_shares_a_run_and_spaces_split_nothing_they_should_not() {
        let (cells, _) = row(b"ab cd\x1b[1mEF", 10);
        let runs = runs(&cells);
        let texts: Vec<(usize, &str, bool)> =
            runs.iter().map(|r| (r.start, r.text.as_str(), r.bold)).collect();
        assert_eq!(texts, [(0, "ab", false), (3, "cd", false), (5, "EF", true)]);
    }

    #[test]
    fn characters_the_font_would_join_are_drawn_apart() {
        let (cells, _) = row(b"a != b -> c::d x.y", 20);
        let texts: Vec<String> = runs(&cells).into_iter().map(|r| r.text).collect();
        for ligature in ["!=", "->", "::"] {
            assert!(texts.iter().all(|t| !t.contains(ligature)), "{ligature} in {texts:?}");
        }
        assert!(texts.contains(&"x.y".to_string()), "a single one stays in its word: {texts:?}");
    }

    #[test]
    fn every_ansi_color_and_its_dim_reads_on_both_backgrounds() {
        let tokens = Tokens::bundled().unwrap();
        for theme in ["dark", "light"] {
            let palette = tokens.theme(theme).terminal;
            let colors = palette.ansi.iter().chain([&palette.foreground]);
            for color in colors {
                let dim = crate::screen::dim(*color);
                for fg in [*color, dim] {
                    let shown = readable(fg, palette.background);
                    let ratio = contrast(shown, palette.background);
                    assert!(ratio >= MIN_CONTRAST, "{theme}: {fg:?} is {ratio:.2} to 1");
                }
            }
        }
        let tokens_bg = tokens.theme("dark").terminal.background;
        let white = Rgba { r: 255, g: 255, b: 255, a: 255 };
        assert_eq!(readable(white, tokens_bg), white, "a readable color is left alone");
    }

    #[test]
    fn wide_and_non_ascii_glyphs_stand_alone_at_their_column() {
        let (cells, _) = row("a界b⏺c".as_bytes(), 10);
        let runs = runs(&cells);
        let placed: Vec<(usize, &str, usize)> =
            runs.iter().map(|r| (r.start, r.text.as_str(), r.cells)).collect();
        assert_eq!(placed, [(0, "a", 1), (1, "界", 2), (3, "b", 1), (4, "⏺", 1), (5, "c", 1)]);
    }

    #[test]
    fn backgrounds_merge_and_underlined_blanks_still_draw() {
        let (cells, background) = row(b"\x1b[41m  \x1b[42m \x1b[0m \x1b[4m  ", 8);
        let fills = fills(&cells, background);
        assert_eq!(fills.len(), 2);
        assert_eq!((fills[0].start, fills[0].end), (0, 2));
        assert_eq!((fills[1].start, fills[1].end), (2, 3));
        let runs = runs(&cells);
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].start, runs[0].cells, runs[0].underline), (4, 2, true));
    }
}
