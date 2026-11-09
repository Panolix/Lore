use std::net::TcpListener;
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

    #[error("llama-server not found. Run scripts/fetch-llama.ps1 or set LORE_LLAMA_SERVER")]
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
    pub pooling: Option<String>,
    pub parallel: Option<u32>,
    pub jinja: bool,
    pub spec_type: Option<String>,
    pub spec_draft_n_max: Option<u32>,
    pub reasoning: Option<String>,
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
            pooling: None,
            parallel: None,
            jinja: mode == Mode::Chat,
            spec_type: None,
            spec_draft_n_max: None,
            reasoning: None,
            mmproj: None,
        }
    }
}

/// One router process for every model.
///
/// `llama-server` started with `--models-preset` loads a model on first request
/// and evicts the least recently used one when `--models-max` is reached, so
/// Lore needs one URL instead of one process per model.
pub struct Router {
    child: Child,
    base: String,
    api_key: String,
    log_path: PathBuf,
    job: Option<isize>,
}

impl Router {
    pub fn start(
        binary: &Path,
        models_dir: &Path,
        preset_path: &Path,
        models_max: u32,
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

        let port = free_port()?;
        let api_key = random_api_key()?;
        let log_path = unique_log_path("router");
        let log = std::fs::File::create(&log_path)?;
        let log_err = log.try_clone()?;

        let mut command = Command::new(binary);
        command
            .arg("--api-key")
            .arg(&api_key)
            .arg("--models-dir")
            .arg(models_dir)
            .arg("--models-preset")
            .arg(preset_path)
            .arg("--models-max")
            .arg(models_max.to_string())
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("--jinja")
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }

        let child = command.spawn()?;
        #[cfg(target_os = "windows")]
        let job = setup_job_object(child.as_raw_handle());
        #[cfg(not(target_os = "windows"))]
        let job = None;

        let mut router = Self {
            child,
            base: format!("http://127.0.0.1:{port}"),
            api_key,
            log_path,
            job,
        };
        router.wait_ready(Duration::from_secs(300))?;
        Ok(router)
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    fn post(&self, path: &str) -> ureq::Request {
        ureq::post(&format!("{}{}", self.base, path))
            .set("Authorization", &format!("Bearer {}", self.api_key))
    }

    fn wait_ready(&mut self, timeout: Duration) -> Result<(), InferError> {
        let deadline = Instant::now() + timeout;
        let address = self
            .base
            .trim_start_matches("http://")
            .parse::<std::net::SocketAddr>()
            .map_err(|error| InferError::Msg(format!("bad router address: {error}")))?;

        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Err(InferError::Msg(format!(
                    "llama-server router exited with {status}; log: {}",
                    self.log_path.display()
                )));
            }
            if std::net::TcpStream::connect_timeout(&address, Duration::from_secs(1)).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        Err(InferError::Msg(format!(
            "llama-server router did not become ready in {}s; log: {}",
            timeout.as_secs(),
            self.log_path.display()
        )))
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
        let input: Vec<String> = texts
            .iter()
            .map(|text| format!("{query_prefix}{text}"))
            .collect();
        let response: serde_json::Value = self
            .post("/v1/embeddings")
            .timeout(Duration::from_secs(300))
            .send_json(json!({ "input": input, "model": model }))
            .map_err(|error| InferError::Msg(format!("embedding request failed: {error}")))?
            .into_json()?;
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
        let response: serde_json::Value = self
            .post("/rerank")
            .timeout(Duration::from_secs(300))
            .send_json(json!({ "query": query, "documents": documents, "model": model }))
            .map_err(|error| InferError::Msg(format!("rerank request failed: {error}")))?
            .into_json()?;
        parse_rerank(&response, documents.len())
    }

    pub fn chat(
        &self,
        model: &str,
        prompt: &str,
        max_tokens: u32,
        temperature: f32,
    ) -> Result<String, InferError> {
        let response: serde_json::Value = self
            .post("/v1/chat/completions")
            .timeout(Duration::from_secs(600))
            .send_json(json!({
                "model": model,
                "messages": [{ "role": "user", "content": prompt }],
                "max_tokens": max_tokens,
                "temperature": temperature,
                "chat_template_kwargs": { "enable_thinking": false }
            }))
            .map_err(|error| InferError::Msg(format!("chat request failed: {error}")))?
            .into_json()?;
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
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(image);
        let url = format!("data:{mime};base64,{encoded}");
        let response: serde_json::Value = self
            .post("/v1/chat/completions")
            .timeout(Duration::from_secs(600))
            .send_json(json!({
                "model": model,
                "messages": [{
                    "role": "user",
                    "content": [
                        { "type": "text", "text": prompt },
                        { "type": "image_url", "image_url": { "url": url } }
                    ]
                }],
                "max_tokens": max_tokens,
                "temperature": 0.1,
                "chat_template_kwargs": { "enable_thinking": false }
            }))
            .map_err(|error| InferError::Msg(format!("caption request failed: {error}")))?
            .into_json()?;
        parse_completion(&response)
    }
}

