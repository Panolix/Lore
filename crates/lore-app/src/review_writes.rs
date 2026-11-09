//! Vault write helpers shared by the UI thread and the background write worker.
//! They keep the JSON master files and SQLite review flags in sync.

use lore_core::{
    Book, Store, Vault, description_path, read_figures, read_media_descriptions, read_summaries,
    set_media_reviewed, upsert_media_description, write_figures, write_media_descriptions,
    write_summaries,
};

use crate::app::{ReviewItem, ReviewKind};

pub(crate) fn approve_figure(
    vault: &Vault,
    store: &Store,
    book: &Book,
    figure_id: &str,
) -> Result<(), String> {
    store
        .set_figure_reviewed(figure_id, true)
        .map_err(|error| error.to_string())?;

    let path = vault.book_dir(&book.slug).join("figures.json");
    let mut figures = read_figures(&path).map_err(|error| error.to_string())?;
    let Some(figure) = figures
        .iter_mut()
        .find(|figure| figure.figure_id == figure_id)
    else {
        return Err("figure not found".to_string());
    };
    figure.reviewed = true;
    write_figures(&path, &figures).map_err(|error| error.to_string())
}

pub(crate) fn save_figure_text(
    vault: &Vault,
    store: &Store,
    book: &Book,
    figure_id: &str,
    text: &str,
) -> Result<(), String> {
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
    store
        .set_figure_edit(figure_id, text, &draft)
        .map_err(|error| error.to_string())?;

    figure.ai_draft = Some(draft);
    figure.caption = Some(text.to_string());
    figure.ai_generated = true;
    figure.reviewed = true;
    write_figures(&path, &figures).map_err(|error| error.to_string())
}

pub(crate) fn restore_figure_draft(
    vault: &Vault,
    store: &Store,
    book: &Book,
    figure_id: &str,
) -> Result<(), String> {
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
    store
        .restore_figure_draft(figure_id, &draft)
        .map_err(|error| error.to_string())?;
    figure.caption = Some(draft);
    figure.ai_draft = None;
    figure.ai_generated = true;
    figure.reviewed = false;
    write_figures(&path, &figures).map_err(|error| error.to_string())
}

pub(crate) fn restore_figure_revision(
    vault: &Vault,
    store: &Store,
    book: &Book,
    figure_id: &str,
    index: usize,
) -> Result<(), String> {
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
    store
        .set_figure_caption(figure_id, &previous.text, previous.ai_generated)
        .map_err(|error| error.to_string())?;
    figure.caption = Some(previous.text);
    figure.ai_generated = previous.ai_generated;
    figure.reviewed = false;
    write_figures(&path, &figures).map_err(|error| error.to_string())
}

/// Approve a summary in the vault, or replace its text and approve it.
pub(crate) fn review_summary_file(
    vault: &Vault,
    book: &Book,
    id: &str,
    text: Option<&str>,
) -> Result<(), String> {
    let path = vault.book_dir(&book.slug).join("summaries.json");
    let mut rows = read_summaries(&path).map_err(|error| error.to_string())?;
    if !lore_core::apply_review(&mut rows, id, text) {
        return Err("summary not found".to_string());
    }
    write_summaries(&path, &rows).map_err(|error| error.to_string())
}

pub(crate) fn restore_summary_file(vault: &Vault, book: &Book, id: &str) -> Result<(), String> {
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
    let path = vault.book_dir(&book.slug).join("summaries.json");
    let mut rows = read_summaries(&path).map_err(|error| error.to_string())?;
    if !lore_core::restore_revision(&mut rows, id, index) {
        return Err("revision not found".to_string());
    }
    write_summaries(&path, &rows).map_err(|error| error.to_string())
}

pub(crate) fn approve_media_description(
    vault: &Vault,
    book: &Book,
    media_id: &str,
) -> Result<(), String> {
    let path = description_path(&vault.book_dir(&book.slug));
    set_media_reviewed(&path, media_id, true)
        .map_err(|error| error.to_string())?
        .then_some(())
        .ok_or_else(|| "media description not found".to_string())
}

pub(crate) fn save_media_description(
    vault: &Vault,
    book: &Book,
    media_id: &str,
    text: &str,
) -> Result<(), String> {
    let path = description_path(&vault.book_dir(&book.slug));
    let mut rows = read_media_descriptions(&path).map_err(|error| error.to_string())?;
    let index = rows
        .iter()
        .position(|row| row.media_id == media_id)
        .ok_or_else(|| "media description not found".to_string())?;
    let mut row = rows[index].clone();
    row.text = text.to_string();
    row.reviewed = true;
    upsert_media_description(&mut rows, row).map_err(|error| error.to_string())?;
    write_media_descriptions(&path, &rows).map_err(|error| error.to_string())
}

pub(crate) fn restore_media_description(
    vault: &Vault,
    book: &Book,
    media_id: &str,
) -> Result<(), String> {
    let path = description_path(&vault.book_dir(&book.slug));
    set_media_reviewed(&path, media_id, false)
        .map_err(|error| error.to_string())?
        .then_some(())
        .ok_or_else(|| "media description not found".to_string())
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
    fn media_description_review_actions_update_the_overlay_only() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let book = Book::new("book", "Book", None, "English", Some(9), "en", "sha");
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

        approve_media_description(&vault, &book, "page:1").unwrap();
        assert!(read_media_descriptions(&path).unwrap()[0].reviewed);

        save_media_description(&vault, &book, "page:1", "edited").unwrap();
        let rows = read_media_descriptions(&path).unwrap();
        assert_eq!(rows[0].text, "edited");
        assert!(rows[0].reviewed);

        restore_media_description(&vault, &book, "page:1").unwrap();
        assert!(!read_media_descriptions(&path).unwrap()[0].reviewed);
    }
}
