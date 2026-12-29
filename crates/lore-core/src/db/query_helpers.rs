use super::*;

/// Function words that add noise to a natural-language question. They are
/// only dropped when the query has at least one meaningful term left.
pub(super) const QUERY_STOPWORDS: &[&str] = &[
    // German function words, pronouns, modals and question meta-words
    "der",
    "die",
    "das",
    "den",
    "dem",
    "des",
    "ein",
    "eine",
    "einen",
    "einem",
    "einer",
    "eines",
    "und",
    "oder",
    "aber",
    "ist",
    "sind",
    "war",
    "waren",
    "wird",
    "werden",
    "wurde",
    "wurden",
    "wie",
    "was",
    "wer",
    "wo",
    "wann",
    "warum",
    "wieso",
    "welche",
    "welcher",
    "welches",
    "mit",
    "von",
    "vom",
    "zu",
    "zum",
    "zur",
    "im",
    "in",
    "am",
    "an",
    "auf",
    "für",
    "als",
    "auch",
    "es",
    "sich",
    "bei",
    "beim",
    "aus",
    "nach",
    "über",
    "durch",
    "dass",
    "ob",
    "man",
    "kann",
    "können",
    "muss",
    "müssen",
    "hat",
    "haben",
    "du",
    "dir",
    "dich",
    "dein",
    "deine",
    "ihr",
    "euch",
    "euer",
    "unser",
    "unsere",
    "wir",
    "ich",
    "mir",
    "mich",
    "zwischen",
    "unter",
    "vor",
    "ohne",
    "bis",
    "nicht",
    "kein",
    "keine",
    "noch",
    "nur",
    "schon",
    "sagt",
    "sagte",
    "gibt",
    "geben",
    "funktioniert",
    "unterschied",
    // English function words, pronouns, modals and question meta-words
    "the",
    "a",
    "an",
    "of",
    "to",
    "in",
    "on",
    "for",
    "and",
    "or",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "with",
    "what",
    "how",
    "why",
    "which",
    "who",
    "whom",
    "when",
    "where",
    "does",
    "do",
    "did",
    "from",
    "by",
    "at",
    "as",
    "that",
    "this",
    "these",
    "those",
    "it",
    "you",
    "your",
    "his",
    "her",
    "their",
    "our",
    "my",
    "can",
    "could",
    "would",
    "should",
    "will",
    "about",
    "into",
    "between",
    "than",
    "then",
    "say",
    "says",
    "said",
    "see",
    "make",
    "get",
    "use",
    "talk",
    "tell",
    "describe",
    "difference",
    "instead",
];

pub(super) const NUMBER_LABEL_WORDS: &[&str] = &[
    "unit",
    "chapter",
    "kapitel",
    "part",
    "teil",
    "page",
    "seite",
    "task",
    "exercise",
    "aufgabe",
    "übung",
    "section",
    "abschnitt",
    "lesson",
    "lektion",
    "grade",
    "klasse",
];

/// Natural-language questions are allowed to relax strict AND retrieval into
/// a pooled OR pass so a missing modifier ("Berliner") does not hide a strong
/// title/section match. Short keyword queries keep the stricter behavior.
pub(super) fn is_natural_language_query(query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.ends_with('?') {
        return true;
    }
    let first = trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|ch: char| !ch.is_alphabetic())
        .to_lowercase();
    matches!(
        first.as_str(),
        "wie"
            | "was"
            | "warum"
            | "wieso"
            | "weshalb"
            | "wer"
            | "wen"
            | "wem"
            | "wessen"
            | "welche"
            | "welcher"
            | "welches"
            | "welchen"
            | "welchem"
            | "wo"
            | "wann"
            | "woher"
            | "wohin"
            | "inwiefern"
            | "inwieweit"
            | "how"
            | "what"
            | "why"
            | "who"
            | "whom"
            | "which"
            | "where"
            | "when"
            | "did"
            | "does"
            | "do"
            | "can"
            | "could"
            | "is"
            | "are"
            | "were"
    )
}

