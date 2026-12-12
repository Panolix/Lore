use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lore_core::chunk::{
    Block, Chunk, ChunkOptions, PageDoc, chunk_book, read_blocks, write_chunks,
};
use lore_core::{
    ApplyReport, Book, BookStatus, CoreError, Extractor, Result, Stage, StageStatus, Store, Vault,
    VaultConfig, apply_corrections, load_corrections, read_book_file, read_figures, scope_figures,
    sha256_file, write_book_file, write_figures, write_stage_manifest,
};

use crate::event::ExtractEvent;
use crate::runner::{ExtractOptions, Sidecar};

#[derive(Debug, Clone)]
pub struct IngestRequest {
    pub source: PathBuf,
    pub title: Option<String>,
    pub subject: String,
    pub grade: Option<u8>,
    /// Every grade the material covers. Empty means fall back to `grade` or
    /// infer from the title.
    pub grades: Vec<u8>,
    pub language: String,
    pub material_type: String,
    pub tags: Vec<String>,
    pub dpi: u32,
    pub ocr_dpi: u32,
    pub ocr_confidence: bool,
    pub first_page: Option<u32>,
    pub last_page: Option<u32>,
    pub page_images: bool,
    pub figures: bool,
    /// Explicit saved choice: `auto`, `pymupdf`, `docling`, or `vault` to clear
    /// the override. `None` keeps the book's choice (or inherits for a new book).
    pub extractor: Option<String>,
    pub docling_device: String,
    pub docling_table_mode: String,
    /// OCR engine inside Docling: `auto`, `rapidocr`, `rapidocr-torch` or
    /// `tesseract`.
    pub docling_ocr: String,
    /// Explicit OCR language hint (Tesseract-style, e.g. `deu+eng`). Empty
    /// derives it from the material language.
    pub ocr_language: Option<String>,
    /// Re-extract a finished book in place instead of returning the existing id.
    pub force: bool,
}

