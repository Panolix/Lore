//! `vault.json` and per-book `book.json`: the master copy of everything a
//! consumer needs. SQLite is a rebuildable cache; losing `.lore/` must never
//! lose the library list, metadata, tags or citations.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::db::Store;
use crate::error::Result;
use crate::model::{Book, BookStatus, now};
use crate::vault::Vault;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultFile {
    pub schema_version: u32,
    pub vault_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub app_version: String,
}

impl VaultFile {
    pub fn new(app_version: impl Into<String>) -> Self {
        let stamp = now();
        Self {
            schema_version: SCHEMA_VERSION,
            vault_id: format!("vault-{}", &crate::chunk::content_hash(&stamp)[..12]),
            created_at: stamp.clone(),
            updated_at: stamp,
            app_version: app_version.into(),
        }
    }
}

/// Load `vault.json`, creating it on first use. The file is deliberately small:
/// it identifies the vault and records the schema version, not the books.
pub fn ensure_vault_file(root: &Path, app_version: &str) -> Result<VaultFile> {
    let path = root.join("vault.json");
    if path.is_file() {
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<VaultFile>(crate::fsutil::strip_bom(&text)) {
                Ok(file) => return Ok(file),
                Err(error) => {
                    eprintln!(
                        "warning: {} is not a valid vault file ({error}); preserving it before creating a new one",
                        path.display()
                    );
                    preserve_corrupt_file(&path);
                }
            },
            Err(error) => {
                eprintln!(
                    "warning: cannot read {} ({error}); preserving it before creating a new one",
                    path.display()
                );
                preserve_corrupt_file(&path);
            }
        }
    }

    let file = VaultFile::new(app_version);
    crate::fsutil::write_json_atomic(&path, &file)?;
    Ok(file)
}

/// Keep an unreadable master file as `.corrupt` (or `.corrupt.N`) instead of
/// silently overwriting its old identity.
fn preserve_corrupt_file(path: &Path) {
    let base = path.with_extension("json.corrupt");
    let mut target = base.clone();
    let mut suffix = 2u32;
    while target.exists() {
        target = base.with_file_name(format!(
            "{}.{suffix}",
            base.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("vault.json.corrupt")
        ));
        suffix += 1;
    }
    let _ = std::fs::rename(path, target);
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BookCounts {
    #[serde(default)]
    pub chunks: usize,
    #[serde(default)]
    pub figures: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookFile {
    pub schema_version: u32,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub grade: Option<u8>,
    #[serde(default)]
    pub grades: Vec<u8>,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub material_type: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Optional backend override, not a report of the last extraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extractor: Option<crate::config::Extractor>,
    #[serde(default)]
    pub source_sha256: String,
    #[serde(default)]
    pub source_file: String,
    #[serde(default)]
    pub page_count: u32,
    #[serde(default)]
    pub char_count: u64,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub added_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub pipeline_version: String,
    #[serde(default)]
    pub counts: BookCounts,
}

impl BookFile {
    pub fn from_book(book: &Book, pipeline_version: &str) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            slug: book.slug.clone(),
            title: book.title.clone(),
            author: book.author.clone(),
            subject: book.subject.clone(),
            grade: book.grade,
            grades: book.grades.clone(),
            language: book.language.clone(),
            material_type: book.material_type.clone(),
            tags: book.tags.clone(),
            extractor: book.extractor,
            source_sha256: book.source_sha256.clone(),
            source_file: book.source_file.clone(),
            page_count: book.page_count,
            char_count: book.char_count,
            status: book.status.as_str().to_string(),
            added_at: book.added_at.clone(),
            updated_at: now(),
            pipeline_version: pipeline_version.to_string(),
            counts: BookCounts {
                chunks: book.chunk_count,
                figures: book.figure_count,
            },
        }
    }

    pub fn to_book(&self) -> Book {
        let mut book = Book::new(
            self.slug.clone(),
            self.title.clone(),
            self.author.clone(),
            self.subject.clone(),
            self.grade,
            self.language.clone(),
            self.source_sha256.clone(),
        );
        book.material_type = if self.material_type.is_empty() {
            "book".to_string()
        } else {
            self.material_type.clone()
        };
        book.grades = self.grades.clone();
        book.tags = self.tags.clone();
        book.extractor = self.extractor;
        book.source_file = if self.source_file.is_empty() {
            "source.pdf".into()
        } else {
            self.source_file.clone()
        };
        book.page_count = self.page_count;
        book.char_count = self.char_count;
        book.status = self.status.parse().unwrap_or(BookStatus::Extracted);
        book.added_at = self.added_at.clone();
        book.updated_at = self.updated_at.clone();
        book.chunk_count = self.counts.chunks;
        book.figure_count = self.counts.figures;
        book
    }
}

