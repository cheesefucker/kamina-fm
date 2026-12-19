use std::cell::RefCell;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    TarGz,
    TarXz,
    TarZst,
    SevenZ,
}

impl Format {
    pub const ALL: [Self; 5] = [Self::Zip, Self::TarGz, Self::TarXz, Self::TarZst, Self::SevenZ];

    pub fn ext(self) -> &'static str {
        match self {
            Self::Zip => ".zip",
            Self::TarGz => ".tar.gz",
            Self::TarXz => ".tar.xz",
            Self::TarZst => ".tar.zst",
            Self::SevenZ => ".7z",
        }
    }
}

#[derive(Debug)]
pub enum Error {
    /// The archive is encrypted. True when a password was given but did not fit.
    Password(bool),
    Io(io::Error),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn other(error: impl std::fmt::Display) -> Error {
    Error::Io(io::Error::other(error.to_string()))
}

const EXTENSIONS: &[&str] = &[
    ".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2", ".tar.lz", ".tar.lzma", ".tgz", ".txz", ".tzst", ".tbz2",
    ".tbz", ".tar", ".zip", ".7z", ".rar", ".gz", ".xz", ".zst", ".bz2", ".cab", ".cpio", ".deb", ".rpm",
    ".iso", ".lha", ".lzh",
];

fn extension(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    EXTENSIONS.iter().copied().find(|e| lower.len() > e.len() && lower.ends_with(e))
}

pub fn is_archive(name: &str) -> bool {
    extension(name).is_some()
}

/// The name without its archive extension.
pub fn stem(name: &str) -> &str {
    extension(name).and_then(|e| name.get(..name.len() - e.len())).unwrap_or(name)
}

/// Called with the bytes that were processed; an error stops the work.
pub type Tick<'a> = RefCell<&'a mut dyn FnMut(u64) -> io::Result<()>>;

struct Counted<'a, 'b, R> {
    inner: R,
    tick: &'a Tick<'b>,
}

impl<R: Read> Read for Counted<'_, '_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        (*self.tick.borrow_mut())(count as u64)?;
        Ok(count)
    }
}

/// Turns a name from an archive into a path inside `root` and creates its parents.
/// Names that lead outside are refused, also when they go through a symlink.
fn place(root: &Path, name: &Path) -> io::Result<Option<PathBuf>> {
    let mut parts = Vec::new();
    for part in name.components() {
        match part {
            Component::Normal(part) => parts.push(part),
            Component::CurDir | Component::RootDir => {}
            _ => return Err(io::Error::other(format!("unsafe path in the archive: {}", name.display()))),
        }
    }
    let Some(last) = parts.pop() else { return Ok(None) };
    let mut path = root.to_path_buf();
    for part in parts {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(io::Error::other(format!("unsafe path in the archive: {}", name.display()))),
            Err(_) => fs::create_dir(&path)?,
        }
    }
    path.push(last);
    Ok(Some(path))
}

fn make_dir(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(io::Error::from(io::ErrorKind::AlreadyExists)),
        Err(_) => fs::create_dir(path),
    }
}

fn write_file(path: &Path, from: &mut impl Read, mode: Option<u32>, time: Option<SystemTime>) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir()) {
        fs::remove_file(path)?;
    }
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    io::copy(from, &mut file)?;
    if let Some(mode) = mode.filter(|m| m & 0o777 != 0) {
        file.set_permissions(fs::Permissions::from_mode(mode & 0o777 | 0o600))?;
    }
    if let Some(time) = time {
        let _ = file.set_modified(time);
    }
    Ok(())
}

/// Links are made last, so nothing can be written through them.
fn make_links(links: Vec<(PathBuf, PathBuf)>) -> io::Result<()> {
    for (path, target) in links {
        if fs::symlink_metadata(&path).is_err() {
            std::os::unix::fs::symlink(target, path)?;
        }
    }
    Ok(())
}

fn read_link_target(from: &mut (impl Read + ?Sized)) -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut bytes = Vec::new();
    from.take(4096).read_to_end(&mut bytes)?;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

/// Formats that another program unpacks, which cannot be paused.
pub fn external(name: &str) -> bool {
    matches!(
        extension(name),
        Some(".tar.lz" | ".tar.lzma" | ".rar" | ".cab" | ".cpio" | ".deb" | ".rpm" | ".iso" | ".lha" | ".lzh")
    )
}

