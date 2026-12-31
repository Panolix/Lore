use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use std::os::windows::io::AsRawHandle;

use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub enum InferError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("json: {0}")]
    Json(#[from] serde_json::Error),

    #[error(
        "llama-server not found. Install a llama.cpp runtime in Models or set LORE_LLAMA_SERVER"
    )]
    ServerNotFound,

    #[error("{0}")]
    Msg(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Embedding,
    /// Cross-encoder reranking: scores a query against many passages.
    Rerank,
    Chat,
}

/// Sampling parameters for a streaming image transcription request.
#[derive(Debug, Clone)]
pub struct ImageSampling {
    pub max_tokens: u32,
    pub temperature: f32,
    pub top_p: Option<f32>,
    pub repeat_penalty: Option<f32>,
    pub dry_multiplier: Option<f32>,
    pub dry_base: Option<f32>,
    pub dry_allowed_length: Option<u32>,
    pub dry_penalty_last_n: Option<u32>,
    pub dry_sequence_breakers: Vec<String>,
    pub timeout: Duration,
}

impl ImageSampling {
    /// Greedy OCR defaults: temperature 0, repeat_penalty 1, no DRY sampler.
    pub fn deterministic(max_tokens: u32, timeout: Duration) -> Self {
        Self {
            max_tokens,
            temperature: 0.0,
            top_p: None,
            repeat_penalty: Some(1.0),
            dry_multiplier: Some(0.0),
            dry_base: None,
            dry_allowed_length: None,
            dry_penalty_last_n: None,
            dry_sequence_breakers: Vec::new(),
            timeout,
        }
    }
}

/// Per-model llama-server flags. The catalog supplies these; the defaults keep
/// the old single-model call sites working.
#[derive(Debug, Clone)]
pub struct ServerOptions {
    pub mode: Mode,
    pub ngl: u32,
    pub ctx: u32,
    pub kv: String,
    pub batch: Option<u32>,
    pub ubatch: Option<u32>,
    pub cache_ram: Option<u32>,
    pub pooling: Option<String>,
    pub parallel: Option<u32>,
    pub jinja: bool,
    pub spec_type: Option<String>,
    pub spec_draft_n_max: Option<u32>,
    pub reasoning: Option<String>,
    pub flash_attn: Option<String>,
    pub image_min_tokens: Option<u32>,
    pub image_max_tokens: Option<u32>,
    pub mmproj: Option<PathBuf>,
}

impl ServerOptions {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            ngl: 99,
            ctx: 8192,
            kv: "f16".to_string(),
            batch: None,
            ubatch: None,
            cache_ram: None,
            pooling: None,
            parallel: None,
            jinja: mode == Mode::Chat,
            spec_type: None,
            spec_draft_n_max: None,
            reasoning: None,
            flash_attn: None,
            image_min_tokens: None,
            image_max_tokens: None,
            mmproj: None,
        }
    }
}

// The active-model RAM budget is resolved by `lore-core` from the machine
// profile (hardware-adaptive default), the vault config/Settings override and
// `LORE_ROUTER_MEMORY_BUDGET_MB` (0 disables the budget). The router's
// `--models-max 2` limit is a count, not a memory bound: PaddleOCR-VL plus
// Qwen3-VL 8B fit under two slots but exhausted a 16 GB Mac. We estimate each
// loaded model at 1.3× its GGUF weights + projector file sizes and evict least
// recently used models until the next model fits the budget.

#[derive(Debug, Clone, PartialEq, Eq)]
struct RouterModelStatus {
    id: String,
    loaded: bool,
    estimated_mb: u64,
}

fn router_arg_path<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let index = args.iter().position(|arg| arg == flag)?;
    args.get(index + 1).map(String::as_str)
}

/// Runtime and KV-cache working memory add roughly 30% on top of the GGUF
/// weights + mmproj file sizes (Qwen3-VL 8B is ~5.9 GB on disk but peaks near
/// 7.7-8.0 GB RSS, which must force PaddleOCR-VL eviction on a 16 GB Mac).
const ROUTER_RUNTIME_OVERHEAD_PERCENT: u64 = 130;

fn router_file_bytes_to_estimated_mb(bytes: u64) -> u64 {
    let file_mb = bytes / (1024 * 1024);
    file_mb
        .saturating_mul(ROUTER_RUNTIME_OVERHEAD_PERCENT)
        .div_ceil(100)
}

fn estimate_router_model_mb(args: &[String]) -> u64 {
    let mut bytes = 0u64;
    for flag in ["--model", "--mmproj"] {
        if let Some(path) = router_arg_path(args, flag)
            && let Ok(metadata) = std::fs::metadata(path)
        {
            bytes = bytes.saturating_add(metadata.len());
        }
    }
    router_file_bytes_to_estimated_mb(bytes)
}

