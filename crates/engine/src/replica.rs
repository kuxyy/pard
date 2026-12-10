//! The Replica: remote values in `cache.db`, pending mutations in the write queue (ADR-0008).
//!
//! Today it holds the remote side (`apply_issues`, the Readers' cursors), the reads for the UI's
//! store (`read_issues`, `read_project_items`) and the write queue. `propose` and the overlay
//! arrive with the features that need them.

pub(crate) mod write_queue;

use std::collections::HashMap;

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, params};

use crate::db::{DbError, Writer};
use crate::model::{
    Issue, IssueState, ProjectItem, RemoteIssue, RemoteIssueLinks, RemoteProjectItem, RepoRef,
};

/// What a change to the cache touched, by entity, as `node_id`s. Becomes one `changed` event
/// per entity.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Changed {
    pub issues: Vec<String>,
    pub project_items: Vec<String>,
    /// Issues whose sub-issues or dependencies changed.
    pub links: Vec<String>,
}

/// What a `changed { entity, ids }` event names (ADR-0006).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Entity {
    /// Issue `node_id`s: fetch them as issues.
    Issues,
    /// Project item `node_id`s: fetch them as Project items.
    ProjectItems,
    /// Issue `node_id`s whose sub-issues or dependencies changed: fetch them as issues, which
    /// carry their links.
    Links,
}

impl Changed {
    /// One `changed { entity, ids }` per entity that changed, in a fixed order.
    pub fn by_entity(&self) -> impl Iterator<Item = (Entity, &[String])> {
        [
            (Entity::Issues, self.issues.as_slice()),
            (Entity::ProjectItems, self.project_items.as_slice()),
            (Entity::Links, self.links.as_slice()),
        ]
        .into_iter()
        .filter(|(_, ids)| !ids.is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.issues.is_empty() && self.project_items.is_empty() && self.links.is_empty()
    }

    pub(crate) fn extend(&mut self, other: Changed) {
        self.issues.extend(other.issues);
        self.project_items.extend(other.project_items);
        self.links.extend(other.links);
    }
}

/// Writes issues read from GitHub, in one transaction. A row changes only if the copy is newer
/// than the stored one (ADR-0005 point 6), and only the rows that changed come back.
pub(crate) fn apply_issues(cache: &Writer, issues: Vec<RemoteIssue>) -> Result<Changed, DbError> {
    if issues.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        {
            let mut upsert = tx.prepare_cached(
                "INSERT INTO issue (node_id, repo, number, title, body, state, labels, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (node_id) DO UPDATE SET
                     repo = excluded.repo, number = excluded.number, title = excluded.title,
                     body = excluded.body, state = excluded.state, labels = excluded.labels,
                     updated_at = excluded.updated_at
                 WHERE excluded.updated_at > issue.updated_at
                 RETURNING node_id",
            )?;
            for issue in issues {
                let labels = serde_json::to_string(&issue.labels)
                    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
                let row: Option<String> = upsert
                    .query_row(
                        params![
                            issue.node_id,
                            issue.repo.full_name(),
                            i64::try_from(issue.number).unwrap_or(i64::MAX),
                            issue.title,
                            issue.body,
                            issue.state.as_str(),
                            labels,
                            issue.updated_at,
                        ],
                        |r| r.get(0),
                    )
                    .optional()?;
                changed.extend(row);
            }
        }
        tx.commit()?;
        Ok(Changed {
            issues: changed,
            ..Changed::default()
        })
    })
}