impl IngestRequest {
    pub fn new(source: impl Into<PathBuf>) -> Self {
        Self {
            source: source.into(),
            title: None,
            subject: String::new(),
            grade: None,
            grades: Vec::new(),
            language: "de".to_string(),
            material_type: "book".to_string(),
            tags: Vec::new(),
            dpi: 140,
            ocr_dpi: 300,
            ocr_confidence: true,
            first_page: None,
            last_page: None,
            page_images: true,
            figures: true,
            extractor: None,
            docling_device: "auto".to_string(),
            docling_table_mode: "accurate".to_string(),
            docling_ocr: "auto".to_string(),
            ocr_language: None,
            force: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum PipelineEvent {
    StageStarted {
        book_id: i64,
        stage: Stage,
    },
    StageFinished {
        book_id: i64,
        stage: Stage,
        message: String,
    },
    Extract {
        book_id: i64,
        event: ExtractEvent,
    },
    Finished {
        book_id: i64,
        pages: u32,
        chars: u64,
        chunks: usize,
        figures: usize,
        needs_ocr: u32,
        tool: Option<String>,
    },
    Failed {
        book_id: i64,
        message: String,
    },
}

/// Copy a supported material into the vault, extract, chunk and index it. Idempotent by hash.
pub fn ingest(
    vault: &Vault,
    store: &Store,
    sidecar: &Sidecar,
    request: &IngestRequest,
    emit: &mut dyn FnMut(PipelineEvent),
) -> Result<i64> {
    if !request.source.is_file() {
        return Err(CoreError::msg(format!(
            "Material not found: {}",
            request.source.display()
        )));
    }
    if !lore_core::config::is_valid_docling_ocr(&request.docling_ocr) {
        return Err(CoreError::msg(format!(
            "unknown Docling OCR engine '{}'; expected {}",
            request.docling_ocr,
            lore_core::config::DOCLING_OCR_ENGINES.join(", ")
        )));
    }

    let format = lore_core::SourceFormat::from_path(&request.source)?;
    if format == lore_core::SourceFormat::Docx
        && (request.first_page.is_some() || request.last_page.is_some())
    {
        return Err(CoreError::msg(
            "Word has no stable physical pages; import the whole document and cite sections",
        ));
    }
    let source_file = lore_core::source_filename(&request.source)?;
    let sha = sha256_file(&request.source)?;
    let existing = store.find_by_sha(&sha)?;
    // book.json is authoritative, including edits made outside Lore.
    let saved_extractor = match &existing {
        Some(book) => read_book_file(&vault.book_dir(&book.slug))?
            .map(|file| file.extractor)
            .unwrap_or(book.extractor),
        None => None,
    };
    let vault_config = VaultConfig::load(&vault.config_path());
    let (book_extractor, extractor) = resolve_material_extractor(
        request.extractor.as_deref(),
        saved_extractor,
        &vault_config.extractor,
        format,
    )?;

    // Completed books are idempotent. Failed or incomplete ones are retried in place
    // instead of creating a duplicate slug.
    if let Some(book) = &existing {
        let chunks = store.chunk_count(book.id).unwrap_or(0);
        if !request.force && book.status == BookStatus::Ready && chunks > 0 {
            // Re-adding a finished book is idempotent, but explicit metadata
            // edits must still be applied instead of silently ignored.
            if !request.subject.trim().is_empty()
                || request.grade.is_some()
                || !request.grades.is_empty()
                || !request.tags.is_empty()
                || request.extractor.is_some()
                || book.extractor != book_extractor
            {
                let subject = if request.subject.trim().is_empty() {
                    book.subject.clone()
                } else {
                    request.subject.clone()
                };
                let existing_grades = book.effective_grades();
                let grades = if !request.grades.is_empty() {
                    lore_core::normalize_grades(&request.grades)
                } else if !existing_grades.is_empty() {
                    existing_grades
                } else {
                    request.grade.into_iter().collect()
                };
                let grade = if request.grades.is_empty() {
                    request.grade.or(book.grade)
                } else {
                    grades.first().copied()
                };
                let tags = if request.tags.is_empty() {
                    book.tags.clone()
                } else {
                    request.tags.clone()
                };
                store.update_book_meta_with_grades(
                    book.id,
                    &book.title,
                    &subject,
                    grade,
                    &grades,
                    &book.language,
                    &book.material_type,
                    &tags,
                )?;
                store.set_book_extractor(book.id, book_extractor)?;
                if let Some(updated) = store.get_book(book.id)? {
                    write_book_file(
                        &vault.book_dir(&book.slug),
                        &updated,
                        env!("CARGO_PKG_VERSION"),
                    )?;
                }
            }
            return Ok(book.id);
        }
    }

    let title = existing
        .as_ref()
        .map(|book| book.title.clone())
        .or_else(|| {
            request
                .title
                .clone()
                .filter(|title| !title.trim().is_empty())
        })
        .unwrap_or_else(|| prettify_stem(&request.source));

    let slug = existing
        .as_ref()
        .map(|book| book.slug.clone())
        .unwrap_or_else(|| vault.unique_slug(&title));

    let subject = if request.subject.trim().is_empty() {
        existing
            .as_ref()
            .map(|book| book.subject.clone())
            .filter(|subject| !subject.trim().is_empty())
            .or_else(|| lore_core::infer_subject(&title))
            .unwrap_or_default()
    } else {
        request.subject.clone()
    };
    let mut grades = if !request.grades.is_empty() {
        lore_core::normalize_grades(&request.grades)
    } else if let Some(grade) = request.grade {
        vec![grade]
    } else {
        existing
            .as_ref()
            .map(Book::effective_grades)
            .unwrap_or_default()
    };
    if grades.is_empty() {
        grades = lore_core::infer_grades_from_category(&title);
    }
    let grade = grades
        .first()
        .copied()
        .or(request.grade)
        .or_else(|| existing.as_ref().and_then(|book| book.grade));
    let material_type = {
        let requested = request.material_type.trim().to_lowercase();
        if requested.is_empty() || (requested == "book" && existing.is_some()) {
            existing
                .as_ref()
                .map(|book| book.material_type.clone())
                .unwrap_or_else(|| "book".to_string())
        } else {
            requested
        }
    };
    let tags = if request.tags.is_empty() {
        existing
            .as_ref()
            .map(|book| book.tags.clone())
            .unwrap_or_default()
    } else {
        request.tags.clone()
    };
    let requested_language = lore_core::normalize_language(&request.language);
    let auto_language = requested_language.is_empty();
    let language = if auto_language {
        existing
            .as_ref()
            .map(|book| book.language.clone())
            .unwrap_or_default()
    } else {
        requested_language
    };

    let book_dir = vault.book_dir(&slug);
    std::fs::create_dir_all(&book_dir)?;

    let source = book_dir.join(&source_file);
    copy_source_verified(&request.source, &source, &sha)?;

    let mut book = Book::new(&slug, &title, None, &subject, grade, &language, &sha)
        .with_material_type(material_type.clone())
        .with_tags(tags)
        .with_grades(grades.clone());
    book.extractor = book_extractor;
    book.source_file = source_file;
    let book_id = store.upsert_book(&book)?;
    let stored_book = store.get_book(book_id)?.unwrap_or(book.clone());
    write_book_file(&book_dir, &stored_book, env!("CARGO_PKG_VERSION"))?;

    let job_id = store.begin_job(book_id, "ingest")?;
    store.set_book_status(book_id, BookStatus::Working)?;

    // The sidecar rewrites figures.json from the PDF. Keep the whole previous
    // record (caption, draft, revisions and review state) so re-extracting a
    // book does not throw away work that cost GPU time. Ids are matched by
    // their page-local suffix because older vaults used unprefixed ids.
    let previous_figures = read_figures(&book_dir.join("figures.json")).unwrap_or_default();

    // ------------------------------------------------------------- extract
    store.begin_stage(book_id, Stage::Extract)?;
    emit(PipelineEvent::StageStarted {
        book_id,
        stage: Stage::Extract,
    });

    let options = ExtractOptions {
        title: Some(title.clone()),
        dpi: request.dpi,
        ocr_dpi: request.ocr_dpi,
        ocr_confidence: request.ocr_confidence,
        first_page: request.first_page,
        last_page: request.last_page,
        render_pages: request.page_images,
        figures: request.figures,
        extractor: extractor.as_str().to_string(),
        device: request.docling_device.clone(),
        table_mode: request.docling_table_mode.clone(),
        docling_ocr: request.docling_ocr.clone(),
        ocr_language: request
            .ocr_language
            .clone()
            .unwrap_or_else(|| default_ocr_language(&language)),
    };

    let mut process = match sidecar.spawn_extract(&source, &book_dir, &options) {
        Ok(process) => process,
        Err(error) => {
            return fail(
                store,
                book_id,
                job_id,
                emit,
                Stage::Extract,
                &book_dir,
                error.to_string(),
            );
        }
    };

    let mut tool: Option<String> = None;
    let mut pages = 0u32;
    let mut chars = 0u64;
    let mut needs_ocr = 0u32;

    while let Some(event) = process.next_event() {
        emit(PipelineEvent::Extract {
            book_id,
            event: event.clone(),
        });

        match &event {
            ExtractEvent::Start { tool: reported, .. } => {
                tool = reported.clone();
            }
            ExtractEvent::Progress { page, total } if *page > 0 && *total > 0 => {
                let progress = *page as f32 / *total as f32;
                store.set_job_progress(job_id, progress * 0.78, None)?;
            }
            ExtractEvent::Progress { .. } | ExtractEvent::Heartbeat => {}
            ExtractEvent::Done {
                pages: done_pages,
                chars: done_chars,
                needs_ocr: done_ocr,
                tool: reported,
                ..
            } => {
                pages = *done_pages;
                chars = *done_chars;
                needs_ocr = *done_ocr;
                tool = reported.clone().or(tool);
                store.set_book_extracted(book_id, pages, chars)?;
                let message = format!(
                    "{pages} {} · {chars} chars · {needs_ocr} position(s) have little text",
                    format.position_plural()
                );
                store.finish_stage(
                    book_id,
                    Stage::Extract,
                    StageStatus::Done,
                    Some(&message),
                    tool.as_deref(),
                )?;
                emit(PipelineEvent::StageFinished {
                    book_id,
                    stage: Stage::Extract,
                    message,
                });
                break;
            }
            ExtractEvent::Error { message } => {
                let _ = process.wait();
                return fail(
                    store,
                    book_id,
                    job_id,
                    emit,
                    Stage::Extract,
                    &book_dir,
                    message.clone(),
                );
            }
            ExtractEvent::Warn { .. } => {}
        }
    }

    if pages == 0 {
        let timed_out = process.timed_out();
        let status = process.wait();
        let stderr = process.stderr_tail();
        let reason = if timed_out {
            format!(
                "sidecar produced no progress for 180 s and was stopped; {}",
                stderr.trim()
            )
        } else {
            match status {
                Ok(status) if status.success() => {
                    "sidecar exited without reporting completion".to_string()
                }
                Ok(status) => format!("sidecar exited with {status}: {}", stderr.trim()),
                Err(error) => format!("could not wait for sidecar: {error}; {}", stderr.trim()),
            }
        };
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Extract,
            &book_dir,
            reason,
        );
    }

    let _ = process.wait();
    let _ = store.set_job_progress(job_id, 0.82, Some("figures"));

    // Language is detected from the extracted text when the upload form left it
    // on automatic. An explicit language always wins.
    if auto_language && let Ok(sample) = std::fs::read_to_string(book_dir.join("book.md")) {
        let detected = detect_language(&sample);
        if !detected.is_empty() {
            let _ = store.set_book_language(book_id, &detected);
        }
    }

    // ------------------------------------------------------------- figures
    store.begin_stage(book_id, Stage::Figures)?;
    emit(PipelineEvent::StageStarted {
        book_id,
        stage: Stage::Figures,
    });

    let mut figures = match read_figures(&book_dir.join("figures.json")) {
        Ok(figures) => figures,
        Err(error) => {
            return fail(
                store,
                book_id,
                job_id,
                emit,
                Stage::Figures,
                &book_dir,
                error.to_string(),
            );
        }
    };
    let mut restored = 0usize;
    scope_figures(&slug, &mut figures);
    for figure in &mut figures {
        let Some(previous) = previous_figures
            .iter()
            .find(|previous| same_figure(&slug, &previous.figure_id, &figure.figure_id))
        else {
            continue;
        };
        if figure.caption.is_none() && previous.caption.is_some() {
            figure.caption = previous.caption.clone();
            figure.ai_generated = previous.ai_generated;
            restored += 1;
        }
        if figure.ai_draft.is_none() {
            figure.ai_draft = previous.ai_draft.clone();
        }
        if figure.revisions.is_empty() {
            figure.revisions = previous.revisions.clone();
        }
        figure.reviewed |= previous.reviewed;
    }
    if restored > 0
        && let Err(error) = write_figures(&book_dir.join("figures.json"), &figures)
    {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Figures,
            &book_dir,
            error.to_string(),
        );
    }
    let figure_count = match store.replace_figures(book_id, &figures) {
        Ok(count) => count,
        Err(error) => {
            return fail(
                store,
                book_id,
                job_id,
                emit,
                Stage::Figures,
                &book_dir,
                error.to_string(),
            );
        }
    };
    let figure_message = if figure_count == 0 {
        "no raster figures found".to_string()
    } else {
        plural(figure_count, "figure")
    };
    if let Err(error) = store.finish_stage(
        book_id,
        Stage::Figures,
        StageStatus::Done,
        Some(&figure_message),
        None,
    ) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Figures,
            &book_dir,
            error.to_string(),
        );
    }
    emit(PipelineEvent::StageFinished {
        book_id,
        stage: Stage::Figures,
        message: figure_message,
    });

    // ------------------------------------------------------------- caption
    // Descriptions are opt-in: adding a book must not download or start a
    // multi-gigabyte vision model on its own.
    if let Err(error) = store.finish_stage(
        book_id,
        Stage::Caption,
        StageStatus::Skipped,
        Some("run `lore caption` to describe figures"),
        None,
    ) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Caption,
            &book_dir,
            error.to_string(),
        );
    }

    // --------------------------------------------------------------- chunk
    let _ = store.set_job_progress(job_id, 0.9, Some("chunking"));
    if let Err(error) = store.begin_stage(book_id, Stage::Chunk) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Chunk,
            &book_dir,
            error.to_string(),
        );
    }
    emit(PipelineEvent::StageStarted {
        book_id,
        stage: Stage::Chunk,
    });

    let (chunks, correction_report) = match chunks_from_disk(&book_dir, &slug) {
        Ok(chunks) => chunks,
        Err(error) => {
            return fail(
                store,
                book_id,
                job_id,
                emit,
                Stage::Chunk,
                &book_dir,
                error.to_string(),
            );
        }
    };
    if !correction_report.conflicts.is_empty() || !correction_report.unknown_blocks.is_empty() {
        emit(PipelineEvent::Extract {
            book_id,
            event: ExtractEvent::Warn {
                page: None,
                code: "corrections".to_string(),
                message: format!(
                    "{} correction conflict(s), {} unknown block(s)",
                    correction_report.conflicts.len(),
                    correction_report.unknown_blocks.len()
                ),
            },
        });
    }

    if let Err(error) = write_chunks(&book_dir.join("chunks.jsonl"), &chunks) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Chunk,
            &book_dir,
            error.to_string(),
        );
    }
    let chunk_count = match store.replace_chunks(book_id, &chunks) {
        Ok(count) => count,
        Err(error) => {
            return fail(
                store,
                book_id,
                job_id,
                emit,
                Stage::Chunk,
                &book_dir,
                error.to_string(),
            );
        }
    };
    let chunk_message = plural(chunk_count, "chunk");
    if let Err(error) = store.finish_stage(
        book_id,
        Stage::Chunk,
        StageStatus::Done,
        Some(&chunk_message),
        None,
    ) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Chunk,
            &book_dir,
            error.to_string(),
        );
    }
    emit(PipelineEvent::StageFinished {
        book_id,
        stage: Stage::Chunk,
        message: chunk_message,
    });

    // Auto tags: the subject and grade are explicit, the rest comes from the
    // chapter structure. They are stored as metadata for agents and filters.
    if request.tags.is_empty() {
        let tags = auto_tags(&subject, &grades, &material_type, &chunks);
        if !tags.is_empty() {
            let _ = store.set_book_tags(book_id, &tags);
        }
    }

    // -------------------------------------------------------------- embed
    // Embedding is a separate, model-dependent step: `lore embed` or the Models
    // screen. A book is searchable by keyword the moment chunking finishes.
    if let Err(error) = store.finish_stage(
        book_id,
        Stage::Embed,
        StageStatus::Skipped,
        Some("keyword index only — install an embedding model for automatic vectors"),
        None,
    ) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Embed,
            &book_dir,
            error.to_string(),
        );
    }

    let status = if chunk_count > 0 {
        BookStatus::Ready
    } else {
        BookStatus::Extracted
    };
    if let Err(error) = store.set_book_status(book_id, status) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Chunk,
            &book_dir,
            error.to_string(),
        );
    }

    if let Some(book) = store.get_book(book_id)?
        && let Err(error) = write_book_file(&book_dir, &book, env!("CARGO_PKG_VERSION"))
    {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Chunk,
            &book_dir,
            error.to_string(),
        );
    }
    if let Ok(health) = lore_core::check_book(vault, store, &slug) {
        let _ = lore_core::write_health(vault, &health);
    }

    let summary = format!(
        "{} · {} · {}",
        plural(pages as usize, format.position_name()),
        plural(chunk_count, "chunk"),
        plural(figure_count, "figure")
    );
    let _ = store.set_job_progress(job_id, 1.0, Some(&summary));
    if let Err(error) = store.end_job(job_id, "done", Some(&summary)) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            Stage::Embed,
            &book_dir,
            error.to_string(),
        );
    }

    emit(PipelineEvent::Finished {
        book_id,
        pages,
        chars,
        chunks: chunk_count,
        figures: figure_count,
        needs_ocr,
        tool,
    });

    write_stage_manifest(store, book_id, &book_dir);

    Ok(book_id)
}

