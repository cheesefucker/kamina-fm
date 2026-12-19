//! Lets other programs use the app over D-Bus: "show in folder" and the file chooser portal.
use crate::chooser::{REQUEST, Reply, Request};
use crate::places;
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::AsyncReadExt;
use tokio::sync::Notify;
use zbus::object_server::ObjectServer;
use zbus::zvariant::{Array, OwnedObjectPath, OwnedValue, Structure, Value};

const MANAGER: &str = "org.freedesktop.FileManager1";
const PORTAL: &str = "org.freedesktop.impl.portal.desktop.kamina";

type Options = HashMap<String, OwnedValue>;
type Filter = (String, Vec<(u32, String)>);

struct Manager;

fn show(flag: Option<&str>, uris: &[String]) -> zbus::fdo::Result<()> {
    // One window for each folder, like other file managers do.
    let mut folders: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for path in uris.iter().filter_map(|u| places::from_uri(u)).map(|p| places::normalize(&p)) {
        let key = if flag.is_some() { path.parent().unwrap_or(&path).to_path_buf() } else { path.clone() };
        match folders.iter_mut().find(|f| f.0 == key) {
            Some(folder) => folder.1.push(path),
            None => folders.push((key, vec![path])),
        }
    }
    for (_, paths) in folders.into_iter().take(10) {
        let args = flag.map(OsString::from).into_iter().chain(paths.into_iter().map(OsString::from)).collect();
        crate::apps::own_window(args).map_err(zbus::fdo::Error::Failed)?;
    }
    Ok(())
}

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl Manager {
    fn show_folders(&self, uris: Vec<String>, _startup_id: String) -> zbus::fdo::Result<()> {
        show(None, &uris)
    }

    fn show_items(&self, uris: Vec<String>, _startup_id: String) -> zbus::fdo::Result<()> {
        show(Some("--select"), &uris)
    }

    fn show_item_properties(&self, uris: Vec<String>, _startup_id: String) -> zbus::fdo::Result<()> {
        show(Some("--properties"), &uris)
    }
}

/// A chooser that is open. The program that asked can take it back.
struct Open(Arc<Notify>);

#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl Open {
    fn close(&self) {
        self.0.notify_one();
    }
}

struct Portal;

#[zbus::interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl Portal {
    async fn open_file(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        handle: OwnedObjectPath,
        _app_id: String,
        _parent: String,
        title: String,
        options: Options,
    ) -> (u32, Options) {
        choose(server, handle, request(title, &options, false), &options).await
    }

    async fn save_file(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        handle: OwnedObjectPath,
        _app_id: String,
        _parent: String,
        title: String,
        options: Options,
    ) -> (u32, Options) {
        choose(server, handle, request(title, &options, true), &options).await
    }

    async fn save_files(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        handle: OwnedObjectPath,
        _app_id: String,
        _parent: String,
        title: String,
        options: Options,
    ) -> (u32, Options) {
        choose(server, handle, request(title, &options, false), &options).await
    }
}

fn get<T: TryFrom<OwnedValue>>(options: &Options, key: &str) -> Option<T> {
    options.get(key)?.try_clone().ok()?.try_into().ok()
}

/// Paths travel as bytes with a zero at the end.
fn path(bytes: Vec<u8>) -> PathBuf {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    OsString::from_vec(bytes[..end].to_vec()).into()
}

fn bytes(value: &Value) -> Option<Vec<u8>> {
    Vec::<u8>::try_from(value.try_clone().ok()?).ok()
}

fn filter(value: &Value) -> Option<Filter> {
    let Value::Structure(parts) = value else { return None };
    let [Value::Str(label), Value::Array(rules)] = parts.fields() else { return None };
    let rules = rules.iter().filter_map(|rule| {
        let Value::Structure(rule) = rule else { return None };
        match rule.fields() {
            [Value::U32(kind), Value::Str(rule)] => Some((*kind, rule.to_string())),
            _ => None,
        }
    });
    Some((label.to_string(), rules.collect()))
}

fn list<'a>(options: &'a Options, key: &str) -> Vec<&'a Value<'a>> {
    match options.get(key).map(|v| &**v) {
        Some(Value::Array(array)) => array.iter().collect(),
        _ => Vec::new(),
    }
}

