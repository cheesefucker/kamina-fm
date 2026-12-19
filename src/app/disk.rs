//! The view of what takes up space, and cleaning it.
use super::*;
use crate::usage::{self, Counter, Folder, Homes, Junk, Why};

/// The last folder that was counted, for all tabs.
pub struct Usage {
    id: u64,
    root: PathBuf,
    /// Nothing while it is being counted.
    tree: Option<Arc<Folder>>,
    counter: Arc<Counter>,
    pub space: Option<Space>,
    /// Paths that changed since they were counted.
    changed: HashSet<PathBuf>,
    refreshing: bool,
}

/// What a job takes away from where it is now.
fn touched(job: &Job) -> Vec<PathBuf> {
    let trash = || vec![usage::trash_dir()];
    let pairs = |list: &[(PathBuf, PathBuf)]| list.iter().flat_map(|(a, b)| [a.clone(), b.clone()]).collect();
    match job {
        Job::Move { items, .. } | Job::Delete(items) => items.clone(),
        Job::Trash(items) | Job::Clean { paths: items, .. } => [items.clone(), trash()].concat(),
        Job::Restore(items) => items.iter().map(|i| i.original_path()).chain(trash()).collect(),
        Job::Purge(_) => trash(),
        Job::Extract { dest, .. } => vec![dest.clone()],
        Job::Rename(list) | Job::Undo(Undo::Moved(list) | Undo::Renamed(list)) => pairs(list),
        Job::Undo(Undo::Trashed(list) | Undo::Created(list)) => [list.clone(), trash()].concat(),
        Job::Copy { .. } | Job::Compress { .. } | Job::Link { .. } | Job::Write { .. } | Job::Undo(Undo::Mode(..)) => {
            Vec::new()
        }
    }
}

impl App {
    /// The counted folder this tab shows.
    pub fn usage_here(&self) -> Option<&Folder> {
        let (Location::Usage(path), Some(usage)) = (&self.tab().location, &self.usage) else { return None };
        usage.tree.as_ref()?.find(&usage.root, path)
    }

    /// How many files and bytes are counted so far.
    pub fn counting(&self) -> Option<(u64, u64)> {
        let usage = self.usage.as_ref().filter(|u| u.tree.is_none())?;
        Some((usage.counter.files.load(Ordering::Relaxed), usage.counter.bytes.load(Ordering::Relaxed)))
    }

    /// Height of the bar that tells what takes up the space.
    pub fn usage_height(&self) -> f32 {
        BANNER + 18.0 + (self.line() * 1.6).round()
    }

    pub(super) fn reload_usage(&mut self, path: PathBuf) -> Task<Message> {
        let known = self.usage.as_ref().filter(|u| path.starts_with(&u.root));
        let (Some(usage), id) = (known, self.tab().id) else { return self.count_usage(path) };
        self.tabs[self.active].loading = true;
        let Some(tree) = usage.tree.clone() else {
            self.tab_mut().entries.clear();
            self.arrange();
            return Task::none();
        };
        let root = usage.root.clone();
        if tree.find(&root, &path).is_none() {
            return self.count_usage(path);
        }
        let location = Location::Usage(path.clone());
        background(
            move || {
                let folder = tree.find(&root, &path).cloned().unwrap_or_default();
                usage::list(&path, &folder).map(|list| list.into_iter().map(Arc::new).collect())
            },
            move |result| Message::Loaded { tab: id, location, result },
        )
    }

