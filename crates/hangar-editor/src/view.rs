//! Draws an editor on a canvas and turns mouse and keys on it into messages, with the find
//! bar, the small boxes (go to line, rename, outline), the list of places and the status bar
//! as ordinary widgets around it.

use iced::alignment::{Horizontal, Vertical};
use iced::keyboard;
use iced::mouse;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{
    Column, Space, button, column, container, mouse_area, row, scrollable, stack, text, text_input,
};
use iced::{
    Background, Border, Color, Element, Font, Length, Padding, Pixels, Point, Rectangle, Renderer,
    Size, Theme as IcedTheme,
};
use std::time::{Duration, Instant};

use crate::editor::{
    Editor, FIND_INPUT, FindOption, MARGIN_COLUMN, Message, OVERLAY_INPUT, Overlay, Pointer,
    REPLACE_INPUT, Screen, filter_symbols,
};
use crate::glide::{self, Glide};
use crate::glue::{self, Severity};
use crate::highlight::Span;
use crate::layout::{self, MAX_DRAWN_COLUMNS};
use crate::theme::{Style, Theme, with_alpha};

pub const MONO: Font = Font::with_name("JetBrains Mono");
pub const UI: Font = Font::with_name("Inter");
const MULTI_CLICK: Duration = Duration::from_millis(400);

/// The canvas half of the editor.
pub struct EditorCanvas<'a> {
    pub editor: &'a Editor,
    /// Keys reach the editor only while the host says it has focus.
    pub focused: bool,
}

#[derive(Default)]
pub struct CanvasState {
    last_click: Option<(Instant, u8, isize)>,
    dragging: bool,
    modifiers: keyboard::Modifiers,
    wheel: f32,
    /// The text cell the pointer was last reported on, so a move inside one cell costs no
    /// message.
    resting: Option<(isize, i32)>,
    /// The rows of wheel notches still on their way, and the last frame's time.
    glide: Option<Glide>,
    frame: Option<Instant>,
}

pub(crate) fn mono(content: String, at: Point, color: Color, size: f32, line: f32) -> Text {
    // Basic shaping draws ASCII without the font's ligatures (`=>` stays two chars), which
    // tokens.toml turns off; other scripts need the full shaper.
    let shaping = if content.is_ascii() {
        iced::widget::text::Shaping::Basic
    } else {
        iced::widget::text::Shaping::Advanced
    };
    // Right to left text is placed against the width, so an endless one puts it at infinity;
    // twice the font size a character holds any run on its line.
    let max_width = (content.chars().count() as f32 * 2.0 + 1.0) * size;
    Text {
        content,
        position: at,
        max_width,
        color,
        size: Pixels(size),
        line_height: iced::widget::text::LineHeight::Absolute(Pixels(line)),
        font: MONO,
        align_x: iced::widget::text::Alignment::Left,
        align_y: Vertical::Top,
        shaping,
    }
}

