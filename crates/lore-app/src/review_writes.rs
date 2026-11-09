//! Vault write helpers shared by the UI thread and the background write worker.
//! They keep the JSON master files and SQLite review flags in sync.

use lore_core::{Book, Store, Vault, read_figures, read_summaries, write_figures, write_summaries};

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
    }
}
