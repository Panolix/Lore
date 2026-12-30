//! Versioned model catalog and downloader.
//!
//! The catalog is data, not code: `assets/models.json` ships with Lore and can
//! be replaced without a rebuild. The code understands roles and capabilities,
//! never a specific model. Every entry carries the server flags, memory budget,
//! source and revision the catalog needs to be reproducible.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::config::VaultConfig;
use crate::error::{CoreError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRole {
    Embedding,
    Reranker,
    HelperVision,
    Ocr,
}

impl ModelRole {
    pub const ALL: [ModelRole; 4] = [
        ModelRole::Embedding,
        ModelRole::Reranker,
        ModelRole::HelperVision,
        ModelRole::Ocr,
    ];

    /// Roles the current ingest/search pipeline actually loads. OCR model
    /// entries are catalog placeholders; extraction uses the Docling/Tesseract
    /// engine settings in the Extraction tab instead.
    pub const ACTIVE: [ModelRole; 3] = [
        ModelRole::Embedding,
        ModelRole::Reranker,
        ModelRole::HelperVision,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            ModelRole::Embedding => "Embedding",
            ModelRole::Reranker => "Reranking",
            ModelRole::HelperVision => "Helper and vision",
            ModelRole::Ocr => "Document OCR",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            ModelRole::Embedding => "Turns units and queries into vectors for hybrid search.",
            ModelRole::Reranker => {
                "Reorders the top search candidates before they reach a consumer."
            }
            ModelRole::HelperVision => {
                "Assistant tasks, summaries, tag re-ranking, captions, maps and OCR checks."
            }
            ModelRole::Ocr => {
                "Reserved for a future OCR backend. Ingest currently uses the Docling/Tesseract engine chosen in Settings → Extraction."
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MmprojSpec {
    pub file: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size_mb: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryUsage {
    /// Approximate weight file size in MiB.
    pub weights: u64,
    /// Weights plus KV cache, projector and runtime overhead.
    pub typical_total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Measured {
    #[serde(default)]
    pub tokens_per_s: Option<f64>,
    #[serde(default)]
    pub gold_set: Option<f64>,
}

/// Per-model llama-server flags. The router reads its defaults from these and
/// the preset writer turns them into an INI file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerSettings {
    pub ngl: u32,
    pub ctx: u32,
    pub kv: String,
    pub batch: Option<u32>,
    pub ubatch: Option<u32>,
    /// Maximum llama-server prompt-cache RAM in MiB; `0` disables the cache
    /// to avoid the rerank slot-state RSS growth reported upstream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_ram: Option<u32>,
    pub pooling: Option<String>,
    pub embedding: bool,
    pub reranking: bool,
    pub jinja: bool,
    pub parallel: Option<u32>,
    pub spec_type: Option<String>,
    pub spec_draft_n_max: Option<u32>,
    pub reasoning: Option<String>,
    pub flash_attn: Option<String>,
    pub image_min_tokens: Option<u32>,
    pub image_max_tokens: Option<u32>,
    pub query_prefix: String,
    pub document_prefix: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query_prefix_exercise: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query_prefix_solution: Option<String>,
}

impl ServerSettings {
    pub fn query_prefix_for(&self, intent: crate::query_fields::QueryIntent) -> &str {
        match intent {
            crate::query_fields::QueryIntent::Exercise => self
                .query_prefix_exercise
                .as_deref()
                .filter(|prefix| !prefix.is_empty())
                .unwrap_or(&self.query_prefix),
            crate::query_fields::QueryIntent::Solution => self
                .query_prefix_solution
                .as_deref()
                .filter(|prefix| !prefix.is_empty())
                .unwrap_or(&self.query_prefix),
            crate::query_fields::QueryIntent::General => &self.query_prefix,
        }
    }
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            ngl: 99,
            ctx: 8192,
            kv: "f16".to_string(),
            batch: None,
            ubatch: None,
            cache_ram: None,
            pooling: None,
            embedding: false,
            reranking: false,
            jinja: false,
            parallel: None,
            spec_type: None,
            spec_draft_n_max: None,
            reasoning: None,
            flash_attn: None,
            image_min_tokens: None,
            image_max_tokens: None,
            query_prefix: String::new(),
            document_prefix: String::new(),
            query_prefix_exercise: None,
            query_prefix_solution: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelSpec {
    pub id: String,
    pub role: ModelRole,
    pub label: String,
    pub repo: String,
    pub file: String,
    #[serde(default = "default_revision")]
    pub revision: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub source: String,
    pub license: String,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub size_mb: u64,
    #[serde(default)]
    pub dim: Option<u32>,
    #[serde(default)]
    pub mmproj: Option<MmprojSpec>,
    #[serde(default)]
    pub server: ServerSettings,
    pub memory_mb: MemoryUsage,
    #[serde(default)]
    pub released: String,
    #[serde(default)]
    pub reviewed: String,
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default)]
    pub measured: Option<Measured>,
    #[serde(default)]
    pub notes: String,
}

fn default_revision() -> String {
    "main".to_string()
}

fn default_status() -> String {
    "experimental".to_string()
}

impl ModelSpec {
    pub fn path(&self, models_dir: &Path) -> PathBuf {
        models_dir.join(&self.file)
    }

    pub fn mmproj_path(&self, models_dir: &Path) -> Option<PathBuf> {
        self.mmproj
            .as_ref()
            .map(|projector| models_dir.join(format!("{}--{}", self.id, projector.file)))
    }

    pub fn installed(&self, models_dir: &Path) -> bool {
        if !self.path(models_dir).is_file() {
            return false;
        }
        self.mmproj_path(models_dir)
            .map(|path| path.is_file())
            .unwrap_or(true)
    }

    pub fn total_size_mb(&self) -> u64 {
        self.size_mb + self.mmproj.as_ref().map(|spec| spec.size_mb).unwrap_or(0)
    }

    pub fn min_memory_mb(&self) -> u64 {
        self.memory_mb.typical_total
    }

    pub fn is_recommended(&self) -> bool {
        self.status == "recommended"
    }

    /// Bytes actually on disk for this model's files, including a partial
    /// download.
    pub fn disk_bytes(&self, models_dir: &Path) -> u64 {
        let mut total = 0;
        for path in std::iter::once(self.path(models_dir)).chain(self.mmproj_path(models_dir)) {
            if let Ok(meta) = std::fs::metadata(&path) {
                total += meta.len();
            }
            if let Ok(meta) = std::fs::metadata(partial_path(&path)) {
                total += meta.len();
            }
        }
        total
    }

    /// Bytes already written to `.part` files for this model.
    pub fn partial_bytes(&self, models_dir: &Path) -> u64 {
        let mut total = 0;
        for path in std::iter::once(self.path(models_dir)).chain(self.mmproj_path(models_dir)) {
            if let Ok(meta) = std::fs::metadata(partial_path(&path)) {
                total += meta.len();
            }
        }
        total
    }

    /// Delete this model's files, including a partial download. A file that is
    /// already gone is not an error.
    pub fn remove(&self, models_dir: &Path) -> std::io::Result<()> {
        for path in std::iter::once(self.path(models_dir)).chain(self.mmproj_path(models_dir)) {
            for path in [path.clone(), partial_path(&path)] {
                match std::fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }

    /// Pinned Hugging Face URL. `revision` should be a commit SHA; `main` is
    /// accepted only for a model that has not been verified locally yet.
    pub fn download_url(&self) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo, self.revision, self.file
        )
    }

    pub fn mmproj_url(&self) -> Option<String> {
        self.mmproj.as_ref().map(|projector| {
            format!(
                "https://huggingface.co/{}/resolve/{}/{}",
                self.repo, self.revision, projector.file
            )
        })
    }
}

#[derive(Debug, Deserialize)]
struct CatalogFile {
    #[allow(dead_code)]
    schema_version: u32,
    #[allow(dead_code)]
    catalog_version: String,
    models: Vec<ModelSpec>,
}

static CATALOG: OnceLock<Vec<ModelSpec>> = OnceLock::new();

pub fn catalog() -> &'static [ModelSpec] {
    CATALOG
        .get_or_init(|| {
            let text = include_str!("../assets/models.json");
            let file: CatalogFile = serde_json::from_str(text)
                .expect("the bundled models.json must be valid; run cargo test");
            file.models
        })
        .as_slice()
}

/// Total bytes for every file in the models directory, including files that
/// are no longer referenced by the catalog. Orphan weights still consume disk,
/// so the UI and CLI must count them.
pub fn directory_bytes(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .filter(|metadata| metadata.is_file())
        .map(|metadata| metadata.len())
        .sum()
}

/// Model-weight files in the models directory that no catalog entry references.
/// These still consume disk, so the Models screen offers to remove them.
pub fn orphan_files(models_dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut referenced = std::collections::HashSet::new();
    for spec in catalog() {
        let path = spec.path(models_dir);
        referenced.insert(path.clone());
        referenced.insert(partial_path(&path));
        if let Some(mmproj) = spec.mmproj_path(models_dir) {
            referenced.insert(mmproj.clone());
            referenced.insert(partial_path(&mmproj));
        }
    }

    let mut orphans = Vec::new();
    let Ok(entries) = fs::read_dir(models_dir) else {
        return orphans;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || referenced.contains(&path) {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if !name.ends_with(".gguf") && !name.ends_with(".gguf.part") {
            continue;
        }
        if let Ok(metadata) = entry.metadata() {
            orphans.push((path, metadata.len()));
        }
    }
    orphans.sort_by_key(|left| std::cmp::Reverse(left.1));
    orphans
}

/// Compact human-readable size, e.g. `2.3 GB` or `610 MB`.
pub fn human_bytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{:.0} MB", bytes as f64 / 1e6)
    } else {
        format!("{:.0} KB", bytes as f64 / 1e3)
    }
}

pub fn by_id(id: &str) -> Option<&'static ModelSpec> {
    catalog().iter().find(|spec| spec.id == id)
}

fn fits(spec: &ModelSpec, memory_mb: u64) -> bool {
    memory_mb == 0 || spec.memory_mb.typical_total <= memory_mb
}

/// The catalog's recommended model for a role, if it fits the fixed machine
/// profile. No hardware detection and no tier ladder.
pub fn recommended(role: ModelRole, memory_mb: u64) -> &'static ModelSpec {
    let candidates: Vec<&'static ModelSpec> = catalog()
        .iter()
        .filter(|spec| spec.role == role && spec.status != "deprecated")
        .collect();

    if memory_mb == 0 {
        // CPU-only fallback: smallest weights, even if slow.
        return candidates
            .iter()
            .copied()
            .min_by_key(|spec| spec.memory_mb.typical_total)
            .expect("every role has at least one model");
    }

    candidates
        .iter()
        .copied()
        .find(|spec| spec.is_recommended() && fits(spec, memory_mb))
        .or_else(|| {
            candidates
                .iter()
                .copied()
                .filter(|spec| fits(spec, memory_mb))
                .min_by_key(|spec| spec.memory_mb.typical_total)
        })
        .or_else(|| {
            candidates
                .iter()
                .copied()
                .min_by_key(|spec| spec.memory_mb.typical_total)
        })
        .expect("every role has at least one model")
}

