//! In-app installation of optional local components for source runs.
//!
//! Everything installs into Lore's per-user application-data folder without
//! administrator rights: the Python sidecar environment with PyMuPDF, the
//! optional Docling environment, and the German Tesseract language data (or
//! Homebrew Tesseract on macOS when the user has no Tesseract binary yet).
//! Packaged installers already bundle these tools; these helpers provision
//! source runs and repair missing pieces.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::runner::{PythonState, check_python, system_python_candidates};

/// Pinned optional Docling version, kept in sync with `sidecar/pyproject.toml`,
/// `scripts/install-docling.ps1`, and `scripts/install-docling.sh`.
pub const DOCLING_VERSION: &str = "2.159.2";

const DEU_URL: &str = "https://github.com/tesseract-ocr/tessdata_fast/raw/4.1.0/deu.traineddata";
const DEU_SHA256: &str = "19d219bbb6672c869d20a9636c6816a81eb9a71796cb93ebe0cb1530e2cdb22d";
const LOG_TAIL_CHARS: usize = 1400;

#[cfg(target_os = "windows")]
fn base_data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join("Lore"))
}

#[cfg(target_os = "macos")]
fn base_data_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Lore")
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn base_data_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .map(|base| base.join("lore"))
}

#[cfg(not(any(unix, windows)))]
fn base_data_dir() -> Option<PathBuf> {
    None
}

/// Per-user Lore data folder: `~/Library/Application Support/Lore` on macOS,
/// `%LOCALAPPDATA%\Lore` on Windows, `~/.local/share/lore` on Linux.
pub fn app_data_dir() -> PathBuf {
    base_data_dir().unwrap_or_else(|| PathBuf::from(".lore-data"))
}

pub fn sidecar_venv_dir() -> PathBuf {
    app_data_dir().join("sidecar-venv")
}

pub fn docling_venv_dir() -> PathBuf {
    app_data_dir().join("docling-venv")
}

pub fn tessdata_dir() -> PathBuf {
    app_data_dir().join("tessdata")
}

pub fn venv_python(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    }
}

/// Python inside Lore's app-support sidecar environment, even before it exists.
pub fn app_support_sidecar_python() -> PathBuf {
    venv_python(&sidecar_venv_dir())
}

pub fn setup_log_path(task: &str) -> PathBuf {
    app_data_dir()
        .join("logs")
        .join(format!("setup-{task}.log"))
}

fn write_log_header(log_path: &Path, title: &str) -> Result<(), String> {
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    }
    fs::write(log_path, format!("{title}\n"))
        .map_err(|error| format!("Could not write {}: {error}", log_path.display()))
}

fn read_log_tail(log_path: &Path) -> String {
    let bytes = fs::read(log_path).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let trimmed = text.trim();
    if trimmed.chars().count() <= LOG_TAIL_CHARS {
        trimmed.to_string()
    } else {
        trimmed
            .chars()
            .skip(trimmed.chars().count() - LOG_TAIL_CHARS)
            .collect()
    }
}

fn output_with_timeout(command: &mut Command, timeout: Duration) -> Option<std::process::Output> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().ok(),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Run a command with its output appended to Lore's setup log. The UI stays
/// responsive and can cancel a long install by setting `cancel`.
fn run_logged(
    command: &mut Command,
    log_path: &Path,
    cancel: &AtomicBool,
    label: &str,
) -> Result<(), String> {
    {
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
            .map_err(|error| format!("Could not open {}: {error}", log_path.display()))?;
        let _ = writeln!(log, "\n== {label} ==");
    }
    let stdout = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|error| format!("Could not open {}: {error}", log_path.display()))?;
    let stderr = stdout
        .try_clone()
        .map_err(|error| format!("Could not open {}: {error}", log_path.display()))?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    lore_infer::configure_child_process(command);

    let mut child = command
        .spawn()
        .map_err(|error| format!("{label} could not start: {error}"))?;
    let job = lore_infer::attach_job_object(&child);
    let started = std::time::Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(job);
            let _ = child.kill();
            let _ = child.wait();
            return Err("Setup cancelled".to_string());
        }
        if started.elapsed() > Duration::from_secs(1800) {
            drop(job);
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{label} timed out after 30 minutes"));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                let tail = read_log_tail(log_path);
                return Err(if tail.is_empty() {
                    format!("{label} failed ({status})")
                } else {
                    format!("{label} failed ({status}): {tail}")
                });
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(150)),
            Err(error) => return Err(format!("{label} could not be waited for: {error}")),
        }
    }
}

