//! Draws a session's grid on a canvas and turns mouse use on it into messages. The geometry is
//! cached and rebuilt only when the grid changed, so a session streaming output costs one
//! rebuild per frame however many writes arrived.

use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer};
use iced::mouse;
use iced::widget::canvas::{self, Action, Cache, Event, Frame, Geometry, Text};
use iced::widget::pane_grid::Pane;
use iced::{
    Color, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector, alignment, font,
};
use std::time::{Duration, Instant};

use crate::paint;
use crate::screen::{self, Segment, View};
use crate::tokens::{Rgba, TerminalColors};

/// JetBrains Mono advances 600 units per 1000 units of its em.
const ADVANCE: f32 = 0.6;
/// Clicks closer than this count as a double or triple click.
const MULTI_CLICK: Duration = Duration::from_millis(400);

pub const MONO: Font = Font::with_name("JetBrains Mono");

/// The terminal's family and its advance per em: the bundled JetBrains Mono unless the
/// config's `font` names another installed one, measured once when it is applied.
static FAMILY: std::sync::RwLock<(Font, f32)> = std::sync::RwLock::new((MONO, ADVANCE));

/// Draws terminals in `font`, whose characters advance `advance` of its size.
pub fn set_family(font: Font, advance: f32) {
    *FAMILY.write().unwrap_or_else(|e| e.into_inner()) = (font, advance);
}

/// Back to the bundled JetBrains Mono.
pub fn reset_family() {
    set_family(MONO, ADVANCE);
}

fn family() -> (Font, f32) {
    *FAMILY.read().unwrap_or_else(|e| e.into_inner())
}
/// Fills the symbols the mono font lacks (`⏺`, `✻`, `⏸`...), so they do not fall back to a
/// colour emoji font of another width.
pub const SYMBOLS: Font = Font::with_name("Noto Sans Symbols 2");

/// Whether a character comes from the symbol font: the blocks Claude Code draws from that the
/// bundled JetBrains Mono does not cover (technical symbols, dingbats, more arrows and shapes).
pub fn is_symbol(c: char) -> bool {
    matches!(u32::from(c), 0x2300..=0x23FF | 0x2700..=0x27BF | 0x2B00..=0x2BFF | 0x1F300..=0x1FAFF)
}

/// The `font` every config is seeded with; it means nobody chose a size, so the design's
/// stays.
const SEEDED_FONT: &str = "JetBrains Mono 11";

/// The terminal font size, in pixels, that the config's `font` asks for: the points at the
/// end of its Pango description at 96 dots per inch; the family is set apart, with its
/// measured advance, by [`set_family`]. `None` for the seeded value or no size.
pub fn font_size(description: &str) -> Option<f32> {
    let description = description.trim();
    if description == SEEDED_FONT {
        return None;
    }
    let last = description.rsplit(' ').next()?;
    let (number, pixels) = match last.strip_suffix("px") {
        Some(number) => (number, true),
        None => (last, false),
    };
    let size: f32 = number.parse().ok().filter(|s: &f32| *s > 0.0 && *s < 200.0)?;
    Some(if pixels { size } else { (size * 96.0 / 72.0).round() })
}

/// `m` for a preview of a grid `cols` wide whose text ends at row `used`: shrunk so the
/// columns fill the width of `size` (never under 40 percent, never larger than it was), and
/// moved up when the rows do not all fit, so the last `used` rows are the ones shown. Fitting
/// the height as well would leave a pane's tall grid as a strip down the left of a wide box.
pub fn fit_metrics(m: Metrics, cols: f32, used: f32, size: Size) -> Metrics {
    if cols <= 0.0 {
        return m;
    }
    let scale = ((size.width - 2.0 * m.pad_x) / (cols * m.cell_w)).clamp(0.4, 1.0);
    let mut fitted = if scale >= 1.0 {
        m
    } else {
        Metrics::new(m.font_size * scale, m.cell_h / m.font_size, m.pad_x * scale, m.pad_y * scale)
    };
    let room = ((size.height - 2.0 * fitted.pad_y) / fitted.cell_h).floor().max(1.0);
    if used > room {
        fitted.pad_y -= (used - room) * fitted.cell_h;
    }
    fitted
}

/// The size of one cell and the padding around the grid, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub font_size: f32,
    pub cell_w: f32,
    pub cell_h: f32,
    pub pad_x: f32,
    pub pad_y: f32,
}

impl Metrics {
    /// `line_ratio` is the mono line height over its size, 18 / 13 in the tokens.
    pub fn new(font_size: f32, line_ratio: f32, pad_x: f32, pad_y: f32) -> Metrics {
        Metrics {
            font_size,
            cell_w: font_size * family().1,
            cell_h: (font_size * line_ratio).round(),
            pad_x,
            pad_y,
        }
    }

    /// How many cells fit in an area this size, at least one by one.
    pub fn cells(&self, size: Size) -> screen::Size {
        let cols = ((size.width - 2.0 * self.pad_x) / self.cell_w).floor().max(1.0);
        let rows = ((size.height - 2.0 * self.pad_y) / self.cell_h).floor().max(1.0);
        screen::Size { cols: cols.min(f32::from(u16::MAX)) as u16, rows: rows.min(1000.0) as u16 }
    }

