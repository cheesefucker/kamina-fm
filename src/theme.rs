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
    /// Draws lines around things instead of filling them, as chili-shell does.
    pub lines: bool,
    /// Puts the texture of the panels of chili-shell on the background.
    pub grain: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ThemeFile {
    name: Option<String>,
    inherits: Option<String>,
    lines: Option<bool>,
    grain: Option<bool>,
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
        if self.lines { self.surface } else { alpha(self.text, 0.07) }
    }

    pub fn pressed(&self) -> Color {
        if self.lines { mix(self.surface, self.folder, 0.25) } else { alpha(self.text, 0.13) }
    }

    pub fn border(&self) -> Color {
        if self.lines {
            return mix(self.background, self.text, 0.17);
        }
        alpha(self.text, if self.is_dark() { 0.09 } else { 0.13 })
    }

    pub fn selection(&self) -> Color {
        if self.lines {
            return mix(self.background, self.folder, 0.6);
        }
        alpha(self.accent, if self.is_dark() { 0.28 } else { 0.22 })
    }

    /// Text and symbols on the selection color.
    pub fn on_selection(&self) -> Color {
        if self.lines {
            return self.text;
        }
        mix(self.text, self.accent, if self.is_dark() { 0.3 } else { 0.0 })
    }

    /// The corners of buttons and fields.
    pub fn round(&self, radius: f32) -> f32 {
        if self.lines { radius.min(8.0) } else { radius }
    }

    /// The corners of panels.
    pub fn corner(&self, radius: f32) -> f32 {
        if self.lines { radius.min(14.0) } else { radius }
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
        lines: false,
        grain: false,
    }
}

/// The colors chili-shell draws with now and gives to other programs, kept in this file.
pub fn chili_file() -> PathBuf {
    crate::places::xdg("XDG_STATE_HOME", ".local/state").join("chili-shell/programs.json")
}

fn chili(text: &str) -> Option<Palette> {
    let scheme: serde_json::Value = serde_json::from_str(text).ok()?;
    let color = |key: &str| parse_hex(&format!("#{}", scheme["colours"][key].as_str()?));
    Some(Palette {
        id: "chili".into(),
        name: "Chili".into(),
        background: color("surface")?,
        sidebar: color("surfaceContainer").or_else(|| color("surface"))?,
        surface: color("surfaceBright")?,
        text: color("onSurface")?,
        // Older shells have no quiet color without a hue.
        muted: color("muted").or_else(|| color("onSurfaceVariant"))?,
        accent: color("primary")?,
        on_accent: color("onPrimary")?,
        folder: color("secondary")?,
        danger: color("error")?,
        lines: true,
        grain: true,
    })
}

/// The theme that a name in the settings means. "auto" is the one of chili-shell, where it is there.
/// "caelestia" was the theme of a shell that is not supported any more.
pub fn find<'a>(themes: &'a [Palette], id: &str) -> Option<&'a Palette> {
    let named = |id: &str| themes.iter().find(|t| t.id == id);
    match id {
        "auto" => named("chili").or_else(|| named("adwaita-dark")),
        "caelestia" => named(id).or_else(|| find(themes, "auto")),
        _ => named(id),
    }
}

/// Whether a theme may come from chili-shell.
pub fn follows_shell(id: &str) -> bool {
    matches!(id, "auto" | "chili" | "caelestia")
}

/// All themes, with the one of chili-shell if it is there.
/// The file `chili.toml` is written by chili-shell itself, so the colors it has now go first,
/// and the file tells whether there are lines and a grain.
pub fn available(dir: &Path) -> (Vec<Palette>, Vec<String>) {
    let (mut themes, errors) = load_all(dir);
    let theme = std::fs::read_to_string(chili_file()).ok().and_then(|text| chili(&text));
    match (themes.iter_mut().find(|t| t.id == "chili"), theme) {
        (Some(old), Some(theme)) => *old = Palette { lines: old.lines, grain: old.grain, ..theme },
        (None, Some(theme)) => themes.push(theme),
        (_, None) => {}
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
    if let Some(lines) = file.lines {
        palette.lines = lines;
    }
    if let Some(grain) = file.grain {
        palette.grain = grain;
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
        assert!(themes.iter().all(|t| !t.grain && !t.lines));
        assert_eq!(themes.len(), BUILTIN.len());
    }

    #[test]
    fn reads_the_colors_of_chili_shell() {
        let names = ["surface", "surfaceBright", "onSurface", "onSurfaceVariant", "onPrimary", "secondary", "error"];
        let colors: Vec<_> = names.iter().map(|name| format!("\"{name}\": \"0b0b0c\"")).collect();
        let text = format!("{{\"colours\": {{{}, \"primary\": \"ff8073\"}}}}", colors.join(", "));
        let theme = chili(&text).unwrap();
        assert_eq!((to_hex(theme.accent), to_hex(theme.background)), ("#ff8073".into(), "#0b0b0c".into()));
        assert!(theme.lines && theme.grain && theme.round(1000.0) == 8.0);
        assert_eq!(to_hex(theme.muted), "#0b0b0c");
        let newer = text.replacen("{\"surface\"", "{\"muted\": \"9695a3\", \"surface\"", 1);
        assert_eq!(to_hex(chili(&newer).unwrap().muted), "#9695a3");
        assert!(chili("{\"colours\": {}}").is_none() && chili("{").is_none());
    }

    #[test]
    fn the_shell_is_followed_by_itself() {
        let (mut themes, _) = load_all(Path::new("/nonexistent"));
        for id in ["auto", "caelestia"] {
            assert_eq!(find(&themes, id).unwrap().id, "adwaita-dark");
        }
        themes.push(Palette { id: "chili".into(), ..blank() });
        for id in ["auto", "caelestia", "chili"] {
            assert_eq!(find(&themes, id).unwrap().id, "chili");
        }
        assert_eq!(find(&themes, "nord").unwrap().id, "nord");
        assert!(find(&themes, "nothing").is_none());
    }

    #[test]
    fn user_theme_inherits_and_overrides() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("mine.toml"),
            "name = \"Mine\"\ninherits = \"nord\"\nlines = true\ngrain = true\n[colors]\naccent = \"#f00\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("loop.toml"), "inherits = \"loop\"").unwrap();
        std::fs::write(dir.path().join("bad.toml"), "[colors]\naccent = \"#zz€\"").unwrap();
        let (themes, errors) = load_all(dir.path());
        let nord = themes.iter().find(|t| t.id == "nord").unwrap();
        let mine = themes.iter().find(|t| t.id == "mine").unwrap();
        assert_eq!(mine.background, nord.background);
        assert_eq!(to_hex(mine.accent), "#ff0000");
        assert!(mine.lines && mine.grain && !nord.lines && !nord.grain);
        assert_eq!(errors.len(), 2, "{errors:?}");
    }
}
