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
    Deleted,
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
        .env("GIT_NO_LAZY_FETCH", "1")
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

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub path: PathBuf,
    pub status: Status,
}

/// What a repository is in the middle of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
}

#[derive(Debug, Clone, Default)]
pub struct Commit {
    pub id: String,
    pub author: String,
    pub time: i64,
    /// Branches and tags that point here.
    pub refs: String,
    pub subject: String,
}

/// The state of the repository around the open folder.
#[derive(Debug, Clone, Default)]
pub struct Repo {
    pub root: PathBuf,
    /// The folder with the data of Git, which changes when something is committed or staged.
    pub data: PathBuf,
    /// Nothing while a commit is checked out and not a branch.
    pub branch: Option<String>,
    pub id: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub stashes: usize,
    pub doing: Option<Doing>,
    pub changes: Vec<Change>,
    pub last: Option<Commit>,
}

impl Repo {
    pub fn count(&self, status: Status) -> usize {
        self.changes.iter().filter(|c| c.status == status).count()
    }

    pub fn head(&self) -> &str {
        self.branch.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone)]
pub struct Branch {
    pub name: String,
    pub time: i64,
    pub current: bool,
    pub subject: String,
}

/// What takes longer to find out and is shown only on request.
#[derive(Debug, Clone, Default)]
pub struct Details {
    pub log: Vec<Commit>,
    pub commits: usize,
    pub branches: Vec<Branch>,
    pub remote: Option<String>,
    pub tag: Option<String>,
    /// Added and removed lines since the last commit.
    pub lines: HashMap<PathBuf, (u64, u64)>,
}

/// Reads "git status --porcelain=v2 --branch --show-stash -z".
fn parse(text: &[u8], root: &Path) -> Repo {
    let mut repo = Repo { root: root.to_path_buf(), ..Repo::default() };
    for line in text.split(|b| *b == 0).filter(|l| l.len() > 2) {
        if line[0] == b'#' {
            let line = String::from_utf8_lossy(&line[2..]).to_string();
            let (key, rest) = line.split_once(' ').unwrap_or((&line, ""));
            match key {
                "branch.oid" => repo.id = rest.chars().take(7).collect(),
                "branch.head" if rest != "(detached)" => repo.branch = Some(rest.to_string()),
                "branch.upstream" => repo.upstream = Some(rest.to_string()),
                "branch.ab" => {
                    let mut counts = rest.split(' ').map(|n| n[1.min(n.len())..].parse().unwrap_or(0));
                    repo.ahead = counts.next().unwrap_or(0);
                    repo.behind = counts.next().unwrap_or(0);
                }
                "stash" => repo.stashes = rest.parse().unwrap_or(0),
                _ => {}
            }
            continue;
        }
        // The path is the last field and may have spaces itself.
        let fields = match line[0] {
            b'1' => 9,
            b'u' => 11,
            b'?' => 2,
            _ => continue,
        };
        let Some(path) = line.splitn(fields, |b| *b == b' ').nth(fields - 1) else { continue };
        let status = match (line[0], line.get(3)) {
            (b'?', _) => Status::New,
            (b'u', _) => Status::Conflict,
            (_, Some(b'.')) => Status::Staged,
            (_, Some(b'D')) => Status::Deleted,
            _ => Status::Modified,
        };
        repo.changes.push(Change { path: root.join(OsStr::from_bytes(path)), status });
    }
    repo
}

/// The changed items directly in `dir`.
fn marks(repo: &Repo, dir: &Path) -> HashMap<PathBuf, Status> {
    let mut found = HashMap::new();
    for change in &repo.changes {
        if change.status == Status::New && dir.starts_with(&change.path) {
            // Nothing in this folder is known to Git, so everything is new.
            let items = std::fs::read_dir(dir).into_iter().flatten().flatten();
            return items.map(|item| (item.path(), Status::New)).collect();
        }
        let Some(name) = change.path.strip_prefix(dir).ok().and_then(|p| p.components().next()) else { continue };
        let path = dir.join(name);
        // A folder shows that something in it changed, not which kind of change is deepest.
        let nested = path != change.path && change.status != Status::Conflict;
        let status = if nested { Status::Modified } else { change.status };
        let old = found.entry(path).or_insert(status);
        *old = (*old).max(status);
    }
    found
}

fn doing(data: &Path) -> Option<Doing> {
    let states = [
        ("rebase-merge", Doing::Rebase),
        ("rebase-apply", Doing::Rebase),
        ("MERGE_HEAD", Doing::Merge),
        ("CHERRY_PICK_HEAD", Doing::CherryPick),
        ("REVERT_HEAD", Doing::Revert),
        ("BISECT_LOG", Doing::Bisect),
    ];
    states.into_iter().find(|(name, _)| data.join(name).exists()).map(|(_, doing)| doing)
}