    /// The cell under a point of the canvas, and whether the point is on its right half.
    pub fn cell_at(&self, point: Point) -> (usize, usize, bool) {
        let x = ((point.x - self.pad_x) / self.cell_w).max(0.0);
        let y = ((point.y - self.pad_y) / self.cell_h).max(0.0);
        (y as usize, x as usize, x.fract() >= 0.5)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Mouse {
    Resized(screen::Size),
    Select {
        line: usize,
        col: usize,
        right: bool,
        clicks: u8,
        shift: bool,
        ctrl: bool,
    },
    /// The left button let go over this cell.
    Release {
        line: usize,
        col: usize,
    },
    /// The middle button: the primary selection is pasted.
    Middle,
    /// The terminal's menu with no cell to look for a link at, as a test opens it.
    #[cfg(test)]
    Context,
    /// The right button over a cell: the menu, with the link there if there is one.
    ContextAt {
        line: usize,
        col: usize,
    },
    Extend {
        line: usize,
        col: usize,
        right: bool,
    },
    /// Dragging past an edge while selecting: rows into the history, up when positive, and
    /// the cell of the edge the selection reaches.
    Drag {
        rows: i32,
        line: usize,
        col: usize,
    },
    /// The wheel or the touchpad, which [`crate::scroll::Scroller`] turns into what it does.
    Wheel(crate::scroll::Wheel),
    /// The pointer reached another cell while Ctrl is held, a link is underlined or the
    /// program asked for every motion.
    Hover {
        line: usize,
        col: usize,
        ctrl: bool,
    },
    /// The pointer left the terminal, or Ctrl was let go.
    Leave,
    /// The scrollbar was clicked or dragged: show the view this many rows into the history.
    Bar(usize),
}

/// Where a terminal is drawn: a pane of the main area, or a preview (the hover card, Ctrl+K,
/// the bandeja) that borrows the session's grid without sizing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    Pane(Pane),
    Preview,
}

impl Mouse {
    fn into_message<Message: From<(Surface, Mouse)>>(self, surface: Surface) -> Message {
        Message::from((surface, self))
    }
}

/// What is drawn over the grid without rebuilding it: the link under the pointer, search
/// matches, the scrollbar's marks and the part of a row a touchpad has scrolled.
#[derive(Clone, Debug, Default)]
pub struct Marks {
    /// The link under the pointer, underlined, with the hand pointer.
    pub link: Vec<Segment>,
    pub found: Vec<Segment>,
    /// The current match, drawn stronger.
    pub current: Vec<Segment>,
    /// Where the matches are in the whole scrollback, 0 the oldest row and 1 the newest, for
    /// the scrollbar, and where the current one is.
    pub bar: Vec<f32>,
    pub bar_current: Option<f32>,
    /// Pixels the rows are pushed down (positive) or up while a touchpad is part way through
    /// a row.
    pub shift: f32,
    /// The program asked for every pointer motion.
    pub motion: bool,
    /// Whether a wheel notch moves the scrollback, without Shift and with it, so it glides
    /// there; otherwise it goes to the program as it came ([`crate::scroll::glides`]).
    pub glide: bool,
    pub glide_shifted: bool,
    /// The link picker's letters, each at the start of its link.
    pub labels: Vec<(Segment, String)>,
    /// Where the shell's commands start on the scrollbar, and whether each failed.
    pub commands: Vec<(f32, bool)>,
}

/// Rows drawn by one cache: output on one row redraws its band, not the whole grid.
pub const BAND: usize = 8;

/// The drawing of a grid, kept between frames, one per surface that shows it: the
/// background, then one cache per [`BAND`] rows. The cursor and the marks are drawn each frame
/// over it, so they never clear it. A cache must never be drawn at two places in one frame:
/// iced_wgpu uploads it again through the same text renderer, whose staging buffer is then
/// still being mapped when the frame is submitted, and wgpu closes the window (two panes on
/// one session did; `docs/decisions.md`).
#[derive(Default)]
pub struct Grid {
    drawings: std::cell::RefCell<std::collections::HashMap<Place, Drawing>>,
    /// How many bands were drawn again, for tests and measurements.
    drawn: std::cell::Cell<usize>,
    /// Counts draws, so the drawing drawn longest ago goes first past [`DRAWINGS`].
    clock: std::cell::Cell<u64>,
}

/// Where a drawing is shown: a pane, or a preview at its place on screen, since the hover
/// card and Ctrl+K may both preview one session in the same frame.
type Place = (Surface, Option<(i32, i32)>);

/// Drawings kept per grid; previews that moved leave old ones behind.
const DRAWINGS: usize = 8;

/// One surface's caches.
#[derive(Default)]
struct Drawing {
    base: Cache,
    bands: Vec<Cache>,
    /// Drawn since the last [`Grid::clear`]; one that was not belongs to a surface that no
    /// longer shows this grid, and the next clear drops it.
    used: bool,
    /// The [`Grid::clock`] of its last draw.
    stamp: u64,
    /// The metrics it was drawn with; a preview's change as its text grows, which moves every
    /// row.
    metrics: Option<Metrics>,
}

impl Grid {
    pub fn new() -> Grid {
        Grid::default()
    }

    pub fn clear(&self) {
        let mut drawings = self.drawings.borrow_mut();
        drawings.retain(|_, drawing| drawing.used);
        for drawing in drawings.values_mut() {
            drawing.base.clear();
            drawing.bands.iter().for_each(Cache::clear);
            drawing.used = false;
        }
    }

    /// Forgets the bands holding these rows of the view.
    pub fn clear_rows(&self, rows: &[usize]) {
        for drawing in self.drawings.borrow().values() {
            for row in rows {
                if let Some(band) = drawing.bands.get(row / BAND) {
                    band.clear();
                }
            }
        }
    }

    #[cfg(test)]
    pub fn drawn(&self) -> usize {
        self.drawn.get()
    }

    #[cfg(test)]
    pub fn surfaces(&self) -> usize {
        self.drawings.borrow().len()
    }
}

pub struct TerminalView<'a> {
    pub pane: Surface,
    pub view: &'a View,
    pub cache: &'a Grid,
    pub metrics: Metrics,
    pub palette: TerminalColors,
    /// The pane has the keyboard: its cursor is filled, else drawn hollow.
    pub focused: bool,
    /// A preview shrinks the grid to fit its box rather than cut it.
    pub fit: bool,
    pub marks: Marks,
}

#[derive(Default)]
pub struct State {
    size: Option<screen::Size>,
    dragging: bool,
    /// The scrollbar's thumb is being dragged.
    barring: bool,
    last_click: Option<(Instant, u8, (usize, usize))>,
    /// Whether Shift is held, which makes the wheel scroll the history in any program and a
    /// click select even when the program takes the mouse.
    shift: bool,
    /// Whether Ctrl is held: a click opens the link under it.
    ctrl: bool,
    /// The cell last reported with [`Mouse::Hover`].
    hovered: Option<(usize, usize)>,
    /// The cell the held button last reached, where it is let go when the pointer has left
    /// the window by then.
    dragged: (usize, usize),
    /// Typed since the pointer last moved, which hides the pointer on Linux.
    typing: bool,
    /// The rows of wheel notches still on their way to the scrollback, and the wheel they
    /// came as, for its cell and Shift.
    glide: Option<(crate::scroll::Glide, crate::scroll::Wheel)>,
    /// The time of the last frame drawn, which a glide never starts before.
    frame: Option<Instant>,
}

/// The time of the first frame after a notch, handed out at once so the view answers the
/// notch without waiting for a frame.
const FIRST_FRAME: Duration = Duration::from_millis(16);

/// The part of a glide due at `at` as a touchpad event, `None` when nothing is due; the glide
/// is dropped once it arrives.
fn glide_step(
    glide: &mut Option<(crate::scroll::Glide, crate::scroll::Wheel)>,
    at: Instant,
) -> Option<crate::scroll::Wheel> {
    let (g, wheel) = glide.as_mut()?;
    let (rows, arrived) = g.step(at);
    let wheel = crate::scroll::Wheel { rows, ..*wheel };
    if arrived {
        *glide = None;
    }
    (rows != 0.0).then_some(wheel)
}

/// Logs how long the output answering a key and a wheel notch waited for this frame.
fn trace_frame() {
    use hangar_core::latency::{ECHOED, WHEELED, log};
    if let Some(took) = ECHOED.take() {
        log("hangar-next", "first output back -> frame", took);
    }
    if let Some(took) = WHEELED.take() {
        log("hangar-next", "wheel notch -> frame", took);
    }
}

/// The pointer hides while typing in a terminal, as VTE does on Linux.
const AUTOHIDE: bool = cfg!(target_os = "linux");

/// Whether the pointer is hidden over a terminal: something was typed into it, the one with
/// the keyboard, and the pointer has not moved since.
fn pointer_hidden(state: &State, focused: bool) -> bool {
    state.typing && focused
}

/// The width of the scrollbar's track, inside the right padding.
const BAR: f32 = 6.0;

/// The scrollbar of a view `size` tall: the track, and the thumb's top and height, in pixels.
/// `None` when there is no history to scroll.
pub fn bar_geometry(view: &View, size: Size) -> Option<(Rectangle, f32, f32)> {
    let rows = view.rows.len();
    if view.history == 0 || rows == 0 {
        return None;
    }
    let track =
        Rectangle::new(Point::new(size.width - BAR - 3.0, 3.0), Size::new(BAR, size.height - 6.0));
    let total = (view.history + rows) as f32;
    let thumb = (rows as f32 / total * track.height).max(20.0).min(track.height);
    let from_top = (view.history - view.offset.min(view.history)) as f32 / view.history as f32;
    Some((track, track.y + from_top * (track.height - thumb), thumb))
}

/// The offset into the history a point of the scrollbar asks for: the thumb centred on it.
pub fn bar_offset(view: &View, size: Size, y: f32) -> Option<usize> {
    let (track, _, thumb) = bar_geometry(view, size)?;
    let room = (track.height - thumb).max(1.0);
    let from_top = ((y - track.y - thumb / 2.0) / room).clamp(0.0, 1.0);
    Some(view.history - (from_top * view.history as f32).round() as usize)
}

