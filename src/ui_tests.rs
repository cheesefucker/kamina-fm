use crate::app::{App, Dialog, Drag, HEADER, Message, Start, listen};
use crate::config::Mode;
use crate::entry::{self, Location};
use crate::keys::Action;
use crate::view::view;
use iced::advanced::mouse::Button;
use iced::keyboard::{self, Key, Modifiers, key::Code, key::Named, key::Physical};
use iced::{Event, Point, Size, event, mouse, window};
use iced::advanced::renderer::Headless;
use iced_test::Simulator;
use iced_test::runtime::{UserInterface, user_interface};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) struct Ui {
    pub(crate) app: App,
    pub(crate) root: PathBuf,
    pub(crate) cursor: Point,
    /// What the widgets remember, as in a window.
    cache: user_interface::Cache,
    renderer: iced::Renderer,
    _temp: tempfile::TempDir,
    runtime: tokio::runtime::Runtime,
}

impl Ui {
    pub(crate) fn new(config: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let config_dir = temp.path().join("config");
        fs::create_dir_all(&config_dir).unwrap();
        fs::write(config_dir.join("config.toml"), format!("animations = false\n{config}")).unwrap();
        let root = temp.path().join("Demo");
        for dir in ["Documents", "Music", "Projects", ".hidden"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in [
            "budget.ods", "main.rs", "notes.txt", "song.mp3", "photo.png", "trailer.mp4", "backup.tar.gz",
            "manual.pdf", "A really long file name that needs two lines and more.docx", "Отчёт за год.odt",
        ] {
            fs::write(root.join(file), file).unwrap();
        }
        std::os::unix::fs::symlink(root.join("Music"), root.join("Link to Music")).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let guard = runtime.enter();
        let (app, _) = App::new(config_dir, Start { location: Some(Location::Dir(root.clone())), ..Default::default() });
        drop(guard);
        let font = iced::Settings::default().default_text_size;
        let renderer = <iced::Renderer as Headless>::new(test_font(), font, None);
        let renderer = iced::futures::executor::block_on(renderer).unwrap();
        let cache = user_interface::Cache::default();
        let mut ui = Self { app, root, cursor: Point::ORIGIN, cache, renderer, _temp: temp, runtime };
        ui.load();
        ui
    }

    pub(crate) fn send(&mut self, message: Message) {
        let guard = self.runtime.enter();
        let before = (self.app.tab().id, self.app.tab().location.clone());
        let _ = self.app.update(message);
        drop(guard);
        if before != (self.app.tab().id, self.app.tab().location.clone()) {
            self.load();
        }
    }

    pub(crate) fn load(&mut self) {
        let (id, location) = (self.app.tab().id, self.app.tab().location.clone());
        let list = match &location {
            Location::Usage(path) => match self.app.usage_here() {
                Some(folder) => crate::usage::list(path, folder),
                None => return,
            },
            _ => entry::list(&location),
        };
        let result = list.map(|l| l.into_iter().map(Arc::new).collect());
        let _ = self.app.loaded(id, &location, result);
    }

    /// Every event meets an interface that already knows what the one before did.
    pub(crate) fn events(&mut self, events: &[Event]) {
        for event in events {
            let cache = std::mem::take(&mut self.cache);
            let mut interface = UserInterface::build(view(&self.app), self.app.size, cache, &mut self.renderer);
            let mut messages = Vec::new();
            let cursor = mouse::Cursor::Available(self.cursor);
            let _ = interface.update(
                std::slice::from_ref(event),
                cursor,
                &mut self.renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            self.cache = interface.into_cache();
            for message in messages {
                self.send(message);
            }
        }
    }

    pub(crate) fn move_to(&mut self, to: Point) {
        self.cursor = to;
        self.events(&[Event::Mouse(mouse::Event::CursorMoved { position: to })]);
    }

    pub(crate) fn click(&mut self, at: Point, button: Button) {
        self.move_to(at);
        self.events(&[
            Event::Mouse(mouse::Event::ButtonPressed(button)),
            Event::Mouse(mouse::Event::ButtonReleased(button)),
        ]);
    }

    pub(crate) fn press(&mut self, key: Key, physical: Code, mods: Modifiers) {
        let text = match &key {
            Key::Character(c) if !mods.control() => Some(c.clone()),
            _ => None,
        };
        self.send(Message::Mods(mods));
        let event = Event::Keyboard(keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Code(physical),
            location: keyboard::Location::Standard,
            modifiers: mods,
            text,
            repeat: false,
        });
        if let Some(message) = listen(event, event::Status::Ignored, window::Id::unique()) {
            self.send(message);
        }
        self.send(Message::Mods(Modifiers::empty()));
    }

    pub(crate) fn named(&mut self, key: Named) {
        self.press(Key::Named(key), Code::F35, Modifiers::empty());
    }

    pub(crate) fn item(&self, name: &str) -> Point {
        let index = self.app.tab().shown.iter().position(|e| e.name == name).unwrap();
        let at = self.app.geometry().rect(index).center();
        let origin = self.app.pane_origin();
        Point::new(origin.x + at.x, origin.y + at.y - self.app.tab().scroll)
    }

    pub(crate) fn selected(&self) -> Vec<String> {
        self.app.selection().iter().map(|e| e.name.clone()).collect()
    }

    pub(crate) fn shot(&mut self, name: &str) {
        let Some(dir) = std::env::var_os("KAMINA_SHOTS") else { return };
        let settings = iced::Settings { default_font: test_font(), ..Default::default() };
        let mut simulator = Simulator::with_size(settings, self.app.size, view(&self.app));
        simulator.point_at(self.cursor);
        let file = Path::new(&dir).join(name);
        assert!(simulator.snapshot(&self.app.theme()).unwrap().matches_image(file).unwrap());
    }
}

pub(crate) fn test_font() -> iced::Font {
    match crate::font() {
        iced::Font::DEFAULT => iced::Font::with_name("Adwaita Sans"),
        font => font,
    }
}

pub(crate) fn wait(what: impl Fn() -> bool) {
    let start = Instant::now();
    while !what() {
        assert!(start.elapsed() < Duration::from_secs(5), "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn clicks_select_and_open() {
    let mut ui = Ui::new("");
    let notes = ui.item("notes.txt");
    ui.click(notes, Button::Left);
    assert_eq!(ui.selected(), ["notes.txt"]);
    ui.send(Message::Mods(Modifiers::CTRL));
    let song = ui.item("song.mp3");
    ui.click(song, Button::Left);
    ui.send(Message::Mods(Modifiers::empty()));
    assert_eq!(ui.selected(), ["notes.txt", "song.mp3"]);
    let music = ui.item("Projects");
    ui.click(music, Button::Left);
    assert_eq!(ui.selected(), ["Projects"]);
    ui.named(Named::Enter);
    assert_eq!(ui.app.title(), "Projects");
    assert!(ui.app.tab().shown.is_empty());
    ui.shot("empty");
    ui.named(Named::Backspace);
    assert_eq!(ui.app.title(), "Demo");
    assert_eq!(ui.selected(), ["Projects"]);
}

#[test]
fn right_click_menu_and_dialogs() {
    let mut ui = Ui::new("[[commands]]\nname = \"Pack\"\nrun = \"zip a.zip {files}\"\nkey = \"ctrl+e\"\n");
    let notes = ui.item("notes.txt");
    ui.click(notes, Button::Right);
    assert_eq!(ui.selected(), ["notes.txt"]);
    assert!(ui.app.menu.is_some());
    ui.shot("menu");
    ui.click(Point::new(5.0, 700.0), Button::Left);
    assert!(ui.app.menu.is_none());
    ui.named(Named::F2);
    ui.shot("rename");
    assert!(ui.app.name_problem("song.mp3").is_some());
    ui.send(Message::DialogText("renamed.txt".into()));
    ui.send(Message::DialogSubmit);
    assert!(ui.root.join("renamed.txt").exists() && !ui.root.join("notes.txt").exists());
    ui.load();
    assert_eq!(ui.selected(), ["renamed.txt"]);
    ui.press(Key::Character("я".into()), Code::KeyZ, Modifiers::CTRL);
    let back = ui.root.join("notes.txt");
    wait(|| back.exists());
    ui.load();
    ui.press(Key::Named(Named::Delete), Code::Delete, Modifiers::SHIFT);
    assert!(ui.app.dialog.is_none());
    ui.app.tab_mut().selected.insert(back.clone());
    ui.press(Key::Named(Named::Delete), Code::Delete, Modifiers::SHIFT);
    assert!(matches!(ui.app.dialog, Some(Dialog::Delete(_))));
    ui.shot("delete");
    ui.named(Named::Escape);
    assert!(ui.app.dialog.is_none() && back.exists());
    ui.send(Message::Act(Action::Properties));
    ui.shot("properties");
}

#[test]
fn typing_searches_and_slash_opens_path() {
    let mut ui = Ui::new("");
    ui.press(Key::Character("s".into()), Code::KeyS, Modifiers::empty());
    ui.press(Key::Character("o".into()), Code::KeyO, Modifiers::empty());
    assert_eq!(ui.app.tab().search.as_deref(), Some("so"));
    assert_eq!(ui.app.tab().shown.len(), 1);
    ui.named(Named::Escape);
    assert!(ui.app.tab().search.is_none());
    ui.press(Key::Character("/".into()), Code::Slash, Modifiers::empty());
    assert_eq!(ui.app.path_edit.as_ref().unwrap().text, "/");
    let typed = format!("{}/Do", ui.root.display());
    ui.send(Message::PathEdit(typed.clone()));
    ui.named(Named::Tab);
    assert_eq!(ui.app.path_edit.as_ref().unwrap().text, format!("{typed}cuments/"));
    ui.send(Message::PathSubmit);
    assert_eq!(ui.app.title(), "Documents");
    ui.press(Key::Character("д".into()), Code::KeyL, Modifiers::CTRL);
    ui.send(Message::PathEdit("../main.rs".into()));
    ui.send(Message::PathSubmit);
    assert_eq!(ui.app.title(), "Demo");
    assert_eq!(ui.selected(), ["main.rs"]);
    ui.press(Key::Character("l".into()), Code::KeyL, Modifiers::CTRL);
    let text = ui.app.path_edit.as_ref().unwrap().text.clone();
    let list = crate::app::complete(&text, Path::new("/"), false);
    assert!(list.len() > 8 && list[0].ends_with("Documents/"), "{list:?}");
    ui.send(Message::Completions { text, list });
    ui.named(Named::ArrowDown);
    ui.shot("path");
    ui.send(Message::PathSubmit);
    assert_eq!(ui.app.title(), "Documents");
    ui.send(Message::PathEdit("/no/such/place".into()));
    ui.send(Message::PathSubmit);
    assert!(ui.app.toast.as_ref().unwrap().error);
    assert_eq!(ui.app.title(), "Documents");
}

/// The simulator forgets widget state between events, so drags go through messages.
#[test]
fn dragging_moves_and_band_selects() {
    use crate::hit::Pointer;
    let mut ui = Ui::new("");
    let local = |ui: &Ui, name: &str| {
        let index = ui.app.tab().shown.iter().position(|e| e.name == name).unwrap();
        ui.app.geometry().rect(index).center()
    };
    let (song, music) = (local(&ui, "song.mp3"), local(&ui, "Music"));
    let press = |at| Message::Pane(Pointer::Press { button: Button::Left, at, window: at, double: false });
    ui.send(press(song));
    ui.send(Message::Pane(Pointer::Move(music)));
    ui.send(Message::Pane(Pointer::Move(music)));
    assert!(matches!(ui.app.drag, Drag::Items { target: Some(_), .. }));
    ui.shot("drag");
    ui.send(Message::Pane(Pointer::Release(music)));
    let moved = ui.root.join("Music/song.mp3");
    wait(|| moved.exists());
    assert!(!ui.root.join("song.mp3").exists());
    ui.load();

    let corner = Point::new(2.0, 2.0);
    ui.send(press(corner));
    ui.send(Message::Pane(Pointer::Move(Point::new(330.0, 100.0))));
    assert!(ui.selected().len() >= 2, "{:?}", ui.selected());
    ui.shot("band");
    ui.send(Message::Pane(Pointer::Release(corner)));
    assert!(matches!(ui.app.drag, Drag::None));
}

#[test]
fn keyboard_navigation_and_custom_keys() {
    let mut ui = Ui::new(
        "[keys]\ncursor-right = [\"right\", \"l\"]\ngo-top = \"g g\"\ntoggle-hidden = \"ctrl+b\"\n",
    );
    ui.press(Key::Character("l".into()), Code::KeyL, Modifiers::empty());
    ui.press(Key::Character("l".into()), Code::KeyL, Modifiers::empty());
    assert_eq!(ui.app.tab().cursor, Some(1));
    ui.press(Key::Named(Named::ArrowRight), Code::ArrowRight, Modifiers::SHIFT);
    assert_eq!(ui.selected().len(), 2);
    ui.named(Named::ArrowDown);
    assert!(ui.app.tab().cursor.unwrap() > 2);
    ui.press(Key::Character("g".into()), Code::KeyG, Modifiers::empty());
    ui.press(Key::Character("g".into()), Code::KeyG, Modifiers::empty());
    assert_eq!(ui.app.tab().cursor, Some(0));
    assert!(ui.app.tab().search.is_none());
    let before = ui.app.tab().shown.len();
    ui.press(Key::Character("b".into()), Code::KeyB, Modifiers::CTRL);
    assert_eq!(ui.app.tab().shown.len(), before + 1);
}

#[test]
fn tabs_and_layout_agree() {
    let mut ui = Ui::new("");
    for mode in [Mode::Grid, Mode::List] {
        ui.app.tab_mut().mode = mode;
        for tabs in 1..3 {
            if ui.app.tabs.len() < tabs {
                ui.send(Message::Act(Action::NewTab));
                ui.app.tab_mut().mode = mode;
            }
            let at = ui.item("main.rs");
            assert!(at.y > HEADER);
            ui.click(at, Button::Left);
            assert_eq!(ui.selected(), ["main.rs"], "{mode:?} with {tabs} tabs");
        }
        if mode == Mode::Grid {
            ui.send(Message::Act(Action::CloseTab));
        }
    }
    assert_eq!(ui.app.tabs.len(), 2);
    ui.shot("list");
}

#[test]
fn broken_config_keeps_working() {
    let mut ui = Ui::new("theme = \"nord\"\n");
    assert_eq!(ui.app.palette.id, "nord");
    let file = ui.app.config_dir.join("config.toml");
    fs::write(&file, "theme = [").unwrap();
    ui.send(Message::ConfigChanged);
    assert_eq!(ui.app.palette.id, "nord");
    assert!(ui.app.toast.as_ref().unwrap().error);
    fs::write(&file, "theme = \"dracula\"\n[window]\nopacity = 0.5\n").unwrap();
    ui.send(Message::ConfigChanged);
    assert_eq!((ui.app.palette.id.as_str(), ui.app.config.window.opacity), ("dracula", 0.5));
    ui.send(Message::SetTheme("gruvbox-dark".into()));
    assert!(fs::read_to_string(&file).unwrap().contains("gruvbox-dark"));
}

#[test]
fn huge_folders_build_few_widgets() {
    let mut ui = Ui::new("");
    let sample = ui.app.tab().entries[0].clone();
    ui.app.tab_mut().entries = (0..100_000)
        .map(|i| {
            let mut entry = (*sample).clone();
            entry.name = format!("file {i}.txt");
            entry.key = entry.name.clone();
            entry.path = ui.root.join(&entry.name);
            Arc::new(entry)
        })
        .collect();
    let start = Instant::now();
    ui.send(Message::SortBy(crate::config::Sort::Name));
    ui.send(Message::SortBy(crate::config::Sort::Name));
    let sorted = start.elapsed() / 2;
    let _ = view(&ui.app);
    let start = Instant::now();
    for _ in 0..20 {
        let _ = view(&ui.app);
    }
    let build = start.elapsed() / 20;
    eprintln!("100000 files: sort {sorted:?}, view {build:?}");
    assert!(build < Duration::from_millis(30));
    ui.send(Message::Act(Action::GoBottom));
    assert_eq!(ui.app.tab().cursor, Some(99_999));
}

#[test]
fn gallery() {
    if std::env::var_os("KAMINA_SHOTS").is_none() {
        return;
    }
    let size = std::env::var("KAMINA_FONT").map_or("", |_| "[font]\nsize = 16\n");
    let mut ui = Ui::new(size);
    let picture = ui.root.join("photo.png");
    image::RgbImage::from_fn(640, 400, |x, y| image::Rgb([(x / 3) as u8, (y / 2) as u8, 160])).save(&picture).unwrap();
    ui.load();
    let entry = ui.app.tab().shown.iter().find(|e| e.name == "photo.png").unwrap().clone();
    let pixels = crate::thumbs::load(&picture, entry.mime, entry.mtime).unwrap();
    let handle = iced::widget::image::Handle::from_rgba(pixels.width, pixels.height, pixels.rgba);
    ui.send(Message::Thumb { key: (picture, entry.mtime), handle: Some(handle) });
    let at = ui.item("notes.txt");
    ui.click(at, Button::Left);
    for theme in ["adwaita-dark", "catppuccin-mocha", "rose-pine-dawn"] {
        ui.send(Message::SetTheme(theme.into()));
        ui.shot(&format!("grid-{theme}"));
    }
    if ui.app.themes.iter().any(|t| t.id == "chili") {
        ui.send(Message::SetTheme("chili".into()));
        ui.shot("grid-chili");
        ui.click(at, Button::Right);
        ui.shot("chili-menu");
        ui.send(Message::CloseMenu);
        ui.send(Message::Act(Action::ViewList));
        ui.shot("chili-list");
        ui.send(Message::Act(Action::ViewGrid));
        ui.send(Message::Act(Action::Preferences));
        ui.shot("chili-preferences");
        ui.send(Message::CloseDialog);
        ui.send(Message::Act(Action::NewFolder));
        ui.shot("chili-dialog");
        ui.send(Message::CloseDialog);
        ui.send(Message::SetTheme("rose-pine-dawn".into()));
    }
    ui.click(at, Button::Right);
    ui.shot("big-menu");
    ui.send(Message::CloseMenu);
    ui.send(Message::Act(Action::ViewList));
    ui.shot("big-list");
    ui.send(Message::Act(Action::Properties));
    ui.shot("big-properties");
    ui.send(Message::CloseDialog);
    ui.send(Message::SetTheme("gruvbox-dark".into()));
    ui.send(Message::Act(Action::Preferences));
    ui.shot("preferences");
    ui.send(Message::Act(Action::Shortcuts));
    ui.shot("shortcuts");
    ui.send(Message::Resized(Size::new(1100.0, 1700.0)));
    ui.send(Message::Act(Action::Preferences));
    ui.shot("preferences-tall");
    ui.named(Named::Escape);
    ui.send(Message::Resized(Size::new(480.0, 600.0)));
    ui.shot("narrow");
    ui.send(Message::Resized(Size::new(1100.0, 720.0)));
    ui.send(Message::SetTheme("rose-pine".into()));
    ui.send(Message::SetOpacity(0.5));
    ui.send(Message::SetSidebarOpacity(0.8));
    ui.send(Message::Go(Location::Dir("/usr".into())));
    ui.send(Message::Go(Location::Dir("/".into())));
    ui.shot("place-transparent");
}

fn fingers(steps: &[(f32, f32)]) -> Vec<Event> {
    steps
        .iter()
        .map(|&(x, y)| Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Pixels { x, y } }))
        .collect()
}

#[test]
fn two_fingers_go_back_and_forward() {
    let mut ui = Ui::new("");
    let music = ui.root.join("Music");
    ui.send(Message::Go(Location::Dir(music)));
    let middle = Point::new(700.0, 400.0);
    ui.move_to(middle);
    ui.events(&fingers(&[(30.0, 2.0), (30.0, 0.0)]));
    assert!(ui.app.swipe_shift().0 > 40.0 && !ui.app.swipe_shift().1);
    ui.shot("swipe");
    ui.events(&fingers(&[(-40.0, 2.0), (0.0, 0.0)]));
    assert_eq!(ui.app.title(), "Music");
    assert_eq!(ui.app.swipe_shift().0, 0.0);
    ui.events(&fingers(&[(60.0, 2.0), (60.0, 0.0), (0.0, 0.0)]));
    assert_eq!(ui.app.title(), "Demo");
    assert_eq!(ui.app.swipe_shift().0, 0.0);
    ui.events(&fingers(&[(-60.0, 2.0), (-60.0, 0.0), (0.0, 0.0)]));
    assert_eq!(ui.app.title(), "Music");
    ui.events(&fingers(&[(-120.0, 0.0), (0.0, 0.0)]));
    assert_eq!(ui.app.title(), "Music");
    ui.events(&fingers(&[(2.0, 30.0), (200.0, 0.0), (0.0, 0.0)]));
    assert_eq!(ui.app.title(), "Music");
}

#[test]
fn view_mode_is_remembered() {
    let mut ui = Ui::new("# mine\n[view]\nicon_size = 64\n");
    ui.send(Message::Act(Action::ViewList));
    let file = ui.app.config_dir.join("config.toml");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("# mine") && text.contains("mode = \"list\""), "{text}");
    ui.send(Message::ConfigChanged);
    ui.send(Message::Act(Action::NewTab));
    assert!(ui.app.tabs.iter().all(|t| t.mode == Mode::List));
    ui.send(Message::Act(Action::ViewGrid));
    assert!(fs::read_to_string(&file).unwrap().contains("mode = \"grid\""));
}

