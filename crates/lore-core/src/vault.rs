use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::db::{FigureRow, Store};
use crate::error::Result;
use crate::fsutil::write_json_atomic;

/// Advisory guard held by a running vault writer (ingest, or the startup
/// recovery's exclusive window). The operating system releases the underlying
/// file lock if the owning process exits, even abnormally, so an abandoned job
/// never blocks recovery forever.
#[derive(Debug)]
pub struct WriterGuard {
    _file: File,
}

impl WriterGuard {
    pub(crate) fn from_file(file: File) -> Self {
        Self { _file: file }
    }
}

impl Drop for WriterGuard {
    fn drop(&mut self) {
        // Release the advisory lock explicitly before closing the descriptor.
        // On Unix an `flock` lock belongs to the open file description, and a
        // child process spawned by another thread inherits a copy of every open
        // descriptor until it execs. Closing our handle alone leaves the lock
        // held by that copy for that window; unlocking through our handle
        // releases the lock for every copy immediately.
        let _ = self._file.unlock();
    }
}

/// A vault is a plain folder. Everything derived lives in `.lore/` and is disposable.
#[derive(Debug, Clone)]
pub struct Vault {
    root: PathBuf,
}

impl Vault {
    /// Describe a location without creating folders or touching master files.
    /// Used by read-only workers and the startup error screen.
    pub fn location(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let root = std::path::absolute(&root).unwrap_or(root);
        Self { root }
    }

    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let vault = Self::location(root);
        vault.ensure_layout()?;
        crate::bookfile::ensure_vault_file(vault.root(), env!("CARGO_PKG_VERSION"))?;
        Ok(vault)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn ensure_layout(&self) -> Result<()> {
        std::fs::create_dir_all(self.books_dir())?;
        std::fs::create_dir_all(self.cache_dir())?;
        std::fs::create_dir_all(self.root.join("catalog"))?;
        Ok(())
    }

    pub fn books_dir(&self) -> PathBuf {
        self.root.join("books")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.root.join(".lore")
    }

    pub fn db_path(&self) -> PathBuf {
        self.cache_dir().join("state.sqlite")
    }

    pub fn config_path(&self) -> PathBuf {
        self.root.join("lore.toml")
    }

    pub fn book_dir(&self, slug: &str) -> PathBuf {
        self.books_dir().join(slug)
    }

    pub fn book_source(&self, slug: &str) -> Result<PathBuf> {
        let dir = self.book_dir(slug);
        let file = crate::read_book_file(&dir)?;
        crate::source_path(
            &dir,
            file.as_ref()
                .map(|file| file.source_file.as_str())
                .unwrap_or("source.pdf"),
        )
    }

    pub fn book_markdown(&self, slug: &str) -> PathBuf {
        self.book_dir(slug).join("book.md")
    }

    /// Pick `base`, or `base-2`, `base-3`... if the folder already exists.
    pub fn unique_slug(&self, base: &str) -> String {
        let base = slugify(base);
        let mut candidate = base.clone();
        let mut n = 2;
        while self.book_dir(&candidate).exists() {
            candidate = format!("{base}-{n}");
            n += 1;
        }
        candidate
    }

