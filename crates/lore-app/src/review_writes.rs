//! Vault write helpers shared by the UI thread and the background write worker.
//! They keep the JSON master files and SQLite review flags in sync.

use lore_core::{
    Book, Store, Vault, description_path, read_figures, read_media_descriptions, read_summaries,
    upsert_media_description, write_figures, write_media_descriptions, write_summaries,
};

use crate::app::{ReviewItem, ReviewKind};

fn review_guard(
    vault: &Vault,
    book: &Book,
) -> Result<(lore_core::WriterGuard, lore_core::WriterGuard), String> {
    vault
        .lock_material_write(&book.slug)
        .map_err(|e| e.to_string())
}

pub(crate) fn approve_figure(
    vault: &Vault,
    store: &Store,
    book: &Book,
    figure_id: &str,
) -> Result<(), String> {
    let _guard = review_guard(vault, book)?;
    let path = vault.book_dir(&book.slug).join("figures.json");
    let mut figures = read_figures(&path).map_err(|error| error.to_string())?;
    let Some(figure) = figures
        .iter_mut()
        .find(|figure| figure.figure_id == figure_id)
    else {
        return Err("figure not found".to_string());
    };
    figure.reviewed = true;
    // Master file first: if SQLite/FTS sync fails the rescan can repair it,
    // while the reverse order would make an unapproved caption searchable.
    write_figures(&path, &figures).map_err(|error| error.to_string())?;
    store
        .set_figure_reviewed(figure_id, true)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub(crate) fn save_figure_text(
    vault: &Vault,
    store: &Store,
    book: &Book,
    figure_id: &str,
    text: &str,
) -> Result<(), String> {
    let _guard = review_guard(vault, book)?;
    let path = vault.book_dir(&book.slug).join("figures.json");
    let mut figures = read_figures(&path).map_err(|error| error.to_string())?;
    let Some(figure) = figures
        .iter_mut()
        .find(|figure| figure.figure_id == figure_id)
    else {
        return Err("figure not found".to_string());
    };

    let draft = figure
        .ai_draft
        .clone()
        .or_else(|| figure.caption.clone())
        .unwrap_or_default();
    if let Some(previous) = figure.caption.clone() {
        figure
            .revisions
            .push(lore_core::Revision::now(previous, figure.ai_generated));
    }

    figure.ai_draft = Some(draft.clone());
    figure.caption = Some(text.to_string());
    figure.ai_generated = false;
    figure.reviewed = true;
    write_figures(&path, &figures).map_err(|error| error.to_string())?;
    store
        .set_figure_edit(figure_id, text, &draft)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub(crate) fn restore_figure_draft(
    vault: &Vault,
    store: &Store,
    book: &Book,
    figure_id: &str,
) -> Result<(), String> {
    let _guard = review_guard(vault, book)?;
    let path = vault.book_dir(&book.slug).join("figures.json");
    let mut figures = read_figures(&path).map_err(|error| error.to_string())?;
    let Some(figure) = figures
        .iter_mut()
        .find(|figure| figure.figure_id == figure_id)
    else {
        return Err("figure not found".to_string());
    };
    let Some(draft) = figure.ai_draft.clone() else {
        return Err("no AI draft to restore".to_string());
    };
    if let Some(previous) = figure.caption.clone() {
        figure
            .revisions
            .push(lore_core::Revision::now(previous, figure.ai_generated));
    }
    figure.caption = Some(draft.clone());
    figure.ai_draft = None;
    figure.ai_generated = true;
    figure.reviewed = false;
    write_figures(&path, &figures).map_err(|error| error.to_string())?;
    store
        .restore_figure_draft(figure_id, &draft)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub(crate) fn restore_figure_revision(
    vault: &Vault,
    store: &Store,
    book: &Book,
    figure_id: &str,
    index: usize,
) -> Result<(), String> {
    let _guard = review_guard(vault, book)?;
    let path = vault.book_dir(&book.slug).join("figures.json");
    let mut figures = read_figures(&path).map_err(|error| error.to_string())?;
    let Some(figure) = figures
        .iter_mut()
        .find(|figure| figure.figure_id == figure_id)
    else {
        return Err("figure not found".to_string());
    };
    let Some(previous) = figure.revisions.get(index).cloned() else {
        return Err("revision not found".to_string());
    };
    if let Some(current) = figure.caption.clone() {
        figure
            .revisions
            .push(lore_core::Revision::now(current, figure.ai_generated));
    }
    figure.caption = Some(previous.text.clone());
    figure.ai_generated = previous.ai_generated;
    figure.reviewed = false;
    // `set_figure_caption` clears ai_draft in SQLite; keep JSON identical.
    figure.ai_draft = None;
    write_figures(&path, &figures).map_err(|error| error.to_string())?;
    store
        .set_figure_caption(figure_id, &previous.text, previous.ai_generated)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Approve a summary in the vault, or replace its text and approve it.
pub(crate) fn review_summary_file(
    vault: &Vault,
    book: &Book,
    id: &str,
    text: Option<&str>,
) -> Result<(), String> {
    let _guard = review_guard(vault, book)?;
    let path = vault.book_dir(&book.slug).join("summaries.json");
    let mut rows = read_summaries(&path).map_err(|error| error.to_string())?;
    if !lore_core::apply_review(&mut rows, id, text) {
        return Err("summary not found".to_string());
    }
    write_summaries(&path, &rows).map_err(|error| error.to_string())
}

pub(crate) fn restore_summary_file(vault: &Vault, book: &Book, id: &str) -> Result<(), String> {
    let _guard = review_guard(vault, book)?;
    let path = vault.book_dir(&book.slug).join("summaries.json");
    let mut rows = read_summaries(&path).map_err(|error| error.to_string())?;
    if !lore_core::restore_draft(&mut rows, id) {
        return Err("no AI draft to restore".to_string());
    }
    write_summaries(&path, &rows).map_err(|error| error.to_string())
}

pub(crate) fn restore_summary_revision(
    vault: &Vault,
    book: &Book,
    id: &str,
    index: usize,
) -> Result<(), String> {
    let _guard = review_guard(vault, book)?;
    let path = vault.book_dir(&book.slug).join("summaries.json");
    let mut rows = read_summaries(&path).map_err(|error| error.to_string())?;
    if !lore_core::restore_revision(&mut rows, id, index) {
        return Err("revision not found".to_string());
    }
    write_summaries(&path, &rows).map_err(|error| error.to_string())
}

pub(crate) fn approve_media_description(
    vault: &Vault,
    store: &Store,
    book: &Book,
    media_id: &str,
) -> Result<(), String> {
    set_media_description_reviewed(vault, store, book, media_id, true)
}

fn set_media_description_reviewed(
    vault: &Vault,
    store: &Store,
    book: &Book,
    media_id: &str,
    reviewed: bool,
) -> Result<(), String> {
    let _guard = review_guard(vault, book)?;
    let path = description_path(&vault.book_dir(&book.slug));
    let original = read_media_descriptions(&path).map_err(|error| error.to_string())?;
    let mut rows = original.clone();
    let index = rows
        .iter()
        .position(|row| row.media_id == media_id)
        .ok_or_else(|| "media description not found".to_string())?;
    let mut row = rows[index].clone();
    row.reviewed = reviewed;
    upsert_media_description(&mut rows, row).map_err(|error| error.to_string())?;
    write_media_descriptions(&path, &rows).map_err(|error| error.to_string())?;
    if let Err(error) = store.sync_media_fts(book.id, &rows) {
        let _ = write_media_descriptions(&path, &original);
        return Err(error.to_string());
    }
    Ok(())
}

pub(crate) fn save_media_description(
    vault: &Vault,
    store: &Store,
    book: &Book,
    media_id: &str,
    text: &str,
) -> Result<(), String> {
    let _guard = review_guard(vault, book)?;
    let path = description_path(&vault.book_dir(&book.slug));
    let original = read_media_descriptions(&path).map_err(|error| error.to_string())?;
    let mut rows = original.clone();
    let index = rows
        .iter()
        .position(|row| row.media_id == media_id)
        .ok_or_else(|| "media description not found".to_string())?;
    let mut row = rows[index].clone();
    let draft = row
        .ai_draft
        .clone()
        .or_else(|| row.ai_generated.then(|| row.text.clone()));
    if !row.text.is_empty() && row.text != text {
        row.revisions
            .push(lore_core::Revision::now(row.text.clone(), row.ai_generated));
    }
    row.ai_draft = draft;
    row.text = text.to_string();
    row.ai_generated = false;
    row.reviewed = true;
    upsert_media_description(&mut rows, row).map_err(|error| error.to_string())?;
    write_media_descriptions(&path, &rows).map_err(|error| error.to_string())?;
    if let Err(error) = store.sync_media_fts(book.id, &rows) {
        let _ = write_media_descriptions(&path, &original);
        return Err(error.to_string());
    }
    Ok(())
}

pub(crate) fn restore_media_description(
    vault: &Vault,
    store: &Store,
    book: &Book,
    media_id: &str,
) -> Result<(), String> {
    let _guard = review_guard(vault, book)?;
    let path = description_path(&vault.book_dir(&book.slug));
    let original = read_media_descriptions(&path).map_err(|error| error.to_string())?;
    let mut rows = original.clone();
    let index = rows
        .iter()
        .position(|row| row.media_id == media_id)
        .ok_or_else(|| "media description not found".to_string())?;
    let mut row = rows[index].clone();
    if let Some(draft) = row.ai_draft.clone() {
        if row.text != draft {
            row.revisions
                .push(lore_core::Revision::now(row.text.clone(), row.ai_generated));
        }
        row.text = draft;
        row.ai_generated = true;
        row.ai_draft = None;
    }
    row.reviewed = false;
    rows[index] = row;
    let restored = rows[index].clone();
    upsert_media_description(&mut rows, restored).map_err(|error| error.to_string())?;
    write_media_descriptions(&path, &rows).map_err(|error| error.to_string())?;
    if let Err(error) = store.sync_media_fts(book.id, &rows) {
        let _ = write_media_descriptions(&path, &original);
        return Err(error.to_string());
    }
    Ok(())
}

/// Re-check that the queued review item still matches the file on disk.
pub(crate) fn content_is_current(
    vault: &Vault,
    store: &Store,
    item: &ReviewItem,
) -> Result<bool, String> {
    let Some(book) = store
        .get_book(item.book_id)
        .map_err(|error| error.to_string())?
    else {
        return Ok(false);
    };
    match item.kind {
        ReviewKind::Figure => Ok(
            read_figures(&vault.book_dir(&book.slug).join("figures.json"))
                .map_err(|error| error.to_string())?
                .iter()
                .any(|figure| {
                    figure.figure_id == item.ref_id
                        && !figure.reviewed
                        && figure.caption.as_deref() == Some(item.text.as_str())
                }),
        ),
        ReviewKind::Summary => Ok(read_summaries(
            &vault.book_dir(&book.slug).join("summaries.json"),
        )
        .map_err(|error| error.to_string())?
        .iter()
        .any(|summary| {
            summary.id == item.ref_id && !summary.reviewed && summary.text == item.text
        })),
        ReviewKind::MediaDescription => Ok(read_media_descriptions(&description_path(
            &vault.book_dir(&book.slug),
        ))
        .map_err(|error| error.to_string())?
        .iter()
        .any(|description| {
            description.media_id == item.ref_id
                && !description.reviewed
                && description.text == item.text
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_core::MediaDescription;

    #[test]
    fn media_description_review_actions_update_the_overlay_and_media_fts() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = Book::new("book", "Book", None, "English", Some(9), "en", "sha");
        book.id = store.upsert_book(&book).unwrap();
        std::fs::create_dir_all(vault.book_dir(&book.slug)).unwrap();
        let path = description_path(&vault.book_dir(&book.slug));
        write_media_descriptions(
            &path,
            &[MediaDescription {
                media_id: "page:1".into(),
                text: "draft".into(),
                ai_generated: true,
                reviewed: false,
                model: Some("vision-test".into()),
                ..Default::default()
            }],
        )
        .unwrap();
        let search = |query: &str| {
            store
                .search_media(query, &lore_core::SearchFilters::default(), 5)
                .unwrap()
        };
        assert!(search("draft").is_empty());

        approve_media_description(&vault, &store, &book, "page:1").unwrap();
        assert!(read_media_descriptions(&path).unwrap()[0].reviewed);
        assert_eq!(search("draft").len(), 1);

        save_media_description(&vault, &store, &book, "page:1", "edited caption").unwrap();
        let rows = read_media_descriptions(&path).unwrap();
        assert_eq!(rows[0].text, "edited caption");
        assert!(rows[0].reviewed);
        assert!(!rows[0].ai_generated);
        assert!(search("draft").is_empty());
        assert_eq!(search("edited")[0].media_id, "page:1");

        restore_media_description(&vault, &store, &book, "page:1").unwrap();
        let rows = read_media_descriptions(&path).unwrap();
        assert!(!rows[0].reviewed);
        assert_eq!(rows[0].text, "draft");
        assert!(rows[0].ai_generated);
        assert!(rows[0].ai_draft.is_none());
        assert!(!rows[0].revisions.is_empty());
        assert!(search("edited").is_empty());
    }

    #[test]
    fn edited_figure_caption_is_human_text_and_keeps_the_ai_draft() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = Book::new("book", "Book", None, "English", Some(9), "en", "sha");
        book.id = store.upsert_book(&book).unwrap();
        let book_dir = vault.book_dir(&book.slug);
        std::fs::create_dir_all(&book_dir).unwrap();
        let path = book_dir.join("figures.json");
        let figure = lore_core::FigureRow {
            figure_id: "book-p0001-f01".into(),
            page: 1,
            path: "figures/p0001-f01.png".into(),
            caption: Some("AI draft caption".into()),
            ai_generated: true,
            ..Default::default()
        };
        lore_core::write_figures(&path, std::slice::from_ref(&figure)).unwrap();
        store.replace_figures(book.id, &[figure]).unwrap();

        save_figure_text(&vault, &store, &book, "book-p0001-f01", "Human caption").unwrap();

        let saved = read_figures(&path).unwrap().remove(0);
        assert_eq!(saved.caption.as_deref(), Some("Human caption"));
        assert_eq!(saved.ai_draft.as_deref(), Some("AI draft caption"));
        assert!(!saved.ai_generated);
        assert!(saved.reviewed);
        let stored = store.figures(book.id).unwrap().remove(0);
        assert_eq!(stored.caption.as_deref(), Some("Human caption"));
        assert_eq!(stored.ai_draft.as_deref(), Some("AI draft caption"));
        assert!(!stored.ai_generated);
        assert!(stored.reviewed);
    }

    #[test]
    fn figure_review_record_survives_reextraction_rescan_export_and_import() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let mut book = Book::new("demo", "Demo", None, "History", Some(9), "de", "sha");
        book.id = store.upsert_book(&book).unwrap();
        let book_dir = vault.book_dir(&book.slug);
        lore_core::write_book_file(&book_dir, &book, "test").unwrap();

        // ingesting produced one figure with an AI caption.
        let figure = lore_core::FigureRow {
            figure_id: "demo-p0004-f01".into(),
            page: 4,
            path: "figures/p0004-f01.png".into(),
            width: 400,
            height: 300,
            caption: Some("AI caption".into()),
            ai_generated: true,
            reviewed: false,
            provenance: lore_core::media::SourceProvenance {
                source_ref: Some("#/pictures/0".into()),
                caption_refs: vec!["#/texts/4".into()],
                bbox: Some(vec![10.0, 20.0, 210.0, 170.0]),
                xref: Some(12),
                ..Default::default()
            },
            ..Default::default()
        };
        lore_core::write_figures(
            &book_dir.join("figures.json"),
            std::slice::from_ref(&figure),
        )
        .unwrap();
        store.replace_figures(book.id, &[figure]).unwrap();

        // caption -> human edit -> approve.
        save_figure_text(&vault, &store, &book, "demo-p0004-f01", "Human caption").unwrap();
        approve_figure(&vault, &store, &book, "demo-p0004-f01").unwrap();

        // Re-extraction yields fresh unscoped sidecar output with no review
        // metadata; identical crop geometry makes the match certain.
        let previous = read_figures(&book_dir.join("figures.json")).unwrap();
        let mut fresh = lore_core::FigureRow {
            figure_id: "p0004-f01".into(),
            page: 4,
            path: "figures/p0004-f01.png".into(),
            width: 400,
            height: 300,
            caption: None,
            provenance: lore_core::media::SourceProvenance {
                bbox: Some(vec![10.0, 20.0, 210.0, 170.0]),
                xref: Some(12),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            lore_extract::restore_figure_metadata(
                "demo",
                &previous,
                std::slice::from_mut(&mut fresh)
            ),
            1
        );
        lore_core::write_figures(&book_dir.join("figures.json"), std::slice::from_ref(&fresh))
            .unwrap();
        store.replace_figures(book.id, &[fresh]).unwrap();
        lore_core::rescan(&vault, &store).unwrap();

        let assert_figure = |figure: &lore_core::FigureRow| {
            assert_eq!(figure.figure_id, "demo-p0004-f01");
            assert_eq!(figure.caption.as_deref(), Some("Human caption"));
            assert_eq!(figure.ai_draft.as_deref(), Some("AI caption"));
            assert_eq!(figure.revisions.len(), 1);
            assert_eq!(figure.revisions[0].text, "AI caption");
            assert!(figure.revisions[0].ai_generated);
            assert!(!figure.ai_generated);
            assert!(figure.reviewed);
            assert_eq!(
                figure.provenance.source_ref.as_deref(),
                Some("#/pictures/0")
            );
            assert_eq!(figure.provenance.caption_refs, vec!["#/texts/4"]);
            assert_eq!(figure.provenance.bbox, Some(vec![10.0, 20.0, 210.0, 170.0]));
            assert_eq!(figure.provenance.xref, Some(12));
        };
        assert_figure(&read_figures(&book_dir.join("figures.json")).unwrap()[0]);
        assert_figure(&store.figures(book.id).unwrap()[0]);

        // export -> import preserves the complete review record.
        let bundle = dir.path().join("bundle");
        lore_core::export(&vault, &store, &lore_core::ExportOptions::new(&bundle)).unwrap();
        let vault2 = Vault::open(dir.path().join("vault2")).unwrap();
        let store2 = Store::open(vault2.db_path()).unwrap();
        lore_core::import(&bundle, &vault2, &store2, false).unwrap();
        let imported = store2.find_by_slug("demo").unwrap().unwrap();
        assert_figure(
            &lore_core::read_figures(&vault2.book_dir("demo").join("figures.json")).unwrap()[0],
        );
        assert_figure(&store2.figures(imported.id).unwrap()[0]);
    }
}