impl Drop for Router {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        #[cfg(target_os = "windows")]
        if let Some(job) = self.job.take() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(job as _);
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = self.job;

        let _ = std::fs::remove_file(&self.log_path);
    }
}

pub struct LlamaServer {
    child: Child,
    base: String,
    api_key: String,
    log_path: PathBuf,
    /// Windows job handle. Closing it kills the child, even if Lore is force-killed.
    job: Option<isize>,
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

        let port = free_port()?;
        let api_key = random_api_key()?;
        let log_path = unique_log_path("llama");
        let log = std::fs::File::create(&log_path)?;
        let log_err = log.try_clone()?;

        let mut command = Command::new(binary);
        command
            .arg("--api-key")
            .arg(&api_key)
            .arg("-m")
            .arg(model)
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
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

        if let Some(batch) = options.batch {
            command.arg("-b").arg(batch.to_string());
        }
        if let Some(ubatch) = options.ubatch {
            command.arg("-ub").arg(ubatch.to_string());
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

        let child = command.spawn()?;
        #[cfg(target_os = "windows")]
        let job = setup_job_object(child.as_raw_handle());
        #[cfg(not(target_os = "windows"))]
        let job = None;

        // A 20 GB vision model on a busy desktop can take several minutes to
        // map its weights. Scale the readiness limit with the file size.
        let size_mb = std::fs::metadata(model)
            .map(|meta| meta.len() / 1_000_000)
            .unwrap_or(0);
        let timeout = Duration::from_secs((120 + size_mb / 50).min(900));

        let mut server = Self {
            child,
            base: format!("http://127.0.0.1:{port}"),
            api_key,
            log_path,
            job,
        };

        server.wait_ready(timeout)?;
        Ok(server)
    }

    fn post(&self, path: &str) -> ureq::Request {
        ureq::post(&format!("{}{}", self.base, path))
            .set("Authorization", &format!("Bearer {}", self.api_key))
    }

    fn get(&self, path: &str) -> ureq::Request {
        ureq::get(&format!("{}{}", self.base, path))
            .set("Authorization", &format!("Bearer {}", self.api_key))
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    fn wait_ready(&mut self, timeout: Duration) -> Result<(), InferError> {
        let deadline = Instant::now() + timeout;

        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Err(InferError::Msg(format!(
                    "llama-server exited with {status}; log: {}",
                    self.log_path.display()
                )));
            }

            if self
                .get("/health")
                .timeout(Duration::from_secs(2))
                .call()
                .is_ok()
            {
                return Ok(());
            }

            std::thread::sleep(Duration::from_millis(500));
        }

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

        let response: serde_json::Value = self
            .post("/v1/embeddings")
            .timeout(Duration::from_secs(300))
            .send_json(json!({ "input": input, "model": "lore" }))
            .map_err(|error| InferError::Msg(format!("embedding request failed: {error}")))?
            .into_json()?;

