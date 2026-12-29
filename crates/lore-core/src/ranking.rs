//! Query-aware title/section priors shared by keyword, hybrid and rerank paths.
//!
//! Textbook pages often repeat a unit/story/grammar title in contents pages,
//! vocabulary lists, cross-references and word puzzles. BM25 and cross-encoder
//! rerankers then score those short mentions above the actual section opener.
//! The priors below are deliberately small and only fire when the query is
//! close to a section title (or appears in the opening heading region of the
//! chunk), so normal content questions are unaffected. Contents and appendix
//! pages are only demoted when a query is not asking for reference material,
//! and vocabulary tables are only demoted when a main-text title candidate
//! exists.

use crate::db::SearchHit;
use crate::query_fields::QueryIntent;

/// Multiplicative boost applied to BM25 relevance in keyword search.
pub const KEYWORD_TITLE_FACTOR: f64 = 3.0;
/// Additive boost on the ~0.01-0.03 reciprocal-rank-fusion score.
pub const HYBRID_TITLE_WEIGHT: f64 = 0.0025;
/// Additive boost on a 0..1 reranker score.
pub const RERANK_TITLE_WEIGHT: f64 = 0.08;

const REFERENCE_PENALTY: f64 = 0.85;
const CONTENTS_PENALTY: f64 = 1.0;
/// Soft demotion for answer-key/solution hits when the query is not asking for
/// a solution. Applied as a direct multiplier on keyword BM25/hybrid RRF scores
/// and as an additive rerank prior in `rerank::reorder_with_query_intent`.
pub const SOLUTION_KEYWORD_MULTIPLIER: f64 = 0.85;
pub const SOLUTION_HYBRID_MULTIPLIER: f64 = 0.85;
pub const SOLUTION_RERANK_PENALTY: f64 = 0.05;
/// Positive tie-break for solution hits when the query explicitly asks for a
/// solution/answer key.
pub const SOLUTION_RERANK_TIE_BREAK: f64 = 0.05;
const MAIN_TITLE_THRESHOLD: f64 = 0.12;
/// Small preference for the earlier occurrence among chunks sharing the same
/// section title (a main-text section versus a later solutions/appendix copy).
const FIRST_OCCURRENCE_STEP: f64 = 0.002;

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
        other => other,
    }
}

