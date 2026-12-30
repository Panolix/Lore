//! Model-backed enrichment stages shared by the CLI and the desktop app:
//! figure captions, chapter/section summaries and cross-book topic overviews.

use lore_core::{
    Book, CoreError, MediaDescription, ModelSpec, Result, Stage, StageStatus, Store, SummaryRow,
    SummarySource, Vault, attach_parents, chapter_sources, description_path, read_figures,
    read_media_descriptions, section_sources, upsert_media_description, write_figures,
    write_media_descriptions, write_stage_manifest, write_summaries,
};
use lore_infer::{ImageSampling, LlamaServer, Router};
use std::sync::atomic::{AtomicBool, Ordering};

/// The two model calls enrichment needs, shared by a single-model server and
/// the router.
pub trait ModelClient {
    fn describe_image(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        max_tokens: u32,
    ) -> Result<String>;
    /// Greedy OCR transcription. Implementations should disable sampling
    /// randomness so repeated rescues of the same page are deterministic.
    fn describe_image_deterministic(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        max_tokens: u32,
    ) -> Result<String> {
        self.describe_image(image, mime, prompt, max_tokens)
    }
    fn chat(&self, prompt: &str, max_tokens: u32) -> Result<String>;

    /// Streaming image transcription with explicit sampling settings. The
    /// default keeps test doubles and simple clients on the non-streaming path;
    /// real llama-server clients override it with SSE loop-abortion.
    fn describe_image_sampling(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        sampling: &ImageSampling,
    ) -> Result<String> {
        self.describe_image_deterministic(image, mime, prompt, sampling.max_tokens)
    }
}

impl ModelClient for LlamaServer {
    fn describe_image(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        max_tokens: u32,
    ) -> Result<String> {
        LlamaServer::describe_image(self, image, mime, prompt, max_tokens)
            .map_err(|error| CoreError::msg(error.to_string()))
    }

    fn describe_image_deterministic(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        max_tokens: u32,
    ) -> Result<String> {
        LlamaServer::describe_image_with_temperature(self, image, mime, prompt, max_tokens, 0.0)
            .map_err(|error| CoreError::msg(error.to_string()))
    }

    fn chat(&self, prompt: &str, max_tokens: u32) -> Result<String> {
        LlamaServer::chat(self, prompt, max_tokens)
            .map_err(|error| CoreError::msg(error.to_string()))
    }

    fn describe_image_sampling(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        sampling: &ImageSampling,
    ) -> Result<String> {
        LlamaServer::describe_image_streaming(self, image, mime, prompt, sampling)
            .map_err(|error| CoreError::msg(error.to_string()))
    }
}

/// A router plus the helper/vision model that should serve the request.
pub struct RouterHelper<'a> {
    pub router: &'a Router,
    pub spec: &'a ModelSpec,
}

