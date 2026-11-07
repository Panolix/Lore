//! Embedding a whole material into the vector cache. Shared by `lore embed`
//! and the app's automatic post-ingest step.

use lore_core::{Book, CoreError, Result, Stage, StageStatus, Store, Vault, write_stage_manifest};
use lore_infer::LlamaServer;

pub struct EmbedOutcome {
    pub chunks: usize,
    pub dim: u32,
}

/// Embed every chunk of one book and replace its vectors. The caller is
/// responsible for starting the server and marking the stage running.
pub fn embed_book(
    server: &LlamaServer,
    store: &Store,
    vault: &Vault,
    book: &Book,
    model_id: &str,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<EmbedOutcome> {
    let chunks = store.chunks(book.id)?;
    if chunks.is_empty() {
        return Ok(EmbedOutcome { chunks: 0, dim: 0 });
    }

    let batch_size = 8;
    let mut vectors = Vec::with_capacity(chunks.len());
    let total_batches = chunks.len().div_ceil(batch_size);

    for (index, batch) in chunks.chunks(batch_size).enumerate() {
        let texts: Vec<String> = batch
            .iter()
            .map(|chunk| {
                let context = chunk
                    .section
                    .as_deref()
                    .or(chunk.chapter.as_deref())
                    .unwrap_or("");
                format!("{}\n{}\n{}", book.title, context, chunk.text)
            })
            .collect();

        let embeddings = server
            .embed_documents(&texts)
            .map_err(|error| CoreError::msg(error.to_string()))?;
        if embeddings.len() != batch.len() {
            return Err(CoreError::msg("embedding count mismatch"));
        }
        for (chunk, vector) in batch.iter().zip(embeddings) {
            vectors.push((chunk.chunk_id.clone(), vector));
        }

        progress(
            (index + 1) as f32 / total_batches as f32,
            &format!(
                "embedding {}/{} chunks",
                ((index + 1) * batch_size).min(chunks.len()),
                chunks.len()
            ),
        );
    }

    let dim = vectors.first().map(|(_, vector)| vector.len()).unwrap_or(0) as u32;
    if dim == 0 {
        return Err(CoreError::msg("model returned empty embeddings"));
    }

    let count = store.replace_embeddings(book.id, model_id, dim, &vectors)?;
    store.finish_stage(
        book.id,
        Stage::Embed,
        StageStatus::Done,
        Some(&format!("{count} passages indexed")),
        Some(model_id),
    )?;
    store.set_book_status(book.id, lore_core::BookStatus::Ready)?;
    write_stage_manifest(store, book.id, &vault.book_dir(&book.slug));

    Ok(EmbedOutcome { chunks: count, dim })
}
