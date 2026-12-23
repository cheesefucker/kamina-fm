//! What fingers and a pen do. Widgets only know a mouse with a wheel, so everything
//! else is played to them as one, at the root of the window.
use crate::app::Message;
pub use clipboard_wayland::dnd::Pen;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::touch::{self, Finger};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector, window};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Pressed when a finger or a pen rests on something. Its release is the one of the left button.
pub const HOLD: mouse::Button = mouse::Button::Other(0xfff0);
const HOLD_AFTER: Duration = Duration::from_millis(450);
/// A finger is never quite still.
const SLOP: f32 = 12.0;
const PEN_SLOP: f32 = 6.0;
/// The part of the speed that a thrown list keeps after a second.
const KEEPS: f32 = 0.1;
const FASTEST: f32 = 7000.0;
/// The way of the last moments tells the speed.
const TRAIL: Duration = Duration::from_millis(90);

/// What the last press was made with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    Mouse,
    Finger,
    Pen,
}

/// What the compositor reports beside the usual events.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Move(Point),
    Leave,
    Drop,
    Pen(Pen),
}

/// What is played to the widgets.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Move(Point),
    Press(mouse::Button, Point),
    Release(mouse::Button, Point),
    Wheel(Point, Vector),
    Leave,
    /// Two fingers spread by this factor.
    Pinch(f32),
    /// The fingers were taken away by the compositor.
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Stage {
    #[default]
    Idle,
    /// May still become anything.
    Down,
    /// Stopped a thrown list, so it is not a tap.
    Caught,
    Scroll,
    Swipe,
    /// Moves a slider.
    Grab,
    Held,
    Pinch,
    /// Waits until all fingers are gone.
    Over,
}

#[derive(Debug, Default)]
struct Fingers {
    stage: Stage,
    points: Vec<(Finger, Point)>,
    start: Point,
    last: Point,
    since: Option<Instant>,
    trail: VecDeque<(Instant, f32)>,
    spread: f32,
    thrown: Option<(Point, f32, Instant)>,
}

impl Fingers {
    fn press(&mut self, id: Finger, at: Point, now: Instant) -> Vec<Step> {
        // The end of a finger that carried files away is never told.
        if self.points.iter().any(|(known, _)| *known == id) {
            self.points.clear();
        }
        let mut steps = Vec::new();
        if self.points.is_empty() {
            let caught = self.stop(&mut steps);
            self.stage = if caught { Stage::Caught } else { Stage::Down };
            self.since = (!caught).then_some(now);
            (self.start, self.last) = (at, at);
            self.trail.clear();
            if !caught {
                steps.push(Step::Move(at));
            }
        } else if self.points.len() == 1 && matches!(self.stage, Stage::Down | Stage::Caught | Stage::Scroll) {
            self.stage = Stage::Pinch;
            self.spread = self.points[0].1.distance(at).max(1.0);
            steps.push(Step::Leave);
        }
        self.points.push((id, at));
        steps
    }

    /// The finger landed on something that goes with it.
    fn grab(&mut self) -> Step {
        self.stage = Stage::Grab;
        Step::Press(mouse::Button::Left, self.start)
    }

    fn stop(&mut self, steps: &mut Vec<Step>) -> bool {
        let Some((at, ..)) = self.thrown.take() else { return false };
        steps.push(Step::Wheel(at, Vector::ZERO));
        true
    }

    fn moved(&mut self, id: Finger, at: Point, now: Instant) -> Vec<Step> {
        let Some(index) = self.points.iter().position(|(known, _)| *known == id) else { return Vec::new() };
        self.points[index].1 = at;
        let mut steps = Vec::new();
        if matches!(self.stage, Stage::Down | Stage::Caught) {
            let way = at - self.start;
            if way.x.hypot(way.y) <= SLOP {
                return steps;
            }
            let sideways = way.x.abs() > way.y.abs() * 1.5;
            self.stage = if sideways { Stage::Swipe } else { Stage::Scroll };
            self.trail.push_back((self.since.unwrap_or(now), self.start.y));
            steps.push(Step::Leave);
        }
        match self.stage {
            Stage::Scroll => {
                steps.push(Step::Wheel(self.start, Vector::new(0.0, at.y - self.last.y)));
                self.trail.push_back((now, at.y));
                while self.trail.len() > 2 && now.duration_since(self.trail[0].0) > TRAIL {
                    self.trail.pop_front();
                }
            }
            Stage::Swipe => steps.push(Step::Wheel(self.start, Vector::new(at.x - self.last.x, 0.0))),
            Stage::Grab | Stage::Held => steps.push(Step::Move(at)),
            Stage::Pinch if self.points.len() >= 2 => {
                let spread = self.points[0].1.distance(self.points[1].1).max(1.0);
                let factor = spread / self.spread;
                if (factor - 1.0).abs() > 0.02 {
                    self.spread = spread;
                    steps.push(Step::Pinch(factor));
                }
            }
            _ => {}
        }
        self.last = at;
        steps
    }

