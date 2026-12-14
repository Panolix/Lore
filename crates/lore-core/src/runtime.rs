//! Prebuilt llama.cpp runtimes.
//!
//! Lore talks to `llama-server` over HTTP; the binary is not linked into the
//! application. The bundled catalog (`assets/runtimes.json`) pins one tested
//! llama.cpp release and the SHA-256 of every asset, so the Models screen can
//! install, verify and switch runtimes without rebuilding Lore.
//!
//! Runtime binaries live in `%LOCALAPPDATA%\Lore\runtimes\llama\<id>` (override
//! with `LORE_RUNTIMES_DIR`). The `active` file in that folder names the runtime
//! `lore-infer` should start. Keeping this outside the program folder means an
//! installer upgrade or uninstall never removes a working runtime.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::machine::MachineProfile;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    Cuda13,
    Cuda12,
    Cpu,
}

impl Backend {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cuda13 => "CUDA 13",
            Self::Cuda12 => "CUDA 12",
            Self::Cpu => "CPU",
        }
    }

    /// Lower wins when no runtime is active yet.
    const fn preference(self) -> u8 {
        match self {
            Self::Cuda13 => 0,
            Self::Cuda12 => 1,
            Self::Cpu => 2,
        }
    }

    /// The profile's `llama_cpp_build` selects CUDA 12 or 13. CPU is always an
    /// explicit user choice, never an automatic downgrade.
    fn matches(self, machine: &MachineProfile) -> bool {
        match self {
            Self::Cuda13 => machine.is_cuda13(),
            Self::Cuda12 => !machine.is_cuda13(),
            Self::Cpu => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeAsset {
    /// Release asset name, also used as the cached file name.
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeSpec {
    pub id: String,
    pub label: String,
    pub tag: String,
    pub backend: Backend,
    #[serde(default)]
    pub notes: String,
    pub assets: Vec<RuntimeAsset>,
}

impl RuntimeSpec {
    pub fn total_bytes(&self) -> u64 {
        self.assets.iter().map(|asset| asset.size).sum()
    }

    fn asset_url(&self, asset: &RuntimeAsset) -> String {
        format!(
            "https://github.com/ggml-org/llama.cpp/releases/download/{}/{}",
            self.tag, asset.file
        )
    }
}

#[derive(Debug, Deserialize)]
struct CatalogFile {
    #[allow(dead_code)]
    schema_version: u32,
    #[allow(dead_code)]
    platform: String,
    runtimes: Vec<RuntimeSpec>,
}

static CATALOG: OnceLock<Vec<RuntimeSpec>> = OnceLock::new();

pub fn catalog() -> &'static [RuntimeSpec] {
    CATALOG
        .get_or_init(|| {
            let text = include_str!("../assets/runtimes.json");
            let file: CatalogFile = serde_json::from_str(text)
                .expect("the bundled runtimes.json must be valid; run cargo test");
            file.runtimes
        })
        .as_slice()
}

/// The bundled runtime catalog contains Windows x64 builds only. The Models
/// screen hides the section elsewhere; portable builds keep using `tools/llama`.
pub fn supported() -> bool {
    cfg!(windows) && cfg!(target_arch = "x86_64")
}

pub fn by_id(id: &str) -> Option<&'static RuntimeSpec> {
    catalog().iter().find(|spec| spec.id == id)
}

/// The catalog entry for this machine's backend. `machine.toml` records
/// `CUDA 12` or `CUDA 13`; the download prompt uses this entry.
pub fn recommended(machine: &MachineProfile) -> &'static RuntimeSpec {
    catalog()
        .iter()
        .find(|spec| spec.backend.matches(machine))
        .unwrap_or_else(|| {
            catalog()
                .iter()
                .find(|spec| spec.backend == Backend::Cpu)
                .expect("runtimes.json has a CPU entry")
        })
}

pub fn runtime_root() -> PathBuf {
    if let Ok(explicit) = std::env::var("LORE_RUNTIMES_DIR") {
        return PathBuf::from(explicit);
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local)
                .join("Lore")
                .join("runtimes")
                .join("llama");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = crate::vault::home_dir() {
            return home
                .join("Library")
                .join("Application Support")
                .join("Lore")
                .join("runtimes")
                .join("llama");
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(home) = crate::vault::home_dir() {
            return home
                .join(".local")
                .join("share")
                .join("lore")
                .join("runtimes")
                .join("llama");
        }
    }
    PathBuf::from(".lore-runtimes").join("llama")
}

