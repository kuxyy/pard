//! The write queue in `state.db` (ADR-0008 decision 3).
//!
//! ```text
//! pending → sending → confirmed → removed
//!              ├─ 4xx ──────→ rejected → removed (rollback event)
//!              ├─ network error → pending (backoff)
//!              └─ timeout → unknown → one cheap read → confirmed (found) | pending (not found)
//! ```
//!
//! Each entry has a [`Priority`]: what the user asked for goes before what pard queues in the
//! background (auto-add), so a status change never waits behind hundreds of adds (decision log,
//! 2026-12-11). The first entry that is `pending` or `unknown`, by priority and then by age, goes
//! first, and the ones after it in that order wait: an `unknown` create is looked up
//! ([`Next::Unknown`]) before anything after it is sent. Within a priority the order is strict.
//! A user change that names something a background entry makes or changes promotes that entry,
//! and what it needs, to the user's priority in the same transaction
//! ([`enqueue_all_promoting`]), so it never goes before what it depends on.
//!
//! Confirming touches both files, and no transaction is atomic across them in WAL mode. So it
//! takes three ordered steps, each safe to repeat after a crash:
//!
//! 1. [`mark_confirmed`]: in `state.db`, the entry becomes `confirmed` with GitHub's response.
//! 2. [`apply_response`]: in `cache.db`, upsert of the response, only if it is newer.
//! 3. [`remove`]: in `state.db`, the entry is deleted.
//!
//! [`recover`] runs on open: it finishes every `confirmed` entry, and turns every `sending` entry
//! into `unknown`, because GitHub may or may not have received it. Nothing is sent twice.
//!
//! A `rejected` entry stays, out of the overlay, so the UI can say why, until the next change to
//! the same object or the next start ([`recover`] removes it).

use rusqlite::{OptionalExtension, params};

use super::Newer;
use crate::clock::Timestamp;
use crate::db::{DbError, Storage, Writer};
use crate::model::{Comment, ProjectField, RemoteIssue, RemoteProject, RemoteProjectItem, RepoRef};
use crate::prs::{PrComment, PrReview, RemotePullRequest, RequestedReviewer, ReviewDecision};
use crate::replica::Changed;

/// The id of a write queue entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MutationId(pub(crate) i64);

/// What GitHub returned for a confirmed mutation: the object as it is now. Stored as JSON in
/// `response_body`, so recovery can apply it without asking GitHub again. Untagged: each kind
/// has fields the others lack.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum Response {
    Issue(RemoteIssue),
    ProjectItem(RemoteProjectItem),
    /// A post: the comment as GitHub answered it (or as a lookup found it), and the id the UI
    /// gave it while pending. The issue's new `updatedAt` is not written: the date alone would
    /// hide a change made to the issue on GitHub since the last read, so the issues reader
    /// brings the issue as usual.
    CommentPosted {
        local_id: String,
        comment: Comment,
    },
    CommentEdited {
        edited_comment: Comment,
    },
    /// GitHub answers a delete with nothing: the comment leaves the cache.
    CommentDeleted {
        deleted_comment: String,
    },
    /// A Project pard created (or a lookup found), with its fields and repositories.
    ProjectCreated {
        created_project: RemoteProject,
    },
    /// A field of `field_project` as GitHub answered its create or its new options.
    FieldWritten {
        field_project: String,
        written_field: ProjectField,
    },
    /// The readme GitHub answered for `readme_project` (empty when cleared).
    ReadmeWritten {
        readme_project: String,
        written_readme: String,
    },
    /// A repository GitHub linked to `link_project`.
    RepositoryLinked {
        link_project: String,
        linked_repo: RepoRef,
    },
    /// `PATCH /notifications/threads/{id}` answered `205 Reset Content` (empty body).
    ThreadMarkedRead {
        marked_thread_id: String,
        observed_revision: String,
    },
    /// `DELETE /notifications/threads/{id}` answered `204 No Content` (empty body).
    ThreadMarkedDone {
        done_thread_id: String,
        observed_revision: String,
    },
    /// A release draft created in pard and confirmed by GitHub (M10).
    ReleaseDraftCreated {
        temporary_id: String,
        created_release: crate::releases::RemoteRelease,
    },
    /// A release edited or published and confirmed by GitHub (M10).
    ReleaseUpdated {
        updated_release: crate::releases::RemoteRelease,
    },
    /// A PR returned by draft/ready/merge mutations.
    PullRequestUpdated {
        pull_request: Box<RemotePullRequest>,
    },
    /// A PR conversation comment confirmed by GitHub or reconciliation lookup.
    PrCommentPosted {
        pr_local_comment_id: String,
        pr_comment: PrComment,
    },
    /// A PR review confirmed by GitHub.
    PrReviewSubmitted {
        pr_review: PrReview,
        updated_decision: Option<ReviewDecision>,
    },
    /// A PR head branch deleted on GitHub.
    PrBranchDeleted {
        deleted_branch_pr_id: String,
    },
    /// An empty acknowledgement for a failed-job retry or check-suite re-request.
    PrCheckRetried {
        retried_check_pr_id: String,
    },
    /// A reviewer GitHub now lists as requested on the PR, avatar included when it gave one.
    PrReviewerRequested {
        reviewer_requested_pr_id: String,
        requested_reviewer: RequestedReviewer,
    },
}

impl Response {
    fn node_id(&self) -> &str {
        match self {
            Response::Issue(i) => &i.node_id,
            Response::ProjectItem(i) => &i.node_id,
            Response::CommentPosted { comment, .. } => &comment.node_id,
            Response::CommentEdited { edited_comment } => &edited_comment.node_id,
            Response::CommentDeleted { deleted_comment } => deleted_comment,
            Response::ProjectCreated { created_project } => &created_project.id,
            Response::FieldWritten { written_field, .. } => &written_field.id,
            Response::RepositoryLinked { link_project, .. } => link_project,
            Response::ReadmeWritten { readme_project, .. } => readme_project,
            Response::ThreadMarkedRead {
                marked_thread_id, ..
            } => marked_thread_id,
            Response::ThreadMarkedDone { done_thread_id, .. } => done_thread_id,
            Response::ReleaseDraftCreated {
                created_release, ..
            } => &created_release.node_id,
            Response::ReleaseUpdated { updated_release } => &updated_release.node_id,
            Response::PullRequestUpdated { pull_request } => &pull_request.node_id,
            Response::PrCommentPosted { pr_comment, .. } => &pr_comment.node_id,
            Response::PrReviewSubmitted { pr_review, .. } => &pr_review.node_id,
            Response::PrBranchDeleted {
                deleted_branch_pr_id,
            } => deleted_branch_pr_id,
            Response::PrCheckRetried {
                retried_check_pr_id,
            } => retried_check_pr_id,
            Response::PrReviewerRequested {
                reviewer_requested_pr_id,
                ..
            } => reviewer_requested_pr_id,
        }
    }

