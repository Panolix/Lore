//! Curriculum taxonomy and rule-based tag suggestions.
//!
//! The curriculum is an editable YAML file in `vault/curriculum/`. A node has
//! a stable id, German and English labels, aliases and children. Suggestions
//! are deterministic heading matches; an embedding or model re-rank can be
//! added later without changing the file format.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::db::Store;
use crate::error::Result;
use crate::model::now;
use crate::vault::Vault;

pub const CURRICULUM_SCHEMA_VERSION: u32 = 1;

// Only held for short file read/merge/write operations, never during inference.
// Protects GUI review from its own background semantic-tag writer.
static TAG_WRITES: Mutex<()> = Mutex::new(());
struct TagWriteGuard {
    _file: crate::vault::WriterGuard,
    _process: MutexGuard<'static, ()>,
}

/// Material slugs are single folder names directly under `<vault>/books`.
/// Reject anything that could escape that folder before building a path.
fn ensure_safe_slug(slug: &str) -> Result<()> {
    if slug.is_empty()
        || slug == "."
        || slug == ".."
        || slug.contains(['/', '\\', ':'])
        || slug.chars().any(char::is_control)
    {
        return Err(crate::CoreError::msg("invalid material slug"));
    }
    Ok(())
}

fn tag_lock_path(vault: &Vault, slug: &str) -> PathBuf {
    vault
        .cache_dir()
        .join("tag-locks")
        .join(format!("{}.lock", crate::content_hash(slug)))
}

