//! Chapter and section summaries.
//!
//! Summaries are derived, so they live in `summaries.json` next to the book and
//! are rebuilt on demand. Grouping is deterministic; only the text is written by
//! a model.

use crate::chunk::Chunk;

/// One stored summary. `level` is `chapter` or `section`; `parent` links a
/// section to its chapter so the UI can render the hierarchy.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct SummaryRow {
    pub id: String,
    pub level: String,
    #[serde(default)]
    pub parent: Option<String>,
    pub title: String,
    pub pages: String,
    pub text: String,
    /// The original AI text, kept when a human edits the summary.
    #[serde(default)]
    pub ai_draft: Option<String>,
    /// Prior versions, newest last.
    #[serde(default)]
    pub revisions: Vec<crate::revision::Revision>,
    #[serde(default)]
    pub ai_generated: bool,
    #[serde(default)]
    pub reviewed: bool,
    #[serde(default)]
    pub model: Option<String>,
    /// Hash of the source text this summary was generated from. A new
    /// extraction can mark the summary stale without guessing.
    #[serde(default)]
    pub source_hash: String,
}

/// A section or chapter before a model turns it into text.
#[derive(Debug, Clone)]
pub struct SummarySource {
    pub id: String,
    pub level: &'static str,
    pub title: String,
    pub pages: String,
    pub text: String,
    /// Chapter title, used to attach this section to a chapter summary.
    pub chapter: Option<String>,
}

/// Group consecutive chunks by chapter and section, preserving reading order.
///
/// A section that appears again after another section becomes a new group; that
/// matches how a book is read and keeps stable, order-based ids.
pub fn section_sources(chunks: &[Chunk]) -> Vec<SummarySource> {
    struct Group {
        chapter: Option<String>,
        section: Option<String>,
        start_page: String,
        end_page: String,
        text: String,
    }

    let mut groups: Vec<Group> = Vec::new();

    for chunk in chunks {
        let same = groups
            .last()
            .is_some_and(|group| group.chapter == chunk.chapter && group.section == chunk.section);

        if same {
            let group = groups.last_mut().expect("checked above");
            if !group.text.is_empty() {
                group.text.push_str("\n\n");
            }
            group.text.push_str(&chunk.text);
            group.end_page = page_end(&chunk.pages).to_string();
        } else {
            groups.push(Group {
                chapter: chunk.chapter.clone(),
                section: chunk.section.clone(),
                start_page: page_start(&chunk.pages).to_string(),
                end_page: page_end(&chunk.pages).to_string(),
                text: chunk.text.clone(),
            });
        }
    }

    let mut seen_ids: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    groups
        .into_iter()
        .map(|group| {
            let base_id = format!(
                "section-{}",
                &crate::chunk::content_hash(&format!(
                    "{}\n{}\n{}",
                    group.chapter.as_deref().unwrap_or_default(),
                    group.section.as_deref().unwrap_or_default(),
                    group.start_page
                ))[..10]
            );
            let count = seen_ids.entry(base_id.clone()).or_insert(0);
            *count += 1;
            let id = if *count == 1 {
                base_id
            } else {
                format!("{base_id}-{count}")
            };
            SummarySource {
                id,
                level: "section",
                title: group
                    .section
                    .as_deref()
                    .or(group.chapter.as_deref())
                    .unwrap_or("Book overview")
                    .to_string(),
                pages: pages_label(&group.start_page, &group.end_page),
                text: group.text,
                chapter: group.chapter,
            }
        })
        .collect()
}

/// Group section summaries into one chapter summary per chapter, in order.
///
/// Sections without a chapter are left out; they still get their own summary.
pub fn chapter_sources(
    sections: &[SummarySource],
    section_rows: &[SummaryRow],
) -> Vec<SummarySource> {
    struct Group {
        chapter: String,
        start_page: String,
        end_page: String,
        text: String,
    }

    let mut groups: Vec<Group> = Vec::new();

    for (source, row) in sections.iter().zip(section_rows) {
        let Some(chapter) = &source.chapter else {
            continue;
        };

        let same = groups.last().is_some_and(|group| group.chapter == *chapter);

        if same {
            let group = groups.last_mut().expect("checked above");
            if !group.text.is_empty() {
                group.text.push('\n');
            }
            group
                .text
                .push_str(&format!("{}: {}\n", source.title, row.text));
            group.end_page = source.pages.rsplit('-').next().unwrap_or("").to_string();
        } else {
            groups.push(Group {
                chapter: chapter.clone(),
                start_page: page_start(&source.pages).to_string(),
                end_page: page_end(&source.pages).to_string(),
                text: format!("{}: {}\n", source.title, row.text),
            });
        }
    }

    groups
        .into_iter()
        .map(|group| SummarySource {
            id: format!(
                "chapter-{}",
                &crate::chunk::content_hash(&format!("{}\n{}", group.chapter, group.start_page))
                    [..10]
            ),
            level: "chapter",
            title: group.chapter,
            pages: pages_label(&group.start_page, &group.end_page),
            text: group.text,
            chapter: None,
        })
        .collect()
}

