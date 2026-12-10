//! Sync: the Readers that bring GitHub into the cache (architecture.md › Sync, ADR-0004).
//!
//! Readers never write SQL: they hand what they read to the Replica. The Scheduler decides when
//! each Reader runs, within the Budget, one `advance` at a time.

// Until the facade's `advance` exists, only tests drive the Scheduler.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the facade's advance wires the Scheduler once the real adapter exists, later in milestone 1"
    )
)]

mod budget;
pub(crate) mod issues;
mod links;
mod project_items;
mod scheduler;

use crate::db::DbError;
use crate::github::{GithubError, Usage};
use crate::replica::Changed;

/// What one read did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Read {
    pub(crate) changed: Changed,
    pub(crate) usage: Usage,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum SyncError {
    #[error(transparent)]
    Github(#[from] GithubError),
    #[error(transparent)]
    Db(#[from] DbError),
}
