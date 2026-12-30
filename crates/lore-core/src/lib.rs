//! Lore domain: vault layout, SQLite state, configuration and machine profile.

pub mod assist;
pub mod backup;
pub mod bookfile;
pub mod catalog;
pub mod chunk;
pub mod config;
pub mod corrections;
pub mod curriculum;
pub mod db;
pub mod error;
pub mod eval;
pub mod export;
pub mod fsutil;
pub mod health;
pub mod lookup;
pub mod machine;
pub mod media;
pub mod media_description;
pub mod model;
pub mod models;
pub mod query_fields;
pub mod ranking;
mod reading_order;
pub mod relations;
pub mod rerank;
pub mod rescan;
pub mod rescue;
pub mod revision;
pub mod runtime;
pub mod source;
pub mod structure;
pub mod summaries;
pub mod taxonomy;
pub mod textfix;
pub mod vault;

pub use assist::{
    Proposal, ProposalRecovery, append_proposal, apply as apply_proposal, incomplete_proposals,
    mark as mark_proposal, metadata_prompt, new_metadata_proposal, parse_json_reply,
    proposals_path, read_proposals, recover_proposal, write_proposals,
};
pub use backup::{BackupReport, backup_folder_name, backup_vault};
pub use bookfile::{
    BookCounts, BookFile, SCHEMA_VERSION, VaultFile, book_file_path, ensure_vault_file,
    read_book_file, sync_book_files_once, sync_book_tags_once, write_book_file,
    write_book_file_preserving,
};
pub use catalog::{
    Catalog, CatalogBook, CatalogChapter, CatalogOverrides, CatalogTopic, CatalogWriteGuard,
    TopicRef, apply_overrides, build as build_catalog,
    build_with_control as build_catalog_with_control, carry_over_synthesis, catalog_write_guard,
    chapters_from_chunks, read_catalog, read_overrides, render_markdown, write_catalog,
    write_overrides,
};
pub use chunk::{
    Chunk, ChunkOptions, PAGE_MARKER_PREFIX, PAGE_MARKER_SUFFIX, PageDoc, chunk_book,
    chunk_book_unlinked, content_hash, embedding_context, embedding_input, embedding_input_hash,
    link_solutions, read_blocks, read_chunks,
};
pub use config::{AppConfig, Extractor, UiLanguage, VaultConfig};
pub use corrections::{
    ApplyReport, Correction, CorrectionConflict, CorrectionOp, apply_corrections, load_corrections,
    new_correction, text_hash, upsert_correction, write_corrections,
};
pub use curriculum::{
    Curriculum, CurriculumNode, TagEvidence, TagFile, TagSuggestion, approve_tag, curriculum_dir,
    decide as decide_tag, flatten as flatten_curriculum, list_curricula, load_curriculum,
    save_curriculum, suggest as suggest_tags, suggest_for_book,
};
pub use db::{
    ChapterOutline, FigureRow, MIN_HYBRID_DENSE_SIMILARITY, MediaHit, SearchFilters, SearchHit,
    StageRow, Stats, Store, VectorCache, query_terms, recover_interrupted_jobs_for_vault,
};
pub use error::{CoreError, Result};
pub use eval::{EvalQuestion, EvalReport, evaluate, parse_questions};
pub use export::{
    BUNDLE_SCHEMA_VERSION, ExportOptions, ExportReport, ExportTarget, ImportJournal,
    ImportJournalEntry, ImportRecovery, ImportRecoveryAction, ImportReport, Manifest, export,
    import, recover_import, scan_import_recovery,
};
pub use fsutil::{write_atomic, write_json_atomic, write_text_atomic};
pub use health::{
    BookHealth, HealthIssue, HealthMetrics, RescueCandidate, check_all, check_book,
    low_confidence_page_numbers, rescue_candidate_pages, rescue_candidate_report,
    rescue_candidate_report_with_options, write_health,
};
pub use lookup::{
    exercise_payload, outline_payload, page_payload, page_text, printed_label, printed_to_scan,
    source_position_range, topics_payload, truncate_chars, unit_payload,
};
pub use machine::{
    AcceleratorKind, MachineProfile, ROUTER_MEMORY_BUDGET_ENV, active_router_memory_budget_mb,
    env_router_memory_budget_mb, machine_path, parse_router_memory_budget_env,
    resolve_router_memory_budget_mb,
};
pub use media_description::{
    MediaDescription, description_path, read_media_descriptions,
    set_reviewed as set_media_reviewed, upsert as upsert_media_description,
    write_media_descriptions,
};
pub use model::{
    Book, BookStatus, MATERIAL_TYPE_SUGGESTIONS, Stage, StageStatus, format_grades,
    format_grades_label, infer_grades_from_category, infer_grades_from_title, infer_material_type,
    infer_subject, normalize_grades, normalize_language, parse_grades, sanitize_tag, sanitize_tags,
};
pub use models::{
    ModelRole, ModelSpec, ServerSettings, catalog, default_models_dir, recommended_set,
};
pub use rescan::{
    RescanReport, chunks_from_files, chunks_from_files_with_context, rescan,
    rescan_books_with_masters, rescan_cache_only, rescan_with_control, scope_figures,
};
pub use rescue::{
    RescuePage, apply_rescued_pages, clean_rescue_markdown, crop_png_norm,
    page_signature as rescue_page_signature, page_signatures as rescue_page_signatures,
    read_rescues, read_scanner_glare_bboxes, rescue_is_current, rescue_path,
    rescue_text_quality_score, should_accept_page_rescue, should_accept_page_rescue_with_context,
    should_accept_rescue, strip_running_header_footer_duplicates, upsert_rescue, write_rescues,
};
pub use revision::Revision;
pub use source::{SOURCE_EXTENSIONS, SourceFormat, SourceLocation, source_filename, source_path};
pub use structure::{
    ChapterBoundary, OutlineEntry, STRUCTURE_SCHEMA_VERSION, SectionRole, StructureFile,
    apply as apply_structure, boundary_for_page, chapter_for_page, chunk_roles,
    classify_chapter_role, from_outline_entries, normalize_chunk_roles, read_structure,
    role_for_page, structure_path, write_structure, write_structure_from_outline_if_absent,
};
pub use summaries::{
    SummaryRow, SummarySource, apply_review, attach_parents, chapter_sources, restore_draft,
    restore_revision, section_sources,
};
pub use vault::{
    Vault, WriterGuard, default_vault_root, read_figures, read_summaries, sha256_file, slugify,
    write_figures, write_stage_manifest, write_summaries,
};
