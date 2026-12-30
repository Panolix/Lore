use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::fsutil::write_text_atomic;

/// A saved backend choice. `None` on a book means inherit the vault setting;
/// `Some(Auto)` instead uses availability regardless of the vault setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Extractor {
    Auto,
    Pymupdf,
    Docling,
}

impl Extractor {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Pymupdf, Self::Docling];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Pymupdf => "pymupdf",
            Self::Docling => "docling",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (Docling when installed)",
            Self::Pymupdf => "PyMuPDF + Tesseract",
            Self::Docling => "Docling",
        }
    }
}

impl std::str::FromStr for Extractor {
    type Err = crate::error::CoreError;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "auto" => Ok(Self::Auto),
            "pymupdf" => Ok(Self::Pymupdf),
            "docling" => Ok(Self::Docling),
            _ => Err(crate::error::CoreError::msg(format!(
                "unknown extractor '{value}'; expected auto, pymupdf or docling"
            ))),
        }
    }
}

/// Interface language for the desktop application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiLanguage {
    #[default]
    De,
    En,
}

impl UiLanguage {
    pub const ALL: [Self; 2] = [Self::De, Self::En];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::De => "de",
            Self::En => "en",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::De => "Deutsch",
            Self::En => "English",
        }
    }
}

/// Per-machine settings: which vault is open, UI language, and how the window is scaled.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub vault: Option<PathBuf>,
    pub recent_vaults: Vec<PathBuf>,
    /// 1.0 = 100%. Machine-local, so it does not live in the vault.
    pub ui_scale: f32,
    /// Desktop UI language (`de` by default).
    pub ui_language: UiLanguage,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            vault: None,
            recent_vaults: Vec::new(),
            ui_scale: 1.0,
            ui_language: UiLanguage::De,
        }
    }
}

impl AppConfig {
    pub fn path() -> PathBuf {
        app_config_dir().join("config.toml")
    }

    /// Never fails and never writes: a corrupt config falls back to defaults in
    /// memory. `save` quarantines the old file as `.toml.corrupt` before
    /// replacing it, so read-only commands and MCP cannot mutate config files.
    pub fn load() -> Self {
        let path = Self::path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let text = strip_bom(&text);
        match toml::from_str(text) {
            Ok(config) => config,
            Err(error) => {
                eprintln!("warning: {} is not valid TOML: {error}", path.display());
                Self::default()
            }
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path();
        quarantine_if_corrupt::<Self>(&path)?;
        write_text_atomic(&path, &toml::to_string_pretty(self)?)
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
    /// Page-image DPI for the UI and `get_page`.
    #[serde(default = "default_dpi")]
    pub dpi: u32,
    /// OCR runs separately at 300 dpi; Tesseract degrades quickly below it.
    #[serde(default = "default_ocr_dpi")]
    pub ocr_dpi: u32,
    #[serde(default = "default_true")]
    pub page_images: bool,
    #[serde(default = "default_true")]
    pub figures: bool,
    #[serde(default = "default_embedding_model")]
    pub embedding_model: String,
    #[serde(default = "default_reranker_model")]
    pub reranker_model: String,
    /// One multimodal model for assistant tasks, summaries, captions and maps.
    #[serde(default = "default_helper_model", alias = "summarizer_model")]
    pub helper_model: String,
    #[serde(default = "default_ocr_model")]
    pub ocr_model: String,
    /// Extraction backend: `auto` uses Docling when it is installed, else
    /// PyMuPDF + Tesseract. Explicit values are `pymupdf` and `docling`.
    #[serde(default = "default_extractor")]
    pub extractor: String,
    /// Docling inference device: `auto`, `cpu` or `cuda`.
    #[serde(default = "default_docling_device")]
    pub docling_device: String,
    /// Docling OCR engine: `auto`, `rapidocr`, `rapidocr-torch` or `tesseract`.
    /// `auto` keeps Docling's own choice. `rapidocr-torch` uses CUDA when the
    /// resolved device is CUDA and PyTorch is available.
    #[serde(default = "default_docling_ocr")]
    pub docling_ocr: String,
    /// OCR language pack preference: `auto` keeps the bilingual `deu+eng`
    /// default regardless of the book's language metadata, while `deu`, `eng`
    /// or `deu+eng` are explicit overrides.
    #[serde(default = "default_ocr_language")]
    pub ocr_language: String,
    /// The assistant proposes edits; it never applies them without approval.
    #[serde(default)]
    pub assistant_enabled: bool,
    /// Expose the read-only MCP stdio server to AI agents via `lore serve`.
    /// Disabled by default on every platform; enabling it in Settings → MCP
    /// opts the vault in. While disabled, `lore serve` refuses connections.
    #[serde(default)]
    pub mcp_enabled: bool,
    /// Optional router memory budget override in MB. `None` = Auto (hardware
    /// adaptive), `Some(0)` = Unlimited, `Some(mb)` = custom budget. The
    /// `LORE_ROUTER_MEMORY_BUDGET_MB` environment variable still wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router_memory_budget_mb: Option<u64>,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            version: 2,
            language: "de".to_string(),
            dpi: 140,
            ocr_dpi: 300,
            page_images: true,
            figures: true,
            embedding_model: default_embedding_model(),
            reranker_model: default_reranker_model(),
            helper_model: default_helper_model(),
            ocr_model: default_ocr_model(),
            extractor: default_extractor(),
            docling_device: default_docling_device(),
            docling_ocr: default_docling_ocr(),
            ocr_language: default_ocr_language(),
            assistant_enabled: false,
            mcp_enabled: false,
            router_memory_budget_mb: None,
        }
    }
}

