//! Query-aware title/section priors shared by keyword, hybrid and rerank paths.
//!
//! Textbook pages often repeat a unit/story/grammar title in contents pages,
//! vocabulary lists, cross-references and word puzzles. BM25 and cross-encoder
//! rerankers then score those short mentions above the actual section opener.
//! The prior below is deliberately small and only fires when the query is
//! close to a section title (or appears in the opening heading region of the
//! chunk), so normal content questions are unaffected.

use crate::db::SearchHit;

/// Multiplicative boost applied to negative BM25 scores in keyword search.
pub const KEYWORD_TITLE_FACTOR: f64 = 3.0;
/// Additive boost on the ~0.01-0.03 reciprocal-rank-fusion score.
pub const HYBRID_TITLE_WEIGHT: f64 = 0.0025;
/// Additive boost on a 0..1 reranker score.
pub const RERANK_TITLE_WEIGHT: f64 = 0.06;

fn fold_char(ch: char) -> char {
    match ch.to_lowercase().next().unwrap_or(ch) {
        'ä' => 'a',
        'á' | 'à' | 'â' | 'ã' | 'å' => 'a',
        'ö' => 'o',
        'ó' | 'ò' | 'ô' | 'õ' => 'o',
        'ü' => 'u',
        'ú' | 'ù' | 'û' => 'u',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ç' => 'c',
        'ñ' => 'n',
        'ß' => 's',
        other => other,
    }
}

/// Lowercase, fold common accents, collapse punctuation/whitespace to single
/// spaces. Used only for comparing query/section/text prefixes; the FTS index
/// remains the source of truth for retrieval.
pub fn normalize_match_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    let mut previous_folded: Option<char> = None;
    let mut previous_raw: Option<char> = None;
    for ch in text.chars() {
        let folded = fold_char(ch);
        if folded.is_alphanumeric() {
            if !out.is_empty() {
                let digit_boundary = previous_folded.is_some_and(|prev| {
                    (prev.is_ascii_digit() && folded.is_alphabetic())
                        || (prev.is_alphabetic() && folded.is_ascii_digit())
                });
                let camel_boundary =
                    previous_raw.is_some_and(char::is_lowercase) && ch.is_uppercase();
                if pending_space || digit_boundary || camel_boundary {
                    out.push(' ');
                }
            }
            out.push(folded);
            pending_space = false;
            previous_folded = Some(folded);
            previous_raw = Some(ch);
        } else if !out.is_empty() {
            pending_space = true;
        }
    }
    out
}

fn normalized_term(term: &str) -> String {
    normalize_match_text(term)
}

fn score_title_candidate(
    query_norm: &str,
    phrase: bool,
    terms: &[String],
    text: &str,
    title: &str,
) -> f64 {
    if title.is_empty() {
        return 0.0;
    }
    let opens = text.starts_with(title);
    if title == query_norm {
        return if opens { 1.0 } else { 0.45 };
    }
    if phrase && title.contains(query_norm) {
        return if opens { 0.65 } else { 0.35 };
    }
    if !terms.is_empty() {
        let tokens: std::collections::HashSet<&str> = title.split_whitespace().collect();
        let matched = terms
            .iter()
            .filter(|term| tokens.contains(term.as_str()))
            .count();
        let overlap = matched as f64 / terms.len() as f64;
        if overlap >= 0.6 {
            // Strong section matches help content questions that paraphrase
            // the heading; continuation chunks sharing the section get half
            // the boost so the section opener stays preferred. One shared
            // generic word must not move results.
            let base = overlap * 0.35;
            return if opens { base } else { base * 0.5 };
        }
    }
    0.0
}

/// How strongly the query matches the chunk's section/chapter title, where
/// the canonical first chunk opens with that title text. Returns 0..=1.
pub fn title_boost(query: &str, hit: &SearchHit) -> f64 {
    let query_norm = normalize_match_text(query);
    if query_norm.is_empty() {
        return 0.0;
    }
    let section = hit
        .section
        .as_deref()
        .map(normalize_match_text)
        .filter(|title| !title.is_empty());
    let chapter = hit
        .chapter
        .as_deref()
        .map(normalize_match_text)
        .filter(|title| !title.is_empty());
    let combined = match (&chapter, &section) {
        (Some(chapter), Some(section)) if chapter != section => {
            Some(format!("{chapter} {section}"))
        }
        _ => None,
    };
    let text = normalize_match_text(&hit.text);
    let phrase = query_norm.chars().count() >= 4;
    let terms: Vec<String> = crate::db::query_terms(query)
        .iter()
        .map(|term| normalized_term(term))
        .collect();
    let mut best = 0.0_f64;
    for candidate in [section.as_deref(), chapter.as_deref(), combined.as_deref()]
        .into_iter()
        .flatten()
    {
        best = best.max(score_title_candidate(
            &query_norm,
            phrase,
            &terms,
            &text,
            candidate,
        ));
    }
    if phrase {
        if text.starts_with(&query_norm) {
            best = best.max(0.65);
        } else {
            // Headings drawn from a title that sits a few lines into the
            // chunk (e.g. OCR "EXTRA" labels or a page header above the title).
            let head_end = text
                .char_indices()
                .nth(180)
                .map(|(index, _)| index)
                .unwrap_or(text.len());
            if text[..head_end].contains(&query_norm) {
                best = best.max(0.45);
            }
        }
    }
    best
}