fn output(command: &mut Command) -> Option<Vec<u8>> {
    command.output().ok().filter(|o| o.status.success()).map(|o| o.stdout)
}

fn line(command: &mut Command) -> Option<String> {
    let text = String::from_utf8_lossy(&output(command)?).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// The newest commits, or only those that changed `path`.
fn log(dir: &Path, count: usize, path: Option<&Path>) -> Vec<Commit> {
    let mut command = git(dir);
    command
        .args(["log", "--no-show-signature", "--no-color", "-z", "--format=%h%x1f%an%x1f%at%x1f%D%x1f%s"])
        .arg(format!("-{count}"));
    if let Some(path) = path {
        command.env("GIT_LITERAL_PATHSPECS", "1").arg("--").arg(path);
    }
    let text = output(&mut command).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .split('\0')
        .filter_map(|line| {
            let mut parts = line.trim_start_matches('\n').splitn(5, '\x1f').map(str::to_string);
            Some(Commit {
                id: parts.next().filter(|id| !id.is_empty())?,
                author: parts.next()?,
                time: parts.next()?.parse().ok()?,
                refs: parts.next()?,
                subject: parts.next()?,
            })
        })
        .collect()
}

/// The changed items directly in `dir`, by path, and the repository around it.
pub fn status(dir: &Path) -> (HashMap<PathBuf, Status>, Option<Repo>) {
    let inside = dir.ancestors().any(|d| d.join(".git").exists());
    if !inside || dir.components().any(|c| c.as_os_str() == ".git") {
        return Default::default();
    }
    let run = || {
        let folder = |flag: &str| {
            let text = output(git(dir).args(["rev-parse", flag]))?;
            let text = text.strip_suffix(b"\n").unwrap_or(&text);
            Some(PathBuf::from(OsStr::from_bytes(text)))
        };
        // Git resolves links, while the files are shown below the path that was opened.
        let up = folder("--show-cdup")?;
        let mut root = dir.to_path_buf();
        for _ in up.components() {
            root.pop();
        }
        if !root.join(".git").exists() {
            return None;
        }
        let text = output(git(dir).args(without_filters(dir)?).args([
            "status",
            "--porcelain=v2",
            "--branch",
            "--show-stash",
            "-z",
            "--no-renames",
            "--ignore-submodules=all",
            "-unormal",
        ]))?;
        let mut repo = parse(&text, &root);
        repo.data = folder("--absolute-git-dir")?;
        repo.doing = doing(&repo.data);
        repo.last = log(dir, 1, None).pop();
        Some((marks(&repo, dir), Some(repo)))
    };
    run().unwrap_or_default()
}

/// The last commit that changed a file or a folder.
pub fn last_commit(path: &Path) -> Option<Commit> {
    log(path.parent()?, 1, Some(path)).pop()
}

/// An address without the name and the password that may be in it.
fn public(address: &str) -> String {
    match address.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_once('/').map_or((rest, None), |(host, path)| (host, Some(path)));
            let host = host.rsplit('@').next().unwrap_or(host);
            path.map_or(format!("{scheme}://{host}"), |path| format!("{scheme}://{host}/{path}"))
        }
        None => address.to_string(),
    }
}

