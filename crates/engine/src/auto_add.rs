//! pard's own auto-add (ADR-0013 decisions 6 and 7): after each sync, the open issues of a
//! chosen Project's linked repositories that are not in it are added, through the write queue
//! like any write (`AddToProject`, batched and paced by the Budget), so nothing else sends them.
//!
//! - **What is added.** Every open issue of a repository linked to the Project that pard reads
//!   (a chosen repository whose issues were fully read once), old ones included (decision log,
//!   2026-12-11), unless it is in the Project or an add of it is already queued. Pull requests are
//!   never in the issues pard reads. It runs while pard is open, and catches up on start with
//!   what was created while it was closed. On by default; turned off per Project.
//! - **Status.** When the Project's "Item added to project" workflow is on, GitHub sets the status
//!   of each added item; when it is off, pard sets the Project's first status option, queued
//!   right after the adds.
//! - **Learning what GitHub's auto-add covers** (decision 7). While "Auto-add to project" is off,
//!   every issue is added at once. While it is on, per repository: *covered* once an item GitHub's
//!   automation added (`creator` `github-project-automation[bot]`, created since the workflow's
//!   `updatedAt`) holds an issue of it: pard adds none of its new issues; *not covered* once a new
//!   issue of it is still outside the Project at a Project read that started a cycle after pard
//!   first saw it: pard adds it, and from then on that repository's new issues at once; *not known
//!   yet* otherwise: a new issue waits that one cycle. A sub-issue is never evidence (GitHub's
//!   "Auto-add sub-issues" adds them through the same bot), but it is added after its wait. What
//!   was learned belongs to the workflow's id, `createdAt` and `updatedAt`: when one changes, or
//!   the workflow is seen off, it is forgotten. Editing the workflow's filter moves none of them
//!   (api-proof.md › Auto-add), so such an edit is not seen.
//! - **Old issues** (last updated before that `updatedAt`) are outside what GitHub's auto-add
//!   will ever add, so pard adds them whatever the repository's state, and they are never
//!   evidence (decision log, 2026-12-11).
//!
//! What pard learned and the setting live in `state.db`'s `preference` table, per Project.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::Sources;
use crate::clock::Timestamp;
use crate::db::{DbError, Storage, Writer};
use crate::github::{ItemOrigin, PROJECT_AUTOMATION_LOGIN};
use crate::model::{
    AUTO_ADD_WORKFLOW, ITEM_ADDED_WORKFLOW, IssueState, NEW_ISSUE_PREFIX, ProjectFieldType,
    ProjectWorkflow, RemoteProject,
};
use crate::replica::{self, Changed, overlay, write_queue};
use crate::send::{Mutation, OptionValue, to_payload};
use crate::sync::{issues, project_items};

/// The `preference` key that turns auto-add off for a Project (`auto_add_off:<project id>`).
pub(crate) const OFF_KEY: &str = "auto_add_off:";

/// The `preference` key of what pard learned about a Project's auto-add workflow.
const LEARNED_KEY: &str = "auto_add_learned:";

/// One sync cycle: a new issue of a repository not known yet is "still outside" once a Project
/// read that started this long after pard first saw it ended without it. GitHub's automation
/// added an item 3 s after its issue was created (api-proof.md › Auto-add), and a focused read
/// comes every 25 s.
pub(crate) const CYCLE_MS: i64 = crate::sync::FOCUSED_MS;

/// Whether GitHub's auto-add covers a repository, as pard learned it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Coverage {
    Covered,
    NotCovered,
}

/// What pard learned under one version of the Project's "Auto-add to project" workflow.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Learned {
    /// The workflow's id and dates it was learned under ([`ProjectWorkflow::identity`]).
    identity: String,
    /// The workflow's `updatedAt`: an issue last updated before it is old.
    workflow: String,
    /// `owner/name` → what pard learned. A repository not here is not known yet.
    repos: BTreeMap<String, Coverage>,
    /// Issue `node_id` → when pard first saw it outside the Project (ms), while its repository is
    /// not known yet.
    seen: BTreeMap<String, i64>,
}

