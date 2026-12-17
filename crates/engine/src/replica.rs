//! The Replica: remote values in `cache.db`, pending mutations in the write queue (ADR-0008).
//!
//! It holds the remote side (`apply_issues`, the Readers' cursors), the reads for the UI's store
//! (`read_issues`, `read_project_items`), the write queue and the overlay of pending mutations on
//! Project items. The Sender (`send`) proposes and settles mutations.

pub(crate) mod comment_overlay;
pub(crate) mod overlay;
pub(crate) mod planning;
pub(crate) mod projects;
pub(crate) mod prs;
pub(crate) mod releases;
pub(crate) mod write_queue;

use std::collections::HashMap;

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, params};

use crate::db::{DbError, Writer};
use crate::model::{
    Comment, Issue, IssueState, ProjectField, ProjectFieldType, ProjectItem, ProjectView,
    ProjectWorkflow, RemoteIssue, RemoteIssueLinks, RemoteProject, RemoteProjectItem, RepoRef,
};

/// What a change to the cache touched, by entity, as `node_id`s. Becomes one `changed` event
/// per entity.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Changed {
    pub issues: Vec<String>,
    pub project_items: Vec<String>,
    /// Issues whose sub-issues or dependencies changed.
    pub links: Vec<String>,
    /// Projects whose title or fields were first read or changed.
    pub projects: Vec<String>,
    /// Issue comments written or edited.
    pub comments: Vec<String>,
    /// Inbox row keys whose thread, alert, read state or visibility changed.
    pub inbox: Vec<String>,
    /// Pull requests read, updated, or whose checks/reviews/comments changed.
    pub pull_requests: Vec<String>,
    /// Issues created in pard that GitHub confirmed: the temporary `node_id` they were shown
    /// with, and GitHub's. Both are also in `issues`.
    pub created: Vec<Created>,
    /// Projects created in pard that GitHub confirmed. Both ids are also in `projects`.
    pub created_projects: Vec<crate::send::projects::ProjectCreated>,
    /// Releases created, edited, published or synced (M10).
    pub releases: Vec<String>,
    /// Git tags synced or updated, as `owner/name:tag_name` keys (M10).
    pub tags: Vec<String>,
    /// Repository milestones synced or updated (M10).
    pub milestones: Vec<String>,
    /// On-demand release comparison cache keys updated (M10).
    pub release_comparisons: Vec<String>,
    /// On-demand generate-notes request ids updated (M10).
    pub release_notes: Vec<String>,
    /// Local release drafts confirmed by GitHub (temporary id -> real node_id / database_id).
    pub created_releases: Vec<crate::releases::ReleaseCreated>,
    /// Typed release lifecycle transitions for M8 (Inbox).
    pub release_transitions: Vec<crate::releases::ReleaseTransition>,
    /// Actions workflows (`repo:id`) that were read or updated.
    pub actions_workflows: Vec<String>,
    /// Actions workflow runs (`repo:run_id`) that were read or updated.
    pub actions_runs: Vec<String>,
    /// Actions command statuses (`action_id`) that changed.
    pub actions_commands: Vec<String>,
    /// Actions run transitions (failed / stuck) for M8 Inbox.
    pub actions_transitions: Vec<String>,
    /// Pard projects saved, deleted or reordered (ADR-0013).
    pub pard_projects: Vec<String>,
    /// Repositories (`owner/name`) whose planning definitions were first read, changed or
    /// dropped.
    pub planning: Vec<String>,
    /// The project sync turned on or off, or its status changed (ADR-0013).
    pub project_sync: Vec<String>,
}

/// An issue created in pard took GitHub's `node_id` (ADR-0008 decision 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub temporary_id: String,
    pub node_id: String,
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
    /// Project `node_id`s whose title or fields changed: fetch them as Projects.
    Projects,
    /// Comment `node_id`s written or edited: fetch them as comments.
    Comments,
    /// Inbox row keys whose thread, alert, read state or visibility changed.
    Inbox,
    /// Release `node_id`s: fetch them as releases (M10).
    Releases,
    /// Tag keys (`owner/name:tag`): fetch them as tags (M10).
    Tags,
    /// Milestone `node_id`s: fetch them as milestones (M10).
    Milestones,
    /// Release comparison cache keys updated by `advance` (M10).
    ReleaseComparisons,
    /// Generate-notes request ids updated by `advance` (M10).
    ReleaseNotes,
    /// Actions workflows (`repo:id`).
    ActionsWorkflows,
    /// Actions runs (`repo:run_id`).
    ActionsRuns,
    /// Actions command acceptance statuses (`action_id`).
    ActionsCommands,
    /// Actions run transitions (failed / stuck) for M8 Inbox.
    ActionsTransitions,
    /// Pull request `node_id`s read or updated: fetch them as pull requests.
    PullRequests,
    /// Pard project ids saved, deleted or reordered: the answer is the whole list, in order.
    PardProjects,
    /// Repositories (`owner/name`) whose planning definitions changed: fetch them.
    Planning,
    /// The project sync (`project_sync`): its repository and status.
    ProjectSync,
}

