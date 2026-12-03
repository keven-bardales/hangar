//! A line of rich text that can be selected, across lines and turns.
//!
//! iced's `rich_text` draws spans and opens links but cannot be selected. This widget draws
//! the same spans and reports where the pointer is in the text (`Paragraph::hit_test` gives
//! the byte offset of the nearest character), so the window keeps one selection over the
//! whole conversation: from `(line, offset)` to `(line, offset)`, where a line is a
//! [`LineKey`]. The window hands each line the part of the selection inside it, and the line
//! draws it as a highlight on split spans, the way rich text draws a code span's background.
//!
//! A press that does not move still opens a link; a drag that starts on a link selects.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self as core_text, Highlight, Paragraph as _, Span};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell, mouse};
use iced::widget::text::{LineHeight, Shaping, Wrapping};
use iced::{
    Background, Border, Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Renderer,
    Size, Theme, Vector,
};
use std::time::{Duration, Instant};

use hangar_chat::TurnId;

/// Which selectable line: its turn and its place among the turn's lines, in drawing order.
pub type LineKey = (TurnId, u32);

/// How far a press may move and still be a click on a link.
const CLICK_SLOP: f32 = 4.0;
/// Two presses this close together are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// What the pointer did on a line.
#[derive(Clone, Debug, PartialEq)]
pub enum Gesture {
    /// The button went down at byte `at`; `clicks` counts a double or triple click.
    Press { key: LineKey, at: usize, clicks: u8, shift: bool },
    /// The pointer moved over this line while a selection is being dragged.
    Drag { key: LineKey, at: usize },
    /// The button came up after a press on this line.
    Release,
    /// The pointer rests on a link of this line (or left it): what popovers start from.
    Hover(Option<(LineKey, String)>),
}

type Paragraph = <Renderer as core_text::Renderer>::Paragraph;

pub struct Selectable<'a, Message> {
    spans: Vec<Span<'a, String, Font>>,
    key: LineKey,
    size: f32,
    font: Font,
    color: Option<Color>,
    dragging: bool,
    wrap: bool,
    line_height: LineHeight,
    on_gesture: Box<dyn Fn(Gesture) -> Message + 'a>,
    on_link: Box<dyn Fn(String) -> Message + 'a>,
}

impl<'a, Message> Selectable<'a, Message> {
    /// A line whose `selected` byte range, if any, is highlighted with `highlight`.
    pub fn new(
        spans: Vec<Span<'a, String, Font>>,
        key: LineKey,
        selected: Option<(usize, usize)>,
        highlight: Color,
        on_gesture: impl Fn(Gesture) -> Message + 'a,
        on_link: impl Fn(String) -> Message + 'a,
    ) -> Self {
        let spans = match selected {
            Some((start, end)) if start < end => split(spans, start, end, highlight),
            _ => spans,
        };
        Selectable {
            spans,
            key,
            size: 14.0,
            font: Font::DEFAULT,
            color: None,
            dragging: false,
            wrap: true,
            line_height: LineHeight::default(),
            on_gesture: Box::new(on_gesture),
            on_link: Box::new(on_link),
        }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = font;
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// The height of each line, relative to the size: prose reads looser than a label.
    pub fn line_height(mut self, line_height: LineHeight) -> Self {
        self.line_height = line_height;
        self
    }

    /// Whether long lines wrap; a line that does not takes its own width, for a sideways
    /// scroll around it.
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    /// Whether a selection is being dragged, so moving over this line extends it.
    pub fn dragging(mut self, dragging: bool) -> Self {
        self.dragging = dragging;
        self
    }
}

/// The spans with the bytes from `start` to `end` cut out into their own highlighted spans.
fn split<'a>(
    spans: Vec<Span<'a, String, Font>>,
    start: usize,
    end: usize,
    highlight: Color,
) -> Vec<Span<'a, String, Font>> {
    let mut out = Vec::with_capacity(spans.len() + 2);
    let mut at = 0;
    for span in spans {
        let text = span.text.to_string();
        let (from, to) = (at, at + text.len());
        at = to;
        let cut_start = start.clamp(from, to) - from;
        let cut_end = end.clamp(from, to) - from;
        if cut_start == cut_end
            || !text.is_char_boundary(cut_start)
            || !text.is_char_boundary(cut_end)
        {
            out.push(span);
            continue;
        }
        let piece = |range: std::ops::Range<usize>, lit: bool| {
            let mut part = span.clone();
            part.text = text[range].to_string().into();
            if lit {
                part.highlight = Some(Highlight {
                    background: Background::Color(highlight),
                    border: Border::default(),
                });
            }
            part
        };
        if cut_start > 0 {
            out.push(piece(0..cut_start, false));
        }
        out.push(piece(cut_start..cut_end, true));
        if cut_end < text.len() {
            out.push(piece(cut_end..text.len(), false));
        }
    }
    out
}

