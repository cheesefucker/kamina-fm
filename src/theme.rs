use crate::builtin_themes::BUILTIN;
use iced::Color;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    pub id: String,
    pub name: String,
    pub background: Color,
    pub sidebar: Color,
    pub surface: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub folder: Color,
    pub danger: Color,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ThemeFile {
    name: Option<String>,
    inherits: Option<String>,
    #[serde(default)]
    colors: BTreeMap<String, String>,
}

pub fn parse_hex(text: &str) -> Option<Color> {
    let hex = text.trim().strip_prefix('#')?;
    if !hex.is_ascii() {
        return None;
    }
    let full: String = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 => hex.to_string(),
        _ => return None,
    };
    let n = u32::from_str_radix(&full, 16).ok()?;
    Some(Color::from_rgb8((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

pub fn to_hex(c: Color) -> String {
    let [r, g, b, _] = c.into_rgba8();
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    }
}

pub fn alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

impl Palette {
    pub fn is_dark(&self) -> bool {
        let c = self.background;
        0.299 * c.r + 0.587 * c.g + 0.114 * c.b < 0.5
    }

    pub fn hover(&self) -> Color {
        alpha(self.text, 0.07)
    }

    pub fn pressed(&self) -> Color {
        alpha(self.text, 0.13)
    }

    pub fn border(&self) -> Color {
        alpha(self.text, if self.is_dark() { 0.09 } else { 0.13 })
    }

    pub fn selection(&self) -> Color {
        alpha(self.accent, if self.is_dark() { 0.28 } else { 0.22 })
    }

    /// Text and symbols on the selection color.
    pub fn on_selection(&self) -> Color {
        mix(self.text, self.accent, if self.is_dark() { 0.3 } else { 0.0 })
    }

    pub fn iced(&self) -> iced::Theme {
        iced::Theme::custom(
            self.name.clone(),
            iced::theme::Palette {
                background: self.background,
                text: self.text,
                primary: self.accent,
                success: self.accent,
                warning: self.danger,
                danger: self.danger,
            },
        )
    }

    fn slot(&mut self, key: &str) -> Option<&mut Color> {
        Some(match key {
            "background" => &mut self.background,
            "sidebar" => &mut self.sidebar,
            "surface" => &mut self.surface,
            "text" => &mut self.text,
            "muted" => &mut self.muted,
            "accent" => &mut self.accent,
            "on_accent" => &mut self.on_accent,
            "folder" => &mut self.folder,
            "danger" => &mut self.danger,
            _ => return None,
        })
    }
}

fn blank() -> Palette {
    let c = Color::from_rgb8;
    Palette {
        id: String::new(),
        name: String::new(),
        background: c(0x1d, 0x1d, 0x20),
        sidebar: c(0x2e, 0x2e, 0x32),
        surface: c(0x36, 0x36, 0x3a),
        text: Color::WHITE,
        muted: c(0xa5, 0xa5, 0xa8),
        accent: c(0x35, 0x84, 0xe4),
        on_accent: Color::WHITE,
        folder: c(0x62, 0xa0, 0xea),
        danger: c(0xff, 0x7b, 0x63),
    }
}

/// The colors Caelestia Shell currently uses, kept in this file.
pub fn caelestia_file() -> PathBuf {
    crate::places::xdg("XDG_STATE_HOME", ".local/state").join("caelestia/scheme.json")
}

fn caelestia(text: &str) -> Option<Palette> {
    let scheme: serde_json::Value = serde_json::from_str(text).ok()?;
    let color = |key: &str| parse_hex(&format!("#{}", scheme["colours"][key].as_str()?));
    Some(Palette {
        id: "caelestia".into(),
        name: "Caelestia".into(),
        background: color("surface")?,
        sidebar: color("surfaceContainer")?,
        surface: color("surfaceContainerHigh")?,
        text: color("onSurface")?,
        muted: color("onSurfaceVariant")?,
        accent: color("primary")?,
        on_accent: color("onPrimary")?,
        folder: color("primary")?,
        danger: color("error")?,
    })
}

/// All themes, with the one of Caelestia Shell if it is there and no file replaces it.
pub fn available(dir: &Path) -> (Vec<Palette>, Vec<String>) {
    let (mut themes, errors) = load_all(dir);
    if !themes.iter().any(|t| t.id == "caelestia")
        && let Some(theme) = std::fs::read_to_string(caelestia_file()).ok().and_then(|text| caelestia(&text))
    {
        themes.push(theme);
    }
    (themes, errors)
}

/// Loads the bundled themes plus every `*.toml` in `dir`.
/// User files override bundled themes with the same id and may inherit from any theme.
pub fn load_all(dir: &Path) -> (Vec<Palette>, Vec<String>) {
    let mut errors = Vec::new();
    let mut files: Vec<(String, ThemeFile, bool)> = BUILTIN
        .iter()
        .map(|(id, text)| {
            let file = toml::from_str(text).expect("bundled theme is valid");
            (id.to_string(), file, false)
        })
        .collect();

    if let Ok(read) = std::fs::read_dir(dir) {
        let mut paths: Vec<_> = read.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.extension().is_none_or(|e| e != "toml") {
                continue;
            }
            let id = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let parsed = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|t| toml::from_str(&t).map_err(|e| e.message().to_string()));
            match parsed {
                Ok(file) => files.push((id, file, true)),
                Err(e) => errors.push(format!("Theme {id}: {e}")),
            }
        }
    }

    let mut out: Vec<Palette> = Vec::new();
    for index in 0..files.len() {
        let (id, file, user) = &files[index];
        let mut palette = resolve(&files, index, 0, &mut errors);
        palette.id = id.clone();
        palette.name = file.name.clone().unwrap_or_else(|| id.clone());
        match out.iter().position(|p| p.id == *id) {
            Some(at) if *user => out[at] = palette,
            _ => out.push(palette),
        }
    }
    (out, errors)
}