/// First Python 3.11+ interpreter usable to create Lore's environments.
pub fn base_python() -> Option<PathBuf> {
    find_base_python().map(|(program, _args)| program)
}

fn find_base_python() -> Option<(PathBuf, Vec<String>)> {
    if let Ok(explicit) = std::env::var("LORE_PYTHON") {
        let path = PathBuf::from(explicit);
        if matches!(
            check_python(&path, &[]),
            PythonState::Ready | PythonState::Compatible
        ) {
            return Some((path, Vec::new()));
        }
    }
    let mut compatible = None;
    for (program, args) in system_python_candidates() {
        match check_python(&program, &args) {
            PythonState::Ready => return Some((program, args)),
            PythonState::Compatible => {
                if compatible.is_none() {
                    compatible = Some((program, args));
                }
            }
            PythonState::Incompatible => {}
        }
    }
    compatible
}

fn ensure_venv(
    target: &Path,
    log_path: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&str),
    label: &str,
) -> Result<PathBuf, String> {
    let python = venv_python(target);
    if python.is_file() && check_python(&python, &[]) != PythonState::Incompatible {
        return Ok(python);
    }
    if target.exists() {
        progress("Replacing unusable environment…");
        fs::remove_dir_all(target)
            .map_err(|error| format!("Could not remove {}: {error}", target.display()))?;
    }
    let Some((program, args)) = find_base_python() else {
        return Err(
            "Python 3.11+ was not found. Install Python first (Homebrew: brew install python, or https://www.python.org/downloads/) and retry."
                .to_string(),
        );
    };
    progress("Creating Python environment…");
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    }
    let mut command = Command::new(&program);
    command.args(&args).arg("-m").arg("venv").arg(target);
    run_logged(
        &mut command,
        log_path,
        cancel,
        &format!("{label}: create venv"),
    )?;
    if !python.is_file() {
        return Err(format!(
            "Python did not create the environment at {}",
            python.display()
        ));
    }
    Ok(python)
}

fn verify_import(
    python: &Path,
    module: &str,
    log_path: &Path,
    cancel: &AtomicBool,
    label: &str,
) -> Result<(), String> {
    let script = format!("import importlib; importlib.import_module({module:?}); print('ok')");
    let mut command = Command::new(python);
    command.arg("-c").arg(script);
    run_logged(&mut command, log_path, cancel, label)
}

/// Create Lore's app-support sidecar environment and install the pinned
/// requirements from `sidecar/requirements.txt` into it. Returns the venv's
/// Python path. Safe to call again to repair or update the environment.
pub fn install_sidecar(
    sidecar_dir: &Path,
    progress: &mut dyn FnMut(&str),
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let sidecar_dir = fs::canonicalize(sidecar_dir).map_err(|error| {
        format!(
            "Sidecar folder {} is not accessible: {error}",
            sidecar_dir.display()
        )
    })?;
    if !sidecar_dir.join("lore_extract").join("main.py").is_file()
        || !sidecar_dir.join("requirements.txt").is_file()
    {
        return Err(format!(
            "Sidecar files are missing from {}",
            sidecar_dir.display()
        ));
    }
    let log_path = setup_log_path("sidecar");
    write_log_header(
        &log_path,
        "Lore setup: extraction sidecar (Python 3.11+, PyMuPDF)",
    )?;
    let python = ensure_venv(&sidecar_venv_dir(), &log_path, cancel, progress, "sidecar")?;
    progress("Installing PyMuPDF from sidecar requirements…");
    let requirements = sidecar_dir.join("requirements.txt");
    let mut pip = Command::new(&python);
    pip.arg("-m")
        .arg("pip")
        .arg("install")
        .arg("--disable-pip-version-check")
        .arg("--no-input")
        .arg("--progress-bar")
        .arg("off")
        .arg("-r")
        .arg(&requirements);
    run_logged(
        &mut pip,
        &log_path,
        cancel,
        "pip install sidecar requirements",
    )?;
    progress("Verifying PyMuPDF…");
    verify_import(&python, "pymupdf", &log_path, cancel, "verify pymupdf")?;
    Ok(python)
}