pub fn install_dir(spec: &RuntimeSpec) -> PathBuf {
    runtime_root().join(&spec.id)
}

pub fn binary_path(spec: &RuntimeSpec) -> PathBuf {
    install_dir(spec).join(server_name())
}

const fn server_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

fn marker_path(root: &Path, spec: &RuntimeSpec) -> PathBuf {
    root.join(&spec.id).join("runtime.json")
}

fn active_path(root: &Path) -> PathBuf {
    root.join("active")
}

fn read_active(root: &Path) -> Option<String> {
    let text = fs::read_to_string(active_path(root)).ok()?;
    let id = text.trim();
    (!id.is_empty()).then(|| id.to_string())
}

#[derive(Debug, Serialize, Deserialize)]
struct InstallMarker {
    id: String,
    tag: String,
    backend: Backend,
    installed_at: String,
}

fn marker_matches(root: &Path, spec: &RuntimeSpec) -> bool {
    let Ok(text) = fs::read_to_string(marker_path(root, spec)) else {
        return false;
    };
    serde_json::from_str::<InstallMarker>(&text).is_ok_and(|marker| marker.id == spec.id)
}

pub fn is_installed(spec: &RuntimeSpec) -> bool {
    is_installed_at(&runtime_root(), spec)
}

fn is_installed_at(root: &Path, spec: &RuntimeSpec) -> bool {
    root.join(&spec.id).join(server_name()).is_file() && marker_matches(root, spec)
}

/// A verified installation for the active runtime, else the best installed one
/// for this machine.
pub fn resolve(machine: &MachineProfile) -> Option<&'static RuntimeSpec> {
    resolve_at(&runtime_root(), machine)
}

fn resolve_at(root: &Path, machine: &MachineProfile) -> Option<&'static RuntimeSpec> {
    if let Some(id) = read_active(root)
        && let Some(spec) = by_id(&id)
        && is_installed_at(root, spec)
    {
        return Some(spec);
    }
    best_installed_at(root, machine)
}

fn best_installed_at(root: &Path, machine: &MachineProfile) -> Option<&'static RuntimeSpec> {
    catalog()
        .iter()
        .filter(|spec| is_installed_at(root, spec))
        .min_by_key(|spec| rank(spec, machine))
}

/// Machine match first, then backend quality, then the newest tag. Catalog
/// order is not trusted for ranking because it is edited by hand.
fn rank(spec: &RuntimeSpec, machine: &MachineProfile) -> (u8, u8, u32) {
    let mismatch = u8::from(!spec.backend.matches(machine));
    let newest_first = u32::MAX.saturating_sub(tag_number(&spec.tag));
    (mismatch, spec.backend.preference(), newest_first)
}

fn tag_number(tag: &str) -> u32 {
    tag.trim_start_matches(|character: char| !character.is_ascii_digit())
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

pub fn active_id() -> Option<String> {
    read_active(&runtime_root())
}

pub fn installed() -> Vec<&'static RuntimeSpec> {
    catalog().iter().filter(|spec| is_installed(spec)).collect()
}

/// Mark `spec` as the runtime `lore-infer` should start. The caller is
/// responsible for stopping an already running server.
pub fn activate(spec: &RuntimeSpec) -> Result<()> {
    activate_at(&runtime_root(), spec)
}

fn activate_at(root: &Path, spec: &RuntimeSpec) -> Result<()> {
    if !is_installed_at(root, spec) {
        return Err(CoreError::msg(format!(
            "{} is not installed yet",
            spec.label
        )));
    }
    fs::create_dir_all(root)?;
    crate::fsutil::write_text_atomic(&active_path(root), &spec.id)
}

pub fn partial_bytes(spec: &RuntimeSpec) -> u64 {
    partial_bytes_at(&runtime_root(), spec)
}

