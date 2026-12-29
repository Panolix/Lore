use super::*;
use crate::Vault;

#[test]
fn source_file_survives_metadata_edits_and_searches_with_typed_citations() {
    let store = Store::open_in_memory().unwrap();
    let mut book = sample();
    book.source_file = "source.pptx".into();
    let id = store.upsert_book(&book).unwrap();
    store
        .replace_chunks(
            id,
            &[chunk(
                "slide-exercise",
                "Rewrite sentences in the passive",
                "exercise",
            )],
        )
        .unwrap();
    store
        .update_book_meta(id, "Slides", "English", Some(7), "en", "presentation", &[])
        .unwrap();
    assert_eq!(
        store.get_book(id).unwrap().unwrap().source_file,
        "source.pptx"
    );
    let hit = store
        .search("passive", &SearchFilters::default(), 1)
        .unwrap()
        .remove(0);
    assert_eq!(hit.source_location.kind, "slide");
    assert!(hit.source_location.printed_pages.is_none());
}

fn sample() -> Book {
    Book::new(
        "mathe-6",
        "Mathematik 6",
        Some("Klett".into()),
        "mathematics",
        Some(6),
        "de",
        "abc123",
    )
}

fn chunk(id: &str, text: &str, kind: &str) -> Chunk {
    Chunk {
        chunk_id: id.to_string(),
        chapter: Some("Brüche".into()),
        section: Some("Addieren".into()),
        pages: "57-58".to_string(),
        kind: kind.to_string(),
        tokens: 20,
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
fn migration_backfills_multi_grade_titles_without_overwriting_explicit_grades() {
    let store = Store::open_in_memory().unwrap();
    let book = Book::new(
        "entdecken-9-10",
        "Entdecken und Verstehen 9/10",
        None,
        "History",
        Some(9),
        "de",
        "sha",
    );
    let id = store.upsert_book(&book).unwrap();
    // Simulate a row written before the grades column existed.
    store
        .conn
        .execute("UPDATE books SET grades = '' WHERE id = ?1", params![id])
        .unwrap();
    store.backfill_inferred_grades().unwrap();
    let loaded = store.get_book(id).unwrap().unwrap();
    assert_eq!(loaded.grades, vec![9, 10]);
    assert_eq!(loaded.grade, Some(9));

    store.set_book_grades(id, &[12]).unwrap();
    store.backfill_inferred_grades().unwrap();
    assert_eq!(store.get_book(id).unwrap().unwrap().grades, vec![12]);
}

#[test]
fn migration_backfills_only_confident_subjects() {
    let store = Store::open_in_memory().unwrap();
    let english = Book::new(
        "english-g-5",
        "English G Access 5",
        None,
        "",
        Some(5),
        "en",
        "sha",
    );
    let english_id = store.upsert_book(&english).unwrap();
    let unknown = Book::new(
        "entdecken-9-10",
        "Entdecken und Verstehen 9/10",
        None,
        "",
        Some(9),
        "de",
        "sha2",
    );
    let unknown_id = store.upsert_book(&unknown).unwrap();
    store.backfill_inferred_subjects().unwrap();
    assert_eq!(
        store.get_book(english_id).unwrap().unwrap().subject,
        "English"
    );
    assert!(
        store
            .get_book(unknown_id)
            .unwrap()
            .unwrap()
            .subject
            .is_empty()
    );
}

#[test]
fn multi_grade_books_match_each_grade_filter() {
    let store = Store::open_in_memory().unwrap();
    let book = Book::new(
        "entdecken-9-10",
        "Entdecken 9/10",
        None,
        "History",
        Some(9),
        "de",
        "sha",
    )
    .with_grades(vec![9, 10]);
    let id = store.upsert_book(&book).unwrap();
    assert_eq!(store.get_book(id).unwrap().unwrap().grades, vec![9, 10]);
    assert_eq!(
        store.matching_book_ids(None, Some(9), None).unwrap(),
        vec![id]
    );
    assert_eq!(
        store.matching_book_ids(None, Some(10), None).unwrap(),
        vec![id]
    );
    assert!(
        store
            .matching_book_ids(None, Some(8), None)
            .unwrap()
            .is_empty()
    );

    store.set_book_grades(id, &[11, 12]).unwrap();
    assert_eq!(store.get_book(id).unwrap().unwrap().grades, vec![11, 12]);
    assert!(
        store
            .matching_book_ids(None, Some(10), None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.matching_book_ids(None, Some(12), None).unwrap(),
        vec![id]
    );
}

#[test]
fn upsert_is_idempotent_and_keeps_id() {
    let store = Store::open_in_memory().unwrap();
    let first = store.upsert_book(&sample()).unwrap();
    let second = store.upsert_book(&sample()).unwrap();
    assert_eq!(first, second);
    assert_eq!(store.list_books().unwrap().len(), 1);
}

#[test]
fn extractor_roundtrips_and_can_be_cleared() {
    let store = Store::open_in_memory().unwrap();
    let mut book = sample();
    book.extractor = Some(Extractor::Pymupdf);
    let id = store.upsert_book(&book).unwrap();
    assert_eq!(
        store.get_book(id).unwrap().unwrap().extractor,
        book.extractor
    );

    store
        .update_book_meta(id, "Renamed", "", None, "en", "book", &[])
        .unwrap();
    assert_eq!(
        store
            .find_by_sha(&book.source_sha256)
            .unwrap()
            .unwrap()
            .extractor,
        book.extractor
    );
    store.set_book_extractor(id, Some(Extractor::Auto)).unwrap();
    assert_eq!(
        store.find_by_slug(&book.slug).unwrap().unwrap().extractor,
        Some(Extractor::Auto)
    );
    let mut updated = store.get_book(id).unwrap().unwrap();
    updated.extractor = None;
    store.upsert_book(&updated).unwrap();
    assert_eq!(store.list_books().unwrap()[0].extractor, None);
}

#[test]
fn old_cache_is_readable_without_migration_then_migrates_on_write() {
    let path = std::env::temp_dir().join(format!(
        "lore-old-cache-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(&SCHEMA.replace("    extractor     TEXT,\n", "").replace(
        "    source_file   TEXT NOT NULL DEFAULT 'source.pdf',\n",
        "",
    ))
    .unwrap();
    conn.execute_batch(
        "ALTER TABLE chunks DROP COLUMN block_ids; ALTER TABLE chunks DROP COLUMN role; ALTER TABLE figures DROP COLUMN provenance;",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO books (slug, title, source_sha256, added_at, updated_at) VALUES ('old', 'Old', 'sha', 'then', 'then')",
        [],
    ).unwrap();
    conn.execute_batch("INSERT INTO chunks (book_id,chunk_id,pages,kind,text,exercise_label) VALUES (1,'old-unit','1','exercise','Original source text','1');
        INSERT INTO figures (book_id,figure_id,page,path) VALUES (1,'old-figure',1,'figures/image.png');").unwrap();
    drop(conn);

    let read_only = Store::open_read_only(&path).unwrap();
    assert!(!read_only.book_extractor);
    assert!(!read_only.book_source_file);
    assert!(!read_only.chunk_block_ids);
    assert!(!read_only.chunk_roles);
    assert!(!read_only.figure_provenance);
    let old_hits = read_only
        .search("Original source", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(old_hits.len(), 1);
    assert_eq!(old_hits[0].role, crate::structure::SectionRole::Main);
    assert!(
        read_only
            .chunk("old-unit")
            .unwrap()
            .unwrap()
            .block_ids
            .is_empty()
    );
    assert!(read_only.chunks(1).unwrap()[0].block_ids.is_empty());
    assert!(
        read_only
            .find_unit_by_exercise_label(1, "1", Some("exercise"))
            .unwrap()
            .unwrap()
            .block_ids
            .is_empty()
    );
    assert!(
        read_only.figures(1).unwrap()[0]
            .provenance
            .source_ref
            .is_none()
    );
    assert!(
        read_only
            .find_figure("old-figure")
            .unwrap()
            .unwrap()
            .0
            .provenance
            .source_ref
            .is_none()
    );
    assert!(
        read_only
            .conn
            .prepare("SELECT block_ids FROM chunks")
            .is_err()
    );
    assert_eq!(read_only.list_books().unwrap()[0].source_file, "source.pdf");
    assert_eq!(read_only.list_books().unwrap()[0].extractor, None);
    assert_eq!(read_only.find_by_slug("old").unwrap().unwrap().title, "Old");
    drop(read_only);

    let store = Store::open(&path).unwrap();
    assert!(store.chunk_roles);
    let book = store.find_by_slug("old").unwrap().unwrap();
    let mut unit = store.chunk("old-unit").unwrap().unwrap();
    unit.block_ids = vec!["source-block".into()];
    store.replace_chunks(book.id, &[unit]).unwrap();
    let mut figure = store.find_figure("old-figure").unwrap().unwrap().0;
    figure.provenance.source_ref = Some("#/pictures/0".into());
    store.replace_figures(book.id, &[figure]).unwrap();
    assert_eq!(book.extractor, None);
    store
        .set_book_extractor(book.id, Some(Extractor::Docling))
        .unwrap();
    drop(store);
    let read_only = Store::open_read_only(&path).unwrap();
    assert_eq!(
        read_only.chunk("old-unit").unwrap().unwrap().block_ids,
        ["source-block"]
    );
    assert_eq!(
        read_only
            .find_figure("old-figure")
            .unwrap()
            .unwrap()
            .0
            .provenance
            .source_ref
            .as_deref(),
        Some("#/pictures/0")
    );
    assert_eq!(
        read_only.list_books().unwrap()[0].extractor,
        Some(Extractor::Docling)
    );
    drop(read_only);
    std::fs::remove_file(path).ok();
}

#[test]
fn material_type_and_tags_roundtrip() {
    let store = Store::open_in_memory().unwrap();
    let book = sample()
        .with_material_type("worksheet")
        .with_tags(vec!["biology".into(), "grade 6".into()]);
    let id = store.upsert_book(&book).unwrap();

    let loaded = store.get_book(id).unwrap().unwrap();
    assert_eq!(loaded.material_type, "worksheet");
    assert_eq!(
        loaded.tags,
        vec!["biology".to_string(), "grade 6".to_string()]
    );

    store
        .update_book_meta(
            id,
            "Bruchrechnung",
            "Mathematics",
            Some(6),
            "de",
            "guide",
            &["fractions".into()],
        )
        .unwrap();
    let loaded = store.get_book(id).unwrap().unwrap();
    assert_eq!(loaded.title, "Bruchrechnung");
    assert_eq!(loaded.material_type, "guide");
    assert_eq!(loaded.tags, vec!["fractions".to_string()]);
}

#[test]
fn extraction_updates_counts() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    store.set_book_extracted(id, 312, 482_001).unwrap();

    let book = store.get_book(id).unwrap().unwrap();
    assert_eq!(book.page_count, 312);
    assert_eq!(book.char_count, 482_001);
    assert_eq!(book.status, BookStatus::Extracted);
}

#[test]
fn stage_lifecycle() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();

    store.begin_stage(id, Stage::Extract).unwrap();
    store
        .finish_stage(
            id,
            Stage::Extract,
            StageStatus::Done,
            Some("312 pages"),
            Some("pymupdf 1.26"),
        )
        .unwrap();

    let stages = store.stages(id).unwrap();
    assert_eq!(stages.len(), 1);
    assert_eq!(stages[0].stage, Stage::Extract);
    assert_eq!(stages[0].status, StageStatus::Done);
    assert_eq!(stages[0].tool.as_deref(), Some("pymupdf 1.26"));
}

#[test]
fn running_work_covers_jobs_and_stage_rows() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    assert!(!store.has_running_work().unwrap());

    let job = store.begin_job(id, "ingest").unwrap();
    assert!(store.has_running_work().unwrap());
    store.end_job(job, "done", None).unwrap();
    assert!(!store.has_running_work().unwrap());

    store.begin_stage(id, Stage::Caption).unwrap();
    assert!(store.has_running_work().unwrap());
    store
        .finish_stage(id, Stage::Caption, StageStatus::Done, None, None)
        .unwrap();
    assert!(!store.has_running_work().unwrap());
}

#[test]
fn fts5_is_available_in_bundled_sqlite() {
    let store = Store::open_in_memory().unwrap();
    assert!(
        store.fts_enabled(),
        "FTS5 should be compiled into bundled SQLite"
    );
}

#[test]
fn search_finds_chunks_and_filters_by_kind() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    store
        .replace_chunks(
            id,
            &[
                chunk(
                    "c1",
                    "Brüche addieren mit gemeinsamem Nenner.",
                    "explanation",
                ),
                chunk("c2", "Übung 4: Addiere die Brüche 1/2 und 1/3.", "exercise"),
            ],
        )
        .unwrap();

    let hits = store
        .search("Brüche", &SearchFilters::default(), 10)
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].book_title, "Mathematik 6");

    let exercises = store
        .search(
            "Brüche",
            &SearchFilters {
                kind: Some("exercise".into()),
                ..Default::default()
            },
            10,
        )
        .unwrap();
    assert_eq!(exercises.len(), 1);
    assert_eq!(exercises[0].kind, "exercise");
}