/// Names and sizes inside an archive, up to `limit`, and whether there are more.
pub fn contents(archive: &Path, limit: usize) -> Result<(Vec<(String, u64)>, bool), Error> {
    let name = archive.file_name().unwrap_or_default().to_string_lossy().to_string();
    let open = || File::open(archive).map(BufReader::new);
    let tar = |source: Box<dyn Read>| -> Result<(Vec<(String, u64)>, bool), Error> {
        let mut list = Vec::new();
        for entry in tar::Archive::new(source).entries()? {
            let entry = entry?;
            if list.len() == limit {
                return Ok((list, true));
            }
            list.push((entry.path()?.display().to_string(), entry.size()));
        }
        Ok((list, false))
    };
    match extension(&name).unwrap_or_default() {
        ".zip" => {
            let mut zip = zip::ZipArchive::new(open()?).map_err(other)?;
            let mut list = Vec::new();
            for index in 0..zip.len().min(limit) {
                let entry = zip.by_index_raw(index).map_err(other)?;
                list.push((zip_name(entry.name_raw(), entry.name()).replace('\\', "/"), entry.size()));
            }
            Ok((list, zip.len() > limit))
        }
        ".7z" => {
            let archive = sevenz_rust2::Archive::open(archive).map_err(|e| match e {
                sevenz_rust2::Error::PasswordRequired => Error::Password(false),
                e => other(e),
            })?;
            let list = archive.files.iter().take(limit).map(|f| (f.name.clone(), f.size)).collect();
            Ok((list, archive.files.len() > limit))
        }
        ".tar" => tar(Box::new(open()?)),
        ".tar.gz" | ".tgz" => tar(Box::new(flate2::read::MultiGzDecoder::new(open()?))),
        ".tar.xz" | ".txz" => tar(Box::new(lzma_rust2::XzReader::new(open()?, true))),
        ".tar.zst" | ".tzst" => tar(Box::new(zstd::Decoder::with_buffer(open()?)?)),
        ".tar.bz2" | ".tbz2" | ".tbz" => tar(Box::new(bzip2::read::MultiBzDecoder::new(open()?))),
        ".gz" | ".xz" | ".zst" | ".bz2" => Ok((vec![(stem(&name).to_string(), 0)], false)),
        _ => {
            let mut child = Command::new("bsdtar")
                .arg("-tf")
                .arg(archive)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| other(crate::t!("this format needs bsdtar (package libarchive)")))?;
            let pipe = child.stdout.take().map(BufReader::new);
            let mut list: Vec<(String, u64)> = pipe
                .into_iter()
                .flat_map(|p| io::BufRead::split(p, b'\n').map_while(Result::ok))
                .take(limit + 1)
                .map(|line| (String::from_utf8_lossy(&line).to_string(), 0))
                .collect();
            let _ = child.kill();
            let _ = child.wait();
            let more = list.len() > limit;
            list.truncate(limit);
            Ok((list, more))
        }
    }
}

/// How many bytes `extract` will report.
pub fn work(archive: &Path) -> u64 {
    let name = archive.to_string_lossy().to_lowercase();
    if name.ends_with(".zip") {
        let total = File::open(archive)
            .ok()
            .and_then(|f| zip::ZipArchive::new(BufReader::new(f)).ok())
            .and_then(|z| z.decompressed_size());
        if let Some(total) = total {
            return total.min(u128::from(u64::MAX)) as u64;
        }
    }
    if name.ends_with(".7z")
        && let Ok(archive) = sevenz_rust2::Archive::open(archive)
    {
        return archive.files.iter().map(|f| f.size).sum();
    }
    fs::metadata(archive).map_or(0, |m| m.len())
}

