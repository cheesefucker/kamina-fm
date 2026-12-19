use crate::places::{from_uri, to_uri};
use std::io::Read;
use std::path::PathBuf;
use wl_clipboard_rs::{copy, paste};

const GNOME: &str = "x-special/gnome-copied-files";

#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

fn encode(clip: &Clip) -> String {
    let mut out = String::from(if clip.cut { "cut" } else { "copy" });
    for path in &clip.paths {
        out.push('\n');
        out.push_str(&to_uri(path));
    }
    out
}

fn decode(text: &str) -> Option<Clip> {
    let cut = text.lines().next().is_some_and(|l| l.trim() == "cut");
    let paths: Vec<_> = text.lines().filter_map(from_uri).collect();
    (!paths.is_empty()).then_some(Clip { paths, cut })
}

/// Offers files to other programs, on Wayland through a data-control protocol and otherwise through X11.
pub fn write(clip: &Clip) -> bool {
    let uris: String = clip.paths.iter().map(|p| to_uri(p) + "\r\n").collect();
    let plain: Vec<_> = clip.paths.iter().map(|p| p.display().to_string()).collect();
    let plain = plain.join("\n");
    if wayland() {
        let source = |text: &str, mime: copy::MimeType| copy::MimeSource {
            source: copy::Source::Bytes(text.as_bytes().into()),
            mime_type: mime,
        };
        let sources = vec![
            source(&encode(clip), copy::MimeType::Specific(GNOME.into())),
            source(&uris, copy::MimeType::Specific("text/uri-list".into())),
            source(&plain, copy::MimeType::Text),
        ];
        if copy::copy_multi(copy::Options::new(), sources).is_ok() {
            return true;
        }
    }
    let plain = plain.into_bytes();
    let formats =
        vec![(GNOME, encode(clip).into_bytes()), ("text/uri-list", uris.into_bytes()), ("UTF8_STRING", plain.clone()), ("text/plain", plain)];
    x11() && crate::x11::write(formats).is_ok()
}

fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

fn x11() -> bool {
    std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
}

pub enum Found {
    Files(Clip),
    /// A picture or a text, with the extension of the file it can become.
    Data(Vec<u8>, &'static str),
    Nothing,
    Unavailable,
}

const PICTURES: [(&str, &str); 4] =
    [("image/png", "png"), ("image/jpeg", "jpg"), ("image/webp", "webp"), ("image/gif", "gif")];

/// Reads the clipboard in one format. Fails when the clipboard cannot be read at all.
fn get(mime: &str, on_wayland: bool) -> Result<Option<Vec<u8>>, ()> {
    if !on_wayland {
        let mime = if mime == "text/plain" { "UTF8_STRING" } else { mime };
        return crate::x11::read(mime).map_err(|_| ());
    }
    let kind = if mime == "text/plain" { paste::MimeType::Text } else { paste::MimeType::Specific(mime) };
    match paste::get_contents(paste::ClipboardType::Regular, paste::Seat::Unspecified, kind) {
        Ok((mut pipe, _)) => {
            let mut data = Vec::new();
            pipe.read_to_end(&mut data).map(|_| Some(data)).map_err(|_| ())
        }
        Err(paste::Error::NoMimeType | paste::Error::ClipboardEmpty) => Ok(None),
        Err(_) => Err(()),
    }
}

fn search(on_wayland: bool) -> Result<Found, ()> {
    for mime in [GNOME, "text/uri-list"] {
        if let Some(clip) = get(mime, on_wayland)?.and_then(|d| decode(&String::from_utf8_lossy(&d))) {
            return Ok(Found::Files(clip));
        }
    }
    for (mime, ext) in PICTURES {
        if let Some(data) = get(mime, on_wayland)?.filter(|d| !d.is_empty()) {
            return Ok(Found::Data(data, ext));
        }
    }
    let text = get("text/plain", on_wayland)?.filter(|d| !d.is_empty());
    Ok(text.map_or(Found::Nothing, |data| Found::Data(data, "txt")))
}

pub fn read() -> Found {
    if wayland()
        && let Ok(found) = search(true)
    {
        return found;
    }
    if x11() { search(false).unwrap_or(Found::Unavailable) } else { Found::Unavailable }
}

pub fn clear() {
    if !wayland() || copy::clear(copy::ClipboardType::Regular, copy::Seat::All).is_err() {
        crate::x11::clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let clip = Clip { paths: vec!["/a b".into(), "/ц".into()], cut: true };
        assert_eq!(decode(&encode(&clip)).unwrap(), clip);
        let list = decode("# comment\r\nfile:///x%20y\r\n").unwrap();
        assert_eq!(list, Clip { paths: vec!["/x y".into()], cut: false });
        assert!(decode("hello").is_none());
    }
}
