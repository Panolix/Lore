//! Startup must never replace a missing/failed remembered vault with a fallback.
use std::path::PathBuf;

use lore_core::{AppConfig, Result, Store, Vault};

pub(crate) struct Startup {
    pub vault: Vault,
    pub store: Store,
    pub error: Option<String>,
}

pub(crate) fn open(config: &mut AppConfig, default: PathBuf) -> Result<Startup> {
    let root = config.vault.clone().unwrap_or(default);
    let opened = if config.vault.is_some() && !root.is_dir() {
        Err(lore_core::CoreError::msg(format!(
            "Remembered vault is unavailable: {}. Reconnect the drive or choose another vault.",
            root.display()
        )))
    } else {
        Vault::open(&root).and_then(|vault| {
            let store = Store::open(vault.db_path())?;
            Ok((vault, store))
        })
    };
    match opened {
        Ok((vault, store)) => {
            config.remember_vault(vault.root());
            Ok(Startup {
                vault,
                store,
                error: None,
            })
        }
        Err(error) => Ok(Startup {
            vault: Vault::location(&root),
            store: Store::open_in_memory()?,
            error: Some(format!("Could not open {}: {error}", root.display())),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_vault_is_not_created_or_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("unplugged");
        let default = dir.path().join("default");
        let mut config = AppConfig {
            vault: Some(missing.clone()),
            recent_vaults: vec![missing.clone()],
            ..Default::default()
        };
        let result = open(&mut config, default.clone()).unwrap();
        assert!(result.error.is_some());
        assert_eq!(config.vault, Some(missing.clone()));
        assert_eq!(config.recent_vaults, vec![missing.clone()]);
        assert_eq!(result.vault.root(), missing);
        assert!(!missing.exists());
        assert!(!default.exists());
    }

    #[test]
    fn failed_database_keeps_remembered_location_and_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        std::fs::write(vault.db_path(), b"broken database").unwrap();
        let mut config = AppConfig {
            vault: Some(vault.root().into()),
            ..Default::default()
        };
        let result = open(&mut config, dir.path().join("default")).unwrap();
        assert!(result.error.is_some());
        assert_eq!(config.vault.as_deref(), Some(vault.root()));
        assert_eq!(std::fs::read(vault.db_path()).unwrap(), b"broken database");
        assert!(!dir.path().join("default").exists());
    }

    #[test]
    fn first_launch_remembers_only_successfully_opened_default() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("new");
        let mut config = AppConfig::default();
        let result = open(&mut config, root.clone()).unwrap();
        assert!(result.error.is_none());
        assert_eq!(config.vault, Some(root));
    }
}
