//! Small filesystem helpers shared by the vault writers.
//!
//! Lore keeps the plain files as the master copy, so a crash must never leave a
//! half-written `book.json`, `chunks.jsonl` or correction file. Every writer
//! goes through one path: write a uniquely named temporary file in the same
//! directory, flush it, then rename it over the destination. `rename` replaces
//! an existing file on both Unix and Windows, so the destination is never
//! deleted first.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::Result;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Strip a UTF-8 byte-order mark written by some Windows editors.
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

pub(crate) fn temp_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos())
        .unwrap_or(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".{name}.{}.{nanos}.{sequence}.tmp",
        std::process::id()
    ))
}

/// Write `contents` to `path` atomically.
pub fn write_atomic(path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let temporary = temp_path(path);
    {
        let mut file = File::create(&temporary)?;
        file.write_all(contents.as_ref())?;
        file.flush()?;
        // Best effort: a power cut after this point still leaves either the
        // old file or the complete new one.
        let _ = file.sync_all();
    }

    #[cfg(windows)]
    let rename_result = {
        let mut last = Ok(());
        for delay_ms in [0u64, 10, 30, 80] {
            if delay_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            match std::fs::rename(&temporary, path) {
                Ok(()) => {
                    last = Ok(());
                    break;
                }
                Err(error)
                    if error.kind() == std::io::ErrorKind::PermissionDenied
                        || matches!(error.raw_os_error(), Some(5 | 32 | 33)) =>
                {
                    last = Err(error);
                }
                Err(error) => {
                    last = Err(error);
                    break;
                }
            }
        }
        last
    };
    #[cfg(not(windows))]
    let rename_result = std::fs::rename(&temporary, path);
    match rename_result {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error.into())
        }
    }
}

/// Write text atomically.
pub fn write_text_atomic(path: &Path, contents: &str) -> Result<()> {
    write_atomic(path, contents.as_bytes())
}

/// Write pretty-printed JSON atomically.
pub fn write_json_atomic<T: serde::Serialize>(path: &Path, value: &T) -> Result<()> {
    let text = serde_json::to_string_pretty(value)?;
    write_text_atomic(path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_existing_file_without_a_gap() {
        let dir = std::env::temp_dir().join(format!("lore-fsutil-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");

        std::fs::write(&path, "old").unwrap();
        write_text_atomic(&path, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        write_atomic(&path, b"third").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "third");

        std::fs::remove_dir_all(dir).ok();
    }
}
