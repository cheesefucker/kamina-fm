mod app;
mod apps;
mod builtin_themes;
mod clip;
mod config;
mod entry;
mod geometry;
mod hit;
mod icons;
mod keys;
mod ops;
mod places;
mod theme;
mod thumbs;
#[cfg(test)]
mod ui_tests;
mod view;

use config::{AutoBool, Config};
use entry::Location;
use iced::{Font, Size, window};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static FONT: OnceLock<Font> = OnceLock::new();

pub fn font() -> Font {
    FONT.get().copied().unwrap_or(Font::DEFAULT)
}

const HELP: &str = "\
Kamina, a light and themeable file manager

Usage: kamina [PATH]

  PATH             A folder to open, or a file to show in its folder
  --list-themes    Print the names of all themes
  --list-actions   Print actions for the [keys] section with their shortcuts
  -h, --help       Print this help
  -V, --version    Print the version

Settings live in ~/.config/kamina/config.toml";

/// Tiling compositors draw no title bars, so the app should not draw one either.
fn decorations(setting: &AutoBool) -> bool {
    match setting {
        AutoBool::Set(on) => *on,
        AutoBool::Auto(_) => {
            let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
            !["hyprland", "sway", "niri", "river", "i3", "bspwm", "dwl", "qtile"].iter().any(|d| desktop.contains(d))
        }
    }
}

/// The configured font, or the interface font fontconfig likes best.
fn font_family(setting: &str) -> Option<String> {
    if !setting.trim().is_empty() {
        return Some(setting.trim().to_string());
    }
    let found = std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", "Adwaita Sans,Inter,Cantarell,sans-serif"])
        .output()
        .ok()?;
    String::from_utf8(found.stdout).ok().filter(|name| !name.is_empty())
}

fn start_location(arg: Option<&str>) -> (Location, Option<PathBuf>) {
    let base = std::env::current_dir().unwrap_or_else(|_| places::home());
    let Some(arg) = arg else { return (Location::Dir(places::home()), None) };
    if arg.starts_with("trash:") {
        return (Location::Trash, None);
    }
    let path = match places::from_uri(arg) {
        Some(path) => path,
        None => base.join(arg),
    };
    let path = places::normalize(&path);
    match path.parent() {
        Some(parent) if path.is_file() => (Location::Dir(parent.to_path_buf()), Some(path.clone())),
        _ => (Location::Dir(path), None),
    }
}

fn main() -> iced::Result {
    let arg = std::env::args().nth(1);
    let config_dir = config::dir();
    match arg.as_deref() {
        Some("-h" | "--help") => {
            println!("{HELP}");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("kamina {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--list-themes") => {
            let (themes, errors) = theme::load_all(&config_dir.join("themes"));
            for theme in themes {
                println!("{:24} {}", theme.id, theme.name);
            }
            for error in errors {
                eprintln!("{error}");
            }
            return Ok(());
        }
        Some("--list-actions") => {
            for (_, id, title, _, keys) in keys::ACTIONS {
                println!("{id:20} {:28} {}", title, keys.join(", "));
            }
            return Ok(());
        }
        Some(flag) if flag.starts_with('-') && !Path::new(flag).exists() => {
            eprintln!("Unknown option {flag}\n\n{HELP}");
            std::process::exit(2);
        }
        _ => {}
    }

    let config = Config::load(&config_dir.join("config.toml")).unwrap_or_default();
    if std::env::var_os("ICED_BACKEND").is_none() {
        let backend = match config.window.renderer.as_str() {
            "gpu" => Some("wgpu"),
            "software" => Some("tiny-skia"),
            _ => None,
        };
        if let Some(backend) = backend {
            // Safe: no other thread has been started yet.
            unsafe { std::env::set_var("ICED_BACKEND", backend) };
        }
    }
    if let Some(family) = font_family(&config.font.family) {
        let _ = FONT.set(Font::with_name(Box::leak(family.into_boxed_str())));
    }

    let (location, select) = start_location(arg.as_deref());
    iced::application(
        move || app::App::new(config_dir.clone(), location.clone(), select.clone()),
        app::App::update,
        view::view,
    )
    .title(app::App::title)
    .subscription(app::App::subscription)
    .theme(app::App::theme)
    .style(|app, _| iced::theme::Style {
        background_color: iced::Color::TRANSPARENT,
        text_color: app.palette.text,
    })
    .settings(iced::Settings {
        id: Some("kamina".into()),
        default_font: font(),
        default_text_size: config.font.size.into(),
        ..Default::default()
    })
    .window(window::Settings {
        size: Size::new(config.window.width, config.window.height),
        min_size: Some(Size::new(360.0, 240.0)),
        transparent: true,
        decorations: decorations(&config.window.decorations),
        platform_specific: window::settings::PlatformSpecific {
            application_id: "kamina".into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .run()
}
