//! The overlay (ADR-0008 decision 2): the visible value is the remote value in `cache.db` with
//! the pending mutations of the write queue applied in order. Nothing optimistic is written to
//! the cache, so a rollback only takes an entry out of the overlay.
//!
//! It covers Project items (status and priority), issues (title, body, state) and what a create
//! adds before GitHub confirms it: the new issue, with a temporary `node_id` and number 0, and
//! its item in the Project.

use std::collections::HashMap;

use super::write_queue::{Entry, EntryState};
use crate::model::{Issue, IssuePlanning, IssueState, ItemWrite, ProjectItem};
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

/// A create or add still waiting for GitHub. A `confirmed` one is left out: GitHub's object is
/// in the cache, or about to be, and showing both would show it twice.
fn waiting(entry: &Entry) -> bool {
    !matches!(entry.state, EntryState::Rejected | EntryState::Confirmed)
}

/// Applies every entry not rejected to the items it changes, and says where the item's changes
/// stand ([`write_of`]).
pub(crate) fn apply(items: &mut [ProjectItem], parsed: &[(Entry, Mutation)]) {
    if parsed.is_empty() {
        return;
    }
    let mut by_item: HashMap<&str, Vec<&(Entry, Mutation)>> = HashMap::new();
    for pair in parsed {
        if let Some(item_id) = pair.1.item_id() {
            by_item.entry(item_id).or_default().push(pair);
        }
    }
    for item in items {
        let Some(entries) = by_item.get(item.node_id.as_str()) else {
            continue;
        };
        // pard's default status gives way to any status GitHub holds (`send::give_way`): it is
        // neither shown nor pending on such an item.
        let remote = item.fields.clone();
        let entries: Vec<&&(Entry, Mutation)> = entries
            .iter()
            .filter(|(_, mutation)| !mutation.gives_way_to(&remote))
            .collect();
        for (entry, mutation) in &entries {
            if unsettled(entry) {
                mutation.apply(&mut item.fields);
            }
        }
        item.write = write_of(entries.iter().map(|(e, _)| e));
    }
}

/// The items a create's pending add puts in a Project, before GitHub answers: no field yet, its
/// issue as content. [`apply`] then sets the status and priority queued after it.
pub(crate) fn added_items(parsed: &[(Entry, Mutation)]) -> Vec<ProjectItem> {
    parsed
        .iter()
        .filter(|(entry, _)| waiting(entry))
        .filter_map(|(_, mutation)| match mutation {
            Mutation::AddToProject {
                project_id,
                item_id,
                issue_id,
            } => Some(ProjectItem {
                node_id: item_id.clone(),
                project_id: project_id.clone(),
                content_id: Some(issue_id.clone()),
                fields: Default::default(),
                updated_at: String::new(),
                write: None,
            }),
            _ => None,
        })
        .collect()
}

/// Issues created in pard that GitHub has not confirmed: unsettled ones, and refused ones so the
/// UI can say why, and the text typed is not lost, until they are made again or discarded. Each comes with the
/// Projects a pending add puts it in.
pub(crate) fn created_issues(parsed: &[(Entry, Mutation)]) -> Vec<(Issue, Vec<String>)> {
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
                let projects = parsed
                    .iter()
                    .filter(|(entry, _)| waiting(entry))
                    .filter_map(|(_, m)| match m {
                        Mutation::AddToProject {
                            project_id,
                            issue_id: added,
                            ..
                        } if added == issue_id => Some(project_id.clone()),
                        _ => None,
                    })
                    .collect();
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
                Some((issue, projects))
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