fn parse_router_model_statuses(response: &serde_json::Value) -> Vec<RouterModelStatus> {
    let Some(items) = response["data"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = item["id"].as_str()?.to_string();
            let status = item.get("status");
            let value = status
                .and_then(|status| status["value"].as_str())
                .unwrap_or("unloaded");
            let loaded = matches!(value, "loaded" | "loading");
            let args: Vec<String> = status
                .and_then(|status| status["args"].as_array())
                .map(|args| {
                    args.iter()
                        .filter_map(|arg| arg.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            Some(RouterModelStatus {
                id,
                loaded,
                estimated_mb: estimate_router_model_mb(&args),
            })
        })
        .collect()
}

fn plan_router_evictions(
    statuses: &[RouterModelStatus],
    lru: &[String],
    requested: &str,
    requested_mb: u64,
    budget_mb: u64,
) -> Vec<String> {
    if budget_mb == 0 {
        return Vec::new();
    }
    let Some(requested_status) = statuses.iter().find(|status| status.id == requested) else {
        return Vec::new();
    };
    if requested_status.loaded {
        return Vec::new();
    }
    let mut loaded: Vec<&RouterModelStatus> = statuses
        .iter()
        .filter(|status| status.loaded && status.id != requested)
        .collect();
    let mut total = loaded
        .iter()
        .map(|status| status.estimated_mb)
        .fold(requested_mb, u64::saturating_add);
    if total <= budget_mb {
        return Vec::new();
    }
    // Oldest request first; models missing from the LRU list (for example a
    // model loaded by another client of the same router) sort last.
    loaded.sort_by_key(|status| {
        lru.iter()
            .position(|id| id == &status.id)
            .unwrap_or(usize::MAX)
    });
    let mut evict = Vec::new();
    for candidate in loaded {
        if total <= budget_mb {
            break;
        }
        total = total.saturating_sub(candidate.estimated_mb);
        evict.push(candidate.id.clone());
    }
    evict
}

/// One router process for every model.
///
/// `llama-server` started with `--models-preset` loads a model on first request
/// and evicts the least recently used one when `--models-max` is reached, so
/// Lore needs one URL instead of one process per model. In addition to the
/// count limit, the router enforces a RAM-weighted active-model budget
/// (`memory_budget_mb`) by explicitly unloading LRU models before a larger
/// model is requested.
pub struct Router {
    child: Child,
    base: String,
    api_key: String,
    agent: ureq::Agent,
    key_file: Option<ApiKeyFile>,
    preserve_log: bool,
    log_path: PathBuf,
    /// Per-model reranker canary result; loaded models are verified once.
    rerank_canary: std::sync::Mutex<std::collections::HashMap<String, Result<(), String>>>,
    memory_budget_mb: u64,
    /// Request order used to pick the least recently used loaded model to evict.
    active_models: std::sync::Mutex<Vec<String>>,
    /// Serializes budget decisions and explicit unloads without holding the
    /// LRU mutex across HTTP calls.
    budget_gate: std::sync::Mutex<()>,
    _job: Option<JobGuard>,
}

impl Router {
    pub fn start(
        binary: &Path,
        _models_dir: &Path,
        preset_path: &Path,
        models_max: u32,
        memory_budget_mb: u64,
    ) -> Result<Self, InferError> {
        if !binary.is_file() {
            return Err(InferError::ServerNotFound);
        }
        if !preset_path.is_file() {
            return Err(InferError::Msg(format!(
                "model preset not found: {}",
                preset_path.display()
            )));
        }

        let (key_file, api_key) = ApiKeyFile::create()?;
        let log_path = unique_log_path("router");
        let log = std::fs::File::create(&log_path)?;
        let log_err = log.try_clone()?;

        let empty_cache = std::env::temp_dir().join("lore-router-empty-cache");
        let _ = std::fs::create_dir_all(&empty_cache);

        let mut command = Command::new(binary);
        command
            .arg("--models-preset")
            .arg(preset_path)
            .arg("--models-max")
            .arg(models_max.to_string())
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg("0")
            .arg("--log-verbosity")
            .arg("3")
            .arg("--jinja")
            // Keep llama-server router mode from scanning unrelated global
            // Hugging Face / llama.cpp caches (Windows symlink/reparse-point
            // errors there crash semantic search and reranking).
            .env("HF_HOME", &empty_cache)
            .env("HF_HUB_CACHE", &empty_cache)
            .env("LLAMA_CACHE", &empty_cache)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));
        apply_auth(&mut command, &key_file.path);

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        configure_child_process(&mut command);

        let child = command.spawn()?;
        let job = attach_job_object(&child);

        let mut router = Self {
            child,
            base: String::new(),
            api_key,
            agent: ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into(),
            key_file: Some(key_file),
            preserve_log: false,
            log_path,
            rerank_canary: std::sync::Mutex::new(std::collections::HashMap::new()),
            memory_budget_mb,
            active_models: std::sync::Mutex::new(Vec::new()),
            budget_gate: std::sync::Mutex::new(()),
            _job: job,
        };
        router.wait_ready(Duration::from_secs(300))?;
        router.key_file = None;
        Ok(router)
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    pub fn is_alive(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(None) => true,
            Ok(Some(_)) => {
                if let Some(job) = self._job.as_mut() {
                    job.disarm();
                }
                false
            }
            Err(_) => false,
        }
    }

    fn post_json(
        &self,
        path: &str,
        timeout: Duration,
        payload: serde_json::Value,
        context: &str,
    ) -> Result<serde_json::Value, InferError> {
        post_json(
            &self.agent,
            &format!("{}{}", self.base, path),
            &self.api_key,
            timeout,
            payload,
            context,
        )
    }

    fn get_json(&self, path: &str, timeout: Duration) -> Result<serde_json::Value, InferError> {
        let response = self
            .agent
            .get(format!("{}{}", self.base, path))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .config()
            .timeout_global(Some(timeout))
            .build()
            .call()
            .map_err(|error| InferError::Msg(format!("router status request failed: {error}")))?;
        let status = response.status();
        if !status.is_success() {
            use std::io::Read as _;
            let code = status.as_u16();
            let mut body = String::new();
            let _ = response
                .into_body()
                .into_reader()
                .take(1024)
                .read_to_string(&mut body);
            let body = body.trim();
            return Err(InferError::Msg(if body.is_empty() {
                format!("router status request failed: HTTP {code}")
            } else {
                format!("router status request failed: HTTP {code}: {body}")
            }));
        }
        response
            .into_body()
            .read_json()
            .map_err(|error| InferError::Msg(format!("router status response: {error}")))
    }

    fn touch_active_model(&self, model: &str) {
        let mut lru = self
            .active_models
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        lru.retain(|id| id != model);
        lru.push(model.to_string());
    }

    fn active_model_snapshot(&self) -> Vec<String> {
        self.active_models
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Unload `model`, confirm the router released it, then forget its LRU slot.
    fn unload_confirmed(&self, model: &str) -> Result<(), InferError> {
        match self.post_json(
            "/models/unload",
            Duration::from_secs(30),
            json!({ "model": model }),
            "model unload failed",
        ) {
            Ok(_) => {}
            Err(error) if error.to_string().to_lowercase().contains("not running") => {}
            Err(error) => return Err(error),
        }
        for _ in 0..100 {
            match self.get_json("/v1/models", Duration::from_secs(5)) {
                Ok(response) => {
                    let statuses = parse_router_model_statuses(&response);
                    if statuses
                        .iter()
                        .all(|status| status.id != model || !status.loaded)
                    {
                        break;
                    }
                }
                Err(_) => break,
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let mut lru = self
            .active_models
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        lru.retain(|id| id != model);
        Ok(())
    }

    /// Ensure the active models stay within the RAM budget before requesting
    /// `model`. Best effort: if the status endpoint is unavailable the request
    /// is left to llama-server rather than failing inference.
    ///
    /// The returned guard keeps `budget_gate` locked through the inference
    /// request so two simultaneous requests cannot both observe the old model
    /// set, skip eviction, and then load models that together exceed
    /// `memory_budget_mb`. Explicit `unload` takes the same gate.
    fn prepare_model<'a>(
        &'a self,
        model: &str,
    ) -> Result<std::sync::MutexGuard<'a, ()>, InferError> {
        let gate = self
            .budget_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let lru = self.active_model_snapshot();
        if let Ok(response) = self.get_json("/v1/models", Duration::from_secs(5)) {
            let statuses = parse_router_model_statuses(&response);
            if let Some(status) = statuses.iter().find(|status| status.id == model) {
                if status.loaded {
                    self.touch_active_model(model);
                    return Ok(gate);
                }
                let evict = plan_router_evictions(
                    &statuses,
                    &lru,
                    model,
                    status.estimated_mb,
                    self.memory_budget_mb,
                );
                for id in evict {
                    // Confirm the unload before requesting the next model so
                    // the old and new models never overlap in memory.
                    if let Err(error) = self.unload_confirmed(&id) {
                        eprintln!("lore-infer: could not evict '{id}' for '{model}': {error}");
                        break;
                    }
                }
            }
        }
        self.touch_active_model(model);
        Ok(gate)
    }

    /// Explicitly unload a model from the router and wait until the router
    /// reports it unloaded. Used before loading a large fallback vision model
    /// so the primary OCR VLM and the fallback never co-reside.
    pub fn unload(&self, model: &str) -> Result<(), InferError> {
        let _gate = self
            .budget_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.unload_confirmed(model)
    }

    fn wait_ready(&mut self, timeout: Duration) -> Result<(), InferError> {
        let deadline = Instant::now() + timeout;

        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.try_wait() {
                self.preserve_log = true;
                return Err(InferError::Msg(format!(
                    "llama-server router exited with {status}; log: {}",
                    self.log_path.display()
                )));
            }
            if self.base.is_empty()
                && let Some(port) = listening_port(&self.log_path)
            {
                self.base = format!("http://127.0.0.1:{port}");
            }
            if !self.base.is_empty() && self.health_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        self.preserve_log = true;
        Err(InferError::Msg(format!(
            "llama-server router did not become ready in {}s; log: {}",
            timeout.as_secs(),
            self.log_path.display()
        )))
    }

    fn health_ok(&self) -> bool {
        self.agent
            .get(format!("{}/health", self.base))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .config()
            .timeout_global(Some(Duration::from_secs(2)))
            .build()
            .call()
            .is_ok_and(|response| response.status().is_success())
    }

    pub fn embed(
        &self,
        model: &str,
        texts: &[String],
        query_prefix: &str,
    ) -> Result<Vec<Vec<f32>>, InferError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let _budget_gate = self.prepare_model(model)?;
        let input: Vec<String> = texts
            .iter()
            .map(|text| format!("{query_prefix}{text}"))
            .collect();
        let response = self.post_json(
            "/v1/embeddings",
            Duration::from_secs(300),
            json!({ "input": input, "model": model }),
            "embedding request failed",
        )?;
        parse_embeddings(&response, texts.len())
    }

    pub fn rerank(
        &self,
        model: &str,
        query: &str,
        documents: &[String],
    ) -> Result<Vec<f32>, InferError> {
        if documents.is_empty() {
            return Ok(Vec::new());
        }
        self.ensure_reranker_verified(model)?;
        self.rerank_request(model, query, documents)
    }

    fn rerank_request(
        &self,
        model: &str,
        query: &str,
        documents: &[String],
    ) -> Result<Vec<f32>, InferError> {
        let _budget_gate = self.prepare_model(model)?;
        let response = self.post_json(
            "/rerank",
            Duration::from_secs(300),
            json!({ "query": query, "documents": documents, "model": model }),
            "rerank request failed",
        )?;
        parse_rerank(&response, documents.len())
    }

    fn ensure_reranker_verified(&self, model: &str) -> Result<(), InferError> {
        let state = self
            .rerank_canary
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(result) = state.get(model) {
            return result.clone().map_err(InferError::Msg);
        }
        drop(state);

        let documents: Vec<String> = RERANK_CANARY_DOCUMENTS
            .iter()
            .map(|document| (*document).to_string())
            .collect();
        let result = self
            .rerank_request(model, RERANK_CANARY_QUERY, &documents)
            .and_then(|scores| validate_reranker_canary(&scores).map_err(InferError::Msg));
        if let Err(error) = &result {
            eprintln!("lore-infer: refusing reranker '{model}': {error}");
        }
        let cached = match &result {
            Ok(()) => Ok(()),
            Err(error) => Err(error.to_string()),
        };
        let mut state = self
            .rerank_canary
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.insert(model.to_string(), cached);
        result
    }

    pub fn chat(
        &self,
        model: &str,
        prompt: &str,
        max_tokens: u32,
        temperature: f32,
    ) -> Result<String, InferError> {
        let _budget_gate = self.prepare_model(model)?;
        let response = self.post_json(
            "/v1/chat/completions",
            Duration::from_secs(600),
            json!({
                "model": model,
                "messages": [{ "role": "user", "content": prompt }],
                "max_tokens": max_tokens,
                "temperature": temperature,
                "chat_template_kwargs": { "enable_thinking": false }
            }),
            "chat request failed",
        )?;
        parse_completion(&response)
    }

    pub fn describe_image(
        &self,
        model: &str,
        image: &[u8],
        mime: &str,
        prompt: &str,
        max_tokens: u32,
    ) -> Result<String, InferError> {
        self.describe_image_with_temperature(model, image, mime, prompt, max_tokens, 0.1)
    }

    pub fn describe_image_with_temperature(
        &self,
        model: &str,
        image: &[u8],
        mime: &str,
        prompt: &str,
        max_tokens: u32,
        temperature: f32,
    ) -> Result<String, InferError> {
        let _budget_gate = self.prepare_model(model)?;
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(image);
        let url = format!("data:{mime};base64,{encoded}");
        let response = self.post_json(
            "/v1/chat/completions",
            Duration::from_secs(600),
            json!({
                "model": model,
                "messages": [{
                    "role": "user",
                    "content": [
                        { "type": "text", "text": prompt },
                        { "type": "image_url", "image_url": { "url": url } }
                    ]
                }],
                "max_tokens": max_tokens,
                "temperature": temperature,
                "chat_template_kwargs": { "enable_thinking": false }
            }),
            "caption request failed",
        )?;
        parse_completion(&response)
    }

    /// Streaming image transcription with online loop detection and abort.
    /// The connection is dropped as soon as a repetition or low-compression
    /// tail is detected, so a degenerate VLM never fills the page budget.
    pub fn describe_image_streaming(
        &self,
        model: &str,
        image: &[u8],
        mime: &str,
        prompt: &str,
        sampling: &ImageSampling,
    ) -> Result<String, InferError> {
        let _budget_gate = self.prepare_model(model)?;
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(image);
        let url = format!("data:{mime};base64,{encoded}");
        let payload = image_chat_payload(Some(model), &url, prompt, sampling);
        stream_chat_completion(
            &self.agent,
            &format!("{}/v1/chat/completions", self.base),
            &self.api_key,
            payload,
            sampling.timeout,
            "caption request failed",
        )
    }
}

