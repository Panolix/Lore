//! Model-backed enrichment stages shared by the CLI and the desktop app:
//! figure captions, chapter/section summaries and cross-book topic overviews.

use lore_core::{
    Book, CoreError, ModelSpec, Result, Stage, StageStatus, Store, SummaryRow, SummarySource,
    Vault, attach_parents, chapter_sources, read_figures, section_sources, write_figures,
    write_stage_manifest, write_summaries,
};
use lore_infer::{LlamaServer, Router};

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
    fn chat(&self, prompt: &str, max_tokens: u32) -> Result<String>;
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

    fn chat(&self, prompt: &str, max_tokens: u32) -> Result<String> {
        LlamaServer::chat(self, prompt, max_tokens)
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

    fn chat(&self, prompt: &str, max_tokens: u32) -> Result<String> {
        self.router
            .chat(&self.spec.id, prompt, max_tokens, 0.2)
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
    let mut written = 0usize;

    for index in 0..figures.len() {
        if !needs_caption(&figures[index], force) {
            continue;
        }

        let figure = &figures[index];
        let image = vault.book_dir(&book.slug).join(&figure.path);
        let bytes = std::fs::read(&image)
            .map_err(|error| CoreError::msg(format!("{}: {error}", image.display())))?;
        let caption =
            server.describe_image(&bytes, "image/png", &caption_prompt(book, figure), 180)?;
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

/// Write section summaries, then chapter overviews built from them. Books that
/// already have summaries are skipped unless `force` is set.
pub fn summarize_book<C: ModelClient + ?Sized>(
    server: &C,
    vault: &Vault,
    store: &Store,
    book: &Book,
    model_id: &str,
    force: bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<SummaryOutcome> {
    let path = vault.book_dir(&book.slug).join("summaries.json");
    if !force && path.is_file() {
        return Ok(SummaryOutcome {
            skipped: true,
            ..SummaryOutcome::default()
        });
    }

    // A regeneration keeps every summary a human reviewed, even with --force.
    let preserved: std::collections::HashMap<String, SummaryRow> = if force {
        lore_core::read_summaries(&path)
            .unwrap_or_default()
            .into_iter()
            .filter(|row| row.reviewed)
            .map(|row| (row.id.clone(), row))
            .collect()
    } else {
        std::collections::HashMap::new()
    };

    let chunks = store.chunks(book.id)?;
    if chunks.is_empty() {
        return Ok(SummaryOutcome {
            skipped: true,
            ..SummaryOutcome::default()
        });
    }

    store.begin_stage(book.id, Stage::Summarize)?;

    let sources = section_sources(&chunks);
    let mut section_rows = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        progress(
            (index as f32 / sources.len().max(1) as f32) * 0.55,
            &format!("section {}/{} · {}", index + 1, sources.len(), source.title),
        );
        if let Some(row) = preserved.get(&source.id) {
            section_rows.push(row.clone());
            continue;
        }
        let text = summarize_source(server, book, source)?;
        section_rows.push(summary_row(source, text, model_id));
    }

    // Persist the section half before the chapter pass, so a failure later
    // still leaves the reviewed and newly generated sections on disk.
    write_summaries(&path, &section_rows)?;

    let chapter_sources = chapter_sources(&sources, &section_rows);
    let mut chapter_rows = Vec::new();
    for (index, source) in chapter_sources.iter().enumerate() {
        progress(
            0.55 + (index as f32 / chapter_sources.len().max(1) as f32) * 0.4,
            &format!(
                "chapter {}/{} · {}",
                index + 1,
                chapter_sources.len(),
                source.title
            ),
        );
        if let Some(row) = preserved.get(&source.id) {
            chapter_rows.push(row.clone());
            continue;
        }
        let text = summarize_source(server, book, source)?;
        chapter_rows.push(summary_row(source, text, model_id));
    }

    attach_parents(&mut section_rows, &chapter_rows, &sources);
    let chapter_count = chapter_rows.len();
    let section_count = section_rows.len();
    let mut rows = chapter_rows;
    rows.extend(section_rows);
    write_summaries(&path, &rows)?;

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

fn caption_prompt(book: &Book, figure: &lore_core::FigureRow) -> String {
    let grade = book
        .grade
        .map(|grade| format!("Grade {grade}. "))
        .unwrap_or_default();

    format!(
        "Describe this figure from a school textbook so a search index can find it.\n\
         Book: {title}. Subject: {subject}. {grade}Page {page}. Language code: {language}.\n\
         Describe only what is visible: what the figure shows, its important labels or values, \
         and what a teacher would use it for. Write 2-3 sentences. Do not invent details, do not \
         repeat the book title, and answer in the language of the book.",
        title = book.title,
        subject = book.subject,
        page = figure.page,
        language = book.language,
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
