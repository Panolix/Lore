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
    ///
    /// Apple Silicon shares memory with the system and macOS reserves part of
    /// it, so only two thirds of the unified total is treated as usable for
    /// model recommendations.
    pub fn memory_mb(&self) -> u64 {
        match &self.gpu {
            Gpu::Nvidia { vram_mb, .. } => *vram_mb,
            Gpu::AppleSilicon { unified_mb } => unified_mb.saturating_mul(2) / 3,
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
    // An Intel Mac reports hw.memsize too, but it has no Apple GPU.
    if !cfg!(target_arch = "aarch64") {
        return Gpu::None;
    }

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
