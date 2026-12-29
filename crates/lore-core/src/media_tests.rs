use super::*;
use crate::{
    ChunkOptions, ExportOptions, SearchFilters, Store, chunk_book, read_blocks, write_book_file,
    write_figures, write_json_atomic,
};

fn png() -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(3, 2, image::Rgb([20, 80, 160]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn fixture(format: &str) -> (tempfile::TempDir, Vault, Store, Book, Vec<Chunk>) {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let mut book = Book::new(
        "worksheet",
        "Passive worksheet",
        None,
        "English",
        Some(7),
        "en",
        "synthetic",
    );
    book.source_file = format!("source.{format}");
    book.page_count = 3;
    book.id = store.upsert_book(&book).unwrap();
    let root = vault.book_dir(&book.slug);
    write_book_file(&root, &book, "test").unwrap();
    write_json_atomic(&root.join("meta.json"), &json!({"page_labels":[
        {"page":1,"printed_page":"42"}, {"page":2,"printed_page":"43"}, {"page":3,"printed_page":"44"}
    ]})).unwrap();
    std::fs::create_dir_all(root.join("figures")).unwrap();
    std::fs::create_dir_all(root.join("pages")).unwrap();
    std::fs::write(root.join("figures/map.png"), png()).unwrap();
    std::fs::write(root.join("pages/page-0003.png"), png()).unwrap();
    let rows = [
        json!({"page":1,"block_id":"heading","type":"heading","heading":true,"level":2,"text":"Exercise 1"}),
        json!({"page":1,"block_id":"instruction","text":"Use the map and the table to write passive sentences.","source_ref":"#/texts/1"}),
        json!({"page":1,"block_id":"table-a","type":"table","text":"| Place | Built |\n| --- | --- |\n| Bridge | 1900 |", "source_ref":"#/tables/0",
            "bbox":[10,20,100,90], "source_provenance":[{"page_no":1,"bbox":{"l":10,"t":20,"r":100,"b":90,"coord_origin":"TOPLEFT"}}],
            "table_markdown":"| Place | Built |\n| --- | --- |\n| Bridge | 1900 |\n| School | 1950 |",
            "table_data":{"num_rows":3,"num_cols":2,"table_cells":[{"text":"Bridge","start_row_offset_idx":1,"end_row_offset_idx":2,"start_col_offset_idx":0,"end_col_offset_idx":1}]}}),
        json!({"page":1,"block_id":"table-b","type":"table","text":"| Place | Built |\n| --- | --- |\n| School | 1950 |","source_ref":"#/tables/0"}),
        json!({"page":1,"block_id":"caption","text":"Map of the old bridge and school.","source_ref":"#/texts/2"}),
        json!({"page":2,"block_id":"answers","type":"heading","heading":true,"level":2,"text":"Solutions"}),
        json!({"page":2,"block_id":"answer","text":"Exercise 1\nThe bridge was built in 1900. The school was built in 1950."}),
    ];
    std::fs::write(
        root.join("blocks.jsonl"),
        rows.iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>(),
    )
    .unwrap();
    let figure = FigureRow {
        figure_id: "p0001-f01".into(),
        page: 1,
        path: "figures/map.png".into(),
        caption: Some("Map of the old bridge and school.".into()),
        provenance: SourceProvenance {
            source_ref: Some("#/pictures/0".into()),
            caption_refs: vec!["#/texts/2".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    write_figures(
        &root.join("figures.json"),
        &[
            figure.clone(),
            FigureRow {
                figure_id: "p0001-f02".into(),
                provenance: SourceProvenance::default(),
                ..figure
            },
        ],
    )
    .unwrap();
    crate::rescan(&vault, &store).unwrap();
    let chunks = store.chunks(book.id).unwrap();
    (dir, vault, store, book, chunks)
}

#[test]
fn figure_interior_short_labels_attach_to_figure_and_media_search() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    let store = Store::open(vault.db_path()).unwrap();
    let mut book = Book::new(
        "atlas",
        "Atlas",
        None,
        "History",
        Some(8),
        "de",
        "synthetic",
    );
    book.id = store.upsert_book(&book).unwrap();
    let root = vault.book_dir(&book.slug);
    std::fs::create_dir_all(&root).unwrap();
    let blocks = [
        json!({"page":1,"type":"paragraph","text":"Die Teilung Deutschlands","bbox":[10,10,90,20]}),
        json!({"page":1,"type":"paragraph","text":"Königsberg","bbox":[190,190,240,200]}),
        json!({"page":1,"type":"paragraph","text":"Oder-Neiße-Linie","bbox":[200,210,300,220]}),
        json!({"page":1,"type":"paragraph","text":"Map of Europe","bbox":[200,230,300,240]}),
        json!({"page":1,"type":"table","text":"| A | B |","bbox":[200,240,300,260]}),
        json!({"page":1,"type":"paragraph","text":"Dieser lange Prosatext steht außerhalb der Karte und bleibt im Fließtext.","bbox":[10,500,500,540]}),
    ];
    std::fs::write(
        root.join("blocks.jsonl"),
        blocks
            .iter()
            .map(|block| format!("{block}\n"))
            .collect::<String>(),
    )
    .unwrap();
    let mut figures: Vec<FigureRow> = serde_json::from_value(json!([
        {
            "figure_id": "p0001-f01",
            "page": 1,
            "path": "figures/p0001-f01.png",
            "caption": "Map of Europe",
            "bbox": [180.0, 180.0, 400.0, 300.0]
        }
    ]))
    .unwrap();
    assert!(collect_figure_labels(&root, &mut figures).unwrap());
    assert_eq!(
        figures[0].provenance.extracted_labels,
        vec!["Königsberg".to_string(), "Oder-Neiße-Linie".to_string()]
    );
    // Caption text and tables are not duplicated as extracted labels.
    assert!(!collect_figure_labels(&root, &mut figures).unwrap());
    write_figures(&root.join("figures.json"), &figures).unwrap();
    store.replace_figures(book.id, &figures).unwrap();
    let hits = store
        .search_media("Königsberg", &SearchFilters::default(), 5)
        .unwrap();
    let hit = hits
        .iter()
        .find(|hit| hit.media_id == "p0001-f01")
        .unwrap_or_else(|| panic!("{hits:?}"));
    assert_eq!(hit.match_source, "figure_label");
    assert_eq!(
        hit.extracted_labels,
        vec!["Königsberg".to_string(), "Oder-Neiße-Linie".to_string()]
    );
    assert_eq!(hit.caption.as_deref(), Some("Map of Europe"));
    let caption_hit = store
        .search_media("Europe", &SearchFilters::default(), 5)
        .unwrap();
    assert!(
        caption_hit
            .iter()
            .any(|hit| hit.match_source == "figure_caption"),
        "{caption_hit:?}"
    );
}

#[test]
fn exercise_context_uses_blocks_and_caption_refs_without_claiming_nearby_graphics() {
    let (_dir, vault, store, book, chunks) = fixture("docx");
    let exercise = chunks
        .iter()
        .find(|chunk| chunk.kind == "exercise")
        .unwrap();
    assert!(exercise.block_ids.contains(&"table-b".to_string()));
    let payload = crate::unit_payload(&vault, &store, &exercise.chunk_id, 60_000)
        .unwrap()
        .unwrap();
    let items = payload["media"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    for item in items {
        assert_eq!(item["source_location"]["kind"], "section");
        assert!(item["source_location"]["printed_pages"].is_null());
    }
    let table = items
        .iter()
        .find(|item| item["media_id"] == "table:table-a")
        .unwrap();
    assert_eq!(table["relation"], "unit_content");
    assert_eq!(table["brief"]["table_shape"]["rows"], 3);
    assert_eq!(table["brief"]["table_shape"]["columns"], 2);
    assert!(
        table["brief"]["table_preview"]
            .as_str()
            .unwrap()
            .contains("School | 1950")
    );
    assert!(table["brief"]["ai_description"].is_null());
    let figure = items
        .iter()
        .find(|item| item["media_id"] == "worksheet-p0001-f01")
        .unwrap();
    assert_eq!(figure["relation"], "caption_reference");
    assert_eq!(
        figure["brief"]["caption"],
        "Map of the old bridge and school."
    );
    assert_eq!(figure["brief"]["caption_origin"], "source");
    assert!(
        figure["brief"]["nearby_text"]
            .as_str()
            .unwrap()
            .contains("Use the map")
    );
    let briefs = unit_briefs(&vault, &book, exercise).unwrap();
    assert_eq!(briefs["count"], 3);
    assert_eq!(briefs["items"].as_array().unwrap().len(), 3);
    assert!(
        briefs["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["brief"]["ai_description"].is_null())
    );
    assert_eq!(exercise.exercise_label.as_deref(), Some("p1.1"));
    let exercise = crate::exercise_payload(&vault, &store, &book.slug, "p1.1")
        .unwrap()
        .unwrap();
    assert_eq!(exercise["exercise"]["media"]["count"], 3);
    assert_eq!(exercise["solution"]["media"]["count"], 0);
    assert!(exercise["solution"]["printed_pages"].is_null());
}

#[test]
fn descriptions_are_reviewed_overlay_and_never_replace_source_briefs() {
    let (_dir, vault, _store, book, _chunks) = fixture("png");
    let path = crate::media_description::description_path(&vault.book_dir(&book.slug));
    crate::write_media_descriptions(
        &path,
        &[
            crate::MediaDescription {
                media_id: "page:3".into(),
                text: "Reviewed page description".into(),
                ai_generated: true,
                reviewed: true,
                model: Some("test-vision".into()),
                source_hash: "hash".into(),
                ..Default::default()
            },
            crate::MediaDescription {
                media_id: "worksheet-p0001-f01".into(),
                text: "Draft figure description".into(),
                ai_generated: true,
                reviewed: false,
                model: Some("test-vision".into()),
                source_hash: "hash".into(),
                ..Default::default()
            },
        ],
    )
    .unwrap();
    let payload = list_payload(&vault, &book, Some(3), 0, 50).unwrap();
    assert_eq!(
        payload["items"][0]["brief"]["description_status"],
        "reviewed"
    );
    assert_eq!(
        payload["items"][0]["brief"]["ai_description"],
        "Reviewed page description"
    );
    assert!(payload["items"][0]["brief"]["description_draft"].is_null());
    let figures = list_payload(&vault, &book, Some(1), 0, 50).unwrap();
    let figure = figures["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["media_id"] == "worksheet-p0001-f01")
        .unwrap();
    assert_eq!(figure["brief"]["description_status"], "draft");
    assert!(figure["brief"]["ai_description"].is_null());
    assert_eq!(
        figure["brief"]["description_draft"],
        "Draft figure description"
    );
    let assets = image_assets(&vault, &book).unwrap();
    assert_eq!(assets.len(), 3);
    assert!(!assets.iter().any(|asset| asset.kind == "table"));
}

#[test]
fn content_fetch_delivers_original_pixels_and_complete_table_with_citations() {
    for (format, kind) in [
        ("pdf", "page"),
        ("docx", "section"),
        ("pptx", "slide"),
        ("png", "image"),
    ] {
        let (_dir, vault, _store, book, _chunks) = fixture(format);
        let payload = get_payload(&vault, &book, "worksheet-p0001-f01").unwrap();
        assert_eq!(payload.metadata["source_location"]["kind"], kind);
        assert_eq!(payload.metadata["width"], 3);
        assert_eq!(payload.metadata["height"], 2);
        let image = payload.image.unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(image.data)
            .unwrap();
        assert_eq!(bytes, png());
        assert_eq!(image.mime_type, "image/png");
        assert_eq!(
            payload.metadata["sha256"],
            hex::encode(Sha256::digest(&bytes))
        );
        assert_eq!(
            payload.metadata["source_location"]["printed_pages"],
            if format == "pdf" {
                json!("42")
            } else {
                Value::Null
            }
        );
        let table = get_payload(&vault, &book, "table:table-a").unwrap();
        assert!(table.image.is_none());
        assert_eq!(
            table.metadata["table_data"]["table_cells"][0]["text"],
            "Bridge"
        );
        assert_eq!(
            table.metadata["text"]
                .as_str()
                .unwrap()
                .matches("| Place |")
                .count(),
            1
        );
        assert!(
            table.metadata["text"]
                .as_str()
                .unwrap()
                .contains("School | 1950")
        );
        assert_eq!(table.metadata["provenance"]["source_ref"], "#/tables/0");
    }
}

#[test]
fn general_knowledge_passages_have_the_same_source_media_access() {
    let (_dir, vault, store, book, _) = fixture("docx");
    let path = vault.book_dir(&book.slug).join("blocks.jsonl");
    let source = std::fs::read_to_string(&path)
        .unwrap()
        .replace("Exercise 1", "Building history");
    std::fs::write(&path, source).unwrap();
    crate::rescan(&vault, &store).unwrap();
    let unit = store
        .chunks(book.id)
        .unwrap()
        .into_iter()
        .find(|unit| unit.kind == "explanation")
        .unwrap();
    assert!(unit.text.contains("School | 1950"));
    let payload = crate::unit_payload(&vault, &store, &unit.chunk_id, 60_000)
        .unwrap()
        .unwrap();
    assert_eq!(payload["kind"], "explanation");
    assert_eq!(payload["media"]["count"], 3);
    assert!(
        payload["media"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["relation"] == "unit_content")
    );
}

#[test]
fn graphic_only_positions_are_discoverable_with_pagination_without_text_units() {
    let (_dir, vault, store, book, _) = fixture("png");
    store.replace_chunks(book.id, &[]).unwrap();
    let first = list_payload(&vault, &book, None, 0, 2).unwrap();
    assert_eq!(first["count"], 4);
    assert_eq!(first["next_offset"], 2);
    let second = list_payload(&vault, &book, None, 2, 2).unwrap();
    assert!(second["next_offset"].is_null());
    let page = list_payload(&vault, &book, Some(3), 0, 50).unwrap();
    assert_eq!(page["items"][0]["media_id"], "page:3");
    assert_eq!(page["count"], 1);
    let actual = get_payload(&vault, &book, "page:3").unwrap();
    assert_eq!(actual.metadata["source_location"]["positions"], "3");
    assert!(actual.image.is_some());
    assert!(list_payload(&vault, &book, Some(0), 0, 50).is_err());
    assert!(get_payload(&vault, &book, "page:99").is_err());
}

#[test]
fn block_reference_matching_handles_hyphen_joins_and_split_tasks() {
    assert!(chunk_references_block(
        "Ein deutschfranzösisch Wörterbuch",
        "deutsch-"
    ));
    assert!(chunk_references_block(
        "Aufgabe 1: Nenne die Zutaten.",
        "Aufgabe 1: Nenne die Zutaten. Aufgabe 2: Erkläre sie."
    ));
    assert!(!chunk_references_block(
        "A changed extraction reused block numbers for other text.",
        "Exercise 1\nThe bridge was built in 1900. The school was built in 1950."
    ));
}

#[test]
fn stale_block_ids_only_offer_same_position_context() {
    let (_dir, vault, _store, book, mut chunks) = fixture("docx");
    let exercise = chunks
        .iter_mut()
        .find(|chunk| chunk.kind == "exercise")
        .unwrap();
    exercise.text = "A changed extraction reused block numbers for other text.".into();
    let context = unit_context(&vault, &book, exercise).unwrap();
    assert!(
        context["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["relation"] == "same_position")
    );
}

#[test]
fn media_paths_missing_files_and_byte_limits_are_enforced() {
    let (_dir, vault, _store, book, _) = fixture("pdf");
    let root = vault.book_dir(&book.slug);
    let image = root.join("figures/map.png");
    for invalid in [
        "../secret.png",
        "figures/../map.png",
        "C:/secret.png",
        "/secret.png",
        "figures\\map.png",
    ] {
        write_figures(
            &root.join("figures.json"),
            &[FigureRow {
                figure_id: "bad".into(),
                page: 1,
                path: invalid.into(),
                ..Default::default()
            }],
        )
        .unwrap();
        assert!(
            !list_payload(&vault, &book, Some(1), 0, 50).unwrap()["items"][0]["available"]
                .as_bool()
                .unwrap()
        );
        assert!(get_payload(&vault, &book, "worksheet-bad").is_err());
    }
    write_figures(
        &root.join("figures.json"),
        &[FigureRow {
            figure_id: "bad".into(),
            page: 1,
            path: "figures/map.png".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    std::fs::File::create(&image)
        .unwrap()
        .set_len(MAX_IMAGE_BYTES + 1)
        .unwrap();
    assert!(
        get_payload(&vault, &book, "worksheet-bad")
            .unwrap_err()
            .to_string()
            .contains("limit")
    );
    std::fs::write(&image, b"not an image").unwrap();
    assert!(get_payload(&vault, &book, "worksheet-bad").is_err());
    std::fs::remove_file(&image).unwrap();
    assert!(
        get_payload(&vault, &book, "worksheet-bad")
            .unwrap_err()
            .to_string()
            .contains("unavailable")
    );
    let mut unsafe_book = book.clone();
    unsafe_book.slug = "../other".into();
    assert!(list_payload(&vault, &unsafe_book, None, 0, 10).is_err());
}

#[cfg(unix)]
#[test]
fn media_rejects_symlinks_to_files_outside_the_material() {
    let (dir, vault, _store, book, _) = fixture("pdf");
    let root = vault.book_dir(&book.slug);
    let outside = dir.path().join("outside.png");
    std::fs::write(&outside, png()).unwrap();
    std::fs::remove_file(root.join("figures/map.png")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("figures/map.png")).unwrap();
    assert!(get_payload(&vault, &book, "worksheet-p0001-f01").is_err());
}

#[test]
fn legacy_native_table_cells_are_retrieved_without_reextraction() {
    let (_dir, vault, _store, book, _) = fixture("docx");
    let root = vault.book_dir(&book.slug);
    std::fs::write(root.join("blocks.jsonl"), json!({"block_id":"table","page":1,"type":"table","text":"| Bridge | 1900 |","source_ref":"#/tables/0"}).to_string()).unwrap();
    write_json_atomic(&root.join("docling.json"), &json!({"tables":[{"self_ref":"#/tables/0","data":{"table_cells":[{"text":"native cell","col_span":2}]}}],"pictures":[{"image":{"uri":"data:image/png;base64,not-read-as-media"}}]})).unwrap();
    let payload = get_payload(&vault, &book, "table:table").unwrap();
    assert_eq!(
        payload.metadata["table_data"]["table_cells"][0]["col_span"],
        2
    );
    assert!(payload.image.is_none());
}

#[test]
fn corrected_units_media_and_provenance_survive_bundle_rescan_and_image_exclusion() {
    let (dir, vault, store, book, mut chunks) = fixture("pptx");
    chunks[0].text = chunks[0]
        .text
        .replace("passive sentences", "corrected passive sentences");
    chunks[0].text_hash = crate::content_hash(&chunks[0].text);
    chunks[0].chunk_id = format!("worksheet-{}", &chunks[0].text_hash[..12]);
    store.replace_chunks(book.id, &chunks).unwrap();
    for include_images in [false, true] {
        let bundle = dir.path().join(format!("bundle-{include_images}"));
        let mut options = ExportOptions::new(&bundle);
        options.include_images = include_images;
        crate::export(&vault, &store, &options).unwrap();
        assert!(bundle.join("books/worksheet/source-blocks.jsonl").is_file());
        assert!(!bundle.join("books/worksheet/blocks.jsonl").exists());
        let imported = Vault::open(dir.path().join(format!("imported-{include_images}"))).unwrap();
        let cache = Store::open(imported.db_path()).unwrap();
        crate::import(&bundle, &imported, &cache, false).unwrap();
        crate::rescan(&imported, &cache).unwrap();
        let back = cache.chunk(&chunks[0].chunk_id).unwrap().unwrap();
        assert_eq!(back.text, chunks[0].text);
        assert_eq!(back.block_ids, chunks[0].block_ids);
        let figure = cache.find_figure("worksheet-p0001-f01").unwrap().unwrap().0;
        assert_eq!(
            figure.provenance.source_ref.as_deref(),
            Some("#/pictures/0")
        );
        assert_eq!(figure.provenance.caption_refs, ["#/texts/2"]);
        let payload = get_payload(&imported, &book, "worksheet-p0001-f01");
        assert_eq!(payload.is_ok(), include_images);
        assert_eq!(
            get_payload(&imported, &book, "table:table-a")
                .unwrap()
                .metadata["table_data"]["num_rows"],
            3
        );
    }
}

#[test]
fn chunk_block_ids_follow_splits_and_do_not_change_text_identity() {
    let (_dir, vault, _store, book, _) = fixture("pdf");
    let pages = read_blocks(&vault.book_dir(&book.slug).join("blocks.jsonl")).unwrap();
    let options = ChunkOptions {
        target_chars: 100,
        min_chars: 1,
        ..ChunkOptions::default()
    };
    let chunks = chunk_book(&book.slug, &pages, &options);
    let mut no_ids = pages.clone();
    for page in &mut no_ids {
        for block in &mut page.blocks {
            block.block_id = None;
        }
    }
    let old = chunk_book(&book.slug, &no_ids, &options);
    assert_eq!(
        chunks
            .iter()
            .map(|chunk| &chunk.chunk_id)
            .collect::<Vec<_>>(),
        old.iter().map(|chunk| &chunk.chunk_id).collect::<Vec<_>>()
    );
    let seen: Vec<_> = chunks
        .iter()
        .flat_map(|chunk| chunk.block_ids.iter().cloned())
        .collect();
    let expected: Vec<_> = pages
        .iter()
        .flat_map(|page| {
            page.blocks
                .iter()
                .filter_map(|block| block.block_id.clone())
        })
        .collect();
    assert_eq!(seen, expected);
}
