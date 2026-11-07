use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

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
    Chat,
}

pub struct LlamaServer {
    child: Child,
    base: String,
    log_path: PathBuf,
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
        let mut server = Self {
            child,
            base: format!("http://127.0.0.1:{port}"),
            log_path,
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

    pub fn chat(&self, prompt: &str, max_tokens: u32) -> Result<String, InferError> {
        let response: serde_json::Value = ureq::post(&format!("{}/v1/chat/completions", self.base))
            .timeout(Duration::from_secs(300))
            .send_json(json!({
                "messages": [{ "role": "user", "content": prompt }],
                "max_tokens": max_tokens,
                "temperature": 0.2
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
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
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