fn tag_write_guard(vault: &Vault, slug: &str) -> Result<TagWriteGuard> {
    let process = TAG_WRITES
        .lock()
        .map_err(|_| crate::CoreError::msg("Tag review write lock poisoned"))?;
    let path = tag_lock_path(vault, slug);
    std::fs::create_dir_all(path.parent().expect("tag-lock directory"))?;
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    for attempt in 0..20 {
        match file.try_lock() {
            Ok(()) => {
                return Ok(TagWriteGuard {
                    _file: crate::vault::WriterGuard::from_file(file),
                    _process: process,
                });
            }
            Err(std::fs::TryLockError::WouldBlock) if attempt < 19 => {
                std::thread::sleep(std::time::Duration::from_millis(5))
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(crate::CoreError::msg(
                    "Another tag writer is active; retry without discarding review data",
                ));
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    unreachable!("bounded lock attempts return")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Curriculum {
    #[serde(default = "default_schema")]
    pub schema_version: u32,
    pub id: String,
    pub subject: String,
    pub school_type: String,
    pub grade: u8,
    pub version: String,
    #[serde(default)]
    pub nodes: Vec<CurriculumNode>,
}

fn default_schema() -> u32 {
    CURRICULUM_SCHEMA_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurriculumNode {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub label_en: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub children: Vec<CurriculumNode>,
}

impl CurriculumNode {
    fn labels(&self) -> Vec<String> {
        let mut labels = vec![self.label.clone()];
        if let Some(label_en) = &self.label_en {
            labels.push(label_en.clone());
        }
        labels.extend(self.aliases.iter().cloned());
        labels
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TagSuggestion {
    /// First unit in the section; approval applies to the whole section.
    pub unit_id: String,
    /// Stable `chapter || section` key, so a review decision is section-wide.
    #[serde(default)]
    pub section_key: String,
    #[serde(default)]
    pub unit_count: usize,
    /// How many sections contributed to a book-level suggestion.
    #[serde(default)]
    pub section_count: usize,
    /// One suggestion per book and curriculum node; approving adds the tag to
    /// the whole book, so section-level duplicates are noise.
    #[serde(default)]
    pub book_level: bool,
    pub node_id: String,
    pub label: String,
    pub score: f32,
    pub source: String,
    pub status: String,
    pub model: Option<String>,
    pub decided_at: Option<String>,
    /// Raw cosine similarity, not a probability. Separate from lexical score.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_score: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<TagEvidence>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagEvidence {
    pub unit_id: String,
    pub pages: String,
    pub text_hash: String,
    pub similarity: f32,
    pub excerpt: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TagFile {
    pub schema_version: u32,
    pub curriculum_id: String,
    pub generated_at: String,
    pub suggestions: Vec<TagSuggestion>,
}

pub fn load_curriculum(path: &Path) -> Result<Curriculum> {
    let text = std::fs::read_to_string(path)?;
    let clean = crate::fsutil::strip_bom(&text);
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let curriculum: Curriculum = if extension == "json" {
        serde_json::from_str(clean)?
    } else {
        serde_saphyr::from_str(clean).map_err(|error| crate::CoreError::msg(error.to_string()))?
    };
    Ok(curriculum)
}

pub fn save_curriculum(path: &Path, curriculum: &Curriculum) -> Result<()> {
    let text = if path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        serde_json::to_string_pretty(curriculum)?
    } else {
        serde_saphyr::to_string(curriculum)
            .map_err(|error| crate::CoreError::msg(error.to_string()))?
    };
    crate::fsutil::write_text_atomic(path, &text)
}

pub fn curriculum_dir(vault: &Vault) -> PathBuf {
    vault.root().join("curriculum")
}

pub fn list_curricula(vault: &Vault) -> Result<Vec<PathBuf>> {
    let dir = curriculum_dir(vault);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|extension| {
                        matches!(
                            extension.to_ascii_lowercase().as_str(),
                            "yaml" | "yml" | "json"
                        )
                    })
        })
        .collect();
    files.sort();
    Ok(files)
}

/// Flatten the tree with a depth, so a CLI can print the hierarchy.
pub fn flatten(curriculum: &Curriculum) -> Vec<(usize, &CurriculumNode)> {
    fn walk<'a>(
        nodes: &'a [CurriculumNode],
        depth: usize,
        out: &mut Vec<(usize, &'a CurriculumNode)>,
    ) {
        for node in nodes {
            out.push((depth, node));
            walk(&node.children, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(&curriculum.nodes, 0, &mut out);
    out
}

/// Rule-based suggestions from a heading. Returns at most three nodes.
pub fn suggest(curriculum: &Curriculum, heading: &str) -> Vec<(String, String, f32)> {
    let heading_tokens = tokens(heading);
    if heading_tokens.is_empty() {
        return Vec::new();
    }

    let flat = flatten(curriculum);
    let mut parent_of: std::collections::HashMap<&str, Option<&str>> =
        std::collections::HashMap::new();
    fn parents<'a>(
        nodes: &'a [CurriculumNode],
        parent: Option<&'a str>,
        out: &mut std::collections::HashMap<&'a str, Option<&'a str>>,
    ) {
        for node in nodes {
            out.insert(node.id.as_str(), parent);
            parents(&node.children, Some(node.id.as_str()), out);
        }
    }
    parents(&curriculum.nodes, None, &mut parent_of);

    let mut matches = Vec::new();
    for (_, node) in flat {
        let mut best = 0.0f32;
        for label in node.labels() {
            let label_tokens = tokens(&label);
            if label_tokens.is_empty() {
                continue;
            }
            let matched = heading_tokens
                .iter()
                .filter(|token| label_tokens.contains(*token))
                .count();
            // One shared word is not enough for a multi-word label. Textbook
            // headings such as "Part A Practice" would otherwise match
            // "part-time jobs" or "modal verbs" through a stopword.
            if matched < 2 && label_tokens.len() > 1 {
                continue;
            }
            let score = matched as f32 / label_tokens.len() as f32;
            best = best.max(score.min(1.0));
        }
        if best > 0.0 {
            matches.push((node.id.clone(), node.label.clone(), best));
        }
    }

    matches.sort_by(|a, b| b.2.total_cmp(&a.2));
    // A child match is more specific than its parent. "Unit 1 Vocabulary"
    // should suggest Wortschatz, not both Wortschatz and Linguistische
    // Grundlagen.
    let matched_ids: std::collections::HashSet<String> =
        matches.iter().map(|(id, _, _)| id.clone()).collect();
    matches.retain(|(id, _, _)| {
        !matched_ids
            .iter()
            .any(|other| other != id && is_ancestor(id, other, &parent_of))
    });
    matches.truncate(3);
    matches
}

fn is_ancestor(
    ancestor: &str,
    descendant: &str,
    parent_of: &std::collections::HashMap<&str, Option<&str>>,
) -> bool {
    let mut current = parent_of.get(descendant).copied().flatten();
    while let Some(node) = current {
        if node == ancestor {
            return true;
        }
        current = parent_of.get(node).copied().flatten();
    }
    false
}

pub fn suggest_for_book(
    vault: &Vault,
    store: &Store,
    curriculum: &Curriculum,
    slug: &str,
) -> Result<TagFile> {
    let suggestions = rule_suggestions(store, curriculum, slug)?;
    save_suggestions(vault, slug, &curriculum.id, suggestions)
}

/// Compute lexical candidates without writing; model-assisted generation can
/// combine them only after inference succeeds and fresh evidence is checked.
pub fn rule_suggestions(
    store: &Store,
    curriculum: &Curriculum,
    slug: &str,
) -> Result<Vec<TagSuggestion>> {
    let Some(book) = store.find_by_slug(slug)? else {
        return Err(crate::CoreError::msg(format!("no book with slug '{slug}'")));
    };
    let chunks = store.chunks(book.id)?;
    // One suggestion per section and node first, so a generic heading and a
    // strong body passage each get their own match. Then collapse to one
    // suggestion per book and node: approving a tag adds it to the whole book
    // anyway, and 229 section-level cards for one textbook is just noise.
    // (node id, label, score, source)
    type NodeMatch = (String, String, f32, String);
    type SectionGroup = (Vec<String>, Vec<NodeMatch>);
    let mut groups: BTreeMap<String, SectionGroup> = BTreeMap::new();

    for chunk in &chunks {
        let chapter = chunk.chapter.as_deref().unwrap_or_default();
        let section = chunk.section.as_deref().unwrap_or_default();
        let section_key = format!("{chapter}\u{1f}{section}");
        let heading = format!("{chapter} {section}");
        let entry = groups.entry(section_key).or_default();
        entry.0.push(chunk.chunk_id.clone());
        if entry.1.is_empty() {
            // An untitled unit has no section to approve. Guessing from its
            // body would attach broad tags to the whole book.
            if chapter.trim().is_empty() && section.trim().is_empty() {
                continue;
            }
            let mut matches: Vec<NodeMatch> = suggest(curriculum, &heading)
                .into_iter()
                .map(|(id, label, score)| (id, label, score, "rule".to_string()))
                .collect();
            // A section heading is often generic ("Part A Practice"). The
            // first part of the text is a weaker but useful signal, kept at a
            // lower score so a heading match always wins.
            let sample: String = chunk.text.chars().take(1_200).collect();
            for (id, label, score) in suggest(curriculum, &format!("{heading} {sample}")) {
                if matches.iter().any(|(existing, _, _, _)| existing == &id) {
                    continue;
                }
                matches.push((id, label, score * 0.6, "rule-text".to_string()));
            }
            matches.sort_by(|a, b| b.2.total_cmp(&a.2));
            matches.truncate(3);
            entry.1 = matches;
        }
    }

    let mut raw = Vec::new();
    for (section_key, (units, nodes)) in groups {
        let Some(first) = units.first() else {
            continue;
        };
        for (node_id, label, score, source) in nodes {
            raw.push(RawSuggestion {
                section_key: section_key.clone(),
                unit_id: first.clone(),
                unit_count: units.len(),
                node_id,
                label,
                score,
                source,
            });
        }
    }

    Ok(aggregate_suggestions(raw, &[]))
}

/// A match before book-level collapse. Internal to `suggest_for_book`.
#[derive(Debug, Clone)]
struct RawSuggestion {
    section_key: String,
    unit_id: String,
    unit_count: usize,
    node_id: String,
    label: String,
    score: f32,
    source: String,
}

#[derive(Debug, Clone)]
struct TagAggregate {
    node_id: String,
    label: String,
    score: f32,
    source: String,
    unit_count: usize,
    sections: BTreeSet<String>,
    representative_section: String,
    representative_unit: String,
    representative_score: f32,
}

/// Collapse section matches to one suggestion per curriculum node and keep a
/// previous approval or rejection. Without the carry-over, every regeneration
/// resurrects a suggestion the teacher already dismissed.
fn aggregate_suggestions(
    raw: Vec<RawSuggestion>,
    previous: &[TagSuggestion],
) -> Vec<TagSuggestion> {
    let decisions: HashMap<&str, (&str, Option<&str>)> = previous
        .iter()
        .filter(|suggestion| suggestion.status != "suggested")
        .map(|suggestion| {
            (
                suggestion.node_id.as_str(),
                (suggestion.status.as_str(), suggestion.decided_at.as_deref()),
            )
        })
        .collect();

    let mut by_node: BTreeMap<String, TagAggregate> = BTreeMap::new();
    for item in raw {
        let aggregate = by_node
            .entry(item.node_id.clone())
            .or_insert_with(|| TagAggregate {
                node_id: item.node_id.clone(),
                label: item.label.clone(),
                score: 0.0,
                source: String::new(),
                unit_count: 0,
                sections: BTreeSet::new(),
                representative_section: String::new(),
                representative_unit: String::new(),
                representative_score: -1.0,
            });
        aggregate.unit_count += item.unit_count;
        aggregate.sections.insert(item.section_key.clone());

        // Prefer the strongest match; at equal score a heading beats text.
        if item.score > aggregate.score
            || (item.score == aggregate.score
                && item.source == "rule"
                && aggregate.source != "rule")
        {
            aggregate.label = item.label.clone();
            aggregate.score = item.score;
            aggregate.source = item.source.clone();
        }
        if item.score > aggregate.representative_score
            || (item.score == aggregate.representative_score && item.source == "rule")
        {
            aggregate.representative_score = item.score;
            aggregate.representative_section = item.section_key.clone();
            aggregate.representative_unit = item.unit_id.clone();
        }
    }

    let mut suggestions: Vec<TagSuggestion> = by_node
        .into_values()
        .map(|aggregate| {
            let (status, decided_at) = decisions
                .get(aggregate.node_id.as_str())
                .copied()
                .map(|(status, decided_at)| (status.to_string(), decided_at.map(str::to_string)))
                .unwrap_or_else(|| ("suggested".to_string(), None));
            TagSuggestion {
                unit_id: aggregate.representative_unit,
                section_key: aggregate.representative_section,
                unit_count: aggregate.unit_count,
                section_count: aggregate.sections.len(),
                book_level: true,
                node_id: aggregate.node_id,
                label: aggregate.label,
                score: aggregate.score,
                source: aggregate.source,
                status,
                model: None,
                decided_at,
                semantic_score: None,
                evidence: Vec::new(),
            }
        })
        .collect();

    suggestions.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
    });
    suggestions
}

pub fn tags_path(vault: &Vault, slug: &str) -> PathBuf {
    vault.book_dir(slug).join("curriculum_tags.json")
}

pub fn read_tags(vault: &Vault, slug: &str) -> Result<TagFile> {
    ensure_safe_slug(slug)?;
    let path = tags_path(vault, slug);
    if !path.is_file() {
        return Ok(TagFile {
            schema_version: 1,
            curriculum_id: String::new(),
            generated_at: now(),
            suggestions: Vec::new(),
        });
    }
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(crate::fsutil::strip_bom(&text))?)
}

pub fn save_tags(vault: &Vault, slug: &str, file: &TagFile) -> Result<()> {
    ensure_safe_slug(slug)?;
    let _guard = tag_write_guard(vault, slug)?;
    write_tags(vault, slug, file)
}

fn write_tags(vault: &Vault, slug: &str, file: &TagFile) -> Result<()> {
    crate::fsutil::write_json_atomic(&tags_path(vault, slug), file)
}

/// Read decisions at commit time, so a teacher's review during model inference
/// is not overwritten. Never transfer node IDs between different curricula.
pub fn save_suggestions(
    vault: &Vault,
    slug: &str,
    curriculum_id: &str,
    mut suggestions: Vec<TagSuggestion>,
) -> Result<TagFile> {
    ensure_safe_slug(slug)?;
    let _guard = tag_write_guard(vault, slug)?;
    let previous = read_tags(vault, slug)?;
    if previous.schema_version > CURRICULUM_SCHEMA_VERSION {
        return Err(crate::CoreError::msg(
            "Unsupported tag-file schema; preserve existing review data",
        ));
    }
    if !previous.curriculum_id.is_empty() && previous.curriculum_id != curriculum_id {
        return Err(crate::CoreError::msg(
            "This material already has another curriculum's suggestions; do not overwrite its review history",
        ));
    }
    for old in &previous.suggestions {
        if old.status == "suggested" {
            continue;
        }
        if let Some(current) = suggestions.iter_mut().find(|s| s.node_id == old.node_id) {
            current.status = old.status.clone();
            current.decided_at = old.decided_at.clone();
        } else {
            suggestions.push(old.clone());
        }
    }
    let file = TagFile {
        schema_version: CURRICULUM_SCHEMA_VERSION,
        curriculum_id: curriculum_id.into(),
        generated_at: now(),
        suggestions,
    };
    write_tags(vault, slug, &file)?;
    Ok(file)
}

/// Approve one suggestion and add its label to the book tags.
pub fn approve_tag(
    vault: &Vault,
    store: &Store,
    slug: &str,
    unit_id: &str,
    node_id: &str,
) -> Result<bool> {
    ensure_safe_slug(slug)?;
    let _guard = tag_write_guard(vault, slug)?;
    let mut file = read_tags(vault, slug)?;
    let mut approved_label = None;
    let mut section_key = String::new();
    for suggestion in &file.suggestions {
        if suggestion.unit_id == unit_id && suggestion.node_id == node_id {
            approved_label = Some(suggestion.label.clone());
            section_key = suggestion.section_key.clone();
            break;
        }
    }
    let Some(label) = approved_label else {
        return Ok(false);
    };
    if let Some(suggestion) = file
        .suggestions
        .iter()
        .find(|s| s.unit_id == unit_id && s.node_id == node_id)
        && !suggestion.evidence.is_empty()
    {
        let book = store
            .find_by_slug(slug)?
            .ok_or_else(|| crate::CoreError::msg("Material no longer exists"))?;
        let chunks = store.chunks(book.id)?;
        for evidence in &suggestion.evidence {
            if !chunks.iter().any(|chunk| {
                chunk.chunk_id == evidence.unit_id
                    && chunk.pages == evidence.pages
                    && crate::content_hash(&chunk.text) == evidence.text_hash
            }) {
                return Err(crate::CoreError::msg(
                    "Tag evidence changed; regenerate suggestions before approving",
                ));
            }
        }
    }
    for suggestion in &mut file.suggestions {
        if suggestion.node_id == node_id
            && (suggestion.unit_id == unit_id
                || (!section_key.is_empty() && suggestion.section_key == section_key))
        {
            suggestion.status = "approved".to_string();
            suggestion.decided_at = Some(now());
        }
    }
    write_tags(vault, slug, &file)?;

    if let Some(book) = store.find_by_slug(slug)? {
        let mut tags = book.tags.clone();
        if !tags.iter().any(|tag| tag.eq_ignore_ascii_case(&label)) {
            tags.push(label);
            store.update_book_meta_with_grades(
                book.id,
                &book.title,
                &book.subject,
                book.grade,
                &book.effective_grades(),
                &book.language,
                &book.material_type,
                &tags,
            )?;
            if let Some(updated) = store.get_book(book.id)? {
                crate::bookfile::write_book_file_preserving(&vault.book_dir(slug), &updated)?;
            }
        }
    }
    Ok(true)
}

pub fn decide(
    vault: &Vault,
    slug: &str,
    unit_id: &str,
    node_id: &str,
    status: &str,
) -> Result<bool> {
    ensure_safe_slug(slug)?;
    let _guard = tag_write_guard(vault, slug)?;
    let mut file = read_tags(vault, slug)?;
    let section_key = file
        .suggestions
        .iter()
        .find(|suggestion| suggestion.unit_id == unit_id && suggestion.node_id == node_id)
        .map(|suggestion| suggestion.section_key.clone())
        .unwrap_or_default();
    let mut found = false;
    for suggestion in &mut file.suggestions {
        if suggestion.node_id == node_id
            && (suggestion.unit_id == unit_id
                || (!section_key.is_empty() && suggestion.section_key == section_key))
        {
            suggestion.status = status.to_string();
            suggestion.decided_at = Some(now());
            found = true;
        }
    }
    if found {
        write_tags(vault, slug, &file)?;
    }
    Ok(found)
}

/// A compact summary for `lore curriculum list`.
pub fn summary(curriculum: &Curriculum) -> String {
    format!(
        "{} · {} {} · grade {} · {} · {} node(s)",
        curriculum.id,
        curriculum.subject,
        curriculum.school_type,
        curriculum.grade,
        curriculum.version,
        curriculum.nodes.len()
    )
}

const STOPWORDS: &[&str] = &[
    "a",
    "an",
    "the",
    "and",
    "or",
    "of",
    "in",
    "on",
    "at",
    "to",
    "for",
    "with",
    "by",
    "from",
    "as",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "being",
    "do",
    "does",
    "did",
    "this",
    "that",
    "these",
    "those",
    "it",
    "its",
    "their",
    "his",
    "her",
    "our",
    "your",
    "my",
    "part",
    "unit",
    "chapter",
    "section",
    "practice",
    "exercise",
    "task",
    "page",
    "looking",
    "reading",
    "listening",
    "speaking",
    "writing",
    "more",
    "about",
    // German function words and textbook boilerplate
    "der",
    "die",
    "das",
    "den",
    "dem",
    "des",
    "ein",
    "eine",
    "einer",
    "eines",
    "und",
    "oder",
    "von",
    "für",
    "mit",
    "auf",
    "aus",
    "bei",
    "nach",
    "über",
    "zum",
    "zur",
    "im",
    "am",
    "kapitel",
    "abschnitt",
    "übung",
    "übungen",
    "aufgabe",
    "aufgaben",
    "seite",
    "teil",
    "thema",
];

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| token.chars().count() >= 2 && !STOPWORDS.contains(token))
        .map(str::to_string)
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Curriculum {
        Curriculum {
            schema_version: 1,
            id: "GY-EN-2019".into(),
            subject: "Englisch".into(),
            school_type: "Gymnasium".into(),
            grade: 9,
            version: "2019".into(),
            nodes: vec![CurriculumNode {
                id: "GY-EN-9-LB2".into(),
                label: "Grammatik".into(),
                label_en: Some("Grammar".into()),
                aliases: vec!["Grammatische Strukturen".into()],
                children: vec![CurriculumNode {
                    id: "GY-EN-9-LB2-1".into(),
                    label: "Passiv".into(),
                    label_en: Some("Passive voice".into()),
                    aliases: vec!["passive".into()],
                    children: vec![],
                }],
            }],
        }
    }

    #[test]
    fn loads_yaml_and_suggests() {
        let dir = std::env::temp_dir().join(format!("lore-curriculum-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("GY-EN-2019.yaml");
        save_curriculum(&path, &sample()).unwrap();
        let back = load_curriculum(&path).unwrap();
        assert_eq!(back.id, "GY-EN-2019");

        let hits = suggest(&back, "Unit 3 · Passive voice");
        assert!(hits.iter().any(|(id, _, _)| id == "GY-EN-9-LB2-1"));

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn generic_textbook_words_do_not_create_tags() {
        let curriculum = sample();
        assert!(suggest(&curriculum, "Part A Practice 1").is_empty());
        assert!(suggest(&curriculum, "Access to cultures").is_empty());
    }

    #[test]
    fn flatten_keeps_depth() {
        let curriculum = sample();
        let flat = flatten(&curriculum);
        assert_eq!(flat.len(), 2);
        assert_eq!(flat[1].0, 1);
    }

    #[test]
    fn suggestions_collapse_to_one_book_level_row_per_node() {
        let raw = vec![
            RawSuggestion {
                section_key: "Unit 1\u{1f}Vocabulary".into(),
                unit_id: "u1".into(),
                unit_count: 2,
                node_id: "N1".into(),
                label: "Wortschatz".into(),
                score: 1.0,
                source: "rule".into(),
            },
            RawSuggestion {
                section_key: "Unit 2\u{1f}Vocabulary".into(),
                unit_id: "u2".into(),
                unit_count: 3,
                node_id: "N1".into(),
                label: "Wortschatz".into(),
                score: 0.6,
                source: "rule-text".into(),
            },
            RawSuggestion {
                section_key: "Unit 1\u{1f}Grammar".into(),
                unit_id: "u3".into(),
                unit_count: 4,
                node_id: "N2".into(),
                label: "Passiv".into(),
                score: 0.8,
                source: "rule-text".into(),
            },
        ];
        let previous = vec![TagSuggestion {
            unit_id: "old".into(),
            section_key: String::new(),
            unit_count: 0,
            section_count: 0,
            book_level: false,
            node_id: "N1".into(),
            label: "Wortschatz".into(),
            score: 0.0,
            source: "rule".into(),
            status: "rejected".into(),
            model: None,
            decided_at: Some("2026-11-08T00:00:00Z".into()),
            ..Default::default()
        }];

        let out = aggregate_suggestions(raw, &previous);
        assert_eq!(out.len(), 2);
        let vocabulary = out.iter().find(|item| item.node_id == "N1").unwrap();
        assert_eq!(vocabulary.section_count, 2);
        assert_eq!(vocabulary.unit_count, 5);
        assert_eq!(vocabulary.score, 1.0);
        assert_eq!(vocabulary.source, "rule");
        assert!(vocabulary.book_level);
        assert_eq!(vocabulary.status, "rejected");
        assert_eq!(
            vocabulary.decided_at.as_deref(),
            Some("2026-11-08T00:00:00Z")
        );

        let passive = out.iter().find(|item| item.node_id == "N2").unwrap();
        assert_eq!(passive.status, "suggested");
        assert_eq!(passive.section_count, 1);
    }

    #[test]
    fn regeneration_retains_decisions_even_when_model_no_longer_proposes_the_node() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let old = TagFile {
            schema_version: 1,
            curriculum_id: "course".into(),
            generated_at: "old".into(),
            suggestions: vec![TagSuggestion {
                node_id: "N1".into(),
                unit_id: "old".into(),
                status: "rejected".into(),
                decided_at: Some("old decision".into()),
                ..Default::default()
            }],
        };
        save_tags(&vault, "book", &old).unwrap();
        let new = save_suggestions(&vault, "book", "course", Vec::new()).unwrap();
        assert_eq!(new.suggestions.len(), 1);
        assert_eq!(new.suggestions[0].status, "rejected");
        assert_eq!(
            new.suggestions[0].decided_at.as_deref(),
            Some("old decision")
        );
    }

    #[test]
    fn other_curricula_and_future_schema_do_not_overwrite_review_history() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let mut old = TagFile {
            schema_version: 1,
            curriculum_id: "original".into(),
            ..Default::default()
        };
        save_tags(&vault, "book", &old).unwrap();
        let path = tags_path(&vault, "book");
        let before = std::fs::read(&path).unwrap();
        assert!(save_suggestions(&vault, "book", "different", Vec::new()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        old.schema_version = 2;
        save_tags(&vault, "book", &old).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(save_suggestions(&vault, "book", "original", Vec::new()).is_err());
        assert_eq!(std::fs::read(path).unwrap(), before);
    }

    #[test]
    fn another_tag_writer_is_reported_without_losing_file_contents() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let old = TagFile {
            schema_version: 1,
            curriculum_id: "course".into(),
            ..Default::default()
        };
        save_tags(&vault, "book", &old).unwrap();
        let path = tags_path(&vault, "book");
        let before = std::fs::read(&path).unwrap();
        let file = std::fs::File::options()
            .read(true)
            .write(true)
            .open(tag_lock_path(&vault, "book"))
            .unwrap();
        file.lock().unwrap();
        assert!(
            save_suggestions(&vault, "book", "course", Vec::new())
                .unwrap_err()
                .to_string()
                .contains("writer")
        );
        assert_eq!(std::fs::read(path).unwrap(), before);
        drop(file);
        save_suggestions(&vault, "book", "course", Vec::new()).unwrap();
    }

    #[test]
    fn load_curriculum_strips_utf8_bom_and_filters_german_stopwords() {
        let dir = tempfile::tempdir().unwrap();
        let json_path = dir.path().join("curr.json");
        let yaml_path = dir.path().join("curr.yaml");
        let data = sample();
        std::fs::write(
            &json_path,
            format!("\u{feff}{}", serde_json::to_string(&data).unwrap()),
        )
        .unwrap();
        std::fs::write(
            &yaml_path,
            format!("\u{feff}{}", serde_saphyr::to_string(&data).unwrap()),
        )
        .unwrap();
        assert_eq!(load_curriculum(&json_path).unwrap().id, "GY-EN-2019");
        assert_eq!(load_curriculum(&yaml_path).unwrap().id, "GY-EN-2019");

        let parsed = tokens("Kapitel 3: Die Aufgaben und Übungen zum Thema Demokratie");
        assert_eq!(parsed, vec!["demokratie".to_string()]);
    }
}