/// Unpacks into the existing empty folder `root`.
pub fn extract(archive: &Path, root: &Path, password: Option<&str>, tick: &Tick) -> Result<(), Error> {
    let file_name = archive.file_name().unwrap_or_default().to_string_lossy().to_string();
    let ext = extension(&file_name).unwrap_or_default();
    let open = || File::open(archive).map(|inner| BufReader::with_capacity(1 << 16, Counted { inner, tick }));
    match ext {
        ".zip" => extract_zip(archive, root, password, tick),
        ".7z" => extract_7z(archive, root, password, tick),
        ".tar" => untar(open()?, root),
        ".tar.gz" | ".tgz" => untar(flate2::read::MultiGzDecoder::new(open()?), root),
        ".tar.xz" | ".txz" => untar(lzma_rust2::XzReader::new(open()?, true), root),
        ".tar.zst" | ".tzst" => untar(zstd::Decoder::with_buffer(open()?)?, root),
        ".tar.bz2" | ".tbz2" | ".tbz" => untar(bzip2::read::MultiBzDecoder::new(open()?), root),
        ".gz" | ".xz" | ".zst" | ".bz2" => {
            let Some(target) = place(root, Path::new(stem(&file_name)))? else { return Ok(()) };
            let time = fs::metadata(archive).and_then(|m| m.modified()).ok();
            let mut source: Box<dyn Read + '_> = match ext {
                ".gz" => Box::new(flate2::read::MultiGzDecoder::new(open()?)),
                ".xz" => Box::new(lzma_rust2::XzReader::new(open()?, true)),
                ".zst" => Box::new(zstd::Decoder::with_buffer(open()?)?),
                _ => Box::new(bzip2::read::MultiBzDecoder::new(open()?)),
            };
            Ok(write_file(&target, &mut source, None, time)?)
        }
        _ => with_bsdtar(archive, root, tick),
    }
}

fn untar(source: impl Read, root: &Path) -> Result<(), Error> {
    let mut archive = tar::Archive::new(source);
    let mut dirs = Vec::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        // Read-only folders are restored last, or their files could not be written.
        if entry.header().entry_type().is_dir() {
            if let Some(path) = place(root, &entry.path()?)? {
                make_dir(&path)?;
                dirs.push((path, entry.header().mode().unwrap_or(0o755)));
            }
            continue;
        }
        if !entry.unpack_in(root)? {
            return Err(other(format!("unsafe path in the archive: {}", entry.path()?.display())));
        }
    }
    for (path, mode) in dirs.into_iter().rev() {
        fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o777 | 0o700))?;
    }
    Ok(())
}

/// Zip files made on Russian Windows hold names in CP866 without saying so.
fn zip_name(raw: &[u8], decoded: &str) -> String {
    if let Ok(text) = std::str::from_utf8(raw) {
        return text.to_string();
    }
    let cyrillic = |b: u8| matches!(b, 0x80..=0xaf | 0xe0..=0xf1);
    if !raw.iter().filter(|b| **b >= 0x80).all(|b| cyrillic(*b)) {
        return decoded.to_string();
    }
    raw.iter()
        .map(|&b| match b {
            0x80..=0xaf => char::from_u32(0x410 + u32::from(b) - 0x80).unwrap_or('?'),
            0xe0..=0xef => char::from_u32(0x440 + u32::from(b) - 0xe0).unwrap_or('?'),
            0xf0 => 'Ё',
            0xf1 => 'ё',
            _ => b as char,
        })
        .collect()
}

fn extract_zip(archive: &Path, root: &Path, password: Option<&str>, tick: &Tick) -> Result<(), Error> {
    use zip::result::ZipError;
    let mut zip = match zip::ZipArchive::new(BufReader::new(File::open(archive)?)) {
        Ok(zip) => zip,
        Err(ZipError::UnsupportedArchive(_)) => return with_bsdtar(archive, root, tick),
        Err(e) => return Err(other(e)),
    };
    let mut links = Vec::new();
    for index in 0..zip.len() {
        let opened = match password {
            Some(password) => zip.by_index_decrypt(index, password.as_bytes()),
            None => zip.by_index(index),
        };
        let mut entry = match opened {
            Ok(entry) => entry,
            Err(ZipError::InvalidPassword) => return Err(Error::Password(true)),
            Err(ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED)) => return Err(Error::Password(false)),
            Err(ZipError::UnsupportedArchive(_)) => return with_bsdtar(archive, root, tick),
            Err(e) => return Err(other(e)),
        };
        let name = zip_name(entry.name_raw(), entry.name()).replace('\\', "/");
        let is_dir = entry.is_dir() || name.ends_with('/');
        let Some(path) = place(root, Path::new(&name))? else { continue };
        if is_dir {
            make_dir(&path)?;
        } else if entry.is_symlink() {
            links.push((path, read_link_target(&mut entry)?));
        } else {
            let mode = entry.unix_mode();
            let time = entry.last_modified().and_then(local_time);
            let encrypted = entry.encrypted();
            let mut source = Counted { inner: entry, tick };
            match write_file(&path, &mut source, mode, time) {
                // The old zip cipher lets some wrong passwords through until the checksum.
                Err(e) if encrypted && e.kind() == io::ErrorKind::InvalidData => return Err(Error::Password(true)),
                other => other?,
            }
        }
    }
    Ok(make_links(links)?)
}