impl canvas::Program<Message> for EditorCanvas<'_> {
    type State = CanvasState;

    fn update(
        &self,
        state: &mut CanvasState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let e = self.editor;
        if bounds.size() != e.size {
            return Some(Action::publish(Message::Resized(bounds.size())));
        }
        let cell_h = e.metrics.cell_h;
        match event {
            Event::Window(iced::window::Event::RedrawRequested(at)) => {
                state.frame = Some(*at);
                let (rows, arrived) = state.glide.as_mut()?.step(*at);
                if arrived {
                    state.glide = None;
                }
                let wheel = Message::Pointer(Pointer::Wheel { rows, columns: 0.0 });
                match (rows != 0.0, state.glide.is_some()) {
                    (true, _) => Some(Action::publish(wheel)),
                    (false, true) => Some(Action::request_redraw()),
                    (false, false) => None,
                }
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.modifiers = *m;
                None
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                text,
                ..
            }) if self.focused => {
                state.modifiers = *modifiers;
                Some(
                    Action::publish(Message::Key {
                        key: key.clone(),
                        physical: *physical_key,
                        modifiers: *modifiers,
                        text: text.as_ref().map(|t| t.to_string()),
                    })
                    .and_capture(),
                )
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                if at.x > bounds.width - e.right_width() {
                    return Some(
                        Action::publish(Message::ScrollTo(at.y / bounds.height)).and_capture(),
                    );
                }
                let row = (at.y / cell_h).floor() as isize;
                let clicks = match state.last_click {
                    Some((when, n, r)) if when.elapsed() < MULTI_CLICK && r == row => n % 3 + 1,
                    _ => 1,
                };
                state.last_click = Some((Instant::now(), clicks, row));
                state.dragging = true;
                Some(
                    Action::publish(Message::Pointer(Pointer::Press {
                        row,
                        x: at.x,
                        clicks,
                        modifiers: state.modifiers,
                    }))
                    .and_capture(),
                )
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.dragging => {
                let y = position.y - bounds.y;
                let row = (y / cell_h).floor() as isize;
                Some(Action::publish(Message::Pointer(Pointer::Drag {
                    row,
                    x: position.x - bounds.x,
                })))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let Some(at) = cursor.position_in(bounds) else {
                    return state
                        .resting
                        .take()
                        .map(|_| Action::publish(Message::Pointer(Pointer::Away)));
                };
                let cell = ((at.y / cell_h).floor() as isize, (at.x / e.metrics.cell_w) as i32);
                if state.resting == Some(cell) {
                    return None;
                }
                state.resting = Some(cell);
                Some(Action::publish(Message::Pointer(Pointer::Rest { row: cell.0, x: at.x })))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.dragging => {
                state.dragging = false;
                Some(Action::publish(Message::Pointer(Pointer::Release)))
            }
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x, y },
            }) if *x == 0.0 && !state.modifiers.shift() => {
                cursor.position_in(bounds)?;
                // A notch arrives a row at a time.
                let now = glide::start(state.frame);
                Glide::push(&mut state.glide, -y * 3.0, now);
                let (rows, _) = state.glide.as_mut()?.step(now + glide::FIRST_FRAME);
                let action = match rows != 0.0 {
                    true => {
                        Action::publish(Message::Pointer(Pointer::Wheel { rows, columns: 0.0 }))
                    }
                    false => Action::request_redraw(),
                };
                Some(action.and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                state.glide = None;
                let (x, y) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (*x * 3.0, *y * 3.0),
                    mouse::ScrollDelta::Pixels { x, y } => {
                        state.wheel += *y;
                        let whole = (state.wheel / cell_h).trunc();
                        state.wheel -= whole * cell_h;
                        (*x / e.metrics.cell_w, whole)
                    }
                };
                let (rows, columns) = if state.modifiers.shift() { (0.0, -y) } else { (-y, -x) };
                Some(
                    Action::publish(Message::Pointer(Pointer::Wheel { rows, columns }))
                        .and_capture(),
                )
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &CanvasState,
        renderer: &Renderer,
        _theme: &IcedTheme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let geometry = self
            .editor
            .cache
            .draw(renderer, bounds, |frame| paint(self.editor, self.focused, frame, bounds.size()));
        vec![geometry]
    }

    fn mouse_interaction(
        &self,
        _state: &CanvasState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        match cursor.position_in(bounds) {
            Some(at)
                if at.x >= self.editor.text_x()
                    && at.x < bounds.width - self.editor.right_width() =>
            {
                mouse::Interaction::Text
            }
            Some(_) => mouse::Interaction::Pointer,
            None => mouse::Interaction::default(),
        }
    }
}

/// The colour of a line's chars, one entry per char drawn.
fn style_at(spans: &[Span], col: usize, hint: &mut usize) -> Style {
    while *hint < spans.len() && spans[*hint].end <= col {
        *hint += 1;
    }
    match spans.get(*hint) {
        Some(s) if s.start <= col => s.style,
        _ => Style::Plain,
    }
}

/// Draws a line's chars `start..end` from screen column `left`, in runs of one colour. ASCII
/// shares runs; other chars stand alone at their column so a font fallback cannot shift the
/// rest of the line.
#[allow(clippy::too_many_arguments)]
fn draw_code(
    frame: &mut Frame,
    e: &Editor,
    chars: &[char],
    spans: &[Span],
    start: usize,
    end: usize,
    base_v: usize,
    x0: f32,
    y: f32,
    max_cols: usize,
) {
    let t = &e.theme;
    let m = e.metrics;
    let tab = e.indent.tab_width.max(1);
    let mut hint = 0;
    let mut run = String::new();
    let mut run_col = 0usize;
    let mut run_color = t.syntax.plain;
    let mut v = base_v;
    let flush = |frame: &mut Frame, run: &mut String, col: usize, color: Color| {
        if !run.is_empty() {
            let x = x0 + col as f32 * m.cell_w;
            frame.fill_text(mono(
                std::mem::take(run),
                Point::new(x, y),
                color,
                m.font_size,
                m.cell_h,
            ));
        }
    };
    let left = e.left;
    for (i, c) in chars.iter().enumerate().take(end.min(MAX_DRAWN_COLUMNS)).skip(start) {
        let width = if *c == '\t' { tab - v % tab } else { 1 };
        let rel = v - base_v;
        let visible = rel >= left && rel < left + max_cols;
        let style = style_at(spans, i, &mut hint);
        let color = t.color(style);
        let whitespace = *c == ' ' || *c == '\t';
        if !visible || whitespace || !c.is_ascii() || color != run_color {
            flush(frame, &mut run, run_col, run_color);
        }
        if visible {
            let col = rel - left;
            if whitespace {
                if e.show_whitespace {
                    let mark = if *c == '\t' { "→" } else { "·" };
                    let x = x0 + col as f32 * m.cell_w;
                    frame.fill_text(mono(
                        mark.into(),
                        Point::new(x, y),
                        with_alpha(t.text_disabled, 0.9),
                        m.font_size,
                        m.cell_h,
                    ));
                }
            } else if c.is_ascii() {
                if run.is_empty() {
                    run_col = col;
                    run_color = color;
                }
                run.push(*c);
            } else {
                let x = x0 + col as f32 * m.cell_w;
                frame.fill_text(mono(
                    c.to_string(),
                    Point::new(x, y),
                    color,
                    m.font_size,
                    m.cell_h,
                ));
            }
        }
        v += width;
        if v - base_v >= left + max_cols {
            break;
        }
    }
    flush(frame, &mut run, run_col, run_color);
}