/// How a cursor is drawn: a filled cell redrawn in the background colour, a beam, an
/// underline, or an outline when the pane does not have the keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CursorMark {
    Fill(Rectangle),
    Outline(Rectangle),
    /// A filled block: the character under it is drawn again in the background colour.
    Block(Rectangle),
}

pub fn cursor_mark(c: screen::Cursor, focused: bool, m: &Metrics, shift: f32) -> CursorMark {
    let at =
        Point::new(m.pad_x + c.col as f32 * m.cell_w, m.pad_y + c.line as f32 * m.cell_h + shift);
    let width = c.width as f32 * m.cell_w;
    let cell = Rectangle::new(at, Size::new(width, m.cell_h));
    if !focused {
        return CursorMark::Outline(cell);
    }
    match c.shape {
        screen::CursorKind::Beam => CursorMark::Fill(Rectangle::new(at, Size::new(2.0, m.cell_h))),
        screen::CursorKind::Underline => CursorMark::Fill(Rectangle::new(
            Point::new(at.x, at.y + m.cell_h - 2.0),
            Size::new(width, 2.0),
        )),
        screen::CursorKind::Block => CursorMark::Block(cell),
    }
}

/// The rectangles of an underline `width` wide from `left`, its line at `y`: one line, two,
/// dots and dashes every few pixels, or a wave of short steps.
pub fn underline_marks(kind: screen::Underline, left: f32, width: f32, y: f32) -> Vec<Rectangle> {
    use screen::Underline as U;
    let line = |x: f32, y: f32, w: f32| Rectangle::new(Point::new(x, y), Size::new(w, 1.0));
    let every = |step: f32, mark: f32, wave: bool| {
        let mut out = Vec::new();
        let mut x = 0.0;
        let mut up = false;
        while x < width {
            let dy = if wave && up { -1.5 } else { 0.0 };
            out.push(line(left + x, y + dy, mark.min(width - x)));
            x += step;
            up = !up;
        }
        out
    };
    match kind {
        U::Single => vec![line(left, y, width)],
        U::Double => vec![line(left, y - 2.0, width), line(left, y, width)],
        U::Dotted => every(2.0, 1.0, false),
        U::Dashed => every(5.0, 3.0, false),
        U::Curly => every(2.0, 2.0, true),
    }
}

fn color(c: Rgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, f32::from(c.a) / 255.0)
}

impl<Message> canvas::Program<Message> for TerminalView<'_>
where
    Message: From<(Surface, Mouse)>,
{
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let size = self.metrics.cells(bounds.size());
        if state.size != Some(size) {
            state.size = Some(size);
            return Some(Action::publish(Mouse::Resized(size).into_message(self.pane)));
        }
        let m = self.fitted(bounds.size());
        let at = cursor.position_in(bounds);
        if let Event::Keyboard(iced::keyboard::Event::ModifiersChanged(mods)) = event {
            state.shift = mods.shift();
            let was = std::mem::replace(&mut state.ctrl, mods.control());
            // Holding or letting go of Ctrl shows or hides the link under a still pointer.
            if was != state.ctrl
                && let Some(at) = at
            {
                let (line, col, _) = m.cell_at(at);
                state.hovered = Some((line, col));
                let hover = Mouse::Hover { line, col, ctrl: state.ctrl };
                return Some(Action::publish(hover.into_message(self.pane)));
            }
            return None;
        }
        if let Event::Keyboard(iced::keyboard::Event::KeyPressed { text: Some(_), .. }) = event {
            state.typing = self.focused;
            return None;
        }
        if let Event::Window(iced::window::Event::RedrawRequested(at)) = event {
            state.frame = Some(*at);
            trace_frame();
            state.glide.as_ref()?;
            let step = glide_step(&mut state.glide, *at);
            // Publishing redraws; a frame with nothing due yet asks for the next one.
            return match step {
                Some(wheel) => Some(Action::publish(Mouse::Wheel(wheel).into_message(self.pane))),
                None if state.glide.is_some() => Some(Action::request_redraw()),
                None => None,
            };
        }
        let Event::Mouse(event) = event else { return None };
        if matches!(event, mouse::Event::CursorMoved { .. }) {
            state.typing = false;
        }
        match event {
            mouse::Event::ButtonPressed(mouse::Button::Left)
                if self.view.history > 0 && at.is_some_and(|p| p.x >= bounds.width - BAR - 5.0) =>
            {
                let offset = bar_offset(self.view, bounds.size(), at?.y)?;
                state.barring = true;
                Some(Action::publish(Mouse::Bar(offset).into_message(self.pane)).and_capture())
            }
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let (line, col, right) = m.cell_at(at?);
                let clicks = match state.last_click {
                    Some((when, n, cell))
                        if when.elapsed() < MULTI_CLICK && cell == (line, col) =>
                    {
                        n % 3 + 1
                    }
                    _ => 1,
                };
                state.last_click = Some((Instant::now(), clicks, (line, col)));
                state.dragging = true;
                state.dragged = (line, col);
                let (shift, ctrl) = (state.shift, state.ctrl);
                let select = Mouse::Select { line, col, right, clicks, shift, ctrl };
                Some(Action::publish(select.into_message(self.pane)).and_capture())
            }
            mouse::Event::ButtonPressed(mouse::Button::Middle) => {
                at?;
                Some(Action::publish(Mouse::Middle.into_message(self.pane)).and_capture())
            }
            mouse::Event::ButtonPressed(mouse::Button::Right) => {
                let (line, col, _) = m.cell_at(at?);
                let menu = Mouse::ContextAt { line, col };
                Some(Action::publish(menu.into_message(self.pane)).and_capture())
            }
            mouse::Event::CursorMoved { position } if state.barring => {
                let offset = bar_offset(self.view, bounds.size(), position.y - bounds.y)?;
                Some(Action::publish(Mouse::Bar(offset).into_message(self.pane)))
            }
            mouse::Event::CursorMoved { position } if state.dragging => {
                let local = Point::new(position.x - bounds.x, position.y - bounds.y);
                // Dragging above or below the grid scrolls into the history as it selects.
                let edge = |y: f32| Point::new(local.x.clamp(0.0, bounds.width - 1.0), y);
                if local.y < 0.0 {
                    let (line, col, _) = m.cell_at(edge(0.0));
                    state.dragged = (line, col);
                    let drag = Mouse::Drag { rows: 1, line, col };
                    return Some(Action::publish(drag.into_message(self.pane)));
                }
                if local.y > bounds.height {
                    let (line, col, _) = m.cell_at(edge(bounds.height - 1.0));
                    state.dragged = (line, col);
                    let drag = Mouse::Drag { rows: -1, line, col };
                    return Some(Action::publish(drag.into_message(self.pane)));
                }
                let (line, col, right) = m.cell_at(local);
                state.dragged = (line, col);
                Some(Action::publish(Mouse::Extend { line, col, right }.into_message(self.pane)))
            }
            mouse::Event::CursorMoved { .. } => {
                // Only worth a message when something listens: Ctrl, a shown link or the program.
                let listening = state.ctrl || self.marks.motion || !self.marks.link.is_empty();
                match at {
                    Some(at) if listening => {
                        let (line, col, _) = m.cell_at(at);
                        if state.hovered == Some((line, col)) {
                            return None;
                        }
                        state.hovered = Some((line, col));
                        let hover = Mouse::Hover { line, col, ctrl: state.ctrl };
                        Some(Action::publish(hover.into_message(self.pane)))
                    }
                    None if state.hovered.take().is_some() => {
                        Some(Action::publish(Mouse::Leave.into_message(self.pane)))
                    }
                    _ => None,
                }
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) if state.barring => {
                state.barring = false;
                None
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) if state.dragging => {
                state.dragging = false;
                let local = cursor.position().map(|p| Point::new(p.x - bounds.x, p.y - bounds.y));
                let (line, col) = match local {
                    Some(local) => {
                        let (line, col, _) = m.cell_at(local);
                        (line, col)
                    }
                    None => state.dragged,
                };
                Some(Action::publish(Mouse::Release { line, col }.into_message(self.pane)))
            }
            mouse::Event::WheelScrolled { delta } => {
                let (line, col, _) = m.cell_at(at?);
                hangar_core::latency::WHEELED.set();
                let (rows, smooth) = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => {
                        (y * crate::scroll::ROWS_PER_STEP, false)
                    }
                    mouse::ScrollDelta::Pixels { y, .. } => (y / m.cell_h, true),
                };
                let shift = state.shift;
                let wheel = crate::scroll::Wheel { rows, smooth, shift, cell: (col, line) };
                let glides = if shift { self.marks.glide_shifted } else { self.marks.glide };
                if smooth || !glides {
                    // The touchpad takes over from a glide on its way.
                    state.glide = None;
                    let message = Mouse::Wheel(wheel).into_message(self.pane);
                    return Some(Action::publish(message).and_capture());
                }
                // A notch over the scrollback glides there as touchpad travel.
                let now = state.frame.map_or(Instant::now(), |f| f.max(Instant::now()));
                let mut glide = state.glide.map(|(g, _)| g);
                crate::scroll::Glide::push(&mut glide, rows, now);
                let smooth = crate::scroll::Wheel { smooth: true, ..wheel };
                state.glide = glide.map(|g| (g, smooth));
                let message = match glide_step(&mut state.glide, now + FIRST_FRAME) {
                    Some(first) => Mouse::Wheel(first).into_message(self.pane),
                    None => return Some(Action::request_redraw().and_capture()),
                };
                Some(Action::publish(message).and_capture())
            }
            _ => None,
        }
    }

    /// The layers in drawing order, with no touchpad offset: the pane draws them through
    /// [`Terminal`], which moves the rows by it.
    fn draw(
        &self,
        _state: &State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let layers = self.layers(renderer, bounds);
        let mut out = vec![layers.base];
        out.extend(layers.rows);
        out.extend(layers.over_rows);
        out.extend(layers.chrome);
        out
    }

    fn mouse_interaction(
        &self,
        state: &State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if !cursor.is_over(bounds) {
            return mouse::Interaction::default();
        }
        if AUTOHIDE && pointer_hidden(state, self.focused) {
            return mouse::Interaction::Hidden;
        }
        if !self.marks.link.is_empty() {
            return mouse::Interaction::Pointer;
        }
        let on_bar = cursor.position_in(bounds).is_some_and(|p| p.x >= bounds.width - BAR - 5.0);
        if on_bar && self.view.history > 0 {
            return mouse::Interaction::Idle;
        }
        mouse::Interaction::Text
    }
}