fn partial_bytes_at(root: &Path, spec: &RuntimeSpec) -> u64 {
    let cache = root.join(".cache");
    spec.assets
        .iter()
        .filter_map(|asset| {
            fs::metadata(cache.join(format!("{}.part", asset.file)))
                .ok()
                .map(|metadata| metadata.len())
        })
        .sum()
}

pub fn disk_bytes(spec: &RuntimeSpec) -> u64 {
    directory_bytes(&install_dir(spec))
}

fn directory_bytes(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0;
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_dir() {
            total += directory_bytes(&entry.path());
        } else {
            total += metadata.len();
        }
    }
    total
}

/// Download every asset, verify its SHA-256, extract it and switch the runtime
/// into place. A failed or cancelled download keeps its `.part` files, so the
/// next attempt resumes. The installed folder is only replaced after the new
/// runtime passed verification.
pub fn install_with_cancel(
    spec: &RuntimeSpec,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    install_with_cancel_at(&runtime_root(), spec, progress, cancel)
}

fn install_with_cancel_at(
    root: &Path,
    spec: &RuntimeSpec,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    ensure_not_cancelled(cancel)?;
    if !cfg!(windows) {
        return Err(CoreError::msg(
            "the bundled runtime catalog only contains Windows x64 builds",
        ));
    }

    let cache = root.join(".cache");
    fs::create_dir_all(&cache)?;
    let total = spec.total_bytes();
    let mut done = 0u64;
    let mut zips = Vec::with_capacity(spec.assets.len());

    for asset in &spec.assets {
        let zip = cache.join(&asset.file);
        let base = done;
        let expected_mb = asset.size.div_ceil(1_000_000);
        crate::models::download_file(
            &spec.asset_url(asset),
            &zip,
            expected_mb,
            Some(&asset.sha256),
            &mut |received, _| {
                progress(base + received.min(asset.size), total);
            },
            cancel,
        )?;
        done += asset.size;
        progress(done, total);
        zips.push(zip);
    }

    // Downloads can finish just as the user cancels; do not start extracting
    // archives after cancellation. Verified archives stay cached for resume.
    ensure_not_cancelled(cancel)?;

    let result = install_from_zips_at(root, spec, &zips);
    if result.is_ok() {
        for zip in &zips {
            let _ = fs::remove_file(zip);
        }
    }
    result
}

fn ensure_not_cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CoreError::msg(
            "runtime installation cancelled; downloaded archives kept",
        ));
    }
    Ok(())
}

pub fn install(spec: &RuntimeSpec) -> Result<PathBuf> {
    install_with_cancel(spec, &mut |_, _| {}, &AtomicBool::new(false))
}

fn install_from_zips_at(root: &Path, spec: &RuntimeSpec, zips: &[PathBuf]) -> Result<PathBuf> {
    let final_dir = root.join(&spec.id);
    let staging = root.join(format!("{}.partial", spec.id));
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;

    if let Err(error) = zips.iter().try_for_each(|zip| extract_zip(zip, &staging)) {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }

    if !staging.join(server_name()).is_file() {
        let _ = fs::remove_dir_all(&staging);
        return Err(CoreError::msg(format!(
            "{} did not contain {}",
            spec.label,
            server_name()
        )));
    }

    let marker = InstallMarker {
        id: spec.id.clone(),
        tag: spec.tag.clone(),
        backend: spec.backend,
        installed_at: chrono::Utc::now().to_rfc3339(),
    };
    crate::fsutil::write_json_atomic(&staging.join("runtime.json"), &marker)?;

    replace_directory(&staging, &final_dir)?;
    Ok(final_dir.join(server_name()))
}

