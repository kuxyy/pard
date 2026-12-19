//! Sidebar layout preferences kept in `state.db` (`preference` table): whether Workspace is
//! collapsed, whether the `More` group is expanded, which optional modules are tucked into `More`,
//! and which projects are collapsed in the project tree.

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use crate::db::{DbError, Writer};

const SIDEBAR_PREFS_KEY: &str = "sidebar_preferences";

/// Optional modules that can move between Workspace and the collapsible `More` drawer.
pub const OPTIONAL_MODULES: [&str; 5] = ["all", "prs", "actions", "releases", "documents"];

/// Default modules tucked into `More` so the sidebar stays minimal out of the box.
pub fn default_hidden_modules() -> Vec<String> {
    vec![
        "actions".to_string(),
        "releases".to_string(),
        "documents".to_string(),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidebarPreferences {
    #[serde(default)]
    pub workspace_collapsed: bool,
    #[serde(default)]
    pub more_expanded: bool,
    #[serde(default = "default_hidden_modules")]
    pub hidden_modules: Vec<String>,
    #[serde(default)]
    pub collapsed_projects: Vec<String>,
}

impl Default for SidebarPreferences {
    fn default() -> Self {
        Self {
            workspace_collapsed: false,
            more_expanded: false,
            hidden_modules: default_hidden_modules(),
            collapsed_projects: Vec::new(),
        }
    }
}

impl SidebarPreferences {
    /// Drops unknown module keys and deduplicates lists, preserving order.
    pub fn normalized(mut self) -> Self {
        let mut seen = std::collections::HashSet::new();
        self.hidden_modules
            .retain(|m| OPTIONAL_MODULES.contains(&m.as_str()) && seen.insert(m.clone()));
        let mut seen_projects = std::collections::HashSet::new();
        self.collapsed_projects
            .retain(|id| !id.is_empty() && seen_projects.insert(id.clone()));
        self
    }
}

pub(crate) fn load(state: &Writer) -> Result<SidebarPreferences, DbError> {
    let raw: Option<String> = state.call(|c| {
        c.query_row(
            "SELECT value FROM preference WHERE key = ?1",
            [SIDEBAR_PREFS_KEY],
            |r| r.get(0),
        )
        .optional()
    })?;
    Ok(raw
        .and_then(|json| serde_json::from_str::<SidebarPreferences>(&json).ok())
        .map(SidebarPreferences::normalized)
        .unwrap_or_default())
}

pub(crate) fn save(state: &Writer, prefs: SidebarPreferences) -> Result<(), DbError> {
    let normalized = prefs.normalized();
    let json = serde_json::to_string(&normalized)
        .map_err(|e| DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))?;
    state.call(move |c| {
        c.execute(
            "INSERT INTO preference (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [SIDEBAR_PREFS_KEY, json.as_str()],
        )
        .map(|_| ())
    })
}
