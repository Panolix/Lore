//! Local assistant proposals.
//!
//! The model never acts. `lore assist` writes a proposal to
//! `proposals.jsonl`; a human approves or rejects it with `lore proposals`.
//! The same file is the base for the in-app Suggestions queue.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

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
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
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
    let _lock = proposal_lock(vault)?;
    write_unlocked(vault, proposals)
}

fn write_unlocked(vault: &Vault, proposals: &[Proposal]) -> Result<()> {
    let mut output = String::new();
    for proposal in proposals {
        output.push_str(&serde_json::to_string(proposal)?);
        output.push('\n');
    }
    crate::fsutil::write_text_atomic(&proposals_path(vault), &output)
}

pub fn append_proposal(vault: &Vault, proposal: &Proposal) -> Result<()> {
    let _lock = proposal_lock(vault)?;
    let mut proposals = read_proposals(vault)?;
    proposals.push(proposal.clone());
    write_unlocked(vault, &proposals)
}

pub fn mark(vault: &Vault, id: &str, status: &str) -> Result<bool> {
    let _lock = proposal_lock(vault)?;
    if !matches!(status, "approved" | "rejected") {
        return Err(crate::CoreError::msg("unsupported proposal decision"));
    }
    let mut proposals = read_proposals(vault)?;
    let Some(proposal) = proposals.iter_mut().find(|proposal| proposal.id == id) else {
        return Ok(false);
    };
    if proposal.status == "applying" {
        return Err(crate::CoreError::msg(
            "proposal has an incomplete application; inspect it before deciding",
        ));
    }
    if proposal.status != "pending" {
        return Err(crate::CoreError::msg(format!(
            "proposal is {}, not pending; decide only pending proposals",
            proposal.status
        )));
    }
    proposal.status = status.to_string();
    proposal.decided_at = Some(now());
    write_unlocked(vault, &proposals)?;
    Ok(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalRecovery {
    /// Apply the proposal again. Metadata/tag application is idempotent.
    Retry,
    /// Mark the incomplete record rejected without claiming to undo target changes.
    Dismiss,
}

/// Proposals left in `applying` by a crash or a failed finalization.
pub fn incomplete_proposals(vault: &Vault) -> Result<Vec<Proposal>> {
    Ok(read_proposals(vault)?
        .into_iter()
        .filter(|proposal| proposal.status == "applying")
        .collect())
}

/// Explicit recovery for an interrupted proposal. Retry re-applies the target;
/// Dismiss only closes the journal record and leaves any partial target changes
/// in place for inspection.
pub fn recover_proposal(
    vault: &Vault,
    store: &Store,
    id: &str,
    action: ProposalRecovery,
) -> Result<String> {
    let _lock = proposal_lock(vault)?;
    let mut proposals = read_proposals(vault)?;
    let index = proposals
        .iter()
        .position(|proposal| proposal.id == id)
        .ok_or_else(|| crate::CoreError::msg("proposal not found"))?;
    if proposals[index].status != "applying" {
        return Err(crate::CoreError::msg(format!(
            "proposal is {}, not applying",
            proposals[index].status
        )));
    }
    match action {
        ProposalRecovery::Retry => {
            let message = apply(vault, store, &proposals[index])?;
            proposals[index].status = "approved".into();
            proposals[index].decided_at = Some(now());
            write_unlocked(vault, &proposals)?;
            Ok(format!("{message}; proposal marked approved"))
        }
        ProposalRecovery::Dismiss => {
            proposals[index].status = "rejected".into();
            proposals[index].decided_at = Some(now());
            write_unlocked(vault, &proposals)?;
            Ok("proposal dismissed; partial target changes were not reverted".into())
        }
    }
}

fn proposal_lock(vault: &Vault) -> Result<std::fs::File> {
    let path = vault.cache_dir().join("proposals.lock");
    std::fs::create_dir_all(vault.cache_dir())?;
    let file = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.try_lock().map_err(|error| {
        crate::CoreError::msg(format!("another proposal writer is active: {error}"))
    })?;
    Ok(file)
}

/// Journal before applying, so a failure/crash cannot leave an applied proposal
/// looking pending and eligible for a second application. Incomplete records
/// remain `applying` for explicit recovery; no automatic retry is safe.
pub fn approve(vault: &Vault, store: &Store, id: &str) -> Result<String> {
    approve_inner(vault, store, id, write_unlocked)
}

fn approve_inner(
    vault: &Vault,
    store: &Store,
    id: &str,
    finalize: impl FnOnce(&Vault, &[Proposal]) -> Result<()>,
) -> Result<String> {
    let _lock = proposal_lock(vault)?;
    let mut proposals = read_proposals(vault)?;
    let index = proposals
        .iter()
        .position(|proposal| proposal.id == id)
        .ok_or_else(|| crate::CoreError::msg("proposal not found"))?;
    if proposals[index].status != "pending" {
        return Err(crate::CoreError::msg(format!(
            "proposal is {}, not pending",
            proposals[index].status
        )));
    }
    proposals[index].status = "applying".into();
    write_unlocked(vault, &proposals)?;
    let message = apply(vault, store, &proposals[index]).map_err(|error| {
        crate::CoreError::msg(format!(
            "proposal application needs recovery (record kept as applying): {error}"
        ))
    })?;
    proposals[index].status = "approved".into();
    proposals[index].decided_at = Some(now());
    finalize(vault, &proposals).map_err(|error| {
        crate::CoreError::msg(format!(
            "proposal was applied but its decision could not be finalized; do not reapply: {error}"
        ))
    })?;
    Ok(message)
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
            let proposed_grade = match after.get("grade").and_then(|value| value.as_u64()) {
                Some(value) => {
                    if !(1..=13).contains(&value) {
                        return Err(crate::CoreError::msg(format!(
                            "proposed grade {value} is outside the supported range 1-13"
                        )));
                    }
                    Some(u8::try_from(value).map_err(|_| {
                        crate::CoreError::msg(format!(
                            "proposed grade {value} is not a valid school grade"
                        ))
                    })?)
                }
                None => None,
            };
            let grade = proposed_grade.or(book.grade);
            let existing_grades = book.effective_grades();
            let grades = match proposed_grade {
                Some(value) if existing_grades.contains(&value) => existing_grades,
                Some(value) => vec![value],
                None => existing_grades,
            };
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

            store.update_book_meta_with_grades(
                book.id,
                title,
                subject,
                grade,
                &grades,
                language,
                material_type,
                &tags,
            )?;
            if let Some(updated) = store.get_book(book.id)? {
                crate::bookfile::write_book_file_preserving(&vault.book_dir(&book.slug), &updated)?;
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
            if !crate::curriculum::approve_tag(vault, store, &proposal.target, unit, node)? {
                return Err(crate::CoreError::msg(
                    "tag proposal target is no longer a pending suggestion",
                ));
            }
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
    fn failed_finalization_never_leaves_an_applied_proposal_pending() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = crate::Book::new("book", "Original", None, "", None, "en", "test");
        store.upsert_book(&book).unwrap();
        let proposal =
            new_metadata_proposal("book", None, serde_json::json!({"title":"Approved"}), None);
        append_proposal(&vault, &proposal).unwrap();
        let result = approve_inner(&vault, &store, &proposal.id, |_, _| {
            Err(crate::CoreError::msg("simulated final write failure"))
        });
        assert!(result.is_err());
        assert_eq!(read_proposals(&vault).unwrap()[0].status, "applying");
        assert_eq!(
            store.find_by_slug("book").unwrap().unwrap().title,
            "Approved"
        );
        assert!(approve(&vault, &store, &proposal.id).is_err());
    }

    #[test]
    fn proposals_accept_utf8_bom_from_a_hand_edited_file() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let proposal =
            new_metadata_proposal("book", None, serde_json::json!({"title":"New"}), None);
        let text = format!("\u{feff}{}\n", serde_json::to_string(&proposal).unwrap());
        std::fs::write(proposals_path(&vault), text).unwrap();
        assert_eq!(read_proposals(&vault).unwrap().len(), 1);
    }

    #[test]
    fn interrupted_proposal_can_be_retried_or_dismissed() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        store
            .upsert_book(&crate::Book::new(
                "book", "Original", None, "", None, "en", "test",
            ))
            .unwrap();
        let proposal =
            new_metadata_proposal("book", None, serde_json::json!({"title":"Approved"}), None);
        append_proposal(&vault, &proposal).unwrap();
        let mut rows = read_proposals(&vault).unwrap();
        rows[0].status = "applying".into();
        write_proposals(&vault, &rows).unwrap();

        assert_eq!(incomplete_proposals(&vault).unwrap().len(), 1);
        let message =
            recover_proposal(&vault, &store, &proposal.id, ProposalRecovery::Retry).unwrap();
        assert!(message.contains("marked approved"));
        assert_eq!(read_proposals(&vault).unwrap()[0].status, "approved");
        assert_eq!(
            store.find_by_slug("book").unwrap().unwrap().title,
            "Approved"
        );
    }

    #[test]
    fn dismissing_an_interrupted_proposal_closes_the_journal_without_undoing() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        store
            .upsert_book(&crate::Book::new(
                "book", "Original", None, "", None, "en", "test",
            ))
            .unwrap();
        let proposal =
            new_metadata_proposal("book", None, serde_json::json!({"title":"Approved"}), None);
        append_proposal(&vault, &proposal).unwrap();
        let result = approve_inner(&vault, &store, &proposal.id, |_, _| {
            Err(crate::CoreError::msg("simulated final write failure"))
        });
        assert!(result.is_err());

        let message =
            recover_proposal(&vault, &store, &proposal.id, ProposalRecovery::Dismiss).unwrap();
        assert!(message.contains("not reverted"));
        assert_eq!(read_proposals(&vault).unwrap()[0].status, "rejected");
        assert_eq!(
            store.find_by_slug("book").unwrap().unwrap().title,
            "Approved"
        );
    }

    #[test]
    fn approved_proposal_cannot_be_applied_again() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        store
            .upsert_book(&crate::Book::new(
                "book", "Original", None, "", None, "en", "test",
            ))
            .unwrap();
        let proposal =
            new_metadata_proposal("book", None, serde_json::json!({"title":"Approved"}), None);
        append_proposal(&vault, &proposal).unwrap();
        approve(&vault, &store, &proposal.id).unwrap();
        assert_eq!(read_proposals(&vault).unwrap()[0].status, "approved");
        assert!(approve(&vault, &store, &proposal.id).is_err());
    }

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
    fn rejects_out_of_range_proposed_grades() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = crate::Book::new("book", "Original", None, "English", Some(9), "en", "test");
        store.upsert_book(&book).unwrap();

        for grade in [0u64, 14, 300] {
            let proposal =
                new_metadata_proposal("book", None, serde_json::json!({"grade": grade}), None);
            let error = apply(&vault, &store, &proposal).unwrap_err();
            assert!(
                error.to_string().contains("grade"),
                "unexpected error for grade {grade}: {error}"
            );
            assert_eq!(store.find_by_slug("book").unwrap().unwrap().grade, Some(9));
        }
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
