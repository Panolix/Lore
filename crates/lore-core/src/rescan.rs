//! Rebuild the SQLite cache from the vault files.
//!
//! `book.json` is the master copy. `lore rescan` walks `books/*`, adopts legacy
//! folders that only have `meta.json`, re-chunks from `blocks.jsonl` when it is
//! available and writes a normalised `book.json` back.

use std::collections::HashSet;
use std::path::Path;

use crate::bookfile::{
    SCHEMA_VERSION, ensure_vault_file, legacy_book_file, read_book_file, write_book_file,
};
use crate::chunk::{ChunkOptions, chunk_book, read_blocks, write_chunks};
use crate::corrections::{ApplyReport, apply_corrections, load_corrections};
use crate::db::{FigureRow, Store};
use crate::error::Result;
use crate::model::BookStatus;
use crate::vault::{Vault, read_figures, read_summaries};

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct RescanReport {
    pub books: usize,
    pub chunks: usize,
    pub figures: usize,
    pub removed: usize,
    #[serde(default)]
    pub canceled: bool,
}

/// Prefix legacy figure ids with the book slug. Figure ids used to be globally
/// unique by accident, so a second book with a figure on page 4 collided.
pub fn scoped_figure_id(slug: &str, figure_id: &str) -> String {
    if figure_id.starts_with(&format!("{slug}-")) || figure_id.starts_with(&format!("{slug}/")) {
        figure_id.to_string()
    } else {
        format!("{slug}-{figure_id}")
    }
}

pub fn scope_figures(slug: &str, figures: &mut [FigureRow]) {
    for figure in figures {
        figure.figure_id = scoped_figure_id(slug, &figure.figure_id);
    }
}

pub fn rescan(vault: &Vault, store: &Store) -> Result<RescanReport> {
    rescan_with_control(vault, store, &|| true, &mut |_, _| {})
}

