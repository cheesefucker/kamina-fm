mod app;
mod apps;
mod archive;
mod builtin_themes;
mod chooser;
mod clip;
mod config;
mod dnd;
mod entry;
mod folders;
mod frame;
mod geometry;
mod git;
mod grain;
mod hit;
mod i18n;
mod icons;
mod keys;
mod motion;
mod ops;
mod places;
mod preview;
mod rename;
mod service;
mod shell;
mod state;
mod symbols;
mod theme;
mod thumbs;
mod touch;
mod usage;
#[cfg(test)]
mod touch_tests;
#[cfg(test)]
mod ui_tests;
mod view;
#[cfg(test)]
mod wayland_tests;
mod x11;

use config::{AutoBool, Config};
use entry::Location;
use iced::{Font, Size, font::Weight, window};
use std::path::Path;
use std::sync::OnceLock;

static FONT: OnceLock<Font> = OnceLock::new();

pub fn font() -> Font {
    #[cfg(test)]
    if let Ok(family) = std::env::var("KAMINA_FONT") {
        return *FONT.get_or_init(|| {
            configured_font(&config::Font { family, weight: "medium".into(), ..Default::default() }).unwrap_or_default()
        });
    }
    FONT.get().copied().unwrap_or(Font::DEFAULT)
}

const HELP: &str = "\
Kamina, a light and themeable file manager

Usage: kamina [PATH]

  PATH             A folder to open, or a file to show in its folder
  --select PATH…   Show files in their folder and select them
  --properties PATH…
                   The same, with their properties open
  --set-default    Open folders, show downloads and choose files with Kamina
  --unset-default  Leave showing and choosing files to other programs again
  --service        Serve other programs over D-Bus; started by the system when needed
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

/// The first of `weights` that is installed as its own face. The text engine does not
/// synthesize weights or find them in variable fonts, it switches to another font instead.
pub fn face(family: &'static str, weights: &[Weight]) -> Option<Font> {
    let mut system = iced::advanced::graphics::text::font_system().write().ok()?;
    let db = system.raw().db();
    weights.iter().copied().find_map(|weight| {
        let number = match weight {
            Weight::Medium => 500,
            Weight::Semibold => 600,
            Weight::Bold => 700,
            _ => 400,
        };
        db.faces()
            .any(|f| f.weight.0 == number && f.families.iter().any(|(name, _)| name == family))
            .then_some(Font { weight, ..Font::with_name(family) })
    })
}

fn configured_font(setting: &config::Font) -> Option<Font> {
    let family: &'static str = Box::leak(font_family(&setting.family)?.into_boxed_str());
    let weights: &[Weight] = match setting.weight.as_str() {
        "medium" => &[Weight::Medium],
        "semibold" => &[Weight::Semibold, Weight::Bold, Weight::Medium],
        "bold" => &[Weight::Bold, Weight::Semibold, Weight::Medium],
        _ => &[],
    };
    Some(face(family, weights).unwrap_or(Font::with_name(family)))
}

/// Where to start: `show` selects even folders in their parent.
fn start_with(args: &[String], show: bool) -> app::Start {
    let base = std::env::current_dir().unwrap_or_else(|_| places::home());
    let mut start = app::Start::default();
    for arg in args {
        if arg.starts_with("trash:") {
            return app::Start { location: Some(Location::Trash), ..Default::default() };
        }
        if arg.starts_with("recent:") {
            return app::Start { location: Some(Location::Recent), ..Default::default() };
        }
        let path = places::from_uri(arg).unwrap_or_else(|| base.join(arg));
        let path = places::normalize(&path);
        let folder = match path.parent() {
            Some(parent) if show || path.is_file() => {
                start.select.push(path.clone());
                parent.to_path_buf()
            }
            _ => path,
        };
        start.location.get_or_insert(Location::Dir(folder));
    }
    start
}

fn main() -> iced::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = args.first();
    let config_dir = config::dir();
    let mut start = None;
    match arg.map(String::as_str) {
        Some("-h" | "--help") => {
            println!("{HELP}");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("kamina {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--list-themes") => {
            let (themes, errors) = theme::available(&config_dir.join("themes"));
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
        Some("--service") => {
            if let Err(error) = service::run() {
                eprintln!("{error}");
                std::process::exit(1);
            }
            return Ok(());
        }
        Some(flag @ ("--set-default" | "--unset-default")) => {
            if let Err(error) = service::set_default(flag == "--set-default") {
                eprintln!("{error}");
                std::process::exit(1);
            }
            return Ok(());
        }
        Some(flag @ ("--select" | "--properties")) => {
            start = Some(app::Start { properties: flag == "--properties", ..start_with(&args[1..], true) });
        }
        Some("--choose") => {
            let request = std::env::var(chooser::REQUEST).ok().and_then(|r| serde_json::from_str(&r).ok());
            start = Some(app::Start { chooser: Some(request.unwrap_or_default()), ..Default::default() });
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
    if let Some(font) = configured_font(&config.font) {
        let _ = FONT.set(font);
    }

    let start = start.unwrap_or_else(|| start_with(&args, false));
    let choosing = start.chooser.is_some();
    let id = if choosing { "kamina-chooser" } else { "kamina" };
    iced::application(
        move || app::App::new(config_dir.clone(), start.clone()),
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
        id: Some(id.into()),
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
            application_id: id.into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .run()
}