#[test]
fn archive_dialogs() {
    let mut ui = Ui::new("");
    let notes = ui.item("notes.txt");
    ui.click(notes, Button::Left);
    ui.send(Message::Act(Action::Compress));
    ui.send(Message::Format(crate::archive::Format::TarZst));
    ui.shot("compress");
    ui.send(Message::DialogSubmit);
    let packed = ui.root.join("notes.tar.zst");
    wait(|| packed.exists());
    ui.load();
    let at = ui.item("notes.tar.zst");
    ui.click(at, Button::Right);
    ui.shot("archive-menu");
    ui.send(Message::Act(Action::ExtractTo));
    ui.send(Message::DialogText("out/new".into()));
    ui.shot("extract-to");
    ui.send(Message::DialogSubmit);
    let out = ui.root.join("out/new/notes.txt");
    wait(|| out.exists());
    let (reply, answer) = std::sync::mpsc::channel();
    ui.send(Message::Op(crate::ops::Event::Password { name: "secret.zip".into(), wrong: true, reply: reply.clone() }));
    ui.send(Message::DialogText("key".into()));
    ui.shot("password");
    ui.send(Message::DialogSubmit);
    assert_eq!(answer.recv().unwrap().as_deref(), Some("key"));
    ui.send(Message::Op(crate::ops::Event::Password { name: "secret.zip".into(), wrong: false, reply }));
    ui.named(Named::Escape);
    assert_eq!(answer.recv().unwrap(), None);
    assert!(ui.app.dialog.is_none());
}