    fn lift(&mut self, id: Finger, now: Instant) -> Vec<Step> {
        let before = self.points.len();
        self.points.retain(|(known, _)| *known != id);
        if self.points.len() == before {
            return Vec::new();
        }
        if !self.points.is_empty() {
            if self.stage == Stage::Pinch && self.points.len() < 2 {
                self.stage = Stage::Over;
            }
            return Vec::new();
        }
        let left = mouse::Button::Left;
        let mut steps = Vec::new();
        match std::mem::take(&mut self.stage) {
            Stage::Down => steps.extend([Step::Press(left, self.start), Step::Release(left, self.start)]),
            Stage::Scroll => {
                let speed = self.speed(now);
                if speed.abs() > 120.0 {
                    self.thrown = Some((self.start, speed, now));
                } else {
                    steps.push(Step::Wheel(self.start, Vector::ZERO));
                }
            }
            Stage::Swipe => steps.push(Step::Wheel(self.start, Vector::ZERO)),
            Stage::Grab | Stage::Held => steps.push(Step::Release(left, self.last)),
            _ => {}
        }
        steps.push(Step::Leave);
        steps
    }

    fn lost(&mut self) -> Vec<Step> {
        if self.points.is_empty() {
            return Vec::new();
        }
        *self = Self::default();
        vec![Step::Leave, Step::Lost]
    }

    /// Pixels per second. A finger that rested before it left throws nothing.
    fn speed(&self, now: Instant) -> f32 {
        let (Some(first), Some(last)) = (self.trail.front(), self.trail.back()) else { return 0.0 };
        if now.duration_since(last.0) > Duration::from_millis(60) {
            return 0.0;
        }
        let time = last.0.duration_since(first.0).as_secs_f32().max(0.008);
        ((last.1 - first.1) / time).clamp(-FASTEST, FASTEST)
    }

    /// Lets time pass: a finger that rests holds, a thrown list goes on.
    fn tick(&mut self, now: Instant) -> Vec<Step> {
        if self.stage == Stage::Down && self.holds_at().is_some_and(|at| now >= at) {
            self.stage = Stage::Held;
            return vec![Step::Press(HOLD, self.start)];
        }
        let Some((at, speed, then)) = self.thrown else { return Vec::new() };
        let time = now.saturating_duration_since(then).as_secs_f32().min(0.05);
        let slower = speed * KEEPS.powf(time);
        self.thrown = (slower.abs() > 25.0).then_some((at, slower, now.max(then)));
        let way = if self.thrown.is_some() { (speed + slower) / 2.0 * time } else { 0.0 };
        vec![Step::Wheel(at, Vector::new(0.0, way))]
    }

    fn holds_at(&self) -> Option<Instant> {
        self.since.filter(|_| self.stage == Stage::Down).map(|since| since + HOLD_AFTER)
    }

    /// Where the widgets see the finger.
    fn at(&self) -> Option<Point> {
        matches!(self.stage, Stage::Down | Stage::Grab | Stage::Held).then_some(self.last)
    }
}

#[derive(Debug, Default)]
struct Nib {
    at: Option<Point>,
    /// Where and since when the tip rests.
    down: Option<(Point, Instant)>,
    still: bool,
}