/// Reorder keyword hits by title-boosted BM25 relevance. SearchHit scores from
/// FTS are positive relevance magnitudes (higher is better).
pub fn apply_keyword_title_prior(query: &str, hits: &mut [SearchHit]) {
    if hits.len() < 2 {
        return;
    }
    for hit in hits.iter_mut() {
        let boost = title_boost(query, hit);
        if boost > 0.0 && hit.score >= 0.0 {
            hit.score *= 1.0 + KEYWORD_TITLE_FACTOR * boost;
        }
    }
    hits.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.chunk_id.cmp(&right.chunk_id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: &str, section: &str, text: &str) -> SearchHit {
        SearchHit {
            chunk_id: id.into(),
            book_id: 1,
            book_slug: "book".into(),
            book_title: "Book".into(),
            chapter: None,
            section: Some(section.into()),
            pages: "1".into(),
            kind: "explanation".into(),
            printed_pages: None,
            exercise_label: None,
            text: text.into(),
            snippet: text.into(),
            score: 0.0,
            dense_score: None,
            source_file: "source.pdf".into(),
            source_location: crate::SourceFormat::Pdf.location("1", None),
        }
    }

    #[test]
    fn normalizer_splits_camel_and_digit_glue() {
        assert_eq!(
            normalize_match_text("GF 19Adverbs of manner"),
            "gf 19 adverbs of manner"
        );
        assert_eq!(
            normalize_match_text("DasFutur mit will"),
            "das futur mit will"
        );
        assert_eq!(
            normalize_match_text("Wordbank 1HolidaysUnit 1"),
            "wordbank 1 holidays unit 1"
        );
        assert_eq!(
            normalize_match_text("Überblick: Straße"),
            "uberblick strase"
        );
    }

    #[test]
    fn title_boost_prefers_section_openers_and_scales_overlap() {
        let opener = hit(
            "o",
            "The tulip garden",
            "The tulip garden\nIn the evening...",
        );
        assert_eq!(title_boost("The tulip garden", &opener), 1.0);
        let continuation = hit("c", "The tulip garden", "garden that night...");
        assert!((title_boost("The tulip garden", &continuation) - 0.45).abs() < 1e-9);
        let reference = hit(
            "r",
            "Text: The tulip garden",
            "Text: The tulip garden\nvocabulary",
        );
        assert!((title_boost("The tulip garden", &reference) - 0.65).abs() < 1e-9);
        let prefix = hit(
            "p",
            "Chapter One",
            "EXTRA Because of Winn-Dixie by Kate DiCamillo\nChapter One",
        );
        assert!(
            (title_boost("Because of Winn-Dixie by Kate DiCamillo", &prefix) - 0.45).abs() < 1e-9
        );
        let section_opener = hit(
            "s",
            "Braucht eine Demokratie Anführer? Arbeitsblatt",
            "Braucht eine Demokratie Anführer? Arbeitsblatt\nAufgabe",
        );
        let section_continuation = hit(
            "sc",
            "Braucht eine Demokratie Anführer? Arbeitsblatt",
            "Fortsetzung des Arbeitsblatts",
        );
        let query = "Braucht eine Demokratie einen Anführer? Arbeitsblatt";
        let open_score = title_boost(query, &section_opener);
        let continuation_score = title_boost(query, &section_continuation);
        assert!(open_score > 0.3);
        assert!(continuation_score > 0.0);
        assert!(open_score > continuation_score);
        let weak = hit("w", "Much und many", "Much und many\nRegeln");
        assert_eq!(
            title_boost("REMEMBER: Much und many in Fragen verneinten Sätzen", &weak),
            0.0
        );
    }

    #[test]
    fn keyword_title_prior_lifts_the_section_opener() {
        let mut reference = hit(
            "reference",
            "Master Wu and the magic book",
            "Text\nMaster Wu and the magic book\np. 69, exercise 3",
        );
        reference.score = 27.1;
        let mut opener = hit(
            "opener",
            "Master Wu and the magic book",
            "Master Wu and the magic book\nScan the text.",
        );
        opener.score = 17.2;
        let mut hits = vec![reference, opener];
        apply_keyword_title_prior("Master Wu and the magic book", &mut hits);
        let ids: Vec<&str> = hits.iter().map(|hit| hit.chunk_id.as_str()).collect();
        assert_eq!(ids, ["opener", "reference"]);
        assert!(hits[0].score > hits[1].score);
        assert!(hits[1].score > 27.1);
    }
}