#[test]
fn popups_leave_and_the_sidebar_slides() {
    let mut ui = Ui::new("");
    ui.app.config.animations = true;
    ui.send(Message::MainMenu);
    ui.send(Message::CloseMenu);
    assert!(ui.app.menu.is_none() && ui.app.old_menu.get().is_some());
    ui.click(Point::new(700.0, 600.0), Button::Left);
    ui.send(Message::Act(Action::Preferences));
    assert!(ui.app.old_dialog.get().is_none());
    ui.named(Named::Escape);
    assert!(ui.app.old_dialog.get().is_some());
    std::thread::sleep(Duration::from_millis(200));
    assert!(ui.app.old_dialog.get().is_none() && ui.app.old_menu.get().is_none());
    let full = ui.app.sidebar_width();
    ui.send(Message::Act(Action::ToggleSidebar));
    ui.send(Message::Frame(Instant::now() + Duration::from_millis(60)));
    let part = ui.app.sidebar_width();
    assert!(part > 0.0 && part < full, "{part}");
    ui.send(Message::Frame(Instant::now() + Duration::from_secs(1)));
    assert_eq!(ui.app.sidebar_width(), 0.0);
}

#[test]
fn swiped_files_stay_off_the_sidebar() {
    let mut ui = Ui::new("");
    let pictures = tempfile::tempdir().unwrap();
    let sidebar = |ui: &mut Ui, name: &str| {
        let settings = iced::Settings { default_font: test_font(), ..Default::default() };
        let mut simulator = Simulator::with_size(settings, ui.app.size, view(&ui.app));
        let file = pictures.path().join(name);
        assert!(simulator.snapshot(&ui.app.theme()).unwrap().matches_image(&file).unwrap());
        let file = fs::read_dir(pictures.path()).unwrap().flatten().find(|f| {
            f.file_name().to_string_lossy().starts_with(name)
        });
        let picture = ::image::open(file.unwrap().path()).unwrap().to_rgba8();
        let scale = picture.width() as f32 / ui.app.size.width;
        let width = (ui.app.sidebar_width() * scale) as u32;
        ::image::imageops::crop_imm(&picture, 0, 0, width, picture.height()).to_image()
    };
    let (root, music) = (ui.root.clone(), ui.root.join("Music"));
    ui.send(Message::Go(Location::Dir(music)));
    ui.send(Message::Act(Action::Back));
    assert_eq!(ui.app.tab().location, Location::Dir(root));
    ui.send(Message::Act(Action::SelectAll));
    for mode in [Action::ViewGrid, Action::ViewList] {
        // The second size is too low for all files, so the view scrolls.
        for height in [900.0, 330.0] {
            let name = format!("{mode:?}{height}");
            ui.send(Message::Act(mode));
            ui.send(Message::Resized(Size::new(900.0, height)));
            let still = sidebar(&mut ui, &format!("{name}-still"));
            ui.send(Message::Pane(crate::hit::Pointer::Swipe(-200.0)));
            assert!(ui.app.swipe_shift().0 < 0.0);
            assert!(still == sidebar(&mut ui, &format!("{name}-swiped")), "{name}");
            ui.app.swipe = None;
        }
    }
}

