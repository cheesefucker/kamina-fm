//! Follows chili-shell, which knows whether the computer is a laptop or a tablet now.
use crate::app::Message;
use iced::futures::{SinkExt, Stream, channel::mpsc};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

/// A shell that crashed is back before this, so the layout does not jump.
const PATIENCE: Duration = Duration::from_secs(8);

#[derive(serde::Deserialize)]
struct News {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    mode: serde_json::Value,
}

/// Whether a line of the shell says that the computer is a tablet. Other lines say nothing.
fn tablet(line: &str) -> Option<bool> {
    let news: News = serde_json::from_str(line).ok()?;
    (news.kind == "state").then(|| news.mode.as_str().map(|mode| mode == "tablet"))?
}

fn socket() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CHILI_SOCKET") {
        return Some(path.into());
    }
    std::env::var_os("XDG_RUNTIME_DIR").map(|dir| PathBuf::from(dir).join("chili.sock"))
}

pub fn events() -> impl Stream<Item = Message> {
    iced::stream::channel(8, async |output: mpsc::Sender<Message>| {
        if let Some(path) = socket() {
            follow(&path, output).await;
        }
    })
}

/// Tells every change of the mode, and waits for the shell without asking for it again and again.
async fn follow(path: &Path, mut output: mpsc::Sender<Message>) {
    use notify::Watcher;
    let (send, mut appeared) = tokio::sync::mpsc::unbounded_channel();
    let wanted = path.to_path_buf();
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|e| e.kind.is_create() && e.paths.contains(&wanted)) {
            let _ = send.send(());
        }
    });
    let Ok(mut watcher) = watcher else { return };
    let Some(folder) = path.parent() else { return };
    if watcher.watch(folder, notify::RecursiveMode::NonRecursive).is_err() {
        return;
    }
    let mut known = false;
    loop {
        if listen(path, &mut known, &mut output).await.is_none() {
            return;
        }
        if known {
            tokio::select! {
                news = appeared.recv() => if news.is_none() { return },
                () = tokio::time::sleep(PATIENCE) => {
                    known = false;
                    if output.send(Message::Tablet(false)).await.is_err() {
                        return;
                    }
                }
            }
        } else if appeared.recv().await.is_none() {
            return;
        }
        // The socket is there a little before somebody listens to it.
        tokio::time::sleep(Duration::from_millis(100)).await;
        while appeared.try_recv().is_ok() {}
    }
}

/// Listens until the shell goes away. Nothing when the window is gone.
async fn listen(path: &Path, known: &mut bool, output: &mut mpsc::Sender<Message>) -> Option<()> {
    let Ok(mut stream) = UnixStream::connect(path).await else { return Some(()) };
    if stream.write_all(b"{\"cmd\":\"subscribe\"}\n").await.is_err() {
        return Some(());
    }
    let mut lines = BufReader::new(stream).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if let Some(on) = tablet(&line).filter(|on| on != known) {
            *known = on;
            output.send(Message::Tablet(on)).await.ok()?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::futures::StreamExt;
    use tokio::net::UnixListener;

    #[test]
    fn lines() {
        assert_eq!(tablet(r#"{"type":"state","mode":"tablet","pen":true}"#), Some(true));
        assert_eq!(tablet(r#"{"type":"state","mode":"laptop"}"#), Some(false));
        assert_eq!(tablet(r#"{"type":"config","config":{},"mode":{"a":1}}"#), None);
        assert_eq!(tablet("nonsense"), None);
    }

    #[tokio::test]
    async fn the_mode_is_followed_across_restarts() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("chili.sock");
        let (send, mut receive) = mpsc::channel(8);
        let own = path.clone();
        let task = tokio::spawn(async move { follow(&own, send).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        // The shell starts after the window, twice.
        for on in [true, false] {
            let _ = std::fs::remove_file(&path);
            let server = UnixListener::bind(&path).unwrap();
            let (stream, _) = tokio::time::timeout(Duration::from_secs(5), server.accept()).await.unwrap().unwrap();
            let mut stream = BufReader::new(stream);
            let mut asked = String::new();
            stream.read_line(&mut asked).await.unwrap();
            assert_eq!(asked.trim(), r#"{"cmd":"subscribe"}"#);
            let mode = if on { "tablet" } else { "laptop" };
            for _ in 0..2 {
                let line = format!("{{\"type\":\"state\",\"mode\":\"{mode}\"}}\n");
                stream.write_all(line.as_bytes()).await.unwrap();
            }
            let news = tokio::time::timeout(Duration::from_secs(5), receive.next()).await.unwrap();
            assert!(matches!(news, Some(Message::Tablet(now)) if now == on), "{news:?}");
        }
        task.abort();
    }
}
