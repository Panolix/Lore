//! Reordering search hits with a cross-encoder reranker.
//!
//! The reranker scores a query against each candidate passage and the scores
//! decide the final order. Keeping the reorder here, away from the llama.cpp
//! transport, makes it testable without a model.

use crate::db::SearchHit;

/// How many candidates the reranker sees before results are cut to the limit.
pub const CANDIDATES: usize = 30;

/// Conservative reranker abstention floor. On the local Qwen3 reranker,
/// out-of-domain questions score near 0 while relevant teaching passages score
/// well above 0.7; 0.05 rejects clear non-answers without touching positives.
/// Applied only after the reranker has actually scored every candidate.
pub const MIN_RERANK_SCORE: f32 = 0.05;

/// One long chunk must not push a batch past the model's context window.
/// 4000 chars keeps worksheet task/answer text near the end of long chunks
/// visible to the reranker; at 2000 chars two real worksheet queries scored
/// ~0.0005 and were dropped by the abstention floor. On the 2026-12-29 German
/// and English suites 4000 improved rerank MRR (0.964→0.973 and 0.936→0.979
/// for keyword+rerank; 0.982→0.987 for German hybrid+rerank) while keeping all
/// tested negatives rejected.
const MAX_DOCUMENT_CHARS: usize = 4000;