fn rect(frame: &mut Frame, x: f32, y: f32, w: f32, h: f32, color: Color) {
    frame.fill_rectangle(Point::new(x, y), Size::new(w.max(0.0), h), color);
}

fn outline(frame: &mut Frame, x: f32, y: f32, w: f32, h: f32, color: Color) {
    frame.stroke(
        &Path::rectangle(Point::new(x + 0.5, y + 0.5), Size::new(w - 1.0, h - 1.0)),
        Stroke::default().with_color(color).with_width(1.0),
    );
}

fn paint(e: &Editor, focused: bool, frame: &mut Frame, size: Size) {
    let t = &e.theme;
    let m = e.metrics;
    let buffer = &e.buffer;
    let tab = e.indent.tab_width.max(1);
    rect(frame, 0.0, 0.0, size.width, size.height, t.bg);
    let text_x = e.text_x();
    let right = size.width - e.right_width();
    let cols = text_cols(e, size.width);
    let screen = e.screen();
    let primary = buffer.primary();
    let cursor_line = buffer.line_of(primary.head);
    let all_empty = buffer.selections().iter().all(|s| s.is_empty());
    let bracket = e.bracket_pair();
    let find = e.find.as_ref();
    let digits = buffer.len_lines().max(100).ilog10() as usize + 1;
    let x_of = |v: usize| text_x + (v as f32 - e.left as f32) * m.cell_w;

    for (i, item) in screen.iter().enumerate() {
        let y = i as f32 * m.cell_h;
        let Screen::Text(r) = item else { continue };
        let line_start = buffer.line_start(r.line);
        let line_text = buffer.line(r.line);
        let chars: Vec<char> = line_text.chars().collect();
        let base_v = layout::visual_col(&line_text, r.start, tab);
        let v_of = |col: usize| layout::visual_col(&line_text, col.min(chars.len()), tab) - base_v;
        let last_part = r.end >= chars.len();
        if r.line == cursor_line && all_empty {
            rect(frame, 0.0, y, right, m.cell_h, t.hover);
        }
        // Gutter: number, then the fold arrow.
        if r.part == 0 {
            let number = format!("{:>digits$}", r.line + 1);
            let color = if r.line == cursor_line { t.text } else { t.text_tertiary };
            frame.fill_text(mono(number, Point::new(8.0, y), color, m.font_size, m.cell_h));
            let folded = e.folds.is_folded(r.line);
            if folded || e.foldable(r.line) {
                let cx = text_x - 10.0 - 7.0;
                let cy = y + m.cell_h / 2.0;
                let arrow = if folded {
                    Path::new(|p| {
                        p.move_to(Point::new(cx - 2.5, cy - 4.0));
                        p.line_to(Point::new(cx + 2.5, cy));
                        p.line_to(Point::new(cx - 2.5, cy + 4.0));
                    })
                } else {
                    Path::new(|p| {
                        p.move_to(Point::new(cx - 4.0, cy - 2.0));
                        p.line_to(Point::new(cx, cy + 2.5));
                        p.line_to(Point::new(cx + 4.0, cy - 2.0));
                    })
                };
                let color = if folded { t.text_secondary } else { t.text_disabled };
                frame.stroke(&arrow, Stroke::default().with_color(color).with_width(1.4));
            }
            if let Some(d) = e.diagnostics.iter().find(|d| d.span.start.line as usize == r.line) {
                let color = match d.severity {
                    Severity::Error => t.danger,
                    Severity::Warning => t.warning,
                    Severity::Info => t.accent,
                };
                rect(frame, 2.0, y + 3.0, 2.0, m.cell_h - 6.0, color);
            }
        }
        // Find matches, then selections, under the text.
        let row_from = line_start + r.start;
        let row_to = line_start + r.end;
        if let Some(bar) = find {
            let ranges = &bar.matches.ranges;
            let first = ranges.partition_point(|m| m.end <= row_from);
            for (k, mr) in ranges.iter().enumerate().skip(first) {
                if mr.start > row_to {
                    break;
                }
                let a = v_of(mr.start.max(row_from) - line_start);
                let b = v_of(mr.end.min(row_to) - line_start);
                rect(frame, x_of(a), y, (b - a) as f32 * m.cell_w, m.cell_h, t.find_match);
                if bar.current == Some(k) {
                    outline(
                        frame,
                        x_of(a),
                        y,
                        (b - a).max(1) as f32 * m.cell_w,
                        m.cell_h,
                        t.warning,
                    );
                }
            }
        }
        for s in buffer.selections().iter().filter(|s| !s.is_empty()) {
            if s.end() < row_from || s.start() > row_to {
                continue;
            }
            let a = v_of(s.start().max(row_from) - line_start);
            let b = v_of(s.end().min(row_to) - line_start);
            // A selection running past the line end covers its newline as half a cell.
            let tail = if s.end() > row_to && last_part { 0.5 } else { 0.0 };
            rect(frame, x_of(a), y, ((b - a) as f32 + tail) * m.cell_w, m.cell_h, t.selection);
        }
        if let Some((open, close)) = bracket {
            for at in [open, close] {
                if at >= row_from && at < row_to.max(row_from + 1) && at < line_start + chars.len()
                {
                    let v = v_of(at - line_start);
                    outline(frame, x_of(v), y, m.cell_w, m.cell_h, t.border_strong);
                }
            }
        }
        let spans = e.highlights.line(r.line).unwrap_or(&[]);
        draw_code(frame, e, &chars, spans, r.start, r.end, base_v, text_x, y, cols);
        // Squiggles under diagnostics on this row.
        for d in e.diagnostics.iter() {
            let (s, en) = (
                glue::point_to_offset(buffer, d.span.start),
                glue::point_to_offset(buffer, d.span.end),
            );
            if en < row_from || s > row_to {
                continue;
            }
            let a = v_of(s.max(row_from) - line_start);
            let b = v_of(en.min(row_to) - line_start).max(a + 1);
            let color = match d.severity {
                Severity::Error => t.danger,
                Severity::Warning => t.warning,
                Severity::Info => t.accent,
            };
            let base = y + m.cell_h - 2.0;
            let wave = Path::new(|p| {
                let mut x = x_of(a);
                let end = x_of(b);
                p.move_to(Point::new(x, base));
                let mut up = true;
                while x < end {
                    x += 2.0;
                    p.line_to(Point::new(x, if up { base - 2.0 } else { base }));
                    up = !up;
                }
            });
            frame.stroke(&wave, Stroke::default().with_color(color).with_width(1.0));
        }
        if last_part && e.folds.is_folded(r.line) {
            let v = v_of(chars.len()) + 1;
            let x = x_of(v);
            frame.fill_rectangle(
                Point::new(x, y + 3.0),
                Size::new(3.0 * m.cell_w, m.cell_h - 6.0),
                t.accent_soft,
            );
            frame.fill_text(mono(
                "⋯".into(),
                Point::new(x + m.cell_w, y),
                t.accent,
                m.font_size,
                m.cell_h,
            ));
        }
        // Cursors: a head at a wrap point belongs to the next row.
        for s in buffer.selections() {
            let on_row = s.head >= row_from && (s.head < row_to || (s.head == row_to && last_part));
            if on_row {
                let v = v_of(s.head - line_start);
                if v >= e.left {
                    let color = if focused { t.cursor } else { t.text_tertiary };
                    rect(frame, x_of(v) - 1.0, y + 1.0, 2.0, m.cell_h - 2.0, color);
                }
            }
        }
    }
    // The 100-column margin.
    if !e.wrap && MARGIN_COLUMN >= e.left {
        let x = x_of(MARGIN_COLUMN);
        if x < right {
            rect(frame, x, 0.0, 1.0, size.height, t.border_subtle);
        }
    }
    paint_peek(e, frame, &screen, size);
    // The rail is the scrollbar's own: a glyph wider than its cell stops at its edge.
    rect(frame, right, 0.0, e.right_width(), size.height, t.bg);
    if e.minimap && !e.large {
        paint_minimap(e, frame, size);
    }
    paint_scrollbar(e, frame, size);
}

