//! Project sync over IPC (ADR-0013): where the pard projects are kept, how that stands, and the
//! two commands that turn it on and off. The rules live in the engine; a refusal reaches the UI
//! as a code to branch on and a message written for people.

use engine::model::RepoRef;
use engine::{ProjectSync, ProjectSyncError, ProjectSyncStatus, SyncTarget};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};

use crate::{App, emit_changed};

/// How the sync stands: what a person is told, nothing more.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ProjectSyncStatusView {
    /// Not turned on.
    #[default]
    Off,
    /// Turned on; the file was not read yet.
    Waiting,
    /// The projects matched the file at `at` (milliseconds since the epoch).
    InStep { at: f64 },
    /// Stopped, with the reason. The projects here stay as they are.
    Failed { reason: String },
}

/// The sync in the UI's store.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct ProjectSyncView {
    /// `owner/name` of the private repository; `null` while it is off.
    pub repo: Option<String>,
    pub status: ProjectSyncStatusView,
}

impl ProjectSyncView {
    pub(crate) fn from_engine(sync: ProjectSync) -> Self {
        Self {
            repo: sync.repo.map(|repo| repo.full_name()),
            status: match sync.status {
                ProjectSyncStatus::Off => ProjectSyncStatusView::Off,
                ProjectSyncStatus::Waiting => ProjectSyncStatusView::Waiting,
                ProjectSyncStatus::InStep { at } => {
                    ProjectSyncStatusView::InStep { at: at.0 as f64 }
                }
                ProjectSyncStatus::Failed { reason } => ProjectSyncStatusView::Failed { reason },
            },
        }
    }
}

/// Where the projects go: a new private `pard-data`, or a private repository that exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SyncTargetView {
    Create,
    /// `repo` is `owner/name`.
    Existing {
        repo: String,
    },
}

impl SyncTargetView {
    fn into_engine(self) -> SyncTarget {
        match self {
            Self::Create => SyncTarget::Create,
            Self::Existing { repo } => {
                // A name without an owner cannot exist: GitHub answers "not found" for it.
                let (owner, name) = repo.split_once('/').unwrap_or(("", repo.as_str()));
                SyncTarget::Existing(RepoRef::new(owner, name))
            }
        }
    }
}

/// Why the sync was not turned on: `code` is stable (`public-repository`, `not-writable`,
/// `not-found`, `github`, `storage`), `message` is written for people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ProjectSyncErrorView {
    pub code: String,
    pub message: String,
}

impl From<ProjectSyncError> for ProjectSyncErrorView {
    fn from(error: ProjectSyncError) -> Self {
        Self {
            code: error.code().to_string(),
            message: error.to_string(),
        }
    }
}

/// Turns the sync on. A public repository is always refused; `pard-data` is made only here.
#[tauri::command]
pub(crate) async fn enable_project_sync(
    app: AppHandle,
    state: State<'_, App>,
    target: SyncTargetView,
) -> Result<(), ProjectSyncErrorView> {
    let changed = state
        .engine
        .enable_project_sync(target.into_engine())
        .await?;
    emit_changed(&app, &changed);
    // The first read is due now.
    state.wake.notify_one();
    Ok(())
}

/// Turns the sync off. The projects and the file stay.
#[tauri::command]
pub(crate) async fn disable_project_sync(
    app: AppHandle,
    state: State<'_, App>,
) -> Result<(), ProjectSyncErrorView> {
    let changed = state
        .engine
        .disable_project_sync()
        .map_err(ProjectSyncError::Storage)?;
    emit_changed(&app, &changed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::clock::Timestamp;

    #[test]
    fn every_status_reaches_the_ui() {
        let repo = Some(RepoRef::new("octo", "pard-data"));
        let view = |status| {
            ProjectSyncView::from_engine(ProjectSync {
                repo: repo.clone(),
                status,
            })
        };
        assert_eq!(
            ProjectSyncView::from_engine(ProjectSync::default()),
            ProjectSyncView {
                repo: None,
                status: ProjectSyncStatusView::Off
            }
        );
        assert_eq!(
            view(ProjectSyncStatus::Waiting).repo.as_deref(),
            Some("octo/pard-data")
        );
        assert_eq!(
            view(ProjectSyncStatus::Waiting).status,
            ProjectSyncStatusView::Waiting
        );
        assert_eq!(
            view(ProjectSyncStatus::InStep { at: Timestamp(42) }).status,
            ProjectSyncStatusView::InStep { at: 42.0 }
        );
        assert_eq!(
            view(ProjectSyncStatus::Failed {
                reason: "why".into()
            })
            .status,
            ProjectSyncStatusView::Failed {
                reason: "why".into()
            }
        );
    }

    #[test]
    fn the_status_is_tagged_by_state_in_snake_case() {
        let json = serde_json::to_value(ProjectSyncStatusView::InStep { at: 5.0 }).unwrap();
        assert_eq!(json, serde_json::json!({"state": "in_step", "at": 5.0}));
        let json = serde_json::to_value(SyncTargetView::Existing { repo: "a/b".into() }).unwrap();
        assert_eq!(json, serde_json::json!({"kind": "existing", "repo": "a/b"}));
    }

    #[test]
    fn a_target_reaches_the_engine_as_the_user_named_it() {
        assert_eq!(SyncTargetView::Create.into_engine(), SyncTarget::Create);
        assert_eq!(
            SyncTargetView::Existing {
                repo: "octo/notes".into()
            }
            .into_engine(),
            SyncTarget::Existing(RepoRef::new("octo", "notes"))
        );
        assert_eq!(
            SyncTargetView::Existing {
                repo: "notes".into()
            }
            .into_engine(),
            SyncTarget::Existing(RepoRef::new("", "notes"))
        );
    }

    #[test]
    fn an_error_carries_its_code_and_its_message() {
        let view = ProjectSyncErrorView::from(ProjectSyncError::Public("octo/x".into()));
        assert_eq!(view.code, "public-repository");
        assert_eq!(
            view.message,
            "pard keeps projects only in a private repository."
        );
    }
}
