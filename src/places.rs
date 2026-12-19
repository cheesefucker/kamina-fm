use std::path::{Path, PathBuf};
use std::process::Command;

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
        return "Home".into();
    }
    match path.file_name() {
        Some(name) => name.to_string_lossy().to_string(),
        None => "Filesystem".into(),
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

#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    pub device: String,
    pub name: String,
    pub mount: Option<PathBuf>,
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
    text.lines()
        .filter_map(|line| {
            let get = |key: &str| {
                let start = if line.starts_with(&format!("{key}=\"")) {
                    key.len() + 2
                } else {
                    line.find(&format!(" {key}=\""))? + key.len() + 3
                };
                let end = line[start..].find('"')? + start;
                Some(unescape(&line[start..end]))
            };
            let fs = get("FSTYPE")?;
            let skip = ["", "swap", "crypto_LUKS", "LVM2_member", "linux_raid_member"];
            if skip.contains(&fs.as_str()) {
                return None;
            }
            let mount = get("MOUNTPOINT").filter(|m| !m.is_empty());
            if let Some(m) = &mount
                && !["/run/media/", "/media/", "/mnt"].iter().any(|p| m.starts_with(p))
            {
                return None;
            }
            let label = get("LABEL").filter(|l| !l.is_empty());
            let size = get("SIZE").unwrap_or_default();
            Some(Drive {
                device: get("PATH")?,
                name: label.unwrap_or_else(|| format!("{size} Volume")),
                mount: mount.map(PathBuf::from),
            })
        })
        .collect()
}

pub fn drives() -> Vec<Drive> {
    Command::new("lsblk")
        .args(["-P", "-o", "PATH,LABEL,FSTYPE,MOUNTPOINT,SIZE"])
        .output()
        .map(|o| parse_drives(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

fn udisks(verb: &str, device: &str) -> Result<(), String> {
    let out = Command::new("udisksctl")
        .args([verb, "-b", device])
        .output()
        .map_err(|e| format!("udisksctl: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn mount(device: &str) -> Result<PathBuf, String> {
    udisks("mount", device)?;
    drives()
        .into_iter()
        .find(|d| d.device == device)
        .and_then(|d| d.mount)
        .ok_or_else(|| "The drive was mounted, but its folder was not found".into())
}

pub fn unmount(device: &str) -> Result<(), String> {
    udisks("unmount", device)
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
}
