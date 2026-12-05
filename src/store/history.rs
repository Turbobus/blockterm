//! History: every command run (and imported), for the ↑ search.

use super::*;

impl Store {
    /// Records a finished command for history search.
    pub fn add_history(&self, session_id: &str, block: &Block) -> Result<()> {
        let Some(id) = block.id else { return Ok(()) };
        self.db.execute(
            "INSERT OR REPLACE INTO history (command, cwd, exit_code, started_at, duration_ms, session_id, source, source_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'blockterm', ?7)",
            params![
                block.command,
                block.cwd,
                block.exit_code,
                block.started_at,
                block.finished_at.map(|f| f - block.started_at),
                session_id,
                id.to_string()
            ],
        )?;
        Ok(())
    }

    /// Distinct commands, newest first, each with its latest run.
    pub fn history(&self, filter: &HistoryFilter, limit: usize) -> Result<Vec<HistoryEntry>> {
        let (condition, value) = match filter {
            HistoryFilter::All => ("?2 = ''", String::new()),
            HistoryFilter::Session(id) => ("session_id = ?2", id.clone()),
            HistoryFilter::Directory(dir) => ("cwd = ?2", dir.clone()),
            HistoryFilter::Below(root) => ("(cwd = ?2 OR cwd LIKE ?2 || '/%')", root.clone()),
        };
        // SQLite fills bare columns from the row that has the MAX().
        let sql = format!(
            "SELECT command, MAX(started_at), exit_code, duration_ms, cwd FROM history
             WHERE {condition} GROUP BY command ORDER BY MAX(started_at) DESC LIMIT ?1"
        );
        let mut stmt = self.db.prepare(&sql)?;
        let rows = stmt
            .query_map(params![limit as i64, value], |r| {
                Ok(HistoryEntry {
                    command: r.get(0)?,
                    at: r.get(1)?,
                    exit: r.get(2)?,
                    duration_ms: r.get(3)?,
                    cwd: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Copies Atuin's history in (again: entries already imported are skipped). Returns how
    /// many were new.
    pub fn import_atuin(&self, atuin_db: &Path) -> Result<usize> {
        let source =
            Connection::open_with_flags(atuin_db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .with_context(|| format!("cannot open {}", atuin_db.display()))?;
        let mut stmt = source.prepare(
            "SELECT id, command, cwd, exit, timestamp, duration, session FROM history WHERE deleted_at IS NULL",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        let tx = self.db.unchecked_transaction()?;
        let mut added = 0;
        for row in rows {
            let (id, command, cwd, exit, ts_ns, duration_ns, session) = row?;
            // Atuin stores -1 for "unknown" exit codes and durations.
            let exit = (exit >= 0).then_some(exit);
            let duration = (duration_ns >= 0).then_some(duration_ns / 1_000_000);
            added += tx.execute(
                "INSERT OR IGNORE INTO history (command, cwd, exit_code, started_at, duration_ms, session_id, source, source_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'atuin', ?7)",
                params![secrets::redact(&command), cwd, exit, ts_ns / 1_000_000, duration, format!("atuin:{session}"), id],
            )?;
        }
        tx.commit()?;
        Ok(added)
    }

    /// Copies a zsh history file in (`: <time>:<duration>;<command>` lines, or plain ones).
    /// Commands already in the history are skipped: zsh's own times are unreliable (it stamps
    /// old lines with the time timestamps were switched on), so only new commands are worth it.
    pub fn import_zsh(&self, file: &Path) -> Result<usize> {
        let bytes =
            std::fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
        let text = String::from_utf8_lossy(&bytes);
        let tx = self.db.unchecked_transaction()?;
        let mut added = 0;
        let mut pending = String::new();
        for (n, line) in text.lines().enumerate() {
            // A line ending in a backslash continues the command on the next line.
            if let Some(rest) = line.strip_suffix('\\') {
                pending.push_str(rest);
                pending.push('\n');
                continue;
            }
            pending.push_str(line);
            let entry = std::mem::take(&mut pending);
            let (time, command) = match entry.strip_prefix(": ").and_then(|r| r.split_once(';')) {
                Some((meta, command)) => (
                    meta.split(':')
                        .next()
                        .and_then(|t| t.parse::<i64>().ok())
                        .unwrap_or(0),
                    command.to_string(),
                ),
                None => (0, entry.clone()),
            };
            if command.trim().is_empty() {
                continue;
            }
            let known: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM history WHERE command = ?1)",
                [&command],
                |r| r.get(0),
            )?;
            if known {
                continue;
            }
            added += tx.execute(
                "INSERT OR IGNORE INTO history (command, cwd, exit_code, started_at, duration_ms, session_id, source, source_id)
                 VALUES (?1, '', NULL, ?2, NULL, NULL, 'zsh', ?3)",
                params![secrets::redact(&command), time * 1000, format!("{time}:{n}")],
            )?;
        }
        tx.commit()?;
        Ok(added)
    }
}
