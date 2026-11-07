use std::path::{Path, PathBuf};

use folio_core::{
    Book, BookStatus, CoreError, Result, Stage, StageStatus, Store, Vault, sha256_file,
};

use crate::event::ExtractEvent;
use crate::runner::{ExtractOptions, Sidecar};

#[derive(Debug, Clone)]
pub struct IngestRequest {
    pub pdf: PathBuf,
    pub title: Option<String>,
    pub subject: String,
    pub grade: Option<u8>,
    pub language: String,
    pub dpi: u32,
}

impl IngestRequest {
    pub fn new(pdf: impl Into<PathBuf>) -> Self {
        Self {
            pdf: pdf.into(),
            title: None,
            subject: String::new(),
            grade: None,
            language: "de".to_string(),
            dpi: 140,
        }
    }
}

#[derive(Debug, Clone)]
pub enum PipelineEvent {
    StageStarted {
        book_id: i64,
        stage: Stage,
    },
    Extract {
        book_id: i64,
        event: ExtractEvent,
    },
    Finished {
        book_id: i64,
        pages: u32,
        chars: u64,
        needs_ocr: u32,
        tool: Option<String>,
    },
    Failed {
        book_id: i64,
        message: String,
    },
}

/// Copy a PDF into the vault and extract it. Idempotent by content hash.
pub fn ingest(
    vault: &Vault,
    store: &Store,
    sidecar: &Sidecar,
    request: &IngestRequest,
    emit: &mut dyn FnMut(PipelineEvent),
) -> Result<i64> {
    if !request.pdf.is_file() {
        return Err(CoreError::msg(format!(
            "PDF not found: {}",
            request.pdf.display()
        )));
    }

    let sha = sha256_file(&request.pdf)?;
    if let Some(existing) = store.find_by_sha(&sha)? {
        return Ok(existing.id);
    }

    let title = request
        .title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| prettify_stem(&request.pdf));

    let slug = vault.unique_slug(&title);
    let book_dir = vault.book_dir(&slug);
    std::fs::create_dir_all(&book_dir)?;

    let source = book_dir.join("source.pdf");
    if request.pdf.canonicalize().ok() != source.canonicalize().ok() {
        std::fs::copy(&request.pdf, &source)?;
    }

    let book = Book::new(
        &slug,
        &title,
        None,
        &request.subject,
        request.grade,
        &request.language,
        &sha,
    );
    let book_id = store.upsert_book(&book)?;

    let job_id = store.begin_job(book_id, "extract")?;
    store.set_book_status(book_id, BookStatus::Working)?;
    store.begin_stage(book_id, Stage::Extract)?;
    emit(PipelineEvent::StageStarted {
        book_id,
        stage: Stage::Extract,
    });

    let options = ExtractOptions {
        dpi: request.dpi,
        render_pages: true,
    };

    let mut process = match sidecar.spawn_extract(&source, &book_dir, &options) {
        Ok(process) => process,
        Err(error) => {
            return fail(store, book_id, job_id, emit, error.to_string());
        }
    };

    let mut tool: Option<String> = None;

    while let Some(event) = process.next_event() {
        emit(PipelineEvent::Extract {
            book_id,
            event: event.clone(),
        });

        match &event {
            ExtractEvent::Start { tool: reported, .. } => {
                tool = reported.clone();
            }
            ExtractEvent::Progress { page, total } => {
                let progress = if *total > 0 {
                    *page as f32 / *total as f32
                } else {
                    0.0
                };
                store.set_job_progress(job_id, progress, None)?;
            }
            ExtractEvent::Done {
                pages,
                chars,
                needs_ocr,
                tool: reported,
                ..
            } => {
                let tool = reported.clone().or(tool.clone());
                store.set_book_extracted(book_id, *pages, *chars)?;
                let message =
                    format!("{pages} pages · {chars} chars · {needs_ocr} page(s) need OCR");
                store.finish_stage(
                    book_id,
                    Stage::Extract,
                    StageStatus::Done,
                    Some(&message),
                    tool.as_deref(),
                )?;
                store.end_job(job_id, "done", Some(&message))?;
                emit(PipelineEvent::Finished {
                    book_id,
                    pages: *pages,
                    chars: *chars,
                    needs_ocr: *needs_ocr,
                    tool,
                });
                return Ok(book_id);
            }
            ExtractEvent::Error { message } => {
                let _ = process.wait();
                return fail(store, book_id, job_id, emit, message.clone());
            }
            ExtractEvent::Warn { .. } => {}
        }
    }

    let status = process.wait();
    let stderr = process.stderr_tail();
    let reason = match status {
        Ok(status) if status.success() => "sidecar exited without reporting completion".to_string(),
        Ok(status) => format!("sidecar exited with {status}: {}", stderr.trim()),
        Err(error) => format!("could not wait for sidecar: {error}; {}", stderr.trim()),
    };

    fail(store, book_id, job_id, emit, reason)
}

fn fail(
    store: &Store,
    book_id: i64,
    job_id: i64,
    emit: &mut dyn FnMut(PipelineEvent),
    message: String,
) -> Result<i64> {
    let _ = store.set_book_status(book_id, BookStatus::Failed);
    let _ = store.finish_stage(
        book_id,
        Stage::Extract,
        StageStatus::Failed,
        Some(&message),
        None,
    );
    let _ = store.end_job(job_id, "failed", Some(&message));
    emit(PipelineEvent::Failed {
        book_id,
        message: message.clone(),
    });
    Err(CoreError::msg(message))
}

fn prettify_stem(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled");

    let spaced = stem.replace(['_', '-'], " ");
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}
