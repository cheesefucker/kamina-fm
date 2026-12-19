//! Drag and drop between windows, on top of the Wayland part in `vendor/clipboard_wayland`.

use crate::app::Message;
use crate::icons::Icon;
use crate::places::to_uri;
pub use clipboard_wayland::dnd::{Action, Event, answer, finish};
use clipboard_wayland::dnd::{self as wayland};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::futures::{SinkExt, Stream};
use iced::advanced::svg;
use iced::widget::image;
use iced::{Element, Length, Point, Rectangle, Size, Task, Vector, window};
use resvg::tiny_skia::{IntSize, Pixmap, PixmapPaint, Transform};
use std::cell::RefCell;
use std::path::PathBuf;

const ICON: u32 = 56;

pub fn events() -> impl Stream<Item = Message> {
    iced::stream::channel(32, async |mut output: iced::futures::channel::mpsc::Sender<Message>| {
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        wayland::listen(move |event| {
            let _ = send.send(event);
        });
        while let Some(event) = receive.recv().await {
            if output.send(Message::Dnd(event)).await.is_err() {
                break;
            }
        }
    })
}

/// Tells the Wayland part which surface belongs to the window.
pub fn attach(id: window::Id) -> Task<Message> {
    use iced::window::raw_window_handle::RawWindowHandle;
    window::run(id, |window| {
        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Wayland(handle) = handle.as_raw()
        {
            wayland::set_window(handle.surface.as_ptr() as usize);
        }
    })
    .map(|()| Message::Nothing)
}

/// Hands a drag over to the compositor. False if that is not possible, as on X11.
pub fn start(paths: &[PathBuf], icon: &Icon) -> bool {
    let uris = paths.iter().map(|p| to_uri(p) + "\r\n").collect();
    let text: Vec<_> = paths.iter().map(|p| p.display().to_string()).collect();
    let picture = picture(icon, paths.len()).map(|picture| {
        let pixels = picture.pixels().iter().flat_map(|p| [p.blue(), p.green(), p.red(), p.alpha()]).collect();
        wayland::Icon { width: picture.width(), height: picture.height(), pixels }
    });
    let started = wayland::start(uris, text.join("\n"), picture);
    if started {
        crate::hit::release();
    }
    started
}

/// The icon of the first file, with more of them behind it for several files.
fn picture(icon: &Icon, count: usize) -> Option<Pixmap> {
    let single = match icon {
        Icon::Svg(handle) => {
            let data = match handle.data() {
                svg::Data::Path(path) => std::fs::read(path).ok()?,
                svg::Data::Bytes(bytes) => bytes.to_vec(),
            };
            let tree = resvg::usvg::Tree::from_data(&data, &Default::default()).ok()?;
            let scale = ICON as f32 / tree.size().width().max(tree.size().height());
            let mut out = Pixmap::new(ICON, ICON)?;
            resvg::render(&tree, Transform::from_scale(scale, scale), &mut out.as_mut());
            out
        }
        Icon::Image(handle) => {
            let pixels = match handle {
                image::Handle::Rgba { width, height, pixels, .. } => {
                    ::image::RgbaImage::from_raw(*width, *height, pixels.to_vec())?
                }
                image::Handle::Path(_, path) => ::image::open(path).ok()?.into_rgba8(),
                image::Handle::Bytes(_, bytes) => ::image::load_from_memory(bytes).ok()?.into_rgba8(),
            };
            let small = ::image::DynamicImage::from(pixels).thumbnail(ICON, ICON).into_rgba8();
            let size = IntSize::from_wh(small.width(), small.height())?;
            let mut data = small.into_raw();
            for pixel in data.chunks_exact_mut(4) {
                let alpha = u16::from(pixel[3]);
                for part in &mut pixel[..3] {
                    *part = (u16::from(*part) * alpha / 255) as u8;
                }
            }
            Pixmap::from_vec(data, size)?
        }
    };
    let copies = count.clamp(1, 3) as u32;
    let extra = (copies - 1) * 7;
    let mut out = Pixmap::new(single.width() + extra, single.height() + extra)?;
    for copy in (0..copies).rev() {
        let at = (copy * 7) as i32;
        let paint = PixmapPaint { opacity: 0.9 - 0.25 * copy as f32, ..Default::default() };
        out.draw_pixmap(at, at, single.as_ref(), &paint, Transform::identity(), None);
    }
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Move(Point),
    Leave,
    Drop,
}

/// While files are dragged over the window, the compositor sends no mouse events.
/// This plays the position of the drag to the widgets as if the mouse moved there.
pub struct Cursor<'a> {
    content: Element<'a, Message>,
    inputs: &'a RefCell<Vec<Input>>,
}

pub fn cursor<'a>(content: impl Into<Element<'a, Message>>, inputs: &'a RefCell<Vec<Input>>) -> Element<'a, Message> {
    Element::new(Cursor { content: content.into(), inputs })
}

impl Widget<Message, iced::Theme, iced::Renderer> for Cursor<'_> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let mut pass = |event: &iced::Event, cursor, shell: &mut Shell<'_, Message>| {
            self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        };
        if let iced::Event::Window(window::Event::RedrawRequested(_)) = event {
            for input in self.inputs.take() {
                match input {
                    Input::Move(position) => {
                        let event = iced::Event::Mouse(mouse::Event::CursorMoved { position });
                        pass(&event, mouse::Cursor::Available(position), shell);
                    }
                    Input::Leave => {
                        pass(&iced::Event::Mouse(mouse::Event::CursorLeft), mouse::Cursor::Unavailable, shell);
                    }
                    Input::Drop => shell.publish(Message::Dropped),
                }
            }
        }
        pass(event, cursor, shell);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures() {
        let icon = Icon::Svg(crate::icons::symbol("folder", true));
        assert_eq!(picture(&icon, 1).unwrap().width(), ICON);
        let many = picture(&icon, 9).unwrap();
        assert_eq!(many.width(), ICON + 14);
        assert!(many.pixels().iter().any(|p| p.alpha() > 0));
        let photo = Icon::Image(image::Handle::from_rgba(200, 100, vec![255; 200 * 100 * 4]));
        let photo = picture(&photo, 1).unwrap();
        assert_eq!((photo.width(), photo.height()), (ICON, ICON / 2));
    }
}
