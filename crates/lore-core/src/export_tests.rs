use super::*;
use crate::bookfile::write_book_file;
use crate::chunk::Chunk;
use crate::db::FigureRow;
use crate::model::BookStatus;
use crate::summaries::SummaryRow;

#[test]
fn office_bundle_keeps_original_format_positions_and_honors_image_exclusion() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let mut book = sample_book();
    book.source_file = "source.docx".into();
    let id = store.upsert_book(&book).unwrap();
    let chunk = Chunk {
        chunk_id: "word-exercise".into(),
        chapter: Some("Passive voice".into()),
        section: Some("Exercise 1".into()),
        pages: "2".into(),
        kind: "exercise".into(),
        tokens: 30,
        text: "Rewrite the original sentence in the passive voice.".into(),
        text_hash: crate::content_hash("Rewrite the original sentence in the passive voice."),
        printed_pages: None,
        exercise_label: Some("1".into()),
        solution_unit_id: None,
        pipeline_version: "test".into(),
        block_ids: Vec::new(),
    };
    store.replace_chunks(id, &[chunk]).unwrap();
    write_book_file(
        &vault.book_dir("math6"),
        &store.get_book(id).unwrap().unwrap(),
        "test",
    )
    .unwrap();
    std::fs::write(
        vault.book_dir("math6").join("source.docx"),
        b"original Office bytes",
    )
    .unwrap();
    crate::write_json_atomic(&vault.book_dir("math6").join("docling.json"),&serde_json::json!({"pictures":[{"self_ref":"#/pictures/0","image":{"uri":"data:image/png;base64,AA=="}}],"tables":[{"data":{"cells":["Active","Passive"]}}]})).unwrap();
    let mut options = ExportOptions::new(dir.path().join("bundle"));
    options.include_source = true;
    export(&vault, &store, &options).unwrap();
    let exported = options.out.join("books/math6");
    assert!(exported.join("source.docx").is_file());
    assert!(!exported.join("source.pdf").exists());
    let document: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(exported.join("docling.json")).unwrap())
            .unwrap();
    assert!(document["pictures"][0]["image"].is_null());
    assert_eq!(document["tables"][0]["data"]["cells"][1], "Passive");
    let units: serde_json::Value = serde_json::from_str(
        std::fs::read_to_string(exported.join("units.jsonl"))
            .unwrap()
            .trim(),
    )
    .unwrap();
    assert!(units["citation"]["scan_pages"].is_null());
    assert_eq!(units["citation"]["source_location"]["kind"], "section");
    let vault2 = Vault::open(dir.path().join("imported")).unwrap();
    let store2 = Store::open(vault2.db_path()).unwrap();
    import(&options.out, &vault2, &store2, false).unwrap();
    let imported = store2.find_by_slug("math6").unwrap().unwrap();
    assert_eq!(imported.source_file, "source.docx");
    assert_eq!(store2.chunks(imported.id).unwrap()[0].pages, "2");
    assert_eq!(
        std::fs::read(vault2.book_dir("math6").join("source.docx")).unwrap(),
        b"original Office bytes"
    );
    options.out = dir.path().join("with-images");
    options.include_images = true;
    export(&vault, &store, &options).unwrap();
    assert!(
        std::fs::read_to_string(options.out.join("books/math6/docling.json"))
            .unwrap()
            .contains("data:image/png")
    );
}

fn sample_book() -> crate::model::Book {
    let mut book = crate::model::Book::new(
        "math6",
        "Mathematik 6",
        None,
        "Mathematik",
        Some(6),
        "de",
        "sha",
    );
    book.status = BookStatus::Ready;
    book.tags = vec!["grade 6".into(), "brüche".into()];
    book
}

#[test]
fn export_subject_and_grade_select_only_the_category_and_a_book_override_wins() {
    let store = Store::open_in_memory().unwrap();
    let mut english7 = sample_book();
    english7.slug = "english7".into();
    english7.title = "English 7".into();
    english7.subject = "English".into();
    english7.grade = Some(7);
    let mut english8 = english7.clone();
    english8.slug = "english8".into();
    english8.title = "English 8".into();
    english8.grade = Some(8);
    let mut history7 = english7.clone();
    history7.slug = "history7".into();
    history7.title = "History 7".into();
    history7.subject = "History".into();
    let mut english910 = english7.clone();
    english910.slug = "english910".into();
    english910.title = "English 9/10".into();
    english910.grade = Some(9);
    english910.grades = vec![9, 10];
    for book in [&english7, &english8, &history7, &english910] {
        store.upsert_book(book).unwrap();
    }

    let mut options = ExportOptions::new(std::env::temp_dir());
    options.subject = Some("English".into());
    options.grade = Some(7);
    let selected = select_books(&store, &options).unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].slug, "english7");

    options.grade = Some(10);
    let selected = select_books(&store, &options).unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].slug, "english910");

    options.book = Some("english8".into());
    let selected = select_books(&store, &options).unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].slug, "english8");
}

