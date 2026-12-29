//! Structure-aware chunking.
//!
//! Input is `blocks.jsonl` from the sidecar: one block per line, with geometry,
//! heading flag and level derived from font size. The chunker keeps paragraphs
//! whole, never crosses a heading boundary silently, and records the page range
//! so every chunk stays citable.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{CoreError, Result};
use crate::reading_order::GeoBlock;

#[derive(Debug, Clone, Deserialize)]
pub struct PageDoc {
    pub page: u32,
    /// Number printed on the page, when the PDF label or OCR found one.
    #[serde(default)]
    pub printed_page: Option<String>,
    /// True when the page text came from OCR.
    #[serde(default)]
    pub ocr: bool,
    #[serde(default)]
    pub width: f32,
    #[serde(default)]
    pub height: f32,
    #[serde(default)]
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Block {
    #[serde(default)]
    pub block_id: Option<String>,
    pub text: String,
    #[serde(default)]
    pub size: f32,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub heading: bool,
    #[serde(default)]
    pub level: u8,
    #[serde(default)]
    pub is_table: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chunk {
    pub chunk_id: String,
    pub chapter: Option<String>,
    pub section: Option<String>,
    pub pages: String,
    pub kind: String,
    pub tokens: u32,
    pub text: String,
    /// SHA-256 of the text, stored with the vector so a stale embedding can be
    /// detected even if an older chunk id is still present.
    #[serde(default)]
    pub text_hash: String,
    /// Number printed on the page, for citations a reader can follow.
    #[serde(default)]
    pub printed_pages: Option<String>,
    /// Exercise label such as `5.4`, when this unit is an exercise or solution.
    #[serde(default)]
    pub exercise_label: Option<String>,
    /// For a solution unit, the exercise unit it belongs to.
    #[serde(default)]
    pub solution_unit_id: Option<String>,
    /// Pipeline version that produced this unit.
    #[serde(default)]
    pub pipeline_version: String,
    /// Original extraction blocks contributing to this unit, in reading order.
    /// These references do not change the content-addressed text identity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block_ids: Vec<String>,
}

pub const PIPELINE_VERSION: &str = "0.4.0";

/// Page marker written into `book.md` by the sidecar. Keep this in one place so
/// the preview and the extractor cannot drift apart again.
pub const PAGE_MARKER_PREFIX: &str = "<!-- lore:page ";
pub const PAGE_MARKER_SUFFIX: &str = " -->";

/// Hash used for content-addressed unit ids and embedding freshness.
pub fn content_hash(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.trim().as_bytes());
    hex::encode(hasher.finalize())
}

/// Exact model input for one passage: book title, effective context (chapter
/// and section) and passage text.
pub fn embedding_input(title: &str, context: &str, text: &str) -> String {
    format!("{title}\n{context}\n{text}")
}

/// Canonical effective context for embeddings: both chapter and section when
/// both are known, so generic headings ("Part A", "Aufgaben") do not hide the
/// chapter topic. Must match the SQL expression in `db/search.rs`.
pub fn embedding_context(chapter: Option<&str>, section: Option<&str>) -> String {
    let chapter = chapter.map(str::trim).filter(|value| !value.is_empty());
    let section = section.map(str::trim).filter(|value| !value.is_empty());
    match (chapter, section) {
        (Some(chapter), Some(section)) if chapter == section => chapter.to_string(),
        (Some(chapter), Some(section)) => format!("{chapter} — {section}"),
        (Some(chapter), None) => chapter.to_string(),
        (None, Some(section)) => section.to_string(),
        (None, None) => String::new(),
    }
}

/// Internal freshness fingerprint covering the exact embedding model input.
/// The public passage `text_hash` remains the hash of the passage text alone.
pub fn embedding_input_hash(title: &str, context: &str, text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(embedding_input(title, context, text).as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Debug, Clone)]
pub struct ChunkOptions {
    /// Soft upper bound, in characters (~4 chars per token).
    pub target_chars: usize,
    /// Chunks with less body text than this are dropped. This only exists to
    /// discard heading-only sections; short exercise pages must survive.
    pub min_chars: usize,
    /// Material type from the library record (`worksheet`, `answer-key`, ...).
    /// Enables type-aware classification without changing plain-book chunking.
    pub material_type: String,
}

impl Default for ChunkOptions {
    fn default() -> Self {
        Self {
            target_chars: 2_600,
            min_chars: 20,
            material_type: String::new(),
        }
    }
}

pub fn write_chunks(path: &Path, chunks: &[Chunk]) -> Result<()> {
    let mut out = String::new();
    for chunk in chunks {
        out.push_str(&serde_json::to_string(chunk)?);
        out.push('\n');
    }

    crate::fsutil::write_text_atomic(path, &out)
}

#[derive(Debug, Deserialize)]
struct BlockRecord {
    page: u32,
    #[serde(default)]
    printed_page: Option<String>,
    #[serde(default)]
    tier: u8,
    #[serde(default)]
    block_id: String,
    text: String,
    #[serde(default)]
    heading: bool,
    #[serde(default)]
    level: u8,
    #[serde(default)]
    size: f32,
    #[serde(default)]
    bold: bool,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    bbox: Vec<f64>,
}

/// Read `blocks.jsonl` (one block per line, with geometry) and group by page.
///
/// Pages whose extraction order interleaves columns are reordered by the
/// strictly gated geometric repair in `reading_order`; clean pages keep their
/// original block order.
pub fn read_blocks(path: &Path) -> Result<Vec<PageDoc>> {
    #[derive(Default)]
    struct PageEntries {
        printed_page: Option<String>,
        ocr: bool,
        entries: Vec<(Block, Option<GeoBlock>)>,
    }
    let text = std::fs::read_to_string(path)?;
    let mut pages: BTreeMap<u32, PageEntries> = BTreeMap::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let record: BlockRecord = serde_json::from_str(line)
            .map_err(|error| CoreError::msg(format!("bad block in {}: {error}", path.display())))?;

        let entry = pages.entry(record.page).or_default();
        if entry.printed_page.is_none() {
            entry.printed_page = record.printed_page.clone();
        }
        if record.tier == 1 {
            entry.ocr = true;
        }
        let block_text = record.text;
        let geometry = if record.bbox.len() == 4 {
            let (x0, y0, x1, y1) = (
                record.bbox[0],
                record.bbox[1],
                record.bbox[2],
                record.bbox[3],
            );
            (record.bbox.iter().all(|value| value.is_finite()) && x1 > x0 && y1 > y0).then(|| {
                GeoBlock {
                    x0,
                    y0,
                    x1,
                    y1,
                    text_chars: block_text.trim().chars().count(),
                    is_table: record.kind == "table",
                }
            })
        } else {
            None
        };
        entry.entries.push((
            Block {
                block_id: if record.block_id.is_empty() {
                    None
                } else {
                    Some(record.block_id)
                },
                text: block_text,
                size: record.size,
                bold: record.bold,
                heading: record.heading || record.kind == "heading",
                level: record.level,
                is_table: record.kind == "table",
            },
            geometry,
        ));
    }

    Ok(pages
        .into_iter()
        .map(|(page, mut entry)| {
            let entries = &mut entry.entries;
            let blocks = if entries.len() >= 4 {
                let geoms: Option<Vec<GeoBlock>> = entries
                    .iter()
                    .map(|(_, geometry)| geometry.clone())
                    .collect();
                if let Some(geoms) = geoms
                    && crate::reading_order::needs_repair(&geoms)
                {
                    let order = crate::reading_order::geometric_order(&geoms);
                    let mut used = vec![false; entries.len()];
                    let mut ordered = Vec::with_capacity(entries.len());
                    for index in order {
                        if index < entries.len() && !used[index] {
                            used[index] = true;
                            ordered.push(entries[index].0.clone());
                        }
                    }
                    if ordered.len() == entries.len() {
                        ordered
                    } else {
                        entries.drain(..).map(|(block, _)| block).collect()
                    }
                } else {
                    entries.drain(..).map(|(block, _)| block).collect()
                }
            } else {
                entries.drain(..).map(|(block, _)| block).collect()
            };
            PageDoc {
                page,
                printed_page: entry.printed_page,
                ocr: entry.ocr,
                width: 0.0,
                height: 0.0,
                blocks,
            }
        })
        .collect())
}

pub fn read_chunks(path: &Path) -> Result<Vec<Chunk>> {
    let text = std::fs::read_to_string(path)?;
    let mut chunks = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        chunks.push(serde_json::from_str(line)?);
    }
    Ok(chunks)
}