/// Rebuild chunks and figures for an already-extracted book (e.g. after a chunker change).
pub fn rechunk(vault: &Vault, store: &Store, book_id: i64) -> Result<usize> {
    let Some(book) = store.get_book(book_id)? else {
        return Err(CoreError::msg("book not found"));
    };
    let book_dir = vault.book_dir(&book.slug);

    let mut figures = read_figures(&book_dir.join("figures.json")).unwrap_or_default();
    scope_figures(&book.slug, &mut figures);
    store.replace_figures(book_id, &figures)?;
    let _ = write_figures(&book_dir.join("figures.json"), &figures);

    let (chunks, _) = chunks_from_disk(&book_dir, &book.slug)?;
    write_chunks(&book_dir.join("chunks.jsonl"), &chunks)?;
    store.replace_chunks(book_id, &chunks)?;

    store.finish_stage(
        book_id,
        Stage::Chunk,
        StageStatus::Done,
        Some(&format!("{} chunks", chunks.len())),
        None,
    )?;
    store.set_book_status(
        book_id,
        if chunks.is_empty() {
            BookStatus::Extracted
        } else {
            BookStatus::Ready
        },
    )?;

    write_stage_manifest(store, book_id, &book_dir);
    if let Some(book) = store.get_book(book_id)? {
        write_book_file(&book_dir, &book, env!("CARGO_PKG_VERSION"))?;
    }
    if let Ok(health) = lore_core::check_book(vault, store, &book.slug) {
        let _ = lore_core::write_health(vault, &health);
    }

    Ok(chunks.len())
}

