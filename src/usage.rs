//! What takes up space on a drive: sizes of all folders, what is in them, and what can be cleaned.
use crate::entry::{self, Category, Entry, Location};
use crate::places;
use crate::t;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Kinds of files that are told apart, in the order they are shown.
pub const KINDS: usize = 8;
/// Files from this size on are remembered by name.
const LARGE: u64 = 100_000_000;
/// Smaller finds are not worth cleaning.
const WORTH: u64 = 10_000_000;
const MAX_LARGE: usize = 30;

pub fn kind_title(kind: usize) -> &'static str {
    match kind {
        0 => t!("Videos"),
        1 => t!("Images"),
        2 => t!("Music"),
        3 => t!("Archives"),
        4 => t!("Documents"),
        5 => t!("Text and code"),
        6 => t!("Programs"),
        _ => t!("Other"),
    }
}

fn kind_of(name: &OsStr, meta: &Metadata) -> usize {
    thread_local!(static KNOWN: RefCell<HashMap<&'static str, usize>> = RefCell::default());
    let mime = entry::mime_for(&name.to_string_lossy(), meta.mode() & 0o111 != 0);
    KNOWN.with_borrow_mut(|known| {
        *known.entry(mime).or_insert_with(|| match entry::category(mime) {
            Category::Video => 0,
            Category::Image => 1,
            Category::Audio => 2,
            Category::Archive => 3,
            Category::Document => 4,
            Category::Text | Category::Code => 5,
            Category::Program => 6,
            _ => 7,
        })
    })
}

/// What a file takes up on the drive, which is less than its length if it has holes.
fn taken(meta: &Metadata) -> u64 {
    meta.blocks() * 512
}

/// A folder with the sums of everything below it.
#[derive(Debug, Clone, Default)]
pub struct Folder {
    name: OsString,
    pub size: u64,
    pub files: u64,
    pub kinds: [u64; KINDS],
    /// Folders below that could not be opened.
    pub closed: u64,
    /// Whether another drive is mounted somewhere below. Its files are not counted.
    mounts: bool,
    /// Whether a program marked it as a cache, see https://bford.info/cachedir/
    tagged: bool,
    large: Vec<(OsString, u64)>,
    dirs: Vec<Arc<Folder>>,
}

impl Folder {
    fn child(&self, name: &OsStr) -> Option<&Arc<Self>> {
        self.dirs.iter().find(|d| d.name == name)
    }

    /// The folder at `path`, when this one is at `root`.
    pub fn find(&self, root: &Path, path: &Path) -> Option<&Self> {
        path.strip_prefix(root).ok()?.iter().try_fold(self, |at, name| at.child(name).map(|f| &**f))
    }

    fn adopt(&mut self, dirs: Vec<Arc<Self>>) {
        for dir in &dirs {
            self.size += dir.size;
            self.files += dir.files;
            self.closed += dir.closed;
            self.mounts |= dir.mounts;
            for (sum, size) in self.kinds.iter_mut().zip(dir.kinds) {
                *sum += size;
            }
        }
        self.dirs = dirs;
    }
}

/// Tells how far counting is, and lets the interface stop it.
#[derive(Debug, Default)]
pub struct Counter {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub stop: AtomicBool,
}

struct Walker<'a> {
    counter: &'a Counter,
    /// Where other drives are mounted.
    mounts: HashSet<PathBuf>,
    /// Folders, and files with more than one name, so nothing is counted twice.
    seen: Mutex<HashSet<(u64, u64)>>,
    /// How many more threads may be started.
    spare: AtomicIsize,
}

impl<'a> Walker<'a> {
    fn new(root: &Path, counter: &'a Counter) -> Self {
        let text = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let threads = std::thread::available_parallelism().map_or(4, usize::from).min(16);
        Self {
            counter,
            mounts: foreign(&text, &real).into_iter().map(|rest| root.join(rest)).collect(),
            seen: Mutex::default(),
            spare: AtomicIsize::new(threads as isize),
        }
    }