// Mirrors `sidecar/lore_extract/textclean.py` compound preservation so a
// hyphen at a block boundary behaves like a hyphen at a wrapped line.
const COMPOUND_ADJECTIVES: &[&str] = &[
    "deutsch",
    "sowjetisch",
    "amerikanisch",
    "britisch",
    "französisch",
    "polnisch",
    "englisch",
    "russisch",
    "tschechisch",
    "österreichisch",
    "israelisch",
    "arabisch",
    "jüdisch",
    "westdeutsch",
    "ostdeutsch",
];
const ADJECTIVE_INFLECTIONS: &[&str] = &[
    "", "e", "en", "er", "es", "em", "ern", "ere", "eren", "erer", "eres", "erem",
];
const NEWLINE_PRESERVED_PREFIXES: &[&str] = &["self", "well"];
const CLOSED_WRAPS: &[&str] = &[
    "selfish",
    "selfishly",
    "selfishness",
    "selfless",
    "selflessly",
    "selflessness",
    "selfsame",
    "wellness",
    "wellspring",
    "wellsprings",
    "wellhead",
    "wellheads",
    "sowie",
];

fn is_compound_adjective_form(word: &str) -> bool {
    let word = word.to_lowercase();
    if COMPOUND_ADJECTIVES.contains(&word.as_str()) {
        return true;
    }
    COMPOUND_ADJECTIVES.iter().any(|adjective| {
        word.strip_prefix(adjective)
            .is_some_and(|rest| ADJECTIVE_INFLECTIONS.contains(&rest))
    })
}

fn trailing_alpha_word(text: &str) -> String {
    text.chars()
        .rev()
        .take_while(|ch| ch.is_alphabetic())
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>()
        .to_lowercase()
}

fn preserve_cross_block_hyphen(left_with_hyphen: &str, right: &str) -> bool {
    let left = left_with_hyphen.trim_end_matches('-');
    let left_word = trailing_alpha_word(left);
    let right_word: String = right
        .chars()
        .take_while(|ch| ch.is_alphabetic())
        .collect::<String>()
        .to_lowercase();
    if right_word.is_empty() {
        return false;
    }
    if CLOSED_WRAPS.contains(&format!("{left_word}{right_word}").as_str()) {
        return false;
    }
    if NEWLINE_PRESERVED_PREFIXES.contains(&left_word.as_str()) {
        return true;
    }
    is_compound_adjective_form(&left_word) && is_compound_adjective_form(&right_word)
}

fn is_table_caption(text: &str) -> bool {
    let compact = text.trim();
    if compact.is_empty() || compact.chars().count() > 220 {
        return false;
    }
    let lower = compact.to_lowercase();
    const LABELS: &[&str] = &[
        "tabelle",
        "table",
        "abbildung",
        "figure",
        "fig.",
        "grafik",
        "diagramm",
        "diagram",
        "chart",
        "schaubild",
        "übersicht",
        "overview",
        "quelle",
        "source",
    ];
    LABELS.iter().any(|label| {
        lower == *label
            || lower
                .strip_prefix(label)
                .is_some_and(|rest| rest.starts_with([' ', '.', ':', '-', '–']))
    })
}

struct Builder<'a> {
    slug: &'a str,
    chapter: Option<String>,
    section: Option<String>,
    kind: &'static str,
    lines: Vec<String>,
    block_ids: Vec<String>,
    start_page: Option<u32>,
    end_page: u32,
    start_printed: Option<String>,
    end_printed: Option<String>,
    chars: usize,
    body_chars: usize,
    table_chars: usize,
    keep_next_table: bool,
    pending_heading: Option<String>,
    seen_ids: HashSet<String>,
    /// Worksheets and answer keys often number declarative sentences rather
    /// than imperative tasks; a numbered first line still starts a new unit.
    split_numbered: bool,
    /// Set once the current accumulating unit has seen a numbered item. A
    /// later level-2+ "heading" in a worksheet/answer key is often just an
    /// answer sentence misdetected as a heading and should stay body text.
    seen_numbered_item: bool,
}

