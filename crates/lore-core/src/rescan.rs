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
use crate::chunk::{ChunkOptions, read_blocks, write_chunks};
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
    /// Effective correction application report across all scanned books.
    #[serde(default)]
    pub corrections: ApplyReport,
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
    let _guard = vault.lock_vault_operation()?;
    rescan_impl(vault, store, current, progress, &|_| true)
}

/// Rebuild only the SQLite cache from the master files without rewriting
/// `book.json`, `chunks.jsonl` or `figures.json`. Used by import rollback so
/// restored master bytes stay byte-for-byte intact.
pub fn rescan_cache_only(vault: &Vault, store: &Store) -> Result<RescanReport> {
    rescan_impl(vault, store, &|| true, &mut |_, _| {}, &|_| false)
}

/// Rebuild the cache for the whole vault while rewriting master files only for
/// the given books. Bundle imports use this so normalising freshly imported
/// folders never touches unrelated books' master files.
pub fn rescan_books_with_masters(
    vault: &Vault,
    store: &Store,
    slugs: &HashSet<String>,
) -> Result<RescanReport> {
    rescan_impl(vault, store, &|| true, &mut |_, _| {}, &|slug| {
        slugs.contains(slug)
    })
}

fn rescan_impl(
    vault: &Vault,
    store: &Store,
    current: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32, &str),
    write_masters: &dyn Fn(&str) -> bool,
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
                "warning: {} uses schema {}; this Lore build understands {}. The master file and its companion files will not be rewritten.",
                book_dir.display(),
                file.schema_version,
                SCHEMA_VERSION
            );
        }
        // A newer schema's `book.json` is opaque to this build; do not rewrite
        // its companion figure or chunk masters either.
        let write_masters = !newer_schema && write_masters(&slug);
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
        let labels_changed = crate::media::collect_figure_labels(&book_dir, &mut figures)?;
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
        if write_masters && (after != before || labels_changed) {
            crate::vault::write_figures(&figures_path, &figures)?;
        }
        let descriptions_path = crate::description_path(&book_dir);
        let descriptions = crate::read_media_descriptions(&descriptions_path).map_err(|error| {
            crate::CoreError::msg(format!("{}: {error}", descriptions_path.display()))
        })?;
        store.sync_media_fts(book_id, &descriptions)?;

        let (chunks, correction_report) =
            chunks_from_files_with_context(&book_dir, &slug, &file.title, &file.material_type)?;
        report.corrections.applied += correction_report.applied;
        report
            .corrections
            .conflicts
            .extend(correction_report.conflicts);
        report
            .corrections
            .unknown_blocks
            .extend(correction_report.unknown_blocks);
        let roles =
            crate::structure::chunk_roles(&book_dir, &chunks, &file.title, &file.material_type);
        store.replace_chunks_with_roles(book_id, &chunks, Some(&roles))?;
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
        if write_masters {
            write_book_file(&book_dir, &final_book, &pipeline_version)?;
        }
        // Restore stage badges written by Windows/another machine (never fatal if corrupt).
        let _ = crate::vault::restore_stage_manifest(store, book_id, &book_dir);

        // Keep health.json in step with a re-chunked/rescanned book instead of
        // leaving counts and issues from the previous extraction behind.
        if write_masters
            && final_book.status == BookStatus::Ready
            && let Ok(health) = crate::health::check_book(vault, store, &slug)
        {
            let _ = crate::health::write_health(vault, &health);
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
    let (title, material_type) = crate::bookfile::read_book_file(book_dir)?
        .map(|book| (book.title, book.material_type))
        .unwrap_or_default();
    chunks_from_files_with_context(book_dir, slug, &title, &material_type)
}