#[test]
fn search_survives_punctuation() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    store
        .replace_chunks(
            id,
            &[chunk("c1", "Photosynthese in Pflanzen", "explanation")],
        )
        .unwrap();

    let hits = store
        .search("photosynthese?", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(hits.len(), 1);
}

#[test]
fn multi_term_search_prefers_chunks_with_all_terms_and_relaxes_to_any() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    store
        .replace_chunks(
            id,
            &[
                chunk(
                    "both",
                    "Der Welthandel leidet unter Zöllen, die wie ein Aufschlag wirken.",
                    "explanation",
                ),
                chunk(
                    "only",
                    "Der Welthandel wächst seit Jahrzehnten.",
                    "explanation",
                ),
                chunk("zoll", "Zölle wirken auf Preise.", "explanation"),
            ],
        )
        .unwrap();

    // Requiring all content words keeps single-term noise out when a
    // passage contains the complete topic.
    let hits = store
        .search("Welthandel Zölle", &SearchFilters::default(), 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk_id, "both");

    // Stopwords are ignored when meaningful terms remain.
    let natural = store
        .search("Wie wirken die Zölle?", &SearchFilters::default(), 10)
        .unwrap();
    assert_eq!(natural.len(), 2);
    assert!(
        natural
            .iter()
            .all(|hit| hit.text.contains("Zölle") || hit.text.contains("Zöllen"))
    );

    // If no chunk contains every term, partial recall still works.
    let partial = store
        .search("Welthandel Photosynthese", &SearchFilters::default(), 10)
        .unwrap();
    assert!(partial.iter().any(|hit| hit.chunk_id == "only"));
    assert!(partial.iter().all(|hit| hit.text.contains("Welthandel")));
}

#[test]
fn complete_orthographic_matches_outrank_partial_term_matches() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    store
        .replace_chunks(
            id,
            &[
                chunk("partial", "Brücke Brücke", "explanation"),
                chunk(
                    "full",
                    "Straße Brücke weitere Informationen zur deutschen Frage",
                    "explanation",
                ),
                chunk(
                    "maechte-partial",
                    "Die Mächte ringen um Einfluss.",
                    "explanation",
                ),
                chunk(
                    "maechte-full",
                    "Mächte Europas und weitere Informationen",
                    "explanation",
                ),
                chunk(
                    "treaty",
                    "The treaty was signed at Versailles.",
                    "explanation",
                ),
                chunk(
                    "treaties",
                    "The treaties settled the borders after the war.",
                    "explanation",
                ),
            ],
        )
        .unwrap();

    // Exact AND has no hit; the complete orthographic match must beat the
    // partial exact OR match even when the limit is one.
    let hits = store
        .search("Strasse Brücke", &SearchFilters::default(), 1)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk_id, "full");

    // ae/oe/ue spelling variants are tried before any-term relaxation too.
    let hits = store
        .search("Maechte Europa", &SearchFilters::default(), 1)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk_id, "maechte-full");

    // English inflection stems remain available as a last-resort complete
    // match when no exact/orthographic or any-term match exists.
    let hits = store
        .search("treaties Versailles", &SearchFilters::default(), 1)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk_id, "treaty");

    // Exact hits still come first.
    let hits = store
        .search("treaties", &SearchFilters::default(), 1)
        .unwrap();
    assert_eq!(hits[0].chunk_id, "treaties");

    // Genuinely missing terms still fall back to partial recall.
    let hits = store
        .search("treaties Photosynthese", &SearchFilters::default(), 5)
        .unwrap();
    assert!(!hits.is_empty());
    assert!(
        hits.iter()
            .all(|hit| hit.text.contains("treat") || hit.text.contains("Treat"))
    );
}

#[test]
fn mixed_spelling_and_inflection_and_numbered_queries() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    store
        .replace_chunks(
            id,
            &[
                chunk("school", "Die Straße neben der Schule.", "explanation"),
                chunk(
                    "law",
                    "Die Länder haben das Recht der Gesetzgebung.",
                    "explanation",
                ),
                chunk("two", "Unit 2: classes", "exercise"),
                chunk("three", "Unit 3: classes", "exercise"),
            ],
        )
        .unwrap();
    for (q, expected) in [
        ("Strasse Schulen", "school"),
        ("Laender Gesetzgebungen", "law"),
        ("Unit 2 classes", "two"),
    ] {
        let hits = store.search(q, &SearchFilters::default(), 8).unwrap();
        assert_eq!(hits[0].chunk_id, expected, "{q}");
        assert_eq!(hits.len(), 1, "{q}");
    }
}

