//! Which session a blockterm window shows: a new one, a named one (`--resume`, used by Herdr
//! after a reboot), or the latest one that was not closed on purpose and is not open elsewhere.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::store::Store;

pub struct Session {
    pub id: String,
    pub cwd: String,
    /// True when blocks from an earlier run were brought back.
    pub restored: bool,
    /// What to start again once the shell is ready (a program still running when the last
    /// run ended, e.g. `claude --resume <id>`), and its folder.
    pub resume: Option<(Vec<String>, Option<String>)>,
    lock: Lock,
}

pub enum Choice {
    New,
    Resume(String),
    Latest,
}

impl Session {
    pub fn open(store: &Store, locks: &Path, choice: Choice, cwd: &str, now: i64) -> Result<Self> {
        let pick = match choice {
            Choice::New => None,
            Choice::Resume(id) => match store.session(&id)? {
                Some(row) => Some(row),
                None => bail!("no saved session {id}"),
            },
            Choice::Latest => store
                .restorable_sessions()?
                .into_iter()
                .find(|row| !Lock::held(locks, &row.id)),
        };
        if let Some(row) = pick {
            let lock = Lock::take(locks, &row.id)?;
            store.touch_session(&row.id, &row.cwd, now)?;
            return Ok(Self {
                id: row.id,
                cwd: row.cwd,
                restored: true,
                resume: row.resume,
                lock,
            });
        }
        let id = uuid::Uuid::new_v4().to_string();
        store.create_session(&id, cwd, now)?;
        Ok(Self {
            id: id.clone(),
            cwd: cwd.into(),
            restored: false,
            resume: None,
            lock: Lock::take(locks, &id)?,
        })
    }

    pub fn release(&self) {
        self.lock.release();
    }
}

/// A pid file per open session, so two windows never restore the same one.
struct Lock {
    path: PathBuf,
}

impl Lock {
    fn take(dir: &Path, id: &str) -> Result<Self> {
        if Self::held(dir, id) {
            bail!("session {id} is open in another blockterm");
        }
        fs::create_dir_all(dir)?;
        let path = dir.join(format!("{id}.pid"));
        fs::write(&path, std::process::id().to_string())?;
        Ok(Self { path })
    }

    fn held(dir: &Path, id: &str) -> bool {
        let Ok(text) = fs::read_to_string(dir.join(format!("{id}.pid"))) else {
            return false;
        };
        text.trim()
            .parse::<u32>()
            .is_ok_and(|pid| pid != std::process::id() && crate::platform::process_alive(pid))
    }

    fn release(&self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_restores_an_unclosed_session_and_new_ignores_it() {
        let store = Store::in_memory().unwrap();
        let locks = std::env::temp_dir().join(format!("blockterm-locks-{}", std::process::id()));
        let first = Session::open(&store, &locks, Choice::New, "/a", 1).unwrap();
        first.release();
        let again = Session::open(&store, &locks, Choice::Latest, "/b", 2).unwrap();
        assert_eq!(again.id, first.id);
        assert!(again.restored);
        again.release();
        let fresh = Session::open(&store, &locks, Choice::New, "/c", 3).unwrap();
        assert_ne!(fresh.id, first.id);
        fresh.release();
        let _ = fs::remove_dir_all(&locks);
    }
}