#[test]
fn bundle_roundtrip_keeps_units_tags_and_extractor() {
    let base = std::env::temp_dir().join(format!("lore-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    let vault = Vault::open(base.join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let mut book = sample_book();
    book.extractor = Some(crate::config::Extractor::Pymupdf);
    let id = store.upsert_book(&book).unwrap();
    let chunk = Chunk {
        chunk_id: "math6-test".into(),
        chapter: Some("Kapitel 1".into()),
        section: Some("Brüche".into()),
        pages: "4".into(),
        kind: "explanation".into(),
        tokens: 20,
        text: "Ein Bruch beschreibt einen Teil eines Ganzen.".into(),
        text_hash: crate::chunk::content_hash("Ein Bruch beschreibt einen Teil eines Ganzen."),
        printed_pages: None,
        exercise_label: None,
        solution_unit_id: Some("math6-solution".into()),
        pipeline_version: String::new(),
        block_ids: Vec::new(),
    };
    store.replace_chunks(id, &[chunk]).unwrap();

    let book_dir = vault.book_dir("math6");
    let stored = store.get_book(id).unwrap().unwrap();
    write_book_file(&book_dir, &stored, "test").unwrap();
    crate::fsutil::write_json_atomic(
        &book_dir.join("figures.json"),
        &[FigureRow {
            figure_id: "math6-p0004-f01".into(),
            page: 4,
            path: "figures/p0004-f01.png".into(),
            width: 10,
            height: 10,
            caption: Some("Ein Kreis.".into()),
            ai_draft: None,
            revisions: Vec::new(),
            reviewed: false,
            ai_generated: true,
            provenance: Default::default(),
        }],
    )
    .unwrap();
    crate::fsutil::write_json_atomic(
        &book_dir.join("summaries.json"),
        &[SummaryRow {
            id: "chapter-1".into(),
            level: "chapter".into(),
            parent: None,
            title: "Kapitel 1".into(),
            pages: "4".into(),
            text: "Zusammenfassung".into(),
            ai_draft: None,
            revisions: Vec::new(),
            ai_generated: true,
            reviewed: false,
            model: Some("test".into()),
            source_hash: String::new(),
        }],
    )
    .unwrap();
    crate::structure::write_structure(
        &crate::structure::structure_path(&book_dir),
        &crate::structure::StructureFile {
            schema_version: 1,
            chapters: vec![crate::structure::ChapterBoundary {
                start_page: 4,
                title: "Kapitel 1".into(),
                role: None,
            }],
            max_page: None,
        },
    )
    .unwrap();

    std::fs::create_dir_all(book_dir.join("pages/nested")).unwrap();
    std::fs::write(book_dir.join("pages/nested/page.png"), b"nested image").unwrap();
    let curriculum: crate::Curriculum = serde_json::from_value(serde_json::json!({"id":"math", "subject":"Mathematik", "school_type":"school", "grade":6, "version":"test", "nodes":[{"id":"FRACTIONS", "label":"Brüche"}]})).unwrap();
    crate::save_curriculum(&vault.root().join("curriculum/math.yaml"), &curriculum).unwrap();
    std::fs::create_dir_all(vault.root().join("curriculum/source")).unwrap();
    std::fs::write(
        vault.root().join("curriculum/source/private.pdf"),
        b"private source",
    )
    .unwrap();

    let out = base.join("bundle");
    let mut options = ExportOptions::new(&out);
    options.include_images = true;
    let report = export(&vault, &store, &options).unwrap();
    assert_eq!(report.books, 1);
    assert_eq!(report.units, 1);
    assert!(out.join("manifest.json").is_file());
    assert!(out.join("manifest.sha256").is_file());
    assert!(out.join("books/math6/units.jsonl").is_file());
    assert!(out.join("books/math6/structure.json").is_file());
    assert!(out.join("books/math6/pages/nested/page.png").is_file());
    assert!(!out.join("curriculum/source").exists());
    assert!(
        std::fs::read_to_string(out.join("books/math6/units.jsonl"))
            .unwrap()
            .contains("scan_pages")
    );

    let vault2 = Vault::open(base.join("vault2")).unwrap();
    let store2 = Store::open(vault2.db_path()).unwrap();
    let imported = import(&out, &vault2, &store2, false).unwrap();
    assert_eq!(imported.books, 1);
    let book = store2.find_by_slug("math6").unwrap().unwrap();
    assert_eq!(book.tags, vec!["grade 6".to_string(), "brüche".to_string()]);
    assert_eq!(book.extractor, Some(crate::config::Extractor::Pymupdf));
    assert_eq!(
        read_book_file(&vault2.book_dir("math6"))
            .unwrap()
            .unwrap()
            .extractor,
        book.extractor
    );
    assert_eq!(store2.chunk_count(book.id).unwrap(), 1);
    assert_eq!(
        store2.chunks(book.id).unwrap()[0]
            .solution_unit_id
            .as_deref(),
        Some("math6-solution")
    );
    assert_eq!(
        std::fs::read(vault2.book_dir("math6").join("pages/nested/page.png")).unwrap(),
        b"nested image"
    );
    assert_eq!(
        crate::taxonomy::topics_payload(&vault2, "math", None).unwrap()["count"],
        1
    );
    let structure = crate::structure::read_structure(&crate::structure::structure_path(
        &vault2.book_dir("math6"),
    ))
    .unwrap()
    .unwrap();
    assert_eq!(structure.chapters[0].title, "Kapitel 1");
    assert_eq!(
        store2.chunks(book.id).unwrap()[0].chapter.as_deref(),
        Some("Kapitel 1")
    );

    std::fs::remove_dir_all(base).ok();
}

#[test]
fn exclude_ai_drops_generated_text() {
    let base = std::env::temp_dir().join(format!("lore-export-ai-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    let vault = Vault::open(base.join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let book = sample_book();
    let id = store.upsert_book(&book).unwrap();
    let book_dir = vault.book_dir("math6");
    write_book_file(&book_dir, &store.get_book(id).unwrap().unwrap(), "test").unwrap();
    crate::fsutil::write_json_atomic(
        &book_dir.join("figures.json"),
        &[FigureRow {
            figure_id: "math6-p0001-f01".into(),
            page: 1,
            path: "figures/p0001-f01.png".into(),
            width: 10,
            height: 10,
            caption: Some("AI text".into()),
            ai_draft: None,
            revisions: Vec::new(),
            reviewed: false,
            ai_generated: true,
            provenance: Default::default(),
        }],
    )
    .unwrap();

    crate::write_media_descriptions(
        &book_dir.join("media_descriptions.json"),
        &[
            crate::MediaDescription {
                media_id: "page:1".into(),
                text: "AI description".into(),
                ai_generated: true,
                reviewed: true,
                ..Default::default()
            },
            crate::MediaDescription {
                media_id: "page:2".into(),
                text: "Manual description".into(),
                reviewed: true,
                ..Default::default()
            },
        ],
    )
    .unwrap();
    crate::write_summaries(
        &book_dir.join("summaries.json"),
        &[
            SummaryRow {
                id: "chapter-ai".into(),
                level: "chapter".into(),
                title: "AI chapter".into(),
                pages: "1".into(),
                text: "AI summary".into(),
                ai_generated: true,
                ..Default::default()
            },
            SummaryRow {
                id: "chapter-human".into(),
                level: "chapter".into(),
                title: "Human chapter".into(),
                pages: "2".into(),
                text: "Human summary".into(),
                ai_generated: false,
                reviewed: true,
                ..Default::default()
            },
        ],
    )
    .unwrap();

    let mut options = ExportOptions::new(base.join("bundle"));
    options.exclude_ai = true;
    export(&vault, &store, &options).unwrap();

    let figures = std::fs::read_to_string(base.join("bundle/books/math6/figures.json")).unwrap();
    assert!(!figures.contains("AI text"));
    let descriptions =
        std::fs::read_to_string(base.join("bundle/books/math6/media_descriptions.json")).unwrap();
    assert!(descriptions.contains("Manual description"));
    assert!(!descriptions.contains("AI description"));
    let summaries =
        std::fs::read_to_string(base.join("bundle/books/math6/summaries.json")).unwrap();
    assert!(summaries.contains("Human summary"));
    assert!(!summaries.contains("AI summary"));

    std::fs::remove_dir_all(base).ok();
}

#[test]
fn export_checksums_nested_manifest_files_but_skips_root_manifest() {
    let base = tempfile::tempdir().unwrap();
    let vault = Vault::open(base.path().join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let book = sample_book();
    let id = store.upsert_book(&book).unwrap();
    let book_dir = vault.book_dir(&book.slug);
    write_book_file(&book_dir, &store.get_book(id).unwrap().unwrap(), "test").unwrap();
    std::fs::create_dir_all(book_dir.join("pages")).unwrap();
    std::fs::write(book_dir.join("pages/manifest.sha256"), b"nested").unwrap();

    let out = base.path().join("bundle");
    let mut options = ExportOptions::new(&out);
    options.include_images = true;
    export(&vault, &store, &options).unwrap();

    let checksums = std::fs::read_to_string(out.join("manifest.sha256")).unwrap();
    assert!(checksums.contains("  books/math6/pages/manifest.sha256"));
    assert!(
        checksums
            .lines()
            .all(|line| !line.ends_with("  manifest.sha256"))
    );
    verify_hashes(&out).unwrap();
}

fn rehash(bundle: &Path) {
    let hashes = walk_files(bundle)
        .unwrap()
        .into_iter()
        .filter(|path| path.file_name().unwrap() != "manifest.sha256")
        .map(|path| {
            format!(
                "{}  {}",
                sha256_file(&path).unwrap(),
                path.strip_prefix(bundle)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(bundle.join("manifest.sha256"), hashes + "\n").unwrap();
}

#[test]
fn checksum_metadata_is_required_complete_and_path_safe() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("data"), b"test").unwrap();
    assert!(verify_hashes(dir.path()).is_err());
    for line in [
        "malformed".into(),
        format!("{}  ../outside", "0".repeat(64)),
        String::new(),
    ] {
        std::fs::write(dir.path().join("manifest.sha256"), line).unwrap();
        assert!(verify_hashes(dir.path()).is_err());
    }
    rehash(dir.path());
    assert!(verify_hashes(dir.path()).is_ok());
    std::fs::write(dir.path().join("unchecked"), b"new").unwrap();
    assert!(verify_hashes(dir.path()).is_err());
}

#[test]
fn forced_import_preflight_failure_preserves_existing_folder() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let book = sample_book();
    let id = store.upsert_book(&book).unwrap();
    write_book_file(
        &vault.book_dir(&book.slug),
        &store.get_book(id).unwrap().unwrap(),
        "test",
    )
    .unwrap();
    let bundle = dir.path().join("bundle");
    export(&vault, &store, &ExportOptions::new(&bundle)).unwrap();
    std::fs::write(vault.book_dir("math6").join("keep.txt"), b"original").unwrap();
    std::fs::write(bundle.join("books/math6/units.jsonl"), b"broken JSON").unwrap();
    rehash(&bundle);
    assert!(import(&bundle, &vault, &store, true).is_err());
    assert_eq!(
        std::fs::read(vault.book_dir("math6").join("keep.txt")).unwrap(),
        b"original"
    );
}

#[test]
fn post_swap_failure_restores_original_master_bytes_and_leaves_unrelated_books_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let book = sample_book();
    let id = store.upsert_book(&book).unwrap();
    write_book_file(
        &vault.book_dir(&book.slug),
        &store.get_book(id).unwrap().unwrap(),
        "test",
    )
    .unwrap();

    // An unrelated book with hand-formatted master files and a legacy
    // page-local figure id. Neither a failed nor a successful import of
    // `math6` may rewrite a single byte of it.
    let mut unrelated = crate::Book::new("history", "History", None, "History", None, "en", "sha");
    unrelated.page_count = 12;
    let unrelated_id = store.upsert_book(&unrelated).unwrap();
    let unrelated_dir = vault.book_dir("history");
    {
        crate::bookfile::write_book_file(&unrelated_dir, &unrelated, "test").unwrap();
        let value: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(unrelated_dir.join("book.json")).unwrap(),
        )
        .unwrap();
        let compact = serde_json::to_string(&value).unwrap();
        std::fs::write(unrelated_dir.join("book.json"), compact).unwrap();
    }
    let unrelated_chunk = Chunk {
        chunk_id: "history-0001".into(),
        chapter: Some("Chapter 1".into()),
        section: None,
        pages: "1".into(),
        kind: "explanation".into(),
        tokens: 12,
        text: "The treaty was signed in 1919.".into(),
        text_hash: crate::chunk::content_hash("The treaty was signed in 1919."),
        printed_pages: None,
        exercise_label: None,
        solution_unit_id: None,
        pipeline_version: "1.0.0".into(),
        block_ids: Vec::new(),
    };
    let unrelated_chunks_json = serde_json::to_string(&unrelated_chunk).unwrap() + "\n";
    std::fs::write(unrelated_dir.join("chunks.jsonl"), &unrelated_chunks_json).unwrap();
    let unrelated_figures_json = "[{\"figure_id\":\"p0004-f01\",\"page\":4,\"path\":\"figures/p0004-f01.png\",\"caption\":\"Treaty map\"}]";
    std::fs::write(unrelated_dir.join("figures.json"), unrelated_figures_json).unwrap();
    store
        .replace_chunks(unrelated_id, std::slice::from_ref(&unrelated_chunk))
        .unwrap();

    let snapshot_unrelated = || {
        [
            std::fs::read(unrelated_dir.join("book.json")).unwrap(),
            std::fs::read(unrelated_dir.join("chunks.jsonl")).unwrap(),
            std::fs::read(unrelated_dir.join("figures.json")).unwrap(),
        ]
    };
    let before_unrelated = snapshot_unrelated();

    let original = std::fs::read(vault.book_dir("math6").join("book.json")).unwrap();
    let bundle = dir.path().join("bundle");
    let mut options = ExportOptions::new(&bundle);
    options.book = Some("math6".into());
    export(&vault, &store, &options).unwrap();
    std::fs::write(bundle.join("books/math6/embeddings.jsonl"), b"invalid JSON").unwrap();
    rehash(&bundle);
    assert!(import(&bundle, &vault, &store, true).is_err());
    assert_eq!(
        std::fs::read(vault.book_dir("math6").join("book.json")).unwrap(),
        original
    );
    assert_eq!(snapshot_unrelated(), before_unrelated);

    // A successful forced import normalises `math6` only.
    let good = dir.path().join("good-bundle");
    let mut options = ExportOptions::new(&good);
    options.book = Some("math6".into());
    export(&vault, &store, &options).unwrap();
    import(&good, &vault, &store, true).unwrap();
    assert_eq!(snapshot_unrelated(), before_unrelated);
    let restored = store.find_by_slug("history").unwrap().unwrap();
    assert_eq!(
        store.chunks(restored.id).unwrap()[0].text,
        "The treaty was signed in 1919."
    );
}

#[test]
fn interrupted_import_journal_can_restore_or_keep_the_new_folders() {
    // Both recovery choices across every interruption boundary, using the
    // production staging allocator (not a hand-built path).
    for (action, expected) in [
        (ImportRecoveryAction::Restore, "Old"),
        (ImportRecoveryAction::Keep, "New"),
    ] {
        for stage in [
            "before-moving",
            "after-moving",
            "after-installing",
            "during-cache-rebuild",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let vault = Vault::open(dir.path().join("vault")).unwrap();
            let store = Store::open(vault.db_path()).unwrap();
            let staging = create_import_staging(&vault).unwrap();
            assert_eq!(
                staging.parent(),
                Some(import_staging_root(&vault).as_path())
            );
            let backup = staging.join("backup-0");
            let staged = staging.join("books/book");
            let destination = vault.book_dir("book");
            let old = crate::Book::new("book", "Old", None, "", None, "en", "sha");
            let new = crate::Book::new("book", "New", None, "", None, "en", "sha");
            crate::bookfile::write_book_file(&staged, &new, "test").unwrap();
            std::fs::write(staged.join("new.txt"), b"new bytes").unwrap();
            match stage {
                "before-moving" => {
                    crate::bookfile::write_book_file(&destination, &old, "test").unwrap();
                    std::fs::write(destination.join("old.txt"), b"old bytes").unwrap();
                }
                "after-moving" => {
                    crate::bookfile::write_book_file(&backup, &old, "test").unwrap();
                    std::fs::write(backup.join("old.txt"), b"old bytes").unwrap();
                }
                _ => {
                    crate::bookfile::write_book_file(&backup, &old, "test").unwrap();
                    std::fs::write(backup.join("old.txt"), b"old bytes").unwrap();
                    std::fs::rename(&staged, &destination).unwrap();
                }
            }
            let installed = matches!(stage, "after-installing" | "during-cache-rebuild");
            let journal = ImportJournal {
                phase: "committing".into(),
                entries: vec![ImportJournalEntry {
                    destination: "books/book".into(),
                    staged: "books/book".into(),
                    backup: Some("backup-0".into()),
                    installed,
                }],
            };
            std::fs::write(
                journal_path(&staging),
                serde_json::to_string_pretty(&journal).unwrap(),
            )
            .unwrap();

            let discovered = scan_import_recovery(&vault).unwrap();
            assert_eq!(discovered.len(), 1, "{action:?} {stage}");
            assert_eq!(discovered[0].staging, staging);
            recover_import(&vault, &store, &staging, action).unwrap();
            assert!(!staging.exists());
            assert!(
                scan_import_recovery(&vault).unwrap().is_empty(),
                "{action:?} {stage} should be removed from recovery"
            );
            assert_eq!(
                read_book_file(&destination).unwrap().unwrap().title,
                expected,
                "{action:?} {stage}"
            );
            if expected == "Old" {
                assert_eq!(
                    std::fs::read(destination.join("old.txt")).unwrap(),
                    b"old bytes"
                );
                assert!(!destination.join("new.txt").exists());
            } else {
                assert_eq!(
                    std::fs::read(destination.join("new.txt")).unwrap(),
                    b"new bytes"
                );
                assert!(!destination.join("old.txt").exists());
            }
            assert_eq!(
                store.find_by_slug("book").unwrap().unwrap().title,
                expected,
                "{action:?} {stage} cache matches folders"
            );
        }
    }
}

#[test]
fn failed_keep_can_restore_original_after_unrelated_cache_error() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let staging = create_import_staging(&vault).unwrap();
    let backup = staging.join("backup-0");
    let mut book = sample_book();
    write_book_file(&backup, &book, "old").unwrap();
    let original = std::fs::read(backup.join("book.json")).unwrap();
    write_book_file(&staging.join("books/math6"), &book, "new").unwrap();
    book.slug = "other".into();
    let other = vault.book_dir("other");
    write_book_file(&other, &book, "test").unwrap();
    std::fs::write(other.join("summaries.json"), "broken").unwrap();
    write_journal(
        &staging,
        &ImportJournal {
            phase: "committing".into(),
            entries: vec![ImportJournalEntry {
                destination: "books/math6".into(),
                staged: "books/math6".into(),
                backup: Some("backup-0".into()),
                installed: false,
            }],
        },
    )
    .unwrap();
    assert!(recover_import(&vault, &store, &staging, ImportRecoveryAction::Keep).is_err());
    assert_eq!(std::fs::read(backup.join("book.json")).unwrap(), original);
    std::fs::remove_file(other.join("summaries.json")).unwrap();
    recover_import(&vault, &store, &staging, ImportRecoveryAction::Restore).unwrap();
    assert_eq!(
        std::fs::read(vault.book_dir("math6").join("book.json")).unwrap(),
        original
    );
}

#[test]
fn legacy_staging_location_remains_recoverable() {
    for action in [ImportRecoveryAction::Restore, ImportRecoveryAction::Keep] {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        // Layout produced by earlier builds: temp_path(cache/import).
        let staging = crate::fsutil::temp_path(&vault.cache_dir().join("import"));
        std::fs::create_dir_all(staging.join("books/book")).unwrap();
        let old = crate::Book::new("book", "Old", None, "", None, "en", "sha");
        let new = crate::Book::new("book", "New", None, "", None, "en", "sha");
        crate::bookfile::write_book_file(&staging.join("backup-0"), &old, "test").unwrap();
        crate::bookfile::write_book_file(&staging.join("books/book"), &new, "test").unwrap();
        let journal = ImportJournal {
            phase: "committing".into(),
            entries: vec![ImportJournalEntry {
                destination: "books/book".into(),
                staged: "books/book".into(),
                backup: Some("backup-0".into()),
                installed: false,
            }],
        };
        std::fs::write(
            journal_path(&staging),
            serde_json::to_string_pretty(&journal).unwrap(),
        )
        .unwrap();

        let discovered = scan_import_recovery(&vault).unwrap();
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].staging, staging);
        recover_import(&vault, &store, &staging, action).unwrap();
        assert!(!staging.exists());
        let expected = match action {
            ImportRecoveryAction::Restore => "Old",
            ImportRecoveryAction::Keep => "New",
        };
        assert_eq!(
            read_book_file(&vault.book_dir("book"))
                .unwrap()
                .unwrap()
                .title,
            expected
        );
    }
}