impl VaultConfig {
    /// Read a vault config without writing anything (safe for MCP/read-only
    /// commands). A corrupt file is reported and replaced by defaults in memory;
    /// `save` quarantines the corrupt file as `.toml.corrupt` first.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let text = strip_bom(&text);
        match toml::from_str(text) {
            Ok(config) => Self::repair_model_ids(config),
            Err(error) => {
                eprintln!("warning: {} is not valid TOML: {error}", path.display());
                Self::default()
            }
        }
    }

    /// Old vaults may name models that are no longer in the catalog. Replace
    /// only unknown ids, so an existing valid selection is never overwritten.
    fn repair_model_ids(mut config: Self) -> Self {
        if crate::models::by_id(&config.embedding_model).is_none() {
            config.embedding_model = default_embedding_model();
        }
        if crate::models::by_id(&config.reranker_model).is_none() {
            config.reranker_model = default_reranker_model();
        }
        if crate::models::by_id(&config.helper_model).is_none() {
            config.helper_model = default_helper_model();
        }
        if crate::models::by_id(&config.ocr_model).is_none() {
            config.ocr_model = default_ocr_model();
        }
        if !is_valid_docling_ocr(&config.docling_ocr) {
            config.docling_ocr = default_docling_ocr();
        }
        if !is_valid_ocr_language(&config.ocr_language) {
            config.ocr_language = default_ocr_language();
        }
        config.version = 2;
        config
    }

    pub fn resolved_ocr_language(&self) -> Option<String> {
        let value = self.ocr_language.trim();
        if value.is_empty() || value.eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(value.to_string())
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        quarantine_if_corrupt::<Self>(path)?;
        write_text_atomic(path, &toml::to_string_pretty(self)?)
    }
}

fn quarantine_if_corrupt<T: serde::de::DeserializeOwned>(path: &Path) -> Result<()> {
    if !path.is_file() {
        return Ok(());
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(());
    };
    if toml::from_str::<T>(strip_bom(&text)).is_err() {
        let backup = path.with_extension("toml.corrupt");
        let _ = std::fs::rename(path, backup);
    }
    Ok(())
}