fn replace_directory(staging: &Path, final_dir: &Path) -> Result<()> {
    if !final_dir.exists() {
        fs::rename(staging, final_dir)?;
        return Ok(());
    }

    // Windows cannot rename onto an existing directory. Move the old copy
    // aside first and restore it if the swap fails, so a half-updated runtime
    // never becomes active. Append `.old` to the full name instead of using
    // `with_extension`, which would truncate dotted runtime ids.
    let mut backup_name = final_dir
        .file_name()
        .map(std::ffi::OsStr::to_os_string)
        .unwrap_or_default();
    backup_name.push(".old");
    let backup = final_dir.with_file_name(backup_name);
    if backup.exists() {
        if backup.is_dir() {
            fs::remove_dir_all(&backup)?;
        } else {
            fs::remove_file(&backup)?;
        }
    }
    fs::rename(final_dir, &backup).map_err(|error| {
        CoreError::msg(format!(
            "cannot move the existing runtime at {} aside (stop Lore's llama-server or any process using it, then retry): {error}",
            final_dir.display()
        ))
    })?;
    if let Err(error) = fs::rename(staging, final_dir) {
        let _ = fs::rename(&backup, final_dir);
        let _ = fs::remove_dir_all(staging);
        return Err(error.into());
    }
    let _ = fs::remove_dir_all(&backup);
    Ok(())
}

/// Extract `zip` under `destination`, skipping entries whose path escapes the
/// destination (zip-slip) and symbolic links.
fn extract_zip(zip: &Path, destination: &Path) -> Result<()> {
    let file = fs::File::open(zip)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| CoreError::msg(format!("cannot read {}: {error}", zip.display())))?;

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| CoreError::msg(format!("cannot read {}: {error}", zip.display())))?;

        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170_000 == 0o120_000)
        {
            continue;
        }

        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        if relative.as_os_str().is_empty() {
            continue;
        }

        let out = destination.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut target = fs::File::create(&out)?;
        io::copy(&mut entry, &mut target)?;
        target.flush()?;
    }

    Ok(())
}

pub fn remove(spec: &RuntimeSpec) -> Result<()> {
    remove_at(&runtime_root(), spec)
}