impl Drop for Router {
    fn drop(&mut self) {
        // Release the Windows Job Object / Unix process group first so the
        // server and anything it spawned are terminated together. If the child
        // was already reaped, disarm the guard instead of signaling a possibly
        // reused process group id.
        let already_exited = self.child.try_wait().ok().flatten().is_some();
        if already_exited {
            if let Some(job) = self._job.as_mut() {
                job.disarm();
            }
            self._job = None;
        } else {
            self._job = None;
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if !self.preserve_log {
            let _ = std::fs::remove_file(&self.log_path);
        }
    }
}

pub struct LlamaServer {
    child: Child,
    base: String,
    api_key: String,
    agent: ureq::Agent,
    key_file: Option<ApiKeyFile>,
    preserve_log: bool,
    log_path: PathBuf,
    /// Windows job handle. Closing it kills the child, even if Lore is force-killed.
    _job: Option<JobGuard>,
}

impl LlamaServer {
    pub fn start(
        binary: &Path,
        model: &Path,
        mmproj: Option<&Path>,
        mode: Mode,
    ) -> Result<Self, InferError> {
        let mut options = ServerOptions::new(mode);
        options.mmproj = mmproj.map(Path::to_path_buf);
        Self::start_with_options(binary, model, &options)
    }

    pub fn start_with_options(
        binary: &Path,
        model: &Path,
        options: &ServerOptions,
    ) -> Result<Self, InferError> {
        if !binary.is_file() {
            return Err(InferError::ServerNotFound);
        }
        if !model.is_file() {
            return Err(InferError::Msg(format!(
                "model not found: {}",
                model.display()
            )));
        }

        let (key_file, api_key) = ApiKeyFile::create()?;
        let log_path = unique_log_path("llama");
        let log = std::fs::File::create(&log_path)?;
        let log_err = log.try_clone()?;

        let mut command = Command::new(binary);
        command
            .arg("-m")
            .arg(model)
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg("0")
            .arg("--log-verbosity")
            .arg("3")
            .arg("-c")
            .arg(options.ctx.to_string())
            .arg("-ngl")
            .arg(options.ngl.to_string())
            .arg("--cache-type-k")
            .arg(&options.kv)
            .arg("--cache-type-v")
            .arg(&options.kv)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));
        apply_auth(&mut command, &key_file.path);

        if let Some(batch) = options.batch {
            command.arg("-b").arg(batch.to_string());
        }
        if let Some(ubatch) = options.ubatch {
            command.arg("-ub").arg(ubatch.to_string());
        }
        if let Some(cache_ram) = options.cache_ram {
            command.arg("--cache-ram").arg(cache_ram.to_string());
        }
        if let Some(parallel) = options.parallel {
            command.arg("-np").arg(parallel.to_string());
        }
        if options.jinja {
            command.arg("--jinja");
        }
        if let Some(reasoning) = &options.reasoning {
            command.arg("--reasoning").arg(reasoning);
        }
        if let Some(flash_attn) = &options.flash_attn {
            command.arg("--flash-attn").arg(flash_attn);
        }
        if let Some(min_tokens) = options.image_min_tokens {
            command
                .arg("--image-min-tokens")
                .arg(min_tokens.to_string());
        }
        if let Some(max_tokens) = options.image_max_tokens {
            command
                .arg("--image-max-tokens")
                .arg(max_tokens.to_string());
        }
        if let Some(spec_type) = &options.spec_type {
            command.arg("--spec-type").arg(spec_type);
        }
        if let Some(depth) = options.spec_draft_n_max {
            command.arg("--spec-draft-n-max").arg(depth.to_string());
        }

        match options.mode {
            Mode::Embedding => {
                command.arg("--embedding");
                if let Some(pooling) = &options.pooling {
                    command.arg("--pooling").arg(pooling);
                }
            }
            Mode::Rerank => {
                command.arg("--rerank");
                if let Some(pooling) = &options.pooling {
                    command.arg("--pooling").arg(pooling);
                }
            }
            Mode::Chat => {}
        }

        if let Some(mmproj) = &options.mmproj {
            command.arg("--mmproj").arg(mmproj);
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        configure_child_process(&mut command);

        let child = command.spawn()?;
        let job = attach_job_object(&child);

        // A 20 GB vision model on a busy desktop can take several minutes to
        // map its weights. Scale the readiness limit with the file size.
        let size_mb = std::fs::metadata(model)
            .map(|meta| meta.len() / 1_000_000)
            .unwrap_or(0);
        let timeout = Duration::from_secs((120 + size_mb / 50).min(900));

        let mut server = Self {
            child,
            base: String::new(),
            api_key,
            agent: ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into(),
            key_file: Some(key_file),
            preserve_log: false,
            log_path,
            _job: job,
        };

        server.wait_ready(timeout)?;
        if options.mode == Mode::Rerank {
            server.verify_reranker()?;
        }
        server.key_file = None;
        Ok(server)
    }

    /// Reject a reranker whose scores are collapsed or inverted. Third-party
    /// GGUFs without `cls.output.weight` can answer HTTP 200 while returning
    /// ~1e-21 for both matching and unrelated documents; that must fail at
    /// startup instead of silently dropping every search hit.
    fn verify_reranker(&self) -> Result<(), InferError> {
        let documents: Vec<String> = RERANK_CANARY_DOCUMENTS
            .iter()
            .map(|document| (*document).to_string())
            .collect();
        let scores = self.rerank(RERANK_CANARY_QUERY, &documents)?;
        validate_reranker_canary(&scores).map_err(|error| {
            let message = format!(
                "reranker canary failed: {error} (log: {})",
                self.log_path.display()
            );
            eprintln!("lore-infer: {message}");
            InferError::Msg(message)
        })
    }

    fn post_json(
        &self,
        path: &str,
        timeout: Duration,
        payload: serde_json::Value,
        context: &str,
    ) -> Result<serde_json::Value, InferError> {
        post_json(
            &self.agent,
            &format!("{}{}", self.base, path),
            &self.api_key,
            timeout,
            payload,
            context,
        )
    }

    fn health_ok(&self) -> bool {
        self.agent
            .get(format!("{}/health", self.base))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .config()
            .timeout_global(Some(Duration::from_secs(2)))
            .build()
            .call()
            .is_ok_and(|response| response.status().is_success())
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    pub fn is_alive(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(None) => true,
            Ok(Some(_)) => {
                if let Some(job) = self._job.as_mut() {
                    job.disarm();
                }
                false
            }
            Err(_) => false,
        }
    }

    fn wait_ready(&mut self, timeout: Duration) -> Result<(), InferError> {
        let deadline = Instant::now() + timeout;

        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.try_wait() {
                if let Some(job) = self._job.as_mut() {
                    job.disarm();
                }
                self.preserve_log = true;
                return Err(InferError::Msg(format!(
                    "llama-server exited with {status}; log: {}",
                    self.log_path.display()
                )));
            }

            if self.base.is_empty()
                && let Some(port) = listening_port(&self.log_path)
            {
                self.base = format!("http://127.0.0.1:{port}");
            }

            if !self.base.is_empty() && self.health_ok() {
                return Ok(());
            }

            std::thread::sleep(Duration::from_millis(500));
        }

