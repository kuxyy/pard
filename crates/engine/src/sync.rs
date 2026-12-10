//! Sync: the Readers that bring GitHub into the cache (architecture.md › Sync, ADR-0004).
//!
//! Readers never write SQL: they hand what they read to the Replica. The Scheduler, the Budget
//! and `advance` arrive next; today each Reader is called directly.

pub(crate) mod issues;

use crate::db::DbError;
use crate::github::GithubError;

#[derive(Debug, thiserror::Error)]
pub(crate) enum SyncError {
    #[error(transparent)]
    Github(#[from] GithubError),
    #[error(transparent)]
    Db(#[from] DbError),
}
