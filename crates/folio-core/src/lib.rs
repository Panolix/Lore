//! Folio domain: vault layout, SQLite state, configuration, hardware detection.

pub mod config;
pub mod db;
pub mod error;
pub mod hardware;
pub mod model;
pub mod vault;

pub use config::{AppConfig, VaultConfig};
pub use db::{StageRow, Store};
pub use error::{CoreError, Result};
pub use hardware::{Gpu, Hardware};
pub use model::{Book, BookStatus, Stage, StageStatus};
pub use vault::{Vault, default_vault_root, sha256_file, slugify};
