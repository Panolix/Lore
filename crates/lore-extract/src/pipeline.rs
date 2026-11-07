use std::path::{Path, PathBuf};

use lore_core::chunk::{
    Chunk, ChunkOptions, chunk_book, read_blocks, read_structure, write_chunks,
};
use lore_core::{
    Book, BookStatus, CoreError, Result, Stage, StageStatus, Store, Vault, apply_corrections,
    load_corrections, read_figures, sha256_file, write_figures, write_stage_manifest,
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
    pub material_type: String,
    pub tags: Vec<String>,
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
            material_type: "book".to_string(),
            tags: Vec::new(),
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
    let existing = store.find_by_sha(&sha)?;

    // Completed books are idempotent. Failed or incomplete ones are retried in place
    // instead of creating a duplicate slug.
    if let Some(book) = &existing {
        let chunks = store.chunk_count(book.id).unwrap_or(0);
        if book.status == BookStatus::Ready && chunks > 0 {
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
        .unwrap_or_else(|| prettify_stem(&request.pdf));

    let slug = existing
        .as_ref()
        .map(|book| book.slug.clone())
        .unwrap_or_else(|| vault.unique_slug(&title));

    let subject = if request.subject.trim().is_empty() {
        existing
            .as_ref()
            .map(|book| book.subject.clone())
            .unwrap_or_default()
    } else {
        request.subject.clone()
    };
    let grade = request
        .grade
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
    let auto_language =
        request.language.trim().is_empty() || request.language.trim().eq_ignore_ascii_case("auto");
    let language = if auto_language {
        existing
            .as_ref()
            .map(|book| book.language.clone())
            .unwrap_or_default()
    } else {
        request.language.clone()
    };

    let book_dir = vault.book_dir(&slug);
    std::fs::create_dir_all(&book_dir)?;

    let source = book_dir.join("source.pdf");
    if !source.is_file() {
        std::fs::copy(&request.pdf, &source)?;
    }

    let book = Book::new(&slug, &title, None, &subject, grade, &language, &sha)
        .with_material_type(material_type.clone())
        .with_tags(tags);
    let book_id = store.upsert_book(&book)?;

    let job_id = store.begin_job(book_id, "ingest")?;
    store.set_book_status(book_id, BookStatus::Working)?;

    // The sidecar rewrites figures.json from the PDF. Keep AI captions from the
    // previous extraction and put them back by figure id, so re-extracting a
    // book does not throw away work that cost GPU time.
    let previous_captions: std::collections::HashMap<String, String> =
        read_figures(&book_dir.join("figures.json"))
            .unwrap_or_default()
            .into_iter()
            .filter(|figure| figure.ai_generated)
            .filter_map(|figure| figure.caption.map(|caption| (figure.figure_id, caption)))
            .collect();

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
        let status = process.wait();
        let stderr = process.stderr_tail();
        let reason = match status {
            Ok(status) if status.success() => {
                "sidecar exited without reporting completion".to_string()
            }
            Ok(status) => format!("sidecar exited with {status}: {}", stderr.trim()),
            Err(error) => format!("could not wait for sidecar: {error}; {}", stderr.trim()),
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
    for figure in &mut figures {
        if figure.caption.is_none()
            && let Some(caption) = previous_captions.get(&figure.figure_id)
        {
            figure.caption = Some(caption.clone());
            figure.ai_generated = true;
            restored += 1;
        }
    }
    if restored > 0 {
        write_figures(&book_dir.join("figures.json"), &figures)?;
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

    // ------------------------------------------------------------- caption
    // Descriptions are opt-in: adding a book must not download or start a
    // multi-gigabyte vision model on its own.
    store.finish_stage(
        book_id,
        Stage::Caption,
        StageStatus::Skipped,
        Some("run `lore caption` to describe figures"),
        None,
    )?;

    // --------------------------------------------------------------- chunk
    let _ = store.set_job_progress(job_id, 0.9, Some("chunking"));
    store.begin_stage(book_id, Stage::Chunk)?;
    emit(PipelineEvent::StageStarted {
        book_id,
        stage: Stage::Chunk,
    });

    let chunks = match chunks_from_disk(&book_dir, &slug) {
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

    // Auto tags: the subject and grade are explicit, the rest comes from the
    // chapter structure. They are stored as metadata for agents and filters.
    if request.tags.is_empty() {
        let tags = auto_tags(&title, &subject, grade, &material_type, &chunks);
        if !tags.is_empty() {
            let _ = store.set_book_tags(book_id, &tags);
        }
    }

    // -------------------------------------------------------------- embed
    // Embedding is a separate, model-dependent step: `lore embed` or the Models
    // screen. A book is searchable by keyword the moment chunking finishes.
    store.finish_stage(
        book_id,
        Stage::Embed,
        StageStatus::Skipped,
        Some("keyword index only — install an embedding model for automatic vectors"),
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
        let mut blocks = read_blocks(&blocks_path)?;
        let corrections = load_corrections(&book_dir.join("corrections.jsonl"))?;
        apply_corrections(&mut blocks, &corrections);
        return Ok(chunk_book(slug, &blocks, &ChunkOptions::default()));
    }

    let structure_path = book_dir.join("structure.jsonl");
    if structure_path.is_file() {
        let structure = read_structure(&structure_path)?;
        return Ok(chunk_book(slug, &structure, &ChunkOptions::default()));
    }

    Ok(Vec::new())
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
    write_stage_manifest(store, book_id, book_dir);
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
    let tag = tag.trim().to_lowercase();
    if tag.len() >= 2 && tag.len() <= 48 && !tags.iter().any(|existing| existing == &tag) {
        tags.push(tag);
    }
}

fn auto_tags(
    title: &str,
    subject: &str,
    grade: Option<u8>,
    material_type: &str,
    chunks: &[Chunk],
) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();

    if !subject.trim().is_empty() {
        push_tag(&mut tags, subject.to_string());
    }
    if let Some(grade) = grade {
        push_tag(&mut tags, format!("grade {grade}"));
    }
    if !material_type.trim().is_empty() && material_type != "book" {
        push_tag(&mut tags, material_type.to_string());
    }
    if !title.trim().is_empty() {
        push_tag(&mut tags, title.to_string());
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
        if chapter.len() < 3
            || chapter.len() > 48
            || generic.iter().any(|word| lower.contains(word))
        {
            continue;
        }
        push_tag(&mut tags, chapter.to_string());
    }

    tags.truncate(8);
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

    fn chunk(chapter: &str, text: &str) -> Chunk {
        Chunk {
            chunk_id: format!("c-{chapter}"),
            chapter: Some(chapter.to_string()),
            section: None,
            pages: "1".to_string(),
            kind: "explanation".to_string(),
            tokens: 10,
            text: text.to_string(),
        }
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
    fn auto_tags_use_area_type_and_chapters() {
        let chunks = vec![
            chunk("Kapitel 2: Photosynthese", "text"),
            chunk("Kapitel 3: Zellen", "text"),
            chunk("Kapitel 2: Photosynthese", "text"),
        ];
        let tags = auto_tags(
            "Biologie 6 Pflanzen",
            "Biology",
            Some(6),
            "worksheet",
            &chunks,
        );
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
}
