//! Comment writes (milestone 3): post, edit and delete the viewer's comments, optimistic like
//! every write (ADR-0005), through the same write queue and Sender.
//!
//! - **Post** (`addComment`). The UI shows the comment at once under the id it chose
//!   (`pending:…`); GitHub's answer replaces it with the real comment, so the next comments read
//!   brings it with the same `updated_at` and no event (ADR-0005). The post
//!   moves the issue's `updatedAt` too; the issues reader brings that, since writing the date
//!   alone could hide a change made to the issue on GitHub since the last read. A refusal takes
//!   it out of the list and puts its text back in the issue's comment draft.
//! - **Lost answer.** A post is not idempotent: GitHub has no idempotency key, and the same
//!   request sent twice makes two comments (api-proof.md › Issue writes). A post whose answer
//!   never came (`NoAnswer`, or a crash while sending) is `unknown`, and is never sent again
//!   blindly. Decided by the owner on 2026-12-11: it is looked up by exact text, a comment by
//!   the viewer on the same issue, created after the send, with the identical body. First in
//!   the cache (a read may have brought it), then in the issue's comments on GitHub, about
//!   [`FIRST_LOOKUP_MS`] after the send and again about [`SECOND_LOOKUP_MS`] after it. Found:
//!   confirmed. Not found twice: sent again, and the UI says so. While it is `unknown` it holds
//!   the entries queued after it (`write_queue::Next::Unknown`), so a resend never lands after a
//!   later comment.
//! - **Edit** (`updateIssueComment`) and **delete** (`deleteIssueComment`): only the viewer's
//!   own comments. Both are safe to send twice. An edit is compared with the cache first, like a
//!   field (architecture.md › Conflicts): GitHub's newer body wins. A delete GitHub answers with
//!   `NotFound` was done already; it leaves the cache, which no read would ever do.

use serde::{Deserialize, Serialize};

use super::{
    ActionError, Flow, Mutation, Outcome, Sending, Sent, after_write, backoff, classify,
    classify_idempotent, retry, spend, to_payload,
};
use crate::clock::Timestamp;
use crate::db::{DbError, Storage};
use crate::github::{CommentEdit, Github, GithubError, IssueCommentsQuery, NewComment};
use crate::local::{self, draft};
use crate::model::{Comment, RepoRef};
use crate::replica::write_queue::{self, EntryState, Response};
use crate::replica::{self, Changed};
use crate::sync::SyncError;
use crate::sync::budget::Budget;

/// What a post's id looks like until GitHub gives it one.
pub(crate) const LOCAL_PREFIX: &str = "pending:";

/// The first lookup of a post whose answer was lost, after the send: GitHub showed a timed-out
/// comment in the issue's list 2 s later (api-proof.md › Issue writes).
pub(crate) const FIRST_LOOKUP_MS: i64 = 5_000;
/// The second and last lookup, after the send, before it is sent again.
pub(crate) const SECOND_LOOKUP_MS: i64 = 30_000;
/// How many lookups find nothing before the post is sent again.
const LOOKUPS: u32 = 2;
/// "Created after the send" allows this much: GitHub stamps `createdAt` with its own clock, in
/// whole seconds, which may run behind this computer's.
pub(crate) const CLOCK_SLACK_MS: i64 = 60_000;

/// A post, as the write queue keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Post {
    /// The comment's id until GitHub answers, chosen by the UI (`pending:…`).
    pub(crate) local_id: String,
    pub(crate) issue_id: String,
    pub(crate) repo: RepoRef,
    pub(crate) issue_number: u64,
    pub(crate) body: String,
    /// The viewer, shown as the author while it is pending.
    pub(crate) author_login: String,
    pub(crate) author_avatar_url: String,
    /// When it was queued: the pending comment's date.
    pub(crate) queued_at: Timestamp,
    /// When it was first sent: the lookup looks for a comment created after it.
    #[serde(default)]
    pub(crate) sent_at: Option<Timestamp>,
    /// Lookups that found nothing since the last send.
    #[serde(default)]
    pub(crate) lookups: u32,
}

