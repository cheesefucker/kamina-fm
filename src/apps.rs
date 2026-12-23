use crate::config::Command as UserCommand;
use crate::places;
use std::collections::HashSet;
use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub exec: String,
    pub terminal: bool,
    pub suggested: bool,
}

/// Starts a program that outlives the file manager.
fn detach(command: &mut Command) -> Result<(), String> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let name = command.get_program().to_string_lossy().to_string();
    let mut child = command.spawn().map_err(|e| format!("{name}: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub fn open(path: &Path) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    let dir = path.parent().unwrap_or(Path::new("/"));
    detach(Command::new("xdg-open").arg(path).current_dir(dir))
}

/// The program itself. After an update the running one is gone, and the new one has its name.
pub fn own_path() -> PathBuf {
    let path = std::env::current_exe().unwrap_or_else(|_| "kamina".into());
    match path.to_string_lossy().strip_suffix(" (deleted)") {
        Some(name) => name.into(),
        None => path,
    }
}

pub fn own_window(args: Vec<OsString>) -> Result<(), String> {
    detach(Command::new(own_path()).args(args))
}

pub fn new_window(path: Option<&Path>) -> Result<(), String> {
    own_window(path.map(OsString::from).into_iter().collect())
}

fn in_path(name: &str) -> bool {
    if name.contains('/') {
        return Path::new(name).exists();
    }
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

fn terminal_command(setting: &str) -> Option<Vec<String>> {
    let split = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
    if setting != "auto" && !setting.trim().is_empty() {
        return Some(split(setting));
    }
    if let Ok(own) = std::env::var("TERMINAL")
        && let Some(first) = own.split_whitespace().next()
        && in_path(first)
    {
        return Some(split(&own));
    }
    [
        "xdg-terminal-exec", "kitty", "ghostty", "alacritty", "foot", "wezterm", "konsole",
        "gnome-terminal", "ptyxis", "xfce4-terminal", "xterm",
    ]
    .iter()
    .find(|t| in_path(t))
    .map(|t| vec![t.to_string()])
}

pub fn terminal(setting: &str, dir: &Path) -> Result<(), String> {
    let parts = terminal_command(setting)
        .ok_or(crate::t!("No terminal found. Set `terminal` in config.toml"))?;
    let text = dir.to_string_lossy();
    let mut command = Command::new(&parts[0]);
    command.args(parts[1..].iter().map(|p| p.replace("{dir}", &text)));
    detach(command.current_dir(dir).env("PWD", dir))
}

fn quote(path: &Path) -> OsString {
    let mut out = OsString::from("'");
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let mut bytes = Vec::new();
    for &b in path.as_os_str().as_bytes() {
        if b == b'\'' {
            bytes.extend_from_slice(b"'\\''");
        } else {
            bytes.push(b);
        }
    }
    out.push(OsString::from_vec(bytes));
    out.push("'");
    out
}

/// Fills in the placeholders in one pass, so file names are never read as placeholders.
fn fill(template: &str, dir: &Path, files: &[PathBuf]) -> OsString {
    let mut out = OsString::new();
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        out.push(&rest[..at]);
        rest = &rest[at..];
        if let Some(tail) = rest.strip_prefix("{dir}") {
            out.push(quote(dir));
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("{files}") {
            for (index, file) in files.iter().enumerate() {
                if index > 0 {
                    out.push(" ");
                }
                out.push(quote(file));
            }
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("{file}") {
            if let Some(file) = files.first() {
                out.push(quote(file));
            }
            rest = tail;
        } else {
            out.push("{");
            rest = &rest[1..];
        }
    }
    out.push(rest);
    out
}

pub fn needs_files(command: &UserCommand) -> bool {
    command.run.contains("{file}") || command.run.contains("{files}")
}

pub fn run_user(command: &UserCommand, dir: &Path, files: &[PathBuf]) -> Result<(), String> {
    let script = fill(&command.run, dir, files);
    detach(Command::new("sh").arg("-c").arg(script).current_dir(dir))
}

fn section<'a>(text: &'a str, name: &str) -> Vec<(&'a str, &'a str)> {
    let header = format!("[{name}]");
    text.lines()
        .skip_while(|l| l.trim() != header)
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect()
}

fn mime_lists() -> Vec<PathBuf> {
    let mut files = vec![places::xdg("XDG_CONFIG_HOME", ".config").join("mimeapps.list")];
    for dir in places::data_dirs() {
        files.push(dir.join("applications/mimeapps.list"));
        files.push(dir.join("applications/mimeinfo.cache"));
    }
    files
}

/// Every installed application, with the ones registered for `mime` first.
pub fn for_mime(mime: &str) -> Vec<App> {
    let mut order: Vec<String> = Vec::new();
    for file in mime_lists() {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        for name in ["Default Applications", "Added Associations", "MIME Cache"] {
            for (_, ids) in section(&text, name).iter().filter(|(k, _)| *k == mime) {
                order.extend(ids.split(';').filter(|s| !s.is_empty()).map(String::from));
            }
        }
    }
    let mut apps = Vec::new();
    let mut seen = HashSet::new();
    for dir in places::data_dirs() {
        let root = dir.join("applications");
        collect(&root, &root, &mut seen, &mut apps);
    }
    let rank = |app: &App| order.iter().position(|id| *id == app.id).unwrap_or(usize::MAX);
    for app in &mut apps {
        app.suggested = order.contains(&app.id);
    }
    apps.sort_by_cached_key(|a| (rank(a), a.name.to_lowercase()));
    apps
}

fn collect(root: &Path, dir: &Path, seen: &mut HashSet<String>, apps: &mut Vec<App>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for item in read.flatten() {
        let path = item.path();
        if item.file_type().is_ok_and(|t| t.is_dir()) {
            collect(root, &path, seen, apps);
            continue;
        }
        if path.extension().is_none_or(|e| e != "desktop") {
            continue;
        }
        let id = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('/', "-");
        if !seen.insert(id.clone()) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let fields = section(&text, "Desktop Entry");
        let get = |key: &str| fields.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        let off = |key: &str| get(key) == Some("true");
        if off("NoDisplay") || off("Hidden") || get("Type") != Some("Application") {
            continue;
        }
        if let (Some(name), Some(exec)) = (get("Name"), get("Exec")) {
            apps.push(App {
                id,
                name: name.into(),
                exec: exec.into(),
                terminal: off("Terminal"),
                suggested: false,
            });
        }
    }
}

/// Splits an Exec line by the quoting rules of the desktop entry specification.
fn split_exec(exec: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => current.extend(chars.next()),
            c if c.is_whitespace() && !quoted => {
                if started {
                    parts.push(std::mem::take(&mut current));
                }
                started = false;
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        parts.push(current);
    }
    parts
}

pub fn launch(app: &App, files: &[PathBuf], terminal: &str) -> Result<(), String> {
    let mut args: Vec<OsString> = Vec::new();
    let mut placed = false;
    let mut single = false;
    for part in split_exec(&app.exec) {
        match part.as_str() {
            "%F" | "%U" => {
                args.extend(files.iter().map(|f| f.clone().into_os_string()));
                placed = true;
            }
            "%f" | "%u" => {
                args.extend(files.first().map(|f| f.clone().into_os_string()));
                placed = true;
                single = true;
            }
            "%i" | "%c" | "%k" => {}
            _ => args.push(part.replace("%%", "%").into()),
        }
    }
    if !placed {
        args.extend(files.iter().map(|f| f.clone().into_os_string()));
    }
    if app.terminal {
        let mut full: Vec<OsString> =
            terminal_command(terminal).ok_or(crate::t!("No terminal found. Set `terminal` in config.toml"))?.into_iter().map(Into::into).collect();
        if full[0] != "xdg-terminal-exec" {
            full.push("-e".into());
        }
        full.extend(args);
        args = full;
    }
    let mut parts = args.into_iter();
    let program = parts.next().ok_or(crate::t!("The application has an empty command"))?;
    detach(Command::new(program).args(parts))?;
    if single {
        for file in files.iter().skip(1) {
            launch(app, std::slice::from_ref(file), terminal)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_lines() {
        assert_eq!(split_exec(r#"env A=1 "/opt/my app/run" --x %U"#), ["env", "A=1", "/opt/my app/run", "--x", "%U"]);
        assert_eq!(split_exec(r#"sh -c "echo \"hi\"""#), ["sh", "-c", "echo \"hi\""]);
    }

    #[test]
    fn placeholders_are_quoted_once() {
        let files = [PathBuf::from("/a/it's {dir}; rm"), PathBuf::from("/b")];
        let script = fill("x {files} in {dir} ${HOME}", Path::new("/d e"), &files);
        assert_eq!(script.to_str().unwrap(), r"x '/a/it'\''s {dir}; rm' '/b' in '/d e' ${HOME}");
        let out = Command::new("sh").arg("-c").arg(fill("printf %s {file}", Path::new("/"), &files)).output().unwrap();
        assert_eq!(out.stdout, b"/a/it's {dir}; rm");
    }
}
