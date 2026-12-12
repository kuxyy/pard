//! pard's own auto-add (ADR-0013 decision 6, ADR-0017): after each sync, the open issues of a
//! chosen Project's linked repositories that are not in it are added, through the write queue
//! like any write (`AddToProject`, batched and paced by the Budget), so nothing else sends them.
//!
//! - **What is added.** Every open issue of a repository linked to the Project that pard reads
//!   (a chosen repository whose issues were fully read once), old ones included (decision log,
//!   2026-12-11), unless it is in the Project or an add of it is already queued. Pull requests are
//!   never in the issues pard reads. It runs while pard is open, and catches up on start with
//!   what was created while it was closed. On by default; turned off per Project.
//! - **GitHub's auto-add is not read** (ADR-0017). pard does not try to stay out of what GitHub's
//!   "Auto-add to project" covers: an issue it already added settles pard's add, from the cache
//!   before sending or from GitHub's answer, which names the item already there.
//! - **Status: one source** (owner, 2026-12-11). When the Project's "Item added to project"
//!   workflow is on, GitHub sets the status of each added item and pard learns which one from the
//!   first read of the items it added; when it is off, pard sets the Project's initial status
//!   (chosen in Sources, else its first option), queued right after the adds, only while GitHub
//!   holds no status for the item.
//! - **Leaving the queue.** An add whose issue was closed meanwhile is dropped before sending
//!   (`send::settled_without_sending`); turning auto-add off or leaving the Project out of the
//!   sources drops its queued adds ([`drop_queued`]).
//!
//! The setting lives in `state.db`'s `preference` table, per Project.

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};

use crate::Sources;
use crate::db::{DbError, Storage};
use crate::model::{
    ITEM_ADDED_WORKFLOW, NEW_ISSUE_PREFIX, ProjectField, ProjectFieldType, RemoteProject,
};
use crate::replica::write_queue::MutationId;
use crate::replica::{self, Changed, overlay, write_queue};
use crate::send::{Mutation, OptionValue, Picked, to_payload};
use crate::sync::{issues, project_items};

/// The `preference` key that turns auto-add off for a Project (`auto_add_off:<project id>`).
pub(crate) const OFF_KEY: &str = "auto_add_off:";

/// The `preference` key of a Project's initial status (`auto_add_status:<project id>`): the id
/// of the status option new issues get.
pub(crate) const STATUS_KEY: &str = "auto_add_status:";

/// The status option new issues of `project_id` get, when one was chosen.
pub(crate) fn initial_status(c: &Connection, project_id: &str) -> rusqlite::Result<Option<String>> {
    c.query_row(
        "SELECT value FROM preference WHERE key = ?1",
        [format!("{STATUS_KEY}{project_id}")],
        |r| r.get(0),
    )
    .optional()
}

/// Chooses the status option new issues of `project_id` get; `None` goes back to the Project's
/// default.
pub(crate) fn set_initial_status(
    c: &Connection,
    project_id: &str,
    option_id: Option<&str>,
) -> rusqlite::Result<()> {
    let key = format!("{STATUS_KEY}{project_id}");
    match option_id {
        None => c.execute("DELETE FROM preference WHERE key = ?1", [key])?,
        Some(option) => c.execute(
            "INSERT INTO preference (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            (key, option),
        )?,
    };
    Ok(())
}

/// The `preference` key of the issues whose add GitHub confirmed while "Item added to project"
/// was on, with no status from pard, whose first status teaches what that workflow puts
/// (`auto_add_watch:<project id>`, a JSON array).
const WATCH_KEY: &str = "auto_add_watch:";

/// How many such issues are kept: the first ones confirmed, so a long run of adds teaches from
/// its first batch.
const WATCHED: usize = 20;

/// The `preference` key of the status option "Item added to project" puts, as learned
/// (`auto_add_github_status:<project id>`).
const GITHUB_STATUS_KEY: &str = "auto_add_github_status:";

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

/// The temporary id of the item an auto-add makes, until GitHub answers.
pub(crate) fn item_id(project_id: &str, issue_id: &str) -> String {
    format!("{NEW_ISSUE_PREFIX}add:{project_id}:{issue_id}")
}

/// The adds of `issues` into `project_id`, as auto-add queues them: the one path for every add
/// pard makes on its own, also those of a Project created with its repositories' open issues
/// (`send::projects::propose_create`), so they settle, drop and batch alike.
pub(crate) fn adds(project_id: &str, issues: &[String]) -> Vec<Mutation> {
    issues
        .iter()
        .map(|issue| Mutation::AddToProject {
            project_id: project_id.to_string(),
            item_id: item_id(project_id, issue),
            issue_id: issue.clone(),
        })
        .collect()
}

