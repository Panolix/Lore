//! Cross-book catalog: books → chapters → topics.
//!
//! The catalog is derived from `summaries.json` (preferred) or `chunks.jsonl` and
//! written as plain files under `vault/catalog/`. No model is involved.

use std::collections::HashMap;
use std::path::Path;

use crate::chunk::Chunk;
use crate::error::Result;
use crate::vault::Vault;

pub struct CatalogWriteGuard {
    _file: crate::vault::WriterGuard,
}

fn catalog_lock_path(vault: &Vault) -> std::path::PathBuf {
    vault.cache_dir().join("catalog.lock")
}

/// Advisory cross-process lock for catalog/override writers. It deliberately
/// fails fast instead of queueing behind a long synthesis run.
pub fn catalog_write_guard(vault: &Vault) -> Result<CatalogWriteGuard> {
    let path = catalog_lock_path(vault);
    std::fs::create_dir_all(path.parent().expect("catalog-lock directory"))?;
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    for attempt in 0..20 {
        match file.try_lock() {
            Ok(()) => {
                return Ok(CatalogWriteGuard {
                    _file: crate::vault::WriterGuard::from_file(file),
                });
            }
            Err(std::fs::TryLockError::WouldBlock) if attempt < 19 => {
                std::thread::sleep(std::time::Duration::from_millis(5))
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(crate::CoreError::msg(
                    "Another Lore process is writing the catalog; retry",
                ));
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    unreachable!("bounded catalog lock attempts return")
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CatalogChapter {
    pub id: String,
    pub title: String,
    pub pages: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub ai_generated: bool,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CatalogBook {
    pub slug: String,
    pub title: String,
    pub subject: String,
    #[serde(default)]
    pub grade: Option<u8>,
    #[serde(default)]
    pub grades: Vec<u8>,
    pub language: String,
    pub chapters: Vec<CatalogChapter>,
}

impl CatalogBook {
    /// Every grade, falling back to the legacy single `grade` field.
    pub fn effective_grades(&self) -> Vec<u8> {
        if self.grades.is_empty() {
            self.grade.into_iter().collect()
        } else {
            crate::model::normalize_grades(&self.grades)
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TopicRef {
    pub book_slug: String,
    pub book_title: String,
    pub chapter: String,
    pub pages: String,
    #[serde(default)]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CatalogTopic {
    pub slug: String,
    pub name: String,
    pub books: Vec<TopicRef>,
    /// Optional cross-book overview written by the summarizer.
    #[serde(default)]
    pub synthesis: Option<String>,
    /// True when `synthesis` was written by a local model.
    #[serde(default)]
    pub synthesis_ai_generated: bool,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Catalog {
    pub generated_at: String,
    pub books: Vec<CatalogBook>,
    pub topics: Vec<CatalogTopic>,
}

/// Hand-maintained topic merges stored in `catalog/overrides.json`.
///
/// Each group is a list of names that belong together; the first name is the
/// canonical topic. This lets a teacher merge synonyms the lexical clustering
/// cannot know about, without editing generated files.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CatalogOverrides {
    #[serde(default)]
    pub merges: Vec<Vec<String>>,
}

impl CatalogOverrides {
    /// Add `merge` to the group kept under `keep`, combining existing groups.
    pub fn add_merge(&mut self, keep: &str, merge: &str) {
        let keep = keep.trim();
        let merge = merge.trim();
        if keep.is_empty() || merge.is_empty() || same_name(keep, merge) {
            return;
        }

        let mut members = vec![keep.to_string()];
        let mut remaining = Vec::new();
        for group in self.merges.drain(..) {
            if group
                .iter()
                .any(|name| same_name(name, keep) || same_name(name, merge))
            {
                for name in group {
                    if !members.iter().any(|existing| same_name(existing, &name)) {
                        members.push(name);
                    }
                }
            } else {
                remaining.push(group);
            }
        }
        if !members.iter().any(|name| same_name(name, merge)) {
            members.push(merge.to_string());
        }
        remaining.push(members);
        remaining.retain(|group| group.len() >= 2);
        self.merges = remaining;
    }

    /// Remove one name from every group, dropping groups that become trivial.
    pub fn remove_name(&mut self, name: &str) {
        for group in &mut self.merges {
            group.retain(|member| !same_name(member, name));
        }
        self.merges.retain(|group| group.len() >= 2);
    }

    /// Drop the group kept under `keep`.
    pub fn remove_group(&mut self, keep: &str) {
        self.merges
            .retain(|group| !group.first().is_some_and(|name| same_name(name, keep)));
    }
}

impl Catalog {
    pub fn chapter_count(&self) -> usize {
        self.books.iter().map(|book| book.chapters.len()).sum()
    }
}

/// Build a catalog from books in memory: sort books, derive topics, timestamp.
pub fn build(mut books: Vec<CatalogBook>) -> Catalog {
    clean_chapters(&mut books);
    sort_books(&mut books);
    let topics = build_topics(&books);
    Catalog {
        generated_at: crate::model::now(),
        books,
        topics,
    }
}

/// A cancellable desktop build; ordinary callers keep the deterministic API.
pub fn build_with_control(
    mut books: Vec<CatalogBook>,
    current: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<Catalog> {
    check_current(current)?;
    clean_chapters(&mut books);
    sort_books(&mut books);
    let topics = cluster_topics(&books, current, progress)?;
    Ok(Catalog {
        generated_at: crate::model::now(),
        books,
        topics,
    })
}

fn clean_chapters(books: &mut [CatalogBook]) {
    for book in books {
        let mut seen = std::collections::HashSet::new();
        book.chapters.retain(|chapter| {
            let title = chapter.title.trim();
            if !plausible_chapter_title(title) {
                return false;
            }
            seen.insert(title.to_lowercase())
        });
    }
}

fn plausible_chapter_title(title: &str) -> bool {
    let title = title.trim();
    if title.is_empty() {
        return false;
    }
    let lower = title.to_lowercase();
    if matches!(
        lower.as_str(),
        "untitled" | "contents" | "table of contents" | "inhaltsverzeichnis"
    ) {
        return false;
    }
    let chars = title.chars().count();
    if !(3..=90).contains(&chars) {
        return false;
    }
    let words: Vec<&str> = title.split_whitespace().collect();
    if words.is_empty() || words.len() > 14 {
        return false;
    }
    let one_letter = words
        .iter()
        .filter(|word| word.chars().filter(|ch| ch.is_alphabetic()).count() == 1)
        .count();
    if one_letter >= 2 {
        return false;
    }
    let letters = title.chars().filter(|ch| ch.is_alphabetic()).count();
    if letters < words.len() * 2 {
        return false;
    }
    let vowels = title
        .chars()
        .filter(|ch| {
            matches!(
                ch.to_lowercase().next().unwrap_or(*ch),
                'a' | 'e' | 'i' | 'o' | 'u' | 'ä' | 'ö' | 'ü' | 'y'
            )
        })
        .count();
    vowels as f32 / letters as f32 >= 0.15
}

fn sort_books(books: &mut [CatalogBook]) {
    books.sort_by(|a, b| {
        a.subject
            .to_lowercase()
            .cmp(&b.subject.to_lowercase())
            .then(a.effective_grades().cmp(&b.effective_grades()))
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
}

/// Derive chapters from chunks when a book has no summaries yet. Consecutive
/// chunks with the same chapter (or section) become one entry.
pub fn chapters_from_chunks(chunks: &[Chunk]) -> Vec<CatalogChapter> {
    let mut chapters: Vec<CatalogChapter> = Vec::new();
    let mut current: Option<(String, String, String)> = None;

    for chunk in chunks {
        let title = chunk
            .chapter
            .clone()
            .or_else(|| chunk.section.clone())
            .unwrap_or_else(|| "Untitled".to_string());

        match &mut current {
            Some((current_title, start, end)) if *current_title == title => {
                *end = page_end(&chunk.pages).to_string();
            }
            _ => {
                if let Some((title, start, end)) = current.take() {
                    chapters.push(CatalogChapter {
                        id: format!("chapter-{:02}", chapters.len() + 1),
                        title,
                        pages: pages_label(&start, &end),
                        summary: None,
                        ai_generated: false,
                    });
                }
                current = Some((
                    title,
                    page_start(&chunk.pages).to_string(),
                    page_end(&chunk.pages).to_string(),
                ));
            }
        }
    }

    if let Some((title, start, end)) = current {
        chapters.push(CatalogChapter {
            id: format!("chapter-{:02}", chapters.len() + 1),
            title,
            pages: pages_label(&start, &end),
            summary: None,
            ai_generated: false,
        });
    }

    chapters
}

/// Group chapter titles into topics. Exercise and solution chapters, generic
/// introductions and the book title itself are skipped.
pub fn build_topics(books: &[CatalogBook]) -> Vec<CatalogTopic> {
    cluster_topics(books, &|| true, &mut |_, _| {})
        .expect("an unconditional catalog build cannot be canceled")
}

fn check_current(current: &dyn Fn() -> bool) -> Result<()> {
    if current() {
        Ok(())
    } else {
        Err(crate::CoreError::msg("Catalog build canceled"))
    }
}

fn cluster_topics(
    books: &[CatalogBook],
    current: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<Vec<CatalogTopic>> {
    let mut topics: Vec<CatalogTopic> = Vec::new();
    let mut keys: Vec<TopicKey> = Vec::new();
    // Only memoize the first canonical match. Never compare against aliases:
    // fuzzy matching is not transitive, and must not change existing grouping.
    let mut resolved: HashMap<String, usize> = HashMap::new();
    let total = books
        .iter()
        .map(|book| book.chapters.len())
        .sum::<usize>()
        .max(1);
    let mut processed = 0;

    for book in books {
        let book_title = book.title.to_lowercase();
        for chapter in &book.chapters {
            check_current(current)?;
            if processed % 32 == 0 {
                progress(
                    processed as f32 / total as f32,
                    &format!("Grouping topics · {processed}/{total} chapters"),
                );
            }
            processed += 1;
            let Some(name) = topic_name(&chapter.title) else {
                continue;
            };
            // The first chapter often repeats the book title; it is an overview,
            // not a topic.
            if name.eq_ignore_ascii_case(&book.title)
                || book_title.starts_with(&name.to_lowercase())
            {
                continue;
            }

            let normalized = normalize_topic(&name);
            if normalized.is_empty() {
                continue;
            }

            let reference = TopicRef {
                book_slug: book.slug.clone(),
                book_title: book.title.clone(),
                chapter: chapter.title.clone(),
                pages: chapter.pages.clone(),
                summary: chapter.summary.clone(),
            };

            let index = if let Some(&index) = resolved.get(&normalized) {
                index
            } else {
                let key = TopicKey::from_normalized(normalized.clone());
                let mut matched = None;
                for (index, candidate) in keys.iter().enumerate() {
                    if index % 128 == 0 {
                        check_current(current)?;
                    }
                    if candidate.matches(&key) {
                        matched = Some(index);
                        break;
                    }
                }
                let index = match matched {
                    Some(index) => index,
                    None => {
                        let index = topics.len();
                        topics.push(CatalogTopic {
                            slug: crate::vault::slugify(&name),
                            name,
                            books: Vec::new(),
                            synthesis: None,
                            synthesis_ai_generated: false,
                        });
                        keys.push(key);
                        index
                    }
                };
                resolved.insert(normalized, index);
                index
            };
            let topic = &mut topics[index];
            if !topic.books.iter().any(|existing| {
                existing.book_slug == book.slug && existing.chapter == chapter.title
            }) {
                topic.books.push(reference);
            }
        }
    }

    sort_topics(&mut topics);
    check_current(current)?;
    progress(1.0, "Topics grouped");
    Ok(topics)
}

/// Apply hand-maintained merges and keep the topic list in coverage order.
pub fn apply_overrides(catalog: &mut Catalog, overrides: &CatalogOverrides) {
    for group in &overrides.merges {
        if group.len() < 2 {
            continue;
        }
        let Some(target) = catalog
            .topics
            .iter()
            .position(|topic| same_name(&topic.name, &group[0]))
        else {
            continue;
        };

        let mut add: Vec<TopicRef> = Vec::new();
        let mut remove: Vec<usize> = Vec::new();
        for (index, topic) in catalog.topics.iter().enumerate() {
            if index == target {
                continue;
            }
            if group.iter().any(|name| same_name(&topic.name, name)) {
                add.extend(topic.books.iter().cloned());
                remove.push(index);
            }
        }
        if add.is_empty() {
            continue;
        }

        for reference in add {
            let duplicate = catalog.topics[target].books.iter().any(|existing| {
                existing.book_slug == reference.book_slug && existing.chapter == reference.chapter
            });
            if !duplicate {
                catalog.topics[target].books.push(reference);
            }
        }
        // The old overview described the unmerged topic.
        catalog.topics[target].synthesis = None;
        catalog.topics[target].synthesis_ai_generated = false;
        for index in remove.into_iter().rev() {
            catalog.topics.remove(index);
        }
    }
    sort_topics(&mut catalog.topics);
}

/// Keep synthesized overviews when a rebuild produced the same topic with the
/// same references. Changed topics are left for the next synthesis run.
pub fn carry_over_synthesis(catalog: &mut Catalog, previous: &Catalog) {
    let mut by_name: HashMap<String, Vec<&CatalogTopic>> = HashMap::new();
    for topic in &previous.topics {
        by_name
            .entry(normalize_topic(&topic.name))
            .or_default()
            .push(topic);
    }
    for topic in &mut catalog.topics {
        if topic.synthesis.is_some() {
            continue;
        }
        let Some(old) = by_name
            .get(&normalize_topic(&topic.name))
            .and_then(|topics| {
                topics
                    .iter()
                    .find(|old| same_references(&old.books, &topic.books))
            })
        else {
            continue;
        };
        topic.synthesis = old.synthesis.clone();
        topic.synthesis_ai_generated = old.synthesis.is_some() && old.synthesis_ai_generated;
    }
}

fn same_references(a: &[TopicRef], b: &[TopicRef]) -> bool {
    a.len() == b.len()
        && a.iter().all(|reference| {
            b.iter().any(|other| {
                other.book_slug == reference.book_slug
                    && other.book_title == reference.book_title
                    && other.chapter == reference.chapter
                    && other.pages == reference.pages
                    && other.summary == reference.summary
            })
        })
}

fn sort_topics(topics: &mut [CatalogTopic]) {
    topics.sort_by(|a, b| {
        b.books
            .len()
            .cmp(&a.books.len())
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

fn same_name(a: &str, b: &str) -> bool {
    normalize_topic(a) == normalize_topic(b)
}

/// Whether two chapter titles refer to the same topic. Exact normalized names,
/// small spelling differences and strong token overlap are accepted.
pub fn same_topic(a: &str, b: &str) -> bool {
    TopicKey::from_normalized(normalize_topic(a))
        .matches(&TopicKey::from_normalized(normalize_topic(b)))
}

struct TopicKey {
    normalized: String,
    chars: Vec<char>,
    tokens: Vec<String>,
    frequencies: Vec<(char, usize)>,
}

impl TopicKey {
    fn from_normalized(normalized: String) -> Self {
        let chars: Vec<char> = normalized.chars().collect();
        let mut sorted = chars.clone();
        sorted.sort_unstable();
        let mut frequencies: Vec<(char, usize)> = Vec::new();
        for ch in sorted {
            if let Some((last, count)) = frequencies.last_mut()
                && *last == ch
            {
                *count += 1;
            } else {
                frequencies.push((ch, 1));
            }
        }
        let mut tokens = normalized
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>();
        tokens.sort();
        tokens.dedup();
        Self {
            normalized,
            chars,
            tokens,
            frequencies,
        }
    }

    fn matches(&self, other: &Self) -> bool {
        if self.normalized == other.normalized {
            return true;
        }
        let shortest = self.chars.len().min(other.chars.len());
        if shortest < 5 {
            return false;
        } // Keep Satz ≠ Salz and the legacy guard.
        let mut a = 0;
        let mut b = 0;
        let mut shared = 0;
        while a < self.tokens.len() && b < other.tokens.len() {
            match self.tokens[a].cmp(&other.tokens[b]) {
                std::cmp::Ordering::Less => a += 1,
                std::cmp::Ordering::Greater => b += 1,
                std::cmp::Ordering::Equal => {
                    shared += 1;
                    a += 1;
                    b += 1;
                }
            }
        }
        let union = (self.tokens.len() + other.tokens.len() - shared).max(1);
        if shared as f32 / union as f32 >= 0.6 {
            return true;
        }
        let limit = if shortest >= 8 { 2 } else { 1 };
        let length_difference = self.chars.len().abs_diff(other.chars.len());
        if length_difference > limit {
            return false;
        }
        // L1 character-count difference + length difference is at most twice
        // the edit distance. This exact lower bound cannot reject a valid match.
        if !frequency_difference_within(
            &self.frequencies,
            &other.frequencies,
            2 * limit - length_difference,
        ) {
            return false;
        }
        edits_within(&self.chars, &other.chars, limit)
    }
}

fn frequency_difference_within(
    a: &[(char, usize)],
    b: &[(char, usize)],
    mut budget: usize,
) -> bool {
    let mut i = 0;
    let mut j = 0;
    while i < a.len() || j < b.len() {
        let difference = match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) if x.0 == y.0 => {
                i += 1;
                j += 1;
                x.1.abs_diff(y.1)
            }
            (Some(x), Some(y)) if x.0 < y.0 => {
                i += 1;
                x.1
            }
            (Some(_), Some(y)) => {
                j += 1;
                y.1
            }
            (Some(x), None) => {
                i += 1;
                x.1
            }
            (None, Some(y)) => {
                j += 1;
                y.1
            }
            (None, None) => break,
        };
        if difference > budget {
            return false;
        }
        budget -= difference;
    }
    true
}

/// Only distances ≤1/≤2 matter. A five-cell band and early rejection avoid
/// full matrices/row allocations while preserving Unicode-character distance.
fn edits_within(a: &[char], b: &[char], limit: usize) -> bool {
    debug_assert!(limit <= 2);
    if a.len().abs_diff(b.len()) > limit {
        return false;
    }
    let outside = limit + 1;
    let mut previous = [outside; 5];
    for (j, value) in previous.iter_mut().enumerate().take(b.len().min(limit) + 1) {
        *value = j;
    }
    let mut previous_start = 0;
    for (row, ch) in a.iter().enumerate() {
        let i = row + 1;
        let start = i.saturating_sub(limit);
        let end = b.len().min(i + limit);
        let mut current = [outside; 5];
        let mut minimum = outside;
        for j in start..=end {
            let value = if j == 0 {
                i
            } else {
                (band_value(&previous, previous_start, j, outside) + 1)
                    .min(
                        band_value(&previous, previous_start, j - 1, outside)
                            + usize::from(*ch != b[j - 1]),
                    )
                    .min(if j > start {
                        current[j - start - 1] + 1
                    } else {
                        outside
                    })
            }
            .min(outside);
            current[j - start] = value;
            minimum = minimum.min(value);
        }
        if minimum > limit {
            return false;
        }
        previous = current;
        previous_start = start;
    }
    band_value(&previous, previous_start, b.len(), outside) <= limit
}

fn band_value(row: &[usize; 5], start: usize, column: usize, outside: usize) -> usize {
    column
        .checked_sub(start)
        .and_then(|offset| row.get(offset))
        .copied()
        .unwrap_or(outside)
}

fn normalize_topic(name: &str) -> String {
    let mut out = String::new();
    for ch in name.to_lowercase().chars() {
        match ch {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c if c.is_alphanumeric() => out.push(c),
            _ => out.push(' '),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();

    for (i, ca) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            current.push(
                (previous[j + 1] + 1)
                    .min(current[j] + 1)
                    .min(previous[j] + cost),
            );
        }
        previous = current;
    }

    previous[b.len()]
}

/// Strip chapter numbering and skip non-topics.
pub fn topic_name(title: &str) -> Option<String> {
    let lower = title.to_lowercase();
    let tokens: Vec<&str> = lower
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    // Whole tokens only: "Protestbewegungen" or "Resolution" are real topics,
    // while "Übungen"/"Lösungen"/"Test" chapters are not.
    if tokens.iter().any(|token| {
        [
            "übung",
            "übungen",
            "uebung",
            "uebungen",
            "lösung",
            "lösungen",
            "loesung",
            "loesungen",
            "exercise",
            "exercises",
            "solution",
            "solutions",
            "assessment",
            "assessments",
            "prüfung",
            "prüfungen",
            "pruefung",
            "pruefungen",
            "test",
            "tests",
            "inhaltsverzeichnis",
            "contents",
            "vorwort",
            "preface",
            "introduction",
            "einleitung",
            "overview",
        ]
        .contains(token)
    }) {
        return None;
    }

    let mut name = title.trim();
    if let Some((prefix, rest)) = name.split_once(':') {
        let prefix = prefix.to_lowercase();
        if ["kapitel", "chapter", "unit", "teil", "section"]
            .iter()
            .any(|word| prefix.starts_with(word))
        {
            name = rest.trim();
        }
    }

    let name = strip_leading_chapter_number(name);
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn strip_leading_chapter_number(s: &str) -> &str {
    let trimmed = s.trim_start();
    let digit_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    // Preserve 4-digit years and 3-digit years (unless followed by `.`/`)`
    // like a rare chapter number "101. Intro").
    if digit_len == 0
        || digit_len >= 4
        || (digit_len == 3 && !matches!(trimmed.as_bytes().get(3), Some(b'.' | b')')))
    {
        return trimmed;
    }
    trimmed
        .trim_start_matches(|c: char| {
            c.is_ascii_digit() || c == '.' || c == ')' || c == '-' || c.is_whitespace()
        })
        .trim()
}

#[cfg(test)]
fn topic_key(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn page_start(pages: &str) -> &str {
    pages.split(['-', '–', '—']).next().unwrap_or(pages)
}

fn page_end(pages: &str) -> &str {
    pages.rsplit(['-', '–', '—']).next().unwrap_or(pages)
}

fn pages_label(start: &str, end: &str) -> String {
    if start == end || end.is_empty() {
        start.to_string()
    } else {
        format!("{start}-{end}")
    }
}

/// Write catalog.json, topics.json and CATALOG.md.
pub fn write_catalog(dir: &Path, catalog: &Catalog) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    write_atomic(
        &dir.join("catalog.json"),
        &serde_json::to_string_pretty(catalog)?,
    )?;
    write_atomic(
        &dir.join("topics.json"),
        &serde_json::to_string_pretty(&catalog.topics)?,
    )?;
    write_atomic(&dir.join("CATALOG.md"), &render_markdown(catalog))?;
    Ok(())
}

/// Read catalog.json if it exists.
pub fn read_catalog(path: &Path) -> Result<Option<Catalog>> {
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)?;
    Ok(Some(serde_json::from_str(crate::fsutil::strip_bom(&text))?))
}

/// Read hand-maintained topic overrides from `<dir>/overrides.json`.
pub fn read_overrides(dir: &Path) -> Result<CatalogOverrides> {
    let path = dir.join("overrides.json");
    if !path.is_file() {
        return Ok(CatalogOverrides::default());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(crate::fsutil::strip_bom(&text))?)
}

/// Write `<dir>/overrides.json`.
pub fn write_overrides(dir: &Path, overrides: &CatalogOverrides) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    write_atomic(
        &dir.join("overrides.json"),
        &serde_json::to_string_pretty(overrides)?,
    )
}

pub fn render_markdown(catalog: &Catalog) -> String {
    let mut out = String::new();
    out.push_str("# Lore catalog\n\n");
    out.push_str(&format!(
        "Generated {} · {} books · {} chapters · {} topics\n\n",
        catalog.generated_at,
        catalog.books.len(),
        catalog.chapter_count(),
        catalog.topics.len()
    ));

    let mut groups: Vec<(String, Vec<u8>, Vec<&CatalogBook>)> = Vec::new();
    for book in &catalog.books {
        let key = (book.subject.clone(), book.effective_grades());
        if let Some(group) = groups
            .iter_mut()
            .find(|group| group.0 == key.0 && group.1 == key.1)
        {
            group.2.push(book);
        } else {
            groups.push((key.0, key.1, vec![book]));
        }
    }

    for (subject, grades, books) in groups {
        let subject = if subject.is_empty() {
            "Uncategorised".to_string()
        } else {
            let mut chars = subject.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => subject.clone(),
            }
        };
        if grades.is_empty() {
            out.push_str(&format!("## {subject}\n\n"));
        } else {
            out.push_str(&format!(
                "## {subject} · {}\n\n",
                crate::model::format_grades_label(&grades)
            ));
        }

        for book in books {
            out.push_str(&format!("### {}\n\n", book.title));
            out.push_str(&format!(
                "`{}` · {} chapters\n\n",
                book.slug,
                book.chapters.len()
            ));
            for chapter in &book.chapters {
                out.push_str(&format!("- **{}**", chapter.title));
                if !chapter.pages.is_empty() {
                    out.push_str(&format!(" (p. {})", chapter.pages));
                }
                if let Some(summary) = &chapter.summary {
                    out.push_str(&format!(" — {summary}"));
                }
                out.push('\n');
            }
            out.push('\n');
        }
    }

    out.push_str("## Topics\n\n");
    if catalog.topics.is_empty() {
        out.push_str("_No topics yet. Summarize books with `lore summarize`._\n");
    }
    for topic in &catalog.topics {
        out.push_str(&format!("### {}\n\n", topic.name));
        if let Some(synthesis) = &topic.synthesis {
            out.push_str(synthesis);
            out.push_str("\n\n");
        }
        for reference in &topic.books {
            out.push_str(&format!(
                "- *{}* · {} · p. {}\n",
                reference.book_title, reference.chapter, reference.pages
            ));
        }
        out.push('\n');
    }

    out
}

fn write_atomic(path: &Path, text: &str) -> Result<()> {
    crate::fsutil::write_text_atomic(path, text)
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