    fn updated_at(&self) -> &str {
        match self {
            Response::Issue(i) => &i.updated_at,
            Response::ProjectItem(i) => &i.updated_at,
            Response::CommentPosted { comment, .. } => &comment.updated_at,
            Response::CommentEdited { edited_comment } => &edited_comment.updated_at,
            Response::ReleaseDraftCreated {
                created_release, ..
            } => &created_release.updated_at,
            Response::ReleaseUpdated { updated_release } => &updated_release.updated_at,
            Response::CommentDeleted { .. }
            | Response::ProjectCreated { .. }
            | Response::FieldWritten { .. }
            | Response::RepositoryLinked { .. }
            | Response::ReadmeWritten { .. }
            | Response::PrBranchDeleted { .. }
            | Response::PrCheckRetried { .. }
            | Response::PrReviewerRequested { .. } => "",
            Response::PullRequestUpdated { pull_request } => &pull_request.updated_at,
            Response::PrCommentPosted { pr_comment, .. } => &pr_comment.updated_at,
            Response::PrReviewSubmitted { pr_review, .. } => &pr_review.submitted_at,
            Response::ThreadMarkedRead {
                observed_revision, ..
            }
            | Response::ThreadMarkedDone {
                observed_revision, ..
            } => observed_revision,
        }
    }

    /// What the UI must fetch again once this is in the cache.
    pub(crate) fn changed(&self) -> Changed {
        let mut changed = Changed::default();
        match self {
            Response::Issue(i) => changed.issues.push(i.node_id.clone()),
            Response::ProjectItem(i) => changed.project_items.push(i.node_id.clone()),
            Response::CommentPosted { local_id, comment } => {
                changed.comments = vec![local_id.clone(), comment.node_id.clone()];
            }
            Response::CommentEdited { edited_comment } => {
                changed.comments.push(edited_comment.node_id.clone());
            }
            Response::CommentDeleted { deleted_comment } => {
                changed.comments.push(deleted_comment.clone());
            }
            Response::ProjectCreated { created_project } => {
                changed.projects.push(created_project.id.clone());
            }
            Response::FieldWritten { field_project, .. } => {
                changed.projects.push(field_project.clone());
            }
            Response::RepositoryLinked { link_project, .. } => {
                changed.projects.push(link_project.clone());
            }
            Response::ReadmeWritten { readme_project, .. } => {
                changed.projects.push(readme_project.clone());
            }
            Response::ThreadMarkedRead {
                marked_thread_id, ..
            } => {
                changed.inbox.push(marked_thread_id.clone());
            }
            Response::ThreadMarkedDone { done_thread_id, .. } => {
                changed.inbox.push(done_thread_id.clone());
            }
            Response::ReleaseDraftCreated {
                temporary_id,
                created_release,
            } => {
                changed.releases = vec![temporary_id.clone(), created_release.node_id.clone()];
                changed
                    .created_releases
                    .push(crate::releases::ReleaseCreated {
                        temporary_id: temporary_id.clone(),
                        node_id: created_release.node_id.clone(),
                        database_id: created_release.database_id,
                    });
                changed.release_transitions.push(
                    crate::releases::ReleaseTransition::DraftCreated {
                        release_id: created_release.node_id.clone(),
                        repo: created_release.repo.clone(),
                        tag_name: created_release.tag_name.clone(),
                        name: created_release.name.clone(),
                        at: created_release.updated_at.clone(),
                    },
                );
            }
            Response::ReleaseUpdated { updated_release } => {
                changed.releases.push(updated_release.node_id.clone());
                if updated_release.draft {
                    changed.release_transitions.push(
                        crate::releases::ReleaseTransition::DraftUpdated {
                            release_id: updated_release.node_id.clone(),
                            repo: updated_release.repo.clone(),
                            tag_name: updated_release.tag_name.clone(),
                            name: updated_release.name.clone(),
                            at: updated_release.updated_at.clone(),
                        },
                    );
                } else {
                    changed.release_transitions.push(
                        crate::releases::ReleaseTransition::Published {
                            release_id: updated_release.node_id.clone(),
                            repo: updated_release.repo.clone(),
                            tag_name: updated_release.tag_name.clone(),
                            name: updated_release.name.clone(),
                            published_at: updated_release
                                .published_at
                                .clone()
                                .unwrap_or_else(|| updated_release.updated_at.clone()),
                        },
                    );
                }
            }
            Response::PullRequestUpdated { pull_request } => {
                changed.pull_requests.push(pull_request.node_id.clone());
            }
            Response::PrCommentPosted { pr_comment, .. } => {
                changed.pull_requests.push(pr_comment.pr_id.clone());
            }
            Response::PrReviewSubmitted { pr_review, .. } => {
                changed.pull_requests.push(pr_review.pr_id.clone());
            }
            Response::PrBranchDeleted {
                deleted_branch_pr_id,
            } => {
                changed.pull_requests.push(deleted_branch_pr_id.clone());
            }
            Response::PrReviewerRequested {
                reviewer_requested_pr_id,
                ..
            } => {
                changed.pull_requests.push(reviewer_requested_pr_id.clone());
            }
            Response::PrCheckRetried {
                retried_check_pr_id,
            } => {
                changed.pull_requests.push(retried_check_pr_id.clone());
            }
        }
        changed
    }
}

fn to_sql_error(e: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(e))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryState {
    Pending,
    Sending,
    Confirmed,
    Rejected,
    Unknown,
}

impl EntryState {
    fn parse(text: &str) -> Option<EntryState> {
        match text {
            "pending" => Some(EntryState::Pending),
            "sending" => Some(EntryState::Sending),
            "confirmed" => Some(EntryState::Confirmed),
            "rejected" => Some(EntryState::Rejected),
            "unknown" => Some(EntryState::Unknown),
            _ => None,
        }
    }
}

/// Who asked for an entry, which decides when it goes: every `User` entry before any
/// `Background` one. Kept as an integer in the `priority` column, lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Priority {
    /// Something the user did: a field, an issue, a comment, a Project.
    User = 0,
    /// Something pard queued on its own (auto-add): it also stops before the last fifth of the
    /// write budget, which stays for the user (`Budget::background_write_held_until`).
    Background = 1,
}

impl Priority {
    pub(crate) fn level(self) -> i64 {
        self as i64
    }
}

/// Adds a mutation as `pending`. `payload` is opaque here; the Sender defines it
/// (`send::Mutation`).
pub(crate) fn enqueue(state: &Writer, payload: String) -> Result<MutationId, DbError> {
    enqueue_all(state, vec![payload]).map(|ids| ids[0])
}

/// Adds mutations as `pending`, in this order, in one transaction: a create and the steps that
/// depend on it are queued together or not at all.
pub(crate) fn enqueue_all(
    state: &Writer,
    payloads: Vec<String>,
) -> Result<Vec<MutationId>, DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        let mut ids = Vec::with_capacity(payloads.len());
        for payload in payloads {
            tx.execute(
                "INSERT INTO write_queue (state, payload) VALUES ('pending', ?1)",
                [payload],
            )?;
            ids.push(MutationId(tx.last_insert_rowid()));
        }
        tx.commit()?;
        Ok(ids)
    })
}