#[test]
fn grouped_embedding_counts_and_exists_match_scoped_counts() {
    let store = Store::open_in_memory().unwrap();
    let first = store.upsert_book(&sample()).unwrap();
    let mut other_book = sample();
    other_book.slug = "biologie-6".into();
    other_book.title = "Biologie 6".into();
    let second = store.upsert_book(&other_book).unwrap();

    let a1 = chunk("a1", "Der Zoll schützt Stahl.", "explanation");
    let a2 = chunk("a2", "Zölle wirken auf Preise.", "explanation");
    let b1 = chunk("b1", "Photosynthese erzeugt Zucker.", "exercise");
    store
        .replace_chunks(first, &[a1.clone(), a2.clone()])
        .unwrap();
    store
        .replace_chunks(second, std::slice::from_ref(&b1))
        .unwrap();

    store
        .replace_embeddings(
            first,
            "model-a",
            2,
            &[
                (a1.chunk_id.clone(), a1.text_hash.clone(), vec![1.0, 0.0]),
                (a2.chunk_id.clone(), a2.text_hash.clone(), vec![0.0, 1.0]),
            ],
        )
        .unwrap();
    // The second book has one vector, under a different model.
    store
        .replace_embeddings(
            second,
            "model-b",
            2,
            &[(b1.chunk_id.clone(), b1.text_hash.clone(), vec![0.5, 0.5])],
        )
        .unwrap();

    assert_eq!(
        store.model_embedding_counts("model-a").unwrap(),
        [(first, 2)].into_iter().collect()
    );
    assert_eq!(
        store.model_embedding_counts("model-b").unwrap(),
        [(second, 1)].into_iter().collect()
    );
    assert!(
        store
            .model_embedding_counts("model-missing")
            .unwrap()
            .is_empty()
    );

    for model in ["model-a", "model-b", "model-missing"] {
        let grouped = store.model_embedding_counts(model).unwrap();
        for book_id in [first, second] {
            let filters = SearchFilters {
                book_id: Some(book_id),
                ..Default::default()
            };
            let scoped = store.scoped_model_embedding_count(model, &filters).unwrap();
            assert_eq!(grouped.get(&book_id).copied().unwrap_or(0), scoped);
            assert_eq!(
                store
                    .scoped_model_embedding_exists(model, &filters)
                    .unwrap(),
                scoped > 0
            );
        }
    }

    // Kind and empty-set filters behave the same for both APIs.
    let exercise = SearchFilters {
        kind: Some("exercise".into()),
        ..Default::default()
    };
    assert!(
        !store
            .scoped_model_embedding_exists("model-a", &exercise)
            .unwrap()
    );
    assert!(
        store
            .scoped_model_embedding_exists("model-b", &exercise)
            .unwrap()
    );
    assert!(
        !store
            .scoped_model_embedding_exists(
                "model-a",
                &SearchFilters {
                    book_ids: Some(Vec::new()),
                    ..Default::default()
                }
            )
            .unwrap()
    );
}

#[test]
fn browse_chunks_lists_filtered_units_without_a_query() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let other = Book {
        slug: "bio".into(),
        title: "Biologie 6".into(),
        subject: "Biology".into(),
        ..sample()
    };
    let other_id = store.upsert_book(&other).unwrap();
    store
        .replace_chunks(
            id,
            &[
                chunk("c1", "Brüche erklären", "explanation"),
                chunk("c2", "Übung 4: Brüche addieren", "exercise"),
            ],
        )
        .unwrap();
    store
        .replace_chunks(other_id, &[chunk("c3", "Photosynthese", "exercise")])
        .unwrap();

    let all = store.browse_chunks(&SearchFilters::default(), 10).unwrap();
    assert_eq!(all.len(), 3);

    let exercises = store
        .browse_chunks(
            &SearchFilters {
                kind: Some("exercise".into()),
                ..Default::default()
            },
            10,
        )
        .unwrap();
    assert_eq!(exercises.len(), 2);
    assert!(exercises.iter().all(|hit| hit.kind == "exercise"));

    let scoped = store
        .browse_chunks(
            &SearchFilters {
                book_id: Some(id),
                kind: Some("exercise".into()),
                ..Default::default()
            },
            10,
        )
        .unwrap();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].chunk_id, "c2");

    let empty_set = store
        .browse_chunks(
            &SearchFilters {
                book_ids: Some(Vec::new()),
                ..Default::default()
            },
            10,
        )
        .unwrap();
    assert!(empty_set.is_empty());
    assert!(
        store
            .browse_chunks(&SearchFilters::default(), 0)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn stale_vectors_cannot_be_recertified_by_rechunk_or_late_inference() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let mut unit = chunk("before", "Original source text", "explanation");
    store
        .replace_chunks(id, std::slice::from_ref(&unit))
        .unwrap();
    let vectors = [(unit.chunk_id.clone(), unit.text_hash.clone(), vec![1.0])];
    store.replace_embeddings(id, "m", 1, &vectors).unwrap();
    let old_inputs = [store.book_embeddings_map(id, "m").unwrap()["before"]
        .input_hash
        .clone()];
    let mut renamed = sample();
    renamed.title = "Changed during inference".into();
    store.upsert_book(&renamed).unwrap();
    assert!(
        store
            .replace_embeddings_checked(id, "m", 1, &vectors, Some(&old_inputs))
            .is_err()
    );
    assert_eq!(store.embedding_count(id).unwrap(), 1);
    assert_eq!(store.model_embedding_count("m").unwrap(), 0);
    store
        .conn
        .execute("UPDATE embeddings SET input_hash='', text_hash='stale'", [])
        .unwrap();
    store.backfill_embedding_inputs().unwrap();
    unit.chunk_id = "after".into();
    store.replace_chunks(id, &[unit]).unwrap();
    assert_eq!(store.embedding_count(id).unwrap(), 0);
}

#[test]
fn rechunking_preserves_vectors_only_when_the_embedding_input_is_unchanged() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let mut old_a = chunk("old-a", "Der Zoll schützt Stahl.", "explanation");
    old_a.chapter = Some("Kapitel 1".into());
    old_a.section = Some("Außenhandel".into());
    let mut old_b = chunk("old-b", "Ganz anderer Absatz.", "explanation");
    old_b.section = Some("Binnenmarkt".into());
    store.replace_chunks(id, &[old_a, old_b]).unwrap();
    let hash_a = crate::chunk::content_hash("Der Zoll schützt Stahl.");
    let hash_b = crate::chunk::content_hash("Ganz anderer Absatz.");
    store
        .replace_embeddings(
            id,
            "test-model",
            2,
            &[
                ("old-a".into(), hash_a.clone(), vec![1.0, 0.0]),
                ("old-b".into(), hash_b, vec![0.0, 1.0]),
            ],
        )
        .unwrap();

    // Embedding context includes both chapter and section; changing the
    // chapter changes the model input even when the section stays the same.
    let mut moved = chunk("new-a", "Der Zoll schützt Stahl.", "explanation");
    moved.chapter = Some("Kapitel 2".into());
    moved.section = Some("Außenhandel".into());
    store.replace_chunks(id, &[moved]).unwrap();
    let vectors: Vec<(String, String)> = store
        .conn
        .prepare("SELECT chunk_id, text_hash FROM embeddings WHERE book_id = ?1")
        .unwrap()
        .query_map(params![id], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert!(
        vectors.is_empty(),
        "changed chapter must invalidate vector: {vectors:?}"
    );

    // Deleting and re-adding a chunk with exactly the same title/context/text
    // under a new content id still transfers its proven vector.
    let mut same_input = chunk("new-a2", "Der Zoll schützt Stahl.", "explanation");
    same_input.chapter = Some("Kapitel 2".into());
    same_input.section = Some("Außenhandel".into());
    store
        .replace_embeddings(
            id,
            "test-model",
            2,
            &[("new-a".into(), hash_a.clone(), vec![1.0, 0.0])],
        )
        .unwrap();
    // Store a stable vector for the current context, then move its chunk id.
    let mut current = same_input.clone();
    store.replace_chunks(id, &[current.clone()]).unwrap();
    // Ensure the vector matches the current context before renaming.
    store
        .replace_embeddings(
            id,
            "test-model",
            2,
            &[(current.chunk_id.clone(), hash_a.clone(), vec![1.0, 0.0])],
        )
        .unwrap();
    current.chunk_id = "new-a3".into();
    store.replace_chunks(id, &[current]).unwrap();
    let moved_vectors: Vec<String> = store
        .conn
        .prepare("SELECT chunk_id FROM embeddings WHERE book_id = ?1")
        .unwrap()
        .query_map(params![id], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(moved_vectors, vec!["new-a3".to_string()]);

    // Changing the effective section changes the embedding model input, so the
    // old vector must not be silently reused for the new id.
    let mut new_section = chunk("new-b", "Der Zoll schützt Stahl.", "explanation");
    new_section.chapter = Some("Kapitel 2".into());
    new_section.section = Some("Grenzwerte".into());
    store.replace_chunks(id, &[new_section]).unwrap();
    let vectors: Vec<String> = store
        .conn
        .prepare("SELECT chunk_id FROM embeddings WHERE book_id = ?1")
        .unwrap()
        .query_map(params![id], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert!(
        vectors.is_empty(),
        "changed context must invalidate vector: {vectors:?}"
    );
}

#[test]
fn figures_replace_and_count() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let figures = vec![FigureRow {
        figure_id: "p0004-f01".into(),
        page: 4,
        path: "figures/p0004-f01.png".into(),
        width: 400,
        height: 300,
        caption: None,
        ai_draft: None,
        revisions: Vec::new(),
        reviewed: false,
        ai_generated: false,
        provenance: Default::default(),
    }];

    assert_eq!(store.replace_figures(id, &figures).unwrap(), 1);
    assert_eq!(store.figure_count(id).unwrap(), 1);
    assert_eq!(store.figures(id).unwrap()[0].page, 4);

    store
        .set_figure_edit("p0004-f01", "edited", "AI text")
        .unwrap();
    let figure = store.figures(id).unwrap().remove(0);
    assert_eq!(figure.caption.as_deref(), Some("edited"));
    assert_eq!(figure.ai_draft.as_deref(), Some("AI text"));
    assert!(figure.reviewed);
    assert!(!figure.ai_generated);

    store.restore_figure_draft("p0004-f01", "AI text").unwrap();
    let figure = store.figures(id).unwrap().remove(0);
    assert_eq!(figure.caption.as_deref(), Some("AI text"));
    assert!(figure.ai_draft.is_none());
    assert!(!figure.reviewed);
    assert!(figure.ai_generated);
}

#[test]
fn two_books_can_have_a_figure_on_the_same_page() {
    let store = Store::open_in_memory().unwrap();
    let first = store.upsert_book(&sample()).unwrap();

    let mut other = sample();
    other.slug = "bio6".into();
    other.title = "Biologie 6".into();
    other.source_sha256 = "def456".into();
    let second = store.upsert_book(&other).unwrap();

    let mut figure = FigureRow {
        figure_id: "geschichte-7-p0004-f01".into(),
        page: 4,
        path: "figures/p0004-f01.png".into(),
        width: 640,
        height: 480,
        caption: None,
        ai_draft: None,
        revisions: Vec::new(),
        reviewed: false,
        ai_generated: false,
        provenance: Default::default(),
    };
    store.replace_figures(first, &[figure.clone()]).unwrap();

    figure.figure_id = "bio6-p0004-f01".into();
    store.replace_figures(second, &[figure]).unwrap();

    assert_eq!(
        store.figures(first).unwrap()[0].figure_id,
        "geschichte-7-p0004-f01"
    );
    assert_eq!(
        store.figures(second).unwrap()[0].figure_id,
        "bio6-p0004-f01"
    );
}

#[test]
fn deleting_a_book_removes_its_chunks_from_fts() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    store
        .replace_chunks(id, &[chunk("c1", "Brüche addieren", "explanation")])
        .unwrap();

    store.delete_book(id).unwrap();
    let hits = store
        .search("Brüche", &SearchFilters::default(), 10)
        .unwrap();
    assert!(hits.is_empty());
}