pub fn recommended_set(memory_mb: u64) -> Vec<&'static ModelSpec> {
    ModelRole::ACTIVE
        .iter()
        .map(|role| recommended(*role, memory_mb))
        .collect()
}

/// Select the recommended model for every role and return what was chosen.
pub fn apply_recommendations(config: &mut VaultConfig, memory_mb: u64) -> Vec<&'static ModelSpec> {
    ModelRole::ALL
        .iter()
        .map(|role| {
            let spec = recommended(*role, memory_mb);
            select(config, *role, &spec.id);
            spec
        })
        .collect()
}

/// The best model for `role` that is actually on disk.
pub fn best_installed(role: ModelRole, memory_mb: u64, models_dir: &Path) -> &'static ModelSpec {
    let recommendation = recommended(role, memory_mb);
    if recommendation.installed(models_dir) {
        return recommendation;
    }

    catalog()
        .iter()
        .filter(|spec| spec.role == role && spec.installed(models_dir))
        .min_by_key(|spec| spec.memory_mb.typical_total)
        .unwrap_or(recommendation)
}

pub fn selected(config: &VaultConfig, role: ModelRole) -> &str {
    match role {
        ModelRole::Embedding => &config.embedding_model,
        ModelRole::Reranker => &config.reranker_model,
        ModelRole::HelperVision => &config.helper_model,
        ModelRole::Ocr => &config.ocr_model,
    }
}

