//! Local GGUF model catalog, hardware-aware recommendations, and downloads.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::config::VaultConfig;
use crate::error::{CoreError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRole {
    Embedding,
    Caption,
    Summarizer,
    Reranker,
}

impl ModelRole {
    pub const ALL: [ModelRole; 4] = [
        ModelRole::Embedding,
        ModelRole::Caption,
        ModelRole::Summarizer,
        ModelRole::Reranker,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            ModelRole::Embedding => "Embedding",
            ModelRole::Caption => "Captioning",
            ModelRole::Summarizer => "Summaries",
            ModelRole::Reranker => "Reranking",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            ModelRole::Embedding => "Turns chunks and queries into vectors for semantic search.",
            ModelRole::Caption => "Describes figures, maps and diagrams from their crops.",
            ModelRole::Summarizer => "Writes chapter and section summaries from source text.",
            ModelRole::Reranker => {
                "Reorders the top search candidates before they reach the agent."
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MmprojSpec {
    pub file: &'static str,
    pub url: &'static str,
    pub size_mb: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct ModelSpec {
    pub id: &'static str,
    pub role: ModelRole,
    pub label: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub size_mb: u64,
    /// Minimum accelerator memory in MiB. 0 means it also runs on CPU.
    pub min_memory_mb: u64,
    /// 1 = smallest, higher numbers are better quality that still fits.
    pub tier: u8,
    pub dim: Option<u32>,
    pub mmproj: Option<MmprojSpec>,
    pub notes: &'static str,
    pub license: &'static str,
}

impl ModelSpec {
    pub fn path(&self, models_dir: &Path) -> PathBuf {
        models_dir.join(self.file)
    }

    pub fn mmproj_path(&self, models_dir: &Path) -> Option<PathBuf> {
        self.mmproj.map(|spec| models_dir.join(spec.file))
    }

    pub fn installed(&self, models_dir: &Path) -> bool {
        if !self.path(models_dir).is_file() {
            return false;
        }
        self.mmproj_path(models_dir)
            .map(|path| path.is_file())
            .unwrap_or(true)
    }

    pub fn total_size_mb(&self) -> u64 {
        self.size_mb + self.mmproj.map(|spec| spec.size_mb).unwrap_or(0)
    }

    /// Bytes actually on disk for this model's files, including a partial
    /// download.
    pub fn disk_bytes(&self, models_dir: &Path) -> u64 {
        let mut total = 0;
        for path in std::iter::once(self.path(models_dir)).chain(self.mmproj_path(models_dir)) {
            if let Ok(meta) = std::fs::metadata(&path) {
                total += meta.len();
            }
            if let Ok(meta) = std::fs::metadata(partial_path(&path)) {
                total += meta.len();
            }
        }
        total
    }

    /// Bytes already written to `.part` files for this model.
    pub fn partial_bytes(&self, models_dir: &Path) -> u64 {
        let mut total = 0;
        for path in std::iter::once(self.path(models_dir)).chain(self.mmproj_path(models_dir)) {
            if let Ok(meta) = std::fs::metadata(partial_path(&path)) {
                total += meta.len();
            }
        }
        total
    }

    /// Delete this model's files, including a partial download. A file that is
    /// already gone is not an error.
    pub fn remove(&self, models_dir: &Path) -> std::io::Result<()> {
        for path in std::iter::once(self.path(models_dir)).chain(self.mmproj_path(models_dir)) {
            for path in [path.clone(), partial_path(&path)] {
                match std::fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }

    pub fn download_url(&self) -> &'static str {
        self.url
    }
}

pub static CATALOG: &[ModelSpec] = &[
    ModelSpec {
        id: "embeddinggemma-2-q8",
        role: ModelRole::Embedding,
        label: "EmbeddingGemma 2",
        file: "embeddinggemma-2-Q8_0.gguf",
        url: "https://huggingface.co/ggml-org/embeddinggemma-2-GGUF/resolve/main/embeddinggemma-2-Q8_0.gguf",
        size_mb: 310,
        min_memory_mb: 0,
        tier: 1,
        dim: Some(768),
        mmproj: None,
        notes: "Newest on-device embedding: 768-dim, multilingual, very fast. Best pick for CPU and small machines.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen3-embedding-0.6b-q8",
        role: ModelRole::Embedding,
        label: "Qwen3-Embedding 0.6B",
        file: "Qwen3-Embedding-0.6B-Q8_0.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-Embedding-0.6B-GGUF/resolve/main/Qwen3-Embedding-0.6B-Q8_0.gguf",
        size_mb: 609,
        min_memory_mb: 0,
        tier: 2,
        dim: Some(1024),
        mmproj: None,
        notes: "Fast and multilingual. The safe choice for CPU or small GPUs.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "bge-m3-q8",
        role: ModelRole::Embedding,
        label: "BGE-M3 (legacy)",
        file: "bge-m3-Q8_0.gguf",
        url: "https://huggingface.co/gpustack/bge-m3-GGUF/resolve/main/bge-m3-Q8_0.gguf",
        size_mb: 605,
        min_memory_mb: 0,
        tier: 0,
        dim: Some(1024),
        mmproj: None,
        notes: "Kept for existing vaults; superseded by Qwen3-Embedding and EmbeddingGemma 2.",
        license: "MIT",
    },
    ModelSpec {
        id: "qwen3-embedding-4b-q4",
        role: ModelRole::Embedding,
        label: "Qwen3-Embedding 4B",
        file: "Qwen3-Embedding-4B-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-Embedding-4B-GGUF/resolve/main/Qwen3-Embedding-4B-Q4_K_M.gguf",
        size_mb: 2381,
        min_memory_mb: 6000,
        tier: 3,
        dim: Some(2560),
        mmproj: None,
        notes: "Best retrieval quality that comfortably fits a 24 GB card.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen3-embedding-8b-q4",
        role: ModelRole::Embedding,
        label: "Qwen3-Embedding 8B",
        file: "Qwen3-Embedding-8B-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-Embedding-8B-GGUF/resolve/main/Qwen3-Embedding-8B-Q4_K_M.gguf",
        size_mb: 4680,
        min_memory_mb: 26000,
        tier: 4,
        dim: Some(4096),
        mmproj: None,
        notes: "Maximum embedding quality on 32 GB+ cards; 4096-dim doubles index size.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen3-vl-2b-q4",
        role: ModelRole::Caption,
        label: "Qwen3-VL 2B",
        file: "Qwen3VL-2B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-VL-2B-Instruct-GGUF/resolve/main/Qwen3VL-2B-Instruct-Q4_K_M.gguf",
        size_mb: 1110,
        min_memory_mb: 0,
        tier: 1,
        dim: None,
        mmproj: Some(MmprojSpec {
            file: "mmproj-Qwen3VL-2B-Instruct-F16.gguf",
            url: "https://huggingface.co/Qwen/Qwen3-VL-2B-Instruct-GGUF/resolve/main/mmproj-Qwen3VL-2B-Instruct-F16.gguf",
            size_mb: 820,
        }),
        notes: "Newest generation. Runs on CPU; good for simple diagrams, weaker on dense maps.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen3-vl-4b-q4",
        role: ModelRole::Caption,
        label: "Qwen3-VL 4B",
        file: "Qwen3VL-4B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/resolve/main/Qwen3VL-4B-Instruct-Q4_K_M.gguf",
        size_mb: 2500,
        min_memory_mb: 6000,
        tier: 2,
        dim: None,
        mmproj: Some(MmprojSpec {
            file: "mmproj-Qwen3VL-4B-Instruct-F16.gguf",
            url: "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/resolve/main/mmproj-Qwen3VL-4B-Instruct-F16.gguf",
            size_mb: 840,
        }),
        notes: "Strong small VLM for diagrams, charts and labels. The safe GPU choice.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "gemma-4-12b-q4",
        role: ModelRole::Caption,
        label: "Gemma 4 12B (QAT)",
        file: "gemma-4-12b-it-qat-q4_0.gguf",
        url: "https://huggingface.co/google/gemma-4-12B-it-qat-q4_0-gguf/resolve/main/gemma-4-12b-it-qat-q4_0.gguf",
        size_mb: 6980,
        min_memory_mb: 10_000,
        tier: 3,
        dim: None,
        mmproj: Some(MmprojSpec {
            file: "mmproj-gemma-4-12b-it-qat-q4_0.gguf",
            url: "https://huggingface.co/google/gemma-4-12B-it-qat-q4_0-gguf/resolve/main/mmproj-gemma-4-12b-it-qat-q4_0.gguf",
            size_mb: 180,
        }),
        notes: "Quantisation-aware official build. Excellent German prose; pick this over Qwen3-VL when captions read like sentences matter more than diagram text.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen3-vl-8b-q4",
        role: ModelRole::Caption,
        label: "Qwen3-VL 8B",
        file: "Qwen3VL-8B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-VL-8B-Instruct-GGUF/resolve/main/Qwen3VL-8B-Instruct-Q4_K_M.gguf",
        size_mb: 5030,
        min_memory_mb: 14_000,
        tier: 4,
        dim: None,
        mmproj: Some(MmprojSpec {
            file: "mmproj-Qwen3VL-8B-Instruct-F16.gguf",
            url: "https://huggingface.co/Qwen/Qwen3-VL-8B-Instruct-GGUF/resolve/main/mmproj-Qwen3VL-8B-Instruct-F16.gguf",
            size_mb: 1160,
        }),
        notes: "Best balance on a 24 GB card: strong OCR and chart reading, 256K context.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen3-vl-30b-a3b-q4",
        role: ModelRole::Caption,
        label: "Qwen3-VL 30B-A3B",
        file: "Qwen3VL-30B-A3B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-VL-30B-A3B-Instruct-GGUF/resolve/main/Qwen3VL-30B-A3B-Instruct-Q4_K_M.gguf",
        size_mb: 18560,
        min_memory_mb: 26_000,
        tier: 5,
        dim: None,
        mmproj: Some(MmprojSpec {
            file: "mmproj-Qwen3VL-30B-A3B-Instruct-F16.gguf",
            url: "https://huggingface.co/Qwen/Qwen3-VL-30B-A3B-Instruct-GGUF/resolve/main/mmproj-Qwen3VL-30B-A3B-Instruct-F16.gguf",
            size_mb: 1080,
        }),
        notes: "Mixture of experts with 3B active: near-32B quality at 8B speed, 20 GB download.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "gemma-3-4b-q4",
        role: ModelRole::Caption,
        label: "Gemma 3 4B (legacy)",
        file: "gemma-3-4b-it-Q4_K_M.gguf",
        url: "https://huggingface.co/ggml-org/gemma-3-4b-it-GGUF/resolve/main/gemma-3-4b-it-Q4_K_M.gguf",
        size_mb: 2374,
        min_memory_mb: 0,
        tier: 0,
        dim: None,
        mmproj: Some(MmprojSpec {
            file: "mmproj-model-f16.gguf",
            url: "https://huggingface.co/ggml-org/gemma-3-4b-it-GGUF/resolve/main/mmproj-model-f16.gguf",
            size_mb: 811,
        }),
        notes: "Kept for existing vaults; prefer the Qwen3-VL or Gemma 4 entries.",
        license: "Gemma Terms of Use",
    },
    ModelSpec {
        id: "qwen2.5-vl-3b-q4",
        role: ModelRole::Caption,
        label: "Qwen2.5-VL 3B (legacy)",
        file: "Qwen2.5-VL-3B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/ggml-org/Qwen2.5-VL-3B-Instruct-GGUF/resolve/main/Qwen2.5-VL-3B-Instruct-Q4_K_M.gguf",
        size_mb: 1841,
        min_memory_mb: 6000,
        tier: 0,
        dim: None,
        mmproj: Some(MmprojSpec {
            file: "mmproj-Qwen2.5-VL-3B-Instruct-f16.gguf",
            url: "https://huggingface.co/ggml-org/Qwen2.5-VL-3B-Instruct-GGUF/resolve/main/mmproj-Qwen2.5-VL-3B-Instruct-f16.gguf",
            size_mb: 1276,
        }),
        notes: "Kept for existing vaults; superseded by Qwen3-VL.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen2.5-7b-q4",
        role: ModelRole::Summarizer,
        label: "Qwen2.5 7B Instruct (legacy)",
        file: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/bartowski/Qwen2.5-7B-Instruct-GGUF/resolve/main/Qwen2.5-7B-Instruct-Q4_K_M.gguf",
        size_mb: 4466,
        min_memory_mb: 0,
        tier: 0,
        dim: None,
        mmproj: None,
        notes: "Kept for existing vaults; superseded by Qwen3.5.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen2.5-14b-q4",
        role: ModelRole::Summarizer,
        label: "Qwen2.5 14B Instruct (legacy)",
        file: "Qwen2.5-14B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/bartowski/Qwen2.5-14B-Instruct-GGUF/resolve/main/Qwen2.5-14B-Instruct-Q4_K_M.gguf",
        size_mb: 8571,
        min_memory_mb: 14000,
        tier: 0,
        dim: None,
        mmproj: None,
        notes: "Kept for existing vaults; superseded by Qwen3.5.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen3.5-4b-q4",
        role: ModelRole::Summarizer,
        label: "Qwen3.5 4B",
        file: "Qwen3.5-4B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf",
        size_mb: 2740,
        min_memory_mb: 0,
        tier: 2,
        dim: None,
        mmproj: None,
        notes: "Current 4B; runs on CPU and small GPUs. Disable thinking for summaries.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen3.5-9b-q4",
        role: ModelRole::Summarizer,
        label: "Qwen3.5 9B",
        file: "Qwen3.5-9B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/main/Qwen3.5-9B-Q4_K_M.gguf",
        size_mb: 5680,
        min_memory_mb: 10000,
        tier: 4,
        dim: None,
        mmproj: None,
        notes: "Best summary quality per second on a 24 GB card. Disable thinking for summaries.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen3.5-27b-q4",
        role: ModelRole::Summarizer,
        label: "Qwen3.5 27B",
        file: "Qwen3.5-27B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-27B-GGUF/resolve/main/Qwen3.5-27B-Q4_K_M.gguf",
        size_mb: 16740,
        min_memory_mb: 26000,
        tier: 5,
        dim: None,
        mmproj: None,
        notes: "Maximum summary quality on 32 GB+ cards; slow and a 17 GB download.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "bge-reranker-v2-m3-q8",
        role: ModelRole::Reranker,
        label: "BGE Reranker v2 m3 (legacy)",
        file: "bge-reranker-v2-m3-Q8_0.gguf",
        url: "https://huggingface.co/gpustack/bge-reranker-v2-m3-GGUF/resolve/main/bge-reranker-v2-m3-Q8_0.gguf",
        size_mb: 606,
        min_memory_mb: 0,
        tier: 1,
        dim: None,
        mmproj: None,
        notes: "Kept for existing vaults; superseded by Qwen3-Reranker.",
        license: "Apache-2.0",
    },
    ModelSpec {
        id: "qwen3-reranker-0.6b-q8",
        role: ModelRole::Reranker,
        label: "Qwen3-Reranker 0.6B",
        file: "qwen3-reranker-0.6b-q8_0.gguf",
        url: "https://huggingface.co/ggml-org/Qwen3-Reranker-0.6B-Q8_0-GGUF/resolve/main/qwen3-reranker-0.6b-q8_0.gguf",
        size_mb: 640,
        min_memory_mb: 0,
        tier: 4,
        dim: None,
        mmproj: None,
        notes: "Current multilingual reranker. Returns calibrated 0-1 scores; sharper than the legacy BGE model.",
        license: "Apache-2.0",
    },
];

pub fn catalog() -> &'static [ModelSpec] {
    CATALOG
}

/// Compact human-readable size, e.g. `2.3 GB` or `610 MB`.
pub fn human_bytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{:.0} MB", bytes as f64 / 1e6)
    } else {
        format!("{:.0} KB", bytes as f64 / 1e3)
    }
}

pub fn by_id(id: &str) -> Option<&'static ModelSpec> {
    CATALOG.iter().find(|spec| spec.id == id)
}

/// The best model for this role that fits the available accelerator memory.
/// Falls back to the smallest model for CPU-only machines.
pub fn recommended(role: ModelRole, memory_mb: u64) -> &'static ModelSpec {
    CATALOG
        .iter()
        .filter(|spec| spec.role == role && spec.min_memory_mb <= memory_mb)
        .max_by_key(|spec| spec.tier)
        .or_else(|| {
            CATALOG
                .iter()
                .filter(|spec| spec.role == role)
                .min_by_key(|spec| spec.tier)
        })
        .expect("every role has at least one model")
}

pub fn recommended_set(memory_mb: u64) -> Vec<&'static ModelSpec> {
    ModelRole::ALL
        .iter()
        .map(|role| recommended(*role, memory_mb))
        .collect()
}

