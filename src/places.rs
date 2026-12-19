use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

pub fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(fallback))
}

pub fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![xdg("XDG_DATA_HOME", ".local/share")];
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(system.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    dirs
}

#[derive(Debug, Clone, PartialEq)]
pub struct UserDir {
    pub icon: &'static str,
    pub path: PathBuf,
}

pub fn user_dirs() -> Vec<UserDir> {
    let file = xdg("XDG_CONFIG_HOME", ".config").join("user-dirs.dirs");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let known = [
        ("DESKTOP", "desktop", "Desktop"),
        ("DOCUMENTS", "documents", "Documents"),
        ("DOWNLOAD", "downloads", "Downloads"),
        ("MUSIC", "music", "Music"),
        ("PICTURES", "pictures", "Pictures"),
        ("VIDEOS", "videos", "Videos"),
        ("PROJECTS", "projects", "Projects"),
    ];
    known
        .iter()
        .filter_map(|(key, icon, fallback)| {
            let prefix = format!("XDG_{key}_DIR=");
            let path = text
                .lines()
                .find_map(|l| l.trim().strip_prefix(&prefix))
                .map(|v| {
                    let v = v.trim().trim_matches('"');
                    match v.strip_prefix("$HOME") {
                        Some(rest) => home().join(rest.trim_start_matches('/')),
                        None => PathBuf::from(v),
                    }
                })
                .unwrap_or_else(|| home().join(fallback));
            (path != home() && path.is_dir()).then_some(UserDir { icon, path })
        })
        .collect()
}

pub fn display_name(path: &Path) -> String {
    if path == home() {
        return crate::t!("Home").into();
    }
    match path.file_name() {
        Some(name) => name.to_string_lossy().to_string(),
        None => crate::t!("Filesystem").into(),
    }
}

/// Shortens the home folder to `~`.
pub fn pretty(path: &Path) -> String {
    match path.strip_prefix(home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// Reads what was typed into the path bar: `~`, `$VAR`, `file://` and relative paths.
pub fn expand(text: &str, base: &Path) -> PathBuf {
    let text = text.trim();
    if let Some(path) = from_uri(text) {
        return path;
    }
    let (first, rest) = text.split_once('/').unwrap_or((text, ""));
    if first == "~" {
        return home().join(rest);
    }
    if let Some(value) = first.strip_prefix('$').and_then(std::env::var_os) {
        return base.join(PathBuf::from(value)).join(rest);
    }
    base.join(text)
}

/// Resolves `.` and `..` without touching symlinks.
pub fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

pub fn to_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn from_uri(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let rest = uri.trim().strip_prefix("file://")?;
    let raw = rest[rest.find('/')?..].as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let decoded = (raw[i] == b'%')
            .then(|| raw.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match decoded {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(raw[i]);
                i += 1;
            }
        }
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub path: PathBuf,
    pub name: String,
}

/// The bookmark list shared with Nautilus, Thunar, Nemo and file dialogs.
pub fn bookmarks_file() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("gtk-3.0/bookmarks")
}

pub fn bookmarks() -> Vec<Bookmark> {
    let text = std::fs::read_to_string(bookmarks_file()).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let (uri, label) = line.split_once(' ').unwrap_or((line, ""));
            let path = from_uri(uri)?;
            let name = if label.is_empty() { display_name(&path) } else { label.into() };
            Some(Bookmark { path, name })
        })
        .collect()
}

