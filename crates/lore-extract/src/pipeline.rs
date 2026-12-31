use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lore_core::chunk::{Chunk, write_chunks};
use lore_core::{
    ApplyReport, Book, BookStatus, CoreError, Extractor, Result, Stage, StageStatus, Store, Vault,
    VaultConfig, read_book_file, read_figures, scope_figures, sha256_file, write_book_file,
    write_book_file_preserving, write_figures, write_stage_manifest,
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
    /// Set by the desktop app to stop the sidecar and abort the job.
    pub cancel: Option<Arc<AtomicBool>>,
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
            material_type: String::new(),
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
            cancel: None,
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
    /// The source hash already belongs to a finished book. Emitted before the
    /// pipeline returns that book's id so callers can explain the no-op.
    AlreadyPresent {
        book_id: i64,
        title: String,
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
    if cancelled(&request.cancel) {
        return Err(CoreError::msg("Canceled by user"));
    }
    // Announce an active writer to cooperating processes. Desktop startup
    // recovery takes the exclusive lock and skips while this is held, so a
    // running CLI ingest is never marked interrupted.
    let _writer = vault.lock_writer_shared()?;
    let source_file = lore_core::source_filename(&request.source)?;
    let sha = sha256_file(&request.source)?;
    if cancelled(&request.cancel) {
        return Err(CoreError::msg("Canceled by user"));
    }
    let existing = store.find_by_sha(&sha)?;
    // One active ingest per book folder. Different books can still ingest in
    // parallel; a second attempt at the same book fails clearly.
    let _existing_book_guard = match &existing {
        Some(book) => match vault.try_lock_book(&book.slug)? {
            Some(guard) => Some(guard),
            None => {
                return Err(CoreError::msg(format!(
                    "another Lore job is already processing '{}'",
                    book.slug
                )));
            }
        },
        None => None,
    };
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
                    write_book_file_preserving(&vault.book_dir(&book.slug), &updated)?;
                }
            }
            emit(PipelineEvent::AlreadyPresent {
                book_id: book.id,
                title: book.title.clone(),
            });
            return Ok(book.id);
        }
    }

    let title = request
        .title
        .clone()
        .filter(|title| !title.trim().is_empty())
        .or_else(|| existing.as_ref().map(|book| book.title.clone()))
        .unwrap_or_else(|| prettify_stem(&request.source));

    let (slug, book_dir) = match existing.as_ref() {
        Some(book) => (book.slug.clone(), vault.book_dir(&book.slug)),
        None => vault.reserve_book_dir(&title)?,
    };
    let _new_book_guard = if existing.is_none() {
        match vault.try_lock_book(&slug)? {
            Some(guard) => Some(guard),
            None => {
                let _ = std::fs::remove_dir_all(&book_dir);
                return Err(CoreError::msg(format!(
                    "another Lore job is already processing '{slug}'"
                )));
            }
        }
    } else {
        None
    };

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
        if requested.is_empty() {
            existing
                .as_ref()
                .map(|book| book.material_type.clone())
                .filter(|value| !value.trim().is_empty())
                .or_else(|| lore_core::infer_material_type(&title))
                .unwrap_or_else(|| "book".to_string())
        } else if requested == "book" && existing.is_some() {
            existing
                .as_ref()
                .map(|book| book.material_type.clone())
                .unwrap_or(requested)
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

    let source = book_dir.join(&source_file);
    copy_source_verified(&request.source, &source, &sha)?;
    if cancelled(&request.cancel) {
        return Err(CoreError::msg("Canceled by user"));
    }

    let previous_status = existing.as_ref().map(|book| book.status);
    let mut book = match &existing {
        Some(previous) => {
            // Forced re-extraction reuses the existing metadata (author, added
            // date, counts) until the new extraction is validated and committed.
            let mut book = previous.clone();
            book.title = title.clone();
            book.subject = subject.clone();
            book.grade = grade;
            book.grades = grades.clone();
            book.language = language.clone();
            book.material_type = material_type.clone();
            book.tags = tags.clone();
            book.source_sha256 = sha.clone();
            book.source_file = source_file.clone();
            book.extractor = book_extractor;
            book
        }
        None => {
            let mut book = Book::new(&slug, &title, None, &subject, grade, &language, &sha)
                .with_material_type(material_type.clone())
                .with_tags(tags.clone())
                .with_grades(grades.clone());
            book.extractor = book_extractor;
            book.source_file = source_file.clone();
            book
        }
    };
    let book_id = match &existing {
        Some(previous) => previous.id,
        None => {
            let id = store.upsert_book(&book)?;
            book.id = id;
            let stored_book = store.get_book(id)?.unwrap_or_else(|| book.clone());
            write_book_file(&book_dir, &stored_book, env!("CARGO_PKG_VERSION"))?;
            id
        }
    };

    let job_id = store.begin_job(book_id, "ingest")?;
    store.set_book_status(book_id, BookStatus::Working)?;

    // The sidecar rewrites figures.json from the PDF. Keep the whole previous
    // record (caption, draft, revisions and review state) so re-extracting a
    // book does not throw away work that cost GPU time. An unreadable previous
    // record stops the job instead of silently treating review history as empty.
    let previous_figures = match read_figures(&book_dir.join("figures.json")) {
        Ok(figures) => figures,
        Err(error) => {
            return fail(
                store,
                book_id,
                job_id,
                emit,
                previous_status,
                Stage::Extract,
                &book_dir,
                format!(
                    "previous figures.json is unreadable; refusing to overwrite its review history: {error}"
                ),
            );
        }
    };

    // ------------------------------------------------------------- extract
    if let Err(error) = store.begin_stage(book_id, Stage::Extract) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            error.to_string(),
        );
    }
    emit(PipelineEvent::StageStarted {
        book_id,
        stage: Stage::Extract,
    });

    let checkpoint_path = vault
        .cache_dir()
        .join("checkpoints")
        .join(format!("{sha}.json"));
    let options = ExtractOptions {
        title: Some(title.clone()),
        material_type: material_type.clone(),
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
        ocr_language: effective_ocr_language(request.ocr_language.as_deref()),
        checkpoint: Some(checkpoint_path),
    };

    // Extraction writes into a private staging folder; the live book folder
    // only changes after the sidecar reported completion. A failed, cancelled
    // or interrupted re-extraction therefore keeps the previous generation.
    let staging_parent = vault.cache_dir().join("extract-staging");
    let staging_dir = staging_parent.join(format!("{slug}-{job_id}"));
    let backup_dir = staging_parent.join(format!("{slug}-{job_id}.old"));
    let _ = std::fs::remove_dir_all(&staging_dir);
    if let Err(error) = std::fs::create_dir_all(&staging_dir) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            format!("could not create extraction staging folder: {error}"),
        );
    }
    struct StagingGuard {
        path: PathBuf,
        active: bool,
    }
    impl Drop for StagingGuard {
        fn drop(&mut self) {
            if self.active {
                let _ = std::fs::remove_dir_all(&self.path);
                if let Some(parent) = self.path.parent() {
                    let _ = std::fs::remove_dir(parent);
                }
            }
        }
    }
    let _staging_guard = StagingGuard {
        path: staging_dir.clone(),
        active: true,
    };

    let mut process = match sidecar.spawn_extract(&source, &staging_dir, &options) {
        Ok(process) => process,
        Err(error) => {
            return fail(
                store,
                book_id,
                job_id,
                emit,
                previous_status,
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
    let mut extract_message: Option<String> = None;
    let cancel = request.cancel.clone();

    if cancelled(&cancel) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            "Canceled by user".to_string(),
        );
    }

    while let Some(event) = process.next_event_with_cancel(cancel.as_deref()) {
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
                if let Err(error) = store.set_job_progress(job_id, progress * 0.78, None) {
                    return fail(
                        store,
                        book_id,
                        job_id,
                        emit,
                        previous_status,
                        Stage::Extract,
                        &book_dir,
                        error.to_string(),
                    );
                }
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
                // Commit extraction stats and stage completion only after the
                // process exits cleanly and the staged outputs validate.
                extract_message = Some(format!(
                    "{pages} {} · {chars} chars · {needs_ocr} position(s) have little text",
                    format.position_plural()
                ));
                break;
            }
            ExtractEvent::Error { message } => {
                let _ = process.wait();
                return fail(
                    store,
                    book_id,
                    job_id,
                    emit,
                    previous_status,
                    Stage::Extract,
                    &book_dir,
                    message.clone(),
                );
            }
            ExtractEvent::Warn { .. } => {}
        }
    }

    if process.canceled() {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            "Canceled by user".to_string(),
        );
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
        let reason = if stderr.contains("RapidOCR returned")
            || stderr.contains("text detection result is empty")
        {
            format!(
                "{reason}\nDocling/RapidOCR returned no pages. In Settings → Extraction, set \
                 Docling OCR to “RapidOCR (CUDA Torch)” or “Tesseract”, then retry. \
                 You can also choose PyMuPDF + Tesseract as the extractor."
            )
        } else {
            reason
        };
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            reason,
        );
    }

    let exit_status = match process.wait() {
        Ok(status) => status,
        Err(error) => {
            return fail(
                store,
                book_id,
                job_id,
                emit,
                previous_status,
                Stage::Extract,
                &book_dir,
                format!("could not wait for sidecar: {error}"),
            );
        }
    };
    if cancelled(&cancel) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            "Canceled by user".to_string(),
        );
    }
    if !exit_status.success() {
        let stderr = process.stderr_tail();
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            format!("sidecar exited with {exit_status}: {}", stderr.trim()),
        );
    }

    // Require valid expected outputs in the private staging tree before any
    // live folder or index row is touched. A Done event followed by a nonzero
    // exit or malformed output leaves the previous generation untouched.
    let staged_meta = std::fs::read_to_string(staging_dir.join("meta.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    if staged_meta
        .as_ref()
        .and_then(|meta| meta.get("pages"))
        .and_then(serde_json::Value::as_u64)
        != Some(u64::from(pages))
    {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            "sidecar output is incomplete or invalid: meta.json".to_string(),
        );
    }
    if !staging_dir.join("book.md").is_file() {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            "sidecar output is incomplete: book.md".to_string(),
        );
    }
    if let Err(error) = lore_core::read_blocks(&staging_dir.join("blocks.jsonl")) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            format!("sidecar output is invalid: blocks.jsonl: {error}"),
        );
    }
    let manifest = staging_dir.join("figures.json");
    let mut figures = match std::fs::metadata(&manifest)
        .map_err(CoreError::from)
        .and_then(|_| read_figures(&manifest))
    {
        Ok(figures) => figures,
        Err(error) => {
            return fail(
                store,
                book_id,
                job_id,
                emit,
                previous_status,
                Stage::Extract,
                &book_dir,
                format!("sidecar output is invalid: figures.json: {error}"),
            );
        }
    };
    restore_figures(
        &slug,
        &previous_figures,
        &mut figures,
        Some((&book_dir, &staging_dir)),
    );
    if let Err(error) = lore_core::media::collect_figure_labels(&staging_dir, &mut figures) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            format!("could not collect figure labels: {error}"),
        );
    }
    if cancelled(&cancel) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            "Canceled by user".to_string(),
        );
    }
    if let Err(error) = write_figures(&staging_dir.join("figures.json"), &figures) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Extract,
            &book_dir,
            format!("could not prepare figure manifest: {error}"),
        );
    }

    // Chunking needs the live user overlays (corrections, rescues, manual
    // structure) while all generated outputs stay in staging until commit.
    for name in ["rescue.json", "corrections.jsonl", "structure.json"] {
        let source_path = book_dir.join(name);
        if source_path.is_file()
            && let Err(error) = std::fs::copy(&source_path, staging_dir.join(name))
        {
            return fail(
                store,
                book_id,
                job_id,
                emit,
                previous_status,
                Stage::Extract,
                &book_dir,
                format!("could not prepare {name} for chunking: {error}"),
            );
        }
    }
    // Import optional FolioScan sidecar flags (`<pdf>.lore-sidecar.json`),
    // falling back to `<stem>_raw.lore-sidecar.json` for searchable PDFs when it
    // is a validated FolioScan sidecar.
    let scanner_sidecar = request.source.with_extension("lore-sidecar.json");
    let raw_fallback = request
        .source
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        .then(|| {
            let stem = request.source.file_stem()?.to_string_lossy();
            (!stem.ends_with("_raw")).then(|| {
                request
                    .source
                    .with_file_name(format!("{stem}_raw.lore-sidecar.json"))
            })
        })
        .flatten();
    let sidecar_source = if scanner_sidecar.is_file() {
        Some(scanner_sidecar)
    } else {
        raw_fallback.filter(|candidate| {
            candidate.is_file()
                && std::fs::read_to_string(candidate)
                    .ok()
                    .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                    .is_some_and(|json| {
                        matches!(
                            json.get("producer").and_then(|v| v.as_str()),
                            Some("folioscan" | "textbook-scanner")
                        ) && json
                            .get("schema_version")
                            .and_then(|v| v.as_u64())
                            .is_some()
                            && json.get("pages").and_then(|v| v.as_array()).is_some()
                    })
        })
    };
    if let Some(sidecar_path) = sidecar_source {
        let _ = std::fs::copy(&sidecar_path, staging_dir.join("scanner-sidecar.json"));
    }
    // Seed canonical section roles from PDF bookmarks when no manual
    // `structure.json` exists yet (never overwrites teacher edits).
    let _ = lore_core::write_structure_from_outline_if_absent(&staging_dir);
    let (chunks, correction_report) =
        match chunks_from_disk(&staging_dir, &slug, &title, &material_type) {
            Ok(result) => result,
            Err(error) => {
                return fail(
                    store,
                    book_id,
                    job_id,
                    emit,
                    previous_status,
                    Stage::Chunk,
                    &book_dir,
                    error.to_string(),
                );
            }
        };
    let chunk_roles =
        lore_core::structure::chunk_roles(&staging_dir, &chunks, &title, &material_type);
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
    if let Err(error) = write_chunks(&staging_dir.join("chunks.jsonl"), &chunks) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Chunk,
            &book_dir,
            format!("could not write generated chunks: {error}"),
        );
    }
    if let Err(error) = lore_core::read_chunks(&staging_dir.join("chunks.jsonl")) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Chunk,
            &book_dir,
            format!("generated chunks failed validation: {error}"),
        );
    }
    if cancelled(&cancel) {
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Chunk,
            &book_dir,
            "Canceled by user".to_string(),
        );
    }

    let _ = store.set_job_progress(job_id, 0.82, Some("figures"));
    let extract_message = extract_message.unwrap_or_else(|| {
        format!(
            "{pages} {} · {chars} chars · {needs_ocr} position(s) have little text",
            format.position_plural()
        )
    });
    // Language detection uses the staged text; it is applied with the rest of
    // the metadata at commit.
    if auto_language && let Ok(sample) = std::fs::read_to_string(staging_dir.join("book.md")) {
        let detected = detect_language(&sample);
        if !detected.is_empty() {
            book.language = detected;
        }
    }

    let mut committed_counts: Option<(usize, usize)> = None;
    let commit_result: Result<()> = (|| {
        book.id = book_id;
        book.page_count = pages;
        book.char_count = chars;
        store.upsert_book(&book)?;
        store.set_book_extracted(book_id, pages, chars)?;
        store.finish_stage(
            book_id,
            Stage::Extract,
            StageStatus::Done,
            Some(&extract_message),
            tool.as_deref(),
        )?;
        emit(PipelineEvent::StageFinished {
            book_id,
            stage: Stage::Extract,
            message: extract_message.clone(),
        });

        // ---------------------------------------------------------- figures
        store.begin_stage(book_id, Stage::Figures)?;
        emit(PipelineEvent::StageStarted {
            book_id,
            stage: Stage::Figures,
        });
        let figure_count = store.replace_figures(book_id, &figures)?;
        let figure_message = if figure_count == 0 {
            "no raster figures found".to_string()
        } else {
            plural(figure_count, "figure")
        };
        store.finish_stage(
            book_id,
            Stage::Figures,
            StageStatus::Done,
            Some(&figure_message),
            None,
        )?;
        emit(PipelineEvent::StageFinished {
            book_id,
            stage: Stage::Figures,
            message: figure_message,
        });

        // --------------------------------------------------------- caption
        store.finish_stage(
            book_id,
            Stage::Caption,
            StageStatus::Skipped,
            Some("run `lore caption` to describe figures"),
            None,
        )?;

        // ----------------------------------------------------------- chunk
        let _ = store.set_job_progress(job_id, 0.9, Some("chunking"));
        store.begin_stage(book_id, Stage::Chunk)?;
        emit(PipelineEvent::StageStarted {
            book_id,
            stage: Stage::Chunk,
        });
        let chunk_count = store.replace_chunks_with_roles(book_id, &chunks, Some(&chunk_roles))?;
        let chunk_message = plural(chunk_count, "chunk");
        store.finish_stage(
            book_id,
            Stage::Chunk,
            StageStatus::Done,
            Some(&chunk_message),
            None,
        )?;
        emit(PipelineEvent::StageFinished {
            book_id,
            stage: Stage::Chunk,
            message: chunk_message,
        });

        // Auto tags: seed metadata tags only when the material has no tags yet.
        // Re-extraction must preserve manual and curriculum-approved tags.
        if request.tags.is_empty() {
            let current_tags = store
                .get_book(book_id)?
                .map(|book| book.tags)
                .unwrap_or_default();
            if current_tags.is_empty() {
                let auto = auto_tags(&subject, &grades, &material_type, &chunks);
                if !auto.is_empty() {
                    store.set_book_tags(book_id, &auto)?;
                }
            }
        }

        store.finish_stage(
            book_id,
            Stage::Embed,
            StageStatus::Skipped,
            Some("keyword index only — install an embedding model for automatic vectors"),
            None,
        )?;
        store.set_book_status(
            book_id,
            if chunk_count > 0 {
                BookStatus::Ready
            } else {
                BookStatus::Extracted
            },
        )?;
        let current_book = store
            .get_book(book_id)?
            .ok_or_else(|| CoreError::msg("book disappeared during extraction"))?;
        write_book_file(&staging_dir, &current_book, env!("CARGO_PKG_VERSION"))?;
        // No fallible metadata writes after the swap. Include book.json in
        // the same rollback list as the files its counts describe.
        promote_extraction_outputs(&staging_dir, &book_dir, &backup_dir)?;
        committed_counts = Some((figure_count, chunk_count));
        Ok(())
    })();

    if let Err(error) = commit_result {
        let mut message = format!("could not commit extraction output: {error}");
        if backup_dir.exists() {
            message.push_str(&format!(
                "; incomplete rollback, recovery files retained at {}",
                backup_dir.display()
            ));
        } else if let Err(rebuild) = lore_core::rescan_cache_only(vault, store) {
            message.push_str(&format!("; cache rebuild failed: {rebuild}"));
        }
        return fail(
            store,
            book_id,
            job_id,
            emit,
            previous_status,
            Stage::Figures,
            &book_dir,
            message,
        );
    }

    let (figure_count, chunk_count) = committed_counts.unwrap_or((0, 0));
    let _ = std::fs::remove_dir_all(&backup_dir);
    let _ = std::fs::remove_dir_all(&staging_dir);
    if let Some(parent) = staging_dir.parent() {
        let _ = std::fs::remove_dir(parent);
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
            previous_status,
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

/// Result of rebuilding chunks for one already-extracted book.
#[derive(Debug, Clone)]
pub struct RechunkOutcome {
    pub chunks: usize,
    /// Report from applying corrections to the effective blocks (after
    /// low-confidence filtering and vision rescues), not the raw block file.
    pub report: ApplyReport,
}

/// Rebuild chunks and figures for an already-extracted book (e.g. after a chunker change).
pub fn rechunk(vault: &Vault, store: &Store, book_id: i64) -> Result<usize> {
    Ok(rechunk_with_report(vault, store, book_id)?.chunks)
}

/// Like [`rechunk`], but reports how corrections applied to the actual
/// effective text used for chunks.
pub fn rechunk_with_report(vault: &Vault, store: &Store, book_id: i64) -> Result<RechunkOutcome> {
    edit_and_rechunk(vault, store, book_id, |_| Ok(()))
}

/// Commit an overlay edit and rebuild while holding the same book lock.
pub fn edit_and_rechunk(
    vault: &Vault,
    store: &Store,
    book_id: i64,
    edit: impl FnOnce(&Path) -> Result<()>,
) -> Result<RechunkOutcome> {
    let Some(book) = store.get_book(book_id)? else {
        return Err(CoreError::msg("book not found"));
    };
    let book_dir = vault.book_dir(&book.slug);
    let _guard = vault.lock_material_write(&book.slug)?;
    if !book_dir.join("blocks.jsonl").is_file() && !book_dir.join("chunks.jsonl").is_file() {
        return Err(CoreError::msg(format!(
            "no extraction output for {} (blocks.jsonl or chunks.jsonl is required)",
            book.slug
        )));
    }

    edit(&book_dir)?;
    let mut figures = read_figures(&book_dir.join("figures.json"))?;
    lore_core::media::collect_figure_labels(&book_dir, &mut figures)?;
    scope_figures(&book.slug, &mut figures);
    store.replace_figures(book_id, &figures)?;
    write_figures(&book_dir.join("figures.json"), &figures)?;

    let (chunks, report) =
        chunks_from_disk(&book_dir, &book.slug, &book.title, &book.material_type)?;
    let roles =
        lore_core::structure::chunk_roles(&book_dir, &chunks, &book.title, &book.material_type);
    write_chunks(&book_dir.join("chunks.jsonl"), &chunks)?;
    store.replace_chunks_with_roles(book_id, &chunks, Some(&roles))?;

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
        write_book_file_preserving(&book_dir, &book)?;
    }
    if let Ok(health) = lore_core::check_book(vault, store, &book.slug) {
        let _ = lore_core::write_health(vault, &health);
    }

    Ok(RechunkOutcome {
        chunks: chunks.len(),
        report,
    })
}

