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

/// Offers files to other programs. Works on Wayland compositors with a data-control protocol.
pub fn write(clip: &Clip) -> bool {
    let uris: String = clip.paths.iter().map(|p| to_uri(p) + "\r\n").collect();
    let plain: Vec<_> = clip.paths.iter().map(|p| p.display().to_string()).collect();
    let source = |text: String, mime: copy::MimeType| copy::MimeSource {
        source: copy::Source::Bytes(text.into_bytes().into()),
        mime_type: mime,
    };
    copy::copy_multi(
        copy::Options::new(),
        vec![
            source(encode(clip), copy::MimeType::Specific(GNOME.into())),
            source(uris, copy::MimeType::Specific("text/uri-list".into())),
            source(plain.join("\n"), copy::MimeType::Text),
        ],
    )
    .is_ok()
}

pub enum Found {
    Files(Clip),
    Nothing,
    Unavailable,
}

pub fn read() -> Found {
    for mime in [GNOME, "text/uri-list"] {
        let result = paste::get_contents(
            paste::ClipboardType::Regular,
            paste::Seat::Unspecified,
            paste::MimeType::Specific(mime),
        );
        match result {
            Ok((mut pipe, _)) => {
                let mut text = String::new();
                if pipe.read_to_string(&mut text).is_ok()
                    && let Some(clip) = decode(&text)
                {
                    return Found::Files(clip);
                }
            }
            Err(paste::Error::NoMimeType | paste::Error::ClipboardEmpty) => {}
            Err(_) => return Found::Unavailable,
        }
    }
    Found::Nothing
}

pub fn clear() {
    let _ = copy::clear(copy::ClipboardType::Regular, copy::Seat::All);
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