#[derive(Default)]
struct State {
    spans: Vec<Span<'static, String, Font>>,
    paragraph: Paragraph,
    /// Where the button went down on this line, and the link under it then.
    pressed: Option<(Point, Option<String>)>,
    last_press: Option<(Instant, Point, u8)>,
    /// The last place a drag reported, so a still pointer sends nothing.
    reported: Option<usize>,
    hovered: Option<usize>,
    shift: bool,
}

impl<Message> Widget<Message, Theme, Renderer> for Selectable<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        let width = if self.wrap { Length::Fill } else { Length::Shrink };
        Size { width, height: Length::Shrink }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let (width, wrapping) = if self.wrap {
            (Length::Fill, Wrapping::WordOrGlyph)
        } else {
            (Length::Shrink, Wrapping::None)
        };
        layout::sized(limits, width, Length::Shrink, |limits| {
            let bounds = limits.max();
            let text = core_text::Text {
                content: self.spans.as_slice(),
                bounds,
                size: Pixels(self.size),
                line_height: self.line_height,
                font: self.font,
                align_x: core_text::Alignment::Default,
                align_y: iced::alignment::Vertical::Top,
                shaping: Shaping::Advanced,
                wrapping,
            };
            if state.spans != self.spans {
                state.paragraph = Paragraph::with_spans(text);
                state.spans = self.spans.iter().cloned().map(Span::to_static).collect();
            } else if state.paragraph.bounds() != bounds {
                state.paragraph.resize(bounds);
            }
            state.paragraph.min_bounds()
        })
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        defaults: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        if !layout.bounds().intersects(viewport) {
            return;
        }
        let state = tree.state.downcast_ref::<State>();
        let translation = layout.position() - Point::ORIGIN;
        for (index, span) in self.spans.iter().enumerate() {
            let hovered = state.hovered == Some(index);
            if let Some(highlight) = span.highlight {
                for bounds in state.paragraph.span_bounds(index) {
                    let bounds = Rectangle::new(
                        bounds.position() - Vector::new(span.padding.left, span.padding.top),
                        bounds.size() + Size::new(span.padding.x(), span.padding.y()),
                    );
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: bounds + translation,
                            border: highlight.border,
                            ..Default::default()
                        },
                        highlight.background,
                    );
                }
            }
            if span.underline || span.strikethrough || hovered {
                let size = span.size.unwrap_or(Pixels(self.size));
                let line_height = span.line_height.unwrap_or(self.line_height).to_absolute(size);
                let color = span.color.or(self.color).unwrap_or(defaults.text_color);
                let baseline =
                    translation + Vector::new(0.0, size.0 + (line_height.0 - size.0) / 2.0);
                for bounds in state.paragraph.span_bounds(index) {
                    if span.underline || hovered {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: Rectangle::new(
                                    bounds.position() + baseline - Vector::new(0.0, size.0 * 0.08),
                                    Size::new(bounds.width, 1.0),
                                ),
                                ..Default::default()
                            },
                            color,
                        );
                    }
                    if span.strikethrough {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: Rectangle::new(
                                    bounds.position() + baseline - Vector::new(0.0, size.0 / 2.0),
                                    Size::new(bounds.width, 1.0),
                                ),
                                ..Default::default()
                            },
                            color,
                        );
                    }
                }
            }
        }
        let style = iced::widget::text::Style { color: self.color };
        let _ = theme;
        widget::text::draw(renderer, defaults, layout.bounds(), &state.paragraph, style, viewport);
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
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let inside = cursor.position_in(bounds);
        let offset = |state: &State, point: Point| {
            let len: usize = self.spans.iter().map(|s| s.text.len()).sum();
            match state.paragraph.hit_test(point) {
                Some(hit) => hit.cursor().min(len),
                None if point.y > state.paragraph.min_height() => len,
                None => 0,
            }
        };
        match event {
            Event::Keyboard(iced::keyboard::Event::ModifiersChanged(mods)) => {
                state.shift = mods.shift();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let hovered = inside
                    .and_then(|point| state.paragraph.hit_span(point))
                    .filter(|&span| self.spans.get(span).is_some_and(|s| s.link.is_some()));
                if hovered != state.hovered {
                    let link = hovered.and_then(|span| self.spans[span].link.clone());
                    let link = link.map(|link| (self.key, link));
                    let was = state.hovered.is_some();
                    state.hovered = hovered;
                    shell.request_redraw();
                    if link.is_some() || was {
                        shell.publish((self.on_gesture)(Gesture::Hover(link)));
                    }
                }
                // A drag extends over every line the pointer crosses, also past its sides.
                let Some(position) = cursor.position() else { return };
                let band = position.y >= bounds.y && position.y < bounds.y + bounds.height;
                if self.dragging && band {
                    let point = Point::new(
                        (position.x - bounds.x).clamp(0.0, bounds.width),
                        position.y - bounds.y,
                    );
                    let at = offset(state, point);
                    if state.reported != Some(at) {
                        state.reported = Some(at);
                        shell.publish((self.on_gesture)(Gesture::Drag { key: self.key, at }));
                    }
                } else {
                    state.reported = None;
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(point) = inside else { return };
                let now = Instant::now();
                let clicks = match state.last_press {
                    Some((then, at, n))
                        if now.duration_since(then) < DOUBLE_CLICK
                            && at.distance(point) < CLICK_SLOP =>
                    {
                        (n % 3) + 1
                    }
                    _ => 1,
                };
                state.last_press = Some((now, point, clicks));
                let link = state.hovered.and_then(|span| self.spans.get(span)?.link.clone());
                state.pressed = Some((point, link));
                state.reported = None;
                let at = offset(state, point);
                shell.publish((self.on_gesture)(Gesture::Press {
                    key: self.key,
                    at,
                    clicks,
                    shift: state.shift,
                }));
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let Some((from, link)) = state.pressed.take() else {
                    // The line that took the press may have scrolled away: the line under the
                    // pointer ends the drag instead.
                    let over = cursor
                        .position()
                        .is_some_and(|p| p.y >= bounds.y && p.y < bounds.y + bounds.height);
                    if self.dragging && over {
                        shell.publish((self.on_gesture)(Gesture::Release));
                    }
                    return;
                };
                let still =
                    cursor.position_in(bounds).is_some_and(|p| p.distance(from) < CLICK_SLOP);
                shell.publish((self.on_gesture)(Gesture::Release));
                if still && let Some(link) = link {
                    shell.publish((self.on_link)(link));
                }
            }
            _ => {}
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
        match cursor.position_in(layout.bounds()) {
            Some(_) if state.hovered.is_some() => mouse::Interaction::Pointer,
            Some(_) => mouse::Interaction::Text,
            None => mouse::Interaction::None,
        }
    }
}

