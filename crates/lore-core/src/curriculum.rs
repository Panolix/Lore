//! Curriculum taxonomy and rule-based tag suggestions.
//!
//! The curriculum is an editable YAML file in `vault/curriculum/`. A node has
//! a stable id, German and English labels, aliases and children. Suggestions
//! are deterministic heading matches; an embedding or model re-rank can be
//! added later without changing the file format.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::db::Store;
use crate::error::Result;
use crate::model::now;
use crate::vault::Vault;

pub const CURRICULUM_SCHEMA_VERSION: u32 = 1;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagSuggestion {
    pub unit_id: String,
    pub node_id: String,
    pub label: String,
    pub score: f32,
    pub source: String,
    pub status: String,
    pub model: Option<String>,
    pub decided_at: Option<String>,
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
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let curriculum: Curriculum = if extension == "json" {
        serde_json::from_str(&text)?
    } else {
        serde_yaml::from_str(&text).map_err(|error| crate::CoreError::msg(error.to_string()))?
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
        serde_yaml::to_string(curriculum)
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

    let mut matches = Vec::new();
    for (_, node) in flatten(curriculum) {
        let mut best = 0.0f32;
        for label in node.labels() {
            let label_tokens = tokens(&label);
            if label_tokens.is_empty() {
                continue;
            }
            let intersection = heading_tokens
                .iter()
                .filter(|token| label_tokens.contains(*token))
                .count() as f32;
            let score = intersection / label_tokens.len() as f32;
            best = best.max(score.min(1.0));
        }
        if best > 0.0 {
            matches.push((node.id.clone(), node.label.clone(), best));
        }
    }

    matches.sort_by(|a, b| b.2.total_cmp(&a.2));
    matches.truncate(3);
    matches
}

pub fn suggest_for_book(
    vault: &Vault,
    store: &Store,
    curriculum: &Curriculum,
    slug: &str,
) -> Result<TagFile> {
    let Some(book) = store.find_by_slug(slug)? else {
        return Err(crate::CoreError::msg(format!("no book with slug '{slug}'")));
    };
    let chunks = store.chunks(book.id)?;
    let mut suggestions = Vec::new();

    for chunk in &chunks {
        let heading = format!(
            "{} {}",
            chunk.chapter.as_deref().unwrap_or_default(),
            chunk.section.as_deref().unwrap_or_default()
        );
        for (node_id, label, score) in suggest(curriculum, &heading) {
            suggestions.push(TagSuggestion {
                unit_id: chunk.chunk_id.clone(),
                node_id,
                label,
                score,
                source: "rule".to_string(),
                status: "suggested".to_string(),
                model: None,
                decided_at: None,
            });
        }
    }

    let file = TagFile {
        schema_version: 1,
        curriculum_id: curriculum.id.clone(),
        generated_at: now(),
        suggestions,
    };
    save_tags(vault, slug, &file)?;
    Ok(file)
}

pub fn tags_path(vault: &Vault, slug: &str) -> PathBuf {
    vault.book_dir(slug).join("curriculum_tags.json")
}

pub fn read_tags(vault: &Vault, slug: &str) -> Result<TagFile> {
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
    Ok(serde_json::from_str(&text)?)
}

pub fn save_tags(vault: &Vault, slug: &str, file: &TagFile) -> Result<()> {
    crate::fsutil::write_json_atomic(&tags_path(vault, slug), file)
}

/// Approve one suggestion and add its label to the book tags.
pub fn approve_tag(
    vault: &Vault,
    store: &Store,
    slug: &str,
    unit_id: &str,
    node_id: &str,
) -> Result<bool> {
    let mut file = read_tags(vault, slug)?;
    let mut approved_label = None;
    for suggestion in &mut file.suggestions {
        if suggestion.unit_id == unit_id && suggestion.node_id == node_id {
            suggestion.status = "approved".to_string();
            suggestion.decided_at = Some(now());
            approved_label = Some(suggestion.label.clone());
        }
    }
    let Some(label) = approved_label else {
        return Ok(false);
    };
    save_tags(vault, slug, &file)?;

    if let Some(book) = store.find_by_slug(slug)? {
        let mut tags = book.tags.clone();
        if !tags.iter().any(|tag| tag.eq_ignore_ascii_case(&label)) {
            tags.push(label);
            store.update_book_meta(
                book.id,
                &book.title,
                &book.subject,
                book.grade,
                &book.language,
                &book.material_type,
                &tags,
            )?;
            if let Some(updated) = store.get_book(book.id)? {
                crate::bookfile::write_book_file(
                    &vault.book_dir(slug),
                    &updated,
                    env!("CARGO_PKG_VERSION"),
                )?;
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
    let mut file = read_tags(vault, slug)?;
    let mut found = false;
    for suggestion in &mut file.suggestions {
        if suggestion.unit_id == unit_id && suggestion.node_id == node_id {
            suggestion.status = status.to_string();
            suggestion.decided_at = Some(now());
            found = true;
        }
    }
    if found {
        save_tags(vault, slug, &file)?;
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

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| token.chars().count() >= 2)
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
    fn flatten_keeps_depth() {
        let curriculum = sample();
        let flat = flatten(&curriculum);
        assert_eq!(flat.len(), 2);
        assert_eq!(flat[1].0, 1);
    }
}