/// Adds the user's mutations as `pending`, in this order, and in the same transaction gives the
/// entries `promoted` the user's priority: the background entries the new ones depend on (the add
/// of the item they change, an earlier change of the same field), so they still go first.
pub(crate) fn enqueue_all_promoting(
    state: &Writer,
    payloads: Vec<String>,
    promoted: Vec<MutationId>,
) -> Result<Vec<MutationId>, DbError> {
    let ids = enqueue_checked(state, payloads, promoted, Vec::new(), |_, _, _| None)?;
    Ok(ids.unwrap_or_default())
}

/// [`enqueue_all_promoting`] for mutations that name a temporary id another entry makes
/// (`makers`: that entry and the id), checked in the same transaction, since the Sender may
/// confirm that entry between the moment the mutations were made and now: a maker still queued
/// is fine; one confirmed in step 1 hands GitHub's id (`response_node_id`) to the payloads through
/// `rename(payload, from, to)`; one gone (confirmed and removed, dropped) leaves nothing queued
/// and answers `None`, so the caller works the change out again from the queue and the cache.
pub(crate) fn enqueue_checked(
    state: &Writer,
    payloads: Vec<String>,
    promoted: Vec<MutationId>,
    makers: Vec<(MutationId, String)>,
    rename: impl Fn(&str, &str, &str) -> Option<String> + Send + 'static,
) -> Result<Option<Vec<MutationId>>, DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        let mut payloads = payloads;
        for (maker, temporary) in &makers {
            let row: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT state, response_node_id FROM write_queue WHERE id = ?1",
                    [maker.0],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match row {
                None => return Ok(None),
                Some((state, Some(node_id))) if state == "confirmed" => {
                    payloads = payloads
                        .into_iter()
                        .map(|p| rename(&p, temporary, &node_id).unwrap_or(p))
                        .collect();
                }
                Some(_) => {}
            }
        }
        for id in &promoted {
            tx.execute(
                "UPDATE write_queue SET priority = ?2 WHERE id = ?1",
                params![id.0, Priority::User.level()],
            )?;
        }
        let mut ids = Vec::with_capacity(payloads.len());
        for payload in payloads {
            tx.execute(
                "INSERT INTO write_queue (state, payload) VALUES ('pending', ?1)",
                [payload],
            )?;
            ids.push(MutationId(tx.last_insert_rowid()));
        }
        tx.commit()?;
        Ok(Some(ids))
    })
}

/// The entries queued in the background that are still to be sent or settled.
pub(crate) fn background(state: &Writer) -> Result<Vec<MutationId>, DbError> {
    state.call(|c| {
        let mut stmt = c.prepare_cached(
            "SELECT id FROM write_queue
             WHERE priority = ?1 AND state IN ('pending', 'sending', 'unknown') ORDER BY id",
        )?;
        let rows = stmt.query_map([Priority::Background.level()], |r| {
            Ok(MutationId(r.get(0)?))
        })?;
        rows.collect()
    })
}

/// Adds mutations as `pending`, in this order, and takes the entries `removed` out of the queue,
/// in one transaction: a refused create made again leaves as its new create comes in.
pub(crate) fn enqueue_all_and_remove(
    state: &Writer,
    payloads: Vec<String>,
    removed: Vec<MutationId>,
) -> Result<Vec<MutationId>, DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        for id in &removed {
            tx.execute("DELETE FROM write_queue WHERE id = ?1", [id.0])?;
        }
        let mut ids = Vec::with_capacity(payloads.len());
        for payload in payloads {
            tx.execute(
                "INSERT INTO write_queue (state, payload) VALUES ('pending', ?1)",
                [payload],
            )?;
            ids.push(MutationId(tx.last_insert_rowid()));
        }
        tx.commit()?;
        Ok(ids)
    })
}

/// What [`take_next`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Next {
    /// The oldest `pending` entry, now `sending`, with its payload and how many sends failed.
    Due {
        id: MutationId,
        payload: String,
        attempts: u32,
    },
    /// The oldest `pending` or `unknown` entry waits until then (a backoff, or the time to look
    /// up a create or a post); the ones after it wait too, so the queue keeps its order.
    Wait(Timestamp),
    /// The oldest unsettled entry is `unknown` (sent, its answer lost) and its wait is over:
    /// the Sender must find out whether GitHub has it. It stays `unknown` meanwhile, and the
    /// entries after it wait, so a resend can never land after a later change.
    Unknown {
        id: MutationId,
        payload: String,
        attempts: u32,
    },
    Empty,
}

/// [`take_next_holding`] with nothing held.
#[cfg(test)]
pub(crate) fn take_next(state: &Writer, now: Timestamp) -> Result<Next, DbError> {
    take_next_holding(state, now, None)
}

/// Takes the first `pending` entry, by priority then age, and marks it `sending`, in one
/// transaction, if its wait is over at `now`. An `unknown` entry before it comes first
/// ([`Next::Unknown`]), or holds the queue until its wait is over. While `background_held`
/// says until when the background's share of writes is spent, a `Background` entry that comes
/// first waits until then too.
pub(crate) fn take_next_holding(
    state: &Writer,
    now: Timestamp,
    background_held: Option<Timestamp>,
) -> Result<Next, DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        let next = tx
            .query_row(
                "SELECT id, payload, attempts, not_before, state, priority FROM write_queue
                 WHERE state IN ('pending', 'unknown') ORDER BY priority, id LIMIT 1",
                [],
                |r| {
                    let background = r.get::<_, i64>(5)? >= Priority::Background.level();
                    let not_before = Timestamp(r.get(3)?);
                    Ok((
                        MutationId(r.get(0)?),
                        r.get::<_, String>(1)?,
                        r.get::<_, u32>(2)?,
                        if background {
                            background_held.map_or(not_before, |held| held.max(not_before))
                        } else {
                            not_before
                        },
                        r.get::<_, String>(4)? == "unknown",
                    ))
                },
            )
            .optional()?;
        let next = match next {
            None => Next::Empty,
            Some((_, _, _, not_before, _)) if not_before > now => Next::Wait(not_before),
            Some((id, payload, attempts, _, true)) => Next::Unknown {
                id,
                payload,
                attempts,
            },
            Some((id, payload, attempts, _, false)) => {
                tx.execute(
                    "UPDATE write_queue SET state = 'sending' WHERE id = ?1",
                    [id.0],
                )?;
                Next::Due {
                    id,
                    payload,
                    attempts,
                }
            }
        };
        tx.commit()?;
        Ok(next)
    })
}

/// One consecutive `pending` entry taken alongside the head entry to travel in the same batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Taken {
    pub(crate) id: MutationId,
    pub(crate) payload: String,
    pub(crate) attempts: u32,
}

