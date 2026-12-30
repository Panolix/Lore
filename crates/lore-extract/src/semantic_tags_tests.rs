use super::*;
use std::cell::Cell;
use std::path::PathBuf;

struct Fixture {
    _dir: tempfile::TempDir,
    vault: Vault,
    store: Store,
    book: Book,
    curriculum: Curriculum,
    path: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    let store = Store::open_in_memory().unwrap();
    let id = store
        .upsert_book(&Book::new(
            "synthetic",
            "Synthetic biology",
            None,
            "biology",
            Some(6),
            "en",
            "synthetic",
        ))
        .unwrap();
    let chunks = ["first", "second"]
        .into_iter()
        .map(|name| Chunk {
            chunk_id: name.into(),
            chapter: Some(format!("Topic {name}")),
            section: None,
            pages: if name == "first" { "1" } else { "2" }.into(),
            kind: "explanation".into(),
            tokens: 10,
            text: format!("A paraphrased passage {name}."),
            text_hash: lore_core::content_hash(&format!("A paraphrased passage {name}.")),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: String::new(),
            block_ids: Vec::new(),
        })
        .collect::<Vec<_>>();
    store.replace_chunks(id, &chunks).unwrap();
    let book = store.get_book(id).unwrap().unwrap();
    lore_core::write_book_file(&vault.book_dir(&book.slug), &book, "test").unwrap();
    let curriculum = Curriculum {
        schema_version: 1,
        id: "biology-6".into(),
        subject: "biology".into(),
        school_type: "school".into(),
        grade: 6,
        version: "2026".into(),
        nodes: [
            "Plant energy conversion",
            "Animal energy release",
            "Continental plate movement",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, label)| CurriculumNode {
            id: format!("N{}", i + 1),
            label: label.into(),
            label_en: None,
            aliases: Vec::new(),
            children: Vec::new(),
        })
        .collect(),
    };
    let path = dir.path().join("curriculum/biology-6.yaml");
    lore_core::save_curriculum(&path, &curriculum).unwrap();
    Fixture {
        _dir: dir,
        vault,
        store,
        book,
        curriculum,
        path,
    }
}

#[derive(Default)]
struct Fake<'a> {
    mode: u8,
    calls: Cell<usize>,
    hook: Option<Box<dyn Fn() + 'a>>,
}

impl TagEmbeddingClient for Fake<'_> {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        self.calls.set(self.calls.get() + 1);
        if self.mode == 1 {
            return Err(CoreError::msg("synthetic model failure"));
        }
        if self.mode == 3 {
            return Ok(Vec::new());
        }
        Ok(texts
            .iter()
            .enumerate()
            .map(|(i, _)| {
                if self.mode == 2 {
                    vec![f32::NAN, 0.0, 0.0]
                } else {
                    let mut v = vec![0.0; 3];
                    v[i % 2] = 1.0;
                    v
                }
            })
            .collect())
    }
    fn embed_queries(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        self.calls.set(self.calls.get() + 1);
        if let Some(hook) = &self.hook {
            hook();
        }
        Ok(texts
            .iter()
            .enumerate()
            .map(|(i, _)| {
                let mut v = vec![0.0; if self.mode == 4 { 2 } else { 3 }];
                if self.mode != 5 {
                    let size = v.len();
                    v[i % size] = 1.0;
                }
                v
            })
            .collect())
    }
}

fn run(f: &Fixture, client: &impl TagEmbeddingClient) -> Result<TagFile> {
    suggest_semantic_tags(
        client,
        &SemanticTagRequest {
            vault: &f.vault,
            store: &f.store,
            book: &f.book,
            curriculum: &f.curriculum,
            curriculum_path: &f.path,
            model_id: "test-embedding",
            minimum_similarity: 0.55,
        },
        &mut |_, _| {},
    )
}

fn previous(f: &Fixture) -> TagFile {
    let file = TagFile {
        schema_version: 1,
        curriculum_id: f.curriculum.id.clone(),
        generated_at: "earlier".into(),
        suggestions: vec![TagSuggestion {
            unit_id: "old".into(),
            node_id: "N1".into(),
            label: "Plant energy conversion".into(),
            status: "suggested".into(),
            ..Default::default()
        }],
    };
    lore_core::curriculum::save_tags(&f.vault, &f.book.slug, &file).unwrap();
    file
}

