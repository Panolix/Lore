//! Read-only material/review/health inspection. Never performs filesystem work
//! while drawing a frame; stale results and panics become explicit UI state.
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, Sender},
};

use crate::app::{Detail, DetailTab, ReviewItem, ReviewKind, SuggestionItem, SuggestionKind};
use lore_core::{BookHealth, Store, Vault};

pub(crate) enum Task {
    Detail(i64, DetailTab),
    Review,
    Health,
}
impl Task {
    fn slot(&self) -> usize {
        match self {
            Self::Detail(..) => 0,
            Self::Review => 1,
            Self::Health => 2,
        }
    }
}
pub(crate) struct ReviewOutput {
    pub items: Vec<ReviewItem>,
    pub suggestions: Vec<SuggestionItem>,
    pub incomplete: Vec<lore_core::Proposal>,
    pub errors: Vec<String>,
}
pub(crate) enum Output {
    Detail(Box<Detail>),
    Review(ReviewOutput),
    Health(Vec<BookHealth>),
}
pub(crate) struct Event {
    pub id: u64,
    pub slot: usize,
    pub result: Result<Output, String>,
}
struct Request {
    id: u64,
    vault: Vault,
    task: Task,
}

pub(crate) struct InspectionWorker {
    tx: Sender<Request>,
    rx: Receiver<Event>,
    latest: Arc<[AtomicU64; 3]>,
    next_id: u64,
}
impl InspectionWorker {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, requests) = mpsc::channel::<Request>();
        let (events, rx) = mpsc::channel();
        let latest = Arc::new(std::array::from_fn(|_| AtomicU64::new(0)));
        let active = Arc::clone(&latest);
        std::thread::spawn(move || {
            while let Ok(request) = requests.recv() {
                let slot = request.task.slot();
                let current = || active[slot].load(Ordering::Acquire) == request.id;
                if !current() {
                    continue;
                }
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    execute(&request.vault, request.task)
                }))
                .unwrap_or_else(|_| {
                    Err(
                        "Inspection failed unexpectedly. Retry or inspect the application log."
                            .into(),
                    )
                });
                if current() {
                    if events
                        .send(Event {
                            id: request.id,
                            slot,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                    ctx.request_repaint();
                }
            }
        });
        Self {
            tx,
            rx,
            latest,
            next_id: 1,
        }
    }
    pub fn submit(&mut self, vault: Vault, task: Task) -> Result<u64, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.latest[task.slot()].store(id, Ordering::Release);
        self.tx
            .send(Request { id, vault, task })
            .map_err(|_| "Inspection worker stopped. Restart Lore.".to_string())?;
        Ok(id)
    }
    pub fn reset(&self) {
        for latest in self.latest.iter() {
            latest.store(0, Ordering::Release);
        }
    }
    pub fn poll(&self) -> Option<Event> {
        self.rx.try_recv().ok()
    }
}
impl Drop for InspectionWorker {
    fn drop(&mut self) {
        self.reset();
    }
}

fn execute(vault: &Vault, task: Task) -> Result<Output, String> {
    let store = Store::open_read_only(vault.db_path()).map_err(|error| error.to_string())?;
    match task {
        Task::Detail(id, tab) => {
            load_detail(vault, &store, id, tab).map(|detail| Output::Detail(Box::new(detail)))
        }
        Task::Review => load_review(vault, &store).map(Output::Review),
        // A view is inspection, not an implicit health.json writer. Ingest and
        // the explicit CLI health command continue to persist reports.
        Task::Health => lore_core::check_all(vault, &store)
            .map(Output::Health)
            .map_err(|error| error.to_string()),
    }
}

