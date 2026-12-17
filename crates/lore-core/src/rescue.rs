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
    /// Fingerprint of the page's extraction quality when this rescue was
    /// written. A later re-extraction with different OCR stats invalidates the
    /// old rescue instead of masking improved text. None = legacy record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_signature: Option<String>,
}

/// Hash of the extraction-quality fields for one page in `meta.json`.
pub fn page_signature(book_dir: &Path, page: u32) -> Option<String> {
    let text = std::fs::read_to_string(book_dir.join("meta.json")).ok()?;
    let meta: serde_json::Value = serde_json::from_str(&text).ok()?;
    let labels = meta.get("page_labels")?.as_array()?;
    let label = labels.iter().find(|label| {
        label.get("page").and_then(serde_json::Value::as_u64) == Some(u64::from(page))
    })?;
    let confidence = label
        .get("ocr_confidence")
        .and_then(serde_json::Value::as_f64)
        .map(|value| (value * 10.0).round() / 10.0);
    let canonical = serde_json::json!({
        "chars": label.get("chars").and_then(serde_json::Value::as_u64).unwrap_or(0),
        "needs_ocr": label.get("needs_ocr").and_then(serde_json::Value::as_bool).unwrap_or(false),
        "ocr": label.get("ocr").and_then(serde_json::Value::as_bool).unwrap_or(false),
        "ocr_confidence": confidence,
    });
    Some(crate::chunk::content_hash(&canonical.to_string()))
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
    Ok(serde_json::from_str(crate::fsutil::strip_bom(&text))?)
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
    let is_current = |rescue: &RescuePage| -> bool {
        match &rescue.page_signature {
            Some(expected) => page_signature(book_dir, rescue.page).as_deref() == Some(expected),
            // Legacy records have no signature; keep their historical behavior.
            None => true,
        }
    };
    let by_page: HashMap<u32, &RescuePage> = rescues
        .iter()
        .filter(|rescue| is_current(rescue))
        .map(|rescue| (rescue.page, rescue))
        .collect();
    for page in pages.iter_mut() {
        if let Some(rescue) = by_page.get(&page.page) {
            page.blocks = vec![rescue_block(rescue)];
            page.ocr = true;
        }
    }
    let existing: HashSet<u32> = pages.iter().map(|page| page.page).collect();
    for rescue in &rescues {
        if !is_current(rescue) || existing.contains(&rescue.page) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str) -> PageDoc {
        PageDoc {
            page: 1,
            printed_page: None,
            ocr: true,
            width: 100.0,
            height: 100.0,
            blocks: vec![Block {
                block_id: Some("b1".into()),
                text: text.into(),
                size: 10.0,
                bold: false,
                heading: false,
                level: 0,
                is_table: false,
            }],
        }
    }

    #[test]
    fn stale_rescue_signature_does_not_mask_improved_ocr() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":10,"needs_ocr":true,"ocr":true,"ocr_confidence":20.0}]}"#,
        )
        .unwrap();
        let signature = page_signature(dir.path(), 1).unwrap();
        std::fs::write(
            dir.path().join("rescue.json"),
            serde_json::to_string(&vec![RescuePage {
                page: 1,
                text: "Rescued text".into(),
                model: "vision".into(),
                ai_generated: true,
                reviewed: false,
                created_at: "test".into(),
                page_signature: Some(signature),
            }])
            .unwrap(),
        )
        .unwrap();
        let mut pages = vec![page("garbled old OCR")];
        assert!(apply_rescued_pages(dir.path(), &mut pages));
        assert_eq!(pages[0].blocks[0].text, "Rescued text");

        // A later re-extraction produced clean text with different stats.
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":500,"needs_ocr":false,"ocr":false,"ocr_confidence":96.0}]}"#,
        )
        .unwrap();
        let mut pages = vec![page("Clean new OCR text")];
        assert!(apply_rescued_pages(dir.path(), &mut pages));
        assert_eq!(pages[0].blocks[0].text, "Clean new OCR text");
    }
}
