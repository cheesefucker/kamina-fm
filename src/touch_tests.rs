//! Fingers, a pen and the tablet mode in the whole window.
use crate::app::{Dialog, Drag, Message};
use crate::config::Mode;
use crate::dnd::Event as Dnd;
use crate::entry::Location;
use crate::keys::Action;
use crate::touch::Pen;
use crate::ui_tests::{Ui, wait};
use iced::advanced::mouse::Button;
use iced::keyboard::key::Named;
use iced::touch::{Event as Touch, Finger};
use iced::{Event, Point, Size, Vector, window};
use std::time::{Duration, Instant};

/// Long enough for a slow computer, too: the window is built after the events.
const HOLD: u64 = 5000;
const ONE: Finger = Finger(1);
const TWO: Finger = Finger(2);

fn down(id: Finger, position: Point) -> Event {
    Event::Touch(Touch::FingerPressed { id, position })
}

fn to(id: Finger, position: Point) -> Event {
    Event::Touch(Touch::FingerMoved { id, position })
}

fn up(id: Finger, position: Point) -> Event {
    Event::Touch(Touch::FingerLifted { id, position })
}

/// The next frame, this much later.
fn after(ms: u64) -> Event {
    Event::Window(window::Event::RedrawRequested(Instant::now() + Duration::from_millis(ms)))
}

fn tap(ui: &mut Ui, at: Point) {
    ui.events(&[down(ONE, at), after(10), up(ONE, at), after(20)]);
}

fn hold(ui: &mut Ui, at: Point) {
    ui.events(&[down(ONE, at), after(HOLD), up(ONE, at), after(HOLD + 20)]);
}

fn pen(ui: &mut Ui, steps: &[Pen]) {
    for step in steps {
        ui.send(Message::Dnd(Dnd::Pen(*step)));
        ui.events(&[after(0)]);
    }
}

fn hover(at: Point) -> Pen {
    Pen::Move { x: at.x, y: at.y }
}

fn many(ui: &mut Ui, count: usize) {
    for n in 0..count {
        std::fs::write(ui.root.join(format!("file {n:03}.txt")), "").unwrap();
    }
    ui.load();
}

#[test]
fn a_finger_opens_in_one_tap() {
    let mut ui = Ui::new("");
    let projects = ui.item("Projects");
    tap(&mut ui, projects);
    assert_eq!(ui.app.title(), "Projects");
    ui.named(Named::BrowserBack);
    assert_eq!(ui.app.title(), "Demo", "chili-shell swipes back with this key");
    ui.named(Named::BrowserForward);
    assert_eq!(ui.app.title(), "Projects");
    // The places at the side.
    tap(&mut ui, Point::new(60.0, 75.0));
    assert_eq!(ui.app.tab().location, Location::Dir(crate::places::home()));
}

#[test]
fn holding_opens_the_menu_of_a_laptop() {
    let mut ui = Ui::new("");
    let notes = ui.item("notes.txt");
    hold(&mut ui, notes);
    assert_eq!(ui.selected(), ["notes.txt"]);
    assert!(ui.app.menu.is_some() && !ui.app.selecting);
    // A tap beside the menu closes it and does nothing else.
    tap(&mut ui, Point::new(300.0, 690.0));
    assert!(ui.app.menu.is_none());
    hold(&mut ui, Point::new(60.0, 75.0));
    assert!(ui.app.menu.is_some(), "places have a menu, too");
    assert_eq!(ui.app.title(), "Demo", "and lifting the finger does not open them");
    ui.named(Named::BrowserBack);
    assert!(ui.app.menu.is_none());
    assert_eq!(ui.app.title(), "Demo");
}