/// Writes Project items read from GitHub, with the same rule as [`apply_issues`]: a row changes
/// only if the copy is newer, and only those come back.
pub(crate) fn apply_project_items(
    cache: &Writer,
    items: Vec<RemoteProjectItem>,
) -> Result<Changed, DbError> {
    if items.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        {
            let mut upsert = tx.prepare_cached(
                "INSERT INTO project_item (node_id, project_id, content_id, fields, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (node_id) DO UPDATE SET
                     project_id = excluded.project_id, content_id = excluded.content_id,
                     fields = excluded.fields, updated_at = excluded.updated_at
                 WHERE excluded.updated_at > project_item.updated_at
                 RETURNING node_id",
            )?;
            for item in items {
                let fields = serde_json::to_string(&item.fields)
                    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
                let row: Option<String> = upsert
                    .query_row(
                        params![
                            item.node_id,
                            item.project_id,
                            item.content_id,
                            fields,
                            item.updated_at,
                        ],
                        |r| r.get(0),
                    )
                    .optional()?;
                changed.extend(row);
            }
        }
        tx.commit()?;
        Ok(Changed {
            project_items: changed,
            ..Changed::default()
        })
    })
}

/// Replaces each issue's links with the ones read, in one transaction. Only issues whose set of
/// links changed come back. Links have no date, so the comparison is by content.
pub(crate) fn apply_links(
    cache: &Writer,
    issues: Vec<RemoteIssueLinks>,
) -> Result<Changed, DbError> {
    if issues.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        for issue in issues {
            let mut wanted: Vec<(&str, &String)> = issue
                .sub_issues
                .iter()
                .map(|to| ("sub_issue", to))
                .chain(issue.blocked_by.iter().map(|to| ("blocked_by", to)))
                .collect();
            wanted.sort();
            wanted.dedup();
            let stored: Vec<(String, String)> = {
                let mut stmt = tx.prepare_cached(
                    "SELECT kind, to_id FROM issue_link WHERE from_id = ?1 ORDER BY kind, to_id",
                )?;
                stmt.query_map([&issue.node_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?
            };
            let same = stored.len() == wanted.len()
                && stored
                    .iter()
                    .zip(&wanted)
                    .all(|((k, t), (wk, wt))| k == wk && t == *wt);
            if same {
                continue;
            }
            tx.execute(
                "DELETE FROM issue_link WHERE from_id = ?1",
                [&issue.node_id],
            )?;
            for (kind, to) in wanted {
                tx.execute(
                    "INSERT INTO issue_link (from_id, kind, to_id) VALUES (?1, ?2, ?3)",
                    params![issue.node_id, kind, to],
                )?;
            }
            changed.push(issue.node_id);
        }
        tx.commit()?;
        Ok(Changed {
            links: changed,
            ..Changed::default()
        })
    })
}

