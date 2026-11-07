//! Structure-aware chunking.
//!
//! Input is `structure.jsonl` from the sidecar: one page per line, each with text
//! blocks carrying a heading flag and level derived from font size. The chunker
//! keeps paragraphs whole, never crosses a heading boundary silently, and records
//! the page range so every chunk stays citable.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

#[derive(Debug, Clone, Deserialize)]
pub struct PageDoc {
    pub page: u32,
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

/// Read the sidecar's `structure.jsonl`.
pub fn read_structure(path: &Path) -> Result<Vec<PageDoc>> {
    let text = std::fs::read_to_string(path)?;
    let mut pages = Vec::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<PageDoc>(line) {
            Ok(page) => pages.push(page),
            Err(error) => {
                return Err(crate::CoreError::msg(format!(
                    "bad structure line in {}: {error}",
                    path.display()
                )));
            }
        }
    }

    Ok(pages)
}

pub fn write_chunks(path: &Path, chunks: &[Chunk]) -> Result<()> {
    let mut out = String::new();
    for chunk in chunks {
        out.push_str(&serde_json::to_string(chunk)?);
        out.push('\n');
    }

    // Write-then-rename so an interrupted run never leaves a half file.
    let tmp = path.with_extension("jsonl.tmp");
    std::fs::write(&tmp, out)?;
    let _ = std::fs::remove_file(path);
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[derive(Debug, Deserialize)]
struct BlockRecord {
    page: u32,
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
    let mut pages: BTreeMap<u32, Vec<Block>> = BTreeMap::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let record: BlockRecord = serde_json::from_str(line)
            .map_err(|error| CoreError::msg(format!("bad block in {}: {error}", path.display())))?;

        pages.entry(record.page).or_default().push(Block {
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
        });
    }

    Ok(pages
        .into_iter()
        .map(|(page, blocks)| PageDoc {
            page,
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
    start_page: Option<u32>,
    end_page: u32,
    chars: usize,
    body_chars: usize,
    index: usize,
}

impl<'a> Builder<'a> {
    fn new(slug: &'a str) -> Self {
        Self {
            slug,
            chapter: None,
            section: None,
            kind: "explanation",
            lines: Vec::new(),
            start_page: None,
            end_page: 0,
            chars: 0,
            body_chars: 0,
            index: 0,
        }
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    fn push(&mut self, text: &str, page: u32, counts_as_body: bool) {
        if self.start_page.is_none() {
            self.start_page = Some(page);
        }
        self.end_page = page;
        self.chars += text.chars().count();
        if counts_as_body {
            self.body_chars += text.chars().count();
        }
        self.lines.push(text.to_string());
    }

    fn flush(&mut self, out: &mut Vec<Chunk>, min_chars: usize) {
        if self.body_chars < min_chars || self.start_page.is_none() {
            self.lines.clear();
            self.chars = 0;
            self.body_chars = 0;
            self.start_page = None;
            return;
        }

        self.index += 1;
        let start = self.start_page.unwrap_or(0);
        let pages = if self.end_page > start {
            format!("{start}-{}", self.end_page)
        } else {
            start.to_string()
        };

        let text = self.lines.join("\n\n");
        let tokens = (text.chars().count() / 4).max(1) as u32;

        out.push(Chunk {
            chunk_id: format!("{}-p{start:04}-{:03}", self.slug, self.index),
            chapter: self.chapter.clone(),
            section: self.section.clone(),
            pages,
            kind: self.kind.to_string(),
            tokens,
            text,
        });

        // Keep chapter/section for continuations, drop the content.
        self.lines.clear();
        self.chars = 0;
        self.body_chars = 0;
        self.start_page = None;
    }
}

pub fn chunk_book(slug: &str, pages: &[PageDoc], options: &ChunkOptions) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut builder = Builder::new(slug);

    for page in pages {
        for block in &page.blocks {
            let text = block.text.trim();
            if text.is_empty() {
                continue;
            }

            if block.heading {
                // A heading always starts a new section; emit what came before.
                if !builder.is_empty() {
                    builder.flush(&mut out, options.min_chars);
                }

                if block.level <= 1 {
                    builder.chapter = Some(text.to_string());
                    builder.section = None;
                } else {
                    builder.section = Some(text.to_string());
                }

                builder.kind = classify(builder.chapter.as_deref(), builder.section.as_deref());
                builder.push(text, page.page, false);
                continue;
            }

            if builder.chars + text.chars().count() > options.target_chars && builder.body_chars > 0
            {
                builder.flush(&mut out, options.min_chars);
            }

            builder.push(text, page.page, true);
        }
    }

    builder.flush(&mut out, options.min_chars);
    out
}

fn classify(chapter: Option<&str>, section: Option<&str>) -> &'static str {
    let haystack = format!(
        "{} {}",
        chapter.unwrap_or_default(),
        section.unwrap_or_default()
    )
    .to_lowercase();

    let has = |needles: &[&str]| needles.iter().any(|needle| haystack.contains(needle));

    if has(&[
        "solution",
        "solutions",
        "lösung",
        "loesung",
        "answer key",
        "answers",
    ]) {
        "solution"
    } else if has(&[
        "exercise",
        "exercises",
        "übung",
        "uebung",
        "aufgabe",
        "aufgaben",
        "worksheet",
        "practice",
        "task",
    ]) {
        "exercise"
    } else if has(&["summary", "zusammenfassung", "review", "recap"]) {
        "summary"
    } else if has(&[
        "vocabulary",
        "wortschatz",
        "vokabeln",
        "glossary",
        "begriffe",
    ]) {
        "vocabulary"
    } else if has(&[
        "test",
        "exam",
        "klausur",
        "assessment",
        "prüfung",
        "pruefung",
    ]) {
        "assessment"
    } else if has(&["table", "tabelle", "overview", "übersicht", "uebersicht"]) {
        "table"
    } else {
        "explanation"
    }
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
        }
    }

    fn page(number: u32, blocks: Vec<Block>) -> PageDoc {
        PageDoc {
            page: number,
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
    fn identifiers_are_stable() {
        let pages = vec![page(
            4,
            vec![heading("Intro", 1), body(&"Word ".repeat(80))],
        )];
        let first = chunk_book("bio", &pages, &ChunkOptions::default());
        let second = chunk_book("bio", &pages, &ChunkOptions::default());
        assert_eq!(first[0].chunk_id, second[0].chunk_id);
        assert!(first[0].chunk_id.starts_with("bio-p0004"));
    }
}
