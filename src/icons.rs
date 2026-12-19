use crate::entry::{Category, Entry, category, generic_icon};
use crate::places;
use crate::theme::{Palette, mix, to_hex};
use iced::widget::{image, svg};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

const SYMBOLS: &[(&str, &str)] = &[
    ("back", "M15 5l-7 7 7 7"),
    ("forward", "M9 5l7 7-7 7"),
    ("up", "M5 15l7-7 7 7"),
    ("down", "M5 9l7 7 7-7"),
    ("search", "M16 10.5a5.5 5.5 0 1 1-11 0a5.5 5.5 0 1 1 11 0M15 15l5 5"),
    ("menu", "M4 7h16M4 12h16M4 17h16"),
    ("grid", "M5 5h5v5H5zM14 5h5v5h-5zM5 14h5v5H5zM14 14h5v5h-5z"),
    ("list", "M9 6h11M9 12h11M9 18h11M4.5 6h.01M4.5 12h.01M4.5 18h.01"),
    ("home", "M4 11l8-7 8 7v8a1 1 0 0 1-1 1h-4v-6H9v6H5a1 1 0 0 1-1-1z"),
    ("desktop", "M4 5h16v11H4zM9 20h6M12 16v4"),
    ("documents", "M6 3h8l5 5v13H6zM14 3v5h5M9 13h7M9 17h7"),
    ("downloads", "M12 4v11M7 11l5 5 5-5M5 20h14"),
    ("music", "M9 18V6l10-2v12M9 18a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0M19 16a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0"),
    ("pictures", "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15.5 9h.01"),
    ("videos", "M3 6h13v12H3zM16 11l5-3v8l-5-3"),
    ("projects", "M8 7l-5 5 5 5M16 7l5 5-5 5M13.5 5l-3 14"),
    ("trash", "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5"),
    ("drive", "M4 13h16v6H4zM4 13l3-8h10l3 8M16 16h.01"),
    ("eject", "M6 14l6-8 6 8zM6 18h12"),
    ("folder", "M3 6h6l2 2h10v11H3z"),
    ("terminal", "M4 5h16v14H4zM7 9l3 3-3 3M12 15h4"),
    ("plus", "M12 5v14M5 12h14"),
    ("close", "M6 6l12 12M18 6L6 18"),
    ("star", "M12 4l2.5 5.2 5.5.8-4 4 1 5.700-5-2.700-5 2.700 1-5.700-4-4 5.500-.8z"),
    ("check", "M5 12.500l4.500 4.500L19 7.500"),
    ("warning", "M12 4l9 16H3zM12 10v4M12 17h.01"),
    ("lock", "M6 11h12v9H6zM8.500 11V8a3.500 3.500 0 0 1 7 0v3"),
    ("link", "M8 16L16 8M9 8h7v7"),
];

thread_local! {
    static CACHE: RefCell<HashMap<&'static str, svg::Handle>> = RefCell::default();
}

fn symbol_path(name: &str) -> &'static str {
    SYMBOLS.iter().find(|s| s.0 == name).map_or("M6 6h12v12H6z", |s| s.1)
}

pub fn symbol(name: &'static str) -> svg::Handle {
    CACHE.with_borrow_mut(|cache| {
        cache
            .entry(name)
            .or_insert_with(|| {
                let text = format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="{}"/></svg>"##,
                    symbol_path(name)
                );
                svg::Handle::from_memory(text.into_bytes())
            })
            .clone()
    })
}