        self.preserve_log = true;
        Err(InferError::Msg(format!(
            "llama-server did not become ready in {}s; log: {}",
            timeout.as_secs(),
            self.log_path.display()
        )))
    }

    pub fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, InferError> {
        self.embed(texts, "")
    }

    /// Use the document prefix recorded in the model catalog.
    pub fn embed_documents_with_prefix(
        &self,
        texts: &[String],
        prefix: &str,
    ) -> Result<Vec<Vec<f32>>, InferError> {
        self.embed(texts, prefix)
    }

    pub fn embed_queries(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, InferError> {
        self.embed(
            texts,
            "Instruct: Retrieve passages that answer the query\nQuery: ",
        )
    }

    /// Use the query prefix recorded in the model catalog.
    pub fn embed_queries_with_prefix(
        &self,
        texts: &[String],
        prefix: &str,
    ) -> Result<Vec<Vec<f32>>, InferError> {
        self.embed(texts, prefix)
    }

    fn embed(&self, texts: &[String], prefix: &str) -> Result<Vec<Vec<f32>>, InferError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let input: Vec<String> = texts.iter().map(|text| format!("{prefix}{text}")).collect();

        let response = self.post_json(
            "/v1/embeddings",
            Duration::from_secs(300),
            json!({ "input": input, "model": "lore" }),
            "embedding request failed",
        )?;

        parse_embeddings(&response, texts.len())
    }

    /// Score every document against the query and return one score per
    /// document, in the caller's order. A document the server did not score
    /// gets `f32::NEG_INFINITY`, so it sinks without being dropped.
    pub fn rerank(&self, query: &str, documents: &[String]) -> Result<Vec<f32>, InferError> {
        if documents.is_empty() {
            return Ok(Vec::new());
        }

        let response = self.post_json(
            "/rerank",
            Duration::from_secs(300),
            json!({ "query": query, "documents": documents }),
            "rerank request failed",
        )?;

        parse_rerank(&response, documents.len())
    }

    /// Describe an image with a vision model. The bytes are inlined as a data
    /// URI, so the server must have been started with its `--mmproj` projector.
    pub fn describe_image(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        max_tokens: u32,
    ) -> Result<String, InferError> {
        self.describe_image_with_temperature(image, mime, prompt, max_tokens, 0.1)
    }

    /// Describe an image with an explicit sampling temperature. OCR
    /// transcription uses `0.0` so repeated rescues are reproducible and do not
    /// randomly drop captions or change dates.
    pub fn describe_image_with_temperature(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        max_tokens: u32,
        temperature: f32,
    ) -> Result<String, InferError> {
        use base64::Engine as _;

        let encoded = base64::engine::general_purpose::STANDARD.encode(image);
        let url = format!("data:{mime};base64,{encoded}");

        let response = self.post_json(
            "/v1/chat/completions",
            Duration::from_secs(300),
            json!({
                "messages": [{
                    "role": "user",
                    "content": [
                        { "type": "text", "text": prompt },
                        { "type": "image_url", "image_url": { "url": url } }
                    ]
                }],
                "max_tokens": max_tokens,
                "temperature": temperature,
                "chat_template_kwargs": { "enable_thinking": false }
            }),
            "caption request failed",
        )?;

        parse_completion(&response)
    }

    /// Streaming OCR variant used by the rescue retry ladder (see
    /// `ImageSampling`). Online loop triggers abort the HTTP stream early.
    pub fn describe_image_streaming(
        &self,
        image: &[u8],
        mime: &str,
        prompt: &str,
        sampling: &ImageSampling,
    ) -> Result<String, InferError> {
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(image);
        let url = format!("data:{mime};base64,{encoded}");
        let payload = image_chat_payload(None, &url, prompt, sampling);
        stream_chat_completion(
            &self.agent,
            &format!("{}/v1/chat/completions", self.base),
            &self.api_key,
            payload,
            sampling.timeout,
            "caption request failed",
        )
    }

    pub fn chat(&self, prompt: &str, max_tokens: u32) -> Result<String, InferError> {
        self.chat_with_temperature(prompt, max_tokens, 0.2)
    }

    /// Chat completion with an explicit temperature (use 0.0 for structured
    /// JSON tasks; summaries/captions keep their tuned defaults).
    pub fn chat_with_temperature(
        &self,
        prompt: &str,
        max_tokens: u32,
        temperature: f32,
    ) -> Result<String, InferError> {
        let response = self.post_json(
            "/v1/chat/completions",
            Duration::from_secs(300),
            json!({
                "messages": [{ "role": "user", "content": prompt }],
                "max_tokens": max_tokens,
                "temperature": temperature,
                // Qwen3.5 thinks by default; summaries want the answer only.
                // Templates that do not define the variable ignore it.
                "chat_template_kwargs": { "enable_thinking": false }
            }),
            "chat request failed",
        )?;

        parse_completion(&response)
    }
}

impl Drop for LlamaServer {
    fn drop(&mut self) {
        // Release the Windows Job Object / Unix process group first so the
        // server and anything it spawned are terminated together. Never signal
        // a stored process group after the child was already reaped.
        if let Ok(Some(_)) = self.child.try_wait() {
            if let Some(job) = self._job.as_mut() {
                job.disarm();
            }
            self._job = None;
        } else {
            self._job = None;
            let _ = self.child.kill();
            let _ = self.child.wait();
        }

        if !self.preserve_log {
            let _ = std::fs::remove_file(&self.log_path);
        }
    }
}

fn random_api_key() -> Result<String, InferError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| InferError::Msg(format!("OS randomness unavailable: {error}")))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

const CRASH_LOG_RETENTION: usize = 20;

fn prune_old_logs(kind: &str) {
    let dir = std::env::temp_dir();
    let prefix = format!("lore-{kind}-");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut logs: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with(&prefix) || !name.ends_with(".log") {
                return None;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, entry.path()))
        })
        .collect();
    logs.sort_by_key(|(modified, _)| *modified);
    let excess = logs
        .len()
        .saturating_sub(CRASH_LOG_RETENTION.saturating_sub(1));
    for (_, path) in logs.into_iter().take(excess) {
        let _ = std::fs::remove_file(path);
    }
}

fn unique_log_path(kind: &str) -> PathBuf {
    prune_old_logs(kind);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("lore-{kind}-{}-{nanos}.log", std::process::id()))
}

/// The model server reads its key from a user-private temp file, not from the
/// process command line. The file is removed as soon as startup succeeds, or by
/// the guard when startup fails.
struct ApiKeyFile {
    path: PathBuf,
}

impl ApiKeyFile {
    fn create() -> Result<(Self, String), InferError> {
        let key = random_api_key()?;
        let path = std::env::temp_dir().join(format!(
            "lore-api-key-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path)?;
        writeln!(file, "{key}")?;
        file.sync_all()?;
        Ok((Self { path }, key))
    }
}

impl Drop for ApiKeyFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn apply_auth(command: &mut Command, key_file: &Path) {
    command
        .arg("--api-key-file")
        .arg(key_file)
        .env_remove("LLAMA_API_KEY")
        .env_remove("LLAMA_ARG_API_KEY_FILE");
}

/// Read the OS-assigned port from llama-server's startup log. `--port 0` lets
/// the child bind atomically, avoiding Lore's old bind/read/drop/re-bind race.
fn listening_port(log_path: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(log_path).ok()?;
    let parse_after = |marker: &str| -> Option<u16> {
        let start = text.rfind(marker)? + marker.len();
        let digits: String = text[start..]
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect();
        let port = digits.parse::<u16>().ok()?;
        (port != 0).then_some(port)
    };
    parse_after("server is listening on http://127.0.0.1:")
        .or_else(|| parse_after("http://127.0.0.1:"))
}

/// Terminates the child tree when dropped: a Windows Job Object
/// (`KILL_ON_JOB_CLOSE`) or a Unix process group. Call
/// [`configure_child_process`] before spawning the child.
pub struct JobGuard {
    #[cfg(target_os = "windows")]
    handle: isize,
    #[cfg(unix)]
    pgid: i32,
    #[cfg(unix)]
    armed: bool,
}

impl JobGuard {
    /// Stop signaling the process group (used after the child was reaped).
    pub fn disarm(&mut self) {
        #[cfg(unix)]
        {
            self.armed = false;
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for JobGuard {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle as _);
        }
    }
}

#[cfg(unix)]
impl Drop for JobGuard {
    fn drop(&mut self) {
        if self.armed {
            unsafe {
                libc::kill(-self.pgid, libc::SIGKILL);
            }
        }
    }
}

/// Put the child into its own process group on Unix so `JobGuard` can
/// terminate it together with helpers such as Docling workers. No-op on
/// Windows, where Job Objects are used instead.
pub fn configure_child_process(command: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// Attach `child` to an owned Job Object (Windows) or process-group guard
/// (Unix) so it and its descendants are terminated when the guard is dropped.
pub fn attach_job_object(child: &std::process::Child) -> Option<JobGuard> {
    #[cfg(target_os = "windows")]
    {
        let guard = setup_job_object(child.as_raw_handle()).map(|handle| JobGuard { handle });
        if guard.is_none() {
            eprintln!(
                "warning: could not attach llama-server to a Windows Job Object; process-tree cleanup on exit is degraded"
            );
        }
        guard
    }
    #[cfg(unix)]
    {
        Some(JobGuard {
            pgid: child.id() as i32,
            armed: true,
        })
    }
    #[cfg(not(any(target_os = "windows", unix)))]
    {
        let _ = child;
        None
    }
}

#[cfg(target_os = "windows")]
fn setup_job_object(process: std::os::windows::io::RawHandle) -> Option<isize> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }

        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        // Allow an explicitly detached helper (the warm Docling worker) to
        // outlive the sidecar process it was started by; ordinary children are
        // still terminated with the job because they do not request breakaway.
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;

        let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            size,
        ) == 0
        {
            CloseHandle(job);
            return None;
        }

        if AssignProcessToJobObject(job, process) == 0 {
            CloseHandle(job);
            return None;
        }

        Some(job as isize)
    }
}

fn parse_embeddings(
    response: &serde_json::Value,
    expected: usize,
) -> Result<Vec<Vec<f32>>, InferError> {
    let data = response["data"]
        .as_array()
        .ok_or_else(|| InferError::Msg("embedding response has no data".into()))?;
    if data.len() != expected {
        return Err(InferError::Msg(format!(
            "expected {expected} embeddings, got {}",
            data.len()
        )));
    }

    let mut vectors: Vec<Option<Vec<f32>>> = vec![None; expected];
    for (pos, item) in data.iter().enumerate() {
        let index = match item.get("index").and_then(|value| value.as_u64()) {
            Some(idx) => usize::try_from(idx)
                .map_err(|_| InferError::Msg("embedding index out of range".into()))?,
            None => pos,
        };
        let slot = vectors.get_mut(index).ok_or_else(|| {
            InferError::Msg(format!(
                "embedding index {index} out of range (expected < {expected})"
            ))
        })?;
        if slot.is_some() {
            return Err(InferError::Msg(format!(
                "duplicate embedding index {index}"
            )));
        }
        let values = item["embedding"]
            .as_array()
            .ok_or_else(|| InferError::Msg("embedding item is not an array".into()))?;
        let mut vector = Vec::with_capacity(values.len());
        for value in values {
            let number = value
                .as_f64()
                .ok_or_else(|| InferError::Msg("embedding contains a non-number".into()))?;
            vector.push(number as f32);
        }
        if vector.is_empty() {
            return Err(InferError::Msg("embedding vector is empty".into()));
        }
        *slot = Some(vector);
    }
    vectors
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            item.ok_or_else(|| InferError::Msg(format!("missing embedding at index {index}")))
        })
        .collect()
}