/// What a grid draws in one frame, in order. The rows and what sits on them move by `shift`
/// while a touchpad is part way through a row; the background and the scrollbar stay.
struct Layers {
    base: Geometry,
    rows: Vec<Geometry>,
    over_rows: Option<Geometry>,
    chrome: Option<Geometry>,
    shift: f32,
}

/// A terminal grid as a widget: the canvas program's events and pointer, drawn so that a
/// touchpad part way through a row moves the cached bands instead of painting them again.
pub struct Terminal<'a> {
    view: TerminalView<'a>,
    /// What the pointer looked like at the last frame, to ask for a frame when it changes.
    last_interaction: Option<mouse::Interaction>,
}

/// The widget showing `view`, filling the space it is given.
pub fn terminal<'a, Message>(view: TerminalView<'a>) -> iced::Element<'a, Message>
where
    Message: From<(Surface, Mouse)> + 'a,
{
    iced::Element::new(Terminal { view, last_interaction: None })
}

impl<Message> Widget<Message, Theme, Renderer> for Terminal<'_>
where
    Message: From<(Surface, Mouse)>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        use canvas::Program;
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State>();
        let redraw = matches!(event, Event::Window(iced::window::Event::RedrawRequested(_)));
        if let Some(action) = Program::<Message>::update(&self.view, state, event, bounds, cursor) {
            let (message, request, status) = action.into_inner();
            shell.request_redraw_at(request);
            if let Some(message) = message {
                shell.publish(message);
            }
            if status == iced::event::Status::Captured {
                shell.capture_event();
            }
        }
        if shell.redraw_request() != iced::window::RedrawRequest::NextFrame {
            let interaction =
                Program::<Message>::mouse_interaction(&self.view, state, bounds, cursor);
            if redraw {
                self.last_interaction = Some(interaction);
            } else if self.last_interaction.is_some_and(|last| last != interaction) {
                shell.request_redraw();
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        canvas::Program::<Message>::mouse_interaction(&self.view, state, layout.bounds(), cursor)
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        use iced::advanced::graphics::geometry::Renderer as _;
        let bounds = layout.bounds();
        if bounds.width < 1.0 || bounds.height < 1.0 {
            return;
        }
        let layers = self.view.layers(renderer, bounds);
        let local = Rectangle::with_size(bounds.size());
        renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
            renderer.draw_geometry(layers.base);
            let rows = |renderer: &mut Renderer| {
                for band in layers.rows {
                    renderer.draw_geometry(band);
                }
                if let Some(over) = layers.over_rows {
                    renderer.draw_geometry(over);
                }
            };
            if layers.shift == 0.0 {
                rows(renderer);
                if let Some(chrome) = layers.chrome {
                    renderer.draw_geometry(chrome);
                }
                return;
            }
            // Moved rows reach past the grid's box; the layer cuts them at its edge, and the
            // scrollbar needs a layer of its own to stay drawn over them.
            renderer.with_layer(local, |renderer| {
                renderer.with_translation(Vector::new(0.0, layers.shift), rows);
            });
            if let Some(chrome) = layers.chrome {
                renderer.with_layer(local, |renderer| renderer.draw_geometry(chrome));
            }
        });
    }
}

