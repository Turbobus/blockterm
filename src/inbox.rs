//! Commands handed to a running blockterm from outside (`blockterm send <terminal> …`, which the
//! Herdr menu uses to reuse a session's runner). One file per Herdr terminal in the data folder;
//! the blockterm in that terminal picks it up as soon as the file appears.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use anyhow::{Result, bail};
use notify::Watcher;

use crate::event::AppEvent;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub command: String,
    /// Run it; otherwise put it in the input box to edit first.
    pub run: bool,
}

/// Queues a request for the blockterm in Herdr terminal `terminal` (its `HC_TERMINAL_ID`).
pub fn send(data_dir: &Path, terminal: &str, request: &Request) -> Result<()> {
    let path = file(data_dir, terminal)?;
    fs::create_dir_all(path.parent().unwrap_or(data_dir))?;
    let mut queued: Vec<Request> = fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    queued.push(request.clone());
    // Written whole and renamed, so the reader never sees half a file.
    let partial = path.with_extension("partial");
    fs::write(&partial, serde_json::to_string(&queued)?)?;
    fs::rename(&partial, &path)?;
    Ok(())
}

/// Tells the app when a request for this terminal arrives. The operating system reports new
/// files in the inbox folder (inotify, FSEvents, ReadDirectoryChangesW), so nothing looks in
/// between. A request already waiting is reported at once (one sent while blockterm started).
pub fn watch(data_dir: PathBuf, terminal: String, events: Sender<AppEvent>) {
    let Ok(path) = file(&data_dir, &terminal) else {
        return;
    };
    let Some(folder) = path.parent().map(Path::to_path_buf) else {
        return;
    };
    if fs::create_dir_all(&folder).is_err() {
        return;
    }
    let target = path.clone();
    let tell = events.clone();
    let watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
        let arrived = result.is_ok_and(|event| {
            !event.kind.is_remove() && !event.kind.is_access() && event.paths.contains(&target)
        });
        if arrived {
            let _ = tell.send(AppEvent::Inbox);
        }
    });
    let Ok(mut watcher) = watcher else {
        return;
    };
    if watcher
        .watch(&folder, notify::RecursiveMode::NonRecursive)
        .is_err()
    {
        return;
    }
    // The watcher stops when dropped: it lives as long as blockterm.
    std::mem::forget(watcher);
    if path.exists() {
        let _ = events.send(AppEvent::Inbox);
    }
}

/// Takes the queued requests for this terminal, oldest first.
pub fn take(data_dir: &Path, terminal: &str) -> Vec<Request> {
    let Ok(path) = file(data_dir, terminal) else {
        return Vec::new();
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let _ = fs::remove_file(&path);
    serde_json::from_str(&text).unwrap_or_default()
}

/// Terminal ids are short names (`t5k`); anything else could reach outside the folder.
fn file(data_dir: &Path, terminal: &str) -> Result<PathBuf> {
    let valid = !terminal.is_empty()
        && terminal.len() <= 64
        && terminal
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        bail!("not a terminal id: {terminal}");
    }
    Ok(data_dir.join("inbox").join(format!("{terminal}.json")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queues_in_order_and_refuses_odd_ids() {
        let dir = std::env::temp_dir().join(format!("blockterm-inbox-{}", std::process::id()));
        let run = Request {
            command: "make test".into(),
            run: true,
        };
        let edit = Request {
            command: "export TOKEN=<token>".into(),
            run: false,
        };
        send(&dir, "t5k", &run).unwrap();
        send(&dir, "t5k", &edit).unwrap();
        assert_eq!(take(&dir, "t5k"), vec![run, edit]);
        assert!(take(&dir, "t5k").is_empty(), "taken once");
        assert!(
            send(
                &dir,
                "../x",
                &Request {
                    command: "x".into(),
                    run: true
                }
            )
            .is_err()
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