/// Create Lore's separate Docling environment and install the pinned Docling
/// package. This is a large download (PyTorch and Docling dependencies).
pub fn install_docling(
    progress: &mut dyn FnMut(&str),
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let log_path = setup_log_path("docling");
    write_log_header(&log_path, "Lore setup: optional Docling environment")?;
    let python = ensure_venv(&docling_venv_dir(), &log_path, cancel, progress, "docling")?;
    progress("Installing Docling (large download: PyTorch and dependencies)…");
    let mut pip = Command::new(&python);
    pip.arg("-m")
        .arg("pip")
        .arg("install")
        .arg("--disable-pip-version-check")
        .arg("--no-input")
        .arg("--progress-bar")
        .arg("off")
        .arg(format!("docling=={DOCLING_VERSION}"));
    run_logged(&mut pip, &log_path, cancel, "pip install docling")?;
    progress("Verifying Docling…");
    verify_import(&python, "docling", &log_path, cancel, "verify docling")?;
    Ok(python)
}

fn path_is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Locate a Tesseract binary using `LORE_TESSERACT`, standard install
/// locations, then PATH.
pub fn tesseract_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("LORE_TESSERACT") {
        let path = PathBuf::from(explicit);
        if path_is_executable(&path) {
            return Some(path);
        }
    }
    let exe = if cfg!(windows) {
        "tesseract.exe"
    } else {
        "tesseract"
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        for root in [
            std::env::var_os("ProgramFiles"),
            std::env::var_os("ProgramFiles(x86)"),
            std::env::var_os("LOCALAPPDATA"),
        ]
        .into_iter()
        .flatten()
        {
            candidates.push(PathBuf::from(root).join("Tesseract-OCR").join(exe));
        }
    }
    #[cfg(target_os = "macos")]
    {
        for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
            candidates.push(Path::new(dir).join(exe));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for dir in ["/usr/bin", "/usr/local/bin"] {
            candidates.push(Path::new(dir).join(exe));
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            candidates.push(dir.join(exe));
        }
    }
    candidates.into_iter().find(|path| path_is_executable(path))
}

fn parse_tesseract_languages(output: &str) -> Vec<String> {
    let mut languages: Vec<String> = output
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && line
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_')
        })
        .map(str::to_string)
        .collect();
    languages.sort();
    languages.dedup();
    languages
}

fn tesseract_languages_in(tesseract: &Path, tessdata: Option<&Path>) -> Vec<String> {
    let mut command = Command::new(tesseract);
    if let Some(directory) = tessdata {
        command.arg("--tessdata-dir").arg(directory);
    }
    command.arg("--list-langs");
    let Some(output) = output_with_timeout(&mut command, Duration::from_secs(30)) else {
        return Vec::new();
    };
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    parse_tesseract_languages(&text)
}

/// Effective language list the sidecar will use: Lore's managed tessdata
/// folder when it is complete, otherwise Tesseract's default folder.
pub fn effective_tesseract_languages(tesseract: &Path) -> (Vec<String>, Option<PathBuf>) {
    let managed = tessdata_dir();
    if managed.join("configs").join("tsv").is_file() {
        let languages = tesseract_languages_in(tesseract, Some(&managed));
        if languages.iter().any(|language| language == "deu")
            && languages.iter().any(|language| language == "eng")
        {
            return (languages, Some(managed));
        }
    }
    (tesseract_languages_in(tesseract, None), None)
}

/// Locate the tessdata directory that belongs to the installed Tesseract.
fn find_source_tessdata(tesseract: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(output) = output_with_timeout(
        Command::new(tesseract).arg("--list-langs"),
        Duration::from_secs(30),
    ) {
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push('\n');
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        if let Some(first) = text.lines().next()
            && let Some(start) = first.find('"')
            && let Some(end) = first[start + 1..].find('"')
        {
            candidates.push(PathBuf::from(&first[start + 1..start + 1 + end]));
        }
    }
    if let Ok(resolved) = fs::canonicalize(tesseract)
        && let Some(bin_dir) = resolved.parent()
    {
        candidates.push(bin_dir.join("tessdata"));
        if let Some(prefix) = bin_dir.parent() {
            candidates.push(prefix.join("share").join("tessdata"));
            candidates.push(prefix.join("tessdata"));
        }
    }
    if let Some(bin_dir) = tesseract.parent() {
        candidates.push(bin_dir.join("..").join("share").join("tessdata"));
        candidates.push(bin_dir.join("tessdata"));
    }
    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from("/opt/homebrew/share/tessdata"));
        candidates.push(PathBuf::from("/opt/homebrew/opt/tesseract/share/tessdata"));
        candidates.push(PathBuf::from("/usr/local/share/tessdata"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        candidates.push(PathBuf::from("/usr/share/tesseract-ocr/5/tessdata"));
        candidates.push(PathBuf::from("/usr/share/tesseract-ocr/4.00/tessdata"));
        candidates.push(PathBuf::from("/usr/share/tessdata"));
        candidates.push(PathBuf::from("/usr/local/share/tessdata"));
    }
    candidates
        .into_iter()
        .find(|candidate| {
            candidate.join("eng.traineddata").is_file()
                && candidate.join("configs").join("tsv").is_file()
        })
        .and_then(|candidate| fs::canonicalize(&candidate).ok().or(Some(candidate)))
}

