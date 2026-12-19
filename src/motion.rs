use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::time::{Duration, Instant};
use iced::{Element, Event, Length, Rectangle, Size, Vector, window};

const ENTER: Duration = Duration::from_millis(180);
const LEAVE: Duration = Duration::from_millis(120);

/// Fades and slides its content in when it appears, when `key` changes, and out when it leaves.
/// The clock runs inside the widget, so a window without animations is never redrawn.
pub struct Motion<'a, Message> {
    content: Element<'a, Message>,
    key: u64,
    from: Vector,
    shift: f32,
    leaving: bool,
    clip: bool,
    enabled: bool,
}

struct State {
    key: u64,
    leaving: bool,
    shift: f32,
    from: Vector,
    to: Vector,
    alpha: (f32, f32),
    start: Option<Instant>,
    progress: f32,
}

impl State {
    fn begin(&mut self, from: Vector, to: Vector, alpha: (f32, f32)) {
        (self.from, self.to, self.alpha) = (from, to, alpha);
        self.start = None;
        self.progress = 0.0;
    }

    fn look(&self) -> (Vector, f32) {
        let eased = 1.0 - (1.0 - self.progress).powi(3);
        let mix = |a: f32, b: f32| a + (b - a) * eased;
        let offset = Vector::new(mix(self.from.x, self.to.x), mix(self.from.y, self.to.y));
        (offset, mix(self.alpha.0, self.alpha.1))
    }
}

pub fn motion<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    enabled: bool,
    key: u64,
    from: Vector,
) -> Motion<'a, Message> {
    Motion { content: content.into(), key, from, shift: 0.0, leaving: false, clip: false, enabled }
}

impl<Message> Motion<'_, Message> {
    /// Moves the content sideways at once; going back to zero is animated.
    pub fn shift(mut self, shift: f32) -> Self {
        self.shift = shift;
        self
    }

    /// Plays the way out. The content gets no events any more.
    pub fn leaving(mut self, leaving: bool) -> Self {
        self.leaving = leaving;
        self
    }

    pub fn clip(mut self) -> Self {
        self.clip = true;
        self
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Motion<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            key: self.key,
            leaving: self.leaving,
            shift: self.shift,
            from: self.from,
            to: Vector::ZERO,
            alpha: (0.0, 1.0),
            start: None,
            progress: if self.enabled { 0.0 } else { 1.0 },
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
        let state: &mut State = tree.state.downcast_mut();
        if self.leaving && !state.leaving {
            let (offset, alpha) = state.look();
            state.begin(offset, self.from * 0.6, (alpha, 0.0));
        } else if self.key != state.key || self.leaving != state.leaving {
            state.begin(self.from, Vector::ZERO, (0.0, 1.0));
        } else if self.shift == 0.0 && state.shift != 0.0 {
            state.begin(Vector::new(state.shift, 0.0), Vector::ZERO, (1.0, 1.0));
        }
        if !self.enabled {
            state.progress = 1.0;
        }
        (state.key, state.leaving, state.shift) = (self.key, self.leaving, self.shift);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if !self.leaving {
            self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
        }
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
        let state: &mut State = tree.state.downcast_mut();
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && state.progress < 1.0
        {
            let start = *state.start.get_or_insert(*now);
            let length = if state.leaving { LEAVE } else { ENTER };
            let passed = now.saturating_duration_since(start);
            state.progress = (passed.as_secs_f32() / length.as_secs_f32()).min(1.0);
            shell.request_redraw();
        }
        if !self.leaving {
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
        if self.leaving {
            return mouse::Interaction::None;
        }
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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
        let (offset, alpha) = tree.state.downcast_ref::<State>().look();
        // Whole pixels, so text and shapes move together.
        let offset = Vector::new((offset.x + self.shift).round(), offset.y.round());
        if alpha <= 0.0 && self.leaving {
            return;
        }
        // Scroll areas and stacks clip themselves to the viewport, which must not move along.
        let visible = if self.clip {
            layout.bounds().intersection(viewport).unwrap_or_default() - offset
        } else {
            *viewport
        };
        let mut draw = |renderer: &mut iced::Renderer| {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, &visible);
        };
        if offset == Vector::ZERO && alpha >= 1.0 {
            return draw(renderer);
        }
        let outer = iced_wgpu::layer::opacity();
        iced_wgpu::layer::set_opacity(outer * alpha);
        if self.clip {
            renderer.with_layer(layout.bounds(), |renderer| renderer.with_translation(offset, &mut draw));
        } else {
            renderer.with_translation(offset, &mut draw);
        }
        iced_wgpu::layer::set_opacity(outer);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

impl<'a, Message: 'a> From<Motion<'a, Message>> for Element<'a, Message> {
    fn from(motion: Motion<'a, Message>) -> Self {
        Element::new(motion)
    }
}
