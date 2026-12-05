//! Saved sessions and blocks: one SQLite file, readable only by its owner.

mod blocks;
mod history;
mod maintenance;
mod sessions;
#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::blocks::Block;
use crate::secrets;
use crate::terminal::styled::StyledLine;

/// Output lines kept per block in the store.
pub const MAX_STORED_LINES: usize = 10_000;
/// Above this size, old outputs are dropped until the file is back under [`SHRINK_TO_BYTES`].
pub const MAX_STORE_BYTES: u64 = 500 * 1024 * 1024;
pub const SHRINK_TO_BYTES: u64 = 450 * 1024 * 1024;
/// Outputs older than this (two weeks) are dropped largest first; younger ones only if that is not enough.
const KEEP_RECENT_MS: i64 = 14 * 24 * 3600 * 1000;

pub struct Store {
    db: Connection,
}

/// One command in the history list: its latest run.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    pub command: String,
    /// Unix milliseconds.
    pub at: i64,
    pub exit: Option<i32>,
    pub duration_ms: Option<i64>,
    pub cwd: String,
}

/// Which commands a history search looks at.
#[derive(Clone, Debug)]
pub enum HistoryFilter {
    All,
    Session(String),
    Directory(String),
    /// A folder and everything below it (the git repository).
    Below(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionRow {
    pub id: String,
    pub cwd: String,
    pub updated_at: i64,
    pub closed: bool,
    /// The command to start again in this session after a restart (a program that was still
    /// running and asked to be resumed), and its folder.
    pub resume: Option<(Vec<String>, Option<String>)>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        let db =
            Connection::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        crate::platform::restrict_to_owner(path);
        Self::init(db)
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(db: Connection) -> Result<Self> {
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA busy_timeout = 2000;
             CREATE TABLE IF NOT EXISTS sessions (
                 id TEXT PRIMARY KEY,
                 created_at INTEGER NOT NULL,
                 updated_at INTEGER NOT NULL,
                 cwd TEXT NOT NULL,
                 closed INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS blocks (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                 command TEXT NOT NULL,
                 output TEXT NOT NULL,
                 cwd TEXT NOT NULL,
                 git_branch TEXT,
                 exit_code INTEGER,
                 started_at INTEGER NOT NULL,
                 finished_at INTEGER,
                 truncated INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS blocks_session ON blocks(session_id, id);
             CREATE TABLE IF NOT EXISTS history (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 command TEXT NOT NULL,
                 cwd TEXT NOT NULL,
                 exit_code INTEGER,
                 started_at INTEGER NOT NULL,
                 duration_ms INTEGER,
                 session_id TEXT,
                 source TEXT NOT NULL,
                 source_id TEXT NOT NULL,
                 UNIQUE (source, source_id)
             );
             CREATE INDEX IF NOT EXISTS history_time ON history(started_at DESC);
             -- Blocks from before the history table existed.
             INSERT OR IGNORE INTO history (command, cwd, exit_code, started_at, duration_ms, session_id, source, source_id)
                 SELECT command, cwd, exit_code, started_at, finished_at - started_at, session_id, 'blockterm', id
                 FROM blocks WHERE command != '(shell startup)' AND finished_at IS NOT NULL;",
        )?;
        // Added after the first release: a flag for outputs dropped to save space.
        let has_flag: bool = db
            .prepare("SELECT 1 FROM pragma_table_info('blocks') WHERE name = 'output_dropped'")?
            .exists([])?;
        if !has_flag {
            db.execute_batch(
                "ALTER TABLE blocks ADD COLUMN output_dropped INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        let has_resume: bool = db
            .prepare("SELECT 1 FROM pragma_table_info('sessions') WHERE name = 'resume_argv'")?
            .exists([])?;
        if !has_resume {
            db.execute_batch(
                "ALTER TABLE sessions ADD COLUMN resume_argv TEXT;
                 ALTER TABLE sessions ADD COLUMN resume_cwd TEXT;",
            )?;
        }
        Ok(Self { db })
    }
}
