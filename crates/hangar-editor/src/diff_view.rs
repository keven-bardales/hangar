//! Draws the review: the changed-files tree with "Visto" boxes and progress on the left, and
//! on the right every file's diff on a canvas, only the rows on screen, with the current
//! file's header pinned at the top.

use iced::alignment::Vertical;
use iced::keyboard;
use iced::mouse;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::{
    Column, Space, button, canvas::Canvas, column, container, row, scrollable, text, text_input,
    tooltip,
};
use iced::{
    Background, Border, Color, Element, Length, Point, Rectangle, Renderer, Size,
    Theme as IcedTheme,
};
use std::time::{Duration, Instant};

use hangar_files::diff::{Kind, Line, Status};
use hangar_files::review::changed_tree;

use crate::diff::{DiffMessage, DiffRow, DiffView, FILTER_INPUT, HUNK_ACTION_W, Notice};
use crate::highlight::Span;
use crate::theme::{Theme, with_alpha};
use crate::view::{MONO, UI, mono};

const MULTI_CLICK: Duration = Duration::from_millis(400);
/// Width of one line-number column.
const NUMBER_COLS: usize = 5;

pub struct DiffCanvas<'a> {
    pub view: &'a DiffView,
    pub focused: bool,
}

#[derive(Default)]
pub struct DiffCanvasState {
    last_click: Option<(Instant, u8, usize)>,
    wheel: f32,
    /// The rows of wheel notches still on their way, and the last frame's time.
    glide: Option<crate::glide::Glide>,
    frame: Option<Instant>,
}

