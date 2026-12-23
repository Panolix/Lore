use super::*;

use crate::vault::Vault;

impl Store {
    // --------------------------------------------------------------- stages

    pub fn begin_stage(&self, book_id: i64, stage: Stage) -> Result<()> {
        self.conn.execute(
            r#"
            INSERT INTO stage_runs (book_id, stage, status, started_at, finished_at)
            VALUES (?1, ?2, ?3, ?4, NULL)
            ON CONFLICT(book_id, stage) DO UPDATE SET
                status = excluded.status,
                started_at = excluded.started_at,
                finished_at = NULL
            "#,
            params![
                book_id,
                stage.as_str(),
                StageStatus::Running.as_str(),
                now()
            ],
        )?;
        Ok(())
    }

    pub fn finish_stage(
        &self,
        book_id: i64,
        stage: Stage,
        status: StageStatus,
        message: Option<&str>,
        tool: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            r#"
            INSERT INTO stage_runs (book_id, stage, status, tool, message, started_at, finished_at)
            VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6)
            ON CONFLICT(book_id, stage) DO UPDATE SET
                status = excluded.status,
                tool = COALESCE(excluded.tool, stage_runs.tool),
                message = excluded.message,
                finished_at = excluded.finished_at
            "#,
            params![
                book_id,
                stage.as_str(),
                status.as_str(),
                tool,
                message,
                now()
            ],
        )?;
        Ok(())
    }

    pub fn stages(&self, book_id: i64) -> Result<Vec<StageRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT stage, status, tool, message, started_at, finished_at
             FROM stage_runs WHERE book_id = ?1",
        )?;
        let rows = stmt.query_map(params![book_id], |row| {
            Ok(StageRow {
                stage: row.get::<_, String>(0)?.parse().unwrap_or(Stage::Extract),
                status: row
                    .get::<_, String>(1)?
                    .parse()
                    .unwrap_or(StageStatus::Pending),
                tool: row.get(2)?,
                message: row.get(3)?,
                started_at: row.get(4)?,
                finished_at: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // ----------------------------------------------------------------- jobs

    pub fn begin_job(&self, book_id: i64, kind: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO jobs (book_id, kind, status, progress, created_at)
             VALUES (?1, ?2, 'running', 0, ?3)",
            params![book_id, kind, now()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn set_job_progress(
        &self,
        job_id: i64,
        progress: f32,
        message: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE jobs SET progress = ?2, message = COALESCE(?3, message) WHERE id = ?1",
            params![job_id, progress.clamp(0.0, 1.0), message],
        )?;
        Ok(())
    }

    pub fn end_job(&self, job_id: i64, status: &str, message: Option<&str>) -> Result<()> {
        self.conn.execute(
            "UPDATE jobs SET status = ?2, progress = 1.0, message = COALESCE(?3, message), finished_at = ?4
             WHERE id = ?1",
            params![job_id, status, message, now()],
        )?;
        Ok(())
    }

    /// True while any ingest job or stage run is still marked running. GUI model
    /// jobs do not use `jobs`, but they do create a `stage_runs` row.
    pub fn has_running_work(&self) -> Result<bool> {
        let running: i64 = self.conn.query_row(
            "SELECT
                (SELECT COUNT(*) FROM jobs WHERE status = 'running')
              + (SELECT COUNT(*) FROM stage_runs WHERE status = 'running')",
            [],
            |row| row.get(0),
        )?;
        Ok(running > 0)
    }

    /// Recover state left behind by a crash: running jobs, running stages and books
    /// stuck in `working`. The book status is recomputed from its completed stages.
    pub fn recover_interrupted_jobs(&self) -> Result<usize> {
        let stamp = now();

        let jobs = self.conn.execute(
            "UPDATE jobs SET status = 'interrupted', finished_at = ?1 WHERE status = 'running'",
            params![stamp],
        )?;

        self.conn.execute(
            "UPDATE stage_runs
             SET status = 'failed',
                 message = COALESCE(message, 'interrupted by shutdown'),
                 finished_at = ?1
             WHERE status = 'running'",
            params![stamp],
        )?;

        self.conn.execute(
            r#"UPDATE books
               SET status = CASE
                   WHEN EXISTS (SELECT 1 FROM stage_runs s WHERE s.book_id = books.id AND s.stage = 'chunk' AND s.status = 'done') THEN 'ready'
                   WHEN EXISTS (SELECT 1 FROM stage_runs s WHERE s.book_id = books.id AND s.stage = 'extract' AND s.status = 'done') THEN 'extracted'
                   ELSE 'pending'
               END,
               updated_at = ?1
               WHERE status = 'working'"#,
            params![stamp],
        )?;

        Ok(jobs)
    }
}

/// Startup recovery: only mark jobs interrupted when no live process holds a
/// shared writer lock. A running CLI ingest holds that lock, so the desktop app
/// starting concurrently leaves its jobs alone (`Ok(0)`). The exclusive lock is
/// held for the short, database-only recovery update.
pub fn recover_interrupted_jobs_for_vault(vault: &Vault, store: &Store) -> Result<usize> {
    let Some(_exclusive) = vault.try_lock_writer_exclusive()? else {
        return Ok(0);
    };
    store.recover_interrupted_jobs()
}
