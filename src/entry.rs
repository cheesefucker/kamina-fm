use crate::config::Sort;
use crate::places;
use crate::t;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as Atomic};
use std::sync::{Arc, LazyLock};

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub key: String,
    pub path: PathBuf,
    pub dir: bool,
    pub link: bool,
    pub size: u64,
    pub mtime: i64,
    pub mime: &'static str,
    pub trash: Option<trash::TrashItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Location {
    Dir(PathBuf),
    Trash,
    /// Files that were opened lately.
    Recent,
    /// What takes up space in a folder.
    Usage(PathBuf),
}

impl Location {
    pub fn title(&self) -> String {
        match self {
            Self::Dir(path) => places::display_name(path),
            Self::Trash => t!("Trash").into(),
            Self::Recent => t!("Recent").into(),
            Self::Usage(path) => t!("Space in {}", places::display_name(path)),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Dir(path) => Some(path),
            Self::Trash | Self::Recent | Self::Usage(_) => None,
        }
    }

    /// The folder that is shown, be it as files or as used space.
    pub fn folder(&self) -> Option<&Path> {
        match self {
            Self::Dir(path) | Self::Usage(path) => Some(path),
            Self::Trash | Self::Recent => None,
        }
    }

    /// Another folder, shown in the same way.
    pub fn beside(&self, path: PathBuf) -> Self {
        match self {
            Self::Usage(_) => Self::Usage(path),
            _ => Self::Dir(path),
        }
    }
}

struct MimeDb {
    globs: HashMap<String, &'static str>,
    icons: HashMap<&'static str, String>,
}

static MIME: LazyLock<MimeDb> = LazyLock::new(|| {
    let mut globs: HashMap<String, (u32, &'static str)> = HashMap::new();
    let mut names: HashMap<String, &'static str> = HashMap::new();
    let mut icons = HashMap::new();
    for dir in places::data_dirs() {
        let text = std::fs::read_to_string(dir.join("mime/globs2")).unwrap_or_default();
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let mut parts = line.splitn(4, ':');
            let (Some(weight), Some(mime), Some(glob)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let pattern = glob.strip_prefix('*').unwrap_or(glob);
            if pattern.contains(['*', '[', '?']) || pattern.is_empty() {
                continue;
            }
            let weight = weight.parse().unwrap_or(50);
            let mime = *names
                .entry(mime.to_string())
                .or_insert_with(|| Box::leak(mime.to_string().into_boxed_str()));
            let old = globs.entry(pattern.to_lowercase()).or_insert((weight, mime));
            if old.0 < weight {
                *old = (weight, mime);
            }
        }
        let text = std::fs::read_to_string(dir.join("mime/generic-icons")).unwrap_or_default();
        for (mime, icon) in text.lines().filter_map(|l| l.split_once(':')) {
            if let Some(mime) = names.get(mime) {
                icons.entry(*mime).or_insert_with(|| icon.to_string());
            }
        }
    }
    MimeDb { globs: globs.into_iter().map(|(k, v)| (k, v.1)).collect(), icons }
});

pub fn mime_for(name: &str, executable: bool) -> &'static str {
    let lower = name.to_lowercase();
    if let Some(mime) = MIME.globs.get(&lower) {
        return mime;
    }
    for (at, _) in lower.match_indices('.') {
        if let Some(mime) = MIME.globs.get(&lower[at..]) {
            return mime;
        }
    }
    if executable { "application/x-executable" } else { "application/octet-stream" }
}

pub fn generic_icon(mime: &str) -> String {
    MIME.icons
        .get(mime)
        .cloned()
        .unwrap_or_else(|| format!("{}-x-generic", mime.split('/').next().unwrap_or("text")))
}

impl Entry {
    pub fn read(path: PathBuf) -> std::io::Result<Self> {
        let own = std::fs::symlink_metadata(&path)?;
        let link = own.is_symlink();
        let meta = if link { std::fs::metadata(&path).unwrap_or(own) } else { own };
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let dir = meta.is_dir();
        let executable = meta.is_file() && meta.permissions().mode() & 0o111 != 0;
        Ok(Self {
            key: name.to_lowercase(),
            mime: if dir { "inode/directory" } else { mime_for(&name, executable) },
            name,
            path,
            dir,
            link,
            size: if dir { 0 } else { meta.len() },
            mtime: meta.mtime(),
            trash: None,
        })
    }

