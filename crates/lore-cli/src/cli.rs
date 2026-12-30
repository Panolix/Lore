use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::helpers::probability;

#[derive(Parser)]
#[command(
    name = "lore",
    version,
    about = "Lore — a local knowledge base for teaching materials"
)]
pub(crate) struct Cli {
    /// Vault folder. Defaults to the last opened vault, then ~/Documents/Lore.
    #[arg(long, global = true)]
    pub(crate) vault: Option<PathBuf>,

    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Create a vault and remember it.
    Init { path: Option<PathBuf> },

    /// Add PDF, DOCX, PPTX or an image to the vault, extract, chunk and index it.
    Add {
        #[arg(value_name = "FILE")]
        pdf: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        subject: Option<String>,
        #[arg(long)]
        grade: Option<u8>,
        #[arg(long)]
        language: Option<String>,
        /// Material type, for example book, worksheet, guide or curriculum.
        #[arg(long = "type", value_name = "TYPE")]
        material_type: Option<String>,
        /// Skip automatic embeddings after ingest.
        #[arg(long)]
        no_embed: bool,
        /// Skip the Tesseract TSV pass that records OCR confidence.
        #[arg(long)]
        no_ocr_confidence: bool,
        /// Save a book's backend choice; vault clears it. Omitted keeps the choice.
        #[arg(long, value_name = "NAME", value_parser = ["auto", "pymupdf", "docling", "vault"])]
        extractor: Option<String>,
        /// Docling device: auto, cpu or cuda.
        #[arg(long, value_name = "DEVICE")]
        device: Option<String>,
        /// Docling OCR engine. Auto keeps Docling's default.
        #[arg(long, value_name = "ENGINE", value_parser = ["auto", "rapidocr", "rapidocr-torch", "tesseract"])]
        ocr_engine: Option<String>,
        /// OCR language hint, for example deu+eng. Defaults from --language.
        #[arg(long, value_name = "LANGS")]
        ocr_language: Option<String>,
        /// First PDF page or PowerPoint slide (1-based); unavailable for Word.
        #[arg(long)]
        first_page: Option<u32>,
        /// Last PDF page or PowerPoint slide (inclusive); unavailable for Word.
        #[arg(long)]
        last_page: Option<u32>,
        /// Re-extract a finished book in place instead of returning it unchanged.
        #[arg(long)]
        force: bool,
    },

    /// List books in the vault.
    List {
        /// Machine-readable JSON.
        #[arg(long)]
        json: bool,
    },

    /// Search chunks; keyword by default, reranked unless `--no-rerank`.
    Search {
        query: String,
        /// Restrict to one book (slug).
        #[arg(long)]
        book: Option<String>,
        /// Restrict to one subject, as stored on the material.
        #[arg(long)]
        subject: Option<String>,
        /// Restrict to one grade.
        #[arg(long)]
        grade: Option<u8>,
        /// Restrict to one material type, for example book or worksheet.
        #[arg(long = "material-type")]
        material_type: Option<String>,
        /// Restrict to books with approved tags from this curriculum ID.
        #[arg(long)]
        curriculum: Option<String>,
        /// Curriculum node ID, including descendants; requires --curriculum.
        #[arg(long, requires = "curriculum")]
        curriculum_node: Option<String>,
        /// explanation | exercise | solution | summary | vocabulary | assessment | table
        #[arg(long)]
        kind: Option<String>,
        #[arg(long, default_value_t = 8)]
        limit: usize,
        /// Use the selected embedding model for hybrid retrieval.
        #[arg(long)]
        hybrid: bool,
        /// Return the fused order without the reranker.
        #[arg(long)]
        no_rerank: bool,
        /// Machine-readable JSON.
        #[arg(long)]
        json: bool,
    },

    /// Return one unit (passage) by id.
    Unit {
        chunk_id: String,
        #[arg(long)]
        json: bool,
    },

    /// Return one page by scan position or printed number.
    Page {
        book: String,
        page: u32,
        /// Interpret `page` as the number printed on the page.
        #[arg(long)]
        printed: bool,
        #[arg(long)]
        json: bool,
    },

    /// Return the PDF outline or the chapter list.
    Outline {
        book: String,
        #[arg(long)]
        json: bool,
    },