pub fn select(config: &mut VaultConfig, role: ModelRole, id: &str) {
    match role {
        ModelRole::Embedding => config.embedding_model = id.to_string(),
        ModelRole::Reranker => config.reranker_model = id.to_string(),
        ModelRole::HelperVision => config.helper_model = id.to_string(),
        ModelRole::Ocr => config.ocr_model = id.to_string(),
    }
}

pub fn default_models_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("LORE_MODELS_DIR") {
        return PathBuf::from(explicit);
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("Lore").join("models");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = crate::vault::home_dir() {
            return home
                .join("Library")
                .join("Application Support")
                .join("Lore")
                .join("models");
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(data).join("lore").join("models");
        }
        if let Some(home) = crate::vault::home_dir() {
            return home
                .join(".local")
                .join("share")
                .join("lore")
                .join("models");
        }
    }

    PathBuf::from("models")
}

/// Render the llama-server router preset for the models currently on disk.
///
/// The section name is the catalog id, so a request can name the model
/// directly. Each section also carries the absolute weight path, which the
/// router needs when the section name is not a file stem.
pub fn render_presets(models_dir: &Path) -> String {
    let mut out = String::from("version = 1\n\n[*]\njinja = true\n");
    for spec in catalog().iter().filter(|spec| spec.installed(models_dir)) {
        let settings = &spec.server;
        out.push_str(&format!("\n[{}]\n", spec.id));
        out.push_str(&format!(
            "model = {}\n",
            spec.path(models_dir)
                .display()
                .to_string()
                .replace('\\', "/")
        ));
        if let Some(mmproj) = spec.mmproj_path(models_dir) {
            out.push_str(&format!(
                "mmproj = {}\n",
                mmproj.display().to_string().replace('\\', "/")
            ));
        }
        out.push_str(&format!("n-gpu-layers = {}\n", settings.ngl));
        out.push_str(&format!("ctx-size = {}\n", settings.ctx));
        out.push_str(&format!("cache-type-k = {}\n", settings.kv));
        out.push_str(&format!("cache-type-v = {}\n", settings.kv));
        if let Some(batch) = settings.batch {
            out.push_str(&format!("batch-size = {batch}\n"));
        }
        if let Some(ubatch) = settings.ubatch {
            out.push_str(&format!("ubatch-size = {ubatch}\n"));
        }
        if let Some(cache_ram) = settings.cache_ram {
            out.push_str(&format!("cache-ram = {cache_ram}\n"));
        }
        if let Some(pooling) = &settings.pooling {
            out.push_str(&format!("pooling = {pooling}\n"));
        }
        if settings.embedding {
            out.push_str("embedding = true\n");
        }
        if settings.reranking {
            out.push_str("rerank = true\n");
        }
        if settings.jinja {
            out.push_str("jinja = true\n");
        }
        if let Some(parallel) = settings.parallel {
            out.push_str(&format!("parallel = {parallel}\n"));
        }
        if let Some(spec_type) = &settings.spec_type {
            out.push_str(&format!("spec-type = {spec_type}\n"));
        }
        if let Some(depth) = settings.spec_draft_n_max {
            out.push_str(&format!("spec-draft-n-max = {depth}\n"));
        }
        if let Some(reasoning) = &settings.reasoning {
            out.push_str(&format!("reasoning = {reasoning}\n"));
        }
        if let Some(flash_attn) = &settings.flash_attn {
            out.push_str(&format!("flash-attn = {flash_attn}\n"));
        }
        if let Some(min_tokens) = settings.image_min_tokens {
            out.push_str(&format!("image-min-tokens = {min_tokens}\n"));
        }
        if let Some(max_tokens) = settings.image_max_tokens {
            out.push_str(&format!("image-max-tokens = {max_tokens}\n"));
        }
    }
    out
}