impl Changed {
    /// One `changed { entity, ids }` per entity that changed, in a fixed order.
    pub fn by_entity(&self) -> impl Iterator<Item = (Entity, &[String])> {
        [
            (Entity::Projects, self.projects.as_slice()),
            (Entity::Issues, self.issues.as_slice()),
            (Entity::Comments, self.comments.as_slice()),
            (Entity::ProjectItems, self.project_items.as_slice()),
            (Entity::Links, self.links.as_slice()),
            (Entity::Inbox, self.inbox.as_slice()),
            (Entity::Releases, self.releases.as_slice()),
            (Entity::Tags, self.tags.as_slice()),
            (Entity::Milestones, self.milestones.as_slice()),
            (
                Entity::ReleaseComparisons,
                self.release_comparisons.as_slice(),
            ),
            (Entity::ReleaseNotes, self.release_notes.as_slice()),
            (Entity::ActionsWorkflows, self.actions_workflows.as_slice()),
            (Entity::ActionsRuns, self.actions_runs.as_slice()),
            (Entity::ActionsCommands, self.actions_commands.as_slice()),
            (
                Entity::ActionsTransitions,
                self.actions_transitions.as_slice(),
            ),
            (Entity::PullRequests, self.pull_requests.as_slice()),
            (Entity::PardProjects, self.pard_projects.as_slice()),
            (Entity::Planning, self.planning.as_slice()),
            (Entity::ProjectSync, self.project_sync.as_slice()),
        ]
        .into_iter()
        .filter(|(_, ids)| !ids.is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.issues.is_empty()
            && self.project_items.is_empty()
            && self.links.is_empty()
            && self.projects.is_empty()
            && self.comments.is_empty()
            && self.inbox.is_empty()
            && self.pull_requests.is_empty()
            && self.created.is_empty()
            && self.created_projects.is_empty()
            && self.releases.is_empty()
            && self.tags.is_empty()
            && self.milestones.is_empty()
            && self.release_comparisons.is_empty()
            && self.release_notes.is_empty()
            && self.created_releases.is_empty()
            && self.release_transitions.is_empty()
            && self.actions_workflows.is_empty()
            && self.actions_runs.is_empty()
            && self.actions_commands.is_empty()
            && self.actions_transitions.is_empty()
            && self.pard_projects.is_empty()
            && self.planning.is_empty()
            && self.project_sync.is_empty()
    }

    /// Keeps each id once per entity, in first-seen order.
    pub(crate) fn dedup(&mut self) {
        for ids in [
            &mut self.issues,
            &mut self.project_items,
            &mut self.links,
            &mut self.projects,
            &mut self.comments,
            &mut self.inbox,
            &mut self.releases,
            &mut self.tags,
            &mut self.milestones,
            &mut self.release_comparisons,
            &mut self.release_notes,
            &mut self.actions_workflows,
            &mut self.actions_runs,
            &mut self.actions_commands,
            &mut self.actions_transitions,
            &mut self.pull_requests,
            &mut self.pard_projects,
            &mut self.planning,
            &mut self.project_sync,
        ] {
            let mut seen = std::collections::HashSet::new();
            ids.retain(|id| seen.insert(id.clone()));
        }
        let mut seen = std::collections::HashSet::new();
        self.created.retain(|c| seen.insert(c.temporary_id.clone()));
        let mut seen = std::collections::HashSet::new();
        self.created_projects
            .retain(|c| seen.insert(c.temporary_id.clone()));
        let mut seen = std::collections::HashSet::new();
        self.created_releases
            .retain(|c| seen.insert(c.temporary_id.clone()));
    }

    pub(crate) fn extend(&mut self, other: Changed) {
        self.issues.extend(other.issues);
        self.project_items.extend(other.project_items);
        self.links.extend(other.links);
        self.projects.extend(other.projects);
        self.comments.extend(other.comments);
        self.inbox.extend(other.inbox);
        self.pull_requests.extend(other.pull_requests);
        self.created.extend(other.created);
        self.created_projects.extend(other.created_projects);
        self.releases.extend(other.releases);
        self.tags.extend(other.tags);
        self.milestones.extend(other.milestones);
        self.release_comparisons.extend(other.release_comparisons);
        self.release_notes.extend(other.release_notes);
        self.created_releases.extend(other.created_releases);
        self.release_transitions.extend(other.release_transitions);
        self.actions_workflows.extend(other.actions_workflows);
        self.actions_runs.extend(other.actions_runs);
        self.actions_commands.extend(other.actions_commands);
        self.actions_transitions.extend(other.actions_transitions);
        self.planning.extend(other.planning);
        self.pard_projects.extend(other.pard_projects);
        self.project_sync.extend(other.project_sync);
    }
}

/// When a copy from GitHub replaces the stored row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Newer {
    /// A read: only a newer copy (ADR-0005 point 6), so a repeat makes no event.
    Strictly,
    /// The answer to pard's own write: also a copy with the same date. GitHub's `updatedAt`
    /// counts whole seconds, so two writes in one second share it, and the later answer is the
    /// one to keep (seen in `scripts/proof/set_item_field.rs`).
    OrSame,
}

