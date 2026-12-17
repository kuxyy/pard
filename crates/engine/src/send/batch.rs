//! Batches consecutive Project item mutations (`AddToProject` and `SetItemOption`) into one
//! aliased GraphQL request (api-proof.md › Aliased mutations).
//!
//! Each batch:
//! - holds at most [`MAX_BATCH_SIZE`] entries (20: ~2.4 s measured, safely below GitHub's ~36-alias
//!   `RESOURCE_LIMITS_EXCEEDED` ceiling);
//! - includes only entries right behind the first in the queue's order (priority, then age), whose
//!   temporary ids are already resolved, that are due now, and that do not touch the same
//!   `(item_id, field_id)` or `(project_id, issue_id)` twice; background entries join only while
//!   their share of writes is free (`Budget::background_write_held_until`);
//! - costs 1 primary GraphQL point and 1 content-generating write in the Budget;
//! - settles every entry independently from its own alias's answer, preserving queue order.

use std::collections::BTreeSet;

use super::planning;
use super::{
    Flow, Mutation, Outcome, Sending, Sent, after_write, call, classify_idempotent, confirm_answer,
    reject, retry, settled_without_sending, spend,
};
use crate::clock::Timestamp;
use crate::db::{DbError, Storage};
use crate::github::{
    BatchIssueMutation, BatchItemMutation, Github, IssueAssigneeChange, IssueLabelChange,
    ItemFieldChange, ProjectAdd,
};
use crate::model::NEW_ISSUE_PREFIX;
use crate::replica::write_queue::{self, Response};
use crate::sync::SyncError;
use crate::sync::budget::Budget;

/// Maximum aliased mutations per GraphQL request. Proven in `docs/api-proof.md` › Aliased
/// mutations: 20 completes in ~2.4 s (5/5 runs), while 50 hits `RESOURCE_LIMITS_EXCEEDED` around
/// alias 36.
pub(crate) const MAX_BATCH_SIZE: usize = 20;

/// True when `mutation` can travel in an aliased Project item batch: `AddToProject` or
/// `SetItemOption` with no unresolved temporary id.
pub(super) fn is_batchable(mutation: &Mutation) -> bool {
    // An entry naming a Project created in pard and not confirmed goes alone (`send_one`).
    if mutation
        .project_id()
        .is_some_and(super::projects::is_temporary)
    {
        return false;
    }
    match mutation {
        Mutation::AddToProject { issue_id, .. } => !issue_id.starts_with(NEW_ISSUE_PREFIX),
        Mutation::SetItemOption { item_id, .. } => !item_id.starts_with(NEW_ISSUE_PREFIX),
        _ => false,
    }
}

/// Deduplication key within a single batch: two changes to the same `(item_id, field_id)` or two
/// adds of the same `(project_id, issue_id)` must not travel together because the second depends
/// on the first's outcome and base value.
fn target_key(mutation: &Mutation) -> Option<(String, String)> {
    match mutation {
        Mutation::AddToProject {
            project_id,
            issue_id,
            ..
        } => Some((project_id.clone(), issue_id.clone())),
        Mutation::SetItemOption {
            item_id, field_id, ..
        } => Some((item_id.clone(), field_id.clone())),
        _ => None,
    }
}

fn to_batch_op(mutation: &Mutation) -> Option<BatchItemMutation> {
    match mutation {
        Mutation::AddToProject {
            project_id,
            issue_id,
            ..
        } => Some(BatchItemMutation::Add(ProjectAdd {
            project_id: project_id.clone(),
            content_id: issue_id.clone(),
        })),
        Mutation::SetItemOption {
            project_id,
            item_id,
            field_id,
            target,
            ..
        } => Some(BatchItemMutation::SetField(ItemFieldChange {
            project_id: project_id.clone(),
            item_id: item_id.clone(),
            field_id: field_id.clone(),
            option_id: target.as_ref().map(|t| t.id.clone()),
        })),
        _ => None,
    }
}

