//! Persistent corrections layered over extraction blocks.
//!
//! Corrections live in `corrections.jsonl` beside the book, never in SQLite.
//! Each entry is keyed by `block_id` and the hash of the *original* block text,
//! so a re-extraction that changes the source surfaces a conflict instead of
//! silently applying an edit in the wrong place.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::chunk::PageDoc;
use crate::error::Result;
use crate::model::now;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionOp {
    EditText,
    Delete,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Correction {
    pub block_id: String,
    /// Hash of the original block text at the time the correction was written.
    pub text_hash: String,
    pub op: CorrectionOp,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CorrectionConflict {
    pub block_id: String,
    pub expected: String,
    pub actual: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ApplyReport {
    pub applied: usize,
    pub conflicts: Vec<CorrectionConflict>,
    pub unknown_blocks: Vec<String>,
}

pub fn text_hash(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.trim().as_bytes());
    hex::encode(hasher.finalize())
}

/// A correction may have been created against the raw extracted block or
/// against its normalized display text (`textfix`), so accept either hash.
pub(crate) fn text_matches_hash(text: &str, expected: &str) -> bool {
    if text_hash(text) == expected {
        return true;
    }
    let normalized = crate::textfix::normalize_fused_function_words(text);
    normalized != text && text_hash(&normalized) == expected
}

pub fn load_corrections(path: &Path) -> Result<Vec<Correction>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }

    let text = std::fs::read_to_string(path)?;
    let mut corrections = Vec::new();

    for (index, line) in crate::fsutil::strip_bom(&text).lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let correction: Correction = serde_json::from_str(line).map_err(|error| {
            crate::CoreError::msg(format!(
                "bad correction on line {} of {}: {error}",
                index + 1,
                path.display()
            ))
        })?;
        corrections.push(correction);
    }

    Ok(corrections)
}

pub fn write_corrections(path: &Path, corrections: &[Correction]) -> Result<()> {
    let mut output = String::new();
    for correction in corrections {
        output.push_str(&serde_json::to_string(correction)?);
        output.push('\n');
    }

    crate::fsutil::write_text_atomic(path, &output)
}

/// Add a correction, replacing any earlier correction for the same block.
pub fn upsert_correction(path: &Path, correction: Correction) -> Result<()> {
    let mut corrections = load_corrections(path)?;
    corrections.retain(|existing| existing.block_id != correction.block_id);
    corrections.push(correction);
    write_corrections(path, &corrections)
}

pub fn apply_corrections(pages: &mut [PageDoc], corrections: &[Correction]) -> ApplyReport {
    let mut report = ApplyReport::default();
    if corrections.is_empty() {
        return report;
    }

    let mut by_block: HashMap<&str, &Correction> = HashMap::new();
    for correction in corrections {
        // Last correction wins if a file somehow contains duplicates.
        by_block.insert(correction.block_id.as_str(), correction);
    }

    let mut seen: HashSet<String> = HashSet::new();

    for page in pages.iter_mut() {
        let mut kept = Vec::with_capacity(page.blocks.len());

        for mut block in std::mem::take(&mut page.blocks) {
            let Some(block_id) = block.block_id.clone() else {
                kept.push(block);
                continue;
            };
            let Some(correction) = by_block.get(block_id.as_str()) else {
                kept.push(block);
                continue;
            };

            seen.insert(block_id.clone());

            let actual = text_hash(&block.text);
            if !text_matches_hash(&block.text, &correction.text_hash) {
                report.conflicts.push(CorrectionConflict {
                    block_id,
                    expected: correction.text_hash.clone(),
                    actual,
                });
                kept.push(block);
                continue;
            }

            match correction.op {
                CorrectionOp::EditText => {
                    if let Some(text) = &correction.text {
                        block.text = text.clone();
                        report.applied += 1;
                    }
                    kept.push(block);
                }
                CorrectionOp::Delete => {
                    report.applied += 1;
                }
            }
        }

        page.blocks = kept;
    }

    let mut reported_unknown = HashSet::new();
    for correction in corrections {
        if !seen.contains(&correction.block_id)
            && reported_unknown.insert(correction.block_id.as_str())
        {
            report.unknown_blocks.push(correction.block_id.clone());
        }
    }

    report
}