#[derive(Debug, Clone)]
pub enum Icon {
    Svg(svg::Handle),
    Image(image::Handle),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Folder(Option<&'static str>),
    File(Category),
    Mime(&'static str),
}

pub struct Icons {
    palette: Palette,
    system: Option<SystemTheme>,
    special: HashMap<PathBuf, &'static str>,
    cache: RefCell<HashMap<Key, Icon>>,
}

impl Icons {
    pub fn new(palette: &Palette, theme: &str, dirs: &[places::UserDir]) -> Self {
        let mut special: HashMap<PathBuf, &'static str> =
            dirs.iter().map(|d| (d.path.clone(), d.icon)).collect();
        special.insert(places::home(), "home");
        let system = (theme != "kamina" && !theme.is_empty()).then(|| SystemTheme::load(theme));
        Self {
            palette: palette.clone(),
            system: system.filter(|s| !s.dirs.is_empty()),
            special,
            cache: RefCell::default(),
        }
    }

    pub fn found(&self) -> bool {
        self.system.is_some()
    }

    pub fn get(&self, entry: &Entry) -> Icon {
        let key = if entry.dir {
            Key::Folder(self.special.get(&entry.path).copied())
        } else if self.system.is_some() {
            Key::Mime(entry.mime)
        } else {
            Key::File(category(entry.mime))
        };
        if let Some(icon) = self.cache.borrow().get(&key) {
            return icon.clone();
        }
        let icon = self.system_icon(&key).unwrap_or_else(|| self.draw(&key));
        self.cache.borrow_mut().insert(key, icon.clone());
        icon
    }

    fn system_icon(&self, key: &Key) -> Option<Icon> {
        let system = self.system.as_ref()?;
        let names = match key {
            Key::Folder(kind) => {
                let name = match kind {
                    Some("home") => "user-home",
                    Some("desktop") => "user-desktop",
                    Some("documents") => "folder-documents",
                    Some("downloads") => "folder-download",
                    Some("music") => "folder-music",
                    Some("pictures") => "folder-pictures",
                    Some("videos") => "folder-videos",
                    _ => "folder",
                };
                vec![name.to_string(), "folder".into()]
            }
            Key::Mime(mime) => {
                vec![mime.replace('/', "-"), generic_icon(mime), "text-x-generic".into()]
            }
            Key::File(_) => return None,
        };
        let path = names.iter().find_map(|n| system.find(n))?;
        Some(if path.extension().is_some_and(|e| e == "svg") {
            Icon::Svg(svg::Handle::from_path(path))
        } else {
            let pixels = ::image::open(&path).ok()?.into_rgba8();
            let (w, h) = pixels.dimensions();
            Icon::Image(image::Handle::from_rgba(w, h, pixels.into_raw()))
        })
    }

    fn draw(&self, key: &Key) -> Icon {
        let p = &self.palette;
        let text = match key {
            Key::Folder(kind) => {
                let front = to_hex(p.folder);
                let back = to_hex(mix(p.folder, iced::Color::BLACK, 0.28));
                let shine = to_hex(mix(p.folder, iced::Color::WHITE, 0.28));
                let glyph = kind.map_or(String::new(), |k| {
                    format!(
                        r##"<g transform="translate(22 27) scale(.84)" fill="none" stroke="{back}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="{}"/></g>"##,
                        symbol_path(k)
                    )
                });
                format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path fill="{back}" d="M4 16a5 5 0 0 1 5-5h14a5 5 0 0 1 3.600 1.500L29 15h26a5 5 0 0 1 5 5v28a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5z"/><path fill="{shine}" d="M4 25a5 5 0 0 1 5-5h46a5 5 0 0 1 5 5v4H4z"/><path fill="{front}" d="M4 26.200a5 5 0 0 1 5-5h46a5 5 0 0 1 5 5V49a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5z"/>{glyph}</svg>"##
                )
            }
            _ => {
                let cat = match key {
                    Key::File(cat) => *cat,
                    Key::Mime(mime) => category(mime),
                    Key::Folder(_) => Category::Other,
                };
                let (glyph, tint) = match cat {
                    Category::Image => ("pictures", p.accent),
                    Category::Video => ("videos", p.danger),
                    Category::Audio => ("music", mix(p.accent, p.danger, 0.5)),
                    Category::Archive => ("drive", mix(p.folder, p.danger, 0.4)),
                    Category::Document => ("list", p.danger),
                    Category::Code => ("projects", p.folder),
                    Category::Font => ("documents", p.accent),
                    Category::Program => ("terminal", p.accent),
                    Category::Text | Category::Other => ("menu", p.muted),
                };
                let (paper, fold) = if p.is_dark() {
                    (mix(p.surface, p.text, 0.16), mix(p.surface, p.text, 0.36))
                } else {
                    (mix(p.surface, iced::Color::WHITE, 0.6), mix(p.surface, p.text, 0.25))
                };
                let edge = mix(paper, p.text, 0.2);
                let glyph = if cat == Category::Other {
                    String::new()
                } else {
                    format!(
                        r##"<g transform="translate(19 27) scale(1.08)" fill="none" stroke="{}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="{}"/></g>"##,
                        to_hex(tint),
                        symbol_path(glyph)
                    )
                };
                format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path fill="{}" stroke="{}" d="M11 9.500a5 5 0 0 1 5-5h22l15 15v35a5 5 0 0 1-5 5H16a5 5 0 0 1-5-5z"/><path fill="{}" d="M38 4.500l15 15H42a4 4 0 0 1-4-4z"/>{glyph}</svg>"##,
                    to_hex(paper),
                    to_hex(edge),
                    to_hex(fold)
                )
            }
        };
        Icon::Svg(svg::Handle::from_memory(text.into_bytes()))
    }
}