impl Nib {
    fn feed(&mut self, pen: Pen, now: Instant) -> Vec<Step> {
        let left = mouse::Button::Left;
        match pen {
            Pen::Move { x, y } => {
                let at = Point::new(x, y);
                self.at = Some(at);
                if self.down.is_some_and(|(from, _)| from.distance(at) > PEN_SLOP) {
                    self.still = false;
                }
                vec![Step::Move(at)]
            }
            Pen::Down => {
                let Some(at) = self.at else { return Vec::new() };
                self.down = Some((at, now));
                self.still = true;
                vec![Step::Press(left, at)]
            }
            Pen::Up => match (self.down.take(), self.at) {
                (Some(_), Some(at)) => vec![Step::Release(left, at)],
                _ => Vec::new(),
            },
            Pen::Button { code, pressed } => {
                let button = match code {
                    0x14b => mouse::Button::Right,
                    0x14c => mouse::Button::Middle,
                    0x149 => mouse::Button::Back,
                    _ => return Vec::new(),
                };
                let Some(at) = self.at else { return Vec::new() };
                self.still = false;
                vec![if pressed { Step::Press(button, at) } else { Step::Release(button, at) }]
            }
            Pen::Leave => {
                let held = self.down.take().zip(self.at.take());
                let release = held.map(|(_, at)| Step::Release(left, at));
                release.into_iter().chain([Step::Leave]).collect()
            }
        }
    }

    fn holds_at(&self) -> Option<Instant> {
        self.down.filter(|_| self.still).map(|(_, since)| since + HOLD_AFTER)
    }

    fn tick(&mut self, now: Instant) -> Vec<Step> {
        if self.holds_at().is_none_or(|at| now < at) {
            return Vec::new();
        }
        self.still = false;
        self.at.map(|at| Step::Press(HOLD, at)).into_iter().collect()
    }
}

#[derive(Default)]
struct State {
    fingers: Fingers,
    pen: Nib,
    grab: u64,
    /// The mouse is where a finger left it, and must not light anything up there.
    away: bool,
}

impl State {
    fn cursor(&self, real: mouse::Cursor) -> mouse::Cursor {
        match self.fingers.at().or(self.pen.at) {
            Some(at) => mouse::Cursor::Available(at),
            None if self.away => mouse::Cursor::Unavailable,
            None => real,
        }
    }
}

/// The root of the window. While files are dragged over it, the compositor sends no
/// mouse events either, so their position is played here too.
pub struct Touch<'a> {
    content: Element<'a, Message>,
    inputs: &'a RefCell<Vec<Input>>,
    source: &'a Cell<Source>,
}

pub fn touch<'a>(
    content: impl Into<Element<'a, Message>>,
    inputs: &'a RefCell<Vec<Input>>,
    source: &'a Cell<Source>,
) -> Element<'a, Message> {
    Element::new(Touch { content: content.into(), inputs, source })
}

