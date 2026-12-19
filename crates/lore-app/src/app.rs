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

pub(crate) struct SearchState {
    pub query: String,
    pub kind: Option<String>,
    pub book_id: Option<i64>,
    pub subject: Option<String>,
    pub grade: Option<u8>,
    pub material_type: Option<String>,
    pub curriculum: Option<lore_core::taxonomy::CurriculumSelection>,
    pub hits: Vec<SearchHit>,
    pub selected: Option<usize>,
    pub elapsed_ms: f32,
    pub hybrid: bool,
    pub rerank: bool,
    pub pending: Option<u64>,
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
            selected: None,
            elapsed_ms: 0.0,
            hybrid: false,
            // The installed 0.6B reranker did not beat hybrid order on the
            // full-book gold set (MRR 0.90 vs 0.94). Keep it opt-in until a
            // verified reranker is installed.
            rerank: false,
            pending: None,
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
        self.submitted = None;
        self.hits.clear();
        self.selected = None;
        self.elapsed_ms = 0.0;
        self.context_scrolled = None;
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
        match result {
            Ok(output) => {
                self.selected = if output.hits.is_empty() {
                    None
                } else {
                    Some(0)
                };
                self.hits = output.hits;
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
    pub(crate) review_errors: Vec<String>,
    pub(crate) incomplete_proposals: Vec<lore_core::Proposal>,
    pub(crate) review_confirmation: Option<ReviewConfirmation>,
    /// Suggestions default to heading matches; text-only matches are noisier.
    pub(crate) suggestion_all: bool,
    /// Optional book slug filter for the global suggestions queue.
    pub(crate) suggestion_book: Option<String>,
    pub(crate) health_reports: Option<Vec<lore_core::BookHealth>>,
    pub(crate) health_pending: Option<u64>,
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
            let _ = store.recover_interrupted_jobs();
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
        let sidecar_probe = probe_summary(&sidecar);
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
            review_errors: Vec::new(),
            incomplete_proposals: Vec::new(),
            review_confirmation: None,
            suggestion_all: false,
            suggestion_book: None,
            health_reports: None,
            health_pending: None,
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

        if let Err(error) = lore_core::sync_book_tags_once(&app.vault, &app.store) {
            tracing::warn!(%error, "could not clean old chapter tags");
        }
        if let Err(error) = lore_core::sync_book_files_once(&app.vault, &app.store) {
            tracing::warn!(%error, "could not refresh book.json master files");
        }

        Ok(app)
    }

    pub(crate) fn reload(&mut self) {
        self.images.clear();
        self.inspection_worker.reset();
        let reload_detail = self.detail_pending.is_some();
        self.detail_pending = None;
        self.review_pending = None;
        self.health_pending = None;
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
            Ok(id) => self.review_pending = Some(id),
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
            Ok(id) => self.health_pending = Some(id),
            Err(error) => {
                self.health_reports = Some(Vec::new());
                self.health_error = Some(error);
            }
        }
    }