fn chunks_from_disk(book_dir: &Path, slug: &str) -> Result<(Vec<Chunk>, ApplyReport)> {
    let blocks_path = book_dir.join("blocks.jsonl");
    if blocks_path.is_file() {
        let mut blocks = read_blocks(&blocks_path)?;
        let low_confidence =
            lore_core::low_confidence_page_numbers(book_dir, 50.0).unwrap_or_default();
        if !low_confidence.is_empty() {
            for page in &mut blocks {
                if low_confidence.contains(&page.page) {
                    page.blocks.clear();
                }
            }
        }
        let had_rescue = apply_rescued_pages(book_dir, &mut blocks);
        let corrections = load_corrections(&book_dir.join("corrections.jsonl"))?;
        let report = apply_corrections(&mut blocks, &corrections);
        let mut options = ChunkOptions::default();
        if had_rescue {
            // Chapter-opener rescues can be a single short title; keep it.
            options.min_chars = 16;
        }
        let mut chunks = chunk_book(slug, &blocks, &options);
        apply_structure_from_dir(book_dir, &mut chunks);
        return Ok((chunks, report));
    }

    Ok((Vec::new(), ApplyReport::default()))
}

fn apply_rescued_pages(book_dir: &Path, pages: &mut Vec<PageDoc>) -> bool {
    let Ok(rescues) = lore_core::read_rescues(book_dir) else {
        return false;
    };
    if rescues.is_empty() {
        return false;
    }
    let by_page: HashMap<u32, &lore_core::RescuePage> =
        rescues.iter().map(|rescue| (rescue.page, rescue)).collect();
    for page in pages.iter_mut() {
        if let Some(rescue) = by_page.get(&page.page) {
            page.blocks = vec![rescue_block(rescue)];
            page.ocr = true;
        }
    }
    let existing: std::collections::HashSet<u32> = pages.iter().map(|page| page.page).collect();
    for rescue in &rescues {
        if existing.contains(&rescue.page) {
            continue;
        }
        pages.push(PageDoc {
            page: rescue.page,
            printed_page: None,
            ocr: true,
            width: 0.0,
            height: 0.0,
            blocks: vec![rescue_block(rescue)],
        });
    }
    pages.sort_by_key(|page| page.page);
    true
}

