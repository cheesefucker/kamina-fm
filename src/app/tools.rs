//! Dialogs and features beside the file view: quick look, names for many files, the command list,
//! servers, encrypted drives, folder views, Git marks and choosing files for other programs.
use super::*;
use crate::chooser::{Reply as Chosen, Request};
use crate::entry::{Kind, human_size};

/// What the app opens with.
#[derive(Debug, Clone, Default)]
pub struct Start {
    pub location: Option<Location>,
    pub select: Vec<PathBuf>,
    pub properties: bool,
    pub chooser: Option<Request>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Template,
    Find,
    Replace,
    Start,
    Address,
    User,
    Password,
}

/// A line in the command list or the list of folders.
#[derive(Debug, Clone)]
pub struct Item {
    pub label: String,
    /// What the typed words are looked for in.
    key: String,
    pub hint: Option<String>,
    pub message: Message,
}

impl Item {
    pub fn matching<'a>(items: &'a [Self], filter: &str) -> Vec<&'a Self> {
        let filter = filter.to_lowercase();
        let words: Vec<_> = filter.split_whitespace().collect();
        items.iter().filter(|i| words.iter().all(|w| i.key.contains(w))).collect()
    }
}

pub fn sizes() -> [(&'static str, (u64, u64)); 4] {
    [
        (t!("Up to 1 MB"), (0, 1_000_000)),
        (t!("1 to 100 MB"), (1_000_000, 100_000_000)),
        (t!("100 MB to 1 GB"), (100_000_000, 1_000_000_000)),
        (t!("Over 1 GB"), (1_000_000_000, u64::MAX)),
    ]
}

pub fn periods() -> [(&'static str, i64); 4] {
    [(t!("Last 24 hours"), 1), (t!("Last 7 days"), 7), (t!("Last 30 days"), 30), (t!("Last year"), 365)]
}

impl Operation {
    pub(super) fn measure(&mut self, done: u64, total: u64) {
        if self.bytes.is_none() {
            return;
        }
        self.bytes = Some((done, total));
        let time = self.sample.0.elapsed().as_secs_f32();
        if time >= 0.5 {
            let now = done.saturating_sub(self.sample.1) as f32 / time;
            self.speed = if self.speed == 0.0 { now } else { self.speed * 0.7 + now * 0.3 };
            self.sample = (Instant::now(), done);
        }
    }

    /// "1.2 GB of 4.0 GB, 120.0 MB/s, 25 s left"
    pub fn detail(&self) -> Option<String> {
        let (done, total) = self.bytes.filter(|b| b.1 > 0)?;
        let mut text = t!("{} of {}", human_size(done), human_size(total));
        if self.paused {
            return Some(format!("{text} · {}", t!("paused")));
        }
        if self.speed >= 1.0 {
            let left = (total.saturating_sub(done) as f32 / self.speed).ceil() as u64;
            let left = match left {
                0..60 => t!("{} s left", left),
                60..3600 => t!("{} min left", left.div_ceil(60)),
                _ => t!("{} h left", left.div_ceil(3600)),
            };
            text = format!("{text} · {} · {left}", t!("{}/s", human_size(self.speed as u64)));
        }
        Some(text)
    }
}

impl App {
    pub(super) fn open_start(&mut self, location: Option<Location>) -> Task<Message> {
        if let Some(location) = location {
            return self.open_tab(location);
        }
        if let Some(chooser) = &self.chooser {
            let folder = chooser.request.folder.clone().filter(|f| f.is_dir());
            return self.open_tab(Location::Dir(folder.unwrap_or_else(places::home)));
        }
        let tabs: Vec<_> = self.state.tabs.iter().filter(|p| p.is_dir()).cloned().collect();
        if !self.config.window.restore_tabs || tabs.is_empty() {
            return self.open_tab(Location::Dir(places::home()));
        }
        let active = self.state.active;
        let mut tasks: Vec<_> = tabs.into_iter().map(|p| self.open_tab(Location::Dir(p))).collect();
        tasks.push(self.switch(active));
        Task::batch(tasks)
    }

    /// The picture of a folder, and whether the user chose it.
    pub fn folder_glyph(&self, path: &Path, name: &str) -> (Option<&'static str>, bool) {
        if let Some(chosen) = self.state.icons.get(path) {
            return (folders::known(chosen), true);
        }
        let special = self.icons.special(path);
        let guess = || self.folders.guess(path, name).filter(|_| self.config.view.folder_icons);
        (special.or_else(guess), false)
    }

    pub fn icon(&self, entry: &Entry) -> crate::icons::Icon {
        if !entry.dir {
            return self.icons.file(entry);
        }
        let (glyph, chosen) = self.folder_glyph(&entry.path, &entry.name);
        self.icons.folder(glyph, chosen)
    }

    /// Looks into the folders on the screen whose names do not tell enough.
    pub(super) fn pump_folders(&mut self) -> Task<Message> {
        if !self.config.view.folder_icons {
            return Task::none();
        }
        let range = self.geometry().visible(self.tab().scroll);
        let list: Vec<_> = self.tab().shown[range]
            .iter()
            .filter(|e| e.dir && !self.state.icons.contains_key(&e.path) && self.icons.special(&e.path).is_none())
            .filter(|e| self.folders.wants(&e.path, &e.name, e.mtime))
            .map(|e| (e.path.clone(), e.mtime))
            .collect();
        if list.is_empty() {
            return Task::none();
        }
        self.folders.start(&list);
        background(
            move || {
                let look = |(path, mtime): (PathBuf, i64)| {
                    let content = folders::look_into(&path);
                    (path, mtime, content)
                };
                list.into_iter().map(look).collect()
            },
            Message::Looked,
        )
    }

    pub(super) fn move_icons(&mut self, undo: Option<&Undo>) {
        let Some(Undo::Moved(pairs) | Undo::Renamed(pairs)) = undo else { return };
        if self.state.icons.keys().any(|path| pairs.iter().any(|(from, _)| path.starts_with(from))) {
            self.change_state(|s| s.move_icons(pairs));
        }
    }

    fn change_state(&mut self, act: impl FnOnce(&mut State)) {
        self.state = State::change(&self.state_file, act);
    }

    pub(super) fn keep_tabs(&mut self) {
        if !self.config.window.restore_tabs || self.chooser.is_some() {
            return;
        }
        let tabs: Vec<_> = self.tabs.iter().filter_map(|t| t.location.path().map(Path::to_path_buf)).collect();
        let before = &self.tabs[..self.active];
        let active = before.iter().filter(|t| t.location.path().is_some()).count().min(tabs.len().saturating_sub(1));
        if tabs != self.state.tabs || active != self.state.active {
            self.change_state(|s| (s.tabs, s.active) = (tabs, active));
        }
    }

    pub(super) fn remember_visit(&mut self) {
        if let Some(path) = self.here()
            && path != places::home()
            && self.chooser.is_none()
        {
            self.change_state(|s| s.visit(path));
        }
    }

    pub(super) fn remember_opened(&mut self, files: &[PathBuf]) {
        if !files.is_empty() && self.chooser.is_none() {
            self.change_state(|s| s.opened(files));
        }
    }

    pub fn has_own_view(&self) -> bool {
        self.tab().location.path().is_some_and(|p| self.state.views.contains_key(p))
    }

    /// Takes the view this folder was given, or goes back to the usual one.
    pub(super) fn use_view(&mut self) {
        let recent = state::View { mode: Mode::List, sort: Sort::Modified, descending: true };
        let own = match &self.tab().location {
            Location::Dir(path) => self.state.views.get(path).copied(),
            Location::Trash => None,
            Location::Recent => Some(recent),
            Location::Usage(_) => Some(state::View { sort: Sort::Size, ..recent }),
        };
        let tab = self.tab_mut();
        let now = state::View { mode: tab.mode, sort: tab.sort, descending: tab.descending };
        let usual = tab.base.take().unwrap_or(now);
        if own.is_some() {
            tab.base = Some(usual);
        }
        let view = own.unwrap_or(usual);
        (tab.mode, tab.sort, tab.descending) = (view.mode, view.sort, view.descending);
    }

    fn view(&self) -> state::View {
        let tab = self.tab();
        state::View { mode: tab.mode, sort: tab.sort, descending: tab.descending }
    }

    /// Saves a changed view, if this folder has its own.
    pub(super) fn keep_view(&mut self) {
        if let Some(path) = self.here().filter(|_| self.has_own_view()) {
            let view = self.view();
            self.change_state(|s| {
                s.views.insert(path, view);
            });
        }
    }

    pub(super) fn refresh_marks(&mut self) -> Task<Message> {
        let Some(dir) = self.here().filter(|_| self.config.view.git) else {
            self.repo = None;
            return Task::none();
        };
        let tab = self.tab().id;
        background(
            move || {
                let (marks, repo) = git::status(&dir);
                (marks, repo.map(Arc::new), dir)
            },
            move |(marks, repo, dir)| Message::Git { tab, dir, marks, repo },
        )
    }

    /// Forgets the marks of the last folder, and the repository if that was left too.
    pub(super) fn leave_repo(&mut self) {
        self.marks.clear();
        let here = self.here();
        if self.repo.as_ref().is_some_and(|r| !here.is_some_and(|h| h.starts_with(&r.root))) {
            self.repo = None;
        }
    }

    fn load_details(&self) -> Task<Message> {
        let Some(repo) = self.repo.clone() else { return Task::none() };
        background(
            move || (repo.root.clone(), Arc::new(git::details(&repo))),
            |(root, details)| Message::GitDetails(root, details),
        )
    }

    pub(super) fn open_drive(&mut self, device: String) -> Task<Message> {
        let drive = self.drives.iter().find(|d| d.device == device);
        if let Some(drive) = drive.filter(|d| d.kind == places::Kind::Locked).cloned() {
            self.dialog = Some(Dialog::Unlock { drive, text: String::new(), error: None, busy: false });
            return operation::focus(DIALOG_INPUT);
        }
        background(move || places::mount(&device), Message::MountDone)
    }

    fn show_preview(&mut self, entry: Arc<Entry>, page: usize) -> Task<Message> {
        // The old page stays until the new one is there.
        let old = match self.dialog.take() {
            Some(Dialog::Preview { entry: before, content, .. }) if before.path == entry.path => content,
            _ => None,
        };
        self.dialog = Some(Dialog::Preview { entry: entry.clone(), content: old, page });
        background(
            move || {
                let load = std::panic::AssertUnwindSafe(|| crate::preview::load(&entry, page));
                let content = std::panic::catch_unwind(load).unwrap_or(Content::Nothing(String::new()));
                (entry.path.clone(), Arc::new(content))
            },
            move |(path, content)| Message::Previewed { path, page, content },
        )
    }

    /// Keys of the dialogs that have more than a text field. Returns nothing for keys they do not use.
    pub(super) fn dialog_key(&mut self, combos: &[Combo], named: Option<Named>, captured: bool) -> Option<Task<Message>> {
        match &mut self.dialog {
            Some(Dialog::Preview { page, .. }) => {
                let page = *page;
                let action = match self.keymap.find(&[combos.to_vec()]) {
                    Lookup::Hit(Target::Action(action)) => action,
                    _ => return None,
                };
                match action {
                    Action::Preview => Some(self.close_dialog()),
                    Action::PageDown => Some(self.handle(Message::PreviewPage(page + 1))),
                    Action::PageUp => Some(self.handle(Message::PreviewPage(page.saturating_sub(1)))),
                    action if action.is_cursor() => {
                        let moved = self.move_cursor(action, false);
                        let entry = self.tab().cursor.and_then(|i| self.tab().shown.get(i)).cloned();
                        let shown = entry.map_or_else(Task::none, |e| self.show_preview(e, 0));
                        Some(Task::batch([moved, shown]))
                    }
                    _ => None,
                }
            }
            Some(Dialog::Palette { items, filter, selected, .. }) => {
                let count = Item::matching(items, filter).len();
                match named {
                    Some(Named::ArrowDown) if count > 0 => *selected = (*selected + 1) % count,
                    Some(Named::ArrowUp) if count > 0 => *selected = (*selected + count - 1) % count,
                    _ => return None,
                }
                Some(Task::none())
            }
            Some(Dialog::Renames { .. } | Dialog::Connect { .. }) if named == Some(Named::Tab) && !captured => {
                Some(if self.mods.shift() { operation::focus_previous() } else { operation::focus_next() })
            }
            _ => None,
        }
    }

    pub(super) fn ask_names(&mut self, entries: Vec<Arc<Entry>>) -> Task<Message> {
        let pattern = Pattern::default();
        let plan = Arc::new(pattern.plan(&entries));
        self.dialog = Some(Dialog::Renames { entries, pattern, plan });
        operation::focus(DIALOG_INPUT).chain(operation::move_cursor_to_end(DIALOG_INPUT))
    }

    fn open_palette(&mut self) -> Task<Message> {
        let mut items: Vec<_> = keys::ACTIONS
            .iter()
            .filter(|a| !a.0.is_cursor() && !matches!(a.0, Action::Palette | Action::ToggleSelect))
            .map(|(action, _, title, _, _)| {
                let label = action.title().trim_end_matches('…').to_string();
                Item {
                    key: format!("{} {}", label, title).to_lowercase(),
                    label,
                    hint: self.keymap.label(Target::Action(*action)),
                    message: Message::Act(*action),
                }
            })
            .collect();
        items.extend(self.config.commands.iter().enumerate().map(|(index, command)| Item {
            label: command.name.clone(),
            key: command.name.to_lowercase(),
            hint: self.keymap.label(Target::Command(index)),
            message: Message::Run(index),
        }));
        self.show_items(items, false)
    }

    fn show_items(&mut self, items: Vec<Item>, jump: bool) -> Task<Message> {
        self.dialog = Some(Dialog::Palette { items: Arc::new(items), filter: String::new(), selected: 0, jump });
        operation::focus(DIALOG_INPUT)
    }

    pub(super) fn act_tools(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::Preview => {
                let first = self.selection().first().cloned();
                let entry = first.or_else(|| self.tab().cursor.and_then(|i| self.tab().shown.get(i)).cloned());
                entry.map_or_else(Task::none, |entry| {
                    if self.tab().selected.is_empty()
                        && let Some(index) = self.tab().cursor
                    {
                        self.select_only(index);
                    }
                    self.show_preview(entry, 0)
                })
            }
            Action::Duplicate | Action::Link => {
                let items = self.selected_paths();
                let Some(dest) = self.here().filter(|_| !items.is_empty()) else { return Task::none() };
                if action == Action::Link {
                    return self.start(Job::Link { items, dest });
                }
                // Found files get their copy beside them, not in the open folder.
                let mut tasks = Vec::new();
                let mut folders: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
                for item in items {
                    let parent = item.parent().unwrap_or(&dest).to_path_buf();
                    match folders.iter_mut().find(|f| f.0 == parent) {
                        Some(folder) => folder.1.push(item),
                        None => folders.push((parent, vec![item])),
                    }
                }
                for (dest, items) in folders {
                    tasks.push(self.start(Job::Copy { items, dest }));
                }
                Task::batch(tasks)
            }
            Action::SearchContents => {
                let text = self.tab().search.clone().unwrap_or_default();
                let filter = &mut self.tab_mut().filter;
                (filter.contents, filter.deep) = (true, true);
                self.open_search(text)
            }
            Action::Jump => {
                let own = self.state.frequent();
                let marked: Vec<_> = self.bookmarks.iter().map(|b| b.path.clone()).collect();
                let here = self.here();
                background(
                    move || {
                        let mut seen = HashSet::new();
                        let all = own.into_iter().chain(state::zoxide()).chain(marked);
                        all.filter(|p| Some(p) != here.as_ref() && seen.insert(p.clone()) && p.is_dir()).collect()
                    },
                    Message::Jumps,
                )
            }
            Action::Recent => self.go(Location::Recent),
            Action::Usage => self.toggle_usage(),
            Action::Clean => self.clean(),
            Action::Connect => {
                self.dialog = Some(Dialog::Connect {
                    address: String::new(),
                    user: String::new(),
                    password: String::new(),
                    refused: None,
                    busy: false,
                });
                operation::focus(DIALOG_INPUT)
            }
            Action::ReopenTab => {
                let Some((location, back, forward)) = self.closed.pop() else {
                    return self.notify(t!("No closed tabs"), false, false);
                };
                let task = self.open_tab(location);
                let tab = self.tab_mut();
                (tab.back, tab.forward) = (back, forward);
                task
            }
            Action::RememberView => {
                let Some(path) = self.here() else { return Task::none() };
                if self.has_own_view() {
                    self.change_state(|s| {
                        s.views.remove(&path);
                    });
                    self.use_view();
                    self.arrange();
                    self.new_scene(0.0);
                    return self.notify(t!("This folder has the usual view again"), false, false);
                }
                let view = self.view();
                self.change_state(|s| {
                    s.views.insert(path, view);
                });
                self.tab_mut().base = Some(view);
                self.notify(t!("This folder keeps its view and sorting"), false, false)
            }
            Action::FolderIcon => {
                let entries = self.selection();
                let mut paths: Vec<_> =
                    entries.iter().filter(|e| e.dir && e.trash.is_none()).map(|e| e.path.clone()).collect();
                if entries.is_empty() {
                    paths.extend(self.here());
                }
                if paths.is_empty() {
                    return self.notify(t!("Select a folder first"), false, false);
                }
                self.dialog = Some(Dialog::FolderIcon { paths, filter: String::new() });
                operation::focus(DIALOG_INPUT)
            }
            Action::Palette => self.open_palette(),
            Action::Git => {
                let Some(repo) = &self.repo else {
                    return self.notify(t!("This folder is not in a Git repository"), false, false);
                };
                let part = if repo.changes.is_empty() { GitPart::Commits } else { GitPart::Changes };
                self.dialog = Some(Dialog::Git { part, details: None });
                // Changes in other folders are not watched, so the list may be old.
                Task::batch([self.refresh_marks(), self.load_details()])
            }
            _ => Task::none(),
        }
    }

    pub(super) fn handle_tools(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Jumps(paths) => {
                if paths.is_empty() {
                    return self.notify(t!("Folders you visit often will appear here"), false, false);
                }
                let items = paths.into_iter().map(|path| {
                    let label = places::pretty(&path);
                    Item { key: label.to_lowercase(), label, hint: None, message: Message::Go(Location::Dir(path)) }
                });
                let items = items.collect();
                self.show_items(items, true)
            }
            Message::Counted { id, tree, space } => self.counted(id, tree, space),
            Message::Junk(list) => {
                self.found_junk(list);
                Task::none()
            }
            Message::ChooseJunk(index) => {
                self.choose_junk(index);
                Task::none()
            }
            Message::ChooseAllJunk(why) => {
                self.choose_all_junk(why);
                Task::none()
            }
            Message::Looked(list) => {
                self.folders.learn(list);
                Task::none()
            }
            Message::SetFolderIcon(icon) => {
                let Some(Dialog::FolderIcon { paths, .. }) = self.dialog.take() else { return Task::none() };
                self.change_state(|s| {
                    for path in paths {
                        match icon {
                            Some(icon) => s.icons.insert(path, icon.to_string()),
                            None => s.icons.remove(&path),
                        };
                    }
                });
                Task::none()
            }
            Message::Pick(index) => {
                let Some(Dialog::Palette { items, filter, .. }) = &self.dialog else { return Task::none() };
                let picked = Item::matching(items, filter).get(index).map(|i| i.message.clone());
                let Some(picked) = picked else { return Task::none() };
                self.dialog = None;
                self.handle(picked)
            }
            Message::Previewed { path, page: at, content: new } => {
                if let Some(Dialog::Preview { entry, content, page }) = &mut self.dialog
                    && entry.path == path
                    && *page == at
                {
                    *content = Some(new);
                }
                Task::none()
            }
            Message::PreviewPage(to) => {
                let Some(Dialog::Preview { entry, content, page }) = &self.dialog else { return Task::none() };
                let pages = match content.as_deref() {
                    Some(Content::Picture { pages, .. }) => *pages,
                    _ => 1,
                };
                if to == *page || to >= pages {
                    return Task::none();
                }
                let entry = entry.clone();
                self.show_preview(entry, to)
            }
            Message::Git { tab, dir, marks, repo } => {
                if self.tab().id != tab || self.here() != Some(dir) {
                    return Task::none();
                }
                let moved = repo.as_ref().map(|r| (&r.root, &r.id)) != self.repo.as_ref().map(|r| (&r.root, &r.id));
                self.marks = marks;
                self.repo = repo;
                if moved && matches!(self.dialog, Some(Dialog::Git { .. })) {
                    return self.load_details();
                }
                Task::none()
            }
            Message::GitDetails(root, found) => {
                if let Some(Dialog::Git { details, .. }) = &mut self.dialog
                    && self.repo.as_ref().is_some_and(|r| r.root == root)
                {
                    *details = Some(found);
                }
                Task::none()
            }
            Message::GitPart(to) => {
                if let Some(Dialog::Git { part, .. }) = &mut self.dialog {
                    *part = to;
                }
                Task::none()
            }
            Message::GitShow(path) => {
                self.dialog = None;
                // The folder of a deleted file may be gone as well.
                let Some(folder) = path.ancestors().skip(1).find(|p| p.is_dir()).map(Path::to_path_buf) else {
                    return Task::none();
                };
                let task = self.go(Location::Dir(folder));
                if path.exists() {
                    self.tab_mut().select_next.push(path);
                }
                task
            }
            Message::LastCommit(path, found) => {
                if let Some(Dialog::Properties { entries, commit, .. }) = &mut self.dialog
                    && entries.first().is_some_and(|e| e.path == path)
                {
                    *commit = found;
                }
                Task::none()
            }
            Message::Field(field, text) => {
                match &mut self.dialog {
                    Some(Dialog::Renames { entries, pattern, plan }) => {
                        match field {
                            Field::Template => pattern.template = text,
                            Field::Find => pattern.find = text,
                            Field::Replace => pattern.replace = text,
                            Field::Start => pattern.start = text.chars().filter(char::is_ascii_digit).take(9).collect(),
                            _ => {}
                        }
                        *plan = Arc::new(pattern.plan(entries));
                    }
                    Some(Dialog::Connect { address, user, password, refused, .. }) => {
                        // Trust is given to one server, not to the next one that is typed.
                        if field == Field::Address {
                            *refused = None;
                        }
                        match field {
                            Field::Address => *address = text,
                            Field::User => *user = text,
                            Field::Password => *password = text,
                            _ => {}
                        }
                    }
                    _ => {}
                }
                Task::none()
            }
            Message::Server(server) => {
                if let Some(Dialog::Connect { address, refused, .. }) = &mut self.dialog {
                    *address = server;
                    *refused = None;
                }
                Task::none()
            }
            Message::Connected(result) => {
                let Some(Dialog::Connect { address, refused, busy, .. }) = &mut self.dialog else {
                    return self.refresh_drives();
                };
                *busy = false;
                match result {
                    Ok(path) => {
                        let server = places::server_address(address);
                        self.dialog = None;
                        self.change_state(|s| {
                            s.servers.retain(|a| Some(a) != server.as_ref());
                            s.servers.splice(0..0, server);
                            s.servers.truncate(8);
                        });
                        Task::batch([self.refresh_drives(), self.go(Location::Dir(path))])
                    }
                    Err(why) => {
                        *refused = Some(why);
                        Task::none()
                    }
                }
            }
            Message::Unlocked(result) => {
                let refresh = self.refresh_drives();
                let task = match result {
                    Ok(path) => {
                        if matches!(self.dialog, Some(Dialog::Unlock { .. })) {
                            self.dialog = None;
                        }
                        self.go(Location::Dir(path))
                    }
                    Err(why) => match &mut self.dialog {
                        Some(Dialog::Unlock { error, busy, .. }) => {
                            (*error, *busy) = (Some(why), false);
                            Task::none()
                        }
                        _ => self.fail(why),
                    },
                };
                Task::batch([refresh, task])
            }
            Message::Filter(filter) => {
                self.menu = None;
                self.tab_mut().filter = filter;
                let text = self.tab().search.clone().unwrap_or_default();
                self.edit_search(text)
            }
            Message::FilterMenu(part, at) => {
                let items = self.filter_menu(part);
                self.menu = Some(Menu { at, items });
                Task::none()
            }
            Message::SetMode(path, mode) => match ops::set_mode(&path, mode) {
                Ok(old) => {
                    self.record(Undo::Mode(path, old));
                    self.reload()
                }
                Err(e) => self.fail(e.to_string()),
            },
            Message::Pause(id) => {
                if let Some(op) = self.operations.iter_mut().find(|o| o.id == id) {
                    op.paused = !op.paused;
                    op.control.pause.store(op.paused, Ordering::Relaxed);
                    op.speed = 0.0;
                    op.sample = (Instant::now(), op.bytes.map_or(0, |b| b.0));
                }
                Task::none()
            }
            Message::ClipData { data, ext, dest } => {
                let name = if ext == "txt" { t!("Pasted text") } else { t!("Pasted picture") };
                self.start(Job::Write { target: dest.join(format!("{name}.{ext}")), data })
            }
            Message::Chosen => self.choose(),
            Message::ChooserName(name) => {
                if let Some(chooser) = &mut self.chooser {
                    chooser.name = name;
                }
                Task::none()
            }
            Message::ChooserFilter(index) => {
                self.menu = None;
                if let Some(chooser) = &mut self.chooser {
                    chooser.filter = index;
                }
                self.arrange();
                Task::none()
            }
            Message::ChooserFilters(at) => {
                let Some(chooser) = &self.chooser else { return Task::none() };
                let filters = chooser.request.filters.iter().enumerate();
                let items = filters
                    .map(|(index, (label, _))| option(label, Message::ChooserFilter(index), index == chooser.filter))
                    .collect();
                self.menu = Some(Menu { at, items });
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn filter_menu(&self, part: FilterPart) -> Vec<MenuItem> {
        let filter = &self.tab().filter;
        let with = |change: &dyn Fn(&mut Filter)| {
            let mut filter = filter.clone();
            change(&mut filter);
            Message::Filter(filter)
        };
        let mut items = match part {
            FilterPart::Kind => vec![option(t!("Any type"), with(&|f| f.kind = None), filter.kind.is_none())],
            FilterPart::Size => vec![option(t!("Any size"), with(&|f| f.size = None), filter.size.is_none())],
            FilterPart::Date => vec![option(t!("Any time"), with(&|f| f.days = None), filter.days.is_none())],
        };
        items.push(MenuItem::Separator);
        match part {
            FilterPart::Kind => items.extend(Kind::ALL.map(|kind| {
                option(kind.title(), with(&|f| f.kind = Some(kind)), filter.kind == Some(kind))
            })),
            FilterPart::Size => items.extend(sizes().map(|(label, size)| {
                option(label, with(&|f| f.size = Some(size)), filter.size == Some(size))
            })),
            FilterPart::Date => items.extend(periods().map(|(label, days)| {
                option(label, with(&|f| f.days = Some(days)), filter.days == Some(days))
            })),
        }
        items
    }

    pub(super) fn submit_tools(&mut self, dialog: Dialog) -> Task<Message> {
        match dialog {
            Dialog::Preview { entry, .. } => {
                self.dialog = None;
                if entry.trash.is_some() {
                    return self.notify(t!("Restore the item to open it"), false, false);
                }
                self.open_selection(false)
            }
            Dialog::Palette { selected, .. } => self.handle(Message::Pick(selected)),
            Dialog::Renames { plan, .. } => {
                if plan.iter().any(|p| p.2.is_some()) {
                    return Task::none();
                }
                self.dialog = None;
                let pairs: Vec<_> =
                    plan.iter().filter(|p| p.0 != p.1).map(|(from, to, _)| (from.clone(), to.clone())).collect();
                if pairs.is_empty() { Task::none() } else { self.start(Job::Rename(pairs)) }
            }
            Dialog::Connect { address, user, password, refused, busy } => {
                let Some(target) = places::server_address(&address).filter(|_| !busy) else { return Task::none() };
                if let Some(Dialog::Connect { busy, .. }) = &mut self.dialog {
                    *busy = true;
                }
                let trust = matches!(refused, Some(Refused::Unknown(_)));
                let login = places::Login { user, password, trust };
                background(move || places::connect(&target, &login), Message::Connected)
            }
            Dialog::Unlock { drive, text, busy, .. } => {
                if busy || text.is_empty() {
                    return Task::none();
                }
                if let Some(Dialog::Unlock { busy, .. }) = &mut self.dialog {
                    *busy = true;
                }
                background(move || places::unlock(&drive.device, &text), Message::Unlocked)
            }
            Dialog::Clean { .. } => self.submit_clean(),
            Dialog::Overwrite(path) => self.answer_chooser(vec![path]),
            Dialog::FolderIcon { filter, .. } => {
                let first = folders::matching(&filter).first().copied().filter(|_| !filter.trim().is_empty());
                first.map_or_else(Task::none, |icon| self.handle(Message::SetFolderIcon(Some(icon))))
            }
            _ => Task::none(),
        }
    }

    /// Puts the name of a clicked file into the name field when something is saved.
    pub(super) fn follow_selection(&mut self, before: &HashSet<PathBuf>) {
        let Some(chooser) = self.chooser.as_ref().filter(|c| c.request.save) else { return };
        if let [one] = self.selection().as_slice()
            && !one.dir
            && one.name != chooser.name
            && *before != self.tab().selected
        {
            let name = one.name.clone();
            if let Some(chooser) = &mut self.chooser {
                chooser.name = name;
            }
        }
    }

    fn choose(&mut self) -> Task<Message> {
        let Some(chooser) = &self.chooser else { return Task::none() };
        let (save, multiple, folders) = (chooser.request.save, chooser.request.multiple, chooser.folders());
        let name = chooser.name.trim().to_string();
        let entries = self.selection();
        let here = self.here();
        if save {
            let Some(here) = here.filter(|_| !name.is_empty()) else { return Task::none() };
            let path = places::normalize(&places::expand(&name, &here));
            if path.is_dir() {
                return self.go(Location::Dir(path));
            }
            if !path.parent().is_some_and(Path::is_dir) {
                return self.fail(t!("This folder does not exist"));
            }
            if std::fs::symlink_metadata(&path).is_ok() {
                self.dialog = Some(Dialog::Overwrite(path));
                return Task::none();
            }
            return self.answer_chooser(vec![path]);
        }
        let paths: Vec<_> = entries.iter().filter(|e| e.dir == folders).map(|e| e.path.clone()).collect();
        if folders && paths.is_empty() {
            return here.map_or_else(Task::none, |here| self.answer_chooser(vec![here]));
        }
        match paths.as_slice() {
            [] => match entries.as_slice() {
                [one] if one.dir => self.go(Location::Dir(one.path.clone())),
                _ => self.notify(t!("Select a file first"), false, false),
            },
            [_, _, ..] if !multiple => self.notify(t!("Only one can be chosen"), false, false),
            _ => self.answer_chooser(paths),
        }
    }

    fn answer_chooser(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        self.dialog = None;
        let Some(chooser) = &mut self.chooser else { return Task::none() };
        let reply = Chosen { paths, filter: chooser.filter };
        if cfg!(not(test)) {
            use std::io::Write;
            let text = serde_json::to_string(&reply).unwrap_or_default();
            let _ = writeln!(std::io::stdout(), "{text}");
        }
        chooser.reply = Some(reply);
        iced::exit()
    }
}

fn option(label: &str, message: Message, on: bool) -> MenuItem {
    MenuItem::Entry { label: label.into(), hint: None, message, danger: false, checked: Some(on) }
}