    /// Force a fresh quality check, discarding any cached report.
    pub(crate) fn recheck_health(&mut self) {
        self.health_pending = None;
        self.health_reports = None;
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
        match lore_extract::rechunk(&self.vault, &self.store, book.id) {
            Ok(count) => {
                // reload() clears cached health reports and resets the
                // inspection worker; request a new check right away.
                self.reload();
                self.recheck_health();
                self.set_toast(
                    format!(
                        "{} · {} {} · {}",
                        match self.ui_language {
                            lore_core::UiLanguage::De => "Einheiten neu aufgebaut",
                            lore_core::UiLanguage::En => "Units rebuilt",
                        },
                        count,
                        match self.ui_language {
                            lore_core::UiLanguage::De => "Einheiten",
                            lore_core::UiLanguage::En => "units",
                        },
                        match self.ui_language {
                            lore_core::UiLanguage::De => "Qualitätsprüfung läuft",
                            lore_core::UiLanguage::En => "rechecking health",
                        }
                    ),
                    false,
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
            let pending = match event.slot {
                0 => &mut self.detail_pending,
                1 => &mut self.review_pending,
                _ => &mut self.health_pending,
            };
            if *pending != Some(event.id) {
                continue;
            }
            *pending = None;
            match event.result {
                Ok(InspectionOutput::Detail(mut detail))
                    if self.selected == Some(detail.book_id) =>
                {
                    if let Some((target_id, page)) = self.pending_detail_page
                        && target_id == detail.book_id
                    {
                        self.pending_detail_page = None;
                        detail.tab = DetailTab::Text;
                        if detail.pages.iter().any(|(position, _)| *position == page) {
                            detail.page = page;
                        }
                    }
                    if let Some((target_id, tab, open_figure)) = self.pending_detail_target.take()
                        && target_id == detail.book_id
                    {
                        detail.tab = tab;
                        detail.open_figure = open_figure;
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
        self.invalidate_search();
        if self.search.query.trim().is_empty() && !self.search.has_filters() {
            return;
        }
        let input = self.search.input();
        let request = SearchRequest {
            input: input.clone(),
            vault: self.vault.clone(),
            db: self.vault.db_path(),
            models_dir: self.models_dir.clone(),
            embedding_model: self.vault_config.embedding_model.clone(),
            reranker_model: self.vault_config.reranker_model.clone(),
        };
        match self.search_worker.submit(request) {
            Ok(id) => {
                self.search.pending = Some(id);
                self.search.submitted = Some(input);
            }
            Err(error) => self.set_toast(error, true),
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
            }
        }

        if reload {
            self.reload();
            if let Some(id) = self.selected {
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

    pub(crate) fn queue_ingest(&mut self, path: PathBuf) {
        let parent_name = path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str());
        let stem = path.file_stem().and_then(|stem| stem.to_str());
        let subject = parent_name
            .and_then(lore_core::infer_subject)
            .or_else(|| stem.and_then(lore_core::infer_subject))
            .unwrap_or_default();
        let grades = parent_name
            .map(lore_core::infer_grades_from_category)
            .unwrap_or_default();
        self.queue_ingest_with(
            path,
            subject,
            grades,
            String::new(),
            String::new(),
            None,
            None,
            false,
        );
    }

    /// Re-run extraction for a book from its vault copy. The source hash makes
    /// this idempotent, and `force` bypasses the "already ready" shortcut.
    pub(crate) fn reingest_book(&mut self, book: &Book) {
        let lang = self.ui_language;
        if self.jobs.iter().any(|job| job.state == JobState::Running) {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis der laufende Auftrag beendet ist",
                    "Wait for the running job to finish first",
                ),
                true,
            );
            return;
        }
        let book_dir = self.vault.book_dir(&book.slug);
        let source = match self.vault.book_source(&book.slug) {
            Ok(path) => path,
            Err(error) => {
                self.set_toast(error.to_string(), true);
                return;
            }
        };
        if !source.is_file() {
            self.set_toast(
                t(
                    lang,
                    "Die Tresor-Kopie dieses Materials fehlt",
                    "The vault copy of this material is missing",
                ),
                true,
            );
            return;
        }
        // Preserve a partial ingest range recorded by the original extraction.
        let pages = if lore_core::SourceFormat::from_path(&source).ok()
            == Some(lore_core::SourceFormat::Docx)
        {
            None
        } else {
            std::fs::read_to_string(book_dir.join("meta.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .and_then(|meta| {
                    let first = meta.get("first_page")?.as_u64()? as u32;
                    let last = meta.get("last_page")?.as_u64()? as u32;
                    Some((first, last))
                })
        };
        self.queue_ingest_with(
            source,
            book.subject.clone(),
            book.effective_grades(),
            book.material_type.clone(),
            book.language.clone(),
            Some(book.title.clone()),
            pages,
            true,
        );
        self.screen = Screen::Jobs;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn queue_ingest_with(
        &mut self,
        path: PathBuf,
        subject: String,
        grades: Vec<u8>,
        material_type: String,
        language: String,
        title: Option<String>,
        pages: Option<(u32, u32)>,
        force: bool,
    ) {
        let lang = self.ui_language;
        if !self.deleting_models.is_empty()
            || !self.semantic_tag_jobs.is_empty()
            || self.model_job_running()
        {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis die laufende Modellaufgabe beendet ist",
                    "Wait for current model work to finish",
                ),
                true,
            );
            return;
        }
        if !self.sidecar.available() {
            self.set_toast(
                t(
                    lang,
                    "Kein Python 3.11+ mit PyMuPDF gefunden. Führe unter macOS scripts/setup-macos.sh aus oder setze LORE_PYTHON / erstelle sidecar/.venv.",
                    "No Python 3.11+ with PyMuPDF found. On macOS run scripts/setup-macos.sh, or set LORE_PYTHON / create sidecar/.venv.",
                ),
                true,
            );
            return;
        }

        self.invalidate_search();
        let run = self.next_run;
        self.next_run += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_jobs.insert(run, cancel.clone());

        let job_title = title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("Untitled")
                    .replace(['_', '-'], " ")
            });

        self.jobs.insert(
            0,
            JobView {
                run,
                title: job_title,
                progress: 0.0,
                page: 0,
                total: 0,
                state: JobState::Running,
                message: "queued".to_string(),
            },
        );

        let mut request = IngestRequest::new(&path);
        request.title = title;
        request.subject = subject;
        request.grade = grades.first().copied();
        request.grades = grades;
        request.material_type = material_type;
        request.language = language;
        request.dpi = self.vault_config.dpi;
        request.ocr_dpi = self.vault_config.ocr_dpi;
        request.page_images = self.vault_config.page_images;
        request.figures = self.vault_config.figures;
        // The pipeline resolves the saved book override before the vault default.
        request.docling_device = self.vault_config.docling_device.clone();
        request.docling_ocr = self.vault_config.docling_ocr.clone();
        request.ocr_language = self.vault_config.resolved_ocr_language();
        request.first_page = pages.map(|(first, _)| first);
        request.last_page = pages.map(|(_, last)| last);
        request.force = force;
        request.cancel = Some(cancel.clone());

        let vault = self.vault.clone();
        let sidecar = self.sidecar.clone();
        let tx = self.tx.clone();
        let embedding_model = self.vault_config.embedding_model.clone();
        let models_dir = self.models_dir.clone();
        let cancel_for_thread = cancel.clone();

        std::thread::spawn(move || {
            let _serial = INGEST_SERIAL
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let store = match Store::open(vault.db_path()) {
                Ok(store) => store,
                Err(error) => {
                    let _ = tx.send(UiEvent::Failed {
                        run,
                        message: error.to_string(),
                    });
                    return;
                }
            };

            let result = {
                let mut emit = |event: PipelineEvent| {
                    let mapped = match event {
                        PipelineEvent::StageStarted { stage, .. } => {
                            UiEvent::StageStarted { run, stage }
                        }
                        PipelineEvent::StageFinished { message, .. } => {
                            UiEvent::StageFinished { run, message }
                        }
                        PipelineEvent::Extract { event, .. } => UiEvent::Extract { run, event },
                        PipelineEvent::AlreadyPresent { title, .. } => {
                            UiEvent::AlreadyPresent { run, title }
                        }
                        PipelineEvent::Finished { .. } => UiEvent::StageFinished {
                            run,
                            message: "indexed".to_string(),
                        },
                        PipelineEvent::Failed { message, .. } => UiEvent::Failed { run, message },
                    };
                    let _ = tx.send(mapped);
                };

                ingest(&vault, &store, &sidecar, &request, &mut emit)
            };

            match result {
                Ok(book_id) => {
                    if cancel_for_thread.load(Ordering::Relaxed) {
                        let _ = tx.send(UiEvent::Canceled { run });
                        return;
                    }
                    let mut note = if lore_infer::default_llama_server().is_none() {
                        "keyword index only · no llama.cpp runtime".to_string()
                    } else if models::by_id(&embedding_model)
                        .is_none_or(|spec| !spec.installed(&models_dir))
                    {
                        "keyword index only · embedding model not installed".to_string()
                    } else {
                        "keyword index only".to_string()
                    };

                    // Embed straight after ingest when the selected model is
                    // installed. Embedding is still a cache: a failure leaves
                    // the keyword index usable.
                    if let Some(book) = store.get_book(book_id).ok().flatten() {
                        let spec = models::by_id(&embedding_model);
                        if let Some(spec) = spec.filter(|spec| spec.installed(&models_dir))
                            && let Some(binary) = lore_infer::default_llama_server()
                        {
                            let _ = store.begin_stage(book_id, lore_core::Stage::Embed);
                            let _ = tx.send(UiEvent::ModelJob {
                                run,
                                progress: 0.0,
                                message: format!("loading {}", spec.label),
                            });
                            let options =
                                server_options(spec, lore_infer::Mode::Embedding, &models_dir);
                            match lore_infer::LlamaServer::start_with_options(
                                &binary,
                                &spec.path(&models_dir),
                                &options,
                            ) {
                                Ok(server) => {
                                    if cancel_for_thread.load(Ordering::Relaxed) {
                                        let _ = store.finish_stage(
                                            book_id,
                                            lore_core::Stage::Embed,
                                            lore_core::StageStatus::Failed,
                                            Some("Canceled by user"),
                                            None,
                                        );
                                        let _ = tx.send(UiEvent::Canceled { run });
                                        return;
                                    }
                                    match lore_extract::embed_book_with_cancel(
                                        &server,
                                        &store,
                                        &vault,
                                        &book,
                                        &spec.id,
                                        Some(&cancel_for_thread),
                                        &mut |progress, message| {
                                            let _ = tx.send(UiEvent::ModelJob {
                                                run,
                                                progress,
                                                message: message.to_string(),
                                            });
                                        },
                                    ) {
                                        Ok(outcome) => {
                                            note = format!("{} passages indexed", outcome.chunks);
                                        }
                                        Err(error) => {
                                            let canceled =
                                                cancel_for_thread.load(Ordering::Relaxed);
                                            let message = if canceled {
                                                "Canceled by user"
                                            } else {
                                                "embedding failed"
                                            };
                                            let _ = store.finish_stage(
                                                book_id,
                                                lore_core::Stage::Embed,
                                                lore_core::StageStatus::Failed,
                                                Some(message),
                                                None,
                                            );
                                            if canceled {
                                                let _ = tx.send(UiEvent::Canceled { run });
                                                return;
                                            }
                                            note = format!("embedding skipped: {error}");
                                        }
                                    }
                                }
                                Err(error) => {
                                    let _ = store.finish_stage(
                                        book_id,
                                        lore_core::Stage::Embed,
                                        lore_core::StageStatus::Failed,
                                        Some(&error.to_string()),
                                        None,
                                    );
                                    note = format!("embedding skipped: {error}");
                                }
                            }
                        }
                    }

                    if let Some(book) = store.get_book(book_id).ok().flatten() {
                        let _ = tx.send(UiEvent::Finished {
                            run,
                            pages: book.page_count,
                            chunks: book.chunk_count,
                            figures: book.figure_count,
                        });
                        let _ = tx.send(UiEvent::StageFinished {
                            run,
                            message: format!(
                                "{} pages · {} passages · {} figures · {note}",
                                book.page_count, book.chunk_count, book.figure_count
                            ),
                        });
                    }
                    let _ = tx.send(UiEvent::Ingested { run, book_id });
                }
                Err(error) => {
                    if cancel_for_thread.load(Ordering::Relaxed) {
                        let _ = tx.send(UiEvent::Canceled { run });
                    } else {
                        let _ = tx.send(UiEvent::Failed {
                            run,
                            message: error.to_string(),
                        });
                    }
                }
            }
        });

        self.screen = Screen::Jobs;
    }

    pub(crate) fn add_book_dialog(&mut self) {
        self.upload_open = true;
        self.upload_title.clear();
        self.upload_subject.clear();
        self.upload_grade.clear();
        self.upload_type.clear();
        self.upload_language.clear();
        self.upload_pages.clear();
        self.upload_all_pages = true;
        self.upload_review_open = false;
        self.pending_uploads.clear();
        self.pending_titles.clear();
    }

    /// One-step picker: choose files or a folder first, then optionally override
    /// inferred metadata. The default path needs no form filling.
    /// First step: choose the files or folder. Nothing is processed yet.
    pub(crate) fn upload_dialog(&mut self, ctx: &egui::Context) {
        if !self.upload_open {
            return;
        }

        let mut open = true;
        let mut cancel = false;
        let mut choose_files = false;
        let mut choose_folder = false;

        let lang = self.ui_language;
        widgets::dialog(
            ctx,
            "add-material-modal",
            t(lang, "Material hinzufügen", "Add material"),
            theme::DIALOG_FORM,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Wähle Dateien oder einen Ordner. Im nächsten Schritt kannst du Fach, Klasse und Titel vorab anpassen.",
                        "Choose files or a folder. On the next screen you can set subject, grade and each title before anything is processed.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(theme::SPACE_MD);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, t(lang, "Dateien wählen…", "Add files…"))
                        .clicked()
                    {
                        choose_files = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Ordner wählen…", "Add folder…"))
                        .clicked()
                    {
                        choose_folder = true;
                    }
                    ui.label(
                        RichText::new(t(
                            lang,
                            "PDF · DOCX · PPTX · Bilder",
                            "PDF · DOCX · PPTX · images",
                        ))
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                    );
                });
                ui.add_space(theme::SPACE_SM);
                ui.label(
                    RichText::new(t(
                        lang,
                        "Es wird noch nichts verarbeitet, bevor du im nächsten Schritt auf Verarbeiten klickst.",
                        "Nothing is processed until you press Process on the next screen.",
                    ))
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
                );
                widgets::modal_actions(ui, |ui| {
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if cancel || !open {
            self.upload_open = false;
            return;
        }
        if !choose_files && !choose_folder {
            return;
        }

        let paths = if choose_folder {
            let Some(folder) = rfd::FileDialog::new()
                .set_title(t(
                    lang,
                    "Ordner mit Materialien wählen",
                    "Add a folder of materials",
                ))
                .pick_folder()
            else {
                return;
            };
            let mut paths = collect_folder_sources(&folder);
            paths.sort();
            if paths.is_empty() {
                self.set_toast(
                    t(
                        lang,
                        "Keine unterstützten Materialien in diesem Ordner gefunden",
                        "No supported materials found in that folder",
                    ),
                    true,
                );
                return;
            }
            paths
        } else {
            let Some(paths) = rfd::FileDialog::new()
                .set_title(t(lang, "Material(ien) hinzufügen", "Add material(s)"))
                .add_filter(
                    t(lang, "Lehrmaterialien", "Teaching materials"),
                    lore_core::SOURCE_EXTENSIONS,
                )
                .pick_files()
            else {
                return;
            };
            paths
        };
        if paths.is_empty() {
            return;
        }

        self.upload_open = false;
        self.pending_titles = paths
            .iter()
            .map(|path| default_upload_title(path))
            .collect();
        self.pending_uploads = paths;
        self.upload_review_open = true;
    }

    /// Second step: review metadata and per-file titles, then start processing.
    pub(crate) fn upload_review_dialog(&mut self, ctx: &egui::Context) {
        if !self.upload_review_open {
            return;
        }
        if self.pending_uploads.is_empty() {
            self.upload_review_open = false;
            return;
        }

        let mut open = true;
        let mut cancel = false;
        let mut process = false;

        let areas: Vec<(String, Vec<u8>)> = {
            let mut areas: Vec<(String, Vec<u8>)> = Vec::new();
            for book in &self.books {
                let area = (book.subject.clone(), book.effective_grades());
                if !areas.contains(&area) {
                    areas.push(area);
                }
            }
            areas.truncate(6);
            areas
        };

        let lang = self.ui_language;
        widgets::dialog(
            ctx,
            "review-process-modal",
            t(lang, "Prüfen und verarbeiten", "Review and process"),
            theme::DIALOG_WIDE,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Lege Fach, Klassenstufe und Titel fest. Leere Felder werden automatisch aus dem Datei- oder Ordnernamen erkannt.",
                        "Set the subject, grade and titles you want. Leave any field blank to infer it from the file or folder name.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(theme::SPACE_SM);

                if !areas.is_empty() {
                    ui.label(
                        RichText::new(t(lang, "Vorhandene Bereiche", "Existing areas"))
                            .size(theme::FONT_MICRO)
                            .color(theme::TEXT_SOFT),
                    );
                    ui.add_space(theme::SPACE_XS);
                    ui.horizontal_wrapped(|ui| {
                        for (subject, grades) in &areas {
                            let label = if grades.is_empty() {
                                subject.clone()
                            } else {
                                format!("{subject} · {}", i18n::grades_display(lang, grades))
                            };
                            let grade_text = lore_core::format_grades(grades);
                            if widgets::chip(
                                ui,
                                self.upload_subject == *subject && self.upload_grade == grade_text,
                                label,
                            )
                            .clicked()
                            {
                                self.upload_subject = subject.clone();
                                self.upload_grade = grade_text;
                            }
                        }
                    });
                    ui.add_space(theme::SPACE_SM);
                }

                egui::Grid::new("upload-review-grid")
                    .num_columns(2)
                    .spacing([theme::SPACE_MD, 9.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(t(lang, "Fach", "Subject"))
                                .size(theme::FONT_CAPTION)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.upload_subject)
                                .hint_text(t(
                                    lang,
                                    "wird aus Datei-/Ordnernamen erkannt",
                                    "inferred from the file or folder name",
                                ))
                                .desired_width(f32::INFINITY),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(t(lang, "Klassenstufe", "Grade"))
                                .size(theme::FONT_CAPTION)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.upload_grade)
                                .hint_text(t(lang, "9, 9/10 oder 5-7", "9, 9/10 or 5-7"))
                                .desired_width(180.0),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(t(lang, "Art", "Type"))
                                .size(theme::FONT_CAPTION)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.upload_type)
                                .hint_text(t(
                                    lang,
                                    "automatisch oder leer für Buch",
                                    "inferred, or leave blank for book",
                                ))
                                .desired_width(f32::INFINITY),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(t(lang, "Sprache", "Language"))
                                .size(theme::FONT_CAPTION)
                                .color(theme::TEXT_MUTED),
                        );
                        widgets::language_input_localized(ui, &mut self.upload_language, lang);
                        ui.end_row();

                        ui.label(
                            RichText::new(t(lang, "Seiten", "Pages"))
                                .size(theme::FONT_CAPTION)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.horizontal(|ui| {
                            if widgets::chip(
                                ui,
                                self.upload_all_pages,
                                t(lang, "Alle Seiten", "All pages"),
                            )
                            .clicked()
                            {
                                self.upload_all_pages = true;
                            }
                            if widgets::chip(
                                ui,
                                !self.upload_all_pages,
                                t(lang, "Seitenbereich", "Page range"),
                            )
                            .clicked()
                            {
                                self.upload_all_pages = false;
                            }
                        });
                        ui.end_row();

                        if !self.upload_all_pages {
                            ui.label(
                                RichText::new(t(lang, "Bereich", "Range"))
                                    .size(theme::FONT_CAPTION)
                                    .color(theme::TEXT_MUTED),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut self.upload_pages)
                                    .hint_text("1-24")
                                    .desired_width(180.0),
                            );
                            ui.end_row();
                        }
                    });

                ui.add_space(theme::SPACE_MD);
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        i18n::count_files(lang, self.pending_uploads.len()),
                        t(
                            lang,
                            "Titel bearbeiten oder Dateinamen übernehmen",
                            "edit a title or leave it as the file name",
                        )
                    ))
                    .size(theme::FONT_MICRO)
                    .color(theme::TEXT_SOFT),
                );
                ui.add_space(theme::SPACE_XS);
                egui::ScrollArea::vertical()
                    .id_salt("upload-review-files")
                    .max_height(180.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Grid::new("upload-review-files-grid")
                            .num_columns(2)
                            .spacing([theme::SPACE_SM, 6.0])
                            .show(ui, |ui| {
                                for (index, path) in self.pending_uploads.iter().enumerate() {
                                    let name = path
                                        .file_name()
                                        .and_then(|name| name.to_str())
                                        .unwrap_or("file");
                                    ui.label(
                                        RichText::new(widgets::truncate(name, 30))
                                            .size(theme::FONT_MICRO)
                                            .color(theme::TEXT_MUTED),
                                    )
                                    .on_hover_text(name);
                                    if let Some(title) = self.pending_titles.get_mut(index) {
                                        ui.add(
                                            egui::TextEdit::singleline(title)
                                                .hint_text(t(lang, "Titel", "title"))
                                                .desired_width(f32::INFINITY),
                                        );
                                    }
                                    ui.end_row();
                                }
                            });
                    });

                widgets::modal_actions(ui, |ui| {
                    if widgets::primary_button(ui, t(lang, "Verarbeiten", "Process")).clicked() {
                        process = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if cancel || !open {
            self.upload_review_open = false;
            self.pending_uploads.clear();
            self.pending_titles.clear();
            return;
        }
        if !process {
            return;
        }

        let grades = match lore_core::parse_grades(&self.upload_grade) {
            Ok(grades) => grades,
            Err(error) => {
                self.set_toast(error, true);
                return;
            }
        };
        let subject = self.upload_subject.trim().to_string();
        let material_type = if self.upload_type.trim().is_empty() {
            String::new()
        } else {
            self.upload_type.trim().to_lowercase()
        };
        let language = lore_core::normalize_language(&self.upload_language);
        let pages = if self.upload_all_pages {
            None
        } else {
            match parse_page_range(&self.upload_pages) {
                Ok(pages) => pages,
                Err(message) => {
                    self.set_toast(message, true);
                    return;
                }
            }
        };

        let paths = std::mem::take(&mut self.pending_uploads);
        let titles = std::mem::take(&mut self.pending_titles);
        self.upload_review_open = false;
        for (index, path) in paths.into_iter().enumerate() {
            let title = titles
                .get(index)
                .map(|title| title.trim().to_string())
                .filter(|title| !title.is_empty());
            self.queue_ingest_with(
                path,
                subject.clone(),
                grades.clone(),
                material_type.clone(),
                language.clone(),
                title,
                pages,
                false,
            );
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
                egui::ComboBox::from_id_salt("semantic-tag-curriculum")
                    .selected_text(
                        draft
                            .selected
                            .map(|i| draft.choices[i].1.as_str())
                            .unwrap_or(t(lang, "Lehrplan wählen", "Choose a curriculum")),
                    )
                    .show_ui(ui, |ui| {
                        for (i, (_, label)) in draft.choices.iter().enumerate() {
                            ui.selectable_value(&mut draft.selected, Some(i), label);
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
        std::thread::spawn(move || {
            let result: Result<String, String> = (|| {
                let store = Store::open_read_only(vault.db_path()).map_err(|e| e.to_string())?;
                let curriculum = lore_core::load_curriculum(&path).map_err(|e| e.to_string())?;
                let preset = models::write_presets(&models_dir).map_err(|e| e.to_string())?;
                let router = lore_infer::Router::start(&binary, &models_dir, &preset, 2)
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
                let message = match (lang, report.canceled) {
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
                Ok(VaultOutcome {
                    changed: report.books,
                    failed: 0,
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
                                // Invalidate any in-flight review read so an
                                // older snapshot cannot repopulate the queue.
                                self.review_pending = None;
                                self.review_items = None;
                                self.suggestion_items = None;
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
                            self.review_items = None;
                            self.suggestion_items = None;
                            self.request_review();
                        }
                    }
                }
            }
        }
    }

    /// Download every recommended model that is missing, then select the whole
    /// set. Installed models are selected immediately; missing ones are
    /// selected when their download finishes, so nothing points at a file that
    /// is not on disk yet.
    pub(crate) fn setup_recommended(&mut self) {
        let lang = self.ui_language;
        if !self.deleting_models.is_empty() {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis die laufende Modellaufgabe beendet ist",
                    "Wait for current model work to finish",
                ),
                true,
            );
            return;
        }
        let recommended = models::recommended_set(self.machine.memory_mb());
        let mut missing = 0usize;
        let mut bytes = 0u64;

        for spec in recommended {
            if spec.installed(&self.models_dir) {
                self.apply_selection(spec);
            } else {
                missing += 1;
                bytes += spec.total_size_mb().saturating_mul(1_000_000);
                self.select_after_download.insert(spec.id.to_string());
                self.start_model_download(spec);
            }
        }

        let _ = self.vault_config.save(&self.vault.config_path());
        self.reset_model_servers();

        if missing == 0 {
            self.set_toast(
                t(
                    lang,
                    "Empfohlene Modelle sind installiert und ausgewählt",
                    "Recommended models are installed and selected",
                ),
                false,
            );
        } else {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "Lade {missing} Modell(e) herunter · {} — wird nach Fertigstellung ausgewählt",
                        models::human_bytes(bytes)
                    ),
                    i18n::UiLanguage::En => format!(
                        "Downloading {missing} model(s) · {} — selected when ready",
                        models::human_bytes(bytes)
                    ),
                },
                false,
            );
        }
    }

    fn apply_selection(&mut self, spec: &lore_core::ModelSpec) {
        models::select(&mut self.vault_config, spec.role, &spec.id);
    }

    fn reset_model_servers(&mut self) {
        self.search_worker.reset();
        self.search.clear_results();
        self.search_embedding_count = self
            .store
            .model_embedding_count(&self.vault_config.embedding_model)
            .unwrap_or(0);
    }

    /// Run figure captioning for one book in the background.
    pub(crate) fn start_caption(&mut self, book: Book, force: bool) {
        let lang = self.ui_language;
        if self.model_job_busy() {
            return;
        }
        let title = format!("Captioning · {}", book.title);
        if self
            .jobs
            .iter()
            .any(|job| job.state == JobState::Running && job.title == title)
        {
            self.set_toast(
                t(
                    lang,
                    "Für dieses Material werden bereits Bildtexte erzeugt",
                    "Captioning is already running for this material",
                ),
                false,
            );
            return;
        }

        let Some(spec) = models::by_id(&self.vault_config.helper_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Bildtext-Modell ist nicht im Katalog",
                    "Selected captioning model is not in the catalog",
                ),
                true,
            );
            return;
        };
        let figures =
            read_figures(&self.vault.book_dir(&book.slug).join("figures.json")).unwrap_or_default();
        if figures.is_empty() {
            self.set_toast(
                t(
                    lang,
                    "Keine Abbildungen zum Beschreiben in diesem Material",
                    "No figures to caption in this material",
                ),
                false,
            );
            return;
        }
        if !force && figures.iter().all(|figure| figure.caption.is_some()) {
            self.set_toast(
                t(
                    lang,
                    "Jede Abbildung hat bereits eine Beschreibung",
                    "Every figure already has a caption",
                ),
                false,
            );
            return;
        }
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => {
                        format!(
                            "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                            spec.label
                        )
                    }
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }
        if spec.mmproj_path(&self.models_dir).is_none() {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!("{} hat keinen Vision-Projektor", spec.id),
                    i18n::UiLanguage::En => format!("{} has no vision projector", spec.id),
                },
                true,
            );
            return;
        }
        let Some(binary) = self.require_llama_server() else {
            return;
        };
        let options = server_options(spec, lore_infer::Mode::Chat, &self.models_dir);

        let run = self.next_run;
        self.next_run += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_jobs.insert(run, cancel.clone());
        self.jobs.push(JobView {
            run,
            title,
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: "starting captioning model".to_string(),
        });

        let tx = self.tx.clone();
        let vault = self.vault.clone();
        let db = self.vault.db_path();
        let models_dir = self.models_dir.clone();
        let model_path = spec.path(&models_dir);
        let cancel_for_thread = cancel.clone();

        std::thread::spawn(move || {
            let result: std::result::Result<String, String> = (|| {
                if cancel_for_thread.load(Ordering::Relaxed) {
                    return Err("Canceled by user".to_string());
                }
                let store = Store::open(&db).map_err(|error| error.to_string())?;
                let server =
                    lore_infer::LlamaServer::start_with_options(&binary, &model_path, &options)
                        .map_err(|error| error.to_string())?;
                if cancel_for_thread.load(Ordering::Relaxed) {
                    return Err("Canceled by user".to_string());
                }

                let outcome = lore_extract::caption_book_with_cancel(
                    &server,
                    &vault,
                    &store,
                    &book,
                    &spec.id,
                    force,
                    Some(&cancel_for_thread),
                    &mut |progress, message| {
                        let _ = tx.send(UiEvent::ModelJob {
                            run,
                            progress,
                            message: message.to_string(),
                        });
                    },
                )
                .map_err(|error| error.to_string())?;

                Ok(format!("{} caption(s) written", outcome.written))
            })();

            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::ModelJobDone { run, message });
                }
                Err(message) => {
                    if cancel_for_thread.load(Ordering::Relaxed) {
                        let _ = tx.send(UiEvent::ModelJobCanceled { run });
                    } else {
                        let _ = tx.send(UiEvent::ModelJobFailed { run, message });
                    }
                }
            }
        });
    }

    /// Embed every book that has no vectors yet with the selected model. This is
    /// the repair path for vaults ingested before llama.cpp or the embedding
    /// model was installed; normal ingest embeds automatically.
    pub(crate) fn build_search_index(&mut self) {
        let lang = self.ui_language;
        if self.jobs.iter().any(|job| job.state == JobState::Running) {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis der laufende Auftrag beendet ist",
                    "Wait for the running job to finish first",
                ),
                true,
            );
            return;
        }
        let Some(spec) = models::by_id(&self.vault_config.embedding_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Embedding-Modell ist nicht im Katalog",
                    "Selected embedding model is not in the catalog",
                ),
                true,
            );
            return;
        };
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                        spec.label
                    ),
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }
        let Some(binary) = self.require_llama_server() else {
            return;
        };
        let missing: Vec<Book> = self
            .books
            .iter()
            .filter(|book| {
                if book.chunk_count == 0 {
                    return false;
                }
                let current = self
                    .store
                    .scoped_model_embedding_count(
                        &self.vault_config.embedding_model,
                        &lore_core::SearchFilters {
                            book_id: Some(book.id),
                            ..Default::default()
                        },
                    )
                    .unwrap_or(0);
                current < book.chunk_count
            })
            .cloned()
            .collect();
        if missing.is_empty() {
            self.set_toast(
                t(
                    lang,
                    "Der Suchindex ist bereits vollständig aufgebaut",
                    "Search index is already built",
                ),
                false,
            );
            return;
        }

        let run = self.next_run;
        self.next_run += 1;
        let total = missing.len();
        self.jobs.push(JobView {
            run,
            title: "Search index".to_string(),
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: t(lang, "starte Embedding-Modell", "starting embedding model").to_string(),
        });

        let tx = self.tx.clone();
        let vault = self.vault.clone();
        let db = self.vault.db_path();
        let models_dir = self.models_dir.clone();
        let model_path = spec.path(&models_dir);
        let options = server_options(spec, lore_infer::Mode::Embedding, &models_dir);
        let model_id = spec.id.clone();

        std::thread::spawn(move || {
            let result: std::result::Result<String, String> = (|| {
                let store = Store::open(&db).map_err(|error| error.to_string())?;
                let server =
                    lore_infer::LlamaServer::start_with_options(&binary, &model_path, &options)
                        .map_err(|error| error.to_string())?;
                let mut vectors = 0usize;
                for (index, book) in missing.iter().enumerate() {
                    let base = index as f32;
                    let span = total as f32;
                    let outcome = lore_extract::embed_book(
                        &server,
                        &store,
                        &vault,
                        book,
                        &model_id,
                        &mut |progress, message| {
                            let _ = tx.send(UiEvent::ModelJob {
                                run,
                                progress: (base + progress.clamp(0.0, 1.0)) / span,
                                message: format!("{} · {message}", book.title),
                            });
                        },
                    )
                    .map_err(|error| format!("{}: {error}", book.title))?;
                    vectors += outcome.chunks;
                }
                Ok(format!(
                    "indexed {} material(s) · {} vector(s)",
                    missing.len(),
                    vectors
                ))
            })();

            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::ModelJobDone { run, message });
                }
                Err(message) => {
                    let _ = tx.send(UiEvent::ModelJobFailed { run, message });
                }
            }
        });
    }

    /// Write cross-book topic overviews for the existing catalog.
    pub(crate) fn start_catalog_synthesis(&mut self, force: bool) {
        let lang = self.ui_language;
        if self.model_job_busy() {
            return;
        }
        if self.catalog_work.pending.is_some() {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis die laufende Katalogaufgabe beendet ist",
                    "Wait for current catalog work to finish",
                ),
                false,
            );
            return;
        }
        let title = "Catalog synthesis".to_string();
        if self
            .jobs
            .iter()
            .any(|job| job.state == JobState::Running && job.title == title)
        {
            self.set_toast(
                t(
                    lang,
                    "Katalog-Zusammenfassung läuft bereits",
                    "Catalog synthesis is already running",
                ),
                false,
            );
            return;
        }

        let Some(spec) = models::by_id(&self.vault_config.helper_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Modell ist nicht im Katalog",
                    "Selected summarizer is not in the catalog",
                ),
                true,
            );
            return;
        };
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                        spec.label
                    ),
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }
        let Some(binary) = self.require_llama_server() else {
            return;
        };

        let run = self.next_run;
        self.next_run += 1;
        let options = server_options(spec, lore_infer::Mode::Chat, &self.models_dir);
        let request = SynthesisRequest {
            run,
            binary,
            model: spec.path(&self.models_dir),
            options,
            force,
        };
        if let Err(error) = self.queue_catalog(CatalogOperation::Synthesize(Box::new(request))) {
            self.set_toast(error, true);
            return;
        }
        self.jobs.push(JobView {
            run,
            title,
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: "starting summarizer".to_string(),
        });
    }

    /// Run chapter and section summaries for one book in the background.
    /// Ask the local helper for metadata. The reply becomes a proposal; it is
    /// never applied to the book without approval.
    pub(crate) fn start_metadata_assist(&mut self, book: Book) {
        let lang = self.ui_language;
        if self.model_job_busy() {
            return;
        }
        let title = format!("Metadata suggestion · {}", book.title);
        if self
            .jobs
            .iter()
            .any(|job| job.state == JobState::Running && job.title == title)
        {
            self.set_toast(
                t(
                    lang,
                    "Ein Metadatenvorschlag läuft bereits",
                    "A metadata suggestion is already running",
                ),
                false,
            );
            return;
        }
        let Some(spec) = models::by_id(&self.vault_config.helper_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Hilfsmodell ist nicht im Katalog",
                    "Selected helper model is not in the catalog",
                ),
                true,
            );
            return;
        };
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                        spec.label
                    ),
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }

        let run = self.next_run;
        self.next_run += 1;
        self.jobs.push(JobView {
            run,
            title,
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: "loading helper model".to_string(),
        });

        let tx = self.tx.clone();
        let vault = self.vault.clone();
        let models_dir = self.models_dir.clone();
        let spec_id = spec.id.clone();
        let prompt_book = book.clone();
        std::thread::spawn(move || {
            let result: std::result::Result<String, String> = (|| {
                let sample = std::fs::read_to_string(vault.book_markdown(&book.slug))
                    .unwrap_or_default()
                    .chars()
                    .take(8_000)
                    .collect::<String>();
                let prompt = lore_core::metadata_prompt(&prompt_book, &sample);
                let preset =
                    models::write_presets(&models_dir).map_err(|error| error.to_string())?;
                let binary = lore_infer::default_llama_server().ok_or_else(|| {
                    "llama-server not found; install a runtime in Models".to_string()
                })?;
                let router = lore_infer::Router::start(&binary, &models_dir, &preset, 2)
                    .map_err(|error| error.to_string())?;
                let _ = tx.send(UiEvent::ModelJob {
                    run,
                    progress: 0.3,
                    message: "asking the helper".to_string(),
                });
                let reply = router
                    .chat(&spec_id, &prompt, 500, 0.1)
                    .map_err(|error| error.to_string())?;
                let after =
                    lore_core::parse_json_reply(&reply).map_err(|error| error.to_string())?;
                let before = serde_json::json!({
                    "title": prompt_book.title,
                    "subject": prompt_book.subject,
                    "grade": prompt_book.grade,
                    "language": prompt_book.language,
                    "material_type": prompt_book.material_type,
                    "tags": prompt_book.tags,
                });
                let proposal = lore_core::new_metadata_proposal(
                    &book.slug,
                    Some(before),
                    after,
                    Some(spec_id),
                );
                lore_core::append_proposal(&vault, &proposal).map_err(|error| error.to_string())?;
                Ok(format!(
                    "Proposal {} written — review it in Suggestions",
                    proposal.id
                ))
            })();

            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::ModelJobDone { run, message });
                }
                Err(message) => {
                    let _ = tx.send(UiEvent::ModelJobFailed { run, message });
                }
            }
        });
    }

    pub(crate) fn start_summaries(&mut self, book: Book, force: bool) {
        let lang = self.ui_language;
        if self.model_job_busy() {
            return;
        }
        let title = format!("Summaries · {}", book.title);
        if self
            .jobs
            .iter()
            .any(|job| job.state == JobState::Running && job.title == title)
        {
            self.set_toast(
                t(
                    lang,
                    "Für dieses Material werden bereits Zusammenfassungen erstellt",
                    "Summaries are already running for this material",
                ),
                false,
            );
            return;
        }

        let Some(spec) = models::by_id(&self.vault_config.helper_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Modell ist nicht im Katalog",
                    "Selected summarizer is not in the catalog",
                ),
                true,
            );
            return;
        };
        if !force
            && self
                .vault
                .book_dir(&book.slug)
                .join("summaries.json")
                .is_file()
        {
            self.set_toast(
                t(
                    lang,
                    "Zusammenfassungen existieren bereits — nutze „Neu erzeugen“",
                    "Summaries already exist — use Regenerate",
                ),
                false,
            );
            return;
        }
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                        spec.label
                    ),
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }
        let Some(binary) = self.require_llama_server() else {
            return;
        };

        let run = self.next_run;
        self.next_run += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_jobs.insert(run, cancel.clone());
        self.jobs.push(JobView {
            run,
            title,
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: "starting summarizer".to_string(),
        });

        let tx = self.tx.clone();
        let vault = self.vault.clone();
        let db = self.vault.db_path();
        let models_dir = self.models_dir.clone();
        let model_path = spec.path(&models_dir);
        let options = server_options(spec, lore_infer::Mode::Chat, &models_dir);
        let cancel_for_thread = cancel.clone();

        std::thread::spawn(move || {
            let result: std::result::Result<String, String> = (|| {
                if cancel_for_thread.load(Ordering::Relaxed) {
                    return Err("Canceled by user".to_string());
                }
                let store = Store::open(&db).map_err(|error| error.to_string())?;
                let server =
                    lore_infer::LlamaServer::start_with_options(&binary, &model_path, &options)
                        .map_err(|error| error.to_string())?;
                if cancel_for_thread.load(Ordering::Relaxed) {
                    return Err("Canceled by user".to_string());
                }

                let outcome = lore_extract::summarize_book_with_cancel(
                    &server,
                    &vault,
                    &store,
                    &book,
                    &spec.id,
                    force,
                    Some(&cancel_for_thread),
                    &mut |progress, message| {
                        let _ = tx.send(UiEvent::ModelJob {
                            run,
                            progress,
                            message: message.to_string(),
                        });
                    },
                )
                .map_err(|error| error.to_string())?;

                if outcome.skipped {
                    Ok("Summaries already present".to_string())
                } else {
                    Ok(format!(
                        "{} chapter(s) · {} section(s)",
                        outcome.chapters, outcome.sections
                    ))
                }
            })();

            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::ModelJobDone { run, message });
                }
                Err(message) => {
                    if cancel_for_thread.load(Ordering::Relaxed) {
                        let _ = tx.send(UiEvent::ModelJobCanceled { run });
                    } else {
                        let _ = tx.send(UiEvent::ModelJobFailed { run, message });
                    }
                }
            }
        });
    }

    /// Repair one page with the helper vision model, rebuild chunks and refresh
    /// the changed vectors. This is the safe alternative to re-extracting a
    /// single page, which would invalidate block-level corrections.
    pub(crate) fn start_page_rescue(&mut self, book: Book, page: u32) {
        let lang = self.ui_language;
        if self.model_job_busy() {
            return;
        }
        let image = self
            .vault
            .book_dir(&book.slug)
            .join("pages")
            .join(format!("page-{page:04}.png"));
        if !image.is_file() {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!("Kein Seitenbild für Seite {page}"),
                    i18n::UiLanguage::En => format!("No page image for page {page}"),
                },
                true,
            );
            return;
        }
        let title = format!("Repair page {page} · {}", book.title);
        if self
            .jobs
            .iter()
            .any(|job| job.state == JobState::Running && job.title == title)
        {
            self.set_toast(
                t(
                    lang,
                    "Diese Seite wird bereits repariert",
                    "That page is already being repaired",
                ),
                false,
            );
            return;
        }
        let Some(spec) = models::by_id(&self.vault_config.helper_model) else {
            self.set_toast(
                t(
                    lang,
                    "Das gewählte Hilfsmodell ist nicht im Katalog",
                    "Selected helper model is not in the catalog",
                ),
                true,
            );
            return;
        };
        if !spec.installed(&self.models_dir) {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!(
                        "{} ist nicht heruntergeladen. Öffne Einstellungen → Modelle.",
                        spec.label
                    ),
                    i18n::UiLanguage::En => {
                        format!("{} is not downloaded. Open Models.", spec.label)
                    }
                },
                true,
            );
            return;
        }
        if spec.mmproj_path(&self.models_dir).is_none() {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => format!("{} hat keinen Vision-Projektor", spec.id),
                    i18n::UiLanguage::En => format!("{} has no vision projector", spec.id),
                },
                true,
            );
            return;
        }
        let Some(binary) = self.require_llama_server() else {
            return;
        };

        let run = self.next_run;
        self.next_run += 1;
        self.jobs.push(JobView {
            run,
            title,
            progress: 0.0,
            page: 0,
            total: 0,
            state: JobState::Running,
            message: format!("loading {}", spec.label),
        });

        let tx = self.tx.clone();
        let vault = self.vault.clone();
        let db = self.vault.db_path();
        let models_dir = self.models_dir.clone();
        let helper_id = spec.id.clone();
        let helper_path = spec.path(&models_dir);
        let embedding_id = self.vault_config.embedding_model.clone();

        std::thread::spawn(move || {
            let result: std::result::Result<String, String> = (|| {
                let store = Store::open(&db).map_err(|error| error.to_string())?;
                let Some(helper) = models::by_id(&helper_id) else {
                    return Err("helper model left the catalog".to_string());
                };
                let options = server_options(helper, lore_infer::Mode::Chat, &models_dir);
                let server =
                    lore_infer::LlamaServer::start_with_options(&binary, &helper_path, &options)
                        .map_err(|error| error.to_string())?;
                let _ = tx.send(UiEvent::ModelJob {
                    run,
                    progress: 0.1,
                    message: format!("transcribing page {page}"),
                });
                let outcome = lore_extract::rescue_book_pages(
                    &server,
                    &vault,
                    &store,
                    &book,
                    &helper_id,
                    50.0,
                    true,
                    Some(&[page]),
                    &mut |done, total, message| {
                        let _ = tx.send(UiEvent::ModelJob {
                            run,
                            progress: 0.1 + 0.4 * ((done + 1) as f32 / total.max(1) as f32),
                            message: message.to_string(),
                        });
                    },
                )
                .map_err(|error| error.to_string())?;
                if outcome.written == 0 {
                    return Ok(format!("page {page}: no usable text was found"));
                }
                let chunks = lore_extract::rechunk(&vault, &store, book.id)
                    .map_err(|error| error.to_string())?;
                let mut note = format!("page {page} repaired · {chunks} units");
                if let Some(embed) =
                    models::by_id(&embedding_id).filter(|spec| spec.installed(&models_dir))
                {
                    let _ = tx.send(UiEvent::ModelJob {
                        run,
                        progress: 0.6,
                        message: format!("refreshing vectors with {}", embed.label),
                    });
                    let options = server_options(embed, lore_infer::Mode::Embedding, &models_dir);
                    if let Ok(embed_server) = lore_infer::LlamaServer::start_with_options(
                        &binary,
                        &embed.path(&models_dir),
                        &options,
                    ) {
                        match lore_extract::embed_book(
                            &embed_server,
                            &store,
                            &vault,
                            &book,
                            &embed.id,
                            &mut |progress, message| {
                                let _ = tx.send(UiEvent::ModelJob {
                                    run,
                                    progress: 0.6 + 0.35 * progress,
                                    message: message.to_string(),
                                });
                            },
                        ) {
                            Ok(vectors) => note.push_str(&format!(" · {} vectors", vectors.chunks)),
                            Err(error) => note.push_str(&format!(" · vectors skipped: {error}")),
                        }
                    } else {
                        note.push_str(" · vectors skipped");
                    }
                }
                Ok(note)
            })();

            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::ModelJobDone { run, message });
                }
                Err(message) => {
                    let _ = tx.send(UiEvent::ModelJobFailed { run, message });
                }
            }
        });
        self.set_toast(
            t(
                lang,
                "Repariere eine Seite mit dem Hilfsmodell",
                "Repairing one page with the helper model",
            ),
            false,
        );
    }

    pub(crate) fn start_model_download(&mut self, spec: &'static lore_core::ModelSpec) {
        if self.deleting_models.contains(&spec.id) {
            self.set_toast(
                t(
                    self.ui_language,
                    "Bitte warte, bis dieses Modell fertig gelöscht ist",
                    "Wait for this model to finish deleting",
                ),
                true,
            );
            return;
        }
        if self.downloads.contains_key(&spec.id) {
            return;
        }

        let download = Arc::new(ModelDownload::default());
        let partial = spec.partial_bytes(&self.models_dir);
        download.received.store(partial, Ordering::Relaxed);
        download.total.store(
            spec.total_size_mb().saturating_mul(1_000_000),
            Ordering::Relaxed,
        );
        self.downloads.insert(spec.id.to_string(), download.clone());
        let models_dir = self.models_dir.clone();

        std::thread::spawn(move || {
            let result = lore_core::models::download_model_with_cancel(
                spec,
                &models_dir,
                &mut |received, total| {
                    download.received.store(received, Ordering::Relaxed);
                    download.total.store(total, Ordering::Relaxed);
                },
                &download.cancel,
            );

            let state = if download.is_cancelled() {
                DownloadState::Cancelled
            } else {
                match result {
                    Ok(_) => DownloadState::Done,
                    Err(error) => DownloadState::Failed(error.to_string()),
                }
            };
            if let Ok(mut current) = download.state.lock() {
                *current = state;
            }
        });
    }

    fn reap_downloads(&mut self) {
        let ids: Vec<String> = self.downloads.keys().cloned().collect();

        let lang = self.ui_language;
        for id in ids {
            let state = self.downloads.get(&id).map(|download| download.state());
            match state {
                Some(DownloadState::Done) => {
                    self.downloads.remove(&id);
                    if self.select_after_download.remove(&id) {
                        if let Some(spec) = models::by_id(&id) {
                            self.apply_selection(spec);
                            let _ = self.vault_config.save(&self.vault.config_path());
                            self.reset_model_servers();
                            let note = if spec.role == ModelRole::Embedding {
                                t(
                                    lang,
                                    " · `lore embed` ausführen, um Vektoren neu aufzubauen",
                                    " · run `lore embed` to rebuild vectors",
                                )
                            } else {
                                ""
                            };
                            self.set_toast(
                                match lang {
                                    i18n::UiLanguage::De => {
                                        format!("{} heruntergeladen · ausgewählt{note}", spec.label)
                                    }
                                    i18n::UiLanguage::En => {
                                        format!("{} downloaded · selected{note}", spec.label)
                                    }
                                },
                                false,
                            );
                        } else {
                            self.set_toast(
                                match lang {
                                    i18n::UiLanguage::De => format!("{id} heruntergeladen"),
                                    i18n::UiLanguage::En => format!("{id} downloaded"),
                                },
                                false,
                            );
                        }
                    } else {
                        self.set_toast(
                            match lang {
                                i18n::UiLanguage::De => format!("{id} heruntergeladen"),
                                i18n::UiLanguage::En => format!("{id} downloaded"),
                            },
                            false,
                        );
                    }
                }
                Some(DownloadState::Cancelled) => {
                    self.downloads.remove(&id);
                    self.select_after_download.remove(&id);
                    self.set_toast(
                        t(
                            lang,
                            "Download abgebrochen · Teildatei zum Fortsetzen behalten",
                            "Download cancelled · partial file kept for resume",
                        ),
                        false,
                    );
                }
                Some(DownloadState::Failed(error)) => {
                    self.downloads.remove(&id);
                    self.select_after_download.remove(&id);
                    self.set_toast(error, true);
                }
                _ => {}
            }
        }
    }

    /// Download and verify one llama.cpp runtime, then make it active when no
    /// other runtime is selected. The search worker is stopped first by the
    /// caller only for deletion; a fresh install never touches a running one.
    pub(crate) fn start_runtime_download(
        &mut self,
        spec: &'static lore_core::runtime::RuntimeSpec,
    ) {
        if self.runtime_downloads.contains_key(&spec.id) {
            return;
        }
        let download = Arc::new(ModelDownload::default());
        download
            .received
            .store(lore_core::runtime::partial_bytes(spec), Ordering::Relaxed);
        download.total.store(spec.total_bytes(), Ordering::Relaxed);
        self.runtime_downloads
            .insert(spec.id.clone(), download.clone());

        std::thread::spawn(move || {
            let result = lore_core::runtime::install_with_cancel(
                spec,
                &mut |received, total| {
                    download.received.store(received, Ordering::Relaxed);
                    download.total.store(total, Ordering::Relaxed);
                },
                &download.cancel,
            );

            let state = if download.is_cancelled() {
                DownloadState::Cancelled
            } else {
                match result {
                    Ok(_) => DownloadState::Done,
                    Err(error) => DownloadState::Failed(error.to_string()),
                }
            };
            if let Ok(mut current) = download.state.lock() {
                *current = state;
            }
        });
    }

    fn reap_runtime_downloads(&mut self) {
        let ids: Vec<String> = self.runtime_downloads.keys().cloned().collect();

        let lang = self.ui_language;
        for id in ids {
            let state = self
                .runtime_downloads
                .get(&id)
                .map(|download| download.state());
            match state {
                Some(DownloadState::Done) => {
                    self.runtime_downloads.remove(&id);
                    let Some(spec) = lore_core::runtime::by_id(&id) else {
                        continue;
                    };
                    let activated = lore_core::runtime::activate(spec).is_ok();
                    self.reset_model_servers();
                    self.set_toast(
                        match (lang, activated) {
                            (i18n::UiLanguage::De, true) => format!(
                                "{} installiert · jetzt aktiv für semantische Suche",
                                spec.label
                            ),
                            (i18n::UiLanguage::De, false) => format!(
                                "{} installiert · wähle „Verwenden“, um zu wechseln",
                                spec.label
                            ),
                            (i18n::UiLanguage::En, true) => {
                                format!("{} installed · now used for semantic search", spec.label)
                            }
                            (i18n::UiLanguage::En, false) => {
                                format!("{} installed · choose Use to switch to it", spec.label)
                            }
                        },
                        false,
                    );
                }
                Some(DownloadState::Cancelled) => {
                    self.runtime_downloads.remove(&id);
                    self.set_toast(
                        t(
                            lang,
                            "Runtime-Download abgebrochen · Teildatei zum Fortsetzen behalten",
                            "Runtime download cancelled · partial file kept for resume",
                        ),
                        false,
                    );
                }
                Some(DownloadState::Failed(error)) => {
                    self.runtime_downloads.remove(&id);
                    self.set_toast(error, true);
                }
                _ => {}
            }
        }
    }

    pub(crate) fn use_runtime(&mut self, spec: &lore_core::runtime::RuntimeSpec) {
        let lang = self.ui_language;
        match lore_core::runtime::activate(spec) {
            Ok(()) => {
                self.reset_model_servers();
                self.set_toast(
                    match lang {
                        i18n::UiLanguage::De => format!("{} für llama.cpp ausgewählt", spec.label),
                        i18n::UiLanguage::En => format!("{} selected for llama.cpp", spec.label),
                    },
                    false,
                );
            }
            Err(error) => self.set_toast(error.to_string(), true),
        }
    }

    pub(crate) fn delete_runtime(&mut self, spec: &lore_core::runtime::RuntimeSpec) {
        let lang = self.ui_language;
        if self.jobs.iter().any(|job| job.state == JobState::Running) {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte auf laufende Aufträge, bevor du eine Runtime löschst",
                    "Wait for running jobs before deleting a runtime",
                ),
                true,
            );
            return;
        }
        if self.runtime_downloads.contains_key(&spec.id) {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte auf aktive Runtime-Downloads vor dem Löschen",
                    "Wait for active runtime downloads before deleting",
                ),
                true,
            );
            return;
        }
        // Deletion runs on the search worker after the active router request
        // has stopped, so Windows is not asked to remove a mapped binary.
        self.search.clear_results();
        if let Err(error) = self.search_worker.delete_runtime(spec.id.clone()) {
            self.set_toast(error, true);
        } else {
            self.set_toast(
                match lang {
                    i18n::UiLanguage::De => {
                        format!(
                            "Lösche {} · warte auf Beendigung aktiver Suchen",
                            spec.label
                        )
                    }
                    i18n::UiLanguage::En => format!(
                        "Deleting {} · waiting for any active search to finish",
                        spec.label
                    ),
                },
                false,
            );
        }
    }

    /// Resolve llama-server for a user-initiated operation. When none is
    /// installed, open the Models prompt instead of a dead-end toast.
    pub(crate) fn require_llama_server(&mut self) -> Option<PathBuf> {
        let path = lore_infer::default_llama_server();
        if path.is_none() {
            self.runtime_prompt = true;
        }
        path
    }

    pub(crate) fn use_model(&mut self, spec: &lore_core::ModelSpec) {
        let lang = self.ui_language;
        if self.deleting_models.contains(&spec.id) {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis dieses Modell fertig gelöscht ist",
                    "Wait for this model to finish deleting",
                ),
                true,
            );
            return;
        }
        self.apply_selection(spec);
        self.reset_model_servers();
        match self.vault_config.save(&self.vault.config_path()) {
            Ok(()) => {
                let note = if spec.role == ModelRole::Embedding {
                    t(
                        lang,
                        " · `lore embed` ausführen, um Vektoren neu aufzubauen",
                        " · run `lore embed` to rebuild vectors",
                    )
                } else {
                    ""
                };
                self.set_toast(
                    match lang {
                        i18n::UiLanguage::De => format!("{} ausgewählt{note}", spec.label),
                        i18n::UiLanguage::En => format!("{} selected{note}", spec.label),
                    },
                    false,
                );
            }
            Err(error) => self.set_toast(error.to_string(), true),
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
        if escape {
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

        if self.screen == Screen::Library && !ctx.wants_keyboard_input() && no_modal_open {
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

    pub(crate) fn set_ui_language(&mut self, language: lore_core::UiLanguage) {
        self.ui_language = language;
        let mut config = AppConfig::load();
        config.ui_language = language;
        if let Err(error) = config.save() {
            self.set_toast(error.to_string(), true);
        }
    }

    fn render_top_bar(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let running_jobs = self
            .jobs
            .iter()
            .filter(|j| j.state == JobState::Running)
            .count();
        let failed_jobs = self
            .jobs
            .iter()
            .filter(|j| j.state == JobState::Failed)
            .count();

        let mut target_screen: Option<Screen> = None;
        let mut close_book = false;
        let mut open_add = false;

        egui::TopBottomPanel::top("lore_topbar")
            .exact_height(50.0)
            .frame(
                egui::Frame::NONE
                    .fill(theme::PANEL)
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                let panel_rect = ui.clip_rect();
                ui.painter().hline(
                    panel_rect.x_range(),
                    panel_rect.bottom() - 0.5,
                    Stroke::new(1.0_f32, theme::BORDER),
                );
                let full = ui.max_rect();
                let width = full.width();
                let compact = width < 760.0;
                let ultra = width < 660.0;
                let min_slot_w = if ultra {
                    82.0
                } else if compact {
                    94.0
                } else {
                    108.0
                };

                let left_rect =
                    Rect::from_min_max(full.min, egui::pos2(full.left() + 140.0, full.max.y));
                let right_rect =
                    Rect::from_min_max(egui::pos2(full.right() - 280.0, full.min.y), full.max);

                // 1. LEFT: Brand icon + "Lore"
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(left_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let brand_resp = ui
                            .horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if let Some(tex) = &self.brand_icon {
                                    ui.add(
                                        egui::Image::new((tex.id(), Vec2::splat(24.0)))
                                            .corner_radius(CornerRadius::same(5)),
                                    );
                                }
                                ui.label(theme::semibold_text("Lore", 15.5).color(theme::TEXT));
                            })
                            .response
                            .interact(egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if brand_resp.clicked() {
                            if self.screen == Screen::Library && self.selected.is_some() {
                                close_book = true;
                            } else {
                                target_screen = Some(Screen::Library);
                            }
                        }
                    },
                );

                // 2. CENTER: 3-pillar segmented control with icons, centered on the full bar.
                let l_lib = t(lang, "Bibliothek", "Library");
                let l_search = t(lang, "Suche", "Search");
                let l_review = t(lang, "Prüfung", "Review");

                let font_id = egui::FontId::new(theme::FONT_SMALL, theme::semibold_family());
                let slot_w = [l_lib, l_search, l_review]
                    .iter()
                    .map(|s| {
                        ui.painter()
                            .layout_no_wrap((*s).to_string(), font_id.clone(), Color32::WHITE)
                            .size()
                            .x
                            + 19.0
                            + 24.0
                    })
                    .fold(min_slot_w, f32::max);
                // 3 equal slots + 2 gaps (3px) + 2 inner margins (3px) + 2 borders (1px)
                let pill_w = 3.0 * slot_w + 6.0 + 6.0 + 2.0;
                // 28 px pillar_tab + 3 px top/bottom inner margin = 34 px pill height
                // (8 px breathing room above and below inside the 50 px bar).
                let center_rect = Rect::from_center_size(full.center(), Vec2::new(pill_w, 34.0));

                let is_lib = matches!(
                    self.screen,
                    Screen::Library | Screen::Catalog | Screen::Jobs
                );
                let is_search = self.screen == Screen::Search;
                let is_review = matches!(self.screen, Screen::Review | Screen::Health);

                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(center_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        egui::Frame::NONE
                            .fill(theme::BG_APP)
                            .stroke(Stroke::new(1.0_f32, theme::BORDER))
                            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                            .inner_margin(Margin::same(3))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                if widgets::pillar_tab_icon(
                                    ui,
                                    Icon::Library,
                                    l_lib,
                                    is_lib,
                                    slot_w,
                                )
                                .clicked()
                                {
                                    if self.screen == Screen::Library && self.selected.is_some() {
                                        close_book = true;
                                    } else {
                                        target_screen = Some(Screen::Library);
                                    }
                                }
                                if widgets::pillar_tab_icon(
                                    ui,
                                    Icon::Search,
                                    l_search,
                                    is_search,
                                    slot_w,
                                )
                                .clicked()
                                {
                                    target_screen = Some(Screen::Search);
                                }
                                if widgets::pillar_tab_icon(
                                    ui,
                                    Icon::Review,
                                    l_review,
                                    is_review,
                                    slot_w,
                                )
                                .clicked()
                                {
                                    target_screen = Some(Screen::Review);
                                }
                            });
                    },
                );

                // 3. RIGHT: [ + Material ] [ Running Jobs ] [ Settings ]
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(right_rect)
                        .layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                        let settings_active =
                            matches!(self.screen, Screen::Settings | Screen::Models);
                        let settings_tip = t(lang, "Einstellungen & Modelle", "Settings & Models");
                        if widgets::icon_tab(ui, Icon::Settings, settings_tip, settings_active)
                            .on_hover_text(settings_tip)
                            .clicked()
                        {
                            target_screen = Some(Screen::Settings);
                        }

                        if running_jobs > 0 {
                            let lbl = if ultra {
                                format!("{running_jobs}")
                            } else {
                                match lang {
                                    i18n::UiLanguage::De => format!("{running_jobs} aktiv"),
                                    i18n::UiLanguage::En => format!("{running_jobs} active"),
                                }
                            };
                            if widgets::jobs_chip(
                                ui,
                                self.screen == Screen::Jobs,
                                true,
                                false,
                                &lbl,
                            )
                            .on_hover_text(t(lang, "Laufende Aufträge öffnen", "Open running jobs"))
                            .clicked()
                            {
                                target_screen = Some(Screen::Jobs);
                            }
                        } else if failed_jobs > 0 {
                            let lbl = if ultra {
                                format!("!{failed_jobs}")
                            } else {
                                match lang {
                                    i18n::UiLanguage::De => format!("{failed_jobs} Fehler"),
                                    i18n::UiLanguage::En => format!("{failed_jobs} failed"),
                                }
                            };
                            if widgets::jobs_chip(
                                ui,
                                self.screen == Screen::Jobs,
                                false,
                                true,
                                &lbl,
                            )
                            .on_hover_text(t(
                                lang,
                                "Fehlgeschlagene Aufträge öffnen",
                                "Open failed jobs",
                            ))
                            .clicked()
                            {
                                target_screen = Some(Screen::Jobs);
                            }
                        } else if !self.jobs.is_empty()
                            && !ultra
                            && widgets::jobs_chip(
                                ui,
                                self.screen == Screen::Jobs,
                                false,
                                false,
                                t(lang, "Aufträge", "Jobs"),
                            )
                            .on_hover_text(t(lang, "Aufträge öffnen", "Open jobs"))
                            .clicked()
                        {
                            target_screen = Some(Screen::Jobs);
                        }

                        let add_label = if compact {
                            "+"
                        } else {
                            t(lang, "+ Material", "+ Add")
                        };
                        if widgets::topbar_primary_button(ui, add_label)
                            .on_hover_text(format!(
                                "{} ({}O)",
                                t(lang, "Material hinzufügen", "Add material"),
                                mod_key()
                            ))
                            .clicked()
                        {
                            open_add = true;
                        }
                    },
                );
            });

        if close_book {
            self.selected = None;
            self.detail = None;
        } else if let Some(screen) = target_screen {
            self.navigate(screen);
        }
        if open_add {
            self.add_book_dialog();
        }
    }

    pub(crate) fn render_lens_header(
        &mut self,
        ui: &mut egui::Ui,
        tabs: &[(Screen, &str)],
        subtitle: Option<&str>,
        actions: impl FnOnce(&mut egui::Ui),
    ) {
        let mut target: Option<Screen> = None;
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
            for &(screen, label) in tabs {
                if widgets::tab(ui, label, self.screen == screen).clicked() && self.screen != screen
                {
                    target = Some(screen);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                actions(ui);
            });
        });
        let line_y = row.response.rect.bottom() + 0.5;
        ui.painter().hline(
            ui.max_rect().x_range(),
            line_y,
            Stroke::new(1.0_f32, theme::BORDER),
        );
        ui.add_space(theme::SPACE_SM);
        if let Some(sub) = subtitle {
            ui.add_space(theme::SPACE_XS);
            ui.label(
                egui::RichText::new(sub)
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
            );
        }
        ui.add_space(theme::SPACE_MD);

        if let Some(screen) = target {
            self.navigate(screen);
        }
    }

    pub(crate) fn navigate(&mut self, screen: Screen) {
        self.screen = screen;
        if screen == Screen::Catalog {
            self.refresh_catalog();
        }
        self.review_items = None;
        if screen == Screen::Health {
            self.health_reports = None;
        }
        if screen == Screen::Search {
            self.focus_search = true;
        }
    }

    /// A single quiet line at the bottom. It earns its space only by reporting
    /// work in flight and the size of the library.
    fn status_bar(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let stats = self.stats.clone();

        let running = self
            .jobs
            .iter()
            .find(|job| job.state == JobState::Running)
            .map(|job| {
                if job.total > 0 {
                    match lang {
                        i18n::UiLanguage::De => {
                            format!("{} · {}/{} Seiten", job.title, job.page, job.total)
                        }
                        i18n::UiLanguage::En => {
                            format!("{} · {}/{} pages", job.title, job.page, job.total)
                        }
                    }
                } else {
                    job.title.clone()
                }
            });

        let interactive = if !self.deleting_models.is_empty() {
            Some(
                t(
                    lang,
                    "Modell wird gelöscht · warte auf Bereinigung aktiver Suchen",
                    "Deleting model · waiting for search cleanup if needed",
                )
                .to_string(),
            )
        } else if self.search.pending.is_some() {
            Some(
                t(
                    lang,
                    "Suche läuft · Modell wird bei Bedarf im Hintergrund geladen",
                    "Searching · model loading runs in the background",
                )
                .to_string(),
            )
        } else if self.catalog_work.pending.is_some() {
            Some(self.catalog_work.message.clone())
        } else if self.vault_work.pending.is_some() {
            Some(self.vault_work.message.clone())
        } else {
            None
        };
        let left = running.or(interactive).or_else(|| {
            if stats.failed > 0 {
                Some(match lang {
                    i18n::UiLanguage::De => format!(
                        "{} · {} mit Hinweisen/Fehlern",
                        i18n::count_materials(lang, stats.total),
                        stats.failed
                    ),
                    i18n::UiLanguage::En => {
                        format!(
                            "{} materials · {} need attention",
                            stats.total, stats.failed
                        )
                    }
                })
            } else {
                None
            }
        });

        let Some(left) = left else {
            return;
        };

        egui::TopBottomPanel::bottom("statusbar")
            .exact_height(24.0)
            .frame(
                egui::Frame::NONE
                    .fill(theme::BG_APP)
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                let panel_rect = ui.clip_rect();
                ui.painter().hline(
                    panel_rect.x_range(),
                    panel_rect.top() + 0.5,
                    Stroke::new(1.0_f32, theme::BORDER),
                );
                ui.horizontal_centered(|ui| {
                    let busy = self.search.pending.is_some()
                        || self.catalog_work.pending.is_some()
                        || !self.deleting_models.is_empty()
                        || self.jobs.iter().any(|job| job.state == JobState::Running);
                    ui.label(
                        RichText::new(&left)
                            .size(theme::FONT_CAPTION)
                            .color(if busy {
                                theme::ACCENT
                            } else {
                                theme::TEXT_MUTED
                            }),
                    );
                });
            });
    }

    pub(crate) fn open_export_dialog(
        &mut self,
        book: Option<String>,
        subject: Option<String>,
        grade: Option<u8>,
    ) {
        self.export_open = true;
        self.export_book = book;
        self.export_subject = subject;
        self.export_grade = grade;
        self.export_name_custom = false;
        self.export_name = suggested_bundle_name(
            self.export_book.as_deref(),
            self.export_subject.as_deref(),
            self.export_grade,
            &today_iso_date(),
        );
        if self.export_dir.is_none() {
            self.export_dir = self.vault.root().parent().map(Path::to_path_buf);
        }
    }

    pub(crate) fn pick_and_import_bundle(&mut self) {
        let lang = self.ui_language;
        if self.vault_write_busy() {
            self.set_toast(
                t(
                    lang,
                    "Bitte warte, bis die laufende Tresor-Aktion beendet ist",
                    "Wait for the current vault operation to finish",
                ),
                true,
            );
            return;
        }
        let Some(bundle_dir) = rfd::FileDialog::new()
            .set_title(t(
                lang,
                "Exportierten Lore-Paketordner wählen",
                "Choose an exported Lore bundle folder",
            ))
            .pick_folder()
        else {
            return;
        };
        match inspect_bundle_collisions(&bundle_dir, &self.vault) {
            Ok((manifest, collisions)) if collisions.is_empty() => {
                self.start_import_bundle(bundle_dir, false, manifest.books);
            }
            Ok((manifest, collisions)) => {
                self.import_confirm = Some((bundle_dir, manifest, collisions));
            }
            Err(error) => self.set_toast(error, true),
        }
    }

    fn start_import_bundle(&mut self, bundle_dir: PathBuf, force: bool, expected_books: usize) {
        let lang = self.ui_language;
        self.submit_vault(
            match lang {
                i18n::UiLanguage::De => {
                    format!(
                        "Importiere Paket ({})…",
                        i18n::count_materials(lang, expected_books)
                    )
                }
                i18n::UiLanguage::En => {
                    format!("Importing bundle ({expected_books} material(s))…")
                }
            },
            move |vault, store, _ctx| {
                let report = lore_core::import(&bundle_dir, vault, store, force)
                    .map_err(|error| error.to_string())?;
                Ok(VaultOutcome {
                    changed: report.books,
                    failed: 0,
                    message: match lang {
                        i18n::UiLanguage::De => format!(
                            "{}, {} importiert",
                            i18n::count_materials(lang, report.books),
                            i18n::count_units(lang, report.units)
                        ),
                        i18n::UiLanguage::En => format!(
                            "Imported {} material(s), {} unit(s)",
                            report.books, report.units
                        ),
                    },
                    reload: true,
                    review_dirty: true,
                    catalog_dirty: true,
                    search_dirty: true,
                })
            },
        );
    }

    pub(crate) fn export_dialog(&mut self, ctx: &egui::Context) {
        if !self.export_open {
            return;
        }

        let mut open = true;
        let mut choose = false;
        let mut reveal_last = false;
        let mut run = false;
        let mut cancel = false;
        let books: Vec<(String, String)> = self
            .books
            .iter()
            .map(|book| (book.slug.clone(), book.title.clone()))
            .collect();
        let mut subjects: Vec<String> = self
            .books
            .iter()
            .map(|book| book.subject.clone())
            .filter(|subject| !subject.trim().is_empty())
            .collect();
        subjects.sort_by_key(|subject| subject.to_lowercase());
        subjects.dedup();
        let mut grades: Vec<u8> = self
            .books
            .iter()
            .filter(|book| {
                self.export_subject
                    .as_deref()
                    .is_none_or(|subject| book.subject == subject)
            })
            .flat_map(|book| book.effective_grades())
            .collect();
        grades.sort_unstable();
        grades.dedup();

        let scope_before = (
            self.export_book.clone(),
            self.export_subject.clone(),
            self.export_grade,
        );

        let lang = self.ui_language;
        widgets::dialog(
            ctx,
            "export-bundle-modal",
            t(lang, "Paket exportieren", "Export bundle"),
            theme::DIALOG_WIDE,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Exportiert einen portablen Ordner (Manifest, book.json, Passagen mit Quellenverweisen, Tags sowie optional Bilder, Vektoren und Quelldateien). Ideal für KI-Assistenten.",
                        "Exports a portable folder (manifest, book.json, units with citations, tags, and optional images/vectors/sources). Works standalone or with AI agents.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(theme::SPACE_MD);

                egui::Grid::new("export-grid")
                    .num_columns(2)
                    .spacing([theme::SPACE_MD, theme::SPACE_SM])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(t(lang, "Speichern in", "Save in"))
                                .size(theme::FONT_CAPTION)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.horizontal(|ui| {
                            let label = self
                                .export_dir
                                .as_ref()
                                .map(|path| short_path(path))
                                .unwrap_or_else(|| {
                                    t(lang, "Ordner wählen…", "Choose folder…").to_string()
                                });
                            if widgets::secondary_button(ui, label)
                                .on_hover_text(
                                    self.export_dir
                                        .as_ref()
                                        .map(|p| p.display().to_string())
                                        .unwrap_or_else(|| {
                                            t(lang, "Zielordner wählen", "Pick destination folder")
                                                .to_string()
                                        }),
                                )
                                .clicked()
                            {
                                choose = true;
                            }
                            if self.last_export_dir.is_some()
                                && widgets::ghost_button(
                                    ui,
                                    t(lang, "Letzten öffnen", "Open last"),
                                )
                                .clicked()
                            {
                                reveal_last = true;
                            }
                        });
                        ui.end_row();

                        ui.label(
                            RichText::new(t(lang, "Ordnername", "Folder name"))
                                .size(theme::FONT_CAPTION)
                                .color(theme::TEXT_MUTED),
                        );
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut self.export_name)
                                    .hint_text(t(
                                        lang,
                                        "leer lassen, um direkt in den gewählten Ordner zu exportieren",
                                        "leave blank to export directly into chosen folder",
                                    ))
                                    .desired_width(f32::INFINITY),
                            )
                            .changed()
                        {
                            self.export_name_custom = true;
                        }
                        ui.end_row();
                    });

                let preview_target = self
                    .export_dir
                    .as_deref()
                    .map(|base| resolve_export_path(base, &self.export_name));
                if let Some(target) = &preview_target {
                    ui.add_space(theme::SPACE_XS);
                    ui.label(
                        RichText::new(format!(
                            "{}: {}",
                            t(lang, "Zielpfad", "Output path"),
                            target.display()
                        ))
                        .monospace()
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                    );
                }

                ui.add_space(theme::SPACE_SM);
                let all_materials = t(lang, "Alle Materialien", "All materials");
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Material").size(theme::FONT_SMALL));
                    let selected_book_label = self
                        .export_book
                        .as_deref()
                        .map(|slug| {
                            books
                                .iter()
                                .find(|(s, _)| s == slug)
                                .map(|(s, title)| format!("{title} ({s})"))
                                .unwrap_or_else(|| slug.to_string())
                        })
                        .unwrap_or_else(|| all_materials.to_string());
                    egui::ComboBox::from_id_salt("export-book")
                        .selected_text(widgets::truncate(&selected_book_label, 42))
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.export_book.is_none(), all_materials)
                                .clicked()
                            {
                                self.export_book = None;
                            }
                            for (slug, title) in &books {
                                if ui
                                    .selectable_label(
                                        self.export_book.as_deref() == Some(slug),
                                        format!("{title} ({slug})"),
                                    )
                                    .clicked()
                                {
                                    self.export_book = Some(slug.clone());
                                    self.export_subject = None;
                                    self.export_grade = None;
                                }
                            }
                        });
                });

                let all_subjects = t(lang, "Alle Fächer", "All subjects");
                let all_grades = t(lang, "Alle Klassen", "All grades");
                ui.add_space(theme::SPACE_XS);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(lang, "Kategorie", "Category")).size(theme::FONT_SMALL),
                    );
                    egui::ComboBox::from_id_salt("export-subject")
                        .selected_text(self.export_subject.as_deref().unwrap_or(all_subjects))
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.export_subject.is_none(), all_subjects)
                                .clicked()
                            {
                                self.export_subject = None;
                                self.export_grade = None;
                                self.export_book = None;
                            }
                            for subject in &subjects {
                                if ui
                                    .selectable_label(
                                        self.export_subject.as_deref() == Some(subject),
                                        subject,
                                    )
                                    .clicked()
                                {
                                    self.export_subject = Some(subject.clone());
                                    self.export_grade = None;
                                    self.export_book = None;
                                }
                            }
                        });
                    egui::ComboBox::from_id_salt("export-grade")
                        .selected_text(
                            self.export_grade
                                .map(|grade| i18n::grade_label(lang, grade))
                                .unwrap_or_else(|| all_grades.to_string()),
                        )
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.export_grade.is_none(), all_grades)
                                .clicked()
                            {
                                self.export_grade = None;
                                self.export_book = None;
                            }
                            for grade in &grades {
                                if ui
                                    .selectable_label(
                                        self.export_grade == Some(*grade),
                                        i18n::grade_label(lang, *grade),
                                    )
                                    .clicked()
                                {
                                    self.export_grade = Some(*grade);
                                    self.export_book = None;
                                }
                            }
                        });
                });
                ui.label(
                    RichText::new(t(
                        lang,
                        "Eine Kategorie exportiert nur ihre Materialien. Ein gewähltes Material überschreibt die Kategorie.",
                        "A category exports only its materials. A selected material overrides the category.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_SOFT),
                );

                ui.add_space(theme::SPACE_XS);
                egui::CollapsingHeader::new(
                    RichText::new(t(
                        lang,
                        "Erweiterte Exportoptionen",
                        "Advanced export options",
                    ))
                    .size(theme::FONT_SMALL)
                    .color(theme::TEXT_SOFT),
                )
                .id_salt("export-advanced")
                .default_open(false)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(t(lang, "Zielsystem", "Harness")).size(theme::FONT_SMALL),
                        );
                        egui::ComboBox::from_id_salt("export-target")
                            .selected_text(match self.export_target {
                                1 => "opencode",
                                2 => "Claude Desktop",
                                _ => t(lang, "allgemein", "generic"),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.export_target,
                                    0,
                                    t(lang, "allgemein", "generic"),
                                );
                                ui.selectable_value(&mut self.export_target, 1, "opencode");
                                ui.selectable_value(&mut self.export_target, 2, "Claude Desktop");
                            });
                    });

                    ui.add_space(theme::SPACE_SM);
                    ui.checkbox(
                        &mut self.export_exclude_ai,
                        t(
                            lang,
                            "KI-Bildtexte und Zusammenfassungen ausschließen",
                            "Exclude AI captions and summaries",
                        ),
                    );
                    ui.checkbox(
                        &mut self.export_images,
                        t(
                            lang,
                            "Seitenbilder und Abbildungen einschließen",
                            "Include page images and figure crops",
                        ),
                    );
                    ui.checkbox(
                        &mut self.export_embeddings,
                        t(
                            lang,
                            "Gespeicherte Vektoren einschließen",
                            "Include stored vectors",
                        ),
                    );
                    ui.checkbox(
                        &mut self.export_source,
                        t(
                            lang,
                            "Originaldateien (PDF/Office) einschließen",
                            "Include original source files",
                        ),
                    );
                });

                let folder_conflict = preview_target
                    .as_ref()
                    .is_some_and(|target| target.exists() && is_non_empty_dir(target));
                if self.export_dir.is_none() {
                    ui.add_space(theme::SPACE_XS);
                    ui.label(
                        RichText::new(t(
                            lang,
                            "Bitte zuerst einen Zielordner wählen.",
                            "Choose a destination folder first.",
                        ))
                        .size(theme::FONT_CAPTION)
                        .color(theme::AMBER),
                    );
                } else if folder_conflict {
                    ui.add_space(theme::SPACE_XS);
                    ui.label(
                        RichText::new(t(
                            lang,
                            "Dieser Ordner enthält bereits Dateien – bitte einen anderen Ordnernamen wählen.",
                            "That folder already contains files — change the folder name to avoid overwriting.",
                        ))
                        .size(theme::FONT_CAPTION)
                        .color(theme::AMBER),
                    );
                }

                widgets::modal_actions(ui, |ui| {
                    let ready = self.export_dir.is_some() && !folder_conflict;
                    if ui
                        .add_enabled_ui(ready, |ui| {
                            widgets::primary_button(ui, t(lang, "Exportieren", "Export"))
                        })
                        .inner
                        .clicked()
                    {
                        run = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if !self.export_name_custom
            && scope_before
                != (
                    self.export_book.clone(),
                    self.export_subject.clone(),
                    self.export_grade,
                )
        {
            self.export_name = suggested_bundle_name(
                self.export_book.as_deref(),
                self.export_subject.as_deref(),
                self.export_grade,
                &today_iso_date(),
            );
        }

        if cancel {
            open = false;
        }
        if reveal_last && let Some(dir) = &self.last_export_dir {
            reveal(dir);
        }
        if choose
            && let Some(folder) = rfd::FileDialog::new()
                .set_title("Choose destination folder for the bundle")
                .pick_folder()
        {
            self.export_dir = Some(folder);
        }
        if open && run {
            if let Some(base) = self.export_dir.clone() {
                let target = resolve_export_path(&base, &self.export_name);
                if target.exists() && is_non_empty_dir(&target) {
                    self.set_toast(
                        t(
                            lang,
                            "Exportordner existiert bereits und ist nicht leer; wähle einen neuen Ordnernamen",
                            "Export folder already exists and is not empty; pick a new folder name",
                        ),
                        true,
                    );
                } else {
                    self.start_export(target);
                    open = false;
                }
            } else {
                self.set_toast(
                    t(
                        lang,
                        "Bitte wähle zuerst einen Zielordner",
                        "Choose a destination folder first",
                    ),
                    true,
                );
            }
        }
        self.export_open = open;
    }

    fn start_export(&mut self, dir: PathBuf) {
        let mut options = ExportOptions::new(dir.clone());
        options.book = self.export_book.clone();
        options.subject = self.export_subject.clone();
        options.grade = self.export_grade;
        options.exclude_ai = self.export_exclude_ai;
        options.include_images = self.export_images;
        options.include_embeddings = self.export_embeddings;
        options.include_source = self.export_source;
        options.target = match self.export_target {
            1 => ExportTarget::Opencode,
            2 => ExportTarget::ClaudeDesktop,
            _ => ExportTarget::Generic,
        };

        let vault = self.vault.clone();
        let db = self.vault.db_path();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = Store::open(&db).and_then(|store| {
                lore_core::export(&vault, &store, &options)
                    .map_err(|error| lore_core::CoreError::msg(error.to_string()))
            });
            let (message, ok, out_dir) = match result {
                Ok(report) => {
                    let parent = report.manifest.parent().map(Path::to_path_buf);
                    let display = parent
                        .as_deref()
                        .map(|path| path.display().to_string())
                        .unwrap_or_else(|| dir.display().to_string());
                    (
                        format!(
                            "Exported {} books, {} units to {}",
                            report.books, report.units, display
                        ),
                        true,
                        parent.or(Some(dir)),
                    )
                }
                Err(error) => (format!("Export failed: {error}"), false, None),
            };
            let _ = tx.send(UiEvent::ExportDone {
                message,
                ok,
                dir: out_dir,
            });
        });
    }

    fn import_confirm_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let Some((bundle_dir, manifest, collisions)) = self.import_confirm.take() else {
            return;
        };

        let mut open = true;
        let mut overwrite = false;
        let mut cancel = false;

        widgets::dialog(
            ctx,
            "import-confirm-modal",
            t(
                lang,
                "Vorhandene Materialien überschreiben?",
                "Overwrite existing materials?",
            ),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "Dieses Paket enthält {}, und {} davon existieren bereits im aktuellen Tresor:",
                            i18n::count_materials(lang, manifest.books),
                            collisions.len()
                        ),
                        i18n::UiLanguage::En => format!(
                            "This bundle contains {} material(s), and {} already exist in the current vault:",
                            manifest.books,
                            collisions.len()
                        ),
                    })
                    .size(theme::FONT_BODY),
                );
                ui.add_space(theme::SPACE_XS);
                for slug in collisions.iter().take(6) {
                    ui.label(
                        RichText::new(format!("• {slug}"))
                            .monospace()
                            .size(theme::FONT_CAPTION)
                            .color(theme::TEXT_MUTED),
                    );
                }
                if collisions.len() > 6 {
                    ui.label(
                        RichText::new(match lang {
                            i18n::UiLanguage::De => {
                                format!("… und {} weitere", collisions.len() - 6)
                            }
                            i18n::UiLanguage::En => format!("… and {} more", collisions.len() - 6),
                        })
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_SOFT),
                    );
                }
                ui.add_space(theme::SPACE_SM);
                ui.label(
                    RichText::new(t(
                        lang,
                        "Beim Fortfahren werden diese Materialordner durch das Paket ersetzt und der Such-Cache neu aufgebaut.",
                        "Continuing replaces those material folders from the bundle and rebuilds the search cache.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if widgets::danger_button(
                        ui,
                        t(lang, "Überschreiben & importieren", "Overwrite & import"),
                    )
                    .clicked()
                    {
                        overwrite = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if overwrite {
            self.start_import_bundle(bundle_dir, true, manifest.books);
        } else if open && !cancel {
            self.import_confirm = Some((bundle_dir, manifest, collisions));
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let Some(id) = self.confirm_delete else {
            return;
        };
        let Some(book) = self.books.iter().find(|book| book.id == id).cloned() else {
            self.confirm_delete = None;
            return;
        };

        let mut open = true;
        let mut confirmed = false;
        let mut cancel = false;

        widgets::dialog(
            ctx,
            "confirm-remove-material",
            t(lang, "Material entfernen", "Remove material"),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => {
                            format!("„{}“ aus dem Tresor entfernen?", book.title)
                        }
                        i18n::UiLanguage::En => format!("Remove “{}” from the vault?", book.title),
                    })
                    .size(theme::FONT_BODY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(t(
                        lang,
                        "Dadurch werden die extrahierten Dateien und der Suchindex für dieses Material gelöscht. Deine Originaldatei außerhalb des Tresors bleibt unberührt.",
                        "This deletes the extracted files and the search index for this material. The original file outside the vault is untouched.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if widgets::danger_button(ui, t(lang, "Entfernen", "Remove")).clicked() {
                        confirmed = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if confirmed {
            self.delete_book(id);
            self.confirm_delete = None;
        } else if cancel || !open {
            self.confirm_delete = None;
        }
    }

    fn confirm_model_delete_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let Some(id) = self.confirm_model_delete.clone() else {
            return;
        };
        let Some(spec) = lore_core::models::by_id(&id) else {
            self.confirm_model_delete = None;
            return;
        };
        let bytes = spec.disk_bytes(&self.models_dir);

        let mut open = true;
        let mut confirmed = false;
        let mut cancel = false;

        widgets::dialog(
            ctx,
            "confirm-delete-model",
            t(lang, "Modell löschen", "Delete model"),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => {
                            format!("„{}“ vom Datenträger löschen?", spec.label)
                        }
                        i18n::UiLanguage::En => format!("Delete “{}” from disk?", spec.label),
                    })
                    .size(theme::FONT_BODY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "Dadurch werden {} frei. Du kannst es hier jederzeit erneut herunterladen.",
                            lore_core::models::human_bytes(bytes)
                        ),
                        i18n::UiLanguage::En => format!(
                            "This frees {}. Download it again from this screen whenever you need it.",
                            lore_core::models::human_bytes(bytes)
                        ),
                    })
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if widgets::danger_button(ui, t(lang, "Löschen", "Delete")).clicked() {
                        confirmed = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if confirmed {
            if self.downloads.contains_key(&spec.id) {
                self.set_toast(
                    t(
                        lang,
                        "Brich den Download vor dem Löschen ab",
                        "Cancel the download before deleting it",
                    ),
                    true,
                );
                self.confirm_model_delete = None;
                return;
            }

            if self.jobs.iter().any(|job| job.state == JobState::Running) {
                self.set_toast(
                    t(
                        lang,
                        "Bitte warte auf laufende Aufträge, bevor du Modelle löschst",
                        "Wait for running jobs before deleting models",
                    ),
                    true,
                );
                self.confirm_model_delete = None;
                return;
            }
            if self.deleting_models.insert(spec.id.clone()) {
                self.search.clear_results();
                match self.search_worker.delete_model(
                    spec.id.clone(),
                    self.models_dir.clone(),
                    bytes,
                ) {
                    Ok(()) => self.set_toast(
                        match lang {
                            i18n::UiLanguage::De => format!(
                                "Lösche {} · warte auf Beendigung aktiver Suchen",
                                spec.label
                            ),
                            i18n::UiLanguage::En => format!(
                                "Deleting {} · waiting for any active search to finish",
                                spec.label
                            ),
                        },
                        false,
                    ),
                    Err(error) => {
                        self.deleting_models.remove(&spec.id);
                        self.set_toast(error, true);
                    }
                }
            }
            self.confirm_model_delete = None;
        } else if cancel || !open {
            self.confirm_model_delete = None;
        }
    }

    fn confirm_runtime_delete_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let Some(id) = self.confirm_runtime_delete.clone() else {
            return;
        };
        let Some(spec) = lore_core::runtime::by_id(&id) else {
            self.confirm_runtime_delete = None;
            return;
        };
        let bytes = lore_core::runtime::disk_bytes(spec);

        let mut open = true;
        let mut confirmed = false;
        let mut cancel = false;

        widgets::dialog(
            ctx,
            "confirm-delete-runtime",
            t(
                lang,
                "llama.cpp-Runtime löschen",
                "Delete llama.cpp runtime",
            ),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => {
                            format!("„{}“ vom Datenträger löschen?", spec.label)
                        }
                        i18n::UiLanguage::En => format!("Delete “{}” from disk?", spec.label),
                    })
                    .size(theme::FONT_BODY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "Dadurch werden {} frei. Semantische Suche und Hilfsmodelle sind erst wieder verfügbar, wenn eine Runtime installiert ist.",
                            models::human_bytes(bytes)
                        ),
                        i18n::UiLanguage::En => format!(
                            "This frees {}. Semantic search and helper models stay unavailable until a runtime is installed again.",
                            models::human_bytes(bytes)
                        ),
                    })
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if widgets::danger_button(ui, t(lang, "Löschen", "Delete")).clicked() {
                        confirmed = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if confirmed {
            self.delete_runtime(spec);
            self.confirm_runtime_delete = None;
        } else if cancel || !open {
            self.confirm_runtime_delete = None;
        }
    }

    /// Explain why a model operation needs llama.cpp and offer the one-click
    /// install instead of a toast that points at a script.
    fn runtime_prompt_dialog(&mut self, ctx: &egui::Context) {
        if !self.runtime_prompt {
            return;
        }
        if !lore_core::runtime::supported() {
            self.runtime_prompt = false;
            return;
        }
        let lang = self.ui_language;
        if lore_core::runtime::resolve(&self.machine).is_some() {
            self.runtime_prompt = false;
            return;
        }

        let recommended = lore_core::runtime::recommended(&self.machine);
        let bytes = recommended.total_bytes();
        let downloading = self.runtime_downloads.contains_key(&recommended.id);
        let mut open = true;
        let mut install = false;
        let mut models = false;
        let mut cancel = false;

        widgets::dialog(
            ctx,
            "runtime-missing",
            t(lang, "llama.cpp installieren", "Install llama.cpp"),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(t(
                        lang,
                        "Semantische Suche, Reranking und die Hilfsmodelle laufen über llama.cpp. Lore kann die passende Runtime einmalig herunterladen und prüfen; danach ist keine manuelle Installation mehr nötig.",
                        "Semantic search, reranking and helper models run through llama.cpp. Lore can download and verify the matching runtime once; no manual installation is needed afterwards.",
                    ))
                    .size(theme::FONT_BODY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        recommended.label,
                        models::human_bytes(bytes)
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                widgets::modal_actions(ui, |ui| {
                    if !downloading
                        && widgets::primary_button(
                            ui,
                            format!(
                                "{} · {}",
                                t(lang, "Installieren", "Install"),
                                models::human_bytes(bytes)
                            ),
                        )
                        .clicked()
                    {
                        install = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Modelle öffnen", "Open Models"))
                        .clicked()
                    {
                        models = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if install {
            self.start_runtime_download(recommended);
            self.runtime_prompt = false;
            self.settings_section = SettingsSection::Models;
            self.navigate(Screen::Settings);
        } else if models {
            self.runtime_prompt = false;
            self.settings_section = SettingsSection::Models;
            self.navigate(Screen::Settings);
        } else if cancel || !open {
            self.runtime_prompt = false;
        }
    }

    fn confirm_orphan_cleanup_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm_orphan_cleanup {
            return;
        }
        let orphans = lore_core::models::orphan_files(&self.models_dir);
        if orphans.is_empty() {
            self.confirm_orphan_cleanup = false;
            return;
        }
        let bytes: u64 = orphans.iter().map(|(_, bytes)| *bytes).sum();

        let mut open = true;
        let mut confirmed = false;
        let mut cancel = false;

        let lang = self.ui_language;
        widgets::dialog(
            ctx,
            "confirm-orphan-cleanup",
            t(
                lang,
                "Ungenutzte Modelldateien entfernen",
                "Remove unused model files",
            ),
            theme::DIALOG_COMPACT,
            false,
            &mut open,
            |ui| {
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "{} nicht mehr vom Katalog genutzte Datei(en) löschen?",
                            orphans.len()
                        ),
                        i18n::UiLanguage::En => format!(
                            "Delete {} file(s) that no Lore catalog entry uses?",
                            orphans.len()
                        ),
                    })
                    .size(theme::FONT_BODY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(match lang {
                        i18n::UiLanguage::De => format!(
                            "Dadurch werden {} frei. Es handelt sich um Reste älterer Downloads oder manuell abgelegter Dateien.",
                            lore_core::models::human_bytes(bytes)
                        ),
                        i18n::UiLanguage::En => format!(
                            "This frees {}. These are leftovers from older downloads or models added by hand; Lore will not use them.",
                            lore_core::models::human_bytes(bytes)
                        ),
                    })
                    .size(theme::FONT_CAPTION)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(6.0);
                for (path, size) in orphans.iter().take(8) {
                    let name = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("file");
                    ui.label(
                        RichText::new(format!(
                            "{}  {}",
                            name,
                            lore_core::models::human_bytes(*size)
                        ))
                        .monospace()
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                    );
                }
                if orphans.len() > 8 {
                    ui.label(
                        RichText::new(match lang {
                            i18n::UiLanguage::De => format!("… und {} weitere", orphans.len() - 8),
                            i18n::UiLanguage::En => format!("…and {} more", orphans.len() - 8),
                        })
                        .size(theme::FONT_MICRO)
                        .color(theme::TEXT_SOFT),
                    );
                }
                ui.add_space(6.0);
                widgets::modal_actions(ui, |ui| {
                    if widgets::danger_button(ui, t(lang, "Dateien löschen", "Delete files"))
                        .clicked()
                    {
                        confirmed = true;
                    }
                    if widgets::secondary_button(ui, t(lang, "Abbrechen", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            },
        );

        if confirmed {
            let mut freed = 0u64;
            let mut failures = 0usize;
            for (path, size) in &orphans {
                match std::fs::remove_file(path) {
                    Ok(()) => freed += size,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => failures += 1,
                }
            }
            self.confirm_orphan_cleanup = false;
            if failures == 0 {
                self.set_toast(
                    match lang {
                        i18n::UiLanguage::De => format!(
                            "Ungenutzte Modelldateien entfernt · {} freigegeben",
                            lore_core::models::human_bytes(freed)
                        ),
                        i18n::UiLanguage::En => format!(
                            "Removed unused model files · {} freed",
                            lore_core::models::human_bytes(freed)
                        ),
                    },
                    false,
                );
            } else {
                self.set_toast(
                    match lang {
                        i18n::UiLanguage::De => format!(
                            "{} von {} Dateien entfernt · {} freigegeben",
                            orphans.len() - failures,
                            orphans.len(),
                            lore_core::models::human_bytes(freed)
                        ),
                        i18n::UiLanguage::En => format!(
                            "Removed {} of {} files · {} freed",
                            orphans.len() - failures,
                            orphans.len(),
                            lore_core::models::human_bytes(freed)
                        ),
                    },
                    true,
                );
            }
        } else if cancel || !open {
            self.confirm_orphan_cleanup = false;
        }
    }

    fn finish_model_delete(
        &mut self,
        spec: &lore_core::ModelSpec,
        bytes: u64,
        result: Result<(), String>,
    ) {
        match result {
            Ok(()) => {
                self.downloads.remove(&spec.id);
                self.select_after_download.remove(&spec.id);

                let was_selected = models::selected(&self.vault_config, spec.role) == spec.id;
                let alternative = if was_selected {
                    models::catalog()
                        .iter()
                        .filter(|candidate| {
                            candidate.role == spec.role
                                && candidate.id != spec.id
                                && !self.deleting_models.contains(&candidate.id)
                                && candidate.installed(&self.models_dir)
                        })
                        .min_by_key(|candidate| candidate.memory_mb.typical_total)
                } else {
                    None
                };

                let lang = self.ui_language;
                let message = match alternative {
                    Some(pick) => {
                        self.apply_selection(pick);
                        let _ = self.vault_config.save(&self.vault.config_path());
                        self.reset_model_servers();
                        match lang {
                            i18n::UiLanguage::De => format!(
                                "{} gelöscht · {} freigegeben · {} ausgewählt",
                                spec.label,
                                lore_core::models::human_bytes(bytes),
                                pick.label
                            ),
                            i18n::UiLanguage::En => format!(
                                "Deleted {} · {} freed · {} selected",
                                spec.label,
                                lore_core::models::human_bytes(bytes),
                                pick.label
                            ),
                        }
                    }
                    None if was_selected => match lang {
                        i18n::UiLanguage::De => format!(
                            "{} gelöscht · {} freigegeben · anderes Modell wählen",
                            spec.label,
                            lore_core::models::human_bytes(bytes)
                        ),
                        i18n::UiLanguage::En => format!(
                            "Deleted {} · {} freed · select another model",
                            spec.label,
                            lore_core::models::human_bytes(bytes)
                        ),
                    },
                    None => match lang {
                        i18n::UiLanguage::De => format!(
                            "{} gelöscht · {} freigegeben",
                            spec.label,
                            lore_core::models::human_bytes(bytes)
                        ),
                        i18n::UiLanguage::En => format!(
                            "Deleted {} · {} freed",
                            spec.label,
                            lore_core::models::human_bytes(bytes)
                        ),
                    },
                };
                self.set_toast(message, false);
            }
            Err(error) => self.set_toast(
                match self.ui_language {
                    i18n::UiLanguage::De => {
                        format!("{} konnte nicht gelöscht werden: {error}", spec.label)
                    }
                    i18n::UiLanguage::En => format!("Could not delete {}: {error}", spec.label),
                },
                true,
            ),
        }
    }

    fn draw_toast(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);

        if let Some(toast) = &mut self.toast
            && toast.expires_at == f64::MAX
        {
            toast.expires_at = now + 4.5;
        }

        let Some(toast) = &self.toast else {
            return;
        };
        if now > toast.expires_at {
            self.toast = None;
            return;
        }

        let (fill, border, text) = if toast.error {
            (
                Color32::from_rgb(0x2a, 0x16, 0x16),
                Color32::from_rgb(0x7a, 0x2a, 0x2a),
                Color32::from_rgb(0xff, 0xd7, 0xd7),
            )
        } else {
            (theme::PANEL, theme::BORDER, theme::TEXT)
        };

        let message = toast.text.clone();

        egui::Area::new(egui::Id::new("lore-toast"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -42.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0_f32, border))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.label(RichText::new(message).size(theme::FONT_CAPTION).color(text));
                    });
            });

        ctx.request_repaint_after(Duration::from_millis(200));
    }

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

        self.render_top_bar(ctx);
        self.status_bar(ctx);
        self.dispatch(ctx);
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
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [11.0 / 255.0, 13.0 / 255.0, 18.0 / 255.0, 1.0]
    }
}