/// Whether `item_id` is the temporary id of an item auto-add is putting into a Project.
pub(crate) fn is_auto_item(item_id: &str) -> bool {
    item_id
        .strip_prefix(NEW_ISSUE_PREFIX)
        .is_some_and(|rest| rest.starts_with("add:"))
}

/// Queues the adds every chosen Project with auto-add on needs now (module docs). Returns what
/// the UI must fetch again.
pub(crate) fn queue(storage: &Storage, sources: &Sources) -> Result<Changed, DbError> {
    let mut changed = Changed::default();
    for project_id in &sources.projects {
        if project_id.starts_with(NEW_ISSUE_PREFIX) {
            continue;
        }
        changed.extend(queue_one(storage, sources, project_id)?);
    }
    Ok(changed)
}

fn queue_one(storage: &Storage, sources: &Sources, project_id: &str) -> Result<Changed, DbError> {
    // Every item of the Project must be known before pard can tell what is missing.
    if !replica::has_cursor(&storage.cache, project_items::READER, project_id.into())? {
        return Ok(Changed::default());
    }
    let id = project_id.to_string();
    let Some(project) = storage
        .cache_reader
        .call(move |c| replica::read_project(c, &id))?
    else {
        return Ok(Changed::default());
    };
    let mut changed = Changed::default();
    // Learned whether auto-add is on or not: the new-issue form starts on it too.
    if learn_github_status(storage, &project)? {
        changed.projects.push(project_id.to_string());
    }
    let id = project_id.to_string();
    if !storage.state.call(move |c| is_on(c, &id))? {
        return Ok(changed);
    }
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
    if repos.is_empty() {
        return Ok(changed);
    }
    let id = project_id.to_string();
    let outside = storage
        .cache_reader
        .call(move |c| open_issues_outside(c, &id, &repos))?;
    if outside.is_empty() {
        return Ok(changed);
    }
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
    let added: Vec<String> = outside
        .into_iter()
        .filter(|i| !i.starts_with(NEW_ISSUE_PREFIX) && !queued.contains(i))
        .collect();
    if added.is_empty() {
        return Ok(changed);
    }
    let mut chain = adds(project_id, &added);
    // The sets go after every add, so the adds travel together in batches; each set names its
    // add's item, which GitHub's answer renames.
    if let Some((field_id, field_name, option)) = status_to_set(storage, &project)? {
        chain.extend(added.iter().map(|issue| Mutation::SetItemOption {
            project_id: project_id.to_string(),
            item_id: item_id(project_id, issue),
            field_id: field_id.clone(),
            field_name: field_name.clone(),
            target: Some(option.clone()),
            base: None,
            picked: Picked::AutoAdd,
        }));
    }
    for issue in &added {
        changed.issues.push(issue.clone());
        changed.project_items.push(item_id(project_id, issue));
    }
    let payloads = chain.iter().map(to_payload).collect::<Result<_, _>>()?;
    write_queue::enqueue_all_and_at(
        &storage.state,
        write_queue::Priority::Background,
        payloads,
        |_| Ok(()),
    )?;
    Ok(changed)
}

/// The `node_id`s of the open issues of `repos` (`owner/name`) that have no item in
/// `project_id`, as the cache has them: only what auto-add needs, so a sync that finds nothing
/// missing costs one indexed query.
fn open_issues_outside(
    c: &Connection,
    project_id: &str,
    repos: &[String],
) -> rusqlite::Result<Vec<String>> {
    let repos = serde_json::to_string(repos)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let mut statement = c.prepare_cached(
        "SELECT i.node_id FROM issue i
         WHERE i.state = 'open'
           AND i.repo IN (SELECT value FROM json_each(?2))
           AND i.node_id NOT IN (
               SELECT content_id FROM project_item
               WHERE project_id = ?1 AND content_id IS NOT NULL)
         ORDER BY i.repo, i.number",
    )?;
    let rows = statement.query_map(params![project_id, repos], |r| r.get(0))?;
    rows.collect()
}