/// Meaningful query words used by keyword search and UI match highlighting.
/// Splits on punctuation, drops single characters (except single digits right
/// after a label word like `Unit 2` or `Aufgabe 3`), removes common function
/// words when content words remain, and deduplicates case-insensitively.
pub fn query_terms(query: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut terms = Vec::new();
    let raw: Vec<&str> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    for (index, term) in raw.iter().enumerate() {
        let keep_single_digit = term.chars().count() == 1
            && term.chars().all(|c| c.is_ascii_digit())
            && index > 0
            && NUMBER_LABEL_WORDS.contains(&raw[index - 1].to_lowercase().as_str());
        if term.chars().count() < 2 && !keep_single_digit {
            continue;
        }
        let key = term.to_lowercase();
        if seen.insert(key) {
            terms.push((*term).to_string());
        }
    }
    let content: Vec<String> = terms
        .iter()
        .filter(|term| !QUERY_STOPWORDS.contains(&term.to_lowercase().as_str()))
        .cloned()
        .collect();
    if content.is_empty() { terms } else { content }
}

pub(super) fn fts_terms_query(terms: &[String], joiner: &str) -> String {
    terms
        .iter()
        .map(|term| format!("\"{}\"*", term.replace('"', "")))
        .collect::<Vec<_>>()
        .join(joiner)
}

pub(super) fn trigram_terms_query(terms: &[String], joiner: &str) -> String {
    terms
        .iter()
        .map(|term| format!("\"{}\"", term.replace('"', "")))
        .collect::<Vec<_>>()
        .join(joiner)
}

/// Widely used school-subject acronyms and their full forms. Expansion is
/// limited to ALL-CAPS query tokens so ordinary words like "who" or "un" do
/// not trigger it. German and English forms are included where both are
/// common in teaching materials.
const ACRONYM_ALIASES: &[(&str, &[&[&str]])] = &[
    (
        "ddr",
        &[
            &["deutsche", "demokratische", "republik"],
            &["german", "democratic", "republic"],
        ],
    ),
    ("brd", &[&["bundesrepublik", "deutschland"]]),
    ("gdr", &[&["german", "democratic", "republic"]]),
    ("frg", &[&["federal", "republic", "germany"]]),
    (
        "udssr",
        &[
            &["sowjetunion"],
            &["union", "sowjetischen", "sozialistischen", "republiken"],
        ],
    ),
    ("sowjetunion", &[&["udssr"]]),
    ("usa", &[&["vereinigte", "staaten"], &["united", "states"]]),
    ("uk", &[&["united", "kingdom"], &["großbritannien"]]),
    ("eu", &[&["europäische", "union"], &["european", "union"]]),
    ("un", &[&["vereinte", "nationen"], &["united", "nations"]]),
    ("uno", &[&["vereinte", "nationen"], &["united", "nations"]]),
    (
        "nato",
        &[
            &["north", "atlantic", "treaty", "organization"],
            &["nordatlantikpakt"],
        ],
    ),
    (
        "ksze",
        &[&["konferenz", "sicherheit", "zusammenarbeit", "europa"]],
    ),
    ("ewg", &[&["europäische", "wirtschaftsgemeinschaft"]]),
    ("eg", &[&["europäische", "gemeinschaft"]]),
    (
        "nsdap",
        &[&["nationalsozialistische", "deutsche", "arbeiterpartei"]],
    ),
    ("fdj", &[&["freie", "deutsche", "jugend"]]),
    ("rgw", &[&["rat", "gegenseitige", "wirtschaftshilfe"]]),
    ("gatt", &[&["general", "agreement", "tariffs", "trade"]]),
    ("wto", &[&["world", "trade", "organization"]]),
];

fn is_all_caps_acronym(term: &str) -> bool {
    let mut letters = 0usize;
    for ch in term.chars() {
        if ch.is_alphabetic() {
            letters += 1;
            if !ch.is_uppercase() {
                return false;
            }
        }
    }
    letters >= 2
}

fn phrase_and_group(words: &[&str]) -> String {
    let parts: Vec<String> = words
        .iter()
        .map(|word| format!("\"{}\"*", word.replace('"', "")))
        .collect();
    format!("({})", parts.join(" AND "))
}

fn alias_groups(term: &str) -> Vec<String> {
    if !is_all_caps_acronym(term) {
        return Vec::new();
    }
    let lower = term.to_lowercase();
    ACRONYM_ALIASES
        .iter()
        .filter(|(acronym, _)| *acronym == lower)
        .flat_map(|(_, alternatives)| alternatives.iter().map(|words| phrase_and_group(words)))
        .collect()
}

fn has_vowel(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch.to_lowercase().next().unwrap_or(ch),
            'a' | 'e' | 'i' | 'o' | 'u' | 'ä' | 'ö' | 'ü' | 'y'
        )
    })
}