impl Widget<Message, iced::Theme, iced::Renderer> for Touch<'_> {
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
        let state: &mut State = tree.state.downcast_mut();
        // A drag that left for other windows took the finger or the pen along.
        if state.grab != crate::hit::grabs() {
            *state = State { grab: crate::hit::grabs(), away: state.away, ..State::default() };
        }
        let child = &mut tree.children[0];
        let (content, source) = (&mut self.content, self.source);
        // Every step has a shell of its own, as a captured event would hide the next ones.
        let mut pass = |event: &Event, cursor: mouse::Cursor, shell: &mut Shell<'_, Message>| {
            let mut messages = Vec::new();
            let mut own = Shell::new(&mut messages);
            content.as_widget_mut().update(child, event, layout, cursor, renderer, clipboard, &mut own, viewport);
            shell.merge(own, |message| message);
            content.as_widget().mouse_interaction(child, layout, cursor, viewport, renderer)
        };
        let mut play = |steps: Vec<Step>, by: Source, shell: &mut Shell<'_, Message>| {
            let mut seen = mouse::Interaction::None;
            for step in steps {
                let (event, at) = match step {
                    Step::Move(at) => (mouse::Event::CursorMoved { position: at }, Some(at)),
                    Step::Press(button, at) => {
                        source.set(by);
                        (mouse::Event::ButtonPressed(button), Some(at))
                    }
                    Step::Release(button, at) => (mouse::Event::ButtonReleased(button), Some(at)),
                    Step::Wheel(at, Vector { x, y }) => {
                        source.set(by);
                        (mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Pixels { x, y } }, Some(at))
                    }
                    Step::Leave => (mouse::Event::CursorLeft, None),
                    Step::Pinch(factor) => {
                        shell.publish(Message::Pinch(factor));
                        continue;
                    }
                    Step::Lost => {
                        shell.publish(Message::TouchLost);
                        continue;
                    }
                };
                let cursor = at.map_or(mouse::Cursor::Unavailable, mouse::Cursor::Available);
                seen = pass(&Event::Mouse(event), cursor, shell);
            }
            seen
        };
        let clock = Instant::now();
        match event {
            Event::Touch(event) => {
                state.away = true;
                let steps = match *event {
                    touch::Event::FingerPressed { id, position } => state.fingers.press(id, position, clock),
                    touch::Event::FingerMoved { id, position } => state.fingers.moved(id, position, clock),
                    touch::Event::FingerLifted { id, .. } => state.fingers.lift(id, clock),
                    touch::Event::FingerLost { .. } => state.fingers.lost(),
                };
                let seen = play(steps, Source::Finger, shell);
                let landed = matches!(event, touch::Event::FingerPressed { .. }) && state.fingers.stage == Stage::Down;
                if landed && seen == mouse::Interaction::Grab {
                    let step = state.fingers.grab();
                    play(vec![step], Source::Finger, shell);
                }
                if let Some(at) = state.fingers.holds_at() {
                    shell.request_redraw_at(at);
                } else {
                    shell.request_redraw();
                }
                shell.capture_event();
                return;
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                for input in self.inputs.take() {
                    match input {
                        Input::Move(at) => {
                            state.away = false;
                            play(vec![Step::Move(at)], Source::Mouse, shell);
                        }
                        Input::Leave => {
                            play(vec![Step::Leave], Source::Mouse, shell);
                        }
                        Input::Drop => shell.publish(Message::Dropped),
                        Input::Pen(pen) => {
                            state.away = true;
                            let steps = state.pen.feed(pen, clock);
                            play(steps, Source::Pen, shell);
                        }
                    }
                }
                let steps = state.fingers.tick(*now);
                play(steps, Source::Finger, shell);
                let steps = state.pen.tick(*now);
                play(steps, Source::Pen, shell);
                if state.fingers.thrown.is_some() {
                    shell.request_redraw();
                }
                for at in [state.fingers.holds_at(), state.pen.holds_at()].into_iter().flatten() {
                    shell.request_redraw_at(at);
                }
            }
            // Compositors move the mouse along with a pen, but do not press it.
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pen.at.is_none() => state.away = false,
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }) => {
                self.source.set(Source::Mouse);
                state.fingers.thrown = None;
            }
            _ => {}
        }
        let cursor = state.cursor(cursor);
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
        let cursor = tree.state.downcast_ref::<State>().cursor(cursor);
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
        let cursor = tree.state.downcast_ref::<State>().cursor(cursor);
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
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

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: mouse::Button = mouse::Button::Left;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_tap_is_a_click() {
        let (mut fingers, now, at) = (Fingers::default(), Instant::now(), Point::new(50.0, 50.0));
        assert_eq!(fingers.press(Finger(0), at, now), [Step::Move(at)]);
        assert!(fingers.moved(Finger(0), Point::new(55.0, 45.0), now + ms(20)).is_empty(), "a finger trembles");
        assert!(fingers.tick(now + ms(100)).is_empty());
        let steps = fingers.lift(Finger(0), now + ms(120));
        assert_eq!(steps, [Step::Press(LEFT, at), Step::Release(LEFT, at), Step::Leave]);
        assert!(fingers.tick(now + ms(900)).is_empty() && fingers.at().is_none());
    }

    #[test]
    fn a_resting_finger_holds_and_carries() {
        let (mut fingers, now, at) = (Fingers::default(), Instant::now(), Point::new(50.0, 50.0));
        fingers.press(Finger(0), at, now);
        assert_eq!(fingers.tick(now + ms(460)), [Step::Press(HOLD, at)]);
        assert!(fingers.tick(now + ms(960)).is_empty(), "only once");
        let to = Point::new(50.0, 200.0);
        assert_eq!(fingers.moved(Finger(0), to, now + ms(980)), [Step::Move(to)]);
        assert_eq!(fingers.lift(Finger(0), now + ms(990)), [Step::Release(LEFT, to), Step::Leave]);
    }

    #[test]
    fn a_thrown_list_goes_on_and_is_caught() {
        let (mut fingers, now) = (Fingers::default(), Instant::now());
        let at = |y| Point::new(50.0, y);
        fingers.press(Finger(0), at(500.0), now);
        let mut way = 0.0;
        for n in 1..=6 {
            // The sideways part of a scroll is dropped.
            for step in fingers.moved(Finger(0), Point::new(50.0 + n as f32, 500.0 - 20.0 * n as f32), now + ms(10 * n)) {
                if let Step::Wheel(_, by) = step {
                    assert_eq!(by.x, 0.0);
                    way += by.y;
                }
            }
        }
        assert_eq!(way, -120.0, "the list goes exactly with the finger");
        fingers.lift(Finger(0), now + ms(62));
        let (mut time, mut far) = (now + ms(62), 0.0);
        for _ in 0..10 {
            time += ms(16);
            for step in fingers.tick(time) {
                let Step::Wheel(_, by) = step else { panic!("{step:?}") };
                far += by.y;
            }
        }
        assert!(far < -150.0, "{far}");
        fingers.press(Finger(1), at(300.0), time);
        assert!(fingers.thrown.is_none());
        assert_eq!(fingers.lift(Finger(1), time + ms(50)), [Step::Leave], "catching is not a tap");

        fingers.press(Finger(0), at(500.0), time);
        fingers.moved(Finger(0), at(400.0), time + ms(30));
        fingers.lift(Finger(0), time + ms(400));
        assert!(fingers.thrown.is_none(), "a finger that rested throws nothing");
        // It comes to rest by itself.
        fingers.thrown = Some((at(0.0), FASTEST, time));
        for _ in 0..400 {
            time += ms(16);
            fingers.tick(time);
        }
        assert!(fingers.thrown.is_none());
    }

    #[test]
    fn swipes_and_pinches() {
        let (mut fingers, now) = (Fingers::default(), Instant::now());
        let start = Point::new(100.0, 100.0);
        fingers.press(Finger(0), start, now);
        let steps = fingers.moved(Finger(0), Point::new(140.0, 105.0), now + ms(10));
        assert_eq!(steps, [Step::Leave, Step::Wheel(start, Vector::new(40.0, 0.0))]);
        assert_eq!(fingers.lift(Finger(0), now + ms(20)), [Step::Wheel(start, Vector::ZERO), Step::Leave]);

        fingers.press(Finger(0), start, now);
        assert_eq!(fingers.press(Finger(1), Point::new(200.0, 100.0), now), [Step::Leave]);
        assert_eq!(fingers.moved(Finger(1), Point::new(250.0, 100.0), now), [Step::Pinch(1.5)]);
        assert!(fingers.lift(Finger(1), now).is_empty());
        assert!(fingers.moved(Finger(0), Point::new(300.0, 300.0), now).is_empty());
        assert_eq!(fingers.lift(Finger(0), now), [Step::Leave], "no tap after a pinch");

        fingers.press(Finger(0), start, now);
        assert_eq!(fingers.lost(), [Step::Leave, Step::Lost]);
        fingers.press(Finger(0), start, now);
        // The end of the finger got lost on the way.
        assert_eq!(fingers.press(Finger(0), start, now), [Step::Move(start)]);
    }

    #[test]
    fn a_pen_is_a_mouse_that_holds() {
        let (mut pen, now, at) = (Nib::default(), Instant::now(), Point::new(9.0, 9.0));
        assert!(pen.feed(Pen::Down, now).is_empty(), "nobody knows where");
        assert_eq!(pen.feed(Pen::Move { x: 9.0, y: 9.0 }, now), [Step::Move(at)]);
        assert_eq!(pen.feed(Pen::Down, now), [Step::Press(LEFT, at)]);
        assert_eq!(pen.tick(now + ms(500)), [Step::Press(HOLD, at)]);
        assert!(pen.tick(now + ms(600)).is_empty());
        assert_eq!(pen.feed(Pen::Up, now), [Step::Release(LEFT, at)]);
        pen.feed(Pen::Down, now);
        pen.feed(Pen::Move { x: 40.0, y: 9.0 }, now);
        assert!(pen.tick(now + ms(500)).is_empty(), "a line is not a hold");
        assert_eq!(pen.feed(Pen::Leave, now), [Step::Release(LEFT, Point::new(40.0, 9.0)), Step::Leave]);
        pen.feed(Pen::Move { x: 9.0, y: 9.0 }, now);
        let press = pen.feed(Pen::Button { code: 0x14b, pressed: true }, now);
        assert_eq!(press, [Step::Press(mouse::Button::Right, at)]);
    }
}