    pub fn hidden(&self) -> bool {
        self.trash.is_none() && self.name.starts_with('.')
    }

    pub fn kind(&self) -> String {
        if self.dir {
            return t!("Folder").into();
        }
        let sub = self.mime.split('/').nth(1).unwrap_or_default();
        match category(self.mime) {
            Category::Image => t!("Image").into(),
            Category::Video => t!("Video").into(),
            Category::Audio => t!("Audio").into(),
            Category::Archive => t!("Archive").into(),
            Category::Document => t!("Document").into(),
            Category::Code => t!("Code").into(),
            Category::Font => t!("Font").into(),
            Category::Program => t!("Program").into(),
            Category::Text => t!("Text").into(),
            Category::Other if sub == "octet-stream" => t!("Unknown").into(),
            Category::Other => sub.trim_start_matches("x-").to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Image,
    Video,
    Audio,
    Archive,
    Document,
    Code,
    Font,
    Program,
    Text,
    Other,
}

pub fn category(mime: &str) -> Category {
    let (top, sub) = mime.split_once('/').unwrap_or((mime, ""));
    let has = |list: &[&str]| list.iter().any(|w| sub.contains(w));
    match top {
        "image" => Category::Image,
        "video" => Category::Video,
        "audio" => Category::Audio,
        "font" => Category::Font,
        _ if has(&["zip", "tar", "compress", "7z", "rar", "archive", "package", "xz", "zstd", "iso", "rpm", "-deb"])
            && !has(&["officedocument", "opendocument"]) =>
        {
            Category::Archive
        }
        _ if has(&["pdf", "document", "msword", "excel", "powerpoint", "epub", "spreadsheet", "presentation", "rtf"]) => {
            Category::Document
        }
        _ if has(&[
            "x-python", "rust", "x-c", "java", "json", "xml", "toml", "yaml", "script", "html", "css", "x-go", "ruby",
            "php", "x-lua", "perl", "sql", "x-makefile", "x-cmake", "kotlin", "swift", "x-patch", "x-qml", "x-dart",
        ]) =>
        {
            Category::Code
        }
        "application" if has(&["executable", "sharedlib", "desktop", "msdownload", "appimage"]) => {
            Category::Program
        }
        "text" => Category::Text,
        _ => Category::Other,
    }
}

pub fn list(location: &Location) -> Result<Vec<Entry>, String> {
    match location {
        Location::Dir(path) | Location::Usage(path) => {
            let read = std::fs::read_dir(path).map_err(|e| match e.kind() {
                std::io::ErrorKind::PermissionDenied => t!("You do not have permission to open this folder").into(),
                std::io::ErrorKind::NotFound => t!("This folder does not exist").into(),
                _ => e.to_string(),
            })?;
            Ok(read.flatten().filter_map(|e| Entry::read(e.path()).ok()).collect())
        }
        Location::Trash => {
            let items = trash::os_limited::list().map_err(|e| e.to_string())?;
            Ok(items.into_iter().filter_map(trash_entry).collect())
        }
        Location::Recent => {
            let own = crate::state::State::load(&crate::state::file()).recent;
            let files = crate::state::recent_files(&own).into_iter().filter_map(|(path, time)| {
                let entry = Entry::read(path).ok()?;
                // Sorting by time shows what was opened last.
                Some(Entry { mtime: time, ..entry })
            });
            Ok(files.collect())
        }
    }
}

fn trash_entry(item: trash::TrashItem) -> Option<Entry> {
    let info = PathBuf::from(&item.id);
    let file = info.parent()?.parent()?.join("files").join(info.file_stem()?);
    let mut entry = Entry::read(file).ok()?;
    entry.name = item.name.to_string_lossy().to_string();
    entry.key = entry.name.to_lowercase();
    if !entry.dir {
        entry.mime = mime_for(&entry.name, false);
    }
    entry.mtime = item.time_deleted;
    entry.trash = Some(item);
    Some(entry)
}

/// Compares names so that "file2" comes before "file10".
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        if !(digits.is_empty() && c == '0') {
                            digits.push(c);
                        }
                    }
                    digits
                };
                let (m, n) = (take(&mut x), take(&mut y));
                match m.len().cmp(&n.len()).then_with(|| m.cmp(&n)) {
                    Ordering::Equal => {}
                    other => return other,
                }
            }
            (Some(p), Some(q)) => {
                if p != q {
                    return p.cmp(&q);
                }
                x.next();
                y.next();
            }
        }
    }
}

