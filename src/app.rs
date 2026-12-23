mod disk;
mod tools;

pub use tools::{Field, Item, Start, periods, sizes};

use crate::apps;
use crate::archive::{self, Format};
use crate::chooser::Chooser;
use crate::clip::{self, Clip};
use crate::config::{self, Config, Mode, Sort};
use crate::dnd;
use crate::entry::{self, Entry, Filter, Location};
use crate::folders::{self, Folders};
use crate::geometry::Geometry;
use crate::git;
use crate::hit::{Pointer, SWIPE_TIMEOUT};
use crate::i18n::{Noun, count};
use crate::icons::Icons;
use crate::keys::{self, Action, Combo, Keymap, Lookup, Target};
use crate::ops::{self, Answer, Control, Job, Reply, Undo};
use crate::places::{self, Bookmark, Drive, Refused, Space, UserDir};
use crate::preview::Content;
use crate::rename::{Pattern, Problem};
use crate::state::{self, State};
use crate::t;
use crate::theme::{self, Palette};
use crate::thumbs;
use crate::touch::{HOLD, Input, Source};
use crate::usage::{Folder, Junk, Why};
use iced::advanced::widget::operation::scrollable::AbsoluteOffset;
use iced::futures::SinkExt;
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::widget::{image, operation};
use iced::{Animation, Point, Rectangle, Size, Subscription, Task, event, mouse, window};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const HEADER: f32 = 56.0;
pub const TABS: f32 = 42.0;
pub const BANNER: f32 = 56.0;
pub const LIST_HEAD: f32 = 40.0;
pub const FILTERS: f32 = 44.0;
/// The bar with the buttons of the file chooser.
pub const CHOOSER: f32 = 60.0;
/// The line about the Git repository.
pub const GIT: f32 = 42.0;
/// The bar with what can be done to the selected files, for fingers.
pub const DEEDS: f32 = 76.0;
/// Windows below this width show the sidebar only over the files.
const NARROW: f32 = 620.0;
/// Space between the files and the edges of the window.
pub const GAP: f32 = 8.0;
pub const PATH_INPUT: &str = "path";
pub const SEARCH_INPUT: &str = "search";
pub const DIALOG_INPUT: &str = "dialog";
pub const NAME_INPUT: &str = "name";
pub const FILES: &str = "files";
/// How far two fingers have to move to go back.
pub const SWIPE: f32 = 90.0;
/// Touchpad distance for one zoom step.
const ZOOM_STEP: f32 = 45.0;
const LEAVE: Duration = Duration::from_millis(160);
const MAX_THUMBS: usize = 240;
const THUMB_JOBS: usize = 4;

pub type ThumbKey = (PathBuf, i64);

pub struct Tab {
    pub id: u64,
    pub location: Location,
    pub back: Vec<(Location, f32)>,
    pub forward: Vec<(Location, f32)>,
    pub entries: Vec<Arc<Entry>>,
    pub found: Vec<Arc<Entry>>,
    pub shown: Vec<Arc<Entry>>,
    pub selected: HashSet<PathBuf>,
    pub cursor: Option<usize>,
    pub anchor: Option<usize>,
    pub scroll: f32,
    pub mode: Mode,
    pub sort: Sort,
    pub descending: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub search: Option<String>,
    pub searching: bool,
    pub filter: Filter,
    /// The view to return to from a folder that has its own.
    base: Option<state::View>,
    fresh: Option<f32>,
    select_next: Vec<PathBuf>,
}

pub struct PathEdit {
    pub text: String,
    pub suggestions: Vec<String>,
    pub selected: Option<usize>,
}

/// Old and new paths, with what is wrong about the new ones.
pub type Plan = Vec<(PathBuf, PathBuf, Option<Problem>)>;

#[derive(Debug, Clone)]
pub enum Dialog {
    Rename { path: PathBuf, text: String },
    Create { folder: bool, text: String },
    Delete(Vec<Arc<Entry>>),
    EmptyTrash,
    Conflict { name: String, dir: bool, more: bool, all: bool, reply: mpsc::Sender<Reply> },
    Compress { items: Vec<PathBuf>, text: String, format: Format },
    ExtractTo { archives: Vec<PathBuf>, text: String },
    Password { name: String, wrong: bool, text: String, reply: mpsc::Sender<Option<String>> },
    Properties { entries: Vec<Arc<Entry>>, size: Option<(u64, u64)>, space: Option<Space>, commit: Option<git::Commit> },
    Git { part: GitPart, details: Option<Arc<git::Details>> },
    Preview { entry: Arc<Entry>, content: Option<Arc<Content>>, page: usize },
    Renames { entries: Vec<Arc<Entry>>, pattern: Pattern, plan: Arc<Plan> },
    Palette { items: Arc<Vec<Item>>, filter: String, selected: usize, jump: bool },
    Connect { address: String, user: String, password: String, refused: Option<Refused>, busy: bool },
    Unlock { drive: Drive, text: String, error: Option<String>, busy: bool },
    Overwrite(PathBuf),
    /// What can be deleted to free space, and whether the user already said yes once.
    Clean { found: Option<Arc<Vec<Junk>>>, chosen: HashSet<usize>, sure: bool },
    FolderIcon { paths: Vec<PathBuf>, filter: String },
    OpenWith { files: Vec<PathBuf>, apps: Vec<apps::App>, filter: String },
    Preferences,
    Shortcuts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitPart {
    Changes,
    Commits,
    Branches,
}

#[derive(Debug, Clone)]
pub enum MenuItem {
    Separator,
    Entry { label: String, hint: Option<String>, message: Message, danger: bool, checked: Option<bool> },
}

#[derive(Clone)]
pub struct Menu {
    pub at: Point,
    pub items: Vec<MenuItem>,
}

pub enum Drag {
    None,
    Pressed { from: Point, index: usize, tap: Tap },
    Items { paths: Vec<PathBuf>, at: Point, target: Option<usize> },
    Band { from: Point, to: Point, base: HashSet<PathBuf> },
}

/// What happens to a pressed file if it is let go where it was.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tap {
    Nothing,
    Select,
    Open,
    /// Adds the file to the selection, or takes it out.
    Toggle,
    /// Opens the menu at this place of the window.
    Menu(Point),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    Dir(PathBuf),
    Trash,
}

#[derive(Clone)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub undo: bool,
    pub error: bool,
}

/// Files that are dragged over the window by the compositor.
pub struct Incoming {
    at: Point,
    movable: bool,
    dropped: bool,
    answer: Option<Option<dnd::Action>>,
    /// Whether the files are on the same drive as a folder, for the last folder that was checked.
    near: Option<(PathBuf, bool)>,
}

pub struct Swipe {
    distance: f32,
    last: Instant,
    /// The folder is already changing; keeps the old one in place until then.
    done: bool,
}

/// Popups that were just closed and still fade out.
pub struct Leaving<T>(Option<(T, Instant)>);

impl<T> Leaving<T> {
    pub fn get(&self) -> Option<&T> {
        self.0.as_ref().filter(|(_, since)| since.elapsed() < LEAVE).map(|(popup, _)| popup)
    }

    fn update(&mut self, old: Option<T>, open: bool) {
        if open {
            self.0 = None;
        } else if let Some(old) = old {
            self.0 = Some((old, Instant::now()));
        }
    }
}

/// Whether a job is new, or takes back or repeats an old one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    New,
    Back,
    Again,
}