#[test]
fn a_tablet_selects_with_taps() {
    let mut ui = Ui::new("");
    ui.send(Message::Tablet(true));
    let (notes, song) = (ui.item("notes.txt"), ui.item("song.mp3"));
    ui.shot("tablet");
    hold(&mut ui, notes);
    assert!(ui.app.menu.is_none() && ui.app.selecting);
    let song_now = ui.item("song.mp3");
    assert_eq!(song, song_now, "the bar does not move the files");
    tap(&mut ui, song);
    assert_eq!(ui.selected(), ["notes.txt", "song.mp3"]);
    ui.shot("tablet-selected");
    let music = ui.item("Music");
    tap(&mut ui, music);
    assert_eq!(ui.selected().len(), 3, "folders are added as well");
    tap(&mut ui, music);
    tap(&mut ui, notes);
    assert_eq!(ui.selected(), ["song.mp3"]);
    ui.send(Message::More);
    assert!(ui.app.menu.is_some());
    ui.shot("tablet-menu");
    ui.named(Named::BrowserBack);
    assert!(ui.app.menu.is_none() && ui.app.selecting);
    ui.named(Named::BrowserBack);
    assert!(!ui.app.selecting && ui.selected().is_empty() && !ui.app.deeds());
    assert_eq!(ui.app.title(), "Demo");

    hold(&mut ui, song);
    tap(&mut ui, song);
    assert!(!ui.app.selecting, "nothing is left to select");
    tap(&mut ui, music);
    assert_eq!(ui.app.title(), "Music");
    ui.send(Message::Act(Action::Back));
    hold(&mut ui, song);
    ui.send(Message::Act(Action::Copy));
    assert!(ui.app.pasting && ui.app.deeds() && !ui.app.selecting);
    ui.shot("tablet-paste");
    tap(&mut ui, music);
    let dest = ui.root.join("Music");
    ui.send(Message::Act(Action::Paste));
    // The clipboard is read in the background, which is not there.
    let clip = ui.app.clip.clone();
    ui.send(Message::ClipRead { clip, unavailable: false, dest, link: false });
    let copied = ui.root.join("Music/song.mp3");
    wait(|| copied.exists());
    assert!(!ui.app.deeds());
    hold(&mut ui, Point::new(900.0, 600.0));
    assert!(ui.app.menu.is_some(), "the menu of the folder");
    ui.send(Message::CloseMenu);
    ui.send(Message::Tablet(false));
    assert!(!ui.app.large());
}

#[test]
fn a_finger_scrolls_and_throws() {
    let mut ui = Ui::new("");
    many(&mut ui, 300);
    let at = |y| Point::new(700.0, y);
    ui.events(&[down(ONE, at(600.0)), to(ONE, at(560.0)), to(ONE, at(500.0)), to(ONE, at(500.0)), after(0)]);
    assert_eq!(ui.app.tab().scroll, 100.0, "the files stay below the finger");
    assert!(ui.selected().is_empty() && matches!(ui.app.drag, Drag::None));
    ui.send(Message::Act(Action::GoTop));
    let mut events = vec![down(ONE, at(600.0))];
    events.extend((1..8).map(|n| to(ONE, at(600.0 - 20.0 * n as f32))));
    events.push(up(ONE, at(460.0)));
    events.extend((1..30).map(|n| after(16 * n)));
    ui.app.tab_mut().scroll = 0.0;
    ui.events(&events);
    assert!(ui.app.tab().scroll > 400.0, "{}", ui.app.tab().scroll);
    assert_eq!(ui.app.title(), "Demo");
}

#[test]
fn a_finger_swipes_back_and_pinches() {
    let mut ui = Ui::new("");
    ui.send(Message::Go(Location::Dir(ui.root.join("Music"))));
    let at = |x| Point::new(x, 400.0);
    ui.events(&[down(ONE, at(500.0)), to(ONE, at(560.0)), to(ONE, at(620.0)), up(ONE, at(620.0))]);
    assert_eq!(ui.app.title(), "Demo");
    let zoom = ui.app.zoom;
    ui.events(&[down(ONE, at(500.0)), down(TWO, at(600.0)), to(TWO, at(640.0)), up(TWO, at(640.0)), up(ONE, at(500.0))]);
    assert!(ui.app.zoom > zoom * 1.2, "{} {zoom}", ui.app.zoom);
    assert_eq!(ui.app.title(), "Demo");
    assert_eq!(ui.selected(), ["Music"], "only the folder that was left");
}