pub fn new_correction(
    block_id: impl Into<String>,
    original_text: &str,
    op: CorrectionOp,
    text: Option<String>,
    note: Option<String>,
) -> Correction {
    Correction {
        block_id: block_id.into(),
        text_hash: text_hash(original_text),
        op,
        text,
        note,
        created_at: now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::Block;

    fn block(id: &str, text: &str) -> Block {
        Block {
            block_id: Some(id.to_string()),
            text: text.to_string(),
            size: 10.0,
            bold: false,
            heading: false,
            level: 0,
            is_table: false,
        }
    }

    fn page(blocks: Vec<Block>) -> PageDoc {
        PageDoc {
            page: 1,
            printed_page: None,
            ocr: false,
            width: 595.0,
            height: 842.0,
            blocks,
        }
    }

    #[test]
    fn edits_and_deletes_apply() {
        let mut pages = vec![page(vec![
            block("b1", "Original one"),
            block("b2", "Original two"),
            block("b3", "Keep me"),
        ])];

        let corrections = vec![
            new_correction(
                "b1",
                "Original one",
                CorrectionOp::EditText,
                Some("Fixed one".into()),
                None,
            ),
            new_correction("b2", "Original two", CorrectionOp::Delete, None, None),
        ];

        let report = apply_corrections(&mut pages, &corrections);
        assert_eq!(report.applied, 2);
        assert!(report.conflicts.is_empty());
        assert_eq!(pages[0].blocks.len(), 2);
        assert_eq!(pages[0].blocks[0].text, "Fixed one");
        assert_eq!(pages[0].blocks[1].text, "Keep me");
    }

    #[test]
    fn changed_source_is_a_conflict_not_an_edit() {
        let mut pages = vec![page(vec![block("b1", "Changed upstream")])];
        let corrections = vec![new_correction(
            "b1",
            "Original text",
            CorrectionOp::EditText,
            Some("Fixed".into()),
            None,
        )];

        let report = apply_corrections(&mut pages, &corrections);
        assert_eq!(report.applied, 0);
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(pages[0].blocks[0].text, "Changed upstream");
    }

    #[test]
    fn correction_hashes_match_both_raw_and_textfix_normalized_text() {
        // A correction created before textfix stores the raw glued hash; one
        // created while the UI already showed normalized text stores that hash.
        let raw = "DerKoreakrieg";
        let normalized = crate::textfix::normalize_fused_function_words(raw);
        assert_eq!(normalized, "Der Koreakrieg");
        let mut pages = vec![page(vec![block("raw", raw), block("norm", raw)])];
        let corrections = vec![
            new_correction(
                "raw",
                raw,
                CorrectionOp::EditText,
                Some("Edited raw".into()),
                None,
            ),
            new_correction(
                "norm",
                &normalized,
                CorrectionOp::EditText,
                Some("Edited norm".into()),
                None,
            ),
        ];
        let report = apply_corrections(&mut pages, &corrections);
        assert_eq!(report.applied, 2);
        assert!(report.conflicts.is_empty());
        assert_eq!(pages[0].blocks[0].text, "Edited raw");
        assert_eq!(pages[0].blocks[1].text, "Edited norm");
    }

    #[test]
    fn unknown_blocks_are_reported() {
        let mut pages = vec![page(vec![block("b1", "Text")])];
        let corrections = vec![new_correction(
            "missing",
            "Text",
            CorrectionOp::EditText,
            Some("Fixed".into()),
            None,
        )];

        let report = apply_corrections(&mut pages, &corrections);
        assert_eq!(report.applied, 0);
        assert_eq!(report.unknown_blocks, vec!["missing".to_string()]);
    }

    #[test]
    fn load_corrections_strips_utf8_bom_and_noop_edit_is_not_counted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("corrections.jsonl");
        let edit = new_correction("b1", "Original", CorrectionOp::EditText, None, None);
        let content = format!("\u{feff}{}\n", serde_json::to_string(&edit).unwrap());
        std::fs::write(&path, content).unwrap();

        let loaded = load_corrections(&path).unwrap();
        assert_eq!(loaded.len(), 1);
        let mut pages = vec![page(vec![block("b1", "Original")])];
        let report = apply_corrections(&mut pages, &loaded);
        assert_eq!(report.applied, 0);
        assert_eq!(pages[0].blocks[0].text, "Original");
    }
}