impl canvas::Program<DiffMessage> for DiffCanvas<'_> {
    type State = DiffCanvasState;

    fn update(
        &self,
        state: &mut DiffCanvasState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<DiffMessage>> {
        let v = self.view;
        if bounds.size() != v.size {
            return Some(Action::publish(DiffMessage::Resized(bounds.size())));
        }
        let cell_h = v.metrics.cell_h;
        match event {
            Event::Window(iced::window::Event::RedrawRequested(at)) => {
                state.frame = Some(*at);
                let (rows, arrived) = state.glide.as_mut()?.step(*at);
                if arrived {
                    state.glide = None;
                }
                match (rows != 0.0, state.glide.is_some()) {
                    (true, _) => Some(Action::publish(DiffMessage::Wheel(rows))),
                    (false, true) => Some(Action::request_redraw()),
                    (false, false) => None,
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { y, .. },
            }) => {
                cursor.position_in(bounds)?;
                // A notch arrives a row at a time.
                let now = crate::glide::start(state.frame);
                crate::glide::Glide::push(&mut state.glide, -y * 3.0, now);
                let (rows, _) = state.glide.as_mut()?.step(now + crate::glide::FIRST_FRAME);
                let action = match rows != 0.0 {
                    true => Action::publish(DiffMessage::Wheel(rows)),
                    false => Action::request_redraw(),
                };
                Some(action.and_capture())
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key, physical_key, modifiers, ..
            }) if self.focused => Some(
                Action::publish(DiffMessage::Key {
                    key: key.clone(),
                    physical: *physical_key,
                    modifiers: *modifiers,
                })
                .and_capture(),
            ),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                if at.x > bounds.width - 12.0 {
                    return Some(
                        Action::publish(DiffMessage::ScrollTo(at.y / bounds.height)).and_capture(),
                    );
                }
                let row = (at.y / cell_h).floor().max(0.0) as usize;
                let clicks = match state.last_click {
                    Some((when, n, r)) if when.elapsed() < MULTI_CLICK && r == row => n % 3 + 1,
                    _ => 1,
                };
                state.last_click = Some((Instant::now(), clicks, row));
                Some(Action::publish(DiffMessage::Press { row, x: at.x, clicks }).and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                state.glide = None;
                let rows = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => -y * 3.0,
                    mouse::ScrollDelta::Pixels { y, .. } => {
                        state.wheel += *y;
                        let whole = (state.wheel / cell_h).trunc();
                        state.wheel -= whole * cell_h;
                        -whole
                    }
                };
                (rows != 0.0).then(|| Action::publish(DiffMessage::Wheel(rows)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &DiffCanvasState,
        renderer: &Renderer,
        _theme: &IcedTheme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        vec![
            self.view.cache.draw(renderer, bounds, |frame| {
                paint(self.view, self.focused, frame, bounds.size())
            }),
        ]
    }

    fn mouse_interaction(
        &self,
        _state: &DiffCanvasState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

fn rect(frame: &mut Frame, x: f32, y: f32, w: f32, h: f32, color: Color) {
    frame.fill_rectangle(Point::new(x, y), Size::new(w.max(0.0), h), color);
}

/// Char columns of a line's changed words, from their byte ranges.
fn word_cols(line: &Line) -> Vec<(usize, usize)> {
    line.words
        .iter()
        .map(|w| {
            let start = line.text.get(..w.start).map_or(0, |s| s.chars().count());
            let end = line.text.get(..w.end).map_or(start, |s| s.chars().count());
            (start, end)
        })
        .collect()
}

/// A line's text, its colours and its changed words in columns.
type Body<'a> = (&'a str, &'a [Span], Vec<(usize, usize)>);

/// Draws one side of a line: the number, a +/- mark, the word marks and the coloured code.
#[allow(clippy::too_many_arguments)]
fn draw_side(
    frame: &mut Frame,
    v: &DiffView,
    x: f32,
    width: f32,
    y: f32,
    number: Option<u32>,
    kind: Option<Kind>,
    body: Option<Body<'_>>,
    second_number: Option<Option<u32>>,
) {
    let t = &v.theme;
    let m = v.metrics;
    let (bg, mark, mark_color, word) = match kind {
        Some(Kind::Added) => (t.added_bg, "+", t.added_fg, t.added_word),
        Some(Kind::Removed) => (t.removed_bg, "-", t.removed_fg, t.removed_word),
        Some(Kind::Context) => (Color::TRANSPARENT, " ", t.text_tertiary, Color::TRANSPARENT),
        None => (with_alpha(t.panel, 0.6), " ", t.text_tertiary, Color::TRANSPARENT),
    };
    rect(frame, x, y, width, m.cell_h, bg);
    let mut cx = x + 6.0;
    let numbers: Vec<Option<u32>> = match second_number {
        Some(second) => vec![number, second],
        None => vec![number],
    };
    for n in numbers {
        if let Some(n) = n {
            let label = format!("{n:>NUMBER_COLS$}");
            frame.fill_text(mono(
                label,
                Point::new(cx, y),
                with_alpha(mark_color, 0.75),
                m.font_size,
                m.cell_h,
            ));
        }
        cx += (NUMBER_COLS as f32 + 1.0) * m.cell_w;
    }
    frame.fill_text(mono(mark.into(), Point::new(cx, y), mark_color, m.font_size, m.cell_h));
    cx += 2.0 * m.cell_w;
    let Some((body, spans, words)) = body else { return };
    let max_cols = ((x + width - cx) / m.cell_w).max(0.0) as usize;
    for (a, b) in words {
        let a = a.min(max_cols);
        let b = b.min(max_cols);
        if b > a {
            frame.fill_rectangle(
                Point::new(cx + a as f32 * m.cell_w, y + 1.0),
                Size::new((b - a) as f32 * m.cell_w, m.cell_h - 2.0),
                word,
            );
        }
    }
    let mut hint = 0usize;
    let mut run = String::new();
    let mut run_col = 0;
    let mut run_color = t.syntax.plain;
    let mut col = 0usize;
    let flush = |frame: &mut Frame, run: &mut String, at: usize, color: Color| {
        if !run.is_empty() {
            frame.fill_text(mono(
                std::mem::take(run),
                Point::new(cx + at as f32 * m.cell_w, y),
                color,
                m.font_size,
                m.cell_h,
            ));
        }
    };
    for (i, c) in body.chars().enumerate() {
        if col >= max_cols {
            break;
        }
        while hint < spans.len() && spans[hint].end <= i {
            hint += 1;
        }
        let style = match spans.get(hint) {
            Some(s) if s.start <= i => s.style,
            _ => crate::theme::Style::Plain,
        };
        let color = t.color(style);
        let space = c == ' ' || c == '\t';
        if space || !c.is_ascii() || color != run_color {
            flush(frame, &mut run, run_col, run_color);
        }
        if !space {
            if c.is_ascii() {
                if run.is_empty() {
                    run_col = col;
                    run_color = color;
                }
                run.push(c);
            } else {
                frame.fill_text(mono(
                    c.to_string(),
                    Point::new(cx + col as f32 * m.cell_w, y),
                    color,
                    m.font_size,
                    m.cell_h,
                ));
            }
        }
        col += if c == '\t' { 4 } else { 1 };
    }
    flush(frame, &mut run, run_col, run_color);
}

fn status_color(t: &Theme, status: Status) -> Color {
    match status {
        Status::Added => t.ok,
        Status::Deleted => t.danger,
        Status::Modified => t.warning,
        Status::Renamed => t.accent,
    }
}

fn paint_header(frame: &mut Frame, v: &DiffView, file: usize, y: f32, width: f32, pinned: bool) {
    let t = &v.theme;
    let m = v.metrics;
    let f = &v.files[file];
    let d = &f.diff;
    rect(frame, 0.0, y, width, m.cell_h, t.elevated);
    rect(
        frame,
        0.0,
        y + m.cell_h - 1.0,
        width,
        1.0,
        if pinned { t.border } else { t.border_subtle },
    );
    let folded = v.folded.contains(&file);
    let cx = 12.0;
    let cy = y + m.cell_h / 2.0;
    let arrow = if folded {
        Path::new(|p| {
            p.move_to(Point::new(cx - 2.0, cy - 4.0));
            p.line_to(Point::new(cx + 2.5, cy));
            p.line_to(Point::new(cx - 2.0, cy + 4.0));
        })
    } else {
        Path::new(|p| {
            p.move_to(Point::new(cx - 4.0, cy - 2.0));
            p.line_to(Point::new(cx, cy + 2.5));
            p.line_to(Point::new(cx + 4.0, cy - 2.0));
        })
    };
    frame.stroke(&arrow, Stroke::default().with_color(t.text_secondary).with_width(1.4));
    let mut x = 26.0;
    frame.fill_text(mono(
        d.status.mark().into(),
        Point::new(x, y),
        status_color(t, d.status),
        m.font_size,
        m.cell_h,
    ));
    x += 2.0 * m.cell_w;
    let path = match &d.from {
        Some(from) => format!("{from} → {}", d.path),
        None => d.path.clone(),
    };
    let path_cols = path.chars().count();
    frame.fill_text(mono(path, Point::new(x, y), t.text, m.font_size, m.cell_h));
    x += (path_cols + 2) as f32 * m.cell_w;
    let added = format!("+{}", d.added);
    let removed = format!("-{}", d.removed);
    let added_cols = added.chars().count() + 1;
    frame.fill_text(mono(added, Point::new(x, y), t.added_fg, m.font_size, m.cell_h));
    frame.fill_text(mono(
        removed,
        Point::new(x + added_cols as f32 * m.cell_w, y),
        t.removed_fg,
        m.font_size,
        m.cell_h,
    ));
    // "Visto" box on the right.
    let viewed = v.viewed.is_viewed(d);
    let bx = width - 84.0;
    let box_y = y + (m.cell_h - 12.0) / 2.0;
    let square = Path::rounded_rectangle(Point::new(bx, box_y), Size::new(12.0, 12.0), 3.0.into());
    if viewed {
        frame.fill(&square, t.accent);
        let check = Path::new(|p| {
            p.move_to(Point::new(bx + 2.5, box_y + 6.0));
            p.line_to(Point::new(bx + 5.0, box_y + 8.5));
            p.line_to(Point::new(bx + 9.5, box_y + 3.5));
        });
        frame.stroke(&check, Stroke::default().with_color(t.bg).with_width(1.8));
    } else {
        frame.stroke(&square, Stroke::default().with_color(t.border_strong).with_width(1.0));
    }
    frame.fill_text(ui_text(
        "Visto".into(),
        Point::new(bx + 18.0, y),
        if viewed { t.accent } else { t.text_secondary },
        m.cell_h,
    ));
}

fn ui_text(content: String, at: Point, color: Color, line: f32) -> canvas::Text {
    canvas::Text {
        content,
        position: at,
        color,
        size: iced::Pixels(12.0),
        line_height: iced::widget::text::LineHeight::Absolute(iced::Pixels(line)),
        font: UI,
        align_y: Vertical::Top,
        ..Default::default()
    }
}

fn paint(v: &DiffView, focused: bool, frame: &mut Frame, size: Size) {
    let t = &v.theme;
    let m = v.metrics;
    rect(frame, 0.0, 0.0, size.width, size.height, t.bg);
    let width = size.width - 12.0;
    let count = v.visible_rows();
    for k in 0..count {
        let index = v.top + k;
        let Some(item) = v.rows.get(index) else { break };
        let y = k as f32 * m.cell_h;
        let colors = item.file().and_then(|f| v.colors.get(f)).and_then(Option::as_ref);
        let old_spans = |n: Option<u32>| {
            n.and_then(|n| colors.and_then(|c| c.old.get(&n))).map(Vec::as_slice).unwrap_or(&[])
        };
        let new_spans = |n: Option<u32>| {
            n.and_then(|n| colors.and_then(|c| c.new.get(&n))).map(Vec::as_slice).unwrap_or(&[])
        };
        match *item {
            DiffRow::Spacer => {}
            DiffRow::FileHeader { file } => paint_header(frame, v, file, y, width, false),
            DiffRow::Notice { file, notice } => {
                let d = &v.files[file].diff;
                let label = match notice {
                    Notice::Binary => "Archivo binario: no hay diff de texto.".to_string(),
                    Notice::Large => format!(
                        "Diff grande: {} líneas cambiadas. Clic o Enter para cargarlo.",
                        d.added + d.removed
                    ),
                    Notice::RenameOnly => {
                        "Solo cambió el nombre; el contenido es el mismo.".to_string()
                    }
                    Notice::Empty => "Archivo vacío.".to_string(),
                    Notice::Mode => match &v.files[file].mode {
                        Some((a, b)) => format!("Modo {a} → {b}"),
                        None => String::new(),
                    },
                };
                frame.fill_text(ui_text(label, Point::new(26.0, y), t.text_secondary, m.cell_h));
            }
            DiffRow::Gap { start, end, .. } => {
                rect(frame, 0.0, y, width, m.cell_h, t.hunk_bg);
                let lines = end + 1 - start;
                let can_open = item.file().is_some_and(|f| v.files[f].text.is_some());
                let label = if lines == 1 {
                    "1 línea sin cambios".to_string()
                } else {
                    format!("{lines} líneas sin cambios")
                };
                let hint = if can_open {
                    "  ·  clic o Enter para ver"
                } else {
                    "  ·  clic para leer el archivo y verlas"
                };
                frame.fill_text(mono(
                    "⋯".into(),
                    Point::new(10.0, y),
                    t.accent,
                    m.font_size,
                    m.cell_h,
                ));
                frame.fill_text(ui_text(
                    format!("{label}{hint}"),
                    Point::new(28.0, y),
                    t.text_secondary,
                    m.cell_h,
                ));
            }
            DiffRow::Hunk { file, hunk } => {
                let h = &v.files[file].diff.hunks[hunk];
                rect(frame, 0.0, y, width, m.cell_h, t.hunk_bg);
                let mut label = format!(
                    "@@ -{},{} +{},{} @@",
                    h.old_start, h.old_count, h.new_start, h.new_count
                );
                if !h.section.is_empty() {
                    label.push(' ');
                    label.push_str(&h.section);
                }
                frame.fill_text(mono(
                    label,
                    Point::new(10.0, y),
                    with_alpha(t.accent, 0.9),
                    m.font_size,
                    m.cell_h,
                ));
                if let Some(action) = v.hunk_action {
                    let x = width - HUNK_ACTION_W;
                    rect(frame, x, y + 2.0, HUNK_ACTION_W - 6.0, m.cell_h - 4.0, t.accent_soft);
                    frame.fill_text(ui_text(
                        action.label().to_string(),
                        Point::new(x + 10.0, y),
                        t.accent,
                        m.cell_h,
                    ));
                }
            }
            DiffRow::Line { file, hunk, line } => {
                let l = &v.files[file].diff.hunks[hunk].lines[line];
                let spans =
                    if l.kind == Kind::Removed { old_spans(l.old) } else { new_spans(l.new) };
                draw_side(
                    frame,
                    v,
                    0.0,
                    width,
                    y,
                    l.old,
                    Some(l.kind),
                    Some((&l.text, spans, word_cols(l))),
                    Some(l.new),
                );
            }
            DiffRow::Split { file, hunk, left, right } => {
                let h = &v.files[file].diff.hunks[hunk];
                let half = width / 2.0;
                let side = |i: Option<usize>| i.map(|i| &h.lines[i]);
                match side(left) {
                    Some(l) => draw_side(
                        frame,
                        v,
                        0.0,
                        half,
                        y,
                        l.old,
                        Some(l.kind),
                        Some((&l.text, old_spans(l.old), word_cols(l))),
                        None,
                    ),
                    None => draw_side(frame, v, 0.0, half, y, None, None, None, None),
                }
                match side(right) {
                    Some(l) => draw_side(
                        frame,
                        v,
                        half,
                        half,
                        y,
                        l.new,
                        Some(l.kind),
                        Some((&l.text, new_spans(l.new), word_cols(l))),
                        None,
                    ),
                    None => draw_side(frame, v, half, half, y, None, None, None, None),
                }
                rect(frame, half, y, 1.0, m.cell_h, t.border_subtle);
            }
            DiffRow::Context { file, old, new } => {
                let text = v.files[file]
                    .text
                    .as_ref()
                    .and_then(|lines| lines.get((new as usize).checked_sub(1)?))
                    .map(String::as_str)
                    .unwrap_or("");
                let spans = new_spans(Some(new));
                if v.split {
                    let half = width / 2.0;
                    draw_side(
                        frame,
                        v,
                        0.0,
                        half,
                        y,
                        Some(old),
                        Some(Kind::Context),
                        Some((text, spans, Vec::new())),
                        None,
                    );
                    draw_side(
                        frame,
                        v,
                        half,
                        half,
                        y,
                        Some(new),
                        Some(Kind::Context),
                        Some((text, spans, Vec::new())),
                        None,
                    );
                    rect(frame, half, y, 1.0, m.cell_h, t.border_subtle);
                } else {
                    draw_side(
                        frame,
                        v,
                        0.0,
                        width,
                        y,
                        Some(old),
                        Some(Kind::Context),
                        Some((text, spans, Vec::new())),
                        Some(Some(new)),
                    );
                }
            }
        }
        if index == v.current && focused {
            rect(frame, 0.0, y, 3.0, m.cell_h, t.accent);
        }
    }
    if let Some(file) = v.sticky() {
        paint_header(frame, v, file, 0.0, width, true);
    }
    // Scrollbar with the hunks marked, as VS Code's overview ruler does.
    let total = v.rows.len().max(1) as f32;
    let x = size.width - 12.0;
    rect(frame, x, 0.0, 12.0, size.height, t.bg);
    for (i, r) in v.rows.iter().enumerate() {
        if let DiffRow::FileHeader { .. } = r {
            rect(frame, x + 2.0, i as f32 / total * size.height, 8.0, 1.0, t.border_strong);
        }
    }
    let h = (count as f32 / total * size.height).clamp(24.0, size.height);
    let y = v.top as f32 / total * size.height;
    frame.fill(
        &Path::rounded_rectangle(
            Point::new(x + 3.0, y.min(size.height - h)),
            Size::new(6.0, h),
            3.0.into(),
        ),
        with_alpha(t.text_tertiary, 0.35),
    );
}

// ---- the tree and the toolbar ----------------------------------------------------------

fn bg(color: Color) -> Option<Background> {
    Some(Background::Color(color))
}

fn changed_files<'a>(v: &'a DiffView) -> Element<'a, DiffMessage> {
    let t = v.theme;
    let (viewed, total) = v.progress();
    let fraction = if total == 0 { 0.0 } else { viewed as f32 / total as f32 };
    // FillPortion(0) still takes space, so an empty or full bar is drawn as one piece.
    let piece = |color: Color, portion: u16| {
        container(Space::new().height(4)).width(Length::FillPortion(portion)).style(move |_| {
            container::Style {
                background: bg(color),
                border: Border { radius: 2.0.into(), ..Default::default() },
                ..Default::default()
            }
        })
    };
    let done = (fraction * 1000.0).round() as u16;
    let bar = match done {
        0 => row![piece(t.border_subtle, 1)],
        1000 => row![piece(t.accent, 1)],
        _ => row![piece(t.accent, done), piece(t.border_subtle, 1000 - done)],
    };
    let filter = text_input("Filtrar archivos (t)", &v.filter)
        .id(FILTER_INPUT)
        .on_input(DiffMessage::Filter)
        .size(12)
        .padding([4, 8])
        .style(move |_, status| text_input::Style {
            background: Background::Color(t.bg),
            border: Border {
                color: if matches!(status, text_input::Status::Focused { .. }) {
                    t.focus
                } else {
                    t.border
                },
                width: 1.0,
                radius: 5.0.into(),
            },
            icon: t.text_tertiary,
            placeholder: t.text_tertiary,
            value: t.text,
            selection: t.selection,
        });
    let needle = v.filter.to_lowercase();
    let diffs: Vec<_> = v.files.iter().map(|f| f.diff.clone()).collect();
    let current = v.current_file();
    let mut list = Column::new();
    for entry in changed_tree(&diffs) {
        let indent = Space::new().width((entry.depth * 14) as f32);
        match entry.file {
            None => {
                if !needle.is_empty() {
                    continue;
                }
                list = list.push(
                    container(row![
                        indent,
                        text(format!("▾ {}", entry.label))
                            .size(12)
                            .font(UI)
                            .color(t.text_secondary)
                    ])
                    .padding([3, 8]),
                );
            }
            Some(file) => {
                let d = &v.files[file].diff;
                if !needle.is_empty() && !d.path.to_lowercase().contains(&needle) {
                    continue;
                }
                let viewed = v.viewed.is_viewed(d);
                let check =
                    button(text(if viewed { "☑" } else { "☐" }).size(13).color(if viewed {
                        t.accent
                    } else {
                        t.text_tertiary
                    }))
                    .padding(0)
                    .style(|_, _| button::Style { background: None, ..Default::default() })
                    .on_press(DiffMessage::ToggleViewed(file));
                let label = if needle.is_empty() { entry.label.clone() } else { d.path.clone() };
                let on = current == Some(file);
                let item = row![
                    indent,
                    check,
                    text(d.status.mark()).size(12).font(MONO).color(status_color(&t, d.status)),
                    text(label).size(12).font(MONO).color(if viewed {
                        t.text_tertiary
                    } else {
                        t.text
                    }),
                    Space::new().width(Length::Fill),
                    text(format!("+{}", d.added)).size(11).font(MONO).color(t.added_fg),
                    text(format!("-{}", d.removed)).size(11).font(MONO).color(t.removed_fg),
                ]
                .spacing(6)
                .align_y(Vertical::Center);
                list = list.push(
                    button(item)
                        .width(Length::Fill)
                        .padding([3, 8])
                        .style(move |_, status| button::Style {
                            background: if on {
                                bg(t.selected)
                            } else if matches!(status, button::Status::Hovered) {
                                bg(t.hover)
                            } else {
                                None
                            },
                            text_color: t.text,
                            border: Border::default(),
                            shadow: Default::default(),
                            snap: true,
                        })
                        .on_press(DiffMessage::Reveal(file)),
                );
            }
        }
    }
    let header = row![
        text(format!("{viewed} / {total} vistos")).size(12).font(UI).color(t.text_secondary),
        Space::new().width(Length::Fill),
        text(format!("{} archivos", total)).size(11).font(UI).color(t.text_tertiary),
    ];
    container(column![header, bar, filter, scrollable(list).height(Length::Fill)].spacing(8))
        .padding(10)
        .width(300)
        .height(Length::Fill)
        .style(move |_| container::Style { background: bg(t.panel), ..Default::default() })
        .into()
}

fn toolbar<'a>(v: &'a DiffView) -> Element<'a, DiffMessage> {
    let t = v.theme;
    let added: usize = v.files.iter().map(|f| f.diff.added).sum();
    let removed: usize = v.files.iter().map(|f| f.diff.removed).sum();
    let segment = |label: &'a str, on: bool, message: DiffMessage| {
        button(text(label).size(12).font(UI))
            .padding([4, 10])
            .style(move |_, status| button::Style {
                background: if on {
                    bg(t.accent_soft)
                } else if matches!(status, button::Status::Hovered) {
                    bg(t.hover)
                } else {
                    None
                },
                text_color: if on { t.accent } else { t.text_secondary },
                border: Border { color: t.border, width: 1.0, radius: 5.0.into() },
                shadow: Default::default(),
                snap: true,
            })
            .on_press(message)
    };
    let tip = |content: iced::widget::Button<'a, DiffMessage>, words: &'a str| {
        let words = container(text(words).size(12).font(UI).color(t.text)).padding([4, 8]).style(
            move |_| container::Style {
                background: bg(t.elevated),
                border: Border { color: t.border, width: 1.0, radius: 4.0.into() },
                ..Default::default()
            },
        );
        tooltip(content, words, tooltip::Position::Bottom)
    };
    // Too narrow for two columns, the diff is in line whatever is chosen: no switch to show,
    // and the title is the tab's.
    let narrow = v.size.width < crate::diff::SPLIT_MIN_WIDTH;
    let mut line = row![].spacing(8).align_y(Vertical::Center);
    if !narrow {
        line = line.push(text(v.title.clone()).size(13).font(UI).color(t.text));
    }
    line = line
        .push(text(format!("{} archivos", v.files.len())).size(12).font(UI).color(t.text_tertiary))
        .push(text(format!("+{added}")).size(12).font(MONO).color(t.added_fg))
        .push(text(format!("-{removed}")).size(12).font(MONO).color(t.removed_fg))
        .push(Space::new().width(Length::Fill));
    if !narrow {
        line = line
            .push(segment("Lado a lado", v.split, DiffMessage::SetSplit(true)))
            .push(segment("En línea", !v.split, DiffMessage::SetSplit(false)));
    }
    container(
        line.push(
            row![
                tip(
                    segment("Solo el diff", !v.full, DiffMessage::SetFull(false)),
                    "Las líneas que cambiaron y tres de contexto"
                ),
                tip(
                    segment("Archivo completo", v.full, DiffMessage::SetFull(true)),
                    "Todo el archivo, con los cambios marcados adentro"
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        ),
    )
    .padding([6, 12])
    .height(38)
    .width(Length::Fill)
    .align_y(Vertical::Center)
    .style(move |_| container::Style {
        background: bg(t.panel),
        border: Border { color: t.border_subtle, width: 1.0, radius: 0.0.into() },
        ..Default::default()
    })
    .into()
}

/// Below this width the tree of changed files gives its room to the diff: the file headers in
/// the diff and the hunk keys still move between files.
pub const TREE_MIN_WIDTH: f32 = 560.0;

/// The whole review: tree on the left, toolbar and diff on the right, sized by the room it
/// gets, not by the window.
pub fn view(v: &DiffView, focused: bool) -> Element<'_, DiffMessage> {
    iced::widget::responsive(move |size| {
        let canvas =
            Canvas::new(DiffCanvas { view: v, focused }).width(Length::Fill).height(Length::Fill);
        let diff = column![toolbar(v), canvas].width(Length::Fill);
        match size.width < TREE_MIN_WIDTH {
            true => diff.height(Length::Fill).into(),
            false => row![changed_files(v), diff].height(Length::Fill).into(),
        }
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_marks_turn_byte_ranges_into_columns() {
        let line = Line {
            kind: Kind::Added,
            old: None,
            new: Some(1),
            text: "año = 2".into(),
            words: vec![hangar_files::diff::Span { start: 6, end: 7 }],
        };
        assert_eq!(word_cols(&line), [(5, 6)]);
    }
}