#[test]
fn a_held_file_is_carried() {
    for tablet in [false, true] {
        let mut ui = Ui::new("");
        ui.send(Message::Tablet(tablet));
        let (song, music) = (ui.item("song.mp3"), ui.item("Music"));
        let between = song + (music - song) * 0.5;
        ui.events(&[down(ONE, song), after(HOLD), to(ONE, between), to(ONE, music), after(HOLD + 20)]);
        ui.shot(&format!("carried-{tablet}"));
        let mut ui = Ui::new("");
        ui.send(Message::Tablet(tablet));
        ui.events(&[down(ONE, song), after(HOLD), to(ONE, between), to(ONE, music), to(ONE, music), up(ONE, music)]);
        let moved = ui.root.join("Music/song.mp3");
        wait(|| moved.exists());
        assert!(matches!(ui.app.drag, Drag::None) && ui.app.menu.is_none());

        ui.load();
        let notes = ui.item("notes.txt");
        ui.events(&[down(ONE, notes), after(HOLD), to(ONE, music), Event::Touch(Touch::FingerLost { id: ONE, position: music })]);
        assert!(matches!(ui.app.drag, Drag::None));
        assert!(ui.root.join("notes.txt").exists(), "a finger that was taken away moves nothing");
    }
}

#[test]
fn the_mouse_goes_on_after_a_drag_to_other_windows() {
    let mut ui = Ui::new("");
    let (song, notes) = (ui.item("song.mp3"), ui.item("notes.txt"));
    ui.events(&[down(ONE, song), after(HOLD), to(ONE, song + Vector::new(30.0, 0.0))]);
    // The compositor has it now, and the finger is never heard of again.
    crate::hit::release();
    ui.app.drag = Drag::None;
    ui.click(notes, Button::Left);
    assert_eq!(ui.selected(), ["notes.txt"]);
    let music = ui.item("Music");
    tap(&mut ui, music);
    assert_eq!(ui.app.title(), "Music");
}

#[test]
fn menus_of_the_filters_open() {
    for finger in [false, true] {
        let mut ui = Ui::new("");
        ui.send(Message::Tablet(finger));
        ui.send(Message::Act(Action::Search));
        let y = ui.app.header() + ui.app.filters_height() / 2.0 - 3.0;
        let mut opened = false;
        for x in (260..900).step_by(40) {
            let at = Point::new(x as f32, y);
            if finger { tap(&mut ui, at) } else { ui.click(at, Button::Left) }
            if ui.app.menu.is_some() {
                ui.shot(&format!("filter-menu-{finger}"));
                opened = true;
                break;
            }
        }
        assert!(opened, "finger: {finger}");
    }
}

#[test]
fn a_pen_clicks_drags_and_holds() {
    let mut ui = Ui::new("");
    let notes = ui.item("notes.txt");
    pen(&mut ui, &[hover(notes), Pen::Down, Pen::Up]);
    assert_eq!(ui.selected(), ["notes.txt"]);
    assert_eq!(ui.app.title(), "Demo");
    let song = ui.item("song.mp3");
    pen(&mut ui, &[hover(song), Pen::Button { code: 0x14b, pressed: true }, Pen::Button { code: 0x14b, pressed: false }]);
    assert_eq!(ui.selected(), ["song.mp3"]);
    assert!(ui.app.menu.is_some(), "the button of the pen");
    ui.send(Message::CloseMenu);
    // A frame around files.
    let corner = Point::new(ui.app.pane_origin().x + 2.0, ui.app.pane_origin().y + 2.0);
    pen(&mut ui, &[hover(corner), Pen::Down, hover(corner + Vector::new(330.0, 100.0)), Pen::Up]);
    assert!(ui.selected().len() >= 2, "{:?}", ui.selected());

    ui.send(Message::Tablet(true));
    let music = ui.item("Music");
    pen(&mut ui, &[hover(music), Pen::Down, Pen::Up]);
    assert_eq!(ui.app.title(), "Music", "one tap is enough on a tablet");
    ui.send(Message::Act(Action::Back));
    for step in [hover(song), Pen::Down] {
        ui.send(Message::Dnd(Dnd::Pen(step)));
    }
    ui.events(&[after(0), after(HOLD)]);
    assert!(ui.app.selecting);
    let song = ui.item("song.mp3");
    let music = ui.item("Music");
    let steps = [hover(song), Pen::Down, hover(song + (music - song) * 0.5), hover(music), hover(music), Pen::Up, Pen::Leave];
    pen(&mut ui, &steps);
    let moved = ui.root.join("Music/song.mp3");
    wait(|| moved.exists());
}