impl Newer {
    fn operator(self) -> &'static str {
        match self {
            Newer::Strictly => ">",
            Newer::OrSame => ">=",
        }
    }
}

/// Writes issues read from GitHub, in one transaction. A row changes only if the copy is newer
/// than the stored one (ADR-0005 point 6), and only the rows that changed come back.
pub(crate) fn apply_issues(cache: &Writer, issues: Vec<RemoteIssue>) -> Result<Changed, DbError> {
    upsert_issues(cache, issues, Newer::Strictly)
}

pub(crate) fn upsert_issues(
    cache: &Writer,
    issues: Vec<RemoteIssue>,
    newer: Newer,
) -> Result<Changed, DbError> {
    upsert_issues_with(cache, issues, newer, false)
}

/// Writes the issues a Project's items carried as their content: GitHub's answer there has no
/// planning, so an issue already stored keeps the planning it has.
pub(crate) fn apply_content_issues(
    cache: &Writer,
    issues: Vec<RemoteIssue>,
) -> Result<Changed, DbError> {
    upsert_issues_with(cache, issues, Newer::Strictly, true)
}

/// What a write's answer stored by the build before planning existed brings: the issue's fields
/// but no word about planning, so the stored planning stays. The row keeps its stored
/// `updated_at` (a new row gets the epoch), so the issues Reader's copy of the answer's own
/// `updated_at` is still newer and brings the planning (`Newer::Strictly` would hide it behind a
/// row written at that date).
pub(crate) fn apply_answer_without_planning(
    cache: &Writer,
    issue: RemoteIssue,
) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let row: Option<String> = c
            .query_row(
                "INSERT INTO issue
                     (node_id, repo, number, title, body, state, labels, assignees, updated_at,
                      planning)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '1970-01-01T00:00:00Z', ?9)
                 ON CONFLICT (node_id) DO UPDATE SET
                     repo = excluded.repo, number = excluded.number, title = excluded.title,
                     body = excluded.body, state = excluded.state, labels = excluded.labels,
                     assignees = excluded.assignees
                 WHERE ?10 >= issue.updated_at
                 RETURNING node_id",
                params![
                    issue.node_id,
                    issue.repo.full_name(),
                    i64::try_from(issue.number).unwrap_or(i64::MAX),
                    issue.title,
                    issue.body,
                    issue.state.as_str(),
                    to_json(&issue.labels)?,
                    to_json(&issue.assignees)?,
                    to_json(&issue.planning)?,
                    issue.updated_at,
                ],
                |r| r.get(0),
            )
            .optional()?;
        Ok(Changed {
            issues: row.into_iter().collect(),
            ..Changed::default()
        })
    })
}

fn upsert_issues_with(
    cache: &Writer,
    issues: Vec<RemoteIssue>,
    newer: Newer,
    keep_planning: bool,
) -> Result<Changed, DbError> {
    if issues.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        {
            let mut upsert = tx.prepare_cached(&format!(
                "INSERT INTO issue
                     (node_id, repo, number, title, body, state, labels, assignees, updated_at,
                      planning)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT (node_id) DO UPDATE SET
                     repo = excluded.repo, number = excluded.number, title = excluded.title,
                     body = excluded.body, state = excluded.state, labels = excluded.labels,
                     assignees = excluded.assignees, updated_at = excluded.updated_at,
                     planning = {}
                 WHERE excluded.updated_at {} issue.updated_at
                 RETURNING node_id",
                if keep_planning {
                    "issue.planning"
                } else {
                    "excluded.planning"
                },
                newer.operator()
            ))?;
            for issue in issues {
                let planning = to_json(&issue.planning)?;
                let labels = to_json(&issue.labels)?;
                let assignees = to_json(&issue.assignees)?;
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
                            assignees,
                            issue.updated_at,
                            planning,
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

/// Writes comments read from GitHub, with the same rule as [`apply_issues`]: a row changes only
/// if the copy is newer (an edit moves `updated_at`), and only those come back.
pub(crate) fn apply_comments(cache: &Writer, comments: Vec<Comment>) -> Result<Changed, DbError> {
    upsert_comments(cache, comments, Newer::Strictly)
}

pub(crate) fn upsert_comments(
    cache: &Writer,
    comments: Vec<Comment>,
    newer: Newer,
) -> Result<Changed, DbError> {
    if comments.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        {
            let mut upsert = tx.prepare_cached(&format!(
                "INSERT INTO comment
                     (node_id, database_id, repo, issue_number, author_login, author_avatar_url,
                      body, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT (node_id) DO UPDATE SET
                     database_id = excluded.database_id, repo = excluded.repo,
                     issue_number = excluded.issue_number, author_login = excluded.author_login,
                     author_avatar_url = excluded.author_avatar_url, body = excluded.body,
                     created_at = excluded.created_at, updated_at = excluded.updated_at
                 WHERE excluded.updated_at {} comment.updated_at
                 RETURNING node_id",
                newer.operator()
            ))?;
            for comment in comments {
                let row: Option<String> = upsert
                    .query_row(
                        params![
                            comment.node_id,
                            i64::try_from(comment.database_id).unwrap_or(i64::MAX),
                            comment.repo.full_name(),
                            i64::try_from(comment.issue_number).unwrap_or(i64::MAX),
                            comment.author_login,
                            comment.author_avatar_url,
                            comment.body,
                            comment.created_at,
                            comment.updated_at,
                        ],
                        |r| r.get(0),
                    )
                    .optional()?;
                changed.extend(row);
            }
        }
        tx.commit()?;
        Ok(Changed {
            comments: changed,
            ..Changed::default()
        })
    })
}

/// Takes a comment out of the cache: GitHub confirmed its delete. Reads never do this, since
/// GitHub's list says nothing of deleted comments (architecture.md › Sync).
pub(crate) fn delete_comment(cache: &Writer, node_id: String) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let rows = c.execute("DELETE FROM comment WHERE node_id = ?1", [&node_id])?;
        Ok(Changed {
            comments: if rows > 0 { vec![node_id] } else { vec![] },
            ..Changed::default()
        })
    })
}