    /// Return an exercise by label (`5.4`) and its solution when found.
    Exercise {
        book: String,
        label: String,
        #[arg(long)]
        json: bool,
    },

    /// List source media, or retrieve an image/table by its media ID.
    Media {
        book: String,
        /// Retrieve actual image bytes (base64 JSON) or complete table content.
        #[arg(long, conflicts_with_all = ["position", "offset", "limit"])]
        id: Option<String>,
        /// PDF page, Word section, slide or image position (1-based).
        #[arg(long)]
        position: Option<u32>,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },

    /// List approved catalog topics.
    Topics {
        /// Read this curriculum's taxonomy instead of the cross-book catalog.
        #[arg(long)]
        curriculum: Option<String>,
        /// Return just this node and its descendants.
        #[arg(long, requires = "curriculum")]
        node: Option<String>,
        #[arg(long)]
        json: bool,
    },

    /// Rebuild chunks and figures for one book from its extraction output.
    Rechunk { slug: String },

    /// Rebuild chunks and the keyword index for every book.
    Reindex,

    /// Rebuild the database from book.json, chunks.jsonl and figures.json.
    Rescan,

    /// Check extraction health: OCR confidence, page and exercise gaps, units.
    Health {
        #[arg(long)]
        book: Option<String>,
        /// Machine-readable JSON.
        #[arg(long)]
        json: bool,
    },

    /// Write a portable bundle: manifest, units with citations, figures, tags.
    Export {
        /// Destination folder. It must be empty or absent.
        out: PathBuf,
        #[arg(long)]
        book: Option<String>,
        #[arg(long)]
        subject: Option<String>,
        #[arg(long)]
        grade: Option<u8>,
        /// Leave out AI captions, summaries and topic overviews.
        #[arg(long)]
        exclude_ai: bool,
        /// Include page images and figure crops.
        #[arg(long)]
        include_images: bool,
        /// Include stored vectors (model id travels with them).
        #[arg(long)]
        include_embeddings: bool,
        /// Include original source files (PDF, Office or image).
        #[arg(long)]
        include_source: bool,
        /// Write a harness snippet for opencode or Claude Desktop.
        #[arg(long = "for", value_name = "TARGET", default_value = "generic")]
        target: String,
    },

    /// Import a bundle into this vault, then rebuild the cache.
    Import {
        bundle: PathBuf,
        /// Replace a book folder that already exists.
        #[arg(long)]
        force: bool,
    },

    /// Copy the master files (everything except `.lore/`) into a new folder
    /// with a SHA-256 manifest.
    Backup {
        /// Destination folder. Omit to create `<vault>/backups/Lore-backup-…`.
        out: Option<PathBuf>,
        /// Proceed even if a job or stage is still marked running.
        #[arg(long)]
        force: bool,
    },

    /// List or recover an interrupted bundle import.
    ImportRecover {
        /// Recovery folder from `.lore/import`; omit to list.
        staging: Option<PathBuf>,
        /// Put the pre-import master folders back.
        #[arg(long, conflicts_with = "keep")]
        restore: bool,
        /// Keep the imported folders and rebuild the cache.
        #[arg(long)]
        keep: bool,
        #[arg(long)]
        json: bool,
    },

    /// List extraction blocks for a book. Use the id with `correct`.
    Blocks {
        slug: String,
        /// Only show one page.
        #[arg(long)]
        page: Option<u32>,
        #[arg(long, default_value_t = 40)]
        limit: usize,
    },

    /// Add, replace or delete a correction for a block, then re-chunk the book.
    Correct {
        slug: String,
        #[arg(long)]
        block: String,
        /// Replacement text.
        #[arg(long, conflicts_with = "delete")]
        text: Option<String>,
        /// Remove the block instead of editing it.
        #[arg(long)]
        delete: bool,
        #[arg(long)]
        note: Option<String>,
    },

    /// List corrections for a book.
    Corrections { slug: String },

    /// Import and inspect curriculum taxonomies.
    Curriculum {
        #[command(subcommand)]
        command: CurriculumCommand,
    },

