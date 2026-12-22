//! Saved views: named, reusable issue filters and layouts kept in `state.db`.
//!
//! A view targets either one pard project or All issues (`project_id = None`), wears an icon,
//! carries a layout (`List`, `Board`, `Timeline` or `Split`) and filters, and can be pinned so it shows in the sidebar (inside its
//! project, or under Views when global).

use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::clock::Timestamp;
use crate::color_name::ColorName;
use crate::db::{DbError, Writer};
use crate::icon_name::IconName;
use crate::ids::IdGenerator;
use crate::replica::Changed;

/// The longest name a saved view can have, in characters.
pub const NAME_MAX_CHARS: usize = 80;

/// How a saved view opens its issues.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewLayout {
    #[default]
    List,
    Board,
    Timeline,
    Split,
}

impl ViewLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            ViewLayout::List => "list",
            ViewLayout::Board => "board",
            ViewLayout::Timeline => "timeline",
            ViewLayout::Split => "split",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "board" => ViewLayout::Board,
            "timeline" => ViewLayout::Timeline,
            "split" => ViewLayout::Split,
            _ => ViewLayout::List,
        }
    }
}

/// The filters stored on a saved view. Empty/None fields mean "no filter".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewFilters {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    #[serde(default)]
    pub repo: Option<String>,
}

impl ViewFilters {
    fn normalized(self) -> Self {
        let opt = |value: Option<String>| -> Option<String> {
            // Empty string is meaningful for priority ("No priority") and milestone ("No milestone"),
            // so only trim whitespace-only strings into None when they are not intentionally empty.
            value.map(|s| s.trim().to_string())
        };
        let non_empty = |value: Option<String>| -> Option<String> {
            value
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        Self {
            text: self.text.trim().to_string(),
            status: non_empty(self.status),
            label: non_empty(self.label),
            priority: opt(self.priority),
            milestone: opt(self.milestone),
            repo: non_empty(self.repo),
        }
    }
}

/// A saved view stored in `state.db`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedView {
    pub id: String,
    pub name: String,
    pub icon: IconName,
    /// `None` draws the icon in no color of its own.
    pub color: Option<ColorName>,
    /// `None` is All issues; `Some(id)` belongs to that pard project.
    pub project_id: Option<String>,
    /// Pinned views appear in the sidebar (inside their project, or under Views when global).
    pub pinned: bool,
    pub layout: ViewLayout,
    pub filters: ViewFilters,
}

/// What the user typed. Without an `id` it creates a new view at the end; with one it updates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedViewDraft {
    pub id: Option<String>,
    pub name: String,
    pub icon: IconName,
    /// `None` draws the icon in no color of its own.
    pub color: Option<ColorName>,
    pub project_id: Option<String>,
    pub pinned: bool,
    pub layout: ViewLayout,
    pub filters: ViewFilters,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub id: String,
    pub changed: Changed,
}

/// Why a saved view was not stored, pinned or deleted.
#[derive(Debug, thiserror::Error)]
pub enum SavedViewError {
    #[error("A view needs a name.")]
    NameEmpty,
    #[error("A view name can have at most 80 characters.")]
    NameTooLong,
    #[error("There is already a view named \u{201c}{0}\u{201d} in this scope.")]
    NameTaken(String),
    #[error("That project does not exist anymore.")]
    ProjectNotFound(String),
    #[error("That view does not exist anymore.")]
    NotFound(String),
    #[error("pard could not store the view: {0}")]
    Storage(#[from] DbError),
}

impl From<rusqlite::Error> for SavedViewError {
    fn from(error: rusqlite::Error) -> Self {
        SavedViewError::Storage(DbError::Sqlite(error))
    }
}

impl SavedViewError {
    pub fn code(&self) -> &'static str {
        match self {
            SavedViewError::NameEmpty => "name-empty",
            SavedViewError::NameTooLong => "name-too-long",
            SavedViewError::NameTaken(_) => "name-taken",
            SavedViewError::ProjectNotFound(_) => "project-not-found",
            SavedViewError::NotFound(_) => "not-found",
            SavedViewError::Storage(_) => "storage",
        }
    }
}

/// Every saved view, in the user's order.
pub(crate) fn list(state: &Writer) -> Result<Vec<SavedView>, DbError> {
    state.call(|c| live_views(c))
}

pub(crate) fn live_views(c: &Connection) -> rusqlite::Result<Vec<SavedView>> {
    c.prepare(
        "SELECT id, name, project_id, pinned, layout, filters, icon, color FROM saved_view
         ORDER BY position, id",
    )?
    .query_map([], |r| {
        let filters_raw: String = r.get(5)?;
        let filters = serde_json::from_str(&filters_raw).unwrap_or_default();
        Ok(SavedView {
            id: r.get(0)?,
            name: r.get(1)?,
            icon: IconName::view(&r.get::<_, String>(6)?),
            color: ColorName::read(r.get::<_, Option<String>>(7)?.as_deref()),
            project_id: r.get(2)?,
            pinned: r.get::<_, i64>(3)? != 0,
            layout: ViewLayout::parse(&r.get::<_, String>(4)?),
            filters,
        })
    })?
    .collect()
}

pub(crate) fn save(
    state: &Writer,
    now: Timestamp,
    ids: &Arc<dyn IdGenerator>,
    draft: SavedViewDraft,
) -> Result<Saved, SavedViewError> {
    let ids = ids.clone();
    state.call(move |c| Ok(save_in(c, now.0, ids.as_ref(), draft)))?
}