fn paint_peek(e: &Editor, frame: &mut Frame, screen: &[Screen], size: Size) {
    let Some(peek) = &e.peek else { return };
    let Some(first) = screen.iter().position(|s| matches!(s, Screen::Peek(0))) else { return };
    let t = &e.theme;
    let m = e.metrics;
    let y0 = first as f32 * m.cell_h;
    let rows = screen[first..].iter().take_while(|s| matches!(s, Screen::Peek(_))).count();
    let h = rows as f32 * m.cell_h;
    let x0 = 8.0;
    let w = size.width - e.right_width() - 16.0;
    rect(frame, x0, y0, w, h, t.panel);
    rect(frame, x0, y0, w, 1.0, t.accent);
    rect(frame, x0, y0 + h - 1.0, w, 1.0, t.accent);
    // Header.
    rect(frame, x0, y0 + 1.0, w, m.cell_h, t.elevated);
    let name = peek.place.path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let header = format!("{name}:{}", peek.place.span.start.line + 1);
    frame.fill_text(mono(header, Point::new(x0 + 10.0, y0 + 1.0), t.text, m.font_size, m.cell_h));
    let hint = "Enter abre · Esc cierra";
    let hint_x = x0 + w - hint.chars().count() as f32 * m.cell_w - 10.0;
    frame.fill_text(mono(
        hint.into(),
        Point::new(hint_x, y0 + 1.0),
        t.text_tertiary,
        m.font_size,
        m.cell_h,
    ));
    let target = peek.place.span.start.line as usize;
    for (k, line) in peek.lines.iter().enumerate().take(rows.saturating_sub(2)) {
        let y = y0 + (k + 1) as f32 * m.cell_h + 2.0;
        let number = peek.first_line + k;
        if number == target {
            rect(frame, x0 + 1.0, y, w - 2.0, m.cell_h, t.hover);
        }
        frame.fill_text(mono(
            format!("{:>5}", number + 1),
            Point::new(x0 + 4.0, y),
            t.text_tertiary,
            m.font_size,
            m.cell_h,
        ));
        let chars: Vec<char> = line.chars().collect();
        let spans = peek.spans.get(k).map(Vec::as_slice).unwrap_or(&[]);
        let mut hint_i = 0;
        let mut col = 0usize;
        let x_text = x0 + 8.0 * m.cell_w;
        let max_cols = ((w - 8.0 * m.cell_w) / m.cell_w) as usize;
        for (i, c) in chars.iter().enumerate() {
            if col >= max_cols {
                break;
            }
            let style = style_at(spans, i, &mut hint_i);
            if !c.is_whitespace() {
                frame.fill_text(mono(
                    c.to_string(),
                    Point::new(x_text + col as f32 * m.cell_w, y),
                    e.theme.color(style),
                    m.font_size,
                    m.cell_h,
                ));
            }
            col += if *c == '\t' { 4 } else { 1 };
        }
    }
}