struct SystemTheme {
    dirs: Vec<PathBuf>,
}

impl SystemTheme {
    fn roots() -> Vec<PathBuf> {
        let mut roots = vec![places::home().join(".icons")];
        roots.extend(places::data_dirs().into_iter().map(|d| d.join("icons")));
        roots
    }

    fn load(name: &str) -> Self {
        let roots = Self::roots();
        let mut dirs = Vec::new();
        let mut queue = std::collections::VecDeque::from([name.to_string()]);
        let mut seen = HashSet::new();
        while let Some(theme) = queue.pop_front() {
            if theme.contains('/') || theme == "hicolor" || !seen.insert(theme.clone()) {
                continue;
            }
            let Some(text) = roots
                .iter()
                .find_map(|r| std::fs::read_to_string(r.join(&theme).join("index.theme")).ok())
            else {
                continue;
            };
            let mut ranked = Vec::new();
            for (dir, distance) in icon_dirs(&text) {
                for root in &roots {
                    let path = root.join(&theme).join(&dir);
                    if path.is_dir() {
                        ranked.push((distance, path));
                    }
                }
            }
            ranked.sort_by_key(|r| r.0);
            dirs.extend(ranked.into_iter().map(|r| r.1));
            if let Some(parents) = text.lines().find_map(|l| l.strip_prefix("Inherits=")) {
                queue.extend(parents.split(',').map(|p| p.trim().to_string()));
            }
        }
        Self { dirs }
    }

    fn find(&self, name: &str) -> Option<PathBuf> {
        self.dirs.iter().find_map(|dir| {
            ["svg", "png"].iter().map(|ext| dir.join(format!("{name}.{ext}"))).find(|p| p.exists())
        })
    }
}

/// Folders with file type icons from an index.theme, with their distance from 64 px.
fn icon_dirs(text: &str) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = Vec::new();
    let mut section = String::new();
    let mut size = 0u32;
    let mut scalable = false;
    let mut flush = |section: &str, size: u32, scalable: bool| {
        let lower = section.to_lowercase();
        if (lower.contains("mimetypes") || lower.contains("places")) && !lower.contains("symbolic") {
            let distance = if scalable && size >= 48 { 0 } else { size.abs_diff(64) };
            out.push((section.to_string(), distance));
        }
    };
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            flush(&section, size, scalable);
            section = name.to_string();
            size = 0;
            scalable = false;
        } else if let Some(v) = line.strip_prefix("Size=") {
            size = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("Type=") {
            scalable = v.trim().eq_ignore_ascii_case("scalable");
        }
    }
    flush(&section, size, scalable);
    out
}

/// Names of installed icon themes that contain file icons.
pub fn installed() -> Vec<String> {
    let mut names: Vec<String> = SystemTheme::roots()
        .iter()
        .filter_map(|r| std::fs::read_dir(r).ok())
        .flat_map(|r| r.flatten())
        .filter(|e| {
            std::fs::read_to_string(e.path().join("index.theme"))
                .is_ok_and(|t| !icon_dirs(&t).is_empty())
        })
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n != "hicolor" && n != "default")
        .collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_index_theme() {
        let text = "[Icon Theme]\nName=X\n[64x64/places]\nSize=64\nType=Fixed\n[16x16/mimetypes]\nSize=16\n[64x64/apps]\nSize=64\n[symbolic/places]\nSize=16";
        assert_eq!(
            icon_dirs(text),
            [("64x64/places".to_string(), 0), ("16x16/mimetypes".to_string(), 48)]
        );
    }
}
