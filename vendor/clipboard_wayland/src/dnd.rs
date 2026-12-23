//! Drag and drop of files, on the connection the window already uses.

pub use crate::pen::Pen;

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_compositor::WlCompositor,
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{DndAction, WlDataDeviceManager},
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
    wl_pointer::{self, WlPointer},
    wl_registry::{self, WlRegistry},
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
    wl_touch::{self, WlTouch},
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};

const URIS: &str = "text/uri-list";
const TEXTS: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];
const PATIENCE: Duration = Duration::from_secs(2);
const LIMIT: usize = 32 << 20;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Files are dragged over the window. Says whether they may be moved, not only copied.
    Enter { x: f32, y: f32, movable: bool },
    /// The `text/uri-list` of the drag.
    Files(String),
    Motion { x: f32, y: f32 },
    Leave,
    Drop,
    /// A drag that was started with [`start`] is over.
    Ended,
    Pen(Pen),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Copy,
    Move,
}

/// Premultiplied ARGB pixels in native byte order.
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

type Listener = Arc<dyn Fn(Event) + Send + Sync>;

static LINK: Mutex<Option<Arc<Link>>> = Mutex::new(None);
static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

struct Link {
    connection: Connection,
    queue: QueueHandle<State>,
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    shared: Mutex<Shared>,
}

#[derive(Default)]
struct Shared {
    window: usize,
    /// The serial of the mouse button, the finger or the tip of a pen while it is held.
    press: Option<u32>,
    selection: Option<WlDataOffer>,
    incoming: Option<Incoming>,
    outgoing: Option<(WlDataSource, Option<WlSurface>)>,
}

struct Incoming {
    offer: WlDataOffer,
    serial: u32,
    accepted: bool,
    dropped: bool,
    loaded: bool,
}

#[derive(Default)]
struct OfferData(Mutex<OfferState>);

#[derive(Default)]
struct OfferState {
    mimes: Vec<String>,
    source: Option<DndAction>,
    chosen: bool,
}

struct SourceData {
    uris: String,
    text: String,
}

pub(crate) struct State {
    link: Option<Arc<Link>>,
}

impl State {
    pub(crate) fn is_window(&self, surface: &WlSurface) -> bool {
        self.link.as_ref().is_some_and(|l| l.shared.lock().unwrap().window == surface.id().as_ptr() as usize)
    }

    pub(crate) fn set_press(&self, serial: Option<u32>) {
        if let Some(link) = &self.link {
            link.shared.lock().unwrap().press = serial;
        }
    }
}

fn link() -> Option<Arc<Link>> {
    LINK.lock().unwrap().clone()
}

pub(crate) fn emit(event: Event) {
    let listener = LISTENER.lock().unwrap().clone();
    if let Some(listener) = listener {
        listener(event);
    }
}

/// Called from other threads for everything that happens.
pub fn listen(listener: impl Fn(Event) + Send + Sync + 'static) {
    *LISTENER.lock().unwrap() = Some(Arc::new(listener));
}

/// Tells which `wl_surface` files can be dropped on and dragged from.
pub fn set_window(surface: usize) {
    if let Some(link) = link() {
        link.shared.lock().unwrap().window = surface;
    }
}

/// Answers the drag over the window: what a drop would do, or that nothing would happen.
pub fn answer(action: Option<Action>) {
    let Some(link) = link() else { return };
    let mut shared = link.shared.lock().unwrap();
    let Some(incoming) = shared.incoming.as_mut().filter(|i| !i.dropped) else { return };
    incoming.accepted = action.is_some();
    incoming.offer.accept(incoming.serial, action.map(|_| URIS.to_string()));
    if incoming.offer.version() >= 3 {
        let (allowed, best) = match action {
            Some(Action::Copy) => (DndAction::Copy, DndAction::Copy),
            Some(Action::Move) => (DndAction::Copy | DndAction::Move, DndAction::Move),
            None => (DndAction::None, DndAction::None),
        };
        incoming.offer.set_actions(allowed, best);
    }
    let _ = link.connection.flush();
}

/// Has to be called once after [`Event::Drop`], when the files are known.
pub fn finish() {
    let Some(link) = link() else { return };
    let mut shared = link.shared.lock().unwrap();
    if let Some(incoming) = shared.incoming.take_if(|i| i.dropped) {
        let chosen = incoming.offer.data::<OfferData>().is_some_and(|d| d.0.lock().unwrap().chosen);
        if incoming.accepted && chosen && incoming.offer.version() >= 3 {
            incoming.offer.finish();
        }
        incoming.offer.destroy();
    }
    let _ = link.connection.flush();
}

