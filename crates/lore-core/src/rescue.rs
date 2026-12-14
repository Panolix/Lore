//! Vision-model text rescue for pages whose OCR failed or found almost nothing.
//!
//! Rescue output is deliberately separate from the source extraction: it never
//! overwrites `blocks.jsonl` or the page image. Chunking reads `rescue.json`
//! only for candidate pages, and the records keep the model name and a
//! generated flag so agents can distinguish source OCR from an AI transcription.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::chunk::{Block, PageDoc};
use crate::error::Result;
use crate::fsutil::write_json_atomic;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RescuePage {
    pub page: u32,
    pub text: String,
    pub model: String,
    #[serde(default)]
    pub ai_generated: bool,
    #[serde(default)]
    pub reviewed: bool,
    pub created_at: String,
}

pub fn rescue_path(book_dir: &Path) -> PathBuf {
    book_dir.join("rescue.json")
}

pub fn read_rescues(book_dir: &Path) -> Result<Vec<RescuePage>> {
    let path = rescue_path(book_dir);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&text)?)
}

pub fn write_rescues(book_dir: &Path, pages: &[RescuePage]) -> Result<()> {
    let mut pages = pages.to_vec();
    pages.sort_by_key(|page| page.page);
    write_json_atomic(&rescue_path(book_dir), &pages)
}

pub fn upsert_rescue(pages: &mut Vec<RescuePage>, page: RescuePage) {
    if let Some(existing) = pages.iter_mut().find(|item| item.page == page.page) {
        *existing = page;
    } else {
        pages.push(page);
    }
}

/// Replace failed-OCR pages in `pages` with rescued text and append rescued
/// pages missing from `blocks.jsonl`. Returns true when any rescue applied.
pub fn apply_rescued_pages(book_dir: &Path, pages: &mut Vec<PageDoc>) -> bool {
    let Ok(rescues) = read_rescues(book_dir) else {
        return false;
    };
    if rescues.is_empty() {
        return false;
    }
    let by_page: HashMap<u32, &RescuePage> =
        rescues.iter().map(|rescue| (rescue.page, rescue)).collect();
    for page in pages.iter_mut() {
        if let Some(rescue) = by_page.get(&page.page) {
            page.blocks = vec![rescue_block(rescue)];
            page.ocr = true;
        }
    }
    let existing: HashSet<u32> = pages.iter().map(|page| page.page).collect();
    for rescue in &rescues {
        if existing.contains(&rescue.page) {
            continue;
        }
        pages.push(PageDoc {
            page: rescue.page,
            printed_page: None,
            ocr: true,
            width: 0.0,
            height: 0.0,
            blocks: vec![rescue_block(rescue)],
        });
    }
    pages.sort_by_key(|page| page.page);
    true
}

fn rescue_block(rescue: &RescuePage) -> Block {
    Block {
        block_id: Some(format!("rescue-p{:04}", rescue.page)),
        text: rescue.text.clone(),
        size: 0.0,
        bold: false,
        heading: false,
        level: 0,
        is_table: false,
    }
}
