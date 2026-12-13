//! The notifications Reader: paged `GET /notifications?all=true` with `If-None-Match`
//! (docs/roadmap/08-inbox.md, docs/api-proof.md#part-2).
//!
//! - Uses `If-None-Match` (`ETag`), never `If-Modified-Since`.
//! - On `304 Not Modified`, preserves all cached rows, costs 0 REST requests, and still reports
//!   the advertised `X-Poll-Interval` so the Scheduler honors it.
//! - On `200 OK`, reads all pages, applies them to `cache.db`, and updates the durable ETag
//!   cursor only after every page succeeds.
//! - A page that fails after earlier pages were read returns [`SyncError::Partial`] with what
//!   those pages spent, changed and advertised; the cursor stays where it was.

use crate::db::Writer;
use crate::github::{Conditional, Github, NotificationsQuery};
use crate::inbox::store;
use crate::replica::{self, Cursor};

use super::{OnPage, PartialRead, Read, SoFar, SyncError};

pub(crate) const READER: &str = "notifications";
pub(crate) const SCOPE_KEY: &str = "account";

/// Outcome of one notifications read, including the server-advertised `X-Poll-Interval`.
#[derive(Debug, Default)]
pub(crate) struct NotificationsRead {
    pub(crate) read: Read,
    /// Advertised `X-Poll-Interval` in seconds (from either 200 or 304).
    pub(crate) poll_interval_secs: Option<u64>,
}

/// Reads GitHub notification threads for the signed-in account, including read threads.
pub(crate) async fn read(
    github: &dyn Github,
    cache: &Writer,
    on_page: OnPage<'_>,
) -> Result<NotificationsRead, SyncError> {
    let cursor = replica::load_cursor(cache, READER, SCOPE_KEY.to_string())?;
    let mut out = NotificationsRead::default();
    let mut so_far = SoFar::default();
    let mut page: u32 = 1;
    let mut page1_etag: Option<String> = None;

    loop {
        let answer = match github
            .list_notifications(NotificationsQuery {
                all: true,
                page,
                etag: if page == 1 { cursor.etag.clone() } else { None },
            })
            .await
        {
            Ok(answer) => answer,
            Err(error) if page > 1 => {
                return Err(SyncError::Partial(Box::new(PartialRead {
                    error: error.into(),
                    read: out.read,
                    poll_interval_secs: out.poll_interval_secs,
                })));
            }
            Err(error) => return Err(error.into()),
        };
        out.read.usage = out.read.usage.plus(answer.usage);
        if let Some(secs) = answer.value.poll_interval_secs {
            out.poll_interval_secs =
                Some(out.poll_interval_secs.map_or(secs, |prev| prev.max(secs)));
        }

        let (notifications_page, etag) = match answer.value.outcome {
            Conditional::NotModified => {
                // 304 preserves all rows and keeps the existing cursor.
                return Ok(out);
            }
            Conditional::Modified { value, etag } => (value, etag),
        };

        if page == 1 {
            page1_etag = etag;
        }

        let has_next = notifications_page.has_next;
        so_far.page(
            notifications_page.threads.len(),
            notifications_page.last_page,
            has_next,
        );
        out.read.changed.extend(store::apply_notifications(
            cache,
            notifications_page.threads,
        )?);
        on_page(so_far);

        if !has_next {
            break;
        }
        page += 1;
    }

    // Advance durable cursor only after all required pages succeeded.
    replica::save_cursor(
        cache,
        READER,
        SCOPE_KEY.to_string(),
        Cursor {
            since: None,
            etag: page1_etag,
            etag_page: None,
        },
    )?;

    Ok(out)
}
