//! Extraction: the Python sidecar contract, process management, and the ingest pipeline.

pub mod event;
pub mod pipeline;
pub mod runner;

pub use event::ExtractEvent;
pub use pipeline::{IngestRequest, PipelineEvent, ingest, rechunk};
pub use runner::{ExtractOptions, ExtractProcess, Probe, Sidecar, SidecarError};
