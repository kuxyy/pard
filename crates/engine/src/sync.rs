//! Sync: the Readers that bring GitHub into the cache (architecture.md › Sync, ADR-0004).
//!
//! Readers never write SQL: they hand what they read to the Replica. The Scheduler decides when
//! each Reader runs, within the Budget, one `advance` at a time.

mod budget;
pub(crate) mod issues;
mod scheduler;

use crate::db::DbError;
use crate::github::GithubError;

#[derive(Debug, thiserror::Error)]
pub(crate) enum SyncError {
    #[error(transparent)]
    Github(#[from] GithubError),
    #[error(transparent)]
    Db(#[from] DbError),
}
