//! Embedding a whole material into the vector cache. Shared by `lore embed`
//! and the app's automatic post-ingest step.

use lore_core::{
    Book, CoreError, ModelSpec, Result, Stage, StageStatus, Store, Vault, write_stage_manifest,
};
use lore_infer::{LlamaServer, Router};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy)]
pub struct EmbedOutcome {
    pub chunks: usize,
    pub dim: u32,
}

/// Anything that can turn document texts into vectors: a single-model server,
/// or the shared router.
pub trait EmbeddingClient {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>>;
}

/// A single-model server plus the catalog document prefix for its model.
pub struct LlamaServerEmbedding<'a> {
    pub server: &'a LlamaServer,
    pub document_prefix: &'a str,
}

impl EmbeddingClient for LlamaServerEmbedding<'_> {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        self.server
            .embed_documents_with_prefix(texts, self.document_prefix)
            .map_err(|error| CoreError::msg(error.to_string()))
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
    embed_book_with_cancel(server, store, vault, book, model_id, None, progress)
}

/// Same as [`embed_book`], but stops between batches when `cancel` is set.
pub fn embed_book_with_cancel<C: EmbeddingClient + ?Sized>(
    server: &C,
    store: &Store,
    vault: &Vault,
    book: &Book,
    model_id: &str,
    cancel: Option<&AtomicBool>,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<EmbedOutcome> {
    if cancelled(cancel) {
        return Err(CoreError::msg("Canceled by user"));
    }
    let _guard = vault.lock_material_write(&book.slug)?;
    let chunks = store.chunks(book.id)?;
    if chunks.is_empty() {
        return Ok(EmbedOutcome { chunks: 0, dim: 0 });
    }

    let mut existing = store.book_embeddings_map(book.id, model_id)?;
    let existing_count = existing.len();
    let mut inputs = Vec::with_capacity(chunks.len());
    let expected_dim = existing
        .values()
        .find_map(|stored| (!stored.vector.is_empty()).then_some(stored.vector.len()));

    let mut vectors: Vec<Option<(String, String, Vec<f32>)>> = Vec::with_capacity(chunks.len());
    let mut missing_indices = Vec::new();
    let mut reused = 0usize;

    for (idx, chunk) in chunks.iter().enumerate() {
        let context =
            lore_core::embedding_context(chunk.chapter.as_deref(), chunk.section.as_deref());
        inputs.push(lore_core::embedding_input_hash(
            &book.title,
            &context,
            &chunk.text,
        ));
        if !chunk.text_hash.is_empty()
            && let Some(stored) = existing.remove(&chunk.chunk_id)
            && stored.text_hash == chunk.text_hash
            && stored.input_hash == inputs[idx]
            && !stored.vector.is_empty()
            && expected_dim.is_none_or(|dim| stored.vector.len() == dim)
        {
            vectors.push(Some((
                chunk.chunk_id.clone(),
                chunk.text_hash.clone(),
                stored.vector,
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
            if cancelled(cancel) {
                return Err(CoreError::msg("Canceled by user"));
            }
            let texts: Vec<String> = batch_indices
                .iter()
                .map(|&idx| {
                    let chunk = &chunks[idx];
                    let context = lore_core::embedding_context(
                        chunk.chapter.as_deref(),
                        chunk.section.as_deref(),
                    );
                    lore_core::embedding_input(&book.title, &context, &chunk.text)
                })
                .collect();

            let embeddings = server.embed_documents(&texts)?;
            if cancelled(cancel) {
                return Err(CoreError::msg("Canceled by user"));
            }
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

    if cancelled(cancel) {
        return Err(CoreError::msg("Canceled by user"));
    }

    let count = if missing_indices.is_empty() && existing_count == finalized.len() {
        progress(1.0, &format!("{reused}/{} chunks up to date", chunks.len()));
        finalized.len()
    } else {
        store.replace_embeddings_checked(book.id, model_id, dim, &finalized, Some(&inputs))?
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

fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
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
    fn embedding_cancel_returns_before_calling_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new("b", "Book", None, "English", Some(7), "en", "sha");
        let book_id = store.upsert_book(&book).unwrap();
        let stored = store.get_book(book_id).unwrap().unwrap();
        let chunk = Chunk {
            chunk_id: "c1".into(),
            chapter: Some("Ch 1".into()),
            section: None,
            pages: "1".into(),
            kind: "explanation".into(),
            tokens: 5,
            text_hash: content_hash("passage"),
            text: "passage".into(),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: "test".into(),
            block_ids: Vec::new(),
        };
        store.replace_chunks(book_id, &[chunk]).unwrap();

        let embedder = FakeEmbedder {
            calls: std::cell::RefCell::new(Vec::new()),
        };
        let cancel = AtomicBool::new(true);
        let error = embed_book_with_cancel(
            &embedder,
            &store,
            &vault,
            &stored,
            "m1",
            Some(&cancel),
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(error.to_string().contains("Canceled by user"));
        assert!(embedder.calls.borrow().is_empty());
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
        assert_eq!(saved["c1"].vector, vec![9.0, 8.0, 7.0]);
        assert_eq!(saved["c2"].vector, vec![1.0, 2.0, 3.0]);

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

    #[test]
    fn embedding_freshness_covers_title_effective_context_and_text() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new("b", "Book", None, "English", Some(7), "en", "sha");
        let book_id = store.upsert_book(&book).unwrap();
        let make_chunk = |id: &str, chapter: &str, section: Option<&str>, text: &str| Chunk {
            chunk_id: id.into(),
            chapter: Some(chapter.into()),
            section: section.map(str::to_string),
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
        let mut c1 = make_chunk("c1", "Chapter 1", Some("Unit A"), "First passage");
        let mut c2 = make_chunk("c2", "Chapter 1", Some("Unit A"), "Second passage");
        store
            .replace_chunks(book_id, &[c1.clone(), c2.clone()])
            .unwrap();

        let embed = |store: &Store, vault: &Vault, book: &Book| -> (EmbedOutcome, Vec<String>) {
            let client = FakeEmbedder {
                calls: Default::default(),
            };
            let outcome = embed_book(&client, store, vault, book, "m1", &mut |_, _| {}).unwrap();
            let texts: Vec<String> = client.calls.borrow().iter().flatten().cloned().collect();
            (outcome, texts)
        };

        let book = store.get_book(book_id).unwrap().unwrap();
        let (outcome, texts) = embed(&store, &vault, &book);
        assert_eq!(outcome.chunks, 2);
        assert_eq!(texts.len(), 2);
        assert_eq!(store.model_embedding_count("m1").unwrap(), 2);

        // No change: zero new model calls.
        let (_, texts) = embed(&store, &vault, &book);
        assert!(texts.is_empty());

        // Tags and grades are not part of the embedding input.
        store.set_book_tags(book_id, &["tag".into()]).unwrap();
        store.set_book_grades(book_id, &[8]).unwrap();
        let book = store.get_book(book_id).unwrap().unwrap();
        let (_, texts) = embed(&store, &vault, &book);
        assert!(texts.is_empty());

        // Title changed: every affected passage re-embeds; stale vectors stop
        // counting as current until then.
        let mut renamed = book.clone();
        renamed.title = "Renamed".into();
        store.upsert_book(&renamed).unwrap();
        let book = store.get_book(book_id).unwrap().unwrap();
        assert_eq!(store.model_embedding_count("m1").unwrap(), 0);
        let (outcome, texts) = embed(&store, &vault, &book);
        assert_eq!(outcome.chunks, 2);
        assert_eq!(texts.len(), 2);
        assert!(texts[0].starts_with("Renamed\nChapter 1 — Unit A\nFirst passage"));
        assert!(texts[1].starts_with("Renamed\nChapter 1 — Unit A\nSecond passage"));
        assert_eq!(store.model_embedding_count("m1").unwrap(), 2);

        // Chapter change beneath an unchanged section also changes the input
        // because both chapter and section are embedded as context.
        let mut c1_moved = c1.clone();
        c1_moved.chapter = Some("Chapter 2".into());
        let mut c2_moved = c2.clone();
        c2_moved.chapter = Some("Chapter 2".into());
        store
            .replace_chunks(book_id, &[c1_moved.clone(), c2_moved.clone()])
            .unwrap();
        let (_, texts) = embed(&store, &vault, &book);
        assert_eq!(texts.len(), 2);
        assert!(texts[0].starts_with("Renamed\nChapter 2 — Unit A\nFirst passage"));
        c1 = c1_moved;
        c2 = c2_moved;

        // Effective section changed: affected passages re-embed.
        let mut c1_section = c1.clone();
        c1_section.section = Some("Unit B".into());
        let mut c2_section = c2.clone();
        c2_section.section = Some("Unit B".into());
        store
            .replace_chunks(book_id, &[c1_section.clone(), c2_section.clone()])
            .unwrap();
        let (outcome, texts) = embed(&store, &vault, &book);
        assert_eq!(outcome.chunks, 2);
        assert_eq!(texts.len(), 2);
        assert!(
            texts
                .iter()
                .all(|text| text.contains("\nChapter 2 — Unit B\n"))
        );
        c1 = c1_section;
        c2 = c2_section;

        // Text correction: only the changed passage re-embeds.
        let mut c2_corrected = c2.clone();
        c2_corrected.text = "Second corrected passage".into();
        c2_corrected.text_hash = content_hash(&c2_corrected.text);
        store
            .replace_chunks(book_id, &[c1.clone(), c2_corrected.clone()])
            .unwrap();
        let (outcome, texts) = embed(&store, &vault, &book);
        assert_eq!(outcome.chunks, 2);
        assert_eq!(
            texts,
            vec!["Renamed\nChapter 2 — Unit B\nSecond corrected passage".to_string()]
        );
        let _ = c2_corrected;
    }
}
