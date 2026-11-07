use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::error::Result;
use crate::model::{Book, BookStatus, Stage, StageStatus, now};

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS books (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    slug          TEXT NOT NULL UNIQUE,
    title         TEXT NOT NULL,
    author        TEXT,
    subject       TEXT NOT NULL DEFAULT '',
    grade         INTEGER,
    language      TEXT NOT NULL DEFAULT 'de',
    source_sha256 TEXT NOT NULL,
    page_count    INTEGER NOT NULL DEFAULT 0,
    char_count    INTEGER NOT NULL DEFAULT 0,
    status        TEXT NOT NULL DEFAULT 'pending',
    added_at      TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS stage_runs (
    book_id     INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    stage       TEXT NOT NULL,
    status      TEXT NOT NULL DEFAULT 'pending',
    tool        TEXT,
    message     TEXT,
    started_at  TEXT,
    finished_at TEXT,
    PRIMARY KEY (book_id, stage)
);

CREATE TABLE IF NOT EXISTS jobs (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    book_id     INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,
    status      TEXT NOT NULL DEFAULT 'running',
    progress    REAL NOT NULL DEFAULT 0,
    message     TEXT,
    created_at  TEXT NOT NULL,
    finished_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_jobs_book ON jobs(book_id);
"#;

const BOOK_COLS: &str = "id, slug, title, author, subject, grade, language, source_sha256, page_count, char_count, status, added_at, updated_at";

#[derive(Debug, Clone)]
pub struct StageRow {
    pub stage: Stage,
    pub status: StageStatus,
    pub tool: Option<String>,
    pub message: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub total: usize,
    pub ready: usize,
    pub working: usize,
    pub failed: usize,
}

/// SQLite-backed state. Everything here is a rebuildable cache.
pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        let store = Self {
            conn: Connection::open_in_memory()?,
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<()> {
        self.conn.execute_batch(SCHEMA)?;
        Ok(())
    }

    // ---------------------------------------------------------------- books

    pub fn upsert_book(&self, book: &Book) -> Result<i64> {
        let stamp = now();
        let id = self.conn.query_row(
            r#"
            INSERT INTO books
                (slug, title, author, subject, grade, language, source_sha256,
                 page_count, char_count, status, added_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ON CONFLICT(slug) DO UPDATE SET
                title         = excluded.title,
                author        = excluded.author,
                subject       = excluded.subject,
                grade         = excluded.grade,
                language      = excluded.language,
                source_sha256 = excluded.source_sha256,
                updated_at    = excluded.updated_at
            RETURNING id
            "#,
            params![
                book.slug,
                book.title,
                book.author,
                book.subject,
                book.grade,
                book.language,
                book.source_sha256,
                book.page_count,
                book.char_count as i64,
                book.status.as_str(),
                book.added_at,
                stamp,
            ],
            |row| row.get::<_, i64>(0),
        )?;
        Ok(id)
    }

    pub fn list_books(&self) -> Result<Vec<Book>> {
        let sql = format!("SELECT {BOOK_COLS} FROM books ORDER BY added_at DESC, id DESC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], book_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get_book(&self, id: i64) -> Result<Option<Book>> {
        let sql = format!("SELECT {BOOK_COLS} FROM books WHERE id = ?1");
        Ok(self
            .conn
            .query_row(&sql, params![id], book_from_row)
            .optional()?)
    }

    pub fn find_by_sha(&self, sha: &str) -> Result<Option<Book>> {
        let sql = format!("SELECT {BOOK_COLS} FROM books WHERE source_sha256 = ?1 LIMIT 1");
        Ok(self
            .conn
            .query_row(&sql, params![sha], book_from_row)
            .optional()?)
    }

    pub fn find_by_slug(&self, slug: &str) -> Result<Option<Book>> {
        let sql = format!("SELECT {BOOK_COLS} FROM books WHERE slug = ?1");
        Ok(self
            .conn
            .query_row(&sql, params![slug], book_from_row)
            .optional()?)
    }

    pub fn set_book_status(&self, id: i64, status: BookStatus) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, status.as_str(), now()],
        )?;
        Ok(())
    }

    pub fn set_book_extracted(&self, id: i64, pages: u32, chars: u64) -> Result<()> {
        self.conn.execute(
            r#"UPDATE books
               SET page_count = ?2, char_count = ?3, status = ?4, updated_at = ?5
               WHERE id = ?1"#,
            params![
                id,
                pages,
                chars as i64,
                BookStatus::Extracted.as_str(),
                now()
            ],
        )?;
        Ok(())
    }

    pub fn update_book_meta(
        &self,
        id: i64,
        title: &str,
        subject: &str,
        grade: Option<u8>,
        language: &str,
    ) -> Result<()> {
        self.conn.execute(
            r#"UPDATE books
               SET title = ?2, subject = ?3, grade = ?4, language = ?5, updated_at = ?6
               WHERE id = ?1"#,
            params![id, title, subject, grade, language, now()],
        )?;
        Ok(())
    }

    pub fn delete_book(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM books WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn stats(&self) -> Result<Stats> {
        let mut stats = Stats::default();
        let mut stmt = self
            .conn
            .prepare("SELECT status, COUNT(*) FROM books GROUP BY status")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize))
        })?;
        for row in rows {
            let (status, count) = row?;
            stats.total += count;
            match status.as_str() {
                "ready" => stats.ready += count,
                "working" => stats.working += count,
                "failed" => stats.failed += count,
                _ => {}
            }
        }
        Ok(stats)
    }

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

    /// Mark jobs left running by a crash as interrupted.
    pub fn recover_interrupted_jobs(&self) -> Result<usize> {
        let n = self.conn.execute(
            "UPDATE jobs SET status = 'interrupted', finished_at = ?1 WHERE status = 'running'",
            params![now()],
        )?;
        Ok(n)
    }
}