/// Adds or removes a bookmark and returns whether it is now present.
pub fn toggle_bookmark(path: &Path) -> std::io::Result<bool> {
    let file = bookmarks_file();
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let is_this = |line: &&str| {
        from_uri(line.split(' ').next().unwrap_or_default()).as_deref() == Some(path)
    };
    let present = text.lines().any(|l| is_this(&l));
    let mut lines: Vec<String> =
        text.lines().filter(|l| !is_this(l)).map(String::from).collect();
    if !present {
        lines.push(to_uri(path));
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = lines.join("\n");
    out.push('\n');
    std::fs::write(file, out)?;
    Ok(!present)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

impl Space {
    pub fn used(self) -> f32 {
        if self.total == 0 { 0.0 } else { 1.0 - (self.free as f64 / self.total as f64) as f32 }
    }
}

/// Space on the file system of a folder, or nothing where it has no meaning.
pub fn space(path: &Path) -> Option<Space> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut info: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut info) } != 0 || info.f_blocks == 0 {
        return None;
    }
    let unit = info.f_frsize as u64;
    Some(Space { free: info.f_bavail as u64 * unit, total: info.f_blocks as u64 * unit })
}

/// Btrfs, XFS, Bcachefs and ZFS let copies share their data.
pub fn shares_blocks(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    let mut info: libc::statfs = unsafe { std::mem::zeroed() };
    let read = unsafe { libc::statfs(path.as_ptr(), &mut info) } == 0;
    read && [0x9123_683e, 0x5846_5342, 0xca45_1a4e, 0x2fc1_2fc1].contains(&(info.f_type as i64))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Disk,
    /// An encrypted partition that needs its password first.
    Locked,
    Network,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    /// The device file, or for a network folder the path it is mounted at.
    pub device: String,
    pub name: String,
    pub mount: Option<PathBuf>,
    pub kind: Kind,
    /// The encrypted partition this drive was opened from.
    pub vault: Option<String>,
    /// The whole USB disk, which can be turned off.
    pub disk: Option<String>,
    pub space: Option<Space>,
}

fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && bytes.get(i + 1) == Some(&b'x')
            && let Some(b) = text.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn parse_drives(text: &str) -> Vec<Drive> {
    let get = |line: &str, key: &str| {
        let start = if line.starts_with(&format!("{key}=\"")) {
            key.len() + 2
        } else {
            line.find(&format!(" {key}=\""))? + key.len() + 3
        };
        let end = line[start..].find('"')? + start;
        Some(unescape(&line[start..end])).filter(|v| !v.is_empty())
    };
    let find = |path: &str| text.lines().find(|l| get(l, "PATH").as_deref() == Some(path));
    text.lines()
        .filter_map(|line| {
            let fs = get(line, "FSTYPE")?;
            if ["swap", "LVM2_member", "linux_raid_member"].contains(&fs.as_str()) {
                return None;
            }
            let device = get(line, "PATH")?;
            let parent = get(line, "PKNAME");
            let locked = fs == "crypto_LUKS";
            if locked && text.lines().any(|l| get(l, "PKNAME").as_ref() == Some(&device)) {
                return None;
            }
            let mount = get(line, "MOUNTPOINT");
            if let Some(m) = &mount
                && !["/run/media/", "/media/", "/mnt"].iter().any(|p| m.starts_with(p))
            {
                return None;
            }
            let vault = parent.clone().filter(|p| {
                find(p).is_some_and(|l| get(l, "FSTYPE").as_deref() == Some("crypto_LUKS"))
            });
            let part = vault.clone().unwrap_or_else(|| device.clone());
            let disk = find(&part).and_then(|l| get(l, "PKNAME")).unwrap_or(part);
            let usb = find(&disk).is_some_and(|l| get(l, "TRAN").as_deref() == Some("usb"));
            let size = get(line, "SIZE").unwrap_or_default();
            Some(Drive {
                device,
                name: get(line, "LABEL").unwrap_or_else(|| crate::t!("{} Volume", size)),
                mount: mount.map(PathBuf::from),
                kind: if locked { Kind::Locked } else { Kind::Disk },
                vault,
                disk: usb.then_some(disk),
                space: None,
            })
        })
        .collect()
}

fn gvfs_dir() -> PathBuf {
    runtime_dir().join("gvfs")
}

fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(
        || PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })),
        PathBuf::from,
    )
}