pub fn book_file_path(book_dir: &Path) -> std::path::PathBuf {
    book_dir.join("book.json")
}

pub fn read_book_file(book_dir: &Path) -> Result<Option<BookFile>> {
    let path = book_file_path(book_dir);
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)?;
    let file: BookFile = serde_json::from_str(crate::fsutil::strip_bom(&text))?;
    crate::source_path(book_dir, &file.source_file)?;
    Ok(Some(file))
}

pub fn write_book_file(book_dir: &Path, book: &Book, pipeline_version: &str) -> Result<()> {
    let file = BookFile::from_book(book, pipeline_version);
    crate::fsutil::write_json_atomic(&book_file_path(book_dir), &file)
}

/// Write `book.json` without pretending a metadata edit or cache rebuild was
/// a new extraction. Preserves the existing pipeline version when present.
pub fn write_book_file_preserving(book_dir: &Path, book: &Book) -> Result<()> {
    let version = read_book_file(book_dir)?
        .map(|file| file.pipeline_version)
        .filter(|version| !version.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    write_book_file(book_dir, book, &version)
}

/// True when `book.json` declares a schema newer than this build understands.
/// Such a master file is opaque: migrations and rescans must leave it (and its
/// companion master files) byte-for-byte untouched.
fn book_file_is_newer_schema(book_dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(book_file_path(book_dir)) else {
        return false;
    };
    serde_json::from_str::<serde_json::Value>(crate::fsutil::strip_bom(&text))
        .ok()
        .and_then(|value| {
            value
                .get("schema_version")
                .and_then(|version| version.as_u64())
        })
        .is_some_and(|version| version > u64::from(SCHEMA_VERSION))
}

/// One-time upgrade of the on-disk master files after metadata migrations.
/// DB rows may gain grades or lose OCR-noise tags before `book.json` does;
/// exports and agents read `book.json`, so the two must agree. Existing
/// `pipeline_version` is preserved: this is not a re-extraction.
pub fn sync_book_files_once(vault: &Vault, store: &Store) -> Result<bool> {
    let marker = vault.cache_dir().join("book-files-1.3.synced");
    if marker.exists() {
        return Ok(false);
    }
    // A stale cache row must never recreate a missing vault or book folder
    // (for example an unmounted external drive or synced folder).
    if !vault.root().is_dir() {
        return Ok(false);
    }
    for book in store.list_books()? {
        let dir = vault.book_dir(&book.slug);
        if !dir.is_dir() {
            continue;
        }
        if book_file_is_newer_schema(&dir) {
            eprintln!(
                "warning: {} uses a newer schema; this Lore build will not rewrite it.",
                book_file_path(&dir).display()
            );
            continue;
        }
        let version = read_book_file(&dir)?
            .map(|file| file.pipeline_version)
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
        write_book_file(&dir, &book, &version)?;
    }
    crate::fsutil::write_text_atomic(&marker, "1")?;
    Ok(true)
}

/// Legacy vaults only had `meta.json` from the sidecar. Build a minimal
/// `book.json` from it so a rescan can adopt them.
pub fn legacy_book_file(book_dir: &Path) -> Option<BookFile> {
    let meta_path = book_dir.join("meta.json");
    let text = std::fs::read_to_string(meta_path).ok()?;
    let meta: serde_json::Value = serde_json::from_str(crate::fsutil::strip_bom(&text)).ok()?;
    let slug = book_dir.file_name()?.to_str()?.to_string();
    let title = meta
        .get("title")
        .and_then(|value| value.as_str())
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(&slug)
        .to_string();

    Some(BookFile {
        schema_version: SCHEMA_VERSION,
        slug,
        title,
        author: meta
            .get("author")
            .and_then(|value| value.as_str())
            .map(str::to_string),
        subject: String::new(),
        grade: None,
        grades: Vec::new(),
        language: String::new(),
        material_type: "book".to_string(),
        tags: Vec::new(),
        extractor: None,
        source_sha256: meta
            .get("source_sha256")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string(),
        source_file: meta
            .get("source")
            .and_then(|value| value.as_str())
            .unwrap_or("source.pdf")
            .to_string(),
        page_count: meta
            .get("pages")
            .and_then(|value| value.as_u64())
            .unwrap_or(0) as u32,
        char_count: meta
            .get("chars")
            .and_then(|value| value.as_u64())
            .unwrap_or(0),
        status: "extracted".to_string(),
        added_at: now(),
        updated_at: now(),
        pipeline_version: meta
            .get("extractor")
            .and_then(|value| value.as_str())
            .unwrap_or("legacy")
            .to_string(),
        counts: BookCounts::default(),
    })
}

/// Remove old chapter-derived tags once. Tags are now stable metadata only;
/// chapter headings remain available through the Catalog and search results.
pub fn sync_book_tags_once(vault: &Vault, store: &Store) -> Result<bool> {
    let marker = vault.cache_dir().join("book-tags-v2.synced");
    if marker.exists() {
        return Ok(false);
    }
    if !vault.root().is_dir() {
        return Ok(false);
    }
    for mut book in store.list_books()? {
        let chapters: HashSet<String> = store
            .distinct_chapters(book.id)?
            .into_iter()
            .map(|chapter| chapter.chapter.trim().to_lowercase())
            .collect();
        let before = book.tags.clone();
        book.tags
            .retain(|tag| !chapters.contains(&tag.trim().to_lowercase()));
        if book.tags == before {
            continue;
        }
        store.set_book_tags(book.id, &book.tags)?;
        let dir = vault.book_dir(&book.slug);
        if !dir.is_dir() {
            continue;
        }
        if book_file_is_newer_schema(&dir) {
            eprintln!(
                "warning: {} uses a newer schema; this Lore build will not rewrite it.",
                book_file_path(&dir).display()
            );
            continue;
        }
        let version = read_book_file(&dir)?
            .map(|file| file.pipeline_version)
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
        write_book_file(&dir, &book, &version)?;
    }
    crate::fsutil::write_text_atomic(&marker, "1")?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_tag_sync_removes_chapter_tags_once() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = Book::new(
            "geschichte-9",
            "Geschichte 9",
            None,
            "Geschichte",
            Some(9),
            "de",
            "sha",
        );
        book.tags = vec!["geschichte".into(), "die potsdamer konferenz".into()];
        let id = store.upsert_book(&book).unwrap();
        let chunk = crate::chunk::Chunk {
            chunk_id: "c1".into(),
            chapter: Some("Die Potsdamer Konferenz".into()),
            section: None,
            pages: "10".into(),
            kind: "explanation".into(),
            tokens: 10,
            text: "Die Potsdamer Konferenz".into(),
            text_hash: "hash".into(),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: "test".into(),
            block_ids: Vec::new(),
        };
        store.replace_chunks(id, &[chunk]).unwrap();
        assert!(sync_book_tags_once(&vault, &store).unwrap());
        assert_eq!(
            store.get_book(id).unwrap().unwrap().tags,
            vec!["geschichte".to_string()]
        );
        assert!(!sync_book_tags_once(&vault, &store).unwrap());
    }

    #[test]
    fn sync_refreshes_stale_book_json_once_without_changing_pipeline_version() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new(
            "entdecken-9-10",
            "Entdecken und Verstehen 9/10",
            None,
            "Geschichte",
            Some(9),
            "de",
            "sha",
        )
        .with_grades(vec![9, 10]);
        let id = store.upsert_book(&book).unwrap();
        let stored = store.get_book(id).unwrap().unwrap();
        let book_dir = vault.book_dir(&stored.slug);

        let mut stale = stored.clone();
        stale.grades.clear();
        stale.tags = vec!["noise".into()];
        write_book_file(&book_dir, &stale, "1.2.0").unwrap();

        assert!(sync_book_files_once(&vault, &store).unwrap());
        let refreshed = read_book_file(&book_dir).unwrap().unwrap();
        assert_eq!(refreshed.grades, vec![9, 10]);
        assert_eq!(refreshed.pipeline_version, "1.2.0");
        assert!(refreshed.tags.is_empty());

        // The marker makes the upgrade one-shot.
        write_book_file(&book_dir, &stale, "1.2.0").unwrap();
        assert!(!sync_book_files_once(&vault, &store).unwrap());
        assert!(
            read_book_file(&book_dir)
                .unwrap()
                .unwrap()
                .grades
                .is_empty()
        );
    }

    #[test]
    fn sync_never_recreates_a_missing_vault_or_rewrites_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("unplugged");
        let store = Store::open_in_memory().unwrap();
        let location = Vault::location(&missing);
        assert!(!sync_book_tags_once(&location, &store).unwrap());
        assert!(!sync_book_files_once(&location, &store).unwrap());
        assert!(
            !missing.exists(),
            "a missing remembered vault must stay missing"
        );

        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new("future", "Future", None, "", None, "en", "sha");
        let id = store.upsert_book(&book).unwrap();
        let book_dir = vault.book_dir("future");
        std::fs::create_dir_all(&book_dir).unwrap();
        let newer = r#"{"schema_version":99,"slug":"future","title":"Future","future_field":{"keep":"me"}}"#;
        std::fs::write(book_file_path(&book_dir), newer).unwrap();

        assert!(sync_book_tags_once(&vault, &store).unwrap());
        assert!(sync_book_files_once(&vault, &store).unwrap());
        assert_eq!(
            std::fs::read_to_string(book_file_path(&book_dir)).unwrap(),
            newer
        );
        // The DB row is untouched and still readable.
        assert_eq!(store.get_book(id).unwrap().unwrap().slug, "future");
    }

    #[test]
    fn sync_does_not_create_folders_for_rows_without_book_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new("gone", "Gone", None, "", None, "en", "sha");
        store.upsert_book(&book).unwrap();
        assert!(sync_book_files_once(&vault, &store).unwrap());
        assert!(!vault.book_dir("gone").exists());
    }

    #[test]
    fn book_file_roundtrips_metadata() {
        let dir = std::env::temp_dir().join(format!("lore-bookfile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let mut book = Book::new(
            "geschichte-7",
            "Geschichte 7",
            None,
            "Geschichte",
            Some(7),
            "de",
            "abc",
        );
        book.tags = vec!["GY-GE-7-LB2".into()];
        book.extractor = Some(crate::config::Extractor::Pymupdf);
        book.grades = vec![9, 10];
        book.status = BookStatus::Ready;
        book.chunk_count = 42;
        book.figure_count = 3;

        write_book_file(&dir, &book, "test").unwrap();
        let back = read_book_file(&dir).unwrap().unwrap();
        assert_eq!(back.slug, "geschichte-7");
        assert_eq!(back.grade, Some(7));
        assert_eq!(back.grades, vec![9, 10]);
        assert_eq!(back.to_book().effective_grades(), vec![9, 10]);
        assert_eq!(back.tags, vec!["GY-GE-7-LB2"]);
        assert_eq!(back.counts.chunks, 42);
        assert_eq!(back.to_book().status, BookStatus::Ready);
        assert_eq!(back.extractor, book.extractor);
        assert_eq!(back.to_book().extractor, book.extractor);

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn office_source_survives_book_file_roundtrips_and_metadata_writes() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::new("sheet", "Sheet", None, "English", Some(7), "en", "sha");
        book.source_file = "source.docx".into();
        write_book_file(dir.path(), &book, "test").unwrap();
        let mut loaded = read_book_file(dir.path()).unwrap().unwrap().to_book();
        loaded.title = "Renamed".into();
        write_book_file(dir.path(), &loaded, "test").unwrap();
        assert_eq!(
            read_book_file(dir.path()).unwrap().unwrap().source_file,
            "source.docx"
        );
    }

    #[test]
    fn old_book_files_inherit_instead_of_pinning_auto() {
        let book = Book::new("old", "Old book", None, "", None, "en", "sha");
        let value = serde_json::to_value(BookFile::from_book(&book, "test")).unwrap();
        assert!(value.get("extractor").is_none());
        let file: BookFile = serde_json::from_value(value).unwrap();
        assert_eq!(file.extractor, None);
        assert_eq!(file.to_book().extractor, None);
    }

    #[test]
    fn book_files_accept_only_supported_extractors() {
        let book = Book::new("test", "Test", None, "", None, "en", "sha");
        let mut value = serde_json::to_value(BookFile::from_book(&book, "test")).unwrap();
        for extractor in crate::config::Extractor::ALL {
            value["extractor"] = serde_json::json!(extractor.as_str());
            let file: BookFile = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(file.to_book().extractor, Some(extractor));
        }
        value["extractor"] = serde_json::json!("unknown");
        assert!(serde_json::from_value::<BookFile>(value).is_err());
    }
}