fn save_in(
    c: &mut Connection,
    now: i64,
    ids: &dyn IdGenerator,
    draft: SavedViewDraft,
) -> Result<Saved, SavedViewError> {
    let name = draft.name.trim().to_string();
    if name.is_empty() {
        return Err(SavedViewError::NameEmpty);
    }
    if name.chars().count() > NAME_MAX_CHARS {
        return Err(SavedViewError::NameTooLong);
    }
    let project_id = draft
        .project_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let filters = draft.filters.normalized();
    let filters_json = serde_json::to_string(&filters).map_err(|error| {
        SavedViewError::Storage(DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(
            Box::new(error),
        )))
    })?;

    let tx = c.transaction()?;
    if let Some(ref pid) = project_id {
        let exists: Option<String> = tx
            .query_row(
                "SELECT id FROM pard_project WHERE id = ?1 AND deleted_at IS NULL",
                [pid],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(SavedViewError::ProjectNotFound(pid.clone()));
        }
    }

    let existing = live_views(&tx)?;
    let current = match &draft.id {
        Some(id) => Some(
            existing
                .iter()
                .find(|v| &v.id == id)
                .ok_or_else(|| SavedViewError::NotFound(id.clone()))?,
        ),
        None => None,
    };

    let wanted = name.to_lowercase();
    if existing.iter().any(|v| {
        v.name.to_lowercase() == wanted
            && v.project_id == project_id
            && Some(&v.id) != draft.id.as_ref()
    }) {
        return Err(SavedViewError::NameTaken(name));
    }

    let id = match current {
        Some(v)
            if v.name == name
                && v.icon == draft.icon
                && v.color == draft.color
                && v.project_id == project_id
                && v.pinned == draft.pinned
                && v.layout == draft.layout
                && v.filters == filters =>
        {
            return Ok(Saved {
                id: v.id.clone(),
                changed: Changed::default(),
            });
        }
        Some(v) => {
            tx.execute(
                "UPDATE saved_view
                 SET name = ?2, project_id = ?3, pinned = ?4, layout = ?5, filters = ?6,
                     updated_at = max(?7, updated_at + 1), icon = ?8, color = ?9
                 WHERE id = ?1",
                params![
                    v.id,
                    name,
                    project_id,
                    i64::from(draft.pinned),
                    draft.layout.as_str(),
                    filters_json,
                    now,
                    draft.icon.as_str(),
                    draft.color.as_ref().map(ColorName::as_str)
                ],
            )?;
            v.id.clone()
        }
        None => {
            let id = format!("sv_{}", ids.next());
            tx.execute(
                "INSERT INTO saved_view
                     (id, name, project_id, pinned, layout, filters, position, updated_at, icon,
                      color)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6,
                         (SELECT COALESCE(MAX(position) + 1, 0) FROM saved_view), ?7, ?8, ?9)",
                params![
                    id,
                    name,
                    project_id,
                    i64::from(draft.pinned),
                    draft.layout.as_str(),
                    filters_json,
                    now,
                    draft.icon.as_str(),
                    draft.color.as_ref().map(ColorName::as_str)
                ],
            )?;
            id
        }
    };
    tx.commit()?;
    Ok(Saved {
        changed: Changed {
            saved_views: vec![id.clone()],
            ..Changed::default()
        },
        id,
    })
}

/// Pins or unpins a view in the sidebar.
pub(crate) fn set_pinned(
    state: &Writer,
    now: Timestamp,
    id: String,
    pinned: bool,
) -> Result<Changed, SavedViewError> {
    state.call(move |c| Ok(set_pinned_in(c, now.0, id, pinned)))?
}

fn set_pinned_in(
    c: &mut Connection,
    now: i64,
    id: String,
    pinned: bool,
) -> Result<Changed, SavedViewError> {
    let tx = c.transaction()?;
    let existing: Option<i64> = tx
        .query_row("SELECT pinned FROM saved_view WHERE id = ?1", [&id], |r| {
            r.get(0)
        })
        .optional()?;
    let Some(was) = existing else {
        return Err(SavedViewError::NotFound(id));
    };
    let next = i64::from(pinned);
    if was == next {
        return Ok(Changed::default());
    }
    tx.execute(
        "UPDATE saved_view SET pinned = ?2, updated_at = max(?3, updated_at + 1) WHERE id = ?1",
        params![id, next, now],
    )?;
    tx.commit()?;
    Ok(Changed {
        saved_views: vec![id],
        ..Changed::default()
    })
}

/// Deletes a saved view.
pub(crate) fn delete(state: &Writer, id: String) -> Result<Changed, SavedViewError> {
    state.call(move |c| Ok(delete_in(c, id)))?
}

fn delete_in(c: &mut Connection, id: String) -> Result<Changed, SavedViewError> {
    let deleted = c.execute("DELETE FROM saved_view WHERE id = ?1", [&id])?;
    if deleted == 0 {
        return Err(SavedViewError::NotFound(id));
    }
    Ok(Changed {
        saved_views: vec![id],
        ..Changed::default()
    })
}

/// When a pard project is deleted, its views stay as unpinned All-issues views so nothing is lost.
pub(crate) fn detach_project(
    tx: &Connection,
    now: i64,
    project_id: &str,
) -> rusqlite::Result<Vec<String>> {
    let ids: Vec<String> = tx
        .prepare("SELECT id FROM saved_view WHERE project_id = ?1")?
        .query_map([project_id], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !ids.is_empty() {
        tx.execute(
            "UPDATE saved_view
             SET project_id = NULL, pinned = 0, updated_at = max(?2, updated_at + 1)
             WHERE project_id = ?1",
            params![project_id, now],
        )?;
    }
    Ok(ids)
}

#[cfg(test)]
mod tests;