/// An edit of one of the viewer's comments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Edit {
    pub(crate) comment_id: String,
    pub(crate) repo: RepoRef,
    pub(crate) issue_number: u64,
    pub(crate) body: String,
    /// The body shown when the edit was made.
    pub(crate) base: String,
    /// The pull request, when the comment is one of its conversation comments (GitHub keeps
    /// those as issue comments, so the same call writes them; only the cache differs).
    #[serde(default)]
    pub(crate) pr_id: Option<String>,
}

/// A delete of one of the viewer's comments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Delete {
    pub(crate) comment_id: String,
    pub(crate) repo: RepoRef,
    pub(crate) issue_number: u64,
    /// The pull request, when the comment is one of its conversation comments.
    #[serde(default)]
    pub(crate) pr_id: Option<String>,
}

#[cfg(test)]
mod tests;

impl Mutation {
    /// The comment it writes: the post's id while pending, or the comment edited or deleted.
    pub(crate) fn comment_id(&self) -> Option<&str> {
        match self {
            Mutation::PostComment(p) => Some(&p.local_id),
            Mutation::EditComment(e) => Some(&e.comment_id),
            Mutation::DeleteComment(d) => Some(&d.comment_id),
            _ => None,
        }
    }
}

/// What the user can do to a comment: the part of [`super::Action`] this module proposes, so an action
/// of another domain never edits it.
pub(crate) enum CommentAction {
    Post {
        issue_id: String,
        local_id: String,
        body: String,
    },
    Edit {
        comment_id: String,
        body: String,
    },
    Delete {
        comment_id: String,
    },
}

/// Queues a comment action (ADR-0008 decision 1: no network) and says which comment now shows
/// something else. `now` dates a post.
pub(crate) fn propose(
    storage: &Storage,
    action: CommentAction,
    now: Timestamp,
) -> Result<Changed, ActionError> {
    let viewer = local::viewer_login(&storage.state)?.ok_or(ActionError::ViewerUnknown)?;
    // The queue first, then the cache: an entry settled in between shows up in the cache.
    let entries = write_queue::entries(&storage.state)?;
    let parsed = replica::overlay::parse(&entries);
    match action {
        CommentAction::Post {
            issue_id,
            local_id,
            body,
        } => {
            if !local_id.starts_with(LOCAL_PREFIX) || local_id.len() == LOCAL_PREFIX.len() {
                return Err(ActionError::BadLocalId(local_id));
            }
            if body.trim().is_empty() {
                return Err(ActionError::EmptyComment);
            }
            let (place, avatar) = storage.cache_reader.call(|c| {
                Ok((
                    replica::issue_place(c, &issue_id)?,
                    replica::avatar_of(c, &viewer)?,
                ))
            })?;
            let (repo, issue_number) = place.ok_or(ActionError::UnknownIssue(issue_id.clone()))?;
            // A new post replaces the refusal shown under the box; its text is in the draft.
            for (entry, mutation) in &parsed {
                if entry.state == EntryState::Rejected
                    && matches!(mutation, Mutation::PostComment(p) if p.issue_id == issue_id)
                {
                    write_queue::remove(&storage.state, entry.id)?;
                }
            }
            let payload = to_payload(&Mutation::PostComment(Post {
                local_id: local_id.clone(),
                issue_id: issue_id.clone(),
                repo,
                issue_number,
                body,
                author_login: viewer,
                author_avatar_url: avatar,
                queued_at: now,
                sent_at: None,
                lookups: 0,
            }))?;
            let key = draft::comment_key(&issue_id);
            write_queue::enqueue_and(&storage.state, payload, move |c| {
                draft::save_in(c, &key, "")
            })?;
            Ok(comments_changed(local_id, None))
        }
        CommentAction::Edit { comment_id, body } => {
            if body.trim().is_empty() {
                return Err(ActionError::EmptyComment);
            }
            let Some((comment, shown, pr_id)) =
                own_comment(storage, &parsed, &comment_id, &viewer)?
            else {
                return Ok(Changed::default());
            };
            if shown == body {
                return Ok(Changed::default());
            }
            forget_refusals_of(storage, &parsed, &comment_id)?;
            write_queue::enqueue(
                &storage.state,
                to_payload(&Mutation::EditComment(Edit {
                    comment_id: comment_id.clone(),
                    repo: comment.repo,
                    issue_number: comment.issue_number,
                    body,
                    base: shown,
                    pr_id: pr_id.clone(),
                }))?,
            )?;
            Ok(comments_changed(comment_id, pr_id))
        }
        CommentAction::Delete { comment_id } => {
            let Some((comment, _, pr_id)) = own_comment(storage, &parsed, &comment_id, &viewer)?
            else {
                return Ok(Changed::default());
            };
            forget_refusals_of(storage, &parsed, &comment_id)?;
            write_queue::enqueue(
                &storage.state,
                to_payload(&Mutation::DeleteComment(Delete {
                    comment_id: comment_id.clone(),
                    repo: comment.repo,
                    issue_number: comment.issue_number,
                    pr_id: pr_id.clone(),
                }))?,
            )?;
            Ok(comments_changed(comment_id, pr_id))
        }
    }
}