impl<'a, Message: 'a> From<Selectable<'a, Message>> for Element<'a, Message> {
    fn from(line: Selectable<'a, Message>) -> Self {
        Element::new(line)
    }
}

/// The word around byte `at` of a line: what a double click selects.
pub fn word_at(line: &str, at: usize) -> (usize, usize) {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut at = at.min(line.len());
    // `at` is measured on the drawn spans, which may not land on a character of `line`.
    while !line.is_char_boundary(at) {
        at -= 1;
    }
    let start = line[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end =
        line[at..].char_indices().find(|(_, c)| !is_word(*c)).map_or(line.len(), |(i, _)| at + i);
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(spans: &[Span<'_, String, Font>]) -> Vec<(String, bool)> {
        spans.iter().map(|s| (s.text.to_string(), s.highlight.is_some())).collect()
    }

    #[test]
    fn a_selection_cuts_the_spans_it_covers_into_lit_pieces() {
        let spans = vec![Span::new("hola "), Span::new("mundo").link("x".to_string())];
        let cut = split(spans, 2, 7, Color::WHITE);
        assert_eq!(
            texts(&cut),
            [
                ("ho".into(), false),
                ("la ".into(), true),
                ("mu".into(), true),
                ("ndo".into(), false)
            ]
        );
        assert_eq!(cut[2].link.as_deref(), Some("x"), "a cut link still opens");
        let whole = split(vec![Span::new("ñandú")], 0, "ñandú".len(), Color::WHITE);
        assert_eq!(texts(&whole), [("ñandú".into(), true)]);
    }

    #[test]
    fn a_double_click_takes_the_word_around_it() {
        assert_eq!(word_at("abre src_main.rs ya", 6), (5, 13));
        assert_eq!(word_at("uno dos", 3), (0, 3));
        assert_eq!(word_at("", 0), (0, 0));
        // Byte 2 falls inside "ñ": no panic, the word around it.
        assert_eq!(word_at("añejo vino", 2), (0, 6));
    }
}
