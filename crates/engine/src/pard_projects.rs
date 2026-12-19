//! Pard projects (ADR-0013): saved groupings of repositories, or of a repository narrowed to one
//! label, that live on the user's side in `state.db`. A project holds no status, priority or
//! milestone, so deleting one never loses work.
//!
//! The rows are ready to sync later without a migration of meaning: each project keeps an
//! `updated_at` that moves only when its content changes, the order keeps its own, and a delete
//! leaves a tombstone (`deleted_at`) that never shows in the snapshot.

use std::collections::HashSet;
use std::sync::Arc;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::clock::Timestamp;
use crate::db::{DbError, Writer};
use crate::ids::IdGenerator;
use crate::model::RepoRef;
use crate::replica::Changed;

/// The longest name a project can have, in characters.
pub const NAME_MAX_CHARS: usize = 80;

/// The icon a project is drawn with: a closed set of plain names the UI maps to drawings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectIcon {
    #[default]
    Cube,
    Rocket,
    Bolt,
    Bug,
    Book,
    Globe,
    Terminal,
    Palette,
    Wrench,
    Flask,
    Star,
    Heart,
}

/// What a project holds from one repository: all of it, or only the issues with one label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSource {
    pub repo: RepoRef,
    /// `None` is the whole repository.
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PardProject {
    pub id: String,
    pub name: String,
    pub icon: ProjectIcon,
    pub sources: Vec<ProjectSource>,
}

/// What the user typed. Without an `id` it makes a new project at the end of the order; with one
/// it replaces that project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PardProjectDraft {
    pub id: Option<String>,
    pub name: String,
    pub icon: ProjectIcon,
    pub sources: Vec<ProjectSource>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub id: String,
    pub changed: Changed,
}

impl ProjectIcon {
    pub const ALL: [ProjectIcon; 12] = [
        ProjectIcon::Cube,
        ProjectIcon::Rocket,
        ProjectIcon::Bolt,
        ProjectIcon::Bug,
        ProjectIcon::Book,
        ProjectIcon::Globe,
        ProjectIcon::Terminal,
        ProjectIcon::Palette,
        ProjectIcon::Wrench,
        ProjectIcon::Flask,
        ProjectIcon::Star,
        ProjectIcon::Heart,
    ];

    /// The plain name kept in `state.db` and sent to the UI.
    pub fn name(self) -> &'static str {
        match self {
            ProjectIcon::Cube => "Cube",
            ProjectIcon::Rocket => "Rocket",
            ProjectIcon::Bolt => "Bolt",
            ProjectIcon::Bug => "Bug",
            ProjectIcon::Book => "Book",
            ProjectIcon::Globe => "Globe",
            ProjectIcon::Terminal => "Terminal",
            ProjectIcon::Palette => "Palette",
            ProjectIcon::Wrench => "Wrench",
            ProjectIcon::Flask => "Flask",
            ProjectIcon::Star => "Star",
            ProjectIcon::Heart => "Heart",
        }
    }

    /// The icon a stored name stands for; one this build does not know reads as the cube.
    pub fn from_name(name: &str) -> ProjectIcon {
        ProjectIcon::ALL
            .into_iter()
            .find(|icon| icon.name() == name)
            .unwrap_or_default()
    }
}

/// Why a pard project was not saved, deleted or reordered. Nothing was stored. The messages are
/// written for people; [`PardProjectError::code`] is what the UI branches on.
#[derive(Debug, thiserror::Error)]
pub enum PardProjectError {
    #[error("A project needs a name.")]
    NameEmpty,
    #[error("A project name can have at most 80 characters.")]
    NameTooLong,
    #[error("There is already a project named \u{201c}{0}\u{201d}.")]
    NameTaken(String),
    #[error("Choose at least one repository for the project.")]
    NoSource,
    #[error("{0} is not one of your chosen repositories. Choose it in Sources first.")]
    SourceNotChosen(String),
    #[error("That project does not exist anymore.")]
    NotFound(String),
    #[error("The new order leaves out a project. Reorder again.")]
    ReorderMissing,
    #[error("The new order names a project twice. Reorder again.")]
    ReorderRepeated,
    #[error("The new order names a project that does not exist anymore. Reorder again.")]
    ReorderUnknown,
    #[error("pard could not store the project: {0}")]
    Storage(#[from] DbError),
}

impl From<rusqlite::Error> for PardProjectError {
    fn from(error: rusqlite::Error) -> Self {
        PardProjectError::Storage(DbError::Sqlite(error))
    }
}

impl PardProjectError {
    /// A stable name for the rule that refused, for the UI to branch on.
    pub fn code(&self) -> &'static str {
        match self {
            PardProjectError::NameEmpty => "name-empty",
            PardProjectError::NameTooLong => "name-too-long",
            PardProjectError::NameTaken(_) => "name-taken",
            PardProjectError::NoSource => "no-source",
            PardProjectError::SourceNotChosen(_) => "source-not-chosen",
            PardProjectError::NotFound(_) => "not-found",
            PardProjectError::ReorderMissing => "reorder-missing",
            PardProjectError::ReorderRepeated => "reorder-repeated",
            PardProjectError::ReorderUnknown => "reorder-unknown",
            PardProjectError::Storage(_) => "storage",
        }
    }
}

