//! Reordering search hits with a cross-encoder reranker.
//!
//! The reranker scores a query against each candidate passage and the scores
//! decide the final order. Keeping the reorder here, away from the llama.cpp
//! transport, makes it testable without a model.

use crate::db::SearchHit;

/// How many candidates the reranker sees before results are cut to the limit.
pub const CANDIDATES: usize = 30;

/// One long chunk must not push a batch past the model's context window.
const MAX_DOCUMENT_CHARS: usize = 2000;

/// Build the passage a reranker scores: section context and book title first,
/// then the text, capped so one long chunk cannot exceed the model's context window.
pub fn document(hit: &SearchHit) -> String {
    let mut text = String::new();
    match (hit.chapter.as_deref(), hit.section.as_deref()) {
        (Some(ch), Some(sec)) if !ch.trim().is_empty() && !sec.trim().is_empty() && ch != sec => {
            text.push_str(ch.trim());
            text.push_str(" — ");
            text.push_str(sec.trim());
            text.push('\n');
        }
        (_, Some(sec)) if !sec.trim().is_empty() => {
            text.push_str(sec.trim());
            text.push('\n');
        }
        (Some(ch), _) if !ch.trim().is_empty() => {
            text.push_str(ch.trim());
            text.push('\n');
        }
        _ => {}
    }
    if !hit.book_title.trim().is_empty() {
        text.push_str(hit.book_title.trim());
        text.push('\n');
    }
    text.push_str(&hit.text);
    if text.chars().count() > MAX_DOCUMENT_CHARS {
        text = text.chars().take(MAX_DOCUMENT_CHARS).collect();
    }
    text
}

/// Stable reorder of `hits` by `scores[index]`, highest first. Each hit keeps
/// the score that decided its place, so a printed score always explains the
/// order it appears in.
///
/// A hit without a finite score keeps its relative order after every scored
/// hit, so a partial rerank degrades to "best known first" instead of dropping
/// or shuffling results. Ties keep their incoming order.
pub fn reorder(hits: &mut Vec<SearchHit>, scores: &[f32]) {
    let order = rank_order(hits.len(), scores);
    let mut old: Vec<Option<SearchHit>> = std::mem::take(hits).into_iter().map(Some).collect();
    hits.extend(order.into_iter().filter_map(|index| {
        let mut hit = old[index].take()?;
        if let Some(score) = scores.get(index)
            && score.is_finite()
        {
            hit.score = *score as f64;
        }
        Some(hit)
    }));
}

fn rank_order(len: usize, scores: &[f32]) -> Vec<usize> {
    let score = |index: usize| match scores.get(index) {
        Some(value) if value.is_finite() => *value,
        _ => f32::NEG_INFINITY,
    };

    let mut order: Vec<usize> = (0..len).collect();
    order.sort_by(|a, b| score(*b).total_cmp(&score(*a)).then(a.cmp(b)));
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: &str) -> SearchHit {
        SearchHit {
            chunk_id: id.to_string(),
            book_id: 1,
            book_slug: "book".into(),
            book_title: "Book".into(),
            chapter: None,
            section: None,
            pages: "1".into(),
            kind: "explanation".into(),
            printed_pages: None,
            exercise_label: None,
            text: format!("text of {id}"),
            snippet: format!("snippet of {id}"),
            score: 0.0,
            dense_score: None,
            source_file: "source.pdf".into(),
            source_location: crate::SourceFormat::Pdf.location("1", None),
        }
    }

    fn ids(hits: &[SearchHit]) -> Vec<&str> {
        hits.iter().map(|hit| hit.chunk_id.as_str()).collect()
    }

    #[test]
    fn higher_scores_come_first() {
        let mut hits = vec![hit("a"), hit("b"), hit("c")];
        reorder(&mut hits, &[-8.0, 2.0, -1.5]);
        assert_eq!(ids(&hits), ["b", "c", "a"]);
        assert!((hits[0].score - 2.0).abs() < 1e-6);
        assert!((hits[2].score + 8.0).abs() < 1e-6);
    }

    #[test]
    fn documents_carry_section_context_and_are_capped() {
        let mut source = hit("a");
        source.chapter = Some("Brüche".into());
        source.section = Some("Kapitel 4".into());
        source.book_title = "Mathematik 6".into();
        source.text = "x".repeat(5000);
        let document = document(&source);
        assert!(document.starts_with("Brüche — Kapitel 4\nMathematik 6\n"));
        assert_eq!(document.chars().count(), MAX_DOCUMENT_CHARS);
    }

    #[test]
    fn missing_scores_sink_but_keep_order() {
        let mut hits = vec![hit("a"), hit("b"), hit("c"), hit("d")];
        reorder(&mut hits, &[f32::NAN, 1.0]);
        assert_eq!(ids(&hits), ["b", "a", "c", "d"]);
    }

    #[test]
    fn equal_scores_keep_the_incoming_order() {
        let mut hits = vec![hit("a"), hit("b"), hit("c")];
        reorder(&mut hits, &[1.0, 1.0, 1.0]);
        assert_eq!(ids(&hits), ["a", "b", "c"]);
    }
}
