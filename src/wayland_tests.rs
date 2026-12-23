//! A tiny compositor in the test, to see what the Wayland part makes of a pen and a finger.
use clipboard_wayland::dnd::{self, Event, Pen};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use wayland_protocols::wp::tablet::zv2::server::{
    zwp_tablet_manager_v2::{self, ZwpTabletManagerV2},
    zwp_tablet_pad_group_v2::ZwpTabletPadGroupV2,
    zwp_tablet_pad_v2::ZwpTabletPadV2,
    zwp_tablet_seat_v2::ZwpTabletSeatV2,
    zwp_tablet_tool_v2::{ButtonState, ZwpTabletToolV2},
    zwp_tablet_v2::ZwpTabletV2,
};
use wayland_server::protocol::{
    wl_compositor::{self, WlCompositor},
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{self, WlDataDeviceManager},
    wl_data_source::WlDataSource,
    wl_pointer::WlPointer,
    wl_seat::{self, WlSeat},
    wl_surface::WlSurface,
    wl_touch::WlTouch,
};
use wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New, Resource, backend::ClientData,
};

#[derive(Default)]
struct Server {
    surface: Option<WlSurface>,
    touch: Option<WlTouch>,
    pen: Option<(ZwpTabletV2, ZwpTabletToolV2)>,
    /// Serials of the drags that were asked for.
    drags: Vec<u32>,
}

struct Nobody;
impl ClientData for Nobody {}

macro_rules! global {
    ($($interface:ty),*) => {$(
        impl GlobalDispatch<$interface, ()> for Server {
            fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, new: New<$interface>, _: &(), init: &mut DataInit<'_, Self>) {
                let _ = init.init(new, ());
            }
        }
    )*};
}

macro_rules! silent {
    ($($interface:ty),*) => {$(
        impl Dispatch<$interface, ()> for Server {
            fn request(_: &mut Self, _: &Client, _: &$interface, _: <$interface as Resource>::Request, _: &(), _: &DisplayHandle, _: &mut DataInit<'_, Self>) {}
        }
    )*};
}

global!(WlCompositor, WlDataDeviceManager, ZwpTabletManagerV2);
silent!(WlSurface, WlDataSource, WlPointer, WlTouch, ZwpTabletSeatV2, ZwpTabletV2, ZwpTabletToolV2, ZwpTabletPadV2, ZwpTabletPadGroupV2);

impl GlobalDispatch<WlSeat, ()> for Server {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, new: New<WlSeat>, _: &(), init: &mut DataInit<'_, Self>) {
        init.init(new, ()).capabilities(wl_seat::Capability::Touch | wl_seat::Capability::Pointer);
    }
}