    /// Suggest, list and approve curriculum tags for a book.
    Tags {
        #[command(subcommand)]
        command: TagsCommand,
    },

    /// Ask the local helper for a proposal. It never applies changes itself.
    Assist {
        #[command(subcommand)]
        command: AssistCommand,
    },

    /// List, approve or reject assistant proposals.
    Proposals {
        #[command(subcommand)]
        command: ProposalsCommand,
    },

    /// Download, list or select local GGUF models.
    Models {
        #[command(subcommand)]
        command: ModelsCommand,
    },

    /// Install, list or select the llama.cpp runtime.
    Runtime {
        #[command(subcommand)]
        command: RuntimeCommand,
    },

    /// Embed chunks with the selected embedding model.
    Embed {
        /// Only this book slug.
        #[arg(long)]
        book: Option<String>,
    },

    /// Describe figure crops with the selected captioning model.
    Caption {
        /// Only this book slug.
        #[arg(long)]
        book: Option<String>,
        /// Replace captions that already exist.
        #[arg(long)]
        force: bool,
    },

    /// Describe figure crops or selected page images/maps with a vision model.
    MediaDescribe {
        /// Book slug.
        book: String,
        /// Exact media id (from `lore media <book>`).
        #[arg(long)]
        id: Option<String>,
        /// Describe every image asset at this source position.
        #[arg(long)]
        position: Option<u32>,
        /// Regenerate an existing draft; reviewed descriptions are never replaced.
        #[arg(long)]
        force: bool,
    },

    /// Transcribe pages whose OCR failed with the helper vision model.
    Rescue {
        /// Only this book slug; defaults to every ready book.
        #[arg(long)]
        book: Option<String>,
        /// Transcribe exactly this page instead of low-confidence candidates.
        #[arg(long, requires = "book")]
        page: Option<u32>,
        /// Treat pages below this OCR confidence as candidates.
        #[arg(long, default_value_t = 50.0)]
        threshold: f64,
        /// Replace an existing rescue transcription.
        #[arg(long)]
        force: bool,
        /// List candidate pages and reasons without running a model.
        #[arg(long)]
        dry_run: bool,
        /// Also include born-digital pages whose formulas likely were lost
        /// (formula-loss pages are included by default; kept for compatibility).
        #[arg(long, conflicts_with = "no_formula_loss")]
        formula_loss: bool,
        /// Exclude born-digital pages whose formulas likely were lost.
        #[arg(long, conflicts_with = "formula_loss")]
        no_formula_loss: bool,
    },

    /// List, approve, reject, or edit reviewed media descriptions.
    MediaReview {
        /// Book slug.
        book: String,
        /// Media id to approve/reject/edit.
        #[arg(long)]
        id: Option<String>,
        /// Store this externally/human-provided text as reviewed.
        #[arg(long, conflicts_with_all = ["approve", "reject"])]
        text: Option<String>,
        /// Mark externally provided text as AI-generated.
        #[arg(long, requires = "text")]
        ai: bool,
        /// Mark the description reviewed.
        #[arg(long, conflicts_with = "reject")]
        approve: bool,
        /// Return the description to draft state.
        #[arg(long)]
        reject: bool,
        #[arg(long)]
        json: bool,
    },

    /// Write chapter and section summaries with the selected summarizer.
    Summarize {
        /// Only this book slug.
        #[arg(long)]
        book: Option<String>,
        /// Replace summaries that already exist.
        #[arg(long)]
        force: bool,
    },

    /// Build the cross-book catalog and topic index.
    Catalog {
        /// Print JSON instead of writing catalog files.
        #[arg(long)]
        json: bool,
        /// Write cross-book topic overviews with the selected summarizer.
        #[arg(long)]
        synthesize: bool,
        /// Replace existing topic overviews.
        #[arg(long)]
        force: bool,
        /// Merge two topic names; repeatable. The first name is kept.
        #[arg(long, value_name = "KEEP=OTHER")]
        merge: Vec<String>,
        /// Remove a name from the manual topic merges.
        #[arg(long, value_name = "NAME")]
        unmerge: Vec<String>,
    },

    /// Remove a correction, restoring the extracted text.
    Uncorrect {
        slug: String,
        #[arg(long)]
        block: String,
    },

