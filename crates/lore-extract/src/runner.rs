use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::event::ExtractEvent;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, thiserror::Error)]
pub enum SidecarError {
    #[error("sidecar not found: no folder containing lore_extract/main.py (set LORE_SIDECAR)")]
    NotFound,

    #[error("python interpreter not found; set LORE_PYTHON or create sidecar/.venv")]
    PythonNotFound,

    #[error("could not start sidecar: {0}")]
    Io(#[from] std::io::Error),

    #[error("bad sidecar response: {0}")]
    Json(#[from] serde_json::Error),

    #[error("{0}")]
    Msg(String),
}

#[derive(Debug, Clone)]
pub struct ExtractOptions {
    pub title: Option<String>,
    pub dpi: u32,
    /// OCR is rendered separately; Tesseract wants 300 dpi or more.
    pub ocr_dpi: u32,
    pub ocr_confidence: bool,
    pub first_page: Option<u32>,
    pub last_page: Option<u32>,
    pub render_pages: bool,
    pub figures: bool,
    /// `auto` picks Docling when it is installed, otherwise PyMuPDF + Tesseract.
    pub extractor: String,
    /// Docling inference device: `auto`, `cpu` or `cuda`.
    pub device: String,
    /// Docling TableFormer mode: `accurate` or `fast`.
    pub table_mode: String,
    /// OCR engine inside Docling: `auto`, `rapidocr`, `rapidocr-torch` or
    /// `tesseract`.
    pub docling_ocr: String,
    /// Tesseract-style OCR language hint, for example `deu+eng`.
    pub ocr_language: String,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            title: None,
            dpi: 140,
            ocr_dpi: 300,
            ocr_confidence: true,
            first_page: None,
            last_page: None,
            render_pages: true,
            figures: true,
            extractor: "auto".to_string(),
            device: "auto".to_string(),
            table_mode: "accurate".to_string(),
            docling_ocr: "auto".to_string(),
            ocr_language: "deu+eng".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Probe {
    pub ok: bool,
    pub python: String,
    pub executable: String,
    pub pymupdf: Option<String>,
    pub ocr: bool,
    pub ocr_languages: Vec<String>,
    pub ocr_tessdata: Option<String>,
    /// True when Docling is importable by the sidecar or LORE_DOCLING_PYTHON.
    pub docling: bool,
    pub docling_version: Option<String>,
    /// Resolved default extractor: `docling` or `pymupdf`.
    pub extractor: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
struct ProbePayload {
    ok: bool,
    python: String,
    executable: String,
    #[serde(default)]
    pymupdf: Option<String>,
    #[serde(default)]
    ocr: bool,
    #[serde(default)]
    ocr_languages: Vec<String>,
    #[serde(default)]
    ocr_tessdata: Option<String>,
    #[serde(default)]
    docling: bool,
    #[serde(default)]
    docling_version: Option<String>,
    #[serde(default)]
    extractor: Option<String>,
}

/// The Python extraction sidecar.
#[derive(Debug, Clone)]
pub struct Sidecar {
    dir: PathBuf,
    python: PathBuf,
    python_args: Vec<String>,
    available: bool,
}

impl Sidecar {
    /// Locate the sidecar and a working interpreter. Never fails: a missing
    /// Python is reported through `available()` so the UI can still run.
    pub fn discover() -> Self {
        let dir = candidate_dirs()
            .into_iter()
            .find(|dir| dir.join("lore_extract").join("main.py").is_file());

        let Some(dir) = dir else {
            return Self {
                dir: PathBuf::from("sidecar"),
                python: PathBuf::from("python"),
                python_args: Vec::new(),
                available: false,
            };
        };

        let (python, python_args, available) = resolve_python(&dir);
        Self {
            dir,
            python,
            python_args,
            available,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn python(&self) -> &Path {
        &self.python
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn probe(&self) -> Result<Probe, SidecarError> {
        if !self.available {
            return Err(SidecarError::PythonNotFound);
        }
        let output = self
            .command()
            .arg("-m")
            .arg("lore_extract")
            .arg("probe")
            .output()?;

        if !output.status.success() {
            return Err(SidecarError::Msg(format!(
                "probe failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let line = stdout
            .lines()
            .rev()
            .find(|line| line.trim_start().starts_with('{'))
            .ok_or_else(|| SidecarError::Msg("probe produced no JSON".to_string()))?;

        let payload: ProbePayload = serde_json::from_str(line)?;
        Ok(Probe {
            ok: payload.ok,
            python: payload.python,
            executable: payload.executable,
            pymupdf: payload.pymupdf,
            ocr: payload.ocr,
            ocr_languages: payload.ocr_languages,
            ocr_tessdata: payload.ocr_tessdata,
            docling: payload.docling,
            docling_version: payload.docling_version,
            extractor: payload.extractor,
        })
    }

    pub fn spawn_extract(
        &self,
        source: &Path,
        out: &Path,
        opts: &ExtractOptions,
    ) -> Result<ExtractProcess, SidecarError> {
        if !self.available {
            return Err(SidecarError::PythonNotFound);
        }

        let mut command = self.command();
        command
            .arg("-m")
            .arg("lore_extract")
            .arg("extract")
            .arg("--source")
            .arg(source)
            .arg("--out")
            .arg(out)
            .arg("--dpi")
            .arg(opts.dpi.to_string())
            .arg("--ocr-dpi")
            .arg(opts.ocr_dpi.to_string())
            .arg("--extractor")
            .arg(&opts.extractor)
            .arg("--device")
            .arg(&opts.device)
            .arg("--table-mode")
            .arg(&opts.table_mode)
            .arg("--ocr-engine")
            .arg(&opts.docling_ocr)
            .arg("--ocr-language")
            .arg(&opts.ocr_language)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("PYTHONUNBUFFERED", "1")
            .env("PYTHONIOENCODING", "utf-8");

        if let Some(title) = &opts.title {
            command.arg("--title").arg(title);
        }
        if let Some(first) = opts.first_page {
            command.arg("--first-page").arg(first.to_string());
        }
        if let Some(last) = opts.last_page {
            command.arg("--last-page").arg(last.to_string());
        }
        if !opts.ocr_confidence {
            command.arg("--no-ocr-confidence");
        }
        if !opts.render_pages {
            command.arg("--no-page-images");
        }
        if !opts.figures {
            command.arg("--no-figures");
        }

        #[cfg(target_os = "windows")]
        command.creation_flags(CREATE_NO_WINDOW);

        let mut child = command.spawn()?;
        let job = lore_infer::attach_job_object(&child);
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| SidecarError::Msg("no stdout".to_string()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| SidecarError::Msg("no stderr".to_string()))?;

        let tail = Arc::new(Mutex::new(StderrRing::default()));
        let tail_writer = Arc::clone(&tail);
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                tail_writer.lock().unwrap().push(line);
            }
        });

        // Read stdout on a thread so a hung PDF or Tesseract cannot block the
        // pipeline forever waiting for the next JSON line.
        let (tx, rx) = channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });

        Ok(ExtractProcess {
            child,
            rx,
            stderr_tail: tail,
            finished: false,
            timed_out: false,
            canceled: false,
            _job: job,
        })
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.python);
        command.args(&self.python_args).current_dir(&self.dir);
        command
    }
}

#[derive(Default)]
struct StderrRing {
    lines: VecDeque<String>,
    bytes: usize,
}

impl StderrRing {
    const MAX_BYTES: usize = 16_384;
    const MAX_LINES: usize = 200;

    fn push(&mut self, line: String) {
        self.bytes += line.len() + 1;
        self.lines.push_back(line);
        while self.lines.len() > Self::MAX_LINES
            || (self.bytes > Self::MAX_BYTES && self.lines.len() > 1)
        {
            if let Some(dropped) = self.lines.pop_front() {
                self.bytes = self.bytes.saturating_sub(dropped.len() + 1);
            }
        }
    }

    fn text(&self) -> String {
        let mut out = String::with_capacity(self.bytes);
        for line in &self.lines {
            out.push_str(line);
            out.push('\n');
        }
        out
    }
}

pub struct ExtractProcess {
    child: Child,
    rx: Receiver<String>,
    stderr_tail: Arc<Mutex<StderrRing>>,
    finished: bool,
    timed_out: bool,
    canceled: bool,
    _job: Option<lore_infer::JobGuard>,
}

impl ExtractProcess {
    /// Next protocol event, skipping blank or non-JSON lines. Kept for tests and
    /// callers that do not need cancellation.
    pub fn next_event(&mut self) -> Option<ExtractEvent> {
        self.next_event_with_cancel(None)
    }

    /// Next protocol event, honoring a cancellation flag and the stall watchdog.
    pub fn next_event_with_cancel(
        &mut self,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Option<ExtractEvent> {
        let mut last = std::time::Instant::now();
        loop {
            if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
                self.canceled = true;
                self.terminate();
                return None;
            }
            match self.rx.recv_timeout(Duration::from_millis(250)) {
                Ok(line) => {
                    last = std::time::Instant::now();
                    if line.trim().is_empty() {
                        continue;
                    }
                    if let Some(event) = ExtractEvent::parse(&line) {
                        return Some(event);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if last.elapsed() >= Duration::from_secs(180) {
                        self.timed_out = true;
                        self.terminate();
                        return None;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    pub fn timed_out(&self) -> bool {
        self.timed_out
    }

    /// Stop the child and every process that inherited its Job Object. Dropping
    /// the guard first avoids waiting for a process that has already been killed
    /// by the job close.
    fn terminate(&mut self) {
        self._job = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.finished = true;
    }

    pub fn canceled(&self) -> bool {
        self.canceled
    }

    pub fn stderr_tail(&self) -> String {
        self.stderr_tail.lock().unwrap().text()
    }

    pub fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        self.finished = true;
        self.child.wait()
    }
}

impl Drop for ExtractProcess {
    fn drop(&mut self) {
        if !self.finished {
            self.terminate();
        }
    }
}

fn candidate_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    if let Ok(explicit) = std::env::var("LORE_SIDECAR") {
        dirs.push(PathBuf::from(explicit));
    }

    if let Ok(exe) = std::env::current_exe() {
        let mut cursor = exe.parent().map(Path::to_path_buf);
        for _ in 0..4 {
            match cursor {
                Some(dir) => {
                    dirs.push(dir.join("sidecar"));
                    cursor = dir.parent().map(Path::to_path_buf);
                }
                None => break,
            }
        }
    }

    // Development builds may run from the repository. Release builds must not
    // execute code from the current directory: opening Lore inside an
    // untrusted folder would otherwise run that folder's sidecar.
    #[cfg(debug_assertions)]
    {
        if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR") {
            dirs.push(PathBuf::from(manifest).join("../../sidecar"));
        }
        if let Ok(cwd) = std::env::current_dir() {
            dirs.push(cwd.join("sidecar"));
            if let Some(parent) = cwd.parent() {
                dirs.push(parent.join("sidecar"));
            }
        }
    }

    dirs
}

fn resolve_python(dir: &Path) -> (PathBuf, Vec<String>, bool) {
    if let Ok(explicit) = std::env::var("LORE_PYTHON") {
        let path = PathBuf::from(explicit);
        let ok = responds(&path, &[]);
        return (path, Vec::new(), ok);
    }

    let venv = if cfg!(windows) {
        dir.join(".venv").join("Scripts").join("python.exe")
    } else {
        dir.join(".venv").join("bin").join("python")
    };
    if venv.is_file() && responds(&venv, &[]) {
        return (venv, Vec::new(), true);
    }

    let candidates: &[(&str, &[&str])] = if cfg!(windows) {
        &[("python", &[]), ("py", &["-3"])]
    } else {
        &[("python3", &[]), ("python", &[])]
    };

    for (program, args) in candidates {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        if responds(Path::new(program), &args) {
            return (PathBuf::from(program), args, true);
        }
    }

    (PathBuf::from("python"), Vec::new(), false)
}

fn responds(program: &Path, args: &[String]) -> bool {
    let mut command = Command::new(program);
    command.args(args).arg("--version");
    #[cfg(target_os = "windows")]
    command.creation_flags(CREATE_NO_WINDOW);

    command
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::StderrRing;

    #[test]
    fn stderr_ring_keeps_tail_when_exceeding_cap() {
        let mut ring = StderrRing::default();
        for index in 0..300 {
            ring.push(format!("line {index:03} {}", "x".repeat(80)));
        }
        let text = ring.text();
        assert!(!text.contains("line 000"));
        assert!(text.contains("line 299"));
        assert!(text.len() <= StderrRing::MAX_BYTES);
    }
}