pub fn sort(entries: &mut [Arc<Entry>], by: Sort, descending: bool, folders_first: bool) {
    entries.sort_by(|a, b| {
        let folders = if folders_first { b.dir.cmp(&a.dir) } else { Ordering::Equal };
        let order = match by {
            Sort::Name => natural(&a.key, &b.key),
            Sort::Size => a.size.cmp(&b.size),
            Sort::Type => a.kind().cmp(&b.kind()),
            Sort::Modified => a.mtime.cmp(&b.mtime),
        };
        let order = if descending { order.reverse() } else { order };
        folders.then(order).then_with(|| natural(&a.key, &b.key))
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Image,
    Video,
    Audio,
    Document,
    Text,
    Archive,
}

impl Kind {
    pub const ALL: [Self; 7] =
        [Self::Folder, Self::Image, Self::Video, Self::Audio, Self::Document, Self::Text, Self::Archive];

    pub fn title(self) -> &'static str {
        match self {
            Self::Folder => t!("Folders"),
            Self::Image => t!("Images"),
            Self::Video => t!("Videos"),
            Self::Audio => t!("Music"),
            Self::Document => t!("Documents"),
            Self::Text => t!("Text and code"),
            Self::Archive => t!("Archives"),
        }
    }
}

/// What a search looks for besides the name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    /// Looks into the files and not at their names.
    pub contents: bool,
    /// Looks into the folders below too.
    pub deep: bool,
    pub kind: Option<Kind>,
    /// The smallest and the largest size.
    pub size: Option<(u64, u64)>,
    /// Changed within so many days.
    pub days: Option<i64>,
}

impl Filter {
    pub fn narrows(&self) -> bool {
        self.kind.is_some() || self.size.is_some() || self.days.is_some()
    }

    pub fn fits(&self, entry: &Entry) -> bool {
        let kind = self.kind.is_none_or(|kind| match kind {
            Kind::Folder => entry.dir,
            _ if entry.dir => false,
            Kind::Image => category(entry.mime) == Category::Image,
            Kind::Video => category(entry.mime) == Category::Video,
            Kind::Audio => category(entry.mime) == Category::Audio,
            Kind::Document => category(entry.mime) == Category::Document,
            Kind::Text => matches!(category(entry.mime), Category::Text | Category::Code),
            Kind::Archive => category(entry.mime) == Category::Archive,
        });
        let size = self.size.is_none_or(|(min, max)| !entry.dir && (min..=max).contains(&entry.size));
        kind && size && self.days.is_none_or(|days| entry.mtime >= crate::state::now() - days * 86_400)
    }
}

/// Whether a text file has `query`, which is in lower case, somewhere inside.
fn contains(path: &Path, query: &str) -> bool {
    use std::io::Read;
    const MAX: u64 = 32 << 20;
    let mut data = Vec::new();
    let Ok(mut file) = std::fs::File::open(path) else { return false };
    if file.by_ref().take(8192).read_to_end(&mut data).is_err() || data.contains(&0) {
        return false;
    }
    if file.take(MAX).read_to_end(&mut data).is_err() {
        return false;
    }
    String::from_utf8_lossy(&data).to_lowercase().contains(query)
}

