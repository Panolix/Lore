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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionRole {
    #[default]
    Main,
    FrontMatter,
    Contents,
    Vocabulary,
    Solutions,
    Appendix,
    Skills,
}

/// Conservatively classify a chapter/unit title into a canonical page role so
/// ingestion and ranking do not rely solely on query-time text heuristics.
pub fn classify_chapter_role(title: &str) -> SectionRole {
    let lower = title.trim().to_lowercase();
    if lower.is_empty() {
        return SectionRole::Main;
    }
    if [
        "front matter",
        "vorspann",
        "vorwort",
        "impressum",
        "imprint",
        "bildnachweis",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return SectionRole::FrontMatter;
    }
    if [
        "table of contents",
        "contents",
        "inhalt",
        "inhaltsverzeichnis",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return SectionRole::Contents;
    }
    if [
        "vocabulary",
        "word bank",
        "wordbank",
        "glossary",
        "wörterverzeichnis",
        "woerterverzeichnis",
        "vokabel",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return SectionRole::Vocabulary;
    }
    if ["solution", "answer key", "lösung", "loesung", "lösungen"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return SectionRole::Solutions;
    }
    if ["appendix", "anhang", "grammar", "grammatik", "reference"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return SectionRole::Appendix;
    }
    if ["skills file", "methoden", "strategies", "study skills"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return SectionRole::Skills;
    }
    SectionRole::Main
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChapterBoundary {
    pub start_page: u32,
    pub title: String,
    /// Optional explicit canonical role; omitted in legacy `structure.json`
    /// files and inferred conservatively from `title` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<SectionRole>,
}

impl ChapterBoundary {
    pub fn effective_role(&self) -> SectionRole {
        self.role
            .unwrap_or_else(|| classify_chapter_role(&self.title))
    }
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
    let mut by_page: BTreeMap<u32, (String, Option<SectionRole>)> = BTreeMap::new();
    for chapter in chapters {
        let title = chapter.title.trim();
        if chapter.start_page == 0 || title.is_empty() {
            continue;
        }
        by_page.insert(chapter.start_page, (title.to_string(), chapter.role));
    }
    by_page
        .into_iter()
        .map(|(start_page, (title, role))| ChapterBoundary {
            start_page,
            title,
            role,
        })
        .collect()
}

/// Last chapter boundary whose start page is at or before `page`.
pub fn boundary_for_page(file: &StructureFile, page: u32) -> Option<&ChapterBoundary> {
    file.chapters
        .iter()
        .filter(|chapter| chapter.start_page <= page)
        .max_by_key(|chapter| chapter.start_page)
}

/// Last chapter whose start page is at or before `page`.
pub fn chapter_for_page(file: &StructureFile, page: u32) -> Option<&str> {
    boundary_for_page(file, page).map(|chapter| chapter.title.as_str())
}

/// Effective canonical role for `page`, falling back to `SectionRole::Main`.
pub fn role_for_page(file: &StructureFile, page: u32) -> SectionRole {
    boundary_for_page(file, page)
        .map(ChapterBoundary::effective_role)
        .unwrap_or(SectionRole::Main)
}

#[derive(Debug, Clone, Deserialize)]
pub struct OutlineEntry {
    pub level: u32,
    pub title: String,
    pub page: u32,
}

/// Convert PDF outline/bookmark entries (such as `doc.get_toc()` output in
/// `meta.json`) into a canonical `StructureFile` using top-level chapters
/// (falling back to the shallowest available level when level 1 is absent).
pub fn from_outline_entries(entries: &[OutlineEntry]) -> StructureFile {
    let min_level = entries
        .iter()
        .filter(|e| e.page > 0 && !e.title.trim().is_empty())
        .map(|e| e.level)
        .min();
    let Some(target_level) = min_level else {
        return StructureFile::default();
    };
    let chapters: Vec<ChapterBoundary> = entries
        .iter()
        .filter(|e| e.level == target_level && e.page > 0 && !e.title.trim().is_empty())
        .map(|e| {
            let title = e.title.trim().to_string();
            let role = Some(classify_chapter_role(&title));
            ChapterBoundary {
                start_page: e.page,
                title,
                role,
            }
        })
        .collect();
    StructureFile {
        schema_version: STRUCTURE_SCHEMA_VERSION,
        chapters: normalized_chapters(&chapters),
    }
}

/// Seed `structure.json` from `meta.json`'s PDF outline when no manual
/// `structure.json` already exists. Never overwrites teacher edits.
pub fn write_structure_from_outline_if_absent(book_dir: &Path) -> Result<bool> {
    let dest = structure_path(book_dir);
    if dest.exists() {
        return Ok(false);
    }
    let meta_path = book_dir.join("meta.json");
    if !meta_path.is_file() {
        return Ok(false);
    }
    let raw = std::fs::read_to_string(meta_path)?;
    let meta: serde_json::Value = serde_json::from_str(crate::fsutil::strip_bom(&raw))?;
    let Some(outline_val) = meta.get("outline") else {
        return Ok(false);
    };
    let entries: Vec<OutlineEntry> =
        serde_json::from_value(outline_val.clone()).unwrap_or_default();
    let file = from_outline_entries(&entries);
    if file.chapters.is_empty() {
        return Ok(false);
    }
    write_structure(&dest, &file)?;
    Ok(true)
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
                    role: None,
                },
                ChapterBoundary {
                    start_page: 12,
                    title: "Unit 1".into(),
                    role: None,
                },
                ChapterBoundary {
                    start_page: 36,
                    title: "Unit 2".into(),
                    role: None,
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
                    role: None,
                },
                ChapterBoundary {
                    start_page: 14,
                    title: "Unit 1 · Australia".into(),
                    role: None,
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
                role: None,
            },
            ChapterBoundary {
                start_page: 5,
                title: "  ".into(),
                role: None,
            },
            ChapterBoundary {
                start_page: 6,
                title: " Six ".into(),
                role: None,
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
                    role: None,
                },
                ChapterBoundary {
                    start_page: 206,
                    title: "Dictionary".into(),
                    role: None,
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
                    role: None,
                },
                ChapterBoundary {
                    start_page: 20,
                    title: "Unit 2".into(),
                    role: None,
                },
                ChapterBoundary {
                    start_page: 30,
                    title: "Unit 3".into(),
                    role: None,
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

    #[test]
    fn canonical_roles_classify_real_book_structure_and_keep_legacy_json_compat() {
        let legacy = r#"{
            "schema_version": 1,
            "chapters": [
                {"start_page": 1, "title": "Front matter"},
                {"start_page": 12, "title": "Unit 1 · Australia"},
                {"start_page": 124, "title": "Skills File"},
                {"start_page": 180, "title": "Vocabulary"},
                {"start_page": 220, "title": "Solutions"},
                {"start_page": 240, "title": "Grammar Appendix"}
            ]
        }"#;
        let parsed: StructureFile = serde_json::from_str(legacy).unwrap();
        assert_eq!(role_for_page(&parsed, 1), SectionRole::FrontMatter);
        assert_eq!(role_for_page(&parsed, 15), SectionRole::Main);
        assert_eq!(role_for_page(&parsed, 130), SectionRole::Skills);
        assert_eq!(role_for_page(&parsed, 185), SectionRole::Vocabulary);
        assert_eq!(role_for_page(&parsed, 225), SectionRole::Solutions);
        assert_eq!(role_for_page(&parsed, 245), SectionRole::Appendix);

        let explicit = ChapterBoundary {
            start_page: 10,
            title: "Words in action".into(),
            role: Some(SectionRole::Vocabulary),
        };
        assert_eq!(explicit.effective_role(), SectionRole::Vocabulary);
    }

    #[test]
    fn outline_seeds_structure_only_when_absent_and_tags_roles() {
        let dir = tempfile::tempdir().unwrap();
        let meta = serde_json::json!({
            "outline": [
                {"level": 1, "title": "Front matter", "page": 1},
                {"level": 1, "title": "Unit 1 · Australia", "page": 12},
                {"level": 2, "title": "Part A", "page": 14},
                {"level": 1, "title": "Vocabulary", "page": 180}
            ]
        });
        std::fs::write(dir.path().join("meta.json"), meta.to_string()).unwrap();

        assert!(write_structure_from_outline_if_absent(dir.path()).unwrap());
        let seeded = read_structure(&structure_path(dir.path()))
            .unwrap()
            .unwrap();
        assert_eq!(seeded.chapters.len(), 3);
        assert_eq!(role_for_page(&seeded, 1), SectionRole::FrontMatter);
        assert_eq!(role_for_page(&seeded, 15), SectionRole::Main);
        assert_eq!(role_for_page(&seeded, 185), SectionRole::Vocabulary);

        // Existing manual structure.json is never overwritten.
        let manual = StructureFile {
            schema_version: 1,
            chapters: vec![ChapterBoundary {
                start_page: 5,
                title: "Teacher Custom".into(),
                role: None,
            }],
        };
        write_structure(&structure_path(dir.path()), &manual).unwrap();
        assert!(!write_structure_from_outline_if_absent(dir.path()).unwrap());
        let kept = read_structure(&structure_path(dir.path()))
            .unwrap()
            .unwrap();
        assert_eq!(kept.chapters[0].title, "Teacher Custom");
    }
}
