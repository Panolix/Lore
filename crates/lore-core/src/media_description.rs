//! Reviewed descriptions for source media.
//!
//! A description is an overlay on the original evidence, never a replacement.
//! AI drafts stay `reviewed = false`; media briefs expose drafts separately from
//! trusted descriptions. Source hashes make stale descriptions detectable.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::fsutil::write_json_atomic;
use crate::model::now;

pub fn description_path(book_dir: &Path) -> PathBuf {
    book_dir.join("media_descriptions.json")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaDescription {
    pub media_id: String,
    pub text: String,
    #[serde(default)]
    pub ai_generated: bool,
    #[serde(default)]
    pub reviewed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// SHA-256 of the image/table bytes this description was written for.
    #[serde(default)]
    pub source_hash: String,
    #[serde(default)]
    pub updated_at: String,
    /// Original AI text kept when a human edits the description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_draft: Option<String>,
    /// Prior versions, newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revisions: Vec<crate::revision::Revision>,
}

pub fn read_media_descriptions(path: &Path) -> Result<Vec<MediaDescription>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    Ok(serde_json::from_str(text)?)
}

pub fn write_media_descriptions(path: &Path, rows: &[MediaDescription]) -> Result<()> {
    write_json_atomic(path, &rows)
}

pub fn upsert(rows: &mut Vec<MediaDescription>, mut row: MediaDescription) -> Result<()> {
    row.updated_at = now();
    if let Some(existing) = rows
        .iter_mut()
        .find(|existing| existing.media_id == row.media_id)
    {
        *existing = row;
    } else {
        rows.push(row);
    }
    Ok(())
}

/// Mark one description reviewed or draft. Returns false for an unknown media id.
pub fn set_reviewed(path: &Path, media_id: &str, reviewed: bool) -> Result<bool> {
    let mut rows = read_media_descriptions(path)?;
    let Some(row) = rows.iter_mut().find(|row| row.media_id == media_id) else {
        return Ok(false);
    };
    row.reviewed = reviewed;
    row.updated_at = now();
    write_media_descriptions(path, &rows)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_upsert_and_review_without_touching_other_media() {
        let dir = tempfile::tempdir().unwrap();
        let path = description_path(dir.path());
        let mut rows = Vec::new();
        upsert(
            &mut rows,
            MediaDescription {
                media_id: "page:1".into(),
                text: "draft".into(),
                ai_generated: true,
                ..Default::default()
            },
        )
        .unwrap();
        upsert(
            &mut rows,
            MediaDescription {
                media_id: "figure:1".into(),
                text: "other".into(),
                ..Default::default()
            },
        )
        .unwrap();
        write_media_descriptions(&path, &rows).unwrap();
        assert!(set_reviewed(&path, "page:1", true).unwrap());
        assert_eq!(read_media_descriptions(&path).unwrap().len(), 2);
        assert!(read_media_descriptions(&path).unwrap()[0].reviewed);
        assert!(!read_media_descriptions(&path).unwrap()[1].reviewed);
        assert!(!set_reviewed(&path, "missing", true).unwrap());
    }

    #[test]
    fn utf8_bom_in_a_hand_edited_file_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let path = description_path(dir.path());
        std::fs::write(
            &path,
            "\u{feff}[{\"media_id\":\"page:1\",\"text\":\"BOM fixture\"}]",
        )
        .unwrap();
        let rows = read_media_descriptions(&path).unwrap();
        assert_eq!(rows[0].text, "BOM fixture");
    }
}
