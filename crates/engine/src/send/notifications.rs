//! Notification thread writes: `PATCH /notifications/threads/{id}` (read) and
//! `DELETE /notifications/threads/{id}` (done), Milestone 8.
//!
//! Marking a thread read is idempotent. GitHub answers `205 Reset Content` with an empty body
//! (api-proof.md › Part 2), which settles the observed read in `cache.db` only when no newer
//! unread update arrived in flight (`updated_at <= observed_revision`).
//!
//! Marking a thread done is idempotent too. GitHub answers `204 No Content`; the cache keeps the
//! observed revision as the thread's done mark, so the thread stays out of the Inbox until newer
//! activity, and nothing is read again.

use super::{
    Flow, Mutation, Outcome, Sending, Sent, after_write, classify_idempotent, retry, spend,
};
use crate::db::{DbError, Storage};
use crate::github::Github;
use crate::replica::Changed;
use crate::replica::write_queue::{self, Response};
use crate::sync::budget::Budget;

/// A queued `MarkThreadRead` or `MarkThreadDone` mutation, unpacked.
pub(crate) struct MarkRead {
    pub(crate) key: String,
    pub(crate) thread_id: String,
    pub(crate) observed_revision: String,
}

/// Sends a queued `MarkThreadRead` mutation to GitHub.
pub(crate) async fn send_mark_read(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    MarkRead {
        key,
        thread_id,
        observed_revision,
    }: MarkRead,
) -> Result<Flow, DbError> {
    let answer = github.mark_notification_read(&thread_id).await;
    after_write(github, budget, entry.now, sent);

    match answer {
        Ok(metered) => {
            spend(budget, entry.now, sent, metered.usage);
            // An earlier refusal to mark this thread read no longer holds: it leaves the
            // queue, so the row does not show it again.
            let refused: Vec<_> = write_queue::rejected_before(&storage.state, entry.id)?
                .into_iter()
                .filter(|old| {
                    matches!(
                        Mutation::parse(&old.payload),
                        Some(Mutation::MarkThreadRead { thread_id: ref t, .. }) if *t == thread_id
                    )
                })
                .map(|old| old.id)
                .collect();
            let response = Response::ThreadMarkedRead {
                marked_thread_id: thread_id,
                observed_revision,
            };
            write_queue::confirm(storage, entry.id, response)?;
            if !refused.is_empty() {
                write_queue::enqueue_all_and_remove(&storage.state, Vec::new(), refused)?;
            }
            sent.changed.inbox.push(key);
            Ok(Flow::Next)
        }
        Err(err) => match classify_idempotent(&err, entry.now, entry.attempts) {
            Outcome::Rejected(reason) => {
                write_queue::reject(&storage.state, entry.id, reason)?;
                // Restores unread state in projection and surfaces the rejection reason.
                sent.changed.extend(Changed {
                    inbox: vec![key],
                    ..Changed::default()
                });
                Ok(Flow::Next)
            }
            Outcome::Retry {
                not_before,
                attempts,
            } => retry(storage, sent, entry, err, not_before, attempts),
        },
    }
}

/// Sends a queued `MarkThreadDone` mutation to GitHub.
pub(crate) async fn send_mark_done(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    MarkRead {
        key,
        thread_id,
        observed_revision,
    }: MarkRead,
) -> Result<Flow, DbError> {
    let answer = github.mark_notification_done(&thread_id).await;
    after_write(github, budget, entry.now, sent);

    match answer {
        Ok(metered) => {
            spend(budget, entry.now, sent, metered.usage);
            // An earlier refusal to mark this thread read or done no longer holds: the thread is
            // done, so the row does not show it again.
            let refused: Vec<_> = write_queue::rejected_before(&storage.state, entry.id)?
                .into_iter()
                .filter(|old| match Mutation::parse(&old.payload) {
                    Some(
                        Mutation::MarkThreadRead { thread_id: t, .. }
                        | Mutation::MarkThreadDone { thread_id: t, .. },
                    ) => t == thread_id,
                    _ => false,
                })
                .map(|old| old.id)
                .collect();
            let response = Response::ThreadMarkedDone {
                done_thread_id: thread_id,
                observed_revision,
            };
            write_queue::confirm(storage, entry.id, response)?;
            if !refused.is_empty() {
                write_queue::enqueue_all_and_remove(&storage.state, Vec::new(), refused)?;
            }
            sent.changed.inbox.push(key);
            Ok(Flow::Next)
        }
        Err(err) => match classify_idempotent(&err, entry.now, entry.attempts) {
            Outcome::Rejected(reason) => {
                write_queue::reject(&storage.state, entry.id, reason)?;
                // The row comes back into the Inbox with the reason.
                sent.changed.extend(Changed {
                    inbox: vec![key],
                    ..Changed::default()
                });
                Ok(Flow::Next)
            }
            Outcome::Retry {
                not_before,
                attempts,
            } => retry(storage, sent, entry, err, not_before, attempts),
        },
    }
}