pub fn chunks_from_files_with_context(
    book_dir: &Path,
    slug: &str,
    book_title: &str,
    material_type: &str,
) -> Result<(Vec<crate::chunk::Chunk>, ApplyReport)> {
    let blocks_path = book_dir.join("blocks.jsonl");
    let chunks_path = book_dir.join("chunks.jsonl");
    let (mut chunks, report) = if blocks_path.is_file() {
        let mut pages = read_blocks(&blocks_path)?;
        let corrections = load_corrections(&book_dir.join("corrections.jsonl"))?;
        // Resolve last-write-wins per block_id (matching apply_corrections) so
        // a later Delete or EditText(None) does not accidentally preserve a
        // low-confidence block via an earlier EditText.
        let mut effective_by_block: std::collections::HashMap<
            &str,
            &crate::corrections::Correction,
        > = std::collections::HashMap::new();
        for correction in &corrections {
            effective_by_block.insert(correction.block_id.as_str(), correction);
        }
        let low_confidence = crate::health::low_confidence_page_numbers(book_dir, 50.0)?;
        if !low_confidence.is_empty() {
            for page in &mut pages {
                if low_confidence.contains(&page.page) {
                    page.blocks.retain(|block| {
                        block.block_id.as_deref().is_some_and(|id| {
                            effective_by_block.get(id).is_some_and(|correction| {
                                correction.op == crate::corrections::CorrectionOp::EditText
                                    && correction.text.is_some()
                                    && crate::corrections::text_matches_hash(
                                        &block.text,
                                        &correction.text_hash,
                                    )
                            })
                        })
                    });
                }
            }
        }
        let had_rescue = crate::rescue::apply_rescued_pages(book_dir, &mut pages);
        let report = apply_corrections(&mut pages, &corrections);
        crate::textfix::normalize_pages(&mut pages);
        let mut options = ChunkOptions {
            material_type: material_type.trim().to_string(),
            ..ChunkOptions::default()
        };
        if had_rescue {
            // Chapter-opener rescues can be a single short title; keep it.
            options.min_chars = 16;
        }
        let chunks = crate::chunk::chunk_book_unlinked(slug, &pages, &options);
        (chunks, report)
    } else if chunks_path.is_file() {
        // Bundle-supplied chunks already carry their own links and labels.
        (
            crate::chunk::read_chunks(&chunks_path)?,
            ApplyReport::default(),
        )
    } else {
        (Vec::new(), ApplyReport::default())
    };
    let freshly_chunked = blocks_path.is_file();

    // A PDF's embedded bookmark outline is far more reliable than layout-based
    // heading guessing. Apply it before manual boundaries so explicit
    // Structure-tab overrides still win.
    if let Ok(text) = std::fs::read_to_string(book_dir.join("meta.json"))
        && let Ok(meta) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(outline) = meta.get("outline")
        && let Ok(entries) = serde_json::from_value::<Vec<OutlineEntry>>(outline.clone())
    {
        apply_outline(&entries, &mut chunks);
    }

    let mut partial_outline_max: Option<u32> = None;
    let structure_path = crate::structure::structure_path(book_dir);
    if let Some(structure) = crate::structure::read_structure(&structure_path)? {
        partial_outline_max = structure.max_page;
        crate::structure::apply(&structure, &mut chunks);
    } else if let Ok(text) = std::fs::read_to_string(book_dir.join("meta.json"))
        && let Ok(meta) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(total) = meta
            .get("pages")
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok())
        && let Some(outline) = meta.get("outline")
        && let Ok(entries) = serde_json::from_value::<Vec<OutlineEntry>>(outline.clone())
    {
        let outline_max = entries
            .iter()
            .filter_map(OutlineEntry::positive_page)
            .max()
            .unwrap_or(0);
        if outline_max > 0 && outline_max < total {
            partial_outline_max = Some(outline_max);
        }
    }
    fill_missing_chapters_forward(&mut chunks, partial_outline_max);
    let roles = crate::structure::chunk_roles(book_dir, &chunks, book_title, material_type);
    crate::structure::normalize_chunk_roles(&mut chunks, &roles);
    if freshly_chunked {
        // Final linking uses the effective chapter structure and only then
        // scopes bare labels, so outline/manual overrides cannot redirect a
        // solution to the wrong exercise after the fact.
        crate::chunk::link_solutions(&mut chunks);
    }
    Ok((chunks, report))
}