fn paint_minimap(e: &Editor, frame: &mut Frame, size: Size) {
    let t = &e.theme;
    let x0 = size.width - e.right_width();
    let w = e.right_width() - 12.0;
    rect(frame, x0, 0.0, w, size.height, t.bg);
    rect(frame, x0, 0.0, 1.0, size.height, t.border_subtle);
    let line_h = 2.0;
    let capacity = (size.height / line_h) as usize;
    let total = e.buffer.len_lines();
    let (rows, _) = e.grid();
    let first = e
        .top
        .0
        .saturating_sub(capacity.saturating_sub(rows) / 2)
        .min(total.saturating_sub(capacity));
    for k in 0..capacity.min(total - first) {
        let line = first + k;
        let text = e.buffer.line(line);
        let spans = e.highlights.line(line).unwrap_or(&[]);
        let y = k as f32 * line_h;
        let indent = text.chars().take_while(|c| c.is_whitespace()).count();
        let len = text.chars().count().min(160);
        if len <= indent {
            continue;
        }
        if spans.is_empty() {
            rect(
                frame,
                x0 + 4.0 + indent as f32 * 0.5,
                y,
                (len - indent) as f32 * 0.5,
                1.5,
                with_alpha(t.text_tertiary, 0.6),
            );
        } else {
            for s in spans {
                let a = s.start.max(indent).min(len);
                let b = s.end.min(len);
                if b > a {
                    rect(
                        frame,
                        x0 + 4.0 + a as f32 * 0.5,
                        y,
                        (b - a) as f32 * 0.5,
                        1.5,
                        with_alpha(t.color(s.style), 0.7),
                    );
                }
            }
        }
    }
    let vy = e.top.0.saturating_sub(first) as f32 * line_h;
    rect(frame, x0 + 1.0, vy, w - 1.0, rows as f32 * line_h, with_alpha(t.text, 0.06));
}

/// The columns of code that fit between the gutter and the right rail of a canvas `width`
/// wide. The canvas is drawn at its real size before the editor hears of it, so this never
/// trusts the size the editor last kept.
fn text_cols(e: &Editor, width: f32) -> usize {
    ((width - e.text_x() - e.right_width()) / e.metrics.cell_w).floor().max(0.0) as usize
}

fn paint_scrollbar(e: &Editor, frame: &mut Frame, size: Size) {
    let t = &e.theme;
    let x = size.width - 12.0;
    let total = e.buffer.len_lines().max(1) as f32;
    let (rows, _) = e.grid();
    if (rows as f32) < total {
        let h = (rows as f32 / total * size.height).max(24.0);
        let y = e.top.0 as f32 / total
            * (size.height - h).max(1.0)
            * (total / (total - rows as f32).max(1.0)).min(1.0);
        frame.fill(
            &Path::rounded_rectangle(
                Point::new(x + 3.0, y.min(size.height - h)),
                Size::new(6.0, h),
                3.0.into(),
            ),
            with_alpha(t.text_tertiary, 0.35),
        );
    }
    // Ticks for find matches and the cursor, as VS Code's overview ruler shows them.
    if let Some(bar) = &e.find {
        let step = (bar.matches.ranges.len() / 2000).max(1);
        for r in bar.matches.ranges.iter().step_by(step) {
            let y = e.buffer.line_of(r.start) as f32 / total * size.height;
            rect(frame, x + 2.0, y, 8.0, 2.0, t.warning);
        }
    }
    for d in &e.diagnostics {
        let y = d.span.start.line as f32 / total * size.height;
        rect(
            frame,
            x + 2.0,
            y,
            8.0,
            2.0,
            if d.severity == Severity::Error { t.danger } else { t.warning },
        );
    }
    let y = e.buffer.line_of(e.buffer.primary().head) as f32 / total * size.height;
    rect(frame, x + 1.0, y, 10.0, 2.0, t.cursor);
}

