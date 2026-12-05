//! Sessions: one per blockterm window, restorable until closed on purpose.

use super::*;

impl Store {
    pub fn create_session(&self, id: &str, cwd: &str, now: i64) -> Result<()> {
        self.db.execute(
            "INSERT INTO sessions (id, created_at, updated_at, cwd) VALUES (?1, ?2, ?2, ?3)",
            params![id, now, cwd],
        )?;
        Ok(())
    }

    pub fn session(&self, id: &str) -> Result<Option<SessionRow>> {
        Ok(self
            .db
            .query_row(
                "SELECT id, cwd, updated_at, closed, resume_argv, resume_cwd FROM sessions WHERE id = ?1",
                [id],
                session_row,
            )
            .optional()?)
    }

    /// Sessions that were not closed on purpose, newest first.
    pub fn restorable_sessions(&self) -> Result<Vec<SessionRow>> {
        let mut stmt = self.db.prepare(
            "SELECT id, cwd, updated_at, closed, resume_argv, resume_cwd FROM sessions WHERE closed = 0 ORDER BY updated_at DESC LIMIT 50",
        )?;
        let rows = stmt
            .query_map([], session_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn touch_session(&self, id: &str, cwd: &str, now: i64) -> Result<()> {
        self.db.execute(
            "UPDATE sessions SET updated_at = ?2, cwd = ?3, closed = 0 WHERE id = ?1",
            params![id, now, cwd],
        )?;
        Ok(())
    }

    /// Remembers (or with `None`, forgets) what to start again after a restart.
    pub fn set_resume(&self, id: &str, resume: Option<(&[String], Option<&str>)>) -> Result<()> {
        let (argv, cwd) = match resume {
            Some((argv, cwd)) => (Some(serde_json::to_string(argv)?), cwd),
            None => (None, None),
        };
        self.db.execute(
            "UPDATE sessions SET resume_argv = ?2, resume_cwd = ?3 WHERE id = ?1",
            params![id, argv, cwd],
        )?;
        Ok(())
    }

    pub fn close_session(&self, id: &str, now: i64) -> Result<()> {
        self.db.execute(
            "UPDATE sessions SET updated_at = ?2, closed = 1 WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }
}

pub(super) fn session_row(row: &rusqlite::Row) -> rusqlite::Result<SessionRow> {
    let argv: Option<String> = row.get(4)?;
    Ok(SessionRow {
        id: row.get(0)?,
        cwd: row.get(1)?,
        updated_at: row.get(2)?,
        closed: row.get(3)?,
        resume: argv
            .and_then(|a| serde_json::from_str::<Vec<String>>(&a).ok())
            .map(|argv| (argv, row.get(5).ok().flatten())),
    })
}