/// Sends `first` together with up to `MAX_BATCH_SIZE - 1` consecutive due batchable entries right
/// behind it. If only one entry needs to hit GitHub, sends it through the single-mutation call.
pub(super) async fn send_batch(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    first_entry: Sending,
    first_mutation: Mutation,
) -> Result<Flow, DbError> {
    let now = first_entry.now;
    sent.changed.extend(first_mutation.changed());
    if settled_without_sending(storage, first_entry.id, &first_mutation, sent)? {
        return Ok(Flow::Next);
    }

    let mut seen = BTreeSet::new();
    if let Some(key) = target_key(&first_mutation) {
        seen.insert(key);
    }

    // Background entries join only while their share of writes is not spent.
    let background = budget.background_write_held_until(now).is_none();
    let follow_ups = write_queue::take_consecutive(
        &storage.state,
        first_entry.id,
        now,
        MAX_BATCH_SIZE - 1,
        background,
        move |payload| {
            let Some(m) = Mutation::parse(payload) else {
                return false;
            };
            if !is_batchable(&m) {
                return false;
            }
            let Some(key) = target_key(&m) else {
                return false;
            };
            seen.insert(key)
        },
    )?;

    let mut ready = vec![(first_entry, first_mutation)];
    for taken in follow_ups {
        let Some(mutation) = Mutation::parse(&taken.payload) else {
            write_queue::reject(
                &storage.state,
                taken.id,
                "pard cannot read this change".into(),
            )?;
            continue;
        };
        sent.changed.extend(mutation.changed());
        if settled_without_sending(storage, taken.id, &mutation, sent)? {
            continue;
        }
        ready.push((
            Sending {
                id: taken.id,
                attempts: taken.attempts,
                now,
            },
            mutation,
        ));
    }

    if ready.len() == 1 {
        let Some((entry, mutation)) = ready.into_iter().next() else {
            return Ok(Flow::Next);
        };
        return send_single(github, storage, budget, sent, entry, mutation).await;
    }

    let ops: Vec<BatchItemMutation> = ready.iter().filter_map(|(_, m)| to_batch_op(m)).collect();
    let answer = github.batch_project_item_writes(ops).await;
    after_write(github, budget, now, sent);

    match answer {
        Ok(metered) => {
            spend(budget, now, sent, metered.usage);
            let mut any_retried = false;
            for ((entry, mutation), outcome) in ready.into_iter().zip(metered.value) {
                match outcome {
                    Ok(item) => {
                        confirm_answer(
                            storage,
                            entry.id,
                            &mutation,
                            Response::ProjectItem(item),
                            sent,
                        )?;
                    }
                    Err(error) => match classify_idempotent(&error, now, entry.attempts) {
                        Outcome::Rejected(reason) => {
                            reject(storage, entry.id, &mutation, reason)?;
                        }
                        Outcome::Retry {
                            not_before,
                            attempts,
                        } => {
                            write_queue::retry_later(
                                &storage.state,
                                entry.id,
                                attempts,
                                error.to_string(),
                                not_before,
                            )?;
                            update_next_wake(sent, not_before);
                            sent.failed.push(SyncError::Github(error));
                            any_retried = true;
                        }
                    },
                }
            }
            Ok(if any_retried { Flow::Stop } else { Flow::Next })
        }
        Err(error) => {
            let mut any_retried = false;
            let mut recorded_failure = false;
            for (entry, mutation) in ready {
                match classify_idempotent(&error, now, entry.attempts) {
                    Outcome::Rejected(reason) => {
                        reject(storage, entry.id, &mutation, reason)?;
                    }
                    Outcome::Retry {
                        not_before,
                        attempts,
                    } => {
                        write_queue::retry_later(
                            &storage.state,
                            entry.id,
                            attempts,
                            error.to_string(),
                            not_before,
                        )?;
                        update_next_wake(sent, not_before);
                        if !recorded_failure {
                            sent.failed.push(SyncError::Github(error.clone()));
                            recorded_failure = true;
                        }
                        any_retried = true;
                    }
                }
            }
            Ok(if any_retried { Flow::Stop } else { Flow::Next })
        }
    }
}

/// True when `mutation` can travel in an aliased issue batch: label or assignee add/remove on an
/// issue that already exists on GitHub.
pub(super) fn is_issue_batchable(mutation: &Mutation) -> bool {
    match mutation {
        Mutation::AddIssueLabels { issue_id, .. }
        | Mutation::SetIssuePlanning(planning::Write { issue_id, .. })
        | Mutation::RemoveIssueLabels { issue_id, .. }
        | Mutation::AddIssueAssignees { issue_id, .. }
        | Mutation::RemoveIssueAssignees { issue_id, .. } => {
            !issue_id.starts_with(NEW_ISSUE_PREFIX)
        }
        _ => false,
    }
}

fn to_issue_batch_op(mutation: &Mutation) -> Option<BatchIssueMutation> {
    match mutation {
        Mutation::SetIssuePlanning(write) => Some(BatchIssueMutation::SetPlanning(write.change())),
        Mutation::AddIssueLabels {
            issue_id,
            repo,
            labels,
        } => Some(BatchIssueMutation::AddLabels(IssueLabelChange {
            issue_id: issue_id.clone(),
            repo: repo.clone(),
            labels: labels.iter().map(|l| l.name.clone()).collect(),
        })),
        Mutation::RemoveIssueLabels {
            issue_id,
            repo,
            labels,
        } => Some(BatchIssueMutation::RemoveLabels(IssueLabelChange {
            issue_id: issue_id.clone(),
            repo: repo.clone(),
            labels: labels.clone(),
        })),
        Mutation::AddIssueAssignees {
            issue_id,
            repo,
            assignees,
        } => Some(BatchIssueMutation::AddAssignees(IssueAssigneeChange {
            issue_id: issue_id.clone(),
            repo: repo.clone(),
            assignees: assignees.iter().map(|a| a.login.clone()).collect(),
        })),
        Mutation::RemoveIssueAssignees {
            issue_id,
            repo,
            assignees,
        } => Some(BatchIssueMutation::RemoveAssignees(IssueAssigneeChange {
            issue_id: issue_id.clone(),
            repo: repo.clone(),
            assignees: assignees.clone(),
        })),
        _ => None,
    }
}

