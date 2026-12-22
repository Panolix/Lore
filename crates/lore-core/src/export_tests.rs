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
            }],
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
fn post_swap_failure_restores_original_master_bytes() {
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
    let original = std::fs::read(vault.book_dir("math6").join("book.json")).unwrap();
    let bundle = dir.path().join("bundle");
    export(&vault, &store, &ExportOptions::new(&bundle)).unwrap();
    std::fs::write(bundle.join("books/math6/embeddings.jsonl"), b"invalid JSON").unwrap();
    rehash(&bundle);
    assert!(import(&bundle, &vault, &store, true).is_err());
    assert_eq!(
        std::fs::read(vault.book_dir("math6").join("book.json")).unwrap(),
        original
    );
}

#[test]
fn interrupted_import_journal_can_restore_or_keep_the_new_folders() {
    for (action, expected) in [
        (ImportRecoveryAction::Restore, "Old"),
        (ImportRecoveryAction::Keep, "New"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let staging = vault.cache_dir().join("import/.import.test");
        let backup = staging.join("backup-0");
        let old = crate::Book::new("book", "Old", None, "", None, "en", "sha");
        let new = crate::Book::new("book", "New", None, "", None, "en", "sha");
        crate::bookfile::write_book_file(&backup, &old, "test").unwrap();
        crate::bookfile::write_book_file(&vault.book_dir("book"), &new, "test").unwrap();
        let journal = ImportJournal {
            phase: "committing".into(),
            entries: vec![ImportJournalEntry {
                destination: "books/book".into(),
                staged: "books/book".into(),
                backup: Some("backup-0".into()),
                installed: true,
            }],
        };
        std::fs::write(
            journal_path(&staging),
            serde_json::to_string_pretty(&journal).unwrap(),
        )
        .unwrap();

        assert_eq!(scan_import_recovery(&vault).unwrap().len(), 1);
        recover_import(&vault, &store, &staging, action).unwrap();
        assert!(!staging.exists());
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