/// One comment as GitHub last gave it, whatever the chosen sources.
pub(crate) fn read_comment(conn: &Connection, node_id: &str) -> rusqlite::Result<Option<Comment>> {
    let mut found = comments_where(conn, "node_id = ?1", params![node_id])?;
    Ok(found.pop())
}

/// The comments of `repo#issue_number` by `login` with exactly `body`, created at or after
/// `since`, oldest first: what a post whose answer was lost would have made.
pub(crate) fn find_posted(
    conn: &Connection,
    repo: &RepoRef,
    issue_number: u64,
    login: &str,
    body: &str,
    since: &str,
) -> rusqlite::Result<Vec<Comment>> {
    comments_where(
        conn,
        "repo = ?1 AND issue_number = ?2 AND author_login = ?3 AND body = ?4 AND created_at >= ?5",
        params![
            repo.full_name(),
            i64::try_from(issue_number).unwrap_or(i64::MAX),
            login,
            body,
            since
        ],
    )
}

/// The issue `node_id` names, as `(repository, number)`, if the cache has it.
pub(crate) fn issue_place(
    conn: &Connection,
    node_id: &str,
) -> rusqlite::Result<Option<(RepoRef, u64)>> {
    conn.query_row(
        "SELECT repo, number FROM issue WHERE node_id = ?1",
        [node_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
    )
    .optional()?
    .map(|(repo, number)| {
        let repo = repo
            .split_once('/')
            .map(|(owner, name)| RepoRef::new(owner, name))
            .ok_or_else(|| bad_text(0, format!("{repo} is not owner/name")))?;
        Ok((repo, u64::try_from(number).unwrap_or(0)))
    })
    .transpose()
}

/// The avatar GitHub gave `login` on any cached comment; empty when there is none.
pub(crate) fn avatar_of(conn: &Connection, login: &str) -> rusqlite::Result<String> {
    Ok(conn
        .query_row(
            "SELECT author_avatar_url FROM comment WHERE author_login = ?1
               AND author_avatar_url <> '' LIMIT 1",
            [login],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_default())
}

/// The color GitHub gave `label_name` (case-insensitive) on any cached issue of `repo`; empty
/// when unknown.
pub(crate) fn label_color_of(
    conn: &Connection,
    repo: &RepoRef,
    label_name: &str,
) -> rusqlite::Result<String> {
    let mut stmt =
        conn.prepare_cached("SELECT labels FROM issue WHERE repo = ?1 AND labels <> '[]'")?;
    let mut rows = stmt.query([repo.full_name()])?;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        if let Ok(labels) = serde_json::from_str::<Vec<crate::model::Label>>(&raw)
            && let Some(found) = labels
                .into_iter()
                .find(|l| l.name.eq_ignore_ascii_case(label_name) && !l.color.is_empty())
        {
            return Ok(found.color);
        }
    }
    Ok(String::new())
}

/// The avatar GitHub gave `login` (case-insensitive) on any cached issue assignee or comment;
/// empty when unknown.
pub(crate) fn assignee_avatar_of(conn: &Connection, login: &str) -> rusqlite::Result<String> {
    let from_comment = avatar_of(conn, login)?;
    if !from_comment.is_empty() {
        return Ok(from_comment);
    }
    let mut stmt = conn.prepare_cached("SELECT assignees FROM issue WHERE assignees <> '[]'")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        if let Ok(assignees) = serde_json::from_str::<Vec<crate::model::Assignee>>(&raw)
            && let Some(found) = assignees
                .into_iter()
                .find(|a| a.login.eq_ignore_ascii_case(login) && !a.avatar_url.is_empty())
        {
            return Ok(found.avatar_url);
        }
    }
    Ok(String::new())
}