impl<'a> Builder<'a> {
    fn new(slug: &'a str, split_numbered: bool) -> Self {
        Self {
            slug,
            split_numbered,
            seen_numbered_item: false,
            chapter: None,
            section: None,
            kind: "explanation",
            lines: Vec::new(),
            block_ids: Vec::new(),
            start_page: None,
            end_page: 0,
            start_printed: None,
            end_printed: None,
            chars: 0,
            body_chars: 0,
            table_chars: 0,
            keep_next_table: false,
            pending_heading: None,
            seen_ids: HashSet::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    fn push(&mut self, block: &Block, page: u32, printed_page: Option<&str>, counts_as_body: bool) {
        let text = block.text.trim();
        if self.start_page.is_none() {
            self.start_page = Some(page);
            self.start_printed = printed_page.map(str::to_string);
        }
        self.end_page = page;
        if printed_page.is_some() {
            self.end_printed = printed_page.map(str::to_string);
        }
        let len = text.chars().count();
        self.chars += len;
        if counts_as_body {
            self.body_chars += len;
            if block.is_table {
                self.table_chars += len;
            }
        }
        if let Some(prev) = self.lines.last_mut()
            && counts_as_body
            && !block.is_table
            && prev
                .strip_suffix('-')
                .and_then(|before| before.chars().next_back())
                .is_some_and(|ch| ch.is_alphabetic())
        {
            if text
                .chars()
                .next()
                .is_some_and(|ch| ch.is_alphabetic() && ch.is_lowercase())
            {
                let first_word: String = text
                    .chars()
                    .take_while(|ch| ch.is_alphabetic())
                    .collect::<String>()
                    .to_lowercase();
                if matches!(
                    first_word.as_str(),
                    "und"
                        | "oder"
                        | "bis"
                        | "bzw"
                        | "sowie"
                        | "wie"
                        | "als"
                        | "vom"
                        | "zum"
                        | "zur"
                        | "and"
                        | "or"
                        | "beziehungsweise"
                        | "respektive"
                        | "versus"
                        | "vs"
                ) {
                    prev.push(' ');
                    prev.push_str(text);
                    self.chars += 1;
                    self.body_chars += 1;
                } else if preserve_cross_block_hyphen(prev, text) {
                    prev.push_str(text);
                } else {
                    prev.pop();
                    prev.push_str(text);
                    // `len` above already counted this block; only the popped hyphen goes.
                    self.chars = self.chars.saturating_sub(1);
                    self.body_chars = self.body_chars.saturating_sub(1);
                }
                if let Some(id) = &block.block_id {
                    self.block_ids.push(id.clone());
                }
                return;
            }
            if text
                .chars()
                .next()
                .is_some_and(|ch| ch.is_alphabetic() && ch.is_uppercase())
            {
                prev.push_str(text);
                if let Some(id) = &block.block_id {
                    self.block_ids.push(id.clone());
                }
                return;
            }
        }
        self.lines.push(text.to_string());
        if let Some(id) = &block.block_id {
            self.block_ids.push(id.clone());
        }
    }

    fn flush(&mut self, out: &mut Vec<Chunk>, min_chars: usize) {
        if self.body_chars < min_chars || self.start_page.is_none() {
            self.lines.clear();
            self.block_ids.clear();
            self.chars = 0;
            self.body_chars = 0;
            self.table_chars = 0;
            self.keep_next_table = false;
            self.start_page = None;
            self.start_printed = None;
            self.end_printed = None;
            self.pending_heading = None;
            self.seen_numbered_item = false;
            return;
        }

        let start = self.start_page.unwrap_or(0);
        let pages = if self.end_page > start {
            format!("{start}-{}", self.end_page)
        } else {
            start.to_string()
        };
        let printed_pages = match (&self.start_printed, &self.end_printed) {
            (Some(first), Some(last)) if first != last => Some(format!("{first}-{last}")),
            (Some(first), _) => Some(first.clone()),
            _ => None,
        };

        let text = self.lines.join("\n\n");
        let tokens = (text.chars().count() / 4).max(1) as u32;
        let hash = content_hash(&format!(
            "{}\n{}\n{}\n{}\n{}",
            self.chapter.as_deref().unwrap_or_default(),
            self.section.as_deref().unwrap_or_default(),
            pages,
            self.kind,
            text.trim()
        ));

        // Content-addressed ids keep citations stable across a rechunk and make
        // corrections produce a new id instead of silently reusing an old one.
        let mut chunk_id = format!("{}-{}", self.slug, &hash[..12]);
        let mut suffix = 2;
        while !self.seen_ids.insert(chunk_id.clone()) {
            chunk_id = format!("{}-{}-{suffix}", self.slug, &hash[..12]);
            suffix += 1;
        }

        let is_table_dominant = self.table_chars > 0 && self.table_chars * 3 >= self.body_chars * 2;
        let kind = if self.kind != "solution"
            && is_table_dominant
            && !self.lines.iter().any(|l| starts_explicit_exercise(l))
        {
            "table"
        } else if self.kind == "explanation"
            && !is_guidance_section(self.section.as_deref())
            && looks_like_exercise(&text)
        {
            "exercise"
        } else if self.kind == "explanation"
            && self
                .section
                .as_deref()
                .is_some_and(is_worked_example_heading)
        {
            "solution"
        } else {
            self.kind
        };
        let exercise_label = (kind == "exercise" || kind == "solution")
            .then(|| extract_exercise_label(&text))
            .flatten();

        out.push(Chunk {
            chunk_id,
            chapter: self.chapter.clone(),
            section: self.section.clone(),
            pages,
            kind: kind.to_string(),
            tokens,
            text: text.clone(),
            text_hash: content_hash(&text),
            printed_pages,
            exercise_label,
            solution_unit_id: None,
            pipeline_version: PIPELINE_VERSION.to_string(),
            block_ids: std::mem::take(&mut self.block_ids),
        });

        // Keep chapter/section for continuations, drop the content.
        self.lines.clear();
        self.chars = 0;
        self.body_chars = 0;
        self.table_chars = 0;
        self.keep_next_table = false;
        self.start_page = None;
        self.start_printed = None;
        self.end_printed = None;
        self.pending_heading = None;
        self.seen_numbered_item = false;
    }
}

pub fn chunk_book(slug: &str, pages: &[PageDoc], options: &ChunkOptions) -> Vec<Chunk> {
    let mut out = chunk_book_unlinked(slug, pages, options);
    attach_solution_links(&mut out);
    out
}

/// Build chunks without attaching exercise/solution links. Used by the shared
/// loader so links are computed only after PDF outlines and manual structure
/// overrides establish the final chapter of every chunk.
pub fn chunk_book_unlinked(slug: &str, pages: &[PageDoc], options: &ChunkOptions) -> Vec<Chunk> {
    let mut out = Vec::new();
    let split_numbered = material_is_task_sheet(&options.material_type)
        || material_is_answer_key(&options.material_type);
    let mut builder = Builder::new(slug, split_numbered);

    for page in pages {
        // Precompute whether the next non-empty block is a table in O(n) per
        // page instead of scanning forward for every block.
        let mut next_nonempty_is_table = vec![false; page.blocks.len()];
        let mut upcoming_is_table = false;
        for (index, block) in page.blocks.iter().enumerate().rev() {
            next_nonempty_is_table[index] = upcoming_is_table;
            if !block.text.trim().is_empty() {
                upcoming_is_table = block.is_table;
            }
        }
        for (block_index, block) in page.blocks.iter().enumerate() {
            let text = block.text.trim();
            if text.is_empty() {
                continue;
            }
            // Layout models occasionally merge consecutive numbered tasks into
            // one paragraph ("1 ... . 2 ..."). Split them so each task becomes
            // its own exercise unit before the normal block logic runs.
            if !block.heading
                && !block.is_table
                && let Some(parts) =
                    split_inline_numbered_tasks(text).or_else(|| split_trailing_numbered_task(text))
            {
                for part in parts {
                    let mut split_block = block.clone();
                    split_block.text = part;
                    push_chunk_block(
                        &mut builder,
                        &mut out,
                        &split_block,
                        page,
                        block_index,
                        options,
                    );
                }
                continue;
            }
            let next_is_table = next_nonempty_is_table[block_index];
            let caption_for_table =
                !block.heading && !block.is_table && next_is_table && is_table_caption(text);
            push_chunk_block(&mut builder, &mut out, block, page, block_index, options);
            if caption_for_table {
                builder.keep_next_table = true;
            }
        }

        // OCR text has no reliable paragraph flow across a page boundary.
        // Page-sized units keep citations exact and avoid mid-sentence joins.
        if page.ocr {
            builder.flush(&mut out, options.min_chars);
        }
    }

    builder.flush(&mut out, options.min_chars);
    // Classify first so numbered worksheet tasks and answer-key solutions are
    // never merged as "tiny explanations"; only genuine explanation fragments
    // should enter the tiny-chunk cleanup.
    apply_material_type_classification(&mut out, &options.material_type);
    merge_tiny_chunks(slug, out, options.target_chars)
}

/// Attach exercise/solution links using the chunks' final chapter fields.
/// Call this after outline/structure chapter assignment.
pub fn link_solutions(chunks: &mut [Chunk]) {
    attach_solution_links(chunks);
}

/// Canonical back-matter / standalone reference headings that start a new
/// chapter when they open a page, without discarding the page's body content.
fn is_back_matter_chapter_heading(text: &str) -> bool {
    let lower = text
        .trim()
        .trim_start_matches(|ch: char| !ch.is_alphanumeric())
        .to_lowercase();
    if lower.is_empty() || lower.chars().count() > 72 {
        return false;
    }
    const PREFIXES: &[&str] = &[
        "register",
        "verzeichnis der worterklärungen",
        "verzeichnis der wörterklärungen",
        "worterklärungen",
        "glossar",
        "glossary",
        "lexikon",
        "sachregister",
        "personenregister",
        "arbeiten mit methode",
        "skills file",
        "grammar file",
        "dictionary",
        "anhang",
        "appendix",
        "quellenverzeichnis",
        "literaturverzeichnis",
        "bildnachweis",
    ];
    PREFIXES.iter().any(|prefix| {
        lower == *prefix
            || lower
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with([' ', '/', ':', '–', '-', '*']))
    })
}

fn push_chunk_block(
    builder: &mut Builder<'_>,
    out: &mut Vec<Chunk>,
    block: &Block,
    page: &PageDoc,
    block_index: usize,
    options: &ChunkOptions,
) {
    let text = block.text.trim();
    if text.is_empty() {
        return;
    }

    let treat_heading_as_body =
        builder.split_numbered && builder.seen_numbered_item && block.level >= 2;
    if block.heading && !treat_heading_as_body && !heading_looks_like_task_prompt(text, block.level)
    {
        // Layout models sometimes label large bold chart/table titles
        // or in-page subheadings as top-level titles. Only a level-1
        // heading that opens its page gets to replace the chapter;
        // mid-page ones remain sections inside the current chapter.
        let opens_page = page.blocks[..block_index]
            .iter()
            .all(|earlier| earlier.text.trim().is_empty() || earlier.heading);
        let starts_new_chapter = block.level <= 1 && opens_page
            || (block.level <= 2 && opens_page && is_back_matter_chapter_heading(text));
        // A second level-1 heading immediately after an unfilled chapter
        // heading is usually a bold subunit ("A1 ...", "4 Creative writing")
        // rather than a replacement chapter. Keep the chapter title and
        // attach the new heading as section context instead of dropping it.
        let continuing_pending_chapter = starts_new_chapter
            && !builder.is_empty()
            && builder.body_chars < options.min_chars
            && builder
                .chapter
                .as_deref()
                .is_some_and(|chapter| builder.pending_heading.as_deref() == Some(chapter));
        let starts_new_chapter = starts_new_chapter && !continuing_pending_chapter;
        // A heading always starts a new section; emit what came before. Keep
        // sub-threshold pending content when the next heading stays inside
        // the same section so consecutive headings (story title -> chapter
        // title, "GF 11 ..." -> "a) Use" -> "Gebrauch") remain in the first
        // chunk instead of being discarded as an empty heading-only section.
        if !builder.is_empty() && (builder.body_chars >= options.min_chars || starts_new_chapter) {
            builder.flush(out, options.min_chars);
        }

        if starts_new_chapter {
            builder.chapter = Some(text.to_string());
            builder.section = None;
            builder.pending_heading = Some(text.to_string());
        } else if let Some(existing) = &builder.pending_heading {
            // Several headings can precede the first body paragraph (page
            // header, unit title, subheading). Keep all of them as section
            // context instead of letting a short label like "Gebrauch" erase
            // "GF 19 Adverbs of manner" or "Test yourself".
            let lower = text.to_lowercase();
            if !existing.to_lowercase().contains(&lower) {
                let combined = format!("{existing} - {text}");
                if combined.chars().count() <= 180 {
                    builder.section = Some(combined.clone());
                    builder.pending_heading = Some(combined);
                }
            }
        } else {
            builder.section = Some(text.to_string());
            builder.pending_heading = Some(text.to_string());
        }

        builder.kind = classify(builder.chapter.as_deref(), builder.section.as_deref());
        builder.push(block, page.page, page.printed_page.as_deref(), false);
        return;
    }

    let explicit_exercise_start = !block.is_table
        && builder.body_chars >= options.min_chars
        && !is_guidance_section(builder.section.as_deref())
        && (starts_explicit_exercise(text)
            || (builder.split_numbered && starts_numbered_item(text)));
    // Keep margin glossary notes (`Militarismus*: ...`) and photo captions
    // (`... Foto, 1945.`) out of a preceding exercise chunk so task lookups
    // stay focused on the actual prompt.
    let detached_note_after_exercise = !block.is_table
        && builder.body_chars > 0
        && (builder.kind == "exercise" || builder.lines.iter().any(|l| looks_like_exercise(l)))
        && (is_glossary_note(text) || is_photo_caption(text));
    if explicit_exercise_start
        || detached_note_after_exercise
        || (builder.chars + text.chars().count() > options.target_chars
            && builder.body_chars > 0
            && !(block.is_table && builder.keep_next_table))
    {
        builder.flush(out, options.min_chars);
    }

    builder.push(block, page.page, page.printed_page.as_deref(), true);
    if builder.split_numbered && starts_numbered_item(text) {
        builder.seen_numbered_item = true;
    }
    if block.is_table {
        builder.keep_next_table = false;
    }
}

/// Detect a glossary/margin definition box such as `Militarismus*: ...` or
/// `Speziallager: ...` (short label ending in `:` followed by a definition).
fn is_glossary_note(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 600 {
        return false;
    }
    let Some((label, body)) = trimmed.split_once(':') else {
        return false;
    };
    let label = label.trim();
    let body = body.trim();
    if label.is_empty() || label.chars().count() > 42 {
        return false;
    }
    // Avoid splitting regular sentences or exercise labels like "Aufgabe 1: ...".
    if label.contains('.') && !label.contains('*') && !label.contains('(') {
        return false;
    }
    if explicit_label_from_line(trimmed).is_some() {
        return false;
    }
    let words = label.split_whitespace().count();
    let starts_upper = label.chars().next().is_some_and(char::is_uppercase);
    // Allow either inline definitions ("Militarismus*: ...") or standalone
    // callout box headers ("Speziallager:") emitted as their own block.
    if body.is_empty() {
        return words <= 3 && starts_upper;
    }
    body.chars().count() >= 4 && words <= 4 && label.chars().next().is_some_and(char::is_alphabetic)
}

/// Detect a standalone photo/illustration caption (`... Foto, 1946.` or `... Foto.`).
fn is_photo_caption(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 260 {
        return false;
    }
    let lower = trimmed.to_lowercase();
    let tail = lower
        .trim_end_matches(['.', ')', ' '])
        .split(['.', ';', '!', '?'])
        .next_back()
        .unwrap_or("")
        .trim();
    [
        "foto",
        "photo",
        "karikatur",
        "szenenfoto",
        "plakat",
        "gemälde",
    ]
    .iter()
    .any(|marker| {
        tail == *marker
            || tail
                .strip_prefix(marker)
                .is_some_and(|rest| rest.starts_with([',', ' ', '/']))
    })
}

/// Split an explanation paragraph that ends with an inline numbered task
/// (e.g. `"...sichtbar gemacht werden. 2 Berichtet über den Nürnberger Prozess."`).
fn split_trailing_numbered_task(text: &str) -> Option<Vec<String>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    // Skip leading tasks; `split_inline_numbered_tasks` handles those.
    if text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .and_then(numbered_imperative_label)
        .is_some()
    {
        return None;
    }
    for index in 1..chars.len() {
        if !chars[index].1.is_ascii_digit() || !chars[index - 1].1.is_whitespace() {
            continue;
        }
        let mut cursor = index;
        let mut digits = String::new();
        while cursor < chars.len() && chars[cursor].1.is_ascii_digit() && digits.len() < 3 {
            digits.push(chars[cursor].1);
            cursor += 1;
        }
        if digits.is_empty() || digits.len() > 2 {
            continue;
        }
        let mut boundary = index;
        while boundary > 0 && chars[boundary - 1].1.is_whitespace() {
            boundary -= 1;
        }
        if boundary < 20 {
            continue;
        }
        let prev = chars[boundary - 1].1;
        if !matches!(prev, '.' | '!' | '?' | '"' | '”' | '’' | '»') {
            continue;
        }
        // Guard against abbreviations and citations like "Nr. 2", "Abb. 3", "(l. 11).", "(p. 4)".
        let prefix = text[..chars[boundary - 1].0].trim_end();
        let last_word = prefix
            .split(|ch: char| !ch.is_alphabetic())
            .next_back()
            .unwrap_or("")
            .to_lowercase();
        if matches!(
            last_word.as_str(),
            "nr" | "abb"
                | "tab"
                | "fig"
                | "vgl"
                | "bd"
                | "s"
                | "z"
                | "b"
                | "u"
                | "a"
                | "d"
                | "h"
                | "l"
                | "ll"
                | "p"
                | "pp"
                | "v"
                | "ch"
                | "sec"
        ) {
            continue;
        }
        // Reject parenthetical references like "(l. 11)." or "(11)".
        if text[..chars[index].0].trim_end().ends_with('(') {
            continue;
        }
        let tail = text[chars[index].0..].trim();
        if numbered_imperative_label(tail).as_deref() == Some(digits.as_str()) {
            let head = text[..chars[index].0].trim();
            if !head.is_empty() && !tail.is_empty() {
                return Some(vec![head.to_string(), tail.to_string()]);
            }
        }
    }
    None
}

