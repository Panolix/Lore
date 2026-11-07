//! Lore domain: vault layout, SQLite state, configuration, hardware detection.

pub mod catalog;
pub mod chunk;
pub mod config;
pub mod corrections;
pub mod db;
pub mod error;
pub mod eval;
pub mod hardware;
pub mod model;
pub mod models;
pub mod rerank;
pub mod revision;
pub mod summaries;
pub mod vault;

pub use catalog::{
    Catalog, CatalogBook, CatalogChapter, CatalogOverrides, CatalogTopic, TopicRef,
    apply_overrides, build as build_catalog, carry_over_synthesis, chapters_from_chunks,
    read_catalog, read_overrides, render_markdown, write_catalog, write_overrides,
};
pub use chunk::{
    Chunk, ChunkOptions, PageDoc, chunk_book, read_blocks, read_chunks, read_structure,
};
pub use config::{AppConfig, VaultConfig};
pub use corrections::{
    ApplyReport, Correction, CorrectionConflict, CorrectionOp, apply_corrections, load_corrections,
    new_correction, text_hash, upsert_correction, write_corrections,
};
pub use db::{FigureRow, SearchFilters, SearchHit, StageRow, Store};
pub use error::{CoreError, Result};
pub use eval::{EvalQuestion, EvalReport, evaluate, parse_questions};
pub use hardware::{Gpu, Hardware};
pub use model::{Book, BookStatus, MATERIAL_TYPE_SUGGESTIONS, Stage, StageStatus};
pub use models::{ModelRole, ModelSpec, catalog, default_models_dir, recommended_set};
pub use revision::Revision;
pub use summaries::{
    SummaryRow, SummarySource, apply_review, attach_parents, chapter_sources, restore_draft,
    restore_revision, section_sources,
};
pub use vault::{
    Vault, default_vault_root, read_figures, read_summaries, sha256_file, slugify, write_figures,
    write_stage_manifest, write_summaries,
};