fn default_dpi() -> u32 {
    140
}

fn default_ocr_dpi() -> u32 {
    300
}

fn default_embedding_model() -> String {
    "qwen3-embedding-4b-q4".to_string()
}

fn default_reranker_model() -> String {
    "qwen3-reranker-0.6b-q8".to_string()
}

fn default_helper_model() -> String {
    "qwen3vl-8b-instruct-q4".to_string()
}

fn default_ocr_model() -> String {
    "paddleocr-vl-1.8-bf16".to_string()
}

fn default_extractor() -> String {
    "auto".to_string()
}

fn default_docling_device() -> String {
    "auto".to_string()
}

fn default_docling_ocr() -> String {
    "auto".to_string()
}

/// OCR engines accepted by the Docling worker. Keep this list aligned with
/// `sidecar/lore_extract/docling_worker.py` and the CLI/GUI choices.
pub const DOCLING_OCR_ENGINES: [&str; 4] = ["auto", "rapidocr", "rapidocr-torch", "tesseract"];

pub fn is_valid_docling_ocr(value: &str) -> bool {
    DOCLING_OCR_ENGINES.contains(&value)
}

pub const OCR_LANGUAGES: [&str; 4] = ["auto", "deu+eng", "deu", "eng"];

fn default_ocr_language() -> String {
    "auto".to_string()
}

pub fn is_valid_ocr_language(value: &str) -> bool {
    OCR_LANGUAGES.contains(&value)
}

/// Some Windows editors write a UTF-8 BOM; TOML does not accept it.
fn strip_bom(text: &str) -> &str {
    crate::fsutil::strip_bom(text)
}

