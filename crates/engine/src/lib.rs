//! The pard engine: domain model, SQLite, sync and the write queue, behind a small facade.
//!
//! The design is in `docs/adr/0008-engine-facade-and-replica.md`. Only the facade is public;
//! every other module is internal to the crate.

pub mod clock;
mod db;
pub mod github;

use std::path::PathBuf;

pub use db::DbError;

/// Where the engine keeps its files. One directory per account.
#[derive(Debug, Clone)]
pub struct Config {
    pub data_dir: PathBuf,
}

/// Errors from [`Engine::open`].
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("could not create the data directory {path}: {source}")]
    DataDir {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Db(#[from] DbError),
}

/// The engine facade. Today it only opens the storage; the other methods of ADR-0008
/// (`snapshot`, `fetch`, `execute`, `subscribe`, `advance`) arrive with the features that need them.
pub struct Engine {
    #[expect(
        dead_code,
        reason = "read by snapshot, fetch and execute from milestone 1 on"
    )]
    storage: db::Storage,
}

impl Engine {
    /// Opens (or creates) `cache.db` and `state.db` in `cfg.data_dir`.
    ///
    /// `cache.db` is deleted and created again when its schema version differs from this build's.
    /// `state.db` is migrated; a `state.db` written by a newer build is refused.
    pub fn open(cfg: Config) -> Result<Engine, OpenError> {
        std::fs::create_dir_all(&cfg.data_dir).map_err(|source| OpenError::DataDir {
            path: cfg.data_dir.clone(),
            source,
        })?;
        let storage = db::Storage::open(&cfg.data_dir)?;
        Ok(Engine { storage })
    }
}