/// Takes up to `limit` consecutive `pending` entries right after `after_id` in the queue's order
/// (priority, then age) that are due at `now` and satisfy `accept(&payload)`, marking them
/// `sending` in one transaction. Stops at the first entry that is `unknown`, waiting
/// (`not_before > now`), rejected by `accept`, or `Background` while `background` is false (its
/// share of writes is spent), so queue order is preserved.
pub(crate) fn take_consecutive(
    state: &Writer,
    after_id: MutationId,
    now: Timestamp,
    limit: usize,
    background: bool,
    mut accept: impl FnMut(&str) -> bool + Send + 'static,
) -> Result<Vec<Taken>, DbError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    state.call(move |c| {
        let tx = c.transaction()?;
        let rows: Vec<(MutationId, String, u32, Timestamp, bool, bool)> = {
            let mut stmt = tx.prepare(
                "SELECT id, payload, attempts, not_before, state, priority FROM write_queue
                 WHERE state IN ('pending', 'unknown')
                   AND (priority, id) > (SELECT priority, id FROM write_queue WHERE id = ?1)
                 ORDER BY priority, id LIMIT ?2",
            )?;
            let mapped = stmt.query_map(params![after_id.0, limit as i64], |r| {
                Ok((
                    MutationId(r.get(0)?),
                    r.get::<_, String>(1)?,
                    r.get::<_, u32>(2)?,
                    Timestamp(r.get(3)?),
                    r.get::<_, String>(4)? == "pending",
                    r.get::<_, i64>(5)? >= Priority::Background.level(),
                ))
            })?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut taken = Vec::new();
        for (id, payload, attempts, not_before, is_pending, is_background) in rows {
            if !is_pending
                || not_before > now
                || (is_background && !background)
                || !accept(&payload)
            {
                break;
            }
            tx.execute(
                "UPDATE write_queue SET state = 'sending' WHERE id = ?1",
                [id.0],
            )?;
            taken.push(Taken {
                id,
                payload,
                attempts,
            });
        }
        tx.commit()?;
        Ok(taken)
    })
}

/// A send failed but may work later (the network, a rate limit): the entry is `pending` again,
/// waits until `not_before`, and keeps `error` for the UI. `attempts` is the new count of
/// failed sends.
pub(crate) fn retry_later(
    state: &Writer,
    id: MutationId,
    attempts: u32,
    error: String,
    not_before: Timestamp,
) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "UPDATE write_queue SET state = 'pending', attempts = ?2, error = ?3, not_before = ?4
             WHERE id = ?1",
            params![id.0, attempts, error, not_before.0],
        )?;
        Ok(())
    })
}

/// Replaces an entry's payload, in whatever state it is: the Sender's note of when it sent a
/// create, before sending it.
pub(crate) fn rewrite(state: &Writer, id: MutationId, payload: String) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "UPDATE write_queue SET payload = ?2 WHERE id = ?1",
            params![id.0, payload],
        )?;
        Ok(())
    })
}

/// No answer came for an entry that must not be sent twice blindly (a create): it becomes, or
/// stays, `unknown` with `payload`, is looked up at `not_before`, and keeps `error` for the UI.
pub(crate) fn look_up_later(
    state: &Writer,
    id: MutationId,
    payload: String,
    attempts: u32,
    error: String,
    not_before: Timestamp,
) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "UPDATE write_queue
             SET state = 'unknown', payload = ?2, attempts = ?3, error = ?4, not_before = ?5
             WHERE id = ?1",
            params![id.0, payload, attempts, error, not_before.0],
        )?;
        Ok(())
    })
}

/// An `unknown` entry was looked up and not found: it is `pending` again with `payload`, to be
/// sent again at once, and keeps `error` for the UI.
pub(crate) fn send_again(
    state: &Writer,
    id: MutationId,
    payload: String,
    error: String,
) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "UPDATE write_queue SET state = 'pending', payload = ?2, error = ?3, not_before = 0
             WHERE id = ?1",
            params![id.0, payload, error],
        )?;
        Ok(())
    })
}

/// GitHub refused the entry, or changed the field first: it leaves the overlay and keeps
/// `reason` for the UI.
pub(crate) fn reject(state: &Writer, id: MutationId, reason: String) -> Result<(), DbError> {
    reject_and_rewrite(state, id, reason, Vec::new())
}

/// [`reject`], and in the same transaction gives later entries a new payload: the Sender's way
/// to hand a refused entry's base to the changes made on top of it (`send::reject`).
pub(crate) fn reject_and_rewrite(
    state: &Writer,
    id: MutationId,
    reason: String,
    rewrites: Vec<(MutationId, String)>,
) -> Result<(), DbError> {
    reject_all_and_rewrite(state, vec![(id, reason)], rewrites)
}

/// [`reject_and_rewrite`] for several entries at once: a refused create and the steps that
/// depended on it.
pub(crate) fn reject_all_and_rewrite(
    state: &Writer,
    rejected: Vec<(MutationId, String)>,
    rewrites: Vec<(MutationId, String)>,
) -> Result<(), DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        for (id, reason) in &rejected {
            tx.execute(
                "UPDATE write_queue SET state = 'rejected', error = ?2 WHERE id = ?1",
                params![id.0, reason],
            )?;
        }
        for (later, payload) in &rewrites {
            tx.execute(
                "UPDATE write_queue SET payload = ?2 WHERE id = ?1 AND state <> 'rejected'",
                params![later.0, payload],
            )?;
        }
        tx.commit()
    })
}

/// An entry as the overlay and the UI see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) id: MutationId,
    pub(crate) state: EntryState,
    pub(crate) payload: String,
    pub(crate) attempts: u32,
    pub(crate) error: Option<String>,
}

/// Every entry, oldest first.
pub(crate) fn entries(state: &Writer) -> Result<Vec<Entry>, DbError> {
    select_entries(
        state,
        "SELECT id, state, payload, attempts, error FROM write_queue ORDER BY id",
        (),
    )
}

/// The entries after `after` whose payload holds `text` (an id as JSON writes it), oldest first:
/// the only ones a confirmation may have to rewrite, found without reading every payload.
pub(crate) fn entries_holding(
    state: &Writer,
    after: MutationId,
    text: String,
) -> Result<Vec<Entry>, DbError> {
    select_entries(
        state,
        "SELECT id, state, payload, attempts, error FROM write_queue
         WHERE id > ?1 AND instr(payload, ?2) > 0 ORDER BY id",
        (after.0, text),
    )
}

/// The `rejected` entries before `before`, oldest first.
pub(crate) fn rejected_before(state: &Writer, before: MutationId) -> Result<Vec<Entry>, DbError> {
    select_entries(
        state,
        "SELECT id, state, payload, attempts, error FROM write_queue
         WHERE id < ?1 AND state = 'rejected' ORDER BY id",
        (before.0,),
    )
}

fn select_entries(
    state: &Writer,
    sql: &'static str,
    values: impl rusqlite::Params + Send + 'static,
) -> Result<Vec<Entry>, DbError> {
    state.call(move |c| {
        let mut stmt = c.prepare_cached(sql)?;
        let rows = stmt.query_map(values, |r| {
            let text: String = r.get(1)?;
            Ok(Entry {
                id: MutationId(r.get(0)?),
                // The schema's CHECK allows only the five states.
                state: EntryState::parse(&text).unwrap_or(EntryState::Unknown),
                payload: r.get(2)?,
                attempts: r.get(3)?,
                error: r.get(4)?,
            })
        })?;
        rows.collect()
    })
}