/// The issues of `repos` (as `owner/name`) with their links, in repository and number order.
/// With `only`, just those `node_id`s; an id not in the cache or in another repository is left
/// out.
pub(crate) fn read_issues(
    conn: &Connection,
    repos: &[String],
    only: Option<&[String]>,
) -> rusqlite::Result<Vec<Issue>> {
    let repos = json(repos)?;
    let only = only.map(json).transpose()?;
    let mut links: HashMap<String, (Vec<String>, Vec<String>)> = HashMap::new();
    {
        let mut stmt = conn.prepare_cached(
            "SELECT l.from_id, l.kind, l.to_id FROM issue_link l
             JOIN issue i ON i.node_id = l.from_id
             WHERE i.repo IN (SELECT value FROM json_each(?1))
               AND (?2 IS NULL OR l.from_id IN (SELECT value FROM json_each(?2)))
             ORDER BY l.from_id, l.kind, l.to_id",
        )?;
        let mut rows = stmt.query(params![repos, only])?;
        while let Some(row) = rows.next()? {
            let (from, kind, to): (String, String, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            let entry = links.entry(from).or_default();
            if kind == "sub_issue" {
                entry.0.push(to);
            } else {
                entry.1.push(to);
            }
        }
    }
    let mut stmt = conn.prepare_cached(
        "SELECT node_id, repo, number, title, body, state, labels, updated_at FROM issue
         WHERE repo IN (SELECT value FROM json_each(?1))
           AND (?2 IS NULL OR node_id IN (SELECT value FROM json_each(?2)))
         ORDER BY repo, number",
    )?;
    let mut rows = stmt.query(params![repos, only])?;
    let mut issues = Vec::new();
    while let Some(row) = rows.next()? {
        let node_id: String = row.get(0)?;
        let repo: String = row.get(1)?;
        let repo = repo
            .split_once('/')
            .map(|(owner, name)| RepoRef::new(owner, name))
            .ok_or_else(|| bad_text(1, format!("{repo} is not owner/name")))?;
        let state = match row.get_ref(5)?.as_str()? {
            "open" => IssueState::Open,
            _ => IssueState::Closed,
        };
        let labels: String = row.get(6)?;
        let (sub_issues, blocked_by) = links.remove(&node_id).unwrap_or_default();
        issues.push(Issue {
            node_id,
            repo,
            number: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
            title: row.get(3)?,
            body: row.get(4)?,
            state,
            labels: serde_json::from_str(&labels).map_err(|e| bad_text(6, e))?,
            updated_at: row.get(7)?,
            sub_issues,
            blocked_by,
        });
    }
    Ok(issues)
}

/// The items of `projects` (by `node_id`), in Project and item order. With `only`, just those
/// `node_id`s.
pub(crate) fn read_project_items(
    conn: &Connection,
    projects: &[String],
    only: Option<&[String]>,
) -> rusqlite::Result<Vec<ProjectItem>> {
    let projects = json(projects)?;
    let only = only.map(json).transpose()?;
    let mut stmt = conn.prepare_cached(
        "SELECT node_id, project_id, content_id, fields, updated_at FROM project_item
         WHERE project_id IN (SELECT value FROM json_each(?1))
           AND (?2 IS NULL OR node_id IN (SELECT value FROM json_each(?2)))
         ORDER BY project_id, node_id",
    )?;
    let mut rows = stmt.query(params![projects, only])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let fields: String = row.get(3)?;
        items.push(ProjectItem {
            node_id: row.get(0)?,
            project_id: row.get(1)?,
            content_id: row.get(2)?,
            fields: serde_json::from_str(&fields).map_err(|e| bad_text(3, e))?,
            updated_at: row.get(4)?,
        });
    }
    Ok(items)
}

/// A list of keys as a JSON array, for `json_each`.
fn json(keys: &[String]) -> rusqlite::Result<String> {
    serde_json::to_string(keys).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

fn bad_text(
    column: usize,
    error: impl Into<Box<dyn std::error::Error + Send + Sync>>,
) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(column, Type::Text, error.into())
}

/// Where a Reader stopped for one scope.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub(crate) since: Option<String>,
    pub(crate) etag: Option<String>,
}

pub(crate) fn load_cursor(
    cache: &Writer,
    reader: &'static str,
    scope: String,
) -> Result<Cursor, DbError> {
    cache.call(move |c| {
        let cursor = c
            .query_row(
                "SELECT since, etag FROM read_cursor WHERE reader = ?1 AND scope = ?2",
                params![reader, scope],
                |r| {
                    Ok(Cursor {
                        since: r.get(0)?,
                        etag: r.get(1)?,
                    })
                },
            )
            .optional()?;
        Ok(cursor.unwrap_or_default())
    })
}

/// Whether a Reader ever finished a full read of `scope`: its cursor is saved only then.
pub(crate) fn has_cursor(
    cache: &Writer,
    reader: &'static str,
    scope: String,
) -> Result<bool, DbError> {
    cache.call(move |c| {
        let found = c
            .query_row(
                "SELECT 1 FROM read_cursor WHERE reader = ?1 AND scope = ?2",
                params![reader, scope],
                |_| Ok(()),
            )
            .optional()?;
        Ok(found.is_some())
    })
}