/// Dictionary-free compound candidates for long alphabetic query terms.
/// Each part must be at least four characters and contain a vowel; at most
/// three splits are offered. The FTS index itself decides which candidates
/// actually match, so nonsense splits simply contribute no hit.
fn compound_groups(term: &str) -> Vec<String> {
    if !term.chars().all(char::is_alphabetic) {
        return Vec::new();
    }
    let chars: Vec<char> = term.chars().collect();
    if chars.len() < 8 {
        return Vec::new();
    }
    let mut groups = Vec::new();
    for split in 4..=chars.len().saturating_sub(4) {
        let head: String = chars[..split].iter().collect();
        let tail: String = chars[split..].iter().collect();
        if has_vowel(&head) && has_vowel(&tail) {
            groups.push(format!(
                "(\"{}\"* AND \"{}\"*)",
                head.replace('"', ""),
                tail.replace('"', "")
            ));
            if groups.len() >= 3 {
                break;
            }
        }
    }
    groups
}

/// Expand acronyms (ALL-CAPS query terms) and long closed compounds into
/// complete-match alternatives while preserving the AND relation between the
/// original query terms. Returns `None` when nothing can be expanded.
pub(super) fn alias_expanded_fts_query(terms: &[String]) -> Option<String> {
    let mut changed = false;
    let mut groups = Vec::with_capacity(terms.len());
    for term in terms {
        let aliases = alias_groups(term);
        let alias_changed = !aliases.is_empty();
        let compounds = if alias_changed {
            Vec::new()
        } else {
            compound_groups(term)
        };
        let compound_changed = !compounds.is_empty();
        changed |= alias_changed || compound_changed;
        let mut alternatives = vec![format!("\"{}\"*", term.replace('"', ""))];
        alternatives.extend(aliases);
        alternatives.extend(compounds);
        if alternatives.len() == 1 {
            groups.push(alternatives.remove(0));
        } else {
            groups.push(format!("({})", alternatives.join(" OR ")));
        }
    }
    changed.then(|| groups.join(" AND "))
}

/// Generate conservative German/English FTS orthographic variant groups:
/// - `ß` <-> `ss` (not folded by SQLite `unicode61 remove_diacritics 2`)
/// - ASCII digraphs `ae`/`oe`/`ue` -> `a`/`o`/`u` (matches diacritic-folded umlauts)
///
/// Only spelling alternatives are included here; inflection stems live in
/// `stemmed_fts_query` because they are weaker evidence.
pub(super) fn orthographic_fts_query(terms: &[String], joiner: &str) -> Option<String> {
    let mut changed = false;
    let mut groups = Vec::with_capacity(terms.len());
    for term in terms {
        let lower = term.to_lowercase();
        let variants = spelling_variants(&lower);
        changed |= variants.len() > 1;
        groups.push(variant_group(&variants));
    }
    changed.then(|| groups.join(joiner))
}

fn spelling_variants(lower: &str) -> Vec<String> {
    // Keep single digits admitted by query_terms (e.g. Unit 2). Dropping
    // them leaves an empty FTS group when another term expands.
    let mut variants = vec![lower.to_owned()];
    if lower.contains('ß') {
        push_variant(&mut variants, lower.replace('ß', "ss"));
    } else if lower.contains("ss") {
        push_variant(&mut variants, lower.replacen("ss", "ß", 1));
    }
    // English-keyboard German umlaut spellings: "maechte" -> "machte" (matches "Mächte").
    if lower.contains("ae") || lower.contains("oe") || lower.contains("ue") {
        let folded = lower
            .replace("ae", "a")
            .replace("oe", "o")
            .replace("ue", "u");
        if folded != lower {
            push_variant(&mut variants, folded);
        }
    }
    variants
}

/// Lightweight plural/inflection stems (`Besatzungsmacht` <-> `Besatzungsmächte`,
/// `treaty` <-> `treaties`). Kept separate from orthographic variants so weak
/// stems never displace exact or spelling-equivalent matches.
pub(super) fn stemmed_fts_query(terms: &[String], joiner: &str) -> Option<String> {
    let mut changed = false;
    let mut groups = Vec::with_capacity(terms.len());
    for term in terms {
        let lower = term.to_lowercase();
        // Keep spelling alternatives for the other terms when stemming
        // (Strasse Schulen -> Straße Schule). This pass remains last.
        let mut variants = spelling_variants(&lower);
        let stem_opt = if let Some(stem) = lower.strip_suffix("ies") {
            (stem.chars().count() >= 4).then(|| format!("{stem}y"))
        } else {
            ["ing", "ed", "en", "er", "es", "e", "n", "s"]
                .iter()
                .find_map(|suffix| {
                    lower
                        .strip_suffix(suffix)
                        .filter(|stem| stem.chars().count() >= 5)
                        .map(str::to_string)
                })
        };
        if let Some(stem) = stem_opt
            && stem != lower
        {
            push_variant(&mut variants, stem);
            changed = true;
        }
        groups.push(variant_group(&variants));
    }
    changed.then(|| groups.join(joiner))
}