    fn lock_file(&self, name: &str) -> Result<File> {
        let dir = self.cache_dir().join("locks");
        std::fs::create_dir_all(&dir)?;
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(name))?;
        Ok(file)
    }

    /// Join the active-writer set for this vault. Several ingests of different
    /// books can run at once; each holds a shared lock. Recovery needs the
    /// exclusive lock, so it can tell live writers from abandoned jobs.
    pub fn lock_writer_shared(&self) -> Result<WriterGuard> {
        let file = self.lock_file("writer.lock")?;
        file.lock_shared()?;
        Ok(WriterGuard { _file: file })
    }

    /// Take the exclusive writer lock without waiting. Returns `Ok(None)` while
    /// any live ingest holds the shared lock.
    pub fn try_lock_writer_exclusive(&self) -> Result<Option<WriterGuard>> {
        let file = self.lock_file("writer.lock")?;
        match file.try_lock() {
            Ok(()) => Ok(Some(WriterGuard { _file: file })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// Whole-vault operations must not race a job committing one material.
    pub fn lock_vault_operation(&self) -> Result<WriterGuard> {
        self.try_lock_writer_exclusive()?.ok_or_else(|| {
            crate::CoreError::msg(
                "another vault operation is active; wait for it to finish and retry",
            )
        })
    }

    /// Take the vault lock before the book lock. UI writes should fail
    /// promptly instead of waiting behind model inference or a backup.
    pub fn lock_material_write(&self, slug: &str) -> Result<(WriterGuard, WriterGuard)> {
        let file = self.lock_file("writer.lock")?;
        file.try_lock_shared()
            .map_err(|err| crate::CoreError::msg(format!("vault is busy: {err}")))?;
        // Hold the shared lock in a guard so the error path also unlocks
        // explicitly when the busy book lock cannot be taken.
        let writer = WriterGuard { _file: file };
        let book = self.try_lock_book(slug)?.ok_or_else(|| {
            crate::CoreError::msg(format!("another Lore job is already processing '{slug}'"))
        })?;
        Ok((writer, book))
    }

    /// Serialise work on one book folder. Returns `Ok(None)` when another
    /// process is already ingesting the same book.
    pub fn try_lock_book(&self, slug: &str) -> Result<Option<WriterGuard>> {
        let file = self.lock_file(&format!("book-{slug}.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(WriterGuard { _file: file })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// Atomically create and return a fresh book folder (`base`, `base-2`, ...).
    /// `create_dir` fails if another process reserved the same name first, so
    /// two concurrent ingests with identical titles never share a folder.
    pub fn reserve_book_dir(&self, base: &str) -> Result<(String, PathBuf)> {
        let base = slugify(base);
        let mut n = 1u32;
        loop {
            let candidate = if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            let dir = self.book_dir(&candidate);
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok((candidate, dir)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    n += 1;
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
}

/// Default vault location, overridable with `LORE_VAULT`.
pub fn default_vault_root() -> PathBuf {
    if let Ok(explicit) = std::env::var("LORE_VAULT") {
        return PathBuf::from(explicit);
    }
    match home_dir() {
        Some(home) => home.join("Documents").join("Lore"),
        None => PathBuf::from("lore-vault"),
    }
}

pub fn home_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

/// Filesystem-safe slug with German transliteration (ä → ae, ß → ss).
pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;

    for ch in input.chars() {
        // `to_ascii_lowercase` leaves Ä Ö Ü untouched, so transliteration would
        // turn "Übungen" into "bungen". Lowercase Unicode first.
        let lower = ch.to_lowercase().next().unwrap_or(ch);
        let mapped: Option<&str> = match lower {
            'ä' => Some("ae"),
            'ö' => Some("oe"),
            'ü' => Some("ue"),
            'ß' => Some("ss"),
            c if c.is_ascii_alphanumeric() => {
                if pending_dash && !out.is_empty() {
                    out.push('-');
                }
                pending_dash = false;
                out.push(c);
                None
            }
            _ => {
                pending_dash = true;
                None
            }
        };

        if let Some(rep) = mapped {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push_str(rep);
        }
    }

    let out: String = out.chars().take(64).collect();
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "book".to_string()
    } else if is_windows_reserved_name(&out) {
        format!("{out}-book")
    } else {
        out
    }
}

fn is_windows_reserved_name(name: &str) -> bool {
    matches!(
        name,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

/// Read `figures.json`. A missing file is an empty list, not an error.
pub fn read_figures(path: &Path) -> Result<Vec<FigureRow>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(crate::fsutil::strip_bom(&text))?)
}

/// Write `figures.json` atomically.
pub fn write_figures(path: &Path, figures: &[FigureRow]) -> Result<()> {
    write_json_atomic(path, &figures)
}

/// Self-describing stage manifest, so the vault still explains itself without `.lore/`.
pub fn write_stage_manifest(store: &Store, book_id: i64, book_dir: &Path) {
    let stages = store.stages(book_id).unwrap_or_default();
    let payload: Vec<serde_json::Value> = stages
        .iter()
        .map(|run| {
            serde_json::json!({
                "stage": run.stage.as_str(),
                "status": run.status.as_str(),
                "tool": run.tool,
                "message": run.message,
                "started_at": run.started_at,
                "finished_at": run.finished_at,
            })
        })
        .collect();

    let _ = write_json_atomic(&book_dir.join("stages.json"), &payload);
}

/// Restore `stages.json` rows written on another machine back into SQLite's
/// `stage_runs` cache during `rescan` so UI stage badges reflect real state.
pub fn restore_stage_manifest(store: &Store, book_id: i64, book_dir: &Path) -> Result<()> {
    let path = book_dir.join("stages.json");
    if !path.is_file() {
        return Ok(());
    }
    let text = std::fs::read_to_string(&path)?;
    let entries: Vec<serde_json::Value> = serde_json::from_str(crate::fsutil::strip_bom(&text))?;
    let existing = store.stages(book_id).unwrap_or_default();
    for entry in entries {
        let Some(stage_str) = entry.get("stage").and_then(|v| v.as_str()) else {
            continue;
        };
        let Ok(stage) = stage_str.parse::<crate::Stage>() else {
            continue;
        };
        let Some(status_str) = entry.get("status").and_then(|v| v.as_str()) else {
            continue;
        };
        let Ok(status) = status_str.parse::<crate::StageStatus>() else {
            continue;
        };
        // Never overwrite an active/already-populated local row.
        if existing.iter().any(|row| row.stage == stage) {
            continue;
        }
        // Only restore terminal statuses; a stale "running" from another machine is not active here.
        let safe_status = if status == crate::StageStatus::Running {
            continue;
        } else {
            status
        };
        let message = entry.get("message").and_then(|v| v.as_str());
        let tool = entry.get("tool").and_then(|v| v.as_str());
        store.finish_stage(book_id, stage, safe_status, message, tool)?;
    }
    Ok(())
}

/// Read `summaries.json`. A missing file is an empty list, not an error.
pub fn read_summaries(path: &Path) -> Result<Vec<crate::summaries::SummaryRow>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(crate::fsutil::strip_bom(&text))?)
}

/// Write `summaries.json` atomically.
pub fn write_summaries(path: &Path, summaries: &[crate::summaries::SummaryRow]) -> Result<()> {
    write_json_atomic(path, &summaries)
}

/// Streaming SHA-256 of a file.
pub fn sha256_file(path: &Path) -> Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::with_capacity(1 << 20, file);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];

    loop {
        let read = reader.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }

    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_handles_german() {
        assert_eq!(
            slugify("Mathematik 6 — Brüche & Prozent"),
            "mathematik-6-brueche-prozent"
        );
        assert_eq!(slugify("Übungen"), "uebungen");
        assert_eq!(slugify("Ärger über Öl"), "aerger-ueber-oel");
        assert_eq!(slugify("  ...  "), "book");
        assert_eq!(slugify("Biologie_Klausur"), "biologie-klausur");
    }

    #[test]
    fn unique_slug_appends_suffix() {
        let dir = std::env::temp_dir().join(format!("lore-test-{}", std::process::id()));
        let vault = Vault::open(&dir).unwrap();
        std::fs::create_dir_all(vault.book_dir("mathe-6")).unwrap();

        assert_eq!(vault.unique_slug("Mathe 6"), "mathe-6-2");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn figures_roundtrip_keeps_ai_captions() {
        let dir = std::env::temp_dir().join(format!("lore-figures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("figures.json");

        let figures = vec![FigureRow {
            figure_id: "p0002-f01".into(),
            page: 2,
            path: "figures/p0002-f01.png".into(),
            width: 640,
            height: 480,
            caption: Some("Ein Querschnitt durch ein Blatt.".into()),
            ai_draft: None,
            revisions: Vec::new(),
            reviewed: false,
            ai_generated: true,
            provenance: Default::default(),
        }];

        write_figures(&path, &figures).unwrap();
        let back = read_figures(&path).unwrap();

        assert_eq!(back.len(), 1);
        assert_eq!(back[0].figure_id, "p0002-f01");
        assert!(back[0].ai_generated);
        assert_eq!(
            back[0].caption.as_deref(),
            Some("Ein Querschnitt durch ein Blatt.")
        );

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn summaries_roundtrip_keeps_review_state() {
        let dir = std::env::temp_dir().join(format!("lore-summaries-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("summaries.json");

        let rows = vec![crate::summaries::SummaryRow {
            id: "chapter-01".into(),
            level: "chapter".into(),
            parent: None,
            title: "Kapitel 1".into(),
            pages: "1-4".into(),
            text: "Zusammenfassung".into(),
            ai_draft: None,
            revisions: Vec::new(),
            ai_generated: true,
            reviewed: true,
            model: Some("qwen3.5-9b-q4".into()),
            source_hash: String::new(),
        }];

        write_summaries(&path, &rows).unwrap();
        let back = read_summaries(&path).unwrap();

        assert_eq!(back.len(), 1);
        assert!(back[0].reviewed);
        assert!(back[0].ai_generated);
        assert_eq!(back[0].text, "Zusammenfassung");

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn slug_avoids_windows_reserved_device_names() {
        assert_eq!(slugify("CON"), "con-book");
        assert_eq!(slugify("aux"), "aux-book");
        assert_eq!(slugify("LPT1"), "lpt1-book");
        assert_eq!(slugify("com3"), "com3-book");
    }

    #[test]
    fn shared_writer_lock_blocks_recovery_until_all_ingests_finish() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let first = vault.lock_writer_shared().unwrap();
        let second = vault.lock_writer_shared().unwrap();
        // Recovery needs exclusivity: a live ingest must block it.
        assert!(vault.try_lock_writer_exclusive().unwrap().is_none());
        drop(first);
        assert!(vault.try_lock_writer_exclusive().unwrap().is_none());
        drop(second);
        let exclusive = vault.try_lock_writer_exclusive().unwrap();
        assert!(exclusive.is_some());
        // The OS releases the advisory lock when the owning handle is closed.
        drop(exclusive);
        assert!(vault.try_lock_writer_exclusive().unwrap().is_some());
    }

    #[test]
    fn active_material_writers_block_recovery_and_conflicting_writes() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let guard = vault.lock_material_write("a").unwrap();
        assert!(vault.lock_material_write("a").is_err());
        assert!(vault.lock_material_write("b").is_ok());
        assert!(vault.lock_vault_operation().is_err());
        drop(guard);
        let _exclusive = vault.lock_vault_operation().unwrap();
        assert!(vault.lock_material_write("a").is_err());
    }

    #[test]
    fn book_locks_are_per_slug() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let first = vault.try_lock_book("history").unwrap();
        assert!(first.is_some());
        assert!(vault.try_lock_book("history").unwrap().is_none());
        assert!(vault.try_lock_book("math").unwrap().is_some());
        drop(first);
        assert!(vault.try_lock_book("history").unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn dropping_a_writer_guard_unlocks_even_while_a_duplicated_descriptor_stays_open() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let guard = vault.try_lock_book("history").unwrap().unwrap();
        // A forked child inherits a copy of the lock descriptor until it execs.
        // Both descriptors share one open file description, so closing ours
        // alone would leave the inherited copy holding the lock.
        let inherited = guard._file.try_clone().unwrap();
        drop(guard);
        assert!(vault.try_lock_book("history").unwrap().is_some());
        drop(inherited);
    }

    #[test]
    fn concurrent_reservations_of_the_same_title_get_distinct_folders() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let vault = vault.clone();
                std::thread::spawn(move || vault.reserve_book_dir("Geschichte 7").unwrap().0)
            })
            .collect();
        let mut slugs: Vec<String> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        slugs.sort();
        slugs.dedup();
        assert_eq!(slugs.len(), 8, "every reservation must get its own folder");
        for slug in &slugs {
            assert!(vault.book_dir(slug).is_dir(), "{slug} must exist");
        }
        assert!(slugs.contains(&"geschichte-7".to_string()));
        assert!(slugs.contains(&"geschichte-7-8".to_string()));
    }
}
