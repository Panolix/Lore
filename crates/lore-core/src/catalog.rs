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
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Catalog {
    pub generated_at: String,
    pub books: Vec<CatalogBook>,
    pub topics: Vec<CatalogTopic>,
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
                });
            }
        }
    }

    topics.sort_by(|a, b| {
        b.books
            .len()
            .cmp(&a.books.len())
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    topics
}

/// Whether two chapter titles refer to the same topic. Exact normalized names,
/// small spelling differences and strong token overlap are accepted.
pub fn same_topic(a: &str, b: &str) -> bool {
    let a = normalize_topic(a);
    let b = normalize_topic(b);

    if a == b {
        return true;
    }
    if a.chars().count() < 4 || b.chars().count() < 4 {
        return false;
    }
    if levenshtein(&a, &b) <= 2 {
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
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, text)?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    std::fs::rename(temp, path)?;
    Ok(())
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
