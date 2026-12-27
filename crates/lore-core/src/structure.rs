//! Per-book chapter boundaries that survive re-extraction.
//!
//! OCR cannot reliably recognise a unit opener, but the teacher can record
//! "page 12 starts Unit 1" once in `structure.json`. The chunker applies these
//! boundaries after it has built sections, so re-running OCR does not lose the
//! citation chapter.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::chunk::Chunk;
use crate::error::Result;

pub const STRUCTURE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChapterBoundary {
    pub start_page: u32,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructureFile {
    #[serde(default = "default_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub chapters: Vec<ChapterBoundary>,
}

impl Default for StructureFile {
    fn default() -> Self {
        Self {
            schema_version: STRUCTURE_SCHEMA_VERSION,
            chapters: Vec::new(),
        }
    }
}

fn default_schema() -> u32 {
    STRUCTURE_SCHEMA_VERSION
}

pub fn structure_path(book_dir: &Path) -> PathBuf {
    book_dir.join("structure.json")
}

pub fn read_structure(path: &Path) -> Result<Option<StructureFile>> {
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)?;
    let mut file: StructureFile = serde_json::from_str(crate::fsutil::strip_bom(&text))?;
    file.chapters = normalized_chapters(&file.chapters);
    Ok(Some(file))
}

pub fn write_structure(path: &Path, file: &StructureFile) -> Result<()> {
    let normalized = StructureFile {
        schema_version: STRUCTURE_SCHEMA_VERSION,
        chapters: normalized_chapters(&file.chapters),
    };
    crate::fsutil::write_json_atomic(path, &normalized)
}

/// Keep one boundary per page and sort by page. A blank title removes a
/// boundary, so a teacher can delete a chapter by clearing its title.
fn normalized_chapters(chapters: &[ChapterBoundary]) -> Vec<ChapterBoundary> {
    let mut by_page: BTreeMap<u32, String> = BTreeMap::new();
    for chapter in chapters {
        let title = chapter.title.trim();
        if chapter.start_page == 0 || title.is_empty() {
            continue;
        }
        by_page.insert(chapter.start_page, title.to_string());
    }
    by_page
        .into_iter()
        .map(|(start_page, title)| ChapterBoundary { start_page, title })
        .collect()
}

/// Last chapter whose start page is at or before `page`.
pub fn chapter_for_page(file: &StructureFile, page: u32) -> Option<&str> {
    file.chapters
        .iter()
        .filter(|chapter| chapter.start_page <= page)
        .max_by_key(|chapter| chapter.start_page)
        .map(|chapter| chapter.title.as_str())
}

