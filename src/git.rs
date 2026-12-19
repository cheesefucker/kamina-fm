//! Marks files in Git repositories.
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    New,
    Staged,
    Modified,
    Conflict,
}

/// Looking into a folder must never run programs that its repository names.
fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .args(["-c", "core.fsmonitor=false", "-c", "safe.bareRepository=explicit"])
        .current_dir(dir)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// Switches off the filters set by the repository itself, which Git would start to compare files.
fn without_filters(dir: &Path) -> Option<Vec<String>> {
    let out = git(dir)
        .args(["config", "--show-scope", "--name-only", "-z", "--get-regexp", r"^filter\."])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let parts: Vec<_> = text.split('\0').filter(|p| !p.is_empty()).collect();
    let mut args = Vec::new();
    for pair in parts.chunks_exact(2) {
        if !["system", "global"].contains(&pair[0])
            && let Some((driver, _)) = pair[1].rsplit_once('.')
        {
            for setting in ["clean=", "process=", "required=false"] {
                args.extend(["-c".to_string(), format!("{driver}.{setting}")]);
            }
        }
    }
    Some(args)
}

fn parse(text: &[u8], prefix: &[u8]) -> HashMap<Vec<u8>, Status> {
    let mut found: HashMap<Vec<u8>, Status> = HashMap::new();
    for line in text.split(|b| *b == 0).filter(|l| l.len() > 3) {
        let Some(path) = line[3..].strip_prefix(prefix) else { continue };
        let name = path.split(|b| *b == b'/').next().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let status = match (line[0], line[1]) {
            (b'?', _) => Status::New,
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => Status::Conflict,
            (_, b' ') => Status::Staged,
            _ => Status::Modified,
        };
        // A folder shows that something in it changed, not which kind of change is deepest.
        let status = if path.len() > name.len() + 1 && status != Status::Conflict { Status::Modified } else { status };
        let old = found.entry(name.to_vec()).or_insert(status);
        *old = (*old).max(status);
    }
    found
}

/// The changed items directly in `dir`, by path.
pub fn status(dir: &Path) -> HashMap<PathBuf, Status> {
    let inside = dir.ancestors().any(|d| d.join(".git").exists());
    if !inside || dir.components().any(|c| c.as_os_str() == ".git") {
        return HashMap::new();
    }
    let run = || {
        let filters = without_filters(dir)?;
        let prefix = git(dir).args(["rev-parse", "--show-prefix"]).output().ok().filter(|o| o.status.success())?;
        let out = git(dir)
            .args(filters)
            .args(["status", "--porcelain", "-z", "--no-renames", "--ignore-submodules=all", "-unormal", "--", "."])
            .output()
            .ok()?;
        let prefix = prefix.stdout.strip_suffix(b"\n").unwrap_or(&prefix.stdout).to_vec();
        Some(parse(&out.stdout, &prefix))
    };
    run().unwrap_or_default().into_iter().map(|(name, s)| (dir.join(OsStr::from_bytes(&name)), s)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn run(dir: &Path, args: &[&str]) {
        let mut command = Command::new("git");
        command.args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]);
        assert!(command.args(args).current_dir(dir).output().unwrap().status.success(), "{args:?}");
    }

    #[test]
    fn marks_changes_and_runs_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("ж repo");
        fs::create_dir_all(dir.join("sub/deep")).unwrap();
        for file in ["same", "changed", "staged", "sub/deep/file", "data.x"] {
            fs::write(dir.join(file), "1").unwrap();
        }
        run(&dir, &["init", "-q"]);
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "x"]);
        for file in ["changed", "staged", "sub/deep/file", "new"] {
            fs::write(dir.join(file), "22").unwrap();
        }
        run(&dir, &["add", "staged"]);
        let trap = temp.path().join("trap");
        let touch = format!("touch '{}'; cat", trap.display());
        run(&dir, &["config", "filter.evil.clean", &touch]);
        run(&dir, &["config", "core.fsmonitor", &touch]);
        fs::write(dir.join(".gitattributes"), "*.x filter=evil").unwrap();
        fs::write(dir.join("data.x"), "2").unwrap();
        let found = status(&dir);
        assert_eq!(found.get(&dir.join("same")), None);
        assert_eq!(found[&dir.join("changed")], Status::Modified);
        assert_eq!(found[&dir.join("staged")], Status::Staged);
        assert_eq!(found[&dir.join("new")], Status::New);
        assert_eq!(found[&dir.join("sub")], Status::Modified);
        assert_eq!(found[&dir.join("data.x")], Status::Modified);
        assert_eq!(status(&dir.join("sub")).len(), 1);
        assert!(!trap.exists(), "a filter of the repository was started");
        assert!(status(temp.path()).is_empty());
    }
}
