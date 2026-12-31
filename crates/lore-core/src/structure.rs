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

impl SectionRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::FrontMatter => "front_matter",
            Self::Contents => "contents",
            Self::Vocabulary => "vocabulary",
            Self::Solutions => "solutions",
            Self::Appendix => "appendix",
            Self::Skills => "skills",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "front_matter" => Self::FrontMatter,
            "contents" => Self::Contents,
            "vocabulary" => Self::Vocabulary,
            "solutions" => Self::Solutions,
            "appendix" => Self::Appendix,
            "skills" => Self::Skills,
            _ => Self::Main,
        }
    }

    /// Front matter and tables of contents are navigation/boilerplate rather
    /// than lesson knowledge. Ordinary agent searches omit them unless the
    /// query explicitly asks for reference material.
    pub fn is_non_content(self) -> bool {
        matches!(self, Self::FrontMatter | Self::Contents)
    }
}

fn has_word(lower: &str, needle: &str) -> bool {
    lower
        .split(|ch: char| !ch.is_alphanumeric())
        .any(|word| word == needle)
}

fn is_toc_title(lower: &str) -> bool {
    has_word(lower, "inhalt")
        || lower.starts_with("inhaltsverzeichnis")
        || lower.starts_with("inhaltsübersicht")
        || lower.starts_with("inhaltsuebersicht")
        || has_word(lower, "contents")
        || lower.contains("table of contents")
}