fn collect_folder_sources(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > 8 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                walk(&path, depth + 1, out);
            } else if lore_core::SourceFormat::from_path(&path).is_ok() {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, 0, &mut out);
    out
}

fn default_upload_title(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Untitled")
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_page_range(value: &str) -> Result<Option<(u32, u32)>, String> {
    let value = value.trim().to_lowercase().replace(['–', '—', '−'], "-");
    let value = value.trim();
    if value.is_empty()
        || matches!(
            value,
            "*" | "all" | "all pages" | "all-pages" | "alle" | "alle seiten" | "everything"
        )
    {
        return Ok(None);
    }
    let value = ["pages", "page", "seiten", "seite", "p."]
        .iter()
        .find_map(|prefix| value.strip_prefix(prefix))
        .unwrap_or(value)
        .trim();
    if value.is_empty() {
        return Ok(None);
    }
    let (first, last) = match value.split_once('-') {
        Some((first, last)) => {
            let first = first
                .trim()
                .parse::<u32>()
                .map_err(|_| "Pages must look like 1-24".to_string())?;
            let last = last
                .trim()
                .parse::<u32>()
                .map_err(|_| "Pages must look like 1-24".to_string())?;
            (first, last)
        }
        None => {
            let page = value
                .parse::<u32>()
                .map_err(|_| "Pages must look like 1-24".to_string())?;
            (page, page)
        }
    };
    if first == 0 || last < first {
        return Err("Pages must look like 1-24".to_string());
    }
    Ok(Some((first, last)))
}

pub(crate) fn mod_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    }
}