fn push_variant(variants: &mut Vec<String>, candidate: String) {
    let clean = candidate.replace('"', "");
    if clean.chars().count() >= 2 && !variants.contains(&clean) {
        variants.push(clean);
    }
}

fn variant_group(variants: &[String]) -> String {
    let clause = variants
        .iter()
        .map(|variant| format!("\"{variant}\"*"))
        .collect::<Vec<_>>()
        .join(" OR ");
    format!("({clause})")
}

pub(super) fn parse_media_id_kind_position(media_id: &str) -> (&'static str, u32) {
    if let Some(rest) = media_id.strip_prefix("page:") {
        let pos = rest.parse::<u32>().unwrap_or(0);
        return ("page_image", pos);
    }
    if media_id.starts_with("table:") {
        return ("table", 0);
    }
    ("media", 0)
}

pub(super) fn chunk_from_row(row: &Row<'_>) -> rusqlite::Result<Chunk> {
    Ok(Chunk {
        chunk_id: row.get(0)?,
        chapter: row.get(1)?,
        section: row.get(2)?,
        pages: row.get(3)?,
        kind: row.get(4)?,
        tokens: row.get::<_, i64>(5)? as u32,
        text: row.get(6)?,
        text_hash: row.get(7)?,
        printed_pages: row.get(8)?,
        exercise_label: row.get(9)?,
        solution_unit_id: row.get(10)?,
        pipeline_version: row.get(11)?,
        block_ids: json_column(row, 12)?,
    })
}

/// Truncate a plain-text snippet on a word boundary when possible.
pub(super) fn clean_snippet(text: &str, max_chars: usize) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = compact.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_none() {
        return prefix;
    }
    if let Some((idx, _)) = prefix
        .char_indices()
        .rev()
        .find(|(idx, ch)| ch.is_whitespace() && *idx >= max_chars / 2)
    {
        format!("{} …", prefix[..idx].trim_end())
    } else {
        format!("{prefix} …")
    }
}

fn row_role(row: &Row<'_>, index: usize) -> rusqlite::Result<crate::structure::SectionRole> {
    let role: Option<String> = row.get(index)?;
    Ok(role
        .as_deref()
        .map(crate::structure::SectionRole::from_db)
        .unwrap_or_default())
}

pub(super) fn semantic_hit_from_row(row: &Row<'_>) -> rusqlite::Result<SearchHit> {
    let source_file: String = row.get(12)?;
    let format = source_format_from_row(&source_file, 12)?;
    let text: String = row.get(10)?;
    let snippet = clean_snippet(&text, 220);
    Ok(SearchHit {
        chunk_id: row.get(0)?,
        book_id: row.get(1)?,
        book_slug: row.get(2)?,
        book_title: row.get(3)?,
        chapter: row.get(4)?,
        section: row.get(5)?,
        pages: row.get(6)?,
        kind: row.get(7)?,
        printed_pages: if format == crate::SourceFormat::Pdf {
            row.get(8)?
        } else {
            None
        },
        exercise_label: row.get(9)?,
        text,
        snippet,
        score: 0.0,
        dense_score: None,
        role: row_role(row, 11)?,
        source_file,
        source_location: format.location(
            &row.get::<_, String>(6)?,
            row.get::<_, Option<String>>(8)?.as_deref(),
        ),
    })
}

pub(super) fn search_hit_from_row(row: &Row<'_>) -> rusqlite::Result<SearchHit> {
    let source_file: String = row.get(14)?;
    let format = source_format_from_row(&source_file, 14)?;
    let score: f64 = row.get(12)?;
    Ok(SearchHit {
        chunk_id: row.get(0)?,
        book_id: row.get(1)?,
        book_slug: row.get(2)?,
        book_title: row.get(3)?,
        chapter: row.get(4)?,
        section: row.get(5)?,
        pages: row.get(6)?,
        kind: row.get(7)?,
        printed_pages: if format == crate::SourceFormat::Pdf {
            row.get(8)?
        } else {
            None
        },
        exercise_label: row.get(9)?,
        text: row.get(10)?,
        snippet: row.get(11)?,
        score: if score == 0.0 { 0.0 } else { -score },
        dense_score: None,
        role: row_role(row, 13)?,
        source_file,
        source_location: format.location(
            &row.get::<_, String>(6)?,
            row.get::<_, Option<String>>(8)?.as_deref(),
        ),
    })
}