fn remove_at(root: &Path, spec: &RuntimeSpec) -> Result<()> {
    for name in [
        spec.id.clone(),
        format!("{}.old", spec.id),
        format!("{}.partial", spec.id),
    ] {
        let dir = root.join(name);
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
    }
    let cache = root.join(".cache");
    for asset in &spec.assets {
        fs::remove_file(cache.join(&asset.file)).ok();
        fs::remove_file(cache.join(format!("{}.part", asset.file))).ok();
    }
    if read_active(root).as_deref() == Some(spec.id.as_str()) {
        fs::remove_file(active_path(root)).ok();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(name)
            .tempdir()
            .expect("temp dir")
    }

    fn fake_install(root: &Path, spec: &RuntimeSpec) {
        let dir = root.join(&spec.id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(server_name()), b"stub").unwrap();
        let marker = InstallMarker {
            id: spec.id.clone(),
            tag: spec.tag.clone(),
            backend: spec.backend,
            installed_at: "now".into(),
        };
        std::fs::write(
            dir.join("runtime.json"),
            serde_json::to_vec(&marker).unwrap(),
        )
        .unwrap();
    }

    fn zip_with(name: &str, entries: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf) {
        let dir = temp_root(name);
        let path = dir.path().join("test.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (entry, bytes) in entries {
            writer.start_file(*entry, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
        (dir, path)
    }

    #[test]
    fn catalog_is_pinned_and_consistent() {
        assert!(!catalog().is_empty());
        let mut ids: Vec<&str> = catalog().iter().map(|spec| spec.id.as_str()).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len(), "runtime ids must be unique");

        for spec in catalog() {
            assert!(spec.tag.starts_with('b'), "{} has no release tag", spec.id);
            assert!(!spec.assets.is_empty(), "{} has no assets", spec.id);
            for asset in &spec.assets {
                assert!(asset.file.ends_with(".zip"), "{} is not a zip", asset.file);
                assert!(asset.size > 0, "{} has no size", asset.file);
                assert_eq!(asset.sha256.len(), 64, "{} needs a SHA-256", asset.file);
                assert!(
                    asset.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()),
                    "{} has a malformed SHA-256",
                    asset.file
                );
            }
        }
    }

    #[test]
    fn machine_picks_its_backend() {
        let cuda13 = MachineProfile {
            llama_cpp_build: "CUDA 13".into(),
            ..MachineProfile::default()
        };
        let cuda12 = MachineProfile {
            llama_cpp_build: "CUDA 12".into(),
            ..MachineProfile::default()
        };
        assert_eq!(recommended(&cuda13).backend, Backend::Cuda13);
        assert_eq!(recommended(&cuda12).backend, Backend::Cuda12);
    }

    #[test]
    fn resolve_prefers_active_then_best_installed() {
        let root = temp_root("lore-runtime-resolve");
        let machine = MachineProfile {
            llama_cpp_build: "CUDA 12".into(),
            ..MachineProfile::default()
        };
        let cpu = by_id("llama-b13171-cpu").unwrap();
        let cuda12 = by_id("llama-b13171-cuda12").unwrap();

        assert!(resolve_at(root.path(), &machine).is_none());

        fake_install(root.path(), cpu);
        assert_eq!(resolve_at(root.path(), &machine).unwrap().id, cpu.id);

        fake_install(root.path(), cuda12);
        assert_eq!(resolve_at(root.path(), &machine).unwrap().id, cuda12.id);

        activate_at(root.path(), cpu).unwrap();
        assert_eq!(resolve_at(root.path(), &machine).unwrap().id, cpu.id);
    }

    #[test]
    fn removal_clears_the_active_pointer() {
        let root = temp_root("lore-runtime-remove");
        let cpu = by_id("llama-b13171-cpu").unwrap();
        fake_install(root.path(), cpu);
        activate_at(root.path(), cpu).unwrap();
        assert_eq!(read_active(root.path()).as_deref(), Some(cpu.id.as_str()));

        remove_at(root.path(), cpu).unwrap();
        assert!(!root.path().join(&cpu.id).exists());
        assert!(read_active(root.path()).is_none());
    }

    #[test]
    fn extraction_stays_inside_the_destination() {
        let (zip_dir, zip) = zip_with(
            "lore-runtime-zip",
            &[
                ("llama-server.exe", b"server"),
                ("ggml.dll", b"dll"),
                ("../escape.txt", b"nope"),
            ],
        );
        let dest = zip_dir.path().join("out");
        std::fs::create_dir_all(&dest).unwrap();
        extract_zip(&zip, &dest).unwrap();

        assert!(dest.join("llama-server.exe").is_file());
        assert!(dest.join("ggml.dll").is_file());
        assert!(!zip_dir.path().join("escape.txt").exists());
    }

    #[test]
    fn install_requires_the_server_binary() {
        let (zip_dir, zip) = zip_with("lore-runtime-noserver", &[("readme.txt", b"hi")]);
        let root = zip_dir.path().join("root");
        let cpu = by_id("llama-b13171-cpu").unwrap();
        let result = install_from_zips_at(&root, cpu, &[zip]);
        assert!(result.is_err());
        assert!(!root.join(&cpu.id).exists());
        assert!(!root.join(format!("{}.partial", cpu.id)).exists());
    }

    #[test]
    fn cancelled_install_stops_before_any_download_or_extraction() {
        let root = temp_root("lore-runtime-cancel");
        let spec = by_id("llama-b13171-cpu").unwrap();
        let cancel = AtomicBool::new(true);
        let error = install_with_cancel_at(root.path(), spec, &mut |_, _| {}, &cancel).unwrap_err();
        assert!(error.to_string().contains("cancelled"));
        assert!(!root.path().join(&spec.id).exists());
        assert!(!root.path().join(format!("{}.partial", spec.id)).exists());
    }

    #[test]
    fn replacement_with_dotted_id_cleans_the_matching_backup() {
        let root = temp_root("lore-runtime-dotted");
        let mut spec = by_id("llama-b13171-cpu").unwrap().clone();
        spec.id = "llama-1.8-cpu".into();
        fake_install(root.path(), &spec);
        let stale_backup = root.path().join(format!("{}.old", spec.id));
        std::fs::create_dir_all(&stale_backup).unwrap();
        std::fs::write(stale_backup.join("stale"), b"old").unwrap();
        let (zip_dir, zip) = zip_with("lore-runtime-dotted-zip", &[("llama-server.exe", b"new")]);

        install_from_zips_at(root.path(), &spec, &[zip]).unwrap();

        assert!(!stale_backup.exists());
        assert_eq!(
            std::fs::read(root.path().join(&spec.id).join(server_name())).unwrap(),
            b"new"
        );
        let _ = zip_dir;
    }
}