/// Write `lore-presets.ini` into the models folder and return its path.
pub fn write_presets(models_dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(models_dir)?;
    let path = models_dir.join("lore-presets.ini");
    crate::fsutil::write_text_atomic(&path, &render_presets(models_dir))?;
    Ok(path)
}

/// Download a model and its vision projector, if any. Writes to a `.part`
/// file and verifies the SHA-256 when the catalog has one.
pub fn download_model(
    spec: &ModelSpec,
    models_dir: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf> {
    validate_download_spec(spec)?;
    download_model_with_cancel(spec, models_dir, progress, &AtomicBool::new(false))
}

/// Same as [`download_model`], but checks `cancel` between 1 MiB reads. A
/// cancelled or interrupted download keeps its `.part` file, so the next
/// attempt resumes from where it stopped.
pub fn download_model_with_cancel(
    spec: &ModelSpec,
    models_dir: &Path,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    validate_download_spec(spec)?;
    let path = spec.path(models_dir);
    download_file(
        &spec.download_url(),
        &path,
        spec.size_mb,
        spec.sha256.as_deref(),
        progress,
        cancel,
    )?;

    if let Some(mmproj) = &spec.mmproj {
        let url = spec
            .mmproj_url()
            .expect("mmproj URL exists when mmproj exists");
        download_file(
            &url,
            &spec
                .mmproj_path(models_dir)
                .ok_or_else(|| CoreError::msg("missing projector path"))?,
            mmproj.size_mb,
            mmproj.sha256.as_deref(),
            progress,
            cancel,
        )?;
    }

    Ok(path)
}

fn validate_download_spec(spec: &ModelSpec) -> Result<()> {
    let pinned =
        spec.revision.len() == 40 && spec.revision.bytes().all(|byte| byte.is_ascii_hexdigit());
    let hash_ok = |hash: Option<&str>| {
        hash.is_some_and(|hash| {
            hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
    };
    if !pinned
        || !hash_ok(spec.sha256.as_deref())
        || spec
            .mmproj
            .as_ref()
            .is_some_and(|projector| !hash_ok(projector.sha256.as_deref()))
    {
        return Err(CoreError::msg(format!(
            "{} requires a commit revision and SHA-256 for every download",
            spec.id
        )));
    }
    Ok(())
}

/// `foo.gguf` → `foo.gguf.part`.
fn partial_path(path: &Path) -> PathBuf {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("bin");
    path.with_extension(format!("{extension}.part"))
}

/// Download `url` to `destination` with resume support and SHA-256
/// verification. Used for GGUF weights, runtimes and pinned setup assets.
pub fn download_file(
    url: &str,
    destination: &Path,
    expected_mb: u64,
    expected_sha256: Option<&str>,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<()> {
    let part = partial_path(destination);
    if destination.is_file() {
        if !verify_hash(destination, expected_sha256)? {
            return Err(CoreError::msg(format!(
                "{} exists but does not match the catalog SHA-256; delete it and download again",
                destination.display()
            )));
        }
        let _ = fs::remove_file(&part);
        return Ok(());
    }

    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut start = fs::metadata(&part).map(|meta| meta.len()).unwrap_or(0);

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent.get(url).header("User-Agent", "lore/0.2");
    if start > 0 {
        request = request.header("Range", &format!("bytes={start}-"));
    }
    let response = request
        .call()
        .map_err(|error| CoreError::msg(format!("download failed: {error}")))?;
    let status = response.status().as_u16();
    if status == 416 && start > 0 {
        let total = response
            .headers()
            .get("content-range")
            .and_then(|value| value.to_str().ok())
            .and_then(content_range_total);
        if total == Some(start) && verify_hash(&part, expected_sha256)? {
            fs::rename(&part, destination)?;
            progress(start, start);
            return Ok(());
        }
        return Err(CoreError::msg(
            "partial download is not a verified complete file; remove the partial file and retry",
        ));
    }
    if !(200..300).contains(&status) {
        return Err(CoreError::msg(format!("download failed: HTTP {status}")));
    }

    let content_range = response
        .headers()
        .get("content-range")
        .and_then(|value| value.to_str().ok())
        .and_then(content_range_total);
    let content_length = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());

    let (total, append) = if status == 206 {
        let total = content_range
            .or_else(|| content_length.map(|length| start + length))
            .unwrap_or(expected_mb.saturating_mul(1024 * 1024));
        (total, true)
    } else {
        // The server ignored the Range header; start over.
        start = 0;
        let total = content_length.unwrap_or(expected_mb.saturating_mul(1024 * 1024));
        (total, false)
    };

    let mut file = if append {
        fs::OpenOptions::new().append(true).open(&part)?
    } else {
        fs::File::create(&part)?
    };
    let mut reader = response.into_body().into_reader();
    let mut buffer = vec![0u8; 1 << 20];
    let mut received = start;
    let mut last_report = start;

    loop {
        if cancel.load(Ordering::Relaxed) {
            file.flush()?;
            return Err(CoreError::msg(format!(
                "download cancelled at {:.1} MB; partial file kept",
                received as f64 / 1e6
            )));
        }

        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        received += read as u64;

        if received - last_report >= 8 * 1024 * 1024 {
            progress(received, total);
            last_report = received;
        }
    }

    file.flush()?;
    drop(file);

    if total > 0 && received != total {
        return Err(CoreError::msg(format!(
            "incomplete download: {received} of {total} bytes; partial file kept"
        )));
    }

    if !verify_hash(&part, expected_sha256)? {
        let _ = fs::remove_file(&part);
        return Err(CoreError::msg(format!(
            "SHA-256 mismatch for {}; the file was deleted",
            destination.display()
        )));
    }

    fs::rename(&part, destination)?;
    progress(received, total);
    Ok(())
}

/// Missing verification metadata is an error, never permission to trust a file.
fn verify_hash(path: &Path, expected: Option<&str>) -> Result<bool> {
    let Some(expected) = expected.filter(|value| !value.trim().is_empty()) else {
        return Err(CoreError::msg("download requires a SHA-256"));
    };
    let actual = crate::vault::sha256_file(path)?;
    Ok(actual.eq_ignore_ascii_case(expected))
}

fn content_range_total(value: &str) -> Option<u64> {
    value.rsplit('/').next()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_every_role_has_two_entries() {
        let mut ids: Vec<&str> = catalog().iter().map(|spec| spec.id.as_str()).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len());

        for role in ModelRole::ALL {
            let count = catalog().iter().filter(|spec| spec.role == role).count();
            assert!(count >= 2, "{role:?} has only {count} entries");
        }
    }

    #[test]
    fn recommendations_follow_the_fixed_profile() {
        let chosen = recommended_set(21_000);
        assert_eq!(chosen.len(), ModelRole::ACTIVE.len());
        assert_eq!(chosen[0].id, "qwen3-embedding-4b-q4");
        assert_eq!(chosen[1].id, "qwen3-reranker-0.6b-q8");
        assert_eq!(chosen[2].id, "qwen3vl-8b-instruct-q4");

        let small = recommended_set(1_000);
        assert_eq!(small[0].id, "bge-m3-q8");
        assert_eq!(small[1].id, "qwen3-reranker-0.6b-q8");
    }

    #[test]
    fn paddleocr_vl_18_is_the_recommended_official_bf16_and_16_stays_selectable() {
        let current = by_id("paddleocr-vl-1.8-bf16").unwrap();
        assert_eq!(current.role, ModelRole::Ocr);
        assert_eq!(current.status, "recommended");
        assert_eq!(current.source, "official");
        assert_eq!(current.repo, "PaddlePaddle/PaddleOCR-VL-1.8-GGUF");
        assert_eq!(current.revision, "160d75aebaf1c56c6bd3b8b195e14d2a2b9b52a2");
        assert_eq!(current.file, "PaddleOCR-VL-1.8-GGUF.gguf");
        assert_eq!(
            current.sha256.as_deref(),
            Some("01583c92c074f87c87b6b79f40097848fdc79c752eb312dd77dfed4af61414ac")
        );
        assert_eq!(current.size_mb, 892);
        let mmproj = current.mmproj.as_ref().unwrap();
        assert_eq!(mmproj.file, "PaddleOCR-VL-1.8-GGUF-mmproj.gguf");
        assert_eq!(
            mmproj.sha256.as_deref(),
            Some("7562bdda11508e21e988791409a01b2e65a7e7dd97d8ecd5baec475ec76ab567")
        );
        assert_eq!(mmproj.size_mb, 841);
        assert_eq!(current.total_size_mb(), 1_733);
        assert_eq!(current.memory_mb.typical_total, 2_600);
        assert!(current.is_recommended());

        let legacy = by_id("paddleocr-vl-1.6-q8").unwrap();
        assert_eq!(legacy.status, "supported");
        assert!(!legacy.is_recommended());
        assert_eq!(
            recommended(ModelRole::Ocr, 21_000).id,
            "paddleocr-vl-1.8-bf16"
        );
    }

    #[test]
    fn apply_recommendations_selects_every_role() {
        let mut config = VaultConfig::default();
        let chosen = apply_recommendations(&mut config, 21_000);

        assert_eq!(chosen.len(), ModelRole::ALL.len());
        for (role, spec) in ModelRole::ALL.iter().zip(chosen) {
            assert_eq!(selected(&config, *role), spec.id);
        }
    }

    #[test]
    fn best_installed_prefers_what_is_on_disk() {
        let dir = std::env::temp_dir().join(format!("lore-models-best-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        assert_eq!(
            best_installed(ModelRole::Embedding, 21_000, &dir).id,
            "qwen3-embedding-4b-q4"
        );

        let fallback = by_id("bge-m3-q8").unwrap();
        std::fs::write(fallback.path(&dir), b"stub").unwrap();
        assert_eq!(
            best_installed(ModelRole::Embedding, 21_000, &dir).id,
            "bge-m3-q8"
        );

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn partial_downloads_are_counted_and_removed() {
        let dir = std::env::temp_dir().join(format!("lore-models-partial-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let spec = by_id("bge-m3-q8").unwrap();
        let part = partial_path(&spec.path(&dir));

        std::fs::write(&part, b"12345").unwrap();
        assert_eq!(spec.partial_bytes(&dir), 5);
        assert!(!spec.installed(&dir));
        assert_eq!(spec.disk_bytes(&dir), 5);

        spec.remove(&dir).unwrap();
        assert!(!part.exists());

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn directory_bytes_counts_orphan_files_too() {
        let dir = std::env::temp_dir().join(format!("lore-models-disk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("orphan.gguf"), b"1234567").unwrap();
        std::fs::write(dir.join("notes.txt"), b"abc").unwrap();
        assert_eq!(directory_bytes(&dir), 10);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn orphan_files_ignore_catalog_weights_and_non_models() {
        let dir = std::env::temp_dir().join(format!("lore-models-orphans-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let spec = by_id("bge-m3-q8").unwrap();
        std::fs::write(spec.path(&dir), b"used").unwrap();
        std::fs::write(dir.join("Qwen3.5-9B-Q4_K_M.gguf"), b"orphan").unwrap();
        std::fs::write(dir.join("old.gguf.part"), b"partial").unwrap();
        std::fs::write(dir.join("lore-presets.ini"), b"config").unwrap();

        let orphans = orphan_files(&dir);
        assert_eq!(orphans.len(), 2);
        assert!(
            orphans
                .iter()
                .any(|(path, _)| path.ends_with("Qwen3.5-9B-Q4_K_M.gguf"))
        );
        assert!(
            orphans
                .iter()
                .any(|(path, _)| path.ends_with("old.gguf.part"))
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn installed_checks_projector_too() {
        let dir =
            std::env::temp_dir().join(format!("lore-models-projector-{}", std::process::id()));
        let spec = by_id("qwen3.8-27b-ud-q4-xl").unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(spec.path(&dir), b"x").unwrap();
        assert!(!spec.installed(&dir));
        fs::write(spec.mmproj_path(&dir).unwrap(), b"x").unwrap();
        assert!(spec.installed(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn download_urls_are_pinned_to_the_catalog_revision() {
        for spec in catalog() {
            validate_download_spec(spec).unwrap();
            assert!(spec.download_url().contains(&spec.revision));
            assert!(spec.download_url().ends_with(&spec.file));
        }
    }

    #[test]
    fn missing_hashes_and_moving_revisions_are_refused_before_download() {
        let mut spec = by_id("qwen3-embedding-4b-q4").unwrap().clone();
        spec.revision = "main".into();
        assert!(validate_download_spec(&spec).is_err());
        spec = by_id("qwen3-embedding-4b-q4").unwrap().clone();
        spec.sha256 = None;
        assert!(validate_download_spec(&spec).is_err());
    }

    #[test]
    fn projectors_cannot_collide_or_delete_another_models_file() {
        let dir = tempfile::tempdir().unwrap();
        let first = by_id("qwen3.8-27b-ud-q4-xl").unwrap();
        let second = by_id("gemma-4-26b-a4b-ud-q4-xl").unwrap();
        assert_ne!(
            first.mmproj_path(dir.path()),
            second.mmproj_path(dir.path())
        );
        std::fs::write(first.mmproj_path(dir.path()).unwrap(), b"first").unwrap();
        std::fs::write(second.mmproj_path(dir.path()).unwrap(), b"second").unwrap();
        std::fs::write(dir.path().join("mmproj-F16.gguf"), b"legacy unknown owner").unwrap();
        first.remove(dir.path()).unwrap();
        assert_eq!(
            std::fs::read(second.mmproj_path(dir.path()).unwrap()).unwrap(),
            b"second"
        );
        assert_eq!(
            std::fs::read(dir.path().join("mmproj-F16.gguf")).unwrap(),
            b"legacy unknown owner"
        );
    }

    #[test]
    fn query_prefix_for_intent_uses_task_variants_with_fallback() {
        use crate::query_fields::QueryIntent;
        let server = ServerSettings {
            query_prefix: "general".into(),
            query_prefix_exercise: Some("exercise".into()),
            query_prefix_solution: None,
            ..ServerSettings::default()
        };
        assert_eq!(server.query_prefix_for(QueryIntent::General), "general");
        assert_eq!(server.query_prefix_for(QueryIntent::Exercise), "exercise");
        assert_eq!(server.query_prefix_for(QueryIntent::Solution), "general");
    }

    #[test]
    fn render_presets_emits_flash_attention_and_image_token_budgets() {
        let dir = tempfile::tempdir().unwrap();
        let gemma = by_id("gemma-4-26b-a4b-ud-q4-xl").unwrap();
        std::fs::write(gemma.path(dir.path()), b"weights").unwrap();
        std::fs::write(gemma.mmproj_path(dir.path()).unwrap(), b"mmproj").unwrap();

        let ini = render_presets(dir.path());
        assert!(ini.contains("[gemma-4-26b-a4b-ud-q4-xl]\n"));
        assert!(ini.contains("cache-type-k = q8_0\n"));
        assert!(ini.contains("cache-type-v = q8_0\n"));
        assert!(ini.contains("flash-attn = on\n"));
        assert!(ini.contains("batch-size = 2048\n"));
        assert!(ini.contains("ubatch-size = 2048\n"));
        assert!(ini.contains("image-min-tokens = 1120\n"));
        assert!(ini.contains("image-max-tokens = 1120\n"));
    }

    #[test]
    fn reranker_presets_use_full_batch_and_ubatch_sizes() {
        for spec in catalog()
            .iter()
            .filter(|spec| spec.role == ModelRole::Reranker)
        {
            assert_eq!(spec.server.batch, Some(2048), "{} missing batch", spec.id);
            assert_eq!(spec.server.ubatch, Some(2048), "{} missing ubatch", spec.id);
            assert_eq!(
                spec.server.cache_ram,
                Some(0),
                "{} should disable rerank prompt cache RAM",
                spec.id
            );
            assert!(spec.server.reranking, "{} missing reranking", spec.id);
        }
        let dir = tempfile::tempdir().unwrap();
        let reranker = by_id("qwen3-reranker-0.6b-q8").unwrap();
        assert_eq!(reranker.server.batch, Some(2048));
        assert_eq!(reranker.server.ubatch, Some(2048));
        assert!(reranker.server.reranking);
        assert_eq!(reranker.server.pooling.as_deref(), Some("rank"));
        std::fs::write(reranker.path(dir.path()), b"weights").unwrap();

        let ini = render_presets(dir.path());
        let section = ini
            .split("[qwen3-reranker-0.6b-q8]")
            .nth(1)
            .expect("reranker section");
        let section = section.split("\n[").next().unwrap_or(section);
        assert!(section.contains("rerank = true\n"), "{section}");
        assert!(section.contains("pooling = rank\n"), "{section}");
        assert!(section.contains("batch-size = 2048\n"), "{section}");
        assert!(section.contains("ubatch-size = 2048\n"), "{section}");
        assert!(section.contains("cache-ram = 0\n"), "{section}");
    }

    #[test]
    fn embedding_profile_uses_right_sized_context() {
        let embedding = by_id("qwen3-embedding-4b-q4").unwrap();
        assert_eq!(embedding.server.ctx, 4096);
        assert_eq!(embedding.server.kv, "f16");
        assert_eq!(embedding.server.batch, Some(2048));
        assert_eq!(embedding.server.ubatch, Some(2048));
        assert_eq!(embedding.server.pooling.as_deref(), Some("last"));
        assert!(embedding.server.embedding);

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(embedding.path(dir.path()), b"weights").unwrap();
        let ini = render_presets(dir.path());
        let section = ini
            .split("[qwen3-embedding-4b-q4]")
            .nth(1)
            .expect("embedding section");
        let section = section.split("\n[").next().unwrap_or(section);
        assert!(section.contains("ctx-size = 4096\n"), "{section}");
        assert!(section.contains("pooling = last\n"), "{section}");
    }
}
