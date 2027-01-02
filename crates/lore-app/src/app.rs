use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{
    Align, Align2, Color32, CornerRadius, Key, Layout, Margin, Modifiers, Rect, RichText, Stroke,
    UiBuilder, Vec2,
};
use lore_core::models::{self, ModelRole};
use lore_core::{
    AppConfig, Book, ExportOptions, ExportTarget, FigureRow, MachineProfile, SearchHit, Store,
    Vault, VaultConfig, default_vault_root, read_figures,
};
use lore_extract::{ExtractEvent, IngestRequest, PipelineEvent, Sidecar, ingest};

use crate::catalog_worker::{
    CatalogEvent, CatalogOperation, CatalogState, CatalogWorker, SynthesisRequest,
};
use crate::i18n::{self, t};
use crate::images::ImageCache;
use crate::inspection_worker::{
    InspectionWorker, Output as InspectionOutput, Task as InspectionTask,
};
use crate::search_worker::{SearchEvent, SearchInput, SearchOutput, SearchRequest, SearchWorker};
use crate::theme;
use crate::vault_worker::{TaskContext, VaultEvent, VaultOutcome, VaultState, VaultWorker};
use crate::widgets::{self, Icon};

mod chrome;
mod dialogs;
mod helpers;
mod ingest;
mod model_actions;

pub(crate) use helpers::*;

/// How many hits the Search screen shows.
pub(crate) const SEARCH_LIMIT: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SortBy {
    Recent,
    Title,
    Subject,
}

