//! Local assistant proposals.
//!
//! The model never acts. `lore assist` writes a proposal to
//! `proposals.jsonl`; a human approves or rejects it with `lore proposals`.
//! The same file is the base for the in-app Suggestions queue.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bookfile::write_book_file;
use crate::db::Store;
use crate::error::Result;
use crate::model::now;
use crate::vault::Vault;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    /// `infer-metadata`, `tag-node`, ...
    pub task: String,
    pub target: String,
    #[serde(default)]
    pub before: Option<serde_json::Value>,
    pub after: serde_json::Value,
    #[serde(default)]
    pub model: Option<String>,
    pub prompt_version: String,
    #[serde(default)]
    pub score: Option<f32>,
    /// `pending`, `approved` or `rejected`.
    pub status: String,
    pub created_at: String,
    #[serde(default)]
    pub decided_at: Option<String>,
}

pub fn proposals_path(vault: &Vault) -> PathBuf {
    vault.root().join("proposals.jsonl")
}

pub fn read_proposals(vault: &Vault) -> Result<Vec<Proposal>> {
    let path = proposals_path(vault);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path)?;
    let mut proposals = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let proposal: Proposal = serde_json::from_str(line).map_err(|error| {
            crate::CoreError::msg(format!(
                "bad proposal on line {} of {}: {error}",
                index + 1,
                path.display()
            ))
        })?;
        proposals.push(proposal);
    }
    Ok(proposals)
}

pub fn write_proposals(vault: &Vault, proposals: &[Proposal]) -> Result<()> {
    let mut output = String::new();
    for proposal in proposals {
        output.push_str(&serde_json::to_string(proposal)?);
        output.push('\n');
    }
    crate::fsutil::write_text_atomic(&proposals_path(vault), &output)
}

pub fn append_proposal(vault: &Vault, proposal: &Proposal) -> Result<()> {
    let mut proposals = read_proposals(vault)?;
    proposals.push(proposal.clone());
    write_proposals(vault, &proposals)
}

pub fn mark(vault: &Vault, id: &str, status: &str) -> Result<bool> {
    let mut proposals = read_proposals(vault)?;
    let Some(proposal) = proposals.iter_mut().find(|proposal| proposal.id == id) else {
        return Ok(false);
    };
    proposal.status = status.to_string();
    proposal.decided_at = Some(now());
    write_proposals(vault, &proposals)?;
    Ok(true)
}

pub fn new_metadata_proposal(
    target: &str,
    before: Option<serde_json::Value>,
    after: serde_json::Value,
    model: Option<String>,
) -> Proposal {
    Proposal {
        id: format!(
            "prop-{}",
            &crate::chunk::content_hash(&format!("{target}\n{}\n{}", now(), after))[..10]
        ),
        task: "infer-metadata".to_string(),
        target: target.to_string(),
        before,
        after,
        model,
        prompt_version: "metadata-v1".to_string(),
        score: None,
        status: "pending".to_string(),
        created_at: now(),
        decided_at: None,
    }
}

/// Apply an approved proposal. Metadata changes go through `book.json`;
/// tag proposals only change the suggestion status.
pub fn apply(vault: &Vault, store: &Store, proposal: &Proposal) -> Result<String> {
    match proposal.task.as_str() {
        "infer-metadata" => {
            let Some(book) = store.find_by_slug(&proposal.target)? else {
                return Err(crate::CoreError::msg(format!(
                    "no book with slug '{}'",
                    proposal.target
                )));
            };
            let after = &proposal.after;
            let title = after
                .get("title")
                .and_then(|value| value.as_str())
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(&book.title);
            let subject = after
                .get("subject")
                .and_then(|value| value.as_str())
                .unwrap_or(&book.subject);
            let grade = after
                .get("grade")
                .and_then(|value| value.as_u64())
                .map(|value| value as u8)
                .or(book.grade);
            let language = after
                .get("language")
                .and_then(|value| value.as_str())
                .unwrap_or(&book.language);
            let material_type = after
                .get("material_type")
                .and_then(|value| value.as_str())
                .unwrap_or(&book.material_type);
            let tags: Vec<String> = after
                .get("tags")
                .and_then(|value| value.as_array())
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|value| value.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_else(|| book.tags.clone());

            store.update_book_meta(
                book.id,
                title,
                subject,
                grade,
                language,
                material_type,
                &tags,
            )?;
            if let Some(updated) = store.get_book(book.id)? {
                write_book_file(
                    &vault.book_dir(&book.slug),
                    &updated,
                    env!("CARGO_PKG_VERSION"),
                )?;
            }
            Ok(format!("updated metadata for {}", book.slug))
        }
        "tag-node" => {
            let unit = proposal
                .after
                .get("unit_id")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            let node = proposal
                .after
                .get("node_id")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            if unit.is_empty() || node.is_empty() {
                return Err(crate::CoreError::msg(
                    "tag proposal needs unit_id and node_id",
                ));
            }
            crate::curriculum::approve_tag(vault, store, &proposal.target, unit, node)?;
            Ok(format!("approved tag {node} for {unit}"))
        }
        other => Err(crate::CoreError::msg(format!(
            "unknown proposal task '{other}'"
        ))),
    }
}

