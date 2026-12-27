use super::*;

fn chunk(chapter: &str, pages: &str) -> Chunk {
    Chunk {
        chunk_id: format!("c-{chapter}-{pages}"),
        chapter: Some(chapter.to_string()),
        section: None,
        pages: pages.to_string(),
        kind: "explanation".into(),
        tokens: 10,
        text: "text".into(),
        text_hash: String::new(),
        printed_pages: None,
        exercise_label: None,
        solution_unit_id: None,
        pipeline_version: String::new(),
        block_ids: Vec::new(),
    }
}

#[test]
fn catalog_drops_untitled_and_ocr_noise_chapters() {
    let catalog = build(vec![CatalogBook {
        slug: "buch".into(),
        title: "Geschichte".into(),
        subject: "Geschichte".into(),
        grade: Some(9),
        grades: vec![9],
        language: "de".into(),
        chapters: vec![
            CatalogChapter {
                id: "1".into(),
                title: "Untitled".into(),
                pages: "1-2".into(),
                summary: None,
                ai_generated: false,
            },
            CatalogChapter {
                id: "2".into(),
                title: "Drlrl sar Joqus dr - J dnr 'I".into(),
                pages: "9-10".into(),
                summary: None,
                ai_generated: false,
            },
            CatalogChapter {
                id: "3".into(),
                title: "Die Potsdamer Konferenz".into(),
                pages: "10".into(),
                summary: None,
                ai_generated: false,
            },
        ],
    }]);
    assert_eq!(catalog.books[0].chapters.len(), 1);
    assert_eq!(
        catalog.books[0].chapters[0].title,
        "Die Potsdamer Konferenz"
    );
}

#[test]
fn chapters_from_chunks_keep_order_and_pages() {
    let chapters = chapters_from_chunks(&[
        chunk("Kapitel 1", "1"),
        chunk("Kapitel 1", "2-3"),
        chunk("Kapitel 2", "4"),
    ]);

    assert_eq!(chapters.len(), 2);
    assert_eq!(chapters[0].title, "Kapitel 1");
    assert_eq!(chapters[0].pages, "1-3");
    assert_eq!(chapters[1].title, "Kapitel 2");
    assert_eq!(chapters[1].pages, "4");
}

#[test]
fn topic_names_strip_numbering_and_skip_exercises() {
    assert_eq!(topic_name("Kapitel 3: Brüche").as_deref(), Some("Brüche"));
    assert_eq!(
        topic_name("4.2 Übungen").as_deref(),
        None,
        "exercise chapters are not topics"
    );
    assert_eq!(topic_name("2.2 Lösungen").as_deref(), None);
    assert_eq!(
        topic_name("Kapitel 2: Photosynthese").as_deref(),
        Some("Photosynthese")
    );
    assert_eq!(
        topic_name("Protestbewegungen im 19. Jahrhundert").as_deref(),
        Some("Protestbewegungen im 19. Jahrhundert")
    );
    assert_eq!(
        topic_name("Resolution und Unabhängigkeit").as_deref(),
        Some("Resolution und Unabhängigkeit")
    );
    assert_eq!(topic_name("Tests und Prüfungen").as_deref(), None);
    // Preserve years and year ranges in history chapter titles.
    assert_eq!(
        topic_name("1945–1989: Deutschland nach dem Krieg").as_deref(),
        Some("1945–1989: Deutschland nach dem Krieg")
    );
    assert_eq!(
        topic_name("1492 Entdeckung Amerikas").as_deref(),
        Some("1492 Entdeckung Amerikas")
    );
    assert_eq!(
        topic_name("800 Karl der Große").as_deref(),
        Some("800 Karl der Große")
    );
    assert_eq!(topic_name("101. Einführung").as_deref(), Some("Einführung"));
}

#[test]
fn spelling_variants_cluster_as_one_topic() {
    assert!(same_topic("Photosynthese", "Fotosynthese"));
    assert!(same_topic("Lineare Funktionen", "Lineare Funktion"));
    assert!(!same_topic("Brüche", "Dezimalzahlen"));
    assert!(!same_topic("Satz", "Salz"));
}