#[test]
fn recovery_recomputes_status_from_completed_stages() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();

    store.set_book_status(id, BookStatus::Working).unwrap();
    store.begin_stage(id, Stage::Extract).unwrap();
    store
        .finish_stage(id, Stage::Extract, StageStatus::Done, Some("ok"), None)
        .unwrap();
    // Crash during chunking: the stage is left running.
    store.begin_stage(id, Stage::Chunk).unwrap();

    store.recover_interrupted_jobs().unwrap();

    let book = store.get_book(id).unwrap().unwrap();
    assert_eq!(book.status, BookStatus::Extracted);

    let stages = store.stages(id).unwrap();
    let chunk = stages.iter().find(|run| run.stage == Stage::Chunk).unwrap();
    assert_eq!(chunk.status, StageStatus::Failed);
    assert!(
        chunk
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("interrupted")
    );
}

#[test]
fn recovery_skips_jobs_owned_by_a_live_writer() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    store.set_book_status(id, BookStatus::Working).unwrap();
    store.begin_job(id, "ingest").unwrap();
    store.begin_stage(id, Stage::Extract).unwrap();

    // A live CLI ingest holds the shared writer lock.
    let writer = vault.lock_writer_shared().unwrap();
    assert_eq!(
        recover_interrupted_jobs_for_vault(&vault, &store).unwrap(),
        0
    );
    assert!(store.has_running_work().unwrap());
    assert!(
        store
            .list_books()
            .unwrap()
            .iter()
            .any(|book| book.id == id && book.status == BookStatus::Working)
    );

    // Once the writer is gone (finished or crashed), the same call recovers.
    drop(writer);
    assert_eq!(
        recover_interrupted_jobs_for_vault(&vault, &store).unwrap(),
        1
    );
    assert!(!store.has_running_work().unwrap());
    let book = store.get_book(id).unwrap().unwrap();
    assert_eq!(book.status, BookStatus::Pending);
    let stages = store.stages(id).unwrap();
    assert_eq!(stages[0].status, StageStatus::Failed);
}

#[test]
fn rechunk_preserves_unchanged_embeddings_and_drops_removed_chunks() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let first = chunk("c1", "alpha", "explanation");
    let second = chunk("c2", "beta", "exercise");
    store
        .replace_chunks(id, &[first.clone(), second.clone()])
        .unwrap();
    store
        .replace_embeddings(
            id,
            "test-model",
            2,
            &[
                (
                    first.chunk_id.clone(),
                    first.text_hash.clone(),
                    vec![1.0, 0.0],
                ),
                (
                    second.chunk_id.clone(),
                    second.text_hash.clone(),
                    vec![0.0, 1.0],
                ),
            ],
        )
        .unwrap();
    assert_eq!(
        store
            .embeddings_for_model("test-model", &SearchFilters::default())
            .unwrap()
            .len(),
        2
    );

    // Replacing with the same chunk keeps its vector.
    store
        .replace_chunks(id, std::slice::from_ref(&first))
        .unwrap();
    let remaining = store
        .embeddings_for_model("test-model", &SearchFilters::default())
        .unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].0.chunk_id, first.chunk_id);

    // Removing all chunks drops the remaining vector.
    store.replace_chunks(id, &[]).unwrap();
    assert!(
        store
            .embeddings_for_model("test-model", &SearchFilters::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn embeddings_roundtrip_and_hybrid_search() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    store
        .replace_chunks(
            id,
            &[
                chunk("c1", "alpha", "explanation"),
                chunk("c2", "beta", "exercise"),
            ],
        )
        .unwrap();

    store
        .replace_embeddings(
            id,
            "test-model",
            2,
            &[
                (
                    "c1".to_string(),
                    crate::chunk::content_hash("alpha"),
                    vec![1.0, 0.0],
                ),
                (
                    "c2".to_string(),
                    crate::chunk::content_hash("beta"),
                    vec![0.0, 1.0],
                ),
            ],
        )
        .unwrap();

    assert_eq!(store.embedding_count(id).unwrap(), 2);
    assert_eq!(store.stats().unwrap().embeddings, 2);

    // BM25 finds nothing for "zzz"; the vector finds c2.
    let hits = store
        .search_hybrid(
            "zzz",
            &SearchFilters::default(),
            5,
            "test-model",
            Some(&[0.0, 1.0]),
        )
        .unwrap();
    assert!(hits.iter().any(|hit| hit.chunk_id == "c2"));

    // Both agree on c1 for this query.
    let hits = store
        .search_hybrid(
            "alpha",
            &SearchFilters::default(),
            5,
            "test-model",
            Some(&[1.0, 0.0]),
        )
        .unwrap();
    assert_eq!(hits[0].chunk_id, "c1");

    assert!(
        store
            .replace_embeddings(
                id,
                "test-model",
                3,
                &[("c1".into(), String::new(), vec![1.0, 0.0])]
            )
            .is_err()
    );
}

#[test]
fn hybrid_abstains_without_keyword_support_when_dense_score_is_weak() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let passage = chunk("weak", "unrelated semantic passage", "explanation");
    store
        .replace_chunks(id, std::slice::from_ref(&passage))
        .unwrap();
    store
        .replace_embeddings(
            id,
            "test-model",
            2,
            &[(
                passage.chunk_id.clone(),
                passage.text_hash.clone(),
                vec![1.0, 0.0],
            )],
        )
        .unwrap();

    assert!(
        store
            .search_hybrid(
                "absent",
                &SearchFilters::default(),
                5,
                "test-model",
                Some(&[0.0, 1.0]),
            )
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .search_hybrid(
                "absent",
                &SearchFilters::default(),
                5,
                "test-model",
                Some(&[1.0, 0.0]),
            )
            .unwrap()
            .len(),
        1
    );
}

/// Deliberately materialized reference path for checking streaming semantics.
fn reference_hybrid(
    store: &Store,
    query: &str,
    filters: &SearchFilters,
    limit: usize,
    vector: &[f32],
) -> Vec<SearchHit> {
    let candidates = hybrid_candidate_count(limit);
    let keyword = store.search(query, filters, candidates).unwrap();
    let mut semantic = store
        .embeddings_for_model("reference", filters)
        .unwrap()
        .into_iter()
        .filter(|(_, v)| v.len() == vector.len())
        .map(|(mut hit, v)| {
            let score = cosine(vector, v.iter().copied());
            hit.dense_score = Some(score);
            (score, hit)
        })
        .collect::<Vec<_>>();
    semantic.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.chunk_id.cmp(&b.1.chunk_id))
    });
    semantic.truncate(candidates);
    let keyword_empty = keyword.is_empty();
    fuse_hybrid_results(
        query,
        keyword,
        keyword_empty,
        semantic.into_iter().map(|(_, hit)| hit).collect(),
        limit,
        MIN_HYBRID_DENSE_SIMILARITY,
        false,
    )
    .unwrap()
}