fn post_json(
    agent: &ureq::Agent,
    url: &str,
    api_key: &str,
    timeout: Duration,
    payload: serde_json::Value,
    context: &str,
) -> Result<serde_json::Value, InferError> {
    let response = agent
        .post(url)
        .header("Authorization", format!("Bearer {api_key}"))
        .config()
        .timeout_global(Some(timeout))
        .build()
        .send_json(payload)
        .map_err(|error| InferError::Msg(format!("{context}: {error}")))?;
    let status = response.status();
    if !status.is_success() {
        use std::io::Read as _;
        let code = status.as_u16();
        let mut body = String::new();
        let _ = response
            .into_body()
            .into_reader()
            .take(1024)
            .read_to_string(&mut body);
        let body = body.trim();
        return if body.is_empty() {
            Err(InferError::Msg(format!("{context}: HTTP {code}")))
        } else {
            Err(InferError::Msg(format!("{context}: HTTP {code}: {body}")))
        };
    }
    response
        .into_body()
        .read_json()
        .map_err(|error| InferError::Msg(format!("{context}: {error}")))
}

fn image_chat_payload(
    model: Option<&str>,
    url: &str,
    prompt: &str,
    sampling: &ImageSampling,
) -> serde_json::Value {
    let mut payload = json!({
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": prompt },
                { "type": "image_url", "image_url": { "url": url } }
            ]
        }],
        "stream": true,
        "max_tokens": sampling.max_tokens,
        "temperature": sampling.temperature,
        "chat_template_kwargs": { "enable_thinking": false },
        // PaddleOCR-VL GGUF emits this literal end-of-sentence marker in
        // addition to the model EOS token; stop on both.
        "stop": ["<|end_of_sentence|>"]
    });
    if let Some(model) = model {
        payload["model"] = json!(model);
    }
    if let Some(top_p) = sampling.top_p {
        payload["top_p"] = json!(top_p);
    }
    if let Some(repeat_penalty) = sampling.repeat_penalty {
        payload["repeat_penalty"] = json!(repeat_penalty);
    }
    if let Some(dry_multiplier) = sampling.dry_multiplier {
        payload["dry_multiplier"] = json!(dry_multiplier);
    }
    if let Some(dry_base) = sampling.dry_base {
        payload["dry_base"] = json!(dry_base);
    }
    if let Some(dry_allowed_length) = sampling.dry_allowed_length {
        payload["dry_allowed_length"] = json!(dry_allowed_length);
    }
    if let Some(dry_penalty_last_n) = sampling.dry_penalty_last_n {
        payload["dry_penalty_last_n"] = json!(dry_penalty_last_n);
    }
    if !sampling.dry_sequence_breakers.is_empty() {
        payload["dry_sequence_breakers"] = json!(sampling.dry_sequence_breakers);
    }
    payload
}

fn stream_chat_completion(
    agent: &ureq::Agent,
    url: &str,
    api_key: &str,
    payload: serde_json::Value,
    timeout: Duration,
    context: &str,
) -> Result<String, InferError> {
    let response = agent
        .post(url)
        .header("Authorization", format!("Bearer {api_key}"))
        .config()
        .timeout_global(Some(timeout))
        .build()
        .send_json(payload)
        .map_err(|error| InferError::Msg(format!("{context}: {error}")))?;
    let status = response.status();
    if !status.is_success() {
        use std::io::Read as _;
        let code = status.as_u16();
        let mut body = String::new();
        let _ = response
            .into_body()
            .into_reader()
            .take(1024)
            .read_to_string(&mut body);
        let body = body.trim();
        return if body.is_empty() {
            Err(InferError::Msg(format!("{context}: HTTP {code}")))
        } else {
            Err(InferError::Msg(format!("{context}: HTTP {code}: {body}")))
        };
    }

    let reader = std::io::BufReader::new(response.into_body().into_reader());
    let mut content = String::new();
    let mut chars: Vec<char> = Vec::new();
    let mut finish_reason: Option<String> = None;
    let mut next_compression_check = 600usize;
    for line in reader.lines() {
        let line = line.map_err(|error| InferError::Msg(format!("{context}: {error}")))?;
        let line = line.trim();
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data == "[DONE]" {
            break;
        }
        let value: serde_json::Value = serde_json::from_str(data)
            .map_err(|error| InferError::Msg(format!("{context}: {error}")))?;
        if let Some(error) = value.get("error") {
            let message = error["message"].as_str().unwrap_or("stream error");
            return Err(InferError::Msg(format!("{context}: {message}")));
        }
        let Some(choice) = value.get("choices").and_then(|choices| choices.get(0)) else {
            continue;
        };
        if let Some(delta) = choice
            .get("delta")
            .and_then(|delta| delta.get("content"))
            .and_then(|content| content.as_str())
            && !delta.is_empty()
        {
            content.push_str(delta);
            chars.extend(delta.chars());
            let check_compression = chars.len() > 600 && chars.len() >= next_compression_check;
            if check_compression {
                next_compression_check = chars.len().saturating_add(64);
            }
            if let Some(reason) = streaming_loop_reason_inner(&chars, &content, check_compression) {
                return Err(InferError::Msg(format!("streaming loop aborted: {reason}")));
            }
        }
        if let Some(reason) = choice.get("finish_reason").and_then(|value| value.as_str()) {
            if reason == "length" {
                return Err(InferError::Msg(
                    "model response was truncated at max_tokens (finish_reason=length)".into(),
                ));
            }
            finish_reason = Some(reason.to_string());
        }
    }
    let text = content.trim().to_string();
    if text.is_empty() {
        return Err(InferError::Msg("model returned an empty completion".into()));
    }
    if let Some(reason) = streaming_loop_reason(&chars, &text) {
        return Err(InferError::Msg(format!("streaming loop aborted: {reason}")));
    }
    if let Some(reason) = detect_generation_loop(&text) {
        return Err(InferError::Msg(format!(
            "model response rejected: {reason} (finish_reason={})",
            finish_reason.as_deref().unwrap_or("none")
        )));
    }
    Ok(text)
}

/// Online loop detector for SSE deltas. It checks the growing tail for a
/// 12–120 character block repeated 4+ times, 5+ repeated non-separator lines,
/// and (after 600 chars) a degenerate LZ77 ratio on the trailing 400 chars.
fn streaming_loop_reason(chars: &[char], content: &str) -> Option<String> {
    streaming_loop_reason_inner(chars, content, true)
}

fn streaming_loop_reason_inner(
    chars: &[char],
    content: &str,
    check_compression: bool,
) -> Option<String> {
    let len = chars.len();
    if len >= 48 {
        let max_period = 120.min(len / 4);
        for period in 12..=max_period {
            let unit = &chars[len - period..];
            if unit.iter().filter(|ch| ch.is_alphanumeric()).count() < 4 {
                continue;
            }
            let mut repeated = 1usize;
            let mut end = len - period;
            while end >= period && &chars[end - period..end] == unit {
                repeated += 1;
                end -= period;
                if repeated >= 4 {
                    return Some(format!(
                        "a {period}-character tail block repeated {repeated} times"
                    ));
                }
            }
        }
    }

    let mut previous: Option<&str> = None;
    let mut repeats = 0usize;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_markdown_separator(trimmed) {
            continue;
        }
        if previous == Some(trimmed) {
            repeats += 1;
        } else {
            previous = Some(trimmed);
            repeats = 1;
        }
        if repeats >= 5 {
            return Some(format!(
                "repeated line {:?} occurred {repeats} times",
                trimmed.chars().take(60).collect::<String>()
            ));
        }
    }

    if check_compression && len > 600 {
        let tail: String = chars[len - 400..].iter().collect();
        let ratio = trailing_lz77_ratio(&tail);
        if ratio < 0.18 {
            return Some(format!(
                "trailing 400-char LZ77 ratio {ratio:.3} fell below 0.18"
            ));
        }
    }
    None
}

fn trailing_lz77_ratio(text: &str) -> f32 {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return 1.0;
    }
    let mut encoded = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        let mut best = 0usize;
        if index + 3 <= bytes.len() {
            for start in 0..index {
                let mut length = 0usize;
                while length < 258
                    && index + length < bytes.len()
                    && start + length < index
                    && bytes[start + length] == bytes[index + length]
                {
                    length += 1;
                }
                if length > best {
                    best = length;
                }
            }
        }
        if best >= 3 {
            encoded += 3;
            index += best;
        } else {
            encoded += 1;
            index += 1;
        }
    }
    encoded as f32 / bytes.len() as f32
}

const RERANK_CANARY_QUERY: &str = "Plants make food from sunlight";
const RERANK_CANARY_DOCUMENTS: [&str; 2] = [
    "Plants use sunlight, water and carbon dioxide to make food through photosynthesis.",
    "The treaty was signed in Paris after the war ended.",
];
const RERANK_CANARY_MIN_POSITIVE: f32 = 0.1;