/// Carry the last known chapter forward across passages that have no chapter
/// heading of their own. When `partial_outline_max` is set, never project a
/// partial outline's last chapter across uncovered pages beyond that page;
/// once a later heading sets a chapter, normal forward-fill resumes.
fn fill_missing_chapters_forward(
    chunks: &mut [crate::chunk::Chunk],
    partial_outline_max: Option<u32>,
) {
    let mut order: Vec<(usize, u32)> = chunks
        .iter()
        .enumerate()
        .map(|(index, chunk)| {
            let page = chunk
                .pages
                .split(['-', '–', '—'])
                .next()
                .and_then(|page| page.trim().parse::<u32>().ok())
                .unwrap_or(u32::MAX);
            (index, page)
        })
        .collect();
    order.sort_by_key(|&(_, page)| page);
    let mut last: Option<String> = None;
    let mut cleared_past_outline = false;
    for (index, page) in order {
        if let Some(max_page) = partial_outline_max
            && !cleared_past_outline
            && page > max_page
            && page != u32::MAX
        {
            last = None;
            cleared_past_outline = true;
        }
        match chunks[index]
            .chapter
            .as_deref()
            .map(str::trim)
            .filter(|chapter| !chapter.is_empty())
        {
            Some(chapter) => last = Some(chapter.to_string()),
            None => {
                if let Some(chapter) = &last {
                    chunks[index].chapter = Some(chapter.clone());
                }
            }
        }
    }
}

use crate::structure::OutlineEntry;