impl SortBy {
    pub(crate) fn label(self) -> &'static str {
        self.label_in(lore_core::UiLanguage::En)
    }

    pub(crate) fn label_in(self, lang: lore_core::UiLanguage) -> &'static str {
        match (lang, self) {
            (lore_core::UiLanguage::De, SortBy::Recent) => "Zuletzt hinzugefügt",
            (lore_core::UiLanguage::De, SortBy::Title) => "Titel",
            (lore_core::UiLanguage::De, SortBy::Subject) => "Fach",
            (lore_core::UiLanguage::En, SortBy::Recent) => "Recently added",
            (lore_core::UiLanguage::En, SortBy::Title) => "Title",
            (lore_core::UiLanguage::En, SortBy::Subject) => "Subject",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    Library,
    Jobs,
    Search,
    Catalog,
    Review,
    Health,
    Models,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReviewKind {
    Figure,
    Summary,
    MediaDescription,
}

#[derive(Clone)]
pub(crate) struct ReviewItem {
    pub kind: ReviewKind,
    pub key: String,
    pub book_id: i64,
    pub book_title: String,
    pub ref_id: String,
    pub title: String,
    pub badge: String,
    pub pages: String,
    pub order: u32,
    pub text: String,
    pub draft: Option<String>,
    pub image: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReviewMode {
    Content,
    Suggestions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SuggestionKind {
    Tag,
    Proposal,
}

#[derive(Clone)]
pub(crate) struct SuggestionItem {
    pub kind: SuggestionKind,
    pub book_slug: String,
    pub headline: String,
    pub detail: String,
    pub unit_id: String,
    pub node_id: String,
    pub proposal_id: String,
    pub source: String,
}

pub(crate) enum ReviewConfirmation {
    Content(Vec<ReviewItem>),
    Suggestions(Vec<SuggestionItem>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DetailTab {
    Text,
    Figures,
    Summaries,
    Structure,
}

/// One chapter currently present in the indexed chunks, shown read-only in
/// the Structure tab so an empty manual override does not look like missing
/// data. The teacher can copy these boundaries into the editor and adjust them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DetectedChapter {
    pub title: String,
    pub start_page: u32,
    pub units: usize,
    pub sections: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct Detail {
    pub book_id: i64,
    pub source_format: lore_core::SourceFormat,
    pub tab: DetailTab,
    pub pages: Vec<(u32, String)>,
    pub page: u32,
    pub printed_pages: std::collections::HashMap<u32, String>,
    pub structure: lore_core::StructureFile,
    pub detected_chapters: Vec<DetectedChapter>,
    pub structure_save: bool,
    pub stages: Vec<lore_core::StageRow>,
    pub figures: Vec<FigureRow>,
    pub summaries: Vec<lore_core::SummaryRow>,
    pub request_caption: Option<bool>,
    pub request_summaries: Option<bool>,
    /// Page number requested for a one-page vision rescue.
    pub request_rescue: Option<u32>,
    pub figure_editing: bool,
    pub figure_draft: String,
    pub summary_editing: Option<String>,
    pub summary_draft: String,
    pub summary_approve: Option<String>,
    pub summary_save: Option<String>,
    pub summary_restore: Option<String>,
    pub summary_restore_revision: Option<(String, usize)>,
    pub title: String,
    pub subject: String,
    pub grade: String,
    pub language: String,
    pub material_type: String,
    pub tags: Vec<String>,
    pub extractor: Option<lore_core::Extractor>,
    pub open_figure: Option<String>,
    pub editing: bool,
}

pub(crate) const LOADING_DELAY: Duration = Duration::from_millis(250);

/// Delay spinners and loading text so fast local reads never flash a loading screen.
pub(crate) fn is_slow(since: Option<std::time::Instant>) -> bool {
    since.is_some_and(|started| started.elapsed() >= LOADING_DELAY)
}

pub(crate) struct SearchState {
    pub query: String,
    pub kind: Option<String>,
    pub book_id: Option<i64>,
    pub subject: Option<String>,
    pub grade: Option<u8>,
    pub material_type: Option<String>,
    pub curriculum: Option<lore_core::taxonomy::CurriculumSelection>,
    pub hits: Vec<SearchHit>,
    pub media_hits: Vec<lore_core::MediaHit>,
    pub selected: Option<usize>,
    pub elapsed_ms: f32,
    pub hybrid: bool,
    pub rerank: bool,
    pub pending: Option<u64>,
    pub pending_since: Option<std::time::Instant>,
    pub submitted: Option<SearchInput>,
    /// Hit whose context was already scrolled to its first match. Reset when a
    /// different hit is opened so long passages start at the highlighted term.
    pub context_scrolled: Option<String>,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            query: String::new(),
            kind: None,
            book_id: None,
            subject: None,
            grade: None,
            material_type: None,
            curriculum: None,
            hits: Vec::new(),
            media_hits: Vec::new(),
            selected: None,
            elapsed_ms: 0.0,
            hybrid: false,
            // Across the bilingual textbook/worksheet eval set the installed
            // 0.6B reranker improved keyword MRR 0.955 -> 0.982 and hybrid MRR
            // 0.970 -> 0.975 with no recall loss. Keyword+rerank is the best
            // all-round default; hybrid stays opt-in for semantic recall.
            // The search view turns rerank off automatically when no model is
            // installed.
            rerank: true,
            pending: None,
            pending_since: None,
            submitted: None,
            context_scrolled: None,
        }
    }
}

impl SearchState {
    pub fn input(&self) -> SearchInput {
        SearchInput {
            query: self.query.clone(),
            kind: self.kind.clone(),
            book_id: self.book_id,
            subject: self.subject.clone(),
            grade: self.grade,
            material_type: self.material_type.clone(),
            curriculum: self.curriculum.clone(),
            hybrid: self.hybrid,
            rerank: self.rerank,
        }
    }

    fn clear_results(&mut self) {
        self.pending = None;
        self.pending_since = None;
        self.submitted = None;
        self.hits.clear();
        self.media_hits.clear();
        self.selected = None;
        self.elapsed_ms = 0.0;
        self.context_scrolled = None;
    }

    pub fn is_slow_pending(&self) -> bool {
        self.pending.is_some() && is_slow(self.pending_since)
    }

    pub fn pending_uses_models(&self) -> bool {
        self.submitted
            .as_ref()
            .is_some_and(|input| !input.query.trim().is_empty() && (input.hybrid || input.rerank))
    }

    pub fn has_filters(&self) -> bool {
        self.input().has_filters()
    }

    pub fn clear_filters(&mut self) {
        self.kind = None;
        self.book_id = None;
        self.subject = None;
        self.grade = None;
        self.material_type = None;
        self.curriculum = None;
    }

    /// Only the most recently submitted input can replace results or errors.
    fn accept(&mut self, id: u64, result: Result<SearchOutput, String>) -> Option<Vec<String>> {
        if self.pending != Some(id) || self.submitted.as_ref() != Some(&self.input()) {
            return None;
        }
        self.pending = None;
        self.pending_since = None;
        match result {
            Ok(output) => {
                self.selected = if output.hits.is_empty() {
                    None
                } else {
                    Some(0)
                };
                self.hits = output.hits;
                self.media_hits = output.media_hits;
                self.elapsed_ms = output.elapsed_ms;
                Some(output.warnings)
            }
            Err(error) => Some(vec![error]),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobState {
    Running,
    Done,
    Failed,
    Canceled,
}

pub(crate) struct JobView {
    pub run: u64,
    pub title: String,
    pub progress: f32,
    pub page: u32,
    pub total: u32,
    pub state: JobState,
    pub message: String,
}

pub(crate) struct SemanticTagDraft {
    pub book_id: i64,
    pub choices: Vec<(PathBuf, String)>,
    pub selected: Option<usize>,
    pub minimum_similarity: f32,
}

#[derive(Clone)]
pub(crate) enum DownloadState {
    Running,
    Done,
    Cancelled,
    Failed(String),
}

pub(crate) struct ModelDownload {
    received: AtomicU64,
    total: AtomicU64,
    cancel: std::sync::atomic::AtomicBool,
    state: Mutex<DownloadState>,
}

impl Default for ModelDownload {
    fn default() -> Self {
        Self {
            received: AtomicU64::new(0),
            total: AtomicU64::new(0),
            cancel: std::sync::atomic::AtomicBool::new(false),
            state: Mutex::new(DownloadState::Running),
        }
    }
}

impl ModelDownload {
    /// Ask the download thread to stop after the current 1 MiB block. The
    /// `.part` file is kept so the next attempt resumes.
    pub fn cancel(&self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            0.0
        } else {
            self.received.load(Ordering::Relaxed) as f32 / total as f32
        }
    }

    pub fn received_mb(&self) -> f32 {
        self.received.load(Ordering::Relaxed) as f32 / 1e6
    }

    pub fn total_mb(&self) -> f32 {
        self.total.load(Ordering::Relaxed) as f32 / 1e6
    }

    pub fn state(&self) -> DownloadState {
        self.state
            .lock()
            .map(|state| state.clone())
            .unwrap_or_else(|_| {
                DownloadState::Failed(
                    "Download worker state was poisoned; retry the download".into(),
                )
            })
    }
}

/// Batch imports queue one thread per file. Heavy extraction, embedding and
/// model-server startup must still run one at a time, or several Docling jobs
/// and llama-server instances fight over the same GPU and vault.
static INGEST_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

enum UiEvent {
    StageStarted {
        run: u64,
        stage: lore_core::Stage,
    },
    Extract {
        run: u64,
        event: ExtractEvent,
    },
    StageFinished {
        run: u64,
        message: String,
    },
    Finished {
        run: u64,
        pages: u32,
        chunks: usize,
        figures: usize,
    },
    Ingested {
        run: u64,
        book_id: i64,
    },
    AlreadyPresent {
        run: u64,
        title: String,
    },
    Failed {
        run: u64,
        message: String,
    },
    Canceled {
        run: u64,
    },
    ModelJobCanceled {
        run: u64,
    },
    ModelJob {
        run: u64,
        progress: f32,
        message: String,
    },
    ModelJobDone {
        run: u64,
        message: String,
    },
    ModelJobFailed {
        run: u64,
        message: String,
    },
    ExportDone {
        message: String,
        ok: bool,
        dir: Option<PathBuf>,
    },
    SidecarProbe {
        sidecar: Sidecar,
        summary: Option<String>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsSection {
    Vault,
    Extraction,
    Index,
    Mcp,
    Models,
    Interface,
    About,
}

impl SettingsSection {
    pub(crate) const ALL: [SettingsSection; 7] = [
        SettingsSection::Vault,
        SettingsSection::Extraction,
        SettingsSection::Index,
        SettingsSection::Mcp,
        SettingsSection::Models,
        SettingsSection::Interface,
        SettingsSection::About,
    ];

    pub(crate) fn label_in(self, lang: lore_core::UiLanguage) -> &'static str {
        match (lang, self) {
            (lore_core::UiLanguage::De, SettingsSection::Vault) => "Tresor",
            (lore_core::UiLanguage::De, SettingsSection::Extraction) => "Extraktion",
            (lore_core::UiLanguage::De, SettingsSection::Index) => "Suchindex",
            (lore_core::UiLanguage::De, SettingsSection::Mcp) => "MCP",
            (lore_core::UiLanguage::De, SettingsSection::Models) => "Modelle",
            (lore_core::UiLanguage::De, SettingsSection::Interface) => "Oberfläche",
            (lore_core::UiLanguage::De, SettingsSection::About) => "Über",
            (lore_core::UiLanguage::En, SettingsSection::Vault) => "Vault",
            (lore_core::UiLanguage::En, SettingsSection::Extraction) => "Extraction",
            (lore_core::UiLanguage::En, SettingsSection::Index) => "Index",
            (lore_core::UiLanguage::En, SettingsSection::Mcp) => "MCP",
            (lore_core::UiLanguage::En, SettingsSection::Models) => "Models",
            (lore_core::UiLanguage::En, SettingsSection::Interface) => "Interface",
            (lore_core::UiLanguage::En, SettingsSection::About) => "About",
        }
    }

    pub(crate) fn hint_in(self, lang: lore_core::UiLanguage) -> &'static str {
        match (lang, self) {
            (lore_core::UiLanguage::De, SettingsSection::Vault) => {
                "Speicherort, Pakete und Sicherung"
            }
            (lore_core::UiLanguage::De, SettingsSection::Extraction) => {
                "Auslesen aus PDFs und Dokumenten"
            }
            (lore_core::UiLanguage::De, SettingsSection::Index) => "Suche, Vektoren und Lehrpläne",
            (lore_core::UiLanguage::De, SettingsSection::Mcp) => {
                "KI-Agenten: nur lesender MCP-Zugriff"
            }
            (lore_core::UiLanguage::De, SettingsSection::Models) => {
                "Lokale GGUF-Modelle, Runtime und Downloads"
            }
            (lore_core::UiLanguage::De, SettingsSection::Interface) => {
                "Sprache, Skalierung und Tastenkürzel"
            }
            (lore_core::UiLanguage::De, SettingsSection::About) => "System- und Versionsinfos",
            (lore_core::UiLanguage::En, SettingsSection::Vault) => "Location and storage",
            (lore_core::UiLanguage::En, SettingsSection::Extraction) => {
                "What gets pulled from PDFs"
            }
            (lore_core::UiLanguage::En, SettingsSection::Index) => "Search and rebuild",
            (lore_core::UiLanguage::En, SettingsSection::Mcp) => {
                "Read-only MCP access for AI agents"
            }
            (lore_core::UiLanguage::En, SettingsSection::Models) => {
                "Local GGUF models, runtime, and downloads"
            }
            (lore_core::UiLanguage::En, SettingsSection::Interface) => {
                "Language, size and shortcuts"
            }
            (lore_core::UiLanguage::En, SettingsSection::About) => "Build information",
        }
    }
}

pub(crate) struct Toast {
    text: String,
    error: bool,
    expires_at: f64,
}

pub(crate) enum DetailAction {
    None,
    Back,
    OpenSource,
    OpenFolder,
    Export,
    Delete,
    Reextract,
    SuggestTags,
    SuggestSemanticTags,
    AssistMetadata,
}

fn server_options(
    spec: &lore_core::ModelSpec,
    mode: lore_infer::Mode,
    models_dir: &std::path::Path,
) -> lore_infer::ServerOptions {
    let mut options = lore_infer::ServerOptions::new(mode);
    options.ngl = spec.server.ngl;
    options.ctx = spec.server.ctx;
    options.kv = spec.server.kv.clone();
    options.batch = spec.server.batch;
    options.ubatch = spec.server.ubatch;
    options.cache_ram = spec.server.cache_ram;
    options.pooling = spec.server.pooling.clone();
    options.parallel = spec.server.parallel;
    options.jinja = spec.server.jinja || mode == lore_infer::Mode::Chat;
    options.spec_type = spec.server.spec_type.clone();
    options.spec_draft_n_max = spec.server.spec_draft_n_max;
    options.reasoning = spec.server.reasoning.clone();
    options.flash_attn = spec.server.flash_attn.clone();
    options.image_min_tokens = spec.server.image_min_tokens;
    options.image_max_tokens = spec.server.image_max_tokens;
    options.mmproj = spec.mmproj_path(models_dir);
    options
}

pub struct LoreApp {
    pub(crate) vault: Vault,
    pub(crate) store: Store,
    pub(crate) vault_config: VaultConfig,
    pub(crate) machine: MachineProfile,
    pub(crate) ui_scale: f32,
    saved_ui_scale: f32,
    pub(crate) ui_language: lore_core::UiLanguage,
    pub(crate) fatal_error: Option<String>,
    pub(crate) sidecar: Sidecar,
    pub(crate) sidecar_probe: Option<String>,

    pub(crate) brand_icon: Option<egui::TextureHandle>,
    pub(crate) recent_vaults: Vec<PathBuf>,
    pub(crate) books: Vec<Book>,
    pub(crate) stats: lore_core::Stats,
    pub(crate) search_embedding_count: usize,
    pub(crate) selected: Option<i64>,
    pub(crate) detail: Option<Detail>,
    pub(crate) detail_pending: Option<u64>,
    pub(crate) pending_detail_page: Option<(i64, u32)>,
    pub(crate) pending_detail_target: Option<(i64, DetailTab, Option<String>)>,
    pub(crate) detail_error: Option<String>,
    inspection_worker: InspectionWorker,
    pub(crate) screen: Screen,
    pub(crate) catalog: Option<lore_core::Catalog>,
    pub(crate) semantic_tag_draft: Option<SemanticTagDraft>,
    semantic_tag_jobs: HashMap<u64, i64>,
    pub(crate) catalog_work: CatalogState,
    catalog_worker: CatalogWorker,
    pub(crate) vault_work: VaultState,
    vault_worker: VaultWorker,
    pub(crate) review_items: Option<Vec<ReviewItem>>,
    pub(crate) review_mode: ReviewMode,
    pub(crate) suggestion_items: Option<Vec<SuggestionItem>>,
    pub(crate) review_pending: Option<u64>,
    pub(crate) review_pending_since: Option<std::time::Instant>,
    pub(crate) review_errors: Vec<String>,
    pub(crate) incomplete_proposals: Vec<lore_core::Proposal>,
    pub(crate) review_confirmation: Option<ReviewConfirmation>,
    /// Suggestions default to heading matches; text-only matches are noisier.
    pub(crate) suggestion_all: bool,
    /// Optional book slug filter for the global suggestions queue.
    pub(crate) suggestion_book: Option<String>,
    pub(crate) health_reports: Option<Vec<lore_core::BookHealth>>,
    pub(crate) health_pending: Option<u64>,
    pub(crate) health_pending_since: Option<std::time::Instant>,
    pub(crate) health_error: Option<String>,
    pub(crate) review_editing: Option<String>,
    pub(crate) review_draft: String,
    pub(crate) sort_by: SortBy,
    pub(crate) settings_section: SettingsSection,
    pub(crate) filter: String,
    /// Virtual library folders derived from material metadata, not disk paths.
    pub(crate) library_subject: Option<String>,
    pub(crate) library_grade: Option<u8>,
    pub(crate) jobs: Vec<JobView>,
    pub(crate) next_run: u64,

    pub(crate) search: SearchState,
    pub(crate) images: ImageCache,
    pub(crate) models_dir: PathBuf,
    pub(crate) downloads: HashMap<String, Arc<ModelDownload>>,
    /// llama.cpp runtime downloads, keyed by runtime id.
    pub(crate) runtime_downloads: HashMap<String, Arc<ModelDownload>>,
    pub(crate) cancel_jobs: HashMap<u64, Arc<AtomicBool>>,
    /// Model ids to activate as soon as their download finishes.
    pub(crate) select_after_download: HashSet<String>,
    /// The worker keeps one interactive router warm without blocking egui.
    search_worker: SearchWorker,
    pub(crate) search_taxonomies: Vec<lore_core::Curriculum>,
    deleting_models: HashSet<String>,
    pub(crate) confirm_delete: Option<i64>,
    pub(crate) confirm_model_delete: Option<String>,
    pub(crate) confirm_runtime_delete: Option<String>,
    /// Offer to install llama.cpp when an operation needs it.
    pub(crate) runtime_prompt: bool,
    pub(crate) confirm_orphan_cleanup: bool,
    pub(crate) show_optional_models: bool,
    pub(crate) merge_topic: Option<String>,
    pub(crate) merge_target: String,
    pub(crate) export_open: bool,
    pub(crate) export_dir: Option<PathBuf>,
    pub(crate) export_name: String,
    pub(crate) export_name_custom: bool,
    pub(crate) last_export_dir: Option<PathBuf>,
    pub(crate) export_exclude_ai: bool,
    pub(crate) export_images: bool,
    pub(crate) export_embeddings: bool,
    pub(crate) export_source: bool,
    pub(crate) export_target: usize,
    pub(crate) export_book: Option<String>,
    pub(crate) export_subject: Option<String>,
    pub(crate) export_grade: Option<u8>,
    pub(crate) import_confirm: Option<(PathBuf, lore_core::Manifest, Vec<String>)>,
    pub(crate) upload_open: bool,
    pub(crate) upload_subject: String,
    pub(crate) upload_grade: String,
    pub(crate) upload_type: String,
    pub(crate) upload_language: String,
    pub(crate) upload_title: String,
    pub(crate) upload_pages: String,
    pub(crate) upload_all_pages: bool,
    pub(crate) upload_review_open: bool,
    pub(crate) pending_uploads: Vec<PathBuf>,
    pub(crate) pending_titles: Vec<String>,
    pub(crate) focus_search: bool,
    pub(crate) toast: Option<Toast>,

    tx: Sender<UiEvent>,
    rx: Receiver<UiEvent>,
}

impl LoreApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> lore_core::Result<Self> {
        theme::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);

        let mut config = AppConfig::load();
        let crate::startup::Startup {
            vault,
            store,
            error: fatal_error,
        } = crate::startup::open(&mut config, default_vault_root())?;
        config.ui_scale = config.ui_scale.clamp(0.8, 2.0);
        let mut notice = None;
        if fatal_error.is_none() {
            if let Err(error) = config.save() {
                notice = Some(format!("Could not remember vault settings: {error}"));
            }
            let _ = lore_core::recover_interrupted_jobs_for_vault(&vault, &store);
        }

        let mut vault_config = if fatal_error.is_none() {
            VaultConfig::load(&vault.config_path())
        } else {
            VaultConfig::default()
        };
        let fresh_vault = !vault.config_path().exists();
        theme::apply_scale(&cc.egui_ctx, config.ui_scale);

        let machine = if fatal_error.is_none() {
            MachineProfile::load_or_create(&lore_core::machine_path(vault.root()))
        } else {
            MachineProfile::default()
        };
        let models_dir = lore_core::models::default_models_dir();

        // A new vault starts from the catalog's picks for the fixed machine
        // profile. An existing vault keeps its selection, but a model that was
        // deleted or renamed is replaced by the best one still on disk.
        let mut repaired = fresh_vault;
        if fresh_vault {
            models::apply_recommendations(&mut vault_config, machine.memory_mb());
        }
        for role in ModelRole::ALL {
            let selected = models::selected(&vault_config, role);
            let usable = models::by_id(selected)
                .map(|spec| spec.installed(&models_dir))
                .unwrap_or(false);
            if !usable {
                let pick = models::best_installed(role, machine.memory_mb(), &models_dir);
                if pick.id != selected {
                    models::select(&mut vault_config, role, &pick.id);
                    repaired = true;
                }
            }
        }
        if repaired && fatal_error.is_none() {
            let _ = vault_config.save(&vault.config_path());
        }

        let sidecar = Sidecar::discover();
        let sidecar_probe = None;
        let brand_icon = load_brand_texture(&cc.egui_ctx);
        let recent_vaults = config.recent_vaults.clone();

        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            vault,
            store,
            vault_config,
            machine,
            ui_scale: config.ui_scale,
            saved_ui_scale: config.ui_scale,
            ui_language: config.ui_language,
            fatal_error,
            sidecar,
            sidecar_probe,
            brand_icon,
            recent_vaults,
            books: Vec::new(),
            stats: lore_core::Stats::default(),
            search_embedding_count: 0,
            selected: None,
            detail: None,
            detail_pending: None,
            pending_detail_page: None,
            pending_detail_target: None,
            detail_error: None,
            inspection_worker: InspectionWorker::new(cc.egui_ctx.clone()),
            screen: Screen::Library,
            catalog: None,
            semantic_tag_draft: None,
            semantic_tag_jobs: HashMap::new(),
            catalog_work: CatalogState::default(),
            catalog_worker: CatalogWorker::new(cc.egui_ctx.clone()),
            vault_work: VaultState::default(),
            vault_worker: VaultWorker::new(cc.egui_ctx.clone()),
            review_items: None,
            review_mode: ReviewMode::Content,
            suggestion_items: None,
            review_pending: None,
            review_pending_since: None,
            review_errors: Vec::new(),
            incomplete_proposals: Vec::new(),
            review_confirmation: None,
            suggestion_all: false,
            suggestion_book: None,
            health_reports: None,
            health_pending: None,
            health_pending_since: None,
            health_error: None,
            review_editing: None,
            review_draft: String::new(),
            sort_by: SortBy::Recent,
            settings_section: SettingsSection::Vault,
            filter: String::new(),
            library_subject: None,
            library_grade: None,
            jobs: Vec::new(),
            next_run: 1,
            search: SearchState::default(),
            images: ImageCache::default(),
            models_dir,
            downloads: HashMap::new(),
            runtime_downloads: HashMap::new(),
            cancel_jobs: HashMap::new(),
            select_after_download: HashSet::new(),
            search_worker: SearchWorker::new(cc.egui_ctx.clone()),
            search_taxonomies: Vec::new(),
            deleting_models: HashSet::new(),
            confirm_delete: None,
            confirm_model_delete: None,
            confirm_runtime_delete: None,
            runtime_prompt: false,
            confirm_orphan_cleanup: false,
            show_optional_models: false,
            merge_topic: None,
            merge_target: String::new(),
            export_open: false,
            export_dir: None,
            export_name: String::new(),
            export_name_custom: false,
            last_export_dir: None,
            export_exclude_ai: false,
            export_images: true,
            export_embeddings: false,
            export_source: false,
            export_target: 0,
            export_book: None,
            export_subject: None,
            export_grade: None,
            import_confirm: None,
            upload_open: false,
            upload_subject: String::new(),
            upload_grade: String::new(),
            upload_type: String::new(),
            upload_language: String::new(),
            upload_title: String::new(),
            upload_pages: String::new(),
            upload_all_pages: true,
            upload_review_open: false,
            pending_uploads: Vec::new(),
            pending_titles: Vec::new(),
            focus_search: false,
            toast: None,
            tx,
            rx,
        };
        app.refresh_sidecar_probe(cc.egui_ctx.clone(), false);
        if app.fatal_error.is_none() {
            app.reload();
        }
        app.search.hybrid = app.search_embedding_count > 0;

        if let Some(message) = notice {
            app.set_toast(message, true);
        } else if repaired && !fresh_vault {
            app.set_toast(
                t(
                    app.ui_language,
                    "Fehlendes Modell wurde durch das beste installierte Modell ersetzt",
                    "Missing model replaced with the best one installed for this machine",
                ),
                false,
            );
        }

        #[cfg(debug_assertions)]
        {
            if let Ok(screen) = std::env::var("LORE_DEBUG_SCREEN") {
                app.screen = match screen.as_str() {
                    "jobs" => Screen::Jobs,
                    "settings" => Screen::Settings,
                    "search" => Screen::Search,
                    "catalog" => Screen::Catalog,
                    "review" => Screen::Review,
                    "health" => Screen::Health,
                    "models" => Screen::Models,
                    _ => Screen::Library,
                };
            }
            if std::env::var("LORE_DEBUG_SELECT_FIRST").is_ok()
                && let Some(book) = app.books.first().map(|book| book.id)
            {
                app.select(book);
            }
            if let Ok(kind) = std::env::var("LORE_DEBUG_TAB")
                && let Some(detail) = &mut app.detail
            {
                detail.tab = match kind.as_str() {
                    "figures" => DetailTab::Figures,
                    "summaries" => DetailTab::Summaries,
                    "structure" => DetailTab::Structure,
                    _ => DetailTab::Text,
                };
            }
            if let Ok(query) = std::env::var("LORE_DEBUG_QUERY")
                && !query.trim().is_empty()
            {
                app.screen = Screen::Search;
                app.search.query = query;
                app.run_search();
            }
            if let Ok(job) = std::env::var("LORE_DEBUG_JOB")
                && let Some(book) = app.books.first().cloned()
            {
                match job.as_str() {
                    "caption" => app.start_caption(book, false),
                    "caption-force" => app.start_caption(book, true),
                    "summaries" => app.start_summaries(book, false),
                    "summaries-force" => app.start_summaries(book, true),
                    "catalog" => app.start_catalog_synthesis(false),
                    "catalog-force" => app.start_catalog_synthesis(true),
                    _ => {}
                }
            }
            if std::env::var("LORE_DEBUG_FIGURE").is_ok()
                && let Some(detail) = &mut app.detail
                && let Some(figure) = detail.figures.first()
            {
                detail.open_figure = Some(figure.figure_id.clone());
            }
            if std::env::var("LORE_DEBUG_MERGE").is_ok() {
                app.catalog_work.open_merge_after_load = true;
                app.load_catalog();
            }
            if std::env::var("LORE_DEBUG_UPLOAD").is_ok() {
                app.upload_open = true;
            }
            if let Ok(path) = std::env::var("LORE_DEBUG_ADD") {
                app.queue_ingest(PathBuf::from(path));
            }
            if let Ok(section) = std::env::var("LORE_DEBUG_SETTINGS") {
                app.settings_section = match section.as_str() {
                    "extraction" => SettingsSection::Extraction,
                    "index" => SettingsSection::Index,
                    "mcp" => SettingsSection::Mcp,
                    "models" => SettingsSection::Models,
                    "interface" => SettingsSection::Interface,
                    "about" => SettingsSection::About,
                    _ => SettingsSection::Vault,
                };
            }
        }

        // Never run migration writes for a vault that failed to open: the
        // startup fallback uses an in-memory store with no books, and writing
        // the marker would recreate a missing remembered folder on disk.
        if app.fatal_error.is_none()
            && let Ok(Some(_guard)) = app.vault.try_lock_writer_exclusive()
        {
            if let Err(error) = lore_core::sync_book_tags_once(&app.vault, &app.store) {
                tracing::warn!(%error, "could not clean old chapter tags");
            }
            if let Err(error) = lore_core::sync_book_files_once(&app.vault, &app.store) {
                tracing::warn!(%error, "could not refresh book.json master files");
            }
        }

        Ok(app)
    }

    /// Probe the Python sidecar off the UI thread so the window paints
    /// immediately. The result only feeds the Settings diagnostics card.
    pub(crate) fn refresh_sidecar_probe(&mut self, ctx: egui::Context, rediscover: bool) {
        let current = self.sidecar.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.sidecar_probe = None;
        std::thread::spawn(move || {
            let sidecar = if rediscover {
                Sidecar::discover()
            } else {
                current
            };
            let summary = probe_summary(&sidecar);
            let _ = tx.send(UiEvent::SidecarProbe { sidecar, summary });
            ctx.request_repaint();
        });
    }

    pub(crate) fn reload(&mut self) {
        self.images.clear();
        self.inspection_worker.reset();
        let reload_detail = self.detail_pending.is_some();
        self.detail_pending = None;
        self.review_pending = None;
        self.review_pending_since = None;
        self.health_pending = None;
        self.health_pending_since = None;
        self.review_items = None;
        self.suggestion_items = None;
        self.health_reports = None;
        self.review_errors.clear();
        self.review_confirmation = None;
        self.health_error = None;
        // Metadata/rechunk/ingest changes invalidate citations already in flight.
        self.invalidate_search();
        match lore_core::taxonomy::load_taxonomies(&self.vault) {
            Ok(curricula) => self.search_taxonomies = curricula,
            Err(error) => {
                self.search_taxonomies.clear();
                let lang = self.ui_language;
                self.set_toast(
                    format!(
                        "{}: {error}",
                        t(
                            lang,
                            "Lehrplanfilter nicht verfügbar",
                            "Curriculum filters unavailable"
                        )
                    ),
                    true,
                );
            }
        }
        self.stats = self.store.stats().unwrap_or_default();
        self.search_embedding_count = self
            .store
            .model_embedding_count(&self.vault_config.embedding_model)
            .unwrap_or(0);
        match self.store.list_books() {
            Ok(books) => {
                self.books = books;
                if let Some(id) = self.selected
                    && !self.books.iter().any(|book| book.id == id)
                {
                    self.selected = None;
                    self.detail = None;
                }
            }
            Err(error) => self.set_toast(error.to_string(), true),
        }
        if (self.catalog_work.loaded || self.catalog_work.pending.is_some())
            && let Err(error) = self.build_catalog_from_vault()
        {
            self.set_toast(error, true);
        }
        if reload_detail && let Some(id) = self.selected {
            self.select(id);
        }
    }

    pub(crate) fn select(&mut self, id: i64) {
        self.open_detail_target(id, DetailTab::Text, None, false);
    }

    pub(crate) fn open_detail_target(
        &mut self,
        id: i64,
        tab: DetailTab,
        open_figure: Option<String>,
        keep_current_tab: bool,
    ) {
        if !self.books.iter().any(|book| book.id == id) {
            return;
        }
        let tab = if keep_current_tab {
            tab
        } else if tab == DetailTab::Text {
            self.detail
                .as_ref()
                .filter(|detail| detail.book_id == id)
                .map(|detail| detail.tab)
                .unwrap_or(DetailTab::Text)
        } else {
            tab
        };
        self.screen = Screen::Library;
        self.selected = Some(id);
        self.detail = None;
        self.detail_error = None;
        self.pending_detail_page = None;
        self.pending_detail_target = Some((id, tab, open_figure));
        match self
            .inspection_worker
            .submit(self.vault.clone(), InspectionTask::Detail(id, tab))
        {
            Ok(request) => self.detail_pending = Some(request),
            Err(error) => {
                self.detail_pending = None;
                self.pending_detail_target = None;
                self.detail_error = Some(error);
            }
        }
    }

    pub(crate) fn open_review_target(
        &mut self,
        book_id: i64,
        tab: DetailTab,
        open_figure: Option<String>,
    ) {
        if !self.books.iter().any(|book| book.id == book_id) {
            self.set_toast(
                t(
                    self.ui_language,
                    "Material existiert nicht mehr",
                    "Material no longer exists",
                ),
                true,
            );
            return;
        }
        self.open_detail_target(book_id, tab, open_figure, true);
    }

    pub(crate) fn open_book_at_page(&mut self, book_id: i64, page: Option<u32>) {
        if !self.books.iter().any(|book| book.id == book_id) {
            return;
        }
        self.screen = Screen::Library;
        self.pending_detail_page = page.map(|p| (book_id, p));
        if let Some(detail) = &mut self.detail
            && detail.book_id == book_id
        {
            self.selected = Some(book_id);
            detail.tab = DetailTab::Text;
            if let Some(page) = page
                && detail.pages.iter().any(|(position, _)| *position == page)
            {
                detail.page = page;
                self.pending_detail_page = None;
            }
            return;
        }
        self.select(book_id);
    }

    pub(crate) fn request_review(&mut self) {
        if self.review_pending.is_some() {
            return;
        }
        self.review_errors.clear();
        match self
            .inspection_worker
            .submit(self.vault.clone(), InspectionTask::Review)
        {
            Ok(id) => {
                self.review_pending = Some(id);
                self.review_pending_since = Some(std::time::Instant::now());
            }
            Err(error) => {
                self.review_items = Some(Vec::new());
                self.suggestion_items = Some(Vec::new());
                self.review_errors.push(error);
            }
        }
    }

    pub(crate) fn request_health(&mut self) {
        if self.health_pending.is_some() {
            return;
        }
        self.health_error = None;
        match self
            .inspection_worker
            .submit(self.vault.clone(), InspectionTask::Health)
        {
            Ok(id) => {
                self.health_pending = Some(id);
                self.health_pending_since = Some(std::time::Instant::now());
            }
            Err(error) => {
                self.health_reports = Some(Vec::new());
                self.health_error = Some(error);
            }
        }
    }

    /// Force a fresh quality check while keeping existing reports visible.
    pub(crate) fn recheck_health(&mut self) {
        self.health_pending = None;
        self.health_pending_since = None;
        self.health_error = None;
        self.request_health();
    }

    /// Apply a safe, user-approved structural repair from the Health view
    /// (rebuild chunks from the existing extraction blocks) and immediately
    /// re-run the quality check so the issue list reflects the result.
    pub(crate) fn apply_health_fix(&mut self, book_id: i64, code: &str) {
        let Some(book) = self.books.iter().find(|book| book.id == book_id).cloned() else {
            self.set_toast(
                t(
                    self.ui_language,
                    "Material existiert nicht mehr",
                    "Material no longer exists",
                ),
                true,
            );
            self.recheck_health();
            return;
        };
        match lore_extract::rechunk_with_report(&self.vault, &self.store, book.id) {
            Ok(outcome) => {
                let warning = i18n::correction_warning(self.ui_language, &outcome.report);
                // reload() clears cached health reports and resets the
                // inspection worker; request a new check right away.
                self.reload();
                self.recheck_health();
                self.set_toast(
                    format!(
                        "{} · {} {} · {}{warning}",
                        match self.ui_language {
                            lore_core::UiLanguage::De => "Einheiten neu aufgebaut",
                            lore_core::UiLanguage::En => "Units rebuilt",
                        },
                        outcome.chunks,
                        match self.ui_language {
                            lore_core::UiLanguage::De => "Einheiten",
                            lore_core::UiLanguage::En => "units",
                        },
                        match self.ui_language {
                            lore_core::UiLanguage::De => "Qualitätsprüfung läuft",
                            lore_core::UiLanguage::En => "rechecking health",
                        }
                    ),
                    !warning.is_empty(),
                );
            }
            Err(error) => {
                self.set_toast(format!("{code}: {error}"), true);
                self.recheck_health();
            }
        }
    }

    fn poll_inspection(&mut self) {
        while let Some(event) = self.inspection_worker.poll() {
            let (pending, pending_since) = match event.slot {
                0 => (&mut self.detail_pending, None),
                1 => (
                    &mut self.review_pending,
                    Some(&mut self.review_pending_since),
                ),
                _ => (
                    &mut self.health_pending,
                    Some(&mut self.health_pending_since),
                ),
            };
            if *pending != Some(event.id) {
                continue;
            }
            *pending = None;
            if let Some(since) = pending_since {
                *since = None;
            }
            match event.result {
                Ok(InspectionOutput::Detail(mut detail))
                    if self.selected == Some(detail.book_id) =>
                {
                    let explicit_page = if let Some((target_id, page)) = self.pending_detail_page
                        && target_id == detail.book_id
                    {
                        self.pending_detail_page = None;
                        detail.tab = DetailTab::Text;
                        if detail.pages.iter().any(|(position, _)| *position == page) {
                            detail.page = page;
                        }
                        true
                    } else {
                        false
                    };
                    let explicit_tab = if let Some((target_id, tab, open_figure)) =
                        self.pending_detail_target.take()
                        && target_id == detail.book_id
                    {
                        detail.tab = tab;
                        detail.open_figure = open_figure;
                        true
                    } else {
                        false
                    };
                    // Preserve active unsaved drafts when refreshing the same
                    // material in place after a background job or review write.
                    if let Some(prev) = self.detail.take()
                        && prev.book_id == detail.book_id
                    {
                        if !explicit_tab && !explicit_page {
                            detail.tab = prev.tab;
                        }
                        if !explicit_page
                            && detail
                                .pages
                                .iter()
                                .any(|(position, _)| *position == prev.page)
                        {
                            detail.page = prev.page;
                        }
                        if prev.figure_editing {
                            detail.figure_editing = true;
                            detail.figure_draft = prev.figure_draft;
                            detail.open_figure = prev.open_figure;
                        }
                        if prev.summary_editing.is_some() {
                            detail.summary_editing = prev.summary_editing;
                            detail.summary_draft = prev.summary_draft;
                        }
                        if prev.editing {
                            detail.editing = true;
                            detail.title = prev.title;
                            detail.subject = prev.subject;
                            detail.grade = prev.grade;
                            detail.language = prev.language;
                            detail.material_type = prev.material_type;
                            detail.tags = prev.tags;
                        }
                    }
                    self.detail = Some(*detail);
                    #[cfg(debug_assertions)]
                    {
                        if let Some(detail) = &mut self.detail {
                            if let Ok(tab) = std::env::var("LORE_DEBUG_TAB") {
                                detail.tab = match tab.as_str() {
                                    "figures" => DetailTab::Figures,
                                    "summaries" => DetailTab::Summaries,
                                    "structure" => DetailTab::Structure,
                                    _ => DetailTab::Text,
                                };
                            }
                            if std::env::var("LORE_DEBUG_FIGURE").is_ok() {
                                detail.open_figure = detail
                                    .figures
                                    .first()
                                    .map(|figure| figure.figure_id.clone());
                            }
                        }
                    }
                }
                Ok(InspectionOutput::Review(output)) => {
                    self.review_items = Some(output.items);
                    self.suggestion_items = Some(output.suggestions);
                    self.incomplete_proposals = output.incomplete;
                    self.review_errors = output.errors;
                }
                Ok(InspectionOutput::Health(reports)) => self.health_reports = Some(reports),
                Err(error) => match event.slot {
                    0 => self.detail_error = Some(error),
                    1 => {
                        self.review_items = Some(Vec::new());
                        self.suggestion_items = Some(Vec::new());
                        self.incomplete_proposals.clear();
                        self.review_errors = vec![error];
                    }
                    _ => {
                        self.health_reports = Some(Vec::new());
                        self.health_error = Some(error);
                    }
                },
                _ => {}
            }
        }
    }

    pub(crate) fn set_toast(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        if error {
            tracing::warn!(message = %text, "User-visible operation failed");
        }
        self.toast = Some(Toast {
            text,
            error,
            expires_at: f64::MAX,
        });
    }

    pub(crate) fn run_search(&mut self) {
        if self.search.query.trim().is_empty() && !self.search.has_filters() {
            self.invalidate_search();
            return;
        }
        self.search_worker.invalidate();
        let input = self.search.input();
        let request = SearchRequest {
            input: input.clone(),
            vault: self.vault.clone(),
            db: self.vault.db_path(),
            models_dir: self.models_dir.clone(),
            embedding_model: self.vault_config.embedding_model.clone(),
            reranker_model: self.vault_config.reranker_model.clone(),
            router_memory_budget_mb: lore_core::active_router_memory_budget_mb(
                &self.machine,
                self.vault_config.router_memory_budget_mb,
            ),
        };
        match self.search_worker.submit(request) {
            Ok(id) => {
                self.search.pending = Some(id);
                self.search.pending_since = Some(std::time::Instant::now());
                self.search.submitted = Some(input);
            }
            Err(error) => {
                self.search.pending = None;
                self.search.pending_since = None;
                self.set_toast(error, true);
            }
        }
    }

    pub(crate) fn invalidate_search(&mut self) {
        self.search_worker.invalidate();
        self.search.clear_results();
    }

    fn poll_search(&mut self) {
        while let Some(event) = self.search_worker.poll() {
            match event {
                SearchEvent::Finished { id, result } => {
                    if let Some(warnings) = self.search.accept(id, result)
                        && !warnings.is_empty()
                    {
                        self.set_toast(warnings.join(" · "), true);
                    }
                }
                SearchEvent::ModelDeleted { id, bytes, result } => {
                    self.deleting_models.remove(&id);
                    if let Some(spec) = models::by_id(&id) {
                        self.finish_model_delete(spec, bytes, result);
                    }
                }
                SearchEvent::RuntimeDeleted { id, result } => {
                    self.reset_model_servers();
                    let lang = self.ui_language;
                    match result {
                        Ok(()) => self.set_toast(
                            match lang {
                                i18n::UiLanguage::De => format!("{id} gelöscht"),
                                i18n::UiLanguage::En => format!("{id} deleted"),
                            },
                            false,
                        ),
                        Err(error) => self.set_toast(
                            match lang {
                                i18n::UiLanguage::De => {
                                    format!("{id} konnte nicht gelöscht werden: {error}")
                                }
                                i18n::UiLanguage::En => format!("Could not delete {id}: {error}"),
                            },
                            true,
                        ),
                    }
                }
            }
        }
    }

    fn queue_catalog(&mut self, operation: CatalogOperation) -> Result<String, String> {
        let lang = self.ui_language;
        if matches!(operation, CatalogOperation::Build) && self.catalog_work.defer_rebuild() {
            // Bulk review keeps one follow-up behind the active catalog writer.
            return Ok(t(
                lang,
                "Katalog-Neuaufbau eingereiht",
                "Catalog rebuild queued",
            )
            .into());
        }
        if self.catalog_work.pending.is_some() {
            return Err(t(
                lang,
                "Warte, bis die laufende Katalogaufgabe beendet ist",
                "Wait for current catalog work to finish",
            )
            .into());
        }
        let queued = operation.clone();
        let id = self.catalog_worker.submit(self.vault.clone(), operation)?;
        self.catalog_work.begin(id, &queued);
        Ok(match lang {
            i18n::UiLanguage::De => format!("{} (im Hintergrund)", queued.label()),
            i18n::UiLanguage::En => format!("{} in the background", queued.label()),
        })
    }

    pub(crate) fn load_catalog(&mut self) {
        if !self.catalog_work.loaded
            && self.catalog_work.pending.is_none()
            && let Err(error) = self.queue_catalog(CatalogOperation::Load)
        {
            self.catalog_work.loaded = true;
            self.set_toast(error, true);
        }
    }

    fn refresh_catalog(&mut self) {
        if self.catalog_work.pending.is_none() {
            self.catalog_work.loaded = false;
            self.load_catalog();
        }
    }

    pub(crate) fn build_catalog_from_vault(&mut self) -> Result<String, String> {
        self.queue_catalog(CatalogOperation::Build)
    }

    pub(crate) fn merge_catalog_topics(
        &mut self,
        keep: &str,
        other: &str,
    ) -> Result<String, String> {
        self.queue_catalog(CatalogOperation::Merge {
            keep: keep.into(),
            other: other.into(),
        })
    }

    pub(crate) fn unmerge_catalog_group(&mut self, keep: &str) -> Result<String, String> {
        self.queue_catalog(CatalogOperation::Undo { keep: keep.into() })
    }

    fn poll_catalog(&mut self) {
        while let Some(event) = self.catalog_worker.poll() {
            match event {
                CatalogEvent::Progress {
                    id,
                    run,
                    progress,
                    message,
                } => {
                    if self.catalog_work.progress(id, progress, message.clone())
                        && let Some(run) = run
                        && let Some(job) = self.jobs.iter_mut().find(|job| job.run == run)
                    {
                        job.progress = progress.clamp(0.0, 1.0);
                        job.message = widgets::truncate(&message, 160);
                    }
                }
                CatalogEvent::Finished { id, run, result } => {
                    if !self.catalog_work.finish(id) {
                        continue;
                    }
                    if let Some(run) = run
                        && let Some(job) = self.jobs.iter_mut().find(|job| job.run == run)
                    {
                        job.state = if result.is_ok() {
                            JobState::Done
                        } else {
                            JobState::Failed
                        };
                        job.progress = 1.0;
                        job.message = match &result {
                            Ok(output) => output.message.clone(),
                            Err(error) => widgets::truncate(error, 160),
                        };
                    }
                    match result {
                        Ok(output) => {
                            self.catalog = output.catalog;
                            self.catalog_work.overrides = output.overrides;
                            if !output.message.is_empty() {
                                self.set_toast(output.message, false);
                            }
                        }
                        Err(error) => self.set_toast(error, true),
                    }
                    let dirty = std::mem::take(&mut self.catalog_work.dirty);
                    if dirty {
                        if let Err(error) = self.build_catalog_from_vault() {
                            self.set_toast(error, true);
                        }
                    } else if std::mem::take(&mut self.catalog_work.open_merge_after_load)
                        && let Some(catalog) = &self.catalog
                    {
                        self.merge_topic = catalog.topics.first().map(|topic| topic.name.clone());
                        self.merge_target = catalog
                            .topics
                            .get(1)
                            .map(|topic| topic.name.clone())
                            .unwrap_or_default();
                    }
                }
            }
        }
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        let mut reload = false;
        let mut rebuild_catalog = false;
        let mut finished_ingest = false;

        let lang = self.ui_language;
        while let Ok(event) = self.rx.try_recv() {
            match event {
                UiEvent::StageStarted { run, stage } => {
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        let (base, message) = match stage {
                            lore_core::Stage::Extract => {
                                (0.0, t(lang, "extrahiere Text", "extracting"))
                            }
                            lore_core::Stage::Figures => {
                                (0.78, t(lang, "sammle Abbildungen", "collecting figures"))
                            }
                            lore_core::Stage::Chunk => {
                                (0.82, t(lang, "bilde Passagen", "chunking"))
                            }
                            lore_core::Stage::Embed => (0.85, t(lang, "indexiere", "indexing")),
                            lore_core::Stage::Caption => (
                                0.80,
                                t(lang, "beschreibe Abbildungen", "describing figures"),
                            ),
                            lore_core::Stage::Summarize => {
                                (0.85, t(lang, "fasse zusammen", "summarizing"))
                            }
                        };
                        job.progress = job.progress.max(base);
                        job.message = message.to_string();
                    }
                    ctx.request_repaint();
                }
                UiEvent::Extract { run, event } => {
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        match event {
                            ExtractEvent::Start { pages, .. } => job.total = pages,
                            ExtractEvent::Progress { page, total } => {
                                // Never move the bar backwards: a late or stale
                                // progress line must not snap the page counter
                                // back to 1.
                                job.page = job.page.max(page);
                                job.total = total;
                                let fraction = if total > 0 {
                                    page as f32 / total as f32
                                } else {
                                    0.0
                                };
                                job.progress = job.progress.max(fraction * 0.78);
                            }
                            ExtractEvent::Warn { page, message, .. } => {
                                job.message = match page {
                                    Some(page) => {
                                        format!("{} {page}: {message}", t(lang, "Seite", "page"))
                                    }
                                    None => message,
                                };
                            }
                            ExtractEvent::Heartbeat => {}
                            _ => {}
                        }
                    }
                    ctx.request_repaint();
                }
                UiEvent::StageFinished { run, message } => {
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        job.message = message;
                    }
                    ctx.request_repaint();
                }
                UiEvent::Finished {
                    run,
                    pages,
                    chunks,
                    figures,
                } => {
                    self.cancel_jobs.remove(&run);
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        job.state = JobState::Done;
                        job.progress = 1.0;
                        job.page = pages;
                        job.total = pages;
                        job.message = match lang {
                            i18n::UiLanguage::De => format!(
                                "{} · {} · {}",
                                i18n::count_noun(
                                    lang,
                                    pages as usize,
                                    "Seite",
                                    "Seiten",
                                    "page",
                                    "pages",
                                ),
                                i18n::count_passages(lang, chunks),
                                i18n::count_figures(lang, figures),
                            ),
                            i18n::UiLanguage::En => format!(
                                "{} · {} · {}",
                                plural(pages as usize, "page"),
                                plural(chunks, "passage"),
                                plural(figures, "figure")
                            ),
                        };
                    }
                    reload = true;
                    ctx.request_repaint();
                }
                UiEvent::Ingested { run, book_id } => {
                    self.cancel_jobs.remove(&run);
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        job.title = self
                            .books
                            .iter()
                            .find(|book| book.id == book_id)
                            .map(|book| book.title.clone())
                            .unwrap_or_else(|| job.title.clone());
                    }
                    reload = true;
                    self.selected = Some(book_id);
                    finished_ingest = true;
                    ctx.request_repaint();
                }
                UiEvent::AlreadyPresent { run, title } => {
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        job.message = widgets::truncate(
                            &match lang {
                                i18n::UiLanguage::De => format!("Bereits im Tresor · {title}"),
                                i18n::UiLanguage::En => format!("Already in vault · {title}"),
                            },
                            160,
                        );
                    }
                    self.set_toast(
                        match lang {
                            i18n::UiLanguage::De => {
                                format!("Bereits im Tresor als {title} — keine erneute Extraktion")
                            }
                            i18n::UiLanguage::En => {
                                format!("Already in vault as {title} — no re-extraction")
                            }
                        },
                        false,
                    );
                    ctx.request_repaint();
                }
                UiEvent::Failed { run, message } => {
                    self.cancel_jobs.remove(&run);
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        job.state = JobState::Failed;
                        job.message = widgets::truncate(&message, 160);
                    }
                    self.set_toast(message, true);
                    reload = true;
                }
                UiEvent::Canceled { run } => {
                    self.cancel_jobs.remove(&run);
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        job.state = JobState::Canceled;
                        job.message =
                            t(lang, "Vom Benutzer abgebrochen", "Canceled by user").to_string();
                    }
                    self.set_toast(t(lang, "Abgebrochen", "Canceled"), false);
                    reload = true;
                }
                UiEvent::ModelJobCanceled { run } => {
                    self.cancel_jobs.remove(&run);
                    self.semantic_tag_jobs.remove(&run);
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        job.state = JobState::Canceled;
                        job.message =
                            t(lang, "Vom Benutzer abgebrochen", "Canceled by user").to_string();
                    }
                    self.set_toast(t(lang, "Abgebrochen", "Canceled"), false);
                    reload = true;
                }
                UiEvent::ModelJob {
                    run,
                    progress,
                    message,
                } => {
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        // Ingest embedding runs after extraction. Scale it into
                        // the final slice so the bar does not jump back to zero.
                        // Standalone caption/summary/tag jobs have no extracted
                        // page total and keep their own 0..1 progress.
                        let progress = progress.clamp(0.0, 1.0);
                        job.progress = if job.total > 0 {
                            (0.85 + progress * 0.15).clamp(0.0, 1.0)
                        } else {
                            progress
                        };
                        job.message = widgets::truncate(&message, 160);
                    }
                    ctx.request_repaint();
                }
                UiEvent::ModelJobDone { run, message } => {
                    self.cancel_jobs.remove(&run);
                    if self.semantic_tag_jobs.remove(&run).is_some() {
                        self.suggestion_items = None;
                        self.suggestion_all = true;
                    }
                    let mut summaries = false;
                    let mut proposals = false;
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        job.state = JobState::Done;
                        job.progress = 1.0;
                        job.message = message.clone();
                        summaries = job.title.starts_with("Summaries");
                        proposals = job.title.starts_with("Metadata suggestion");
                    }
                    self.set_toast(message, false);
                    reload = true;
                    if summaries {
                        rebuild_catalog = true;
                    }
                    if proposals {
                        self.suggestion_items = None;
                    }
                    ctx.request_repaint();
                }
                UiEvent::ModelJobFailed { run, message } => {
                    self.cancel_jobs.remove(&run);
                    self.semantic_tag_jobs.remove(&run);
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.run == run) {
                        job.state = JobState::Failed;
                        job.message = widgets::truncate(&message, 160);
                    }
                    self.set_toast(message, true);
                    reload = true;
                }
                UiEvent::ExportDone { message, ok, dir } => {
                    if ok {
                        self.last_export_dir = dir;
                    }
                    self.set_toast(message, !ok);
                }
                UiEvent::SidecarProbe { sidecar, summary } => {
                    self.sidecar = sidecar;
                    self.sidecar_probe = summary;
                    ctx.request_repaint();
                }
            }
        }

        if reload {
            self.reload();
            if self.detail_pending.is_none()
                && let Some(id) = self.selected
            {
                self.select(id);
            }
        }
        if finished_ingest
            && self.screen == Screen::Jobs
            && !self
                .jobs
                .iter()
                .any(|job| matches!(job.state, JobState::Running | JobState::Failed))
        {
            // The result is ready: show the finished material instead of
            // leaving the user on a completed queue.
            self.screen = Screen::Library;
        }
        if rebuild_catalog
            && !self.catalog_work.loaded
            && self.catalog_work.pending.is_none()
            && let Err(error) = self.build_catalog_from_vault()
        {
            self.set_toast(error, true);
        }
    }

    pub(crate) fn switch_vault(&mut self, root: PathBuf) {
        let lang = self.ui_language;
        if !self.deleting_models.is_empty()
            || self.catalog_work.mutation
            || self.vault_work.pending.is_some()
            || self.jobs.iter().any(|job| job.state == JobState::Running)
        {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte auf laufende Aufträge, bevor du den Tresor wechselst",
                    "Wait for running jobs before switching vaults",
                ),
                true,
            );
            return;
        }

        match Vault::open(&root) {
            Ok(vault) => match Store::open(vault.db_path()) {
                Ok(store) => {
                    self.reset_model_servers();
                    self.search.book_id = None;
                    self.search.subject = None;
                    self.search.grade = None;
                    self.search.material_type = None;
                    self.search.curriculum = None;
                    self.library_subject = None;
                    self.library_grade = None;
                    self.catalog_worker.reset();
                    self.catalog_work = CatalogState::default();
                    self.vault_worker.reset();
                    self.vault_work = VaultState::default();
                    self.catalog = None;
                    self.merge_topic = None;
                    self.vault = vault;
                    self.store = store;
                    self.vault_config = VaultConfig::load(&self.vault.config_path());
                    self.fatal_error = None;
                    self.images = ImageCache::default();
                    self.selected = None;
                    self.detail = None;
                    self.reload();

                    let mut config = AppConfig::load();
                    config.remember_vault(self.vault.root());
                    self.recent_vaults = config.recent_vaults.clone();
                    let _ = config.save();
                }
                Err(error) => self.set_toast(error.to_string(), true),
            },
            Err(error) => self.set_toast(error.to_string(), true),
        }
    }

    pub(crate) fn delete_book(&mut self, id: i64) {
        let lang = self.ui_language;
        if self.semantic_tag_jobs.values().any(|book| *book == id)
            || self.vault_work.pending.is_some()
            || self.jobs.iter().any(|job| job.state == JobState::Running)
        {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte auf laufende Aufträge oder Tresor-Schreibvorgänge, bevor du dieses Material löschst",
                    "Wait for running jobs or vault writes before deleting this material",
                ),
                true,
            );
            return;
        }
        let Some(book) = self.books.iter().find(|book| book.id == id).cloned() else {
            return;
        };
        let folder = self.vault.book_dir(&book.slug);
        if folder.exists()
            && let Err(error) = std::fs::remove_dir_all(&folder)
        {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => {
                        format!("{} konnte nicht entfernt werden: {error}", folder.display())
                    }
                    i18n::UiLanguage::En => {
                        format!("Could not remove {}: {error}", folder.display())
                    }
                },
                true,
            );
            return;
        }
        if let Err(error) = self.store.delete_book(id) {
            self.set_toast(error.to_string(), true);
            self.reload();
            return;
        }

        self.selected = None;
        self.detail = None;
        self.pending_detail_target = None;
        self.images = ImageCache::default();
        self.reload();
        self.set_toast(
            match lang {
                i18n::UiLanguage::De => format!("„{}“ entfernt", book.title),
                i18n::UiLanguage::En => format!("Removed “{}”", book.title),
            },
            false,
        );
    }

    pub(crate) fn suggest_tags(&mut self, book: &Book) {
        let lang = self.ui_language;
        if self.semantic_tag_jobs.values().any(|id| *id == book.id) {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis die semantischen Tags fertig sind, bevor du neue Vorschläge erzeugst",
                    "Wait for semantic tags to finish before regenerating suggestions",
                ),
                true,
            );
            return;
        }
        let files = lore_core::list_curricula(&self.vault).unwrap_or_default();
        if files.is_empty() {
            self.set_toast(
                t(
                    lang,
                    "Kein Lehrplan gespeichert. Importiere einen unter Einstellungen → Suchindex → Lehrplan.",
                    "No curriculum stored. Import one in Settings → Index → Curriculum.",
                ),
                true,
            );
            return;
        }
        let curriculum = files
            .iter()
            .find_map(|path| {
                lore_core::load_curriculum(path).ok().filter(|curriculum| {
                    curriculum.subject.eq_ignore_ascii_case(&book.subject)
                        && (book.effective_grades().is_empty()
                            || book.matches_grade(curriculum.grade))
                })
            })
            .or_else(|| {
                files
                    .first()
                    .and_then(|path| lore_core::load_curriculum(path).ok())
            });
        let Some(curriculum) = curriculum else {
            self.set_toast(
                t(
                    lang,
                    "Der gespeicherte Lehrplan konnte nicht gelesen werden",
                    "Could not read the stored curriculum",
                ),
                true,
            );
            return;
        };
        match lore_core::suggest_for_book(&self.vault, &self.store, &curriculum, &book.slug) {
            Ok(file) => {
                self.review_mode = ReviewMode::Suggestions;
                self.suggestion_items = None;
                self.suggestion_book = Some(book.slug.clone());
                self.screen = Screen::Review;
                self.set_toast(
                    match lang {
                        i18n::UiLanguage::De => format!(
                            "{} Tag-Vorschläge aus {} — unter Vorschläge prüfen",
                            file.suggestions.len(),
                            curriculum.id
                        ),
                        i18n::UiLanguage::En => format!(
                            "{} tag suggestions from {} — review them in Suggestions",
                            file.suggestions.len(),
                            curriculum.id
                        ),
                    },
                    false,
                );
            }
            Err(error) => self.set_toast(error.to_string(), true),
        }
    }

    pub(crate) fn request_semantic_tags(&mut self, book: &Book) {
        let lang = self.ui_language;
        if self.semantic_tag_jobs.values().any(|id| *id == book.id) {
            self.set_toast(
                t(
                    lang,
                    "Semantische Tags werden für dieses Material bereits erstellt",
                    "Semantic tags are already being generated for this material",
                ),
                false,
            );
            return;
        }
        let result: Result<SemanticTagDraft, String> = (|| {
            let files = lore_core::list_curricula(&self.vault).map_err(|e| e.to_string())?;
            let mut choices = Vec::new();
            let mut matching = Vec::new();
            for path in files {
                let curriculum = lore_core::load_curriculum(&path).map_err(|e| e.to_string())?;
                if curriculum.subject.eq_ignore_ascii_case(&book.subject)
                    && (book.effective_grades().is_empty() || book.matches_grade(curriculum.grade))
                {
                    matching.push(choices.len());
                }
                choices.push((
                    path,
                    format!(
                        "{} · {} · Grade {} · {}",
                        curriculum.id, curriculum.subject, curriculum.grade, curriculum.version
                    ),
                ));
            }
            if choices.is_empty() {
                return Err(
                    "Import a curriculum in Settings before requesting semantic tags".into(),
                );
            }
            Ok(SemanticTagDraft {
                book_id: book.id,
                choices,
                selected: (matching.len() == 1).then(|| matching[0]),
                minimum_similarity: 0.0,
            })
        })();
        match result {
            Ok(draft) => self.semantic_tag_draft = Some(draft),
            Err(error) => self.set_toast(error, true),
        }
    }

    fn semantic_tags_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let Some(mut draft) = self.semantic_tag_draft.take() else {
            return;
        };
        let mut open = true;
        let mut start = false;
        let mut cancel = false;
        widgets::dialog(
            ctx,
            "semantic-tags-modal",
            t(
                lang,
                "Semantische Lehrplan-Tags finden",
                "Find semantic curriculum tags",
            ),
            theme::DIALOG_FORM,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Nutzt das gewählte Embedding-Modell für vorhandene Passagen und Lehrplanbegriffe. Läuft auf der konfigurierten GPU; Tags werden nie automatisch freigegeben.",
                        "Use the selected embedding model on current passages and curriculum concepts. Runs on your configured GPU; no tags are approved automatically.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(theme::SPACE_SM);
                widgets::suite_combo("semantic-tag-curriculum")
                    .selected_text(
                        draft
                            .selected
                            .map(|i| draft.choices[i].1.as_str())
                            .unwrap_or(t(lang, "Lehrplan wählen", "Choose a curriculum")),
                    )
                    .show_ui(ui, |ui| {
                        for (i, (_, label)) in draft.choices.iter().enumerate() {
                            if widgets::combo_option(ui, draft.selected == Some(i), label.clone())
                                .clicked()
                            {
                                draft.selected = Some(i);
                            }
                        }
                    });
                ui.add_space(theme::SPACE_SM);
                ui.label(
                    RichText::new(t(
                        lang,
                        "Vorschläge enthalten Modellherkunft, Ähnlichkeitswert und zitierte Textstellen. Prüfung unter Prüfung → Alle Treffer.",
                        "Suggestions include model provenance, similarity and cited evidence. Review them in Review → All matches. Existing decisions are preserved.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(theme::SPACE_SM);
                ui.add(
                    egui::Slider::new(&mut draft.minimum_similarity, 0.0..=1.0).text(t(
                        lang,
                        "Mindestähnlichkeit",
                        "Similarity floor",
                    )),
                );
                ui.add_space(theme::SPACE_XS);
                ui.label(
                    RichText::new(t(
                        lang,
                        "Standardwert 0,0 behält die bestplatzierten Kandidaten; den Schwellenwert erst nach Test an eigenem Material anheben.",
                        "Default: retain the best-ranked candidates. Raise the floor only after checking your material; cosine is not a probability.",
                    ))
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
                );
                widgets::modal_actions(ui, |ui| {
                    if ui
                        .add_enabled_ui(draft.selected.is_some(), |ui| {
                            widgets::primary_button(
                                ui,
                                t(lang, "Kandidaten suchen", "Generate candidates"),
                            )
                        })
                        .inner
                        .clicked()
                    {
                        start = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );
        if start {
            if let Some(index) = draft.selected {
                self.start_semantic_tags(
                    draft.book_id,
                    draft.choices[index].0.clone(),
                    draft.minimum_similarity,
                );
            }
        } else if open && !cancel {
            self.semantic_tag_draft = Some(draft);
        }
    }

    fn start_semantic_tags(&mut self, book_id: i64, path: PathBuf, minimum_similarity: f32) {
        let lang = self.ui_language;
        if self.jobs.iter().any(|job| job.state == JobState::Running)
            || !self.deleting_models.is_empty()
            || self.semantic_tag_jobs.values().any(|id| *id == book_id)
        {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis die laufende Modellaufgabe beendet ist",
                    "Wait for the current model operation to finish",
                ),
                true,
            );
            return;
        }
        let Some(spec) = models::by_id(&self.vault_config.embedding_model)
            .filter(|spec| spec.role == ModelRole::Embedding && spec.installed(&self.models_dir))
        else {
            self.set_toast(
                t(
                    lang,
                    "Installiere und wähle zuerst ein Embedding-Modell für semantische Tags",
                    "Install/select an embedding model before requesting semantic tags",
                ),
                true,
            );
            return;
        };
        let Some(binary) = self.require_llama_server() else {
            return;
        };
        let Some(book) = self.books.iter().find(|book| book.id == book_id).cloned() else {
            return;
        };
        let run = self.next_run;
        self.next_run += 1;
        self.semantic_tag_jobs.insert(run, book_id);
        self.jobs.push(JobView {
            run,
            title: format!("Semantic tags · {}", book.title),
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: t(lang, "starte Embedding-Modell", "starting embedding model").into(),
        });
        let vault = self.vault.clone();
        let models_dir = self.models_dir.clone();
        let tx = self.tx.clone();
        let router_budget = lore_core::active_router_memory_budget_mb(
            &self.machine,
            self.vault_config.router_memory_budget_mb,
        );
        std::thread::spawn(move || {
            let result: Result<String, String> = (|| {
                let store = Store::open_read_only(vault.db_path()).map_err(|e| e.to_string())?;
                let curriculum = lore_core::load_curriculum(&path).map_err(|e| e.to_string())?;
                let preset = models::write_presets(&models_dir).map_err(|e| e.to_string())?;
                let router =
                    lore_infer::Router::start(&binary, &models_dir, &preset, 2, router_budget)
                        .map_err(|e| e.to_string())?;
                let client = lore_extract::semantic_tags::RouterTagEmbedding {
                    router: &router,
                    spec,
                };
                let request = lore_extract::semantic_tags::SemanticTagRequest {
                    vault: &vault,
                    store: &store,
                    book: &book,
                    curriculum: &curriculum,
                    curriculum_path: &path,
                    model_id: &spec.id,
                    minimum_similarity,
                };
                let file = lore_extract::semantic_tags::suggest_semantic_tags(
                    &client,
                    &request,
                    &mut |progress, message| {
                        let _ = tx.send(UiEvent::ModelJob {
                            run,
                            progress,
                            message: message.into(),
                        });
                    },
                )
                .map_err(|e| e.to_string())?;
                let pending = file
                    .suggestions
                    .iter()
                    .filter(|s| s.status == "suggested")
                    .count();
                Ok(match lang {
                    i18n::UiLanguage::De => format!(
                        "{pending} offene Tag-Kandidaten · {} · Alle Treffer prüfen",
                        spec.label
                    ),
                    i18n::UiLanguage::En => format!(
                        "{pending} pending tag candidates · {} · review All matches",
                        spec.label
                    ),
                })
            })();
            let event = match result {
                Ok(message) => UiEvent::ModelJobDone { run, message },
                Err(message) => UiEvent::ModelJobFailed { run, message },
            };
            let _ = tx.send(event);
        });
        self.set_toast(
            t(
                lang,
                "Erzeuge semantische Kandidaten mit dem Embedding-Modell; Prüfung bleibt erforderlich",
                "Generating semantic candidates with the embedding model; review is still required",
            ),
            false,
        );
    }

    pub(crate) fn rebuild_index(&mut self) {
        let lang = self.ui_language;
        self.submit_vault(
            t(
                lang,
                "Stichwortindex wird neu aufgebaut…",
                "Rebuilding keyword index…",
            ),
            move |_vault, store, _ctx| {
                let count = store.rebuild_fts().map_err(|error| error.to_string())?;
                Ok(VaultOutcome {
                    changed: count,
                    failed: 0,
                    message: match lang {
                        i18n::UiLanguage::De => {
                            format!("Stichwortindex neu aufgebaut · {count} Passagen")
                        }
                        i18n::UiLanguage::En => {
                            format!("Keyword index rebuilt · {count} passages")
                        }
                    },
                    reload: true,
                    review_dirty: false,
                    catalog_dirty: false,
                    search_dirty: false,
                })
            },
        );
    }

    pub(crate) fn rescan_vault(&mut self) {
        let lang = self.ui_language;
        self.submit_vault(
            t(lang, "Tresor wird neu eingelesen…", "Rescanning vault…"),
            move |vault, store, ctx| {
                let control = ctx.control();
                let mut progress = |fraction: f32, message: &str| {
                    ctx.progress(Some(fraction), message);
                };
                let report = lore_core::rescan_with_control(
                    vault,
                    store,
                    &|| control.is_current(),
                    &mut progress,
                )
                .map_err(|error| error.to_string())?;
                let mut message = match (lang, report.canceled) {
                    (i18n::UiLanguage::De, true) => format!(
                        "Einlesen gestoppt nach {} Materialien, {} Passagen",
                        report.books, report.chunks
                    ),
                    (i18n::UiLanguage::De, false) => format!(
                        "{} Materialien, {} Passagen neu eingelesen",
                        report.books, report.chunks
                    ),
                    (i18n::UiLanguage::En, true) => format!(
                        "Rescan stopped after {} books, {} passages",
                        report.books, report.chunks
                    ),
                    (i18n::UiLanguage::En, false) => format!(
                        "Rescanned {} books, {} passages",
                        report.books, report.chunks
                    ),
                };
                message.push_str(&i18n::correction_warning(lang, &report.corrections));
                Ok(VaultOutcome {
                    changed: report.books,
                    failed: report.corrections.conflicts.len()
                        + report.corrections.unknown_blocks.len(),
                    message,
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: false,
                    search_dirty: true,
                })
            },
        );
    }

    /// Copy the human-owned vault files into a new timestamped folder next to
    /// the chosen parent. Refuses to run while any job or stage is active so the
    /// manifest describes one consistent snapshot.
    pub(crate) fn start_vault_backup(&mut self, parent: PathBuf) {
        let lang = self.ui_language;
        if self.vault_work.pending.is_some()
            || self.catalog_work.pending.is_some()
            || self.jobs.iter().any(|job| job.state == JobState::Running)
            || !self.deleting_models.is_empty()
            || !self.semantic_tag_jobs.is_empty()
        {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis laufende Aufgaben vor der Sicherung beendet sind",
                    "Wait for current work to finish before backing up",
                ),
                true,
            );
            return;
        }
        let destination = parent.join(lore_core::backup_folder_name());
        self.submit_vault(
            t(lang, "Tresor wird gesichert…", "Backing up vault…"),
            move |vault, store, ctx| {
                let _guard = vault
                    .lock_vault_operation()
                    .map_err(|error| error.to_string())?;
                if store
                    .has_running_work()
                    .map_err(|error| error.to_string())?
                {
                    return Err(t(
                        lang,
                        "Ein Auftrag oder Schritt läuft noch; bitte zuerst warten",
                        "a job or stage is still running; wait for it to finish",
                    )
                    .to_string());
                }
                ctx.progress(
                    None,
                    match lang {
                        i18n::UiLanguage::De => format!("kopiere nach {}", destination.display()),
                        i18n::UiLanguage::En => format!("copying to {}", destination.display()),
                    },
                );
                let report = lore_core::backup_vault(vault, &destination)
                    .map_err(|error| error.to_string())?;
                Ok(VaultOutcome {
                    changed: report.files,
                    failed: 0,
                    message: match lang {
                        i18n::UiLanguage::De => format!(
                            "Sicherung: {} · {} · {}",
                            i18n::count_files(lang, report.files),
                            lore_core::models::human_bytes(report.bytes),
                            report.out.display()
                        ),
                        i18n::UiLanguage::En => format!(
                            "Backup: {} file(s) · {} · {}",
                            report.files,
                            lore_core::models::human_bytes(report.bytes),
                            report.out.display()
                        ),
                    },
                    reload: false,
                    review_dirty: false,
                    catalog_dirty: false,
                    search_dirty: false,
                })
            },
        );
    }

    pub(crate) fn submit_vault<F>(&mut self, message: impl Into<String>, task: F) -> Option<u64>
    where
        F: FnOnce(&Vault, &Store, &mut TaskContext<'_>) -> Result<VaultOutcome, String>
            + Send
            + 'static,
    {
        if self.vault_work.pending.is_some() {
            self.set_toast(
                t(
                    self.ui_language,
                    "Bitte warte, bis die laufende Tresor-Aktion beendet ist",
                    "Wait for the current vault operation to finish",
                ),
                true,
            );
            return None;
        }
        match self.vault_worker.submit(
            self.vault.clone(),
            self.vault.db_path().to_path_buf(),
            Box::new(task),
        ) {
            Ok(id) => {
                self.vault_work.begin(id, message);
                Some(id)
            }
            Err(error) => {
                self.set_toast(error, true);
                None
            }
        }
    }

    fn model_job_running(&self) -> bool {
        self.jobs.iter().any(|job| {
            job.state == JobState::Running
                && (job.title == "Search index"
                    || job.title == "Catalog synthesis"
                    || job.title.starts_with("Captioning ·")
                    || job.title.starts_with("Metadata suggestion ·")
                    || job.title.starts_with("Summaries ·")
                    || job.title.starts_with("Repair page "))
        })
    }

    /// True while any model/ingest/vault job is active. Model-backed starts use
    /// one shared gate instead of only checking jobs with the same title.
    fn model_job_busy(&mut self) -> bool {
        if !self.deleting_models.is_empty()
            || !self.semantic_tag_jobs.is_empty()
            || self.vault_work.pending.is_some()
            || self.jobs.iter().any(|job| job.state == JobState::Running)
        {
            self.set_toast(
                t(
                    self.ui_language,
                    "Bitte warte, bis die laufende Modellaufgabe beendet ist",
                    "Wait for current model work to finish",
                ),
                true,
            );
            true
        } else {
            false
        }
    }

    pub(crate) fn vault_write_busy(&self) -> bool {
        self.vault_work.pending.is_some()
    }

    fn poll_vault(&mut self) {
        for event in self.vault_worker.poll() {
            match event {
                VaultEvent::Progress {
                    id,
                    progress,
                    message,
                } => {
                    if self.vault_work.update(id, progress, message) {
                        // Progress text is drawn in the status bar/review header.
                    }
                }
                VaultEvent::Finished { id, result } => {
                    if !self.vault_work.finish(id) {
                        continue;
                    }
                    match result {
                        Ok(outcome) => {
                            tracing::debug!(
                                changed = outcome.changed,
                                failed = outcome.failed,
                                "vault operation finished"
                            );
                            if outcome.reload {
                                self.reload();
                            }
                            if outcome.review_dirty {
                                // Refresh in place so the review screen never flashes blank.
                                self.review_pending = None;
                                self.review_pending_since = None;
                                self.request_review();
                                if let Some(id) = self.selected {
                                    self.select(id);
                                }
                            }
                            if outcome.catalog_dirty {
                                let _ = self.build_catalog_from_vault();
                            }
                            if outcome.search_dirty {
                                self.invalidate_search();
                            }
                            self.set_toast(outcome.message, outcome.failed > 0);
                        }
                        Err(error) => {
                            // A failed operation may still have changed files
                            // or cache rows incrementally; refresh everything.
                            self.reload();
                            self.set_toast(error, true);
                            self.review_pending = None;
                            self.review_pending_since = None;
                            self.request_review();
                        }
                    }
                }
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let (open, search, library, search_pillar, review_pillar, settings, jobs, escape) = ctx
            .input_mut(|input| {
                (
                    input.consume_key(Modifiers::COMMAND, Key::O),
                    input.consume_key(Modifiers::COMMAND, Key::K),
                    input.consume_key(Modifiers::COMMAND, Key::Num1),
                    input.consume_key(Modifiers::COMMAND, Key::Num2),
                    input.consume_key(Modifiers::COMMAND, Key::Num3),
                    input.consume_key(Modifiers::COMMAND, Key::Comma),
                    input.consume_key(Modifiers::COMMAND, Key::J),
                    input.key_pressed(Key::Escape),
                )
            });

        if open {
            if self.sidecar.available() {
                self.add_book_dialog();
            } else {
                self.set_toast(
                    t(
                        self.ui_language,
                        "Kein Python 3.11+ mit PyMuPDF gefunden. Führe unter macOS scripts/setup-macos.sh aus oder setze LORE_PYTHON / erstelle sidecar/.venv.",
                        "No Python 3.11+ with PyMuPDF found. On macOS run scripts/setup-macos.sh, or set LORE_PYTHON / create sidecar/.venv.",
                    ),
                    true,
                );
            }
        }
        if search || search_pillar {
            self.navigate(Screen::Search);
        }
        if library {
            self.navigate(Screen::Library);
        }
        if review_pillar {
            self.navigate(Screen::Review);
        }
        if settings {
            self.navigate(Screen::Settings);
        }
        if jobs {
            self.navigate(Screen::Jobs);
        }
        let popup_open = ctx.memory(|m| m.any_popup_open());
        if escape && !popup_open {
            let mut consumed = false;
            if let Some(detail) = &mut self.detail {
                if detail.open_figure.take().is_some() {
                    consumed = true;
                } else if detail.editing {
                    detail.editing = false;
                    consumed = true;
                }
            }
            if !consumed && self.review_confirmation.take().is_some() {
                consumed = true;
            }
            if !consumed && self.merge_topic.take().is_some() {
                consumed = true;
            }
            if !consumed && self.confirm_orphan_cleanup {
                self.confirm_orphan_cleanup = false;
                consumed = true;
            }
            if !consumed && self.confirm_model_delete.take().is_some() {
                consumed = true;
            }
            if !consumed && self.confirm_delete.take().is_some() {
                consumed = true;
            }
            if !consumed && self.import_confirm.take().is_some() {
                consumed = true;
            }
            if !consumed && self.semantic_tag_draft.take().is_some() {
                consumed = true;
            }
            if !consumed && self.export_open {
                self.export_open = false;
                consumed = true;
            }
            if !consumed && self.upload_review_open {
                self.upload_review_open = false;
                self.pending_uploads.clear();
                self.pending_titles.clear();
                consumed = true;
            }
            if !consumed && self.upload_open {
                self.upload_open = false;
                consumed = true;
            }
            if !consumed {
                self.selected = None;
                self.detail = None;
            }
        }

        let no_modal_open = self.confirm_delete.is_none()
            && self.confirm_model_delete.is_none()
            && !self.confirm_orphan_cleanup
            && self.merge_topic.is_none()
            && !self.export_open
            && self.import_confirm.is_none()
            && !self.upload_open
            && !self.upload_review_open
            && self.semantic_tag_draft.is_none()
            && self.review_editing.is_none()
            && self.review_confirmation.is_none()
            && self
                .detail
                .as_ref()
                .is_none_or(|d| !d.editing && d.open_figure.is_none());

        if self.screen == Screen::Library
            && !ctx.wants_keyboard_input()
            && no_modal_open
            && !popup_open
        {
            let (up, down, left, right) = ctx.input(|input| {
                (
                    input.key_pressed(Key::ArrowUp),
                    input.key_pressed(Key::ArrowDown),
                    input.key_pressed(Key::ArrowLeft),
                    input.key_pressed(Key::ArrowRight),
                )
            });
            if (left || right)
                && let Some(detail) = &mut self.detail
                && detail.tab == DetailTab::Text
                && !detail.pages.is_empty()
            {
                let index = detail
                    .pages
                    .iter()
                    .position(|(page, _)| *page == detail.page)
                    .unwrap_or(0);
                if left && index > 0 {
                    detail.page = detail.pages[index - 1].0;
                }
                if right && index + 1 < detail.pages.len() {
                    detail.page = detail.pages[index + 1].0;
                }
            }
            if down {
                self.cycle_selection(1);
            }
            if up {
                self.cycle_selection(-1);
            }
        }
    }

    fn cycle_selection(&mut self, delta: isize) {
        if self.books.is_empty() {
            return;
        }

        let current = self
            .selected
            .and_then(|id| self.books.iter().position(|book| book.id == id));

        let next = match current {
            Some(index) => {
                ((index as isize + delta).rem_euclid(self.books.len() as isize)) as usize
            }
            None => {
                if delta < 0 {
                    self.books.len() - 1
                } else {
                    0
                }
            }
        };

        let id = self.books[next].id;
        self.select(id);
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect()
        });

        let mut queued = 0usize;
        for path in dropped {
            if path.is_dir() {
                let files = collect_folder_sources(&path);
                if files.is_empty() {
                    self.set_toast(
                        t(
                            self.ui_language,
                            "Keine unterstützten Materialien in diesem Ordner gefunden",
                            "No supported materials found in that folder",
                        ),
                        true,
                    );
                    continue;
                }
                for file in files {
                    self.queue_ingest(file);
                    queued += 1;
                }
            } else if lore_core::SourceFormat::from_path(&path).is_ok() {
                self.queue_ingest(path);
                queued += 1;
            } else {
                self.set_toast(
                    t(
                        self.ui_language,
                        "Nicht unterstütztes Format: wähle PDF, DOCX, PPTX, PNG, JPEG, TIFF oder BMP",
                        "Unsupported material: choose PDF, DOCX, PPTX, PNG, JPEG, TIFF or BMP",
                    ),
                    true,
                );
            }
        }
        if queued > 0 {
            self.screen = Screen::Jobs;
        }
    }

    // -------------------------------------------------------------- chrome

    fn dispatch(&mut self, ctx: &egui::Context) {
        match self.screen {
            Screen::Library => self.library_view(ctx),
            Screen::Jobs => self.jobs_view(ctx),
            Screen::Search => self.search_view(ctx),
            Screen::Catalog => self.catalog_view(ctx),
            Screen::Review => self.review_view(ctx),
            Screen::Health => self.health_view(ctx),
            Screen::Models => self.models_view(ctx),
            Screen::Settings => self.settings_view(ctx),
        }
    }
}

impl eframe::App for LoreApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(message) = &self.fatal_error {
            let lang = self.ui_language;
            let message = message.clone();
            let root = self.vault.root().to_path_buf();
            let mut recover = None;
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(80.0);
                    ui.heading(t(
                        lang,
                        "Lore konnte seinen Zustand nicht öffnen",
                        "Lore could not open its state",
                    ));
                    ui.add_space(12.0);
                    ui.label(RichText::new(message).size(theme::FONT_BODY));
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(t(
                            lang,
                            "Deine Bücher und JSON-Dateien bleiben unberührt. Korrigiere den Ordner- oder Datenbankpfad und starte Lore erneut.",
                            "Your books and their JSON files are untouched. Fix the folder or database path, then restart Lore.",
                        ))
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(12.0);
                    if widgets::secondary_button(
                        ui,
                        t(lang, "Diesen Tresor erneut öffnen", "Retry this vault"),
                    )
                    .clicked()
                        && root.is_dir()
                    {
                        recover = Some(root.clone());
                    }
                    if widgets::primary_button(
                        ui,
                        t(lang, "Anderen Tresor wählen…", "Choose another vault…"),
                    )
                    .clicked()
                    {
                        recover = rfd::FileDialog::new()
                            .set_title(t(
                                lang,
                                "Vorhandenen Tresor-Ordner wählen",
                                "Choose an existing vault folder",
                            ))
                            .pick_folder();
                    }
                });
            });
            if let Some(root) = recover {
                self.switch_vault(root);
            }
            return;
        }

        ctx.data_mut(|d| d.insert_temp(egui::Id::new("lore-ui-lang"), self.ui_language));
        self.poll_search();
        self.poll_inspection();
        self.poll_vault();
        self.images.poll(ctx);
        self.poll_events(ctx);
        self.poll_catalog();
        self.reap_downloads();
        self.reap_runtime_downloads();
        self.handle_dropped_files(ctx);
        self.shortcuts(ctx);

        let route_before = (self.screen, self.selected);
        self.render_top_bar(ctx);
        self.status_bar(ctx);
        self.dispatch(ctx);
        // Never let a press/hover animation frozen during navigation replay
        // when the user quickly backs out of a book or switches tabs.
        if (self.screen, self.selected) != route_before {
            theme::clear_animations(ctx);
        }
        // Save scale once after pointer release (or a keyboard edit), not on
        // every drag frame. Other machine settings are left intact.
        if self.saved_ui_scale != self.ui_scale && !ctx.input(|input| input.pointer.any_down()) {
            let mut config = AppConfig::load();
            config.ui_scale = self.ui_scale;
            self.saved_ui_scale = self.ui_scale;
            if let Err(error) = config.save() {
                let lang = self.ui_language;
                self.set_toast(
                    match lang {
                        i18n::UiLanguage::De => {
                            format!("Darstellungsgröße konnte nicht gespeichert werden: {error}")
                        }
                        i18n::UiLanguage::En => {
                            format!("Could not save interface scale: {error}")
                        }
                    },
                    true,
                );
            }
        }
        self.upload_dialog(ctx);
        self.upload_review_dialog(ctx);
        self.export_dialog(ctx);
        self.import_confirm_dialog(ctx);
        self.confirm_dialog(ctx);
        self.confirm_model_delete_dialog(ctx);
        self.confirm_runtime_delete_dialog(ctx);
        self.runtime_prompt_dialog(ctx);
        self.confirm_orphan_cleanup_dialog(ctx);
        self.semantic_tags_dialog(ctx);
        self.draw_toast(ctx);

        if self.search.pending.is_some()
            || self.detail_pending.is_some()
            || self.review_pending.is_some()
            || self.health_pending.is_some()
            || self.catalog_work.pending.is_some()
            || self.vault_work.pending.is_some()
            || !self.deleting_models.is_empty()
            || self.jobs.iter().any(|job| job.state == JobState::Running)
            || !self.downloads.is_empty()
            || !self.runtime_downloads.is_empty()
        {
            ctx.request_repaint_after(Duration::from_millis(210));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0]
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    fn pending() -> SearchState {
        let mut state = SearchState {
            query: "Brüche".into(),
            pending: Some(7),
            ..Default::default()
        };
        state.submitted = Some(state.input());
        state
    }

    fn output() -> Result<SearchOutput, String> {
        Ok(SearchOutput {
            hits: Vec::new(),
            media_hits: Vec::new(),
            elapsed_ms: 123.0,
            warnings: vec!["test warning".into()],
        })
    }

    #[test]
    fn latest_response_is_applied_once() {
        let mut state = pending();
        assert_eq!(state.accept(7, output()).unwrap(), ["test warning"]);
        assert_eq!(state.pending, None);
        assert_eq!(state.elapsed_ms, 123.0);
        assert!(state.accept(7, output()).is_none());
    }

    #[test]
    fn old_request_cannot_clear_new_busy_state_or_show_an_error() {
        let mut state = pending();
        assert!(state.accept(6, Err("old model error".into())).is_none());
        assert_eq!(state.pending, Some(7));
        assert_eq!(state.elapsed_ms, 0.0);
    }

    #[test]
    fn folder_scan_finds_supported_materials_recursively() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("book.pdf"), b"x").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub").join("scan.png"), b"x").unwrap();
        std::fs::write(dir.path().join("sub").join("skip.docx.bak"), b"x").unwrap();

        let files = collect_folder_sources(dir.path());
        assert_eq!(files.len(), 2);
        assert!(files.iter().any(|path| path.ends_with("book.pdf")));
        assert!(files.iter().any(|path| path.ends_with("scan.png")));
    }

    #[test]
    fn page_range_accepts_all_aliases_and_dashes() {
        for value in [
            "",
            " all ",
            "All pages",
            "alle",
            "alle seiten",
            "*",
            "pages 1-24",
            "Seiten 3–5",
            "p. 7",
        ] {
            let result = parse_page_range(value).unwrap();
            match value.trim().to_lowercase().as_str() {
                "pages 1-24" => assert_eq!(result, Some((1, 24))),
                "seiten 3–5" => assert_eq!(result, Some((3, 5))),
                "p. 7" => assert_eq!(result, Some((7, 7))),
                _ => assert_eq!(result, None),
            }
        }
        assert!(parse_page_range("0-3").is_err());
        assert!(parse_page_range("9-4").is_err());
        assert!(parse_page_range("abc").is_err());
    }

    #[test]
    fn changed_query_filters_and_modes_reject_even_matching_request_id() {
        let changes: [fn(&mut SearchState); 9] = [
            |s| s.query.clear(),
            |s| s.book_id = Some(99),
            |s| s.subject = Some("English".into()),
            |s| s.grade = Some(7),
            |s| s.material_type = Some("worksheet".into()),
            |s| s.kind = Some("exercise".into()),
            |s| s.hybrid = true,
            |s| s.rerank = !s.rerank,
            |s| {
                s.curriculum = Some(lore_core::taxonomy::CurriculumSelection {
                    curriculum_id: "course".into(),
                    node_id: Some("node".into()),
                })
            },
        ];
        for change in changes {
            let mut state = pending();
            change(&mut state);
            assert!(state.accept(7, output()).is_none());
            assert_eq!(state.elapsed_ms, 0.0);
        }
    }

    #[test]
    fn vault_or_model_reset_clears_selection_and_rejects_old_response() {
        let mut state = pending();
        state.selected = Some(3);
        state.elapsed_ms = 42.0;
        state.clear_results();
        assert!(state.accept(7, output()).is_none());
        assert_eq!(state.selected, None);
        assert_eq!(state.elapsed_ms, 0.0);
        assert!(state.submitted.is_none());
    }

    #[test]
    fn suggested_bundle_naming_and_batch_titles_follow_scope() {
        assert_eq!(
            suggested_bundle_name(None, None, None, "2026-12-12"),
            "lore-bundle-vault-2026-12-12"
        );
        assert_eq!(
            suggested_bundle_name(None, Some("History"), Some(9), "2026-12-12"),
            "lore-bundle-history-grade-9-2026-12-12"
        );
        assert_eq!(
            suggested_bundle_name(Some("entdecken-9"), Some("History"), Some(9), "2026-12-12"),
            "lore-bundle-entdecken-9-2026-12-12"
        );
        assert_eq!(
            resolve_export_path(Path::new("C:\\Exports"), "my:bundle/v1 "),
            PathBuf::from("C:\\Exports").join("my-bundle-v1")
        );
        assert_eq!(
            resolve_export_path(Path::new("C:\\Exports"), "  "),
            PathBuf::from("C:\\Exports")
        );
        assert_eq!(
            numbered_batch_title(Some("Worksheet"), 0, 1).as_deref(),
            Some("Worksheet")
        );
        assert_eq!(
            numbered_batch_title(Some("Spread"), 1, 3).as_deref(),
            Some("Spread (2)")
        );
        assert_eq!(numbered_batch_title(None, 0, 3), None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_reveal_path_normalizes_forward_slashes() {
        let mixed = Path::new(r"C:\Users\teacher\Documents\Lore\vault\books\math")
            .join("figures/p0006-f01.png");
        assert_eq!(
            normalize_windows_path(&mixed),
            PathBuf::from(
                r"C:\Users\teacher\Documents\Lore\vault\books\math\figures\p0006-f01.png"
            )
        );
    }
}