fn comments_where(
    conn: &Connection,
    filter: &str,
    params: impl rusqlite::Params,
) -> rusqlite::Result<Vec<Comment>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT node_id, database_id, repo, issue_number, author_login, author_avatar_url, body,
                created_at, updated_at
         FROM comment WHERE {filter} ORDER BY created_at, database_id"
    ))?;
    let mut rows = stmt.query(params)?;
    let mut comments = Vec::new();
    while let Some(row) = rows.next()? {
        comments.push(comment_row(row)?);
    }
    Ok(comments)
}

/// Writes Project items read from GitHub, with the same rule as [`apply_issues`]: a row changes
/// only if the copy is newer, and only those come back.
pub(crate) fn apply_project_items(
    cache: &Writer,
    items: Vec<RemoteProjectItem>,
) -> Result<Changed, DbError> {
    upsert_project_items(cache, items, Newer::Strictly)
}

pub(crate) fn upsert_project_items(
    cache: &Writer,
    items: Vec<RemoteProjectItem>,
    newer: Newer,
) -> Result<Changed, DbError> {
    if items.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        {
            let mut upsert = tx.prepare_cached(&format!(
                "INSERT INTO project_item (node_id, project_id, content_id, fields, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (node_id) DO UPDATE SET
                     project_id = excluded.project_id, content_id = excluded.content_id,
                     fields = excluded.fields, updated_at = excluded.updated_at
                 WHERE excluded.updated_at {} project_item.updated_at
                 RETURNING node_id",
                newer.operator()
            ))?;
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

/// Which issues the chosen sources hold: those of `?1`'s repositories, and those that are the
/// content of an item of `?2`'s Projects, whatever their repository. `?3` narrows to some ids.
const CHOSEN_ISSUES: &str = "(i.repo IN (SELECT value FROM json_each(?1))
     OR i.node_id IN (SELECT content_id FROM project_item
                      WHERE project_id IN (SELECT value FROM json_each(?2))
                        AND content_id IS NOT NULL))
    AND (?3 IS NULL OR i.node_id IN (SELECT value FROM json_each(?3)))";

/// The issues of `repos` (as `owner/name`) and of the items of `projects`, with their links, in
/// repository and number order. With `only`, just those `node_id`s; an id not in the cache or
/// outside the chosen sources is left out.
pub(crate) fn read_issues(
    conn: &Connection,
    repos: &[String],
    projects: &[String],
    only: Option<&[String]>,
) -> rusqlite::Result<Vec<Issue>> {
    let repos = json(repos)?;
    let projects = json(projects)?;
    let only = only.map(json).transpose()?;
    let mut links: HashMap<String, (Vec<String>, Vec<String>)> = HashMap::new();
    {
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT l.from_id, l.kind, l.to_id FROM issue_link l
             JOIN issue i ON i.node_id = l.from_id
             WHERE {CHOSEN_ISSUES}
             ORDER BY l.from_id, l.kind, l.to_id"
        ))?;
        let mut rows = stmt.query(params![repos, projects, only])?;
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
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT i.node_id, i.repo, i.number, i.title, i.body, i.state, i.labels, i.assignees,
                i.updated_at, i.planning
         FROM issue i
         WHERE {CHOSEN_ISSUES}
         ORDER BY i.repo, i.number"
    ))?;
    let mut rows = stmt.query(params![repos, projects, only])?;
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
        let assignees: String = row.get(7)?;
        let planning: String = row.get(9)?;
        let (sub_issues, blocked_by) = links.remove(&node_id).unwrap_or_default();
        issues.push(Issue {
            node_id,
            repo,
            number: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
            title: row.get(3)?,
            body: row.get(4)?,
            state,
            labels: serde_json::from_str(&labels).map_err(|e| bad_text(6, e))?,
            assignees: serde_json::from_str(&assignees).map_err(|e| bad_text(7, e))?,
            updated_at: row.get(8)?,
            planning: serde_json::from_str(&planning).map_err(|e| bad_text(9, e))?,
            sub_issues,
            blocked_by,
            write: None,
        });
    }
    Ok(issues)
}

