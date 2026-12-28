//! Metadata-only relations between separate materials in a vault.
//!
//! The first relation is a worksheet/book and its separate answer key. It is
//! deliberately conservative: normalized base titles must match exactly after
//! removing type words, subjects must match and grades must overlap when both
//! are set. No content or embedding inference is involved, so the relation is
//! deterministic and cheap to rebuild.

use serde::Serialize;

use crate::chunk::{material_is_answer_key, material_is_task_sheet};
use crate::db::Store;
use crate::error::Result;
use crate::model::Book;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelatedMaterial {
    pub book_slug: String,
    pub book_title: String,
    pub material_type: String,
    /// `answer_key` from a worksheet/source view, or `source_material` from an
    /// answer-key view.
    pub relation: String,
    pub reason: String,
}

fn fold_char(ch: char) -> char {
    match ch.to_lowercase().next().unwrap_or(ch) {
        'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => 'a',
        'ö' | 'ó' | 'ò' | 'ô' | 'õ' => 'o',
        'ü' | 'ú' | 'ù' | 'û' => 'u',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

fn base_title_tokens(title: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let flush = |token: &mut String, out: &mut Vec<String>| {
        if token.is_empty() {
            return;
        }
        let folded = token.chars().map(fold_char).collect::<String>();
        token.clear();
        const TYPE_WORDS: &[&str] = &[
            "worksheet",
            "worksheets",
            "arbeitsblatt",
            "arbeitsblatter",
            "arbeitsblaetter",
            "tasks",
            "task",
            "aufgaben",
            "ubungen",
            "uebungen",
            "ubung",
            "uebung",
            "answer",
            "answers",
            "key",
            "keys",
            "solution",
            "solutions",
            "losung",
            "losungen",
            "loesung",
            "loesungen",
            "musterlosung",
            "musterloesung",
            "losungsblatt",
            "loesungsblatt",
            "blatt",
            "sheet",
            "handout",
            "merkblatt",
            "source",
            "material",
            "materialien",
            "version",
            "final",
            "kopie",
            "copy",
            "the",
            "der",
            "die",
            "das",
            "und",
            "and",
            "for",
            "fur",
            "with",
            "mit",
        ];
        if !folded.is_empty() && !TYPE_WORDS.contains(&folded.as_str()) {
            out.push(folded);
        }
    };
    for ch in title.chars() {
        if ch == 'ß' || ch == 'ẞ' {
            current.push_str("ss");
        } else if ch.is_alphanumeric() {
            current.push(ch);
        } else {
            flush(&mut current, &mut out);
        }
    }
    flush(&mut current, &mut out);
    out.sort();
    out
}

fn grades_overlap(left: &Book, right: &Book) -> bool {
    let a = left.effective_grades();
    let b = right.effective_grades();
    a.is_empty() || b.is_empty() || a.iter().any(|grade| b.contains(grade))
}

fn material_is_answer_key_book(book: &Book) -> bool {
    material_is_answer_key(&book.material_type)
        || crate::infer_material_type(&book.title).as_deref() == Some("answer-key")
}

/// Find same-vault materials that are a separate answer key for `book` (or,
/// from an answer-key view, the source worksheet/material).
pub fn related_materials(store: &Store, book: &Book) -> Result<Vec<RelatedMaterial>> {
    let own_key = base_title_tokens(&book.title);
    if own_key.len() < 2 || !own_key.iter().any(|token| token.chars().count() >= 3) {
        return Ok(Vec::new());
    }
    let own_is_key = material_is_answer_key_book(book);
    let mut related = Vec::new();
    for other in store.list_books()? {
        if other.id == book.id || !other.subject.eq_ignore_ascii_case(&book.subject) {
            continue;
        }
        if !grades_overlap(book, &other) {
            continue;
        }
        let other_is_key = material_is_answer_key_book(&other);
        if own_is_key == other_is_key {
            continue;
        }
        // A source material for an answer key must itself be a task-bearing type.
        if own_is_key
            && !material_is_task_sheet(&other.material_type)
            && other.material_type != "book"
            && other.material_type != "textbook"
        {
            continue;
        }
        if base_title_tokens(&other.title) != own_key {
            continue;
        }
        let (relation, reason) = if own_is_key {
            (
                "source_material",
                "matching base title, subject and grade with an answer-key companion",
            )
        } else {
            (
                "answer_key",
                "matching base title, subject and grade with a separate answer key",
            )
        };
        related.push(RelatedMaterial {
            book_slug: other.slug,
            book_title: other.title,
            material_type: other.material_type,
            relation: relation.to_string(),
            reason: reason.to_string(),
        });
    }
    related.sort_by(|a, b| a.book_slug.cmp(&b.book_slug));
    Ok(related)
}

/// Related materials for a set of books (typically the books represented in a
/// search result page), de-duplicated in first-seen order.
pub fn related_materials_for_books(
    store: &Store,
    book_ids: &[i64],
) -> Result<Vec<RelatedMaterial>> {
    let mut seen_books = std::collections::HashSet::new();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for book_id in book_ids {
        if !seen_books.insert(*book_id) {
            continue;
        }
        let Some(book) = store.get_book(*book_id)? else {
            continue;
        };
        for relation in related_materials(store, &book)? {
            if seen.insert((relation.book_slug.clone(), relation.relation.clone())) {
                out.push(relation);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_title_removes_type_words_and_folds_umlauts() {
        assert_eq!(
            base_title_tokens("Passive Voice - Mixed Tenses (Tasks)"),
            base_title_tokens("Passive Voice - Mixed Tenses (Solutions)")
        );
        assert_eq!(
            base_title_tokens("Passive Voice 3 - Worksheet"),
            base_title_tokens("the_passive_voice_3 - Answer Key")
        );
        assert_eq!(
            base_title_tokens("Lösungsblatt Mathe 7"),
            base_title_tokens("Arbeitsblatt Mathe 7")
        );
        assert_ne!(
            base_title_tokens("Mathe 7 Aufgaben"),
            base_title_tokens("Mathe 8 Loesungen")
        );
    }

    #[test]
    fn pairs_worksheet_and_answer_key_by_base_title_subject_and_grade() {
        let store = Store::open_in_memory().unwrap();
        let worksheet = Book::new(
            "passive-voice-3-worksheet",
            "Passive Voice 3 - Worksheet",
            None,
            "English",
            Some(8),
            "en",
            "sha1",
        )
        .with_material_type("worksheet")
        .with_grades(vec![8]);
        let key = Book::new(
            "passive-voice-3-answer-key",
            "Passive Voice 3 - Answer Key",
            None,
            "English",
            Some(8),
            "en",
            "sha2",
        )
        .with_material_type("answer-key")
        .with_grades(vec![8]);
        let other_subject = Book::new(
            "andere-key",
            "Passive Voice 3 - Answer Key",
            None,
            "Geschichte",
            Some(8),
            "de",
            "sha3",
        )
        .with_material_type("answer-key");
        let id = store.upsert_book(&worksheet).unwrap();
        store.upsert_book(&key).unwrap();
        store.upsert_book(&other_subject).unwrap();
        let stored = store.get_book(id).unwrap().unwrap();
        let related = related_materials(&store, &stored).unwrap();
        assert_eq!(related.len(), 1);
        assert_eq!(related[0].book_slug, "passive-voice-3-answer-key");
        assert_eq!(related[0].relation, "answer_key");

        let key_book = store
            .find_by_slug("passive-voice-3-answer-key")
            .unwrap()
            .unwrap();
        let reverse = related_materials(&store, &key_book).unwrap();
        assert_eq!(reverse.len(), 1);
        assert_eq!(reverse[0].relation, "source_material");
    }
}
