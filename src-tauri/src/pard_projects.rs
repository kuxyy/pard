//! Pard projects over IPC (ADR-0013): the saved groupings, and the commands that save, delete
//! and reorder them. The rules live in the engine; a refusal reaches the UI as a code to branch
//! on and a message written for people.

use engine::model::RepoRef;
use engine::pard_projects::{
    PardProject, PardProjectDraft, PardProjectError, ProjectIcon, ProjectSource,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};

use crate::{App, emit_changed};

/// The icon a project is drawn with: plain names the UI maps to drawings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum ProjectIconView {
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

impl ProjectIconView {
    fn from_engine(icon: ProjectIcon) -> Self {
        match icon {
            ProjectIcon::Cube => Self::Cube,
            ProjectIcon::Rocket => Self::Rocket,
            ProjectIcon::Bolt => Self::Bolt,
            ProjectIcon::Bug => Self::Bug,
            ProjectIcon::Book => Self::Book,
            ProjectIcon::Globe => Self::Globe,
            ProjectIcon::Terminal => Self::Terminal,
            ProjectIcon::Palette => Self::Palette,
            ProjectIcon::Wrench => Self::Wrench,
            ProjectIcon::Flask => Self::Flask,
            ProjectIcon::Star => Self::Star,
            ProjectIcon::Heart => Self::Heart,
        }
    }

    fn into_engine(self) -> ProjectIcon {
        match self {
            Self::Cube => ProjectIcon::Cube,
            Self::Rocket => ProjectIcon::Rocket,
            Self::Bolt => ProjectIcon::Bolt,
            Self::Bug => ProjectIcon::Bug,
            Self::Book => ProjectIcon::Book,
            Self::Globe => ProjectIcon::Globe,
            Self::Terminal => ProjectIcon::Terminal,
            Self::Palette => ProjectIcon::Palette,
            Self::Wrench => ProjectIcon::Wrench,
            Self::Flask => ProjectIcon::Flask,
            Self::Star => ProjectIcon::Star,
            Self::Heart => ProjectIcon::Heart,
        }
    }
}

/// What a project holds from one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PardProjectSourceView {
    /// `owner/name`.
    pub repo: String,
    /// The one label the project is narrowed to; `null` is the whole repository.
    pub label: Option<String>,
}

impl PardProjectSourceView {
    fn from_engine(source: ProjectSource) -> Self {
        Self {
            repo: source.repo.full_name(),
            label: source.label,
        }
    }

    fn into_engine(self) -> ProjectSource {
        // A name without an owner cannot match any chosen repository: the engine refuses it.
        let (owner, name) = self
            .repo
            .split_once('/')
            .unwrap_or(("", self.repo.as_str()));
        ProjectSource {
            repo: RepoRef::new(owner, name),
            label: self.label,
        }
    }
}

/// A pard project in the UI's store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PardProjectView {
    pub id: String,
    pub name: String,
    pub icon: ProjectIconView,
    pub sources: Vec<PardProjectSourceView>,
}

impl PardProjectView {
    pub(crate) fn from_engine(project: PardProject) -> Self {
        Self {
            id: project.id,
            name: project.name,
            icon: ProjectIconView::from_engine(project.icon),
            sources: project
                .sources
                .into_iter()
                .map(PardProjectSourceView::from_engine)
                .collect(),
        }
    }
}

/// What the user typed. Without an `id` it makes a new project at the end of the order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PardProjectDraftView {
    pub id: Option<String>,
    pub name: String,
    pub icon: ProjectIconView,
    pub sources: Vec<PardProjectSourceView>,
}

impl PardProjectDraftView {
    fn into_engine(self) -> PardProjectDraft {
        PardProjectDraft {
            id: self.id,
            name: self.name,
            icon: self.icon.into_engine(),
            sources: self
                .sources
                .into_iter()
                .map(PardProjectSourceView::into_engine)
                .collect(),
        }
    }
}

/// Why a project was not saved: `code` is stable (`name-taken`, `no-source`...), `message` is
/// written for people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PardProjectErrorView {
    pub code: String,
    pub message: String,
}

impl From<PardProjectError> for PardProjectErrorView {
    fn from(error: PardProjectError) -> Self {
        Self {
            code: error.code().to_string(),
            message: error.to_string(),
        }
    }
}

/// Creates or replaces a pard project; answers its id.
#[tauri::command]
pub(crate) async fn save_pard_project(
    app: AppHandle,
    state: State<'_, App>,
    draft: PardProjectDraftView,
) -> Result<String, PardProjectErrorView> {
    let saved = state.engine.save_pard_project(draft.into_engine())?;
    emit_changed(&app, &saved.changed);
    Ok(saved.id)
}

/// Deletes a pard project. Its issues stay where they are.
#[tauri::command]
pub(crate) async fn delete_pard_project(
    app: AppHandle,
    state: State<'_, App>,
    id: String,
) -> Result<(), PardProjectErrorView> {
    let changed = state.engine.delete_pard_project(&id)?;
    emit_changed(&app, &changed);
    Ok(())
}

/// Sets the order of the pard projects; `ids` must name every project once.
#[tauri::command]
pub(crate) async fn reorder_pard_projects(
    app: AppHandle,
    state: State<'_, App>,
    ids: Vec<String>,
) -> Result<(), PardProjectErrorView> {
    let changed = state.engine.reorder_pard_projects(ids)?;
    emit_changed(&app, &changed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_crosses_the_ipc_and_back_unchanged() {
        for icon in ProjectIcon::ALL {
            assert_eq!(ProjectIconView::from_engine(icon).into_engine(), icon);
        }
        let project = PardProject {
            id: "pp_1".into(),
            name: "Backend".into(),
            icon: ProjectIcon::Rocket,
            sources: vec![
                ProjectSource {
                    repo: RepoRef::new("acme", "api"),
                    label: None,
                },
                ProjectSource {
                    repo: RepoRef::new("acme", "web"),
                    label: Some("ui".into()),
                },
            ],
        };
        let view = PardProjectView::from_engine(project.clone());
        assert_eq!(view.sources[1].repo, "acme/web");
        assert_eq!(view.icon, ProjectIconView::Rocket);
        let back: Vec<ProjectSource> = view
            .sources
            .into_iter()
            .map(PardProjectSourceView::into_engine)
            .collect();
        assert_eq!(back, project.sources);
    }

    #[test]
    fn a_draft_reaches_the_engine_with_everything_the_user_typed() {
        let draft = PardProjectDraftView {
            id: Some("pp_1".into()),
            name: "Backend".into(),
            icon: ProjectIconView::Bolt,
            sources: vec![PardProjectSourceView {
                repo: "acme/api".into(),
                label: Some("bug".into()),
            }],
        };
        assert_eq!(
            draft.into_engine(),
            PardProjectDraft {
                id: Some("pp_1".into()),
                name: "Backend".into(),
                icon: ProjectIcon::Bolt,
                sources: vec![ProjectSource {
                    repo: RepoRef::new("acme", "api"),
                    label: Some("bug".into()),
                }],
            }
        );
    }

    #[test]
    fn a_repository_without_an_owner_is_left_for_the_engine_to_refuse() {
        let source = PardProjectSourceView {
            repo: "api".into(),
            label: None,
        }
        .into_engine();
        assert_eq!(source.repo, RepoRef::new("", "api"));
    }

    #[test]
    fn an_error_carries_its_code_and_its_message() {
        let view = PardProjectErrorView::from(PardProjectError::NoSource);
        assert_eq!(view.code, "no-source");
        assert_eq!(
            view.message,
            "Choose at least one repository for the project."
        );
    }
}
