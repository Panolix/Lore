//! Persistent local diagnostics; no source text, prompts or API keys are logged.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn open_log(dir: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    std::fs::create_dir_all(dir)?;
    let mut logs = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("lore-app-") && name.ends_with(".log"))
        })
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    logs.sort();
    for path in logs.iter().take(logs.len().saturating_sub(19)) {
        let _ = std::fs::remove_file(path);
    }
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = dir.join(format!("lore-app-{time}-{}.log", std::process::id()));
    let file = std::fs::File::options()
        .create_new(true)
        .write(true)
        .open(&path)?;
    Ok((path, file))
}

pub(crate) fn log_dir() -> PathBuf {
    if let Some(explicit) = std::env::var_os("LORE_LOG_DIR") {
        return PathBuf::from(explicit);
    }
    #[cfg(target_os = "windows")]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("Lore").join("logs");
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = lore_core::vault::home_dir() {
        return home.join("Library").join("Logs").join("Lore");
    }
    lore_core::config::app_config_dir().join("logs")
}

pub(crate) fn install() {
    let dir = log_dir();
    match open_log(&dir) {
        Ok((path, file)) => {
            let filter = tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,lore_app=info".into());
            if let Err(error) = tracing_subscriber::fmt()
                .with_writer(Mutex::new(file))
                .with_ansi(false)
                .with_env_filter(filter)
                .try_init()
            {
                eprintln!("Could not initialize logging: {error}");
            }
            tracing::info!(version = env!("CARGO_PKG_VERSION"), log = %path.display(), "Lore started");
        }
        Err(error) => {
            eprintln!("Could not open application log: {error}");
        }
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        tracing::error!(%panic, "Application panic");
        previous(panic);
    }));
}

#[cfg(test)]
mod tests {
    #[test]
    fn rotation_only_removes_owned_log_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("personal.log"), b"keep").unwrap();
        for i in 0..25 {
            std::fs::write(dir.path().join(format!("lore-app-{i:03}.log")), b"old").unwrap();
        }
        let (_path, file) = super::open_log(dir.path()).unwrap();
        drop(file);
        assert_eq!(
            std::fs::read(dir.path().join("personal.log")).unwrap(),
            b"keep"
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 21);
    }
}