/// Where the hover card goes and its lines; drawn as a widget so the code under it does not
/// show through (canvas text always draws over canvas fills).
fn hover_card(e: &Editor) -> Option<(f32, f32, f32, Vec<String>)> {
    let (at, body) = e.hover.as_ref()?;
    let m = e.metrics;
    let size = e.size;
    let screen = e.screen();
    let line = e.buffer.line_of(*at);
    let row = screen.iter().position(|s| matches!(s, Screen::Text(r) if r.line == line))?;
    let width = 440f32.min(size.width - 20.0);
    let per_line = ((width - 24.0) / m.cell_w).max(10.0) as usize;
    let mut lines: Vec<String> = Vec::new();
    for raw in body.lines().take(14) {
        let chars: Vec<char> = raw.chars().collect();
        if chars.is_empty() {
            lines.push(String::new());
        }
        for chunk in chars.chunks(per_line) {
            lines.push(chunk.iter().collect());
        }
    }
    lines.truncate(14);
    let h = (lines.len() + 2) as f32 * m.cell_h + 16.0;
    let (_, col) = e.buffer.position(*at);
    let x = (e.text_x() + (col.saturating_sub(e.left)) as f32 * m.cell_w)
        .min(size.width - width - 16.0)
        .max(8.0);
    let below = (row + 1) as f32 * m.cell_h + 4.0;
    let y =
        if below + h < size.height { below } else { (row as f32 * m.cell_h - h - 4.0).max(0.0) };
    Some((x, y, width, lines))
}

fn hover_widget<'a>(e: &'a Editor) -> Option<Element<'a, Message>> {
    let (x, y, width, lines) = hover_card(e)?;
    let t = e.theme;
    let mut body = Column::new().spacing(0);
    for l in lines {
        body = body.push(text(l).size(e.metrics.font_size).font(MONO).color(t.text));
    }
    body = body.push(Space::new().height(e.metrics.cell_h / 2.0));
    body = body.push(
        text("Ctrl+click para ir · F12 desde el cursor").size(11).font(UI).color(t.text_tertiary),
    );
    let card = container(body).padding([8, 12]).width(width).style(panel(t));
    Some(container(card).padding(Padding { top: y, left: x, right: 0.0, bottom: 0.0 }).into())
}

// ---- widgets around the canvas ---------------------------------------------------------

fn bg(color: Color) -> Option<Background> {
    Some(Background::Color(color))
}

fn panel(t: Theme) -> impl Fn(&IcedTheme) -> container::Style {
    move |_| container::Style {
        text_color: Some(t.text),
        background: bg(t.elevated),
        border: Border { color: t.border, width: 1.0, radius: 8.0.into() },
        shadow: iced::Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.4),
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
        snap: true,
    }
}

fn input_style(t: Theme) -> impl Fn(&IcedTheme, text_input::Status) -> text_input::Style {
    move |_, status| text_input::Style {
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
    }
}

fn toggle_style(t: Theme, on: bool) -> impl Fn(&IcedTheme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: if on {
            bg(t.accent_soft)
        } else if matches!(status, button::Status::Hovered) {
            bg(t.hover)
        } else {
            None
        },
        text_color: if on { t.accent } else { t.text_secondary },
        border: Border {
            color: if on { t.accent } else { Color::TRANSPARENT },
            width: 1.0,
            radius: 4.0.into(),
        },
        shadow: Default::default(),
        snap: true,
    }
}

fn plain_button<'a>(label: &'a str, t: Theme, message: Message) -> Element<'a, Message> {
    button(text(label).size(12).font(UI))
        .padding([4, 10])
        .style(toggle_style(t, false))
        .on_press(message)
        .into()
}