fn comments_changed(id: String, pr_id: Option<String>) -> Changed {
    match pr_id {
        Some(pr_id) => Changed {
            pull_requests: vec![pr_id],
            ..Changed::default()
        },
        None => Changed {
            comments: vec![id],
            ..Changed::default()
        },
    }
}

/// The viewer's comment `comment_id` and the body it shows now (with earlier edits still in
/// the queue), or `None` when a delete of it is already queued, and the pull request when it is
/// one of a PR's conversation comments. Errors when the cache does not have it (a post not
/// answered yet has no id GitHub knows) or someone else wrote it.
fn own_comment(
    storage: &Storage,
    parsed: &[(write_queue::Entry, Mutation)],
    comment_id: &str,
    viewer: &str,
) -> Result<Option<(Comment, String, Option<String>)>, ActionError> {
    let (comment, pr_id) = match storage
        .cache_reader
        .call(|c| replica::read_comment(c, comment_id))?
    {
        Some(comment) => (comment, None),
        None => {
            let pr_comment = replica::prs::read_pr_comment(&storage.cache_reader, comment_id)?
                .ok_or_else(|| ActionError::UnknownComment(comment_id.to_string()))?;
            let pr_id = pr_comment.pr_id.clone();
            (
                Comment {
                    node_id: pr_comment.node_id,
                    database_id: pr_comment.database_id,
                    repo: pr_comment.repo,
                    issue_number: pr_comment.pr_number,
                    author_login: pr_comment.author_login,
                    author_avatar_url: pr_comment.author_avatar_url,
                    body: pr_comment.body,
                    created_at: pr_comment.created_at,
                    updated_at: pr_comment.updated_at,
                },
                Some(pr_id),
            )
        }
    };
    if comment.author_login != viewer {
        return Err(ActionError::NotYourComment);
    }
    let mut shown = comment.body.clone();
    for (entry, mutation) in parsed {
        if entry.state == EntryState::Rejected || mutation.comment_id() != Some(comment_id) {
            continue;
        }
        match mutation {
            Mutation::EditComment(edit) => shown.clone_from(&edit.body),
            Mutation::DeleteComment(_) => return Ok(None),
            _ => {}
        }
    }
    Ok(Some((comment, shown, pr_id)))
}

/// A new change to a comment replaces the refusal shown on it.
fn forget_refusals_of(
    storage: &Storage,
    parsed: &[(write_queue::Entry, Mutation)],
    comment_id: &str,
) -> Result<(), DbError> {
    for (entry, mutation) in parsed {
        if entry.state == EntryState::Rejected && mutation.comment_id() == Some(comment_id) {
            write_queue::remove(&storage.state, entry.id)?;
        }
    }
    Ok(())
}

