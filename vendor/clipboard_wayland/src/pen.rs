//! Pens and other tools of graphics tablets, which winit does not know. Compositors such as
//! Hyprland do not turn the tip of a pen into a mouse button, so without this it does nothing.

use crate::dnd::{Event, State, emit};
use std::sync::Mutex;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::wp::tablet::zv2::client::{
    zwp_tablet_manager_v2::ZwpTabletManagerV2,
    zwp_tablet_pad_group_v2::{self, ZwpTabletPadGroupV2},
    zwp_tablet_pad_ring_v2::ZwpTabletPadRingV2,
    zwp_tablet_pad_strip_v2::ZwpTabletPadStripV2,
    zwp_tablet_pad_v2::{self, ZwpTabletPadV2},
    zwp_tablet_seat_v2::{self, ZwpTabletSeatV2},
    zwp_tablet_tool_v2::{self, ZwpTabletToolV2},
    zwp_tablet_v2::{self, ZwpTabletV2},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pen {
    /// The pen is over the window, touching it or not.
    Move { x: f32, y: f32 },
    Down,
    Up,
    /// A button on the pen, by its code in `linux/input-event-codes.h`.
    Button { code: u32, pressed: bool },
    /// The pen went away from the window.
    Leave,
}

/// What happened since the last frame. A tool reports in any order, and a frame ends it.
#[derive(Default)]
struct Pending {
    over: bool,
    left: bool,
    at: Option<(f32, f32)>,
    tip: Option<Option<u32>>,
    buttons: Vec<(u32, bool)>,
}

#[derive(Default)]
pub struct Tool(Mutex<Pending>);

/// Starts listening to the tools of a seat, if the compositor knows tablets.
pub(crate) fn listen(globals: &GlobalList, seat: &WlSeat, queue: &QueueHandle<State>) {
    if let Ok(manager) = globals.bind::<ZwpTabletManagerV2, _, _>(queue, 1..=1, ()) {
        manager.get_tablet_seat(seat, queue, ());
    }
}

impl Dispatch<ZwpTabletSeatV2, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwpTabletSeatV2,
        _: zwp_tablet_seat_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(State, ZwpTabletSeatV2, [
        zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => (ZwpTabletV2, ()),
        zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => (ZwpTabletToolV2, Tool::default()),
        zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => (ZwpTabletPadV2, ()),
    ]);
}

impl Dispatch<ZwpTabletToolV2, Tool> for State {
    fn event(
        state: &mut Self,
        tool: &ZwpTabletToolV2,
        event: zwp_tablet_tool_v2::Event,
        data: &Tool,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_tablet_tool_v2::{ButtonState, Event as Tablet};
        let mut pending = data.0.lock().unwrap();
        match event {
            Tablet::ProximityIn { surface, .. } => {
                pending.over = state.is_window(&surface);
                pending.left = false;
            }
            Tablet::ProximityOut => pending.left = true,
            Tablet::Motion { x, y } => pending.at = Some((x as f32, y as f32)),
            Tablet::Down { serial } => pending.tip = Some(Some(serial)),
            Tablet::Up => pending.tip = Some(None),
            Tablet::Button { button, state: WEnum::Value(pressed), .. } => {
                pending.buttons.push((button, pressed == ButtonState::Pressed));
            }
            Tablet::Frame { .. } => {
                let news = std::mem::take(&mut *pending);
                pending.over = news.over && !news.left;
                drop(pending);
                if news.over {
                    report(state, news);
                }
            }
            Tablet::Removed => {
                let over = std::mem::take(&mut *pending).over;
                drop(pending);
                tool.destroy();
                if over {
                    emit(Event::Pen(Pen::Leave));
                }
            }
            _ => {}
        }
    }
}

fn report(state: &State, news: Pending) {
    if let Some((x, y)) = news.at {
        emit(Event::Pen(Pen::Move { x, y }));
    }
    if let Some(serial) = news.tip {
        state.set_press(serial);
        emit(Event::Pen(if serial.is_some() { Pen::Down } else { Pen::Up }));
    }
    for (code, pressed) in news.buttons {
        emit(Event::Pen(Pen::Button { code, pressed }));
    }
    if news.left {
        emit(Event::Pen(Pen::Leave));
    }
}

impl Dispatch<ZwpTabletV2, ()> for State {
    fn event(
        _: &mut Self,
        tablet: &ZwpTabletV2,
        event: zwp_tablet_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_tablet_v2::Event::Removed = event {
            tablet.destroy();
        }
    }
}

// The buttons beside a drawing area are of no use here, but their objects have to be taken.
impl Dispatch<ZwpTabletPadV2, ()> for State {
    fn event(
        _: &mut Self,
        pad: &ZwpTabletPadV2,
        event: zwp_tablet_pad_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_tablet_pad_v2::Event::Removed = event {
            pad.destroy();
        }
    }

    event_created_child!(State, ZwpTabletPadV2, [
        zwp_tablet_pad_v2::EVT_GROUP_OPCODE => (ZwpTabletPadGroupV2, ()),
    ]);
}

impl Dispatch<ZwpTabletPadGroupV2, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwpTabletPadGroupV2,
        _: zwp_tablet_pad_group_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(State, ZwpTabletPadGroupV2, [
        zwp_tablet_pad_group_v2::EVT_RING_OPCODE => (ZwpTabletPadRingV2, ()),
        zwp_tablet_pad_group_v2::EVT_STRIP_OPCODE => (ZwpTabletPadStripV2, ()),
    ]);
}

delegate_noop!(State: ZwpTabletManagerV2);
delegate_noop!(State: ignore ZwpTabletPadRingV2);
delegate_noop!(State: ignore ZwpTabletPadStripV2);