/// Lowercase, fold common accents (expanding `'ß'` / `'ẞ'` to `"ss"`), collapse
/// punctuation/whitespace to single spaces, and split OCR-glued tokens at
/// digit/letter and camelCase boundaries. Used only for comparing
/// query/section/text prefixes; the FTS index remains the source of truth for
/// retrieval.
pub fn normalize_match_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    let mut previous_folded: Option<char> = None;
    let mut previous_raw: Option<char> = None;
    for ch in text.chars() {
        if matches!(ch, 'ß' | 'ẞ') {
            if !out.is_empty() {
                let digit_boundary = previous_folded.is_some_and(|prev| prev.is_ascii_digit());
                let camel_boundary = ch == 'ẞ' && previous_raw.is_some_and(char::is_lowercase);
                if pending_space || digit_boundary || camel_boundary {
                    out.push(' ');
                }
            }
            out.push_str("ss");
            pending_space = false;
            previous_folded = Some('s');
            previous_raw = Some(if ch == 'ẞ' { 'S' } else { 's' });
            continue;
        }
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

fn contains_phrase(haystack: &str, phrase: &str) -> bool {
    let hay: Vec<&str> = haystack.split_whitespace().collect();
    let needle: Vec<&str> = phrase.split_whitespace().collect();
    if needle.is_empty() || needle.len() > hay.len() {
        return false;
    }
    hay.windows(needle.len()).any(|window| window == needle)
}

fn start_page(pages: &str) -> Option<u32> {
    let digits: String = pages
        .chars()
        .skip_while(|ch| !ch.is_ascii_digit())
        .take_while(|ch| ch.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn has_reference_intent(query_norm: &str) -> bool {
    const CUES: &[&str] = &[
        "vocabulary",
        "vocab",
        "wordbank",
        "word bank",
        "glossary",
        "worterverzeichnis",
        "woerterverzeichnis",
        "vokabelverzeichnis",
        "vokabeln",
        "vokabel",
        "bedeutung",
        "bedeutungen",
        "bedeutet",
        "ubersetzung",
        "uebersetzung",
        "translation",
        "words",
        "word",
        "phrases",
        "phrase",
        "collocations",
        "collocation",
        "linking words",
        "contents",
        "table of contents",
        "inhalt",
        "inhaltsverzeichnis",
        "overview",
        "ubersicht",
        "uebersicht",
        "index",
        "register",
        "appendix",
        "anhang",
        "grammar",
        "grammatik",
        "solutions",
        "losung",
        "losungen",
        "loesung",
        "loesungen",
        "answer",
        "answers",
        "answer key",
        "list",
        "liste",
        "dictionary",
        "worterbuch",
        "woerterbuch",
        "credits",
        "picture credits",
        "photo credits",
        "image credits",
        "imprint",
        "impressum",
        "bildnachweis",
        "copyright",
        "book cover",
        "front cover",
        "back cover",
        "front matter",
        "frontmatter",
        "vorspann",
        "vorwort",
        "preface",
        "title page",
        "titelblatt",
        "leihschein",
        "leihformular",
        "loan form",
        "ausleih",
    ];
    CUES.iter().any(|cue| contains_phrase(query_norm, cue))
}

/// Whether the query explicitly asks for reference/navigation/boilerplate
/// material rather than lesson content.
pub fn is_reference_query(query: &str) -> bool {
    has_reference_intent(&normalize_match_text(query))
}

fn heading_of(hit: &SearchHit) -> String {
    let section = hit.section.as_deref().unwrap_or("");
    let chapter = hit.chapter.as_deref().unwrap_or("");
    normalize_match_text(&format!("{section} {chapter}"))
}

fn title_key(title: Option<&str>) -> Option<String> {
    title
        .map(normalize_match_text)
        .filter(|key| !key.is_empty())
}

fn looks_like_contents(hit: &SearchHit) -> bool {
    if hit.role == crate::structure::SectionRole::Contents {
        return true;
    }
    let heading = heading_of(hit);
    if matches!(
        hit.chapter
            .as_deref()
            .map(crate::structure::classify_chapter_role),
        Some(crate::structure::SectionRole::Contents)
    ) {
        return true;
    }
    const HEADING_CUES: &[&str] = &[
        "contents",
        "table of contents",
        "inhalt",
        "inhaltsverzeichnis",
        "lektionsteil",
        "kompetenzen medien inhalte",
    ];
    if HEADING_CUES
        .iter()
        .any(|cue| contains_phrase(&heading, cue))
    {
        return true;
    }
    let Some(page) = start_page(&hit.pages) else {
        return false;
    };
    if page > 15 {
        return false;
    }
    let section = normalize_match_text(hit.section.as_deref().unwrap_or(""));
    const SECTION_CUES: &[&str] = &[
        "methoden",
        "reading course",
        "mybook",
        "your task",
        "du findest auch diese symbole",
        "hor sehverstehen",
    ];
    if SECTION_CUES
        .iter()
        .any(|cue| contains_phrase(&section, cue))
    {
        return true;
    }
    let text = normalize_match_text(&hit.text);
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let page_refs = tokens
        .windows(2)
        .filter(|pair| {
            matches!(pair[0], "s" | "p")
                && pair[1].chars().all(|ch| ch.is_ascii_digit())
                && !pair[1].is_empty()
        })
        .count();
    if page_refs >= 2 {
        return true;
    }
    if hit.kind == "table" {
        let chapter_count = tokens.iter().filter(|token| **token == "chapter").count();
        let unit_count = tokens.iter().filter(|token| **token == "unit").count();
        if chapter_count >= 2 || unit_count >= 2 {
            return true;
        }
    }
    false
}

/// Back-matter credit pages (cover, photo credits, imprint) duplicate words
/// from the whole book and can rank highly for ordinary content queries.
fn looks_like_back_matter(hit: &SearchHit) -> bool {
    if hit.role == crate::structure::SectionRole::FrontMatter {
        return true;
    }
    let section = normalize_match_text(hit.section.as_deref().unwrap_or(""));
    matches!(
        section.as_str(),
        "cover"
            | "photos"
            | "illustrations"
            | "illustrations graphics"
            | "picture credits"
            | "photo credits"
            | "image credits"
            | "credits"
            | "acknowledgements"
            | "acknowledgments"
            | "imprint"
            | "impressum"
            | "bildnachweis"
            | "quellenverzeichnis"
            | "copyright"
    )
}

fn looks_like_vocabulary(hit: &SearchHit) -> bool {
    if hit.role == crate::structure::SectionRole::Vocabulary || hit.kind == "vocabulary" {
        return true;
    }
    if matches!(
        hit.chapter
            .as_deref()
            .map(crate::structure::classify_chapter_role),
        Some(crate::structure::SectionRole::Vocabulary)
    ) {
        return true;
    }
    // Back-matter glossary pages are often titled "Text: <title>" while the
    // main-text section is simply "<title>".
    let raw_section = hit.section.as_deref().unwrap_or("").trim_start();
    if raw_section
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("text:"))
    {
        return true;
    }
    let heading = heading_of(hit);
    const CUES: &[&str] = &[
        "vocabulary",
        "wordbank",
        "word bank",
        "glossary",
        "worterverzeichnis",
        "vokabeln",
    ];
    if CUES.iter().any(|cue| contains_phrase(&heading, cue)) {
        return true;
    }
    hit.kind == "table" && hit.text.matches('[').count() >= 3 && hit.text.matches('|').count() >= 4
}

fn compact_query(query_norm: &str) -> Option<String> {
    if !query_norm.contains(' ') {
        return None;
    }
    let compact: String = query_norm.chars().filter(|ch| *ch != ' ').collect();
    (compact.chars().count() >= 8).then_some(compact)
}

/// Find `compact_query` in `title` starting at a word boundary, returning how
/// many title words precede the match. Handles OCR-glued headings such as
/// "A longjourney" without loosening normal word matching.
fn compact_title_prefix_words(title: &str, compact_query: &str) -> Option<usize> {
    let mut compact = String::with_capacity(title.len());
    let mut starts = Vec::new();
    for word in title.split_whitespace() {
        starts.push(compact.len());
        compact.push_str(word);
    }
    let position = compact.find(compact_query)?;
    if !starts.contains(&position) {
        return None;
    }
    Some(starts.iter().filter(|&&start| start < position).count())
}

fn compact_text_contains(haystack: &str, compact_query: &str) -> bool {
    let mut compact = String::with_capacity(haystack.len());
    let mut starts = std::collections::HashSet::new();
    for word in haystack.split_whitespace() {
        starts.insert(compact.len());
        compact.push_str(word);
    }
    compact
        .find(compact_query)
        .is_some_and(|position| starts.contains(&position))
}

/// Question framing/light words that should not dilute a title match. They
/// still participate in BM25 and phrase matching; only title-candidate overlap
/// ignores them, so "Welche Rolle spielte Bismarck?" can recognise a
/// "Bismarck im Rückblick" chapter without requiring the generic words.
const TITLE_IGNORE_TERMS: &[&str] = &[
    "rolle",
    "spielte",
    "spielten",
    "spielt",
    "spielen",
    "bedeutet",
    "bedeuten",
    "entstand",
    "entstanden",
    "entsteht",
    "kam",
    "kamen",
    "kommt",
    "kommen",
    "passierte",
    "passiert",
    "geschah",
    "geschehen",
    "funktioniert",
    "funktionierte",
    "entwickelte",
    "entwickeln",
    "entwickelt",
    "hatten",
    "hatte",
    "haben",
    "aufgaben",
    "bedeutung",
    "unterschied",
    "unterschiede",
    "ursachen",
    "ziele",
    "gründe",
    "gruende",
    "entwicklung",
    "information",
    "informationen",
    "fragen",
    "probleme",
    "merkmale",
    "definition",
    "erklärung",
    "erklaerung",
    "überblick",
    "ueberblick",
    "zusammenfassung",
    "beispiel",
    "beispiele",
];

/// Light inflection normaliser used only for title matching. It is deliberately
/// small and never changes the FTS index or stored text.
fn title_token_stem(word: &str) -> String {
    let mut stem = word;
    if stem == "gebaut" {
        return "bau".to_string();
    }
    if stem.chars().count() > 7
        && let Some(rest) = stem.strip_prefix("ge")
        && rest.chars().count() >= 5
    {
        stem = rest;
    }
    const SUFFIXES: &[&str] = &[
        "ungen", "ung", "ation", "iert", "ieren", "ierte", "ierten", "eten", "ete", "et", "ten",
        "te", "en", "er", "es", "em", "e", "n", "s",
    ];
    for suffix in SUFFIXES {
        if let Some(rest) = stem.strip_suffix(suffix)
            && rest.chars().count() >= 4
        {
            return rest.to_string();
        }
    }
    stem.to_string()
}

fn title_tokens_match(left: &str, right: &str) -> bool {
    left == right || title_token_stem(left) == title_token_stem(right)
}

fn title_term_matches(term: &str, title_words: &[&str]) -> bool {
    if title_words
        .iter()
        .any(|word| title_tokens_match(word, term))
    {
        return true;
    }
    // German compounds: "Mauerbau" matches a title containing both "Bau" and
    // "Mauer" even though no single title token equals the compound.
    let chars: Vec<char> = term.chars().collect();
    if chars.len() >= 7 {
        for split in 4..=chars.len().saturating_sub(3) {
            let head: String = chars[..split].iter().collect();
            let tail: String = chars[split..].iter().collect();
            if title_words
                .iter()
                .any(|word| title_tokens_match(word, &head))
                && title_words
                    .iter()
                    .any(|word| title_tokens_match(word, &tail))
            {
                return true;
            }
        }
    }
    false
}

fn title_overlap_terms(terms: &[String], allow_single: bool) -> Vec<String> {
    let filtered: Vec<String> = terms
        .iter()
        .filter(|term| {
            let lower = term.to_lowercase();
            !TITLE_IGNORE_TERMS.contains(&lower.as_str())
        })
        .cloned()
        .collect();
    // Keyword-only search benefits from recognising "Bismarck" inside
    // "Welche Rolle spielte Bismarck?". Hybrid/rerank candidates already carry
    // semantic signal, and boosting every title containing one broad entity
    // ("DDR", "Koreakrieg") crowds out the best passage, so require at least
    // two meaningful title terms there.
    if filtered.is_empty() || (!allow_single && filtered.len() < 2) {
        terms.to_vec()
    } else {
        filtered
    }
}

fn score_title_candidate(
    query_norm: &str,
    phrase: bool,
    terms: &[String],
    allow_single_title_term: bool,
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
    if phrase {
        if title.starts_with(query_norm) {
            // A title that extends the query (e.g. a chapter or section
            // suffix) still opens that section; non-opener chunks only get
            // the same modest continuation boost as a contained title.
            return if opens { 0.85 } else { 0.35 };
        }
        if let Some(position) = title.find(query_norm) {
            let prefix_words = title[..position].split_whitespace().count();
            let base = if opens { 0.6 } else { 0.3 };
            return (base - 0.04 * prefix_words as f64).max(0.15);
        }
        if let Some(compact) = compact_query(query_norm)
            && let Some(prefix_words) = compact_title_prefix_words(title, &compact)
        {
            let base = if opens { 0.6 } else { 0.3 };
            return (base - 0.04 * prefix_words as f64).max(0.15);
        }
    }
    if !terms.is_empty() {
        // Question framing/light words are ignored when they would dilute the
        // match, while content words use light inflection and compound
        // matching (e.g. "Mauerbau" against "Der Bau der Mauer").
        let overlap_terms = title_overlap_terms(terms, allow_single_title_term);
        let title_words: Vec<&str> = title.split_whitespace().collect();
        let matched = overlap_terms
            .iter()
            .filter(|term| title_term_matches(term, &title_words))
            .count();
        let overlap = matched as f64 / overlap_terms.len() as f64;
        if overlap >= 0.6 {
            // Strong section matches help content questions that paraphrase
            // the heading; continuation chunks sharing the section get half
            // the boost so the section opener stays preferred. One shared
            // generic word must not move results.
            // A full multi-word title match is much stronger evidence than a
            // single broad entity term ("DDR", "NATO") appearing in many
            // section headings. Reserve the opener bonus for >=2 query terms.
            let base = overlap * 0.35
                + if overlap >= 0.99 && overlap_terms.len() >= 2 {
                    0.25
                } else {
                    0.0
                };
            return if opens { base } else { base * 0.5 };
        }
    }
    0.0
}

fn structural_title_boost(
    query_norm: &str,
    phrase: bool,
    terms: &[String],
    allow_single_title_term: bool,
    text: &str,
    hit: &SearchHit,
) -> f64 {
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
    let mut best = 0.0_f64;
    for candidate in [section.as_deref(), chapter.as_deref(), combined.as_deref()]
        .into_iter()
        .flatten()
    {
        best = best.max(score_title_candidate(
            query_norm,
            phrase,
            terms,
            allow_single_title_term,
            text,
            candidate,
        ));
    }
    best
}

/// Title/section match without the opening-text fallback. Used to distinguish
/// real section-title candidates from pages that merely mention a title.
pub fn section_title_boost(query: &str, hit: &SearchHit) -> f64 {
    section_title_boost_with(query, hit, true)
}

fn section_title_boost_with(query: &str, hit: &SearchHit, allow_single_title_term: bool) -> f64 {
    let query_norm = normalize_match_text(query);
    if query_norm.is_empty() {
        return 0.0;
    }
    let text = normalize_match_text(&hit.text);
    let phrase = query_norm.chars().count() >= 4;
    let terms: Vec<String> = crate::db::query_terms(query)
        .iter()
        .map(|term| normalized_term(term))
        .collect();
    structural_title_boost(
        &query_norm,
        phrase,
        &terms,
        allow_single_title_term,
        &text,
        hit,
    )
}

/// How strongly the query matches the chunk's section/chapter title, where
/// the canonical first chunk opens with that title text. Returns 0..=1.
pub fn title_boost(query: &str, hit: &SearchHit) -> f64 {
    title_boost_with(query, hit, true)
}

fn title_boost_with(query: &str, hit: &SearchHit, allow_single_title_term: bool) -> f64 {
    let query_norm = normalize_match_text(query);
    if query_norm.is_empty() {
        return 0.0;
    }
    let text = normalize_match_text(&hit.text);
    let phrase = query_norm.chars().count() >= 4;
    let terms: Vec<String> = crate::db::query_terms(query)
        .iter()
        .map(|term| normalized_term(term))
        .collect();
    let mut best = structural_title_boost(
        &query_norm,
        phrase,
        &terms,
        allow_single_title_term,
        &text,
        hit,
    );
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
            let head_matches = text[..head_end].contains(&query_norm)
                || compact_query(&query_norm)
                    .is_some_and(|compact| compact_text_contains(&text[..head_end], &compact));
            if head_matches {
                // A chunk whose heading region repeats the query in addition
                // to a section-title match is a stronger opener than one that
                // only mentions the phrase in passing.
                best = best.max(0.45 + 0.6 * best);
            }
        }
    }
    best
}