/// Sends a post. Its first send time is kept before the call, so a lookup after a crash knows
/// where to look from.
pub(crate) async fn post(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mut post: Post,
) -> Result<Flow, DbError> {
    sent.changed.comments.push(post.local_id.clone());
    if post.sent_at.is_none() {
        post.sent_at = Some(entry.now);
        write_queue::set_payload(
            &storage.state,
            entry.id,
            to_payload(&Mutation::PostComment(post.clone()))?,
        )?;
    }
    let answer = github
        .add_comment(NewComment {
            issue_id: post.issue_id.clone(),
            repo: post.repo.clone(),
            issue_number: post.issue_number,
            body: post.body.clone(),
        })
        .await;
    after_write(github, budget, entry.now, sent);
    match answer {
        Ok(posted) => {
            spend(budget, entry.now, sent, posted.usage);
            confirm(
                storage,
                sent,
                entry,
                Response::CommentPosted {
                    local_id: post.local_id,
                    comment: posted.value.comment,
                },
            )
        }
        Err(GithubError::NoAnswer(message)) => {
            let error = GithubError::NoAnswer(message);
            let first = Timestamp(entry.now.0 + FIRST_LOOKUP_MS);
            write_queue::mark_unknown(
                &storage.state,
                entry.id,
                entry.attempts,
                error.to_string(),
                first,
            )?;
            sent.next_wake = Some(first);
            sent.failed.push(SyncError::Github(error));
            Ok(Flow::Stop)
        }
        Err(error) => match classify(&error, entry.now, entry.attempts) {
            Outcome::Rejected(reason) => {
                reject_post(storage, entry, &post, reason)?;
                Ok(Flow::Next)
            }
            Outcome::Retry {
                not_before,
                attempts,
            } => retry(storage, sent, entry, error, not_before, attempts),
        },
    }
}

/// Looks for a post whose answer was lost: in the cache, then on GitHub. Found, it is confirmed
/// with what was found; not found after [`LOOKUPS`] tries, it is sent again.
pub(crate) async fn look_up(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mut post: Post,
) -> Result<Flow, DbError> {
    sent.changed.comments.push(post.local_id.clone());
    let sent_at = post.sent_at.unwrap_or(post.queued_at);
    let since = lookup_since(&post);
    if let Some(found) = found_in_cache(storage, &post)? {
        return confirm_found(storage, sent, entry, post, found);
    }
    let answer = github
        .list_comments_of_issue(IssueCommentsQuery {
            repo: post.repo.clone(),
            issue_number: post.issue_number,
            since: Some(since.clone()),
        })
        .await;
    let listed = match answer {
        Ok(listed) => {
            spend(budget, entry.now, sent, listed.usage);
            listed.value
        }
        // The issue is gone, or the token cannot see it: the post cannot be there either.
        Err(GithubError::NotFound(what)) => {
            reject_post(
                storage,
                entry,
                &post,
                GithubError::NotFound(what).to_string(),
            )?;
            return Ok(Flow::Next);
        }
        // Anything else says nothing about the post: still `unknown`, looked up again later,
        // never sent meanwhile.
        Err(error) => {
            let (not_before, attempts) = match classify(&error, entry.now, entry.attempts) {
                Outcome::Retry {
                    not_before,
                    attempts,
                } => (not_before, attempts),
                Outcome::Rejected(_) => {
                    let attempts = entry.attempts.saturating_add(1);
                    (Timestamp(entry.now.0 + backoff(attempts)), attempts)
                }
            };
            write_queue::mark_unknown(
                &storage.state,
                entry.id,
                attempts,
                error.to_string(),
                not_before,
            )?;
            sent.next_wake = Some(not_before);
            sent.failed.push(SyncError::Github(error));
            return Ok(Flow::Stop);
        }
    };
    let found = listed.into_iter().find(|c| {
        c.author_login == post.author_login && c.body == post.body && c.created_at >= since
    });
    if let Some(found) = found {
        return confirm_found(storage, sent, entry, post, found);
    }
    post.lookups += 1;
    if post.lookups < LOOKUPS {
        let again = Timestamp(sent_at.0 + SECOND_LOOKUP_MS).max(Timestamp(entry.now.0 + 1_000));
        write_queue::set_payload(
            &storage.state,
            entry.id,
            to_payload(&Mutation::PostComment(post))?,
        )?;
        write_queue::mark_unknown(
            &storage.state,
            entry.id,
            0,
            "GitHub's answer never arrived; looking for the comment on GitHub".into(),
            again,
        )?;
        sent.next_wake = Some(again);
        return Ok(Flow::Stop);
    }
    // Not on GitHub: sent again, once per lost answer, and the UI says so. The new send has a
    // time of its own to look from, should its answer be lost too.
    post.lookups = 0;
    post.sent_at = None;
    write_queue::set_payload(
        &storage.state,
        entry.id,
        to_payload(&Mutation::PostComment(post))?,
    )?;
    write_queue::retry_later(
        &storage.state,
        entry.id,
        0,
        "GitHub's answer never arrived and the comment is not on GitHub; sending it again".into(),
        entry.now,
    )?;
    Ok(Flow::Next)
}

