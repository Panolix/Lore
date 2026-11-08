//! Retrieval evaluation: recall@5, recall@10 and MRR against a question set.
//!
//! A question is relevant if a hit matches any expected chunk id, page or
//! section. Page expectations accept a range such as `"57-58"`.

use crate::db::{SearchFilters, SearchHit, Store};
use crate::error::{CoreError, Result};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EvalQuestion {
    pub query: String,
    #[serde(default)]
    pub book: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub expect_chunks: Vec<String>,
    #[serde(default)]
    pub expect_pages: Vec<String>,
    #[serde(default)]
    pub expect_sections: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct QuestionResult {
    pub query: String,
    pub book: Option<String>,
    pub kind: Option<String>,
    pub note: Option<String>,
    /// 1-based rank of the first relevant hit.
    pub rank: Option<usize>,
    pub top_hit: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct EvalReport {
    pub total: usize,
    pub found: usize,
    pub recall_at_5: f32,
    pub recall_at_10: f32,
    pub mrr: f32,
    pub results: Vec<QuestionResult>,
}

pub fn parse_questions(text: &str) -> Result<Vec<EvalQuestion>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut questions = Vec::new();

    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let question: EvalQuestion = serde_json::from_str(line)
            .map_err(|error| CoreError::msg(format!("line {}: {error}", index + 1)))?;

        if question.expect_chunks.is_empty()
            && question.expect_pages.is_empty()
            && question.expect_sections.is_empty()
        {
            return Err(CoreError::msg(format!(
                "line {}: add expect_chunks, expect_pages or expect_sections",
                index + 1
            )));
        }
        if !question.expect_pages.is_empty() && question.book.is_none() {
            return Err(CoreError::msg(format!(
                "line {}: expect_pages needs a book, otherwise a page in any book counts",
                index + 1
            )));
        }

        questions.push(question);
    }

    if questions.is_empty() {
        return Err(CoreError::msg("the evaluation set is empty"));
    }

    Ok(questions)
}

pub fn evaluate(store: &Store, questions: &[EvalQuestion], limit: usize) -> Result<EvalReport> {
    let limit = limit.max(10);
    evaluate_inner(store, questions, limit, |query, filters| {
        store.search(query, filters, limit)
    })
}

pub fn evaluate_with_vectors(
    store: &Store,
    questions: &[EvalQuestion],
    limit: usize,
    model: &str,
    vectors: &std::collections::HashMap<String, Vec<f32>>,
) -> Result<EvalReport> {
    let limit = limit.max(10);
    evaluate_inner(store, questions, limit, |query, filters| {
        store.search_hybrid(
            query,
            filters,
            limit,
            model,
            vectors.get(query).map(Vec::as_slice),
        )
    })
}

/// Run the evaluation with a custom search closure, for example to rerank the
/// candidates before they are ranked.
pub fn evaluate_with(
    store: &Store,
    questions: &[EvalQuestion],
    limit: usize,
    search: impl FnMut(&str, &SearchFilters) -> Result<Vec<SearchHit>>,
) -> Result<EvalReport> {
    evaluate_inner(store, questions, limit.max(10), search)
}

