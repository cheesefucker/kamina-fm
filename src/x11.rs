//! The clipboard of X11, with files and pictures.
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, Property, SELECTION_NOTIFY_EVENT,
    SelectionNotifyEvent, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

type Failure = Box<dyn std::error::Error + Send + Sync>;

const WAIT: Duration = Duration::from_secs(3);
/// Larger offers would have to be sent in pieces; lists of files are far smaller.
const MAX_OFFER: usize = 200_000;

struct Link {
    server: RustConnection,
    window: Window,
}

impl Link {
    fn new() -> Result<Self, Failure> {
        let (server, screen) = x11rb::connect(None)?;
        let window = server.generate_id()?;
        let root = server.setup().roots[screen].root;
        let aux = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        server.create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &aux)?;
        Ok(Self { server, window })
    }

    fn atom(&self, name: &str) -> Result<Atom, Failure> {
        Ok(self.server.intern_atom(false, name.as_bytes())?.reply()?.atom)
    }

    fn next(&self, until: Instant) -> Result<Event, Failure> {
        loop {
            if let Some(event) = self.server.poll_for_event()? {
                return Ok(event);
            }
            if Instant::now() > until {
                return Err("the clipboard does not answer".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn take(&self, property: Atom) -> Result<(Atom, Vec<u8>), Failure> {
        let reply =
            self.server.get_property(true, self.window, property, AtomEnum::ANY, 0, u32::MAX / 4)?.reply()?;
        Ok((reply.type_, reply.value))
    }
}

/// The clipboard in one format, or nothing when it has no such format.
pub fn read(mime: &str) -> Result<Option<Vec<u8>>, Failure> {
    let link = Link::new()?;
    let (clipboard, target, property) = (link.atom("CLIPBOARD")?, link.atom(mime)?, link.atom("KAMINA")?);
    if link.server.get_selection_owner(clipboard)?.reply()?.owner == x11rb::NONE {
        return Ok(None);
    }
    link.server.convert_selection(link.window, clipboard, target, property, x11rb::CURRENT_TIME)?;
    link.server.flush()?;
    let until = Instant::now() + WAIT;
    loop {
        if let Event::SelectionNotify(event) = link.next(until)? {
            if event.property == x11rb::NONE {
                return Ok(None);
            }
            break;
        }
    }
    let (kind, data) = link.take(property)?;
    if kind != link.atom("INCR")? {
        return Ok(Some(data));
    }
    let mut data = Vec::new();
    link.server.flush()?;
    loop {
        let Event::PropertyNotify(event) = link.next(Instant::now() + WAIT)? else { continue };
        if event.atom != property || event.state != Property::NEW_VALUE {
            continue;
        }
        let (_, part) = link.take(property)?;
        link.server.flush()?;
        if part.is_empty() {
            return Ok(Some(data));
        }
        data.extend(part);
    }
}

/// Offers data in several formats, until something else is copied.
pub fn write(formats: Vec<(&'static str, Vec<u8>)>) -> Result<(), Failure> {
    if formats.iter().any(|f| f.1.len() > MAX_OFFER) {
        return Err("too much for the clipboard".into());
    }
    let link = Link::new()?;
    let (clipboard, targets) = (link.atom("CLIPBOARD")?, link.atom("TARGETS")?);
    let offers: Vec<_> =
        formats.into_iter().map(|(name, data)| Ok((link.atom(name)?, data))).collect::<Result<_, Failure>>()?;
    link.server.set_selection_owner(link.window, clipboard, x11rb::CURRENT_TIME)?;
    if link.server.get_selection_owner(clipboard)?.reply()?.owner != link.window {
        return Err("the clipboard is taken".into());
    }
    std::thread::spawn(move || {
        while let Ok(event) = link.server.wait_for_event() {
            match event {
                Event::SelectionClear(_) => break,
                Event::SelectionRequest(request) => {
                    let property = if request.property == x11rb::NONE { request.target } else { request.property };
                    let offer = offers.iter().find(|o| o.0 == request.target);
                    let sent = if request.target == targets {
                        let list: Vec<_> = offers.iter().map(|o| o.0).chain([targets]).collect();
                        link.server.change_property32(PropMode::REPLACE, request.requestor, property, AtomEnum::ATOM, &list).is_ok()
                    } else if let Some((kind, data)) = offer {
                        link.server.change_property8(PropMode::REPLACE, request.requestor, property, *kind, data).is_ok()
                    } else {
                        false
                    };
                    let reply = SelectionNotifyEvent {
                        response_type: SELECTION_NOTIFY_EVENT,
                        sequence: 0,
                        time: request.time,
                        requestor: request.requestor,
                        selection: request.selection,
                        target: request.target,
                        property: if sent { property } else { x11rb::NONE },
                    };
                    let _ = link.server.send_event(false, request.requestor, EventMask::NO_EVENT, reply);
                    let _ = link.server.flush();
                }
                _ => {}
            }
        }
    });
    Ok(())
}

pub fn clear() {
    if let Ok(link) = Link::new()
        && let Ok(clipboard) = link.atom("CLIPBOARD")
    {
        let _ = link.server.set_selection_owner(x11rb::NONE, clipboard, x11rb::CURRENT_TIME);
        let _ = link.server.sync();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run with KAMINA_X11=1 on a separate X server, because this replaces the clipboard.
    #[test]
    fn the_clipboard_takes_and_gives() {
        if std::env::var_os("KAMINA_X11").is_none() {
            return;
        }
        // A server starts over when the last window closes.
        let _stay = Link::new().unwrap();
        let big = vec![7; MAX_OFFER];
        write(vec![("text/uri-list", b"file:///a%20b".to_vec()), ("image/png", big.clone())]).unwrap();
        assert_eq!(read("text/uri-list").unwrap().unwrap(), b"file:///a%20b");
        assert!(read("image/png").unwrap().unwrap() == big);
        assert!(read("text/plain").unwrap().is_none());
        clear();
        assert!(read("text/uri-list").unwrap().is_none());
    }
}
