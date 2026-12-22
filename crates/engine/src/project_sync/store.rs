//! What project sync keeps in `state.db` (ADR-0013 decision 6), and the one transaction that
//! merges a file into the projects.
//!
//! One row (`project_sync`) says the sync is on: the repository, the blob `sha`, the `ETag` and
//! the text of the file as last read or written, when the projects last matched it, and the
//! last problem. Nothing is queued: what is pending is the difference between that file and
//! the projects, so a crash, a restart or a day offline needs no recovery of its own.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};

use super::file::Parsed;
use super::merge::{Doc, Order, SyncedProject, canonical, effective_order, merge};
use crate::clock::Timestamp;
use crate::db::{DbError, Writer};
use crate::model::RepoRef;
use crate::pard_projects::{ProjectSource, live_projects};
use crate::replica::Changed;

/// The sync row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Config {
    pub(crate) repo: RepoRef,
    /// The blob `sha` of the file as last read or written: what the next write replaces.
    pub(crate) sha: Option<String>,
    /// Sent with the next read. The write of a file brings none, so it is empty after one.
    pub(crate) etag: Option<String>,
    /// The file's text as last read or written. Empty when the file was not there; `None`
    /// before the first read.
    pub(crate) content: Option<String>,
    pub(crate) matched_at: Option<Timestamp>,
    pub(crate) problem: Option<String>,
}

/// What a read of the file brought, kept together with the merge of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Read {
    pub(crate) sha: Option<String>,
    pub(crate) etag: Option<String>,
    /// Empty when the file was not there.
    pub(crate) text: String,
}

/// A file merged into the projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Merged {
    /// What the projects and the file should both hold now.
    pub(crate) doc: Doc,
    /// The pard projects that changed in a way the UI shows.
    pub(crate) changed: Changed,
}

pub(crate) fn load(state: &Writer) -> Result<Option<Config>, DbError> {
    state.call(|c| config_in(c))
}

fn config_in(c: &Connection) -> rusqlite::Result<Option<Config>> {
    c.query_row(
        "SELECT owner, repo, sha, etag, content, matched_at, problem FROM project_sync",
        [],
        |r| {
            Ok(Config {
                repo: RepoRef {
                    owner: r.get(0)?,
                    name: r.get(1)?,
                },
                sha: r.get(2)?,
                etag: r.get(3)?,
                content: r.get(4)?,
                matched_at: r.get::<_, Option<i64>>(5)?.map(Timestamp),
                problem: r.get(6)?,
            })
        },
    )
    .optional()
}

/// Turns the sync on for `repo`, forgetting everything known of any file before.
pub(crate) fn enable(state: &Writer, repo: RepoRef) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "INSERT OR REPLACE INTO project_sync (only_row, owner, repo) VALUES (1, ?1, ?2)",
            params![repo.owner, repo.name],
        )
        .map(|_| ())
    })
}

/// Turns the sync off. The projects stay; so does the file on GitHub. `true` when it was on.
pub(crate) fn disable(state: &Writer) -> Result<bool, DbError> {
    state.call(|c| Ok(c.execute("DELETE FROM project_sync", [])? > 0))
}

/// The projects as they are kept locally, deleted ones included. The ones in `skip` are left
/// out: they are the file's own and stay as they are.
pub(crate) fn local_doc(state: &Writer, skip: Vec<String>) -> Result<Doc, DbError> {
    state.call(move |c| local_doc_in(c, &skip))
}