pub(crate) fn parse_book_pages(text: &str) -> Vec<(u32, String)> {
    let mut pages = Vec::new();
    let mut current: Option<(u32, String)> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        let marker = trimmed
            .strip_prefix(lore_core::chunk::PAGE_MARKER_PREFIX)
            .and_then(|rest| rest.strip_suffix(lore_core::chunk::PAGE_MARKER_SUFFIX));
        if let Some(number) = marker.and_then(|number| number.trim().parse::<u32>().ok()) {
            if let Some((page, body)) = current.take() {
                pages.push((page, body.trim().to_string()));
            }
            current = Some((number, String::new()));
        } else if let Some((_, body)) = current.as_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some((page, body)) = current {
        pages.push((page, body.trim().to_string()));
    }
    pages
}

pub(crate) fn read_printed_pages(book_dir: &Path) -> lore_core::Result<HashMap<u32, String>> {
    let path = book_dir.join("meta.json");
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let text = std::fs::read_to_string(path)?;
    let meta = serde_json::from_str::<serde_json::Value>(&text)?;
    let mut printed = HashMap::new();
    if let Some(labels) = meta.get("page_labels").and_then(|value| value.as_array()) {
        for label in labels {
            let Some(page) = label.get("page").and_then(|value| value.as_u64()) else {
                continue;
            };
            let Some(number) = label.get("printed_page").and_then(|value| value.as_str()) else {
                continue;
            };
            printed.insert(page as u32, number.to_string());
        }
    }
    Ok(printed)
}

