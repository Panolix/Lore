use super::*;

fn heading(text: &str, level: u8) -> Block {
    Block {
        block_id: None,
        text: text.to_string(),
        size: 18.0,
        bold: true,
        heading: true,
        level,
        is_table: false,
    }
}

fn body(text: &str) -> Block {
    Block {
        block_id: None,
        text: text.to_string(),
        size: 10.0,
        bold: false,
        heading: false,
        level: 0,
        is_table: false,
    }
}

fn table_block(text: &str) -> Block {
    Block {
        block_id: None,
        text: text.to_string(),
        size: 10.0,
        bold: false,
        heading: false,
        level: 0,
        is_table: true,
    }
}

fn page(number: u32, blocks: Vec<Block>) -> PageDoc {
    PageDoc {
        page: number,
        printed_page: None,
        ocr: false,
        width: 595.0,
        height: 842.0,
        blocks,
    }
}

#[test]
fn keeps_sections_separate_and_classifies() {
    let pages = vec![
        page(
            1,
            vec![
                heading("Chapter 3 Fractions", 1),
                body(
                    "A fraction represents a part of a whole. "
                        .repeat(10)
                        .as_str(),
                ),
            ],
        ),
        page(
            2,
            vec![
                heading("3.2 Exercises", 2),
                body("1. Add 1/2 and 1/3. ".repeat(12).as_str()),
            ],
        ),
    ];

    let chunks = chunk_book("math6", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].kind, "explanation");
    assert_eq!(chunks[1].kind, "exercise");
    assert_eq!(chunks[1].chapter.as_deref(), Some("Chapter 3 Fractions"));
    assert_eq!(chunks[1].pages, "2");
}

#[test]
fn records_page_ranges_across_pages() {
    let long = "Sentence about fractions that keeps going. ".repeat(20);
    let pages = vec![
        page(7, vec![heading("Fractions", 1), body(&long)]),
        page(8, vec![body(&long)]),
    ];

    let chunks = chunk_book("math6", &pages, &ChunkOptions::default());
    assert!(chunks.iter().any(|chunk| chunk.pages.contains('-')));
}

#[test]
fn consecutive_level_one_headings_keep_the_chapter_and_attach_the_subunit() {
    let pages = vec![page(
        209,
        vec![
            heading("Chapter 5 The UK - a Kingdom United?", 1),
            heading("A1 Dangerous books p.97", 1),
            heading("4 Creative writing", 2),
            body(&"Write the dialogue between the footman and his wife. ".repeat(3)),
        ],
    )];
    let chunks = chunk_book("book", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 1);
    assert_eq!(
        chunks[0].chapter.as_deref(),
        Some("Chapter 5 The UK - a Kingdom United?")
    );
    assert!(chunks[0].text.contains("Chapter 5 The UK"));
    assert!(chunks[0].text.contains("A1 Dangerous books p.97"));
    assert!(
        chunks[0]
            .section
            .as_deref()
            .unwrap_or("")
            .contains("4 Creative writing")
    );
}

#[test]
fn keeps_consecutive_headings_in_the_following_chunk() {
    let pages = vec![page(
        1,
        vec![
            heading("Because of Winn-Dixie by Kate DiCamillo", 2),
            heading("Chapter One", 2),
            body(&"Story text that is long enough to keep the chunk. ".repeat(4)),
        ],
    )];

    let chunks = chunk_book("book", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 1);
    assert!(
        chunks[0]
            .text
            .starts_with("Because of Winn-Dixie by Kate DiCamillo")
    );
    assert!(chunks[0].text.contains("Chapter One"));
    assert_eq!(
        chunks[0].section.as_deref(),
        Some("Because of Winn-Dixie by Kate DiCamillo - Chapter One")
    );
}

#[test]
fn keeps_heading_before_subminimal_fragment_and_next_heading() {
    let pages = vec![page(
        226,
        vec![
            heading("GF 19 Adverbs of manner", 2),
            body("a) Use"),
            heading("Gebrauch", 2),
            body(&"Adverbien beschreiben, wie etwas geschieht. ".repeat(4)),
        ],
    )];

    let chunks = chunk_book("book", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0].text.contains("GF 19 Adverbs of manner"));
    assert!(chunks[0].text.contains("Gebrauch"));
    assert_eq!(
        chunks[0].section.as_deref(),
        Some("GF 19 Adverbs of manner - Gebrauch")
    );
}

#[test]
fn consecutive_heading_run_keeps_the_most_descriptive_section_title() {
    let pages = vec![page(
        219,
        vec![
            heading("Unit 5", 2),
            heading("GF 11 The will-future Das Futur mit will", 2),
            heading("a) Use", 2),
            heading("Gebrauch", 2),
            body(&"Du verwendest das Futur mit will für die Zukunft. ".repeat(3)),
        ],
    )];
    let chunks = chunk_book("book", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 1);
    assert_eq!(
        chunks[0].section.as_deref(),
        Some("Unit 5 - GF 11 The will-future Das Futur mit will - a) Use - Gebrauch")
    );
    assert!(chunks[0].text.contains("Gebrauch"));
}

#[test]
fn drops_heading_only_sections() {
    let pages = vec![page(
        1,
        vec![
            heading("Answers", 2),
            heading("Chapter 4", 1),
            body(&"Text. ".repeat(60)),
        ],
    )];

    let chunks = chunk_book("book", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].chapter.as_deref(), Some("Chapter 4"));
}

#[test]
fn keeps_short_sections() {
    let pages = vec![page(
        7,
        vec![
            heading("Kapitel 4: Dezimalzahlen", 1),
            body(
                "Dezimalzahlen sind eine andere Schreibweise für Brüche mit den Nennern 10, 100 oder 1000.",
            ),
        ],
    )];

    let chunks = chunk_book("math6", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].pages, "7");
    assert_eq!(chunks[0].kind, "explanation");
}

#[test]
fn identifiers_are_stable_and_content_addressed() {
    let pages = vec![page(
        4,
        vec![heading("Intro", 1), body(&"Word ".repeat(80))],
    )];
    let first = chunk_book("bio", &pages, &ChunkOptions::default());
    let second = chunk_book("bio", &pages, &ChunkOptions::default());
    assert_eq!(first[0].chunk_id, second[0].chunk_id);
    assert!(first[0].chunk_id.starts_with("bio-"));
    assert!(!first[0].text_hash.is_empty());

    let changed = vec![page(
        4,
        vec![heading("Intro", 1), body(&"Different ".repeat(80))],
    )];
    let third = chunk_book("bio", &changed, &ChunkOptions::default());
    assert_ne!(first[0].chunk_id, third[0].chunk_id);
}

