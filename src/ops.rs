use crate::archive::{self, Format};
use crate::i18n::{Noun, count};
use crate::places;
use crate::t;
use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

#[derive(Debug, Clone)]
pub enum Job {
    Copy { items: Vec<PathBuf>, dest: PathBuf },
    Move { items: Vec<PathBuf>, dest: PathBuf },
    Trash(Vec<PathBuf>),
    Delete(Vec<PathBuf>),
    /// Deletes what is not needed, and empties the trash of the user if that is wanted.
    Clean { paths: Vec<PathBuf>, trash: bool },
    Restore(Vec<trash::TrashItem>),
    Purge(Vec<trash::TrashItem>),
    Extract { archives: Vec<PathBuf>, dest: PathBuf },
    Compress { items: Vec<PathBuf>, target: PathBuf, format: Format },
    Rename(Vec<(PathBuf, PathBuf)>),
    Link { items: Vec<PathBuf>, dest: PathBuf },
    Write { target: PathBuf, data: Arc<Vec<u8>> },
    Undo(Undo),
}

/// A change that can be taken back. Taking it back gives the change that does it again.
#[derive(Debug, Clone, PartialEq)]
pub enum Undo {
    Moved(Vec<(PathBuf, PathBuf)>),
    Renamed(Vec<(PathBuf, PathBuf)>),
    Trashed(Vec<PathBuf>),
    Created(Vec<PathBuf>),
    /// The permissions a file had before.
    Mode(PathBuf, u32),
}

/// Lets the interface stop or hold a running job.
#[derive(Debug, Default)]
pub struct Control {
    pub cancel: AtomicBool,
    pub pause: AtomicBool,
}

impl Control {
    fn stopped(&self) -> bool {
        while self.pause.load(Ordering::Relaxed) && !self.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        self.cancel.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Replace,
    KeepBoth,
    Skip,
    Cancel,
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub answer: Answer,
    pub all: bool,
}

#[derive(Debug, Clone)]
pub enum Event {
    Progress { id: u64, done: u64, total: u64, name: String },
    Conflict { name: String, dir: bool, more: bool, reply: mpsc::Sender<Reply> },
    Password { name: String, wrong: bool, reply: mpsc::Sender<Option<String>> },
    Done { id: u64, message: String, undo: Option<Undo>, errors: Vec<String>, select: Vec<PathBuf> },
}

struct Run<'a> {
    id: u64,
    control: Arc<Control>,
    send: &'a dyn Fn(Event),
    done: u64,
    total: u64,
    last: Instant,
    errors: Vec<String>,
}

const CANCELLED: &str = "Cancelled";

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, CANCELLED)
}

fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// The message with the number of items in it, or nothing when nothing was done.
fn summary(number: usize, message: impl Fn(String) -> String) -> String {
    if number == 0 { String::new() } else { message(count(number, Noun::Item)) }
}

/// A free name next to `path`: "a (copy).txt" or "a (2).txt".
pub fn free_name(path: &Path, copy: bool) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let split = if real_dir(path) { name.len() } else { stem_len(&name) };
    let (stem, ext) = name.split_at(split);
    let mut n = 1;
    loop {
        let candidate = match (copy, n) {
            (true, 1) => format!("{stem} ({}){ext}", t!("copy")),
            (true, n) => format!("{stem} ({} {n}){ext}", t!("copy")),
            (false, n) => format!("{stem} ({}){ext}", n + 1),
        };
        let candidate = path.with_file_name(candidate);
        if !exists(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Length of the name without its extension; "x.tar.gz" counts as one extension.
pub fn stem_len(name: &str) -> usize {
    match name.rfind('.') {
        Some(at) if at > 0 => match name[..at].rfind(".tar") {
            Some(tar) if tar > 0 && tar + 4 == at => tar,
            _ => at,
        },
        _ => name.len(),
    }
}

fn measure(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if !meta.is_dir() {
        return meta.len();
    }
    fs::read_dir(path).map_or(0, |r| r.flatten().map(|e| measure(&e.path())).sum())
}

/// What copying will really take up: sparse files are smaller than they look.
fn footprint(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if !meta.is_dir() {
        return meta.len().min(meta.blocks() * 512);
    }
    fs::read_dir(path).map_or(0, |r| r.flatten().map(|e| footprint(&e.path())).sum())
}

/// Renames files that may take each other's names, like a to b and b to a.
/// Returns what was renamed; a file that failed keeps its old name.
fn rename_all(pairs: &[(PathBuf, PathBuf)], mut fail: impl FnMut(&Path, io::Error)) -> Vec<(PathBuf, PathBuf)> {
    let mut done = Vec::new();
    // Where each file is now, its old name and its new name.
    let mut rest: Vec<_> = pairs.iter().map(|(from, to)| (from.clone(), from.clone(), to.clone())).collect();
    rest.retain(|(_, from, to)| from != to);
    while !rest.is_empty() {
        let before = rest.len();
        let mut failed = Vec::new();
        rest.retain(|(now, from, to)| {
            if exists(to) {
                return true;
            }
            match fs::rename(now, to) {
                Ok(()) => done.push((from.clone(), to.clone())),
                Err(e) => failed.push((now.clone(), from.clone(), e)),
            }
            false
        });
        for (now, from, error) in failed {
            if now != from && !exists(&from) {
                let _ = fs::rename(&now, &from);
            }
            fail(&from, error);
        }
        if rest.len() < before {
            continue;
        }
        // Everything left waits for a name. Stepping aside frees one, unless it belongs to another file.
        let free = rest.iter().position(|(now, from, to)| {
            let same = |a: &Path, b: &Path| {
                let id = |p: &Path| fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()));
                id(a) == id(b)
            };
            now == from && (same(now, to) || rest.iter().any(|(other, _, _)| other == to))
        });
        let aside = free.map(|at| {
            let temp = rest[at].0.with_file_name(format!(".kamina-{}-r{at}.part", std::process::id()));
            (at, temp)
        });
        match aside {
            Some((at, temp)) if !exists(&temp) && fs::rename(&rest[at].0, &temp).is_ok() => rest[at].0 = temp,
            _ => {
                for (now, from, _) in rest.drain(..) {
                    if now != from && !exists(&from) {
                        let _ = fs::rename(&now, &from);
                    }
                    fail(&from, io::Error::from(io::ErrorKind::AlreadyExists));
                }
            }
        }
    }
    done
}

