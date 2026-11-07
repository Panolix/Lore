use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::Result;

/// A vault is a plain folder. Everything derived lives in `.folio/` and is disposable.
#[derive(Debug, Clone)]
pub struct Vault {
    root: PathBuf,
}

impl Vault {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        // Absolute from the start: the sidecar runs with its own working directory.
        let root = std::path::absolute(&root).unwrap_or(root);
        let vault = Self { root };
        vault.ensure_layout()?;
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
        self.root.join(".folio")
    }

    pub fn db_path(&self) -> PathBuf {
        self.cache_dir().join("state.sqlite")
    }

    pub fn config_path(&self) -> PathBuf {
        self.root.join("folio.toml")
    }

    pub fn book_dir(&self, slug: &str) -> PathBuf {
        self.books_dir().join(slug)
    }

    pub fn book_source(&self, slug: &str) -> PathBuf {
        self.book_dir(slug).join("source.pdf")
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

/// Default vault location, overridable with `FOLIO_VAULT`.
pub fn default_vault_root() -> PathBuf {
    if let Ok(explicit) = std::env::var("FOLIO_VAULT") {
        return PathBuf::from(explicit);
    }
    match home_dir() {
        Some(home) => home.join("Documents").join("Folio"),
        None => PathBuf::from("folio-vault"),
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
        let lower = ch.to_ascii_lowercase();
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
    } else {
        out
    }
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
        assert_eq!(slugify("  ...  "), "book");
        assert_eq!(slugify("Biologie_Klausur"), "biologie-klausur");
    }

    #[test]
    fn unique_slug_appends_suffix() {
        let dir = std::env::temp_dir().join(format!("folio-test-{}", std::process::id()));
        let vault = Vault::open(&dir).unwrap();
        std::fs::create_dir_all(vault.book_dir("mathe-6")).unwrap();

        assert_eq!(vault.unique_slug("Mathe 6"), "mathe-6-2");
        std::fs::remove_dir_all(dir).ok();
    }
}
