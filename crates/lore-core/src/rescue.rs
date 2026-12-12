//! Vision-model text rescue for pages whose OCR failed or found almost nothing.
//!
//! Rescue output is deliberately separate from the source extraction: it never
//! overwrites `blocks.jsonl` or the page image. Chunking reads `rescue.json`
//! only for candidate pages, and the records keep the model name and a
//! generated flag so agents can distinguish source OCR from an AI transcription.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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