fn evaluate_inner(
    store: &Store,
    questions: &[EvalQuestion],
    _limit: usize,
    mut search: impl FnMut(&str, &SearchFilters) -> Result<Vec<SearchHit>>,
) -> Result<EvalReport> {
    let mut results = Vec::with_capacity(questions.len());
    let mut found = 0usize;
    let mut recall5 = 0.0f32;
    let mut recall10 = 0.0f32;
    let mut mrr = 0.0f32;

    for question in questions {
        let book_id = match question.book.as_deref() {
            Some(slug) => store.find_by_slug(slug)?.map(|book| book.id),
            None => None,
        };

        let error = if question.book.is_some() && book_id.is_none() {
            Some(format!(
                "unknown book '{}'",
                question.book.as_deref().unwrap_or_default()
            ))
        } else if !question.expect_pages.is_empty() && question.book.is_none() {
            Some("expect_pages requires a book".to_string())
        } else {
            None
        };

        let hits = if error.is_some() {
            Vec::new()
        } else {
            search(
                &question.query,
                &SearchFilters {
                    book_id,
                    kind: question.kind.clone(),
                },
            )?
        };

        let rank = hits
            .iter()
            .position(|hit| is_relevant(question, hit))
            .map(|index| index + 1);

        if let Some(rank) = rank {
            found += 1;
            if rank <= 5 {
                recall5 += 1.0;
            }
            if rank <= 10 {
                recall10 += 1.0;
            }
            mrr += 1.0 / rank as f32;
        }

        let top_hit = hits.first().map(summarise);

        results.push(QuestionResult {
            query: question.query.clone(),
            book: question.book.clone(),
            kind: question.kind.clone(),
            note: question.note.clone(),
            rank,
            top_hit,
            error,
        });
    }

    let total = questions.len().max(1) as f32;

    Ok(EvalReport {
        total: questions.len(),
        found,
        recall_at_5: recall5 / total,
        recall_at_10: recall10 / total,
        mrr: mrr / total,
        results,
    })
}

fn is_relevant(question: &EvalQuestion, hit: &SearchHit) -> bool {
    if question.expect_chunks.iter().any(|id| id == &hit.chunk_id) {
        return true;
    }

    // Prefer the number printed on the page; fall back to the scan position
    // for books where no printed number was found.
    let pages = hit.printed_pages.as_deref().unwrap_or(&hit.pages);
    if question
        .expect_pages
        .iter()
        .any(|page| page_in_range(pages, page))
    {
        return true;
    }

    let haystack = format!(
        "{} {}",
        hit.section.as_deref().unwrap_or_default(),
        hit.chapter.as_deref().unwrap_or_default()
    )
    .to_lowercase();

    question
        .expect_sections
        .iter()
        .any(|section| haystack.contains(&section.to_lowercase()))
}

/// `"4"` matches a chunk on page 4; `"57-58"` matches chunks spanning that range.
fn page_in_range(chunk_pages: &str, expected: &str) -> bool {
    let Ok(page) = expected.trim().parse::<u32>() else {
        return false;
    };

    let mut parts = chunk_pages.split('-');
    let start = parts
        .next()
        .and_then(|part| part.trim().parse::<u32>().ok());
    let end = parts
        .next()
        .and_then(|part| part.trim().parse::<u32>().ok())
        .or(start);

    match (start, end) {
        (Some(start), Some(end)) => page >= start && page <= end,
        _ => false,
    }
}

