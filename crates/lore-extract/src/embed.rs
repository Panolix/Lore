//! Embedding a whole material into the vector cache. Shared by `lore embed`
//! and the app's automatic post-ingest step.

use lore_core::{
    Book, CoreError, ModelSpec, Result, Stage, StageStatus, Store, Vault, write_stage_manifest,
};
use lore_infer::{LlamaServer, Router};

pub struct EmbedOutcome {
    pub chunks: usize,
    pub dim: u32,
}

/// Anything that can turn document texts into vectors: a single-model server,
/// or the shared router.
pub trait EmbeddingClient {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>>;
}

impl EmbeddingClient for LlamaServer {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        LlamaServer::embed_documents(self, texts).map_err(|error| CoreError::msg(error.to_string()))
    }
}

/// A router plus the catalog model that should serve the request.
pub struct RouterEmbedding<'a> {
    pub router: &'a Router,
    pub spec: &'a ModelSpec,
}

impl EmbeddingClient for RouterEmbedding<'_> {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        self.router
            .embed(&self.spec.id, texts, &self.spec.server.document_prefix)
            .map_err(|error| CoreError::msg(error.to_string()))
    }
}

/// Embed missing or stale chunks of one book and update its vectors. Unchanged
/// `(chunk_id, text_hash)` vectors for `model_id` are reused without hitting
/// the embedding server.
pub fn embed_book<C: EmbeddingClient + ?Sized>(
    server: &C,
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

    let existing = store.book_embeddings_map(book.id, model_id)?;
    let expected_dim = existing
        .values()
        .find_map(|(_, vec)| (!vec.is_empty()).then_some(vec.len()));

    let mut vectors: Vec<Option<(String, String, Vec<f32>)>> = Vec::with_capacity(chunks.len());
    let mut missing_indices = Vec::new();
    let mut reused = 0usize;

    for (idx, chunk) in chunks.iter().enumerate() {
        if !chunk.text_hash.is_empty()
            && let Some((stored_hash, vector)) = existing.get(&chunk.chunk_id)
            && stored_hash == &chunk.text_hash
            && !vector.is_empty()
            && expected_dim.is_none_or(|dim| vector.len() == dim)
        {
            vectors.push(Some((
                chunk.chunk_id.clone(),
                chunk.text_hash.clone(),
                vector.clone(),
            )));
            reused += 1;
        } else {
            vectors.push(None);
            missing_indices.push(idx);
        }
    }

    let mut dim = expected_dim.unwrap_or(0) as u32;
    if !missing_indices.is_empty() {
        let batch_size = 32;
        let total_batches = missing_indices.len().div_ceil(batch_size);

        for (batch_idx, batch_indices) in missing_indices.chunks(batch_size).enumerate() {
            let texts: Vec<String> = batch_indices
                .iter()
                .map(|&idx| {
                    let chunk = &chunks[idx];
                    let context = chunk
                        .section
                        .as_deref()
                        .or(chunk.chapter.as_deref())
                        .unwrap_or("");
                    format!("{}\n{}\n{}", book.title, context, chunk.text)
                })
                .collect();

            let embeddings = server.embed_documents(&texts)?;
            if embeddings.len() != batch_indices.len() {
                return Err(CoreError::msg("embedding count mismatch"));
            }
            for (&idx, vector) in batch_indices.iter().zip(embeddings) {
                if dim == 0 {
                    dim = vector.len() as u32;
                }
                let chunk = &chunks[idx];
                vectors[idx] = Some((chunk.chunk_id.clone(), chunk.text_hash.clone(), vector));
            }

            let done = reused + ((batch_idx + 1) * batch_size).min(missing_indices.len());
            progress(
                (batch_idx + 1) as f32 / total_batches as f32,
                &format!("embedding {done}/{} chunks", chunks.len()),
            );
        }
    }

    let finalized: Vec<(String, String, Vec<f32>)> = vectors.into_iter().flatten().collect();
    if dim == 0 {
        dim = finalized
            .first()
            .map(|(_, _, vector)| vector.len())
            .unwrap_or(0) as u32;
    }
    if dim == 0 {
        return Err(CoreError::msg("model returned empty embeddings"));
    }

    let count = if missing_indices.is_empty() && existing.len() == finalized.len() {
        progress(1.0, &format!("{reused}/{} chunks up to date", chunks.len()));
        finalized.len()
    } else {
        store.replace_embeddings(book.id, model_id, dim, &finalized)?
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    use lore_core::{Chunk, content_hash};

    struct FakeEmbedder {
        calls: std::cell::RefCell<Vec<Vec<String>>>,
    }

    impl EmbeddingClient for FakeEmbedder {
        fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
            self.calls.borrow_mut().push(texts.to_vec());
            Ok(texts.iter().map(|_| vec![1.0, 2.0, 3.0]).collect())
        }
    }

    #[test]
    fn incremental_embed_reuses_unchanged_text_hashes_and_skips_clean_books() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new("b", "Book", None, "English", Some(7), "en", "sha");
        let book_id = store.upsert_book(&book).unwrap();
        let stored_book = store.get_book(book_id).unwrap().unwrap();

        let make_chunk = |id: &str, text: &str| Chunk {
            chunk_id: id.into(),
            chapter: Some("Ch 1".into()),
            section: None,
            pages: "1".into(),
            kind: "explanation".into(),
            tokens: 5,
            text_hash: content_hash(text),
            text: text.into(),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: "test".into(),
            block_ids: Vec::new(),
        };

        let c1 = make_chunk("c1", "Unchanged passage");
        let c2 = make_chunk("c2", "Original second passage");
        store.replace_chunks(book_id, &[c1.clone(), c2]).unwrap();
        store
            .replace_embeddings(
                book_id,
                "m1",
                3,
                &[(
                    c1.chunk_id.clone(),
                    c1.text_hash.clone(),
                    vec![9.0, 8.0, 7.0],
                )],
            )
            .unwrap();

        let client = FakeEmbedder {
            calls: Default::default(),
        };
        let outcome =
            embed_book(&client, &store, &vault, &stored_book, "m1", &mut |_, _| {}).unwrap();
        assert_eq!(outcome.chunks, 2);
        assert_eq!(outcome.dim, 3);
        // Only the missing chunk c2 was sent to the embedding server.
        assert_eq!(client.calls.borrow().len(), 1);
        assert_eq!(client.calls.borrow()[0].len(), 1);
        assert!(client.calls.borrow()[0][0].contains("Original second passage"));

        let saved = store.book_embeddings_map(book_id, "m1").unwrap();
        assert_eq!(saved["c1"].1, vec![9.0, 8.0, 7.0]);
        assert_eq!(saved["c2"].1, vec![1.0, 2.0, 3.0]);

        // A second run with no chunk changes makes zero server calls.
        let second_client = FakeEmbedder {
            calls: Default::default(),
        };
        let outcome2 = embed_book(
            &second_client,
            &store,
            &vault,
            &stored_book,
            "m1",
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(outcome2.chunks, 2);
        assert!(second_client.calls.borrow().is_empty());
    }
}