pub(super) fn source_format_from_row(
    name: &str,
    index: usize,
) -> rusqlite::Result<crate::SourceFormat> {
    crate::SourceFormat::from_path(Path::new(name)).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

pub(super) fn vector_to_blob(vector: &[f32]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(vector.len() * 4);
    for value in vector {
        blob.extend_from_slice(&value.to_le_bytes());
    }
    blob
}

pub(super) fn blob_to_vector(blob: &[u8]) -> Vec<f32> {
    blob.chunks(4)
        .filter_map(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map(f32::from_le_bytes)
        .collect()
}

#[cfg(test)]
pub(super) fn fuse_hybrid_results(
    query: &str,
    keyword: Vec<SearchHit>,
    keyword_empty: bool,
    semantic: Vec<SearchHit>,
    limit: usize,
    dense_floor: f32,
    include_non_content: bool,
) -> Result<Vec<SearchHit>> {
    let intent = crate::query_fields::query_intent(query, None);
    fuse_hybrid_results_with_intent(
        query,
        keyword,
        keyword_empty,
        semantic,
        limit,
        dense_floor,
        include_non_content,
        intent,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fuse_hybrid_results_with_intent(
    query: &str,
    mut keyword: Vec<SearchHit>,
    keyword_empty: bool,
    mut semantic: Vec<SearchHit>,
    limit: usize,
    dense_floor: f32,
    include_non_content: bool,
    intent: crate::query_fields::QueryIntent,
) -> Result<Vec<SearchHit>> {
    let keep_non_content = include_non_content
        || crate::ranking::is_reference_query(query)
        || intent == crate::query_fields::QueryIntent::Solution;
    if semantic.is_empty() && (keep_non_content || keyword.is_empty()) {
        keyword.truncate(limit);
        return Ok(keyword);
    }
    if !keep_non_content {
        keyword.retain(|hit| !hit.role.is_non_content());
        semantic.retain(|hit| !hit.role.is_non_content());
    }
    if semantic.is_empty() {
        keyword.truncate(limit);
        return Ok(keyword);
    }
    if keyword_empty {
        let best_dense = semantic
            .iter()
            .filter_map(|hit| hit.dense_score)
            .fold(f32::NEG_INFINITY, f32::max);
        if best_dense < dense_floor {
            return Ok(Vec::new());
        }
        // Drop weak low-similarity tail hits instead of filling the list with noise.
        semantic.retain(|hit| hit.dense_score.is_some_and(|score| score >= dense_floor));
        if semantic.is_empty() {
            return Ok(Vec::new());
        }
    }

    let mut fused: HashMap<String, (SearchHit, f32)> = HashMap::new();
    for (rank, hit) in keyword.into_iter().enumerate() {
        let entry = fused.entry(hit.chunk_id.clone()).or_insert((hit, 0.0));
        entry.1 += 1.0 / (60.0 + rank as f32);
    }
    for (rank, hit) in semantic.into_iter().enumerate() {
        let dense = hit.dense_score;
        let entry = fused.entry(hit.chunk_id.clone()).or_insert((hit, 0.0));
        entry.1 += 1.0 / (60.0 + rank as f32);
        if dense.is_some() {
            entry.0.dense_score = dense;
        }
    }

    let mut hits: Vec<SearchHit> = fused
        .into_values()
        .map(|(mut hit, score)| {
            hit.score = score as f64;
            hit
        })
        .collect();
    let priors = crate::ranking::rank_priors_for_intent(query, &hits, false, intent);
    for (hit, prior) in hits.iter_mut().zip(priors) {
        if prior != 0.0 {
            hit.score += crate::ranking::HYBRID_TITLE_WEIGHT * prior;
        }
    }
    crate::ranking::apply_solution_penalty(
        &mut hits,
        intent,
        crate::ranking::SOLUTION_HYBRID_MULTIPLIER,
    );
    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.chunk_id.cmp(&b.chunk_id))
    });
    hits.truncate(limit);
    Ok(hits)
}

pub(super) fn normalize_vector(vector: &[f32]) -> Vec<f32> {
    let norm_sq: f32 = vector.iter().map(|v| v * v).sum();
    if norm_sq == 0.0 {
        return Vec::new();
    }
    let inv_norm = 1.0 / norm_sq.sqrt();
    vector.iter().map(|v| v * inv_norm).collect()
}

pub(super) fn normalize_blob(blob: &[u8], dim: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(dim);
    let mut norm_sq = 0.0_f32;
    for bytes in blob.as_chunks::<4>().0 {
        let value = f32::from_le_bytes(*bytes);
        norm_sq += value * value;
        out.push(value);
    }
    if norm_sq == 0.0 {
        return Vec::new();
    }
    let inv_norm = 1.0 / norm_sq.sqrt();
    for value in &mut out {
        *value *= inv_norm;
    }
    out
}

pub(super) fn dot_product_8(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0_f32; 8];
    let (a_chunks, a_rem) = a.as_chunks::<8>();
    let (b_chunks, b_rem) = b.as_chunks::<8>();
    for (left, right) in a_chunks.iter().zip(b_chunks) {
        for lane in 0..8 {
            acc[lane] += left[lane] * right[lane];
        }
    }
    let mut dot: f32 = acc.into_iter().sum();
    for (left, right) in a_rem.iter().zip(b_rem) {
        dot += left * right;
    }
    dot
}