/// Sends `unknown` entries again: for a mutation that sets a value, sending it twice does no
/// harm.
pub(crate) fn resend(state: &Writer, ids: Vec<MutationId>) -> Result<(), DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        for id in &ids {
            tx.execute(
                "UPDATE write_queue SET state = 'pending' WHERE id = ?1 AND state = 'unknown'",
                [id.0],
            )?;
        }
        tx.commit()
    })
}

/// Adds a mutation as `pending` and, in the same transaction, runs `also` on `state.db` (a post
/// clears its draft there, so the text is never both queued and still in the box after a crash).
pub(crate) fn enqueue_and(
    state: &Writer,
    payload: String,
    also: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<()> + Send + 'static,
) -> Result<MutationId, DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        tx.execute(
            "INSERT INTO write_queue (state, payload) VALUES ('pending', ?1)",
            [payload],
        )?;
        let id = MutationId(tx.last_insert_rowid());
        also(&tx)?;
        tx.commit()?;
        Ok(id)
    })
}

/// [`reject`], and in the same transaction runs `also` on `state.db` (a refused post puts its
/// text back in the draft).
pub(crate) fn reject_and(
    state: &Writer,
    id: MutationId,
    reason: String,
    also: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<()> + Send + 'static,
) -> Result<(), DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        tx.execute(
            "UPDATE write_queue SET state = 'rejected', error = ?2 WHERE id = ?1",
            params![id.0, reason],
        )?;
        also(&tx)?;
        tx.commit()
    })
}

/// Gives an entry a new payload, whatever its state: the Sender keeps there what it learns
/// about a post (when it was first sent, how many lookups found nothing).
pub(crate) fn set_payload(state: &Writer, id: MutationId, payload: String) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "UPDATE write_queue SET payload = ?2 WHERE id = ?1",
            params![id.0, payload],
        )?;
        Ok(())
    })
}

/// The answer to a send was lost: the entry is `unknown` until `not_before`, when the Sender
/// looks for it on GitHub, and keeps `error` for the UI. `attempts` counts the lookups that
/// failed in a row, for their backoff.
pub(crate) fn mark_unknown(
    state: &Writer,
    id: MutationId,
    attempts: u32,
    error: String,
    not_before: Timestamp,
) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "UPDATE write_queue SET state = 'unknown', attempts = ?2, error = ?3, not_before = ?4
             WHERE id = ?1",
            params![id.0, attempts, error, not_before.0],
        )?;
        Ok(())
    })
}

/// Step 1: the entry becomes `confirmed` and keeps the response, so steps 2 and 3 can be
/// finished after a crash without asking GitHub again.
#[cfg(test)]
pub(crate) fn mark_confirmed(
    state: &Writer,
    id: MutationId,
    response: Response,
) -> Result<(), DbError> {
    mark_confirmed_and_rewrite(state, id, response, Vec::new())
}

/// Step 1, and in the same transaction later entries get a new payload: those that named a
/// created issue or item by its temporary id now name GitHub's, so they never wait on an id
/// that is gone, even after a crash.
pub(crate) fn mark_confirmed_and_rewrite(
    state: &Writer,
    id: MutationId,
    response: Response,
    rewrites: Vec<(MutationId, String)>,
) -> Result<(), DbError> {
    state.call(move |c| {
        let body = serde_json::to_string(&response).map_err(to_sql_error)?;
        let tx = c.transaction()?;
        tx.execute(
            "UPDATE write_queue
             SET state = 'confirmed', response_node_id = ?2, response_updated_at = ?3,
                 response_body = ?4
             WHERE id = ?1",
            params![id.0, response.node_id(), response.updated_at(), body],
        )?;
        for (later, payload) in &rewrites {
            tx.execute(
                "UPDATE write_queue SET payload = ?2 WHERE id = ?1",
                params![later.0, payload],
            )?;
        }
        tx.commit()
    })
}

/// Step 2: upsert of the response into `cache.db`, unless what is stored is newer (ADR-0005
/// point 6; a copy with the same date replaces it, see `Newer::OrSame`). Returns whether the
/// row was written. Repeating it changes nothing.
pub(crate) fn apply_response(cache: &Writer, response: Response) -> Result<bool, DbError> {
    let changed = match response {
        Response::Issue(issue) => super::upsert_issues(cache, vec![issue], Newer::OrSame)?,
        Response::ProjectItem(item) => {
            super::upsert_project_items(cache, vec![item], Newer::OrSame)?
        }
        Response::CommentPosted { comment, .. } => {
            super::upsert_comments(cache, vec![comment], Newer::OrSame)?
        }
        Response::CommentEdited { edited_comment } => {
            super::upsert_comments(cache, vec![edited_comment], Newer::OrSame)?
        }
        Response::CommentDeleted { deleted_comment } => {
            super::delete_comment(cache, deleted_comment)?
        }
        Response::ProjectCreated { created_project } => {
            super::apply_project(cache, created_project)?
        }
        Response::FieldWritten {
            field_project,
            written_field,
        } => super::projects::apply_field(cache, &field_project, written_field)?,
        Response::RepositoryLinked {
            link_project,
            linked_repo,
        } => super::projects::apply_link(cache, &link_project, linked_repo)?,
        Response::ReadmeWritten {
            readme_project,
            written_readme,
        } => super::projects::apply_readme(cache, &readme_project, written_readme)?,
        Response::ThreadMarkedRead {
            marked_thread_id,
            observed_revision,
        } => {
            let updated = crate::inbox::store::settle_thread_read(
                cache,
                marked_thread_id.clone(),
                observed_revision,
            )?;
            if updated {
                Changed {
                    inbox: vec![marked_thread_id],
                    ..Changed::default()
                }
            } else {
                Changed::default()
            }
        }
        Response::ThreadMarkedDone {
            done_thread_id,
            observed_revision,
        } => {
            let updated = crate::inbox::store::settle_thread_done(
                cache,
                done_thread_id.clone(),
                observed_revision,
            )?;
            if updated {
                Changed {
                    inbox: vec![done_thread_id],
                    ..Changed::default()
                }
            } else {
                Changed::default()
            }
        }
        Response::ReleaseDraftCreated {
            created_release, ..
        } => {
            let repo = created_release.repo.clone();
            super::releases::upsert_releases(
                cache,
                &repo,
                vec![created_release],
                Newer::OrSame,
                false,
            )?
        }
        Response::ReleaseUpdated { updated_release } => {
            let repo = updated_release.repo.clone();
            super::releases::upsert_releases(
                cache,
                &repo,
                vec![updated_release],
                Newer::OrSame,
                false,
            )?
        }
        Response::PullRequestUpdated { pull_request } => {
            super::prs::upsert_pull_requests(cache, vec![*pull_request], Newer::OrSame, false)?
        }
        Response::PrCommentPosted { pr_comment, .. } => {
            super::prs::apply_pr_comments(cache, pr_comment.pr_id.clone(), vec![pr_comment])?
        }
        Response::PrReviewSubmitted {
            pr_review,
            updated_decision,
        } => {
            let pr_id = pr_review.pr_id.clone();
            let mut ch = super::prs::apply_pr_reviews(cache, pr_id.clone(), vec![pr_review])?;
            if let Some(decision) = updated_decision {
                let d = decision.as_str().to_string();
                let id = pr_id.clone();
                cache.call(move |c| {
                    c.execute(
                        "UPDATE pull_request SET review_decision = ?2 WHERE node_id = ?1",
                        params![id, d],
                    )?;
                    Ok(())
                })?;
                ch.pull_requests.push(pr_id);
            }
            ch
        }
        Response::PrBranchDeleted {
            deleted_branch_pr_id,
        } => super::prs::mark_branch_deleted(cache, deleted_branch_pr_id)?,
        Response::PrCheckRetried {
            retried_check_pr_id,
        } => Changed {
            pull_requests: vec![retried_check_pr_id],
            ..Changed::default()
        },
        Response::PrReviewerRequested {
            reviewer_requested_pr_id,
            requested_reviewer,
        } => {
            super::prs::add_requested_reviewer(cache, reviewer_requested_pr_id, requested_reviewer)?
        }
    };
    Ok(!changed.is_empty())
}

