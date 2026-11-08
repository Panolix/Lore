//! Cross-book catalog: books → chapters → topics.
//!
//! The catalog is derived from `summaries.json` (preferred) or `chunks.jsonl` and
//! written as plain files under `vault/catalog/`. No model is involved.

use std::path::Path;

use crate::chunk::Chunk;
use crate::error::Result;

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
    pub language: String,
    pub chapters: Vec<CatalogChapter>,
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
    books.sort_by(|a, b| {
        a.subject
            .to_lowercase()
            .cmp(&b.subject.to_lowercase())
            .then(a.grade.cmp(&b.grade))
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });

    let topics = build_topics(&books);
    Catalog {
        generated_at: crate::model::now(),
        books,
        topics,
    }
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
    let mut topics: Vec<CatalogTopic> = Vec::new();

    for book in books {
        for chapter in &book.chapters {
            let Some(name) = topic_name(&chapter.title) else {
                continue;
            };
            // The first chapter often repeats the book title; it is an overview,
            // not a topic.
            if name.eq_ignore_ascii_case(&book.title)
                || book.title.to_lowercase().starts_with(&name.to_lowercase())
            {
                continue;
            }

            if topic_key(&name).is_empty() {
                continue;
            }

            let reference = TopicRef {
                book_slug: book.slug.clone(),
                book_title: book.title.clone(),
                chapter: chapter.title.clone(),
                pages: chapter.pages.clone(),
                summary: chapter.summary.clone(),
            };

            if let Some(topic) = topics
                .iter_mut()
                .find(|topic| same_topic(&topic.name, &name))
            {
                if !topic.books.iter().any(|existing| {
                    existing.book_slug == book.slug && existing.chapter == chapter.title
                }) {
                    topic.books.push(reference);
                }
            } else {
                topics.push(CatalogTopic {
                    slug: crate::vault::slugify(&name),
                    name,
                    books: vec![reference],
                    synthesis: None,
                    synthesis_ai_generated: false,
                });
            }
        }
    }

    sort_topics(&mut topics);
    topics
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
        for index in remove.into_iter().rev() {
            catalog.topics.remove(index);
        }
    }
    sort_topics(&mut catalog.topics);
}

/// Keep synthesized overviews when a rebuild produced the same topic with the
/// same references. Changed topics are left for the next synthesis run.
pub fn carry_over_synthesis(catalog: &mut Catalog, previous: &Catalog) {
    for topic in &mut catalog.topics {
        if topic.synthesis.is_some() {
            continue;
        }
        let Some(old) = previous.topics.iter().find(|old| {
            same_name(&old.name, &topic.name) && same_references(&old.books, &topic.books)
        }) else {
            continue;
        };
        topic.synthesis = old.synthesis.clone();
    }
}

