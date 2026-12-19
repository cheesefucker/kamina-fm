use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pointer {
    Move(Point),
    Press { button: mouse::Button, at: Point, window: Point, double: bool },
    Release(Point),
    Leave,
    Wheel(f32),
}

/// Reports pointer events over its content, relative to its top left corner.
/// While a button is held, moves and the release are reported outside the bounds too.
/// The callback decides which events become messages, so idle moves cost nothing.
pub struct Hit<'a, Message> {
    content: Element<'a, Message>,
    on_event: Box<dyn Fn(Pointer) -> Option<Message> + 'a>,
}

#[derive(Default)]
struct State {
    held: bool,
    over: bool,
    click: Option<mouse::Click>,
}

pub fn hit<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    on_event: impl Fn(Pointer) -> Option<Message> + 'a,
) -> Element<'a, Message> {
    Element::new(Hit { content: content.into(), on_event: Box::new(on_event) })
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Hit<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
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
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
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
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event
            && cursor.is_over(layout.bounds())
        {
            let (mouse::ScrollDelta::Lines { y, .. } | mouse::ScrollDelta::Pixels { y, .. }) = delta;
            if let Some(message) = (self.on_event)(Pointer::Wheel(*y)) {
                shell.publish(message);
                shell.capture_event();
                return;
            }
        }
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
        let state: &mut State = tree.state.downcast_mut();
        let bounds = layout.bounds();
        let over = cursor.is_over(bounds);
        let offset = Vector::new(bounds.x, bounds.y);
        let mut send = |pointer| {
            if let Some(message) = (self.on_event)(pointer) {
                shell.publish(message);
                true
            } else {
                false
            }
        };
        match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if state.held {
                    send(Pointer::Move(*position - offset));
                } else if over {
                    send(Pointer::Move(*position - offset));
                } else if state.over {
                    send(Pointer::Leave);
                }
                state.over = over;
            }
            Event::Mouse(mouse::Event::CursorLeft) if state.over && !state.held => {
                state.over = false;
                send(Pointer::Leave);
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) if over => {
                if shell.is_event_captured() {
                    return;
                }
                let Some(position) = cursor.position() else { return };
                let click = mouse::Click::new(position, *button, state.click);
                let double = click.kind() == mouse::click::Kind::Double;
                state.click = Some(click);
                state.held = *button == mouse::Button::Left;
                let sent = match (self.on_event)(Pointer::Press {
                    button: *button,
                    at: position - offset,
                    window: position,
                    double,
                }) {
                    Some(message) => {
                        shell.publish(message);
                        true
                    }
                    None => false,
                };
                if sent {
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.held => {
                state.held = false;
                let at = cursor.position().map_or(Point::ORIGIN, |p| p - offset);
                send(Pointer::Release(at));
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
        renderer: &iced::Renderer,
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
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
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
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