#[test]
fn manual_merges_join_unrelated_titles() {
    let books = vec![CatalogBook {
        slug: "math".into(),
        title: "Mathematik 6".into(),
        subject: "mathematics".into(),
        grade: Some(6),
        grades: Vec::new(),
        language: "de".into(),
        chapters: vec![
            CatalogChapter {
                id: "chapter-01".into(),
                title: "Kapitel 1: Bruchrechnung".into(),
                pages: "1-4".into(),
                summary: Some("Brüche".into()),
                ai_generated: true,
            },
            CatalogChapter {
                id: "chapter-02".into(),
                title: "Kapitel 2: Brüche".into(),
                pages: "5-8".into(),
                summary: Some("Brüche".into()),
                ai_generated: true,
            },
        ],
    }];
    let mut catalog = build(books);
    assert_eq!(catalog.topics.len(), 2, "titles are not lexically similar");

    let mut overrides = CatalogOverrides::default();
    overrides.add_merge("Brüche", "Bruchrechnung");
    assert_eq!(overrides.merges, vec![vec!["Brüche", "Bruchrechnung"]]);
    apply_overrides(&mut catalog, &overrides);

    assert_eq!(catalog.topics.len(), 1);
    assert_eq!(catalog.topics[0].name, "Brüche");
    assert_eq!(catalog.topics[0].books.len(), 2);
}

#[test]
fn merge_groups_combine_and_can_be_removed() {
    let mut overrides = CatalogOverrides::default();
    overrides.add_merge("Brüche", "Bruchrechnung");
    overrides.add_merge("Dezimalzahlen", "Dezimalbrüche");
    overrides.add_merge("Brüche", "Dezimalzahlen");

    assert_eq!(
        overrides.merges,
        vec![vec![
            "Brüche",
            "Bruchrechnung",
            "Dezimalzahlen",
            "Dezimalbrüche"
        ]]
    );

    overrides.remove_name("Bruchrechnung");
    assert_eq!(
        overrides.merges,
        vec![vec!["Brüche", "Dezimalzahlen", "Dezimalbrüche"]]
    );
    overrides.remove_group("Brüche");
    assert!(overrides.merges.is_empty());
}

#[test]
fn synthesis_survives_an_unchanged_rebuild() {
    let books = vec![CatalogBook {
        slug: "bio".into(),
        title: "Biologie 6".into(),
        subject: "biology".into(),
        grade: Some(6),
        grades: Vec::new(),
        language: "de".into(),
        chapters: vec![CatalogChapter {
            id: "chapter-01".into(),
            title: "Kapitel 2: Photosynthese".into(),
            pages: "2-4".into(),
            summary: Some("Photosynthese".into()),
            ai_generated: true,
        }],
    }];
    let mut previous = build(books.clone());
    previous.topics[0].synthesis = Some("overview".into());
    previous.topics[0].synthesis_ai_generated = true;

    let mut catalog = build(books);
    carry_over_synthesis(&mut catalog, &previous);
    assert_eq!(catalog.topics[0].synthesis.as_deref(), Some("overview"));
    assert!(catalog.topics[0].synthesis_ai_generated);
}

#[test]
fn changed_references_drop_synthesis_and_its_ai_flag() {
    let mut previous = Catalog::default();
    previous.topics.push(CatalogTopic {
        name: "Fractions".into(),
        synthesis: Some("old overview".into()),
        synthesis_ai_generated: true,
        books: vec![TopicRef {
            book_slug: "math".into(),
            book_title: "Math 6".into(),
            chapter: "Fractions".into(),
            pages: "1-4".into(),
            summary: Some("old summary".into()),
        }],
        ..Default::default()
    });
    let changes: [fn(&mut TopicRef); 4] = [
        |r| r.book_title = "Renamed book".into(),
        |r| r.chapter = "New chapter".into(),
        |r| r.pages = "5-8".into(),
        |r| r.summary = Some("reviewed summary".into()),
    ];
    for change in changes {
        let mut next = previous.clone();
        next.topics[0].synthesis = None;
        next.topics[0].synthesis_ai_generated = false;
        change(&mut next.topics[0].books[0]);
        carry_over_synthesis(&mut next, &previous);
        assert!(next.topics[0].synthesis.is_none());
        assert!(!next.topics[0].synthesis_ai_generated);
    }
}