/// Split a paragraph that contains several consecutive numbered tasks.
///
/// Requires the block to start with a numbered task, then a sentence boundary
/// followed by `N+1` and another task-looking line. That keeps ordinary
/// numbered lists, dates and inline enumerations inside one task intact while
/// fixing layout-merged textbook exercises.
fn split_inline_numbered_tasks(text: &str) -> Option<Vec<String>> {
    let first_line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let first_label = numbered_imperative_label(first_line)?;
    let mut expected: u32 = first_label.parse().ok()?;
    if expected == 0 {
        return None;
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut cuts: Vec<usize> = Vec::new();
    let mut index = 1usize;
    while index < chars.len() {
        let digit = chars[index].1;
        if digit.is_ascii_digit() && chars[index - 1].1.is_whitespace() {
            let marker_start = index;
            let mut cursor = index;
            let mut digits = String::new();
            while cursor < chars.len() && chars[cursor].1.is_ascii_digit() && digits.len() < 3 {
                digits.push(chars[cursor].1);
                cursor += 1;
            }
            if digits.len() <= 2 && digits.parse::<u32>().ok() == Some(expected + 1) {
                // Check the whole rest of this line, not just the first word:
                // tasks such as "2 Es hat Überlegungen gegeben ... Diskutiert ..."
                // start with a declarative sentence before their imperative.
                let mut line_end = marker_start;
                while line_end < chars.len() && chars[line_end].1 != '\n' {
                    line_end += 1;
                }
                let segment: String = chars[marker_start..line_end]
                    .iter()
                    .map(|(_, character)| *character)
                    .collect();
                if numbered_imperative_label(&segment).as_deref() == Some(digits.as_str()) {
                    let mut boundary_index = marker_start;
                    let mut newline = false;
                    while boundary_index > 0 && chars[boundary_index - 1].1.is_whitespace() {
                        if chars[boundary_index - 1].1 == '\n' {
                            newline = true;
                        }
                        boundary_index -= 1;
                    }
                    let punctuation = boundary_index > 0
                        && matches!(
                            chars[boundary_index - 1].1,
                            '.' | '!' | '?' | '"' | '”' | '’' | '»'
                        );
                    if punctuation || newline {
                        cuts.push(chars[marker_start].0);
                        expected += 1;
                        index = line_end.max(marker_start + 1);
                        continue;
                    }
                }
            }
        }
        index += 1;
    }
    if cuts.is_empty() {
        return None;
    }
    let mut parts = Vec::with_capacity(cuts.len() + 1);
    let mut start = 0usize;
    for cut in cuts {
        let part = text[start..cut].trim();
        if !part.is_empty() {
            parts.push(part.to_string());
        }
        start = cut;
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        parts.push(tail.to_string());
    }
    (parts.len() > 1).then_some(parts)
}

fn parse_span(value: &str) -> Option<(u32, u32)> {
    let mut parts = value.trim().split('-');
    let start = parts.next()?.trim().parse::<u32>().ok()?;
    let end = match parts.next() {
        Some(part) => part.trim().parse::<u32>().ok()?,
        None => start,
    };
    if parts.next().is_some() {
        return None;
    }
    Some((start.min(end), start.max(end)))
}

fn merge_spans(a: &str, b: &str) -> Option<String> {
    let (a_start, a_end) = parse_span(a)?;
    let (b_start, b_end) = parse_span(b)?;
    let start = a_start.min(b_start);
    let end = a_end.max(b_end);
    Some(if start == end {
        start.to_string()
    } else {
        format!("{start}-{end}")
    })
}

/// Fold fragments below the health threshold (chart title + source lines,
/// impressum fields, a short heading continuation) into the next passage of
/// the same chapter. Keeping them as 12-token units makes search noisy and
/// triggers `tiny_units` warnings without any real content problem.
fn is_footer_only_text(text: &str) -> bool {
    let words: Vec<String> = text
        .split(|ch: char| ch.is_whitespace() || ch == '-')
        .filter(|part| !part.is_empty())
        .map(|part| part.to_lowercase())
        .collect();
    if words.is_empty() || words.len() > 8 {
        return false;
    }
    const NUM_WORDS: &[&str] = &[
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
        "twenty",
        "thirty",
        "forty",
        "fifty",
        "sixty",
        "seventy",
        "eighty",
        "ninety",
        "hundred",
        "and",
    ];
    let has_number_word = words.iter().any(|w| {
        w.contains("hundred") || w.ends_with("ty") || w.ends_with("teen") || w.contains("hundert")
    });
    let all_footer_tokens = words.iter().all(|w| {
        w.chars().all(|c| c.is_ascii_digit())
            || NUM_WORDS.contains(&w.as_str())
            || (w.contains("hundert") && w.chars().all(|c| c.is_alphabetic()))
    });
    all_footer_tokens && (has_number_word || words.len() == 1)
}

fn can_merge_tiny_chunks(
    prev: &Chunk,
    chunk: &Chunk,
    combined_chars: usize,
    target_chars: usize,
) -> bool {
    if combined_chars > target_chars || prev.kind != chunk.kind {
        return false;
    }
    // Only genuine explanation/vocabulary fragments enter tiny-chunk cleanup.
    // Exercise, solution, table and assessment units keep their boundaries.
    if !matches!(prev.kind.as_str(), "explanation" | "vocabulary") {
        return false;
    }
    if prev.chapter != chunk.chapter || prev.section != chunk.section {
        return false;
    }
    if prev.exercise_label.is_some() || chunk.exercise_label.is_some() {
        return false;
    }
    // Merge a tiny previous fragment forward or a trailing tiny fragment back
    // into the preceding sibling of the same (chapter, section, kind).
    prev.tokens < 30 || chunk.tokens < 30
}

fn merge_chunk_into(prev: &mut Chunk, chunk: Chunk) {
    prev.text.push_str("\n\n");
    prev.text.push_str(&chunk.text);
    prev.tokens = (prev.text.chars().count() / 4).max(1) as u32;
    prev.text_hash = content_hash(&prev.text);
    let pages = merge_spans(&prev.pages, &chunk.pages).unwrap_or_else(|| prev.pages.clone());
    prev.pages = pages;
    if prev.printed_pages != chunk.printed_pages {
        prev.printed_pages = match (&prev.printed_pages, &chunk.printed_pages) {
            (Some(a), Some(b)) => merge_spans(a, b).or_else(|| Some(a.clone())),
            (Some(a), None) => Some(a.clone()),
            (None, Some(b)) => Some(b.clone()),
            (None, None) => None,
        };
    }
    prev.block_ids.extend(chunk.block_ids);
}

fn merge_tiny_chunks(slug: &str, chunks: Vec<Chunk>, target_chars: usize) -> Vec<Chunk> {
    let mut merged: Vec<Chunk> = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        if chunk.tokens < 15 && is_footer_only_text(&chunk.text) {
            continue;
        }
        if let Some(prev) = merged.last_mut() {
            let combined_chars = prev.text.chars().count() + 2 + chunk.text.chars().count();
            if can_merge_tiny_chunks(prev, &chunk, combined_chars, target_chars) {
                merge_chunk_into(prev, chunk);
                continue;
            }
        }
        merged.push(chunk);
    }
    let mut seen = HashSet::new();
    for chunk in &mut merged {
        let hash = content_hash(&format!(
            "{}\n{}\n{}\n{}\n{}",
            chunk.chapter.as_deref().unwrap_or_default(),
            chunk.section.as_deref().unwrap_or_default(),
            chunk.pages,
            chunk.kind,
            chunk.text.trim()
        ));
        let mut id = format!("{slug}-{}", &hash[..12]);
        let mut suffix = 2;
        while !seen.insert(id.clone()) {
            id = format!("{slug}-{}-{suffix}", &hash[..12]);
            suffix += 1;
        }
        chunk.chunk_id = id;
    }
    merged
}