#[test]
fn a_narrow_window_has_a_drawer() {
    let mut ui = Ui::new("");
    ui.send(Message::Tablet(true));
    ui.send(Message::Resized(Size::new(480.0, 800.0)));
    assert!(!ui.app.sidebar_visible());
    ui.shot("phone");
    let button = Point::new(30.0, ui.app.header() / 2.0);
    tap(&mut ui, button);
    assert!(ui.app.drawer);
    ui.shot("drawer");
    ui.named(Named::BrowserBack);
    assert!(!ui.app.drawer);
    tap(&mut ui, button);
    tap(&mut ui, Point::new(470.0, 500.0));
    assert!(!ui.app.drawer, "a tap beside it closes it");
    tap(&mut ui, button);
    let home = Point::new(60.0, ui.app.header() + 26.0);
    tap(&mut ui, home);
    assert_eq!(ui.app.tab().location, Location::Dir(crate::places::home()));
    assert!(!ui.app.drawer);
    ui.send(Message::Act(Action::Back));
    let notes = ui.item("notes.txt");
    hold(&mut ui, notes);
    ui.shot("phone-selected");
    ui.send(Message::Act(Action::ViewList));
    ui.shot("phone-list");
}

#[test]
fn files_stay_in_sight_when_the_screen_turns() {
    for mode in [Mode::Grid, Mode::List] {
        let mut ui = Ui::new("");
        many(&mut ui, 300);
        ui.send(Message::Resized(Size::new(1280.0, 800.0)));
        ui.app.tab_mut().mode = mode;
        let scroll = ui.app.geometry().row_top(20.min(ui.app.geometry().rows() - 8));
        ui.app.tab_mut().scroll = scroll;
        let first = |ui: &Ui| ui.app.geometry().visible(ui.app.tab().scroll);
        let before = ui.app.geometry().at(Point::new(60.0, scroll + 30.0)).unwrap();
        ui.send(Message::Tablet(true));
        assert!(first(&ui).contains(&before), "{mode:?} {before} {:?}", first(&ui));
        ui.send(Message::Resized(Size::new(800.0, 1280.0)));
        assert!(first(&ui).contains(&before), "{mode:?} {before} {:?}", first(&ui));
    }
}

#[test]
fn everything_is_large_for_fingers() {
    let mut ui = Ui::new("");
    ui.send(Message::Tablet(true));
    ui.send(Message::Resized(Size::new(1280.0, 800.0)));
    ui.send(Message::Act(Action::NewTab));
    ui.send(Message::Act(Action::ViewList));
    ui.shot("tablet-list");
    ui.send(Message::Act(Action::Preferences));
    ui.shot("tablet-preferences");
    assert!(matches!(ui.app.dialog, Some(Dialog::Preferences)));
    ui.named(Named::BrowserBack);
    assert!(ui.app.dialog.is_none());
    ui.send(Message::MainMenu);
    ui.shot("tablet-main-menu");
    ui.send(Message::CloseMenu);
    ui.send(Message::Act(Action::NewFolder));
    ui.shot("tablet-new-folder");
    ui.send(Message::CloseDialog);
    ui.send(Message::Resized(Size::new(800.0, 1280.0)));
    ui.shot("tablet-upright");
    ui.send(Message::Set("window", "touch", false.into()));
    assert!(!ui.app.large(), "whoever wants small controls gets them");
}