/// Looks through `root`, and the folders below it when the filter is deep, and reports matches in batches.
/// Names directly in `root` are left out, the file view filters those itself.
/// Stops as soon as `current` no longer equals `generation`.
pub fn search(
    root: &Path,
    query: &str,
    filter: &Filter,
    hidden: bool,
    generation: u64,
    current: &AtomicU64,
    mut found: impl FnMut(Vec<Entry>),
) {
    const LIMIT: usize = 2000;
    let query = query.to_lowercase();
    let mut queue = std::collections::VecDeque::from([root.to_path_buf()]);
    let mut total = 0;
    let mut batch = Vec::new();
    let mut last = std::time::Instant::now();
    while let Some(dir) = queue.pop_front() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for item in read.flatten() {
            if current.load(Atomic::Relaxed) != generation || total >= LIMIT {
                break;
            }
            let name = item.file_name().to_string_lossy().to_string();
            if !hidden && name.starts_with('.') {
                continue;
            }
            let kind = item.file_type().ok();
            if filter.deep && kind.is_some_and(|t| t.is_dir()) {
                queue.push_back(item.path());
            }
            let fits = if filter.contents {
                kind.is_some_and(|t| t.is_file())
            } else {
                dir != root && name.to_lowercase().contains(&query)
            };
            if fits
                && let Ok(entry) = Entry::read(item.path())
                && filter.fits(&entry)
                && (!filter.contents || contains(&entry.path, &query))
            {
                batch.push(entry);
                total += 1;
            }
            if !batch.is_empty() && last.elapsed().as_millis() > 80 {
                found(std::mem::take(&mut batch));
                last = std::time::Instant::now();
            }
        }
        if current.load(Atomic::Relaxed) != generation || total >= LIMIT {
            break;
        }
    }
    if current.load(Atomic::Relaxed) == generation {
        found(batch);
    }
}

pub fn human_size(bytes: u64) -> String {
    let units = [t!("bytes"), t!("kB"), t!("MB"), t!("GB"), t!("TB"), t!("PB")];
    if bytes < 1000 {
        return format!("{bytes} {}", if bytes == 1 { t!("byte") } else { units[0] });
    }
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 999.95 && unit < units.len() - 1 {
        size /= 1000.0;
        unit += 1;
    }
    format!("{size:.1} {}", units[unit])
}

pub fn human_time(seconds: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(time) = Local.timestamp_opt(seconds, 0).single() else {
        return String::new();
    };
    let today = Local::now().date_naive();
    match (today - time.date_naive()).num_days() {
        0 => t!("Today {}", time.format("%H:%M")),
        1 => t!("Yesterday {}", time.format("%H:%M")),
        _ => {
            use chrono::Datelike;
            let months = t!("Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec");
            let month = months.split(' ').nth(time.month0() as usize).unwrap_or_default();
            format!("{} {month} {}", time.day(), time.year())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut names = ["file10", "file2", "file02", "file", "a", "файл", "file1b"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["a", "file", "file1b", "file02", "file2", "file10", "файл"]);
    }

    #[test]
    fn sizes() {
        assert_eq!(human_size(1), "1 byte");
        assert_eq!(human_size(999), "999 bytes");
        assert_eq!(human_size(1500), "1.5 kB");
        assert_eq!(human_size(999_999), "1.0 MB");
    }

    #[test]
    fn mime_types() {
        assert_eq!(mime_for("photo.JPG", false), "image/jpeg");
        assert_eq!(category(mime_for("a.tar.gz", false)), Category::Archive);
        assert_eq!(category(mime_for("main.rs", false)), Category::Code);
        assert_eq!(category(mime_for("report.docx", false)), Category::Document);
        assert_eq!(mime_for("tool", true), "application/x-executable");
    }

    #[test]
    fn finds_in_subfolders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        for f in ["top-note", "a/Note1", "a/b/note2", ".git/note3"] {
            std::fs::write(dir.path().join(f), "").unwrap();
        }
        std::fs::write(dir.path().join("a/b/text"), "Some NÖTE\n").unwrap();
        std::fs::write(dir.path().join("plain"), "a nöte").unwrap();
        std::fs::write(dir.path().join("binary"), b"n\xc3\xb6te\0").unwrap();
        let find = |query: &str, filter: Filter| {
            let mut names = Vec::new();
            search(dir.path(), query, &filter, false, 1, &AtomicU64::new(1), |batch| {
                names.extend(batch.into_iter().map(|e| e.name));
            });
            names.sort();
            names
        };
        let deep = Filter { deep: true, ..Default::default() };
        assert_eq!(find("NOTE", deep.clone()), ["Note1", "note2"]);
        assert_eq!(find("Nöte", Filter { contents: true, ..deep.clone() }), ["plain", "text"]);
        assert_eq!(find("nöte", Filter { contents: true, ..Default::default() }), ["plain"]);
        assert_eq!(find("", Filter { kind: Some(Kind::Folder), ..deep.clone() }), ["b"]);
        assert_eq!(find("", Filter { size: Some((5, 100)), ..deep.clone() }), ["text"]);
        assert_eq!(find("", Filter { days: Some(1), ..deep }).len(), 4);
    }
}