#[test]
fn semantic_candidates_have_model_provenance_and_current_cited_evidence_without_auto_approval() {
    let f = fixture();
    assert!(
        lore_core::curriculum::rule_suggestions(&f.store, &f.curriculum, &f.book.slug)
            .unwrap()
            .is_empty()
    );
    let file = run(&f, &Fake::default()).unwrap();
    assert_eq!(file.suggestions.len(), 2);
    for suggestion in &file.suggestions {
        assert_eq!(suggestion.status, "suggested");
        assert_eq!(suggestion.source, "embedding");
        assert_eq!(suggestion.model.as_deref(), Some("test-embedding"));
        assert_eq!(suggestion.semantic_score, Some(1.0));
        assert_eq!(suggestion.evidence.len(), 1);
        assert!(suggestion.evidence[0].excerpt.contains("paraphrased"));
    }
    assert!(
        f.store
            .get_book(f.book.id)
            .unwrap()
            .unwrap()
            .tags
            .is_empty()
    );
    assert_eq!(
        f.store.embedding_count(f.book.id).unwrap(),
        0,
        "fresh tag vectors must not replace the vault index"
    );
    let first = &file.suggestions[0];
    assert!(
        lore_core::approve_tag(
            &f.vault,
            &f.store,
            &f.book.slug,
            &first.unit_id,
            &first.node_id
        )
        .unwrap()
    );
    assert!(
        f.store
            .get_book(f.book.id)
            .unwrap()
            .unwrap()
            .tags
            .contains(&first.label)
    );
}

#[test]
fn decisions_made_during_model_work_are_preserved_at_commit() {
    let f = fixture();
    previous(&f);
    let fake = Fake {
        hook: Some(Box::new(|| {
            assert!(
                lore_core::decide_tag(&f.vault, &f.book.slug, "old", "N1", "rejected").unwrap()
            );
        })),
        ..Default::default()
    };
    let file = run(&f, &fake).unwrap();
    let rejected = file.suggestions.iter().find(|s| s.node_id == "N1").unwrap();
    assert_eq!(rejected.status, "rejected");
    assert!(rejected.decided_at.is_some());
}

#[test]
fn changed_passages_or_curriculum_abort_without_overwriting_history() {
    for curriculum_change in [false, true] {
        let f = fixture();
        previous(&f);
        let tag_path = lore_core::curriculum::tags_path(&f.vault, &f.book.slug);
        let before = std::fs::read(&tag_path).unwrap();
        let fake = Fake {
            hook: Some(Box::new(|| {
                if curriculum_change {
                    let mut changed = f.curriculum.clone();
                    changed.nodes[0].label = "changed definition".into();
                    lore_core::save_curriculum(&f.path, &changed).unwrap();
                } else {
                    let mut chunks = f.store.chunks(f.book.id).unwrap();
                    chunks[0].text.push_str(" changed");
                    f.store.replace_chunks(f.book.id, &chunks).unwrap();
                }
            })),
            ..Default::default()
        };
        assert!(run(&f, &fake).unwrap_err().to_string().contains("changed"));
        assert_eq!(std::fs::read(tag_path).unwrap(), before);
    }
}