/// Pull an exercise label from a unit: prefer an explicit keyword-prefixed
/// label anywhere in the unit, falling back to a leading numbered line in the
/// opening lines.
fn extract_exercise_label(text: &str) -> Option<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if let Some(label) = lines
        .iter()
        .find_map(|line| explicit_label_from_line(line).or_else(|| numbered_imperative_label(line)))
    {
        return Some(label);
    }
    if let Some(label) = numbered_heading_with_task_prompt(&lines) {
        return Some(label);
    }
    lines.into_iter().take(5).find_map(label_from_line)
}

/// Match EFL/textbook layouts where the numbered title and the task prompt sit
/// on separate lines (e.g. "1 On the way to Sydney\n\nSkim the text...").
fn numbered_heading_with_task_prompt(lines: &[&str]) -> Option<String> {
    let first = *lines.first()?;
    let digits: String = first.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    let after = &first[digits.len()..];
    let rest = if let Some(r) = after.strip_prefix('.').or_else(|| after.strip_prefix(')')) {
        r.trim_start()
    } else if after.starts_with(char::is_whitespace) {
        after.trim_start()
    } else {
        return None;
    };
    if rest.is_empty() || rest.chars().count() > 80 {
        return None;
    }
    let has_prompt = lines.iter().skip(1).take(3).any(|line| {
        let stripped = line.trim_start_matches(['•', '-', '–', ' ']);
        let has_subtask_prefix = stripped.starts_with("a)") || stripped.starts_with("a.");
        let probe = stripped
            .strip_prefix("a)")
            .or_else(|| stripped.strip_prefix("a."))
            .unwrap_or(stripped)
            .trim_start();
        let word: String = probe
            .chars()
            .take_while(|ch| ch.is_alphabetic())
            .collect::<String>()
            .to_lowercase();
        // "a) In groups of three, ... examine the poems" starts with a
        // preposition but is still a subtask. Requiring the a)/a. prefix keeps
        // ordinary poem/quote lines containing verbs like "write" out.
        let inner_task = has_subtask_prefix
            && word_tokens_lower(probe)
                .iter()
                .take(16)
                .any(|token| is_task_verb(token));
        is_task_verb(&word)
            || inner_task
            || (probe.ends_with('?')
                && probe.chars().count() >= 12
                && (INTERROGATIVE_TASK_STARTS.contains(&word.as_str())
                    || QUESTION_TASK_STARTS.contains(&word.as_str())))
    });
    has_prompt.then_some(digits)
}

/// Numbered declarative item used by worksheets and answer keys, e.g.
/// `1. The workers close the zoo at 9 pm.` Digits must be followed by `.`/`)`
/// so bare page numbers and year mentions never trigger a split.
fn starts_numbered_item(text: &str) -> bool {
    let Some(first) = text.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return false;
    };
    let digits: String = first.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 2 {
        return false;
    }
    let after = &first[digits.len()..];
    let Some(rest) = after
        .strip_prefix('.')
        .or_else(|| after.strip_prefix(')'))
        .map(str::trim_start)
    else {
        return false;
    };
    if rest.chars().count() < 8 || !rest.chars().any(char::is_alphabetic) {
        return false;
    }
    let first_word: String = rest
        .chars()
        .take_while(|ch| ch.is_alphabetic())
        .collect::<String>()
        .to_lowercase();
    !matches!(
        first_word.as_str(),
        "schritt" | "step" | "phase" | "etappe" | "seite" | "page"
    )
}

fn starts_explicit_exercise(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .is_some_and(|line| {
            explicit_label_from_line(line).is_some() || numbered_imperative_label(line).is_some()
        })
}

const IMPERATIVE_TASK_VERBS: &[&str] = &[
    // German textbook tasks (both singular "du" and plural "ihr" forms)
    "analysiere",
    "analysiert",
    "arbeite",
    "arbeitet",
    "beantworte",
    "beantwortet",
    "begründe",
    "begründet",
    "begrunde",
    "begrundet",
    "berechne",
    "berechnet",
    "berichte",
    "berichtet",
    "beschreibe",
    "beschreibt",
    "bestimme",
    "bestimmt",
    "beurteile",
    "beurteilt",
    "diskutiere",
    "diskutiert",
    "ergänze",
    "ergänzt",
    "erganze",
    "erganzt",
    "erkläre",
    "erklärt",
    "erklare",
    "erklart",
    "erkundige",
    "erkundigt",
    "ermittle",
    "ermittelt",
    "fasse",
    "fasst",
    "formuliere",
    "formuliert",
    "interpretiere",
    "interpretiert",
    "kategorisiere",
    "kategorisiert",
    "lies",
    "lest",
    "löse",
    "löst",
    "lose",
    "lost",
    "nenne",
    "nennt",
    "notiere",
    "notiert",
    "ordne",
    "ordnet",
    "recherchiere",
    "recherchiert",
    "stelle",
    "stellt",
    "überprüfe",
    "überprüft",
    "uberprufe",
    "uberpruft",
    "untersuche",
    "untersucht",
    "vergleiche",
    "vergleicht",
    "werte",
    "wertet",
    // Additional common German textbook task verbs (singular "du" / plural "ihr").
    "befragt",
    "befrage",
    "betrachtet",
    "betrachte",
    "bewertet",
    "bewerte",
    "beschriftet",
    "beschrifte",
    "bittet",
    "bringt",
    "bringe",
    "entwerft",
    "entwirf",
    "addiere",
    "subtrahiere",
    "multipliziere",
    "dividiere",
    "kürze",
    "kurze",
    "fülle",
    "fuelle",
    "verbinde",
    "verbindet",
    "streiche",
    "unterstreiche",
    "unterstreicht",
    "markiere",
    "markiert",
    "rechne",
    "entnehmt",
    "entnimm",
    "erarbeitet",
    "erarbeite",
    "erläutert",
    "erläutere",
    "erklärt",
    "erstellt",
    "erstelle",
    "erkundet",
    "erkunde",
    "bearbeitet",
    "bearbeite",
    "schildert",
    "schildere",
    "verfasst",
    "verfasse",
    "fertigt",
    "fertige",
    "findet",
    "finde",
    "fragt",
    "frage",
    "führt",
    "führe",
    "gebt",
    "gib",
    "gestaltet",
    "gestalte",
    "haltet",
    "halte",
    "informiert",
    "informiere",
    "klärt",
    "kläre",
    "legt",
    "lege",
    "listet",
    "liste",
    "nehmt",
    "nimm",
    "prüft",
    "prüfe",
    "sammelt",
    "sammele",
    "schaut",
    "schaue",
    "schreibt",
    "schreibe",
    "setzt",
    "setze",
    "spielt",
    "spiele",
    "sucht",
    "suche",
    "tragt",
    "trage",
    "überlegt",
    "überlege",
    "übertragt",
    "übertrage",
    "unterscheidet",
    "unterscheide",
    "verfolgt",
    "verfolge",
    "versucht",
    "versuche",
    "vermutet",
    "vermute",
    "wiederholt",
    "wiederhole",
    "zeigt",
    "zeige",
    "zeichnet",
    "zeichne",
    // English textbook tasks
    "examine",
    "evaluate",
    "investigate",
    "justify",
    "label",
    "outline",
    "predict",
    "present",
    "research",
    "sort",
    "state",
    "analyse",
    "analyze",
    "answer",
    "calculate",
    "check",
    "choose",
    "collect",
    "compare",
    "complete",
    "create",
    "decide",
    "describe",
    "design",
    "discuss",
    "explain",
    "fill",
    "find",
    "give",
    "identify",
    "imagine",
    "list",
    "listen",
    "look",
    "make",
    "match",
    "name",
    "prepare",
    "read",
    "rewrite",
    "say",
    "scan",
    "skim",
    "solve",
    "summarize",
    "take",
    "talk",
    "think",
    "translate",
    "try",
    "use",
    "work",
    "write",
];