/// Select the recommended model for every role and return what was chosen.
pub fn apply_recommendations(config: &mut VaultConfig, memory_mb: u64) -> Vec<&'static ModelSpec> {
    ModelRole::ALL
        .iter()
        .map(|role| {
            let spec = recommended(*role, memory_mb);
            select(config, *role, spec.id);
            spec
        })
        .collect()
}

/// The best model for `role` that is actually on disk.
///
/// Prefers the hardware recommendation, then the highest tier that fits, then
/// any installed model. Falls back to the recommendation when nothing for the
/// role is installed, so callers can still show what to download.
pub fn best_installed(role: ModelRole, memory_mb: u64, models_dir: &Path) -> &'static ModelSpec {
    let recommendation = recommended(role, memory_mb);
    if recommendation.installed(models_dir) {
        return recommendation;
    }

    CATALOG
        .iter()
        .filter(|spec| {
            spec.role == role && spec.installed(models_dir) && spec.min_memory_mb <= memory_mb
        })
        .max_by_key(|spec| spec.tier)
        .or_else(|| {
            CATALOG
                .iter()
                .filter(|spec| spec.role == role && spec.installed(models_dir))
                .max_by_key(|spec| spec.tier)
        })
        .unwrap_or(recommendation)
}

pub fn selected(config: &VaultConfig, role: ModelRole) -> &str {
    match role {
        ModelRole::Embedding => &config.embedding_model,
        ModelRole::Caption => &config.caption_model,
        ModelRole::Summarizer => &config.summarizer_model,
        ModelRole::Reranker => &config.reranker_model,
    }
}