    fn first(&self, meta: &Metadata) -> bool {
        self.seen.lock().is_ok_and(|mut seen| seen.insert((meta.dev(), meta.ino())))
    }

    fn take_thread(&self) -> bool {
        if self.spare.fetch_sub(1, Ordering::Relaxed) > 0 {
            return true;
        }
        self.spare.fetch_add(1, Ordering::Relaxed);
        false
    }

    /// The files of a folder, and the names of the folders in it.
    fn read(&self, path: &Path) -> (Folder, Vec<OsString>) {
        let mut folder = Folder { name: path.file_name().unwrap_or_default().into(), ..Default::default() };
        let mut names = Vec::new();
        if self.counter.stop.load(Ordering::Relaxed) {
            return (folder, names);
        }
        let Ok(items) = std::fs::read_dir(path) else {
            folder.closed = 1;
            return (folder, names);
        };
        for item in items.flatten() {
            let Ok(meta) = item.metadata() else { continue };
            let name = item.file_name();
            if meta.is_dir() {
                if self.mounts.contains(&item.path()) {
                    folder.mounts = true;
                } else if self.first(&meta) {
                    folder.size += taken(&meta);
                    names.push(name);
                }
                continue;
            }
            if meta.nlink() > 1 && !self.first(&meta) {
                continue;
            }
            let size = taken(&meta);
            folder.size += size;
            folder.files += 1;
            folder.kinds[kind_of(&name, &meta)] += size;
            folder.tagged |= name == "CACHEDIR.TAG";
            if size >= LARGE {
                folder.large.push((name, size));
            }
        }
        self.counter.files.fetch_add(folder.files, Ordering::Relaxed);
        self.counter.bytes.fetch_add(folder.size, Ordering::Relaxed);
        (folder, names)
    }

    fn walk(&self, path: &Path) -> Arc<Folder> {
        let (mut folder, names) = self.read(path);
        let dirs = std::thread::scope(|scope| {
            let mut dirs = Vec::with_capacity(names.len());
            let mut running = Vec::new();
            let many = names.len() > 1;
            for name in names {
                let child = path.join(name);
                if many && self.take_thread() {
                    running.push(scope.spawn(move || {
                        let found = self.walk(&child);
                        self.spare.fetch_add(1, Ordering::Relaxed);
                        found
                    }));
                } else {
                    dirs.push(self.walk(&child));
                }
            }
            dirs.extend(running.into_iter().filter_map(|r| r.join().ok()));
            dirs
        });
        folder.adopt(dirs);
        Arc::new(folder)
    }

    fn refresh(&self, path: &Path, old: &Arc<Folder>, changed: &HashSet<PathBuf>) -> Arc<Folder> {
        if changed.contains(path) {
            return self.walk(path);
        }
        if !changed.iter().any(|c| c.starts_with(path)) {
            return old.clone();
        }
        let (mut folder, names) = self.read(path);
        let dirs = names.iter().map(|name| {
            let child = path.join(name);
            match old.child(name) {
                Some(known) => self.refresh(&child, known, changed),
                None => self.walk(&child),
            }
        });
        folder.adopt(dirs.collect());
        Arc::new(folder)
    }
}

/// Counts everything below `root`, or returns nothing if it was stopped.
pub fn scan(root: &Path, counter: &Counter) -> Option<Arc<Folder>> {
    let tree = Walker::new(root, counter).walk(root);
    (!counter.stop.load(Ordering::Relaxed)).then_some(tree)
}

/// Counts again only what is at or above the changed paths.
pub fn refresh(root: &Path, old: &Arc<Folder>, changed: &HashSet<PathBuf>) -> Arc<Folder> {
    Walker::new(root, &Counter::default()).refresh(root, old, changed)
}