/// The lookup's lower bound: the first send, or the queue time, minus [`CLOCK_SLACK_MS`].
fn lookup_since(post: &Post) -> String {
    Timestamp(post.sent_at.unwrap_or(post.queued_at).0 - CLOCK_SLACK_MS).to_iso()
}

/// The comment a lost post made, if a read already brought it: the viewer's, on the same issue,
/// with the identical body, created after the send (with [`CLOCK_SLACK_MS`]).
fn found_in_cache(storage: &Storage, post: &Post) -> Result<Option<Comment>, DbError> {
    let since = lookup_since(post);
    let found = storage.cache_reader.call(|c| {
        replica::find_posted(
            c,
            &post.repo,
            post.issue_number,
            &post.author_login,
            &post.body,
            &since,
        )
    })?;
    Ok(found.into_iter().next())
}

/// After a comments read: every lost post (`unknown`) that the read brought is settled at once
/// as found, by the lookup's rule, so the comment never shows twice (the pending one and
/// GitHub's) until its lookup is due. Returns what changed; settling one lets the entries behind
/// it go at the next send.
pub(crate) fn settle_read(storage: &Storage) -> Result<Changed, DbError> {
    let mut changed = Changed::default();
    for entry in write_queue::entries(&storage.state)? {
        if entry.state != EntryState::Unknown {
            continue;
        }
        let Some(Mutation::PostComment(post)) = Mutation::parse(&entry.payload) else {
            continue;
        };
        let Some(found) = found_in_cache(storage, &post)? else {
            continue;
        };
        let response = Response::CommentPosted {
            local_id: post.local_id,
            comment: found,
        };
        changed.extend(response.changed());
        write_queue::confirm(storage, entry.id, response)?;
    }
    Ok(changed)
}

fn confirm_found(
    storage: &Storage,
    sent: &mut Sent,
    entry: Sending,
    post: Post,
    found: Comment,
) -> Result<Flow, DbError> {
    confirm(
        storage,
        sent,
        entry,
        Response::CommentPosted {
            local_id: post.local_id,
            comment: found,
        },
    )
}

fn confirm(
    storage: &Storage,
    sent: &mut Sent,
    entry: Sending,
    response: Response,
) -> Result<Flow, DbError> {
    sent.changed.extend(response.changed());
    write_queue::confirm(storage, entry.id, response)?;
    Ok(Flow::Next)
}

/// GitHub refused a post: it leaves the list, and its text goes back to the issue's comment
/// draft in the same transaction, so it is never lost.
fn reject_post(
    storage: &Storage,
    entry: Sending,
    post: &Post,
    reason: String,
) -> Result<(), DbError> {
    let key = draft::comment_key(&post.issue_id);
    let body = post.body.clone();
    write_queue::reject_and(&storage.state, entry.id, reason, move |c| {
        draft::restore_in(c, &key, &body)
    })
}

/// Tells the UI which comment, or which pull request for one of its comments, a send touches.
fn touched(sent: &mut Sent, comment_id: &str, pr_id: Option<&str>) {
    match pr_id {
        Some(pr_id) => sent.changed.pull_requests.push(pr_id.to_string()),
        None => sent.changed.comments.push(comment_id.to_string()),
    }
}