pub fn select(config: &mut VaultConfig, role: ModelRole, id: &str) {
    match role {
        ModelRole::Embedding => config.embedding_model = id.to_string(),
        ModelRole::Caption => config.caption_model = id.to_string(),
        ModelRole::Summarizer => config.summarizer_model = id.to_string(),
        ModelRole::Reranker => config.reranker_model = id.to_string(),
    }
}

pub fn default_models_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("LORE_MODELS_DIR") {
        return PathBuf::from(explicit);
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("Lore").join("models");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = crate::vault::home_dir() {
            return home
                .join("Library")
                .join("Application Support")
                .join("Lore")
                .join("models");
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(data).join("lore").join("models");
        }
        if let Some(home) = crate::vault::home_dir() {
            return home
                .join(".local")
                .join("share")
                .join("lore")
                .join("models");
        }
    }

    PathBuf::from("models")
}

/// Download a model and its vision projector, if any. Writes to a `.part`
/// file and renames only after the byte count matches.
pub fn download_model(
    spec: &ModelSpec,
    models_dir: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf> {
    download_model_with_cancel(spec, models_dir, progress, &AtomicBool::new(false))
}

/// Same as [`download_model`], but checks `cancel` between 1 MiB reads. A
/// cancelled or interrupted download keeps its `.part` file, so the next
/// attempt resumes from where it stopped.
pub fn download_model_with_cancel(
    spec: &ModelSpec,
    models_dir: &Path,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let path = spec.path(models_dir);
    download_file(spec.url, &path, spec.size_mb, progress, cancel)?;

    if let Some(mmproj) = spec.mmproj {
        download_file(
            mmproj.url,
            &models_dir.join(mmproj.file),
            mmproj.size_mb,
            progress,
            cancel,
        )?;
    }

    Ok(path)
}

/// `foo.gguf` → `foo.gguf.part`.
fn partial_path(path: &Path) -> PathBuf {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("bin");
    path.with_extension(format!("{extension}.part"))
}

fn download_file(
    url: &str,
    destination: &Path,
    expected_mb: u64,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<()> {
    let part = partial_path(destination);
    if destination.is_file() {
        let _ = fs::remove_file(&part);
        return Ok(());
    }

    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut start = fs::metadata(&part).map(|meta| meta.len()).unwrap_or(0);

    let mut request = ureq::get(url).set("User-Agent", "lore/0.1");
    if start > 0 {
        request = request.set("Range", &format!("bytes={start}-"));
    }
    let response = request
        .call()
        .map_err(|error| CoreError::msg(format!("download failed: {error}")))?;

    let (total, append) = if response.status() == 206 {
        let total = response
            .header("Content-Range")
            .and_then(content_range_total)
            .or_else(|| {
                response
                    .header("Content-Length")
                    .and_then(|value| value.parse::<u64>().ok())
                    .map(|length| start + length)
            })
            .unwrap_or(expected_mb.saturating_mul(1024 * 1024));
        (total, true)
    } else {
        // The server ignored the Range header; start over.
        start = 0;
        let total = response
            .header("Content-Length")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(expected_mb.saturating_mul(1024 * 1024));
        (total, false)
    };

    let mut file = if append {
        fs::OpenOptions::new().append(true).open(&part)?
    } else {
        fs::File::create(&part)?
    };
    let mut reader = response.into_reader();
    let mut buffer = vec![0u8; 1 << 20];
    let mut received = start;
    let mut last_report = start;

    loop {
        if cancel.load(Ordering::Relaxed) {
            file.flush()?;
            return Err(CoreError::msg(format!(
                "download cancelled at {:.1} MB; partial file kept",
                received as f64 / 1e6
            )));
        }

        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        received += read as u64;

        if received - last_report >= 8 * 1024 * 1024 {
            progress(received, total);
            last_report = received;
        }
    }

    file.flush()?;
    drop(file);

    if total > 0 && received != total {
        return Err(CoreError::msg(format!(
            "incomplete download: {received} of {total} bytes; partial file kept"
        )));
    }

    let _ = fs::remove_file(destination);
    fs::rename(&part, destination)?;
    progress(received, total);
    Ok(())
}

fn content_range_total(value: &str) -> Option<u64> {
    value.rsplit('/').next()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique() {
        let mut ids: Vec<&str> = CATALOG.iter().map(|spec| spec.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len());
    }

    #[test]
    fn recommendations_scale_with_memory() {
        let big = recommended_set(24_000);
        assert_eq!(big[0].id, "qwen3-embedding-4b-q4");
        assert_eq!(big[1].id, "qwen3-vl-8b-q4");
        assert_eq!(big[2].id, "qwen3.5-9b-q4");
        assert_eq!(big[3].id, "qwen3-reranker-0.6b-q8");

        let small = recommended_set(0);
        assert_eq!(small[0].id, "qwen3-embedding-0.6b-q8");
        assert_eq!(small[1].id, "qwen3-vl-2b-q4");
        assert_eq!(small[2].id, "qwen3.5-4b-q4");
        assert_eq!(small[3].id, "qwen3-reranker-0.6b-q8");
    }

    #[test]
    fn caption_ladder_follows_memory() {
        let cases = [
            (0, "qwen3-vl-2b-q4"),
            (5_999, "qwen3-vl-2b-q4"),
            (6_000, "qwen3-vl-4b-q4"),
            (10_000, "gemma-4-12b-q4"),
            (14_000, "qwen3-vl-8b-q4"),
            (24_563, "qwen3-vl-8b-q4"),
            (26_000, "qwen3-vl-30b-a3b-q4"),
        ];

        for (memory, expected) in cases {
            assert_eq!(
                recommended(ModelRole::Caption, memory).id,
                expected,
                "caption model at {memory} MiB"
            );
        }
    }

    #[test]
    fn apply_recommendations_selects_every_role() {
        let mut config = VaultConfig::default();
        let chosen = apply_recommendations(&mut config, 24_000);

        assert_eq!(chosen.len(), ModelRole::ALL.len());
        for (role, spec) in ModelRole::ALL.iter().zip(chosen) {
            assert_eq!(selected(&config, *role), spec.id);
        }
    }

    #[test]
    fn best_installed_prefers_what_is_on_disk() {
        let dir = std::env::temp_dir().join(format!("lore-models-best-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        // Nothing installed: the hardware recommendation comes back so callers
        // can show what to download.
        assert_eq!(
            best_installed(ModelRole::Embedding, 24_000, &dir).id,
            "qwen3-embedding-4b-q4"
        );

        // Install the two smaller embedding models as stub files; the 4B stays
        // missing.
        for spec in CATALOG
            .iter()
            .filter(|spec| spec.role == ModelRole::Embedding && spec.id != "qwen3-embedding-4b-q4")
        {
            std::fs::write(spec.path(&dir), b"stub").unwrap();
        }

        // The highest installed tier wins when the recommendation is missing.
        assert_eq!(
            best_installed(ModelRole::Embedding, 24_000, &dir).id,
            "qwen3-embedding-0.6b-q8"
        );

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn partial_downloads_are_counted_and_removed() {
        let dir = std::env::temp_dir().join(format!("lore-models-partial-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let spec = by_id("embeddinggemma-2-q8").unwrap();
        let part = partial_path(&spec.path(&dir));

        std::fs::write(&part, b"12345").unwrap();
        assert_eq!(spec.partial_bytes(&dir), 5);
        assert!(!spec.installed(&dir));
        assert_eq!(spec.disk_bytes(&dir), 5);

        spec.remove(&dir).unwrap();
        assert!(!part.exists());

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn installed_checks_projector_too() {
        let dir =
            std::env::temp_dir().join(format!("lore-models-projector-{}", std::process::id()));
        let spec = by_id("qwen2.5-vl-3b-q4").unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(spec.path(&dir), b"x").unwrap();
        assert!(!spec.installed(&dir));
        fs::write(spec.mmproj_path(&dir).unwrap(), b"x").unwrap();
        assert!(spec.installed(&dir));
        let _ = fs::remove_dir_all(dir);
    }
}
