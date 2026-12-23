use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const DEFAULT: &str = include_str!("../assets/config.toml");

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: String,
    pub icon_theme: String,
    pub terminal: String,
    pub language: String,
    pub animations: bool,
    pub window: Window,
    pub font: Font,
    pub view: View,
    pub sidebar: Sidebar,
    pub keys: BTreeMap<String, OneOrMany>,
    pub commands: Vec<Command>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Window {
    pub width: f32,
    pub height: f32,
    pub opacity: f32,
    pub sidebar_opacity: f32,
    pub decorations: AutoBool,
    pub touch: AutoBool,
    pub renderer: String,
    pub restore_tabs: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum AutoBool {
    Set(bool),
    Auto(serde::de::IgnoredAny),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Font {
    pub family: String,
    pub weight: String,
    pub size: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Grid,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    Name,
    Size,
    Type,
    Modified,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct View {
    pub mode: Mode,
    pub icon_size: f32,
    pub show_hidden: bool,
    pub sort: Sort,
    pub descending: bool,
    pub folders_first: bool,
    pub thumbnails: bool,
    pub single_click: bool,
    pub recursive_search: bool,
    pub git: bool,
    pub folder_icons: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Sidebar {
    pub show: bool,
    pub width: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    pub fn list(&self) -> Vec<String> {
        match self {
            Self::One(s) => vec![s.clone()],
            Self::Many(v) => v.clone(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Command {
    pub name: String,
    pub run: String,
    pub key: Option<OneOrMany>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "adwaita-dark".into(),
            icon_theme: "kamina".into(),
            terminal: "auto".into(),
            language: "auto".into(),
            animations: true,
            window: Window::default(),
            font: Font::default(),
            view: View::default(),
            sidebar: Sidebar::default(),
            keys: BTreeMap::new(),
            commands: Vec::new(),
        }
    }
}

impl Default for Window {
    fn default() -> Self {
        Self {
            width: 1100.0,
            height: 720.0,
            opacity: 1.0,
            sidebar_opacity: 1.0,
            decorations: AutoBool::Auto(serde::de::IgnoredAny),
            touch: AutoBool::Auto(serde::de::IgnoredAny),
            renderer: "auto".into(),
            restore_tabs: false,
        }
    }
}

impl Default for Font {
    fn default() -> Self {
        Self { family: String::new(), weight: "normal".into(), size: 14.0 }
    }
}

impl Default for View {
    fn default() -> Self {
        Self {
            mode: Mode::Grid,
            icon_size: 72.0,
            show_hidden: false,
            sort: Sort::Name,
            descending: false,
            folders_first: true,
            thumbnails: true,
            single_click: false,
            recursive_search: false,
            git: true,
            folder_icons: true,
        }
    }
}

impl Default for Sidebar {
    fn default() -> Self {
        Self { show: true, width: 230.0 }
    }
}

pub const ICON_MIN: f32 = 32.0;
pub const ICON_MAX: f32 = 256.0;

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut config: Self = toml::from_str(text).map_err(|e| {
            let line = e.span().map(|s| text[..s.start].lines().count().max(1));
            match line {
                Some(n) => format!("config.toml, line {n}: {}", e.message()),
                None => format!("config.toml: {}", e.message()),
            }
        })?;
        let clamp = |v: f32, lo: f32, hi: f32, fallback: f32| {
            if v.is_finite() { v.clamp(lo, hi) } else { fallback }
        };
        let w = &mut config.window;
        w.opacity = clamp(w.opacity, 0.0, 1.0, 1.0);
        w.sidebar_opacity = clamp(w.sidebar_opacity, 0.0, 1.0, 1.0);
        w.width = clamp(w.width, 360.0, 10000.0, 1100.0);
        w.height = clamp(w.height, 240.0, 10000.0, 720.0);
        config.font.size = clamp(config.font.size, 8.0, 32.0, 14.0);
        config.view.icon_size = clamp(config.view.icon_size, ICON_MIN, ICON_MAX, 72.0);
        config.sidebar.width = clamp(config.sidebar.width, 140.0, 500.0, 230.0);
        Ok(config)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("config.toml: {e}")),
        }
    }
}

pub fn dir() -> PathBuf {
    crate::places::xdg("XDG_CONFIG_HOME", ".config").join("kamina")
}

/// Creates the configuration folder with a commented default config on first start.
pub fn ensure(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir.join("themes"))?;
    let file = dir.join("config.toml");
    if std::fs::symlink_metadata(&file).is_err() {
        std::fs::write(file, DEFAULT)?;
    }
    Ok(())
}

/// Changes one key and keeps the comments and layout of the file.
pub fn set(path: &Path, section: &str, key: &str, item: toml_edit::Value) -> Result<(), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DEFAULT.to_string(),
        Err(e) => return Err(e.to_string()),
    };
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("config.toml: {e}"))?;
    let table = if section.is_empty() {
        doc.as_table_mut()
    } else {
        doc.entry(section)
            .or_insert(toml_edit::table())
            .as_table_mut()
            .ok_or_else(|| format!("config.toml: [{section}] is not a table"))?
    };
    match table.get_mut(key).and_then(|i| i.as_value_mut()) {
        Some(old) => {
            let decor = old.decor().clone();
            *old = item;
            *old.decor_mut() = decor;
        }
        None => {
            table.insert(key, toml_edit::Item::Value(item));
        }
    }
    std::fs::write(path, doc.to_string()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_matches_defaults() {
        let config = Config::parse(DEFAULT).unwrap();
        assert_eq!(format!("{config:?}"), format!("{:?}", Config::default()));
    }

    #[test]
    fn set_keeps_comments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "theme = \"nord\" # mine\n\n[window]\nopacity = 1.0\n").unwrap();
        set(&path, "", "theme", "dracula".into()).unwrap();
        set(&path, "window", "opacity", 0.5.into()).unwrap();
        set(&path, "view", "mode", "list".into()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("theme = \"dracula\" # mine"), "{text}");
        let config = Config::parse(&text).unwrap();
        assert_eq!(config.window.opacity, 0.5);
        assert_eq!(config.view.mode, Mode::List);
    }

    #[test]
    fn errors_name_the_line() {
        let error = Config::parse("theme = \"a\"\n[view]\nmode = \"x\"\n").unwrap_err();
        assert!(error.contains("line 3") || error.contains("line 2"), "{error}");
    }
}