/// One issue as GitHub last gave it, whatever the chosen sources; `None` when the cache does not
/// have it.
pub(crate) fn read_issue(
    conn: &Connection,
    node_id: &str,
) -> rusqlite::Result<Option<RemoteIssue>> {
    conn.query_row(
        "SELECT node_id, repo, number, title, body, state, labels, assignees, updated_at, planning
         FROM issue WHERE node_id = ?1",
        [node_id],
        |row| {
            let repo: String = row.get(1)?;
            let repo = repo
                .split_once('/')
                .map(|(owner, name)| RepoRef::new(owner, name))
                .ok_or_else(|| bad_text(1, format!("{repo} is not owner/name")))?;
            let labels: String = row.get(6)?;
            let assignees: String = row.get(7)?;
            let planning: String = row.get(9)?;
            Ok(RemoteIssue {
                node_id: row.get(0)?,
                repo,
                number: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                title: row.get(3)?,
                body: row.get(4)?,
                state: match row.get_ref(5)?.as_str()? {
                    "open" => IssueState::Open,
                    _ => IssueState::Closed,
                },
                labels: serde_json::from_str(&labels).map_err(|e| bad_text(6, e))?,
                assignees: serde_json::from_str(&assignees).map_err(|e| bad_text(7, e))?,
                updated_at: row.get(8)?,
                planning: serde_json::from_str(&planning).map_err(|e| bad_text(9, e))?,
            })
        },
    )
    .optional()
}

/// The comments of `repos` (as `owner/name`), by issue and then oldest first. With `only`, just
/// those `node_id`s; an id not in the cache or outside the chosen repositories is left out.
pub(crate) fn read_comments(
    conn: &Connection,
    repos: &[String],
    only: Option<&[String]>,
) -> rusqlite::Result<Vec<Comment>> {
    let repos = json(repos)?;
    let only = only.map(json).transpose()?;
    let mut stmt = conn.prepare_cached(
        "SELECT node_id, database_id, repo, issue_number, author_login, author_avatar_url, body,
                created_at, updated_at
         FROM comment
         WHERE repo IN (SELECT value FROM json_each(?1))
           AND (?2 IS NULL OR node_id IN (SELECT value FROM json_each(?2)))
         ORDER BY repo, issue_number, created_at, database_id",
    )?;
    let mut rows = stmt.query(params![repos, only])?;
    let mut comments = Vec::new();
    while let Some(row) = rows.next()? {
        comments.push(comment_row(row)?);
    }
    Ok(comments)
}

/// A `comment` row selected as `node_id, database_id, repo, issue_number, author_login,
/// author_avatar_url, body, created_at, updated_at`.
fn comment_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Comment> {
    let repo: String = row.get(2)?;
    let repo = repo
        .split_once('/')
        .map(|(owner, name)| RepoRef::new(owner, name))
        .ok_or_else(|| bad_text(2, format!("{repo} is not owner/name")))?;
    Ok(Comment {
        node_id: row.get(0)?,
        database_id: u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
        repo,
        issue_number: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
        author_login: row.get(4)?,
        author_avatar_url: row.get(5)?,
        body: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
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
            write: None,
        });
    }
    Ok(items)
}

/// One Project item as GitHub last gave it, whatever the chosen sources; `None` when the cache
/// does not have it.
pub(crate) fn read_item(conn: &Connection, node_id: &str) -> rusqlite::Result<Option<ProjectItem>> {
    conn.query_row(
        "SELECT node_id, project_id, content_id, fields, updated_at FROM project_item
         WHERE node_id = ?1",
        [node_id],
        |row| {
            let fields: String = row.get(3)?;
            Ok(ProjectItem {
                node_id: row.get(0)?,
                project_id: row.get(1)?,
                content_id: row.get(2)?,
                fields: serde_json::from_str(&fields).map_err(|e| bad_text(3, e))?,
                updated_at: row.get(4)?,
                write: None,
            })
        },
    )
    .optional()
}

/// The `node_id` of the item of `project_id` whose content is the issue `issue_id`, if the
/// cache has one.
pub(crate) fn item_of_issue(
    conn: &Connection,
    project_id: &str,
    issue_id: &str,
) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT node_id FROM project_item WHERE project_id = ?1 AND content_id = ?2
         ORDER BY node_id LIMIT 1",
        [project_id, issue_id],
        |r| r.get(0),
    )
    .optional()
}

/// Replaces a Project's title and fields with the ones read, in one transaction. Comes back as
/// changed only when the Project was never read or something differs, field order included.
pub(crate) fn apply_project(cache: &Writer, project: RemoteProject) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let tx = c.transaction()?;
        if read_project(&tx, &project.id)?.as_ref() == Some(&project) {
            return Ok(Changed::default());
        }
        tx.execute(
            "INSERT INTO project
                 (id, title, repositories, workflows, url, readme, short_description, views)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (id) DO UPDATE SET
                 title = excluded.title, repositories = excluded.repositories,
                 workflows = excluded.workflows, url = excluded.url, readme = excluded.readme,
                 short_description = excluded.short_description, views = excluded.views",
            params![
                project.id,
                project.title,
                to_json(&project.repositories)?,
                to_json(&project.workflows)?,
                project.url,
                project.readme,
                project.short_description,
                to_json(&project.views)?
            ],
        )?;
        tx.execute(
            "DELETE FROM project_field WHERE project_id = ?1",
            [&project.id],
        )?;
        for (position, field) in project.fields.iter().enumerate() {
            tx.execute(
                "INSERT INTO project_field
                     (project_id, position, field_id, name, data_type, options, iterations)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    project.id,
                    i64::try_from(position).unwrap_or(i64::MAX),
                    field.id,
                    field.name,
                    field.data_type.as_str(),
                    to_json(&field.options)?,
                    to_json(&field.iterations)?,
                ],
            )?;
        }
        tx.commit()?;
        Ok(Changed {
            projects: vec![project.id],
            ..Changed::default()
        })
    })
}