fn rescue_block(rescue: &lore_core::RescuePage) -> Block {
    Block {
        block_id: Some(format!("rescue-p{:04}", rescue.page)),
        text: rescue.text.clone(),
        size: 0.0,
        bold: false,
        heading: false,
        level: 0,
        is_table: false,
    }
}

fn apply_structure_from_dir(book_dir: &Path, chunks: &mut [Chunk]) {
    if let Ok(Some(structure)) =
        lore_core::structure::read_structure(&lore_core::structure::structure_path(book_dir))
    {
        lore_core::structure::apply(&structure, chunks);
    }
}

/// Verify the copy before replacing the original; interrupted copies have
/// unique partial names and never delete a previous source first.
fn copy_source_verified(source: &Path, destination: &Path, expected_sha: &str) -> Result<()> {
    if destination.is_file() {
        match sha256_file(destination) {
            Ok(existing) if existing == expected_sha => return Ok(()),
            _ => {}
        }
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let part = destination.with_extension(format!("{}-{nanos}.part", std::process::id()));
    let mut output = std::fs::File::options()
        .create_new(true)
        .write(true)
        .open(&part)?;
    let mut input = std::fs::File::open(source)?;
    std::io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    drop(output);
    let copied = sha256_file(&part)?;
    if copied != expected_sha {
        let _ = std::fs::remove_file(&part);
        return Err(CoreError::msg(format!(
            "source copy failed hash verification: expected {expected_sha}, got {copied}"
        )));
    }
    std::fs::rename(&part, destination)?;
    Ok(())
}

fn same_figure(slug: &str, previous_id: &str, current_id: &str) -> bool {
    if previous_id == current_id {
        return true;
    }
    let suffix = |id: &str| -> String {
        id.strip_prefix(&format!("{slug}-"))
            .or_else(|| id.strip_prefix(&format!("{slug}/")))
            .unwrap_or(id)
            .to_string()
    };
    suffix(previous_id) == suffix(current_id)
}

fn fail(
    store: &Store,
    book_id: i64,
    job_id: i64,
    emit: &mut dyn FnMut(PipelineEvent),
    stage: Stage,
    book_dir: &Path,
    message: String,
) -> Result<i64> {
    // A failure after extraction still leaves a usable book; say so honestly.
    let status = if stage == Stage::Extract {
        BookStatus::Failed
    } else {
        BookStatus::Extracted
    };

    let _ = store.set_book_status(book_id, status);
    let _ = store.finish_stage(book_id, stage, StageStatus::Failed, Some(&message), None);
    let _ = store.end_job(job_id, "failed", Some(&message));
    if let Ok(Some(book)) = store.get_book(book_id) {
        let _ = write_book_file(book_dir, &book, env!("CARGO_PKG_VERSION"));
    }
    write_stage_manifest(store, book_id, book_dir);
    emit(PipelineEvent::Failed {
        book_id,
        message: message.clone(),
    });
    Err(CoreError::msg(message))
}

fn resolve_material_extractor(
    requested: Option<&str>,
    saved: Option<Extractor>,
    vault: &str,
    format: lore_core::SourceFormat,
) -> Result<(Option<Extractor>, Extractor)> {
    if format == lore_core::SourceFormat::Pdf {
        return resolve_extractor(requested, saved, vault);
    }
    let choice = match requested {
        None => saved,
        Some("vault") => None,
        Some(value) => Some(value.parse()?),
    };
    if choice == Some(Extractor::Pymupdf) {
        return Err(CoreError::msg(
            "DOCX, PPTX and image imports require Docling; PyMuPDF is a PDF-only choice",
        ));
    }
    // A PDF-specific vault preference must not route Office files into PyMuPDF.
    Ok((choice, Extractor::Docling))
}

fn resolve_extractor(
    requested: Option<&str>,
    saved: Option<Extractor>,
    vault: &str,
) -> Result<(Option<Extractor>, Extractor)> {
    let choice = match requested {
        None => saved,
        Some("vault") => None,
        Some(value) => Some(value.parse()?),
    };
    let effective = match choice {
        Some(value) => value,
        None => vault.parse()?,
    };
    Ok((choice, effective))
}

fn plural(count: usize, singular: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {singular}s")
    }
}