/// Attach each section row to the chapter summary that covers its chapter.
/// Section order is preserved; the first chapter with the same title wins.
pub fn attach_parents(rows: &mut [SummaryRow], chapters: &[SummaryRow], sources: &[SummarySource]) {
    for (row, source) in rows.iter_mut().zip(sources) {
        if let Some(chapter) = &source.chapter {
            row.parent = chapters
                .iter()
                .find(|candidate| candidate.level == "chapter" && &candidate.title == chapter)
                .map(|candidate| candidate.id.clone());
        }
    }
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

/// Mark one summary reviewed, optionally replacing its text.
///
/// Returns `false` when the id is unknown. New AI text starts unreviewed; an
/// edit marks it reviewed because a human touched it.
pub fn apply_review(rows: &mut [SummaryRow], id: &str, text: Option<&str>) -> bool {
    let Some(row) = rows.iter_mut().find(|row| row.id == id) else {
        return false;
    };
    if let Some(text) = text {
        if row.ai_draft.is_none() {
            row.ai_draft = Some(row.text.clone());
        }
        row.revisions.push(crate::revision::Revision::now(
            row.text.clone(),
            row.ai_generated,
        ));
        row.text = text.to_string();
        row.ai_generated = false;
    }
    row.reviewed = true;
    true
}

/// Undo an edit: restore the AI draft and mark the summary unreviewed.
pub fn restore_draft(rows: &mut [SummaryRow], id: &str) -> bool {
    let Some(row) = rows.iter_mut().find(|row| row.id == id) else {
        return false;
    };
    let Some(draft) = row.ai_draft.take() else {
        return false;
    };
    row.revisions.push(crate::revision::Revision::now(
        row.text.clone(),
        row.ai_generated,
    ));
    row.text = draft;
    row.ai_generated = true;
    row.reviewed = false;
    true
}

/// Restore one historical revision by index. The current text becomes a
/// revision itself, so the history is not lost.
pub fn restore_revision(rows: &mut [SummaryRow], id: &str, index: usize) -> bool {
    let Some(row) = rows.iter_mut().find(|row| row.id == id) else {
        return false;
    };
    let Some(previous) = row.revisions.get(index).cloned() else {
        return false;
    };
    row.revisions.push(crate::revision::Revision::now(
        row.text.clone(),
        row.ai_generated,
    ));
    row.text = previous.text;
    row.ai_generated = previous.ai_generated;
    row.reviewed = false;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(chapter: Option<&str>, section: Option<&str>, pages: &str, text: &str) -> Chunk {
        Chunk {
            chunk_id: format!("c-{pages}-{text}"),
            chapter: chapter.map(str::to_string),
            section: section.map(str::to_string),
            pages: pages.to_string(),
            kind: "explanation".into(),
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

    #[test]
    fn groups_consecutive_chunks_and_keeps_page_spans() {
        let chunks = vec![
            chunk(Some("Kapitel 1"), Some("Einführung"), "1", "A"),
            chunk(Some("Kapitel 1"), Some("Einführung"), "2-3", "B"),
            chunk(Some("Kapitel 1"), Some("Übungen"), "4", "C"),
            chunk(Some("Kapitel 2"), Some("Einführung"), "5", "D"),
        ];

        let sources = section_sources(&chunks);

        assert_eq!(sources.len(), 3);
        assert_eq!(sources[0].title, "Einführung");
        assert_eq!(sources[0].pages, "1-3");
        assert_eq!(sources[0].text, "A\n\nB");
        assert_eq!(sources[1].title, "Übungen");
        assert_eq!(sources[1].pages, "4");
        assert_eq!(sources[2].title, "Einführung");
        assert_eq!(sources[2].chapter.as_deref(), Some("Kapitel 2"));
    }

    #[test]
    fn repeated_section_on_same_page_gets_disambiguated_id() {
        let chunks = vec![
            chunk(Some("Kapitel 1"), Some("Übung"), "5", "Erste Übung"),
            chunk(Some("Kapitel 1"), Some("Text"), "5", "Zwischentext"),
            chunk(Some("Kapitel 1"), Some("Übung"), "5", "Zweite Übung"),
        ];
        let sources = section_sources(&chunks);
        assert_eq!(sources.len(), 3);
        let expected_base = format!(
            "section-{}",
            &crate::chunk::content_hash("Kapitel 1\nÜbung\n5")[..10]
        );
        assert_eq!(sources[0].id, expected_base);
        assert_eq!(sources[2].id, format!("{expected_base}-2"));
    }

    #[test]
    fn chapters_group_section_summaries_and_parents() {
        let sources = section_sources(&[
            chunk(Some("Kapitel 1"), Some("Einführung"), "1", "A"),
            chunk(Some("Kapitel 1"), Some("Übungen"), "2", "B"),
            chunk(Some("Kapitel 2"), Some("Einführung"), "3", "C"),
        ]);

        let section_rows: Vec<SummaryRow> = sources
            .iter()
            .map(|source| SummaryRow {
                id: source.id.clone(),
                level: "section".into(),
                title: source.title.clone(),
                pages: source.pages.clone(),
                text: format!("summary of {}", source.title),
                ai_draft: None,
                revisions: Vec::new(),
                ai_generated: true,
                reviewed: false,
                model: None,
                parent: None,
                source_hash: String::new(),
            })
            .collect();

        let chapters = chapter_sources(&sources, &section_rows);
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "Kapitel 1");
        assert_eq!(chapters[0].pages, "1-2");
        assert!(
            chapters[0]
                .text
                .contains("Einführung: summary of Einführung")
        );

        let chapter_rows: Vec<SummaryRow> = chapters
            .iter()
            .map(|source| SummaryRow {
                id: source.id.clone(),
                level: "chapter".into(),
                title: source.title.clone(),
                pages: source.pages.clone(),
                text: "chapter summary".into(),
                ai_draft: None,
                revisions: Vec::new(),
                ai_generated: true,
                reviewed: false,
                model: None,
                parent: None,
                source_hash: String::new(),
            })
            .collect();

        let mut rows = section_rows;
        attach_parents(&mut rows, &chapter_rows, &sources);
        assert_eq!(rows[0].parent.as_deref(), Some(chapter_rows[0].id.as_str()));
        assert_eq!(rows[1].parent.as_deref(), Some(chapter_rows[0].id.as_str()));
        assert_eq!(rows[2].parent.as_deref(), Some(chapter_rows[1].id.as_str()));
    }

    #[test]
    fn review_marks_and_can_replace_text() {
        let mut rows = vec![SummaryRow {
            id: "chapter-01".into(),
            level: "chapter".into(),
            title: "Kapitel 1".into(),
            pages: "1-4".into(),
            text: "original".into(),
            ai_draft: None,
            revisions: Vec::new(),
            ai_generated: true,
            reviewed: false,
            model: Some("m".into()),
            parent: None,
            source_hash: String::new(),
        }];

        assert!(apply_review(&mut rows, "chapter-01", None));
        assert!(rows[0].reviewed);
        assert_eq!(rows[0].text, "original");

        assert!(apply_review(&mut rows, "chapter-01", Some("edited")));
        assert_eq!(rows[0].text, "edited");
        assert!(
            rows[0].ai_draft.as_deref() == Some("original"),
            "the AI draft is kept for comparison"
        );
        assert_eq!(rows[0].revisions.len(), 1);
        assert_eq!(rows[0].revisions[0].text, "original");
        assert!(rows[0].revisions[0].ai_generated);
        assert!(!rows[0].ai_generated, "a human edit is not AI-generated");
        assert!(rows[0].reviewed);

        assert!(restore_draft(&mut rows, "chapter-01"));
        assert_eq!(rows[0].text, "original");
        assert!(rows[0].ai_draft.is_none());
        assert!(rows[0].ai_generated);
        assert!(!rows[0].reviewed);
        assert_eq!(rows[0].revisions.len(), 2);
        assert!(!rows[0].revisions[1].ai_generated);

        assert!(restore_revision(&mut rows, "chapter-01", 1));
        assert_eq!(rows[0].text, "edited");
        assert!(!rows[0].ai_generated);
        assert!(!rows[0].reviewed);
        assert_eq!(rows[0].revisions.len(), 3);
        assert!(!apply_review(&mut rows, "missing", None));
    }
}