/// Mount points of other drives below `root`, relative to it. Btrfs subvolumes are the same drive.
fn foreign(mountinfo: &str, root: &Path) -> Vec<PathBuf> {
    let mounts: Vec<(PathBuf, &str)> = mountinfo
        .lines()
        .filter_map(|line| {
            let (left, right) = line.split_once(" - ")?;
            let at = left.split(' ').nth(4)?;
            let at = at.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\");
            Some((PathBuf::from(at), right.split(' ').nth(1)?))
        })
        .collect();
    let holders = mounts.iter().filter(|(at, _)| root.starts_with(at));
    let own = holders.max_by_key(|(at, _)| at.components().count()).map(|m| m.1);
    mounts
        .iter()
        .filter(|(at, source)| at != root && Some(*source) != own)
        .filter_map(|(at, _)| at.strip_prefix(root).ok().map(Path::to_path_buf))
        .collect()
}

/// The contents of a folder, where folders have the size of everything in them.
pub fn list(path: &Path, folder: &Folder) -> Result<Vec<Entry>, String> {
    let mut entries = entry::list(&Location::Dir(path.to_path_buf()))?;
    let sizes: HashMap<&OsStr, u64> = folder.dirs.iter().map(|d| (&*d.name, d.size)).collect();
    for entry in &mut entries {
        let counted = entry.path.file_name().and_then(|name| sizes.get(name)).filter(|_| entry.dir && !entry.link);
        entry.size = match counted {
            Some(size) => *size,
            None if entry.dir && !entry.link => 0,
            None => std::fs::symlink_metadata(&entry.path).map_or(0, |m| taken(&m)),
        };
    }
    Ok(entries)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Trash,
    Cache,
    Build,
    Large,
}

impl Why {
    pub const ALL: [Self; 4] = [Self::Trash, Self::Cache, Self::Build, Self::Large];

    pub fn title(self) -> &'static str {
        match self {
            Self::Trash => t!("Trash"),
            Self::Cache => t!("Caches"),
            Self::Build => t!("Build Files"),
            Self::Large => t!("Large Files"),
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Self::Trash => t!("Files you have already deleted"),
            Self::Cache => t!("Programs download or create them again"),
            Self::Build => t!("Projects create them again at the next build"),
            Self::Large => t!("Check that neither you nor your programs need them"),
        }
    }
}

/// Something that could be deleted to free space.
#[derive(Debug, Clone, PartialEq)]
pub struct Junk {
    pub why: Why,
    pub path: PathBuf,
    pub size: u64,
}

/// Where programs keep their things.
pub struct Homes {
    pub home: PathBuf,
    pub cache: PathBuf,
    pub trash: PathBuf,
}

pub fn trash_dir() -> PathBuf {
    places::xdg("XDG_DATA_HOME", ".local/share").join("Trash")
}

impl Homes {
    pub fn own() -> Self {
        Self { home: places::home(), cache: places::xdg("XDG_CACHE_HOME", ".cache"), trash: trash_dir() }
    }
}

fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(dir.as_os_str().as_bytes())
        .is_ok_and(|dir| unsafe { libc::access(dir.as_ptr(), libc::W_OK) } == 0)
}

fn hidden(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b".")
}

/// Whether `dir` is made by a build of the project in `parent`, or is a cache of some program.
fn made(at: &Path, parent: &Folder, dir: &Folder) -> Option<Why> {
    let has = |file: &str| at.join(file).is_file();
    let built = match dir.name.to_str() {
        Some("node_modules") => has("package.json"),
        Some("target") => has("Cargo.toml"),
        Some("Library") => ["Assets", "ProjectSettings"].iter().all(|d| parent.child(OsStr::new(d)).is_some()),
        _ => false,
    };
    if built { Some(Why::Build) } else { dir.tagged.then_some(Why::Cache) }
}