/// Starts dragging files out of the window. Needs a held mouse button, finger or pen.
pub fn start(uris: String, text: String, icon: Option<Icon>) -> bool {
    let Some(link) = link() else { return false };
    let mut shared = link.shared.lock().unwrap();
    let Some(serial) = shared.press.take() else { return false };
    let Ok(id) = (unsafe { ObjectId::from_ptr(WlSurface::interface(), shared.window as *mut _) }) else {
        return false;
    };
    let Ok(origin) = WlSurface::from_id(&link.connection, id) else { return false };
    let source = link.manager.create_data_source(&link.queue, SourceData { uris, text });
    source.offer(URIS.into());
    for mime in &TEXTS[..3] {
        source.offer(mime.to_string());
    }
    if source.version() >= 3 {
        source.set_actions(DndAction::Copy | DndAction::Move);
    }
    let picture = icon.and_then(|icon| link.draw(&icon).ok().flatten());
    link.device.start_drag(Some(&source), &origin, picture.as_ref().map(|p| &p.0), serial);
    if let Some((surface, buffer)) = &picture {
        surface.attach(Some(buffer), 12, 12);
        surface.damage(0, 0, i32::MAX, i32::MAX);
        surface.commit();
    }
    shared.outgoing = Some((source, picture.map(|p| p.0)));
    link.connection.flush().is_ok()
}

