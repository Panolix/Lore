//! Explicitly ignored, synthetic-only scaling probe. No model or app config.
//! Run with LORE_PROFILE_DIR pointing at a new/empty directory to keep evidence.
use std::time::{Duration, Instant};

use lore_core::{Book, Chunk, SearchFilters, Store, Vault};

use crate::catalog_worker::{CatalogEvent, CatalogOperation, CatalogWorker};

#[test]
#[ignore = "synthetic scaling probe: creates 100 books, 10,000 chunks and 100 MB of vectors"]
fn profile_synthetic_scale() {
    let temporary = tempfile::tempdir().unwrap();
    let root = std::env::var_os("LORE_PROFILE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| temporary.path().to_path_buf());
    if root.exists() {
        assert!(
            std::fs::read_dir(&root).unwrap().next().is_none(),
            "profile directory must be empty"
        );
    }
    let vault = Vault::open(&root).unwrap();
    let unique_topics = std::env::var_os("LORE_PROFILE_UNIQUE_TOPICS").is_some();
    let store = Store::open(vault.db_path()).unwrap();
    let shared = [
        "Fractions",
        "Decimals",
        "Plants",
        "Human Anatomy",
        "World History",
        "Electric Circuits",
        "Geometry",
        "Chemical Reactions",
        "Weather",
        "Literature",
    ];
    let dim = 2560usize;
    for book_index in 0..100 {
        let slug = format!("synthetic-{book_index:03}");
        let mut book = Book::new(
            &slug,
            format!("Synthetic book {book_index:03}"),
            None,
            "synthetic",
            Some(6),
            "en",
            lore_core::content_hash(&slug),
        );
        book.page_count = 100;
        let id = store.upsert_book(&book).unwrap();
        let chapters = (0..10)
            .map(|index| {
                if unique_topics {
                    format!(
                        "Topic {}",
                        &lore_core::content_hash(&format!("{slug}/{index}"))[..16]
                    )
                } else {
                    shared[index].to_string()
                }
            })
            .collect::<Vec<_>>();
        let chunks = (0..100)
            .map(|index| {
                let text = format!(
                    "Fractions synthetic passage {slug}/{index}. {}",
                    "Sample teaching text. ".repeat(40)
                );
                Chunk {
                    chunk_id: format!("{slug}-{index:03}"),
                    chapter: Some(chapters[index / 10].clone()),
                    section: None,
                    pages: (index + 1).to_string(),
                    kind: "explanation".into(),
                    tokens: 200,
                    text_hash: lore_core::content_hash(&text),
                    text,
                    printed_pages: None,
                    exercise_label: None,
                    solution_unit_id: None,
                    pipeline_version: "synthetic-profile".into(),
                    block_ids: Vec::new(),
                }
            })
            .collect::<Vec<_>>();
        store.replace_chunks(id, &chunks).unwrap();
        let vectors = chunks
            .iter()
            .enumerate()
            .map(|(index, chunk)| {
                let mut vector = vec![0.0; dim];
                vector[0] = (book_index * 100 + index + 1) as f32 / 10_000.0;
                vector[1] = 1.0;
                (chunk.chunk_id.clone(), chunk.text_hash.clone(), vector)
            })
            .collect::<Vec<_>>();
        store
            .replace_embeddings(id, "profile-embedding", dim as u32, &vectors)
            .unwrap();
        let saved = store.get_book(id).unwrap().unwrap();
        lore_core::write_book_file(&vault.book_dir(&slug), &saved, "synthetic-profile").unwrap();
        lore_core::chunk::write_chunks(&vault.book_dir(&slug).join("chunks.jsonl"), &chunks)
            .unwrap();
    }
    drop(store);

    let store = Store::open_read_only(vault.db_path()).unwrap();
    let filters = SearchFilters::default();
    let mut query_vector = vec![0.0; dim];
    query_vector[0] = 1.0;
    let mut keyword_ms = Vec::new();
    let mut hybrid_ms = Vec::new();
    for _ in 0..3 {
        let start = Instant::now();
        assert_eq!(store.search("Fractions", &filters, 20).unwrap().len(), 20);
        keyword_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        let start = Instant::now();
        assert_eq!(
            store
                .search_hybrid(
                    "Fractions",
                    &filters,
                    20,
                    "profile-embedding",
                    Some(&query_vector)
                )
                .unwrap()
                .len(),
            20
        );
        hybrid_ms.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    drop(store);
    let mut worker = CatalogWorker::new(egui::Context::default());
    let start = Instant::now();
    let id = worker
        .submit(vault.clone(), CatalogOperation::Build)
        .unwrap();
    let catalog = loop {
        if let Some(CatalogEvent::Finished {
            id: completed,
            result,
            ..
        }) = worker.poll()
        {
            assert_eq!(completed, id);
            break result.unwrap().catalog.unwrap();
        }
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "catalog profile timed out"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    let catalog_ms = start.elapsed().as_secs_f64() * 1000.0;
    let rebuild = Instant::now();
    let id = worker
        .submit(vault.clone(), CatalogOperation::Build)
        .unwrap();
    loop {
        if let Some(CatalogEvent::Finished {
            id: completed,
            result,
            ..
        }) = worker.poll()
        {
            assert_eq!(completed, id);
            assert_eq!(
                result.unwrap().catalog.unwrap().topics.len(),
                catalog.topics.len()
            );
            break;
        }
        assert!(
            rebuild.elapsed() < Duration::from_secs(180),
            "catalog rebuild timed out"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let rebuild_ms = rebuild.elapsed().as_secs_f64() * 1000.0;
    let peak_working_set_bytes = if cfg!(target_os = "windows") {
        std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id()),
            ])
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|text| text.trim().parse::<u64>().ok())
    } else {
        None
    };
    let report = serde_json::json!({
        "root": root, "books": 100, "chunks": 10_000, "vector_dim": dim,
        "topics": catalog.topics.len(), "unique_topic_fixture": unique_topics,
        "keyword_ms": keyword_ms, "hybrid_without_model_ms": hybrid_ms,
        "catalog_worker_ms": catalog_ms, "catalog_rebuild_ms": rebuild_ms,
        "peak_working_set_bytes": peak_working_set_bytes,
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "notes": "Warm local files; synthetic vectors; inference/native UI latency excluded; no performance thresholds (180s operational timeout)"
    });
    let json = serde_json::to_string_pretty(&report).unwrap();
    std::fs::write(vault.root().join("profile.json"), &json).unwrap();
    println!("{json}");
}