pub(crate) fn plural(count: usize, singular: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {singular}s")
    }
}

pub(crate) fn probe_summary(sidecar: &Sidecar) -> Option<String> {
    match sidecar.probe() {
        Ok(probe) => {
            let languages: Vec<&str> = probe
                .ocr_languages
                .iter()
                .map(String::as_str)
                .filter(|lang| *lang != "osd")
                .collect();
            let ocr = if !probe.ocr {
                "not installed".to_string()
            } else if languages.contains(&"deu") {
                format!("ready ({})", languages.join(", "))
            } else {
                "ready, German pack missing".to_string()
            };
            Some(format!(
                "Python {} · PyMuPDF {} · OCR {}",
                probe.python,
                probe.pymupdf.unwrap_or_else(|| "missing".to_string()),
                ocr
            ))
        }
        Err(error) => Some(format!("probe failed: {error}")),
    }
}

pub(crate) fn short_path(path: &Path) -> String {
    let mut parts: Vec<String> = path
        .components()
        .rev()
        .take(2)
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect();
    parts.reverse();
    parts.join("/")
}

fn load_brand_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let bytes = include_bytes!("../assets/lore.png");
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let rgba = decoded.to_rgba8();
    let (w, h) = rgba.dimensions();
    let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
    Some(ctx.load_texture("lore-brand-icon", image, egui::TextureOptions::LINEAR))
}

