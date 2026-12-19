//! Deleting an issue for good (`deleteIssue`), optimistic like every write (ADR-0005), through
//! the same write queue and Sender.
//!
//! The issue leaves every list at once: the overlay hides it while its delete is unsettled.
//! GitHub's confirmation takes it out of the cache, with its comments and links, since no read
//! would ever do that (GitHub's lists say nothing of deleted issues). A refusal (only a
//! repository admin may delete an issue) brings it back with GitHub's reason. A delete is safe
//! to send twice: GitHub's `NotFound` means it was done already.
//!
//! The issues linked to it (its parent, its sub-issues, what it blocks and what blocks it) are
//! told at every step, so none of them lists it once it is gone, or misses it when it comes
//! back: the overlay drops it from their links while the delete is pending.

use serde::{Deserialize, Serialize};

use super::{
    ActionError, Flow, Mutation, Outcome, Sending, Sent, after_write, classify_idempotent,
    forget_refusals_of, retry, shown_issue, spend, to_payload,
};
use crate::db::{DbError, Storage};
use crate::github::{Github, GithubError};
use crate::model::RepoRef;
use crate::replica::write_queue::{self, EntryState, Response};
use crate::replica::{self, Changed};
use crate::sync::budget::Budget;

/// A delete of an issue, as the write queue keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DeleteIssue {
    pub(crate) issue_id: String,
    pub(crate) repo: RepoRef,
    pub(crate) number: u64,
}

/// Queues the delete of an issue GitHub has (ADR-0008 decision 1: no network). A delete of it
/// already queued: nothing more is.
pub(crate) fn propose(storage: &Storage, issue_id: &str) -> Result<Changed, ActionError> {
    let (issue, parsed) = shown_issue(storage, issue_id)?;
    let queued = parsed.iter().any(|(entry, mutation)| {
        entry.state != EntryState::Rejected
            && matches!(mutation, Mutation::DeleteIssue(d) if d.issue_id == issue.node_id)
    });
    if queued {
        return Ok(Changed::default());
    }
    forget_refusals_of(storage, &parsed, &issue.node_id)?;
    write_queue::enqueue(
        &storage.state,
        to_payload(&Mutation::DeleteIssue(DeleteIssue {
            issue_id: issue.node_id.clone(),
            repo: issue.repo.clone(),
            number: issue.number,
        }))?,
    )?;
    let links = linked(storage, &issue.node_id)?;
    Ok(Changed {
        issues: vec![issue.node_id],
        links,
        ..Changed::default()
    })
}

/// The issues whose links show `issue_id`, as the cache has them.
fn linked(storage: &Storage, issue_id: &str) -> Result<Vec<String>, DbError> {
    storage
        .cache_reader
        .call(|c| replica::linked_issues(c, issue_id))
}

/// Sends a delete. GitHub's `NotFound` means it is gone already: confirmed.
pub(crate) async fn send(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    delete: DeleteIssue,
) -> Result<Flow, DbError> {
    sent.changed.issues.push(delete.issue_id.clone());
    // Read before the confirmation takes the links out of the cache.
    sent.changed
        .links
        .extend(linked(storage, &delete.issue_id)?);
    let answer = github.delete_issue(delete.issue_id.clone()).await;
    after_write(github, budget, entry.now, sent);
    let gone = Response::IssueDeleted {
        deleted_issue: delete.issue_id.clone(),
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

#[cfg(test)]
mod tests;