/// Tesseract-style language hint for the sidecar. English/German books use the
/// matching pack; auto/other material keeps the bilingual default.
fn default_ocr_language(language: &str) -> String {
    match language.trim().to_lowercase().as_str() {
        "de" | "ger" | "deu" => "deu".to_string(),
        "en" | "eng" => "eng".to_string(),
        _ => "deu+eng".to_string(),
    }
}

/// Cheap language guess from the extracted text: German function words plus
/// umlauts against English function words. Good enough for the two languages
/// the fixture library uses; an explicit language is never overridden.
fn detect_language(text: &str) -> String {
    let sample: String = text.chars().take(16_000).collect::<String>().to_lowercase();
    let german = [
        " der ", " die ", " das ", " und ", " ist ", " nicht ", " mit ", " den ", " ein ",
        " eine ", " zu ", " von ", " auf ", " für ", " werden ",
    ]
    .iter()
    .map(|word| sample.matches(word).count())
    .sum::<usize>()
        + sample.matches(['ä', 'ö', 'ü', 'ß']).count() * 2;
    let english = [
        " the ", " and ", " is ", " not ", " with ", " of ", " to ", " in ", " that ", " for ",
        " this ", " from ", " are ", " was ", " as ",
    ]
    .iter()
    .map(|word| sample.matches(word).count())
    .sum::<usize>();

    if german >= english && german > 0 {
        "de".to_string()
    } else if english > 0 {
        "en".to_string()
    } else {
        String::new()
    }
}

fn push_tag(tags: &mut Vec<String>, tag: String) {
    // OCR headings occasionally contain underscores from gap lines. They are
    // not meaningful in a tag and make the Library filter look broken. The
    // shared sanitizer also drops one-letter soup and quote fragments.
    let Some(tag) = lore_core::sanitize_tag(&tag.to_lowercase()) else {
        return;
    };
    if !tags.iter().any(|existing| existing == &tag) {
        tags.push(tag);
    }
}

fn auto_tags(subject: &str, grades: &[u8], material_type: &str, chunks: &[Chunk]) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();

    if !subject.trim().is_empty() {
        push_tag(&mut tags, subject.to_string());
    }
    for grade in grades {
        push_tag(&mut tags, format!("grade {grade}"));
    }
    if !material_type.trim().is_empty() && material_type != "book" {
        push_tag(&mut tags, material_type.to_string());
    }

    // A real chapter heading repeats across its chunks. One-off OCR lines are
    // usually page furniture, figure labels or recognition noise; counting
    // them stops those from becoming tags.
    let mut chapter_counts: HashMap<String, usize> = HashMap::new();
    for chunk in chunks {
        if let Some(chapter) = chunk.chapter.as_deref() {
            *chapter_counts
                .entry(chapter.trim().to_lowercase())
                .or_default() += 1;
        }
    }

    let generic = [
        "introduction",
        "einleitung",
        "vorwort",
        "contents",
        "inhaltsverzeichnis",
        "overview",
        "übungen",
        "loesungen",
        "lösungen",
    ];
    for chunk in chunks {
        if tags.len() >= 8 {
            break;
        }
        let Some(chapter) = chunk.chapter.as_deref() else {
            continue;
        };
        let chapter = chapter.trim();
        let lower = chapter.to_lowercase();
        if chapter_counts.get(&lower).copied().unwrap_or(0) < 2
            || !plausible_heading(chapter)
            || generic.iter().any(|word| lower.contains(word))
            || (lower.starts_with("unit ") && lower.split_whitespace().count() <= 3)
            || (lower.starts_with("part ") && lower.split_whitespace().count() <= 3)
        {
            continue;
        }
        push_tag(&mut tags, chapter.to_string());
    }

    tags.truncate(8);
    tags
}

