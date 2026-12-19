//! The overlay (ADR-0008 decision 2): the visible value is the remote value in `cache.db` with
//! the pending mutations of the write queue applied in order. Nothing optimistic is written to
//! the cache, so a rollback only takes an entry out of the overlay.
//!
//! It covers issues (title, body, state, planning) and what a create adds before GitHub confirms
//! it: the new issue, with a temporary `node_id` and number 0.

use std::collections::HashMap;

use super::write_queue::{Entry, EntryState};
use crate::model::{Issue, IssuePlanning, IssueState, ItemWrite};
use crate::send::Mutation;

/// The entries whose payload pard can read, oldest first, with their mutation.
pub(crate) fn parse(entries: &[Entry]) -> Vec<(Entry, Mutation)> {
    entries
        .iter()
        .filter_map(|e| Some((e.clone(), Mutation::parse(&e.payload)?)))
        .collect()
}

/// Where the changes made to one object stand: retrying, with the error of the oldest unsettled
/// entry whose send failed (the one holding the object, whatever was queued after it, and a rate
/// limit on the first send too), else pending, else the last refusal when nothing is pending.
pub(crate) fn write_of<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Option<ItemWrite> {
    let mut pending = false;
    let mut failing: Option<&String> = None;
    let mut rejected = None;
    for entry in entries {
        match entry.state {
            EntryState::Rejected => rejected = Some(entry),
            _ => {
                pending = true;
                // `retry_later` and `look_up_later` set the error; nothing else does for an
                // unsettled entry.
                failing = failing.or(entry.error.as_ref());
            }
        }
    }
    match (pending, failing, rejected) {
        (true, Some(error), _) => Some(ItemWrite::Retrying {
            error: error.clone(),
        }),
        (true, None, _) => Some(ItemWrite::Pending),
        (false, _, Some(entry)) => Some(ItemWrite::Rejected {
            reason: entry.error.clone().unwrap_or_default(),
        }),
        (false, _, None) => None,
    }
}

/// Shown on top of the cache: every entry GitHub did not refuse. A `confirmed` one is still
/// applied until it leaves the queue, so its value never flickers back between steps 1 and 2.
fn unsettled(entry: &Entry) -> bool {
    entry.state != EntryState::Rejected
}

/// Issues created in pard that GitHub has not confirmed: unsettled ones, and refused ones so the
/// UI can say why, and the text typed is not lost, until they are made again or discarded.
pub(crate) fn created_issues(parsed: &[(Entry, Mutation)]) -> Vec<Issue> {
    parsed
        .iter()
        .filter(|(entry, _)| entry.state != EntryState::Confirmed)
        .filter_map(|(_, mutation)| match mutation {
            Mutation::CreateIssue {
                issue_id,
                repo,
                title,
                body,
                picks,
                ..
            } => {
                let mut issue = Issue {
                    node_id: issue_id.clone(),
                    repo: repo.clone(),
                    number: 0,
                    title: title.clone(),
                    body: body.clone(),
                    state: IssueState::Open,
                    labels: vec![],
                    assignees: vec![],
                    updated_at: String::new(),
                    planning: IssuePlanning::default(),
                    sub_issues: vec![],
                    blocked_by: vec![],
                    write: None,
                };
                picks.apply_to(&mut issue);
                Some(issue)
            }
            _ => None,
        })
        .collect()
}

/// Applies every unsettled title, body and state change to the issues it changes, and says where
/// each issue's changes stand, its create included.
pub(crate) fn apply_issues(issues: &mut [Issue], parsed: &[(Entry, Mutation)]) {
    if parsed.is_empty() {
        return;
    }
    let mut by_issue: HashMap<&str, Vec<&(Entry, Mutation)>> = HashMap::new();
    for pair in parsed {
        if let Some(issue) = pair.1.issue_id() {
            by_issue.entry(issue).or_default().push(pair);
        }
    }
    for issue in issues {
        let Some(entries) = by_issue.get(issue.node_id.as_str()) else {
            continue;
        };
        for (entry, mutation) in entries {
            if unsettled(entry) {
                mutation.apply_issue(issue);
            }
        }
        issue.write = write_of(entries.iter().map(|(e, _)| e));
    }
}

/// Leaves out the issues whose delete GitHub has not refused, and drops them from the links of
/// the others: they leave every list at once, and come back if GitHub refuses.
pub(crate) fn hide_deleted(issues: &mut Vec<Issue>, parsed: &[(Entry, Mutation)]) {
    let deleted: Vec<&str> = parsed
        .iter()
        .filter(|(entry, _)| unsettled(entry))
        .filter_map(|(_, mutation)| match mutation {
            Mutation::DeleteIssue(delete) => Some(delete.issue_id.as_str()),
            _ => None,
        })
        .collect();
    if deleted.is_empty() {
        return;
    }
    issues.retain(|issue| !deleted.contains(&issue.node_id.as_str()));
    for issue in issues.iter_mut() {
        issue
            .sub_issues
            .retain(|id| !deleted.contains(&id.as_str()));
        issue
            .blocked_by
            .retain(|id| !deleted.contains(&id.as_str()));
    }
}