#[test]
fn typing_stays_in_the_folder() {
    let mut ui = Ui::new("");
    fs::write(ui.root.join("Music/song-below.mp3"), "").unwrap();
    ui.send(Message::SearchEdit("song".into()));
    assert!(!ui.app.tab().searching);
    assert_eq!(ui.app.tab().shown.len(), 1);
}

#[test]
fn files_from_other_windows() {
    use crate::dnd::Event as Dnd;
    let mut ui = Ui::new("");
    let other = ui.root.join("../other");
    fs::create_dir(&other).unwrap();
    for name in ["one.txt", "two.txt", "three.txt"] {
        fs::write(other.join(name), name).unwrap();
    }
    let other = other.canonicalize().unwrap();
    let drag = |ui: &mut Ui, name: &str, to: Point, movable: bool| {
        ui.send(Message::Dnd(Dnd::Enter { x: 10.0, y: 10.0, movable }));
        ui.send(Message::Dnd(Dnd::Files(crate::places::to_uri(&other.join(name)) + "\r\n")));
        ui.send(Message::Dnd(Dnd::Motion { x: to.x, y: to.y }));
        ui.events(&[Event::Window(window::Event::RedrawRequested(Instant::now()))]);
    };
    let drop = |ui: &mut Ui| {
        ui.send(Message::Dnd(Dnd::Drop));
        ui.send(Message::Dnd(Dnd::Leave));
        ui.events(&[Event::Window(window::Event::RedrawRequested(Instant::now()))]);
        assert!(ui.app.incoming.is_none() && matches!(ui.app.drag, Drag::None));
    };
    let empty = Point::new(800.0, 600.0);
    drag(&mut ui, "one.txt", empty, true);
    assert!(ui.app.drop_here());
    ui.shot("drop-here");
    drop(&mut ui);
    let moved = ui.root.join("one.txt");
    wait(|| moved.exists());
    assert!(!other.join("one.txt").exists());

    ui.load();
    let music = ui.item("Music");
    drag(&mut ui, "two.txt", music, false);
    assert!(!ui.app.drop_here());
    drop(&mut ui);
    let copied = ui.root.join("Music/two.txt");
    wait(|| copied.exists());
    assert!(other.join("two.txt").exists());

    drag(&mut ui, "three.txt", Point::new(60.0, 75.0), true);
    assert_eq!(ui.app.over, Some(crate::app::Spot::Dir(crate::places::home())));
    ui.send(Message::Dnd(Dnd::Leave));
    ui.events(&[Event::Window(window::Event::RedrawRequested(Instant::now()))]);
    assert!(ui.app.over.is_none() && ui.app.incoming.is_none());

    let notes = ui.root.join("notes.txt");
    ui.send(Message::Dnd(Dnd::Enter { x: empty.x, y: empty.y, movable: true }));
    ui.send(Message::Dnd(Dnd::Files(crate::places::to_uri(&notes))));
    assert!(!ui.app.drop_here(), "already in this folder");
}

/// Loads what the quick look is waiting for, which the app does in the background.
fn look(ui: &mut Ui) {
    let Some(Dialog::Preview { entry, page, .. }) = &ui.app.dialog else { panic!("no preview") };
    let (path, page) = (entry.path.clone(), *page);
    let content = Arc::new(crate::preview::load(entry, page));
    ui.send(Message::Previewed { path, page, content });
}

#[test]
fn space_looks_into_files() {
    use crate::preview::Content;
    let mut ui = Ui::new("");
    fs::write(ui.root.join("main.rs"), include_str!("main.rs")).unwrap();
    image::RgbImage::from_fn(900, 500, |x, y| image::Rgb([(x / 4) as u8, (y / 2) as u8, 160])).save(ui.root.join("photo.png")).unwrap();
    ui.load();
    let code = ui.item("main.rs");
    ui.click(code, Button::Left);
    ui.named(Named::Space);
    look(&mut ui);
    assert!(matches!(&ui.app.dialog, Some(Dialog::Preview { content: Some(c), .. }) if matches!(**c, Content::Text { .. })));
    ui.shot("preview-code");
    while ui.selected() != ["photo.png"] {
        ui.named(Named::ArrowRight);
    }
    look(&mut ui);
    ui.shot("preview-picture");
    ui.named(Named::ArrowRight);
    let Some(Dialog::Preview { entry, content, .. }) = &ui.app.dialog else { panic!() };
    assert!(entry.name != "photo.png" && content.is_none());
    // News about a file that is no longer shown are ignored.
    let late = Arc::new(Content::Nothing(String::new()));
    let path = ui.root.join("photo.png");
    ui.send(Message::Previewed { path, page: 0, content: late });
    assert!(matches!(&ui.app.dialog, Some(Dialog::Preview { content: None, .. })));
    ui.named(Named::Space);
    assert!(ui.app.dialog.is_none() && ui.app.tab().search.is_none());
}

