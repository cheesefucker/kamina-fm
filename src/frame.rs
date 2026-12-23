use iced::advanced::widget::Tree;
use crate::grain::{self, TILE};
use iced::advanced::image::{FilterMethod, Image, Renderer as _};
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
    grain: Option<Grain>,
}

#[derive(Clone, Copy)]
struct Grain {
    dots: Color,
    noise: Color,
    opacity: f32,
}

impl Grain {
    /// Covers an area with the texture of the files, or with the noise for a plate.
    /// The squares are counted from the corner of the whole, so they stay where they are.
    fn draw(self, renderer: &mut iced::Renderer, plate: Option<Color>, whole: Rectangle, area: Rectangle) {
        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }
        let side = TILE as f32;
        let squares = |from: f32, length: f32| (from / side).max(0.0) as u32..((from + length) / side).ceil() as u32;
        renderer.with_layer(area, |renderer| {
            for row in squares(area.y - whole.y, area.height) {
                for column in squares(area.x - whole.x, area.width) {
                    let bounds = Rectangle {
                        x: whole.x + column as f32 * side,
                        y: whole.y + row as f32 * side,
                        width: side,
                        height: side,
                    };
                    let handle = match plate {
                        Some(color) => grain::rough(color),
                        None => grain::tile(self.dots, self.noise, column, row),
                    };
                    let image = Image::new(handle).filter_method(FilterMethod::Nearest).opacity(self.opacity);
                    renderer.draw_image(image, bounds, area);
                }
            }
        });
    }
}

/// The frame of the window, with a panel for the files in it.
pub fn frame(inset: Padding, radius: f32, inside: Color, outside: Color) -> Frame {
    Frame { size: Size::new(Length::Fill, Length::Fill), inset, radius, inside, outside, line: Color::TRANSPARENT, grain: None }
}

impl Frame {
    /// Draws a thin line around the hole.
    pub fn line(self, line: Color) -> Self {
        Self { line, ..self }
    }

    /// Puts a texture in the hole, and noise around it.
    pub fn grain(self, dots: Color, noise: Color, opacity: f32) -> Self {
        Self { grain: Some(Grain { dots, noise, opacity }), ..self }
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
        grain: None,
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
        });
        if let Some(grain) = self.grain {
            let hole = line.bounds;
            let (right, bottom) = (hole.x + hole.width, hole.y + hole.height);
            let part = |x: f32, y: f32, width: f32, height: f32| Rectangle { x, y, width, height };
            grain.draw(renderer, None, bounds, hole);
            for area in [
                part(bounds.x, bounds.y, bounds.width, hole.y - bounds.y),
                part(bounds.x, bottom, bounds.width, bounds.y + bounds.height - bottom),
                part(bounds.x, hole.y, hole.x - bounds.x, hole.height),
                part(right, hole.y, bounds.x + bounds.width - right, hole.height),
            ] {
                grain.draw(renderer, Some(self.outside), bounds, area);
            }
        }
        if self.line.a > 0.0 {
            renderer.with_layer(bounds, |renderer| renderer.fill_quad(line, Color::TRANSPARENT));
        }
    }
}

/// Only the noise that is around the hole, for other things that look like a part of the frame.
pub struct Noise {
    plate: Color,
    opacity: f32,
}

pub fn noise(plate: Color, opacity: f32) -> Noise {
    Noise { plate, opacity }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Noise {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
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
        let grain = Grain { dots: self.plate, noise: self.plate, opacity: self.opacity };
        grain.draw(renderer, Some(self.plate), layout.bounds(), layout.bounds());
    }
}

impl<'a, Message: 'a> From<Noise> for Element<'a, Message> {
    fn from(noise: Noise) -> Self {
        Element::new(noise)
    }
}

impl<'a, Message: 'a> From<Frame> for Element<'a, Message> {
    fn from(frame: Frame) -> Self {
        Element::new(frame)
    }
}
