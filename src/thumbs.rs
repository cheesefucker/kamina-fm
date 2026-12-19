use crate::entry::Entry;
use crate::places;
use std::fs;
use std::io::{BufReader, BufWriter};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct Thumbnailer {
    mimes: Vec<String>,
    exec: String,
}

static EXTERNAL: LazyLock<Vec<Thumbnailer>> = LazyLock::new(|| {
    places::data_dirs()
        .iter()
        .filter_map(|d| fs::read_dir(d.join("thumbnailers")).ok())
        .flat_map(|r| r.flatten())
        .filter_map(|e| {
            let text = fs::read_to_string(e.path()).ok()?;
            let get = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
            let mimes = get("MimeType")?.split(';').map(String::from).collect();
            Some(Thumbnailer { mimes, exec: get("Exec")?.to_string() })
        })
        .collect()
});

const SIZE: u32 = 256;
const MAX_IMAGE: u64 = 100 << 20;

fn builtin(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp")
}

pub fn supported(entry: &Entry) -> bool {
    !entry.dir
        && entry.size > 0
        && (entry.mime.starts_with("image/")
            || entry.mime.starts_with("video/")
            || entry.mime == "application/pdf")
        && ((builtin(entry.mime) && entry.size < MAX_IMAGE)
            || EXTERNAL.iter().any(|t| t.mimes.iter().any(|m| m == entry.mime)))
}

fn cache_dir() -> PathBuf {
    places::xdg("XDG_CACHE_HOME", ".cache").join("thumbnails")
}

/// Loads a thumbnail through the cache shared by all desktop file managers.
pub fn load(path: &Path, mime: &str, mtime: i64) -> Option<Pixels> {
    let uri = places::to_uri(path);
    let name = format!("{:x}.png", md5::compute(&uri));
    let cache = cache_dir();
    for size in ["large", "x-large"] {
        if let Some(pixels) = read_cached(&cache.join(size).join(&name), mtime) {
            return Some(pixels);
        }
    }
    let in_cache = path.starts_with(&cache);
    let image = if builtin(mime) { decode(path) } else { external(path, mime, SIZE) }?;
    let small = if image.width() > SIZE || image.height() > SIZE {
        image.thumbnail(SIZE, SIZE)
    } else {
        image
    };
    let small = small.into_rgba8();
    let pixels = Pixels { width: small.width(), height: small.height(), rgba: small.into_raw() };
    if !in_cache {
        let _ = store(&cache.join("large"), &name, &uri, mtime, &pixels);
    }
    Some(pixels)
}

pub fn decode(path: &Path) -> Option<image::DynamicImage> {
    use image::ImageDecoder;
    let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(512 << 20);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Some(image)
}

/// Draws a file with the thumbnailer that is installed for its type.
pub fn external(path: &Path, mime: &str, size: u32) -> Option<image::DynamicImage> {
    let uri = places::to_uri(path);
    let tool = EXTERNAL.iter().find(|t| t.mimes.iter().any(|m| m == mime))?;
    let out = std::env::temp_dir().join(format!(
        "kamina-{}-{size}-{:x}.png",
        std::process::id(),
        md5::compute(&uri)
    ));
    let mut parts = tool.exec.split_whitespace();
    let mut command = Command::new(parts.next()?);
    for part in parts {
        match part {
            "%i" => command.arg(path),
            "%o" => command.arg(&out),
            _ => command.arg(
                part.replace("%u", &uri)
                    .replace("%s", &size.to_string())
                    .replace("%o", &out.to_string_lossy())
                    .replace("%i", &path.to_string_lossy()),
            ),
        };
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let start = std::time::Instant::now();
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if start.elapsed().as_secs() < 10 => {
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let image = if ok { decode(&out) } else { None };
    let _ = fs::remove_file(&out);
    image
}

fn read_cached(path: &Path, mtime: i64) -> Option<Pixels> {
    let file = fs::File::open(path).ok()?;
    let mut reader = png::Decoder::new(BufReader::new(file)).read_info().ok()?;
    let info = reader.info();
    let fresh = info
        .uncompressed_latin1_text
        .iter()
        .any(|t| t.keyword == "Thumb::MTime" && t.text.parse() == Ok(mtime));
    if !fresh || info.width > 1024 || info.height > 1024 || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let mut data = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut data).ok()?;
    data.truncate(frame.buffer_size());
    let rgba = match frame.color_type {
        png::ColorType::Rgba => data,
        png::ColorType::Rgb => data.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        _ => return None,
    };
    Some(Pixels { width: frame.width, height: frame.height, rgba })
}

fn store(dir: &Path, name: &str, uri: &str, mtime: i64, pixels: &Pixels) -> Option<()> {
    fs::create_dir_all(dir).ok()?;
    let temp = dir.join(format!("{name}.{}.tmp", std::process::id()));
    let written = (|| {
        let file = fs::File::create(&temp).ok()?;
        file.set_permissions(fs::Permissions::from_mode(0o600)).ok()?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), pixels.width, pixels.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.add_text_chunk("Thumb::URI".into(), uri.into()).ok()?;
        encoder.add_text_chunk("Thumb::MTime".into(), mtime.to_string()).ok()?;
        encoder.add_text_chunk("Software".into(), "Kamina".into()).ok()?;
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&pixels.rgba).ok()?;
        writer.finish().ok()
    })();
    if written.is_none() || fs::rename(&temp, dir.join(name)).is_err() {
        let _ = fs::remove_file(&temp);
        return None;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_round_trip_checks_mtime() {
        let dir = tempfile::tempdir().unwrap();
        let pixels = Pixels { width: 2, height: 1, rgba: vec![1, 2, 3, 255, 4, 5, 6, 255] };
        store(dir.path(), "x.png", "file:///a", 42, &pixels).unwrap();
        let file = dir.path().join("x.png");
        assert_eq!(read_cached(&file, 42).unwrap().rgba, pixels.rgba);
        assert!(read_cached(&file, 43).is_none());
    }
}