fn is_solutions_title(lower: &str) -> bool {
    if lower.contains("musterlösung")
        || lower.contains("musterloesung")
        || lower.contains("lösungsteil")
        || lower.contains("loesungsteil")
        || lower.contains("lösungshinweis")
        || lower.contains("loesungshinweis")
        || lower.contains("answer key")
    {
        return true;
    }
    // Singular "lösung"/"solution" appears in ordinary prose titles such as
    // "Frieden – die einzige Lösung für die Zukunft" (history textbook).
    // Only treat singular forms as an answer key when they stand alone or
    // clearly head an exercise solution section.
    let trimmed = lower.trim();
    let mentions_solution = has_word(lower, "solutions")
        || has_word(lower, "lösungen")
        || has_word(lower, "loesungen")
        || matches!(trimmed, "solution" | "lösung" | "loesung")
        || trimmed.starts_with("solution:")
        || trimmed.starts_with("solution to ")
        || trimmed.starts_with("lösung:")
        || trimmed.starts_with("loesung:")
        || trimmed.starts_with("lösung zu ")
        || trimmed.starts_with("loesung zu ");
    if !mentions_solution {
        return false;
    }
    let science_context = [
        "mixture",
        "mixtures",
        "aqueous",
        "acid",
        "acids",
        "base",
        "bases",
        "basen",
        "molarity",
        "solvent",
        "solute",
        "säure",
        "säuren",
        "saeure",
        "saeuren",
        "wässrig",
        "waessrig",
        "gemisch",
        "gemische",
        "konzentration",
        "salz",
        "salze",
    ]
    .iter()
    .any(|word| has_word(lower, word));
    !science_context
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
    if is_toc_title(&lower) {
        return SectionRole::Contents;
    }
    if [
        "vocabulary",
        "word bank",
        "wordbank",
        "glossary",
        "wörterverzeichnis",
        "woerterverzeichnis",
        "worterverzeichnis",
        "worterklärungen",
        "wörterklärungen",
        "worterklaerungen",
        "woerterklaerungen",
        "vokabel",
        "lexikon",
        "register",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return SectionRole::Vocabulary;
    }
    if is_solutions_title(&lower) {
        return SectionRole::Solutions;
    }
    if ["appendix", "anhang", "reference"]
        .iter()
        .any(|k| lower.contains(k))
        || is_grammar_reference_title(&lower)
        || [
            "quellenverzeichnis",
            "textquellen",
            "bildquellen",
            "literaturverzeichnis",
            "credits",
            "copyright",
        ]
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

/// Only treat "grammar" / "grammatik" as an appendix when it names a
/// standalone reference section (e.g. "Grammar", "Grammar File", "Grammar
/// Appendix", "Grammatikanhang"), never main-text units like "Unit 3: Grammar".
fn is_grammar_reference_title(lower: &str) -> bool {
    let trimmed = lower.trim();
    if [
        "grammatikanhang",
        "kurzgrammatik",
        "grammar file",
        "grammar reference",
        "grammar appendix",
        "grammar section",
        "grammar summary",
        "grammar overview",
    ]
    .iter()
    .any(|k| trimmed.contains(k))
    {
        return true;
    }
    if matches!(trimmed, "grammar" | "grammatik") {
        return true;
    }
    let has_unit_prefix = [
        "unit ", "chapter ", "kapitel ", "lektion ", "modul ", "module ", "teil ", "part ",
        "section ",
    ]
    .iter()
    .any(|p| trimmed.starts_with(p));
    !has_unit_prefix && (trimmed.starts_with("grammar ") || trimmed.starts_with("grammatik "))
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
    /// Optional upper bound for auto-seeded partial PDF outlines so the last
    /// bookmark is never projected onto pages the outline does not cover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_page: Option<u32>,
}

impl Default for StructureFile {
    fn default() -> Self {
        Self {
            schema_version: STRUCTURE_SCHEMA_VERSION,
            chapters: Vec::new(),
            max_page: None,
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
        max_page: file.max_page,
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

/// Last chapter boundary whose start page is at or before `page`, honoring
/// `file.max_page` when an auto-seeded outline only covers part of the book.
pub fn boundary_for_page(file: &StructureFile, page: u32) -> Option<&ChapterBoundary> {
    if file.max_page.is_some_and(|max| page > max) {
        return None;
    }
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
    #[serde(default)]
    pub title: String,
    /// Signed because some PDFs carry placeholder entries with page -1; a
    /// single bad entry must not discard the whole bookmark outline.
    #[serde(default)]
    pub page: i64,
}

impl OutlineEntry {
    /// Positive 1-based page number, or `None` for placeholder bookmarks.
    pub fn positive_page(&self) -> Option<u32> {
        (self.page > 0)
            .then(|| u32::try_from(self.page).ok())
            .flatten()
    }
}

/// Choose the chapter outline level after discarding placeholder/empty entries.
/// Many PDFs wrap all real chapters under a single document-title root bookmark;
/// step down one level when the shallowest level has only one entry and the
/// next level has at least two.
pub fn select_outline_chapter_level(entries: &[OutlineEntry]) -> Option<u32> {
    let valid: Vec<&OutlineEntry> = entries
        .iter()
        .filter(|e| e.positive_page().is_some() && !e.title.trim().is_empty())
        .collect();
    let shallowest = valid.iter().map(|e| e.level).min()?;
    let top_count = valid.iter().filter(|e| e.level == shallowest).count();
    let next_count = valid.iter().filter(|e| e.level == shallowest + 1).count();
    Some(if top_count >= 2 || next_count < 2 {
        shallowest
    } else {
        shallowest + 1
    })
}

/// Convert PDF outline/bookmark entries (such as `doc.get_toc()` output in
/// `meta.json`) into a canonical `StructureFile` using top-level chapters
/// (stepping down past a single root wrapper bookmark when present).
pub fn from_outline_entries(entries: &[OutlineEntry]) -> StructureFile {
    let Some(target_level) = select_outline_chapter_level(entries) else {
        return StructureFile::default();
    };
    let chapters: Vec<ChapterBoundary> = entries
        .iter()
        .filter_map(|e| {
            let start_page = e.positive_page()?;
            if e.level != target_level || e.title.trim().is_empty() {
                return None;
            }
            let title = e.title.trim().to_string();
            let role = Some(classify_chapter_role(&title));
            Some(ChapterBoundary {
                start_page,
                title,
                role,
            })
        })
        .collect();
    StructureFile {
        schema_version: STRUCTURE_SCHEMA_VERSION,
        chapters: normalized_chapters(&chapters),
        max_page: None,
    }
}

/// Like [`from_outline_entries`], but records `max_page` when the outline
/// stops before the end of a `page_count`-page book so partial bookmarks do
/// not project the last chapter onto uncovered pages.
pub fn from_outline_entries_for_page_count(
    entries: &[OutlineEntry],
    page_count: Option<u32>,
) -> StructureFile {
    let mut file = from_outline_entries(entries);
    if !file.chapters.is_empty()
        && let Some(total) = page_count
        && total > 0
    {
        let outline_max = entries
            .iter()
            .filter_map(OutlineEntry::positive_page)
            .max()
            .unwrap_or(0);
        if outline_max > 0 && outline_max < total {
            file.max_page = Some(outline_max);
        }
    }
    file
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
    let page_count = meta
        .get("pages")
        .and_then(|v| v.as_u64())
        .and_then(|v| u32::try_from(v).ok());
    let file = from_outline_entries_for_page_count(&entries, page_count);
    if file.chapters.is_empty() {
        return Ok(false);
    }
    write_structure(&dest, &file)?;
    Ok(true)
}

fn start_page_of(pages: &str) -> Option<u32> {
    pages
        .trim()
        .split(['-', '–', '—'])
        .next()
        .and_then(|page| page.trim().parse::<u32>().ok())
}

fn role_match_key(text: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for ch in text.chars().flat_map(char::to_lowercase) {
        let mapped = match ch {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => Some('a'),
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' => Some('o'),
            'ü' | 'ú' | 'ù' | 'û' => Some('u'),
            'ß' => None,
            other if other.is_alphanumeric() => Some(other),
            _ => None,
        };
        if ch == 'ß' {
            if !out.is_empty() {
                pending_space = true;
            }
        } else if let Some(ch) = mapped {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            out.push(ch);
            pending_space = false;
        } else if !out.is_empty() {
            pending_space = true;
        }
    }
    out
}

/// Whether an outline boundary at the start of a book is the book/root
/// bookmark rather than the first teaching unit.
fn is_book_root_title(outline_title: &str, book_title: &str) -> bool {
    let outline = role_match_key(outline_title);
    let book = role_match_key(book_title);
    if outline.is_empty() || book.is_empty() {
        return false;
    }
    book == outline
        || book.starts_with(&format!("{outline} "))
        || outline.starts_with(&format!("{book} "))
}

fn text_looks_like_toc(text: &str) -> bool {
    let Some(first) = text.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return false;
    };
    let lower = first.to_lowercase();
    matches!(
        lower.trim_matches(|ch: char| !ch.is_alphanumeric()),
        "inhaltsverzeichnis"
            | "inhaltsübersicht"
            | "inhaltsuebersicht"
            | "inhalt"
            | "contents"
            | "table of contents"
    ) || lower.starts_with("inhaltsverzeichnis")
}

/// Classify every chunk into a canonical section role. Explicit manual roles
/// in `structure.json` win; PDF outline bookmarks are the fallback for older
/// vaults that never seeded a structure file. Front matter is the page range
/// before the first teaching chapter when the outline starts with the book's
/// own root bookmark, and table-of-contents pages are marked as such.
pub fn chunk_roles(
    book_dir: &Path,
    chunks: &[Chunk],
    book_title: &str,
    _material_type: &str,
) -> Vec<SectionRole> {
    let structure = read_structure(&structure_path(book_dir)).ok().flatten();
    let mut toc_pages = std::collections::HashSet::new();
    let meta: Option<serde_json::Value> = std::fs::read_to_string(book_dir.join("meta.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(crate::fsutil::strip_bom(&raw)).ok());
    if let Some(meta) = &meta
        && let Some(labels) = meta.get("page_labels").and_then(|v| v.as_array())
    {
        for label in labels {
            let Some(page) = label.get("page").and_then(|v| v.as_u64()) else {
                continue;
            };
            if let Some(section) = label.get("section_title").and_then(|v| v.as_str())
                && classify_chapter_role(section) == SectionRole::Contents
            {
                toc_pages.insert(page as u32);
            }
        }
    }
    let page_count = meta
        .as_ref()
        .and_then(|meta| meta.get("pages"))
        .and_then(|v| v.as_u64())
        .and_then(|v| u32::try_from(v).ok());
    let (chapters, max_page): (Vec<ChapterBoundary>, Option<u32>) = if let Some(structure) =
        structure
    {
        (structure.chapters, structure.max_page)
    } else {
        meta.as_ref()
            .and_then(|meta| meta.get("outline"))
            .and_then(|outline| serde_json::from_value::<Vec<OutlineEntry>>(outline.clone()).ok())
            .map(|entries| {
                let file = from_outline_entries_for_page_count(&entries, page_count);
                (file.chapters, file.max_page)
            })
            .unwrap_or_default()
    };
    let chapter_map = StructureFile {
        schema_version: STRUCTURE_SCHEMA_VERSION,
        chapters: chapters.clone(),
        max_page,
    };

    // A root bookmark (the book title) followed later by chapter/unit
    // bookmarks implies that everything before the first teaching chapter is
    // front matter. If Unit 1 starts on page 1 this never triggers.
    let mut first_learning_page = None;
    if let Some(first) = chapters.first()
        && first.start_page <= 2
        && first.effective_role() == SectionRole::Main
        && is_book_root_title(&first.title, book_title)
    {
        let next_main = chapters
            .iter()
            .skip(1)
            .find(|chapter| chapter.effective_role() == SectionRole::Main)
            .map(|chapter| chapter.start_page);
        if let Some(page) = next_main
            && page > first.start_page
        {
            first_learning_page = Some(page);
        }
    }

    chunks
        .iter()
        .map(|chunk| {
            let page = start_page_of(&chunk.pages);
            let mut role = page
                .and_then(|page| boundary_for_page(&chapter_map, page))
                .map(ChapterBoundary::effective_role)
                .unwrap_or(SectionRole::Main);
            if role == SectionRole::Main
                && let Some(section_role) = chunk
                    .section
                    .as_deref()
                    .map(classify_chapter_role)
                    .filter(|role| *role != SectionRole::Main)
            {
                role = section_role;
            }
            if page.is_some_and(|page| toc_pages.contains(&page))
                || text_looks_like_toc(&chunk.text)
            {
                role = SectionRole::Contents;
            }
            if let Some(cutoff) = first_learning_page
                && page.is_some_and(|page| page < cutoff)
                && role != SectionRole::Contents
            {
                role = SectionRole::FrontMatter;
            }
            role
        })
        .collect()
}

/// Real tasks sometimes get labeled as headings by layout extraction. They
/// must not replace the current section heading; keeping the classification
/// local avoids polluting the following chunks with a prompt as their title.
pub fn normalize_chunk_roles(chunks: &mut [Chunk], roles: &[SectionRole]) {
    for (chunk, role) in chunks.iter_mut().zip(roles) {
        if role.is_non_content() && matches!(chunk.kind.as_str(), "exercise" | "solution") {
            chunk.kind = "explanation".to_string();
            chunk.exercise_label = None;
            chunk.solution_unit_id = None;
        }
    }
}

pub fn apply(file: &StructureFile, chunks: &mut [Chunk]) {
    let mut prev_chapter: Option<String> = None;
    let mut prev_section: Option<String> = None;
    let mut leaked_section: Option<String> = None;
    for chunk in chunks {
        let Some(page) = chunk
            .pages
            .split(['-', '–', '—'])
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
            max_page: None,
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
            max_page: None,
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
            max_page: None,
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
            max_page: None,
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

        // Main-text language chapters containing "Grammar"/"Grammatik" stay Main.
        assert_eq!(
            classify_chapter_role("Unit 3: Grammar — Passive Voice"),
            SectionRole::Main
        );
        assert_eq!(
            classify_chapter_role("Kapitel 2: Grammatik"),
            SectionRole::Main
        );
        assert_eq!(classify_chapter_role("Grammar"), SectionRole::Appendix);
        assert_eq!(classify_chapter_role("Grammatik"), SectionRole::Appendix);
        assert_eq!(classify_chapter_role("Grammar File"), SectionRole::Appendix);
        assert_eq!(
            classify_chapter_role("Grammatikanhang"),
            SectionRole::Appendix
        );
        // Real Entdecken und Verstehen 9-10 bookmark: singular "Lösung" in prose stays Main.
        assert_eq!(
            classify_chapter_role("Frieden – die einzige Lösung für die Zukunft"),
            SectionRole::Main
        );
        assert_eq!(
            classify_chapter_role("Lösungsversuche für den Nahen Osten"),
            SectionRole::Main
        );
        assert_eq!(classify_chapter_role("Lösung"), SectionRole::Solutions);
        assert_eq!(classify_chapter_role("Lösungen"), SectionRole::Solutions);
        assert_eq!(
            classify_chapter_role("Lösung zu Aufgabe 3"),
            SectionRole::Solutions
        );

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
            max_page: None,
        };
        write_structure(&structure_path(dir.path()), &manual).unwrap();
        assert!(!write_structure_from_outline_if_absent(dir.path()).unwrap());
        let kept = read_structure(&structure_path(dir.path()))
            .unwrap()
            .unwrap();
        assert_eq!(kept.chapters[0].title, "Teacher Custom");
    }

    #[test]
    fn partial_outline_caps_auto_seeded_structure() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"pages":292,"outline":[
                {"level":1,"title":"Cover","page":1},
                {"level":1,"title":"Unit 1","page":10},
                {"level":2,"title":"Lead-in","page":14}
            ]}"#,
        )
        .unwrap();
        assert!(write_structure_from_outline_if_absent(dir.path()).unwrap());
        let seeded = read_structure(&structure_path(dir.path()))
            .unwrap()
            .unwrap();
        assert_eq!(seeded.max_page, Some(14));
        assert_eq!(chapter_for_page(&seeded, 12), Some("Unit 1"));
        assert_eq!(chapter_for_page(&seeded, 14), Some("Unit 1"));
        assert_eq!(chapter_for_page(&seeded, 15), None);
        assert_eq!(chapter_for_page(&seeded, 200), None);
        let mut chunks = vec![chunk("12"), chunk("120")];
        chunks[1].chapter = Some("Unit 4".into());
        apply(&seeded, &mut chunks);
        assert_eq!(chunks[0].chapter.as_deref(), Some("Unit 1"));
        assert_eq!(chunks[1].chapter.as_deref(), Some("Unit 4"));
    }

    #[test]
    fn classify_role_avoids_math_and_chemistry_false_positives() {
        assert_eq!(classify_chapter_role("Flächeninhalt"), SectionRole::Main);
        assert_eq!(classify_chapter_role("Rauminhalt"), SectionRole::Main);
        assert_eq!(classify_chapter_role("Inhaltsangabe"), SectionRole::Main);
        assert_eq!(classify_chapter_role("Inhalt"), SectionRole::Contents);
        assert_eq!(
            classify_chapter_role("Inhaltsverzeichnis"),
            SectionRole::Contents
        );
        assert_eq!(
            classify_chapter_role("Inhaltsübersicht"),
            SectionRole::Contents
        );
        assert_eq!(
            classify_chapter_role("Brief Contents"),
            SectionRole::Contents
        );
        assert_eq!(
            classify_chapter_role("Solutions and Mixtures"),
            SectionRole::Main
        );
        assert_eq!(
            classify_chapter_role("Säuren, Basen und Lösungen"),
            SectionRole::Main
        );
        assert_eq!(classify_chapter_role("Solution"), SectionRole::Solutions);
        assert_eq!(classify_chapter_role("Lösung"), SectionRole::Solutions);
        assert_eq!(
            classify_chapter_role("Musterlösungen"),
            SectionRole::Solutions
        );
        assert_eq!(classify_chapter_role("Answer Key"), SectionRole::Solutions);
    }

    #[test]
    fn from_outline_entries_handles_negative_pages_and_single_root_wrapper() {
        let entries = vec![
            OutlineEntry {
                level: 1,
                title: "Whole Book".into(),
                page: 1,
            },
            OutlineEntry {
                level: 1,
                title: "Invalid Placeholder".into(),
                page: -1,
            },
            OutlineEntry {
                level: 2,
                title: "Chapter 1".into(),
                page: 4,
            },
            OutlineEntry {
                level: 2,
                title: "Chapter 2".into(),
                page: 20,
            },
        ];
        let file = from_outline_entries(&entries);
        assert_eq!(file.chapters.len(), 2);
        assert_eq!(file.chapters[0].title, "Chapter 1");
        assert_eq!(file.chapters[0].start_page, 4);
        assert_eq!(file.chapters[1].title, "Chapter 2");
        assert_eq!(file.chapters[1].start_page, 20);
    }

    fn role_chunk(pages: &str, section: Option<&str>, kind: &str, text: &str) -> Chunk {
        Chunk {
            chunk_id: format!("c-{pages}"),
            chapter: None,
            section: section.map(str::to_string),
            pages: pages.to_string(),
            kind: kind.to_string(),
            tokens: 20,
            text: text.to_string(),
            text_hash: String::new(),
            printed_pages: None,
            exercise_label: (kind == "exercise").then(|| "5.1".to_string()),
            solution_unit_id: None,
            pipeline_version: String::new(),
            block_ids: Vec::new(),
        }
    }

    #[test]
    fn chunk_roles_mark_book_root_front_matter_and_toc_before_first_chapter() {
        let dir = tempfile::tempdir().unwrap();
        let meta = serde_json::json!({
            "outline": [
                {"level": 1, "title": "Entdecken und Verstehen", "page": 1},
                {"level": 1, "title": "1. Die Mauer - Ein Symbol der Teilung", "page": 8},
                {"level": 1, "title": "Lexikon", "page": 246}
            ],
            "page_labels": [
                {"page": 6, "section_title": "Inhaltsverzeichnis"},
                {"page": 7, "section_title": "Inhaltsverzeichnis"}
            ]
        });
        std::fs::write(dir.path().join("meta.json"), meta.to_string()).unwrap();
        let mut chunks = vec![
            role_chunk(
                "2",
                None,
                "explanation",
                "Freie Schule\nSchuljahr\nVor- und Zuname",
            ),
            role_chunk(
                "5",
                Some("Aufgaben"),
                "exercise",
                "Aufgaben\n1 In den Arbeitsaufgaben...",
            ),
            role_chunk(
                "6",
                Some("Inhaltsverzeichnis"),
                "explanation",
                "Inhaltsverzeichnis\n1. Die Mauer 6",
            ),
            role_chunk("7", Some("25 Jahre"), "explanation", "25 Jahre\nAchtung"),
            role_chunk(
                "9",
                Some("Die Potsdamer Konferenz"),
                "explanation",
                "Die Potsdamer Konferenz",
            ),
            role_chunk(
                "246",
                Some("Lexikon"),
                "vocabulary",
                "Lexikon\nDemokratie ...",
            ),
        ];
        let roles = chunk_roles(dir.path(), &chunks, "Entdecken und Verstehen 9/10", "book");
        assert_eq!(
            roles,
            vec![
                SectionRole::FrontMatter,
                SectionRole::FrontMatter,
                SectionRole::Contents,
                SectionRole::Contents,
                SectionRole::Main,
                SectionRole::Vocabulary,
            ]
        );
        normalize_chunk_roles(&mut chunks, &roles);
        assert_eq!(chunks[1].kind, "explanation");
        assert_eq!(chunks[1].exercise_label, None);
        assert_eq!(chunks[2].kind, "explanation");
        assert_eq!(chunks[4].kind, "explanation");
    }

    #[test]
    fn chunk_roles_do_not_treat_first_unit_as_front_matter_without_root_bookmark() {
        let dir = tempfile::tempdir().unwrap();
        let meta = serde_json::json!({
            "outline": [
                {"level": 1, "title": "Unit 1: Who are you?", "page": 1},
                {"level": 1, "title": "Unit 2: Australia", "page": 40}
            ]
        });
        std::fs::write(dir.path().join("meta.json"), meta.to_string()).unwrap();
        let chunks = vec![
            role_chunk("2", Some("Lead in"), "explanation", "Lead in"),
            role_chunk("41", Some("Australia"), "explanation", "Australia"),
        ];
        let roles = chunk_roles(dir.path(), &chunks, "English G Access 6", "book");
        assert_eq!(roles, vec![SectionRole::Main, SectionRole::Main]);
    }
}