/// Every project that is not deleted, in the user's order.
pub(crate) fn list(state: &Writer) -> Result<Vec<PardProject>, DbError> {
    state.call(|c| live_projects(c))
}

pub(crate) fn live_projects(c: &Connection) -> rusqlite::Result<Vec<PardProject>> {
    let mut projects = c
        .prepare(
            "SELECT id, name, icon FROM pard_project WHERE deleted_at IS NULL
             ORDER BY position, id",
        )?
        .query_map([], |r| {
            Ok(PardProject {
                id: r.get(0)?,
                name: r.get(1)?,
                icon: ProjectIcon::from_name(&r.get::<_, String>(2)?),
                sources: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut sources = c.prepare(
        "SELECT owner, repo, label FROM pard_project_source WHERE project_id = ?1
         ORDER BY position",
    )?;
    for project in &mut projects {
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
    }
    Ok(projects)
}

/// Saves a draft (see `Engine::save_pard_project`). The rules and the write run in one job on
/// the `state.db` writer, so nothing can change between checking and storing.
pub(crate) fn save(
    state: &Writer,
    now: Timestamp,
    ids: &Arc<dyn IdGenerator>,
    draft: PardProjectDraft,
) -> Result<Saved, PardProjectError> {
    let ids = ids.clone();
    state.call(move |c| Ok(save_in(c, now.0, ids.as_ref(), draft)))?
}

fn save_in(
    c: &mut Connection,
    now: i64,
    ids: &dyn IdGenerator,
    draft: PardProjectDraft,
) -> Result<Saved, PardProjectError> {
    let name = draft.name.trim().to_string();
    if name.is_empty() {
        return Err(PardProjectError::NameEmpty);
    }
    if name.chars().count() > NAME_MAX_CHARS {
        return Err(PardProjectError::NameTooLong);
    }
    let tx = c.transaction()?;
    let existing = live_projects(&tx)?;
    let current = match &draft.id {
        Some(id) => Some(
            existing
                .iter()
                .find(|p| &p.id == id)
                .ok_or_else(|| PardProjectError::NotFound(id.clone()))?,
        ),
        None => None,
    };
    // Only a name that changes has to be free: two computers may each have made a project with
    // the same name, and both stay (ADR-0013), so either can still be edited.
    let wanted = name.to_lowercase();
    if current.is_none_or(|p| p.name != name)
        && existing
            .iter()
            .any(|p| p.name.to_lowercase() == wanted && Some(&p.id) != draft.id.as_ref())
    {
        return Err(PardProjectError::NameTaken(name));
    }
    let sources = merge_sources(draft.sources);
    if sources.is_empty() {
        return Err(PardProjectError::NoSource);
    }
    // A repository can only be added while it is chosen. One the project already holds stays
    // valid after it is unchosen, so such a project can still be renamed or edited.
    let chosen = chosen_repos(&tx)?;
    for source in &sources {
        let full = source.repo.full_name().to_lowercase();
        let kept = current.is_some_and(|p| {
            p.sources
                .iter()
                .any(|s| s.repo.full_name().to_lowercase() == full)
        });
        if !kept && !chosen.contains(&full) {
            return Err(PardProjectError::SourceNotChosen(source.repo.full_name()));
        }
    }

    let id = match current {
        Some(p) if p.name == name && p.icon == draft.icon && p.sources == sources => {
            return Ok(Saved {
                id: p.id.clone(),
                changed: Changed::default(),
            });
        }
        Some(p) => {
            tx.execute(
                "UPDATE pard_project SET name = ?2, icon = ?3,
                     updated_at = max(?4, updated_at + 1) WHERE id = ?1",
                params![p.id, name, draft.icon.name(), now],
            )?;
            tx.execute(
                "DELETE FROM pard_project_source WHERE project_id = ?1",
                [&p.id],
            )?;
            p.id.clone()
        }
        None => {
            let id = format!("pp_{}", ids.next());
            tx.execute(
                "INSERT INTO pard_project (id, name, icon, position, updated_at)
                 VALUES (?1, ?2, ?3,
                         (SELECT COALESCE(MAX(position) + 1, 0) FROM pard_project), ?4)",
                params![id, name, draft.icon.name(), now],
            )?;
            touch_order(&tx, now)?;
            id
        }
    };
    for (position, source) in (0_i64..).zip(&sources) {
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
    tx.commit()?;
    Ok(Saved {
        changed: Changed {
            pard_projects: vec![id.clone()],
            ..Changed::default()
        },
        id,
    })
}

/// Deletes a project: the row stays as a tombstone, out of the order.
pub(crate) fn delete(
    state: &Writer,
    now: Timestamp,
    id: String,
) -> Result<Changed, PardProjectError> {
    state.call(move |c| Ok(delete_in(c, now.0, id)))?
}

fn delete_in(c: &mut Connection, now: i64, id: String) -> Result<Changed, PardProjectError> {
    let tx = c.transaction()?;
    let deleted = tx.execute(
        "UPDATE pard_project SET updated_at = max(?2, updated_at + 1),
             deleted_at = max(?2, updated_at + 1)
         WHERE id = ?1 AND deleted_at IS NULL",
        params![id, now],
    )?;
    if deleted == 0 {
        return Err(PardProjectError::NotFound(id));
    }
    touch_order(&tx, now)?;
    let detached_views = crate::saved_views::detach_project(&tx, now, &id)?;
    tx.commit()?;
    Ok(Changed {
        pard_projects: vec![id],
        saved_views: detached_views,
        ..Changed::default()
    })
}

/// Sets the order. `ids` must be exactly the projects that exist, each once.
pub(crate) fn reorder(
    state: &Writer,
    now: Timestamp,
    ids: Vec<String>,
) -> Result<Changed, PardProjectError> {
    state.call(move |c| Ok(reorder_in(c, now.0, ids)))?
}

fn reorder_in(c: &mut Connection, now: i64, ids: Vec<String>) -> Result<Changed, PardProjectError> {
    let tx = c.transaction()?;
    let current: Vec<String> = live_projects(&tx)?.into_iter().map(|p| p.id).collect();
    let mut seen = HashSet::new();
    for id in &ids {
        if !current.contains(id) {
            return Err(PardProjectError::ReorderUnknown);
        }
        if !seen.insert(id) {
            return Err(PardProjectError::ReorderRepeated);
        }
    }
    if ids.len() < current.len() {
        return Err(PardProjectError::ReorderMissing);
    }
    if ids == current {
        return Ok(Changed::default());
    }
    for (position, id) in (0_i64..).zip(&ids) {
        tx.execute(
            "UPDATE pard_project SET position = ?2 WHERE id = ?1",
            params![id, position],
        )?;
    }
    touch_order(&tx, now)?;
    tx.commit()?;
    Ok(Changed {
        pard_projects: ids,
        ..Changed::default()
    })
}

/// The order changed: its own date moves, always forward.
fn touch_order(tx: &Connection, now: i64) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO pard_project_order (only_row, updated_at) VALUES (1, ?1)
         ON CONFLICT (only_row) DO UPDATE
         SET updated_at = max(excluded.updated_at, pard_project_order.updated_at + 1)",
        [now],
    )
    .map(|_| ())
}

/// The chosen repositories, as lowercase `owner/name`.
fn chosen_repos(c: &Connection) -> rusqlite::Result<HashSet<String>> {
    c.prepare("SELECT lower(key) FROM source WHERE kind = 'repo'")?
        .query_map([], |r| r.get(0))?
        .collect()
}

/// A blank label means the whole repository; the same source twice is one (ignoring case); a
/// whole repository holds every label of it, so those labels go. The first spelling wins and
/// the sources keep the order they were given.
fn merge_sources(sources: Vec<ProjectSource>) -> Vec<ProjectSource> {
    let key = |s: &ProjectSource| s.repo.full_name().to_lowercase();
    let mut merged: Vec<ProjectSource> = Vec::new();
    for mut source in sources {
        source.label = source
            .label
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty());
        let repo = key(&source);
        let same_repo = |m: &ProjectSource| key(m) == repo;
        match &source.label {
            None => {
                if merged.iter().any(|m| same_repo(m) && m.label.is_none()) {
                    continue;
                }
                let first = merged.iter().position(same_repo);
                merged.retain(|m| !same_repo(m));
                merged.insert(first.unwrap_or(merged.len()), source);
            }
            Some(label) => {
                let label = label.to_lowercase();
                let covered = merged.iter().any(|m| {
                    same_repo(m) && m.label.as_ref().is_none_or(|l| l.to_lowercase() == label)
                });
                if !covered {
                    merged.push(source);
                }
            }
        }
    }
    merged
}

#[cfg(test)]
mod tests;