/// Replaces only the workflows of each Project already in the cache (Issue #35). A Project whose
/// workflows are the same, or that was never read, is left alone; only those that differ come
/// back as changed.
pub(crate) fn apply_project_workflows(
    cache: &Writer,
    read: Vec<(String, Vec<ProjectWorkflow>)>,
) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = Changed::default();
        for (id, workflows) in read {
            let stored: Option<String> = tx
                .query_row("SELECT workflows FROM project WHERE id = ?1", [&id], |r| {
                    r.get(0)
                })
                .optional()?;
            let Some(stored) = stored else {
                continue;
            };
            let same = serde_json::from_str::<Vec<ProjectWorkflow>>(&stored)
                .is_ok_and(|stored| stored == workflows);
            if same {
                continue;
            }
            tx.execute(
                "UPDATE project SET workflows = ?2 WHERE id = ?1",
                params![id, to_json(&workflows)?],
            )?;
            changed.projects.push(id);
        }
        tx.commit()?;
        Ok(changed)
    })
}

/// A Project's title and fields as last read, or `None` if they were never read.
pub(crate) fn read_project(conn: &Connection, id: &str) -> rusqlite::Result<Option<RemoteProject>> {
    type Row = (
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
    );
    let row: Option<Row> = conn
        .query_row(
            "SELECT title, repositories, workflows, url, readme, short_description, views
             FROM project WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()?;
    let Some((title, repositories, workflows, url, readme, short_description, views)) = row else {
        return Ok(None);
    };
    let views: Vec<ProjectView> = serde_json::from_str(&views).map_err(|e| bad_text(6, e))?;
    let repositories: Vec<RepoRef> =
        serde_json::from_str(&repositories).map_err(|e| bad_text(1, e))?;
    let workflows: Vec<ProjectWorkflow> =
        serde_json::from_str(&workflows).map_err(|e| bad_text(2, e))?;
    let mut stmt = conn.prepare_cached(
        "SELECT field_id, name, data_type, options, iterations FROM project_field
         WHERE project_id = ?1 ORDER BY position",
    )?;
    let mut rows = stmt.query([id])?;
    let mut fields = Vec::new();
    while let Some(row) = rows.next()? {
        let data_type: String = row.get(2)?;
        let options: String = row.get(3)?;
        let iterations: String = row.get(4)?;
        fields.push(ProjectField {
            id: row.get(0)?,
            name: row.get(1)?,
            data_type: ProjectFieldType::parse(&data_type)
                .ok_or_else(|| bad_text(2, format!("{data_type} is not a field type")))?,
            options: serde_json::from_str(&options).map_err(|e| bad_text(3, e))?,
            iterations: serde_json::from_str(&iterations).map_err(|e| bad_text(4, e))?,
        });
    }
    Ok(Some(RemoteProject {
        id: id.to_string(),
        title,
        fields,
        repositories,
        workflows,
        url,
        readme,
        short_description,
        views,
    }))
}

/// A list of keys as a JSON array, for `json_each`.
fn json(keys: &[String]) -> rusqlite::Result<String> {
    to_json(keys)
}

fn to_json<T: serde::Serialize + ?Sized>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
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
    /// The page `etag` belongs to, when it is not page 1: the issues and comments Readers keep
    /// the last page's ETag (architecture.md › Sync).
    pub(crate) etag_page: Option<u32>,
}