#[test]
fn export_writes_verified_bundle_index_md() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let book = sample_book();
    let id = store.upsert_book(&book).unwrap();
    let mut c = crate::Chunk {
        chunk_id: "math6-u1".into(),
        chapter: Some("Fractions".into()),
        section: None,
        pages: "3".into(),
        kind: "exercise".into(),
        tokens: 10,
        text: "Exercise 1.2".into(),
        text_hash: crate::chunk::content_hash("Exercise 1.2"),
        printed_pages: None,
        exercise_label: Some("1.2".into()),
        solution_unit_id: None,
        pipeline_version: "test".into(),
        block_ids: Vec::new(),
    };
    store.replace_chunks(id, std::slice::from_ref(&c)).unwrap();
    c.chunk_id.clear();
    write_book_file(
        &vault.book_dir(&book.slug),
        &store.get_book(id).unwrap().unwrap(),
        "test",
    )
    .unwrap();
    let bundle = dir.path().join("bundle");
    export(&vault, &store, &ExportOptions::new(&bundle)).unwrap();
    assert!(verify_hashes(&bundle).is_ok());
    let index = std::fs::read_to_string(bundle.join("INDEX.md")).unwrap();
    assert!(index.contains("math6"));
    assert!(index.contains("Fractions (p. 3)"));
    assert!(index.contains("1.2"));
}