fn find_bar<'a>(e: &'a Editor) -> Option<Element<'a, Message>> {
    let bar = e.find.as_ref()?;
    let t = e.theme;
    let toggle = |label: &'a str, on: bool, option: FindOption| -> Element<'a, Message> {
        button(text(label).size(12).font(MONO))
            .padding([3, 6])
            .style(toggle_style(t, on))
            .on_press(Message::FindOption(option))
            .into()
    };
    let count = match (&bar.error, bar.matches.ranges.len()) {
        (Some(_), _) => "error".to_string(),
        (None, 0) if bar.query.is_empty() => String::new(),
        (None, 0) => "Sin resultados".to_string(),
        (None, n) => {
            let more = if bar.matches.truncated { "más de " } else { "" };
            format!("{} de {more}{n}", bar.current.map_or(0, |c| c + 1))
        }
    };
    let query = text_input("Buscar", &bar.query)
        .id(FIND_INPUT)
        .on_input(Message::FindQuery)
        .on_submit(Message::FindNext)
        .size(13)
        .padding([4, 8])
        .width(240)
        .style(input_style(t));
    let first = row![
        button(text(if bar.show_replace { "▾" } else { "▸" }).size(12))
            .padding([3, 6])
            .style(toggle_style(t, false))
            .on_press(Message::ToggleReplace),
        query,
        toggle("Aa", bar.options.case_sensitive, FindOption::Case),
        toggle("ab", bar.options.whole_word, FindOption::Word),
        toggle(".*", bar.options.regex, FindOption::Regex),
        text(count)
            .size(12)
            .font(UI)
            .color(if bar.error.is_some() { t.danger } else { t.text_secondary })
            .width(92),
        plain_button("↑", t, Message::FindPrevious),
        plain_button("↓", t, Message::FindNext),
        plain_button("×", t, Message::Command(crate::keymap::Command::Escape)),
    ]
    .spacing(4)
    .align_y(Vertical::Center);
    let mut content = column![first].spacing(6);
    if bar.show_replace {
        let replace = text_input("Reemplazar por", &bar.replace)
            .id(REPLACE_INPUT)
            .on_input(Message::ReplaceText)
            .on_submit(Message::ReplaceOne)
            .size(13)
            .padding([4, 8])
            .width(240)
            .style(input_style(t));
        content = content.push(
            row![
                Space::new().width(26),
                replace,
                plain_button("Reemplazar", t, Message::ReplaceOne),
                plain_button("Todo", t, Message::ReplaceAll)
            ]
            .spacing(4)
            .align_y(Vertical::Center),
        );
    }
    if let Some(error) = &bar.error {
        content = content.push(text(error.clone()).size(11).font(UI).color(t.danger));
    }
    Some(container(content).padding(8).style(panel(t)).into())
}

fn overlay_box<'a>(e: &'a Editor) -> Option<Element<'a, Message>> {
    let t = e.theme;
    let input = |placeholder: &'a str, value: &'a str| {
        text_input(placeholder, value)
            .id(OVERLAY_INPUT)
            .on_input(Message::OverlayInput)
            .on_submit(Message::OverlaySubmit)
            .size(13)
            .padding([6, 10])
            .style(input_style(t))
    };
    let content: Element<'a, Message> = match &e.overlay {
        Overlay::None => return None,
        Overlay::GoTo(value) => {
            let total = e.buffer.len_lines();
            column![
                input("Línea o línea:columna", value),
                text(format!("Ir a la línea, de 1 a {total}"))
                    .size(11)
                    .font(UI)
                    .color(t.text_tertiary)
            ]
            .spacing(6)
            .into()
        }
        Overlay::Rename(value) => column![
            input("Nombre nuevo", value),
            text("Enter cambia el nombre en todos los archivos · Esc cancela")
                .size(11)
                .font(UI)
                .color(t.text_tertiary)
        ]
        .spacing(6)
        .into(),
        Overlay::Outline { filter, symbols, selected } => {
            let mut list = Column::new().spacing(0);
            match symbols {
                None => {
                    list = list.push(
                        text("Cargando los símbolos…").size(12).font(UI).color(t.text_tertiary),
                    )
                }
                Some(all) => {
                    let found = filter_symbols(all, filter);
                    if found.is_empty() {
                        list = list.push(
                            text("Ningún símbolo coincide")
                                .size(12)
                                .font(UI)
                                .color(t.text_tertiary),
                        );
                    }
                    for (k, (depth, s)) in found.into_iter().enumerate().take(200) {
                        let on = k == *selected;
                        let entry = row![
                            Space::new().width((depth * 14) as f32),
                            text(glue::kind_label(s.kind))
                                .size(11)
                                .font(MONO)
                                .color(t.syntax.keyword)
                                .width(64),
                            text(s.name.clone()).size(13).font(MONO).color(t.text),
                            text(s.detail.clone().unwrap_or_default())
                                .size(11)
                                .font(UI)
                                .color(t.text_tertiary),
                        ]
                        .spacing(8)
                        .align_y(Vertical::Center);
                        list = list.push(
                            button(entry)
                                .width(Length::Fill)
                                .padding([3, 8])
                                .style(move |_, status| button::Style {
                                    background: if on {
                                        bg(t.accent_soft)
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
                                .on_press(Message::OverlayPick(k)),
                        );
                    }
                }
            }
            column![
                input("Ir a un símbolo del archivo", filter),
                scrollable(list).height(Length::Shrink)
            ]
            .spacing(6)
            .into()
        }
    };
    Some(container(content).padding(8).width(480).max_height(420).style(panel(t)).into())
}

fn places_panel<'a>(e: &'a Editor) -> Option<Element<'a, Message>> {
    let list = e.places.as_ref()?;
    let t = e.theme;
    let mut items = Column::new();
    let mut last_path: Option<&std::path::Path> = None;
    for (k, place) in list.places.iter().enumerate() {
        if last_path != Some(place.path.as_path()) {
            last_path = Some(place.path.as_path());
            let count = list.places.iter().filter(|p| p.path == place.path).count();
            let name = place.path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let folder = place.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
            items = items.push(
                container(
                    row![
                        text(name).size(13).font(MONO).color(t.text),
                        text(folder).size(11).font(UI).color(t.text_tertiary),
                        Space::new().width(Length::Fill),
                        text(count.to_string()).size(11).font(UI).color(t.text_secondary),
                    ]
                    .spacing(8)
                    .align_y(Vertical::Center),
                )
                .padding([4, 10]),
            );
        }
        let on = k == list.selected;
        let preview = list.previews.get(k).cloned().unwrap_or_default();
        let entry = row![
            text(format!("{:>5}", place.span.start.line + 1))
                .size(12)
                .font(MONO)
                .color(t.text_tertiary),
            text(preview).size(13).font(MONO).color(t.text),
        ]
        .spacing(10);
        items = items.push(
            button(entry)
                .width(Length::Fill)
                .padding(Padding { top: 2.0, bottom: 2.0, left: 24.0, right: 8.0 })
                .style(move |_, status| button::Style {
                    background: if on {
                        bg(t.accent_soft)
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
                .on_press(Message::PlacePick(k)),
        );
    }
    let header = row![
        text(list.title.clone()).size(12).font(UI).color(t.text_secondary),
        Space::new().width(Length::Fill),
        plain_button("Cerrar", t, Message::ClosePlaces),
    ]
    .align_y(Vertical::Center);
    Some(
        container(column![
            container(header).padding([4, 10]),
            scrollable(items).height(Length::Fill)
        ])
        .height(220)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: bg(t.panel),
            border: Border { color: t.border, width: 1.0, radius: 0.0.into() },
            ..Default::default()
        })
        .into(),
    )
}