/// A working cross-encoder scores the trivially matching pair above 0.1 and
/// clearly above the unrelated pair. Collapsed ~1e-21 scores or an inverted
/// ordering mean the GGUF is incompatible (for example missing
/// `cls.output.weight`) and the model must be refused.
fn validate_reranker_canary(scores: &[f32]) -> Result<(), String> {
    let [positive, negative] = scores else {
        return Err(format!("expected 2 canary scores, got {}", scores.len()));
    };
    if !positive.is_finite() || !negative.is_finite() {
        return Err(format!(
            "non-finite canary scores (matching {positive}, unrelated {negative}); \
             this model may be missing cls.output.weight or incompatible with llama.cpp"
        ));
    }
    if *positive <= RERANK_CANARY_MIN_POSITIVE || positive <= negative {
        return Err(format!(
            "matching pair scored {positive:.6}, unrelated pair scored {negative:.6}; \
             require matching > {RERANK_CANARY_MIN_POSITIVE} and matching > unrelated \
             (this model may be missing cls.output.weight or incompatible with llama.cpp)"
        ));
    }
    Ok(())
}

fn parse_rerank(response: &serde_json::Value, expected: usize) -> Result<Vec<f32>, InferError> {
    let results = response["results"]
        .as_array()
        .ok_or_else(|| InferError::Msg("rerank response has no results".into()))?;
    if expected > 0 && results.is_empty() {
        return Err(InferError::Msg("rerank response had no results".into()));
    }
    let mut scores = vec![f32::NEG_INFINITY; expected];
    let mut seen = vec![false; expected];
    for item in results {
        let index = item["index"]
            .as_u64()
            .ok_or_else(|| InferError::Msg("rerank result is missing an index".into()))?
            as usize;
        if index >= expected {
            return Err(InferError::Msg(format!(
                "rerank result index {index} is out of range for {expected} documents"
            )));
        }
        if seen[index] {
            return Err(InferError::Msg(format!(
                "rerank response contained duplicate index {index}"
            )));
        }
        let score = item["relevance_score"]
            .as_f64()
            .or_else(|| item["score"].as_f64())
            .ok_or_else(|| InferError::Msg("rerank result is missing a numeric score".into()))?;
        if !score.is_finite() {
            return Err(InferError::Msg("rerank result score is not finite".into()));
        }
        seen[index] = true;
        scores[index] = score as f32;
    }
    Ok(scores)
}

fn parse_completion(response: &serde_json::Value) -> Result<String, InferError> {
    let choice = &response["choices"][0];
    if choice["finish_reason"].as_str() == Some("length") {
        return Err(InferError::Msg(
            "model response was truncated at max_tokens (finish_reason=length)".to_string(),
        ));
    }
    let text = choice["message"]["content"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    if text.is_empty() {
        return Err(InferError::Msg(
            "model returned an empty completion".to_string(),
        ));
    }
    if let Some(loop_reason) = detect_generation_loop(&text) {
        return Err(InferError::Msg(format!(
            "model response rejected: {loop_reason}"
        )));
    }
    Ok(text)
}

fn is_markdown_separator(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.contains('-')
        && trimmed
            .chars()
            .all(|ch| matches!(ch, '|' | '-' | ':' | ' '))
}

/// Detect degenerate autoregressive repetition in a completed response. This
/// is a post-response backstop for non-streaming calls (rescue, captions,
/// summaries): consecutive repeated lines and periodic character blocks are
/// rejected instead of being persisted as corrupted text.
fn detect_generation_loop(text: &str) -> Option<String> {
    let mut previous: Option<&str> = None;
    let mut repeated_lines = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_markdown_separator(trimmed) {
            continue;
        }
        if previous == Some(trimmed) {
            repeated_lines += 1;
        } else {
            previous = Some(trimmed);
            repeated_lines = 1;
        }
        if repeated_lines >= 5 {
            return Some(format!(
                "repeated line {:?} occurred {repeated_lines} times",
                trimmed.chars().take(60).collect::<String>()
            ));
        }
    }

    let chars: Vec<char> = text.chars().collect();
    let max_period = 120.min(chars.len() / 4);
    for period in 12..=max_period {
        let mut run = 1usize;
        let mut i = 0usize;
        while i + 2 * period <= chars.len() {
            if chars[i..i + period] == chars[i + period..i + 2 * period] {
                run += 1;
                if run >= 4 {
                    return Some(format!("a {period}-character block repeated {run} times"));
                }
                i += period;
            } else {
                run = 1;
                i += 1;
            }
        }
    }
    None
}

pub fn default_llama_server() -> Option<PathBuf> {
    let name = if cfg!(target_os = "windows") {
        "llama-server.exe"
    } else {
        "llama-server"
    };

    if let Ok(explicit) = std::env::var("LORE_LLAMA_SERVER") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }

    let bundled = bundled_llama_server(name);

    // Runtimes installed from the Models screen (lore-core::runtime).
    if let Some(root) = user_runtime_root()
        && let Some(path) = runtime_server_in(&root, name, bundled.as_deref())
    {
        return Some(path);
    }

    if let Some(path) = bundled {
        return Some(path);
    }

    // Deliberately no current-directory search: running `lore` inside an
    // untrusted folder must not execute that folder's binaries. Development
    // builds still find `tools/llama` through the executable's parents.
    None
}

fn bundled_llama_server(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut cursor = exe.parent().map(Path::to_path_buf);
    for _ in 0..4 {
        let Some(dir) = cursor else { break };
        let candidate = dir.join("tools").join("llama").join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        cursor = dir.parent().map(Path::to_path_buf);
    }
    None
}

/// `%LOCALAPPDATA%\Lore\runtimes\llama`, or `LORE_RUNTIMES_DIR` for tests and
/// portable setups. Kept in sync with `lore_core::runtime::runtime_root`.
fn user_runtime_root() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("LORE_RUNTIMES_DIR") {
        return Some(PathBuf::from(explicit));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return Some(
                PathBuf::from(local)
                    .join("Lore")
                    .join("runtimes")
                    .join("llama"),
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        return std::env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Lore")
                .join("runtimes")
                .join("llama")
        });
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        return std::env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("lore")
                .join("runtimes")
                .join("llama")
        });
    }
    #[allow(unreachable_code)]
    None
}

/// The `active` pointer wins; otherwise prefer the newest CUDA build, then
/// CUDA 12, then CPU. Ignored folders (`*.partial`, `*.old`) never qualify.
fn unsupported_macos_runtime(id: &str) -> bool {
    cfg!(target_os = "macos") && id.contains("macos-x64")
}

fn is_bundled_runtime_id(id: &str, is_macos: bool, is_windows: bool) -> bool {
    (is_macos && (id.contains("macos-arm64") || id.contains("metal")))
        || (is_windows && id.ends_with("-cpu"))
}

fn runtime_server_in(root: &Path, name: &str, bundled: Option<&Path>) -> Option<PathBuf> {
    if let Ok(text) = std::fs::read_to_string(root.join("active")) {
        let id = text.trim();
        if !id.is_empty() && !unsupported_macos_runtime(id) {
            let candidate = root.join(id).join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
            // On Windows (CPU) and macOS (Metal), activating the bundled runtime
            // writes its ID to `active` even though the binary lives under
            // `tools/llama` rather than `root`. Honor it instead of falling back
            // to an installed CUDA build.
            if is_bundled_runtime_id(id, cfg!(target_os = "macos"), cfg!(target_os = "windows"))
                && let Some(bundled) = bundled
            {
                return Some(bundled.to_path_buf());
            }
        }
    }

    let mut best: Option<(u8, u32, PathBuf)> = None;
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        if id.starts_with('.')
            || id.contains(".partial")
            || id.ends_with(".old")
            || unsupported_macos_runtime(&id)
        {
            continue;
        }
        let candidate = dir.join(name);
        if !candidate.is_file() {
            continue;
        }
        let tag = id
            .split('b')
            .nth(1)
            .and_then(|rest| {
                rest.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .ok()
            })
            .unwrap_or(0);
        let key = (backend_rank(&id), u32::MAX - tag, candidate);
        if best
            .as_ref()
            .is_none_or(|current| key.0 < current.0 || (key.0 == current.0 && key.1 < current.1))
        {
            best = Some(key);
        }
    }
    best.map(|(_, _, path)| path)
}