/// Whether auto-add is on for `project_id` (the default).
pub(crate) fn is_on(c: &Connection, project_id: &str) -> rusqlite::Result<bool> {
    let off: Option<String> = c
        .query_row(
            "SELECT value FROM preference WHERE key = ?1",
            [format!("{OFF_KEY}{project_id}")],
            |r| r.get(0),
        )
        .optional()?;
    Ok(off.is_none())
}

/// Turns auto-add on or off for `project_id`.
pub(crate) fn set_on(c: &Connection, project_id: &str, on: bool) -> rusqlite::Result<()> {
    let key = format!("{OFF_KEY}{project_id}");
    if on {
        c.execute("DELETE FROM preference WHERE key = ?1", [key])?;
    } else {
        c.execute(
            "INSERT INTO preference (key, value) VALUES (?1, '1')
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key],
        )?;
    }
    Ok(())
}

/// What is stored for the Project, and what holds under `workflow`, the enabled "Auto-add to
/// project": the stored learning if it belongs to the same version of it, else a fresh one, and
/// `None` while the workflow is off. The two differ when the stored one must be forgotten.
fn load(
    c: &Connection,
    project_id: &str,
    workflow: Option<&ProjectWorkflow>,
) -> rusqlite::Result<(Option<Learned>, Option<Learned>)> {
    let stored: Option<String> = c
        .query_row(
            "SELECT value FROM preference WHERE key = ?1",
            [format!("{LEARNED_KEY}{project_id}")],
            |r| r.get(0),
        )
        .optional()?;
    let stored: Option<Learned> = stored.and_then(|s| serde_json::from_str(&s).ok());
    let current = workflow.map(|workflow| match &stored {
        Some(learned) if learned.identity == workflow.identity() => learned.clone(),
        // Another version of it (turned off and on, or made again): start over.
        _ => Learned {
            identity: workflow.identity(),
            workflow: workflow.updated_at.clone(),
            ..Learned::default()
        },
    });
    Ok((stored, current))
}

/// Keeps `learned`, or forgets it when `None`.
fn save(c: &Connection, project_id: &str, learned: Option<&Learned>) -> rusqlite::Result<()> {
    let key = format!("{LEARNED_KEY}{project_id}");
    match learned {
        None => {
            c.execute("DELETE FROM preference WHERE key = ?1", [key])?;
        }
        Some(learned) => {
            let value = serde_json::to_string(learned)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            c.execute(
                "INSERT INTO preference (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                (key, value),
            )?;
        }
    }
    Ok(())
}

/// Whether `login` is the bot behind a Project's built-in workflows (REST adds `[bot]`, GraphQL
/// does not).
fn is_automation(login: &str) -> bool {
    login == PROJECT_AUTOMATION_LOGIN || format!("{login}[bot]") == PROJECT_AUTOMATION_LOGIN
}

/// The `node_id`s of the issues the cache knows as someone's sub-issue.
fn sub_issues(c: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    let mut statement = c.prepare("SELECT to_id FROM issue_link WHERE kind = 'sub_issue'")?;
    let rows = statement.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// Learns from a Project items read which repositories GitHub's auto-add covers: an issue item
/// its automation added since the workflow's `updatedAt`, not a sub-issue, marks the issue's
/// repository covered. Runs after the page's issues and items are in the cache.
pub(crate) fn observe(
    cache: &Writer,
    state: &Writer,
    project_id: &str,
    origins: &[ItemOrigin],
) -> Result<(), DbError> {
    let added: Vec<ItemOrigin> = origins
        .iter()
        .filter(|o| is_automation(&o.creator))
        .cloned()
        .collect();
    if added.is_empty() {
        return Ok(());
    }
    let id = project_id.to_string();
    let found = cache.call(move |c| {
        let Some(project) = replica::read_project(c, &id)? else {
            return Ok(None);
        };
        let Some(workflow) = project.enabled_workflow(AUTO_ADD_WORKFLOW).cloned() else {
            return Ok(None);
        };
        let subs = sub_issues(c)?;
        let ids: Vec<String> = added
            .iter()
            .filter(|o| o.created_at >= workflow.updated_at && !subs.contains(&o.content_id))
            .map(|o| o.content_id.clone())
            .collect();
        let project = [id.clone()];
        let repos: BTreeSet<String> = replica::read_issues(c, &[], &project, Some(&ids))?
            .into_iter()
            .map(|i| i.repo.full_name())
            .collect();
        Ok(Some((workflow, repos)))
    })?;
    let Some((workflow, repos)) = found else {
        return Ok(());
    };
    if repos.is_empty() {
        return Ok(());
    }
    let id = project_id.to_string();
    state.call(move |c| {
        let (stored, current) = load(c, &id, Some(&workflow))?;
        let Some(mut learned) = current else {
            return Ok(());
        };
        for repo in repos {
            learned.repos.insert(repo, Coverage::Covered);
        }
        if stored.as_ref() != Some(&learned) {
            save(c, &id, Some(&learned))?;
        }
        Ok(())
    })
}

/// The temporary id of the item an auto-add makes, until GitHub answers.
fn item_id(project_id: &str, issue_id: &str) -> String {
    format!("{NEW_ISSUE_PREFIX}add:{project_id}:{issue_id}")
}

/// What to do with one issue outside the Project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    Add,
    Wait,
    Skip,
}

