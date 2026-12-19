use crate::entry::{Category, Entry, category, generic_icon};
use crate::places;
use crate::symbols::SYMBOLS;
use crate::theme::{Palette, mix, to_hex};
use iced::widget::{image, svg};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

thread_local! {
    static CACHE: RefCell<HashMap<(&'static str, bool), svg::Handle>> = RefCell::default();
}

fn symbol_path(name: &str, filled: bool) -> &'static str {
    match SYMBOLS.iter().find(|s| s.0 == name) {
        Some(found) => if filled { found.2 } else { found.1 },
        None => crate::folders::outline(name).unwrap_or("M6 6h12v12H6z"),
    }
}

pub fn symbol(name: &'static str, filled: bool) -> svg::Handle {
    CACHE.with_borrow_mut(|cache| {
        cache
            .entry((name, filled))
            .or_insert_with(|| {
                let text = format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{}"/></svg>"##,
                    symbol_path(name, filled)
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
    /// A folder with a picture, and whether the user chose it.
    Folder(Option<&'static str>, bool),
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

    /// The picture of a folder that has a fixed meaning, such as the music folder.
    pub fn special(&self, path: &Path) -> Option<&'static str> {
        self.special.get(path).copied()
    }

    pub fn folder(&self, glyph: Option<&'static str>, chosen: bool) -> Icon {
        self.cached(Key::Folder(glyph, chosen))
    }

    pub fn file(&self, entry: &Entry) -> Icon {
        self.cached(if self.system.is_some() {
            Key::Mime(entry.mime)
        } else {
            Key::File(category(entry.mime))
        })
    }

    fn cached(&self, key: Key) -> Icon {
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
            Key::Folder(None, _) => vec!["folder".into()],
            Key::Folder(Some(glyph), chosen) => {
                let mut names: Vec<_> = theme_names(glyph).iter().map(|n| n.to_string()).collect();
                names.push(format!("folder-{}", glyph.replace('_', "-")));
                // A chosen picture is drawn if the theme does not have it.
                if !chosen {
                    names.push("folder".into());
                }
                names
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
            Key::Folder(kind, _) => {
                let front = to_hex(p.folder);
                let shade = if p.is_dark() { p.background } else { iced::Color::BLACK };
                let back = to_hex(mix(p.folder, shade, 0.32));
                let ink = to_hex(mix(p.folder, shade, 0.62));
                let glyph = kind.map_or(String::new(), |k| {
                    format!(
                        r##"<path fill="{ink}" transform="translate(21.200 27) scale(.9)" d="{}"/>"##,
                        symbol_path(k, true)
                    )
                });
                format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path fill="{back}" d="M4 18a8 8 0 0 1 8-8h10.500a8 8 0 0 1 5.700 2.400L31 15h21a8 8 0 0 1 8 8v20H4z"/><rect fill="{front}" x="4" y="21" width="56" height="34" rx="8"/>{glyph}</svg>"##
                )
            }
            _ => {
                let cat = match key {
                    Key::File(cat) => *cat,
                    Key::Mime(mime) => category(mime),
                    Key::Folder(..) => Category::Other,
                };
                let (glyph, tint) = match cat {
                    Category::Image => ("pictures", p.accent),
                    Category::Video => ("videos", p.danger),
                    Category::Audio => ("music", mix(p.accent, p.danger, 0.5)),
                    Category::Archive => ("archive", mix(p.folder, p.danger, 0.4)),
                    Category::Document => ("documents", p.danger),
                    Category::Code => ("projects", p.folder),
                    Category::Font => ("font", p.accent),
                    Category::Program => ("terminal", p.accent),
                    Category::Text | Category::Other => ("text", p.muted),
                };
                let base = if p.is_dark() { mix(p.surface, p.text, 0.08) } else { mix(p.surface, p.text, 0.04) };
                let paper = mix(base, tint, 0.16);
                let fold = mix(base, tint, 0.45);
                let glyph = if cat == Category::Other {
                    String::new()
                } else {
                    format!(
                        r##"<path fill="{}" transform="translate(18.800 25) scale(1.1)" d="{}"/>"##,
                        to_hex(tint),
                        symbol_path(glyph, true)
                    )
                };
                format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path fill="{}" d="M10 13a8 8 0 0 1 8-8h20l16 16v30a8 8 0 0 1-8 8H18a8 8 0 0 1-8-8z"/><path fill="{}" d="M38 5l16 16H43a5 5 0 0 1-5-5z"/>{glyph}</svg>"##,
                    to_hex(paper),
                    to_hex(fold)
                )
            }
        };
        Icon::Svg(svg::Handle::from_memory(text.into_bytes()))
    }
}

/// What icon themes call the folders with our pictures. Most follow Papirus.
fn theme_names(glyph: &str) -> &'static [&'static str] {
    match glyph {
        "home" => &["user-home"],
        "desktop" => &["user-desktop"],
        "trash" => &["user-trash"],
        "downloads" | "download" => &["folder-download", "folder-downloads"],
        "pictures" | "photo_library" | "wallpaper" => &["folder-pictures", "folder-image"],
        "photo_camera" => &["folder-photo", "folder-pictures"],
        "videos" | "theaters" | "live_tv" | "movie_edit" | "video_camera_back" => &["folder-videos", "folder-video"],
        "headphones" | "graphic_eq" | "queue_music" | "piano" => &["folder-sound", "folder-music"],
        "projects" => &["folder-projects", "folder-development"],
        "code" | "data_object" | "function" | "api" => &["folder-code", "folder-development"],
        "terminal" => &["folder-script"],
        "archive" => &["folder-tar", "folder-archive"],
        "backup_table" => &["folder-backup"],
        "star" => &["folder-favorites"],
        "lock" | "key" | "security" => &["folder-locked", "folder-private"],
        "sports_esports" => &["folder-games"],
        "auto_stories" | "local_library" => &["folder-books", "folder-book"],
        "import_contacts" => &["folder-comic"],
        "edit_note" => &["folder-notes"],
        "checklist" => &["folder-tasks"],
        "text" | "article" => &["folder-text", "folder-txt"],
        "settings" => &["folder-config"],
        "cached" | "hourglass_empty" => &["folder-temp"],
        "package_2" | "layers" => &["folder-packages", "folder-libraries"],
        "hub" | "lan" | "server" => &["folder-network", "folder-remote"],
        "public" => &["folder-publicshare", "folder-public"],
        "globe" => &["folder-html"],
        "design_services" | "brush" => &["folder-design", "folder-drawing"],
        "view_in_ar" | "deployed_code" => &["folder-3d", "folder-print"],
        "save" => &["folder-saves"],
        "person" => &["folder-user"],
        "openjdk" => &["folder-java"],
        "nodedotjs" => &["folder-node", "folder-nodejs"],
        "cplusplus" => &["folder-cpp"],
        "neovim" | "vim" => &["folder-vim"],
        "googledrive" => &["folder-google-drive"],
        "apple" => &["folder-apple", "folder-mac"],
        "gnome" => &["folder-gnome"],
        _ => &[],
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
