#[test]
fn curriculum_flags_are_optional_and_node_flags_need_a_curriculum() {
    use clap::Parser;
    assert!(super::Cli::try_parse_from(["lore", "search", "query"]).is_ok());
    assert!(
        super::Cli::try_parse_from(["lore", "search", "query", "--curriculum-node", "N1"]).is_err()
    );
    assert!(
        super::Cli::try_parse_from([
            "lore",
            "search",
            "query",
            "--curriculum",
            "course",
            "--curriculum-node",
            "N1"
        ])
        .is_ok()
    );
    assert!(super::Cli::try_parse_from(["lore", "topics", "--node", "N1"]).is_err());
    assert!(
        super::Cli::try_parse_from([
            "lore",
            "topics",
            "--curriculum",
            "course",
            "--node",
            "N1",
            "--json"
        ])
        .is_ok()
    );
}
#[test]
fn evaluation_gates_validate_probabilities_and_parse_negative_threshold() {
    use clap::Parser;
    let cli =
        super::Cli::try_parse_from(["lore", "eval", "--min-negative-accuracy", "0.9"]).unwrap();
    assert!(
        matches!(cli.command, super::Command::Eval { min_negative_accuracy: Some(value), .. } if value == 0.9)
    );
    for value in ["NaN", "inf", "1.1", "-0.1"] {
        assert!(crate::helpers::probability(value).is_err());
    }
}
use super::*;

#[test]
fn semantic_tag_flags_are_opt_in_and_old_rule_commands_still_parse() {
    let cli = Cli::try_parse_from(["lore", "tags", "suggest", "--book", "synthetic"]).unwrap();
    assert!(matches!(
        cli.command,
        Command::Tags {
            command: TagsCommand::Suggest {
                semantic: false,
                minimum_similarity: None,
                ..
            }
        }
    ));
    let cli = Cli::try_parse_from([
        "lore",
        "tags",
        "suggest",
        "--book",
        "synthetic",
        "--semantic",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Command::Tags {
            command: TagsCommand::Suggest {
                semantic: true,
                minimum_similarity: None,
                ..
            }
        }
    ));
}

#[test]
fn rescue_model_prefers_installed_ocr_then_falls_back_to_helper() {
    let dir = tempfile::tempdir().unwrap();
    let config = VaultConfig {
        ocr_model: "paddleocr-vl-1.6-q8".into(),
        ..VaultConfig::default()
    };
    let ocr = models::by_id(&config.ocr_model).unwrap();
    std::fs::write(ocr.path(dir.path()), b"weights").unwrap();
    std::fs::write(ocr.mmproj_path(dir.path()).unwrap(), b"mmproj").unwrap();
    assert_eq!(
        select_rescue_model(&config, dir.path()).unwrap().id,
        "paddleocr-vl-1.6-q8"
    );
    // Without the OCR projector, the configured helper shadows in only when
    // installed; before that the error names both options.
    std::fs::remove_file(ocr.mmproj_path(dir.path()).unwrap()).unwrap();
    let error = select_rescue_model(&config, dir.path()).unwrap_err();
    assert!(error.contains("paddleocr-vl-1.6-q8"), "{error}");
    assert!(error.contains(&config.helper_model), "{error}");
    let helper = models::by_id(&config.helper_model).unwrap();
    std::fs::write(helper.path(dir.path()), b"weights").unwrap();
    std::fs::write(helper.mmproj_path(dir.path()).unwrap(), b"mmproj").unwrap();
    assert_eq!(
        select_rescue_model(&config, dir.path()).unwrap().id,
        config.helper_model
    );
}

#[test]
fn default_rescue_model_is_paddleocr_vl_18_bf16() {
    let dir = tempfile::tempdir().unwrap();
    let config = VaultConfig::default();
    let ocr = models::by_id(&config.ocr_model).unwrap();
    assert_eq!(ocr.id, "paddleocr-vl-1.8-bf16");
    std::fs::write(ocr.path(dir.path()), b"weights").unwrap();
    std::fs::write(ocr.mmproj_path(dir.path()).unwrap(), b"mmproj").unwrap();
    assert_eq!(
        select_rescue_model(&config, dir.path()).unwrap().id,
        "paddleocr-vl-1.8-bf16"
    );
}

#[test]
fn rescue_dry_run_parses_without_model_flags() {
    let cli = Cli::try_parse_from([
        "lore",
        "rescue",
        "--book",
        "synthetic",
        "--dry-run",
        "--threshold",
        "60",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Command::Rescue {
            ref book,
            page: None,
            threshold,
            dry_run: true,
            ..
        } if book.as_deref() == Some("synthetic") && (threshold - 60.0).abs() < f64::EPSILON
    ));
}