fn today_iso_date() -> String {
    lore_core::model::now().chars().take(10).collect()
}

pub(crate) fn sanitize_folder_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .trim_matches('.')
        .chars()
        .map(|ch| match ch {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            ch if ch.is_control() => '-',
            other => other,
        })
        .collect();
    cleaned.trim().trim_matches('.').to_string()
}

pub(crate) fn suggested_bundle_name(
    book: Option<&str>,
    subject: Option<&str>,
    grade: Option<u8>,
    date: &str,
) -> String {
    let scope = if let Some(slug) = book.filter(|s| !s.trim().is_empty()) {
        lore_core::vault::slugify(slug)
    } else if let Some(subject) = subject.filter(|s| !s.trim().is_empty()) {
        let base = lore_core::vault::slugify(subject);
        match grade {
            Some(g) => format!("{base}-grade-{g}"),
            None => base,
        }
    } else {
        "vault".to_string()
    };
    if date.trim().is_empty() {
        format!("lore-bundle-{scope}")
    } else {
        format!("lore-bundle-{scope}-{date}")
    }
}

pub(crate) fn resolve_export_path(base: &Path, folder_name: &str) -> PathBuf {
    let clean = sanitize_folder_name(folder_name);
    if clean.is_empty() {
        base.to_path_buf()
    } else {
        base.join(clean)
    }
}