fn default_true() -> bool {
    true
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_summarizer_key_maps_to_the_helper_model() {
        let text = r#"
version = 1
language = "de"
summarizer_model = "qwen3.5-9b-q4"
"#;
        let config: VaultConfig = toml::from_str(text).unwrap();
        assert_eq!(config.helper_model, "qwen3.5-9b-q4");
        assert_eq!(config.ocr_dpi, 300);
        assert_eq!(config.docling_ocr, "auto");
    }

    #[test]
    fn docling_ocr_choice_roundtrips_and_unknown_values_fall_back_to_auto() {
        let config = VaultConfig {
            docling_ocr: "rapidocr-torch".into(),
            ..Default::default()
        };
        assert_eq!(config.docling_ocr, "rapidocr-torch");
        let text = toml::to_string(&config).unwrap();
        let parsed: VaultConfig = toml::from_str(&text).unwrap();
        assert_eq!(parsed.docling_ocr, "rapidocr-torch");

        let invalid =
            "version = 2\nocr_model = \"paddleocr-vl-1.6-q8\"\ndocling_ocr = \"not-an-engine\"\n";
        let invalid: VaultConfig = toml::from_str(invalid).unwrap();
        let repaired = VaultConfig::repair_model_ids(invalid);
        assert_eq!(repaired.docling_ocr, "auto");
        assert!(is_valid_docling_ocr("rapidocr"));
        assert!(is_valid_docling_ocr("tesseract"));
        assert!(!is_valid_docling_ocr("onnxruntime"));
    }

    #[test]
    fn ocr_language_choice_roundtrips_and_resolves_bilingual() {
        let default = VaultConfig::default();
        assert_eq!(default.ocr_language, "auto");
        assert_eq!(default.resolved_ocr_language(), None);

        let bilingual = VaultConfig {
            ocr_language: "deu+eng".into(),
            ..Default::default()
        };
        assert_eq!(
            bilingual.resolved_ocr_language().as_deref(),
            Some("deu+eng")
        );
        let parsed: VaultConfig = toml::from_str(&toml::to_string(&bilingual).unwrap()).unwrap();
        assert_eq!(parsed.ocr_language, "deu+eng");

        let invalid: VaultConfig =
            toml::from_str("version = 2\nocr_language = \"invalid\"\n").unwrap();
        let repaired = VaultConfig::repair_model_ids(invalid);
        assert_eq!(repaired.ocr_language, "auto");
        assert!(is_valid_ocr_language("deu+eng"));
        assert!(!is_valid_ocr_language("klingon"));
    }

    #[test]
    fn mcp_access_defaults_to_disabled_and_can_be_enabled() {
        let default = VaultConfig::default();
        assert!(!default.mcp_enabled);

        // Configs without the key default to disabled on every platform.
        let legacy: VaultConfig = toml::from_str("version = 2\nlanguage = \"de\"\n").unwrap();
        assert!(!legacy.mcp_enabled);

        let enabled: VaultConfig = toml::from_str("version = 2\nmcp_enabled = true\n").unwrap();
        assert!(enabled.mcp_enabled);
        assert!(
            toml::from_str::<VaultConfig>(&toml::to_string(&enabled).unwrap())
                .unwrap()
                .mcp_enabled
        );
    }

    #[test]
    fn router_memory_budget_defaults_to_auto_and_roundtrips_overrides() {
        let default = VaultConfig::default();
        assert_eq!(default.router_memory_budget_mb, None);
        // Older config files without the field stay in Auto mode.
        let legacy: VaultConfig = toml::from_str("version = 2\nlanguage = \"de\"\n").unwrap();
        assert_eq!(legacy.router_memory_budget_mb, None);
        // Auto is omitted from saved TOML rather than writing null.
        assert!(
            !toml::to_string(&default)
                .unwrap()
                .contains("router_memory_budget_mb")
        );
        for override_mb in [Some(0), Some(8500), Some(16_000)] {
            let config = VaultConfig {
                router_memory_budget_mb: override_mb,
                ..Default::default()
            };
            let text = toml::to_string(&config).unwrap();
            assert!(text.contains("router_memory_budget_mb"));
            let parsed: VaultConfig = toml::from_str(&text).unwrap();
            assert_eq!(parsed.router_memory_budget_mb, override_mb);
        }
        // Preserve overrides when legacy model ids are repaired on load.
        let manual: VaultConfig =
            toml::from_str("version = 2\nrouter_memory_budget_mb = 0\n").unwrap();
        let repaired = VaultConfig::repair_model_ids(manual);
        assert_eq!(repaired.router_memory_budget_mb, Some(0));
    }

    #[test]
    fn default_model_ids_match_the_recommended_catalog_set() {
        let config = VaultConfig::default();
        let recommended = crate::models::recommended_set(21_000);
        assert_eq!(config.embedding_model, recommended[0].id);
        assert_eq!(config.reranker_model, recommended[1].id);
        assert_eq!(config.helper_model, recommended[2].id);
        assert_eq!(config.ocr_model, "paddleocr-vl-1.8-bf16");
        assert_eq!(
            config.ocr_model,
            crate::models::recommended(crate::models::ModelRole::Ocr, 21_000).id
        );
    }

    #[test]
    fn legacy_paddleocr_vl_16_config_loads_and_remains_selectable() {
        let legacy: VaultConfig =
            toml::from_str("version = 2\nocr_model = \"paddleocr-vl-1.6-q8\"\n").unwrap();
        let repaired = VaultConfig::repair_model_ids(legacy);
        assert_eq!(repaired.ocr_model, "paddleocr-vl-1.6-q8");
        let spec = crate::models::by_id(&repaired.ocr_model)
            .expect("legacy PaddleOCR-VL 1.6 stays in the catalog");
        assert_eq!(spec.status, "supported");

        let unknown: VaultConfig =
            toml::from_str("version = 2\nocr_model = \"missing-ocr-model\"\n").unwrap();
        assert_eq!(
            VaultConfig::repair_model_ids(unknown).ocr_model,
            "paddleocr-vl-1.8-bf16"
        );
    }
}
