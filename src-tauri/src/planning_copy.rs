//! Copying a GitHub Project's planning onto the issues, on the IPC (ADR-0012): the Projects to
//! copy from, the preview, the copy, and asking GitHub for the permission to read Projects.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use engine::clock::Clock;
use engine::github::real::auth::{DeviceCode, UpgradeOutcome, scopes_with_project_read, upgrade};
use engine::github::{CopyableProject, CopyableProjects};
use engine::planning_copy::{
    Choices, CopyError, FieldPick, LeftOut, Plan, PlannedField, Reason, StatusPick,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_opener::OpenerExt;
use tauri_specta::Event;

use crate::{App, AuthChanged, DeviceCodeView, emit_changed};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CopyableProjectView {
    pub id: String,
    pub title: String,
    pub owner: String,
    pub url: String,
}

impl From<CopyableProject> for CopyableProjectView {
    fn from(p: CopyableProject) -> Self {
        Self {
            id: p.id,
            title: p.title,
            owner: p.owner,
            url: p.url,
        }
    }
}

/// The Projects the account can copy from, or that pard needs permission to read them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CopyableProjectsView {
    pub needs_permission: bool,
    pub projects: Vec<CopyableProjectView>,
}

impl From<CopyableProjects> for CopyableProjectsView {
    fn from(found: CopyableProjects) -> Self {
        match found {
            CopyableProjects::Found(projects) => Self {
                needs_permission: false,
                projects: projects.into_iter().map(Into::into).collect(),
            },
            CopyableProjects::NeedsPermission => Self {
                needs_permission: true,
                projects: Vec::new(),
            },
        }
    }
}

/// Why a call did not go through: `code` is stable (`needs-permission`, `rate-limited`,
/// `github`, `storage`, `queue`), `message` is written for people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PlanningCopyErrorView {
    pub code: String,
    pub message: String,
}

impl From<CopyError> for PlanningCopyErrorView {
    fn from(error: CopyError) -> Self {
        Self {
            code: error.code().to_string(),
            message: error.to_string(),
        }
    }
}

/// Which Project field plays a role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FieldPickView {
    Auto,
    Field { id: String },
    Off,
}

impl From<FieldPickView> for FieldPick {
    fn from(pick: FieldPickView) -> Self {
        match pick {
            FieldPickView::Auto => FieldPick::Auto,
            FieldPickView::Field { id } => FieldPick::Field(id),
            FieldPickView::Off => FieldPick::Off,
        }
    }
}

/// Where one Project status option goes: a native status by name, or `null` to leave it out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct StatusOptionChoiceView {
    pub option_id: String,
    pub native: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CopyChoicesView {
    pub status: FieldPickView,
    pub priority: FieldPickView,
    pub iteration: FieldPickView,
    pub estimate: FieldPickView,
    pub status_options: Vec<StatusOptionChoiceView>,
}

