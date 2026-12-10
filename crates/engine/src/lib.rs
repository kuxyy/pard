//! The pard engine: domain model, SQLite, sync and the write queue, behind a small facade.
//!
//! The design is in `docs/adr/0008-engine-facade-and-replica.md`. Only the facade is public;
//! every other module is internal to the crate.

pub mod clock;
mod db;
pub mod github;
mod replica;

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
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by snapshot, fetch and execute from milestone 1 on"
        )
    )]
    storage: db::Storage,
}

impl Engine {
    /// Opens (or creates) `cache.db` and `state.db` in `cfg.data_dir`.
    ///
    /// `cache.db` is deleted and created again when its schema version differs from this build's.
    /// `state.db` is migrated; a `state.db` written by a newer build is refused.
    /// Write queue entries left halfway by a crash are finished or marked unknown
    /// (`replica::write_queue::recover`) before anything else runs.
    pub fn open(cfg: Config) -> Result<Engine, OpenError> {
        std::fs::create_dir_all(&cfg.data_dir).map_err(|source| OpenError::DataDir {
            path: cfg.data_dir.clone(),
            source,
        })?;
        let storage = db::Storage::open(&cfg.data_dir)?;
        replica::write_queue::recover(&storage)?;
        Ok(Engine { storage })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use replica::write_queue::{self, Response};

    #[test]
    fn open_finishes_a_confirmation_left_halfway() {
        let dir = tempfile::tempdir().unwrap();
        {
            let storage = db::Storage::open(dir.path()).unwrap();
            let id = write_queue::enqueue(&storage.state, "set title".into()).unwrap();
            write_queue::take_next(&storage.state).unwrap();
            let response = Response {
                node_id: "I_kwDOA1".into(),
                updated_at: "2026-12-09T10:00:00Z".into(),
                body: "{}".into(),
            };
            write_queue::mark_confirmed(&storage.state, id, response).unwrap();
        }

        let engine = Engine::open(Config {
            data_dir: dir.path().to_path_buf(),
        })
        .unwrap();

        let left: i64 = engine
            .storage
            .state
            .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(left, 0);
    }
}
