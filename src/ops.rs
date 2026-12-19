use crate::archive::{self, Format};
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
    Restore(Vec<trash::TrashItem>),
    Purge(Vec<trash::TrashItem>),
    Extract { archives: Vec<PathBuf>, dest: PathBuf },
    Compress { items: Vec<PathBuf>, target: PathBuf, format: Format },
    Undo(Undo),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Undo {
    Moved(Vec<(PathBuf, PathBuf)>),
    Trashed(Vec<PathBuf>),
    Created(Vec<PathBuf>),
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
    cancel: Arc<AtomicBool>,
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

fn plural(count: usize, what: &str) -> String {
    if count == 1 { format!("1 {what}") } else { format!("{count} {what}s") }
}

fn summary(verb: &str, count: usize) -> String {
    if count == 0 { String::new() } else { format!("{verb} {}", plural(count, "item")) }
}

/// A free name next to `path`: "a (copy).txt" or "a (2).txt".
pub fn free_name(path: &Path, copy: bool) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let split = if real_dir(path) { name.len() } else { stem_len(&name) };
    let (stem, ext) = name.split_at(split);
    let mut n = 1;
    loop {
        let candidate = match (copy, n) {
            (true, 1) => format!("{stem} (copy){ext}"),
            (true, n) => format!("{stem} (copy {n}){ext}"),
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
        if self.cancel.load(Ordering::Relaxed) { Err(cancelled()) } else { Ok(()) }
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
                return Err(io::Error::other("special files cannot be copied"));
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
                return Err(io::Error::other("the source and the target are the same file"));
            }
            if !replace {
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            if target.is_dir() != meta.is_dir() {
                return Err(io::Error::other("a file and a folder cannot replace each other"));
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
        if !moving {
            self.total = items.iter().map(|p| measure(p)).sum();
        }
        for (index, item) in items.iter().enumerate() {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            let Some(name) = item.file_name() else { continue };
            if real_dir(item)
                && fs::canonicalize(item).is_ok_and(|real| real_dest.starts_with(real))
            {
                self.fail(item, io::Error::other("a folder cannot be placed into itself"));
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
        self.cancel.load(Ordering::Relaxed)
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
        [] => return Err(io::Error::other("the archive is empty")),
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

pub fn run(id: u64, job: Job, cancel: Arc<AtomicBool>, send: &dyn Fn(Event)) {
    let mut run =
        Run { id, cancel, send, done: 0, total: 0, last: Instant::now(), errors: Vec::new() };
    let mut select = Vec::new();
    let (message, undo) = match job {
        Job::Copy { items, dest } => {
            let (pairs, fresh) = run.into_folder(&items, &dest, false);
            select = pairs.iter().map(|p| p.1.clone()).collect();
            let undo = (!fresh.is_empty()).then_some(Undo::Created(fresh));
            (summary("Copied", pairs.len()), undo)
        }
        Job::Move { items, dest } => {
            let (pairs, fresh) = run.into_folder(&items, &dest, true);
            select = pairs.iter().map(|p| p.1.clone()).collect();
            let back: Vec<_> = pairs.iter().filter(|p| fresh.contains(&p.1)).cloned().collect();
            let undo = (!back.is_empty()).then_some(Undo::Moved(back));
            (summary("Moved", pairs.len()), undo)
        }
        Job::Trash(paths) => {
            let ok = run.each(&paths, |p| trash::delete(p).map_err(|e| trash_error(&e)));
            let message = summary("Moved to trash:", ok.len());
            (message, (!ok.is_empty()).then_some(Undo::Trashed(ok)))
        }
        Job::Delete(paths) => {
            let ok = run.each(&paths, |p| remove(p).map_err(|e| e.to_string()));
            (summary("Deleted", ok.len()), None)
        }
        Job::Restore(items) => {
            let count = items.len();
            let message = match trash::os_limited::restore_all(items) {
                Ok(()) => format!("Restored {}", plural(count, "item")),
                Err(e) => {
                    run.errors.push(trash_error(&e));
                    String::new()
                }
            };
            (message, None)
        }
        Job::Purge(items) => {
            let count = items.len();
            if let Err(e) = trash::os_limited::purge_all(items) {
                run.errors.push(trash_error(&e));
            }
            (format!("Deleted {}", plural(count, "item")), None)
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
                if select.is_empty() { String::new() } else { format!("Extracted {}", plural(select.len(), "archive")) };
            (message, (!select.is_empty()).then(|| Undo::Created(select.clone())))
        }
        Job::Compress { items, target, format } => match run.compress(&items, &target, format) {
            Ok(Some(made)) => {
                let name = made.file_name().unwrap_or_default().to_string_lossy().to_string();
                select.push(made.clone());
                (format!("Created {name}"), Some(Undo::Created(vec![made])))
            }
            Ok(None) => (String::new(), None),
            Err(e) => {
                run.fail(&target, e);
                (String::new(), None)
            }
        },
        Job::Undo(undo) => {
            match undo {
                Undo::Moved(pairs) => {
                    for (from, to) in pairs.iter().rev() {
                        match run.transfer(to, from, true, false) {
                            Ok(_) => select.push(from.clone()),
                            Err(e) => run.fail(to, e),
                        }
                    }
                }
                Undo::Created(paths) => {
                    run.each(&paths, |p| trash::delete(p).map_err(|e| trash_error(&e)));
                }
                Undo::Trashed(paths) => match latest_trashed(&paths) {
                    Ok(items) => match trash::os_limited::restore_all(items) {
                        Ok(()) => select = paths,
                        Err(e) => run.errors.push(trash_error(&e)),
                    },
                    Err(e) => run.errors.push(trash_error(&e)),
                },
            }
            let message = if run.errors.is_empty() { "Undone" } else { "" };
            (message.to_string(), None)
        }
    };
    send(Event::Done { id, message, undo, errors: run.errors, select });
}

fn remove(path: &Path) -> io::Result<()> {
    if real_dir(path) { fs::remove_dir_all(path) } else { fs::remove_file(path) }
}

fn trash_error(error: &trash::Error) -> String {
    match error {
        trash::Error::RestoreCollision { path, .. } => {
            format!("{} already exists", path.display())
        }
        trash::Error::Unknown { description } => description.clone(),
        trash::Error::CouldNotAccess { target } => format!("no access to {target}"),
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
        let cancel = Arc::new(AtomicBool::new(true));
        let quiet = |event| {
            if let Event::Done { undo, errors, .. } = event {
                assert!(undo.is_none() && errors.is_empty(), "{errors:?}");
            }
        };
        let again = dir.path().join("x.tar.gz");
        run(2, Job::Compress { items, target: again, format: Format::TarGz }, cancel.clone(), &quiet);
        let mut run = Run { id: 3, cancel, send: &quiet, done: 0, total: 0, last: Instant::now(), errors: vec![] };
        assert!(run.extract(&target, dir.path()).unwrap().is_none());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