/// Looks through folders that are not hidden: what is in hidden ones belongs to programs.
fn look(at: &Path, folder: &Folder, builds: bool, skip: &HashSet<PathBuf>, found: &mut Vec<Junk>) {
    if !folder.large.is_empty() && writable(at) {
        let files = folder.large.iter().filter(|(name, _)| !hidden(name));
        found.extend(files.map(|(name, size)| Junk { why: Why::Large, path: at.join(name), size: *size }));
    }
    for dir in &folder.dirs {
        let path = at.join(&dir.name);
        if skip.contains(&path) {
            continue;
        }
        if let Some(why) = made(at, folder, dir).filter(|_| builds && !dir.mounts) {
            if dir.size >= WORTH {
                found.push(Junk { why, path, size: dir.size });
            }
        } else if !hidden(&dir.name) {
            look(&path, dir, builds, skip, found);
        }
    }
}

/// What could be cleaned in a counted folder, the largest first.
pub fn junk(root: &Path, tree: &Folder, homes: &Homes) -> Vec<Junk> {
    let mut found = Vec::new();
    let mut add = |why, path: PathBuf| {
        if let Some(folder) = tree.find(root, &path)
            && !folder.mounts
            && folder.size >= if why == Why::Trash { 1_000_000 } else { WORTH }
        {
            found.push(Junk { why, path, size: folder.size });
        }
    };
    add(Why::Trash, homes.trash.clone());
    let below = |dir: &Path| -> Vec<PathBuf> {
        tree.find(root, dir).map_or_else(Vec::new, |f| f.dirs.iter().map(|d| dir.join(&d.name)).collect())
    };
    for path in below(&homes.cache) {
        add(Why::Cache, path);
    }
    for known in [".gradle/caches", ".npm/_cacache", ".cargo/registry", ".bun/install/cache", ".nuget/packages"] {
        add(Why::Cache, homes.home.join(known));
    }
    for app in below(&homes.home.join(".config")) {
        for known in ["Cache", "Code Cache", "GPUCache", "CachedData"] {
            add(Why::Cache, app.join(known));
        }
    }
    for app in below(&homes.home.join(".var/app")) {
        add(Why::Cache, app.join("cache"));
    }
    let mut skip = HashSet::from([homes.cache.clone(), homes.trash.clone(), homes.home.clone()]);
    // Programs that are installed into the home folder without hiding there.
    skip.extend(["Android", "Unity", "go", "snap"].map(|name| homes.home.join(name)));
    if let Some(home) = tree.find(root, &homes.home) {
        look(&homes.home, home, true, &skip, &mut found);
        if root != homes.home {
            look(root, tree, false, &skip, &mut found);
        }
    } else {
        let inside = root.strip_prefix(&homes.home).is_ok_and(|rest| !rest.iter().any(hidden));
        if inside || !root.starts_with(&homes.home) {
            look(root, tree, inside, &skip, &mut found);
        }
    }
    found.sort_by_key(|j| std::cmp::Reverse(j.size));
    let mut large = 0;
    found.retain(|j| {
        large += usize::from(j.why == Why::Large);
        j.why != Why::Large || large <= MAX_LARGE
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fill(path: PathBuf, megabytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1; megabytes * 1_000_000]).unwrap();
    }

    fn count(root: &Path) -> Arc<Folder> {
        scan(root, &Counter::default()).unwrap()
    }

    #[test]
    fn counts_folders_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fill(root.join("a/b/film.mp4"), 2);
        fill(root.join("a/notes.txt"), 1);
        fs::hard_link(root.join("a/b/film.mp4"), root.join("a/b/again.mp4")).unwrap();
        std::os::unix::fs::symlink(root.join("a"), root.join("loop")).unwrap();
        let tree = count(root);
        let a = tree.find(root, &root.join("a")).unwrap();
        assert!((3_000_000..3_100_000).contains(&a.size), "{}", a.size);
        assert_eq!((a.files, tree.files), (2, 3));
        assert!(a.kinds[0] >= 2_000_000 && a.kinds[5] >= 1_000_000);
        assert!(tree.find(root, &root.join("loop")).is_none());
        let list = list(root, &tree).unwrap();
        assert_eq!(list.iter().find(|e| e.name == "a").unwrap().size, a.size);
        assert!(list.iter().find(|e| e.name == "loop").unwrap().size < 10_000);
        let stopped = Counter { stop: true.into(), ..Default::default() };
        assert!(scan(root, &stopped).is_none());
    }

    #[test]
    fn changes_are_counted_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fill(root.join("a/b/film.mp4"), 2);
        fill(root.join("c/d.txt"), 1);
        let old = count(root);
        fs::remove_dir_all(root.join("a/b")).unwrap();
        fill(root.join("c/new/e.txt"), 3);
        let changed = [root.join("a/b"), root.join("c/new")].into();
        let new = refresh(root, &old, &changed);
        assert!(new.find(root, &root.join("a/b")).is_none());
        let fresh = count(root);
        assert_eq!((new.size, new.files, new.kinds), (fresh.size, fresh.files, fresh.kinds));
    }

    #[test]
    fn other_drives_are_left_out() {
        let text = "\
22 1 259:2 / / rw shared:1 - ext4 /dev/nvme0n1p2 rw
23 22 0:5 / /proc rw - proc proc rw
24 22 259:1 / /boot rw - vfat /dev/nvme0n1p1 rw
25 22 8:1 / /run/media/me/My\\040Disk rw - ext4 /dev/sda1 rw
26 22 259:2 /@home /home rw - btrfs /dev/nvme0n1p2 rw";
        let names = |root: &str| -> Vec<String> {
            foreign(text, Path::new(root)).iter().map(|p| p.display().to_string()).collect()
        };
        assert_eq!(names("/"), ["proc", "boot", "run/media/me/My Disk"]);
        assert_eq!(names("/run/media"), ["me/My Disk"]);
        assert!(names("/run/media/me/My Disk").is_empty() && names("/home/me").is_empty());
    }

    #[test]
    fn finds_what_can_be_cleaned() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("me");
        let homes = Homes { home: home.clone(), cache: home.join(".cache"), trash: home.join(".local/share/Trash") };
        fill(homes.trash.join("files/old.iso"), 12);
        fill(homes.cache.join("browser/data"), 11);
        fill(homes.cache.join("tiny/data"), 1);
        fill(home.join("web/node_modules/x/index.js"), 13);
        fill(home.join("web/package.json"), 0);
        fill(home.join("game/Library/blob"), 14);
        fill(home.join("game/Assets/a"), 0);
        fill(home.join("game/ProjectSettings/a"), 0);
        // These only look like build files, or are parts of a program.
        fill(home.join("books/target/blob"), 15);
        fill(home.join(".app/node_modules/blob"), 16);
        fill(home.join(".app/package.json"), 0);
        fill(home.join("film.mkv"), 101);
        fill(home.join(".app/disk.img"), 101);
        fill(home.join("Unity/Editor/burst.tgz"), 101);
        fill(home.join("api/.venv/lib"), 17);
        fs::write(home.join("api/.venv/CACHEDIR.TAG"), "").unwrap();
        let find = |root: &Path| -> Vec<(Why, String)> {
            let found = junk(root, &count(root), &homes).into_iter();
            found.map(|j| (j.why, j.path.strip_prefix(&home).unwrap().display().to_string())).collect()
        };
        let all = [
            (Why::Large, "film.mkv"),
            (Why::Cache, "api/.venv"),
            (Why::Build, "game/Library"),
            (Why::Build, "web/node_modules"),
            (Why::Trash, ".local/share/Trash"),
            (Why::Cache, ".cache/browser"),
        ]
        .map(|(why, path)| (why, path.to_string()));
        assert_eq!(find(&home), all);
        assert_eq!(find(dir.path()), all);
        assert_eq!(find(&home.join("web")), [all[3].clone()]);
        assert!(find(&home.join(".app")).is_empty());
    }
}