fn local_time(time: zip::DateTime) -> Option<SystemTime> {
    use chrono::TimeZone;
    chrono::Local
        .with_ymd_and_hms(
            time.year().into(),
            time.month().into(),
            time.day().into(),
            time.hour().into(),
            time.minute().into(),
            time.second().into(),
        )
        .earliest()
        .map(SystemTime::from)
}

fn extract_7z(archive: &Path, root: &Path, password: Option<&str>, tick: &Tick) -> Result<(), Error> {
    use sevenz_rust2::{ArchiveReader, Error as Failure, Password};
    let convert = |error: Failure| match error {
        Failure::PasswordRequired => Error::Password(password.is_some()),
        Failure::MaybeBadPassword(_) => Error::Password(password.is_some()),
        Failure::ChecksumVerificationFailed if password.is_some() => Error::Password(true),
        Failure::Io(e, _) => Error::Io(e),
        e => other(e),
    };
    let secret = password.map_or_else(Password::empty, Password::from);
    let mut reader = ArchiveReader::open(archive, secret).map_err(convert)?;
    let mut links = Vec::new();
    reader
        .for_each_entries(|entry, data| {
            let Some(path) = place(root, Path::new(&entry.name.replace('\\', "/")))? else { return Ok(true) };
            let mode = (entry.has_windows_attributes && entry.windows_attributes & 0x8000 != 0)
                .then_some(entry.windows_attributes >> 16);
            if entry.is_directory {
                make_dir(&path)?;
            } else if mode.is_some_and(|m| m & libc::S_IFMT == libc::S_IFLNK) {
                links.push((path, read_link_target(data)?));
            } else {
                let time = entry.has_last_modified_date.then(|| entry.last_modified_date.into());
                write_file(&path, &mut Counted { inner: data, tick }, mode, time)?;
            }
            Ok(true)
        })
        .map_err(convert)?;
    Ok(make_links(links)?)
}

/// RAR, ISO and other rare formats are left to bsdtar, if it is installed.
fn with_bsdtar(archive: &Path, root: &Path, tick: &Tick) -> Result<(), Error> {
    let mut child = Command::new("bsdtar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(root)
        .args(["--no-same-owner", "--no-same-permissions"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => other(crate::t!("this format needs bsdtar (package libarchive)")),
            _ => Error::Io(e),
        })?;
    let errors = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = pipe.read_to_string(&mut text);
            text
        })
    });
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if let Err(stop) = (*tick.borrow_mut())(0) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Io(stop));
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    };
    if status.success() {
        return Ok(());
    }
    let text = errors.and_then(|t| t.join().ok()).unwrap_or_default();
    if text.to_lowercase().contains("passphrase") || text.to_lowercase().contains("encrypt") {
        return Err(other(crate::t!("password protected archives of this format are not supported")));
    }
    Err(other(text.lines().next().unwrap_or("bsdtar failed").trim_start_matches("bsdtar: ")))
}