/// Step 3: the entry leaves the queue.
pub(crate) fn remove(state: &Writer, id: MutationId) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute("DELETE FROM write_queue WHERE id = ?1", [id.0])?;
        Ok(())
    })
}

/// The three steps in order, for the Sender once GitHub confirms.
pub(crate) fn confirm(
    storage: &Storage,
    id: MutationId,
    response: Response,
) -> Result<(), DbError> {
    confirm_and_rewrite(storage, id, response, Vec::new())
}

/// [`confirm`], with step 1 rewriting later entries ([`mark_confirmed_and_rewrite`]).
pub(crate) fn confirm_and_rewrite(
    storage: &Storage,
    id: MutationId,
    response: Response,
    rewrites: Vec<(MutationId, String)>,
) -> Result<(), DbError> {
    mark_confirmed_and_rewrite(&storage.state, id, response.clone(), rewrites)?;
    apply_response(&storage.cache, response)?;
    remove(&storage.state, id)
}

/// Adds the user's mutations as `pending`, in this order, and runs `also` on `state.db`, all in
/// one transaction: a new Project's chain is queued together with its source and its mapping.
pub(crate) fn enqueue_all_and(
    state: &Writer,
    payloads: Vec<String>,
    also: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<()> + Send + 'static,
) -> Result<Vec<MutationId>, DbError> {
    enqueue_all_and_at(state, Priority::User, payloads, also)
}

/// [`enqueue_all_and`] with `priority`: auto-add's adds go in the background, with what it
/// learned.
pub(crate) fn enqueue_all_and_at(
    state: &Writer,
    priority: Priority,
    payloads: Vec<String>,
    also: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<()> + Send + 'static,
) -> Result<Vec<MutationId>, DbError> {
    let payloads = payloads.into_iter().map(|p| (priority, p)).collect();
    enqueue_each_and(state, payloads, also)
}

/// [`enqueue_all_and`] with a priority per mutation: a new Project's chain goes as the user's,
/// and the adds of its open issues in the background.
pub(crate) fn enqueue_each_and(
    state: &Writer,
    payloads: Vec<(Priority, String)>,
    also: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<()> + Send + 'static,
) -> Result<Vec<MutationId>, DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        let mut ids = Vec::with_capacity(payloads.len());
        for (priority, payload) in payloads {
            tx.execute(
                "INSERT INTO write_queue (state, payload, priority) VALUES ('pending', ?1, ?2)",
                params![payload, priority.level()],
            )?;
            ids.push(MutationId(tx.last_insert_rowid()));
        }
        also(&tx)?;
        tx.commit()?;
        Ok(ids)
    })
}

/// [`confirm_and_rewrite`], with `also` run on `state.db` in step 1's transaction: a created
/// Project's source and mapping take GitHub's ids together with the entries after it, so a crash
/// never leaves one naming an id that is gone.
pub(crate) fn confirm_rewrite_and(
    storage: &Storage,
    id: MutationId,
    response: Response,
    rewrites: Vec<(MutationId, String)>,
    also: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<()> + Send + 'static,
) -> Result<(), DbError> {
    let body = serde_json::to_string(&response).map_err(|e| DbError::Sqlite(to_sql_error(e)))?;
    let (node_id, updated_at) = (
        response.node_id().to_string(),
        response.updated_at().to_string(),
    );
    storage.state.call(move |c| {
        let tx = c.transaction()?;
        tx.execute(
            "UPDATE write_queue
             SET state = 'confirmed', response_node_id = ?2, response_updated_at = ?3,
                 response_body = ?4
             WHERE id = ?1",
            params![id.0, node_id, updated_at, body],
        )?;
        for (later, payload) in &rewrites {
            tx.execute(
                "UPDATE write_queue SET payload = ?2 WHERE id = ?1",
                params![later.0, payload],
            )?;
        }
        also(&tx)?;
        tx.commit()
    })?;
    apply_response(&storage.cache, response)?;
    remove(&storage.state, id)
}

/// [`reject_all_and_rewrite`] without rewrites, with `also` run on `state.db` in the same
/// transaction: a refused field leaves the mapping that pointed at it.
pub(crate) fn reject_all_and(
    state: &Writer,
    rejected: Vec<(MutationId, String)>,
    also: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<()> + Send + 'static,
) -> Result<(), DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        for (id, reason) in &rejected {
            tx.execute(
                "UPDATE write_queue SET state = 'rejected', error = ?2 WHERE id = ?1",
                params![id.0, reason],
            )?;
        }
        also(&tx)?;
        tx.commit()
    })
}

/// What [`recover`] did on open.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Recovered {
    /// `confirmed` entries finished (steps 2 and 3).
    pub(crate) finished: usize,
    /// `sending` entries now `unknown`: one cheap read will tell whether GitHub has them.
    pub(crate) unknown: usize,
}

/// Runs on open, before anything is sent. Refusals from the last run are forgotten, except a
/// refused create and its chain: the text typed stays until the user makes it again or discards
/// it (`send::refused_creates`).
pub(crate) fn recover(storage: &Storage) -> Result<Recovered, DbError> {
    let entries = entries(&storage.state)?;
    let kept = crate::send::refused_creates(&super::overlay::parse(&entries));
    let forgotten: Vec<MutationId> = entries
        .iter()
        .filter(|e| e.state == EntryState::Rejected && !kept.contains(&e.id))
        .map(|e| e.id)
        .collect();
    enqueue_all_and_remove(&storage.state, Vec::new(), forgotten)?;
    let (finished, unknown) = finish_halfway(storage)?;
    Ok(Recovered {
        finished: finished.len(),
        unknown,
    })
}

