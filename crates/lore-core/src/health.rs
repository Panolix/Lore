//! Per-book extraction health report.
//!
//! The report is written next to the book as `health.json` and shown in the UI
//! and by `lore health`. It measures the things that make a knowledge base
//! untrustworthy: missing OCR, low OCR confidence, page and exercise gaps,
//! tiny or oversized units and truncated sentences.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::bookfile::read_book_file;
use crate::db::Store;
use crate::error::Result;
use crate::model::{BookStatus, now};
use crate::vault::{Vault, read_figures, read_summaries};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthIssue {
    /// Stable machine code, for example `ocr_low_confidence`.
    pub code: String,
    /// `high`, `medium` or `low`.
    pub severity: String,
    pub message: String,
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub pages: Vec<String>,
    #[serde(default)]
    pub units: Vec<String>,
    #[serde(default)]
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HealthMetrics {
    pub pages: usize,
    pub ocr_pages: usize,
    pub low_confidence_pages: usize,
    pub printed_pages_found: usize,
    pub landscape_pages: usize,
    pub chunks: usize,
    pub tiny_chunks: usize,
    pub oversized_chunks: usize,
    pub figures: usize,
    pub figures_without_caption: usize,
    pub summaries: usize,
    pub exercise_labels: usize,
    pub solution_links: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookHealth {
    pub schema_version: u32,
    pub book_slug: String,
    pub title: String,
    pub checked_at: String,
    pub pipeline_version: String,
    pub metrics: HealthMetrics,
    pub issues: Vec<HealthIssue>,
}

#[derive(Debug, Clone, Deserialize)]
struct PageLabel {
    page: u32,
    #[serde(default)]
    printed_page: Option<String>,
    #[serde(default)]
    chars: u64,
    #[serde(default)]
    needs_ocr: bool,
    /// A deliberately sparse chapter-divider page whose title came from the
    /// table of contents / layout opener detection.
    #[serde(default)]
    chapter_opener: bool,
    #[serde(default)]
    ocr: bool,
    #[serde(default)]
    has_text_layer: Option<bool>,
    #[serde(default)]
    ocr_confidence: Option<f64>,
    #[serde(default)]
    layout_fragmented: bool,
    #[serde(default)]
    formula_loss: bool,
    #[serde(default)]
    width: f64,
    #[serde(default)]
    height: f64,
}

const LOW_CONFIDENCE: f64 = 75.0;

pub fn check_book(vault: &Vault, store: &Store, slug: &str) -> Result<BookHealth> {
    let Some(book) = store.find_by_slug(slug)? else {
        return Err(crate::CoreError::msg(format!("no book with slug '{slug}'")));
    };
    let book_dir = vault.book_dir(slug);
    let format = crate::SourceFormat::from_path(std::path::Path::new(&book.source_file))?;
    let book_file = read_book_file(&book_dir)?
        .unwrap_or_else(|| crate::bookfile::BookFile::from_book(&book, env!("CARGO_PKG_VERSION")));

    // Do not diagnose a half-extracted book. Page, language and quality checks
    // only make sense once extraction has finished; before that they produce
    // alarming but meaningless warnings.
    if matches!(book.status, BookStatus::Pending | BookStatus::Working) {
        return Ok(BookHealth {
            schema_version: 1,
            book_slug: slug.to_string(),
            title: book_file.title,
            checked_at: now(),
            pipeline_version: env!("CARGO_PKG_VERSION").to_string(),
            metrics: HealthMetrics {
                pages: book.page_count as usize,
                chunks: book.chunk_count,
                ..Default::default()
            },
            issues: vec![HealthIssue {
                code: "extraction_in_progress".to_string(),
                severity: "low".to_string(),
                message:
                    "Extraction is in progress — page, language, and quality checks update once finished."
                        .to_string(),
                count: 1,
                pages: Vec::new(),
                units: Vec::new(),
                fix: None,
            }],
        });
    }

    let meta_json = read_meta_json(&book_dir)?;
    let labels = page_labels_from_meta(meta_json.as_ref())?;
    let ocr_language_missing = ocr_language_missing_details(meta_json.as_ref());
    let chunks = store.chunks(book.id)?;
    let figures = read_figures(&book_dir.join("figures.json"))?;
    let summaries = read_summaries(&book_dir.join("summaries.json"))?;

    if book.page_count == 0 && chunks.is_empty() {
        return Ok(BookHealth {
            schema_version: 1,
            book_slug: slug.to_string(),
            title: book_file.title,
            checked_at: now(),
            pipeline_version: env!("CARGO_PKG_VERSION").to_string(),
            metrics: HealthMetrics {
                pages: 0,
                chunks: 0,
                figures: figures.len(),
                summaries: summaries.len(),
                ..Default::default()
            },
            issues: vec![HealthIssue {
                code: "extraction_incomplete".to_string(),
                severity: "low".to_string(),
                message: "No pages or units extracted yet.".to_string(),
                count: 1,
                pages: Vec::new(),
                units: Vec::new(),
                fix: Some("Check the stage log in Jobs, then re-extract the material.".to_string()),
            }],
        });
    }

    let rescue_signatures = crate::rescue::page_signatures(&book_dir);
    let current_rescued_pages: HashSet<u32> = crate::rescue::read_rescues(&book_dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|rescue| {
            !rescue.text.trim().is_empty()
                && crate::rescue::rescue_is_current(rescue, &rescue_signatures)
        })
        .map(|rescue| rescue.page)
        .collect();

    let ocr_pages = labels.iter().filter(|label| label.ocr).count();
    let low: Vec<&PageLabel> = labels
        .iter()
        .filter(|label| {
            !label.chapter_opener
                && !current_rescued_pages.contains(&label.page)
                && label
                    .ocr_confidence
                    .is_some_and(|value| value < LOW_CONFIDENCE)
        })
        .collect();
    let needs_ocr: Vec<&PageLabel> = labels
        .iter()
        .filter(|label| {
            !label.chapter_opener
                && !current_rescued_pages.contains(&label.page)
                && (label.needs_ocr || label.chars < 40)
        })
        .collect();

    let mut issues = Vec::new();

    if ocr_pages > 0
        && let Some((requested, used)) = &ocr_language_missing
    {
        issues.push(HealthIssue {
            code: "ocr_language_missing".to_string(),
            severity: "high".to_string(),
            message: ocr_language_missing_message(requested, used),
            count: ocr_pages,
            pages: Vec::new(),
            units: Vec::new(),
            fix: Some(ocr_language_missing_fix(requested)),
        });
    }

    let landscape: Vec<&PageLabel> = labels
        .iter()
        .filter(|label| label.height > 0.0 && label.width > label.height * 1.25)
        .collect();
    // A landscape-format book (all or most pages wide) is intentional, not a
    // pair of two-page spreads. This also covers a one-page landscape range
    // extracted from a landscape source. Only mixed portrait books flag it.
    let landscape_is_format = landscape.len() * 2 >= labels.len();
    if format == crate::SourceFormat::Pdf && !landscape.is_empty() && !landscape_is_format {
        issues.push(HealthIssue {
            code: "possible_spreads".to_string(),
            severity: "low".to_string(),
            message: format!(
                "{} landscape page(s) may be two-page spreads; verify the crop",
                landscape.len()
            ),
            count: landscape.len(),
            pages: landscape
                .iter()
                .map(|label| label.page.to_string())
                .collect(),
            units: Vec::new(),
            fix: Some(
                "Split the spread before OCR, or confirm it is a single landscape page.".into(),
            ),
        });
    }

    if !needs_ocr.is_empty() {
        issues.push(HealthIssue {
            code: if format==crate::SourceFormat::Pdf {"needs_ocr"} else {"source_text_sparse"}.to_string(),
            severity: if format==crate::SourceFormat::Pdf {"high"} else {"low"}.to_string(),
            message: format!(
                "{} source position(s) have little text; these may be graphics, photos or blank content",
                needs_ocr.len()
            ),
            count: needs_ocr.len(),
            pages: needs_ocr
                .iter()
                .map(|label| label.page.to_string())
                .collect(),
            units: Vec::new(),
            fix: Some(if format==crate::SourceFormat::Pdf {
                "Check the scan and OCR language; photo and blank pages are expected to have no text."
            } else { "Inspect the original source and its embedded graphics; sparse text may be intentional." }.into()),
        });
    }

    if !low.is_empty() {
        issues.push(HealthIssue {
            code: "ocr_low_confidence".to_string(),
            severity: "medium".to_string(),
            message: format!(
                "{} OCR page(s) are below {LOW_CONFIDENCE:.0}% median confidence",
                low.len()
            ),
            count: low.len(),
            pages: low
                .iter()
                .map(|label| {
                    format!(
                        "{} ({:.0}%)",
                        label.page,
                        label.ocr_confidence.unwrap_or_default()
                    )
                })
                .collect(),
            units: Vec::new(),
            fix: Some(
                "Inspect the page in Library → Pages and use Repair page with vision on text pages, or re-extract at 300 dpi with the right language pack. Pages below 50% confidence are excluded from the search index."
                    .into(),
            ),
        });
    }

    let mut explained_fragmented =
        figure_explained_fragmented_pages(&book_dir, &labels, &figures, &book.material_type);
    explained_fragmented.extend(born_digital_fragmented_pages(&book_dir, &labels));
    let fragmented: Vec<String> = labels
        .iter()
        .filter(|label| {
            !label.chapter_opener
                && !current_rescued_pages.contains(&label.page)
                && label.layout_fragmented
                && !explained_fragmented.contains(&label.page)
        })
        .map(|label| label.page.to_string())
        .collect();
    if !fragmented.is_empty() {
        issues.push(HealthIssue {
            code: "layout_fragmented".to_string(),
            severity: "medium".to_string(),
            message: format!(
                "{} page(s) show fragmented or overlapping layout blocks (e.g. tilted cards)",
                fragmented.len()
            ),
            count: fragmented.len(),
            pages: fragmented,
            units: Vec::new(),
            fix: Some(
                "Run `lore rescue` (e.g. with a vision OCR model such as paddleocr-vl-1.6-q8) to recover clean reading order on those pages."
                    .into(),
            ),
        });
    }

    let formula_loss: Vec<String> = labels
        .iter()
        .filter(|label| {
            !label.chapter_opener
                && !current_rescued_pages.contains(&label.page)
                && label.formula_loss
        })
        .map(|label| label.page.to_string())
        .collect();
    if !formula_loss.is_empty() {
        issues.push(HealthIssue {
            code: "formula_loss".to_string(),
            severity: "medium".to_string(),
            message: format!(
                "{} page(s) contain math formulas that extraction likely dropped or garbled",
                formula_loss.len()
            ),
            count: formula_loss.len(),
            pages: formula_loss,
            units: Vec::new(),
            fix: Some(
                "Run `lore rescue --book <slug> --formula-loss` (or Repair page with vision in Library → Pages) to recover the missing formulas and values."
                    .into(),
            ),
        });
    }

    let order_suspect: Vec<String> = {
        let suspect_pages = crate::reading_order::suspect_pages(&book_dir);
        labels
            .iter()
            .filter(|label| {
                !label.chapter_opener
                    && !current_rescued_pages.contains(&label.page)
                    && suspect_pages.contains(&label.page)
            })
            .map(|label| label.page.to_string())
            .collect()
    };
    if !order_suspect.is_empty() {
        issues.push(HealthIssue {
            code: "reading_order".to_string(),
            severity: "medium".to_string(),
            message: format!(
                "{} page(s) had column-interleaved extraction order; chunking applies a geometric repair, and vision rescue can improve them further",
                order_suspect.len()
            ),
            count: order_suspect.len(),
            pages: order_suspect,
            units: Vec::new(),
            fix: Some(
                "The text is reordered geometrically at chunk time. Run `lore rescue --book <slug>` (or Repair page with vision in Library → Pages) for a vision transcription where the layout is still garbled."
                    .into(),
            ),
        });
    }

    let mut printed_numbers: Vec<(String, u32)> = labels
        .iter()
        .filter_map(|label| {
            let printed = label.printed_page.as_ref()?;
            let number = printed.parse::<u32>().ok()?;
            Some((printed.clone(), number))
        })
        .collect();
    printed_numbers.sort_by_key(|(_, number)| *number);
    let printed_coverage = if labels.is_empty() {
        0.0
    } else {
        printed_numbers.len() as f32 / labels.len() as f32
    };
    // A landscape spread carries two printed pages, so consecutive scan pages
    // legitimately advance by two page numbers.
    let printed_gaps = numeric_gaps_with_step(
        printed_numbers.iter().map(|(_, number)| *number).collect(),
        if landscape_is_format { 2 } else { 1 },
    );
    if format == crate::SourceFormat::Pdf && !labels.is_empty() && printed_coverage < 0.8 {
        issues.push(HealthIssue {
            code: "printed_pages_incomplete".to_string(),
            severity: "low".to_string(),
            message: format!(
                "printed page numbers were found on {:.0}% of pages; citations fall back to scan pages",
                printed_coverage * 100.0
            ),
            count: labels.len().saturating_sub(printed_numbers.len()),
            pages: Vec::new(),
            units: Vec::new(),
            fix: Some("Set a page-number offset or improve the margin OCR.".into()),
        });
    } else if format == crate::SourceFormat::Pdf && !printed_gaps.is_empty() {
        issues.push(HealthIssue {
            code: "printed_page_gaps".to_string(),
            severity: "medium".to_string(),
            message: format!(
                "printed page numbers jump at {} place(s); the offset or a page may be wrong",
                printed_gaps.len()
            ),
            count: printed_gaps.len(),
            pages: printed_gaps
                .iter()
                .map(|(a, b)| format!("{a}->{b}"))
                .collect(),
            units: Vec::new(),
            fix: Some("Check the page-number offset and missing pages.".into()),
        });
    }
    let mut seen_printed = HashSet::new();
    let duplicate_printed: Vec<String> = printed_numbers
        .iter()
        .filter_map(|(printed, _)| {
            if seen_printed.insert(printed.clone()) {
                None
            } else {
                Some(printed.clone())
            }
        })
        .collect();
    if !duplicate_printed.is_empty() {
        issues.push(HealthIssue {
            code: "duplicate_printed_pages".to_string(),
            severity: "medium".to_string(),
            message: format!(
                "{} printed page number(s) appear more than once",
                duplicate_printed.len()
            ),
            count: duplicate_printed.len(),
            pages: duplicate_printed,
            units: Vec::new(),
            fix: Some("Check whether the scan contains spreads or repeated pages.".into()),
        });
    }

    let mut exercise_labels: HashMap<String, Vec<String>> = HashMap::new();
    for chunk in &chunks {
        if let Some(label) = &chunk.exercise_label {
            exercise_labels
                .entry(label.clone())
                .or_default()
                .push(chunk.chunk_id.clone());
        }
    }
    let label_gaps = label_gaps(exercise_labels.keys().cloned().collect());
    if !label_gaps.is_empty() {
        issues.push(HealthIssue {
            code: "exercise_gaps".to_string(),
            severity: "medium".to_string(),
            message: format!("{} exercise number gap(s) were found", label_gaps.len()),
            count: label_gaps.len(),
            pages: label_gaps,
            units: Vec::new(),
            fix: Some("Check exercise detection and the source pages around the gap.".into()),
        });
    }
    let duplicate_labels: Vec<String> = exercise_labels
        .iter()
        .filter(|(_, units)| units.len() > 1)
        .map(|(label, _)| label.clone())
        .collect();
    if !duplicate_labels.is_empty() {
        issues.push(HealthIssue {
            code: "duplicate_exercise_labels".to_string(),
            severity: "low".to_string(),
            message: format!(
                "{} exercise label(s) appear more than once; solution links take the first",
                duplicate_labels.len()
            ),
            count: duplicate_labels.len(),
            pages: Vec::new(),
            units: duplicate_labels,
            fix: Some("Confirm the duplicates are real, then merge or correct them.".into()),
        });
    }

    let mut answer_key_label_mismatches: Vec<String> = Vec::new();
    let mut answer_key_companions: Vec<String> = Vec::new();
    for relation in crate::relations::related_materials(store, &book)? {
        let Some(other_book) = store.find_by_slug(&relation.book_slug)? else {
            continue;
        };
        let other_chunks = store.chunks(other_book.id)?;
        let mut own_labels: Vec<String> = chunks
            .iter()
            .filter_map(|chunk| chunk.exercise_label.clone())
            .collect();
        let mut other_labels: Vec<String> = other_chunks
            .iter()
            .filter_map(|chunk| chunk.exercise_label.clone())
            .collect();
        if own_labels.is_empty() && other_labels.is_empty() {
            continue;
        }
        own_labels.sort();
        other_labels.sort();
        own_labels.dedup();
        other_labels.dedup();
        let mut diff: Vec<String> = own_labels
            .iter()
            .filter(|label| !other_labels.contains(label))
            .chain(
                other_labels
                    .iter()
                    .filter(|label| !own_labels.contains(label)),
            )
            .cloned()
            .collect();
        diff.sort();
        if !diff.is_empty() {
            answer_key_companions.push(format!(
                "{} ({} vs {} labelled units)",
                other_book.title,
                own_labels.len(),
                other_labels.len()
            ));
            answer_key_label_mismatches.extend(diff);
        }
    }
    answer_key_label_mismatches.sort();
    answer_key_label_mismatches.dedup();
    if !answer_key_label_mismatches.is_empty() {
        issues.push(HealthIssue {
            code: "answer_key_label_mismatch".to_string(),
            severity: "low".to_string(),
            message: format!(
                "Exercise labels differ from related answer key(s) {}: {} unmatched label(s)",
                answer_key_companions.join(", "),
                answer_key_label_mismatches.len()
            ),
            count: answer_key_label_mismatches.len(),
            pages: Vec::new(),
            units: answer_key_label_mismatches,
            fix: Some(
                "Compare the worksheet and answer key around the listed labels; check task splitting or missing exercises."
                    .into(),
            ),
        });
    }

    let tiny: Vec<String> = chunks
        .iter()
        .filter(|chunk| is_tiny_fragment(chunk))
        .map(|chunk| chunk.chunk_id.clone())
        .collect();
    if !tiny.is_empty() {
        issues.push(HealthIssue {
            code: "tiny_units".to_string(),
            severity: "low".to_string(),
            message: format!("{} unit(s) are shorter than 15 tokens", tiny.len()),
            count: tiny.len(),
            pages: Vec::new(),
            units: tiny,
            fix: Some("Merge them with the next section or correct the block split.".into()),
        });
    }

    let oversized: Vec<String> = chunks
        .iter()
        .filter(|chunk| chunk.tokens > 1_500)
        .map(|chunk| chunk.chunk_id.clone())
        .collect();
    if !oversized.is_empty() {
        issues.push(HealthIssue {
            code: "oversized_units".to_string(),
            severity: "low".to_string(),
            message: format!("{} unit(s) exceed 1,500 tokens", oversized.len()),
            count: oversized.len(),
            pages: Vec::new(),
            units: oversized,
            fix: Some("Lower the chunk target or add stronger headings.".into()),
        });
    }

    let ocr_page_numbers: HashSet<u32> = labels
        .iter()
        .filter(|label| label.ocr)
        .map(|label| label.page)
        .collect();
    let truncated: Vec<String> = chunks
        .iter()
        .filter(|chunk| {
            // Markdown tables end with '|' and OCR line breaks routinely cut
            // sentences; neither is reliable enough to report as truncated.
            if chunk.kind == "table" || chunk_overlaps_ocr(chunk, &ocr_page_numbers) {
                return false;
            }
            let text = chunk.text.trim_end();
            text.chars().count() > 80
                && !matches!(
                    text.chars().last(),
                    Some('.' | '!' | '?' | ':' | ';' | '"' | '”' | '“' | '’' | '»' | ')' | ']')
                )
        })
        .map(|chunk| chunk.chunk_id.clone())
        .collect();
    if !truncated.is_empty() {
        issues.push(HealthIssue {
            code: "units_end_mid_sentence".to_string(),
            severity: "low".to_string(),
            message: format!("{} unit(s) end mid-sentence", truncated.len()),
            count: truncated.len(),
            pages: Vec::new(),
            units: truncated,
            fix: Some("Inspect the page boundary or extraction block.".into()),
        });
    }

    // Figure descriptions are opt-in (they need a vision model), so missing
    // captions stay a metric, not a health issue. The Figures tab explains how
    // to generate them.

    if book.language.trim().is_empty() {
        issues.push(HealthIssue {
            code: "language_missing".to_string(),
            severity: "low".to_string(),
            message: "the book has no language code".to_string(),
            count: 1,
            pages: Vec::new(),
            units: Vec::new(),
            fix: Some("Set the language in the material metadata.".into()),
        });
    }

    let duplicate_ids = duplicate_ids(&vault.book_dir(slug).join("chunks.jsonl"));
    if !duplicate_ids.is_empty() {
        issues.push(HealthIssue {
            code: "duplicate_unit_ids".to_string(),
            severity: "high".to_string(),
            message: format!(
                "{} duplicate unit id(s) in chunks.jsonl",
                duplicate_ids.len()
            ),
            count: duplicate_ids.len(),
            pages: Vec::new(),
            units: duplicate_ids,
            fix: Some("Rechunk the book; ids are content-addressed and must be unique.".into()),
        });
    }

    let scanner_flags = read_scanner_sidecar_flags(&book_dir);
    let glared_pages: Vec<String> = scanner_flags
        .into_iter()
        .filter(|(page, flags)| {
            *page > 0
                && !current_rescued_pages.contains(page)
                && flags.iter().any(|flag| flag == "glare_clipped")
        })
        .map(|(page, _)| page.to_string())
        .collect();
    let mut glared_pages = glared_pages;
    glared_pages.sort_by_key(|p| p.parse::<u32>().unwrap_or(0));
    glared_pages.dedup();
    if !glared_pages.is_empty() {
        issues.push(HealthIssue {
            code: "scanner_glare_clipped".to_string(),
            severity: "medium".to_string(),
            message: format!(
                "{} page(s) flagged with clipped glare by Textbook Scanner",
                glared_pages.len()
            ),
            count: glared_pages.len(),
            pages: glared_pages,
            units: Vec::new(),
            fix: Some("Run `lore rescue` to transcribe glared pages with a vision model.".into()),
        });
    }

    let metrics = HealthMetrics {
        pages: book.page_count as usize,
        ocr_pages,
        low_confidence_pages: low.len(),
        printed_pages_found: printed_numbers.len(),
        landscape_pages: landscape.len(),
        chunks: chunks.len(),
        tiny_chunks: tiny_count(&chunks),
        oversized_chunks: oversized_count(&chunks),
        figures: figures.len(),
        figures_without_caption: uncaptioned_count(&figures),
        summaries: summaries.len(),
        exercise_labels: exercise_labels.len(),
        solution_links: chunks
            .iter()
            .filter(|chunk| chunk.solution_unit_id.is_some())
            .count(),
    };

    Ok(BookHealth {
        schema_version: 1,
        book_slug: slug.to_string(),
        title: book_file.title,
        checked_at: now(),
        pipeline_version: chunks
            .iter()
            .find_map(|chunk| {
                (!chunk.pipeline_version.is_empty()).then(|| chunk.pipeline_version.clone())
            })
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string()),
        metrics,
        issues,
    })
}

pub fn check_all(vault: &Vault, store: &Store) -> Result<Vec<BookHealth>> {
    let mut reports = Vec::new();
    for book in store.list_books()? {
        reports.push(check_book(vault, store, &book.slug)?);
    }
    Ok(reports)
}

pub fn write_health(vault: &Vault, health: &BookHealth) -> Result<PathBuf> {
    let path = vault.book_dir(&health.book_slug).join("health.json");
    crate::fsutil::write_json_atomic(&path, health)?;
    Ok(path)
}

/// Page numbers whose OCR confidence is below `threshold`. The chunker uses
/// this to keep known-garbage OCR pages out of search and agent output.
pub fn low_confidence_page_numbers(
    book_dir: &std::path::Path,
    threshold: f64,
) -> Result<HashSet<u32>> {
    Ok(read_page_labels(book_dir)?
        .into_iter()
        .filter(|label| {
            !label.chapter_opener
                && label
                    .ocr_confidence
                    .is_some_and(|confidence| confidence < threshold)
        })
        .map(|label| label.page)
        .collect())
}

#[derive(Debug, Deserialize)]
struct LayoutBlock {
    page: u32,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    bbox: Vec<f64>,
}

fn layout_blocks_by_page(book_dir: &Path) -> HashMap<u32, Vec<LayoutBlock>> {
    let Some(path) = [
        book_dir.join("blocks.jsonl"),
        book_dir.join("source-blocks.jsonl"),
    ]
    .into_iter()
    .find(|path| path.is_file()) else {
        return HashMap::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    let mut pages: HashMap<u32, Vec<LayoutBlock>> = HashMap::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(block) = serde_json::from_str::<LayoutBlock>(line) {
            pages.entry(block.page).or_default().push(block);
        }
    }
    pages
}

fn layout_rect(block: &LayoutBlock) -> Option<[f64; 4]> {
    if block.bbox.len() != 4 || block.bbox.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let rect = [block.bbox[0], block.bbox[1], block.bbox[2], block.bbox[3]];
    (rect[2] > rect[0] && rect[3] > rect[1]).then_some(rect)
}

/// True when figure-interior short blocks explain a page's fragmented-layout
/// flag. The remaining blocks must neither overlap/segment like a broken text
/// layer nor contain multiple glued-token signals.
fn figure_explained_fragmented_page(
    blocks: &[LayoutBlock],
    figure_bboxes: &[[f64; 4]],
    page_width: f64,
    page_height: f64,
    material_type: &str,
) -> bool {
    if blocks.len() < 2 {
        return false;
    }
    // Some extraction labels (map names, diagram pointers) have a zero-height
    // or zero-width bbox. They still have a usable center for figure proximity,
    // so do not reject the whole page just because one label is degenerate.
    let raw_rect = |block: &LayoutBlock| -> Option<[f64; 4]> {
        (block.bbox.len() == 4
            && block.bbox.iter().all(|value| value.is_finite())
            && block.bbox[2] >= block.bbox[0]
            && block.bbox[3] >= block.bbox[1])
            .then_some([block.bbox[0], block.bbox[1], block.bbox[2], block.bbox[3]])
    };
    let near_figure = |rect: &[f64; 4]| -> bool {
        let cx = (rect[0] + rect[2]) / 2.0;
        let cy = (rect[1] + rect[3]) / 2.0;
        let area = (rect[2] - rect[0]) * (rect[3] - rect[1]);
        figure_bboxes.iter().any(|figure| {
            let margin = 16.0;
            if cx >= figure[0] - margin
                && cx <= figure[2] + margin
                && cy >= figure[1] - margin
                && cy <= figure[3] + margin
            {
                return true;
            }
            let overlap_w = (rect[2].min(figure[2]) - rect[0].max(figure[0])).max(0.0);
            let overlap_h = (rect[3].min(figure[3]) - rect[1].max(figure[1])).max(0.0);
            area > 0.0 && overlap_w * overlap_h >= 0.6 * area
        })
    };
    let remaining: Vec<&LayoutBlock> = blocks
        .iter()
        .filter(|block| {
            if block.kind == "table" {
                return false;
            }
            match raw_rect(block) {
                Some(rect) => !near_figure(&rect),
                None => true,
            }
        })
        .collect();
    if remaining.is_empty() {
        return true;
    }
    // A page made almost entirely of figure-proximate blocks (e.g. boxed
    // method posters) has no trustworthy prose remainder to certify it.
    let non_empty = remaining
        .iter()
        .filter(|block| !block.text.trim().is_empty())
        .count();
    let remaining_chars: usize = remaining
        .iter()
        .map(|block| block.text.trim().chars().count())
        .sum();
    let figure_area: f64 = figure_bboxes
        .iter()
        .map(|rect| ((rect[2] - rect[0]).max(0.0)) * ((rect[3] - rect[1]).max(0.0)))
        .sum();
    let page_area = page_width.max(1.0) * page_height.max(1.0);
    let figure_heavy = figure_area / page_area >= 0.40;
    if figure_heavy
        && blocks.len() >= 50
        && remaining.len() * 10 < blocks.len()
        && remaining_chars < 500
    {
        return false;
    }
    if non_empty >= 2 && layout_fragmented_blocks(&remaining, material_type) {
        return false;
    }
    let mut glued: HashSet<String> = HashSet::new();
    for block in &remaining {
        for token in block.text.split(|ch: char| !ch.is_alphanumeric()) {
            if token.chars().count() < 5
                || crate::textfix::normalize_fused_function_words(token) != token
            {
                continue;
            }
            let mut chars = token.chars();
            let mut previous_lower = false;
            let mut internal_cap = false;
            for ch in chars.by_ref() {
                if ch.is_uppercase() && previous_lower {
                    internal_cap = true;
                    break;
                }
                previous_lower = ch.is_lowercase();
            }
            if internal_cap
                && !matches!(
                    token,
                    "UdSSR"
                        | "KPdSU"
                        | "McCarthy"
                        | "McDonald"
                        | "McKinley"
                        | "PowerPoint"
                        | "YouTube"
                        | "InDesign"
                        | "InCopy"
                        | "InVision"
                )
            {
                glued.insert(token.to_string());
            }
        }
    }
    // Larger prose remainders can contain an occasional real brand/campaign
    // compound without meaning the OCR text layer is broken; keep a bounded
    // proportional allowance instead of a flat one-token limit.
    glued.len() <= 1 + remaining_chars / 1200
}

fn layout_fragmented_blocks(blocks: &[&LayoutBlock], material_type: &str) -> bool {
    let mut texts: Vec<&str> = blocks
        .iter()
        .map(|block| block.text.trim())
        .filter(|text| !text.is_empty())
        .collect();
    if texts.len() < 6 {
        return false;
    }
    texts.sort_unstable_by_key(|text| text.chars().count());
    let median = texts[texts.len() / 2].chars().count();
    let relaxed = matches!(
        material_type.trim().to_ascii_lowercase().as_str(),
        "worksheet" | "workbook" | "answer-key" | "handout"
    );
    if (relaxed && texts.len() >= 80 && median < 35)
        || (!relaxed && texts.len() >= 35 && median < 55)
    {
        let fragments = texts
            .iter()
            .filter(|text| text.starts_with(|ch: char| ch.is_lowercase()) || text.ends_with('-'))
            .count();
        if (relaxed && fragments >= 20) || (!relaxed && fragments >= 10) {
            return true;
        }
    }
    let rects: Vec<[f64; 4]> = blocks
        .iter()
        .filter_map(|block| layout_rect(block))
        .collect();
    let mut overlap_pairs = 0usize;
    for index in 0..rects.len() {
        let a = rects[index];
        let a_area = (a[2] - a[0]) * (a[3] - a[1]);
        for other in &rects[index + 1..] {
            let overlap_w = (a[2].min(other[2]) - a[0].max(other[0])).max(0.0);
            let overlap_h = (a[3].min(other[3]) - a[1].max(other[1])).max(0.0);
            let other_area = (other[2] - other[0]) * (other[3] - other[1]);
            // A large paragraph box grazing small task boxes in the adjacent
            // column is normal extraction geometry, not text-layer collision.
            let smaller = a_area.min(other_area).max(1e-9);
            let larger = a_area.max(other_area);
            if larger / smaller > 4.0 {
                continue;
            }
            if overlap_w > 0.0 && overlap_h > 0.0 && (overlap_w * overlap_h) / smaller > 0.35 {
                overlap_pairs += 1;
                if overlap_pairs >= 4 {
                    return true;
                }
            }
        }
    }
    false
}

fn is_private_use_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD
    )
}