fn summarise(hit: &SearchHit) -> String {
    match &hit.printed_pages {
        Some(printed) => format!(
            "{} · p.{} (scan {}) · {}",
            hit.book_title, printed, hit.pages, hit.kind
        ),
        None => format!("{} · p.{} · {}", hit.book_title, hit.pages, hit.kind),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::Chunk;
    use crate::model::Book;

    fn chunk(id: &str, text: &str, kind: &str, pages: &str) -> Chunk {
        Chunk {
            chunk_id: id.to_string(),
            chapter: Some("Kapitel 3".into()),
            section: Some("Übungen".into()),
            pages: pages.to_string(),
            kind: kind.to_string(),
            tokens: 10,
            text: text.to_string(),
            text_hash: crate::chunk::content_hash(text),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: String::new(),
        }
    }

    fn store_with_chunks() -> Store {
        let store = Store::open_in_memory().unwrap();
        let book = Book::new(
            "math6",
            "Mathematik 6",
            None,
            "mathematics",
            Some(6),
            "de",
            "sha",
        );
        let id = store.upsert_book(&book).unwrap();
        store
            .replace_chunks(
                id,
                &[
                    chunk(
                        "c1",
                        "Brüche addieren mit gemeinsamem Nenner",
                        "explanation",
                        "57",
                    ),
                    chunk("c2", "Aufgabe: Addiere 1/2 und 1/3", "exercise", "58"),
                ],
            )
            .unwrap();
        store
    }

    #[test]
    fn page_ranges_match() {
        assert!(page_in_range("57", "57"));
        assert!(page_in_range("57-58", "58"));
        assert!(page_in_range("57-58", "57"));
        assert!(!page_in_range("57-58", "59"));
        assert!(!page_in_range("oops", "1"));
    }

    #[test]
    fn metrics_are_computed() {
        let store = store_with_chunks();
        let questions = vec![
            EvalQuestion {
                query: "gemeinsamer Nenner".into(),
                book: Some("math6".into()),
                kind: None,
                expect_chunks: vec!["c1".into()],
                expect_pages: vec![],
                expect_sections: vec![],
                note: None,
            },
            EvalQuestion {
                query: "Addiere".into(),
                book: Some("math6".into()),
                kind: Some("exercise".into()),
                expect_chunks: vec![],
                expect_pages: vec!["58".into()],
                expect_sections: vec![],
                note: None,
            },
            EvalQuestion {
                query: "Photosynthese".into(),
                book: None,
                kind: None,
                expect_chunks: vec!["missing".into()],
                expect_pages: vec![],
                expect_sections: vec![],
                note: None,
            },
        ];

        let report = evaluate(&store, &questions, 10).unwrap();
        assert_eq!(report.total, 3);
        assert_eq!(report.found, 2);
        assert!((report.recall_at_5 - 2.0 / 3.0).abs() < 0.001);
        assert!((report.recall_at_10 - 2.0 / 3.0).abs() < 0.001);
        assert!(report.mrr > 0.5);
        assert_eq!(report.results[2].rank, None);
    }

    #[test]
    fn unknown_book_is_reported() {
        let store = store_with_chunks();
        let questions = vec![EvalQuestion {
            query: "Nenner".into(),
            book: Some("does-not-exist".into()),
            kind: None,
            expect_chunks: vec!["c1".into()],
            expect_pages: vec![],
            expect_sections: vec![],
            note: None,
        }];

        let report = evaluate(&store, &questions, 10).unwrap();
        assert_eq!(report.found, 0);
        assert!(report.results[0].error.is_some());
    }

    #[test]
    fn parse_requires_expectations() {
        let bad = r#"{"query":"Nenner"}"#;
        assert!(parse_questions(bad).is_err());

        let missing_book = r#"{"query":"Nenner","expect_pages":["57"]}"#;
        assert!(parse_questions(missing_book).is_err());

        let good = r#"{"query":"Nenner","book":"math6","expect_pages":["57"]}"#;
        assert_eq!(parse_questions(good).unwrap().len(), 1);
    }

    #[test]
    fn hybrid_evaluation_uses_vectors() {
        let store = store_with_chunks();
        let book_id = store.find_by_slug("math6").unwrap().unwrap().id;
        store
            .replace_embeddings(
                book_id,
                "m",
                2,
                &[
                    (
                        "c1".to_string(),
                        crate::chunk::content_hash("Brüche addieren mit gemeinsamem Nenner"),
                        vec![1.0, 0.0],
                    ),
                    (
                        "c2".to_string(),
                        crate::chunk::content_hash("Aufgabe: Addiere 1/2 und 1/3"),
                        vec![0.0, 1.0],
                    ),
                ],
            )
            .unwrap();

        let questions = vec![EvalQuestion {
            query: "zzz".into(),
            book: Some("math6".into()),
            kind: None,
            expect_chunks: vec!["c2".into()],
            expect_pages: vec![],
            expect_sections: vec![],
            note: None,
        }];

        let mut vectors = std::collections::HashMap::new();
        vectors.insert("zzz".to_string(), vec![0.0, 1.0]);

        let report = evaluate_with_vectors(&store, &questions, 10, "m", &vectors).unwrap();
        assert_eq!(report.found, 1);
    }
}