fn local_doc_in(c: &Connection, skip: &[String]) -> rusqlite::Result<Doc> {
    let mut doc = Doc::default();
    let mut rows =
        c.prepare("SELECT id, name, icon, updated_at, deleted_at, color FROM pard_project")?;
    let mut sources = c.prepare(
        "SELECT owner, repo, label FROM pard_project_source WHERE project_id = ?1
         ORDER BY position",
    )?;
    let projects = rows
        .query_map([], |r| {
            Ok(SyncedProject {
                id: r.get(0)?,
                name: r.get(1)?,
                icon: r.get(2)?,
                color: r.get(5)?,
                sources: Vec::new(),
                updated_at: r.get(3)?,
                deleted_at: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for mut project in projects.into_iter().filter(|p| !skip.contains(&p.id)) {
        project.sources = sources
            .query_map([&project.id], |r| {
                Ok(ProjectSource {
                    repo: RepoRef {
                        owner: r.get(0)?,
                        name: r.get(1)?,
                    },
                    label: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        doc.projects.insert(project.id.clone(), project);
    }
    doc.order = Order {
        updated_at: c
            .query_row("SELECT updated_at FROM pard_project_order", [], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or(0),
        ids: c
            .prepare("SELECT id FROM pard_project WHERE deleted_at IS NULL ORDER BY position, id")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter(|id| !skip.contains(id))
            .collect(),
    };
    Ok(doc)
}

/// Merges what a read brought into the projects, and keeps what was read, in one transaction:
/// either both are stored or neither is, so a crash leaves the next read to do it again.
pub(crate) fn merge_remote(
    state: &Writer,
    remote: Parsed,
    read: Option<Read>,
) -> Result<Merged, DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        let skip = remote.skipped_ids();
        let local = local_doc_in(&tx, &skip)?;
        let merged = canonical(&merge(&local, &remote.doc));
        let before = live_projects(&tx)?;
        apply(&tx, &local, &merged)?;
        let after = live_projects(&tx)?;
        if let Some(read) = read {
            tx.execute(
                "UPDATE project_sync SET sha = ?1, etag = ?2, content = ?3",
                params![read.sha, read.etag, read.text],
            )?;
        }
        tx.commit()?;
        let mut changed = Changed::default();
        if before != after {
            // The answer is the whole list, in order; ids that left are named too.
            changed.pard_projects = after.iter().map(|p| p.id.clone()).collect();
            changed.pard_projects.extend(
                before
                    .iter()
                    .filter(|b| !after.iter().any(|a| a.id == b.id))
                    .map(|b| b.id.clone()),
            );
        }
        Ok(Merged {
            doc: merged,
            changed,
        })
    })
}

/// Makes the rows what `merged` says. Only what differs is written.
fn apply(tx: &Connection, local: &Doc, merged: &Doc) -> rusqlite::Result<()> {
    let mut touched = false;
    for (id, project) in &merged.projects {
        if local.projects.get(id) == Some(project) {
            continue;
        }
        touched = true;
        tx.execute(
            "INSERT INTO pard_project (id, name, icon, position, updated_at, deleted_at, color)
             VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, icon = excluded.icon,
                 updated_at = excluded.updated_at, deleted_at = excluded.deleted_at,
                 color = excluded.color",
            params![
                id,
                project.name,
                project.icon,
                project.updated_at,
                project.deleted_at,
                project.color
            ],
        )?;
        tx.execute(
            "DELETE FROM pard_project_source WHERE project_id = ?1",
            [id],
        )?;
        for (position, source) in (0_i64..).zip(&project.sources) {
            tx.execute(
                "INSERT INTO pard_project_source (project_id, position, owner, repo, label)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    id,
                    position,
                    source.repo.owner,
                    source.repo.name,
                    source.label
                ],
            )?;
        }
    }
    let order = effective_order(merged);
    if touched || order != effective_order(local) {
        // Live projects in their order, then the deleted ones: `position` only ranks the rows.
        let live: HashSet<&String> = order.iter().collect();
        let gone = merged.projects.keys().filter(|id| !live.contains(id));
        for (position, id) in (0_i64..).zip(order.iter().chain(gone)) {
            tx.execute(
                "UPDATE pard_project SET position = ?2 WHERE id = ?1",
                params![id, position],
            )?;
        }
    }
    if merged.order.updated_at != local.order.updated_at {
        tx.execute(
            "INSERT INTO pard_project_order (only_row, updated_at) VALUES (1, ?1)
             ON CONFLICT (only_row) DO UPDATE SET updated_at = excluded.updated_at",
            [merged.order.updated_at],
        )?;
    }
    Ok(())
}

/// Keeps a file that was read but cannot be used, so its `ETag` makes the next read free.
pub(crate) fn record_unusable(
    state: &Writer,
    read: Option<Read>,
    problem: String,
) -> Result<(), DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        if let Some(read) = read {
            tx.execute(
                "UPDATE project_sync SET sha = ?1, etag = ?2, content = ?3",
                params![read.sha, read.etag, read.text],
            )?;
        }
        tx.execute("UPDATE project_sync SET problem = ?1", [problem])?;
        tx.commit()
    })
}

/// The projects and the file hold the same: say so, and clear any problem.
pub(crate) fn record_matched(state: &Writer, now: Timestamp) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "UPDATE project_sync SET matched_at = ?1, problem = NULL",
            [now.0],
        )
        .map(|_| ())
    })
}

/// A write went in: the file is now `text`, at blob `sha`.
pub(crate) fn record_written(
    state: &Writer,
    sha: String,
    text: String,
    now: Timestamp,
) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "UPDATE project_sync SET sha = ?1, etag = NULL, content = ?2, matched_at = ?3,
                 problem = NULL",
            params![sha, text, now.0],
        )
        .map(|_| ())
    })
}

/// Why the sync stopped, for people.
pub(crate) fn record_problem(state: &Writer, problem: String) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute("UPDATE project_sync SET problem = ?1", [problem])
            .map(|_| ())
    })
}
