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

pub const PIPELINE_VERSION: &str = "0.3.1";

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

#[derive(Debug, Clone)]
pub struct ChunkOptions {
    /// Soft upper bound, in characters (~4 chars per token).
    pub target_chars: usize,
    /// Chunks with less body text than this are dropped. This only exists to
    /// discard heading-only sections; short exercise pages must survive.
    pub min_chars: usize,
}

impl Default for ChunkOptions {
    fn default() -> Self {
        Self {
            target_chars: 2_600,
            min_chars: 20,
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
}

/// Read `blocks.jsonl` (one block per line, with geometry) and group by page.
pub fn read_blocks(path: &Path) -> Result<Vec<PageDoc>> {
    let text = std::fs::read_to_string(path)?;
    let mut pages: BTreeMap<u32, (Option<String>, bool, Vec<Block>)> = BTreeMap::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let record: BlockRecord = serde_json::from_str(line)
            .map_err(|error| CoreError::msg(format!("bad block in {}: {error}", path.display())))?;

        let entry = pages.entry(record.page).or_default();
        if entry.0.is_none() {
            entry.0 = record.printed_page.clone();
        }
        if record.tier == 1 {
            entry.1 = true;
        }
        entry.2.push(Block {
            block_id: if record.block_id.is_empty() {
                None
            } else {
                Some(record.block_id)
            },
            text: record.text,
            size: record.size,
            bold: record.bold,
            heading: record.heading || record.kind == "heading",
            level: record.level,
            is_table: record.kind == "table",
        });
    }

    Ok(pages
        .into_iter()
        .map(|(page, (printed_page, ocr, blocks))| PageDoc {
            page,
            printed_page,
            ocr,
            width: 0.0,
            height: 0.0,
            blocks,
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
    seen_ids: HashSet<String>,
}

impl<'a> Builder<'a> {
    fn new(slug: &'a str) -> Self {
        Self {
            slug,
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
                prev.pop();
                prev.push_str(text);
                // `len` above already counted this block; only the popped hyphen goes.
                self.chars = self.chars.saturating_sub(1);
                self.body_chars = self.body_chars.saturating_sub(1);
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
            self.start_page = None;
            self.start_printed = None;
            self.end_printed = None;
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

        let kind = if self.kind == "explanation" && looks_like_exercise(&text) {
            "exercise"
        } else if self.kind == "explanation"
            && self.table_chars > 0
            && self.table_chars == self.body_chars
        {
            "table"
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
        self.start_page = None;
        self.start_printed = None;
        self.end_printed = None;
    }
}

pub fn chunk_book(slug: &str, pages: &[PageDoc], options: &ChunkOptions) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut builder = Builder::new(slug);

    for page in pages {
        for (block_index, block) in page.blocks.iter().enumerate() {
            let text = block.text.trim();
            if text.is_empty() {
                continue;
            }

            if block.heading {
                // A heading always starts a new section; emit what came before.
                if !builder.is_empty() {
                    builder.flush(&mut out, options.min_chars);
                }

                // Layout models sometimes label large bold chart/table titles
                // or in-page subheadings as top-level titles. Only a level-1
                // heading that opens its page gets to replace the chapter;
                // mid-page ones remain sections inside the current chapter.
                let opens_page = page.blocks[..block_index]
                    .iter()
                    .all(|earlier| earlier.text.trim().is_empty() || earlier.heading);
                if block.level <= 1 && opens_page {
                    builder.chapter = Some(text.to_string());
                    builder.section = None;
                } else {
                    builder.section = Some(text.to_string());
                }

                builder.kind = classify(builder.chapter.as_deref(), builder.section.as_deref());
                builder.push(block, page.page, page.printed_page.as_deref(), false);
                continue;
            }

            let explicit_exercise_start = !block.is_table
                && builder.body_chars >= options.min_chars
                && starts_explicit_exercise(text);
            if explicit_exercise_start
                || (builder.chars + text.chars().count() > options.target_chars
                    && builder.body_chars > 0)
            {
                builder.flush(&mut out, options.min_chars);
            }

            builder.push(block, page.page, page.printed_page.as_deref(), true);
        }

        // OCR text has no reliable paragraph flow across a page boundary.
        // Page-sized units keep citations exact and avoid mid-sentence joins.
        if page.ocr {
            builder.flush(&mut out, options.min_chars);
        }
    }

    builder.flush(&mut out, options.min_chars);
    let mut out = merge_tiny_chunks(slug, out, options.target_chars);
    attach_solution_links(&mut out);
    out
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
fn merge_tiny_chunks(slug: &str, chunks: Vec<Chunk>, target_chars: usize) -> Vec<Chunk> {
    let mut merged: Vec<Chunk> = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        if let Some(prev) = merged.last_mut() {
            let combined_chars = prev.text.chars().count() + 2 + chunk.text.chars().count();
            let can_merge = prev.tokens < 15
                && prev.kind == "explanation"
                && chunk.kind == "explanation"
                && prev.chapter == chunk.chapter
                && combined_chars <= target_chars;
            if can_merge {
                prev.text.push_str("\n\n");
                prev.text.push_str(&chunk.text);
                prev.tokens = (prev.text.chars().count() / 4).max(1) as u32;
                prev.text_hash = content_hash(&prev.text);
                let pages =
                    merge_spans(&prev.pages, &chunk.pages).unwrap_or_else(|| prev.pages.clone());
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
    if let Some(label) = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .find_map(|line| explicit_label_from_line(line).or_else(|| numbered_imperative_label(line)))
    {
        return Some(label);
    }
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .take(5)
        .find_map(label_from_line)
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
    // English textbook tasks
    "analyse",
    "analyze",
    "answer",
    "calculate",
    "choose",
    "compare",
    "complete",
    "describe",
    "discuss",
    "explain",
    "fill",
    "find",
    "identify",
    "list",
    "match",
    "name",
    "read",
    "rewrite",
    "solve",
    "summarize",
    "translate",
    "write",
];

/// Matches numbered textbook tasks such as `1 Berichtet über...` or `2. Explain...`
/// without falsely triggering on dates (`7.Oktober`) or years (`1945`).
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
    IMPERATIVE_TASK_VERBS
        .contains(&first_word.as_str())
        .then_some(digits)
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
fn attach_solution_links(chunks: &mut [Chunk]) {
    let mut by_chapter: std::collections::HashMap<(Option<String>, String), String> =
        std::collections::HashMap::new();
    let mut book_wide: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();

    for chunk in chunks.iter().filter(|chunk| chunk.kind == "exercise") {
        let Some(label) = &chunk.exercise_label else {
            continue;
        };
        by_chapter
            .entry((chunk.chapter.clone(), label.clone()))
            .or_insert_with(|| chunk.chunk_id.clone());
        match book_wide.get_mut(label) {
            None => {
                book_wide.insert(label.clone(), Some(chunk.chunk_id.clone()));
            }
            Some(slot) => {
                // Ambiguous across chapters unless dotted (e.g. `5.4`), which
                // stays linked to the first match only when unique.
                *slot = None;
            }
        }
    }

    for chunk in chunks {
        if chunk.kind == "solution"
            && let Some(label) = &chunk.exercise_label
        {
            chunk.solution_unit_id = by_chapter
                .get(&(chunk.chapter.clone(), label.clone()))
                .cloned()
                .or_else(|| book_wide.get(label).and_then(|value| value.clone()));
        }
    }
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

fn classify(chapter: Option<&str>, section: Option<&str>) -> &'static str {
    let text = format!(
        "{} {}",
        chapter.unwrap_or_default(),
        section.unwrap_or_default()
    );
    let words = tokens(&text);

    // Exact tokens only. Plurals are listed explicitly so "Aufgaben" matches
    // but "Aufgabenheft" and "Lösungsmenge" do not.
    if chapter.is_some_and(is_solution_heading) || section.is_some_and(is_solution_heading) {
        "solution"
    } else if has_any_token(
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
    ) || has_phrase(
        &text,
        &[
            "review questions",
            "practice questions",
            "study questions",
            "check your understanding",
        ],
    ) {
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
    if text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(5)
        .any(|line| {
            explicit_label_from_line(line).is_some() || numbered_imperative_label(line).is_some()
        })
    {
        return true;
    }
    let mut markers = 0usize;
    for line in text.lines() {
        let line = line.trim_start();
        let mut chars = line.chars().peekable();
        let mut digits = 0usize;
        while chars.peek().is_some_and(|ch| ch.is_ascii_digit()) {
            chars.next();
            digits += 1;
        }
        if digits > 0 && digits <= 3 && matches!(chars.next(), Some('.') | Some(')')) {
            markers += 1;
            continue;
        }

        let mut letters = 0usize;
        while chars.peek().is_some_and(|ch| ch.is_ascii_alphabetic()) {
            chars.next();
            letters += 1;
        }
        if letters == 1 && matches!(chars.next(), Some(')')) {
            markers += 1;
        }
    }
    if markers < 2 {
        return false;
    }
    if text.contains('?') {
        return true;
    }
    let words = tokens(text);
    has_any_token(
        &words,
        &[
            "aufgabe",
            "aufgaben",
            "exercise",
            "exercises",
            "task",
            "tasks",
            "übung",
            "übungen",
            "uebung",
            "uebungen",
            "explain",
            "compare",
            "complete",
            "describe",
            "discuss",
            "write",
            "rewrite",
            "answer",
            "match",
            "fill",
            "choose",
            "translate",
            "calculate",
            "solve",
            "find",
            "name",
            "summarize",
            "analyse",
            "analyze",
            "erkläre",
            "erklärt",
            "erklare",
            "vergleiche",
            "vergleicht",
            "nenne",
            "nennt",
            "beschreibe",
            "beschreibt",
            "berichte",
            "berichtet",
            "stelle",
            "stellt",
            "diskutiere",
            "diskutiert",
            "erkundige",
            "erkundigt",
            "beantworte",
            "beantwortet",
            "analysiere",
            "analysiert",
            "beurteile",
            "beurteilt",
            "ergänze",
            "ergänzt",
            "erganze",
            "berechne",
            "berechnet",
            "löse",
            "löst",
            "lose",
            "fasse",
            "fasst",
            "untersuche",
            "untersucht",
            "ordne",
            "ordnet",
            "bestimme",
            "bestimmt",
            "begründe",
            "begründet",
            "begrunde",
            "addiere",
            "kürze",
            "kurze",
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heading(text: &str, level: u8) -> Block {
        Block {
            block_id: None,
            text: text.to_string(),
            size: 18.0,
            bold: true,
            heading: true,
            level,
            is_table: false,
        }
    }

    fn body(text: &str) -> Block {
        Block {
            block_id: None,
            text: text.to_string(),
            size: 10.0,
            bold: false,
            heading: false,
            level: 0,
            is_table: false,
        }
    }

    fn table_block(text: &str) -> Block {
        Block {
            block_id: None,
            text: text.to_string(),
            size: 10.0,
            bold: false,
            heading: false,
            level: 0,
            is_table: true,
        }
    }

    fn page(number: u32, blocks: Vec<Block>) -> PageDoc {
        PageDoc {
            page: number,
            printed_page: None,
            ocr: false,
            width: 595.0,
            height: 842.0,
            blocks,
        }
    }

    #[test]
    fn keeps_sections_separate_and_classifies() {
        let pages = vec![
            page(
                1,
                vec![
                    heading("Chapter 3 Fractions", 1),
                    body(
                        "A fraction represents a part of a whole. "
                            .repeat(10)
                            .as_str(),
                    ),
                ],
            ),
            page(
                2,
                vec![
                    heading("3.2 Exercises", 2),
                    body("1. Add 1/2 and 1/3. ".repeat(12).as_str()),
                ],
            ),
        ];

        let chunks = chunk_book("math6", &pages, &ChunkOptions::default());
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].kind, "explanation");
        assert_eq!(chunks[1].kind, "exercise");
        assert_eq!(chunks[1].chapter.as_deref(), Some("Chapter 3 Fractions"));
        assert_eq!(chunks[1].pages, "2");
    }

    #[test]
    fn records_page_ranges_across_pages() {
        let long = "Sentence about fractions that keeps going. ".repeat(20);
        let pages = vec![
            page(7, vec![heading("Fractions", 1), body(&long)]),
            page(8, vec![body(&long)]),
        ];

        let chunks = chunk_book("math6", &pages, &ChunkOptions::default());
        assert!(chunks.iter().any(|chunk| chunk.pages.contains('-')));
    }

    #[test]
    fn drops_heading_only_sections() {
        let pages = vec![page(
            1,
            vec![
                heading("Answers", 2),
                heading("Chapter 4", 1),
                body(&"Text. ".repeat(60)),
            ],
        )];

        let chunks = chunk_book("book", &pages, &ChunkOptions::default());
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].chapter.as_deref(), Some("Chapter 4"));
    }

    #[test]
    fn keeps_short_sections() {
        let pages = vec![page(
            7,
            vec![
                heading("Kapitel 4: Dezimalzahlen", 1),
                body(
                    "Dezimalzahlen sind eine andere Schreibweise für Brüche mit den Nennern 10, 100 oder 1000.",
                ),
            ],
        )];

        let chunks = chunk_book("math6", &pages, &ChunkOptions::default());
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].pages, "7");
        assert_eq!(chunks[0].kind, "explanation");
    }

    #[test]
    fn identifiers_are_stable_and_content_addressed() {
        let pages = vec![page(
            4,
            vec![heading("Intro", 1), body(&"Word ".repeat(80))],
        )];
        let first = chunk_book("bio", &pages, &ChunkOptions::default());
        let second = chunk_book("bio", &pages, &ChunkOptions::default());
        assert_eq!(first[0].chunk_id, second[0].chunk_id);
        assert!(first[0].chunk_id.starts_with("bio-"));
        assert!(!first[0].text_hash.is_empty());

        let changed = vec![page(
            4,
            vec![heading("Intro", 1), body(&"Different ".repeat(80))],
        )];
        let third = chunk_book("bio", &changed, &ChunkOptions::default());
        assert_ne!(first[0].chunk_id, third[0].chunk_id);
    }

    #[test]
    fn classifier_does_not_match_compounds() {
        assert_eq!(
            classify(Some("Lösungsmengen"), Some("Quadratische Gleichungen")),
            "explanation"
        );
        assert_eq!(
            classify(Some("Grundbegriffe"), Some("Einführung")),
            "explanation"
        );
        assert_eq!(classify(Some("Examen"), None), "explanation");
        assert_eq!(classify(Some("Example"), None), "explanation");
        assert_eq!(classify(Some("Lösungen"), None), "solution");
        assert_eq!(classify(Some("Lösungen zu den Aufgaben"), None), "solution");
        assert_eq!(classify(Some("Lösung für Aufgabe 5"), None), "solution");
        assert_eq!(
            classify(Some("Frieden – die einzige Lösung für die Zukunft"), None),
            "explanation"
        );
        assert_eq!(classify(Some("Aufgaben"), None), "exercise");
    }

    #[test]
    fn printed_pages_and_solution_links_are_recorded() {
        let mut exercise_page = page(
            4,
            vec![
                heading("Übungen", 2),
                body("Aufgabe 5.4\nAddiere 1/2 und 1/3. Erkläre dein Ergebnis."),
            ],
        );
        exercise_page.printed_page = Some("78".into());
        let mut solution_page = page(
            9,
            vec![
                heading("Lösungen", 2),
                body("5.4\nDie Lösung ist 5/6, weil die Nenner gleichnamig gemacht werden."),
            ],
        );
        solution_page.printed_page = Some("83".into());

        let chunks = chunk_book(
            "math",
            &[exercise_page, solution_page],
            &ChunkOptions::default(),
        );
        let exercise = chunks
            .iter()
            .find(|chunk| chunk.kind == "exercise")
            .unwrap();
        let solution = chunks
            .iter()
            .find(|chunk| chunk.kind == "solution")
            .unwrap();

        assert_eq!(exercise.printed_pages.as_deref(), Some("78"));
        assert_eq!(exercise.exercise_label.as_deref(), Some("5.4"));
        assert_eq!(solution.printed_pages.as_deref(), Some("83"));
        assert_eq!(solution.exercise_label.as_deref(), Some("5.4"));
        assert_eq!(
            solution.solution_unit_id.as_deref(),
            Some(exercise.chunk_id.as_str())
        );
        assert_eq!(exercise.pipeline_version, PIPELINE_VERSION);
    }

    #[test]
    fn numbered_body_is_an_exercise() {
        let pages = vec![page(
            3,
            vec![
                heading("Wiederholung", 2),
                body("1. Addiere die Brüche.\n2. Kürze das Ergebnis.\n3. Vergleiche."),
            ],
        )];
        let chunks = chunk_book("math", &pages, &ChunkOptions::default());
        assert_eq!(chunks[0].kind, "exercise");
    }

    #[test]
    fn numbered_history_chronology_is_not_misclassified_as_exercise() {
        let pages = vec![page(
            12,
            vec![
                heading("Französische Revolution", 1),
                body("1. 1789 Sturm auf die Bastille.\n2. 1791 Verfassung.\n3. 1793 Hinrichtung."),
            ],
        )];
        let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
        assert_eq!(chunks[0].kind, "explanation");
    }

    #[test]
    fn multi_exercise_blocks_split_and_solutions_scope_by_chapter() {
        let pages = vec![
            page(
                1,
                vec![
                    heading("Chapter 1", 1),
                    body("Exercise 1\nComplete the sentences with the passive."),
                    body("Exercise 2\nRewrite the newspaper report in the passive."),
                ],
            ),
            page(
                2,
                vec![
                    heading("Chapter 2", 1),
                    body("Exercise 1\nCompare the two maps from 1848."),
                ],
            ),
            page(
                3,
                vec![
                    heading("Solutions", 2),
                    body("Exercise 1\nMap A shows Prussia before unification."),
                ],
            ),
        ];
        let chunks = chunk_book("eng", &pages, &ChunkOptions::default());
        let ch1_ex1 = chunks
            .iter()
            .find(|c| {
                c.chapter.as_deref() == Some("Chapter 1")
                    && c.exercise_label.as_deref() == Some("1")
            })
            .unwrap();
        let ch1_ex2 = chunks
            .iter()
            .find(|c| {
                c.chapter.as_deref() == Some("Chapter 1")
                    && c.exercise_label.as_deref() == Some("2")
            })
            .unwrap();
        let ch2_ex1 = chunks
            .iter()
            .find(|c| {
                c.chapter.as_deref() == Some("Chapter 2")
                    && c.exercise_label.as_deref() == Some("1")
            })
            .unwrap();
        let sol = chunks.iter().find(|c| c.kind == "solution").unwrap();
        assert_ne!(ch1_ex1.chunk_id, ch1_ex2.chunk_id);
        assert_eq!(
            sol.solution_unit_id.as_deref(),
            Some(ch2_ex1.chunk_id.as_str())
        );
    }

    #[test]
    fn pure_table_blocks_classify_as_table_without_heading_keyword() {
        let pages = vec![page(
            4,
            vec![
                heading("Population 1800-1900", 1),
                table_block(
                    "| City | 1800 | 1900 |\n| --- | --- | --- |\n| Berlin | 172000 | 1888000 |",
                ),
            ],
        )];
        let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
        assert_eq!(chunks[0].kind, "table");
    }

    #[test]
    fn tiny_fragments_merge_into_the_following_passage_of_the_same_chapter() {
        let pages = vec![page(
            4,
            vec![
                heading("Kapitel 1", 1),
                body(&"Ein vollständiger Absatz mit genug Inhalt. ".repeat(5)),
                heading("Schaubild", 2),
                body("Anteil in Prozent, 2015"),
                heading("Nächster Abschnitt", 2),
                body(&"Fortsetzung des Abschnitts mit erklärendem Text. ".repeat(4)),
            ],
        )];
        let chunks = chunk_book("math", &pages, &ChunkOptions::default());
        assert_eq!(chunks.len(), 2);
        assert!(chunks.iter().all(|chunk| chunk.tokens >= 15));
        let second = &chunks[1];
        assert!(second.text.starts_with("Schaubild"));
        assert!(second.text.contains("Anteil in Prozent, 2015"));
        assert!(second.text.contains("Fortsetzung des Abschnitts"));
        assert_eq!(second.pages, "4");
        assert_eq!(second.chapter.as_deref(), Some("Kapitel 1"));
    }

    #[test]
    fn mid_page_level_one_headings_stay_sections_inside_the_chapter() {
        let pages = vec![
            page(
                4,
                vec![
                    heading("Kapitel 1: Brüche", 1),
                    body(&"Ein Absatz zur Einführung in das Kapitel. ".repeat(4)),
                ],
            ),
            page(
                5,
                vec![
                    body(&"Noch mehr Text aus dem laufenden Kapitel. ".repeat(4)),
                    heading("Rechenregeln im Überblick", 1),
                    body(&"Brüche werden gleichnamig gemacht. ".repeat(4)),
                ],
            ),
        ];
        let chunks = chunk_book("math", &pages, &ChunkOptions::default());
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.chapter.as_deref() == Some("Kapitel 1: Brüche"))
        );
        assert!(
            chunks
                .iter()
                .any(|chunk| chunk.section.as_deref() == Some("Rechenregeln im Überblick"))
        );
    }

    #[test]
    fn cornelsen_imperative_exercise_splits_and_classifies_while_chronology_stays_explanation() {
        let pages = vec![page(
            11,
            vec![
                heading("Pläne der Alliierten", 1),
                body("Stalin wollte einen Schutzgürtel benachbarter Staaten."),
                body(
                    "1 Stellt in einer Liste die verschiedenen Ziele der Alliierten gegeneinander.",
                ),
                body("7.Oktober 1949: Gründung der DDR."),
            ],
        )];
        let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
        assert_eq!(chunks[0].kind, "explanation");
        assert_eq!(chunks[0].chapter.as_deref(), Some("Pläne der Alliierten"));
        assert_eq!(chunks[1].kind, "exercise");
        assert_eq!(chunks[1].exercise_label.as_deref(), Some("1"));
    }

    #[test]
    fn table_of_contents_never_classifies_as_exercise() {
        let pages = vec![page(
            6,
            vec![body("Inhaltsverzeichnis\n1. Die Mauer\n6\n2. Potsdam\n8")],
        )];
        let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
        assert_eq!(chunks[0].kind, "explanation");
    }

    #[test]
    fn joins_soft_hyphenated_word_across_adjacent_blocks() {
        let pages = vec![page(
            11,
            vec![
                heading("Potsdam", 1),
                body("1945: Abschluss des Pots-"),
                body("damer Abkommens in Berlin."),
            ],
        )];
        let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
        assert!(chunks[0].text.contains("Abschluss des Potsdamer Abkommens"));
        assert!(!chunks[0].text.contains("Pots-"));
    }

    #[test]
    fn hyphenated_joins_count_characters_once() {
        let mut builder = Builder::new("hist");
        builder.push(&body("Pots-"), 1, None, true);
        builder.push(&body("damer"), 1, None, true);
        builder.push(&body("EU-"), 1, None, true);
        builder.push(&body("Staaten"), 1, None, true);

        let line_chars: usize = builder.lines.iter().map(|line| line.chars().count()).sum();
        assert_eq!(builder.lines, vec!["Potsdamer", "EU-Staaten"]);
        assert_eq!(builder.chars, line_chars);
        assert_eq!(builder.body_chars, line_chars);
        assert_eq!(builder.table_chars, 0);
    }

    #[test]
    fn hyphenated_joins_do_not_trigger_premature_splits() {
        let mut blocks = vec![heading("Kapitel 1", 1)];
        for _ in 0..250 {
            blocks.push(body("Wort-"));
            blocks.push(body("teil"));
        }
        let chunks = chunk_book("de", &[page(1, blocks)], &ChunkOptions::default());
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].text.matches("Wortteil").count(), 250);
    }
}
