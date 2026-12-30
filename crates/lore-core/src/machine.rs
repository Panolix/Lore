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
        platform_default()
    }
}

#[cfg(target_os = "macos")]
fn platform_default() -> MachineProfile {
    // macOS uses unified memory: the GPU can address most of system RAM. Keep
    // a third free for macOS and the desktop and treat the Metal working set
    // as about three quarters of installed memory.
    let ram_mb = sysctl_number("hw.memsize")
        .map(|bytes| bytes / (1024 * 1024))
        .filter(|mb| *mb >= 1024)
        .unwrap_or(16 * 1024);
    let cpu_threads = sysctl_number("hw.ncpu")
        .and_then(|value| u16::try_from(value).ok())
        .filter(|threads| *threads > 0)
        .unwrap_or(8);
    let brand = sysctl_text("machdep.cpu.brand_string").unwrap_or_default();
    let gpu = if brand.starts_with("Apple") {
        format!("{brand} (Metal)")
    } else {
        "macOS GPU (Metal)".to_string()
    };
    MachineProfile {
        os: "macos".to_string(),
        gpu,
        gpu_vram_mb: ram_mb.saturating_mul(3) / 4,
        vram_budget_mb: ram_mb.saturating_mul(2) / 3,
        ram_mb,
        cpu_threads,
        llama_cpp_build: "Metal".to_string(),
    }
}

