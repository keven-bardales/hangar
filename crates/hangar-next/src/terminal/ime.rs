//! Asks the system for its input method over a terminal that has the keyboard, so the Win+.
//! emoji panel and composed input (Chinese, Japanese, dead keys on some layouts) reach the
//! program. A canvas cannot ask for one, so this wraps the terminal's canvas and answers for it:
//! what is composed shows over the cursor (the system draws it), and the finished text becomes
//! a message the window types into the session.

use iced::advanced::input_method::{self, InputMethod, Preedit, Purpose};
use iced::advanced::layout;
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, overlay};
use iced::{Element, Event, Length, Rectangle, Size, Vector, mouse};

pub struct Ime<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    /// Where the terminal's cursor is, inside the wrapped area; `None` asks for no input method.
    cursor: Option<Rectangle>,
    on_commit: Box<dyn Fn(String) -> Message + 'a>,
}

impl<'a, Message, Theme, Renderer> Ime<'a, Message, Theme, Renderer> {
    pub fn new(
        content: impl Into<Element<'a, Message, Theme, Renderer>>,
        cursor: Option<Rectangle>,
        on_commit: impl Fn(String) -> Message + 'a,
    ) -> Self {
        Ime { content: content.into(), cursor, on_commit: Box::new(on_commit) }
    }
}

/// What the input method is composing, shown over the cursor until it commits.
#[derive(Default)]
struct State {
    preedit: Option<Preedit>,
}

/// The input method request for a cursor at `cursor` inside `bounds`, with what is being
/// composed.
pub fn request(bounds: Rectangle, cursor: Rectangle, preedit: Option<&Preedit>) -> InputMethod {
    let at = Rectangle { x: bounds.x + cursor.x, y: bounds.y + cursor.y, ..cursor };
    InputMethod::Enabled { cursor: at, purpose: Purpose::Terminal, preedit: preedit.cloned() }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Ime<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(State::default())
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
        let Some(at) = self.cursor else { return };
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::InputMethod(input_method::Event::Opened) => {
                state.preedit = Some(Preedit::new());
            }
            Event::InputMethod(input_method::Event::Closed) => state.preedit = None,
            Event::InputMethod(input_method::Event::Preedit(content, selection)) => {
                state.preedit = Some(Preedit {
                    content: content.clone(),
                    selection: selection.clone(),
                    text_size: None,
                });
                shell.request_redraw();
            }
            Event::InputMethod(input_method::Event::Commit(text)) => {
                state.preedit = Some(Preedit::new());
                if !text.is_empty() {
                    shell.publish((self.on_commit)(text.clone()));
                    shell.capture_event();
                }
            }
            Event::Window(iced::window::Event::RedrawRequested(_)) => {
                let preedit = state.preedit.as_ref().filter(|p| !p.content.is_empty());
                shell.request_input_method(&request(layout.bounds(), at, preedit));
            }
            _ => {}
        }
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

impl<'a, Message, Theme, Renderer> From<Ime<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: 'a + renderer::Renderer,
{
    fn from(ime: Ime<'a, Message, Theme, Renderer>) -> Self {
        Element::new(ime)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Point, Size};

    #[test]
    fn the_input_method_sits_on_the_terminal_cursor_and_says_it_is_a_terminal() {
        let bounds = Rectangle::new(Point::new(400.0, 40.0), Size::new(800.0, 600.0));
        let cursor =
            Rectangle::new(Point::new(14.0 + 7.8 * 3.0, 10.0 + 18.0), Size::new(7.8, 18.0));
        let composing = Preedit { content: "にほ".to_string(), selection: None, text_size: None };
        let InputMethod::Enabled { cursor: at, purpose, preedit } =
            request(bounds, cursor, Some(&composing))
        else {
            panic!("a focused terminal asks for the input method");
        };
        assert_eq!((at.x, at.y), (400.0 + 14.0 + 7.8 * 3.0, 40.0 + 28.0));
        assert_eq!(purpose, Purpose::Terminal);
        assert_eq!(preedit.map(|p| p.content).as_deref(), Some("にほ"));
    }
}
