use std::path::{Path, PathBuf};

use folio_core::chunk::{
    Chunk, ChunkOptions, chunk_book, read_blocks, read_structure, write_chunks,
};
use folio_core::{
    Book, BookStatus, CoreError, FigureRow, Result, Stage, StageStatus, Store, Vault, sha256_file,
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
    pub page_images: bool,
    pub figures: bool,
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
            page_images: true,
            figures: true,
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

/// Copy a PDF into the vault, extract it, then chunk and index it. Idempotent by hash.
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
        .filter(|title| !title.trim().is_empty())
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

    let job_id = store.begin_job(book_id, "ingest")?;
    store.set_book_status(book_id, BookStatus::Working)?;

    // ------------------------------------------------------------- extract
    store.begin_stage(book_id, Stage::Extract)?;
    emit(PipelineEvent::StageStarted {
        book_id,
        stage: Stage::Extract,
    });

    let options = ExtractOptions {
        dpi: request.dpi,
        render_pages: request.page_images,
        figures: request.figures,
    };

    let mut process = match sidecar.spawn_extract(&source, &book_dir, &options) {
        Ok(process) => process,
        Err(error) => {
            return fail(store, book_id, job_id, emit, error.to_string());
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
            ExtractEvent::Progress { page, total } => {
                let progress = if *total > 0 {
                    *page as f32 / *total as f32
                } else {
                    0.0
                };
                store.set_job_progress(job_id, progress * 0.8, None)?;
            }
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
                let message =
                    format!("{pages} pages · {chars} chars · {needs_ocr} page(s) need OCR");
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
                return fail(store, book_id, job_id, emit, message.clone());
            }
            ExtractEvent::Warn { .. } => {}
        }
    }

    if pages == 0 {
        let status = process.wait();
        let stderr = process.stderr_tail();
        let reason = match status {
            Ok(status) if status.success() => {
                "sidecar exited without reporting completion".to_string()
            }
            Ok(status) => format!("sidecar exited with {status}: {}", stderr.trim()),
            Err(error) => format!("could not wait for sidecar: {error}; {}", stderr.trim()),
        };
        return fail(store, book_id, job_id, emit, reason);
    }

    let _ = process.wait();
    let _ = store.set_job_progress(job_id, 0.82, Some("figures"));

    // ------------------------------------------------------------- figures
    store.begin_stage(book_id, Stage::Figures)?;
    emit(PipelineEvent::StageStarted {
        book_id,
        stage: Stage::Figures,
    });

    let figures = read_figures(&book_dir.join("figures.json")).unwrap_or_default();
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

    // --------------------------------------------------------------- chunk
    let _ = store.set_job_progress(job_id, 0.9, Some("chunking"));
    store.begin_stage(book_id, Stage::Chunk)?;
    emit(PipelineEvent::StageStarted {
        book_id,
        stage: Stage::Chunk,
    });

    let chunks = chunks_from_disk(&book_dir, &slug)?;

    write_chunks(&book_dir.join("chunks.jsonl"), &chunks)?;
    let chunk_count = store.replace_chunks(book_id, &chunks)?;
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

    // -------------------------------------------------------------- embed
    // No embedding backend yet; keyword search is live, vectors are pending.
    store.finish_stage(
        book_id,
        Stage::Embed,
        StageStatus::Skipped,
        Some("keyword index only — embeddings pending"),
        None,
    )?;

    let status = if chunk_count > 0 {
        BookStatus::Ready
    } else {
        BookStatus::Extracted
    };
    store.set_book_status(book_id, status)?;

    let summary = format!(
        "{} · {} · {}",
        plural(pages as usize, "page"),
        plural(chunk_count, "chunk"),
        plural(figure_count, "figure")
    );
    let _ = store.set_job_progress(job_id, 1.0, Some(&summary));
    store.end_job(job_id, "done", Some(&summary))?;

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

    let figures = read_figures(&book_dir.join("figures.json")).unwrap_or_default();
    store.replace_figures(book_id, &figures)?;

    let chunks = chunks_from_disk(&book_dir, &book.slug)?;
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

    Ok(chunks.len())
}

fn chunks_from_disk(book_dir: &Path, slug: &str) -> Result<Vec<Chunk>> {
    let blocks_path = book_dir.join("blocks.jsonl");
    if blocks_path.is_file() {
        let blocks = read_blocks(&blocks_path)?;
        return Ok(chunk_book(slug, &blocks, &ChunkOptions::default()));
    }

    let structure_path = book_dir.join("structure.jsonl");
    if structure_path.is_file() {
        let structure = read_structure(&structure_path)?;
        return Ok(chunk_book(slug, &structure, &ChunkOptions::default()));
    }

    Ok(Vec::new())
}

/// Self-describing stage manifest, so the vault still explains itself without `.folio/`.
fn write_stage_manifest(store: &Store, book_id: i64, book_dir: &Path) {
    let stages = store.stages(book_id).unwrap_or_default();
    let payload: Vec<serde_json::Value> = stages
        .iter()
        .map(|run| {
            serde_json::json!({
                "stage": run.stage.as_str(),
                "status": run.status.as_str(),
                "tool": run.tool,
                "message": run.message,
                "started_at": run.started_at,
                "finished_at": run.finished_at,
            })
        })
        .collect();

    if let Ok(text) = serde_json::to_string_pretty(&payload) {
        let tmp = book_dir.join("stages.json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::remove_file(book_dir.join("stages.json"));
            let _ = std::fs::rename(tmp, book_dir.join("stages.json"));
        }
    }
}

fn read_figures(path: &Path) -> Result<Vec<FigureRow>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path)?;
    let figures: Vec<FigureRow> = serde_json::from_str(&text)?;
    Ok(figures)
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

fn plural(count: usize, singular: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {singular}s")
    }
}

fn prettify_stem(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Untitled");

    let spaced = stem.replace(['_', '-'], " ");
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}