/// Build the passage a reranker scores: section context and book title first,
/// then the text, capped so one long chunk cannot exceed the model's context window.
pub fn document(hit: &SearchHit) -> String {
    let mut text = String::new();
    // Tiny explanation/vocabulary fragments often repeat their section label
    // as their own first line (for example a sidebar timeline entry). Feeding
    // both the section metadata and that duplicated label into the reranker
    // inflates short fragments against full passages, so skip the redundant
    // context when the text already starts with the section heading.
    let duplicated_tiny_heading = hit.text.trim().chars().count() <= 90
        && matches!(hit.kind.as_str(), "explanation" | "vocabulary")
        && hit
            .section
            .as_deref()
            .is_some_and(|section| hit.text.trim().starts_with(section.trim()));
    let drop_section_context = is_tiny_truncated_fragment(&hit.text) || duplicated_tiny_heading;
    if !drop_section_context {
        match (hit.chapter.as_deref(), hit.section.as_deref()) {
            (Some(ch), Some(sec))
                if !ch.trim().is_empty() && !sec.trim().is_empty() && ch != sec =>
            {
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
    }
    if !hit.book_title.trim().is_empty() {
        text.push_str(hit.book_title.trim());
        text.push('\n');
    }
    let kind = hit.kind.trim();
    if !kind.is_empty() {
        match hit.exercise_label.as_deref().map(str::trim) {
            Some(label) if !label.is_empty() => {
                text.push('[');
                text.push_str(kind);
                text.push(' ');
                text.push_str(label);
                text.push_str("]\n");
            }
            _ => {
                text.push('[');
                text.push_str(kind);
                text.push_str("]\n");
            }
        }
    }
    text.push_str(&hit.text);
    if text.chars().count() > MAX_DOCUMENT_CHARS {
        let max = MAX_DOCUMENT_CHARS;
        let prefix: Vec<char> = text.chars().take(max).collect();
        let cut = prefix
            .iter()
            .rposition(|ch| ch.is_whitespace())
            .filter(|&index| index >= max * 3 / 4)
            .map(|index| {
                prefix[..index]
                    .iter()
                    .rposition(|ch| !ch.is_whitespace())
                    .map(|end| end + 1)
                    .unwrap_or(index)
            })
            .unwrap_or(max);
        text = prefix[..cut].iter().collect();
    }
    text
}

/// True for a very short numbered exercise item that stops mid-clause, such
/// as a truncated segmentation fragment. Chapter/section labels are scanned
/// page-wide and can be wrong for such a fragment; letting them dominate the
/// reranker passage produced a 0.997 false positive on a 46-char fragment.
fn is_tiny_truncated_fragment(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.chars().count() > 90 {
        return false;
    }
    let bytes = trimmed.as_bytes();
    let digit_count = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digit_count == 0 || digit_count > 3 {
        return false;
    }
    let rest = &trimmed[digit_count..];
    if !(rest.starts_with(". ") || rest.starts_with(") ")) {
        return false;
    }
    let last = trimmed.chars().last().unwrap_or_default();
    if matches!(
        last,
        '.' | '?' | '!' | ':' | ';' | '…' | ')' | ']' | '}' | '»' | '“'
    ) {
        return false;
    }
    if !last.is_alphanumeric() {
        return true;
    }
    let last_word: String = trimmed
        .chars()
        .rev()
        .take_while(|ch| ch.is_alphabetic())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>()
        .to_lowercase();
    const TRAILING_FUNCTION_WORDS: &[&str] = &[
        "a", "an", "and", "are", "as", "at", "be", "been", "but", "by", "for", "from", "has",
        "have", "in", "is", "it", "of", "on", "or", "that", "the", "their", "this", "to", "was",
        "were", "which", "with", "der", "die", "das", "den", "dem", "des", "ein", "eine", "einer",
        "eines", "einem", "einen", "und", "oder", "aber", "als", "wie", "mit", "von", "zu", "zum",
        "zur", "auf", "aus", "bei", "für", "im", "am", "an", "ist", "sind", "wird", "werden",
        "sich",
    ];
    TRAILING_FUNCTION_WORDS.contains(&last_word.as_str())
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

/// Drop reranked hits below `threshold`. Call after
/// [`reorder_with_query`] and before truncating to the requested limit.
pub fn retain_relevant(hits: &mut Vec<SearchHit>, threshold: f32) {
    let threshold = f64::from(threshold);
    hits.retain(|hit| hit.score.is_finite() && hit.score >= threshold);
}

/// Gently decay repeated hits from the same material so a large textbook can
/// not fill the whole top-k in library-wide searches. The first hit from a
/// book keeps its score, the second gets 0.92, the third 0.85 and later hits
/// 0.80. Single-book result sets are returned unchanged.
///
/// Applied after reranking (and before truncation) in search paths; scores are
/// updated to the diversified values so the printed score still explains the
/// displayed order.
pub fn diversify_by_book(hits: &mut Vec<SearchHit>) {
    let distinct_books: std::collections::HashSet<&str> =
        hits.iter().map(|hit| hit.book_slug.as_str()).collect();
    if distinct_books.len() <= 1 {
        return;
    }
    let mut remaining: Vec<Option<SearchHit>> = hits.drain(..).map(Some).collect();
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut ordered = Vec::with_capacity(remaining.len());
    while ordered.len() < remaining.len() {
        let mut best: Option<(usize, f64)> = None;
        for (index, slot) in remaining.iter().enumerate() {
            let Some(hit) = slot else { continue };
            let seen = counts.get(hit.book_slug.as_str()).copied().unwrap_or(0);
            let factor = match seen {
                0 => 1.0,
                1 => 0.92,
                2 => 0.85,
                _ => 0.80,
            };
            let score = hit.score * factor;
            if !score.is_finite() {
                continue;
            }
            if best.is_none_or(|(_, best_score)| score > best_score) {
                best = Some((index, score));
            }
        }
        let Some((index, score)) = best else {
            // Preserve any non-finite leftovers in original order.
            ordered.extend(remaining.into_iter().flatten());
            break;
        };
        let mut hit = remaining[index].take().expect("chosen slot exists");
        hit.score = score;
        *counts.entry(hit.book_slug.clone()).or_default() += 1;
        ordered.push(hit);
    }
    *hits = ordered;
}

/// Rerank with a small query-title prior. The cross-encoder remains the main
/// signal; the prior only breaks near-ties in favour of the chunk whose
/// section title (or opening heading) matches the query. Stored scores are
/// clamped to 1.0 so probability-like reranker scores stay in range.
pub fn reorder_with_query(query: &str, hits: &mut Vec<SearchHit>, scores: &[f32]) {
    let intent = crate::query_fields::query_intent(query, None);
    reorder_with_query_intent(query, hits, scores, intent);
}

/// Rerank with explicit query intent for answer-key/solution separation.
///
/// For non-solution queries solution blocks get a `-0.05` score prior; a
/// solution block that was above the relevance floor is clamped just above
/// that floor so it is not silently discarded if it is the only candidate left.
/// For solution-intent queries the reference penalty is waived and solution
/// blocks get a `+0.05` tie-break.
pub fn reorder_with_query_intent(
    query: &str,
    hits: &mut Vec<SearchHit>,
    scores: &[f32],
    intent: crate::query_fields::QueryIntent,
) {
    let priors = crate::ranking::rank_priors_for_intent(query, hits, false, intent);
    let floor = f64::from(MIN_RERANK_SCORE);
    let keys: Vec<f32> = hits
        .iter()
        .enumerate()
        .map(|(index, hit)| match scores.get(index) {
            Some(score) if score.is_finite() => {
                let base = f64::from(*score);
                let mut key = base
                    + crate::ranking::RERANK_TITLE_WEIGHT
                        * priors.get(index).copied().unwrap_or(0.0);
                if crate::ranking::is_solution_hit(hit) {
                    if intent == crate::query_fields::QueryIntent::Solution {
                        key += crate::ranking::SOLUTION_RERANK_TIE_BREAK;
                    } else {
                        key -= crate::ranking::SOLUTION_RERANK_PENALTY;
                        if base >= floor && key < floor {
                            // Keep above-floor solution candidates alive while
                            // preserving their relative order through the clamp.
                            key = floor + (base - floor) * 0.001;
                        }
                    }
                }
                key as f32
            }
            Some(score) => *score,
            None => f32::NAN,
        })
        .collect();
    reorder(hits, &keys);
    for hit in hits.iter_mut() {
        if hit.score.is_finite() && hit.score > 1.0 {
            hit.score = 1.0;
        }
    }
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
            role: Default::default(),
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
    fn query_title_prior_breaks_near_ties_for_section_openers() {
        let mut reference = hit("reference");
        reference.section = Some("Master Wu and the magic book".into());
        reference.text = "Text\nMaster Wu and the magic book\np. 69, exercise 3".into();
        let mut continuation = hit("continuation");
        continuation.section = Some("Master Wu and the magic book".into());
        continuation.text = "This time, when he landed...".into();
        let mut opener = hit("opener");
        opener.section = Some("Master Wu and the magic book".into());
        opener.text = "Master Wu and the magic book\nScan the text.".into();
        let mut hits = vec![reference, continuation, opener];
        reorder_with_query(
            "Master Wu and the magic book",
            &mut hits,
            &[0.9991, 0.9957, 0.9890],
        );
        assert_eq!(ids(&hits), ["opener", "reference", "continuation"]);
        assert!(hits.iter().all(|hit| hit.score <= 1.0));
        assert_eq!(hits[0].score, 1.0);
    }

    #[test]
    fn query_title_prior_does_not_override_clear_score_gaps() {
        let mut weak = hit("weak");
        weak.section = Some("The tulip garden".into());
        weak.text = "The tulip garden\nStory.".into();
        let mut strong = hit("strong");
        strong.section = Some("Another section".into());
        strong.text = "Answer text.".into();
        let mut hits = vec![strong, weak];
        reorder_with_query("The tulip garden", &mut hits, &[0.9, 0.2]);
        assert_eq!(ids(&hits), ["strong", "weak"]);
    }

    #[test]
    fn solution_hits_are_demoted_for_non_solution_queries_and_promoted_for_solution_queries() {
        let mut exercise = hit("exercise");
        exercise.kind = "exercise".into();
        let mut solution = hit("solution");
        solution.kind = "solution".into();
        solution.role = crate::structure::SectionRole::Solutions;

        let mut hits = vec![exercise.clone(), solution.clone()];
        reorder_with_query_intent(
            "Bildung past progressive",
            &mut hits,
            &[0.70, 0.72],
            crate::query_fields::QueryIntent::General,
        );
        assert_eq!(ids(&hits), ["exercise", "solution"]);
        assert!(hits[0].score > hits[1].score);

        let mut hits = vec![exercise, solution];
        reorder_with_query_intent(
            "Lösung Bildung past progressive",
            &mut hits,
            &[0.99, 0.96],
            crate::query_fields::QueryIntent::Solution,
        );
        assert_eq!(ids(&hits), ["solution", "exercise"]);
        assert!((hits[0].score - 1.0).abs() < 1e-6);
    }

    #[test]
    fn solution_penalty_does_not_drop_above_floor_sole_candidate() {
        let mut solution = hit("solution");
        solution.kind = "solution".into();
        solution.role = crate::structure::SectionRole::Solutions;
        let mut hits = vec![solution];
        reorder_with_query_intent(
            "Bildung past progressive",
            &mut hits,
            &[0.06],
            crate::query_fields::QueryIntent::General,
        );
        assert!(hits[0].score >= f64::from(MIN_RERANK_SCORE));
    }

    #[test]
    fn tiny_truncated_fragments_drop_misleading_section_context() {
        let mut source = hit("fragment");
        source.chapter = Some("The World's A Stage".into());
        source.section = Some("Problems - 1.3 The Language of Physics".into());
        source.book_title = "Messy Scanned Worksheets".into();
        source.kind = "exercise".into();
        source.exercise_label = Some("p6.34".into());
        source.text = "34. A commemorative coin that sells for $40 is".into();
        let document = document(&source);
        assert!(!document.contains("World's A Stage"), "{document}");
        assert!(!document.contains("Language of Physics"), "{document}");
        assert!(document.contains("Messy Scanned Worksheets"));
        assert!(document.contains("[exercise p6.34]\n34. A commemorative coin"));
    }

    #[test]
    fn tiny_heading_fragments_drop_duplicated_section_context() {
        let mut source = hit("timeline");
        source.chapter = Some("Die Mauer - Ein Symbol der Teilung".into());
        source.section = Some("13. August 1961".into());
        source.kind = "explanation".into();
        source.text = "13. August 1961\n\nDie DDR beginnt in Berlin mit dem Bau der Mauer.".into();
        let doc = document(&source);
        assert!(!doc.contains("Die Mauer - Ein Symbol der Teilung"), "{doc}");
        assert!(!doc.contains("Die Mauer – Ein Symbol der Teilung"), "{doc}");
        assert!(doc.contains("[explanation]\n13. August 1961"));

        // A longer passage keeps its section context even when the heading is
        // repeated in the first line, and non-tiny kinds are untouched.
        let mut longer = source.clone();
        longer.text = format!(
            "13. August 1961\n\n{}",
            "Die DDR beginnt in Berlin mit dem Bau der Mauer. ".repeat(4)
        );
        assert!(document(&longer).starts_with("Die Mauer - Ein Symbol der Teilung"));
        let mut vocabulary = source.clone();
        vocabulary.kind = "vocabulary".into();
        assert!(!document(&vocabulary).contains("Die Mauer - Ein Symbol der Teilung"));

        let mut exercise = source.clone();
        exercise.kind = "exercise".into();
        assert!(document(&exercise).starts_with("Die Mauer - Ein Symbol der Teilung"));
        let mut table = source.clone();
        table.kind = "table".into();
        assert!(document(&table).starts_with("Die Mauer - Ein Symbol der Teilung"));
    }

    #[test]
    fn complete_or_short_tasks_keep_section_context() {
        for text in [
            "4. Ken is working very slowly today. He isn't usually that slow",
            "3 Beschreibt, welche Probleme die Integration",
            "34. A commemorative coin that sells for $40 is worth about $12.",
            "5. Calculate the height. To determine the height of the bills, use the following equation",
        ] {
            let mut source = hit("task");
            source.chapter = Some("The World's A Stage".into());
            source.section = Some("Problems".into());
            source.text = text.into();
            let document = document(&source);
            assert!(
                document.starts_with("The World's A Stage — Problems\n"),
                "{text}: {document}"
            );
        }
    }

    #[test]
    fn documents_carry_section_context_and_are_capped() {
        let mut source = hit("a");
        source.chapter = Some("Brüche".into());
        source.section = Some("Kapitel 4".into());
        source.book_title = "Mathematik 6".into();
        source.text = "x".repeat(5000);
        let document = document(&source);
        assert!(document.starts_with("Brüche — Kapitel 4\nMathematik 6\n[explanation]\n"));
        assert_eq!(document.chars().count(), MAX_DOCUMENT_CHARS);
    }

    #[test]
    fn document_includes_kind_and_exercise_label() {
        let mut source = hit("a");
        source.kind = "exercise".into();
        source.exercise_label = Some("5.4".into());
        source.text = "Rewrite the sentences.".into();
        let document = document(&source);
        assert!(document.contains("[exercise 5.4]\nRewrite the sentences."));
    }

    #[test]
    fn long_worksheet_tail_remains_in_reranker_document() {
        let mut source = hit("worksheet");
        source.kind = "exercise".into();
        source.section = Some("From active to passive:".into());
        source.text = format!(
            "{}The photography club will clothe and primp their guests.",
            "task filler ".repeat(180)
        );
        assert!(source.text.chars().count() > 2000);
        assert!(source.text.chars().count() < 3500);
        let document = document(&source);
        assert!(document.contains("The photography club will clothe"));
        assert!(document.chars().count() <= MAX_DOCUMENT_CHARS);
    }

    #[test]
    fn document_truncates_on_word_boundary_when_available() {
        let mut source = hit("a");
        source.text = "word ".repeat(1000);
        let document = document(&source);
        assert!(document.chars().count() <= MAX_DOCUMENT_CHARS);
        assert!(!document.ends_with("wor"));
        assert!(document.ends_with("word"));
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

    #[test]
    fn rerank_floor_drops_only_below_threshold_hits() {
        let mut hits = vec![hit("a"), hit("b"), hit("c")];
        reorder(&mut hits, &[0.001, 0.75, 0.049]);
        retain_relevant(&mut hits, MIN_RERANK_SCORE);
        assert_eq!(ids(&hits), ["b"]);
    }

    #[test]
    fn book_diversity_surfaces_other_materials_without_touching_single_book() {
        let mut textbook = hit("textbook");
        textbook.book_slug = "textbook".into();
        textbook.score = 0.99;
        let mut textbook2 = hit("textbook2");
        textbook2.book_slug = "textbook".into();
        textbook2.score = 0.98;
        let mut textbook3 = hit("textbook3");
        textbook3.book_slug = "textbook".into();
        textbook3.score = 0.97;
        let mut worksheet = hit("worksheet");
        worksheet.book_slug = "worksheet".into();
        worksheet.score = 0.95;
        let mut hits = vec![textbook, textbook2, textbook3, worksheet];
        diversify_by_book(&mut hits);
        assert_eq!(
            ids(&hits),
            ["textbook", "worksheet", "textbook2", "textbook3"]
        );
        assert!((hits[1].score - 0.95).abs() < 1e-6);
        assert!((hits[2].score - 0.98 * 0.92).abs() < 1e-6);

        let mut single = vec![hit("a"), hit("b"), hit("c")];
        reorder(&mut single, &[0.99, 0.98, 0.97]);
        let before: Vec<f64> = single.iter().map(|hit| hit.score).collect();
        diversify_by_book(&mut single);
        assert_eq!(ids(&single), ["a", "b", "c"]);
        let after: Vec<f64> = single.iter().map(|hit| hit.score).collect();
        assert_eq!(before, after);
    }
}