fn same_references(a: &[TopicRef], b: &[TopicRef]) -> bool {
    a.len() == b.len()
        && a.iter().all(|reference| {
            b.iter().any(|other| {
                other.book_slug == reference.book_slug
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
    let a = normalize_topic(a);
    let b = normalize_topic(b);

    if a == b {
        return true;
    }
    let shortest = a.chars().count().min(b.chars().count());
    if shortest < 5 {
        // "Satz" and "Salz" are one edit apart but unrelated. Short names need
        // an exact match or strong token overlap, never fuzzy matching.
        return false;
    }
    let distance = levenshtein(&a, &b);
    if (shortest >= 8 && distance <= 2) || distance <= 1 {
        return true;
    }

    let a_tokens: std::collections::HashSet<&str> = a.split_whitespace().collect();
    let b_tokens: std::collections::HashSet<&str> = b.split_whitespace().collect();
    let intersection = a_tokens.intersection(&b_tokens).count() as f32;
    let union = a_tokens.union(&b_tokens).count().max(1) as f32;
    intersection / union >= 0.6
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
    if [
        "übung",
        "lösung",
        "loesung",
        "exercise",
        "solution",
        "assessment",
        "prüfung",
        "test",
        "inhaltsverzeichnis",
        "contents",
        "vorwort",
        "preface",
        "introduction",
        "einleitung",
        "overview",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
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

    let name = name.trim_start_matches(|c: char| {
        c.is_ascii_digit() || c == '.' || c == ')' || c == '-' || c.is_whitespace()
    });
    let name = name.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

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
    pages.split('-').next().unwrap_or(pages)
}

fn page_end(pages: &str) -> &str {
    pages.rsplit('-').next().unwrap_or(pages)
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
    Ok(Some(serde_json::from_str(&text)?))
}

/// Read hand-maintained topic overrides from `<dir>/overrides.json`.
pub fn read_overrides(dir: &Path) -> Result<CatalogOverrides> {
    let path = dir.join("overrides.json");
    if !path.is_file() {
        return Ok(CatalogOverrides::default());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&text)?)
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

    let mut groups: Vec<(String, Option<u8>, Vec<&CatalogBook>)> = Vec::new();
    for book in &catalog.books {
        let key = (book.subject.clone(), book.grade);
        if let Some(group) = groups
            .iter_mut()
            .find(|group| group.0 == key.0 && group.1 == key.1)
        {
            group.2.push(book);
        } else {
            groups.push((key.0, key.1, vec![book]));
        }
    }

    for (subject, grade, books) in groups {
        let subject = if subject.is_empty() {
            "Uncategorised".to_string()
        } else {
            let mut chars = subject.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => subject.clone(),
            }
        };
        match grade {
            Some(grade) => out.push_str(&format!("## {subject} · Grade {grade}\n\n")),
            None => out.push_str(&format!("## {subject}\n\n")),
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
mod tests {
    use super::*;

    fn chunk(chapter: &str, pages: &str) -> Chunk {
        Chunk {
            chunk_id: format!("c-{chapter}-{pages}"),
            chapter: Some(chapter.to_string()),
            section: None,
            pages: pages.to_string(),
            kind: "explanation".into(),
            tokens: 10,
            text: "text".into(),
            text_hash: String::new(),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: String::new(),
        }
    }

    #[test]
    fn chapters_from_chunks_keep_order_and_pages() {
        let chapters = chapters_from_chunks(&[
            chunk("Kapitel 1", "1"),
            chunk("Kapitel 1", "2-3"),
            chunk("Kapitel 2", "4"),
        ]);

        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "Kapitel 1");
        assert_eq!(chapters[0].pages, "1-3");
        assert_eq!(chapters[1].title, "Kapitel 2");
        assert_eq!(chapters[1].pages, "4");
    }

    #[test]
    fn topic_names_strip_numbering_and_skip_exercises() {
        assert_eq!(topic_name("Kapitel 3: Brüche").as_deref(), Some("Brüche"));
        assert_eq!(
            topic_name("4.2 Übungen").as_deref(),
            None,
            "exercise chapters are not topics"
        );
        assert_eq!(topic_name("2.2 Lösungen").as_deref(), None);
        assert_eq!(
            topic_name("Kapitel 2: Photosynthese").as_deref(),
            Some("Photosynthese")
        );
    }

    #[test]
    fn spelling_variants_cluster_as_one_topic() {
        assert!(same_topic("Photosynthese", "Fotosynthese"));
        assert!(same_topic("Lineare Funktionen", "Lineare Funktion"));
        assert!(!same_topic("Brüche", "Dezimalzahlen"));
        assert!(!same_topic("Satz", "Salz"));
    }

    #[test]
    fn manual_merges_join_unrelated_titles() {
        let books = vec![CatalogBook {
            slug: "math".into(),
            title: "Mathematik 6".into(),
            subject: "mathematics".into(),
            grade: Some(6),
            language: "de".into(),
            chapters: vec![
                CatalogChapter {
                    id: "chapter-01".into(),
                    title: "Kapitel 1: Bruchrechnung".into(),
                    pages: "1-4".into(),
                    summary: Some("Brüche".into()),
                    ai_generated: true,
                },
                CatalogChapter {
                    id: "chapter-02".into(),
                    title: "Kapitel 2: Brüche".into(),
                    pages: "5-8".into(),
                    summary: Some("Brüche".into()),
                    ai_generated: true,
                },
            ],
        }];
        let mut catalog = build(books);
        assert_eq!(catalog.topics.len(), 2, "titles are not lexically similar");

        let mut overrides = CatalogOverrides::default();
        overrides.add_merge("Brüche", "Bruchrechnung");
        assert_eq!(overrides.merges, vec![vec!["Brüche", "Bruchrechnung"]]);
        apply_overrides(&mut catalog, &overrides);

        assert_eq!(catalog.topics.len(), 1);
        assert_eq!(catalog.topics[0].name, "Brüche");
        assert_eq!(catalog.topics[0].books.len(), 2);
    }

    #[test]
    fn merge_groups_combine_and_can_be_removed() {
        let mut overrides = CatalogOverrides::default();
        overrides.add_merge("Brüche", "Bruchrechnung");
        overrides.add_merge("Dezimalzahlen", "Dezimalbrüche");
        overrides.add_merge("Brüche", "Dezimalzahlen");

        assert_eq!(
            overrides.merges,
            vec![vec![
                "Brüche",
                "Bruchrechnung",
                "Dezimalzahlen",
                "Dezimalbrüche"
            ]]
        );

        overrides.remove_name("Bruchrechnung");
        assert_eq!(
            overrides.merges,
            vec![vec!["Brüche", "Dezimalzahlen", "Dezimalbrüche"]]
        );
        overrides.remove_group("Brüche");
        assert!(overrides.merges.is_empty());
    }

    #[test]
    fn synthesis_survives_an_unchanged_rebuild() {
        let books = vec![CatalogBook {
            slug: "bio".into(),
            title: "Biologie 6".into(),
            subject: "biology".into(),
            grade: Some(6),
            language: "de".into(),
            chapters: vec![CatalogChapter {
                id: "chapter-01".into(),
                title: "Kapitel 2: Photosynthese".into(),
                pages: "2-4".into(),
                summary: Some("Photosynthese".into()),
                ai_generated: true,
            }],
        }];
        let mut previous = build(books.clone());
        previous.topics[0].synthesis = Some("overview".into());

        let mut catalog = build(books);
        carry_over_synthesis(&mut catalog, &previous);
        assert_eq!(catalog.topics[0].synthesis.as_deref(), Some("overview"));
    }

    #[test]
    fn topics_group_across_books_and_sort_by_coverage() {
        let books = vec![
            CatalogBook {
                slug: "bio".into(),
                title: "Biologie 6".into(),
                subject: "biology".into(),
                grade: Some(6),
                language: "de".into(),
                chapters: vec![
                    CatalogChapter {
                        id: "chapter-00".into(),
                        title: "Biologie 6".into(),
                        pages: "1".into(),
                        summary: Some("overview".into()),
                        ai_generated: true,
                    },
                    CatalogChapter {
                        id: "chapter-01".into(),
                        title: "Kapitel 2: Photosynthese".into(),
                        pages: "2-4".into(),
                        summary: Some("Photosynthese".into()),
                        ai_generated: true,
                    },
                    CatalogChapter {
                        id: "chapter-02".into(),
                        title: "2.1 Übungen".into(),
                        pages: "3".into(),
                        summary: None,
                        ai_generated: false,
                    },
                ],
            },
            CatalogBook {
                slug: "chem".into(),
                title: "Chemie 7".into(),
                subject: "chemistry".into(),
                grade: Some(7),
                language: "de".into(),
                chapters: vec![CatalogChapter {
                    id: "chapter-01".into(),
                    title: "Kapitel 5: Photosynthese".into(),
                    pages: "9-10".into(),
                    summary: Some("Chemie der Photosynthese".into()),
                    ai_generated: true,
                }],
            },
        ];

        let catalog = build(books);
        assert_eq!(catalog.books.len(), 2);
        assert_eq!(catalog.topics.len(), 1);
        assert_eq!(catalog.topics[0].name, "Photosynthese");
        assert_eq!(catalog.topics[0].books.len(), 2);
        assert!(render_markdown(&catalog).contains("## Topics"));
        assert!(render_markdown(&catalog).contains("### Photosynthese"));
    }
}