fn is_non_empty_dir(path: &Path) -> bool {
    std::fs::read_dir(path)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false)
}

#[cfg(test)]
pub(crate) fn numbered_batch_title(
    base: Option<&str>,
    index: usize,
    total: usize,
) -> Option<String> {
    let trimmed = base.map(str::trim).filter(|s| !s.is_empty())?;
    if total > 1 {
        Some(format!("{trimmed} ({})", index + 1))
    } else {
        Some(trimmed.to_string())
    }
}

fn inspect_bundle_collisions(
    bundle_dir: &Path,
    vault: &Vault,
) -> std::result::Result<(lore_core::Manifest, Vec<String>), String> {
    let manifest_path = bundle_dir.join("manifest.json");
    let text = std::fs::read_to_string(&manifest_path).map_err(|error| {
        format!(
            "Not a Lore bundle (missing manifest.json in {}): {error}",
            bundle_dir.display()
        )
    })?;
    let manifest: lore_core::Manifest = serde_json::from_str(&text)
        .map_err(|error| format!("Invalid bundle manifest.json: {error}"))?;
    if !(1..=lore_core::BUNDLE_SCHEMA_VERSION).contains(&manifest.schema_version)
        || manifest.bundle_type != "lore-vault-bundle"
    {
        return Err(format!(
            "Unsupported bundle schema/type: v{} ({})",
            manifest.schema_version, manifest.bundle_type
        ));
    }
    let books_dir = bundle_dir.join("books");
    let mut collisions = Vec::new();
    if let Ok(entries) = std::fs::read_dir(books_dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let slug = entry.file_name().to_string_lossy().to_string();
                if !slug.is_empty() && vault.book_dir(&slug).exists() {
                    collisions.push(slug);
                }
            }
        }
    }
    collisions.sort();
    Ok((manifest, collisions))
}

