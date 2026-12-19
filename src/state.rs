//! What the app remembers between runs: visited folders, opened files, folder views and tabs.
use crate::config::{Mode, Sort};
use crate::places;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_VISITS: usize = 500;
const MAX_RECENT: usize = 200;
const MAX_VIEWS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub mode: Mode,
    pub sort: Sort,
    pub descending: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub count: f64,
    pub last: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub visits: HashMap<PathBuf, Visit>,
    pub recent: Vec<(PathBuf, i64)>,
    pub views: HashMap<PathBuf, View>,
    /// Pictures the user gave to folders. An empty name is a folder without one.
    pub icons: HashMap<PathBuf, String>,
    pub tabs: Vec<PathBuf>,
    pub active: usize,
    pub servers: Vec<String>,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub fn file() -> PathBuf {
    places::xdg("XDG_STATE_HOME", ".local/state").join("kamina/state.json")
}

impl State {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    /// Applies a change to the file as it is now, because other windows write to it too.
    pub fn change(path: &Path, act: impl FnOnce(&mut Self)) -> Self {
        use std::os::fd::AsRawFd;
        let lock = path.parent().and_then(|dir| {
            std::fs::create_dir_all(dir).ok()?;
            let file = std::fs::File::create(path.with_extension("lock")).ok()?;
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
            Some(file)
        });
        let mut state = Self::load(path);
        act(&mut state);
        state.trim();
        let temp = path.with_extension("part");
        if let Ok(data) = serde_json::to_vec(&state)
            && std::fs::write(&temp, data).is_ok()
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
            let _ = std::fs::rename(&temp, path);
        }
        drop(lock);
        state
    }

    fn trim(&mut self) {
        if self.visits.len() > MAX_VISITS {
            let time = now();
            let mut scores: Vec<_> = self.visits.iter().map(|(p, v)| (score(v, time), p.clone())).collect();
            scores.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, path) in scores.into_iter().skip(MAX_VISITS * 4 / 5) {
                self.visits.remove(&path);
            }
        }
        self.recent.truncate(MAX_RECENT);
        if self.views.len() > MAX_VIEWS {
            self.views.retain(|path, _| path.exists());
        }
    }

    /// Lets folders keep their pictures when they, or the folders around them, get another path.
    pub fn move_icons(&mut self, pairs: &[(PathBuf, PathBuf)]) {
        let icons = std::mem::take(&mut self.icons);
        self.icons = icons
            .into_iter()
            .map(|(path, icon)| {
                let moved = pairs.iter().find_map(|(from, to)| path.strip_prefix(from).ok().map(|rest| (to, rest)));
                let path = match moved {
                    Some((to, rest)) if rest.as_os_str().is_empty() => to.clone(),
                    Some((to, rest)) => to.join(rest),
                    None => path,
                };
                (path, icon)
            })
            .collect();
    }

    pub fn visit(&mut self, path: PathBuf) {
        let visit = self.visits.entry(path).or_default();
        visit.count += 1.0;
        visit.last = now();
    }

    pub fn opened(&mut self, paths: &[PathBuf]) {
        self.recent.retain(|(p, _)| !paths.contains(p));
        let time = now();
        for path in paths {
            self.recent.insert(0, (path.clone(), time));
        }
    }

    /// Visited folders, the ones used often and lately first.
    pub fn frequent(&self) -> Vec<PathBuf> {
        let time = now();
        let mut list: Vec<_> = self.visits.iter().map(|(p, v)| (score(v, time), p)).collect();
        list.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        list.into_iter().map(|(_, p)| p.clone()).collect()
    }
}

fn score(visit: &Visit, time: i64) -> f64 {
    let weight = match time - visit.last {
        ..3_600 => 4.0,
        3_600..86_400 => 2.0,
        86_400..604_800 => 0.5,
        _ => 0.25,
    };
    visit.count * weight
}

/// Folders another tool has collected, if it is installed.
pub fn zoxide() -> Vec<PathBuf> {
    std::process::Command::new("zoxide")
        .args(["query", "--list"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(PathBuf::from).collect())
        .unwrap_or_default()
}

/// Files that were opened lately, by this app and by others, with their times.
pub fn recent_files(own: &[(PathBuf, i64)]) -> Vec<(PathBuf, i64)> {
    let file = places::xdg("XDG_DATA_HOME", ".local/share").join("recently-used.xbel");
    let text = if cfg!(test) { String::new() } else { std::fs::read_to_string(file).unwrap_or_default() };
    let mut times: HashMap<PathBuf, i64> = own.iter().cloned().collect();
    for (path, time) in parse_xbel(&text) {
        let old = times.entry(path).or_insert(time);
        *old = (*old).max(time);
    }
    let mut list: Vec<_> = times.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list.truncate(MAX_RECENT);
    list
}

fn parse_xbel(text: &str) -> Vec<(PathBuf, i64)> {
    text.split("<bookmark ")
        .skip(1)
        .filter_map(|part| {
            let tag = part.split('>').next()?;
            let get = |key: &str| {
                let start = tag.find(&format!("{key}=\""))? + key.len() + 2;
                tag[start..].split('"').next()
            };
            let uri = get("href")?
                .replace("&apos;", "'")
                .replace("&quot;", "\"")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&");
            let time = ["visited", "modified"]
                .iter()
                .filter_map(|k| chrono::DateTime::parse_from_rfc3339(get(k)?).ok())
                .map(|t| t.timestamp())
                .max()?;
            Some((places::from_uri(&uri)?, time))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_add_up() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a/state.json");
        for path in ["/one", "/two", "/two"] {
            State::change(&file, |s| s.visit(path.into()));
        }
        let view = View { mode: Mode::List, sort: Sort::Modified, descending: true };
        State::change(&file, |s| {
            s.views.insert("/one".into(), view);
            s.opened(&["/a".into()]);
            s.opened(&["/b".into(), "/a".into()]);
        });
        let state = State::load(&file);
        assert_eq!(state.frequent(), [PathBuf::from("/two"), "/one".into()]);
        assert_eq!(state.views[Path::new("/one")], view);
        assert_eq!(state.recent.len(), 2);
        std::fs::write(&file, "broken").unwrap();
        assert!(State::load(&file).visits.is_empty());
    }

    #[test]
    fn reads_the_shared_list() {
        let text = r#"<xbel><bookmark href="file:///a%20b&amp;c" added="x" modified="2026-01-02T00:00:00.5Z" visited="2026-01-03T00:00:00Z">
            </bookmark><bookmark href="https://x" modified="2026-01-02T00:00:00Z"></bookmark></xbel>"#;
        assert_eq!(parse_xbel(text), [(PathBuf::from("/a b&c"), 1_767_398_400)]);
    }
}