pub fn details(repo: &Repo) -> Details {
    let root = &repo.root;
    let remote = || {
        let names = line(git(root).arg("remote"))?;
        let own = repo.upstream.as_deref().unwrap_or_default();
        let name = names
            .lines()
            .find(|n| own.strip_prefix(n).is_some_and(|r| r.starts_with('/')))
            .or_else(|| names.lines().find(|n| *n == "origin"))
            .or_else(|| names.lines().next())?;
        line(git(root).args(["config", "--get", &format!("remote.{name}.url")])).map(|url| public(&url))
    };
    let format = "--format=%(refname:short)%1f%(committerdate:unix)%1f%(subject)";
    let branches = line(git(root).args(["for-each-ref", "--sort=-committerdate", "--count=50", format, "refs/heads"]))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\x1f');
            let name = parts.next()?.to_string();
            Some(Branch {
                current: repo.branch.as_ref() == Some(&name),
                name,
                time: parts.next()?.parse().ok()?,
                subject: parts.next()?.to_string(),
            })
        })
        .collect();
    let numbers = without_filters(root).and_then(|filters| {
        output(git(root).args(filters).args([
            "diff",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            "HEAD",
        ]))
    });
    let numbers = numbers.unwrap_or_default();
    let lines = numbers.split(|b| *b == 0).filter_map(|line| {
        let mut parts = line.splitn(3, |b| *b == b'\t');
        let mut number = || std::str::from_utf8(parts.next()?).ok()?.parse().ok();
        let counts = (number()?, number()?);
        Some((root.join(OsStr::from_bytes(parts.next()?)), counts))
    });
    Details {
        log: log(root, 50, None),
        commits: line(git(root).args(["rev-list", "--count", "HEAD"])).and_then(|n| n.parse().ok()).unwrap_or(0),
        branches,
        remote: remote(),
        tag: line(git(root).args(["describe", "--tags", "--abbrev=0"])),
        lines: lines.collect(),
    }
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
        run(&dir, &["config", "diff.external", &touch]);
        run(&dir, &["config", "log.showSignature", "true"]);
        run(&dir, &["config", "gpg.program", &touch]);
        let (found, repo) = status(&dir);
        let repo = repo.unwrap();
        let details = details(&repo);
        assert_eq!(found.get(&dir.join("same")), None);
        assert_eq!(found[&dir.join("changed")], Status::Modified);
        assert_eq!(found[&dir.join("staged")], Status::Staged);
        assert_eq!(found[&dir.join("new")], Status::New);
        assert_eq!(found[&dir.join("sub")], Status::Modified);
        assert_eq!(found[&dir.join("data.x")], Status::Modified);
        assert_eq!(status(&dir.join("sub")).0.len(), 1);
        assert_eq!(status(&dir.join("sub")).1.unwrap().root, dir);
        assert_eq!((repo.count(Status::New), repo.count(Status::Staged), repo.count(Status::Modified)), (2, 1, 3));
        assert_eq!(repo.last.as_ref().unwrap().subject, "x");
        assert_eq!(details.lines[&dir.join("sub/deep/file")], (1, 1));
        assert_eq!((details.log.len(), details.commits, details.branches.len()), (1, 1, 1));
        assert!(details.branches[0].current);
        assert_eq!(last_commit(&dir.join("same")).unwrap().author, "t");
        assert!(last_commit(&dir.join("new")).is_none());
        assert!(!trap.exists(), "a filter of the repository was started");
        assert!(status(temp.path()).1.is_none());
    }

    #[test]
    fn knows_branches_and_remotes() {
        let temp = tempfile::tempdir().unwrap();
        let (far, dir) = (temp.path().join("far"), temp.path().join("near"));
        fs::create_dir(&far).unwrap();
        run(&far, &["init", "-q", "-b", "main"]);
        fs::write(far.join("a b"), "1\n").unwrap();
        run(&far, &["add", "."]);
        run(&far, &["commit", "-qm", "first"]);
        run(&far, &["tag", "v1"]);
        run(temp.path(), &["clone", "-q", "far", "near"]);
        fs::write(far.join("a b"), "2\n").unwrap();
        run(&far, &["commit", "-qam", "theirs"]);
        fs::write(dir.join("a b"), "3\n").unwrap();
        run(&dir, &["commit", "-qam", "ours"]);
        run(&dir, &["fetch", "-q"]);
        fs::write(dir.join("a b"), "4\n").unwrap();
        run(&dir, &["stash", "-q"]);
        run(&dir, &["config", "remote.origin.url", "https://me:secret@host.org/x.git"]);
        let repo = status(&dir).1.unwrap();
        assert_eq!((repo.head(), repo.upstream.as_deref()), ("main", Some("origin/main")));
        assert_eq!((repo.ahead, repo.behind, repo.stashes, repo.doing), (1, 1, 1, None));
        let details = details(&repo);
        assert_eq!(details.remote.as_deref(), Some("https://host.org/x.git"));
        assert_eq!((details.tag.as_deref(), details.commits), (Some("v1"), 2));
        // A merge that stops at a conflict.
        let merge = ["-c", "user.name=t", "-c", "user.email=t@t", "merge", "-q", "origin/main"];
        Command::new("git").args(merge).current_dir(&dir).output().unwrap();
        fs::create_dir(dir.join("fresh")).unwrap();
        fs::write(dir.join("fresh/file"), "").unwrap();
        let (marks, repo) = status(&dir);
        assert_eq!(repo.unwrap().doing, Some(Doing::Merge));
        assert_eq!(marks[&dir.join("a b")], Status::Conflict);
        assert_eq!(status(&dir.join("fresh")).0[&dir.join("fresh/file")], Status::New);
        fs::remove_file(dir.join("a b")).unwrap();
        run(&dir, &["reset", "-q", "HEAD"]);
        assert_eq!(status(&dir).1.unwrap().count(Status::Deleted), 1);
        run(&dir, &["checkout", "-q", "--detach", "-f"]);
        let repo = status(&dir).1.unwrap();
        assert!(repo.branch.is_none() && repo.head() == repo.id);
    }
}