fn suspicious_glued_token(token: &str) -> bool {
    if token.chars().count() < 5 || crate::textfix::normalize_fused_function_words(token) != token {
        return false;
    }
    let mut previous_lower = false;
    for ch in token.chars() {
        if ch.is_uppercase() && previous_lower {
            return !matches!(
                token,
                "UdSSR"
                    | "KPdSU"
                    | "McCarthy"
                    | "McDonald"
                    | "McKinley"
                    | "PowerPoint"
                    | "YouTube"
                    | "InDesign"
                    | "InCopy"
                    | "InVision"
            );
        }
        previous_lower = ch.is_lowercase();
    }
    false
}

fn label_is_born_digital(label: &PageLabel) -> bool {
    match label.has_text_layer {
        Some(has_text_layer) => has_text_layer && !label.ocr,
        // Older meta.json files do not carry `has_text_layer`; a page with no
        // OCR pass and no OCR confidence came from the PDF text layer.
        None => !label.ocr && label.ocr_confidence.is_none(),
    }
}

fn born_digital_encoding_healthy(blocks: &[LayoutBlock]) -> bool {
    let mut chars = 0usize;
    let mut glued: HashSet<String> = HashSet::new();
    for block in blocks {
        let text = block.text.trim();
        if text.is_empty() {
            continue;
        }
        if text.contains("(cid:") || text.contains("(CID:") {
            return false;
        }
        for ch in text.chars() {
            if ch == '\u{FFFD}' || is_private_use_char(ch) {
                return false;
            }
            chars += 1;
        }
        for token in text.split(|ch: char| !ch.is_alphanumeric()) {
            if suspicious_glued_token(token) {
                glued.insert(token.to_string());
            }
        }
    }
    if chars == 0 {
        return false;
    }
    glued.len() <= 1 + chars / 1200
}