/// Open a file (for example the vault's `source.pdf`) in the operating
/// system's default application. Used by the search hit’s “PDF öffnen” /
/// “Datei öffnen” button; the path is always resolved inside the vault.
pub(crate) fn open_file(path: &Path) -> std::result::Result<(), String> {
    if !path.is_file() {
        return Err(format!("File not found: {}", path.display()));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let path = normalize_windows_path(path);
        let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let target: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (result as usize) <= 32 {
            return Err(format!(
                "Could not open {} with the default application",
                path.display()
            ));
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("Could not open {}: {error}", path.display()))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("Could not open {}: {error}", path.display()))
    }
}

pub(crate) fn reveal(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let path = normalize_windows_path(path);
        let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let target: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (result as usize) <= 32 {
            // No handler for this file type; fall back to showing it in Explorer.
            let _ = std::process::Command::new("explorer").arg(&path).spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// Explorer treats `/` in arguments as switches, so forward-slash paths (such as
/// figure paths stored in vault JSON) must be normalised to backslashes first.
#[cfg(target_os = "windows")]
fn normalize_windows_path(path: &Path) -> PathBuf {
    use std::path::Component;

    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    absolute
        .components()
        .filter(|component| !matches!(component, Component::CurDir))
        .collect()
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
            |s| s.rerank = true,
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
