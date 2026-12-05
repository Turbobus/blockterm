//! Keeping the file in shape: the size limit and redacting secrets already saved.

use super::*;

impl Store {
    /// The file's size in bytes.
    pub fn size(&self) -> Result<u64> {
        let pages: i64 = self.db.query_row("PRAGMA page_count", [], |r| r.get(0))?;
        let page: i64 = self.db.query_row("PRAGMA page_size", [], |r| r.get(0))?;
        Ok((pages * page) as u64)
    }

    /// Keeps the file under `max` bytes by dropping block outputs: those older than two weeks,
    /// largest first, then the oldest of the rest. Commands, metadata and history stay.
    /// `keep_session`'s blocks are never touched. Returns how many outputs were dropped.
    pub fn enforce_limit(
        &self,
        max: u64,
        shrink_to: u64,
        keep_session: &str,
        now: i64,
    ) -> Result<usize> {
        let size = self.size()?;
        if size <= max {
            return Ok(0);
        }
        let mut to_free = size.saturating_sub(shrink_to) as i64;
        let candidates: Vec<(i64, i64)> = {
            let mut stmt = self.db.prepare(
                "SELECT id, length(output) FROM blocks
                 WHERE output_dropped = 0 AND session_id != ?1 AND length(output) > 2
                 ORDER BY (started_at < ?2) DESC,
                          CASE WHEN started_at < ?2 THEN length(output) END DESC,
                          started_at ASC",
            )?;
            stmt.query_map(params![keep_session, now - KEEP_RECENT_MS], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        let tx = self.db.unchecked_transaction()?;
        let mut dropped = 0;
        for (id, len) in candidates {
            if to_free <= 0 {
                break;
            }
            tx.execute(
                "UPDATE blocks SET output = '[]', output_dropped = 1 WHERE id = ?1",
                [id],
            )?;
            to_free -= len;
            dropped += 1;
        }
        tx.commit()?;
        if dropped > 0 {
            self.db
                .execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
        }
        Ok(dropped)
    }

    /// Redacts secrets in everything already saved, then compacts the file so the old text is
    /// not left in free pages. Returns (history rows, blocks) changed.
    pub fn redact_all(&self) -> Result<(usize, usize)> {
        let tx = self.db.unchecked_transaction()?;
        let mut history = 0;
        {
            let mut stmt = tx.prepare("SELECT id, command FROM history")?;
            let rows: Vec<(i64, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (id, command) in rows {
                if let std::borrow::Cow::Owned(clean) = secrets::redact(&command) {
                    // A redacted twin may already exist for this source; keep one.
                    history += tx.execute(
                        "UPDATE OR REPLACE history SET command = ?2 WHERE id = ?1",
                        params![id, clean],
                    )?;
                }
            }
        }
        let mut blocks = 0;
        {
            let mut stmt = tx.prepare("SELECT id, command, output FROM blocks")?;
            let rows: Vec<(i64, String, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (id, command, output) in rows {
                let lines: Vec<StyledLine> = serde_json::from_str(&output).unwrap_or_default();
                let clean_lines = secrets::redact_lines(&lines);
                let clean_command = secrets::redact(&command);
                if clean_lines != lines || matches!(clean_command, std::borrow::Cow::Owned(_)) {
                    blocks += tx.execute(
                        "UPDATE blocks SET command = ?2, output = ?3 WHERE id = ?1",
                        params![
                            id,
                            clean_command.as_ref(),
                            serde_json::to_string(&clean_lines)?
                        ],
                    )?;
                }
            }
        }
        tx.commit()?;
        self.db
            .execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok((history, blocks))
    }
}
