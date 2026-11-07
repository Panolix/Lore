use std::path::{Path, PathBuf};

use crate::error::Result;

/// Per-machine settings: which vault is open.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub vault: Option<PathBuf>,
    #[serde(default)]
    pub recent_vaults: Vec<PathBuf>,
}

impl AppConfig {
    pub fn path() -> PathBuf {
        app_config_dir().join("config.toml")
    }

    /// Never fails: a corrupt config falls back to defaults.
    pub fn load() -> Self {
        let path = Self::path();
        std::fs::read_to_string(path)
            .ok()
            .map(|text| strip_bom(&text).to_string())
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn remember_vault(&mut self, root: &Path) {
        self.vault = Some(root.to_path_buf());
        self.recent_vaults.retain(|p| p != root);
        self.recent_vaults.insert(0, root.to_path_buf());
        self.recent_vaults.truncate(8);
    }
}

/// Per-vault settings, stored next to the books so the vault is self-describing.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct VaultConfig {
    pub version: u32,
    pub language: String,
    /// `pymupdf` (fast, digital PDFs) or `paddleocr` (scans, later).
    pub extractor: String,
    #[serde(default = "default_dpi")]
    pub dpi: u32,
    #[serde(default = "default_true")]
    pub page_images: bool,
    #[serde(default = "default_true")]
    pub figures: bool,
    /// 1.0 = 100%. Applies to the whole UI.
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    pub caption_model: String,
    pub summarizer_model: String,
    pub embedding_model: String,
    pub reranker_model: String,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            version: 1,
            language: "de".to_string(),
            extractor: "pymupdf".to_string(),
            dpi: 140,
            page_images: true,
            figures: true,
            ui_scale: 1.15,
            caption_model: "qwen2.5-vl-3b-q4".to_string(),
            summarizer_model: "qwen2.5-14b-q4".to_string(),
            embedding_model: "qwen3-embedding-4b-q4".to_string(),
            reranker_model: "bge-reranker-v2-m3-q8".to_string(),
        }
    }
}

impl VaultConfig {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .map(|text| strip_bom(&text).to_string())
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }
}

fn default_dpi() -> u32 {
    140
}

/// Some Windows editors write a UTF-8 BOM; TOML does not accept it.
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

fn default_true() -> bool {
    true
}

fn default_ui_scale() -> f32 {
    1.15
}

pub fn app_config_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("Lore");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = crate::vault::home_dir() {
            return home
                .join("Library")
                .join("Application Support")
                .join("Lore");
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(home) = crate::vault::home_dir() {
            return home.join(".config").join("lore");
        }
    }
    PathBuf::from(".lore-config")
}