/// Whether a hit is an answer-key/solution chunk rather than ordinary lesson
/// content. Chunk `kind` is authoritative; `role`/chapter classification catches
/// solutions embedded in combined worksheet+key PDFs.
pub fn is_solution_hit(hit: &SearchHit) -> bool {
    hit.kind.eq_ignore_ascii_case("solution")
        || hit.role == crate::structure::SectionRole::Solutions
        || matches!(
            hit.chapter
                .as_deref()
                .map(crate::structure::classify_chapter_role),
            Some(crate::structure::SectionRole::Solutions)
        )
}

/// Apply the soft solution-key multiplier after title/structural priors.
pub fn apply_solution_penalty(hits: &mut [SearchHit], intent: QueryIntent, multiplier: f64) {
    if intent == QueryIntent::Solution {
        return;
    }
    for hit in hits {
        if is_solution_hit(hit) && hit.score >= 0.0 {
            hit.score *= multiplier;
        }
    }
}

/// Per-hit priors for a candidate list. Besides title matching this demotes
/// contents/appendix chunks only when the query is not asking for reference
/// material, and demotes vocabulary tables only when a main-text title
/// candidate exists.
pub fn rank_priors(query: &str, hits: &[SearchHit]) -> Vec<f64> {
    rank_priors_with(query, hits, true)
}