/// Clean born-digital pages with a healthy text layer and ordered columns must
/// not be sent to vision rescue just because worksheets produce many short
/// task blocks that trip the OCR fragmentation heuristic.
fn born_digital_fragmented_pages(book_dir: &Path, labels: &[PageLabel]) -> HashSet<u32> {
    let flagged: Vec<&PageLabel> = labels
        .iter()
        .filter(|label| label.layout_fragmented && !label.chapter_opener)
        .collect();
    if flagged.is_empty() {
        return HashSet::new();
    }
    let suspect = crate::reading_order::suspect_pages(book_dir);
    let blocks_by_page = layout_blocks_by_page(book_dir);
    let mut explained = HashSet::new();
    for label in flagged {
        if !label_is_born_digital(label) || suspect.contains(&label.page) {
            continue;
        }
        let Some(blocks) = blocks_by_page.get(&label.page) else {
            continue;
        };
        if born_digital_encoding_healthy(blocks) {
            explained.insert(label.page);
        }
    }
    explained
}

fn figure_explained_fragmented_pages(
    book_dir: &Path,
    labels: &[PageLabel],
    figures: &[crate::FigureRow],
    material_type: &str,
) -> HashSet<u32> {
    let flagged: Vec<u32> = labels
        .iter()
        .filter(|label| label.layout_fragmented && !label.chapter_opener)
        .map(|label| label.page)
        .collect();
    if flagged.is_empty() {
        return HashSet::new();
    }
    let blocks_by_page = layout_blocks_by_page(book_dir);
    let mut figure_boxes: HashMap<u32, Vec<[f64; 4]>> = HashMap::new();
    for figure in figures {
        let Some(bbox) = figure.provenance.bbox.as_ref() else {
            continue;
        };
        if bbox.len() != 4 || bbox.iter().any(|value| !value.is_finite()) {
            continue;
        }
        let rect = [bbox[0], bbox[1], bbox[2], bbox[3]];
        if rect[2] > rect[0] && rect[3] > rect[1] {
            figure_boxes.entry(figure.page).or_default().push(rect);
        }
    }
    let mut explained = HashSet::new();
    let dimensions: HashMap<u32, (f64, f64)> = labels
        .iter()
        .map(|label| (label.page, (label.width, label.height)))
        .collect();
    for page in flagged {
        let Some(blocks) = blocks_by_page.get(&page) else {
            continue;
        };
        let boxes = figure_boxes.get(&page).map(Vec::as_slice).unwrap_or(&[]);
        let (width, height) = dimensions.get(&page).copied().unwrap_or((0.0, 0.0));
        if !boxes.is_empty()
            && figure_explained_fragmented_page(blocks, boxes, width, height, material_type)
        {
            explained.insert(page);
        }
    }
    explained
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RescueCandidate {
    pub page: u32,
    pub reasons: Vec<String>,
}

/// Pages worth sending to a vision model together with exact reason codes
/// (`needs_ocr`, `sparse_text`, `layout_fragmented`, `reading_order`,
/// `low_confidence`) so the Health UI and CLI rescue can explain why each page
/// was flagged.
pub fn rescue_candidate_report(
    book_dir: &std::path::Path,
    threshold: f64,
) -> Result<Vec<RescueCandidate>> {
    rescue_candidate_report_with_options(book_dir, threshold, false)
}

/// Like [`rescue_candidate_report`], optionally including pages whose formulas
/// were likely lost during extraction (`formula_loss`). This is opt-in so the
/// default rescue candidate set stays unchanged unless formula rescue is asked
/// for explicitly.
pub fn rescue_candidate_report_with_options(
    book_dir: &std::path::Path,
    threshold: f64,
    include_formula_loss: bool,
) -> Result<Vec<RescueCandidate>> {
    let mut by_page: std::collections::BTreeMap<u32, Vec<String>> =
        std::collections::BTreeMap::new();
    let mut chapter_openers = HashSet::new();
    let labels = read_page_labels(book_dir)?;
    let figures = crate::read_figures(&book_dir.join("figures.json")).unwrap_or_default();
    let material_type = read_book_file(book_dir)
        .ok()
        .flatten()
        .map(|book_file| book_file.material_type)
        .unwrap_or_default();
    let mut explained_fragmented =
        figure_explained_fragmented_pages(book_dir, &labels, &figures, &material_type);
    explained_fragmented.extend(born_digital_fragmented_pages(book_dir, &labels));
    for label in labels {
        if label.chapter_opener {
            chapter_openers.insert(label.page);
            continue;
        }
        let mut reasons = Vec::new();
        if label.needs_ocr {
            reasons.push("needs_ocr".to_string());
        }
        if label.chars < 40 {
            reasons.push("sparse_text".to_string());
        }
        if label.layout_fragmented && !explained_fragmented.contains(&label.page) {
            reasons.push("layout_fragmented".to_string());
        }
        if include_formula_loss && label.formula_loss {
            reasons.push("formula_loss".to_string());
        }
        if label
            .ocr_confidence
            .is_some_and(|confidence| confidence < threshold)
        {
            reasons.push("low_confidence".to_string());
        }
        if !reasons.is_empty() {
            by_page
                .entry(label.page)
                .and_modify(|existing| {
                    for r in &reasons {
                        if !existing.contains(r) {
                            existing.push(r.clone());
                        }
                    }
                })
                .or_insert(reasons);
        }
    }
    for page in crate::reading_order::suspect_pages(book_dir) {
        if chapter_openers.contains(&page) {
            continue;
        }
        by_page
            .entry(page)
            .and_modify(|existing| {
                if !existing.iter().any(|reason| reason == "reading_order") {
                    existing.push("reading_order".to_string());
                }
            })
            .or_insert_with(|| vec!["reading_order".to_string()]);
    }
    // Merge optional Textbook Scanner handoff flags (glare/edge warnings) when
    // `scanner-sidecar.json` is present alongside the extracted book files.
    for (page, flag_reasons) in read_scanner_sidecar_flags(book_dir) {
        if chapter_openers.contains(&page) {
            continue;
        }
        by_page
            .entry(page)
            .and_modify(|existing| {
                for r in &flag_reasons {
                    if !existing.contains(r) {
                        existing.push(r.clone());
                    }
                }
            })
            .or_insert(flag_reasons);
    }
    Ok(by_page
        .into_iter()
        .map(|(page, reasons)| RescueCandidate { page, reasons })
        .collect())
}

fn read_scanner_sidecar_flags(book_dir: &std::path::Path) -> Vec<(u32, Vec<String>)> {
    let path = book_dir.join("scanner-sidecar.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(crate::fsutil::strip_bom(&raw)) else {
        return Vec::new();
    };
    let Some(pages) = val.get("pages").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in pages {
        let Some(page) = item
            .get("pdf_page")
            .and_then(serde_json::Value::as_u64)
            .filter(|page| *page > 0)
        else {
            continue;
        };
        let Some(flags) = item.get("flags").and_then(serde_json::Value::as_array) else {
            continue;
        };
        let mut reasons = Vec::new();
        for flag in flags.iter().filter_map(serde_json::Value::as_str) {
            match flag {
                "glare_clipped" => reasons.push("scanner_glare_clipped".to_string()),
                "glare_detected" => reasons.push("scanner_glare_detected".to_string()),
                "low_edge_confidence" => reasons.push("scanner_low_edge_confidence".to_string()),
                _ => {}
            }
        }
        if !reasons.is_empty() {
            out.push((page as u32, reasons));
        }
    }
    out
}

/// Pages worth sending to a vision model: low OCR confidence, or almost no
/// text despite being a rendered page. These are the pages that would otherwise
/// be dropped from the index.
pub fn rescue_candidate_pages(book_dir: &std::path::Path, threshold: f64) -> Result<Vec<u32>> {
    Ok(rescue_candidate_report(book_dir, threshold)?
        .into_iter()
        .map(|item| item.page)
        .collect())
}

fn read_meta_json(book_dir: &std::path::Path) -> Result<Option<serde_json::Value>> {
    let path = book_dir.join("meta.json");
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)?;
    Ok(Some(serde_json::from_str(crate::fsutil::strip_bom(&text))?))
}