pub struct Operation {
    pub id: u64,
    pub label: &'static str,
    pub name: String,
    pub progress: f32,
    pub visible: bool,
    pub paused: bool,
    /// Whether it can be held. Programs that unpack rare archives cannot.
    pub pausable: bool,
    /// Bytes that are done and their sum, when the job counts bytes.
    pub bytes: Option<(u64, u64)>,
    /// Bytes per second.
    pub speed: f32,
    sample: (Instant, u64),
    way: Way,
    /// Paths that are different afterwards.
    touched: Vec<PathBuf>,
    control: Arc<Control>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterPart {
    Kind,
    Size,
    Date,
}

#[derive(Debug, Clone)]
pub enum Message {
    Key { combos: Vec<Combo>, named: Option<Named>, text: Option<String>, captured: bool },
    Mods(Modifiers),
    Opened(window::Id, Size),
    Resized(Size),
    Dnd(dnd::Event),
    Dropped,
    FileDropped(PathBuf),
    FilesDropped,
    Focused,
    Pane(Pointer),
    Hover(Option<usize>),
    Scrolled(f32),
    Over(Option<Spot>),
    Act(Action),
    Run(usize),
    Go(Location),
    GoIn(Location, bool),
    Place { location: Location, device: Option<String>, pointer: Pointer },
    MountDone(Result<PathBuf, String>),
    Mount(String),
    /// Unmounts a drive, and turns its disk off if the flag is set.
    Unmount(String, bool),
    UnmountDone(Result<bool, String>),
    Drives(Vec<Drive>, Option<Space>),
    Unlocked(Result<PathBuf, String>),
    Connected(Result<PathBuf, Refused>),
    Server(String),
    Field(Field, String),
    Previewed { path: PathBuf, page: usize, content: Arc<Content> },
    PreviewPage(usize),
    Pick(usize),
    Jumps(Vec<PathBuf>),
    Git { tab: u64, dir: PathBuf, marks: HashMap<PathBuf, git::Status>, repo: Option<Arc<git::Repo>> },
    GitDetails(PathBuf, Arc<git::Details>),
    GitPart(GitPart),
    /// Shows a changed file in its folder.
    GitShow(PathBuf),
    LastCommit(PathBuf, Option<git::Commit>),
    Filter(Filter),
    FilterMenu(FilterPart, Point),
    SetMode(PathBuf, u32),
    Pause(u64),
    Chosen,
    ChooserName(String),
    ChooserFilters(Point),
    ChooserFilter(usize),
    RemoveBookmark(PathBuf),
    Loaded { tab: u64, location: Location, result: Result<Vec<Arc<Entry>>, String> },
    Found { tab: u64, generation: u64, entries: Vec<Arc<Entry>>, done: bool },
    Changed,
    ConfigChanged,
    PathEdit(String),
    PathSubmit,
    PathPick(usize),
    Completions { text: String, list: Vec<String> },
    SearchEdit(String),
    SortBy(Sort),
    Descending(bool),
    Thumb { key: ThumbKey, handle: Option<image::Handle> },
    Op(ops::Event),
    Answer(Answer),
    AnswerAll(bool),
    Format(Format),
    Frame(Instant),
    SwipeCheck,
    Cancel(u64),
    ShowOp(u64),
    DialogText(String),
    DialogSubmit,
    CloseDialog,
    CloseMenu,
    MainMenu,
    ViewMenu,
    ClipRead { clip: Option<Clip>, unavailable: bool, dest: PathBuf, link: bool },
    ClipData { data: Arc<Vec<u8>>, ext: &'static str, dest: PathBuf },
    FolderSize(Vec<PathBuf>, (u64, u64), Option<Space>),
    Apps { files: Vec<PathBuf>, apps: Vec<apps::App> },
    Launch(apps::App, Vec<PathBuf>),
    Tab(usize),
    CloseTab(usize),
    SetTheme(String),
    SetIcons(String),
    /// Gives the folders of the dialog a picture: a name, nothing for an empty one, or the automatic one.
    SetFolderIcon(Option<&'static str>),
    Counted { id: u64, tree: Arc<Folder>, space: Option<Space> },
    Junk(Arc<Vec<Junk>>),
    ChooseJunk(usize),
    ChooseAllJunk(Why),
    Looked(Vec<(PathBuf, i64, Option<folders::Content>)>),
    SetOpacity(f32),
    SetSidebarOpacity(f32),
    SaveOpacity,
    Set(&'static str, &'static str, toml_edit::Value),
    ToastExpired(u64),
    CloseToast,
    UndoLast,
    Restore,
    /// The computer became a tablet, or a laptop again.
    Tablet(bool),
    Pinch(f32),
    /// The compositor took the fingers away in the middle of something.
    TouchLost,
    Deselect,
    /// The menu for the selected files, from the bar below them.
    More,
    /// Does not offer to paste any more.
    NoPaste,
    Nothing,
}

pub struct App {
    pub config: Config,
    pub config_dir: PathBuf,
    pub themes: Vec<Palette>,
    pub palette: Palette,
    pub icons: Icons,
    pub folders: Folders,
    pub icon_themes: Vec<String>,
    pub keymap: Keymap,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub size: Size,
    pub mods: Modifiers,
    pub hidden: bool,
    pub zoom: f32,
    pub sidebar: bool,
    pub hovered: Option<usize>,
    pub over: Option<Spot>,
    pub drag: Drag,
    pub path_edit: Option<PathEdit>,
    pub dialog: Option<Dialog>,
    pub menu: Option<Menu>,
    pub toast: Option<Toast>,
    pub operations: Vec<Operation>,
    pub old_menu: Leaving<Menu>,
    pub old_dialog: Leaving<Dialog>,
    pub old_toast: Leaving<Toast>,
    pub swipe: Option<Swipe>,
    pub incoming: Option<Incoming>,
    outgoing: Option<Vec<PathBuf>>,
    pub inputs: RefCell<Vec<Input>>,
    pub source: Cell<Source>,
    /// What chili-shell says about the computer.
    tablet: bool,
    /// Taps add files to the selection instead of opening them.
    pub selecting: bool,
    /// Offers to put the copied files here.
    pub pasting: bool,
    /// The sidebar lies over the files of a narrow window.
    pub drawer: bool,
    received: Vec<PathBuf>,
    /// Changes whenever the file view shows something else, with the side it comes from.
    pub scene: (u64, f32),
    direction: f32,
    sidebar_motion: Animation<bool>,
    now: Instant,
    zoom_rest: f32,
    /// The size of the icons between two of its steps.
    pinched: Option<f32>,
    format: Format,
    pub user_dirs: Vec<UserDir>,
    pub bookmarks: Vec<Bookmark>,
    pub drives: Vec<Drive>,
    pub thumbs: HashMap<ThumbKey, Option<image::Handle>>,
    thumb_jobs: HashSet<ThumbKey>,
    pub clip: Option<Clip>,
    undo: Vec<Undo>,
    redo: Vec<Undo>,
    pub state: State,
    state_file: PathBuf,
    closed: Vec<Closed>,
    pub marks: HashMap<PathBuf, git::Status>,
    pub repo: Option<Arc<git::Repo>>,
    pub root_space: Option<Space>,
    pub chooser: Option<Chooser>,
    pub usage: Option<disk::Usage>,
    /// Opens the cleaning dialog as soon as everything is counted.
    clean_next: bool,
    pending: Vec<Vec<Combo>>,
    conflicts: Vec<Dialog>,
    search_generation: Arc<AtomicU64>,
    /// Shows the properties of the first files as soon as they are loaded.
    start_properties: bool,
    next_id: u64,
}

/// A closed tab with its history.
type Closed = (Location, Vec<(Location, f32)>, Vec<(Location, f32)>);

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

fn background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    map: impl FnOnce(T) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(blocking(work), move |out| out.map_or(Message::Nothing, map))
}

impl App {
    pub fn new(config_dir: PathBuf, start: Start) -> (Self, Task<Message>) {
        let mut errors = Vec::new();
        if let Err(e) = config::ensure(&config_dir) {
            errors.push(format!("{}: {e}", config_dir.display()));
        }
        let config = Config::load(&config_dir.join("config.toml")).unwrap_or_else(|e| {
            errors.push(e);
            Config::default()
        });
        crate::i18n::choose(&config.language);
        let state_file = if cfg!(test) { config_dir.join("state.json") } else { state::file() };
        let (themes, theme_errors) = theme::available(&config_dir.join("themes"));
        errors.extend(theme_errors);
        let user_dirs = places::user_dirs();
        let palette = themes[0].clone();
        let mut app = Self {
            icons: Icons::new(&palette, "kamina", &user_dirs),
            folders: Folders::default(),
            size: Size::new(config.window.width, config.window.height),
            hidden: config.view.show_hidden,
            zoom: config.view.icon_size,
            sidebar: config.sidebar.show,
            sidebar_motion: Animation::new(config.sidebar.show).quick(),
            config,
            config_dir,
            themes,
            palette,
            icon_themes: Vec::new(),
            keymap: Keymap::default(),
            tabs: Vec::new(),
            active: 0,
            mods: Modifiers::empty(),
            hovered: None,
            over: None,
            drag: Drag::None,
            path_edit: None,
            dialog: None,
            menu: None,
            toast: None,
            operations: Vec::new(),
            old_menu: Leaving(None),
            old_dialog: Leaving(None),
            old_toast: Leaving(None),
            swipe: None,
            incoming: None,
            outgoing: None,
            inputs: RefCell::default(),
            source: Cell::default(),
            tablet: false,
            selecting: false,
            pasting: false,
            drawer: false,
            received: Vec::new(),
            scene: (0, 0.0),
            direction: 0.0,
            now: Instant::now(),
            zoom_rest: 0.0,
            pinched: None,
            format: Format::Zip,
            user_dirs,
            bookmarks: places::bookmarks(),
            drives: Vec::new(),
            thumbs: HashMap::new(),
            thumb_jobs: HashSet::new(),
            clip: None,
            undo: Vec::new(),
            redo: Vec::new(),
            state: State::load(&state_file),
            state_file,
            closed: Vec::new(),
            marks: HashMap::new(),
            repo: None,
            root_space: None,
            chooser: start.chooser.map(Chooser::new),
            usage: None,
            clean_next: false,
            pending: Vec::new(),
            conflicts: Vec::new(),
            search_generation: Arc::default(),
            start_properties: false,
            next_id: 0,
        };
        errors.extend(app.apply_config());
        let mut tasks = vec![app.open_start(start.location), app.refresh_drives()];
        app.tab_mut().select_next.extend(start.select);
        app.start_properties = start.properties;
        if let Some(chooser) = app.chooser.as_ref().filter(|c| c.request.save) {
            let stem = chooser.name.rfind('.').filter(|i| *i > 0).map_or(chooser.name.len(), |i| i);
            let end = chooser.name[..stem].chars().count();
            tasks.push(operation::focus(NAME_INPUT).chain(operation::select_range(NAME_INPUT, 0, end)));
        }
        if !errors.is_empty() {
            tasks.push(app.fail(errors.join("\n")));
        }
        (app, Task::batch(tasks))
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn title(&self) -> String {
        match &self.chooser {
            Some(chooser) if !chooser.request.title.is_empty() => chooser.request.title.clone(),
            _ => self.tab().location.title(),
        }
    }

    pub fn theme(&self) -> iced::Theme {
        self.palette.iced()
    }

    /// Derives palette, icons and shortcuts from the config.
    fn apply_config(&mut self) -> Vec<String> {
        crate::i18n::choose(&self.config.language);
        let mut errors = Vec::new();
        match self.themes.iter().find(|t| t.id == self.config.theme) {
            Some(found) => self.palette = found.clone(),
            None => errors.push(t!("Theme '{}' was not found", self.config.theme)),
        }
        self.icons = Icons::new(&self.palette, &self.config.icon_theme, &self.user_dirs);
        if self.config.icon_theme != "kamina" && !self.icons.found() {
            errors.push(t!("Icon theme '{}' was not found", self.config.icon_theme));
        }
        let (keymap, key_errors) = Keymap::new(&self.config);
        self.keymap = keymap;
        errors.extend(key_errors);
        errors
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut config_dirs = vec![self.config_dir.clone(), self.config_dir.join("themes")];
        if let Ok(real) = std::fs::canonicalize(self.config_dir.join("config.toml"))
            && let Some(parent) = real.parent()
        {
            config_dirs.push(parent.to_path_buf());
        }
        if self.config.theme == "caelestia"
            && let Some(parent) = theme::caelestia_file().parent()
        {
            config_dirs.push(parent.to_path_buf());
        }
        config_dirs.sort();
        config_dirs.dedup();
        let files = match &self.tab().location {
            Location::Dir(path) | Location::Usage(path) => path.clone(),
            Location::Trash => places::xdg("XDG_DATA_HOME", ".local/share").join("Trash/info"),
            Location::Recent => self.state_file.parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        let files: Vec<_> = std::iter::once(files).chain(self.repo.as_ref().map(|r| r.data.clone())).collect();
        let frames = if self.sidebar_motion.is_animating(self.now) {
            window::frames().map(Message::Frame)
        } else {
            Subscription::none()
        };
        let swipe = if self.swipe.is_some() {
            iced::time::every(Duration::from_millis(250)).map(|_| Message::SwipeCheck)
        } else {
            Subscription::none()
        };
        Subscription::batch([
            event::listen_with(listen),
            Subscription::run(dnd::events),
            Subscription::run(crate::shell::events),
            frames,
            swipe,
            Subscription::run_with((false, files), watch),
            Subscription::run_with((true, config_dirs), watch),
        ])
    }

    pub fn sidebar_visible(&self) -> bool {
        self.sidebar && !self.narrow()
    }

    pub fn sidebar_width(&self) -> f32 {
        if self.narrow() {
            return 0.0;
        }
        (self.config.sidebar.width * self.sidebar_motion.interpolate(0.0, 1.0, self.now)).round()
    }

    pub fn narrow(&self) -> bool {
        self.size.width < NARROW
    }

    /// Whether everything is large enough for fingers.
    pub fn large(&self) -> bool {
        match self.config.window.touch {
            config::AutoBool::Set(on) => on,
            config::AutoBool::Auto(_) => self.tablet,
        }
    }

    /// The first size for a mouse, the second one for fingers.
    pub fn fit(&self, mouse: f32, finger: f32) -> f32 {
        if self.large() { finger } else { mouse }
    }

    pub fn header(&self) -> f32 {
        self.fit(HEADER, 68.0)
    }

    pub fn tabs_height(&self) -> f32 {
        self.fit(TABS, 56.0)
    }

    pub fn list_head(&self) -> f32 {
        self.fit(LIST_HEAD, 48.0)
    }

    pub fn filters_height(&self) -> f32 {
        self.fit(FILTERS, 60.0)
    }

    pub fn git_height(&self) -> f32 {
        self.fit(GIT, 56.0)
    }

    pub fn menu_row(&self) -> f32 {
        self.fit((self.line() * 1.8).round(), (self.line() * 2.6).round().max(48.0))
    }

    /// Whether the bar with what can be done to files is there.
    pub fn deeds(&self) -> bool {
        self.chooser.is_none() && self.large() && (self.selecting || (self.pasting && self.here().is_some()))
    }

    pub fn line(&self) -> f32 {
        (self.config.font.size * 1.3).ceil()
    }

    pub fn pane_size(&self) -> Size {
        let mut height = self.size.height - self.header() - GAP;
        if self.tabs.len() > 1 {
            height -= self.tabs_height();
        }
        if self.tab().location == Location::Trash {
            height -= BANNER;
        }
        if matches!(self.tab().location, Location::Usage(_)) {
            height -= self.usage_height();
        }
        if self.tab().search.is_some() {
            height -= self.filters_height();
        }
        height -= self.foot();
        if self.tab().mode == Mode::List {
            height -= self.list_head();
        }
        Size::new((self.size.width - self.sidebar_width() - 2.0 * GAP).max(50.0), height.max(50.0))
    }

    /// Height of the bar below the files.
    pub fn foot(&self) -> f32 {
        match (&self.chooser, &self.repo) {
            (Some(_), _) => self.fit(CHOOSER, 72.0),
            (None, _) if self.deeds() => DEEDS,
            (None, Some(_)) => self.git_height(),
            (None, None) => 0.0,
        }
    }

    /// Where the files start in the window.
    pub fn pane_origin(&self) -> Point {
        let pane = self.pane_size();
        Point::new(self.size.width - pane.width - GAP, self.size.height - pane.height - GAP - self.foot())
    }

    pub fn geometry(&self) -> Geometry {
        let count = self.tab().shown.len();
        match self.tab().mode {
            Mode::Grid => {
                let label = crate::view::label_width(self.config.font.size);
                Geometry::grid(self.pane_size(), self.zoom, label, self.line(), count)
            },
            Mode::List => {
                let row = self.fit((self.line() * 2.1).round(), (self.line() * 3.0).round().max(56.0));
                Geometry::list(self.pane_size(), row, count)
            },
        }
    }

    pub fn selection(&self) -> Vec<Arc<Entry>> {
        let tab = self.tab();
        tab.shown.iter().filter(|e| tab.selected.contains(&e.path)).cloned().collect()
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.selection().iter().map(|e| e.path.clone()).collect()
    }

    fn here(&self) -> Option<PathBuf> {
        self.tab().location.path().map(Path::to_path_buf)
    }

    fn notify(&mut self, text: impl Into<String>, undo: bool, error: bool) -> Task<Message> {
        let id = self.id();
        self.toast = Some(Toast { id, text: text.into(), undo, error });
        let seconds = if error { 8 } else { 5 };
        Task::perform(tokio::time::sleep(Duration::from_secs(seconds)), move |()| Message::ToastExpired(id))
    }

    fn fail(&mut self, text: impl Into<String>) -> Task<Message> {
        self.notify(text, false, true)
    }

    fn report(&mut self, result: Result<(), String>) -> Task<Message> {
        match result {
            Ok(()) => Task::none(),
            Err(e) => self.fail(e),
        }
    }

    fn refresh_drives(&self) -> Task<Message> {
        background(
            || (places::drives(), places::space(Path::new("/"))),
            |(drives, space)| Message::Drives(drives, space),
        )
    }

    fn open_tab(&mut self, location: Location) -> Task<Message> {
        let tab = Tab {
            id: self.id(),
            location,
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            found: Vec::new(),
            shown: Vec::new(),
            selected: HashSet::new(),
            cursor: None,
            anchor: None,
            scroll: 0.0,
            mode: self.config.view.mode,
            sort: self.config.view.sort,
            descending: self.config.view.descending,
            loading: false,
            error: None,
            search: None,
            searching: false,
            filter: Filter::default(),
            base: None,
            fresh: Some(0.0),
            select_next: Vec::new(),
        };
        let at = if self.tabs.is_empty() { 0 } else { self.active + 1 };
        self.tabs.insert(at, tab);
        self.active = at;
        self.use_view();
        self.switch(at)
    }

    fn switch(&mut self, index: usize) -> Task<Message> {
        self.selecting = false;
        self.drawer = false;
        self.active = index.min(self.tabs.len() - 1);
        self.hovered = None;
        self.path_edit = None;
        self.drag = Drag::None;
        self.swipe = None;
        self.new_scene(0.0);
        self.search_generation.fetch_add(1, Ordering::Relaxed);
        self.tab_mut().searching = false;
        self.leave_repo();
        self.keep_tabs();
        Task::batch([self.reload(), self.scroll_to(self.tab().scroll)])
    }

    fn close_tab(&mut self, index: usize) -> Task<Message> {
        if self.tabs.len() == 1 {
            return iced::exit();
        }
        let tab = self.tabs.remove(index);
        self.closed.push((tab.location, tab.back, tab.forward));
        let next = if index < self.active { self.active - 1 } else { self.active };
        self.switch(next)
    }

    fn reload(&mut self) -> Task<Message> {
        if let Location::Usage(path) = &self.tab().location {
            let path = path.clone();
            return self.reload_usage(path);
        }
        let tab = self.tab_mut();
        tab.loading = true;
        let (id, location) = (tab.id, tab.location.clone());
        let from = location.clone();
        background(
            move || entry::list(&from).map(|list| list.into_iter().map(Arc::new).collect()),
            move |result| Message::Loaded { tab: id, location, result },
        )
    }

    fn new_scene(&mut self, side: f32) {
        self.scene = (self.scene.0 + 1, side);
    }

    fn arrive(&mut self, location: Location, scroll: f32) -> Task<Message> {
        self.search_generation.fetch_add(1, Ordering::Relaxed);
        self.path_edit = None;
        self.hovered = None;
        self.drag = Drag::None;
        self.selecting = false;
        self.drawer = false;
        let tab = self.tab_mut();
        tab.location = location;
        tab.search = None;
        tab.searching = false;
        tab.filter = Filter::default();
        tab.found.clear();
        tab.selected.clear();
        tab.cursor = None;
        tab.anchor = None;
        tab.select_next.clear();
        tab.fresh = Some(scroll);
        self.leave_repo();
        self.use_view();
        self.remember_visit();
        self.keep_tabs();
        self.reload()
    }

    pub fn go(&mut self, location: Location) -> Task<Message> {
        self.drawer = false;
        if location == self.tab().location {
            self.path_edit = None;
            let closing = self.close_search();
            return Task::batch([closing, self.reload()]);
        }
        let tab = self.tab_mut();
        let old = (tab.location.clone(), tab.scroll);
        tab.back.push(old);
        tab.forward.clear();
        self.direction = 1.0;
        self.arrive(location, 0.0)
    }

    fn step(&mut self, back: bool) -> Task<Message> {
        let tab = self.tab_mut();
        let came_from = tab.location.clone();
        let here = (tab.location.clone(), tab.scroll);
        let (source, target) =
            if back { (&mut tab.back, &mut tab.forward) } else { (&mut tab.forward, &mut tab.back) };
        let Some((location, scroll)) = source.pop() else { return Task::none() };
        target.push(here);
        self.direction = if back { -1.0 } else { 1.0 };
        let task = self.arrive(location, scroll);
        if let Some(path) = came_from.folder() {
            self.tab_mut().select_next.push(path.to_path_buf());
        }
        task
    }

    fn go_up(&mut self) -> Task<Message> {
        let location = &self.tab().location;
        let Some(path) = location.folder().map(Path::to_path_buf) else { return Task::none() };
        let Some(parent) = path.parent() else { return Task::none() };
        let task = self.go(location.beside(parent.to_path_buf()));
        self.direction = -1.0;
        self.tab_mut().select_next.push(path);
        task
    }

    /// The way back of a tablet: closes what is on top, and only then leaves the folder.
    fn retreat(&mut self) -> Task<Message> {
        if self.dialog.is_some() {
            return self.close_dialog();
        }
        if self.menu.take().is_some() || std::mem::take(&mut self.drawer) || self.path_edit.take().is_some() {
            return Task::none();
        }
        if self.tab().search.is_some() {
            return self.close_search();
        }
        if self.selecting {
            self.tab_mut().selected.clear();
            return Task::none();
        }
        if self.tab().back.is_empty() { self.go_up() } else { self.step(true) }
    }

    /// Keeps the same files in sight after their places changed.
    fn keep_place(&mut self, old: Geometry) -> Task<Message> {
        let scroll = self.geometry().same_place(&old, self.tab().scroll);
        if (scroll - self.tab().scroll).abs() < 0.5 {
            return Task::none();
        }
        self.tab_mut().scroll = scroll;
        self.scroll_to(scroll)
    }

    fn can_swipe(&self, back: bool) -> bool {
        let tab = self.tab();
        if back {
            !tab.back.is_empty() || tab.location.folder().is_some_and(|p| p.parent().is_some())
        } else {
            !tab.forward.is_empty()
        }
    }

    /// How far the files are pulled aside, and whether letting go changes the folder.
    pub fn swipe_shift(&self) -> (f32, bool) {
        let Some(swipe) = &self.swipe else { return (0.0, false) };
        let possible = self.can_swipe(swipe.distance > 0.0) || swipe.done;
        let limit = if possible { 260.0 } else { 36.0 };
        let shift = limit * (1.0 - (-swipe.distance.abs() / limit).exp());
        (shift.copysign(swipe.distance), possible && swipe.distance.abs() >= SWIPE)
    }

    fn end_swipe(&mut self) -> Task<Message> {
        let (_, ready) = self.swipe_shift();
        let Some(swipe) = &mut self.swipe else { return Task::none() };
        if !ready || swipe.done {
            self.swipe = None;
            return Task::none();
        }
        swipe.done = true;
        swipe.last = Instant::now();
        let back = swipe.distance > 0.0;
        if back && self.tab().back.is_empty() { self.go_up() } else { self.step(back) }
    }

    /// Goes to a path the user typed: folders are opened, files are shown in their folder.
    fn visit(&mut self, path: &Path) -> Task<Message> {
        let path = places::normalize(path);
        if path.is_dir() {
            return self.go(Location::Dir(path));
        }
        if std::fs::symlink_metadata(&path).is_ok()
            && let Some(parent) = path.parent()
        {
            let task = self.go(Location::Dir(parent.to_path_buf()));
            self.tab_mut().select_next.push(path);
            return task;
        }
        self.fail(t!("{} does not exist", places::pretty(&path)))
    }

    fn arrange(&mut self) {
        let usage = matches!(self.tab().location, Location::Usage(_));
        let hidden = self.hidden || usage;
        let folders_first = self.config.view.folders_first && !usage;
        let chooser = self.chooser.take();
        let tab = self.tab_mut();
        let at = |tab: &Tab, i: Option<usize>| i.and_then(|i| tab.shown.get(i)).map(|e| e.path.clone());
        let (cursor, anchor) = (at(tab, tab.cursor), at(tab, tab.anchor));
        let query = tab.search.as_deref().unwrap_or_default().to_lowercase();
        let searching = tab.search.is_some();
        let contents = tab.filter.contents && !query.is_empty();
        let mut shown: Vec<_> = tab
            .entries
            .iter()
            .filter(|e| (hidden || !e.hidden()) && chooser.as_ref().is_none_or(|c| c.shows(e)))
            .filter(|e| !searching || (!contents && e.key.contains(&query) && tab.filter.fits(e)))
            .cloned()
            .collect();
        if searching {
            shown.extend(tab.found.iter().filter(|e| chooser.as_ref().is_none_or(|c| c.shows(e))).cloned());
        }
        entry::sort(&mut shown, tab.sort, tab.descending, folders_first);
        let find = |p: Option<PathBuf>| p.and_then(|p| shown.iter().position(|e| e.path == p));
        (tab.cursor, tab.anchor) = (find(cursor), find(anchor));
        if !tab.selected.is_empty() {
            let present: HashSet<&PathBuf> = shown.iter().map(|e| &e.path).collect();
            tab.selected.retain(|p| present.contains(p));
        }
        tab.shown = shown;
        self.chooser = chooser;
        self.hovered = None;
    }

    fn scroll_to(&self, y: f32) -> Task<Message> {
        operation::scroll_to(FILES, AbsoluteOffset { x: None, y: Some(y) })
    }

    fn reveal(&mut self, index: usize) -> Task<Message> {
        let y = self.geometry().reveal(index, self.tab().scroll);
        if (y - self.tab().scroll).abs() < 0.5 {
            return Task::none();
        }
        self.tab_mut().scroll = y;
        self.scroll_to(y)
    }

    pub fn loaded(&mut self, id: u64, location: &Location, result: Result<Vec<Arc<Entry>>, String>) -> Task<Message> {
        let Some(index) = self.tabs.iter().position(|t| t.id == id && t.location == *location) else {
            return Task::none();
        };
        if index != self.active {
            return Task::none();
        }
        let tab = self.tab_mut();
        tab.loading = false;
        match result {
            Ok(entries) => {
                tab.entries = entries;
                tab.error = None;
            }
            Err(e) => {
                tab.entries.clear();
                tab.error = Some(e);
            }
        }
        let fresh = tab.fresh.take();
        let select = std::mem::take(&mut tab.select_next);
        self.arrange();
        let mut task = Task::none();
        if let Some(scroll) = fresh {
            self.swipe = None;
            self.new_scene(self.direction);
            let scroll = scroll.min(self.geometry().max_scroll());
            self.tab_mut().scroll = scroll;
            task = self.scroll_to(scroll);
        }
        let indices: Vec<usize> = {
            let tab = self.tab();
            (0..tab.shown.len()).filter(|i| select.contains(&tab.shown[*i].path)).collect()
        };
        if let Some(first) = indices.first().copied() {
            let tab = self.tab_mut();
            tab.selected = indices.iter().map(|i| tab.shown[*i].path.clone()).collect();
            (tab.cursor, tab.anchor) = (Some(first), Some(first));
            task = Task::batch([task, self.reveal(first)]);
        } else if !select.is_empty() {
            self.tab_mut().select_next = select;
        }
        let max = self.geometry().max_scroll();
        if self.tab().scroll > max {
            self.tab_mut().scroll = max;
        }
        if std::mem::take(&mut self.start_properties) {
            task = Task::batch([task, self.act(Action::Properties, false)]);
        }
        Task::batch([task, self.refresh_marks()])
    }

    fn pump_thumbs(&mut self) -> Task<Message> {
        if !self.config.view.thumbnails || (self.tab().mode == Mode::Grid && self.zoom < 40.0) {
            return Task::none();
        }
        let range = self.geometry().visible(self.tab().scroll);
        let shown: Vec<Arc<Entry>> = self.tab().shown[range].to_vec();
        if self.thumbs.len() > MAX_THUMBS {
            let keep: HashSet<ThumbKey> = shown.iter().map(|e| (e.path.clone(), e.mtime)).collect();
            self.thumbs.retain(|key, _| keep.contains(key));
        }
        let mut tasks = Vec::new();
        for entry in shown {
            if self.thumb_jobs.len() >= THUMB_JOBS {
                break;
            }
            let key = (entry.path.clone(), entry.mtime);
            if self.thumbs.contains_key(&key) || self.thumb_jobs.contains(&key) || !thumbs::supported(&entry) {
                continue;
            }
            self.thumb_jobs.insert(key.clone());
            let mime = entry.mime;
            tasks.push(background(
                move || {
                    let handle = std::panic::catch_unwind(|| thumbs::load(&key.0, mime, key.1))
                        .ok()
                        .flatten()
                        .map(|p| image::Handle::from_rgba(p.width, p.height, p.rgba));
                    (key, handle)
                },
                |(key, handle)| Message::Thumb { key, handle },
            ));
        }
        Task::batch(tasks)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let (menu, dialog, toast) = if self.config.animations {
            (self.menu.clone(), self.dialog.clone(), self.toast.clone())
        } else {
            (None, None, None)
        };
        let selected = self.chooser.as_ref().map(|_| self.tab().selected.clone());
        let task = self.handle(message);
        if let Some(selected) = selected {
            self.follow_selection(&selected);
        }
        if self.tab().selected.is_empty() || !self.large() {
            self.selecting = false;
        }
        self.answer_drag();
        self.old_menu.update(menu, self.menu.is_some());
        self.old_dialog.update(dialog, self.dialog.is_some());
        self.old_toast.update(toast, self.toast.is_some());
        Task::batch([task, self.pump_thumbs(), self.pump_folders(), self.pump_usage()])
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Nothing => Task::none(),
            Message::Key { combos, named, text, captured } => self.on_key(combos, named, text, captured),
            Message::Mods(mods) => {
                self.mods = mods;
                Task::none()
            }
            Message::Opened(id, size) => {
                self.size = size;
                dnd::attach(id)
            }
            Message::Dnd(event) => {
                self.on_dnd(event);
                Task::none()
            }
            Message::Dropped => self.drop_incoming(),
            Message::FileDropped(path) => {
                self.received.push(path);
                if self.received.len() > 1 {
                    return Task::none();
                }
                Task::perform(tokio::time::sleep(Duration::from_millis(60)), |()| Message::FilesDropped)
            }
            Message::FilesDropped => {
                let paths = std::mem::take(&mut self.received);
                let Some(dest) = self.here() else { return Task::none() };
                if paths.iter().all(|p| p.parent() == Some(&dest)) {
                    return Task::none();
                }
                self.start(Job::Copy { items: paths, dest })
            }
            Message::Resized(size) => {
                let old = self.geometry();
                self.size = size;
                self.menu = None;
                self.hovered = None;
                self.drawer &= self.narrow();
                self.keep_place(old)
            }
            Message::Tablet(on) => {
                let old = self.geometry();
                self.tablet = on;
                self.menu = None;
                self.keep_place(old)
            }
            Message::Pinch(factor) => {
                if self.tab().mode != Mode::Grid || self.dialog.is_some() || self.menu.is_some() || self.drawer {
                    return Task::none();
                }
                let old = self.geometry();
                let from = self.pinched.filter(|size| (size - self.zoom).abs() <= 2.0).unwrap_or(self.zoom);
                self.pinched = Some((from * factor).clamp(config::ICON_MIN, config::ICON_MAX));
                // Every size of an icon is drawn anew, so there are not too many of them.
                self.zoom = self.pinched.map_or(self.zoom, |size| (size / 4.0).round() * 4.0);
                self.hovered = None;
                self.keep_place(old)
            }
            Message::TouchLost => {
                crate::hit::release();
                self.drag = Drag::None;
                self.swipe = None;
                self.over = None;
                Task::none()
            }
            Message::Deselect => {
                self.tab_mut().selected.clear();
                Task::none()
            }
            Message::NoPaste => {
                self.pasting = false;
                Task::none()
            }
            Message::More => {
                let at = Point::new(self.size.width, self.size.height - DEEDS);
                self.menu = Some(Menu { at, items: self.context_menu() });
                Task::none()
            }
            Message::Focused => {
                self.bookmarks = places::bookmarks();
                self.refresh_drives()
            }
            Message::Pane(pointer) => self.on_pointer(pointer),
            Message::Hover(index) => {
                self.hovered = index;
                Task::none()
            }
            Message::Scrolled(y) => {
                self.tab_mut().scroll = y.max(0.0);
                self.hovered = None;
                Task::none()
            }
            Message::Over(spot) => {
                self.over = spot;
                Task::none()
            }
            Message::Act(action) => {
                self.menu = None;
                self.act(action, false)
            }
            Message::Run(index) => {
                self.menu = None;
                self.run_command(index)
            }
            Message::Go(location) => {
                self.menu = None;
                self.go(location)
            }
            Message::GoIn(location, new_window) => {
                self.menu = None;
                if new_window {
                    let result = apps::new_window(location.path());
                    self.report(result)
                } else {
                    self.open_tab(location)
                }
            }
            Message::Place { location, device, pointer } => self.on_place(location, device, pointer),
            Message::Mount(device) => {
                self.menu = None;
                self.open_drive(device)
            }
            Message::MountDone(result) => {
                let refresh = self.refresh_drives();
                let task = match result {
                    Ok(path) => self.go(Location::Dir(path)),
                    Err(e) => self.fail(e),
                };
                Task::batch([refresh, task])
            }
            Message::Unmount(device, power) => {
                self.menu = None;
                let Some(drive) = self.drives.iter().find(|d| d.device == device).cloned() else {
                    return Task::none();
                };
                let inside = drive.mount.as_ref().is_some_and(|m| self.here().is_some_and(|h| h.starts_with(m)));
                let leave = if inside { self.go(Location::Dir(places::home())) } else { Task::none() };
                let unmount = background(
                    move || {
                        std::thread::sleep(Duration::from_millis(150));
                        places::eject(&drive, power)
                    },
                    Message::UnmountDone,
                );
                Task::batch([leave, unmount])
            }
            Message::UnmountDone(result) => {
                let refresh = self.refresh_drives();
                let task = match result {
                    Ok(true) => self.notify(t!("The drive can be removed safely"), false, false),
                    Ok(false) => self.notify(t!("Unmounted"), false, false),
                    Err(e) => self.fail(e),
                };
                Task::batch([refresh, task])
            }
            Message::Drives(drives, space) => {
                self.drives = drives;
                self.root_space = space;
                Task::none()
            }
            Message::RemoveBookmark(path) => {
                self.menu = None;
                self.toggle_bookmark(&path)
            }
            Message::Loaded { tab, location, result } => self.loaded(tab, &location, result),
            Message::Found { tab, generation, entries, done } => {
                if generation == self.search_generation.load(Ordering::Relaxed) && self.tab().id == tab {
                    let tab = self.tab_mut();
                    tab.found.extend(entries);
                    tab.searching = !done;
                    self.arrange();
                }
                Task::none()
            }
            Message::Changed => self.reload(),
            Message::ConfigChanged => self.reload_config(),
            Message::PathEdit(text) => self.edit_path(text),
            Message::PathSubmit => {
                let Some(edit) = &self.path_edit else { return Task::none() };
                let text = match edit.selected {
                    Some(i) => edit.suggestions[i].clone(),
                    None => edit.text.clone(),
                };
                if text.trim().is_empty() {
                    self.path_edit = None;
                    return Task::none();
                }
                let base = self.here().unwrap_or_else(places::home);
                self.visit(&places::expand(&text, &base))
            }
            Message::PathPick(index) => {
                let picked = self.path_edit.as_ref().and_then(|e| e.suggestions.get(index)).cloned();
                match picked {
                    Some(text) => {
                        let base = self.here().unwrap_or_else(places::home);
                        self.visit(&places::expand(&text, &base))
                    }
                    None => Task::none(),
                }
            }
            Message::Completions { text, list } => {
                if let Some(edit) = &mut self.path_edit
                    && edit.text == text
                {
                    edit.suggestions = list;
                    edit.selected = None;
                }
                Task::none()
            }
            Message::SearchEdit(text) => self.edit_search(text),
            Message::SortBy(sort) => {
                self.menu = None;
                let tab = self.tab_mut();
                tab.descending = tab.sort == sort && !tab.descending;
                tab.sort = sort;
                self.keep_view();
                self.arrange();
                Task::none()
            }
            Message::Descending(descending) => {
                self.menu = None;
                self.tab_mut().descending = descending;
                self.keep_view();
                self.arrange();
                Task::none()
            }
            Message::Thumb { key, handle } => {
                self.thumb_jobs.remove(&key);
                self.thumbs.insert(key, handle);
                Task::none()
            }
            Message::Op(event) => self.on_operation(event),
            Message::Answer(answer) => {
                if let Some(Dialog::Conflict { all, reply, .. }) = self.dialog.take() {
                    let _ = reply.send(Reply { answer, all });
                }
                self.dialog = self.conflicts.pop();
                Task::none()
            }
            Message::Format(new) => {
                self.format = new;
                if let Some(Dialog::Compress { format, .. }) = &mut self.dialog {
                    *format = new;
                }
                Task::none()
            }
            Message::Frame(now) => {
                self.now = now;
                Task::none()
            }
            Message::SwipeCheck => {
                // The end of a finger is always reported.
                let finger = self.source.get() == Source::Finger;
                if !finger && self.swipe.as_ref().is_some_and(|s| s.last.elapsed() > SWIPE_TIMEOUT) {
                    return self.end_swipe();
                }
                Task::none()
            }
            Message::AnswerAll(on) => {
                if let Some(Dialog::Conflict { all, .. }) = &mut self.dialog {
                    *all = on;
                }
                Task::none()
            }
            Message::Cancel(id) => {
                if let Some(op) = self.operations.iter().find(|o| o.id == id) {
                    op.control.cancel.store(true, Ordering::Relaxed);
                }
                Task::none()
            }
            Message::ShowOp(id) => {
                if let Some(op) = self.operations.iter_mut().find(|o| o.id == id) {
                    op.visible = true;
                }
                Task::none()
            }
            Message::DialogText(new) => {
                match &mut self.dialog {
                    Some(
                        Dialog::Rename { text, .. }
                        | Dialog::Create { text, .. }
                        | Dialog::Compress { text, .. }
                        | Dialog::ExtractTo { text, .. }
                        | Dialog::Unlock { text, .. }
                        | Dialog::Password { text, .. },
                    ) => *text = new,
                    Some(Dialog::OpenWith { filter, .. } | Dialog::FolderIcon { filter, .. }) => *filter = new,
                    Some(Dialog::Palette { filter, selected, .. }) => {
                        *filter = new;
                        *selected = 0;
                    }
                    _ => {}
                }
                Task::none()
            }
            Message::DialogSubmit => self.submit_dialog(),
            Message::CloseDialog => self.close_dialog(),
            Message::CloseMenu => {
                self.menu = None;
                Task::none()
            }
            Message::MainMenu => {
                let right = if self.sidebar_visible() { self.sidebar_width() } else { self.size.width };
                self.menu = Some(Menu { at: Point::new(right - 260.0, self.header() - 4.0), items: self.main_menu() });
                Task::none()
            }
            Message::ViewMenu => {
                let at = Point::new(self.size.width - 270.0, self.header() - 4.0);
                self.menu = Some(Menu { at, items: self.view_menu() });
                Task::none()
            }
            Message::ClipRead { clip, unavailable, dest, link } => {
                let clip = if unavailable { self.clip.clone() } else { clip };
                let Some(clip) = clip else {
                    return self.notify(t!("The clipboard is empty"), false, false);
                };
                if link {
                    return self.start(Job::Link { items: clip.paths, dest });
                }
                if !clip.cut {
                    return self.start(Job::Copy { items: clip.paths, dest });
                }
                self.clip = None;
                let clear = background(clip::clear, |()| Message::Nothing);
                Task::batch([clear, self.start(Job::Move { items: clip.paths, dest })])
            }
            Message::FolderSize(paths, total, free) => {
                if let Some(Dialog::Properties { entries, size, space, .. }) = &mut self.dialog
                    && entries.iter().map(|e| &e.path).eq(paths.iter())
                {
                    *size = Some(total);
                    *space = free;
                }
                Task::none()
            }
            Message::Apps { files, apps } => {
                self.dialog = Some(Dialog::OpenWith { files, apps, filter: String::new() });
                operation::focus(DIALOG_INPUT)
            }
            Message::Launch(app, files) => {
                self.dialog = None;
                self.remember_opened(&files);
                let result = apps::launch(&app, &files, &self.config.terminal);
                self.report(result)
            }
            Message::Tab(index) => self.switch(index),
            Message::CloseTab(index) => self.close_tab(index),
            Message::SetTheme(id) => {
                self.config.theme = id.clone();
                self.apply_config();
                self.save("", "theme", id.into())
            }
            Message::SetIcons(name) => {
                self.config.icon_theme = name.clone();
                self.apply_config();
                self.save("", "icon_theme", name.into())
            }
            Message::SetOpacity(v) => {
                self.config.window.opacity = v;
                Task::none()
            }
            Message::SetSidebarOpacity(v) => {
                self.config.window.sidebar_opacity = v;
                Task::none()
            }
            Message::SaveOpacity => {
                let round = |v: f32| (f64::from(v) * 100.0).round() / 100.0;
                let (a, b) = (round(self.config.window.opacity), round(self.config.window.sidebar_opacity));
                let first = self.save("window", "opacity", a.into());
                Task::batch([first, self.save("window", "sidebar_opacity", b.into())])
            }
            Message::Set(section, key, item) => {
                let saved = self.save(section, key, item);
                Task::batch([saved, self.reload_config()])
            }
            Message::ToastExpired(id) => {
                if self.toast.as_ref().is_some_and(|t| t.id == id) {
                    self.toast = None;
                }
                Task::none()
            }
            Message::CloseToast => {
                self.toast = None;
                Task::none()
            }
            Message::UndoLast => self.act(Action::Undo, false),
            Message::Restore => {
                self.menu = None;
                let items: Vec<_> = self.selection().iter().filter_map(|e| e.trash.clone()).collect();
                if items.is_empty() { Task::none() } else { self.start(Job::Restore(items)) }
            }
            other => self.handle_tools(other),
        }
    }

    fn save(&mut self, section: &str, key: &str, item: toml_edit::Value) -> Task<Message> {
        let result = config::set(&self.config_dir.join("config.toml"), section, key, item);
        self.report(result)
    }

    fn reload_config(&mut self) -> Task<Message> {
        let config = match Config::load(&self.config_dir.join("config.toml")) {
            Ok(config) => config,
            Err(e) => return self.fail(e),
        };
        let (themes, mut errors) = theme::available(&self.config_dir.join("themes"));
        self.themes = themes;
        let old = std::mem::replace(&mut self.config, config);
        errors.extend(self.apply_config());
        let (new, old) = (self.config.view.clone(), old.view);
        if new.show_hidden != old.show_hidden {
            self.hidden = new.show_hidden;
        }
        if new.icon_size != old.icon_size {
            self.zoom = new.icon_size;
        }
        for tab in &mut self.tabs {
            // A folder with its own view keeps it, only the view behind it changes.
            let mut own = state::View { mode: tab.mode, sort: tab.sort, descending: tab.descending };
            let view = tab.base.as_mut().unwrap_or(&mut own);
            if new.mode != old.mode {
                view.mode = new.mode;
            }
            if new.sort != old.sort || new.descending != old.descending {
                (view.sort, view.descending) = (new.sort, new.descending);
            }
            (tab.mode, tab.sort, tab.descending) = (own.mode, own.sort, own.descending);
        }
        self.arrange();
        if errors.is_empty() { Task::none() } else { self.fail(errors.join("\n")) }
    }

    fn edit_path(&mut self, text: String) -> Task<Message> {
        // The old list stays until the new one is there, so the popup does not blink.
        let suggestions = self.path_edit.take().map(|e| e.suggestions).unwrap_or_default();
        self.path_edit = Some(PathEdit { text: text.clone(), suggestions, selected: None });
        let base = self.here().unwrap_or_else(places::home);
        let hidden = self.hidden;
        let query = text.clone();
        background(
            move || complete(&query, &base, hidden),
            move |list| Message::Completions { text, list },
        )
    }

    fn open_path_bar(&mut self, text: Option<String>) -> Task<Message> {
        let select = text.is_none();
        let text = text.unwrap_or_else(|| match &self.tab().location {
            Location::Dir(path) | Location::Usage(path) if path.parent().is_none() => "/".into(),
            Location::Dir(path) | Location::Usage(path) => places::pretty(path) + "/",
            Location::Trash | Location::Recent => String::new(),
        });
        let edit = self.edit_path(text);
        let cursor =
            if select { operation::select_all(PATH_INPUT) } else { operation::move_cursor_to_end(PATH_INPUT) };
        Task::batch([edit, operation::focus(PATH_INPUT).chain(cursor)])
    }

    fn edit_search(&mut self, text: String) -> Task<Message> {
        let generation = self.search_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let opened = self.tab().search.is_none();
        let deep = self.config.view.recursive_search;
        let hidden = self.hidden;
        let here = self.here();
        let tab = self.tab_mut();
        if opened && !tab.filter.contents {
            tab.filter.deep = deep;
        }
        let filter = tab.filter.clone();
        let long = text.chars().count() >= 2;
        let wanted = if filter.contents { long } else { filter.deep && (long || (text.is_empty() && filter.narrows())) };
        let root = here.filter(|_| wanted);
        tab.search = Some(text.clone());
        tab.found.clear();
        tab.searching = root.is_some();
        tab.selected.clear();
        (tab.cursor, tab.anchor, tab.scroll) = (None, None, 0.0);
        let id = tab.id;
        self.arrange();
        let top = self.scroll_to(0.0);
        let Some(root) = root else { return top };
        let current = self.search_generation.clone();
        let stream = iced::stream::channel(16, async move |mut output: iced::futures::channel::mpsc::Sender<Message>| {
            tokio::time::sleep(Duration::from_millis(120)).await;
            let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
            std::thread::spawn(move || {
                entry::search(&root, &text, &filter, hidden, generation, &current, |batch| {
                    let _ = send.send(batch.into_iter().map(Arc::new).collect::<Vec<_>>());
                });
            });
            while let Some(entries) = receive.recv().await {
                let _ = output.send(Message::Found { tab: id, generation, entries, done: false }).await;
            }
            let _ = output.send(Message::Found { tab: id, generation, entries: Vec::new(), done: true }).await;
        });
        Task::batch([top, Task::stream(stream)])
    }

    fn open_search(&mut self, text: String) -> Task<Message> {
        self.path_edit = None;
        let edit = self.edit_search(text);
        let focus = operation::focus(SEARCH_INPUT).chain(operation::move_cursor_to_end(SEARCH_INPUT));
        Task::batch([edit, focus])
    }

    /// Selects the next or the previous file, going around at the ends.
    fn step_file(&mut self, back: bool) -> Task<Message> {
        let count = self.tab().shown.len();
        if count == 0 {
            return Task::none();
        }
        let next = match self.tab().cursor {
            None if back => count - 1,
            None => 0,
            Some(at) if back => (at + count - 1) % count,
            Some(at) => (at + 1) % count,
        };
        self.select_only(next);
        self.reveal(next)
    }

    fn close_search(&mut self) -> Task<Message> {
        if self.tab().search.is_none() {
            return Task::none();
        }
        self.search_generation.fetch_add(1, Ordering::Relaxed);
        let tab = self.tab_mut();
        tab.search = None;
        tab.searching = false;
        tab.filter = Filter::default();
        tab.found.clear();
        tab.scroll = 0.0;
        self.arrange();
        let top = self.scroll_to(0.0);
        match self.tab().cursor {
            Some(index) => self.reveal(index),
            None => top,
        }
    }

    fn close_dialog(&mut self) -> Task<Message> {
        if let Some(Dialog::Conflict { .. }) = self.dialog {
            return self.handle(Message::Answer(Answer::Cancel));
        }
        if let Some(Dialog::Password { reply, .. }) = &self.dialog {
            let _ = reply.send(None);
        }
        self.dialog = self.conflicts.pop();
        Task::none()
    }

    fn on_key(
        &mut self,
        combos: Vec<Combo>,
        named: Option<Named>,
        text: Option<String>,
        captured: bool,
    ) -> Task<Message> {
        // What chili-shell sends for a swipe from the side of the screen.
        match named {
            Some(Named::BrowserBack) => return self.retreat(),
            Some(Named::BrowserForward) if self.dialog.is_none() => return self.step(false),
            _ => {}
        }
        let escape = named == Some(Named::Escape);
        if !matches!(self.drag, Drag::None) && escape {
            self.drag = Drag::None;
            return Task::none();
        }
        if self.dialog.is_some() {
            if let Some(task) = self.dialog_key(&combos, named, captured) {
                return task;
            }
            return match named {
                Some(Named::Escape) => self.close_dialog(),
                Some(Named::Enter) if !captured => self.submit_dialog(),
                _ => Task::none(),
            };
        }
        if self.menu.take().is_some() && escape {
            return Task::none();
        }
        if escape && std::mem::take(&mut self.drawer) {
            return Task::none();
        }
        if let Some(edit) = &mut self.path_edit {
            let count = edit.suggestions.len();
            match named {
                Some(Named::Escape) => self.path_edit = None,
                Some(Named::ArrowDown) if count > 0 => {
                    edit.selected = Some(edit.selected.map_or(0, |i| (i + 1) % count));
                }
                Some(Named::ArrowUp) if count > 0 => {
                    edit.selected = Some(edit.selected.map_or(count - 1, |i| (i + count - 1) % count));
                }
                Some(Named::Tab) => {
                    let base = self.here().unwrap_or_else(places::home);
                    let hidden = self.hidden;
                    let Some(edit) = &self.path_edit else { return Task::none() };
                    let list = complete(&edit.text, &base, hidden);
                    let next = match edit.selected.and_then(|i| edit.suggestions.get(i)) {
                        Some(picked) => picked.clone(),
                        None => common_prefix(&list).filter(|p| p.len() >= edit.text.len()).unwrap_or_else(|| edit.text.clone()),
                    };
                    let edit = self.edit_path(next);
                    let end = operation::focus(PATH_INPUT).chain(operation::move_cursor_to_end(PATH_INPUT));
                    return Task::batch([edit, end]);
                }
                _ => {}
            }
            return Task::none();
        }
        if escape {
            self.pending.clear();
            if self.tab().search.is_some() {
                return self.close_search();
            }
            if self.chooser.is_some() && self.tab().selected.is_empty() {
                return iced::exit();
            }
            self.tab_mut().selected.clear();
            return Task::none();
        }
        if captured {
            return Task::none();
        }
        let plain = !self.mods.control() && !self.mods.alt() && !self.mods.logo();
        let step = named == Some(Named::Tab) && plain;
        if step && self.tab().search.is_some() {
            self.pending.clear();
            return self.step_file(self.mods.shift());
        }
        self.pending.push(combos.clone());
        loop {
            match self.keymap.find(&self.pending) {
                Lookup::Hit(target) => {
                    self.pending.clear();
                    return match target {
                        Target::Action(action) => self.act(action, self.mods.shift()),
                        Target::Command(index) => self.run_command(index),
                    };
                }
                Lookup::Prefix => return Task::none(),
                Lookup::Miss if self.pending.len() > 1 => self.pending = vec![combos.clone()],
                Lookup::Miss => break,
            }
        }
        self.pending.clear();
        if let Lookup::Hit(Target::Action(action)) = self.keymap.find(&[keys::without_shift(&combos)])
            && action.is_cursor()
        {
            return self.act(action, true);
        }
        if step {
            return self.step_file(self.mods.shift());
        }
        match text {
            Some(text) if plain && !text.trim().is_empty() && !text.chars().any(char::is_control) => {
                if text == "/" || text == "~" {
                    let start = if text == "~" { "~/".into() } else { text };
                    return self.open_path_bar(Some(start));
                }
                let old = self.tab().search.clone().unwrap_or_default();
                self.open_search(old + &text)
            }
            _ => Task::none(),
        }
    }

    fn run_command(&mut self, index: usize) -> Task<Message> {
        let Some(command) = self.config.commands.get(index).cloned() else { return Task::none() };
        let files = self.selected_paths();
        if apps::needs_files(&command) && files.is_empty() {
            return self.notify(t!("Select a file first"), false, false);
        }
        let dir = self.here().unwrap_or_else(places::home);
        let result = apps::run_user(&command, &dir, &files);
        self.report(result)
    }

    fn move_cursor(&mut self, action: Action, extend: bool) -> Task<Message> {
        let geo = self.geometry();
        if geo.count == 0 {
            return Task::none();
        }
        let last = geo.count - 1;
        let page = ((geo.view.height / geo.cell.height).floor().max(1.0) as usize) * geo.cols;
        let next = match self.tab().cursor {
            None => match action {
                Action::GoBottom | Action::CursorUp | Action::CursorLeft => last,
                _ => 0,
            },
            Some(at) => match action {
                Action::CursorLeft => at.saturating_sub(1),
                Action::CursorRight => (at + 1).min(last),
                Action::CursorUp => if at >= geo.cols { at - geo.cols } else { at },
                Action::CursorDown if at + geo.cols <= last => at + geo.cols,
                Action::CursorDown if at / geo.cols < last / geo.cols => last,
                Action::CursorDown => at,
                Action::PageUp => if at >= page { at - page } else { at % geo.cols },
                Action::PageDown => (at + page).min(last),
                Action::GoTop => 0,
                _ => last,
            },
        };
        if extend { self.select_range(next) } else { self.select_only(next) }
        self.reveal(next)
    }

    fn select_only(&mut self, index: usize) {
        let tab = self.tab_mut();
        tab.selected = HashSet::from([tab.shown[index].path.clone()]);
        (tab.cursor, tab.anchor) = (Some(index), Some(index));
    }

    fn select_range(&mut self, index: usize) {
        let tab = self.tab_mut();
        let anchor = tab.anchor.unwrap_or(index).min(tab.shown.len() - 1);
        let range = anchor.min(index)..=anchor.max(index);
        tab.selected = tab.shown[range].iter().map(|e| e.path.clone()).collect();
        (tab.cursor, tab.anchor) = (Some(index), Some(anchor));
    }

    /// Makes sure that a file is selected, together with the others while several are chosen.
    fn take(&mut self, index: usize) {
        let tab = self.tab();
        if tab.shown.get(index).is_none_or(|entry| tab.selected.contains(&entry.path)) {
            return;
        }
        if self.selecting { self.toggle(index) } else { self.select_only(index) }
    }

    fn toggle(&mut self, index: usize) {
        let tab = self.tab_mut();
        let path = tab.shown[index].path.clone();
        if !tab.selected.remove(&path) {
            tab.selected.insert(path);
        }
        (tab.cursor, tab.anchor) = (Some(index), Some(index));
    }

    /// Where opening a folder leads. Links are not counted, so they show their files.
    fn inside(&self, entry: &Entry) -> Location {
        if entry.link { Location::Dir(entry.path.clone()) } else { self.tab().location.beside(entry.path.clone()) }
    }

    fn open_selection(&mut self, tab: bool) -> Task<Message> {
        let mut entries = self.selection();
        if entries.is_empty() && self.tab().search.is_some() {
            entries.extend(self.tab().shown.first().cloned());
        }
        if entries.is_empty() {
            let save = self.chooser.as_ref().is_some_and(|c| c.request.save);
            return if save { self.handle(Message::Chosen) } else { Task::none() };
        }
        if entries.iter().any(|e| e.trash.is_some()) {
            return self.notify(t!("Restore the item to open it"), false, false);
        }
        let (dirs, files): (Vec<_>, Vec<_>) = entries.into_iter().partition(|e| e.dir);
        if self.chooser.is_some() && !files.is_empty() {
            return self.handle(Message::Chosen);
        }
        let mut tasks = Vec::new();
        let opened: Vec<_> = files.iter().take(30).map(|f| f.path.clone()).collect();
        self.remember_opened(&opened);
        for file in files.iter().take(30) {
            if let Err(e) = apps::open(&file.path) {
                tasks.push(self.fail(e));
            }
        }
        if dirs.len() == 1 && !tab {
            tasks.push(self.go(self.inside(&dirs[0])));
        } else {
            for dir in dirs.iter().take(30) {
                tasks.push(self.open_tab(self.inside(dir)));
            }
        }
        Task::batch(tasks)
    }

    fn copy(&mut self, cut: bool) -> Task<Message> {
        let paths = self.selected_paths();
        if paths.is_empty() || self.tab().location == Location::Trash {
            return Task::none();
        }
        let clip = Clip { paths, cut };
        self.clip = Some(clip.clone());
        self.selecting = false;
        self.pasting = true;
        background(move || clip::write(&clip), |_| Message::Nothing)
    }

    fn toggle_bookmark(&mut self, path: &Path) -> Task<Message> {
        let result = places::toggle_bookmark(path);
        self.bookmarks = places::bookmarks();
        match result {
            Ok(true) => self.notify(t!("Added to the sidebar"), false, false),
            Ok(false) => self.notify(t!("Removed from the sidebar"), false, false),
            Err(e) => self.fail(e.to_string()),
        }
    }

    fn ask_text(&mut self, dialog: Dialog) -> Task<Message> {
        let select = match &dialog {
            Dialog::Rename { path, text } if !path.is_dir() => ops::stem_len(text),
            Dialog::Rename { text, .. }
            | Dialog::Create { text, .. }
            | Dialog::Compress { text, .. }
            | Dialog::ExtractTo { text, .. } => text.len(),
            _ => 0,
        };
        let count = match &dialog {
            Dialog::Rename { text, .. }
            | Dialog::Create { text, .. }
            | Dialog::Compress { text, .. }
            | Dialog::ExtractTo { text, .. } => text[..select].chars().count(),
            _ => 0,
        };
        self.dialog = Some(dialog);
        operation::focus(DIALOG_INPUT).chain(operation::select_range(DIALOG_INPUT, 0, count))
    }

    pub fn act(&mut self, action: Action, shift: bool) -> Task<Message> {
        if action.is_cursor() {
            return self.move_cursor(action, shift);
        }
        let in_trash = self.tab().location == Location::Trash;
        match action {
            Action::Open => self.open_selection(false),
            Action::OpenTab => self.open_selection(true),
            Action::OpenWith => {
                let entries = self.selection();
                let Some(first) = entries.first().filter(|_| !in_trash) else { return Task::none() };
                let (mime, files) = (first.mime, self.selected_paths());
                background(move || apps::for_mime(mime), move |apps| Message::Apps { files, apps })
            }
            Action::Copy => self.copy(false),
            Action::Cut => self.copy(true),
            Action::Paste | Action::PasteLink => {
                let Some(dest) = self.here() else { return Task::none() };
                self.pasting = false;
                let link = action == Action::PasteLink;
                background(clip::read, move |found| match found {
                    clip::Found::Files(clip) => {
                        Message::ClipRead { clip: Some(clip), unavailable: false, dest, link }
                    }
                    clip::Found::Data(data, ext) if !link => Message::ClipData { data: Arc::new(data), ext, dest },
                    clip::Found::Data(..) | clip::Found::Nothing => {
                        Message::ClipRead { clip: None, unavailable: false, dest, link }
                    }
                    clip::Found::Unavailable => Message::ClipRead { clip: None, unavailable: true, dest, link },
                })
            }
            Action::CopyPath => {
                let mut paths = self.selected_paths();
                if paths.is_empty() {
                    paths.extend(self.here());
                }
                let text: Vec<_> = paths.iter().map(|p| p.display().to_string()).collect();
                let note = self.notify(t!("Path copied"), false, false);
                Task::batch([iced::clipboard::write(text.join("\n")), note])
            }
            Action::Rename => {
                let entries = self.selection();
                match entries.as_slice() {
                    [one] if !in_trash => {
                        self.ask_text(Dialog::Rename { path: one.path.clone(), text: one.name.clone() })
                    }
                    [] => Task::none(),
                    _ if in_trash => Task::none(),
                    _ => self.ask_names(entries),
                }
            }
            Action::NewFolder | Action::NewFile => {
                if in_trash {
                    return Task::none();
                }
                let folder = action == Action::NewFolder;
                let text = if folder { t!("New Folder") } else { t!("New File") }.to_string();
                self.ask_text(Dialog::Create { folder, text })
            }
            Action::Trash | Action::Delete => {
                let entries = self.selection();
                if entries.is_empty() {
                    return Task::none();
                }
                if in_trash || action == Action::Delete {
                    self.dialog = Some(Dialog::Delete(entries));
                    return Task::none();
                }
                let paths = self.selected_paths();
                self.start(Job::Trash(paths))
            }
            Action::EmptyTrash => {
                if in_trash && !self.tab().entries.is_empty() {
                    self.dialog = Some(Dialog::EmptyTrash);
                }
                Task::none()
            }
            Action::Extract | Action::ExtractTo => {
                let Some(here) = self.here() else { return Task::none() };
                let archives: Vec<_> = self
                    .selection()
                    .iter()
                    .filter(|e| !e.dir && archive::is_archive(&e.name))
                    .map(|e| e.path.clone())
                    .collect();
                if archives.is_empty() {
                    return self.notify(t!("Select an archive first"), false, false);
                }
                if action == Action::Extract {
                    return self.start(Job::Extract { archives, dest: here });
                }
                let text = places::pretty(&here);
                self.ask_text(Dialog::ExtractTo { archives, text })
            }
            Action::Compress => {
                let entries = self.selection();
                if entries.is_empty() || self.here().is_none() {
                    return Task::none();
                }
                let text = match entries.as_slice() {
                    [one] if one.dir => one.name.clone(),
                    [one] => one.name[..ops::stem_len(&one.name)].to_string(),
                    _ => self.tab().location.title(),
                };
                let text = if text == "/" { t!("Archive").into() } else { text };
                let items = self.selected_paths();
                self.ask_text(Dialog::Compress { items, text, format: self.format })
            }
            Action::Undo => {
                self.toast = None;
                match self.undo.pop() {
                    Some(undo) => self.start_as(Job::Undo(undo), Way::Back),
                    None => self.notify(t!("Nothing to undo"), false, false),
                }
            }
            Action::Redo => {
                self.toast = None;
                match self.redo.pop() {
                    Some(undo) => self.start_as(Job::Undo(undo), Way::Again),
                    None => self.notify(t!("Nothing to redo"), false, false),
                }
            }
            Action::Properties => {
                let mut entries = self.selection();
                if entries.is_empty() {
                    entries.extend(self.here().and_then(|p| Entry::read(p).ok()).map(Arc::new));
                }
                if entries.is_empty() {
                    return Task::none();
                }
                let paths: Vec<_> = entries.iter().map(|e| e.path.clone()).collect();
                self.dialog = Some(Dialog::Properties { entries, size: None, space: None, commit: None });
                let commit = match (paths.as_slice(), &self.repo) {
                    ([one], Some(repo)) if one.starts_with(&repo.root) => {
                        let (path, key) = (one.clone(), one.clone());
                        background(move || git::last_commit(&path), move |found| Message::LastCommit(key, found))
                    }
                    _ => Task::none(),
                };
                let key = paths.clone();
                let sizes = background(
                    move || {
                        let total =
                            paths.iter().map(|p| ops::folder_size(p)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
                        (total, paths.first().and_then(|p| places::space(p)))
                    },
                    move |(total, space)| Message::FolderSize(key, total, space),
                );
                Task::batch([commit, sizes])
            }
            Action::SelectAll => {
                let tab = self.tab_mut();
                tab.selected = tab.shown.iter().map(|e| e.path.clone()).collect();
                Task::none()
            }
            Action::InvertSelection => {
                let tab = self.tab_mut();
                let old = std::mem::take(&mut tab.selected);
                tab.selected =
                    tab.shown.iter().map(|e| e.path.clone()).filter(|p| !old.contains(p)).collect();
                Task::none()
            }
            Action::ToggleSelect => {
                if let Some(index) = self.tab().cursor {
                    self.toggle(index);
                }
                Task::none()
            }
            Action::Back => self.step(true),
            Action::Forward => self.step(false),
            Action::Up => self.go_up(),
            Action::Home => self.go(Location::Dir(places::home())),
            Action::Location => self.open_path_bar(None),
            Action::Search => {
                let text = self.tab().search.clone().unwrap_or_default();
                self.open_search(text)
            }
            Action::Reload => {
                let files = match &self.tab().location {
                    Location::Usage(path) => {
                        let path = path.clone();
                        self.count_usage(path)
                    }
                    _ => self.reload(),
                };
                Task::batch([self.refresh_drives(), files])
            }
            Action::Terminal => {
                let Some(here) = self.here() else { return Task::none() };
                let dir = match self.selection().as_slice() {
                    [one] if one.dir => one.path.clone(),
                    _ => here,
                };
                let result = apps::terminal(&self.config.terminal, &dir);
                self.report(result)
            }
            Action::Bookmark => match self.here() {
                Some(path) => self.toggle_bookmark(&path),
                None => Task::none(),
            },
            Action::NewTab => {
                let location = self.tab().location.clone();
                self.open_tab(location)
            }
            Action::CloseTab => self.close_tab(self.active),
            Action::NextTab => self.switch((self.active + 1) % self.tabs.len()),
            Action::PrevTab => self.switch((self.active + self.tabs.len() - 1) % self.tabs.len()),
            Action::NewWindow => {
                let result = apps::new_window(self.here().as_deref());
                self.report(result)
            }
            Action::Quit => iced::exit(),
            Action::ViewGrid | Action::ViewList => {
                let (mode, name) =
                    if action == Action::ViewGrid { (Mode::Grid, "grid") } else { (Mode::List, "list") };
                let mut saved = Task::none();
                let own = self.has_own_view();
                if self.config.view.mode != mode && !own {
                    self.config.view.mode = mode;
                    saved = self.save("view", "mode", name.into());
                }
                if self.tab().mode == mode {
                    return saved;
                }
                self.tab_mut().mode = mode;
                self.keep_view();
                self.new_scene(0.0);
                self.hovered = None;
                let index = self.tab().cursor.unwrap_or(0);
                self.tab_mut().scroll = 0.0;
                let top = self.scroll_to(0.0);
                let scroll = if index < self.tab().shown.len() { top.chain(self.reveal(index)) } else { top };
                Task::batch([saved, scroll])
            }
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => {
                const STEPS: [f32; 9] = [32.0, 48.0, 64.0, 72.0, 96.0, 128.0, 160.0, 208.0, 256.0];
                let old = self.zoom;
                self.zoom = match action {
                    Action::ZoomIn => STEPS.iter().copied().find(|s| *s > old).unwrap_or(old),
                    Action::ZoomOut => STEPS.iter().rev().copied().find(|s| *s < old).unwrap_or(old),
                    _ => self.config.view.icon_size,
                };
                self.hovered = None;
                match self.tab().cursor {
                    Some(index) => self.reveal(index),
                    None => Task::none(),
                }
            }
            Action::ToggleHidden => {
                self.hidden = !self.hidden;
                self.arrange();
                Task::none()
            }
            Action::ToggleSidebar if self.narrow() => {
                self.drawer = !self.drawer;
                Task::none()
            }
            Action::ToggleSidebar => {
                self.sidebar = !self.sidebar;
                self.now = Instant::now();
                if self.config.animations {
                    self.sidebar_motion.go_mut(self.sidebar, self.now);
                } else {
                    self.sidebar_motion = Animation::new(self.sidebar).quick();
                }
                Task::none()
            }
            Action::Preferences => {
                if self.icon_themes.is_empty() {
                    self.icon_themes = crate::icons::installed();
                }
                self.dialog = Some(Dialog::Preferences);
                Task::none()
            }
            Action::EditConfig => {
                let result = apps::open(&self.config_dir.join("config.toml"));
                self.report(result)
            }
            Action::Shortcuts => {
                self.dialog = Some(Dialog::Shortcuts);
                Task::none()
            }
            other => self.act_tools(other),
        }
    }

    fn submit_dialog(&mut self) -> Task<Message> {
        match self.dialog.clone() {
            Some(Dialog::Rename { path, text }) => {
                let target = path.with_file_name(&text);
                if target == path {
                    return self.close_dialog();
                }
                if let Some(problem) = self.name_problem(&text) {
                    return self.fail(problem);
                }
                self.dialog = None;
                match std::fs::rename(&path, &target) {
                    Ok(()) => {
                        self.touch([path.clone(), target.clone()]);
                        let moved = Undo::Moved(vec![(path, target.clone())]);
                        self.move_icons(Some(&moved));
                        self.record(moved);
                        self.tab_mut().select_next = vec![target];
                        self.reload()
                    }
                    Err(e) => self.fail(e.to_string()),
                }
            }
            Some(Dialog::Create { folder, text }) => {
                let Some(dir) = self.here() else { return self.close_dialog() };
                if let Some(problem) = self.name_problem(&text) {
                    return self.fail(problem);
                }
                self.dialog = None;
                let target = dir.join(&text);
                let result = if folder {
                    std::fs::create_dir(&target)
                } else {
                    std::fs::File::create_new(&target).map(|_| ())
                };
                match result {
                    Ok(()) => {
                        self.record(Undo::Created(vec![target.clone()]));
                        self.tab_mut().select_next = vec![target];
                        self.reload()
                    }
                    Err(e) => self.fail(e.to_string()),
                }
            }
            Some(Dialog::Compress { items, text, format }) => {
                let Some(dir) = self.here() else { return self.close_dialog() };
                if let Some(problem) = self.name_problem(&text) {
                    return self.fail(problem);
                }
                self.dialog = None;
                self.start(Job::Compress { items, target: dir.join(text + format.ext()), format })
            }
            Some(Dialog::ExtractTo { archives, text }) => {
                let base = self.here().unwrap_or_else(places::home);
                let dest = places::normalize(&places::expand(text.trim(), &base));
                if text.trim().is_empty() || (dest.exists() && !dest.is_dir()) {
                    return self.fail(t!("This is not a folder"));
                }
                self.dialog = None;
                self.start(Job::Extract { archives, dest })
            }
            Some(Dialog::Password { text, reply, .. }) => {
                if text.is_empty() {
                    return Task::none();
                }
                let _ = reply.send(Some(text));
                self.dialog = self.conflicts.pop();
                Task::none()
            }
            Some(Dialog::Delete(entries)) => {
                self.dialog = None;
                let trashed: Vec<_> = entries.iter().filter_map(|e| e.trash.clone()).collect();
                if trashed.is_empty() {
                    self.start(Job::Delete(entries.iter().map(|e| e.path.clone()).collect()))
                } else {
                    self.start(Job::Purge(trashed))
                }
            }
            Some(Dialog::EmptyTrash) => {
                self.dialog = None;
                let items = self.tab().entries.iter().filter_map(|e| e.trash.clone()).collect();
                self.start(Job::Purge(items))
            }
            Some(Dialog::OpenWith { files, apps, filter }) => {
                match apps.iter().find(|a| matches_filter(&a.name, &filter)) {
                    Some(app) => self.handle(Message::Launch(app.clone(), files)),
                    None => Task::none(),
                }
            }
            Some(Dialog::Conflict { .. }) | None => Task::none(),
            Some(Dialog::Properties { .. } | Dialog::Git { .. } | Dialog::Preferences | Dialog::Shortcuts) => self.close_dialog(),
            Some(other) => self.submit_tools(other),
        }
    }

    /// Why a typed file name cannot be used in the dialog that is open.
    pub fn name_problem(&self, text: &str) -> Option<&'static str> {
        let target = match &self.dialog {
            Some(Dialog::Rename { path, .. }) => {
                if path.file_name().is_some_and(|n| n == text) {
                    return None;
                }
                path.with_file_name(text)
            }
            Some(Dialog::Compress { format, .. }) => self.here()?.join(format!("{text}{}", format.ext())),
            _ => self.here()?.join(text),
        };
        if text.trim().is_empty() {
            Some(t!("The name is empty"))
        } else if text.contains('/') {
            Some(t!("The name cannot contain \"/\""))
        } else if text == "." || text == ".." {
            Some(t!("This name is reserved"))
        } else if text.len() > 255 {
            Some(t!("The name is too long"))
        } else if std::fs::symlink_metadata(target).is_ok() {
            Some(t!("This name is already taken"))
        } else {
            None
        }
    }

    /// Remembers a change, after which older undone ones cannot be repeated.
    fn record(&mut self, undo: Undo) {
        self.undo.push(undo);
        self.redo.clear();
    }

    fn start(&mut self, job: Job) -> Task<Message> {
        self.start_as(job, Way::New)
    }

    #[cfg(test)]
    pub fn start_job(&mut self, job: Job) -> Task<Message> {
        self.start(job)
    }

    fn start_as(&mut self, job: Job, way: Way) -> Task<Message> {
        let id = self.id();
        let control = Arc::new(Control::default());
        let touched = self.note_job(&job);
        let pausable = match &job {
            Job::Copy { .. } | Job::Move { .. } | Job::Compress { .. } => true,
            Job::Extract { archives, .. } => {
                !archives.iter().any(|a| archive::external(&a.file_name().unwrap_or_default().to_string_lossy()))
            }
            _ => false,
        };
        let label = match &job {
            Job::Copy { .. } => t!("Copying"),
            Job::Move { .. } => t!("Moving"),
            Job::Trash(_) => t!("Moving to trash"),
            Job::Delete(_) | Job::Purge(_) | Job::Clean { .. } => t!("Deleting"),
            Job::Restore(_) => t!("Restoring"),
            Job::Extract { .. } => t!("Extracting"),
            Job::Compress { .. } => t!("Compressing"),
            Job::Rename(_) => t!("Renaming"),
            Job::Link { .. } | Job::Write { .. } => t!("Creating"),
            Job::Undo(_) if way == Way::Again => t!("Redoing"),
            Job::Undo(_) => t!("Undoing"),
        };
        self.operations.push(Operation {
            id,
            label,
            name: String::new(),
            progress: 0.0,
            visible: false,
            paused: false,
            pausable,
            bytes: pausable.then_some((0, 0)),
            speed: 0.0,
            sample: (Instant::now(), 0),
            way,
            touched,
            control: control.clone(),
        });
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        std::thread::spawn(move || {
            ops::run(id, job, control, &|event| {
                let _ = send.send(event);
            });
        });
        let stream = iced::stream::channel(16, async move |mut output: iced::futures::channel::mpsc::Sender<Message>| {
            while let Some(event) = receive.recv().await {
                let _ = output.send(Message::Op(event)).await;
            }
        });
        let show = Task::perform(tokio::time::sleep(Duration::from_millis(400)), move |()| Message::ShowOp(id));
        Task::batch([Task::stream(stream), show])
    }

    fn on_operation(&mut self, event: ops::Event) -> Task<Message> {
        match event {
            ops::Event::Progress { id, done, total, name } => {
                if let Some(op) = self.operations.iter_mut().find(|o| o.id == id) {
                    op.progress = if total > 0 { (done as f32 / total as f32).min(1.0) } else { 0.0 };
                    op.name = name;
                    op.measure(done, total);
                }
                Task::none()
            }
            ops::Event::Conflict { name, dir, more, reply, .. } => {
                let dialog = Dialog::Conflict { name, dir, more, all: false, reply };
                self.menu = None;
                if self.dialog.is_some() {
                    self.conflicts.insert(0, dialog);
                } else {
                    self.dialog = Some(dialog);
                }
                Task::none()
            }
            ops::Event::Password { name, wrong, reply } => {
                let dialog = Dialog::Password { name, wrong, text: String::new(), reply };
                self.menu = None;
                if self.dialog.is_some() {
                    self.conflicts.insert(0, dialog);
                    return Task::none();
                }
                self.dialog = Some(dialog);
                operation::focus(DIALOG_INPUT)
            }
            ops::Event::Done { id, message, undo, errors, select } => {
                let way = self.operations.iter().find(|o| o.id == id).map_or(Way::New, |o| o.way);
                if let Some(at) = self.operations.iter().position(|o| o.id == id) {
                    let op = self.operations.remove(at);
                    self.touch(op.touched.into_iter().chain(select.iter().cloned()));
                }
                let has_undo = undo.is_some() && way == Way::New;
                self.move_icons(undo.as_ref());
                match (way, undo) {
                    (Way::New, Some(undo)) => self.record(undo),
                    (Way::Back, undo) => self.redo.extend(undo),
                    (Way::Again, undo) => self.undo.extend(undo),
                    _ => {}
                }
                let message = match way {
                    Way::New => message,
                    Way::Back => t!("Undone").into(),
                    Way::Again => t!("Redone").into(),
                };
                let here = self.here();
                let select: Vec<_> =
                    select.into_iter().filter(|p| p.parent() == here.as_deref()).collect();
                if !select.is_empty() {
                    self.tab_mut().select_next = select;
                }
                let note = match errors.as_slice() {
                    [] if message.is_empty() => Task::none(),
                    [] => self.notify(message, has_undo, false),
                    [one] => self.fail(one.clone()),
                    [first, rest @ ..] => self.fail(t!("{}\nand {} more", first, count(rest.len(), Noun::Error))),
                };
                Task::batch([note, self.reload(), self.refresh_drives()])
            }
        }
    }

    fn on_place(&mut self, location: Location, device: Option<String>, pointer: Pointer) -> Task<Message> {
        let Pointer::Press { button, window, .. } = pointer else { return Task::none() };
        let unmounted = device.clone().filter(|d| {
            self.drives.iter().any(|drive| drive.device == *d && drive.mount.is_none())
        });
        match (button, unmounted) {
            (mouse::Button::Left | mouse::Button::Middle, Some(device)) => {
                self.open_drive(device)
            }
            (mouse::Button::Left, None) => self.go(location),
            (mouse::Button::Middle, None) => self.open_tab(location),
            (mouse::Button::Right | HOLD, unmounted) => {
                let item = |label: &str, message| MenuItem::Entry {
                    label: label.into(),
                    hint: None,
                    message,
                    danger: false,
                    checked: None,
                };
                let mut items = Vec::new();
                let locked = |d: &String| {
                    self.drives.iter().any(|drive| drive.device == *d && drive.kind == places::Kind::Locked)
                };
                if let Some(device) = unmounted.as_ref().filter(|d| locked(d)) {
                    items.push(item(t!("Unlock…"), Message::Mount(device.clone())));
                } else if let Some(device) = &unmounted {
                    items.push(item(t!("Mount"), Message::Mount(device.clone())));
                } else {
                    items.push(item(t!("Open"), Message::Go(location.clone())));
                    items.push(item(t!("Open in New Tab"), Message::GoIn(location.clone(), false)));
                    items.push(item(t!("Open in New Window"), Message::GoIn(location.clone(), true)));
                    if let Location::Dir(path) = &location
                        && self.chooser.is_none()
                    {
                        items.push(item(t!("Disk Usage"), Message::Go(Location::Usage(path.clone()))));
                    }
                    if let Some(device) = device {
                        let usb = self.drives.iter().any(|d| d.device == device && d.disk.is_some());
                        items.push(MenuItem::Separator);
                        items.push(item(t!("Unmount"), Message::Unmount(device.clone(), false)));
                        if usb {
                            items.push(item(t!("Safely Remove"), Message::Unmount(device, true)));
                        }
                    }
                }
                if let Location::Dir(path) = &location
                    && self.bookmarks.iter().any(|b| b.path == *path)
                {
                    items.push(MenuItem::Separator);
                    items.push(item(t!("Remove from Sidebar"), Message::RemoveBookmark(path.clone())));
                }
                self.menu = Some(Menu { at: window, items });
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn on_dnd(&mut self, event: dnd::Event) {
        let move_to = |app: &mut Self, at: Point| {
            app.inputs.borrow_mut().push(Input::Move(at));
            if let Some(incoming) = &mut app.incoming {
                incoming.at = at;
            }
        };
        match event {
            dnd::Event::Enter { x, y, movable } => {
                let at = Point::new(x, y);
                self.incoming = Some(Incoming { at, movable, dropped: false, answer: None, near: None });
                if let Some(paths) = self.outgoing.clone() {
                    self.drag = Drag::Items { paths, at, target: None };
                }
                move_to(self, at);
            }
            dnd::Event::Files(list) => {
                let paths: Vec<_> = list.lines().filter_map(places::from_uri).collect();
                if let Some(incoming) = &self.incoming
                    && !paths.is_empty()
                    && !matches!(self.drag, Drag::Items { .. })
                {
                    let at = incoming.at;
                    self.drag = Drag::Items { paths, at, target: None };
                    move_to(self, at);
                }
            }
            dnd::Event::Motion { x, y } => move_to(self, Point::new(x, y)),
            dnd::Event::Leave => {
                if self.incoming.take_if(|i| !i.dropped).is_some() {
                    self.drag = Drag::None;
                    self.over = None;
                    self.hovered = None;
                    self.inputs.borrow_mut().push(Input::Leave);
                }
            }
            // Goes through the widgets like the movement before it, so it cannot overtake it.
            dnd::Event::Drop => {
                if let Some(incoming) = &mut self.incoming {
                    incoming.dropped = true;
                    self.inputs.borrow_mut().push(Input::Drop);
                } else {
                    dnd::finish();
                }
            }
            dnd::Event::Ended => self.outgoing = None,
            dnd::Event::Pen(pen) => self.inputs.borrow_mut().push(Input::Pen(pen)),
        }
    }

    /// Where dragged files would go and how, if they were dropped now.
    fn incoming_target(&mut self) -> Option<(Spot, dnd::Action)> {
        let incoming = self.incoming.as_ref()?;
        let Drag::Items { paths, .. } = &self.drag else { return None };
        if self.dialog.is_some() || self.menu.is_some() {
            return None;
        }
        let (pane, origin) = (self.pane_size(), self.pane_origin());
        let at = Point::new(
            incoming.at.x - origin.x,
            incoming.at.y - origin.y,
        );
        let spot = match &self.over {
            Some(spot) => spot.clone(),
            None if !Rectangle::with_size(pane).contains(at) => return None,
            None => {
                let tab = self.tab();
                let under = self.geometry().at(Point::new(at.x, at.y + tab.scroll)).map(|i| &tab.shown[i]);
                match (under, &tab.location) {
                    (_, Location::Trash) => Spot::Trash,
                    (_, Location::Recent | Location::Usage(_)) => return None,
                    (Some(entry), _) if entry.dir && !paths.contains(&entry.path) => Spot::Dir(entry.path.clone()),
                    (_, Location::Dir(here)) => Spot::Dir(here.clone()),
                }
            }
        };
        let Spot::Dir(dest) = &spot else {
            return incoming.movable.then_some((spot, dnd::Action::Move));
        };
        if paths.iter().any(|p| dest.starts_with(p)) || paths.iter().all(|p| p.parent() == Some(dest)) {
            return None;
        }
        let near = match &incoming.near {
            Some((checked, near)) if checked == dest => *near,
            _ => same_device(paths, dest),
        };
        let copy = !incoming.movable || self.mods.control() || (!self.mods.shift() && !near);
        let dest = dest.clone();
        if let Some(incoming) = &mut self.incoming {
            incoming.near = Some((dest, near));
        }
        Some((spot, if copy { dnd::Action::Copy } else { dnd::Action::Move }))
    }

    fn answer_drag(&mut self) {
        if self.incoming.as_ref().is_none_or(|i| i.dropped) {
            return;
        }
        let answer = self.incoming_target().map(|t| t.1);
        if let Some(incoming) = &mut self.incoming
            && incoming.answer != Some(answer)
        {
            incoming.answer = Some(answer);
            dnd::answer(answer);
        }
    }

    /// Whether a drop would put the files into the open folder.
    pub fn drop_here(&self) -> bool {
        self.incoming.as_ref().is_some_and(|i| matches!(i.answer, Some(Some(_))))
            && self.over.is_none()
            && matches!(self.drag, Drag::Items { target: None, .. })
    }

    fn drop_incoming(&mut self) -> Task<Message> {
        let target = self.incoming_target();
        dnd::finish();
        self.incoming = None;
        self.over = None;
        self.hovered = None;
        let Drag::Items { paths, .. } = std::mem::replace(&mut self.drag, Drag::None) else { return Task::none() };
        match target {
            Some((Spot::Trash, _)) => self.start(Job::Trash(paths)),
            Some((Spot::Dir(dest), dnd::Action::Copy)) => self.start(Job::Copy { items: paths, dest }),
            Some((Spot::Dir(dest), dnd::Action::Move)) => self.start(Job::Move { items: paths, dest }),
            None => Task::none(),
        }
    }

    /// Lets the compositor carry the selected files, so they can be dropped anywhere.
    fn drag_out(&mut self, index: usize) -> bool {
        // Tests have no window, but one of them has a compositor.
        if cfg!(test) {
            return false;
        }
        let paths = self.selected_paths();
        let Some(entry) = self.tab().shown.get(index) else { return false };
        let thumb = self.thumbs.get(&(entry.path.clone(), entry.mtime)).cloned().flatten();
        let icon = thumb.map_or_else(|| self.icon(entry), crate::icons::Icon::Image);
        if !dnd::start(&paths, &icon) {
            return false;
        }
        self.outgoing = Some(paths);
        self.drag = Drag::None;
        true
    }

    fn drop_target(&self, index: Option<usize>) -> Option<Spot> {
        if let Some(spot) = &self.over {
            return Some(spot.clone());
        }
        let Drag::Items { paths, .. } = &self.drag else { return None };
        let entry = self.tab().shown.get(index?)?;
        (entry.dir && entry.trash.is_none() && !paths.contains(&entry.path))
            .then(|| Spot::Dir(entry.path.clone()))
    }

    fn on_pointer(&mut self, pointer: Pointer) -> Task<Message> {
        let scroll = self.tab().scroll;
        let geo = self.geometry();
        let content = |p: Point| Point::new(p.x, p.y + scroll);
        match pointer {
            Pointer::Swipe(distance) => {
                if matches!(self.drag, Drag::None) && !self.swipe.as_ref().is_some_and(|s| s.done) {
                    self.hovered = None;
                    self.swipe = Some(Swipe { distance, last: Instant::now(), done: false });
                }
                Task::none()
            }
            Pointer::SwipeEnd => self.end_swipe(),
            Pointer::Wheel { y, pixels } => {
                if pixels {
                    self.zoom_rest = if y == 0.0 { 0.0 } else { self.zoom_rest + y };
                    if self.zoom_rest.abs() < ZOOM_STEP {
                        return Task::none();
                    }
                    self.zoom_rest = 0.0;
                }
                self.act(if y > 0.0 { Action::ZoomIn } else { Action::ZoomOut }, false)
            }
            Pointer::Leave => {
                self.hovered = None;
                Task::none()
            }
            Pointer::Press { button: mouse::Button::Left, at, double, .. } => {
                self.path_edit = None;
                let point = content(at);
                let single = self.config.view.single_click;
                let source = self.source.get();
                // Nobody double-clicks with a finger, nor with the pen of a tablet.
                let direct = source == Source::Finger || (source == Source::Pen && self.large());
                let Some(index) = geo.at(point) else {
                    if source == Source::Finger {
                        self.tab_mut().selected.clear();
                        return Task::none();
                    }
                    if !self.mods.control() && !self.mods.shift() {
                        self.tab_mut().selected.clear();
                    }
                    let base = self.tab().selected.clone();
                    self.drag = Drag::Band { from: point, to: point, base };
                    return Task::none();
                };
                if self.mods.control() {
                    self.toggle(index);
                    return Task::none();
                }
                if self.mods.shift() {
                    self.select_range(index);
                    return Task::none();
                }
                let already = self.tab().selected.contains(&self.tab().shown[index].path);
                if direct {
                    let file = !self.tab().shown[index].dir;
                    let tap = match &self.chooser {
                        // The button of the dialog gives the files away, not a tap.
                        Some(chooser) if file && chooser.request.multiple => Tap::Toggle,
                        Some(_) if file => Tap::Select,
                        _ if self.selecting => Tap::Toggle,
                        _ => Tap::Open,
                    };
                    self.drag = Drag::Pressed { from: point, index, tap };
                    return Task::none();
                }
                if double && !single && already {
                    self.drag = Drag::None;
                    self.select_only(index);
                    return self.open_selection(false);
                }
                if !already {
                    self.select_only(index);
                }
                let tap = if single { Tap::Open } else if already { Tap::Select } else { Tap::Nothing };
                self.drag = Drag::Pressed { from: point, index, tap };
                Task::none()
            }
            Pointer::Press { button: HOLD, at, window, .. } => {
                self.path_edit = None;
                let point = content(at);
                let Some(index) = geo.at(point) else {
                    // A pen that drew a frame around files and rests now is not done yet.
                    self.drag = Drag::None;
                    self.tab_mut().selected.clear();
                    self.menu = Some(Menu { at: window, items: self.context_menu() });
                    return Task::none();
                };
                self.take(index);
                self.selecting = self.large();
                let tap = if self.large() { Tap::Nothing } else { Tap::Menu(window) };
                self.drag = Drag::Pressed { from: point, index, tap };
                Task::none()
            }
            Pointer::Press { button: mouse::Button::Middle, at, .. } => {
                match geo.at(content(at)).map(|i| self.tab().shown[i].clone()) {
                    Some(entry) if entry.dir && entry.trash.is_none() => {
                        self.open_tab(self.inside(&entry))
                    }
                    _ => Task::none(),
                }
            }
            Pointer::Press { button: mouse::Button::Right, at, window, .. } => {
                self.path_edit = None;
                match geo.at(content(at)) {
                    Some(index) => {
                        if !self.tab().selected.contains(&self.tab().shown[index].path) {
                            self.select_only(index);
                        }
                    }
                    None => self.tab_mut().selected.clear(),
                }
                self.menu = Some(Menu { at: window, items: self.context_menu() });
                Task::none()
            }
            Pointer::Press { button: mouse::Button::Back, .. } => self.step(true),
            Pointer::Press { button: mouse::Button::Forward, .. } => self.step(false),
            Pointer::Press { .. } => Task::none(),
            Pointer::Move(at) => {
                let point = content(at);
                let inside = Rectangle::with_size(geo.view).contains(at);
                let slack = if self.source.get() == Source::Finger { 14.0 } else { 6.0 };
                let under = if inside { geo.at(point) } else { None };
                match &mut self.drag {
                    Drag::Pressed { from, index, .. } if from.distance(point) > slack => {
                        let index = *index;
                        self.take(index);
                        if self.tab().location != Location::Trash && !self.drag_out(index) {
                            self.drag = Drag::Items { paths: self.selected_paths(), at, target: None };
                        }
                    }
                    Drag::Items { at: position, .. } => {
                        *position = at;
                        let folder = self.drop_target(under).is_some();
                        if let Drag::Items { target, .. } = &mut self.drag {
                            *target = under.filter(|_| folder);
                        }
                    }
                    Drag::Band { from, to, base } => {
                        *to = point;
                        let band = band(*from, *to);
                        let mut selected = base.clone();
                        let tab = &mut self.tabs[self.active];
                        selected.extend(geo.within(band).into_iter().map(|i| tab.shown[i].path.clone()));
                        tab.selected = selected;
                    }
                    _ => {}
                }
                self.hovered = under;
                Task::none()
            }
            Pointer::Release(at) => {
                let under = if Rectangle::with_size(geo.view).contains(at) { geo.at(content(at)) } else { None };
                let target = self.drop_target(under);
                self.over = None;
                match std::mem::replace(&mut self.drag, Drag::None) {
                    Drag::Pressed { index, tap, .. } if index < self.tab().shown.len() => match tap {
                        Tap::Nothing => Task::none(),
                        Tap::Select => {
                            self.select_only(index);
                            Task::none()
                        }
                        Tap::Open => {
                            self.select_only(index);
                            self.open_selection(false)
                        }
                        Tap::Toggle => {
                            self.toggle(index);
                            Task::none()
                        }
                        Tap::Menu(at) => {
                            self.menu = Some(Menu { at, items: self.context_menu() });
                            Task::none()
                        }
                    },
                    Drag::Band { .. } => {
                        self.selecting = self.large();
                        Task::none()
                    }
                    Drag::Items { paths, .. } => match target {
                        Some(Spot::Trash) => self.start(Job::Trash(paths)),
                        Some(Spot::Dir(dest)) => {
                            let copy = self.mods.control() || (!self.mods.shift() && !same_device(&paths, &dest));
                            self.start(if copy {
                                Job::Copy { items: paths, dest }
                            } else {
                                Job::Move { items: paths, dest }
                            })
                        }
                        None => Task::none(),
                    },
                    _ => Task::none(),
                }
            }
        }
    }

    fn item(&self, action: Action) -> MenuItem {
        MenuItem::Entry {
            label: action.title().into(),
            hint: self.keymap.label(Target::Action(action)).filter(|_| !self.large()),
            message: Message::Act(action),
            danger: matches!(action, Action::Delete),
            checked: None,
        }
    }

    fn checked(&self, action: Action, on: bool) -> MenuItem {
        match self.item(action) {
            MenuItem::Entry { label, hint, message, danger, .. } => {
                MenuItem::Entry { label, hint, message, danger, checked: Some(on) }
            }
            separator => separator,
        }
    }

    fn actions(&self, groups: &[&[Action]]) -> Vec<MenuItem> {
        let mut items = Vec::new();
        for group in groups.iter().filter(|g| !g.is_empty()) {
            if !items.is_empty() {
                items.push(MenuItem::Separator);
            }
            items.extend(group.iter().map(|a| self.item(*a)));
        }
        items
    }

    fn user_commands(&self, selected: bool) -> Vec<MenuItem> {
        let mut items: Vec<_> = self
            .config
            .commands
            .iter()
            .enumerate()
            .filter(|(_, c)| apps::needs_files(c) == selected)
            .map(|(index, command)| MenuItem::Entry {
                label: command.name.clone(),
                hint: self.keymap.label(Target::Command(index)).filter(|_| !self.large()),
                message: Message::Run(index),
                danger: false,
                checked: None,
            })
            .collect();
        if !items.is_empty() {
            items.insert(0, MenuItem::Separator);
        }
        items
    }

    fn context_menu(&self) -> Vec<MenuItem> {
        use Action::*;
        let entries = self.selection();
        let plain = |label: &str, message, danger| MenuItem::Entry {
            label: label.into(),
            hint: None,
            message,
            danger,
            checked: None,
        };
        if self.tab().location == entry::Location::Trash {
            return if entries.is_empty() {
                self.actions(&[&[SelectAll]])
            } else {
                vec![
                    plain(t!("Restore"), Message::Restore, false),
                    plain(t!("Delete Permanently…"), Message::Act(Delete), true),
                    MenuItem::Separator,
                    self.item(Properties),
                ]
            };
        }
        if entries.is_empty() && self.tab().location == entry::Location::Recent {
            return self.actions(&[&[SelectAll]]);
        }
        if matches!(self.tab().location, entry::Location::Usage(_)) {
            let Some(first) = entries.first() else { return self.actions(&[&[Reload, Clean], &[SelectAll]]) };
            let mut items = self.actions(&[&[Open, Preview, CopyPath]]);
            items.insert(1, plain(t!("Show in Folder"), Message::GitShow(first.path.clone()), false));
            items.push(MenuItem::Separator);
            items.extend(self.actions(&[&[Trash, Delete], &[Properties]]));
            return items;
        }
        if entries.is_empty() {
            let mut items =
                self.actions(&[&[NewFolder, NewFile], &[Paste, PasteLink, SelectAll], &[Terminal, Bookmark, CopyPath, FolderIcon]]);
            items.extend(self.user_commands(false));
            items.extend([MenuItem::Separator, self.item(Properties)]);
            return items;
        }
        let one = entries.len() == 1;
        let all_dirs = entries.iter().all(|e| e.dir);
        let mut first = vec![Open];
        if all_dirs {
            first.push(OpenTab);
        }
        first.push(OpenWith);
        if one {
            first.push(Preview);
        }
        if one && all_dirs {
            first.push(Terminal);
        }
        let edit: &[Action] = &[Copy, Cut, CopyPath, Duplicate, Link, Rename];
        let mut items = self.actions(&[&first, edit]);
        items.push(MenuItem::Separator);
        if entries.iter().all(|e| !e.dir && archive::is_archive(&e.name)) {
            items.extend([self.item(Extract), self.item(ExtractTo)]);
        }
        items.push(self.item(Compress));
        items.extend(self.user_commands(true));
        items.push(MenuItem::Separator);
        let last: &[Action] = match (one, all_dirs) {
            (true, true) => &[FolderIcon, Usage, Properties],
            (false, true) => &[FolderIcon, Properties],
            _ => &[Properties],
        };
        items.extend(self.actions(&[&[Trash, Delete], last]));
        items
    }

    fn main_menu(&self) -> Vec<MenuItem> {
        use Action::*;
        let mut items = self.actions(&[&[NewWindow, NewTab], &[NewFolder, NewFile, Paste, Undo, Redo], &[Palette, Connect, Usage, Clean]]);
        items.push(MenuItem::Separator);
        items.push(self.checked(ToggleHidden, self.hidden));
        items.push(self.checked(ToggleSidebar, if self.narrow() { self.drawer } else { self.sidebar }));
        items.push(MenuItem::Separator);
        items.extend(self.actions(&[&[Preferences, Shortcuts, EditConfig]]));
        items
    }

    fn view_menu(&self) -> Vec<MenuItem> {
        let tab = self.tab();
        let option = |label: &str, message, on| MenuItem::Entry {
            label: label.into(),
            hint: None,
            message,
            danger: false,
            checked: Some(on),
        };
        let mut items: Vec<_> = [
            (t!("Sort by Name"), Sort::Name),
            (t!("Sort by Size"), Sort::Size),
            (t!("Sort by Type"), Sort::Type),
            (t!("Sort by Modified"), Sort::Modified),
        ]
        .into_iter()
        .map(|(label, sort)| {
            let same = tab.sort == sort;
            let message = if same { Message::CloseMenu } else { Message::SortBy(sort) };
            option(label, message, same)
        })
        .collect();
        items.push(MenuItem::Separator);
        items.push(option(t!("Ascending"), Message::Descending(false), !tab.descending));
        items.push(option(t!("Descending"), Message::Descending(true), tab.descending));
        if self.here().is_some() {
            items.push(MenuItem::Separator);
            items.push(self.checked(Action::RememberView, self.has_own_view()));
        }
        items.push(MenuItem::Separator);
        items.extend(self.actions(&[&[Action::ZoomIn, Action::ZoomOut, Action::ZoomReset]]));
        items
    }
}

pub fn matches_filter(name: &str, filter: &str) -> bool {
    name.to_lowercase().contains(&filter.trim().to_lowercase())
}

pub fn band(a: Point, b: Point) -> Rectangle {
    Rectangle {
        x: a.x.min(b.x),
        y: a.y.min(b.y),
        width: (a.x - b.x).abs(),
        height: (a.y - b.y).abs(),
    }
}

fn same_device(paths: &[PathBuf], dest: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let device = |p: &Path| std::fs::symlink_metadata(p).ok().map(|m| m.dev());
    let target = std::fs::metadata(dest).ok().map(|m| m.dev());
    paths.iter().all(|p| device(p) == target)
}

/// Paths that continue the typed text, in the same form the user is typing.
pub fn complete(text: &str, base: &Path, hidden: bool) -> Vec<String> {
    let (head, tail) = match text.rfind('/') {
        Some(at) => text.split_at(at + 1),
        None => ("", text),
    };
    if head.is_empty() && (tail.starts_with('~') || tail.starts_with('$')) {
        return Vec::new();
    }
    let dir = if head.is_empty() { base.to_path_buf() } else { places::expand(head, base) };
    let tail = tail.to_lowercase();
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut list: Vec<(bool, String)> = read
        .flatten()
        .filter_map(|item| {
            let name = item.file_name().to_string_lossy().to_string();
            let visible = hidden || !name.starts_with('.') || tail.starts_with('.');
            (visible && name.to_lowercase().starts_with(&tail)).then(|| (item.path().is_dir(), name))
        })
        .collect();
    list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| entry::natural(&a.1.to_lowercase(), &b.1.to_lowercase())));
    list.into_iter()
        .take(200)
        .map(|(dir, name)| format!("{head}{name}{}", if dir { "/" } else { "" }))
        .collect()
}

pub fn common_prefix(list: &[String]) -> Option<String> {
    let first = list.first()?;
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let length = list[1..].iter().fold(first.chars().count(), |length, other| {
        first.chars().zip(other.chars()).take(length).take_while(|(a, b)| lower(*a) == lower(*b)).count()
    });
    Some(first.chars().take(length).collect())
}

pub fn listen(event: iced::Event, status: event::Status, id: window::Id) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key, modified_key, physical_key, modifiers, text, ..
        }) => Some(Message::Key {
            combos: keys::combos(&key, &modified_key, physical_key, modifiers),
            named: if let Key::Named(named) = key { Some(named) } else { None },
            text: text.map(|t| t.to_string()),
            captured: status == event::Status::Captured,
        }),
        iced::Event::Keyboard(keyboard::Event::ModifiersChanged(mods)) => Some(Message::Mods(mods)),
        iced::Event::Window(window::Event::Opened { size, .. }) => Some(Message::Opened(id, size)),
        iced::Event::Window(window::Event::Resized(size)) => Some(Message::Resized(size)),
        iced::Event::Window(window::Event::FileDropped(path)) => Some(Message::FileDropped(path)),
        iced::Event::Window(window::Event::Focused) => Some(Message::Focused),
        _ => None,
    }
}

fn watch(data: &(bool, Vec<PathBuf>)) -> impl iced::futures::Stream<Item = Message> + use<> {
    use notify::Watcher;
    let (config, paths) = data.clone();
    let scheme = theme::caelestia_file();
    iced::stream::channel(4, async move |mut output: iced::futures::channel::mpsc::Sender<Message>| {
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            // Caelestia keeps other files beside its colors, which change all the time.
            let news = |path: &PathBuf| !config || path.parent() != scheme.parent() || *path == scheme;
            if event.is_ok_and(|e| !e.kind.is_access() && (e.paths.is_empty() || e.paths.iter().any(news))) {
                let _ = send.send(());
            }
        });
        let Ok(mut watcher) = watcher else { return };
        for path in &paths {
            let _ = watcher.watch(path, notify::RecursiveMode::NonRecursive);
        }
        while receive.recv().await.is_some() {
            tokio::time::sleep(Duration::from_millis(120)).await;
            while receive.try_recv().is_ok() {}
            let message = if config { Message::ConfigChanged } else { Message::Changed };
            if output.send(message).await.is_err() {
                break;
            }
        }
    })
}