/// Everything below `items` with its name inside the archive, folders before their contents.
fn walk(items: &[PathBuf]) -> io::Result<Vec<(PathBuf, String, fs::Metadata)>> {
    fn add(path: &Path, name: String, out: &mut Vec<(PathBuf, String, fs::Metadata)>) -> io::Result<()> {
        let meta = fs::symlink_metadata(path)?;
        let dir = meta.is_dir();
        if !dir && !meta.is_file() && !meta.is_symlink() {
            return Ok(());
        }
        out.push((path.to_path_buf(), name.clone(), meta));
        if dir {
            let mut children: Vec<_> = fs::read_dir(path)?.collect::<Result<_, _>>()?;
            children.sort_by_key(|c| c.file_name());
            for child in children {
                add(&child.path(), format!("{name}/{}", child.file_name().to_string_lossy()), out)?;
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    for item in items {
        add(item, item.file_name().unwrap_or_default().to_string_lossy().to_string(), &mut out)?;
    }
    Ok(out)
}

/// Packs `items` into the new file `target`.
pub fn compress(items: &[PathBuf], target: &Path, format: Format, tick: &Tick) -> Result<(), Error> {
    let entries = walk(items)?;
    let file = fs::OpenOptions::new().read(true).write(true).create_new(true).open(target)?;
    match format {
        Format::Zip => write_zip(&entries, file, tick),
        Format::SevenZ => write_7z(&entries, file, tick),
        Format::TarGz => {
            let encoder = flate2::write::GzEncoder::new(BufWriter::new(file), flate2::Compression::default());
            Ok(write_tar(&entries, encoder, tick)?.finish()?.flush()?)
        }
        Format::TarXz => {
            let options = lzma_rust2::XzOptions::with_preset(6);
            let encoder = lzma_rust2::XzWriter::new(BufWriter::new(file), options)?;
            Ok(write_tar(&entries, encoder, tick)?.finish()?.flush()?)
        }
        Format::TarZst => {
            let encoder = zstd::Encoder::new(BufWriter::new(file), 6)?;
            Ok(write_tar(&entries, encoder, tick)?.finish()?.flush()?)
        }
    }
}

type Entries = [(PathBuf, String, fs::Metadata)];

fn write_tar<W: Write>(entries: &Entries, out: W, tick: &Tick) -> io::Result<W> {
    let mut tar = tar::Builder::new(out);
    for (path, name, meta) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_metadata(meta);
        if meta.is_symlink() {
            header.set_size(0);
            tar.append_link(&mut header, name, fs::read_link(path)?)?;
        } else if meta.is_dir() {
            header.set_size(0);
            tar.append_data(&mut header, format!("{name}/"), io::empty())?;
        } else {
            // A file that changes size while it is read must not break the archive.
            let file = File::open(path)?.take(meta.len()).chain(io::repeat(0)).take(meta.len());
            tar.append_data(&mut header, name, Counted { inner: file, tick })?;
        }
    }
    tar.into_inner()
}

fn write_zip(entries: &Entries, file: File, tick: &Tick) -> Result<(), Error> {
    use chrono::{Datelike, Timelike};
    let mut zip = zip::ZipWriter::new(BufWriter::new(file));
    for (path, name, meta) in entries {
        let time = meta.modified().ok().and_then(|t| {
            let t = chrono::DateTime::<chrono::Local>::from(t);
            let small = |n: u32| n as u8;
            zip::DateTime::from_date_and_time(
                t.year().try_into().ok()?,
                small(t.month()),
                small(t.day()),
                small(t.hour()),
                small(t.minute()),
                small(t.second().min(59)),
            )
            .ok()
        });
        let options = zip::write::SimpleFileOptions::default()
            .unix_permissions(meta.mode())
            .large_file(meta.len() >= u64::from(u32::MAX))
            .last_modified_time(time.unwrap_or_default());
        if meta.is_symlink() {
            zip.add_symlink(name, fs::read_link(path)?.to_string_lossy(), options).map_err(other)?;
        } else if meta.is_dir() {
            zip.add_directory(format!("{name}/"), options).map_err(other)?;
        } else {
            zip.start_file(name, options).map_err(other)?;
            io::copy(&mut Counted { inner: File::open(path)?, tick }, &mut zip)?;
        }
    }
    Ok(zip.finish().map_err(other)?.flush()?)
}

fn write_7z(entries: &Entries, file: File, tick: &Tick) -> Result<(), Error> {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    let mut writer = ArchiveWriter::new(file).map_err(other)?;
    for (path, name, meta) in entries {
        if meta.is_symlink() {
            use std::os::unix::ffi::OsStrExt;
            let target = fs::read_link(path)?;
            let entry = ArchiveEntry {
                name: name.clone(),
                has_stream: true,
                has_windows_attributes: true,
                windows_attributes: 0x20 | 0x8000 | ((meta.mode() & 0xffff) << 16),
                ..Default::default()
            };
            writer.push_archive_entry(entry, Some(target.as_os_str().as_bytes())).map_err(other)?;
            continue;
        }
        let entry = ArchiveEntry::from_path(path, name.clone());
        let data = if meta.is_file() { Some(Counted { inner: File::open(path)?, tick }) } else { None };
        writer.push_archive_entry(entry, data).map_err(other)?;
    }
    writer.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpack(archive: &Path, root: &Path, password: Option<&str>) -> Result<(), Error> {
        fs::create_dir(root).unwrap();
        extract(archive, root, password, &RefCell::new(&mut |_| Ok(())))
    }

    fn sample(dir: &Path) -> PathBuf {
        let top = dir.join("Проект");
        fs::create_dir_all(top.join("sub/empty")).unwrap();
        fs::write(top.join("run.sh"), "echo hi").unwrap();
        fs::set_permissions(top.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(top.join("sub/big.bin"), vec![7u8; 300_000]).unwrap();
        fs::write(top.join("sub/zero"), "").unwrap();
        std::os::unix::fs::symlink("sub/big.bin", top.join("link")).unwrap();
        top
    }

    #[test]
    fn every_format_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let top = sample(dir.path());
        for format in Format::ALL {
            let archive = dir.path().join(format!("a{}", format.ext()));
            let mut bytes = 0;
            compress(std::slice::from_ref(&top), &archive, format, &RefCell::new(&mut |n| { bytes += n; Ok(()) })).unwrap();
            assert_eq!(bytes, 300_007, "{format:?}");
            let root = dir.path().join(format!("out{}", format.ext()));
            unpack(&archive, &root, None).unwrap();
            let out = root.join("Проект");
            assert_eq!(fs::read(out.join("sub/big.bin")).unwrap(), vec![7u8; 300_000], "{format:?}");
            assert_eq!(fs::metadata(out.join("run.sh")).unwrap().mode() & 0o777, 0o755, "{format:?}");
            assert_eq!(fs::read_link(out.join("link")).unwrap(), Path::new("sub/big.bin"), "{format:?}");
            assert!(out.join("sub/empty").is_dir() && out.join("sub/zero").is_file(), "{format:?}");
            let age = |p: &Path| fs::metadata(p).unwrap().mtime();
            assert!((age(&out.join("run.sh")) - age(&top.join("run.sh"))).abs() <= 2, "{format:?}");
            let (list, more) = contents(&archive, 100).unwrap();
            assert!(!more && list.iter().any(|(n, s)| n == "Проект/sub/big.bin" && *s == 300_000), "{list:?}");
            let (list, more) = contents(&archive, 2).unwrap();
            assert!(more && list.len() == 2, "{format:?}");
        }
    }

    #[test]
    fn hostile_archives_stay_inside() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let options = zip::write::SimpleFileOptions::default();
        for (index, through_link) in [false, true].into_iter().enumerate() {
            let archive = dir.path().join(format!("{index}.zip"));
            let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
            if through_link {
                zip.add_symlink("door", outside.to_string_lossy(), options).unwrap();
                zip.start_file("door/evil", options).unwrap();
            } else {
                zip.start_file("../outside/evil", options).unwrap();
            }
            zip.write_all(b"x").unwrap();
            zip.finish().unwrap();
            let _ = unpack(&archive, &dir.path().join(format!("z{index}")), None);
            assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        }
        let archive = dir.path().join("t.tar");
        let mut tar = tar::Builder::new(File::create(&archive).unwrap());
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_size(0);
        tar.append_link(&mut link, "door", &outside).unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_size(1);
        file.set_mode(0o644);
        tar.append_data(&mut file, "door/evil", &b"x"[..]).unwrap();
        tar.finish().unwrap();
        assert!(unpack(&archive, &dir.path().join("t"), None).is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn asks_for_passwords() {
        use zip::unstable::write::FileOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let aes = zip::write::SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, "key");
        let old = zip::write::SimpleFileOptions::default().with_deprecated_encryption(b"key").unwrap();
        for (index, options) in [aes, old].into_iter().enumerate() {
            let archive = dir.path().join(format!("{index}.zip"));
            let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
            zip.start_file("a", options).unwrap();
            zip.write_all(&[b'x'; 5000]).unwrap();
            zip.finish().unwrap();
            let out = |n: &str| dir.path().join(format!("{index}-{n}"));
            assert!(matches!(unpack(&archive, &out("none"), None), Err(Error::Password(false))));
            assert!(matches!(unpack(&archive, &out("bad"), Some("no")), Err(Error::Password(true))));
            unpack(&archive, &out("good"), Some("key")).unwrap();
            assert_eq!(fs::read(out("good").join("a")).unwrap().len(), 5000);
        }
    }

    #[test]
    fn names() {
        assert_eq!(stem("Photos.TAR.GZ"), "Photos");
        assert_eq!(stem("ёж.zip"), "ёж");
        assert!(is_archive("a.rar") && !is_archive(".zip") && !is_archive("a.docx"));
        assert_eq!(zip_name(&[0x8f, 0xe0, 0xa8, 0xa2, 0xa5, 0xe2, b'.', b't'], "?"), "Привет.t");
        assert_eq!(zip_name("Ж".as_bytes(), "?"), "Ж");
    }
}
