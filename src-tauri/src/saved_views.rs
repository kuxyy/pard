//! Saved views and sidebar preferences over IPC.

use engine::SidebarPreferences;
use engine::color_name::ColorName;
use engine::icon_name::IconName;
use engine::saved_views::{SavedView, SavedViewDraft, SavedViewError, ViewFilters, ViewLayout};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};

use crate::coded_error::CodedErrorView;
use crate::{App, emit_changed};

/// How a saved view opens its issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum ViewLayoutView {
    List,
    Board,
    Timeline,
    Split,
}

impl ViewLayoutView {
    fn from_engine(layout: ViewLayout) -> Self {
        match layout {
            ViewLayout::List => Self::List,
            ViewLayout::Board => Self::Board,
            ViewLayout::Timeline => Self::Timeline,
            ViewLayout::Split => Self::Split,
        }
    }

    fn into_engine(self) -> ViewLayout {
        match self {
            Self::List => ViewLayout::List,
            Self::Board => ViewLayout::Board,
            Self::Timeline => ViewLayout::Timeline,
            Self::Split => ViewLayout::Split,
        }
    }
}

/// Filters stored on a saved view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ViewFiltersView {
    pub text: String,
    pub status: Option<String>,
    pub label: Option<String>,
    pub priority: Option<String>,
    pub milestone: Option<String>,
    pub repo: Option<String>,
}

impl ViewFiltersView {
    fn from_engine(filters: ViewFilters) -> Self {
        Self {
            text: filters.text,
            status: filters.status,
            label: filters.label,
            priority: filters.priority,
            milestone: filters.milestone,
            repo: filters.repo,
        }
    }

    fn into_engine(self) -> ViewFilters {
        ViewFilters {
            text: self.text,
            status: self.status,
            label: self.label,
            priority: self.priority,
            milestone: self.milestone,
            repo: self.repo,
        }
    }
}

/// A saved view in the UI's store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SavedViewView {
    pub id: String,
    pub name: String,
    /// The name of the Keyline drawing it wears (`layers`, `rocket`).
    pub icon: String,
    /// The name of its hue (`blue`), or none.
    pub color: Option<String>,
    pub project_id: Option<String>,
    pub pinned: bool,
    pub layout: ViewLayoutView,
    pub filters: ViewFiltersView,
}

impl SavedViewView {
    pub(crate) fn from_engine(view: SavedView) -> Self {
        Self {
            id: view.id,
            name: view.name,
            icon: view.icon.as_str().to_string(),
            color: view.color.map(|color| color.as_str().to_string()),
            project_id: view.project_id,
            pinned: view.pinned,
            layout: ViewLayoutView::from_engine(view.layout),
            filters: ViewFiltersView::from_engine(view.filters),
        }
    }
}

/// What the user typed for a saved view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SavedViewDraftView {
    pub id: Option<String>,
    pub name: String,
    pub icon: String,
    /// The name of its hue (`blue`), or none.
    pub color: Option<String>,
    pub project_id: Option<String>,
    pub pinned: bool,
    pub layout: ViewLayoutView,
    pub filters: ViewFiltersView,
}

impl SavedViewDraftView {
    fn into_engine(self) -> SavedViewDraft {
        SavedViewDraft {
            id: self.id,
            name: self.name,
            icon: IconName::view(&self.icon),
            color: ColorName::read(self.color.as_deref()),
            project_id: self.project_id,
            pinned: self.pinned,
            layout: self.layout.into_engine(),
            filters: self.filters.into_engine(),
        }
    }
}

impl From<SavedViewError> for CodedErrorView {
    fn from(error: SavedViewError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

/// Sidebar layout preferences: collapsible sections, hidden modules and collapsed projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SidebarPreferencesView {
    pub workspace_collapsed: bool,
    pub more_expanded: bool,
    pub hidden_modules: Vec<String>,
    pub collapsed_projects: Vec<String>,
}

impl SidebarPreferencesView {
    pub(crate) fn from_engine(prefs: SidebarPreferences) -> Self {
        Self {
            workspace_collapsed: prefs.workspace_collapsed,
            more_expanded: prefs.more_expanded,
            hidden_modules: prefs.hidden_modules,
            collapsed_projects: prefs.collapsed_projects,
        }
    }

    fn into_engine(self) -> SidebarPreferences {
        SidebarPreferences {
            workspace_collapsed: self.workspace_collapsed,
            more_expanded: self.more_expanded,
            hidden_modules: self.hidden_modules,
            collapsed_projects: self.collapsed_projects,
        }
    }
}

#[tauri::command]
pub(crate) async fn save_saved_view(
    app: AppHandle,
    state: State<'_, App>,
    draft: SavedViewDraftView,
) -> Result<String, CodedErrorView> {
    let saved = state.engine.save_saved_view(draft.into_engine())?;
    emit_changed(&app, &saved.changed);
    Ok(saved.id)
}

#[tauri::command]
pub(crate) async fn set_saved_view_pinned(
    app: AppHandle,
    state: State<'_, App>,
    id: String,
    pinned: bool,
) -> Result<(), CodedErrorView> {
    let changed = state.engine.set_saved_view_pinned(&id, pinned)?;
    emit_changed(&app, &changed);
    Ok(())
}

#[tauri::command]
pub(crate) async fn delete_saved_view(
    app: AppHandle,
    state: State<'_, App>,
    id: String,
) -> Result<(), CodedErrorView> {
    let changed = state.engine.delete_saved_view(&id)?;
    emit_changed(&app, &changed);
    Ok(())
}

#[tauri::command]
pub(crate) async fn sidebar_preferences(
    state: State<'_, App>,
) -> Result<SidebarPreferencesView, String> {
    state
        .engine
        .sidebar_preferences()
        .map(SidebarPreferencesView::from_engine)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn set_sidebar_preferences(
    state: State<'_, App>,
    preferences: SidebarPreferencesView,
) -> Result<(), String> {
    state
        .engine
        .set_sidebar_preferences(preferences.into_engine())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_view_and_sidebar_prefs_cross_ipc_unchanged() {
        let view = SavedView {
            id: "sv_1".into(),
            name: "Urgent bugs".into(),
            icon: IconName::view("rocket"),
            color: None,
            project_id: Some("pp_1".into()),
            pinned: true,
            layout: ViewLayout::Timeline,
            filters: ViewFilters {
                text: "sync".into(),
                status: Some("In progress".into()),
                label: Some("bug".into()),
                priority: Some("P0".into()),
                milestone: Some("v1".into()),
                repo: Some("kuxyy/pard".into()),
            },
        };
        let ipc = SavedViewView::from_engine(view.clone());
        assert_eq!(ipc.id, "sv_1");
        assert_eq!(ipc.layout, ViewLayoutView::Timeline);
        assert_eq!(ipc.icon, "rocket");
        assert!(ipc.pinned);

        let draft = SavedViewDraftView {
            id: Some(ipc.id),
            name: ipc.name,
            icon: ipc.icon,
            color: ipc.color,
            project_id: ipc.project_id,
            pinned: ipc.pinned,
            layout: ipc.layout,
            filters: ipc.filters,
        }
        .into_engine();
        assert_eq!(draft.filters, view.filters);
        assert_eq!(draft.layout, view.layout);
        assert_eq!(draft.icon, view.icon);

        let prefs = SidebarPreferences {
            workspace_collapsed: true,
            more_expanded: true,
            hidden_modules: vec!["releases".into(), "documents".into()],
            collapsed_projects: vec!["pp_2".into()],
        };
        assert_eq!(
            SidebarPreferencesView::from_engine(prefs.clone()).into_engine(),
            prefs
        );
    }
}