    pub(super) fn count_usage(&mut self, root: PathBuf) -> Task<Message> {
        self.stop_counting();
        let id = self.id();
        let counter = Arc::new(Counter::default());
        self.usage = Some(Usage {
            id,
            root: root.clone(),
            tree: None,
            counter: counter.clone(),
            space: None,
            changed: HashSet::new(),
            refreshing: false,
        });
        let tab = self.tab_mut();
        tab.loading = true;
        tab.error = None;
        tab.entries.clear();
        self.arrange();
        let (send, mut receive) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let tree = usage::scan(&root, &counter);
            let _ = send.send(tree.map(|tree| (tree, places::space(&root))));
        });
        Task::stream(iced::stream::channel(4, async move |mut output: iced::futures::channel::mpsc::Sender<Message>| {
            loop {
                match tokio::time::timeout(Duration::from_millis(100), &mut receive).await {
                    Ok(Ok(Some((tree, space)))) => {
                        let _ = output.send(Message::Counted { id, tree, space }).await;
                        break;
                    }
                    Ok(_) => break,
                    // Shows how far it is.
                    Err(_) => {
                        let _ = output.send(Message::Nothing).await;
                    }
                }
            }
        }))
    }

    fn stop_counting(&mut self) {
        if let Some(usage) = self.usage.take() {
            usage.counter.stop.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn note_job(&self, job: &Job) -> Vec<PathBuf> {
        if self.usage.is_some() { touched(job) } else { Vec::new() }
    }

    /// Remembers paths whose sizes are not true any more.
    pub(super) fn touch(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        if let Some(usage) = &mut self.usage {
            usage.changed.extend(paths.into_iter().filter(|p| p.starts_with(&usage.root)));
        }
    }

    /// Counts changed folders again, and forgets everything once no tab needs it.
    pub(super) fn pump_usage(&mut self) -> Task<Message> {
        let Some(usage) = &mut self.usage else { return Task::none() };
        let shows = |location: &Location| matches!(location, Location::Usage(_));
        let open = self.tabs.iter().any(|t| shows(&t.location));
        let past = self.tabs.iter().any(|t| t.back.iter().chain(&t.forward).any(|(l, _)| shows(l)));
        if !open && (!past || usage.tree.is_none()) {
            self.stop_counting();
            self.clean_next = false;
            return Task::none();
        }
        let Some(tree) = usage.tree.clone().filter(|_| !usage.refreshing && !usage.changed.is_empty()) else {
            return Task::none();
        };
        usage.refreshing = true;
        let (id, root, changed) = (usage.id, usage.root.clone(), std::mem::take(&mut usage.changed));
        background(
            move || (usage::refresh(&root, &tree, &changed), places::space(&root)),
            move |(tree, space)| Message::Counted { id, tree, space },
        )
    }

    pub(super) fn counted(&mut self, id: u64, tree: Arc<Folder>, space: Option<Space>) -> Task<Message> {
        let Some(usage) = self.usage.as_mut().filter(|u| u.id == id) else { return Task::none() };
        usage.tree = Some(tree);
        usage.space = space;
        usage.refreshing = false;
        if !matches!(self.tab().location, Location::Usage(_)) {
            return Task::none();
        }
        let reload = self.reload();
        if std::mem::take(&mut self.clean_next) { Task::batch([reload, self.find_junk()]) } else { reload }
    }

    /// Shows what takes up the space of a folder, or goes back to its files.
    pub(super) fn toggle_usage(&mut self) -> Task<Message> {
        if self.chooser.is_some() {
            return Task::none();
        }
        if let Location::Usage(path) = &self.tab().location {
            let path = path.clone();
            return self.go(Location::Dir(path));
        }
        let path = match self.selection().as_slice() {
            [one] if one.dir && one.trash.is_none() => one.path.clone(),
            _ => self.here().unwrap_or_else(places::home),
        };
        self.go(Location::Usage(path))
    }

    pub(super) fn clean(&mut self) -> Task<Message> {
        if self.chooser.is_some() {
            return Task::none();
        }
        if self.usage_here().is_some() {
            return self.find_junk();
        }
        let task = if matches!(self.tab().location, Location::Usage(_)) {
            Task::none()
        } else {
            self.go(Location::Usage(places::home()))
        };
        // The folder may have been counted before.
        if self.usage_here().is_some() {
            return Task::batch([task, self.find_junk()]);
        }
        self.clean_next = true;
        task
    }

    fn find_junk(&mut self) -> Task<Message> {
        let Some(usage) = &self.usage else { return Task::none() };
        let (Some(tree), root) = (usage.tree.clone(), usage.root.clone()) else { return Task::none() };
        self.dialog = Some(Dialog::Clean { found: None, chosen: HashSet::new(), sure: false });
        background(move || Arc::new(usage::junk(&root, &tree, &Homes::own())), Message::Junk)
    }

    pub(super) fn found_junk(&mut self, list: Arc<Vec<Junk>>) {
        if let Some(Dialog::Clean { found, .. }) = &mut self.dialog {
            *found = Some(list);
        }
    }

    pub(super) fn choose_junk(&mut self, index: usize) {
        if let Some(Dialog::Clean { chosen, .. }) = &mut self.dialog
            && !chosen.remove(&index)
        {
            chosen.insert(index);
        }
    }

    /// Chooses everything of one sort, or nothing if all of it was chosen.
    pub(super) fn choose_all_junk(&mut self, why: Why) {
        let Some(Dialog::Clean { found: Some(found), chosen, .. }) = &mut self.dialog else { return };
        let all: Vec<_> = (0..found.len()).filter(|i| found[*i].why == why).collect();
        if all.iter().all(|i| chosen.contains(i)) {
            chosen.retain(|i| !all.contains(i));
        } else {
            chosen.extend(all);
        }
    }

    /// Asks once more, and deletes when that was confirmed.
    pub(super) fn submit_clean(&mut self) -> Task<Message> {
        let Some(Dialog::Clean { found: Some(found), chosen, sure }) = &mut self.dialog else { return Task::none() };
        if chosen.is_empty() {
            return Task::none();
        }
        if !*sure {
            *sure = true;
            return Task::none();
        }
        let chosen: Vec<_> = chosen.iter().map(|i| found[*i].clone()).collect();
        self.dialog = None;
        let trash = chosen.iter().any(|j| j.why == Why::Trash);
        let paths = chosen.into_iter().filter(|j| j.why != Why::Trash).map(|j| j.path).collect();
        self.start(Job::Clean { paths, trash })
    }

    #[cfg(test)]
    pub fn usage_id(&self) -> u64 {
        self.usage.as_ref().map_or(0, |u| u.id)
    }
}