pub(crate) fn load_cursor(
    cache: &Writer,
    reader: &'static str,
    scope: String,
) -> Result<Cursor, DbError> {
    cache.call(move |c| {
        let cursor = c
            .query_row(
                "SELECT since, etag, etag_page FROM read_cursor WHERE reader = ?1 AND scope = ?2",
                params![reader, scope],
                |r| {
                    Ok(Cursor {
                        since: r.get(0)?,
                        etag: r.get(1)?,
                        etag_page: r.get(2)?,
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

/// How many open issues of the repository `repo` (its full name) `cache.db` holds.
pub(crate) fn open_issue_count(cache: &Writer, repo: String) -> Result<usize, DbError> {
    cache.call(move |c| {
        c.query_row(
            "SELECT COUNT(*) FROM issue WHERE repo = ?1 AND state = ?2",
            params![repo, IssueState::Open.as_str()],
            |r| r.get::<_, i64>(0),
        )
        .map(|count| usize::try_from(count).unwrap_or(0))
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
            "INSERT INTO read_cursor (reader, scope, since, etag, etag_page)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (reader, scope) DO UPDATE SET
                 since = excluded.since, etag = excluded.etag, etag_page = excluded.etag_page",
            params![reader, scope, cursor.since, cursor.etag, cursor.etag_page],
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Storage;
    use crate::github::fake::scenario::issue;

    /// ADR-0008 decision 1: each id once. A comment edited while a read pages through the list
    /// shows up on two pages.
    #[test]
    fn dedup_keeps_each_id_once_in_every_entity() {
        let twice = |ids: &[&str]| -> Vec<String> {
            ids.iter().chain(ids).map(|id| (*id).to_string()).collect()
        };
        let mut changed = Changed {
            issues: twice(&["I_1", "I_2"]),
            project_items: twice(&["PVTI_1"]),
            links: twice(&["I_3"]),
            projects: twice(&["PVT_1"]),
            comments: twice(&["IC_1", "IC_2"]),
            inbox: twice(&["101"]),
            pull_requests: twice(&["PR_1"]),
            pard_projects: twice(&["pp_1"]),
            ..Changed::default()
        };

        changed.dedup();

        assert_eq!(
            changed,
            Changed {
                issues: vec!["I_1".into(), "I_2".into()],
                project_items: vec!["PVTI_1".into()],
                links: vec!["I_3".into()],
                projects: vec!["PVT_1".into()],
                comments: vec!["IC_1".into(), "IC_2".into()],
                inbox: vec!["101".into()],
                pull_requests: vec!["PR_1".into()],
                pard_projects: vec!["pp_1".into()],
                ..Changed::default()
            }
        );
    }

    #[test]
    fn extend_carries_the_pard_projects_and_the_project_sync() {
        let mut changed = Changed::default();
        changed.extend(Changed {
            pard_projects: vec!["pp_1".into()],
            project_sync: vec!["project_sync".into()],
            ..Changed::default()
        });
        assert_eq!(changed.pard_projects, ["pp_1"]);
        assert_eq!(changed.project_sync, ["project_sync"]);
        assert_eq!(
            changed
                .by_entity()
                .map(|(entity, _)| entity)
                .collect::<Vec<_>>(),
            [Entity::PardProjects, Entity::ProjectSync]
        );
    }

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
    fn a_comment_edited_later_is_updated_in_place() {
        use crate::github::fake::scenario::comment;
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let first =
            apply_comments(&storage.cache, vec![comment(1, 3, 10), comment(2, 3, 11)]).unwrap();
        assert_eq!(first.comments, ["IC_1", "IC_2"]);

        // The same copy, an older one, then the edit.
        let mut stale = comment(1, 3, 5);
        stale.body = "Stale".into();
        assert!(
            apply_comments(&storage.cache, vec![comment(1, 3, 10), stale])
                .unwrap()
                .is_empty()
        );
        let mut edited = comment(1, 3, 10);
        edited.body = "Edited".into();
        edited.updated_at = crate::github::fake::scenario::at(30);
        let again = apply_comments(&storage.cache, vec![edited]).unwrap();
        assert_eq!(again.comments, ["IC_1"]);

        let stored = storage
            .cache
            .call(|c| read_comments(c, &["kuxyy/pard".to_string()], None))
            .unwrap();
        assert_eq!(stored.len(), 2, "updated in place, not added");
        assert_eq!(stored[0].body, "Edited");
        assert_eq!(stored[0].created_at, crate::github::fake::scenario::at(10));
        assert!(
            storage
                .cache
                .call(|c| read_comments(c, &["kuxyy/other".to_string()], None))
                .unwrap()
                .is_empty(),
            "only the chosen repositories"
        );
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
    fn a_project_comes_back_as_changed_only_when_first_read_or_different() {
        use crate::github::fake::scenario::{iteration, project, single_select};
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let read = |storage: &Storage| storage.cache.call(|c| read_project(c, "P")).unwrap();
        assert_eq!(read(&storage), None, "never read");

        let first = project(
            "P",
            "Roadmap",
            vec![
                single_select("Status", &["Todo", "Done"]),
                iteration("Ciclo", 2),
            ],
        );
        let changed = apply_project(&storage.cache, first.clone()).unwrap();
        assert_eq!(changed.projects, ["P"]);
        assert_eq!(read(&storage), Some(first.clone()), "round-trips in order");
        assert!(
            apply_project(&storage.cache, first.clone())
                .unwrap()
                .is_empty()
        );

        let mut reordered = first.clone();
        reordered.fields.reverse();
        assert_eq!(
            apply_project(&storage.cache, reordered.clone())
                .unwrap()
                .projects,
            ["P"]
        );
        assert_eq!(read(&storage), Some(reordered));
        let mut fewer = first;
        fewer.fields.truncate(1);
        apply_project(&storage.cache, fewer.clone()).unwrap();
        assert_eq!(read(&storage), Some(fewer), "a removed field is gone");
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
            etag_page: Some(3),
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