/// Queues the adds every chosen Project with auto-add on needs now (module docs). `read_at` says
/// when the last Project items read that succeeded started, per Project. Returns what the UI
/// must fetch again.
pub(crate) fn queue(
    storage: &Storage,
    sources: &Sources,
    now: Timestamp,
    read_at: &dyn Fn(&str) -> Option<Timestamp>,
) -> Result<Changed, DbError> {
    let mut changed = Changed::default();
    for project_id in &sources.projects {
        if project_id.starts_with(NEW_ISSUE_PREFIX) {
            continue;
        }
        changed.extend(queue_one(
            storage,
            sources,
            project_id,
            now,
            read_at(project_id),
        )?);
    }
    Ok(changed)
}

fn queue_one(
    storage: &Storage,
    sources: &Sources,
    project_id: &str,
    now: Timestamp,
    read_at: Option<Timestamp>,
) -> Result<Changed, DbError> {
    let id = project_id.to_string();
    let on = storage.state.call(move |c| is_on(c, &id))?;
    // Every item of the Project must be known before pard can tell what is missing.
    if !on || !replica::has_cursor(&storage.cache, project_items::READER, project_id.into())? {
        return Ok(Changed::default());
    }
    let id = project_id.to_string();
    let Some(project) = storage
        .cache_reader
        .call(move |c| replica::read_project(c, &id))?
    else {
        return Ok(Changed::default());
    };
    let mut repos = Vec::new();
    for repo in project
        .repositories
        .iter()
        .filter(|r| sources.repos.contains(r))
    {
        if replica::has_cursor(&storage.cache, issues::READER, repo.full_name())? {
            repos.push(repo.full_name());
        }
    }
    let auto = project.enabled_workflow(AUTO_ADD_WORKFLOW).cloned();
    let id = project_id.to_string();
    let workflow = auto.clone();
    let (before, mut learned) = storage
        .state
        .call(move |c| load(c, &id, workflow.as_ref()))?;
    let entries = write_queue::entries(&storage.state)?;
    let queued: BTreeSet<String> = overlay::parse(&entries)
        .into_iter()
        .filter_map(|(_, m)| match m {
            Mutation::AddToProject {
                project_id: p,
                issue_id,
                ..
            } if p == project_id => Some(issue_id),
            _ => None,
        })
        .collect();
    let id = project_id.to_string();
    let (outside, subs) = storage.cache_reader.call(move |c| {
        let items = replica::read_project_items(c, std::slice::from_ref(&id), None)?;
        let inside: BTreeSet<String> = items.into_iter().filter_map(|i| i.content_id).collect();
        let outside: Vec<_> = replica::read_issues(c, &repos, &[], None)?
            .into_iter()
            .filter(|i| {
                i.state == IssueState::Open
                    && !i.node_id.starts_with(NEW_ISSUE_PREFIX)
                    && !inside.contains(&i.node_id)
                    && !queued.contains(&i.node_id)
            })
            .collect();
        Ok((outside, sub_issues(c)?))
    })?;

    let mut plans = Vec::with_capacity(outside.len());
    if let Some(learned) = learned.as_mut() {
        // First, what this pass teaches: a new issue still outside a cycle after pard saw it.
        let cycle_read = |seen: i64| read_at.is_some_and(|at| at.0 >= seen + CYCLE_MS);
        for issue in &outside {
            let repo = issue.repo.full_name();
            let new = issue.updated_at >= learned.workflow;
            if new
                && !learned.repos.contains_key(&repo)
                && !subs.contains(&issue.node_id)
                && learned
                    .seen
                    .get(&issue.node_id)
                    .is_some_and(|s| cycle_read(*s))
            {
                learned.repos.insert(repo, Coverage::NotCovered);
            }
        }
        for issue in &outside {
            let repo = issue.repo.full_name();
            let plan = if issue.updated_at < learned.workflow {
                // Old: GitHub's auto-add never adds it.
                Plan::Add
            } else {
                match learned.repos.get(&repo) {
                    Some(Coverage::Covered) => Plan::Skip,
                    Some(Coverage::NotCovered) => Plan::Add,
                    None => {
                        let seen = *learned.seen.entry(issue.node_id.clone()).or_insert(now.0);
                        if cycle_read(seen) {
                            Plan::Add
                        } else {
                            Plan::Wait
                        }
                    }
                }
            };
            plans.push(plan);
        }
        let waiting: BTreeSet<&str> = outside
            .iter()
            .zip(&plans)
            .filter(|(_, p)| **p == Plan::Wait)
            .map(|(i, _)| i.node_id.as_str())
            .collect();
        learned
            .seen
            .retain(|issue, _| waiting.contains(issue.as_str()));
    } else {
        plans = vec![Plan::Add; outside.len()];
    }

    let added: Vec<String> = outside
        .iter()
        .zip(&plans)
        .filter(|(_, p)| **p == Plan::Add)
        .map(|(i, _)| i.node_id.clone())
        .collect();
    let mut chain: Vec<Mutation> = added
        .iter()
        .map(|issue| Mutation::AddToProject {
            project_id: project_id.to_string(),
            item_id: item_id(project_id, issue),
            issue_id: issue.clone(),
        })
        .collect();
    // The sets go after every add, so the adds travel together in batches; each set names its
    // add's item, which GitHub's answer renames.
    if project.enabled_workflow(ITEM_ADDED_WORKFLOW).is_none()
        && let Some(status) = first_status(storage, &project)?
    {
        let (field_id, field_name, option) = status;
        chain.extend(added.iter().map(|issue| Mutation::SetItemOption {
            project_id: project_id.to_string(),
            item_id: item_id(project_id, issue),
            field_id: field_id.clone(),
            field_name: field_name.clone(),
            target: Some(option.clone()),
            base: None,
        }));
    }
    let mut changed = Changed::default();
    for issue in &added {
        changed.issues.push(issue.clone());
        changed.project_items.push(item_id(project_id, issue));
    }
    if chain.is_empty() && learned == before {
        return Ok(changed);
    }
    let payloads = chain.iter().map(to_payload).collect::<Result<_, _>>()?;
    let id = project_id.to_string();
    write_queue::enqueue_all_and_at(
        &storage.state,
        write_queue::Priority::Background,
        payloads,
        move |c| save(c, &id, learned.as_ref()),
    )?;
    Ok(changed)
}

/// The Project's status field (as its mapping names it) and its first option.
fn first_status(
    storage: &Storage,
    project: &RemoteProject,
) -> Result<Option<(String, String, OptionValue)>, DbError> {
    let id = project.id.clone();
    let mapping = storage
        .state
        .call(move |c| crate::mapping::load(c, &id))?
        .unwrap_or_default();
    let Some(field_id) = mapping.status_field_id else {
        return Ok(None);
    };
    Ok(project
        .fields
        .iter()
        .find(|f| f.id == field_id && f.data_type == ProjectFieldType::SingleSelect)
        .and_then(|f| {
            let first = f.options.first()?;
            Some((
                f.id.clone(),
                f.name.clone(),
                OptionValue {
                    id: first.id.clone(),
                    name: first.name.clone(),
                },
            ))
        }))
}

#[cfg(test)]
mod tests;