const INTERROGATIVE_TASK_STARTS: &[&str] = &[
    "warum",
    "wieso",
    "weshalb",
    "wie",
    "was",
    "wer",
    "wen",
    "wem",
    "wessen",
    "welche",
    "welcher",
    "welches",
    "welchen",
    "welchem",
    "wo",
    "wann",
    "woher",
    "wohin",
    "inwiefern",
    "inwieweit",
    // English question words (named subtasks and numbered questions)
    "how",
    "what",
    "why",
    "who",
    "which",
    "where",
    "when",
    "whose",
    "whom",
];

const QUESTION_TASK_STARTS: &[&str] = &[
    // German auxiliaries that open a question-shaped task.
    "ist", "sind", "war", "waren", "kann", "können", "muss", "müssen", "soll", "sollen", "will",
    "wollen", "hat", "haben", "wird", "werden", "gibt", "gilt", "darf", "dürfen",
    // English auxiliaries.
    "is", "are", "was", "were", "do", "does", "did", "can", "could", "should", "would", "has",
    "have", "had",
];

const ADDRESS_WORDS: &[&str] = &[
    "euch", "euer", "eure", "eurer", "euren", "eurem", "du", "dir", "dich", "dein", "deine",
    "deiner", "deinen", "deinem", "you", "your", "yours",
];

/// OCR-confusable single-letter substitutions. Kept narrow so ordinary nouns
/// ("Entwurf", "Arbeit") never match a similar imperative ("entwirf", "arbeite").
fn is_ocr_confusable(a: char, b: char) -> bool {
    matches!(
        (a, b),
        ('e', 'f') | ('f', 'e') | ('i', 'l') | ('l', 'i') | ('b', 'ß') | ('ß', 'b')
    )
}

/// Exact imperative verb, or a same-length word differing by one OCR-confusable
/// letter ("Frarbeitet" -> "erarbeitet").
fn is_task_verb(word: &str) -> bool {
    if IMPERATIVE_TASK_VERBS.contains(&word) {
        return true;
    }
    let letters: Vec<char> = word.chars().collect();
    if letters.len() < 7 {
        return false;
    }
    IMPERATIVE_TASK_VERBS.iter().any(|verb| {
        let candidate: Vec<char> = verb.chars().collect();
        if candidate.len() != letters.len() {
            return false;
        }
        let diffs: Vec<(char, char)> = letters
            .iter()
            .zip(candidate.iter())
            .filter(|(a, b)| a != b)
            .map(|(a, b)| (*a, *b))
            .collect();
        matches!(diffs.as_slice(), [(a, b)] if is_ocr_confusable(*a, *b))
    })
}

fn word_tokens_lower(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphabetic())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

/// A question-shaped caption credit ("Wer fordert ...? Karikatur, 1931.") is
/// image metadata, not an exercise task.
fn has_caption_credit_after_question(rest: &str) -> bool {
    let Some((_, tail)) = rest.split_once('?') else {
        return false;
    };
    let visual = [
        "foto",
        "photo",
        "karikatur",
        "szenenfoto",
        "titelblatt",
        "gemälde",
        "zeichnung",
        "stich",
        "plakat",
        "illustration",
        "abb",
        "abbildung",
        "karte",
        "grafik",
    ];
    if word_tokens_lower(tail)
        .iter()
        .any(|token| visual.contains(&token.as_str()))
    {
        return true;
    }
    tail.split_whitespace().last().is_some_and(|word| {
        let digits: String = word.chars().filter(|ch| ch.is_ascii_digit()).collect();
        digits.len() == 4 && word.ends_with(digits.as_str())
    })
}

/// Matches numbered textbook tasks such as `1 Berichtet über...`, `2. Explain...`,
/// question tasks (`4 Warum ...?`) and prompts that address the reader
/// (`5 Auch heute ... Informiert euch ...`) without falsely triggering on dates
/// (`7.Oktober`) or years (`1945`).
fn numbered_imperative_label(line: &str) -> Option<String> {
    let trimmed = line.trim();
    let digits: String = trimmed
        .chars()
        .take_while(|ch| ch.is_ascii_digit())
        .collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    let after = &trimmed[digits.len()..];
    // Reject parenthetical citations like "(l. 11). If you quote..." and decimal
    // section headings like "2.3 Educational Standards ...?".
    if after.starts_with(").")
        || after.starts_with("),")
        || after.starts_with(");")
        || (after.starts_with('.') && after[1..].starts_with(|c: char| c.is_ascii_digit()))
    {
        return None;
    }
    let rest = if let Some(r) = after.strip_prefix('.').or_else(|| after.strip_prefix(')')) {
        r
    } else if after.starts_with(char::is_whitespace) {
        after
    } else {
        return None;
    };
    let rest = rest.trim_start();
    let first_word: String = rest
        .chars()
        .take_while(|ch| ch.is_alphabetic())
        .collect::<String>()
        .to_lowercase();
    // Method-guide step labels ("1. Schritt: ...", "Step 1: ...") are not
    // standalone exercise numbers; treating them as exercises creates
    // duplicate page-scoped labels when paired with task "1 ...".
    if matches!(first_word.as_str(), "schritt" | "step" | "phase" | "etappe") {
        return None;
    }
    if is_task_verb(&first_word) {
        return Some(digits);
    }
    // Question-shaped numbered items ("4 Aus wessen Perspektive ...?") are
    // tasks. Top-level chapter titles are protected separately by
    // `heading_looks_like_task_prompt`, and TOC entries are normalised by
    // their canonical `contents` role after chunking.
    if rest.contains('?') && !has_caption_credit_after_question(rest) {
        return Some(digits);
    }
    let tokens = word_tokens_lower(rest);
    let addresses_reader = tokens
        .iter()
        .any(|token| ADDRESS_WORDS.contains(&token.as_str()));
    if addresses_reader && tokens.iter().any(|token| is_task_verb(token)) {
        return Some(digits);
    }
    None
}

fn explicit_label_from_line(line: &str) -> Option<String> {
    let line = line.trim();
    let lower = line.to_lowercase();
    for prefix in ["aufgabe", "task", "exercise", "übung", "uebung"] {
        if lower.starts_with(prefix) {
            let rest = line[prefix.len()..].trim_start();
            let label: String = rest
                .chars()
                .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
                .collect();
            let label = label.trim_matches('.').to_string();
            if !label.is_empty() {
                return Some(label);
            }
        }
    }
    None
}

fn label_from_line(line: &str) -> Option<String> {
    if let Some(label) = explicit_label_from_line(line) {
        return Some(label);
    }
    let line = line.trim();

    let label: String = line
        .chars()
        .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
        .collect();
    let label = label.trim_matches('.').to_string();
    if label.is_empty() {
        return None;
    }
    let remainder = line[label.len()..].trim_start();
    // A bare `13` in the margin is usually a page number, not an exercise.
    // Dotted labels such as `5.4` are safe even when they stand alone.
    if (remainder.is_empty() && label.contains('.'))
        || remainder.starts_with('.')
        || remainder.starts_with(')')
        || remainder.starts_with(' ')
    {
        Some(label)
    } else {
        None
    }
}

