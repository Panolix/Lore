use std::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gpu {
    Nvidia { name: String, vram_mb: u64 },
    AppleSilicon { unified_mb: u64 },
    None,
}

#[derive(Debug, Clone)]
pub struct Hardware {
    pub gpu: Gpu,
    pub cpu_cores: usize,
}

impl Hardware {
    pub fn detect() -> Self {
        Self {
            gpu: detect_gpu(),
            cpu_cores: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(0),
        }
    }

    /// The inference backend this machine will use.
    pub fn backend(&self) -> &'static str {
        match self.gpu {
            Gpu::Nvidia { .. } => "CUDA",
            Gpu::AppleSilicon { .. } => "Metal",
            Gpu::None => "CPU",
        }
    }

    pub fn device_name(&self) -> String {
        match &self.gpu {
            Gpu::Nvidia { name, vram_mb } => {
                format!("{name} · {:.0} GB", *vram_mb as f64 / 1024.0)
            }
            Gpu::AppleSilicon { unified_mb } => {
                format!(
                    "Apple Silicon · {:.0} GB unified",
                    *unified_mb as f64 / 1024.0
                )
            }
            Gpu::None => "No GPU detected".to_string(),
        }
    }

    /// Accelerator memory in MiB. Zero means CPU-only.
    pub fn memory_mb(&self) -> u64 {
        match &self.gpu {
            Gpu::Nvidia { vram_mb, .. } => *vram_mb,
            Gpu::AppleSilicon { unified_mb } => *unified_mb,
            Gpu::None => 0,
        }
    }

    pub fn os_label(&self) -> &'static str {
        if cfg!(target_os = "windows") {
            "Windows"
        } else if cfg!(target_os = "macos") {
            "macOS"
        } else {
            "Linux"
        }
    }

    /// Starting suggestion for the figure-captioning model, to be confirmed by a bake-off.
    pub fn suggest_caption_model(&self) -> &'static str {
        match &self.gpu {
            Gpu::Nvidia { vram_mb, .. } if *vram_mb >= 20_000 => "27B · Q4_K_M",
            Gpu::Nvidia { vram_mb, .. } if *vram_mb >= 11_000 => "14B · Q4_K_M",
            Gpu::Nvidia { .. } => "7B · Q4_K_M",
            Gpu::AppleSilicon { unified_mb } if *unified_mb >= 48_000 => "27B · Q4_K_M",
            Gpu::AppleSilicon { unified_mb } if *unified_mb >= 22_000 => "14B · Q4_K_M",
            Gpu::AppleSilicon { .. } => "7B · Q4_K_M",
            Gpu::None => "7B · Q4_K_M (slow)",
        }
    }

    /// The model id written into vault settings by "use detected suggestion".
    pub fn suggested_caption_model_id(&self) -> &'static str {
        match &self.gpu {
            Gpu::Nvidia { vram_mb, .. } if *vram_mb >= 20_000 => "qwen3-vl-27b-q4",
            Gpu::Nvidia { vram_mb, .. } if *vram_mb >= 11_000 => "qwen3-vl-14b-q4",
            Gpu::Nvidia { .. } => "qwen3-vl-7b-q4",
            Gpu::AppleSilicon { unified_mb } if *unified_mb >= 48_000 => "qwen3-vl-27b-q4",
            Gpu::AppleSilicon { unified_mb } if *unified_mb >= 22_000 => "qwen3-vl-14b-q4",
            Gpu::AppleSilicon { .. } => "qwen3-vl-7b-q4",
            Gpu::None => "qwen3-vl-7b-q4",
        }
    }
}

fn command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(target_os = "macos")]
fn detect_gpu() -> Gpu {
    let unified_mb = command("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()
        .and_then(|out| {
            String::from_utf8_lossy(&out.stdout)
                .trim()
                .parse::<u64>()
                .ok()
        })
        .map(|bytes| bytes / (1024 * 1024))
        .unwrap_or(0);
    Gpu::AppleSilicon { unified_mb }
}

#[cfg(not(target_os = "macos"))]
fn detect_gpu() -> Gpu {
    if let Some(gpu) = nvidia_smi() {
        return gpu;
    }
    Gpu::None
}

fn nvidia_smi() -> Option<Gpu> {
    let output = command("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().next()?;
    let mut parts = line.split(',').map(str::trim);
    let name = parts.next()?.to_string();
    let vram_mb = parts.next()?.parse().ok()?;

    Some(Gpu::Nvidia { name, vram_mb })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_something_on_this_machine() {
        let hw = Hardware::detect();
        assert!(hw.cpu_cores > 0);
        // Prints in `cargo test -- --nocapture`
        println!("{} · {} cores", hw.device_name(), hw.cpu_cores);
    }
}
