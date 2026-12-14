//! The fixed machine profile.
//!
//! Lore is a personal tool for one computer, so it does not probe the hardware.
//! One small `machine.toml` records the facts the model catalog and `lore
//! doctor` need. Changing the machine means editing that file, not adding
//! detection code and a tier ladder.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MachineProfile {
    pub os: String,
    pub gpu: String,
    pub gpu_vram_mb: u64,
    /// Memory kept free for the Windows desktop and other programs.
    pub vram_budget_mb: u64,
    pub ram_mb: u64,
    pub cpu_threads: u16,
    /// `CUDA 12` or `CUDA 13`; selects the llama.cpp Windows asset.
    pub llama_cpp_build: String,
}

impl Default for MachineProfile {
    fn default() -> Self {
        Self {
            os: "windows".to_string(),
            gpu: "NVIDIA GeForce RTX 4090".to_string(),
            gpu_vram_mb: 24_564,
            vram_budget_mb: 21_000,
            ram_mb: 32_768,
            cpu_threads: 16,
            llama_cpp_build: "CUDA 12".to_string(),
        }
    }
}

impl MachineProfile {
    /// Load `machine.toml`, writing the default profile on first use.
    pub fn load_or_create(path: &Path) -> Self {
        if path.is_file() {
            match std::fs::read_to_string(path) {
                Ok(text) => match toml::from_str(&text) {
                    Ok(profile) => return profile,
                    Err(error) => {
                        eprintln!(
                            "warning: {} is not valid TOML ({error}); using the built-in profile",
                            path.display()
                        );
                    }
                },
                Err(error) => {
                    eprintln!(
                        "warning: cannot read {} ({error}); using the built-in profile",
                        path.display()
                    );
                }
            }
        }

        let profile = Self::default();
        // A corrupt or unreadable existing profile must be left on disk for the
        // user to inspect instead of being replaced with defaults.
        if !path.exists() {
            let _ = profile.save(path);
        }
        profile
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::fsutil::write_text_atomic(path, &toml::to_string_pretty(self)?)
    }

    pub fn memory_mb(&self) -> u64 {
        self.vram_budget_mb
    }

    pub fn is_cuda13(&self) -> bool {
        self.llama_cpp_build.to_ascii_lowercase().contains("13")
    }

    /// The llama.cpp Windows asset for this profile, without the release tag.
    pub fn llama_asset(&self) -> &'static str {
        if self.is_cuda13() {
            "llama-{tag}-bin-win-cuda-13.5-x64.zip"
        } else {
            "llama-{tag}-bin-win-cuda-12.4-x64.zip"
        }
    }

    pub fn llama_cudart_asset(&self) -> &'static str {
        if self.is_cuda13() {
            "cudart-llama-bin-win-cuda-13.5-x64.zip"
        } else {
            "cudart-llama-bin-win-cuda-12.4-x64.zip"
        }
    }
}

/// `machine.toml` lives next to the vault so the whole setup is one folder.
pub fn machine_path(vault_root: &Path) -> PathBuf {
    vault_root.join("machine.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_documented_machine() {
        let profile = MachineProfile::default();
        assert_eq!(profile.gpu_vram_mb, 24_564);
        assert_eq!(profile.memory_mb(), 21_000);
        assert_eq!(profile.cpu_threads, 16);
    }

    #[test]
    fn profile_roundtrips() {
        let dir = std::env::temp_dir().join(format!("lore-machine-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("machine.toml");

        let profile = MachineProfile {
            vram_budget_mb: 20_000,
            llama_cpp_build: "CUDA 13".to_string(),
            ..MachineProfile::default()
        };
        profile.save(&path).unwrap();

        let back = MachineProfile::load_or_create(&path);
        assert_eq!(back.memory_mb(), 20_000);
        assert!(back.is_cuda13());
        assert!(back.llama_asset().contains("cuda-13.5"));

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn corrupt_profile_is_not_overwritten_with_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.toml");
        let corrupt = "this is not valid toml = [";
        std::fs::write(&path, corrupt).unwrap();

        let profile = MachineProfile::load_or_create(&path);

        assert_eq!(profile.memory_mb(), 21_000);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), corrupt);
    }

    #[test]
    fn missing_profile_is_written_on_first_use() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.toml");
        assert!(!path.exists());

        let profile = MachineProfile::load_or_create(&path);

        assert!(path.is_file());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("vram_budget_mb"));
        let loaded = MachineProfile::load_or_create(&path);
        assert_eq!(loaded.gpu, profile.gpu);
    }
}
