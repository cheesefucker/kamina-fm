//! Loads what the quick look shows: pictures, pages, text and lists of archives.
use crate::archive;
use crate::entry::{Category, Entry, category};
use crate::t;
use crate::thumbs;
use iced::widget::image::Handle;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MAX_TEXT: u64 = 96 * 1024;
const MAX_LINES: usize = 1500;
const MAX_NAMES: usize = 400;
const MAX_SIDE: u32 = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Plain,
    Comment,
    Text,
    Number,
    Keyword,
}

#[derive(Debug, Clone)]
pub enum Content {
    /// A picture with its real size, or a page of a document.
    Picture { handle: Handle, size: (u32, u32), pages: usize },
    Text { parts: Vec<(Token, String)>, cut: bool },
    Names { list: Vec<(String, u64)>, more: bool },
    Folder { items: usize },
    /// Nothing to show, sometimes with a reason.
    Nothing(String),
}

pub fn load(entry: &Entry, page: usize) -> Content {
    if entry.dir {
        return match std::fs::read_dir(&entry.path) {
            Ok(read) => Content::Folder { items: read.count() },
            Err(e) => Content::Nothing(e.to_string()),
        };
    }
    if !std::fs::metadata(&entry.path).is_ok_and(|m| m.is_file()) {
        return Content::Nothing(String::new());
    }
    if archive::is_archive(&entry.name) {
        return match archive::contents(&entry.path, MAX_NAMES) {
            Ok((list, more)) => Content::Names { list, more },
            Err(archive::Error::Password(_)) => Content::Nothing(t!("This archive is protected").into()),
            Err(archive::Error::Io(e)) => Content::Nothing(e.to_string()),
        };
    }
    if entry.mime == "application/pdf"
        && let Some(content) = document(&entry.path, page)
    {
        return content;
    }
    if entry.mime.starts_with("image/")
        && let Some(content) = picture(entry)
    {
        return content;
    }
    let kind = category(entry.mime);
    let may_be_text = matches!(kind, Category::Text | Category::Code | Category::Other | Category::Program);
    if may_be_text && let Some(content) = text(&entry.path, kind == Category::Code) {
        return content;
    }
    let drawn = thumbs::external(&entry.path, entry.mime, 1024);
    drawn.map_or(Content::Nothing(String::new()), |image| shown(image, 1))
}

fn shown(image: image::DynamicImage, pages: usize) -> Content {
    let size = (image.width(), image.height());
    let image = if size.0.max(size.1) > MAX_SIDE { image.thumbnail(MAX_SIDE, MAX_SIDE) } else { image };
    let pixels = image.into_rgba8();
    Content::Picture { handle: Handle::from_rgba(pixels.width(), pixels.height(), pixels.into_raw()), size, pages }
}

fn picture(entry: &Entry) -> Option<Content> {
    if entry.mime == "image/svg+xml" {
        let data = std::fs::read(&entry.path).ok()?;
        return svg(&data).map(|image| shown(image, 1));
    }
    let image = thumbs::decode(&entry.path).or_else(|| thumbs::external(&entry.path, entry.mime, 1024))?;
    Some(shown(image, 1))
}

fn svg(data: &[u8]) -> Option<image::DynamicImage> {
    use resvg::tiny_skia::{Pixmap, Transform};
    // Links to other files stay unread.
    let options = resvg::usvg::Options {
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_data(data, &options).ok()?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = 1024.0 / width.max(height);
    let mut map = Pixmap::new((width * scale).ceil().max(1.0) as u32, (height * scale).ceil().max(1.0) as u32)?;
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut map.as_mut());
    let (width, height) = (map.width(), map.height());
    let pixels = map.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    image::RgbaImage::from_raw(width, height, pixels.collect()).map(Into::into)
}

/// The output of a program, if it ends in time.
fn output(command: &mut Command, seconds: u64) -> Option<Vec<u8>> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut pipe = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        pipe.read_to_end(&mut data).map(|_| data)
    });
    let until = Instant::now() + Duration::from_secs(seconds);
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    reader.join().ok()?.ok().filter(|_| ok)
}

