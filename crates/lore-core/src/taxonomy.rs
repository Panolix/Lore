//! Read-only taxonomy lookup and book-level filtering by approved stable IDs.
//! A book tag label alone is not proof of curriculum membership.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::{CoreError, Curriculum, CurriculumNode, Result, Store, Vault};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurriculumSelection {
    pub curriculum_id: String,
    pub node_id: Option<String>,
}

pub fn load_taxonomies(vault: &Vault) -> Result<Vec<Curriculum>> {
    let mut ids = HashSet::new();
    crate::list_curricula(vault)?
        .iter()
        .map(|path| {
            let curriculum = crate::load_curriculum(path)?;
            validate(&curriculum)?;
            if !ids.insert(curriculum.id.clone()) {
                return Err(CoreError::msg(
                    "Duplicate curriculum ID in stored taxonomies",
                ));
            }
            Ok(curriculum)
        })
        .collect()
}

pub fn validate(curriculum: &Curriculum) -> Result<()> {
    let id = curriculum.id.trim();
    if curriculum.schema_version != crate::curriculum::CURRICULUM_SCHEMA_VERSION
        || id.is_empty()
        || id == "."
        || id == ".."
        || id.contains(['/', '\\', ':'])
        || id.chars().any(char::is_control)
    {
        return Err(CoreError::msg(
            "Unsupported, unnamed or unsafe curriculum ID",
        ));
    }
    let mut ids = HashSet::new();
    for (_, node) in crate::flatten_curriculum(curriculum) {
        if node.id.trim().is_empty() || node.label.trim().is_empty() || !ids.insert(&node.id) {
            return Err(CoreError::msg(
                "Curriculum nodes need unique, nonempty IDs and labels",
            ));
        }
    }
    Ok(())
}

fn find_node<'a>(nodes: &'a [CurriculumNode], id: &str) -> Option<&'a CurriculumNode> {
    for node in nodes {
        if node.id == id {
            return Some(node);
        }
        if let Some(found) = find_node(&node.children, id) {
            return Some(found);
        }
    }
    None
}

fn selected_nodes<'a>(
    curriculum: &'a Curriculum,
    node: Option<&str>,
) -> Result<&'a [CurriculumNode]> {
    match node {
        Some(id) => find_node(&curriculum.nodes, id)
            .map(std::slice::from_ref)
            .ok_or_else(|| CoreError::msg(format!("Unknown curriculum node '{id}'"))),
        None => Ok(&curriculum.nodes),
    }
}

fn curriculum(vault: &Vault, id: &str) -> Result<Curriculum> {
    load_taxonomies(vault)?
        .into_iter()
        .find(|curriculum| curriculum.id == id)
        .ok_or_else(|| CoreError::msg(format!("Unknown curriculum '{id}'")))
}

pub fn topics_payload(vault: &Vault, id: &str, node: Option<&str>) -> Result<serde_json::Value> {
    let curriculum = curriculum(vault, id)?;
    let selected = selected_nodes(&curriculum, node)?;
    let mut topics = Vec::new();
    fn visit(
        nodes: &[CurriculumNode],
        parent: Option<&str>,
        depth: usize,
        out: &mut Vec<serde_json::Value>,
    ) {
        for node in nodes {
            out.push(
                serde_json::json!({"id": node.id, "label": node.label, "label_en": node.label_en,
                "aliases": node.aliases, "parent_id": parent, "depth": depth,
                "children": node.children.iter().map(|child| &child.id).collect::<Vec<_>>()}),
            );
            visit(&node.children, Some(&node.id), depth + 1, out);
        }
    }
    // Depth is relative to the requested subtree. Its root has no returned parent.
    visit(selected, None, 0, &mut topics);
    Ok(
        serde_json::json!({"source": "curriculum", "curriculum_id": curriculum.id,
        "subject": curriculum.subject, "grade": curriculum.grade, "version": curriculum.version,
        "count": topics.len(), "topics": topics}),
    )
}