/// OCR often produces lines that look like headings but are noise. Keep only
/// short, mostly alphanumeric lines with a normal vowel ratio and no stray
/// punctuation or one-letter token soup.
fn plausible_heading(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let length = chars.len();
    if !(3..=48).contains(&length) {
        return false;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() || words.len() > 8 {
        return false;
    }
    if text.contains(" - ")
        || text
            .chars()
            .any(|ch| matches!(ch, '\'' | '"' | '`' | '´' | '’' | '‘'))
    {
        return false;
    }
    if words
        .iter()
        .filter(|word| word.chars().filter(|ch| ch.is_alphabetic()).count() <= 1)
        .count()
        > 1
    {
        return false;
    }
    let average_letters = words
        .iter()
        .map(|word| word.chars().filter(|ch| ch.is_alphabetic()).count())
        .sum::<usize>() as f32
        / words.len() as f32;
    if average_letters < 3.0 {
        return false;
    }
    for word in &words {
        let letters = word.chars().filter(|ch| ch.is_alphabetic()).count();
        if letters >= 3 && !word.chars().any(is_vowel) {
            return false;
        }
    }
    let letters = chars.iter().filter(|ch| ch.is_alphabetic()).count();
    let clean = chars
        .iter()
        .filter(|ch| {
            ch.is_alphanumeric()
                || ch.is_whitespace()
                || matches!(ch, ':' | '-' | '&' | ',' | '.' | '/' | '(' | ')')
        })
        .count();
    let vowels = chars.iter().filter(|ch| is_vowel(**ch)).count();

    letters >= 3 && clean as f32 / length as f32 >= 0.82 && vowels as f32 / letters as f32 >= 0.22
}

fn is_vowel(ch: char) -> bool {
    matches!(
        ch.to_lowercase().next().unwrap_or(ch),
        'a' | 'e' | 'i' | 'o' | 'u' | 'ä' | 'ö' | 'ü' | 'y'
    )
}

fn prettify_stem(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Untitled");

    let spaced = stem.replace(['_', '-'], " ");
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_materials_use_docling_even_with_a_pdf_specific_vault_default() {
        assert_eq!(
            resolve_material_extractor(None, None, "pymupdf", lore_core::SourceFormat::Docx)
                .unwrap(),
            (None, Extractor::Docling)
        );
        assert!(
            resolve_material_extractor(
                Some("pymupdf"),
                None,
                "auto",
                lore_core::SourceFormat::Pptx
            )
            .is_err()
        );
        assert_eq!(
            resolve_material_extractor(
                Some("vault"),
                Some(Extractor::Docling),
                "pymupdf",
                lore_core::SourceFormat::Image
            )
            .unwrap(),
            (None, Extractor::Docling)
        );
    }

    #[test]
    fn verified_copy_replaces_only_after_validation_and_never_disguises_source() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("sheet.docx");
        let destination = dir.path().join("source.docx");
        std::fs::write(&source, b"new source").unwrap();
        std::fs::write(&destination, b"old source").unwrap();
        assert!(copy_source_verified(&source, &destination, "wrong hash").is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"old source");
        copy_source_verified(&source, &destination, &sha256_file(&source).unwrap()).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"new source");
        assert!(!dir.path().join("source.pdf").exists());
    }

    #[test]
    fn rescued_pages_replace_failed_ocr_blocks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("blocks.jsonl"),
            r#"{"page":8,"tier":1,"block_id":"b8","text":"Drlrl sar Joqus dr - J dnr","heading":false,"level":0,"size":0.0,"bold":false,"type":"text"}