/// Extract the JSON object from a model reply, tolerating code fences.
pub fn parse_json_reply(reply: &str) -> Result<serde_json::Value> {
    let trimmed = reply.trim();
    let start = trimmed.find('{');
    let end = trimmed.rfind('}');
    let Some((start, end)) = start.zip(end) else {
        return Err(crate::CoreError::msg("model reply has no JSON object"));
    };
    if end <= start {
        return Err(crate::CoreError::msg("model reply has no JSON object"));
    }
    Ok(serde_json::from_str(&trimmed[start..=end])?)
}

pub fn metadata_prompt(book: &crate::model::Book, sample: &str) -> String {
    let grade = book
        .grade
        .map(|grade| grade.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    format!(
        "You are a metadata assistant for a teacher's local knowledge base. \
         Return ONLY a JSON object, with no prose and no code fence. Keys: \
         title (string), subject (string), grade (integer or null), language \
         (two-letter code), material_type (book, textbook, workbook, worksheet, \
         handout, exam, curriculum or other), tags (array of up to 8 short \
         strings). Use the existing metadata and the first pages. Do not invent \
         a grade if it is not visible.\n\n\
         Current title: {title}\nCurrent subject: {subject}\nCurrent grade: {grade}\n\
         Current language: {language}\nCurrent type: {material_type}\n\n\
         First pages:\n{sample}",
        title = book.title,
        subject = book.subject,
        language = book.language,
        material_type = book.material_type,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fenced_json_reply() {
        let value = parse_json_reply("```json\n{\"title\":\"x\"}\n```").unwrap();
        assert_eq!(value["title"], "x");
    }

    #[test]
    fn approved_metadata_changes_the_book_and_book_json() {
        let dir = std::env::temp_dir().join(format!("lore-assist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault = Vault::open(&dir).unwrap();
        let store = crate::db::Store::open(vault.db_path()).unwrap();
        let mut book = crate::model::Book::new(
            "englisch-9",
            "Englisch 9",
            None,
            "English",
            Some(9),
            "en",
            "sha",
        );
        book.material_type = "textbook".into();
        let id = store.upsert_book(&book).unwrap();
        crate::bookfile::write_book_file(
            &vault.book_dir("englisch-9"),
            &store.get_book(id).unwrap().unwrap(),
            "test",
        )
        .unwrap();

        let proposal = new_metadata_proposal(
            "englisch-9",
            None,
            serde_json::json!({
                "title": "English G Access 5",
                "subject": "English",
                "grade": 9,
                "language": "en",
                "material_type": "textbook",
                "tags": ["Australia", "Unit 1"]
            }),
            Some("test".into()),
        );
        apply(&vault, &store, &proposal).unwrap();

        let updated = store.find_by_slug("englisch-9").unwrap().unwrap();
        assert_eq!(updated.title, "English G Access 5");
        assert_eq!(updated.tags, vec!["Australia", "Unit 1"]);
        let file = crate::bookfile::read_book_file(&vault.book_dir("englisch-9"))
            .unwrap()
            .unwrap();
        assert_eq!(file.title, "English G Access 5");

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn proposal_roundtrip() {
        let dir = std::env::temp_dir().join(format!("lore-proposals-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault = Vault::open(&dir).unwrap();
        let proposal = new_metadata_proposal(
            "math6",
            None,
            serde_json::json!({ "title": "Mathematik 6" }),
            Some("test".into()),
        );
        append_proposal(&vault, &proposal).unwrap();
        let back = read_proposals(&vault).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].status, "pending");
        assert!(mark(&vault, &proposal.id, "rejected").unwrap());
        assert_eq!(read_proposals(&vault).unwrap()[0].status, "rejected");
        std::fs::remove_dir_all(dir).ok();
    }
}