pub(crate) fn save_cursor(
    cache: &Writer,
    reader: &'static str,
    scope: String,
    cursor: Cursor,
) -> Result<(), DbError> {
    cache.call(move |c| {
        c.execute(
            "INSERT INTO read_cursor (reader, scope, since, etag) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (reader, scope) DO UPDATE SET since = excluded.since, etag = excluded.etag",
            params![reader, scope, cursor.since, cursor.etag],
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Storage;
    use crate::github::fake::scenario::issue;

    #[test]
    fn only_new_or_newer_issues_come_back_as_changed() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();

        let first = apply_issues(&storage.cache, vec![issue(1, 10), issue(2, 10)]).unwrap();
        assert_eq!(first.issues, ["I_1", "I_2"]);

        // Same copy again, an older copy, and a newer one.
        let mut older = issue(2, 5);
        older.title = "Stale".into();
        let again = apply_issues(&storage.cache, vec![issue(1, 10), older, issue(2, 20)]).unwrap();
        assert_eq!(again.issues, ["I_2"]);

        let title: String = storage
            .cache
            .call(|c| {
                c.query_row("SELECT title FROM issue WHERE node_id = 'I_2'", [], |r| {
                    r.get(0)
                })
            })
            .unwrap();
        assert_eq!(title, "Issue 2", "the stale copy did not overwrite");
    }

    #[test]
    fn only_new_or_newer_project_items_come_back_as_changed() {
        use crate::github::fake::scenario::project_item;
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let first =
            apply_project_items(&storage.cache, vec![project_item("P", 1, "Todo", 10)]).unwrap();
        assert_eq!(first.project_items, ["PVTI_P_1"]);
        let again = apply_project_items(
            &storage.cache,
            vec![
                project_item("P", 1, "Todo", 10),
                project_item("P", 1, "Stale", 5),
            ],
        )
        .unwrap();
        assert!(again.is_empty());
        let moved =
            apply_project_items(&storage.cache, vec![project_item("P", 1, "Done", 20)]).unwrap();
        assert_eq!(moved.project_items, ["PVTI_P_1"]);
    }

    #[test]
    fn only_issues_whose_links_changed_come_back() {
        use crate::github::fake::scenario::links;
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();

        let first = apply_links(
            &storage.cache,
            vec![links(1, &[2, 3], &[]), links(4, &[], &[])],
        )
        .unwrap();
        assert_eq!(
            first.links,
            ["I_1"],
            "an issue with no links and none stored is unchanged"
        );

        // Same links in another order: no change. Then a sub-issue removed and a blocker added.
        let same = apply_links(&storage.cache, vec![links(1, &[3, 2], &[])]).unwrap();
        assert!(same.is_empty());
        let moved = apply_links(&storage.cache, vec![links(1, &[2], &[5])]).unwrap();
        assert_eq!(moved.links, ["I_1"]);

        let stored: Vec<(String, String)> = storage
            .cache
            .call(|c| {
                let mut stmt =
                    c.prepare("SELECT kind, to_id FROM issue_link ORDER BY kind, to_id")?;
                stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect()
            })
            .unwrap();
        assert_eq!(
            stored,
            [
                ("blocked_by".to_string(), "I_5".to_string()),
                ("sub_issue".into(), "I_2".into())
            ]
        );
    }

    #[test]
    fn a_cursor_round_trips_per_reader_and_scope() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        assert_eq!(
            load_cursor(&storage.cache, "issues", "a/b".into()).unwrap(),
            Cursor::default()
        );
        assert!(!has_cursor(&storage.cache, "issues", "a/b".into()).unwrap());
        let cursor = Cursor {
            since: Some("2026-12-09T10:00:00Z".into()),
            etag: Some("\"1\"".into()),
        };
        save_cursor(&storage.cache, "issues", "a/b".into(), cursor.clone()).unwrap();
        assert_eq!(
            load_cursor(&storage.cache, "issues", "a/b".into()).unwrap(),
            cursor
        );
        assert!(has_cursor(&storage.cache, "issues", "a/b".into()).unwrap());
        save_cursor(&storage.cache, "links", "a/b".into(), Cursor::default()).unwrap();
        assert!(
            has_cursor(&storage.cache, "links", "a/b".into()).unwrap(),
            "an empty cursor still says a full read finished"
        );
        assert_eq!(
            load_cursor(&storage.cache, "issues", "a/c".into()).unwrap(),
            Cursor::default()
        );
    }
}
