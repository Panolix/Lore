#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod catalog_worker;
mod i18n;
mod images;
mod inspection_worker;
mod logging;
#[cfg(test)]
mod profiling;
mod review_writes;
mod search_worker;
mod startup;
mod theme;
mod vault_worker;
mod views;
mod widgets;

use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Duration;

use eframe::egui;

fn main() -> eframe::Result {
    logging::install();
    let lock_path = lore_core::config::app_config_dir().join("app.lock");
    let instance_guard = match try_acquire_instance_lock(&lock_path) {
        Ok(Some(guard)) => Some(guard),
        Ok(None) => {
            tracing::info!("another Lore instance is already running; focusing its window");
            if focus_existing_window(&lock_path, 20, Duration::from_millis(100)) {
                tracing::info!("focused the existing Lore window");
            } else {
                tracing::info!("existing Lore window is not ready yet; duplicate launch exits");
            }
            return Ok(());
        }
        Err(error) => {
            tracing::warn!(%error, "could not acquire the single-instance lock; continuing");
            None
        }
    };
    let preferred = renderer_from_env();
    let result = run_with_fallback(preferred, run);
    if let Err(error) = &result {
        tracing::error!(%error, "Lore could not start");
        show_startup_error(error);
    }
    drop(instance_guard);
    result
}

/// Hold the per-user lock for the whole desktop process lifetime. A second
/// desktop instance exits before opening the vault, so it cannot run
/// `recover_interrupted_jobs` against the first instance's active jobs or start
/// competing Docling/llama-server workers. CLI and MCP access stay unlocked.
fn try_acquire_instance_lock(path: &Path) -> std::io::Result<Option<std::fs::File>> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => {
            // Record the owning PID so a duplicate launch can activate this
            // exact process on macOS even while its window is still starting.
            let _ = file.set_len(0);
            let _ = file.seek(SeekFrom::Start(0));
            let _ = writeln!(file, "{}", std::process::id());
            let _ = file.flush();
            Ok(Some(file))
        }
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(target_os = "windows")]
fn focus_existing_window(_lock_path: &Path, retries: u32, delay: Duration) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    let title: Vec<u16> = "Lore\0".encode_utf16().collect();
    let attempts = retries.max(1);
    for attempt in 0..attempts {
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
            return true;
        }
        if attempt + 1 < attempts {
            std::thread::sleep(delay);
        }
    }
    false
}

#[cfg(target_os = "macos")]
fn focus_existing_window(lock_path: &Path, retries: u32, delay: Duration) -> bool {
    let attempts = retries.max(1);
    for attempt in 0..attempts {
        if let Some(pid) = read_lock_pid(lock_path)
            && activate_process(pid)
        {
            return true;
        }
        if attempt + 1 < attempts {
            std::thread::sleep(delay);
        }
    }
    false
}

#[cfg(target_os = "macos")]
fn read_lock_pid(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

#[cfg(target_os = "macos")]
fn activate_process(pid: u32) -> bool {
    // AppKit's NSRunningApplication activates the exact lock-holding process
    // without Apple Events/Accessibility permissions. Option value 3 is
    // NSApplicationActivateAllWindows | NSApplicationActivateIgnoringOtherApps.
    let script = format!(
        "ObjC.import('AppKit'); const app = $.NSRunningApplication.runningApplicationWithProcessIdentifier({pid}); \
         if (!app || app.isNil()) {{ 'false' }} else {{ app.activateWithOptions(3) ? 'true' : 'false' }}"
    );
    std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", &script])
        .stdin(std::process::Stdio::null())
        .output()
        .map(|output| {
            output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "true"
        })
        .unwrap_or(false)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn focus_existing_window(_lock_path: &Path, _retries: u32, _delay: Duration) -> bool {
    false
}

fn renderer_from_env() -> eframe::Renderer {
    renderer_from_value(std::env::var("LORE_RENDERER").ok().as_deref())
}

fn renderer_from_value(value: Option<&str>) -> eframe::Renderer {
    match value.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("glow") => eframe::Renderer::Glow,
        Some("wgpu") | None | Some("") => eframe::Renderer::Wgpu,
        Some(other) => {
            tracing::warn!(value = other, "unknown LORE_RENDERER; using wgpu");
            eframe::Renderer::Wgpu
        }
    }
}

fn run(renderer: eframe::Renderer) -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([1000.0, 640.0])
        .with_title("Lore");
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer,
        // Avoid queueing 2+ frames in the DX12/Vulkan swapchain so hover and
        // press feedback track the cursor immediately on high-refresh displays.
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            desired_maximum_frame_latency: Some(1),
            ..Default::default()
        },
        ..Default::default()
    };

    eframe::run_native(
        "Lore",
        options,
        Box::new(|cc| Ok(Box::new(app::LoreApp::new(cc)?))),
    )
}

fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/lore.png");
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

fn run_with_fallback(
    preferred: eframe::Renderer,
    mut run: impl FnMut(eframe::Renderer) -> eframe::Result,
) -> eframe::Result {
    match run(preferred) {
        Err(eframe::Error::Wgpu(error)) if preferred == eframe::Renderer::Wgpu => {
            tracing::warn!(%error, "wgpu renderer unavailable; retrying with glow");
            run(eframe::Renderer::Glow)
        }
        result => result,
    }
}

fn show_startup_error(error: &eframe::Error) {
    let logs = logging::log_dir();
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Lore could not start")
        .set_description(format!(
            "{error}\n\nNo renderer could open a window. Check the log folder:\n{}",
            logs.display()
        ))
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_environment_accepts_glow_and_wgpu() {
        assert_eq!(renderer_from_value(Some("glow")), eframe::Renderer::Glow);
        assert_eq!(renderer_from_value(Some("WGPU")), eframe::Renderer::Wgpu);
        assert_eq!(renderer_from_value(None), eframe::Renderer::Wgpu);
        assert_eq!(renderer_from_value(Some("unknown")), eframe::Renderer::Wgpu);
    }

    #[test]
    fn wgpu_failure_retries_once_with_glow() {
        let mut calls = Vec::new();
        let result = run_with_fallback(eframe::Renderer::Wgpu, |renderer| {
            calls.push(renderer);
            if renderer == eframe::Renderer::Wgpu {
                Err(eframe::Error::Wgpu(
                    eframe::egui_wgpu::WgpuError::NoSurfaceFormatsAvailable,
                ))
            } else {
                Ok(())
            }
        });
        assert!(result.is_ok());
        assert_eq!(calls, [eframe::Renderer::Wgpu, eframe::Renderer::Glow]);
    }

    #[test]
    fn app_creation_error_does_not_retry() {
        let mut calls = Vec::new();
        let result = run_with_fallback(eframe::Renderer::Wgpu, |renderer| {
            calls.push(renderer);
            Err(eframe::Error::AppCreation(Box::new(std::io::Error::other(
                "vault failed",
            ))))
        });
        assert!(result.is_err());
        assert_eq!(calls, [eframe::Renderer::Wgpu]);
    }

    #[test]
    fn explicit_glow_preference_does_not_retry_wgpu() {
        let mut calls = Vec::new();
        let result = run_with_fallback(eframe::Renderer::Glow, |renderer| {
            calls.push(renderer);
            Err(eframe::Error::Wgpu(
                eframe::egui_wgpu::WgpuError::NoSurfaceFormatsAvailable,
            ))
        });
        assert!(result.is_err());
        assert_eq!(calls, [eframe::Renderer::Glow]);
    }

    #[test]
    fn bundled_app_icon_decodes_to_rgba() {
        let icon = load_app_icon().expect("bundled lore.png should decode");
        assert_eq!(icon.width, 1024);
        assert_eq!(icon.height, 1024);
        assert_eq!(icon.rgba.len(), 1024 * 1024 * 4);
    }

    #[test]
    fn single_instance_lock_is_exclusive_until_released() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("app.lock");
        let first = try_acquire_instance_lock(&path).unwrap();
        assert!(first.is_some());
        #[cfg(target_os = "macos")]
        assert_eq!(read_lock_pid(&path), Some(std::process::id()));
        assert!(try_acquire_instance_lock(&path).unwrap().is_none());
        drop(first);
        assert!(try_acquire_instance_lock(&path).unwrap().is_some());
    }
}
