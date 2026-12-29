//! Extraction: the Python sidecar contract, process management, and the ingest pipeline.

pub mod embed;
pub mod enrich;
pub mod event;
pub mod pipeline;
pub mod rescue;
pub mod runner;
pub mod semantic_tags;
pub mod setup;

pub use embed::{
    EmbedOutcome, EmbeddingClient, LlamaServerEmbedding, RouterEmbedding, embed_book,
    embed_book_with_cancel,
};
pub use enrich::{
    CaptionOutcome, ModelClient, RouterHelper, SummaryOutcome, caption_book,
    caption_book_with_cancel, describe_media_book, describe_media_book_with_cancel, summarize_book,
    summarize_book_with_cancel, synthesize_topics,
};
pub use event::ExtractEvent;
pub use pipeline::{
    IngestRequest, PipelineEvent, RechunkOutcome, ingest, rechunk, rechunk_with_report,
    restore_figure_metadata,
};
pub use rescue::{RescueOutcome, rescue_book, rescue_book_pages, rescue_book_pages_with_options};
pub use runner::{ExtractOptions, ExtractProcess, Probe, Sidecar, SidecarError};