fn swapped(pairs: Vec<(PathBuf, PathBuf)>) -> Vec<(PathBuf, PathBuf)> {
    pairs.into_iter().map(|(from, to)| (to, from)).collect()
}

/// Total size and number of files below `path`, for the properties dialog.
pub fn folder_size(path: &Path) -> (u64, u64) {
    let Ok(meta) = fs::symlink_metadata(path) else { return (0, 0) };
    if !meta.is_dir() {
        return (meta.len(), 1);
    }
    fs::read_dir(path).map_or((0, 0), |r| {
        r.flatten().map(|e| folder_size(&e.path())).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    })
}

impl Run<'_> {
    fn check(&self) -> io::Result<()> {
        if self.control.stopped() { Err(cancelled()) } else { Ok(()) }
    }

    fn step(&mut self, bytes: u64, path: &Path) {
        self.done += bytes;
        if self.last.elapsed().as_millis() > 60 {
            self.last = Instant::now();
            (self.send)(Event::Progress {
                id: self.id,
                done: self.done,
                total: self.total,
                name: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
            });
        }
    }

    fn fail(&mut self, path: &Path, error: io::Error) {
        if error.to_string() != CANCELLED {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.errors.push(format!("{name}: {error}"));
        }
    }

    /// Writes to a temporary name first, so a failed copy never damages the target.
    fn copy_file(&mut self, from: &Path, to: &Path, meta: &fs::Metadata) -> io::Result<()> {
        let dir = to.parent().unwrap_or(Path::new("/"));
        let temp = dir.join(format!(".kamina-{}-{}.part", std::process::id(), self.done));
        let result = (|| {
            if meta.is_symlink() {
                std::os::unix::fs::symlink(fs::read_link(from)?, &temp)?;
                self.step(meta.len(), from);
            } else if meta.is_file() {
                let mut source = fs::File::open(from)?;
                let mut target = fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
                loop {
                    self.check()?;
                    let mut part = io::Read::take(&mut source, 16 << 20);
                    let copied = io::copy(&mut part, &mut target)?;
                    if copied == 0 {
                        break;
                    }
                    self.step(copied, from);
                }
                target.set_permissions(fs::Permissions::from_mode(meta.mode() & 0o7777))?;
                let times = fs::FileTimes::new()
                    .set_modified(meta.modified()?)
                    .set_accessed(meta.accessed()?);
                let _ = target.set_times(times);
            } else {
                return Err(io::Error::other(t!("special files cannot be copied")));
            }
            fs::rename(&temp, to)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    /// Copies or moves one item. Folders merge into existing folders.
    /// Returns true when everything below it was transferred.
    fn transfer(&mut self, from: &Path, to: &Path, moving: bool, replace: bool) -> io::Result<bool> {
        self.check()?;
        let meta = fs::symlink_metadata(from)?;
        let target = fs::symlink_metadata(to).ok();
        if let Some(target) = &target {
            if target.dev() == meta.dev() && target.ino() == meta.ino() {
                return Err(io::Error::other(t!("the source and the target are the same file")));
            }
            if !replace {
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            if target.is_dir() != meta.is_dir() {
                return Err(io::Error::other(t!("a file and a folder cannot replace each other")));
            }
        }
        if moving && (target.is_none() || !meta.is_dir()) {
            match fs::rename(from, to) {
                Ok(()) => {
                    self.step(0, from);
                    return Ok(true);
                }
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
                Err(e) => return Err(e),
            }
        }
        if !meta.is_dir() {
            self.copy_file(from, to, &meta)?;
            if moving {
                fs::remove_file(from)?;
            }
            return Ok(true);
        }
        if target.is_none() {
            fs::create_dir(to)?;
        }
        let mut complete = true;
        for child in fs::read_dir(from)? {
            let child = child?;
            match self.transfer(&child.path(), &to.join(child.file_name()), moving, replace) {
                Ok(all) => complete &= all,
                Err(e) if e.to_string() == CANCELLED => return Err(e),
                Err(e) => {
                    self.fail(&child.path(), e);
                    complete = false;
                }
            }
        }
        if target.is_none() {
            let mode = fs::Permissions::from_mode(meta.mode() & 0o7777);
            let _ = fs::set_permissions(to, mode);
        }
        if moving && complete {
            fs::remove_dir(from)?;
        }
        Ok(complete)
    }

    fn ask(&self, path: &Path, dir: bool, more: bool) -> Reply {
        let (reply, answer) = mpsc::channel();
        (self.send)(Event::Conflict {
            name: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
            dir,
            more,
            reply,
        });
        answer.recv().unwrap_or(Reply { answer: Answer::Cancel, all: true })
    }

    fn into_folder(&mut self, items: &[PathBuf], dest: &Path, moving: bool) -> (Vec<(PathBuf, PathBuf)>, Vec<PathBuf>) {
        let mut pairs = Vec::new();
        let mut fresh = Vec::new();
        let mut remembered: Option<Answer> = None;
        let real_dest = match fs::canonicalize(dest) {
            Ok(path) => path,
            Err(e) => {
                self.fail(dest, e);
                return (pairs, fresh);
            }
        };
        let device = fs::metadata(&real_dest).map(|m| m.dev()).ok();
        let same_device = |p: &PathBuf| fs::symlink_metadata(p).map(|m| m.dev()).ok() == device;
        if !moving {
            self.total = items.iter().map(|p| measure(p)).sum();
        } else if !items.iter().all(same_device) {
            self.total = items.iter().filter(|p| !same_device(p)).map(|p| measure(p)).sum();
        }
        // Some file systems copy within a drive without using more space.
        let shared = places::shares_blocks(&real_dest);
        let needed: u64 =
            items.iter().filter(|p| !same_device(p) || !(moving || shared)).map(|p| footprint(p)).sum();
        if let Some(space) = places::space(&real_dest)
            && needed > space.free
        {
            self.errors.push(t!(
                "Not enough free space: {} needed, {} available",
                crate::entry::human_size(needed),
                crate::entry::human_size(space.free)
            ));
            return (pairs, fresh);
        }
        for (index, item) in items.iter().enumerate() {
            if self.control.stopped() {
                break;
            }
            let Some(name) = item.file_name() else { continue };
            if real_dir(item)
                && fs::canonicalize(item).is_ok_and(|real| real_dest.starts_with(real))
            {
                self.fail(item, io::Error::other(t!("a folder cannot be placed into itself")));
                continue;
            }
            let mut to = dest.join(name);
            let mut replace = false;
            let same = item.parent().and_then(|p| fs::canonicalize(p).ok()).as_ref() == Some(&real_dest);
            if same {
                if moving {
                    continue;
                }
                to = free_name(&to, true);
            } else if exists(&to) {
                let answer = match remembered {
                    Some(answer) => answer,
                    None => {
                        let dir = real_dir(item) && real_dir(&to);
                        let reply = self.ask(&to, dir, index + 1 < items.len());
                        if reply.all {
                            remembered = Some(reply.answer);
                        }
                        reply.answer
                    }
                };
                match answer {
                    Answer::Replace => replace = true,
                    Answer::KeepBoth => to = free_name(&to, false),
                    Answer::Skip => continue,
                    Answer::Cancel => break,
                }
            }
            let existed = exists(&to);
            match self.transfer(item, &to, moving, replace) {
                Ok(_) => {
                    if !existed {
                        fresh.push(to.clone());
                    }
                    pairs.push((item.clone(), to));
                }
                Err(e) => {
                    let stop = e.to_string() == CANCELLED;
                    if !existed && exists(&to) {
                        fresh.push(to.clone());
                    }
                    self.fail(item, e);
                    if stop {
                        break;
                    }
                }
            }
        }
        (pairs, fresh)
    }

    fn stopped(&self) -> bool {
        self.control.stopped()
    }

    fn tick(&mut self, bytes: u64, path: &Path) -> io::Result<()> {
        // Not `cancelled()`: readers silently retry after an interruption.
        if self.stopped() {
            return Err(io::Error::other(CANCELLED));
        }
        self.step(bytes, path);
        Ok(())
    }

    fn scratch(&self, dir: &Path) -> PathBuf {
        dir.join(format!(".kamina-{}-x{}.part", std::process::id(), self.id))
    }

    /// Unpacks into a hidden folder first. One item is then moved out as it is,
    /// several get a folder named after the archive. Nothing is ever overwritten.
    fn extract(&mut self, archive: &Path, dest: &Path) -> io::Result<Option<PathBuf>> {
        let temp = self.scratch(dest);
        let before = self.done;
        let mut password: Option<String> = None;
        loop {
            self.done = before;
            fs::create_dir(&temp)?;
            let unpacked = archive::extract(
                archive,
                &temp,
                password.as_deref(),
                &RefCell::new(&mut |bytes| self.tick(bytes, archive)),
            );
            let result = match unpacked {
                Ok(()) if !self.stopped() => settle(archive, &temp, dest).map_err(archive::Error::Io),
                Ok(()) => Err(archive::Error::Io(cancelled())),
                Err(e) => Err(e),
            };
            let _ = fs::remove_dir_all(&temp);
            match result {
                Ok(path) => return Ok(Some(path)),
                Err(_) if self.stopped() => return Ok(None),
                Err(archive::Error::Io(e)) => return Err(e),
                Err(archive::Error::Password(wrong)) => {
                    let (reply, answer) = mpsc::channel();
                    let name = archive.file_name().unwrap_or_default().to_string_lossy().to_string();
                    (self.send)(Event::Password { name, wrong, reply });
                    password = answer.recv().unwrap_or(None);
                    if password.is_none() {
                        return Ok(None);
                    }
                }
            }
        }
    }

    fn compress(&mut self, items: &[PathBuf], target: &Path, format: Format) -> io::Result<Option<PathBuf>> {
        let temp = self.scratch(target.parent().unwrap_or(Path::new("/")));
        self.total = items.iter().map(|p| measure(p)).sum();
        let packed =
            archive::compress(items, &temp, format, &RefCell::new(&mut |bytes| self.tick(bytes, target)));
        let result = match packed {
            _ if self.stopped() => Ok(None),
            Ok(()) => {
                let target = if exists(target) { free_name(target, false) } else { target.to_path_buf() };
                fs::rename(&temp, &target).map(|()| Some(target))
            }
            Err(archive::Error::Io(e)) => Err(e),
            Err(archive::Error::Password(_)) => Ok(None),
        };
        if !matches!(result, Ok(Some(_))) {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    fn each(&mut self, paths: &[PathBuf], mut act: impl FnMut(&Path) -> Result<(), String>) -> Vec<PathBuf> {
        let mut ok = Vec::new();
        self.total = paths.len() as u64;
        for path in paths {
            if self.check().is_err() {
                break;
            }
            match act(path) {
                Ok(()) => ok.push(path.clone()),
                Err(e) => self.fail(path, io::Error::other(e)),
            }
            self.step(1, path);
        }
        ok
    }
}

fn settle(archive: &Path, temp: &Path, dest: &Path) -> io::Result<PathBuf> {
    let items: Vec<_> = fs::read_dir(temp)?.collect::<Result<_, _>>()?;
    let (from, name) = match items.as_slice() {
        [] => return Err(io::Error::other(t!("the archive is empty"))),
        [one] => (one.path(), one.file_name()),
        _ => {
            let name = archive.file_name().unwrap_or_default().to_string_lossy().to_string();
            (temp.to_path_buf(), archive::stem(&name).into())
        }
    };
    let mut target = dest.join(name);
    if exists(&target) {
        target = free_name(&target, false);
    }
    fs::rename(from, &target)?;
    Ok(target)
}

pub fn run(id: u64, job: Job, control: Arc<Control>, send: &dyn Fn(Event)) {
    let mut run =
        Run { id, control, send, done: 0, total: 0, last: Instant::now(), errors: Vec::new() };
    let mut select = Vec::new();
    let (message, undo) = match job {
        Job::Copy { items, dest } => {
            let (pairs, fresh) = run.into_folder(&items, &dest, false);
            select = pairs.iter().map(|p| p.1.clone()).collect();
            let undo = (!fresh.is_empty()).then_some(Undo::Created(fresh));
            (summary(pairs.len(), |n| t!("Copied {}", n)), undo)
        }
        Job::Move { items, dest } => {
            let (pairs, fresh) = run.into_folder(&items, &dest, true);
            select = pairs.iter().map(|p| p.1.clone()).collect();
            let back: Vec<_> = pairs.iter().filter(|p| fresh.contains(&p.1)).cloned().collect();
            let undo = (!back.is_empty()).then_some(Undo::Moved(back));
            (summary(pairs.len(), |n| t!("Moved {}", n)), undo)
        }
        Job::Trash(paths) => {
            let ok = run.each(&paths, |p| trash::delete(p).map_err(|e| trash_error(&e)));
            let message = summary(ok.len(), |n| t!("Moved to trash: {}", n));
            (message, (!ok.is_empty()).then_some(Undo::Trashed(ok)))
        }
        Job::Delete(paths) => {
            let ok = run.each(&paths, |p| remove(p).map_err(|e| e.to_string()));
            (summary(ok.len(), |n| t!("Deleted {}", n)), None)
        }
        Job::Clean { paths, trash } => {
            let mut freed = 0;
            if trash {
                let own = crate::usage::trash_dir();
                let size = footprint(&own);
                let emptied = trash::os_limited::list().and_then(|mut items| {
                    items.retain(|i| Path::new(&i.id).starts_with(&own));
                    trash::os_limited::purge_all(items)
                });
                if let Err(e) = emptied {
                    run.errors.push(trash_error(&e));
                }
                freed += size.saturating_sub(footprint(&own));
            }
            run.each(&paths, |path| {
                let size = footprint(path);
                let result = match remove(path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
                    _ => Ok(()),
                };
                freed += size.saturating_sub(footprint(path));
                result
            });
            let message = if freed > 0 { t!("Freed {}", crate::entry::human_size(freed)) } else { String::new() };
            (message, None)
        }
        Job::Restore(items) => {
            let number = items.len();
            let message = match trash::os_limited::restore_all(items) {
                Ok(()) => t!("Restored {}", count(number, Noun::Item)),
                Err(e) => {
                    run.errors.push(trash_error(&e));
                    String::new()
                }
            };
            (message, None)
        }
        Job::Purge(items) => {
            let number = items.len();
            if let Err(e) = trash::os_limited::purge_all(items) {
                run.errors.push(trash_error(&e));
            }
            (t!("Deleted {}", count(number, Noun::Item)), None)
        }
        Job::Extract { archives, dest } => {
            run.total = archives.iter().map(|a| archive::work(a)).sum();
            if let Err(e) = fs::create_dir_all(&dest) {
                run.fail(&dest, e);
            } else {
                for archive in &archives {
                    if run.stopped() {
                        break;
                    }
                    match run.extract(archive, &dest) {
                        Ok(made) => select.extend(made),
                        Err(e) => run.fail(archive, e),
                    }
                }
            }
            let message =
                if select.is_empty() { String::new() } else { t!("Extracted {}", count(select.len(), Noun::Archive)) };
            (message, (!select.is_empty()).then(|| Undo::Created(select.clone())))
        }
        Job::Compress { items, target, format } => match run.compress(&items, &target, format) {
            Ok(Some(made)) => {
                let name = made.file_name().unwrap_or_default().to_string_lossy().to_string();
                select.push(made.clone());
                (t!("Created {}", name), Some(Undo::Created(vec![made])))
            }
            Ok(None) => (String::new(), None),
            Err(e) => {
                run.fail(&target, e);
                (String::new(), None)
            }
        },
        Job::Rename(pairs) => {
            let done = rename_all(&pairs, |path, e| run.fail(path, e));
            select = done.iter().map(|p| p.1.clone()).collect();
            (summary(done.len(), |n| t!("Renamed {}", n)), (!done.is_empty()).then_some(Undo::Renamed(done)))
        }
        Job::Link { items, dest } => {
            for item in &items {
                let name = item.file_name().unwrap_or_default().to_string_lossy().to_string();
                let mut target = dest.join(if item.parent() == Some(&dest) { t!("Link to {}", name) } else { name });
                if exists(&target) {
                    target = free_name(&target, false);
                }
                match std::os::unix::fs::symlink(item, &target) {
                    Ok(()) => select.push(target),
                    Err(e) => run.fail(item, e),
                }
            }
            let message = summary(select.len(), |n| t!("Linked {}", n));
            (message, (!select.is_empty()).then(|| Undo::Created(select.clone())))
        }
        Job::Write { target, data } => {
            let target = if exists(&target) { free_name(&target, false) } else { target };
            let written = fs::File::create_new(&target).and_then(|mut f| io::Write::write_all(&mut f, &data));
            match written {
                Ok(()) => {
                    let name = target.file_name().unwrap_or_default().to_string_lossy().to_string();
                    select.push(target.clone());
                    (t!("Created {}", name), Some(Undo::Created(vec![target])))
                }
                Err(e) => {
                    run.fail(&target, e);
                    (String::new(), None)
                }
            }
        }
        Job::Undo(undo) => {
            let again = match undo {
                Undo::Moved(pairs) => {
                    let mut back = Vec::new();
                    for (from, to) in pairs.into_iter().rev() {
                        match run.transfer(&to, &from, true, false) {
                            Ok(_) => {
                                select.push(from.clone());
                                back.push((to, from));
                            }
                            Err(e) => run.fail(&to, e),
                        }
                    }
                    (!back.is_empty()).then_some(Undo::Moved(back))
                }
                Undo::Renamed(pairs) => {
                    let done = rename_all(&swapped(pairs), |path, e| run.fail(path, e));
                    select = done.iter().map(|p| p.1.clone()).collect();
                    (!done.is_empty()).then_some(Undo::Renamed(done))
                }
                Undo::Created(paths) => {
                    let ok = run.each(&paths, |p| trash::delete(p).map_err(|e| trash_error(&e)));
                    (!ok.is_empty()).then_some(Undo::Trashed(ok))
                }
                Undo::Trashed(paths) => {
                    let restored =
                        latest_trashed(&paths).and_then(|items| trash::os_limited::restore_all(items));
                    match restored {
                        Ok(()) => {
                            select.clone_from(&paths);
                            Some(Undo::Created(paths))
                        }
                        Err(e) => {
                            run.errors.push(trash_error(&e));
                            None
                        }
                    }
                }
                Undo::Mode(path, mode) => match set_mode(&path, mode) {
                    Ok(old) => Some(Undo::Mode(path, old)),
                    Err(e) => {
                        run.fail(&path, e);
                        None
                    }
                },
            };
            (String::new(), again)
        }
    };
    send(Event::Done { id, message, undo, errors: run.errors, select });
}

/// Changes the permissions and returns the old ones.
pub fn set_mode(path: &Path, mode: u32) -> io::Result<u32> {
    let old = fs::metadata(path)?.mode() & 0o7777;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(old)
}

fn remove(path: &Path) -> io::Result<()> {
    if real_dir(path) { fs::remove_dir_all(path) } else { fs::remove_file(path) }
}

fn trash_error(error: &trash::Error) -> String {
    match error {
        trash::Error::RestoreCollision { path, .. } => {
            t!("{} already exists", path.display())
        }
        trash::Error::Unknown { description } => description.clone(),
        trash::Error::CouldNotAccess { target } => t!("no access to {}", target),
        other => other.to_string(),
    }
}

fn latest_trashed(paths: &[PathBuf]) -> Result<Vec<trash::TrashItem>, trash::Error> {
    let wanted: HashSet<&PathBuf> = paths.iter().collect();
    let mut items = trash::os_limited::list()?;
    items.sort_by_key(|i| std::cmp::Reverse(i.time_deleted));
    let mut seen = HashSet::new();
    items.retain(|i| {
        let path = i.original_path();
        wanted.contains(&path) && seen.insert(path)
    });
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Out {
        undo: Option<Undo>,
        errors: Vec<String>,
        conflicts: usize,
    }

    fn go(job: Job, answer: Answer) -> Out {
        let out = RefCell::new(Out { undo: None, errors: vec![], conflicts: 0 });
        run(1, job, Arc::default(), &|event| match event {
            Event::Password { reply, .. } => drop(reply),
            Event::Conflict { reply, .. } => {
                out.borrow_mut().conflicts += 1;
                reply.send(Reply { answer, all: false }).unwrap();
            }
            Event::Done { undo, errors, .. } => {
                out.borrow_mut().undo = undo;
                out.borrow_mut().errors = errors;
            }
            Event::Progress { .. } => {}
        });
        out.into_inner()
    }

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        fs::create_dir_all(a.join("sub/deep")).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("one.txt"), "one").unwrap();
        fs::write(a.join("sub/deep/two.txt"), "two").unwrap();
        (dir, a, b)
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn copies_tree_with_links_and_mode() {
        let (_dir, a, b) = setup();
        std::os::unix::fs::symlink("missing", a.join("sub/link")).unwrap();
        fs::set_permissions(a.join("one.txt"), fs::Permissions::from_mode(0o750)).unwrap();
        let out = go(Job::Copy { items: vec![a.join("sub"), a.join("one.txt")], dest: b.clone() }, Answer::Cancel);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(read(b.join("sub/deep/two.txt")), "two");
        assert_eq!(fs::read_link(b.join("sub/link")).unwrap(), Path::new("missing"));
        assert_eq!(fs::metadata(b.join("one.txt")).unwrap().mode() & 0o777, 0o750);
        assert!(a.join("one.txt").exists());
    }

    #[test]
    fn conflicts_replace_skip_and_keep_both() {
        for answer in [Answer::Replace, Answer::Skip, Answer::KeepBoth] {
            let (_dir, a, b) = setup();
            fs::write(b.join("one.txt"), "old").unwrap();
            let out = go(Job::Copy { items: vec![a.join("one.txt")], dest: b.clone() }, answer);
            assert_eq!(out.conflicts, 1);
            let expected = if answer == Answer::Replace { "one" } else { "old" };
            assert_eq!(read(b.join("one.txt")), expected);
            assert_eq!(b.join("one (2).txt").exists(), answer == Answer::KeepBoth);
            assert_eq!(fs::read_dir(&b).unwrap().count(), 1 + (answer == Answer::KeepBoth) as usize);
        }
    }

    #[test]
    fn same_folder_is_safe() {
        let (_dir, a, _) = setup();
        let out = go(Job::Copy { items: vec![a.join("one.txt")], dest: a.clone() }, Answer::Replace);
        assert_eq!(out.conflicts, 0);
        assert_eq!(read(a.join("one (copy).txt")), "one");
        go(Job::Move { items: vec![a.join("one.txt")], dest: a.clone() }, Answer::Replace);
        assert_eq!(read(a.join("one.txt")), "one");
        let out = go(Job::Copy { items: vec![a.join("sub")], dest: a.join("sub/deep") }, Answer::Replace);
        assert_eq!(out.errors.len(), 1);
        let out = go(Job::Move { items: vec![a.join("sub")], dest: a.join("sub") }, Answer::Replace);
        assert_eq!(out.errors.len(), 1);
        assert_eq!(read(a.join("sub/deep/two.txt")), "two");
    }

    #[test]
    fn linked_folder_cannot_destroy_source() {
        let (dir, a, _) = setup();
        let link = dir.path().join("alias");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let out = go(Job::Move { items: vec![link.join("one.txt")], dest: a.clone() }, Answer::Replace);
        assert!(out.errors.is_empty());
        assert_eq!(read(a.join("one.txt")), "one");
    }

    #[test]
    fn move_merges_and_undo_restores() {
        let (_dir, a, b) = setup();
        fs::create_dir(b.join("sub")).unwrap();
        fs::write(b.join("sub/keep.txt"), "keep").unwrap();
        let out = go(Job::Move { items: vec![a.join("sub"), a.join("one.txt")], dest: b.clone() }, Answer::Replace);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert!(!a.join("sub").exists());
        assert_eq!(read(b.join("sub/keep.txt")), "keep");
        assert_eq!(read(b.join("sub/deep/two.txt")), "two");
        let undo = out.undo.unwrap();
        assert_eq!(undo, Undo::Moved(vec![(a.join("one.txt"), b.join("one.txt"))]));
        go(Job::Undo(undo), Answer::Cancel);
        assert_eq!(read(a.join("one.txt")), "one");
        assert!(!b.join("one.txt").exists());
    }

    #[test]
    fn undo_never_overwrites() {
        let (_dir, a, b) = setup();
        let out = go(Job::Move { items: vec![a.join("one.txt")], dest: b.clone() }, Answer::Cancel);
        fs::write(a.join("one.txt"), "new").unwrap();
        let undone = go(Job::Undo(out.undo.unwrap()), Answer::Cancel);
        assert_eq!(undone.errors.len(), 1);
        assert_eq!(read(a.join("one.txt")), "new");
        assert_eq!(read(b.join("one.txt")), "one");
    }

    #[test]
    fn delete_does_not_follow_links() {
        let (dir, a, _) = setup();
        let link = dir.path().join("alias");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        go(Job::Delete(vec![link.clone()]), Answer::Cancel);
        assert!(!exists(&link));
        assert_eq!(read(a.join("one.txt")), "one");
    }

    #[test]
    fn stems() {
        assert_eq!(stem_len("a.txt"), 1);
        assert_eq!(stem_len("a.tar.gz"), 1);
        assert_eq!(stem_len(".bashrc"), 7);
        assert_eq!(stem_len("folder"), 6);
    }

    #[test]
    fn archives_pack_and_unpack() {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        fs::write(at("one"), "1").unwrap();
        fs::write(at("two"), "2").unwrap();
        let pack = |items: &[&str], target: &str| {
            let items = items.iter().map(|n| at(n)).collect();
            go(Job::Compress { items, target: at(target), format: Format::Zip }, Answer::Skip)
        };
        assert_eq!(pack(&["one"], "single.zip").undo, Some(Undo::Created(vec![at("single.zip")])));
        pack(&["one", "two"], "pair.zip");
        fs::write(at("bad.zip"), "nonsense").unwrap();
        let archives = vec![at("single.zip"), at("pair.zip"), at("bad.zip")];
        let out = go(Job::Extract { archives, dest: at("") }, Answer::Skip);
        assert_eq!(out.undo, Some(Undo::Created(vec![at("one (2)"), at("pair")])));
        assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
        assert_eq!(fs::read(at("one")).unwrap(), b"1");
        assert_eq!(fs::read(at("pair/two")).unwrap(), b"2");
        assert!(!fs::read_dir(dir.path()).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".part")));
    }

    #[test]
    fn cancelled_archives_leave_nothing() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("big"), vec![1u8; 3 << 20]).unwrap();
        let target = dir.path().join("big.tar.gz");
        let items = vec![dir.path().join("big")];
        go(Job::Compress { items: items.clone(), target: target.clone(), format: Format::TarGz }, Answer::Skip);
        let cancel = Arc::new(Control { cancel: true.into(), ..Default::default() });
        let quiet = |event| {
            if let Event::Done { undo, errors, .. } = event {
                assert!(undo.is_none() && errors.is_empty(), "{errors:?}");
            }
        };
        let again = dir.path().join("x.tar.gz");
        run(2, Job::Compress { items, target: again, format: Format::TarGz }, cancel.clone(), &quiet);
        let mut run = Run { id: 3, control: cancel, send: &quiet, done: 0, total: 0, last: Instant::now(), errors: vec![] };
        assert!(run.extract(&target, dir.path()).unwrap().is_none());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn names_can_be_swapped() {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        let names = ["a", "b", "c", "d"];
        for name in names {
            fs::write(at(name), name).unwrap();
        }
        fs::write(at("taken"), "taken").unwrap();
        let pairs = |list: &[(&str, &str)]| list.iter().map(|(a, b)| (at(a), at(b))).collect::<Vec<_>>();
        let out = go(Job::Rename(pairs(&[("a", "b"), ("b", "c"), ("c", "a"), ("d", "taken")])), Answer::Cancel);
        assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
        let contents = || ["a", "b", "c", "d", "taken"].map(|n| read(at(n)));
        assert_eq!(contents(), ["c", "a", "b", "d", "taken"]);
        let back = go(Job::Undo(out.undo.unwrap()), Answer::Cancel);
        assert_eq!(contents(), ["a", "b", "c", "d", "taken"]);
        go(Job::Undo(back.undo.unwrap()), Answer::Cancel);
        assert_eq!(contents(), ["c", "a", "b", "d", "taken"]);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 5);
    }

    #[test]
    fn undone_moves_can_be_done_again() {
        let (_dir, a, b) = setup();
        let items = vec![a.join("one.txt"), a.join("sub")];
        let out = go(Job::Move { items, dest: b.clone() }, Answer::Cancel);
        let back = go(Job::Undo(out.undo.unwrap()), Answer::Cancel);
        assert!(a.join("one.txt").exists() && a.join("sub/deep").exists());
        let again = go(Job::Undo(back.undo.unwrap()), Answer::Cancel);
        assert!(b.join("one.txt").exists() && b.join("sub/deep").exists() && !a.join("sub").exists());
        go(Job::Undo(again.undo.unwrap()), Answer::Cancel);
        assert!(a.join("one.txt").exists() && !b.join("sub").exists());
    }

    #[test]
    fn links_and_modes() {
        let (_dir, a, b) = setup();
        let items = vec![a.join("one.txt")];
        go(Job::Link { items: items.clone(), dest: a.clone() }, Answer::Cancel);
        go(Job::Link { items, dest: b.clone() }, Answer::Cancel);
        assert_eq!(read(a.join("Link to one.txt")), "one");
        assert_eq!(fs::read_link(b.join("one.txt")).unwrap(), a.join("one.txt"));
        let old = set_mode(&a.join("one.txt"), 0o700).unwrap();
        let out = go(Job::Undo(Undo::Mode(a.join("one.txt"), old)), Answer::Cancel);
        assert_eq!(out.undo, Some(Undo::Mode(a.join("one.txt"), 0o700)));
        assert_eq!(fs::metadata(a.join("one.txt")).unwrap().mode() & 0o7777, old);
    }

    #[test]
    fn pausing_holds_a_copy() {
        let (_dir, a, b) = setup();
        let control = Arc::new(Control { pause: true.into(), ..Default::default() });
        let job = Job::Copy { items: vec![a.join("one.txt")], dest: b.clone() };
        let thread = std::thread::spawn({
            let control = control.clone();
            move || run(1, job, control, &|_| {})
        });
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(!b.join("one.txt").exists());
        control.pause.store(false, Ordering::Relaxed);
        thread.join().unwrap();
        assert_eq!(read(b.join("one.txt")), "one");
    }
}