fn backend_rank(id: &str) -> u8 {
    #[cfg(target_os = "macos")]
    {
        if id.contains("macos-x64") {
            // Intel Mac runtimes are no longer supported.
            return 3;
        }
        if id.contains("macos-arm64") || id.contains("metal") {
            0
        } else if id.contains("macos") {
            1
        } else {
            2
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        if id.contains("cuda13") || id.contains("cuda-13") {
            0
        } else if id.contains("cuda12") || id.contains("cuda-12") {
            1
        } else if id.contains("cpu") {
            2
        } else {
            3
        }
    }
}

#[cfg(test)]
mod runtime_tests {
    use super::*;

    fn server_file() -> &'static str {
        if cfg!(windows) {
            "llama-server.exe"
        } else {
            "llama-server"
        }
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn scan_prefers_the_best_backend_and_respects_the_active_pointer() {
        let root = std::env::temp_dir().join(format!("lore-runtime-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for id in [
            "llama-b100-cpu",
            "llama-b200-cuda12",
            "llama-b199-cuda13",
            "llama-b300-cuda13.partial",
        ] {
            std::fs::create_dir_all(root.join(id)).unwrap();
            std::fs::write(root.join(id).join(server_file()), b"stub").unwrap();
        }

        assert_eq!(
            runtime_server_in(&root, server_file(), None).unwrap(),
            root.join("llama-b199-cuda13").join(server_file())
        );

        std::fs::write(root.join("active"), "llama-b100-cpu").unwrap();
        assert_eq!(
            runtime_server_in(&root, server_file(), None).unwrap(),
            root.join("llama-b100-cpu").join(server_file())
        );

        #[cfg(windows)]
        {
            let bundled = root.join("tools").join("llama").join(server_file());
            std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
            std::fs::write(&bundled, b"stub").unwrap();
            std::fs::write(root.join("active"), "llama-b13171-cpu").unwrap();
            assert_eq!(
                runtime_server_in(&root, server_file(), Some(&bundled)).unwrap(),
                bundled
            );
        }

        assert!(is_bundled_runtime_id(
            "llama-b13171-macos-arm64",
            true,
            false
        ));
        assert!(is_bundled_runtime_id("llama-b13171-metal", true, false));
        assert!(!is_bundled_runtime_id("llama-b300-macos-x64", true, false));
        assert!(is_bundled_runtime_id("llama-b13171-cpu", false, true));
        assert!(!is_bundled_runtime_id("llama-b13171-cuda13", false, true));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn scan_prefers_apple_silicon_and_ignores_retired_intel_runtimes() {
        let root = std::env::temp_dir().join(format!("lore-runtime-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let native = "llama-b199-macos-arm64";
        let retired = "llama-b300-macos-x64";
        for id in [native, retired] {
            std::fs::create_dir_all(root.join(id)).unwrap();
            std::fs::write(root.join(id).join(server_file()), b"stub").unwrap();
        }

        assert_eq!(
            runtime_server_in(&root, server_file(), None).unwrap(),
            root.join(native).join(server_file())
        );

        // A stale active pointer to a retired Intel runtime is ignored.
        std::fs::write(root.join("active"), retired).unwrap();
        assert_eq!(
            runtime_server_in(&root, server_file(), None).unwrap(),
            root.join(native).join(server_file())
        );

        // Activating the bundled Apple Silicon build selects tools/llama even
        // when an older runtime is installed under user_runtime_root.
        let bundled = root.join("tools").join("llama").join(server_file());
        std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        std::fs::write(&bundled, b"stub").unwrap();
        std::fs::write(root.join("active"), "llama-b13171-macos-arm64").unwrap();
        assert_eq!(
            runtime_server_in(&root, server_file(), Some(&bundled)).unwrap(),
            bundled
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod key_tests {
    #[test]
    fn keys_have_256_bits_of_os_randomness() {
        let first = super::random_api_key().unwrap();
        let second = super::random_api_key().unwrap();
        assert_eq!(first.len(), 64);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn api_key_file_is_removed_after_startup_guard_drops() {
        let (file, key) = super::ApiKeyFile::create().unwrap();
        let path = file.path.clone();
        assert!(path.is_file());
        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), key);
        drop(file);
        assert!(!path.exists());
    }

    #[test]
    fn auth_arguments_use_a_key_file_not_the_command_line_key() {
        let mut command = std::process::Command::new("llama-server");
        super::apply_auth(&mut command, std::path::Path::new("lore-key.txt"));
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|arg| arg == "--api-key-file"));
        assert!(!args.iter().any(|arg| arg == "--api-key"));
    }

    #[test]
    fn assigned_port_is_read_from_the_startup_log() {
        let path = super::unique_log_path("port-test");
        std::fs::write(
            &path,
            "load_tensors: done\nsrv  llama_server: listening on http://127.0.0.1:54321\n",
        )
        .unwrap();
        assert_eq!(super::listening_port(&path), Some(54321));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn port_zero_and_missing_log_do_not_produce_a_port() {
        let path = super::unique_log_path("port-test-zero");
        std::fs::write(&path, "args: --host 127.0.0.1 --port 0\n").unwrap();
        assert_eq!(super::listening_port(&path), None);
        std::fs::remove_file(&path).ok();
        assert_eq!(super::listening_port(std::path::Path::new("missing")), None);
    }

    #[test]
    fn parse_embeddings_orders_results_by_index_and_rejects_bad_indices() {
        let reordered = serde_json::json!({
            "data": [
                { "index": 1, "embedding": [3.0, 4.0] },
                { "index": 0, "embedding": [1.0, 2.0] }
            ]
        });
        assert_eq!(
            super::parse_embeddings(&reordered, 2).unwrap(),
            vec![vec![1.0, 2.0], vec![3.0, 4.0]]
        );

        let duplicate = serde_json::json!({
            "data": [
                { "index": 0, "embedding": [1.0, 2.0] },
                { "index": 0, "embedding": [3.0, 4.0] }
            ]
        });
        assert!(super::parse_embeddings(&duplicate, 2).is_err());

        let out_of_range = serde_json::json!({
            "data": [{ "index": 2, "embedding": [1.0, 2.0] }]
        });
        assert!(super::parse_embeddings(&out_of_range, 1).is_err());
    }

    #[test]
    fn reranker_canary_accepts_clear_match_and_rejects_collapsed_or_inverted_scores() {
        assert!(super::validate_reranker_canary(&[0.92, 0.01]).is_ok());
        assert!(super::validate_reranker_canary(&[0.1001, 0.0]).is_ok());

        // Collapsed third-party GGUF (both ~1e-21) is refused.
        let collapsed = super::validate_reranker_canary(&[1e-21, 1e-21]).unwrap_err();
        assert!(collapsed.contains("matching pair scored"), "{collapsed}");
        // Threshold boundary: 0.1 itself is not enough.
        assert!(super::validate_reranker_canary(&[0.1, 0.0]).is_err());
        assert!(super::validate_reranker_canary(&[0.05, 0.0]).is_err());
        // Inverted ordering is refused even above the numeric floor.
        let inverted = super::validate_reranker_canary(&[0.4, 0.4]).unwrap_err();
        assert!(inverted.contains("unrelated pair scored"), "{inverted}");
        assert!(super::validate_reranker_canary(&[0.3, 0.8]).is_err());
        // Missing/non-finite scores fail safely.
        assert!(super::validate_reranker_canary(&[0.9]).is_err());
        assert!(super::validate_reranker_canary(&[f32::INFINITY, 0.0]).is_err());
        assert!(super::validate_reranker_canary(&[f32::NAN, 0.0]).is_err());
    }

    #[test]
    fn completion_parser_rejects_truncation_and_repetition_loops() {
        let ok = serde_json::json!({
            "choices": [{"finish_reason": "stop", "message": {"content": "Normal transcription.\nSecond line."}}]
        });
        assert_eq!(
            super::parse_completion(&ok).unwrap(),
            "Normal transcription.\nSecond line."
        );

        let truncated = serde_json::json!({
            "choices": [{"finish_reason": "length", "message": {"content": "partial output"}}]
        });
        let error = super::parse_completion(&truncated).unwrap_err().to_string();
        assert!(error.contains("finish_reason=length"), "{error}");

        let repeated_line = "Die Schülerinnen und Schüler arbeiten in Gruppen.\n".repeat(6);
        let looped = serde_json::json!({
            "choices": [{"finish_reason": "stop", "message": {"content": repeated_line}}]
        });
        let error = super::parse_completion(&looped).unwrap_err().to_string();
        assert!(error.contains("repeated line"), "{error}");

        let repeated_block = "Guten Morgen, liebe Klasse! ".repeat(5);
        let looped = serde_json::json!({
            "choices": [{"finish_reason": "stop", "message": {"content": repeated_block}}]
        });
        let error = super::parse_completion(&looped).unwrap_err().to_string();
        assert!(error.contains("character block repeated"), "{error}");

        // Markdown table separators and ordinary prose must not be flagged.
        let table = "| a | b |\n|---|---|\n|---|---|\n|---|---|\n|---|---|\n|---|---|\n1 | 2";
        assert!(super::detect_generation_loop(table).is_none(), "{table}");
        assert!(
            super::detect_generation_loop(
                "Ein ganz normaler Text mit Wiederholung und Absatz.\n\nZweiter Absatz."
            )
            .is_none()
        );
    }

    #[test]
    fn streaming_guard_aborts_tail_periods_lines_and_low_compression() {
        let block = "Die Klasse arbeitet. ";
        let periodic = block.repeat(5);
        let chars: Vec<char> = periodic.chars().collect();
        let reason = super::streaming_loop_reason(&chars, &periodic).unwrap();
        assert!(reason.contains("tail block repeated"), "{reason}");

        let lines = "Die Schüler lesen den Text und vergleichen anschließend die Ergebnisse \
            mit ihren Partnerinnen und Partnern im Klassenzimmer.\n"
            .repeat(5);
        let chars: Vec<char> = lines.chars().collect();
        let reason = super::streaming_loop_reason(&chars, &lines).unwrap();
        assert!(reason.contains("repeated line"), "{reason}");

        // Normal prose over 600 chars must not trigger the compression or
        // periodicity triggers.
        let normal = "Die Teilnehmerinnen und Teilnehmer diskutierten am Dienstag \
            ausführlich über die Ursachen und Folgen der politischen Veränderungen. \
            Anschließend verglichen sie die Quellen und notierten offene Fragen. \
            Der Ausschuss vertagte die Abstimmung auf den kommenden Donnerstag, \
            weil noch mehrere Gutachten fehlten und die Fraktionen unterschiedliche \
            Fristen für die Stellungnahme beantragt hatten. Ein Sprecher erklärte, \
            dass die Verwaltung bis dahin die Kosten für die Sanierung der Turnhalle \
            neu berechnen und den Entwurf für den Haushalt vorlegen werde. \
            Die Bürgerinnen und Bürger können ihre Anmerkungen schriftlich einreichen \
            oder in der nächsten Sitzung des Rates persönlich vortragen. ";
        assert!(normal.chars().count() > 600);
        let chars: Vec<char> = normal.chars().collect();
        assert!(
            super::streaming_loop_reason(&chars, normal).is_none(),
            "normal prose was flagged"
        );

        // A degenerate repeated tail past 600 chars is caught even when it is
        // made of short blocks below the periodic checker's alphanumeric bar.
        let long = format!(
            "{}\n{}",
            "Ein längerer Absatz mit normalem Inhalt. ".repeat(14),
            "aaaaaaaaaa".repeat(40)
        );
        let chars: Vec<char> = long.chars().collect();
        assert!(super::streaming_loop_reason(&chars, &long).is_some());
    }

    #[test]
    fn image_payload_carries_hardened_dry_and_top_p_fields() {
        let sampling = super::ImageSampling {
            max_tokens: 1024,
            temperature: 0.15,
            top_p: Some(0.9),
            repeat_penalty: Some(1.0),
            dry_multiplier: Some(0.8),
            dry_base: Some(1.75),
            dry_allowed_length: Some(4),
            dry_penalty_last_n: Some(512),
            dry_sequence_breakers: vec!["␞".into()],
            timeout: std::time::Duration::from_secs(30),
        };
        let payload = super::image_chat_payload(
            Some("vision"),
            "data:image/png;base64,AA==",
            "OCR:",
            &sampling,
        );
        assert_eq!(payload["stream"], true);
        assert!((payload["temperature"].as_f64().unwrap() - 0.15).abs() < 1e-6);
        assert!((payload["top_p"].as_f64().unwrap() - 0.9).abs() < 1e-6);
        assert!((payload["dry_multiplier"].as_f64().unwrap() - 0.8).abs() < 1e-6);
        assert_eq!(payload["dry_sequence_breakers"][0], "␞");
        assert_eq!(payload["model"], "vision");
        assert_eq!(payload["stop"], serde_json::json!(["<|end_of_sentence|>"]));
    }

    #[test]
    fn stream_chat_completion_parses_sse_and_rejects_length_finish() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        use std::time::Duration;

        fn serve_once(body: &'static str) -> (String, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let handle = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                // Drain the full request (headers + Content-Length body) before
                // replying. Closing a socket with unread request bytes sends RST
                // on Windows, which can abort the client read before it sees the
                // complete body.
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                let mut body_start = None;
                let mut content_length = 0usize;
                while let Ok(read) = stream.read(&mut buffer) {
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..read]);
                    if body_start.is_none()
                        && let Some(header_end) =
                            request.windows(4).position(|window| window == b"\r\n\r\n")
                    {
                        body_start = Some(header_end + 4);
                        let headers = String::from_utf8_lossy(&request[..header_end]);
                        content_length = headers
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                if name.eq_ignore_ascii_case("content-length") {
                                    value.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                    }
                    if let Some(start) = body_start
                        && request.len() >= start + content_length
                    {
                        break;
                    }
                }
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
            });
            (format!("http://{address}/v1/chat/completions"), handle)
        }

        let ok_body = "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"},\"finish_reason\":null}]}\n\n\
            data: {\"choices\":[{\"delta\":{\"content\":\"world.\"},\"finish_reason\":\"stop\"}]}\n\n\
            data: [DONE]\n\n";
        let (url, handle) = serve_once(ok_body);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let text = super::stream_chat_completion(
            &agent,
            &url,
            "test-key",
            serde_json::json!({"stream": true}),
            Duration::from_secs(5),
            "test",
        )
        .unwrap();
        assert_eq!(text, "Hello world.");
        handle.join().unwrap();

        let length_body = "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"},\"finish_reason\":\"length\"}]}\n\n\
            data: [DONE]\n\n";
        let (url, handle) = serve_once(length_body);
        let error = super::stream_chat_completion(
            &agent,
            &url,
            "test-key",
            serde_json::json!({"stream": true}),
            Duration::from_secs(5),
            "test",
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("finish_reason=length"), "{error}");
        handle.join().unwrap();
    }

    #[test]
    fn router_memory_estimator_applies_runtime_overhead() {
        const MB: u64 = 1024 * 1024;
        assert_eq!(super::router_file_bytes_to_estimated_mb(0), 0);
        assert_eq!(super::router_file_bytes_to_estimated_mb(6_000 * MB), 7_800);
        // Official PaddleOCR-VL 1.8 BF16 weights + mmproj total 1,817,539,296 B
        // on disk (935,768,736 + 881,770,560); at 1.3x runtime overhead it
        // estimates 2,253 MB.
        assert_eq!(
            super::router_file_bytes_to_estimated_mb(1_817_539_296),
            2_253
        );
        // Qwen3-VL 8B (~5.9 GB on disk, 4795 + 1105 MB files) estimates
        // ~7.67 GB; together with PaddleOCR-VL 1.8 BF16 (~2.25 GB) it exceeds
        // the 16 GB Mac budget (8500 MB), so Paddle is evicted before loading it.
        let helper_mb = super::router_file_bytes_to_estimated_mb(5_900 * MB);
        let paddle_mb = super::router_file_bytes_to_estimated_mb(1_817_539_296);
        assert!(helper_mb <= 8500);
        assert!(helper_mb + paddle_mb > 8500);
    }

    #[test]
    fn router_model_status_estimates_memory_and_plans_lru_eviction() {
        let response = serde_json::json!({
            "data": [
                {
                    "id": "paddle",
                    "status": {
                        "value": "loaded",
                        "args": ["llama-server", "--model", "/missing/a.gguf", "--mmproj", "/missing/b.gguf"]
                    }
                },
                {
                    "id": "helper",
                    "status": {
                        "value": "unloaded",
                        "args": ["llama-server", "--model", "/missing/c.gguf"]
                    }
                }
            ]
        });
        let statuses = super::parse_router_model_statuses(&response);
        assert_eq!(statuses.len(), 2);
        assert!(statuses[0].loaded);
        assert!(!statuses[1].loaded);

        let statuses = vec![
            super::RouterModelStatus {
                id: "paddle".into(),
                loaded: true,
                estimated_mb: 1050,
            },
            super::RouterModelStatus {
                id: "embed".into(),
                loaded: true,
                estimated_mb: 2400,
            },
            super::RouterModelStatus {
                id: "helper".into(),
                loaded: false,
                estimated_mb: 5700,
            },
        ];
        // 2400 + 1050 + 5700 > 6500: evict the oldest model first, then the
        // next oldest until the requested helper fits.
        let lru = vec!["paddle".to_string(), "embed".to_string()];
        let evict = super::plan_router_evictions(&statuses, &lru, "helper", 5700, 6500);
        assert_eq!(evict, vec!["paddle".to_string(), "embed".to_string()]);

        // If only Paddle is loaded, it is evicted for the 8B helper.
        let only_paddle = vec![statuses[2].clone(), statuses[0].clone()];
        let evict = super::plan_router_evictions(&only_paddle, &lru, "helper", 5700, 6500);
        assert_eq!(evict, vec!["paddle".to_string()]);

        // Small embedding + reranker fit together within the budget.
        let small = vec![
            super::RouterModelStatus {
                id: "embed".into(),
                loaded: true,
                estimated_mb: 2400,
            },
            super::RouterModelStatus {
                id: "rerank".into(),
                loaded: false,
                estimated_mb: 640,
            },
        ];
        assert!(super::plan_router_evictions(&small, &lru, "rerank", 640, 6500).is_empty());
        // A zero budget disables explicit eviction.
        assert!(super::plan_router_evictions(&only_paddle, &lru, "helper", 5700, 0).is_empty());
    }

    #[test]
    fn router_budget_tiers_keep_small_search_models_and_evict_paddle_for_qwen() {
        // 1.3× estimates from the catalog file sizes:
        // qwen3-embedding-4b-q4 = 2381 MB, qwen3-reranker-4b-q4 = 2381 MB,
        // paddleocr-vl-1.8-bf16 = 1,817,539,296 B total (2,253 MB estimate),
        // qwen3vl-8b = 4795 + 1105 MB.
        let embed = 3_095u64;
        let rerank_4b = 3_095u64;
        let paddle = super::router_file_bytes_to_estimated_mb(1_817_539_296);
        assert_eq!(paddle, 2_253);
        let helper = 7_670u64;

        let status = |id: &str, loaded: bool, estimated_mb: u64| super::RouterModelStatus {
            id: id.into(),
            loaded,
            estimated_mb,
        };
        let lru = vec!["embed".to_string(), "rerank-4b".to_string()];
        let search_models = vec![
            status("embed", true, embed),
            status("rerank-4b", false, rerank_4b),
        ];
        // 16 GB unified Mac (8500 MB): Embedder 4B + opt-in Reranker 4B stay
        // warm together (3095 + 3095 = 6190 <= 8500).
        assert!(
            super::plan_router_evictions(&search_models, &lru, "rerank-4b", rerank_4b, 8_500)
                .is_empty()
        );
        // PaddleOCR-VL 1.8 BF16 + Qwen3-VL 8B (2253 + 7670 = 9923 > 8500)
        // evicts Paddle before Qwen loads, even without the CLI's explicit unload.
        let paddle_and_helper = vec![
            status("paddle", true, paddle),
            status("helper", false, helper),
        ];
        let evict = super::plan_router_evictions(
            &paddle_and_helper,
            &["paddle".to_string()],
            "helper",
            helper,
            8_500,
        );
        assert_eq!(evict, vec!["paddle".to_string()]);

        // 24 GB discrete GPU (20000 MB): Embedder 4B + Reranker 4B +
        // Qwen3-VL 8B all fit (3095 + 3095 + 7670 = 13860 <= 20000), so no
        // warm model is evicted for the rescue fallback.
        let all_three = vec![
            status("embed", true, embed),
            status("rerank-4b", true, rerank_4b),
            status("helper", false, helper),
        ];
        assert!(
            super::plan_router_evictions(&all_three, &lru, "helper", helper, 20_000).is_empty()
        );
    }
}