impl Dispatch<WlSeat, ()> for Server {
    fn request(state: &mut Self, _: &Client, _: &WlSeat, request: wl_seat::Request, _: &(), _: &DisplayHandle, init: &mut DataInit<'_, Self>) {
        match request {
            wl_seat::Request::GetTouch { id } => state.touch = Some(init.init(id, ())),
            wl_seat::Request::GetPointer { id } => {
                init.init(id, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlCompositor, ()> for Server {
    fn request(state: &mut Self, _: &Client, _: &WlCompositor, request: wl_compositor::Request, _: &(), _: &DisplayHandle, init: &mut DataInit<'_, Self>) {
        if let wl_compositor::Request::CreateSurface { id } = request {
            state.surface = Some(init.init(id, ()));
        }
    }
}

impl Dispatch<WlDataDeviceManager, ()> for Server {
    fn request(_: &mut Self, _: &Client, _: &WlDataDeviceManager, request: wl_data_device_manager::Request, _: &(), _: &DisplayHandle, init: &mut DataInit<'_, Self>) {
        match request {
            wl_data_device_manager::Request::CreateDataSource { id } => {
                init.init(id, ());
            }
            wl_data_device_manager::Request::GetDataDevice { id, .. } => {
                init.init(id, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Server {
    fn request(state: &mut Self, _: &Client, _: &WlDataDevice, request: wl_data_device::Request, _: &(), _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        if let wl_data_device::Request::StartDrag { serial, .. } = request {
            state.drags.push(serial);
        }
    }
}

impl Dispatch<ZwpTabletManagerV2, ()> for Server {
    fn request(state: &mut Self, client: &Client, _: &ZwpTabletManagerV2, request: zwp_tablet_manager_v2::Request, _: &(), display: &DisplayHandle, init: &mut DataInit<'_, Self>) {
        let zwp_tablet_manager_v2::Request::GetTabletSeat { tablet_seat, .. } = request else { return };
        let seat = init.init(tablet_seat, ());
        let version = seat.version();
        let tablet = client.create_resource::<ZwpTabletV2, _, Self>(display, version, ()).unwrap();
        seat.tablet_added(&tablet);
        tablet.done();
        // A drawing pad with buttons comes along and must not disturb.
        let pad = client.create_resource::<ZwpTabletPadV2, _, Self>(display, version, ()).unwrap();
        seat.pad_added(&pad);
        let group = client.create_resource::<ZwpTabletPadGroupV2, _, Self>(display, version, ()).unwrap();
        pad.group(&group);
        let tool = client.create_resource::<ZwpTabletToolV2, _, Self>(display, version, ()).unwrap();
        seat.tool_added(&tool);
        tool.done();
        state.pen = Some((tablet, tool));
    }
}

/// Runs the server until `ready`, or for a moment if it never is.
fn serve(display: &mut Display<Server>, server: &mut Server, ready: impl Fn(&Server) -> bool) -> bool {
    for _ in 0..400 {
        display.dispatch_clients(server).unwrap();
        display.flush_clients().unwrap();
        if ready(server) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn a_pen_reaches_the_window() {
    let mut display = Display::<Server>::new().unwrap();
    let handle = display.handle();
    handle.create_global::<Server, WlCompositor, _>(4, ());
    handle.create_global::<Server, WlSeat, _>(5, ());
    handle.create_global::<Server, WlDataDeviceManager, _>(3, ());
    handle.create_global::<Server, ZwpTabletManagerV2, _>(1, ());
    let (ours, theirs) = UnixStream::pair().unwrap();
    display.handle().insert_client(ours, Arc::new(Nobody)).unwrap();
    let mut server = Server::default();

    let (say, news) = mpsc::channel();
    dnd::listen(move |event| {
        let _ = say.send(event);
    });
    let (ready, started) = mpsc::channel();
    let (stop, stopped) = mpsc::channel::<()>();
    let client = std::thread::spawn(move || {
        use wayland_client::{Connection, Proxy, delegate_noop, globals::registry_queue_init, protocol};
        struct Window;
        delegate_noop!(Window: protocol::wl_compositor::WlCompositor);
        delegate_noop!(Window: ignore protocol::wl_surface::WlSurface);
        impl wayland_client::Dispatch<protocol::wl_registry::WlRegistry, wayland_client::globals::GlobalListContents> for Window {
            fn event(
                _: &mut Self,
                _: &protocol::wl_registry::WlRegistry,
                _: protocol::wl_registry::Event,
                _: &wayland_client::globals::GlobalListContents,
                _: &Connection,
                _: &wayland_client::QueueHandle<Self>,
            ) {
            }
        }
        let connection = Connection::from_socket(theirs).unwrap();
        let (globals, queue) = registry_queue_init::<Window>(&connection).unwrap();
        let compositor: protocol::wl_compositor::WlCompositor = globals.bind(&queue.handle(), 1..=4, ()).unwrap();
        let surface = compositor.create_surface(&queue.handle(), ());
        // Safe: the connection lives longer than the clipboard.
        let clipboard = unsafe { clipboard_wayland::Clipboard::connect(connection.backend().display_ptr().cast()) };
        dnd::set_window(surface.id().as_ptr() as usize);
        connection.flush().unwrap();
        ready.send(()).unwrap();
        let _ = stopped.recv();
        drop(clipboard);
    });
    let mut up = false;
    for _ in 0..200 {
        serve(&mut display, &mut server, |_| true);
        if started.recv_timeout(Duration::from_millis(10)).is_ok() {
            up = true;
            break;
        }
    }
    assert!(up, "the client did not start");
    assert!(serve(&mut display, &mut server, |s| s.pen.is_some() && s.surface.is_some() && s.touch.is_some()));

    let surface = server.surface.clone().unwrap();
    let (tablet, tool) = server.pen.clone().unwrap();
    let next = || news.recv_timeout(Duration::from_secs(3)).unwrap();
    let send = |display: &mut Display<Server>| display.flush_clients().unwrap();

    tool.proximity_in(1, &tablet, &surface);
    tool.motion(40.0, 50.0);
    tool.frame(0);
    send(&mut display);
    assert_eq!(next(), Event::Pen(Pen::Move { x: 40.0, y: 50.0 }));

    // The tip may be reported before the place where it touched.
    tool.down(77);
    tool.motion(41.0, 52.0);
    tool.frame(1);
    send(&mut display);
    assert_eq!(next(), Event::Pen(Pen::Move { x: 41.0, y: 52.0 }));
    assert_eq!(next(), Event::Pen(Pen::Down));
    assert!(dnd::start("file:///a\r\n".into(), "/a".into(), None), "a pen can drag files out");
    assert!(serve(&mut display, &mut server, |s| s.drags == [77]));

    tool.up();
    tool.button(2, 0x14b, ButtonState::Pressed);
    tool.frame(2);
    tool.button(3, 0x14b, ButtonState::Released);
    tool.proximity_out();
    tool.frame(3);
    send(&mut display);
    assert_eq!(next(), Event::Pen(Pen::Up));
    assert_eq!(next(), Event::Pen(Pen::Button { code: 0x14b, pressed: true }));
    assert_eq!(next(), Event::Pen(Pen::Button { code: 0x14b, pressed: false }));
    assert_eq!(next(), Event::Pen(Pen::Leave));
    assert!(!dnd::start("file:///a\r\n".into(), "/a".into(), None), "nothing is held");

    let touch = server.touch.clone().unwrap();
    touch.down(91, 0, &surface, 0, 5.0, 5.0);
    touch.frame();
    send(&mut display);
    std::thread::sleep(Duration::from_millis(100));
    assert!(dnd::start("file:///a\r\n".into(), "/a".into(), None), "a finger can drag files out");
    assert!(serve(&mut display, &mut server, |s| s.drags == [77, 91]));

    drop(stop);
    for _ in 0..200 {
        serve(&mut display, &mut server, |_| true);
        if client.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    client.join().unwrap();
}