/// Finishes what was left halfway: every `confirmed` entry (steps 2 and 3), and every `sending`
/// entry becomes `unknown`. On open after a crash ([`recover`]), and at the start of every send
/// in a run, after a database error cut a send or a confirmation short: the Sender runs one
/// send at a time, so no entry is `sending` between two of them. Returns the responses of the
/// finished entries and how many became `unknown`.
pub(crate) fn finish_halfway(storage: &Storage) -> Result<(Vec<Response>, usize), DbError> {
    let unknown = storage.state.call(|c| {
        c.execute(
            "UPDATE write_queue SET state = 'unknown' WHERE state = 'sending'",
            [],
        )
    })?;
    let confirmed = storage.state.call(|c| {
        let mut stmt = c.prepare(
            "SELECT id, response_body FROM write_queue WHERE state = 'confirmed' ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            let body: String = r.get(1)?;
            let unreadable = |e: serde_json::Error| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            };
            let value: serde_json::Value = serde_json::from_str(&body).map_err(unreadable)?;
            let no_planning = value.get("planning").is_none();
            let response: Response = serde_json::from_value(value).map_err(unreadable)?;
            Ok((MutationId(r.get(0)?), response, no_planning))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    let mut finished = Vec::new();
    for (id, response, no_planning) in confirmed {
        finished.push(response.clone());
        match response {
            // An answer stored by the build before planning existed says nothing about it.
            Response::Issue(issue) if no_planning => {
                super::apply_answer_without_planning(&storage.cache, issue)?;
            }
            response => {
                apply_response(&storage.cache, response)?;
            }
        }
        remove(&storage.state, id)?;
    }
    Ok((finished, unknown))
}

/// The state of an entry, or `None` once it has left the queue.
#[cfg(test)]
pub(crate) fn state_of(state: &Writer, id: MutationId) -> Result<Option<EntryState>, DbError> {
    state.call(move |c| {
        let text = c
            .query_row("SELECT state FROM write_queue WHERE id = ?1", [id.0], |r| {
                r.get::<_, String>(0)
            })
            .optional()?;
        Ok(text.as_deref().and_then(EntryState::parse))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(updated_at: &str, title: &str) -> Response {
        let mut issue = crate::github::fake::scenario::issue(1, 0);
        issue.updated_at = updated_at.to_string();
        issue.title = title.to_string();
        Response::Issue(issue)
    }

    const NOW: Timestamp = Timestamp(1_796_774_400_000);

    /// The oldest due entry, as the Sender takes it.
    fn take(state: &Writer) -> Option<(MutationId, String)> {
        match take_next(state, NOW).unwrap() {
            Next::Due { id, payload, .. } => Some((id, payload)),
            Next::Wait(_) | Next::Unknown { .. } | Next::Empty => None,
        }
    }

    fn cached(storage: &Storage) -> Option<(String, String)> {
        storage
            .cache
            .call(|c| {
                c.query_row(
                    "SELECT updated_at, title FROM issue WHERE node_id = 'I_1'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
            })
            .unwrap()
    }

    fn queue_len(storage: &Storage) -> i64 {
        storage
            .state
            .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
            .unwrap()
    }

    /// The process dies: every connection and writer thread goes away, then the app opens again.
    fn crash_and_reopen(storage: Storage, dir: &std::path::Path) -> (Storage, Recovered) {
        drop(storage);
        let storage = Storage::open(dir).unwrap();
        let recovered = recover(&storage).unwrap();
        (storage, recovered)
    }

    #[test]
    fn a_full_confirmation_updates_the_cache_and_empties_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set title".into()).unwrap();
        assert_eq!(take(&storage.state), Some((id, "set title".into())));

        confirm(&storage, id, response("2026-12-09T10:00:00Z", "New")).unwrap();

        assert_eq!(cached(&storage).unwrap().1, "New");
        assert_eq!(queue_len(&storage), 0);
    }

    #[test]
    fn a_crash_after_step_1_is_finished_on_open_without_resending() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set title".into()).unwrap();
        take(&storage.state);
        mark_confirmed(&storage.state, id, response("2026-12-09T10:00:00Z", "New")).unwrap();

        let (storage, recovered) = crash_and_reopen(storage, dir.path());

        assert_eq!(
            recovered,
            Recovered {
                finished: 1,
                unknown: 0
            }
        );
        assert_eq!(cached(&storage).unwrap().1, "New", "not lost");
        assert_eq!(queue_len(&storage), 0);
        assert_eq!(take(&storage.state), None, "not sent again");
    }

    #[test]
    fn a_crash_after_step_2_repeats_it_harmlessly() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set title".into()).unwrap();
        take(&storage.state);
        let confirmed = response("2026-12-09T10:00:00Z", "New");
        mark_confirmed(&storage.state, id, confirmed.clone()).unwrap();
        assert!(apply_response(&storage.cache, confirmed).unwrap());

        let (storage, recovered) = crash_and_reopen(storage, dir.path());

        assert_eq!(recovered.finished, 1);
        assert_eq!(
            cached(&storage),
            Some(("2026-12-09T10:00:00Z".into(), "New".into()))
        );
        assert_eq!(queue_len(&storage), 0);
        assert_eq!(take(&storage.state), None);
    }

    #[test]
    fn a_crash_while_sending_becomes_unknown_and_is_not_resent() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "create issue".into()).unwrap();
        take(&storage.state);

        let (storage, recovered) = crash_and_reopen(storage, dir.path());

        assert_eq!(
            recovered,
            Recovered {
                finished: 0,
                unknown: 1
            }
        );
        assert_eq!(
            state_of(&storage.state, id).unwrap(),
            Some(EntryState::Unknown)
        );
        assert_eq!(take(&storage.state), None, "not sent again blindly");
    }

    #[test]
    fn a_pending_entry_survives_a_crash_and_is_sent_once() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set title".into()).unwrap();

        let (storage, _) = crash_and_reopen(storage, dir.path());

        assert_eq!(take(&storage.state), Some((id, "set title".into())));
        assert_eq!(take(&storage.state), None);
    }

    #[test]
    fn a_confirmation_older_than_the_cache_does_not_overwrite_it() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        // A read brought a newer version before the confirmation was applied.
        apply_response(&storage.cache, response("2026-12-09T11:00:00Z", "Newer")).unwrap();
        let id = enqueue(&storage.state, "set title".into()).unwrap();
        take(&storage.state);

        confirm(&storage, id, response("2026-12-09T10:00:00Z", "Older")).unwrap();

        assert_eq!(cached(&storage).unwrap().1, "Newer");
        assert_eq!(queue_len(&storage), 0);
    }

    #[test]
    fn a_retried_entry_waits_its_turn_and_holds_back_the_ones_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let first = enqueue(&storage.state, "first".into()).unwrap();
        enqueue(&storage.state, "second".into()).unwrap();
        take(&storage.state);
        let later = Timestamp(NOW.0 + 2_000);
        retry_later(&storage.state, first, 1, "offline".into(), later).unwrap();

        assert_eq!(take_next(&storage.state, NOW).unwrap(), Next::Wait(later));
        assert_eq!(
            take_next(&storage.state, later).unwrap(),
            Next::Due {
                id: first,
                payload: "first".into(),
                attempts: 1
            },
            "the same entry, first, once its wait is over"
        );
        let all = entries(&storage.state).unwrap();
        assert_eq!(all[0].error.as_deref(), Some("offline"));
        assert_eq!(all[0].state, EntryState::Sending);
    }

    #[test]
    fn a_rejected_entry_keeps_its_reason_until_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set".into()).unwrap();
        take(&storage.state);
        reject(&storage.state, id, "no permission".into()).unwrap();

        assert_eq!(take(&storage.state), None, "never sent again");
        let all = entries(&storage.state).unwrap();
        assert_eq!(all[0].state, EntryState::Rejected);
        assert_eq!(all[0].error.as_deref(), Some("no permission"));

        let (storage, _) = crash_and_reopen(storage, dir.path());
        assert_eq!(queue_len(&storage), 0);
    }

    #[test]
    fn an_unknown_entry_can_be_sent_again() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set".into()).unwrap();
        take(&storage.state);
        let (storage, _) = crash_and_reopen(storage, dir.path());

        resend(&storage.state, vec![id]).unwrap();

        assert_eq!(take(&storage.state), Some((id, "set".into())));
    }

    #[test]
    fn a_confirmed_project_item_is_finished_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set".into()).unwrap();
        take(&storage.state);
        let item = crate::github::fake::scenario::project_item("P", 1, "Done", 5);
        mark_confirmed(&storage.state, id, Response::ProjectItem(item)).unwrap();

        let (storage, recovered) = crash_and_reopen(storage, dir.path());

        assert_eq!(recovered.finished, 1);
        let status: String = storage
            .cache
            .call(|c| {
                c.query_row(
                    "SELECT fields ->> '$.Status' FROM project_item WHERE node_id = 'PVTI_P_1'",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(status, "Done");
    }

    #[test]
    fn the_schema_refuses_a_confirmed_entry_without_its_response() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let result = storage.state.call(|c| {
            c.execute(
                "INSERT INTO write_queue (state, payload) VALUES ('confirmed', 'x')",
                [],
            )
        });
        assert!(result.is_err());
    }

    #[test]
    fn an_unknown_entry_is_looked_up_before_anything_after_it_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let create = enqueue(&storage.state, "create".into()).unwrap();
        enqueue(&storage.state, "set status".into()).unwrap();
        take(&storage.state);
        let later = Timestamp(NOW.0 + 5_000);
        look_up_later(
            &storage.state,
            create,
            "create, sent".into(),
            0,
            "no answer".into(),
            later,
        )
        .unwrap();

        assert_eq!(
            take_next(&storage.state, NOW).unwrap(),
            Next::Wait(later),
            "the entry after it waits too"
        );
        assert_eq!(
            take_next(&storage.state, later).unwrap(),
            Next::Unknown {
                id: create,
                payload: "create, sent".into(),
                attempts: 0
            },
            "looked up, not sent"
        );
        assert_eq!(
            state_of(&storage.state, create).unwrap(),
            Some(EntryState::Unknown)
        );

        send_again(&storage.state, create, "create".into(), "not found".into()).unwrap();
        assert_eq!(take(&storage.state), Some((create, "create".into())));
    }

    #[test]
    fn a_chain_is_queued_in_order_in_one_go() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let ids = enqueue_all(&storage.state, vec!["create".into(), "add".into()]).unwrap();
        assert_eq!(ids.len(), 2);
        assert!(ids[0].0 < ids[1].0);
        let payloads: Vec<String> = entries(&storage.state)
            .unwrap()
            .into_iter()
            .map(|e| e.payload)
            .collect();
        assert_eq!(payloads, ["create", "add"]);
    }

    fn enqueue_background(state: &Writer, payloads: &[&str]) -> Vec<MutationId> {
        let payloads = payloads.iter().map(|p| p.to_string()).collect();
        enqueue_all_and_at(state, Priority::Background, payloads, |_| Ok(())).unwrap()
    }

    /// Every entry, in the order the Sender takes them.
    fn drain(state: &Writer) -> Vec<String> {
        std::iter::from_fn(|| take(state).map(|(_, payload)| payload)).collect()
    }

    #[test]
    fn user_entries_go_before_background_ones_and_each_keeps_its_order() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        enqueue_background(&storage.state, &["add 1", "add 2"]);
        enqueue(&storage.state, "user 1".into()).unwrap();
        enqueue_background(&storage.state, &["add 3"]);
        enqueue(&storage.state, "user 2".into()).unwrap();

        assert_eq!(
            drain(&storage.state),
            ["user 1", "user 2", "add 1", "add 2", "add 3"]
        );
    }

    #[test]
    fn a_background_entry_waits_while_its_share_is_spent_and_a_user_entry_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        enqueue_background(&storage.state, &["add 1"]);
        let held = Timestamp(NOW.0 + 60_000);

        assert_eq!(
            take_next_holding(&storage.state, NOW, Some(held)).unwrap(),
            Next::Wait(held)
        );
        let user = enqueue(&storage.state, "user".into()).unwrap();
        assert_eq!(
            take_next_holding(&storage.state, NOW, Some(held)).unwrap(),
            Next::Due {
                id: user,
                payload: "user".into(),
                attempts: 0
            }
        );
    }

    #[test]
    fn a_batch_follows_the_queue_order_and_leaves_the_background_out_while_held() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        enqueue_background(&storage.state, &["add 1", "add 2"]);
        let first = enqueue(&storage.state, "user 1".into()).unwrap();
        enqueue(&storage.state, "user 2".into()).unwrap();
        let payloads =
            |taken: Vec<Taken>| -> Vec<String> { taken.into_iter().map(|t| t.payload).collect() };
        assert_eq!(take(&storage.state), Some((first, "user 1".into())));

        let held = take_consecutive(&storage.state, first, NOW, 10, false, |_| true).unwrap();
        assert_eq!(payloads(held), ["user 2"]);

        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        enqueue_background(&storage.state, &["add 1", "add 2"]);
        let first = enqueue(&storage.state, "user 1".into()).unwrap();
        enqueue(&storage.state, "user 2".into()).unwrap();
        take(&storage.state);
        let free = take_consecutive(&storage.state, first, NOW, 10, true, |_| true).unwrap();
        assert_eq!(payloads(free), ["user 2", "add 1", "add 2"]);
    }

    #[test]
    fn a_promoted_background_entry_goes_with_the_user_entries_in_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let adds = enqueue_background(&storage.state, &["add 1", "add 2", "add 3"]);
        enqueue(&storage.state, "user 1".into()).unwrap();
        enqueue_all_promoting(&storage.state, vec!["user 2".into()], vec![adds[1]]).unwrap();

        assert_eq!(background(&storage.state).unwrap(), [adds[0], adds[2]]);
        assert_eq!(
            drain(&storage.state),
            ["add 2", "user 1", "user 2", "add 1", "add 3"],
            "the add goes before the change that needs it, by its age"
        );
    }

    #[test]
    fn a_confirmation_hands_the_new_ids_to_later_entries_in_step_1() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let ids = enqueue_all(&storage.state, vec!["create".into(), "add new-1".into()]).unwrap();
        take(&storage.state);
        mark_confirmed_and_rewrite(
            &storage.state,
            ids[0],
            response("2026-12-09T10:00:00Z", "New"),
            vec![(ids[1], "add I_1".into())],
        )
        .unwrap();

        let (storage, _) = crash_and_reopen(storage, dir.path());

        assert_eq!(cached(&storage).unwrap().1, "New");
        assert_eq!(take(&storage.state), Some((ids[1], "add I_1".into())));
    }
}
