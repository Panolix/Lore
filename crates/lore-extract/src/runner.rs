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

    #[error(
        "no Python 3.11+ interpreter with PyMuPDF found; run the setup script, set LORE_PYTHON or create sidecar/.venv"
    )]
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
    pub material_type: String,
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
    /// Persistent checkpoint file path stored outside the disposable staging
    /// directory so interrupted or failed extractions can resume across retries.
    pub checkpoint: Option<std::path::PathBuf>,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            title: None,
            material_type: String::new(),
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
            checkpoint: None,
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
    pub docling_python: Option<String>,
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
    docling_python: Option<String>,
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

    /// Point at a controlled sidecar module without interpreter discovery.
    /// Test-only: pipeline tests use a small fake `lore_extract` package.
    #[cfg(test)]
    pub(crate) fn for_test(dir: PathBuf, python: PathBuf, python_args: Vec<String>) -> Self {
        Self {
            dir,
            python,
            python_args,
            available: true,
        }
    }

    /// Locate a Python 3.11+ interpreter for test fixtures; `None` skips the
    /// test when no suitable interpreter is installed. Cached and serialized
    /// so parallel tests don't race on repeated interpreter probes.
    #[cfg(test)]
    pub(crate) fn test_interpreter() -> Option<(PathBuf, Vec<String>)> {
        static TEST_PYTHON: std::sync::OnceLock<Option<(PathBuf, Vec<String>)>> =
            std::sync::OnceLock::new();
        TEST_PYTHON
            .get_or_init(|| {
                system_python_candidates()
                    .into_iter()
                    .find(|(program, args)| {
                        check_python_with_timeout(program, args, Duration::from_secs(5))
                            != PythonState::Incompatible
                    })
            })
            .clone()
    }

    pub fn python(&self) -> &Path {
        &self.python
    }

    pub fn available(&self) -> bool {
        self.available
    }

    /// Best-effort shutdown of a warm Docling extraction daemon before a VLM
    /// rescue job loads another model into memory on a 16 GB machine.
    pub fn shutdown_docling_daemon(&self) {
        if !self.available {
            return;
        }
        let script = r#"
import glob, json, os, socket, tempfile
for path in glob.glob(os.path.join(tempfile.gettempdir(), "lore-docling-daemon-*.json")):
    try:
        with open(path, encoding="utf-8") as handle:
            info = json.load(handle)
        with socket.create_connection(("127.0.0.1", int(info["port"])), timeout=1.0) as conn:
            request = {"action": "shutdown", "token": info.get("token", "")}
            conn.sendall((json.dumps(request) + "\n").encode("utf-8"))
            conn.recv(256)
    except Exception:
        pass
"#;
        let _ = self
            .command()
            .arg("-c")
            .arg(script)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    pub fn probe(&self) -> Result<Probe, SidecarError> {
        if !self.available {
            return Err(SidecarError::PythonNotFound);
        }
        let mut command = self.command();
        command
            .arg("-m")
            .arg("lore_extract")
            .arg("probe")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = command.spawn()?;
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let output = loop {
            match child.try_wait()? {
                Some(_) => break child.wait_with_output()?,
                None if std::time::Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(SidecarError::Msg(
                        "probe timed out after 30 seconds".to_string(),
                    ));
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };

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
            docling_python: payload.docling_python,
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
        if !opts.material_type.trim().is_empty() {
            command
                .arg("--material-type")
                .arg(opts.material_type.trim());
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
        if let Some(checkpoint) = &opts.checkpoint {
            command.arg("--checkpoint").arg(checkpoint);
        }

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
                tail_writer
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(line);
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
        // -B / PYTHONDONTWRITEBYTECODE keeps the signed macOS app bundle free
        // of __pycache__ files (writing there would invalidate its signature).
        command
            .args(&self.python_args)
            .arg("-B")
            .current_dir(&self.dir)
            .env("PYTHONDONTWRITEBYTECODE", "1");
        if let Some(tesseract) = bundled_tesseract(&self.dir) {
            if std::env::var_os("LORE_TESSERACT").is_none() {
                command.env("LORE_TESSERACT", &tesseract);
            }
            if let Some(bin_dir) = tesseract.parent() {
                let mut paths = vec![bin_dir.to_path_buf()];
                if let Some(existing) = std::env::var_os("PATH") {
                    paths.extend(std::env::split_paths(&existing));
                }
                if let Ok(joined) = std::env::join_paths(paths) {
                    command.env("PATH", joined);
                }
            }
        }
        #[cfg(target_os = "windows")]
        command.creation_flags(CREATE_NO_WINDOW);
        lore_infer::configure_child_process(&mut command);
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
        self.stderr_tail
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .text()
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

/// Python 3.11+ is required by PyMuPDF 2.2+. Exit codes: 0 means the
/// interpreter is also ready for the sidecar (PyMuPDF importable), 1 means the
/// version is compatible but PyMuPDF is missing, 2 means the version is too
/// old, and anything else (3, a crash, a signal) is unusable.
///
/// Keep this a raw multiline string: `\` line continuations in an ordinary
/// Rust string strip the next line's leading indentation, which turned this
/// check into an `IndentationError` and made every interpreter look
/// "compatible".
const PYTHON_CHECK: &str = r#"import sys
if sys.version_info < (3, 11):
    raise SystemExit(2)
try:
    import importlib.util
    ready = importlib.util.find_spec('pymupdf') is not None or importlib.util.find_spec('fitz') is not None
except Exception:
    raise SystemExit(3)
raise SystemExit(0 if ready else 1)"#;

/// Upper bound for a single interpreter probe. A stalled candidate (broken
/// shim, network drive, Windows Store alias) must not block discovery forever.
const PYTHON_CHECK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PythonState {
    Ready,
    Compatible,
    Incompatible,
}

pub(crate) fn check_python(program: &Path, args: &[String]) -> PythonState {
    check_python_with_timeout(program, args, PYTHON_CHECK_TIMEOUT)
}

fn check_python_with_timeout(program: &Path, args: &[String], timeout: Duration) -> PythonState {
    let mut command = Command::new(program);
    command
        .args(args)
        .arg("-c")
        .arg(PYTHON_CHECK)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    command.creation_flags(CREATE_NO_WINDOW);
    let Ok(mut child) = command.spawn() else {
        return PythonState::Incompatible;
    };
    match wait_with_timeout(&mut child, timeout) {
        Ok(Some(status)) if status.success() => PythonState::Ready,
        Ok(Some(status)) if status.code() == Some(1) => PythonState::Compatible,
        _ => PythonState::Incompatible,
    }
}

/// Wait for a child process up to `timeout`, killing it if it overruns.
fn wait_with_timeout(
    child: &mut Child,
    timeout: Duration,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait()? {
            Some(status) => return Ok(Some(status)),
            None if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(None);
            }
            None => thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// Installed Homebrew / local Python interpreters on macOS and Linux. Finder
/// launches do not inherit the shell PATH, so absolute candidates matter even
/// when `python3` is not on PATH.
pub(crate) fn system_python_candidates() -> Vec<(PathBuf, Vec<String>)> {
    let mut candidates = Vec::new();
    #[cfg(unix)]
    {
        let mut versions: Vec<(u32, PathBuf)> = Vec::new();
        for dir in ["/opt/homebrew/bin", "/usr/local/bin"] {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let Some(suffix) = name.strip_prefix("python3.") else {
                    continue;
                };
                if !entry.path().is_file()
                    || !suffix.chars().all(|character| character.is_ascii_digit())
                {
                    continue;
                }
                let version = suffix.parse::<u32>().unwrap_or(0);
                versions.push((version, entry.path()));
            }
            let python3 = Path::new(dir).join("python3");
            if python3.is_file() {
                candidates.push((python3, Vec::new()));
            }
        }
        versions.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
        for (_, path) in versions {
            if !candidates.iter().any(|(candidate, _)| candidate == &path) {
                candidates.push((path, Vec::new()));
            }
        }
    }
    if cfg!(windows) {
        candidates.extend([
            (PathBuf::from("python"), Vec::new()),
            (PathBuf::from("py"), vec!["-3".to_string()]),
        ]);
    } else {
        candidates.extend([
            (PathBuf::from("python3"), Vec::new()),
            (PathBuf::from("python"), Vec::new()),
        ]);
    }
    candidates
}

/// Python runtime and Tesseract binary shipped inside Lore.app on macOS:
/// `Contents/sidecar` -> `Contents/Resources/python/bin/python3` and
/// `Contents/Resources/tesseract/bin/tesseract`.
fn bundled_python_candidates(dir: &Path) -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let mut candidates = Vec::new();
        if let Some(parent) = dir.parent() {
            candidates.push(
                parent
                    .join("Resources")
                    .join("python")
                    .join("bin")
                    .join("python3"),
            );
            candidates.push(parent.join("python").join("bin").join("python3"));
        }
        candidates
    }
    #[cfg(target_os = "windows")]
    {
        let mut candidates = Vec::new();
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("python").join("python.exe"));
        }
        candidates
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = dir;
        Vec::new()
    }
}