/// Includes the selected node's descendants, but only explicitly approved rows.
/// This selects whole materials, not a claim that every passage covers the topic.
pub fn approved_book_ids(
    vault: &Vault,
    store: &Store,
    selection: &CurriculumSelection,
) -> Result<Vec<i64>> {
    let curriculum = curriculum(vault, &selection.curriculum_id)?;
    let selected = selected_nodes(&curriculum, selection.node_id.as_deref())?;
    let mut ids = HashSet::new();
    fn collect<'a>(nodes: &'a [CurriculumNode], ids: &mut HashSet<&'a str>) {
        for node in nodes {
            ids.insert(node.id.as_str());
            collect(&node.children, ids);
        }
    }
    collect(selected, &mut ids);
    let mut books = Vec::new();
    for book in store.list_books()? {
        // Missing master folders must not become members from a stale cache.
        if !vault.book_dir(&book.slug).is_dir() {
            continue;
        }
        let tags = crate::curriculum::read_tags(vault, &book.slug)?;
        if tags.curriculum_id != curriculum.id {
            continue;
        }
        if tags.schema_version != crate::curriculum::CURRICULUM_SCHEMA_VERSION {
            return Err(CoreError::msg(
                "Unsupported tag-file schema in selected curriculum",
            ));
        }
        if tags
            .suggestions
            .iter()
            .any(|tag| tag.status == "approved" && ids.contains(tag.node_id.as_str()))
        {
            books.push(book.id);
        }
    }
    books.sort_unstable();
    Ok(books)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Book, TagFile, TagSuggestion};

    fn fixture() -> (tempfile::TempDir, Vault, Store, CurriculumSelection, i64) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open_in_memory().unwrap();
        let curriculum = Curriculum {
            schema_version: 1,
            id: "course".into(),
            subject: "English".into(),
            school_type: "school".into(),
            grade: 9,
            version: "2026".into(),
            nodes: vec![CurriculumNode {
                id: "ROOT".into(),
                label: "Grammar".into(),
                label_en: None,
                aliases: vec![],
                children: vec![CurriculumNode {
                    id: "LEAF".into(),
                    label: "Passiv".into(),
                    label_en: Some("Passive voice".into()),
                    aliases: vec!["passive".into()],
                    children: vec![],
                }],
            }],
        };
        crate::save_curriculum(&vault.root().join("curriculum/course.yaml"), &curriculum).unwrap();
        let id = store
            .upsert_book(&Book::new(
                "book",
                "Book",
                None,
                "English",
                Some(9),
                "en",
                "test",
            ))
            .unwrap();
        std::fs::create_dir_all(vault.book_dir("book")).unwrap();
        (
            dir,
            vault,
            store,
            CurriculumSelection {
                curriculum_id: "course".into(),
                node_id: Some("ROOT".into()),
            },
            id,
        )
    }

    #[test]
    fn filters_require_approved_stable_ids_and_include_descendants() {
        let (_dir, vault, store, mut selection, id) = fixture();
        for (curriculum_id, status, expected) in [
            ("course", "suggested", false),
            ("course", "rejected", false),
            ("other", "approved", false),
            ("course", "approved", true),
        ] {
            crate::curriculum::save_tags(
                &vault,
                "book",
                &TagFile {
                    schema_version: 1,
                    curriculum_id: curriculum_id.into(),
                    suggestions: vec![TagSuggestion {
                        node_id: "LEAF".into(),
                        status: status.into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(
                approved_book_ids(&vault, &store, &selection).unwrap(),
                if expected { vec![id] } else { vec![] }
            );
        }
        selection.node_id = Some("LEAF".into());
        assert_eq!(
            approved_book_ids(&vault, &store, &selection).unwrap(),
            vec![id]
        );
    }

    #[test]
    fn lookup_returns_taxonomy_not_catalog_and_unknown_ids_fail() {
        let (_dir, vault, store, mut selection, _) = fixture();
        let payload = topics_payload(&vault, "course", None).unwrap();
        assert_eq!(payload["source"], "curriculum");
        assert_eq!(payload["count"], 2);
        assert_eq!(payload["topics"][1]["parent_id"], "ROOT");
        assert_eq!(
            topics_payload(&vault, "course", Some("LEAF")).unwrap()["count"],
            1
        );
        assert!(topics_payload(&vault, "course", Some("unknown")).is_err());
        assert!(topics_payload(&vault, "missing", None).is_err());
        selection.node_id = Some("unknown".into());
        assert!(approved_book_ids(&vault, &store, &selection).is_err());
    }

    #[test]
    fn corrupt_or_future_tags_are_errors_not_an_unfiltered_search() {
        let (_dir, vault, store, selection, _) = fixture();
        std::fs::write(crate::curriculum::tags_path(&vault, "book"), "invalid").unwrap();
        assert!(approved_book_ids(&vault, &store, &selection).is_err());
        crate::curriculum::save_tags(
            &vault,
            "book",
            &TagFile {
                schema_version: 2,
                curriculum_id: "course".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(approved_book_ids(&vault, &store, &selection).is_err());
    }

    #[test]
    fn missing_tags_create_no_membership_or_files() {
        let (_dir, vault, store, selection, _) = fixture();
        assert!(
            approved_book_ids(&vault, &store, &selection)
                .unwrap()
                .is_empty()
        );
        assert!(!crate::curriculum::tags_path(&vault, "book").exists());
        assert!(!vault.root().join("catalog/catalog.json").exists());
    }

    #[test]
    fn curriculum_ids_must_be_filename_safe() {
        let (_dir, vault, _store, selection, _) = fixture();
        // A valid fixture still loads.
        assert!(topics_payload(&vault, &selection.curriculum_id, None).is_ok());
        let mut bad = crate::Curriculum {
            schema_version: 1,
            id: "../escape".into(),
            subject: "English".into(),
            school_type: "school".into(),
            grade: 9,
            version: "2026".into(),
            nodes: vec![],
        };
        assert!(validate(&bad).is_err());
        bad.id = "safe-id".into();
        assert!(validate(&bad).is_ok());
    }
}