fn request(title: String, options: &Options, save: bool) -> Request {
    let mut filters: Vec<Filter> = list(options, "filters").into_iter().filter_map(filter).collect();
    let current = options.get("current_filter").and_then(|v| filter(v));
    let at = current.map_or(0, |current| {
        filters.iter().position(|f| *f == current).unwrap_or_else(|| {
            filters.push(current);
            filters.len() - 1
        })
    });
    let file = options.get("current_file").and_then(|v| bytes(v)).map(path).filter(|_| save);
    let folder = options.get("current_folder").and_then(|v| bytes(v)).map(path);
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string());
    Request {
        title,
        accept: get(options, "accept_label"),
        save,
        multiple: get(options, "multiple").unwrap_or(false),
        directory: get(options, "directory").unwrap_or(false),
        folder: file.as_deref().and_then(Path::parent).map(Path::to_path_buf).or(folder),
        name: file.as_deref().and_then(name).or_else(|| get(options, "current_name")),
        files: list(options, "files").into_iter().filter_map(|v| name(&path(bytes(v)?))).collect(),
        filters,
        filter: at,
    }
}

/// Files of `names` in `folder` that do not exist yet.
fn fresh(folder: &Path, names: &[String]) -> Vec<PathBuf> {
    let mut taken = Vec::new();
    for name in names {
        let mut path = folder.join(name);
        if std::fs::symlink_metadata(&path).is_ok() || taken.contains(&path) {
            path = crate::ops::free_name(&path, false);
        }
        taken.push(path);
    }
    taken
}

async fn ask(request: &Request, stop: &Notify) -> Option<Reply> {
    let mut child = tokio::process::Command::new(crate::apps::own_path())
        .arg("--choose")
        .env(REQUEST, serde_json::to_string(request).ok()?)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take()?;
    let mut text = String::new();
    tokio::select! {
        _ = pipe.read_to_string(&mut text) => {}
        () = stop.notified() => return None,
    }
    let _ = child.wait().await;
    serde_json::from_str(text.trim()).ok()
}

async fn choose(server: &ObjectServer, handle: OwnedObjectPath, request: Request, options: &Options) -> (u32, Options) {
    let stop = Arc::new(Notify::new());
    let _ = server.at(&handle, Open(stop.clone())).await;
    let reply = ask(&request, &stop).await;
    let _ = server.remove::<Open, _>(&handle).await;
    let Some(reply) = reply.filter(|r| !r.paths.is_empty()) else { return (1, Options::new()) };
    let paths = if request.files.is_empty() { reply.paths } else { fresh(&reply.paths[0], &request.files) };
    let uris: Vec<_> = paths.iter().map(|p| places::to_uri(p)).collect();
    let mut results = Options::new();
    let mut add = |key: &str, value: Value| {
        if let Ok(value) = value.try_to_owned() {
            results.insert(key.to_string(), value);
        }
    };
    add("uris", Value::from(uris));
    add("writable", Value::from(true));
    if let Some(chosen) = request.filters.get(reply.filter) {
        add("current_filter", Value::from(Structure::from(chosen.clone())));
    }
    // Extra questions are not shown, so they keep the answers they came with.
    let answers: Vec<(String, String)> = list(options, "choices")
        .into_iter()
        .filter_map(|v| match v {
            Value::Structure(s) => match s.fields() {
                [Value::Str(id), _, _, Value::Str(first)] => Some((id.to_string(), first.to_string())),
                _ => None,
            },
            _ => None,
        })
        .collect();
    if !answers.is_empty() {
        add("choices", Value::from(Array::from(answers)));
    }
    (0, results)
}

/// Serves until the session ends.
pub fn run() -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let serve = async {
            let bus = zbus::connection::Builder::session()?
                .serve_at("/org/freedesktop/FileManager1", Manager)?
                .serve_at("/org/freedesktop/portal/desktop", Portal)?
                .build()
                .await?;
            use zbus::fdo::RequestNameFlags;
            let mut names = 0;
            for name in [MANAGER, PORTAL] {
                // Another file manager may already have the first name.
                if bus.request_name_with_flags(name, RequestNameFlags::DoNotQueue.into()).await.is_ok() {
                    names += 1;
                }
            }
            Ok::<_, zbus::Error>((bus, names))
        };
        let (bus, names) = serve.await.map_err(|e| format!("D-Bus: {e}"))?;
        if names == 0 {
            return Err("the service is already running".to_string());
        }
        // Messages end together with the session, and so does the service.
        let mut messages = std::pin::pin!(zbus::MessageStream::from(&bus));
        while let Some(Ok(_)) =
            std::future::poll_fn(|cx| zbus::export::futures_core::Stream::poll_next(messages.as_mut(), cx)).await
        {}
        Ok(())
    })
}