/// Like [`rank_priors`], with control over whether a single ignored-framing
/// title term may boost a candidate. Keyword-only search uses `true`; hybrid
/// fusion and reranking use `false` to keep broad entity matches from
/// crowding out the best semantic passage.
pub fn rank_priors_with(
    query: &str,
    hits: &[SearchHit],
    allow_single_title_term: bool,
) -> Vec<f64> {
    let intent = crate::query_fields::query_intent(query, None);
    rank_priors_for_intent(query, hits, allow_single_title_term, intent)
}

/// Like [`rank_priors_with`], with an explicit query intent so callers with a
/// `kind:solution`/`role:solutions` filter can waive any search-side solution
/// demotion and apply the solution tie-break.
pub fn rank_priors_for_intent(
    query: &str,
    hits: &[SearchHit],
    allow_single_title_term: bool,
    intent: QueryIntent,
) -> Vec<f64> {
    if hits.is_empty() {
        return Vec::new();
    }
    let query_norm = normalize_match_text(query);
    if query_norm.is_empty() {
        return vec![0.0; hits.len()];
    }
    let reference = has_reference_intent(&query_norm) || intent == QueryIntent::Solution;
    let titles: Vec<f64> = hits
        .iter()
        .map(|hit| title_boost_with(query, hit, allow_single_title_term))
        .collect();
    let structural: Vec<f64> = hits
        .iter()
        .map(|hit| section_title_boost_with(query, hit, allow_single_title_term))
        .collect();
    let mut contents = Vec::with_capacity(hits.len());
    let mut vocabulary = Vec::with_capacity(hits.len());
    let mut ref_section = Vec::with_capacity(hits.len());
    for hit in hits {
        let is_contents = !reference && (looks_like_contents(hit) || looks_like_back_matter(hit));
        let is_vocabulary = !reference && !is_contents && looks_like_vocabulary(hit);
        let is_ref_section = !reference
            && !is_contents
            && !is_vocabulary
            && (matches!(
                hit.role,
                crate::structure::SectionRole::Solutions | crate::structure::SectionRole::Appendix
            ) || matches!(
                hit.chapter
                    .as_deref()
                    .map(crate::structure::classify_chapter_role),
                Some(
                    crate::structure::SectionRole::Solutions
                        | crate::structure::SectionRole::Appendix
                )
            ));
        contents.push(is_contents);
        vocabulary.push(is_vocabulary);
        ref_section.push(is_ref_section);
    }
    // Vocabulary appendices split one section across several table chunks;
    // some continuation tables have no phonetic brackets, so propagate the
    // role to every chunk sharing the same section heading within the same book.
    if !reference {
        let vocabulary_sections: std::collections::HashSet<(i64, String)> = hits
            .iter()
            .enumerate()
            .filter(|(index, _)| vocabulary[*index])
            .filter_map(|(_, hit)| title_key(hit.section.as_deref()).map(|key| (hit.book_id, key)))
            .collect();
        if !vocabulary_sections.is_empty() {
            for (index, hit) in hits.iter().enumerate() {
                if !vocabulary[index]
                    && !contents[index]
                    && title_key(hit.section.as_deref())
                        .is_some_and(|key| vocabulary_sections.contains(&(hit.book_id, key)))
                {
                    vocabulary[index] = true;
                }
            }
        }
    }
    let has_main_title = hits.iter().enumerate().any(|(index, _hit)| {
        structural[index] >= MAIN_TITLE_THRESHOLD
            && !contents[index]
            && !vocabulary[index]
            && !ref_section[index]
    });
    // Among chunks sharing the exact same section heading within the same book,
    // prefer the earlier occurrence (main-text section over a later solutions
    // copy). Sections without duplicates are untouched.
    let pages: Vec<Option<u32>> = hits.iter().map(|hit| start_page(&hit.pages)).collect();
    let mut first_page_by_section: std::collections::HashMap<(i64, String), u32> =
        std::collections::HashMap::new();
    for (index, hit) in hits.iter().enumerate() {
        if contents[index] || vocabulary[index] || structural[index] < MAIN_TITLE_THRESHOLD {
            continue;
        }
        if let (Some(key), Some(page)) = (title_key(hit.section.as_deref()), pages[index]) {
            first_page_by_section
                .entry((hit.book_id, key))
                .and_modify(|first| *first = (*first).min(page))
                .or_insert(page);
        }
    }
    hits.iter()
        .enumerate()
        .map(|(index, hit)| {
            let mut prior = titles[index];
            if contents[index] {
                prior -= CONTENTS_PENALTY;
            } else if vocabulary[index] || ref_section[index] {
                // Solution hits get their own soft penalty later; do not stack
                // the reference-section penalty on top of it.
                if has_main_title && !is_solution_hit(hit) {
                    prior -= REFERENCE_PENALTY;
                }
            } else if structural[index] >= MAIN_TITLE_THRESHOLD
                && let (Some(key), Some(page)) = (title_key(hit.section.as_deref()), pages[index])
                && let Some(first) = first_page_by_section.get(&(hit.book_id, key))
            {
                prior -= FIRST_OCCURRENCE_STEP * f64::from(page.saturating_sub(*first));
            }
            prior
        })
        .collect()
}

