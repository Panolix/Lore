//! Retrieval evaluation: recall@5, recall@10 and MRR against a question set.
//!
//! A question is relevant if a hit matches any expected chunk id, page or
//! section. Page expectations accept a range such as `"57-58"`.

use crate::db::{SearchFilters, SearchHit, Store};
use crate::error::{CoreError, Result};

#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EvalNumbering {
    /// Preserve legacy behavior: printed pages when present, otherwise scan pages.
    #[default]
    Auto,
    Scan,
    Printed,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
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
    /// A negative question expects no retrieved candidates, not merely no gold hit.
    #[serde(default)]
    pub expect_none: bool,
    #[serde(default)]
    pub page_numbering: EvalNumbering,
    #[serde(default)]
    pub note: Option<String>,
    /// Search the whole library instead of restricting to `book`. The
    /// expected book/pages still define relevance, so this measures
    /// cross-material competition while keeping gold labels.
    #[serde(default)]
    pub unscoped: bool,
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
    pub expect_none: bool,
    pub returned_hits: usize,
    pub passed: bool,
    /// Score of the first returned hit (reranker probability when reranked,
    /// otherwise the fused/keyword score). Useful for threshold diagnostics.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_score: Option<f64>,
    /// Dense cosine similarity of the first returned hit in hybrid mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_dense_score: Option<f32>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct EvalReport {
    pub total: usize,
    pub positive_total: usize,
    pub found: usize,
    pub recall_at_5: f32,
    pub recall_at_10: f32,
    pub mrr: f32,
    pub negative_total: usize,
    pub negative_correct: usize,
    /// None means no negative cases were measured, not perfect abstention.
    pub negative_accuracy: Option<f32>,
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

        validate_question(&question)
            .map_err(|error| CoreError::msg(format!("line {}: {error}", index + 1)))?;

        questions.push(question);
    }

    if questions.is_empty() {
        return Err(CoreError::msg("the evaluation set is empty"));
    }

    Ok(questions)
}