#[test]
fn invalid_model_output_never_replaces_existing_suggestions() {
    for mode in 1..=5 {
        let f = fixture();
        previous(&f);
        let path = lore_core::curriculum::tags_path(&f.vault, &f.book.slug);
        let before = std::fs::read(&path).unwrap();
        assert!(
            run(
                &f,
                &Fake {
                    mode,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
}

#[test]
fn unreadable_passages_and_corrupt_history_fail_before_model_calls() {
    for corrupt in [false, true] {
        let f = fixture();
        previous(&f);
        let path = lore_core::curriculum::tags_path(&f.vault, &f.book.slug);
        if corrupt {
            std::fs::write(&path, "invalid JSON").unwrap();
        } else {
            let mut chunks = f.store.chunks(f.book.id).unwrap();
            for chunk in &mut chunks {
                chunk.text = "  ".into();
            }
            f.store.replace_chunks(f.book.id, &chunks).unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let fake = Fake::default();
        assert!(run(&f, &fake).is_err());
        assert_eq!(fake.calls.get(), 0);
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
}

#[test]
fn duplicate_ids_and_wrong_curriculum_history_fail_before_inference() {
    let mut f = fixture();
    let mut file = previous(&f);
    file.curriculum_id = "other".into();
    lore_core::curriculum::save_tags(&f.vault, &f.book.slug, &file).unwrap();
    let fake = Fake::default();
    assert!(run(&f, &fake).is_err());
    assert_eq!(fake.calls.get(), 0);
    file.curriculum_id = f.curriculum.id.clone();
    lore_core::curriculum::save_tags(&f.vault, &f.book.slug, &file).unwrap();
    f.curriculum.nodes[1].id = f.curriculum.nodes[0].id.clone();
    assert!(run(&f, &fake).is_err());
    assert_eq!(fake.calls.get(), 0);
}

#[test]
fn changed_model_evidence_cannot_be_approved() {
    let f = fixture();
    let file = run(&f, &Fake::default()).unwrap();
    let suggestion = &file.suggestions[0];
    let path = lore_core::curriculum::tags_path(&f.vault, &f.book.slug);
    let before = std::fs::read(&path).unwrap();
    let mut chunks = f.store.chunks(f.book.id).unwrap();
    chunks[0].pages = "99".into();
    f.store.replace_chunks(f.book.id, &chunks).unwrap();
    assert!(
        lore_core::approve_tag(
            &f.vault,
            &f.store,
            &f.book.slug,
            &suggestion.unit_id,
            &suggestion.node_id
        )
        .is_err()
    );
    assert_eq!(std::fs::read(path).unwrap(), before);
}

#[test]
fn parent_topics_do_not_compete_with_specific_leaf_concepts() {
    let mut f = fixture();
    f.curriculum.nodes = vec![CurriculumNode {
        id: "ROOT".into(),
        label: "Biology".into(),
        label_en: None,
        aliases: Vec::new(),
        children: f.curriculum.nodes.clone(),
    }];
    lore_core::save_curriculum(&f.path, &f.curriculum).unwrap();
    let file = run(&f, &Fake::default()).unwrap();
    assert!(file.suggestions.iter().all(|s| s.node_id != "ROOT"));
}

#[test]
fn zero_floor_can_propose_absent_topics_but_never_approves_them() {
    let f = fixture();
    let file = suggest_semantic_tags(
        &Fake::default(),
        &SemanticTagRequest {
            vault: &f.vault,
            store: &f.store,
            book: &f.book,
            curriculum: &f.curriculum,
            curriculum_path: &f.path,
            model_id: "test-embedding",
            minimum_similarity: 0.0,
        },
        &mut |_, _| {},
    )
    .unwrap();
    let absent = file.suggestions.iter().find(|s| s.node_id == "N3").unwrap();
    assert_eq!(absent.semantic_score, Some(0.0));
    assert_eq!(absent.status, "suggested");
    assert!(
        f.store
            .get_book(f.book.id)
            .unwrap()
            .unwrap()
            .tags
            .is_empty()
    );
    assert_eq!(f.store.embedding_count(f.book.id).unwrap(), 0);
}

#[test]
#[ignore = "local GPU/model quality smoke; requires an installed embedding model, no downloads"]
fn installed_model_paraphrase_quality_smoke() {
    let mut f = fixture();
    let cases = [
        (
            "PHOTO",
            "Photosynthese",
            "Photosynthesis",
            "Leaves use light energy to combine atmospheric carbon dioxide and water into sugar, releasing oxygen.",
        ),
        (
            "RESP",
            "Zellatmung",
            "Cellular respiration",
            "Mitochondria break down sugar with oxygen to release usable energy for cells.",
        ),
        (
            "WATER",
            "Wasserkreislauf",
            "Water cycle",
            "Liquid evaporates from surfaces, cool air turns the vapor into cloud droplets, and droplets fall again as rain.",
        ),
        (
            "FOOD",
            "Nahrungsnetze",
            "Food webs",
            "Grass is eaten by a rabbit, which a fox hunts; energy passes between the organisms.",
        ),
        (
            "CELL",
            "Mitose",
            "Cell division",
            "A parent cell duplicates its genetic material and separates into two daughter cells with identical chromosomes.",
        ),
        (
            "POLL",
            "Bestäubung",
            "Pollination",
            "A bee carries grains from the male part of one flower to the sticky receptive surface of another, allowing fertilization.",
        ),
        (
            "SEED",
            "Keimung",
            "Seed germination",
            "When a dry embryo receives moisture, warmth and oxygen, its coat opens and the first shoot begins to grow.",
        ),
        (
            "ROOT",
            "Wasseraufnahme der Wurzeln",
            "Root water uptake",
            "Fine hairs below the soil draw moisture through their membranes, then tubes transport it upwards into the stem.",
        ),
        (
            "IMMUNE",
            "Immunabwehr",
            "Immune defence",
            "White blood cells recognize invading pathogens and specific antibodies attach to the invaders so they can be destroyed.",
        ),
        (
            "ENZYME",
            "Enzyme",
            "Biological catalysts",
            "A protein's active site fits a particular substrate and lowers the energy barrier for a reaction without being used up.",
        ),
        (
            "NEURON",
            "Nervenleitung",
            "Nerve impulses",
            "An electrical signal travels along an axon, then chemical messengers cross the gap to the next nerve cell.",
        ),
        (
            "HEREDITY",
            "Vererbung",
            "Inheritance",
            "Offspring receive one version of a gene from each parent; a dominant allele can mask a recessive one.",
        ),
    ];
    let chunks = cases
        .iter()
        .enumerate()
        .map(|(i, (_, _, _, text))| Chunk {
            chunk_id: format!("quality-{i}"),
            chapter: Some(format!("Case {i}")),
            section: None,
            pages: (i + 1).to_string(),
            kind: "explanation".into(),
            tokens: 50,
            text: (*text).into(),
            text_hash: lore_core::content_hash(text),
            printed_pages: None,
            exercise_label: None,
            solution_unit_id: None,
            pipeline_version: "quality-smoke".into(),
            block_ids: Vec::new(),
        })
        .chain(
            [
                "The timetable lists which room our class meets in after lunch.",
                "A mobile phone has a damaged screen and its battery must be charged.",
                "Mix flour and butter, bake the cake, then allow it to cool before serving.",
                "A bus ticket costs three euros and is valid until the next stop.",
            ]
            .into_iter()
            .enumerate()
            .map(|(i, text)| Chunk {
                chunk_id: format!("distractor-{i}"),
                chapter: Some(format!("Notice {i}")),
                section: None,
                pages: (cases.len() + i + 1).to_string(),
                kind: "explanation".into(),
                tokens: 30,
                text: text.into(),
                text_hash: lore_core::content_hash(text),
                printed_pages: None,
                exercise_label: None,
                solution_unit_id: None,
                pipeline_version: "quality-smoke".into(),
                block_ids: Vec::new(),
            }),
        )
        .collect::<Vec<_>>();
    f.store.replace_chunks(f.book.id, &chunks).unwrap();
    f.curriculum.nodes = cases
        .iter()
        .map(|(id, de, en, _)| CurriculumNode {
            id: (*id).into(),
            label: (*de).into(),
            label_en: Some((*en).into()),
            aliases: Vec::new(),
            children: Vec::new(),
        })
        .collect();
    let absent_topics = [
        ("VOLCANO", "Vulkanismus", "Volcanic eruptions"),
        ("PLATE", "Plattentektonik", "Tectonic plates"),
        ("SPACE", "Planetenbahnen", "Planetary orbits"),
    ];
    f.curriculum
        .nodes
        .extend(absent_topics.iter().map(|(id, de, en)| CurriculumNode {
            id: (*id).into(),
            label: (*de).into(),
            label_en: Some((*en).into()),
            aliases: Vec::new(),
            children: Vec::new(),
        }));
    lore_core::save_curriculum(&f.path, &f.curriculum).unwrap();
    let rule_count = lore_core::curriculum::rule_suggestions(&f.store, &f.curriculum, &f.book.slug)
        .unwrap()
        .len();
    let id =
        std::env::var("LORE_TAG_TEST_MODEL").unwrap_or_else(|_| "qwen3-embedding-4b-q4".into());
    let spec = lore_core::models::by_id(&id).expect("model must be in the catalog");
    assert_eq!(spec.role, lore_core::models::ModelRole::Embedding);
    let source = spec.path(&lore_core::models::default_models_dir());
    assert!(
        source.is_file(),
        "install/select model before this explicit test; no downloads are performed"
    );
    let models = f.vault.root().join("test-models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::hard_link(&source, spec.path(&models))
        .expect("temporary hard link must be on the model's filesystem");
    let preset = lore_core::models::write_presets(&models).unwrap();
    let binary =
        lore_infer::default_llama_server().expect("llama-server must already be installed");
    let start = std::time::Instant::now();
    let machine = lore_core::MachineProfile::default();
    let budget = lore_core::active_router_memory_budget_mb(&machine, None);
    let router = lore_infer::Router::start(&binary, &models, &preset, 2, budget).unwrap();
    let client = RouterTagEmbedding {
        router: &router,
        spec,
    };
    let file = suggest_semantic_tags(
        &client,
        &SemanticTagRequest {
            vault: &f.vault,
            store: &f.store,
            book: &f.book,
            curriculum: &f.curriculum,
            curriculum_path: &f.path,
            model_id: &id,
            minimum_similarity: 0.0,
        },
        &mut |_, _| {},
    )
    .unwrap();
    let results = cases
        .iter()
        .enumerate()
        .map(|(i, (node, _, _, _))| {
            let suggestion = file.suggestions.iter().find(|s| s.node_id == *node);
            let best = suggestion.and_then(|s| s.evidence.first());
            serde_json::json!({"node": node, "expected_unit": format!("quality-{i}"),
            "best_unit": best.map(|e| &e.unit_id), "similarity": best.map(|e| e.similarity),
            "correct": best.is_some_and(|e| e.unit_id == format!("quality-{i}"))})
        })
        .collect::<Vec<_>>();
    let correct = results.iter().filter(|r| r["correct"] == true).count();
    let negative_results = absent_topics
        .iter()
        .map(|(node, _, _)| {
            let suggestion = file.suggestions.iter().find(|s| s.node_id == *node);
            serde_json::json!({"node": node, "proposed": suggestion.is_some(),
            "similarity": suggestion.and_then(|s| s.semantic_score),
            "best_unit": suggestion.and_then(|s| s.evidence.first()).map(|e| &e.unit_id)})
        })
        .collect::<Vec<_>>();
    println!(
        "{}",
        serde_json::json!({"model": id, "gpu_layers_requested": spec.server.ngl,
        "rule_candidates": rule_count, "reference_topics": cases.len(), "correct_top_evidence": correct,
        "elapsed_ms": start.elapsed().as_secs_f64() * 1000.0, "results": results,
        "negative_topics": negative_results, "distractor_passages": 4,
        "scope": "12 synthetic paraphrases, 4 distractors and 3 absent topics; report negatives without tuning a threshold or claiming classroom precision"})
    );
    assert!(
        f.store
            .get_book(f.book.id)
            .unwrap()
            .unwrap()
            .tags
            .is_empty()
    );
    assert_eq!(
        correct,
        cases.len(),
        "each synthetic reference topic needs the correct strongest passage"
    );
}

#[test]
fn semantic_tagging_reuses_current_passage_vectors_and_embeds_stale_ones() {
    let f = fixture();
    let chunks = f.store.chunks(f.book.id).unwrap();
    let vectors: Vec<(String, String, Vec<f32>)> = chunks
        .iter()
        .enumerate()
        .map(|(index, chunk)| {
            (
                chunk.chunk_id.clone(),
                chunk.text_hash.clone(),
                if index == 0 {
                    vec![1.0, 0.0, 0.0]
                } else {
                    vec![0.0, 1.0, 0.0]
                },
            )
        })
        .collect();
    f.store
        .replace_embeddings(f.book.id, "test-embedding", 3, &vectors)
        .unwrap();
    let client = Fake::default();
    run(&f, &client).unwrap();
    assert_eq!(
        client.calls.get(),
        1,
        "only curriculum queries should hit the model when document vectors are current"
    );

    // A changed title makes the cached document inputs stale, so documents
    // must be re-embedded before matching.
    let mut renamed = f.store.get_book(f.book.id).unwrap().unwrap();
    renamed.title = "Renamed biology".into();
    f.store.upsert_book(&renamed).unwrap();
    let renamed_book = f.store.get_book(f.book.id).unwrap().unwrap();
    let renamed_fixture = Fixture {
        _dir: f._dir,
        vault: f.vault,
        store: f.store,
        book: renamed_book,
        curriculum: f.curriculum,
        path: f.path,
    };
    let client = Fake::default();
    run(&renamed_fixture, &client).unwrap();
    assert_eq!(
        client.calls.get(),
        2,
        "stale document vectors must trigger one document batch plus one query batch"
    );
}