        parse_embeddings(&response, texts.len())
    }

    /// Score every document against the query and return one score per
    /// document, in the caller's order. A document the server did not score
    /// gets `f32::NEG_INFINITY`, so it sinks without being dropped.
    pub fn rerank(&self, query: &str, documents: &[String]) -> Result<Vec<f32>, InferError> {
        if documents.is_empty() {
            return Ok(Vec::new());
        }

        let response: serde_json::Value = self
            .post("/rerank")
            .timeout(Duration::from_secs(300))
            .send_json(json!({ "query": query, "documents": documents }))
            .map_err(|error| InferError::Msg(format!("rerank request failed: {error}")))?
            .into_json()?;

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
        use base64::Engine as _;

        let encoded = base64::engine::general_purpose::STANDARD.encode(image);
        let url = format!("data:{mime};base64,{encoded}");

        let response: serde_json::Value = self
            .post("/v1/chat/completions")
            .timeout(Duration::from_secs(300))
            .send_json(json!({
                "messages": [{
                    "role": "user",
                    "content": [
                        { "type": "text", "text": prompt },
                        { "type": "image_url", "image_url": { "url": url } }
                    ]
                }],
                "max_tokens": max_tokens,
                "temperature": 0.1
            }))
            .map_err(|error| InferError::Msg(format!("caption request failed: {error}")))?
            .into_json()?;

        parse_completion(&response)
    }

    pub fn chat(&self, prompt: &str, max_tokens: u32) -> Result<String, InferError> {
        let response: serde_json::Value = self
            .post("/v1/chat/completions")
            .timeout(Duration::from_secs(300))
            .send_json(json!({
                "messages": [{ "role": "user", "content": prompt }],
                "max_tokens": max_tokens,
                "temperature": 0.2,
                // Qwen3.5 thinks by default; summaries want the answer only.
                // Templates that do not define the variable ignore it.
                "chat_template_kwargs": { "enable_thinking": false }
            }))
            .map_err(|error| InferError::Msg(format!("chat request failed: {error}")))?
            .into_json()?;

        parse_completion(&response)
    }
}

impl Drop for LlamaServer {
    fn drop(&mut self) {
        if let Ok(Some(_)) = self.child.try_wait() {
            // Already exited; still close the job handle.
        } else {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }

        #[cfg(target_os = "windows")]
        if let Some(job) = self.job.take() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(job as _);
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = self.job;

        let _ = std::fs::remove_file(&self.log_path);
    }
}

fn random_api_key() -> Result<String, InferError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| InferError::Msg(format!("OS randomness unavailable: {error}")))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn unique_log_path(kind: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("lore-{kind}-{}-{nanos}.log", std::process::id()))
}

fn free_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

#[cfg(target_os = "windows")]
fn setup_job_object(process: std::os::windows::io::RawHandle) -> Option<isize> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }

        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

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

    let mut vectors = Vec::with_capacity(data.len());
    for item in data {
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
        vectors.push(vector);
    }
    Ok(vectors)
}

fn parse_rerank(response: &serde_json::Value, expected: usize) -> Result<Vec<f32>, InferError> {
    let results = response["results"]
        .as_array()
        .ok_or_else(|| InferError::Msg("rerank response has no results".into()))?;
    let mut scores = vec![f32::NEG_INFINITY; expected];
    for item in results {
        let Some(index) = item["index"].as_u64() else {
            continue;
        };
        let index = index as usize;
        if index >= scores.len() {
            continue;
        }
        let score = item["relevance_score"]
            .as_f64()
            .or_else(|| item["score"].as_f64());
        if let Some(score) = score {
            scores[index] = score as f32;
        }
    }
    Ok(scores)
}

fn parse_completion(response: &serde_json::Value) -> Result<String, InferError> {
    let text = response["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    if text.is_empty() {
        return Err(InferError::Msg(
            "model returned an empty completion".to_string(),
        ));
    }
    Ok(text)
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

    if let Ok(exe) = std::env::current_exe() {
        let mut cursor = exe.parent().map(Path::to_path_buf);
        for _ in 0..4 {
            let Some(dir) = cursor else { break };
            let candidate = dir.join("tools").join("llama").join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
            cursor = dir.parent().map(Path::to_path_buf);
        }
    }

    // Deliberately no current-directory search: running `lore` inside an
    // untrusted folder must not execute that folder's binaries. Development
    // builds still find `tools/llama` through the executable's parents.
    None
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
}