/// "sftp:host=example.org,user=me" reads as "me@example.org".
fn gvfs_name(name: &str) -> String {
    let (_, rest) = name.split_once(':').unwrap_or(("", name));
    let get = |key: &str| {
        rest.split(',').find_map(|p| p.strip_prefix(key)?.strip_prefix('=')).map(|v| {
            let uri = from_uri(&format!("file:///{v}")).unwrap_or_default();
            uri.to_string_lossy().trim_start_matches('/').to_string()
        })
    };
    let host = get("host").or_else(|| get("server")).unwrap_or_else(|| name.to_string());
    let host = match get("share") {
        Some(share) => crate::t!("{} on {}", share, host),
        None => host,
    };
    match get("user") {
        Some(user) => format!("{user}@{host}"),
        None => host,
    }
}

fn network_drives(mounts: &str, gvfs: &Path) -> Vec<Drive> {
    let drive = |path: PathBuf, name: String| Drive {
        device: path.to_string_lossy().to_string(),
        name,
        mount: Some(path),
        kind: Kind::Network,
        vault: None,
        disk: None,
        space: None,
    };
    let mut list: Vec<_> = std::fs::read_dir(gvfs)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| drive(e.path(), gvfs_name(&e.file_name().to_string_lossy())))
        .collect();
    for line in mounts.lines() {
        let mut parts = line.split(' ');
        let (Some(source), Some(at), Some(fs)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if ["fuse.sshfs", "cifs", "smb3", "nfs", "nfs4", "davfs", "fuse.rclone"].contains(&fs) {
            let at = PathBuf::from(at.replace("\\040", " "));
            list.push(drive(at, source.trim_start_matches('/').replace("\\040", " ")));
        }
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

pub fn drives() -> Vec<Drive> {
    let mut list = Command::new("lsblk")
        .args(["-p", "-P", "-o", "PATH,PKNAME,LABEL,FSTYPE,MOUNTPOINT,SIZE,TRAN"])
        .output()
        .map(|o| parse_drives(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default();
    for drive in &mut list {
        drive.space = drive.mount.as_deref().and_then(space);
    }
    // Servers are not asked for their space: one that went away would hold up the whole list.
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    list.extend(network_drives(&mounts, &gvfs_dir()));
    list
}

fn udisks(verb: &str, device: &str) -> Result<(), String> {
    udisks_with(verb, device, None)
}

fn udisks_with(verb: &str, device: &str, secret: Option<&str>) -> Result<(), String> {
    let mut command = Command::new("udisksctl");
    command.args([verb, "-b", device]).env("LC_ALL", "C");
    if secret.is_some() {
        command.args(["--key-file", "/dev/stdin"]);
    }
    let mut child = command
        .stdin(if secret.is_some() { Stdio::piped() } else { Stdio::inherit() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("udisksctl: {e}"))?;
    if let (Some(secret), Some(mut pipe)) = (secret, child.stdin.take()) {
        let _ = pipe.write_all(secret.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Opens an encrypted partition and mounts what is inside.
pub fn unlock(device: &str, password: &str) -> Result<PathBuf, String> {
    udisks_with("unlock", device, Some(password)).map_err(|e| {
        let lower = e.to_lowercase();
        if lower.contains("passphrase") || lower.contains("password") || lower.contains("not permitted") {
            crate::t!("Wrong password, try again").to_string()
        } else {
            e
        }
    })?;
    let inside = drives().into_iter().find(|d| d.vault.as_deref() == Some(device));
    match inside {
        Some(Drive { mount: Some(path), .. }) => Ok(path),
        Some(drive) => mount(&drive.device),
        None => Err(crate::t!("The drive is open, but has no file system").into()),
    }
}

/// Unmounts a drive, locks it again if it was encrypted, and turns off a USB disk nobody uses.
/// Returns whether the disk was turned off.
pub fn eject(drive: &Drive, power: bool) -> Result<bool, String> {
    if drive.kind == Kind::Network {
        return leave(&drive.device).map(|()| false);
    }
    if drive.mount.is_some() {
        udisks("unmount", &drive.device)?;
    }
    if let Some(vault) = &drive.vault {
        udisks("lock", vault)?;
    }
    let Some(disk) = drive.disk.as_ref().filter(|_| power) else { return Ok(false) };
    let parts = Command::new("lsblk").args(["-n", "-o", "MOUNTPOINT,TYPE", disk]).output();
    let idle = parts.is_ok_and(|o| {
        let text = String::from_utf8_lossy(&o.stdout).to_string();
        o.status.success() && text.lines().all(|l| ["disk", "part"].contains(&l.trim()))
    });
    if !idle {
        return Ok(false);
    }
    udisks("power-off", disk).map(|()| true)
}

fn leave(path: &str) -> Result<(), String> {
    let inside = Path::new(path).starts_with(gvfs_dir());
    let mut command = if inside {
        let mut command = Command::new("gio");
        command.args(["mount", "-u", &to_uri(Path::new(path))]);
        command
    } else {
        let mut command = Command::new("fusermount3");
        command.args(["-u", path]);
        command
    };
    let out = command.output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// The server wants a user name or a password, or did not like the ones it got.
    Login,
    /// The identity of the server is not known yet, with what it says about itself.
    Unknown(String),
    Failed(String),
}

pub struct Login {
    pub user: String,
    pub password: String,
    pub trust: bool,
}

/// What to answer to the question a program ends its output with.
fn answer(question: &str, login: &Login, asked: &mut Vec<&'static str>) -> Result<Option<String>, Refused> {
    let Some(line) = question.rsplit('\n').next().filter(|l| l.trim_end().ends_with(':')) else { return Ok(None) };
    let mut once = |name: &'static str, value: &str, required: bool| {
        if asked.contains(&name) || (required && value.is_empty()) {
            return Err(Refused::Login);
        }
        asked.push(name);
        Ok(Some(value.to_string()))
    };
    if line.starts_with("User") {
        once("user", &login.user, false)
    } else if line.starts_with("Domain") {
        once("domain", "", false)
    } else if line.starts_with("Password") {
        once("password", &login.password, true)
    } else if line.starts_with("Choice") {
        if login.trust { Ok(Some("1".into())) } else { Err(Refused::Unknown(question_text(question))) }
    } else {
        Ok(None)
    }
}

fn question_text(output: &str) -> String {
    let lines: Vec<_> =
        output.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('[') && !l.starts_with("Choice")).collect();
    lines.join("\n")
}

/// Mounts sftp://, smb://, dav:// and other addresses that GVfs knows.
pub fn connect(address: &str, login: &Login) -> Result<PathBuf, Refused> {
    let failed = |e: String| Refused::Failed(e);
    let missing = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => failed(crate::t!("Install gvfs to open network folders").into()),
        _ => failed(e.to_string()),
    };
    let mut child = Command::new("gio")
        .args(["mount", address])
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(missing)?;
    let (send, output) = std::sync::mpsc::channel();
    if let Some(mut pipe) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(count) = pipe.read(&mut buffer) {
                if count == 0 || send.send(String::from_utf8_lossy(&buffer[..count]).to_string()).is_err() {
                    break;
                }
            }
        });
    }
    let mut input = child.stdin.take();
    let mut text = String::new();
    let mut asked = Vec::new();
    let started = std::time::Instant::now();
    let result = loop {
        match output.recv_timeout(std::time::Duration::from_millis(200)) {
            Ok(part) => text.push_str(&part),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break Ok(()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if started.elapsed().as_secs() > 45 {
                    break Err(failed(crate::t!("The server does not answer").into()));
                }
            }
        }
        match answer(&text, login, &mut asked) {
            Ok(Some(reply)) => {
                text.clear();
                if let Some(pipe) = &mut input {
                    let _ = pipe.write_all((reply + "\n").as_bytes());
                }
            }
            Ok(None) => {}
            Err(stop) => break Err(stop),
        }
    };
    if let Err(stop) = result {
        let _ = child.kill();
        let _ = child.wait();
        return Err(stop);
    }
    let out = child.wait_with_output().map_err(|e| failed(e.to_string()))?;
    let error = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() && !error.contains("already mounted") {
        let lower = error.to_lowercase();
        if ["denied", "password", "authentication", "login"].iter().any(|w| lower.contains(w)) {
            return Err(Refused::Login);
        }
        return Err(failed(error.rsplit_once(": ").map_or(error.clone(), |(_, why)| why.to_string())));
    }
    let info = Command::new("gio").args(["info", address]).env("LC_ALL", "C.UTF-8").output().map_err(missing)?;
    String::from_utf8_lossy(&info.stdout)
        .lines()
        .find_map(|l| l.trim().strip_prefix("local path: ").map(PathBuf::from))
        .ok_or_else(|| failed(crate::t!("Connected, but the folder cannot be opened without gvfs-fuse").into()))
}

/// "host/share" becomes an address, and a password in it is taken out.
pub fn server_address(text: &str) -> Option<String> {
    let text = text.trim();
    let text = if text.contains("://") { text.to_string() } else { format!("sftp://{text}") };
    let (scheme, rest) = text.split_once("://")?;
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    let host = match host.rsplit_once('@') {
        Some((user, host)) => format!("{}@{host}", user.split(':').next().unwrap_or(user)),
        None => host.to_string(),
    };
    let fits = !host.is_empty() && !host.ends_with('@') && scheme.chars().all(|c| c.is_ascii_alphanumeric() || c == '+');
    fits.then(|| format!("{}://{host}/{path}", scheme.to_lowercase()))
}

pub fn mount(device: &str) -> Result<PathBuf, String> {
    udisks("mount", device)?;
    drives()
        .into_iter()
        .find(|d| d.device == device)
        .and_then(|d| d.mount)
        .ok_or_else(|| crate::t!("The drive was mounted, but its folder was not found").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_round_trip() {
        let path = Path::new("/tmp/Отчёт 100% #1.txt");
        assert_eq!(from_uri(&to_uri(path)).unwrap(), path);
        assert_eq!(from_uri("file://host/a%zz").unwrap(), Path::new("/a%zz"));
        assert!(from_uri("https://x/y").is_none());
    }

    #[test]
    fn typed_paths_expand() {
        let base = Path::new("/usr/share");
        assert_eq!(expand("~/x", base), home().join("x"));
        assert_eq!(expand("icons", base), Path::new("/usr/share/icons"));
        assert_eq!(expand("/etc", base), Path::new("/etc"));
        assert_eq!(normalize(&expand("../lib/./a", base)), Path::new("/usr/lib/a"));
        assert_eq!(expand("$HOME/a", base), home().join("a"));
    }

    #[test]
    fn drives_skip_system_mounts() {
        let text = "PATH=\"/dev/sda1\" LABEL=\"My\\x20USB\" FSTYPE=\"vfat\" MOUNTPOINT=\"/run/media/u/My\\x20USB\" SIZE=\"8G\"\n\
PATH=\"/dev/nvme0n1p2\" LABEL=\"\" FSTYPE=\"ext4\" MOUNTPOINT=\"/\" SIZE=\"238G\"\n\
PATH=\"/dev/sdb1\" LABEL=\"\" FSTYPE=\"ntfs\" MOUNTPOINT=\"\" SIZE=\"1T\"";
        let drives = parse_drives(text);
        assert_eq!(drives.len(), 2);
        assert_eq!(drives[0].name, "My USB");
        assert_eq!(drives[0].mount.as_deref(), Some(Path::new("/run/media/u/My USB")));
        assert_eq!(drives[1].mount, None);
    }

    #[test]
    fn drives_know_their_disk_and_vault() {
        let text = "PATH=\"/dev/sda\" PKNAME=\"\" LABEL=\"\" FSTYPE=\"\" MOUNTPOINT=\"\" SIZE=\"1T\" TRAN=\"usb\"\n\
PATH=\"/dev/sda1\" PKNAME=\"/dev/sda\" LABEL=\"\" FSTYPE=\"crypto_LUKS\" MOUNTPOINT=\"\" SIZE=\"5G\" TRAN=\"\"\n\
PATH=\"/dev/sda2\" PKNAME=\"/dev/sda\" LABEL=\"\" FSTYPE=\"crypto_LUKS\" MOUNTPOINT=\"\" SIZE=\"7G\" TRAN=\"\"\n\
PATH=\"/dev/mapper/luks-1\" PKNAME=\"/dev/sda2\" LABEL=\"Safe\" FSTYPE=\"ext4\" MOUNTPOINT=\"/run/media/u/Safe\" SIZE=\"7G\" TRAN=\"\"\n\
PATH=\"/dev/nvme0n1p1\" PKNAME=\"/dev/nvme0n1\" LABEL=\"\" FSTYPE=\"crypto_LUKS\" MOUNTPOINT=\"\" SIZE=\"9G\" TRAN=\"nvme\"\n\
PATH=\"/dev/mapper/root\" PKNAME=\"/dev/nvme0n1p1\" LABEL=\"\" FSTYPE=\"ext4\" MOUNTPOINT=\"/\" SIZE=\"9G\" TRAN=\"\"";
        let drives = parse_drives(text);
        assert_eq!(drives.len(), 2, "{drives:?}");
        assert_eq!((drives[0].kind, drives[0].disk.as_deref()), (Kind::Locked, Some("/dev/sda")));
        assert_eq!(drives[1].vault.as_deref(), Some("/dev/sda2"));
        assert_eq!(drives[1].disk.as_deref(), Some("/dev/sda"));
    }

    #[test]
    fn network_folders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sftp:host=example.org,user=me")).unwrap();
        std::fs::create_dir(dir.path().join("smb-share:server=nas,share=my%20films")).unwrap();
        let mounts = "me@host:/srv /home/u/my\\040srv fuse.sshfs rw 0 0\n/dev/sda1 / ext4 rw 0 0\n";
        let names: Vec<_> = network_drives(mounts, dir.path()).into_iter().map(|d| d.name).collect();
        assert_eq!(names, ["me@example.org", "me@host:/srv", "my films on nas"]);
        assert_eq!(server_address("me:secret@host/a/b").unwrap(), "sftp://me@host/a/b");
        assert_eq!(server_address("SMB://nas/films").unwrap(), "smb://nas/films");
        assert!(server_address("  ").is_none());
    }

    #[test]
    fn server_questions() {
        let login = Login { user: "me".into(), password: "x".into(), trust: false };
        let mut asked = Vec::new();
        let mut ask = |text: &str| answer(text, &login, &mut asked);
        assert_eq!(ask("Enter password for x\nUser [root]: "), Ok(Some("me".into())));
        assert_eq!(ask("Password: "), Ok(Some("x".into())));
        assert_eq!(ask("working"), Ok(None));
        assert_eq!(ask("Password: "), Err(Refused::Login));
        let unknown = ask("Cannot verify\nKey is ab:cd\n[1] Log In Anyway\n[2] Cancel Login\nChoice: ");
        assert_eq!(unknown, Err(Refused::Unknown("Cannot verify\nKey is ab:cd".into())));
    }

    #[test]
    fn spaces() {
        let space = space(Path::new("/")).unwrap();
        assert!(space.total > space.free && (0.0..=1.0).contains(&space.used()));
        assert!(super::space(Path::new("/proc")).is_none());
    }
}
