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
mod books;
mod jobs;
mod media;
mod query_helpers;
mod search;

pub use jobs::recover_interrupted_jobs_for_vault;
pub use query_helpers::query_terms;
use query_helpers::*;

pub const MIN_HYBRID_DENSE_SIMILARITY: f32 = 0.45;
/// Minimum keyword/dense candidate pool per branch in hybrid search before RRF.
/// Keeps strong title/section hits ranked 16-40 in dense similarity from being
/// dropped on small `limit` queries.
pub const HYBRID_CANDIDATE_FLOOR: usize = 40;

pub fn hybrid_candidate_count(limit: usize) -> usize {
    limit.saturating_mul(4).max(HYBRID_CANDIDATE_FLOOR)
}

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
    revisions    TEXT NOT NULL DEFAULT '[]',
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
    block_ids        TEXT NOT NULL DEFAULT '[]',
    role             TEXT NOT NULL DEFAULT 'main'
);

CREATE TABLE IF NOT EXISTS embeddings (
    chunk_id  TEXT PRIMARY KEY,
    book_id   INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    model     TEXT NOT NULL,
    dim       INTEGER NOT NULL,
    vector    BLOB NOT NULL,
    text_hash TEXT NOT NULL DEFAULT '',
    input_hash TEXT NOT NULL DEFAULT '',
    embed_title TEXT NOT NULL DEFAULT '',
    embed_context TEXT NOT NULL DEFAULT ''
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
    tags,
    exercise_label,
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
    tags,
    exercise_label,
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

/// One stored vector row: public passage hash, internal input freshness
/// fingerprint, and the float vector.
#[derive(Debug, Clone)]
pub struct StoredEmbedding {
    pub text_hash: String,
    pub input_hash: String,
    pub vector: Vec<f32>,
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
    /// Explicit `role:front_matter` / `role:contents` search or an equivalent
    /// caller may retrieve navigation/boilerplate units outside reference-
    /// intent queries. Never enabled by the GUI's ordinary search path.
    pub include_non_content: bool,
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

    fn matches(
        &self,
        book_id: i64,
        kind: &str,
        role: crate::structure::SectionRole,
        keep_non_content: bool,
    ) -> bool {
        self.book_id.is_none_or(|id| id == book_id)
            && self.kind.as_deref().is_none_or(|k| k == kind)
            && self
                .book_ids
                .as_ref()
                .is_none_or(|ids| ids.contains(&book_id))
            && (keep_non_content || !role.is_non_content())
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
    /// Canonical role of this unit (main, front_matter, contents, vocabulary,
    /// solutions, appendix, skills). Non-content roles are omitted from
    /// ordinary searches unless the query asks for reference material.
    #[serde(default)]
    pub role: crate::structure::SectionRole,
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
    /// Which media field caused the match: `figure_label`, `figure_caption`
    /// or `media_description`.
    pub match_source: String,
    /// Deterministic short labels extracted inside a figure box (not prose).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extracted_labels: Vec<String>,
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
           {role} AS role, {source_file} AS source_file, e.vector
    FROM embeddings e
    JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
    JOIN books b ON b.id = e.book_id
    WHERE e.model = ?1
      AND {fresh}
      AND (?2 IS NULL OR e.book_id = ?2)
      AND (?3 IS NULL OR c.kind = ?3)
      AND (?4 IS NULL OR e.book_id IN (SELECT value FROM json_each(?4)))
"#;

const EMBEDDINGS_SCAN_QUERY: &str = r#"
    SELECT e.chunk_id, e.vector
    FROM embeddings e
    JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
    JOIN books b ON b.id = e.book_id
    WHERE e.model = ?1
      AND {fresh}
      AND (?2 IS NULL OR e.book_id = ?2)
      AND (?3 IS NULL OR c.kind = ?3)
      AND (?4 IS NULL OR e.book_id IN (SELECT value FROM json_each(?4)))
      AND (?5 != 0 OR {role} NOT IN ('front_matter', 'contents'))
"#;

const VECTOR_CACHE_QUERY: &str = r#"
    SELECT e.chunk_id, e.book_id, c.kind, e.vector, {role} AS role
    FROM embeddings e
    JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
    JOIN books b ON b.id = e.book_id
    WHERE e.model = ?1
      AND {fresh}
"#;

const MAX_VECTOR_CACHE_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
struct CachedVector {
    chunk_id: String,
    book_id: i64,
    kind: String,
    role: crate::structure::SectionRole,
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
    /// SQLite connection-local change counter; catches external commits on the
    /// long-lived MCP connection.
    data_version: i64,
    /// SQLite database header file-change counter (bytes 24..28, big-endian),
    /// which works even for fresh read-only connections.
    db_change_counter: u32,
}

fn path_change_counter(path: &Path) -> u32 {
    let Ok(mut file) = std::fs::File::open(path) else {
        return 0;
    };
    let mut header = [0u8; 100];
    use std::io::Read;
    if file.read_exact(&mut header).is_err() {
        return 0;
    }
    u32::from_be_bytes([header[24], header[25], header[26], header[27]])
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

    #[allow(clippy::too_many_arguments)]
    fn search_semantic(
        &mut self,
        store: &Store,
        db_path: &Path,
        model: &str,
        filters: &SearchFilters,
        query: &[f32],
        limit: usize,
        keep_non_content: bool,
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
                return store.search_semantic_with_role_filter(
                    model,
                    filters,
                    query,
                    limit,
                    keep_non_content,
                );
            }
            self.load(store, db_path, model, query.len(), signature)?;
        }
        if self.dim != query.len() {
            return store.search_semantic_with_role_filter(
                model,
                filters,
                query,
                limit,
                keep_non_content,
            );
        }

        let query_unit = normalize_vector(query);
        let mut best: BinaryHeap<ScoredChunk> = BinaryHeap::new();
        for entry in &self.entries {
            if !filters.matches(entry.book_id, &entry.kind, entry.role, keep_non_content) {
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
        let mut stmt = store.conn.prepare(
            &VECTOR_CACHE_QUERY
                .replace("{fresh}", store.embedding_fresh_condition())
                .replace("{role}", store.chunk_role_column()),
        )?;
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
            let role_str: Option<String> = row.get(4)?;
            let role = role_str
                .as_deref()
                .map(crate::structure::SectionRole::from_db)
                .unwrap_or(crate::structure::SectionRole::Main);
            entries.push(CachedVector {
                chunk_id: row.get(0)?,
                book_id: row.get(1)?,
                kind: row.get(2)?,
                role,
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
           {role} AS role, {source_file} AS source_file
    FROM chunks c
    JOIN books b ON b.id = c.book_id
    WHERE c.chunk_id IN (SELECT value FROM json_each(?1))
"#;

fn fts_has_columns(conn: &Connection, table: &str, required: &[&str]) -> bool {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) else {
        return false;
    };
    let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(1)) else {
        return false;
    };
    let columns: Vec<String> = rows.filter_map(|row| row.ok()).collect();
    required
        .iter()
        .all(|column| columns.iter().any(|name| name == column))
}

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
    chunk_roles: bool,
    figure_provenance: bool,
    figure_revisions: bool,
    embedding_input_hash: bool,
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
            chunk_roles: false,
            figure_provenance: false,
            figure_revisions: false,
            embedding_input_hash: false,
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
            chunk_roles: false,
            figure_provenance: false,
            figure_revisions: false,
            embedding_input_hash: false,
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
        // Older caches without tags/exercise_label columns still answer MATCH
        // queries with the same snippet/text columns; extra bm25 weights are
        // ignored by SQLite. Only writable opens migrate the schema.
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
        // Old caches have no persisted role column; read-only access falls back
        // to `main` until the next writable open or `lore rescan` migrates it.
        let chunk_roles = conn.prepare("SELECT role FROM chunks LIMIT 0").is_ok();
        let figure_provenance = conn
            .prepare("SELECT provenance FROM figures LIMIT 0")
            .is_ok();
        let figure_revisions = conn
            .prepare("SELECT revisions FROM figures LIMIT 0")
            .is_ok();
        let embedding_input_hash = conn
            .prepare("SELECT input_hash FROM embeddings LIMIT 0")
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
            chunk_roles,
            figure_provenance,
            figure_revisions,
            embedding_input_hash,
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
        if !columns.iter().any(|column| column == "revisions") {
            self.conn.execute(
                "ALTER TABLE figures ADD COLUMN revisions TEXT NOT NULL DEFAULT '[]'",
                [],
            )?;
        }
        self.figure_provenance = true;
        self.figure_revisions = true;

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
            ("role", "TEXT NOT NULL DEFAULT 'main'"),
        ] {
            if !chunk_columns.iter().any(|existing| existing == column) {
                self.conn.execute(
                    &format!("ALTER TABLE chunks ADD COLUMN {column} {definition}"),
                    [],
                )?;
            }
        }
        self.chunk_block_ids = true;
        self.chunk_roles = true;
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
        for (column, definition) in [
            ("input_hash", "TEXT NOT NULL DEFAULT ''"),
            ("embed_title", "TEXT NOT NULL DEFAULT ''"),
            ("embed_context", "TEXT NOT NULL DEFAULT ''"),
        ] {
            if !embedding_columns.iter().any(|existing| existing == column) {
                self.conn.execute(
                    &format!("ALTER TABLE embeddings ADD COLUMN {column} {definition}"),
                    [],
                )?;
            }
        }
        self.embedding_input_hash = true;
        // Explicit migration for legacy vectors: record the current model input
        // as their fingerprint so existing indexes stay usable without running
        // the embedding model. Only rows whose passage hash still matches are
        // baseline-adopted; stale rows stay un-fingerprinted and are re-embedded
        // on the next explicit or scheduled embedding run.
        self.backfill_embedding_inputs()?;

        // Older caches lack the metadata columns in their FTS tables. They stay
        // usable read-only via LIKE search; writable opens drop and rebuild the
        // virtual tables below.
        if !fts_has_columns(&self.conn, "chunks_fts", &["tags", "exercise_label"]) {
            let _ = self.conn.execute_batch(
                "DROP TABLE IF EXISTS chunks_fts; DROP TABLE IF EXISTS chunks_trigram_fts;",
            );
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
                    r#"INSERT INTO chunks_fts
                           (chunk_id, title, subject, chapter, section, text, tags, exercise_label)
                       SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text,
                              b.tags, c.exercise_label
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
                    r#"INSERT INTO chunks_trigram_fts
                           (chunk_id, title, subject, chapter, section, text, tags, exercise_label)
                       SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text,
                              b.tags, c.exercise_label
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

    // --------------------------------------------------------------- chunks

    pub fn replace_chunks(&self, book_id: i64, chunks: &[Chunk]) -> Result<usize> {
        self.replace_chunks_with_roles(book_id, chunks, None)
    }

    /// Replace chunks and optionally store each unit's canonical section role.
    pub fn replace_chunks_with_roles(
        &self,
        book_id: i64,
        chunks: &[Chunk],
        roles: Option<&[crate::structure::SectionRole]>,
    ) -> Result<usize> {
        if let Some(roles) = roles
            && roles.len() != chunks.len()
        {
            return Err(CoreError::msg(format!(
                "chunk role count mismatch: {} roles for {} chunks",
                roles.len(),
                chunks.len()
            )));
        }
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
        // Preserve vectors across re-chunking only when the exact embedding
        // input is unchanged. Chunk ids hash chapter/section, so outline or
        // manual structure changes alter ids even when the model input (title,
        // effective section-or-chapter context, text) is identical.
        {
            let new_ids: std::collections::HashSet<&str> =
                chunks.iter().map(|chunk| chunk.chunk_id.as_str()).collect();
            let title: Option<String> = tx
                .query_row(
                    "SELECT title FROM books WHERE id = ?1",
                    params![book_id],
                    |row| row.get(0),
                )
                .optional()?;
            let existing: HashMap<String, String> = {
                // Only transfer proven inputs. Migration deliberately leaves
                // stale legacy rows without a fingerprint; deriving one here
                // from today's chunk would incorrectly certify the old vector.
                let mut stmt = tx.prepare(
                    "SELECT e.chunk_id, e.input_hash FROM embeddings e
                     JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
                     WHERE e.book_id = ?1 AND e.input_hash != '' AND e.text_hash = c.text_hash",
                )?;
                let rows = stmt.query_map(params![book_id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
                rows.collect::<rusqlite::Result<HashMap<_, _>>>()?
            };
            if let Some(title) = title
                && !existing.is_empty()
                && !chunks.is_empty()
            {
                let mut movable: HashMap<&str, &str> = HashMap::new();
                for (old_id, stored_input) in &existing {
                    if new_ids.contains(old_id.as_str()) {
                        continue;
                    }
                    movable.entry(stored_input).or_insert(old_id);
                }
                for chunk in chunks {
                    if existing.contains_key(&chunk.chunk_id) {
                        continue;
                    }
                    let context = crate::chunk::embedding_context(
                        chunk.chapter.as_deref(),
                        chunk.section.as_deref(),
                    );
                    let input_hash =
                        crate::chunk::embedding_input_hash(&title, &context, &chunk.text);
                    if let Some(old_id) = movable.remove(input_hash.as_str()) {
                        let text_hash = if chunk.text_hash.is_empty() {
                            crate::chunk::content_hash(&chunk.text)
                        } else {
                            chunk.text_hash.clone()
                        };
                        tx.execute(
                            "UPDATE embeddings
                             SET chunk_id = ?1, text_hash = ?2, input_hash = ?3,
                                 embed_title = ?4, embed_context = ?5
                             WHERE book_id = ?6 AND chunk_id = ?7",
                            params![
                                chunk.chunk_id,
                                text_hash,
                                input_hash,
                                title,
                                context,
                                book_id,
                                old_id
                            ],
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

        let book_meta: Option<(String, String, String)> = if self.fts || self.trigram_fts {
            tx.query_row(
                "SELECT title, subject, tags FROM books WHERE id = ?1",
                params![book_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
        } else {
            None
        };

        {
            let mut insert_chunk = tx.prepare_cached(
                r#"INSERT INTO chunks
                   (book_id, chunk_id, chapter, section, pages, kind, tokens, text, text_hash,
                    printed_pages, exercise_label, solution_unit_id, pipeline_version, block_ids, role)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)"#,
            )?;
            let mut insert_fts = if self.fts && book_meta.is_some() {
                Some(tx.prepare_cached(
                    "INSERT INTO chunks_fts
                     (chunk_id, title, subject, chapter, section, text, tags, exercise_label)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )?)
            } else {
                None
            };
            let mut insert_trigram = if self.trigram_fts && book_meta.is_some() {
                Some(tx.prepare_cached(
                    "INSERT INTO chunks_trigram_fts
                     (chunk_id, title, subject, chapter, section, text, tags, exercise_label)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )?)
            } else {
                None
            };

            for (index, chunk) in chunks.iter().enumerate() {
                let role = roles
                    .and_then(|roles| roles.get(index))
                    .copied()
                    .unwrap_or_default();
                insert_chunk.execute(params![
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
                    role.as_str(),
                ])?;

                if let Some((title, subject, tags)) = &book_meta {
                    if let Some(stmt) = &mut insert_fts {
                        stmt.execute(params![
                            chunk.chunk_id,
                            title,
                            subject,
                            chunk.chapter,
                            chunk.section,
                            chunk.text,
                            tags,
                            chunk.exercise_label,
                        ])?;
                    }
                    if let Some(stmt) = &mut insert_trigram {
                        stmt.execute(params![
                            chunk.chunk_id,
                            title,
                            subject,
                            chunk.chapter,
                            chunk.section,
                            chunk.text,
                            tags,
                            chunk.exercise_label,
                        ])?;
                    }
                }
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
}

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;