#[test]
fn topics_group_across_books_and_sort_by_coverage() {
    let books = vec![
        CatalogBook {
            slug: "bio".into(),
            title: "Biologie 6".into(),
            subject: "biology".into(),
            grade: Some(6),
            grades: Vec::new(),
            language: "de".into(),
            chapters: vec![
                CatalogChapter {
                    id: "chapter-00".into(),
                    title: "Biologie 6".into(),
                    pages: "1".into(),
                    summary: Some("overview".into()),
                    ai_generated: true,
                },
                CatalogChapter {
                    id: "chapter-01".into(),
                    title: "Kapitel 2: Photosynthese".into(),
                    pages: "2-4".into(),
                    summary: Some("Photosynthese".into()),
                    ai_generated: true,
                },
                CatalogChapter {
                    id: "chapter-02".into(),
                    title: "2.1 Übungen".into(),
                    pages: "3".into(),
                    summary: None,
                    ai_generated: false,
                },
            ],
        },
        CatalogBook {
            slug: "chem".into(),
            title: "Chemie 7".into(),
            subject: "chemistry".into(),
            grade: Some(7),
            grades: Vec::new(),
            language: "de".into(),
            chapters: vec![CatalogChapter {
                id: "chapter-01".into(),
                title: "Kapitel 5: Photosynthese".into(),
                pages: "9-10".into(),
                summary: Some("Chemie der Photosynthese".into()),
                ai_generated: true,
            }],
        },
    ];

    let catalog = build(books);
    assert_eq!(catalog.books.len(), 2);
    assert_eq!(catalog.topics.len(), 1);
    assert_eq!(catalog.topics[0].name, "Photosynthese");
    assert_eq!(catalog.topics[0].books.len(), 2);
    assert!(render_markdown(&catalog).contains("## Topics"));
    assert!(render_markdown(&catalog).contains("### Photosynthese"));
}

fn legacy_same_topic(a: &str, b: &str) -> bool {
    let a = normalize_topic(a);
    let b = normalize_topic(b);
    if a == b {
        return true;
    }
    let shortest = a.chars().count().min(b.chars().count());
    if shortest < 5 {
        return false;
    }
    let distance = levenshtein(&a, &b);
    if (shortest >= 8 && distance <= 2) || distance <= 1 {
        return true;
    }
    let a: std::collections::HashSet<&str> = a.split_whitespace().collect();
    let b: std::collections::HashSet<&str> = b.split_whitespace().collect();
    a.intersection(&b).count() as f32 / a.union(&b).count().max(1) as f32 >= 0.6
}

fn legacy_topics(books: &[CatalogBook]) -> Vec<CatalogTopic> {
    let mut topics: Vec<CatalogTopic> = Vec::new();
    for book in books {
        for chapter in &book.chapters {
            let Some(name) = topic_name(&chapter.title) else {
                continue;
            };
            if name.eq_ignore_ascii_case(&book.title)
                || book.title.to_lowercase().starts_with(&name.to_lowercase())
                || topic_key(&name).is_empty()
            {
                continue;
            }
            let reference = TopicRef {
                book_slug: book.slug.clone(),
                book_title: book.title.clone(),
                chapter: chapter.title.clone(),
                pages: chapter.pages.clone(),
                summary: chapter.summary.clone(),
            };
            if let Some(topic) = topics
                .iter_mut()
                .find(|topic| legacy_same_topic(&topic.name, &name))
            {
                if !topic
                    .books
                    .iter()
                    .any(|r| r.book_slug == book.slug && r.chapter == chapter.title)
                {
                    topic.books.push(reference);
                }
            } else {
                topics.push(CatalogTopic {
                    slug: crate::slugify(&name),
                    name,
                    books: vec![reference],
                    synthesis: None,
                    synthesis_ai_generated: false,
                });
            }
        }
    }
    sort_topics(&mut topics);
    topics
}

#[test]
fn bounded_distance_matches_full_unicode_edit_distance() {
    let mut words = vec![String::new()];
    let mut layer = vec![String::new()];
    for _ in 0..4 {
        layer = layer
            .iter()
            .flat_map(|prefix| ['a', 'b', 'é'].map(|c| format!("{prefix}{c}")))
            .collect();
        words.extend(layer.clone());
    }
    words.extend(
        [
            "Photosynthese",
            "Fotosynthese",
            "xyzdefghij",
            "xbcdefghij",
            "abcdefghij",
            "三角形",
            "三角型",
        ]
        .map(str::to_string),
    );
    for a in &words {
        for b in &words {
            let distance = levenshtein(a, b);
            for limit in 0..=2 {
                assert_eq!(
                    edits_within(
                        &a.chars().collect::<Vec<_>>(),
                        &b.chars().collect::<Vec<_>>(),
                        limit
                    ),
                    distance <= limit,
                    "{a:?}, {b:?}, limit {limit}"
                );
            }
        }
    }
}

#[test]
fn cached_matcher_preserves_legacy_normalization_thresholds_and_token_sets() {
    let names = [
        "Satz",
        "Salz",
        "Brüche",
        "BRUECHE",
        "Straße",
        "Strasse",
        "Photosynthese",
        "Fotosynthese",
        "Lineare Funktionen",
        "Lineare Funktion",
        "Geometry of triangles",
        "Triangles geometry",
        "geometry geometry triangles",
        "a b c",
        "a b",
        "",
        "#",
        "İstanbul",
        "istanbul",
        "三角形の面積",
        "三角型の面積",
    ];
    for a in names {
        for b in names {
            assert_eq!(same_topic(a, b), legacy_same_topic(a, b), "{a} / {b}");
        }
    }
}

