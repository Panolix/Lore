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
