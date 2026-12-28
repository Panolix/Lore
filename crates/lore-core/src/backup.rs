//! Copy the human-owned part of a vault into a new folder and hash every file.
//!
//! `.lore/` is deliberately excluded: it is a rebuildable SQLite cache. The
//! copy keeps the rest of the vault root, including `books/`, `catalog/`,
//! `curriculum/`, `eval/`, `proposals.jsonl`, `lore.toml`, `machine.toml` and
//! `vault.json`, so future root-level master files are covered automatically.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::{CoreError, Result, Vault};

#[derive(Debug, Clone)]
pub struct BackupReport {
    pub out: PathBuf,
    pub files: usize,
    pub bytes: u64,
    pub manifest: PathBuf,
}

/// A timestamped folder name that is safe on Windows.
pub fn backup_folder_name() -> String {
    format!(
        "Lore-backup-{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    )
}

fn normalize_lexically(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolve `..` and existing symlinks so containment checks cannot be bypassed
/// by an equivalent path spelling.
fn resolve_for_compare(path: &Path) -> PathBuf {
    let lexical =
        normalize_lexically(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()));
    let mut existing = lexical.as_path();
    let mut suffix: Vec<PathBuf> = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            break;
        };
        suffix.push(PathBuf::from(name));
        let Some(parent) = existing.parent() else {
            break;
        };
        existing = parent;
    }
    let mut resolved = std::fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf());
    for part in suffix.into_iter().rev() {
        resolved.push(part);
    }
    resolved
}

/// Copy `vault` to `out`. `out` must not exist or must be an empty directory;
/// it is never created inside `.lore/`. A backup destination inside the vault
/// is skipped during the copy so the archive cannot include itself.
pub fn backup_vault(vault: &Vault, out: &Path) -> Result<BackupReport> {
    let root = resolve_for_compare(vault.root());
    let out = resolve_for_compare(out);
    let cache = resolve_for_compare(&vault.cache_dir());

    if out == root {
        return Err(CoreError::msg(
            "backup folder cannot be the vault root itself",
        ));
    }
    if out.starts_with(&cache) {
        return Err(CoreError::msg(
            "backup folder cannot live inside the disposable .lore cache",
        ));
    }
    let created_out = !out.exists();
    if !created_out {
        let mut entries = fs::read_dir(&out).map_err(|error| CoreError::msg(error.to_string()))?;
        if entries.next().is_some() {
            return Err(CoreError::msg(format!(
                "backup folder is not empty: {}",
                out.display()
            )));
        }
    } else {
        fs::create_dir_all(&out).map_err(|error| CoreError::msg(error.to_string()))?;
    }

    let result = (|| -> Result<(usize, u64, PathBuf)> {
        let mut files = 0usize;
        let mut bytes = 0u64;
        let mut hashes: Vec<(String, String)> = Vec::new();
        for entry in fs::read_dir(&root).map_err(|error| CoreError::msg(error.to_string()))? {
            let entry = entry.map_err(|error| CoreError::msg(error.to_string()))?;
            let name = entry.file_name();
            if name == ".lore" || name == "backups" {
                continue;
            }
            let source = entry.path();
            let destination = out.join(&name);
            copy_entry(
                &source,
                &destination,
                &out,
                &out,
                &mut files,
                &mut bytes,
                &mut hashes,
            )?;
        }

        let manifest = write_manifest(&out, hashes)?;
        Ok((files, bytes, manifest))
    })();
    match result {
        Ok((files, bytes, manifest)) => Ok(BackupReport {
            out,
            files,
            bytes,
            manifest,
        }),
        Err(error) => {
            if created_out {
                let _ = fs::remove_dir_all(&out);
            }
            Err(error)
        }
    }
}

fn copy_entry(
    source: &Path,
    destination: &Path,
    exclude: &Path,
    backup_root: &Path,
    files: &mut usize,
    bytes: &mut u64,
    hashes: &mut Vec<(String, String)>,
) -> Result<()> {
    if resolve_for_compare(source) == exclude {
        return Ok(());
    }
    let metadata =
        fs::symlink_metadata(source).map_err(|error| CoreError::msg(error.to_string()))?;
    if metadata.file_type().is_symlink() {
        // Vaults are plain folders; do not follow links that could escape the
        // vault or create cycles in the backup.
        return Ok(());
    }
    if metadata.is_dir() {
        fs::create_dir_all(destination).map_err(|error| CoreError::msg(error.to_string()))?;
        for entry in fs::read_dir(source).map_err(|error| CoreError::msg(error.to_string()))? {
            let entry = entry.map_err(|error| CoreError::msg(error.to_string()))?;
            let child = entry.path();
            let child_destination = destination.join(entry.file_name());
            copy_entry(
                &child,
                &child_destination,
                exclude,
                backup_root,
                files,
                bytes,
                hashes,
            )?;
        }
        return Ok(());
    }
    if metadata.is_file() {
        let hash = copy_file_and_hash(source, destination, files, bytes)?;
        let relative = destination
            .strip_prefix(backup_root)
            .map_err(|error| CoreError::msg(error.to_string()))?
            .to_string_lossy()
            .replace('\\', "/");
        if relative != "manifest.sha256" {
            hashes.push((relative, hash));
        }
    }
    Ok(())
}