fn document(path: &Path, page: usize) -> Option<Content> {
    let number = (page + 1).to_string();
    let info = output(Command::new("pdfinfo").arg(path), 5).unwrap_or_default();
    let info = String::from_utf8_lossy(&info).to_string();
    let pages = info.lines().find_map(|l| l.strip_prefix("Pages:")?.trim().parse().ok()).unwrap_or(1);
    let mut command = Command::new("pdftoppm");
    command.args(["-png", "-scale-to", "1500", "-f", &number, "-l", &number]).arg(path);
    let data = output(&mut command, 15)?;
    Some(shown(image::load_from_memory(&data).ok()?, pages))
}

fn text(path: &Path, code: bool) -> Option<Content> {
    let mut data = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_TEXT + 1).read_to_end(&mut data).ok()?;
    if data.is_empty() || data.iter().take(8192).any(|b| *b == 0) {
        return None;
    }
    let mut cut = data.len() as u64 > MAX_TEXT;
    let text = match std::str::from_utf8(&data) {
        Ok(text) => text.to_string(),
        // The end may be in the middle of a letter.
        Err(e) if cut && e.valid_up_to() + 4 > data.len() => String::from_utf8_lossy(&data[..e.valid_up_to()]).to_string(),
        Err(_) if data.iter().filter(|b| **b < 32 && !matches!(b, 9 | 10 | 12 | 13 | 27)).count() > 0 => return None,
        Err(_) => String::from_utf8_lossy(&data).to_string(),
    };
    let mut text = text.replace("\r\n", "\n").replace('\t', "    ");
    if let Some((at, _)) = text.match_indices('\n').nth(MAX_LINES) {
        text.truncate(at);
        cut = true;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let parts = if code { tokens(&text, &name) } else { vec![(Token::Plain, text)] };
    Some(Content::Text { parts, cut })
}

const KEYWORDS: &[&str] = &[
    "abstract", "and", "as", "async", "await", "base", "bool", "boolean", "break", "byte", "case", "catch", "char",
    "class", "const", "constexpr", "continue", "crate", "def", "default", "defer", "del", "delete", "do", "done",
    "double", "elif", "else", "elsif", "end", "enum", "esac", "except", "export", "extends", "extern", "false", "fi",
    "final", "finally", "float", "fn", "for", "foreach", "from", "func", "function", "go", "goto", "if", "impl",
    "implements", "import", "in", "include", "inline", "int", "interface", "internal", "is", "lambda", "let", "local",
    "long", "loop", "match", "mod", "module", "move", "mut", "namespace", "new", "nil", "none", "not", "null",
    "object", "operator", "or", "override", "package", "pass", "private", "property", "protected", "pub", "public",
    "raise", "readonly", "ref", "return", "sealed", "select", "self", "short", "signed", "sizeof", "static", "string",
    "struct", "super", "switch", "template", "then", "this", "throw", "throws", "trait", "true", "try", "type",
    "typedef", "typeof", "union", "unsafe", "unsigned", "until", "use", "using", "val", "var", "virtual", "void",
    "volatile", "where", "while", "with", "yield",
];

/// Splits source code into colored parts. Works alike for all languages, so it is a good guess and not a parser.
fn tokens(text: &str, name: &str) -> Vec<(Token, String)> {
    let ext = name.rsplit('.').next().unwrap_or_default();
    let markup = ["html", "htm", "xml", "svg", "xhtml", "ui", "plist", "xaml", "csproj"].contains(&ext);
    let hash = ["py", "sh", "bash", "zsh", "fish", "rb", "pl", "toml", "yaml", "yml", "cmake", "mk", "r", "conf", "nix"]
        .contains(&ext)
        || name.contains("makefile")
        || name.contains("cmakelists");
    let dashes = ["sql", "lua", "hs", "ada"].contains(&ext);
    let line_comment = if markup { None } else if hash { Some("#") } else if dashes { Some("--") } else { Some("//") };
    let block = if markup { Some(("<!--", "-->")) } else if hash || dashes { None } else { Some(("/*", "*/")) };
    let mut out: Vec<(Token, String)> = Vec::new();
    let mut add = |kind: Token, part: &str| match out.last_mut() {
        Some((last, text)) if *last == kind => text.push_str(part),
        _ => out.push((kind, part.to_string())),
    };
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let (kind, length) = if let Some((open, close)) = block
            && rest.starts_with(open)
        {
            let end = rest[open.len()..].find(close).map_or(rest.len(), |at| open.len() + at + close.len());
            (Token::Comment, end)
        } else if line_comment.is_some_and(|mark| rest.starts_with(mark)) {
            (Token::Comment, rest.find('\n').unwrap_or(rest.len()))
        } else if first == '"' || first == '`' || first == '\'' {
            match string_end(rest, first) {
                Some(end) => (Token::Text, end),
                None => (Token::Plain, 1),
            }
        } else if word(first) {
            let end = rest.find(|c| !word(c)).unwrap_or(rest.len());
            if first.is_ascii_digit() {
                (Token::Number, end)
            } else if !markup && KEYWORDS.binary_search(&&rest[..end]).is_ok() {
                (Token::Keyword, end)
            } else {
                (Token::Plain, end)
            }
        } else if markup && first == '<' {
            let end = rest[1..].find(|c: char| !word(c) && !matches!(c, '/' | '-' | ':' | '?' | '!')).map_or(rest.len(), |at| at + 1);
            (Token::Keyword, end)
        } else {
            (Token::Plain, first.len_utf8())
        };
        add(kind, &rest[..length]);
        rest = &rest[length..];
    }
    out
}