#[test]
fn many_files_get_names() {
    use crate::app::Field;
    let mut ui = Ui::new("");
    for name in ["notes.txt", "song.mp3", "main.rs"] {
        let path = ui.root.join(name);
        ui.app.tab_mut().selected.insert(path);
    }
    ui.named(Named::F2);
    assert!(matches!(ui.app.dialog, Some(Dialog::Renames { .. })));
    ui.send(Message::Field(Field::Template, "a/b".into()));
    ui.send(Message::Field(Field::Start, "7x".into()));
    ui.send(Message::DialogSubmit);
    ui.send(Message::Field(Field::Template, "{nn} {name}".into()));
    ui.shot("renames");
    ui.send(Message::DialogSubmit);
    assert!(ui.app.dialog.is_none());
    let last = ui.root.join("09 song.mp3");
    wait(|| last.exists());
    assert!(ui.root.join("07 main.rs").exists() && ui.root.join("08 notes.txt").exists());
}

#[test]
fn undo_and_redo_take_turns() {
    use crate::ops::{Event as Done, Job, Undo};
    let mut ui = Ui::new("");
    let finish = |ui: &mut Ui, undo: Option<Undo>| {
        let id = ui.app.operations.last().unwrap().id;
        ui.send(Message::Op(Done::Done { id, message: "done".into(), undo, errors: vec![], select: vec![] }));
    };
    let note = |ui: &Ui| ui.app.toast.as_ref().map(|t| (t.text.clone(), t.undo));
    let change = || Some(Undo::Created(vec!["/nowhere/a".into()]));
    ui.send(Message::Act(Action::Redo));
    assert_eq!(note(&ui), Some(("Nothing to redo".into(), false)));
    for _ in 0..2 {
        let guard = ui.runtime.enter();
        let _ = ui.app.start_job(Job::Delete(vec![]));
        drop(guard);
        finish(&mut ui, change());
        assert_eq!(note(&ui), Some(("done".into(), true)));
        ui.send(Message::Act(Action::Undo));
        finish(&mut ui, change());
        assert_eq!(note(&ui), Some(("Undone".into(), false)));
        ui.send(Message::Act(Action::Redo));
        finish(&mut ui, change());
        assert_eq!(note(&ui), Some(("Redone".into(), false)));
        ui.send(Message::Act(Action::Undo));
        finish(&mut ui, change());
    }
    // A new change leaves nothing to repeat.
    let guard = ui.runtime.enter();
    let _ = ui.app.start_job(Job::Delete(vec![]));
    drop(guard);
    finish(&mut ui, change());
    ui.send(Message::Act(Action::Redo));
    assert_eq!(note(&ui), Some(("Nothing to redo".into(), false)));
}

#[test]
fn commands_and_folders_are_found() {
    let mut ui = Ui::new("language = \"ru\"\n");
    ui.press(Key::Character("P".into()), Code::KeyP, Modifiers::CTRL | Modifiers::SHIFT);
    ui.shot("palette");
    ui.send(Message::DialogText("grid view".into()));
    ui.send(Message::DialogText("вид списк".into()));
    ui.send(Message::DialogText("новая вкладка".into()));
    ui.named(Named::ArrowDown);
    ui.send(Message::DialogSubmit);
    assert!(ui.app.dialog.is_none());
    assert_eq!(ui.app.tabs.len(), 2);
    let music = ui.root.join("Music");
    ui.send(Message::Go(Location::Dir(music.clone())));
    assert_eq!(ui.app.state.frequent(), [music.clone()]);
    ui.send(Message::Act(Action::Back));
    let root = ui.root.clone();
    ui.send(Message::Jumps(vec![root.join("Projects"), music]));
    ui.send(Message::DialogText("MUS".into()));
    ui.shot("jump");
    ui.send(Message::DialogSubmit);
    assert_eq!(ui.app.title(), "Music");
}

#[test]
fn folders_keep_their_view() {
    let mut ui = Ui::new("");
    let music = Location::Dir(ui.root.join("Music"));
    ui.send(Message::Go(music.clone()));
    ui.send(Message::Act(Action::RememberView));
    ui.send(Message::Act(Action::ViewList));
    ui.send(Message::SortBy(crate::config::Sort::Size));
    assert_eq!(ui.app.config.view.mode, Mode::Grid, "only this folder changes");
    let view = |ui: &Ui| (ui.app.tab().mode, ui.app.tab().sort);
    ui.send(Message::Act(Action::Back));
    assert_eq!(view(&ui), (Mode::Grid, crate::config::Sort::Name));
    ui.send(Message::GoIn(music.clone(), false));
    assert_eq!(view(&ui), (Mode::List, crate::config::Sort::Size));
    ui.send(Message::Act(Action::RememberView));
    assert_eq!(view(&ui), (Mode::Grid, crate::config::Sort::Name));
    ui.send(Message::Act(Action::CloseTab));
    assert_eq!(ui.app.tabs.len(), 1);
    ui.send(Message::Act(Action::ReopenTab));
    assert_eq!((ui.app.tabs.len(), ui.app.tab().location.clone()), (2, music));
}

#[test]
fn tabs_come_back() {
    let mut ui = Ui::new("[window]\nrestore_tabs = true\n");
    let music = ui.root.join("Music");
    ui.send(Message::GoIn(Location::Dir(music.clone()), false));
    ui.send(Message::Tab(0));
    let guard = ui.runtime.enter();
    let (again, _) = App::new(ui.app.config_dir.clone(), Start::default());
    drop(guard);
    let places: Vec<_> = again.tabs.iter().filter_map(|t| t.location.path()).collect();
    assert_eq!(places, [ui.root.as_path(), &music]);
    assert_eq!(again.active, 0);
}

#[test]
fn tab_steps_through_a_folder() {
    let mut ui = Ui::new("");
    let count = ui.app.tab().shown.len();
    assert!(count > 2);
    for index in (0..count).chain([0]) {
        ui.named(Named::Tab);
        assert_eq!(ui.app.tab().cursor, Some(index));
        assert_eq!(ui.selected(), [ui.app.tab().shown[index].name.clone()]);
    }
    ui.press(Key::Named(Named::Tab), Code::Tab, Modifiers::SHIFT);
    assert_eq!(ui.app.tab().cursor, Some(count - 1));
    assert!(ui.app.tab().search.is_none());
    ui.named(Named::Tab);
    let picked = ui.selected();
    ui.named(Named::Enter);
    assert_eq!(ui.app.title(), picked[0]);
    assert!(ui.selected().is_empty());
    ui.press(Key::Named(Named::Tab), Code::Tab, Modifiers::SHIFT);
    assert_eq!(ui.app.tab().cursor, ui.app.tab().shown.len().checked_sub(1), "starts from the end");
}

#[test]
fn tab_steps_through_search_results() {
    let mut ui = Ui::new("");
    ui.send(Message::SearchEdit("m".into()));
    let count = ui.app.tab().shown.len();
    assert!(count > 2);
    for index in (0..count).chain([0]) {
        ui.named(Named::Tab);
        assert_eq!(ui.app.tab().cursor, Some(index));
        assert_eq!(ui.selected(), [ui.app.tab().shown[index].name.clone()]);
    }
    ui.press(Key::Named(Named::Tab), Code::Tab, Modifiers::SHIFT);
    assert_eq!(ui.app.tab().cursor, Some(count - 1));
    assert_eq!(ui.app.tab().search.as_deref(), Some("m"));
    ui.send(Message::SearchEdit("mus".into()));
    assert!(ui.selected().is_empty(), "a new query starts over");
    ui.named(Named::Tab);
    assert_eq!(ui.app.tab().cursor, Some(0));
    ui.send(Message::SearchEdit("no such file".into()));
    ui.named(Named::Tab);
    assert!(ui.selected().is_empty());
    ui.send(Message::SearchEdit("Music".into()));
    ui.named(Named::Tab);
    ui.named(Named::Tab);
    let picked = ui.selected();
    ui.send(Message::Act(Action::Open));
    assert_eq!(ui.app.title(), picked[0]);
}