/// Takes out of the queue the adds auto-add queued for `project_ids`, and the statuses queued
/// after them: auto-add was turned off, or the Project left the sources. Only what is still in
/// the background goes: a change the user made on such an item took its add, and pard's status
/// under it, to the user's priority, and stays with them. Nothing queued on an item whose add is
/// already on its way to GitHub (`sending`, `unknown`) goes either: the add may land. Returns
/// what the UI must fetch again.
pub(crate) fn drop_queued(c: &Connection, project_ids: &[String]) -> rusqlite::Result<Changed> {
    let mut changed = Changed::default();
    if project_ids.is_empty() {
        return Ok(changed);
    }
    let rows: Vec<(i64, String, String, i64)> = {
        let mut statement = c.prepare(
            "SELECT id, payload, state, priority FROM write_queue
             WHERE state IN ('pending', 'rejected', 'sending', 'unknown')",
        )?;
        let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let parsed: Vec<(i64, Mutation, String, i64)> = rows
        .into_iter()
        .filter_map(|(id, payload, state, priority)| {
            Some((id, Mutation::parse(&payload)?, state, priority))
        })
        .collect();
    let on_the_way: BTreeSet<&str> = parsed
        .iter()
        .filter(|(_, m, state, _)| {
            matches!(m, Mutation::AddToProject { .. }) && (state == "sending" || state == "unknown")
        })
        .filter_map(|(_, m, _, _)| m.item_id())
        .collect();
    let background = write_queue::Priority::Background.level();
    for (id, mutation, state, priority) in &parsed {
        let Some(item) = mutation.item_id() else {
            continue;
        };
        let ours = is_auto_item(item)
            && mutation
                .project_id()
                .is_some_and(|p| project_ids.iter().any(|chosen| chosen == p));
        let waiting = state == "pending" || state == "rejected";
        if !ours || !waiting || *priority != background || on_the_way.contains(item) {
            continue;
        }
        c.execute("DELETE FROM write_queue WHERE id = ?1", [id])?;
        changed.project_items.push(item.to_string());
        if let Mutation::AddToProject { issue_id, .. } = mutation {
            changed.issues.push(issue_id.clone());
        }
    }
    changed.dedup();
    Ok(changed)
}

/// The Project's status field, as its mapping names it.
fn status_field(
    storage: &Storage,
    project: &RemoteProject,
) -> Result<Option<ProjectField>, DbError> {
    let id = project.id.clone();
    let mapping = storage
        .state
        .call(move |c| crate::mapping::load(c, &id))?
        .unwrap_or_default();
    Ok(mapping.status_field_id.and_then(|field_id| {
        project
            .fields
            .iter()
            .find(|f| f.id == field_id && f.data_type == ProjectFieldType::SingleSelect)
            .cloned()
    }))
}

/// The status auto-add sets on the issues it adds (owner, 2026-12-11: one source for the
/// initial status). None while "Item added to project" is on: GitHub decides. Otherwise the
/// Project's initial status chosen in Sources, or its first status option.
fn status_to_set(
    storage: &Storage,
    project: &RemoteProject,
) -> Result<Option<(String, String, OptionValue)>, DbError> {
    if project.enabled_workflow(ITEM_ADDED_WORKFLOW).is_some() {
        return Ok(None);
    }
    let Some(field) = status_field(storage, project)? else {
        return Ok(None);
    };
    let id = project.id.clone();
    let initial = storage.state.call(move |c| initial_status(c, &id))?;
    let chosen = initial.and_then(|option| field.options.iter().find(|o| o.id == option));
    let Some(option) = chosen.or(field.options.first()) else {
        return Ok(None);
    };
    Ok(Some((
        field.id.clone(),
        field.name.clone(),
        OptionValue {
            id: option.id.clone(),
            name: option.name.clone(),
        },
    )))
}

/// The issues watched in `project_id`, oldest first, whose item pard has not yet seen with a
/// status.
pub(crate) fn watched(c: &Connection, project_id: &str) -> rusqlite::Result<Vec<String>> {
    let stored: Option<String> = c
        .query_row(
            "SELECT value FROM preference WHERE key = ?1",
            [format!("{WATCH_KEY}{project_id}")],
            |r| r.get(0),
        )
        .optional()?;
    Ok(stored
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

fn save_watched(c: &Connection, project_id: &str, issues: &[String]) -> rusqlite::Result<()> {
    let key = format!("{WATCH_KEY}{project_id}");
    if issues.is_empty() {
        c.execute("DELETE FROM preference WHERE key = ?1", [key])?;
        return Ok(());
    }
    let value = serde_json::to_string(&issues[..issues.len().min(WATCHED)])
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    c.execute(
        "INSERT INTO preference (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        (key, value),
    )?;
    Ok(())
}

/// The add `mutation` (entry `id`), confirmed by GitHub's own answer, leaves its item's status to
/// GitHub: the Project's "Item added to project" is on and pard queued no status on that item.
/// Returns the Project and issue to watch then (`watch`), else `None`. Asked before the
/// confirmation renames the item in the entries after it.
pub(crate) fn left_to_github(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
) -> Result<Option<(String, String)>, DbError> {
    let Mutation::AddToProject {
        project_id,
        item_id,
        issue_id,
    } = mutation
    else {
        return Ok(None);
    };
    if issue_id.starts_with(NEW_ISSUE_PREFIX) {
        return Ok(None);
    }
    let pid = project_id.clone();
    let Some(project) = storage
        .cache_reader
        .call(move |c| replica::read_project(c, &pid))?
    else {
        return Ok(None);
    };
    if project.enabled_workflow(ITEM_ADDED_WORKFLOW).is_none() {
        return Ok(None);
    }
    let Some(field) = status_field(storage, &project)? else {
        return Ok(None);
    };
    let text = serde_json::to_string(item_id)
        .map_err(|e| DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))?;
    let later = write_queue::entries_holding(&storage.state, id, text.trim_matches('"').into())?;
    let status_queued = later.iter().any(|entry| {
        matches!(
            Mutation::parse(&entry.payload),
            Some(Mutation::SetItemOption { item_id: i, field_id, .. })
                if &i == item_id && field_id == field.id
        )
    });
    Ok((!status_queued).then(|| (project_id.clone(), issue_id.clone())))
}

/// Watches `issue_id` in `project_id` (`left_to_github`), while fewer than [`WATCHED`] are.
pub(crate) fn watch(c: &Connection, project_id: &str, issue_id: &str) -> rusqlite::Result<()> {
    let mut issues = watched(c, project_id)?;
    if issues.len() >= WATCHED || issues.iter().any(|i| i == issue_id) {
        return Ok(());
    }
    issues.push(issue_id.to_string());
    save_watched(c, project_id, &issues)
}

/// pard queued a status on `issue_id`'s item in `project_id`: what it shows next is pard's, not
/// GitHub's workflow's.
pub(crate) fn unwatch(c: &Connection, project_id: &str, issue_id: &str) -> rusqlite::Result<()> {
    let issues = watched(c, project_id)?;
    if !issues.iter().any(|i| i == issue_id) {
        return Ok(());
    }
    let kept: Vec<String> = issues.into_iter().filter(|i| i != issue_id).collect();
    save_watched(c, project_id, &kept)
}

/// The status option "Item added to project" puts on new items of `project_id`, as learned.
pub(crate) fn github_status(c: &Connection, project_id: &str) -> rusqlite::Result<Option<String>> {
    c.query_row(
        "SELECT value FROM preference WHERE key = ?1",
        [format!("{GITHUB_STATUS_KEY}{project_id}")],
        |r| r.get(0),
    )
    .optional()
}

/// Learns the status "Item added to project" puts on new items: the first status the cache shows
/// on the item of a watched issue (`watch`: its add confirmed by GitHub, with no status from
/// pard). The REST items page does not say who set a value (api-proof.md › Who set an item's
/// Status), so an agent that changes the status between the add and the read is taken for the
/// workflow; the newest watched item wins, so the next add corrects it. Returns whether the
/// learned status changed.
fn learn_github_status(storage: &Storage, project: &RemoteProject) -> Result<bool, DbError> {
    if project.enabled_workflow(ITEM_ADDED_WORKFLOW).is_none() {
        return Ok(false);
    }
    let Some(field) = status_field(storage, project)? else {
        return Ok(false);
    };
    let id = project.id.clone();
    let issues = storage.state.call(move |c| watched(c, &id))?;
    if issues.is_empty() {
        return Ok(false);
    }
    let id = project.id.clone();
    let name = field.name.clone();
    let looked: Vec<String> = issues.clone();
    let seen: Vec<Option<String>> = storage.cache_reader.call(move |c| {
        looked
            .iter()
            .map(|issue| {
                let Some(item) = replica::item_of_issue(c, &id, issue)? else {
                    return Ok(None);
                };
                Ok(replica::read_item(c, &item)?.and_then(|i| i.fields.get(&name).cloned()))
            })
            .collect::<rusqlite::Result<_>>()
    })?;
    let id = project.id.clone();
    storage.state.call(move |c| {
        let learned = issues
            .iter()
            .zip(&seen)
            .rev()
            .filter_map(|(_, value)| value.as_ref())
            .find_map(|value| field.options.iter().find(|o| &o.name == value));
        let before = github_status(c, &id)?;
        let changed = learned.is_some_and(|option| before.as_deref() != Some(option.id.as_str()));
        if let Some(option) = learned {
            c.execute(
                "INSERT INTO preference (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                (format!("{GITHUB_STATUS_KEY}{id}"), &option.id),
            )?;
        }
        // Issues watched while this ran (`watch`, `unwatch`) are kept as they are now.
        let now = watched(c, &id)?;
        let done: BTreeSet<&String> = issues
            .iter()
            .zip(&seen)
            .filter(|(_, value)| value.is_some())
            .map(|(issue, _)| issue)
            .collect();
        let waiting: Vec<String> = now.into_iter().filter(|i| !done.contains(i)).collect();
        save_watched(c, &id, &waiting)?;
        Ok(changed)
    })
}

#[cfg(test)]
mod tests;