#[test]
fn rescue_dry_run_accepts_formula_loss_flag() {
    let cli = Cli::try_parse_from([
        "lore",
        "rescue",
        "--book",
        "synthetic",
        "--dry-run",
        "--formula-loss",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Command::Rescue {
            formula_loss: true,
            no_formula_loss: false,
            dry_run: true,
            ..
        }
    ));
}

#[test]
fn rescue_dry_run_accepts_no_formula_loss_opt_out() {
    let cli = Cli::try_parse_from([
        "lore",
        "rescue",
        "--book",
        "synthetic",
        "--dry-run",
        "--no-formula-loss",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Command::Rescue {
            formula_loss: false,
            no_formula_loss: true,
            dry_run: true,
            ..
        }
    ));
    assert!(
        Cli::try_parse_from([
            "lore",
            "rescue",
            "--dry-run",
            "--formula-loss",
            "--no-formula-loss",
        ])
        .is_err()
    );
    assert!(super::include_formula_loss_candidates(false, false));
    assert!(super::include_formula_loss_candidates(true, false));
    assert!(!super::include_formula_loss_candidates(false, true));
}

#[test]
fn search_accepts_subject_grade_and_material_type_filters() {
    let cli = Cli::try_parse_from([
        "lore",
        "search",
        "passive voice",
        "--subject",
        "English",
        "--grade",
        "7",
        "--material-type",
        "worksheet",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Command::Search {
            subject: Some(ref subject),
            grade: Some(7),
            material_type: Some(ref material_type),
            ..
        } if subject == "English" && material_type == "worksheet"
    ));
}

#[test]
fn ocr_engine_and_language_flags_are_explicit_and_validated() {
    let cli = Cli::try_parse_from([
        "lore",
        "add",
        "book.pdf",
        "--ocr-engine",
        "rapidocr-torch",
        "--ocr-language",
        "deu+eng",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Command::Add {
            ocr_engine: Some(ref engine),
            ocr_language: Some(ref language),
            ..
        } if engine == "rapidocr-torch" && language == "deu+eng"
    ));
    assert!(
        Cli::try_parse_from(["lore", "add", "book.pdf", "--ocr-engine", "onnxruntime"]).is_err()
    );
}

#[test]
fn similarity_floor_requires_explicit_semantic_mode() {
    assert!(
        Cli::try_parse_from([
            "lore",
            "tags",
            "suggest",
            "--book",
            "synthetic",
            "--minimum-similarity",
            "0.4"
        ])
        .is_err()
    );
    let cli = Cli::try_parse_from([
        "lore",
        "tags",
        "suggest",
        "--book",
        "synthetic",
        "--semantic",
        "--minimum-similarity",
        "0.4",
    ])
    .unwrap();
    assert!(
        matches!(cli.command, Command::Tags { command: TagsCommand::Suggest { semantic: true, minimum_similarity: Some(value), .. } } if value == 0.4)
    );
}

#[test]
fn reinitializing_an_existing_vault_preserves_customized_settings_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");

    let first_vault = Vault::open(&root).unwrap();
    let first = initialize_vault_config(&first_vault, 16_384).unwrap();
    assert!(first.created);
    assert!(root.join("lore.toml").is_file());

    // Customised extraction, OCR, model and MCP settings.
    let custom = concat!(
        "version = 2\n",
        "language = \"en\"\n",
        "dpi = 200\n",
        "ocr_dpi = 400\n",
        "ocr_language = \"deu+eng\"\n",
        "extractor = \"pymupdf\"\n",
        "docling_device = \"cpu\"\n",
        "docling_ocr = \"tesseract\"\n",
        "mcp_enabled = true\n",
    );
    std::fs::write(root.join("lore.toml"), custom).unwrap();

    let second_vault = Vault::open(&root).unwrap();
    let second = initialize_vault_config(&second_vault, 16_384).unwrap();
    assert!(!second.created);
    assert_eq!(
        std::fs::read_to_string(root.join("lore.toml")).unwrap(),
        custom
    );
    assert_eq!(second.config.language, "en");
    assert_eq!(second.config.dpi, 200);
    assert_eq!(second.config.ocr_dpi, 400);
    assert_eq!(second.config.extractor, "pymupdf");
    assert_eq!(second.config.docling_ocr, "tesseract");
    assert!(second.config.mcp_enabled);
    assert!(second.config.ocr_language == "deu+eng");
}