#[test]
fn streaming_hybrid_matches_materialized_reference_with_filters_and_citations() {
    let store = Store::open_in_memory().unwrap();
    let mut ids = Vec::new();
    for book_index in 0..2 {
        let book = Book::new(
            format!("reference-{book_index}"),
            format!("Reference {book_index}"),
            None,
            "math",
            Some(6),
            "en",
            format!("sha-{book_index}"),
        );
        let id = store.upsert_book(&book).unwrap();
        ids.push(id);
        let chunks = (0..120)
            .map(|index| {
                let mut row = chunk(
                    &format!("reference-{book_index}-{index:03}"),
                    if index % 5 == 0 {
                        "needle keyword passage"
                    } else {
                        "semantic passage"
                    },
                    if index % 3 == 0 {
                        "exercise"
                    } else {
                        "explanation"
                    },
                );
                row.printed_pages = Some(format!("{index}"));
                row.exercise_label = (index % 3 == 0).then(|| index.to_string());
                row
            })
            .collect::<Vec<_>>();
        store.replace_chunks(id, &chunks).unwrap();
        let vectors = chunks
            .iter()
            .enumerate()
            .map(|(index, c)| {
                (
                    c.chunk_id.clone(),
                    c.text_hash.clone(),
                    vec![((index * 17) % 113) as f32, (index % 7) as f32, 1.0],
                )
            })
            .collect::<Vec<_>>();
        store
            .replace_embeddings(id, "reference", 3, &vectors)
            .unwrap();
    }
    let filters = [
        SearchFilters::default(),
        SearchFilters {
            book_id: Some(ids[0]),
            kind: None,
            ..Default::default()
        },
        SearchFilters {
            book_id: None,
            kind: Some("exercise".into()),
            ..Default::default()
        },
        SearchFilters {
            book_id: Some(ids[1]),
            kind: Some("explanation".into()),
            ..Default::default()
        },
        SearchFilters {
            book_ids: Some(vec![ids[0], ids[1]]),
            ..Default::default()
        },
        SearchFilters {
            book_ids: Some(vec![]),
            ..Default::default()
        },
    ];
    for filters in filters {
        for limit in [0, 1, 7, 20, 300] {
            for query in ["needle", "nomatch"] {
                let vector = [0.8, 0.2, 0.1];
                let actual = store
                    .search_hybrid(query, &filters, limit, "reference", Some(&vector))
                    .unwrap();
                let expected = reference_hybrid(&store, query, &filters, limit, &vector);
                assert_eq!(
                    serde_json::to_value(&actual).unwrap(),
                    serde_json::to_value(&expected).unwrap()
                );
                assert!(actual.iter().zip(&expected).all(|(a, b)| a.text == b.text));
            }
        }
    }
}

#[test]
fn semantic_ties_have_stable_chunk_id_order_independent_of_insertion_order() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let chunks = (0..40)
        .rev()
        .map(|i| chunk(&format!("unit-{i:03}"), "body", "explanation"))
        .collect::<Vec<_>>();
    store.replace_chunks(id, &chunks).unwrap();
    let vectors = chunks
        .iter()
        .map(|c| (c.chunk_id.clone(), c.text_hash.clone(), vec![1.0, 0.0]))
        .collect::<Vec<_>>();
    store.replace_embeddings(id, "ties", 2, &vectors).unwrap();
    for _ in 0..10 {
        let hits = store
            .search_hybrid(
                "nomatch",
                &SearchFilters::default(),
                5,
                "ties",
                Some(&[1.0, 0.0]),
            )
            .unwrap();
        assert_eq!(
            hits.iter()
                .map(|hit| hit.chunk_id.as_str())
                .collect::<Vec<_>>(),
            ["unit-000", "unit-001", "unit-002", "unit-003", "unit-004"]
        );
    }
}