#[test]
fn exclude_ai_strips_drafts_and_ai_revisions_from_human_edited_rows() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let book = sample_book();
    let id = store.upsert_book(&book).unwrap();
    let book_dir = vault.book_dir(&book.slug);
    write_book_file(&book_dir, &store.get_book(id).unwrap().unwrap(), "test").unwrap();
    crate::write_summaries(
        &book_dir.join("summaries.json"),
        &[crate::SummaryRow {
            id: "chapter-1".into(),
            level: "chapter".into(),
            title: "Unit".into(),
            pages: "1".into(),
            text: "Human text".into(),
            ai_draft: Some("AI draft secret".into()),
            revisions: vec![
                crate::Revision {
                    text: "AI old".into(),
                    ai_generated: true,
                    at: "then".into(),
                },
                crate::Revision {
                    text: "Human old".into(),
                    ai_generated: false,
                    at: "then".into(),
                },
            ],
            ai_generated: false,
            reviewed: true,
            ..Default::default()
        }],
    )
    .unwrap();
    crate::write_figures(
        &book_dir.join("figures.json"),
        &[FigureRow {
            figure_id: "math6-p0001-f01".into(),
            page: 1,
            path: "figures/p0001-f01.png".into(),
            caption: Some("Human caption".into()),
            ai_draft: Some("AI caption draft".into()),
            revisions: vec![crate::Revision {
                text: "AI caption revision".into(),
                ai_generated: true,
                at: "then".into(),
            }],
            reviewed: true,
            ai_generated: false,
            ..Default::default()
        }],
    )
    .unwrap();
    let mut options = ExportOptions::new(dir.path().join("bundle"));
    options.exclude_ai = true;
    export(&vault, &store, &options).unwrap();
    let summaries =
        std::fs::read_to_string(options.out.join("books/math6/summaries.json")).unwrap();
    let figures = std::fs::read_to_string(options.out.join("books/math6/figures.json")).unwrap();
    for text in [&summaries, &figures] {
        assert!(!text.contains("AI draft secret"));
        assert!(!text.contains("AI caption draft"));
        assert!(!text.contains("AI old"));
        assert!(!text.contains("AI caption revision"));
    }
    assert!(summaries.contains("Human text"));
    assert!(figures.contains("Human caption"));
}