fn page_labels_from_meta(meta: Option<&serde_json::Value>) -> Result<Vec<PageLabel>> {
    match meta.and_then(|value| value.get("page_labels")) {
        Some(labels) => Ok(serde_json::from_value(labels.clone())?),
        None => Ok(Vec::new()),
    }
}

/// Older extraction outputs have no field, so only an explicit `false` counts.
fn ocr_language_missing_from_meta(meta: Option<&serde_json::Value>) -> bool {
    meta.and_then(|value| value.get("ocr_language_available"))
        .and_then(|value| value.as_bool())
        == Some(false)
}

fn meta_language_field(meta: Option<&serde_json::Value>, key: &str) -> Option<String> {
    meta.and_then(|value| value.get(key))
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Return `(requested, used)` OCR language codes when OCR fell back because
/// the requested Tesseract pack was unavailable. Older meta files without
/// `ocr_language_requested` assume the bilingual default requested the missing
/// pack and report the recorded `ocr_language` as the fallback.
fn ocr_language_missing_details(meta: Option<&serde_json::Value>) -> Option<(String, String)> {
    if !ocr_language_missing_from_meta(meta) {
        return None;
    }
    let requested = meta_language_field(meta, "ocr_language_requested")
        .unwrap_or_else(|| "deu+eng".to_string());
    let used = meta_language_field(meta, "ocr_language").unwrap_or_else(|| requested.clone());
    Some((requested, used))
}

fn ocr_language_label(code: &str) -> String {
    match code.to_ascii_lowercase().as_str() {
        "deu+eng" => "German + English (deu+eng)".to_string(),
        "deu" => "German (deu)".to_string(),
        "eng" => "English (eng)".to_string(),
        _ => code.to_string(),
    }
}

fn ocr_language_missing_message(requested: &str, used: &str) -> String {
    let requested_label = ocr_language_label(requested);
    if requested.eq_ignore_ascii_case(used) {
        format!(
            "OCR ran without the requested {requested_label} language pack; characters may be misrecognized"
        )
    } else {
        format!(
            "OCR ran without the requested {requested_label} language pack and fell back to '{used}'; characters may be misrecognized"
        )
    }
}

fn ocr_language_missing_fix(requested: &str) -> String {
    let hint = if requested.eq_ignore_ascii_case("eng") {
        "Install the English Tesseract language pack"
    } else if requested.to_ascii_lowercase().contains("deu") {
        "Install the German Tesseract language pack (scripts/fetch-tessdata.ps1 on Windows, scripts/fetch-tessdata.sh on macOS/Linux); add any other requested packs from tessdata_fast"
    } else {
        "Install the requested Tesseract language pack from tessdata_fast"
    };
    format!("{hint}, then re-add the book with --force.")
}

fn read_page_labels(book_dir: &std::path::Path) -> Result<Vec<PageLabel>> {
    page_labels_from_meta(read_meta_json(book_dir)?.as_ref())
}

#[cfg(test)]
fn read_ocr_language_missing(book_dir: &std::path::Path) -> bool {
    read_meta_json(book_dir)
        .ok()
        .is_some_and(|meta| ocr_language_missing_from_meta(meta.as_ref()))
}

fn chunk_overlaps_ocr(chunk: &crate::chunk::Chunk, ocr_pages: &HashSet<u32>) -> bool {
    if ocr_pages.is_empty() {
        return false;
    }
    let start = chunk
        .pages
        .split(['-', '–', '—'])
        .next()
        .and_then(|page| page.trim().parse().ok());
    let end = chunk
        .pages
        .rsplit(['-', '–', '—'])
        .next()
        .and_then(|page| page.trim().parse().ok());
    match (start, end) {
        (Some(start), Some(end)) => (start..=end).any(|page| ocr_pages.contains(&page)),
        _ => false,
    }
}

fn numeric_gaps_with_step(numbers: Vec<u32>, expected_step: u32) -> Vec<(u32, u32)> {
    let mut sorted = numbers;
    sorted.sort_unstable();
    sorted.dedup();
    let mut gaps = Vec::new();
    for pair in sorted.windows(2) {
        let (first, second) = (pair[0], pair[1]);
        if second > first + expected_step && second - first <= 20 {
            gaps.push((first, second));
        }
    }
    gaps
}

fn label_gaps(labels: Vec<String>) -> Vec<String> {
    let mut groups: HashMap<String, Vec<u32>> = HashMap::new();
    for label in labels {
        let (prefix, last) = match label.rsplit_once('.') {
            Some((prefix, last)) => (prefix.to_string(), last),
            None => (String::new(), label.as_str()),
        };
        if let Ok(number) = last.parse::<u32>() {
            groups.entry(prefix).or_default().push(number);
        }
    }

    let mut gaps = Vec::new();
    for (prefix, mut numbers) in groups {
        numbers.sort_unstable();
        numbers.dedup();
        for pair in numbers.windows(2) {
            let (first, second) = (pair[0], pair[1]);
            if second > first + 1 && second - first <= 5 {
                for missing in first + 1..second {
                    gaps.push(if prefix.is_empty() {
                        missing.to_string()
                    } else {
                        format!("{prefix}.{missing}")
                    });
                }
            }
        }
    }
    gaps
}

fn duplicate_ids(path: &std::path::Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut duplicates = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some(id) = value.get("chunk_id").and_then(|value| value.as_str()) else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            duplicates.push(id.to_string());
        }
    }
    duplicates
}