fn copy_file_and_hash(
    source: &Path,
    destination: &Path,
    files: &mut usize,
    bytes: &mut u64,
) -> Result<String> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|error| CoreError::msg(error.to_string()))?;
    }
    let mut reader = fs::File::open(source).map_err(|error| CoreError::msg(error.to_string()))?;
    let mut writer =
        fs::File::create(destination).map_err(|error| CoreError::msg(error.to_string()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut copied = 0u64;
    loop {
        let read = reader
            .read(&mut buf)
            .map_err(|error| CoreError::msg(error.to_string()))?;
        if read == 0 {
            break;
        }
        writer
            .write_all(&buf[..read])
            .map_err(|error| CoreError::msg(error.to_string()))?;
        hasher.update(&buf[..read]);
        copied = copied.saturating_add(read as u64);
    }
    writer
        .flush()
        .map_err(|error| CoreError::msg(error.to_string()))?;
    *files += 1;
    *bytes = bytes.saturating_add(copied);
    let digest = hasher.finalize();
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn write_manifest(root: &Path, mut entries: Vec<(String, String)>) -> Result<PathBuf> {
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut text = String::new();
    for (relative, hash) in entries {
        text.push_str(&hash);
        text.push_str("  ");
        text.push_str(&relative);
        text.push('\n');
    }
    let manifest = root.join("manifest.sha256");
    crate::fsutil::write_text_atomic(&manifest, &text)?;
    Ok(manifest)
}

#[cfg(test)]
fn collect_files(root: &Path, directory: &Path, entries: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(directory).map_err(|error| CoreError::msg(error.to_string()))? {
        let entry = entry.map_err(|error| CoreError::msg(error.to_string()))?;
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map_err(|error| CoreError::msg(error.to_string()))?;
        if relative == Path::new("manifest.sha256") {
            continue;
        }
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| CoreError::msg(error.to_string()))?;
        if metadata.is_dir() {
            collect_files(root, &path, entries)?;
        } else if metadata.is_file() {
            entries.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_skips_cache_and_hashes_the_master_files() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::create_dir_all(vault.book_dir("math6")).unwrap();
        std::fs::write(vault.book_dir("math6").join("book.json"), "{}").unwrap();
        std::fs::write(vault.config_path(), "version = 2\n").unwrap();
        std::fs::create_dir_all(vault.root().join("curriculum")).unwrap();
        std::fs::write(vault.root().join("curriculum/gy.yaml"), "id: gy\n").unwrap();
        std::fs::write(vault.cache_dir().join("state.sqlite"), "cache").unwrap();

        let out = dir.path().join("backup");
        let report = backup_vault(&vault, &out).unwrap();

        assert!(out.join("books/math6/book.json").is_file());
        assert!(out.join("lore.toml").is_file());
        assert!(out.join("curriculum/gy.yaml").is_file());
        assert!(!out.join(".lore").exists());
        assert!(report.files >= 3);
        let manifest = std::fs::read_to_string(report.manifest).unwrap();
        assert!(manifest.contains("books/math6/book.json"));
        assert!(manifest.contains("curriculum/gy.yaml"));
        assert!(!manifest.contains(".lore"));
    }

    #[test]
    fn backup_manifest_skips_only_the_root_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("books/math6/notes")).unwrap();
        std::fs::write(root.join("manifest.sha256"), "root manifest").unwrap();
        std::fs::write(
            root.join("books/math6/notes/manifest.sha256"),
            "nested manifest",
        )
        .unwrap();

        let mut entries = Vec::new();
        collect_files(root, root, &mut entries).unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].replace('\\', "/"),
            "books/math6/notes/manifest.sha256"
        );
    }

    #[test]
    fn backup_refuses_a_non_empty_destination() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let out = dir.path().join("backup");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("existing"), "x").unwrap();
        assert!(backup_vault(&vault, &out).is_err());
    }
}
