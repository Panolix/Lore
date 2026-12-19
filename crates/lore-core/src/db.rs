use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};

use crate::chunk::Chunk;
use crate::config::Extractor;
use crate::error::{CoreError, Result};
use crate::model::{Book, BookStatus, Stage, StageStatus, now};

/// Conservative dense-similarity floor for hybrid queries with no keyword hits.
/// The real English 9 book needed 0.45 to reject all six absent/nonsense queries;
/// demo relevant paraphrases scored 0.53-0.64. Keep this gate narrow so exact
/// keyword hits are never suppressed.
pub const MIN_HYBRID_DENSE_SIMILARITY: f32 = 0.45;

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -65536;
PRAGMA mmap_size = 268435456;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS books (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    slug          TEXT NOT NULL UNIQUE,
    title         TEXT NOT NULL,
    author        TEXT,
    subject       TEXT NOT NULL DEFAULT '',
    grade         INTEGER,
    grades        TEXT NOT NULL DEFAULT '',
    language      TEXT NOT NULL DEFAULT 'de',
    material_type TEXT NOT NULL DEFAULT 'book',
    tags          TEXT NOT NULL DEFAULT '[]',
    extractor     TEXT,
    source_file   TEXT NOT NULL DEFAULT 'source.pdf',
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

CREATE TABLE IF NOT EXISTS figures (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    book_id      INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    figure_id    TEXT NOT NULL UNIQUE,
    page         INTEGER NOT NULL,
    path         TEXT NOT NULL,
    width        INTEGER NOT NULL DEFAULT 0,
    height       INTEGER NOT NULL DEFAULT 0,
    caption      TEXT,
    ai_draft     TEXT,
    reviewed     INTEGER NOT NULL DEFAULT 0,
    ai_generated INTEGER NOT NULL DEFAULT 0,
    provenance   TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS chunks (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    book_id   INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    chunk_id  TEXT NOT NULL UNIQUE,
    chapter   TEXT,
    section   TEXT,
    pages     TEXT NOT NULL,
    kind      TEXT NOT NULL,
    tokens    INTEGER NOT NULL DEFAULT 0,
    text             TEXT NOT NULL,
    text_hash        TEXT NOT NULL DEFAULT '',
    printed_pages    TEXT,
    exercise_label   TEXT,
    solution_unit_id TEXT,
    pipeline_version TEXT NOT NULL DEFAULT '',
    block_ids        TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE IF NOT EXISTS embeddings (
    chunk_id  TEXT PRIMARY KEY,
    book_id   INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    model     TEXT NOT NULL,
    dim       INTEGER NOT NULL,
    vector    BLOB NOT NULL,
    text_hash TEXT NOT NULL DEFAULT ''
);

CREATE INDEX IF NOT EXISTS idx_jobs_book ON jobs(book_id);
CREATE INDEX IF NOT EXISTS idx_chunks_book ON chunks(book_id);
CREATE INDEX IF NOT EXISTS idx_figures_book ON figures(book_id);
CREATE INDEX IF NOT EXISTS idx_embeddings_book ON embeddings(book_id);
CREATE INDEX IF NOT EXISTS idx_embeddings_model ON embeddings(model);
"#;

const FTS_SCHEMA: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(
    chunk_id UNINDEXED,
    title,
    subject,
    chapter,
    section,
    text,
    tokenize = 'unicode61 remove_diacritics 2'
);
"#;

const TRIGRAM_FTS_SCHEMA: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS chunks_trigram_fts USING fts5(
    chunk_id UNINDEXED,
    title,
    subject,
    chapter,
    section,
    text,
    tokenize = 'trigram'
);
"#;

const MEDIA_FTS_SCHEMA: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS media_fts USING fts5(
    media_id UNINDEXED,
    book_id UNINDEXED,
    kind UNINDEXED,
    position UNINDEXED,
    title,
    subject,
    caption,
    description,
    tokenize = 'unicode61 remove_diacritics 2'
);
"#;

const BOOK_COLS: &str = "b.id, b.slug, b.title, b.author, b.subject, b.grade, b.language, b.source_sha256, b.page_count, b.char_count, b.status, b.added_at, b.updated_at,
    (SELECT COUNT(*) FROM chunks c WHERE c.book_id = b.id),
    (SELECT COUNT(*) FROM figures f WHERE f.book_id = b.id),
    b.material_type, b.tags";

fn json_column<T: serde::de::DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let text: String = row.get(index)?;
    serde_json::from_str(&text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn grades_csv(grades: &[u8]) -> String {
    grades
        .iter()
        .map(|grade| grade.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_grades_csv(value: &str) -> Vec<u8> {
    crate::model::normalize_grades(
        &value
            .split(',')
            .filter_map(|grade| grade.trim().parse::<u8>().ok())
            .collect::<Vec<_>>(),
    )
}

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
    pub chunks: usize,
    pub figures: usize,
    pub embeddings: usize,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct FigureRow {
    pub figure_id: String,
    pub page: u32,
    pub path: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub caption: Option<String>,
    /// The original AI text, kept when a human edits the caption.
    #[serde(default)]
    pub ai_draft: Option<String>,
    /// Prior versions, newest last.
    #[serde(default)]
    pub revisions: Vec<crate::revision::Revision>,
    #[serde(default)]
    pub reviewed: bool,
    #[serde(default)]
    pub ai_generated: bool,
    #[serde(flatten)]
    pub provenance: crate::media::SourceProvenance,
}

#[derive(Debug, Clone, Default)]
pub struct SearchFilters {
    pub book_id: Option<i64>,
    pub kind: Option<String>,
    /// None is unrestricted; Some(empty) matches no books. Applied before top-k.
    pub book_ids: Option<Vec<i64>>,
}

impl SearchFilters {
    fn book_ids_json(&self) -> Result<Option<String>> {
        self.book_ids
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(Into::into)
    }

    fn is_empty_book_set(&self) -> bool {
        self.book_ids.as_ref().is_some_and(Vec::is_empty)
    }

    fn matches(&self, book_id: i64, kind: &str) -> bool {
        self.book_id.is_none_or(|id| id == book_id)
            && self.kind.as_deref().is_none_or(|k| k == kind)
            && self
                .book_ids
                .as_ref()
                .is_none_or(|ids| ids.contains(&book_id))
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SearchHit {
    pub chunk_id: String,
    pub book_id: i64,
    pub book_slug: String,
    pub book_title: String,
    pub chapter: Option<String>,
    pub section: Option<String>,
    pub pages: String,
    pub kind: String,
    pub printed_pages: Option<String>,
    pub exercise_label: Option<String>,
    #[serde(skip_serializing)]
    pub text: String,
    pub snippet: String,
    pub score: f64,
    /// Dense cosine score for hybrid candidates. Keyword-only hits have None.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dense_score: Option<f32>,
    pub source_file: String,
    pub source_location: crate::SourceLocation,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MediaHit {
    pub media_id: String,
    pub book_id: i64,
    pub book_slug: String,
    pub book_title: String,
    pub kind: String,
    pub position: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub snippet: String,
    pub score: f64,
    pub source_file: String,
    pub source_location: crate::SourceLocation,
}

/// Chapter entry derived from indexed chunks when no PDF outline exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterOutline {
    pub chapter: String,
    pub pages: String,
    pub printed_pages: Option<String>,
}

/// Worst retained candidate first, so dense search uses O(candidate limit)
/// memory rather than retaining every vector and passage in the vault.
struct ScoredChunk {
    score: f32,
    chunk_id: String,
}

impl PartialEq for ScoredChunk {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for ScoredChunk {}
impl PartialOrd for ScoredChunk {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for ScoredChunk {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .score
            .total_cmp(&self.score)
            .then_with(|| self.chunk_id.cmp(&other.chunk_id))
    }
}

const EMBEDDINGS_QUERY: &str = r#"
    SELECT e.chunk_id, e.book_id, b.slug, b.title, c.chapter, c.section,
           c.pages, c.kind, c.printed_pages, c.exercise_label, c.text,
           {source_file} AS source_file, e.vector
    FROM embeddings e
    JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
        AND (e.text_hash = '' OR e.text_hash = c.text_hash)
    JOIN books b ON b.id = e.book_id
    WHERE e.model = ?1
      AND (?2 IS NULL OR e.book_id = ?2)
      AND (?3 IS NULL OR c.kind = ?3)
      AND (?4 IS NULL OR e.book_id IN (SELECT value FROM json_each(?4)))
"#;

const EMBEDDINGS_SCAN_QUERY: &str = r#"
    SELECT e.chunk_id, e.vector
    FROM embeddings e
    JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
        AND (e.text_hash = '' OR e.text_hash = c.text_hash)
    WHERE e.model = ?1
      AND (?2 IS NULL OR e.book_id = ?2)
      AND (?3 IS NULL OR c.kind = ?3)
      AND (?4 IS NULL OR e.book_id IN (SELECT value FROM json_each(?4)))
"#;

const VECTOR_CACHE_QUERY: &str = r#"
    SELECT e.chunk_id, e.book_id, c.kind, e.vector
    FROM embeddings e
    JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
        AND (e.text_hash = '' OR e.text_hash = c.text_hash)
    WHERE e.model = ?1
"#;

const MAX_VECTOR_CACHE_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
struct CachedVector {
    chunk_id: String,
    book_id: i64,
    kind: String,
    /// L2-normalized vector, or empty when the source vector had zero norm.
    unit_vector: Vec<f32>,
}

/// Reusable in-memory vector cache for repeated semantic/hybrid queries on the
/// same vault and embedding model. Automatically invalidates on DB writes.
#[derive(Debug, Default)]
pub struct VectorCache {
    db_path: std::path::PathBuf,
    model: String,
    dim: usize,
    signature: VectorSignature,
    entries: Vec<CachedVector>,
    populated: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct VectorSignature {
    emb_count: usize,
    max_emb_rowid: i64,
    chunk_count: usize,
    max_chunk_id: i64,
    db_stamp: (u64, u128),
    wal_stamp: (u64, u128),
}

fn path_stamp(path: &Path) -> (u64, u128) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (0, 0);
    };
    let nanos = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|dur| dur.as_nanos())
        .unwrap_or(0);
    (meta.len(), nanos)
}

fn wal_path_for(db_path: &Path) -> std::path::PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push("-wal");
    std::path::PathBuf::from(os)
}

impl VectorCache {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.model.clear();
        self.db_path.clear();
        self.dim = 0;
        self.signature = VectorSignature::default();
        self.populated = false;
    }

    fn search_semantic(
        &mut self,
        store: &Store,
        db_path: &Path,
        model: &str,
        filters: &SearchFilters,
        query: &[f32],
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        if limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let signature = store.vector_cache_signature(db_path, model)?;
        let cache_valid = self.populated
            && self.db_path == db_path
            && self.model == model
            && self.signature == signature;
        if !cache_valid {
            self.clear();
            let estimated_bytes = signature
                .emb_count
                .saturating_mul(query.len())
                .saturating_mul(std::mem::size_of::<f32>());
            if estimated_bytes > MAX_VECTOR_CACHE_BYTES {
                return store.search_semantic(model, filters, query, limit);
            }
            self.load(store, db_path, model, query.len(), signature)?;
        }
        if self.dim != query.len() {
            return store.search_semantic(model, filters, query, limit);
        }

        let query_unit = normalize_vector(query);
        let mut best: BinaryHeap<ScoredChunk> = BinaryHeap::new();
        for entry in &self.entries {
            if !filters.matches(entry.book_id, &entry.kind) {
                continue;
            }
            let score = if query_unit.is_empty() || entry.unit_vector.is_empty() {
                0.0
            } else {
                dot_product_8(&query_unit, &entry.unit_vector)
            };
            if best.len() == limit
                && let Some(worst) = best.peek()
            {
                match score.total_cmp(&worst.score) {
                    Ordering::Less => continue,
                    Ordering::Equal if entry.chunk_id >= worst.chunk_id => continue,
                    _ => {}
                }
            }
            best.push(ScoredChunk {
                score,
                chunk_id: entry.chunk_id.clone(),
            });
            if best.len() > limit {
                best.pop();
            }
        }
        store.materialize_semantic_hits(best)
    }

    fn load(
        &mut self,
        store: &Store,
        db_path: &Path,
        model: &str,
        expected_dim: usize,
        signature: VectorSignature,
    ) -> Result<()> {
        let mut stmt = store.conn.prepare(VECTOR_CACHE_QUERY)?;
        let mut rows = stmt.query(params![model])?;
        let mut entries = Vec::with_capacity(signature.emb_count);
        let expected_bytes = expected_dim.saturating_mul(4);
        while let Some(row) = rows.next()? {
            let blob = row.get_ref(3)?.as_blob().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    3,
                    rusqlite::types::Type::Blob,
                    Box::new(error),
                )
            })?;
            if blob.len() != expected_bytes {
                continue;
            }
            entries.push(CachedVector {
                chunk_id: row.get(0)?,
                book_id: row.get(1)?,
                kind: row.get(2)?,
                unit_vector: normalize_blob(blob, expected_dim),
            });
        }
        self.db_path = db_path.to_path_buf();
        self.model = model.to_string();
        self.dim = expected_dim;
        self.signature = signature;
        self.entries = entries;
        self.populated = true;
        Ok(())
    }
}

const SEMANTIC_HITS_BY_IDS_QUERY: &str = r#"
    SELECT c.chunk_id, c.book_id, b.slug, b.title, c.chapter, c.section,
           c.pages, c.kind, c.printed_pages, c.exercise_label, c.text,
           {source_file} AS source_file
    FROM chunks c
    JOIN books b ON b.id = c.book_id
    WHERE c.chunk_id IN (SELECT value FROM json_each(?1))
"#;

/// SQLite-backed state. Everything here is a rebuildable cache.
pub struct Store {
    conn: Connection,
    fts: bool,
    trigram_fts: bool,
    media_fts: bool,
    book_extractor: bool,
    book_source_file: bool,
    book_grades: bool,
    chunk_block_ids: bool,
    figure_provenance: bool,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let mut store = Self {
            conn,
            fts: false,
            trigram_fts: false,
            media_fts: false,
            book_extractor: false,
            book_source_file: false,
            book_grades: false,
            chunk_block_ids: false,
            figure_provenance: false,
        };
        store.migrate()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        let mut store = Self {
            conn: Connection::open_in_memory()?,
            fts: false,
            trigram_fts: false,
            media_fts: false,
            book_extractor: false,
            book_source_file: false,
            book_grades: false,
            chunk_block_ids: false,
            figure_provenance: false,
        };
        store.migrate()?;
        Ok(store)
    }

    /// Open an existing vault read-only. MCP must never run migrations or
    /// write to the user's library.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open_with_flags(
            path.as_ref(),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let _ = conn.execute_batch(
            "PRAGMA temp_store = MEMORY; PRAGMA cache_size = -65536; PRAGMA mmap_size = 268435456;",
        );
        let has_table = |name: &str| -> bool {
            conn.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![name],
                |row| row.get::<_, i64>(0),
            )
            .map(|count| count > 0)
            .unwrap_or(false)
        };
        let fts = has_table("chunks_fts");
        let trigram_fts = has_table("chunks_trigram_fts");
        let media_fts = has_table("media_fts");
        // An older cache must stay usable over read-only MCP without migration.
        let book_extractor = conn.prepare("SELECT extractor FROM books LIMIT 0").is_ok();
        let book_source_file = conn
            .prepare("SELECT source_file FROM books LIMIT 0")
            .is_ok();
        let book_grades = conn.prepare("SELECT grades FROM books LIMIT 0").is_ok();
        let chunk_block_ids = conn.prepare("SELECT block_ids FROM chunks LIMIT 0").is_ok();
        let figure_provenance = conn
            .prepare("SELECT provenance FROM figures LIMIT 0")
            .is_ok();
        // Columns that predate the capability flags above cannot be expressed
        // with current queries; reject those very old caches with an actionable
        // message instead of a raw SQL "no such column" error.
        for (table, column) in [
            ("books", "material_type"),
            ("books", "tags"),
            ("figures", "ai_draft"),
            ("chunks", "text_hash"),
            ("chunks", "printed_pages"),
            ("chunks", "exercise_label"),
            ("chunks", "solution_unit_id"),
            ("chunks", "pipeline_version"),
            ("embeddings", "text_hash"),
        ] {
            let exists = conn
                .prepare(&format!("SELECT {column} FROM {table} LIMIT 0"))
                .is_ok();
            if !exists {
                return Err(CoreError::msg(format!(
                    "vault cache is missing {table}.{column} from an older Lore version; run `lore rescan` before read-only access"
                )));
            }
        }
        Ok(Self {
            conn,
            fts,
            trigram_fts,
            media_fts,
            book_extractor,
            book_source_file,
            book_grades,
            chunk_block_ids,
            figure_provenance,
        })
    }

    fn migrate(&mut self) -> Result<()> {
        let user_version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        self.conn.execute_batch(SCHEMA)?;

        // Older vaults predate the AI draft column. SQLite has no
        // ADD COLUMN IF NOT EXISTS, so check first.
        let columns: Vec<String> = {
            let mut stmt = self.conn.prepare("PRAGMA table_info(figures)")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if !columns.iter().any(|column| column == "ai_draft") {
            self.conn
                .execute("ALTER TABLE figures ADD COLUMN ai_draft TEXT", [])?;
        }
        if !columns.iter().any(|column| column == "provenance") {
            self.conn.execute(
                "ALTER TABLE figures ADD COLUMN provenance TEXT NOT NULL DEFAULT '{}'",
                [],
            )?;
        }
        self.figure_provenance = true;

        // Material type and auto tags were added after the first vaults.
        let book_columns: Vec<String> = {
            let mut stmt = self.conn.prepare("PRAGMA table_info(books)")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if !book_columns.iter().any(|column| column == "material_type") {
            self.conn.execute(
                "ALTER TABLE books ADD COLUMN material_type TEXT NOT NULL DEFAULT 'book'",
                [],
            )?;
        }
        if !book_columns.iter().any(|column| column == "tags") {
            self.conn.execute(
                "ALTER TABLE books ADD COLUMN tags TEXT NOT NULL DEFAULT '[]'",
                [],
            )?;
        }
        if !book_columns.iter().any(|column| column == "extractor") {
            self.conn
                .execute("ALTER TABLE books ADD COLUMN extractor TEXT", [])?;
        }
        self.book_extractor = true;
        if !book_columns.iter().any(|column| column == "grades") {
            self.conn.execute(
                "ALTER TABLE books ADD COLUMN grades TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }
        self.book_grades = true;
        if user_version < 1 {
            self.backfill_inferred_grades()?;
            self.backfill_inferred_subjects()?;
            self.conn.pragma_update(None, "user_version", 1)?;
        }
        if !book_columns.iter().any(|column| column == "source_file") {
            self.conn.execute(
                "ALTER TABLE books ADD COLUMN source_file TEXT NOT NULL DEFAULT 'source.pdf'",
                [],
            )?;
        }
        self.book_source_file = true;

        // Content-addressed unit ids and embedding freshness hashes were added
        // after the first vaults.
        let chunk_columns: Vec<String> = {
            let mut stmt = self.conn.prepare("PRAGMA table_info(chunks)")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (column, definition) in [
            ("text_hash", "TEXT NOT NULL DEFAULT ''"),
            ("printed_pages", "TEXT"),
            ("exercise_label", "TEXT"),
            ("solution_unit_id", "TEXT"),
            ("pipeline_version", "TEXT NOT NULL DEFAULT ''"),
            ("block_ids", "TEXT NOT NULL DEFAULT '[]'"),
        ] {
            if !chunk_columns.iter().any(|existing| existing == column) {
                self.conn.execute(
                    &format!("ALTER TABLE chunks ADD COLUMN {column} {definition}"),
                    [],
                )?;
            }
        }
        self.chunk_block_ids = true;
        let embedding_columns: Vec<String> = {
            let mut stmt = self.conn.prepare("PRAGMA table_info(embeddings)")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if !embedding_columns.iter().any(|column| column == "text_hash") {
            self.conn.execute(
                "ALTER TABLE embeddings ADD COLUMN text_hash TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }

        self.fts = match self.conn.execute_batch(FTS_SCHEMA) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("warning: SQLite FTS5 is unavailable ({error}); using LIKE search");
                false
            }
        };
        self.trigram_fts = self.fts && self.conn.execute_batch(TRIGRAM_FTS_SCHEMA).is_ok();
        self.media_fts = self.fts && self.conn.execute_batch(MEDIA_FTS_SCHEMA).is_ok();

        if self.fts {
            let fts_count: i64 = self
                .conn
                .query_row("SELECT COUNT(*) FROM chunks_fts", [], |r| r.get(0))
                .unwrap_or(0);
            let chunk_count: i64 = self
                .conn
                .query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0))
                .unwrap_or(0);
            if fts_count == 0 && chunk_count > 0 {
                let _ = self.conn.execute(
                    r#"INSERT INTO chunks_fts (chunk_id, title, subject, chapter, section, text)
                       SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text
                       FROM chunks c JOIN books b ON b.id = c.book_id"#,
                    [],
                );
            }
        }
        if self.trigram_fts {
            let tri_count: i64 = self
                .conn
                .query_row("SELECT COUNT(*) FROM chunks_trigram_fts", [], |r| r.get(0))
                .unwrap_or(0);
            let chunk_count: i64 = self
                .conn
                .query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0))
                .unwrap_or(0);
            if tri_count == 0 && chunk_count > 0 {
                let _ = self.conn.execute(
                    r#"INSERT INTO chunks_trigram_fts (chunk_id, title, subject, chapter, section, text)
                       SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text
                       FROM chunks c JOIN books b ON b.id = c.book_id"#,
                    [],
                );
            }
        }
        if self.media_fts {
            let media_count: i64 = self
                .conn
                .query_row("SELECT COUNT(*) FROM media_fts", [], |r| r.get(0))
                .unwrap_or(0);
            let fig_count: i64 = self
                .conn
                .query_row("SELECT COUNT(*) FROM figures", [], |r| r.get(0))
                .unwrap_or(0);
            if media_count == 0 && fig_count > 0 {
                let _ = self.conn.execute(
                    r#"INSERT INTO media_fts (media_id, book_id, kind, position, title, subject, caption, description)
                       SELECT f.figure_id, f.book_id, 'figure', f.page, b.title, b.subject, COALESCE(f.caption, ''), ''
                       FROM figures f JOIN books b ON b.id = f.book_id
                       WHERE (f.ai_generated = 0 OR f.reviewed = 1)
                         AND COALESCE(trim(f.caption), '') <> ''"#,
                    [],
                );
            }
        }
        Ok(())
    }

    pub fn fts_enabled(&self) -> bool {
        self.fts
    }

    // ---------------------------------------------------------------- books

    pub fn upsert_book(&self, book: &Book) -> Result<i64> {
        crate::source_path(Path::new("."), &book.source_file)?;
        let source_file = if book.source_file.is_empty() {
            "source.pdf"
        } else {
            &book.source_file
        };
        let stamp = now();
        let tags = serde_json::to_string(&book.tags).unwrap_or_else(|_| "[]".to_string());
        let grades = grades_csv(&book.effective_grades());
        let id = self.conn.query_row(
            r#"
            INSERT INTO books
                (slug, title, author, subject, grade, grades, language, source_sha256,
                 page_count, char_count, status, added_at, updated_at,
                  material_type, tags, extractor, source_file)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
            ON CONFLICT(slug) DO UPDATE SET
                title         = excluded.title,
                author        = excluded.author,
                subject       = excluded.subject,
                grade         = excluded.grade,
                grades        = excluded.grades,
                language      = excluded.language,
                source_sha256 = excluded.source_sha256,
                page_count    = excluded.page_count,
                char_count    = excluded.char_count,
                material_type = excluded.material_type,
                tags          = excluded.tags,
                extractor     = excluded.extractor,
                source_file   = excluded.source_file,
                updated_at    = excluded.updated_at
            RETURNING id
            "#,
            params![
                book.slug,
                book.title,
                book.author,
                book.subject,
                book.grade,
                grades,
                book.language,
                book.source_sha256,
                book.page_count,
                book.char_count as i64,
                book.status.as_str(),
                book.added_at,
                stamp,
                book.material_type,
                tags,
                book.extractor.map(Extractor::as_str),
                source_file,
            ],
            |row| row.get::<_, i64>(0),
        )?;
        Ok(id)
    }

    pub fn list_books(&self) -> Result<Vec<Book>> {
        let columns = self.book_columns();
        let sql = format!("SELECT {columns} FROM books b ORDER BY b.added_at DESC, b.id DESC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], book_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Lightweight book-id lookup for metadata filters without computing chunk/figure counts.
    pub fn matching_book_ids(
        &self,
        subject: Option<&str>,
        grade: Option<u8>,
        material_type: Option<&str>,
    ) -> Result<Vec<i64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, subject, grade, material_type, grades FROM books")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        let mut ids = Vec::new();
        for row in rows {
            let (id, row_subject, row_grade, row_type, row_grades) = row?;
            if subject.is_none_or(|value| row_subject.eq_ignore_ascii_case(value))
                && grade.is_none_or(|value| {
                    row_grade == Some(i64::from(value))
                        || parse_grades_csv(&row_grades).contains(&value)
                })
                && material_type.is_none_or(|value| row_type.eq_ignore_ascii_case(value))
            {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    pub fn get_book(&self, id: i64) -> Result<Option<Book>> {
        let columns = self.book_columns();
        let sql = format!("SELECT {columns} FROM books b WHERE b.id = ?1");
        Ok(self
            .conn
            .query_row(&sql, params![id], book_from_row)
            .optional()?)
    }

    pub fn find_by_sha(&self, sha: &str) -> Result<Option<Book>> {
        let columns = self.book_columns();
        let sql = format!("SELECT {columns} FROM books b WHERE b.source_sha256 = ?1 LIMIT 1");
        Ok(self
            .conn
            .query_row(&sql, params![sha], book_from_row)
            .optional()?)
    }

    pub fn find_by_slug(&self, slug: &str) -> Result<Option<Book>> {
        let columns = self.book_columns();
        let sql = format!("SELECT {columns} FROM books b WHERE b.slug = ?1");
        Ok(self
            .conn
            .query_row(&sql, params![slug], book_from_row)
            .optional()?)
    }

    fn book_columns(&self) -> String {
        let extractor = if self.book_extractor {
            "b.extractor"
        } else {
            "NULL"
        };
        let grades = if self.book_grades { "b.grades" } else { "''" };
        format!(
            "{BOOK_COLS}, {extractor} AS extractor, {} AS source_file, {grades} AS grades",
            self.source_column()
        )
    }

    fn source_column(&self) -> &'static str {
        if self.book_source_file {
            "b.source_file"
        } else {
            "'source.pdf'"
        }
    }

    pub fn set_book_extractor(&self, id: i64, extractor: Option<Extractor>) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET extractor = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, extractor.map(Extractor::as_str), now()],
        )?;
        Ok(())
    }

    pub fn set_book_grades(&self, id: i64, grades: &[u8]) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET grades = ?2, updated_at = ?3 WHERE id = ?1",
            params![
                id,
                grades_csv(&crate::model::normalize_grades(grades)),
                now()
            ],
        )?;
        Ok(())
    }

    /// Upgrade vaults from the single-grade era: a title such as
    /// `Entdecken und Verstehen 9/10` is confident enough to fill `grades`.
    /// Only runs for rows that have no explicit grade list yet.
    fn backfill_inferred_grades(&self) -> Result<()> {
        let rows: Vec<(i64, String, Option<u8>)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id, title, grade FROM books WHERE grades = ''")?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<u8>>(2)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (id, title, grade) in rows {
            let mut grades = crate::model::infer_grades_from_category(&title);
            if grades.len() < 2 {
                continue;
            }
            if let Some(grade) = grade
                && !grades.contains(&grade)
            {
                grades.push(grade);
            }
            let grades = crate::model::normalize_grades(&grades);
            let primary = grades.first().copied().or(grade);
            self.conn.execute(
                "UPDATE books SET grade = ?2, grades = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, primary, grades_csv(&grades), now()],
            )?;
        }
        Ok(())
    }

    /// Fill an empty subject only when the title contains an unambiguous
    /// subject word. Unknown titles stay empty rather than being mislabelled.
    fn backfill_inferred_subjects(&self) -> Result<()> {
        let rows: Vec<(i64, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id, title FROM books WHERE subject = ''")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (id, title) in rows {
            if let Some(subject) = crate::model::infer_subject(&title) {
                self.conn.execute(
                    "UPDATE books SET subject = ?2, updated_at = ?3 WHERE id = ?1",
                    params![id, subject, now()],
                )?;
            }
        }
        Ok(())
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

    #[allow(clippy::too_many_arguments)]
    pub fn update_book_meta(
        &self,
        id: i64,
        title: &str,
        subject: &str,
        grade: Option<u8>,
        language: &str,
        material_type: &str,
        tags: &[String],
    ) -> Result<()> {
        let grades: Vec<u8> = grade.into_iter().collect();
        self.update_book_meta_with_grades(
            id,
            title,
            subject,
            grade,
            &grades,
            language,
            material_type,
            tags,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_book_meta_with_grades(
        &self,
        id: i64,
        title: &str,
        subject: &str,
        grade: Option<u8>,
        grades: &[u8],
        language: &str,
        material_type: &str,
        tags: &[String],
    ) -> Result<()> {
        let tags = serde_json::to_string(tags).unwrap_or_else(|_| "[]".to_string());
        let grades = grades_csv(&crate::model::normalize_grades(grades));
        self.conn.execute(
            r#"UPDATE books
               SET title = ?2, subject = ?3, grade = ?4, grades = ?5, language = ?6,
                   material_type = ?7, tags = ?8, updated_at = ?9
               WHERE id = ?1"#,
            params![
                id,
                title,
                subject,
                grade,
                grades,
                language,
                material_type,
                tags,
                now()
            ],
        )?;

        // `chunks_fts` copies title and subject at chunk time, so a metadata
        // edit must refresh the rows for this book immediately.
        if self.fts {
            self.conn.execute(
                "DELETE FROM chunks_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![id],
            )?;
            self.conn.execute(
                r#"INSERT INTO chunks_fts (chunk_id, title, subject, chapter, section, text)
                   SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text
                   FROM chunks c JOIN books b ON b.id = c.book_id
                   WHERE c.book_id = ?1"#,
                params![id],
            )?;
        }
        if self.trigram_fts {
            self.conn.execute(
                "DELETE FROM chunks_trigram_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![id],
            )?;
            self.conn.execute(
                r#"INSERT INTO chunks_trigram_fts (chunk_id, title, subject, chapter, section, text)
                   SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text
                   FROM chunks c JOIN books b ON b.id = c.book_id
                   WHERE c.book_id = ?1"#,
                params![id],
            )?;
        }
        if self.media_fts {
            let descriptions = self.existing_media_descriptions(id)?;
            self.sync_media_fts(id, &descriptions)?;
        }
        Ok(())
    }

    /// Replace the auto tags for one material.
    pub fn set_book_tags(&self, id: i64, tags: &[String]) -> Result<()> {
        let tags = serde_json::to_string(tags).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "UPDATE books SET tags = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, tags, now()],
        )?;
        Ok(())
    }

    /// Set the language after extraction when the user left it on auto.
    pub fn set_book_language(&self, id: i64, language: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET language = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, language, now()],
        )?;
        Ok(())
    }

    pub fn delete_book(&self, id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        if self.fts {
            tx.execute(
                "DELETE FROM chunks_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![id],
            )?;
        }
        if self.trigram_fts {
            tx.execute(
                "DELETE FROM chunks_trigram_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![id],
            )?;
        }
        if self.media_fts {
            tx.execute("DELETE FROM media_fts WHERE book_id = ?1", params![id])?;
        }
        tx.execute("DELETE FROM books WHERE id = ?1", params![id])?;
        tx.commit()?;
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

        stats.chunks = self
            .conn
            .query_row("SELECT COUNT(*) FROM chunks", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap_or(0) as usize;
        stats.figures = self
            .conn
            .query_row("SELECT COUNT(*) FROM figures", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap_or(0) as usize;
        stats.embeddings = self
            .conn
            .query_row("SELECT COUNT(*) FROM embeddings", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap_or(0) as usize;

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

    // -------------------------------------------------------------- figures

    fn figure_provenance_column(&self) -> &str {
        if self.figure_provenance {
            "provenance"
        } else {
            "'{}'"
        }
    }

    fn chunk_block_ids_column(&self) -> &str {
        if self.chunk_block_ids {
            "block_ids"
        } else {
            "'[]'"
        }
    }

    pub fn replace_figures(&self, book_id: i64, figures: &[FigureRow]) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM figures WHERE book_id = ?1", params![book_id])?;

        for figure in figures {
            tx.execute(
                r#"INSERT INTO figures
                   (book_id, figure_id, page, path, width, height, caption, ai_draft, reviewed, ai_generated, provenance)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"#,
                params![
                    book_id,
                    figure.figure_id,
                    figure.page,
                    figure.path,
                    figure.width,
                    figure.height,
                    figure.caption,
                    figure.ai_draft,
                    figure.reviewed as i32,
                    figure.ai_generated as i32,
                    serde_json::to_string(&figure.provenance)?,
                ],
            )?;
        }

        tx.commit()?;
        let descriptions = self.existing_media_descriptions(book_id)?;
        self.sync_media_fts(book_id, &descriptions)?;
        Ok(figures.len())
    }

    /// Approved description overlays already in `media_fts`. Figure caption
    /// updates and metadata edits use this so they never drop reviewed media
    /// descriptions while refreshing captions/title/subject.
    fn existing_media_descriptions(&self, book_id: i64) -> Result<Vec<crate::MediaDescription>> {
        if !self.media_fts {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT media_id, description FROM media_fts
             WHERE book_id = ?1 AND trim(description) <> ''",
        )?;
        let rows = stmt.query_map(params![book_id], |row| {
            Ok(crate::MediaDescription {
                media_id: row.get(0)?,
                text: row.get(1)?,
                reviewed: true,
                ..Default::default()
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Synchronize `media_fts` for `book_id` with trusted figure captions and
    /// approved overlay descriptions (`reviewed = true`). Unreviewed AI drafts
    /// are excluded so search never surfaces unverified captions.
    pub fn sync_media_fts(
        &self,
        book_id: i64,
        approved_descriptions: &[crate::MediaDescription],
    ) -> Result<()> {
        if !self.media_fts {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM media_fts WHERE book_id = ?1", params![book_id])?;

        let Some((title, subject)): Option<(String, String)> = tx
            .query_row(
                "SELECT title, subject FROM books WHERE id = ?1",
                params![book_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
        else {
            tx.commit()?;
            return Ok(());
        };

        let mut desc_map: HashMap<&str, &str> = HashMap::new();
        for desc in approved_descriptions {
            if desc.reviewed && !desc.text.trim().is_empty() {
                desc_map.insert(desc.media_id.as_str(), desc.text.trim());
            }
        }

        let figures: Vec<(String, u32, String)> = {
            let mut stmt = tx.prepare(
                "SELECT figure_id, page, COALESCE(caption, '')
                 FROM figures
                 WHERE book_id = ?1 AND (ai_generated = 0 OR reviewed = 1)",
            )?;
            let rows = stmt.query_map(params![book_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)? as u32,
                    row.get::<_, String>(2)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (figure_id, page, caption) in figures {
            let caption_trimmed = caption.trim();
            let description = desc_map.get(figure_id.as_str()).copied().unwrap_or("");
            if caption_trimmed.is_empty() && description.is_empty() {
                continue;
            }
            seen_ids.insert(figure_id.clone());
            tx.execute(
                "INSERT INTO media_fts (media_id, book_id, kind, position, title, subject, caption, description)
                 VALUES (?1, ?2, 'figure', ?3, ?4, ?5, ?6, ?7)",
                params![
                    figure_id,
                    book_id,
                    page as i64,
                    title,
                    subject,
                    caption_trimmed,
                    description,
                ],
            )?;
        }

        for desc in approved_descriptions {
            if !desc.reviewed || desc.text.trim().is_empty() || seen_ids.contains(&desc.media_id) {
                continue;
            }
            let figure_position: Option<i64> = tx
                .query_row(
                    "SELECT page FROM figures WHERE book_id = ?1 AND figure_id = ?2",
                    params![book_id, desc.media_id],
                    |row| row.get(0),
                )
                .optional()?;
            let (kind, position) = match figure_position {
                Some(page) => ("figure", page.max(0) as u32),
                None => parse_media_id_kind_position(&desc.media_id),
            };
            tx.execute(
                "INSERT INTO media_fts (media_id, book_id, kind, position, title, subject, caption, description)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '', ?7)",
                params![
                    desc.media_id,
                    book_id,
                    kind,
                    position as i64,
                    title,
                    subject,
                    desc.text.trim(),
                ],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    /// Store a caption for one figure. `ai_generated` marks text a model wrote.
    pub fn set_figure_caption(
        &self,
        figure_id: &str,
        caption: &str,
        ai_generated: bool,
    ) -> Result<usize> {
        let updated = self.conn.execute(
            "UPDATE figures SET caption = ?2, ai_draft = NULL, ai_generated = ?3, reviewed = 0 WHERE figure_id = ?1",
            params![figure_id, caption, ai_generated as i32],
        )?;
        self.sync_figure_media_fts(figure_id)?;
        Ok(updated)
    }

    /// Save a human-edited caption and keep the AI draft for comparison/undo.
    pub fn set_figure_edit(&self, figure_id: &str, caption: &str, ai_draft: &str) -> Result<usize> {
        let updated = self.conn.execute(
            "UPDATE figures SET caption = ?2, ai_draft = ?3, ai_generated = 0, reviewed = 1 WHERE figure_id = ?1",
            params![figure_id, caption, ai_draft],
        )?;
        self.sync_figure_media_fts(figure_id)?;
        Ok(updated)
    }

    /// Undo an edit: restore the AI draft and mark it unreviewed again.
    pub fn restore_figure_draft(&self, figure_id: &str, caption: &str) -> Result<usize> {
        let updated = self.conn.execute(
            "UPDATE figures SET caption = ?2, ai_draft = NULL, ai_generated = 1, reviewed = 0 WHERE figure_id = ?1",
            params![figure_id, caption],
        )?;
        self.sync_figure_media_fts(figure_id)?;
        Ok(updated)
    }

    /// Approve or unapprove a figure description without changing its text.
    pub fn set_figure_reviewed(&self, figure_id: &str, reviewed: bool) -> Result<usize> {
        let updated = self.conn.execute(
            "UPDATE figures SET reviewed = ?2 WHERE figure_id = ?1",
            params![figure_id, reviewed as i32],
        )?;
        self.sync_figure_media_fts(figure_id)?;
        Ok(updated)
    }

    fn sync_figure_media_fts(&self, figure_id: &str) -> Result<()> {
        if !self.media_fts {
            return Ok(());
        }
        let book_id: Option<i64> = self
            .conn
            .query_row(
                "SELECT book_id FROM figures WHERE figure_id = ?1",
                params![figure_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(book_id) = book_id {
            let descriptions = self.existing_media_descriptions(book_id)?;
            self.sync_media_fts(book_id, &descriptions)?;
        }
        Ok(())
    }

    pub fn figures(&self, book_id: i64) -> Result<Vec<FigureRow>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT figure_id, page, path, width, height, caption, ai_draft, reviewed, ai_generated, {}
             FROM figures WHERE book_id = ?1 ORDER BY page, figure_id", self.figure_provenance_column()
        ))?;
        let rows = stmt.query_map(params![book_id], |row| {
            Ok(FigureRow {
                figure_id: row.get(0)?,
                page: row.get::<_, i64>(1)? as u32,
                path: row.get(2)?,
                width: row.get::<_, i64>(3)? as u32,
                height: row.get::<_, i64>(4)? as u32,
                caption: row.get(5)?,
                ai_draft: row.get(6)?,
                revisions: Vec::new(),
                reviewed: row.get::<_, i64>(7)? != 0,
                ai_generated: row.get::<_, i64>(8)? != 0,
                provenance: json_column(row, 9)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn figure_count(&self, book_id: i64) -> Result<usize> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM figures WHERE book_id = ?1",
            params![book_id],
            |row| row.get::<_, i64>(0),
        )? as usize)
    }

    // --------------------------------------------------------------- chunks

    pub fn replace_chunks(&self, book_id: i64, chunks: &[Chunk]) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;

        if self.fts {
            tx.execute(
                "DELETE FROM chunks_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![book_id],
            )?;
        }
        if self.trigram_fts {
            tx.execute(
                "DELETE FROM chunks_trigram_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![book_id],
            )?;
        }
        // Preserve vectors across re-chunking when only metadata changed.
        // Chunk ids hash chapter/section too, so applying PDF bookmarks or
        // manual structure boundaries changes ids even though the text (and
        // therefore its embedding) is identical. Move those embeddings to the
        // new id by text_hash before pruning orphans.
        {
            let new_ids: std::collections::HashSet<&str> =
                chunks.iter().map(|chunk| chunk.chunk_id.as_str()).collect();
            let existing: std::collections::HashSet<String> = {
                let mut stmt = tx.prepare("SELECT chunk_id FROM embeddings WHERE book_id = ?1")?;
                let rows = stmt.query_map(params![book_id], |row| row.get::<_, String>(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            if !existing.is_empty() && !chunks.is_empty() {
                let old_chunks: Vec<(String, String, String)> = {
                    let mut stmt = tx.prepare(
                        "SELECT chunk_id, text, text_hash FROM chunks WHERE book_id = ?1",
                    )?;
                    let rows = stmt.query_map(params![book_id], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    })?;
                    rows.collect::<rusqlite::Result<_>>()?
                };
                let mut movable: HashMap<String, String> = HashMap::new();
                for (old_id, old_text, old_hash) in old_chunks {
                    if new_ids.contains(old_id.as_str()) || !existing.contains(&old_id) {
                        continue;
                    }
                    let hash = if old_hash.is_empty() {
                        crate::chunk::content_hash(&old_text)
                    } else {
                        old_hash
                    };
                    movable.entry(hash).or_insert(old_id);
                }
                for chunk in chunks {
                    if existing.contains(&chunk.chunk_id) {
                        continue;
                    }
                    let hash = if chunk.text_hash.is_empty() {
                        crate::chunk::content_hash(&chunk.text)
                    } else {
                        chunk.text_hash.clone()
                    };
                    if let Some(old_id) = movable.remove(&hash) {
                        tx.execute(
                            "UPDATE embeddings SET chunk_id = ?1, text_hash = ?2
                             WHERE book_id = ?3 AND chunk_id = ?4",
                            params![chunk.chunk_id, hash, book_id, old_id],
                        )?;
                    }
                }
            }
        }
        // Drop vectors for chunks that no longer exist *before* deleting the
        // chunks themselves; otherwise the NOT IN subquery is always empty.
        if chunks.is_empty() {
            tx.execute(
                "DELETE FROM embeddings WHERE book_id = ?1",
                params![book_id],
            )?;
        } else {
            let chunk_ids = serde_json::to_string(
                &chunks
                    .iter()
                    .map(|chunk| chunk.chunk_id.as_str())
                    .collect::<Vec<_>>(),
            )?;
            tx.execute(
                "DELETE FROM embeddings
                 WHERE book_id = ?1
                   AND chunk_id NOT IN (SELECT value FROM json_each(?2))",
                params![book_id, chunk_ids],
            )?;
        }
        tx.execute("DELETE FROM chunks WHERE book_id = ?1", params![book_id])?;

        for chunk in chunks {
            tx.execute(
                r#"INSERT INTO chunks
                   (book_id, chunk_id, chapter, section, pages, kind, tokens, text, text_hash,
                    printed_pages, exercise_label, solution_unit_id, pipeline_version, block_ids)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)"#,
                params![
                    book_id,
                    chunk.chunk_id,
                    chunk.chapter,
                    chunk.section,
                    chunk.pages,
                    chunk.kind,
                    chunk.tokens,
                    chunk.text,
                    chunk.text_hash,
                    chunk.printed_pages,
                    chunk.exercise_label,
                    chunk.solution_unit_id,
                    chunk.pipeline_version,
                    serde_json::to_string(&chunk.block_ids)?,
                ],
            )?;

            if self.fts {
                tx.execute(
                    r#"INSERT INTO chunks_fts (chunk_id, title, subject, chapter, section, text)
                       SELECT ?1, b.title, b.subject, ?2, ?3, ?4
                       FROM books b WHERE b.id = ?5"#,
                    params![
                        chunk.chunk_id,
                        chunk.chapter,
                        chunk.section,
                        chunk.text,
                        book_id,
                    ],
                )?;
            }
            if self.trigram_fts {
                tx.execute(
                    r#"INSERT INTO chunks_trigram_fts (chunk_id, title, subject, chapter, section, text)
                       SELECT ?1, b.title, b.subject, ?2, ?3, ?4
                       FROM books b WHERE b.id = ?5"#,
                    params![
                        chunk.chunk_id,
                        chunk.chapter,
                        chunk.section,
                        chunk.text,
                        book_id,
                    ],
                )?;
            }
        }

        tx.commit()?;
        let _ = self.conn.execute_batch("PRAGMA optimize;");
        Ok(chunks.len())
    }

    pub fn chunks(&self, book_id: i64) -> Result<Vec<Chunk>> {
        self.chunks_by_query(
            &format!(
                "SELECT chunk_id, chapter, section, pages, kind, tokens, text, text_hash,
                        printed_pages, exercise_label, solution_unit_id, pipeline_version, {}
                 FROM chunks WHERE book_id = ?1 ORDER BY id",
                self.chunk_block_ids_column()
            ),
            params![book_id],
        )
    }

    /// Return up to `window` preceding and `window` following chunks around
    /// `chunk_id` in book reading order (`ORDER BY id`), excluding `chunk_id`.
    /// Returns `None` if `chunk_id` is not in `book_id`.
    pub fn adjacent_chunks(
        &self,
        book_id: i64,
        chunk_id: &str,
        window: usize,
    ) -> Result<Option<Vec<Chunk>>> {
        let Some(target_id): Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM chunks WHERE book_id = ?1 AND chunk_id = ?2",
                params![book_id, chunk_id],
                |row| row.get(0),
            )
            .optional()?
        else {
            return Ok(None);
        };
        if window == 0 {
            return Ok(Some(Vec::new()));
        }
        let cols = self.chunk_block_ids_column();
        let mut prev = self.chunks_by_query(
            &format!(
                "SELECT chunk_id, chapter, section, pages, kind, tokens, text, text_hash,
                        printed_pages, exercise_label, solution_unit_id, pipeline_version, {cols}
                 FROM chunks WHERE book_id = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3"
            ),
            params![book_id, target_id, window as i64],
        )?;
        prev.reverse();
        let next = self.chunks_by_query(
            &format!(
                "SELECT chunk_id, chapter, section, pages, kind, tokens, text, text_hash,
                        printed_pages, exercise_label, solution_unit_id, pipeline_version, {cols}
                 FROM chunks WHERE book_id = ?1 AND id > ?2 ORDER BY id ASC LIMIT ?3"
            ),
            params![book_id, target_id, window as i64],
        )?;
        prev.extend(next);
        Ok(Some(prev))
    }

    /// Return previous and next `chunk_id` within the same `(book_id, chapter, section)`
    /// so consumers know when a passage or exercise continues across chunks/pages.
    pub fn section_neighbors(
        &self,
        book_id: i64,
        chunk_id: &str,
        chapter: Option<&str>,
        section: Option<&str>,
    ) -> Result<(Option<String>, Option<String>)> {
        let Some(target_id): Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM chunks WHERE book_id = ?1 AND chunk_id = ?2",
                params![book_id, chunk_id],
                |row| row.get(0),
            )
            .optional()?
        else {
            return Ok((None, None));
        };
        let prev = self
            .conn
            .query_row(
                "SELECT chunk_id FROM chunks
                 WHERE book_id = ?1 AND id < ?2 AND chapter IS ?3 AND section IS ?4
                 ORDER BY id DESC LIMIT 1",
                params![book_id, target_id, chapter, section],
                |row| row.get(0),
            )
            .optional()?;
        let next = self
            .conn
            .query_row(
                "SELECT chunk_id FROM chunks
                 WHERE book_id = ?1 AND id > ?2 AND chapter IS ?3 AND section IS ?4
                 ORDER BY id ASC LIMIT 1",
                params![book_id, target_id, chapter, section],
                |row| row.get(0),
            )
            .optional()?;
        Ok((prev, next))
    }

    /// Return distinct non-null chapter names in first-appearance reading order
    /// together with the first chunk's page metadata, without reading chunk text.
    pub fn distinct_chapters(&self, book_id: i64) -> Result<Vec<ChapterOutline>> {
        let mut stmt = self.conn.prepare(
            "SELECT chapter, pages, printed_pages
             FROM chunks
             WHERE id IN (
                 SELECT MIN(id)
                 FROM chunks
                 WHERE book_id = ?1 AND chapter IS NOT NULL
                 GROUP BY chapter
             )
             ORDER BY id",
        )?;
        let rows = stmt.query_map(params![book_id], |row| {
            Ok(ChapterOutline {
                chapter: row.get(0)?,
                pages: row.get(1)?,
                printed_pages: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn chunk_count(&self, book_id: i64) -> Result<usize> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM chunks WHERE book_id = ?1",
            params![book_id],
            |row| row.get::<_, i64>(0),
        )? as usize)
    }

    // ------------------------------------------------------------ embeddings

    pub fn book_embeddings_map(
        &self,
        book_id: i64,
        model: &str,
    ) -> Result<HashMap<String, (String, Vec<f32>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT chunk_id, text_hash, vector
             FROM embeddings
             WHERE book_id = ?1 AND model = ?2 AND text_hash != ''",
        )?;
        let rows = stmt.query_map(params![book_id, model], |row| {
            let chunk_id: String = row.get(0)?;
            let text_hash: String = row.get(1)?;
            let blob: Vec<u8> = row.get(2)?;
            Ok((chunk_id, (text_hash, blob_to_vector(&blob))))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (chunk_id, pair) = row?;
            map.insert(chunk_id, pair);
        }
        Ok(map)
    }

    pub fn replace_embeddings(
        &self,
        book_id: i64,
        model: &str,
        dim: u32,
        vectors: &[(String, String, Vec<f32>)],
    ) -> Result<usize> {
        let owned: std::collections::HashSet<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT chunk_id FROM chunks WHERE book_id = ?1")?;
            let rows = stmt.query_map(params![book_id], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (chunk_id, _, vector) in vectors {
            if !owned.contains(chunk_id) {
                return Err(CoreError::msg(format!(
                    "embedding chunk {chunk_id} does not belong to material {book_id}"
                )));
            }
            if vector.len() != dim as usize {
                return Err(CoreError::msg(format!(
                    "embedding dimension mismatch for {chunk_id}: {} vs {dim}",
                    vector.len()
                )));
            }
        }
        let tx = self.conn.unchecked_transaction()?;
        // `embeddings.chunk_id` is globally unique, so a material keeps vectors
        // for one embedding model at a time.
        tx.execute(
            "DELETE FROM embeddings WHERE book_id = ?1",
            params![book_id],
        )?;

        for (chunk_id, text_hash, vector) in vectors {
            tx.execute(
                "INSERT INTO embeddings (chunk_id, book_id, model, dim, vector, text_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    chunk_id,
                    book_id,
                    model,
                    dim,
                    vector_to_blob(vector),
                    text_hash
                ],
            )?;
        }

        tx.commit()?;
        let _ = self.conn.execute_batch("PRAGMA optimize;");
        Ok(vectors.len())
    }

    /// Drop vectors whose chunk no longer exists. Returns the number removed.
    pub fn prune_embeddings(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM embeddings
             WHERE chunk_id NOT IN (SELECT chunk_id FROM chunks)",
            [],
        )?)
    }

    pub fn orphan_embedding_count(&self) -> Result<usize> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM embeddings
             WHERE chunk_id NOT IN (SELECT chunk_id FROM chunks)",
            [],
            |row| row.get::<_, i64>(0),
        )? as usize)
    }

    pub fn vacuum(&self) -> Result<()> {
        self.conn.execute_batch("VACUUM")?;
        Ok(())
    }

    pub fn embedding_count(&self, book_id: i64) -> Result<usize> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM embeddings WHERE book_id = ?1",
            params![book_id],
            |row| row.get::<_, i64>(0),
        )? as usize)
    }

    /// Current vectors in the selected model space, never vectors from another
    /// model or units whose text changed after embedding.
    pub fn model_embedding_count(&self, model: &str) -> Result<usize> {
        self.scoped_model_embedding_count(model, &SearchFilters::default())
    }

    pub fn scoped_model_embedding_count(
        &self,
        model: &str,
        filters: &SearchFilters,
    ) -> Result<usize> {
        if filters.is_empty_book_set() {
            return Ok(0);
        }
        Ok(self.conn.query_row("SELECT COUNT(*) FROM embeddings e JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id WHERE e.model = ?1 AND e.text_hash = c.text_hash AND (?2 IS NULL OR e.book_id = ?2) AND (?3 IS NULL OR c.kind = ?3) AND (?4 IS NULL OR e.book_id IN (SELECT value FROM json_each(?4)))", params![model, filters.book_id, filters.kind, filters.book_ids_json()?], |row| row.get::<_, i64>(0))? as usize)
    }

    fn vector_cache_signature(&self, db_path: &Path, model: &str) -> Result<VectorSignature> {
        let (emb_count, max_emb_rowid, chunk_count, max_chunk_id) = self.conn.query_row(
            "SELECT
                (SELECT COUNT(*) FROM embeddings WHERE model = ?1),
                (SELECT COALESCE(MAX(rowid), 0) FROM embeddings WHERE model = ?1),
                (SELECT COUNT(*) FROM chunks),
                (SELECT COALESCE(MAX(id), 0) FROM chunks)",
            params![model],
            |row| {
                Ok((
                    row.get::<_, i64>(0)? as usize,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)? as usize,
                    row.get::<_, i64>(3)?,
                ))
            },
        )?;
        Ok(VectorSignature {
            emb_count,
            max_emb_rowid,
            chunk_count,
            max_chunk_id,
            db_stamp: path_stamp(db_path),
            wal_stamp: path_stamp(&wal_path_for(db_path)),
        })
    }

    pub fn embeddings_for_model(
        &self,
        model: &str,
        filters: &SearchFilters,
    ) -> Result<Vec<(SearchHit, Vec<f32>)>> {
        let sql = EMBEDDINGS_QUERY.replace("{source_file}", self.source_column());
        let mut stmt = self.conn.prepare(&sql)?;

        let rows = stmt.query_map(
            params![
                model,
                filters.book_id,
                filters.kind,
                filters.book_ids_json()?
            ],
            |row| {
                let blob: Vec<u8> = row.get(12)?;
                Ok((semantic_hit_from_row(row)?, blob_to_vector(&blob)))
            },
        )?;

        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    fn search_semantic(
        &self,
        model: &str,
        filters: &SearchFilters,
        query: &[f32],
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        if limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let norm_a_sq: f32 = query.iter().map(|v| v * v).sum();
        // Pass 1: scan only (chunk_id, vector) to avoid reading chunk text/metadata
        // for rows that do not make the top-K heap.
        let mut stmt = self.conn.prepare(EMBEDDINGS_SCAN_QUERY)?;
        let mut rows = stmt.query(params![
            model,
            filters.book_id,
            filters.kind,
            filters.book_ids_json()?
        ])?;
        let mut best: BinaryHeap<ScoredChunk> = BinaryHeap::new();
        while let Some(row) = rows.next()? {
            // Borrow SQLite's current row. No owned BLOB or decoded Vec<f32>.
            let blob = row.get_ref(1)?.as_blob().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Blob,
                    Box::new(error),
                )
            })?;
            if blob.len() != query.len().saturating_mul(4) {
                continue;
            }
            let score = cosine_blob(query, norm_a_sq, blob);
            if best.len() == limit
                && let Some(worst) = best.peek()
            {
                match score.total_cmp(&worst.score) {
                    Ordering::Less => continue,
                    Ordering::Equal => {
                        let id = row.get_ref(0)?.as_str().map_err(|error| {
                            rusqlite::Error::FromSqlConversionFailure(
                                0,
                                rusqlite::types::Type::Text,
                                Box::new(error),
                            )
                        })?;
                        if id >= worst.chunk_id.as_str() {
                            continue;
                        }
                    }
                    Ordering::Greater => {}
                }
            }
            best.push(ScoredChunk {
                score,
                chunk_id: row.get(0)?,
            });
            if best.len() > limit {
                best.pop();
            }
        }
        self.materialize_semantic_hits(best)
    }

    fn materialize_semantic_hits(&self, best: BinaryHeap<ScoredChunk>) -> Result<Vec<SearchHit>> {
        if best.is_empty() {
            return Ok(Vec::new());
        }

        // Pass 2: fetch full text/metadata only for the winning top-K chunk_ids.
        let ordered = best.into_sorted_vec();
        let ids: Vec<&str> = ordered
            .iter()
            .map(|candidate| candidate.chunk_id.as_str())
            .collect();
        let ids_json = serde_json::to_string(&ids)?;
        let fetch_sql = SEMANTIC_HITS_BY_IDS_QUERY.replace("{source_file}", self.source_column());
        let mut fetch_stmt = self.conn.prepare(&fetch_sql)?;
        let fetched = fetch_stmt.query_map(params![ids_json], semantic_hit_from_row)?;
        let mut hits_by_id = HashMap::with_capacity(ordered.len());
        for hit in fetched {
            let hit = hit?;
            hits_by_id.insert(hit.chunk_id.clone(), hit);
        }

        Ok(ordered
            .into_iter()
            .filter_map(|candidate| {
                hits_by_id.remove(&candidate.chunk_id).map(|mut hit| {
                    hit.dense_score = Some(candidate.score);
                    hit
                })
            })
            .collect())
    }

    /// BM25 + dense vectors fused with reciprocal rank fusion.
    pub fn search_hybrid(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
        model: &str,
        query_vector: Option<&[f32]>,
    ) -> Result<Vec<SearchHit>> {
        self.search_hybrid_with_floor(
            query,
            filters,
            limit,
            model,
            query_vector,
            MIN_HYBRID_DENSE_SIMILARITY,
        )
    }

    /// Hybrid search using a reusable in-memory vector cache when available.
    #[allow(clippy::too_many_arguments)]
    pub fn search_hybrid_with_cache(
        &self,
        db_path: &Path,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
        model: &str,
        query_vector: Option<&[f32]>,
        cache: &mut VectorCache,
    ) -> Result<Vec<SearchHit>> {
        if filters.is_empty_book_set() || limit == 0 {
            return Ok(Vec::new());
        }
        let mut keyword = self.search(query, filters, limit.saturating_mul(3).max(limit))?;
        let keyword_empty = keyword.is_empty();
        let Some(query_vector) = query_vector else {
            keyword.truncate(limit);
            return Ok(keyword);
        };

        let semantic = cache.search_semantic(
            self,
            db_path,
            model,
            filters,
            query_vector,
            limit.saturating_mul(3).max(limit),
        )?;
        fuse_hybrid_results(
            keyword,
            keyword_empty,
            semantic,
            limit,
            MIN_HYBRID_DENSE_SIMILARITY,
        )
    }

    /// Hybrid search with an explicit no-keyword dense floor. The public
    /// `search_hybrid` keeps the conservative release floor.
    pub fn search_hybrid_with_floor(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
        model: &str,
        query_vector: Option<&[f32]>,
        dense_floor: f32,
    ) -> Result<Vec<SearchHit>> {
        if filters.is_empty_book_set() || limit == 0 {
            return Ok(Vec::new());
        }
        let mut keyword = self.search(query, filters, limit.saturating_mul(3).max(limit))?;
        let keyword_empty = keyword.is_empty();
        let Some(query_vector) = query_vector else {
            keyword.truncate(limit);
            return Ok(keyword);
        };

        let semantic = self.search_semantic(
            model,
            filters,
            query_vector,
            limit.saturating_mul(3).max(limit),
        )?;
        fuse_hybrid_results(keyword, keyword_empty, semantic, limit, dense_floor)
    }

    pub fn chunk(&self, chunk_id: &str) -> Result<Option<Chunk>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT chunk_id, chapter, section, pages, kind, tokens, text, text_hash,
                        printed_pages, exercise_label, solution_unit_id, pipeline_version, {}
                 FROM chunks WHERE chunk_id = ?1",
                    self.chunk_block_ids_column()
                ),
                params![chunk_id],
                |row| {
                    Ok(Chunk {
                        chunk_id: row.get(0)?,
                        chapter: row.get(1)?,
                        section: row.get(2)?,
                        pages: row.get(3)?,
                        kind: row.get(4)?,
                        tokens: row.get::<_, i64>(5)? as u32,
                        text: row.get(6)?,
                        text_hash: row.get(7)?,
                        printed_pages: row.get(8)?,
                        exercise_label: row.get(9)?,
                        solution_unit_id: row.get(10)?,
                        pipeline_version: row.get(11)?,
                        block_ids: json_column(row, 12)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn find_unit_by_exercise_label(
        &self,
        book_id: i64,
        label: &str,
        kind: Option<&str>,
    ) -> Result<Option<Chunk>> {
        self.chunk_by_query(
            &format!(
                "SELECT chunk_id, chapter, section, pages, kind, tokens, text, text_hash,
                    printed_pages, exercise_label, solution_unit_id, pipeline_version, {}
             FROM chunks
             WHERE book_id = ?1 AND exercise_label = ?2 AND (?3 IS NULL OR kind = ?3)
             ORDER BY id LIMIT 1",
                self.chunk_block_ids_column()
            ),
            params![book_id, label, kind],
        )
    }

    fn chunk_by_query(
        &self,
        sql: &str,
        parameters: impl rusqlite::Params,
    ) -> Result<Option<Chunk>> {
        Ok(self
            .conn
            .query_row(sql, parameters, chunk_from_row)
            .optional()?)
    }

    fn chunks_by_query(&self, sql: &str, parameters: impl rusqlite::Params) -> Result<Vec<Chunk>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(parameters, chunk_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn chunk_book_id(&self, chunk_id: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT book_id FROM chunks WHERE chunk_id = ?1",
                params![chunk_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?)
    }

    pub fn find_figure(&self, figure_id: &str) -> Result<Option<(FigureRow, String)>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    r#"SELECT f.figure_id, f.page, f.path, f.width, f.height, f.caption,
                          f.ai_draft, f.reviewed, f.ai_generated, b.slug, {}
                    FROM figures f JOIN books b ON b.id = f.book_id
                    WHERE f.figure_id = ?1"#,
                    self.figure_provenance_column()
                ),
                params![figure_id],
                |row| {
                    Ok((
                        FigureRow {
                            figure_id: row.get(0)?,
                            page: row.get::<_, i64>(1)? as u32,
                            path: row.get(2)?,
                            width: row.get::<_, i64>(3)? as u32,
                            height: row.get::<_, i64>(4)? as u32,
                            caption: row.get(5)?,
                            ai_draft: row.get(6)?,
                            revisions: Vec::new(),
                            reviewed: row.get::<_, i64>(7)? != 0,
                            ai_generated: row.get::<_, i64>(8)? != 0,
                            provenance: json_column(row, 10)?,
                        },
                        row.get::<_, String>(9)?,
                    ))
                },
            )
            .optional()?)
    }

    /// Rebuild the keyword index from the `chunks` table (and trigram/media indexes).
    pub fn rebuild_fts(&self) -> Result<usize> {
        if !self.fts {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM chunks_fts", [])?;
        tx.execute(
            r#"INSERT INTO chunks_fts (chunk_id, title, subject, chapter, section, text)
               SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text
               FROM chunks c JOIN books b ON b.id = c.book_id"#,
            [],
        )?;
        if self.trigram_fts {
            tx.execute("DELETE FROM chunks_trigram_fts", [])?;
            tx.execute(
                r#"INSERT INTO chunks_trigram_fts (chunk_id, title, subject, chapter, section, text)
                   SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text
                   FROM chunks c JOIN books b ON b.id = c.book_id"#,
                [],
            )?;
        }
        tx.commit()?;
        if self.media_fts {
            let book_ids: Vec<i64> = {
                let mut stmt = self.conn.prepare("SELECT id FROM books")?;
                let rows = stmt.query_map([], |row| row.get(0))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            for book_id in book_ids {
                let descriptions = self.existing_media_descriptions(book_id)?;
                self.sync_media_fts(book_id, &descriptions)?;
            }
        }
        self.stats().map(|stats| stats.chunks)
    }

    // --------------------------------------------------------------- search

    pub fn search(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }

        if self.fts {
            self.search_fts(query, filters, limit)
        } else {
            self.search_like(query, filters, limit)
        }
    }

    /// List chunks for active filters without a query string.
    ///
    /// Filter chips in the UI are useful on their own ("show all exercises in
    /// this book"), not only as a narrowing step after typing a keyword.
    pub fn browse_chunks(&self, filters: &SearchFilters, limit: usize) -> Result<Vec<SearchHit>> {
        if limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(&format!(
            r#"
            SELECT c.chunk_id, c.book_id, b.slug, b.title, c.chapter, c.section,
                   c.pages, c.kind, c.printed_pages, c.exercise_label, c.text,
                   substr(c.text, 1, 220) AS snip,
                    0.0 AS score,
                    {} AS source_file
            FROM chunks c
            JOIN books b ON b.id = c.book_id
            WHERE (?1 IS NULL OR c.book_id = ?1)
              AND (?2 IS NULL OR c.kind = ?2)
              AND (?4 IS NULL OR c.book_id IN (SELECT value FROM json_each(?4)))
            ORDER BY b.title COLLATE NOCASE, c.book_id, c.id
            LIMIT ?3
            "#,
            self.source_column(),
        ))?;

        let rows = stmt.query_map(
            params![
                filters.book_id,
                filters.kind,
                limit as i64,
                filters.book_ids_json()?
            ],
            search_hit_from_row,
        )?;

        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Search figure captions and approved media descriptions via `media_fts`.
    /// Requires all query terms first, relaxing to OR only when no caption
    /// matches every term.
    pub fn search_media(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<MediaHit>> {
        if !self.media_fts || limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let terms = query_terms(query);
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let all_terms = fts_terms_query(&terms, " AND ");
        let hits = self.query_media_fts(&all_terms, filters, limit)?;
        if !hits.is_empty() || terms.len() <= 1 {
            return Ok(hits);
        }
        let any_terms = fts_terms_query(&terms, " OR ");
        self.query_media_fts(&any_terms, filters, limit)
    }

    fn query_media_fts(
        &self,
        match_query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<MediaHit>> {
        let mut stmt = self.conn.prepare(&format!(
            r#"
            SELECT media_fts.media_id, media_fts.book_id, b.slug, b.title,
                   media_fts.kind, media_fts.position, media_fts.caption, media_fts.description,
                   snippet(media_fts, 6, '«', '»', ' … ', 20) AS cap_snip,
                   snippet(media_fts, 7, '«', '»', ' … ', 20) AS desc_snip,
                   bm25(media_fts, 0.0, 0.0, 0.0, 0.0, 2.0, 1.5, 3.0, 3.0) AS score,
                   {} AS source_file
            FROM media_fts
            JOIN books b ON b.id = media_fts.book_id
            WHERE media_fts MATCH ?1
              AND (?2 IS NULL OR media_fts.book_id = ?2)
              AND (?4 IS NULL OR media_fts.book_id IN (SELECT value FROM json_each(?4)))
            ORDER BY score
            LIMIT ?3
            "#,
            self.source_column(),
        ))?;
        let rows = stmt.query_map(
            params![
                match_query,
                filters.book_id,
                limit as i64,
                filters.book_ids_json()?
            ],
            |row| {
                let source_file: String = row.get(11)?;
                let format = source_format_from_row(&source_file, 11)?;
                let position = row.get::<_, i64>(5)?.max(0) as u32;
                let caption: String = row.get(6)?;
                let description: String = row.get(7)?;
                let cap_snip: String = row.get(8)?;
                let desc_snip: String = row.get(9)?;
                let snippet = if !desc_snip.trim().is_empty() && !description.is_empty() {
                    desc_snip
                } else {
                    cap_snip
                };
                Ok(MediaHit {
                    media_id: row.get(0)?,
                    book_id: row.get(1)?,
                    book_slug: row.get(2)?,
                    book_title: row.get(3)?,
                    kind: row.get(4)?,
                    position,
                    caption: (!caption.is_empty()).then_some(caption),
                    description: (!description.is_empty()).then_some(description),
                    snippet,
                    score: row.get(10)?,
                    source_file,
                    source_location: format.location(&position.to_string(), None),
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    fn search_fts(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        if limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let terms = query_terms(query);
        if terms.is_empty() {
            return Ok(Vec::new());
        }

        // Require every content word first: a query like "Welthandel Zölle"
        // should not rank a passage that only mentions one of them above a
        // passage that answers both. If nothing has all terms, relax to OR so
        // partial recall never turns into an empty result page.
        let all_terms = fts_terms_query(&terms, " AND ");
        let mut hits = self.query_fts_table("chunks_fts", &all_terms, filters, limit)?;
        if hits.is_empty() && terms.len() > 1 {
            let any_terms = fts_terms_query(&terms, " OR ");
            hits = self.query_fts_table("chunks_fts", &any_terms, filters, limit)?;
        }
        if self.trigram_fts && hits.len() < limit {
            let trigram_terms: Vec<String> = terms
                .iter()
                .filter(|term| term.chars().count() >= 3)
                .cloned()
                .collect();
            if !trigram_terms.is_empty() {
                // Trigram matching handles umlaut/ligature and compound
                // spelling differences. Keep it strict when the prefix index
                // already found something, and fall back to OR only when the
                // whole query is otherwise empty.
                let joiner = if hits.is_empty() { " OR " } else { " AND " };
                let trigram_query = trigram_terms_query(&trigram_terms, joiner);
                let seen: std::collections::HashSet<String> =
                    hits.iter().map(|hit| hit.chunk_id.clone()).collect();
                let extra =
                    self.query_fts_table("chunks_trigram_fts", &trigram_query, filters, limit)?;
                for hit in extra {
                    if !seen.contains(&hit.chunk_id) {
                        hits.push(hit);
                        if hits.len() == limit {
                            break;
                        }
                    }
                }
            }
        }
        Ok(hits)
    }

    fn query_fts_table(
        &self,
        table: &str,
        match_query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        let mut stmt = self.conn.prepare(&format!(
            r#"
            SELECT c.chunk_id, c.book_id, b.slug, b.title, c.chapter, c.section,
                   c.pages, c.kind, c.printed_pages, c.exercise_label, c.text,
                   snippet({table}, 5, '«', '»', ' … ', 22) AS snip,
                    bm25({table}, 0.0, 4.0, 2.0, 2.5, 2.5, 1.0) AS score,
                    {} AS source_file
            FROM {table}
            JOIN chunks c ON c.chunk_id = {table}.chunk_id
            JOIN books b ON b.id = c.book_id
            WHERE {table} MATCH ?1
              AND (?2 IS NULL OR c.book_id = ?2)
              AND (?3 IS NULL OR c.kind = ?3)
              AND (?5 IS NULL OR c.book_id IN (SELECT value FROM json_each(?5)))
            ORDER BY score
            LIMIT ?4
            "#,
            self.source_column(),
        ))?;

        let rows = stmt.query_map(
            params![
                match_query,
                filters.book_id,
                filters.kind,
                limit as i64,
                filters.book_ids_json()?
            ],
            search_hit_from_row,
        )?;

        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    fn search_like(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        if limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let pattern = format!("%{}%", query.to_lowercase());
        let mut stmt = self.conn.prepare(&format!(
            r#"
            SELECT c.chunk_id, c.book_id, b.slug, b.title, c.chapter, c.section,
                   c.pages, c.kind, c.printed_pages, c.exercise_label, c.text,
                   substr(c.text, 1, 220) AS snip,
                    0.0 AS score,
                    {} AS source_file
            FROM chunks c
            JOIN books b ON b.id = c.book_id
            WHERE lower(c.text) LIKE ?1
              AND (?2 IS NULL OR c.book_id = ?2)
              AND (?3 IS NULL OR c.kind = ?3)
              AND (?5 IS NULL OR c.book_id IN (SELECT value FROM json_each(?5)))
            LIMIT ?4
            "#,
            self.source_column(),
        ))?;

        let rows = stmt.query_map(
            params![
                pattern,
                filters.book_id,
                filters.kind,
                limit as i64,
                filters.book_ids_json()?
            ],
            search_hit_from_row,
        )?;

        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

/// Function words that add noise to a natural-language question. They are
/// only dropped when the query has at least one meaningful term left.
const QUERY_STOPWORDS: &[&str] = &[
    // German function words, pronouns, modals and question meta-words
    "der",
    "die",
    "das",
    "den",
    "dem",
    "des",
    "ein",
    "eine",
    "einen",
    "einem",
    "einer",
    "eines",
    "und",
    "oder",
    "aber",
    "ist",
    "sind",
    "war",
    "waren",
    "wird",
    "werden",
    "wurde",
    "wurden",
    "wie",
    "was",
    "wer",
    "wo",
    "wann",
    "warum",
    "wieso",
    "welche",
    "welcher",
    "welches",
    "mit",
    "von",
    "vom",
    "zu",
    "zum",
    "zur",
    "im",
    "in",
    "am",
    "an",
    "auf",
    "für",
    "als",
    "auch",
    "es",
    "sich",
    "bei",
    "beim",
    "aus",
    "nach",
    "über",
    "durch",
    "dass",
    "ob",
    "man",
    "kann",
    "können",
    "muss",
    "müssen",
    "hat",
    "haben",
    "du",
    "dir",
    "dich",
    "dein",
    "deine",
    "ihr",
    "euch",
    "euer",
    "unser",
    "unsere",
    "wir",
    "ich",
    "mir",
    "mich",
    "zwischen",
    "unter",
    "vor",
    "ohne",
    "bis",
    "nicht",
    "kein",
    "keine",
    "noch",
    "nur",
    "schon",
    "sagt",
    "sagte",
    "gibt",
    "geben",
    "funktioniert",
    "unterschied",
    // English function words, pronouns, modals and question meta-words
    "the",
    "a",
    "an",
    "of",
    "to",
    "in",
    "on",
    "for",
    "and",
    "or",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "with",
    "what",
    "how",
    "why",
    "which",
    "who",
    "whom",
    "when",
    "where",
    "does",
    "do",
    "did",
    "from",
    "by",
    "at",
    "as",
    "that",
    "this",
    "these",
    "those",
    "it",
    "you",
    "your",
    "his",
    "her",
    "their",
    "our",
    "my",
    "can",
    "could",
    "would",
    "should",
    "will",
    "about",
    "into",
    "between",
    "than",
    "then",
    "say",
    "says",
    "said",
    "see",
    "make",
    "get",
    "use",
    "talk",
    "tell",
    "describe",
    "difference",
    "instead",
];

const NUMBER_LABEL_WORDS: &[&str] = &[
    "unit",
    "chapter",
    "kapitel",
    "part",
    "teil",
    "page",
    "seite",
    "task",
    "exercise",
    "aufgabe",
    "übung",
    "section",
    "abschnitt",
    "lesson",
    "lektion",
    "grade",
    "klasse",
];

/// Meaningful query words used by keyword search and UI match highlighting.
/// Splits on punctuation, drops single characters (except single digits right
/// after a label word like `Unit 2` or `Aufgabe 3`), removes common function
/// words when content words remain, and deduplicates case-insensitively.
pub fn query_terms(query: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut terms = Vec::new();
    let raw: Vec<&str> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    for (index, term) in raw.iter().enumerate() {
        let keep_single_digit = term.chars().count() == 1
            && term.chars().all(|c| c.is_ascii_digit())
            && index > 0
            && NUMBER_LABEL_WORDS.contains(&raw[index - 1].to_lowercase().as_str());
        if term.chars().count() < 2 && !keep_single_digit {
            continue;
        }
        let key = term.to_lowercase();
        if seen.insert(key) {
            terms.push((*term).to_string());
        }
    }
    let content: Vec<String> = terms
        .iter()
        .filter(|term| !QUERY_STOPWORDS.contains(&term.to_lowercase().as_str()))
        .cloned()
        .collect();
    if content.is_empty() { terms } else { content }
}

fn fts_terms_query(terms: &[String], joiner: &str) -> String {
    terms
        .iter()
        .map(|term| format!("\"{}\"*", term.replace('"', "")))
        .collect::<Vec<_>>()
        .join(joiner)
}

fn trigram_terms_query(terms: &[String], joiner: &str) -> String {
    terms
        .iter()
        .map(|term| format!("\"{}\"", term.replace('"', "")))
        .collect::<Vec<_>>()
        .join(joiner)
}

fn parse_media_id_kind_position(media_id: &str) -> (&'static str, u32) {
    if let Some(rest) = media_id.strip_prefix("page:") {
        let pos = rest.parse::<u32>().unwrap_or(0);
        return ("page_image", pos);
    }
    if media_id.starts_with("table:") {
        return ("table", 0);
    }
    ("media", 0)
}

fn chunk_from_row(row: &Row<'_>) -> rusqlite::Result<Chunk> {
    Ok(Chunk {
        chunk_id: row.get(0)?,
        chapter: row.get(1)?,
        section: row.get(2)?,
        pages: row.get(3)?,
        kind: row.get(4)?,
        tokens: row.get::<_, i64>(5)? as u32,
        text: row.get(6)?,
        text_hash: row.get(7)?,
        printed_pages: row.get(8)?,
        exercise_label: row.get(9)?,
        solution_unit_id: row.get(10)?,
        pipeline_version: row.get(11)?,
        block_ids: json_column(row, 12)?,
    })
}

/// Truncate a plain-text snippet on a word boundary when possible.
fn clean_snippet(text: &str, max_chars: usize) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = compact.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_none() {
        return prefix;
    }
    if let Some((idx, _)) = prefix
        .char_indices()
        .rev()
        .find(|(idx, ch)| ch.is_whitespace() && *idx >= max_chars / 2)
    {
        format!("{} …", prefix[..idx].trim_end())
    } else {
        format!("{prefix} …")
    }
}

fn semantic_hit_from_row(row: &Row<'_>) -> rusqlite::Result<SearchHit> {
    let source_file: String = row.get(11)?;
    let format = source_format_from_row(&source_file, 11)?;
    let text: String = row.get(10)?;
    let snippet = clean_snippet(&text, 220);
    Ok(SearchHit {
        chunk_id: row.get(0)?,
        book_id: row.get(1)?,
        book_slug: row.get(2)?,
        book_title: row.get(3)?,
        chapter: row.get(4)?,
        section: row.get(5)?,
        pages: row.get(6)?,
        kind: row.get(7)?,
        printed_pages: if format == crate::SourceFormat::Pdf {
            row.get(8)?
        } else {
            None
        },
        exercise_label: row.get(9)?,
        text,
        snippet,
        score: 0.0,
        dense_score: None,
        source_file,
        source_location: format.location(
            &row.get::<_, String>(6)?,
            row.get::<_, Option<String>>(8)?.as_deref(),
        ),
    })
}

fn search_hit_from_row(row: &Row<'_>) -> rusqlite::Result<SearchHit> {
    let source_file: String = row.get(13)?;
    let format = source_format_from_row(&source_file, 13)?;
    let score: f64 = row.get(12)?;
    Ok(SearchHit {
        chunk_id: row.get(0)?,
        book_id: row.get(1)?,
        book_slug: row.get(2)?,
        book_title: row.get(3)?,
        chapter: row.get(4)?,
        section: row.get(5)?,
        pages: row.get(6)?,
        kind: row.get(7)?,
        printed_pages: if format == crate::SourceFormat::Pdf {
            row.get(8)?
        } else {
            None
        },
        exercise_label: row.get(9)?,
        text: row.get(10)?,
        snippet: row.get(11)?,
        score: -score,
        dense_score: None,
        source_file,
        source_location: format.location(
            &row.get::<_, String>(6)?,
            row.get::<_, Option<String>>(8)?.as_deref(),
        ),
    })
}

fn source_format_from_row(name: &str, index: usize) -> rusqlite::Result<crate::SourceFormat> {
    crate::SourceFormat::from_path(Path::new(name)).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn vector_to_blob(vector: &[f32]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(vector.len() * 4);
    for value in vector {
        blob.extend_from_slice(&value.to_le_bytes());
    }
    blob
}

fn blob_to_vector(blob: &[u8]) -> Vec<f32> {
    blob.chunks(4)
        .filter_map(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map(f32::from_le_bytes)
        .collect()
}

fn fuse_hybrid_results(
    mut keyword: Vec<SearchHit>,
    keyword_empty: bool,
    mut semantic: Vec<SearchHit>,
    limit: usize,
    dense_floor: f32,
) -> Result<Vec<SearchHit>> {
    if semantic.is_empty() {
        keyword.truncate(limit);
        return Ok(keyword);
    }
    if keyword_empty {
        let best_dense = semantic
            .iter()
            .filter_map(|hit| hit.dense_score)
            .fold(f32::NEG_INFINITY, f32::max);
        if best_dense < dense_floor {
            return Ok(Vec::new());
        }
        // Drop weak low-similarity tail hits instead of filling the list with noise.
        semantic.retain(|hit| hit.dense_score.is_some_and(|score| score >= dense_floor));
        if semantic.is_empty() {
            return Ok(Vec::new());
        }
    }

    let mut fused: HashMap<String, (SearchHit, f32)> = HashMap::new();
    for (rank, hit) in keyword.into_iter().enumerate() {
        let entry = fused.entry(hit.chunk_id.clone()).or_insert((hit, 0.0));
        entry.1 += 1.0 / (60.0 + rank as f32);
    }
    for (rank, hit) in semantic.into_iter().enumerate() {
        let dense = hit.dense_score;
        let entry = fused.entry(hit.chunk_id.clone()).or_insert((hit, 0.0));
        entry.1 += 1.0 / (60.0 + rank as f32);
        if dense.is_some() {
            entry.0.dense_score = dense;
        }
    }

    let mut hits: Vec<SearchHit> = fused
        .into_values()
        .map(|(mut hit, score)| {
            hit.score = score as f64;
            hit
        })
        .collect();
    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.chunk_id.cmp(&b.chunk_id))
    });
    hits.truncate(limit);
    Ok(hits)
}

fn normalize_vector(vector: &[f32]) -> Vec<f32> {
    let norm_sq: f32 = vector.iter().map(|v| v * v).sum();
    if norm_sq == 0.0 {
        return Vec::new();
    }
    let inv_norm = 1.0 / norm_sq.sqrt();
    vector.iter().map(|v| v * inv_norm).collect()
}

fn normalize_blob(blob: &[u8], dim: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(dim);
    let mut norm_sq = 0.0_f32;
    for bytes in blob.as_chunks::<4>().0 {
        let value = f32::from_le_bytes(*bytes);
        norm_sq += value * value;
        out.push(value);
    }
    if norm_sq == 0.0 {
        return Vec::new();
    }
    let inv_norm = 1.0 / norm_sq.sqrt();
    for value in &mut out {
        *value *= inv_norm;
    }
    out
}

fn dot_product_8(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0_f32; 8];
    let (a_chunks, a_rem) = a.as_chunks::<8>();
    let (b_chunks, b_rem) = b.as_chunks::<8>();
    for (left, right) in a_chunks.iter().zip(b_chunks) {
        for lane in 0..8 {
            acc[lane] += left[lane] * right[lane];
        }
    }
    let mut dot: f32 = acc.into_iter().sum();
    for (left, right) in a_rem.iter().zip(b_rem) {
        dot += left * right;
    }
    dot
}

fn cosine_blob(a: &[f32], norm_a_sq: f32, blob: &[u8]) -> f32 {
    if norm_a_sq == 0.0 {
        return 0.0;
    }
    let mut dot_acc = [0.0_f32; 8];
    let mut norm_b_acc = [0.0_f32; 8];
    let (a_chunks, a_rem) = a.as_chunks::<8>();
    let (b_chunks, b_rem) = blob.as_chunks::<32>();
    for (left, bytes) in a_chunks.iter().zip(b_chunks) {
        let (lanes, _) = bytes.as_chunks::<4>();
        for lane in 0..8 {
            let right = f32::from_le_bytes(lanes[lane]);
            dot_acc[lane] += left[lane] * right;
            norm_b_acc[lane] += right * right;
        }
    }
    let mut dot: f32 = dot_acc.into_iter().sum();
    let mut norm_b_sq: f32 = norm_b_acc.into_iter().sum();
    for (left, bytes) in a_rem.iter().zip(b_rem.as_chunks::<4>().0) {
        let right = f32::from_le_bytes(*bytes);
        dot += left * right;
        norm_b_sq += right * right;
    }
    if norm_b_sq == 0.0 {
        0.0
    } else {
        dot / (norm_a_sq.sqrt() * norm_b_sq.sqrt())
    }
}

#[cfg(test)]
fn cosine(a: &[f32], b: impl Iterator<Item = f32>) -> f32 {
    let mut dot = 0.0;
    let mut norm_a = 0.0;
    let mut norm_b = 0.0;

    for (left, right) in a.iter().zip(b) {
        dot += left * right;
        norm_a += left * left;
        norm_b += right * right;
    }

    if norm_a == 0.0 || norm_b == 0.0 {
        0.0
    } else {
        dot / (norm_a.sqrt() * norm_b.sqrt())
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
        grades: parse_grades_csv(&row.get::<_, String>(19)?),
        language: row.get(6)?,
        source_sha256: row.get(7)?,
        source_file: row.get(18)?,
        page_count: row.get::<_, i64>(8)? as u32,
        char_count: row.get::<_, i64>(9)? as u64,
        status: row.get::<_, String>(10)?.parse().unwrap_or_default(),
        added_at: row.get(11)?,
        updated_at: row.get(12)?,
        chunk_count: row.get::<_, i64>(13)? as usize,
        figure_count: row.get::<_, i64>(14)? as usize,
        material_type: row.get::<_, String>(15)?,
        tags: crate::model::sanitize_tags(
            &serde_json::from_str::<Vec<String>>(&row.get::<_, String>(16)?).unwrap_or_default(),
        ),
        extractor: row
            .get::<_, Option<String>>(17)?
            .map(|value| value.parse::<Extractor>())
            .transpose()
            .map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    17,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_file_survives_metadata_edits_and_searches_with_typed_citations() {
        let store = Store::open_in_memory().unwrap();
        let mut book = sample();
        book.source_file = "source.pptx".into();
        let id = store.upsert_book(&book).unwrap();
        store
            .replace_chunks(
                id,
                &[chunk(
                    "slide-exercise",
                    "Rewrite sentences in the passive",
                    "exercise",
                )],
            )
            .unwrap();
        store
            .update_book_meta(id, "Slides", "English", Some(7), "en", "presentation", &[])
            .unwrap();
        assert_eq!(
            store.get_book(id).unwrap().unwrap().source_file,
            "source.pptx"
        );
        let hit = store
            .search("passive", &SearchFilters::default(), 1)
            .unwrap()
            .remove(0);
        assert_eq!(hit.source_location.kind, "slide");
        assert!(hit.source_location.printed_pages.is_none());
    }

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

    fn chunk(id: &str, text: &str, kind: &str) -> Chunk {
        Chunk {
            chunk_id: id.to_string(),
            chapter: Some("Brüche".into()),
            section: Some("Addieren".into()),
            pages: "57-58".to_string(),
            kind: kind.to_string(),
            tokens: 20,
            text: text.to_string(),
            text_hash: crate::chunk::content_hash(text),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: String::new(),
            block_ids: Vec::new(),
        }
    }

    #[test]
    fn migration_backfills_multi_grade_titles_without_overwriting_explicit_grades() {
        let store = Store::open_in_memory().unwrap();
        let book = Book::new(
            "entdecken-9-10",
            "Entdecken und Verstehen 9/10",
            None,
            "History",
            Some(9),
            "de",
            "sha",
        );
        let id = store.upsert_book(&book).unwrap();
        // Simulate a row written before the grades column existed.
        store
            .conn
            .execute("UPDATE books SET grades = '' WHERE id = ?1", params![id])
            .unwrap();
        store.backfill_inferred_grades().unwrap();
        let loaded = store.get_book(id).unwrap().unwrap();
        assert_eq!(loaded.grades, vec![9, 10]);
        assert_eq!(loaded.grade, Some(9));

        store.set_book_grades(id, &[12]).unwrap();
        store.backfill_inferred_grades().unwrap();
        assert_eq!(store.get_book(id).unwrap().unwrap().grades, vec![12]);
    }

    #[test]
    fn migration_backfills_only_confident_subjects() {
        let store = Store::open_in_memory().unwrap();
        let english = Book::new(
            "english-g-5",
            "English G Access 5",
            None,
            "",
            Some(5),
            "en",
            "sha",
        );
        let english_id = store.upsert_book(&english).unwrap();
        let unknown = Book::new(
            "entdecken-9-10",
            "Entdecken und Verstehen 9/10",
            None,
            "",
            Some(9),
            "de",
            "sha2",
        );
        let unknown_id = store.upsert_book(&unknown).unwrap();
        store.backfill_inferred_subjects().unwrap();
        assert_eq!(
            store.get_book(english_id).unwrap().unwrap().subject,
            "English"
        );
        assert!(
            store
                .get_book(unknown_id)
                .unwrap()
                .unwrap()
                .subject
                .is_empty()
        );
    }

    #[test]
    fn multi_grade_books_match_each_grade_filter() {
        let store = Store::open_in_memory().unwrap();
        let book = Book::new(
            "entdecken-9-10",
            "Entdecken 9/10",
            None,
            "History",
            Some(9),
            "de",
            "sha",
        )
        .with_grades(vec![9, 10]);
        let id = store.upsert_book(&book).unwrap();
        assert_eq!(store.get_book(id).unwrap().unwrap().grades, vec![9, 10]);
        assert_eq!(
            store.matching_book_ids(None, Some(9), None).unwrap(),
            vec![id]
        );
        assert_eq!(
            store.matching_book_ids(None, Some(10), None).unwrap(),
            vec![id]
        );
        assert!(
            store
                .matching_book_ids(None, Some(8), None)
                .unwrap()
                .is_empty()
        );

        store.set_book_grades(id, &[11, 12]).unwrap();
        assert_eq!(store.get_book(id).unwrap().unwrap().grades, vec![11, 12]);
        assert!(
            store
                .matching_book_ids(None, Some(10), None)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store.matching_book_ids(None, Some(12), None).unwrap(),
            vec![id]
        );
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
    fn extractor_roundtrips_and_can_be_cleared() {
        let store = Store::open_in_memory().unwrap();
        let mut book = sample();
        book.extractor = Some(Extractor::Pymupdf);
        let id = store.upsert_book(&book).unwrap();
        assert_eq!(
            store.get_book(id).unwrap().unwrap().extractor,
            book.extractor
        );

        store
            .update_book_meta(id, "Renamed", "", None, "en", "book", &[])
            .unwrap();
        assert_eq!(
            store
                .find_by_sha(&book.source_sha256)
                .unwrap()
                .unwrap()
                .extractor,
            book.extractor
        );
        store.set_book_extractor(id, Some(Extractor::Auto)).unwrap();
        assert_eq!(
            store.find_by_slug(&book.slug).unwrap().unwrap().extractor,
            Some(Extractor::Auto)
        );
        let mut updated = store.get_book(id).unwrap().unwrap();
        updated.extractor = None;
        store.upsert_book(&updated).unwrap();
        assert_eq!(store.list_books().unwrap()[0].extractor, None);
    }

    #[test]
    fn old_cache_is_readable_without_migration_then_migrates_on_write() {
        let path = std::env::temp_dir().join(format!(
            "lore-old-cache-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(&SCHEMA.replace("    extractor     TEXT,\n", "").replace(
            "    source_file   TEXT NOT NULL DEFAULT 'source.pdf',\n",
            "",
        ))
        .unwrap();
        conn.execute_batch(
            "ALTER TABLE chunks DROP COLUMN block_ids; ALTER TABLE figures DROP COLUMN provenance;",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO books (slug, title, source_sha256, added_at, updated_at) VALUES ('old', 'Old', 'sha', 'then', 'then')",
            [],
        ).unwrap();
        conn.execute_batch("INSERT INTO chunks (book_id,chunk_id,pages,kind,text,exercise_label) VALUES (1,'old-unit','1','exercise','Original source text','1');
            INSERT INTO figures (book_id,figure_id,page,path) VALUES (1,'old-figure',1,'figures/image.png');").unwrap();
        drop(conn);

        let read_only = Store::open_read_only(&path).unwrap();
        assert!(!read_only.book_extractor);
        assert!(!read_only.book_source_file);
        assert!(!read_only.chunk_block_ids);
        assert!(!read_only.figure_provenance);
        assert!(
            read_only
                .chunk("old-unit")
                .unwrap()
                .unwrap()
                .block_ids
                .is_empty()
        );
        assert!(read_only.chunks(1).unwrap()[0].block_ids.is_empty());
        assert!(
            read_only
                .find_unit_by_exercise_label(1, "1", Some("exercise"))
                .unwrap()
                .unwrap()
                .block_ids
                .is_empty()
        );
        assert!(
            read_only.figures(1).unwrap()[0]
                .provenance
                .source_ref
                .is_none()
        );
        assert!(
            read_only
                .find_figure("old-figure")
                .unwrap()
                .unwrap()
                .0
                .provenance
                .source_ref
                .is_none()
        );
        assert!(
            read_only
                .conn
                .prepare("SELECT block_ids FROM chunks")
                .is_err()
        );
        assert_eq!(read_only.list_books().unwrap()[0].source_file, "source.pdf");
        assert_eq!(read_only.list_books().unwrap()[0].extractor, None);
        assert_eq!(read_only.find_by_slug("old").unwrap().unwrap().title, "Old");
        drop(read_only);

        let store = Store::open(&path).unwrap();
        let book = store.find_by_slug("old").unwrap().unwrap();
        let mut unit = store.chunk("old-unit").unwrap().unwrap();
        unit.block_ids = vec!["source-block".into()];
        store.replace_chunks(book.id, &[unit]).unwrap();
        let mut figure = store.find_figure("old-figure").unwrap().unwrap().0;
        figure.provenance.source_ref = Some("#/pictures/0".into());
        store.replace_figures(book.id, &[figure]).unwrap();
        assert_eq!(book.extractor, None);
        store
            .set_book_extractor(book.id, Some(Extractor::Docling))
            .unwrap();
        drop(store);
        let read_only = Store::open_read_only(&path).unwrap();
        assert_eq!(
            read_only.chunk("old-unit").unwrap().unwrap().block_ids,
            ["source-block"]
        );
        assert_eq!(
            read_only
                .find_figure("old-figure")
                .unwrap()
                .unwrap()
                .0
                .provenance
                .source_ref
                .as_deref(),
            Some("#/pictures/0")
        );
        assert_eq!(
            read_only.list_books().unwrap()[0].extractor,
            Some(Extractor::Docling)
        );
        drop(read_only);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn material_type_and_tags_roundtrip() {
        let store = Store::open_in_memory().unwrap();
        let book = sample()
            .with_material_type("worksheet")
            .with_tags(vec!["biology".into(), "grade 6".into()]);
        let id = store.upsert_book(&book).unwrap();

        let loaded = store.get_book(id).unwrap().unwrap();
        assert_eq!(loaded.material_type, "worksheet");
        assert_eq!(
            loaded.tags,
            vec!["biology".to_string(), "grade 6".to_string()]
        );

        store
            .update_book_meta(
                id,
                "Bruchrechnung",
                "Mathematics",
                Some(6),
                "de",
                "guide",
                &["fractions".into()],
            )
            .unwrap();
        let loaded = store.get_book(id).unwrap().unwrap();
        assert_eq!(loaded.title, "Bruchrechnung");
        assert_eq!(loaded.material_type, "guide");
        assert_eq!(loaded.tags, vec!["fractions".to_string()]);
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
    fn running_work_covers_jobs_and_stage_rows() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        assert!(!store.has_running_work().unwrap());

        let job = store.begin_job(id, "ingest").unwrap();
        assert!(store.has_running_work().unwrap());
        store.end_job(job, "done", None).unwrap();
        assert!(!store.has_running_work().unwrap());

        store.begin_stage(id, Stage::Caption).unwrap();
        assert!(store.has_running_work().unwrap());
        store
            .finish_stage(id, Stage::Caption, StageStatus::Done, None, None)
            .unwrap();
        assert!(!store.has_running_work().unwrap());
    }

    #[test]
    fn fts5_is_available_in_bundled_sqlite() {
        let store = Store::open_in_memory().unwrap();
        assert!(
            store.fts_enabled(),
            "FTS5 should be compiled into bundled SQLite"
        );
    }

    #[test]
    fn search_finds_chunks_and_filters_by_kind() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        store
            .replace_chunks(
                id,
                &[
                    chunk(
                        "c1",
                        "Brüche addieren mit gemeinsamem Nenner.",
                        "explanation",
                    ),
                    chunk("c2", "Übung 4: Addiere die Brüche 1/2 und 1/3.", "exercise"),
                ],
            )
            .unwrap();

        let hits = store
            .search("Brüche", &SearchFilters::default(), 10)
            .unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].book_title, "Mathematik 6");

        let exercises = store
            .search(
                "Brüche",
                &SearchFilters {
                    kind: Some("exercise".into()),
                    ..Default::default()
                },
                10,
            )
            .unwrap();
        assert_eq!(exercises.len(), 1);
        assert_eq!(exercises[0].kind, "exercise");
    }

    #[test]
    fn search_survives_punctuation() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        store
            .replace_chunks(
                id,
                &[chunk("c1", "Photosynthese in Pflanzen", "explanation")],
            )
            .unwrap();

        let hits = store
            .search("photosynthese?", &SearchFilters::default(), 5)
            .unwrap();
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn multi_term_search_prefers_chunks_with_all_terms_and_relaxes_to_any() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        store
            .replace_chunks(
                id,
                &[
                    chunk(
                        "both",
                        "Der Welthandel leidet unter Zöllen, die wie ein Aufschlag wirken.",
                        "explanation",
                    ),
                    chunk(
                        "only",
                        "Der Welthandel wächst seit Jahrzehnten.",
                        "explanation",
                    ),
                    chunk("zoll", "Zölle wirken auf Preise.", "explanation"),
                ],
            )
            .unwrap();

        // Requiring all content words keeps single-term noise out when a
        // passage contains the complete topic.
        let hits = store
            .search("Welthandel Zölle", &SearchFilters::default(), 10)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].chunk_id, "both");

        // Stopwords are ignored when meaningful terms remain.
        let natural = store
            .search("Wie wirken die Zölle?", &SearchFilters::default(), 10)
            .unwrap();
        assert_eq!(natural.len(), 2);
        assert!(
            natural
                .iter()
                .all(|hit| hit.text.contains("Zölle") || hit.text.contains("Zöllen"))
        );

        // If no chunk contains every term, partial recall still works.
        let partial = store
            .search("Welthandel Photosynthese", &SearchFilters::default(), 10)
            .unwrap();
        assert!(partial.iter().any(|hit| hit.chunk_id == "only"));
        assert!(partial.iter().all(|hit| hit.text.contains("Welthandel")));
    }

    #[test]
    fn browse_chunks_lists_filtered_units_without_a_query() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let other = Book {
            slug: "bio".into(),
            title: "Biologie 6".into(),
            subject: "Biology".into(),
            ..sample()
        };
        let other_id = store.upsert_book(&other).unwrap();
        store
            .replace_chunks(
                id,
                &[
                    chunk("c1", "Brüche erklären", "explanation"),
                    chunk("c2", "Übung 4: Brüche addieren", "exercise"),
                ],
            )
            .unwrap();
        store
            .replace_chunks(other_id, &[chunk("c3", "Photosynthese", "exercise")])
            .unwrap();

        let all = store.browse_chunks(&SearchFilters::default(), 10).unwrap();
        assert_eq!(all.len(), 3);

        let exercises = store
            .browse_chunks(
                &SearchFilters {
                    kind: Some("exercise".into()),
                    ..Default::default()
                },
                10,
            )
            .unwrap();
        assert_eq!(exercises.len(), 2);
        assert!(exercises.iter().all(|hit| hit.kind == "exercise"));

        let scoped = store
            .browse_chunks(
                &SearchFilters {
                    book_id: Some(id),
                    kind: Some("exercise".into()),
                    ..Default::default()
                },
                10,
            )
            .unwrap();
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].chunk_id, "c2");

        let empty_set = store
            .browse_chunks(
                &SearchFilters {
                    book_ids: Some(Vec::new()),
                    ..Default::default()
                },
                10,
            )
            .unwrap();
        assert!(empty_set.is_empty());
        assert!(
            store
                .browse_chunks(&SearchFilters::default(), 0)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn rechunking_preserves_vectors_for_unchanged_text_and_drops_removed_text() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        store
            .replace_chunks(
                id,
                &[
                    chunk("old-a", "Der Zoll schützt Stahl.", "explanation"),
                    chunk("old-b", "Ganz anderer Absatz.", "explanation"),
                ],
            )
            .unwrap();
        let hash_a = crate::chunk::content_hash("Der Zoll schützt Stahl.");
        let hash_b = crate::chunk::content_hash("Ganz anderer Absatz.");
        store
            .replace_embeddings(
                id,
                "test-model",
                2,
                &[
                    ("old-a".into(), hash_a.clone(), vec![1.0, 0.0]),
                    ("old-b".into(), hash_b, vec![0.0, 1.0]),
                ],
            )
            .unwrap();

        // Same text, different chapter metadata and therefore new chunk ids;
        // the second passage is gone.
        let mut moved = chunk("new-a", "Der Zoll schützt Stahl.", "explanation");
        moved.chapter = Some("Kapitel 2".into());
        moved.section = Some("Außenhandel".into());
        store.replace_chunks(id, &[moved]).unwrap();

        let vectors: Vec<(String, String)> = store
            .conn
            .prepare("SELECT chunk_id, text_hash FROM embeddings WHERE book_id = ?1")
            .unwrap()
            .query_map(params![id], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(vectors, vec![("new-a".to_string(), hash_a)]);
    }

    #[test]
    fn figures_replace_and_count() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let figures = vec![FigureRow {
            figure_id: "p0004-f01".into(),
            page: 4,
            path: "figures/p0004-f01.png".into(),
            width: 400,
            height: 300,
            caption: None,
            ai_draft: None,
            revisions: Vec::new(),
            reviewed: false,
            ai_generated: false,
            provenance: Default::default(),
        }];

        assert_eq!(store.replace_figures(id, &figures).unwrap(), 1);
        assert_eq!(store.figure_count(id).unwrap(), 1);
        assert_eq!(store.figures(id).unwrap()[0].page, 4);

        store
            .set_figure_edit("p0004-f01", "edited", "AI text")
            .unwrap();
        let figure = store.figures(id).unwrap().remove(0);
        assert_eq!(figure.caption.as_deref(), Some("edited"));
        assert_eq!(figure.ai_draft.as_deref(), Some("AI text"));
        assert!(figure.reviewed);
        assert!(!figure.ai_generated);

        store.restore_figure_draft("p0004-f01", "AI text").unwrap();
        let figure = store.figures(id).unwrap().remove(0);
        assert_eq!(figure.caption.as_deref(), Some("AI text"));
        assert!(figure.ai_draft.is_none());
        assert!(!figure.reviewed);
        assert!(figure.ai_generated);
    }

    #[test]
    fn two_books_can_have_a_figure_on_the_same_page() {
        let store = Store::open_in_memory().unwrap();
        let first = store.upsert_book(&sample()).unwrap();

        let mut other = sample();
        other.slug = "bio6".into();
        other.title = "Biologie 6".into();
        other.source_sha256 = "def456".into();
        let second = store.upsert_book(&other).unwrap();

        let mut figure = FigureRow {
            figure_id: "geschichte-7-p0004-f01".into(),
            page: 4,
            path: "figures/p0004-f01.png".into(),
            width: 640,
            height: 480,
            caption: None,
            ai_draft: None,
            revisions: Vec::new(),
            reviewed: false,
            ai_generated: false,
            provenance: Default::default(),
        };
        store.replace_figures(first, &[figure.clone()]).unwrap();

        figure.figure_id = "bio6-p0004-f01".into();
        store.replace_figures(second, &[figure]).unwrap();

        assert_eq!(
            store.figures(first).unwrap()[0].figure_id,
            "geschichte-7-p0004-f01"
        );
        assert_eq!(
            store.figures(second).unwrap()[0].figure_id,
            "bio6-p0004-f01"
        );
    }

    #[test]
    fn deleting_a_book_removes_its_chunks_from_fts() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        store
            .replace_chunks(id, &[chunk("c1", "Brüche addieren", "explanation")])
            .unwrap();

        store.delete_book(id).unwrap();
        let hits = store
            .search("Brüche", &SearchFilters::default(), 10)
            .unwrap();
        assert!(hits.is_empty());
    }

    #[test]
    fn recovery_recomputes_status_from_completed_stages() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();

        store.set_book_status(id, BookStatus::Working).unwrap();
        store.begin_stage(id, Stage::Extract).unwrap();
        store
            .finish_stage(id, Stage::Extract, StageStatus::Done, Some("ok"), None)
            .unwrap();
        // Crash during chunking: the stage is left running.
        store.begin_stage(id, Stage::Chunk).unwrap();

        store.recover_interrupted_jobs().unwrap();

        let book = store.get_book(id).unwrap().unwrap();
        assert_eq!(book.status, BookStatus::Extracted);

        let stages = store.stages(id).unwrap();
        let chunk = stages.iter().find(|run| run.stage == Stage::Chunk).unwrap();
        assert_eq!(chunk.status, StageStatus::Failed);
        assert!(
            chunk
                .message
                .as_deref()
                .unwrap_or_default()
                .contains("interrupted")
        );
    }

    #[test]
    fn rechunk_preserves_unchanged_embeddings_and_drops_removed_chunks() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let first = chunk("c1", "alpha", "explanation");
        let second = chunk("c2", "beta", "exercise");
        store
            .replace_chunks(id, &[first.clone(), second.clone()])
            .unwrap();
        store
            .replace_embeddings(
                id,
                "test-model",
                2,
                &[
                    (
                        first.chunk_id.clone(),
                        first.text_hash.clone(),
                        vec![1.0, 0.0],
                    ),
                    (
                        second.chunk_id.clone(),
                        second.text_hash.clone(),
                        vec![0.0, 1.0],
                    ),
                ],
            )
            .unwrap();
        assert_eq!(
            store
                .embeddings_for_model("test-model", &SearchFilters::default())
                .unwrap()
                .len(),
            2
        );

        // Replacing with the same chunk keeps its vector.
        store
            .replace_chunks(id, std::slice::from_ref(&first))
            .unwrap();
        let remaining = store
            .embeddings_for_model("test-model", &SearchFilters::default())
            .unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].0.chunk_id, first.chunk_id);

        // Removing all chunks drops the remaining vector.
        store.replace_chunks(id, &[]).unwrap();
        assert!(
            store
                .embeddings_for_model("test-model", &SearchFilters::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn embeddings_roundtrip_and_hybrid_search() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        store
            .replace_chunks(
                id,
                &[
                    chunk("c1", "alpha", "explanation"),
                    chunk("c2", "beta", "exercise"),
                ],
            )
            .unwrap();

        store
            .replace_embeddings(
                id,
                "test-model",
                2,
                &[
                    (
                        "c1".to_string(),
                        crate::chunk::content_hash("alpha"),
                        vec![1.0, 0.0],
                    ),
                    (
                        "c2".to_string(),
                        crate::chunk::content_hash("beta"),
                        vec![0.0, 1.0],
                    ),
                ],
            )
            .unwrap();

        assert_eq!(store.embedding_count(id).unwrap(), 2);
        assert_eq!(store.stats().unwrap().embeddings, 2);

        // BM25 finds nothing for "zzz"; the vector finds c2.
        let hits = store
            .search_hybrid(
                "zzz",
                &SearchFilters::default(),
                5,
                "test-model",
                Some(&[0.0, 1.0]),
            )
            .unwrap();
        assert!(hits.iter().any(|hit| hit.chunk_id == "c2"));

        // Both agree on c1 for this query.
        let hits = store
            .search_hybrid(
                "alpha",
                &SearchFilters::default(),
                5,
                "test-model",
                Some(&[1.0, 0.0]),
            )
            .unwrap();
        assert_eq!(hits[0].chunk_id, "c1");

        assert!(
            store
                .replace_embeddings(
                    id,
                    "test-model",
                    3,
                    &[("c1".into(), String::new(), vec![1.0, 0.0])]
                )
                .is_err()
        );
    }

    #[test]
    fn hybrid_abstains_without_keyword_support_when_dense_score_is_weak() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let passage = chunk("weak", "unrelated semantic passage", "explanation");
        store
            .replace_chunks(id, std::slice::from_ref(&passage))
            .unwrap();
        store
            .replace_embeddings(
                id,
                "test-model",
                2,
                &[(
                    passage.chunk_id.clone(),
                    passage.text_hash.clone(),
                    vec![1.0, 0.0],
                )],
            )
            .unwrap();

        assert!(
            store
                .search_hybrid(
                    "absent",
                    &SearchFilters::default(),
                    5,
                    "test-model",
                    Some(&[0.0, 1.0]),
                )
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store
                .search_hybrid(
                    "absent",
                    &SearchFilters::default(),
                    5,
                    "test-model",
                    Some(&[1.0, 0.0]),
                )
                .unwrap()
                .len(),
            1
        );
    }

    /// Deliberately materialized reference path for checking streaming semantics.
    fn reference_hybrid(
        store: &Store,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
        vector: &[f32],
    ) -> Vec<SearchHit> {
        let candidates = limit.saturating_mul(3).max(limit);
        let keyword = store.search(query, filters, candidates).unwrap();
        let mut semantic = store
            .embeddings_for_model("reference", filters)
            .unwrap()
            .into_iter()
            .filter(|(_, v)| v.len() == vector.len())
            .map(|(mut hit, v)| {
                let score = cosine(vector, v.iter().copied());
                hit.dense_score = Some(score);
                (score, hit)
            })
            .collect::<Vec<_>>();
        semantic.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| a.1.chunk_id.cmp(&b.1.chunk_id))
        });
        semantic.truncate(candidates);
        let keyword_empty = keyword.is_empty();
        fuse_hybrid_results(
            keyword,
            keyword_empty,
            semantic.into_iter().map(|(_, hit)| hit).collect(),
            limit,
            MIN_HYBRID_DENSE_SIMILARITY,
        )
        .unwrap()
    }

    #[test]
    fn streaming_hybrid_matches_materialized_reference_with_filters_and_citations() {
        let store = Store::open_in_memory().unwrap();
        let mut ids = Vec::new();
        for book_index in 0..2 {
            let book = Book::new(
                format!("reference-{book_index}"),
                format!("Reference {book_index}"),
                None,
                "math",
                Some(6),
                "en",
                format!("sha-{book_index}"),
            );
            let id = store.upsert_book(&book).unwrap();
            ids.push(id);
            let chunks = (0..120)
                .map(|index| {
                    let mut row = chunk(
                        &format!("reference-{book_index}-{index:03}"),
                        if index % 5 == 0 {
                            "needle keyword passage"
                        } else {
                            "semantic passage"
                        },
                        if index % 3 == 0 {
                            "exercise"
                        } else {
                            "explanation"
                        },
                    );
                    row.printed_pages = Some(format!("{index}"));
                    row.exercise_label = (index % 3 == 0).then(|| index.to_string());
                    row
                })
                .collect::<Vec<_>>();
            store.replace_chunks(id, &chunks).unwrap();
            let vectors = chunks
                .iter()
                .enumerate()
                .map(|(index, c)| {
                    (
                        c.chunk_id.clone(),
                        c.text_hash.clone(),
                        vec![((index * 17) % 113) as f32, (index % 7) as f32, 1.0],
                    )
                })
                .collect::<Vec<_>>();
            store
                .replace_embeddings(id, "reference", 3, &vectors)
                .unwrap();
        }
        let filters = [
            SearchFilters::default(),
            SearchFilters {
                book_id: Some(ids[0]),
                kind: None,
                ..Default::default()
            },
            SearchFilters {
                book_id: None,
                kind: Some("exercise".into()),
                ..Default::default()
            },
            SearchFilters {
                book_id: Some(ids[1]),
                kind: Some("explanation".into()),
                ..Default::default()
            },
            SearchFilters {
                book_ids: Some(vec![ids[0], ids[1]]),
                ..Default::default()
            },
            SearchFilters {
                book_ids: Some(vec![]),
                ..Default::default()
            },
        ];
        for filters in filters {
            for limit in [0, 1, 7, 20, 300] {
                for query in ["needle", "nomatch"] {
                    let vector = [0.8, 0.2, 0.1];
                    let actual = store
                        .search_hybrid(query, &filters, limit, "reference", Some(&vector))
                        .unwrap();
                    let expected = reference_hybrid(&store, query, &filters, limit, &vector);
                    assert_eq!(
                        serde_json::to_value(&actual).unwrap(),
                        serde_json::to_value(&expected).unwrap()
                    );
                    assert!(actual.iter().zip(&expected).all(|(a, b)| a.text == b.text));
                }
            }
        }
    }

    #[test]
    fn semantic_ties_have_stable_chunk_id_order_independent_of_insertion_order() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let chunks = (0..40)
            .rev()
            .map(|i| chunk(&format!("unit-{i:03}"), "body", "explanation"))
            .collect::<Vec<_>>();
        store.replace_chunks(id, &chunks).unwrap();
        let vectors = chunks
            .iter()
            .map(|c| (c.chunk_id.clone(), c.text_hash.clone(), vec![1.0, 0.0]))
            .collect::<Vec<_>>();
        store.replace_embeddings(id, "ties", 2, &vectors).unwrap();
        for _ in 0..10 {
            let hits = store
                .search_hybrid(
                    "nomatch",
                    &SearchFilters::default(),
                    5,
                    "ties",
                    Some(&[1.0, 0.0]),
                )
                .unwrap();
            assert_eq!(
                hits.iter()
                    .map(|hit| hit.chunk_id.as_str())
                    .collect::<Vec<_>>(),
                ["unit-000", "unit-001", "unit-002", "unit-003", "unit-004"]
            );
        }
    }

    #[test]
    fn multi_material_scope_applies_before_top_k_and_intersects_other_filters() {
        let mut store = Store::open_in_memory().unwrap();
        let mut ids = Vec::new();
        for (i, (subject, kind)) in [
            ("mathematics", "exercise"),
            ("English", "vocabulary"),
            ("geography", "table"),
            ("history", "explanation"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut book = sample();
            book.slug = format!("material-{i}");
            book.subject = subject.into();
            let id = store.upsert_book(&book).unwrap();
            let passage = chunk(&format!("passage-{i}"), "lesson evidence", kind);
            store
                .replace_chunks(id, std::slice::from_ref(&passage))
                .unwrap();
            store
                .replace_embeddings(
                    id,
                    "scope-test",
                    2,
                    &[(
                        passage.chunk_id,
                        passage.text_hash,
                        if i == 3 {
                            vec![0.0, 1.0]
                        } else {
                            vec![1.0, 0.0]
                        },
                    )],
                )
                .unwrap();
            ids.push(id);
        }
        for fts in [true, false] {
            store.fts = fts;
            let mut filters = SearchFilters {
                book_ids: Some(vec![ids[3]]),
                ..Default::default()
            };
            for hybrid in [false, true] {
                let hits = if hybrid {
                    store.search_hybrid("lesson", &filters, 1, "scope-test", Some(&[1.0, 0.0]))
                } else {
                    store.search("lesson", &filters, 1)
                }
                .unwrap();
                assert_eq!(hits.len(), 1);
                assert_eq!(hits[0].book_id, ids[3]);
                assert_eq!(hits[0].chunk_id, "passage-3");
            }
            filters.kind = Some("exercise".into());
            assert!(
                store
                    .search_hybrid("lesson", &filters, 1, "scope-test", Some(&[1.0, 0.0]))
                    .unwrap()
                    .is_empty()
            );
            filters.kind = None;
            filters.book_id = Some(ids[0]);
            assert!(store.search("lesson", &filters, 1).unwrap().is_empty());
            filters.book_id = None;
            filters.book_ids = Some(Vec::new());
            assert!(
                store
                    .search_hybrid("lesson", &filters, 1, "scope-test", Some(&[1.0, 0.0]))
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn keyword_fallback_always_honors_requested_hybrid_limit() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let chunks = (0..30)
            .map(|i| chunk(&format!("unit-{i}"), "needle", "explanation"))
            .collect::<Vec<_>>();
        store.replace_chunks(id, &chunks).unwrap();
        let vectors = chunks
            .iter()
            .map(|c| (c.chunk_id.clone(), c.text_hash.clone(), vec![1.0, 0.0]))
            .collect::<Vec<_>>();
        store.replace_embeddings(id, "test", 2, &vectors).unwrap();
        for (model, vector) in [
            ("missing", Some(&[1.0, 0.0][..])),
            ("test", None),
            ("test", Some(&[1.0, 0.0, 0.0][..])),
        ] {
            assert_eq!(
                store
                    .search_hybrid("needle", &SearchFilters::default(), 3, model, vector)
                    .unwrap()
                    .len(),
                3
            );
            assert!(
                store
                    .search_hybrid("needle", &SearchFilters::default(), 0, model, vector)
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn streaming_scan_skips_stale_wrong_model_and_malformed_vectors_but_keeps_zero_vectors() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let chunks = [
            "positive",
            "zero",
            "dimension",
            "trailing",
            "stale",
            "other-model",
        ]
        .map(|name| chunk(name, "body", "explanation"));
        store.replace_chunks(id, &chunks).unwrap();
        let vectors = chunks
            .iter()
            .map(|c| {
                (
                    c.chunk_id.clone(),
                    c.text_hash.clone(),
                    if c.chunk_id == "zero" {
                        vec![0.0, 0.0]
                    } else {
                        vec![1.0, 0.0]
                    },
                )
            })
            .collect::<Vec<_>>();
        store.replace_embeddings(id, "test", 2, &vectors).unwrap();
        store
            .conn
            .execute(
                "UPDATE embeddings SET vector = ?1 WHERE chunk_id = 'dimension'",
                params![vector_to_blob(&[1.0, 0.0, 0.0])],
            )
            .unwrap();
        let mut trailing = vector_to_blob(&[1.0, 0.0]);
        trailing.push(0xff);
        store
            .conn
            .execute(
                "UPDATE embeddings SET vector = ?1 WHERE chunk_id = 'trailing'",
                params![trailing],
            )
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE embeddings SET text_hash = 'stale' WHERE chunk_id = 'stale'",
                [],
            )
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE embeddings SET model = 'other' WHERE chunk_id = 'other-model'",
                [],
            )
            .unwrap();
        let hits = store
            .search_hybrid_with_floor(
                "nomatch",
                &SearchFilters::default(),
                20,
                "test",
                Some(&[1.0, 0.0]),
                0.0,
            )
            .unwrap();
        assert_eq!(
            hits.iter()
                .map(|hit| hit.chunk_id.as_str())
                .collect::<Vec<_>>(),
            ["positive", "zero"]
        );
        // With the default floor, the weak zero-similarity tail hit is filtered out.
        let filtered = store
            .search_hybrid(
                "nomatch",
                &SearchFilters::default(),
                20,
                "test",
                Some(&[1.0, 0.0]),
            )
            .unwrap();
        assert_eq!(
            filtered
                .iter()
                .map(|hit| hit.chunk_id.as_str())
                .collect::<Vec<_>>(),
            ["positive"]
        );
        // A zero query has no meaningful dense signal, so the conservative
        // no-keyword gate abstains even though a zero vector is a valid row.
        assert!(
            store
                .search_hybrid(
                    "nomatch",
                    &SearchFilters::default(),
                    20,
                    "test",
                    Some(&[0.0, 0.0]),
                )
                .unwrap()
                .is_empty()
        );
        assert!(
            store
                .search_hybrid("nomatch", &SearchFilters::default(), 20, "test", Some(&[]))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn invalid_blob_type_returns_an_error_without_panicking() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let c = chunk("invalid", "body", "explanation");
        store.replace_chunks(id, std::slice::from_ref(&c)).unwrap();
        store
            .replace_embeddings(id, "test", 2, &[(c.chunk_id, c.text_hash, vec![1.0, 0.0])])
            .unwrap();
        store
            .conn
            .execute("UPDATE embeddings SET vector = 'not a BLOB'", [])
            .unwrap();
        assert!(
            store
                .search_hybrid(
                    "nomatch",
                    &SearchFilters::default(),
                    20,
                    "test",
                    Some(&[1.0, 0.0])
                )
                .is_err()
        );
    }

    #[test]
    fn adjacent_chunks_and_distinct_chapters_match_full_scan() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let make = |cid: &str, ch: Option<&str>, pg: &str| Chunk {
            chunk_id: cid.into(),
            chapter: ch.map(str::to_string),
            section: None,
            pages: pg.into(),
            kind: "explanation".into(),
            tokens: 5,
            text: format!("text for {cid}"),
            text_hash: crate::chunk::content_hash(&format!("text for {cid}")),
            printed_pages: Some(format!("p{pg}")),
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: "test".into(),
            block_ids: Vec::new(),
        };
        let chunks = vec![
            make("c0", Some("Alpha"), "1"),
            make("c1", Some("Beta"), "2"),
            make("c2", Some("Alpha"), "3"),
            make("c3", None, "4"),
            make("c4", Some("Gamma"), "5"),
        ];
        store.replace_chunks(id, &chunks).unwrap();

        let mid = store.adjacent_chunks(id, "c2", 2).unwrap().unwrap();
        assert_eq!(
            mid.iter().map(|c| c.chunk_id.as_str()).collect::<Vec<_>>(),
            ["c0", "c1", "c3", "c4"]
        );
        let head = store.adjacent_chunks(id, "c0", 2).unwrap().unwrap();
        assert_eq!(
            head.iter().map(|c| c.chunk_id.as_str()).collect::<Vec<_>>(),
            ["c1", "c2"]
        );
        assert!(store.adjacent_chunks(id, "missing", 2).unwrap().is_none());

        let chapters = store.distinct_chapters(id).unwrap();
        assert_eq!(
            chapters,
            vec![
                ChapterOutline {
                    chapter: "Alpha".into(),
                    pages: "1".into(),
                    printed_pages: Some("p1".into()),
                },
                ChapterOutline {
                    chapter: "Beta".into(),
                    pages: "2".into(),
                    printed_pages: Some("p2".into()),
                },
                ChapterOutline {
                    chapter: "Gamma".into(),
                    pages: "5".into(),
                    printed_pages: Some("p5".into()),
                },
            ]
        );
    }

    #[test]
    fn trigram_fallback_finds_german_compounds_and_media_fts_skips_unreviewed_ai() {
        let store = Store::open_in_memory().unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let mut c1 = chunk("c1", "Passivbildung und Industrierevolution", "explanation");
        c1.chapter = Some("Ch1".into());
        c1.section = Some("S1".into());
        let mut c2 = chunk("c2", "Weiterführende Übungen zur Revolution", "exercise");
        c2.chapter = Some("Ch1".into());
        c2.section = Some("S1".into());
        let mut c3 = chunk("c3", "Anderes Thema", "explanation");
        c3.chapter = Some("Ch1".into());
        c3.section = Some("S2".into());
        store.replace_chunks(id, &[c1, c2, c3]).unwrap();

        let hits = store
            .search("Passiv", &SearchFilters::default(), 5)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].chunk_id, "c1");

        assert_eq!(
            store
                .section_neighbors(id, "c1", Some("Ch1"), Some("S1"))
                .unwrap(),
            (None, Some("c2".into()))
        );
        assert_eq!(
            store
                .section_neighbors(id, "c2", Some("Ch1"), Some("S1"))
                .unwrap(),
            (Some("c1".into()), None)
        );

        store
            .replace_figures(
                id,
                &[
                    FigureRow {
                        figure_id: "fig-source".into(),
                        page: 2,
                        path: "figures/p0002-f01.png".into(),
                        caption: Some("Karte des Wiener Kongresses 1815".into()),
                        ..Default::default()
                    },
                    FigureRow {
                        figure_id: "fig-draft".into(),
                        page: 3,
                        path: "figures/p0003-f01.png".into(),
                        caption: Some("Ungeprüfter Kongress Entwurf".into()),
                        ai_generated: true,
                        reviewed: false,
                        ..Default::default()
                    },
                ],
            )
            .unwrap();
        store
            .sync_media_fts(
                id,
                &[
                    crate::MediaDescription {
                        media_id: "page:5".into(),
                        text: "Politische Karikatur zur Revolution 1848".into(),
                        reviewed: true,
                        ..Default::default()
                    },
                    crate::MediaDescription {
                        media_id: "page:6".into(),
                        text: "Ungeprüfte Karikatur".into(),
                        ai_generated: true,
                        reviewed: false,
                        ..Default::default()
                    },
                ],
            )
            .unwrap();

        let kongress = store
            .search_media("Kongress", &SearchFilters::default(), 5)
            .unwrap();
        assert_eq!(kongress.len(), 1);
        assert_eq!(kongress[0].media_id, "fig-source");

        let karikatur = store
            .search_media("Karikatur", &SearchFilters::default(), 5)
            .unwrap();
        assert_eq!(karikatur.len(), 1);
        assert_eq!(karikatur[0].media_id, "page:5");
        assert_eq!(karikatur[0].position, 5);

        // Updating a figure must not drop approved media descriptions from FTS.
        store
            .set_figure_caption("fig-source", "Neue Karte des Kongresses", false)
            .unwrap();
        let karikatur = store
            .search_media("Karikatur", &SearchFilters::default(), 5)
            .unwrap();
        assert_eq!(karikatur.len(), 1);
        assert_eq!(karikatur[0].media_id, "page:5");

        // Metadata edits and full FTS rebuilds must keep approved overlays.
        store
            .update_book_meta(id, "Renamed", "English", Some(7), "en", "book", &[])
            .unwrap();
        store.rebuild_fts().unwrap();
        let karikatur = store
            .search_media("Karikatur", &SearchFilters::default(), 5)
            .unwrap();
        assert_eq!(karikatur.len(), 1);
        assert_eq!(karikatur[0].media_id, "page:5");
        assert_eq!(karikatur[0].position, 5);
    }

    #[test]
    fn vector_cache_matches_streaming_search_and_invalidates_on_writes() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("state.sqlite");
        let store = Store::open(&db_path).unwrap();

        let mut b1 = sample();
        b1.slug = "b1".into();
        let id1 = store.upsert_book(&b1).unwrap();
        let mut b2 = sample();
        b2.slug = "b2".into();
        let id2 = store.upsert_book(&b2).unwrap();

        let c1 = chunk("c1", "Unrelated text alpha", "explanation");
        let c2 = chunk("c2", "Unrelated text beta", "exercise");
        let c3 = chunk("c3", "Unrelated text gamma", "explanation");
        store
            .replace_chunks(id1, &[c1.clone(), c2.clone()])
            .unwrap();
        store
            .replace_chunks(id2, std::slice::from_ref(&c3))
            .unwrap();

        // 11 dimensions exercises both the 8-lane SIMD chunk loop and remainder loop.
        let mut v1 = vec![0.0_f32; 11];
        v1[0] = 3.0;
        v1[9] = 4.0;
        let mut v2 = vec![0.0_f32; 11]; // zero vector must score 0.0
        v2[1] = 0.0;
        let mut v3 = vec![0.0_f32; 11];
        v3[0] = 1.0;
        v3[10] = 1.0;

        store
            .replace_embeddings(
                id1,
                "m",
                11,
                &[
                    (c1.chunk_id.clone(), c1.text_hash.clone(), v1),
                    (c2.chunk_id.clone(), c2.text_hash.clone(), v2),
                ],
            )
            .unwrap();
        store
            .replace_embeddings(
                id2,
                "m",
                11,
                &[(c3.chunk_id.clone(), c3.text_hash.clone(), v3)],
            )
            .unwrap();

        let mut query = vec![0.0_f32; 11];
        query[0] = 1.0;
        query[9] = 1.0;

        let mut cache = VectorCache::default();
        for filters in [
            SearchFilters::default(),
            SearchFilters {
                book_id: Some(id2),
                ..Default::default()
            },
            SearchFilters {
                kind: Some("exercise".into()),
                ..Default::default()
            },
            SearchFilters {
                book_ids: Some(vec![id1]),
                ..Default::default()
            },
            SearchFilters {
                book_ids: Some(vec![]),
                ..Default::default()
            },
        ] {
            let reference = store
                .search_hybrid("nonexistent", &filters, 5, "m", Some(&query))
                .unwrap();
            let cached = store
                .search_hybrid_with_cache(
                    &db_path,
                    "nonexistent",
                    &filters,
                    5,
                    "m",
                    Some(&query),
                    &mut cache,
                )
                .unwrap();
            assert_eq!(reference.len(), cached.len());
            for (lhs, rhs) in reference.iter().zip(&cached) {
                assert_eq!(lhs.chunk_id, rhs.chunk_id);
                assert!((lhs.score - rhs.score).abs() < 1e-5);
            }
        }

        // Write a stronger embedding to id2 and verify cache invalidates automatically.
        let mut v3_updated = vec![0.0_f32; 11];
        v3_updated[0] = 10.0;
        v3_updated[9] = 10.0;
        store
            .replace_embeddings(
                id2,
                "m",
                11,
                &[(c3.chunk_id.clone(), c3.text_hash.clone(), v3_updated)],
            )
            .unwrap();
        let after = store
            .search_hybrid_with_cache(
                &db_path,
                "nonexistent",
                &SearchFilters::default(),
                5,
                "m",
                Some(&query),
                &mut cache,
            )
            .unwrap();
        assert_eq!(after[0].chunk_id, "c3");
    }

    #[test]
    fn query_terms_drops_question_noise_and_keeps_unit_numbers() {
        assert_eq!(
            query_terms("How do you form the passive?"),
            vec!["form", "passive"]
        );
        assert_eq!(
            query_terms("What is the final task of Unit 2?"),
            vec!["final", "task", "Unit", "2"]
        );
        assert_eq!(
            query_terms("Unterschied zwischen BRD und DDR"),
            vec!["BRD", "DDR"]
        );
        assert_eq!(
            query_terms("Wie funktioniert eine Karikaturenanalyse?"),
            vec!["Karikaturenanalyse"]
        );
    }

    #[test]
    fn fuse_hybrid_results_filters_weak_semantic_tail_when_keyword_empty() {
        let make = |id: &str, dense: f32| SearchHit {
            chunk_id: id.into(),
            book_id: 1,
            book_slug: "book".into(),
            book_title: "Book".into(),
            chapter: None,
            section: None,
            pages: "1".into(),
            kind: "explanation".into(),
            printed_pages: None,
            exercise_label: None,
            text: "text".into(),
            snippet: "text".into(),
            score: 0.0,
            dense_score: Some(dense),
            source_file: "source.pdf".into(),
            source_location: crate::SourceFormat::Pdf.location("1", None),
        };
        let semantic = vec![
            make("strong", 0.62),
            make("border", 0.45),
            make("weak", 0.21),
        ];
        let fused = fuse_hybrid_results(Vec::new(), true, semantic, 10, 0.45).unwrap();
        let ids: Vec<&str> = fused.iter().map(|h| h.chunk_id.as_str()).collect();
        assert_eq!(ids, vec!["strong", "border"]);
    }

    #[test]
    fn clean_snippet_breaks_on_word_boundary() {
        let s = clean_snippet("Alpha beta gamma delta epsilon zeta eta", 18);
        assert!(s.ends_with(" …"));
        assert!(!s.contains("del …"));
        assert_eq!(clean_snippet("short text", 20), "short text");
    }

    #[test]
    fn delete_book_cleans_fts_trigram_and_media_indexes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("state.sqlite")).unwrap();
        let book = Book::new("b", "History", None, "Geschichte", Some(9), "de", "sha1");
        let id = store.upsert_book(&book).unwrap();
        let chunk = Chunk {
            chunk_id: "b-c1".into(),
            chapter: Some("Ch 1".into()),
            section: None,
            pages: "1".into(),
            kind: "explanation".into(),
            tokens: 5,
            text: "Mauerbau Berlin 1961".into(),
            text_hash: "h1".into(),
            printed_pages: Some("1".into()),
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: "0.4.0".into(),
            block_ids: Vec::new(),
        };
        store.replace_chunks(id, &[chunk]).unwrap();
        store
            .replace_figures(
                id,
                &[FigureRow {
                    figure_id: "b-p0001-f01".into(),
                    page: 1,
                    path: "figures/p0001-f01.png".into(),
                    width: 100,
                    height: 100,
                    caption: Some("Berliner Mauer Foto".into()),
                    ai_draft: None,
                    revisions: Vec::new(),
                    reviewed: false,
                    ai_generated: false,
                    provenance: Default::default(),
                }],
            )
            .unwrap();
        store.sync_media_fts(id, &[]).unwrap();

        store.delete_book(id).unwrap();
        let fts_count: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM chunks_fts", [], |r| r.get(0))
            .unwrap();
        let tri_count: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM chunks_trigram_fts", [], |r| r.get(0))
            .unwrap();
        let media_count: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM media_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!((fts_count, tri_count, media_count), (0, 0, 0));
    }

    #[test]
    fn search_media_prefers_all_terms_before_or_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("state.sqlite")).unwrap();
        let book = Book::new("b", "History", None, "Geschichte", Some(9), "de", "sha1");
        let id = store.upsert_book(&book).unwrap();
        store
            .replace_figures(
                id,
                &[
                    FigureRow {
                        figure_id: "b-p0001-f01".into(),
                        page: 1,
                        path: "figures/f1.png".into(),
                        width: 100,
                        height: 100,
                        caption: Some("Karikatur zur Berliner Mauer".into()),
                        ai_draft: None,
                        revisions: Vec::new(),
                        reviewed: false,
                        ai_generated: false,
                        provenance: Default::default(),
                    },
                    FigureRow {
                        figure_id: "b-p0002-f01".into(),
                        page: 2,
                        path: "figures/f2.png".into(),
                        width: 100,
                        height: 100,
                        caption: Some("Karikatur zur Bundestagswahl".into()),
                        ai_draft: None,
                        revisions: Vec::new(),
                        reviewed: false,
                        ai_generated: false,
                        provenance: Default::default(),
                    },
                ],
            )
            .unwrap();
        store.sync_media_fts(id, &[]).unwrap();

        let hits = store
            .search_media("Karikatur Mauer", &SearchFilters::default(), 10)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].media_id, "b-p0001-f01");

        let fallback = store
            .search_media("Karikatur Marsmission", &SearchFilters::default(), 10)
            .unwrap();
        assert_eq!(fallback.len(), 2);
    }
}