#[test]
fn folders_get_pictures() {
    use crate::folders::Content;
    let mut ui = Ui::new("");
    for name in [
        "Photos", "Unity Projects", "steam", "node_modules", "Blender 4.2", "Рецепты", "2024-05", "Books", "docker",
        "Wallpapers", "qwerty", "rusty", "Backup", "Fonts", "Minecraft", "Finance", "Telegram Desktop", "github",
    ] {
        fs::create_dir_all(ui.root.join(name)).unwrap();
    }
    ui.load();
    let glyph = |ui: &Ui, name: &str| ui.app.folder_glyph(&ui.root.join(name), name);
    assert_eq!(glyph(&ui, "Unity Projects"), (Some("unity"), false));
    assert_eq!(glyph(&ui, "qwerty"), (None, false));
    let found = vec![(ui.root.join("qwerty"), 0, Some(Content::Project("rust")))];
    ui.send(Message::Looked(found));
    assert_eq!(glyph(&ui, "qwerty"), (Some("rust"), false));
    ui.shot("folders");
    let at = ui.item("qwerty");
    ui.click(at, Button::Left);
    ui.send(Message::Act(Action::FolderIcon));
    ui.shot("folder-icon");
    ui.send(Message::DialogText("рецепт".into()));
    ui.shot("folder-icon-search");
    ui.send(Message::DialogSubmit);
    assert!(ui.app.dialog.is_none());
    assert_eq!(glyph(&ui, "qwerty"), (Some("restaurant"), true));
    let pair = |from: &str, to: &str| (ui.root.join(from), ui.root.join(to));
    let inner = (ui.root.join("qwerty/a"), "star".to_string());
    ui.app.state.icons.extend([inner]);
    let mut state = ui.app.state.clone();
    state.move_icons(&[pair("qwerty", "other")]);
    assert_eq!(state.icons[&ui.root.join("other")], "restaurant");
    assert_eq!(state.icons[&ui.root.join("other/a")], "star");
    assert_eq!(state.icons.len(), 2);
    ui.send(Message::Act(Action::Rename));
    ui.send(Message::DialogText("renamed".into()));
    ui.send(Message::DialogSubmit);
    assert_eq!(glyph(&ui, "renamed"), (Some("restaurant"), true));
    ui.load();
    let at = ui.item("Photos");
    ui.click(at, Button::Left);
    ui.send(Message::Act(Action::FolderIcon));
    ui.send(Message::SetFolderIcon(Some("")));
    assert_eq!(glyph(&ui, "Photos"), (None, true));
    ui.send(Message::Act(Action::FolderIcon));
    ui.send(Message::SetFolderIcon(None));
    assert_eq!(glyph(&ui, "Photos"), (Some("photo_library"), false));
    ui.app.config.view.folder_icons = false;
    assert_eq!(glyph(&ui, "Photos"), (None, false));
    assert_eq!(glyph(&ui, "renamed"), (Some("restaurant"), true), "a choice stays");
    let at = ui.item("notes.txt");
    ui.click(at, Button::Left);
    ui.send(Message::Act(Action::FolderIcon));
    assert!(ui.app.dialog.is_none());
}

#[test]
fn filters_narrow_a_search() {
    use crate::entry::{Filter, Kind};
    let mut ui = Ui::new("");
    ui.send(Message::Act(Action::Search));
    let images = Filter { kind: Some(Kind::Image), ..Default::default() };
    ui.send(Message::Filter(images));
    assert_eq!(ui.app.tab().shown.len(), 1);
    let photo = ui.item("photo.png");
    ui.click(photo, Button::Left);
    assert_eq!(ui.selected(), ["photo.png"], "the filters move the files down");
    ui.shot("filters");
    ui.send(Message::FilterMenu(crate::app::FilterPart::Size, Point::new(600.0, 100.0)));
    ui.shot("filter-menu");
    ui.send(Message::Filter(Filter { contents: true, deep: true, ..Default::default() }));
    ui.send(Message::SearchEdit("note".into()));
    assert!(ui.app.tab().searching && ui.app.tab().shown.is_empty());
    ui.named(Named::Escape);
    assert!(ui.app.tab().search.is_none() && ui.app.tab().filter == Filter::default());
    assert!(ui.app.tab().shown.len() > 10);
}

#[test]
fn files_are_chosen_for_others() {
    use crate::chooser::Request;
    let open = |request: Request| {
        let mut ui = Ui::new("");
        ui.app.chooser = Some(crate::chooser::Chooser::new(request));
        ui.load();
        ui
    };
    let reply = |ui: &Ui| ui.app.chooser.as_ref().unwrap().reply.clone().map(|r| r.paths);
    let filters = vec![("Pictures".to_string(), vec![(0, "*.PNG".to_string()), (1, "video/*".into())]), ("All".into(), vec![(0, "*".into())])];
    let mut ui = open(Request { filters, ..Default::default() });
    assert!(ui.app.tab().shown.iter().all(|e| e.dir || e.name == "photo.png" || e.name == "trailer.mp4"));
    ui.shot("choose");
    ui.send(Message::ChooserFilter(1));
    let (notes, song) = (ui.item("notes.txt"), ui.item("song.mp3"));
    ui.click(notes, Button::Left);
    ui.send(Message::Mods(Modifiers::CTRL));
    ui.click(song, Button::Left);
    ui.send(Message::Mods(Modifiers::empty()));
    ui.send(Message::Chosen);
    assert_eq!(reply(&ui), None, "only one file was asked for");
    ui.click(notes, Button::Left);
    ui.send(Message::Chosen);
    assert_eq!(reply(&ui), Some(vec![ui.root.join("notes.txt")]));

    let mut ui = open(Request { save: true, name: Some("new.txt".into()), ..Default::default() });
    let notes = ui.item("notes.txt");
    ui.click(notes, Button::Left);
    assert_eq!(ui.app.chooser.as_ref().unwrap().name, "notes.txt");
    ui.shot("save");
    ui.send(Message::Chosen);
    assert!(matches!(ui.app.dialog, Some(Dialog::Overwrite(_))) && reply(&ui).is_none());
    ui.shot("overwrite");
    ui.named(Named::Escape);
    ui.send(Message::ChooserName("Music/other.txt".into()));
    ui.send(Message::Chosen);
    assert_eq!(reply(&ui), Some(vec![ui.root.join("Music/other.txt")]));

    let mut ui = open(Request { directory: true, ..Default::default() });
    assert!(ui.app.tab().shown.iter().all(|e| e.dir));
    ui.send(Message::Chosen);
    assert_eq!(reply(&ui), Some(vec![ui.root.clone()]));
}