/// Reorder keyword hits by title-boosted BM25 relevance. SearchHit scores from
/// FTS are positive relevance magnitudes (higher is better).
pub fn apply_keyword_title_prior(query: &str, hits: &mut [SearchHit]) {
    let intent = crate::query_fields::query_intent(query, None);
    apply_keyword_title_prior_for_intent(query, hits, intent);
}

/// Keyword title prior with an explicit query intent for solution separation.
pub fn apply_keyword_title_prior_for_intent(
    query: &str,
    hits: &mut [SearchHit],
    intent: QueryIntent,
) {
    if hits.len() < 2 {
        if hits.len() == 1 {
            apply_solution_penalty(hits, intent, SOLUTION_KEYWORD_MULTIPLIER);
        }
        return;
    }
    let priors = rank_priors_for_intent(query, hits, true, intent);
    for (hit, prior) in hits.iter_mut().zip(priors) {
        if hit.score >= 0.0 {
            let factor = (1.0 + KEYWORD_TITLE_FACTOR * prior).max(0.05);
            hit.score *= factor;
        }
    }
    apply_solution_penalty(hits, intent, SOLUTION_KEYWORD_MULTIPLIER);
    hits.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.chunk_id.cmp(&right.chunk_id))
    });
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SpreadGroup {
    pub book_slug: String,
    pub section: Option<String>,
    pub start_page: u32,
    pub end_page: u32,
    pub page_range: String,
    /// Printed page range when known (e.g. `"56-57"`), otherwise omitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub printed_page_range: Option<String>,
    /// Highest-ranked hit in the group; its chunk id leads an evidence bundle.
    pub best_chunk_id: String,
    pub best_score: f64,
    /// Contributing chunk ids in page order.
    pub chunk_ids: Vec<String>,
}

fn page_span(pages: &str) -> Option<(u32, u32)> {
    let trimmed = pages.trim();
    if let Some((a, b)) = trimmed.split_once(['-', '–', '—']) {
        let start = start_page(a)?;
        let end = start_page(b).unwrap_or(start);
        Some((start.min(end), start.max(end)))
    } else {
        let p = start_page(trimmed)?;
        Some((p, p))
    }
}

fn merge_optional_page_span(current: &mut Option<(u32, u32)>, next: Option<(u32, u32)>) {
    if let Some((start, end)) = next {
        *current = Some(match *current {
            Some((a, b)) => (a.min(start), b.max(end)),
            None => (start, end),
        });
    }
}

fn format_page_span(span: Option<(u32, u32)>) -> Option<String> {
    span.map(|(start, end)| {
        if start == end {
            start.to_string()
        } else {
            format!("{start}-{end}")
        }
    })
}