impl ModelClient for RouterHelper<'_> {
    fn describe_image(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        max_tokens: u32,
    ) -> Result<String> {
        self.router
            .describe_image(&self.spec.id, image, mime, prompt, max_tokens)
            .map_err(|error| CoreError::msg(error.to_string()))
    }

    fn describe_image_deterministic(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        max_tokens: u32,
    ) -> Result<String> {
        self.router
            .describe_image_with_temperature(&self.spec.id, image, mime, prompt, max_tokens, 0.0)
            .map_err(|error| CoreError::msg(error.to_string()))
    }

    fn chat(&self, prompt: &str, max_tokens: u32) -> Result<String> {
        self.router
            .chat(&self.spec.id, prompt, max_tokens, 0.2)
            .map_err(|error| CoreError::msg(error.to_string()))
    }

    fn describe_image_sampling(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        sampling: &ImageSampling,
    ) -> Result<String> {
        self.router
            .describe_image_streaming(&self.spec.id, image, mime, prompt, sampling)
            .map_err(|error| CoreError::msg(error.to_string()))
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CaptionOutcome {
    pub written: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SummaryOutcome {
    pub chapters: usize,
    pub sections: usize,
    pub skipped: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MediaDescriptionOutcome {
    pub written: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, Default)]
pub struct MediaDescriptionRequest {
    pub ids: Vec<String>,
    pub position: Option<u32>,
    pub force: bool,
}

/// Caption a book's figure crops. Figures that already have a caption are
/// skipped unless `force` is set.
pub fn caption_book<C: ModelClient + ?Sized>(
    server: &C,
    vault: &Vault,
    store: &Store,
    book: &Book,
    model_id: &str,
    force: bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<CaptionOutcome> {
    caption_book_with_cancel(server, vault, store, book, model_id, force, None, progress)
}

/// Same as [`caption_book`], but stops before the next figure when `cancel` is
/// set. Captions already written stay on disk.
#[allow(clippy::too_many_arguments)]
pub fn caption_book_with_cancel<C: ModelClient + ?Sized>(
    server: &C,
    vault: &Vault,
    store: &Store,
    book: &Book,
    model_id: &str,
    force: bool,
    cancel: Option<&AtomicBool>,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<CaptionOutcome> {
    let _guard = vault.lock_material_write(&book.slug)?;
    let path = vault.book_dir(&book.slug).join("figures.json");
    let mut figures = read_figures(&path)?;

    let needs_caption = |figure: &lore_core::FigureRow, force: bool| {
        if force {
            // Never overwrite a caption a human has reviewed.
            !figure.reviewed
        } else {
            figure.caption.is_none()
        }
    };
    let todo = figures
        .iter()
        .filter(|figure| needs_caption(figure, force))
        .count();
    if todo == 0 {
        return Ok(CaptionOutcome {
            written: 0,
            skipped: figures.len(),
        });
    }

    store.begin_stage(book.id, Stage::Caption)?;

    let result: Result<usize> = (|| {
        let mut written = 0usize;
        for index in 0..figures.len() {
            if cancelled(cancel) {
                return Err(CoreError::msg("Canceled by user"));
            }
            if !needs_caption(&figures[index], force) {
                continue;
            }

            let figure = &figures[index];
            let image = vault.book_dir(&book.slug).join(&figure.path);
            let bytes = std::fs::read(&image)
                .map_err(|error| CoreError::msg(format!("{}: {error}", image.display())))?;
            let caption = server.describe_image(
                &bytes,
                image_mime(&figure.path, &bytes),
                &caption_prompt(book, figure),
                CAPTION_MAX_TOKENS,
            )?;
            let figure_id = figure.figure_id.clone();

            if caption.is_empty() {
                continue;
            }

            figures[index].caption = Some(caption.clone());
            figures[index].ai_generated = true;
            figures[index].reviewed = false;
            store.set_figure_caption(&figure_id, &caption, true)?;
            // Persist after every caption: a later failure must not leave the
            // database ahead of figures.json.
            write_figures(&path, &figures)?;

            written += 1;
            progress(
                written as f32 / todo as f32,
                &format!("figure {written}/{todo} · {figure_id}"),
            );
        }
        Ok(written)
    })();

    let written = match result {
        Ok(written) => written,
        Err(error) => {
            let message = job_error_message(cancel, error);
            let _ = store.finish_stage(
                book.id,
                Stage::Caption,
                StageStatus::Failed,
                Some(&message),
                Some(model_id),
            );
            write_stage_manifest(store, book.id, &vault.book_dir(&book.slug));
            return Err(CoreError::msg(message));
        }
    };

    let message = format!("{written} caption(s) · {model_id}");
    store.finish_stage(
        book.id,
        Stage::Caption,
        StageStatus::Done,
        Some(&message),
        Some(model_id),
    )?;
    write_stage_manifest(store, book.id, &vault.book_dir(&book.slug));

    Ok(CaptionOutcome {
        written,
        skipped: figures.len().saturating_sub(written),
    })
}

fn image_mime(path: &str, bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            "image/jpeg"
        } else {
            "image/png"
        }
    }
}

/// Describe figure crops and selected page images/maps with a vision model.
/// Default selection is figure crops only; `ids` or `position` opt into page
/// images. Tables are deliberately excluded because their cells are the evidence.
pub fn describe_media_book<C: ModelClient + ?Sized>(
    server: &C,
    vault: &Vault,
    store: &Store,
    book: &Book,
    model_id: &str,
    request: &MediaDescriptionRequest,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<MediaDescriptionOutcome> {
    describe_media_book_with_cancel(
        server, vault, store, book, model_id, request, None, progress,
    )
}

/// Same as [`describe_media_book`], but stops before the next image when
/// `cancel` is set. Descriptions already written stay on disk.
#[allow(clippy::too_many_arguments)]
pub fn describe_media_book_with_cancel<C: ModelClient + ?Sized>(
    server: &C,
    vault: &Vault,
    store: &Store,
    book: &Book,
    model_id: &str,
    request: &MediaDescriptionRequest,
    cancel: Option<&AtomicBool>,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<MediaDescriptionOutcome> {
    let _guard = vault.lock_material_write(&book.slug)?;
    let path = description_path(&vault.book_dir(&book.slug));
    let mut rows = read_media_descriptions(&path)?;
    let assets = lore_core::media::image_assets(vault, book)?;
    let selected: Vec<_> = assets
        .into_iter()
        .filter(|asset| asset.available)
        .filter(|asset| {
            if !request.ids.is_empty() {
                request.ids.iter().any(|id| id == &asset.media_id)
            } else if let Some(position) = request.position {
                asset.position == position
            } else {
                asset.kind == "figure"
            }
        })
        .collect();

    let total = selected.len();
    let todo = selected
        .iter()
        .filter(|asset| media_needs_description(&rows, asset, request.force))
        .count();
    if todo == 0 {
        return Ok(MediaDescriptionOutcome {
            written: 0,
            skipped: total,
        });
    }

    store.begin_stage(book.id, Stage::Caption)?;
    let mut written = 0usize;
    let result: Result<()> = (|| {
        for asset in selected {
            if cancelled(cancel) {
                return Err(CoreError::msg("Canceled by user"));
            }
            if !media_needs_description(&rows, &asset, request.force) {
                continue;
            }
            let source = vault.book_dir(&book.slug).join(&asset.path);
            let bytes = std::fs::read(&source)
                .map_err(|error| CoreError::msg(format!("{}: {error}", source.display())))?;
            let mime = image_mime(&asset.path, &bytes);
            let description = server.describe_image(
                &bytes,
                mime,
                &media_description_prompt(book, &asset),
                MEDIA_DESCRIPTION_MAX_TOKENS,
            )?;
            if description.is_empty() {
                continue;
            }
            let source_hash = lore_core::sha256_file(&source)?;
            upsert_media_description(
                &mut rows,
                MediaDescription {
                    media_id: asset.media_id.clone(),
                    text: description,
                    ai_generated: true,
                    reviewed: false,
                    model: Some(model_id.to_string()),
                    source_hash,
                    ..Default::default()
                },
            )?;
            draw_progress(&mut written, todo, &asset.media_id, progress);
            write_media_descriptions(&path, &rows)?;
        }
        store.sync_media_fts(book.id, &rows)?;
        Ok(())
    })();

    if let Err(error) = result {
        if written > 0 {
            let _ = store.sync_media_fts(book.id, &rows);
        }
        let message = job_error_message(cancel, error);
        let _ = store.finish_stage(
            book.id,
            Stage::Caption,
            StageStatus::Failed,
            Some(&message),
            Some(model_id),
        );
        write_stage_manifest(store, book.id, &vault.book_dir(&book.slug));
        return Err(CoreError::msg(message));
    }

    let message = format!("{written} media description(s) · {model_id}");
    store.finish_stage(
        book.id,
        Stage::Caption,
        StageStatus::Done,
        Some(&message),
        Some(model_id),
    )?;
    write_stage_manifest(store, book.id, &vault.book_dir(&book.slug));
    Ok(MediaDescriptionOutcome {
        written,
        skipped: total.saturating_sub(written),
    })
}

fn media_needs_description(
    rows: &[MediaDescription],
    asset: &lore_core::media::ImageAssetRef,
    force: bool,
) -> bool {
    match rows.iter().find(|row| row.media_id == asset.media_id) {
        // Never replace a human-reviewed description without an explicit edit.
        Some(row) if row.reviewed => false,
        Some(_) => force,
        None => true,
    }
}

fn draw_progress(
    written: &mut usize,
    todo: usize,
    media_id: &str,
    progress: &mut dyn FnMut(f32, &str),
) {
    *written += 1;
    progress(
        *written as f32 / todo as f32,
        &format!("media {}/{} · {media_id}", *written, todo),
    );
}

pub fn summarize_book<C: ModelClient + ?Sized>(
    server: &C,
    vault: &Vault,
    store: &Store,
    book: &Book,
    model_id: &str,
    force: bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<SummaryOutcome> {
    summarize_book_with_cancel(server, vault, store, book, model_id, force, None, progress)
}

/// Same as [`summarize_book`], but stops between sections/chapters when `cancel`
/// is set. Sections generated before the stop are written to disk.
#[allow(clippy::too_many_arguments)]
pub fn summarize_book_with_cancel<C: ModelClient + ?Sized>(
    server: &C,
    vault: &Vault,
    store: &Store,
    book: &Book,
    model_id: &str,
    force: bool,
    cancel: Option<&AtomicBool>,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<SummaryOutcome> {
    let _guard = vault.lock_material_write(&book.slug)?;
    let path = vault.book_dir(&book.slug).join("summaries.json");
    if !force && path.is_file() {
        return Ok(SummaryOutcome {
            skipped: true,
            ..SummaryOutcome::default()
        });
    }

    // A regeneration keeps every summary a human reviewed, even with --force.
    // Existing rows also seed partial writes so a cancel does not discard work
    // from an earlier pass that has not been regenerated yet. A corrupt file
    // is an explicit error, never silently replaced by an empty list.
    let existing_rows = if path.is_file() {
        lore_core::read_summaries(&path)?
    } else {
        Vec::new()
    };
    let preserved: std::collections::HashMap<String, SummaryRow> = if force {
        existing_rows
            .iter()
            .filter(|row| row.reviewed)
            .map(|row| (row.id.clone(), row.clone()))
            .collect()
    } else {
        std::collections::HashMap::new()
    };
    let mut partial_rows = existing_rows;

    let chunks = store.chunks(book.id)?;
    if chunks.is_empty() {
        return Ok(SummaryOutcome {
            skipped: true,
            ..SummaryOutcome::default()
        });
    }

    store.begin_stage(book.id, Stage::Summarize)?;

    let result: Result<(usize, usize)> = (|| {
        let sources = section_sources(&chunks);
        let mut section_rows = Vec::new();
        for (index, source) in sources.iter().enumerate() {
            if cancelled(cancel) {
                return Err(CoreError::msg("Canceled by user"));
            }
            progress(
                (index as f32 / sources.len().max(1) as f32) * 0.55,
                &format!("section {}/{} · {}", index + 1, sources.len(), source.title),
            );
            let row = if let Some(row) = preserved.get(&source.id) {
                row.clone()
            } else {
                let text = summarize_source(server, book, source)?;
                summary_row(source, text, model_id)
            };
            section_rows.push(row.clone());
            upsert_summary_rows(&mut partial_rows, std::slice::from_ref(&row));
            write_summaries(&path, &partial_rows)?;
        }

        let chapter_sources = chapter_sources(&sources, &section_rows);
        let mut chapter_rows = Vec::new();
        for (index, source) in chapter_sources.iter().enumerate() {
            if cancelled(cancel) {
                return Err(CoreError::msg("Canceled by user"));
            }
            progress(
                0.55 + (index as f32 / chapter_sources.len().max(1) as f32) * 0.4,
                &format!(
                    "chapter {}/{} · {}",
                    index + 1,
                    chapter_sources.len(),
                    source.title
                ),
            );
            let row = if let Some(row) = preserved.get(&source.id) {
                row.clone()
            } else {
                let text = summarize_source(server, book, source)?;
                summary_row(source, text, model_id)
            };
            chapter_rows.push(row.clone());
            upsert_summary_rows(&mut partial_rows, std::slice::from_ref(&row));
            write_summaries(&path, &partial_rows)?;
        }

        attach_parents(&mut section_rows, &chapter_rows, &sources);
        let chapter_count = chapter_rows.len();
        let section_count = section_rows.len();
        let mut rows = chapter_rows;
        rows.extend(section_rows);
        write_summaries(&path, &rows)?;
        Ok((chapter_count, section_count))
    })();

    let (chapter_count, section_count) = match result {
        Ok(counts) => counts,
        Err(error) => {
            let message = job_error_message(cancel, error);
            let _ = store.finish_stage(
                book.id,
                Stage::Summarize,
                StageStatus::Failed,
                Some(&message),
                Some(model_id),
            );
            write_stage_manifest(store, book.id, &vault.book_dir(&book.slug));
            return Err(CoreError::msg(message));
        }
    };

    let message = format!("{chapter_count} chapter(s) · {section_count} section(s) · {model_id}");
    store.finish_stage(
        book.id,
        Stage::Summarize,
        StageStatus::Done,
        Some(&message),
        Some(model_id),
    )?;
    write_stage_manifest(store, book.id, &vault.book_dir(&book.slug));
    progress(1.0, "summaries written");

    Ok(SummaryOutcome {
        chapters: chapter_count,
        sections: section_count,
        skipped: false,
    })
}

fn upsert_summary_rows(base: &mut Vec<SummaryRow>, incoming: &[SummaryRow]) {
    for row in incoming {
        if let Some(existing) = base.iter_mut().find(|existing| existing.id == row.id) {
            *existing = row.clone();
        } else {
            base.push(row.clone());
        }
    }
}

fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

fn job_error_message(cancel: Option<&AtomicBool>, error: CoreError) -> String {
    if cancelled(cancel) {
        "Canceled by user".to_string()
    } else {
        error.to_string()
    }
}

/// Write a cross-book overview for each catalog topic that has at least one
/// chapter summary. Existing overviews are kept unless `force` is set.
pub fn synthesize_topics<C: ModelClient + ?Sized>(
    server: &C,
    catalog: &mut lore_core::Catalog,
    force: bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<usize> {
    let total = catalog.topics.len().max(1);
    let mut written = 0usize;

    for (index, topic) in catalog.topics.iter_mut().enumerate() {
        if !force && topic.synthesis.is_some() {
            continue;
        }
        let Some(prompt) = topic_prompt(topic) else {
            continue;
        };

        progress(
            index as f32 / total as f32,
            &format!("topic {}/{} · {}", index + 1, total, topic.name),
        );

        let text = server.chat(&prompt, 280)?;
        if !text.is_empty() {
            topic.synthesis = Some(text);
            topic.synthesis_ai_generated = true;
            written += 1;
        }
    }

    progress(1.0, "topic overviews written");
    Ok(written)
}

fn topic_prompt(topic: &lore_core::CatalogTopic) -> Option<String> {
    let references: Vec<String> = topic
        .books
        .iter()
        .filter_map(|reference| {
            reference.summary.as_ref().map(|summary| {
                format!(
                    "- {} · {} (p. {}): {}",
                    reference.book_title, reference.chapter, reference.pages, summary
                )
            })
        })
        .collect();

    if references.is_empty() {
        return None;
    }

    Some(format!(
        "Write a 3-5 sentence cross-book overview of the topic \"{}\" for a teacher's \
         planning notes, using these chapter summaries from one or more textbooks. Say what \
         the topic covers and how the books approach it. Do not invent facts and answer in \
         the language of the summaries.\n\n{}",
        topic.name,
        references.join("\n"),
    ))
}

fn summary_row(source: &SummarySource, text: String, model: &str) -> SummaryRow {
    SummaryRow {
        id: source.id.clone(),
        level: source.level.to_string(),
        parent: None,
        title: source.title.clone(),
        pages: source.pages.clone(),
        text,
        ai_draft: None,
        revisions: Vec::new(),
        ai_generated: true,
        reviewed: false,
        model: Some(model.to_string()),
        source_hash: lore_core::content_hash(&source.text),
    }
}

fn summarize_source<C: ModelClient + ?Sized>(
    server: &C,
    book: &Book,
    source: &SummarySource,
) -> Result<String> {
    let parts = split_text(&source.text, 12_000);

    if parts.len() == 1 {
        return server.chat(&summary_prompt(book, source, &parts[0]), 320);
    }

    let mut partials = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let prompt = format!(
            "{} (part {} of {})",
            summary_prompt(book, source, part),
            index + 1,
            parts.len()
        );
        partials.push(server.chat(&prompt, 220)?);
    }

    server.chat(&combine_prompt(book, source, &partials.join("\n")), 320)
}

/// Completion budgets verified in the 2026-12-30 Qwen3-VL 8B figure A/B:
/// dense map legends need 512 (caption) and 600 (media) tokens to finish with
/// `finish_reason=stop` instead of truncating.
const CAPTION_MAX_TOKENS: u32 = 512;
const MEDIA_DESCRIPTION_MAX_TOKENS: u32 = 600;

fn caption_prompt(book: &Book, figure: &lore_core::FigureRow) -> String {
    let grade = book
        .grade
        .map(|grade| format!("Grade {grade}. "))
        .unwrap_or_default();

    format!(
        "Describe this figure from a school textbook so a search index can find it.\n\
         Book: {title}. Subject: {subject}. {grade}Page {page}. Language code: {language}.\n\
         Answer in the language of the book. Reply with three short labelled lines (at most 4 concise sentences total):\n\
         Inventory: name the visible type (map, photo, political cartoon, chart, diagram, artwork or text excerpt) \
         and the main visible elements, objects and layout. Describe only what is plainly visible.\n\
         Visible text: transcribe exactly the legible title, caption, speech bubbles, map place names, axis labels, \
         legend entries and important numbers. Write \"unreadable\" for or omit any label, number or name that is \
         blurry, tiny (including 6 pt map/legend text), cut off or ambiguous; never guess or complete it.\n\
         Search use: one concise sentence on what the figure shows and what a teacher could use it for, based only \
         on visible evidence and the source caption.\n\
         For a chart, graph or map state what axes or regions measure and transcribe legible legend labels; do not \
         guess metrics or values that are not legible. For a framed artwork, describe the artwork inside the frame \
         and mention the frame only when it carries meaning. If the image is only text, do not invent a picture: \
         identify it as a text excerpt and summarize its heading and main point. Do not add historical background, \
         causes, consequences, identities, places or symbolism that are not visibly shown or named. Do not invent \
         facts, do not write a lesson plan, and do not repeat the book title.",
        title = book.title,
        subject = book.subject,
        page = figure.page,
        language = book.language,
    )
}

fn media_description_prompt(book: &Book, asset: &lore_core::media::ImageAssetRef) -> String {
    let grade = book
        .grade
        .map(|grade| format!("Grade {grade}. "))
        .unwrap_or_default();
    let caption = asset
        .brief
        .get("caption")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    format!(
        "Describe this {kind} from a school teaching material for a teacher's searchable knowledge base. \
         Book: {title}. Subject: {subject}. {grade}Source position: {position}. \
         Language code: {language}.\n\
         Source caption: {caption}\n\
         Answer in the language of the material. Reply with three short labelled lines (at most 4 concise sentences total):\n\
         Inventory: name the visible type (map, photo, political cartoon, chart, diagram, artwork or text excerpt) \
         and the main visible elements, objects and layout. Describe only what is plainly visible.\n\
         Visible text: transcribe exactly the legible title, printed caption, speech bubbles, map place names, axis \
         labels, legend entries and important numbers. Write \"unreadable\" for or omit any label, number or name \
         that is blurry, tiny (including 6 pt map/legend text), cut off or ambiguous; never guess or complete it.\n\
         Search use: one concise sentence on what the figure shows and what a teacher could use it for, based only \
         on visible evidence and the source caption.\n\
         If the region contains only text, do not invent a picture: identify it as a text excerpt and summarize its \
         heading and main point. If it is a framed artwork, describe the artwork inside the frame and mention the \
         frame only when it carries meaning. Describe a pose, crown or held object only when it is clearly visible; \
         do not infer it from the setting. Do not identify a person, place or event unless it is visibly labelled or \
         named in the source caption. Do not add historical background, causes, consequences or symbolism that are \
         not visibly shown. Do not invent facts, do not write a lesson plan, and do not repeat the book title.",
        kind = if asset.kind == "page_image" {
            "source page image"
        } else {
            "figure"
        },
        title = book.title,
        subject = book.subject,
        grade = grade,
        position = asset.position,
        language = book.language,
        caption = if caption.is_empty() {
            "(none)"
        } else {
            caption
        },
    )
}

fn summary_prompt(book: &Book, source: &SummarySource, text: &str) -> String {
    let language = language_name(&book.language);
    let grade = book
        .grade
        .map(|grade| format!("Grade {grade}. "))
        .unwrap_or_default();

    format!(
        "Summarize this {level} from a school textbook for a teacher's planning notes.\n\
         Book: {title}. Subject: {subject}. {grade}Pages: {pages}. Write in {language}.\n\
         Use 3-5 sentences. Name the key concepts and what students should take away. \
         Do not invent facts, do not repeat the book title, and do not add a heading.\n\n\
         {heading}\n{text}",
        level = source.level,
        title = book.title,
        subject = book.subject,
        grade = grade,
        pages = source.pages,
        language = language,
        heading = source.title,
        text = text,
    )
}

fn combine_prompt(book: &Book, source: &SummarySource, joined: &str) -> String {
    let language = language_name(&book.language);
    format!(
        "These are partial summaries of one {level} (\"{title}\") from a school textbook.\n\
         Combine them into 3-5 sentences in {language}. Keep the key concepts and what students \
         should take away. Do not add facts and do not add a heading.\n\n{joined}",
        level = source.level,
        title = source.title,
        language = language,
    )
}

/// Split at paragraph boundaries so a long section can be summarized in parts.
fn split_text(text: &str, max_chars: usize) -> Vec<String> {
    if text.chars().count() <= max_chars {
        return vec![text.to_string()];
    }

    let mut parts = Vec::new();
    let mut current = String::new();

    for paragraph in text.split("\n\n") {
        let length = paragraph.chars().count();

        if length > max_chars {
            if !current.is_empty() {
                parts.push(std::mem::take(&mut current));
            }
            let chars: Vec<char> = paragraph.chars().collect();
            for slice in chars.chunks(max_chars) {
                parts.push(slice.iter().collect());
            }
            continue;
        }

        if !current.is_empty() && current.chars().count() + length + 2 > max_chars {
            parts.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(paragraph);
    }

    if !current.is_empty() {
        parts.push(current);
    }

    parts
}

fn language_name(code: &str) -> &'static str {
    match code.split(['-', '_']).next().unwrap_or(code) {
        "de" => "German",
        "en" => "English",
        "fr" => "French",
        "es" => "Spanish",
        "it" => "Italian",
        "nl" => "Dutch",
        "pl" => "Polish",
        "tr" => "Turkish",
        _ => "the language of the book",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeVision;

    impl ModelClient for FakeVision {
        fn describe_image(
            &self,
            _image: &[u8],
            _mime: &str,
            _prompt: &str,
            _max_tokens: u32,
        ) -> Result<String> {
            Ok("A labelled map of Europe in 1648.".into())
        }

        fn chat(&self, _prompt: &str, _max_tokens: u32) -> Result<String> {
            Ok(String::new())
        }
    }

    #[test]
    fn media_descriptions_start_as_drafts_and_reviewed_text_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = Book::new(
            "history7",
            "History 7",
            None,
            "History",
            Some(7),
            "en",
            "sha",
        );
        book.source_file = "source.png".into();
        book.id = store.upsert_book(&book).unwrap();
        let root = vault.book_dir(&book.slug);
        std::fs::create_dir_all(root.join("figures")).unwrap();
        std::fs::write(root.join("figures/map.png"), b"fixture pixels").unwrap();
        lore_core::write_figures(
            &root.join("figures.json"),
            &[lore_core::FigureRow {
                figure_id: "p0001-f01".into(),
                page: 1,
                path: "figures/map.png".into(),
                ..Default::default()
            }],
        )
        .unwrap();

        let outcome = describe_media_book(
            &FakeVision,
            &vault,
            &store,
            &book,
            "fake-vision",
            &MediaDescriptionRequest::default(),
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(outcome.written, 1);
        let rows = read_media_descriptions(&description_path(&root)).unwrap();
        assert_eq!(rows[0].text, "A labelled map of Europe in 1648.");
        assert!(!rows[0].reviewed);
        assert_eq!(rows[0].model.as_deref(), Some("fake-vision"));
        // Generated drafts stay out of the trusted media index until reviewed.
        assert!(
            store
                .search_media("Europe", &lore_core::SearchFilters::default(), 5)
                .unwrap()
                .is_empty()
        );

        let skipped = describe_media_book(
            &FakeVision,
            &vault,
            &store,
            &book,
            "fake-vision",
            &MediaDescriptionRequest::default(),
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(skipped.written, 0);
        assert_eq!(skipped.skipped, 1);

        lore_core::set_media_reviewed(&description_path(&root), "history7-p0001-f01", true)
            .unwrap();
        let reviewed = describe_media_book(
            &FakeVision,
            &vault,
            &store,
            &book,
            "fake-vision",
            &MediaDescriptionRequest {
                force: true,
                ..Default::default()
            },
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(reviewed.written, 0);
        assert_eq!(
            read_media_descriptions(&description_path(&root)).unwrap()[0].text,
            "A labelled map of Europe in 1648."
        );
    }

    #[test]
    fn media_prompt_omits_unrelated_page_text_and_handles_text_excerpts() {
        let book = Book::new(
            "history7",
            "History 7",
            None,
            "History",
            Some(7),
            "de",
            "sha",
        );
        let asset = lore_core::media::ImageAssetRef {
            media_id: "page:1".into(),
            kind: "page_image".into(),
            position: 1,
            path: "pages/page-0001.png".into(),
            available: true,
            brief: serde_json::json!({
                "caption": "A source caption",
                "nearby_text": "Unrelated page text about another picture"
            }),
        };

        let prompt = media_description_prompt(&book, &asset);

        assert!(prompt.contains("A source caption"));
        assert!(prompt.contains("text excerpt"));
        assert!(prompt.contains("framed artwork"));
        assert!(prompt.contains("Inventory:"));
        assert!(prompt.contains("Visible text:"));
        assert!(prompt.contains("Search use:"));
        assert!(prompt.contains("never guess or complete it"));
        assert!(prompt.contains("Do not add historical background"));
        assert!(!prompt.contains("Unrelated page text"));
        assert!(!prompt.contains("Nearby source text"));
    }

    #[test]
    fn figure_prompt_budgets_match_verified_ab() {
        assert_eq!(CAPTION_MAX_TOKENS, 512);
        assert_eq!(MEDIA_DESCRIPTION_MAX_TOKENS, 600);
    }

    #[test]
    fn caption_prompt_grounds_inventory_visible_text_and_search_use() {
        let book = Book::new(
            "history7",
            "History 7",
            None,
            "History",
            Some(7),
            "de",
            "sha",
        );
        let figure = lore_core::FigureRow {
            figure_id: "p0001-f01".into(),
            page: 1,
            ..Default::default()
        };
        let prompt = caption_prompt(&book, &figure);

        assert!(prompt.contains("Inventory:"));
        assert!(prompt.contains("Visible text:"));
        assert!(prompt.contains("Search use:"));
        assert!(prompt.contains("never guess or complete it"));
        assert!(prompt.contains("Do not add historical background"));
        assert!(prompt.contains("Grade 7."));
        assert!(prompt.contains("Language code: de."));
    }

    #[test]
    fn caption_cancel_marks_the_stage_failed_before_any_model_call() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = Book::new(
            "history7",
            "History 7",
            None,
            "History",
            Some(7),
            "en",
            "sha",
        );
        book.id = store.upsert_book(&book).unwrap();
        let root = vault.book_dir(&book.slug);
        std::fs::create_dir_all(root.join("figures")).unwrap();
        std::fs::write(root.join("figures/map.png"), b"fixture pixels").unwrap();
        lore_core::write_figures(
            &root.join("figures.json"),
            &[lore_core::FigureRow {
                figure_id: "p0001-f01".into(),
                page: 1,
                path: "figures/map.png".into(),
                ..Default::default()
            }],
        )
        .unwrap();

        let cancel = AtomicBool::new(true);
        let error = caption_book_with_cancel(
            &FakeVision,
            &vault,
            &store,
            &book,
            "fake-vision",
            false,
            Some(&cancel),
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(error.to_string().contains("Canceled by user"));
        let stage = store
            .stages(book.id)
            .unwrap()
            .into_iter()
            .find(|row| row.stage == Stage::Caption)
            .unwrap();
        assert_eq!(stage.status, StageStatus::Failed);
        assert!(
            read_figures(&root.join("figures.json")).unwrap()[0]
                .caption
                .is_none()
        );
    }

    struct CancelAfterOne {
        cancel: std::sync::Arc<AtomicBool>,
        calls: std::cell::Cell<usize>,
    }

    impl ModelClient for CancelAfterOne {
        fn describe_image(
            &self,
            _image: &[u8],
            _mime: &str,
            _prompt: &str,
            _max_tokens: u32,
        ) -> Result<String> {
            Ok("unused".into())
        }

        fn chat(&self, _prompt: &str, _max_tokens: u32) -> Result<String> {
            let calls = self.calls.get();
            self.calls.set(calls + 1);
            if calls == 0 {
                self.cancel.store(true, Ordering::Relaxed);
            }
            Ok("A generated section summary.".into())
        }
    }

    #[test]
    fn summary_cancel_keeps_completed_sections_and_marks_the_stage_failed() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new(
            "history7",
            "History 7",
            None,
            "History",
            Some(7),
            "en",
            "sha",
        );
        let book_id = store.upsert_book(&book).unwrap();
        let mut stored = store.get_book(book_id).unwrap().unwrap();
        stored.id = book_id;
        let make_chunk = |id: &str, section: &str, text: &str| lore_core::Chunk {
            chunk_id: id.into(),
            chapter: Some("Chapter 1".into()),
            section: Some(section.into()),
            pages: "1".into(),
            kind: "explanation".into(),
            tokens: 12,
            text_hash: lore_core::content_hash(text),
            text: text.into(),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: "test".into(),
            block_ids: Vec::new(),
        };
        store
            .replace_chunks(
                book_id,
                &[
                    make_chunk(
                        "c1",
                        "Section 1",
                        "The first section explains the causes of the revolution.",
                    ),
                    make_chunk(
                        "c2",
                        "Section 2",
                        "The second section explains the consequences in Europe.",
                    ),
                ],
            )
            .unwrap();

        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let client = CancelAfterOne {
            cancel: std::sync::Arc::clone(&cancel),
            calls: std::cell::Cell::new(0),
        };
        let error = summarize_book_with_cancel(
            &client,
            &vault,
            &store,
            &stored,
            "fake-vision",
            false,
            Some(&cancel),
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(error.to_string().contains("Canceled by user"));
        let rows = lore_core::read_summaries(&vault.book_dir(&stored.slug).join("summaries.json"))
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "A generated section summary.");
        let stage = store
            .stages(book_id)
            .unwrap()
            .into_iter()
            .find(|row| row.stage == Stage::Summarize)
            .unwrap();
        assert_eq!(stage.status, StageStatus::Failed);
    }
}