/// Sends `first` together with up to `MAX_BATCH_SIZE - 1` consecutive due issue label/assignee
/// entries right behind it, at most one mutation per issue per batch so add/remove order on the
/// same issue is preserved.
pub(super) async fn send_issue_batch(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    first_entry: Sending,
    first_mutation: Mutation,
) -> Result<Flow, DbError> {
    let now = first_entry.now;
    sent.changed.extend(first_mutation.changed());
    if settled_without_sending(storage, first_entry.id, &first_mutation, sent)? {
        return Ok(Flow::Next);
    }

    let mut seen = BTreeSet::new();
    if let Some(issue_id) = first_mutation.issue_id() {
        seen.insert(issue_id.to_string());
    }

    let background = budget.background_write_held_until(now).is_none();
    let follow_ups = write_queue::take_consecutive(
        &storage.state,
        first_entry.id,
        now,
        MAX_BATCH_SIZE - 1,
        background,
        move |payload| {
            let Some(m) = Mutation::parse(payload) else {
                return false;
            };
            if !is_issue_batchable(&m) {
                return false;
            }
            let Some(issue_id) = m.issue_id() else {
                return false;
            };
            seen.insert(issue_id.to_string())
        },
    )?;

    let mut ready = vec![(first_entry, first_mutation)];
    for taken in follow_ups {
        let Some(mutation) = Mutation::parse(&taken.payload) else {
            write_queue::reject(
                &storage.state,
                taken.id,
                "pard cannot read this change".into(),
            )?;
            continue;
        };
        sent.changed.extend(mutation.changed());
        if settled_without_sending(storage, taken.id, &mutation, sent)? {
            continue;
        }
        ready.push((
            Sending {
                id: taken.id,
                attempts: taken.attempts,
                now,
            },
            mutation,
        ));
    }

    if ready.len() == 1 {
        let Some((entry, mutation)) = ready.into_iter().next() else {
            return Ok(Flow::Next);
        };
        return send_single(github, storage, budget, sent, entry, mutation).await;
    }

    let ops: Vec<BatchIssueMutation> = ready
        .iter()
        .filter_map(|(_, m)| to_issue_batch_op(m))
        .collect();
    let answer = github.batch_issue_writes(ops).await;
    after_write(github, budget, now, sent);

    match answer {
        Ok(metered) => {
            spend(budget, now, sent, metered.usage);
            let mut any_retried = false;
            for ((entry, mutation), outcome) in ready.into_iter().zip(metered.value) {
                match outcome {
                    Ok(issue) => {
                        confirm_answer(storage, entry.id, &mutation, Response::Issue(issue), sent)?;
                    }
                    Err(error) => match classify_idempotent(&error, now, entry.attempts) {
                        Outcome::Rejected(reason) => {
                            reject(storage, entry.id, &mutation, reason)?;
                        }
                        Outcome::Retry {
                            not_before,
                            attempts,
                        } => {
                            write_queue::retry_later(
                                &storage.state,
                                entry.id,
                                attempts,
                                error.to_string(),
                                not_before,
                            )?;
                            update_next_wake(sent, not_before);
                            sent.failed.push(SyncError::Github(error));
                            any_retried = true;
                        }
                    },
                }
            }
            Ok(if any_retried { Flow::Stop } else { Flow::Next })
        }
        Err(error) => {
            let mut any_retried = false;
            let mut recorded_failure = false;
            for (entry, mutation) in ready {
                match classify_idempotent(&error, now, entry.attempts) {
                    Outcome::Rejected(reason) => {
                        reject(storage, entry.id, &mutation, reason)?;
                    }
                    Outcome::Retry {
                        not_before,
                        attempts,
                    } => {
                        write_queue::retry_later(
                            &storage.state,
                            entry.id,
                            attempts,
                            error.to_string(),
                            not_before,
                        )?;
                        update_next_wake(sent, not_before);
                        if !recorded_failure {
                            sent.failed.push(SyncError::Github(error.clone()));
                            recorded_failure = true;
                        }
                        any_retried = true;
                    }
                }
            }
            Ok(if any_retried { Flow::Stop } else { Flow::Next })
        }
    }
}

async fn send_single(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mutation: Mutation,
) -> Result<Flow, DbError> {
    let Sending { id, attempts, now } = entry;
    let answer = call(github, &mutation).await;
    after_write(github, budget, now, sent);
    let error = match answer {
        Ok(answer) => {
            spend(budget, now, sent, answer.usage());
            confirm_answer(storage, id, &mutation, answer.into_response(), sent)?;
            return Ok(Flow::Next);
        }
        Err(error) => error,
    };
    match classify_idempotent(&error, now, attempts) {
        Outcome::Rejected(reason) => {
            reject(storage, id, &mutation, reason)?;
            Ok(Flow::Next)
        }
        Outcome::Retry {
            not_before,
            attempts,
        } => retry(storage, sent, entry, error, not_before, attempts),
    }
}

fn update_next_wake(sent: &mut Sent, not_before: Timestamp) {
    sent.next_wake = Some(
        sent.next_wake
            .map_or(not_before, |wake| wake.min(not_before)),
    );
}

#[cfg(test)]
mod tests;