#[test]
fn servers_drives_and_marks() {
    use crate::places::{Drive, Kind, Refused, Space};
    let mut ui = Ui::new("");
    let space = Space { free: 30_000_000_000, total: 500_000_000_000 };
    let drive = |name: &str, kind, mount: Option<&str>, space| Drive {
        device: format!("/dev/{name}"),
        name: name.into(),
        mount: mount.map(Into::into),
        kind,
        vault: None,
        disk: None,
        space,
    };
    let drives = vec![
        drive("Stick", Kind::Disk, Some("/run/media/me/stick"), Some(space)),
        drive("Backup", Kind::Locked, None, None),
        drive("me@example.org", Kind::Network, Some("/run/user/1/gvfs/x"), None),
    ];
    ui.send(Message::Drives(drives, Some(Space { free: 200_000_000_000, ..space })));
    let marks = [("notes.txt", crate::git::Status::New), ("Projects", crate::git::Status::Modified), ("song.mp3", crate::git::Status::Conflict)];
    let marks = marks.map(|(name, status)| (ui.root.join(name), status)).into();
    let (tab, dir) = (ui.app.tab().id, ui.root.clone());
    ui.send(Message::Git { tab, dir, marks, repo: None });
    ui.shot("drives");
    ui.send(Message::Mount("/dev/Backup".into()));
    assert!(matches!(ui.app.dialog, Some(Dialog::Unlock { .. })));
    ui.send(Message::Unlocked(Err("Wrong password, try again".into())));
    ui.shot("unlock");
    ui.named(Named::Escape);
    ui.send(Message::Act(Action::Connect));
    ui.send(Message::Field(crate::app::Field::Address, "me:secret@host".into()));
    ui.send(Message::Connected(Err(Refused::Unknown("Cannot verify the identity of “host”.\nSHA256:abc".into()))));
    ui.shot("connect");
    let music = ui.root.join("Music");
    ui.send(Message::Connected(Ok(music)));
    assert_eq!(ui.app.title(), "Music");
    assert_eq!(ui.app.state.servers, ["sftp://me@host/"]);
    let saved = fs::read_to_string(ui.app.config_dir.join("state.json")).unwrap();
    assert!(!saved.contains("secret"));
}

#[test]
fn rights_change_and_come_back() {
    use std::os::unix::fs::PermissionsExt;
    let mut ui = Ui::new("");
    let path = ui.root.join("main.rs");
    let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    let before = mode();
    let at = ui.item("main.rs");
    ui.click(at, Button::Left);
    ui.send(Message::Act(Action::Properties));
    ui.shot("rights");
    ui.send(Message::SetMode(path.clone(), before | 0o100));
    assert_eq!(mode(), before | 0o100);
    ui.send(Message::CloseDialog);
    ui.send(Message::Act(Action::Undo));
    wait(|| mode() == before);
}

#[test]
fn other_languages_fit() {
    if std::env::var_os("KAMINA_SHOTS").is_none() {
        return;
    }
    for lang in ["ru", "es"] {
        let mut ui = Ui::new(&format!("language = \"{lang}\"\n"));
        let at = ui.item("notes.txt");
        ui.click(at, Button::Right);
        ui.shot(&format!("{lang}-menu"));
        ui.send(Message::CloseMenu);
        ui.send(Message::Act(Action::Properties));
        ui.shot(&format!("{lang}-properties"));
        ui.send(Message::CloseDialog);
        ui.send(Message::Act(Action::SelectAll));
        ui.send(Message::Act(Action::Rename));
        ui.shot(&format!("{lang}-renames"));
        ui.send(Message::CloseDialog);
        ui.send(Message::Act(Action::ViewList));
        ui.send(Message::Act(Action::Search));
        ui.shot(&format!("{lang}-list"));
        ui.send(Message::Resized(Size::new(1100.0, 2100.0)));
        ui.send(Message::Act(Action::Preferences));
        ui.shot(&format!("{lang}-preferences"));
    }
}

#[test]
fn copying_tells_how_long() {
    let mut ui = Ui::new("");
    let control = ui.root.join("big");
    fs::write(&control, vec![0; 1000]).unwrap();
    let guard = ui.runtime.enter();
    let _ = ui.app.start_job(crate::ops::Job::Copy { items: vec![control], dest: ui.root.join("Music") });
    drop(guard);
    let id = ui.app.operations[0].id;
    ui.send(Message::ShowOp(id));
    let progress = |done| Message::Op(crate::ops::Event::Progress { id, done, total: 2_000_000_000, name: "film.mkv".into() });
    ui.send(progress(1));
    std::thread::sleep(Duration::from_millis(520));
    ui.send(progress(60_000_000));
    let detail = ui.app.operations[0].detail().unwrap();
    assert!(detail.starts_with("60.0 MB of 2.0 GB · ") && detail.ends_with("s left"), "{detail}");
    ui.shot("copying");
    ui.send(Message::Pause(id));
    assert_eq!(ui.app.operations[0].detail().unwrap(), "60.0 MB of 2.0 GB · paused");
}

#[test]
fn repositories_tell_about_themselves() {
    use crate::app::GitPart;
    use crate::git::{Branch, Change, Commit, Details, Repo, Status};
    let mut ui = Ui::new("");
    let (root, before) = (ui.root.clone(), ui.app.pane_size());
    ui.send(Message::Act(Action::Git));
    assert!(ui.app.dialog.is_none(), "there is nothing to show");
    ui.send(Message::CloseToast);
    let states = [
        ("notes.txt", Status::New),
        ("Projects/kamina/src/view.rs", Status::Modified),
        ("main.rs", Status::Modified),
        ("budget.ods", Status::Staged),
        ("old.txt", Status::Deleted),
        ("song.mp3", Status::Conflict),
    ];
    let commit = |id: &str, subject: &str, refs: &str| Commit {
        id: id.into(),
        author: "Simon".into(),
        time: 1_790_000_000,
        refs: refs.into(),
        subject: subject.into(),
    };
    let repo = Repo {
        root: root.clone(),
        data: root.join(".git"),
        branch: Some("feature/git-details".into()),
        id: "7c1d3b2".into(),
        upstream: Some("origin/feature/git-details".into()),
        ahead: 2,
        behind: 1,
        stashes: 1,
        doing: Some(crate::git::Doing::Merge),
        changes: states.map(|(name, status)| Change { path: root.join(name), status }).into(),
        last: Some(commit("7c1d3b2", "release 0.2.0", "")),
    };
    let marks: std::collections::HashMap<_, _> =
        states.iter().map(|(name, s)| (root.join(name.split('/').next().unwrap()), *s)).collect();
    let show = |ui: &mut Ui, repo: &Repo| {
        let (tab, marks, repo) = (ui.app.tab().id, marks.clone(), Some(Arc::new(repo.clone())));
        ui.send(Message::Git { tab, dir: root.clone(), marks, repo });
    };
    show(&mut ui, &repo);
    assert_eq!(ui.app.pane_size().height, before.height - crate::app::GIT);
    let photo = ui.item("photo.png");
    ui.click(photo, Button::Left);
    assert_eq!(ui.selected(), ["photo.png"]);
    ui.shot("git-grid");
    ui.send(Message::Act(Action::ViewList));
    ui.shot("git-list");
    ui.send(Message::SetTheme("rose-pine-dawn".into()));
    ui.send(Message::Set("", "language", "ru".into()));
    ui.shot("git-light");
    ui.send(Message::Set("", "language", "en".into()));
    ui.click(Point::new(500.0, ui.app.size.height - 25.0), Button::Left);
    assert!(matches!(ui.app.dialog, Some(Dialog::Git { part: GitPart::Changes, .. })), "the line opens the details");
    let branch = |name: &str, current| Branch { name: name.into(), time: 1_790_000_000, current, subject: "x".into() };
    let details = Details {
        log: vec![
            commit("7c1d3b2", "release 0.2.0", "HEAD -> feature/git-details, tag: v0.2.0"),
            commit("652fb47", "add quick look, bulk rename, command list, redo, network and encrypted drives", ""),
        ],
        commits: 42,
        branches: vec![branch("feature/git-details", true), branch("main", false)],
        remote: Some("https://github.com/someone/something.git".into()),
        tag: Some("v0.2.0".into()),
        lines: [(root.join("main.rs"), (120, 14))].into(),
    };
    ui.send(Message::GitDetails("/elsewhere".into(), Arc::new(Details::default())));
    assert!(matches!(ui.app.dialog, Some(Dialog::Git { details: None, .. })));
    ui.send(Message::GitDetails(root.clone(), Arc::new(details)));
    ui.shot("git-changes");
    ui.send(Message::GitPart(GitPart::Commits));
    ui.shot("git-commits");
    ui.send(Message::GitPart(GitPart::Branches));
    ui.shot("git-branches");
    ui.send(Message::GitShow(root.join("main.rs")));
    ui.load();
    assert!(ui.app.dialog.is_none());
    assert_eq!(ui.selected(), ["main.rs"]);
    ui.send(Message::Act(Action::Properties));
    ui.send(Message::LastCommit(root.join("main.rs"), Some(commit("652fb47", "add quick look", ""))));
    ui.shot("git-properties");
    ui.send(Message::CloseDialog);
    // The line stays inside the repository and goes away outside of it.
    ui.send(Message::Go(Location::Dir(root.join("Music"))));
    assert!(ui.app.repo.is_some() && ui.app.marks.is_empty());
    ui.send(Message::Go(Location::Dir(root.parent().unwrap().into())));
    assert!(ui.app.repo.is_none());
}