#[test]
fn classifier_does_not_match_compounds() {
    assert_eq!(
        classify(Some("Lösungsmengen"), Some("Quadratische Gleichungen")),
        "explanation"
    );
    assert_eq!(
        classify(Some("Grundbegriffe"), Some("Einführung")),
        "explanation"
    );
    assert_eq!(classify(Some("Examen"), None), "explanation");
    assert_eq!(classify(Some("Example"), None), "explanation");
    assert_eq!(classify(Some("Lösungen"), None), "solution");
    assert_eq!(classify(Some("Lösungen zu den Aufgaben"), None), "solution");
    assert_eq!(classify(Some("Lösung für Aufgabe 5"), None), "solution");
    assert_eq!(
        classify(Some("Frieden – die einzige Lösung für die Zukunft"), None),
        "explanation"
    );
    assert_eq!(classify(Some("Aufgaben"), None), "exercise");
}

#[test]
fn printed_pages_and_solution_links_are_recorded() {
    let mut exercise_page = page(
        4,
        vec![
            heading("Übungen", 2),
            body("Aufgabe 5.4\nAddiere 1/2 und 1/3. Erkläre dein Ergebnis."),
        ],
    );
    exercise_page.printed_page = Some("78".into());
    let mut solution_page = page(
        9,
        vec![
            heading("Lösungen", 2),
            body("5.4\nDie Lösung ist 5/6, weil die Nenner gleichnamig gemacht werden."),
        ],
    );
    solution_page.printed_page = Some("83".into());

    let chunks = chunk_book(
        "math",
        &[exercise_page, solution_page],
        &ChunkOptions::default(),
    );
    let exercise = chunks
        .iter()
        .find(|chunk| chunk.kind == "exercise")
        .unwrap();
    let solution = chunks
        .iter()
        .find(|chunk| chunk.kind == "solution")
        .unwrap();

    assert_eq!(exercise.printed_pages.as_deref(), Some("78"));
    assert_eq!(exercise.exercise_label.as_deref(), Some("5.4"));
    assert_eq!(solution.printed_pages.as_deref(), Some("83"));
    assert_eq!(solution.exercise_label.as_deref(), Some("5.4"));
    assert_eq!(
        solution.solution_unit_id.as_deref(),
        Some(exercise.chunk_id.as_str())
    );
    assert_eq!(exercise.pipeline_version, PIPELINE_VERSION);
}

#[test]
fn numbered_body_is_an_exercise() {
    let pages = vec![page(
        3,
        vec![
            heading("Wiederholung", 2),
            body("1. Addiere die Brüche.\n2. Kürze das Ergebnis.\n3. Vergleiche."),
        ],
    )];
    let chunks = chunk_book("math", &pages, &ChunkOptions::default());
    assert_eq!(chunks[0].kind, "exercise");
}