/// Delegate to the shared loader so pipeline rechunking and `lore rescan`
/// agree on `blocks.jsonl` vs bundle `chunks.jsonl` fallback.
fn chunks_from_disk(
    book_dir: &Path,
    slug: &str,
    title: &str,
    material_type: &str,
) -> Result<(Vec<Chunk>, ApplyReport)> {
    lore_core::rescan::chunks_from_files_with_context(book_dir, slug, title, material_type)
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

/// Scope fresh figure ids to the book and restore earlier review metadata.
/// `previous` is the record from the previous usable generation; `figures` is
/// the freshly extracted record. Persist `figures` to `figures.json` whenever
/// the caller observes any change (including scoping alone). Returns how many
/// entries received carried-over metadata.
pub fn restore_figure_metadata(
    slug: &str,
    previous: &[lore_core::FigureRow],
    figures: &mut [lore_core::FigureRow],
) -> usize {
    restore_figures(slug, previous, figures, None)
}

fn restore_figures(
    slug: &str,
    previous: &[lore_core::FigureRow],
    figures: &mut [lore_core::FigureRow],
    roots: Option<(&Path, &Path)>,
) -> usize {
    scope_figures(slug, figures);
    let legacy_prefix = format!("{slug}/");
    let key = |row: &lore_core::FigureRow| {
        let id = row
            .figure_id
            .strip_prefix(&legacy_prefix)
            .unwrap_or(&row.figure_id);
        lore_core::rescan::scoped_figure_id(slug, id)
    };
    let by_id: std::collections::HashMap<_, _> =
        previous.iter().map(|row| (key(row), row)).collect();
    let mut restored = 0usize;
    for figure in figures {
        let Some(&previous) = by_id.get(&key(figure)) else {
            continue;
        };
        match same_figure(previous, figure, roots) {
            FigureIdentity::Certain => {
                let caption_matches =
                    figure.caption.is_some() && figure.caption == previous.caption;
                let keep_previous_caption = previous.caption.is_some()
                    && (figure.caption.is_none() || previous.reviewed || caption_matches);
                if keep_previous_caption {
                    if !caption_matches {
                        restored += 1;
                    }
                    figure.caption = previous.caption.clone();
                    figure.ai_generated = previous.ai_generated;
                }
                if figure.ai_draft.is_none() {
                    figure.ai_draft = previous.ai_draft.clone();
                }
                if figure.revisions.is_empty() {
                    figure.revisions = previous.revisions.clone();
                }
                // Only transfer review state when the caption text stayed intact;
                // a newly detected source caption must not inherit `reviewed`.
                if figure.caption.is_some() && figure.caption == previous.caption {
                    figure.reviewed |= previous.reviewed;
                }
                merge_source_provenance(&mut figure.provenance, &previous.provenance);
            }
            FigureIdentity::Uncertain => {
                // Same page-local ordinal but geometry differs or is unknown
                // (for example another extractor or reordered crops). Keep the
                // earlier caption/draft/revisions as an unapproved candidate
                // so review decides, never as approved searchable text.
                figure.revisions = previous.revisions.clone();
                if let Some(text) = &previous.caption
                    && !previous.ai_generated
                {
                    // Keep the original authorship even when the candidate
                    // must be withheld from the trusted caption index.
                    figure
                        .revisions
                        .push(lore_core::Revision::now(text.clone(), false));
                }
                if figure.caption.is_none() && previous.caption.is_some() {
                    figure.caption = previous.caption.clone();
                    figure.ai_draft = previous
                        .ai_draft
                        .clone()
                        .or_else(|| previous.caption.clone());
                    figure.ai_generated = true;
                    figure.reviewed = false;
                    restored += 1;
                } else {
                    figure.ai_draft = previous
                        .ai_draft
                        .clone()
                        .or_else(|| previous.caption.clone());
                }
            }
            FigureIdentity::None => {}
        }
    }
    restored
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FigureIdentity {
    None,
    Certain,
    Uncertain,
}

/// How confidently a figure from the new extraction corresponds to an earlier
/// record. Equal dimensions alone do not distinguish adjacent charts.
fn same_figure(
    previous: &lore_core::FigureRow,
    current: &lore_core::FigureRow,
    roots: Option<(&Path, &Path)>,
) -> FigureIdentity {
    if previous.page != current.page {
        return FigureIdentity::None;
    }
    let old = &previous.provenance;
    let new = &current.provenance;
    let bbox = old.bbox.as_ref().zip(new.bbox.as_ref());
    let refs = old.source_ref.as_ref().zip(new.source_ref.as_ref());
    if previous.width == 0
        || previous.height == 0
        || previous.width != current.width
        || previous.height != current.height
        || bbox.is_some_and(|(a, b)| a != b || a.len() != 4)
        || refs.is_some_and(|(a, b)| a != b || old.source_scope != new.source_scope)
        || old.xref.zip(new.xref).is_some_and(|(a, b)| a != b)
    {
        return FigureIdentity::Uncertain;
    }
    // Legacy manifests can lack crop coordinates. Compare the generated
    // file in the two generations; never trust the ordinal by itself.
    if bbox.is_some()
        || refs.is_some_and(|(a, _)| !a.is_empty())
        || roots.is_some_and(|(before, after)| {
            let Some(name) = Path::new(&current.path).file_name() else {
                return false;
            };
            let relative = Path::new("figures").join(name);
            previous.path == current.path
                && Path::new(&current.path) == relative
                && sha256_file(&before.join(&relative)).is_ok_and(|hash| {
                    sha256_file(&after.join(relative)).is_ok_and(|other| hash == other)
                })
        })
    {
        FigureIdentity::Certain
    } else {
        FigureIdentity::Uncertain
    }
}

/// Fill provenance fields that the new extraction record does not carry, while
/// keeping the new record's own geometry and references intact.
fn merge_source_provenance(
    current: &mut lore_core::media::SourceProvenance,
    previous: &lore_core::media::SourceProvenance,
) {
    if current.source_ref.is_none() {
        current.source_ref = previous.source_ref.clone();
    }
    if current.source_scope.is_none() {
        current.source_scope = previous.source_scope.clone();
    }
    if current.source_provenance.is_empty() {
        current.source_provenance = previous.source_provenance.clone();
    }
    if current.caption_refs.is_empty() {
        current.caption_refs = previous.caption_refs.clone();
    }
    if current.bbox.is_none() {
        current.bbox = previous.bbox.clone();
    }
    if current.xref.is_none() {
        current.xref = previous.xref;
    }
}

fn cancelled(cancel: &Option<Arc<AtomicBool>>) -> bool {
    cancel
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
}

/// Generated extraction outputs replaced together during an ingest commit.
const EXTRACTION_OUTPUTS: &[&str] = &[
    "book.md",
    "blocks.jsonl",
    "chunks.jsonl",
    "meta.json",
    "scanner-sidecar.json",
    "figures.json",
    "docling.json",
    "pages",
    "figures",
    "book.json",
];

/// Replace only the generated extraction outputs in `book_dir` from `staging`,
/// keeping the previous generation in `backup` until the caller releases it.
/// Corrections, summaries and source files are never touched here.
fn promote_extraction_outputs(staging: &Path, book_dir: &Path, backup: &Path) -> Result<()> {
    std::fs::create_dir(backup)?;
    let mut moved: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let outcome = (|| -> Result<()> {
        for item in EXTRACTION_OUTPUTS {
            let target = book_dir.join(item);
            let staged = staging.join(item);
            let backup_item = backup.join(item);
            if target.try_exists()? {
                std::fs::rename(&target, &backup_item)?;
                moved.push((target.clone(), Some(backup_item)));
            } else {
                moved.push((target.clone(), None));
            }
            if staged.try_exists()? {
                std::fs::rename(&staged, &target)?;
            }
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        rollback_moves(staging, moved)
            .map_err(|rollback| CoreError::msg(format!("{error}; rollback: {rollback}")))?;
        std::fs::remove_dir(backup)?;
        return Err(error);
    }
    Ok(())
}

fn rollback_moves(staging: &Path, moved: Vec<(PathBuf, Option<PathBuf>)>) -> Result<()> {
    let mut failures = Vec::new();
    for (target, old) in moved.into_iter().rev() {
        let restore = || -> std::io::Result<()> {
            if target.try_exists()? {
                std::fs::rename(&target, staging.join(target.file_name().unwrap()))?;
            }
            if let Some(old) = old {
                std::fs::rename(old, &target)?;
            }
            Ok(())
        };
        if let Err(error) = restore() {
            failures.push(format!("{}: {error}", target.display()));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(CoreError::msg(failures.join("; ")))
    }
}

#[allow(clippy::too_many_arguments)]
fn fail(
    store: &Store,
    book_id: i64,
    job_id: i64,
    emit: &mut dyn FnMut(PipelineEvent),
    previous_status: Option<BookStatus>,
    stage: Stage,
    book_dir: &Path,
    message: String,
) -> Result<i64> {
    // A failed re-extraction keeps the previous usable book status; the job
    // and stage rows still record the failure. Only a book without a previous
    // generation falls back to Failed/Extracted.
    let status = previous_status.unwrap_or(if stage == Stage::Extract {
        BookStatus::Failed
    } else {
        BookStatus::Extracted
    });

    let _ = store.set_book_status(book_id, status);
    let _ = store.finish_stage(book_id, stage, StageStatus::Failed, Some(&message), None);
    let _ = store.end_job(job_id, "failed", Some(&message));
    // Only a book without a previous generation rewrites its master file here.
    // A failed re-extraction must keep the previous metadata byte-for-byte
    // (rewriting would also bump `updated_at`).
    if previous_status.is_none()
        && let Ok(Some(book)) = store.get_book(book_id)
    {
        let _ = write_book_file_preserving(book_dir, &book);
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

/// Tesseract-style language hint for the sidecar. Default to the bilingual
/// pack even for English- or German-labelled books: publisher language metadata
/// (or `detect_language` on an English textbook published in Germany) must not
/// switch OCR to a monolingual pack and mangle umlauts or ß on vocabulary and
/// grammar pages. Only an explicit non-auto override narrows it.
fn effective_ocr_language(requested: Option<&str>) -> String {
    match requested.map(str::trim) {
        Some(value) if !value.is_empty() && !value.eq_ignore_ascii_case("auto") => {
            value.to_string()
        }
        _ => default_ocr_language().to_string(),
    }
}

fn default_ocr_language() -> &'static str {
    "deu+eng"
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

    // Chapter headings are available in the Catalog and search results. They
    // are deliberately not copied into tags: a book has many chapters, and a
    // partial list is more misleading than no chapter tags at all.
    let _ = chunks;
    tags.truncate(4);
    tags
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
                page_signature: None,
            }],
        )
        .unwrap();

        let (chunks, _) = chunks_from_disk(dir.path(), "buch", "Buch", "book").unwrap();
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
        let mut only_already = |event| {
            assert!(
                matches!(event, PipelineEvent::AlreadyPresent { .. }),
                "idempotent ingest must not start extraction"
            );
        };
        assert_eq!(
            ingest(&vault, &store, &sidecar, &request, &mut only_already).unwrap(),
            id
        );
        assert_eq!(
            store.get_book(id).unwrap().unwrap().extractor,
            Some(Extractor::Pymupdf)
        );

        request.extractor = None;
        request.subject = "English".into();
        ingest(&vault, &store, &sidecar, &request, &mut only_already).unwrap();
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
        ingest(&vault, &store, &sidecar, &request, &mut only_already).unwrap();
        assert_eq!(
            store.get_book(id).unwrap().unwrap().extractor,
            Some(Extractor::Auto)
        );

        request.extractor = Some("vault".into());
        ingest(&vault, &store, &sidecar, &request, &mut only_already).unwrap();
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
    fn ocr_language_defaults_to_bilingual_until_explicit_override() {
        assert_eq!(default_ocr_language(), "deu+eng");
        assert_eq!(effective_ocr_language(None), "deu+eng");
        assert_eq!(effective_ocr_language(Some("")), "deu+eng");
        assert_eq!(effective_ocr_language(Some("auto")), "deu+eng");
        assert_eq!(effective_ocr_language(Some("AUTO")), "deu+eng");
        assert_eq!(effective_ocr_language(Some("deu+eng")), "deu+eng");
        assert_eq!(effective_ocr_language(Some("deu")), "deu");
        assert_eq!(effective_ocr_language(Some("eng")), "eng");
    }

    #[test]
    fn tags_clean_ocr_underscores_and_spaces() {
        let mut tags = Vec::new();
        push_tag(&mut tags, "Unit 2 _ Vocabulary".to_string());
        assert_eq!(tags, ["unit 2 vocabulary"]);
    }

    #[test]
    fn auto_tags_are_stable_metadata_only() {
        let chunks = vec![
            chunk("Kapitel 2: Photosynthese", "text"),
            chunk("Kapitel 3: Zellen", "text"),
            chunk("Kapitel 2: Photosynthese", "text"),
            chunk("Liebe Schülerinnen und Schüler!", "text"),
        ];
        let tags = auto_tags("Biology", &[6], "worksheet", &chunks);
        assert_eq!(
            tags,
            vec![
                "biology".to_string(),
                "grade 6".to_string(),
                "worksheet".to_string()
            ]
        );

        let tags = auto_tags("History", &[9, 10], "book", &chunks);
        assert_eq!(
            tags,
            vec![
                "history".to_string(),
                "grade 9".to_string(),
                "grade 10".to_string()
            ]
        );
    }

    #[test]
    fn push_tag_rejects_quotes_and_one_letter_soup() {
        let mut tags = Vec::new();
        push_tag(&mut tags, "drrl sar jocus dr - j dnr 'i".to_string());
        assert!(tags.is_empty());
        push_tag(&mut tags, "Unit 2 _ Vocabulary".to_string());
        assert_eq!(tags, ["unit 2 vocabulary"]);
    }

    fn figure_row(
        id: &str,
        page: u32,
        width: u32,
        height: u32,
        caption: Option<&str>,
    ) -> lore_core::FigureRow {
        lore_core::FigureRow {
            figure_id: id.into(),
            page,
            path: format!("figures/{id}.png"),
            width,
            height,
            caption: caption.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn certain_figure_match_restores_review_metadata_and_provenance() {
        let mut previous = figure_row("demo-p0004-f01", 4, 400, 300, Some("Reviewed map"));
        previous.ai_draft = Some("AI draft map".into());
        previous.revisions = vec![lore_core::Revision {
            text: "AI draft map".into(),
            ai_generated: true,
            at: "then".into(),
        }];
        previous.reviewed = true;
        previous.ai_generated = false;
        previous.provenance.source_ref = Some("#/pictures/0".into());
        previous.provenance.caption_refs = vec!["#/texts/2".into()];
        previous.provenance.bbox = Some(vec![10.0, 20.0, 110.0, 90.0]);
        previous.provenance.xref = Some(7);

        let mut fresh = figure_row("p0004-f01", 4, 400, 300, None);
        fresh.provenance.bbox = previous.provenance.bbox.clone();
        fresh.provenance.xref = previous.provenance.xref;

        let mut figures = vec![fresh];
        let restored = restore_figure_metadata("demo", &[previous], &mut figures);
        assert_eq!(restored, 1);
        let figure = &figures[0];
        assert_eq!(figure.figure_id, "demo-p0004-f01");
        assert_eq!(figure.caption.as_deref(), Some("Reviewed map"));
        assert_eq!(figure.ai_draft.as_deref(), Some("AI draft map"));
        assert_eq!(figure.revisions.len(), 1);
        assert_eq!(figure.revisions[0].text, "AI draft map");
        assert!(figure.reviewed);
        assert!(!figure.ai_generated);
        // Existing provenance is preserved while the new sidecar geometry stays.
        assert_eq!(
            figure.provenance.source_ref.as_deref(),
            Some("#/pictures/0")
        );
        assert_eq!(figure.provenance.caption_refs, vec!["#/texts/2"]);
        assert_eq!(figure.provenance.bbox, Some(vec![10.0, 20.0, 110.0, 90.0]));
        assert_eq!(figure.provenance.xref, Some(7));
    }

    #[test]
    fn equal_size_does_not_override_conflicting_crop_evidence() {
        let mut old = figure_row("demo-p0004-f01", 4, 400, 300, Some("Reviewed right chart"));
        old.reviewed = true;
        old.provenance.bbox = Some(vec![300., 0., 500., 200.]);
        old.provenance.xref = Some(9);
        old.provenance.source_ref = Some("#/pictures/1".into());
        for changed in ["bbox", "xref", "source_ref"] {
            let mut fresh = figure_row("p0004-f01", 4, 400, 300, None);
            fresh.provenance = old.provenance.clone();
            match changed {
                "bbox" => fresh.provenance.bbox = Some(vec![0., 0., 200., 200.]),
                "xref" => fresh.provenance.xref = Some(7),
                _ => fresh.provenance.source_ref = Some("#/pictures/0".into()),
            }
            restore_figure_metadata(
                "demo",
                std::slice::from_ref(&old),
                std::slice::from_mut(&mut fresh),
            );
            assert!(!fresh.reviewed, "{changed}");
            assert!(fresh.ai_generated);
            assert!(!fresh.revisions.last().unwrap().ai_generated);
        }
    }

    #[test]
    fn reordered_or_changed_crops_on_the_same_page_do_not_inherit_approval() {
        let mut old_first = figure_row("demo-p0004-f01", 4, 400, 300, Some("Reviewed map"));
        old_first.reviewed = true;
        old_first.ai_generated = false;
        let mut old_second = figure_row("demo-p0004-f02", 4, 180, 120, Some("Reviewed diagram"));
        old_second.reviewed = true;
        old_second.ai_generated = false;
        old_second.provenance.source_ref = Some("#/pictures/1".into());

        // Re-extraction changes the crop set on the page: the first crop is now
        // a different image with different geometry.
        let mut new_first = figure_row("p0004-f01", 4, 500, 380, None);
        new_first.path = "figures/p0004-f01.png".into();
        let mut figures = vec![new_first, figure_row("p0004-f02", 4, 180, 120, None)];
        figures[1].provenance.source_ref = old_second.provenance.source_ref.clone();
        let restored = restore_figure_metadata("demo", &[old_first, old_second], &mut figures);

        // Same geometry for f02 -> certain match keeps its approval.
        assert!(figures[1].reviewed);
        assert_eq!(figures[1].caption.as_deref(), Some("Reviewed diagram"));
        // Changed geometry for f01 -> uncertain: kept as an unapproved
        // candidate for review, never as a reviewed/searchable caption.
        assert!(!figures[0].reviewed);
        assert!(figures[0].ai_generated);
        assert_eq!(figures[0].caption.as_deref(), Some("Reviewed map"));
        // Both entries received carried-over metadata (one certain, one uncertain).
        assert_eq!(restored, 2);
    }

    #[test]
    fn blocked_rollback_retains_backup_and_restores_other_items() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("old");
        let staging = dir.path().join("staged");
        std::fs::create_dir(&backup).unwrap();
        std::fs::create_dir(&staging).unwrap();
        let mut moved = Vec::new();
        for name in ["book.md", "figures.json"] {
            let target = dir.path().join(name);
            let old = backup.join(name);
            std::fs::write(&old, "original").unwrap();
            std::fs::write(&target, "replacement").unwrap();
            moved.push((target, Some(old)));
        }
        std::fs::create_dir(staging.join("figures.json")).unwrap();
        assert!(rollback_moves(&staging, moved).is_err());
        assert_eq!(
            std::fs::read(backup.join("figures.json")).unwrap(),
            b"original"
        );
        assert_eq!(
            std::fs::read(dir.path().join("book.md")).unwrap(),
            b"original"
        );
    }

    fn write_fake_sidecar(root: &Path) -> Option<Sidecar> {
        let (python, python_args) = Sidecar::test_interpreter()?;
        let module = root.join("fake-sidecar").join("lore_extract");
        std::fs::create_dir_all(&module).unwrap();
        std::fs::write(module.join("__init__.py"), "").unwrap();
        std::fs::write(
            module.join("__main__.py"),
            r##"import json, sys
from pathlib import Path

args = sys.argv[1:]
out = Path(args[args.index("--out") + 1])
out.mkdir(parents=True, exist_ok=True)
mode_file = Path(__file__).resolve().parent.parent / "mode.txt"
mode = mode_file.read_text(encoding="utf-8").strip() if mode_file.exists() else "ok"

print(json.dumps({"event": "start", "pages": 1, "backend": "pymupdf", "tool": "fake"}), flush=True)
print(json.dumps({"event": "progress", "page": 1, "total": 1}), flush=True)

meta = {
    "title": "Fake",
    "author": None,
    "pages": 1,
    "chars": 66,
    "figures": 1,
    "page_labels": [
        {
            "page": 1,
            "printed_page": None,
            "printed_from_pdf": False,
            "chars": 66,
            "needs_ocr": False,
            "ocr": False,
            "ocr_confidence": None,
            "ocr_dpi": None,
            "layout_fragmented": False,
            "width": 200.0,
            "height": 200.0,
            "blocks": 1,
            "location_kind": "page",
            "source_refs": [],
        }
    ],
    "outline": [],
    "source": "source.pdf",
    "source_format": "pdf",
    "extractor": "pymupdf",
}
(out / "meta.json").write_text(json.dumps(meta), encoding="utf-8")
(out / "book.md").write_text(
    "# Fake\n\n<!-- lore:page 1 -->\n\nA clean sentence with enough text for chunking on the first page.\n",
    encoding="utf-8",
)
block = {
    "block_id": "p0001_b001",
    "page": 1,
    "printed_page": None,
    "type": "paragraph",
    "bbox": [10.0, 10.0, 190.0, 40.0],
    "reading_order": 1,
    "text": "A clean sentence with enough text for chunking on the first page.",
    "size": 10.0,
    "bold": False,
    "level": 0,
    "tier": 0,
    "tool": "fake",
    "confidence": 1.0,
    "source_location": {"kind": "page", "position": 1},
    "source_ref": None,
    "source_scope": None,
    "source_provenance": [],
    "table_data": None,
    "table_markdown": None,
}
(out / "blocks.jsonl").write_text(json.dumps(block) + "\n", encoding="utf-8")
figure = {
    "figure_id": "p0001-f01",
    "page": 1,
    "path": "figures/p0001-f01.png",
    "bbox": [10.0, 10.0, 90.0, 70.0],
    "width": 400,
    "height": 300,
    "xref": 5,
    "caption": None,
    "ai_generated": False,
    "reviewed": False,
}
(out / "figures").mkdir(exist_ok=True)
(out / "figures" / "p0001-f01.png").write_bytes(b"new figure bytes")
manifest = json.dumps([figure])
if mode == "bad-meta":
    (out / "meta.json").write_text("not json", encoding="utf-8")
elif mode == "bad-figures":
    manifest = "not json"
elif mode == "bad-blocks":
    (out / "blocks.jsonl").write_text("not json\n", encoding="utf-8")
(out / "figures.json").write_text(manifest, encoding="utf-8")
if mode == "missing-manifest":
    (out / "figures.json").unlink()
print(json.dumps({"event": "done", "pages": 1, "chars": 66, "images": 0, "markdown": "book.md", "needs_ocr": 0, "tool": "fake"}), flush=True)
if mode == "done-then-fail":
    sys.stderr.write("simulated failure after Done\n")
    sys.exit(3)
"##,
        )
        .unwrap();
        Some(Sidecar::for_test(
            root.join("fake-sidecar"),
            python,
            python_args,
        ))
    }

    fn snapshot_dir(dir: &Path) -> Vec<(String, Vec<u8>)> {
        fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(base, &path, out);
                } else if path.is_file() {
                    let rel = path
                        .strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    if rel == "stages.json" {
                        continue;
                    }
                    out.push((rel, std::fs::read(&path).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    #[test]
    fn failed_forced_reextraction_keeps_previous_generation_and_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let Some(sidecar) = write_fake_sidecar(dir.path()) else {
            return;
        };
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let source = dir.path().join("material.pdf");
        std::fs::write(&source, b"fake source bytes for extraction").unwrap();
        let sha = sha256_file(&source).unwrap();

        // Previous usable generation.
        let mut book = Book::new(
            "demo",
            "Demo",
            Some("A. Author".into()),
            "History",
            Some(9),
            "de",
            &sha,
        );
        book.status = BookStatus::Ready;
        book.page_count = 1;
        book.char_count = 80;
        book.extractor = Some(Extractor::Pymupdf);
        let id = store.upsert_book(&book).unwrap();
        book.id = id;
        let book_dir = vault.book_dir("demo");
        std::fs::create_dir_all(&book_dir).unwrap();
        std::fs::write(book_dir.join("source.pdf"), std::fs::read(&source).unwrap()).unwrap();
        write_book_file(&book_dir, &book, "1.1.1").unwrap();
        std::fs::write(
            book_dir.join("book.md"),
            "# Old\n\nOld trusted passage about the Potsdam Conference.\n",
        )
        .unwrap();
        std::fs::write(
            book_dir.join("meta.json"),
            r#"{"title":"Demo","pages":1,"page_labels":[{"page":1,"chars":80,"needs_ocr":false,"ocr":false}]}"#,
        )
        .unwrap();
        std::fs::write(
            book_dir.join("blocks.jsonl"),
            r#"{"page":1,"tier":0,"block_id":"old-b1","text":"Old trusted passage about the Potsdam Conference.","heading":false,"level":0,"size":10.0,"bold":false,"type":"text"}"#,
        )
        .unwrap();
        let old_chunk = Chunk {
            chunk_id: "demo-old".into(),
            chapter: None,
            section: None,
            pages: "1".into(),
            kind: "explanation".into(),
            tokens: 10,
            text: "Old trusted passage about the Potsdam Conference.".into(),
            text_hash: lore_core::chunk::content_hash(
                "Old trusted passage about the Potsdam Conference.",
            ),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: "1.1.1".into(),
            block_ids: vec!["old-b1".into()],
        };
        write_chunks(
            &book_dir.join("chunks.jsonl"),
            std::slice::from_ref(&old_chunk),
        )
        .unwrap();
        store
            .replace_chunks(id, std::slice::from_ref(&old_chunk))
            .unwrap();
        let old_figure = lore_core::FigureRow {
            figure_id: "demo-p0001-f01".into(),
            page: 1,
            path: "figures/p0001-f01.png".into(),
            width: 400,
            height: 300,
            caption: Some("Reviewed map".into()),
            ai_draft: Some("Reviewed map".into()),
            revisions: vec![lore_core::Revision {
                text: "Reviewed map".into(),
                ai_generated: true,
                at: "then".into(),
            }],
            reviewed: true,
            ai_generated: false,
            provenance: lore_core::media::SourceProvenance {
                source_ref: Some("#/pictures/0".into()),
                bbox: Some(vec![10.0, 10.0, 90.0, 70.0]),
                xref: Some(5),
                ..Default::default()
            },
        };
        write_figures(
            &book_dir.join("figures.json"),
            std::slice::from_ref(&old_figure),
        )
        .unwrap();
        store
            .replace_figures(id, std::slice::from_ref(&old_figure))
            .unwrap();
        std::fs::create_dir_all(book_dir.join("figures")).unwrap();
        std::fs::write(book_dir.join("figures/p0001-f01.png"), b"old figure bytes").unwrap();
        // The master file written after a finished ingest carries the counts.
        let refreshed = store.get_book(id).unwrap().unwrap();
        write_book_file(&book_dir, &refreshed, "1.1.1").unwrap();

        let files_before = snapshot_dir(&book_dir);
        let chunks_before: Vec<String> = store
            .chunks(id)
            .unwrap()
            .into_iter()
            .map(|chunk| chunk.chunk_id)
            .collect();
        let figures_before = store.figures(id).unwrap();
        assert_eq!(figures_before.len(), 1);

        for mode in [
            "done-then-fail",
            "bad-meta",
            "bad-figures",
            "bad-blocks",
            "missing-manifest",
        ] {
            std::fs::write(dir.path().join("fake-sidecar/mode.txt"), mode).unwrap();
            let mut request = IngestRequest::new(&source);
            request.force = true;
            let mut events = |_event: PipelineEvent| {};
            let result = ingest(&vault, &store, &sidecar, &request, &mut events);
            assert!(result.is_err(), "{mode} must fail");
            assert_eq!(
                snapshot_dir(&book_dir),
                files_before,
                "{mode}: files changed"
            );
            let stored = store.get_book(id).unwrap().unwrap();
            assert_eq!(stored.status, BookStatus::Ready, "{mode}: status");
            assert_eq!(
                stored.author.as_deref(),
                Some("A. Author"),
                "{mode}: author"
            );
            assert_eq!(stored.title, "Demo", "{mode}: title");
            assert_eq!(stored.page_count, 1);
            assert_eq!(
                store
                    .chunks(id)
                    .unwrap()
                    .into_iter()
                    .map(|chunk| chunk.chunk_id)
                    .collect::<Vec<_>>(),
                chunks_before,
                "{mode}: chunks"
            );
            let figures_now = store.figures(id).unwrap();
            assert_eq!(figures_now.len(), 1);
            assert_eq!(figures_now[0].figure_id, "demo-p0001-f01");
            assert_eq!(figures_now[0].caption.as_deref(), Some("Reviewed map"));
            assert_eq!(figures_now[0].revisions.len(), 1);
            assert!(figures_now[0].reviewed);
            let old_hits = store
                .search("Potsdam", &lore_core::SearchFilters::default(), 5)
                .unwrap();
            assert_eq!(old_hits.len(), 1, "{mode}: old retrieval");
            let new_hits = store
                .search("clean sentence", &lore_core::SearchFilters::default(), 5)
                .unwrap();
            assert!(new_hits.is_empty(), "{mode}: new text leaked into index");
        }

        // Successful forced re-extraction commits the new generation, keeps the
        // author and restores reviewed figure metadata for identical geometry.
        std::fs::write(dir.path().join("fake-sidecar/mode.txt"), "ok").unwrap();
        let mut request = IngestRequest::new(&source);
        request.force = true;
        let mut events = |_event: PipelineEvent| {};
        ingest(&vault, &store, &sidecar, &request, &mut events).unwrap();
        let stored = store.get_book(id).unwrap().unwrap();
        assert_eq!(stored.status, BookStatus::Ready);
        assert_eq!(stored.author.as_deref(), Some("A. Author"));
        let new_chunks = store.chunks(id).unwrap();
        assert_eq!(new_chunks.len(), 1);
        assert!(new_chunks[0].text.contains("A clean sentence"));
        let new_figures = store.figures(id).unwrap();
        assert_eq!(new_figures.len(), 1);
        assert_eq!(new_figures[0].figure_id, "demo-p0001-f01");
        assert_eq!(new_figures[0].caption.as_deref(), Some("Reviewed map"));
        assert_eq!(new_figures[0].ai_draft.as_deref(), Some("Reviewed map"));
        assert_eq!(new_figures[0].revisions.len(), 1);
        assert!(new_figures[0].reviewed);
        assert!(!new_figures[0].ai_generated);
        assert_eq!(
            new_figures[0].provenance.source_ref.as_deref(),
            Some("#/pictures/0")
        );
        assert_eq!(
            new_figures[0].provenance.bbox,
            Some(vec![10.0, 10.0, 90.0, 70.0])
        );
        assert_eq!(new_figures[0].provenance.xref, Some(5));
        assert_eq!(
            std::fs::read(book_dir.join("figures/p0001-f01.png")).unwrap(),
            b"new figure bytes"
        );
        assert_eq!(
            store
                .search("Potsdam", &lore_core::SearchFilters::default(), 5)
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            store
                .search("clean sentence", &lore_core::SearchFilters::default(), 5)
                .unwrap()
                .len(),
            1
        );
    }
}