pub(super) fn cosine_blob(a: &[f32], norm_a_sq: f32, blob: &[u8]) -> f32 {
    if norm_a_sq == 0.0 {
        return 0.0;
    }
    let mut dot_acc = [0.0_f32; 8];
    let mut norm_b_acc = [0.0_f32; 8];
    let (a_chunks, a_rem) = a.as_chunks::<8>();
    let (b_chunks, b_rem) = blob.as_chunks::<32>();
    for (left, bytes) in a_chunks.iter().zip(b_chunks) {
        let (lanes, _) = bytes.as_chunks::<4>();
        for lane in 0..8 {
            let right = f32::from_le_bytes(lanes[lane]);
            dot_acc[lane] += left[lane] * right;
            norm_b_acc[lane] += right * right;
        }
    }
    let mut dot: f32 = dot_acc.into_iter().sum();
    let mut norm_b_sq: f32 = norm_b_acc.into_iter().sum();
    for (left, bytes) in a_rem.iter().zip(b_rem.as_chunks::<4>().0) {
        let right = f32::from_le_bytes(*bytes);
        dot += left * right;
        norm_b_sq += right * right;
    }
    if norm_b_sq == 0.0 {
        0.0
    } else {
        dot / (norm_a_sq.sqrt() * norm_b_sq.sqrt())
    }
}

#[cfg(test)]
pub(super) fn cosine(a: &[f32], b: impl Iterator<Item = f32>) -> f32 {
    let mut dot = 0.0;
    let mut norm_a = 0.0;
    let mut norm_b = 0.0;

    for (left, right) in a.iter().zip(b) {
        dot += left * right;
        norm_a += left * left;
        norm_b += right * right;
    }

    if norm_a == 0.0 || norm_b == 0.0 {
        0.0
    } else {
        dot / (norm_a.sqrt() * norm_b.sqrt())
    }
}

pub(super) fn book_from_row(row: &Row<'_>) -> rusqlite::Result<Book> {
    Ok(Book {
        id: row.get(0)?,
        slug: row.get(1)?,
        title: row.get(2)?,
        author: row.get(3)?,
        subject: row.get(4)?,
        grade: row.get::<_, Option<i64>>(5)?.map(|g| g as u8),
        grades: parse_grades_csv(&row.get::<_, String>(19)?),
        language: row.get(6)?,
        source_sha256: row.get(7)?,
        source_file: row.get(18)?,
        page_count: row.get::<_, i64>(8)? as u32,
        char_count: row.get::<_, i64>(9)? as u64,
        status: row.get::<_, String>(10)?.parse().unwrap_or_default(),
        added_at: row.get(11)?,
        updated_at: row.get(12)?,
        chunk_count: row.get::<_, i64>(13)? as usize,
        figure_count: row.get::<_, i64>(14)? as usize,
        material_type: row.get::<_, String>(15)?,
        tags: crate::model::sanitize_tags(
            &serde_json::from_str::<Vec<String>>(&row.get::<_, String>(16)?).unwrap_or_default(),
        ),
        extractor: row
            .get::<_, Option<String>>(17)?
            .map(|value| value.parse::<Extractor>())
            .transpose()
            .map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    17,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?,
    })
}