fn copy_dir_all(source: &Path, target: &Path) -> Result<(), String> {
    fs::create_dir_all(target)
        .map_err(|error| format!("Could not create {}: {error}", target.display()))?;
    for entry in fs::read_dir(source)
        .map_err(|error| format!("Could not read {}: {error}", source.display()))?
    {
        let entry = entry.map_err(|error| format!("Could not read entry: {error}"))?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        let kind = entry
            .file_type()
            .map_err(|error| format!("Could not inspect {}: {error}", from.display()))?;
        if kind.is_dir() {
            copy_dir_all(&from, &to)?;
        } else if kind.is_file() {
            fs::copy(&from, &to).map_err(|error| {
                format!(
                    "Could not copy {} to {}: {error}",
                    from.display(),
                    to.display()
                )
            })?;
        }
    }
    Ok(())
}

/// Download and verify the German Tesseract language pack into Lore's
/// per-user tessdata folder, copying the English data and TSV config from the
/// installed Tesseract so the sidecar selects the whole `deu+eng` folder.
pub fn install_german_tessdata(
    progress: &mut dyn FnMut(&str),
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let log_path = setup_log_path("tessdata");
    write_log_header(&log_path, "Lore setup: German Tesseract language data")?;
    let tesseract = tesseract_binary().ok_or_else(|| {
        "Tesseract 5 was not found. On macOS with Homebrew install it with `brew install tesseract`."
            .to_string()
    })?;
    let source = find_source_tessdata(&tesseract).ok_or_else(|| {
        format!(
            "Could not find the installed Tesseract tessdata folder next to {}",
            tesseract.display()
        )
    })?;
    let target = tessdata_dir();
    progress("Copying Tesseract configuration and English data…");
    fs::create_dir_all(&target)
        .map_err(|error| format!("Could not create {}: {error}", target.display()))?;
    for name in ["eng.traineddata", "osd.traineddata"] {
        let from = source.join(name);
        if from.is_file() {
            fs::copy(&from, target.join(name)).map_err(|error| {
                format!(
                    "Could not copy {} to {}: {error}",
                    from.display(),
                    target.display()
                )
            })?;
        }
    }
    copy_dir_all(&source.join("configs"), &target.join("configs"))?;

    let deu = target.join("deu.traineddata");
    let existing_ok = deu.is_file()
        && lore_core::vault::sha256_file(&deu)
            .map(|hash| hash.eq_ignore_ascii_case(DEU_SHA256))
            .unwrap_or(false);
    if !existing_ok {
        progress("Downloading German OCR model (1.5 MB)…");
        let staged = target.join("deu.traineddata.new");
        let _ = fs::remove_file(&staged);
        lore_core::models::download_file(
            DEU_URL,
            &staged,
            2,
            Some(DEU_SHA256),
            &mut |_, _| {},
            cancel,
        )
        .map_err(|error| format!("Could not download German OCR data: {error}"))?;
        let backup = target.join("deu.traineddata.old");
        let had_old = deu.exists();
        if had_old {
            let _ = fs::remove_file(&backup);
            fs::rename(&deu, &backup).map_err(|error| {
                format!("Could not stage the existing German OCR data: {error}")
            })?;
        }
        if let Err(error) = fs::rename(&staged, &deu) {
            if had_old {
                let _ = fs::rename(&backup, &deu);
            }
            let _ = fs::remove_file(&staged);
            return Err(format!("Could not install German OCR data: {error}"));
        }
        if had_old {
            let _ = fs::remove_file(&backup);
        }
    }
    progress("Verifying OCR language data…");
    let languages = tesseract_languages_in(&tesseract, Some(&target));
    if !languages.iter().any(|language| language == "deu")
        || !languages.iter().any(|language| language == "eng")
    {
        return Err(format!(
            "Tesseract did not report deu and eng in {} (found: {})",
            target.display(),
            languages.join(", ")
        ));
    }
    Ok(target)
}