fn validate_question(question: &EvalQuestion) -> Result<()> {
    if question.query.trim().is_empty() {
        return Err(CoreError::msg("query must not be empty"));
    }
    let has_expectations = !question.expect_chunks.is_empty()
        || !question.expect_pages.is_empty()
        || !question.expect_sections.is_empty();
    if question.expect_none == has_expectations {
        return Err(CoreError::msg(
            "use expect_none OR expect_chunks, expect_pages or expect_sections",
        ));
    }
    if question
        .book
        .as_deref()
        .is_some_and(|book| book.trim().is_empty())
    {
        return Err(CoreError::msg("book must not be empty"));
    }
    if !question.expect_pages.is_empty() && question.book.is_none() {
        return Err(CoreError::msg("expect_pages needs a book"));
    }
    if question
        .expect_pages
        .iter()
        .any(|page| page_range(page).is_none())
    {
        return Err(CoreError::msg(
            "expected pages must be positive numbers or ascending ranges",
        ));
    }
    if question
        .expect_chunks
        .iter()
        .chain(&question.expect_sections)
        .any(|value| value.trim().is_empty())
    {
        return Err(CoreError::msg(
            "expected IDs and section names must not be empty",
        ));
    }
    Ok(())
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
    if questions.is_empty() {
        return Err(CoreError::msg("the evaluation set is empty"));
    }
    for question in questions {
        validate_question(question)?;
    }
    let mut results = Vec::with_capacity(questions.len());
    let mut found = 0usize;
    let mut recall5 = 0.0f32;
    let mut recall10 = 0.0f32;
    let mut mrr = 0.0f32;
    let mut negative_correct = 0;

    for question in questions {
        let expected_book_id = match question.book.as_deref() {
            Some(slug) => store.find_by_slug(slug)?.map(|book| book.id),
            None => None,
        };

        let error = if question.book.is_some() && expected_book_id.is_none() {
            Some(format!(
                "unknown book '{}'",
                question.book.as_deref().unwrap_or_default()
            ))
        } else if !question.expect_pages.is_empty() && question.book.is_none() {
            Some("expect_pages requires a book".to_string())
        } else {
            None
        };
        let book_id = if question.unscoped {
            None
        } else {
            expected_book_id
        };

        let hits = if error.is_some() {
            Vec::new()
        } else {
            search(
                &question.query,
                &SearchFilters {
                    book_id,
                    kind: question.kind.clone(),
                    ..Default::default()
                },
            )?
        };

        let rank = hits
            .iter()
            .position(|hit| is_relevant(question, hit))
            .map(|index| index + 1);

        if !question.expect_none
            && let Some(rank) = rank
        {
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
        let top_score = hits.first().map(|hit| hit.score);
        let top_dense_score = hits.first().and_then(|hit| hit.dense_score);
        let passed = error.is_none()
            && if question.expect_none {
                hits.is_empty()
            } else {
                rank.is_some()
            };
        if question.expect_none && passed {
            negative_correct += 1;
        }

        results.push(QuestionResult {
            query: question.query.clone(),
            book: question.book.clone(),
            kind: question.kind.clone(),
            note: question.note.clone(),
            rank,
            top_hit,
            error,
            expect_none: question.expect_none,
            returned_hits: hits.len(),
            passed,
            top_score,
            top_dense_score,
        });
    }

    let negative_total = questions
        .iter()
        .filter(|question| question.expect_none)
        .count();
    let positive_total = questions.len() - negative_total;
    let total = positive_total.max(1) as f32;

    Ok(EvalReport {
        total: questions.len(),
        positive_total,
        found,
        recall_at_5: recall5 / total,
        recall_at_10: recall10 / total,
        mrr: mrr / total,
        negative_total,
        negative_correct,
        negative_accuracy: (negative_total > 0)
            .then_some(negative_correct as f32 / negative_total as f32),
        results,
    })
}

fn is_relevant(question: &EvalQuestion, hit: &SearchHit) -> bool {
    if question.expect_none
        || question
            .book
            .as_deref()
            .is_some_and(|book| book != hit.book_slug)
    {
        return false;
    }
    if question.expect_chunks.iter().any(|id| id == &hit.chunk_id) {
        return true;
    }

    // Prefer the number printed on the page; fall back to the scan position
    // for books where no printed number was found.
    let pages = match question.page_numbering {
        EvalNumbering::Auto => Some(hit.printed_pages.as_deref().unwrap_or(&hit.pages)),
        EvalNumbering::Scan => Some(hit.pages.as_str()),
        EvalNumbering::Printed => hit.printed_pages.as_deref(),
    };
    if question
        .expect_pages
        .iter()
        .any(|page| pages.is_some_and(|pages| page_in_range(pages, page)))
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
    match (page_range(chunk_pages), page_range(expected)) {
        (Some((start, end)), Some((expected_start, expected_end))) => {
            start <= expected_end && expected_start <= end
        }
        _ => false,
    }
}

fn page_range(value: &str) -> Option<(u32, u32)> {
    let mut parts = value.trim().split('-');
    let start = parts.next()?.trim().parse::<u32>().ok()?;
    let end = match parts.next() {
        Some(end) => end.trim().parse::<u32>().ok()?,
        None => start,
    };
    (start > 0 && start <= end && parts.next().is_none()).then_some((start, end))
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
            block_ids: Vec::new(),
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
        assert!(page_in_range("57-59", "58-60"));
        assert!(page_in_range("58", "57-59"));
        assert!(!page_in_range("57-59", "60-62"));
        assert!(!page_in_range("59-57", "58"));
        assert!(!page_in_range("57-59-extra", "58"));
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
                ..Default::default()
            },
            EvalQuestion {
                query: "Addiere".into(),
                book: Some("math6".into()),
                kind: Some("exercise".into()),
                expect_chunks: vec![],
                expect_pages: vec!["58".into()],
                expect_sections: vec![],
                note: None,
                ..Default::default()
            },
            EvalQuestion {
                query: "Photosynthese".into(),
                book: None,
                kind: None,
                expect_chunks: vec!["missing".into()],
                expect_pages: vec![],
                expect_sections: vec![],
                note: None,
                ..Default::default()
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
            ..Default::default()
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
    fn unscoped_queries_search_library_but_keep_expected_book_relevance() {
        let store = store_with_chunks();
        let questions = parse_questions(
            r#"{"query":"Brüche addieren","book":"math6","unscoped":true,"expect_pages":["57"]}"#,
        )
        .unwrap();
        let mut seen_book_ids = Vec::new();
        let report = evaluate_with(&store, &questions, 10, |query, filters| {
            seen_book_ids.push(filters.book_id);
            store.search(query, filters, 10)
        })
        .unwrap();
        assert_eq!(seen_book_ids, vec![None]);
        assert_eq!(report.found, 1);
        assert_eq!(report.results[0].rank, Some(1));
        assert_eq!(report.negative_total, 0);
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
            ..Default::default()
        }];

        let mut vectors = std::collections::HashMap::new();
        vectors.insert("zzz".to_string(), vec![0.0, 1.0]);

        let report = evaluate_with_vectors(&store, &questions, 10, "m", &vectors).unwrap();
        assert_eq!(report.found, 1);
    }

    #[test]
    fn negative_cases_do_not_inflate_positive_recall() {
        let store = store_with_chunks();
        let questions = parse_questions(concat!(
            "{\"query\":\"Nenner\",\"book\":\"math6\",\"expect_pages\":[\"57-58\"]}\n",
            "{\"query\":\"Photosynthese\",\"book\":\"math6\",\"expect_none\":true}\n",
            "{\"query\":\"Addiere\",\"book\":\"math6\",\"expect_none\":true}"
        ))
        .unwrap();
        let report = evaluate(&store, &questions, 10).unwrap();
        assert_eq!(report.total, 3);
        assert_eq!(report.positive_total, 1);
        assert_eq!(report.recall_at_5, 1.0);
        assert_eq!(report.negative_total, 2);
        assert_eq!(report.negative_correct, 1);
        assert_eq!(report.negative_accuracy, Some(0.5));
        assert!(report.results[1].passed);
        assert!(!report.results[2].passed);
        assert!(report.results[2].returned_hits > 0);
    }

    #[test]
    fn unknown_book_is_not_successful_abstention() {
        let store = store_with_chunks();
        let questions =
            parse_questions(r#"{"query":"unknown","book":"missing","expect_none":true}"#).unwrap();
        let report = evaluate(&store, &questions, 10).unwrap();
        assert_eq!(report.positive_total, 0);
        assert_eq!(report.negative_accuracy, Some(0.0));
        assert!(!report.results[0].passed);
        assert!(report.results[0].error.is_some());
    }

    #[test]
    fn explicit_numbering_is_backend_agnostic_and_does_not_silently_fallback() {
        let store = store_with_chunks();
        let mut hit = store
            .search("Nenner", &SearchFilters::default(), 1)
            .unwrap()
            .remove(0);
        hit.printed_pages = Some("55".into());
        let mut question = parse_questions(
            r#"{"query":"Nenner","book":"math6","expect_pages":["57"],"page_numbering":"scan"}"#,
        )
        .unwrap()
        .remove(0);
        assert!(is_relevant(&question, &hit));
        question.page_numbering = EvalNumbering::Printed;
        assert!(!is_relevant(&question, &hit));
        question.expect_pages = vec!["55".into()];
        assert!(is_relevant(&question, &hit));
        hit.printed_pages = None;
        question.expect_pages = vec!["57".into()];
        assert!(!is_relevant(&question, &hit));
        question.page_numbering = EvalNumbering::Auto;
        assert!(is_relevant(&question, &hit));
        hit.book_slug = "other-book".into();
        assert!(!is_relevant(&question, &hit));
    }

    #[test]
    fn ambiguous_or_invalid_gold_sets_are_rejected() {
        for line in [
            r#"{"query":" ","expect_none":true}"#,
            r#"{"query":"x","expect_none":true,"expect_chunks":["c1"]}"#,
            r#"{"query":"x","book":"math6","expect_pages":["0"]}"#,
            r#"{"query":"x","book":"math6","expect_pages":["58-57"]}"#,
            r#"{"query":"x","book":"math6","expect_pages":["57-58-59"]}"#,
            r#"{"query":"x","expect_sections":[""]}"#,
            r#"{"query":"x","book":"","expect_none":true}"#,
        ] {
            assert!(parse_questions(line).is_err(), "{line}");
        }
        assert!(evaluate(&store_with_chunks(), &[], 10).is_err());
    }

    #[test]
    fn no_negative_cases_is_not_a_measured_perfect_score() {
        let report = evaluate(
            &store_with_chunks(),
            &parse_questions(r#"{"query":"Nenner","expect_chunks":["c1"]}"#).unwrap(),
            10,
        )
        .unwrap();
        assert_eq!(report.negative_accuracy, None);
    }
}
