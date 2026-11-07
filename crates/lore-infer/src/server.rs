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

pub struct LlamaServer {
    child: Child,
    base: String,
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
        let log_path = std::env::temp_dir().join(format!("lore-llama-{port}.log"));
        let log = std::fs::File::create(&log_path)?;
        let log_err = log.try_clone()?;

        let mut command = Command::new(binary);
        command
            .arg("-m")
            .arg(model)
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("-c")
            .arg("8192")
            .arg("-ngl")
            .arg("99")
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));

        match mode {
            Mode::Embedding => {
                command.arg("--embedding").arg("--pooling").arg("last");
            }
            Mode::Rerank => {
                command.arg("--rerank").arg("--pooling").arg("rank");
            }
            Mode::Chat => {
                command.arg("--jinja");
            }
        }

        if let Some(mmproj) = mmproj {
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

        let mut server = Self {
            child,
            base: format!("http://127.0.0.1:{port}"),
            log_path,
            job,
        };

        server.wait_ready(Duration::from_secs(120))?;
        Ok(server)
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

            if ureq::get(&format!("{}/health", self.base))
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
        self.embed(texts, false)
    }

    pub fn embed_queries(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, InferError> {
        self.embed(texts, true)
    }

    fn embed(&self, texts: &[String], query: bool) -> Result<Vec<Vec<f32>>, InferError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let prefix = if query {
            "Instruct: Retrieve passages that answer the query\nQuery: "
        } else {
            ""
        };

        let input: Vec<String> = texts.iter().map(|text| format!("{prefix}{text}")).collect();

        let response: serde_json::Value = ureq::post(&format!("{}/v1/embeddings", self.base))
            .timeout(Duration::from_secs(300))
            .send_json(json!({ "input": input, "model": "lore" }))
            .map_err(|error| InferError::Msg(format!("embedding request failed: {error}")))?
            .into_json()?;

        let data = response["data"]
            .as_array()
            .ok_or_else(|| InferError::Msg("embedding response has no data".into()))?;

        if data.len() != texts.len() {
            return Err(InferError::Msg(format!(
                "expected {} embeddings, got {}",
                texts.len(),
                data.len()
            )));
        }

        let mut vectors = Vec::with_capacity(data.len());
        for item in data {
            let values = item["embedding"]
                .as_array()
                .ok_or_else(|| InferError::Msg("embedding item is not an array".into()))?;
            vectors.push(
                values
                    .iter()
                    .filter_map(|value| value.as_f64())
                    .map(|value| value as f32)
                    .collect::<Vec<f32>>(),
            );
        }

        Ok(vectors)
    }

    /// Score every document against the query and return one score per
    /// document, in the caller's order. A document the server did not score
    /// gets `f32::NEG_INFINITY`, so it sinks without being dropped.
    pub fn rerank(&self, query: &str, documents: &[String]) -> Result<Vec<f32>, InferError> {
        if documents.is_empty() {
            return Ok(Vec::new());
        }

        let response: serde_json::Value = ureq::post(&format!("{}/rerank", self.base))
            .timeout(Duration::from_secs(300))
            .send_json(json!({ "query": query, "documents": documents }))
            .map_err(|error| InferError::Msg(format!("rerank request failed: {error}")))?
            .into_json()?;

        let results = response["results"]
            .as_array()
            .ok_or_else(|| InferError::Msg("rerank response has no results".into()))?;

        let mut scores = vec![f32::NEG_INFINITY; documents.len()];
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

        let response: serde_json::Value = ureq::post(&format!("{}/v1/chat/completions", self.base))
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

        Ok(response["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string())
    }

    pub fn chat(&self, prompt: &str, max_tokens: u32) -> Result<String, InferError> {
        let response: serde_json::Value = ureq::post(&format!("{}/v1/chat/completions", self.base))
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

        Ok(response["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string())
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
    }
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

    if let Ok(cwd) = std::env::current_dir() {
        let candidate = cwd.join("tools").join("llama").join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}