/// Where a string ends. Those in single quotes have to end on the same line,
/// so an apostrophe or a lifetime does not color the rest of the file.
fn string_end(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return Some(at + 1);
        } else if c == '\n' && quote != '`' {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn keywords_can_be_searched() {
        assert!(KEYWORDS.is_sorted());
    }

    #[test]
    fn colors_code() {
        let code = "fn a<'x>() { // note\n  let s = \"a \\\" b\"; 42 /* x\n */ }";
        let parts = tokens(code, "main.rs");
        assert_eq!(parts.iter().map(|p| p.1.as_str()).collect::<String>(), code);
        let of = |kind| parts.iter().filter(|p| p.0 == kind).map(|p| p.1.as_str()).collect::<Vec<_>>();
        assert_eq!(of(Token::Comment), ["// note", "/* x\n */"]);
        assert_eq!(of(Token::Text), ["\"a \\\" b\""]);
        assert_eq!(of(Token::Keyword), ["fn", "let"]);
        assert_eq!(of(Token::Number), ["42"]);
        assert_eq!(tokens("a # b", "x.py").last().unwrap(), &(Token::Comment, "# b".into()));
    }

    #[test]
    fn looks_into_files() {
        let dir = tempfile::tempdir().unwrap();
        let load = |name: &str, data: &[u8]| {
            let path = dir.path().join(name);
            fs::write(&path, data).unwrap();
            super::load(&Entry::read(path).unwrap(), 0)
        };
        assert!(matches!(load("a.txt", "при\tвет".as_bytes()), Content::Text { parts, cut: false } if parts[0].1 == "при    вет"));
        assert!(matches!(load("long.txt", "ж\n".repeat(90_000).as_bytes()), Content::Text { cut: true, .. }));
        assert!(matches!(load("noext", b"hello"), Content::Text { .. }));
        assert!(matches!(load("data.bin", &[0, 1, 2, 0]), Content::Nothing(_)));
        assert!(matches!(load("broken.zip", b"x"), Content::Nothing(e) if !e.is_empty()));
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10"/></svg>"#;
        assert!(matches!(load("a.svg", svg), Content::Picture { size: (1024, 512), .. }));
        let folder = super::load(&Entry::read(dir.path().to_path_buf()).unwrap(), 0);
        assert!(matches!(folder, Content::Folder { items: 6 }));
    }

    #[test]
    fn turns_pages() {
        let found = std::process::Command::new("pdftoppm").arg("-v").output().is_ok();
        if !found {
            return;
        }
        let page = |n: u8| format!("{n} 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>> endobj\n");
        let pdf = format!(
            "%PDF-1.4\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n\
             2 0 obj <</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>> endobj\n{}{}trailer <</Root 1 0 R>>\n%%EOF",
            page(3),
            page(4),
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("two.pdf");
        fs::write(&path, pdf).unwrap();
        for number in [0, 1] {
            let seen = super::load(&Entry::read(path.clone()).unwrap(), number);
            assert!(matches!(seen, Content::Picture { pages: 2, size: (w, h), .. } if w.abs_diff(h * 2) < 3), "{seen:?}");
        }
    }
}