#[test]
fn optimized_catalog_is_identical_to_legacy_grouping_and_citations() {
    let names = [
        "Photosynthese",
        "Fotosynthese",
        "Brüche",
        "Bruchrechnung",
        "Lineare Funktionen",
        "Lineare Funktion",
        "Satz",
        "Salz",
        "Geometry of triangles",
        "Triangles geometry",
        "Übungen",
        "###",
    ];
    let books = (0..24)
        .map(|index| CatalogBook {
            slug: format!("book-{index}"),
            title: format!("Book {index}"),
            subject: "subject".into(),
            grade: Some(6),
            grades: Vec::new(),
            language: "de".into(),
            chapters: (0..16)
                .map(|chapter| CatalogChapter {
                    id: format!("chapter-{chapter}"),
                    title: if chapter < names.len() {
                        names[(index + chapter) % names.len()].into()
                    } else {
                        format!(
                            "Topic {}",
                            &crate::content_hash(&format!("{index}/{chapter}"))[..16]
                        )
                    },
                    pages: format!("{chapter}-{}", chapter + 1),
                    summary: Some(format!("summary {index}/{chapter}")),
                    ai_generated: true,
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        serde_json::to_value(build_topics(&books)).unwrap(),
        serde_json::to_value(legacy_topics(&books)).unwrap()
    );
}

#[test]
fn memoized_aliases_do_not_make_fuzzy_grouping_transitive() {
    let names = [
        "abcdefghij",
        "xbcdefghij",
        "xyzdefghij",
        "xbcdefghij",
        "xyzdefghij",
    ];
    assert!(same_topic(names[0], names[1]));
    assert!(same_topic(names[1], names[2]));
    assert!(!same_topic(names[0], names[2]));
    let books = vec![CatalogBook {
        title: "Book".into(),
        slug: "book".into(),
        chapters: names
            .into_iter()
            .enumerate()
            .map(|(i, title)| CatalogChapter {
                title: title.into(),
                id: i.to_string(),
                pages: i.to_string(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }];
    let topics = build_topics(&books);
    assert_eq!(topics.len(), 2);
    assert_eq!(
        serde_json::to_value(topics).unwrap(),
        serde_json::to_value(legacy_topics(&books)).unwrap()
    );
}

#[test]
fn controlled_catalog_can_cancel_during_topic_grouping() {
    let active = std::cell::Cell::new(true);
    let books = vec![CatalogBook {
        title: "Book".into(),
        chapters: (0..100)
            .map(|i| CatalogChapter {
                title: format!("Topic {}", &crate::content_hash(&i.to_string())[..16]),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }];
    let result = build_with_control(books, &|| active.get(), &mut |_, _| active.set(false));
    assert!(result.unwrap_err().to_string().contains("canceled"));
}

#[test]
fn frequency_pruning_preserves_all_small_title_matches() {
    let mut names = vec!["Topic ".to_string()];
    let mut layer = names.clone();
    for _ in 0..4 {
        layer = layer
            .iter()
            .flat_map(|prefix| ['a', 'b', 'é'].map(|ch| format!("{prefix}{ch}")))
            .collect();
        names.extend(layer.clone());
    }
    for a in &names {
        for b in &names {
            assert_eq!(same_topic(a, b), legacy_same_topic(a, b), "{a}/{b}");
        }
    }
}

#[test]
fn indexed_synthesis_keeps_first_matching_normalized_name_and_references() {
    let mut wrong = CatalogTopic {
        name: "BRUECHE".into(),
        synthesis: Some("wrong references".into()),
        books: vec![TopicRef {
            book_slug: "other".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut right = wrong.clone();
    right.name = "Brüche".into();
    right.books[0].book_slug = "wanted".into();
    right.synthesis = Some("correct overview".into());
    right.synthesis_ai_generated = true;
    let mut next = Catalog {
        topics: vec![CatalogTopic {
            name: "Brueche".into(),
            books: right.books.clone(),
            ..Default::default()
        }],
        ..Default::default()
    };
    wrong.synthesis_ai_generated = false;
    carry_over_synthesis(
        &mut next,
        &Catalog {
            topics: vec![wrong, right],
            ..Default::default()
        },
    );
    assert_eq!(
        next.topics[0].synthesis.as_deref(),
        Some("correct overview")
    );
    assert!(next.topics[0].synthesis_ai_generated);
}

#[test]
fn catalog_writer_lock_rejects_a_second_writer_until_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    let first = catalog_write_guard(&vault).unwrap();
    assert!(catalog_write_guard(&vault).is_err());
    drop(first);
    assert!(catalog_write_guard(&vault).is_ok());
}
