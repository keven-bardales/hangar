//! Wheel notches that glide: wraps a scrollable and turns each notch into pixel steps handed
//! to it frame by frame over [`crate::scroll::GLIDE`], eased out. Touchpad pixels and
//! Shift or Ctrl with the wheel go through untouched, and nothing redraws once it arrives.
//!
//! It can also hold back the messages the scrollable publishes while it scrolls: every
//! published message makes the window rebuild its whole view, so a list that draws a margin
//! beyond its viewport only needs to report once it has moved out of it.

use crate::scroll::Glide;
use iced::advanced::layout;
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, overlay};
use iced::time::Instant;
use iced::window::RedrawRequest;
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector, keyboard, mouse, window};

/// Pixels a wheel line scrolls, as iced's scrollable moves for one.
pub const LINE: f32 = 60.0;

/// The time of the first frame after a notch, handed out at once so the list answers the
/// notch without waiting for a frame.
const FIRST_FRAME: std::time::Duration = std::time::Duration::from_millis(16);

/// How long a held report waits for a newer one before it is published anyway, so the window
/// learns where the list stopped.
const HOLD: std::time::Duration = std::time::Duration::from_millis(120);

/// What to do with a message the content published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Not a report of the scroll: goes on at once.
    Pass,
    /// A report of the scroll that can wait: only the newest is kept, and it goes on when the
    /// scroll stops for [`HOLD`].
    Wait,
    /// A report of the scroll the window needs now; it replaces any held one.
    Send,
}

type Judge<'a, Message> = Box<dyn Fn(&Message) -> Verdict + 'a>;

pub struct Smooth<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    judge: Option<Judge<'a, Message>>,
}

impl<'a, Message, Theme, Renderer> Smooth<'a, Message, Theme, Renderer> {
    pub fn new(content: impl Into<Element<'a, Message, Theme, Renderer>>) -> Self {
        Smooth { content: content.into(), judge: None }
    }

    /// Judges every message the content publishes; see [`Verdict`].
    pub fn judge(mut self, judge: impl Fn(&Message) -> Verdict + 'a) -> Self {
        self.judge = Some(Box::new(judge));
        self
    }
}

struct State<Message> {
    glide: Option<Glide>,
    /// Where the pointer was at the notch, so the steps reach the list if it moves away.
    at: Option<Point>,
    modifiers: keyboard::Modifiers,
    /// The time of the last frame drawn, which a glide never starts before.
    frame: Option<Instant>,
    /// The newest report that can wait, and when it stops waiting.
    held: Option<(Message, Instant)>,
}

impl<Message> Default for State<Message> {
    fn default() -> Self {
        State {
            glide: None,
            at: None,
            modifiers: keyboard::Modifiers::default(),
            frame: None,
            held: None,
        }
    }
}

impl<Message, Theme, Renderer> Smooth<'_, Message, Theme, Renderer>
where
    Message: 'static,
    Renderer: renderer::Renderer,
{
    /// Hands `event` to the content, holding back what [`Smooth::judge`] says can wait.
    // The same arguments `Widget::update` takes, passed down to the content.
    #[allow(clippy::too_many_arguments)]
    fn pass(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let Some(judge) = self.judge.as_ref() else {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
            return;
        };
        let mut sent = Vec::new();
        let mut inner = Shell::new(&mut sent);
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            &mut inner,
            viewport,
        );
        if inner.is_event_captured() {
            shell.capture_event();
        }
        match inner.redraw_request() {
            RedrawRequest::NextFrame => shell.request_redraw(),
            RedrawRequest::At(at) => shell.request_redraw_at(at),
            RedrawRequest::Wait => {}
        }
        if inner.is_layout_invalid() {
            shell.invalidate_layout();
        }
        if inner.are_widgets_invalid() {
            shell.invalidate_widgets();
        }
        drop(inner);
        let state = tree.state.downcast_mut::<State<Message>>();
        for message in sent {
            match judge(&message) {
                Verdict::Pass => shell.publish(message),
                Verdict::Send => {
                    state.held = None;
                    shell.publish(message);
                }
                Verdict::Wait => {
                    let due = state.held.as_ref().map_or(Instant::now() + HOLD, |(_, due)| *due);
                    shell.request_redraw_at(due);
                    state.held = Some((message, due));
                }
            }
        }
    }

    /// Hands `pixels` of travel to the content as a touchpad would.
    // The same arguments `Widget::update` takes, passed down to the content.
    #[allow(clippy::too_many_arguments)]
    fn deliver(
        &mut self,
        tree: &mut Tree,
        pixels: f32,
        layout: Layout<'_>,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let Some(at) = tree.state.downcast_ref::<State<Message>>().at else { return };
        let event = Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: pixels },
        });
        self.pass(
            tree,
            &event,
            layout,
            mouse::Cursor::Available(at),
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Smooth<'_, Message, Theme, Renderer>
where
    Message: 'static,
    Renderer: renderer::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Message>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<Message>::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State<Message>>();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
            }
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x, y },
            }) if *x == 0.0
                && *y != 0.0
                && !state.modifiers.shift()
                && !state.modifiers.control()
                && cursor.is_over(layout.bounds()) =>
            {
                let now = state.frame.map_or(Instant::now(), |f| f.max(Instant::now()));
                Glide::push(&mut state.glide, y * LINE, now);
                state.at = cursor.position();
                let first = state.glide.as_mut().map(|g| g.step(now + FIRST_FRAME));
                if let Some((pixels, arrived)) = first {
                    if arrived {
                        state.glide = None;
                    }
                    self.deliver(tree, pixels, layout, renderer, clipboard, shell, viewport);
                }
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            // The touchpad or a press takes over from a glide on its way.
            Event::Mouse(mouse::Event::WheelScrolled { .. } | mouse::Event::ButtonPressed(_)) => {
                state.glide = None;
            }
            Event::Window(window::Event::RedrawRequested(at)) => {
                state.frame = Some(*at);
                match state.held.take() {
                    Some((message, due)) if due <= *at => shell.publish(message),
                    held => state.held = held,
                }
                if let Some(glide) = state.glide.as_mut() {
                    let (pixels, arrived) = glide.step(*at);
                    if arrived {
                        state.glide = None;
                    } else {
                        shell.request_redraw();
                    }
                    if pixels != 0.0 {
                        self.deliver(tree, pixels, layout, renderer, clipboard, shell, viewport);
                    }
                }
            }
            _ => {}
        }
        self.pass(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message, Theme, Renderer> From<Smooth<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'static,
    Theme: 'a,
    Renderer: 'a + renderer::Renderer,
{
    fn from(smooth: Smooth<'a, Message, Theme, Renderer>) -> Self {
        Element::new(smooth)
    }
}