#[test]
fn disks_tell_what_fills_them() {
    use crate::usage::{self, Counter, Junk, Why};
    let mut ui = Ui::new("");
    let root = ui.root.clone();
    let fill = |name: &str, size: usize| {
        fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
        fs::write(root.join(name), vec![1; size]).unwrap();
    };
    for (name, size) in [
        ("Projects/kamina/target/kamina.so", 9_000_000), ("Projects/notes.md", 900_000), ("Music/a.flac", 6_000_000),
        (".hidden/film.mkv", 12_000_000), ("photo.png", 3_000_000), ("backup.tar.gz", 5_000_000), ("manual.pdf", 2_000_000),
    ] {
        fill(name, size);
    }
    let before = ui.app.pane_size().height;
    let guard = ui.runtime.enter();
    let _ = ui.app.update(Message::Act(Action::Usage));
    drop(guard);
    assert_eq!(ui.app.tab().location, Location::Usage(root.clone()));
    assert!(ui.app.counting().is_some() && ui.app.tab().shown.is_empty());
    ui.shot("usage-counting");
    let count = |ui: &mut Ui| {
        let tree = usage::scan(&root, &Counter::default()).unwrap();
        let space = crate::places::space(&root);
        ui.send(Message::Counted { id: ui.app.usage_id(), tree, space });
        ui.load();
    };
    ui.send(Message::Counted { id: 0, tree: Arc::default(), space: None });
    assert!(ui.app.counting().is_some(), "an old count is ignored");
    count(&mut ui);
    let names: Vec<_> = ui.app.tab().shown.iter().take(4).map(|e| e.name.clone()).collect();
    assert_eq!(names, [".hidden", "Projects", "Music", "backup.tar.gz"]);
    assert!(ui.app.pane_size().height < before);
    let music = ui.item("Music");
    ui.click(music, Button::Left);
    assert_eq!(ui.selected(), ["Music"], "the rows are where they are drawn");
    ui.shot("usage");
    ui.click(music, Button::Right);
    ui.shot("usage-menu");
    ui.send(Message::CloseMenu);

    // Folders inside are known already, and leaving and coming back does not count again.
    ui.send(Message::Act(Action::Open));
    assert_eq!(ui.app.tab().location, Location::Usage(root.join("Music")));
    assert!(ui.app.counting().is_none() && ui.app.tab().shown[0].name == "a.flac");
    ui.send(Message::Act(Action::Up));
    assert_eq!((ui.app.title(), ui.selected()), ("Space in Demo".into(), vec!["Music".into()]));
    ui.send(Message::Act(Action::Usage));
    assert_eq!(ui.app.tab().location, Location::Dir(root.clone()), "shows the files of this folder");
    ui.send(Message::Act(Action::Back));
    assert!(ui.app.counting().is_none() && !ui.app.tab().shown.is_empty());

    ui.send(Message::Act(Action::Clean));
    assert!(matches!(ui.app.dialog, Some(Dialog::Clean { found: None, .. })));
    let junk = |why, path: &str, size| Junk { why, path: root.join(path), size };
    ui.send(Message::Junk(Arc::new(vec![
        junk(Why::Large, "backup.tar.gz", 5_000_000),
        junk(Why::Build, "Projects/kamina/target", 9_000_000),
        junk(Why::Cache, ".cache/browser", 1_700_000_000),
        junk(Why::Cache, ".cache/thumbnails", 320_000_000),
        junk(Why::Trash, "Trash", 2_500_000_000),
    ])));
    ui.named(Named::Enter);
    assert!(matches!(ui.app.dialog, Some(Dialog::Clean { sure: false, .. })), "nothing is chosen by itself");
    ui.shot("clean-empty");
    ui.send(Message::ChooseAllJunk(Why::Cache));
    ui.send(Message::ChooseJunk(1));
    ui.shot("clean");
    ui.send(Message::Set("", "language", "ru".into()));
    ui.shot("clean-ru");
    ui.send(Message::Set("", "language", "en".into()));
    ui.send(Message::ChooseAllJunk(Why::Cache));
    ui.named(Named::Enter);
    ui.shot("clean-sure");
    let target = root.join("Projects/kamina/target");
    assert!(target.exists() && matches!(ui.app.dialog, Some(Dialog::Clean { sure: true, .. })), "asks once more");
    ui.named(Named::Enter);
    wait(|| !target.exists());
    assert!(ui.app.dialog.is_none() && root.join("backup.tar.gz").exists());

    ui.send(Message::Set("", "language", "ru".into()));
    ui.send(Message::SetTheme("rose-pine-dawn".into()));
    ui.shot("usage-light-ru");
    ui.send(Message::Resized(Size::new(480.0, 600.0)));
    ui.shot("usage-narrow");
}

/// Runs the real background work, which the other tests leave out.
fn run(ui: &mut Ui, mut tasks: Vec<iced::Task<Message>>) {
    use iced::futures::StreamExt;
    use iced_test::runtime::{Action as Effect, task};
    while let Some(task) = tasks.pop() {
        let Some(mut stream) = task::into_stream(task) else { continue };
        while let Ok(Some(effect)) = ui.runtime.block_on(async {
            tokio::time::timeout(Duration::from_millis(500), stream.next()).await
        }) {
            if let Effect::Output(message) = effect {
                tasks.push(ui.app.update(message));
            }
        }
    }
}

#[test]
fn counting_reaches_the_window() {
    let mut ui = Ui::new("");
    let handle = ui.runtime.handle().clone();
    fs::write(ui.root.join("Music/a.flac"), vec![1; 5_000_000]).unwrap();
    let guard = handle.enter();
    let tasks = vec![ui.app.update(Message::Act(Action::Usage))];
    run(&mut ui, tasks);
    drop(guard);
    assert!(ui.app.counting().is_none() && !ui.app.tab().loading);
    let first = &ui.app.tab().shown[0];
    assert_eq!((first.name.as_str(), first.size >= 5_000_000), ("Music", true));
    // Deleting it changes the sums without counting everything again.
    let before = ui.app.usage_here().unwrap().size;
    let guard = handle.enter();
    let tasks = vec![ui.app.start_job(crate::ops::Job::Delete(vec![ui.root.join("Music/a.flac")]))];
    run(&mut ui, tasks);
    drop(guard);
    let after = ui.app.usage_here().unwrap().size;
    assert!(before - after >= 5_000_000, "{before} {after}");
    ui.send(Message::Act(Action::Usage));
    ui.app.tab_mut().back.clear();
    ui.send(Message::Nothing);
    assert!(ui.app.usage.is_none(), "nothing is kept when no tab needs it");
}