#[cfg(target_os = "windows")]
fn platform_default() -> MachineProfile {
    MachineProfile {
        os: "windows".to_string(),
        gpu: "NVIDIA GeForce RTX 4090".to_string(),
        gpu_vram_mb: 24_564,
        vram_budget_mb: 21_000,
        ram_mb: 32_768,
        cpu_threads: 16,
        llama_cpp_build: "CUDA 12".to_string(),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform_default() -> MachineProfile {
    let cpu_threads = std::thread::available_parallelism()
        .ok()
        .map(|value| value.get().min(u16::MAX as usize) as u16)
        .filter(|threads| *threads > 0)
        .unwrap_or(8);
    MachineProfile {
        os: "linux".to_string(),
        gpu: "CPU".to_string(),
        gpu_vram_mb: 0,
        vram_budget_mb: 0,
        ram_mb: 16_384,
        cpu_threads,
        llama_cpp_build: "CPU".to_string(),
    }
}

#[cfg(target_os = "macos")]
fn sysctl(args: &[&str]) -> Option<String> {
    let binary = if Path::new("/usr/sbin/sysctl").is_file() {
        Path::new("/usr/sbin/sysctl")
    } else {
        Path::new("sysctl")
    };
    let output = std::process::Command::new(binary)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[cfg(target_os = "macos")]
fn sysctl_number(name: &str) -> Option<u64> {
    sysctl(&["-n", name])?.parse().ok()
}

#[cfg(target_os = "macos")]
fn sysctl_text(name: &str) -> Option<String> {
    sysctl(&["-n", name])
}

/// Environment variable that overrides the router memory budget (highest
/// precedence; `0` disables the budget).
pub const ROUTER_MEMORY_BUDGET_ENV: &str = "LORE_ROUTER_MEMORY_BUDGET_MB";
/// Safe floor for a small unified-memory host (8 GB Mac).
const MIN_UNIFIED_ROUTER_BUDGET_MB: u64 = 4096;
/// Safe floor for a CPU-only host.
const MIN_CPU_ROUTER_BUDGET_MB: u64 = 3072;
/// Constant OS/app reserve kept free on unified-memory and CPU-only hosts.
const ROUTER_OS_RESERVE_MB: u64 = 7500;
const UNIFIED_ROUTER_BUDGET_PERCENT: u64 = 70;
const CPU_ROUTER_BUDGET_PERCENT: u64 = 65;
const DISCRETE_ROUTER_BUDGET_PERCENT: u64 = 85;

/// Which memory pool the router budget should be derived from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcceleratorKind {
    /// Apple Silicon / integrated GPU shares system RAM with the CPU.
    UnifiedMemory,
    /// CUDA/Vulkan GPU with its own VRAM.
    DiscreteGpu,
    /// No usable accelerator; models run on system RAM.
    CpuOnly,
}

fn nominal_gb(capacity_mb: u64) -> u64 {
    capacity_mb.saturating_add(512) / 1024
}

/// Round down to a tidy budget step: 500 MB below 10 GB and 1 GB at or above
/// 10 GB on unified/CPU hosts so headroom stays clearly below the Metal
/// working-set limit.
fn round_down_router_budget(mb: u64) -> u64 {
    if mb >= 10_000 {
        (mb / 1000) * 1000
    } else {
        (mb / 500) * 500
    }
}

fn round_down_half_gb(mb: u64) -> u64 {
    (mb / 500) * 500
}

fn unified_memory_budget_mb(ram_mb: u64) -> u64 {
    let total_mb = nominal_gb(ram_mb).saturating_mul(1000);
    let reserve_cap = total_mb.saturating_sub(ROUTER_OS_RESERVE_MB);
    let fraction_cap = total_mb.saturating_mul(UNIFIED_ROUTER_BUDGET_PERCENT) / 100;
    round_down_router_budget(reserve_cap.min(fraction_cap)).max(MIN_UNIFIED_ROUTER_BUDGET_MB)
}

fn discrete_gpu_budget_mb(vram_mb: u64) -> u64 {
    let total_mb = nominal_gb(vram_mb).saturating_mul(1000);
    round_down_half_gb(total_mb.saturating_mul(DISCRETE_ROUTER_BUDGET_PERCENT) / 100)
}

fn cpu_only_budget_mb(ram_mb: u64) -> u64 {
    let total_mb = nominal_gb(ram_mb).saturating_mul(1000);
    let reserve_cap = total_mb.saturating_sub(ROUTER_OS_RESERVE_MB);
    let fraction_cap = total_mb.saturating_mul(CPU_ROUTER_BUDGET_PERCENT) / 100;
    round_down_half_gb(reserve_cap.min(fraction_cap)).max(MIN_CPU_ROUTER_BUDGET_MB)
}

/// Parse an override string (`None`/invalid means "no override"; `"0"` means
/// unlimited).
pub fn parse_router_memory_budget_env(value: Option<&str>) -> Option<u64> {
    value?.trim().parse::<u64>().ok()
}

/// Read the process-wide environment override, if set to a valid integer.
pub fn env_router_memory_budget_mb() -> Option<u64> {
    let value = std::env::var(ROUTER_MEMORY_BUDGET_ENV).ok();
    parse_router_memory_budget_env(value.as_deref())
}

/// Resolve the effective router memory budget with strict precedence:
/// environment variable > config/Settings override > hardware auto-detected
/// default. `0` disables the budget (unlimited).
pub fn resolve_router_memory_budget_mb(
    machine: &MachineProfile,
    config_override_mb: Option<u64>,
    env_override_mb: Option<u64>,
) -> u64 {
    env_override_mb
        .or(config_override_mb)
        .unwrap_or_else(|| machine.router_memory_budget_mb())
}

/// Resolve the router budget using the current process environment, the
/// persisted vault config override, and this machine profile.
pub fn active_router_memory_budget_mb(
    machine: &MachineProfile,
    config_override_mb: Option<u64>,
) -> u64 {
    resolve_router_memory_budget_mb(machine, config_override_mb, env_router_memory_budget_mb())
}

impl MachineProfile {
    pub fn accelerator_kind(&self) -> AcceleratorKind {
        let gpu = self.gpu.to_ascii_lowercase();
        if self.os.eq_ignore_ascii_case("macos")
            || gpu.contains("apple")
            || gpu.contains("metal")
            || gpu.contains("unified")
        {
            AcceleratorKind::UnifiedMemory
        } else if self.gpu_vram_mb > 0 && !gpu.trim().is_empty() && gpu.trim() != "cpu" {
            AcceleratorKind::DiscreteGpu
        } else {
            AcceleratorKind::CpuOnly
        }
    }

    /// Hardware-adaptive default RAM budget for the llama-server router.
    ///
    /// Models are estimated at 1.3× their GGUF + mmproj disk size by the router
    /// (runtime/KV overhead). On unified memory keep a constant OS/app reserve
    /// capped safely below the Metal working-set limit; on discrete GPUs use
    /// ~85% of detected VRAM; CPU-only hosts use a conservative RAM reserve.
    /// A result of `0` means unlimited (only via overrides; auto is always > 0).
    pub fn router_memory_budget_mb(&self) -> u64 {
        match self.accelerator_kind() {
            AcceleratorKind::UnifiedMemory => unified_memory_budget_mb(self.ram_mb),
            AcceleratorKind::DiscreteGpu => discrete_gpu_budget_mb(self.gpu_vram_mb),
            AcceleratorKind::CpuOnly => cpu_only_budget_mb(self.ram_mb),
        }
    }

    /// Read `machine.toml` without creating or rewriting anything. Used by
    /// diagnostic/read-only commands such as `lore models list`.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        match toml::from_str(crate::fsutil::strip_bom(&text)) {
            Ok(profile) => {
                #[cfg(target_os = "macos")]
                if is_stale_windows_default(&profile) {
                    return Self::default();
                }
                profile
            }
            Err(error) => {
                eprintln!(
                    "warning: {} is not valid TOML ({error}); using the built-in profile",
                    path.display()
                );
                Self::default()
            }
        }
    }

    /// Load `machine.toml`, writing the default profile on first use.
    pub fn load_or_create(path: &Path) -> Self {
        if path.is_file() {
            match std::fs::read_to_string(path) {
                Ok(text) => match toml::from_str(crate::fsutil::strip_bom(&text)) {
                    Ok(profile) => {
                        // Older macOS builds wrote the Windows RTX/CUDA default
                        // on first use. Replace only that exact untouched
                        // default; custom profiles stay untouched.
                        #[cfg(target_os = "macos")]
                        if is_stale_windows_default(&profile) {
                            let profile = Self::default();
                            let _ = profile.save(path);
                            return profile;
                        }
                        return profile;
                    }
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
        self.llama_cpp_build
            .split(|ch: char| !ch.is_ascii_digit())
            .find(|part| !part.is_empty())
            == Some("13")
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

#[cfg(target_os = "macos")]
fn is_stale_windows_default(profile: &MachineProfile) -> bool {
    profile.os == "windows"
        && profile.gpu == "NVIDIA GeForce RTX 4090"
        && profile.gpu_vram_mb == 24_564
        && profile.vram_budget_mb == 21_000
        && profile.ram_mb == 32_768
        && profile.cpu_threads == 16
        && profile.llama_cpp_build.eq_ignore_ascii_case("CUDA 12")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_documented_machine() {
        let profile = MachineProfile::default();
        #[cfg(target_os = "macos")]
        {
            assert_eq!(profile.os, "macos");
            assert_eq!(profile.llama_cpp_build, "Metal");
            assert!(profile.gpu.contains("Metal"));
            assert!(profile.vram_budget_mb > 0);
            assert!(profile.vram_budget_mb < profile.ram_mb);
            assert!(profile.cpu_threads > 0);
        }
        #[cfg(target_os = "windows")]
        {
            assert_eq!(profile.os, "windows");
            assert_eq!(profile.gpu_vram_mb, 24_564);
            assert_eq!(profile.memory_mb(), 21_000);
            assert_eq!(profile.cpu_threads, 16);
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            assert_eq!(profile.os, "linux");
            assert_eq!(profile.gpu, "CPU");
            assert_eq!(profile.gpu_vram_mb, 0);
            assert!(profile.cpu_threads > 0);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn stale_windows_default_is_migrated_on_macos_only_when_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.toml");
        let windows_default = r#"
os = "windows"
gpu = "NVIDIA GeForce RTX 4090"
gpu_vram_mb = 24564
vram_budget_mb = 21000
ram_mb = 32768
cpu_threads = 16
llama_cpp_build = "CUDA 12"
"#;
        std::fs::write(&path, windows_default).unwrap();
        let migrated = MachineProfile::load_or_create(&path);
        assert_eq!(migrated.os, "macos");
        assert_eq!(migrated.llama_cpp_build, "Metal");
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("os = \"macos\""));
        assert!(saved.contains("Metal"));

        let custom = windows_default.replace("32768", "65536");
        std::fs::write(&path, &custom).unwrap();
        let kept = MachineProfile::load_or_create(&path);
        assert_eq!(kept.ram_mb, 65_536);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), custom);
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

        assert_eq!(profile.memory_mb(), MachineProfile::default().memory_mb());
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

    fn unified(ram_gb: u64) -> MachineProfile {
        MachineProfile {
            os: "macos".into(),
            gpu: "Apple M2 Pro (Metal)".into(),
            gpu_vram_mb: ram_gb * 1024 * 3 / 4,
            vram_budget_mb: ram_gb * 1024 * 2 / 3,
            ram_mb: ram_gb * 1024,
            cpu_threads: 10,
            llama_cpp_build: "Metal".into(),
        }
    }

    fn discrete(vram_gb: u64) -> MachineProfile {
        MachineProfile {
            os: "windows".into(),
            gpu: "NVIDIA RTX".into(),
            gpu_vram_mb: vram_gb * 1024,
            vram_budget_mb: vram_gb * 1024 * 85 / 100,
            ram_mb: 32 * 1024,
            cpu_threads: 16,
            llama_cpp_build: "CUDA 12".into(),
        }
    }

    fn cpu_only(ram_gb: u64) -> MachineProfile {
        MachineProfile {
            os: "linux".into(),
            gpu: "CPU".into(),
            gpu_vram_mb: 0,
            vram_budget_mb: 0,
            ram_mb: ram_gb * 1024,
            cpu_threads: 8,
            llama_cpp_build: "CPU".into(),
        }
    }

    #[test]
    fn router_budget_scales_with_unified_ram_tiers() {
        assert_eq!(
            unified(8).accelerator_kind(),
            AcceleratorKind::UnifiedMemory
        );
        assert_eq!(unified(8).router_memory_budget_mb(), 4096);
        assert_eq!(unified(16).router_memory_budget_mb(), 8500);
        assert_eq!(unified(24).router_memory_budget_mb(), 16000);
        assert_eq!(unified(32).router_memory_budget_mb(), 22000);
        assert_eq!(unified(64).router_memory_budget_mb(), 44000);
    }

    #[test]
    fn router_budget_scales_with_discrete_vram_tiers() {
        assert_eq!(discrete(8).accelerator_kind(), AcceleratorKind::DiscreteGpu);
        assert_eq!(discrete(8).router_memory_budget_mb(), 6500);
        assert_eq!(discrete(12).router_memory_budget_mb(), 10000);
        assert_eq!(discrete(16).router_memory_budget_mb(), 13500);
        assert_eq!(discrete(24).router_memory_budget_mb(), 20000);
    }

    #[test]
    fn router_budget_cpu_only_fallback_is_conservative() {
        assert_eq!(cpu_only(8).accelerator_kind(), AcceleratorKind::CpuOnly);
        assert_eq!(cpu_only(8).router_memory_budget_mb(), 3072);
        assert_eq!(cpu_only(16).router_memory_budget_mb(), 8500);
        assert_eq!(cpu_only(32).router_memory_budget_mb(), 20500);
        assert!(cpu_only(8).router_memory_budget_mb() < unified(8).router_memory_budget_mb());
        assert_eq!(
            cpu_only(16).router_memory_budget_mb(),
            unified(16).router_memory_budget_mb()
        );
        assert!(cpu_only(32).router_memory_budget_mb() < unified(32).router_memory_budget_mb());
    }

    #[test]
    fn router_budget_precedence_is_env_then_config_then_auto() {
        let machine = unified(16);
        assert_eq!(machine.router_memory_budget_mb(), 8500);
        assert_eq!(resolve_router_memory_budget_mb(&machine, None, None), 8500);
        assert_eq!(
            resolve_router_memory_budget_mb(&machine, Some(12_000), None),
            12_000
        );
        assert_eq!(
            resolve_router_memory_budget_mb(&machine, Some(12_000), Some(15_000)),
            15_000
        );
        // 0 means unlimited at either override level and still wins by
        // precedence.
        assert_eq!(resolve_router_memory_budget_mb(&machine, Some(0), None), 0);
        assert_eq!(
            resolve_router_memory_budget_mb(&machine, Some(0), Some(15_000)),
            15_000
        );
        assert_eq!(
            resolve_router_memory_budget_mb(&machine, Some(12_000), Some(0)),
            0
        );
        assert_eq!(
            parse_router_memory_budget_env(Some(" 12000 ")),
            Some(12_000)
        );
        assert_eq!(parse_router_memory_budget_env(Some("0")), Some(0));
        assert_eq!(parse_router_memory_budget_env(Some("not-a-number")), None);
        assert_eq!(parse_router_memory_budget_env(None), None);
    }
}
