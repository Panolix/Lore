use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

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
    pub dpi: u32,
    pub render_pages: bool,
    pub figures: bool,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            dpi: 140,
            render_pages: true,
            figures: true,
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
        })
    }

    pub fn spawn_extract(
        &self,
        pdf: &Path,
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
            .arg("--pdf")
            .arg(pdf)
            .arg("--out")
            .arg(out)
            .arg("--dpi")
            .arg(opts.dpi.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("PYTHONUNBUFFERED", "1")
            .env("PYTHONIOENCODING", "utf-8");

        if !opts.render_pages {
            command.arg("--no-page-images");
        }
        if !opts.figures {
            command.arg("--no-figures");
        }

        #[cfg(target_os = "windows")]
        command.creation_flags(CREATE_NO_WINDOW);

        let mut child = command.spawn()?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| SidecarError::Msg("no stdout".to_string()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| SidecarError::Msg("no stderr".to_string()))?;

        let tail = Arc::new(Mutex::new(String::new()));
        let tail_writer = Arc::clone(&tail);
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut buffer = tail_writer.lock().unwrap();
                if buffer.len() < 16_000 {
                    buffer.push_str(&line);
                    buffer.push('\n');
                }
            }
        });

        Ok(ExtractProcess {
            child,
            reader: BufReader::new(stdout),
            stderr_tail: tail,
            finished: false,
        })
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.python);
        command.args(&self.python_args).current_dir(&self.dir);
        command
    }
}

pub struct ExtractProcess {
    child: Child,
    reader: BufReader<ChildStdout>,
    stderr_tail: Arc<Mutex<String>>,
    finished: bool,
}

impl ExtractProcess {
    /// Next protocol event, skipping blank or non-JSON lines.
    pub fn next_event(&mut self) -> Option<ExtractEvent> {
        let mut line = String::new();
        loop {
            line.clear();
            match self.reader.read_line(&mut line) {
                Ok(0) => return None,
                Ok(_) => {
                    if line.trim().is_empty() {
                        continue;
                    }
                    if let Some(event) = ExtractEvent::parse(&line) {
                        return Some(event);
                    }
                }
                Err(_) => return None,
            }
        }
    }

    pub fn stderr_tail(&self) -> String {
        self.stderr_tail.lock().unwrap().clone()
    }

    pub fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        self.finished = true;
        self.child.wait()
    }
}

impl Drop for ExtractProcess {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.child.kill();
            let _ = self.child.wait();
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

    if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR") {
        dirs.push(PathBuf::from(manifest).join("../../sidecar"));
    }

    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("sidecar"));
        if let Some(parent) = cwd.parent() {
            dirs.push(parent.join("sidecar"));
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
