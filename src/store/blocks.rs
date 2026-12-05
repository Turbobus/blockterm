//! Blocks: commands with their output, as a session shows them after a restart.

use super::*;

impl Store {
    /// Inserts a block or, when it has an id, updates it. Returns its id.
    pub fn save_block(&self, session_id: &str, block: &Block) -> Result<i64> {
        let start = block.output.len().saturating_sub(MAX_STORED_LINES);
        let truncated = block.truncated || start > 0;
        let output = serde_json::to_string(&block.output[start..])?;
        match block.id {
            Some(id) => {
                self.db.execute(
                    "UPDATE blocks SET output = ?2, exit_code = ?3, finished_at = ?4, truncated = ?5 WHERE id = ?1",
                    params![id, output, block.exit_code, block.finished_at, truncated],
                )?;
                Ok(id)
            }
            None => {
                self.db.execute(
                    "INSERT INTO blocks (session_id, command, output, cwd, git_branch, exit_code, started_at, finished_at, truncated)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        session_id,
                        block.command,
                        output,
                        block.cwd,
                        block.git_branch,
                        block.exit_code,
                        block.started_at,
                        block.finished_at,
                        truncated
                    ],
                )?;
                Ok(self.db.last_insert_rowid())
            }
        }
    }

    pub fn blocks(&self, session_id: &str) -> Result<Vec<Block>> {
        let mut stmt = self.db.prepare(
"SELECT id, command, output, cwd, git_branch, exit_code, started_at, finished_at, truncated, output_dropped
             FROM blocks WHERE session_id = ?1 ORDER BY id"
        )?;
        let rows = stmt
            .query_map([session_id], |row| {
                let output: String = row.get(2)?;
                Ok(Block {
                    id: Some(row.get(0)?),
                    command: row.get(1)?,
                    output: serde_json::from_str::<Vec<StyledLine>>(&output).unwrap_or_default(),
                    cwd: row.get(3)?,
                    git_branch: row.get(4)?,
                    exit_code: row.get(5)?,
                    started_at: row.get(6)?,
                    finished_at: row.get(7)?,
                    truncated: row.get(8)?,
                    output_dropped: row.get(9)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Removes a session's blocks (the `clear` command).
    pub fn clear_blocks(&self, session_id: &str) -> Result<()> {
        self.db
            .execute("DELETE FROM blocks WHERE session_id = ?1", [session_id])?;
        Ok(())
    }
}