"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[{"page":8,"ocr_confidence":20.0,"chars":20}]}"#,
        )
        .unwrap();
        lore_core::write_rescues(
            dir.path(),
            &[lore_core::RescuePage {
                page: 8,
                text: "1. Die Mauer – Ein Symbol der Teilung".into(),
                model: "fake-vision".into(),
                ai_generated: true,
                reviewed: false,
                created_at: "test".into(),
            }],
        )
        .unwrap();

        let (chunks, _) = chunks_from_disk(dir.path(), "buch").unwrap();
        assert!(chunks.iter().any(|chunk| chunk.text.contains("Die Mauer")));
        assert!(chunks.iter().all(|chunk| !chunk.text.contains("Drlrl sar")));
        assert!(
            chunks
                .iter()
                .any(|chunk| chunk.block_ids.iter().any(|id| id == "rescue-p0008"))
        );
    }

    fn chunk(chapter: &str, text: &str) -> Chunk {
        Chunk {
            chunk_id: format!("c-{chapter}"),
            chapter: Some(chapter.to_string()),
            section: None,
            pages: "1".to_string(),
            kind: "explanation".to_string(),
            tokens: 10,
            text: text.to_string(),
            text_hash: lore_core::chunk::content_hash(text),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: String::new(),
            block_ids: Vec::new(),
        }
    }

    #[test]
    fn extractor_precedence_is_explicit_then_book_then_vault() {
        assert_eq!(
            resolve_extractor(None, None, "auto").unwrap(),
            (None, Extractor::Auto)
        );
        assert_eq!(
            resolve_extractor(None, None, "docling").unwrap(),
            (None, Extractor::Docling)
        );
        assert_eq!(
            resolve_extractor(None, Some(Extractor::Pymupdf), "docling").unwrap(),
            (Some(Extractor::Pymupdf), Extractor::Pymupdf)
        );
        assert_eq!(
            resolve_extractor(Some("docling"), Some(Extractor::Pymupdf), "auto").unwrap(),
            (Some(Extractor::Docling), Extractor::Docling)
        );
        assert_eq!(
            resolve_extractor(Some("auto"), Some(Extractor::Pymupdf), "docling").unwrap(),
            (Some(Extractor::Auto), Extractor::Auto)
        );
        assert_eq!(
            resolve_extractor(Some("vault"), Some(Extractor::Pymupdf), "docling").unwrap(),
            (None, Extractor::Docling)
        );
        assert!(resolve_extractor(Some("unknown"), None, "auto").is_err());
        assert!(resolve_extractor(None, None, "unknown").is_err());
        // A valid book choice does not depend on a broken vault setting.
        assert!(resolve_extractor(None, Some(Extractor::Pymupdf), "unknown").is_ok());
    }

    #[test]
    fn ready_book_updates_extractor_without_reextracting_and_keeps_it_on_metadata_edits() {
        let base = std::env::temp_dir().join(format!(
            "lore-ingest-extractor-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let vault = Vault::open(&base).unwrap();
        let source = base.join("synthetic.pdf");
        std::fs::write(&source, b"not a PDF: extraction must not run").unwrap();
        let store = Store::open_in_memory().unwrap();
        let mut book = Book::new(
            "test",
            "Test",
            None,
            "",
            None,
            "en",
            sha256_file(&source).unwrap(),
        );
        book.status = BookStatus::Ready;
        book.extractor = Some(Extractor::Docling);
        let id = store.upsert_book(&book).unwrap();
        store
            .replace_chunks(id, &[chunk("Chapter", "Fixture text")])
            .unwrap();
        write_book_file(&vault.book_dir("test"), &book, "test").unwrap();
        let sidecar = Sidecar::discover();
        let mut request = IngestRequest::new(&source);
        request.extractor = Some("pymupdf".into());
        let mut no_events = |_| panic!("idempotent ingest must not start extraction");
        assert_eq!(
            ingest(&vault, &store, &sidecar, &request, &mut no_events).unwrap(),
            id
        );
        assert_eq!(
            store.get_book(id).unwrap().unwrap().extractor,
            Some(Extractor::Pymupdf)
        );

        request.extractor = None;
        request.subject = "English".into();
        ingest(&vault, &store, &sidecar, &request, &mut no_events).unwrap();
        assert_eq!(
            read_book_file(&vault.book_dir("test"))
                .unwrap()
                .unwrap()
                .extractor,
            Some(Extractor::Pymupdf)
        );

        // An external book.json edit wins over the cached value.
        let mut file = read_book_file(&vault.book_dir("test")).unwrap().unwrap();
        file.extractor = Some(Extractor::Auto);
        lore_core::write_json_atomic(&vault.book_dir("test").join("book.json"), &file).unwrap();
        request.subject.clear();
        ingest(&vault, &store, &sidecar, &request, &mut no_events).unwrap();
        assert_eq!(
            store.get_book(id).unwrap().unwrap().extractor,
            Some(Extractor::Auto)
        );

        request.extractor = Some("vault".into());
        ingest(&vault, &store, &sidecar, &request, &mut no_events).unwrap();
        assert_eq!(
            read_book_file(&vault.book_dir("test"))
                .unwrap()
                .unwrap()
                .extractor,
            None
        );
        assert_eq!(store.chunk_count(id).unwrap(), 1);
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn detects_german_and_english_text() {
        assert_eq!(
            detect_language("Die Pflanzen wandeln Licht in Energie um und wachsen."),
            "de"
        );
        assert_eq!(
            detect_language("The plants convert light into energy and grow."),
            "en"
        );
        assert!(detect_language("12345").is_empty());
    }

    #[test]
    fn ocr_language_follows_material_language() {
        assert_eq!(default_ocr_language("de"), "deu");
        assert_eq!(default_ocr_language("en"), "eng");
        assert_eq!(default_ocr_language("auto"), "deu+eng");
        assert_eq!(default_ocr_language("fr"), "deu+eng");
    }

    #[test]
    fn tags_clean_ocr_underscores_and_spaces() {
        let mut tags = Vec::new();
        push_tag(&mut tags, "Unit 2 _ Vocabulary".to_string());
        assert_eq!(tags, ["unit 2 vocabulary"]);
    }

    #[test]
    fn auto_tags_use_area_type_and_chapters() {
        let chunks = vec![
            chunk("Kapitel 2: Photosynthese", "text"),
            chunk("Kapitel 3: Zellen", "text"),
            chunk("Kapitel 2: Photosynthese", "text"),
        ];
        let tags = auto_tags("Biology", &[6], "worksheet", &chunks);
        assert!(tags.contains(&"biology".to_string()));
        assert!(tags.contains(&"grade 6".to_string()));
        assert!(tags.contains(&"worksheet".to_string()));
        assert!(tags.contains(&"kapitel 2: photosynthese".to_string()));
        assert_eq!(
            tags.iter()
                .filter(|tag| tag.as_str() == "kapitel 2: photosynthese")
                .count(),
            1
        );
    }

    #[test]
    fn auto_tags_skip_noise_and_one_off_headings() {
        let chunks = vec![
            chunk("drrl sar jocus dr - j dnr 'i", "text"),
            chunk("Die Potsdamer Konferenz", "text"),
            chunk("Die Potsdamer Konferenz", "text"),
        ];
        let tags = auto_tags("History", &[9, 10], "book", &chunks);
        assert!(!tags.iter().any(|tag| tag.contains("drrl")));
        assert!(tags.contains(&"die potsdamer konferenz".to_string()));
        assert!(tags.contains(&"grade 9".to_string()));
        assert!(tags.contains(&"grade 10".to_string()));
    }

    #[test]
    fn push_tag_rejects_quotes_and_one_letter_soup() {
        let mut tags = Vec::new();
        push_tag(&mut tags, "drrl sar jocus dr - j dnr 'i".to_string());
        assert!(tags.is_empty());
        push_tag(&mut tags, "Unit 2 _ Vocabulary".to_string());
        assert_eq!(tags, ["unit 2 vocabulary"]);
    }
}