/// Locate Homebrew on macOS for the optional one-click Tesseract install.
pub fn homebrew_binary() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let mut candidates = vec![
            PathBuf::from("/opt/homebrew/bin/brew"),
            PathBuf::from("/usr/local/bin/brew"),
        ];
        if let Some(paths) = std::env::var_os("PATH") {
            candidates.extend(std::env::split_paths(&paths).map(|dir| dir.join("brew")));
        }
        candidates.into_iter().find(|path| path.is_file())
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Install Tesseract and the extra language pack with Homebrew on macOS.
pub fn install_tesseract_via_homebrew(
    progress: &mut dyn FnMut(&str),
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    {
        let brew = homebrew_binary().ok_or_else(|| {
            "Homebrew was not found. Install Tesseract manually from https://tesseract-ocr.github.io/ or install Homebrew from https://brew.sh/."
                .to_string()
        })?;
        let log_path = setup_log_path("tesseract");
        write_log_header(&log_path, "Lore setup: Tesseract via Homebrew")?;
        progress("Installing Tesseract with Homebrew (this can take a few minutes)…");
        let mut command = Command::new(&brew);
        command
            .args(["install", "tesseract"])
            .env("HOMEBREW_NO_AUTO_UPDATE", "1")
            .env("HOMEBREW_NO_INSTALL_CLEANUP", "1")
            .env("HOMEBREW_NO_ENV_HINTS", "1")
            .env("NONINTERACTIVE", "1");
        if let Some(bin_dir) = brew.parent() {
            let current = std::env::var_os("PATH").unwrap_or_default();
            let mut paths = vec![bin_dir.to_path_buf()];
            paths.extend(std::env::split_paths(&current));
            if let Ok(joined) = std::env::join_paths(paths) {
                command.env("PATH", joined);
            }
        }
        run_logged(&mut command, &log_path, cancel, "brew install tesseract")?;
        progress("Verifying Tesseract…");
        tesseract_binary()
            .ok_or_else(|| "Homebrew finished but Tesseract was still not found.".to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (progress, cancel);
        Err(
            "Automatic Tesseract installation is only available on macOS with Homebrew."
                .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tesseract_language_parsing_skips_path_headers() {
        let output = "List of available languages in \"/opt/homebrew/share/tessdata/\" (3):\neng\nosd\ndeu\n";
        assert_eq!(parse_tesseract_languages(output), vec!["deu", "eng", "osd"]);
    }

    #[test]
    fn data_paths_use_the_per_user_lore_folder() {
        let data = app_data_dir();
        assert!(sidecar_venv_dir().starts_with(&data));
        assert!(docling_venv_dir().starts_with(&data));
        assert!(tessdata_dir().starts_with(&data));
        assert!(setup_log_path("sidecar").starts_with(data.join("logs")));
    }

    #[test]
    #[ignore = "network smoke test: installs the sidecar venv into the current HOME"]
    fn network_smoke_installs_sidecar_environment() {
        let sidecar_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sidecar");
        let cancel = AtomicBool::new(false);
        let python = install_sidecar(&sidecar_dir, &mut |message| eprintln!("{message}"), &cancel)
            .expect("sidecar setup");
        assert!(python.is_file(), "{}", python.display());
        let output = Command::new(&python)
            .args(["-c", "import pymupdf; print(pymupdf.__version__)"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    #[test]
    #[ignore = "network smoke test: installs German OCR data into the current HOME"]
    fn network_smoke_installs_german_tessdata() {
        if tesseract_binary().is_none() {
            eprintln!("skipping: Tesseract is not installed");
            return;
        }
        let cancel = AtomicBool::new(false);
        let target = install_german_tessdata(&mut |message| eprintln!("{message}"), &cancel)
            .expect("tessdata setup");
        assert!(target.join("deu.traineddata").is_file());
        assert!(target.join("configs").join("tsv").is_file());
        let tesseract = tesseract_binary().unwrap();
        let languages = tesseract_languages_in(&tesseract, Some(&target));
        assert!(languages.iter().any(|language| language == "deu"));
        assert!(languages.iter().any(|language| language == "eng"));
    }
}