fn book_from_row(row: &Row<'_>) -> rusqlite::Result<Book> {
    Ok(Book {
        id: row.get(0)?,
        slug: row.get(1)?,
        title: row.get(2)?,
        author: row.get(3)?,
        subject: row.get(4)?,
        grade: row.get::<_, Option<i64>>(5)?.map(|g| g as u8),
        language: row.get(6)?,
        source_sha256: row.get(7)?,
        page_count: row.get::<_, i64>(8)? as u32,
        char_count: row.get::<_, i64>(9)? as u64,
        status: row.get::<_, String>(10)?.parse().unwrap_or_default(),
        added_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Book {
        Book::new(
            "mathe-6",
            "Mathematik 6",
            Some("Klett".into()),
            "mathematics",
            Some(6),
            "de",
            "abc123",
        )
    }

    #[test]
    fn upsert_is_idempotent_and_keeps_id() {
        let store = Store::open_in_memory().unwrap();
        let first = store.upsert_book(&sample()).unwrap();
        let second = store.upsert_book(&sample()).unwrap();
        assert_eq!(first, second);
        assert_eq!(store.list_books().unwrap().len(), 1);
    }

    #[test]
    fn extraction_updates_counts() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        store.set_book_extracted(id, 312, 482_001).unwrap();

        let book = store.get_book(id).unwrap().unwrap();
        assert_eq!(book.page_count, 312);
        assert_eq!(book.char_count, 482_001);
        assert_eq!(book.status, BookStatus::Extracted);
    }

    #[test]
    fn stage_lifecycle() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();

        store.begin_stage(id, Stage::Extract).unwrap();
        store
            .finish_stage(
                id,
                Stage::Extract,
                StageStatus::Done,
                Some("312 pages"),
                Some("pymupdf 1.26"),
            )
            .unwrap();

        let stages = store.stages(id).unwrap();
        assert_eq!(stages.len(), 1);
        assert_eq!(stages[0].stage, Stage::Extract);
        assert_eq!(stages[0].status, StageStatus::Done);
        assert_eq!(stages[0].tool.as_deref(), Some("pymupdf 1.26"));
    }

    #[test]
    fn stats_counts_statuses() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        store.set_book_extracted(id, 10, 100).unwrap();

        let stats = store.stats().unwrap();
        assert_eq!(stats.total, 1);
        assert_eq!(stats.ready, 0);
    }
}