fn normalized_heading(text: &str) -> String {
    text.replace('\u{ad}', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Rebuild chapter/section labels from PDF bookmarks.
///
/// Many books have one root title (the whole document) and start real chapters
/// at the next level. Pick the shallowest level with at least two valid entries
/// when the shallowest has only the document title; otherwise use the
/// shallowest level. Chapter labels then follow bookmark page order, and
/// subsection labels only come from bookmarks on or before the chunk's page
/// (preferring one whose heading actually appears in the chunk). Layout-derived
/// captions such as chart titles can therefore no longer hijack chapters.
fn apply_outline(entries: &[OutlineEntry], chunks: &mut [crate::chunk::Chunk]) {
    let Some(chapter_level) = crate::structure::select_outline_chapter_level(entries) else {
        return;
    };
    let chapters: Vec<(&OutlineEntry, u32)> = entries
        .iter()
        .filter_map(|entry| {
            let page = entry.positive_page()?;
            (entry.level == chapter_level && !entry.title.trim().is_empty())
                .then_some((entry, page))
        })
        .collect();
    if chapters.len() < 2 {
        return;
    }
    // Bookmark outlines are often partial (some textbooks only bookmark the
    // first unit). Never project the last bookmark chapter across pages the
    // outline does not describe; beyond its last page the extractor/chunker
    // headings stay authoritative.
    let outline_max_page = entries
        .iter()
        .filter_map(OutlineEntry::positive_page)
        .max()
        .unwrap_or(0);
    let subsections: Vec<(&OutlineEntry, u32)> = entries
        .iter()
        .filter_map(|entry| {
            let page = entry.positive_page()?;
            (entry.level > chapter_level && !entry.title.trim().is_empty()).then_some((entry, page))
        })
        .collect();

    for chunk in chunks.iter_mut() {
        let Some(page) = chunk
            .pages
            .split(['-', '–', '—'])
            .next()
            .and_then(|page| page.trim().parse::<u32>().ok())
        else {
            continue;
        };
        if page > outline_max_page {
            continue;
        }
        let text = normalized_heading(&chunk.text);
        let same_page_chapters: Vec<(&OutlineEntry, u32)> = chapters
            .iter()
            .copied()
            .filter(|(_, entry_page)| *entry_page == page)
            .collect();
        let matched_same_page = same_page_chapters
            .iter()
            .rev()
            .find(|(entry, _)| text.contains(&normalized_heading(&entry.title)))
            .copied();
        // A page can contain several chapters (front matter, back matter).
        // If the chunk carries one of their headings, prefer that exact
        // chapter; otherwise it belongs to the most recent chapter that has
        // started by this page.
        let latest_started = chapters
            .iter()
            .copied()
            .filter(|(_, entry_page)| *entry_page <= page)
            .max_by_key(|(_, entry_page)| *entry_page);
        let Some((chapter, chapter_page)) = matched_same_page.or(latest_started) else {
            continue;
        };
        let chapter_title = chapter.title.trim().to_string();
        let chapter_normalized = normalized_heading(&chapter_title);
        chunk.chapter = Some(chapter_title);
        let earlier_or_same: Vec<(&OutlineEntry, u32)> = subsections
            .iter()
            .copied()
            .filter(|(_, entry_page)| *entry_page >= chapter_page && *entry_page <= page)
            .collect();
        let same_page = earlier_or_same.iter().rev().find(|(entry, entry_page)| {
            *entry_page == page && text.contains(&normalized_heading(&entry.title))
        });
        let chosen = same_page.or_else(|| {
            earlier_or_same
                .iter()
                .rev()
                .find(|(_, entry_page)| *entry_page < page)
        });
        if let Some((subsection, _)) = chosen {
            let title = subsection.title.trim();
            chunk.section =
                (normalized_heading(title) != chapter_normalized).then(|| title.to_string());
        } else if chunk
            .section
            .as_deref()
            .is_some_and(|section| normalized_heading(section) == chapter_normalized)
        {
            // A layout-guessed section that merely repeats the chapter title
            // adds no navigation value.
            chunk.section = None;
        }
    }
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
    fn pdf_outline_overrides_chart_titles_as_chapters_and_keeps_subsections() {
        let outline = vec![
            OutlineEntry {
                level: 1,
                title: "Whole book".into(),
                page: 1,
            },
            OutlineEntry {
                level: 2,
                title: "Chapter 1: Trade".into(),
                page: 4,
            },
            OutlineEntry {
                level: 3,
                title: "First subsection".into(),
                page: 4,
            },
            OutlineEntry {
                level: 2,
                title: "Chapter 2: Finance".into(),
                page: 10,
            },
            OutlineEntry {
                level: 3,
                title: "Lohnstückkosten (2010 = 100)".into(),
                page: 11,
            },
            // Some publisher outlines contain placeholder entries with page -1;
            // they must not discard the whole bookmark hierarchy.
            OutlineEntry {
                level: 3,
                title: "Placeholder".into(),
                page: -1,
            },
        ];
        let chunk = |pages: &str, chapter: Option<&str>, section: Option<&str>, text: &str| {
            crate::chunk::Chunk {
                chunk_id: format!("{pages}-{text}"),
                chapter: chapter.map(str::to_string),
                section: section.map(str::to_string),
                pages: pages.into(),
                kind: "explanation".into(),
                tokens: 10,
                text: text.into(),
                text_hash: String::new(),
                printed_pages: None,
                exercise_label: None,
                solution_unit_id: None,
                pipeline_version: String::new(),
                block_ids: Vec::new(),
            }
        };
        let mut chunks = vec![
            chunk("5", Some("First subsection"), None, "Body text continues."),
            chunk(
                "11",
                Some("Lohnstückkosten (2010 = 100)"),
                None,
                "Lohnstückkosten (2010 = 100)\n\n| Land | 1998 |",
            ),
            chunk("12", Some("Chapter 2: Finance"), None, "More finance text."),
            chunk("1", Some("Cover"), None, "Cover text."),
        ];
        apply_outline(&outline, &mut chunks);
        assert_eq!(chunks[0].chapter.as_deref(), Some("Chapter 1: Trade"));
        assert_eq!(chunks[0].section.as_deref(), Some("First subsection"));
        assert_eq!(chunks[1].chapter.as_deref(), Some("Chapter 2: Finance"));
        assert_eq!(
            chunks[1].section.as_deref(),
            Some("Lohnstückkosten (2010 = 100)")
        );
        assert_eq!(chunks[2].chapter.as_deref(), Some("Chapter 2: Finance"));
        assert_eq!(chunks[3].chapter.as_deref(), Some("Cover"));

        // A layout guess that repeats the chapter title as section is cleared.
        let mut repeated = vec![chunk(
            "4",
            Some("Chapter 1: Trade"),
            Some("Chapter 1: Trade"),
            "Opening text.",
        )];
        apply_outline(&outline, &mut repeated);
        assert_eq!(repeated[0].chapter.as_deref(), Some("Chapter 1: Trade"));
        assert_eq!(repeated[0].section, None);

        // A partial outline (bookmarks only for Unit 1) must not project the
        // last bookmark chapter onto later pages extracted with real headings.
        let mut later = vec![chunk(
            "20",
            Some("Unit 2: Stories"),
            Some("Part B"),
            "Later unit text.",
        )];
        apply_outline(&outline, &mut later);
        assert_eq!(later[0].chapter.as_deref(), Some("Unit 2: Stories"));
        assert_eq!(later[0].section.as_deref(), Some("Part B"));

        let mut mixed = vec![
            chunk("13", Some("Unit 1: Who are you?"), None, "Unit opener"),
            chunk("20", None, Some("Part A"), "Continuation without heading"),
            chunk("34", Some("Unit 2: Stories"), None, "Next unit opener"),
            chunk("40", None, Some("Part B"), "Continuation of unit 2"),
        ];
        apply_outline(&outline, &mut mixed);
        fill_missing_chapters_forward(&mut mixed, None);
        assert_eq!(mixed[0].chapter.as_deref(), Some("Unit 1: Who are you?"));
        assert_eq!(mixed[1].chapter.as_deref(), Some("Unit 1: Who are you?"));
        assert_eq!(mixed[2].chapter.as_deref(), Some("Unit 2: Stories"));
        assert_eq!(mixed[3].chapter.as_deref(), Some("Unit 2: Stories"));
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
    fn rescan_persists_scoped_figure_ids_and_restored_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = crate::Book::new(
            "geschichte-7",
            "Geschichte 7",
            None,
            "Geschichte",
            Some(7),
            "de",
            "sha",
        );
        write_book_file(&vault.book_dir(&book.slug), &book, "test").unwrap();
        let book_dir = vault.book_dir(&book.slug);
        crate::write_figures(
            &book_dir.join("figures.json"),
            &[FigureRow {
                figure_id: "p0004-f01".into(),
                page: 4,
                path: "figures/p0004-f01.png".into(),
                width: 400,
                height: 300,
                caption: Some("Die Karte des Reiches".into()),
                ai_draft: Some("AI draft".into()),
                revisions: vec![crate::Revision {
                    text: "AI draft".into(),
                    ai_generated: true,
                    at: "then".into(),
                }],
                reviewed: true,
                ai_generated: false,
                provenance: crate::media::SourceProvenance {
                    source_ref: Some("#/pictures/0".into()),
                    caption_refs: vec!["#/texts/4".into()],
                    bbox: Some(vec![10.0, 20.0, 210.0, 170.0]),
                    xref: Some(12),
                    ..Default::default()
                },
            }],
        )
        .unwrap();

        rescan(&vault, &store).unwrap();
        // Scoped ids are persisted to the master file even without a caption
        // change, and every restored field survives the SQLite round trip.
        let master = crate::read_figures(&book_dir.join("figures.json")).unwrap();
        assert_eq!(master.len(), 1);
        assert_eq!(master[0].figure_id, "geschichte-7-p0004-f01");
        assert_eq!(master[0].caption.as_deref(), Some("Die Karte des Reiches"));
        assert_eq!(master[0].ai_draft.as_deref(), Some("AI draft"));
        assert_eq!(master[0].revisions.len(), 1);
        assert!(master[0].reviewed);
        assert!(!master[0].ai_generated);
        assert_eq!(
            master[0].provenance.source_ref.as_deref(),
            Some("#/pictures/0")
        );
        assert_eq!(master[0].provenance.caption_refs, vec!["#/texts/4"]);
        assert_eq!(
            master[0].provenance.bbox,
            Some(vec![10.0, 20.0, 210.0, 170.0])
        );
        assert_eq!(master[0].provenance.xref, Some(12));

        let stored_book = store.find_by_slug(&book.slug).unwrap().unwrap();
        let stored = store.figures(stored_book.id).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].figure_id, master[0].figure_id);
        assert_eq!(stored[0].caption, master[0].caption);
        assert_eq!(stored[0].ai_draft, master[0].ai_draft);
        assert_eq!(stored[0].revisions.len(), 1);
        assert_eq!(stored[0].revisions[0].text, "AI draft");
        assert_eq!(stored[0].reviewed, master[0].reviewed);
        assert_eq!(stored[0].ai_generated, master[0].ai_generated);
        assert_eq!(
            stored[0].provenance.source_ref,
            master[0].provenance.source_ref
        );
        assert_eq!(stored[0].provenance.bbox, master[0].provenance.bbox);
        assert_eq!(stored[0].provenance.xref, master[0].provenance.xref);

        // A second rescan changes nothing: ids are not double-prefixed.
        let before = std::fs::read(book_dir.join("figures.json")).unwrap();
        rescan(&vault, &store).unwrap();
        assert_eq!(
            std::fs::read(book_dir.join("figures.json")).unwrap(),
            before
        );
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
        let figures_before = std::fs::read(book_dir.join("figures.json")).unwrap();
        let blocks_before = std::fs::read(book_dir.join("blocks.jsonl")).unwrap();
        let chunks_before = std::fs::read(book_dir.join("chunks.jsonl")).unwrap();
        rescan(&vault, &store).unwrap();
        assert_eq!(
            std::fs::read_to_string(book_dir.join("book.json")).unwrap(),
            newer
        );
        // Companion master files of a future-schema book stay untouched too.
        assert_eq!(
            std::fs::read(book_dir.join("figures.json")).unwrap(),
            figures_before
        );
        assert_eq!(
            std::fs::read(book_dir.join("blocks.jsonl")).unwrap(),
            blocks_before
        );
        assert_eq!(
            std::fs::read(book_dir.join("chunks.jsonl")).unwrap(),
            chunks_before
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
            pipeline_version: "0.4.0".into(),
            block_ids: Vec::new(),
        };
        crate::chunk::write_chunks(&dir.path().join("chunks.jsonl"), &[chunk]).unwrap();
        let (chunks, _) = chunks_from_files(dir.path(), "demo").unwrap();
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].chunk_id, "demo-abc");
    }

    #[test]
    fn effective_correction_report_matches_the_indexed_text() {
        let dir = tempfile::tempdir().unwrap();
        let book_dir = dir.path();
        std::fs::write(
            book_dir.join("meta.json"),
            r#"{"page_labels":[
                {"page":1,"ocr_confidence":95.0,"chars":120},
                {"page":2,"ocr_confidence":20.0,"chars":40},
                {"page":3,"ocr_confidence":20.0,"chars":40}
            ]}"#,
        )
        .unwrap();
        let blocks = [
            r#"{"page":1,"tier":1,"block_id":"b1","text":"Original ordinary passage on a clean page with enough words.","heading":false,"level":0,"size":10.0,"bold":false,"type":"text"}"#,
            r#"{"page":2,"tier":1,"block_id":"b2","text":"Garbled low confidence OCR text that has a valid manual edit.","heading":false,"level":0,"size":10.0,"bold":false,"type":"text"}"#,
            r#"{"page":2,"tier":1,"block_id":"b2-stale","text":"Garbled low confidence OCR text whose correction is stale.","heading":false,"level":0,"size":10.0,"bold":false,"type":"text"}"#,
            r#"{"page":3,"tier":1,"block_id":"b3","text":"Garbled rescued OCR text that is replaced by the rescue record.","heading":false,"level":0,"size":10.0,"bold":false,"type":"text"}"#,
        ]
        .join("\n");
        std::fs::write(book_dir.join("blocks.jsonl"), blocks + "\n").unwrap();
        crate::write_rescues(
            book_dir,
            &[crate::RescuePage {
                page: 3,
                text: "Rescued replacement text for page three with enough characters to keep."
                    .into(),
                model: "fake-vision".into(),
                ai_generated: true,
                reviewed: false,
                created_at: "test".into(),
                page_signature: None,
            }],
        )
        .unwrap();

        let edit = |block_id: &str, original: &str, replacement: &str| {
            crate::new_correction(
                block_id,
                original,
                crate::CorrectionOp::EditText,
                Some(replacement.into()),
                None,
            )
        };
        let corrections = vec![
            edit(
                "b1",
                "Original ordinary passage on a clean page with enough words.",
                "Corrected ordinary passage on a clean page with enough words.",
            ),
            edit(
                "b2",
                "Garbled low confidence OCR text that has a valid manual edit.",
                "Manually corrected passage on low-confidence page.",
            ),
            edit(
                "b2-stale",
                "Different earlier text hash.",
                "Should never appear from stale low-confidence edit.",
            ),
            edit(
                "b3",
                "Garbled rescued OCR text that is replaced by the rescue record.",
                "Should never appear from rescued page.",
            ),
            edit(
                "missing-block",
                "Something else",
                "Should never appear for a missing block.",
            ),
        ];
        crate::write_corrections(&book_dir.join("corrections.jsonl"), &corrections).unwrap();

        let (chunks, report) = chunks_from_files(book_dir, "demo").unwrap();
        assert_eq!(report.applied, 2);
        assert!(report.conflicts.is_empty());
        let unknown: HashSet<&str> = report.unknown_blocks.iter().map(String::as_str).collect();
        assert_eq!(unknown, HashSet::from(["b2-stale", "b3", "missing-block"]));

        let joined: String = chunks
            .iter()
            .map(|chunk| chunk.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("Corrected ordinary passage"));
        assert!(!joined.contains("Original ordinary passage"));
        assert!(joined.contains("Manually corrected passage on low-confidence page."));
        assert!(!joined.contains("Should never appear from stale"));
        assert!(joined.contains("Rescued replacement text"));
        assert!(!joined.contains("Should never appear from rescued"));
        assert!(!joined.contains("Garbled low confidence"));
        assert!(!joined.contains("Garbled rescued"));
        assert!(
            chunks
                .iter()
                .any(|chunk| chunk.block_ids.iter().any(|id| id == "rescue-p0003"))
        );

        // Source text changed since correction creation: reported as a
        // conflict and never applied to the indexed text.
        let conflict_correction = edit(
            "b1",
            "Some earlier source text",
            "Conflicting replacement that must not apply.",
        );
        crate::write_corrections(&book_dir.join("corrections.jsonl"), &[conflict_correction])
            .unwrap();
        let (chunks2, report2) = chunks_from_files(book_dir, "demo").unwrap();
        assert_eq!(report2.applied, 0);
        assert_eq!(report2.conflicts.len(), 1);
        assert_eq!(report2.conflicts[0].block_id, "b1");
        assert!(
            chunks2
                .iter()
                .all(|chunk| !chunk.text.contains("Conflicting replacement"))
        );
    }
}