/// Rescan with cancellation between books and coarse progress. A cancelled
/// run returns the books already rebuilt and leaves the remaining folders alone.
pub fn rescan_with_control(
    vault: &Vault,
    store: &Store,
    current: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<RescanReport> {
    rescan_impl(vault, store, current, progress, true)
}

/// Rebuild only the SQLite cache from the master files without rewriting
/// `book.json`, `chunks.jsonl` or `figures.json`. Used by import rollback so
/// restored master bytes stay byte-for-byte intact.
pub fn rescan_cache_only(vault: &Vault, store: &Store) -> Result<RescanReport> {
    rescan_impl(vault, store, &|| true, &mut |_, _| {}, false)
}

fn rescan_impl(
    vault: &Vault,
    store: &Store,
    current: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32, &str),
    write_masters: bool,
) -> Result<RescanReport> {
    vault.ensure_layout()?;
    ensure_vault_file(vault.root(), env!("CARGO_PKG_VERSION"))?;

    let mut report = RescanReport::default();
    let mut seen: HashSet<String> = HashSet::new();

    let entries = match std::fs::read_dir(vault.books_dir()) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(report),
        Err(error) => return Err(error.into()),
    };
    let mut dirs = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            dirs.push(entry.path());
        }
    }
    let total = dirs.len().max(1);

    for (index, book_dir) in dirs.into_iter().enumerate() {
        if !current() {
            report.canceled = true;
            break;
        }
        let Some(slug) = book_dir
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        progress(
            index as f32 / total as f32,
            &format!("book {}/{} · {slug}", index + 1, total),
        );

        let mut file = match read_book_file(&book_dir)? {
            Some(file) => file,
            None => match legacy_book_file(&book_dir) {
                Some(file) => file,
                None => continue,
            },
        };
        file.slug = slug.clone();
        let newer_schema = file.schema_version > SCHEMA_VERSION;
        if newer_schema {
            eprintln!(
                "warning: {} uses schema {}; this Lore build understands {}. The master file will not be rewritten.",
                book_dir.display(),
                file.schema_version,
                SCHEMA_VERSION
            );
        }
        let pipeline_version = if file.pipeline_version.is_empty() {
            env!("CARGO_PKG_VERSION").to_string()
        } else {
            file.pipeline_version.clone()
        };

        let book = file.to_book();
        let book_id = store.upsert_book(&book)?;

        let figures_path = book_dir.join("figures.json");
        let mut figures = read_figures(&figures_path).map_err(|error| {
            crate::CoreError::msg(format!("{}: {error}", figures_path.display()))
        })?;
        let before: Vec<String> = figures
            .iter()
            .map(|figure| figure.figure_id.clone())
            .collect();
        scope_figures(&slug, &mut figures);
        let after: Vec<String> = figures
            .iter()
            .map(|figure| figure.figure_id.clone())
            .collect();
        store.replace_figures(book_id, &figures)?;
        if write_masters && after != before {
            crate::vault::write_figures(&figures_path, &figures)?;
        }
        let descriptions_path = crate::description_path(&book_dir);
        let descriptions = crate::read_media_descriptions(&descriptions_path).map_err(|error| {
            crate::CoreError::msg(format!("{}: {error}", descriptions_path.display()))
        })?;
        store.sync_media_fts(book_id, &descriptions)?;

        let (chunks, _) = chunks_from_files(&book_dir, &slug)?;
        store.replace_chunks(book_id, &chunks)?;
        // The file is the master copy; keep it in sync with the cache.
        if write_masters
            && (!chunks.is_empty()
                || book_dir.join("blocks.jsonl").is_file()
                || book_dir.join("chunks.jsonl").is_file())
        {
            write_chunks(&book_dir.join("chunks.jsonl"), &chunks)?;
        }

        let current_book = store.get_book(book_id)?.unwrap_or(book);
        let status = if current_book.chunk_count > 0 {
            BookStatus::Ready
        } else if current_book.page_count > 0 {
            BookStatus::Extracted
        } else {
            BookStatus::Pending
        };
        if current_book.status != status {
            store.set_book_status(book_id, status)?;
        }

        let final_book = store.get_book(book_id)?.unwrap_or(current_book);
        if write_masters && !newer_schema {
            write_book_file(&book_dir, &final_book, &pipeline_version)?;
        }

        report.books += 1;
        report.chunks += final_book.chunk_count;
        report.figures += final_book.figure_count;
        seen.insert(slug);
    }

    if !report.canceled {
        // The database is a cache. A book whose folder disappeared must not keep
        // appearing in the Library.
        for book in store.list_books()? {
            if !seen.contains(&book.slug) {
                store.delete_book(book.id)?;
                report.removed += 1;
            }
        }

        // `summaries.json` is read from disk, but touching it here proves the file
        // is readable before a consumer depends on it.
        for slug in &seen {
            let path = vault.book_dir(slug).join("summaries.json");
            read_summaries(&path)
                .map_err(|error| crate::CoreError::msg(format!("{}: {error}", path.display())))?;
        }
        progress(1.0, "vault rescan complete");
    }

    Ok(report)
}