    /// Run the retrieval evaluation set (recall@5, recall@10, MRR).
    Eval {
        /// Path to questions.jsonl. Defaults to <vault>/eval/questions.jsonl.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Print a machine-readable report.
        #[arg(long)]
        json: bool,
        /// Exit with code 2 if recall@5 is below this value.
        #[arg(long, value_parser = probability)]
        min_recall: Option<f32>,
        /// Exit with code 2 if negative-case accuracy is below this value.
        #[arg(long, value_parser = probability)]
        min_negative_accuracy: Option<f32>,
        /// Use the selected embedding model for hybrid retrieval.
        #[arg(long)]
        hybrid: bool,
        /// Return the fused order without the reranker.
        #[arg(long)]
        no_rerank: bool,
        /// Override the no-keyword hybrid dense floor (0..1); requires --hybrid.
        #[arg(long, value_parser = probability)]
        dense_floor: Option<f32>,
    },

    /// Serve the vault to MCP clients over stdio (read-only).
    Serve,

    /// Show environment, sidecar and vault diagnostics.
    Doctor,

    /// Clean rebuildable caches and incomplete model downloads.
    Gc {
        /// Report what would be removed without changing anything.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum AssistCommand {
    /// Run a typed assistant task.
    Run {
        /// Only `infer-metadata` is implemented.
        #[arg(long, default_value = "infer-metadata")]
        task: String,
        #[arg(long)]
        book: String,
        /// Print the prompt without loading a model.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum ProposalsCommand {
    List,
    Approve {
        id: String,
    },
    Reject {
        id: String,
    },
    /// Recover a proposal left in `applying` by an interruption.
    Recover {
        id: String,
        #[arg(long, conflicts_with = "dismiss")]
        retry: bool,
        #[arg(long)]
        dismiss: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum CurriculumCommand {
    /// Copy a curriculum YAML/JSON into the vault and validate it.
    Import { file: PathBuf },
    /// List the stored curricula.
    List,
    /// Print one curriculum tree.
    Show { id: String },
}

#[derive(Subcommand)]
pub(crate) enum TagsCommand {
    /// Compute tag candidates; semantic mode uses the selected local model.
    Suggest {
        #[arg(long)]
        book: String,
        /// Curriculum id; defaults to the only stored curriculum.
        #[arg(long)]
        curriculum: Option<String>,
        /// Find paraphrase/multilingual candidates using fresh GPU embeddings.
        #[arg(long)]
        semantic: bool,
        /// Raw cosine floor for review candidates, not a confidence probability.
        #[arg(long, requires = "semantic")]
        minimum_similarity: Option<f32>,
    },
    /// List current suggestions.
    List {
        #[arg(long)]
        book: String,
    },
    /// Approve a suggestion.
    Approve {
        #[arg(long)]
        book: String,
        #[arg(long)]
        unit: String,
        #[arg(long)]
        node: String,
    },
    /// Reject a suggestion.
    Reject {
        #[arg(long)]
        book: String,
        #[arg(long)]
        unit: String,
        #[arg(long)]
        node: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum ModelsCommand {
    /// Show the catalog, installed models and this machine's recommendations.
    List,
    /// Download a model by id, or the recommended set for this hardware.
    Pull {
        id: Option<String>,
        /// Download every recommended model that is missing and select them.
        #[arg(long)]
        recommended: bool,
        /// With --recommended: download only, do not change the selection.
        #[arg(long)]
        download_only: bool,
    },
    /// Select a downloaded model for its role in this vault.
    Use { id: String },
    /// Delete a model's files from disk.
    Remove { id: String },
    /// Print the SHA-256 of an installed model so it can be pinned in models.json.
    Verify { id: String },
    /// Print the models folder.
    Dir,
}

#[derive(Subcommand)]
pub(crate) enum RuntimeCommand {
    /// Show the pinned llama.cpp builds and whether they are installed.
    List,
    /// Download, verify and install a runtime; defaults to this machine's backend.
    Install {
        #[arg(long)]
        id: Option<String>,
    },
    /// Make an installed runtime the one Lore starts.
    Use { id: String },
    /// Delete an installed runtime.
    Remove { id: String },
}