/// The portal settings in effect: the first file found is used alone, they are not merged.
fn portal_settings(config: &Path, dirs: &[PathBuf], desktops: &[String]) -> (PathBuf, String) {
    let mut names: Vec<_> = desktops.iter().map(|d| format!("{d}-portals.conf")).collect();
    names.push("portals.conf".into());
    let own = config.join("xdg-desktop-portal");
    for dir in std::iter::once(&own).chain(dirs) {
        for name in &names {
            if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
                return (own.join(name), text);
            }
        }
    }
    (own.join("portals.conf"), "[preferred]\ndefault=*\n".into())
}

const KEY: &str = "org.freedesktop.impl.portal.FileChooser";

fn with_chooser(text: &str, on: bool) -> String {
    let mut lines: Vec<_> =
        text.lines().filter(|l| l.split('=').next().is_none_or(|k| k.trim() != KEY)).map(String::from).collect();
    if on {
        let line = format!("{KEY}=kamina");
        match lines.iter().position(|l| l.trim() == "[preferred]") {
            Some(at) => lines.insert(at + 1, line),
            None => lines.extend(["[preferred]".into(), line]),
        }
    }
    lines.join("\n") + "\n"
}

/// Makes this the file manager and the file chooser of the user, or takes that back.
pub fn set_default(on: bool) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    let data = places::xdg("XDG_DATA_HOME", ".local/share");
    let service = data.join("dbus-1/services/kamina.FileManager1.service");
    let desktops: Vec<_> = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .filter(|d| !d.is_empty())
        .map(str::to_lowercase)
        .collect();
    let system = std::env::var("XDG_CONFIG_DIRS").ok().filter(|d| !d.is_empty()).unwrap_or("/etc/xdg".into());
    let dirs: Vec<_> = system
        .split(':')
        .chain(["/etc"])
        .map(PathBuf::from)
        .chain(places::data_dirs())
        .map(|d| d.join("xdg-desktop-portal"))
        .collect();
    let (file, settings) = portal_settings(&places::xdg("XDG_CONFIG_HOME", ".config"), &dirs, &desktops);
    if on {
        let status = std::process::Command::new("xdg-mime").args(["default", "kamina.desktop", "inode/directory"]).status();
        if !status.is_ok_and(|s| s.success()) {
            eprintln!("xdg-mime could not change the default file manager");
        }
        std::fs::create_dir_all(service.parent().unwrap_or(&data)).map_err(text)?;
        let exec = crate::apps::own_path();
        let body = format!("[D-BUS Service]\nName={MANAGER}\nExec={} --service\n", exec.display());
        std::fs::write(&service, body).map_err(text)?;
        std::fs::create_dir_all(file.parent().unwrap_or(&data)).map_err(text)?;
        std::fs::write(&file, with_chooser(&settings, true)).map_err(text)?;
        println!("Kamina now opens folders, shows downloads in their folder and chooses files.");
        println!("Changed: {} and {}", service.display(), file.display());
    } else {
        let _ = std::fs::remove_file(&service);
        if file.exists() {
            std::fs::write(&file, with_chooser(&settings, false)).map_err(text)?;
        }
        println!("Files are chosen and shown by other programs again.");
        println!("To open folders with another one: xdg-mime default NAME.desktop inode/directory");
    }
    println!("To apply it now: systemctl --user restart xdg-desktop-portal && systemctl --user reload dbus");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_settings_keep_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let (config, share) = (dir.path().join("config"), dir.path().join("share"));
        std::fs::create_dir_all(&share).unwrap();
        let desktops = ["hyprland".to_string()];
        std::fs::write(share.join("hyprland-portals.conf"), "[preferred]\ndefault=hyprland;gtk").unwrap();
        let (file, text) = portal_settings(&config, &[share.clone()], &desktops);
        assert_eq!(file, config.join("xdg-desktop-portal/hyprland-portals.conf"));
        let on = with_chooser(&text, true);
        assert_eq!(on, format!("[preferred]\n{KEY}=kamina\ndefault=hyprland;gtk\n"));
        assert_eq!(with_chooser(&on, true), on);
        assert_eq!(with_chooser(&on, false), "[preferred]\ndefault=hyprland;gtk\n");
        let (file, text) = portal_settings(&config, &[], &desktops);
        assert!(file.ends_with("portals.conf") && text.contains("default=*"));
    }

    #[test]
    fn names_for_saved_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "").unwrap();
        let names = ["a.txt".to_string(), "b.txt".into()];
        assert_eq!(fresh(dir.path(), &names), [dir.path().join("a (2).txt"), dir.path().join("b.txt")]);
    }
}
