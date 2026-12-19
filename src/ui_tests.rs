use crate::app::{App, Dialog, Drag, HEADER, Message, listen};
use crate::config::Mode;
use crate::entry::{self, Location};
use crate::keys::Action;
use crate::view::view;
use iced::advanced::mouse::Button;
use iced::keyboard::{self, Key, Modifiers, key::Code, key::Named, key::Physical};
use iced::{Event, Point, Size, event, mouse, window};
use iced_test::Simulator;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Ui {
    app: App,
    root: PathBuf,
    cursor: Point,
    _temp: tempfile::TempDir,
    runtime: tokio::runtime::Runtime,
}

impl Ui {
    fn new(config: &str) -> Self {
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
        let (app, _) = App::new(config_dir, Location::Dir(root.clone()), None);
        drop(guard);
        let mut ui = Self { app, root, cursor: Point::ORIGIN, _temp: temp, runtime };
        ui.load();
        ui
    }

    fn send(&mut self, message: Message) {
        let guard = self.runtime.enter();
        let before = (self.app.tab().id, self.app.tab().location.clone());
        let _ = self.app.update(message);
        drop(guard);
        if before != (self.app.tab().id, self.app.tab().location.clone()) {
            self.load();
        }
    }

    fn load(&mut self) {
        let (id, location) = (self.app.tab().id, self.app.tab().location.clone());
        let result = entry::list(&location).map(|l| l.into_iter().map(Arc::new).collect());
        let _ = self.app.loaded(id, &location, result);
    }

    fn events(&mut self, events: &[Event]) {
        let settings = iced::Settings { default_font: test_font(), ..Default::default() };
        let mut simulator = Simulator::with_size(settings, self.app.size, view(&self.app));
        simulator.point_at(self.cursor);
        let _ = simulator.simulate(events.to_vec());
        let messages: Vec<_> = simulator.into_messages().collect();
        for message in messages {
            self.send(message);
        }
    }

    fn move_to(&mut self, to: Point) {
        self.cursor = to;
        self.events(&[Event::Mouse(mouse::Event::CursorMoved { position: to })]);
    }

    fn click(&mut self, at: Point, button: Button) {
        self.move_to(at);
        self.events(&[
            Event::Mouse(mouse::Event::ButtonPressed(button)),
            Event::Mouse(mouse::Event::ButtonReleased(button)),
        ]);
    }

    fn press(&mut self, key: Key, physical: Code, mods: Modifiers) {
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

    fn named(&mut self, key: Named) {
        self.press(Key::Named(key), Code::F35, Modifiers::empty());
    }

    fn item(&self, name: &str) -> Point {
        let index = self.app.tab().shown.iter().position(|e| e.name == name).unwrap();
        let at = self.app.geometry().rect(index).center();
        let origin = self.app.pane_origin();
        Point::new(origin.x + at.x, origin.y + at.y - self.app.tab().scroll)
    }

    fn selected(&self) -> Vec<String> {
        self.app.selection().iter().map(|e| e.name.clone()).collect()
    }

    fn shot(&mut self, name: &str) {
        let Some(dir) = std::env::var_os("KAMINA_SHOTS") else { return };
        let settings = iced::Settings { default_font: test_font(), ..Default::default() };
        let mut simulator = Simulator::with_size(settings, self.app.size, view(&self.app));
        simulator.point_at(self.cursor);
        let file = Path::new(&dir).join(name);
        assert!(simulator.snapshot(&self.app.theme()).unwrap().matches_image(file).unwrap());
    }
}

fn test_font() -> iced::Font {
    match crate::font() {
        iced::Font::DEFAULT => iced::Font::with_name("Adwaita Sans"),
        font => font,
    }
}

fn wait(what: impl Fn() -> bool) {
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
    if ui.app.themes.iter().any(|t| t.id == "caelestia") {
        ui.send(Message::SetTheme("caelestia".into()));
        ui.shot("grid-caelestia");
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
    ui.events(&fingers(&[(30.0, 2.0), (0.0, 0.0)]));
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