impl TerminalView<'_> {
    /// The grid's layers: the background and the bands come from the caches, the rest is
    /// drawn each frame.
    fn layers(&self, renderer: &Renderer, bounds: Rectangle) -> Layers {
        let m = self.fitted(bounds.size());
        let size = bounds.size();
        let grid = self.cache;
        let place = match self.pane {
            Surface::Pane(_) => (self.pane, None),
            Surface::Preview => {
                (self.pane, Some((bounds.x.round() as i32, bounds.y.round() as i32)))
            }
        };
        let now = grid.clock.get() + 1;
        grid.clock.set(now);
        let mut drawings = grid.drawings.borrow_mut();
        if !drawings.contains_key(&place)
            && drawings.len() >= DRAWINGS
            && let Some(oldest) = drawings.iter().min_by_key(|(_, d)| d.stamp).map(|(k, _)| *k)
        {
            drawings.remove(&oldest);
        }
        let drawing = drawings.entry(place).or_default();
        drawing.used = true;
        drawing.stamp = now;
        if drawing.metrics != Some(m) {
            drawing.metrics = Some(m);
            drawing.base.clear();
            drawing.bands.iter().for_each(Cache::clear);
        }
        let base = drawing.base.draw(renderer, size, |frame| {
            frame.fill_rectangle(Point::ORIGIN, size, color(self.palette.background));
        });
        let count = self.view.rows.len().div_ceil(BAND);
        if drawing.bands.len() != count {
            drawing.bands.clear();
            drawing.bands.resize_with(count, Cache::new);
        }
        let rows = drawing
            .bands
            .iter()
            .enumerate()
            .map(|(i, band)| {
                band.draw(renderer, size, |frame| {
                    grid.drawn.set(grid.drawn.get() + 1);
                    self.paint_rows(frame, m, i * BAND..(i + 1) * BAND);
                })
            })
            .collect();
        drop(drawings);
        let shift = self.marks.shift;
        let edge = if shift > 0.0 {
            self.view.above.as_ref().map(|row| (-1.0, row))
        } else if shift < 0.0 {
            self.view.below.as_ref().map(|row| (self.view.rows.len() as f32, row))
        } else {
            None
        };
        let marks = &self.marks;
        let marked = !marks.link.is_empty()
            || !marks.found.is_empty()
            || !marks.current.is_empty()
            || !marks.labels.is_empty();
        let over_rows = (edge.is_some() || marked || self.view.cursor.is_some()).then(|| {
            // A row above or below the grid, coming into view, lies outside the grid's box.
            let reach = Rectangle::new(
                Point::new(0.0, -m.cell_h),
                Size::new(size.width, size.height + 2.0 * m.cell_h),
            );
            let mut frame = Frame::with_bounds(renderer, reach);
            if let Some((line, row)) = edge {
                frame.fill_rectangle(
                    Point::new(0.0, m.pad_y + line * m.cell_h),
                    Size::new(size.width, m.cell_h),
                    color(self.palette.background),
                );
                self.paint_lines(&mut frame, m, std::iter::once((line, row)));
            }
            self.paint_cursor(&mut frame, m);
            self.paint_marks(&mut frame, m);
            frame.into_geometry()
        });
        let chrome = bar_geometry(self.view, size).map(|_| {
            let mut frame = Frame::new(renderer, size);
            self.paint_bar(&mut frame, size);
            frame.into_geometry()
        });
        Layers { base, rows, over_rows, chrome, shift }
    }

    /// The metrics this drawing uses: the window's, or for a preview the same shrunk so the
    /// whole grid fits the box, never below 40 percent.
    fn fitted(&self, size: Size) -> Metrics {
        let m = self.metrics;
        if !self.fit {
            return m;
        }
        let cols = self.view.rows.iter().map(Vec::len).max().unwrap_or(0) as f32;
        let background = self.palette.background;
        let blank = |g: &screen::Glyph| g.c == ' ' && g.bg == background && !g.underline;
        let text = self.view.rows.iter().rposition(|row| !row.iter().all(blank));
        let cursor = self.view.cursor.map(|c| c.line);
        let used = text.max(cursor).map_or(0, |line| line + 1) as f32;
        fit_metrics(m, cols, used, size)
    }

    /// The rows of one band.
    fn paint_rows(&self, frame: &mut Frame, m: Metrics, band: std::ops::Range<usize>) {
        let rows = self.view.rows.iter().enumerate().skip(band.start).take(band.len());
        self.paint_lines(frame, m, rows.map(|(line, row)| (line as f32, row)));
    }

    fn paint_lines<'r>(
        &self,
        frame: &mut Frame,
        m: Metrics,
        rows: impl Iterator<Item = (f32, &'r Vec<screen::Glyph>)> + Clone,
    ) {
        // A preview showing its last rows starts above the box; those rows are not drawn.
        let height = frame.height();
        let rows = rows.filter(move |(line, _)| {
            let top = m.pad_y + line * m.cell_h;
            top + m.cell_h > 0.0 && top < height
        });
        for (line, row) in rows.clone() {
            let top = m.pad_y + line * m.cell_h;
            for fill in paint::fills(row, self.palette.background) {
                let width = (fill.end - fill.start) as f32 * m.cell_w;
                frame.fill_rectangle(
                    Point::new(m.pad_x + fill.start as f32 * m.cell_w, top),
                    Size::new(width, m.cell_h),
                    color(fill.color),
                );
            }
        }
        for (line, row) in rows {
            let top = m.pad_y + line * m.cell_h;
            for run in paint::runs(row) {
                let left = m.pad_x + run.start as f32 * m.cell_w;
                let at = Point::new(left, top);
                frame.fill_text(self.text(
                    m,
                    run.text.clone(),
                    at,
                    color(run.color),
                    run.bold,
                    run.italic,
                ));
                let width = run.cells as f32 * m.cell_w;
                if run.underline {
                    let shade = color(run.underline_color.unwrap_or(run.color));
                    let low = top + m.cell_h - 2.0;
                    for mark in underline_marks(run.underline_kind, left, width, low) {
                        frame.fill_rectangle(mark.position(), mark.size(), shade);
                    }
                }
                if run.strike {
                    let mid = Point::new(left, top + m.cell_h / 2.0);
                    frame.fill_rectangle(mid, Size::new(width, 1.0), color(run.color));
                }
            }
        }
    }

    /// The cursor, drawn each frame so moving it or the keyboard leaving the pane redraws no
    /// rows.
    fn paint_cursor(&self, frame: &mut Frame, m: Metrics) {
        let Some(c) = self.view.cursor else { return };
        let cursor = color(self.palette.cursor);
        let mark = cursor_mark(c, self.focused, &m, 0.0);
        let (CursorMark::Fill(cell) | CursorMark::Outline(cell) | CursorMark::Block(cell)) = mark;
        if cell.y + cell.height <= 0.0 {
            return;
        }
        match mark {
            CursorMark::Outline(cell) => {
                let outline = canvas::Path::rectangle(cell.position(), cell.size());
                let stroke = canvas::Stroke::default().with_color(cursor).with_width(1.0);
                frame.stroke(&outline, stroke);
            }
            CursorMark::Fill(bar) => frame.fill_rectangle(bar.position(), bar.size(), cursor),
            CursorMark::Block(cell) => {
                frame.fill_rectangle(cell.position(), cell.size(), cursor);
                if let Some(glyph) = self.view.rows.get(c.line).and_then(|r| r.get(c.col))
                    && glyph.c != ' '
                {
                    let background = color(self.palette.background);
                    frame.fill_text(self.text(
                        m,
                        glyph.c.to_string(),
                        cell.position(),
                        background,
                        glyph.bold,
                        glyph.italic,
                    ));
                }
            }
        }
    }

    /// Search matches, the link under the pointer and the picker's letters, drawn each frame
    /// over the cached grid.
    fn paint_marks(&self, frame: &mut Frame, m: Metrics) {
        let cell = |s: &Segment| {
            let at =
                Point::new(m.pad_x + s.start as f32 * m.cell_w, m.pad_y + s.line as f32 * m.cell_h);
            Rectangle::new(at, Size::new((s.end - s.start) as f32 * m.cell_w, m.cell_h))
        };
        let (found, current) = self.found_colors();
        for s in &self.marks.found {
            let r = cell(s);
            frame.fill_rectangle(r.position(), r.size(), found);
        }
        for s in &self.marks.current {
            let r = cell(s);
            frame.fill_rectangle(r.position(), r.size(), current);
        }
        let link = color(self.palette.foreground);
        for s in &self.marks.link {
            let r = cell(s);
            let low = Point::new(r.x, r.y + m.cell_h - 2.0);
            frame.fill_rectangle(low, Size::new(r.width, 1.0), link);
        }
        // The picker's letters, on a box of the cursor's color over each link's first cell.
        for (s, label) in &self.marks.labels {
            let r = cell(s);
            let width = label.chars().count() as f32 * m.cell_w + 4.0;
            frame.fill_rectangle(
                Point::new(r.x - 2.0, r.y),
                Size::new(width, m.cell_h),
                color(self.palette.cursor),
            );
            let text = self.text(
                m,
                label.clone(),
                r.position(),
                color(self.palette.background),
                true,
                false,
            );
            frame.fill_text(text);
        }
    }

    /// The highlight of a search match and of the current one.
    fn found_colors(&self) -> (Color, Color) {
        let found = Color { a: 0.28, ..color(self.palette.selection) };
        let current = Color { a: 0.55, ..color(self.palette.cursor) };
        (found, current)
    }

    /// The scrollbar with the places of the matches and the shell's commands, which stays
    /// where it is while the rows move.
    fn paint_bar(&self, frame: &mut Frame, size: Size) {
        let (found, current) = self.found_colors();
        let Some((track, top, thumb)) = bar_geometry(self.view, size) else { return };
        let track_color = Color { a: 0.08, ..color(self.palette.foreground) };
        frame.fill_rectangle(track.position(), track.size(), track_color);
        let thumb_color = Color {
            a: if self.view.offset > 0 { 0.45 } else { 0.22 },
            ..color(self.palette.foreground)
        };
        frame.fill_rectangle(Point::new(track.x, top), Size::new(BAR, thumb), thumb_color);
        let tick = |at: f32, shade: Color, frame: &mut Frame| {
            let y = track.y + at.clamp(0.0, 1.0) * (track.height - 2.0);
            let shade = Color { a: 1.0, ..shade };
            frame.fill_rectangle(Point::new(track.x - 1.0, y), Size::new(BAR + 2.0, 2.0), shade);
        };
        for (at, failed) in &self.marks.commands {
            let shade = if *failed { self.palette.ansi[1] } else { self.palette.foreground };
            let shade = Color { a: if *failed { 1.0 } else { 0.35 }, ..color(shade) };
            let y = track.y + at.clamp(0.0, 1.0) * (track.height - 1.0);
            frame.fill_rectangle(Point::new(track.x + 1.0, y), Size::new(BAR - 2.0, 1.0), shade);
        }
        for at in &self.marks.bar {
            tick(*at, found, frame);
        }
        if let Some(at) = self.marks.bar_current {
            tick(at, current, frame);
        }
    }

    fn text(
        &self,
        m: Metrics,
        content: String,
        at: Point,
        color: Color,
        bold: bool,
        italic: bool,
    ) -> Text {
        let weight = if bold { font::Weight::Bold } else { font::Weight::Normal };
        let style = if italic { font::Style::Italic } else { font::Style::Normal };
        let font = match content.chars().next() {
            Some(c) if is_symbol(c) => SYMBOLS,
            _ => Font { weight, style, ..family().0 },
        };
        // Right to left text is placed against the width, so an endless one puts it at
        // infinity; two cells a character always holds the run on its row.
        let max_width = (content.chars().count() as f32 * 2.0 + 1.0) * m.cell_w;
        Text {
            content,
            position: at,
            max_width,
            color,
            size: Pixels(m.font_size),
            line_height: iced::widget::text::LineHeight::Absolute(Pixels(m.cell_h)),
            font,
            align_x: iced::widget::text::Alignment::Left,
            align_y: alignment::Vertical::Top,
            shaping: iced::widget::text::Shaping::Advanced,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_size_follows_the_area_and_never_reaches_zero() {
        let m = Metrics::new(13.0, 18.0 / 13.0, 14.0, 10.0);
        assert_eq!(m.cell_h, 18.0);
        let size = m.cells(Size::new(28.0 + 7.8 * 100.0 + 3.0, 20.0 + 18.0 * 40.0 + 5.0));
        assert_eq!((size.cols, size.rows), (100, 40));
        let tiny = m.cells(Size::new(1.0, 1.0));
        assert_eq!((tiny.cols, tiny.rows), (1, 1));
    }

    #[test]
    fn a_preview_shrinks_the_grid_to_fit_its_box() {
        let m = Metrics::new(13.0, 18.0 / 13.0, 14.0, 10.0);
        let small = fit_metrics(m, 120.0, 40.0, Size::new(600.0, 330.0));
        assert!(small.cell_w * 120.0 + 2.0 * small.pad_x <= 600.5, "the columns fit");
        let bottom = small.pad_y + 40.0 * small.cell_h;
        assert!(bottom <= 330.0 && bottom > 330.0 - small.cell_h - 10.0, "row 40 ends inside");
        assert_eq!(fit_metrics(m, 20.0, 5.0, Size::new(600.0, 330.0)), m, "never larger");
        let tiny = fit_metrics(m, 400.0, 200.0, Size::new(100.0, 100.0));
        assert!((tiny.font_size - 13.0 * 0.4).abs() < 0.01, "never under 40 percent");
    }

    fn cursor(shape: screen::CursorKind) -> screen::Cursor {
        screen::Cursor { line: 1, col: 2, width: 1, shape }
    }

    #[test]
    fn the_cursor_is_hollow_without_the_keyboard_and_keeps_the_programs_shape() {
        let m = Metrics::new(10.0, 2.0, 4.0, 4.0);
        let cell = Rectangle::new(Point::new(16.0, 24.0), Size::new(6.0, 20.0));
        let block = cursor(screen::CursorKind::Block);
        assert_eq!(cursor_mark(block, true, &m, 0.0), CursorMark::Block(cell));
        assert_eq!(cursor_mark(block, false, &m, 0.0), CursorMark::Outline(cell));
        let beam = cursor_mark(cursor(screen::CursorKind::Beam), true, &m, 0.0);
        assert_eq!(beam, CursorMark::Fill(Rectangle::new(cell.position(), Size::new(2.0, 20.0))));
        let under = cursor_mark(cursor(screen::CursorKind::Underline), true, &m, 0.0);
        let low = Rectangle::new(Point::new(16.0, 42.0), Size::new(6.0, 2.0));
        assert_eq!(under, CursorMark::Fill(low));
        let unfocused_beam = cursor_mark(cursor(screen::CursorKind::Beam), false, &m, 0.0);
        assert_eq!(unfocused_beam, CursorMark::Outline(cell), "any shape is hollow unfocused");
        let pushed = cursor_mark(block, true, &m, 5.0);
        assert_eq!(pushed, CursorMark::Block(Rectangle { y: 29.0, ..cell }), "moves with the rows");
    }

    #[test]
    fn a_changed_row_redraws_its_band_and_the_cursor_redraws_none() {
        use canvas::Program;
        use iced_test::core::renderer::Headless;
        let tokens = crate::tokens::Tokens::bundled().unwrap();
        let palette = tokens.theme("dark").terminal;
        let glyph = |c| screen::Glyph {
            c,
            fg: palette.foreground,
            bg: palette.background,
            bold: false,
            italic: false,
            underline: false,
            underline_kind: screen::Underline::Single,
            underline_color: None,
            strike: false,
            wide: false,
            spacer: false,
        };
        let mut view = View { rows: vec![vec![glyph('x'); 80]; 40], ..View::default() };
        let grid = Grid::new();
        let renderer = iced_test::futures::futures::executor::block_on(iced::Renderer::new(
            MONO,
            Pixels(13.0),
            None,
        ))
        .expect("a headless renderer");
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(800.0, 800.0));
        let draw = |view: &View| {
            let terminal = TerminalView {
                pane: Surface::Preview,
                view,
                cache: &grid,
                metrics: Metrics::new(13.0, 18.0 / 13.0, 14.0, 10.0),
                palette,
                focused: true,
                fit: false,
                marks: Marks::default(),
            };
            let state = State::default();
            let theme = Theme::Dark;
            let _ = Program::<(Surface, Mouse)>::draw(
                &terminal,
                &state,
                &renderer,
                &theme,
                bounds,
                mouse::Cursor::Unavailable,
            );
        };
        draw(&view);
        assert_eq!(grid.drawn(), 5, "forty rows are five bands");
        view.cursor =
            Some(screen::Cursor { line: 3, col: 2, width: 1, shape: screen::CursorKind::Block });
        draw(&view);
        assert_eq!(grid.drawn(), 5, "the cursor is drawn over the bands");
        view.rows[20][0] = glyph('y');
        grid.clear_rows(&[20]);
        draw(&view);
        assert_eq!(grid.drawn(), 6, "one row changed, one band of eight drawn again");
        grid.clear();
        draw(&view);
        assert_eq!(grid.drawn(), 11);
    }

    /// Two panes on one session draw the same grid in one frame. A cache drawn at two places
    /// in one frame is uploaded twice through one text renderer, and wgpu then refuses the
    /// frame ("StagingBelt staging buffer is still mapped"), which closed the window.
    #[test]
    fn each_surface_draws_the_grid_into_caches_of_its_own() {
        use canvas::Program;
        use iced_test::core::renderer::Headless;
        let palette = crate::tokens::Tokens::bundled().unwrap().theme("dark").terminal;
        let glyph = screen::Glyph {
            c: 'x',
            fg: palette.foreground,
            bg: palette.background,
            bold: false,
            italic: false,
            underline: false,
            underline_kind: screen::Underline::Single,
            underline_color: None,
            strike: false,
            wide: false,
            spacer: false,
        };
        let view = View { rows: vec![vec![glyph; 80]; 16], ..View::default() };
        let grid = Grid::new();
        let renderer = iced_test::futures::futures::executor::block_on(iced::Renderer::new(
            MONO,
            Pixels(13.0),
            None,
        ))
        .expect("a headless renderer");
        let (mut panes, a) = iced::widget::pane_grid::State::new(());
        let (b, _) = panes.split(iced::widget::pane_grid::Axis::Vertical, a, ()).unwrap();
        let draw = |surface: Surface, x: f32| {
            let terminal = TerminalView {
                pane: surface,
                view: &view,
                cache: &grid,
                metrics: Metrics::new(13.0, 18.0 / 13.0, 14.0, 10.0),
                palette,
                focused: true,
                fit: false,
                marks: Marks::default(),
            };
            let bounds = Rectangle::new(Point::new(x, 0.0), Size::new(400.0, 400.0));
            let _ = Program::<(Surface, Mouse)>::draw(
                &terminal,
                &State::default(),
                &renderer,
                &Theme::Dark,
                bounds,
                mouse::Cursor::Unavailable,
            );
        };
        draw(Surface::Pane(a), 0.0);
        assert_eq!(grid.drawn(), 2, "sixteen rows are two bands");
        draw(Surface::Pane(b), 400.0);
        assert_eq!(grid.drawn(), 4, "the second pane draws its own bands, not the first's");
        draw(Surface::Pane(a), 0.0);
        draw(Surface::Pane(b), 400.0);
        assert_eq!(grid.drawn(), 4, "each keeps its drawing between frames");
        assert_eq!(grid.surfaces(), 2);
        grid.clear();
        draw(Surface::Pane(a), 0.0);
        grid.clear();
        assert_eq!(grid.surfaces(), 1, "a surface not drawn since the last clear is dropped");
        let before = grid.drawn();
        draw(Surface::Preview, 0.0);
        draw(Surface::Preview, 600.0);
        assert_eq!(grid.drawn(), before + 4, "two previews in one frame draw their own bands");
        draw(Surface::Preview, 600.0);
        assert_eq!(grid.drawn(), before + 4, "a preview keeps its drawing at its place");
    }

    #[test]
    fn typing_hides_the_pointer_until_it_moves() {
        use canvas::Program;
        let palette = crate::tokens::Tokens::bundled().unwrap().theme("dark").terminal;
        let view = View::default();
        let grid = Grid::new();
        let terminal = TerminalView {
            pane: Surface::Preview,
            view: &view,
            cache: &grid,
            metrics: Metrics::new(13.0, 18.0 / 13.0, 14.0, 10.0),
            palette,
            focused: true,
            fit: false,
            marks: Marks::default(),
        };
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(400.0, 300.0));
        let at = mouse::Cursor::Available(Point::new(50.0, 50.0));
        let mut state = State::default();
        let send = |event: Event, state: &mut State| {
            let _ = Program::<(Surface, Mouse)>::update(&terminal, state, &event, bounds, at);
        };
        let moved = Event::Mouse(mouse::Event::CursorMoved { position: Point::new(51.0, 50.0) });
        send(moved.clone(), &mut state);
        let key = iced::keyboard::Key::Character("a".into());
        let typed = Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: iced::keyboard::key::Physical::Unidentified(
                iced::keyboard::key::NativeCode::Unidentified,
            ),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::empty(),
            text: Some("a".into()),
            repeat: false,
        });
        send(typed, &mut state);
        assert!(pointer_hidden(&state, true), "hidden while typing");
        assert!(!pointer_hidden(&state, false), "never over a pane without the keyboard");
        send(moved, &mut state);
        assert!(!pointer_hidden(&state, true), "shown again once it moves");
    }

    #[test]
    fn underlines_keep_their_style_and_their_color() {
        use screen::Underline as U;
        let marks = |kind| underline_marks(kind, 10.0, 20.0, 30.0);
        assert_eq!(marks(U::Single).len(), 1);
        let double = marks(U::Double);
        assert_eq!(double.len(), 2);
        assert!(double[0].y < double[1].y, "two lines, one above the other");
        assert_eq!(marks(U::Dotted).len(), 10, "a dot every other pixel");
        assert_eq!(marks(U::Dashed).len(), 4, "a dash every five pixels");
        let curly = marks(U::Curly);
        assert!(curly.iter().any(|r| r.y < 30.0) && curly.iter().any(|r| r.y == 30.0));
        assert!(marks(U::Dashed).iter().all(|r| r.x + r.width <= 30.0), "never past the run");
        let palette = crate::tokens::Tokens::bundled().unwrap().theme("dark").terminal;
        let screen = crate::screen::Screen::detached(screen::Size { cols: 10, rows: 1 }, palette);
        screen.feed(b"\x1b[4:3m\x1b[58;2;255;0;0mok");
        let view = screen.view();
        let red = Rgba { r: 255, g: 0, b: 0, a: 255 };
        assert_eq!(view.rows[0][0].underline_kind, U::Curly);
        assert_eq!(view.rows[0][0].underline_color, Some(red));
    }

    #[test]
    fn the_scrollbar_thumb_follows_the_view_and_a_click_scrolls_there() {
        let size = Size::new(400.0, 206.0);
        let mut view = View { rows: vec![Vec::new(); 10], history: 90, ..View::default() };
        let (track, top, thumb) = bar_geometry(&view, size).unwrap();
        assert_eq!(track.height, 200.0);
        assert_eq!(thumb, 20.0, "ten rows of a hundred, never under 20 px");
        assert_eq!(top, track.y + track.height - thumb, "the live screen is at the bottom");
        view.offset = 90;
        assert_eq!(bar_geometry(&view, size).unwrap().1, track.y, "the oldest row at the top");
        assert_eq!(bar_offset(&view, size, 0.0), Some(90));
        assert_eq!(bar_offset(&view, size, 500.0), Some(0));
        assert_eq!(bar_offset(&view, size, track.y + 100.0), Some(45));
        view.history = 0;
        assert_eq!(bar_geometry(&view, size), None, "no history, no scrollbar");
    }

    #[test]
    fn the_configs_font_size_is_read_in_points_or_pixels() {
        assert_eq!(font_size("JetBrains Mono 11"), None, "the seeded font keeps the design");
        assert_eq!(font_size("JetBrains Mono 12"), Some(16.0));
        assert_eq!(font_size("Cascadia Code 10.5"), Some(14.0));
        assert_eq!(font_size("JetBrains Mono 15px"), Some(15.0));
        assert_eq!(font_size("JetBrains Mono"), None);
        assert_eq!(font_size(""), None);
    }

    #[test]
    fn symbols_the_mono_font_lacks_use_the_symbol_font() {
        for c in ['⏺', '⎿', '✻', '⏸', '⬢'] {
            assert!(is_symbol(c), "{c}");
        }
        for c in ['a', '─', '│', '●', '界'] {
            assert!(!is_symbol(c), "{c}");
        }
    }

    /// What Claude Code draws: its welcome box, a tool call and its result, the prompt between
    /// two rules, and its cursor hidden, inside the alternate screen and a synchronized update.
    fn claude_code(cols: u16, rows: u16) -> crate::screen::Screen {
        let palette = crate::tokens::Tokens::bundled().unwrap().theme("dark").terminal;
        let screen = crate::screen::Screen::detached(screen::Size { cols, rows }, palette);
        let boxed = |inner: &str, width: usize| {
            let pad = 54 - width;
            format!("\x1b[38;5;173m│\x1b[0m{inner}{}\x1b[38;5;173m│\x1b[0m\r\n", " ".repeat(pad))
        };
        let mut out = String::from("\x1b[?1049h\x1b[?2026h\x1b[?25l\x1b[2J\x1b[H");
        out += &format!("\x1b[38;5;173m╭{}╮\x1b[0m\r\n", "─".repeat(54));
        out += &boxed(" \x1b[1m✻ Welcome to Claude Code!\x1b[0m", 26);
        out += &boxed("   cwd: ~/code/界面 🚀", 22);
        out += &format!("\x1b[38;5;173m╰{}╯\x1b[0m\r\n\r\n", "─".repeat(54));
        out += "\x1b[32m⏺\x1b[0m Bash(cargo test)\r\n";
        out += "  ⎿  test result: ok. 12 passed ✔\r\n\r\n";
        out += &format!("\x1b[2m{}\x1b[0m\r\n", "─".repeat(usize::from(cols)));
        out += "> \r\n";
        out += &format!("\x1b[2m{}\x1b[0m\r\n", "─".repeat(usize::from(cols)));
        out += "  \x1b[2m? for shortcuts\x1b[0m\x1b[12;3H\x1b[?2026l";
        screen.feed(out.as_bytes());
        screen
    }

    fn preview<'a>(view: &'a View, grid: &'a Grid) -> TerminalView<'a> {
        TerminalView {
            pane: Surface::Preview,
            view,
            cache: grid,
            metrics: Metrics::new(13.0, 18.0 / 13.0, 14.0, 10.0),
            palette: crate::tokens::Tokens::bundled().unwrap().theme("dark").terminal,
            focused: false,
            fit: true,
            marks: Marks::default(),
        }
    }

    /// The bandeja's preview of a Claude Code session in a pane 130 columns by 40 rows: the
    /// grid fills the box's width and its last rows (the prompt) end inside the box, instead
    /// of the whole grid shrunk into the left half.
    #[test]
    fn a_preview_fills_its_width_and_shows_where_the_content_ends() {
        let screen = claude_code(130, 40);
        // The conversation went on past what the box holds at the pane's size.
        screen.feed("[25;1H[32m⏺[0m All 12 tests pass.".as_bytes());
        let view = screen.view();
        let grid = Grid::new();
        let box_size = Size::new(1070.0, 300.0);
        let m = preview(&view, &grid).fitted(box_size);
        let used = 130.0 * m.cell_w + 2.0 * m.pad_x;
        assert!(used <= box_size.width + 0.5, "the columns fit: {used}");
        assert!(used >= box_size.width * 0.9, "and fill the box: {used} of {}", box_size.width);
        let last = 24.0;
        let bottom = m.pad_y + (last + 1.0) * m.cell_h;
        assert!(bottom <= box_size.height, "the last row with text is inside: {bottom}");
        assert!(bottom >= box_size.height - 2.0 * m.cell_h, "at the bottom: {bottom}");
        let few = claude_code(80, 16);
        let small = preview(&few.view(), &grid).fitted(Size::new(1070.0, 300.0));
        assert_eq!(small.pad_y, 10.0, "a grid that fits is not moved");
        assert_eq!(small.font_size, 13.0, "nor drawn larger than the pane");
    }

    /// The rows a preview shows follow its content, so a row written below the box moves every
    /// row up: every band is drawn again, not only the written one.
    #[test]
    fn a_preview_redraws_every_band_when_its_rows_move() {
        use canvas::Program;
        use iced_test::core::renderer::Headless;
        let screen = claude_code(130, 40);
        let grid = Grid::new();
        let renderer = iced_test::futures::futures::executor::block_on(iced::Renderer::new(
            MONO,
            Pixels(13.0),
            None,
        ))
        .expect("a headless renderer");
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(1070.0, 300.0));
        let draw = |view: &View| {
            let _ = Program::<(Surface, Mouse)>::draw(
                &preview(view, &grid),
                &State::default(),
                &renderer,
                &Theme::Dark,
                bounds,
                mouse::Cursor::Unavailable,
            );
        };
        draw(&screen.view());
        let before = grid.drawn();
        screen.feed(b"\x1b[30;1Hlater output");
        grid.clear_rows(&[29]);
        draw(&screen.view());
        assert_eq!(grid.drawn() - before, 5, "all five bands, at their new place");
    }

    /// Claude Code's box keeps its right border in one column whatever the rows hold: symbols
    /// from the symbol font, wide CJK and emoji. Every run is drawn at its model column.
    #[test]
    fn claude_code_rows_keep_every_border_in_its_column() {
        let screen = claude_code(130, 40);
        let view = screen.view();
        for (line, row) in view.rows.iter().enumerate().take(4) {
            let right = row.iter().rposition(|g| matches!(g.c, '│' | '╮' | '╯')).unwrap();
            assert_eq!(right, 55, "row {line}");
            let mut col = 0;
            for run in crate::paint::runs(row) {
                assert!(run.start >= col, "row {line}: runs never overlap");
                assert_eq!(row[run.start].c, run.text.chars().next().unwrap(), "row {line}");
                col = run.start + run.cells;
            }
        }
        let wide: Vec<char> = view.rows[2].iter().filter(|g| g.wide).map(|g| g.c).collect();
        assert_eq!(wide, ['界', '面', '🚀'], "wide characters take two columns");
        assert_eq!(view.rows[1][2].c, '✻');
        assert!(!view.rows[1][2].wide, "✻ is one column, as Claude Code counts it");
    }

    /// Claude Code hides the terminal's cursor and draws its own; no block is drawn for it.
    #[test]
    fn a_hidden_cursor_is_not_drawn_in_a_pane_or_a_preview() {
        let screen = claude_code(130, 40);
        assert_eq!(screen.view().cursor, None, "hidden with ESC [ ? 25 l");
        screen.feed(b"\x1b[?25h");
        let shown = screen.view().cursor.expect("shown again with ESC [ ? 25 h");
        assert_eq!((shown.line, shown.col), (11, 2), "where the program put it");
    }

    #[test]
    fn a_point_maps_to_its_cell_and_half() {
        let m = Metrics::new(10.0, 2.0, 0.0, 0.0);
        assert_eq!(m.cell_at(Point::new(6.5, 45.0)), (2, 1, false));
        assert_eq!(m.cell_at(Point::new(11.0, 0.0)), (0, 1, true));
        assert_eq!(m.cell_at(Point::new(-5.0, -5.0)), (0, 0, false));
    }
}