/// Load chunks from one material folder. Shared by `rescan` and `lore-extract`
/// so bundle-imported books (which have `chunks.jsonl` but no `blocks.jsonl`)
/// are never mistaken for empty books.
pub fn chunks_from_files(
    book_dir: &Path,
    slug: &str,
) -> Result<(Vec<crate::chunk::Chunk>, ApplyReport)> {
    let blocks_path = book_dir.join("blocks.jsonl");
    let chunks_path = book_dir.join("chunks.jsonl");
    let mut report = ApplyReport::default();
    let mut chunks = if blocks_path.is_file() {
        let mut pages = read_blocks(&blocks_path)?;
        let low_confidence = crate::health::low_confidence_page_numbers(book_dir, 50.0)?;
        if !low_confidence.is_empty() {
            for page in &mut pages {
                if low_confidence.contains(&page.page) {
                    page.blocks.clear();
                }
            }
        }
        let had_rescue = crate::rescue::apply_rescued_pages(book_dir, &mut pages);
        let corrections = load_corrections(&book_dir.join("corrections.jsonl"))?;
        report = apply_corrections(&mut pages, &corrections);
        let mut options = ChunkOptions::default();
        if had_rescue {
            // Chapter-opener rescues can be a single short title; keep it.
            options.min_chars = 16;
        }
        chunk_book(slug, &pages, &options)
    } else if chunks_path.is_file() {
        crate::chunk::read_chunks(&chunks_path)?
    } else {
        Vec::new()
    };

    let structure_path = crate::structure::structure_path(book_dir);
    if let Some(structure) = crate::structure::read_structure(&structure_path)? {
        crate::structure::apply(&structure, &mut chunks);
    }
    Ok((chunks, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::FigureRow;

    fn figure(id: &str) -> FigureRow {
        FigureRow {
            figure_id: id.to_string(),
            page: 4,
            path: "figures/p0004-f01.png".to_string(),
            width: 640,
            height: 480,
            caption: None,
            ai_draft: None,
            revisions: Vec::new(),
            reviewed: false,
            ai_generated: false,
            provenance: Default::default(),
        }
    }

    #[test]
    fn figure_ids_are_scoped_to_the_book() {
        let mut first = vec![figure("p0004-f01")];
        let mut second = vec![figure("p0004-f01")];
        scope_figures("geschichte-7", &mut first);
        scope_figures("geschichte-8", &mut second);

        assert_eq!(first[0].figure_id, "geschichte-7-p0004-f01");
        assert_eq!(second[0].figure_id, "geschichte-8-p0004-f01");
        assert_ne!(first[0].figure_id, second[0].figure_id);
        // Scoping twice must not double-prefix on a rescan.
        scope_figures("geschichte-7", &mut first);
        assert_eq!(first[0].figure_id, "geschichte-7-p0004-f01");
    }

    #[test]
    fn extractor_override_survives_cache_rebuild_and_file_edits_win() {
        let base = std::env::temp_dir().join(format!(
            "lore-rescan-extractor-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let vault = Vault::open(&base).unwrap();
        let mut book =
            crate::model::Book::new("dictionary", "Dictionary", None, "", None, "en", "sha");
        book.extractor = Some(crate::config::Extractor::Pymupdf);
        write_book_file(&vault.book_dir(&book.slug), &book, "test").unwrap();

        for _ in 0..2 {
            let store = Store::open_in_memory().unwrap();
            rescan(&vault, &store).unwrap();
            assert_eq!(
                store.find_by_slug(&book.slug).unwrap().unwrap().extractor,
                book.extractor
            );
            // Removing the override in the master file must clear a stale cache.
            book.extractor = None;
            write_book_file(&vault.book_dir(&book.slug), &book, "test").unwrap();
            rescan(&vault, &store).unwrap();
            assert_eq!(
                store.find_by_slug(&book.slug).unwrap().unwrap().extractor,
                None
            );
            book.extractor = Some(crate::config::Extractor::Pymupdf);
            write_book_file(&vault.book_dir(&book.slug), &book, "test").unwrap();
        }
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn rescan_keeps_vision_rescued_pages_and_excludes_low_confidence_ocr() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = crate::model::Book::new(
            "geschichte",
            "Geschichte",
            None,
            "History",
            Some(9),
            "de",
            "sha",
        );
        let book_dir = vault.book_dir(&book.slug);
        write_book_file(&book_dir, &book, "test").unwrap();
        std::fs::write(
            book_dir.join("blocks.jsonl"),
            concat!(
                r#"{"page":8,"tier":1,"block_id":"b8","text":"Drlrl sar Joqus dr","heading":false,"level":0,"size":0.0,"bold":false,"type":"text"}"#,
                "\n",
                r#"{"page":9,"tier":1,"block_id":"b9","text":"Garbled low confidence OCR text","heading":false,"level":0,"size":0.0,"bold":false,"type":"text"}"#,
                "\n",
                r#"{"page":1,"tier":0,"block_id":"b1","text":"Ein sauberer Abschnitt mit genug Text für eine Einheit.","heading":false,"level":0,"size":0.0,"bold":false,"type":"text"}"#,
                "\n",
            ),
        )
        .unwrap();
        std::fs::write(
            book_dir.join("meta.json"),
            r#"{"page_labels":[{"page":8,"ocr_confidence":20.0,"chars":20},{"page":9,"ocr_confidence":10.0,"chars":12},{"page":1,"ocr_confidence":95.0,"chars":60}]}"#,
        )
        .unwrap();
        crate::write_rescues(
            &book_dir,
            &[crate::RescuePage {
                page: 8,
                text: "1. Die Mauer – Ein Symbol der Teilung".into(),
                model: "fake-vision".into(),
                ai_generated: true,
                reviewed: false,
                created_at: "test".into(),
                page_signature: None,
            }],
        )
        .unwrap();

        rescan(&vault, &store).unwrap();
        let stored = store.find_by_slug("geschichte").unwrap().unwrap();
        let chunks = store.chunks(stored.id).unwrap();
        assert!(chunks.iter().any(|chunk| chunk.text.contains("Die Mauer")));
        assert!(chunks.iter().all(|chunk| !chunk.text.contains("Drlrl sar")
            && !chunk.text.contains("Garbled low confidence")));
        assert!(
            chunks
                .iter()
                .any(|chunk| chunk.block_ids.iter().any(|id| id == "rescue-p0008"))
        );
        let written = crate::chunk::read_chunks(&book_dir.join("chunks.jsonl")).unwrap();
        assert!(written.iter().any(|chunk| chunk.text.contains("Die Mauer")));
    }

    #[test]
    fn rescan_cancels_between_books_and_reports_partial_work() {
        use std::cell::Cell;

        let base = std::env::temp_dir().join(format!(
            "lore-rescan-cancel-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let vault = Vault::open(&base).unwrap();
        for slug in ["first", "second"] {
            let book = crate::model::Book::new(slug, slug, None, "", None, "en", "sha");
            write_book_file(&vault.book_dir(&book.slug), &book, "test").unwrap();
        }

        let calls = Cell::new(0usize);
        let store = Store::open_in_memory().unwrap();
        let report = rescan_with_control(
            &vault,
            &store,
            &|| {
                let call = calls.get();
                calls.set(call + 1);
                call == 0
            },
            &mut |_, _| {},
        )
        .unwrap();

        assert!(report.canceled);
        assert_eq!(report.books, 1);
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn rescan_clears_empty_outputs_and_never_rewrites_newer_schema_files() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book =
            crate::model::Book::new("demo", "Demo", None, "English", Some(7), "en", "sha");
        book.page_count = 2;
        let book_dir = vault.book_dir("demo");
        write_book_file(&book_dir, &book, "1.2.3").unwrap();
        std::fs::write(
            book_dir.join("blocks.jsonl"),
            concat!(
                r#"{"page":1,"tier":0,"block_id":"b1","text":"Passive voice is used to focus on the action rather than the agent.","heading":false,"level":0,"size":10.0,"bold":false,"type":"text"}"#,
                "\n"
            ),
        )
        .unwrap();
        std::fs::write(
            book_dir.join("figures.json"),
            r#"[{"figure_id":"p0001-f01","page":1,"path":"figures/p0001-f01.png","caption":"A diagram"}]"#,
        )
        .unwrap();
        rescan(&vault, &store).unwrap();
        assert_eq!(
            store
                .chunk_count(store.find_by_slug("demo").unwrap().unwrap().id)
                .unwrap(),
            1
        );
        assert_eq!(
            read_book_file(&book_dir).unwrap().unwrap().pipeline_version,
            "1.2.3"
        );

        std::fs::write(book_dir.join("blocks.jsonl"), "").unwrap();
        std::fs::write(book_dir.join("figures.json"), "[]").unwrap();
        rescan(&vault, &store).unwrap();
        let stored = store.find_by_slug("demo").unwrap().unwrap();
        assert_eq!(stored.chunk_count, 0);
        assert_eq!(stored.figure_count, 0);
        assert_eq!(stored.status, BookStatus::Extracted);
        assert_eq!(
            std::fs::read_to_string(book_dir.join("chunks.jsonl")).unwrap(),
            ""
        );

        let newer =
            r#"{"schema_version":99,"slug":"demo","title":"Future","future_field":{"keep":"me"}}"#;
        std::fs::write(book_dir.join("book.json"), newer).unwrap();
        rescan(&vault, &store).unwrap();
        assert_eq!(
            std::fs::read_to_string(book_dir.join("book.json")).unwrap(),
            newer
        );
    }

    #[test]
    fn shared_chunk_loader_falls_back_to_bundle_chunks_jsonl() {
        let dir = tempfile::tempdir().unwrap();
        let chunk = crate::Chunk {
            chunk_id: "demo-abc".into(),
            chapter: None,
            section: None,
            pages: "1".into(),
            kind: "explanation".into(),
            tokens: 12,
            text: "Passive voice example".into(),
            text_hash: crate::content_hash("Passive voice example"),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: "0.3.1".into(),
            block_ids: Vec::new(),
        };
        crate::chunk::write_chunks(&dir.path().join("chunks.jsonl"), &[chunk]).unwrap();
        let (chunks, _) = chunks_from_files(dir.path(), "demo").unwrap();
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].chunk_id, "demo-abc");
    }
}