#[test]
fn numbered_history_chronology_is_not_misclassified_as_exercise() {
    let pages = vec![page(
        12,
        vec![
            heading("Französische Revolution", 1),
            body("1. 1789 Sturm auf die Bastille.\n2. 1791 Verfassung.\n3. 1793 Hinrichtung."),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert_eq!(chunks[0].kind, "explanation");
}

#[test]
fn multi_exercise_blocks_split_and_solutions_scope_by_chapter() {
    let pages = vec![
        page(
            1,
            vec![
                heading("Chapter 1", 1),
                body("Exercise 1\nComplete the sentences with the passive."),
                body("Exercise 2\nRewrite the newspaper report in the passive."),
            ],
        ),
        page(
            2,
            vec![
                heading("Chapter 2", 1),
                body("Exercise 1\nCompare the two maps from 1848."),
            ],
        ),
        page(
            3,
            vec![
                heading("Solutions", 2),
                body("Exercise 1\nMap A shows Prussia before unification."),
            ],
        ),
    ];
    let chunks = chunk_book("eng", &pages, &ChunkOptions::default());
    let ch1_ex1 = chunks
        .iter()
        .find(|c| {
            c.chapter.as_deref() == Some("Chapter 1") && c.exercise_label.as_deref() == Some("p1.1")
        })
        .unwrap();
    let ch1_ex2 = chunks
        .iter()
        .find(|c| {
            c.chapter.as_deref() == Some("Chapter 1") && c.exercise_label.as_deref() == Some("p1.2")
        })
        .unwrap();
    let ch2_ex1 = chunks
        .iter()
        .find(|c| {
            c.chapter.as_deref() == Some("Chapter 2") && c.exercise_label.as_deref() == Some("p2.1")
        })
        .unwrap();
    let sol = chunks.iter().find(|c| c.kind == "solution").unwrap();
    assert_ne!(ch1_ex1.chunk_id, ch1_ex2.chunk_id);
    assert_eq!(
        sol.solution_unit_id.as_deref(),
        Some(ch2_ex1.chunk_id.as_str())
    );
    assert_eq!(sol.exercise_label.as_deref(), Some("p2.1"));
}

#[test]
fn merged_inline_numbered_tasks_split_and_scope_to_printed_page() {
    let mut exercise_page = page(
        227,
        vec![
            heading("Heutige Bewertungen", 2),
            body(
                "1 Untersucht die Darstellungen zur Dolchstoßlegende in diesem Kapitel. \
                 Prüft, was sie aussagen wollen. 2 Bewertet das Zitat des Parteisekretärs \
                 auf Seite 214 vor dem Hintergrund der Aussage von M1.",
            ),
            body("3 Lest den Text der SPD-Darstellung und prüft die politische Aussage."),
            body("5 Erarbeitet euch einen kleinen Vortrag zum Umgang mit Ereignissen."),
            body("4 Vergleicht das Plakat der Volkspartei mit der SPD-Darstellung."),
        ],
    );
    exercise_page.printed_page = Some("225".into());
    let chunks = chunk_book("hist", &[exercise_page], &ChunkOptions::default());
    let exercises: Vec<&Chunk> = chunks
        .iter()
        .filter(|chunk| chunk.kind == "exercise")
        .collect();
    assert_eq!(exercises.len(), 5);
    let labels: HashSet<&str> = exercises
        .iter()
        .filter_map(|chunk| chunk.exercise_label.as_deref())
        .collect();
    assert_eq!(
        labels,
        HashSet::from(["225.1", "225.2", "225.3", "225.4", "225.5"])
    );
    let first = exercises
        .iter()
        .find(|chunk| chunk.exercise_label.as_deref() == Some("225.1"))
        .unwrap();
    assert!(first.text.contains("1 Untersucht"));
    assert!(!first.text.contains("2 Bewertet"));
    let second = exercises
        .iter()
        .find(|chunk| chunk.exercise_label.as_deref() == Some("225.2"))
        .unwrap();
    assert!(second.text.starts_with("2 Bewertet"));
}

#[test]
fn numbered_non_task_lists_are_not_split_as_exercises() {
    let pages = vec![page(
        20,
        vec![
            heading("Kapitel 1", 1),
            body(
                "1 Beschreibt die Entwicklung der Stadt. Die Zahlen zeigen Folgendes. \
                 2 Millionen Menschen lebten dort 1920. 3 Jahre später sank die Zahl.",
            ),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0].text.contains("2 Millionen Menschen"));
}

#[test]
fn question_and_reader_address_numbered_tasks_split_and_keep_sequence() {
    let mut exercise_page = page(
        209,
        vec![
            heading("Bismarck-Verehrung", 2),
            body(
                "1 Betrachtet die Standbilder genauer. Wie wird Bismarck dargestellt? \
                 2 Es hat Überlegungen gegeben, eine neue Statue aufzustellen. Diskutiert, \
                 ob man das tun sollte. Macht euch auch Gedanken darüber, wie ein Denkmal",
            ),
            body("aussehen könnte."),
            body("3 Stellt fest, welche Formen der Verehrung es in eurer Gegend gab."),
            body("4 Warum war die Bundesrepublik zu Krediten bereit? Diskutiert die Folgen."),
        ],
    );
    exercise_page.printed_page = Some("207".into());
    let chunks = chunk_book("hist", &[exercise_page], &ChunkOptions::default());
    let exercises: Vec<&Chunk> = chunks
        .iter()
        .filter(|chunk| chunk.kind == "exercise")
        .collect();
    assert_eq!(exercises.len(), 4);
    let labels: Vec<&str> = exercises
        .iter()
        .filter_map(|chunk| chunk.exercise_label.as_deref())
        .collect();
    assert_eq!(labels, vec!["207.1", "207.2", "207.3", "207.4"]);
    let second = exercises
        .iter()
        .find(|chunk| chunk.exercise_label.as_deref() == Some("207.2"))
        .unwrap();
    assert!(second.text.contains("2 Es hat Überlegungen"));
    assert!(second.text.contains("aussehen könnte."));
    let fourth = exercises
        .iter()
        .find(|chunk| chunk.exercise_label.as_deref() == Some("207.4"))
        .unwrap();
    assert!(fourth.text.contains("4 Warum war"));
}

#[test]
fn numbered_captions_and_step_lists_are_not_exercises() {
    let pages = vec![page(
        119,
        vec![
            heading("Kapitel 3", 1),
            body("3 Wer fordert einen New Deal? Karikatur, 1931."),
            body("1 Arbeit suchender Amerikaner. Foto, um 1932."),
            body(
                "1. Fragen zum Text\nWovon berichtet der Text?\n\
                 2. Fragen zum Verfasser\nWelche Informationen enthält der Text?",
            ),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert!(chunks.iter().all(|chunk| chunk.kind != "exercise"));
    assert!(chunks.iter().all(|chunk| chunk.exercise_label.is_none()));
}

#[test]
fn ocr_misspelled_imperative_is_tolerated() {
    let pages = vec![page(
        144,
        vec![
            heading("Kriege", 2),
            body("1 Beschreibt anhand der Karten die territoriale Entwicklung."),
            body("2 Frarbeitet anhand der Quelle, wie die Israelis ihr Recht begründeten."),
            body("3 Informiert euch über Ursache und Verlauf der Kriege."),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    let labels: Vec<&str> = chunks
        .iter()
        .filter(|chunk| chunk.kind == "exercise")
        .filter_map(|chunk| chunk.exercise_label.as_deref())
        .collect();
    assert_eq!(labels, vec!["p144.1", "p144.2", "p144.3"]);
}

#[test]
fn toc_fragments_with_page_numbers_are_not_exercises() {
    let pages = vec![page(
        7,
        vec![body(
            "1. Aufgaben und Übungen 156\n\
             2. Jugend von 1900 bis 1945 158\n\
             3. Gleichgeschaltete Jugend 160\n\
             4. Jugend in Ostdeutschland 162\n\
             5. Jugendorganisationen der DDR 164",
        )],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert!(chunks.iter().all(|chunk| chunk.kind != "exercise"));
}

#[test]
fn pure_table_blocks_classify_as_table_without_heading_keyword() {
    let pages = vec![page(
        4,
        vec![
            heading("Population 1800-1900", 1),
            table_block(
                "| City | 1800 | 1900 |\n| --- | --- | --- |\n| Berlin | 172000 | 1888000 |",
            ),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert_eq!(chunks[0].kind, "table");
}

#[test]
fn tiny_fragments_do_not_merge_across_section_headings() {
    let pages = vec![page(
        4,
        vec![
            heading("Kapitel 1", 1),
            body(&"Ein vollständiger Absatz mit genug Inhalt. ".repeat(5)),
            heading("Schaubild", 2),
            body("Anteil in Prozent, 2015"),
            heading("Nächster Abschnitt", 2),
            body(&"Fortsetzung des Abschnitts mit erklärendem Text. ".repeat(4)),
        ],
    )];
    let chunks = chunk_book("math", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 3, "{chunks:?}");
    let middle = &chunks[1];
    assert!(middle.text.starts_with("Schaubild"));
    assert!(middle.text.contains("Anteil in Prozent, 2015"));
    assert_eq!(middle.section.as_deref(), Some("Schaubild"));
    let third = &chunks[2];
    assert!(third.text.starts_with("Nächster Abschnitt"));
    assert!(third.text.contains("Fortsetzung des Abschnitts"));
    assert_eq!(third.pages, "4");
    assert_eq!(third.chapter.as_deref(), Some("Kapitel 1"));
}

#[test]
fn mid_page_level_one_headings_stay_sections_inside_the_chapter() {
    let pages = vec![
        page(
            4,
            vec![
                heading("Kapitel 1: Brüche", 1),
                body(&"Ein Absatz zur Einführung in das Kapitel. ".repeat(4)),
            ],
        ),
        page(
            5,
            vec![
                body(&"Noch mehr Text aus dem laufenden Kapitel. ".repeat(4)),
                heading("Rechenregeln im Überblick", 1),
                body(&"Brüche werden gleichnamig gemacht. ".repeat(4)),
            ],
        ),
    ];
    let chunks = chunk_book("math", &pages, &ChunkOptions::default());
    assert!(
        chunks
            .iter()
            .all(|chunk| chunk.chapter.as_deref() == Some("Kapitel 1: Brüche"))
    );
    assert!(
        chunks
            .iter()
            .any(|chunk| chunk.section.as_deref() == Some("Rechenregeln im Überblick"))
    );
}

#[test]
fn cornelsen_imperative_exercise_splits_and_classifies_while_chronology_stays_explanation() {
    let pages = vec![page(
        11,
        vec![
            heading("Pläne der Alliierten", 1),
            body("Stalin wollte einen Schutzgürtel benachbarter Staaten."),
            body("1 Stellt in einer Liste die verschiedenen Ziele der Alliierten gegeneinander."),
            body("7.Oktober 1949: Gründung der DDR."),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert_eq!(chunks[0].kind, "explanation");
    assert_eq!(chunks[0].chapter.as_deref(), Some("Pläne der Alliierten"));
    assert_eq!(chunks[1].kind, "exercise");
    assert_eq!(chunks[1].exercise_label.as_deref(), Some("p11.1"));
}

#[test]
fn table_of_contents_never_classifies_as_exercise() {
    let pages = vec![page(
        6,
        vec![body("Inhaltsverzeichnis\n1. Die Mauer\n6\n2. Potsdam\n8")],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert_eq!(chunks[0].kind, "explanation");
}

#[test]
fn joins_soft_hyphenated_word_across_adjacent_blocks() {
    let pages = vec![page(
        11,
        vec![
            heading("Potsdam", 1),
            body("1945: Abschluss des Pots-"),
            body("damer Abkommens in Berlin."),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert!(chunks[0].text.contains("Abschluss des Potsdamer Abkommens"));
    assert!(!chunks[0].text.contains("Pots-"));
}

#[test]
fn hyphenated_joins_count_characters_once() {
    let mut builder = Builder::new("hist", false);
    builder.push(&body("Pots-"), 1, None, true);
    builder.push(&body("damer"), 1, None, true);
    builder.push(&body("EU-"), 1, None, true);
    builder.push(&body("Staaten"), 1, None, true);

    let line_chars: usize = builder.lines.iter().map(|line| line.chars().count()).sum();
    assert_eq!(builder.lines, vec!["Potsdamer", "EU-Staaten"]);
    assert_eq!(builder.chars, line_chars);
    assert_eq!(builder.body_chars, line_chars);
    assert_eq!(builder.table_chars, 0);
}

#[test]
fn hyphenated_joins_do_not_trigger_premature_splits() {
    let mut blocks = vec![heading("Kapitel 1", 1)];
    for _ in 0..250 {
        blocks.push(body("Wort-"));
        blocks.push(body("teil"));
    }
    let chunks = chunk_book("de", &[page(1, blocks)], &ChunkOptions::default());
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].text.matches("Wortteil").count(), 250);
}

#[test]
fn coordinating_word_after_trailing_hyphen_is_not_glued() {
    let pages = vec![page(
        1,
        vec![
            heading("Wirtschaft", 2),
            body("Auswirkungen der Staats-"),
            body("und Wirtschaftspolitik in Deutschland."),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0].text.contains("Staats- und Wirtschaftspolitik"));
    assert!(!chunks[0].text.contains("Staatsund"));
}

#[test]
fn cross_block_compounds_preserve_productive_hyphens() {
    let mut builder = Builder::new("hist", false);
    builder.push(&body("Ein deutsch-"), 1, None, true);
    builder.push(&body("französisch Wörterbuch"), 1, None, true);
    assert_eq!(builder.lines, vec!["Ein deutsch-französisch Wörterbuch"]);

    for (left, right, expected) in [
        ("self-", "control", "self-control"),
        ("self-", "ish", "selfish"),
        ("well-", "known", "well-known"),
        ("well-", "ness", "wellness"),
    ] {
        let mut builder = Builder::new("en", false);
        builder.push(&body(left), 1, None, true);
        builder.push(&body(right), 1, None, true);
        assert_eq!(builder.lines, vec![expected]);
    }
}

#[test]
fn table_caption_is_kept_with_a_large_following_table() {
    let rows = (0..80)
        .map(|index| format!("| 19{index:02} | {} |", "value ".repeat(10)))
        .collect::<Vec<_>>()
        .join("\n");
    let table = format!("| Year | Value |\n| --- | --- |\n{rows}");
    let pages = vec![page(
        12,
        vec![
            heading("Kapitel 2", 1),
            body("Tabelle 2: Wahlergebnisse 1949"),
            table_block(&table),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert!(
        chunks.iter().any(|chunk| {
            chunk.kind == "table"
                && chunk.text.contains("Tabelle 2: Wahlergebnisse 1949")
                && chunk.text.contains("| 1900 |")
        }),
        "table chunk should retain its preceding caption"
    );
}

#[test]
fn method_step_line_does_not_create_duplicate_exercise_label() {
    let pages = vec![page(
        60,
        vec![
            heading("Methode", 2),
            body("1 Bearbeitet mithilfe der Arbeitsschritte die Berlinkrise."),
            body("1. Schritt: Problem erkennen Verschafft euch einen Überblick über das Material."),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    let labeled: Vec<&str> = chunks
        .iter()
        .filter_map(|c| c.exercise_label.as_deref())
        .collect();
    assert_eq!(labeled, vec!["p60.1"]);
}

#[test]
fn register_lexikon_and_index_classify_as_vocabulary() {
    assert_eq!(
        classify(Some("Register / Verzeichnis der Worterklärungen*"), None),
        "vocabulary"
    );
    assert_eq!(classify(None, Some("Lexikon")), "vocabulary");
    assert_eq!(classify(None, Some("Subject Index")), "vocabulary");
    assert_eq!(classify(None, Some("Dictionary")), "vocabulary");
}

#[test]
fn embedding_context_keeps_chapter_and_section() {
    assert_eq!(
        crate::embedding_context(Some("Unit 3"), Some("Part A")),
        "Unit 3 — Part A"
    );
    assert_eq!(crate::embedding_context(Some("Unit 3"), None), "Unit 3");
    assert_eq!(crate::embedding_context(None, None), "");
}

#[test]
fn table_chunk_with_short_intro_classifies_as_table() {
    let pages = vec![page(
        56,
        vec![
            heading("Konsumgüter", 2),
            body("Pkw:"),
            table_block("| Jahr | Anteil |\n| --- | --- |\n| 1955 | 0,2% |\n| 1978 | 34% |"),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert_eq!(chunks[0].kind, "table");
}

#[test]
fn worked_example_headings_classify_as_solution_not_exercise() {
    let pages = vec![page(
        51,
        vec![
            heading(
                "Beispielhafte Beantwortung der Fragen an den Text Q1 Zu Frage a:",
                2,
            ),
            body("Q1 stellt die Ereignisse erheblich anders dar als die Darstellung im Buch."),
            body("1 Erläutert, welche Meinung ihr über das Ereignis gewonnen hättet."),
            body("2 Versucht mit Q2 selbst eine Textanalyse."),
        ],
    )];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert_eq!(chunks[0].kind, "solution");
    assert_eq!(chunks[1].kind, "exercise");
    assert_eq!(chunks[2].kind, "exercise");
    assert_eq!(chunks[1].exercise_label.as_deref(), Some("p51.1"));
    assert_eq!(chunks[2].exercise_label.as_deref(), Some("p51.2"));
}

#[test]
fn numbered_heading_with_english_task_prompt_gets_exercise_label() {
    let text = "1 On the way to Sydney\n\nSkim the text. Say what kind of information it gives.";
    assert_eq!(extract_exercise_label(text).as_deref(), Some("1"));
    let text2 = "2 Discovering Sydney\n\na) Say which of the tips you would most like to follow.";
    assert_eq!(extract_exercise_label(text2).as_deref(), Some("2"));
    assert_eq!(
        extract_exercise_label("4 Work with a partner and compare your notes.").as_deref(),
        Some("4")
    );
}

#[test]
fn footer_only_tiny_chunks_are_dropped_and_tiny_vocab_merges() {
    let pages = vec![
        page(155, vec![body("one hundred and fifty-three\n\n153")]),
        page(
            180,
            vec![
                heading("Vocabulary Unit 1", 2),
                body("178"),
                body(
                    "abroad [ə'brɔ:d] im Ausland; adventure ['ædvəntʃə] Abenteuer; actually ['æktʃuəli] eigentlich",
                ),
            ],
        ),
    ];
    let chunks = chunk_book("en", &pages, &ChunkOptions::default());
    assert!(
        chunks
            .iter()
            .all(|c| !c.text.contains("one hundred and fifty-three"))
    );
    assert!(chunks.iter().all(|c| c.tokens >= 15));
}

#[test]
fn back_matter_heading_at_page_start_starts_new_chapter_and_keeps_body() {
    let pages = vec![
        page(
            214,
            vec![
                heading("8. Wahrheit oder Manipulation?", 1),
                body("Kapiteltext zur Manipulation in den Medien und in der Werbung."),
            ],
        ),
        page(
            254,
            vec![
                heading("Register / Verzeichnis der Worterklärungen", 2),
                body("Abrüstung 40f. Adenauer, Konrad 24f.* Blockbildung 32f. Bodenreform 22."),
            ],
        ),
    ];
    let chunks = chunk_book("hist", &pages, &ChunkOptions::default());
    assert_eq!(chunks.len(), 2);
    assert_eq!(
        chunks[0].chapter.as_deref(),
        Some("8. Wahrheit oder Manipulation?")
    );
    assert_eq!(
        chunks[1].chapter.as_deref(),
        Some("Register / Verzeichnis der Worterklärungen")
    );
    assert_eq!(chunks[1].section, None);
    assert_eq!(chunks[1].kind, "vocabulary");
    assert!(chunks[1].text.contains("Abrüstung 40f."));
}

#[test]
fn duplicate_exercise_labels_in_one_chapter_stay_unlinked() {
    let pages = vec![
        page(
            1,
            vec![
                heading("Kapitel 1", 1),
                body("Aufgabe 1\nBerechne die erste Summe."),
                body("Aufgabe 1\nBerechne die zweite Summe."),
                body("Aufgabe 2\nBerechne die eindeutige Aufgabe."),
            ],
        ),
        page(
            2,
            vec![
                heading("Lösungen", 2),
                body("Aufgabe 1\nLösung für eine der beiden Aufgaben."),
                body("Aufgabe 2\nEindeutige Lösung für Aufgabe 2."),
            ],
        ),
    ];
    let chunks = chunk_book("mathe", &pages, &ChunkOptions::default());
    let first = chunks
        .iter()
        .find(|chunk| chunk.kind == "exercise" && chunk.text.contains("erste Summe"))
        .unwrap();
    let second = chunks
        .iter()
        .find(|chunk| chunk.kind == "exercise" && chunk.text.contains("zweite Summe"))
        .unwrap();
    let unique = chunks
        .iter()
        .find(|chunk| chunk.kind == "exercise" && chunk.text.contains("eindeutige Aufgabe"))
        .unwrap();
    assert_ne!(first.chunk_id, second.chunk_id);

    let ambiguous_solution = chunks
        .iter()
        .find(|chunk| chunk.kind == "solution" && chunk.text.contains("eine der beiden"))
        .unwrap();
    // Two Aufgabe 1 in the same chapter: neither exercise may be preferred.
    assert_eq!(ambiguous_solution.solution_unit_id, None);
    assert_ne!(
        ambiguous_solution.solution_unit_id.as_deref(),
        Some(first.chunk_id.as_str())
    );
    assert_ne!(
        ambiguous_solution.solution_unit_id.as_deref(),
        Some(second.chunk_id.as_str())
    );

    // A unique label in the same chapter still links.
    let unique_solution = chunks
        .iter()
        .find(|chunk| chunk.kind == "solution" && chunk.text.contains("Eindeutige"))
        .unwrap();
    assert_eq!(
        unique_solution.solution_unit_id.as_deref(),
        Some(unique.chunk_id.as_str())
    );
}

#[test]
fn solution_links_use_the_effective_structure_not_the_pre_override_chapters() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = [
        r#"{"page":1,"tier":0,"block_id":"e1","text":"Exercise 1\nFirst chapter task.","heading":false,"level":0,"size":10.0,"bold":false,"type":"text"}"#,
        r#"{"page":2,"tier":0,"block_id":"e2","text":"Exercise 1\nSecond chapter task.","heading":false,"level":0,"size":10.0,"bold":false,"type":"text"}"#,
        r#"{"page":3,"tier":0,"block_id":"h3","text":"Solutions","heading":true,"level":2,"size":16.0,"bold":true,"type":"heading"}"#,
        r#"{"page":3,"tier":0,"block_id":"s1","text":"Exercise 1\nAnswer for the second task.","heading":false,"level":0,"size":10.0,"bold":false,"type":"text"}"#,
    ]
    .join("\n");
    std::fs::write(dir.path().join("blocks.jsonl"), blocks + "\n").unwrap();

    // Without manual boundaries both Exercise 1 blocks share an unknown
    // chapter, so the solution is ambiguous and stays unlinked.
    let (chunks, _) = crate::rescan::chunks_from_files(dir.path(), "eng").unwrap();
    let solution = chunks
        .iter()
        .find(|chunk| chunk.kind == "solution")
        .expect("solution chunk");
    assert_eq!(solution.solution_unit_id, None);

    // Manual chapter boundaries disambiguate: page 2 is Chapter B and the
    // solution on page 3 inherits Chapter B, so it links to the second task.
    std::fs::write(
        dir.path().join("structure.json"),
        r#"{"schema_version":1,"chapters":[{"start_page":1,"title":"Chapter A"},{"start_page":2,"title":"Chapter B"}]}"#,
    )
    .unwrap();
    let (chunks, _) = crate::rescan::chunks_from_files(dir.path(), "eng").unwrap();
    let first = chunks
        .iter()
        .find(|chunk| chunk.kind == "exercise" && chunk.text.contains("First chapter"))
        .unwrap();
    let second = chunks
        .iter()
        .find(|chunk| chunk.kind == "exercise" && chunk.text.contains("Second chapter"))
        .unwrap();
    let solution = chunks
        .iter()
        .find(|chunk| chunk.kind == "solution")
        .expect("solution chunk");
    assert_eq!(solution.chapter.as_deref(), Some("Chapter B"));
    assert_eq!(
        solution.solution_unit_id.as_deref(),
        Some(second.chunk_id.as_str())
    );
    assert_ne!(
        solution.solution_unit_id.as_deref(),
        Some(first.chunk_id.as_str())
    );
}

#[test]
fn numbered_poem_title_is_not_an_exercise_but_numbered_task_with_subtasks_is() {
    let poem = "2 Theme for English B (by Langston Hughes)\n\nThe instructor said,\n\nGo home and write a page tonight. And let that page come out of you-Then, it will be true.\n\nI wonder if it's that simple?";
    let leading: Vec<&str> = poem
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(6)
        .collect();
    assert_eq!(
        numbered_heading_with_task_prompt(&leading),
        None,
        "leading={leading:?}"
    );
    for line in &leading {
        assert!(explicit_label_from_line(line).is_none(), "explicit {line}");
        assert!(numbered_imperative_label(line).is_none(), "numbered {line}");
    }
    assert!(!looks_like_exercise(poem));
    let task = "3 Identity - two perspectives\n\na) Read the two poems. In pairs, describe what kind of person each narrator is.";
    assert!(looks_like_exercise(task));
    assert_eq!(
        numbered_heading_with_task_prompt(&task.lines().collect::<Vec<_>>()),
        Some("3".to_string())
    );
    let circle = "4 A poetry circle\n\na) In groups of three, working in one of these roles, examine the poems again. WORD EXPERT: Choose a few words.";
    let leading: Vec<&str> = circle
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(6)
        .collect();
    assert_eq!(
        numbered_heading_with_task_prompt(&leading),
        Some("4".to_string())
    );
    assert!(looks_like_exercise(circle));
}

#[test]
fn numbered_task_heading_with_a_subtask_is_classified_as_exercise() {
    let page = PageDoc {
        page: 16,
        printed_page: Some("14".into()),
        ocr: false,
        width: 0.0,
        height: 0.0,
        blocks: vec![
            heading("4 A poetry circle", 2),
            body(
                "a) In groups of three, working in one of these roles, examine the poems again. WORD EXPERT: Choose a few words of phrases from the poems.",
            ),
        ],
    };
    let chunks = chunk_book("eng", &[page], &ChunkOptions::default());
    assert!(chunks.iter().any(
        |chunk| chunk.section.as_deref() == Some("4 A poetry circle") && chunk.kind == "exercise"
    ));
}

fn page_with(blocks: Vec<Block>) -> PageDoc {
    PageDoc {
        page: 1,
        printed_page: Some("1".into()),
        ocr: true,
        width: 0.0,
        height: 0.0,
        blocks,
    }
}

#[test]
fn worksheet_and_answer_key_material_types_classify_units() {
    let mut second_page = page_with(vec![
        body("From active to passive:\n\nNOW YOU\n\nHere are the activities.\nMake passive constructions WITHOUT the by-agent, please.\n\n· The school's youngest have prepared a short theatre play with a funny ghost.\n· Class 6 students bought ice cream which they will sell in their decorated classroom."),
        Block {
            block_id: None,
            text: "| · | The art course had already painted teachers. | Teachers with their typical gestures ................ already ................ |".into(),
            size: 10.0,
            bold: false,
            heading: false,
            level: 0,
            is_table: true,
        },
    ]);
    second_page.page = 2;
    second_page.printed_page = Some("2".into());
    let worksheet = vec![
        page_with(vec![body(
            "The passive voice - Mixed tenses\n\nAt the end of each school year British schools celebrate their past year.\nEXAMPLES:\n· British schools celebrate their past year.",
        )]),
        second_page,
    ];
    let options = ChunkOptions {
        material_type: "worksheet".into(),
        ..ChunkOptions::default()
    };
    let chunks = chunk_book("ws", &worksheet, &options);
    assert_eq!(
        chunks.first().map(|chunk| chunk.kind.as_str()),
        Some("explanation")
    );
    assert_eq!(chunks.len(), 2, "{chunks:?}");
    assert_eq!(chunks[1].kind, "exercise");
    assert!(chunks[1].text.contains("Make passive constructions"));
    assert!(chunks[1].text.contains("................"));

    let options = ChunkOptions {
        material_type: "answer-key".into(),
        ..ChunkOptions::default()
    };
    let solutions = chunk_book("ws-key", &worksheet, &options);
    assert!(
        solutions.iter().all(|chunk| chunk.kind == "solution"),
        "{solutions:?}"
    );
}

#[test]
fn task_prompt_heading_does_not_replace_the_section_heading() {
    let pages = vec![PageDoc {
        page: 19,
        printed_page: Some("17".into()),
        ocr: true,
        width: 0.0,
        height: 0.0,
        blocks: vec![
            heading("Die Umsiedlerpolitik in der SBZ", 2),
            body(
                "Aus einer Rede vor dem Sekretariat der KPD Ende 1945: Die Umsiedlung muss gelingen.",
            ),
            heading("3 Beschreibt, welche Probleme die Integration", 2),
            body("3 Beschreibt, welche Probleme die Integration der Flüchtlinge bereitet haben."),
            body("4 Erläutert, warum in der SBZ der Ausdruck Umsiedler benutzt wurde."),
        ],
    }];
    let chunks = chunk_book("de", &pages, &ChunkOptions::default());
    let exercises: Vec<_> = chunks
        .iter()
        .filter(|chunk| chunk.kind == "exercise")
        .collect();
    assert!(!exercises.is_empty(), "{chunks:?}");
    for chunk in &exercises {
        assert_eq!(
            chunk.section.as_deref(),
            Some("Die Umsiedlerpolitik in der SBZ")
        );
        assert!(!chunk.section.as_deref().unwrap_or("").starts_with('3'));
    }
}

#[test]
fn numbered_poem_lines_do_not_make_a_task_look_like_a_table_of_contents() {
    let text = "4 A poetry circle\n\na) In groups of three, working in one of these roles, examine the poems again. WORD EXPERT: Choose a few words.\n\nLine of a poem here\nAnother line of the poem here\nA third line of verse\nA fourth line of verse\nA fifth line of verse\nA sixth line of verse with a task verb write inside it\nA seventh line of verse\nI come from waiting by the phone for him to call 5\nI let you push me past the breaking point and I fell for everything 5\nLike thunder, gonna shake your ground and I see it now 10\nDancing through the fire and through the flames 15\nEarly finisher p. 94";
    assert!(looks_like_exercise(text));
}

#[test]
fn numbered_tips_in_guidance_sections_are_not_exercises() {
    let pages = vec![page_with(vec![
        heading("Text formatting", 2),
        body("1 Use a standard font that is easy to read, e.g. Arial, Times New Roman."),
        body("2 Use a different style (italics, bold) for book or song titles."),
        body("3 Use one font for the body of the text and make sure the size is legible."),
    ])];
    let chunks = chunk_book("eng", &pages, &ChunkOptions::default());
    assert!(!chunks.is_empty());
    assert!(
        chunks.iter().all(|chunk| chunk.kind == "explanation"),
        "{chunks:?}"
    );
    assert!(chunks.iter().all(|chunk| chunk.exercise_label.is_none()));
}

#[test]
fn prepositional_question_tasks_are_exercises_but_level_one_question_titles_are_not() {
    assert_eq!(
        numbered_imperative_label("4 Aus wessen Perspektive erzählt der Film seine Geschichte?"),
        Some("4".to_string())
    );
    let pages = vec![page_with(vec![
        heading("8. Wahrheit oder Manipulation?", 1),
        body("Kapiteltext über Quellen und Manipulation."),
        heading(
            "4 Aus wessen Perspektive erzählt der Film seine Geschichte?",
            2,
        ),
        body("4 Aus wessen Perspektive erzählt der Film seine Geschichte?"),
    ])];
    let chunks = chunk_book("de", &pages, &ChunkOptions::default());
    assert!(
        chunks.iter().any(|chunk| chunk.kind == "exercise"
            && chunk
                .exercise_label
                .as_deref()
                .is_some_and(|label| label.ends_with(".4"))),
        "{chunks:?}"
    );
    // The level-1 chapter title stays a heading (no task label attached).
    assert!(
        chunks.iter().all(|chunk| !chunk
            .text
            .starts_with("8. Wahrheit oder Manipulation?\n\n4 Aus")),
        "{chunks:?}"
    );
}

#[test]
fn numbered_worksheet_and_answer_key_items_split_with_matching_labels() {
    let worksheet = vec![page_with(vec![
        heading("Passive Voice 3", 1),
        body("Rewrite the active sentences in the passive voice."),
        body("1. The workers close the zoo."),
        body("2. Mike gave a textbook to the teacher."),
    ])];
    let chunks = chunk_book(
        "ws",
        &worksheet,
        &ChunkOptions {
            material_type: "worksheet".into(),
            ..ChunkOptions::default()
        },
    );
    let exercises: Vec<&Chunk> = chunks
        .iter()
        .filter(|c| c.kind == "exercise" && c.exercise_label.is_some())
        .collect();
    assert_eq!(exercises.len(), 2, "{chunks:?}");
    assert_eq!(exercises[0].exercise_label.as_deref(), Some("1.1"));
    assert_eq!(exercises[1].exercise_label.as_deref(), Some("1.2"));
    assert!(exercises[0].text.contains("The workers close the zoo"));
    assert!(exercises[1].text.contains("Mike gave a textbook"));

    let key = vec![page_with(vec![
        heading("Passive Voice 3 - Answer Key", 1),
        body("1. The workers close the zoo."),
        body("The zoo is closed."),
        heading("The zoo is closed.", 2),
        body("2. Mike gave a textbook to the teacher."),
        body("A textbook was given to the teacher."),
    ])];
    let solutions = chunk_book(
        "key",
        &key,
        &ChunkOptions {
            material_type: "answer-key".into(),
            ..ChunkOptions::default()
        },
    );
    let solutions: Vec<&Chunk> = solutions.iter().filter(|c| c.kind == "solution").collect();
    assert_eq!(solutions.len(), 2, "{solutions:?}");
    assert!(solutions[0].text.contains("The zoo is closed"));
    assert!(solutions[1].text.contains("A textbook was given"));
    // The answer sentence misread as a level-2 heading stays inside item 1
    // rather than becoming a separate section.
    assert_eq!(solutions[0].section, solutions[1].section);
}

#[test]
fn slide_grammar_topic_titles_do_not_turn_examples_into_exercises() {
    let pages = vec![
        page_with(vec![
            heading("Questions (Fragen)", 1),
            body("Stellen von Fragen auf zwei Arten:"),
            body("1. Hilfverb + Subjekt + Infinitiv"),
            body("Will you arrive on time?"),
            body("Wirst du rechtzeitig ankommen?"),
        ]),
        page_with(vec![
            heading("Questions (Fragen)", 1),
            body("More Examples"),
            body("When will you arrive in Germany?"),
            body("Wann wirst du in Deutschland ankommen?"),
        ]),
        page_with(vec![
            heading("Questions (Fragen)", 1),
            body("Exercise"),
            body("Will it rain tomorrow? (it/to rain)"),
            body("Will Laura do her homework? (Laura/to do)"),
        ]),
        page_with(vec![
            heading("Questions (Fragen)", 1),
            body("Combined Exercise"),
            body("Workbook p. 57/4"),
        ]),
    ];
    let chunks = chunk_book(
        "slides",
        &pages,
        &ChunkOptions {
            material_type: "slides".into(),
            ..ChunkOptions::default()
        },
    );
    let kinds: Vec<&str> = chunks.iter().map(|chunk| chunk.kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec!["explanation", "exercise", "exercise"],
        "{chunks:?}"
    );
    assert!(chunks[0].text.contains("More Examples"), "{chunks:?}");
    assert!(
        chunks
            .iter()
            .filter(|chunk| chunk.kind == "exercise")
            .all(|chunk| !chunk.text.contains("More Examples")),
        "{chunks:?}"
    );
}

#[test]
fn utf8_heading_and_note_guards_count_characters_not_bytes() {
    // Back-matter heading: 68 chars but 78 bytes (Wörter contains ö).
    let back_matter = format!("Glossar {}", "Wörter".repeat(10));
    assert!(back_matter.chars().count() <= 72);
    assert!(back_matter.len() > 72);
    assert!(is_back_matter_chapter_heading(&back_matter));
    let back_matter_too_long = format!("Glossar {}", "Wörter".repeat(11));
    assert!(back_matter_too_long.chars().count() > 72);
    assert!(!is_back_matter_chapter_heading(&back_matter_too_long));

    // Glossary note: 562 chars but 605 bytes (umlauts + ß).
    let glossary = format!("Prüfungsstoff*: {}", "Prüfungsstoff".repeat(42));
    assert!(glossary.chars().count() <= 600);
    assert!(glossary.len() > 600);
    assert!(is_glossary_note(&glossary));
    // Two multi-byte characters are 4 bytes but only 2 chars; too short.
    assert_eq!("ää".len(), 4);
    assert!(!is_glossary_note("Hinweis: ää"));

    // Numbered heading with task prompt: title 76 chars but 82 bytes.
    let rest = format!("{}ß", "Überlieferungen".repeat(5));
    assert!(rest.chars().count() <= 80);
    assert!(rest.len() > 80);
    let title = format!("1 {rest}");
    assert_eq!(
        numbered_heading_with_task_prompt(&[title.as_str(), "Read the text."]),
        Some("1".to_string())
    );
}

#[test]
fn tiny_chunk_merge_boundaries_respect_chapter_kind_and_exercise_label() {
    let make = |chapter: Option<&str>,
                section: Option<&str>,
                kind: &str,
                tokens: u32,
                exercise_label: Option<&str>| Chunk {
        chunk_id: String::new(),
        chapter: chapter.map(str::to_string),
        section: section.map(str::to_string),
        pages: "1".into(),
        kind: kind.into(),
        tokens,
        text: "x".into(),
        text_hash: String::new(),
        printed_pages: None,
        exercise_label: exercise_label.map(str::to_string),
        solution_unit_id: None,
        pipeline_version: PIPELINE_VERSION.into(),
        block_ids: Vec::new(),
    };
    let long = make(Some("A"), Some("S"), "explanation", 40, None);
    // Strictly below 30 tokens on one side merges in the same chapter/section.
    assert!(can_merge_tiny_chunks(
        &make(Some("A"), Some("S"), "explanation", 29, None),
        &long,
        100,
        100
    ));
    // Exactly 30 tokens is not tiny.
    assert!(!can_merge_tiny_chunks(
        &make(Some("A"), Some("S"), "explanation", 30, None),
        &long,
        100,
        100
    ));
    // Different chapters never merge even with the same section label.
    assert!(!can_merge_tiny_chunks(
        &make(Some("B"), Some("S"), "explanation", 10, None),
        &long,
        100,
        100
    ));
    // An explanation carrying an exercise label is treated as a task boundary.
    assert!(!can_merge_tiny_chunks(
        &make(Some("A"), Some("S"), "explanation", 10, Some("1.1")),
        &long,
        100,
        100
    ));
    // Target-size guard still blocks an oversized merge.
    assert!(!can_merge_tiny_chunks(
        &make(Some("A"), Some("S"), "explanation", 10, None),
        &long,
        100,
        50
    ));
}

#[test]
fn tiny_explanation_fragments_merge_within_same_chapter_and_section() {
    let make = |kind: &str, section: &str, text: &str| Chunk {
        chunk_id: String::new(),
        chapter: Some("Chapter 1".into()),
        section: Some(section.into()),
        pages: "1".into(),
        kind: kind.into(),
        tokens: (text.chars().count() / 4).max(1) as u32,
        text: text.into(),
        text_hash: String::new(),
        printed_pages: Some("1".into()),
        exercise_label: None,
        solution_unit_id: None,
        pipeline_version: PIPELINE_VERSION.into(),
        block_ids: vec!["b1".into()],
    };
    let short = "A short note that ends here.";
    let long = "This explanation paragraph is deliberately long enough to exceed thirty tokens, \
        so the tiny fragment next to it has a clear sibling to merge into without crossing any \
        section heading or exercise boundary in the textbook.";
    assert!((short.chars().count() / 4) < 30);
    assert!((long.chars().count() / 4) >= 30);
    let chunks = vec![
        // Forward merge: tiny previous explanation absorbs the following one.
        make("explanation", "A", short),
        make("explanation", "A", long),
        // Trailing tiny fragment merges backward into the previous sibling.
        make("explanation", "B", long),
        make("explanation", "B", short),
        // Tiny vocabulary merges within the same section.
        make("vocabulary", "C", short),
        make("vocabulary", "C", long),
        // Different sections never merge across a heading.
        make("vocabulary", "D", short),
        make("vocabulary", "E", long),
        // Exercise, solution, table and assessment units never merge.
        make("exercise", "F", short),
        make("exercise", "F", short),
        make("solution", "F", short),
        make("solution", "F", short),
        make("table", "F", short),
        make("table", "F", short),
        make("assessment", "F", short),
        make("assessment", "F", short),
    ];
    let merged = super::merge_tiny_chunks("sl", chunks, 2600);
    assert_eq!(merged.len(), 13, "{merged:?}");
    assert_eq!(merged[0].kind, "explanation");
    assert_eq!(merged[0].section.as_deref(), Some("A"));
    assert!(merged[0].text.contains(short));
    assert!(merged[0].text.contains("deliberately long enough"));
    assert_eq!(merged[1].section.as_deref(), Some("B"));
    assert!(merged[1].text.starts_with("This explanation paragraph"));
    assert!(merged[1].text.ends_with(short));
    assert_eq!(merged[2].kind, "vocabulary");
    assert!(merged[2].text.contains("deliberately long enough"));
    assert_eq!(merged[3].section.as_deref(), Some("D"));
    assert_eq!(merged[4].section.as_deref(), Some("E"));
    assert_eq!(merged[5].kind, "exercise");
    assert_eq!(merged[5].section.as_deref(), Some("F"));
    assert_eq!(merged[6].kind, "exercise");
    assert_eq!(merged[7].kind, "solution");
    assert_eq!(merged[9].kind, "table");
    assert_eq!(merged[11].kind, "assessment");
    // Content-addressed ids are unique after merging.
    let ids: std::collections::HashSet<&str> =
        merged.iter().map(|chunk| chunk.chunk_id.as_str()).collect();
    assert_eq!(ids.len(), merged.len());
}