impl From<CopyChoicesView> for Choices {
    fn from(view: CopyChoicesView) -> Self {
        Choices {
            status: view.status.into(),
            priority: view.priority.into(),
            iteration: view.iteration.into(),
            estimate: view.estimate.into(),
            status_options: view
                .status_options
                .into_iter()
                .map(|c| {
                    (
                        c.option_id,
                        c.native.map_or(StatusPick::Skip, StatusPick::Native),
                    )
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum PlannedFieldView {
    Status,
    Priority,
    Effort,
    Milestone,
}

impl From<PlannedField> for PlannedFieldView {
    fn from(field: PlannedField) -> Self {
        match field {
            PlannedField::Status => Self::Status,
            PlannedField::Priority => Self::Priority,
            PlannedField::Effort => Self::Effort,
            PlannedField::Milestone => Self::Milestone,
        }
    }
}

/// Why something is left out, by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReasonView {
    NotAnIssue,
    Archived,
    NotChosen { repo: String },
    NotInCache,
    NoDefinitions { repo: String },
    IssueClosed,
    AlreadyPlanned { field: PlannedFieldView },
    StatusUnmatched { option_id: String, option: String },
    StatusSkipped { option: String },
    WouldClose { option: String },
    PriorityUnmatched { option_id: String, option: String },
    NoPriorityField { owner: String },
    EffortUnmatched { option_id: String, option: String },
    NoEffortField { owner: String },
    NoMilestone { title: String, repo: String },
    NumberEstimate,
}

impl From<Reason> for ReasonView {
    fn from(reason: Reason) -> Self {
        match reason {
            Reason::NotAnIssue => Self::NotAnIssue,
            Reason::Archived => Self::Archived,
            Reason::NotChosen { repo } => Self::NotChosen { repo },
            Reason::NotInCache => Self::NotInCache,
            Reason::NoDefinitions { repo } => Self::NoDefinitions { repo },
            Reason::IssueClosed => Self::IssueClosed,
            Reason::AlreadyPlanned { field } => Self::AlreadyPlanned {
                field: field.into(),
            },
            Reason::StatusUnmatched { option_id, option } => {
                Self::StatusUnmatched { option_id, option }
            }
            Reason::StatusSkipped { option } => Self::StatusSkipped { option },
            Reason::WouldClose { option } => Self::WouldClose { option },
            Reason::PriorityUnmatched { option_id, option } => {
                Self::PriorityUnmatched { option_id, option }
            }
            Reason::NoPriorityField { owner } => Self::NoPriorityField { owner },
            Reason::EffortUnmatched { option_id, option } => {
                Self::EffortUnmatched { option_id, option }
            }
            Reason::NoEffortField { owner } => Self::NoEffortField { owner },
            Reason::NoMilestone { title, repo } => Self::NoMilestone { title, repo },
            Reason::NumberEstimate => Self::NumberEstimate,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct LeftOutView {
    pub reason: ReasonView,
    pub count: u32,
}

impl From<LeftOut> for LeftOutView {
    fn from(left: LeftOut) -> Self {
        Self {
            reason: left.reason.into(),
            count: u32::try_from(left.count).unwrap_or(u32::MAX),
        }
    }
}

/// The Project fields the plan used, by id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UsedFieldsView {
    pub status: Option<String>,
    pub priority: Option<String>,
    pub iteration: Option<String>,
    pub estimate: Option<String>,
}

/// What a copy would do: how many issues change per field, and what is left out and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PlanningCopyPlanView {
    pub project_id: String,
    pub project_title: String,
    pub items: u32,
    pub used: UsedFieldsView,
    pub status: u32,
    pub priority: u32,
    pub effort: u32,
    pub milestone: u32,
    pub issues_changed: u32,
    pub left_out: Vec<LeftOutView>,
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl From<Plan> for PlanningCopyPlanView {
    fn from(plan: Plan) -> Self {
        Self {
            project_id: plan.project_id,
            project_title: plan.project_title,
            items: count(plan.items),
            used: UsedFieldsView {
                status: plan.used.status,
                priority: plan.used.priority,
                iteration: plan.used.iteration,
                estimate: plan.used.estimate,
            },
            status: count(plan.counts.status),
            priority: count(plan.counts.priority),
            effort: count(plan.counts.effort),
            milestone: count(plan.counts.milestone),
            issues_changed: count(plan.issues_changed),
            left_out: plan.left_out.into_iter().map(Into::into).collect(),
        }
    }
}

/// What the Projects the account can copy from are.
#[tauri::command]
pub(crate) async fn copyable_projects(
    state: State<'_, App>,
) -> Result<CopyableProjectsView, String> {
    state
        .engine
        .copyable_projects()
        .await
        .map(Into::into)
        .map_err(|e| e.to_string())
}

/// Reads the Project (again with `refresh`) and says what copying it would do. Writes nothing.
#[tauri::command]
pub(crate) async fn preview_planning_copy(
    state: State<'_, App>,
    project_id: String,
    choices: CopyChoicesView,
    refresh: bool,
) -> Result<PlanningCopyPlanView, PlanningCopyErrorView> {
    Ok(state
        .engine
        .preview_planning_copy(&project_id, &choices.into(), refresh)
        .await?
        .into())
}

/// Queues the copy; answers how many issues it changes.
#[tauri::command]
pub(crate) async fn copy_planning(
    app: AppHandle,
    state: State<'_, App>,
    project_id: String,
    choices: CopyChoicesView,
) -> Result<u32, PlanningCopyErrorView> {
    let done = state
        .engine
        .copy_planning(&project_id, &choices.into())
        .await?;
    if !done.changed.is_empty() {
        emit_changed(&app, &done.changed);
        // The Sender runs in `advance`.
        state.wake.notify_one();
    }
    Ok(count(done.issues_changed))
}

/// What the user is told when asking for the permission did not end in one, `None` when there is
/// nothing to tell (they cancelled).
pub(crate) fn problem_of(outcome: &UpgradeOutcome) -> Option<String> {
    match outcome {
        UpgradeOutcome::Approved(_) | UpgradeOutcome::Cancelled => None,
        UpgradeOutcome::Expired => Some("The code expired. Start again.".to_string()),
        UpgradeOutcome::Denied => Some("Access was denied on GitHub.".to_string()),
        UpgradeOutcome::OtherAccount {
            signed_in,
            approved,
        } => Some(format!(
            "That was {approved}'s GitHub account, and pard is signed in as {signed_in}. \
             Nothing changed."
        )),
        UpgradeOutcome::Failed(message) => Some(message.clone()),
    }
}

/// Starts the device flow asking for `read:project` on top of the usual scopes: copies the code,
/// opens the browser and waits in the background. `AuthChanged` says how it ended, and the app
/// stays signed in as it was unless the account that is signed in approves.
#[tauri::command]
pub(crate) async fn allow_project_access(
    app: AppHandle,
    state: State<'_, App>,
) -> Result<DeviceCodeView, String> {
    let signed_in = state.engine.viewer().await.map_err(|e| e.to_string())?;
    let code = state
        .sign_in
        .start_with(&scopes_with_project_read(), state.clock.now())
        .await
        .map_err(|e| e.to_string())?;
    let copied = app.clipboard().write_text(code.user_code.clone()).is_ok();
    // If the browser does not open, the page is shown for the user to open.
    let _opened = app
        .opener()
        .open_url(code.verification_uri.clone(), None::<&str>);
    let view = DeviceCodeView {
        user_code: code.user_code.clone(),
        verification_uri: code.verification_uri.clone(),
        copied,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    // A second ask replaces the first.
    if let Some(older) = state.project_access.lock().await.replace(cancel.clone()) {
        older.store(true, Ordering::SeqCst);
    }
    tauri::async_runtime::spawn(wait_for_project_access(
        app.clone(),
        code,
        signed_in,
        cancel,
    ));
    Ok(view)
}

/// Stops waiting for the permission. The app stays signed in as it was.
#[tauri::command]
pub(crate) async fn cancel_project_access(state: State<'_, App>) -> Result<(), String> {
    if let Some(cancel) = state.project_access.lock().await.take() {
        cancel.store(true, Ordering::SeqCst);
    }
    Ok(())
}

async fn wait_for_project_access(
    app: AppHandle,
    code: DeviceCode,
    signed_in: String,
    cancel: Arc<AtomicBool>,
) {
    let state = app.state::<App>();
    let outcome = upgrade(
        &state.sign_in,
        &state.clock,
        &code,
        &signed_in,
        &cancel,
        |ms| Box::pin(tokio::time::sleep(Duration::from_millis(ms.unsigned_abs()))),
    )
    .await;
    let problem = match &outcome {
        UpgradeOutcome::Approved(token) => state.accept(token.clone()).await.err(),
        other => problem_of(other),
    };
    let _sent = AuthChanged {
        signed_in: state.signed_in().await,
        problem,
    }
    .emit(&app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::github::real::auth::Token;
    use engine::planning_copy::{FieldCounts, UsedFields};

    #[test]
    fn the_projects_or_the_need_for_permission_reach_the_ui() {
        let project = CopyableProject {
            id: "P".into(),
            title: "Roadmap".into(),
            owner: "acme".into(),
            url: "https://github.com/orgs/acme/projects/1".into(),
            closed: false,
        };
        let found = CopyableProjectsView::from(CopyableProjects::Found(vec![project]));
        assert!(!found.needs_permission);
        assert_eq!(found.projects[0].owner, "acme");
        let denied = CopyableProjectsView::from(CopyableProjects::NeedsPermission);
        assert!(denied.needs_permission);
        assert!(denied.projects.is_empty());
    }

    #[test]
    fn choices_reach_the_engine_with_unmatched_options_pointed_or_left_out() {
        let json = serde_json::json!({
            "status": { "kind": "field", "id": "F_Stage" },
            "priority": { "kind": "off" },
            "iteration": { "kind": "auto" },
            "estimate": { "kind": "auto" },
            "status_options": [
                { "option_id": "O_a", "native": "In review" },
                { "option_id": "O_b", "native": null }
            ]
        });
        let choices: Choices = serde_json::from_value::<CopyChoicesView>(json)
            .unwrap()
            .into();
        assert_eq!(choices.status, FieldPick::Field("F_Stage".into()));
        assert_eq!(choices.priority, FieldPick::Off);
        assert_eq!(choices.iteration, FieldPick::Auto);
        assert_eq!(
            choices.status_options.get("O_a"),
            Some(&StatusPick::Native("In review".into()))
        );
        assert_eq!(choices.status_options.get("O_b"), Some(&StatusPick::Skip));
    }

    #[test]
    fn a_plan_reaches_the_ui_as_counts_and_reasons() {
        let plan = Plan {
            project_id: "P".into(),
            project_title: "Roadmap".into(),
            items: 9,
            used: UsedFields {
                status: Some("F_Status".into()),
                ..UsedFields::default()
            },
            counts: FieldCounts {
                status: 4,
                priority: 3,
                effort: 2,
                milestone: 1,
            },
            issues_changed: 5,
            changes: vec![],
            left_out: vec![LeftOut {
                reason: Reason::NotChosen {
                    repo: "acme/docs".into(),
                },
                count: 14,
            }],
        };
        let view = PlanningCopyPlanView::from(plan);
        assert_eq!(
            (
                view.items,
                view.status,
                view.priority,
                view.effort,
                view.milestone
            ),
            (9, 4, 3, 2, 1)
        );
        assert_eq!(view.issues_changed, 5);
        assert_eq!(view.used.status.as_deref(), Some("F_Status"));
        assert_eq!(
            serde_json::to_value(&view.left_out).unwrap(),
            serde_json::json!([
                { "reason": { "kind": "not_chosen", "repo": "acme/docs" }, "count": 14 }
            ])
        );
    }

    #[test]
    fn every_reason_has_a_view() {
        let reasons = [
            Reason::NotAnIssue,
            Reason::Archived,
            Reason::NotChosen { repo: "a/b".into() },
            Reason::NotInCache,
            Reason::NoDefinitions { repo: "a/b".into() },
            Reason::IssueClosed,
            Reason::AlreadyPlanned {
                field: PlannedField::Effort,
            },
            Reason::StatusUnmatched {
                option_id: "o".into(),
                option: "O".into(),
            },
            Reason::StatusSkipped { option: "O".into() },
            Reason::WouldClose {
                option: "Done".into(),
            },
            Reason::PriorityUnmatched {
                option_id: "o".into(),
                option: "O".into(),
            },
            Reason::NoPriorityField { owner: "a".into() },
            Reason::EffortUnmatched {
                option_id: "o".into(),
                option: "O".into(),
            },
            Reason::NoEffortField { owner: "a".into() },
            Reason::NoMilestone {
                title: "v1".into(),
                repo: "a/b".into(),
            },
            Reason::NumberEstimate,
        ];
        let kinds: Vec<String> = reasons
            .into_iter()
            .map(|r| {
                let json = serde_json::to_value(ReasonView::from(r)).unwrap();
                json["kind"].as_str().unwrap().to_string()
            })
            .collect();
        assert_eq!(kinds.len(), 16);
        let mut unique = kinds.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 16, "{kinds:?}");
        for field in [
            PlannedField::Status,
            PlannedField::Priority,
            PlannedField::Milestone,
        ] {
            let _ = PlannedFieldView::from(field);
        }
    }

    #[test]
    fn an_error_carries_its_code_and_its_message() {
        let view = PlanningCopyErrorView::from(CopyError::NeedsPermission);
        assert_eq!(view.code, "needs-permission");
        assert_eq!(
            view.message,
            "pard needs permission to read your GitHub Projects"
        );
    }

    #[test]
    fn only_an_unhappy_ending_has_something_to_tell() {
        let token = Token {
            access_token: "x".into(),
            expires_at: None,
            refresh_token: None,
            refresh_expires_at: None,
        };
        assert_eq!(problem_of(&UpgradeOutcome::Approved(token)), None);
        assert_eq!(problem_of(&UpgradeOutcome::Cancelled), None);
        assert!(
            problem_of(&UpgradeOutcome::Expired)
                .unwrap()
                .contains("expired")
        );
        assert!(
            problem_of(&UpgradeOutcome::Denied)
                .unwrap()
                .contains("denied")
        );
        let other = problem_of(&UpgradeOutcome::OtherAccount {
            signed_in: "octo".into(),
            approved: "mallory".into(),
        })
        .unwrap();
        assert!(
            other.contains("mallory") && other.contains("octo"),
            "{other}"
        );
        assert_eq!(
            problem_of(&UpgradeOutcome::Failed("offline".into())).as_deref(),
            Some("offline")
        );
    }
}