pub fn apply(file: &StructureFile, chunks: &mut [Chunk]) {
    let mut prev_chapter: Option<String> = None;
    let mut prev_section: Option<String> = None;
    let mut leaked_section: Option<String> = None;
    for chunk in chunks {
        let Some(page) = chunk
            .pages
            .split('-')
            .next()
            .and_then(|page| page.trim().parse::<u32>().ok())
        else {
            continue;
        };
        if let Some(title) = chapter_for_page(file, page) {
            let changed_chapter = prev_chapter.as_deref().is_some_and(|prev| prev != title);
            if changed_chapter
                && chunk.section.is_some()
                && chunk.section == prev_section
                && !chunk
                    .section
                    .as_deref()
                    .is_some_and(|sec| chunk.text.starts_with(sec))
            {
                leaked_section = chunk.section.take();
                // The leaked section belonged to the previous chapter; do not
                // let it poison leakage detection for a later chapter that
                // legitimately reuses the same common section name.
                prev_section = None;
            } else if let Some(leaked) = leaked_section.as_deref() {
                if chunk.section.as_deref() == Some(leaked) && !chunk.text.starts_with(leaked) {
                    chunk.section = None;
                    prev_section = None;
                } else if chunk.section.as_deref() != Some(leaked) {
                    leaked_section = None;
                }
            }
            prev_chapter = Some(title.to_string());
            chunk.chapter = Some(title.to_string());
        } else {
            leaked_section = None;
            prev_chapter = chunk.chapter.clone();
        }
        prev_section = chunk.section.clone().or(prev_section);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(pages: &str) -> Chunk {
        Chunk {
            chunk_id: format!("chunk-{pages}"),
            chapter: None,
            section: Some("Section".into()),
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
        }
    }

    #[test]
    fn chapter_lookup_uses_the_last_boundary() {
        let file = StructureFile {
            schema_version: 1,
            chapters: vec![
                ChapterBoundary {
                    start_page: 1,
                    title: "Front matter".into(),
                },
                ChapterBoundary {
                    start_page: 12,
                    title: "Unit 1".into(),
                },
                ChapterBoundary {
                    start_page: 36,
                    title: "Unit 2".into(),
                },
            ],
        };
        assert_eq!(chapter_for_page(&file, 11), Some("Front matter"));
        assert_eq!(chapter_for_page(&file, 12), Some("Unit 1"));
        assert_eq!(chapter_for_page(&file, 35), Some("Unit 1"));
        assert_eq!(chapter_for_page(&file, 36), Some("Unit 2"));
    }

    #[test]
    fn apply_uses_the_start_page_of_each_chunk() {
        let file = StructureFile {
            schema_version: 1,
            chapters: vec![
                ChapterBoundary {
                    start_page: 12,
                    title: "Unit 1".into(),
                },
                ChapterBoundary {
                    start_page: 14,
                    title: "Unit 1 · Australia".into(),
                },
            ],
        };
        let mut chunks = vec![chunk("12-13"), chunk("14"), chunk("20-21")];
        apply(&file, &mut chunks);
        assert_eq!(chunks[0].chapter.as_deref(), Some("Unit 1"));
        assert_eq!(chunks[1].chapter.as_deref(), Some("Unit 1 · Australia"));
        assert_eq!(chunks[2].chapter.as_deref(), Some("Unit 1 · Australia"));
    }

    #[test]
    fn blank_titles_and_zero_pages_are_ignored() {
        let chapters = vec![
            ChapterBoundary {
                start_page: 0,
                title: "Zero".into(),
            },
            ChapterBoundary {
                start_page: 5,
                title: "  ".into(),
            },
            ChapterBoundary {
                start_page: 6,
                title: " Six ".into(),
            },
        ];
        let normalized = normalized_chapters(&chapters);
        assert_eq!(normalized.len(), 1);
        assert_eq!(normalized[0].start_page, 6);
        assert_eq!(normalized[0].title, "Six");
    }

    #[test]
    fn apply_clears_section_leaked_from_previous_chapter() {
        let file = StructureFile {
            schema_version: 1,
            chapters: vec![
                ChapterBoundary {
                    start_page: 78,
                    title: "Unit 4".into(),
                },
                ChapterBoundary {
                    start_page: 206,
                    title: "Dictionary".into(),
                },
            ],
        };
        let mut c1 = chunk("118");
        c1.section = Some("Part B".into());
        c1.text = "Part B\n\nSome unit text".into();
        let mut c2 = chunk("206");
        c2.section = Some("Part B".into());
        c2.text = "A-Z dictionary entries".into();
        let mut c3 = chunk("207");
        c3.section = Some("Part B".into());
        c3.text = "More dictionary entries".into();
        let mut c4 = chunk("210");
        c4.section = Some("Proper nouns".into());
        c4.text = "Proper nouns\n\nSydney".into();

        let mut chunks = vec![c1, c2, c3, c4];
        apply(&file, &mut chunks);

        assert_eq!(chunks[0].section.as_deref(), Some("Part B"));
        assert_eq!(chunks[1].section, None);
        assert_eq!(chunks[2].section, None);
        assert_eq!(chunks[3].section.as_deref(), Some("Proper nouns"));
    }

    #[test]
    fn later_chapter_may_legitimately_reuse_common_section_name() {
        let file = StructureFile {
            schema_version: 1,
            chapters: vec![
                ChapterBoundary {
                    start_page: 10,
                    title: "Unit 1".into(),
                },
                ChapterBoundary {
                    start_page: 20,
                    title: "Unit 2".into(),
                },
                ChapterBoundary {
                    start_page: 30,
                    title: "Unit 3".into(),
                },
            ],
        };
        let mut c1 = chunk("10");
        c1.section = Some("Part B".into());
        c1.text = "Part B\n\nIntro".into();
        let mut c2 = chunk("20");
        c2.section = Some("Part B".into());
        c2.text = "Leaked from previous chapter".into();
        let mut c3 = chunk("25");
        c3.section = None;
        c3.text = "Unit 2 continuation without a section".into();
        let mut c4 = chunk("30");
        c4.section = Some("Part B".into());
        c4.text = "Unit 3 body where the heading was extracted earlier on the page".into();
        let mut chunks = vec![c1, c2, c3, c4];
        apply(&file, &mut chunks);
        assert_eq!(chunks[0].section.as_deref(), Some("Part B"));
        assert_eq!(chunks[1].section, None);
        assert_eq!(chunks[2].section, None);
        assert_eq!(chunks[3].section.as_deref(), Some("Part B"));
    }
}