fn resolve(
    files: &[(String, ThemeFile, bool)],
    index: usize,
    depth: usize,
    errors: &mut Vec<String>,
) -> Palette {
    let (id, file, _) = &files[index];
    let mut palette = blank();
    if let Some(parent) = &file.inherits {
        let found = files
            .iter()
            .enumerate()
            .rev()
            .find(|(i, (pid, _, _))| pid == parent && *i != index);
        match found {
            Some((at, _)) if depth < 8 => palette = resolve(files, at, depth + 1, errors),
            _ => errors.push(format!("Theme {id}: cannot inherit from '{parent}'")),
        }
    }
    for (key, text) in &file.colors {
        match (palette.slot(key), parse_hex(text)) {
            (Some(slot), Some(color)) => *slot = color,
            (None, _) => errors.push(format!("Theme {id}: unknown color '{key}'")),
            (_, None) => errors.push(format!("Theme {id}: bad color '{text}' for '{key}'")),
        }
    }
    if !file.colors.contains_key("folder") && file.inherits.is_none() {
        palette.folder = palette.accent;
    }
    palette
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_themes_are_complete() {
        let (themes, errors) = load_all(Path::new("/nonexistent"));
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(themes.len(), BUILTIN.len());
    }

    #[test]
    fn reads_the_caelestia_scheme() {
        let names = [
            "surface", "surfaceContainer", "surfaceContainerHigh", "onSurface", "onSurfaceVariant", "onPrimary",
            "error",
        ];
        let colors: Vec<_> = names.iter().map(|name| format!("\"{name}\": \"100d11\"")).collect();
        let text = format!("{{\"colours\": {{{}, \"primary\": \"dbbce5\"}}}}", colors.join(", "));
        let theme = caelestia(&text).unwrap();
        assert_eq!((to_hex(theme.accent), to_hex(theme.background)), ("#dbbce5".into(), "#100d11".into()));
        assert!(caelestia("{\"colours\": {}}").is_none() && caelestia("{").is_none());
    }

    #[test]
    fn user_theme_inherits_and_overrides() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("mine.toml"),
            "name = \"Mine\"\ninherits = \"nord\"\n[colors]\naccent = \"#f00\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("loop.toml"), "inherits = \"loop\"").unwrap();
        std::fs::write(dir.path().join("bad.toml"), "[colors]\naccent = \"#zz€\"").unwrap();
        let (themes, errors) = load_all(dir.path());
        let nord = themes.iter().find(|t| t.id == "nord").unwrap();
        let mine = themes.iter().find(|t| t.id == "mine").unwrap();
        assert_eq!(mine.background, nord.background);
        assert_eq!(to_hex(mine.accent), "#ff0000");
        assert_eq!(errors.len(), 2, "{errors:?}");
    }
}