#[test]
fn multi_material_scope_applies_before_top_k_and_intersects_other_filters() {
    let mut store = Store::open_in_memory().unwrap();
    let mut ids = Vec::new();
    for (i, (subject, kind)) in [
        ("mathematics", "exercise"),
        ("English", "vocabulary"),
        ("geography", "table"),
        ("history", "explanation"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut book = sample();
        book.slug = format!("material-{i}");
        book.subject = subject.into();
        let id = store.upsert_book(&book).unwrap();
        let passage = chunk(&format!("passage-{i}"), "lesson evidence", kind);
        store
            .replace_chunks(id, std::slice::from_ref(&passage))
            .unwrap();
        store
            .replace_embeddings(
                id,
                "scope-test",
                2,
                &[(
                    passage.chunk_id,
                    passage.text_hash,
                    if i == 3 {
                        vec![0.0, 1.0]
                    } else {
                        vec![1.0, 0.0]
                    },
                )],
            )
            .unwrap();
        ids.push(id);
    }
    for fts in [true, false] {
        store.fts = fts;
        let mut filters = SearchFilters {
            book_ids: Some(vec![ids[3]]),
            ..Default::default()
        };
        for hybrid in [false, true] {
            let hits = if hybrid {
                store.search_hybrid("lesson", &filters, 1, "scope-test", Some(&[1.0, 0.0]))
            } else {
                store.search("lesson", &filters, 1)
            }
            .unwrap();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].book_id, ids[3]);
            assert_eq!(hits[0].chunk_id, "passage-3");
        }
        filters.kind = Some("exercise".into());
        assert!(
            store
                .search_hybrid("lesson", &filters, 1, "scope-test", Some(&[1.0, 0.0]))
                .unwrap()
                .is_empty()
        );
        filters.kind = None;
        filters.book_id = Some(ids[0]);
        assert!(store.search("lesson", &filters, 1).unwrap().is_empty());
        filters.book_id = None;
        filters.book_ids = Some(Vec::new());
        assert!(
            store
                .search_hybrid("lesson", &filters, 1, "scope-test", Some(&[1.0, 0.0]))
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn keyword_fallback_always_honors_requested_hybrid_limit() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let chunks = (0..30)
        .map(|i| chunk(&format!("unit-{i}"), "needle", "explanation"))
        .collect::<Vec<_>>();
    store.replace_chunks(id, &chunks).unwrap();
    let vectors = chunks
        .iter()
        .map(|c| (c.chunk_id.clone(), c.text_hash.clone(), vec![1.0, 0.0]))
        .collect::<Vec<_>>();
    store.replace_embeddings(id, "test", 2, &vectors).unwrap();
    for (model, vector) in [
        ("missing", Some(&[1.0, 0.0][..])),
        ("test", None),
        ("test", Some(&[1.0, 0.0, 0.0][..])),
    ] {
        assert_eq!(
            store
                .search_hybrid("needle", &SearchFilters::default(), 3, model, vector)
                .unwrap()
                .len(),
            3
        );
        assert!(
            store
                .search_hybrid("needle", &SearchFilters::default(), 0, model, vector)
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn streaming_scan_skips_stale_wrong_model_and_malformed_vectors_but_keeps_zero_vectors() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let chunks = [
        "positive",
        "zero",
        "dimension",
        "trailing",
        "stale",
        "other-model",
    ]
    .map(|name| chunk(name, "body", "explanation"));
    store.replace_chunks(id, &chunks).unwrap();
    let vectors = chunks
        .iter()
        .map(|c| {
            (
                c.chunk_id.clone(),
                c.text_hash.clone(),
                if c.chunk_id == "zero" {
                    vec![0.0, 0.0]
                } else {
                    vec![1.0, 0.0]
                },
            )
        })
        .collect::<Vec<_>>();
    store.replace_embeddings(id, "test", 2, &vectors).unwrap();
    store
        .conn
        .execute(
            "UPDATE embeddings SET vector = ?1 WHERE chunk_id = 'dimension'",
            params![vector_to_blob(&[1.0, 0.0, 0.0])],
        )
        .unwrap();
    let mut trailing = vector_to_blob(&[1.0, 0.0]);
    trailing.push(0xff);
    store
        .conn
        .execute(
            "UPDATE embeddings SET vector = ?1 WHERE chunk_id = 'trailing'",
            params![trailing],
        )
        .unwrap();
    store
        .conn
        .execute(
            "UPDATE embeddings SET text_hash = 'stale' WHERE chunk_id = 'stale'",
            [],
        )
        .unwrap();
    store
        .conn
        .execute(
            "UPDATE embeddings SET model = 'other' WHERE chunk_id = 'other-model'",
            [],
        )
        .unwrap();
    let hits = store
        .search_hybrid_with_floor(
            "nomatch",
            &SearchFilters::default(),
            20,
            "test",
            Some(&[1.0, 0.0]),
            0.0,
        )
        .unwrap();
    assert_eq!(
        hits.iter()
            .map(|hit| hit.chunk_id.as_str())
            .collect::<Vec<_>>(),
        ["positive", "zero"]
    );
    // With the default floor, the weak zero-similarity tail hit is filtered out.
    let filtered = store
        .search_hybrid(
            "nomatch",
            &SearchFilters::default(),
            20,
            "test",
            Some(&[1.0, 0.0]),
        )
        .unwrap();
    assert_eq!(
        filtered
            .iter()
            .map(|hit| hit.chunk_id.as_str())
            .collect::<Vec<_>>(),
        ["positive"]
    );
    // A zero query has no meaningful dense signal, so the conservative
    // no-keyword gate abstains even though a zero vector is a valid row.
    assert!(
        store
            .search_hybrid(
                "nomatch",
                &SearchFilters::default(),
                20,
                "test",
                Some(&[0.0, 0.0]),
            )
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .search_hybrid("nomatch", &SearchFilters::default(), 20, "test", Some(&[]))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn invalid_blob_type_returns_an_error_without_panicking() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let c = chunk("invalid", "body", "explanation");
    store.replace_chunks(id, std::slice::from_ref(&c)).unwrap();
    store
        .replace_embeddings(id, "test", 2, &[(c.chunk_id, c.text_hash, vec![1.0, 0.0])])
        .unwrap();
    store
        .conn
        .execute("UPDATE embeddings SET vector = 'not a BLOB'", [])
        .unwrap();
    assert!(
        store
            .search_hybrid(
                "nomatch",
                &SearchFilters::default(),
                20,
                "test",
                Some(&[1.0, 0.0])
            )
            .is_err()
    );
}

#[test]
fn adjacent_chunks_and_distinct_chapters_match_full_scan() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let make = |cid: &str, ch: Option<&str>, pg: &str| Chunk {
        chunk_id: cid.into(),
        chapter: ch.map(str::to_string),
        section: None,
        pages: pg.into(),
        kind: "explanation".into(),
        tokens: 5,
        text: format!("text for {cid}"),
        text_hash: crate::chunk::content_hash(&format!("text for {cid}")),
        printed_pages: Some(format!("p{pg}")),
        exercise_label: None,
        solution_unit_id: None,
        pipeline_version: "test".into(),
        block_ids: Vec::new(),
    };
    let chunks = vec![
        make("c0", Some("Alpha"), "1"),
        make("c1", Some("Beta"), "2"),
        make("c2", Some("Alpha"), "3"),
        make("c3", None, "4"),
        make("c4", Some("Gamma"), "5"),
    ];
    store.replace_chunks(id, &chunks).unwrap();

    let mid = store.adjacent_chunks(id, "c2", 2).unwrap().unwrap();
    assert_eq!(
        mid.iter().map(|c| c.chunk_id.as_str()).collect::<Vec<_>>(),
        ["c0", "c1", "c3", "c4"]
    );
    let head = store.adjacent_chunks(id, "c0", 2).unwrap().unwrap();
    assert_eq!(
        head.iter().map(|c| c.chunk_id.as_str()).collect::<Vec<_>>(),
        ["c1", "c2"]
    );
    assert!(store.adjacent_chunks(id, "missing", 2).unwrap().is_none());

    let chapters = store.distinct_chapters(id).unwrap();
    assert_eq!(
        chapters,
        vec![
            ChapterOutline {
                chapter: "Alpha".into(),
                pages: "1".into(),
                printed_pages: Some("p1".into()),
            },
            ChapterOutline {
                chapter: "Beta".into(),
                pages: "2".into(),
                printed_pages: Some("p2".into()),
            },
            ChapterOutline {
                chapter: "Gamma".into(),
                pages: "5".into(),
                printed_pages: Some("p5".into()),
            },
        ]
    );
}

#[test]
fn trigram_fallback_finds_german_compounds_and_media_fts_skips_unreviewed_ai() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let mut c1 = chunk("c1", "Passivbildung und Industrierevolution", "explanation");
    c1.chapter = Some("Ch1".into());
    c1.section = Some("S1".into());
    let mut c2 = chunk("c2", "Weiterführende Übungen zur Revolution", "exercise");
    c2.chapter = Some("Ch1".into());
    c2.section = Some("S1".into());
    let mut c3 = chunk("c3", "Anderes Thema", "explanation");
    c3.chapter = Some("Ch1".into());
    c3.section = Some("S2".into());
    store.replace_chunks(id, &[c1, c2, c3]).unwrap();

    let hits = store
        .search("Passiv", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk_id, "c1");

    assert_eq!(
        store
            .section_neighbors(id, "c1", Some("Ch1"), Some("S1"))
            .unwrap(),
        (None, Some("c2".into()))
    );
    assert_eq!(
        store
            .section_neighbors(id, "c2", Some("Ch1"), Some("S1"))
            .unwrap(),
        (Some("c1".into()), None)
    );

    store
        .replace_figures(
            id,
            &[
                FigureRow {
                    figure_id: "fig-source".into(),
                    page: 2,
                    path: "figures/p0002-f01.png".into(),
                    caption: Some("Karte des Wiener Kongresses 1815".into()),
                    ..Default::default()
                },
                FigureRow {
                    figure_id: "fig-draft".into(),
                    page: 3,
                    path: "figures/p0003-f01.png".into(),
                    caption: Some("Ungeprüfter Kongress Entwurf".into()),
                    ai_generated: true,
                    reviewed: false,
                    ..Default::default()
                },
            ],
        )
        .unwrap();
    store
        .sync_media_fts(
            id,
            &[
                crate::MediaDescription {
                    media_id: "page:5".into(),
                    text: "Politische Karikatur zur Revolution 1848".into(),
                    reviewed: true,
                    ..Default::default()
                },
                crate::MediaDescription {
                    media_id: "page:6".into(),
                    text: "Ungeprüfte Karikatur".into(),
                    ai_generated: true,
                    reviewed: false,
                    ..Default::default()
                },
            ],
        )
        .unwrap();

    let kongress = store
        .search_media("Kongress", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(kongress.len(), 1);
    assert_eq!(kongress[0].media_id, "fig-source");

    let karikatur = store
        .search_media("Karikatur", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(karikatur.len(), 1);
    assert_eq!(karikatur[0].media_id, "page:5");
    assert_eq!(karikatur[0].position, 5);

    // Updating a figure must not drop approved media descriptions from FTS.
    store
        .set_figure_caption("fig-source", "Neue Karte des Kongresses", false)
        .unwrap();
    let karikatur = store
        .search_media("Karikatur", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(karikatur.len(), 1);
    assert_eq!(karikatur[0].media_id, "page:5");

    // Metadata edits and full FTS rebuilds must keep approved overlays.
    store
        .update_book_meta(id, "Renamed", "English", Some(7), "en", "book", &[])
        .unwrap();
    store.rebuild_fts().unwrap();
    let karikatur = store
        .search_media("Karikatur", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(karikatur.len(), 1);
    assert_eq!(karikatur[0].media_id, "page:5");
    assert_eq!(karikatur[0].position, 5);
}

#[test]
fn vector_cache_matches_streaming_search_and_invalidates_on_writes() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("state.sqlite");
    let store = Store::open(&db_path).unwrap();

    let mut b1 = sample();
    b1.slug = "b1".into();
    let id1 = store.upsert_book(&b1).unwrap();
    let mut b2 = sample();
    b2.slug = "b2".into();
    let id2 = store.upsert_book(&b2).unwrap();

    let c1 = chunk("c1", "Unrelated text alpha", "explanation");
    let c2 = chunk("c2", "Unrelated text beta", "exercise");
    let c3 = chunk("c3", "Unrelated text gamma", "explanation");
    store
        .replace_chunks(id1, &[c1.clone(), c2.clone()])
        .unwrap();
    store
        .replace_chunks(id2, std::slice::from_ref(&c3))
        .unwrap();

    // 11 dimensions exercises both the 8-lane SIMD chunk loop and remainder loop.
    let mut v1 = vec![0.0_f32; 11];
    v1[0] = 3.0;
    v1[9] = 4.0;
    let mut v2 = vec![0.0_f32; 11]; // zero vector must score 0.0
    v2[1] = 0.0;
    let mut v3 = vec![0.0_f32; 11];
    v3[0] = 1.0;
    v3[10] = 1.0;

    store
        .replace_embeddings(
            id1,
            "m",
            11,
            &[
                (c1.chunk_id.clone(), c1.text_hash.clone(), v1),
                (c2.chunk_id.clone(), c2.text_hash.clone(), v2),
            ],
        )
        .unwrap();
    store
        .replace_embeddings(
            id2,
            "m",
            11,
            &[(c3.chunk_id.clone(), c3.text_hash.clone(), v3)],
        )
        .unwrap();

    let mut query = vec![0.0_f32; 11];
    query[0] = 1.0;
    query[9] = 1.0;

    let mut cache = VectorCache::default();
    for filters in [
        SearchFilters::default(),
        SearchFilters {
            book_id: Some(id2),
            ..Default::default()
        },
        SearchFilters {
            kind: Some("exercise".into()),
            ..Default::default()
        },
        SearchFilters {
            book_ids: Some(vec![id1]),
            ..Default::default()
        },
        SearchFilters {
            book_ids: Some(vec![]),
            ..Default::default()
        },
    ] {
        let reference = store
            .search_hybrid("nonexistent", &filters, 5, "m", Some(&query))
            .unwrap();
        let cached = store
            .search_hybrid_with_cache(
                &db_path,
                "nonexistent",
                &filters,
                5,
                "m",
                Some(&query),
                &mut cache,
            )
            .unwrap();
        assert_eq!(reference.len(), cached.len());
        for (lhs, rhs) in reference.iter().zip(&cached) {
            assert_eq!(lhs.chunk_id, rhs.chunk_id);
            assert!((lhs.score - rhs.score).abs() < 1e-5);
        }
    }

    // Write a stronger embedding to id2 and verify cache invalidates automatically.
    let mut v3_updated = vec![0.0_f32; 11];
    v3_updated[0] = 10.0;
    v3_updated[9] = 10.0;
    store
        .replace_embeddings(
            id2,
            "m",
            11,
            &[(c3.chunk_id.clone(), c3.text_hash.clone(), v3_updated)],
        )
        .unwrap();
    let after = store
        .search_hybrid_with_cache(
            &db_path,
            "nonexistent",
            &SearchFilters::default(),
            5,
            "m",
            Some(&query),
            &mut cache,
        )
        .unwrap();
    assert_eq!(after[0].chunk_id, "c3");
}

#[test]
fn query_terms_drops_question_noise_and_keeps_unit_numbers() {
    assert_eq!(
        query_terms("How do you form the passive?"),
        vec!["form", "passive"]
    );
    assert_eq!(
        query_terms("What is the final task of Unit 2?"),
        vec!["final", "task", "Unit", "2"]
    );
    assert_eq!(
        query_terms("Unterschied zwischen BRD und DDR"),
        vec!["BRD", "DDR"]
    );
    assert_eq!(
        query_terms("Wie funktioniert eine Karikaturenanalyse?"),
        vec!["Karikaturenanalyse"]
    );
}

#[test]
fn fuse_hybrid_results_filters_weak_semantic_tail_when_keyword_empty() {
    let make = |id: &str, dense: f32| SearchHit {
        chunk_id: id.into(),
        book_id: 1,
        book_slug: "book".into(),
        book_title: "Book".into(),
        chapter: None,
        section: None,
        pages: "1".into(),
        kind: "explanation".into(),
        printed_pages: None,
        exercise_label: None,
        text: "text".into(),
        snippet: "text".into(),
        score: 0.0,
        dense_score: Some(dense),
        role: Default::default(),
        source_file: "source.pdf".into(),
        source_location: crate::SourceFormat::Pdf.location("1", None),
    };
    let semantic = vec![
        make("strong", 0.62),
        make("border", 0.45),
        make("weak", 0.21),
    ];
    let fused = fuse_hybrid_results("", Vec::new(), true, semantic, 10, 0.45, false).unwrap();
    let ids: Vec<&str> = fused.iter().map(|h| h.chunk_id.as_str()).collect();
    assert_eq!(ids, vec!["strong", "border"]);
}

#[test]
fn clean_snippet_breaks_on_word_boundary() {
    let s = clean_snippet("Alpha beta gamma delta epsilon zeta eta", 18);
    assert!(s.ends_with(" …"));
    assert!(!s.contains("del …"));
    assert_eq!(clean_snippet("short text", 20), "short text");
}

#[test]
fn delete_book_cleans_fts_trigram_and_media_indexes() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    let book = Book::new("b", "History", None, "Geschichte", Some(9), "de", "sha1");
    let id = store.upsert_book(&book).unwrap();
    let chunk = Chunk {
        chunk_id: "b-c1".into(),
        chapter: Some("Ch 1".into()),
        section: None,
        pages: "1".into(),
        kind: "explanation".into(),
        tokens: 5,
        text: "Mauerbau Berlin 1961".into(),
        text_hash: "h1".into(),
        printed_pages: Some("1".into()),
        exercise_label: None,
        solution_unit_id: None,
        pipeline_version: "0.4.0".into(),
        block_ids: Vec::new(),
    };
    store.replace_chunks(id, &[chunk]).unwrap();
    store
        .replace_figures(
            id,
            &[FigureRow {
                figure_id: "b-p0001-f01".into(),
                page: 1,
                path: "figures/p0001-f01.png".into(),
                width: 100,
                height: 100,
                caption: Some("Berliner Mauer Foto".into()),
                ai_draft: None,
                revisions: Vec::new(),
                reviewed: false,
                ai_generated: false,
                provenance: Default::default(),
            }],
        )
        .unwrap();
    store.sync_media_fts(id, &[]).unwrap();

    store.delete_book(id).unwrap();
    let fts_count: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM chunks_fts", [], |r| r.get(0))
        .unwrap();
    let tri_count: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM chunks_trigram_fts", [], |r| r.get(0))
        .unwrap();
    let media_count: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM media_fts", [], |r| r.get(0))
        .unwrap();
    assert_eq!((fts_count, tri_count, media_count), (0, 0, 0));
}

#[test]
fn search_media_prefers_all_terms_before_or_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    let book = Book::new("b", "History", None, "Geschichte", Some(9), "de", "sha1");
    let id = store.upsert_book(&book).unwrap();
    store
        .replace_figures(
            id,
            &[
                FigureRow {
                    figure_id: "b-p0001-f01".into(),
                    page: 1,
                    path: "figures/f1.png".into(),
                    width: 100,
                    height: 100,
                    caption: Some("Karikatur zur Berliner Mauer".into()),
                    ai_draft: None,
                    revisions: Vec::new(),
                    reviewed: false,
                    ai_generated: false,
                    provenance: Default::default(),
                },
                FigureRow {
                    figure_id: "b-p0002-f01".into(),
                    page: 2,
                    path: "figures/f2.png".into(),
                    width: 100,
                    height: 100,
                    caption: Some("Karikatur zur Bundestagswahl".into()),
                    ai_draft: None,
                    revisions: Vec::new(),
                    reviewed: false,
                    ai_generated: false,
                    provenance: Default::default(),
                },
            ],
        )
        .unwrap();
    store.sync_media_fts(id, &[]).unwrap();

    let hits = store
        .search_media("Karikatur Mauer", &SearchFilters::default(), 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].media_id, "b-p0001-f01");

    let fallback = store
        .search_media("Karikatur Marsmission", &SearchFilters::default(), 10)
        .unwrap();
    assert_eq!(fallback.len(), 2);
}

#[test]
fn search_media_folds_german_orthography_in_figure_labels() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    let book = Book::new("b", "History", None, "Geschichte", Some(9), "de", "sha1");
    let id = store.upsert_book(&book).unwrap();
    let provenance = |labels: &[&str]| crate::media::SourceProvenance {
        extracted_labels: labels.iter().map(|label| label.to_string()).collect(),
        ..Default::default()
    };
    store
        .replace_figures(
            id,
            &[
                FigureRow {
                    figure_id: "map-oder-neisse".into(),
                    page: 4,
                    path: "figures/f1.png".into(),
                    provenance: provenance(&["Oder-Neiße"]),
                    ..Default::default()
                },
                FigureRow {
                    figure_id: "map-koenigsberg".into(),
                    page: 5,
                    path: "figures/f2.png".into(),
                    provenance: provenance(&["Königsberg"]),
                    ..Default::default()
                },
            ],
        )
        .unwrap();
    store.sync_media_fts(id, &[]).unwrap();

    let oder = store
        .search_media("Oder-Neisse", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(oder.len(), 1);
    assert_eq!(oder[0].media_id, "map-oder-neisse");
    assert_eq!(oder[0].match_source, "figure_label");

    let koenigsberg = store
        .search_media("Koenigsberg", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(koenigsberg.len(), 1);
    assert_eq!(koenigsberg[0].media_id, "map-koenigsberg");
    assert_eq!(koenigsberg[0].match_source, "figure_label");

    // Exact umlaut spelling still matches directly.
    let exact = store
        .search_media("Königsberg", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(exact.len(), 1);
    assert_eq!(exact[0].media_id, "map-koenigsberg");
}

#[test]
fn legacy_embeddings_are_baselined_on_migration_without_dropping_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("state.sqlite");
    let (book_id, chunk_id) = {
        let store = Store::open(&db_path).unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let passage = chunk("c1", "Bestandspassage", "explanation");
        store
            .replace_chunks(id, std::slice::from_ref(&passage))
            .unwrap();
        store
            .replace_embeddings(
                id,
                "m",
                2,
                &[(
                    passage.chunk_id.clone(),
                    passage.text_hash.clone(),
                    vec![1.0, 0.0],
                )],
            )
            .unwrap();
        // Simulate a vector written by a build before input fingerprints existed.
        store
            .conn
            .execute(
                "UPDATE embeddings SET input_hash = '', embed_title = '', embed_context = '' WHERE chunk_id = ?1",
                params![passage.chunk_id],
            )
            .unwrap();
        (id, passage.chunk_id)
    };

    // Reopening migrates: the legacy vector is baselined against its current
    // input instead of being discarded or forcing model work.
    let store = Store::open(&db_path).unwrap();
    let count: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM embeddings
             WHERE model = 'm' AND input_hash != ''
               AND embed_title = 'Mathematik 6' AND embed_context = 'Brüche — Addieren'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(store.model_embedding_count("m").unwrap(), 1);
    let saved = store.book_embeddings_map(book_id, "m").unwrap();
    assert_eq!(saved.len(), 1);
    assert!(!saved[&chunk_id].input_hash.is_empty());
    let hits = store
        .search_semantic("m", &SearchFilters::default(), &[1.0, 0.0], 5)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk_id, chunk_id);

    // A real input change after the baseline invalidates the vector.
    let mut renamed = store.get_book(book_id).unwrap().unwrap();
    renamed.title = "Umbenannt".into();
    store.upsert_book(&renamed).unwrap();
    assert_eq!(store.model_embedding_count("m").unwrap(), 0);
    let hits = store
        .search_semantic("m", &SearchFilters::default(), &[1.0, 0.0], 5)
        .unwrap();
    assert!(hits.is_empty());
}

#[test]
fn fts_indexes_book_tags_and_updates_them_on_tag_changes() {
    let store = Store::open_in_memory().unwrap();
    let mut book = sample();
    book.title = "Geschichtsbuch".into();
    book.tags = vec![];
    let id = store.upsert_book(&book).unwrap();
    let passage = chunk("tagged", "Ein Absatz ohne den Suchbegriff.", "explanation");
    store
        .replace_chunks(id, std::slice::from_ref(&passage))
        .unwrap();
    assert!(
        store
            .search("Weimarer", &SearchFilters::default(), 5)
            .unwrap()
            .is_empty()
    );

    store
        .set_book_tags(id, &["Weimarer Republik".into()])
        .unwrap();
    let by_tag = store
        .search("Weimarer", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(by_tag.len(), 1);
    assert_eq!(by_tag[0].chunk_id, "tagged");
}

#[test]
fn old_fts_schema_stays_readable_and_migrates_on_writable_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite");
    let (book_id, chunk_id) = {
        let store = Store::open(&path).unwrap();
        let id = store.upsert_book(&sample()).unwrap();
        let passage = chunk("legacy-fts", "Ein ganz normaler Absatz.", "explanation");
        store.replace_chunks(id, &[passage]).unwrap();
        (id, "legacy-fts".to_string())
    };

    // Simulate a cache written before tags/exercise_label joined the FTS table.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "DROP TABLE chunks_fts; DROP TABLE chunks_trigram_fts;
             CREATE VIRTUAL TABLE chunks_fts USING fts5(
                 chunk_id UNINDEXED, title, subject, chapter, section, text,
                 tokenize = 'unicode61 remove_diacritics 2');
             INSERT INTO chunks_fts (chunk_id, title, subject, chapter, section, text)
             SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text
             FROM chunks c JOIN books b ON b.id = c.book_id;",
        )
        .unwrap();
    }

    let read_only = Store::open_read_only(&path).unwrap();
    let hits = read_only
        .search("normaler Absatz", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk_id, chunk_id);
    drop(read_only);

    let migrated = Store::open(&path).unwrap();
    assert!(fts_has_columns(
        &migrated.conn,
        "chunks_fts",
        &["tags", "exercise_label"]
    ));
    migrated
        .set_book_tags(book_id, &["Weimarer Republik".into()])
        .unwrap();
    assert_eq!(
        migrated
            .search("Weimarer", &SearchFilters::default(), 5)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn non_content_roles_are_hidden_from_ordinary_search_and_kept_for_reference_queries() {
    use crate::structure::SectionRole;
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let make = |id: &str, pages: &str, section: &str, kind: &str, text: &str| {
        let mut c = chunk(id, text, kind);
        c.pages = pages.into();
        c.section = Some(section.into());
        c
    };
    let chunks = vec![
        make(
            "loan-form",
            "2",
            "Vor- und Zuname",
            "explanation",
            "Freie Montessorischule Huckepack. Schuljahr. Vor- und Zuname. Gruppe.",
        ),
        make(
            "toc",
            "6",
            "Inhaltsverzeichnis",
            "explanation",
            "Inhaltsverzeichnis\n\n1. Die Mauer - Ein Symbol der Teilung 6\nAufgaben 59",
        ),
        make(
            "front-note",
            "5",
            "Aufgaben",
            "explanation",
            "Aufgaben\n\n1 In den Arbeitsaufgaben werdet ihr dazu angeleitet, aus den Texten Informationen zu entnehmen.",
        ),
        make(
            "main-task",
            "59",
            "Der Bau der Mauer 1961",
            "exercise",
            "4 Erläutert die Aufgaben der Politiker beim Bau der Mauer.",
        ),
    ];
    let roles = [
        SectionRole::FrontMatter,
        SectionRole::Contents,
        SectionRole::FrontMatter,
        SectionRole::Main,
    ];
    store
        .replace_chunks_with_roles(id, &chunks, Some(&roles))
        .unwrap();

    // PII / front matter never leaks into ordinary agent search.
    assert!(
        store
            .search("Huckepack", &SearchFilters::default(), 5)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .search("Schuljahr", &SearchFilters::default(), 5)
            .unwrap()
            .is_empty()
    );
    // An explicit role:front_matter request can still retrieve it.
    let front_filters = SearchFilters {
        include_non_content: true,
        ..Default::default()
    };
    let front = store.search("Huckepack", &front_filters, 5).unwrap();
    assert_eq!(front.len(), 1);
    assert_eq!(front[0].chunk_id, "loan-form");
    assert_eq!(front[0].role, SectionRole::FrontMatter);
    let hits = store
        .search("Aufgaben", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk_id, "main-task");
    assert_eq!(hits[0].role, SectionRole::Main);

    // Navigation/boilerplate remains reachable through explicit reference queries.
    let toc = store
        .search("Inhaltsverzeichnis", &SearchFilters::default(), 5)
        .unwrap();
    assert_eq!(toc.len(), 1);
    assert_eq!(toc[0].chunk_id, "toc");
    assert_eq!(toc[0].role, SectionRole::Contents);

    // A mismatched role list is rejected instead of silently mislabeling chunks.
    assert!(
        store
            .replace_chunks_with_roles(id, &chunks, Some(&[SectionRole::Main]))
            .is_err()
    );
}

#[test]
fn natural_question_pools_title_matches_while_short_keyword_query_stays_strict() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let mut title_chunk = chunk(
        "mauer-title",
        "Der Bau der Mauer 1961\n\nAm 13. August 1961 begann die DDR mit der Errichtung der Mauer.",
        "explanation",
    );
    title_chunk.pages = "58".into();
    title_chunk.section = Some("Der Bau der Mauer 1961".into());
    let mut distractor = chunk(
        "distractor",
        "Der gebaute Deich schützt die Küste. Eine Mauer aus Steinen steht am Hafen.",
        "explanation",
    );
    distractor.pages = "190".into();
    distractor.section = Some("Hafenbau".into());
    store
        .replace_chunks(id, &[title_chunk, distractor])
        .unwrap();

    let hits = store
        .search(
            "Warum wurde die Mauer gebaut?",
            &SearchFilters::default(),
            5,
        )
        .unwrap();
    assert!(
        hits.first()
            .is_some_and(|hit| hit.chunk_id == "mauer-title"),
        "natural-language question should surface the title passage first: {hits:?}"
    );

    // A short keyword query keeps strict all-term precision (no OR pool).
    let strict = store
        .search("Mauer gebaut", &SearchFilters::default(), 5)
        .unwrap();
    assert!(
        strict.iter().all(|hit| hit.chunk_id == "distractor"),
        "{strict:?}"
    );
}

#[test]
fn acronym_and_compound_expansion_add_equivalent_complete_matches() {
    let store = Store::open_in_memory().unwrap();
    let id = store.upsert_book(&sample()).unwrap();
    let mut ddr = chunk("ddr-literal", "Die DDR entstand 1949.", "explanation");
    ddr.section = Some("DDR".into());
    ddr.pages = "28".into();
    let mut full = chunk(
        "ddr-full",
        "Die Gründung der Deutschen Demokratischen Republik 1949.",
        "explanation",
    );
    full.section = Some("Die Gründung der Deutschen Demokratischen Republik".into());
    full.pages = "28".into();
    let mut compound = chunk(
        "compound",
        "Der Mauerbau begann am 13. August 1961.",
        "explanation",
    );
    compound.section = Some("Der Bau der Mauer 1961".into());
    compound.pages = "58".into();
    let mut split = chunk(
        "split",
        "Der Bau der Mauer und der Mauerbau in Berlin.",
        "explanation",
    );
    split.section = Some("Der Bau der Mauer 1961".into());
    split.pages = "58".into();
    store
        .replace_chunks(id, &[ddr, full, compound, split])
        .unwrap();

    let hits = store
        .search("DDR 1949", &SearchFilters::default(), 10)
        .unwrap();
    let ids: Vec<&str> = hits.iter().map(|hit| hit.chunk_id.as_str()).collect();
    assert!(ids.contains(&"ddr-literal"), "{ids:?}");
    assert!(ids.contains(&"ddr-full"), "{ids:?}");

    let hits = store
        .search("Mauerbau 1961", &SearchFilters::default(), 10)
        .unwrap();
    let ids: Vec<&str> = hits.iter().map(|hit| hit.chunk_id.as_str()).collect();
    assert!(ids.contains(&"compound"), "{ids:?}");
    assert!(ids.contains(&"split"), "{ids:?}");
}
