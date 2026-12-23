use iced::advanced::widget::Tree;
use iced::advanced::{Layout, Renderer as _, Widget, layout, mouse, renderer};
use iced::{Border, Color, Element, Length, Padding, Rectangle, Size};

/// Fills its bounds around a rounded hole. One shape draws both colors,
/// so there are no seams between them when they are transparent.
pub struct Frame {
    size: Size<Length>,
    inset: Padding,
    radius: f32,
    inside: Color,
    outside: Color,
    line: Color,
}

/// The frame of the window, with a panel for the files in it.
pub fn frame(inset: Padding, radius: f32, inside: Color, outside: Color) -> Frame {
    Frame { size: Size::new(Length::Fill, Length::Fill), inset, radius, inside, outside, line: Color::TRANSPARENT }
}

impl Frame {
    /// Draws a thin line around the hole.
    pub fn line(self, line: Color) -> Self {
        Self { line, ..self }
    }
}

/// Rounds the inner corner where something grows out of the frame, at its bottom right.
pub fn fillet(radius: f32, color: Color) -> Frame {
    Frame {
        size: Size::new(Length::Fixed(radius), Length::Fixed(radius)),
        inset: Padding { top: -radius, left: -radius, right: 0.0, bottom: 0.0 },
        radius,
        inside: Color::TRANSPARENT,
        outside: color,
        line: Color::TRANSPARENT,
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Frame {
    fn size(&self) -> Size<Length> {
        self.size
    }

    fn layout(&mut self, _: &mut Tree, _: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, self.size.width, self.size.height)
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut iced::Renderer,
        _: &iced::Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let inset = self.inset;
        // The border is wide enough for its own round corners to stay out of sight.
        let width = (inset.left.max(inset.right) + self.radius).hypot(inset.top.max(inset.bottom) + self.radius);
        let quad = renderer::Quad {
            bounds: Rectangle {
                x: bounds.x + inset.left - width,
                y: bounds.y + inset.top - width,
                width: (bounds.width - inset.left - inset.right).max(0.0) + 2.0 * width,
                height: (bounds.height - inset.top - inset.bottom).max(0.0) + 2.0 * width,
            },
            border: Border { color: self.outside, width, radius: (width + self.radius).into() },
            ..Default::default()
        };
        let line = renderer::Quad {
            bounds: Rectangle {
                x: bounds.x + inset.left,
                y: bounds.y + inset.top,
                width: (bounds.width - inset.left - inset.right).max(0.0),
                height: (bounds.height - inset.top - inset.bottom).max(0.0),
            },
            border: Border { color: self.line, width: 1.0, radius: self.radius.into() },
            ..Default::default()
        };
        renderer.with_layer(bounds, |renderer| {
            renderer.fill_quad(quad, self.inside);
            if self.line.a > 0.0 {
                renderer.fill_quad(line, Color::TRANSPARENT);
            }
        });
    }
}

impl<'a, Message: 'a> From<Frame> for Element<'a, Message> {
    fn from(frame: Frame) -> Self {
        Element::new(frame)
    }
}