impl Link {
    fn draw(&self, icon: &Icon) -> io::Result<Option<(WlSurface, WlBuffer)>> {
        let (Some(compositor), Some(shm)) = (&self.compositor, &self.shm) else { return Ok(None) };
        let fd = unsafe { libc::memfd_create(c"kamina-drag".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut file = unsafe { File::from_raw_fd(fd) };
        file.write_all(&icon.pixels)?;
        let (width, height) = (icon.width as i32, icon.height as i32);
        let pool = shm.create_pool(file.as_fd(), icon.pixels.len() as i32, &self.queue, ());
        let buffer = pool.create_buffer(0, width, height, width * 4, wl_shm::Format::Argb8888, &self.queue, ());
        pool.destroy();
        Ok(Some((compositor.create_surface(&self.queue, ()), buffer)))
    }

    fn receive(&self, offer: &WlDataOffer, mime: &str) -> io::Result<String> {
        let mut ends = [0; 2];
        if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let (read, write) = unsafe { (File::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) };
        offer.receive(mime.to_string(), write.as_fd());
        self.connection.flush().map_err(io::Error::other)?;
        drop(write);
        read_all(read)
    }
}

/// Reads until the other program closes the pipe, but does not wait for a stuck one.
fn read_all(mut pipe: File) -> io::Result<String> {
    let end = Instant::now() + PATIENCE;
    let mut out = Vec::new();
    let mut buffer = [0; 16 << 10];
    loop {
        let left = end.saturating_duration_since(Instant::now()).as_millis() as i32;
        let mut poll = libc::pollfd { fd: pipe.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        match unsafe { libc::poll(&mut poll, 1, left) } {
            0 => return Err(io::ErrorKind::TimedOut.into()),
            n if n < 0 => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            _ => match pipe.read(&mut buffer)? {
                0 => break,
                _ if out.len() > LIMIT => return Err(io::Error::other("too much data")),
                count => out.extend_from_slice(&buffer[..count]),
            },
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

pub struct Worker {
    stop: File,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    /// # Safety
    /// `display` must be a valid `wl_display` that outlives the worker.
    pub(crate) unsafe fn start(display: *mut c_void) -> Option<Self> {
        let backend = unsafe { Backend::from_foreign_display(display.cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, mut queue) = registry_queue_init::<State>(&connection).ok()?;
        let handle = queue.handle();
        let manager: WlDataDeviceManager = globals.bind(&handle, 1..=3, ()).ok()?;
        let seat: WlSeat = globals.bind(&handle, 1..=5, ()).ok()?;
        let device = manager.get_data_device(&seat, &handle, ());
        crate::pen::listen(&globals, &seat, &handle);
        let link = Arc::new(Link {
            connection,
            manager,
            device,
            // Newer versions do not take the position of the icon in `attach`.
            compositor: globals.bind(&handle, 1..=4, ()).ok(),
            shm: globals.bind(&handle, 1..=1, ()).ok(),
            queue: handle,
            shared: Mutex::default(),
        });
        let mut state = State { link: Some(link.clone()) };
        queue.roundtrip(&mut state).ok()?;
        let stop = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) };
        if stop < 0 {
            return None;
        }
        let stop = unsafe { File::from_raw_fd(stop) };
        let signal = stop.try_clone().ok()?;
        *LINK.lock().unwrap() = Some(link);
        let thread = std::thread::Builder::new()
            .name("data-device".into())
            .spawn(move || run(queue, state, &signal))
            .ok()?;
        Some(Self { stop, thread: Some(thread) })
    }

    pub(crate) fn selection(&self) -> Option<String> {
        let link = link()?;
        let offer = link.shared.lock().unwrap().selection.clone()?;
        let mimes = offer.data::<OfferData>()?.0.lock().unwrap().mimes.clone();
        let mime = TEXTS.into_iter().find(|t| mimes.iter().any(|m| m == t))?;
        link.receive(&offer, mime).ok()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        *LINK.lock().unwrap() = None;
        let _ = self.stop.write_all(&1_u64.to_ne_bytes());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(mut queue: EventQueue<State>, mut state: State, stop: &File) {
    loop {
        if queue.dispatch_pending(&mut state).is_err() || queue.flush().is_err() {
            return;
        }
        let Some(guard) = queue.prepare_read() else { continue };
        let entry = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut polls = [entry(guard.connection_fd().as_raw_fd()), entry(stop.as_raw_fd())];
        let count = unsafe { libc::poll(polls.as_mut_ptr(), 2, -1) };
        if polls[1].revents != 0 {
            return;
        }
        if count > 0 && guard.read().is_err_and(|e| !matches!(&e, wayland_client::backend::WaylandError::Io(e) if e.kind() == io::ErrorKind::WouldBlock)) {
            return;
        }
    }
}

/// Reads the dragged files without blocking the event queue.
fn load(link: &Arc<Link>, then_drop: bool) {
    let link = link.clone();
    std::thread::spawn(move || {
        let Some(offer) = link.shared.lock().unwrap().incoming.as_ref().map(|i| i.offer.clone()) else { return };
        let list = link.receive(&offer, URIS).unwrap_or_default();
        {
            let mut shared = link.shared.lock().unwrap();
            let Some(incoming) = shared.incoming.as_mut().filter(|i| i.offer == offer) else { return };
            incoming.loaded = !list.is_empty();
        }
        if !list.is_empty() {
            emit(Event::Files(list));
        }
        if then_drop {
            emit(Event::Drop);
        }
    });
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(link) = &state.link else { return };
        let mut shared = link.shared.lock().unwrap();
        match event {
            wl_data_device::Event::Selection { id } => {
                if let Some(old) = std::mem::replace(&mut shared.selection, id) {
                    old.destroy();
                }
            }
            wl_data_device::Event::Enter { serial, surface, x, y, id: Some(offer) } => {
                let (files, movable) = offer.data::<OfferData>().map_or((false, false), |data| {
                    let data = data.0.lock().unwrap();
                    let movable = data.source.is_some_and(|a| a.contains(DndAction::Move));
                    (data.mimes.iter().any(|m| m == URIS), movable)
                });
                if !files || surface.id().as_ptr() as usize != shared.window {
                    offer.accept(serial, None);
                    offer.destroy();
                    return;
                }
                if let Some(old) = shared.incoming.take() {
                    old.offer.destroy();
                }
                shared.incoming = Some(Incoming { offer, serial, accepted: false, dropped: false, loaded: false });
                drop(shared);
                emit(Event::Enter { x: x as f32, y: y as f32, movable });
                load(link, false);
            }
            wl_data_device::Event::Motion { x, y, .. } if shared.incoming.is_some() => {
                drop(shared);
                emit(Event::Motion { x: x as f32, y: y as f32 });
            }
            wl_data_device::Event::Leave => {
                if let Some(old) = shared.incoming.take_if(|i| !i.dropped) {
                    old.offer.destroy();
                    drop(shared);
                    emit(Event::Leave);
                }
            }
            wl_data_device::Event::Drop => {
                let Some(incoming) = &mut shared.incoming else { return };
                incoming.dropped = true;
                let loaded = incoming.loaded;
                drop(shared);
                // Some programs only hand out the files after the drop.
                if loaded { emit(Event::Drop) } else { load(link, true) }
            }
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, OfferData::default()),
    ]);
}

impl Dispatch<WlDataOffer, OfferData> for State {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        data: &OfferData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut data = data.0.lock().unwrap();
        match event {
            wl_data_offer::Event::Offer { mime_type } => data.mimes.push(mime_type),
            wl_data_offer::Event::SourceActions { source_actions: WEnum::Value(actions) } => {
                data.source = Some(actions);
            }
            wl_data_offer::Event::Action { dnd_action: WEnum::Value(action) } => {
                data.chosen = action != DndAction::None;
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, SourceData> for State {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        data: &SourceData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                let content = if mime_type == URIS { data.uris.clone() } else { data.text.clone() };
                std::thread::spawn(move || {
                    let _ = File::from(fd).write_all(content.as_bytes());
                });
            }
            wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished => {
                let Some(link) = &state.link else { return };
                let icon = link.shared.lock().unwrap().outgoing.take_if(|o| o.0 == *source).and_then(|o| o.1);
                source.destroy();
                if let Some(icon) = icon {
                    icon.destroy();
                }
                emit(Event::Ended);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) } = event {
            if capabilities.contains(wl_seat::Capability::Pointer) {
                seat.get_pointer(queue, ());
            }
            if capabilities.contains(wl_seat::Capability::Touch) {
                seat.get_touch(queue, ());
            }
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Button { serial, state: WEnum::Value(button), .. } = event {
            state.set_press((button == wl_pointer::ButtonState::Pressed).then_some(serial));
        }
    }
}

impl Dispatch<WlTouch, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_touch::Event::Down { serial, .. } => state.set_press(Some(serial)),
            wl_touch::Event::Up { .. } | wl_touch::Event::Cancel => state.set_press(None),
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore WlDataDeviceManager);
delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ignore WlSurface);