fn load_detail(vault: &Vault, store: &Store, id: i64, tab: DetailTab) -> Result<Detail, String> {
    let book = store
        .get_book(id)
        .map_err(|error| error.to_string())?
        .ok_or("material no longer exists")?;
    let base = vault.book_dir(&book.slug);
    if !base.is_dir() {
        return Err(format!(
            "Material folder is unavailable: {}",
            base.display()
        ));
    }
    let chunks = store.chunks(id).map_err(|error| error.to_string())?;
    let detected_chapters = detected_chapters(&chunks);
    let path = vault.book_markdown(&book.slug);
    let mut pages = if path.is_file() {
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let text = lore_core::textfix::normalize_fused_function_words(&text);
        let pages = crate::app::parse_book_pages(&text);
        if !text.trim().is_empty() && pages.is_empty() {
            return Err("book.md has no valid page markers".into());
        }
        pages
    } else {
        // Consumer bundles may only contain citable units. Keep them readable
        // without manufacturing a book.md or pretending to have the source PDF.
        let mut pages = std::collections::BTreeMap::<u32, String>::new();
        for chunk in &chunks {
            if let Some(page) = chunk
                .pages
                .split('-')
                .next()
                .and_then(|page| page.parse::<u32>().ok())
            {
                let body = pages.entry(page).or_default();
                body.push_str(&chunk.text);
                body.push_str("\n\n");
            }
        }
        pages.into_iter().collect()
    };
    // Overlay current vision rescues and block corrections so Book Reader
    // matches what lookup/MCP serve (book.md itself stays untouched).
    let rescue_signatures = lore_core::rescue::page_signatures(&base);
    let current_rescues: std::collections::HashMap<u32, String> =
        lore_core::rescue::read_rescues(&base)
            .unwrap_or_default()
            .into_iter()
            .filter(|record| {
                !record.text.trim().is_empty()
                    && lore_core::rescue::rescue_is_current(record, &rescue_signatures)
            })
            .map(|record| (record.page, record.text))
            .collect();
    if !current_rescues.is_empty() {
        for (page, body) in &mut pages {
            if let Some(rescued) = current_rescues.get(page) {
                *body = rescued.clone();
            }
        }
    }
    let corrections_path = base.join("corrections.jsonl");
    let blocks_path = base.join("blocks.jsonl");
    if corrections_path.is_file()
        && blocks_path.is_file()
        && let Ok(corrections) = lore_core::load_corrections(&corrections_path)
        && !corrections.is_empty()
        && let Ok(mut block_pages) = lore_core::read_blocks(&blocks_path)
    {
        if !current_rescues.is_empty() {
            lore_core::apply_rescued_pages(&base, &mut block_pages);
        }
        let report = lore_core::apply_corrections(&mut block_pages, &corrections);
        if report.applied > 0 {
            lore_core::textfix::normalize_pages(&mut block_pages);
            let corrected: std::collections::HashMap<u32, String> = block_pages
                .into_iter()
                .map(|page_doc| {
                    let joined = page_doc
                        .blocks
                        .into_iter()
                        .map(|block| block.text.trim().to_string())
                        .filter(|text| !text.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    (page_doc.page, joined)
                })
                .collect();
            for (page, body) in &mut pages {
                if let Some(updated) = corrected.get(page)
                    && !updated.is_empty()
                {
                    *body = updated.clone();
                }
            }
        }
    }
    let printed_pages = crate::app::read_printed_pages(&base).map_err(|error| error.to_string())?;
    let structure = lore_core::read_structure(&lore_core::structure_path(&base))
        .map_err(|error| format!("structure.json: {error}"))?
        .unwrap_or_default();
    let page = first_content_page(&structure, &chunks, &pages);
    let mut figures = store.figures(id).map_err(|error| error.to_string())?;
    let saved = lore_core::read_figures(&base.join("figures.json"))
        .map_err(|error| format!("figures.json: {error}"))?;
    for figure in &mut figures {
        if let Some(saved) = saved
            .iter()
            .find(|saved| saved.figure_id == figure.figure_id)
        {
            *figure = saved.clone();
        }
    }
    let grade = lore_core::format_grades(&book.effective_grades());
    Ok(Detail {
        book_id: id,
        source_format: lore_core::SourceFormat::from_path(std::path::Path::new(&book.source_file))
            .map_err(|error| error.to_string())?,
        tab,
        pages,
        page,
        printed_pages,
        structure,
        detected_chapters,
        structure_save: false,
        stages: store.stages(id).map_err(|error| error.to_string())?,
        figures,
        summaries: lore_core::read_summaries(&base.join("summaries.json"))
            .map_err(|error| format!("summaries.json: {error}"))?,
        request_caption: None,
        request_summaries: None,
        request_rescue: None,
        figure_editing: false,
        figure_draft: String::new(),
        summary_editing: None,
        summary_draft: String::new(),
        summary_approve: None,
        summary_save: None,
        summary_restore: None,
        summary_restore_revision: None,
        title: book.title,
        subject: book.subject,
        grade,
        language: book.language,
        material_type: book.material_type,
        tags: book.tags,
        extractor: book.extractor,
        open_figure: None,
        editing: false,
    })
}

/// Summarise the chapters currently assigned to chunks, in page order.
pub(crate) fn detected_chapters(chunks: &[lore_core::Chunk]) -> Vec<crate::app::DetectedChapter> {
    let mut chapters: Vec<crate::app::DetectedChapter> = Vec::new();
    for chunk in chunks {
        let Some(title) = chunk
            .chapter
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
        else {
            continue;
        };
        let page = chunk
            .pages
            .split('-')
            .next()
            .and_then(|page| page.parse::<u32>().ok())
            .unwrap_or(0);
        let index = match chapters.iter().position(|entry| entry.title == title) {
            Some(index) => index,
            None => {
                chapters.push(crate::app::DetectedChapter {
                    title: title.to_string(),
                    start_page: page,
                    units: 0,
                    sections: Vec::new(),
                });
                chapters.len() - 1
            }
        };
        let entry = &mut chapters[index];
        if page > 0 && (entry.start_page == 0 || page < entry.start_page) {
            entry.start_page = page;
        }
        entry.units += 1;
        if let Some(section) = chunk
            .section
            .as_deref()
            .map(str::trim)
            .filter(|section| !section.is_empty())
            && !entry.sections.iter().any(|existing| existing == section)
        {
            entry.sections.push(section.to_string());
        }
    }
    chapters.sort_by_key(|entry| (entry.start_page, entry.title.to_lowercase()));
    chapters
}

fn first_content_page(
    structure: &lore_core::StructureFile,
    chunks: &[lore_core::Chunk],
    pages: &[(u32, String)],
) -> u32 {
    structure
        .chapters
        .first()
        .map(|chapter| chapter.start_page)
        .or_else(|| {
            chunks
                .iter()
                .filter(|chunk| chunk.chapter.is_some() && chunk.section.is_some())
                .filter_map(|chunk| chunk.pages.split('-').next()?.parse::<u32>().ok())
                .min()
        })
        .or_else(|| pages.first().map(|(page, _)| *page))
        .unwrap_or(1)
}

fn load_review(vault: &Vault, store: &Store) -> Result<ReviewOutput, String> {
    let mut output = ReviewOutput {
        items: Vec::new(),
        suggestions: Vec::new(),
        incomplete: Vec::new(),
        errors: Vec::new(),
    };
    match lore_core::read_proposals(vault) {
        Ok(proposals) => {
            for proposal in proposals {
                if proposal.status == "applying" {
                    output.incomplete.push(proposal.clone());
                }
                if proposal.status != "pending" {
                    continue;
                }
                output.suggestions.push(SuggestionItem {
                    kind: SuggestionKind::Proposal,
                    book_slug: proposal.target.clone(),
                    headline: format!("{} · {}", proposal.task, proposal.target),
                    detail: proposal.after.to_string(),
                    unit_id: String::new(),
                    node_id: String::new(),
                    proposal_id: proposal.id,
                    source: String::new(),
                });
            }
        }
        Err(error) => output.errors.push(format!("proposals.jsonl: {error}")),
    }
    for book in store.list_books().map_err(|error| error.to_string())? {
        let base = vault.book_dir(&book.slug);
        if !base.is_dir() {
            output
                .errors
                .push(format!("{}: material folder unavailable", book.title));
            continue;
        }
        match lore_core::read_figures(&base.join("figures.json")) {
            Ok(figures) => {
                for figure in figures {
                    if !figure.ai_generated || figure.reviewed {
                        continue;
                    }
                    let Some(caption) = figure.caption else {
                        continue;
                    };
                    output.items.push(ReviewItem {
                        kind: ReviewKind::Figure,
                        key: format!("figure:{}:{}", book.slug, figure.figure_id),
                        book_id: book.id,
                        book_title: book.title.clone(),
                        ref_id: figure.figure_id.clone(),
                        title: format!("Figure {}", figure.figure_id),
                        badge: "figure".into(),
                        pages: figure.page.to_string(),
                        order: figure.page,
                        text: caption,
                        draft: figure.ai_draft,
                        image: Some(base.join(figure.path)),
                    });
                }
            }
            Err(error) => output
                .errors
                .push(format!("{} / figures.json: {error}", book.title)),
        }
        match lore_core::read_summaries(&base.join("summaries.json")) {
            Ok(summaries) => {
                for row in summaries {
                    if !row.ai_generated || row.reviewed || row.text.trim().is_empty() {
                        continue;
                    }
                    output.items.push(ReviewItem {
                        kind: ReviewKind::Summary,
                        key: format!("summary:{}:{}", book.slug, row.id),
                        book_id: book.id,
                        book_title: book.title.clone(),
                        ref_id: row.id,
                        title: row.title,
                        badge: row.level,
                        order: row
                            .pages
                            .split('-')
                            .next()
                            .and_then(|page| page.parse().ok())
                            .unwrap_or(0),
                        pages: row.pages,
                        text: row.text,
                        draft: row.ai_draft,
                        image: None,
                    });
                }
            }
            Err(error) => output
                .errors
                .push(format!("{} / summaries.json: {error}", book.title)),
        }
        let media_assets = lore_core::media::image_assets(vault, &book).unwrap_or_default();
        match lore_core::read_media_descriptions(&lore_core::description_path(&base)) {
            Ok(descriptions) => {
                for (index, description) in descriptions.into_iter().enumerate() {
                    if description.reviewed || description.text.trim().is_empty() {
                        continue;
                    }
                    let asset = media_assets
                        .iter()
                        .find(|asset| asset.media_id == description.media_id);
                    let model = description
                        .model
                        .clone()
                        .unwrap_or_else(|| "manual".to_string());
                    output.items.push(ReviewItem {
                        kind: ReviewKind::MediaDescription,
                        key: format!("media:{}:{}", book.slug, description.media_id),
                        book_id: book.id,
                        book_title: book.title.clone(),
                        ref_id: description.media_id.clone(),
                        title: format!("Media description {}", description.media_id),
                        badge: format!("media · {model}"),
                        pages: asset
                            .map(|asset| asset.position.to_string())
                            .unwrap_or_default(),
                        order: asset
                            .map(|asset| 1000 + asset.position)
                            .unwrap_or(1000 + index as u32),
                        text: description.text,
                        draft: None,
                        image: asset
                            .filter(|asset| asset.available)
                            .map(|asset| base.join(&asset.path)),
                    });
                }
            }
            Err(error) => output
                .errors
                .push(format!("{} / media_descriptions.json: {error}", book.title)),
        }
        match lore_core::curriculum::read_tags(vault, &book.slug) {
            Ok(file) => {
                for suggestion in file
                    .suggestions
                    .into_iter()
                    .filter(|suggestion| suggestion.status == "suggested")
                {
                    let source = match suggestion.source.as_str() {
                        "rule" => "heading match",
                        "rule+embedding" => "heading + model evidence",
                        "embedding" => "model similarity candidate — review required",
                        _ => "inferred from text",
                    };
                    let mut detail = format!(
                        "{} section(s) · {} unit(s) · score {:.2} · {source} · node {} · {}",
                        suggestion.section_count.max(1),
                        suggestion.unit_count.max(1),
                        suggestion.score,
                        suggestion.node_id,
                        suggestion.section_key.replace('\u{1f}', " / ")
                    );
                    if let Some(score) = suggestion.semantic_score {
                        detail.push_str(&format!(
                            "\nModel: {} · cosine {:.3} (not a probability)",
                            suggestion.model.as_deref().unwrap_or("unknown"),
                            score
                        ));
                    }
                    if let Some(evidence) = suggestion.evidence.first() {
                        detail.push_str(&format!(
                            "\nCandidate passage: scan p.{} · {}",
                            evidence.pages, evidence.excerpt
                        ));
                    }
                    output.suggestions.push(SuggestionItem {
                        kind: SuggestionKind::Tag,
                        book_slug: book.slug.clone(),
                        headline: format!("{} · {}", suggestion.label, book.title),
                        detail,
                        unit_id: suggestion.unit_id,
                        node_id: suggestion.node_id,
                        proposal_id: String::new(),
                        source: suggestion.source,
                    });
                }
            }
            Err(error) => output
                .errors
                .push(format!("{} / curriculum_tags.json: {error}", book.title)),
        }
    }
    output.items.sort_by(|a, b| {
        a.book_title
            .to_lowercase()
            .cmp(&b.book_title.to_lowercase())
            .then(a.order.cmp(&b.order))
            .then(a.title.cmp(&b.title))
    });
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Vault, Store, i64) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = lore_core::Book::new("buch", "Buch", None, "Geschichte", Some(7), "de", "test");
        let id = store.upsert_book(&book).unwrap();
        std::fs::create_dir_all(vault.book_dir("buch")).unwrap();
        (dir, vault, store, id)
    }
    #[test]
    fn corrupt_review_files_are_reported_and_preserved() {
        let (_dir, vault, store, _) = fixture();
        for file in ["figures.json", "summaries.json", "curriculum_tags.json"] {
            std::fs::write(vault.book_dir("buch").join(file), b"broken").unwrap();
        }
        std::fs::write(lore_core::proposals_path(&vault), b"broken").unwrap();
        let review = load_review(&vault, &store).unwrap();
        assert_eq!(review.errors.len(), 4);
        assert!(review.items.is_empty());
        assert_eq!(
            std::fs::read(vault.book_dir("buch").join("summaries.json")).unwrap(),
            b"broken"
        );
    }
    #[test]
    fn structure_starts_german_material_at_its_first_chapter() {
        let structure = lore_core::StructureFile {
            schema_version: 1,
            chapters: vec![lore_core::ChapterBoundary {
                start_page: 7,
                title: "Der Absolutismus".into(),
                role: None,
            }],
            max_page: None,
        };
        assert_eq!(
            first_content_page(&structure, &[], &[(1, "cover".into())]),
            7
        );
    }
    #[test]
    fn detail_reports_corruption_instead_of_an_empty_material() {
        let (_dir, vault, store, id) = fixture();
        std::fs::write(vault.book_markdown("buch"), b"<!-- lore:page 1 -->\nText").unwrap();
        std::fs::write(vault.book_dir("buch").join("summaries.json"), b"broken").unwrap();
        assert!(load_detail(&vault, &store, id, DetailTab::Text).is_err());
    }
    #[test]
    fn detected_chapters_summarise_chunks_for_the_structure_tab() {
        let chunk = |chapter: Option<&str>, section: Option<&str>, pages: &str| lore_core::Chunk {
            chunk_id: format!("{chapter:?}-{section:?}-{pages}"),
            chapter: chapter.map(str::to_string),
            section: section.map(str::to_string),
            pages: pages.into(),
            kind: "explanation".into(),
            tokens: 10,
            text: "text".into(),
            text_hash: String::new(),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: String::new(),
            block_ids: Vec::new(),
        };
        let chapters = detected_chapters(&[
            chunk(Some("Kapitel 2"), Some("Abschnitt B"), "9"),
            chunk(Some("Kapitel 1"), Some("Abschnitt A"), "3-4"),
            chunk(Some("Kapitel 2"), Some("Abschnitt B"), "10"),
            chunk(Some("Kapitel 2"), Some("Abschnitt C"), "11"),
            chunk(None, None, "1"),
        ]);
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "Kapitel 1");
        assert_eq!(chapters[0].start_page, 3);
        assert_eq!(chapters[1].title, "Kapitel 2");
        assert_eq!(chapters[1].start_page, 9);
        assert_eq!(chapters[1].units, 3);
        assert_eq!(chapters[1].sections, ["Abschnitt B", "Abschnitt C"]);
    }

    #[test]
    fn health_inspection_does_not_write_reports() {
        let (_dir, vault, store, _) = fixture();
        drop(store);
        assert!(execute(&vault, Task::Health).is_ok());
        assert!(!vault.book_dir("buch").join("health.json").exists());
    }
}