fn bundled_tesseract(dir: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let parent = dir.parent()?;
        let exe = parent
            .join("Resources")
            .join("tesseract")
            .join("bin")
            .join("tesseract");
        exe.is_file().then_some(exe)
    }
    #[cfg(target_os = "windows")]
    {
        let parent = dir.parent()?;
        let exe = parent.join("tesseract").join("tesseract.exe");
        exe.is_file().then_some(exe)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = dir;
        None
    }
}

fn resolve_python(dir: &Path) -> (PathBuf, Vec<String>, bool) {
    if let Ok(explicit) = std::env::var("LORE_PYTHON") {
        let path = PathBuf::from(explicit);
        let ok = check_python(&path, &[]) != PythonState::Incompatible;
        return (path, Vec::new(), ok);
    }

    let venv = if cfg!(windows) {
        dir.join(".venv").join("Scripts").join("python.exe")
    } else {
        dir.join(".venv").join("bin").join("python")
    };
    let app_venv = crate::setup::app_support_sidecar_python();
    let mut venvs = bundled_python_candidates(dir);
    venvs.push(venv);
    venvs.push(app_venv);

    let mut compatible: Option<(PathBuf, Vec<String>)> = None;
    for candidate in venvs {
        if !candidate.is_file() {
            continue;
        }
        match check_python(&candidate, &[]) {
            PythonState::Ready => return (candidate, Vec::new(), true),
            PythonState::Compatible => {
                compatible.get_or_insert_with(|| (candidate, Vec::new()));
            }
            PythonState::Incompatible => {}
        }
    }

    for (program, args) in system_python_candidates() {
        match check_python(&program, &args) {
            PythonState::Ready => return (program, args, true),
            PythonState::Compatible => {
                if compatible.is_none() {
                    compatible = Some((program, args));
                }
            }
            PythonState::Incompatible => {}
        }
    }

    if let Some((program, args)) = compatible {
        return (program, args, true);
    }
    (PathBuf::from("python"), Vec::new(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn working_python() -> Option<(PathBuf, Vec<String>)> {
        Sidecar::test_interpreter()
    }

    #[test]
    fn python_check_script_keeps_indentation_and_valid_syntax() {
        // Regression: Rust `\` continuations stripped the indentation, so the
        // script raised IndentationError (exit 1) and every interpreter was
        // classified as Compatible rather than Ready.
        assert!(PYTHON_CHECK.contains("\nif sys.version_info < (3, 11):\n"));
        assert!(PYTHON_CHECK.contains("\n    raise SystemExit(2)\n"));
        assert!(PYTHON_CHECK.contains("\n    ready = "));
        assert!(!PYTHON_CHECK.contains("\n\\"));
        let Some((program, args)) = working_python() else {
            return;
        };
        let state = check_python_with_timeout(&program, &args, Duration::from_secs(10));
        assert!(
            matches!(state, PythonState::Ready | PythonState::Compatible),
            "a working Python 3.11+ must not be classified as {state:?}"
        );
    }

    #[test]
    fn missing_or_stalled_candidates_are_incompatible() {
        assert_eq!(
            check_python_with_timeout(
                Path::new("lore-definitely-not-a-python-interpreter"),
                &[],
                Duration::from_millis(200),
            ),
            PythonState::Incompatible
        );
        let Some((program, mut args)) = working_python() else {
            return;
        };
        // Pass a sleeping `-c` before the probe script; Python executes the
        // first `-c` and treats the rest as argv, so the child stalls.
        args.push("-c".into());
        args.push("import time; time.sleep(30)".into());
        let started = std::time::Instant::now();
        let state = check_python_with_timeout(&program, &args, Duration::from_millis(250));
        assert_eq!(state, PythonState::Incompatible);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