/// Sends an edit, unless the cache already says how it ends (architecture.md › Conflicts).
pub(crate) async fn edit(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    edit: Edit,
) -> Result<Flow, DbError> {
    touched(sent, &edit.comment_id, edit.pr_id.as_deref());
    let remote = match &edit.pr_id {
        Some(_) => {
            replica::prs::read_pr_comment(&storage.cache_reader, &edit.comment_id)?.map(|c| c.body)
        }
        None => storage
            .cache_reader
            .call(|c| replica::read_comment(c, &edit.comment_id))?
            .map(|c| c.body),
    };
    if let Some(remote) = remote {
        if remote == edit.body {
            write_queue::remove(&storage.state, entry.id)?;
            return Ok(Flow::Next);
        }
        if remote != edit.base {
            reject_edit(
                storage,
                entry,
                &edit,
                "The comment was edited on GitHub first".into(),
            )?;
            return Ok(Flow::Next);
        }
    }
    let answer = github
        .update_comment(CommentEdit {
            comment_id: edit.comment_id.clone(),
            repo: edit.repo.clone(),
            issue_number: edit.issue_number,
            body: edit.body.clone(),
        })
        .await;
    after_write(github, budget, entry.now, sent);
    match answer {
        Ok(edited) => {
            spend(budget, entry.now, sent, edited.usage);
            let response = match &edit.pr_id {
                Some(pr_id) => Response::PrCommentEdited {
                    edited_pr_comment: crate::prs::PrComment {
                        node_id: edited.value.node_id,
                        database_id: edited.value.database_id,
                        pr_id: pr_id.clone(),
                        repo: edited.value.repo,
                        pr_number: edited.value.issue_number,
                        author_login: edited.value.author_login,
                        author_avatar_url: edited.value.author_avatar_url,
                        body: edited.value.body,
                        created_at: edited.value.created_at,
                        updated_at: edited.value.updated_at,
                        write: None,
                    },
                },
                None => Response::CommentEdited {
                    edited_comment: edited.value,
                },
            };
            let flow = confirm(storage, sent, entry, response)?;
            // An earlier refusal of this comment no longer explains what it shows.
            for older in write_queue::entries(&storage.state)? {
                let same = Mutation::parse(&older.payload)
                    .is_some_and(|m| m.comment_id() == Some(edit.comment_id.as_str()));
                if older.id.0 < entry.id.0 && older.state == EntryState::Rejected && same {
                    write_queue::remove(&storage.state, older.id)?;
                }
            }
            Ok(flow)
        }
        Err(GithubError::NotFound(_)) => {
            reject_edit(
                storage,
                entry,
                &edit,
                "The comment was deleted on GitHub".into(),
            )?;
            Ok(Flow::Next)
        }
        Err(error) => match classify_idempotent(&error, entry.now, entry.attempts) {
            Outcome::Rejected(reason) => {
                reject_edit(storage, entry, &edit, reason)?;
                Ok(Flow::Next)
            }
            Outcome::Retry {
                not_before,
                attempts,
            } => retry(storage, sent, entry, error, not_before, attempts),
        },
    }
}

/// Rejects an edit. Later edits of the same comment made on top of it take its base, as for a
/// field (architecture.md › Conflicts), so they are not refused for a body GitHub never had.
fn reject_edit(
    storage: &Storage,
    entry: Sending,
    edit: &Edit,
    reason: String,
) -> Result<(), DbError> {
    let mut rewrites = Vec::new();
    for later in write_queue::entries(&storage.state)? {
        if later.id.0 <= entry.id.0 || later.state == EntryState::Rejected {
            continue;
        }
        if let Some(Mutation::EditComment(mut next)) = Mutation::parse(&later.payload)
            && next.comment_id == edit.comment_id
            && next.base == edit.body
        {
            next.base.clone_from(&edit.base);
            rewrites.push((later.id, to_payload(&Mutation::EditComment(next))?));
        }
    }
    write_queue::reject_and_rewrite(&storage.state, entry.id, reason, rewrites)
}

/// Sends a delete. GitHub's `NotFound` means it is gone already: confirmed.
pub(crate) async fn delete(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    delete: Delete,
) -> Result<Flow, DbError> {
    touched(sent, &delete.comment_id, delete.pr_id.as_deref());
    let answer = github.delete_comment(delete.comment_id.clone()).await;
    after_write(github, budget, entry.now, sent);
    let gone = match &delete.pr_id {
        Some(pr_id) => Response::PrCommentDeleted {
            deleted_pr_comment: delete.comment_id.clone(),
            deleted_from_pr: pr_id.clone(),
        },
        None => Response::CommentDeleted {
            deleted_comment: delete.comment_id.clone(),
        },
    };
    match answer {
        Ok(done) => {
            spend(budget, entry.now, sent, done.usage);
            confirm(storage, sent, entry, gone)
        }
        Err(GithubError::NotFound(_)) => confirm(storage, sent, entry, gone),
        Err(error) => match classify_idempotent(&error, entry.now, entry.attempts) {
            Outcome::Rejected(reason) => {
                write_queue::reject(&storage.state, entry.id, reason)?;
                Ok(Flow::Next)
            }
            Outcome::Retry {
                not_before,
                attempts,
            } => retry(storage, sent, entry, error, not_before, attempts),
        },
    }
}