/// Link solution units to a matching exercise in the same chapter first,
/// falling back to a unique book-wide exercise label (for answer-key sections).
///
/// Bare numeric labels (`1`, `2`, ...) are ambiguous when a book has many
/// exercise pages, so after matching they are scoped to a citation page
/// (`225.1` on printed page 225, or `p227.1` using the scan page when no
/// printed number exists). Solutions that link to an exercise inherit the
/// exercise's scoped label so `lore exercise <label>` keeps finding both.
fn attach_solution_links(chunks: &mut [Chunk]) {
    use std::collections::hash_map::Entry;

    // Both levels track ambiguity explicitly: `None` means two or more
    // exercises share the key, so a solution must stay unlinked.
    let mut by_chapter: std::collections::HashMap<(Option<String>, String), Option<usize>> =
        std::collections::HashMap::new();
    let mut book_wide: std::collections::HashMap<String, Option<usize>> =
        std::collections::HashMap::new();

    for (index, chunk) in chunks.iter().enumerate() {
        if chunk.kind != "exercise" {
            continue;
        }
        let Some(label) = &chunk.exercise_label else {
            continue;
        };
        match by_chapter.entry((chunk.chapter.clone(), label.clone())) {
            Entry::Vacant(slot) => {
                slot.insert(Some(index));
            }
            Entry::Occupied(mut slot) => {
                // Two exercises with the same label in one chapter are
                // ambiguous; do not silently prefer the first one.
                slot.insert(None);
            }
        }
        match book_wide.get_mut(label) {
            None => {
                book_wide.insert(label.clone(), Some(index));
            }
            Some(slot) => {
                // Ambiguous across chapters unless dotted (e.g. `5.4`), which
                // stays linked to the first match only when unique.
                *slot = None;
            }
        }
    }

    let mut solution_matches: Vec<(usize, Option<usize>)> = Vec::new();
    for (index, chunk) in chunks.iter().enumerate() {
        if chunk.kind != "solution" {
            continue;
        }
        let Some(label) = &chunk.exercise_label else {
            continue;
        };
        let chapter_match = by_chapter
            .get(&(chunk.chapter.clone(), label.clone()))
            .copied()
            .flatten();
        let matched = chapter_match.or_else(|| book_wide.get(label).and_then(|value| *value));
        solution_matches.push((index, matched));
    }

    for chunk in chunks.iter_mut() {
        scope_bare_exercise_label(chunk);
    }

    for (solution_index, matched) in solution_matches {
        let Some(exercise_index) = matched else {
            continue;
        };
        let exercise_id = chunks[exercise_index].chunk_id.clone();
        let exercise_label = chunks[exercise_index].exercise_label.clone();
        chunks[solution_index].solution_unit_id = Some(exercise_id);
        if chunks[solution_index].exercise_label.is_some() {
            chunks[solution_index].exercise_label = exercise_label;
        }
    }
}

/// Give bare numeric exercise labels a page scope so they stay unambiguous.
/// Explicit dotted labels (`5.4`) are already scoped and kept as-is.
fn scope_bare_exercise_label(chunk: &mut Chunk) {
    let Some(label) = chunk.exercise_label.clone() else {
        return;
    };
    if label.is_empty() || !label.chars().all(|ch| ch.is_ascii_digit()) {
        return;
    }
    let printed_prefix = chunk
        .printed_pages
        .as_deref()
        .and_then(|pages| pages.split('-').next())
        .map(str::trim)
        .filter(|page| !page.is_empty() && page.chars().all(|ch| ch.is_ascii_digit()))
        .map(str::to_string);
    let prefix = printed_prefix.unwrap_or_else(|| {
        let scan_page = chunk
            .pages
            .split('-')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string();
        format!("p{scan_page}")
    });
    chunk.exercise_label = Some(format!("{prefix}.{label}"));
}

