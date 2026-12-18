//! Sync: the Readers that bring GitHub into the cache (architecture.md › Sync, ADR-0004).
//!
//! Readers never write SQL: they hand what they read to the Replica. The Scheduler decides when
//! each Reader runs, within the Budget, one `advance` at a time.

pub(crate) mod budget;
mod comments;
#[cfg(test)]
pub(crate) mod held_in_tests;
pub(crate) mod issues;
mod links;
pub(crate) mod notifications;
mod planning;
#[cfg(test)]
mod planning_tests;
pub(crate) mod prs;
pub(crate) mod releases;
mod scheduler;
pub(crate) mod shared;

pub use scheduler::{Attention, InitialPhase, InitialRead, InitialReadListener};
pub(crate) use scheduler::{Scheduler, Scope, WARM_WINDOW};

use crate::db::DbError;
use crate::github::{GithubError, Usage};
use crate::replica::Changed;

/// What one read did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Read {
    pub(crate) changed: Changed,
    pub(crate) usage: Usage,
}

/// What a hub of on-demand reads (release comparisons and notes, Actions details) did in one
/// `advance`, given what the Scheduler said was held (`Scheduler::holds`).
#[derive(Debug, Default)]
pub(crate) struct Fulfilled {
    pub(crate) usage: Usage,
    pub(crate) changed: Changed,
    /// The limits a read of this hub hit, for `Scheduler::hold`: its demand was put back.
    pub(crate) limited: budget::Holds,
    /// When a demand left waiting can go: `advance` is due no later.
    pub(crate) wake: Option<crate::clock::Timestamp>,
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

/// What a read paged by number over a list sorted by `updated_at` (issues, comments) listed, to
/// choose the next `since` and which ETag to keep (architecture.md › Sync).
///
/// GitHub's `since` is inclusive and the list is oldest update first, so `since` moves to the
/// newest `updated_at` listed, pull requests included, unless the read saw an item twice. An
/// item edited on a page already read moves to the end of the list and the rest shift back by
/// one: the item that opened the next page lands on the page already read, and this read misses
/// it. It is newer than everything on the page the edited item was first on, so `since` stays at
/// that page's newest and the next read gets it. With no edit during the read this costs nothing.
///
/// GitHub's ETag covers a page's content only, so a full page keeps it when an item lands on
/// the page behind it. The last page's ETag is kept when that page had room left, `since` did not
/// move and nothing shifted: every change at or after `since` (new, edited or deleted) then changes
/// that page, so a `304` on it says nothing changed. That `since` did not move means a read
/// before this one already listed everything at `since`, at least one interval ago, so nothing
/// new can still be written in that second.
#[derive(Debug, Default)]
pub(crate) struct Listing {
    start: Option<String>,
    since: Option<String>,
    /// The page each listed id was first on, from 0.
    first_page_of: std::collections::HashMap<String, usize>,
    newest_by_page: Vec<Option<String>>,
    /// The earliest page holding an item listed again later.
    shifted_from: Option<usize>,
    last_has_room: bool,
}

impl Listing {
    /// A read that starts at `since`.
    pub(crate) fn new(since: Option<String>) -> Listing {
        Listing {
            start: since.clone(),
            since,
            ..Listing::default()
        }
    }

    /// Counts one more page: the ids it listed, pull requests included, and their newest
    /// `updated_at`. `per_page` is the most a page holds.
    pub(crate) fn page(
        &mut self,
        listed: &[String],
        newest: Option<String>,
        has_next: bool,
        per_page: usize,
    ) {
        let page = self.newest_by_page.len();
        for id in listed {
            match self.first_page_of.get(id) {
                Some(&first) => {
                    self.shifted_from = Some(self.shifted_from.map_or(first, |s| s.min(first)));
                }
                None => {
                    self.first_page_of.insert(id.clone(), page);
                }
            }
        }
        self.last_has_room = !has_next && listed.len() < per_page;
        if let Some(newest) = &newest
            && self.since.as_ref().is_none_or(|s| newest > s)
        {
            self.since = Some(newest.clone());
        }
        self.newest_by_page.push(newest);
    }

    /// The `since` for the next read.
    pub(crate) fn next_since(&self) -> Option<String> {
        match self.shifted_from {
            Some(page) => self
                .newest_by_page
                .get(page)
                .cloned()
                .flatten()
                .or_else(|| self.since.clone()),
            None => self.since.clone(),
        }
    }

    /// The page, from 1, whose ETag the next read sends, if any: the last page read.
    pub(crate) fn etag_page(&self) -> Option<u32> {
        let keep =
            self.shifted_from.is_none() && self.last_has_room && self.next_since() == self.start;
        keep.then(|| u32::try_from(self.newest_by_page.len()).ok())
            .flatten()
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
    /// A read that failed after some of its pages were read and applied: what those pages
    /// spent, changed and advertised still counts. Its cursor did not move.
    #[error(transparent)]
    Partial(Box<PartialRead>),
}

/// What a read did before it failed, with why it failed.
#[derive(Debug, thiserror::Error)]
#[error("{error}")]
pub(crate) struct PartialRead {
    pub(crate) error: SyncError,
    pub(crate) read: Read,
    pub(crate) poll_interval_secs: Option<u64>,
}
