use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::db::{FigureRow, Store};
use crate::error::Result;
use crate::fsutil::write_json_atomic;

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
}