/// Normalise a heading into exact word tokens. This avoids the substring traps
/// the old classifier had: "Lösungsmenge" is not a solution section,
/// "Grundbegriffe" is not a vocabulary list, and "Examen" is not an exam.
fn tokens(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

fn has_any_token(tokens: &HashSet<String>, words: &[&str]) -> bool {
    words.iter().any(|word| tokens.contains(*word))
}

fn has_phrase(text: &str, phrases: &[&str]) -> bool {
    let padded = format!(
        " {} ",
        text.to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    );
    phrases
        .iter()
        .any(|phrase| padded.contains(&format!(" {phrase} ")))
}

/// A heading is a solutions section only when it is short and either starts
/// with the solution word or names exercises/answers. Prose titles such as
/// “Frieden – die einzige Lösung für die Zukunft” must stay explanations.
fn is_solution_heading(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() > 6 {
        return false;
    }
    let lower = text.to_lowercase();
    let actual = tokens(&lower);
    let solution_word = actual.iter().any(|word| {
        matches!(
            word.as_str(),
            "solution" | "solutions" | "lösung" | "lösungen" | "loesung" | "loesungen"
        )
    });
    if !solution_word {
        return false;
    }
    if words.len() <= 2
        || lower.trim_start().starts_with("lösung")
        || lower.trim_start().starts_with("loesung")
    {
        return true;
    }
    [
        "aufgabe",
        "aufgaben",
        "übung",
        "übungen",
        "exercise",
        "exercises",
        "answer",
        "answers",
        "key",
        "manual",
    ]
    .iter()
    .any(|word| actual.contains(*word))
}

fn is_worked_example_heading(text: &str) -> bool {
    let lower = text.trim().to_lowercase();
    [
        "beispielhafte beantwortung",
        "musterlösung",
        "musterloesung",
        "beispielantwort",
        "beispiel einer textanalyse",
        "sample answer",
        "model answer",
        "worked example",
        "example answer",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

fn classify(chapter: Option<&str>, section: Option<&str>) -> &'static str {
    let text = format!(
        "{} {}",
        chapter.unwrap_or_default(),
        section.unwrap_or_default()
    );
    let words = tokens(&text);

    let is_curriculum_mandate = has_phrase(
        &text,
        &[
            "ziele und aufgaben",
            "aufgaben und ziele",
            "aufgaben des faches",
            "aims and objectives",
        ],
    );
    let is_grammar_question_heading = has_phrase(
        &text,
        &[
            "questions and negatives",
            "questions with",
            "negatives with",
            "question tags",
            "question words",
            "wh-questions",
            "indirect questions",
            "yes/no questions",
            "questions (fragen)",
            "fragen (questions)",
        ],
    );
    let is_german_compound_task = words.iter().any(|w| {
        matches!(
            w.as_str(),
            "reflexionsaufgabe"
                | "reflexionsaufgaben"
                | "übungsaufgabe"
                | "übungsaufgaben"
                | "uebungsaufgabe"
                | "uebungsaufgaben"
                | "transferaufgabe"
                | "transferaufgaben"
                | "lernaufgabe"
                | "lernaufgaben"
                | "hausaufgabe"
                | "hausaufgaben"
                | "zusatzaufgabe"
                | "zusatzaufgaben"
                | "wahlaufgabe"
                | "wahlaufgaben"
                | "arbeitsaufgabe"
                | "arbeitsaufgaben"
                | "schreibaufgabe"
                | "schreibaufgaben"
                | "beobachtungsaufgabe"
                | "beobachtungsaufgaben"
                | "leseverstehensaufgabe"
                | "hörverstehensaufgabe"
                | "hoerverstehensaufgabe"
        )
    });

    // Exact tokens only. Plurals are listed explicitly so "Aufgaben" matches
    // but "Aufgabenheft" and "Lösungsmenge" do not.
    if chapter.is_some_and(is_solution_heading) || section.is_some_and(is_solution_heading) {
        "solution"
    } else if section.is_some_and(is_worked_example_heading) {
        // Worked examples may mention "Fragen"/"questions" in their heading;
        // defer to Builder::flush so the example itself becomes "solution"
        // while subsequent numbered tasks stay "exercise".
        "explanation"
    } else if !is_curriculum_mandate
        && !is_grammar_question_heading
        && (is_german_compound_task
            || has_any_token(
                &words,
                &[
                    "exercise",
                    "exercises",
                    "übung",
                    "übungen",
                    "uebung",
                    "uebungen",
                    "aufgabe",
                    "aufgaben",
                    "worksheet",
                    "worksheets",
                    "practice",
                    "task",
                    "tasks",
                    "questions",
                    "fragen",
                    "wiederholungsfragen",
                    "kontrollfragen",
                    "problems",
                ],
            )
            || has_phrase(
                &text,
                &[
                    "review questions",
                    "practice questions",
                    "study questions",
                    "check your understanding",
                ],
            ))
    {
        "exercise"
    } else if has_any_token(
        &words,
        &[
            "summary",
            "summaries",
            "zusammenfassung",
            "review",
            "recap",
            "fazit",
            "takeaways",
        ],
    ) || has_phrase(&text, &["key takeaways"])
    {
        "summary"
    } else if has_any_token(
        &words,
        &[
            "vocabulary",
            "wortschatz",
            "vokabeln",
            "glossary",
            "glossar",
            "lexikon",
            "register",
            "index",
            "dictionary",
            "worterklärungen",
            "worterklaerungen",
            "begriffe",
            "fachbegriffe",
            "definitions",
            "definitionen",
        ],
    ) || has_phrase(&text, &["key terms", "key concepts", "wichtige begriffe"])
    {
        "vocabulary"
    } else if has_any_token(
        &words,
        &[
            "test",
            "tests",
            "exam",
            "exams",
            "quiz",
            "quizzes",
            "klausur",
            "klausuren",
            "assessment",
            "prüfung",
            "prüfungen",
            "pruefung",
            "pruefungen",
            "lernzielkontrolle",
            "selbsttest",
        ],
    ) {
        "assessment"
    } else if has_any_token(&words, &["table", "tables", "tabelle", "tabellen"]) {
        "table"
    } else {
        "explanation"
    }
}

fn heading_looks_like_task_prompt(text: &str, level: u8) -> bool {
    // Level-1 page-opening headings are chapter/section titles even when they
    // are phrased as questions ("8. Wahrheit oder Manipulation?").
    if level <= 1 {
        return false;
    }
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    numbered_imperative_label(first).is_some() || explicit_label_from_line(first).is_some()
}

fn normalized_material_type(value: &str) -> String {
    value.trim().to_lowercase().replace(['_', ' '], "-")
}

pub(crate) fn material_is_answer_key(value: &str) -> bool {
    let material_type = normalized_material_type(value);
    matches!(
        material_type.as_str(),
        "answer-key"
            | "answerkey"
            | "answer-sheet"
            | "answers"
            | "solutions"
            | "solution"
            | "loesung"
            | "lösung"
            | "loesungen"
            | "lösungen"
            | "musterloesung"
            | "musterlösung"
    )
}

pub(crate) fn material_is_task_sheet(value: &str) -> bool {
    let material_type = normalized_material_type(value);
    matches!(
        material_type.as_str(),
        "worksheet"
            | "work-sheet"
            | "arbeitsblatt"
            | "arbeitsblätter"
            | "arbeitsblaetter"
            | "workbook"
            | "arbeitsheft"
            | "übungsblatt"
            | "uebungsblatt"
            | "übungsblätter"
            | "uebungsblaetter"
            | "practice"
            | "exercises"
            | "exercise-sheet"
    )
}

fn has_fill_blanks(text: &str) -> bool {
    text.contains("........") || text.contains("________") || text.contains("………")
}

fn has_task_cue(text: &str) -> bool {
    text.lines().map(str::trim).any(|line| {
        let lower = line
            .trim_matches(|ch: char| !ch.is_alphanumeric())
            .to_lowercase();
        matches!(
            lower.as_str(),
            "now you"
                | "task"
                | "tasks"
                | "exercise"
                | "exercises"
                | "aufgabe"
                | "aufgaben"
                | "übung"
                | "übungen"
                | "uebung"
                | "uebungen"
                | "practice"
        ) || lower.starts_with("now you")
            || lower.starts_with("make passive")
            || lower.starts_with("rewrite ")
            || lower.starts_with("fill in")
            || lower.starts_with("complete the sentences")
    })
}

fn bullet_line_count(text: &str) -> usize {
    text.lines()
        .map(str::trim)
        .filter(|line| {
            line.starts_with(['·', '•', '-', '*'])
                && line
                    .trim_start_matches(['·', '•', '-', '*', ' '])
                    .chars()
                    .count()
                    >= 24
        })
        .count()
}

fn has_standalone_exercise_heading(text: &str) -> bool {
    text.lines().map(str::trim).any(|line| {
        if line.is_empty() || line.chars().count() > 42 {
            return false;
        }
        let lower = line
            .trim_matches(|ch: char| !ch.is_alphanumeric() && !ch.is_whitespace())
            .to_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();
        if words.is_empty() || words.len() > 3 {
            return false;
        }
        words.iter().any(|word| {
            matches!(
                *word,
                "exercise"
                    | "exercises"
                    | "task"
                    | "tasks"
                    | "übung"
                    | "übungen"
                    | "uebung"
                    | "uebungen"
            )
        }) && !lower.contains("exercise book")
    })
}

/// Classify units using the material's declared type. Worksheets and answer
/// keys rarely look like numbered textbook tasks after layout extraction, so
/// the material type is the reliable signal that these passages are exercises
/// or solutions rather than generic explanations/tables.
fn apply_material_type_classification(chunks: &mut [Chunk], material_type: &str) {
    if material_is_answer_key(material_type) {
        for chunk in chunks.iter_mut() {
            if matches!(chunk.kind.as_str(), "explanation" | "table" | "exercise") {
                chunk.kind = "solution".to_string();
                if chunk.exercise_label.is_none() {
                    chunk.exercise_label = extract_exercise_label(&chunk.text);
                }
            }
        }
        return;
    }
    if material_is_task_sheet(material_type) {
        let mut in_task_zone = false;
        for chunk in chunks.iter_mut() {
            let numbered_item = starts_numbered_item(&chunk.text);
            let starts_tasks =
                has_task_cue(&chunk.text) || has_fill_blanks(&chunk.text) || numbered_item;
            if starts_tasks {
                in_task_zone = true;
            }
            let continuation_task = in_task_zone && bullet_line_count(&chunk.text) >= 2;
            if matches!(chunk.kind.as_str(), "explanation" | "table")
                && (has_task_cue(&chunk.text)
                    || has_fill_blanks(&chunk.text)
                    || numbered_item
                    || continuation_task)
            {
                chunk.kind = "exercise".to_string();
                if chunk.exercise_label.is_none() {
                    chunk.exercise_label = extract_exercise_label(&chunk.text);
                }
            }
        }
    }
    // Slides and loose worksheets sometimes label a task inside the body
    // ("Exercise", "Combined Exercise") even when extraction finds no heading
    // that the heading classifier can use.
    for chunk in chunks.iter_mut() {
        if chunk.kind == "explanation" && has_standalone_exercise_heading(&chunk.text) {
            chunk.kind = "exercise".to_string();
            if chunk.exercise_label.is_none() {
                chunk.exercise_label = extract_exercise_label(&chunk.text);
            }
        }
    }
}

/// Method/tip boxes often contain numbered imperative sentences ("1 Use a
/// standard font...") that are guidance, not exercises to hand to a class.
/// Returning true suppresses exercise splitting and labelling for those
/// sections only; regular task headings are unaffected.
fn is_guidance_section(section: Option<&str>) -> bool {
    let Some(section) = section else {
        return false;
    };
    let lower = section.trim().to_lowercase();
    if lower.is_empty() {
        return false;
    }
    const CONTAINS: &[&str] = &[
        "text layout",
        "text formatting",
        "text formatierung",
        "textgestaltung",
        "checklist",
        "check function",
        "checkliste",
        "how to ",
        "how-to",
        "schreibhinweis",
    ];
    CONTAINS.iter().any(|cue| lower.contains(cue))
}

/// A block starting with an explicit exercise label (`Aufgabe 1`, `Exercise 2`)
/// or containing numbered/lettered task items is an exercise, while dated
/// historical chronologies (`1. 1789...`, `2. 1791...`) stay explanations.
fn looks_like_exercise(text: &str) -> bool {
    let first_line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if first_line.eq_ignore_ascii_case("inhaltsverzeichnis")
        || first_line.eq_ignore_ascii_case("table of contents")
        || first_line.eq_ignore_ascii_case("inhalt")
        || first_line.eq_ignore_ascii_case("contents")
    {
        return false;
    }
    // Table-of-contents fragments (e.g. an entry that opens with "5. ...")
    // have many lines ending in a page number; they are navigation, not tasks.
    // Require a majority of lines to look like entries so a task passage that
    // embeds poems with printed line numbers is not mistaken for a TOC.
    let nonempty_lines = text.lines().filter(|line| !line.trim().is_empty()).count();
    let page_ref_lines = text
        .lines()
        .map(str::trim)
        .filter(|line| {
            let digits = line
                .chars()
                .rev()
                .take_while(|ch| ch.is_ascii_digit())
                .count();
            (1..=4).contains(&digits)
                && line.chars().count() > digits + 6
                && line.chars().any(|ch| ch.is_alphabetic())
        })
        .count();
    if page_ref_lines >= 4 && page_ref_lines * 2 >= nonempty_lines {
        return false;
    }
    let leading: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(6)
        .collect();
    if leading.iter().any(|line| {
        explicit_label_from_line(line).is_some() || numbered_imperative_label(line).is_some()
    }) {
        return true;
    }
    // EFL/textbook format: "3 Identity - two perspectives" followed by
    // "a) Read the two poems..." / "b) ..." subtasks. The numbered title is the
    // task label even though the first line itself is not imperative.
    if numbered_heading_with_task_prompt(&leading).is_some() {
        return true;
    }
    false
}

#[cfg(test)]
#[path = "chunk_tests.rs"]
mod tests;