#[test]
fn printed_page_citations_are_consistent_across_both_fields_and_ranges() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let book = sample_book();
    let id = store.upsert_book(&book).unwrap();
    write_book_file(
        &vault.book_dir(&book.slug),
        &store.get_book(id).unwrap().unwrap(),
        "test",
    )
    .unwrap();
    std::fs::write(
        vault.book_dir(&book.slug).join("meta.json"),
        serde_json::json!({
            "page_labels": [
                {"page": 4, "printed_page": "78"},
                {"page": 5, "printed_page": "79"}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let make_chunk = |id: &str, pages: &str, printed: Option<&str>| Chunk {
        chunk_id: id.into(),
        chapter: None,
        section: None,
        pages: pages.into(),
        kind: "explanation".into(),
        tokens: 10,
        text: format!("Text for {id}"),
        text_hash: crate::chunk::content_hash(&format!("Text for {id}")),
        printed_pages: printed.map(str::to_string),
        exercise_label: None,
        solution_unit_id: None,
        pipeline_version: "test".into(),
        block_ids: Vec::new(),
    };
    store
        .replace_chunks(
            id,
            &[
                make_chunk("single", "4", None),
                make_chunk("range", "4-5", None),
                // End label missing: must not fabricate "78-78".
                make_chunk("half", "4-6", None),
                make_chunk("explicit", "4", Some("12")),
            ],
        )
        .unwrap();

    let mut office = crate::Book::new("sheet", "Sheet", None, "English", Some(7), "en", "sha");
    office.source_file = "source.docx".into();
    let office_id = store.upsert_book(&office).unwrap();
    write_book_file(
        &vault.book_dir(&office.slug),
        &store.get_book(office_id).unwrap().unwrap(),
        "test",
    )
    .unwrap();
    std::fs::write(
        vault.book_dir(&office.slug).join("meta.json"),
        serde_json::json!({"page_labels": [{"page": 2, "printed_page": "5"}]}).to_string(),
    )
    .unwrap();
    let mut office_chunk = make_chunk("word-unit", "2", Some("5"));
    office_chunk.printed_pages = None;
    store.replace_chunks(office_id, &[office_chunk]).unwrap();

    let out = dir.path().join("bundle");
    export(&vault, &store, &ExportOptions::new(&out)).unwrap();

    let mut citations = std::collections::HashMap::new();
    for line in std::fs::read_to_string(out.join("books/math6/units.jsonl"))
        .unwrap()
        .lines()
    {
        let unit: serde_json::Value = serde_json::from_str(line).unwrap();
        citations.insert(
            unit["unit_id"].as_str().unwrap().to_string(),
            unit["citation"].clone(),
        );
    }
    let check = |id: &str, printed: Option<&str>| {
        let citation = &citations[id];
        assert_eq!(
            citation["printed_pages"].as_str(),
            printed,
            "{id}: citation.printed_pages"
        );
        assert_eq!(
            citation["source_location"]["printed_pages"].as_str(),
            printed,
            "{id}: source_location.printed_pages"
        );
    };
    check("single", Some("78"));
    check("range", Some("78-79"));
    check("half", None);
    check("explicit", Some("12"));

    // Word sections must never acquire fabricated printed pages, even when a
    // stale meta.json carries page labels.
    let office_units = std::fs::read_to_string(out.join("books/sheet/units.jsonl")).unwrap();
    let office_unit: serde_json::Value = serde_json::from_str(office_units.trim()).unwrap();
    assert!(office_unit["citation"]["printed_pages"].is_null());
    assert!(office_unit["citation"]["source_location"]["printed_pages"].is_null());

    // Import round-trip keeps the resolved printed pages.
    let vault2 = Vault::open(dir.path().join("vault2")).unwrap();
    let store2 = Store::open(vault2.db_path()).unwrap();
    import(&out, &vault2, &store2, false).unwrap();
    let imported = store2.find_by_slug("math6").unwrap().unwrap();
    let imported_chunks = store2.chunks(imported.id).unwrap();
    let by_id = |cid: &str| {
        imported_chunks
            .iter()
            .find(|chunk| chunk.chunk_id == cid)
            .unwrap()
    };
    assert_eq!(by_id("single").printed_pages.as_deref(), Some("78"));
    assert_eq!(by_id("range").printed_pages.as_deref(), Some("78-79"));
    assert_eq!(by_id("half").printed_pages, None);
    assert_eq!(by_id("explicit").printed_pages.as_deref(), Some("12"));
}

#[test]
fn page_labels_are_loaded_once_and_reused_across_chunks() {
    let dir = tempfile::tempdir().unwrap();
    let meta = dir.path().join("meta.json");
    std::fs::write(
        &meta,
        serde_json::json!({"page_labels": [
            {"page": 4, "printed_page": "78"},
            {"page": 5, "printed_page": "79"}
        ]})
        .to_string(),
    )
    .unwrap();
    let mut labels = PageLabels::Unloaded { path: meta.clone() };
    assert_eq!(labels.range("4"), Some("78".to_string()));
    // Removing the file proves the second lookup reuses the parsed map
    // instead of reading and parsing meta.json again.
    std::fs::remove_file(&meta).unwrap();
    assert_eq!(labels.range("5"), Some("79".to_string()));
    assert_eq!(labels.range("4-6"), None);
    assert_eq!(
        PageLabels::for_book(dir.path(), crate::SourceFormat::Docx).range("4"),
        None
    );
}

#[test]
fn rescue_provenance_survives_bundle_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let mut book = crate::Book::new(
        "geschichte",
        "Geschichte",
        None,
        "Geschichte",
        Some(9),
        "de",
        "sha",
    );
    book.source_file = "source.pdf".into();
    let id = store.upsert_book(&book).unwrap();
    write_book_file(
        &vault.book_dir(&book.slug),
        &store.get_book(id).unwrap().unwrap(),
        "test",
    )
    .unwrap();
    crate::write_rescues(
        &vault.book_dir(&book.slug),
        &[crate::RescuePage {
            page: 8,
            text: "1. Die Mauer – Ein Symbol der Teilung".into(),
            model: "fake-vision".into(),
            ai_generated: true,
            reviewed: false,
            created_at: "test".into(),
            page_signature: None,
        }],
    )
    .unwrap();
    store
        .replace_chunks(
            id,
            &[Chunk {
                chunk_id: "rescued-unit".into(),
                chapter: None,
                section: None,
                pages: "8".into(),
                kind: "explanation".into(),
                tokens: 12,
                text: "1. Die Mauer – Ein Symbol der Teilung".into(),
                text_hash: crate::content_hash("1. Die Mauer – Ein Symbol der Teilung"),
                printed_pages: None,
                exercise_label: None,
                solution_unit_id: None,
                pipeline_version: "test".into(),
                block_ids: vec!["rescue-p0008".into()],
            }],
        )
        .unwrap();

    let out = dir.path().join("bundle");
    export(&vault, &store, &ExportOptions::new(&out)).unwrap();
    assert!(out.join("books/geschichte/rescue.json").is_file());

    let vault2 = Vault::open(dir.path().join("vault2")).unwrap();
    let store2 = Store::open(vault2.db_path()).unwrap();
    import(&out, &vault2, &store2, false).unwrap();
    assert!(vault2.book_dir("geschichte").join("rescue.json").is_file());
    let payload = crate::lookup::unit_payload(&vault2, &store2, "rescued-unit", 1000)
        .unwrap()
        .unwrap();
    assert_eq!(payload["verbatim"], false);
    assert_eq!(payload["provenance"]["source"], "vision_rescue");
    let page = &payload["provenance"]["rescued_pages"][0];
    assert_eq!(page["page"], 8);
    assert_eq!(page["ai_generated"], true);
    assert_eq!(page["reviewed"], false);
    assert_eq!(page["model"], "fake-vision");

    // Exported unit records expose verbatim and contains_ai_transcription, and
    // corrections.jsonl is preserved in portable bundles.
    let units_text = std::fs::read_to_string(out.join("books/geschichte/units.jsonl")).unwrap();
    let unit_json: serde_json::Value = serde_json::from_str(units_text.trim()).unwrap();
    assert_eq!(unit_json["verbatim"], false);
    assert_eq!(unit_json["contains_ai_transcription"], true);

    crate::write_corrections(
        &vault.book_dir("geschichte").join("corrections.jsonl"),
        &[crate::new_correction(
            "b1",
            "orig",
            crate::CorrectionOp::EditText,
            Some("fixed".into()),
            None,
        )],
    )
    .unwrap();
    let mut with_plain = store.chunks(id).unwrap();
    with_plain.push(Chunk {
        chunk_id: "plain-unit".into(),
        chapter: None,
        section: None,
        pages: "1".into(),
        kind: "explanation".into(),
        tokens: 10,
        text: "Original source text.".into(),
        text_hash: crate::content_hash("Original source text."),
        printed_pages: None,
        exercise_label: None,
        solution_unit_id: None,
        pipeline_version: "test".into(),
        block_ids: vec!["p0001_b001".into()],
    });
    store.replace_chunks(id, &with_plain).unwrap();

    let out_with_corr = dir.path().join("bundle-corr");
    export(&vault, &store, &ExportOptions::new(&out_with_corr)).unwrap();
    assert!(
        out_with_corr
            .join("books/geschichte/corrections.jsonl")
            .is_file()
    );

    // exclude_ai omits both rescue.json and rescued units from units.jsonl.
    let out_no_ai = dir.path().join("bundle-no-ai");
    let mut no_ai_opts = ExportOptions::new(&out_no_ai);
    no_ai_opts.exclude_ai = true;
    let no_ai_report = export(&vault, &store, &no_ai_opts).unwrap();
    assert!(!out_no_ai.join("books/geschichte/rescue.json").exists());
    assert_eq!(no_ai_report.units, 1);
    let no_ai_units =
        std::fs::read_to_string(out_no_ai.join("books/geschichte/units.jsonl")).unwrap();
    assert!(!no_ai_units.contains("rescued-unit"));
    assert!(no_ai_units.contains("plain-unit"));
    let manifest: Manifest =
        serde_json::from_str(&std::fs::read_to_string(out_no_ai.join("manifest.json")).unwrap())
            .unwrap();
    assert!(
        manifest
            .excluded
            .iter()
            .any(|item| item.contains("vision-rescued"))
    );
}