fn status_bar<'a>(e: &'a Editor) -> Element<'a, Message> {
    let t = e.theme;
    let mut left = e.status();
    if e.is_dirty() {
        left = format!("● {left}");
    }
    let right = e.message.clone().unwrap_or_default();
    container(
        row![
            text(left).size(11).font(UI).color(t.text_secondary),
            Space::new().width(Length::Fill),
            text(right).size(11).font(UI).color(t.text_tertiary),
        ]
        .align_y(Vertical::Center),
    )
    .padding([0, 10])
    .height(24)
    .width(Length::Fill)
    .align_y(Vertical::Center)
    .style(move |_| container::Style { background: bg(t.panel), ..Default::default() })
    .into()
}

/// The whole editor: canvas, boxes over it, the list of places and the status bar.
pub fn view(editor: &Editor, focused: bool) -> Element<'_, Message> {
    let canvas = canvas::Canvas::new(EditorCanvas { editor, focused })
        .width(Length::Fill)
        .height(Length::Fill);
    let mut layers = stack![canvas].width(Length::Fill).height(Length::Fill);
    if let Some(bar) = find_bar(editor) {
        layers = layers.push(
            container(bar).width(Length::Fill).align_x(Horizontal::Right).padding(Padding {
                top: 6.0,
                right: 24.0,
                bottom: 0.0,
                left: 0.0,
            }),
        );
    }
    if let Some(boxed) = overlay_box(editor) {
        layers = layers.push(
            mouse_area(
                container(boxed)
                    .width(Length::Fill)
                    .align_x(Horizontal::Center)
                    .padding(Padding { top: 40.0, ..Padding::ZERO }),
            )
            .on_press(Message::Command(crate::keymap::Command::Escape)),
        );
    }
    if let Some(card) = hover_widget(editor) {
        layers = layers.push(card);
    }
    let mut body = column![layers].width(Length::Fill).height(Length::Fill);
    if let Some(list) = places_panel(editor) {
        body = body.push(list);
    }
    body.push(status_bar(editor)).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlight::Span;

    #[test]
    fn style_lookup_walks_spans_in_order() {
        let spans = [
            Span { start: 0, end: 2, style: Style::Keyword },
            Span { start: 4, end: 6, style: Style::String },
        ];
        let mut hint = 0;
        let got: Vec<Style> = (0..7).map(|c| style_at(&spans, c, &mut hint)).collect();
        assert_eq!(
            got,
            [
                Style::Keyword,
                Style::Keyword,
                Style::Plain,
                Style::Plain,
                Style::String,
                Style::String,
                Style::Plain
            ]
        );
    }

    #[test]
    fn code_stops_before_the_scrollbar_whatever_size_the_editor_last_kept() {
        let long = "x".repeat(400);
        let mut e =
            Editor::from_text(&long, crate::language::Lang::Rust, crate::Theme::bundled("dark"));
        // The editor still thinks it is 800 wide; the canvas it draws on is 500.
        e.size = Size::new(800.0, 600.0);
        for (width, minimap) in [(500.0, false), (500.0, true), (1200.0, false)] {
            e.minimap = minimap;
            let cols = text_cols(&e, width);
            let end = e.text_x() + cols as f32 * e.metrics.cell_w;
            assert!(end <= width - e.right_width(), "{width} {minimap}: code ends at {end}");
            assert!(cols > 0);
        }
    }

    #[test]
    fn the_editor_asks_for_the_brand_mono_face_by_name() {
        // The host loads JetBrains Mono; the editor asks for it by name only.
        assert_eq!(MONO.family, iced::font::Family::Name("JetBrains Mono"));
    }
}
