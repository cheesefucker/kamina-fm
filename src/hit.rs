use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::time::{Duration, Instant};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// A swipe without news for this long is over, for systems that do not report its end.
pub const SWIPE_TIMEOUT: Duration = Duration::from_millis(700);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pointer {
    Move(Point),
    Press { button: mouse::Button, at: Point, window: Point, double: bool },
    Release(Point),
    Leave,
    Wheel { y: f32, pixels: bool },
    /// Two fingers moved sideways on a touchpad, with the distance since they touched it.
    Swipe(f32),
    SwipeEnd,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Axis {
    Vertical,
    Horizontal,
}

/// Decides once per touchpad gesture whether it scrolls or swipes.
#[derive(Default)]
struct Gesture {
    sum: Vector,
    axis: Option<Axis>,
    last: Option<Instant>,
}

impl Gesture {
    fn feed(&mut self, x: f32, y: f32, now: Instant) -> Option<Pointer> {
        let pause = if self.axis == Some(Axis::Horizontal) { SWIPE_TIMEOUT } else { Duration::from_millis(250) };
        if self.last.is_some_and(|last| now.duration_since(last) > pause) {
            *self = Self::default();
        }
        // Wayland reports lifted fingers as a movement by zero.
        if x == 0.0 && y == 0.0 {
            let swiped = self.axis == Some(Axis::Horizontal);
            *self = Self::default();
            return swiped.then_some(Pointer::SwipeEnd);
        }
        self.last = Some(now);
        self.sum = self.sum + Vector::new(x, y);
        if self.axis.is_none() && self.sum.x.hypot(self.sum.y) > 8.0 {
            let sideways = self.sum.x.abs() > self.sum.y.abs() * 1.5;
            self.axis = Some(if sideways { Axis::Horizontal } else { Axis::Vertical });
        }
        (self.axis == Some(Axis::Horizontal)).then_some(Pointer::Swipe(self.sum.x))
    }
}

/// Reports pointer events over its content, relative to its top left corner.
/// While a button is held, moves and the release are reported outside the bounds too.
/// The callback decides which events become messages, so idle moves cost nothing.
pub struct Hit<'a, Message> {
    content: Element<'a, Message>,
    on_event: Box<dyn Fn(Pointer) -> Option<Message> + 'a>,
    /// Whether presses that the content took are reported as well.
    all: bool,
}

thread_local! {
    static GRAB: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Forgets held buttons. When the compositor takes over a drag, their release is never reported.
pub fn release() {
    GRAB.set(GRAB.get() + 1);
}

/// Changes whenever held buttons were forgotten.
pub fn grabs() -> u64 {
    GRAB.get()
}

#[derive(Default)]
struct State {
    grab: u64,
    held: bool,
    over: bool,
    click: Option<mouse::Click>,
    gesture: Gesture,
}

pub fn hit<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    on_event: impl Fn(Pointer) -> Option<Message> + 'a,
) -> Element<'a, Message> {
    Element::new(Hit { content: content.into(), on_event: Box::new(on_event), all: false })
}

/// Also hears presses of a button inside, which keeps them for itself otherwise.
pub fn hit_button<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    on_event: impl Fn(Pointer) -> Option<Message> + 'a,
) -> Element<'a, Message> {
    Element::new(Hit { content: content.into(), on_event: Box::new(on_event), all: true })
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
            let (y, pixels) = match delta {
                mouse::ScrollDelta::Lines { y, .. } => (*y, false),
                mouse::ScrollDelta::Pixels { y, .. } => (*y, true),
            };
            let mut message = (self.on_event)(Pointer::Wheel { y, pixels });
            if let mouse::ScrollDelta::Pixels { x, y } = delta
                && message.is_none()
            {
                let state: &mut State = tree.state.downcast_mut();
                message = state.gesture.feed(*x, *y, Instant::now()).and_then(&self.on_event);
            }
            if let Some(message) = message {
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
        if state.grab != GRAB.get() {
            (state.grab, state.held, state.over) = (GRAB.get(), false, false);
        }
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
                if shell.is_event_captured() && !self.all {
                    return;
                }
                let Some(position) = cursor.position() else { return };
                let click = mouse::Click::new(position, *button, state.click);
                let double = click.kind() == mouse::click::Kind::Double;
                state.click = Some(click);
                state.held = matches!(*button, mouse::Button::Left | crate::touch::HOLD);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gestures_keep_their_axis() {
        let now = Instant::now();
        let mut gesture = Gesture::default();
        assert_eq!(gesture.feed(5.0, 1.0, now), None);
        assert_eq!(gesture.feed(6.0, 1.0, now), Some(Pointer::Swipe(11.0)));
        assert_eq!(gesture.feed(0.0, 30.0, now), Some(Pointer::Swipe(11.0)));
        assert_eq!(gesture.feed(0.0, 0.0, now), Some(Pointer::SwipeEnd));
        assert_eq!(gesture.feed(1.0, 12.0, now), None);
        assert_eq!(gesture.feed(90.0, 0.0, now), None);
        assert_eq!(gesture.feed(0.0, 0.0, now), None);
        assert_eq!(gesture.feed(-20.0, 0.0, now), Some(Pointer::Swipe(-20.0)));
    }
}