fn is_tiny_fragment(chunk: &crate::chunk::Chunk) -> bool {
    // A short single-sentence task ("2 Vergleicht mit Q1.") is a complete
    // exercise unit, not a fragment that should be merged into its neighbour.
    chunk.tokens < 15 && !matches!(chunk.kind.as_str(), "exercise" | "solution")
}

fn tiny_count(chunks: &[crate::chunk::Chunk]) -> usize {
    chunks
        .iter()
        .filter(|chunk| is_tiny_fragment(chunk))
        .count()
}

fn oversized_count(chunks: &[crate::chunk::Chunk]) -> usize {
    chunks.iter().filter(|chunk| chunk.tokens > 1_500).count()
}

fn uncaptioned_count(figures: &[crate::db::FigureRow]) -> usize {
    figures
        .iter()
        .filter(|figure| figure.caption.is_none())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slides_are_not_reported_as_pdf_spreads_or_missing_printed_pages() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = crate::Book::new("slides", "Slides", None, "English", Some(7), "en", "sha");
        book.source_file = "source.pptx".into();
        store.upsert_book(&book).unwrap();
        crate::write_book_file(&vault.book_dir("slides"), &book, "test").unwrap();
        crate::write_json_atomic(
            &vault.book_dir("slides").join("meta.json"),
            &serde_json::json!({"page_labels":[{"page":1,"chars":200,"width":960,"height":540}]}),
        )
        .unwrap();
        let report = check_book(&vault, &store, "slides").unwrap();
        assert!(
            report
                .issues
                .iter()
                .all(|issue| issue.code != "possible_spreads"
                    && issue.code != "printed_pages_incomplete")
        );
    }

    #[test]
    fn landscape_format_books_are_not_flagged_as_spreads_but_odd_pages_are() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = crate::Book::new("wide", "Wide", None, "English", Some(7), "en", "sha");
        book.source_file = "source.pdf".into();
        book.page_count = 4;
        book.status = BookStatus::Ready;
        let id = store.upsert_book(&book).unwrap();
        let write = |labels: serde_json::Value| {
            crate::write_json_atomic(&vault.book_dir("wide").join("meta.json"), &labels).unwrap();
        };
        write(serde_json::json!({"page_labels":[
            {"page":1,"chars":200,"width":842,"height":596},
            {"page":2,"chars":200,"width":842,"height":596},
            {"page":3,"chars":200,"width":842,"height":596}
        ]}));
        let report = check_book(&vault, &store, "wide").unwrap();
        assert!(
            report
                .issues
                .iter()
                .all(|issue| issue.code != "possible_spreads")
        );

        // A single-page landscape range is treated as intentional landscape too.
        write(serde_json::json!({"page_labels":[
            {"page":1,"chars":200,"width":842,"height":596}
        ]}));
        let report = check_book(&vault, &store, "wide").unwrap();
        assert!(
            report
                .issues
                .iter()
                .all(|issue| issue.code != "possible_spreads")
        );

        // One wide page in a portrait book still triggers the spread warning.
        write(serde_json::json!({"page_labels":[
            {"page":1,"chars":200,"width":595,"height":842},
            {"page":2,"chars":200,"width":595,"height":842},
            {"page":3,"chars":200,"width":842,"height":596},
            {"page":4,"chars":200,"width":595,"height":842}
        ]}));
        let report = check_book(&vault, &store, "wide").unwrap();
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "possible_spreads")
        );
        let _ = id;
    }

    #[test]
    fn working_books_skip_premature_language_and_quality_checks() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = crate::Book::new("working", "Working", None, "History", Some(9), "", "sha");
        book.status = BookStatus::Working;
        store.upsert_book(&book).unwrap();
        let report = check_book(&vault, &store, "working").unwrap();
        assert_eq!(report.issues.len(), 1);
        assert_eq!(report.issues[0].code, "extraction_in_progress");
        assert!(
            report
                .issues
                .iter()
                .all(|issue| issue.code != "language_missing")
        );
    }

    #[test]
    fn unextracted_books_report_incomplete_without_blaming_language() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = crate::Book::new("empty", "Empty", None, "History", Some(9), "", "sha");
        book.status = BookStatus::Ready;
        store.upsert_book(&book).unwrap();
        let report = check_book(&vault, &store, "empty").unwrap();
        assert_eq!(report.issues.len(), 1);
        assert_eq!(report.issues[0].code, "extraction_incomplete");
        assert!(
            report
                .issues
                .iter()
                .all(|issue| issue.code != "language_missing")
        );
    }

    #[test]
    fn low_confidence_page_numbers_are_reported_for_index_filtering() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[
                {"page":1,"ocr_confidence":2.0},
                {"page":2,"ocr_confidence":88.0},
                {"page":3},
                {"page":4,"ocr_confidence":38.5}
            ]}"#,
        )
        .unwrap();
        let pages = low_confidence_page_numbers(dir.path(), 50.0).unwrap();
        assert_eq!(pages, HashSet::from([1, 4]));
    }

    #[test]
    fn rescue_candidates_include_fragmented_layout_pages_even_with_high_confidence() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":2000,"ocr_confidence":95.0,"layout_fragmented":false},{"page":240,"chars":3000,"ocr_confidence":93.1,"layout_fragmented":true}]}"#,
        )
        .unwrap();
        let candidates = rescue_candidate_pages(dir.path(), 50.0).unwrap();
        assert_eq!(candidates, vec![240]);
    }

    #[test]
    fn numeric_gaps_are_bounded() {
        assert_eq!(numeric_gaps_with_step(vec![1, 2, 4], 1), vec![(2, 4)]);
        assert!(numeric_gaps_with_step(vec![1, 2, 3], 1).is_empty());
        // A jump of a whole chapter is not a page gap.
        assert!(numeric_gaps_with_step(vec![1, 50], 1).is_empty());
        // Landscape spreads advance by two printed pages per scan position.
        assert!(numeric_gaps_with_step(vec![21, 23, 25], 2).is_empty());
        assert_eq!(numeric_gaps_with_step(vec![21, 25, 27], 2), vec![(21, 25)]);
    }

    #[test]
    fn label_gaps_find_missing_exercise_numbers() {
        let gaps = label_gaps(vec!["5.1".into(), "5.2".into(), "5.4".into(), "6.1".into()]);
        assert_eq!(gaps, vec!["5.3".to_string()]);
    }

    #[test]
    fn missing_german_pack_is_only_reported_when_explicitly_false() {
        let dir = std::env::temp_dir().join(format!("lore-health-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("meta.json");

        std::fs::write(&path, r#"{"ocr_language_available": false}"#).unwrap();
        assert!(read_ocr_language_missing(&dir));

        std::fs::write(&path, r#"{"ocr_language_available": true}"#).unwrap();
        assert!(!read_ocr_language_missing(&dir));

        std::fs::write(&path, "{}").unwrap();
        assert!(!read_ocr_language_missing(&dir));

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn ocr_language_missing_message_names_the_requested_pack() {
        let english_only = serde_json::json!({
            "ocr_language_requested": "eng",
            "ocr_language": "deu",
            "ocr_language_available": false
        });
        let (requested, used) = ocr_language_missing_details(Some(&english_only)).unwrap();
        let message = ocr_language_missing_message(&requested, &used);
        assert!(message.contains("English (eng)"), "{message}");
        assert!(message.contains("fell back to 'deu'"), "{message}");
        assert!(!message.contains("German language pack"), "{message}");
        let fix = ocr_language_missing_fix(&requested);
        assert!(fix.contains("English Tesseract language pack"), "{fix}");

        let bilingual = serde_json::json!({
            "ocr_language_requested": "deu+eng",
            "ocr_language": "eng",
            "ocr_language_available": false
        });
        let (requested, used) = ocr_language_missing_details(Some(&bilingual)).unwrap();
        let message = ocr_language_missing_message(&requested, &used);
        assert!(message.contains("German + English (deu+eng)"), "{message}");
        assert!(message.contains("fell back to 'eng'"), "{message}");
        assert!(ocr_language_missing_fix(&requested).contains("German Tesseract language pack"));

        // Older meta without the requested field assumes the bilingual default
        // and reports the recorded fallback.
        let legacy = serde_json::json!({
            "ocr_language": "eng",
            "ocr_language_available": false
        });
        let (requested, used) = ocr_language_missing_details(Some(&legacy)).unwrap();
        assert_eq!((requested.as_str(), used.as_str()), ("deu+eng", "eng"));
        assert_eq!(
            ocr_language_missing_message(&requested, &used),
            "OCR ran without the requested German + English (deu+eng) language pack and fell back to 'eng'; characters may be misrecognized"
        );
    }

    #[test]
    fn rescue_candidate_report_records_exact_reasons() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[
                {"page":2,"chars":10,"needs_ocr":true,"ocr":true,"ocr_confidence":32.0,"layout_fragmented":true},
                {"page":5,"chars":500,"needs_ocr":false,"ocr":false,"ocr_confidence":95.0}
            ]}"#,
        )
        .unwrap();
        let report = rescue_candidate_report(dir.path(), 50.0).unwrap();
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].page, 2);
        assert_eq!(
            report[0].reasons,
            vec![
                "needs_ocr",
                "sparse_text",
                "layout_fragmented",
                "low_confidence"
            ]
        );
    }

    #[test]
    fn rescue_candidate_report_merges_scanner_sidecar_flags() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":500,"needs_ocr":false,"ocr":false,"ocr_confidence":95.0}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("scanner-sidecar.json"),
            r#"{"schema_version":1,"pages":[{"pdf_page":1,"flags":["single_page","glare_clipped"]}]}"#,
        )
        .unwrap();
        let report = rescue_candidate_report(dir.path(), 50.0).unwrap();
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].page, 1);
        assert_eq!(report[0].reasons, vec!["scanner_glare_clipped"]);
    }

    #[test]
    fn health_exempts_tables_quotes_and_current_rescues_and_guards_scanner_pages() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = crate::Book::new("de", "Deutsch", None, "Deutsch", Some(9), "de", "sha");
        book.page_count = 2;
        book.status = BookStatus::Ready;
        let id = store.upsert_book(&book).unwrap();
        let book_dir = vault.book_dir("de");
        crate::write_book_file(&book_dir, &book, "test").unwrap();
        crate::write_json_atomic(
            &book_dir.join("meta.json"),
            &serde_json::json!({"page_labels":[
                {"page":1,"chars":10,"needs_ocr":true,"ocr":true,"ocr_confidence":20.0,"layout_fragmented":true},
                {"page":2,"chars":200,"ocr":false,"chapter_opener":true}
            ]}),
        )
        .unwrap();
        let sig1 = crate::rescue::page_signature(&book_dir, 1).unwrap();
        crate::write_rescues(
            &book_dir,
            &[crate::RescuePage {
                page: 1,
                text: "Sauberer geretteter Text für Seite eins.".into(),
                model: "vision".into(),
                ai_generated: true,
                reviewed: false,
                created_at: "now".into(),
                page_signature: Some(sig1),
            }],
        )
        .unwrap();
        store
            .replace_chunks(
                id,
                &[
                    crate::Chunk {
                        chunk_id: "tbl".into(),
                        chapter: None,
                        section: None,
                        pages: "2".into(),
                        kind: "table".into(),
                        tokens: 30,
                        text: "| Spalte A | Spalte B | Spalte C | Sehr langer Tabelleninhalt für den Testlauf mit vielen Zeichen |".into(),
                        text_hash: "h1".into(),
                        printed_pages: None,
                        exercise_label: None,
                        solution_unit_id: None,
                        pipeline_version: "test".into(),
                        block_ids: Vec::new(),
                    },
                    crate::Chunk {
                        chunk_id: "quote".into(),
                        chapter: None,
                        section: None,
                        pages: "2".into(),
                        kind: "explanation".into(),
                        tokens: 30,
                        text: "Ein ausreichend langer deutscher Quellentext, der regulär mit einem typografischen Anführungszeichen schließt “".into(),
                        text_hash: "h2".into(),
                        printed_pages: None,
                        exercise_label: None,
                        solution_unit_id: None,
                        pipeline_version: "test".into(),
                        block_ids: Vec::new(),
                    },
                ],
            )
            .unwrap();
        std::fs::write(
            book_dir.join("scanner-sidecar.json"),
            r#"{"schema_version":1,"pages":[{"pdf_page":0,"flags":["glare_clipped"]},{"pdf_page":2,"flags":["glare_clipped"]}]}"#,
        )
        .unwrap();

        let report = check_book(&vault, &store, "de").unwrap();
        for code in [
            "needs_ocr",
            "ocr_low_confidence",
            "layout_fragmented",
            "units_end_mid_sentence",
        ] {
            assert!(
                report.issues.iter().all(|issue| issue.code != code),
                "unexpected issue {code}: {:?}",
                report.issues
            );
        }
        let candidates = rescue_candidate_report(&book_dir, 50.0).unwrap();
        assert!(
            candidates.iter().all(|c| c.page != 0 && c.page != 2),
            "pdf_page 0 and chapter_opener page 2 must be ignored: {candidates:?}"
        );
    }

    fn chunk(id: &str, kind: &str, label: Option<&str>) -> crate::Chunk {
        crate::Chunk {
            chunk_id: id.into(),
            chapter: None,
            section: None,
            pages: "1".into(),
            kind: kind.into(),
            tokens: 30,
            text: format!("Unit {id} with enough text to avoid tiny-fragment checks."),
            text_hash: format!("h-{id}"),
            printed_pages: None,
            exercise_label: label.map(str::to_string),
            solution_unit_id: None,
            pipeline_version: "test".into(),
            block_ids: Vec::new(),
        }
    }

    #[test]
    fn answer_key_label_mismatch_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut sheet = crate::Book::new(
            "passive-voice-3-worksheet",
            "Passive Voice 3 - Worksheet",
            None,
            "English",
            Some(8),
            "en",
            "sha1",
        );
        sheet.material_type = "worksheet".into();
        sheet.status = BookStatus::Ready;
        let mut key = crate::Book::new(
            "passive-voice-3-answer-key",
            "Passive Voice 3 - Answer Key",
            None,
            "English",
            Some(8),
            "en",
            "sha2",
        );
        key.material_type = "answer-key".into();
        key.status = BookStatus::Ready;
        let sheet_id = store.upsert_book(&sheet).unwrap();
        let key_id = store.upsert_book(&key).unwrap();
        for book in [&sheet, &key] {
            let book_dir = vault.book_dir(&book.slug);
            std::fs::create_dir_all(&book_dir).unwrap();
            crate::write_book_file(&book_dir, book, "test").unwrap();
        }
        store
            .replace_chunks(
                sheet_id,
                &[
                    chunk("sheet-1", "exercise", Some("p1.1")),
                    chunk("sheet-2", "exercise", Some("p1.2")),
                ],
            )
            .unwrap();
        store
            .replace_chunks(key_id, &[chunk("key-1", "solution", Some("p1.1"))])
            .unwrap();

        let report = check_book(&vault, &store, &sheet.slug).unwrap();
        let issue = report
            .issues
            .iter()
            .find(|issue| issue.code == "answer_key_label_mismatch")
            .expect("answer-key mismatch issue");
        assert_eq!(issue.units, vec!["p1.2".to_string()]);
    }

    #[test]
    fn rescue_candidates_ignore_figure_label_fragmentation_but_keep_garbled_prose() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[
                {"page":1,"chars":900,"needs_ocr":false,"ocr_confidence":95.0,"layout_fragmented":true},
                {"page":2,"chars":900,"needs_ocr":false,"ocr_confidence":95.0,"layout_fragmented":true}
            ]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("figures.json"),
            r#"[
                {"figure_id":"p1-f01","page":1,"path":"figures/p1-f01.png","bbox":[100,100,300,300]},
                {"figure_id":"p2-f01","page":2,"path":"figures/p2-f01.png","bbox":[100,100,300,300]}
            ]"#,
        )
        .unwrap();
        let label = |id: &str, page: u32, x0: f64, y0: f64, text: &str| {
            serde_json::json!({
                "page": page, "block_id": id, "type": "paragraph",
                "text": text, "bbox": [x0, y0, x0 + 80.0, y0 + 20.0]
            })
            .to_string()
        };
        let blocks = [
            // Page 1: only figure-interior labels plus clean prose.
            label("p1-a", 1, 120.0, 120.0, "map label one"),
            label("p1-b", 1, 125.0, 125.0, "map label two"),
            label("p1-c", 1, 140.0, 150.0, "map label three"),
            label(
                "p1-prose",
                1,
                20.0,
                600.0,
                "Clean prose about the map legend and context.",
            ),
            // Page 2: figure labels plus two glued prose tokens outside the figure.
            label("p2-a", 2, 120.0, 120.0, "map label one"),
            label("p2-b", 2, 125.0, 125.0, "map label two"),
            label(
                "p2-prose",
                2,
                20.0,
                600.0,
                "ZahEnde EuroZone sind kaputte Woerter im Text.",
            ),
        ];
        std::fs::write(dir.path().join("blocks.jsonl"), blocks.join("\n")).unwrap();
        let report = rescue_candidate_report(dir.path(), 50.0).unwrap();
        assert_eq!(report.len(), 1, "{report:?}");
        assert_eq!(report[0].page, 2);
        assert_eq!(report[0].reasons, vec!["layout_fragmented"]);
    }

    #[test]
    fn rescue_candidates_flag_interleaved_column_reading_order() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[
                {"page":1,"chars":900,"needs_ocr":false,"ocr_confidence":95.0},
                {"page":2,"chars":900,"needs_ocr":false,"ocr_confidence":95.0}
            ]}"#,
        )
        .unwrap();
        let long = "Dieser Absatz ist absichtlich länger als achtzig Zeichen, damit er als Fließtext gilt.";
        let blocks = [
            format!(
                r#"{{"page":1,"type":"paragraph","text":"{long}","bbox":[180,100,400,200],"reading_order":1}}"#
            ),
            format!(
                r#"{{"page":1,"type":"paragraph","text":"{long}","bbox":[180,220,400,320],"reading_order":2}}"#
            ),
            // Page 2 reads the lower block first, then jumps back above it in
            // the same column while the bounding boxes still overlap.
            format!(
                r#"{{"page":2,"type":"paragraph","text":"{long}","bbox":[180,700,400,780],"reading_order":1}}"#
            ),
            format!(
                r#"{{"page":2,"type":"paragraph","text":"{long}","bbox":[180,540,400,720],"reading_order":2}}"#
            ),
            r#"{"page":2,"type":"paragraph","text":"Kurz","bbox":[420,100,600,120],"reading_order":3}"#.to_string(),
            r#"{"page":2,"type":"paragraph","text":"Kurz","bbox":[420,140,600,160],"reading_order":4}"#.to_string(),
        ];
        std::fs::write(dir.path().join("blocks.jsonl"), blocks.join("\n")).unwrap();
        let report = rescue_candidate_report(dir.path(), 50.0).unwrap();
        assert_eq!(report.len(), 1, "{report:?}");
        assert_eq!(report[0].page, 2);
        assert_eq!(report[0].reasons, vec!["reading_order"]);
    }

    #[test]
    fn rescue_candidates_clear_figure_pages_with_zero_height_map_labels() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":900,"width":600,"height":800,"layout_fragmented":true,"ocr_confidence":95.0}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("figures.json"),
            r#"[{"figure_id":"p1-f01","page":1,"path":"figures/p1-f01.png","bbox":[100,100,300,300]}]"#,
        )
        .unwrap();
        let blocks = [
            r#"{"page":1,"type":"paragraph","text":"Jarmuk","bbox":[180,200,220,200]}"#,
            r#"{"page":1,"type":"paragraph","text":"Dead Sea","bbox":[150,150,220,170]}"#,
            r#"{"page":1,"type":"paragraph","text":"Clean prose outside the map explains the historical context in two full sentences.","bbox":[20,500,500,540]}"#,
        ];
        std::fs::write(dir.path().join("blocks.jsonl"), blocks.join("\n")).unwrap();
        let report = rescue_candidate_report(dir.path(), 50.0).unwrap();
        assert!(report.is_empty(), "{report:?}");
    }

    #[test]
    fn rescue_candidates_skip_healthy_born_digital_worksheet_fragmentation() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[
                {"page":1,"chars":1200,"needs_ocr":false,"ocr":false,"has_text_layer":true,"ocr_confidence":null,"layout_fragmented":true,"width":600,"height":800},
                {"page":2,"chars":1200,"needs_ocr":false,"ocr":false,"has_text_layer":true,"ocr_confidence":null,"layout_fragmented":true,"width":600,"height":800}
            ]}"#,
        )
        .unwrap();
        let mut blocks: Vec<String> = Vec::new();
        for page in [1, 2] {
            for index in 0..40 {
                let y = 60.0 + (index as f64) * 18.0;
                let text = format!("task {index} fill in the missing word");
                blocks.push(
                    serde_json::json!({
                        "page": page,
                        "type": "paragraph",
                        "text": text,
                        "bbox": [60.0, y, 540.0, y + 14.0],
                        "reading_order": index + 1
                    })
                    .to_string(),
                );
            }
        }
        std::fs::write(dir.path().join("blocks.jsonl"), blocks.join("\n")).unwrap();
        let report = rescue_candidate_report(dir.path(), 50.0).unwrap();
        assert!(report.is_empty(), "{report:?}");
    }

    #[test]
    fn rescue_candidates_keep_born_digital_pages_with_broken_encoding() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[
                {"page":1,"chars":1200,"needs_ocr":false,"ocr":false,"has_text_layer":true,"ocr_confidence":null,"layout_fragmented":true,"width":600,"height":800}
            ]}"#,
        )
        .unwrap();
        let blocks = [
            r#"{"page":1,"type":"paragraph","text":"Clean prose about the grammar exercise with replacement \ufffd garbage inside.","bbox":[60,60,540,80]}"#,
            r#"{"page":1,"type":"paragraph","text":"Another clean sentence that should not hide the broken character.","bbox":[60,100,540,120]}"#,
        ];
        std::fs::write(dir.path().join("blocks.jsonl"), blocks.join("\n")).unwrap();
        let report = rescue_candidate_report(dir.path(), 50.0).unwrap();
        assert_eq!(report.len(), 1, "{report:?}");
        assert_eq!(report[0].page, 1);
        assert_eq!(report[0].reasons, vec!["layout_fragmented"]);
    }

    #[test]
    fn rescue_candidates_keep_born_digital_pages_with_interleaved_columns() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[
                {"page":1,"chars":1200,"needs_ocr":false,"ocr":false,"has_text_layer":true,"ocr_confidence":null,"layout_fragmented":true,"width":600,"height":800}
            ]}"#,
        )
        .unwrap();
        let long = "Dieser Absatz ist absichtlich länger als achtzig Zeichen, damit er als Fließtext gilt.";
        let blocks = [
            format!(
                r#"{{"page":1,"type":"paragraph","text":"{long}","bbox":[180,100,400,200],"reading_order":1}}"#
            ),
            format!(
                r#"{{"page":1,"type":"paragraph","text":"{long}","bbox":[180,220,400,320],"reading_order":2}}"#
            ),
            format!(
                r#"{{"page":1,"type":"paragraph","text":"{long}","bbox":[180,700,400,780],"reading_order":3}}"#
            ),
            format!(
                r#"{{"page":1,"type":"paragraph","text":"{long}","bbox":[180,540,400,720],"reading_order":4}}"#
            ),
        ];
        std::fs::write(dir.path().join("blocks.jsonl"), blocks.join("\n")).unwrap();
        let report = rescue_candidate_report(dir.path(), 50.0).unwrap();
        assert_eq!(report.len(), 1, "{report:?}");
        assert_eq!(report[0].page, 1);
        assert_eq!(
            report[0].reasons,
            vec!["layout_fragmented", "reading_order"]
        );
    }

    #[test]
    fn rescue_candidate_report_formula_loss_is_opt_in() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[
                {"page":1,"chars":900,"needs_ocr":false,"ocr":false,"ocr_confidence":95.0,"formula_loss":true},
                {"page":2,"chars":900,"needs_ocr":false,"ocr":false,"ocr_confidence":95.0,"formula_loss":false}
            ]}"#,
        )
        .unwrap();
        let default_report = rescue_candidate_report(dir.path(), 50.0).unwrap();
        assert!(default_report.is_empty(), "{default_report:?}");

        let report = rescue_candidate_report_with_options(dir.path(), 50.0, true).unwrap();
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].page, 1);
        assert_eq!(report[0].reasons, vec!["formula_loss"]);
    }
}