/// Group adjacent hits from the same book and section into spread-aware page
/// ranges (e.g. pages 44 and 45 become `"44-45"`), preserving rank order by
/// highest member score without dropping any contributing chunk id. Groups
/// are sorted by their best score; each group names its highest-ranked hit as
/// `best_chunk_id` and carries printed page numbers when the source provides
/// them. Inputs with an unparseable page value are skipped.
pub fn group_spread_hits(hits: &[SearchHit]) -> Vec<SpreadGroup> {
    type SpreadKey = (String, Option<String>);
    type SpreadItem<'a> = (u32, u32, Option<(u32, u32)>, &'a SearchHit);
    let mut buckets: std::collections::BTreeMap<SpreadKey, Vec<SpreadItem<'_>>> =
        std::collections::BTreeMap::new();
    for hit in hits {
        let Some((s, e)) = page_span(&hit.pages) else {
            continue;
        };
        let printed = hit.printed_pages.as_deref().and_then(page_span);
        let key = (hit.book_slug.clone(), title_key(hit.section.as_deref()));
        buckets.entry(key).or_default().push((s, e, printed, hit));
    }

    struct Building {
        group: SpreadGroup,
        printed: Option<(u32, u32)>,
    }

    let mut groups: Vec<SpreadGroup> = Vec::new();
    for ((book_slug, _), mut items) in buckets {
        // Sort ascending by page span before merging so out-of-order bridging
        // pages (e.g. 44, 46, 45) always coalesce into 44-46.
        items.sort_by_key(|(s, e, _, _)| (*s, *e));
        let mut current: Option<Building> = None;
        for (s, e, printed, hit) in items {
            if let Some(building) = current.as_mut()
                && s <= building.group.end_page.saturating_add(1)
            {
                let group = &mut building.group;
                group.start_page = group.start_page.min(s);
                group.end_page = group.end_page.max(e);
                group.page_range = if group.start_page == group.end_page {
                    group.start_page.to_string()
                } else {
                    format!("{}-{}", group.start_page, group.end_page)
                };
                merge_optional_page_span(&mut building.printed, printed);
                group.printed_page_range = format_page_span(building.printed);
                if hit.score > group.best_score
                    || (hit.score == group.best_score && hit.chunk_id < group.best_chunk_id)
                {
                    group.best_score = hit.score;
                    group.best_chunk_id = hit.chunk_id.clone();
                }
                group.chunk_ids.push(hit.chunk_id.clone());
            } else {
                if let Some(finished) = current.take() {
                    groups.push(finished.group);
                }
                current = Some(Building {
                    group: SpreadGroup {
                        book_slug: book_slug.clone(),
                        section: hit.section.clone(),
                        start_page: s,
                        end_page: e,
                        page_range: if s == e {
                            s.to_string()
                        } else {
                            format!("{s}-{e}")
                        },
                        printed_page_range: format_page_span(printed),
                        best_chunk_id: hit.chunk_id.clone(),
                        best_score: hit.score,
                        chunk_ids: vec![hit.chunk_id.clone()],
                    },
                    printed,
                });
            }
        }
        if let Some(finished) = current {
            groups.push(finished.group);
        }
    }
    groups.sort_by(|a, b| {
        b.best_score
            .total_cmp(&a.best_score)
            .then_with(|| a.book_slug.cmp(&b.book_slug))
            .then_with(|| a.start_page.cmp(&b.start_page))
            .then_with(|| a.best_chunk_id.cmp(&b.best_chunk_id))
    });
    groups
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
            role: Default::default(),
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
            "uberblick strasse"
        );
        assert_eq!(
            normalize_match_text("Straße"),
            normalize_match_text("Strasse")
        );
        assert_eq!(
            normalize_match_text("STRAẞE"),
            normalize_match_text("Strasse")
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
        // The heading region repeats the query on top of the section-title
        // match, which is stronger than either signal alone.
        assert!((title_boost("The tulip garden", &reference) - 0.786).abs() < 1e-9);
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
        let prefix_title = hit(
            "pref",
            "Fight for your rights! - 1 Two pictures",
            "SPEAKING\nFight for your rights!\n1 Two pictures",
        );
        let middle_title = hit(
            "mid",
            "Focus 4 F Fight for your rights!",
            "Focus 4 F Fight for your rights!\nTasks",
        );
        let prefix_score = title_boost("Fight for your rights!", &prefix_title);
        let middle_score = title_boost("Fight for your rights!", &middle_title);
        assert!(prefix_score >= 0.6, "{prefix_score}");
        assert!(middle_score >= 0.6, "{middle_score}");

        // OCR-glued headings ("A longjourney") still match the spaced query.
        let glued = hit(
            "glued",
            "A class trip to Cornwall - 1 A longjourney",
            "A class trip to Cornwall\n1 A longjourney\na) Close your eyes...",
        );
        assert!(title_boost("A long journey", &glued) > 0.6);
        // Unrelated titles still get no phrase boost.
        let unrelated = hit(
            "unrelated",
            "A lone journey",
            "A lone journey\na) Close your eyes...",
        );
        assert!(title_boost("An unrelated title", &unrelated) == 0.0);
    }

    #[test]
    fn keyword_title_prior_lifts_the_section_opener() {
        let mut reference = hit(
            "reference",
            "Master Wu and the magic book",
            "Text\nMaster Wu and the magic book\np. 69, exercise 3",
        );
        reference.score = 20.0;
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
        assert!(
            hits[0].score > hits[1].score,
            "{:?}",
            hits.iter()
                .map(|h| (&h.chunk_id, h.score))
                .collect::<Vec<_>>()
        );
        assert!(
            hits[1].score > 20.0,
            "{:?}",
            hits.iter()
                .map(|h| (&h.chunk_id, h.score))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn keyword_solution_penalty_waives_for_solution_intent_and_solution_role() {
        let mut exercise = hit("exercise", "Formation", "Bildung des past progressive");
        exercise.kind = "exercise".into();
        exercise.score = 10.0;
        let mut solution = hit("solution", "Lösung", "Lösung der Aufgabe");
        solution.kind = "solution".into();
        solution.role = crate::structure::SectionRole::Solutions;
        solution.score = 11.0;
        let mut hits = vec![solution.clone(), exercise.clone()];
        apply_keyword_title_prior_for_intent(
            "Bildung past progressive",
            &mut hits,
            QueryIntent::General,
        );
        let ids: Vec<&str> = hits.iter().map(|hit| hit.chunk_id.as_str()).collect();
        assert_eq!(ids, ["exercise", "solution"]);
        assert!(hits[0].score > hits[1].score);

        let mut hits = vec![solution, exercise];
        apply_keyword_title_prior_for_intent(
            "Lösung Bildung past progressive",
            &mut hits,
            QueryIntent::Solution,
        );
        assert_eq!(hits[0].chunk_id, "solution");
        assert!(hits[0].score > 0.0);
    }

    #[test]
    fn solution_role_does_not_stack_reference_and_solution_penalties() {
        let mut main = hit(
            "main",
            "Bildung des past progressive",
            "Bildung des past progressive\nRegeln und Beispiele",
        );
        main.pages = "1".into();
        main.kind = "explanation".into();
        let mut solution = hit(
            "solution",
            "Lösungen",
            "Bildung des past progressive\nLösung der Aufgabe",
        );
        solution.pages = "2".into();
        solution.kind = "solution".into();
        solution.role = crate::structure::SectionRole::Solutions;
        let priors = rank_priors_for_intent(
            "Bildung des past progressive",
            &[main, solution],
            true,
            QueryIntent::General,
        );
        assert!(
            priors[1] > -0.5,
            "solution prior must not include the stacked -0.85 reference penalty: {priors:?}"
        );
    }

    #[test]
    fn rank_priors_demote_contents_and_vocabulary_only_when_main_exists() {
        let mut contents = hit(
            "contents",
            "Lektionsteil/Thema",
            "60 Focus 4 Fight for your rights!",
        );
        contents.pages = "8".into();
        contents.kind = "table".into();
        contents.chapter = Some("6 Green Line".into());
        let mut appendix = hit(
            "appendix",
            "Focus 4 F Fight for your rights!",
            "Focus 4 F Fight for your rights!\n| amendment [əˈmendmənt] | a [x] | b [y] | c [z] |",
        );
        appendix.pages = "187".into();
        appendix.kind = "table".into();
        appendix.chapter = Some("6 Green Line".into());
        let mut main = hit(
            "main",
            "Fight for your rights! - 1 Two pictures",
            "SPEAKING\nFight for your rights!\n1 Two pictures",
        );
        main.pages = "64".into();
        main.chapter = Some("6 Green Line".into());
        let priors = rank_priors("Fight for your rights!", &[contents, appendix, main]);
        assert!(priors[0] < 0.0);
        assert!(priors[1] < 0.0);
        assert!(priors[1] < priors[2]);
        assert!(priors[2] > 0.5);

        // Without a main-text title candidate the appendix keeps its score.
        let mut only_appendix = hit(
            "appendix",
            "Highland Games",
            "Talking about literature\n| 1 | fence [fens] | a [x] | b [y] | c [z] |",
        );
        only_appendix.kind = "table".into();
        only_appendix.chapter = Some("6 Green Line".into());
        let priors = rank_priors(
            "Talking about literature",
            std::slice::from_ref(&only_appendix),
        );
        assert!(priors[0] >= 0.0);
    }

    #[test]
    fn rank_priors_prefers_earlier_identical_title_occurrence() {
        let mut first = hit(
            "first",
            "3 EXTRA GAME Who is who? (Relative pronouns: who/that)",
            "3 EXTRA GAME Who is who? (Relative pronouns: who/that)\nTask",
        );
        first.pages = "63".into();
        let mut later = hit(
            "later",
            "Part A Practice - 3GAME Who is who? (Relative pronouns: who/that)",
            "Part A Practice 3GAME Who is who? (Relative pronouns: who/that)\nTask",
        );
        later.pages = "176".into();
        let priors = rank_priors("Who is who Relative pronouns who that", &[later, first]);
        assert!(priors[1] > priors[0], "{priors:?}");
    }

    #[test]
    fn rank_priors_prefers_earlier_duplicate_section_and_propagates_roles() {
        let mut main_practice = hit(
            "main-practice",
            "Practice - 1 Plans and preparations",
            "EXERCISE\nPractice\n1 Plans and preparations\na) Which verb forms?",
        );
        main_practice.pages = "149".into();
        main_practice.kind = "exercise".into();
        let mut solutions = hit(
            "solutions",
            "Practice - 1 Plans and preparations",
            "Practice\n1 Plans and preparations\n1 'm going to take (intention)",
        );
        solutions.pages = "256".into();
        solutions.kind = "exercise".into();
        let priors = rank_priors(
            "EXERCISE 1 Plans and preparations",
            &[solutions, main_practice],
        );
        assert!(priors[1] > priors[0], "{priors:?}");

        // A vocabulary continuation table without phonetic brackets inherits
        // the role from the section's vocabulary opener.
        let mut vocabulary = hit(
            "vocab",
            "Focus 4 F Fight for your rights!",
            "Focus 4 F Fight for your rights!\n| amendment [əˈmendmənt] | a [x] | b [y] | c [z] |",
        );
        vocabulary.pages = "187".into();
        vocabulary.kind = "table".into();
        let mut vocab_continuation = hit(
            "vocab-cont",
            "Focus 4 F Fight for your rights!",
            "| Civil rights movements |\n| --- | --- |\n| a | b |\n| c | d |\n| e | f |",
        );
        vocab_continuation.pages = "189".into();
        vocab_continuation.kind = "table".into();
        let mut main = hit(
            "main",
            "Fight for your rights! - 1 Two pictures",
            "SPEAKING\nFight for your rights!\n1 Two pictures",
        );
        main.pages = "64".into();
        let priors = rank_priors(
            "Fight for your rights!",
            &[vocabulary, vocab_continuation, main],
        );
        assert!(priors[0] < 0.0, "{priors:?}");
        assert!(priors[1] < 0.0, "{priors:?}");
        assert!(priors[2] > 0.0, "{priors:?}");

        // Back-matter credit pages are treated like contents for ordinary
        // content queries.
        let mut credits = hit("credits", "Cover", "Cover\nCorbis, Düsseldorf");
        credits.pages = "352".into();
        let mut documents = hit(
            "documents",
            "Historical Documents - Excerpts from the Magna Carta",
            "Historical Documents\nExcerpts from the Magna Carta (1215)",
        );
        documents.pages = "345".into();
        let priors = rank_priors("Historical Documents", &[credits, documents]);
        assert!(priors[0] < 0.0, "{priors:?}");
        assert!(priors[1] > 0.5, "{priors:?}");
    }

    #[test]
    fn reference_intent_accepts_folded_and_ascii_german_umlauts() {
        for query in [
            "Wörterverzeichnis",
            "Woerterverzeichnis",
            "Vokabelverzeichnis",
            "Übersicht",
            "Uebersicht",
            "Wörterbuch",
            "Woerterbuch",
        ] {
            assert!(
                has_reference_intent(&normalize_match_text(query)),
                "{query}"
            );
        }
        assert!(!has_reference_intent(&normalize_match_text(
            "Warum wurde die Mauer gebaut?"
        )));
    }

    #[test]
    fn group_spread_hits_merges_adjacent_same_section_pages() {
        let mut h1 = hit("c1", "Die Mauer", "Mauerbau 1961");
        h1.pages = "44".into();
        h1.score = 0.85;
        let mut h2 = hit("c2", "Die Mauer", "Folgen der Teilung");
        h2.pages = "45".into();
        h2.score = 0.72;
        let mut h3 = hit("c3", "Die Mauer", "Späteres Kapitel");
        h3.pages = "80".into();
        h3.score = 0.60;

        let groups = group_spread_hits(&[h1, h2, h3]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].page_range, "44-45");
        assert_eq!(groups[0].chunk_ids, vec!["c1", "c2"]);
        assert!((groups[0].best_score - 0.85).abs() < 1e-6);
        assert_eq!(groups[1].page_range, "80");

        // Out-of-order bridging page (44, 46, 45) still coalesces into 44-46.
        let mut b1 = hit("b1", "Die Mauer", "Teil 1");
        b1.pages = "44".into();
        b1.score = 0.90;
        let mut b2 = hit("b2", "Die Mauer", "Teil 3");
        b2.pages = "46".into();
        b2.score = 0.80;
        let mut b3 = hit("b3", "Die Mauer", "Teil 2");
        b3.pages = "45".into();
        b3.score = 0.70;
        let bridged = group_spread_hits(&[b1, b2, b3]);
        assert_eq!(bridged.len(), 1);
        assert_eq!(bridged[0].page_range, "44-46");
        assert_eq!(bridged[0].chunk_ids, vec!["b1", "b3", "b2"]);
    }

    #[test]
    fn rank_priors_scope_sections_to_each_book() {
        // Book 1 has a vocabulary section named "Introduction" on page 10.
        // Book 2 has a main-text section named "Introduction" on page 20 and a
        // duplicate on page 5; Book 1's vocab role must not leak into Book 2.
        let mut b1_vocab = hit(
            "b1-v",
            "Introduction",
            "Introduction\n| word [wɜːd] | a [x] | b [y] | c [z] |",
        );
        b1_vocab.book_id = 1;
        b1_vocab.book_slug = "book-1".into();
        b1_vocab.pages = "10".into();
        b1_vocab.kind = "table".into();

        let mut b2_main = hit("b2-m", "Introduction", "Introduction\nMain chapter text.");
        b2_main.book_id = 2;
        b2_main.book_slug = "book-2".into();
        b2_main.pages = "20".into();

        let priors = rank_priors("Introduction", &[b1_vocab, b2_main]);
        assert!(
            priors[0] < 0.2,
            "book 1 vocab should be demoted (1.0 - 0.85 = 0.15): {priors:?}"
        );
        assert!(
            priors[1] > 0.9,
            "book 2 main section must not inherit book 1 vocab role: {priors:?}"
        );
    }

    #[test]
    fn title_priors_handle_question_framing_inflection_and_compounds() {
        let wall = hit(
            "wall",
            "Der Bau der Mauer 1961",
            "Der Bau der Mauer 1961\n\nAm 13. August 1961 begann die DDR mit der Errichtung der Mauer.",
        );
        assert!(title_boost("Warum wurde die Mauer gebaut?", &wall) >= 0.55);
        assert!(title_boost("Wie kam es zum Bau der Berliner Mauer?", &wall) >= 0.2);
        assert!(
            title_boost("Aufgaben zum Mauerbau", &wall) >= 0.3,
            "Mauerbau compound should match a title containing Bau and Mauer"
        );

        let nato = hit(
            "nato",
            "Blockbildung - Gründung der  NATO",
            "Blockbildung\n\nGründung der NATO\n\nDie Ereignisse in der Tschechoslowakei...",
        );
        assert!(title_boost("Warum wurde die NATO gegründet?", &nato) >= 0.55);

        let bismarck = hit(
            "bismarck",
            "Bismarck im Rückblick",
            "Bismarck im Rückblick\n\nKaum ein anderer deutscher Politiker ist so umstritten.",
        );
        assert!(title_boost("Welche Rolle spielte Bismarck?", &bismarck) >= 0.3);

        // Asking for consequences must not be satisfied by a section title
        // that only names the topic; the passage itself has to mention
        // "Folgen" (or the query must ask for the entity directly).
        let korea = hit(
            "korea",
            "Der Koreakrieg",
            "Der Koreakrieg\n\nNach der Kapitulation Japans 1945 wurde Korea geteilt.",
        );
        assert_eq!(
            title_boost("Welche Folgen hatte der Koreakrieg?", &korea),
            0.0
        );
        assert!(title_boost("Koreakrieg", &korea) >= 0.3);

        // A single broad entity term after stripping the question framing is
        // only used by keyword-only search, not by hybrid/rerank candidates.
        assert!(title_boost_with("Wie entstand die DDR?", &wall, false) < 0.1);
        let ddr = hit(
            "ddr",
            "Krisen in der DDR",
            "Krisen in der DDR\n\nIn der DDR führte die Planwirtschaft...",
        );
        assert_eq!(title_boost_with("Wie entstand die DDR?", &ddr, false), 0.0);
        assert!(title_boost_with("Wie entstand die DDR?", &ddr, true) >= 0.3);
    }

    #[test]
    fn reference_intent_covers_front_matter_and_credits() {
        assert!(is_reference_query("Inhaltsverzeichnis"));
        assert!(is_reference_query("Wo ist das Impressum?"));
        assert!(is_reference_query("front matter"));
        assert!(!is_reference_query(
            "Wie kam es zum Bau der Berliner Mauer?"
        ));
        assert!(!is_reference_query("Aufgaben zum Mauerbau"));
    }
}
