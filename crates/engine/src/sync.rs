//! Sync: the Readers that bring GitHub into the cache (architecture.md › Sync, ADR-0004).
//!
//! Readers never write SQL: they hand what they read to the Replica. The Scheduler decides when
//! each Reader runs, within the Budget, one `advance` at a time.

pub(crate) mod budget;
mod comments;
pub(crate) mod issues;
mod links;
mod project_items;
mod scheduler;

pub use scheduler::{Attention, InitialPhase, InitialRead, InitialReadListener};
pub(crate) use scheduler::{Scheduler, Scope};

use crate::db::DbError;
use crate::github::{GithubError, Usage};
use crate::replica::Changed;

/// What one read did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Read {
    pub(crate) changed: Changed,
    pub(crate) usage: Usage,
}

/// How far one read got, after each page it read. `pages_total` is known from GitHub's `Link`
/// header (issues), or once the last page arrives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SoFar {
    pub(crate) pages: u32,
    pub(crate) items: u32,
    pub(crate) pages_total: Option<u32>,
}

impl SoFar {
    /// Counts one more page of `items`; `last_page` is GitHub's, if it said.
    pub(crate) fn page(&mut self, items: usize, last_page: Option<u32>, has_next: bool) {
        self.pages += 1;
        self.items = self
            .items
            .saturating_add(u32::try_from(items).unwrap_or(u32::MAX));
        self.pages_total = if has_next {
            last_page.or(self.pages_total)
        } else {
            Some(self.pages)
        };
    }
}

/// Called by a Reader after each page, with how far it got.
pub(crate) type OnPage<'a> = &'a (dyn Fn(SoFar) + Sync);

#[derive(Debug, thiserror::Error)]
pub(crate) enum SyncError {
    #[error(transparent)]
    Github(#[from] GithubError),
    #[error(transparent)]
    Db(#[from] DbError),
}
